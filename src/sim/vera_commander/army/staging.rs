//! Briefly close up a stretched column before the next step enters fire.
use super::*;

// Keep a few parallel lanes on open ground. Sort by lateral position so
// units on opposite sides do not repeatedly cross through the column.
pub(super) fn column(
    sim: &Simulation,
    profiles: &Profiles,
    tuning: &BrainTuning,
    dangers: Option<&Dangers>,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    units: &[&Own],
) {
    let step = state.step;
    let ground = |u: &&Own| !u.airborne && matches!(u.kind, Kind::Infantry | Kind::Vehicle);
    let mut line: Vec<_> = units.iter().copied().filter(ground)
        .filter(|u| !orders.held(u.id) && !u.docked && !u.deployed).collect();
    if tuning.next_gen && state.mode != Mode::Retreat && line.len() >= 6 {
        // Keep the deck moving. Queue only the rear of the approaching
        // column, never units already on a bridge or exchanging fire.
        let deck: Vec<_> = line.iter().filter(|u| bridges::transit(sim,u.cell)).map(|u|u.cell).collect();
        if deck.len() >= 4 {
            let mut waiting: Vec<_> = line.iter().filter_map(|u| {
                if orders.firing(u.id) || bridges::transit(sim,u.cell) {return None;}
                let d = deck.iter().filter(|&&p| distance_to_way_sq(p,u.cell,step)<=9
                    && distance_sq(p,step)<distance_sq(u.cell,step))
                    .map(|&p| distance_sq(p,u.cell)).min()?;
                (d<=144).then_some((d,u.id,*u))
            }).collect();
            waiting.sort_by_key(|&(d,id,_)|(d,id));
            for (_,_,u) in waiting.into_iter().skip(6usize.saturating_sub(deck.len())) {
                if matches!(u.mission,Some(MissionType::Move|MissionType::AttackMove)) {
                    orders.push([Command::Stop{entity_id:u.id}]);
                    state.orders.remove(&u.id);
                }
                orders.hold(u.id);
            }
            line.retain(|u|!orders.held(u.id));
        }
    }
    let center = centroid(&line).unwrap_or(step);
    if !tuning.next_gen || !tuning.group_forces || line.len() < 5
        || distance_sq(center, step) <= 4
    {
        let free: Vec<_> = units.iter().copied().filter(|u|!orders.held(u.id)).collect();
        orders.march(state, &free, step, tuning.next_gen);
        return;
    }
    let dx = i64::from(step.0) - i64::from(center.0);
    let dy = i64::from(step.1) - i64::from(center.1);
    line.sort_by_key(|u| (dx * i64::from(u.cell.1) - dy * i64::from(u.cell.0), u.id));
    let mut lanes = BTreeMap::<_, Vec<_>>::new();
    let width = if line.len() < 9 { 3 } else { 5 };
    let count = line.len();
    for (i, u) in line.into_iter().enumerate() {
        let side = (i * width / count) as i32 - (width / 2) as i32;
        // place() points from its anchor to the second argument.
        let at = place(step, center, 0, -side);
        let goal = if at != step && distance_sq(at, step) <= tuning.leash.saturating_pow(2)
            && !bridges::transit(sim, at)
            && !orders.blocks_ground_cell(at, u.kind == Kind::Infantry)
            && !dangers.is_some_and(|d| d.defended(at))
            && reach_of(sim, profiles, u).is_some_and(|r| reaches(sim, r, at, 0))
        {
            at
        } else {
            step
        };
        lanes.entry(goal).or_default().push(u);
    }
    lanes.entry(step).or_default().extend(units.iter().copied()
        .filter(|u| !ground(u) || u.deployed));
    for (goal, members) in lanes {
        orders.march(state, &members, goal, true);
    }
}

/// Include the gunner, open-topped passengers and visible occupants
/// when judging exposure to fire.
pub(super) fn contact_range(e: &Seen, profiles: &Profiles, ground: bool, air: bool) -> Option<i32> {
    let hull = profiles.get(e.type_id)?;
    let p = e
        .cargo
        .first()
        .filter(|_| hull.gunner)
        .and_then(|&g| profiles.part(Part::Gunner(e.type_id, g)))
        .unwrap_or(hull);
    let weapon_reach = |p: &Profile| {
        (if ground { p.ground_range } else { 0 }).max(if air { p.air_range } else { 0 })
    };
    let mut range = weapon_reach(p);
    if hull.occupy_fire || hull.open_topped {
        for &rider in &e.cargo {
            if let Some(gun) = profiles.part(Part::Rider(e.type_id, rider)) {
                range = range.max(weapon_reach(gun));
            }
        }
    }
    Some(range)
}

