//! Short local engagements for free line vehicles. No strategic chase.
use super::*;

fn crush(sim: &Simulation, rules: &RuleSet, tank: &Own, enemy: &Seen) -> bool {
    let Some(hull) = sim.interner().object_type(tank.type_id, rules) else {
        return false;
    };
    let Some((victim, status)) = sim.entities().get_with_status(enemy.id) else {
        return false;
    };
    let Some(terrain) = sim.resolved_terrain() else {
        return false;
    };
    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
    if crate::sim::movement::air_movement::is_high_flying_in_query(
        victim,
        status,
        &cells,
        Some((rules, sim.interner())),
    ) {
        return false;
    }
    let Some(unit) = sim.entities().get(tank.id) else {
        return false;
    };
    crate::sim::combat::veterancy::is_crusher(unit.veterancy.rank_kind(), hull)
        && sim.object_crushable_by_unit(tank.id, enemy.id, rules)
}

fn covered(view: &View, profiles: &Profiles, hull: &Profile, enemy: &Seen) -> bool {
    let mut small_arms = 0_i64;
    view.contacts().any(|guard| {
        if guard.id == enemy.id || guard.hp <= 0 {
            return false;
        }
        let d = distance_sq(guard.cell, enemy.cell);
        let threatens = |p: &Profile| {
            p.ground_range > 0 && p.rate_vs(hull) > 0 && d <= (p.ground_range.min(32) + 1).pow(2)
        };
        let Some(p) = profiles.get(guard.type_id) else {
            return false;
        };
        let gun = guard
            .cargo
            .first()
            .filter(|_| p.gunner)
            .and_then(|&id| profiles.part(Part::Gunner(guard.type_id, id)))
            .unwrap_or(p);
        // A short drive through a group of riflemen is worthwhile.
        // Sum their fire instead of treating one weak rifle as a turret.
        if guard.kind == Kind::Infantry && guard.cargo.is_empty() {
            if threatens(gun) {
                small_arms += gun.rate_vs(hull).saturating_mul(45) / 1000;
            }
            return small_arms >= i64::from(hull.hp.max(1)) / 6;
        }
        threatens(gun)
            || guard
                .cargo
                .iter()
                .filter(|_| p.occupy_fire || p.open_topped)
                .any(|&id| {
                    profiles
                        .part(Part::Rider(guard.type_id, id))
                        .is_some_and(threatens)
                })
    })
}

/// Close only on the infantry target the group already chose. A tank
/// keeps its place in the attack and does not chase a different squad.
pub(super) fn run_over(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    tank: &Own,
    hull: &Profile,
    enemy: &Seen,
) -> bool {
    let distance = distance_sq(tank.cell, enemy.cell);
    tank.kind == Kind::Vehicle
        && enemy.kind == Kind::Infantry
        && !enemy.invulnerable
        && !tank.docked
        && !tank.deployed
        && !tank.airborne
        && tank.on_bridge == enemy.on_bridge
        && !hull.flies
        && !hull.parasite
        && hull.speed > 0
        && tank.hp > hull.hp / 2
        && distance > 0
        && distance <= hull.ground_range.clamp(3, 5).pow(2)
        && crush(sim, rules, tank, enemy)
        && unit_reaches(sim, profiles, tank, enemy.cell, 0)
        && (tank.invulnerable || !covered(view, profiles, hull, enemy))
}

// A low-health income unit already under fire is worth a few more
// shots. A nearby infantryman must not turn that pursuit into a U-turn.
pub(super) fn finishing_miner(
    sim: &Simulation, v: &View, p: &Profiles, state: &ArmyState, tank: &Own, gun: &Profile,
) -> bool {
    let Some(last) = state.orders.get(&tank.id).filter(|o| o.kind == ATTACK) else { return false };
    let Some(e) = v.contact(last.target) else { return false };
    let Some(victim) = p.get(e.type_id) else { return false };
    (e.kind == Kind::Harvester || victim.mobile_refinery || victim.deploys_into_refinery)
        && !e.invulnerable && e.hp > 0 && i64::from(e.hp) * 4 <= i64::from(victim.hp)
        && (0..=(gun.ground_range.clamp(0, 32) + 1).pow(2)).contains(&distance_sq(e.cell, tank.cell))
        && gun.rate_vs(victim) > 0
        && (sim.entities().attack_target_of(tank.id).and_then(|t| t.object_id()) == Some(e.id)
            || v.frame.saturating_sub(last.frame) < 60)
}

