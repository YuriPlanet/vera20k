use super::*;

/// Prefer removing a unit or building this trip. Miners and refineries
/// still compete on value when there is no such target.
pub(super) fn priority(
    profile: &Profile,
    ty: Option<&crate::rules::object_type::ObjectType>,
    damage: i64,
    hp: i64,
    score: i64,
) -> (u8, i64) {
    let economy =
        profile.kind == Kind::Harvester || profile.refinery || profile.deploys_into_refinery;
    // A follow-up sortie can finish a unit that cannot restore its
    // health between flights. External repairers may still intervene.
    let retains_damage =
        !profile.kind.building() && !ty.is_some_and(|ty| ty.self_healing || ty.tiberium_heal);
    let tier = if score <= 0 {
        0
    } else if damage >= hp && !economy {
        3
    } else if damage >= hp {
        2
    } else if !economy && retains_damage {
        1
    } else {
        0
    };
    (tier, score)
}

pub(super) fn payload(jet: &Profile, victim: &Profile) -> i64 {
    if victim.kind.building() {
        if jet.rate_vs(victim) > 0 { i64::from(jet.direct_load[victim.armor]) } else { 0 }
    } else { jet.sortie_vs(victim) }
}

// Direct flights can have independent targets. A detour still needs the
// shared waypoint state. Never divide a flight relying on numbers to cross AA.
fn flight_size(sim: &Simulation, rules: &RuleSet, ready: &[&Own], target: &Seen, profiles: &Profiles, split: bool) -> usize {
    if split && let Some(profile) = profiles.get(target.type_id) {
        let first = ready.first().and_then(|u| profiles.get(u.type_id))
            .map_or(0, |p| i64::from(p.direct_hit[profile.armor]));
        let mut remaining = super::super::national::strike_health(sim, rules, target, first);
        for (i, jet) in ready.iter().enumerate() {
            remaining -= profiles
                .get(jet.type_id)
                .map_or(0, |p| payload(p, profile));
            if remaining <= 0 {
                return i + 1;
            }
        }
    }
    ready.len()
}

// Bound the number of complete target and route searches in a single think.
const MAX_FLIGHTS: usize = 4;

fn assignments(state: &ArmyState, strike: &[&Own], split: bool) -> BTreeSet<u64> {
    strike.iter().filter(|jet| split && jet.airborne).filter_map(|jet| {
        let order = state.orders.get(&jet.id)?;
        matches!(order.kind, ATTACK | STRIKE_ATTACK).then_some(order.target)
    }).collect()
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn strike_air(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    strike: &[&Own],
    intruders: &[&Seen],
    dangers: Option<&Dangers>,
    log: &mut Vec<String>,
) {
    if strike.is_empty() {
        return;
    }
    if tuning.air_routes
        && let Some(dangers) = dangers
    {
        strike_by_ways(
            sim, rules, view, memory, profiles, tuning, state, orders, strike, intruders, dangers,
            log,
        );
        return;
    }
    if tuning.next_gen {
        for &jet in strike.iter().filter(|u| u.airborne && u.ammo_full) {
            if let Some(last) = state.orders.get(&jet.id)
                && matches!(last.kind, ATTACK | STRIKE_ATTACK)
                && view.contact(last.target).is_some()
                && (crate::sim::commander_bridge::strike_sheltered(sim, rules, last.target)
                    || view.contact(last.target).is_some_and(|site| bridges::spare_site(sim,rules,view,profiles,state,site)))
            {
                orders.move_to_exact(state, jet, sorties::airfield(sim, view, jet));
            }
        }
    }
    // Ready: armed and on the ground.
    let ready: Vec<&Own> = strike
        .iter()
        .copied()
        .filter(|unit| unit.ammo_full && !unit.airborne)
        .collect();
    let below_quota = |count: usize| {
        if tuning.group_forces {
            count * 3 < strike.len() * 2
        } else {
            count * 2 < strike.len()
        }
    };
    // Where its fliers were lost lately (`AirLessons=`): its strikes keep
    // away, go only all together, and need better odds by a step a mark.
    let marks: Vec<(u16, u16)> = if tuning.air_lessons {
        air_marks(state, view.frame).collect()
    } else {
        Vec::new()
    };
    if (below_quota(ready.len()) && !tuning.next_gen)
        || ready.is_empty()
        || (!marks.is_empty() && ready.len() < strike.len())
    {
        return;
    }
    // A new airstrike needs a current contact. Remembered anti-air cover
    // still informs the risk of flying there: within 10 cells, or with
    // `AirLessons=` within the reach of its weapons that hit aircraft, if
    // farther.
    const COVER_RADIUS: u16 = 10;
    const COVER_RADIUS_MAX: i32 = 512;
    let cover_reach = |profile: &Profile| {
        if tuning.air_lessons {
            u16::try_from(
                profile
                    .air_range
                    .saturating_add(1)
                    .clamp(0, COVER_RADIUS_MAX),
            )
            .unwrap_or(COVER_RADIUS_MAX as u16)
            .max(COVER_RADIUS)
        } else {
            COVER_RADIUS
        }
    };
    let mut anti_air_by_cell = BTreeMap::<(u16, u16), Vec<_>>::new();
    let mut widest = COVER_RADIUS;
    for other in memory.objects.values() {
        if let Some(profile) = profiles.get(other.type_id)
            && profile.hits_air()
        {
            widest = widest.max(cover_reach(profile));
            anti_air_by_cell
                .entry(other.cell)
                .or_default()
                .push((other, profile));
        }
    }
    let mut claimed = assignments(state, strike, tuning.next_gen);
    let mut ready = ready.as_slice();
    for _ in 0..MAX_FLIGHTS {
        if ready.is_empty() {
            break;
        }
        let air = force_of(ready, profiles);
        // How near its own buildings its strikes' splash may fall.
        let splash = ready
            .iter()
            .filter_map(|unit| profiles.get(unit.type_id))
            .map(|profile| profile.splash)
            .max()
            .unwrap_or(0)
            + SPLASH_MARGIN;
        let mut best: Option<((u8, i64), &Seen, bool)> = None;
        for object in &view.seen {
            let id = object.id;
            if claimed.contains(&id)
                || (tuning.next_gen && air_pass::pending(state, object))
                || (tuning.next_gen && bridges::spare_site(sim,rules,view,profiles,state,object))
                || (tuning.next_gen && crate::sim::commander_bridge::strike_sheltered(sim, rules, id))
            {
                continue;
            }
            let Some(profile) = profiles.get(object.type_id) else {
                continue;
            };
            if tuning.next_gen && profiles.get(ready[0].type_id).is_some_and(|jet|
                sorties::out_of_reach(profile, jet, ready[0].cell, object.cell))
            {
                continue;
            }
            if matches!(profile.kind, Kind::Other) || object.invulnerable {
                continue;
            }
            if tuning.air_lessons && strike_spared(view, object.cell, splash, &marks) {
                continue;
            }
            // Its anti-aircraft cover.
            let mut cover = Force::default();
            let (x, y) = object.cell;
            let (top, bottom) = (y.saturating_sub(widest), y.saturating_add(widest));
            for column in x.saturating_sub(widest)..=x.saturating_add(widest) {
                for (&cell, defenders) in anti_air_by_cell.range((column, top)..=(column, bottom)) {
                    for &(other, profile) in defenders {
                        if distance_sq(cell, object.cell) <= i32::from(cover_reach(profile)).pow(2)
                        {
                            cover.add(other.type_id, profile, other.hp);
                        }
                    }
                }
            }
            let anti_air = cover.anti_air_vs(&air, profiles);
            // Strike when the cover's anti-air fire is small next to the strike.
            let odds = ratio(&air, &cover, profiles);
            let needed = 10000 * (1 + marks.len() as i64);
            if anti_air > 0 && odds * i64::from(tuning.air_percent) < needed {
                continue;
            }
            let raider = intruders.iter().any(|enemy| enemy.id == id);
            let worth = match profile.kind {
                Kind::Defense | Kind::Building => building_worth(profiles, object.type_id) / 2,
                _ => i64::from(profile.cost),
            } * if raider { 4 } else { 1 };
            // What one load of the strike deals it: the share of its health it
            // takes, and all of its worth, and half again, when it destroys it.
            let sortie: i64 = ready
                .iter()
                .filter_map(|unit| {
                    let p = profiles.get(unit.type_id)?;
                    Some(if tuning.next_gen { payload(p, profile) } else { p.sortie_vs(profile) })
                })
                .sum();
            if sortie <= 0 {
                continue;
            }
            let hp = if tuning.next_gen {
                let first = ready.first().and_then(|u| profiles.get(u.type_id))
                    .map_or(0, |p| i64::from(p.direct_hit[profile.armor]));
                super::super::national::strike_health(sim, rules, object, first)
            } else { i64::from(object.hp.max(1)) };
            let taken = worth * (sortie * 100 / hp).min(100) / 100;
            let taken = if sortie >= hp { taken * 3 / 2 } else { taken };
            // What the anti-air around it would take of the strike.
            let risk = (anti_air * STRIKE_EXPOSURE_FRAMES / 1000 * 100 / air.hp.max(1)).min(100);
            let distance = i64::from(isqrt(distance_sq(object.cell, view.base_center)));
            let mut score = taken * (100 - risk) / 100 * 100 / (60 + distance);
            if tuning.multi_tactics
                && state.mode == Mode::Advance
                && (profile.kind == Kind::Defense || profile.power > 0)
                && distance_sq(object.cell, state.target_cell) <= 16 * 16
            {
                score = score * 3 / 2;
            }
            if tuning.next_gen && let Some(jet) = profiles.get(ready[0].type_id) {
                let chance = air_pass::estimate(sim, state, object, view.frame, profile, jet, ready[0].cell);
                score = score * chance / 100;
                if chance < 100 && (score <= 0 || i64::from(profile.cost.max(0)) * chance <= air.value * risk) {
                    continue;
                }
            }
            let score = priority(
                profile,
                sim.interner().object_type(object.type_id, rules),
                sortie,
                hp,
                score,
            );
            let score = if tuning.next_gen && score.1 > 0
                && sorties::blocks_advance(view, profiles, object, profile, sortie) {
                (4, score.1)
            } else { score };
            if best.is_none_or(|(s, other, _)| score > s || score == s && id < other.id) {
                best = Some((score, object, anti_air == 0));
            }
        }
        let Some(((tier, _), target, safe)) = best else {
            break;
        };
        if below_quota(ready.len()) && (!safe || tier < 2) {
            break;
        }
        if tuning.next_gen
            && tier < 2
            && (ready.len() < strike.len() && strike.iter().any(|j| !j.airborne && !j.ammo_full))
        {
            break;
        }
        let count = flight_size(sim, rules, ready, target, profiles, tuning.next_gen && safe);
        let (flight, rest) = ready.split_at(count);
        {
            let id = target.id;
            if state.strike_target != Some(id) {
                log.push(format!(
                    "air strike: {} aircraft on {} at {:?}",
                    flight.len(),
                    sim.interner().resolve(target.type_id),
                    target.cell
                ));
            }
            state.strike_target = Some(id);
            if tuning.air_lessons {
                orders.strike(state, flight, target);
            } else {
                orders.attack(state, flight, target);
            }
        }
        claimed.insert(target.id);
        ready = rest;
    }
}

/// Cells past its strikes' splash (`CellSpread=`) that a target keeps from
/// its own buildings (`AirLessons=`): a building's middle cell stands up to
/// two cells from its edge.
pub(super) const SPLASH_MARGIN: i32 = 2;
/// Frames after its order to strike within which a strike aircraft lost
/// counts as lost on that strike (`AirLessons=`).
const STRIKE_LOSS_FRAMES: u32 = 1800;
/// Marks of fliers lost lately from which its airfields build no new
/// aircraft (`AirLessons=`).
pub(crate) const AIR_LESSON_HOLD: usize = 2;

/// The places its fliers were lost lately: where its drops failed
/// (`DropLessons=`) and, with `AirLessons=`, its strikes lost aircraft.
pub(crate) fn air_marks(state: &ArmyState, frame: u32) -> impl Iterator<Item = (u16, u16)> + '_ {
    state
        .drop_fails
        .iter()
        .filter(move |&&(_, at)| frame.saturating_sub(at) < DROP_FAIL_FRAMES)
        .map(|&(cell, _)| cell)
}