pub(super) fn regroup(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    center: (u16, u16),
) -> bool {
    use crate::sim::commander_state::Assembly;
    let prior = state.assembly.filter(|plan|
        plan.launch == state.mode_frame && plan.target == state.target);
    if prior.is_some_and(|p| p.released) {
        return false;
    }
    // The first safe approach fixes the line for this offensive. Later
    // reinforcements cannot move it backwards or restart assembly.
    let mut plan = prior.unwrap_or(Assembly {
        launch: state.mode_frame, target: state.target, center,
        step: state.step, started: view.frame, released: false,
    });
    let waiting = plan.step == state.step
        && view.frame.saturating_sub(plan.started) < 180
        && !group.iter().any(|u| orders.firing(u.id))
        && orders.during(Duty::Assemble, |orders|
            close_ranks(sim, view, profiles, state, orders, group, plan.center));
    if prior.is_some() || waiting || group.iter().any(|u| orders.firing(u.id)) {
        plan.released = !waiting;
        state.assembly = Some(plan);
    }
    waiting
}

fn close_ranks(
    sim: &Simulation, view: &View, profiles: &Profiles,
    state: &mut ArmyState, orders: &mut Orders<'_>, group: &[&Own],
    center: (u16,u16),
) -> bool {
    if group.len() < 8
        || group
            .iter()
            .filter(|u| distance_sq(u.cell, center) <= 36)
            .count()
            * 4
            >= group.len() * 3
    {
        return false;
    }
    let ground = group.iter().any(|u| !u.airborne);
    let air = group.iter().any(|u| u.airborne);
    // A strategic report may be well behind the front of its group.
    let radius = group
        .iter()
        .map(|unit| isqrt(distance_sq(center, unit.cell)))
        .chain([isqrt(distance_sq(center, state.step)), 6])
        .max()
        .unwrap_or(6);
    // A deep rank can extend past every current unit. Bound both axes
    // by the last row, four sideways cells and the two-cell reach search.
    let rows = group.len().div_ceil(9) as i32;
    let depth = if air { rows * 4 } else { rows + 3 };
    let radius = radius.max((depth + 4 + 2) * 2);
    let guns: Vec<_> = view
        .contacts()
        .filter_map(|e| {
            let range = contact_range(e, profiles, ground, air)?;
            let reach = range.saturating_add(radius).saturating_add(3);
            (range > 0 && distance_sq(center, e.cell) <= reach.saturating_mul(reach))
                .then_some((e.cell, range))
        })
        .collect();
    let safe = |at, margin: i32| {
        guns.iter().all(|&(cell, r)| {
            let reach = r.saturating_add(margin);
            distance_sq(at, cell) > reach.saturating_mul(reach)
        })
    };
    // Check the front before its first shot commits the whole column.
    // Long-range attackers can open fire before any defender reaches
    // the next waypoint. Form up before their first salvo as well.
    let salvo = ground && group.iter().any(|unit| {
        let Some(gun) = profiles.get(unit.type_id) else {return false};
        if unit.airborne || gun.ground_range < crate::sim::ai_tower_caps::SIEGE_RANGE {
            return false;
        }
        let reach = gun.ground_range.min(64) + 4;
        view.contacts().any(|e| !e.invulnerable
            && (e.kind.building() || e.kind.fights() || e.kind == Kind::Harvester)
            && distance_sq(e.cell, state.step) <= reach * reach
            && distance_sq(e.cell, state.step) < distance_sq(e.cell, center)
            && profiles.get(e.type_id).is_some_and(|p|
                !p.is_wall && !p.is_insignificant && gun.rate_vs(p) > 0))
    });
    let approaching = salvo || guns.iter().any(|&(gun, r)| {
        in_range(gun, center, state.step, r.saturating_add(1))
            || (ground && distance_sq(center, state.step) > 4
                && distance_sq(gun, state.step) < distance_sq(gun, center)
                && in_range(gun, center, state.step, r.saturating_add(6)))
    });
    if !approaching || !safe(center, 1) || group.iter().any(|u| !safe(u.cell, 0)) {
        return false;
    }
    let mut assigned = 0;
    // Keep the front on the safe centroid line. Count rows separately so
    // a single launcher never ends up at the exposed end of a tank rank.
    // Pack successive rows together even when a column is mostly a
    // single role. Leaving three empty rows per row of tanks would
    // order the last tanks of a large force far back down the road.
    let role = |u: &Own| {
        let hull = profiles.get(u.type_id)?;
        let p = u.cargo.first().filter(|_| hull.gunner)
            .and_then(|&g| profiles.part(Part::Gunner(u.type_id, g))).unwrap_or(hull);
        Some(rank(p.repairs, p.ground_range, p.hits_air()))
    };
    let mut sizes = [0usize; 4];
    for rank in group.iter().filter_map(|u| role(u)) {
        sizes[rank] += 1;
    }
    let mut ranks = [0; 4];
    let mut occupied = BTreeSet::new();
    for &u in group {
        if orders.held(u.id) || u.docked || u.deployed || u.deploy_transitioning {
            continue;
        }
        if !u.airborne && bridges::transit(sim,u.cell) {
            // Even the leading rank must clear a crossing before waiting.
            if !orders.firing(u.id) && !bridges::transit(sim,state.step) {
                orders.march(state, &[u], state.step, true);
            }
            continue;
        }
        let Some(rank) = role(u) else { continue };
        let (mut depth, offset) = packed_slot(&sizes, rank, ranks[rank]);
        if u.airborne {
            // Preserve the wider spacing and map-edge checks for air wings.
            depth = rank as i32 + 4 * (ranks[rank] / 9) as i32;
        }
        ranks[rank] += 1;
        let line = place(center, state.step, depth, offset);
        let goal = match reach_of(sim, profiles, u) {
            Some(reach) => reach_cell(sim, reach, line, 2),
            None if u.airborne => Some(line),
            _ => None,
        };
        // Without a safe slot, stop the previous advance where it is safe.
        let goal = goal
            .filter(|&cell| {
                (!u.airborne || air_slot_in_play(sim, view, cell))
                    && (u.airborne || !bridges::transit(sim,cell))
                    && safe(cell, 1)
                    && !orders.blocks_ground_cell(cell, false)
                    && occupied.insert(cell)
            })
            .unwrap_or(u.cell);
        // A safe vanguard can wait for the column instead of reversing.
        let dx = i64::from(u.cell.0) - i64::from(center.0);
        let dy = i64::from(u.cell.1) - i64::from(center.1);
        let ax = i64::from(state.step.0) - i64::from(center.0);
        let ay = i64::from(state.step.1) - i64::from(center.1);
        let ahead = dx * ax + dy * ay > (dx * ay - dy * ax).abs();
        // So can one off to the side that is still in front: a closing move
        // would turn it around, and the next step would turn it back again.
        // Launchers and repairers still drop behind the screen.
        let waits = orders::on_land(u)
            && rank < 2
            && dx * ax + dy * ay > 0
            && safe(u.cell, 1)
            && (orders.settled(state, u) || orders.reversing_march(state, u, goal));
        // A casualty can change ranks. Finish the trip to a slot that
        // is still safe instead of chasing each small shift.
        let closing = orders::on_land(u)
            && orders.current_leg(state, u, MOVE, goal).is_some_and(|cell| safe(cell, 1));
        if orders.firing(u.id) {
            assigned += 1;
            continue;
        }
        if waits {
            if !orders.settled(state, u) {
                orders.move_to(state, &[u], u.cell);
            }
        } else if closing {
            // Already on its way.
        } else if distance_sq(u.cell, goal) > 4 && !(ahead && safe(u.cell, 1)) {
            orders.move_to(state, &[u], goal);
        } else if state
            .orders
            .get(&u.id)
            .is_some_and(|o| matches!(o.kind, ATTACK_MOVE | MOVE | ATTACK))
        {
            orders.push([Command::Stop { entity_id: u.id }]);
            state.orders.remove(&u.id);
        }
        assigned += 1;
    }
    assigned > 0
}

