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

// Direct flights can have independent targets. A detour still needs the
// shared waypoint state. Never divide a flight relying on numbers to cross AA.
fn flight_size(ready: &[&Own], target: &Seen, profiles: &Profiles, split: bool) -> usize {
    if split && let Some(profile) = profiles.get(target.type_id) {
        let mut remaining = i64::from(target.hp.max(1));
        for (i, jet) in ready.iter().enumerate() {
            remaining -= profiles
                .get(jet.type_id)
                .map_or(0, |p| p.sortie_vs(profile));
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
        let mut best: Option<((u8, (u8, i64)), &Seen, bool)> = None;
        for object in &view.seen {
            let id = object.id;
            if claimed.contains(&id)
                || (tuning.next_gen && bridges::spare_site(sim,rules,view,profiles,state,object))
                || (tuning.next_gen && crate::sim::commander_bridge::strike_sheltered(sim, rules, id))
            {
                continue;
            }
            let Some(profile) = profiles.get(object.type_id) else {
                continue;
            };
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
            let mut anti_air = cover.anti_air_vs(&air, profiles);
            if tuning.next_gen && let Some(lead)=ready.first().and_then(|u|profiles.get(u.type_id)) {
                let visible=view.contacts().filter(|e|profiles.get(e.type_id).is_some_and(|g|g.open_topped))
                    .flat_map(|e|e.cargo.iter().filter_map(move |&r|
                        profiles.part(Part::Rider(e.type_id,r)).filter(|g|
                            distance_sq(e.cell,object.cell)<=(g.air_range.clamp(0,100)+1).pow(2))))
                    .map(|r|r.rate_vs(lead)).sum::<i64>();
                anti_air+=visible;
            }
            // Strike when the cover's anti-air fire is small next to the strike.
            let odds = ratio(&air, &cover, profiles);
            let needed = 10000 * (1 + marks.len() as i64);
            if !tuning.next_gen && anti_air > 0 && odds * i64::from(tuning.air_percent) < needed {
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
                .filter_map(|unit| Some(profiles.get(unit.type_id)?.sortie_vs(profile)))
                .sum();
            if sortie <= 0 {
                continue;
            }
            let hp = i64::from(object.hp.max(1));
            let taken = worth * (sortie * 100 / hp).min(100) / 100;
            let taken = if sortie >= hp { taken * 3 / 2 } else { taken };
            // What the anti-air around it would take of the strike.
            let risk = (anti_air * STRIKE_EXPOSURE_FRAMES / 1000 * 100 / air.hp.max(1)).min(100);
            let distance = i64::from(isqrt(distance_sq(object.cell, view.base_center)));
            let mut score = taken * (100 - risk) / 100 * 100 / (60 + distance);
            let mut delivered=sortie;
            if tuning.next_gen {
                let exposure=anti_air.saturating_mul(STRIKE_EXPOSURE_FRAMES)/air.hp.max(1);
                let (gain,loss,damage)=sorties::weigh(worth,sortie,hp,air.value,exposure/2,exposure/2);
                delivered=damage;
                if gain<=loss || damage==0 || (below_quota(ready.len()) && damage<hp) { continue; }
                score=(gain-loss)*100/(60+distance);
            }
            if tuning.multi_tactics
                && state.mode == Mode::Advance
                && (profile.kind == Kind::Defense || profile.power > 0)
                && distance_sq(object.cell, state.target_cell) <= 16 * 16
            {
                score = score * 3 / 2;
            }
            let score = priority(
                profile,
                sim.interner().object_type(object.type_id, rules),
                delivered,
                hp,
                score,
            );
            if tuning.next_gen && ((below_quota(ready.len()) && score.0 < 2)
                || (score.0 < 2 && ready.len() < strike.len()
                    && strike.iter().any(|j| !j.airborne && !j.ammo_full)))
            {
                continue;
            }
            let score = counterbattery::air_rank(sim, object, view, profiles, score, tuning.next_gen);
            if best.is_none_or(|(s, other, _)| score > s || score == s && id < other.id) {
                best = Some((score, object, anti_air == 0));
            }
        }
        let Some(((_, (tier, _)), target, safe)) = best else {
            break;
        };
        if !tuning.next_gen && below_quota(ready.len()) && (!safe || tier < 2) {
            break;
        }
        if tuning.next_gen
            && tier < 2
            && (ready.len() < strike.len() && strike.iter().any(|j| !j.airborne && !j.ammo_full))
        {
            break;
        }
        let count = flight_size(ready, target, profiles, tuning.next_gen && safe);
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
            &claimed, below_quota(ready.len()),
            tuning.next_gen && strike.iter().any(|j| !j.airborne && !j.ammo_full),
        ) else {
            return;
        };
        let direct = plan
            .way
            .turns
            .first()
            .is_none_or(|&turn| turn == plan.target.cell);
        if below_quota(ready.len()) && (!plan.lethal || (!tuning.next_gen && (!direct || plan.loss > 0))) {
            break;
        }
        if tuning.next_gen && !plan.lethal && strike.iter().any(|j| !j.airborne && !j.ammo_full) {
            break;
        }
        let count = flight_size(
            ready,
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
        .filter(|enemy| profiles.get(enemy.type_id).is_some_and(|p| !p.naval))
        .collect();
    // Every drone and victim it may go after, best first.
    let mut pairs: Vec<(i64, u64, u64)> = Vec::new();
    for drone in drones {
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
            if fire * DRONE_EXPOSURE_FRAMES / 1000 >= i64::from(drone.hp.max(1)) {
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
    let mut ways: BTreeMap<u64, Way> = BTreeMap::new();
    let mut fire_at: BTreeMap<InternedId, Vec<i64>> = BTreeMap::new();
    let mut searched = 0;
    for (_, drone, victim) in pairs {
        if sent.iter().any(|&(d, v)| d == drone || v == victim) {
            continue;
        }
        if let Some(dangers) = dangers
            && let Some(unit) = drones.iter().find(|unit| unit.id == drone)
            && let Some(own) = profiles.get(unit.type_id)
            && let Some(prey) = victims.iter().find(|enemy| enemy.id == victim)
        {
            if searched >= DRONE_WAYS {
                continue;
            }
            searched += 1;
            let fire = fire_at
                .entry(unit.type_id)
                .or_insert_with(|| dangers.fire_at(profiles, own));
            let reach = reach_of(sim, profiles, unit);
            match route::find(
                sim,
                dangers,
                fire,
                i64::from(unit.hp),
                reach,
                unit.cell,
                prey.cell,
                &[],
            ) {
                Some(way) if way.lost < 1000 => {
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
            let end = *way.turns.last()?;
            (distance_sq(unit.cell, end) > DRONE_JUMP_CELLS * DRONE_JUMP_CELLS)
                .then(|| way.next_from(unit.cell, ROUTE_NEAR))
                .flatten()
                .filter(|&turn| turn != end)
        });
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

const SCREEN_MARGIN: i32 = 2;

/// A ship's shore launcher and its anti-ship weapon can have very different
/// ranges. A screen can also engage incoming spawns before they reach it.
fn screen_threat(
    sim: &Simulation,
    rules: &RuleSet,
    ship: &Own,
    hull: &Profile,
    enemy: &Seen,
    gun: &Profile,
) -> Option<((u16, u16), i32)> {
    if enemy.hp <= 0 || gun.flies || !gun.hits_ships || gun.ground_range <= 0 || gun.rate_vs(hull) <= 0 {
        return None;
    }
    let mut reach = gun.ground_range.min(64);
    if let Some(w) = weapon_between(sim, rules, enemy.id, ship.id) {
        if w.never_use {
            return None;
        }
        if w.spawner
            && let Some(child) = rules
                .object(sim.interner().resolve(enemy.type_id))
                .and_then(|ty| ty.spawns.as_deref())
                .and_then(|name| rules.object(name))
            && hull
                .vs_air
                .get(crate::rules::armor::armor_index(&child.armor).index())
                .is_some_and(|&rate| rate > 0)
        {
            return None;
        }
        if w.range_leptons > 0 {
            reach = (w.range_leptons.saturating_add(255) / 256).clamp(1, 64);
        }
    }
    Some((enemy.cell, reach + SCREEN_MARGIN))
}

/// A routine post must not draw an air screen back across the very
/// anti-ship fire it just escaped. Combat orders can still take risks.
pub(super) fn safe_post(sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, ship: &Own, goal: (u16,u16)) -> bool {
    let Some(hull) = profiles.get(ship.type_id) else {return true;};
    if !hull.hits_air() || hull.air_range <= 0 {
        let guns = firing_arcs(view, profiles, hull, true);
        return clear_water(goal, &guns) && safe_course(ship.cell, goal, &guns, |_|true);
    }
    let threats: Vec<_> = view.contacts().filter_map(|e| {
        screen_threat(sim, rules, ship, hull, e, profiles.get(e.type_id)?)
    }).collect();
    safe_course(ship.cell, goal, &threats, |_| true)
}

// A routine fleet waypoint can also send a picket straight back into
// the surface fire it just escaped. Direct attacks have their own checks.
pub(super) fn safe_advance<'a>(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, ships: &[&'a Own], water: (u16,u16), screen: bool,
) -> Vec<&'a Own> {
    ships.iter().copied().filter(|ship| !screen || safe_post(sim, rules, view, profiles, ship, water)).collect()
}

/// Check each cell on the intended course. A ship already under fire can
/// leave a gun's arc, but cannot approach it or enter a different arc.
pub(super) fn safe_course(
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
    // The rounded midpoint enters fire even though the endpoints are safe.
    assert!(!safe_course((20,20), (36,21), &[((24,29),9)], |_| true));
    let guns = [((11, 10), 5)];
    assert!(!safe_course((10, 10), (18, 10), &guns, |_| true));
    assert!(safe_course((10, 10), (3, 10), &guns, |_| true));
    assert!(!safe_course((10, 10), (3, 10), &guns, |c| c.0 != 6));
}

/// Give AA ships a reachable firing position independently of the fleet's
/// shore target. Retreat has precedence even during an interception.
fn overrun(nearby: usize, targeting: usize, screen: usize) -> bool {
    targeting >= 2 || nearby >= 2 && nearby > screen + 1
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn withdraw_before_a_surface_swarm_gets_a_free_volley() {
    assert!(overrun(6, 0, 2));
    assert!(overrun(3, 2, 3));
    assert!(!overrun(1, 1, 1));
    assert!(!overrun(3, 0, 2));
}

pub(super) fn protect_launchers(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, naval: &[&Own],
) {
    let Some(map) = sim.zone_grid().and_then(|g| g.map_for(MovementZone::Water)) else { return };
    for &ship in naval {
        if ship.docked || ship.invulnerable || orders.held(ship.id) { continue; }
        let Some(hull) = profiles.get(ship.type_id)
            .filter(|p| escorts::battery(p) && !p.hits_submerged) else { continue };
        let mut targeting = 0;
        let mut arcs = Vec::new();
        for e in view.contacts().filter(|e| e.kind == Kind::Naval && distance_sq(e.cell, ship.cell) <= 24 * 24) {
            let Some(gun) = profiles.get(e.type_id) else { continue };
            if weapon_between(sim, rules, e.id, ship.id).is_some_and(|w| w.spawner) { continue; }
            let Some((at, range)) = screen_threat(sim, rules, ship, hull, e, gun) else { continue };
            if distance_sq(at, ship.cell) > (range + 3).pow(2)
                || !counterbattery::same_sea(sim, ship.cell, at) { continue; }
            targeting += usize::from(sim.entities().attack_target_of(e.id)
                .and_then(|t| t.object_id()) == Some(ship.id));
            arcs.push((at, range + 3));
        }
        // A launcher can keep its intended target from farther offshore.
        // Give it room to turn before a mobile shore gun enters range.
        let shore = firing_arcs(view, profiles, hull, true);
        let exposed = !clear_water(ship.cell, &shore);
        if arcs.len() < 2 && !exposed { continue; }
        let support = naval.iter().filter(|u| u.id != ship.id && !u.docked
            && distance_sq(u.cell, ship.cell) <= 10 * 10
            && profiles.get(u.type_id).is_some_and(|p| p.hits_ships && !p.only_submerged
                && !escorts::battery(p) && u.hp > p.hp / 3)
            && counterbattery::same_sea(sim, u.cell, ship.cell)).count();
        if !exposed && !overrun(arcs.len(), targeting, support) { continue; }
        let Some(water) = reach_at(sim, MovementZone::Water, ship.cell) else { continue };
        arcs.extend(shore);
        let wet = |at: (u16,u16)| water.stands(map, at.0, at.1)
            && !orders.blocks_ground_cell(at, false);
        if evading(state, ship, view.frame) {
            let dest = decode_cell_key(state.orders[&ship.id].target);
            if sim.entities().get(ship.id).and_then(|e| e.navigation.nav_com())
                == Some(crate::sim::components::NavTargetRef::cell(dest.0,dest.1))
                && safe_course(ship.cell, dest, &arcs, wet)
            {
                orders.hold(ship.id);
                continue;
            }
        }
        // Prefer an exit that keeps the current bombardment in reach,
        // but never accept another exposed berth to keep that shot.
        let station = sim.entities().attack_target_of(ship.id)
            .and_then(|target|view.contact(target.object_id()?))
            .filter(|e|e.kind.building()).and_then(|e| {
                let weapon = weapon_between(sim,rules,ship.id,e.id)?;
                let reach = (weapon.range_leptons/256).clamp(0,64);
                // Only the destination needs to be outside the guns. The route starts under fire.
                escape_to(ship.cell, &arcs, wet, |at| clear_water(at,&arcs)
                    && distance_sq(at,e.cell)<=reach*reach
                    && outside_minimum(at,e.cell,weapon.minimum_range_leptons))
            });
        if let Some(at) = station.or_else(|| exit_course(ship.cell, &arcs, wet)) {
            break_away(orders, state, ship, at);
            orders.hold(ship.id);
        }
    }
}

pub(super) fn screen_air(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    naval: &mut Vec<&Own>,
) {
    if naval.is_empty() {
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
            guns.push((enemy, p));
        }
    }
    let mut stations = std::collections::BTreeSet::new();
    let mut escorts = std::collections::BTreeSet::new();
    let protect: Vec<_> = view.own.iter().filter(|u| u.kind == Kind::Naval && !u.docked
        && profiles.get(u.type_id).is_some_and(|p| !p.hits_air() && p.speed > 0
            && (p.hits_ships || p.hits_ground())))
        .collect();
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
        let attacking = |e: &Seen, id| sim.entities().attack_target_of(e.id)
            .and_then(|t| t.object_id()) == Some(id);
        // An escort assigned to a moving battery needs to close before
        // hostile aircraft start their attack run. Prefer the existing
        // station when two reachable batteries are at similar distances.
        let last = state.orders.get(&ship.id).filter(|o| o.kind == MOVE)
            .map(|o| decode_cell_key(o.target));
        let ward = protect.iter().copied().filter(|u| u.id != ship.id && !escorts.contains(&u.id)
            && super::counterbattery::same_sea(sim, ship.cell, u.cell))
            .filter_map(|u| {
                let hull = profiles.get(u.type_id).unwrap();
                let exposed = air.iter().any(|(e, plane)| distance_sq(u.cell, e.cell) <= 20 * 20
                    && p.rate_vs(plane) > 0 && plane.rate_vs(hull) > 0);
                let capital = hull.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE;
                let under_fire = exposed && air.iter().any(|(e, plane)|
                    attacking(e, u.id) && p.rate_vs(plane) > 0 && plane.rate_vs(hull) > 0);
                (!p.hits_ground() || exposed || capital)
                    .then_some(((!under_fire, !capital, !exposed,
                        distance_sq(ship.cell, u.cell).saturating_sub(
                            if last.is_some_and(|at| distance_sq(at, u.cell) <= 8 * 8) { 64 } else { 0 }),
                        u.id), u))
            })
            .min_by_key(|&(key, _)| key)
            .map(|(_, u)| u);
        if contacts.is_empty() && p.hits_ground() && ward.is_none() {
            return true;
        }
        let Some(water) = reach_at(sim, MovementZone::Water, ship.cell) else {
            return true;
        };
        let wet = |cell: (u16, u16)| {
            water.stands(map, cell.0, cell.1) && !orders.blocks_ground_cell(cell, false)
        };
        let threats: Vec<_> = guns.iter()
            .filter(|&&(e, g)| distance_sq(ship.cell, e.cell) <= (g.ground_range.min(64) + 42).pow(2))
            .filter_map(|&(e, gun)| screen_threat(sim, rules, ship, p, e, gun))
            .collect();
        let exposure = |cell| {
            threats
                .iter()
                .map(|&(at, r)| i64::from((r * r - distance_sq(cell, at)).max(0)))
                .sum::<i64>()
        };
        let here = exposure(ship.cell);
        // Prefer an equally safe exit on the side of the ship under attack.
        let cover = ward.filter(|u| contacts.iter().any(|&(_,e)| attacking(e,u.id)));
        if here > 0 {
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
                        cover.map_or(0, |u| distance_sq(at, u.cell)),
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
                orders.move_to_exact(state, ship, at);
                return false;
            }
        }
        let radius = p.air_range.clamp(2, 64);
        if let Some(u) = ward {
            // Stay within supporting distance instead of chasing a decoy.
            contacts.retain(|&(d, e)| d <= radius*radius
                || distance_sq(u.cell, e.cell) <= (radius + 3).pow(2));
        }
        contacts.sort_by_key(|&(d, e)| (
            !cover.is_some_and(|u| attacking(e, u.id)), d, e.hp, e.id,
        ));
        for (d, enemy) in contacts.into_iter().take(6) {
            if d <= p.air_range.min(64).pow(2) {
                orders.attack(state, &[ship], enemy);
                return false;
            }
            let station = |at| wet(at) && !stations.contains(&at) && exposure(at) == 0
                && safe_course(ship.cell, at, &threats, wet);
            if let Some(at) = firing_water(ship.cell, enemy.cell, (radius - 1).max(1), station)
                .or_else(|| firing_water(ship.cell, enemy.cell, radius, station))
            {
                stations.insert(at);
                orders.attack_move(state, &[ship], at);
                return false;
            }
        }
        if let Some(u) = ward {
            let leash = (radius / 2).max(2);
            // Aim a few cells ahead of the launcher. Stopping at the
            // current position leaves the escort one survey behind it.
            if profiles.get(u.type_id).is_some_and(escorts::battery)
                && let Some(goal) = state.orders.get(&u.id)
                    .filter(|o| matches!(o.kind, MOVE | ATTACK_MOVE))
                    .map(|o| decode_cell_key(o.target))
                && distance_sq(goal, u.cell) > 36
            {
                let ahead = toward(u.cell, goal, leash.min(4));
                if distance_sq(ship.cell, ahead) > 4
                    && let Some(at) = firing_water(ship.cell, ahead, 2, |at| {
                        at != u.cell && wet(at) && !stations.contains(&at)
                            && exposure(at) == 0 && safe_course(ship.cell, at, &threats, wet)
                    })
                {
                    stations.insert(at);
                    escorts.insert(u.id);
                    orders.move_to_exact(state, ship, at);
                    return false;
                }
            }
            if distance_sq(ship.cell, u.cell) <= leash*leash {
                escorts.insert(u.id);
                if ship.mission == Some(MissionType::Move) {
                    orders.push([Command::Stop { entity_id: ship.id }]);
                    state.orders.remove(&ship.id);
                }
                return false;
            }
            if let Some(at) = firing_water(ship.cell, u.cell, leash - 1, |at| {
                at != u.cell && wet(at) && !stations.contains(&at) && exposure(at) == 0
                    && safe_course(ship.cell, at, &threats, wet)
            }) {
                stations.insert(at);
                orders.move_to_exact(state, ship, at);
                escorts.insert(u.id);
                return false;
            }
        }
        true
    });
}

// Chase a moving transport on an intercept course. Use only its current
// heading, never an opponent's destination. Yield to rescue, local combat
// and escape orders. Once in range use the engine's normal attack.
pub(super) fn intercept_ferry(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, ship: &Own,
) -> bool {
    if orders.held(ship.id) || ship.docked || ship.mission == Some(MissionType::Enter) { return false; }
    let Some(p) = profiles.get(ship.type_id).filter(|p| p.hits_ships && !p.parasite
        && !sonar::needs_screen(p) && p.speed > 0 && ship.hp > p.hp/2) else {return false};
    let current = sim.entities().attack_target_of(ship.id).and_then(|t|t.object_id());
    let Some(target) = view.contacts().filter(|e| e.kind==Kind::Transport && !e.invulnerable
        && distance_sq(ship.cell,e.cell)<=18*18 && counterbattery::same_sea(sim,ship.cell,e.cell)
        && profiles.get(e.type_id).is_some_and(|q| !q.flies && p.rate_vs(q)>0)
        && (current==Some(e.id) || !e.cargo.is_empty() || distance_sq(ship.cell,e.cell)<=10*10))
        .min_by_key(|e| (current!=Some(e.id),distance_sq(ship.cell,e.cell),e.id))
    else {return false};
    let Some(gun)=selected_weapon(sim,rules,ship,target) else {return false};
    if gun.never_use || gun.range_leptons < 256 || gun.range_leptons > 24*256 {return false;}
    if view.contacts().any(|e| e.kind==Kind::Naval && profiles.get(e.type_id).is_some_and(|q|
        q.rate_vs(p)>0 && distance_sq(e.cell,ship.cell)<=(q.ground_range.clamp(0,100)+2).pow(2)))
    {return false;}
    if contacts::in_range(Some(gun),ship,target) {
        if current!=Some(target.id) || ship.mission!=Some(MissionType::Attack) {
            orders.attack(state,&[ship],target);
        }
        return true;
    }
    let frame = sim.session().binary_frame();
    if !sim.entities().get(target.id).is_some_and(|e| e.navigation.nav_com().is_some()) {return false;}
    let Some(facing) = sim.entities().body_facing_byte(target.id,frame) else {return false};
    let (dx,dy) = vera20k_util::util::direction::delta_from_facing(facing);
    let arcs = coastal_fire(view,profiles,p);
    let wet = |at|counterbattery::same_sea(sim,ship.cell,at);
    let gap = isqrt(distance_sq(ship.cell,target.cell)) - gun.range_leptons/256;
    for n in (1..=(gap+3).clamp(2,7)).rev() {
        let (Some(x),Some(y)) = (target.cell.0.checked_add_signed((dx*n) as i16),
            target.cell.1.checked_add_signed((dy*n) as i16)) else {continue};
        let at=(x,y);
        if distance_sq(at,ship.cell)<=4 || !wet(at) || !safe_course(ship.cell,at,&arcs,wet)
            || !safe_course(target.cell,at,&arcs,wet) {continue;}
        // Finish a useful leg before recomputing its endpoint.
        if ship.mission==Some(MissionType::Move)
            && let Some(crate::sim::components::NavTargetRef::Cell{rx,ry}) =
                sim.entities().get(ship.id).and_then(|e| e.navigation.nav_com())
            && distance_sq((rx,ry),at)<=25 && distance_sq(ship.cell,(rx,ry))>4
            && safe_course(ship.cell,(rx,ry),&arcs,wet)
        {return true;}
        orders.move_to_exact(state,ship,at);
        return true;
    }
    false
}

pub(super) fn raider(ship: &Profile) -> bool {
    ship.kind == Kind::Naval
        && !ship.underwater
        && ship.hits_land
        && ship.rate_vs_buildings() > 0
        && ship.speed > 0
        && (4..crate::sim::ai_tower_caps::SIEGE_RANGE).contains(&ship.ground_range)
}

type FireArc = ((u16, u16), i32);

fn coastal_fire(view: &View, profiles: &Profiles, ship: &Profile) -> Vec<FireArc> {
    firing_arcs(view, profiles, ship, false)
}

pub(super) fn firing_arcs(view: &View, profiles: &Profiles, ship: &Profile, shore_only: bool) -> Vec<FireArc> {
    let margin = if ship.hits_air() { 2 } else { 1 };
    batteries(view, profiles, ship, shore_only)
        .map(|(at, reach, _)| (at, reach + margin))
        .collect()
}

pub(super) fn batteries<'a>(
    view: &'a View, profiles: &'a Profiles, ship: &'a Profile, shore_only: bool,
) -> impl Iterator<Item = ((u16, u16), i32, i64)> + 'a {
    view.contacts()
        .filter(move |e| !shore_only || e.kind.building() || matches!(e.kind, Kind::Infantry | Kind::Vehicle))
        .filter_map(move |e| shore_fire(profiles, ship, e))
}

