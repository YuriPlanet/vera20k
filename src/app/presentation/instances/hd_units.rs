//! HD art's pictures of voxel units (`render::hd_voxel`, docs/en/hd-art.md
//! "Voxel pictures"): what a level voxel unit draws in place of its voxel
//! images while the camera is at zoom 1 or in with HD art on (`hd_art::twins_on`),
//! a picture of its body
//! and, on one with a turret, a picture of the turret and barrel.
//!
//! A picture is on an RGBA page of the sprite atlas, so it draws through the
//! SHP blitters with everything else the voxel image's: its light, draw
//! state, sort depth and depth rectangle, which those blitters read as a
//! turreted SHP Unit's parts do (`shp::shp_unit_composite`,
//! `native_z::pack_voxel_z_gradient`). The shadow stays the voxel's.
//! Presentation only.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use smol_str::SmolStr;

use crate::app::AppState;
use crate::app::presentation::render::draw_plan_lowering::{ObjectPieceInstance, ObjectTexture};
use crate::render::batch::SpriteInstance;
use crate::render::hd_voxel::HdVoxels;
use crate::render::sprite_atlas::ShpSpriteEntry;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::rules::voxel_asset_catalog::{LoadedVoxelModel, VoxelPart};

/// The frame's hook for the pictures (`SpriteAtlas::bind_hd_voxels`), before
/// the world's instances are built. `camera_zoom` is the world camera's.
pub(crate) fn load_hd_voxels(state: &mut AppState, camera_zoom: f32, hd_art_on: bool) {
    let Some(mut atlas) = state.match_state.match_presentation.sprite_atlas.take() else {
        return;
    };
    let gpu = &state.renderer.gpu;
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        ),
        &state.shell_rules,
        &state.match_state.sim_runtime,
    );
    let assets = state.process_assets.manager();
    atlas.bind_hd_voxels(
        gpu.device(),
        gpu.queue(),
        &state.renderer.batch_renderer,
        crate::render::hd_art::twins_on(gpu.device(), camera_zoom, hd_art_on),
        |image| assets?.get_shared(&crate::rules::art_data::voxel_asset_names(image).0),
        || rules.map(|rules| crate::render::picture_atlas::ramp_strip(&rules.house_color_ramps)),
    );
    state.match_state.match_presentation.sprite_atlas = Some(atlas);
}

/// `part`'s VXL image, when it has one HVA frame: a picture shows one.
fn still(part: &VoxelPart) -> Option<SmolStr> {
    let frames = part.hva().map_or(1, |hva| hva.frame_count);
    (frames <= 1).then(|| part.identity().0.into())
}

/// The pictures of `voxel`'s body, for [`HdVoxels::entry`].
pub(super) fn body_pictures(hd: &HdVoxels, voxel: &LoadedVoxelModel) -> Option<usize> {
    hd.model([still(voxel.main()?)?, SmolStr::default()])
}

/// The pictures of `voxel`'s turret and barrel: the indexed ones of a type
/// that picks between turrets, else its own. None when a `TurretOffset=`
/// (`turret_offset`, any axis) comes with a barrel: pitched, it also moves from the
/// turret with the body's heading
/// (`vxl_raster::barrel_pivot_screen_offset`), which no picture of both shows.
pub(super) fn gun_pictures(
    hd: &HdVoxels,
    voxel: &LoadedVoxelModel,
    index: Option<i32>,
    turret_offset: [i32; 3],
) -> Option<usize> {
    let (turret, barrel) = match index {
        Some(index) => voxel.indexed_parts(usize::try_from(index).ok()?),
        None => (voxel.auxiliary(), voxel.barrel()),
    };
    let barrel = match barrel {
        Some(_) if turret_offset != [0; 3] => return None,
        Some(barrel) => still(barrel)?,
        None => SmolStr::default(),
    };
    hd.model([still(turret?)?, barrel])
}

/// Draw `picture` at the draw point `center` with everything but its place
/// and texels as the voxel image `voxel` it stands for.
pub(super) fn push_picture(
    picture: ShpSpriteEntry,
    voxel: SpriteInstance,
    center: [f32; 2],
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    pieces.push(ObjectPieceInstance {
        target: ObjectTexture::ShpPage(usize::from(picture.page)),
        render_z: RenderZPolicy::ReadOnly,
        instance: SpriteInstance {
            position: [center[0] + picture.offset_x, center[1] + picture.offset_y],
            size: picture.pixel_size,
            uv_origin: picture.uv_origin,
            uv_size: picture.uv_size,
            source_palette: picture.source_palette,
            ..voxel
        },
    });
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    use crate::render::native_z::{ZGradient, pack_voxel_z_gradient};

    /// A picture is placed from its own draw point and reads its own page in
    /// the owner's colour; its light and depth, the rectangle the body and
    /// turret share included, stay the voxel's.
    #[test]
    fn a_picture_keeps_the_voxel_draws_light_and_depth() {
        let picture = ShpSpriteEntry {
            uv_origin: [0.5, 0.25],
            uv_size: [0.25, 0.5],
            pixel_size: [50.0, 40.0],
            offset_x: -25.0,
            offset_y: -30.0,
            canvas_rect: [0.0; 4],
            extended: false,
            page: 7,
            source_palette: crate::render::picture_atlas::PICTURE_HOUSE | 5,
        };
        let voxel = SpriteInstance {
            depth: 0.375,
            tint: [0.5, 0.6, 0.7],
            z_adjust: -3.0,
            z_gradient: pack_voxel_z_gradient(ZGradient::Vertical, true),
            zshape_origin: [150.0, 60.0],
            ..Default::default()
        };
        let mut pieces = Vec::new();
        push_picture(picture, voxel, [100.0, 200.0], &mut pieces);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].target, ObjectTexture::ShpPage(7));
        let drawn = pieces[0].instance;
        assert_eq!(drawn.position, [75.0, 170.0]);
        assert_eq!(drawn.size, [50.0, 40.0]);
        assert_eq!(drawn.uv_origin, picture.uv_origin);
        assert_eq!(drawn.source_palette, picture.source_palette);
        assert_eq!(drawn.tint, voxel.tint);
        assert_eq!((drawn.depth, drawn.z_adjust), (voxel.depth, voxel.z_adjust));
        assert_eq!(drawn.z_gradient, voxel.z_gradient);
        assert_eq!(drawn.zshape_origin, voxel.zshape_origin);
    }
}
