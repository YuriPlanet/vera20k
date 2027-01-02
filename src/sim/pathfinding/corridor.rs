//! Partial refinement of the zone route. A long trip needs only the next
//! queue of directions. Keep untried edges at the corridor boundary on
//! the A* heap so a local obstacle can open the search without a restart.

use super::{
    AStarNode, HierarchyGate, LayeredPathStep, MovementLayer, PathGrid, SearchFootEntry,
    chop_sum_f32,
};

type Point = (u16, u16);

#[inline]
fn delta(from: Point, goal: Point) -> (i32, i32) {
    (
        i32::from(goal.0) - i32::from(from.0),
        i32::from(goal.1) - i32::from(from.1),
    )
}

#[inline]
fn heading(from: Point, goal: Point) -> (i32, i32) {
    let (dx, dy) = delta(from, goal);
    let sx = if dx.abs() >= dy.abs() { dx.signum() } else { 0 };
    let sy = if dy.abs() >= dx.abs() { dy.signum() } else { 0 };
    (sx, sy)
}

/// Favor a straight approach through a queue. On a short positioning
/// request the unit may need to turn immediately to take its assigned slot.
pub(super) const POSITIONING_RADIUS: u16 = 8;
pub(super) const TURN_COST: f32 = 1.0 / 16.0;

#[inline]
pub(super) fn distance(a: (u16, u16), b: (u16, u16)) -> u16 {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))
}

/// A retry at a busy opening should distinguish a moving column from a
/// single obstruction. Require a leader advancing toward a different slot
/// near ours and a second vehicle with a nearby destination. The live
/// occupancy check still decides when the next step can start.
pub(super) fn moving_column<E: SearchFootEntry + ?Sized>(
    entry: &E,
    start: Point,
    goal: Point,
    at: Point,
) -> bool {
    if !entry.corridor_driver() {
        return false;
    }
    let peer = |cell| {
        entry
            .corridor_peer(cell, MovementLayer::Ground)
            .filter(|&dest| {
                dest != cell && dest != goal && distance(dest, goal) <= POSITIONING_RADIUS
            })
    };
    let Some(target) = peer(at) else {
        return false;
    };
    let (dx, dy) = delta(start, goal);
    let (u, v) = delta(at, target);
    if i64::from(dx) * i64::from(u) + i64::from(dy) * i64::from(v) <= 0 {
        return false;
    }
    crate::util::direction::DIRECTION_DELTAS
        .iter()
        .any(|&(a, b)| {
            let (Some(x), Some(y)) = (
                at.0.checked_add_signed(a as i16),
                at.1.checked_add_signed(b as i16),
            ) else {
                return false;
            };
            (x, y) != start && peer((x, y)).is_some()
        })
}

/// How far ahead to look for friendly vehicles coming the other way: a
/// lane as long as the positioning radius and the approach beyond it.
pub(super) const OPPOSING_RADIUS: u16 = 2 * POSITIONING_RADIUS;

/// Whether `way` points against `trip`.
fn against(trip: (i32, i32), way: (i32, i32)) -> bool {
    i64::from(trip.0) * i64::from(way.0) + i64::from(trip.1) * i64::from(way.1) < 0
}

/// A friendly vehicle within `radius` cells of the driver that is
/// travelling against its trip. Allied players' vehicles count too.
fn opposing_within<E: SearchFootEntry + ?Sized>(
    entry: &E,
    start: Point,
    goal: Point,
    radius: u16,
    ahead_only: bool,
) -> bool {
    let trip = delta(start, goal);
    let span = |at: u16| at.saturating_sub(radius)..=at.saturating_add(radius);
    span(start.0).any(|x| {
        span(start.1).any(|y| {
            let cell = (x, y);
            cell != start
                && !(ahead_only && against(trip, delta(start, cell)))
                && entry
                    .corridor_traffic(cell, MovementLayer::Ground)
                    .is_some_and(|dest| against(trip, delta(cell, dest)))
        })
    })
}

