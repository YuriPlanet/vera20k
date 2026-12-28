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
    let firing: BTreeSet<_> = firing.iter().copied().collect();
    let mut candidates = BTreeMap::new();
    let mut line = 0;
    for &u in group {
        if u.kind != Kind::Vehicle
            || firing.contains(&u.id)
            || orders.held(u.id)
            || u.docked
            || u.deployed
            || u.deploy_transitioning
        {
            continue;
        }
        if let Some(p) = fighting_profile(profiles, u)
            && p.speed > 0
            && p.ground_range < 8
            && p.repair_range == 0
            && (p.hits_ground() || p.hits_air())
        {
            candidates
                .entry(u.cell)
                .or_insert_with(Vec::new)
                .push((u, p));
            line += 1usize;
        }
    }
    let mut reserve = line * 2 / 3;
    if reserve == 0 {
        return;
    }
    let contacts = super::super::view::ContactGrid::new(
        view.contacts()
            .filter(|e| e.kind.fights() && !e.invulnerable && e.hp > 0),
    );
    for &gun in group
        .iter()
        .filter(|u| u.kind == Kind::Vehicle && firing.contains(&u.id))
    {
        if reserve == 0 {
            break;
        }
        let Some(launcher) = profiles.get(gun.type_id) else {
            continue;
        };
        let (x, y) = gun.cell;
        let lo = (x.saturating_sub(8), y.saturating_sub(8));
        let hi = (x.saturating_add(8), y.saturating_add(8));
        let guards = candidates
            .range(lo..=hi)
            .filter(|(cell, _)| distance_sq(**cell, gun.cell) <= 8 * 8)
            .flat_map(|(_, units)| units.iter().copied())
            .filter(|(u, _)| !orders.held(u.id));
        // Resolve the attackers once per launcher, nearest first. A guard
        // only needs the first threat its weapon can actually reach.
        let mut threats: Vec<_> = contacts
            .within(gun.cell, 8)
            .filter_map(|e| {
                let their = profiles.get(e.type_id)?;
                (their.rate_vs(launcher) > 0).then_some((e, their))
            })
            .collect();
        threats.sort_unstable_by_key(|(e, _)| (distance_sq(e.cell, gun.cell), e.id));
        let next_target = |u: &Own, p: &Profile, orders: &Orders<'_>| {
            threats.iter().find_map(|&(enemy, their)| {
                if !orders.needs_fire(enemy) {
                    return None;
                }
                let distance = distance_sq(enemy.cell, u.cell);
                let damage = objective::damage_in_reach(sim, u, p, enemy, their, distance);
                (damage > 0).then_some((enemy, damage))
            })
        };
        let mut ready: Vec<_> = guards
            .map(|(u, p)| (u, p, next_target(u, p, orders)))
            .collect();
        ready.sort_by_key(|(u, p, e)| {
            (
                e.is_none(),
                !p.hits_air(),
                distance_sq(u.cell, gun.cell),
                u.id,
            )
        });
        let incoming = threats.len();
        let count = reserve.min(ready.len()).min((1 + incoming).max(2));
        reserve -= count;
        for (u, p, threat) in ready.into_iter().take(count) {
            // Earlier escorts and the advancing force share this damage budget.
            let shot = threat.and_then(|(enemy, damage)| {
                if orders.needs_fire(enemy) {
                    Some((enemy, damage))
                } else {
                    next_target(u, p, orders)
                }
            });
            if let Some((enemy, damage)) = shot {
                orders.assign_damage(enemy, damage);
                orders.attack(state, &[u], enemy);
            } else if distance_sq(u.cell, gun.cell) > 9
                && let Some(reach) = reach_of(sim, profiles, u)
                && let Some(cell) = reach_cell(sim, reach, toward(gun.cell, u.cell, 2), 1)
            {
                if threats.is_empty() {
                    orders.during(Duty::Escort, |orders| orders.reposition(state, u, cell));
                } else {
                    orders.during(Duty::Escort, |orders| orders.move_to(state, &[u], cell));
                }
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
