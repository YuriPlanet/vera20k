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
    wall_overlay_fallback: bool,
}

struct CachedPreview {
    strip: CenteredShapeStrip,
    /// Frame index inside `strip` (0 for single-frame SHP uploads, or the
    /// resolved frame for multi-frame `Picture=` strips).
    frame: usize,
}

/// Resolution stage selected by [`resolve_preview_shp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreviewShpStage {
    CustomShape,
    Buildup,
    Body,
    WallOverlayFallback,
}

/// Pure, GPU-free SHP resolution outcome shared by production preview loading
/// and the placement-preview coverage audit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedPreviewShp {
    pub(crate) stage: PreviewShpStage,
    pub(crate) file: String,
    pub(crate) frame: usize,
    pub(crate) frame_count: usize,
    pub(crate) frame_size: (u16, u16),
    pub(crate) full_strip_size: (u32, u32),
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
    #[allow(
        clippy::too_many_arguments,
        reason = "preview draw needs explicit render, asset and style inputs"
    )]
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
        wall_overlay_fallback: bool,
    ) -> Option<SpriteInstance> {
        let key = PreviewKey {
            type_id: type_id.to_owned(),
            shape: object.placement_preview_shape().map(str::to_owned),
            shape_frame: object.placement_preview_shape_frame(),
            palette: object.placement_preview_palette().map(str::to_owned),
            remap: remap_house,
            theater_name: theater_name.to_owned(),
            theater_ext: theater_ext.to_owned(),
            wall_overlay_fallback,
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
                wall_overlay_fallback,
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

    #[allow(
        clippy::too_many_arguments,
        reason = "preview load needs explicit render, asset and theater inputs"
    )]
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
        wall_overlay_fallback: bool,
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

        // VERA-only, experimental (docs/en/picture-model-art.md): a building
        // whose art declares Picture= (and has no custom SHP override) previews
        // from its Buildup picture at `Frames / 2 - 1`, else its body picture
        // at frame 0, with the placing house's ramp under `Remap=yes`. Its SHPs
        // are never opened.
        let art = rules.art();
        let has_custom_shp = object.placement_preview_shape().is_some_and(|name| {
            let file = with_extension(&theater_name_with_suffix(name, theater_ext), "shp");
            assets.get_ref(&file).is_some()
        });
        if !has_custom_shp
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
                let frame = select_preview_frame(
                    strip.frame_count(),
                    default_frame,
                    object.placement_preview_shape_frame(),
                )?;
                return Some(CachedPreview { strip, frame });
            }
            let strip = load(&body)?;
            let frame = select_preview_frame(
                strip.frame_count(),
                0,
                object.placement_preview_shape_frame(),
            )?;
            return Some(CachedPreview { strip, frame });
        }

        let (resolved, shp) = resolve_preview_shp(
            assets,
            rules,
            type_id,
            object,
            theater_name,
            theater_ext,
            wall_overlay_fallback,
        )?;
        let strip = CenteredShapeStrip::from_shp_frame_on_device(
            device,
            queue,
            batch,
            &shp,
            resolved.frame,
            &palette,
        )?;
        Some(CachedPreview { strip, frame: 0 })
    }
}

