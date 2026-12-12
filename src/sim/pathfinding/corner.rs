//! Keep the lateral order of a column through an ordinary bend. A lane is
//! a soft preference on the existing frontier. A* still checks each cell.

use super::{LandType, MovementLayer, PathGrid, ResolvedTerrainGrid, SearchFootEntry, corridor};

type Cell = (u16, u16);
const LOOK: i32 = 48;
const WIDTH: i32 = 12;

/// Local coordinates increase along the incoming and outgoing straights.
#[derive(Clone, Copy)]
struct Axes {
    start: Cell,
    sign: (i32, i32),
    swap: bool,
}

impl Axes {
    fn project(self, (x, y): Cell) -> (i32, i32) {
        let u = (i32::from(x) - i32::from(self.start.0)) * self.sign.0;
        let v = (i32::from(y) - i32::from(self.start.1)) * self.sign.1;
        if self.swap { (v, u) } else { (u, v) }
    }

    fn cell(self, u: i32, v: i32) -> Option<Cell> {
        let (x, y) = if self.swap { (v, u) } else { (u, v) };
        Some((
            (i32::from(self.start.0) + x * self.sign.0)
                .try_into()
                .ok()?,
            (i32::from(self.start.1) + y * self.sign.1)
                .try_into()
                .ok()?,
        ))
    }
}

#[derive(Clone, Copy)]
pub(super) enum Bend {
    Turn(Turn),
    Bypass(Bypass),
}

#[derive(Clone, Copy)]
pub(super) struct Turn {
    axes: Axes,
    lead: i32,
    leave: i32,
    span: i32,
    tail: i32,
    offset: i32,
    open: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Bypass {
    axes: Axes,
    lead: i32,
    end: i32,
    lane: i32,
}

/// Only commit to a corner when the estimate beyond it is realistic.
/// A second obstacle or a change of layer belongs to the zone route.
fn clear_leg(from: (i32, i32), to: (i32, i32), blocked: impl Fn(i32, i32) -> Option<bool>) -> bool {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let steps = dx.abs().max(dy.abs());
    (1..=steps.min(LOOK)).all(|i| {
        let along = |d: i32| d.signum() * ((d.abs() * i + steps / 2) / steps);
        blocked(from.0 + along(dx), from.1 + along(dy)) == Some(false)
    })
}

impl Bend {
    pub(super) fn open_turn(self) -> bool {
        matches!(self, Self::Turn(turn) if turn.open)
    }

