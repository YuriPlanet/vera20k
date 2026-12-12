//! A vehicle can give way while its group is parking. Retain the assigned
//! cell for a bounded time. A new order cancels it, and every correction
//! still uses a normal move through the pathfinder.

use super::{
    GameEntity, InternedId, LocomotorKind, MissionId, MissionType, NavTargetRef, PathBatch,
    RuleSet, Simulation,
};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::FrameEffects;
use std::collections::BTreeSet;

type Point = (u16, u16);
const RADIUS: u16 = 4;
const MAX_ATTEMPTS: u8 = 6;

#[derive(Clone, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct Arrival {
    owner: InternedId,
    goal: Point,
    issued: u32,
    lifetime: u32,
    attempts: u8,
}

impl Arrival {
    pub(super) fn new(owner: InternedId, goal: Point, issued: u32, lifetime: u32) -> Self {
        Self {
            owner,
            goal,
            issued,
            lifetime,
            attempts: 0,
        }
    }

    fn eligible(&self, actor: &GameEntity, now: u32) -> bool {
        now.wrapping_sub(self.issued) <= self.lifetime
            && self.attempts < MAX_ATTEMPTS
            && self.owner == actor.owner()
            && actor.is_live_on_map()
            && !actor.death.is_dying()
            && !actor.on_bridge()
            && actor.unit_follower().is_none()
            && actor.active_tube().is_none()
            && actor
                .locomotor
                .as_ref()
                .is_some_and(|l| l.active_kind() == LocomotorKind::Drive)
            && actor.mission.suspended() == MissionId::NONE
            && actor.navigation.nav_queue().is_empty()
            && actor.navigation.suspended_nav_com().is_none()
            && actor.attack_target.target().is_none()
            && actor.seldom.tether.partner().is_none()
            && matches!(
                actor.mission.effective().known(),
                Some(MissionType::Move | MissionType::Guard)
            )
            && matches!(
                actor.mission.queued().known(),
                None | Some(MissionType::Guard | MissionType::Move)
            )
    }
}

impl PathBatch {
    pub(crate) fn cancel_arrival(&mut self, actor: u64) {
        self.arrivals.remove(&actor);
        self.files.remove(&actor);
    }
}

impl Simulation {
    pub(crate) fn settle_formations(&mut self, rules: &RuleSet, effects: &mut FrameEffects<'_>) {
        let Some(batch) = self.path_batch.as_mut() else {
            return;
        };
        if batch.arrivals.is_empty() {
            return;
        }
        if !rules.general.astar_corridor {
            batch.arrivals.clear();
            return;
        }
        let now = self.session.binary_frame();
        let interval =
            (rules.general.blockage_path_delay_ticks.max(2) as u32).saturating_mul(3) / 4;
        if !now.is_multiple_of(interval) {
            return;
        }
        // All observations precede all writes. Stable id breaks a tie
        // between two formation orders which happen to share a slot.
        let mut claimed = BTreeSet::new();
        let mut moves = Vec::new();
        batch.arrivals.retain(|&id, slot| {
            let Some(actor) = self.substrate.entities.get(id) else {
                return false;
            };
            if !slot.eligible(actor, now) || self.team_script_vm.team_of(id).is_some() {
                return false;
            }
            let (x, y) = slot.goal;
            let near = |a: u16, b: u16| x.abs_diff(a).max(y.abs_diff(b));
            if let Some(target) = actor.navigation.nav_com() {
                return matches!(target, NavTargetRef::Cell { rx, ry } if near(rx, ry) <= RADIUS);
            }
            let distance = near(actor.position.rx(), actor.position.ry());
            if distance > RADIUS {
                return false;
            }
            if distance == 0
                || actor.mission.queued() != MissionId::NONE
                || self.substrate.occupancy.get(x, y).is_some_and(|c| {
                    c.iter_layer(MovementLayer::Ground)
                        .any(|p| p.entity_id != id)
                })
                || !self
                    .map
                    .path_grid
                    .as_deref()
                    .is_some_and(|g| g.is_walkable(x, y))
                || !claimed.insert((x, y))
            {
                return true;
            }
            slot.attempts += 1;
            moves.push((id, slot.goal));
            true
        });
        for (id, (x, y)) in moves {
            if self.set_unit_destination(id, NavTargetRef::cell(x, y), rules, false, effects)
                && let Some(actor) = self.substrate.entities.get_mut(id)
                && actor.mission.effective().known() == Some(MissionType::Guard)
            {
                actor
                    .mission
                    .assign_transition(MissionId::from_known(MissionType::Move), now);
            }
        }
    }
}
