//! Kratos `BuildingRange` placement range geometry and strokes.
//!
//! `Hooks/MapExtHook.cpp` hooks `TacticalClass_Draw_Placement_Recheck`
//! (`0x6D5116`) between the stock PLACE cells (`0x6D5030`) and the Phobos
//! placement ghost (`0x6D528A`). This module is the frame-local lowering;
//! nothing here feeds back into simulation.

use super::planning_lines::{emit_solid_segment, project};
use crate::app::presentation::target_lines::TacticalViewport;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::terrain;
use crate::render::native_surface_format::RGB565;
use crate::render::surface_line::{StoreGate, SurfaceStroke, clip_line};
use crate::rules::kratos_building_range::{BuildingRangeMode, KratosBuildingRangeData};
use crate::sim::components::DriveCoord;
use crate::sim::production::BuildingPlacementPreview;
use crate::util::lepton::{flat_ground_height_leptons, ground_height_leptons};

/// Static `Surface::Pattern` (`0x84310C`): one lit pixel, one blank pixel.
const KRATOS_DASH_PATTERN: [u8; 16] = [1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0];

/// The four signed `CellStruct` corners Kratos derives from
/// `Display_ZoneCell + Display_ZoneOffset`, `GetFoundationWidth()`,
/// `GetFoundationHeight(false)` and `Adjacent + 1`. Each short cast wraps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RangeCells {
    n: (i16, i16),
    e: (i16, i16),
    s: (i16, i16),
    w: (i16, i16),
}

