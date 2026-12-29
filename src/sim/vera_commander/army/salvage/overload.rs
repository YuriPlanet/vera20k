//! Nearby friendly weapons and all captives can help. Only captives linked to an overloaded controller
//! become targets, and they remain targets while that link lasts and a
//! viable attack exists.
use super::super::LastOrder;
use super::{ArmyState, Orders, Own, Profiles, RuleSet, Simulation, View, distance_sq};
use crate::sim::{combat::TargetKind, command::Command};
use std::collections::{BTreeMap, BTreeSet};

const INFIGHT: u8 = 22;
const ASSIST: u8 = 23;

fn viable_shot(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    a: &Own,
    b: &Own,
    pursue: bool,
) -> Option<(i32, i32)> {
    if a.id == b.id || b.airborne {
        return None;
    }
    let (Some(p), Some(t)) = (
        super::super::fighting_profile(profiles, a),
        profiles.get(b.type_id),
    ) else {
        return None;
    };
    if p.rate_vs(t) <= 0 {
        return None;
    }
    // A captive on another island may still shoot across the channel.
    let range = p.ground_range;
    if distance_sq(a.cell, b.cell) > range.saturating_mul(range)
        && (!pursue || p.speed <= 0 || !super::super::unit_reaches(sim, profiles, a, b.cell, range))
    {
        return None;
    }
    let shot = crate::sim::commander_bridge::friendly_shot(sim, rules, a.id, b.cell, t.armor)?;
    // Keep a shielded pair available, but never credit damage until
    // the shot can land. A pursuing helper may still be out of range.
    let damage = if b.invulnerable { 0 } else {
        shot.ground_damage(sim, rules, a.id, b.id)?
    };
    let d = i64::from(distance_sq(a.cell, b.cell)) * 256 * 256;
    let in_range = shot.range < 0 || d <= i64::from(shot.range).pow(2);
    (d >= i64::from(shot.min_range.max(0)).pow(2) && (pursue || in_range))
        .then_some((shot.spread_sq, if in_range { damage } else { 0 }))
}