/// Whether its strikes leave the target at `cell` be (`AirLessons=`): one
/// of its own buildings stands within `splash` cells, or its fliers were
/// lost within `DROP_FAIL_CELLS` of it lately.
pub(super) fn strike_spared(
    view: &View,
    cell: (u16, u16),
    splash: i32,
    marks: &[(u16, u16)],
) -> bool {
    view.own
        .iter()
        .any(|own| own.kind.building() && distance_sq(own.cell, cell) <= splash * splash)
        || marks
            .iter()
            .any(|&mark| distance_sq(mark, cell) <= DROP_FAIL_CELLS * DROP_FAIL_CELLS)
}

/// With `AirLessons=`, a strike aircraft lost since the last think, ordered
/// to strike within `STRIKE_LOSS_FRAMES`, while its target still stands
/// away from its base, marks the target's place as a failed drop does
/// (`drop_fails`), one mark an aircraft. Runs before the orders of units
/// that are gone are forgotten.
pub(super) fn note_strike_losses(
    view: &View,
    memory: &Memory,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    log: &mut Vec<String>,
) {
    if !tuning.air_lessons {
        return;
    }
    let frame = view.frame;
    // Observe landings before a repair trip or another plan can omit the
    // jet from the strike group. Keep a launch still waiting for takeoff.
    state.orders.retain(|id, order| {
        !matches!(order.kind, STRIKE_MOVE | STRIKE_ATTACK)
            || !view.unit(*id).is_some_and(|jet| {
                !jet.airborne && (!jet.ammo_full
                    || (frame.saturating_sub(order.frame) >= 60
                        && !matches!(jet.mission, Some(MissionType::Attack | MissionType::Move))))
            })
    });
    state
        .drop_fails
        .retain(|&(_, at)| frame.saturating_sub(at) < DROP_FAIL_FRAMES);
    let home = tuning.rally_distance + tuning.base_radius;
    let mut losses = std::collections::BTreeMap::new();
    for (id, order) in &state.orders {
        let target = match order.kind {
            STRIKE_ATTACK if tuning.next_gen => Some(order.target),
            STRIKE_ATTACK if Some(order.target) == state.strike_target => state.strike_target,
            STRIKE_MOVE => state.strike_target,
            _ => None,
        };
        if let Some(target) = target
            && frame.saturating_sub(order.frame) < STRIKE_LOSS_FRAMES
            && view.unit(*id).is_none()
        {
            *losses.entry(target).or_insert(0usize) += 1;
        }
    }
    for (target, lost) in losses {
        let Some(object) = memory.objects.get(&target) else {
            continue;
        };
        if distance_sq(object.cell, view.base_center) <= home * home {
            continue;
        }
        for _ in 0..lost {
            state.drop_fails.push((object.cell, frame));
        }
        log.push(format!(
            "air strike lost {} aircraft over {:?}; its strikes keep away a while",
            lost, object.cell
        ));
    }
}

