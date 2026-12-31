//! Voluntary pacing for one player-issued ground move. Every driver still
//! pays for its own step, turns, gradients, braking and collision checks.
//! Read the group once before either movement pass can advance a member.

use super::{
    EntityStore, GameEntity, InternedId, LocomotorKind, NavTargetRef, PathBatch, RuleSet,
    StringInterner,
};
use crate::sim::command::MoveTogetherRecord;
use crate::sim::houses::Houses;
use crate::sim::movement::{foot_speed, ground_pose};
use crate::util::native_x87::NativeF64Bits;
use std::collections::BTreeMap;

const CELL: i32 = 256;
const FREE_FINISH: i32 = 3 * CELL;
const STALLED: u32 = 45;

#[derive(Clone, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub(super) struct PaceMember {
    owner: InternedId,
    source: i8,
    click: u32,
    issued: u32,
    goal: (u16, u16),
    initial: i32,
    last: [i32; 2],
    moved: u32,
    cruise: i32,
    limit: i32,
}

// An order tag is local to the issuing house and tick. No leader is
// special, so removing one vehicle cannot dissolve or redirect the group.
type Group = (InternedId, i8, u32, u32);

#[derive(Default)]
struct Stream {
    speed: i32,
    samples: u32,
    progress: i64,
}

impl Stream {
    fn include(&mut self, speed: i32, progress: i32) {
        if self.speed == 0 || speed < self.speed {
            self.speed = speed;
            self.samples = 0;
            self.progress = 0;
        }
        if speed == self.speed {
            self.progress += i64::from(progress);
            self.samples += 1;
        }
    }

    fn allowance(&self, progress: i32) -> i32 {
        // Preserve the lead of the front row. Correct only differences
        // larger than the normal start delay between vehicles in a file.
        let reference = (self.progress / i64::from(self.samples)) as i32;
        let delta = reference - progress;
        const SLACK: i32 = CELL;
        if delta > SLACK {
            self.speed.saturating_add((delta - SLACK) / 32)
        } else if delta < -SLACK {
            (self.speed - (-SLACK - delta) / 64).max(self.speed - self.speed / 4)
        } else {
            self.speed
        }
    }
}

/// Octile distance in leptons, with a diagonal worth about sqrt(2).
fn distance([x, y]: [i32; 2], goal: (u16, u16)) -> i32 {
    let a = x.abs_diff(i32::from(goal.0) * CELL + CELL / 2);
    let b = y.abs_diff(i32::from(goal.1) * CELL + CELL / 2);
    let d = u64::from(a.max(b)) + (u64::from(a.min(b)) * 106 >> 8);
    d.min(i32::MAX as u64) as i32
}

impl PaceMember {
    fn group(&self) -> Group {
        (self.owner, self.source, self.click, self.issued)
    }
}

impl PathBatch {
    pub(crate) fn cancel_pace(&mut self, id: u64) {
        if !self.paced.is_empty() {
            self.paced.remove(&id);
        }
    }

    pub(crate) fn join_move(
        &mut self,
        actor: &GameEntity,
        order: MoveTogetherRecord,
        frame: u32,
        interner: &StringInterner,
        rules: &RuleSet,
    ) {
        let goal = order.destination;
        if actor.unit_follower().is_some()
            || actor.navigation.nav_com() != Some(NavTargetRef::cell(goal.0, goal.1))
            || !actor.locomotor.as_ref().is_some_and(|l| {
                matches!(l.active_kind(), LocomotorKind::Drive | LocomotorKind::Walk)
            })
            || interner
                .object_type(actor.type_ref(), rules)
                .is_none_or(|ty| ty.is_train || ty.speed <= 0)
        {
            return;
        }
        let last = ground_pose::position_world_xy(&actor.position);
        self.paced.insert(
            actor.stable_id(),
            PaceMember {
                owner: actor.owner(),
                source: order.house_id,
                click: order.group,
                issued: frame,
                goal,
                initial: distance(last, goal),
                last,
                moved: frame,
                cruise: 0,
                limit: i32::MAX,
            },
        );
    }