// Ground reach alone cannot validate an airborne slot at a raised map edge.
pub(super) fn air_slot_in_play(sim: &Simulation, view: &View, (x, y): (u16, u16)) -> bool {
    x < view.map_size.0
        && y < view.map_size.1
        && sim
            .playfield_bounds()
            .is_none_or(|b| b.contains_geometry_packed(i32::from(x), i32::from(y)))
}

// Integer basis vectors keep adjacent diagonal slots distinct.
fn place(c: (u16, u16), to: (u16, u16), depth: i32, side: i32) -> (u16, u16) {
    let x = i32::from(to.0) - i32::from(c.0);
    let y = i32::from(to.1) - i32::from(c.1);
    let dx = if 2 * x.abs() < y.abs() { 0 } else { x.signum() };
    let dy = if 2 * y.abs() < x.abs() { 0 } else { y.signum() };
    let coord = |v: i32| v.clamp(0, u16::MAX as i32) as u16;
    (
        coord(i32::from(c.0) - depth * dx - side * dy),
        coord(i32::from(c.1) - depth * dy + side * dx),
    )
}

fn rank(repair: bool, range: i32, aa: bool) -> usize {
    if repair {
        3
    } else if range >= 8 {
        2
    } else if aa {
        1
    } else {
        0
    }
}

