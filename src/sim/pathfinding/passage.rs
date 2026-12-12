//! A short-lived approach to a bottleneck. Each search can derive the same
//! lane order from nearby vehicles' destinations without reserving any cells.

use super::{PathGrid, corridor};

type Point = (u16, u16);
const RADIUS: i32 = 16;
const MAX_GAP: i32 = 5;
const RUN_UP: i32 = 3;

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
            if let Some(left) = wall.replace(right)
                && right - left <= MAX_GAP + 1
            {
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
        width
    }
}

#[derive(Clone, Copy)]
struct Lane {
    axis: Axis,
    exit_distance: i32,
}

/// One pair of parallel files joins the opening at a time. The movement
/// batch uses the same assignment that guided the vehicle's A* search.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FileApproach {
    pub left: Point,
    pub right: Point,
    pub wave: u8,
    pub spacing: u8,
    pub forward: i32,
    pub side: i32,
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

    /// Send the two files already facing the opening first, then the
    /// closest files on either side. When the formation is off-center,
    /// pair the remaining files on the longer side in lateral order.
    fn pair(
        &self,
        axis: Axis,
        line: i32,
        left: i32,
        right: i32,
        goal: Point,
        horizon: i32,
    ) -> Option<(usize, FileApproach)> {
        if self.left > left || self.right < right {
            return None;
        }
        let balanced = (left - self.left).min(self.right - right);
        let on_right = right <= 0;
        let distance = if on_right { -right } else { left };
        let extra = (distance - balanced).max(0);
        let wave = distance.min(balanced) + (extra + 1) / 2;
        // Fit all releases into a movement queue by bounding the interval.
        // Clamping individual departure times would send several outer
        // files into the same merge at once.
        let intervals = ((self.right - self.left) / 2).max(1);
        let spacing = (self.front - self.rear + 1).min((horizon / intervals).max(1));
        let paired = if on_right {
            self.right > 0
        } else {
            self.left < 0
        };
        let index = usize::from(on_right ^ (paired && extra % 2 == 1));
        let left = axis.cell(line, left)?;
        let right = axis.cell(line, right)?;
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
                wave: wave as u8,
                spacing: spacing as u8,
                forward,
                // When both files turn in from the right, the outside
                // file goes first, just as on the left.
                side: if extra > 0 && on_right { -side } else { side },
            },
        ))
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
    pub fn files(self) -> Option<FileApproach> {
        self.files.map(|(files, _)| files)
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
            if width == 1 {
                return Some(queue);
            }
            let double = width == 2;
            if double {
                // A vehicle near the edge of a formation can miss the
                // second opening on its first scan. Check again from the
                // gap itself before committing a group to just two files.
                let mut nearby = [0; 2 * RADIUS as usize];
                if cells[1] != cells[0] + 1
                    || lateral.abs() > RADIUS / 2
                    || line - formation.front < RUN_UP
                    || !formation.compact(count)
                    || axis.openings(grid, line, cells[0], &mut nearby) != 2
                {
                    return Some(queue);
                }
            }
            let mut oncoming = 0;
            'opposite: for ahead in line + 1..=line + horizon {
                for right in center - RADIUS..=center + RADIUS {
                    for (_, target) in peers(ahead, right) {
                        if axis.project(target).0 < line {
                            oncoming += 1;
                            if oncoming == 2 {
                                width /= 2;
                                break 'opposite;
                            }
                        }
                    }
                }
            }
            // Map the midpoint of each vehicle's share to one passable
            // column. A wider opening receives proportionally more traffic.
            let (index, files) = if double {
                if oncoming != 0 {
                    return Some(queue);
                }
                let Some((index, files)) =
                    formation.pair(axis, line, cells[0], cells[1], goal, horizon)
                else {
                    return Some(queue);
                };
                (index, Some((files, start)))
            } else {
                (((2 * rank + 1) * width as u64 / (2 * count)) as usize, None)
            };
            let crossing = axis.cell(line, cells[index])?;
            return Some(Self {
                files,
                lane: Some(Lane {
                    axis: Axis {
                        origin: crossing,
                        ..axis
                    },
                    exit_distance: i32::from(corridor::distance(crossing, goal)),
                }),
            });
        }
        None
    }

    /// Estimate the remaining trip via a straight run-up to the opening.
    /// Beyond it the route heads for the actual destination again. Charge a
    /// bounded cost for cutting across other lanes in the mouth of the gap.
    pub(super) fn approach(self, cell: Point) -> (i32, Option<u32>) {
        let Some(lane) = self.lane else {
            return (0, None);
        };
        let (ahead, right) = lane.axis.project(cell);
        let side = right.abs();
        if let Some((_, start)) = self.files {
            if ahead > 0 {
                return (if ahead <= RUN_UP && side != 0 { 2 } else { 0 }, None);
            }
            // Merge at the first opportunity. A diagonal move into a busy
            // opening makes the following vehicle stop for the entire turn.
            let (begin, offset) = lane.axis.project(start);
            let progress = (ahead - begin).max(0);
            let wanted = offset.signum() * (offset.abs() - progress).max(0);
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
