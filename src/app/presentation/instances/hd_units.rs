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
use crate::rules::voxel_frame_catalog::NO_SPAWN_ALT_SUFFIX;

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

/// The body VXL image stem that `type_id` draws when eligible for a
/// single-frame HD picture.
///
/// Ordinary types resolve through `rules.loaded_voxel_model(type_id)`. A
/// `NoSpawnAlt=yes` unit with its spawns away draws `<type>WO`, which has no
/// rules section of its own: stock YR stores `<Image>WO` in the base type's
/// `auxiliary` slot (when `Turret=no`), while Ares and `Turret=yes` `WO`
/// variants load `<Image>WO` by name (`unit_atlas`). Ares `WaterImage=`
/// variants without a rules section of their own also resolve by name when
/// single-frame (`body_frames <= 1`).
fn body_image_for(
    rules: &crate::rules::ruleset::RuleSet,
    type_id: &str,
    body_frames: u32,
) -> Option<SmolStr> {
    if let Some(voxel) = rules.loaded_voxel_model(type_id) {
        return still(voxel.main()?);
    }
    if let Some(base) = type_id
        .len()
        .checked_sub(NO_SPAWN_ALT_SUFFIX.len())
        .and_then(|split| {
            let (base, suffix) = (type_id.get(..split)?, type_id.get(split..)?);
            suffix
                .eq_ignore_ascii_case(NO_SPAWN_ALT_SUFFIX)
                .then_some(base)
        })
        && let Some(object) = rules.object(base).filter(|object| object.no_spawn_alt())
    {
        if !rules.ares()
            && !object.has_turret
            && let Some(part) = rules
                .loaded_voxel_model(base)
                .and_then(LoadedVoxelModel::auxiliary)
                .filter(|part| {
                    part.identity()
                        .0
                        .to_ascii_uppercase()
                        .ends_with(NO_SPAWN_ALT_SUFFIX)
                })
        {
            return still(part);
        }
        if body_frames <= 1 {
            let image = crate::rules::voxel_frame_catalog::voxel_image_id(base, Some(rules));
            return Some(SmolStr::from(format!("{image}{NO_SPAWN_ALT_SUFFIX}")));
        }
        return None;
    }
    (rules.ares() && body_frames <= 1).then(|| SmolStr::from(type_id.trim().to_ascii_uppercase()))
}

/// The pictures of `type_id`'s body, for [`HdVoxels::entry`].
pub(super) fn body_pictures_for(
    hd: &HdVoxels,
    rules: &crate::rules::ruleset::RuleSet,
    type_id: &str,
    body_frames: u32,
) -> Option<usize> {
    hd.model([
        body_image_for(rules, type_id, body_frames)?,
        SmolStr::default(),
    ])
}

/// What a turreted voxel model needs from HD art for its gun layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GunPictures {
    /// The model has no turret or barrel VXL to draw (for example `SCHP`,
    /// which sets `Turret=yes` in rules without a `SCHPTUR.VXL`).
    NoneNeeded,
    /// The model has gun VXL parts whose HD picture is missing or not loaded.
    Missing,
    /// The model has gun VXL parts and their HD picture is ready.
    Ready(usize),
}

/// The pictures of `voxel`'s turret and barrel: the indexed ones of a type
/// that picks between turrets, else its own. A type with both a `TurretOffset=`
/// and a barrel (such as `HTK`, Flak Track) draws its combined turret+barrel
/// picture at the offset turret pivot rather than reproducing the native
/// pitched-barrel pivot drift (`vxl_raster::barrel_pivot_screen_offset`).
pub(super) fn gun_pictures(
    hd: &HdVoxels,
    voxel: &LoadedVoxelModel,
    index: Option<i32>,
) -> GunPictures {
    let (turret, barrel) = match index {
        Some(index) => match usize::try_from(index) {
            Ok(index) => voxel.indexed_parts(index),
            Err(_) => return GunPictures::NoneNeeded,
        },
        None => (voxel.auxiliary(), voxel.barrel()),
    };
    let Some(turret) = turret else {
        return if barrel.is_some() {
            GunPictures::Missing
        } else {
            GunPictures::NoneNeeded
        };
    };
    let Some(turret) = still(turret) else {
        return GunPictures::Missing;
    };
    let barrel = match barrel {
        Some(barrel) => match still(barrel) {
            Some(barrel) => barrel,
            None => return GunPictures::Missing,
        },
        None => SmolStr::default(),
    };
    match hd.model([turret, barrel]) {
        Some(id) => GunPictures::Ready(id),
        None => GunPictures::Missing,
    }
}