/// A friendly vehicle ahead that is travelling against this trip can
/// meet the column in the same opening. The column is then no promise
/// of a way through.
pub(super) fn opposing_ahead<E: SearchFootEntry + ?Sized>(
    entry: &E,
    start: Point,
    goal: Point,
) -> bool {
    opposing_within(entry, start, goal, OPPOSING_RADIUS, true)
}

/// A friendly vehicle next to the driver is travelling against its
/// trip, so the row ahead may have to wait for that vehicle's column.
pub(super) fn oncoming_beside<E: SearchFootEntry + ?Sized>(
    entry: &E,
    start: Point,
    goal: Point,
) -> bool {
    opposing_within(entry, start, goal, 1, false)
}

/// Keep the straight portion of a shortest eight-way route available
/// until the remaining horizontal and vertical distances are equal.
/// A zone boundary by itself need not make a driver turn early.
#[inline]
pub(super) fn direct_step(from: Point, next: Point, goal: Point) -> bool {
    delta(from, next) == heading(from, goal)
}

/// Two shortest steps can make the same progress but put a unit on very
/// different sides of a long order. Keep going in runs, turning between
/// straight and diagonal when continuing would drift over 1.5 cells away.
/// The cross product measures that offset in units of the longer axis.
#[inline]
pub(super) fn line_step(
    start: Point,
    from: Point,
    goal: Point,
    incoming: Option<(i32, i32)>,
) -> Point {
    let (dx, dy) = delta(from, goal);
    let straight = heading(from, goal);
    let diagonal = (dx.signum(), dy.signum());
    let step = |(x, y): (i32, i32)| {
        (
            (i32::from(from.0) + x) as u16,
            (i32::from(from.1) + y) as u16,
        )
    };
    if straight == diagonal {
        return step(straight);
    }
    let (u, v) = delta(start, goal);
    let offset = |next| {
        let (x, y) = delta(start, next);
        (i64::from(u) * i64::from(y) - i64::from(v) * i64::from(x)).abs()
    };
    let (keep, turn) = if incoming == Some(diagonal) {
        (step(diagonal), step(straight))
    } else {
        (step(straight), step(diagonal))
    };
    let drift = offset(keep);
    if 2 * drift > 3 * i64::from(distance(start, goal)) && offset(turn) < drift {
        turn
    } else {
        keep
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Traffic {
    Formation,
    Independent,
    Other,
}

/// A 2 by 2 block has three neighbours per driver. Look for that
/// much agreement on the remaining displacement, even at the edge
/// of a larger group. Opposing traffic always cancels the preference.
pub(super) fn traffic<E: SearchFootEntry + ?Sized>(
    entry: &E,
    grid: &PathGrid,
    start: Point,
    goal: Point,
) -> Traffic {
    if !entry.corridor_driver() {
        return Traffic::Independent;
    }
    let (x, y) = start;
    let (dx, dy) = delta(start, goal);
    let mut alone = true;
    let mut aligned = 0;
    for i in x.saturating_sub(1)..=x.saturating_add(1) {
        for j in y.saturating_sub(1)..=y.saturating_add(1) {
            if (i, j) == start {
                continue;
            }
            let Some(dest) = entry.corridor_peer((i, j), MovementLayer::Ground) else {
                continue;
            };
            alone = false;
            let (u, v) = delta((i, j), dest);
            if i64::from(dx) * i64::from(u) + i64::from(dy) * i64::from(v) < 0 {
                return Traffic::Other;
            }
            if (dx, dy) == (u, v) {
                aligned += 1;
            }
        }
    }
    if alone {
        Traffic::Independent
    } else if entry
        .corridor_window()
        .is_some_and(|window| clear_run(grid, start, goal, window))
    {
        // Loose groups can try the direct step too, but only a formation
        // can count on a vehicle ahead vacating its cell.
        if aligned >= 3 {
            Traffic::Formation
        } else {
            Traffic::Independent
        }
    } else {
        Traffic::Other
    }
}

impl PathGrid {
    /// Allow a brief wait for a driver in the same moving formation.
    /// The two positions can update one cell apart. Give both drivers
    /// room to find their own slots once the positioning areas overlap.
    pub fn can_follow_on_ground(
        &self,
        (start, goal): (Point, Point),
        (ahead, target): (Point, Point),
        window: u16,
    ) -> bool {
        let (dx, dy) = delta(start, goal);
        let (u, v) = delta(ahead, target);
        distance(start, goal) > 2 * POSITIONING_RADIUS
            && (dx - u).abs().max((dy - v).abs()) <= 1
            && clear_run(self, start, goal, window)
    }
}

/// Check the next queue of steps with a cell to either side. A ramp
/// or a narrowing road requires a fresh lane choice. This only tests
/// the room to manoeuvre. A* still checks each candidate normally.
fn clear_run(grid: &PathGrid, mut here: Point, goal: Point, window: u16) -> bool {
    let Some(origin) = grid.cell(here.0, here.1) else {
        return false;
    };
    if window == 0 || origin.has_structural_bridge() || origin.slope_type != 0 {
        return false;
    }
    let start = here;
    let mut incoming = None;
    for _ in 0..distance(here, goal).min(window) {
        let next = line_step(start, here, goal, incoming);
        let (sx, sy) = delta(here, next);
        let (x, y) = (i32::from(next.0), i32::from(next.1));
        for side in -1..=1 {
            let (Ok(i), Ok(j)) = (u16::try_from(x - side * sy), u16::try_from(y + side * sx))
            else {
                return false;
            };
            let Some(cell) = grid.cell(i, j) else {
                return false;
            };
            if !cell.ground_walkable
                || cell.has_structural_bridge()
                || cell.ground_level != origin.ground_level
                || cell.slope_type != 0
            {
                return false;
            }
        }
        here = next;
        incoming = Some((sx, sy));
    }
    true
}

pub(super) struct Refinement<'a> {
    gate: HierarchyGate<'a>,
    goal: (u16, u16),
    window: u16,
    threshold: u16,
}

impl<'a> Refinement<'a> {
    pub(super) fn new(
        gate: HierarchyGate<'a>,
        start: (u16, u16),
        goal: (u16, u16),
        window: u16,
    ) -> Option<Self> {
        let trip = distance(start, goal);
        (window > 0 && trip > window.saturating_mul(2)).then(|| Self {
            gate,
            goal,
            window,
            threshold: trip - window,
        })
    }

    /// Stop only once the route has made a window of progress and is back
    /// on the coarse route. A blocker exemption or a deck cell alone cannot
    /// certify the next stretch.
    #[inline]
    pub(super) fn reached_at(
        &self,
        node: &AStarNode,
        cell_idx: usize,
        flat_zones: Option<&[super::ZoneId]>,
    ) -> bool {
        if node.on_bridge()
            || node.deferred != 0
            || distance((node.x, node.y), self.goal) > self.threshold
        {
            return false;
        }
        let zone = match flat_zones {
            Some(zones) => zones[cell_idx],
            None => self.gate.route_zones.zone_at(node.x, node.y),
        };
        self.gate.marked_zones.contains(&zone)
    }

    /// A detour may run backwards for a whole queue before turning
    /// towards the goal. In that case plan the complete trip, so a partial
    /// result cannot keep sending the unit back into the same dead end.
    pub(super) fn advances(&self, path: &[LayeredPathStep]) -> bool {
        advances(path, self.goal, self.window, self.threshold + self.window)
    }
}

/// Whether a stretch ends its first queue of `window` directions nearer the
/// goal than `trip`, the start's distance from it. A shorter stretch does.
fn advances(path: &[LayeredPathStep], goal: Point, window: u16, trip: u16) -> bool {
    path.get(usize::from(window))
        .is_none_or(|step| distance((step.rx, step.ry), goal) < trip)
}

/// The fewest cells nearer the goal a stretch must end for a search
/// stopped at its limit to answer with it.
pub(super) const PARTIAL_PROGRESS: u16 = 4;

/// Where a corridor search that is stopped at its expansion limit can end
/// its answer. Of the cells the search has expanded, it keeps the one
/// nearest the goal that a refined window could also end on: on the
/// ground, not a boundary entry, and on the coarse route. The unit drives
/// that stretch and plans again as it runs out, as after a refined window.
pub(super) struct Partial<'a> {
    gate: HierarchyGate<'a>,
    start: Point,
    goal: Point,
    window: u16,
    /// The best node so far, with its distance from the goal.
    best: Option<(u16, AStarNode)>,
}

