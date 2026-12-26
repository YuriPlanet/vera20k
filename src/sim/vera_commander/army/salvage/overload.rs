//! An overloaded controller turns its own captives on each other. Remember
//! the participants by controller, not by target, so a kill does not end
//! the fight or draw in fresh captures below the overload threshold.
use super::super::LastOrder;
use super::{ArmyState, Orders, Own, Profiles, RuleSet, Simulation, View, distance_sq};
use crate::sim::{combat::TargetKind, command::Command};
use std::collections::BTreeSet;

const INFIGHT: u8 = 22;

fn can_hit(sim: &Simulation, rules: &RuleSet, profiles: &Profiles, a: &Own, b: &Own) -> bool {
    if a.id == b.id || b.invulnerable || b.airborne {
        return false;
    }
    let (Some(p), Some(t)) = (profiles.get(a.type_id), profiles.get(b.type_id)) else {
        return false;
    };
    if p.rate_vs(t) <= 0 {
        return false;
    }
    let Some(ty) = sim.interner().object_type(a.type_id, rules) else {
        return false;
    };
    (0..2).any(|slot| {
        let Some(w) = ty.weapon_at(slot).and_then(|name| rules.weapon(name)) else {
            return false;
        };
        let Some(wh) = rules.weapon_warhead(w) else {
            return false;
        };
        let ground = w
            .projectile
            .as_deref()
            .and_then(|id| rules.projectile(id))
            .is_none_or(|shot| shot.ag);
        w.damage > 0
            && !wh.mind_control
            && ground
            && wh.affects_owner.unwrap_or(wh.affects_allies)
            && wh.verses_f64.get(t.armor).is_some_and(|&v| v > 0.0)
    })
}

pub(super) fn resolve(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    controllers: BTreeSet<u64>,
) -> BTreeSet<u64> {
    let mut active = BTreeSet::new();
    let mut firing = BTreeSet::new();
    if controllers.is_empty() && !state.orders.values().any(|o| o.kind == INFIGHT) {
        return active;
    }
    for controller in controllers {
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
        let group: Vec<_> = manager
            .victims()
            .filter_map(|id| view.unit(id))
            .filter(|u| {
                !u.docked
                    && !u.deploy_transitioning
                    && !crate::sim::commander_bridge::in_team(sim, u.id)
            })
            .filter(|u| {
                overloaded
                    || state
                        .orders
                        .get(&u.id)
                        .is_some_and(|o| o.kind == INFIGHT && o.target == controller)
            })
            .collect();
        if group.len() < 2 {
            continue;
        }
        // An object attack on a friendly is dropped. Use the player's
        // forced ground attack, following the captive each think. Do not
        // aim at a cell shared with troops outside this group.
        let occupied: BTreeSet<_> = view
            .own
            .iter()
            .filter(|u| !u.airborne && !group.iter().any(|v| v.id == u.id))
            .map(|u| u.cell)
            .chain(view.allies.iter().map(|u| u.cell))
            .collect();
        for &actor in &group {
            let Some(target) = group
                .iter()
                .copied()
                .filter(|b| !occupied.contains(&b.cell) && can_hit(sim, rules, profiles, actor, b))
                .min_by_key(|b| (distance_sq(actor.cell, b.cell), b.id))
            else {
                continue;
            };
            if sim.entities().attack_target_of(actor.id)
                != Some(TargetKind::Cell(target.cell.0, target.cell.1))
            {
                orders.push([Command::ForceAttackCell {
                    attacker_id: actor.id,
                    target_rx: target.cell.0,
                    target_ry: target.cell.1,
                }]);
            }
            firing.insert(actor.id);
            active.insert(actor.id);
            active.insert(target.id);
        }
        for u in group {
            if active.contains(&u.id) {
                state.orders.insert(
                    u.id,
                    LastOrder {
                        kind: INFIGHT,
                        target: controller,
                        frame: view.frame,
                    },
                );
            }
        }
    }
    // A kill or a broken control link can leave a forced attack firing
    // indefinitely at an empty cell. Stop it before normal orders resume.
    for u in &view.own {
        if !state.orders.get(&u.id).is_some_and(|o| o.kind == INFIGHT) {
            continue;
        }
        if !active.contains(&u.id) {
            state.orders.remove(&u.id);
        }
        if !firing.contains(&u.id)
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