pub(super) fn shore_fire(
    profiles: &Profiles, ship: &Profile, e: &Seen,
) -> Option<((u16, u16), i32, i64)> {
    let hull = profiles.get(e.type_id)?;
    let gun = e.cargo.first().filter(|_| hull.gunner)
        .and_then(|&id| profiles.part(Part::Gunner(e.type_id, id)))
        .unwrap_or(hull);
    let riders = e.cargo.iter().filter(|_| hull.open_topped || hull.occupy_fire)
        .filter_map(|&id| profiles.part(Part::Rider(e.type_id, id)));
    let mut reach = 0;
    let mut rate = 0i64;
    for weapon in std::iter::once(gun).chain(riders) {
        if weapon.hits_ships && weapon.ground_range > 0 {
            let damage = weapon.rate_vs(ship);
            if damage > 0 {
                reach = reach.max(weapon.ground_range);
                rate = rate.saturating_add(damage);
            }
        }
    }
    (reach > 0).then_some((e.cell, reach.min(64), rate))
}

// Keep a moving ship on its existing course through a short stretch of
// light fire. Count simultaneous guns and diagonal travel. Never use this
// exception to choose a firing station, start a crossing or cancel a retreat.
fn affordable_passage(
    from: (u16, u16), to: (u16, u16), speed: i32, hp: i32,
    guns: &[((u16, u16), i32, i64)], margin: i32, wet: impl Fn((u16, u16)) -> bool,
) -> bool {
    let n = u32::from(from.0.abs_diff(to.0).max(from.1.abs_diff(to.1)));
    let pace = i64::from(vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed));
    if pace <= 0 || n == 0 || guns.iter().any(|&(g, r, _)| distance_sq(to, g) <= (r + margin).pow(2)) {
        return false;
    }
    let mut prev = from;
    let mut damage = 0i64;
    for i in 1..=n.min(16) {
        let axis = |a: u16, b: u16| ((u32::from(a) * (n-i) + u32::from(b) * i + n/2) / n) as u16;
        let at = (axis(from.0, to.0), axis(from.1, to.1));
        if !wet(at) {
            return false;
        }
        let length = if at.0 != prev.0 && at.1 != prev.1 { 362 } else { 256 };
        let frames = (length + pace - 1) / pace;
        let mut clear = true;
        for &(g, r, rate) in guns {
            if distance_sq(prev, g) <= (r + margin).pow(2) {
                damage = damage.saturating_add(rate.saturating_mul(frames));
            }
            clear &= distance_sq(at, g) > (r + margin).pow(2);
        }
        // Rates are thousandths of a hit point per frame. Spend at most
        // one fifth of the remaining health on a single passage.
        if damage > i64::from(hp) * 200 {
            return false;
        }
        if clear {
            return true;
        }
        prev = at;
    }
    false
}

#[test]
fn a_light_crossing_is_cheaper_than_turning_back_under_fire() {
    let gun = ((76, 103), 5, 720);
    let cross = |to, hp, guns: &[_]| affordable_passage((72, 105), to, 6, hp, guns, 1, |_| true);
    assert!(cross((57, 78), 600, &[gun]));
    assert!(!cross((73, 103), 600, &[gun]));
    assert!(!cross((57, 78), 60, &[gun]));
    assert!(!cross((57, 78), 600, &[gun; 8]));
    assert!(!affordable_passage((72, 105), (57, 78), 6, 600, &[gun], 1, |_| false));
}

// Check the same tile window as the engine's level projectile collision.
// The closest navigable water is not necessarily a clear firing lane.
fn lane(from: (u16, u16), to: (u16, u16), open: impl Fn((u16, u16)) -> bool) -> bool {
    // A level projectile can clip the shore on either side of a
    // corner. The thin sonar ray excludes cells touched at a corner.
    let dx = i64::from(to.0)-i64::from(from.0);
    let dy = i64::from(to.1)-i64::from(from.1);
    (from.0.min(to.0)..=from.0.max(to.0)).all(|x| {
        (from.1.min(to.1)..=from.1.max(to.1))
            .all(|y| {
                let cross=(i64::from(x)-i64::from(from.0))*dy - (i64::from(y)-i64::from(from.1))*dx;
                (x,y)==from || 2*cross.abs()>dx.abs()+dy.abs() || open((x,y))
            })
    })
}

pub(super) fn selected_weapon<'a>(sim: &Simulation, rules: &'a RuleSet, ship: &Own, enemy: &Seen)
    -> Option<&'a crate::rules::weapon_type::WeaponType> {
    weapon_between(sim, rules, ship.id, enemy.id)
}

pub(super) fn weapon_between<'a>(sim: &Simulation, rules: &'a RuleSet, attacker: u64, target: u64)
    -> Option<&'a crate::rules::weapon_type::WeaponType> {
    use crate::sim::combat::{TargetKind, combat_weapon};
    let ent = sim.entities().get(attacker)?;
    let ty = sim.interner().object_type(ent.type_ref(), rules)?;
    let facts = combat_weapon::attacker_facts(ent, sim.entities().mission(attacker)?, ty);
    let (_, selected) = combat_weapon::select_weapon_against_in_query(
        rules,
        ent,
        ty,
        &facts,
        Some(&TargetKind::Entity(target)),
        sim.entities(),
        sim.terrain_objects(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.interner(),
        sim.resolved_terrain().map(crate::map::resolved_terrain::NativeCellQuery::canonical).as_ref(),
        Some(sim.house_alliances()),
    )?;
    Some(selected?.weapon)
}

fn naval_weapon(sim: &Simulation, rules: &RuleSet, ship: &Own, enemy: &Seen) -> Option<(i32, bool)> {
    let gun=selected_weapon(sim,rules,ship,enemy)?;
    (gun.range_leptons >= 256).then_some(((gun.range_leptons / 256).min(24),
        rules.weapon_projectile(gun).is_some_and(|p| p.level)))
}

