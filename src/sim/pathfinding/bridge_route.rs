//! Keep a driving line across a high bridge. Build the span from the live
//! deck anchors, including when a driver asks again partway across. No
//! reservation survives a search or a change to the bridge.
use super::{MovementLayer, PathGrid, ResolvedTerrainGrid, SearchFootEntry};
use crate::map::bridge_spans::{BridgeSpans, Deck, Section, SpanId};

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
    authored: Option<SpanId>,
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

    /// The single-height grid projects the highest road at a crossing.
    /// Derive both the driving axis and the intact run from the actual deck.
    fn from_deck(
        spans: &BridgeSpans,
        deck: Deck,
        grid: &PathGrid,
        goal: Point,
        entry: &(impl SearchFootEntry + ?Sized),
    ) -> Self {
        let Section { span: id, ordinal } = deck.section;
        let road = spans.span(id).expect("indexed bridge span");
        let standing = |ordinal| spans.standing(Section { span: id, ordinal });
        let (mut first, mut last) = (ordinal, ordinal);
        while first > 0 && standing(first - 1) {
            first -= 1;
        }
        while last < road.last() && standing(last + 1) {
            last += 1;
        }
        let (start, center) = if road.along_x() {
            road.start
        } else {
            (road.start.1, road.start.0)
        };
        Self {
            authored: Some(id),
            vertical: !road.along_x(),
            center,
            low: start + first,
            high: start + last,
            advance: 0,
            opposing: false,
        }
        .toward(grid, goal, entry, Some(deck.level))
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
            authored: None,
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
        Some(span.toward(grid, goal, entry, None))
    }

    fn toward(
        mut self,
        grid: &PathGrid,
        goal: Point,
        entry: &(impl SearchFootEntry + ?Sized),
        level: Option<i16>,
    ) -> Self {
        let dest = self.project(goal).0;
        self.advance = if dest > self.high {
            1
        } else if dest < self.low {
            -1
        } else {
            0
        };
        self.opposing = self.advance != 0 && self.oncoming(grid, entry, level);
        self
    }

    fn oncoming<E: SearchFootEntry + ?Sized>(
        &self,
        grid: &PathGrid,
        entry: &E,
        level: Option<i16>,
    ) -> bool {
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
                let heading = match (layer, level) {
                    (MovementLayer::Bridge, Some(z)) => entry.deck_peer(p, z),
                    _ => entry.corridor_peer(p, layer),
                };
                let Some(going) = heading else {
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

    fn clear_lane(&self, row: u16, lane: u16, parked: &impl Fn(Point) -> bool) -> bool {
        let beyond = row.saturating_add_signed(self.advance as i16);
        !parked(self.project((row, lane))) && !parked(self.project((beyond, lane)))
    }

    fn penalty(
        &self,
        from: Point,
        to: Point,
        on: bool,
        next: bool,
        parked: impl Fn(Point) -> bool,
    ) -> f32 {
        let (prev, a) = self.project(from);
        let (row, b) = self.project(to);
        let mut extra = if a == b {
            0.0
        } else if on
            && next
            && self.authored.is_some()
            && i32::from(row) - i32::from(prev) == self.advance
            && parked(self.project((row, a)))
            && self.clear_lane(row, b, &parked)
        {
            // Explicit decks compete directly with the valley route. Price
            // a diagonal pass like a ramp merge so a clear lane wins.
            RAMP_TURN
        } else if on && next {
            CHANGE_LANE
        } else {
            RAMP_TURN
        };
        // A parked friend can refuse to move. Only encourage passing when
        // the same lane is open alongside the blocker and one row beyond.
        if next
            && parked(to)
            && (self.center.saturating_sub(1)..=self.center.saturating_add(1))
                .any(|lane| lane != b && self.clear_lane(row, lane, &parked))
        {
            extra += PARKED_AHEAD;
        }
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

    pub(super) fn cost(&mut self, from: Point, to: Point, on: bool, next: bool, level: i16) -> f32 {
        let spot = if on { from } else { to };
        let deck = self
            .terrain
            .bridge_spans()
            .and_then(|spans| spans.at_level(spot, level).map(|d| (spans, d)));
        let id = deck.map(|(_, d)| d.section.span);
        if !self
            .span
            .is_some_and(|s| s.authored == id && s.contains(spot))
        {
            self.span = match deck {
                Some((spans, deck)) => Some(Span::from_deck(
                    spans, deck, self.grid, self.goal, self.entry,
                )),
                None => Span::inspect(self.grid, self.terrain, spot, self.goal, self.entry),
            };
        }
        let Some(span) = self.span else {
            return 0.0;
        };
        let turn = span.penalty(from, to, on, next, |p| {
            if span.authored.is_some() {
                self.entry.parked_on_deck(p, level)
            } else {
                self.entry.corridor_parked(p, MovementLayer::Bridge)
            }
        });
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
