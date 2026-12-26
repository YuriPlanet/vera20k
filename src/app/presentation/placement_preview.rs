//! Phobos building placement preview artwork.
//!
//! Native identity: `TacticalClass_DrawPlacement_PlacementPreview @ 0x6D528A`
//! (`src/Ext/BuildingType/Hooks.cpp`). The image is
//! `PlacementPreview.Shape` when it loads, otherwise the building's buildup
//! SHP at `Frames / 2 - 1`, otherwise the body SHP at frame 0. The draw is
//! centered at the placement cell plus `PlacementPreview.Offset`; `Remap=yes`
//! uses the placing house's drawer (theater unit palette with its colour
//! ramp), and `Remap=no` uses `PlacementPreview.Palette` or the unit palette.
//! Translucency is the per-type/global `TranslucencyLevel`. A building whose
//! art declares `Picture=` takes the buildup and body from its pictures
//! (VERA-only, experimental, docs/en/picture-model-art.md).
//!
//! The player's own `[VERA] PlacementPreview=` option draws the same image in
//! every game; `render::build_instances` decides when and how it is drawn.
//! Only under that option (`vera_fallbacks`), art whose usual preview frame
//! does not show the finished building takes another file or frame
//! ([`building_preview_shp`]).
//!
//! Residual: gamemd draws the wall auto-fill markers (`0x6D5730`/`0x6D59D0`/
//! `0x6D5C50`) after the `0x6D528A` hook, so a native preview sits under
//! them; VERA draws the preview after every PLACE cell, which differs only
//! for walls.
//!
//! VERA bakes the resolved palette into a single-frame RGBA texture once per
//! (type, shape, frame, palette, house colour) and draws it through the
//! placement overlay material, which carries the instance alpha. Uploading
//! only the selected frame avoids horizontal-strip overflow against
//! `max_texture_dimension_2d` (8192 on integrated/Android GPUs, 16384 on
//! discrete desktop GPUs).

use std::collections::HashMap;

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::picture_atlas::{PictureSource, PictureSources};
use crate::render::selection_overlay::CenteredShapeStrip;
use crate::rules::house_colors::{HouseColorIndex, NO_REMAP};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;

#[derive(Default)]
pub(crate) struct PlacementPreviewArt {
    cache: HashMap<PreviewKey, Option<CachedPreview>>,
    current: Option<PreviewKey>,
    /// The theater's UNIT palette, loaded once per map by the theater owner.
    unit_palette: Option<Palette>,
    unit_palette_loaded: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct PreviewKey {
    type_id: String,
    shape: Option<String>,
    shape_frame: Option<i32>,
    palette: Option<String>,
    remap: Option<HouseColorIndex>,
    theater_name: String,
    theater_ext: String,
    vera_fallbacks: bool,
}

struct CachedPreview {
    strip: CenteredShapeStrip,
    /// Frame index inside `strip` (0 for single-frame SHP uploads, or the
    /// resolved frame for multi-frame `Picture=` strips).
    frame: usize,
}

/// The shape a preview is drawn from and the one frame of it that is drawn.
/// `frames` is empty when the shape has none: then nothing is drawn.
pub(crate) struct PreviewShp {
    pub(crate) shp: ShpFile,
    pub(crate) frames: std::ops::Range<usize>,
}

impl PlacementPreviewArt {
    /// Map loads replace the theater and house colours; drop the old strips.
    pub(crate) fn reset(&mut self) {
        self.cache.clear();
        self.current = None;
        self.unit_palette = None;
        self.unit_palette_loaded = false;
    }

    /// The texture belonging to the instance most recently returned by
    /// [`Self::build_instance`].
    pub(crate) fn current_texture(&self) -> Option<&BatchTexture> {
        self.cache
            .get(self.current.as_ref()?)?
            .as_ref()
            .map(|cached| cached.strip.texture())
    }

    /// Build the one preview instance for this frame, loading and retaining
    /// the resolved SHP on first use.
    pub(crate) fn build_instance(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &RuleSet,
        type_id: &str,
        object: &ObjectType,
        theater_name: &str,
        theater_ext: &str,
        remap_house: Option<HouseColorIndex>,
        point: (f32, f32),
        alpha: f32,
        tint: [f32; 3],
        vera_fallbacks: bool,
    ) -> Option<SpriteInstance> {
        let key = PreviewKey {
            type_id: type_id.to_owned(),
            shape: object.placement_preview_shape().map(str::to_owned),
            shape_frame: object.placement_preview_shape_frame(),
            palette: object.placement_preview_palette().map(str::to_owned),
            remap: remap_house,
            theater_name: theater_name.to_owned(),
            theater_ext: theater_ext.to_owned(),
            vera_fallbacks,
        };
        if !self.cache.contains_key(&key) {
            let loaded = self.load_preview(
                device,
                queue,
                batch,
                assets,
                rules,
                type_id,
                object,
                theater_name,
                theater_ext,
                remap_house,
                vera_fallbacks,
            );
            self.cache.insert(key.clone(), loaded);
        }
        let cached = self.cache.get(&key)?.as_ref()?;
        let mut instance = cached.strip.instance(cached.frame, point, 0.0)?;
        instance.alpha = alpha;
        instance.tint = tint;
        self.current = Some(key);
        Some(instance)
    }