// A moving target can take a torpedo around a headland after launch.
// Wait two firing cycles plus travel before trying a different bearing.
pub(super) fn stalled_shot(last: &mut (u64,i32,u32), target: u64, hp: i32, frame: u32, rof: i32) -> bool {
    if target != last.0 || hp < last.1 {
        *last=(target,hp,frame);
    }
    let delay = (rof.max(1) as u32).saturating_mul(2).saturating_add(90);
    if frame.saturating_sub(last.2) < delay {return false;}
    *last=(target,hp,frame);
    true
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn change_bearing_only_after_a_sustained_failed_engagement() {
    let mut last=(42,600,0);
    assert!(!stalled_shot(&mut last,42,600,180,60));
    assert!(!stalled_shot(&mut last,42,300,210,60));
    assert!(stalled_shot(&mut last,42,300,420,60));
    assert!(!stalled_shot(&mut last,43,300,630,60));
}

// A blocked shot is handled here even when there is no firing cell.
// Returning false in that case would immediately reissue the same attack.
fn open_torpedo(from: (u16,u16), to: (u16,u16), range: i32,
    open: impl Fn((u16,u16))->bool) -> bool {
    distance_sq(from,to) <= range.clamp(1,24).pow(2) && lane(from,to,open)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn an_alternative_torpedo_must_be_clear_and_in_range() {
    let water = |cell| cell != (20,21);
    assert!(!open_torpedo((20,20),(20,24),5,water));
    assert!(!open_torpedo((20,20),(26,20),5,water));
    assert!(open_torpedo((20,20),(25,20),5,water));
}

// Keep the target and the firing position together. The engine clears
// the attack target on Move, so a new interception would otherwise
// cancel the turn before the ship has even left its cell.
pub(super) const TORPEDO_LANE: u8 = 51;

pub(super) fn changing_lane(order: &LastOrder, ship: &Own, frame: u32) -> bool {
    order.kind == TORPEDO_LANE && frame.saturating_sub(order.frame) < 180
        && ship.mission == Some(MissionType::Move) && ship.cell != decode_cell_key(order.target)
}

fn finish_turn(
    sim: &Simulation, rules: &RuleSet, view: &View, state: &ArmyState,
    ship: &Own, guns: &[FireArc],
) -> bool {
    let Some(order) = state.orders.get(&ship.id).filter(|o| changing_lane(o, ship, view.frame))
        else { return false };
    let Some(&(id, hp, since)) = state.torpedo_watch.get(&ship.id) else { return false };
    let Some(enemy) = view.contact(id) else { return false };
    if since != order.frame || enemy.invulnerable || enemy.hp <= 0
        || crate::sim::commander_bridge::strike_sheltered(sim, rules, id) {
        return false;
    }
    let Some((range, true)) = naval_weapon(sim, rules, ship, enemy) else { return false };
    let Some(map) = sim.resolved_terrain() else { return false };
    let open = |(x, y)| map.cell(x, y).is_some_and(|c| map.tile_is_water_set(c.final_tile_index));
    let at = decode_cell_key(order.target);
    if !open_torpedo(at, enemy.cell, range, open) || !clear_water(at, guns)
        || !safe_course(ship.cell, at, guns, |c| counterbattery::same_sea(sim, ship.cell, c)) {
        return false;
    }
    // Take a shot if the fight has moved and our current bearing works.
    !open_torpedo(ship.cell, enemy.cell, range, open)
        || (enemy.hp >= hp && distance_sq(at, ship.cell) > 1)
}

// True if the caller should suppress its original attack.
#[allow(clippy::too_many_arguments)]
pub(super) fn clear_shot(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    ship: &Own,
    enemy: &Seen,
) -> bool {
    if !matches!(enemy.kind, Kind::Naval | Kind::Transport) || distance_sq(ship.cell, enemy.cell) > 24 * 24 {
        return false;
    }
    let Some((range,true)) = naval_weapon(sim, rules, ship, enemy) else {
        return false;
    };
    // Do not continually move the firing position during a long pursuit.
    if distance_sq(ship.cell,enemy.cell)>(range+1).pow(2) {return false;}
    let (Some(map), Some(hull)) = (sim.resolved_terrain(), profiles.get(ship.type_id)) else {
        return false;
    };
    let open = |(x, y)| {
        map.cell(x, y)
            .is_some_and(|c| map.tile_is_water_set(c.final_tile_index))
    };
    let firing = ship.mission == Some(MissionType::Attack)
        && distance_sq(ship.cell,enemy.cell)<=range*range
        && sim.entities().attack_target_of(ship.id).and_then(|t|t.object_id())==Some(enemy.id);
    if !firing {state.torpedo_watch.remove(&ship.id);}
    let stalled = firing && selected_weapon(sim,rules,ship,enemy).is_some_and(|weapon| {
        let last = state.torpedo_watch.entry(ship.id).or_insert((enemy.id,enemy.hp,view.frame));
        stalled_shot(last,enemy.id,enemy.hp,view.frame,weapon.rof)
    });
    let blocked = !lane(ship.cell, enemy.cell, open);
    if !stalled && !blocked {
        return false;
    }
    let guns = firing_arcs(view, profiles, hull, true);
    let wet = |c| counterbattery::same_sea(sim, ship.cell, c);
    if let Some(dest) = firing_water(ship.cell, enemy.cell, range, |at| {
        at != enemy.cell && at != ship.cell
            && (!stalled || distance_sq(at,ship.cell)>=5)
            && distance_sq(at,ship.cell)<=(range+3).min(14).pow(2)
            && open(at)
            && wet(at)
            && lane(at, enemy.cell, open)
            && clear_water(at, &guns)
            && safe_course(ship.cell, at, &guns, &wet)
    }) {
        if orders.issue(state, &[ship], TORPEDO_LANE, cell_key(dest), None, |entity_id|
            Command::Move { entity_id, target_rx: dest.0, target_ry: dest.1 })
        {
            state.torpedo_watch.insert(ship.id, (enemy.id, enemy.hp, view.frame));
        }
        return true;
    }
    // Do not pursue a second target. Switch only to a ship that the
    // selected weapon can hit now, leaving its budget for other shooters.
    if let Some(other) = view.contacts().filter(|e| {
        e.id != enemy.id && matches!(e.kind,Kind::Naval | Kind::Transport)
            && orders.needs_fire(e) && distance_sq(ship.cell,e.cell)<=24*24
            && naval_weapon(sim,rules,ship,e).is_some_and(|(r,level)|
                level && open_torpedo(ship.cell,e.cell,r,open))
    }).min_by_key(|e|(orders.remaining_hp(e), distance_sq(ship.cell,e.cell),e.id)) {
        if let Some(p)=profiles.get(other.type_id) {
            orders.assign_damage(other,objective::damage_in_reach(
                sim,ship,hull,other,p,distance_sq(ship.cell,other.cell)));
        }
        orders.attack(state,&[ship],other);
        return true;
    }
    if blocked && firing {
        orders.push([Command::Stop{entity_id:ship.id}]);
        state.orders.remove(&ship.id);
    }
    blocked
}

use crate::sim::commander_bridge::anti_sub_patrol_radius;

pub(super) fn approach_cell(from: (u16, u16), target: (u16, u16), radius: i32) -> (u16, u16) {
    let at = toward(target, from, radius);
    if distance_sq(at, target) <= radius * radius {
        at
    } else {
        toward(target, from, (radius - 1).max(0))
    }
}

// A remote launch report should not pull a gun away from a surface
// duel. A contact already within patrol radius can still be attacked.
pub(super) fn local_gun_target(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles, ship: &Own,
) -> bool {
    let Some(enemy) = sim.entities().attack_target_of(ship.id)
        .and_then(|t| t.object_id()).and_then(|id| view.contact(id)) else { return false };
    enemy.kind == Kind::Naval && !enemy.invulnerable && enemy.hp > 0
        && profiles.get(enemy.type_id).is_some_and(|p| !p.underwater)
        && selected_weapon(sim, rules, ship, enemy).is_some_and(|w| !w.spawner && w.damage > 0)
        && contacts::in_range(selected_weapon(sim, rules, ship, enemy), ship, enemy)
        && !crate::sim::commander_bridge::strike_sheltered(sim, rules, enemy.id)
}

// Anti-submarine aircraft have their own launch and rearm cycle. Their
// parent's ordinary gun gives neither the launch range nor readiness.
// While the aircraft is away the deck gun can keep firing. Never
// approach a structure or interrupt a launch to take this shot.
fn fire_from_station(sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, ship: &Own, hull: &Profile) {
    if !raider(hull) || local_gun_target(sim, rules, view, profiles, ship)
        || exposed(view, profiles, hull, ship.cell) { return; }
    let current = sim.entities().attack_target_of(ship.id).and_then(|t| t.object_id());
    let victim = view.contacts().filter_map(|e| {
        if !e.kind.building() || e.invulnerable || e.hp <= 0 || !orders.needs_fire(e)
            || distance_sq(ship.cell,e.cell) > hull.ground_range.clamp(1,64).pow(2) {return None;}
        let p = profiles.get(e.type_id)?;
        if p.is_wall || p.is_insignificant || p.capturable_tech || hull.rate_vs(p) <= 0 {return None;}
        let w = selected_weapon(sim,rules,ship,e)?;
        if w.spawner || w.never_use || w.damage <= 0 || !contacts::in_range(Some(w), ship, e) {return None;}
        let strategic = sim.interner().object_type(e.type_id, rules)
            .is_some_and(|ty| profiles.offensive_sw_plan_indices().contains(&ty.base_plan_type_index));
        Some(((strategic, current == Some(e.id), building_worth(profiles,e.type_id), std::cmp::Reverse(e.id)), e))
    }).max_by_key(|x|x.0);
    if let Some((_, e)) = victim {
        orders.attack(state, &[ship], e);
    }
}

fn patrol_aircraft(
    sim: &Simulation, rules: &RuleSet, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, ship: &Own, hull: &Profile,
) -> bool {
    use crate::sim::combat::{self, TargetKind, line_of_fire};
    use crate::sim::spawn_manager::SpawnSlotState;
    let Some(manager) = sim.spawn_manager(ship.id) else { return false };
    let Some(wing) = sim.interner().object_type(manager.spawn_type(),rules) else {return false};
    if manager.slots().is_empty() || wing.missile_spawn
        || !profiles.get(manager.spawn_type()).is_some_and(|p|p.only_submerged)
        || !wing.weapon_list.iter().flatten().any(|id| rules.weapon(id)
            .is_some_and(|w| !w.never_use && w.damage>0)) {
        return false;
    }
    // Use the weapon that can actually hit this ship. A launcher
    // may reach shore targets much farther away than its torpedoes.
    let sea_arcs = || {
        let mut guns = firing_arcs(view, profiles, hull, true);
        for e in view.contacts().filter(|e| e.kind == Kind::Naval) {
            let Some(gun) = profiles.get(e.type_id) else { continue };
            if !gun.hits_ships || gun.rate_vs(hull) <= 0 { continue; }
            let Some(w) = weapon_between(sim, rules, e.id, ship.id) else { continue };
            if w.never_use || w.range_leptons <= 0 { continue; }
            let r = ((w.range_leptons + 255) / 256).clamp(1, 64);
            // A pursuer can close a cell before the next decision.
            // In that case open enough space to recover the aircraft
            // without a fresh one-cell dodge every turn.
            let chasing = sim.entities().attack_target_of(e.id)
                .and_then(|t| t.object_id()) == Some(ship.id);
            let margin = if chasing && gun.speed > 0 { 3 } else { 1 };
            guns.push((e.cell, r + margin));
        }
        guns
    };
    // An Attack can be a long pursuit. End it just like a move once
    // the hull is clear. Keep shooting at targets already in reach.
    if manager.slots().iter().any(|s| s.state() == SpawnSlotState::ComingHome)
        && !manager.slots().iter().any(|s| s.state() == SpawnSlotState::ReadyDocked)
    {
        let guns = sea_arcs();
        if let Some(at) = escape(ship.cell, &guns, |at|
            counterbattery::same_sea(sim, ship.cell, at))
        {
            orders.move_to_exact(state, ship, at);
        } else {
            fire_from_station(sim, rules, view, profiles, state, orders, ship, hull);
            if state.orders.get(&ship.id).is_some_and(|o| o.kind == ATTACK
                && view.contact(o.target).is_some_and(|e| e.kind.building() && contacts::in_range(selected_weapon(sim, rules, ship, e), ship, e))) {
                return true;
            }
            let chasing = ship.mission == Some(MissionType::Attack)
                && sim.entities().attack_target_of(ship.id).and_then(|t| t.object_id())
                    .and_then(|id| view.contact(id)).is_none_or(|e|
                        selected_weapon(sim, rules, ship, e).is_none_or(|w| w.spawner
                            || distance_sq(ship.cell, e.cell) > (w.range_leptons / 256).clamp(0, 64).pow(2)));
            if chasing || matches!(ship.mission, Some(MissionType::Move | MissionType::AttackMove)) {
                orders.push([Command::Stop { entity_id: ship.id }]);
                state.orders.remove(&ship.id);
            }
        }
        return true;
    }
    let assigned = manager.current_target().and_then(|t| t.object_id())
        .or_else(|| state.orders.get(&ship.id).filter(|o|o.kind==ATTACK).map(|o|o.target));
    let armed=manager.slots().iter().filter(|s|s.state()==SpawnSlotState::ReadyDocked).count();
    let ready = armed > 0;
    let contact = view.contacts().filter_map(|e|{
        let dist=distance_sq(ship.cell,e.cell);
        if e.kind!=Kind::Naval || e.invulnerable || (ready && !orders.needs_fire(e)) {return None;}
        let enemy=profiles.get(e.type_id)?;
        if !enemy.underwater || !counterbattery::same_sea(sim,ship.cell,e.cell)
            || crate::sim::commander_bridge::strike_sheltered(sim,rules,e.id) {return None;}
        let urgent = counterbattery::urgency(e, view, profiles) >= 2;
        if dist > 24 * 24 && !urgent { return None; }
        let gun=selected_weapon(sim,rules,ship,e)?;
        if !gun.spawner || gun.never_use {return None;}
        let attacked=sim.entities().attack_target_of(e.id).and_then(|t|t.object_id())==Some(ship.id);
        let payload = wing.weapon_list.iter().flatten().filter_map(|id| {
            let w=rules.weapon(id)?;
            if w.never_use || w.damage<=0 {return None;}
            let factor = *rules.weapon_warhead(w)?.verses_f64.get(enemy.armor)?;
            let blow = i64::from(w.damage)*i64::from(w.burst.max(1))*i64::from(wing.ammo.max(1));
            Some((blow as f64*factor).round() as i64)
        }).max().filter(|&d|d>0)?;
        Some(((!attacked,!urgent,assigned!=Some(e.id),dist,e.id),e,gun,payload))
    }).min_by_key(|(key,_,_,_)| *key);
    let Some((_,enemy,launcher,payload))=contact else {return false};
    let Some(mut r) = anti_sub_patrol_radius(sim.entities(), sim.interner(), rules, ship.id) else { return false };
    if launcher.range_leptons > 0 {
        r = r.min(launcher.range_leptons / 256);
    }
    let dist = distance_sq(ship.cell, enemy.cell);
    let wet=|at|counterbattery::same_sea(sim,ship.cell,at);
    if !ready {
        if assigned != Some(enemy.id) && dist > (r + 2) * (r + 2) {
            return false;
        }
        let guns=sea_arcs();
        if let Some(at)=escape(ship.cell,&guns,wet) {
            orders.move_to_exact(state,ship,at);
        } else if matches!(ship.mission,Some(MissionType::Move|MissionType::AttackMove))
            && !state.orders.get(&ship.id).is_some_and(|last| last.kind==MOVE
                && distance_sq(enemy.cell,decode_cell_key(last.target))>=distance_sq(enemy.cell,ship.cell)) {
            orders.push([Command::Stop{entity_id:ship.id}]);
            state.orders.remove(&ship.id);
        } else {
            fire_from_station(sim, rules, view, profiles, state, orders, ship, hull);
        }
        return true;
    }
    let Some(terrain)=sim.resolved_terrain() else {return false};
    let target=TargetKind::Entity(enemy.id);
    if dist <= r * r && combat::can_fire_at_target(sim.entities(),sim.terrain_objects(),sim.overlay_grid(),
        sim.session().binary_frame(),rules,sim.interner(),ship.id,&target,terrain,Some(sim.house_alliances()),
        &line_of_fire::LineOfFireInputs{
            overlay_grid:sim.overlay_grid(),overlay_registry:None,alliances:Some(sim.house_alliances()),
            buildings:Some(line_of_fire::CellBuildings::of(sim.occupancy(),sim.entities())),
        }) {
        orders.attack(state,&[ship],enemy);
        orders.assign_damage(enemy,payload.saturating_mul(armed as i64));
        return true;
    }
    if r > 0 && dist > r * r {
        if local_gun_target(sim, rules, view, profiles, ship) {
            return false;
        }
        let at = approach_cell(ship.cell, enemy.cell, r);
        let urgent = counterbattery::urgency(enemy, view, profiles) >= 2;
        let guns = sea_arcs();
        let safe = |cell| wet(cell) && guns.iter()
            .all(|&(gun, reach)| distance_sq(cell, gun) >= reach * reach)
            && safe_course(ship.cell, cell, &guns, |_| true);
        // In an emergency the engine can sail around an island to a
        // launch position on the same sea. Never attack from out of range.
        let post = if safe(at) && safe_course(ship.cell, at, &guns, wet) {
            Some(at)
        } else if urgent {
            firing_water(ship.cell, enemy.cell, r, safe)
        } else {
            None
        };
        if let Some(post) = post {
            orders.move_to_exact(state, ship, post);
            return true;
        }
    }
    false
}


pub(super) fn reposition(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    ship: &Own,
) -> bool {
    if ship.docked || ship.invulnerable || orders.held(ship.id) {
        return false;
    }
    let Some(hull) = profiles
        .get(ship.type_id)
        .filter(|p| p.speed > 0 && (p.hits_ships || p.rate_vs_buildings()>0 || p.hits_air()))
    else {
        return false;
    };
    let guns = firing_arcs(view, profiles, hull, true);
    // Moving threats can change the nearest safe cell every survey.
    // Let the hull finish turning if its current heading still gains room.
    let wet = |at| counterbattery::same_sea(sim, ship.cell, at)
        && !orders.blocks_ground_cell(at,false);
    if evading(state, ship, view.frame) {
        let dest = decode_cell_key(state.orders[&ship.id].target);
        if sim.entities().get(ship.id).and_then(|e|e.navigation.nav_com())
            == Some(crate::sim::components::NavTargetRef::cell(dest.0,dest.1))
            && safe_course(ship.cell,dest,&guns,wet)
        {
            return true;
        }
    }
    if ship.hp > hull.hp / 2 && !clear_water(ship.cell, &guns)
        && !evading(state, ship, view.frame)
        && matches!(ship.mission, Some(MissionType::Move | MissionType::Attack))
        && let Some(live) = sim.entities().get(ship.id)
        && live.foot_speed.speed_fraction_is_positive()
        && let Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) = live.navigation.nav_com()
        && affordable_passage(ship.cell, (rx, ry), hull.speed, ship.hp,
            &batteries(view, profiles, hull, true).collect::<Vec<_>>(),
            if hull.hits_air() { 2 } else { 1 }, wet)
    {
        return true;
    }
    if let Some(dest) = exit_course(ship.cell, &guns, wet) {
        break_away(orders, state, ship, dest);
        return true;
    }
    // End the engine pursuit too. Merely skipping a new Attack
    // leaves the old one following a faster escort indefinitely.
    if ship.mission == Some(MissionType::Attack)
        && let Some(e) = sim.entities().attack_target_of(ship.id).and_then(|t| t.object_id())
            .and_then(|id| view.contact(id))
        && flotilla::outrun(view, profiles, ship, hull, e,
            sim.entities().get(e.id).and_then(|unit| unit.navigation.nav_com()),
            || contacts::in_range(selected_weapon(sim, rules, ship, e), ship, e))
        && !view.contacts().any(|other| other.kind == Kind::Naval && !other.invulnerable
            && profiles.get(other.type_id).is_some_and(|p| counterbattery::hunter(hull,p))
            && contacts::in_range(selected_weapon(sim, rules, ship, other), ship, other))
    {
        orders.push([Command::Stop { entity_id: ship.id }]);
        state.orders.remove(&ship.id);
        return true;
    }
    if finish_turn(sim, rules, view, state, ship, &guns) {
        return true;
    }
    // A ground attack can be accepted as a command and then dropped
    // by the ship on the next frame. Resolve the firing cell before
    // another pressure or patrol pass selects the same building.
    if raider(hull) && sim.entities().attack_target_of(ship.id).is_none()
        && let Some(last) = state.orders.get(&ship.id)
        && last.kind == ATTACK && view.frame.saturating_sub(last.frame) <= 120
        && let Some(site) = view.contact(last.target).filter(|e| e.kind.building() && !e.invulnerable)
        && let Some(gun) = selected_weapon(sim, rules, ship, site)
        && !gun.spawner && !gun.never_use && gun.range_leptons >= 256 && gun.damage > 0
        && !view.contacts().any(|e| e.kind == Kind::Naval
            && contacts::in_range(selected_weapon(sim,rules,ship,e), ship,e))
    {
        let arcs = coastal_fire(view,profiles,hull);
        let taken = claimed_water(sim, view, profiles, orders, ship);
        let reach = (gun.range_leptons / 256).clamp(1,24);
        if let Some(at) = closer_shot(ship.cell, site.cell, reach, gun.minimum_range_leptons, &arcs, &taken, wet) {
            orders.move_to_exact(state, ship, at);
            return true;
        }
        // Center-to-center range can round in our favor while the engine
        // drops the shot. Try a nearby alternative from safe water.
        let other = view.contacts().filter_map(|e| {
            if !e.kind.building() || e.id == site.id || e.invulnerable
                || distance_sq(ship.cell, e.cell) > (reach + 6).pow(2) {
                return None;
            }
            let target = profiles.get(e.type_id)?;
            if target.is_wall || target.is_insignificant || target.capturable_tech
                || hull.rate_vs(target) <= 0 {
                return None;
            }
            let weapon = selected_weapon(sim, rules, ship, e)?;
            if weapon.spawner || weapon.never_use || weapon.damage <= 0
                || weapon.range_leptons < 256 { return None; }
            let at = opening(ship.cell, e.cell, weapon.range_leptons / 256, &arcs, &taken, wet)?;
            if !outside_minimum(at, e.cell, weapon.minimum_range_leptons) {
                return None;
            }
            Some((distance_sq(ship.cell,at), std::cmp::Reverse(building_worth(profiles,e.type_id)),e.id,at))
        }).min();
        if let Some((_,_,id,at)) = other && let Some(target) = view.contact(id) {
            if at == ship.cell { orders.attack(state, &[ship], target); }
            else { orders.move_to_exact(state, ship, at); }
        }
        return true;
    }
    if patrol_aircraft(sim,rules,view,profiles,state,orders,ship,hull) {
        return true;
    }
    if sea_pressure(sim,rules,view,profiles,ship,hull,state,orders,guns) {
        return true;
    }
    ship.mission == Some(MissionType::Attack)
        && sim
            .entities()
            .attack_target_of(ship.id)
            .and_then(|t| t.object_id())
            .and_then(|id| view.contact(id))
            .is_some_and(|e| clear_shot(sim, rules, view, profiles, state, orders, ship, e))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn torpedoes_need_an_open_lane_even_in_one_connected_sea() {
    let open = |at| at != (31, 30);
    assert!(!lane((28, 30), (34, 30), open));
    assert!(!lane((28, 29), (34, 31), open));
    assert!(lane((28, 33), (34, 30), open));
    assert!(!lane((34, 30), (28, 30), open));
    assert!(!lane((2,2),(6,6),|c|c!=(3,4)));
    assert!(!lane((6,6),(2,2),|c|c!=(4,3)));
    assert!(lane((2,2),(6,6),|c|c!=(4,2)));
}

pub(super) fn shore_blocked(view:&View, profiles:&Profiles, hull:&Profile, from:(u16,u16),to:(u16,u16))->bool {
    let guns=firing_arcs(view,profiles,hull,true);
    !guns.is_empty() && (!clear_water(to, &guns) || !safe_course(from,to,&guns,|_|true))
}

// A fleet tests thousands of overlapping rays from the same origin.
// Mark the shore batteries once. Stopping inside a firing radius is
// unsafe. An escaping ship may cross it if it gets no closer to the gun.
struct ShoreFire {
    width: usize,
    cells: Vec<u8>,
}

impl ShoreFire {
    fn prepare(from: (u16,u16), guns: &[FireArc]) -> Option<Self> {
        let size = |x: u16,r: i32| usize::from(x) + r.max(0) as usize + 1;
        let width = guns.iter().map(|&((x,_),r)|size(x,r)).max()?;
        let height = guns.iter().map(|&((_,y),r)|size(y,r)).max()?;
        let len = width.checked_mul(height)?;
        if len > 4_194_304 { return None; }
        let mut cells=vec![0u8;len];
        for &(at,r) in guns {
            let stop = r*r;
            let cross = distance_sq(at,from).min(stop);
            let radius = u16::try_from(r).ok()?;
            for y in at.1.saturating_sub(radius)..=at.1.saturating_add(radius) {
                let row = usize::from(y)*width;
                for x in at.0.saturating_sub(radius)..=at.0.saturating_add(radius) {
                    let d=distance_sq((x,y),at);
                    if d <= stop {
                        let entry=&mut cells[row+usize::from(x)];
                        *entry=(*entry).max(if d < cross {2} else {1});
                    }
                }
            }
        }
        Some(Self{width,cells})
    }

    fn danger(&self, (x,y): (u16,u16)) -> u8 {
        if usize::from(x)>=self.width { return 0; }
        self.cells.get(usize::from(y)*self.width+usize::from(x)).copied().unwrap_or(0)
    }

    fn allows(&self, from: (u16,u16), at: (u16,u16)) -> bool {
        self.danger(at)==0 && safe_course(from,at,&[],|cell|self.danger(cell)<2)
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn shared_shore_grid_matches_per_ray_fire_checks() {
    let guns=[((1,2),6),((11,5),7),((14,18),4)];
    for from in [(1,1),(11,5),(26,23)] {
        let grid=ShoreFire::prepare(from,&guns).unwrap();
        for x in 0..30 {
            for y in 0..30 {
                let at=(x,y);
                assert_eq!(grid.allows(from,at), clear_water(at,&guns)
                    && safe_course(from,at,&guns,|_|true));
            }
        }
    }
}

pub(super) fn clear_water(at: (u16, u16), guns: &[FireArc]) -> bool {
    guns.iter().all(|&(gun, r)| distance_sq(at, gun) > r * r)
}

pub(super) fn exposed(view: &View, profiles: &Profiles, ship: &Profile, at: (u16, u16)) -> bool {
    raider(ship) && !clear_water(at, &coastal_fire(view, profiles, ship))
}

// Test the approach before ranking endpoints. A covered near bank
// does not rule out a shot from farther along the same stretch of coast.
// A hull can move past another ship. Only its final gun position must be free.
// Include orders accepted earlier this think, before navigation has applied them.
type WaterPosts = std::collections::BTreeSet<(u16, u16)>;

pub(super) fn claimed_water(
    sim: &Simulation, view: &View, profiles: &Profiles, orders: &Orders<'_>, ship: &Own,
) -> WaterPosts {
    use crate::sim::components::NavTargetRef;
    let hull = |id| profiles.get(id).is_some_and(|p| p.naval_vehicle || p.kind == Kind::Naval);
    let mut taken = WaterPosts::new();
    for unit in view.own.iter().filter(|u| u.id != ship.id && hull(u.type_id)) {
        taken.insert(unit.cell);
        if let Some(NavTargetRef::Cell { rx, ry }) =
            sim.entities().get(unit.id).and_then(|e| e.navigation.nav_com())
        {
            taken.insert((rx, ry));
        }
    }
    taken.extend(view.allies.iter().filter(|u| hull(u.type_id)).map(|u| u.cell));
    for order in orders.groups().iter().flatten() {
        if let Command::Move { entity_id, target_rx, target_ry } = order.payload
            && entity_id != ship.id
            && view.own.iter().any(|u| u.id == entity_id && hull(u.type_id))
        {
            taken.insert((target_rx, target_ry));
        }
    }
    taken.remove(&ship.cell);
    taken
}

fn opening(
    from: (u16, u16),
    target: (u16, u16),
    range: i32,
    guns: &[FireArc],
    taken: &WaterPosts,
    wet: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    firing_water(from, target, range, |at| {
        !taken.contains(&at) && wet(at) && clear_water(at, guns) && safe_course(from, at, guns, &wet)
    })
}

fn outside_minimum(at: (u16, u16), target: (u16, u16), minimum: i32) -> bool {
    i64::from(distance_sq(at, target)) * 256 * 256 >= i64::from(minimum.max(0)).pow(2)
}

// Exclude the failed origin before ranking water. A closer cell can
// still be in the same whole-cell range band as the rejected shot.
fn closer_shot(
    from: (u16, u16), target: (u16, u16), range: i32, minimum: i32, guns: &[FireArc],
    taken: &WaterPosts,
    wet: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    let old = distance_sq(from, target);
    firing_water(from, target, range, |at| {
        distance_sq(at, target) < old && outside_minimum(at, target, minimum)
            && !taken.contains(&at) && wet(at) && clear_water(at, guns)
            && safe_course(from, at, guns, &wet)
    })
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn retry_uses_a_closer_cell_even_in_the_same_range_band() {
    let wet = |c| matches!(c, (15,16) | (14,16));
    let target = (10,10);
    assert_eq!(opening((15,16),target,8,&[],&WaterPosts::new(),wet), Some((15,16)));
    assert_eq!(opening((15,16),target,7,&[],&WaterPosts::new(),wet), None);
    assert_eq!(closer_shot((15,16),target,8,0,&[],&WaterPosts::new(),wet), Some((14,16)));
    assert_eq!(closer_shot((15,16),target,8,0,&[((13,16),1)],&WaterPosts::new(),wet), None);
    assert_eq!(closer_shot((15,16),target,8,1900,&[],&WaterPosts::new(),wet), None);
}

// Sail beyond the edge of the firing arc. The nearest point outside
// it can be only one cell away, well inside the next step of a pursuer.
pub(super) fn exit_course(from: (u16, u16), guns: &[FireArc], wet: impl Fn((u16, u16)) -> bool) -> Option<(u16, u16)> {
    if !guns.iter().any(|&(gun, r)| distance_sq(from, gun) <= r * r) {
        return None;
    }
    let padded: Vec<_> = guns.iter().map(|&(gun, r)| (gun, r + 5)).collect();
    escape(from, &padded, &wet).or_else(|| escape(from, guns, wet))
}

#[test]
fn a_retreat_runs_past_the_nearest_safe_cell_without_retreating_early() {
    let guns = [((22, 20), 3)];
    let at = exit_course((20, 20), &guns, |_| true).unwrap();
    assert!(at.0 < 16 && distance_sq(at, guns[0].0) > 8 * 8);
    assert_eq!(exit_course((18, 20), &guns, |_| true), None);
    let post = escape_to((20,20), &guns, |_| true, |at| at == (16,21));
    assert_eq!(post, Some((16,21)));
    assert!(exit_course((20, 20), &guns, |c| c.0 >= 18).is_some());
}

// Withdraw from a closed gap. Prefer the nearest clear cell and
// make progress out of the overlapping arcs if none is close.
pub(super) fn escape(
    from: (u16, u16),
    guns: &[FireArc],
    wet: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    escape_to(from, guns, wet, |_| true)
}

fn escape_to(
    from: (u16,u16), guns: &[FireArc],
    wet: impl Fn((u16,u16)) -> bool, berth: impl Fn((u16,u16)) -> bool,
) -> Option<(u16,u16)> {
    let depth = |at| {
        guns.iter()
            .map(|&(gun, r)| (r * r + 1 - distance_sq(at, gun)).max(0))
            .sum::<i32>()
    };
    let start = depth(from);
    if start == 0 {
        return None;
    }
    let mut best = None;
    for y in from.1.saturating_sub(12)..=from.1.saturating_add(12) {
        for x in from.0.saturating_sub(12)..=from.0.saturating_add(12) {
            let at = (x, y);
            let d = depth(at);
            let key = (d, distance_sq(from, at), at);
            if d < start
                && best.is_none_or(|old| key < old)
                && berth(at) && wet(at)
                && safe_course(from, at, guns, &wet)
            {
                best = Some(key);
            }
        }
    }
    best.map(|(_, _, at)| at)
}

/// An undefended building a single destroyer can hit from connected water.
pub(crate) fn coastal_raid(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    ship: &Profile,
    origin: Option<((u16, u16), &WaterPosts)>,
) -> Option<(u64, (u16, u16))> {
    if !raider(ship) {
        return None;
    }
    let guns = coastal_fire(view, profiles, ship);
    let free = WaterPosts::new();
    let taken = origin.map_or(&free, |(_, taken)| taken);
    let from = origin.map(|(at, _)| at).or_else(|| {
        view.own
            .iter()
            .filter(|u| profiles.get(u.type_id).is_some_and(|p| p.naval_factory))
            .find_map(|u| zone_cell(sim, MovementZone::Water, u.cell))
    })?;
    let sea = reach_at(sim, MovementZone::Water, from)?;
    let map = sim.zone_grid()?.map_for(MovementZone::Water)?;
    view.seen
        .iter()
        .filter_map(|target| {
            let ty = profiles.get(target.type_id)?;
            if !target.kind.building()
                || target.invulnerable
                || ty.capturable_tech
                || ty.is_wall
                || ty.is_insignificant
                || ship.rate_vs(ty) <= 0
            {
                return None;
            }
            let at = opening(from, target.cell, ship.ground_range, &guns, taken, |(x, y)| {
                map.zone_at(x, y, MovementLayer::Ground) == sea.component()
            })?;
            Some((
                building_worth(profiles, target.type_id) * 100
                    / (30 + i64::from(isqrt(distance_sq(from, at)))),
                target.id,
                at,
            ))
        })
        .max_by_key(|(score, id, _)| (*score, std::cmp::Reverse(*id)))
        .map(|(_, id, at)| (id, at))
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
            if d <= i32::from(r).pow(2) {
                let key = (distance_sq(from, at), std::cmp::Reverse(d), at);
                if best.is_none_or(|old| key < old) && reachable(at) {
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
    rules: &RuleSet,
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
        lead_component(sim, rules, view, memory, profiles, tuning, state, orders, naval, buildings, log);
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
        lead_component(sim, rules, view, memory, profiles, tuning, state, orders, fleet, buildings, log);
        selected = selected.or(state.naval_target);
    }
    state.naval_target = selected;
}

#[allow(clippy::too_many_arguments)]
fn lead_component(
    sim: &Simulation,
    rules: &RuleSet,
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
    // Only uncommitted raiders reach this pass. Do not pull a screen off
    // a fleet for a remote building. Recheck nearby gaps for each hull.
    let mut remaining = Vec::new();
    for &unit in naval {
        if !tuning.next_gen {
            remaining.push(unit);
            continue;
        }
        if orders.held(unit.id) {
            continue;
        }
        let Some(ship) = profiles.get(unit.type_id).filter(|p| raider(p)) else {
            remaining.push(unit);
            continue;
        };
        let near = |e: &Seen| distance_sq(unit.cell, e.cell) <= (ship.ground_range + 8).pow(2);
        let bank = view.seen.iter().any(|e| {
            e.kind.building()
                && !e.invulnerable
                && near(e)
                && profiles.get(e.type_id).is_some_and(|p| {
                    !p.is_wall && !p.is_insignificant && !p.capturable_tech && ship.rate_vs(p) > 0
                })
        });
        if view.contacts().any(|e| {
            e.kind == Kind::Naval
                && near(e)
                && !e.invulnerable
                && profiles.get(e.type_id).is_some_and(|p| ship.rate_vs(p) > 0)
                && counterbattery::same_sea(sim, unit.cell, e.cell)
        }) {
            remaining.push(unit);
            continue;
        }
        if !bank && naval.len() > 1 && naval.iter().find(|s| !orders.held(s.id)
            && profiles.get(s.type_id).is_some_and(raider)).is_some_and(|s| s.id != unit.id) {
            remaining.push(unit);
            continue;
        }
        let taken = claimed_water(sim, view, profiles, orders, unit);
        if let Some((id, at)) = coastal_raid(sim, view, profiles, ship, Some((unit.cell, &taken)))
            && let Some(target) = view.contact(id)
        {
            if naval.len() == 1 {
                state.naval_target = Some(id);
            }
            if at == unit.cell && selected_weapon(sim, rules, unit, target).map_or_else(
                || distance_sq(unit.cell, target.cell) <= ship.ground_range.pow(2),
                |gun| contacts::in_range(Some(gun), unit, target),
            ) {
                orders.attack(state, &[unit], target);
            } else if at == unit.cell {
                // The profile can include a second weapon unavailable
                // against this armor. Use the actual selected gun.
                if let Some(gun) = selected_weapon(sim,rules,unit,target)
                    && gun.range_leptons >= 256
                    && let Some(post) = opening(unit.cell,target.cell,gun.range_leptons / 256,
                        &coastal_fire(view,profiles,ship), &taken, |c| counterbattery::same_sea(sim,unit.cell,c))
                {
                    orders.move_to_exact(state,unit,post);
                }
            } else {
                orders.move_to_exact(state, unit, at);
            }
            continue;
        }
        if bank {
            let guns = coastal_fire(view, profiles, ship);
            if let Some(at) = escape(unit.cell, &guns, |cell| {
                counterbattery::same_sea(sim, unit.cell, cell)
            }) {
                orders.move_to_exact(state, unit, at);
            } else if !guns
                .iter()
                .any(|&(gun, r)| distance_sq(unit.cell, gun) <= (r + ship.ground_range + 8).pow(2))
            {
                remaining.push(unit);
            } else if matches!(
                unit.mission,
                Some(MissionType::Move | MissionType::AttackMove | MissionType::Attack)
            ) {
                orders.push([Command::Stop { entity_id: unit.id }]);
                state.orders.remove(&unit.id);
            }
            continue;
        }
        remaining.push(unit);
    }
    let naval = remaining.as_slice();
    let force = force_of(naval, profiles);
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
    let shore: Vec<_> = naval.iter().filter_map(|s| profiles.get(s.type_id))
        .max_by_key(|p|p.ground_range).filter(|_|tuning.next_gen)
        .map(|p| firing_arcs(view,profiles,p,true)).unwrap_or_default();
    let shore_grid = ShoreFire::prepare(from,&shore);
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
                        && shore_grid.as_ref().map_or_else(
                            || shore.is_empty() || (clear_water((x,y),&shore)
                                && safe_course(from,(x,y),&shore,|_|true)),
                            |grid| grid.allows(from,(x,y)))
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
                let score = building_worth(profiles,type_id);
                if supporting.is_none_or(|(s,b,_)|score>s || (score==s && id<b)){
                    supporting=Some((score,id,water));
                }
            }
            continue;
        }
        let worth = building_worth(profiles, type_id);
        let distance = i64::from(isqrt(distance_sq(cell, from)));
        let weight = if tuning.next_gen && state.naval_target == Some(id) {
            120
        } else {
            100
        };
        let score = worth * weight / (40 + distance);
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
                let sieging = safe_advance(sim, rules, view, profiles, &sieging, water, tuning.next_gen);
                for unit in sieging {
                    // Attack from outside gun range can repeatedly fall
                    // back to guard without moving a ship off the coast.
                    if tuning.next_gen && profiles.get(unit.type_id).is_some_and(raider)
                        && !contacts::in_range(selected_weapon(sim,rules,unit,contact),unit,contact)
                    {
                        if let Some(p) = profiles.get(unit.type_id)
                            && let Some(gun) = selected_weapon(sim,rules,unit,contact)
                            && gun.range_leptons >= 256
                            && let Some(goal) = opening(unit.cell, contact.cell, gun.range_leptons/256,
                                &coastal_fire(view,profiles,p), &claimed_water(sim, view, profiles, orders, unit),
                                |c|counterbattery::same_sea(sim,unit.cell,c))
                        {
                            orders.move_to_exact(state,unit,goal);
                        }
                    } else {
                        orders.attack(state, &[unit], contact);
                    }
                }
                let sailing = safe_advance(sim, rules, view, profiles, &others, water, tuning.next_gen && tuning.air_guard_ships);
                orders.attack_move(state, &sailing, water);
            } else {
                let sailing = safe_advance(sim, rules, view, profiles, naval, water, tuning.next_gen && tuning.air_guard_ships);
                orders.attack_move(state, &sailing, water);
            }
        }
        _ => {
            // A temporary loss of a safe firing angle is not a recall.
            // Surface contacts, emergency escape and rescue already ran.
            // Do not reverse an entire outbound fleet to an empty post.
            if tuning.next_gen && !view.contacts().any(|e| {
                distance_sq(e.cell, view.base_center) <= tuning.base_radius.saturating_pow(2)
                    && naval.iter().any(|u| profiles.get(u.type_id).zip(profiles.get(e.type_id))
                        .is_some_and(|(gun, target)| gun.rate_vs(target) > 0))
            }) {
                state.naval_target = state.naval_target.filter(|&id| view.contact(id).is_some());
                return;
            }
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
                .filter(|unit| !tuning.next_gen || safe_post(sim, rules, view, profiles, unit, home))
                .collect();
            orders.attack_move(state, &away, home);
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
mod shore_tests {
    use super::*;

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

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_covered_near_bank_leaves_a_flank_until_reinforcements_arrive() {
    let sea = |(x, _): (u16, u16)| x <= 50;
    let goal = (53, 40);
    let from = (39, 40);
    let gun = ((49, 36), 6);
    let at = opening(from, goal, 8, &[gun], &WaterPosts::new(), sea).unwrap();
    assert!(at.1 > 40 && clear_water(at, &[gun]));
    assert!(distance_sq(at, goal) <= 64);
    let guns = [gun, ((50, 44), 9)];
    assert!(opening(at, goal, 8, &guns, &WaterPosts::new(), sea).is_none());
    let out = escape(at, &guns, sea).unwrap();
    assert!(sea(out) && clear_water(out, &guns));
    assert!(opening(out, goal, 8, &guns, &WaterPosts::new(), sea).is_none());
    assert!(opening(out, goal, 8, &[gun], &WaterPosts::new(), sea).is_some());
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn anti_submarine_wing_launches_withdraws_and_reengages_after_reload() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::spawn_manager::SpawnSlotState;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules=&retail.rules;
    let mut sim=crate::sim::arena_fixture::rival_arena_with_size(rules,7,96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flood(&mut sim,rules,96,(32..70).flat_map(|x|(32..70).filter(move |&y| x != 59 || y != 46).map(move|y|(x,y))));
    let id=sim.spawn_object("DEST","Americans",46,46,0,rules).unwrap();
    let sub=sim.spawn_object("SUB","Russians",50,46,0,rules).unwrap();
    let profiles=Profiles::new(sim.interner(),rules);
    let key=|name:&str| sim.interner().get(name).unwrap();
    let ship=Own{type_id:key("DEST"),kind:Kind::Naval,..engineer_at(id,(46,46))};
    let mut v=huts_view(1000,vec![ship.clone()],vec![]);
    v.owner=key("Americans");
    v.seen=vec![Seen{id:sub,type_id:key("SUB"),kind:Kind::Naval,owner:key("Russians"),
        hp:600,cell:(50,46),cargo:vec![],invulnerable:false,on_bridge:false}];
    let mut state=ArmyState::default();
    assert_eq!(anti_sub_patrol_radius(sim.entities(), sim.interner(), rules, ship.id), Some(8));
    // Both patrol and fleet focus fire must close first. Global engine
    // launch legality alone must never turn these into direct attacks.
    for (x, expected) in [(58, MOVE), (55, MOVE), (54, ATTACK)] {
        v.seen[0].cell.0 = x;
        sim.entities_mut_for_test().get_mut(sub).unwrap().position.set_rx_for_test(x);
        for patrol in [false, true] {
            v.frame += 300;
            let mut orders = Orders::new(v.owner, 0, v.frame)
                .with_structure_avoidance(StructureAvoidance::new(&sim, rules, &v, &profiles));
            if patrol {
                assert!(reposition(&sim, rules, &v, &profiles, &mut state, &mut orders, &ship));
            } else {
                orders.issue_attack(&mut state, &[&ship], sub);
            }
            assert_eq!(state.orders[&id].kind, expected, "x={x} patrol={patrol}");
            if expected == MOVE {
                assert_eq!(decode_cell_key(state.orders[&id].target), (x - 8, 46));
                assert_eq!(orders.remaining_hp(&v.seen[0]), 600);
            }
        }
    }
    // The geometric projection (59,46) is inland on the next approach.
    v.seen[0].cell.0 = 67;
    sim.entities_mut_for_test().get_mut(sub).unwrap().position.set_rx_for_test(67);
    let avoid = StructureAvoidance::new(&sim, rules, &v, &profiles);
    let at = avoid.patrol_approach(&ship, sub).unwrap();
    assert_ne!(at, (59,46));
    assert!(counterbattery::same_sea(&sim, ship.cell, at));
    assert!(distance_sq(at, (67,46)) <= 64);
    let mut empty = huts_view(2000, vec![ship.clone()], vec![]);
    empty.owner = v.owner;
    for (stage, wait) in [(SpawnSlotState::ComingHome, true), (SpawnSlotState::Reloading, false)] {
        sim.spawn_manager_mut_for_test(id).unwrap().slots_mut_for_test()[0].set_state_for_test(stage);
        let mut orders = Orders::new(v.owner, 0, empty.frame);
        let moving = Own { mission: Some(MissionType::Move), ..ship.clone() };
        assert_eq!(reposition(&sim, rules, &empty, &profiles, &mut state, &mut orders, &moving), wait);
        let stopped = orders.into_groups().into_iter().flatten().any(|o|
            matches!(o.payload, Command::Stop { entity_id } if entity_id == id));
        assert_eq!(stopped, wait);
    }
    // A ship chasing a surface contact can outrun its returning aircraft.
    sim.spawn_manager_mut_for_test(id).unwrap().slots_mut_for_test()[0]
        .set_state_for_test(SpawnSlotState::ComingHome);
    let pursuing = Own { mission: Some(MissionType::Attack), ..ship.clone() };
    let mut incoming = Orders::new(v.owner, 0, v.frame);
    assert!(reposition(&sim, rules, &v, &profiles, &mut state, &mut incoming, &pursuing));
    assert!(incoming.into_groups().into_iter().flatten().any(|o|
        matches!(o.payload, Command::Stop { entity_id } if entity_id == id)));
    v.seen[0].cell.0 = 50;
    sim.entities_mut_for_test().get_mut(sub).unwrap().position.set_rx_for_test(50);
    for (stage,ready) in [(SpawnSlotState::ReadyDocked,true),(SpawnSlotState::InFlight,false),
        (SpawnSlotState::Reloading,false),(SpawnSlotState::ReadyDocked,true)] {
        v.frame+=300;
        sim.spawn_manager_mut_for_test(id).unwrap().slots_mut_for_test()[0].set_state_for_test(stage);
        let mut orders=Orders::new(v.owner,0,v.frame);
        assert!(reposition(&sim,rules,&v,&profiles,&mut state,&mut orders,&ship),"{stage:?}");
        if ready { assert!(orders.remaining_hp(&v.seen[0]) < 600); }
        let o=&state.orders[&id];
        if ready {
            assert_eq!((o.kind,o.target),(ATTACK,sub));
        } else {
            assert_eq!(o.kind,MOVE);
            assert!(distance_sq(decode_cell_key(o.target),v.seen[0].cell)>16);
        }
    }
}

// A turning ship spends several decisions exposed. Compare that exposure
// with the time needed to close to the selected weapon's real range.
// This is a local break in contact, never an admission to a repair queue.
fn break_contact(hp: i32, incoming: i64, delay: i32, helpless: bool, supported: bool) -> bool {
    if incoming <= 0 {
        return false;
    }
    let horizon = if supported { 75 } else { 105 };
    helpless
        || incoming.saturating_mul(i64::from(horizon + delay))
            >= i64::from(hp.max(1)) * if supported { 800 } else { 600 }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn distinguish_closing_to_torpedo_range_from_losing_a_carrier() {
    assert!(!break_contact(1159, 2200, 45, false, true));
    assert!(break_contact(800, 2200, 0, true, true));
    assert!(break_contact(600, 5400, 30, false, false));
    assert!(!break_contact(600, 540, 0, false, false));
}

fn sea_pressure(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    ship: &Own,
    hull: &Profile,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    mut arcs: Vec<FireArc>,
) -> bool {
    let mut incoming = 0i64;
    let mut target = None;
    let battery = escorts::battery(hull);
    // Contact weapons commit at point-blank range. An evasive move
    // here would cancel the attachment on every approach.
    if sim.entities().parasite(ship.id).class().is_some()
    {
        return false;
    }
    if evading(state, ship, view.frame) {
        return true;
    }
    let mut threats = vec![];
    for e in view.contacts() {
        let d = distance_sq(ship.cell, e.cell);
        if e.kind != Kind::Naval || d > 36 * 36 || e.hp <= 0 {
            continue;
        }
        let Some(gun) = profiles.get(e.type_id) else {
            continue;
        };
        if !gun.hits_ships || gun.rate_vs(hull) <= 0 || !counterbattery::same_sea(sim, ship.cell, e.cell) {
            continue;
        }
        let aimed = sim.entities().attack_target_of(e.id).and_then(|t| t.object_id()) == Some(ship.id);
        let Some(w) = weapon_between(sim, rules, e.id, ship.id).filter(|w| !w.never_use) else {
            continue;
        };
        let r = if w.spawner && w.range_leptons <= 0 {
            crate::sim::commander_bridge::anti_sub_patrol_radius(
                sim.entities(),
                sim.interner(),
                rules,
                e.id,
            )
            .unwrap_or(gun.ground_range)
        } else {
            w.range_leptons / 256
        }
        .clamp(1, 32);
        let outranged = battery && !counterbattery::hunter(hull, gun);
        let buffer = if outranged { 3 } else { 1 };
        if d > (r + buffer).pow(2) || (!aimed && !battery && d > r * r) {
            continue;
        }
        if d <= (r + 1).pow(2) || aimed || outranged {
            incoming = incoming.saturating_add(gun.rate_vs(hull));
        }
        threats.push((e, gun, r));
        if e.invulnerable
            || !counterbattery::hunter(hull, gun)
            || crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
        {
            continue;
        }
        // A launch order is not a close-range duel. The wing can
        // finish its pass while the hull leaves direct fire. A launcher
        // selecting its own direct weapon can still stand and fight.
        if battery && selected_weapon(sim, rules, ship, e).is_some_and(|w| w.spawner)
            && !w.spawner && (aimed || d <= r * r)
        {
            continue;
        }
        let Some((reach, _)) = naval_weapon(sim, rules, ship, e) else {
            continue;
        };
        let gap = if d <= reach * reach {
            0
        } else {
            (isqrt(d) + 1 - reach).max(1)
        };
        if gap > 4 {
            continue;
        }
        let current = sim
            .entities()
            .attack_target_of(ship.id)
            .and_then(|t| t.object_id())
            == Some(e.id);
        let key = (gap > 0, !current, !aimed, gap, e.hp, d, e.id);
        if target.is_none_or(|(old, _, _)| key < old) {
            target = Some((key, e, gap));
        }
    }
    if incoming == 0 {
        return false;
    }
    let supported = view.army().any(|u| {
        u.kind == Kind::Naval
            && !u.docked
            && u.id != ship.id
            && distance_sq(u.cell, ship.cell) <= 10 * 10
            && !orders.held(u.id)
            && u.mission != Some(MissionType::Enter)
            && profiles.get(u.type_id).is_some_and(|p| {
                u.hp > p.hp / 3
                    && threats.iter().any(|(e, q, _)| {
                        counterbattery::hunter(p, q)
                            && distance_sq(u.cell, e.cell) <= 14 * 14
                            && counterbattery::same_sea(sim, u.cell, e.cell)
                    })
            })
    });
    let delay = target.map_or(0, |(_, _, gap)| gap * 128 / hull.speed.max(1));
    if break_contact(ship.hp, incoming, delay, battery && target.is_none(), supported) {
        arcs.extend(threats.iter().map(|(e, _, r)| (e.cell, r + 4)));
        if let Some(dest) = escape(ship.cell, &arcs, |at| {
            counterbattery::same_sea(sim, ship.cell, at)
        }) {
            break_away(orders, state, ship, dest);
            return true;
        }
    }
    // A dual-role battery can already be in an enemy's range while it
    // needs a few more cells to launch torpedoes. Do not order it back
    // to sea between the attack orders from its wave.
    if battery && let Some((_, enemy, gap)) = target {
        let at = approach_cell(
            ship.cell,
            enemy.cell,
            (isqrt(distance_sq(ship.cell, enemy.cell)) - gap).max(1),
        );
        if gap == 0
            || (!shore_blocked(view, profiles, hull, ship.cell, at)
                && counterbattery::same_sea(sim, ship.cell, at))
        {
            if !clear_shot(sim, rules, view, profiles, state, orders, ship, enemy) {
                orders.attack(state, &[ship], enemy);
            }
            return true;
        }
    }
    false
}

// Fire can reach a ship before its escorts detect the submarine. React
// to a live torpedo's bearing, without targeting or locating its owner.
const BREAK_AWAY: u8 = 49;
pub(super) fn evading(state: &ArmyState, ship: &Own, frame: u32) -> bool {
    !ship.invulnerable && state.orders.get(&ship.id).is_some_and(|o| {
        o.kind == BREAK_AWAY
            && frame.saturating_sub(o.frame) < 180
            && ship.mission == Some(MissionType::Move)
            && distance_sq(ship.cell, decode_cell_key(o.target)) > 1
    })
}

pub(super) fn break_away(orders: &mut Orders<'_>, state: &mut ArmyState, ship: &Own, at: (u16, u16)) {
    orders.issue(state, &[ship], BREAK_AWAY, cell_key(at), None, |entity_id| {
        Command::Move {
            entity_id,
            target_rx: at.0,
            target_ry: at.1,
        }
    });
}

// The muzzle of a launched torpedo is a historical search position. It
// says nothing about the submarine's present position or targetability.
fn launch_cell(x: i32, y: i32) -> Option<(u16, u16)> {
    Some((
        x.div_euclid(256).try_into().ok()?,
        y.div_euclid(256).try_into().ok()?,
    ))
}

// A level projectile starts at the weapon muzzle. Estimate the hull
// from the launch bearing and its configured forward offset. The lateral
// offset can alternate between shots, so leave it out of the estimate.
fn muzzle_origin(x: i32, y: i32, to_x: i32, to_y: i32, forward: i32) -> Option<(u16, u16)> {
    let dx = f64::from(to_x) - f64::from(x);
    let dy = f64::from(to_y) - f64::from(y);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1.0 || forward == 0 {
        return launch_cell(x, y);
    }
    let step = f64::from(forward.clamp(-1024, 1024)) / len;
    launch_cell(x.saturating_sub((dx * step).round() as i32), y.saturating_sub((dy * step).round() as i32))
}

#[test]
fn a_forward_muzzle_can_be_in_the_next_water_cell() {
    assert_eq!(muzzle_origin(28397, 39581, 27000, 39800, 150), Some((111, 154)));
    assert_eq!(muzzle_origin(28397, 39581, 27000, 39800, 0), Some((110, 154)));
    assert_eq!(muzzle_origin(28397, 39581, 28397, 39581, 150), Some((110, 154)));
}

// Do not lead the detector back and forth between the muzzle flashes
// of the same salvo. A detected opponent or returning aircraft wins.
pub(super) const SEARCH_WATER: u8 = 50;

pub(super) fn recovering_wing(sim: &Simulation, ship: u64) -> bool {
    use crate::sim::spawn_manager::SpawnSlotState;
    sim.spawn_manager(ship).is_some_and(|m|
        m.slots().iter().any(|s| s.state() == SpawnSlotState::ComingHome))
}

fn searching(order: &LastOrder, from: (u16,u16), frame: u32) -> bool {
    order.kind == SEARCH_WATER && frame.saturating_sub(order.frame) < 270
        && distance_sq(from, decode_cell_key(order.target)) > 4
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_search_ends_on_arrival_or_if_the_report_goes_stale() {
    let mark = LastOrder { kind: SEARCH_WATER, target: cell_key((42, 10)), frame: 300 };
    assert!(searching(&mark, (25, 10), 420));
    assert!(!searching(&mark, (41, 10), 420));
    assert!(!searching(&mark, (25, 10), 570));
}

const LAUNCH_SHOT: u8 = 53;
const FLASH_FRAMES: u32 = 45;

// Use the muzzle position only. Neither the current coordinates of a
// hidden firer nor a target lock are needed for a force-fire order.
fn fresh_launch(now: u32, start: i32, travel: i64, speed: u16) -> bool {
    start >= 0 && now.saturating_sub(start as u32) <= FLASH_FRAMES
        && travel <= (i64::from(speed.max(1)) * i64::from(FLASH_FRAMES)).min(8*256).pow(2)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_flash_expires_even_when_a_slow_round_remains_in_the_water() {
    assert!(fresh_launch(1000, 988, 512*512, 64));
    assert!(!fresh_launch(1000, 900, 512*512, 64));
    assert!(!fresh_launch(1000, 997, 4096*4096, 64));
    assert!(!fresh_launch(1000, -1, 0, 64));
}

const CLOSE_FOR_SALVO: u8 = 54;

fn clear_salvo(view: &View, gun: &Profile, at: (u16, u16)) -> bool {
    let margin = gun.splash.clamp(1, 12).pow(2);
    !view.own.iter().any(|f| !f.airborne && distance_sq(f.cell, at) <= margin)
        && !view.allies.iter().any(|f| distance_sq(f.cell, at) <= margin)
}

// Spend at most one short approach on a contact we cannot follow.
// The destination must be on the unit's side of the shoreline.
fn firing_step(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    orders: &Orders<'_>,
    u: &Own,
    p: &Profile,
    at: (u16, u16),
    range: i32,
) -> Option<(u16, u16)> {
    if p.speed <= 0 || u.deployed || u.kind.building() {
        return None;
    }
    let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(p.speed);
    let travel = (step * 30 / 256).min(8);
    if travel < 1 || distance_sq(u.cell, at) > (range + travel).pow(2) {
        return None;
    }
    let reach = reach_of(sim, profiles, u);
    let accessible = |c| p.flies || reach.is_some_and(|r| reaches(sim, r, c, 0));
    let post = firing_water(u.cell, at, range, |c| {
        c != u.cell
            && distance_sq(c, u.cell) <= travel * travel
            && accessible(c)
            && (p.flies || !orders.blocks_ground_cell(c, false))
    })?;
    let threats: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let other = profiles.get(e.type_id)?;
            if other.rate_vs(p) <= 0 {
                return None;
            }
            let r = if p.flies { other.air_range } else { other.ground_range };
            (r > 0).then_some((e.cell, r.clamp(1, 64) + 1))
        })
        .collect();
    safe_course(u.cell, post, &threats, accessible).then_some(post)
}

fn return_salvo(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    flashes: &BTreeMap<(u16, u16), InternedId>,
) {
    use crate::sim::combat::{self, TargetKind, combat_weapon, line_of_fire};
    use crate::sim::spawn_manager::SpawnSlotState;
    let Some(terrain) = sim.resolved_terrain() else { return };
    let now = sim.session().binary_frame();
    for u in &view.own {
        if u.docked || u.in_team || orders.held(u.id) {
            continue;
        }
        if let Some(o) = state.orders.get(&u.id).filter(|o| matches!(o.kind, LAUNCH_SHOT | CLOSE_FOR_SALVO)) {
            let at = decode_cell_key(o.target);
            if sim.entities().attack_target_of(u.id) == Some(TargetKind::Cell(at.0, at.1)) {
                // Let the engine approach and fire in one mission. Stop at
                // the first reload, a fresh sighting, or the fixed deadline.
                let limit = if o.kind == CLOSE_FOR_SALVO { 90 } else { 30 };
                let pending = view.frame.saturating_sub(o.frame) < limit
                    && !sim.entities().rearm_timer(u.id).is_some_and(|r| r.remaining(now as i32) > 0)
                    && !view.contacts().any(|e| {
                        distance_sq(e.cell, at) <= 4 * 4
                            && profiles.get(e.type_id).is_some_and(|p| p.underwater)
                    })
                    && fighting_profile(profiles, u).is_some_and(|p| clear_salvo(view, p, at));
                if pending {
                    orders.hold(u.id);
                } else {
                    orders.push([Command::Stop { entity_id: u.id }]);
                    state.orders.remove(&u.id);
                }
                continue;
            }
        }
        // A routine patrol often passes through the short launch
        // window. Permit one shot from here, never a second detour.
        let patrol = matches!(u.mission, Some(MissionType::Move | MissionType::AttackMove))
            && matches!(u.kind, Kind::Infantry | Kind::Vehicle)
            && !state.wave.contains(&u.id)
            && !state.orders.get(&u.id).is_some_and(|o| o.kind == ENTER);
        if flashes.is_empty()
            || u.hp <= 0
            || u.deploy_transitioning
            || !(patrol || matches!(u.mission, Some(MissionType::AreaGuard | MissionType::Guard | MissionType::Attack)))
            || state.orders.get(&u.id).is_some_and(|o| o.kind == ENTER)
            || recovering_wing(sim, u.id)
            || sim.entities().rearm_timer(u.id).is_some_and(|r| r.remaining(now as i32) > 0)
            || sim.entities().attack_target_of(u.id).is_some_and(|t| t.object_id().is_some())
        {
            continue;
        }
        let Some(gun) = fighting_profile(profiles, u) else { continue };
        let Some(ty) = sim.interner().object_type(u.type_id, rules) else { continue };
        // A carrier controls its children. A cell order would detach
        // returning aircraft from the parent's recovery cycle.
        if ty.spawned || ty.missile_spawn { continue; }
        let Some(ent) = sim.entities().get(u.id) else { continue };
        let Some(mission) = sim.entities().mission(u.id) else { continue };
        let facts = combat_weapon::attacker_facts(ent, mission, ty);
        let shot = flashes
            .iter()
            .filter_map(|(&at, &id)| {
                let d = distance_sq(u.cell, at);
                if d > (gun.ground_range.clamp(1, 64) + 8).pow(2) {
                    return None;
                }
                let target = TargetKind::Cell(at.0, at.1);
                let (_, selected) = combat_weapon::select_weapon_against_in_query(
                    rules,
                    ent,
                    ty,
                    &facts,
                    Some(&target),
                    sim.entities(),
                    sim.terrain_objects(),
                    sim.overlay_grid(),
                    now,
                    sim.interner(),
                    Some(&crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)),
                    Some(sim.house_alliances()),
                )?;
                let w = selected?.weapon;
                let wh = rules.weapon_warhead(w)?;
                if w.never_use
                    || w.suicide
                    || w.range_leptons <= 0
                    || w.drain_weapon
                    || wh.is_locomotor
                    || wh.mind_control
                    || wh.temporal
                    || (w.spawner
                        && !sim.spawn_manager(u.id).is_some_and(|m| {
                            !m.slots().is_empty()
                                && m.slots().iter().all(|slot| slot.state() == SpawnSlotState::ReadyDocked)
                        }))
                    || (!w.spawner && (w.damage <= 0 || rules.weapon_projectile(w).is_none_or(|p| !p.ag)))
                {
                    return None;
                }
                let hull = profiles.get(id)?;
                if !w.spawner && wh.verses_f64[hull.armor] <= 0.0 {
                    return None;
                }
                if !clear_salvo(view, gun, at) {
                    return None;
                }
                if combat::can_fire_at_target(
                    sim.entities(),
                    sim.terrain_objects(),
                    sim.overlay_grid(),
                    now,
                    rules,
                    sim.interner(),
                    u.id,
                    &target,
                    terrain,
                    Some(sim.house_alliances()),
                    &line_of_fire::LineOfFireInputs {
                        overlay_grid: sim.overlay_grid(),
                        overlay_registry: None,
                        alliances: Some(sim.house_alliances()),
                        buildings: Some(line_of_fire::CellBuildings::of(sim.occupancy(), sim.entities())),
                    },
                ) {
                    return Some((false, d, at));
                }
                let r = (w.range_leptons / 256).clamp(1, 64);
                if patrol || d <= r * r || state.wave.contains(&u.id) {
                    return None;
                }
                firing_step(sim, view, profiles, orders, u, gun, at, r)?;
                Some((true, d, at))
            })
            .min();
        if let Some((moving, _, at)) = shot
            && orders.issue(state, &[u], FIRE_CELL, cell_key(at), None, |attacker_id| {
                Command::ForceAttackCell { attacker_id, target_rx: at.0, target_ry: at.1 }
            })
        {
            state.orders.get_mut(&u.id).unwrap().kind = if moving { CLOSE_FOR_SALVO } else { LAUNCH_SHOT };
            orders.hold(u.id);
        }
    }
}

pub(super) fn torpedoes(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
) {
    use crate::sim::projectile::ProjectileTarget;
    let mut bearings = BTreeMap::<u64, Vec<FireArc>>::new();
    let mut searches = BTreeSet::new();
    let mut flashes: BTreeMap<_, _> = view.formation.last_surface.iter().copied()
        .filter(|(at, _)| reach_at(sim, MovementZone::Water, *at).is_some())
        .collect();
    for (&id, round) in sim.projectiles().iter() {
        let victim = match round.target() {
            ProjectileTarget::Entity(id) => view.unit(id),
            _ => None,
        };
        if sim.projectiles().is_detonating(id) || !sim.in_logic_vector(id) {
            continue;
        }
        let Some(w) = round
            .payload()
            .installed_weapon()
            .and_then(|k| rules.weapon(sim.interner().resolve(k)))
        else {
            continue;
        };
        // A damaging wave can be aimed past a ship at a water cell.
        // Use the visible muzzle only for a short return shot. A wave
        // crossing water is not an incoming torpedo or a search order.
        let wave = w.is_sonic && w.ambient_damage > 0;
        if !wave && (victim.is_none() || w.damage <= 0
            || !rules.weapon_projectile(w).is_some_and(|p| p.level)) {
            continue;
        }
        let owner = round
            .firer_house()
            .or(round.payload().source_house())
            .or_else(|| sim.entities().get(round.source_id()).map(|e| e.owner()));
        if owner.is_none_or(|o| !view.enemies.contains(&o)) {
            continue;
        }
        let pos = round.launch_origin();
        let Some(at) = launch_cell(pos.x, pos.y) else {
            continue;
        };
        if reach_at(sim, MovementZone::Water, at).is_none() {
            continue;
        }
        let current = round.position();
        let travel = (i64::from(pos.x)-i64::from(current.x)).saturating_pow(2)
            .saturating_add((i64::from(pos.y)-i64::from(current.y)).saturating_pow(2));
        if fresh_launch(sim.session().binary_frame(),round.arm_timer().start_frame(),travel,round.speed_leptons_per_frame())
            && let Some(source) = sim.entities().get(round.source_id())
            && (wave || sim.entities().cloak(round.source_id()).is_some_and(|c| c.state() != 0))
            && profiles.get(source.type_ref()).is_some_and(|p| p.underwater)
        {
            let aim = round.launch_target();
            let forward = sim.interner().object_type(source.type_ref(), rules).and_then(|ty| {
                (0..ty.weapon_count.clamp(2, 32)).find_map(|slot| {
                    let record = crate::sim::combat::combat_weapon::weapon_for_index(
                        ty, source.veterancy.rank(), slot,
                    )?;
                    record.weapon_id?.eq_ignore_ascii_case(&w.id).then_some(record.flh.forward)
                })
            }).unwrap_or(0);
            let center = muzzle_origin(pos.x, pos.y, aim.x, aim.y, forward)
                .filter(|&cell| reach_at(sim, MovementZone::Water, cell).is_some()).unwrap_or(at);
            flashes.insert(center, source.type_ref());
        }
        if wave { continue; }
        let Some(ship) = victim else { continue };
        let victim = ship.id;
        // A transport, a busy ship or even a dock can alert the screen.
        // Leave an identified hostile to normal contact selection.
        if view.contact(round.source_id()).is_none() {
            searches.insert(at);
        }
        if ship.kind != Kind::Naval || ship.invulnerable || ship.docked || orders.held(victim) {
            continue;
        }
        let Some(hull) = profiles.get(ship.type_id) else {
            continue;
        };
        if hull.hits_submerged {
            continue;
        }
        let r = (w.range_leptons / 256).clamp(1, 32) + 5;
        bearings.entry(victim).or_default().push((at, r));
    }
    let mut covered = Vec::new();
    for ship in view.army().filter(|u| u.kind == Kind::Naval && !u.docked) {
        let Some(last) = state.orders.get(&ship.id) else {continue;};
        if !searching(last, ship.cell, view.frame)
            || !matches!(ship.mission, Some(MissionType::Move | MissionType::AttackMove))
            || orders.held(ship.id) || recovering_wing(sim, ship.id)
            || bearings.contains_key(&ship.id) || sim.entities().attack_target_of(ship.id).is_some() {
            continue;
        }
        let mark = decode_cell_key(last.target);
        let Some(p) = profiles.get(ship.type_id) else {continue;};
        if !shore_blocked(view, profiles, p, ship.cell, mark) && !view.contacts().any(|e|
            e.kind == Kind::Naval && distance_sq(ship.cell, e.cell) <= 12*12
                && profiles.get(e.type_id).is_some_and(|q| q.rate_vs(p)>0 || p.rate_vs(q)>0)) {
            orders.hold(ship.id);
            covered.push(mark);
        }
    }
    for at in searches {
        if covered.iter().any(|&c| distance_sq(at, c) <= 6 * 6) {
            continue;
        }
        // A search uses attack-move to water, never an attack on a
        // hidden ID. Prefer a detector that can fire as it arrives.
        let scout = view
            .army()
            .filter_map(|u| {
                if u.kind != Kind::Naval
                    || u.docked
                    || orders.held(u.id)
                    || bearings.contains_key(&u.id) || recovering_wing(sim, u.id)
                    || matches!(u.mission, Some(MissionType::Attack | MissionType::Enter))
                    || evading(state, u, view.frame)
                    || state.orders.get(&u.id).is_some_and(|o| changing_lane(o, u, view.frame))
                {
                    return None;
                }
                let p = profiles.get(u.type_id)?;
                let ty = sim.interner().object_type(u.type_id, rules)?;
                let d = distance_sq(u.cell, at);
                if p.speed <= 0
                    || u.hp <= p.hp / 2
                    || escorts::battery(p)
                    || !(p.hits_submerged || ty.sensors)
                    || d > 24 * 24
                    || !counterbattery::same_sea(sim, u.cell, at)
                    || shore_blocked(view, profiles, p, u.cell, at)
                {
                    return None;
                }
                Some(((!ty.sensors, !p.hits_submerged, d, u.id), u))
            })
            .min_by_key(|e| e.0);
        if let Some((_, hunter)) = scout {
            if distance_sq(hunter.cell, at) > 2 {
                orders.search_water(state, hunter, at);
                orders.hold(hunter.id);
            }
            covered.push(at);
        }
    }
    for (id, mut arcs) in bearings {
        let Some(ship) = view.unit(id) else {
            continue;
        };
        if evading(state, ship, view.frame) {
            orders.hold(id);
            continue;
        }
        let Some(hull) = profiles.get(ship.type_id) else {
            continue;
        };
        arcs.extend(firing_arcs(view, profiles, hull, true));
        let wet = |at| counterbattery::same_sea(sim, ship.cell, at);
        // Prefer an exit toward friendly water when both sides are open.
        let closer = |at| distance_sq(at, view.base_center) < distance_sq(ship.cell, view.base_center);
        let clear = |at| wet(at) && !orders.blocks_ground_cell(at,false);
        let retreat = exit_course(ship.cell, &arcs, |at| closer(at) && clear(at));
        if let Some(at) = retreat.or_else(|| exit_course(ship.cell, &arcs, clear)) {
            break_away(orders, state, ship, at);
            orders.hold(id);
        }
    }
    return_salvo(sim,rules,view,profiles,state,orders,&flashes);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_launch_report_is_a_water_search_not_a_target_lock() {
    assert_eq!(launch_cell(12 * 256 + 64, 30 * 256 + 180), Some((12, 30)));
    assert_eq!(launch_cell(-1, 30 * 256), None);
    assert_eq!(launch_cell(i32::MAX, 1), None);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_live_torpedo_turn_survives_retargeting_but_not_a_lost_shot() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{flood, rival_arena_with_size};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let mut sim = rival_arena_with_size(rules, 7, 96);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    flood(&mut sim, rules, 96, (32..70).flat_map(|x|
        (32..70).filter(move |&y| (x, y) != (49, 46)).map(move |y| (x, y))));
    // flood changes navigation, but a level shot checks the theater's
    // tile index. Give the headland a tile outside the water set.
    let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
    assert!(terrain.tile_is_water_set(terrain.cell(46,46).unwrap().final_tile_index));
    terrain.cell_mut_for_test(49,46).unwrap().final_tile_index = 100;
    let id = sim.spawn_object("SUB", "Russians", 46, 46, 0, rules).unwrap();
    let target = sim.spawn_object("DEST", "Americans", 52, 46, 0, rules).unwrap();
    let profiles = Profiles::new(sim.interner(),rules);
    let key = |n| sim.interner().get(n).unwrap();
    let mut ship = Own { type_id: key("SUB"), kind: Kind::Naval, hp: 600,
        mission: Some(MissionType::Attack), ..engineer_at(id, (46,46)) };
    let mut v = huts_view(1000, vec![ship.clone()], vec![]);
    v.owner = key("Russians");
    v.seen = vec![Seen { id: target, type_id: key("DEST"), kind: Kind::Naval, owner: key("Americans"),
        hp: 600, cell: (52,46), cargo: vec![], invulnerable: false, on_bridge: false }];
    let mut state = ArmyState::default();
    let mut orders = Orders::new(v.owner, 0, v.frame);
    assert!(clear_shot(&sim, rules, &v, &profiles, &mut state, &mut orders, &ship, &v.seen[0]));
    assert_eq!(state.orders[&id].kind, TORPEDO_LANE);
    let at = decode_cell_key(state.orders[&id].target);
    ship.mission = Some(MissionType::Move);
    v.frame += 30;
    assert!(finish_turn(&sim, rules, &v, &state, &ship, &[]));
    assert!(!finish_turn(&sim, rules, &v, &state, &ship, &[(at, 3)]));
    assert!(!finish_turn(&sim, rules, &v, &state, &Own {cell: at, ..ship.clone()}, &[]));
    v.seen[0].cell = (67, 46);
    assert!(!finish_turn(&sim, rules, &v, &state, &ship, &[]));
    v.seen.clear();
    assert!(!finish_turn(&sim, rules, &v, &state, &ship, &[]));
    // Protection cancels the commitment to an old evasive heading.
    state.orders.clear();
    break_away(&mut Orders::new(v.owner, 0, v.frame), &mut state, &ship, (60,46));
    assert!(evading(&state, &ship, v.frame));
    ship.invulnerable = true;
    assert!(!evading(&state, &ship, v.frame));
    assert!(!reposition(&sim, rules, &v, &profiles, &mut state,
        &mut Orders::new(v.owner, 0, v.frame), &ship));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn lost_surface_contact_allows_one_local_salvo_or_a_short_approach() {
    use crate::sim::cloak_disguise::{CloakRuntime, CloakTickFacts};
    use crate::sim::commander_state::Memory;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    for (name, hull, x, visible, expect_hit) in [
        ("TELE", "BSUB", 29, true, false),
        ("TELE", "BSUB", 29, false, false),
        ("DISK", "BSUB", 29, false, true),
        ("YTNK", "BSUB", 29, false, true),
        ("DISK", "BSUB", 26, false, true),
        ("YTNK", "BSUB", 27, false, true),
        ("DISK", "BSUB", 9, false, false),
        ("DISK", "SUB", 26, false, true),
        ("YTNK", "SUB", 27, false, true),
    ] {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        sim.set_input_delay_ticks(0);
        crate::sim::arena_fixture::flood(
            &mut sim,
            rules,
            64,
            (32..50).flat_map(|x| (20..50).map(move |y| (x, y))),
        );
        let a = sim.spawn_object(name, "Americans", x, 32, 0, rules).unwrap();
        let b = sim.spawn_object(hull, "Russians", 34, 32, 0, rules).unwrap();
        let owner = sim.interner().get("Americans").unwrap();
        let mut cloak = CloakRuntime::new(0);
        cloak.establish_unlimbo_fully_cloaked();
        let mut rng = crate::sim::rng::SimRng::new(1);
        for f in 0..15 {
            cloak.tick(
                CloakTickFacts::new(f, true, false, f == 0, true, 1, 400, 9, false, false, false),
                &mut rng,
            );
        }
        assert_eq!(cloak.state(), 0);
        sim.entities_mut_for_test().install_cloak_record(b, cloak);
        let profiles = Profiles::new(sim.interner(), rules);
        let mut view = View::read(&sim, rules, &profiles, owner, false, true).unwrap();
        view.base_center = (28, 32);
        view.frame = 0;
        let mut memory = Memory::default();
        view.remember(&mut memory);
        assert!(memory.objects.contains_key(&b));
        let mut state = ArmyState::default();
        let initial = sim.entities().health(b).unwrap().current();
        if !visible {
            sim.entities_mut_for_test().install_cloak_state(b, 0, true);
        }
        let mut lifted = false;
        let mut fired = 0;
        let mut dives = 0;
        let mut moved = 0;
        for f in 0..120 {
            if f % 30 == 0 {
                let mut v = View::read(&sim, rules, &profiles, owner, false, true).unwrap();
                v.base_center = (28, 32);
                v.frame = 30 + f;
                v.note_dives(&memory, &profiles);
                if !visible {
                    dives += v.formation.last_surface.len();
                    if f == 0 {
                        assert_eq!(v.formation.last_surface.len(), 1);
                    }
                    if !memory.objects.contains_key(&b) || v.contact(b).is_some() {
                        assert!(v.formation.last_surface.is_empty());
                    }
                }
                v.remember(&mut memory);
                let mut orders = Orders::new(owner, sim.session().tick(), v.frame);
                if visible {
                    super::counterbattery::coastal_support(
                        &sim,
                        rules,
                        &v,
                        &profiles,
                        &mut state,
                        &mut orders,
                        &[],
                        &[v.unit(a).unwrap()],
                    );
                } else {
                    torpedoes(&sim, rules, &v, &profiles, &mut state, &mut orders);
                }
                for cmd in orders.into_groups().into_iter().flatten() {
                    match &cmd.payload {
                        Command::ForceAttackCell { target_rx, target_ry, .. } => {
                            assert_eq!((*target_rx, *target_ry), (34, 32));
                            fired += 1;
                        }
                        Command::Move { .. } => moved += 1,
                        Command::Attack { .. } => assert!(visible),
                        _ => {}
                    }
                    sim.queue_command(cmd);
                }
            }
            let cmds = sim.take_due_commands();
            sim.advance_tick(&cmds, Some(rules), None, None, 33);
            lifted |= sim.entities().get(a).is_some_and(|e| e.lift().target() == Some(b));
        }
        assert_eq!(lifted, visible, "{name} at {x} against {hull}");
        assert_eq!(moved, 0, "{name} at {x} against {hull}");
        assert!(fired <= dives);
        assert_eq!(fired > 0, expect_hit, "{name} at {x} against {hull}");
        assert_eq!(
            sim.entities().health(b).is_none_or(|h| h.current() < initial),
            expect_hit,
            "{name} at {x} against {hull}"
        );
    }
}
/// Prefer a clear course. During a live raid accept limited direct fire
/// when it costs less than letting the attacker keep shooting the ward.
fn rescue_course(
    ship: &Own,
    hull: &Profile,
    asset: &Profile,
    incoming: i64,
    goal: (u16, u16),
    guns: &[((u16, u16), i32, i64)],
    wet: impl Fn((u16, u16)) -> bool,
) -> bool {
    let from = ship.cell;
    let n = u32::from(from.0.abs_diff(goal.0).max(from.1.abs_diff(goal.1)));
    let pace = i64::from(vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(hull.speed));
    if n == 0 || pace <= 0 {
        return false;
    }
    let mut loss = 0i64;
    for i in 1..=n {
        let axis = |a: u16, b: u16| ((u32::from(a) * (n - i) + u32::from(b) * i + n / 2) / n) as u16;
        let at = (axis(from.0, goal.0), axis(from.1, goal.1));
        if !wet(at) {
            return false;
        }
        for &(pos, r, rate) in guns {
            // The posting margin is not weapon range.
            if distance_sq(at, pos) <= (r - SCREEN_MARGIN).max(1).pow(2) {
                // Include the time to fire and clear the exposed station.
                let frames = (362 + pace - 1) / pace + if i == n { 90 } else { 0 };
                loss = loss.saturating_add(rate.saturating_mul(frames));
            }
        }
    }
    loss < i64::from(ship.hp.max(1)) * 400
        && loss.saturating_mul(i64::from(hull.cost.max(1))) / i64::from(hull.hp.max(1))
            < incoming.saturating_mul(120).saturating_mul(i64::from(asset.cost.max(1)))
                / i64::from(asset.hp.max(1))
}

/// A raid at a remote production site may be outside every home patrol.
/// Reserve only the nearest useful responders before routine fleet orders.
pub(super) fn relief(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    assigned: &mut BTreeSet<u64>,
) {
    let mut covered = BTreeSet::new();
    let mut occupied = BTreeSet::new();
    for e in view.contacts() {
        let Some(air) = profiles.get(e.type_id).filter(|p| p.flies && e.hp > 0 && !e.invulnerable) else {
            continue;
        };
        let Some(ward) = sim.entities().attack_target_of(e.id).and_then(|t| view.unit(t.object_id()?))
        else {
            continue;
        };
        let Some(asset) = profiles.get(ward.type_id) else { continue };
        if !(ward.kind == Kind::Naval || asset.refinery || asset.construction_yard || asset.naval_factory)
            || air.rate_vs(asset) <= 0
            || covered.contains(&ward.id)
            || distance_sq(e.cell, ward.cell) > (air.ground_range.clamp(1, 64) + 6).pow(2)
        {
            continue;
        }
        // The cost of waiting is the combined fire on this asset.
        // Discount neither the escorts nor the rest of a coordinated raid.
        let incoming = view.contacts().filter_map(|other| {
            let gun = profiles.get(other.type_id)?;
            (gun.flies && other.hp > 0 && !other.invulnerable
                && distance_sq(other.cell, ward.cell) <= (gun.ground_range.clamp(1, 64) + 6).pow(2)
                && sim.entities().attack_target_of(other.id).and_then(|t|t.object_id()) == Some(ward.id))
                .then(|| gun.rate_vs(asset))
        }).fold(0i64, i64::saturating_add);
        let mut ready: Vec<_> = view
            .army()
            .filter_map(|u| {
                let d = distance_sq(u.cell, e.cell);
                if d > 56 * 56
                    || u.docked
                    || u.in_team
                    || u.deploy_transitioning
                    || u.hp <= 0
                    || assigned.contains(&u.id)
                    || orders.held(u.id)
                    || insertion::reserved(state, u.id)
                    || matches!(u.mission, Some(MissionType::Enter | MissionType::Unload))
                    || state.tech_ride.is_some_and(|r| r.carrier == u.id)
                    || state.trips.iter().any(|r| r.transport == u.id)
                {
                    return None;
                }
                let p = fighting_profile(profiles, u)?;
                if !p.hits_air()
                    || p.air_range <= 0
                    || p.rate_vs(air) <= 0
                    || p.repairs()
                    || p.airport_bound
                    || (u.passengers > 0 && !p.gunner)
                {
                    return None;
                }
                let r = p.air_range.clamp(1, 64);
                if d > r * r
                    && (p.speed <= 0
                        || u.deployed
                        || u.hp < p.hp / 2
                        || sim
                            .entities()
                            .attack_target_of(u.id)
                            .and_then(|t| view.contact(t.object_id()?))
                            .is_some_and(|other| {
                                distance_sq(u.cell, other.cell) <= r * r
                                    && profiles
                                        .get(other.type_id)
                                        .is_some_and(|q| q.flies && q.rate_vs(p) > 0)
                            }))
                {
                    return None;
                }
                Some(((d > r * r, !p.naval, d, u.id), u, p, r))
            })
            .collect();
        ready.sort_by_key(|x| x.0);
        let mut count = 0;
        for ((far, _, _, _), u, p, r) in ready {
            if !far {
                orders.attack(state, &[u], e);
            } else if p.naval {
                let Some(grid) = sim.zone_grid().and_then(|g| g.map_for(MovementZone::Water)) else {
                    continue;
                };
                let Some(sea) = reach_at(sim, MovementZone::Water, u.cell) else { continue };
                let wet =
                    |at: (u16, u16)| sea.stands(grid, at.0, at.1) && !orders.blocks_ground_cell(at, false);
                let clear = |at| !occupied.contains(&at) && wet(at);
                let guns: Vec<_> = view
                    .contacts()
                    .filter_map(|g| {
                        let gun = profiles.get(g.type_id)?;
                        let (pos, reach) = screen_threat(sim, rules, u, p, g, gun)?;
                        Some((pos, reach, gun.rate_vs(p)))
                    })
                    .collect();
                let arcs: Vec<_> = guns.iter().map(|&(at, r, _)| (at, r)).collect();
                let at = firing_water(u.cell, e.cell, (r - 1).max(1), |at| {
                    clear(at) && clear_water(at, &arcs) && safe_course(u.cell, at, &arcs, wet)
                })
                .or_else(|| {
                    firing_water(u.cell, e.cell, r, |at| {
                        clear(at) && rescue_course(u, p, asset, incoming, at, &guns, wet)
                    })
                });
                let Some(at) = at else { continue };
                occupied.insert(at);
                // Do not let an unrelated passing aircraft redirect the
                // emergency approach. Recheck the live contact on arrival.
                orders.move_to_exact(state, u, at);
            } else if p.flies {
                let at = approach_cell(u.cell, e.cell, (r - 1).max(1));
                if air_screen::arcs(view, profiles, p)
                    .iter()
                    .any(|&(g, reach)| distance_to_way_sq(g, u.cell, at) <= reach * reach)
                {
                    continue;
                }
                orders.attack(state, &[u], e);
            } else {
                let Some(at) = reachable_near(sim, p.zone, u.cell, ward.cell, r.min(6)) else { continue };
                if distance_sq(at, e.cell) > r * r || occupied.contains(&at) {
                    continue;
                }
                occupied.insert(at);
                orders.move_to_exact(state, u, at);
            }
            orders.hold(u.id);
            assigned.insert(u.id);
            count += 1;
            if count == 2 {
                break;
            }
        }
        if count > 0 {
            covered.insert(ward.id);
        }
    }
}

// A reachable anchorage may be around a headland. Verify both legs
// before sending a screen away from the fleet. Recheck each approach.
fn picket_turn(
    from: (u16, u16),
    post: (u16, u16),
    guns: &[FireArc],
    wet: impl Fn((u16, u16)) -> bool,
) -> Option<(u16, u16)> {
    let d = isqrt(distance_sq(from, post));
    let mid = toward(from, post, d / 2);
    let mut best = None;
    for dx in -6i16..=6 {
        for dy in -6i16..=6 {
            let (Some(x), Some(y)) = (
                mid.0.checked_add_signed(dx * 3),
                mid.1.checked_add_signed(dy * 3),
            ) else {
                continue;
            };
            let via = (x, y);
            let remaining = isqrt(distance_sq(via, post));
            let length = isqrt(distance_sq(from, via)) + remaining;
            let key = (length, remaining, via);
            if remaining >= d || length > d + 18 || best.is_some_and(|b| b <= key) {
                continue;
            }
            if wet(via)
                && clear_water(via, guns)
                && safe_course(from, via, guns, &wet)
                && safe_course(via, post, guns, &wet)
            {
                best = Some(key);
            }
        }
    }
    best.map(|(_, _, via)| via)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_picket_can_round_a_headland_but_cannot_cross_a_closed_channel() {
    let route = |wet: fn((u16, u16)) -> bool| picket_turn((10, 20), (30, 20), &[], wet);
    assert!(route(|(x, y)| x != 20 || y > 22).is_some());
    assert!(route(|(x, _)| x != 20).is_none());
}

/// Leave one spare ship near an exposed coastal economy before the
/// bombers arrive. A base with its own air cover does not tie up a ship.
pub(super) fn coastal_picket(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    assigned: &mut BTreeSet<u64>,
) {
    let mut screens: Vec<_> = view
        .army()
        .filter_map(|u| {
            if u.kind != Kind::Naval
                || u.docked
                || assigned.contains(&u.id)
                || orders.held(u.id)
                || matches!(u.mission, Some(MissionType::Enter | MissionType::Unload))
            {
                return None;
            }
            let p = profiles.get(u.type_id)?;
            (p.hits_air() && p.air_range > 0 && p.speed > 0 && u.hp > p.hp / 2).then_some((u, p))
        })
        .collect();
    if screens.len() < 2 {
        return;
    }
    let Some(map) = sim.zone_grid().and_then(|g| g.map_for(MovementZone::Water)) else { return };
    let site = view
        .own
        .iter()
        .filter_map(|u| {
            let p = profiles.get(u.type_id)?;
            if !u.kind.building() || !(p.refinery || p.construction_yard) || distance_sq(u.cell, view.base_center) < 24 * 24 {
                return None;
            }
            let raid = view
                .contacts()
                .filter_map(|e| {
                    let air = profiles.get(e.type_id)?;
                    (air.flies && air.rate_vs(p) > 0 && e.hp > 0).then_some((
                        distance_sq(u.cell, e.cell),
                        e.id,
                        e,
                        air,
                    ))
                })
                .min_by_key(|&(d, id, _, _)| (d, id))?;
            if raid.0 > 52 * 52
                || view.own.iter().any(|guard| {
                    guard.kind.building()
                        && profiles.get(guard.type_id).is_some_and(|g| {
                            g.hits_air()
                                && g.rate_vs(raid.3) > 0
                                && distance_sq(u.cell, guard.cell) <= g.air_range.clamp(0, 64).pow(2)
                        })
                })
            {
                return None;
            }
            Some((raid.0, u.id, u.cell, raid.2, raid.3))
        })
        .min_by_key(|&(d, id, ..)| (d, id));
    let Some((_, _, post, enemy, air)) = site else { return };
    screens.sort_by_key(|(u, _)| (distance_sq(u.cell, post), u.id));
    for (u, p) in screens {
        let r = p.air_range.clamp(1, 64);
        if distance_sq(u.cell, post) > 64 * 64 || p.rate_vs(air) <= 0 {
            continue;
        }
        if view.contacts().any(|e| {
            sim.entities().attack_target_of(e.id).and_then(|t| t.object_id()) == Some(u.id)
                && profiles
                    .get(e.type_id)
                    .and_then(|g| screen_threat(sim, rules, u, p, e, g))
                    .is_some_and(|(at, r)| distance_sq(at, u.cell) <= r * r)
        }) {
            continue;
        }
        // Fire without leaving the post. An unrelated aircraft must
        // not pull every screen away from this coast.
        if let Some(contact) = view
            .contacts()
            .filter(|e| {
                !e.invulnerable
                    && e.hp > 0
                    && distance_sq(u.cell, e.cell) <= r * r
                    && profiles.get(e.type_id).is_some_and(|g| g.flies && p.rate_vs(g) > 0)
            })
            .min_by_key(|e| (e.id != enemy.id, distance_sq(post, e.cell), e.id))
            && distance_sq(u.cell, post) <= (r + 2) * (r + 2)
        {
            orders.attack(state, &[u], contact);
            orders.hold(u.id);
            assigned.insert(u.id);
            return;
        }
        let Some(sea) = reach_at(sim, MovementZone::Water, u.cell) else { continue };
        let wet = |at: (u16, u16)| sea.stands(map, at.0, at.1) && !orders.blocks_ground_cell(at, false);
        let arcs: Vec<_> = view
            .contacts()
            .filter_map(|g| screen_threat(sim, rules, u, p, g, profiles.get(g.type_id)?))
            .collect();
        let front = toward(post, enemy.cell, isqrt(distance_sq(post, enemy.cell)).min(5));
        let open = |at| {
            distance_sq(post, at) <= r * r
                && wet(at)
                && clear_water(at, &arcs)
                && safe_course(u.cell, at, &arcs, wet)
        };
        let Some(at) = firing_water(u.cell, front, (r / 2).max(2), open)
            .or_else(|| firing_water(u.cell, front, r, open))
            .or_else(|| {
                let berth = firing_water(u.cell, front, r, |at| {
                    distance_sq(post, at) <= r * r && wet(at) && clear_water(at, &arcs)
                })?;
                picket_turn(u.cell, berth, &arcs, wet)
            })
        else {
            continue;
        };
        if distance_sq(u.cell, at) > 1 {
            orders.move_to_exact(state, u, at);
        } else if u.mission == Some(MissionType::Move) {
            orders.push([Command::Stop { entity_id: u.id }]);
            state.orders.remove(&u.id);
        }
        orders.hold(u.id);
        assigned.insert(u.id);
        return;
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn rescue_accepts_brief_crossfire_but_not_a_lethal_trip_or_an_inlet() {
    use super::tests::engineer_at;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let r = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 96);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    let ps = Profiles::new(sim.interner(), r);
    let profile = |name| ps.get(sim.interner().get(name).unwrap()).unwrap();
    let ship = Own { hp: 800, ..engineer_at(20, (40, 40)) };
    let risk = |rate, open| {
        rescue_course(
            &ship,
            profile("AEGIS"),
            profile("CARRIER"),
            profile("DISK").rate_vs(profile("CARRIER")),
            (40, 48),
            &[((40, 44), 2 + SCREEN_MARGIN, rate)],
            |at| open || at != (40, 43),
        )
    };
    assert!(risk(100, true));
    assert!(!risk(100, false));
    assert!(!risk(100_000, true));
}
