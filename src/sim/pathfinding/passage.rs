//! A short-lived approach to a bottleneck. Each search can derive the same
//! lane order from nearby vehicles' destinations without reserving any cells.

use super::{PathGrid, corridor};

#[path = "landing.rs"]
mod landing;

type Point = (u16, u16);
pub(super) const RADIUS: i32 = 16;
const MAX_GAP: i32 = 5;
const RUN_UP: i32 = 3;
/// Keep the merge order across an open landing while the tail clears.
const LANDING_DEPTH: i32 = 10;
const BANK_LOOKAHEAD: i32 = 24;

/// Keep full avoidance at an immediate blockage on an urgent retry.
/// Traffic farther along the route has time to move before we get there.
pub(super) fn wait_for_traffic(urgency: u8, first_step: bool) -> bool {
    urgency < 2 || !first_step
}

/// Forward and right relative to the main axis of travel. Ordering from the
/// left in this frame gives opposing columns opposite sides of a crossing.
#[derive(Clone, Copy)]
struct Axis {
    origin: Point,
    dx: i32,
    dy: i32,
}

impl Axis {
    fn toward(origin: Point, goal: Point) -> Self {
        let x = i32::from(goal.0) - i32::from(origin.0);
        let y = i32::from(goal.1) - i32::from(origin.1);
        let (dx, dy) = if x.abs() >= y.abs() {
            (x.signum(), 0)
        } else {
            (0, y.signum())
        };
        Self { origin, dx, dy }
    }

    fn project(self, cell: Point) -> (i32, i32) {
        let x = i32::from(cell.0) - i32::from(self.origin.0);
        let y = i32::from(cell.1) - i32::from(self.origin.1);
        (x * self.dx + y * self.dy, y * self.dx - x * self.dy)
    }

    fn cell(self, ahead: i32, right: i32) -> Option<Point> {
        let x = i32::from(self.origin.0) + ahead * self.dx - right * self.dy;
        let y = i32::from(self.origin.1) + ahead * self.dy + right * self.dx;
        Some((x.try_into().ok()?, y.try_into().ok()?))
    }

    /// A flat scan sees the water, the deck and its ramps as one strip.
    /// Leave that approach to the layered route, including the ground cells
    /// immediately before the deck.
    fn crosses_bridge(self, grid: &PathGrid, depth: i32, lateral: i32, horizon: i32) -> bool {
        (0..=horizon.min(depth)).any(|line| {
            let center = lateral * line / depth;
            (-4..=4).any(|offset| {
                self.cell(line, center + offset)
                    .and_then(|(x, y)| grid.cell(x, y))
                    .is_some_and(|cell| {
                        cell.has_structural_bridge()
                            || cell.bridge_walkable
                            || cell.low_bridge_tube_cell
                    })
            })
        })
    }

    /// Return the lanes in bounded openings, sorted left to right.
    fn openings(
        self,
        grid: &PathGrid,
        line: i32,
        center: i32,
        cells: &mut [i32; 2 * RADIUS as usize],
    ) -> usize {
        let tile = |ahead, right| self.cell(ahead, right).and_then(|(x, y)| grid.cell(x, y));
        // Most requests are on open ground. Skip isolated obstacles and
        // avoid scanning a wide strip on every step of those routes.
        if [-4, -2, 0, 2, 4]
            .into_iter()
            .filter(|offset| tile(line, center + offset).is_some_and(|cell| !cell.ground_walkable))
            .nth(1)
            .is_none()
        {
            return 0;
        }
        let mut width = 0;
        let mut wall: Option<i32> = None;
        let mut constrained = false;
        for right in center - RADIUS + 1..center + RADIUS {
            // The map boundary is not a wall. Leave trips around the end
            // of a barrier to ordinary search instead of assigning a lane.
            let Some(cell) = tile(line, right) else {
                wall = None;
                continue;
            };
            if cell.ground_walkable {
                continue;
            }
            constrained |= right == center;
            if let Some(left) = wall.replace(right)
                && right - left <= MAX_GAP + 1
            {
                constrained |= left < center && center < right;
                for lane in left + 1..right {
                    if tile(line - 1, lane).is_some_and(|c| c.ground_walkable)
                        && tile(line + 1, lane).is_some_and(|c| c.ground_walkable)
                    {
                        cells[width] = lane;
                        width += 1;
                    }
                }
            }
        }
        // A gap off to one side is no reason to leave an open road.
        // Only distribute lanes if the order crosses a wall or a narrow gap.
        if constrained { width } else { 0 }
    }
}

