//! Route-aware matching for plain vehicle spreads. Explicitly drawn
//! destinations do not form a shared click and stay with their owners.

use super::{CandidateFacts, GroupDestinationMember};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

type Cell = (i16, i16);

pub(super) fn clear(f: CandidateFacts) -> bool {
    f.in_playfield && f.same_zone && f.height_band_ok && f.can_enter_code == 0
}

/// If a narrow destination left duplicates, grow one connected set of
/// parking places from the click. Never jump a wall to find a spare cell.
fn connected(center: Cell, count: usize, mut enter: impl FnMut(Cell) -> bool) -> Option<Vec<Cell>> {
    let radius = (2 * count.isqrt() + 2).min(48) as u16;
    let mut pending = VecDeque::from([center]);
    let mut seen = BTreeSet::from([center]);
    if count > (2 * usize::from(radius) + 1).pow(2) {
        return None;
    }
    let mut slots = Vec::with_capacity(count);
    while let Some(p) = pending.pop_front() {
        slots.push(p);
        if slots.len() == count {
            return Some(slots);
        }
        for (dx, dy) in [(-1, 0), (0, -1), (1, 0), (0, 1)] {
            let q = (p.0.checked_add(dx)?, p.1.checked_add(dy)?);
            if center.0.abs_diff(q.0).max(center.1.abs_diff(q.1)) <= radius
                && seen.insert(q)
                && enter(q)
            {
                pending.push_back(q);
            }
        }
    }
    None
}

pub(super) fn align(
    center: Cell,
    anchor: &GroupDestinationMember,
    members: &[GroupDestinationMember],
    slots: &mut [Cell],
    sources: &BTreeMap<Cell, Vec<usize>>,
    duplicates: bool,
    mut facts: impl FnMut(&GroupDestinationMember, Cell) -> CandidateFacts,
) {
    let origin = anchor.source_cell;
    let dx = i32::from(center.0) - i32::from(origin.0);
    let dy = i32::from(center.1) - i32::from(origin.1);
    let point = |x: i32, y: i32| {
        (
            (i32::from(origin.0) + x) as i16,
            (i32::from(origin.1) + y) as i16,
        )
    };
    let mut passable = |cell| {
        if sources.contains_key(&cell) {
            return true;
        }
        let f = facts(anchor, cell);
        f.in_playfield && f.same_zone && f.height_band_ok && f.can_enter_code < 4
    };
    // Two clear legs and a solid obstruction on the direct route. A
    // transient queue alone should not rotate the assignment.
    // Keep the original ranks for a shallow bypass. A full quarter
    // turn there makes the front and back rows cross each other.
    let short = dx.abs().min(dy.abs());
    let turn = if short >= 8
        && 3 * short > dx.abs().max(dy.abs())
        && (1..4).any(|s| {
            let (x, y) = (dx * s / 4, dy * s / 4);
            !passable(point(x, y))
                && [-1, 1]
                    .into_iter()
                    .any(|side| !passable(point(x + side, y)) && !passable(point(x + 2 * side, y)))
                && [-1, 1]
                    .into_iter()
                    .any(|side| !passable(point(x, y + side)) && !passable(point(x, y + 2 * side)))
        }) {
        let horizontal = (1..=4)
            .all(|s| passable(point(dx * s / 4, 0)) && passable(point(dx, dy * (4 - s) / 4)));
        let vertical = (1..=4)
            .all(|s| passable(point(0, dy * s / 4)) && passable(point(dx * (4 - s) / 4, dy)));
        (horizontal != vertical).then_some(horizontal)
    } else {
        None
    };
    // A parked vehicle on the centre line can leave an entire lane
    // beside it clear. Check one continuous line along each leg so
    // scattered clear cells on opposite sides cannot suggest an exit.
    let turn = turn.filter(|&x_first| {
        [0, -1, 1].into_iter().any(|side| {
            let y = if x_first { side } else { dy + side };
            (1..=dx.abs()).all(|i| passable(point(i * dx.signum(), y)))
        }) && [0, -1, 1].into_iter().any(|side| {
            let x = if x_first { dx + side } else { side };
            (1..=dy.abs()).all(|j| passable(point(x, j * dy.signum())))
        })
    });
    let compact = if duplicates {
        connected(center, members.len(), |cell| clear(facts(anchor, cell)))
    } else {
        None
    };
    if turn.is_none() && compact.is_none() {
        return;
    }
    let across_x = turn.unwrap_or(dx.abs() > dy.abs());
    let axes = |(x, y): Cell| {
        let a = i32::from(x) * if dx < 0 { -1 } else { 1 };
        let b = i32::from(y) * if dy < 0 { -1 } else { 1 };
        if across_x { (a, b) } else { (b, a) }
    };
    if let Some(along_x) = turn
        && !duplicates
    {
        let (cx, cy) = axes(center);
        let (sx, sy) = axes(origin);
        let reach = super::spread_reach(sources.len());
        let mut rotated = Vec::new();
        for m in members {
            let (a, b) = axes(m.source_cell);
            // Do not turn a scattered selection into a wide parking order.
            if (a - sx).abs().max((b - sy).abs()) > reach {
                return;
            }
            let u = cx + sy - b;
            let v = cy + a - sx;
            let (x, y) = if along_x { (u, v) } else { (v, u) };
            let Ok(x) = i16::try_from(x * if dx < 0 { -1 } else { 1 }) else {
                return;
            };
            let Ok(y) = i16::try_from(y * if dy < 0 { -1 } else { 1 }) else {
                return;
            };
            if !clear(facts(m, (x, y))) {
                return;
            }
            rotated.push((x, y));
        }
        slots.copy_from_slice(&rotated);
        return;
    }
    let Some(mut places) = compact else {
        return;
    };
    let mut drivers: Vec<_> = (0..members.len()).collect();
    if turn.is_some() {
        // Fill a tight exit from the far end. Rank drivers by their
        // remaining distance along both legs, breaking ties on the inside.
        drivers.sort_unstable_by_key(|&i| {
            let (a, b) = axes(members[i].source_cell);
            (-a - b, -b, i)
        });
        places.sort_unstable_by_key(|&p| {
            let (a, b) = axes(p);
            (-b, a)
        });
    } else {
        drivers.sort_unstable_by_key(|&i| {
            let (a, b) = axes(members[i].source_cell);
            (-a, b, i)
        });
        places.sort_unstable_by_key(|&p| {
            let (a, b) = axes(p);
            (-a, b)
        });
    }
    if drivers
        .iter()
        .zip(&places)
        .all(|(&i, &p)| slots[i] == p || clear(facts(&members[i], p)))
    {
        for (i, p) in drivers.into_iter().zip(places) {
            slots[i] = p;
        }
    }
}
