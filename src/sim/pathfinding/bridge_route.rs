//! Keep a driving line across a high bridge. Build the span from the live
//! deck anchors, including when a driver asks again partway across. No
//! reservation survives a search or a change to the bridge.
use super::{MovementLayer, PathGrid, ResolvedTerrainGrid, SearchFootEntry};

type Point = (u16, u16);

// Costs in ordinary axial steps. Merging at a ramp is cheaper than cutting
// across a stream on the deck. A blocked lane can still be left.
const RAMP_TURN: f32 = 2.0;
const CHANGE_LANE: f32 = 16.0;
const AGAINST_FLOW: f32 = 8.0;
// Leaving the lane and coming back costs less than waiting for a parked
// friend, which may refuse to make room for a driver it faces.
const PARKED_AHEAD: f32 = 2.0 * CHANGE_LANE;
const LOOK_PAST_RAMP: u16 = 8;

#[derive(Clone, Copy)]
pub(super) struct Span {
    vertical: bool,
    center: u16,
    low: u16,
    high: u16,
    // Direction of travel along the long axis. Zero means the destination
    // is alongside this span, so there is no preferred direction.
    advance: i32,
    opposing: bool,
}

impl Span {
    // The bridge stamp runs across the deck. Its anchor is the middle
    // driving lane. Exchanging the axes converts either way.
    fn project(&self, (x, y): Point) -> (u16, u16) {
        if self.vertical { (y, x) } else { (x, y) }
    }

    fn contains(&self, pos: Point) -> bool {
        let (along, side) = self.project(pos);
        (self.low..=self.high).contains(&along) && self.center.abs_diff(side) <= 2
    }

    pub(super) fn inspect<E: SearchFootEntry + ?Sized>(
        grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        pos: Point,
        goal: Point,
        entry: &E,
    ) -> Option<Self> {
        let piece = terrain.cell(pos.0, pos.1)?.bridge_facts.anchor?;
        let vertical = match piece.direction {
            0 => false,
            6 => true,
            _ => return None,
        };
        let (at, center) = if vertical {
            (piece.anchor.1, piece.anchor.0)
        } else {
            piece.anchor
        };
        let mut span = Self {
            vertical,
            center,
            low: at,
            high: at,
            advance: 0,
            opposing: false,
        };
        let deck = grid.cell(pos.0, pos.1)?.bridge_deck_level;
        let intact = |a| {
            let (x, y) = span.project((a, center));
            grid.cell(x, y).is_some_and(|c| {
                c.bridge_marker_0x80
                    && c.has_structural_bridge()
                    && c.bridge_walkable
                    && c.bridge_deck_level == deck
            }) && terrain
                .cell(x, y)
                .and_then(|c| c.bridge_facts.anchor)
                .is_some_and(|anchor| anchor.direction == piece.direction)
        };
        if !intact(at) {
            return None;
        }
        // Two aligned spans can share a short, level landing. Look through
        // it for oncoming traffic, without treating it as bridge terrain.
        // A missing section lower than the deck always breaks the scan.
        let landing = |a| {
            (-1..=1).all(|offset| {
                let Some(side) = center.checked_add_signed(offset) else {
                    return false;
                };
                let (x, y) = span.project((a, side));
                grid.cell(x, y).is_some_and(|c| {
                    !c.has_structural_bridge()
                        && c.ground_walkable
                        && c.ground_level == deck
                        && c.slope_type == 0
                })
            })
        };
        let end = |step: i16| {
            let mut last = at;
            let mut next = at;
            while let Some(a) = next.checked_add_signed(step) {
                if intact(a) {
                    last = a;
                } else if a.abs_diff(last) > 3 || !landing(a) {
                    break;
                }
                next = a;
            }
            last
        };
        let (low, high) = (end(-1), end(1));
        span.low = low;
        span.high = high;
        let dest = span.project(goal).0;
        span.advance = if dest > high {
            1
        } else if dest < low {
            -1
        } else {
            0
        };
        span.opposing = span.advance != 0 && span.oncoming(grid, entry);
        Some(span)
    }