// A miner can leave the base alarm radius during a chase. Use local
// reserves against its actual pursuer, without recalling an attack wave.
pub(super) fn protect_miners<'a>(
    sim: &Simulation, v: &View, p: &Profiles, s: &mut ArmyState, o: &mut Orders<'_>, spare: &[&'a Own],
) -> Vec<&'a Own> {
    let mut sent = Vec::new();
    let mut targets = Vec::new();
    for e in v.contacts() {
        let Some(id) = sim.entities().attack_target_of(e.id).and_then(|t| t.object_id()) else { continue };
        if let Some(miner) = v.unit(id)
            && !e.invulnerable && e.hp > 0 && !e.kind.building()
            && (miner.kind == Kind::Harvester || p.get(miner.type_id).is_some_and(|h|
                h.mobile_refinery || h.deploys_into_refinery))
            && p.get(e.type_id).is_some_and(|g| distance_sq(e.cell, miner.cell)
                <= (g.ground_range.clamp(1, 32) + 4).pow(2))
        {
            targets.push(e);
        }
    }
    for e in targets {
        let Some(victim) = p.get(e.type_id) else { continue };
        let mut help: Vec<_> = spare.iter().copied().filter(|u| {
            u.kind == Kind::Vehicle && !u.in_team && !u.docked && !u.deployed
                && !o.held(u.id) && o.available_for(u.id, Duty::Defend)
                && !out_with_attack(s, u.id)
                && (s.guard.contains(&u.id) || oil_post::available(v, s, u))
                && distance_sq(e.cell, u.cell) <= 22 * 22
                && p.get(u.type_id).is_some_and(|gun| gun.speed > 0 && u.hp > gun.hp / 2
                    && gun.passengers == 0 && !gun.flies && !gun.parasite && gun.rate_vs(victim) > 0
                    && (distance_sq(e.cell, u.cell) <= gun.ground_range.clamp(1, 32).pow(2)
                        || !covered(v, p, gun, e) && unit_reaches(sim, p, u, e.cell, 1)))
        }).collect();
        help.sort_by_key(|u| (distance_sq(u.cell, e.cell), u.id));
        for unit in help.into_iter().take(2) {
            o.during(Duty::Defend, |o| o.attack(s, &[unit], e));
            if s.orders.get(&unit.id).is_some_and(|last| last.kind == ATTACK && last.target == e.id) {
                o.hold(unit.id);
                sent.push(unit);
            }
        }
    }
    sent
}

pub(super) fn local<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    spare: &[&'a Own],
) -> Vec<&'a Own> {
    let mut sent = Vec::new();
    let mut patrols = 0;
    let mut tanks = spare
        .iter()
        .copied()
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
                && !orders.held(unit.id)
                && oil_post::available(view, state, unit))
            .then_some((unit, p))
        })
        .collect::<Vec<_>>();
    if tanks.is_empty() {
        return sent;
    }
    let intruders = view.nearby(tanks.iter().map(|(u, _)| (u.cell, 30)), |e| {
        e.hp > 0
            && !e.invulnerable
            && (e.kind == Kind::Harvester
                || sim
                    .entities()
                    .get(e.id)
                    .is_some_and(|unit| unit.category().is_infantry()))
    });
    for enemy in intruders {
        let Some(target) = profiles.get(enemy.type_id) else {
            continue;
        };
        if target.flies {
            continue;
        }
        let foot = enemy.kind != Kind::Harvester;
        if !foot && patrols >= 2 {
            continue;
        }
        // A crush must reach this exact cell. A redirected attack-move
        // would also go uncounted against the patrol limit. Tanks already
        // in range can still fire without entering the building.
        let blocked = orders.blocks_ground_cell(enemy.cell, false);
        if foot && blocked {
            continue;
        }
        let home = !foot
            && view.own.iter().any(|b| {
                b.kind.building()
                    && distance_sq(b.cell, enemy.cell) <= 15 * 15
                    && profiles
                        .get(b.type_id)
                        .is_some_and(|p| p.construction_yard || p.refinery || p.is_weapons_factory)
            });
        tanks.sort_by_key(|(u, _)| (distance_sq(u.cell, enemy.cell), u.id));
        let mut remaining = if home { 2 - patrols } else { 1 };
        for &(tank, hull) in &tanks {
            let d = distance_sq(tank.cell, enemy.cell);
            if orders.held(tank.id)
                || tank.on_bridge != enemy.on_bridge
                || d == 0
                || d > (if foot {
                    hull.ground_range.clamp(3,5)
                } else if home {
                    30
                } else {
                    hull.ground_range
                })
                .pow(2)
                || !unit_reaches(sim, profiles, tank, enemy.cell, 0)
            {
                continue;
            }

            if foot {
                if finishing_miner(sim, view, profiles, state, tank, hull)
                    || !run_over(sim, rules, view, profiles, tank, hull, enemy) {
                    continue;
                }
                orders.crush_move(state, tank, enemy.cell);
            } else {
                let close = tactics::can_fire_now(sim, rules, tank.id, enemy.id);
                if (!close && (blocked || !home || d <= hull.ground_range.pow(2)))
                    || hull.rate_vs(target) <= 0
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
                    if let Some(order) = state.orders.get(&tank.id)
                        && order.kind == ATTACK_MOVE
                        && view.frame.saturating_sub(order.frame) < 150
                        && tank.mission == Some(MissionType::Move)
                    {
                        if distance_sq(decode_cell_key(order.target), enemy.cell) > 6 * 6 {
                            continue;
                        }
                        orders.hold(tank.id);
                        sent.push(tank);
                        patrols += 1;
                        remaining -= 1;
                        if remaining == 0 {
                            break;
                        }
                        continue;
                    }
                    orders.attack_move(state, &[tank], enemy.cell);
                }
            }
            if state.orders.get(&tank.id).is_some_and(|o| {
                (foot && o.kind == CRUSH_MOVE && o.target == cell_key(enemy.cell))
                    || (!foot
                        && ((o.kind == ATTACK && o.target == enemy.id)
                            || (o.kind == ATTACK_MOVE && o.target == cell_key(enemy.cell))))
            }) {
                orders.hold(tank.id);
                sent.push(tank);
                if !foot {
                    patrols += 1;
                }
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
    }
    sent
}
