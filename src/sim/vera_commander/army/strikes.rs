use super::*;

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
    // Ready: armed and on the ground.
    let ready: Vec<&Own> = strike
        .iter()
        .copied()
        .filter(|unit| unit.ammo_full && !unit.airborne)
        .collect();
    let min_ready = if tuning.group_forces {
        ready.len() * 3 < strike.len() * 2
    } else {
        ready.len() * 2 < strike.len()
    };
    if min_ready || ready.is_empty() {
        return;
    }
    let air = force_of(&ready, profiles);
    // A new airstrike needs a current contact. Remembered anti-air cover
    // still informs the risk of flying there.
    const COVER_RADIUS: u16 = 10;
    let mut anti_air_by_cell = BTreeMap::<(u16, u16), Vec<_>>::new();
    for other in memory.objects.values() {
        if let Some(profile) = profiles.get(other.type_id)
            && profile.hits_air()
        {
            anti_air_by_cell
                .entry(other.cell)
                .or_default()
                .push((other, profile));
        }
    }
    let mut best: Option<(i64, &Seen)> = None;
    for object in &view.seen {
        let id = object.id;
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        if matches!(profile.kind, Kind::Other) {
            continue;
        }
        // Its anti-aircraft cover.
        let mut cover = Force::default();
        let (x, y) = object.cell;
        let (top, bottom) = (
            y.saturating_sub(COVER_RADIUS),
            y.saturating_add(COVER_RADIUS),
        );
        for column in x.saturating_sub(COVER_RADIUS)..=x.saturating_add(COVER_RADIUS) {
            for (&cell, defenders) in anti_air_by_cell.range((column, top)..=(column, bottom)) {
                if distance_sq(cell, object.cell) <= i32::from(COVER_RADIUS).pow(2) {
                    for &(other, profile) in defenders {
                        cover.add(other.type_id, profile, other.hp);
                    }
                }
            }
        }
        let anti_air = cover.anti_air_vs(&air, profiles);
        // Strike when the cover's anti-air fire is small next to the strike.
        let odds = ratio(&air, &cover, profiles);
        if anti_air > 0 && odds * i64::from(tuning.air_percent) < 10000 {
            continue;
        }
        let raider = intruders.iter().any(|enemy| enemy.id == id);
        let worth = match profile.kind {
            Kind::Harvester => i64::from(profile.cost) * 3,
            Kind::Defense | Kind::Building => building_worth(sim, rules, object.type_id) / 2,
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
        if tuning.multi_tactics
            && state.mode == Mode::Advance
            && (profile.kind == Kind::Defense || profile.power > 0)
            && distance_sq(object.cell, state.target_cell) <= 16 * 16
        {
            score = score * 3 / 2;
        }
        if best.is_none_or(|(s, other)| score > s || score == s && id < other.id) {
            best = Some((score, object));
        }
    }
    if let Some((_, target)) = best {
        let id = target.id;
        if state.strike_target != Some(id) {
            log.push(format!(
                "air strike: {} aircraft on {} at {:?}",
                ready.len(),
                sim.interner().resolve(target.type_id),
                target.cell
            ));
        }
        state.strike_target = Some(id);
        orders.attack(state, &ready, target);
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
    sorties::fly(sim, dangers, profiles, view, memory, state, orders, strike);
    // Ready: armed and on the ground.
    let ready: Vec<&Own> = strike
        .iter()
        .copied()
        .filter(|unit| unit.ammo_full && !unit.airborne)
        .collect();
    let min_ready = if tuning.group_forces {
        ready.len() * 3 < strike.len() * 2
    } else {
        ready.len() * 2 < strike.len()
    };
    if min_ready || ready.is_empty() {
        return;
    }
    let Some(plan) = sorties::plan(
        sim, rules, view, memory, profiles, tuning, state, dangers, &ready, intruders,
    ) else {
        return;
    };
    if state.strike_target != Some(plan.target.id) {
        log.push(format!(
            "air strike: {} aircraft on {} at {:?} by {} turns (gain {}, loss {})",
            ready.len(),
            sim.interner().resolve(plan.target.type_id),
            plan.target.cell,
            plan.way.turns.len(),
            plan.gain,
            plan.loss
        ));
    }
    sorties::launch(state, orders, &ready, &plan);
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
                entity.category() == crate::map::entities::EntityCategory::Unit
                    && !entity.parasite.is_infested()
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

/// Pick a point in the fleet's own water where a ship can reach the
/// objective. A square search includes corners outside the true radius.
/// Prefer the shortest move and then the most separation from shore.
fn firing_water(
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
    unexplored: &[(u16, u16)],
    log: &mut Vec<String>,
) {
    if naval.is_empty() {
        return;
    }
    let force = force_of(naval, profiles);
    let Some(from) = naval.first().map(|unit| unit.cell) else {
        return;
    };
    // Targets the ships reach: enemy buildings and ships near water.
    let mut best: Option<(i64, u64, (u16, u16))> = None;
    let water_map = sim
        .zone_grid()
        .and_then(|grid| grid.map_for(MovementZone::Water));
    let fleet = reach_at(sim, MovementZone::Water, from);
    for &(id, cell, type_id) in buildings {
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
            // lapsed, approach the shore to reacquire the remembered site.
            let origin = if view.contact(id).is_some() {
                from
            } else {
                cell
            };
            range.and_then(|r| {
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
            continue;
        }
        let worth = building_worth(sim, rules, type_id);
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
    match best {
        Some((_, id, water)) if force.value >= i64::from(tuning.min_attack_value) / 2 => {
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
                orders.attack_move(state, &others, water);
            } else {
                orders.attack_move(state, naval, water);
            }
        }
        None if buildings.is_empty()
            && let Some(water) = unexplored
                .iter()
                .filter_map(|&cell| reachable_near(sim, MovementZone::Water, from, cell, 14))
                .min_by_key(|&water| (distance_sq(water, from), water)) =>
        {
            // No enemy building known: the ships look for the enemy at the
            // start places not yet seen.
            if state.naval_target.is_some() || view.frame % 900 < 30 {
                log.push(format!(
                    "navy ({} ships) looks for the enemy at {:?}",
                    naval.len(),
                    water
                ));
            }
            state.naval_target = None;
            orders.attack_move(state, naval, water);
        }
        None if tuning.search_map
            && buildings.is_empty()
            && unexplored.is_empty()
            && let Some(water) = unexplored_blocks(sim, view, memory, from)
                .into_iter()
                .take(40)
                .find_map(|cell| reachable_near(sim, MovementZone::Water, from, cell, 6)) =>
        {
            // Every start place seen and no enemy building known: the ships
            // search the water for the enemy.
            if state.naval_target.is_some() || view.frame % 900 < 30 {
                log.push(format!(
                    "navy ({} ships) searches the water for the enemy towards {:?}",
                    naval.len(),
                    water
                ));
            }
            state.naval_target = None;
            orders.attack_move(state, naval, water);
        }
        _ => {
            state.naval_target = None;
            // Guard the water near the base.
            let home = reachable_near(sim, MovementZone::Water, from, view.base_center, 14)
                .unwrap_or(from);
            let away: Vec<&Own> = naval
                .iter()
                .copied()
                .filter(|unit| distance_sq(unit.cell, home) > 64)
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
}