impl<'a> Partial<'a> {
    pub(super) fn new(gate: HierarchyGate<'a>, start: Point, goal: Point, window: u16) -> Self {
        Self {
            gate,
            start,
            goal,
            window,
            best: None,
        }
    }

    /// Consider a node as the search expands it. The nearer one wins, then
    /// the one reached at a lower cost; between equal nodes the first stays.
    #[inline]
    pub(super) fn settle_at(
        &mut self,
        node: &AStarNode,
        cell_idx: usize,
        flat_zones: Option<&[super::ZoneId]>,
    ) {
        if node.on_bridge() || node.deferred != 0 {
            return;
        }
        let near = distance((node.x, node.y), self.goal);
        if self
            .best
            .is_some_and(|(best, kept)| near > best || (near == best && node.g_cost >= kept.g_cost))
        {
            return;
        }
        let zone = match flat_zones {
            Some(zones) => zones[cell_idx],
            None => self.gate.route_zones.zone_at(node.x, node.y),
        };
        if self.gate.marked_zones.contains(&zone) {
            self.best = Some((near, *node));
        }
    }

    /// The node the answer ends at: the best one, when it lies at least
    /// [`PARTIAL_PROGRESS`] cells nearer the goal than the start.
    pub(super) fn end(&self) -> Option<AStarNode> {
        let (near, node) = self.best?;
        (distance(self.start, self.goal).saturating_sub(near) >= PARTIAL_PROGRESS).then_some(node)
    }

