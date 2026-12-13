//! Match the existing destination footprint to a three-lane bridge.
//! A front file parking near the ramp would block every file behind it.

use super::{Axis, Formation, Passage, Point, RADIUS, RUN_UP, corridor};
use crate::map::resolved_terrain::ResolvedTerrainGrid;

type Cell = (i16, i16);

impl Passage {
    /// Only the ordinary, shared ground click can exchange places. Return
    /// a permutation for the caller to validate against the individual drivers.
    pub fn landing_slots(
        terrain: &ResolvedTerrainGrid,
        origin: Point,
        goal: Point,
        sources: impl ExactSizeIterator<Item = Cell>,
        slots: &[Cell],
    ) -> Option<Vec<Cell>> {
        let n = sources.len();
        if n != slots.len() || n > (RADIUS as usize + 1).pow(2) {
            return None;
        }
        let axis = Axis::toward(origin, goal);
        let (depth, slide) = axis.project(goal);
        if depth <= i32::from(corridor::POSITIONING_RADIUS) || slide.abs() > RADIUS / 2 {
            return None;
        }
        // Only a bridge along the travel axis and on the incoming level
        // can determine the lane order. A road underneath is independent.
        let level = terrain.cell(origin.0, origin.1)?.level;
        let (line, side) = (1..depth.min(2 * RADIUS)).find_map(|i| {
            let (x, y) = axis.cell(i, slide * i / depth)?;
            let tile = terrain.cell(x, y)?;
            if tile.high_bridge_deck_level() != Some(level) {
                return None;
            }
            let bridge = tile.bridge_facts.anchor?;
            let direction = if axis.dx == 0 { 6 } else { 0 };
            (bridge.direction == direction).then(|| axis.project(bridge.anchor))
        })?;
        let source =
            |p: Cell| Some(axis.project((u16::try_from(p.0).ok()?, u16::try_from(p.1).ok()?)));
        let mut form = Formation::default();
        let mut drivers = Vec::with_capacity(n);
        for (i, p) in sources.enumerate() {
            let (a, b) = source(p)?;
            form.include(a, b);
            drivers.push((a, b, i));
        }
        let width = form.right - form.left + 1;
        let length = form.front - form.rear + 1;
        // The entire rectangle must fit in every member's peer scan.
        // Leave irregular groups, nearby ramps and alternate spans alone.
        if width < 4
            || length < 2
            || width * length != n as i32
            || width - 1 > RADIUS
            || length - 1 > RADIUS
            || line - form.front < RUN_UP
            || (form.left + form.right - 2 * side).abs() > RADIUS
            || (form.left - RUN_UP..=form.right + RUN_UP).any(|right| {
                (right - side).abs() > 2
                    && axis
                        .cell(line, right)
                        .and_then(|(x, y)| terrain.cell(x, y))
                        .is_some_and(|c| c.bridge_facts.anchor.is_some())
            })
        {
            return None;
        }
        let mut targets = Vec::with_capacity(n);
        for &slot in slots {
            let (a, b) = source(slot)?;
            if a <= line
                || terrain
                    .cell(slot.0 as u16, slot.1 as u16)?
                    .bridge_facts
                    .anchor
                    .is_some()
            {
                return None;
            }
            targets.push((b, -a, slot));
        }
        // Give each lane its own strip on the bank, then fill it from
        // the far end. Adjacent files can turn out without crossing.
        let mut order = Vec::with_capacity(n);
        for (a, b, i) in drivers {
            let row = Formation {
                left: form.left - b,
                right: form.right - b,
                ..form
            };
            let (lane, wave) = row.feed(side - 1 - b, 3);
            order.push((lane, wave, -a, i));
        }
        order.sort_unstable();
        targets.sort_unstable();
        let mut result = slots.to_vec();
        let mut start = 0;
        for lane in 0..3 {
            let count = order[start..].partition_point(|r| r.0 == lane);
            let end = start + count;
            targets[start..end].sort_unstable_by_key(|&(b, back, _)| (back, (b - side).abs(), b));
            for (driver, slot) in order[start..end].iter().zip(&targets[start..end]) {
                result[driver.3] = slot.2;
            }
            start = end;
        }
        Some(result)
    }
}
