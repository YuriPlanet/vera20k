//! Building-placement base area outline.
//!
//! Production owns provider eligibility and adjacency. This frame-local view
//! turns the resulting legal foundation origins into exposed cell edges and
//! lowers them to ordinary ground strokes; it never feeds back into simulation.

use super::planning_lines::{emit_solid_segment, project};
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::target_lines::TacticalViewport;
use crate::app::types::BuildingPlacementTarget;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::render::native_surface_format::interpolate_rgb8;
use crate::render::palette_light::house_color_rgb;
use crate::render::surface_line::SurfaceStroke;
use crate::rules::house_colors::NO_REMAP;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::util::lepton::{LEPTONS_PER_CELL_I32, ground_height_leptons};

/// The perimeter of the selected building's base-proximity area. Terrain and
/// occupancy still get their answers from the ordinary green/red PLACE cells.
pub(super) fn build(
    input: &MatchInputState,
    sim_runtime: &SimHost,
    match_presentation: &mut crate::app::presentation::state::MatchPresentationState,
    rules: Option<&RuleSet>,
    enabled: bool,
    view: TacticalViewport,
) -> Vec<SurfaceStroke> {
    let mut out = Vec::new();
    let active = active_building_target(input);
    if !perimeter_visible(enabled, active.is_some()) {
        return out;
    }
    let (Some(target), Some(rules), Some(runtime)) = (active, rules, sim_runtime.presentation())
    else {
        return out;
    };
    let Some(obj) = rules.object(target.type_id()) else {
        return out;
    };
    let owner = target.owner();
    let sim = &runtime.simulation;
    // The world copy beside a lent tick has no entities. Its retained frame
    // owns the provider cells for the local player, matching the buildings
    // this draw shows, so the outline does not blink out during those frames.
    let Some(frame) = match_presentation.frame(sim_runtime) else {
        return out;
    };
    let perimeter = house_perimeter_rgb(
        match_presentation.house_color_map(),
        sim.interner(),
        &rules.house_color_ramps,
        owner,
    );
    let (map_width, map_height) = sim
        .resolved_terrain()
        .map_or((0, 0), |terrain| (terrain.width(), terrain.height()));
    let geometry = match_presentation.build_perimeter_geometry_with_providers(
        obj,
        frame.build_area_providers(owner),
        map_width,
        map_height,
    );
    let projected = project_vertices(geometry.vertices, sim.resolved_terrain(), view);
    let outline = interpolate_rgb8(perimeter, [0; 3], 224);
    // One dark pass keeps the house-coloured line readable over bright terrain.
    for &edge in geometry.edges {
        let (Some(&from), Some(&to)) = (projected.get(edge.from), projected.get(edge.to)) else {
            continue;
        };
        emit_solid_segment(&mut out, from, to, outline, 3, view);
    }
    for &edge in geometry.edges {
        let (Some(&from), Some(&to)) = (projected.get(edge.from), projected.get(edge.to)) else {
            continue;
        };
        emit_solid_segment(&mut out, from, to, perimeter, 1, view);
    }
    out
}

fn perimeter_visible(enabled: bool, placing: bool) -> bool {
    enabled && placing
}

/// The local player's selected house colour, with the same NO_REMAP fallback
/// the other tactical owner lines use.
fn house_perimeter_rgb(
    colors: &crate::map::houses::HouseColorMap,
    interner: &crate::sim::intern::StringInterner,
    ramps: &crate::rules::house_colors::HouseColorRamps,
    owner: crate::sim::intern::InternedId,
) -> [u8; 3] {
    let index = interner
        .try_resolve(owner)
        .and_then(|name| colors.get(name).copied())
        .unwrap_or(NO_REMAP);
    house_color_rgb(ramps, index)
}

/// Product expiry leaves an orphan type in the input machine, but it is no
/// longer an armed placement and must not leave a stale base outline behind.
fn active_building_target(input: &MatchInputState) -> Option<&BuildingPlacementTarget> {
    let target = input.building_placement_view().current?;
    input.building_placement_issuer().map(|_| target)
}

fn project_vertices(
    vertices: &[[i32; 2]],
    terrain: Option<&ResolvedTerrainGrid>,
    view: TacticalViewport,
) -> Vec<[i32; 2]> {
    vertices
        .iter()
        .map(|&point| project_grid_vertex(point, terrain, view))
        .collect()
}

fn project_grid_vertex(
    point: [i32; 2],
    terrain: Option<&ResolvedTerrainGrid>,
    view: TacticalViewport,
) -> [i32; 2] {
    project(
        DriveCoord {
            x: point[0] * LEPTONS_PER_CELL_I32,
            y: point[1] * LEPTONS_PER_CELL_I32,
            z: ground_vertex_z(point, terrain),
        },
        view,
    )
}