    pub(super) fn pace_orders(
        &mut self,
        entities: &EntityStore,
        interner: &StringInterner,
        houses: &Houses,
        grid: Option<&super::PathGrid>,
        frame: u32,
        rules: &RuleSet,
    ) {
        if self.paced.is_empty() {
            return;
        }
        // New orders take effect immediately. In between, the speed ceiling
        // changes over a whole cell of travel and can be sampled less often.
        if !frame.is_multiple_of(4) && !self.paced.values().any(|m| m.cruise == 0) {
            return;
        }
        let mut streams = BTreeMap::<Group, Stream>::new();
        self.paced.retain(|&id, member| {
            let in_tube = entities.active_tube(id).is_some();
            let Some((actor, core)) = entities.get_with_core(id) else {
                return false;
            };
            let goal = member.goal;
            if !core.status().is_live_on_map(core.is_alive())
                || actor.owner() != member.owner
                || actor.navigation.nav_com() != Some(NavTargetRef::cell(goal.0, goal.1))
                || actor.unit_follower().is_some()
                || core.attack_target().target().is_some()
                || !actor.locomotor.as_ref().is_some_and(|l| {
                    matches!(l.active_kind(), LocomotorKind::Drive | LocomotorKind::Walk)
                })
            {
                return false;
            }
            let xy = ground_pose::position_world_xy(&actor.position);
            let remaining = distance(xy, goal);
            if remaining <= FREE_FINISH {
                return false;
            }
            if xy[0]
                .abs_diff(member.last[0])
                .max(xy[1].abs_diff(member.last[1]))
                >= 32
            {
                member.last = xy;
                member.moved = frame;
            }
            if member.cruise == 0 || frame.is_multiple_of(16) {
                if grid.is_some_and(|grid| {
                    crate::sim::pathfinding::Passage::bridge_ahead(
                        grid,
                        (actor.position.rx(), actor.position.ry()),
                        goal,
                        16,
                    )
                }) {
                    member.limit = i32::MAX;
                    member.cruise = -1;
                    return true;
                }
                let Some(ty) = interner.object_type(actor.type_ref(), rules) else {
                    return false;
                };
                if ty.is_train {
                    return false;
                }
                let speed = foot_speed::adjusted_speed(
                    actor,
                    Some(ty),
                    rules.general.veteran_speed,
                    houses,
                );
                let budget = foot_speed::owner_current_speed_from_native_fraction(
                    speed,
                    NativeF64Bits::ONE,
                    actor.effect_speed_multiplier(),
                );
                // Straight drive tracks advance about eleven leptons for
                // seven points of budget. Walk pays for each lepton.
                member.cruise = if actor
                    .locomotor
                    .as_ref()
                    .is_some_and(|l| l.active_kind() == LocomotorKind::Walk)
                {
                    (budget.saturating_mul(7).saturating_add(5) / 11).max(i32::from(budget > 0))
                } else {
                    budget
                };
            }
            // The drivers already have a service order in a bottleneck.
            // Let them clear it, then reform on the other side.
            member.limit = i32::MAX;
            if member.cruise > 0
                && frame.wrapping_sub(member.moved) < STALLED
                && !in_tube
                && !core.status().on_bridge()
                && !self.files.contains_key(&id)
            {
                let progress = member.initial - remaining;
                streams
                    .entry(member.group())
                    .or_default()
                    .include(member.cruise, progress);
                // Store this sample only until the reference for the
                // entire group is known in the second pass below.
                member.limit = progress;
            }
            true
        });
        for (&id, member) in &mut self.paced {
            if member.limit == i32::MAX {
                continue;
            }
            let stream = &streams[&member.group()];
            // Never throttle the slowest units. In equal-speed files this
            // also avoids brake waves travelling from the rear to the front.
            member.limit = if member.cruise > stream.speed {
                let limit = stream.allowance(member.limit);
                if limit < member.cruise
                    && let Some(slot) = self.arrivals.get_mut(&id)
                {
                    slot.extend_for_pacing(frame);
                }
                limit
            } else {
                i32::MAX
            };
        }
    }
}

/// Only the initial shared move may set up a lateral translation. A
/// driver that encounters a new obstacle later handles its own detour.
pub(in crate::sim::movement) fn departing(batch: Option<&PathBatch>, id: u64) -> bool {
    batch
        .and_then(|b| b.paced.get(&id))
        .is_some_and(|m| m.cruise > 0 && m.initial.abs_diff(distance(m.last, m.goal)) < CELL as u32)
}

/// Pacing can only reduce the paid movement. Both the parallel plan and
/// the serial fallback see the same immutable limit for this frame.
#[inline]
pub(crate) fn limit(batch: Option<&PathBatch>, id: u64, budget: i32) -> i32 {
    let Some(batch) = batch else {
        return budget;
    };
    if batch.paced.is_empty() {
        return budget;
    }
    batch
        .paced
        .get(&id)
        .map_or(budget, |member| budget.min(member.limit))
}

/// Convert back from track budget before paying a Walk step.
pub(crate) fn walk_limit(batch: Option<&PathBatch>, id: u64) -> i32 {
    let n = limit(batch, id, i32::MAX);
    if n == i32::MAX {
        n
    } else {
        n.saturating_mul(11).saturating_add(3) / 7
    }
}
