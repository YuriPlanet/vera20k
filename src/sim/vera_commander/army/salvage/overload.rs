//! Clear overloaded links or a full controller's cheap, stranded
//! captive. Local helpers never have to chase a routine disposal.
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

/// Budget a short trip to the entrance, including diagonal steps.
/// The effective overload table is indexed by the engine's link count,
/// which can include passenger size. Its timer fires on the tick after zero.
#[derive(Clone, Copy)]
struct Overload {
    hp: i32,
    max_hp: i32,
    damage: i32,
    countdown: i32,
    interval: i32,
}

impl Overload {
    fn can_wait(self, from: (u16, u16), plant: (u16, u16), speed: i32) -> bool {
        const MAX_WAIT: i32 = 90;
        let step = vera20k_util::util::fixed_math::ra2_speed_to_leptons_per_frame(speed);
        if step <= 0 || self.hp <= self.max_hp / 2 {
            return false;
        }
        let x = i32::from(from.0.abs_diff(plant.0));
        let y = i32::from(from.1.abs_diff(plant.1));
        // Contact at the near edge is enough. Do not require driving
        // through the building to its centre.
        let distance = (x.max(y) * 256 + x.min(y) * 106 - 256).max(0);
        let frames = (distance + step - 1) / step;
        if frames > MAX_WAIT {
            return false;
        }
        let due = frames.saturating_sub(self.countdown.max(0));
        let hits = if due <= 0 { 0 } else { 1 + (due - 1) / self.interval.max(1) };
        self.hp.saturating_sub(hits.saturating_mul(self.damage)) > self.max_hp / 2
    }
}

#[test]
fn refund_deadline_depends_on_speed_health_and_the_next_damage_tick() {
    let risk = Overload { hp: 400, max_hp: 500, damage: 50, countdown: 20, interval: 61 };
    assert!(risk.can_wait((5, 5), (11, 5), 8));
    assert!(!risk.can_wait((5, 5), (11, 5), 4));
    assert!(!risk.can_wait((5, 5), (15, 5), 8));
    assert!(!Overload { hp: 250, ..risk }.can_wait((5, 5), (6, 5), 8));
    assert!(!Overload { hp: 300, ..risk }.can_wait((5, 5), (8, 5), 8));
    assert!(Overload { hp: 300, countdown: 40, ..risk }.can_wait((5, 5), (8, 5), 8));
    assert!(!Overload { interval: 10, ..risk }.can_wait((5, 5), (11, 5), 8));
}

