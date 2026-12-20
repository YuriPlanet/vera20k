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

use crate::app::presentation::render::draw_plan_lowering::{ObjectPieceInstance, ObjectTexture};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::render::batch::SpriteInstance;
use crate::render::hd_voxel::{HdVoxels, Parts};
use crate::render::sprite_atlas::ShpSpriteEntry;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::rules::object_type::ObjectType;
use crate::rules::voxel_asset_catalog::{LoadedVoxelModel, VoxelPart};
use crate::rules::voxel_frame_catalog::NO_SPAWN_ALT_SUFFIX;

/// The frame's hook for the pictures (`SpriteAtlas::bind_hd_voxels`), before
/// the world's instances are built. `camera_zoom` is the world camera's.
pub(crate) fn load_hd_voxels(
    renderer: &RendererState,
    sprite_atlas: &mut Option<crate::render::sprite_atlas::SpriteAtlas>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    camera_zoom: f32,
    hd_art_on: bool,
) {
    let Some(mut atlas) = sprite_atlas.take() else {
        return;
    };
    let gpu = &renderer.gpu;
    let assets = process_assets.manager();
    atlas.bind_hd_voxels(
        gpu.device(),
        gpu.queue(),
        &renderer.batch_renderer,
        crate::render::hd_art::twins_on(gpu.device(), camera_zoom, hd_art_on),
        |image| assets?.get_shared(&crate::rules::art_data::voxel_asset_names(image).0),
        || rules.map(|rules| crate::render::picture_atlas::ramp_strip(&rules.house_color_ramps)),
    );
    *sprite_atlas = Some(atlas);
}

/// `part`'s VXL image stem.
fn image_name(part: &VoxelPart) -> SmolStr {
    part.identity().0.into()
}

/// The body VXL image stem that `type_id` draws.
///
/// Ordinary types resolve through `rules.loaded_voxel_model(type_id)`. A
/// `NoSpawnAlt=yes` unit with its spawns away draws `<Image>WO`, which has no
/// rules section of its own: the unit atlas loads that VXL by name
/// (`voxel_frame_catalog::unit_atlas_variants`), and so does its picture. A
/// type that reuses another's art through `Image=` therefore draws the donor's
/// `WO` art, the pair the loaders format from ImageFile (`0x005F8110`).
/// `object` is the drawn unit's own record, whose `NoSpawnAlt=` picks the
/// pair: after the pair is named from `Image=` its stripped base is the donor,
/// which need not be a `NoSpawnAlt` type itself. Ares `WaterImage=` variants
/// without a rules section of their own also resolve by name.
fn body_image_for(
    rules: &crate::rules::ruleset::RuleSet,
    type_id: &str,
    object: Option<&ObjectType>,
) -> Option<SmolStr> {
    if let Some(voxel) = rules.loaded_voxel_model(type_id) {
        return Some(image_name(voxel.main()?));
    }
    let variant = type_id
        .len()
        .checked_sub(NO_SPAWN_ALT_SUFFIX.len())
        .and_then(|split| type_id.get(split..))
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case(NO_SPAWN_ALT_SUFFIX));
    if variant && let Some(object) = object.filter(|object| object.no_spawn_alt()) {
        let expected =
            crate::rules::voxel_frame_catalog::object_no_spawn_alt_variant_id(object, Some(rules));
        if type_id.eq_ignore_ascii_case(&expected) {
            return Some(expected.into());
        }
    }
    rules
        .ares()
        .then(|| SmolStr::from(type_id.trim().to_ascii_uppercase()))
}

/// The pictures of `type_id`'s body, for [`HdVoxels::entry`]. See
/// [`body_image_for`] for `object`.
pub(super) fn body_pictures_for(
    hd: &HdVoxels,
    rules: &crate::rules::ruleset::RuleSet,
    type_id: &str,
    object: Option<&ObjectType>,
) -> Option<usize> {
    hd.model([body_image_for(rules, type_id, object)?, SmolStr::default()])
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
    let turret = image_name(turret);
    let barrel = match barrel {
        Some(barrel) => image_name(barrel),
        None => SmolStr::default(),
    };
    match hd.model([turret, barrel]) {
        Some(id) => GunPictures::Ready(id),
        None => GunPictures::Missing,
    }
}