/// [`strike_air`] with `AirRoutes=`: the aircraft in the air go on by their
/// ways ([`sorties::fly`]); those ready strike where the gain pays for the
/// loss ([`sorties::plan`]).
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn strike_by_ways(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    strike: &[&Own],
    intruders: &[&Seen],
    dangers: &Dangers,
    log: &mut Vec<String>,
) {
    sorties::fly(
        sim, rules, dangers, profiles, view, memory, tuning, state, orders, strike,
    );
    // Only one detour destination fits the saved route state.
    if tuning.next_gen
        && strike.iter().any(|jet| {
            jet.airborne
                && jet.ammo_full
                && state
                    .orders
                    .get(&jet.id)
                    .is_some_and(|order| matches!(order.kind, MOVE | STRIKE_MOVE))
        })
    {
        return;
    }
    // Ready: armed and on the ground.
    let ready: Vec<&Own> = strike
        .iter()
        .copied()
        .filter(|unit| unit.ammo_full && !unit.airborne && !orders.held(unit.id))
        .collect();
    let below_quota = |count: usize| {
        if tuning.group_forces {
            count * 3 < strike.len() * 2
        } else {
            count * 2 < strike.len()
        }
    };
    // Where its fliers were lost lately (`AirLessons=`): its strikes keep
    // away, go only all together, and need better odds by a step a mark.
    let marks: Vec<(u16, u16)> = if tuning.air_lessons {
        air_marks(state, view.frame).collect()
    } else {
        Vec::new()
    };
    if (below_quota(ready.len()) && !tuning.next_gen)
        || ready.is_empty()
        || (!marks.is_empty() && ready.len() < strike.len())
    {
        return;
    }
    let mut claimed = assignments(state, strike, tuning.next_gen);
    // Match the actual flight to the one checked for lethal damage, friendly
    // clearance and route safety. A different jet must not inherit its job.
    let mut ready = ready;
    for (target, pilot) in std::mem::take(&mut orders.spy_cover) {
        if claimed.contains(&target) { continue; }
        let Some(index) = ready.iter().position(|j| j.id == pilot) else {continue};
        let Some(guard) = view.contact(target) else {continue};
        let jet = ready.remove(index);
        if tuning.air_lessons {
            orders.strike(state, &[jet], guard);
        } else {
            orders.attack(state, &[jet], guard);
        }
        claimed.insert(target);
    }
    let mut ready = ready.as_slice();
    for _ in 0..MAX_FLIGHTS {
        if ready.is_empty() {
            break;
        }
        let Some(plan) = sorties::plan(
            sim, rules, view, memory, profiles, tuning, state, dangers, ready, intruders, &marks,
            &claimed,
        ) else {
            return;
        };
        let direct = plan
            .way
            .turns
            .first()
            .is_none_or(|&turn| turn == plan.target.cell);
        if below_quota(ready.len()) && (!direct || !plan.lethal || plan.loss > 0) {
            break;
        }
        if tuning.next_gen && !plan.lethal && strike.iter().any(|j| !j.airborne && !j.ammo_full) {
            break;
        }
        let count = flight_size(
            sim, rules, ready,
            plan.target,
            profiles,
            tuning.next_gen && direct && plan.loss == 0,
        );
        let (flight, rest) = ready.split_at(count);
        if state.strike_target != Some(plan.target.id) {
            log.push(format!(
                "air strike: {} aircraft on {} at {:?} by {} turns (gain {}, loss {})",
                flight.len(),
                sim.interner().resolve(plan.target.type_id),
                plan.target.cell,
                plan.way.turns.len(),
                plan.gain,
                plan.loss
            ));
        }
        sorties::launch(tuning, state, orders, flight, &plan);
        claimed.insert(plan.target.id);
        ready = rest;
    }
}

/// Cells behind the middle of the army that terror drones keep, and how far
/// past a known defense's reach.
const DRONE_BEHIND: i32 = 6;
const DRONE_CLEAR: i32 = 3;

/// Terror drones that hunt nothing keep behind the middle of the army,
/// towards home, out of reach of the enemy defenses it knows that hurt them
/// (`HoldDrones=`): sent in with the army they die to the defenses and catch
/// nothing. They hunt the vehicles that come in reach ([`hunt_with_drones`]).
pub(super) fn hold_drones(
    memory: &Memory,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    drones: &[&Own],
    main: &[&Own],
) {
    let Some(own) = drones.first().and_then(|drone| profiles.get(drone.type_id)) else {
        return;
    };
    let mut front: Vec<&Own> = main
        .iter()
        .copied()
        .filter(|unit| unit.kind != Kind::Air)
        .collect();
    if state.mode == Mode::Advance && front.iter().any(|unit| state.wave.contains(&unit.id)) {
        front.retain(|unit| state.wave.contains(&unit.id));
    }
    let middle = centroid(&front).unwrap_or(state.rally);
    let covered = |cell: (u16, u16)| {
        memory
            .objects
            .values()
            .filter(|object| object.building)
            .any(|object| {
                profiles.get(object.type_id).is_some_and(|defense| {
                    let reach = defense.ground_range + DRONE_CLEAR;
                    defense.kind == Kind::Defense
                        && defense.rate_vs(own) > 0
                        && distance_sq(object.cell, cell) <= reach * reach
                })
            })
    };
    let far = isqrt(distance_sq(middle, state.rally));
    let mut spot = state.rally;
    let mut back = DRONE_BEHIND;
    while back < far {
        let cell = toward(middle, state.rally, back);
        if !covered(cell) {
            spot = cell;
            break;
        }
        back += DRONE_BEHIND;
    }
    let away: Vec<&Own> = drones
        .iter()
        .copied()
        .filter(|drone| distance_sq(drone.cell, spot) > 9)
        .filter(|drone| covered(drone.cell) || !orders.in_transit(state,drone,spot)
            || state.orders.get(&drone.id).is_some_and(|o|
                o.kind == MOVE && covered(decode_cell_key(o.target))))
        .collect();
    orders.move_to(state, &away, spot);
}

