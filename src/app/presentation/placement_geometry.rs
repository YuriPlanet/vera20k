//! Where a building under placement shows on screen: its foundation's screen
//! anchor, the SHP's render bounds and the camera's transform. The touch HUD
//! puts its confirm keys above this rectangle; the Phobos placement ghost
//! draws its art at the same anchor.
//!
//! The bounds are `BuildingTypeClass::GetRenderDimensions` (`0x00465570`): the
//! body's and buildup's frame rectangles folded, centred by the body's canvas,
//! as `sprite_atlas::building_type_render_bounds` selects them for the atlas.

use crate::assets::asset_manager::AssetManager;
use crate::rules::ruleset::RuleSet;
use crate::sim::production::BuildingPlacementPreview;

/// `CellClass::Cell2Coord(cell, floor + offset.Z)` projected by
/// `CoordsToClient`, then the offset's X/Y pixels. `preview.rx/ry` is the
/// foundation origin: the native hook's `0x88095C` center plus `0x880960`
/// offset is the marker origin recorded by
/// `tools/spatial_oracle/placement_render.py` (`placement_render.json`).
pub(crate) fn preview_screen_point(
    preview: &BuildingPlacementPreview,
    offset: [i32; 3],
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) -> Option<(f32, f32)> {
    let anchor = (preview.rx, preview.ry);
    let level = preview
        .cells
        .iter()
        .find(|cell| cell.coord == anchor)
        .or_else(|| preview.cells.first())
        .map(|cell| cell.level)?;
    let z = i32::from(level)
        .wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
        .wrapping_add(offset[2]);
    let center = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(preview.rx),
            y: i32::from(preview.ry),
        },
        z,
    );
    let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen(center.x, center.y, center.z);
    let correction = crate::render::locomotor_visual::building_terrain_correction(
        i32::from(level as i8),
        high_terrain,
    );
    Some((
        sx + offset[0] as f32,
        sy + offset[1] as f32 - correction as f32,
    ))
}

/// A software cursor's rectangle in the window's pixels, `[x, y, w, h]`: the
/// SHP's top-left (its hotspot at the cursor) and its frame size, scaled from
/// frame pixels to the composition's. The superweapon targeting icon is one.
pub(crate) fn cursor_window_rect(
    cursor: (f32, f32),
    hotspot: [f32; 2],
    size: (f32, f32),
    frame_scale: f32,
) -> [f32; 4] {
    [
        (cursor.0 - hotspot[0]) * frame_scale,
        (cursor.1 - hotspot[1]) * frame_scale,
        size.0 * frame_scale,
        size.1 * frame_scale,
    ]
}

/// The building placement's rectangle in the window's pixels, `[x, y, w, h]`:
/// its art anchor plus the SHP's render bounds, scrolled by the camera, zoomed
/// by the camera zoom and scaled from frame pixels to the composition's
/// (`RendererState::frame_scale`, the Options zoom pass).
pub(crate) fn window_rect(
    preview: &BuildingPlacementPreview,
    bounds: [i32; 4],
    camera: (f32, f32),
    zoom: f32,
    frame_scale: f32,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) -> Option<[f32; 4]> {
    let anchor = preview_screen_point(preview, [0, 0, 0], high_terrain)?;
    let (ax, ay) = crate::render::locomotor_visual::building_art_anchor(anchor.0, anchor.1);
    Some(rect_from_bounds(
        bounds,
        (ax, ay),
        camera,
        zoom,
        frame_scale,
    ))
}

/// `bounds` around `art_anchor`, in window pixels. The SHP's y is the top the
/// building is drawn from, so the returned y is above the building.
fn rect_from_bounds(
    bounds: [i32; 4],
    art_anchor: (f32, f32),
    camera: (f32, f32),
    zoom: f32,
    frame_scale: f32,
) -> [f32; 4] {
    let scale = zoom * frame_scale;
    [
        (art_anchor.0 + bounds[0] as f32 - camera.0) * scale,
        (art_anchor.1 + bounds[1] as f32 - camera.1) * scale,
        bounds[2] as f32 * scale,
        bounds[3] as f32 * scale,
    ]
}

/// The placement type's bounds from its body and buildup SHPs, the native
/// `GetRenderDimensions` recipe (bib art is left out: it only raises a small
/// piece, and reading it needs the atlas' resolved picture bindings).
pub(crate) fn building_bounds(
    assets: &AssetManager,
    rules: &RuleSet,
    type_id: &str,
    theater_name: &str,
    theater_ext: &str,
) -> Option<[i32; 4]> {
    let object = rules.object(type_id)?;
    let art = rules.art();
    let image_id = art.resolve_effective_image_id(type_id, &object.image);
    let body_names = crate::rules::art_data::building_body_shp_candidates(
        Some(art),
        &object.image,
        &image_id,
        theater_ext,
        theater_name,
    );
    let body = first_shp(assets, &body_names)?;
    let buildup_names = crate::render::sprite_atlas::buildup_shp_candidates(
        art,
        Some(rules),
        type_id,
        theater_name,
    );
    let buildup = first_shp(assets, &buildup_names);
    crate::render::sprite_atlas::building_type_render_bounds(Some(body), buildup, None).ok()
}

fn first_shp<'a>(assets: &'a AssetManager, names: &[String]) -> Option<&'a [u8]> {
    names.iter().find_map(|name| assets.get_ref(name))
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::rect_from_bounds;

    #[test]
    fn the_building_rect_is_above_its_anchor_by_the_shp_height() {
        // 80x100 art whose top is 100 px above the anchor, at zoom 1.
        let rect = rect_from_bounds([0, -100, 80, 100], (500.0, 400.0), (400.0, 300.0), 1.0, 1.0);
        assert_eq!(rect, [100.0, 0.0, 80.0, 100.0]);
    }

    #[test]
    fn a_cursor_rect_puts_its_hotspot_on_the_cursor() {
        let rect = super::cursor_window_rect((500.0, 400.0), [12.0, 30.0], (64.0, 48.0), 1.5);
        assert_eq!(rect, [732.0, 555.0, 96.0, 72.0]);
    }

    #[test]
    fn the_camera_zoom_and_window_scale_apply_to_position_and_size() {
        let rect = rect_from_bounds(
            [-20, -50, 40, 100],
            (300.0, 200.0),
            (200.0, 100.0),
            2.0,
            1.5,
        );
        assert_eq!(rect, [240.0, 150.0, 120.0, 300.0]);
    }
}