/// Pair a unit's body picture with its gun picture when all present VXL parts
/// have HD pictures ready; returns `None` rather than mixing HD and voxels.
pub(super) fn turret_pictures(
    body: Option<ShpSpriteEntry>,
    guns: GunPictures,
    gun_entry: impl FnOnce(usize) -> Option<ShpSpriteEntry>,
) -> Option<(ShpSpriteEntry, Option<ShpSpriteEntry>)> {
    let body = body?;
    match guns {
        GunPictures::NoneNeeded => Some((body, None)),
        GunPictures::Missing => None,
        GunPictures::Ready(gun) => gun_entry(gun).map(|gun| (body, Some(gun))),
    }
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

    #[test]
    fn no_spawn_alt_body_image_resolves_wo_variants() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "\
[VehicleTypes]
0=V3
1=VLAD
2=DEST
3=HTNK
[V3]
NoSpawnAlt=yes
Turret=no
[VLAD]
Image=DRED
NoSpawnAlt=yes
Turret=no
[DEST]
NoSpawnAlt=yes
Turret=yes
[HTNK]
NoSpawnAlt=no
Turret=yes
",
        ))
        .expect("rules for NoSpawnAlt HD picture lookup");

        assert_eq!(body_image_for(&rules, "V3WO", 1).as_deref(), Some("V3WO"));
        assert_eq!(body_image_for(&rules, "v3wo", 1).as_deref(), Some("V3WO"));
        assert_eq!(body_image_for(&rules, "V3WO", 2), None);
        assert_eq!(
            body_image_for(&rules, "VLADWO", 1).as_deref(),
            Some("DREDWO")
        );
        assert_eq!(
            body_image_for(&rules, "DESTWO", 1).as_deref(),
            Some("DESTWO")
        );
        assert_eq!(body_image_for(&rules, "DESTWO", 2), None);
        assert_eq!(body_image_for(&rules, "HTNKWO", 1), None);
    }

    #[test]
    fn turret_pictures_allows_body_only_and_never_mixes_hd_with_voxels() {
        let sample = |page| ShpSpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [16.0, 16.0],
            offset_x: -8.0,
            offset_y: -8.0,
            canvas_rect: [0.0; 4],
            extended: false,
            page,
            source_palette: crate::render::picture_atlas::PICTURE_HOUSE,
        };
        let body = sample(1);
        let gun = sample(2);

        // Body-only `Turret=yes` model (such as `SCHP`): body picture draws alone.
        let drawn = turret_pictures(Some(body), GunPictures::NoneNeeded, |_| unreachable!());
        assert_eq!(
            drawn.map(|(b, g)| (b.page, g.map(|g| g.page))),
            Some((1, None))
        );

        // Turret VXL present but its picture is missing or not streamed yet: fall back to voxels.
        assert!(turret_pictures(Some(body), GunPictures::Missing, |_| Some(gun)).is_none());
        assert!(turret_pictures(Some(body), GunPictures::Ready(7), |_| None).is_none());

        // Both body and gun pictures ready: draw both.
        let both = turret_pictures(Some(body), GunPictures::Ready(7), |id| {
            assert_eq!(id, 7);
            Some(gun)
        });
        assert_eq!(
            both.map(|(b, g)| (b.page, g.map(|g| g.page))),
            Some((1, Some(2)))
        );

        // Missing body picture always falls back to voxels.
        assert!(turret_pictures(None, GunPictures::NoneNeeded, |_| Some(gun)).is_none());
    }
}
