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

/// The queue cost applies even at a single opening too narrow to sort into
/// lanes. This hint lives for just one search, so changed openings and orders
/// are visible on the next search.
#[derive(Clone, Copy)]
pub struct Passage {
    lane: Option<Lane>,
}

impl Passage {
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
            for ahead in -RADIUS..=RADIUS.min(line - 1) {
                for right in -RADIUS..=RADIUS {
                    for (other, target) in peers(ahead, right) {
                        if other == id || i32::from(corridor::distance(target, goal)) > RADIUS {
                            continue;
                        }
                        let (forward, side) = axis.project(target);
                        if forward > line {
                            count += 1;
                            rank += u64::from((side, forward, other) < (lateral, depth, id));
                        }
                    }
                }
            }
            if count == 1 {
                return None;
            }
            if width <= 2 {
                return Some(Self { lane: None });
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
            let index = (2 * rank + 1) * width as u64 / (2 * count);
            let crossing = axis.cell(line, cells[index as usize])?;
            return Some(Self {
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
