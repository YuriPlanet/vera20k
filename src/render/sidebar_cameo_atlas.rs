//! Sidebar cameo atlas.
//!
//! Loads build-palette cameo SHPs, or Ares PCXs with their embedded palettes,
//! and packs them into one GPU texture for the sidebar's ordinary batch.

use std::collections::HashMap;
use std::path::Path;

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::pcx_file::PcxFile;
use crate::assets::shp_file::ShpFile;
use crate::i18n::cameo_labels::{CAMEO_HEIGHT, CAMEO_WIDTH, CameoLabel};
use crate::render::atlas_growth;
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::gpu::GpuContext;
use crate::render::interface_picture::{ArtShape, PictureSizes};
use crate::render::shell_ui_style_assets::{decode_ui_pcx, decode_ui_shp, ui_art_candidates};
use crate::render::sidebar_smoothing::{self, SmoothCopy, SmoothSource};
use crate::rules::ruleset::RuleSet;

const CAMEO_PADDING: u32 = 2;
const DEBUG_SAMPLE_COUNT: usize = 8;
const DEBUG_CELL_PADDING: u32 = 8;
const DEBUG_LABEL_HEIGHT: u32 = 18;

#[derive(Debug, Clone, Copy)]
pub struct SidebarCameoEntry {
    pub uv_origin: [f32; 2],
    pub uv_size: [f32; 2],
    /// Visible, alpha-cropped texture dimensions stored in the atlas.
    pub pixel_size: [f32; 2],
    /// Original SHP canvas dimensions before transparent borders were cropped.
    pub canvas_size: [f32; 2],
    /// Top-left of the visible crop in original-canvas pixels.
    pub crop_origin: [f32; 2],
}

pub struct SidebarCameoAtlas {
    pub texture: BatchTexture,
    entries: HashMap<String, SidebarCameoEntry>,
    /// Each type's `AltCameo=` image that loaded, by type id.
    alt_entries: HashMap<String, SidebarCameoEntry>,
    /// Per-SuperWeaponType icons, independent of object IDs and filenames.
    superweapon_entries: HashMap<String, SidebarCameoEntry>,
    /// The atlas image and its cameos, kept for VERA's smooth sidebar
    /// (`render::sidebar_smoothing`).
    smooth_source: SmoothSource,
    /// Their copy at the sidebar's draw scale while it is on.
    smooth: Option<SmoothCopy>,
}

impl SidebarCameoAtlas {
    /// Follow the smooth sidebar's scale; None draws the atlas's own pixels.
    pub fn set_smooth_scale(
        &mut self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        scale: Option<u32>,
    ) {
        sidebar_smoothing::follow_scale(&mut self.smooth, &self.smooth_source, scale, gpu, batch);
    }

    /// The texture the sidebar draws its cameos from: the smooth copy when
    /// there is one. It keeps the atlas's layout, so entries map unchanged.
    pub fn sidebar_texture(&self) -> &BatchTexture {
        self.smooth
            .as_ref()
            .and_then(SmoothCopy::texture)
            .unwrap_or(&self.texture)
    }

    pub fn superweapon(&self, type_id: &str) -> Option<&SidebarCameoEntry> {
        crate::util::native_string::with_ascii_uppercase(type_id, |key| {
            self.superweapon_entries.get(key)
        })
    }

    pub fn get(&self, type_id: &str) -> Option<&SidebarCameoEntry> {
        crate::util::native_string::with_ascii_uppercase(type_id, |key| self.entries.get(key))
    }

    /// Loaded-art admission for the shared alternate-cameo selector.
    pub fn has_alternate(&self, type_id: &str) -> bool {
        crate::util::native_string::with_ascii_uppercase(type_id, |key| {
            self.alt_entries.contains_key(key)
        })
    }

    /// The cameo `TechnoTypeClass::GetCameo @ 0x00712040` returns: the
    /// type's `AltCameo=` image when `alt` holds and it loaded
    /// (`pAltCameo != NULL`), else its plain cameo.
    pub fn cameo(&self, type_id: &str, alt: bool) -> Option<&SidebarCameoEntry> {
        crate::util::native_string::with_ascii_uppercase(type_id, |key| {
            alt.then(|| self.alt_entries.get(key))
                .flatten()
                .or_else(|| self.entries.get(key))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CameoKind {
    Ordinary,
    Promoted,
    SuperWeapon,
}

struct RenderedCameo {
    type_id: String,
    kind: CameoKind,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    canvas_width: u32,
    canvas_height: u32,
    crop_x: u32,
    crop_y: u32,
    /// Its baked-in name (`sidebar_smoothing::cameo_name_pixels`), one flag
    /// per pixel of `rgba`; empty when it has none.
    sharp: Vec<bool>,
}

pub fn build_sidebar_cameo_atlas(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    asset_manager: &AssetManager,
    rules: &RuleSet,
    palette: &Palette,
) -> Option<SidebarCameoAtlas> {
    let rendered = collect_sidebar_cameos(asset_manager, rules, palette);
    if rendered.is_empty() {
        log::warn!("Sidebar cameo atlas: no cameo art found");
        return None;
    }
    let atlas = pack_cameos(gpu, batch, &rendered)?;
    log::info!(
        "Sidebar cameo atlas built: {} entries, {}x{} px",
        atlas.entries.len() + atlas.superweapon_entries.len(),
        atlas.texture.width,
        atlas.texture.height
    );
    Some(atlas)
}

fn collect_sidebar_cameos(
    asset_manager: &AssetManager,
    rules: &RuleSet,
    palette: &Palette,
) -> Vec<RenderedCameo> {
    let mut rendered: Vec<RenderedCameo> = Vec::new();
    let type_ids = rules
        .building_ids
        .iter()
        .chain(rules.infantry_ids.iter())
        .chain(rules.vehicle_ids.iter())
        .chain(rules.aircraft_ids.iter());

    for type_id in type_ids {
        if let Some(cameo) = render_cameo(type_id, asset_manager, rules, palette) {
            rendered.push(cameo);
        }
        if let Some(cameo) = render_alt_cameo(type_id, asset_manager, rules, palette) {
            rendered.push(cameo);
        }
    }

    // Ares1005E410 selects a surface owned by this SuperWeaponType's extension.
    // A shared invalid PCX filename may have a different SHP fallback per type.
    for sw in rules.super_weapons.values() {
        if let Some(cameo) = render_superweapon_cameo(sw, asset_manager, palette, rules) {
            rendered.push(cameo);
        }
    }
    rendered
}

/// One cameo as RGBA pixels `(width, height, rgba)`, cropped as the atlas
/// keeps it: a TechnoType's by its id, or a SuperWeaponType's by its section.
/// The browser touch HUD draws its production cards with them.
#[cfg_attr(
    not(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    )),
    expect(dead_code, reason = "only the touch HUD reads it")
)]
pub(crate) fn cameo_picture(
    key: &str,
    asset_manager: &AssetManager,
    rules: &RuleSet,
    palette: &Palette,
) -> Option<(u32, u32, Vec<u8>)> {
    let cameo = match rules
        .super_weapons
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
    {
        Some((_, sw)) => render_superweapon_cameo(sw, asset_manager, palette, rules),
        None => render_cameo(key, asset_manager, rules, palette),
    }?;
    Some((cameo.width, cameo.height, cameo.rgba))
}

/// Export a side-by-side palette comparison sheet for a few cameos.
///
/// This is an empirical debugging tool: when sidebar art looks washed out, a
/// single PNG with the same cameo rendered under several palettes is faster and
/// more reliable than guessing palette order from memory.
pub fn export_debug_palette_sheet(
    asset_manager: &AssetManager,
    rules: &RuleSet,
    output_path: &Path,
    palette_names: &[&str],
) {
    let sample_type_ids: Vec<&str> = rules
        .building_ids
        .iter()
        .chain(rules.infantry_ids.iter())
        .chain(rules.vehicle_ids.iter())
        .chain(rules.aircraft_ids.iter())
        .take(DEBUG_SAMPLE_COUNT)
        .map(String::as_str)
        .collect();
    if sample_type_ids.is_empty() || palette_names.is_empty() {
        return;
    }

    let mut palette_rows: Vec<(&str, Vec<RenderedCameo>)> = Vec::new();
    let mut max_cameo_w = 1u32;
    let mut max_cameo_h = 1u32;
    for &palette_name in palette_names {
        let Some(data) = asset_manager.get_ref(palette_name) else {
            continue;
        };
        let Ok(palette) = Palette::from_bytes(data) else {
            continue;
        };
        let mut row: Vec<RenderedCameo> = Vec::new();
        for type_id in &sample_type_ids {
            if let Some(cameo) = render_cameo(type_id, asset_manager, rules, &palette) {
                max_cameo_w = max_cameo_w.max(cameo.width);
                max_cameo_h = max_cameo_h.max(cameo.height);
                row.push(cameo);
            }
        }
        if !row.is_empty() {
            palette_rows.push((palette_name, row));
        }
    }
    if palette_rows.is_empty() {
        return;
    }

    let cols = sample_type_ids.len() as u32;
    let rows = palette_rows.len() as u32;
    let cell_w = max_cameo_w + DEBUG_CELL_PADDING * 2;
    let cell_h = max_cameo_h + DEBUG_CELL_PADDING * 2 + DEBUG_LABEL_HEIGHT;
    let canvas_w = cols * cell_w;
    let canvas_h = rows * cell_h;
    let mut rgba = vec![32u8; (canvas_w * canvas_h * 4) as usize];
    for px in rgba.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }

