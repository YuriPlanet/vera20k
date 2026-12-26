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
    let guns: Vec<_> = view
        .seen
        .iter()
        .filter_map(|e| {
            let hull = profiles.get(e.type_id)?;
            let p = e
                .cargo
                .first()
                .filter(|_| hull.gunner)
                .and_then(|&g| profiles.part(Part::Gunner(e.type_id, g)))
                .unwrap_or(hull);
            let range =
                (if ground { p.ground_range } else { 0 }).max(if air { p.air_range } else { 0 });
            (range > 0).then_some((e.cell, range))
        })
        .collect();
    let safe = |at, margin: i32| {
        guns.iter()
            .all(|&(cell, r)| distance_sq(at, cell) > (r + margin).pow(2))
    };
    if safe(state.step, 1) || !safe(center, 1) || group.iter().any(|u| !safe(u.cell, 0)) {
        return false;
    }
    let mut assigned = 0;
    for (index, &u) in group.iter().enumerate() {
        if orders.held(u.id) || u.docked || u.deployed || u.deploy_transitioning {
            continue;
        }
        let offset = (index % 7) as i32 - 3;
        let line = sideways(center, center, state.step, offset);
        let goal = match reach_of(sim, profiles, u) {
            Some(reach) => reach_cell(sim, reach, line, 2),
            None if u.airborne => Some(line),
            _ => None,
        };
        let Some(goal) =
            goal.filter(|&cell| safe(cell, 1) && !orders.blocks_ground_cell(cell, false))
        else {
            continue;
        };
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