/// Terror drones go after enemy vehicles in sight that carry no parasite
/// yet, one drone to a victim: miners first, then the dearest, near before
/// far, where the fire around the victim and the defenses along the way
/// would not kill the drone before it latches on. A drone keeps its victim
/// while that holds. Returns the drones sent.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn hunt_with_drones(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    drones: &[&Own],
    log: &mut Vec<String>,
) -> Vec<u64> {
    if drones.is_empty() {
        state.prey.clear();
        return Vec::new();
    }
    let victims: Vec<&Seen> = view
        .seen
        .iter()
        .filter(|enemy| {
            matches!(
                enemy.kind,
                Kind::Vehicle | Kind::Harvester | Kind::Mcv | Kind::Transport
            )
        })
        .filter(|enemy| {
            sim.entities().get(enemy.id).is_some_and(|entity| {
                entity.category().is_unit()
                    && !sim.entities().parasite(enemy.id).is_infested()
            })
        })
        .filter(|enemy| !tuning.next_gen || drone_run::valid_parasite_victim(sim,rules,enemy))
        .filter(|enemy| profiles.get(enemy.type_id).is_some_and(|p| !p.naval))
        .collect();
    // Every drone and victim it may go after, best first.
    let mut pairs: Vec<(i64, u64, u64)> = Vec::new();
    for drone in drones {
        if tuning.next_gen && (orders.held(drone.id) || drone.docked) {continue;}
        let Some(own) = profiles.get(drone.type_id) else {
            continue;
        };
        let keeps = state.prey.get(&drone.id).copied().or_else(|| {
            state
                .orders
                .get(&drone.id)
                .filter(|order| order.kind == ATTACK)
                .map(|order| order.target)
        });
        for victim in &victims {
            let distance = isqrt(distance_sq(drone.cell, victim.cell));
            let max_range = if tuning.group_forces
                && state.mode == Mode::Gather
                && victim.kind != Kind::Harvester
            {
                28
            } else {
                DRONE_HUNT_CELLS
            };
            if distance > max_range {
                continue;
            }
            let Some(their) = profiles.get(victim.type_id) else {
                continue;
            };
            if own.rate_vs(their) <= 0 {
                continue;
            }
            let armed = tuning.next_gen && drone_run::armed_miner(their, own);
            let close = tuning.next_gen && drone_run::committed(sim,state,drone,victim,armed);
            if close && keeps == Some(victim.id) {
                // A live pounce should not depend on this turn's search budget.
                pairs.push((i64::MAX,drone.id,victim.id));
                continue;
            }
            // The fire it meets: what stands around the victim, the victim
            // too, and the defenses it passes.
            let mut fire: i64 = if tuning.group_forces {
                let mut around = Force::default();
                for enemy in memory.objects.values() {
                    if distance_sq(enemy.cell, victim.cell) <= 100
                        && (!enemy.lost
                            || enemy.building
                            || view.frame.saturating_sub(enemy.seen) <= 900)
                    {
                        around.add_loaded(profiles, enemy.type_id, enemy.hp, &enemy.cargo);
                    }
                }
                let mut self_force = Force::default();
                self_force.add(drone.type_id, own, drone.hp);
                around.rate_vs(&self_force, profiles)
            } else {
                view.seen
                    .iter()
                    .filter(|enemy| distance_sq(enemy.cell, victim.cell) <= 36)
                    .filter_map(|enemy| Some(profiles.get(enemy.type_id)?.rate_vs(own)))
                    .sum()
            };
            // Without ways around them, the defenses by the straight way;
            // with them, its way weighs them below.
            if dangers.is_none() {
                fire += memory
                    .objects
                    .values()
                    .filter(|object| object.building)
                    .filter(|object| {
                        distance_to_way_sq(object.cell, drone.cell, victim.cell)
                            <= DRONE_WAY_CELLS * DRONE_WAY_CELLS
                    })
                    .filter_map(|object| Some(profiles.get(object.type_id)?.rate_vs(own)))
                    .sum::<i64>();
            }
            // A rear approach avoids the miner's gun until the last leg.
            // Keep its escorts in the risk check. The route still checks the
            // miner's own field of fire up to the release point.
            if armed {
                fire = fire.saturating_sub(their.rate_vs(own)).max(0);
            }
            if !close && fire * DRONE_EXPOSURE_FRAMES / 1000 >= i64::from(drone.hp.max(1)) {
                continue;
            }
            let worth = i64::from(their.cost)
                * match their.kind {
                    Kind::Harvester => 3,
                    Kind::Mcv => 2,
                    _ => 1,
                };
            let mut score = worth * 100 / (30 + i64::from(distance));
            // The victim it already goes after comes first.
            if keeps == Some(victim.id) {
                score = score.saturating_mul(4);
            }
            pairs.push((score, drone.id, victim.id));
        }
    }
    pairs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    // One drone to a victim, best pair first; with ways around the known
    // fire, a drone takes a victim only by a way it lives through.
    let mut sent: Vec<(u64, u64)> = Vec::new();
    let mut flanks = BTreeMap::new();
    let mut ways: BTreeMap<u64, Way> = BTreeMap::new();
    let mut fire_at: BTreeMap<InternedId, Vec<i64>> = BTreeMap::new();
    let mut searched = 0;
    for (_, drone, victim) in pairs {
        if sent.iter().any(|&(d, v)| d == drone || v == victim) {
            continue;
        }
        let Some(unit)=drones.iter().find(|unit|unit.id==drone) else {continue};
        let Some(own)=profiles.get(unit.type_id) else {continue};
        let Some(prey)=victims.iter().find(|enemy|enemy.id==victim) else {continue};
        let Some(their)=profiles.get(prey.type_id) else {continue};
        let reach=reach_of(sim,profiles,unit);
        let mut flank=None;
        if tuning.next_gen {
            if reach.is_some_and(|r| !reaches(sim,r,prey.cell,1)) {continue;}
            let armed=drone_run::armed_miner(their,own);
            if drone_run::committed(sim,state,unit,prey,armed) {
                sent.push((drone,victim));
                continue;
            }
            if armed && dangers.is_some() {
                flank=drone_run::rear_approach(sim,state,unit,prey,their,reach);
            }
        }
        if let Some(dangers) = dangers {
            if searched >= DRONE_WAYS {
                continue;
            }
            searched += 1;
            let fire = fire_at
                .entry(unit.type_id)
                .or_insert_with(|| dangers.fire_at(profiles, own));
            let avoid=[(prey.cell,their.ground_range.clamp(2,8))];
            match route::find(
                sim,
                dangers,
                fire,
                i64::from(unit.hp),
                reach,
                unit.cell,
                flank.unwrap_or(prey.cell),
                if flank.is_some(){&avoid}else{&[]},
            ) {
                Some(way) if way.lost < 1000 => {
                    if let Some(at)=flank {flanks.insert(drone,at);}
                    ways.insert(drone, way);
                }
                _ => continue,
            }
        }
        sent.push((drone, victim));
    }
    let fresh = sent
        .iter()
        .filter(|&&(drone, victim)| state.prey.get(&drone) != Some(&victim))
        .count();
    state.prey = sent.iter().copied().collect();
    if fresh > 0 {
        let miners = sent
            .iter()
            .filter(|&&(_, victim)| {
                victims
                    .iter()
                    .any(|enemy| enemy.id == victim && enemy.kind == Kind::Harvester)
            })
            .count();
        log.push(format!(
            "drones: {} hunt enemy vehicles ({} after miners), {} newly sent",
            sent.len(),
            miners,
            fresh
        ));
    }
    for &(drone, victim) in &sent {
        let Some(unit) = drones.iter().find(|unit| unit.id == drone) else {
            continue;
        };
        // Far from its victim, it goes by the turns of its way; near, it
        // jumps.
        let turn = ways.get(&drone).and_then(|way| {
            if let Some(&at)=flanks.get(&drone) {
                // Start the attack while rolling into the last turn.
                let lead=drone_run::lead(profiles.get(unit.type_id)?.speed);
                return (distance_sq(unit.cell,at)>lead*lead).then(||
                    way.next_from(unit.cell,lead).unwrap_or(at));
            }
            let end = *way.turns.last()?;
            // If the miner briefly turns towards a blocked edge, keep
            // approaching instead of toggling Attack and Move at long range.
            if tuning.next_gen && distance_sq(unit.cell,end)>DRONE_JUMP_CELLS.pow(2)
                && view.contact(victim).is_some_and(|v|profiles.get(v.type_id)
                    .zip(profiles.get(unit.type_id)).is_some_and(|(p,g)|drone_run::armed_miner(p,g))) {
                return way.next_from(unit.cell,ROUTE_NEAR);
            }
            (distance_sq(unit.cell, end) > DRONE_JUMP_CELLS * DRONE_JUMP_CELLS)
                .then(|| way.next_from(unit.cell, ROUTE_NEAR))
                .flatten()
                .filter(|&turn| turn != end)
        });
        if tuning.next_gen {
            orders.during(Duty::Engage,|o| {
                if let Some(at)=turn {
                    o.move_to_exact(state,unit,at);
                } else if let Some(prey)=view.contact(victim) {
                    o.attack(state,&[*unit],prey);
                }
            });
            orders.hold(drone);
            continue;
        }
        match turn {
            Some(turn) => orders.move_to(state, &[*unit], turn),
            None => {
                if let Some(prey) = view.contact(victim) {
                    orders.attack(state, &[*unit], prey);
                }
            }
        }
    }
    sent.into_iter().map(|(drone, _)| drone).collect()
}

