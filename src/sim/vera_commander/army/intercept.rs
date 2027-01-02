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

// A tank already guarding a position can run over its current opponent
// without leaving the post. The active order belongs to that same duty.
pub(super) fn guard_contact(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    tank: &Own,
    post: (u16, u16),
    radius: i32,
) -> bool {
    if tank.kind != Kind::Vehicle
        || orders.held(tank.id)
        || tank.passengers != 0
        || distance_sq(tank.cell, post) > radius.pow(2)
    {
        return false;
    }
    if state
        .orders
        .get(&tank.id)
        .is_some_and(|o| o.kind == CRUSH_MOVE && active_crush(tank, o, view.frame))
    {
        return true;
    }
    let Some(foe) = sim
        .entities()
        .attack_target_of(tank.id)
        .and_then(|t| t.object_id())
        .and_then(|id| view.contact(id))
        .filter(|e| e.hp > 0 && distance_sq(e.cell, post) <= radius.pow(2))
    else {
        return false;
    };
    let Some(hull) = profiles.get(tank.type_id) else {
        return false;
    };
    if hull.gunner
        || hull.open_topped
        || hull.repair_range > 0
        || orders.blocks_ground_cell(foe.cell, false)
        || !run_over(sim, rules, view, profiles, tank, hull, foe)
        || state.orders.iter().any(|(&id, o)| {
            id != tank.id
                && o.kind == CRUSH_MOVE
                && o.target == cell_key(foe.cell)
                && view.frame.saturating_sub(o.frame) < 90
        })
    {
        return false;
    }
    // A land connection around an inlet is too long for a local crush.
    let Some(reach) = reach_of(sim, profiles, tank) else {
        return false;
    };
    let n = isqrt(distance_sq(tank.cell, foe.cell));
    if (1..n).any(|step| {
        let at = toward(tank.cell, foe.cell, step);
        !reaches(sim, reach, at, 0) || orders.blocks_ground_cell(at, false)
    }) {
        return false;
    }
    orders.crush_move(state, tank, foe.cell);
    state
        .orders
        .get(&tank.id)
        .is_some_and(|o| o.kind == CRUSH_MOVE && o.target == cell_key(foe.cell))
}

pub(super) fn active_crush(u: &Own, last: &LastOrder, frame: u32) -> bool {
    u.mission == Some(MissionType::Move)
        && u.cell != decode_cell_key(last.target)
        && frame.saturating_sub(last.frame) < 90
}

// A low-health income unit already under fire is worth a few more
// shots. A nearby infantryman must not turn that pursuit into a U-turn.
pub(super) fn finishing_miner(
    sim: &Simulation,
    v: &View,
    p: &Profiles,
    state: &ArmyState,
    tank: &Own,
    gun: &Profile,
) -> bool {
    let Some(last) = state.orders.get(&tank.id).filter(|o| o.kind == ATTACK) else {
        return false;
    };
    let Some(e) = v.contact(last.target) else {
        return false;
    };
    let Some(victim) = p.get(e.type_id) else {
        return false;
    };
    (e.kind == Kind::Harvester || victim.mobile_refinery || victim.deploys_into_refinery)
        && !e.invulnerable
        && e.hp > 0
        && i64::from(e.hp) * 4 <= i64::from(victim.hp)
        && (0..=(gun.ground_range.clamp(0, 32) + 1).pow(2))
            .contains(&distance_sq(e.cell, tank.cell))
        && gun.rate_vs(victim) > 0
        && sim
            .entities()
            .attack_target_of(tank.id)
            .and_then(|t| t.object_id())
            == Some(e.id)
}

