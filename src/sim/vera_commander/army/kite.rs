//! Anti-aircraft units step back from slow enemy aircraft (`KiteAir=`).
//!
//! A slow flier that bombs the ground, such as a Kirov, kills the
//! anti-aircraft vehicles that stand and shoot as it passes over them. A
//! faster unit that outranges its bombs steps back out from under it and
//! goes on firing from its reach, as a player pulls back IFVs and Flak Tracks.

use super::{Orders, reach_cell, reach_of};
use crate::sim::vera_commander::army::{ArmyState, fighting_profile};
use crate::sim::vera_commander::model::{Kind, Profile, Profiles, distance_sq};
use crate::sim::vera_commander::view::View;
use crate::sim::world::Simulation;

/// Cells beyond a flier's reach on the ground that its bombs are counted
/// to hurt: a falling bomb drifts and its blast spreads.
pub(super) const KITE_MARGIN: i32 = 3;
/// Cells beyond that danger the unit steps back to, within its own reach.
pub(super) const KITE_STANDOFF: i32 = 2;

/// Where `unit` at `cell`, as `own`, steps back to from the fliers
/// `fliers` (their cells and types): out of the danger of each that it can
/// hit, that can hit it, that is slower and that it outranges, and still
/// within its reach of the nearest one. None: no such flier is that close.
pub(super) fn step_back(
    own: &Profile,
    cell: (u16, u16),
    fliers: &[((u16, u16), &Profile)],
) -> Option<(u16, u16)> {
    let mut nearest: Option<(i32, (u16, u16), i32)> = None;
    let (mut ax, mut ay) = (0i128, 0i128);
    let air_range = own.air_range;
    for &(at, flier) in fliers {
        let danger = flier.ground_range.saturating_add(KITE_MARGIN);
        if own.rate_vs(flier) <= 0
            || flier.rate_vs(own) <= 0
            || flier.speed >= own.speed
            || air_range <= danger
        {
            continue;
        }
        let d = distance_sq(cell, at);
        let danger_sq = i64::from(danger) * i64::from(danger);
        if i64::from(d) > danger_sq {
            continue;
        }
        // Away from each threatening flier, the nearer the stronger.
        let weight = i128::from(danger_sq - i64::from(d) + 1);
        ax += (i128::from(cell.0) - i128::from(at.0)) * weight;
        ay += (i128::from(cell.1) - i128::from(at.1)) * weight;
        if nearest.is_none_or(|(best, _, _)| d < best) {
            nearest = Some((d, at, danger));
        }
    }
    let (_, at, danger) = nearest?;
    let standoff = danger.saturating_add(KITE_STANDOFF).min(air_range - 1);
    // Right under it, any way out will do: towards cell (0, 0), or away
    // from it at the map's edge.
    if ax == 0 && ay == 0 {
        ax = if at.0 > 0 { -1 } else { 1 };
        ay = if at.1 > 0 { -1 } else { 1 };
    }
    // In 1024ths of a cell, so a short direction keeps its length.
    let (ax, ay) = (ax.saturating_mul(1024), ay.saturating_mul(1024));
    let length = isqrt128(ax.saturating_mul(ax).saturating_add(ay.saturating_mul(ay))).max(1);
    let scale = i128::from(standoff);
    let x = i128::from(at.0) + (ax * scale + length / 2 * ax.signum()) / length;
    let y = i128::from(at.1) + (ay * scale + length / 2 * ay.signum()) / length;
    Some((
        x.clamp(0, i128::from(u16::MAX)) as u16,
        y.clamp(0, i128::from(u16::MAX)) as u16,
    ))
}

/// The integer square root of `value`, rounded down.
fn isqrt128(value: i128) -> i128 {
    if value <= 0 {
        return 0;
    }
    let mut root = value;
    let mut next = (root + 1) / 2;
    while next < root {
        root = next;
        next = (root + value / root) / 2;
    }
    root
}

/// Each anti-aircraft unit of the army that a slow enemy flier it can hit
/// is about to bomb steps back ([`step_back`]) and holds there this think,
/// so no other order sends it back under the flier.
pub(super) fn kite_air(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    log: &mut Vec<String>,
) {
    let fliers: Vec<((u16, u16), &Profile)> = view
        .seen
        .iter()
        .filter_map(|enemy| {
            let profile = profiles.get(enemy.type_id)?;
            (profile.flies && !profile.airport_bound && profile.ground_range > 0)
                .then_some((enemy.cell, profile))
        })
        .collect();
    if fliers.is_empty() {
        return;
    }
    let mut stepped = 0;
    for unit in view.army() {
        if !matches!(unit.kind, Kind::Vehicle | Kind::Infantry)
            || unit.deployed
            || unit.deploy_transitioning
            || unit.docked
            || orders.held(unit.id)
        {
            continue;
        }
        let Some(own) = fighting_profile(profiles, unit) else {
            continue;
        };
        if !own.hits_air() || own.air_range <= KITE_MARGIN {
            continue;
        }
        let Some(to) = step_back(own, unit.cell, &fliers) else {
            continue;
        };
        // A cell by it that the unit gets to; none (water, a cliff, the
        // map's edge): it stands and fires as it did.
        let to = match reach_of(sim, profiles, unit) {
            Some(reach) => match reach_cell(sim, reach, to, 2) {
                Some(cell) => cell,
                None => continue,
            },
            None => to,
        };
        orders.move_to(state, &[unit], to);
        orders.hold(unit.id);
        stepped += 1;
    }
    if stepped > 0 {
        log.push(format!(
            "{stepped} anti-aircraft step back from slow fliers overhead"
        ));
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "kite_tests.rs"]
mod tests;