/// Check each cell on the intended course. A ship already under fire can
/// leave a gun's arc, but cannot approach it or enter a different arc.
fn safe_course(
    from: (u16, u16),
    to: (u16, u16),
    threats: &[((u16, u16), i32)],
    wet: impl Fn((u16, u16)) -> bool,
) -> bool {
    let n = u32::from(from.0.abs_diff(to.0).max(from.1.abs_diff(to.1)));
    (1..=n).all(|i| {
        let between = |a: u16, b: u16| {
            ((u32::from(a) * (n - i) + u32::from(b) * i + n / 2) / n) as u16
        };
        let cell = (between(from.0, to.0), between(from.1, to.1));
        wet(cell) && threats.iter().all(|&(gun, r)| {
            distance_sq(cell, gun) >= distance_sq(from, gun).min(r * r)
        })
    })
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_safe_endpoint_across_a_gun_is_not_a_retreat() {
    let guns = [((11, 10), 5)];
    assert!(!safe_course((10, 10), (18, 10), &guns, |_| true));
    assert!(safe_course((10, 10), (3, 10), &guns, |_| true));
    assert!(!safe_course((10, 10), (3, 10), &guns, |c| c.0 != 6));
}

/// Give AA ships a reachable firing position independently of the fleet's
/// shore target. Retreat has precedence even during an interception.
pub(super) fn screen_air(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    naval: &mut Vec<&Own>,
) {
    if naval.is_empty() || view.seen.is_empty() {
        return;
    }
    let Some(map) = sim.zone_grid().and_then(|g| g.map_for(MovementZone::Water)) else {
        return;
    };
    let cells = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let mut air = Vec::new();
    let mut guns = Vec::new();
    for enemy in view.contacts() {
        let Some(p) = profiles.get(enemy.type_id) else {
            continue;
        };
        if p.flies {
            if !enemy.invulnerable
                && sim
                    .entities()
                    .get_with_status(enemy.id)
                    .is_none_or(|(unit, status)| {
                        cells.as_ref().is_some_and(|cells| {
                            crate::sim::movement::air_movement::is_high_flying_in_query(
                                unit, status, cells, None,
                            )
                        })
                    })
            {
                air.push((enemy, p));
            }
        } else if p.ground_range > 0 && p.hits_ships {
            guns.push((enemy.cell, p));
        }
    }
    naval.retain(|&ship| {
        let Some(p) = profiles.get(ship.type_id) else {
            return true;
        };
        if !p.hits_air() || p.air_range <= 0 || ship.docked || orders.held(ship.id) {
            return true;
        }
        let mut contacts: Vec<_> = air
            .iter()
            .filter_map(|&(enemy, target)| {
                let d = distance_sq(ship.cell, enemy.cell);
                (d <= 40 * 40 && p.rate_vs(target) > 0).then_some((d, enemy))
            })
            .collect();
        // Dual-purpose ships keep their surface orders outside an intercept.
        if contacts.is_empty() && p.hits_ground() {
            return true;
        }
        let Some(water) = reach_at(sim, MovementZone::Water, ship.cell) else {
            return true;
        };
        let wet = |cell: (u16, u16)| {
            water.stands(map, cell.0, cell.1) && !orders.blocks_ground_cell(cell, false)
        };
        let threats: Vec<_> = guns
            .iter()
            .filter_map(|&(at, gun)| {
                let reach = gun.ground_range.clamp(1, 64) + 2;
                (distance_sq(ship.cell, at) <= (reach + 40).pow(2) && gun.rate_vs(p) > 0)
                    .then_some((at, reach))
            })
            .collect();
        let exposure = |cell| {
            threats
                .iter()
                .map(|&(at, r)| i64::from((r * r - distance_sq(cell, at)).max(0)))
                .sum::<i64>()
        };
        // Automatic area guard chases contacts from the edge of enemy
        // range. Leave space for that chase and finish a safe escape leg.
        let here = exposure(ship.cell);
        if here > 0 {
            if let Some(o) = state.orders.get(&ship.id)
                && o.kind == MOVE && ship.mission == Some(MissionType::Move)
                && view.frame.saturating_sub(o.frame) < 150
                && let old = decode_cell_key(o.target)
                && wet(old) && exposure(old) == 0 && safe_course(ship.cell,old,&threats,wet)
            {
                orders.reserve(ship.id,Duty::Evade);
                return false;
            }
            let (x, y) = ship.cell;
            let mut best = None;
            for row in y.saturating_sub(9)..=y.saturating_add(9) {
                for col in x.saturating_sub(9)..=x.saturating_add(9) {
                    let at = (col, row);
                    if !wet(at) {
                        continue;
                    }
                    let danger = exposure(at);
                    let key = (
                        danger,
                        threats.iter().any(|&(gun,r)| distance_sq(at,gun) < (r + 5).pow(2)),
                        distance_sq(at, view.base_center),
                        distance_sq(at, ship.cell),
                        at,
                    );
                    if danger < here && best.is_none_or(|old| key < old)
                        && safe_course(ship.cell, at, &threats, wet)
                    {
                        best = Some(key);
                    }
                }
            }
            if let Some((_, _, _, _, at)) = best {
                orders.during(Duty::Evade, |orders| orders.move_to_exact(state, ship, at));
                return false;
            }
        }
        // Keep a legal firing target through small range fluctuations.
        // Never chase a distant contact past one already in range.
        let current = state.orders.get(&ship.id).filter(|o| o.kind == ATTACK);
        let heading = state.orders.get(&ship.id)
            .filter(|o| o.kind == ATTACK_MOVE && view.frame.saturating_sub(o.frame) < 240
                && matches!(ship.mission, Some(MissionType::Move | MissionType::AttackMove)))
            .map(|o| decode_cell_key(o.target));
        contacts.sort_by_key(|&(d, e)| {
            let keep = current.is_some_and(|o| o.target == e.id)
                || heading.is_some_and(|at| distance_sq(at, e.cell) <= p.air_range.min(64).pow(2));
            (d > p.air_range.min(64).pow(2), if keep { d * 4 } else { d * 5 }, e.hp, e.id)
        });
        for (d, enemy) in contacts.into_iter().take(6) {
            if d <= p.air_range.min(64).pow(2) {
                orders.attack(state, &[ship], enemy);
                return false;
            }
            if let Some(at) = firing_water(ship.cell, enemy.cell, (p.air_range - 1).max(1), |at| {
                wet(at) && exposure(at) == 0
            }) {
                // A safe endpoint beyond a shore gun is a bad intercept.
                if !safe_course(ship.cell, at, &threats, wet) {
                    continue;
                }
                if let Some(old) = heading
                    && distance_sq(ship.cell, old) > 9
                    && distance_sq(old, enemy.cell) <= p.air_range.min(64).pow(2)
                    && wet(old) && exposure(old) == 0
                    && safe_course(ship.cell, old, &threats, wet)
                    && !change_course(ship.cell, old, at, enemy.cell)
                {
                    return false;
                }
                orders.during(Duty::AirIntercept, |orders| orders.attack_move(state, &[ship], at));
                return false;
            }
        }
        true
    });
}

// Compare only candidates that still pass the reach and safety checks.
// A challenger must pay a quarter of the current value plus a tie break.
fn fleet_score(value: i64, current: bool) -> i64 {
    if current { value * 5 + 1 } else { value * 4 }
}

/// An undefended building a single destroyer can hit from connected water.
pub(crate) fn coastal_raid(sim:&Simulation,view:&View,profiles:&Profiles,ship:&Profile,origin:Option<(u16,u16)>)->Option<(u64,(u16,u16))> {
    raid_target(sim, view, profiles, ship, origin, None)
}

fn raid_target(sim: &Simulation, view: &View, profiles: &Profiles, ship: &Profile,
    origin: Option<(u16,u16)>, current: Option<u64>) -> Option<(u64, (u16,u16))> {
    if ship.kind != Kind::Naval || ship.underwater || !ship.hits_land
        || ship.rate_vs_buildings() <= 0 || !(4..14).contains(&ship.ground_range) {return None;}
    let from=origin.or_else(||view.own.iter().filter(|u|profiles.get(u.type_id).is_some_and(|p|p.naval_factory))
        .find_map(|u|zone_cell(sim,MovementZone::Water,u.cell)))?;
    let sea=reach_at(sim,MovementZone::Water,from)?;
    let map=sim.zone_grid()?.map_for(MovementZone::Water)?;
    view.seen.iter().filter_map(|target|{
        let ty=profiles.get(target.type_id)?;
        if !target.kind.building() || target.invulnerable || ty.capturable_tech || ty.is_wall
            || ty.is_insignificant || ship.rate_vs(ty)<=0 {return None;}
        let at=firing_water(from,target.cell,ship.ground_range,|(x,y)|map.zone_at(x,y,MovementLayer::Ground)==sea.component())?;
        if view.contacts().any(|e|profiles.get(e.type_id).is_some_and(|p|
            (p.rate_vs(ship)>0 || !e.cargo.is_empty()) && distance_to_way_sq(e.cell,from,at)<=(p.ground_range.clamp(7,64)+2).pow(2))) {return None;}
        let value = building_worth(profiles,target.type_id)*100/(30+i64::from(isqrt(distance_sq(from,at))));
        Some((fleet_score(value, current == Some(target.id)),target.id,at))
    }).max_by_key(|(score,id,_)|(*score,std::cmp::Reverse(*id))).map(|(_,id,at)|(id,at))
}

/// Pick a point in the fleet's own water where a ship can reach the
/// objective. A square search includes corners outside the true radius.
/// Prefer the shortest move and then the most separation from shore.
pub(super) fn firing_water(
    from: (u16, u16),
    target: (u16, u16),
    range: i32,
    reachable: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    let r = range.clamp(1, 24) as u16;
    let (x, y) = target;
    let mut best = None;
    for row in y.saturating_sub(r)..=y.saturating_add(r) {
        for col in x.saturating_sub(r)..=x.saturating_add(r) {
            let at = (col, row);
            let d = distance_sq(at, target);
            if d <= i32::from(r).pow(2) && reachable(at) {
                let key = (distance_sq(from, at), std::cmp::Reverse(d), at);
                if best.is_none_or(|old| key < old) {
                    best = Some(key);
                }
            }
        }
    }
    best.map(|(_, _, cell)| cell)
}

/// How far from a target the fleet goes to see it again (`RecheckTargets=`):
/// a cell short of the best sight among its ships. `None`: no ship sees.
fn recheck_reach(naval: &[&Own], profiles: &Profiles) -> Option<i32> {
    naval
        .iter()
        .filter_map(|unit| profiles.get(unit.type_id))
        .map(|profile| profile.sight - 1)
        .max()
        .filter(|&reach| reach > 0)
}

/// How far from a target the fleet looks for water to go to: its weapons'
/// reach, or, for a target out of sight with `RecheckTargets=`, its sight
/// (`recheck_reach`), so that it sees the target again there.
fn approach_reach(
    recheck: bool,
    contact: bool,
    range: Option<i32>,
    sight: Option<i32>,
) -> Option<i32> {
    if recheck && !contact {
        range.zip(sight).map(|(range, sight)| range.min(sight))
    } else {
        range
    }
}

/// Cells past its approach reach (`recheck_reach`) within which a fleet whose
/// middle stands that near its target has gathered at the water it went to.
const RECHECK_GATHERED: i32 = 3;

/// Whether a fleet whose middle is `center` has gathered where it went to
/// see `cell` from, `reach` off (`RecheckTargets=`).
fn gathered_by(center: (u16, u16), cell: (u16, u16), reach: Option<i32>) -> bool {
    reach.is_some_and(|reach| {
        let near = reach + RECHECK_GATHERED;
        distance_sq(center, cell) <= near * near
    })
}

/// Whether the fleet, whose middle is `center`, has gathered off `id` at
/// `cell`, a building it has not seen for longer than it remembers units
/// (`stale`), `reach` off (`RecheckTargets=`). Only the building it goes for:
/// the middle of a fleet spread along two shores can stand among buildings
/// no ship of it is near.
fn gathered_off(
    going_for: Option<u64>,
    id: u64,
    stale: bool,
    center: Option<(u16, u16)>,
    cell: (u16, u16),
    reach: Option<i32>,
) -> bool {
    stale && going_for == Some(id) && center.is_some_and(|center| gathered_by(center, cell, reach))
}

/// Whether one of `ships` (each its cell and sight) has `cell` well in its
/// sight, a cell short of it, so that a building standing there would be
/// seen (`RecheckTargets=`).
fn eyes_on(ships: impl IntoIterator<Item = ((u16, u16), i32)>, cell: (u16, u16)) -> bool {
    ships.into_iter().any(|(at, sight)| {
        let reach = sight - 1;
        reach > 0 && distance_sq(at, cell) <= reach * reach
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn lead_navy(
    sim: &Simulation,
    _rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    naval: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    log: &mut Vec<String>,
) {
    if !tuning.next_gen {
        lead_component(sim, _rules, view, memory, profiles, tuning, state, orders, naval, buildings, log);
        return;
    }
    // Only combine firepower and issue movement orders within one sea.
    let mut fleets = std::collections::BTreeMap::new();
    for &ship in naval {
        if let Some(reach) = reach_at(sim, MovementZone::Water, ship.cell) {
            fleets.entry(reach.component()).or_insert_with(Vec::new).push(ship);
        }
    }
    let previous = state.naval_target;
    let mut selected = None;
    for fleet in fleets.values() {
        state.naval_target = previous;
        lead_component(sim, _rules, view, memory, profiles, tuning, state, orders, fleet, buildings, log);
        selected = selected.or(state.naval_target);
    }
    state.naval_target = selected;
}

#[allow(clippy::too_many_arguments)]
fn lead_component(
    sim: &Simulation,
    _rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    naval: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    log: &mut Vec<String>,
) {
    if naval.is_empty() {
        return;
    }
    let force = force_of(naval, profiles);
    if tuning.next_gen
        && naval.len() == 1
        && let Some(ship) = profiles.get(naval[0].type_id)
        && !orders.held(naval[0].id)
        && let Some((id,at))=raid_target(sim,view,profiles,ship,Some(naval[0].cell),state.naval_target)
        && let Some(target)=view.contact(id)
    {
        state.naval_target=Some(id);
        if at==naval[0].cell {orders.attack(state,naval,target);}
        else {orders.during(Duty::FleetAdvance, |orders| orders.move_to_exact(state,naval[0],at));}
        return;
    }
    let Some(from) = naval.first().map(|unit| unit.cell) else {
        return;
    };
    // Targets the ships reach: enemy buildings and ships near water.
    let mut best: Option<(i64, u64, (u16, u16))> = None;
    let mut supporting = None;
    let push = support::Push::current(view, state, profiles, tuning);
    let fleet_center = centroid(naval).unwrap_or(from);
    let fleet_speed = naval.iter().filter_map(|u| profiles.get(u.type_id))
        .map(|p|p.speed.max(1)).min().unwrap_or(1);
    let water_map = sim
        .zone_grid()
        .and_then(|grid| grid.map_for(MovementZone::Water));
    let fleet = reach_at(sim, MovementZone::Water, from);
    // `RecheckTargets=`: a building out of sight is gone for from water
    // where the ships see it again; one they have in sight range yet do not
    // see, they leave be a while, as do the land army, transports and drops.
    let recheck = tuning.next_gen && tuning.recheck_targets;
    let sight = if recheck {
        recheck_reach(naval, profiles)
    } else {
        None
    };
    for &(id, cell, type_id) in buildings {
        let contact = view.contact(id).is_some();
        if recheck {
            if left_be_unseen(view, state, id) {
                continue;
            }
            let ships = naval.iter().filter_map(|unit| {
                profiles
                    .get(unit.type_id)
                    .map(|profile| (unit.cell, profile.sight))
            });
            // Or the fleet has gathered at the water it went to off the
            // building it goes for, and that has gone unseen for longer than
            // it remembers units: the ship that sees farthest may not be the
            // one nearest it.
            let unseen = memory
                .objects
                .get(&id)
                .map_or(0, |object| view.frame.saturating_sub(object.seen));
            let stale = unseen > tuning.memory_frames.max(0) as u32;
            let gathered =
                gathered_off(state.naval_target, id, stale, centroid(naval), cell, sight);
            if !contact && (eyes_on(ships, cell) || gathered) {
                log.push(format!(
                    "navy: its ships {} {} at {:?} and do not see it; leaving it be",
                    if gathered {
                        "have gathered off"
                    } else {
                        "have in sight range"
                    },
                    sim.interner().resolve(type_id),
                    cell
                ));
                state
                    .avoid
                    .push((id, view.frame.saturating_add(leave_be_frames(unseen))));
                continue;
            }
        }
        let position = if tuning.next_gen {
            let (Some(target), Some(sea), Some(map)) = (profiles.get(type_id), fleet, water_map)
            else {
                continue;
            };
            let range = naval
                .iter()
                .filter_map(|u| profiles.get(u.type_id))
                .filter(|p| p.rate_vs(target) > 0)
                .map(|p| p.ground_range)
                .max();
            // Only a live contact can be attacked at range. If sight has
            // lapsed, approach the shore to reacquire the remembered site:
            // with `RecheckTargets=`, only water within the ships' sight of
            // it, else they would wait at range and never see it.
            let origin = if contact { from } else { cell };
            approach_reach(recheck, contact, range, sight).and_then(|r| {
                firing_water(origin, cell, r, |(x, y)| {
                    map.zone_at(x, y, MovementLayer::Ground) == sea.component()
                })
            })
        } else {
            reachable_near(sim, MovementZone::Water, from, cell, 6)
        };
        let Some(water) = position else { continue };
        let defense = enemy_near(memory, profiles, water, tuning.guard_radius, true);
        let odds = ratio(&force, &defense, profiles);
        if odds < i64::from(tuning.attack_percent) {
            // Only reconsider a rejected coastal attack when the army
            // reaches this front with us and can actually hit its guards.
            let Some(push) = &push else {continue};
            let eta = i64::from(isqrt(distance_sq(fleet_center, water))) * 128 / i64::from(fleet_speed);
            if view.contact(id).is_none_or(|e| e.invulnerable) || !push.overlaps(cell, eta) || odds < 65
                || !naval.iter().any(|u| profiles.get(u.type_id).is_some_and(|p|
                    p.ground_range >= 12 && profiles.get(type_id).is_some_and(|t|p.rate_vs(t)>0))) {
                continue;
            }
            // A column on shore cannot absorb fire from ships beyond its guns.
            let guards: Vec<_> = view.seen.iter().filter_map(|enemy| {
                let p = profiles.get(enemy.type_id)?;
                (!enemy.invulnerable && (enemy.kind.fights() || enemy.kind == Kind::Defense)
                    && distance_sq(enemy.cell, water) <= tuning.guard_radius.saturating_pow(2))
                    .then_some((enemy.cell, p))
            }).collect();
            let nearby: Vec<_> = push.troops.iter().filter_map(|&id| view.unit(id))
                .filter(|u| distance_sq(u.cell, push.center) <= 12 * 12)
                .filter(|u| profiles.get(u.type_id).is_some_and(|gun| {
                    guards.iter().any(|&(at, guard)| {
                        let range = if guard.flies { gun.air_range } else { gun.ground_range };
                        range > 0 && gun.rate_vs(guard) > 0
                            && distance_sq(u.cell, at) <= range.saturating_pow(2)
                    })
                })).collect();
            if nearby.is_empty() {
                continue;
            }
            let mut combined = force.clone();
            combined.merge(&force_of(&nearby, profiles));
            if ratio(&combined, &defense, profiles) >= i64::from(tuning.attack_percent) {
                let score = fleet_score(building_worth(profiles,type_id), state.naval_target == Some(id));
                if supporting.is_none_or(|(s,b,_)|score>s || (score==s && id<b)){
                    supporting=Some((score,id,water));
                }
            }
            continue;
        }
        let worth = building_worth(profiles, type_id);
        // A screen joining or leaving the formation changes the first
        // ship in the roster, even when the fleet has barely moved.
        let origin = if tuning.next_gen { fleet_center } else { from };
        let distance = i64::from(isqrt(distance_sq(cell, origin)));
        let score = fleet_score(worth * 100 / (40 + distance),
            tuning.next_gen && state.naval_target == Some(id));
        if best.is_none_or(|(s, b, _)| score > s || score == s && id < b) {
            best = Some((score, id, water));
        }
    }
    match best.or(supporting) {
        Some((_, id, water)) if force.value >= i64::from(tuning.min_attack_value) / 2
            || (tuning.next_gen && view.contact(id).is_some_and(|e| !e.invulnerable)
                && formation::exposed_remnant(sim, memory, profiles, id, view.frame)
                && enemy_near(memory, profiles, water, tuning.guard_radius, true).value == 0) => {
            if state.naval_target != Some(id) {
                log.push(format!(
                    "navy {} ({} ships) attacks {} from {:?}",
                    force.value,
                    naval.len(),
                    memory
                        .objects
                        .get(&id)
                        .map_or("?", |object| sim.interner().resolve(object.type_id)),
                    water
                ));
            }
            state.naval_target = Some(id);
            if tuning.next_gen && tuning.multi_tactics {
                escorts::advance(sim, view, profiles, state, orders, naval, &BTreeMap::new(), water);
            }
            let center = centroid(naval).unwrap_or(from);
            if distance_sq(center, water) <= 12 * 12
                && let Some(contact) = view.contact(id)
            {
                let (sieging, others): (Vec<&Own>, Vec<&Own>) =
                    naval.iter().copied().partition(|unit| {
                        profiles.get(unit.type_id).is_some_and(|p| {
                            if !tuning.next_gen {
                                return p.rate_vs_buildings() > 0;
                            }
                            let radius = p.ground_range.clamp(1, 24);
                            profiles
                                .get(contact.type_id)
                                .is_some_and(|target| p.rate_vs(target) > 0)
                                && distance_sq(water, contact.cell) <= radius * radius
                        })
                    });
                orders.attack(state, &sieging, contact);
                orders.during(Duty::FleetAdvance, |orders| orders.march(state, &others, water, tuning.next_gen));
            } else {
                orders.during(Duty::FleetAdvance, |orders| orders.march(state, naval, water, tuning.next_gen));
            }
        }
        _ => {
            state.naval_target = None;
            // Guard the water near the base: with `AirGuardShips=`, on its
            // side towards the enemy aircraft it remembers, else towards the
            // nearest enemy building.
            let toward_threat = tuning
                .air_guard_ships
                .then(|| home_guard::threat_from(view, memory, profiles, tuning, buildings))
                .flatten()
                .and_then(|threat| {
                    let side = toward(view.base_center, threat, tuning.base_radius);
                    reachable_near(sim, MovementZone::Water, from, side, 14)
                });
            let home = toward_threat
                .or_else(|| reachable_near(sim, MovementZone::Water, from, view.base_center, 14))
                .unwrap_or(from);
            let away: Vec<&Own> = naval
                .iter()
                .copied()
                .filter(|unit| distance_sq(unit.cell, home) > 64)
                .collect();
            orders.during(Duty::FleetPatrol, |orders| orders.march(state, &away, home, tuning.next_gen));
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
mod shore_tests {
    use super::*;

    #[test]
    fn changing_a_live_fleet_target_costs_more_than_a_tie() {
        assert!(fleet_score(100, true) > fleet_score(125, false));
        assert!(fleet_score(100, true) < fleet_score(126, false));
    }

    #[test]
    fn next_gen_fleet_uses_its_actual_reach_and_stays_in_connected_water() {
        let coast = |(x, _)| x <= 10;
        assert_eq!(firing_water((2, 20), (20, 20), 6, coast), None);
        assert_eq!(firing_water((2, 20), (20, 20), 12, coast), Some((8, 20)));
        assert_eq!(
            firing_water((2, 20), (20, 20), 10, |at| at == (10, 10)),
            None
        );
        assert_eq!(firing_water((9, 20), (20, 20), 12, coast), Some((9, 20)));
    }

    /// `RecheckTargets=`: a fleet that does not see its target goes only
    /// to water within its sight of it; the nearest water here is 10 cells
    /// off, past a sight of 8, so there is none. In sight, or without the
    /// key, it goes to water within its weapons' reach.
    #[test]
    fn an_unseen_target_is_approached_only_within_the_fleets_sight() {
        let coast = |(x, _)| x <= 10;
        let water = |recheck, contact| {
            approach_reach(recheck, contact, Some(20), Some(7))
                .and_then(|reach| firing_water((20, 20), (20, 20), reach, coast))
        };
        assert_eq!(water(true, false), None);
        assert_eq!(water(true, true), Some((10, 20)));
        assert_eq!(water(false, false), Some((10, 20)));
        // Water within sight is still taken.
        let reach = approach_reach(true, false, Some(20), Some(7));
        assert_eq!(reach, Some(7));
        assert_eq!(firing_water((20, 20), (16, 20), 7, coast), Some((10, 20)));
        // A target no ship can hit gets no water at all.
        assert_eq!(approach_reach(true, false, None, Some(7)), None);
        // Sight wider than weapon range stays within weapon range so the
        // fleet does not sail out to reacquire a target it cannot shoot.
        assert_eq!(approach_reach(true, false, Some(5), Some(7)), Some(5));
    }

    /// A ship sees a cell a cell short of its sight; past that, or with no
    /// sight, it does not count as having eyes on it.
    #[test]
    fn eyes_on_a_cell_is_a_ship_within_its_sight_less_one() {
        assert!(eyes_on([((10, 10), 8)], (17, 10)));
        assert!(!eyes_on([((10, 10), 8)], (18, 10)));
        assert!(!eyes_on([((10, 10), 1)], (10, 10)));
        assert!(eyes_on([((40, 40), 8), ((10, 10), 5)], (14, 10)));
        assert!(!eyes_on(std::iter::empty(), (10, 10)));
    }

    /// Only the building the fleet goes for, gone unseen too long, counts as
    /// gathered off.
    #[test]
    fn a_fleet_has_gathered_off_only_the_stale_building_it_goes_for() {
        let at = Some((10, 10));
        assert!(gathered_off(Some(5), 5, true, at, (20, 10), Some(7)));
        assert!(!gathered_off(Some(6), 5, true, at, (20, 10), Some(7)));
        assert!(!gathered_off(None, 5, true, at, (20, 10), Some(7)));
        assert!(!gathered_off(Some(5), 5, false, at, (20, 10), Some(7)));
        assert!(!gathered_off(Some(5), 5, true, None, (20, 10), Some(7)));
    }

    /// A fleet has gathered off its target when its middle is within its
    /// approach reach and 3 cells more; with no reach, never.
    #[test]
    fn a_fleet_has_gathered_within_its_reach_and_three_cells() {
        assert!(gathered_by((10, 10), (20, 10), Some(7)));
        assert!(!gathered_by((10, 10), (21, 10), Some(7)));
        assert!(!gathered_by((10, 10), (10, 10), None));
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "air_lessons_tests.rs"]
mod air_lessons_tests;
