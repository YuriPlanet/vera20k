use super::*;
use crate::sim::vera_commander::production::buildable;

/// Whether unit `id` rides in `transport`.
fn aboard(sim: &Simulation, id: u64, transport: u64) -> bool {
    sim.substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.passenger_role().inside_transport_id() == Some(transport))
}

/// Transports carry land units over the water to the enemy: each one at
/// home boards the strongest units that fit, they cross together once the
/// landing force is worth sending, unload at a landing place on the
/// target's shore with the fewest defenses near, and come back for more.
/// Returns the units boarding, which the army leaves to them.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn ferry(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &mut ArmyState,
    orders: &mut Orders,
    walkers: &[&Own],
    transports: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    unexplored: &[(u16, u16)],
    home_reaches: &[Reach],
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    let own = |id: u64| view.own.iter().find(|object| object.id == id);
    // Trips of transports that are gone end; passengers that are gone leave.
    state.trips.retain(|trip| {
        transports
            .iter()
            .any(|transport| transport.id == trip.transport)
    });
    for trip in &mut state.trips {
        let transport = trip.transport;
        trip.passengers
            .retain(|&id| own(id).is_some() || aboard(sim, id, transport));
    }
    // The targets over the water: the enemy buildings no unit at home
    // reaches, best first, and while no enemy building is known the start
    // places not yet seen that no unit at home reaches, nearest first.
    let over_land = |cell: (u16, u16)| {
        home_reaches.is_empty()
            || home_reaches
                .iter()
                .any(|&reach| reaches(sim, reach, cell, 5))
    };
    let over_water: Vec<&(u64, (u16, u16), InternedId)> = buildings
        .iter()
        .filter(|(_, cell, _)| !over_land(*cell))
        .collect();
    // While the land army reaches some of them, it fights those first.
    let over_water: Vec<&(u64, (u16, u16), InternedId)> = if over_water.len() == buildings.len() {
        over_water
    } else {
        Vec::new()
    };
    let mut targets: Vec<(i64, u64, (u16, u16))> = over_water
        .iter()
        .map(|&&(id, cell, type_id)| {
            let defense = enemy_near(memory, profiles, cell, tuning.guard_radius, true);
            let distance = i64::from(isqrt(distance_sq(cell, view.base_center)));
            let score = building_worth(sim, rules, type_id) * 1000 / (1000 + defense.value) * 100
                / (40 + distance);
            (score, id, cell)
        })
        .collect();
    targets.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    if buildings.is_empty() {
        let mut starts: Vec<(u16, u16)> = unexplored
            .iter()
            .copied()
            .filter(|&cell| !over_land(cell))
            .collect();
        starts.sort_by_key(|&cell| (distance_sq(cell, view.base_center), cell));
        targets.extend(starts.into_iter().map(|cell| (0, cell_key(cell), cell)));
    }
    // The target it goes for stays while it is one.
    if let Some(current) = state.landing_target
        && let Some(index) = targets.iter().position(|&(_, id, _)| id == current)
    {
        let kept = targets.remove(index);
        targets.insert(0, kept);
    }
    let Some(&(_, target_id, _)) = targets.first() else {
        // Nothing over the water: trips not yet under way end at home.
        for trip in &mut state.trips {
            if matches!(trip.leg, Leg::Boarding | Leg::Ready) {
                if own(trip.transport).is_some_and(|transport| transport.passengers > 0) {
                    orders.unload(trip.transport);
                }
                trip.leg = Leg::Returning;
                trip.frame = frame;
            }
        }
        state.trips.retain(|trip| trip.leg != Leg::Returning);
        state.landing = None;
        state.landing_target = None;
        return Vec::new();
    };
    if transports.is_empty() {
        return Vec::new();
    }
    // The landing place, chosen again for a new target, or every 900 frames
    // while no trip is under way: the first target with one. A target
    // without one keeps the place it had.
    let under_way = state
        .trips
        .iter()
        .any(|trip| matches!(trip.leg, Leg::Crossing | Leg::Landing));
    if state.landing_target != Some(target_id)
        || state.landing.is_none()
        || (!under_way && frame % 900 < tuning.think_frames.max(1) as u32)
    {
        let carrier = transports
            .iter()
            .find_map(|transport| reach_of(sim, profiles, transport));
        let found = carrier.and_then(|carrier| {
            targets.iter().take(4).find_map(|&(_, id, cell)| {
                landing_cell(sim, memory, profiles, cell, carrier)
                    .map(|landing| (id, cell, landing))
            })
        });
        if let Some((id, cell, landing)) = found {
            if state.landing != Some(landing) {
                log.push(format!(
                    "ferry: {} at {:?} is over the water; landing at {:?}",
                    memory
                        .objects
                        .get(&id)
                        .map_or("the start place", |object| sim
                            .interner
                            .resolve(object.type_id)),
                    cell,
                    landing
                ));
            }
            state.landing = Some(landing);
            state.landing_target = Some(id);
        } else if !targets
            .iter()
            .any(|&(_, id, _)| Some(id) == state.landing_target)
        {
            // The old target is gone or seen, and no new one has a landing.
            state.landing = None;
            state.landing_target = None;
        }
    }
    let Some(landing) = state.landing else {
        return Vec::new();
    };
    // Transports at home without a trip board the strongest units that fit,
    // once half a load is there.
    let home_radius = isqrt(distance_sq(state.rally, view.base_center)) + tuning.base_radius;
    let mut taken: Vec<u64> = state
        .trips
        .iter()
        .flat_map(|trip| trip.passengers.iter().copied())
        .collect();
    let mut candidates: Vec<&Own> = walkers
        .iter()
        .copied()
        .filter(|unit| distance_sq(unit.cell, view.base_center) <= home_radius * home_radius)
        .collect();
    candidates.sort_by_key(|unit| {
        (
            std::cmp::Reverse(profiles.get(unit.type_id).map_or(0, |p| p.cost)),
            unit.id,
        )
    });
    for transport in transports {
        if state
            .trips
            .iter()
            .any(|trip| trip.transport == transport.id)
        {
            continue;
        }
        let Some(profile) = profiles.get(transport.type_id) else {
            continue;
        };
        if distance_sq(transport.cell, view.base_center) > home_radius * home_radius {
            orders.move_to(state, &[transport], state.rally);
            continue;
        }
        let mut load = Vec::new();
        let mut used = 0;
        for unit in &candidates {
            if taken.contains(&unit.id) {
                continue;
            }
            let size = profiles.get(unit.type_id).map_or(1, |p| p.size);
            if size > profile.size_limit.max(1) || used + size > profile.passengers {
                continue;
            }
            used += size;
            load.push(unit.id);
        }
        if load.is_empty() || used * 2 < profile.passengers {
            continue;
        }
        taken.extend(load.iter().copied());
        state.trips.push(Trip {
            transport: transport.id,
            passengers: load,
            leg: Leg::Boarding,
            frame,
        });
    }
    // Boarding: the passengers walk in; those that take too long stay.
    let mut boarding = Vec::new();
    for index in 0..state.trips.len() {
        if state.trips[index].leg != Leg::Boarding {
            continue;
        }
        let transport = state.trips[index].transport;
        let outside: Vec<&Own> = state.trips[index]
            .passengers
            .iter()
            .filter_map(|&id| own(id))
            .collect();
        let inside = state.trips[index]
            .passengers
            .iter()
            .any(|&id| aboard(sim, id, transport));
        let late = frame.saturating_sub(state.trips[index].frame) > 900;
        if outside.is_empty() || late {
            let trip = &mut state.trips[index];
            trip.passengers.retain(|&id| aboard(sim, id, transport));
            trip.leg = if inside { Leg::Ready } else { Leg::Returning };
            trip.frame = frame;
        } else {
            boarding.extend(outside.iter().map(|unit| unit.id));
            if let Some(carrier) = own(transport)
                && distance_sq(carrier.cell, state.rally) > 16
            {
                orders.move_to(state, &[carrier], state.rally);
            }
            orders.enter(state, &outside, transport);
        }
    }
    // Crossing together, once the landing force is worth sending, every
    // transport is loaded, or the first has waited long.
    let ready: Vec<usize> = (0..state.trips.len())
        .filter(|&index| state.trips[index].leg == Leg::Ready)
        .collect();
    let still_boarding = state.trips.iter().any(|trip| trip.leg == Leg::Boarding);
    let ready_value: i64 = ready
        .iter()
        .flat_map(|&index| state.trips[index].passengers.iter())
        .filter_map(|&id| sim.substrate.entities.get(id))
        .filter_map(|entity| profiles.get(entity.type_ref()))
        .map(|profile| i64::from(profile.cost))
        .sum();
    let waited = ready
        .iter()
        .map(|&index| frame.saturating_sub(state.trips[index].frame))
        .max()
        .unwrap_or(0);
    let all_loaded = transports.iter().all(|transport| {
        state
            .trips
            .iter()
            .any(|trip| trip.transport == transport.id)
    });
    // The landing force against what it knows near the landing: one too
    // weak to win there waits at home for more, or for the ships and
    // fliers to break the defenses there.
    let mut landing_force = Force::default();
    for &index in &ready {
        for &id in &state.trips[index].passengers {
            if let Some(entity) = sim.substrate.entities.get(id)
                && let Some(profile) = profiles.get(entity.type_ref())
            {
                landing_force.add(entity.type_ref(), profile, entity.health.current());
            }
        }
    }
    let defense = enemy_near(memory, profiles, landing, tuning.guard_radius, true);
    let odds = ratio(&landing_force, &defense, profiles);
    let strong = !tuning.ferry_odds || odds >= i64::from(tuning.attack_percent);
    // A landing force smaller than an attack only feeds the enemy one load
    // at a time, so the transports wait for each other.
    if !ready.is_empty()
        && !still_boarding
        && strong
        && (ready_value >= i64::from(tuning.min_attack_value) || all_loaded || waited > 1800)
    {
        log.push(format!(
            "ferry: {} transports carry units worth {} to {:?} (odds {}% against {} there)",
            ready.len(),
            ready_value,
            landing,
            odds,
            defense.value
        ));
        for &index in &ready {
            state.trips[index].leg = Leg::Crossing;
            state.trips[index].frame = frame;
        }
    }
    // Crossing, landing and coming home.
    for index in 0..state.trips.len() {
        let trip = state.trips[index].clone();
        let Some(transport) = own(trip.transport) else {
            continue;
        };
        match trip.leg {
            Leg::Crossing => {
                let there = distance_sq(transport.cell, landing) <= 9;
                let stuck = frame.saturating_sub(trip.frame) > 3000
                    || (transport.mission.is_none_or(|mission| {
                        matches!(
                            mission,
                            MissionType::Guard | MissionType::Sleep | MissionType::Stop
                        )
                    }) && frame.saturating_sub(trip.frame) > 450
                        && distance_sq(transport.cell, landing) <= 15 * 15);
                if there || stuck {
                    orders.unload(transport.id);
                    state.trips[index].leg = Leg::Landing;
                    state.trips[index].frame = frame;
                } else {
                    orders.move_to(state, &[transport], landing);
                }
            }
            Leg::Landing => {
                if transport.passengers == 0 {
                    state.trips[index].leg = Leg::Returning;
                    state.trips[index].frame = frame;
                    state.trips[index].passengers.clear();
                } else if frame.saturating_sub(trip.frame) > 300 {
                    // It stopped short of the landing place, out on the
                    // water: it drives on to unload there.
                    if distance_sq(transport.cell, landing) > 9 {
                        state.trips[index].leg = Leg::Crossing;
                        orders.move_to(state, &[transport], landing);
                    } else {
                        orders.unload(transport.id);
                    }
                    state.trips[index].frame = frame;
                }
            }
            Leg::Returning => orders.move_to(state, &[transport], state.rally),
            Leg::Boarding | Leg::Ready => {}
        }
    }
    state.trips.retain(|trip| {
        trip.leg != Leg::Returning
            || own(trip.transport).is_some_and(|transport| {
                distance_sq(transport.cell, state.rally) > 64
                    && frame.saturating_sub(trip.frame) < 3000
            })
    });
    boarding
}