fn range_cells(preview: &BuildingPlacementPreview, adjacent: i32) -> RangeCells {
    let center_x = i32::from(preview.rx as i16);
    let center_y = i32::from(preview.ry as i16);
    let width = i32::from(preview.width as i16);
    let height = i32::from(preview.height as i16);
    let adjust = adjacent.wrapping_add(1);
    let corner = |x: i32, y: i32| (x as i16, y as i16);
    RangeCells {
        n: corner(center_x.wrapping_sub(adjust), center_y.wrapping_sub(adjust)),
        e: corner(
            center_x
                .wrapping_add(adjust)
                .wrapping_add(width)
                .wrapping_sub(1),
            center_y.wrapping_sub(adjust),
        ),
        s: corner(
            center_x
                .wrapping_add(adjust)
                .wrapping_add(width)
                .wrapping_sub(1),
            center_y
                .wrapping_add(adjust)
                .wrapping_add(height)
                .wrapping_sub(1),
        ),
        w: corner(
            center_x.wrapping_sub(adjust),
            center_y
                .wrapping_add(adjust)
                .wrapping_add(height)
                .wrapping_sub(1),
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VisibleCell {
    x: u16,
    y: u16,
    level: u8,
    slope: u8,
}

fn cell_ground_height(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
    center_x: i32,
    center_y: i32,
) -> i32 {
    let Some(terrain) = terrain else {
        return 0;
    };
    let (Ok(x), Ok(y)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return 0;
    };
    let Some((level, slope)) = terrain.ground_fields_at(x, y) else {
        return 0;
    };
    ground_height_leptons(level, slope, center_x, center_y)
        .unwrap_or_else(|_| flat_ground_height_leptons(level))
}

/// `CellClass::Cell2Coord` is the cell centre at Z=0; an existing cell swaps
/// in `GetCenterCoords()` (centre and ground height). Kratos then applies the
/// line corner's ±128 lepton offset and projects with `ToClientPos`.
fn line_vertex(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
    dx: i32,
    dy: i32,
) -> DriveCoord {
    let center_x = i32::from(cell.0).wrapping_mul(256).wrapping_add(128);
    let center_y = i32::from(cell.1).wrapping_mul(256).wrapping_add(128);
    let z = cell_ground_height(terrain, cell, center_x, center_y);
    DriveCoord {
        x: center_x.wrapping_add(dx),
        y: center_y.wrapping_add(dy),
        z,
    }
}

/// Projected north, east, south and west corners in native draw order.
fn line_vertices(
    preview: &BuildingPlacementPreview,
    adjacent: i32,
    terrain: Option<&ResolvedTerrainGrid>,
) -> [DriveCoord; 4] {
    let range = range_cells(preview, adjacent);
    [
        line_vertex(terrain, range.n, -128, -128),
        line_vertex(terrain, range.e, 128, -128),
        line_vertex(terrain, range.s, 128, 128),
        line_vertex(terrain, range.w, -128, 128),
    ]
}

/// Valid cells in the range whose `Cell2Coord` Z=0 projection lies in the
/// tactical view rectangle, in row-major order. Kratos inserts pointers into
/// a `std::set`; allocation order matches this scan order for retail map
/// cells.
fn visible_cells(
    preview: &BuildingPlacementPreview,
    adjacent: i32,
    terrain: &ResolvedTerrainGrid,
    view: TacticalViewport,
) -> Vec<VisibleCell> {
    let range = range_cells(preview, adjacent);
    let map_w = i32::from(terrain.width());
    let map_h = i32::from(terrain.height());
    if map_w == 0 || map_h == 0 {
        return Vec::new();
    }
    let min_x = i32::from(range.n.0).max(0);
    let max_x = i32::from(range.e.0).min(map_w - 1);
    let min_y = i32::from(range.n.1).max(0);
    let max_y = i32::from(range.w.1).min(map_h - 1);
    if min_x > max_x || min_y > max_y {
        return Vec::new();
    }
    let min_vx = i64::from(view.clip[0]);
    let max_vx = min_vx + i64::from(view.clip[2]);
    let min_vy = i64::from(view.clip[1]);
    let max_vy = min_vy + i64::from(view.clip[3]);
    let mut out = Vec::new();
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let (ux, uy) = (x as u16, y as u16);
            let Some((level, slope)) = terrain.ground_fields_at(ux, uy) else {
                continue;
            };
            let point = project(DriveCoord::cell(ux, uy, 0), view);
            let px = i64::from(point[0]);
            let py = i64::from(point[1]);
            if px >= min_vx && px <= max_vx && py >= min_vy && py <= max_vy {
                out.push(VisibleCell {
                    x: ux,
                    y: uy,
                    level,
                    slope,
                });
            }
        }
    }
    out
}

/// CELL mode's four diamond vertices around `GetCoordsWithBridge()`; only
/// flat cells (`SlopeIndex == 0`) reach here.
fn cell_diamond(cell: VisibleCell, terrain: &ResolvedTerrainGrid) -> [DriveCoord; 4] {
    let deck = terrain
        .cell(cell.x, cell.y)
        .and_then(|resolved| resolved.bridge_deck_level_if_any().or(Some(resolved.level)))
        .unwrap_or(cell.level);
    let center = DriveCoord::cell(cell.x, cell.y, flat_ground_height_leptons(deck));
    let corner = |dx: i32, dy: i32| DriveCoord {
        x: center.x.wrapping_add(dx),
        y: center.y.wrapping_add(dy),
        z: center.z,
    };
    [
        corner(-128, -128),
        corner(128, -128),
        corner(128, 128),
        corner(-128, 128),
    ]
}

fn emit_kratos_line(
    out: &mut Vec<SurfaceStroke>,
    from: [i32; 2],
    to: [i32; 2],
    data: &KratosBuildingRangeData,
    view: TacticalViewport,
) {
    if data.dashed {
        let mut start = from;
        let mut end = to;
        if clip_line(&mut start, &mut end, view.clip) {
            let word = RGB565.pack_rgb8(data.color);
            out.push(SurfaceStroke::patterned(
                start,
                end,
                &KRATOS_DASH_PATTERN,
                0,
                word,
                StoreGate::All,
                view.camera,
            ));
        }
    } else {
        emit_solid_segment(out, from, to, data.color, 1, view);
    }
}

/// LINE and CELL strokes for this frame. SHP mode returns no strokes; callers
/// draw its sprites through [`shp_draws`].
pub(super) fn build_strokes(
    preview: &BuildingPlacementPreview,
    adjacent: i32,
    data: &KratosBuildingRangeData,
    terrain: Option<&ResolvedTerrainGrid>,
    view: TacticalViewport,
) -> Vec<SurfaceStroke> {
    let mut out = Vec::new();
    match data.mode {
        BuildingRangeMode::Line => {
            let vertices = line_vertices(preview, adjacent, terrain);
            let points = vertices.map(|vertex| project(vertex, view));
            for (from, to) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
                emit_kratos_line(&mut out, points[from], points[to], data, view);
            }
        }
        BuildingRangeMode::Cell => {
            let Some(terrain) = terrain else {
                return out;
            };
            for cell in visible_cells(preview, adjacent, terrain, view) {
                if cell.slope != 0 {
                    continue;
                }
                let corners = cell_diamond(cell, terrain).map(|vertex| project(vertex, view));
                for (from, to) in [(0, 1), (1, 2), (2, 3), (3, 0)] {
                    emit_kratos_line(&mut out, corners[from], corners[to], data, view);
                }
            }
        }
        BuildingRangeMode::Shp | BuildingRangeMode::None => {}
    }
    out
}

