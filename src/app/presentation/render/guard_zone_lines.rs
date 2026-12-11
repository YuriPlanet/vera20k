//! VERA guard zone (`app::input::guard_zone`): ground guard, air patrol, and
//! support building zone circles lowered to world-surface strokes on the ground
//! pass.

use super::planning_lines::{emit_solid_segment, project};
use crate::app::input::guard_zone::GuardRingKind;
use crate::app::presentation::world::PresentationMatch;
use crate::app::presentation::target_lines::TacticalViewport;
use crate::render::surface_line::SurfaceStroke;

/// Ground guard zone (green), air patrol zone (sky blue), support building
/// zone (amber gold), and a refused click preview (red).
const GROUND_GUARD_RGB: [u8; 3] = [76, 224, 130];
const AIR_PATROL_RGB: [u8; 3] = [82, 196, 255];
const SUPPORT_GUARD_RGB: [u8; 3] = [255, 196, 56];
const REFUSED_RGB: [u8; 3] = [255, 64, 51];

/// Guard zone circles as closed one-pixel solid strokes on the ground pass
/// (drawn over terrain and covered by buildings and units).
pub(super) fn build_rings(match_state: PresentationMatch<'_>, view: TacticalViewport) -> Vec<SurfaceStroke> {
    let mut out = Vec::new();
    let frame = match_state
        .match_presentation
        .frame(&match_state.sim_runtime);
    let is_selected = |id| {
        frame
            .as_deref()
            .and_then(|frame| frame.object(id))
            .is_some_and(|entity| entity.selection.is_selected())
    };
    for ring in crate::app::input::guard_zone::marks(
        &match_state.input,
        &match_state.sim_runtime,
        is_selected,
    ) {
        let rgb = if ring.refused {
            REFUSED_RGB
        } else {
            match ring.kind {
                GuardRingKind::Ground => GROUND_GUARD_RGB,
                GuardRingKind::Air => AIR_PATROL_RGB,
                GuardRingKind::Support => SUPPORT_GUARD_RGB,
            }
        };
        let points: Vec<[i32; 2]> = ring
            .points
            .iter()
            .map(|&coord| project(coord, view))
            .collect();
        for (index, &from) in points.iter().enumerate() {
            let to = points[(index + 1) % points.len()];
            emit_solid_segment(&mut out, from, to, rgb, 1, view);
        }
    }
    out
}