    pub(super) fn find<E: SearchFootEntry + ?Sized>(
        grid: &PathGrid,
        terrain: Option<&ResolvedTerrainGrid>,
        entry: &E,
        start: Cell,
        goal: Cell,
    ) -> Option<Self> {
        let dx = i32::from(goal.0) - i32::from(start.0);
        let dy = i32::from(goal.1) - i32::from(start.1);
        let trip = dx.abs().max(dy.abs());
        if trip <= i32::from(corridor::POSITIONING_RADIUS) {
            return None;
        }
        let axes = Axes {
            start,
            sign: (if dx < 0 { -1 } else { 1 }, if dy < 0 { -1 } else { 1 }),
            swap: false,
        };
        let level = grid.cell(start.0, start.1)?.ground_level;
        let wall = |(x, y): Cell| {
            let c = grid.cell(x, y)?;
            if c.has_structural_bridge()
                || c.bridge_walkable
                || c.transition
                || c.tube_index.is_some()
                || c.slope_type != 0
            {
                return None;
            }
            if !c.ground_walkable || c.ground_level != level {
                return Some(true);
            }
            // The common path grid includes water for amphibious movers.
            if let Some(t) = terrain
                && let Some(cell) = t.cell(x, y)
                && cell.land_type == LandType::Water.as_index()
            {
                let costs = t.land_speed_costs(i32::from(cell.land_type));
                return Some(
                    costs.track.is_some_and(|c| c.is_zero())
                        && costs.wheel.is_some_and(|c| c.is_zero()),
                );
            }
            Some(false)
        };
        // Most requests have a clear approach. No formation scan on them.
        let mut hit = None;
        for i in 1..trip.min(LOOK + 1) {
            let p = axes.cell(
                (dx.abs() * i + trip / 2) / trip,
                (dy.abs() * i + trip / 2) / trip,
            )?;
            if wall(p)? {
                hit = Some(p);
                break;
            }
        }
        let hit = hit?;
        if super::passage::Passage::bridge_ahead(grid, start, goal, LOOK) {
            return None;
        }
        // A queue can stretch when rows leave a bend at different speeds.
        if !(1..=3).any(|r| {
            (0..8).any(|i| {
                let (x, y) = crate::util::direction::DIRECTION_DELTAS[i];
                axes.cell(x * r, y * r)
                    .and_then(|p| {
                        entry
                            .corridor_peer(p, MovementLayer::Ground)
                            .map(|dest| (p, dest))
                    })
                    .is_some_and(|(p, dest)| {
                        p != dest && corridor::distance(dest, goal) <= WIDTH as u16
                    })
            })
        }) {
            return None;
        }
        for swap in [false, true] {
            let axes = Axes { swap, ..axes };
            let (gx, gy) = axes.project(goal);
            if gx < 1 || gy < 5 {
                continue;
            }
            let block = |a, b| axes.cell(a, b).and_then(wall);
            let (mut u, mut v) = axes.project(hit);
            // Follow the two faces to their outside corner, bounded by the
            // order itself. A one-cell barrier belongs to the gap planner.
            while v > 0 && block(u, v - 1) == Some(true) {
                v -= 1;
            }
            while u < gx.min(LOOK) && block(u + 1, v) == Some(true) {
                u += 1;
            }
            if v <= 0
                || v > WIDTH + 4
                || u >= gx
                || gx - u > WIDTH + 3
                || gy - v < 2
                || block(u - 1, v) != Some(true)
                || block(u, v + 1) != Some(true)
                || block(u - 2, v) != Some(true)
                || block(u, v + 2) != Some(true)
                || block(u, v - 1) != Some(false)
                || block(u + 1, v) != Some(false)
            {
                continue;
            }
            let mut radius = 0;
            for r in 1..=v.min(WIDTH) {
                if block(u + r, v) != Some(false)
                    || block(u + r, v + 1) != Some(false)
                    || block(u, v - r) != Some(false)
                    || block(u - 1, v - r) != Some(false)
                {
                    break;
                }
                radius = r;
            }
            if radius == 0 {
                continue;
            }
            // Parallel straights with a diagonal tangent in between. The
            // outer tracks start turning later and take a longer diagonal.
            let span = (radius * 3 + 2) / 5;
            let lead = u + radius - span;
            let leave = v - radius + span;
            if lead < 1 || (0..=span).any(|i| block(lead + i, leave - span + i) != Some(false)) {
                continue;
            }
            let tail = (gy - v - 1).clamp(0, 6);
            // The order ray can miss a bridge which the turn itself
            // would cross. Respect the deck planner on either leg. A
            // second wall across the exit also invalidates this lane.
            let offset = v - radius;
            let turn = axes.cell(lead, offset)?;
            let exit = axes.cell(u + radius, v + tail)?;
            if super::passage::Passage::bridge_ahead(grid, start, turn, LOOK)
                || super::passage::Passage::bridge_ahead(grid, turn, exit, LOOK)
                || (leave..=v + tail).any(|y| block(u + radius, y) != Some(false))
                || !clear_leg((u + radius, v + tail), (gx, gy), block)
            {
                continue;
            }
            return Some(Self::Turn(Turn {
                axes,
                lead,
                leave,
                span,
                offset,
                open: offset == 0 && (1..=lead).all(|x| block(x, 0) == Some(false)),
                tail: v + tail,
            }));
        }
        let axis = Axes {
            swap: dy.abs() > dx.abs(),
            ..axes
        };
        Bypass::find(axis, goal, hit, wall).map(Self::Bypass)
    }

    #[inline]
    pub(super) fn cost(&self, cell: Cell, goal: Cell) -> (i32, Option<u32>) {
        match self {
            Self::Turn(turn) => turn.cost(cell, goal),
            Self::Bypass(side) => side.cost(cell, goal),
        }
    }
}

impl Turn {
    #[inline]
    fn cost(&self, cell: Cell, goal: Cell) -> (i32, Option<u32>) {
        let (x, y) = self.axes.project(cell);
        let (gx, gy) = self.axes.project(goal);
        if y > self.tail {
            return (0, None);
        }
        let lane = self.lead + self.span;
        let end = (gx - lane).abs().max(gy - self.tail);
        let (error, via) = if x <= self.lead && y <= self.offset {
            let lateral = self.offset - y;
            (
                lateral.min(x.max(0)),
                (self.lead - x).max(lateral) + self.span + self.tail - self.leave,
            )
        } else if x >= lane || y >= self.leave {
            ((x - lane).abs(), (x - lane).abs().max(self.tail - y))
        } else {
            (
                (x - self.lead - y + self.offset).abs(),
                (lane - x).max(self.leave - y) + self.tail - self.leave,
            )
        };
        (3 * error.min(4), Some((via + end) as u32))
    }
}

impl Bypass {
    /// An isolated obstacle directly in the group's way. Preserve lateral
    /// order around each flank. Ignore walls with unknown or distant ends.
    fn find(
        axes: Axes,
        goal: Cell,
        hit: Cell,
        wall: impl Fn(Cell) -> Option<bool>,
    ) -> Option<Self> {
        let (gx, gy) = axes.project(goal);
        if gy * 3 > gx {
            return None;
        }
        let (x, y) = axes.project(hit);
        let blocked = |u, v| wall(axes.cell(u, v)?);
        let edge = |side| {
            (1..=WIDTH)
                .map(|d| y + side * d)
                .find(|&v| blocked(x, v) != Some(true))
        };
        let left = edge(-1)?;
        let right = edge(1)?;
        if right - left < 3 || right - left > WIDTH + 3 || left > 0 || right < 0 {
            return None;
        }
        let side = if gy < left + right { -1 } else { 1 };
        let clear = if side < 0 { left } else { right };
        let mut a = x;
        let mut b = x;
        while a > 0 && blocked(a - 1, clear - side) == Some(true) {
            a -= 1;
        }
        while b < gx && b - x <= WIDTH && blocked(b + 1, clear - side) == Some(true) {
            b += 1;
        }
        if a < 3
            || b + 2 >= gx
            || b - a < 1
            || b - a > WIDTH
            || blocked(a, clear - 2 * side) != Some(true)
        {
            return None;
        }
        let width = (1 + (gy - left - right).abs() / 2).min(5);
        let mut lane = None;
        for offset in 0..width {
            let v = clear + side * offset;
            if v.abs() >= a || (a - 1..=b + 1).any(|u| blocked(u, v) != Some(false)) {
                break;
            }
            lane = Some(v);
        }
        let lane = lane?;
        if !clear_leg((0, 0), (a - 1, lane), blocked)
            || !clear_leg((b + 1, lane), (gx, gy), blocked)
        {
            return None;
        }
        Some(Self {
            axes,
            lead: a - 1,
            end: b + 1,
            lane,
        })
    }