/// One centered SHP cell draw (`ZeroFrameIndex + SlopeIndex + 2`) at the
/// `iso_to_screen + (30, -1)` cell anchor matching native `DrawSHP`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ShpDraw {
    pub frame: i32,
    pub point: (f32, f32),
}

pub(super) fn shp_draws(
    preview: &BuildingPlacementPreview,
    adjacent: i32,
    data: &KratosBuildingRangeData,
    terrain: Option<&ResolvedTerrainGrid>,
    view: TacticalViewport,
) -> Vec<ShpDraw> {
    if data.mode != BuildingRangeMode::Shp || data.shp_file().is_none() {
        return Vec::new();
    }
    let Some(terrain) = terrain else {
        return Vec::new();
    };
    visible_cells(preview, adjacent, terrain, view)
        .into_iter()
        .map(|cell| {
            let (sx, sy) = terrain::iso_to_screen(cell.x, cell.y, cell.level);
            ShpDraw {
                frame: data
                    .zero_frame_index
                    .wrapping_add(i32::from(cell.slope))
                    .wrapping_add(2),
                point: (sx + 30.0, sy - 1.0),
            }
        })
        .collect()
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::{test_flat_cell, test_grid};

    fn preview(rx: u16, ry: u16, width: u16, height: u16) -> BuildingPlacementPreview {
        BuildingPlacementPreview {
            rx,
            ry,
            width,
            height,
            valid: true,
            in_build_area: true,
            foundation_visible: true,
            reason: None,
            cells: Vec::new(),
            wall_autofill_cells: Vec::new(),
        }
    }

    fn view() -> TacticalViewport {
        TacticalViewport {
            camera: [-3000, -1000],
            clip: [0, 0, 10_000, 10_000],
        }
    }

    fn data(mode: BuildingRangeMode) -> KratosBuildingRangeData {
        KratosBuildingRangeData {
            mode,
            ..Default::default()
        }
    }

    #[test]
    fn range_corners_follow_foundation_and_adjacent() {
        let ranges = range_cells(&preview(10, 20, 2, 3), 3);
        assert_eq!(ranges.n, (6, 16));
        assert_eq!(ranges.e, (15, 16));
        assert_eq!(ranges.s, (15, 26));
        assert_eq!(ranges.w, (6, 26));
        // Short casts wrap like Kratos' CellStruct corners.
        let wrapped = range_cells(&preview(0, 0, 2, 2), 1);
        assert_eq!(wrapped.n, (-2, -2));
        assert_eq!(wrapped.e, (3, -2));
    }

    #[test]
    fn line_mode_projects_all_four_edges_and_uses_corner_ground_height() {
        let terrain = test_grid(24, 24, |rx, ry| {
            let mut cell = test_flat_cell(rx, ry);
            if (rx, ry) == (6, 16) {
                cell.level = 2;
            }
            cell
        });
        let p = preview(10, 20, 2, 3);
        let vertices = line_vertices(&p, 3, Some(&terrain));
        // N/E/S/W corners surround the rectangular range; nCell gets height 2.
        assert_eq!((vertices[0].x, vertices[0].y), (6 * 256, 16 * 256));
        assert_eq!(vertices[0].z, flat_ground_height_leptons(2));
        assert_eq!((vertices[1].x, vertices[1].y), (16 * 256, 16 * 256));
        assert_eq!((vertices[2].x, vertices[2].y), (16 * 256, 27 * 256));
        assert_eq!((vertices[3].x, vertices[3].y), (6 * 256, 27 * 256));
        assert_eq!(vertices[1].z, 0);
        let strokes = build_strokes(
            &p,
            3,
            &data(BuildingRangeMode::Line),
            Some(&terrain),
            view(),
        );
        assert_eq!(
            strokes.len(),
            4,
            "dashed line still yields one stroke per edge"
        );
    }

    #[test]
    fn cell_mode_skips_sloped_cells_and_uses_bridge_deck() {
        let terrain = test_grid(6, 6, |rx, ry| {
            let mut cell = test_flat_cell(rx, ry);
            if (rx, ry) == (2, 2) {
                cell.slope_type = 1;
            } else if (rx, ry) == (1, 2) {
                cell.level = 3;
            } else if (rx, ry) == (3, 2) {
                cell.level = 3;
                cell.has_bridge_deck = true;
                cell.bridge_deck_level = 7;
            }
            cell
        });
        let p = preview(2, 2, 1, 1);
        let visible = visible_cells(&p, 0, &terrain, view());
        assert_eq!(visible.len(), 9);
        let strokes = build_strokes(
            &p,
            0,
            &data(BuildingRangeMode::Cell),
            Some(&terrain),
            view(),
        );
        assert_eq!(strokes.len(), 8 * 4, "sloped cell is skipped");
        let flat = visible
            .iter()
            .copied()
            .find(|cell| (cell.x, cell.y) == (1, 2))
            .unwrap();
        let diamond = cell_diamond(flat, &terrain);
        assert_eq!(
            diamond[0].z,
            flat_ground_height_leptons(3),
            "plain flat cell height comes from its level"
        );
        let bridged = visible
            .iter()
            .copied()
            .find(|cell| (cell.x, cell.y) == (3, 2))
            .unwrap();
        let diamond = cell_diamond(bridged, &terrain);
        assert_eq!(
            diamond[0].z,
            flat_ground_height_leptons(7),
            "bridge deck height replaces the ground level"
        );
    }

    #[test]
    fn cells_outside_the_tactical_clip_are_not_visited() {
        let terrain = test_grid(8, 8, test_flat_cell);
        let p = preview(4, 4, 1, 1);
        let screen = project(
            DriveCoord::cell(4, 4, 0),
            TacticalViewport {
                camera: [0, 0],
                clip: [0, 0, 1, 1],
            },
        );
        // VERA's projection adds view.clip's origin; relative-to-camera
        // coordinates [0..w] x [0..h] are the visible surface.
        let camera = [screen[0] - 5, screen[1] - 5];
        let near = TacticalViewport {
            camera,
            clip: [0, 0, 10, 10],
        };
        let visible = visible_cells(&p, 0, &terrain, near);
        assert_eq!(visible.len(), 1);
        assert_eq!((visible[0].x, visible[0].y), (4, 4));
        let far = TacticalViewport {
            camera: [camera[0] - 20, camera[1] - 20],
            clip: [0, 0, 10, 10],
        };
        assert!(visible_cells(&p, 0, &terrain, far).is_empty());
    }

    #[test]
    fn shp_mode_uses_slope_frame_and_iso_cell_anchor() {
        let terrain = test_grid(4, 4, |rx, ry| {
            let mut cell = test_flat_cell(rx, ry);
            if (rx, ry) == (1, 0) {
                cell.slope_type = 5;
                cell.level = 2;
            }
            cell
        });
        let p = preview(0, 0, 1, 1);
        let mut range = data(BuildingRangeMode::Shp);
        range.zero_frame_index = 3;
        let draws = shp_draws(&p, 0, &range, Some(&terrain), view());
        assert_eq!(draws.len(), 4);
        let shifted = draws.iter().find(|draw| draw.frame == 3 + 5 + 2).unwrap();
        let (sx, sy) = terrain::iso_to_screen(1, 0, 2);
        assert_eq!(shifted.point, (sx + 30.0, sy - 1.0));
    }

    #[test]
    fn solid_mode_marks_dashes_off() {
        let terrain = test_grid(4, 4, test_flat_cell);
        let p = preview(1, 1, 1, 1);
        let solid = KratosBuildingRangeData {
            mode: BuildingRangeMode::Line,
            dashed: false,
            color: [10, 20, 30],
            ..Default::default()
        };
        let strokes = build_strokes(&p, 0, &solid, Some(&terrain), view());
        assert_eq!(strokes.len(), 4);
        let word = RGB565.pack_rgb8([10, 20, 30]);
        let lit_pixels = |strokes: &[SurfaceStroke]| {
            let mut total = 0u32;
            for stroke in strokes {
                stroke.for_each_rect(|[_, _, width, height]| {
                    total += (width as u32).saturating_mul(height as u32);
                });
            }
            total
        };
        for stroke in &strokes {
            assert_eq!(stroke.word(), word);
            assert_eq!(stroke.gate(), StoreGate::All);
        }
        let dashed = KratosBuildingRangeData {
            dashed: true,
            ..solid
        };
        let dashed_strokes = build_strokes(&p, 0, &dashed, Some(&terrain), view());
        assert_eq!(dashed_strokes.len(), 4);
        assert!(
            lit_pixels(&strokes) > lit_pixels(&dashed_strokes),
            "solid line lights every pixel while dashed line alternates"
        );
    }

    #[test]
    fn shp_without_terrain_or_with_none_name_draws_nothing() {
        let p = preview(0, 0, 1, 1);
        let mut range = data(BuildingRangeMode::Shp);
        assert!(shp_draws(&p, 0, &range, None, view()).is_empty());
        range.shp = "none".to_owned();
        let terrain = test_grid(2, 2, test_flat_cell);
        assert!(shp_draws(&p, 0, &range, Some(&terrain), view()).is_empty());
    }
}