    for (row_idx, (palette_name, cameos)) in palette_rows.iter().enumerate() {
        log::info!("Sidebar cameo debug row for palette {}", palette_name);
        for (col_idx, cameo) in cameos.iter().enumerate() {
            let cell_x = col_idx as u32 * cell_w;
            let cell_y = row_idx as u32 * cell_h;
            let origin_x = cell_x + DEBUG_CELL_PADDING;
            let origin_y = cell_y + DEBUG_CELL_PADDING;
            blit_rgba(
                &mut rgba,
                canvas_w,
                canvas_h,
                origin_x,
                origin_y,
                &cameo.rgba,
                cameo.width,
                cameo.height,
            );
        }
    }

    if let Some(img) = image::RgbaImage::from_raw(canvas_w, canvas_h, rgba) {
        if let Err(err) = img.save(output_path) {
            log::warn!(
                "Failed to save sidebar cameo palette debug sheet {}: {}",
                output_path.display(),
                err
            );
        } else {
            log::info!(
                "Saved sidebar cameo palette debug sheet {} ({}x{})",
                output_path.display(),
                canvas_w,
                canvas_h
            );
        }
    }
}

fn render_cameo(
    type_id: &str,
    asset_manager: &AssetManager,
    rules: &RuleSet,
    palette: &Palette,
) -> Option<RenderedCameo> {
    let rules_image = rules
        .object(type_id)
        .map(|obj| obj.image.clone())
        .unwrap_or_else(|| type_id.to_string());
    // VERA-only (docs/picture-model-art.md): a declared cameo picture is
    // the cameo; no SHP or PCX cameo is opened. One that cannot be drawn
    // takes the placeholder, as a missing cameo SHP does.
    if let [Some(file), _] = rules
        .art()
        .resolve_declared_cameo_pictures(type_id, &rules_image)
    {
        return render_picture_cameo(type_id, file, asset_manager)
            .or_else(|| render_placeholder_cameo(type_id, rules, asset_manager, palette));
    }
    let ares = rules.ares();
    if ares
        && let [Some(name), _] = rules
            .art()
            .resolve_declared_pcx_cameos(type_id, &rules_image)
        && let Some(cameo) = render_pcx_cameo(type_id, name, asset_manager, None)
    {
        return Some(cameo);
    }
    let custom = if ares {
        techno_cameo_palette(type_id, &rules_image, rules, asset_manager)
    } else {
        None
    };
    let palette = custom.as_ref().unwrap_or(palette);
    // `TechnoTypeClass::ReadINI` loads `<Cameo>.SHP` (`0x00715A1D..0x00715A3D`)
    // and nothing else before the stock placeholder.
    if let Some(declared) = rules.art().resolve_declared_cameo_id(type_id, &rules_image) {
        let file_name = format!("{declared}.SHP");
        if let Some(cameo) = render_cameo_file(type_id, &file_name, asset_manager, palette) {
            return Some(cameo);
        }
        if !asset_manager.mod_selected() && asset_manager.get_ref(&file_name).is_some() {
            return None;
        }
    }
    render_placeholder_cameo(type_id, rules, asset_manager, palette)
}

/// The picture of a type whose own cameo did not load: the stock
/// `XXICON.SHP` that `TechnoTypeClass::ReadINI` (`0x00715A4F`), its savegame
/// reload (`0x00716D15`) and `SuperWeaponTypeClass::ReadINI` (`0x006CEE33`)
/// load then, or Phobos's `MissingCameo=` in its place.
fn render_placeholder_cameo(
    key: &str,
    rules: &RuleSet,
    asset_manager: &AssetManager,
    palette: &Palette,
) -> Option<RenderedCameo> {
    #[cfg(feature = "phobos")]
    {
        render_missing_cameo(key, rules.missing_cameo(), asset_manager, palette)
    }
    #[cfg(not(feature = "phobos"))]
    {
        let _ = rules;
        let cameo = render_named_cameo(key, XXICON, asset_manager, palette, None)?;
        log::debug!("Sidebar cameo {key} fell back to {XXICON}");
        Some(cameo)
    }
}

/// The stock placeholder cameo (`0x008204FC`).
const XXICON: &str = "XXICON.SHP";

/// A type's `AltCameo=` image: `<AltCameo>.SHP`, read from the type's image
/// section only (`TechnoTypeClass::ReadINI`, section `+0x1F8` at
/// `0x00715A73`), with no fallback when it is missing.
fn render_alt_cameo(
    type_id: &str,
    asset_manager: &AssetManager,
    rules: &RuleSet,
    palette: &Palette,
) -> Option<RenderedCameo> {
    let rules_image = rules
        .object(type_id)
        .map(|obj| obj.image.clone())
        .unwrap_or_else(|| type_id.to_string());
    // VERA-only (docs/picture-model-art.md): a declared promoted cameo
    // picture is the promoted cameo, with no fallback, as `AltCameo=`.
    if let [_, Some(file)] = rules
        .art()
        .resolve_declared_cameo_pictures(type_id, &rules_image)
    {
        let mut cameo = render_picture_cameo(type_id, file, asset_manager)?;
        cameo.kind = CameoKind::Promoted;
        return Some(cameo);
    }
    // Ares3.0 Cameos1005E430..1005E470: use promoted PCX only if loaded;
    // otherwise the ordinary PCX still takes precedence over an AltCameo SHP.
    let ares = rules.ares();
    if ares {
        let [normal, promoted] = rules
            .art()
            .resolve_declared_pcx_cameos(type_id, &rules_image);
        for name in [promoted, normal].into_iter().flatten() {
            if let Some(mut cameo) = render_pcx_cameo(type_id, name, asset_manager, None) {
                cameo.kind = CameoKind::Promoted;
                return Some(cameo);
            }
        }
    }
    let custom = if ares {
        techno_cameo_palette(type_id, &rules_image, rules, asset_manager)
    } else {
        None
    };
    let palette = custom.as_ref().unwrap_or(palette);
    let alt_cameo = rules
        .art()
        .resolve_declared_alt_cameo_id(type_id, &rules_image)?;
    let shp_name = format!("{alt_cameo}.SHP");
    let mut cameo = render_cameo_file(type_id, &shp_name, asset_manager, palette)?;
    cameo.kind = CameoKind::Promoted;
    log::debug!("Sidebar alt cameo {} loaded from {}", type_id, shp_name);
    Some(cameo)
}

/// Ares StripClass_Draw_Main (1005E390, hook 0x6A9A2A): a techno's SHP
/// cameo draws with its art `CameoPalette` when that file loads, else
/// CAMEO.PAL. The `~~~` theater placeholder is not resolved here (the atlas
/// is not built per theater), so such a name keeps CAMEO.PAL.
fn techno_cameo_palette(
    type_id: &str,
    rules_image: &str,
    rules: &RuleSet,
    asset_manager: &AssetManager,
) -> Option<Palette> {
    rules
        .art()
        .resolve_declared_cameo_palette(type_id, rules_image)
        .and_then(|name| load_cameo_palette(asset_manager, name))
}

pub(crate) fn load_cameo_palette(asset_manager: &AssetManager, name: &str) -> Option<Palette> {
    ui_art_candidates(asset_manager, name).find_map(|asset| Palette::from_bytes(asset.bytes).ok())
}

/// Load a superweapon sidebar image SHP directly by name.
///
/// SW sidebar images are standalone SHP files (e.g. `BOLTICON.SHP`) in
/// `cameo(md).mix`, not referenced in art.ini. No image/cameo resolution needed.
fn render_superweapon_cameo(
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    asset_manager: &AssetManager,
    palette: &Palette,
    rules: &RuleSet,
) -> Option<RenderedCameo> {
    let key = &sw.id;
    let ares = rules.ares();
    // VERA-only, experimental (docs/picture-model-art.md, "Interface art"):
    // `NAME.png` beside the PCX or SHP a superweapon names, sized by
    // `PictureSize=` of the art section `NAME`.
    let sizes = PictureSizes::Art(rules.art());
    if ares
        && let Some(name) = sw.sidebar_pcx()
        && let Some(mut cameo) = render_pcx_cameo(key, name, asset_manager, Some(sizes))
    {
        cameo.kind = CameoKind::SuperWeapon;
        return Some(cameo);
    }
    // Ares SidebarPalette (hooks 6A9948/6A9A2A): the type's own palette for
    // its SHP cameo when the file loads, else CAMEO.PAL.
    let custom = if ares {
        sw.sidebar_palette()
            .and_then(|name| load_cameo_palette(asset_manager, name))
    } else {
        None
    };
    let palette = custom.as_ref().unwrap_or(palette);
    if let Some(image_name) = sw.sidebar_image.as_deref() {
        let shp_name = format!("{image_name}.SHP");
        if let Some(mut cameo) =
            render_superweapon_shp(key, &shp_name, asset_manager, palette, sizes)
        {
            cameo.kind = CameoKind::SuperWeapon;
            log::debug!("SW sidebar cameo {} loaded from {}", image_name, shp_name);
            return Some(cameo);
        }
    }
    // `SuperWeaponTypeClass::ReadINI` loads `<SidebarImage>.SHP`
    // (`0x006CEE0F..0x006CEE26`), else the placeholder.
    let mut cameo = render_placeholder_cameo(key, rules, asset_manager, palette)?;
    cameo.kind = CameoKind::SuperWeapon;
    Some(cameo)
}