// Respond to confirmed attacks even outside the home alarm radius. A
// strike aircraft can cross the map while a reserve moves a few cells.
// Send AA to the mine, never order it to chase the sortie home.
pub(super) fn protect_miners<'a>(
    sim: &Simulation,
    rules: &RuleSet,
    v: &View,
    p: &Profiles,
    s: &mut ArmyState,
    o: &mut Orders<'_>,
    spare: &[&'a Own],
) -> Vec<&'a Own> {
    let mut sent = Vec::new();
    let mut advance_guard = BTreeSet::new();
    for e in v
        .contacts()
        .filter(|e| !e.invulnerable && e.hp > 0 && !e.kind.building())
    {
        let Some(miner) = sim
            .entities()
            .attack_target_of(e.id)
            .and_then(|t| t.object_id())
            .and_then(|id| v.unit(id))
        else {
            continue;
        };
        let Some(victim) = p.get(e.type_id) else {
            continue;
        };
        if miner.kind != Kind::Harvester
            && !p
                .get(miner.type_id)
                .is_some_and(|h| h.mobile_refinery || h.deploys_into_refinery)
        {
            continue;
        }
        let margin = if victim.flies { 12 } else { 4 };
        let distance = distance_sq(e.cell, miner.cell);
        let incoming = distance > (victim.ground_range.clamp(1, 32) + margin).pow(2);
        // A reserve can take as long to reach the mine as its attacker.
        // Prepare one screen at home when a mobile ground attacker has
        // already committed. Do not send it out to meet a distant contact.
        if incoming && (victim.flies || victim.naval || victim.speed <= 0
            || distance > 48 * 48 || advance_guard.contains(&miner.id)
            || !v.own.iter().any(|u| u.kind.building()
                && distance_sq(u.cell, miner.cell) <= 10 * 10
                && p.get(u.type_id).is_some_and(|b| b.refinery || b.construction_yard)))
        {
            continue;
        }
        let post = if victim.flies { miner.cell } else { toward(miner.cell, e.cell, 3) };
        let mut help: Vec<_> = spare
            .iter()
            .copied()
            .filter_map(|u| {
                if u.kind != Kind::Vehicle
                    || u.in_team
                    || u.docked
                    || u.deployed
                    || u.deploy_transitioning
                    || o.held(u.id)
                    || !o.available_for(u.id, Duty::Defend)
                    || out_with_attack(s, u.id)
                    || !(s.guard.contains(&u.id) || oil_post::available(v, s, u))
                    || distance_sq(miner.cell, u.cell) > 22 * 22
                    || incoming && u.mission == Some(MissionType::Attack)
                {
                    return None;
                }
                let gun = fighting_profile(p, u)?;
                if gun.speed <= 0
                    || u.hp <= gun.hp / 2
                    || gun.flies
                    || gun.parasite
                    || (gun.passengers > 0 && !gun.gunner)
                    || gun.rate_vs(victim) <= 0
                    || (!victim.flies && gun.vs_ground[victim.armor] <= 0)
                {
                    return None;
                }
                let shot = !victim.airport_bound && tactics::can_fire_now(sim, rules, u.id, e.id);
                if !shot
                    && (!unit_reaches(sim, p, u, post, 2)
                        || (!incoming && !victim.flies && covered(v, p, gun, e)))
                {
                    return None;
                }
                Some((u, shot))
            })
            .collect();
        help.sort_by_key(|(u, shot)| (!shot, distance_sq(u.cell, post), u.id));
        let before = sent.len();
        for (unit, shot) in help {
            o.during(Duty::Defend, |o| {
                if shot {
                    o.attack(s, &[unit], e);
                } else {
                    // Retain a nearby defensive post as the miner loads.
                    let keep = s.orders.get(&unit.id).filter(|last|
                        last.kind == ATTACK_MOVE && o.duty_of(s, unit.id) == Some(Duty::Defend)
                        && distance_sq(decode_cell_key(last.target), post) <= 4 * 4);
                    let at = keep.map_or(post, |last| decode_cell_key(last.target));
                    o.attack_move(s, &[unit], at);
                }
            });
            if o.duty_of(s, unit.id) == Some(Duty::Defend) {
                o.hold(unit.id);
                sent.push(unit);
                if incoming {
                    advance_guard.insert(miner.id);
                    break;
                }
                if sent.len() - before == 2 {
                    break;
                }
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
