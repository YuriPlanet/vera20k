//! Keep the screen close to mobile batteries, including during approach.
use super::*;

fn battery(p: &Profile) -> bool {
    !p.flies
        && matches!(p.kind, Kind::Vehicle | Kind::Naval)
        && p.ground_range
            >= if p.naval {
                crate::sim::ai_tower_caps::SIEGE_RANGE
            } else {
                8
            }
        && p.rate_vs_buildings() > 0
}

pub(super) fn advance(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    firing: &[u64],
    goal: (u16, u16),
) {
    let mut guns = firing.to_vec();
    for &u in group {
        if !orders.held(u.id)
            && !u.docked
            && !u.deploy_transitioning
            && profiles.get(u.type_id).is_some_and(battery)
            && !guns.contains(&u.id)
        {
            guns.push(u.id);
        }
    }
    if !guns.is_empty() {
        screen(sim, view, profiles, state, orders, group, &guns, Some(goal));
    }
}

#[cfg(all(test, tests_sim_commander))]
pub(super) fn cover(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    firing: &[u64],
) {
    screen(sim, view, profiles, state, orders, group, firing, None);
}

fn screen(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    group: &[&Own],
    firing: &[u64],
    goal: Option<(u16, u16)>,
) {
    // Share a single reserve across the battery. Keep a third of the
    // mobile line free to advance even if several launchers are threatened.
    let firing: BTreeSet<_> = firing.iter().copied().collect();
    let mut candidates = BTreeMap::new();
    let mut line = 0;
    for &u in group {
        if !matches!(u.kind, Kind::Vehicle | Kind::Naval)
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
            && !battery(p)
            && (p.naval || p.ground_range < 8)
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
    // When the battery can clear a garrison, do not send the rest
    // of the local column through the occupants' fire.
    let anchors: BTreeSet<_> = group
        .iter()
        .copied()
        .filter(|gun| {
            goal.is_some()
                && firing.contains(&gun.id)
                && orders.held(gun.id)
                && state
                    .orders
                    .get(&gun.id)
                    .filter(|o| o.kind == ATTACK)
                    .and_then(|o| view.contact(o.target))
                    .is_some_and(|e| {
                        !e.cargo.is_empty()
                            && profiles.get(e.type_id).is_some_and(|p| p.occupy_fire)
                    })
        })
        .map(|gun| gun.id)
        .collect();
    let pinned = !anchors.is_empty();
    let mut reserve = if pinned {
        line
    } else {
        (line * 2 / 3).max(line.min(1))
    };
    if reserve == 0 {
        return;
    }
    let contacts = super::super::view::ContactGrid::new(
        view.contacts()
            .filter(|e| e.kind.fights() && !e.invulnerable && e.hp > 0),
    );
    let mut battery: Vec<_> = group
        .iter()
        .copied()
        .filter(|u| matches!(u.kind, Kind::Vehicle | Kind::Naval) && firing.contains(&u.id))
        .collect();
    battery.sort_by_key(|gun| (!anchors.contains(&gun.id), !orders.held(gun.id)));
    for gun in battery {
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
            .filter(|(u, _)| {
                u.kind == gun.kind
                    && !orders.held(u.id)
                    && (gun.kind != Kind::Naval || counterbattery::same_sea(sim, u.cell, gun.cell))
            });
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
        let count = reserve
            .min(ready.len())
            .min(if pinned { line } else { (1 + incoming).max(2) });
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
            } else if !pinned
                && !orders.held(gun.id)
                && let Some(goal) = goal
            {
                // Follow a moving launcher in short steps. Do not send the
                // screen ahead into a tower while the launcher catches up.
                let ahead = toward(gun.cell, goal, 2);
                let slot = if u.kind == Kind::Naval {
                    reachable_near(sim, MovementZone::Water, u.cell, ahead, 2)
                } else {
                    reach_of(sim, profiles, u).and_then(|r| reach_cell(sim, r, ahead, 2))
                };
                if let Some(cell) = slot
                    && distance_sq(u.cell, cell) > 4
                {
                    orders.move_to(state, &[u], cell);
                } else if matches!(u.mission, Some(MissionType::Move | MissionType::Attack)) {
                    orders.push([Command::Stop { entity_id: u.id }]);
                    state.orders.remove(&u.id);
                }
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

#[cfg(all(test, tests_sim_commander))]
#[test]
fn batteries_follow_weapon_profiles_on_land_and_water() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let r = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(r, 7, 64);
    sim.intern_rule_type_ids(r);
    sim.resolve_type_handles(r);
    let ps = Profiles::new(sim.interner(), r);
    for name in [
        "SREF", "V3", "TELE", "DRED", "CARRIER", "BSUB", "DEST", "HTNK",
    ] {
        let p = ps.get(sim.interner().get(name).unwrap()).unwrap();
        assert_eq!(
            battery(p),
            !matches!(name, "DEST" | "HTNK"),
            "{name} range {} vs buildings {}",
            p.ground_range,
            p.rate_vs_buildings()
        );
    }
}
