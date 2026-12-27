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
fn travel(d: i32, range: i32, speed: i32) -> i32 {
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
) {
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
            let e = sim.entities().get(u.id)?;
            if !e.parasite().is_infested() {
                return None;
            }
            let p = profiles.get(u.type_id)?;
            if p.organic || p.naval || p.flies || u.hp >= p.hp || u.hp <= 0 {
                return None;
            }
            Some((bite_budget(sim, rules, u.id, u.hp, p.armor)?, u, p))
        })
        .collect();
    if patients.is_empty() && !state.orders.values().any(|o| o.kind == FINISH) {
        return;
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
                && !entity.parasite().is_infested()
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
            if u.passengers != 0 || u.kind == Kind::Mcv || p.speed <= 0 {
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
            if let Some(e) =
                enemy.filter(|e| travel(distance_sq(u.cell, e.cell), 1, p.speed) < life)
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
            } else if let Some(e) = enemy {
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
                || sim.entities().get(a.id)?.parasite().is_infested()
            {
                return None;
            }
            let shot =
                crate::sim::commander_bridge::friendly_shot(sim, rules, a.id, u.cell, armor)?;
            let dist = distance_sq(a.cell, u.cell);
            let d = i64::from(dist) * 256 * 256;
            if shot.raw <= threshold
                || shot.damage <= 0
                || d < i64::from(shot.min_range.max(0)).pow(2)
                || (shot.range >= 0 && d > i64::from(shot.range).pow(2))
            {
                return None;
            }
            let danger = shot.spread.saturating_pow(2);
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
                shot.damage < u.hp,
                shot.spread,
                std::cmp::Reverse(shot.damage),
                dist,
                a.id,
            ))
        })
        .min()
        .map(|x| x.4)
}
