//! Keep nearby combat vehicles with each firing ground launcher.
//! The normal march takes them along again when the battery moves.
use super::*;

pub(super) fn cover(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    firing: &[u64],
) {
    // Share a single reserve across the battery. Keep a third of the
    // mobile line free to advance even if several launchers are threatened.
    let line = group
        .iter()
        .filter(|u| {
            u.kind == Kind::Vehicle
                && !firing.contains(&u.id)
                && !orders.held(u.id)
                && !u.docked
                && !u.deployed
                && !u.deploy_transitioning
                && fighting_profile(profiles, u).is_some_and(|p| {
                    p.speed > 0
                        && p.ground_range < 8
                        && p.repair_range == 0
                        && (p.hits_ground() || p.hits_air())
                })
        })
        .count();
    let mut reserve = (line * 2).div_ceil(3);
    for gun in group
        .iter()
        .copied()
        .filter(|u| u.kind == Kind::Vehicle && firing.contains(&u.id))
    {
        let guards: Vec<_> = group
            .iter()
            .copied()
            .filter_map(|u| {
                if u.kind != Kind::Vehicle
                    || orders.held(u.id)
                    || u.docked
                    || u.deployed
                    || u.deploy_transitioning
                    || distance_sq(u.cell, gun.cell) > 8 * 8
                {
                    return None;
                }
                let p = fighting_profile(profiles, u)?;
                (p.speed > 0
                    && p.ground_range < 8
                    && p.repair_range == 0
                    && (p.hits_ground() || p.hits_air()))
                .then_some((u, p))
            })
            .collect();
        let Some(launcher) = profiles.get(gun.type_id) else {
            continue;
        };
        let mut ready: Vec<_> = guards
            .into_iter()
            .map(|(u, p)| {
                let threat = view
                    .seen
                    .iter()
                    .filter(|e| {
                        e.kind.fights()
                            && distance_sq(e.cell, gun.cell) <= 8 * 8
                            && profiles.get(e.type_id).is_some_and(|their| {
                                their.rate_vs(launcher) > 0
                                    && objective::damage_in_reach(
                                        sim,
                                        u,
                                        p,
                                        e,
                                        their,
                                        distance_sq(e.cell, u.cell),
                                    ) > 0
                            })
                    })
                    .min_by_key(|e| (distance_sq(e.cell, gun.cell), e.id));
                (u, p, threat)
            })
            .collect();
        ready.sort_by_key(|(u, p, e)| {
            (
                e.is_none(),
                !p.hits_air(),
                distance_sq(u.cell, gun.cell),
                u.id,
            )
        });
        let incoming = view
            .contacts()
            .filter(|e| {
                e.kind.fights()
                    && distance_sq(e.cell, gun.cell) <= 8 * 8
                    && profiles
                        .get(e.type_id)
                        .is_some_and(|p| p.rate_vs(launcher) > 0)
            })
            .count();
        let count = reserve.min(ready.len()).min((1 + incoming).max(2));
        reserve -= count;
        for (u, _, threat) in ready.into_iter().take(count) {
            if let Some(e) = threat {
                orders.attack(state, &[u], e);
            } else if distance_sq(u.cell, gun.cell) > 9
                && let Some(reach) = reach_of(sim, profiles, u)
                && let Some(cell) = reach_cell(sim, reach, toward(gun.cell, u.cell, 2), 1)
            {
                orders.move_to(state, &[u], cell);
            } else if state
                .orders
                .get(&u.id)
                .is_some_and(|o| matches!(o.kind, ATTACK | MOVE | ATTACK_MOVE))
                || matches!(u.mission, Some(MissionType::Move | MissionType::Attack))
            {
                orders.push([Command::Stop { entity_id: u.id }]);
                state.orders.remove(&u.id);
            }
            orders.hold(u.id);
        }
    }
}
