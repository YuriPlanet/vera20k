//! Short local engagements for free line vehicles. No strategic chase.
use super::*;
use crate::sim::movement::bump_crush::{CrushCapability, CrushTarget, can_crush};

fn crush(sim: &Simulation, rules: &RuleSet, view: &View, tank: &Own, enemy: &Seen) -> bool {
    let Some(hull) = sim.interner().object_type(tank.type_id, rules) else {
        return false;
    };
    let Some(unit) = sim.entities().get(enemy.id) else {
        return false;
    };
    let Some(ty) = sim.interner().object_type(unit.type_ref(), rules) else {
        return false;
    };
    can_crush(
        CrushCapability::new(hull.crusher, hull.omni_crusher),
        CrushTarget {
            category: unit.category(),
            crushable: ty.crushable,
            deploy_crush_immune: unit.native_crush_immunity() != 0,
            omni_crush_resistant: ty.omni_crush_resistant,
            iron_curtained: enemy.invulnerable,
            owner: unit.owner(),
        },
        |owner| !view.enemies.contains(&owner),
    )
}

fn covered(view: &View, profiles: &Profiles, hull: &Profile, enemy: &Seen) -> bool {
    view.contacts().any(|guard| {
        if guard.id == enemy.id || guard.hp <= 0 {
            return false;
        }
        let d = distance_sq(guard.cell, enemy.cell);
        let threatens = |p: &Profile| {
            p.ground_range > 0 && p.rate_vs(hull) > 0 && d <= (p.ground_range.min(32) + 1).pow(2)
        };
        profiles.get(guard.type_id).is_some_and(|p| {
            (guard.kind != Kind::Infantry && threatens(p))
                || (p.occupy_fire && !guard.cargo.is_empty() && d <= 8 * 8)
        }) || guard
            .cargo
            .iter()
            .any(|&id| profiles.get(id).is_some_and(threatens))
    })
}

pub(super) fn local(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    resting: &mut BTreeSet<u64>,
) {
    let mut tanks = view
        .army()
        .filter_map(|unit| {
            let p = profiles.get(unit.type_id)?;
            (unit.kind == Kind::Vehicle
                && p.speed > 0
                && p.ground_range > 0
                && p.ground_range <= 7
                && !p.flies
                && !p.parasite
                && !p.gunner
                && !p.open_topped
                && p.passengers == 0
                && !unit.airborne
                && !unit.deployed
                && unit.hp > p.hp / 2
                && !resting.contains(&unit.id)
                && !orders.held(unit.id)
                && oil_post::available(view, state, unit))
            .then_some((unit, p))
        })
        .collect::<Vec<_>>();
    if tanks.is_empty() {
        return;
    }
    let intruders = view.nearby(tanks.iter().map(|(u, _)| (u.cell, 13)), |e| {
        e.hp > 0 && !e.invulnerable && matches!(e.kind, Kind::Harvester | Kind::Infantry)
    });
    for enemy in intruders {
        let Some(target) = profiles.get(enemy.type_id) else {
            continue;
        };
        let foot = enemy.kind == Kind::Infantry;
        let home = !foot
            && view.own.iter().any(|b| {
                b.kind.building()
                    && distance_sq(b.cell, enemy.cell) <= 15 * 15
                    && profiles
                        .get(b.type_id)
                        .is_some_and(|p| p.construction_yard || p.refinery || p.is_weapons_factory)
            });
        tanks.sort_by_key(|(u, _)| (distance_sq(u.cell, enemy.cell), u.id));
        let mut remaining = if home { 2 } else { 1 };
        for &(tank, hull) in &tanks {
            let d = distance_sq(tank.cell, enemy.cell);
            if orders.held(tank.id)
                || tank.on_bridge != enemy.on_bridge
                || d == 0
                || d > (if foot {
                    3
                } else if home {
                    13
                } else {
                    hull.ground_range
                })
                .pow(2)
                || !unit_reaches(sim, profiles, tank, enemy.cell, 0)
            {
                continue;
            }
            let close = d <= hull.ground_range.pow(2);
            if foot {
                if !hull.crusher
                    || !crush(sim, rules, view, tank, enemy)
                    || covered(view, profiles, hull, enemy)
                {
                    continue;
                }
                orders.move_to_exact(state, tank, enemy.cell);
            } else {
                if hull.rate_vs(target) <= 0
                    || hull.vs_ground[target.armor] <= 0
                    || (!close && covered(view, profiles, hull, enemy))
                    || matches!(tank.mission, Some(MissionType::Attack))
                        && !state
                            .orders
                            .get(&tank.id)
                            .is_some_and(|o| o.kind == ATTACK && o.target == enemy.id)
                {
                    continue;
                }
                if close {
                    orders.attack(state, &[tank], enemy);
                } else {
                    // Approach a fixed point, so a miner returning home cannot tow a patrol away.
                    orders.attack_move(state, &[tank], enemy.cell);
                }
            }
            if state.orders.get(&tank.id).is_some_and(|o| {
                (foot && o.kind == MOVE && o.target == cell_key(enemy.cell))
                    || (!foot
                        && ((o.kind == ATTACK && o.target == enemy.id)
                            || (o.kind == ATTACK_MOVE && o.target == cell_key(enemy.cell))))
            }) {
                orders.hold(tank.id);
                resting.insert(tank.id);
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
    }
}