/// Where transports land for `target`: land that reaches the target, that
/// a transport of `carrier` reach gets to, with the fewest enemy defenses
/// and units near, the nearer the better.
fn landing_cell(
    sim: &Simulation,
    memory: &Memory,
    profiles: &Profiles,
    target: (u16, u16),
    carrier: Reach,
) -> Option<(u16, u16)> {
    let land = zone_cell(sim, MovementZone::Normal, target)
        .and_then(|cell| reach_at(sim, MovementZone::Normal, cell))?;
    let grid = sim.map.zone_grid.as_ref()?;
    let land_map = grid.map_for(land.zone)?;
    let carrier_map = grid.map_for(carrier.zone)?;
    let mut best: Option<(i64, (u16, u16))> = None;
    for r in 4..=30i32 {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let x = i32::from(target.0) + dx;
                let y = i32::from(target.1) + dy;
                if x < 1 || y < 1 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                    continue;
                }
                let cell = (x as u16, y as u16);
                if land_map.zone_at(cell.0, cell.1, MovementLayer::Ground) != land.component
                    || carrier_map.zone_at(cell.0, cell.1, MovementLayer::Ground)
                        != carrier.component
                {
                    continue;
                }
                let danger = enemy_near(memory, profiles, cell, 10, true).value;
                let score = danger * 100 + i64::from(r);
                if best.is_none_or(|(s, _)| score < s) {
                    best = Some((score, cell));
                }
            }
        }
        if best.is_some_and(|(score, _)| score < 100) {
            break;
        }
    }
    best.map(|(_, cell)| cell)
}