#[derive(Clone, Copy)]
struct Lane {
    exit_run: Option<i32>,
    axis: Axis,
    exit_distance: i32,
    exit: (i32, i32),
    lead: i32,
    deck: i32,
}

/// A file keeps its initial place in the merge even if neighbouring
/// vehicles start moving before it. This is a priority, never a cell claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FileApproach {
    pub left: Point,
    pub right: Point,
    pub crossing: Point,
    /// The deck height and distance to the last row, including any
    /// short, level landings between aligned spans.
    deck: Option<(u8, u16)>,
    pub direction: (i8, i8),
    pub wave: u8,
    pub spacing: u8,
    pub forward: i32,
    pub side: i32,
    pub behind: u8,
    pub approach: Approach,
}

impl FileApproach {
    /// The last row relative to the first, including any level landing.
    pub fn deck_length(&self) -> Option<i32> {
        self.deck.map(|(_, last)| i32::from(last))
    }

    /// End of the shared approach, measured from the first bridge cell.
    pub fn landing_limit(&self) -> Option<i32> {
        self.deck_length().map(|last| last + LANDING_DEPTH)
    }

    /// Three incoming lanes have the same merge order whether or not
    /// the destination is centred on the bridge.
    pub fn full_deck(&self) -> bool {
        self.deck.is_some() && matches!(self.approach, Approach::Offset | Approach::Spread)
    }

    pub fn merges_in_parallel(&self) -> bool {
        self.approach == Approach::Pair
            || self.full_deck()
            || (self.approach == Approach::Offset && corridor::distance(self.left, self.right) == 1)
    }

    fn axis(&self) -> Axis {
        Axis {
            origin: self.crossing,
            dx: i32::from(self.direction.0),
            dy: i32::from(self.direction.1),
        }
    }

    /// Keep the normal short landing at a constrained exit. On an open
    /// bank the tail still needs front-to-back service through the turn.
    pub fn on_landing(&self, grid: &PathGrid, goal: Point, ahead: i32) -> bool {
        let Some(last) = self.deck_length() else {
            return false;
        };
        let past = ahead - last;
        past <= RUN_UP || (past <= LANDING_DEPTH && self.exit_run(grid, goal).is_some())
    }

    /// Check for space to turn on a level landing. Ground files use the
    /// run-up on a later search. On a bridge only the clearance matters.
    fn exit_run(&self, grid: &PathGrid, goal: Point) -> Option<i32> {
        let axis = self.axis();
        let (depth, offset) = axis.project(goal);
        let width = i32::from(corridor::distance(self.left, self.right));
        let base = Axis {
            origin: self.left,
            ..axis
        };
        let lane = base.project(self.crossing).1;
        let deck = self.deck_length().unwrap_or(0);
        let length = depth - deck;
        if offset.abs() > BANK_LOOKAHEAD / 2 || length < 2 * LANDING_DEPTH {
            return None;
        }
        let (level, end) = if let Some((level, _)) = self.deck {
            if self.approach != Approach::Spread {
                return None;
            }
            // An edge file heading back through the middle needs to wait
            // until the parallel lanes clear. Leave that merge to A*.
            if (2 * lane - width) * offset < 0 || (2 * lane == width && offset.abs() > 2) {
                return None;
            }
            (level, LANDING_DEPTH)
        } else {
            // The approach through a wall is often shorter than the path
            // window. Only resume a file with another full window to go
            // beyond the exit, leaving nearby parking to its original path.
            if width == 0
                || self.approach == Approach::Counterflow
                || length < RADIUS + BANK_LOOKAHEAD
            {
                return None;
            }
            (
                grid.cell(self.crossing.0, self.crossing.1)?.ground_level,
                LANDING_DEPTH - RUN_UP,
            )
        };
        // Probe the outer diagonal and the road centre for an open bank.
        // This is a clearance check, independent of where the driver turns.
        let run = (end - offset.abs()).max(RUN_UP);
        for step in RUN_UP..=length.min(BANK_LOOKAHEAD) {
            let side = offset.signum() * (step - run).clamp(0, offset.abs());
            let (x, y) = axis.cell(deck + step, side)?;
            let cell = grid.cell(x, y)?;
            let (x, y) = base.cell(deck + step, width / 2)?;
            let centre = grid.cell(x, y)?;
            if cell.has_structural_bridge()
                || cell.low_bridge_tube_cell
                || centre.has_structural_bridge()
                || centre.low_bridge_tube_cell
                || (step <= run + offset.abs() + 2
                    && (!cell.ground_walkable
                        || cell.transition
                        || cell.slope_type != 0
                        || cell.ground_level != level))
            {
                return None;
            }
        }
        Some(run)
    }