    fn cost(self, cell: Cell, goal: Cell) -> (i32, Option<u32>) {
        let (x, y) = self.axes.project(cell);
        if x > self.end {
            return (0, None);
        }
        let (gx, gy) = self.axes.project(goal);
        let ahead = (self.lead - x).max(0);
        let turn = self.lane.abs().saturating_sub(ahead).max(0) * self.lane.signum();
        let delta = (turn - y).abs();
        let via = ahead.max((self.lane - y).abs())
            + (self.end - x.max(self.lead))
            + (gx - self.end).max((gy - self.lane).abs());
        (delta.min(4) * 2, Some(via as u32))
    }
}

/// Line up a small shared sideways translation on the approach.
#[derive(Clone, Copy)]
pub(super) struct Shift {
    axes: Axes,
    lead: i32,
    lateral: i32,
}
impl Shift {
    pub(super) fn find<E: SearchFootEntry + ?Sized>(
        entry: &E,
        grid: &PathGrid,
        terrain: Option<&ResolvedTerrainGrid>,
        start: Cell,
        goal: Cell,
    ) -> Option<Self> {
        if !entry.corridor_driver() {
            return None;
        }
        let dx = i32::from(goal.0) - i32::from(start.0);
        let dy = i32::from(goal.1) - i32::from(start.1);
        let trip = dx.abs().max(dy.abs());
        let lateral = dx.abs().min(dy.abs());
        // Leave the parking area before aligning. A longer diagonal
        // needs its own route and room to pass.
        if trip < 2 * i32::from(corridor::POSITIONING_RADIUS) || !(1..=2).contains(&lateral) {
            return None;
        }
        let axes = Axes {
            start,
            sign: (dx.signum(), dy.signum()),
            swap: dy.abs() > dx.abs(),
        };
        if super::passage::Passage::bridge_ahead(grid, start, goal, 24) {
            return None;
        }
        let mut aligned = 0;
        for (u, v) in crate::util::direction::DIRECTION_DELTAS.iter().copied() {
            let Some(dest) = axes
                .cell(u, v)
                .and_then(|p| entry.corridor_peer(p, MovementLayer::Ground))
            else {
                continue;
            };
            let (a, b) = axes.project(dest);
            let (u, v) = if axes.swap { (v, u) } else { (u, v) };
            if (a - u, b - v) == (trip, lateral) {
                aligned += 1;
            }
        }
        if aligned < 3 {
            return None;
        }
        let lead = trip / 4;
        let level = grid.cell(start.0, start.1)?.ground_level;
        for i in 1..=trip.min(LOOK) {
            let j = (i - lead).clamp(0, lateral);
            let (x, y) = axes.cell(i, j)?;
            let c = grid.cell(x, y)?;
            if !c.ground_walkable
                || c.transition
                || c.has_structural_bridge()
                || c.slope_type != 0
                || c.ground_level != level
                || terrain
                    .and_then(|t| t.cell(x, y))
                    .is_some_and(|c| c.land_type == LandType::Water.as_index())
            {
                return None;
            }
        }
        Some(Self {
            axes,
            lead,
            lateral,
        })
    }
    pub(super) fn cost(&self, cell: Cell) -> f32 {
        let (x, y) = self.axes.project(cell);
        (y - (x - self.lead).clamp(0, self.lateral)).abs().min(2) as f32 * 2.0
    }
}
