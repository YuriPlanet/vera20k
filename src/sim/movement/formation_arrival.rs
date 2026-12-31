//! A vehicle can give way while its group is parking. Retain the assigned
//! cell for a bounded time. A new order cancels it, and every correction
//! still uses a normal move through the pathfinder.

use super::{
    EntityStore, GameEntity, InternedId, LocomotorKind, MissionId, MissionType, NavTargetRef,
    OccupancyGrid, PathBatch, PathGrid, RuleSet, TeamRoster,
};
use crate::sim::movement::locomotor::MovementLayer;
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

    pub(super) fn goal(&self) -> Point {
        self.goal
    }

    /// The same slot for an order taken up again after a pause.
    pub(super) fn resumed(self, now: u32) -> Self {
        Self {
            issued: now,
            ..self
        }
    }

    pub(super) fn extend_for_pacing(&mut self, now: u32) {
        if now.wrapping_sub(self.issued) <= self.lifetime {
            self.lifetime = self.lifetime.saturating_add(1);
        }
    }

    fn eligible(&self, entities: &EntityStore, actor: &GameEntity, now: u32) -> bool {
        let in_tube = entities.active_tube(actor.stable_id()).is_some();
        let Some((_, core, mission)) = entities.get_with_core_and_mission(actor.stable_id()) else {
            return false;
        };
        now.wrapping_sub(self.issued) <= self.lifetime
            && self.attempts < MAX_ATTEMPTS
            && self.owner == actor.owner()
            && core.status().is_live_on_map(core.is_alive())
            && !core.status().is_dying()
            && actor.unit_follower().is_none()
            && !in_tube
            && actor
                .locomotor
                .as_ref()
                .is_some_and(|l| l.active_kind() == LocomotorKind::Drive)
            && mission.suspended() == MissionId::NONE
            && actor.navigation.nav_queue().is_empty()
            && actor.navigation.suspended_nav_com().is_none()
            && core.attack_target().target().is_none()
            && actor.seldom.tether.partner().is_none()
            && matches!(
                mission.effective().known(),
                Some(MissionType::Move | MissionType::Guard)
            )
            && matches!(
                mission.queued().known(),
                None | Some(MissionType::Guard | MissionType::Move)
            )
    }
}

impl PathBatch {
    /// A retry among moving vehicles can find every neighbour occupied.
    /// Keep a live formation order until its ordinary retry timer runs.
    pub(crate) fn pending_slot(
        &self,
        entities: &EntityStore,
        actor: &GameEntity,
        now: u32,
    ) -> bool {
        let Some(NavTargetRef::Cell { rx, ry }) = actor.navigation.nav_com() else {
            return false;
        };
        self.arrivals.get(&actor.stable_id()).is_some_and(|slot| {
            (rx, ry) == slot.goal
                && rx
                    .abs_diff(actor.position.rx())
                    .max(ry.abs_diff(actor.position.ry()))
                    > RADIUS
                && slot.eligible(entities, actor, now)
        })
    }

    /// Forget the vehicle's order. The answer is the move it was on, for an
    /// order that continues it ([`Self::prepare_move`]).
    pub(crate) fn cancel_arrival(&mut self, actor: u64) -> Option<super::back_out::Trip> {
        self.arrivals.remove(&actor);
        self.files.remove(&actor);
        self.trips.remove(&actor)
    }
}

/// Keep short adjustments near the goal available. Farther away, check
/// a reversing approach from the goal outwards. Only parked
/// friendly vehicles can close this region. Treat every other cell as
/// open, and keep the path if a single queue's worth of cells is not
/// enough to establish that the driver is outside the ring.
pub(in crate::sim::movement) fn parking_detour(
    grid: &crate::sim::pathfinding::PathGrid,
    start: (u16, u16),
    goal: (u16, u16),
    path: &[i32],
    parked: impl Fn((u16, u16)) -> bool,
) -> bool {
    use crate::sim::components::FIND_PATH_WINDOW_WORDS as WINDOW;
    use crate::util::direction::DIRECTION_DELTAS;
    let distance = |(x, y): (u16, u16)| x.abs_diff(goal.0).max(y.abs_diff(goal.1));
    let range = usize::from(distance(start));
    if range <= usize::from(RADIUS)
        || range > WINDOW / 2
        || path.len() <= range
        || path.iter().any(|d| !(0..8).contains(d))
    {
        return false;
    }
    let step = |(x, y): (u16, u16), &(dx, dy): &(i32, i32)| {
        (
            x.wrapping_add_signed(dx as i16),
            y.wrapping_add_signed(dy as i16),
        )
    };
    let next = step(start, &DIRECTION_DELTAS[path[0] as usize]);
    if distance(next) <= distance(start) || !DIRECTION_DELTAS.iter().any(|d| parked(step(start, d)))
    {
        return false;
    }
    if grid
        .cell(goal.0, goal.1)
        .is_none_or(|c| c.has_structural_bridge() || c.tube_index.is_some())
    {
        return false;
    }
    let mut cells = [goal; WINDOW];
    let mut count = 1;
    let mut head = 0;
    while head < count {
        let p = cells[head];
        head += 1;
        for dir in &DIRECTION_DELTAS {
            let q = step(p, dir);
            if q == start
                || grid
                    .cell(q.0, q.1)
                    .is_none_or(|c| c.has_structural_bridge() || c.tube_index.is_some())
            {
                return false;
            }
            if cells[..count].contains(&q) || parked(q) {
                continue;
            }
            if count == WINDOW {
                return false;
            }
            cells[count] = q;
            count += 1;
        }
    }
    true
}