/// Drops (`AirDrops=`): the most flying transports the army keeps for them;
/// the share of a lift's health, per mille, its way to the landing may
/// cost; how near the target it lands, in cells; how long its load may take
/// to break the target, in frames; how many targets a lift weighs; how long
/// a leg may last; how near its building a raider looks for the next one,
/// in cells; and how often the army weighs a lift it lacks, in frames.
const LIFTS_MOST: usize = 2;
const DROP_LOSS: i64 = 350;
const DROP_NEAR: i32 = 7;
const DROP_KILL_FRAMES: i64 = 1200;
const DROP_TARGETS: usize = 4;
const DROP_LEG_FRAMES: u32 = 1800;
const RAID_CELLS: i32 = 12;
const LIFT_CHECK_FRAMES: u32 = 300;
/// How long a landing a drop failed at stays shunned, in frames, and how
/// near it a landing counts as the same, in cells (`DropLessons=`).
const DROP_FAIL_FRAMES: u32 = 5400;
const DROP_FAIL_CELLS: i32 = 8;

/// A drop worth flying: the building, where the lift lands, the infantry it
/// takes, and its way there.
struct DropPlan {
    target: u64,
    target_type: InternedId,
    landing: (u16, u16),
    load: Vec<u64>,
    odds: i64,
    defense: i64,
    lost: i64,
    turns: Vec<(u16, u16)>,
}

