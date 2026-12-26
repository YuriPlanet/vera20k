//! Briefly close up a stretched column before the next step enters fire.
use super::*;

pub(super) fn regroup(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    center: (u16, u16),
) -> bool {
    if group.len() < 12
        || view.frame.saturating_sub(state.step_frame) >= 180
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
    let (depth, _) = slot(3, group.len() - 1);
    let radius = radius.max((depth + 4 + 2) * 2);
    let guns: Vec<_> = view
        .contacts()
        .filter_map(|e| {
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
    if safe(state.step, 1) || !safe(center, 1) || group.iter().any(|u| !safe(u.cell, 0)) {
        return false;
    }
    let mut assigned = 0;
    // Keep the front on the safe centroid line. Count rows separately so
    // a single launcher never ends up at the exposed end of a tank rank.
    let mut ranks = [0; 4];
    let mut occupied = BTreeSet::new();
    for &u in group {
        if orders.held(u.id) || u.docked || u.deployed || u.deploy_transitioning {
            continue;
        }
        let Some(hull) = profiles.get(u.type_id) else {
            continue;
        };
        let p = u
            .cargo
            .first()
            .filter(|_| hull.gunner)
            .and_then(|&g| profiles.part(Part::Gunner(u.type_id, g)))
            .unwrap_or(hull);
        let rank = rank(p.repairs, p.ground_range, p.hits_air());
        let (depth, offset) = slot(rank, ranks[rank]);
        ranks[rank] += 1;
        let line = place(center, state.step, depth, offset);
        let goal = match reach_of(sim, profiles, u) {
            Some(reach) => reach_cell(sim, reach, line, 2),
            None if u.airborne => Some(line),
            _ => None,
        };
        // Without a safe slot, stop the previous advance where it is safe.
        let goal = goal.filter(|&cell| {
            safe(cell, 1) && !orders.blocks_ground_cell(cell, false) && occupied.insert(cell)
        }).unwrap_or(u.cell);
        if distance_sq(u.cell, goal) > 4 {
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

fn slot(rank: usize, index: usize) -> (i32, i32) {
    let offset = [0, -1, 1, -2, 2, -3, 3, -4, 4][index % 9];
    (rank as i32 + 4 * (index / 9) as i32, offset)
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
    let slots: BTreeSet<_> = roles
        .into_iter()
        .flat_map(|r| (0..18).map(move |i| slot(r, i)))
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
            || x >= view.map_size.0 || y >= view.map_size.1
            || sim.playfield_bounds().is_some_and(|b| !b.contains_geometry_packed(i32::from(x), i32::from(y)))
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
        orders.attack_move(state, &[u], (x, y));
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