    fn oncoming<E: SearchFootEntry + ?Sized>(&self, grid: &PathGrid, entry: &E) -> bool {
        let ramp = if self.advance > 0 {
            self.high
        } else {
            self.low
        };
        let far = ramp.saturating_add_signed(self.advance as i16 * LOOK_PAST_RAMP as i16);
        let mut waiting = 0;
        for a in self.low.min(far)..=self.high.max(far) {
            let (x, y) = self.project((a, self.center));
            let deck = (self.low..=self.high).contains(&a)
                && grid.cell(x, y).is_some_and(|c| c.has_structural_bridge());
            let (layer, radius) = if deck {
                (MovementLayer::Bridge, 1)
            } else {
                (MovementLayer::Ground, 3)
            };
            for side in self.center.saturating_sub(radius)..=self.center.saturating_add(radius) {
                let p = self.project((a, side));
                if !deck
                    && grid
                        .cell(p.0, p.1)
                        .is_some_and(|c| c.has_structural_bridge())
                {
                    continue;
                }
                let Some(going) = entry.corridor_peer(p, layer) else {
                    continue;
                };
                let target = self.project(going).0;
                if (self.advance > 0 && target < self.low)
                    || (self.advance < 0 && target > self.high)
                {
                    return true;
                }
                // A column at the opposite ramp can receive its order
                // after this approach has already started.
                if !deck
                    && going == p
                    && a.abs_diff(ramp) <= LOOK_PAST_RAMP
                    && side.abs_diff(self.center) <= 1
                {
                    waiting += 1;
                    if waiting >= 2 {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub(super) fn entrance(&self, direction: (i32, i32)) -> Option<(Point, i32, usize)> {
        let (dx, dy) = direction;
        if self.advance == 0 || self.vertical != (dx == 0) || dx + dy != self.advance {
            return None;
        }
        let first = if self.advance > 0 {
            self.low
        } else {
            self.high
        };
        Some((
            self.project((first, self.center)),
            i32::from(self.high - self.low),
            if self.opposing { self.width() } else { 3 },
        ))
    }

    // Both groups keep left. Break the tie for the middle lane in map
    // coordinates so independent searches always agree on its direction.
    fn width(&self) -> usize {
        if self.advance > 0 { 1 } else { 2 }
    }

    fn penalty(&self, from: Point, to: Point, on: bool, next: bool) -> f32 {
        let (_, a) = self.project(from);
        let (_, b) = self.project(to);
        let mut extra = if a == b {
            0.0
        } else if on && next {
            CHANGE_LANE
        } else {
            RAMP_TURN
        };
        if self.opposing && next {
            let side = (i32::from(b) - i32::from(self.center))
                * self.advance
                * if self.vertical { -1 } else { 1 };
            if side > 0 || (side == 0 && self.width() == 1) {
                extra += AGAINST_FLOW;
            }
        }
        extra
    }
}

/// A search can approach several bridges. Reuse the current span while
/// expanding adjacent deck cells.
pub(super) struct Guide<'a, E: ?Sized> {
    grid: &'a PathGrid,
    terrain: &'a ResolvedTerrainGrid,
    entry: &'a E,
    goal: Point,
    span: Option<Span>,
}

impl<'a, E: SearchFootEntry + ?Sized> Guide<'a, E> {
    pub(super) fn new(
        grid: &'a PathGrid,
        terrain: &'a ResolvedTerrainGrid,
        entry: &'a E,
        goal: Point,
    ) -> Self {
        Self {
            grid,
            terrain,
            entry,
            goal,
            span: None,
        }
    }

    fn parked(&self, pos: Point) -> bool {
        self.entry.corridor_parked(pos, MovementLayer::Bridge)
    }

    /// Whether another lane has no one parked in this row and the next.
    /// Without one there is no easy way round, and friends scattered over
    /// the deck are no reason to take a distant bridge.
    fn room_beside(&self, span: &Span, pos: Point) -> bool {
        let (along, _) = span.project(pos);
        let next = along.saturating_add_signed(span.advance as i16);
        (span.center.saturating_sub(1)..=span.center.saturating_add(1)).any(|side| {
            [along, next]
                .iter()
                .all(|&row| !self.parked(span.project((row, side))))
        })
    }

    pub(super) fn cost(&mut self, from: Point, to: Point, on: bool, next: bool) -> f32 {
        let spot = if on { from } else { to };
        if !self.span.is_some_and(|s| s.contains(spot)) {
            self.span = Span::inspect(self.grid, self.terrain, spot, self.goal, self.entry);
        }
        let Some(span) = self.span else {
            return 0.0;
        };
        let mut turn = span.penalty(from, to, on, next);
        if next && self.parked(to) && self.room_beside(&span, to) {
            turn += PARKED_AHEAD;
        }
        // Just past a ramp, a retry around a moving neighbour can
        // otherwise send the driver back across the entire bridge.
        // Price re-entry away from a nearby goal like a marked,
        // moving blocker on an urgent retry. A necessary detour is
        // still available if the landing is genuinely cut off.
        if !on && next && super::corridor::distance(from, self.goal) <= LOOK_PAST_RAMP {
            let at = span.project(from).0;
            if (at > span.high && span.advance > 0) || (at < span.low && span.advance < 0) {
                return turn
                    + (super::CODE2_MULT_ROUTE_AROUND * super::SEARCH_MARKER_COST_MULTIPLIER)
                        as f32;
            }
        }
        turn
    }
}
