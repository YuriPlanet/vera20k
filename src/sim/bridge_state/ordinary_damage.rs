//! Ordinary wooden57BAA0/57BCF0/57C2B0 and concrete57CCF0/57CF60/57D530
//! bridge damage, with sibling57DD50/57E2A0 and57E7A0/57ED00 propagation.
//! Cell writes, Recalc and live occupants are synchronous. Neither first
//! damage nor final collapse calls structural BlowUpBridge47DD70.
//! Native executable corpora: tools/spatial_oracle/bridge_ordinary_damage
//! and tools/spatial_oracle/shrapnel_damage/scalar.
use super::Axis;
pub use super::ordinary::OrdinaryBridgeHost;
use super::ordinary::{centered, member, north_south, offset};
pub use super::publication::CellCoord;
use super::ramp_repair::Family;

pub trait OrdinaryDamageHost: OrdinaryBridgeHost {
    fn notify_span(&mut self, first: CellCoord, end: CellCoord) -> Result<(), Self::Error>;

    /// Whether collapsing a bridge section also collapses any same-axis body
    /// run left detached between destroyed sections (`[General]
    /// CollapseDetachedBridges=`, default `true`).
    fn collapse_detached_spans(&self) -> bool {
        true
    }
}

/// Hard upper bound for `scan_span_direction` so malformed or looping
/// `SharedCellDummy` hosts cannot walk or allocate without bound.
const MAX_SPAN_SCAN_STEPS: usize = 1024;

pub fn damage<H: OrdinaryDamageHost>(
    host: &mut H,
    input: CellCoord,
    family: Family,
) -> Result<bool, H::Error> {
    let Some((point, ns)) = centered(host, input, family) else {
        return Ok(false);
    };
    root(host, point, ns, family)
}

fn group<H: OrdinaryBridgeHost>(host: &mut H, point: CellCoord, ns: bool) -> [H::Cell; 3] {
    let across = if ns { (0, 1) } else { (1, 0) };
    [
        host.lookup(point),
        host.lookup(offset(point, -across.0, -across.1)),
        host.lookup(offset(point, across.0, across.1)),
    ]
}

fn recalc_and_occupants<H: OrdinaryBridgeHost>(
    host: &mut H,
    cells: [H::Cell; 3],
    mode: u8,
) -> Result<(), H::Error> {
    for cell in cells {
        host.recalc(cell)?;
    }
    for cell in cells {
        host.occupants(cell, mode)?;
    }
    Ok(())
}

fn root<H: OrdinaryDamageHost>(
    host: &mut H,
    point: CellCoord,
    ns: bool,
    family: Family,
) -> Result<bool, H::Error> {
    let [center, negative, positive] = group(host, point, ns);
    let prior = host.overlay(center);
    let base = match family {
        Family::Low => 74,
        Family::High => 205,
    };
    let threshold = base + if ns { 6 } else { 15 };
    let end = base + if ns { 18 } else { 22 };
    let destroyed = base + if ns { 26 } else { 27 };
    let other_destroyed = base + if ns { 27 } else { 26 };
    let (next, before, after, collapsed) = if prior == end {
        (end + 1, ns, !ns, false)
    } else if prior == end + 2 {
        (end + 3, !ns, ns, false)
    } else if prior < threshold {
        (threshold, true, true, false)
    } else if prior < threshold + 3 {
        (destroyed, true, true, true)
    } else {
        return Ok(false);
    };
    // Both families' roots store both sides before center. The retained
    // identities survive propagation callbacks and their recursive damage.
    for cell in [negative, positive, center] {
        host.write_overlay(cell, next as u8);
    }
    if collapsed {
        for cell in [negative, positive, center] {
            host.radar(host.coord(cell));
        }
    }
    let along = if ns { (1, 0) } else { (0, 1) };
    if before {
        propagate(host, offset(point, -along.0, -along.1), ns, family)?;
    }
    if after {
        propagate(host, offset(point, along.0, along.1), ns, family)?;
    }
    let collapse_detached = host.collapse_detached_spans();
    let mut detached = Vec::new();
    if collapsed {
        //57C990/57C870 and57DC20/57DAF0 scan after sibling callbacks. Membership is
        // live; 575EE0 performs every cell lookup and raises event31 on Tags.
        // Record any standing body run bounded by `destroyed` on both ends
        // during the same walk so single-gap collapses emit zero extra lookups.
        let (first, mut neg_detached) = scan_span_direction(
            host,
            point,
            -along.0,
            -along.1,
            ns,
            family,
            end,
            destroyed,
            other_destroyed,
            collapse_detached,
        );
        let (last, mut pos_detached) = scan_span_direction(
            host,
            point,
            along.0,
            along.1,
            ns,
            family,
            end,
            destroyed,
            other_destroyed,
            collapse_detached,
        );
        detached.append(&mut neg_detached);
        detached.append(&mut pos_detached);
        host.notify_span(first, last)?;
    }
    host.redraw(center);
    // Wooden57C24D/57C80D and concrete NS use the final-collapse byte.
    // Concrete EW always passes1, including first damage. Both native corpora
    // execute these distinct caller modes; family names do not imply height.
    recalc_and_occupants(
        host,
        [center, negative, positive],
        u8::from((family == Family::High && !ns) || collapsed),
    )?;
    if collapsed {
        let mut min_x = i32::from(point.0);
        let mut max_x = i32::from(point.0);
        let mut min_y = i32::from(point.1);
        let mut max_y = i32::from(point.1);
        if collapse_detached && !detached.is_empty() {
            let mut collapsed_groups = Vec::with_capacity(detached.len());
            for span_point in detached {
                let cells = group(host, span_point, ns);
                let ov = host.overlay(cells[0]);
                // Re-validate after synchronous `notify_span` / `recalc_and_occupants`
                // callbacks in case triggers or chain reactions altered this cell.
                if !member(ov, family)
                    || ov == destroyed
                    || ov == other_destroyed
                    || (end..end + 4).contains(&ov)
                    || north_south(ov, family) != ns
                {
                    continue;
                }
                for cell in [cells[1], cells[2], cells[0]] {
                    host.write_overlay(cell, destroyed as u8);
                    host.radar(host.coord(cell));
                }
                host.redraw(cells[0]);
                min_x = min_x.min(i32::from(span_point.0));
                max_x = max_x.max(i32::from(span_point.0));
                min_y = min_y.min(i32::from(span_point.1));
                max_y = max_y.max(i32::from(span_point.1));
                collapsed_groups.push(cells);
            }
            for &cells in &collapsed_groups {
                for cell in cells {
                    host.recalc(cell)?;
                }
            }
            for cells in collapsed_groups {
                for cell in cells {
                    host.occupants(cell, 1)?;
                }
            }
        }
        host.connectivity()?;
        host.rebuild_rectangle([
            min_x - 1,
            min_y - 1,
            (max_x - min_x) + 3,
            (max_y - min_y) + 3,
        ])?;
    }
    Ok(collapsed)
}