pub(super) fn resolve(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    links: &BTreeMap<u64, u64>,
) -> BTreeSet<u64> {
    let mut active = BTreeSet::new();
    let mut firing = BTreeSet::new();
    if links.is_empty()
        && !state
            .orders
            .values()
            .any(|o| matches!(o.kind, INFIGHT | ASSIST))
    {
        return active;
    }
    let mut hot = BTreeSet::new();
    for controller in links.values().copied().collect::<BTreeSet<_>>() {
        let Some(manager) = sim
            .entities()
            .get(controller)
            .and_then(|e| e.capture_manager())
        else {
            continue;
        };
        if !manager.infinite() || !manager.has_any() {
            continue;
        }
        let count = sim
            .capture_effective_count(controller, rules)
            .unwrap_or_else(|| manager.count());
        let table = &rules.mind_control;
        let overloaded = table
            .overload_row(count)
            .and_then(|i| table.overload_damage.get(i))
            .is_some_and(|&damage| damage > 0);
        if overloaded {
            hot.insert(controller);
        }
    }
    let captives: Vec<_> = links
        .keys()
        .filter_map(|&id| view.unit(id))
        .filter(|u| {
            orders.jobs.owner(u.id).is_none() && !u.docked
                && !u.deploy_transitioning
                && !crate::sim::commander_bridge::in_team(sim, u.id)
        })
        .collect();
    let targets: Vec<_> = captives
        .iter()
        .copied()
        .filter(|u| {
            let controller = links[&u.id];
            hot.contains(&controller)
                || state
                    .orders
                    .get(&u.id)
                    .is_some_and(|o| o.kind == INFIGHT && o.target == controller)
        })
        .collect();
    if !targets.is_empty() {
        let target_ids: BTreeSet<_> = targets.iter().map(|u| u.id).collect();
        // An object attack on a friendly is dropped. Use the player's
        // forced ground attack, following the captive each think. Do not
        // aim at a cell shared with troops outside this group.
        let occupied: BTreeSet<_> = view
            .own
            .iter()
            .filter(|u| !u.airborne && !target_ids.contains(&u.id))
            .map(|u| u.cell)
            .chain(view.allies.iter().map(|u| u.cell))
            .collect();
        // Local fire support must not pull the army across the map.
        // Let captives try first. Do not enlist the rest of the base once
        // the helpers already committed enough damage for a lethal volley.
        let mut committed = BTreeMap::<u64, i32>::new();
        for actor in captives.iter().copied().chain(
            view.own.iter().filter(|u| !links.contains_key(&u.id))
        ) {
            let captive = links.contains_key(&actor.id);
            if sim
                .entities()
                .get(actor.id)
                .is_some_and(|e| e.parasite().is_infested())
                || actor.docked
                || actor.deploy_transitioning
                || orders.jobs.owner(actor.id).is_some()
                || orders.held(actor.id)
                || (!captive && actor.in_team)
            {
                continue;
            }
            let Some((target, (_, amount))) = targets
                .iter()
                .copied()
                .filter_map(|b| Some((b, viable_shot(sim, rules, profiles, actor, b, captive)?)))
                // Remember viable pairs through temporary shields or a
                // friendly crossing the target cell, even if fire pauses.
                .inspect(|(b, _)| {
                    if captive {
                        active.insert(actor.id);
                    }
                    active.insert(b.id);
                })
                .filter(|(b, shot)| {
                    let spread = shot.0;
                    !occupied.contains(&b.cell)
                        && !b.invulnerable
                        && (spread == 0
                            || !occupied
                                .iter()
                                .any(|&cell| distance_sq(cell, b.cell) <= spread))
                })
                .filter(|(b, _)| captive || committed.get(&b.id).copied().unwrap_or(0) < b.hp)
                .min_by_key(|(b, _)| (distance_sq(actor.cell, b.cell), b.id))
            else {
                continue;
            };
            let damage = committed.entry(target.id).or_default();
            *damage = damage.saturating_add(amount);
            if sim.entities().attack_target_of(actor.id)
                != Some(TargetKind::Cell(target.cell.0, target.cell.1))
            {
                orders.push([Command::ForceAttackCell {
                    attacker_id: actor.id,
                    target_rx: target.cell.0,
                    target_ry: target.cell.1,
                }]);
            }
            active.insert(actor.id);
            firing.insert(actor.id);
        }
        for u in &view.own {
            if active.contains(&u.id) {
                state.orders.insert(
                    u.id,
                    LastOrder {
                        kind: if target_ids.contains(&u.id) {
                            INFIGHT
                        } else {
                            ASSIST
                        },
                        target: links.get(&u.id).copied().unwrap_or(u.id),
                        frame: view.frame,
                    },
                );
            }
        }
    }
    // A damaged captive may scatter between cells. Keep the link for a
    // brief retry without firing or renewing its last viable shot. A unit
    // that remains outside the blast then returns to normal disposal.
    for target in targets {
        if state.orders.get(&target.id).is_some_and(|o| {
            o.kind == INFIGHT && o.target == links[&target.id]
                && view.frame.saturating_sub(o.frame) < 90
        }) {
            active.insert(target.id);
        }
    }
    // A kill or a broken control link can leave a forced attack firing
    // indefinitely at an empty cell. Stop it before normal orders resume.
    for u in &view.own {
        if !state
            .orders
            .get(&u.id)
            .is_some_and(|o| matches!(o.kind, INFIGHT | ASSIST))
        {
            continue;
        }
        if !active.contains(&u.id) {
            state.orders.remove(&u.id);
        }
        if orders.jobs.owner(u.id).is_none() && !firing.contains(&u.id)
            && !u.docked
            && !u.in_team
            && matches!(
                sim.entities().attack_target_of(u.id),
                Some(TargetKind::Cell(..))
            )
        {
            orders.push([Command::Stop { entity_id: u.id }]);
            active.insert(u.id);
        }
    }
    active
}
