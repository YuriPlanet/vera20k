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
}

struct CachedPreview {
    strip: CenteredShapeStrip,
    /// Frame index inside `strip` (0 for single-frame SHP uploads, or the
    /// resolved frame for multi-frame `Picture=` strips).
    frame: usize,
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
    ) -> Option<SpriteInstance> {
        let key = PreviewKey {
            type_id: type_id.to_owned(),
            shape: object.placement_preview_shape().map(str::to_owned),
            shape_frame: object.placement_preview_shape_frame(),
            palette: object.placement_preview_palette().map(str::to_owned),
            remap: remap_house,
            theater_name: theater_name.to_owned(),
            theater_ext: theater_ext.to_owned(),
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
            );
            self.cache.insert(key.clone(), loaded);
        }
        let cached = self.cache.get(&key)?.as_ref()?;
        let mut instance = cached.strip.instance(cached.frame, point, 0.0)?;
        instance.alpha = alpha;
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

        // A missing or unreadable custom Shape falls through to the building's
        // own buildup/body, as Phobos' null TheaterSpecificSHP does.
        if let Some(name) = object.placement_preview_shape() {
            let name = with_extension(&theater_name_with_suffix(name, theater_ext), "shp");
            if let Some(strip) = load_single_frame(
                device,
                queue,
                batch,
                assets,
                &[name],
                |_| 0,
                explicit_frame,
                &palette,
            ) {
                return Some(CachedPreview { strip, frame: 0 });
            }
        }

        let art = rules.art();
        // VERA-only, experimental (docs/en/picture-model-art.md): a building
        // whose art declares Picture= previews from its Buildup picture at
        // the same `Frames / 2 - 1`, else its body picture at frame 0, with
        // the placing house's ramp under `Remap=yes`. Its SHPs are never
        // opened.
        if let Some(body) = crate::render::sprite_atlas::object_picture(art, rules, type_id) {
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

        let buildup_candidates = crate::render::sprite_atlas::buildup_shp_candidates(
            art,
            Some(rules),
            type_id,
            theater_name,
        );
        if let Some(strip) = load_single_frame(
            device,
            queue,
            batch,
            assets,
            &buildup_candidates,
            // `LoadBuildup`'s last frame is `Frames / 2 - 1`; the SHP's second
            // half is its shadow. One-frame/empty art clamps to frame 0.
            |frames| (frames / 2).saturating_sub(1),
            explicit_frame,
            &palette,
        ) {
            return Some(CachedPreview { strip, frame: 0 });
        }

        let image_id = art.resolve_effective_image_id(type_id, &object.image);
        let body_candidates = crate::rules::art_data::building_body_shp_candidates(
            Some(art),
            &object.image,
            &image_id,
            theater_ext,
            theater_name,
        );
        let strip = load_single_frame(
            device,
            queue,
            batch,
            assets,
            &body_candidates,
            |_| 0,
            explicit_frame,
            &palette,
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

#[allow(
    clippy::too_many_arguments,
    reason = "single-frame SHP upload forwards device, assets, candidates and frame selection"
)]
fn load_single_frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    assets: &AssetManager,
    candidates: &[String],
    default_frame_for: impl Fn(usize) -> usize,
    explicit_frame: Option<i32>,
    palette: &Palette,
) -> Option<CenteredShapeStrip> {
    for name in candidates {
        let Some(bytes) = assets.get_ref(name) else {
            continue;
        };
        let Ok(shp) = ShpFile::from_bytes(bytes) else {
            continue;
        };
        let count = shp.frames.len();
        // The first shape that loads is the preview, even where its frame is
        // empty or it has none: then nothing is drawn.
        let frames = select_preview_frame(count, default_frame_for(count), explicit_frame)
            .map_or(0..0, |frame| frame..frame + 1);
        if let Some(strip) = CenteredShapeStrip::from_shp_frames_on_device(
            device, queue, batch, &shp, frames, palette,
        ) {
            return Some(strip);
        }
    }
    None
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