    /// Whether the stretch to [`Self::end`] keeps heading for the goal, as
    /// a refined window must.
    pub(super) fn advances(&self, path: &[LayeredPathStep]) -> bool {
        advances(
            path,
            self.goal,
            self.window,
            distance(self.start, self.goal),
        )
    }
}

/// All eight ordinary steps have the same base cost. Weight Chebyshev
/// distance by 7/4 to favor progress on long stretches of equal-cost
/// choices. Only the heap priority changes, never the paid cost.
#[inline]
pub(super) fn priority(g: f32, cell: (u16, u16), goal: (u16, u16), via: Option<u32>) -> f32 {
    let direct = distance(cell, goal);
    const WEIGHT: f32 = 1.75;
    let priority = chop_sum_f32(g, f32::from(direct) * WEIGHT);
    // Keep the normal tiebreaks and add the extra distance of the lane
    // approach only to the heap priority.
    match via {
        Some(estimate) => priority + estimate.saturating_sub(u32::from(direct)) as f32 * WEIGHT,
        None => priority,
    }
}

/// Give the corridor two ordinary steps of leeway before looking outside
/// it. A costly blocker can thus release a detour even if the corridor
/// still has a route. Reusing the parent preserves its layer and height.
#[inline]
pub(super) fn boundary(parent: AStarNode, directions: u8) -> AStarNode {
    AStarNode {
        f_cost: chop_sum_f32(parent.f_cost, 2.0),
        deferred: directions,
        ..parent
    }
}