/// `<SidebarImage>.SHP`'s frame 0 as a cameo, or VERA's `NAME.png` beside
/// it (`render::interface_picture`), which needs no SHP: its frame 0 at game
/// pixels, cropped to its drawn pixels on its canvas, as a cameo picture's.
fn render_superweapon_shp(
    key: &str,
    shp_name: &str,
    assets: &AssetManager,
    palette: &Palette,
    sizes: PictureSizes<'_>,
) -> Option<RenderedCameo> {
    let shp = ui_art_candidates(assets, shp_name)
        .find_map(|asset| decode_cameo_bytes(assets, asset.bytes));
    let picture = crate::render::interface_picture::find(
        shp_name,
        shp.as_ref().map(ArtShape::of_shp),
        sizes,
        false,
        |name| {
            ui_art_candidates(assets, name)
                .next()
                .map(|asset| asset.bytes)
        },
    )
    .and_then(|found| found.game_frames());
    if let Some(frames) = picture {
        return Some(cameo_from_frames(key, &frames));
    }
    render_cameo_file(key, shp_name, assets, palette)
}

/// One PCX as gamemd's PCX blit6BA580 draws it.
pub(crate) struct NativePcxImage {
    pub(crate) rgba: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// gamemd PCX blit 6BA580: embedded palette, then RGB(255,0,255) keyed in the
/// packed surface-word domain. No house remap or cameo.pal applies. Ares PCX
/// cameos and Phobos' superweapon sidebar art (`PCX::BlitToSurface`) both draw
/// through it.
///
/// 8-bit indexed files always load. A 3-plane 24-bit file loads only with
/// Phobos: 630310 packs its red, green and blue planes into the display word
/// (630619..630665), and Phobos `RGB_PCX_Loader` (6B9D9C,
/// `src/Misc/Hooks.PCX.cpp`) has the PCX cache load 6B9D00 keep that 16-bit
/// surface. Without Phobos, the load's palette conversion (6B9DA3..6B9EC1)
/// reads it as one byte per pixel and garbles it; VERA keeps the SHP fallback
/// instead.
pub(crate) fn decode_native_pcx(bytes: &[u8]) -> Option<NativePcxImage> {
    render_native_pcx(&PcxFile::from_bytes(bytes).ok()?)
}

fn render_native_pcx(image: &PcxFile) -> Option<NativePcxImage> {
    #[cfg(not(feature = "phobos"))]
    if !image.is_indexed() {
        return None;
    }
    let mut rgba = image.to_rgba(None);
    crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
        .apply_packed_color_key_rgba8(&mut rgba, [255, 0, 255]);
    Some(NativePcxImage {
        rgba,
        width: u32::from(image.width),
        height: u32::from(image.height),
    })
}

/// VERA-only, experimental (docs/picture-model-art.md, "Interface art"): a
/// PCX a rules key names, or `NAME.png` beside it in the same lookup
/// (`render::interface_picture`), which needs no PCX: one frame, its game
/// size `PictureSize=`, else the PCX's, else its own, shrunk to it as
/// picture art is.
pub(crate) fn load_interface_pcx(
    assets: &AssetManager,
    filename: &str,
    sizes: PictureSizes<'_>,
) -> Option<NativePcxImage> {
    let pcx = load_native_pcx(assets, filename);
    let shape = pcx.as_ref().map(|image| ArtShape {
        canvas: [image.width, image.height],
        frames: 1,
    });
    let found = crate::render::interface_picture::find(filename, shape, sizes, false, |name| {
        ui_art_candidates(assets, name)
            .next()
            .map(|asset| asset.bytes)
    });
    if let Some(found) = found
        && let Some(rgba) = found.picture.shrunk_region(0, found.scale, found.canvas)
    {
        return Some(NativePcxImage {
            rgba,
            width: found.canvas[0],
            height: found.canvas[1],
        });
    }
    pcx
}

pub(crate) fn load_native_pcx(assets: &AssetManager, filename: &str) -> Option<NativePcxImage> {
    ui_art_candidates(assets, filename).find_map(|asset| {
        let image = if assets.mod_selected() {
            render_native_pcx(&decode_ui_pcx(asset.bytes).ok()?)?
        } else {
            decode_native_pcx(asset.bytes)?
        };
        log::debug!("PCX art {filename} resolved from {}", asset.source);
        Some(image)
    })
}

/// Ares3.0 Cameos1005E32D..1005E366 through `decode_native_pcx`. Normal,
/// promoted and superweapon consumers share this decoder. Ares supplies
/// a60x48 destination canvas;6BA5EF..600 uses source dimensions without scaling.
/// StripClass_Draw_DrawPCX (hook `0x6A9A43`, Ares.dll `1005E300`) blits it
/// over the cameo cell, with magenta transparent.
/// https://ares-developers.github.io/Ares-docs/new/pcxcameos.html
/// Phobos `MissingCameo=` reaches the same blit when it names a `.pcx`.
/// `sizes`, for a PCX a superweapon names, also takes `NAME.png` beside it
/// ([`load_interface_pcx`]).
fn render_pcx_cameo(
    key: &str,
    filename: &str,
    asset_manager: &AssetManager,
    sizes: Option<PictureSizes<'_>>,
) -> Option<RenderedCameo> {
    let image = match sizes {
        Some(sizes) => load_interface_pcx(asset_manager, filename, sizes)?,
        None => load_native_pcx(asset_manager, filename)?,
    };
    // A loaded surface remains selected even if every word is keyed out.
    // Cropping it to None would incorrectly select the legacy SHP instead.
    Some(RenderedCameo {
        type_id: key.to_ascii_uppercase(),
        kind: CameoKind::Ordinary,
        rgba: image.rgba,
        width: image.width,
        height: image.height,
        canvas_width: 60,
        canvas_height: 48,
        crop_x: 0,
        crop_y: 0,
        sharp: Vec::new(),
    })
}

/// The cameo canvas, in game pixels: the strip's 60x48 cell (Ares supplies
/// the same destination for its PCX cameos).
const CAMEO_CANVAS: [u32; 2] = [60, 48];

/// VERA-only, experimental (docs/picture-model-art.md): frame 0 of the
/// cameo picture `declared` on the 60x48 cameo canvas. A picture that is a whole
/// multiple (2x, 4x) of it is shrunk as other pictures are; a pixel at least
/// half covered is drawn. None, reported in the game, when the file is
/// missing, unreadable or another size. The file is found as any picture
/// is (`crate::assets::picture_file::find_picture`), its WebP twin too.
fn render_picture_cameo(
    key: &str,
    declared: &str,
    asset_manager: &AssetManager,
) -> Option<RenderedCameo> {
    let (file, shrunk) = match crate::assets::picture_file::find_picture(declared, |name| {
        asset_manager.get_shared(name)
    }) {
        Some((file, bytes)) => (
            file,
            crate::render::picture_atlas::GamePictureFrames::stream(
                crate::render::picture_atlas::PictureBytes {
                    picture: bytes,
                    mask: None,
                },
                Some(CAMEO_CANVAS),
            )
            .map_err(|error| error.to_string()),
        ),
        None => (
            std::borrow::Cow::Borrowed(declared),
            Err("the file is not found".to_owned()),
        ),
    };
    let frames = match shrunk {
        Ok(frames) => frames,
        Err(error) => {
            log::warn!("[{key}] cameo picture {file} cannot be drawn: {error}");
            crate::rules::art_problems::report(
                key,
                &format!("CameoPicture={declared}"),
                &format!("{file} cannot be drawn ({error})"),
                "the placeholder cameo is drawn",
            );
            return None;
        }
    };
    log::info!("Sidebar picture cameo {key} loaded from {file}");
    Some(cameo_from_frames(key, &frames))
}

/// Frame 0 of a picture at game pixels as a cameo on its canvas, cropped
/// to its drawn pixels.
fn cameo_from_frames(
    key: &str,
    frames: &crate::render::picture_atlas::GamePictureFrames,
) -> RenderedCameo {
    let canvas = frames.canvas;
    match frames.sprite(0, crate::render::picture_atlas::HouseColor::Own) {
        Some(sprite) => RenderedCameo {
            type_id: key.to_ascii_uppercase(),
            kind: CameoKind::Ordinary,
            rgba: sprite.rgba,
            width: sprite.size[0],
            height: sprite.size[1],
            canvas_width: canvas[0],
            canvas_height: canvas[1],
            crop_x: sprite.origin[0],
            crop_y: sprite.origin[1],
            sharp: Vec::new(),
        },
        // A loaded picture with nothing drawn stays the cameo, as a PCX
        // whose every word is keyed out does.
        None => RenderedCameo {
            type_id: key.to_ascii_uppercase(),
            kind: CameoKind::Ordinary,
            rgba: vec![0; 4],
            width: 1,
            height: 1,
            canvas_width: canvas[0],
            canvas_height: canvas[1],
            crop_x: 0,
            crop_y: 0,
            sharp: Vec::new(),
        },
    }
}

/// Frame 0 of cameo file `file`, with the name the interface language draws
/// on it, if any.
fn render_cameo_file(
    key: &str,
    file: &str,
    assets: &AssetManager,
    palette: &Palette,
) -> Option<RenderedCameo> {
    let label = crate::i18n::cameo_label(file);
    render_named_cameo(key, file, assets, palette, label.as_deref())
}

fn render_named_cameo(
    key: &str,
    file: &str,
    assets: &AssetManager,
    palette: &Palette,
    label: Option<&CameoLabel>,
) -> Option<RenderedCameo> {
    ui_art_candidates(assets, file).find_map(|asset| {
        let shape = decode_cameo_bytes(assets, asset.bytes)?;
        let cameo = render_labelled_shape(key, shape, palette, label)?;
        log::debug!("Sidebar cameo {key} loaded from {file} in {}", asset.source);
        Some(cameo)
    })
}

/// A cameo SHP's bytes, decoded with a mod's UI bounds when one is selected.
fn decode_cameo_bytes(assets: &AssetManager, bytes: &[u8]) -> Option<ShpFile> {
    if assets.mod_selected() {
        decode_ui_shp(bytes).ok()
    } else {
        ShpFile::from_bytes(bytes).ok()
    }
}

/// Frame 0 of a cameo SHP on its full canvas, keyed by `key`.
#[cfg(test)]
fn render_shp_frame0(key: &str, data: &[u8], palette: &Palette) -> Option<RenderedCameo> {
    render_labelled_frame0(key, data, palette, None)
}

#[cfg(test)]
fn render_labelled_frame0(
    key: &str,
    data: &[u8],
    palette: &Palette,
    label: Option<&CameoLabel>,
) -> Option<RenderedCameo> {
    render_labelled_shape(key, ShpFile::from_bytes(data).ok()?, palette, label)
}

/// Draw a localized label over the name when the shape is the retail picture
/// the label was made for.
fn render_labelled_shape(
    key: &str,
    mut shp: ShpFile,
    palette: &Palette,
    label: Option<&CameoLabel>,
) -> Option<RenderedCameo> {
    if shp.frames.is_empty() {
        return None;
    }
    let full_canvas = (usize::from(shp.width), usize::from(shp.height))
        == (CAMEO_WIDTH, CAMEO_HEIGHT)
        && (shp.frames[0].frame_x, shp.frames[0].frame_y) == (0, 0);
    let label_row = label
        .filter(|label| full_canvas && label.apply(&mut shp.frames[0].pixels))
        .map(CameoLabel::first_row);
    let frame_rgba = shp.frame_to_rgba(0, palette).ok()?;
    let frame = &shp.frames[0];
    let full_w = shp.width as u32;
    let full_h = shp.height as u32;
    if full_w == 0 || full_h == 0 {
        return None;
    }
    let mut full_rgba = vec![0u8; (full_w * full_h * 4) as usize];
    blit_frame_into_full_bounds(&mut full_rgba, full_w, full_h, frame, &frame_rgba, 4);
    let mut cameo = rendered_cameo_from_canvas(key, full_rgba, full_w, full_h)?;
    let mut indices = vec![0u8; (full_w * full_h) as usize];
    blit_frame_into_full_bounds(&mut indices, full_w, full_h, frame, &frame.pixels, 1);
    // A label's band stays sharp whole: its letters are not Westwood's font.
    let name = match label_row {
        Some(row) => {
            let mut sharp = vec![false; indices.len()];
            sharp[row * full_w as usize..].fill(true);
            sharp
        }
        None => sidebar_smoothing::cameo_name_pixels(
            &indices,
            full_w as usize,
            full_h as usize,
            palette,
        ),
    };
    cameo.sharp = (cameo.crop_y..cameo.crop_y + cameo.height)
        .flat_map(|y| {
            let start = (y * full_w + cameo.crop_x) as usize;
            name[start..start + cameo.width as usize].iter().copied()
        })
        .collect();
    Some(cameo)
}

/// Phobos `[AudioVisual] MissingCameo=` for a type whose own cameo did not
/// load, in place of the stock `XXICON.SHP` the game loads then.
///
/// `Replace_XXICON_With_New` (`0x715A4D` and `0x716D13` for TechnoTypes,
/// `0x6CE8AA` and `0x6CEE31` for SuperWeaponTypes) loads a lowercased name
/// other than `xxicon.shp` that contains `.shp` instead of the stock file.
/// Over the stock handle, `StripClass_Draw_DrawMissing` (`0x6A99F3`) blits a
/// name containing `.pcx` into the 60x48 cell. Otherwise, or when the
/// configured file does not load, the stock `XXICON.SHP` draws.
#[cfg(feature = "phobos")]
fn render_missing_cameo(
    key: &str,
    name: &str,
    asset_manager: &AssetManager,
    palette: &Palette,
) -> Option<RenderedCameo> {
    let lower = name.to_ascii_lowercase();
    if lower != "xxicon.shp"
        && lower.contains(".shp")
        && let Some(cameo) = render_named_cameo(key, name, asset_manager, palette, None)
    {
        log::debug!("Sidebar cameo {key} fell back to {name}");
        return Some(cameo);
    }
    ui_art_candidates(asset_manager, XXICON).next()?;
    if lower.contains(".pcx")
        && let Some(cameo) = render_pcx_cameo(key, name, asset_manager, None)
    {
        log::debug!("Sidebar cameo {key} fell back to {name}");
        return Some(cameo);
    }
    let cameo = render_named_cameo(key, XXICON, asset_manager, palette, None)?;
    log::debug!("Sidebar cameo {key} fell back to {XXICON}");
    Some(cameo)
}

/// Place a frame's pixels, `bytes` bytes each, on its SHP's full canvas.
fn blit_frame_into_full_bounds(
    full: &mut [u8],
    full_w: u32,
    full_h: u32,
    frame: &crate::assets::shp_file::ShpFrame,
    frame_pixels: &[u8],
    bytes: u32,
) {
    let fw = frame.frame_width as u32;
    let fh = frame.frame_height as u32;
    let fx = frame.frame_x as u32;
    let fy = frame.frame_y as u32;
    for y in 0..fh {
        let dst_y = fy + y;
        if dst_y >= full_h {
            break;
        }
        let src_start = (y * fw * bytes) as usize;
        let dst_start = ((dst_y * full_w + fx) * bytes) as usize;
        let copy_w = fw.min(full_w.saturating_sub(fx));
        let byte_count = (copy_w * bytes) as usize;
        if src_start + byte_count <= frame_pixels.len() && dst_start + byte_count <= full.len() {
            full[dst_start..dst_start + byte_count]
                .copy_from_slice(&frame_pixels[src_start..src_start + byte_count]);
        }
    }
}

fn rendered_cameo_from_canvas(
    type_id: &str,
    full_rgba: Vec<u8>,
    canvas_width: u32,
    canvas_height: u32,
) -> Option<RenderedCameo> {
    let (rgba, width, height, crop_x, crop_y) =
        crop_visible_bounds(&full_rgba, canvas_width, canvas_height)?;
    Some(RenderedCameo {
        type_id: type_id.to_ascii_uppercase(),
        kind: CameoKind::Ordinary,
        rgba,
        width,
        height,
        canvas_width,
        canvas_height,
        crop_x,
        crop_y,
        sharp: Vec::new(),
    })
}

fn crop_visible_bounds(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Option<(Vec<u8>, u32, u32, u32, u32)> {
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;

    for y in 0..height {
        for x in 0..width {
            let alpha = rgba[((y * width + x) * 4 + 3) as usize];
            if alpha == 0 {
                continue;
            }
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }

    if !found {
        return None;
    }

    let cropped_w = max_x - min_x + 1;
    let cropped_h = max_y - min_y + 1;
    let mut cropped = vec![0u8; (cropped_w * cropped_h * 4) as usize];

    for y in 0..cropped_h {
        let src_start = (((min_y + y) * width + min_x) * 4) as usize;
        let dst_start = (y * cropped_w * 4) as usize;
        let byte_count = (cropped_w * 4) as usize;
        cropped[dst_start..dst_start + byte_count]
            .copy_from_slice(&rgba[src_start..src_start + byte_count]);
    }

    Some((cropped, cropped_w, cropped_h, min_x, min_y))
}

fn blit_rgba(
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    dst_x: u32,
    dst_y: u32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
) {
    for y in 0..src_h {
        let out_y = dst_y + y;
        if out_y >= dst_h {
            break;
        }
        let src_start = (y * src_w * 4) as usize;
        let dst_start = ((out_y * dst_w + dst_x) * 4) as usize;
        let copy_w = src_w.min(dst_w.saturating_sub(dst_x));
        let byte_count = (copy_w * 4) as usize;
        if src_start + byte_count <= src.len() && dst_start + byte_count <= dst.len() {
            dst[dst_start..dst_start + byte_count]
                .copy_from_slice(&src[src_start..src_start + byte_count]);
        }
    }
}

fn pack_cameos(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    cameos: &[RenderedCameo],
) -> Option<SidebarCameoAtlas> {
    let max_texture_dim = gpu.device.limits().max_texture_dimension_2d;
    let (pictures, picture_of) = distinct_pictures(cameos);
    let widest_cameo = pictures
        .iter()
        .map(|&index| cameos[index].width)
        .max()
        .unwrap_or(1);
    if widest_cameo > max_texture_dim {
        log::error!("Sidebar cameo width {widest_cameo} exceeds GPU limit {max_texture_dim}");
        return None;
    }
    let sizes: Vec<[u32; 2]> = pictures
        .iter()
        .map(|&index| [cameos[index].width, cameos[index].height])
        .collect();
    let plan = atlas_growth::plan_initial_shelves(
        &sizes,
        atlas_growth::InitialShelfPolicy {
            padding: CAMEO_PADDING,
            max_dim: max_texture_dim,
            split_pages: false,
        },
    );
    let atlas_width = plan.width;
    let atlas_height = plan.single_page_height();
    if atlas_height > max_texture_dim {
        log::error!(
            "Sidebar cameo atlas exceeds GPU limit even at max width: height={} limit={}",
            atlas_height,
            max_texture_dim
        );
        return None;
    }
    let mut rgba = vec![0u8; (atlas_width * atlas_height * 4) as usize];
    let mut sharp = vec![false; (atlas_width * atlas_height) as usize];
    let mut pieces = Vec::with_capacity(pictures.len());
    let mut origins = vec![[0u32; 2]; pictures.len()];
    let mut entries = HashMap::with_capacity(cameos.len());
    let mut alt_entries = HashMap::new();
    let mut superweapon_entries = HashMap::new();
    let aw = atlas_width as f32;
    let ah = atlas_height as f32;

    for placed in &plan.placements {
        let [px, py] = placed.origin;
        origins[placed.index] = placed.origin;
        let cameo = &cameos[pictures[placed.index]];
        for y in 0..cameo.height {
            let src_start = (y * cameo.width * 4) as usize;
            let dst_start = (((py + y) * atlas_width + px) * 4) as usize;
            let byte_count = (cameo.width * 4) as usize;
            rgba[dst_start..dst_start + byte_count]
                .copy_from_slice(&cameo.rgba[src_start..src_start + byte_count]);
        }
        for (y, flags) in cameo.sharp.chunks_exact(cameo.width as usize).enumerate() {
            let start = ((py as usize + y) * atlas_width as usize) + px as usize;
            sharp[start..start + flags.len()].copy_from_slice(flags);
        }
        pieces.push([px, py, cameo.width, cameo.height]);
    }
    for (cameo, &picture) in cameos.iter().zip(&picture_of) {
        let [px, py] = origins[picture];
        let target = match cameo.kind {
            CameoKind::Ordinary => &mut entries,
            CameoKind::Promoted => &mut alt_entries,
            CameoKind::SuperWeapon => &mut superweapon_entries,
        };
        target.insert(
            cameo.type_id.clone(),
            SidebarCameoEntry {
                uv_origin: [px as f32 / aw, py as f32 / ah],
                uv_size: [cameo.width as f32 / aw, cameo.height as f32 / ah],
                pixel_size: [cameo.width as f32, cameo.height as f32],
                canvas_size: [cameo.canvas_width as f32, cameo.canvas_height as f32],
                crop_origin: [cameo.crop_x as f32, cameo.crop_y as f32],
            },
        );
    }

    Some(SidebarCameoAtlas {
        texture: batch.create_texture(gpu, &rgba, atlas_width, atlas_height),
        entries,
        alt_entries,
        superweapon_entries,
        smooth_source: SmoothSource::new(rgba, [atlas_width, atlas_height], pieces)
            .with_sharp_pixels(sharp),
        smooth: None,
    })
}

/// The distinct pictures among `cameos` (an index of each one's first cameo)
/// and each cameo's picture: the many types that fall back to one placeholder
/// share its atlas cell.
fn distinct_pictures(cameos: &[RenderedCameo]) -> (Vec<usize>, Vec<usize>) {
    type Picture<'a> = (&'a [u8], &'a [bool], [u32; 6]);
    let mut first: HashMap<Picture<'_>, usize> = HashMap::with_capacity(cameos.len());
    let mut pictures = Vec::new();
    let picture_of = cameos
        .iter()
        .enumerate()
        .map(|(index, cameo)| {
            let key = (
                cameo.rgba.as_slice(),
                cameo.sharp.as_slice(),
                [
                    cameo.width,
                    cameo.height,
                    cameo.canvas_width,
                    cameo.canvas_height,
                    cameo.crop_x,
                    cameo.crop_y,
                ],
            );
            *first.entry(key).or_insert_with(|| {
                pictures.push(index);
                pictures.len() - 1
            })
        })
        .collect();
    (pictures, picture_of)
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::rendered_cameo_from_canvas;

    /// A 60x48, one-frame SHP of `pixels`.
    fn full_cameo_shp(pixels: &[u8]) -> Vec<u8> {
        let mut shp = Vec::new();
        for word in [0u16, 60, 48, 1] {
            shp.extend_from_slice(&word.to_le_bytes());
        }
        let mut frame = [0u8; 24];
        frame[4..6].copy_from_slice(&60u16.to_le_bytes());
        frame[6..8].copy_from_slice(&48u16.to_le_bytes());
        frame[8] = 1;
        frame[20..24].copy_from_slice(&32u32.to_le_bytes());
        shp.extend_from_slice(&frame);
        shp.extend_from_slice(pixels);
        shp
    }

    #[test]
    fn a_build_cameo_uses_the_valid_mod_shape_ahead_of_the_stock_archive() {
        use crate::assets::asset_manager::test_support::{TestDirectory, audio_test_install};
        use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
        use crate::assets::pal_file::Palette;

        let install = audio_test_install("stock-build-cameo");
        let addon = TestDirectory::new("mod-build-cameo");
        let name = "OVERRIDE.SHP";
        install.write_mix("language.mix", name, &full_cameo_shp(&[1; 60 * 48]));
        addon.write_mix("expandmd01.mix", name, &full_cameo_shp(&[2; 60 * 48]));
        std::fs::write(addon.path().join(name), b"bad cameo").unwrap();
        let assets = AssetManager::with_mod(
            install.path(),
            Some(addon.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let palette = Palette::from_rgb(|index| [index, index, index]);
        let art = super::render_cameo_file("OVERRIDE", name, &assets, &palette).unwrap();
        assert_eq!(&art.rgba[..4], &[2, 2, 2, 255]);
    }

    /// A language's label redraws its retail cameo's name band and keeps the
    /// band sharp; a picture that is not that retail one draws as it is.
    #[test]
    fn a_language_label_redraws_the_retail_cameos_name_band() {
        use super::{render_labelled_frame0, render_shp_frame0};
        use crate::assets::pal_file::Palette;
        use crate::i18n::cameo_labels::{CAMEO_HEIGHT, CAMEO_WIDTH, parse, test_support};

        const BAND: usize = 40;
        let palette = Palette::from_rgb(|index| [index, index, index]);
        let retail = vec![1u8; CAMEO_WIDTH * CAMEO_HEIGHT];
        let mut translated = retail.clone();
        translated[BAND * CAMEO_WIDTH..].fill(2);
        let labels = parse(&test_support::label_file(
            "x.shp",
            BAND,
            &retail,
            &translated,
        ))
        .unwrap();
        let label = Some(labels["x.shp"].as_ref());

        let drawn = render_labelled_frame0("X", &full_cameo_shp(&retail), &palette, label).unwrap();
        let expected = render_shp_frame0("X", &full_cameo_shp(&translated), &palette).unwrap();
        assert_eq!(drawn.rgba, expected.rgba);
        assert!(!drawn.sharp[BAND * CAMEO_WIDTH - 1]);
        assert!(drawn.sharp[BAND * CAMEO_WIDTH..].iter().all(|&sharp| sharp));

        let other = full_cameo_shp(&vec![3u8; CAMEO_WIDTH * CAMEO_HEIGHT]);
        let drawn = render_labelled_frame0("X", &other, &palette, label).unwrap();
        assert_eq!(
            drawn.rgba,
            render_shp_frame0("X", &other, &palette).unwrap().rgba
        );
    }

    #[cfg(feature = "phobos")]
    fn missing_cameo_rules(name: &str, art: &str) -> crate::rules::ruleset::RuleSet {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        let ini = IniFile::from_str(&format!(
            "[AudioVisual]\nMissingCameo={name}\n[BuildingTypes]\n0=NOART\n[NOART]\n"
        ));
        let art = IniFile::from_str(art);
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    }

    /// `Replace_XXICON_With_New` (`0x715A4D`) loads a configured `.shp` in
    /// place of the stock `XXICON.SHP`; one that does not load leaves the
    /// stock file.
    #[cfg(feature = "phobos")]
    #[test]
    fn a_type_without_art_takes_the_configured_shp_else_the_stock_xxicon() {
        use crate::{
            assets::asset_manager::AssetManager, assets::pal_file::Palette,
            map::source::test_support::TestDirectory,
        };
        let palette = Palette::from_rgb(|_| [1, 2, 3]);
        let rules = missing_cameo_rules("PLACEHOLDER.SHP", "[NOART]\n");
        assert_eq!(rules.missing_cameo(), "PLACEHOLDER.SHP");
        let dir = TestDirectory::new("cameo-missing-shp");
        write_small_shp(&dir, "placeholder.shp");
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let cameo = super::render_cameo("NOART", &assets, &rules, &palette).unwrap();
        assert_eq!([cameo.canvas_width, cameo.canvas_height], [2, 2]);

        let stock = TestDirectory::new("cameo-missing-shp-stock");
        write_small_shp(&stock, "xxicon.shp");
        let assets = AssetManager::from_loose_root_for_test(stock.path());
        assert!(super::render_cameo("NOART", &assets, &rules, &palette).is_some());
    }

    /// `StripClass_Draw_DrawMissing` (`0x6A99F3`) blits a configured `.pcx`
    /// over the stock `XXICON.SHP` handle, so it needs that file to load.
    #[cfg(feature = "phobos")]
    #[test]
    fn the_configured_pcx_draws_over_the_stock_xxicon() {
        use crate::{
            assets::asset_manager::AssetManager, assets::pal_file::Palette,
            map::source::test_support::TestDirectory,
        };
        let palette = Palette::from_rgb(|_| [1, 2, 3]);
        let rules = missing_cameo_rules("PLACEHOLDER.PCX", "[NOART]\n");
        let dir = TestDirectory::new("cameo-missing-pcx");
        write_pcx(&dir, "placeholder.pcx", [20, 40, 60]);
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        assert!(super::render_cameo("NOART", &assets, &rules, &palette).is_none());

        write_small_shp(&dir, "xxicon.shp");
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let cameo = super::render_cameo("NOART", &assets, &rules, &palette).unwrap();
        assert_eq!([cameo.canvas_width, cameo.canvas_height], [60, 48]);
        assert_eq!(&cameo.rgba[8..12], &[20, 40, 60, 255]);
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn declared_cameo_art_still_wins_over_the_missing_cameo() {
        use crate::{
            assets::asset_manager::AssetManager, assets::pal_file::Palette,
            map::source::test_support::TestDirectory,
        };
        let dir = TestDirectory::new("cameo-missing-precedence");
        write_old_cameos(&dir);
        // A 60x48 placeholder would be unmistakable if it were selected.
        write_small_shp(&dir, "xxicon.shp");
        write_pcx(&dir, "placeholder.pcx", [20, 40, 60]);
        let rules = missing_cameo_rules("PLACEHOLDER.PCX", "[NOART]\nCameo=OLDICON\n");
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let palette = Palette::from_rgb(|_| [1, 2, 3]);
        let cameo = super::render_cameo("NOART", &assets, &rules, &palette).unwrap();
        assert_eq!([cameo.canvas_width, cameo.canvas_height], [2, 2]);
    }

    #[test]
    fn test_rendered_cameo_retains_canvas_and_nonzero_crop_origin() {
        let canvas_width = 6;
        let canvas_height = 5;
        let mut rgba = vec![0u8; (canvas_width * canvas_height * 4) as usize];
        for y in 2..=3 {
            for x in 1..=4 {
                let offset = ((y * canvas_width + x) * 4) as usize;
                rgba[offset..offset + 4].copy_from_slice(&[10, 20, 30, 255]);
            }
        }

        let cameo =
            rendered_cameo_from_canvas("testicon", rgba, canvas_width, canvas_height).unwrap();

        assert_eq!(cameo.type_id, "TESTICON");
        assert_eq!([cameo.canvas_width, cameo.canvas_height], [6, 5]);
        assert_eq!([cameo.crop_x, cameo.crop_y], [1, 2]);
        assert_eq!([cameo.width, cameo.height], [4, 2]);
        assert_eq!(cameo.rgba.len(), 4 * 2 * 4);
    }

    /// A type without `Cameo=` and a super weapon without `SidebarImage=` show
    /// the stock `XXICON.SHP` (`0x00715A4F`, `0x006CEE33`), never the type's
    /// body art.
    #[test]
    fn missing_cameo_art_shows_the_stock_placeholder() {
        use crate::{
            assets::asset_manager::AssetManager,
            assets::pal_file::Palette,
            map::source::test_support::TestDirectory,
            rules::{
                art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet,
                superweapon_type::SuperWeaponType,
            },
        };
        let dir = TestDirectory::new("cameo-stock-placeholder");
        write_small_shp(&dir, "body.shp");
        dir.write(
            "xxicon.shp",
            &full_cameo_shp(&[1; super::CAMEO_WIDTH * super::CAMEO_HEIGHT]),
        );
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let palette = Palette::from_rgb(|_| [1, 2, 3]);
        let art = IniFile::from_str("[BODY]\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[BuildingTypes]\n0=TEST\n[TEST]\nImage=BODY\n"),
            &art,
        )
        .unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        let cameo = super::render_cameo("TEST", &assets, &rules, &palette).unwrap();
        assert_eq!([cameo.canvas_width, cameo.canvas_height], [60, 48]);

        let ini = IniFile::from_str("[SW]\nType=PsychicReveal\n");
        let sw = SuperWeaponType::from_ini_section("SW", ini.section("SW").unwrap());
        let cameo = super::render_superweapon_cameo(&sw, &assets, &palette, &rules).unwrap();
        assert_eq!([cameo.canvas_width, cameo.canvas_height], [60, 48]);
    }

    // These run through the production rules/art reader and actual atlas
    // loader, with a body SHP trap reproducing the reported wrong-art fallback.
    fn cameo_rules() -> crate::rules::ruleset::RuleSet {
        use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet};
        let art = IniFile::from_str(
            "[TEST]\nCameoPCX=wrong-type.pcx\n\
                 [IMAGE]\nImage=BODY\nCameo=OLDICON\nAltCameo=OLDALT\nCameoPCX=Normal.PCX\nAltCameoPCX=Promoted.PCX\n\
                 [BODY]\nCameoPCX=wrong-body.pcx\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[BuildingTypes]\n0=TEST\n[TEST]\nImage=IMAGE\n"),
            &art,
        )
        .unwrap();
        // The production loader installs the metadata after the fixed ART
        // rules pass; fixed-art input alone does not publish visual metadata.
        rules.install_art_data(ArtRegistry::from_ini(&art));
        rules
    }

    /// A 2x2, one-frame SHP whose four pixels are palette index 1.
    fn write_small_shp(dir: &crate::map::source::test_support::TestDirectory, name: &str) {
        let mut shp = Vec::new();
        for word in [0u16, 2, 2, 1] {
            shp.extend_from_slice(&word.to_le_bytes());
        }
        let mut frame = [0u8; 24];
        frame[4..6].copy_from_slice(&2u16.to_le_bytes());
        frame[6..8].copy_from_slice(&2u16.to_le_bytes());
        frame[8] = 1;
        frame[20..24].copy_from_slice(&32u32.to_le_bytes());
        shp.extend_from_slice(&frame);
        shp.extend_from_slice(&[1; 4]);
        dir.write(name, &shp);
    }

    fn write_old_cameos(dir: &crate::map::source::test_support::TestDirectory) {
        for name in ["oldicon.shp", "oldalt.shp", "body.shp"] {
            write_small_shp(dir, name);
        }
    }

    fn write_pcx(
        dir: &crate::map::source::test_support::TestDirectory,
        name: &str,
        color: [u8; 3],
    ) {
        let mut bytes = vec![0u8; 128];
        bytes[0] = 0x0a;
        bytes[2] = 1;
        bytes[3] = 8;
        bytes[8..10].copy_from_slice(&59u16.to_le_bytes());
        bytes[10..12].copy_from_slice(&47u16.to_le_bytes());
        bytes[65] = 1;
        bytes[66..68].copy_from_slice(&60u16.to_le_bytes());
        let mut pixels = vec![2u8; 60 * 48];
        pixels[..6].copy_from_slice(&[0, 1, 2, 3, 4, 5]);
        bytes.extend_from_slice(&pixels);
        bytes.push(0x0c);
        let mut palette = [0u8; 768];
        palette[0..3].copy_from_slice(&[10, 20, 30]); // index0 remains visible
        palette[3..6].copy_from_slice(&[255, 0, 255]); // F81F key
        palette[6..9].copy_from_slice(&color);
        palette[9..12].copy_from_slice(&[248, 3, 248]); // also F81F after packing
        palette[12..15].copy_from_slice(&[0, 0, 0]); // opaque black
        palette[15..18].copy_from_slice(&[248, 0, 240]); // F81E, not the key
        bytes.extend_from_slice(&palette);
        dir.write(name, &bytes);
    }

    /// Runs for a game Ares plays in and one it does not.
    #[test]
    fn cameo_pcx_feature_gate_embedded_palette_and_packed_key() {
        for ares in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares);
            assert_eq!(cameo_rules().ares(), ares);
            cameo_pcx_case();
        }
    }

    fn cameo_pcx_case() {
        use crate::{
            assets::asset_manager::AssetManager, assets::pal_file::Palette,
            map::source::test_support::TestDirectory,
        };
        let dir = TestDirectory::new("cameo-pcx");
        write_old_cameos(&dir);
        write_pcx(&dir, "normal.pcx", [17, 41, 83]);
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let wrong_palette = Palette::from_rgb(|_| [200, 10, 180]);
        let rules = cameo_rules();
        let cameo = super::render_cameo("TEST", &assets, &rules, &wrong_palette).unwrap();
        if rules.ares() {
            assert_eq!([cameo.canvas_width, cameo.canvas_height], [60, 48]);
            assert_eq!(&cameo.rgba[0..4], &[10, 20, 30, 255]);
            assert_eq!(&cameo.rgba[4..8], &[255, 0, 255, 0]);
            assert_eq!(&cameo.rgba[8..12], &[17, 41, 83, 255]);
            assert_eq!(cameo.rgba[15], 0, "packed F81F is transparent too");
            // Original6BA580 word control: F81F skips,0000 andF81E write.
            assert_eq!(&cameo.rgba[16..20], &[0, 0, 0, 255]);
            assert_eq!(cameo.rgba[23], 255);
        } else {
            assert_eq!([cameo.canvas_width, cameo.canvas_height], [2, 2]);
            assert_eq!(&cameo.rgba[0..4], &[200, 10, 180, 255]);
        }
    }

    #[test]
    fn a_24_bit_pcx_loads_only_with_phobos() {
        // 2x1 in three RLE planes: magenta, then a colour. `C1 FF` is a
        // one-byte run; a literal FF would read as a run marker.
        let mut bytes = vec![0u8; 128];
        bytes[0] = 0x0a;
        bytes[2] = 1;
        bytes[3] = 8;
        bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
        bytes[65] = 3;
        bytes[66..68].copy_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&[0xc1, 0xff, 17]); // red plane
        bytes.extend_from_slice(&[0, 41]); // green plane
        bytes.extend_from_slice(&[0xc1, 0xff, 83]); // blue plane
        let image = super::decode_native_pcx(&bytes);
        #[cfg(feature = "phobos")]
        {
            let image = image.unwrap();
            assert_eq!([image.width, image.height], [2, 1]);
            assert_eq!(image.rgba, [255, 0, 255, 0, 17, 41, 83, 255]);
        }
        #[cfg(not(feature = "phobos"))]
        {
            assert!(image.is_none());
        }
    }