/// Resolve the SHP file and frame for a building's placement preview without
/// touching the GPU. Both [`PlacementPreviewArt::load_preview`] and the
/// placement-preview coverage audit call this single authority.
pub(crate) fn resolve_preview_shp(
    assets: &AssetManager,
    rules: &RuleSet,
    type_id: &str,
    object: &ObjectType,
    theater_name: &str,
    theater_ext: &str,
    wall_overlay_fallback: bool,
) -> Option<(ResolvedPreviewShp, ShpFile)> {
    let explicit_frame = object.placement_preview_shape_frame();

    // 1. Custom `PlacementPreview.Shape=` (missing or unreadable falls through).
    if let Some(name) = object.placement_preview_shape() {
        let file = with_extension(&theater_name_with_suffix(name, theater_ext), "shp");
        if let Some(shp) = load_shp(assets, &file) {
            return build_resolved_shp(PreviewShpStage::CustomShape, file, shp, 0, explicit_frame);
        }
    }

    let art = rules.art();

    // 2. Building `Buildup=` SHP at `Frames / 2 - 1`.
    let buildup_candidates = crate::render::sprite_atlas::buildup_shp_candidates(
        art,
        Some(rules),
        type_id,
        theater_name,
    );
    for file in buildup_candidates {
        let Some(shp) = load_shp(assets, &file) else {
            continue;
        };
        // `LoadBuildup`'s last frame is `Frames / 2 - 1`; the SHP's second
        // half is its shadow. One-frame/empty art clamps to frame 0.
        let default_frame = (shp.frames.len() / 2).saturating_sub(1);
        return build_resolved_shp(
            PreviewShpStage::Buildup,
            file,
            shp,
            default_frame,
            explicit_frame,
        );
    }

    // 3. Direct body SHP (or wall overlay fallback when `wall_overlay_fallback` is on).
    let direct_body =
        preview_body_shp_candidates(rules, type_id, object, theater_ext, theater_name, false);
    for file in &direct_body {
        let Some(shp) = load_shp(assets, file) else {
            continue;
        };
        return build_resolved_shp(PreviewShpStage::Body, file.clone(), shp, 0, explicit_frame);
    }

    if wall_overlay_fallback {
        let with_fallback =
            preview_body_shp_candidates(rules, type_id, object, theater_ext, theater_name, true);
        for file in with_fallback
            .into_iter()
            .filter(|c| !direct_body.iter().any(|d| d.eq_ignore_ascii_case(c)))
        {
            let Some(shp) = load_shp(assets, &file) else {
                continue;
            };
            return build_resolved_shp(
                PreviewShpStage::WallOverlayFallback,
                file,
                shp,
                0,
                explicit_frame,
            );
        }
    }

    None
}

fn load_shp(assets: &AssetManager, name: &str) -> Option<ShpFile> {
    let bytes = assets.get_ref(name)?;
    let shp = ShpFile::from_bytes(bytes).ok()?;
    (!shp.frames.is_empty()).then_some(shp)
}

fn build_resolved_shp(
    stage: PreviewShpStage,
    file: String,
    shp: ShpFile,
    default_frame: usize,
    explicit_frame: Option<i32>,
) -> Option<(ResolvedPreviewShp, ShpFile)> {
    let frame_count = shp.frames.len();
    let frame = select_preview_frame(frame_count, default_frame, explicit_frame)?;
    let f = &shp.frames[frame];
    let full_strip_w = shp
        .frames
        .iter()
        .map(|fr| u32::from(fr.frame_width))
        .sum::<u32>()
        .max(1);
    let full_strip_h = shp
        .frames
        .iter()
        .map(|fr| u32::from(fr.frame_height))
        .max()
        .unwrap_or(0)
        .max(1);
    Some((
        ResolvedPreviewShp {
            stage,
            file,
            frame,
            frame_count,
            frame_size: (f.frame_width, f.frame_height),
            full_strip_size: (full_strip_w, full_strip_h),
        },
        shp,
    ))
}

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

/// Candidate body SHP filenames for a building's placement preview.
/// When `wall_overlay_fallback` is enabled (the VERA preview switch), walls
/// whose `ToOverlay=` names a different overlay art section also fall back to
/// the linked overlay's SHP candidates so single-cell wall previews resolve
/// their static frame 0.
pub(crate) fn preview_body_shp_candidates(
    rules: &RuleSet,
    type_id: &str,
    object: &ObjectType,
    theater_ext: &str,
    theater_name: &str,
    wall_overlay_fallback: bool,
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
    if wall_overlay_fallback
        && object.wall
        && let Some(overlay_name) = object.to_overlay.as_deref()
    {
        for candidate in
            rules
                .overlay_registry()
                .shp_candidates(overlay_name, theater_ext, theater_name)
        {
            if !candidates
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&candidate))
            {
                candidates.push(candidate);
            }
        }
    }
    candidates
}

pub(crate) use crate::app::presentation::placement_geometry::preview_screen_point;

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