impl PathBatch {
    /// Select corrections from one occupancy snapshot. The object pass
    /// applies them through the ordinary destination setter in this order.
    pub(crate) fn formation_moves(
        &mut self,
        entities: &EntityStore,
        occupancy: &OccupancyGrid,
        grid: Option<&PathGrid>,
        teams: &dyn TeamRoster,
        now: u32,
        rules: &RuleSet,
    ) -> Vec<(u64, NavTargetRef)> {
        if self.arrivals.is_empty() {
            return Vec::new();
        }
        if !rules.general.astar_corridor {
            self.arrivals.clear();
            return Vec::new();
        }
        let interval =
            (rules.general.blockage_path_delay_ticks.max(2) as u32).saturating_mul(3) / 4;
        if !now.is_multiple_of(interval) {
            return Vec::new();
        }
        // All observations precede all writes. Stable id breaks a tie
        // between two formation orders which happen to share a slot.
        let mut claimed = BTreeSet::new();
        let mut moves = Vec::new();
        self.arrivals.retain(|&id, slot| {
            let Some(actor) = entities.get(id) else {
                return false;
            };
            if !slot.eligible(entities, actor, now) || teams.team_of(id).is_some() {
                return false;
            }
            let (x, y) = slot.goal;
            let near = |a: u16, b: u16| x.abs_diff(a).max(y.abs_diff(b));
            if let Some(target) = actor.navigation.nav_com() {
                return matches!(target, NavTargetRef::Cell { rx, ry } if near(rx, ry) <= RADIUS);
            }
            let distance = near(actor.position.rx(), actor.position.ry());
            // Keep the assignment during a crossing. Only a stopped
            // driver back on the ground may request a correction.
            if entities.on_bridge(id) {
                return false;
            }
            let taken = |x, y| {
                occupancy.get(x, y).is_some_and(|c| {
                    c.iter_layer(MovementLayer::Ground)
                        .any(|p| p.entity_id != id)
                })
            };
            // A short return along a single line can push a neighbour
            // onto the very slot being reclaimed. Wait for the line to
            // clear instead of asking those drivers to swap repeatedly.
            let blocked = || {
                let (a, b) = (actor.position.rx(), actor.position.ry());
                let (dx, dy) = (i32::from(x) - i32::from(a), i32::from(y) - i32::from(b));
                if dx != 0 && dy != 0 && dx.abs() != dy.abs() {
                    return false;
                }
                (1..i32::from(distance)).any(|step| {
                    let u = (i32::from(a) + step * dx.signum()) as u16;
                    let v = (i32::from(b) + step * dy.signum()) as u16;
                    taken(u, v)
                })
            };
            if distance == 0
                || entities
                    .mission(id)
                    .is_none_or(|m| m.queued() != MissionId::NONE)
            {
                return true;
            }
            let Some(grid) = grid else {
                return true;
            };
            let (a, b) = (actor.position.rx(), actor.position.ry());
            let touching = || {
                crate::util::direction::DIRECTION_DELTAS
                    .iter()
                    .any(|&(dx, dy)| {
                        let u = a.wrapping_add_signed(dx as i16);
                        let v = b.wrapping_add_signed(dy as i16);
                        taken(u, v)
                    })
            };
            let occupied = distance <= 2 * RADIUS && taken(x, y);
            let destination = if distance <= RADIUS && (occupied || blocked()) {
                // Keep one free cell in front while waiting behind a
                // parked row. If the slot itself is free but a diagonal
                // is blocked, either component step can open a way around.
                if distance <= 2 || (occupied && touching()) {
                    return true;
                }
                let step = |from: u16, to: u16| {
                    from.wrapping_add_signed((i32::from(to) - i32::from(from)).signum() as i16)
                };
                let (u, v) = (step(a, x), step(b, y));
                let candidates = [(u, v), (u, b), (a, v)];
                let count = if !occupied && u != a && v != b { 3 } else { 1 };
                let Some(&next) = candidates[..count].iter().find(|&&(i, j)| {
                    !claimed.contains(&(i, j))
                        && !taken(i, j)
                        && grid
                            .cell(i, j)
                            .zip(grid.cell(a, b))
                            .is_some_and(|(to, from)| {
                                to.ground_walkable
                                    && !to.has_structural_bridge()
                                    && from.ground_level == to.ground_level
                            })
                }) else {
                    return true;
                };
                next
            } else {
                // A distant order survives temporary congestion. Already
                // in the group, let the vehicle in our slot move first.
                if (occupied && touching()) || !grid.is_walkable(x, y) {
                    return true;
                }
                slot.goal
            };
            if !claimed.insert(destination) {
                return true;
            }
            slot.attempts += 1;
            moves.push((id, NavTargetRef::cell(destination.0, destination.1)));
            true
        });
        moves
    }
}