/// A grid vertex belongs to the north-west cell's bottom-right corner. Every
/// adjoining edge therefore reads one height, including that cell's ramp. At
/// the north/west map edge, fall back clockwise through the other landowners.
fn ground_vertex_z(point: [i32; 2], terrain: Option<&ResolvedTerrainGrid>) -> i32 {
    let Some(terrain) = terrain else {
        return 0;
    };
    let world = point.map(|value| value * LEPTONS_PER_CELL_I32);
    for (cell, sample) in [
        ((point[0] - 1, point[1] - 1), [world[0] - 1, world[1] - 1]),
        ((point[0], point[1] - 1), [world[0], world[1] - 1]),
        ((point[0] - 1, point[1]), [world[0] - 1, world[1]]),
        ((point[0], point[1]), world),
    ] {
        let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
            continue;
        };
        if let Some((level, slope)) = terrain.ground_fields_at(rx, ry)
            && let Ok(height) = ground_height_leptons(level, slope, sample[0], sample[1])
        {
            return height;
        }
    }
    0
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

    #[test]
    fn shared_vertices_use_one_ramp_corner_height() {
        let terrain = crate::map::resolved_terrain::test_grid(3, 3, |rx, ry| {
            let mut cell = crate::map::resolved_terrain::test_flat_cell(rx, ry);
            if (rx, ry) == (0, 0) {
                cell.level = 2;
                cell.slope_type = 1;
            } else if (rx, ry) == (1, 0) {
                cell.level = 7;
            }
            cell
        });
        let view = TacticalViewport {
            camera: [0, 0],
            clip: [0, 0, 10_000, 10_000],
        };
        let shared = [1, 1];
        let expected_z = ground_height_leptons(2, 1, 255, 255).unwrap();
        assert_eq!(
            ground_vertex_z(shared, Some(&terrain)),
            expected_z,
            "the north-west cell's actual ramp corner owns the shared vertex"
        );
        let projected = project_vertices(&[shared], Some(&terrain), view);
        assert_eq!(
            projected,
            [project(
                DriveCoord {
                    x: LEPTONS_PER_CELL_I32,
                    y: LEPTONS_PER_CELL_I32,
                    z: expected_z,
                },
                view,
            )]
        );
    }

    #[test]
    fn perimeter_tick_controls_when_the_outline_draws() {
        for enabled in [false, true] {
            assert!(!perimeter_visible(enabled, false));
            assert_eq!(perimeter_visible(enabled, true), enabled);
        }
    }

    #[test]
    fn perimeter_uses_the_players_house_color() {
        use crate::map::houses::HouseColorMap;
        use crate::rules::color_scheme::ColorSchemeEntry;
        use crate::rules::house_colors::{HouseColorIndex, HouseColorRamps};

        let mut interner = crate::sim::intern::StringInterner::new();
        let owner = interner.intern("Americans");
        let ramps = HouseColorRamps::from_schemes(&[
            ColorSchemeEntry {
                name: "Red".to_owned(),
                hsv: [0, 255, 255],
            },
            ColorSchemeEntry {
                name: "Blue".to_owned(),
                hsv: [170, 255, 255],
            },
        ]);
        let mut colors = HouseColorMap::default();
        colors.insert("Americans".to_owned(), HouseColorIndex(1));
        assert_eq!(
            house_perimeter_rgb(&colors, &interner, &ramps, owner),
            house_color_rgb(&ramps, HouseColorIndex(1))
        );
        assert_eq!(
            house_perimeter_rgb(&HouseColorMap::default(), &interner, &ramps, owner),
            house_color_rgb(&ramps, NO_REMAP)
        );
    }

    #[test]
    fn only_a_live_armed_building_product_owns_the_outline() {
        let mut interner = crate::sim::intern::StringInterner::new();
        let owner = interner.intern("Americans");
        let mut input = MatchInputState::new(Default::default());
        assert!(active_building_target(&input).is_none());
        assert!(input.begin_building_placement("GAPOWR", 7, owner));
        assert_eq!(
            active_building_target(&input).map(BuildingPlacementTarget::type_id),
            Some("GAPOWR")
        );
        input.building_placement_pointer_expired(7);
        assert!(active_building_target(&input).is_none());
        assert!(input.clear_building_placement());
        assert!(input.begin_building_placement("GAPOWR", 8, owner));
        assert!(input.clear_building_placement());
        assert!(active_building_target(&input).is_none());
    }
}