    /// A broken bridge can leave perfectly walkable ground beneath it.
    /// Keep a queued approach only while its lane reaches the far ramp.
    pub fn crossing_open(&self, grid: &PathGrid) -> bool {
        let Some((level, last)) = self.deck else {
            return grid.is_walkable(self.crossing.0, self.crossing.1);
        };
        let axis = self.axis();
        (0..=last).all(|i| {
            let Some(cell) = axis
                .cell(i32::from(i), 0)
                .and_then(|(x, y)| grid.cell(x, y))
            else {
                return false;
            };
            if cell.has_structural_bridge() {
                cell.bridge_walkable && cell.bridge_deck_level == level
            } else {
                i != 0
                    && i != last
                    && cell.ground_walkable
                    && cell.ground_level == level
                    && cell.slope_type == 0
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Approach {
    Single,
    Pair,
    Counterflow,
    Spread,
    Offset,
}

#[derive(Default)]
struct Formation {
    front: i32,
    rear: i32,
    left: i32,
    right: i32,
}

impl Formation {
    fn include(&mut self, forward: i32, side: i32) {
        self.front = self.front.max(forward);
        self.rear = self.rear.min(forward);
        self.left = self.left.min(side);
        self.right = self.right.max(side);
    }

    fn compact(&self, count: u64) -> bool {
        let area = (self.front - self.rear + 1) * (self.right - self.left + 1);
        count >= 4 && count * 2 >= area as u64
    }

    // Work outwards from the facing file, alternating sides until one
    // side runs out. The remaining files join from the same side in order.
    fn single(&self, lane: i32) -> i32 {
        let center = lane.clamp(self.left, self.right);
        let pairs = (center - self.left).min(self.right - center);
        let distance = center.abs();
        distance + distance.min(pairs) - i32::from(center < 0 && distance <= pairs)
    }

    fn pair(&self, left: i32, right: i32) -> (usize, i32, bool) {
        let balanced = (left - self.left).min(self.right - right);
        let on_right = right <= 0;
        let distance = if on_right { -right } else { left };
        let extra = (distance - balanced).max(0);
        let wave = distance.min(balanced) + (extra + 1) / 2;
        let paired = if on_right {
            self.right > 0
        } else {
            self.left < 0
        };
        let index = usize::from(on_right ^ (paired && extra % 2 == 1));
        (index, wave, extra > 0 && on_right)
    }

    // Each lane gets a file before any gets a second. Give the remainder
    // to the lanes closest to the middle of the incoming group. Keep the
    // order lateral so cars do not weave across the approach.
    fn distribute(&self, lanes: &[i32], counterflow: bool) -> (usize, i32, Approach) {
        let row = (-self.left) as usize;
        let rows = (self.right - self.left + 1) as usize;
        let n = lanes.len();
        let center = self.left + self.right;
        let low = lanes[0];
        let high = lanes[n - 1];
        let detached = low > self.right || high < self.left;
        let split = high - low + 1 > n as i32;
        // A group approaching diagonally can feed all lanes together.
        // Leave the straightest exit free for the next wave.
        if !counterflow && rows >= n && detached && !split {
            let from_right = high < self.left;
            let wave = (if from_right { rows - 1 - row } else { row }) / n;
            return (row % n, wave as i32, Approach::Offset);
        }
        let base = rows / n;
        let extra = rows % n;
        let mut start = 0;
        let mut end = extra;
        // The extra lanes form a contiguous interval in the sorted scan.
        while end < n
            && start < end
            && (2 * lanes[end] - center).abs() < (2 * lanes[start] - center).abs()
        {
            start += 1;
            end += 1;
        }
        if !counterflow && split && center > low + high {
            return if row < base * n {
                (row % n, (row / n) as i32, Approach::Spread)
            } else {
                (start + row - base * n, base as i32, Approach::Spread)
            };
        }
        let mut first = 0;
        for (index, &lane) in lanes.iter().enumerate() {
            let size = base + usize::from((start..end).contains(&index));
            if row < first + size {
                let offset = row - first;
                let wave = if counterflow && lane >= 0 {
                    offset
                } else {
                    size - 1 - offset
                };
                return (
                    index,
                    wave as i32,
                    if counterflow {
                        Approach::Counterflow
                    } else {
                        Approach::Spread
                    },
                );
            }
            first += size;
        }
        unreachable!("the shares sum to the number of files")
    }

    // Fill each wave with the files nearest the entrance. The interval
    // grows outwards from the centre until one flank runs out. Send
    // neighbours in the same wave to lanes in their original order.
    fn feed(&self, first: i32, width: i32) -> (usize, i32) {
        let middle = 2 * first + width - 1;
        let towards_right = i32::from(self.left + self.right > middle);
        let mut previous = 0;
        let mut previous_left = 0;
        let total = self.right - self.left + 1;
        loop {
            let count = (previous + width).min(total);
            let low = (middle - count + 1 + towards_right)
                .div_euclid(2)
                .clamp(self.left, self.right - count + 1);
            if low <= 0 && low + count > 0 {
                let mut lane = -low - (-previous_left).clamp(0, previous);
                if count - previous < width && previous_left + previous <= 0 {
                    lane += width - (count - previous);
                }
                return (lane as usize, previous / width);
            }
            previous = count;
            previous_left = low;
        }
    }

    fn assign(
        &self,
        axis: Axis,
        line: i32,
        lanes: &[i32],
        goal: Point,
        horizon: i32,
        opposing: bool,
        full_deck: bool,
    ) -> Option<(usize, FileApproach)> {
        let first = *lanes.first()?;
        let last = *lanes.last()?;
        let (index, wave, reverse, approach) = if first == last {
            (0, self.single(first), false, Approach::Single)
        } else if full_deck
            || (!opposing && first + 1 == last && (self.left > first || self.right < last))
        {
            let (index, wave) = self.feed(first, lanes.len() as i32);
            (index, wave, false, Approach::Offset)
        } else if first + 1 == last && self.left <= first && last <= self.right {
            let (index, wave, reverse) = self.pair(first, last);
            (
                index,
                wave,
                reverse,
                if opposing {
                    Approach::Counterflow
                } else {
                    Approach::Pair
                },
            )
        } else {
            let (index, wave, kind) = self.distribute(lanes, opposing);
            (index, wave, false, kind)
        };
        let intervals = ((self.right - self.left) / lanes.len() as i32).max(1);
        // The last files of a deep group can still be well outside the
        // opening when the first queue runs out. Compressing them into one
        // window makes the next turn cut across the previous file's tail.
        let horizon = if matches!(approach, Approach::Single | Approach::Pair)
            || full_deck
            || (approach == Approach::Offset && first + 1 == last)
        {
            horizon * 2
        } else {
            horizon
        };
        let spacing = (self.front - self.rear + 1).min((horizon / intervals).max(1));
        let left = axis.cell(line, first)?;
        let right = axis.cell(line, last)?;
        let crossing = axis.cell(line, lanes[index])?;
        let (forward, side) = Axis {
            origin: left,
            ..axis
        }
        .project(goal);
        Some((
            index,
            FileApproach {
                left,
                right,
                crossing,
                deck: None,
                direction: (axis.dx as i8, axis.dy as i8),
                wave: wave as u8,
                spacing: spacing as u8,
                forward,
                side: if reverse { -side } else { side },
                behind: self.front as u8,
                approach,
            },
        ))
    }
}

/// Prefer whole openings to head-on traffic in a split passage. When
/// there is no central divider each side takes the same number of lanes.
fn left_capacity(lanes: &[i32]) -> usize {
    let half = lanes.len() / 2;
    if lanes.len() % 2 == 1
        && half > 0
        && lanes[half] == lanes[half - 1] + 1
        && lanes[half + 1] > lanes[half] + 1
    {
        half + 1
    } else {
        half
    }
}

/// The queue cost applies even at a single opening too narrow to sort into
/// lanes. This hint lives for just one search, so changed openings and orders
/// are visible on the next search.
#[derive(Clone, Copy)]
pub struct Passage {
    lane: Option<Lane>,
    files: Option<(FileApproach, Point)>,
}

impl Passage {
    /// Reconstruct only the exit cost, never an intermediate destination.
    /// A new crossing ahead has priority. On ground keep the mouth clear
    /// until the driver has travelled beyond the merging vehicles.
    pub fn leaving(
        grid: &PathGrid,
        start: Point,
        goal: Point,
        files: FileApproach,
    ) -> Option<Self> {
        let axis = files.axis();
        let (ahead, right) = axis.project(start);
        let (depth, offset) = axis.project(goal);
        let deck = files.deck_length().unwrap_or(0);
        let in_range = if files.deck.is_some() {
            (0..=deck + LANDING_DEPTH).contains(&ahead)
        } else {
            // A driver already peeling away from a ground file should
            // finish that turn without being pulled back into the queue.
            right == 0 && (3 * RUN_UP..=RADIUS).contains(&ahead)
        };
        if !in_range
            || right.abs() > RUN_UP
            || depth - ahead <= 5
            || grid.cell(goal.0, goal.1)?.has_structural_bridge()
        {
            return None;
        }
        let run = files.exit_run(grid, goal)?;
        Some(Self {
            files: Some((files, start)),
            lane: Some(Lane {
                axis,
                exit: (depth - deck, offset),
                deck,
                exit_run: Some(run),
                // The driver has already reached the opening. The approach
                // estimate and merge lead only apply before it.
                exit_distance: depth,
                lead: 0,
            }),
        })
    }

    /// Keep a full-width approach clear for the bridge planner.
    pub fn bridge_ahead(grid: &PathGrid, start: Point, goal: Point, horizon: i32) -> bool {
        if !grid.has_structural_bridges() {
            return false;
        }
        let axis = Axis::toward(start, goal);
        let (depth, lateral) = axis.project(goal);
        depth > 0 && axis.crosses_bridge(grid, depth, lateral, horizon)
    }

    pub fn files(&self) -> Option<FileApproach> {
        self.files.map(|(files, _)| files)
    }

    /// Use the whole deck in one direction, or separate lanes before
    /// opposing columns meet. The bridge search uses the same split.
    pub fn for_bridge<E: super::SearchFootEntry + ?Sized>(
        grid: &PathGrid,
        terrain: &super::ResolvedTerrainGrid,
        start: Point,
        goal: Point,
        window: u16,
        entry: &E,
        zones: Option<&crate::sim::pathfinding::zone_map::ZoneMap>,
    ) -> Option<Self> {
        if !grid.has_structural_bridges() {
            return None;
        }
        let origin = grid.cell(start.0, start.1)?;
        if origin.has_structural_bridge() || grid.cell(goal.0, goal.1)?.has_structural_bridge() {
            return None;
        }
        let axis = Axis::toward(start, goal);
        let (depth, lateral) = axis.project(goal);
        if depth <= i32::from(corridor::POSITIONING_RADIUS) {
            return None;
        }
        let horizon = i32::from(window);
        // Probe at lane-width intervals. Looking on the incoming level
        // prevents a road beneath the deck from joining its queue.
        for line in 1..=horizon.min(depth - 1) {
            let middle = lateral * line / depth;
            for probe in [0, -3, 3, -6, 6] {
                let Some(pos) = axis.cell(line, middle + probe) else {
                    continue;
                };
                let Some(cell) = grid.cell(pos.0, pos.1) else {
                    continue;
                };
                if !cell.has_structural_bridge()
                    || !cell.bridge_walkable
                    || cell.bridge_deck_level != origin.ground_level
                {
                    continue;
                }
                let span = super::bridge_route::Span::inspect(grid, terrain, pos, goal, entry)?;
                let (center, length, width) = span.entrance((axis.dx, axis.dy))?;
                let (at, side) = axis.project(center);
                if at != line || side.abs() > RADIUS / 2 {
                    return None;
                }
                let full_deck = width == 3;
                let zone =
                    |(x, y): Point| zones.map(|z| z.zone_at(x, y, super::MovementLayer::Ground));
                let origin_zone = zone(start);
                if full_deck && origin_zone == Some(crate::sim::pathfinding::zone_map::ZONE_INVALID)
                {
                    return None;
                }
                let mut form = Formation::default();
                let (mut first_slot, mut last_slot) = (lateral, lateral);
                let mut nearest = depth;
                let mut count = 1;
                for ahead in -RADIUS..=RADIUS.min(at - 1) {
                    for right in -RADIUS..=RADIUS {
                        let Some(p) = axis.cell(ahead, right) else {
                            continue;
                        };
                        let Some(target) = entry.corridor_peer(p, super::MovementLayer::Ground)
                        else {
                            continue;
                        };
                        let (along, across) = axis.project(target);
                        if along > at + length
                            && i32::from(corridor::distance(target, goal)) <= RADIUS
                        {
                            // A compact rectangle can straddle a cliff. Drivers
                            // without a shared approach need independent routes.
                            if full_deck && zone(p) != origin_zone {
                                return None;
                            }
                            form.include(ahead, right);
                            first_slot = first_slot.min(across);
                            last_slot = last_slot.max(across);
                            nearest = nearest.min(along);
                            count += 1;
                        }
                    }
                }
                if !form.compact(count) || form.rear == form.front {
                    return None;
                }
                // Keep a straight column moving. If the front covers
                // parallel spans, let each route choose its own crossing.
                if full_deck
                    && (at - form.front < RUN_UP
                        || form.right - form.left < 3
                        || (form.left + form.right - 2 * side).abs() > RADIUS
                        || depth <= at + length + 1
                        || (form.left - RUN_UP..=form.right + RUN_UP).any(|right| {
                            (right - side).abs() > 2
                                && axis
                                    .cell(at, right)
                                    .and_then(|(x, y)| grid.cell(x, y))
                                    .is_some_and(|c| {
                                        c.bridge_walkable
                                            && c.has_structural_bridge()
                                            && c.bridge_deck_level == cell.bridge_deck_level
                                    })
                        }))
                {
                    return None;
                }
                let available = [side - 1, side, side + 1];
                let (index, mut files) = form.assign(
                    axis,
                    at,
                    &available[..width],
                    goal,
                    horizon,
                    !full_deck,
                    full_deck,
                )?;
                let across = available[index];
                // Allow the last driver to clear the merge before the
                // next file starts. Keep the deck lanes through the ramp.
                if !full_deck {
                    files.spacing = files.spacing.saturating_add(1);
                } else if (first_slot + last_slot - 2 * side).abs() <= 2
                    && nearest - at - length >= 2 * LANDING_DEPTH
                {
                    // The middle of the destination must line up with a
                    // driving lane. Otherwise the group needs to move
                    // sideways as a whole before separating into columns.
                    files.approach = Approach::Spread;
                }
                files.deck = Some((cell.bridge_deck_level, length.try_into().ok()?));
                if full_deck && !files.crossing_open(grid) {
                    return None;
                }
                let portal = axis.cell(at + length, across)?;
                return Some(Self {
                    files: Some((files, start)),
                    lane: Some(Lane {
                        exit_run: files.exit_run(grid, goal),
                        axis: Axis {
                            origin: files.crossing,
                            ..axis
                        },
                        exit_distance: length + i32::from(corridor::distance(portal, goal)),
                        exit: (depth - at - length, lateral - across),
                        lead: 0,
                        deck: length,
                    }),
                });
            }
        }
        None
    }

    /// Look one movement queue ahead. Only consult traffic when a cross
    /// section actually contains a bounded gap with a clear entrance and exit.
    pub fn for_group<I: Iterator<Item = (u64, Point)>>(
        grid: &PathGrid,
        start: Point,
        goal: Point,
        window: u16,
        id: u64,
        peers_at: impl Fn(Point) -> I,
    ) -> Option<Self> {
        let trip = corridor::distance(start, goal);
        if trip <= corridor::POSITIONING_RADIUS {
            return None;
        }
        let axis = Axis::toward(start, goal);
        let (depth, lateral) = axis.project(goal);
        let horizon = i32::from(window).min(2 * RADIUS);
        for line in 1..=horizon.min(depth - 1) {
            let center = lateral * line / depth;
            let mut cells = [0; 2 * RADIUS as usize];
            let mut width = axis.openings(grid, line, center, &mut cells);
            if width == 0 {
                continue;
            }
            if axis.crosses_bridge(grid, depth, lateral, horizon) {
                return None;
            }

            // Rank by the intended formation, not the current order in a
            // queue that may already be tangled. Count only nearby vehicles
            // approaching the same line with nearby goals on the far side.
            let peers = |ahead, right| axis.cell(ahead, right).into_iter().flat_map(&peers_at);
            let (mut rank, mut count) = (0_u64, 1_u64);
            let mut formation = Formation::default();
            for ahead in -RADIUS..=RADIUS.min(line - 1) {
                for right in -RADIUS..=RADIUS {
                    for (other, target) in peers(ahead, right) {
                        if other == id || i32::from(corridor::distance(target, goal)) > RADIUS {
                            continue;
                        }
                        let (forward, side) = axis.project(target);
                        if forward > line {
                            count += 1;
                            formation.include(ahead, right);
                            rank += u64::from((side, forward, other) < (lateral, depth, id));
                        }
                    }
                }
            }
            if count == 1 {
                return None;
            }
            let queue = Self {
                lane: None,
                files: None,
            };
            let compact = formation.compact(count)
                && line - formation.front >= RUN_UP
                && lateral.abs() <= RADIUS / 2;
            // The outside file may see only the nearer opening at the
            // edge of its scan. Reconcile from the centre of the group
            // before dividing up lanes, so the full frontage can be used.
            if compact {
                let middle = (formation.left + formation.right).div_euclid(2);
                if middle != center {
                    let mut extra = [0; 2 * RADIUS as usize];
                    let n = axis.openings(grid, line, middle, &mut extra);
                    if n > width {
                        cells = extra;
                        width = n;
                    }
                }
            }
            if width <= 2 {
                // A vehicle near the edge of a formation can miss the
                // second opening on its first scan. Check again from the
                // gap itself before committing a group to just two files.
                let mut nearby = [0; 2 * RADIUS as usize];
                if !compact
                    || (width == 2
                        && (cells[1] != cells[0] + 1
                            || ((formation.left > cells[0] || formation.right < cells[1])
                                && (formation.left == formation.right
                                    || (formation.left + formation.right - cells[0] - cells[1])
                                        .abs()
                                        > RADIUS))))
                    || axis.openings(grid, line, cells[0], &mut nearby) != width
                {
                    return Some(queue);
                }
            }
            // A formation still occupying our destination may start back
            // towards us. Keep the opposite side clear when two openings
            // would otherwise feed directly into one another.
            let shared = width > 2 && cells[width - 1] - cells[0] >= width as i32;
            let (mut oncoming, mut stopped) = (0_i32, 0_i32);
            let (mut approaching_side, mut parked_side) = (0_i32, 0_i32);
            'opposite: for ahead in line + 1..=line + horizon {
                for right in center - RADIUS..=center + RADIUS {
                    for (_, target) in peers(ahead, right) {
                        let (u, v) = axis.project(target);
                        if u < line {
                            oncoming += 1;
                            approaching_side += right;
                            if !shared && oncoming == 2 {
                                break 'opposite;
                            }
                        } else if shared
                            && (u, v) == (ahead, right)
                            && corridor::distance(target, goal) <= window / 2
                        {
                            stopped += 1;
                            parked_side += right;
                        }
                    }
                }
            }
            if width <= 2 && oncoming != 0 {
                return Some(queue);
            }
            let opposing = oncoming >= 2 || stopped >= 4;
            if opposing {
                let cut = left_capacity(&cells[..width]);
                // When the two columns are already offset by more than
                // a cell, keep them on their own sides of the divider.
                // Compare in the direction of travel so the return group
                // makes the complementary choice. Aligned groups keep left.
                let (peers, side) = if oncoming >= 2 {
                    (oncoming, approaching_side)
                } else {
                    (stopped, parked_side)
                };
                if shared
                    && cells[cut] > cells[cut - 1] + 1
                    && 2 * side < (formation.left + formation.right - 2) * peers
                {
                    cells.copy_within(cut..width, 0);
                    width -= cut;
                } else {
                    width = cut;
                }
            }
            let lanes = &cells[..width];
            let mut lead = 0;
            let (index, files) = if compact && (formation.rear < formation.front || width <= 2) {
                let (index, files) =
                    formation.assign(axis, line, lanes, goal, horizon, opposing, false)?;
                // Let the first rows pull clear before cutting across into
                // the shared approach. Keep room for the turn itself.
                if files.approach == Approach::Pair {
                    // Start a diagonal one cell later for the leader.
                    // The followers can turn in parallel behind it as
                    // soon as the preceding file has cleared their row.
                    let across = lanes[index].abs();
                    let run = (across - i32::from(files.behind != 0)).max(0);
                    lead = run.min((line - across - 1).max(0));
                } else if opposing
                    || (files.approach == Approach::Spread
                        && formation.left + formation.right <= lanes[0] + lanes[width - 1])
                {
                    lead = 2.min((line - lanes[index].abs() - 1).max(0));
                }
                (index, Some((files, start)))
            } else if width > 1 {
                (((2 * rank + 1) * width as u64 / (2 * count)) as usize, None)
            } else {
                return Some(queue);
            };
            // On a partial route, the last few vehicles can change
            // rank as the vehicles ahead leave the scan. Once a sparse
            // queue is lined up with an entrance, let the local search
            // finish the approach. Switching to a different opening here
            // would send the tail back across the occupied run-up.
            if shared
                && !opposing
                && files.is_none()
                && depth > 2 * i32::from(window)
                && line <= 2 * RUN_UP
                && lanes.iter().any(|side| side.abs() <= RUN_UP)
            {
                return None;
            }
            let crossing = axis.cell(line, cells[index])?;
            return Some(Self {
                files,
                lane: Some(Lane {
                    exit_run: None,
                    axis: Axis {
                        origin: crossing,
                        ..axis
                    },
                    exit_distance: i32::from(corridor::distance(crossing, goal)),
                    exit: (depth - line, lateral - cells[index]),
                    lead,
                    deck: 0,
                }),
            });
        }
        None
    }

    /// Estimate the remaining trip via a straight run-up to the opening.
    /// Beyond it the route heads for the actual destination again. Charge a
    /// bounded cost for cutting across other lanes in the mouth of the gap.
    pub(super) fn approach(&self, cell: Point) -> (i32, Option<u32>) {
        let Some(lane) = self.lane else {
            return (0, None);
        };
        let (ahead, right) = lane.axis.project(cell);
        let side = right.abs();
        if let Some((files, start)) = self.files {
            if ahead > 0 {
                // Keep the crossing lane through the ramp. Beyond it each
                // driver heads for its own slot, preserving the file order.
                let ahead = ahead - lane.deck;
                if ahead <= 0 {
                    return (0, None);
                }
                let (length, offset) = lane.exit;
                let full_deck = files.full_deck();
                if full_deck && lane.exit_run.is_some() && ahead > RUN_UP {
                    // Keep the crossing compact. A driver can make part of its
                    // lateral move early or wait for room farther up the road.
                    // Leave enough steps to reach the final column diagonally.
                    let room = length - RUN_UP;
                    let remaining = (length - ahead).max(0);
                    let width = offset.abs();
                    let travel = offset.signum() * (width / 3).max(width - remaining);
                    let progress = (3 * (ahead - RUN_UP)).min(room);
                    let toward = offset * progress / room;
                    let nearest = right.clamp(travel.min(toward), travel.max(toward));
                    return ((2 * (right - nearest).abs()).min(15), None);
                }
                let run = if let Some(run) = lane.exit_run {
                    run
                } else if full_deck {
                    RUN_UP
                } else if files.approach == Approach::Pair {
                    i32::from(files.spacing).clamp(RUN_UP, i32::from(corridor::POSITIONING_RADIUS))
                } else if files.approach == Approach::Spread {
                    2 * RUN_UP - 1 + lane.lead
                } else {
                    2 * RUN_UP + 1
                };
                let clear = run.min((length - 1).max(0));
                let progress = (ahead - clear).max(0);
                let wanted = if full_deck || lane.exit_run.is_some() {
                    offset.signum() * progress.min(offset.abs())
                } else if matches!(files.approach, Approach::Single | Approach::Pair) {
                    // A long queue needs a clear centre line. Make
                    // room for the next file by peeling off towards the
                    // outside of the destination row before turning in.
                    offset.signum() * progress.min(offset.abs() + 1)
                } else {
                    offset * progress / (length - clear).max(1)
                };
                return (3 * (right - wanted).abs().min(5), None);
            }
            // Merge at the first opportunity. A diagonal move into a busy
            // opening makes the following vehicle stop for the entire turn.
            let (begin, offset) = lane.axis.project(start);
            let progress = (ahead - begin - lane.lead).max(0);
            let mut wanted = offset.signum() * (offset.abs() - progress).max(0);
            if files.full_deck() {
                // A wide front near the bank may need sideways travel
                // before it has room to take a diagonal into the ramp.
                let space = (-ahead - RUN_UP).max(0);
                wanted = wanted.clamp(-space, space);
            }
            let charge = 3 * (right - wanted).abs().min(2 * RUN_UP);
            return (charge, Some((lane.exit_distance - ahead + side) as u32));
        }
        if ahead > 0 {
            return (i32::from(ahead <= RUN_UP && side != 0), None);
        }
        let left = -ahead;
        let straight = left.min(RUN_UP);
        let estimate = (left - straight).max(side) + straight + lane.exit_distance;
        let charge = if left <= RUN_UP {
            side.min(2 * RUN_UP)
        } else {
            0
        };
        (charge, Some(estimate as u32))
    }
}
