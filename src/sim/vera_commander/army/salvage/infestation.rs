//! An infested hull may be lost long before routine repair or salvage.
use super::super::super::model::isqrt;
use super::super::{ENTER, fighting_profile, jet_repair, unit_reaches};
use super::*;
use crate::sim::commander_bridge::{accepts_salvage, bite_budget};

use super::super::LastOrder;
use crate::sim::{combat::TargetKind, command::Command};

const FINISH: u8 = 24;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rescue {
    Mechanic,
    Bay,
    Grinder,
}

// Use the travel estimate from allied response planning. This is a lower
// bound on route length, not a promise that a unit will reach its bay.
pub(super) fn travel(d: i32, range: i32, speed: i32) -> i32 {
    (isqrt(d) - range).max(0).saturating_mul(60) / speed.max(1)
}

pub(super) fn respond(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    reserve: &mut BTreeSet<u64>,
) -> Option<i32> {
    let mut depot = None;
    rescue::cover(sim, view, profiles, state, orders, reserve);
    let mut patients: Vec<_> = view
        .own
        .iter()
        .filter_map(|u| {
            if u.category != EntityCategory::Unit
                || u.docked
                || u.in_team
                || u.airborne
                || u.deploy_transitioning
                || u.invulnerable
                || reserve.contains(&u.id)
            {
                return None;
            }
            let _e = sim.entities().get(u.id)?;
            if !sim.entities().parasite(u.id).is_infested() {
                return None;
            }
            let p = profiles.get(u.type_id)?;
            if p.organic
                || p.naval
                || p.flies
                || u.hp >= p.hp && !rescue::valuable(sim, u, p.cost)
                || u.hp <= 0
            {
                return None;
            }
            Some((bite_budget(sim, rules, u.id, u.hp, p.armor)?, u, p))
        })
        .collect();
    if patients.is_empty() && !state.orders.values().any(|o| o.kind == FINISH) {
        return None;
    }
    patients.sort_by_key(|((life, _), u, _)| (*life, u.id));
    let mut firing = BTreeSet::new();
    let mut claimed = BTreeMap::new();
    for (&id, o) in &state.orders {
        if view.unit(id).is_none() {
            continue;
        }
        if let Some(bay) = jet_repair::reserved_bay(o, view.frame).or_else(|| {
            (o.kind == ENTER && view.frame.saturating_sub(o.frame) < 900).then_some(o.target)
        }) {
            claimed.insert(bay, id);
        }
    }
    for ((life, threshold), u, p) in patients {
        if let Some(id) = rescue::jump(sim, rules, view, u) {
            orders.enter(state, &[u], id);
            reserve.insert(u.id);
            continue;
        }
        let valuable = rescue::valuable(sim, u, p.cost);
        let reachable = |cell, radius| {
            sim.zone_grid().is_none() || unit_reaches(sim, profiles, u, cell, radius)
        };
        let mut options = Vec::new();
        for b in &view.own {
            if b.id == u.id || reserve.contains(&b.id) {
                continue;
            }
            let d = distance_sq(u.cell, b.cell);
            let Some(entity) = sim.entities().get(b.id) else {
                continue;
            };
            if b.kind.building() {
                let Some(ty) = sim.interner().object_type(b.type_id, rules) else {
                    continue;
                };
                if ty.naval
                    || !entity.building_online()
                    || entity.in_construction_bstate()
                    || matches!(
                        b.mission,
                        Some(MissionType::Selling | MissionType::Construction)
                    )
                {
                    continue;
                }
                let mode = if ty.unit_repair
                    && !ty.helipad
                    && crate::sim::commander_bridge::can_pay_for_repair(sim, rules, u.id, ty)
                    && entity.seldom.radio_contacts.has_free_or(u.id)
                    && claimed.get(&b.id).is_none_or(|&id| id == u.id)
                {
                    Rescue::Bay
                } else if ty.grinding
                    && u.passengers == 0
                    && u.kind != Kind::Mcv
                    && accepts_salvage(sim, rules, b.id, u.id)
                {
                    Rescue::Grinder
                } else {
                    continue;
                };
                if p.speed > 0 && reachable(b.cell, 2) {
                    options.push((travel(d, 1, p.speed), mode, b.id));
                }
            } else if !b.in_team
                && !b.docked
                && !b.deploy_transitioning
                && !sim.entities().parasite(b.id).is_infested()
                && let Some(kit) = fighting_profile(profiles, b)
                && kit.repair[p.armor] > 0
                && kit.repair_range > 0
                && (d <= kit.repair_range.saturating_pow(2)
                    || (kit.speed > 0 && unit_reaches(sim, profiles, b, u.cell, kit.repair_range)))
            {
                options.push((
                    travel(d, kit.repair_range, kit.speed),
                    Rescue::Mechanic,
                    b.id,
                ));
            }
        }
        // A mechanic already in range can still beat the last bite.
        let best = options
            .into_iter()
            .filter(|&(eta, mode, _)| eta < life || (eta == 0 && mode == Rescue::Mechanic))
            .min_by_key(|&(eta, mode, id)| (mode == Rescue::Grinder, eta, mode, id));
        if let Some((eta, car, crew)) =
            rescue::transfer(sim, rules, view, profiles, state, reserve, u, p.armor)
            && eta < life
            && best.is_none_or(|(time, mode, _)| mode == Rescue::Grinder || time > eta)
        {
            if let Some(crew) = crew {
                orders.enter(state, &[crew], car.id);
                reserve.insert(crew.id);
            } else if u.mission != Some(MissionType::Unload) {
                orders.unload(u.id);
                state.orders.remove(&u.id);
            }
            // Meet the gunner beside the exit while the carrier turns.
            if crew.is_none() {
                if !state
                    .orders
                    .get(&car.id)
                    .is_some_and(|o| o.kind == rescue::SWAP && o.target == u.id)
                    && let Some(cell) = rescue::pickup(sim, profiles, u, car)
                {
                    orders.move_to_exact(state, car, cell);
                }
            } else if matches!(car.mission, Some(MissionType::Move | MissionType::Attack)) {
                orders.push([Command::Stop { entity_id: car.id }]);
            }
            state.orders.insert(
                car.id,
                LastOrder {
                    kind: rescue::SWAP,
                    target: u.id,
                    frame: view.frame,
                },
            );
            reserve.extend([u.id, car.id]);
            continue;
        }
        if valuable && best.is_none_or(|(_, mode, _)| mode == Rescue::Grinder) {
            let construction = rescue::prepare(sim, rules, view, life);
            // A queue or a bay can clear before the next bites. Recheck on
            // the way home before committing an expensive hull to disposal.
            if construction.is_some() || (u.hp > p.hp / 2 && life > 120) {
                depot = depot.or(construction.flatten());
                if let Some(cell) =
                    reach_of(sim, profiles, u).and_then(|r| reach_cell(sim, r, view.base_center, 6))
                    && distance_sq(cell, u.cell) > 9
                {
                    orders.move_to(state, &[u], cell);
                }
                reserve.insert(u.id);
                continue;
            }
        }
        if let Some((_, mode, id)) = best {
            match mode {
                Rescue::Bay => {
                    orders.enter(state, &[u], id);
                    claimed.insert(id, u.id);
                }
                Rescue::Grinder => orders.recycle(state, u, id),
                Rescue::Mechanic => {
                    let m = view.unit(id).unwrap();
                    if matches!(
                        u.mission,
                        Some(
                            MissionType::Move
                                | MissionType::Attack
                                | MissionType::Enter
                                | MissionType::Harvest
                        )
                    ) {
                        orders.push([crate::sim::command::Command::Stop { entity_id: u.id }]);
                        state.orders.remove(&u.id);
                    }
                    orders.issue_attack(state, &[m], u.id);
                    reserve.insert(id);
                }
            }
        } else {
            // An unsuppressed parasite survives its host. Take it toward
            // enemy ground forces instead of releasing it in our formation.
            if u.passengers != 0 {
                if u.mission != Some(MissionType::Unload) {
                    orders.unload(u.id);
                    state.orders.remove(&u.id);
                }
                reserve.insert(u.id);
                continue;
            }
            if p.speed <= 0 {
                continue;
            }
            let enemy = view
                .contacts()
                .filter(|e| {
                    !e.kind.building()
                        && e.kind != Kind::Air
                        && distance_sq(e.cell, view.base_center)
                            > distance_sq(u.cell, view.base_center)
                })
                .filter(|e| reachable(e.cell, 1))
                .min_by_key(|e| (distance_sq(u.cell, e.cell), e.id));
            if let Some(e) = enemy
                .filter(|e| !valuable && travel(distance_sq(u.cell, e.cell), 1, p.speed) < life)
            {
                orders.move_to(state, &[u], e.cell);
            } else if let Some(id) = finisher(sim, rules, view, reserve, u, p.armor, threshold) {
                if matches!(
                    u.mission,
                    Some(
                        MissionType::Move
                            | MissionType::Harvest
                            | MissionType::Enter
                            | MissionType::Attack
                    )
                ) {
                    orders.push([Command::Stop { entity_id: u.id }]);
                    state.orders.remove(&u.id);
                }
                if sim.entities().attack_target_of(id) != Some(TargetKind::Cell(u.cell.0, u.cell.1))
                {
                    orders.push([Command::ForceAttackCell {
                        attacker_id: id,
                        target_rx: u.cell.0,
                        target_ry: u.cell.1,
                    }]);
                }
                state.orders.insert(
                    id,
                    LastOrder {
                        kind: FINISH,
                        target: u.id,
                        frame: view.frame,
                    },
                );
                firing.insert(id);
                reserve.insert(id);
            } else if let Some(e) = enemy.filter(|_| !valuable) {
                orders.move_to(state, &[u], e.cell);
            } else {
                continue;
            }
        }
        reserve.insert(u.id);
    }
    // A cell order survives the target. Cancel it once the host is gone,
    // cured, moving to safety, or no longer isolated.
    for a in &view.own {
        if !firing.contains(&a.id) && state.orders.get(&a.id).is_some_and(|o| o.kind == FINISH) {
            state.orders.remove(&a.id);
            if !a.docked
                && !a.in_team
                && !reserve.contains(&a.id)
                && matches!(
                    sim.entities().attack_target_of(a.id),
                    Some(TargetKind::Cell(..))
                )
            {
                orders.push([Command::Stop { entity_id: a.id }]);
                reserve.insert(a.id);
            }
        }
    }
    depot
}

