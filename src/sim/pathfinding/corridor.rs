//! Partial refinement of the zone route. A long trip needs only the next
//! queue of directions. Keep untried edges at the corridor boundary on
//! the A* heap so a local obstacle can open the search without a restart.

use super::{AStarNode, HierarchyGate, LayeredPathStep, chop_sum_f32};

/// Favor a straight approach through a queue. On a short positioning
/// request the unit may need to turn immediately to take its assigned slot.
pub(super) const POSITIONING_RADIUS: u16 = 8;
pub(super) const TURN_COST: f32 = 1.0 / 16.0;

#[inline]
pub(super) fn distance(a: (u16, u16), b: (u16, u16)) -> u16 {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1))
}

pub(super) struct Refinement<'a> {
    gate: HierarchyGate<'a>,
    goal: (u16, u16),
    window: u16,
    threshold: u16,
}

impl<'a> Refinement<'a> {
    pub(super) fn new(
        gate: HierarchyGate<'a>,
        start: (u16, u16),
        goal: (u16, u16),
        window: u16,
    ) -> Option<Self> {
        let trip = distance(start, goal);
        (window > 0 && trip > window.saturating_mul(2)).then(|| Self {
            gate,
            goal,
            window,
            threshold: trip - window,
        })
    }

    /// Stop only once the route has made a window of progress and is back
    /// on the coarse route. A blocker exemption or a deck cell alone cannot
    /// certify the next stretch.
    #[inline]
    pub(super) fn reached(&self, node: &AStarNode) -> bool {
        !node.on_bridge
            && node.deferred == 0
            && distance((node.x, node.y), self.goal) <= self.threshold
            && self
                .gate
                .marked_level0
                .contains(&self.gate.level0_zones.zone_at(node.x, node.y))
    }

    /// A detour may run backwards for a whole queue before turning
    /// towards the goal. In that case plan the complete trip, so a partial
    /// result cannot keep sending the unit back into the same dead end.
    pub(super) fn advances(&self, path: &[LayeredPathStep]) -> bool {
        path.get(usize::from(self.window)).is_none_or(|step| {
            distance((step.rx, step.ry), self.goal) < self.threshold + self.window
        })
    }
}

/// All eight ordinary steps have the same base cost. Weight Chebyshev
/// distance by 9/8 to favor progress on long stretches of equal-cost
/// choices. Only the heap priority changes, never the paid cost.
#[inline]
pub(super) fn priority(g: f32, cell: (u16, u16), goal: (u16, u16), via: Option<u32>) -> f32 {
    let direct = distance(cell, goal);
    let priority = chop_sum_f32(g, f32::from(direct) * 1.125);
    // Keep the normal tiebreaks and add the extra distance of the lane
    // approach only to the heap priority.
    match via {
        Some(estimate) => priority + estimate.saturating_sub(u32::from(direct)) as f32 * 1.125,
        None => priority,
    }
}

/// Give the corridor two ordinary steps of leeway before looking outside
/// it. A costly blocker can thus release a detour even if the corridor
/// still has a route. Reusing the parent preserves its layer and height.
#[inline]
pub(super) fn boundary(parent: AStarNode, directions: u8) -> AStarNode {
    AStarNode {
        f_cost: chop_sum_f32(parent.f_cost, 2.0),
        deferred: directions,
        ..parent
    }
}