/// Flying transports (a Nighthawk: a [`Kind::Transport`] that flies) drop
/// infantry by an enemy building: a lift at home takes the infantry there
/// that hurts the building most, once a load would break it in time and
/// beat what it knows near the landing by `AttackPercent=`; it flies a way
/// around the anti-aircraft fire it knows of, lands beside the building,
/// unloads, and comes home for more. The infantry it set down go for that
/// building, then the next one near, until none is left. Returns the units
/// the drops take from the army.
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
pub(super) fn air_drops(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders,
    free: &[&Own],
    lifts: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    search: bool,
    log: &mut Vec<String>,
) -> Vec<u64> {
    let frame = view.frame;
    if !tuning.air_drops && !tuning.multi_tactics {
        state.drops.clear();
        state.raiders.clear();
        state.lift_wanted = false;
        return Vec::new();
    }
    let own = |id: u64| view.own.iter().find(|object| object.id == id);
    // Raiders dropped behind enemy lines (from air drops or Chronosphere) go
    // for their building, then the next one near; with none left they rejoin
    // the army.
    let raiders = std::mem::take(&mut state.raiders);
    for (id, target) in raiders {
        let Some(unit) = own(id) else {
            continue;
        };
        let next = if memory
            .objects
            .get(&target)
            .is_some_and(|object| object.building)
        {
            Some(target)
        } else {
            buildings
                .iter()
                .filter(|&&(_, cell, type_id)| {
                    distance_sq(cell, unit.cell) <= RAID_CELLS * RAID_CELLS
                        && building_worth(sim, rules, type_id) > 0
                })
                .min_by_key(|&&(other, cell, _)| (distance_sq(cell, unit.cell), other))
                .map(|&(other, _, _)| other)
        };
        if let Some(next) = next {
            if let Some(contact) = view.contact(next) {
                orders.attack(state, &[unit], contact);
            } else if let Some(last) = memory.objects.get(&next) {
                orders.attack_move(state, &[unit], last.cell);
            }
            state.raiders.insert(id, next);
        }
    }
    let mut taken: Vec<u64> = state.raiders.keys().copied().collect();
    if !tuning.air_drops {
        state.drops.clear();
        state.lift_wanted = false;
        return taken;
    }
    let name = |id: u64| {
        memory
            .objects
            .get(&id)
            .map_or("?", |object| sim.interner.resolve(object.type_id))
    };
    let names = |ids: &[u64]| {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for unit in ids.iter().filter_map(|&id| own(id)) {
            *counts
                .entry(sim.interner.resolve(unit.type_id))
                .or_default() += 1;
        }
        counts
            .iter()
            .map(|(type_name, count)| format!("{count}x{type_name}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    // Drops of lifts that are gone end; passengers that are gone leave. A
    // lift lost on its way out marks its landing as one that fails
    // (`DropLessons=`), as does one that does not get there.
    state
        .drop_fails
        .retain(|&(_, at)| frame.saturating_sub(at) < DROP_FAIL_FRAMES);
    if !tuning.drop_lessons {
        state.drop_fails.clear();
    }
    let mut shot_down = Vec::new();
    state.drops.retain(|drop| {
        let alive = lifts.iter().any(|lift| lift.id == drop.lift);
        if !alive && matches!(drop.leg, Leg::Crossing | Leg::Landing) {
            shot_down.push((drop.lift, drop.landing));
        }
        alive
    });
    for (lift, landing) in shot_down {
        log.push(format!(
            "drop: lift {} was lost on its way to {:?}",
            lift, landing
        ));
        if tuning.drop_lessons {
            state.drop_fails.push((landing, frame));
        }
    }
    for drop in &mut state.drops {
        let lift = drop.lift;
        drop.passengers
            .retain(|&id| own(id).is_some() || aboard(sim, id, lift));
    }
    // The lifts on a drop go on with it.
    for index in 0..state.drops.len() {
        let drop = state.drops[index].clone();
        let Some(lift) = own(drop.lift) else {
            continue;
        };
        taken.extend(drop.passengers.iter().copied());
        let since = frame.saturating_sub(drop.frame);
        let mut leg = drop.leg;
        match drop.leg {
            Leg::Boarding | Leg::Ready => {
                let outside: Vec<&Own> = drop.passengers.iter().filter_map(|&id| own(id)).collect();
                let inside = drop.passengers.iter().any(|&id| aboard(sim, id, lift.id));
                if outside.is_empty() || since > BOARD_FRAMES {
                    // Off with whoever got in; with nobody, no drop.
                    let passengers: Vec<u64> = drop
                        .passengers
                        .iter()
                        .copied()
                        .filter(|&id| aboard(sim, id, lift.id))
                        .collect();
                    if inside {
                        log.push(format!(
                            "drop: {} {} sets out with {} aboard for {} at landing {:?}",
                            sim.interner.resolve(lift.type_id),
                            lift.id,
                            passengers.len(),
                            name(drop.target),
                            drop.landing
                        ));
                        leg = Leg::Crossing;
                    } else {
                        leg = Leg::Returning;
                    }
                    state.drops[index].passengers = passengers;
                } else {
                    orders.enter(state, &outside, lift.id);
                    orders.hold(lift.id);
                }
            }
            Leg::Crossing => {
                if distance_sq(lift.cell, drop.landing) <= 4 {
                    orders.unload(lift.id);
                    leg = Leg::Landing;
                } else if since > DROP_LEG_FRAMES {
                    log.push(format!(
                        "drop: {} {} did not get to {:?}; it brings its load home",
                        sim.interner.resolve(lift.type_id),
                        lift.id,
                        drop.landing
                    ));
                    if tuning.drop_lessons {
                        state.drop_fails.push((drop.landing, frame));
                    }
                    leg = Leg::Returning;
                } else {
                    // The turns of its way it reached drop off, so it heads
                    // for the next and never back; each one reached gives
                    // the flight a new leg's time (`DropLessons=`).
                    let mut turns = drop.turns.clone();
                    let mut reached = false;
                    if tuning.drop_lessons {
                        while turns.len() > 1
                            && distance_sq(lift.cell, turns[0]) <= ROUTE_NEAR * ROUTE_NEAR
                        {
                            turns.remove(0);
                            reached = true;
                        }
                    }
                    let turn = if tuning.drop_lessons {
                        turns.first().copied().unwrap_or(drop.landing)
                    } else {
                        let way = Way {
                            turns: drop.turns.clone(),
                            ..Way::default()
                        };
                        way.next_from(lift.cell, ROUTE_NEAR).unwrap_or(drop.landing)
                    };
                    if reached {
                        state.drops[index].turns = turns;
                        state.drops[index].frame = frame;
                    }
                    orders.move_to(state, &[lift], turn);
                }
            }
            Leg::Landing => {
                if lift.passengers == 0 {
                    for &id in &drop.passengers {
                        state.raiders.insert(id, drop.target);
                    }
                    log.push(format!(
                        "drop: {} {} set {} down at {:?} for {}",
                        sim.interner.resolve(lift.type_id),
                        lift.id,
                        drop.passengers.len(),
                        lift.cell,
                        name(drop.target)
                    ));
                    state.drops[index].passengers.clear();
                    leg = Leg::Returning;
                } else if since > DROP_LEG_FRAMES / 2 {
                    leg = Leg::Returning;
                } else if since > 0 && since % 300 < tuning.think_frames.max(1) as u32 {
                    orders.unload(lift.id);
                }
            }
            Leg::Returning => {
                if lift.passengers > 0 && distance_sq(lift.cell, state.rally) <= 36 {
                    orders.unload(lift.id);
                } else {
                    orders.move_to(state, &[lift], state.rally);
                }
            }
        }
        if leg != drop.leg {
            state.drops[index].leg = leg;
            state.drops[index].frame = frame;
        }
    }
    // A drop ends home, empty.
    state.drops.retain(|drop| {
        drop.leg != Leg::Returning
            || own(drop.lift)
                .is_none_or(|lift| lift.passengers > 0 || distance_sq(lift.cell, state.rally) > 64)
    });
    taken.extend(
        state
            .drops
            .iter()
            .flat_map(|drop| drop.passengers.iter().copied()),
    );

    // Lifts at home without a drop: one sets out once a load of the
    // infantry there pays.
    let home_radius = isqrt(distance_sq(state.rally, view.base_center)) + tuning.base_radius;
    let at_home =
        |cell: (u16, u16)| distance_sq(cell, view.base_center) <= home_radius * home_radius;
    let mut candidates: Vec<&Own> = free
        .iter()
        .copied()
        .filter(|unit| {
            unit.kind == Kind::Infantry
                && !unit.docked
                && at_home(unit.cell)
                && !taken.contains(&unit.id)
                && !state.boarding.contains_key(&unit.id)
                && !orders.held(unit.id)
        })
        .collect();
    let idle: Vec<&Own> = lifts
        .iter()
        .copied()
        .filter(|lift| !state.drops.iter().any(|drop| drop.lift == lift.id))
        .collect();
    let fails = state.drop_fails.clone();
    for lift in &idle {
        let plan = at_home(lift.cell)
            .then(|| profiles.get(lift.type_id))
            .flatten()
            .and_then(|profile| {
                plan_drop(
                    sim,
                    rules,
                    memory,
                    profiles,
                    tuning,
                    dangers,
                    profile,
                    lift.cell,
                    &candidates,
                    buildings,
                    &fails,
                )
            });
        let Some(plan) = plan else {
            // Nothing to drop: while the enemy hides and no flier of the
            // army looks for it, the lift searches where nobody has looked;
            // else it waits at the rally point.
            let look = search
                .then(|| {
                    unexplored_blocks(sim, view, memory, lift.cell)
                        .first()
                        .copied()
                })
                .flatten();
            match look {
                Some(cell) => {
                    if frame % 900 < tuning.think_frames.max(1) as u32 {
                        log.push(format!(
                            "{} {} searches the map for the enemy towards {:?}",
                            sim.interner.resolve(lift.type_id),
                            lift.id,
                            cell
                        ));
                    }
                    orders.move_to(state, &[*lift], cell);
                }
                None if distance_sq(lift.cell, state.rally) > 64 => {
                    orders.move_to(state, &[*lift], state.rally);
                }
                None => {}
            }
            continue;
        };
        log.push(format!(
            "drop: {} {} takes {} to {} at {:?}, landing at {:?} (odds {}% against {} there; its way costs it {} per mille)",
            sim.interner.resolve(lift.type_id),
            lift.id,
            names(&plan.load),
            sim.interner.resolve(plan.target_type),
            memory.objects.get(&plan.target).map_or((0, 0), |object| object.cell),
            plan.landing,
            plan.odds,
            plan.defense,
            plan.lost
        ));
        candidates.retain(|unit| !plan.load.contains(&unit.id));
        taken.extend(plan.load.iter().copied());
        state.drops.push(Drop {
            lift: lift.id,
            passengers: plan.load,
            target: plan.target,
            landing: plan.landing,
            turns: plan.turns,
            leg: Leg::Boarding,
            frame,
        });
    }
    // A lift it lacks, weighed now and then: one is wanted while a drop
    // would pay with the infantry at home and no lift is free for it.
    // One is wanted, too, to search the map while the enemy hides and
    // nothing flies to look for it.
    if frame % LIFT_CHECK_FRAMES < tuning.think_frames.max(1) as u32 {
        let lift_type = (lifts.len() < LIFTS_MOST && idle.is_empty())
            .then(|| {
                profiles.lifts().find(|&(type_id, _)| {
                    sim.interner
                        .object_type(type_id, rules)
                        .is_some_and(|object| buildable(sim, rules, view.owner, object))
                })
            })
            .flatten();
        state.lift_wanted = lift_type.is_some_and(|(_, profile)| {
            search && lifts.is_empty()
                || plan_drop(
                    sim,
                    rules,
                    memory,
                    profiles,
                    tuning,
                    dangers,
                    profile,
                    state.rally,
                    &candidates,
                    buildings,
                    &fails,
                )
                .is_some()
        });
    }
    taken
}

/// The best drop a lift of `lift` at `from` makes with `candidates`: the
/// enemy building worth most for what defends it that a load of them
/// breaks in time, beats what stands near the landing by `AttackPercent=`,
/// and gets to by a way that costs the lift little.
#[allow(
    clippy::too_many_arguments,
    reason = "the drop's inputs, kept explicit"
)]
fn plan_drop(
    sim: &Simulation,
    rules: &RuleSet,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    lift: &Profile,
    from: (u16, u16),
    candidates: &[&Own],
    buildings: &[(u64, (u16, u16), InternedId)],
    fails: &[((u16, u16), u32)],
) -> Option<DropPlan> {
    if candidates.is_empty() || lift.passengers <= 0 {
        return None;
    }
    let mut targets: Vec<(i64, u64, (u16, u16), InternedId)> = buildings
        .iter()
        .filter_map(|&(id, cell, type_id)| {
            let worth = building_worth(sim, rules, type_id);
            (worth > 0).then(|| {
                let defense = enemy_near(memory, profiles, cell, tuning.guard_radius, true);
                (worth * 1000 / (1000 + defense.value), id, cell, type_id)
            })
        })
        .collect();
    targets.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let fire = dangers.map(|dangers| dangers.fire_at(profiles, lift));
    let mut best: Option<(i64, DropPlan)> = None;
    for &(score, id, cell, type_id) in targets.iter().take(DROP_TARGETS) {
        let Some(their) = profiles.get(type_id) else {
            continue;
        };
        let hp = i64::from(
            memory
                .objects
                .get(&id)
                .map_or(their.hp, |object| object.hp)
                .max(1),
        );
        // The load: the infantry that hurts it most, as many as fit.
        let mut pool: Vec<(&Own, &Profile)> = candidates
            .iter()
            .filter_map(|unit| Some((*unit, profiles.get(unit.type_id)?)))
            .filter(|(_, profile)| {
                profile.size <= lift.size_limit.max(1) && profile.rate_vs(their) > 0
            })
            .collect();
        pool.sort_by_key(|(unit, profile)| {
            (
                std::cmp::Reverse(profile.rate_vs(their)),
                std::cmp::Reverse(profile.cost),
                unit.id,
            )
        });
        let mut load = Vec::new();
        let mut used = 0;
        let mut force = Force::default();
        let mut rate = 0;
        let mut zone = None;
        for (unit, profile) in pool {
            if used + profile.size.max(1) > lift.passengers {
                continue;
            }
            used += profile.size.max(1);
            load.push(unit.id);
            force.add(unit.type_id, profile, unit.hp);
            rate += profile.rate_vs(their);
            zone.get_or_insert(profile.zone);
        }
        if load.is_empty() || used * 2 < lift.passengers {
            continue;
        }
        // It breaks the building in time.
        if rate * DROP_KILL_FRAMES / 1000 < hp {
            continue;
        }
        let Some(landing) =
            zone.and_then(|zone| drop_landing(sim, rules, memory, profiles, cell, zone))
        else {
            continue;
        };
        // Not where a drop failed lately (`DropLessons=`).
        if fails
            .iter()
            .any(|&(failed, _)| distance_sq(failed, landing) <= DROP_FAIL_CELLS * DROP_FAIL_CELLS)
        {
            continue;
        }
        let defense = enemy_near(memory, profiles, landing, tuning.guard_radius, true);
        let odds = ratio(&force, &defense, profiles);
        if odds < i64::from(tuning.attack_percent) {
            continue;
        }
        // Its way there, around the anti-aircraft fire it knows of.
        let (turns, lost) = match (dangers, fire.as_ref()) {
            (Some(dangers), Some(fire)) => {
                match route::find(
                    sim,
                    dangers,
                    fire,
                    i64::from(lift.hp),
                    None,
                    from,
                    landing,
                    &[],
                ) {
                    Some(way) if way.lost <= DROP_LOSS => (way.turns, way.lost),
                    _ => continue,
                }
            }
            _ => (vec![landing], 0),
        };
        let score = score * (1000 - lost) / 1000;
        if best.as_ref().is_none_or(|(top, _)| score > *top) {
            best = Some((
                score,
                DropPlan {
                    target: id,
                    target_type: type_id,
                    landing,
                    load,
                    odds,
                    defense: defense.value,
                    lost,
                    turns,
                },
            ));
        }
    }
    best.map(|(_, plan)| plan)
}

/// Where a lift sets infantry of `zone` down for `target`: ground within
/// `DROP_NEAR` cells from which they walk to it, off the buildings it knows
/// of, with the fewest enemy units and defenses near, the nearer the better.
fn drop_landing(
    sim: &Simulation,
    rules: &RuleSet,
    memory: &Memory,
    profiles: &Profiles,
    target: (u16, u16),
    zone: MovementZone,
) -> Option<(u16, u16)> {
    let reach = zone_cell(sim, zone, target).and_then(|cell| reach_at(sim, zone, cell))?;
    let map = sim.map.zone_grid.as_ref()?.map_for(zone)?;
    // The cells the buildings it knows stand on, with a cell around them.
    let blocked: Vec<((u16, u16), (i32, i32))> = memory
        .objects
        .values()
        .filter(|object| {
            object.building && distance_sq(object.cell, target) <= (DROP_NEAR + 6) * (DROP_NEAR + 6)
        })
        .map(|object| {
            let size = sim
                .interner
                .object_type(object.type_id, rules)
                .map_or((1, 1), |ty| ty.foundation.dimensions());
            (object.cell, (i32::from(size.0), i32::from(size.1)))
        })
        .collect();
    let on_building = |cell: (u16, u16)| {
        blocked.iter().any(|&(at, (w, h))| {
            let (dx, dy) = (
                i32::from(cell.0) - i32::from(at.0),
                i32::from(cell.1) - i32::from(at.1),
            );
            dx >= -w && dx <= w && dy >= -h && dy <= h
        })
    };
    let mut best: Option<(i64, (u16, u16))> = None;
    for r in 2..=DROP_NEAR {
        for dy in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dy.abs() != r {
                    continue;
                }
                let x = i32::from(target.0) + dx;
                let y = i32::from(target.1) + dy;
                if x < 1 || y < 1 || x > i32::from(u16::MAX) || y > i32::from(u16::MAX) {
                    continue;
                }
                let cell = (x as u16, y as u16);
                if map.zone_at(cell.0, cell.1, MovementLayer::Ground) != reach.component
                    || on_building(cell)
                {
                    continue;
                }
                let danger = enemy_near(memory, profiles, cell, 6, true).value;
                let score = danger * 100 + i64::from(r);
                if best.is_none_or(|(top, _)| score < top) {
                    best = Some((score, cell));
                }
            }
        }
    }
    best.map(|(_, cell)| cell)
}