/// Walk along `(dx, dy)` from `start` (just collapsed to `destroyed`) until
/// leaving `member(_, family)`, returning the last in-family endpoint and any
/// standing same-axis body cells bounded on both ends by `destroyed` (floating
/// bridge segments detached from both banks).
#[allow(
    clippy::too_many_arguments,
    reason = "internal span walk shares root's already-computed bridge constants"
)]
fn scan_span_direction<H: OrdinaryBridgeHost>(
    host: &mut H,
    start: CellCoord,
    dx: i16,
    dy: i16,
    ns: bool,
    family: Family,
    end: i32,
    destroyed: i32,
    other_destroyed: i32,
    collect_detached: bool,
) -> (CellCoord, Vec<CellCoord>) {
    let mut point = start;
    let mut detached = Vec::new();
    let mut run = Vec::new();
    let mut run_anchored = false;
    for _ in 0..MAX_SPAN_SCAN_STEPS {
        let next = offset(point, dx, dy);
        let cell = host.lookup(next);
        let overlay = host.overlay(cell);
        if !member(overlay, family) {
            return (point, detached);
        }
        if collect_detached {
            if overlay == destroyed || overlay == other_destroyed {
                if !run_anchored {
                    detached.extend(run.drain(..));
                } else {
                    run.clear();
                    run_anchored = false;
                }
            } else if (end..end + 4).contains(&overlay) || north_south(overlay, family) != ns {
                run_anchored = true;
                run.clear();
            } else if !run_anchored {
                run.push(next);
            }
        }
        point = next;
    }
    (point, detached)
}

fn propagate<H: OrdinaryBridgeHost>(
    host: &mut H,
    point: CellCoord,
    ns: bool,
    family: Family,
) -> Result<(), H::Error> {
    let selected = host.lookup(point);
    if !member(host.overlay(selected), family) {
        return Ok(());
    }
    let [center, negative, positive] = group(host, point, ns);
    //57B870/57CAB0 read east then west;57B990/57CBE0 north then south. Keep lookup
    // order even for a shared dummy. The center is reread after both probes.
    let step = if ns { (1, 0) } else { (0, -1) };
    let first = host.lookup(offset(point, step.0, step.1));
    let first = host.overlay(first);
    let second = host.lookup(offset(point, -step.0, -step.1));
    let second = host.overlay(second);
    let family_base = match family {
        Family::Low => 74,
        Family::High => 205,
    };
    let base = family_base + if ns { 0 } else { 9 };
    let end = family_base + if ns { 18 } else { 22 };
    let destroyed = family_base + if ns { 26 } else { 27 };
    let mut index = 0;
    if [base + 4, base + 6, base + 8, end + 1].contains(&first) {
        index |= 1;
    } else if [base + 7, destroyed].contains(&first) {
        index |= 2;
    }
    if [base + 5, base + 6, base + 7, end + 3].contains(&second) {
        index |= 4;
    } else if [base + 8, destroyed].contains(&second) {
        index |= 8;
    }
    if index == 0 {
        return Ok(());
    }
    let prior = host.overlay(center);
    let next = if prior < end {
        let Some(next) = crate::sim::bridge_specs::pick_destruction_overlay(
            index,
            if ns { Axis::NS } else { Axis::EW },
            family == Family::High,
        ) else {
            return Ok(());
        };
        if i32::from(next) == prior {
            return Ok(());
        }
        next
    } else if prior == end || prior == end + 2 {
        (prior + 1) as u8
    } else {
        return Ok(());
    };
    for cell in [center, negative, positive] {
        host.write_overlay(cell, next);
    }
    host.redraw(center);
    let collapsed = i32::from(next) == destroyed;
    if collapsed {
        let across = if ns { (0, 1) } else { (1, 0) };
        for coord in [
            point,
            offset(point, across.0, across.1),
            offset(point, -across.0, -across.1),
        ] {
            host.radar(coord);
        }
    }
    recalc_and_occupants(host, [center, negative, positive], u8::from(collapsed))
}

#[cfg(all(test, tests_sim_bridge))]
#[path = "ordinary_damage_tests.rs"]
mod tests;