/// The VXL images of a building's voxel gun that one picture stands for:
/// its turret and then its barrel, or the only one it has. A `TurretAnim=`
/// name without `TUR` (Patriot's `SAM`) loads as a barrel alone
/// (`voxel_frame_catalog::building_voxel_pair_names`).
fn building_gun_parts(turret: Option<SmolStr>, barrel: Option<SmolStr>) -> Option<Parts> {
    match (turret, barrel) {
        (Some(turret), barrel) => Some([turret, barrel.unwrap_or_default()]),
        (None, Some(barrel)) => Some([barrel, SmolStr::default()]),
        (None, None) => None,
    }
}

/// What stands for a building's voxel gun: one picture of all of it, or its
/// turret's and its barrel's, so the barrel recoils on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BuildingGun<T> {
    Whole(T),
    Parts { turret: T, barrel: T },
}

/// The ready pictures of building `type_id`'s voxel gun at facing `step`:
/// a turret's and a barrel's own when the pack has both, else the one of the
/// whole gun. `frame` is the gun's running HVA counter (`+0x148`), so a
/// picture can hold more animation frames than the VXL; a barrel beside a
/// turret keeps frame 0, as its VXL does.
pub(super) fn building_gun_pictures(
    hd: &HdVoxels,
    rules: &crate::rules::ruleset::RuleSet,
    type_id: &str,
    step: u8,
    frame: u32,
    house: crate::rules::house_colors::HouseColorIndex,
) -> Option<BuildingGun<ShpSpriteEntry>> {
    let voxel = rules.loaded_voxel_model(type_id)?;
    let [turret, barrel] = [voxel.auxiliary(), voxel.barrel()].map(|part| part.map(image_name));
    if let (Some(turret), Some(barrel)) = (&turret, &barrel) {
        let own = |image: &SmolStr| hd.model([image.clone(), SmolStr::default()]);
        if let (Some(turret), Some(barrel)) = (own(turret), own(barrel)) {
            return Some(BuildingGun::Parts {
                turret: hd.entry(turret, step, frame, house)?,
                barrel: hd.entry(barrel, step, 0, house)?,
            });
        }
    }
    let gun = hd.model(building_gun_parts(turret, barrel)?)?;
    hd.entry(gun, step, frame, house).map(BuildingGun::Whole)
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

/// Draw `picture` at the draw point `center` in place of the voxel image
/// `voxel` ([`picture_instance`]).
pub(super) fn push_picture(
    picture: ShpSpriteEntry,
    voxel: SpriteInstance,
    center: [f32; 2],
    pieces: &mut Vec<ObjectPieceInstance>,
) {
    let (target, instance) = picture_instance(picture, voxel, center);
    pieces.push(ObjectPieceInstance {
        target,
        render_z: RenderZPolicy::ReadOnly,
        instance,
    });
}

/// `picture` at the draw point `center` with everything but its place and
/// texels as the voxel image `voxel` it stands for.
pub(super) fn picture_instance(
    picture: ShpSpriteEntry,
    voxel: SpriteInstance,
    center: [f32; 2],
) -> (ObjectTexture, SpriteInstance) {
    // Cached unclipped voxel bodies carry their native (top, height) rect in
    // `zshape_origin` without the view-clip bit; tag the SHP shader so it keeps
    // that rect instead of falling back to the HD picture's padded quad.
    let z_gradient = if voxel.zshape_origin[1] > 0.0
        && voxel.z_gradient & crate::render::native_z::Z_GRADIENT_LINEAR_SHAPE_FLAG == 0
        && !crate::render::native_z::unit_composite(voxel.z_gradient)
    {
        voxel.z_gradient | crate::render::native_z::Z_GRADIENT_COMPOSITE_RECT_FLAG
    } else {
        voxel.z_gradient
    };
    let instance = SpriteInstance {
        position: [center[0] + picture.offset_x, center[1] + picture.offset_y],
        size: picture.pixel_size,
        uv_origin: picture.uv_origin,
        uv_size: picture.uv_size,
        source_palette: picture.source_palette,
        z_gradient,
        ..voxel
    };
    (ObjectTexture::ShpPage(usize::from(picture.page)), instance)
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;

    /// A building gun's picture is named by its turret and barrel, or by the
    /// only one it loads, whichever slot that is.
    #[test]
    fn a_building_gun_picture_takes_whichever_parts_it_loads() {
        let name = |name: &str| Some(SmolStr::from(name));
        let parts = |a: &str, b: &str| Some([SmolStr::from(a), SmolStr::from(b)]);
        assert_eq!(
            building_gun_parts(name("GTGCANTUR"), name("GTGCANBARL")),
            parts("GTGCANTUR", "GTGCANBARL")
        );
        assert_eq!(
            building_gun_parts(name("SMINTUR"), None),
            parts("SMINTUR", "")
        );
        assert_eq!(building_gun_parts(None, name("SAM")), parts("SAM", ""));
        assert_eq!(building_gun_parts(None, None), None);
    }
    use crate::render::native_z::{ZGradient, pack_voxel_z_gradient};

    /// A picture is placed from its own draw point and reads its own page in
    /// the owner's colour; its light and depth, the rectangle the body and
    /// turret share included, stay the voxel's.
    #[test]
    fn a_picture_keeps_the_voxel_draws_light_and_depth() {
        let picture = ShpSpriteEntry {
            custom_palette: false,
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
    fn a_cached_aircraft_picture_keeps_native_rect_without_view_clip() {
        use crate::render::native_z::{
            Z_GRADIENT_COMPOSITE_RECT_FLAG, Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG, pack_z_gradient,
            unit_composite,
        };
        let picture = ShpSpriteEntry {
            custom_palette: false,
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [60.0, 50.0],
            offset_x: -30.0,
            offset_y: -25.0,
            canvas_rect: [0.0; 4],
            extended: false,
            page: 3,
            source_palette: 0,
        };
        let voxel = SpriteInstance {
            z_gradient: pack_z_gradient(ZGradient::Vertical, false),
            zshape_origin: [180.0, 34.0],
            ..Default::default()
        };
        let mut pieces = Vec::new();
        push_picture(picture, voxel, [100.0, 200.0], &mut pieces);
        let drawn = pieces[0].instance;
        assert_eq!(drawn.zshape_origin, [180.0, 34.0]);
        assert_eq!(
            drawn.z_gradient & Z_GRADIENT_COMPOSITE_RECT_FLAG,
            Z_GRADIENT_COMPOSITE_RECT_FLAG
        );
        assert_eq!(drawn.z_gradient & Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG, 0);
        assert!(!unit_composite(drawn.z_gradient));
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
4=DRED
5=CLONE
6=BEAG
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
[DRED]
NoSpawnAlt=yes
Turret=no
[CLONE]
Image=BEAG
NoSpawnAlt=yes
Turret=no
[BEAG]
NoSpawnAlt=no
Turret=no
",
        ))
        .expect("rules for NoSpawnAlt HD picture lookup");

        let object = |id| rules.object(id);
        assert_eq!(
            body_image_for(&rules, "V3WO", object("V3")).as_deref(),
            Some("V3WO")
        );
        assert_eq!(
            body_image_for(&rules, "v3wo", object("V3")).as_deref(),
            Some("V3WO")
        );
        // VLAD reuses DRED's art, so its `WO` pair is DREDWO, the file the
        // loaders format from ImageFile; VLADWO is not a name anything loads.
        assert_eq!(
            body_image_for(&rules, "DREDWO", object("VLAD")).as_deref(),
            Some("DREDWO")
        );
        assert_eq!(body_image_for(&rules, "VLADWO", object("VLAD")), None);
        assert_eq!(
            body_image_for(&rules, "DESTWO", object("DEST")).as_deref(),
            Some("DESTWO")
        );
        assert_eq!(body_image_for(&rules, "HTNKWO", object("HTNK")), None);
        // The pair's stripped base is the donor, which need not be a
        // `NoSpawnAlt` type: CLONE's own flag admits the picture of BEAGWO.
        assert_eq!(
            body_image_for(&rules, "BEAGWO", object("CLONE")).as_deref(),
            Some("BEAGWO")
        );
        // The atlas seeds the same name the draw asks for, or the empty rack
        // draws nothing (the `unit_body_draw_tests` seed invariant).
        let vlad = crate::rules::voxel_frame_catalog::unit_atlas_variants("VLAD", Some(&rules));
        assert!(vlad.contains(&"DREDWO".to_string()), "{vlad:?}");
        assert!(!vlad.contains(&"VLADWO".to_string()), "{vlad:?}");
    }

    #[test]
    fn turret_pictures_allows_body_only_and_never_mixes_hd_with_voxels() {
        let sample = |page| ShpSpriteEntry {
            custom_palette: false,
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