    /// Ares SidebarPalette (hooks 6A9948/6A9A2A): a loadable palette draws the
    /// SW cameo SHP; a missing file keeps CAMEO.PAL.
    #[test]
    fn superweapon_sidebar_palette_draws_its_cameo() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::{
            assets::asset_manager::AssetManager, assets::pal_file::Palette,
            map::source::test_support::TestDirectory, rules::ini_parser::IniFile,
            rules::ruleset::RuleSet,
        };
        let dir = TestDirectory::new("sw-sidebar-palette");
        write_small_shp(&dir, "swicon.shp");
        let mut pal = vec![0u8; 768];
        pal[3..6].copy_from_slice(&[10, 20, 30]);
        dir.write("swicon.pal", &pal);
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let cameo = Palette::from_rgb(|_| [1, 2, 3]);
        let custom = Palette::from_bytes(&pal).unwrap();
        for (key, palette) in [("swicon.pal", &custom), ("missing.pal", &cameo)] {
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[SuperWeaponTypes]\n0=Cell\n[Cell]\nSidebarImage=SWICON\nSidebarPalette={key}\n"
            )))
            .unwrap();
            let sw = rules.super_weapon("Cell").unwrap();
            let drawn = super::render_superweapon_cameo(sw, &assets, &cameo, &rules).unwrap();
            let shp = assets.get_ref("SWICON.SHP").unwrap();
            let expected = super::render_shp_frame0("Cell", shp, palette).unwrap();
            assert_eq!(drawn.rgba, expected.rgba, "{key}");
        }
    }

    /// Ares CameoPalette (StripClass_Draw_Main 1005E390, hook 0x6A9A2A): a
    /// loadable art palette draws the type's SHP cameo and its AltCameo; a
    /// missing file keeps CAMEO.PAL.
    #[test]
    fn techno_cameo_palette_draws_its_shp_cameos() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::{
            assets::asset_manager::AssetManager,
            assets::pal_file::Palette,
            map::source::test_support::TestDirectory,
            rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet},
        };
        let dir = TestDirectory::new("techno-cameo-palette");
        write_old_cameos(&dir);
        let mut pal = vec![0u8; 768];
        pal[3..6].copy_from_slice(&[10, 20, 30]);
        dir.write("tankicon.pal", &pal);
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let cameo = Palette::from_rgb(|_| [1, 2, 3]);
        let custom = Palette::from_bytes(&pal).unwrap();
        for (key, palette) in [("tankicon.pal", &custom), ("missing.pal", &cameo)] {
            let art = IniFile::from_str(&format!(
                "[TEST]\nCameo=OLDICON\nAltCameo=OLDALT\nCameoPalette={key}\n"
            ));
            let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
                &IniFile::from_str("[BuildingTypes]\n0=TEST\n[TEST]\nStrength=1\n"),
                &art,
            )
            .unwrap();
            rules.install_art_data(ArtRegistry::from_ini(&art));
            for (drawn, file) in [
                (
                    super::render_cameo("TEST", &assets, &rules, &cameo),
                    "OLDICON.SHP",
                ),
                (
                    super::render_alt_cameo("TEST", &assets, &rules, &cameo),
                    "OLDALT.SHP",
                ),
            ] {
                let shp = assets.get_ref(file).unwrap();
                let expected = super::render_shp_frame0("TEST", shp, palette).unwrap();
                assert_eq!(drawn.unwrap().rgba, expected.rgba, "{key} {file}");
            }
        }
    }

    #[test]
    fn promoted_pcx_falls_back_to_plain_pcx_before_legacy_alt_shp() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::{
            assets::asset_manager::AssetManager, assets::pal_file::Palette,
            map::source::test_support::TestDirectory,
        };
        let dir = TestDirectory::new("cameo-promoted-pcx");
        write_old_cameos(&dir);
        write_pcx(&dir, "normal.pcx", [20, 40, 60]);
        let palette = Palette::from_rgb(|_| [1, 2, 3]);
        let rules = cameo_rules();
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let normal = super::render_alt_cameo("TEST", &assets, &rules, &palette).unwrap();
        assert_eq!(normal.kind, super::CameoKind::Promoted);
        assert_eq!([normal.canvas_width, normal.canvas_height], [60, 48]);
        assert_eq!(&normal.rgba[8..12], &[20, 40, 60, 255]);
        write_pcx(&dir, "promoted.pcx", [80, 90, 100]);
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let promoted = super::render_alt_cameo("TEST", &assets, &rules, &palette).unwrap();
        assert_eq!(promoted.kind, super::CameoKind::Promoted);
        assert_eq!(&promoted.rgba[8..12], &[80, 90, 100, 255]);
    }

    #[test]
    fn missing_and_invalid_pcx_keep_the_existing_shp_path() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::{
            assets::asset_manager::AssetManager, assets::pal_file::Palette,
            map::source::test_support::TestDirectory,
        };
        let dir = TestDirectory::new("cameo-invalid-pcx");
        write_old_cameos(&dir);
        dir.write("normal.pcx", b"not a PCX");
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let palette = Palette::from_rgb(|_| [1, 2, 3]);
        let rules = cameo_rules();
        let normal = super::render_cameo("TEST", &assets, &rules, &palette).unwrap();
        let promoted = super::render_alt_cameo("TEST", &assets, &rules, &palette).unwrap();
        assert_eq!([normal.canvas_width, normal.canvas_height], [2, 2]);
        assert_eq!([promoted.canvas_width, promoted.canvas_height], [2, 2]);
    }

    /// Runs for a game Ares plays in and one it does not.
    #[test]
    fn superweapon_pcx_key_and_shp_fallback_share_the_projected_identity() {
        for ares in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares);
            superweapon_pcx_case();
        }
    }

    fn superweapon_pcx_case() {
        use crate::{
            assets::asset_manager::AssetManager,
            assets::pal_file::Palette,
            map::source::test_support::TestDirectory,
            rules::{ini_parser::IniFile, superweapon_type::SuperWeaponType},
        };
        let dir = TestDirectory::new("superweapon-pcx");
        write_old_cameos(&dir);
        let ini = IniFile::from_str(
            "[SW]\nType=PsychicReveal\nSidebarImage=oldicon\nSidebarPCX=Normal.PCX\n",
        );
        let sw = SuperWeaponType::from_ini_section("SW", ini.section("SW").unwrap());
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let palette = Palette::from_rgb(|_| [1, 2, 3]);
        let rules = cameo_rules();
        let fallback = super::render_superweapon_cameo(&sw, &assets, &palette, &rules).unwrap();
        assert_eq!([fallback.canvas_width, fallback.canvas_height], [2, 2]);
        write_pcx(&dir, "normal.pcx", [30, 50, 70]);
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let selected = super::render_superweapon_cameo(&sw, &assets, &palette, &rules).unwrap();
        if rules.ares() {
            assert_eq!(fallback.type_id, "SW");
            assert_eq!(selected.type_id, "SW");
            assert_eq!([selected.canvas_width, selected.canvas_height], [60, 48]);
            let ini = IniFile::from_str("[PCXONLY]\nType=PsychicReveal\nSidebarPCX=Normal.PCX\n");
            let pcx_only =
                SuperWeaponType::from_ini_section("PCXONLY", ini.section("PCXONLY").unwrap());
            assert!(
                super::render_superweapon_cameo(&pcx_only, &assets, &palette, &rules).is_some()
            );
        } else {
            assert_eq!(selected.type_id, "SW");
            assert_eq!([selected.canvas_width, selected.canvas_height], [2, 2]);
        }
    }

    #[test]
    fn shared_missing_pcx_keeps_per_type_shp_and_object_namespaces() {
        use crate::{
            assets::{asset_manager::AssetManager, pal_file::Palette},
            map::source::test_support::TestDirectory,
            rules::{ini_parser::IniFile, ruleset::RuleSet},
        };
        let dir = TestDirectory::new("cameo-type-identities");
        write_old_cameos(&dir);
        let original = std::fs::read(dir.path().join("oldicon.shp")).unwrap();
        for (name, index) in [("object.shp", 1), ("red.shp", 2), ("blue.shp", 3)] {
            let mut shp = original.clone();
            let start = shp.len() - 4;
            shp[start..].fill(index);
            dir.write(name, &shp);
        }
        let ini = IniFile::from_str(
            "[VehicleTypes]\n0=SHARED\n[SuperWeaponTypes]\n0=SHARED\n1=OTHER\n\
             [SHARED]\nType=PsychicReveal\nSidebarImage=red\nSidebarPCX=missing.pcx\n\
             [OTHER]\nType=PsychicReveal\nSidebarImage=blue\nSidebarPCX=missing.pcx\n",
        );
        let art = IniFile::from_str("[SHARED]\nCameo=object\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let palette = Palette::from_rgb(|index| match index {
            1 => [10, 20, 30],
            2 => [200, 20, 30],
            3 => [10, 20, 230],
            _ => [0, 0, 0],
        });
        let cameos = super::collect_sidebar_cameos(&assets, &rules, &palette);
        let pixel = |kind, id| {
            let cameo = cameos
                .iter()
                .find(|cameo| cameo.kind == kind && cameo.type_id == id)
                .unwrap();
            cameo.rgba[..4].to_vec()
        };
        assert_eq!(
            pixel(super::CameoKind::Ordinary, "SHARED"),
            [10, 20, 30, 255]
        );
        assert_eq!(
            pixel(super::CameoKind::SuperWeapon, "SHARED"),
            [200, 20, 30, 255]
        );
        assert_eq!(
            pixel(super::CameoKind::SuperWeapon, "OTHER"),
            [10, 20, 230, 255]
        );
    }

    #[test]
    fn loaded_transparent_pcx_does_not_select_any_shp_fallback() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::{
            assets::{asset_manager::AssetManager, pal_file::Palette},
            map::source::test_support::TestDirectory,
        };
        let dir = TestDirectory::new("cameo-transparent-pcx");
        write_old_cameos(&dir);
        write_pcx(&dir, "normal.pcx", [255, 0, 255]);
        let path = dir.path().join("normal.pcx");
        let mut bytes = std::fs::read(&path).unwrap();
        let palette = bytes.len() - 768;
        for rgb in bytes[palette..].chunks_exact_mut(3) {
            rgb.copy_from_slice(&[255, 0, 255]);
        }
        dir.write("normal.pcx", &bytes);
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let palette = Palette::from_rgb(|_| [1, 2, 3]);
        let rules = cameo_rules();
        for cameo in [
            super::render_cameo("TEST", &assets, &rules, &palette).unwrap(),
            super::render_alt_cameo("TEST", &assets, &rules, &palette).unwrap(),
        ] {
            assert_eq!([cameo.width, cameo.height], [60, 48]);
            assert!(cameo.rgba.chunks_exact(4).all(|pixel| pixel[3] == 0));
        }
    }

    #[test]
    fn pcx_source_dimensions_do_not_resize_the_native_cameo_canvas() {
        use crate::{
            assets::asset_manager::AssetManager, map::source::test_support::TestDirectory,
        };
        let dir = TestDirectory::new("cameo-pcx-dimensions");
        write_pcx(&dir, "wide.pcx", [20, 40, 60]);
        let bytes = std::fs::read(dir.path().join("wide.pcx")).unwrap();
        let mut wide = bytes[..128].to_vec();
        wide[8..10].copy_from_slice(&63u16.to_le_bytes());
        wide[66..68].copy_from_slice(&64u16.to_le_bytes());
        wide.extend(std::iter::repeat_n(2, 64 * 48));
        wide.extend_from_slice(&bytes[bytes.len() - 769..]);
        dir.write("wide.pcx", &wide);
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let cameo = super::render_pcx_cameo("TEST", "wide.pcx", &assets, None).unwrap();
        assert_eq!([cameo.width, cameo.height], [64, 48]);
        assert_eq!([cameo.canvas_width, cameo.canvas_height], [60, 48]);
    }

    /// VERA-only, experimental (docs/picture-model-art.md, "Interface
    /// art"): `NAME.png` beside a PCX a rules key names is one frame, the
    /// PCX's size times a whole scale, shrunk to it; with no PCX
    /// `PictureSize=` of the section `NAME` sizes it, else its own size.
    #[test]
    fn a_picture_beside_a_named_pcx_takes_its_size_or_picture_size() {
        use crate::{
            assets::asset_manager::AssetManager, map::source::test_support::TestDirectory,
            render::interface_picture::PictureSizes, rules::ini_parser::IniFile,
        };
        let dir = TestDirectory::new("interface-pcx-picture");
        write_pcx(&dir, "side.pcx", [20, 40, 60]);
        let side = super::load_native_pcx(
            &AssetManager::from_loose_root_for_test(dir.path()),
            "side.pcx",
        )
        .unwrap();
        let red = |width: u32, height: u32| {
            let frame = [255u8, 0, 0, 255].repeat((width * height) as usize);
            crate::assets::picture_file::encode_frames(width, height, &[frame]).unwrap()
        };
        dir.write("side.png", &red(side.width * 2, side.height * 2));
        dir.write("lone.png", &red(8, 4));
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let none = PictureSizes::None;
        let image = super::load_interface_pcx(&assets, "side.pcx", none).unwrap();
        assert_eq!([image.width, image.height], [side.width, side.height]);
        assert_eq!(image.rgba[..4], [255, 0, 0, 255], "the picture's pixels");
        let image = super::load_interface_pcx(&assets, "lone.pcx", none).unwrap();
        assert_eq!([image.width, image.height], [8, 4], "1x at its own size");
        let art = IniFile::from_str("[LONE]\nPictureSize=4,2\n");
        let image =
            super::load_interface_pcx(&assets, "lone.pcx", PictureSizes::Ini(&art)).unwrap();
        assert_eq!([image.width, image.height], [4, 2], "2x of PictureSize=");
        assert!(super::load_interface_pcx(&assets, "absent.pcx", none).is_none());
    }

    #[test]
    fn original_pcx_surface_selectors_choose_the_same_loaded_art() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::{
            assets::{asset_manager::AssetManager, pal_file::Palette},
            map::source::test_support::TestDirectory,
            rules::{ini_parser::IniFile, superweapon_type::SuperWeaponType},
        };
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/sidebar_oracle/pcx_cameos.json",
        ))
        .unwrap();
        for (index, control) in native["selectors"].as_array().unwrap().iter().enumerate() {
            let dir = TestDirectory::new(&format!("pcx-native-selector-{index}"));
            write_old_cameos(&dir);
            if control["normal_surface"].as_u64().unwrap() != 0 {
                write_pcx(&dir, "normal.pcx", [20, 40, 60]);
            }
            if control["promoted_surface"].as_u64().unwrap() != 0 {
                write_pcx(&dir, "promoted.pcx", [80, 90, 100]);
            }
            let assets = AssetManager::from_loose_root_for_test(dir.path());
            let palette = Palette::from_rgb(|_| [1, 2, 3]);
            let rules = cameo_rules();
            let selected = if control["elite"].as_bool().unwrap() {
                super::render_alt_cameo("TEST", &assets, &rules, &palette)
            } else {
                super::render_cameo("TEST", &assets, &rules, &palette)
            }
            .unwrap();
            let surface = control["selected_surface"].as_u64().unwrap();
            if surface == 0 {
                assert_eq!([selected.width, selected.height], [2, 2], "{control}");
            } else {
                let color = if surface == control["normal_surface"].as_u64().unwrap() {
                    [20, 40, 60]
                } else {
                    [80, 90, 100]
                };
                assert_eq!(&selected.rgba[8..11], &color, "{control}");
            }
        }
        for (index, control) in native["superweapons"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let dir = TestDirectory::new(&format!("pcx-native-super-{index}"));
            write_old_cameos(&dir);
            if control["surface"].as_u64().unwrap() != 0 {
                write_pcx(&dir, "normal.pcx", [20, 40, 60]);
            }
            let ini = IniFile::from_str(
                "[SW]\nType=PsychicReveal\nSidebarPCX=normal.pcx\nSidebarImage=oldicon\n",
            );
            let sw = SuperWeaponType::from_ini_section("SW", ini.section("SW").unwrap());
            let assets = AssetManager::from_loose_root_for_test(dir.path());
            let palette = Palette::from_rgb(|_| [1, 2, 3]);
            let rules = cameo_rules();
            let selected = super::render_superweapon_cameo(&sw, &assets, &palette, &rules).unwrap();
            let expected_width = if control["selected_surface"].as_u64().unwrap() == 0 {
                2
            } else {
                60
            };
            assert_eq!(selected.width, expected_width, "{control}");
            assert_eq!(selected.kind, super::CameoKind::SuperWeapon);
        }
    }

    #[test]
    fn original_pcx_palette_and_packed_word_writes_match_rgba_keying() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/sidebar_oracle/pcx_cameos.json",
        ))
        .unwrap();
        let presentation = crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION;
        let format = presentation.format;
        for (rgb, word) in native["palette"]["rgb"]
            .as_array()
            .unwrap()
            .iter()
            .zip(native["palette"]["words"].as_array().unwrap())
        {
            let rgb = [
                rgb[0].as_u64().unwrap() as u8,
                rgb[1].as_u64().unwrap() as u8,
                rgb[2].as_u64().unwrap() as u8,
            ];
            assert_eq!(u64::from(format.pack_rgb8(rgb)), word.as_u64().unwrap());
        }
        for control in native["blits"].as_array().unwrap() {
            let source = control["source_words"].as_array().unwrap();
            let mut rgba: Vec<u8> = source
                .iter()
                .flat_map(|word| {
                    let rgb = format.unpack_rgb8(word.as_u64().unwrap() as u16);
                    [rgb[0], rgb[1], rgb[2], 255]
                })
                .collect();
            presentation.apply_packed_color_key_rgba8(&mut rgba, [255, 0, 255]);
            let pitch = control["destination_size"][0].as_u64().unwrap() as usize;
            let width = control["source_size"][0].as_u64().unwrap() as usize;
            let x = control["rectangle"][0].as_u64().unwrap() as usize;
            let y = control["rectangle"][1].as_u64().unwrap() as usize;
            for (index, pixel) in rgba.chunks_exact(4).enumerate() {
                let destination = (y + index / width) * pitch + x + index % width;
                let original_wrote =
                    control["after_words"][destination] != control["before_words"][destination];
                assert_eq!(
                    pixel[3] != 0,
                    original_wrote,
                    "{} pixel{index}",
                    control["name"]
                );
            }
        }
    }

    /// VERA-only (docs/picture-model-art.md): a 2x cameo picture draws on
    /// the 60x48 cameo canvas, cropped to its drawn pixels; one of another
    /// size cannot be drawn.
    #[test]
    fn a_cameo_picture_shrinks_onto_the_cameo_canvas() {
        use crate::assets::picture_file::encode_frames;
        let directory = crate::map::source::test_support::TestDirectory::new("cameo-picture");
        let mut rgba = vec![0u8; 120 * 96 * 4];
        for y in 10..20 {
            for x in 4..24 {
                let at = (y * 120 + x) * 4;
                rgba[at..at + 4].copy_from_slice(&[90, 80, 70, 255]);
            }
        }
        directory.write("icon.png", &encode_frames(120, 96, &[rgba]).unwrap());
        directory.write(
            "odd.png",
            &encode_frames(61, 48, &[vec![255; 61 * 48 * 4]]).unwrap(),
        );
        let assets =
            crate::assets::asset_manager::AssetManager::from_loose_root_for_test(directory.path());

        let cameo = super::render_picture_cameo("GI", "icon.png", &assets).unwrap();
        assert_eq!([cameo.canvas_width, cameo.canvas_height], [60, 48]);
        assert_eq!(
            [cameo.crop_x, cameo.crop_y, cameo.width, cameo.height],
            [2, 5, 10, 5]
        );
        assert!(
            cameo
                .rgba
                .chunks_exact(4)
                .all(|pixel| pixel == [90, 80, 70, 255])
        );
        assert!(super::render_picture_cameo("GI", "odd.png", &assets).is_none());
    }
}