    fn load_preview(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        assets: &AssetManager,
        rules: &RuleSet,
        type_id: &str,
        object: &ObjectType,
        theater_name: &str,
        theater_ext: &str,
        remap_house: Option<HouseColorIndex>,
        vera_fallbacks: bool,
    ) -> Option<CachedPreview> {
        if !self.unit_palette_loaded {
            self.unit_palette =
                crate::map::theater::load_theater_unit_and_iso_palettes(assets, theater_name)
                    .map(|(unit, _)| unit);
            self.unit_palette_loaded = true;
        }
        let unit_palette = self.unit_palette.clone()?;
        let palette = if object.placement_preview_remap() {
            match remap_house {
                Some(house) if house != NO_REMAP => {
                    unit_palette.with_house_colors(rules.house_color_ramps.ramp(house))
                }
                _ => unit_palette,
            }
        } else {
            object
                .placement_preview_palette()
                // `CustomPalette::LoadFromINI` applies the theater suffix and
                // loads the name as written; it adds no `.pal`.
                .and_then(|name| {
                    load_named_palette(assets, &theater_name_with_suffix(name, theater_ext))
                })
                .unwrap_or(unit_palette)
        };

        let explicit_frame = object.placement_preview_shape_frame();
        let custom = custom_preview_shp(assets, object, theater_ext);

        let art = rules.art();
        // VERA-only, experimental (docs/en/picture-model-art.md): a building
        // whose art declares Picture= previews from its Buildup picture at
        // the same `Frames / 2 - 1`, else its body picture at frame 0, with
        // the placing house's ramp under `Remap=yes`. Its SHPs are never
        // opened.
        if custom.is_none()
            && let Some(body) = crate::render::sprite_atlas::object_picture(art, rules, type_id)
        {
            let ramp = remap_house
                .filter(|&house| object.placement_preview_remap() && house != NO_REMAP)
                .map(|house| rules.house_color_ramps.ramp(house));
            let mut pictures = PictureSources::default();
            let mut load = |source: &PictureSource| {
                let frames = pictures.frames(source, art, assets, theater_name)?;
                CenteredShapeStrip::from_picture_on_device(device, queue, batch, frames, ramp)
            };
            if let Some(strip) =
                crate::render::sprite_atlas::buildup_picture(art, Some(rules), type_id)
                    .and_then(|buildup| load(&buildup))
            {
                let default_frame = (strip.frame_count() / 2).saturating_sub(1);
                let frame =
                    select_preview_frame(strip.frame_count(), default_frame, explicit_frame)?;
                return Some(CachedPreview { strip, frame });
            }
            let strip = load(&body)?;
            let frame = select_preview_frame(strip.frame_count(), 0, explicit_frame)?;
            return Some(CachedPreview { strip, frame });
        }

        let PreviewShp { shp, frames } = custom.or_else(|| {
            building_preview_shp(
                assets,
                rules,
                type_id,
                object,
                theater_name,
                theater_ext,
                vera_fallbacks,
            )
        })?;
        let strip = CenteredShapeStrip::from_shp_frames_on_device(
            device, queue, batch, &shp, frames, &palette,
        )?;
        Some(CachedPreview { strip, frame: 0 })
    }
}

pub(crate) use crate::app::presentation::placement_geometry::preview_screen_point;

/// The frame drawn from art with `frame_count` frames: `ShapeFrame=` where the
/// type sets it, held inside the art. `None` when the art has no frames.
fn select_preview_frame(
    frame_count: usize,
    default_frame: usize,
    explicit_frame: Option<i32>,
) -> Option<usize> {
    if frame_count == 0 {
        return None;
    }
    let last = frame_count - 1;
    Some(
        explicit_frame
            .map_or(default_frame, |frame| frame.max(0) as usize)
            .min(last),
    )
}

/// Phobos `ApplyTheaterSuffixToString` plus the `.shp`/`.pal` extension rule:
/// the first `~~~` becomes the active theater extension (e.g. `tem`).
fn theater_name_with_suffix(name: &str, theater_ext: &str) -> String {
    name.replacen("~~~", theater_ext, 1)
}

fn with_extension(name: &str, extension: &str) -> String {
    if name
        .to_ascii_lowercase()
        .ends_with(&format!(".{extension}"))
    {
        name.to_owned()
    } else {
        format!("{name}.{extension}")
    }
}

fn load_named_palette(assets: &AssetManager, name: &str) -> Option<Palette> {
    Palette::from_bytes(assets.get_ref(name)?).ok()
}

/// `PlacementPreview.Shape=`. `None` where it is unset, missing or unreadable:
/// the building's own art then draws, as Phobos' null TheaterSpecificSHP does.
pub(crate) fn custom_preview_shp(
    assets: &AssetManager,
    object: &ObjectType,
    theater_ext: &str,
) -> Option<PreviewShp> {
    let name = theater_name_with_suffix(object.placement_preview_shape()?, theater_ext);
    let explicit_frame = object.placement_preview_shape_frame();
    let (_, shp) = first_shp(assets, &[with_extension(&name, "shp")])?;
    Some(preview_frame(shp, 0, explicit_frame))
}

/// The building's own preview art: its buildup, else its body.
/// `vera_fallbacks` (the player's own preview option) skips a `Buildup=` that
/// names the body SHP, whose middle frame is not a finished building (a gate's
/// is open), and uses the installed animation for an upgrade.
pub(crate) fn building_preview_shp(
    assets: &AssetManager,
    rules: &RuleSet,
    type_id: &str,
    object: &ObjectType,
    theater_name: &str,
    theater_ext: &str,
    vera_fallbacks: bool,
) -> Option<PreviewShp> {
    let explicit_frame = object.placement_preview_shape_frame();
    let buildup = crate::render::sprite_atlas::buildup_shp_candidates(
        rules.art(),
        Some(rules),
        type_id,
        theater_name,
    );
    let body = body_shp_candidates(
        rules,
        type_id,
        object,
        theater_name,
        theater_ext,
        vera_fallbacks,
    );
    let shared_body = if let Some((name, shp)) = first_shp(assets, &buildup) {
        // A shared fallback name only matters if no earlier body loads.
        // The matching candidate is already decoded.
        let same_file = vera_fallbacks
            && body
                .iter()
                .position(|candidate| candidate.eq_ignore_ascii_case(name))
                .is_some_and(|index| first_shp(assets, &body[..index]).is_none());
        if !same_file {
            // The second half holds shadows. Use the last construction frame.
            let frame = (shp.frames.len() / 2).saturating_sub(1);
            return Some(preview_frame(shp, frame, explicit_frame));
        }
        Some(shp)
    } else {
        None
    };

    // Installed upgrades use the animation's theater lookup, which can
    // differ from the building body's. Keep the body as a fallback.
    let mut frame = 0;
    if vera_fallbacks
        && object.building_upgrade().host().is_some()
        && let Some(config) = rules.art().anim_runtime_config(&object.image)
    {
        frame = usize::try_from(crate::sim::anim_class::building_anim_preview_frame(config))
            .unwrap_or(0);
        let animation = crate::render::sprite_atlas::effect_anim_shp_candidates(
            &object.image,
            Some(rules.art()),
            theater_ext,
            theater_name,
        );
        if let Some((_, shp)) = first_shp(assets, &animation) {
            return Some(preview_frame(shp, frame, explicit_frame));
        }
    }
    let shp = shared_body.or_else(|| first_shp(assets, &body).map(|(_, shp)| shp))?;
    Some(preview_frame(shp, frame, explicit_frame))
}

/// The body SHP names a preview tries in order. `vera_fallbacks` adds
/// the art of the overlay a wall turns into (`ToOverlay=`), for a wall that has
/// no art under its own name.
fn body_shp_candidates(
    rules: &RuleSet,
    type_id: &str,
    object: &ObjectType,
    theater_name: &str,
    theater_ext: &str,
    vera_fallbacks: bool,
) -> Vec<String> {
    let art = rules.art();
    let image_id = art.resolve_effective_image_id(type_id, &object.image);
    let mut candidates = crate::rules::art_data::building_body_shp_candidates(
        Some(art),
        &object.image,
        &image_id,
        theater_ext,
        theater_name,
    );
    if vera_fallbacks
        && object.wall
        && let Some(overlay) = object.to_overlay.as_deref()
    {
        candidates.extend(rules.overlay_registry().shp_candidates(
            overlay,
            theater_ext,
            theater_name,
        ));
    }
    candidates
}

/// The first of `names` that loads is the preview, even where its frame is
/// empty or it has none: then nothing is drawn.
fn first_shp<'a>(assets: &AssetManager, names: &'a [String]) -> Option<(&'a str, ShpFile)> {
    names.iter().find_map(|name| {
        let shp = ShpFile::from_bytes(assets.get_ref(name)?).ok()?;
        Some((name.as_str(), shp))
    })
}

fn preview_frame(shp: ShpFile, default_frame: usize, explicit_frame: Option<i32>) -> PreviewShp {
    let frames = select_preview_frame(shp.frames.len(), default_frame, explicit_frame)
        .map_or(0..0, |frame| frame..frame + 1);
    PreviewShp { shp, frames }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    #[test]
    fn a_configured_preview_frame_stays_inside_the_art() {
        for (count, default, configured, frame) in [
            (0, 0, None, None),
            (0, 0, Some(3), None),
            (1, 0, None, Some(0)),
            (50, 24, None, Some(24)),
            (50, 24, Some(3), Some(3)),
            (50, 24, Some(-1), Some(0)),
            (50, 24, Some(50), Some(49)),
        ] {
            assert_eq!(
                select_preview_frame(count, default, configured),
                frame,
                "{count} {default} {configured:?}"
            );
        }
    }
}