pub(super) fn resolve(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    links: &BTreeMap<u64, u64>,
    plants: &[(&Own, bool)],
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
    let mut hot = BTreeMap::new();
    let mut full = BTreeSet::new();
    let mut unlimited = BTreeSet::new();
    for controller in links.values().copied().collect::<BTreeSet<_>>() {
        let Some(manager) = sim
            .entities()
            .get(controller)
            .and_then(|e| e.capture_manager())
        else {
            continue;
        };
        if !manager.has_any() {
            continue;
        }
        let count = sim
            .capture_effective_count(controller, rules)
            .unwrap_or_else(|| manager.count());
        if !manager.infinite() {
            if manager.is_full(count) {
                full.insert(controller);
            }
            continue;
        }
        unlimited.insert(controller);
        let table = &rules.mind_control;
        if let Some(row) = table.overload_row(count)
            && let Some(&damage) = table.overload_damage.get(row).filter(|&&d| d > 0)
            && let Some(unit) = view.unit(controller)
        {
            hot.insert(controller, Overload {
                hp: unit.hp,
                max_hp: profiles.get(unit.type_id).map_or(unit.hp, |p| p.hp),
                damage,
                countdown: manager.overload_countdown(),
                interval: table.overload_frames.get(row).copied().unwrap_or(0).saturating_add(1),
            });
        }
    }
    let inexpensive = |u: &Own| {
        let controller = links[&u.id];
        if !full.contains(&controller) || u.airborne || u.passengers > 0
            || u.invulnerable || u.kind.building() { return false; }
        let Some(p) = profiles.get(u.type_id) else { return false };
        let Some(master) = view.unit(controller).and_then(|v| profiles.get(v.type_id)) else {
            return false;
        };
        if super::useful(u.kind, p) || p.cost <= 0 || p.cost.saturating_mul(2) > master.cost
            || sim.entities().get(u.id).is_none_or(|e| sim.entities().parasite(u.id).is_infested()
                || e.capture_manager().is_some_and(|m| m.has_any())) {
            return false;
        }
        // A short, legal refund is worth the trip. A plant across the
        // channel must not keep a slot locked for the rest of the game.
        !plants.iter().any(|&(plant, grinder)| {
            distance_sq(plant.cell, u.cell) <= 12 * 12
                && (if grinder {
                    crate::sim::commander_bridge::accepts_salvage(sim, rules, plant.id, u.id)
                } else { u.category == crate::map::entities::EntityCategory::Infantry })
                && super::super::unit_reaches(sim, profiles, u, plant.cell, 2)
        })
    };
    // A distant refund may take longer than the controller will live.
    // Finish the last few steps at the entrance, but release remote
    // assignments for mutual fire as soon as overload damage starts.
    let refunding = |u: &Own| {
        use crate::sim::{components::NavTargetRef, mission::MissionType};
        let Some(e) = sim.entities().get(u.id) else { return false };
        let mission = sim.entities().mission(u.id).and_then(|m|
            m.queued().known().or_else(|| m.current().known()));
        let going = mission == Some(MissionType::Eaten) || u.mission == Some(MissionType::Eaten);
        plants.iter().any(|&(plant, grinder)| {
            let controller = links[&u.id];
            // Reserve a short trip even on the first decision. Once the
            // overload ends, an old forced shot must not renew itself
            // indefinitely while a legal refund is available.
            let can_recycle = if let Some(risk) = hot.get(&controller) {
                if !profiles.get(u.type_id).is_some_and(|p| risk.can_wait(u.cell, plant.cell, p.speed)) {
                    return false;
                }
                true
            } else {
                unlimited.contains(&controller)
            };
            let accepted = going && e.navigation.nav_com() == Some(NavTargetRef::Object {id:plant.id});
            let approaching = state.orders.get(&u.id).is_some_and(|o|
                o.kind == super::APPROACH_GRINDER && o.target == plant.id
                    && view.frame.saturating_sub(o.frame) < 150);
            (can_recycle || accepted || approaching)
                && (if grinder {
                    crate::sim::commander_bridge::accepts_salvage(sim, rules, plant.id, u.id)
                } else { u.category == crate::map::entities::EntityCategory::Infantry })
                && (sim.zone_grid().is_none()
                    || super::super::unit_reaches(sim, profiles, u, plant.cell, 2))
        })
    };
    let expendable: BTreeSet<_> = links.keys().filter_map(|&id| view.unit(id))
        .filter(|u| inexpensive(u)).map(|u| u.id).collect();
    let captives: Vec<_> = links
        .keys()
        .filter_map(|&id| view.unit(id))
        .filter(|u| {
            !refunding(u) && orders.jobs.owner(u.id).is_none()
                && (!u.docked || (expendable.contains(&u.id)
                    && sim.entities().get(u.id).is_some_and(|e| {
                        e.seldom.tether.partner().is_none() && e.seldom.radio_contacts.slot(0)
                            .and_then(|id| view.unit(id)).is_some_and(|b| distance_sq(u.cell, b.cell) > 12 * 12)
                    })))
                && !u.deploy_transitioning
                && !crate::sim::commander_bridge::in_team(sim, u.id)
        })
        .collect();
    let targets: Vec<_> = captives
        .iter()
        .copied()
        .filter(|u| {
            let controller = links[&u.id];
            hot.contains_key(&controller) || expendable.contains(&u.id)
                || (unlimited.contains(&controller) && state
                    .orders
                    .get(&u.id)
                    .is_some_and(|o| o.kind == INFIGHT && o.target == controller))
        })
        .collect();
    let mut committed = BTreeMap::<u64, i32>::new();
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
        for actor in captives.iter().copied().chain(
            view.own.iter().filter(|u| !links.contains_key(&u.id))
        ) {
            let captive = links.contains_key(&actor.id);
            if sim.entities().parasite(actor.id).is_infested()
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
                .filter_map(|b| {
                    let local = expendable.contains(&b.id);
                    if local && (actor.id == links[&b.id] || sim.entities()
                        .attack_target_of(actor.id).and_then(|t| t.object_id()).is_some()) {
                        return None;
                    }
                    let shot = viable_shot(sim, rules, profiles, actor, b, captive && !local)?;
                    if local && (shot.1 <= 0 || occupied.contains(&b.cell)
                        || shot.0 > 0 && occupied.iter().any(|&cell| distance_sq(cell, b.cell) <= shot.0)
                        || committed.get(&b.id).copied().unwrap_or(0) >= b.hp) {
                        return None;
                    }
                    Some((b, shot))
                })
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
                .min_by_key(|(b, _)| (expendable.contains(&b.id), distance_sq(actor.cell, b.cell), b.id))
            else {
                continue;
            };
            let damage = committed.entry(target.id).or_default();
            *damage = damage.saturating_add(amount);
            if sim.entities().attack_target_of(actor.id)
                != Some(TargetKind::Cell(target.cell.0, target.cell.1))
                || actor.mission == Some(crate::sim::mission::MissionType::Eaten)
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
    // A target that cannot fire back must not keep driving away
    // from the ground shot. Leave it on its trip if nobody can fire.
    for &target in &targets {
        if committed.contains_key(&target.id) && !firing.contains(&target.id)
            && hot.contains_key(&links[&target.id])
            && target.mission == Some(crate::sim::mission::MissionType::Eaten)
            && !target.docked && !target.invulnerable
        {
            orders.push([Command::Stop { entity_id: target.id }]);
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