// An ordinary kill releases the parasite. A hit above its suppression
// threshold makes it die with the host. Prefer one sufficient shot.
fn finisher(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    reserve: &BTreeSet<u64>,
    u: &Own,
    armor: usize,
    threshold: i32,
) -> Option<u64> {
    view.own
        .iter()
        .filter_map(|a| {
            if a.id == u.id
                || a.docked
                || a.in_team
                || a.deploy_transitioning
                || reserve.contains(&a.id)
                || sim.entities().parasite(a.id).is_infested()
            {
                return None;
            }
            let shot =
                crate::sim::commander_bridge::friendly_shot(sim, rules, a.id, u.cell, armor)?;
            let dist = distance_sq(a.cell, u.cell);
            let d = i64::from(dist) * 256 * 256;
            if shot.sonic
                || shot.raw <= threshold
                || d < i64::from(shot.min_range.max(0)).pow(2)
                || (shot.range >= 0 && d > i64::from(shot.range).pow(2))
            {
                return None;
            }
            let damage = shot.ground_damage(sim, rules, a.id, u.id)?;
            let danger = shot.spread_sq;
            if view
                .own
                .iter()
                .any(|b| b.id != u.id && !b.airborne && distance_sq(b.cell, u.cell) <= danger)
                || view
                    .allies
                    .iter()
                    .any(|b| distance_sq(b.cell, u.cell) <= danger)
            {
                return None;
            }
            Some((
                damage < u.hp,
                shot.spread_sq,
                std::cmp::Reverse(damage),
                dist,
                a.id,
            ))
        })
        .min()
        .map(|x| x.4)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_finisher_needs_a_hit_at_the_live_gattling_stage() {
    use super::super::tests::{engineer_at, huts_view};
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::commander_bridge::fixtures::put_world_xy;

    // The second ground weapon has enough spread to reach an off-centre host.
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=GUNNER\n1=HOST\n\
         [GUNNER]\nStrength=300\nSpeed=6\nTurret=yes\nIsGattling=yes\n\
         TurretCount=1\nWeaponCount=4\nWeaponStages=2\nStage1=100\nStage2=200\n\
         Weapon1=Point\nWeapon2=Point\nWeapon3=Splash\nWeapon4=Splash\n\
         [HOST]\nStrength=100\nSpeed=5\nArmor=none\n\
         [Point]\nDamage=40\nRange=5\nROF=20\nWarhead=Direct\nProjectile=Round\n\
         [Splash]\nDamage=60\nRange=5\nROF=20\nWarhead=Area\nProjectile=Round\n\
         [Round]\nAG=yes\n\
         [Warheads]\n0=Direct\n1=Area\n\
         [Direct]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Area]\nCellSpread=0.5\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 7);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let gun = sim
        .spawn_object("GUNNER", "Russians", 12, 16, 0, &rules)
        .unwrap();
    let host = sim
        .spawn_object("HOST", "Russians", 16, 16, 0, &rules)
        .unwrap();
    let view = huts_view(
        0,
        vec![engineer_at(gun, (12, 16)), engineer_at(host, (16, 16))],
        vec![],
    );
    let pick = |sim: &Simulation, threshold| {
        finisher(
            sim,
            &rules,
            &view,
            &BTreeSet::new(),
            view.unit(host).unwrap(),
            0,
            threshold,
        )
    };
    let place = |sim: &mut Simulation, x| {
        put_world_xy(
            sim.entities_mut_for_test().get_mut(host).unwrap(),
            [16 * 256 + x, 16 * 256 + 128],
        );
    };
    place(&mut sim, 128);
    assert_eq!(pick(&sim, 5), Some(gun));
    place(&mut sim, 64);
    assert_eq!(pick(&sim, 5), None);
    sim.entities_mut_for_test()
        .gattling_mut(gun)
        .unwrap()
        .set_stage(1);
    assert_eq!(pick(&sim, 50), Some(gun));
    assert_eq!(pick(&sim, 60), None);
}