fn packed_slot(sizes: &[usize; 4], rank: usize, index: usize) -> (i32, i32) {
    let before: usize = sizes[..rank].iter().map(|n| n.div_ceil(9)).sum();
    let side = [0, -1, 1, -2, 2, -3, 3, -4, 4][index % 9];
    ((before + index / 9) as i32, side)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn assault_ranks_screen_support_and_use_distinct_slots() {
    let roles = [
        rank(false, 5, false),
        rank(false, 5, true),
        rank(false, 10, false),
        rank(true, 0, false),
    ];
    assert_eq!(roles, [0, 1, 2, 3]);
    let sizes = [45, 1, 12, 1];
    assert_eq!(packed_slot(&sizes, 0, 44).0, 4);
    assert_eq!(packed_slot(&sizes, 2, 0).0, 6);
    assert_eq!(packed_slot(&sizes, 3, 0).0, 8);
    let slots: BTreeSet<_> = roles
        .into_iter()
        .flat_map(|r| (0..18).map(move |i| packed_slot(&[18;4], r, i)))
        .collect();
    assert_eq!(slots.len(), 72);
    let diagonal: BTreeSet<_> = slots
        .iter()
        .map(|&(d, s)| place((20, 20), (28, 28), d, s))
        .collect();
    assert_eq!(diagonal.len(), 72);
}

// Keep moving and firing, but stagger the approach to splash AA.
pub(super) fn spread(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    marching: &mut Vec<&Own>,
    leash: i32,
    to: (u16, u16),
) {
    let Some(from) = marching.iter().find(|u|u.airborne).map(|u|u.cell) else {return;};
    if from == to || marching.iter().filter(|u| u.airborne).take(3).count() < 3 {
        return;
    }
    let radius = view
        .contacts()
        .filter_map(|e| {
            let p = profiles.get(e.type_id)?;
            (p.air_splash > 0
                && p.hits_air()
                && in_range(e.cell, from, to, p.air_range.clamp(1, 64) + 8))
            .then_some(p.air_splash)
        })
        .max()
        .unwrap_or(0);
    if radius == 0 {
        return;
    }
    let spacing = (radius * 2 + 1).min(3);
    let mut index = 0;
    let mut used = BTreeSet::new();
    marching.retain(|&u| {
        if !u.airborne || orders.held(u.id) || u.docked {
            return true;
        }
        let (x, y) = air_slot(to, index, spacing);
        index += 1;
        if distance_sq((x, y), to) > leash.saturating_mul(leash)
            || !air_slot_in_play(sim, view, (x, y))
            || !used.insert((x, y))
        {
            return true;
        }
        if view.contacts().any(|e| {
            profiles.get(e.type_id).is_some_and(|gun| {
                let range = gun.air_range.clamp(0, 64);
                range > 0
                    && !in_range(e.cell, u.cell, to, range)
                    && in_range(e.cell, u.cell, (x, y), range)
            })
        }) {
            return true;
        }
        orders.march(state, &[u], (x, y), true);
        false
    });
}

// Compare the whole segment without rounding the nearest point to a cell.
fn in_range(gun: (u16, u16), from: (u16, u16), to: (u16, u16), radius: i32) -> bool {
    let delta = |a: u16, b: u16| i64::from(a) - i64::from(b);
    let (x, y) = (delta(gun.0, from.0), delta(gun.1, from.1));
    let (dx, dy) = (delta(to.0, from.0), delta(to.1, from.1));
    let length_sq = dx * dx + dy * dy;
    let dot = x * dx + y * dy;
    let radius_sq = i64::from(radius).pow(2);
    if dot <= 0 {
        return x * x + y * y <= radius_sq;
    }
    if dot >= length_sq {
        return (x - dx).pow(2) + (y - dy).pow(2) <= radius_sq;
    }
    i128::from(x * dy - y * dx).pow(2) <= i128::from(radius_sq) * i128::from(length_sq)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn the_second_slot_would_enter_flak_range_near_the_end_of_the_run() {
    let gun = (30, 49);
    let from = (40, 40);
    let to = (40, 51);
    assert!(!in_range(gun, from, to, 8));
    assert!(in_range(gun, from, air_slot(to, 1, 3), 8));
    assert!(in_range((40, 40), from, from, 1));
    assert!(in_range((32, 44), from, to, 8));
    assert!(!in_range((40, 60), from, to, 8));
}

fn air_slot(to: (u16, u16), index: usize, spacing: i32) -> (u16, u16) {
    // Keep the entire formation inside the normal nine-cell arrival radius,
    // including on diagonal advances.
    let offset = [0,-1,1,-2,2];
    let coord = |v: u16,i:usize| (i32::from(v) + spacing * offset[i%5]).clamp(0,u16::MAX as i32) as u16;
    (coord(to.0,index),coord(to.1,index/5))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn flak_approach_separates_adjacent_air_units() {
    for destination in [(40, 20), (40, 40)] {
        let slots: Vec<_> = (0..25)
            .map(|i| air_slot(destination, i, 3))
            .collect();
        for (i, &p) in slots.iter().enumerate() {
            assert!(distance_sq(destination,p) <= 9*9);
            assert!(slots[..i].iter().all(|&q| distance_sq(p, q) >= 9));
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn air_regroup_stops_the_rear_rank_at_the_map_edge() {
    use super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};

    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [VehicleTypes]\n0=FLIER\n[FLIER]\nStrength=300\nSpeed=8\nMovementZone=Fly\nConsideredAircraft=yes\nPrimary=Gun\n\
         [Gun]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=Shell\n[Shell]\nAG=yes\n\
         [BuildingTypes]\n0=AA\n[AA]\nStrength=500\nIsBaseDefense=yes\nPrimary=Flak\n\
         [Flak]\nDamage=60\nROF=40\nRange=5\nWarhead=AP\nProjectile=Rocket\n[Rocket]\nAA=yes\nAG=no\n"
    )).unwrap();
    let mut sim = rival_arena_with_size(&rules, 7, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let profiles = Profiles::new(sim.interner(), &rules);
    let air = sim.interner().get("FLIER").unwrap();
    let own = (1..=12)
        .map(|id| Own {
            type_id: air,
            kind: Kind::Vehicle,
            airborne: true,
            hp: 300,
            category: crate::map::entities::EntityCategory::Unit,
            ..engineer_at(id, if id <= 6 { (61, 21) } else { (61, 39) })
        })
        .collect();
    let mut view = huts_view(1000, own, vec![]);
    view.map_size = (64, 64);
    view.owner = sim.interner().get("Russians").unwrap();
    view.seen.push(Seen {
        id: 42,
        owner: sim.interner().get("Americans").unwrap(),
        type_id: sim.interner().get("AA").unwrap(),
        kind: Kind::Defense,
        cell: (51, 30),
        hp: 500,
        on_bridge: false,
        cargo: vec![],
        invulnerable: false,
    });
    // The next step enters flak range. The back row would form at x = 65.
    let mut state = ArmyState {
        step: (54, 30),
        step_frame: 970,
        ..Default::default()
    };
    for id in 10..=12 {
        state.orders.insert(
            id,
            LastOrder {
                kind: ATTACK_MOVE,
                target: cell_key(state.step),
                frame: 970,
            },
        );
    }
    let mut orders = Orders::new(view.owner, 1, view.frame)
        .with_structure_avoidance(StructureAvoidance::new(&sim, &rules, &view, &profiles));
    let group = view.army().collect::<Vec<_>>();
    assert!(regroup(
        &sim,
        &view,
        &profiles,
        &mut state,
        &mut orders,
        &group,
        (61, 30)
    ));
    let mut stopped = Vec::new();
    let mut moves = 0;
    for order in orders.into_groups().into_iter().flatten() {
        match order.payload {
            Command::Move {
                target_rx,
                target_ry,
                ..
            } => {
                assert!(target_rx < 64 && target_ry < 64);
                moves += 1;
            }
            Command::Stop { entity_id } => stopped.push(entity_id),
            _ => panic!("unexpected regroup order"),
        }
    }
    assert_eq!(moves, 9);
    assert_eq!(stopped, [10, 11, 12]);
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn air_slots_respect_the_playfield_even_above_a_ground_cell() {
    use crate::sim::cell_rect::PlayfieldBounds;
    let bounds = PlayfieldBounds::from_normalized_local_size(32, 0, 0, 32, 15);
    let mut sim = Simulation::with_seed(7);
    sim.set_playfield_bounds_for_test(Some(bounds));
    let view = super::tests::huts_view(1000, vec![], vec![]);
    assert!(air_slot_in_play(&sim, &view, (32, 32)));
    assert!(bounds.contains_height_aware_packed(32, 33, 1, 0));
    assert!(!air_slot_in_play(&sim, &view, (32, 33)));
}
