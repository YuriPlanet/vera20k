//! Preview texture and start-marker sprite helpers for the skirmish shell.
//!
//! Keeps preview decoding, random-map preview cache handling, and live
//! marker sprite projection separate from the shell render orchestration.

use std::path::Path;

use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
use crate::app::frontend::shell_art::{EmptyMapPreview, ShellArt, SkirmishPreviewTexture};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::mods::Mods;
use crate::ui::game_screen::GameScreen;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::app::input::state::MatchInputState;
use crate::map::scenario_menu::MapMenuEntry;
use crate::app::maps::Maps;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::app::strings::Strings;
use crate::assets::asset_manager::AssetManager;
use crate::map::preview::{DecodedPreview, PreviewSourceBounds};
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::skirmish_shell_chrome::{SkirmishShellChromeAtlas, SkirmishShellChromeEntry};
use crate::rules::ini_parser::IniFile;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::ShellScale;
use crate::ui::skirmish_shell::RectPx;

use super::chrome::{push_entry_grown, push_entry_sized, push_solid_rect_px};
use super::{SHELL_PREVIEW_SURFACE_DEPTH, START_MARKER_OFFSET_X, START_MARKER_OFFSET_Y};

/// The enlarged preview's margin from the window's edges, in retail pixels.
const ZOOM_MARGIN: f32 = 12.0;
/// The opacity of the black over the screen behind the enlarged preview. The
/// shell target blends in linear light, so the screen keeps 7% of its light,
/// which shows at about 30% of its brightness.
const ZOOM_DIM: f32 = 0.93;
/// The enlarged picture's frame.
const ZOOM_FRAME_RGB: [f32; 3] = [0.55, 0.55, 0.55];
/// Above every shell draw but the cursor; shell draws keep their order.
const ZOOM_DEPTH: f32 = 0.00020;

/// A LAN guest whose map did not verify shows the host's `Preview.bin`, or
/// nothing until it arrives (`0x005E1D3B` skips a null preview).
pub fn ensure_received_preview_texture(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    received: Option<(u32, &crate::map::preview::DecodedPreview)>,
) {
    shell_art.show_received_preview(renderer, received);
}

/// How start positions are rendered over a map preview, chosen from the
/// preview's fitted size and marker density so small maps keep classic
/// numbered badges while 30–120-start maps stay legible instead of turning
/// into overlapping digits.
#[derive(Debug, Clone, Copy, PartialEq)]
enum StartMarkerStyle {
    /// Classic `STARTBUT.SHP` badge and full-size yellow number.
    Retail,
    /// Scaled `STARTBUT.SHP` badge and centred compact yellow number (for
    /// dense maps on large or zoomed previews where numbers still fit).
    CompactNumbered { factor: f32 },
    /// Crisp dark-crimson-framed yellow tactical pip with no digits (for dense
    /// maps inside compact preview boxes).
    CompactPip { base_size: i32 },
}

/// Dark crimson rim and classic RA2 red body for compact dense-map start pips.
const COMPACT_PIP_RIM_RGB: [f32; 3] = [0.24, 0.0, 0.0];
const COMPACT_PIP_BODY_RGB: [f32; 3] = [0.85, 0.06, 0.0];

/// Choose the marker rendering style for `projected_positions` inside
/// `fitted_preview_rect` at `scale`.
///
/// Maps with up to 8 starts always keep classic numbered badges. Past 8
/// starts, both the average cell spacing and the 15th-percentile nearest-
/// neighbor spacing (in authored 800x600 pixels) decide whether full numbers,
/// compact centred numbers, or crisp tactical pips fit cleanly without hiding
/// the map.
fn preview_start_marker_style(
    fitted_preview_rect: RectPx,
    projected_positions: &[(i32, i32)],
    scale: ShellScale,
) -> StartMarkerStyle {
    let count = projected_positions.len();
    if count <= crate::ui::skirmish_shell::SKIRMISH_ROW_COUNT
        || fitted_preview_rect.w <= 0
        || fitted_preview_rect.h <= 0
    {
        return StartMarkerStyle::Retail;
    }
    let inv_scale = 1.0 / scale.factor().max(0.01);
    let base_w = fitted_preview_rect.w as f32 * inv_scale;
    let base_h = fitted_preview_rect.h as f32 * inv_scale;
    let avg_spacing = ((base_w * base_h) / count as f32).sqrt();

    if avg_spacing < 16.0 {
        return StartMarkerStyle::CompactPip { base_size: 4 };
    }
    let mut nearest: Vec<f32> = projected_positions
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            let min_sq = projected_positions
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, &(ox, oy))| {
                    let dx = x as f32 - ox as f32;
                    let dy = y as f32 - oy as f32;
                    dx * dx + dy * dy
                })
                .fold(f32::INFINITY, f32::min);
            min_sq.sqrt() * inv_scale
        })
        .collect();
    nearest.sort_by(f32::total_cmp);
    let p15 = nearest[count * 15 / 100];

    if avg_spacing >= 72.0 && p15 >= 30.0 {
        StartMarkerStyle::Retail
    } else if avg_spacing >= 44.0 && p15 >= 16.0 {
        StartMarkerStyle::CompactNumbered { factor: 0.72 }
    } else if p15 < 11.5 {
        StartMarkerStyle::CompactPip { base_size: 4 }
    } else {
        StartMarkerStyle::CompactPip { base_size: 5 }
    }
}

/// Paint start positions over `fitted_preview_rect` using the density-aware
/// [`StartMarkerStyle`]: retail badges for 1–8 starts and uncrowded zooms,
/// compact centred numbered badges for dense zooms, and crisp tactical pips
/// for dense compact previews.
#[allow(clippy::too_many_arguments)]
pub(super) fn push_preview_start_markers(
    sprites: &mut Vec<SpriteInstance>,
    labels: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    bit_font: &BitFont,
    chooser_rect: Option<RectPx>,
    projected_positions: &[(i32, i32)],
    scale: ShellScale,
    sprite_depth: f32,
    label_depth: f32,
) {
    let Some(fitted_preview_rect) = chooser_rect else {
        push_start_marker_sprites(sprites, atlas, projected_positions, scale, sprite_depth);
        super::text::push_start_marker_labels(
            labels,
            bit_font,
            projected_positions,
            scale,
            label_depth,
        );
        return;
    };
    push_preview_start_markers_with(
        sprites,
        labels,
        atlas.start_marker,
        atlas.white_pixel,
        bit_font,
        fitted_preview_rect,
        projected_positions,
        scale,
        sprite_depth,
        label_depth,
    );
}

#[allow(clippy::too_many_arguments)]
fn push_preview_start_markers_with(
    sprites: &mut Vec<SpriteInstance>,
    labels: &mut Vec<SpriteInstance>,
    start_marker: Option<SkirmishShellChromeEntry>,
    white_pixel: Option<SkirmishShellChromeEntry>,
    bit_font: &BitFont,
    fitted_preview_rect: RectPx,
    projected_positions: &[(i32, i32)],
    scale: ShellScale,
    sprite_depth: f32,
    label_depth: f32,
) {
    match preview_start_marker_style(fitted_preview_rect, projected_positions, scale) {
        StartMarkerStyle::Retail => {
            if let Some(marker) = start_marker {
                for &(x, y) in projected_positions {
                    let (marker_x, marker_y) = start_marker_top_left(x, y, scale);
                    push_entry_grown(sprites, marker, marker_x, marker_y, scale, sprite_depth);
                }
            }
            super::text::push_start_marker_labels(
                labels,
                bit_font,
                projected_positions,
                scale,
                label_depth,
            );
        }
        StartMarkerStyle::CompactNumbered { factor } => {
            push_compact_numbered_markers(
                sprites,
                labels,
                start_marker,
                bit_font,
                fitted_preview_rect,
                projected_positions,
                scale.factor() * factor,
                sprite_depth,
                label_depth,
            );
        }
        StartMarkerStyle::CompactPip { base_size } => {
            push_compact_start_pips(
                sprites,
                white_pixel,
                fitted_preview_rect,
                projected_positions,
                base_size,
                scale,
                sprite_depth,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_compact_numbered_markers(
    sprites: &mut Vec<SpriteInstance>,
    labels: &mut Vec<SpriteInstance>,
    start_marker: Option<SkirmishShellChromeEntry>,
    bit_font: &BitFont,
    fitted: RectPx,
    projected_positions: &[(i32, i32)],
    glyph_scale: f32,
    sprite_depth: f32,
    label_depth: f32,
) {
    let min_x = fitted.x as f32;
    let max_x = (fitted.x + fitted.w) as f32;
    let min_y = fitted.y as f32;
    let max_y = (fitted.y + fitted.h) as f32;
    for (idx, &(x, y)) in projected_positions.iter().enumerate() {
        let label = (idx + 1).to_string();
        let text_w = bit_font.text_width(&label) as f32 * glyph_scale;
        let text_h = bit_font.glyph_height() * glyph_scale;
        let (center_x, top_y) = if let Some(marker) = start_marker {
            let w = (marker.pixel_size[0] * glyph_scale).round().max(1.0);
            let h = (marker.pixel_size[1] * glyph_scale).round().max(1.0);
            let mx = (x as f32 + START_MARKER_OFFSET_X as f32 * glyph_scale)
                .clamp(min_x, (max_x - w).max(min_x));
            let my = (y as f32 + START_MARKER_OFFSET_Y as f32 * glyph_scale)
                .clamp(min_y, (max_y - h).max(min_y));
            push_entry_sized(sprites, marker, mx, my, [w, h], sprite_depth);
            (mx + w * 0.5, my)
        } else {
            (
                x as f32,
                y as f32 + START_MARKER_OFFSET_Y as f32 * glyph_scale,
            )
        };
        let lx = (center_x - text_w * 0.5).clamp(min_x, (max_x - text_w).max(min_x));
        let ly = top_y.clamp(min_y, (max_y - text_h).max(min_y));
        labels.extend(bit_font.build_text(
            &label,
            lx,
            ly,
            glyph_scale,
            label_depth,
            super::SHELL_LABEL_TEXT_RGB,
            [0.0, 0.0],
        ));
    }
}

fn push_compact_start_pips(
    sprites: &mut Vec<SpriteInstance>,
    white_pixel: Option<SkirmishShellChromeEntry>,
    fitted: RectPx,
    projected_positions: &[(i32, i32)],
    base_size: i32,
    scale: ShellScale,
    depth: f32,
) {
    let Some(pixel) = white_pixel else {
        return;
    };
    let outer = ((base_size as f32 * scale.factor()).round() as i32).max(4);
    let max_x = (fitted.x + fitted.w - outer).max(fitted.x);
    let max_y = (fitted.y + fitted.h - outer).max(fitted.y);
    for &(x, y) in projected_positions {
        let px = (x - outer / 2).clamp(fitted.x, max_x);
        let py = (y - outer / 2).clamp(fitted.y, max_y);
        push_solid_rect_px(
            sprites,
            Some(pixel),
            RectPx::new(px, py, outer, outer),
            COMPACT_PIP_RIM_RGB,
            depth,
        );
        if outer >= 6 {
            push_solid_rect_px(
                sprites,
                Some(pixel),
                RectPx::new(px + 1, py + 1, outer - 2, outer - 2),
                COMPACT_PIP_BODY_RGB,
                depth - 0.000005,
            );
            push_solid_rect_px(
                sprites,
                Some(pixel),
                RectPx::new(px + 2, py + 2, outer - 4, outer - 4),
                super::SHELL_LABEL_TEXT_RGB,
                depth - 0.00001,
            );
        } else {
            push_solid_rect_px(
                sprites,
                Some(pixel),
                RectPx::new(px + 1, py + 1, outer - 2, outer - 2),
                super::SHELL_LABEL_TEXT_RGB,
                depth - 0.00001,
            );
        }
    }
}

pub fn push_start_marker_sprites(
    out: &mut Vec<SpriteInstance>,
    atlas: &SkirmishShellChromeAtlas,
    projected_positions: &[(i32, i32)],
    scale: ShellScale,
    depth: f32,
) {
    let Some(marker) = atlas.start_marker else {
        return;
    };
    for &(x, y) in projected_positions {
        let (marker_x, marker_y) = start_marker_top_left(x, y, scale);
        push_entry_grown(out, marker, marker_x, marker_y, scale, depth);
    }
}

/// The marker is authored to sit on its projected anchor; a stretched preview
/// grows the art and the offset together, so it stays centred on the same point.
pub fn start_marker_top_left(anchor_x: i32, anchor_y: i32, scale: ShellScale) -> (i32, i32) {
    (
        anchor_x + (START_MARKER_OFFSET_X as f32 * scale.factor()).round() as i32,
        anchor_y + (START_MARKER_OFFSET_Y as f32 * scale.factor()).round() as i32,
    )
}

/// One start marker as `DrawStartPositions 0x00640710` draws it at retail
/// scale, for pictures of a map drawn outside the shell: RGBA, with the anchor
/// at `origin`.
pub struct StartMarkerPicture {
    pub width: u32,
    pub height: u32,
    pub origin: (i32, i32),
    pub rgba: Vec<u8>,
}

/// `art` (STARTBUT.SHP) at the marker offset, then `label` in `font` at the
/// number's offset and colour, its glyphs advanced as `BitFont::build_text`
/// advances them. None when `font` lacks one of the label's glyphs.
pub fn start_marker_picture(
    art: &crate::render::chrome_atlas::ChromePiece,
    font: &crate::assets::fnt_file::FntFile,
    label: &str,
) -> Option<StartMarkerPicture> {
    let glyphs = label
        .chars()
        .map(|ch| {
            u16::try_from(u32::from(ch))
                .ok()
                .and_then(|cp| font.glyph(cp))
        })
        .collect::<Option<Vec<_>>>()?;
    let spacing = crate::render::bit_font::CHAR_SPACING as i32;
    let text_w = font.text_width(label) as i32;
    let sprite = start_marker_top_left(0, 0, crate::ui::shell::geom::RETAIL_SCALE);
    let text = super::text::start_marker_label_origin(0, 0, crate::ui::shell::geom::RETAIL_SCALE);
    let (left, top) = (sprite.0.min(text.0), sprite.1.min(text.1));
    let right = (sprite.0 + art.width as i32).max(text.0 + text_w);
    let bottom = (sprite.1 + art.height as i32).max(text.1 + font.bitmap_rows as i32);
    let (width, height) = ((right - left) as u32, (bottom - top) as u32);
    let mut rgba = vec![0; width as usize * height as usize * 4];
    // Both the art and the glyphs are wholly opaque or clear.
    let mut put = |source: &[u8], source_w: u32, x: i32, y: i32, tint: Option<[u8; 3]>| {
        for (index, pixel) in source.chunks_exact(4).enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let (px, py) = (
                x + (index as u32 % source_w) as i32,
                y + (index as u32 / source_w) as i32,
            );
            let at = (py as usize * width as usize + px as usize) * 4;
            rgba[at..at + 3].copy_from_slice(&tint.unwrap_or([pixel[0], pixel[1], pixel[2]]));
            rgba[at + 3] = 255;
        }
    };
    put(&art.rgba, art.width, sprite.0 - left, sprite.1 - top, None);
    let tint = super::SHELL_LABEL_TEXT_RGB.map(|channel| (channel * 255.0).round() as u8);
    let mut x = text.0 - left;
    for glyph in glyphs {
        put(&glyph.rgba, glyph.width, x, text.1 - top, Some(tint));
        x += glyph.width as i32 + spacing;
    }
    Some(StartMarkerPicture {
        width,
        height,
        origin: (-left, -top),
        rgba,
    })
}

pub fn project_preview_start_positions(
    bounds: &PreviewSourceBounds,
    fitted_preview_rect: RectPx,
) -> Vec<(i32, i32)> {
    if fitted_preview_rect.w <= 0
        || fitted_preview_rect.h <= 0
        || bounds.width == 0
        || bounds.height == 0
    {
        return Vec::new();
    }

    // VERA authored maps can expose SKIRMISH_MAX_SLOT_COUNT admitted starts.
    // The projection remains the same for native maps. Reject a malformed
    // header as a whole rather than dropping one point and renumbering every
    // later start label.
    bounds
        .start_points
        .iter()
        .take(crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT)
        .map(|point| {
            let x_per_mille = ((i64::from(point.x) - i64::from(bounds.origin_x)) * 1000)
                / i64::from(bounds.width);
            let y_per_mille = ((i64::from(point.y) - i64::from(bounds.origin_y)) * 1000)
                / i64::from(bounds.height);
            let x = i64::from(fitted_preview_rect.x)
                .checked_add(x_per_mille.checked_mul(i64::from(fitted_preview_rect.w))? / 1000)?;
            let y = i64::from(fitted_preview_rect.y)
                .checked_add(y_per_mille.checked_mul(i64::from(fitted_preview_rect.h))? / 1000)?;
            Some((i32::try_from(x).ok()?, i32::try_from(y).ok()?))
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

pub fn selected_preview_texture_is_current(
    platform: &PlatformState,
    preview: Option<&SkirmishPreviewTexture>,
    settings: &RetailOptionsProfile,
    selected_map_idx: usize,
    preview_box: RectPx,
) -> bool {
    preview.is_some_and(|cached| {
        cached.shows_map(
            selected_map_idx,
            settings.shows_hd_map_previews(platform.capture.choices()),
            (preview_box.w, preview_box.h),
        )
    })
}

pub fn is_random_map_sentinel_file_name(file_name: &str) -> bool {
    // Map names can carry the game's own `\` separators, so split on both `\`
    // and `/` on every host (`Path::file_name` only knows the host's).
    let name = file_name.rsplit(['\\', '/']).next().unwrap_or(file_name);
    name.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED)
}

pub fn is_random_map_sentinel_entry(entry: &MapMenuEntry) -> bool {
    is_random_map_sentinel_file_name(&entry.file_name)
}

pub fn decode_randmap_preview_from_runtime_file()
-> Option<crate::map::preview::DecodedPreview> {
    let config = crate::util::config::GameConfig::load().ok()?;
    let preview_path = crate::map::source::random_map_dir(&config.paths.ra2_dir)
        .join(crate::map::skirmish_scenarios::RANDMAP_PREVIEW);
    let bytes = match crate::util::file_system::read(&preview_path) {
        Ok(bytes) => bytes,
        Err(err) => {
            log::warn!(
                "Failed to read runtime random map preview {}: {err}",
                preview_path.display()
            );
            return None;
        }
    };
    let pcx = match crate::assets::pcx_file::PcxFile::from_bytes(&bytes) {
        Ok(pcx) => pcx,
        Err(err) => {
            log::warn!(
                "Failed to decode runtime random map preview {}: {err}",
                preview_path.display()
            );
            return None;
        }
    };

    Some(crate::map::preview::DecodedPreview {
        width: u32::from(pcx.width),
        height: u32::from(pcx.height),
        rgba: pcx.to_rgba(None),
    })
}

pub fn decode_preview_for_map_entry(
    entry: &MapMenuEntry,
    ra2_dir: Option<&Path>,
    assets: Option<&AssetManager>,
) -> Option<DecodedPreview> {
    if is_random_map_sentinel_entry(entry) {
        return decode_randmap_preview_from_runtime_file();
    }

    if let Some(decoded) = entry.preview.decoded.as_ref() {
        return Some(decoded.clone());
    }

    if let Some(ra2_dir) = ra2_dir {
        // The game folder, then VERA's Maps folder, as every map lookup.
        let ini_path = crate::map::source::local_map_path(ra2_dir, &entry.file_name)
            .unwrap_or_else(|_| ra2_dir.join(&entry.file_name));
        if let Some(ini) = crate::map::source::read_map_ini_for_metadata(&ini_path)
            && let Some(preview) = decode_preview_from_ini(&ini, &entry.file_name)
        {
            return Some(preview);
        }
    }

    if let Some(assets) = assets {
        for candidate in crate::map::source::asset_map_candidates(&entry.file_name) {
            if let Some(bytes) = assets.get_ref(&candidate)
                && let Some(preview) = decode_preview_from_map_bytes(bytes, &candidate)
            {
                return Some(preview);
            }
        }
    }

    None
}

pub fn decode_preview_from_map_bytes(bytes: &[u8], source: &str) -> Option<DecodedPreview> {
    let ini = match IniFile::from_bytes(bytes) {
        Ok(ini) => ini,
        Err(err) => {
            log::warn!("Failed to parse map INI for preview from {source}: {err}");
            return None;
        }
    };
    decode_preview_from_ini(&ini, source)
}

pub fn decode_preview_from_ini(ini: &IniFile, source: &str) -> Option<DecodedPreview> {
    match crate::map::preview::decode_preview_image_from_ini(ini) {
        Ok(preview) => preview,
        Err(err) => {
            log::warn!("Failed to lazily decode map PreviewPack for {source}: {err}");
            None
        }
    }
}

/// Keep the preview texture in step with the setup dialog's generated image.
///
/// Returns true when the setup dialog owns the preview, so the caller skips the
/// chooser's own texture handling. While the dialog is up the box shows the
/// generated map and nothing else — before the first generate it stays empty
/// rather than borrowing whatever the chooser underneath had selected.
pub fn ensure_random_map_setup_preview_texture(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    shell: &SkirmishShellState,
) -> bool {
    let Some(modal) = shell.random_map_setup_modal() else {
        return false;
    };
    let generated = modal
        .generated_preview
        .as_ref()
        .map(|preview| (modal.preview_generation, preview));
    let selected_map_idx = shell.selected_map_idx();
    shell_art.show_generated_preview(renderer, selected_map_idx, generated);
    true
}

/// The file name of the record the preview box belongs to: what
/// [`crate::app::maps::Maps::picture_for_map`] asks the picture for. The
/// chooser's selection when it is up, the setup page's otherwise, both
/// through the same index ([`preview_map_idx`]).
pub fn selected_record_file_name<'a>(
    shell: &SkirmishShellState,
    maps: &'a Maps,
) -> Option<&'a str> {
    let index = preview_map_idx(shell, maps)?;
    maps.catalog()
        .records()
        .get(index)
        .map(|record| record.file_name.as_str())
}

/// The map the preview shows: while Choose Map shows, its highlighted map;
/// otherwise the committed one.
pub fn preview_map_idx(shell: &SkirmishShellState, maps: &Maps) -> Option<usize> {
    let chooser = shell
        .choose_map_modal()
        .filter(|_| shell.random_map_setup_modal().is_none() && shell.saved_seed_browser().is_none());
    // Neither saved seeds nor campaign stages have a map-library preview.
    if chooser.is_some_and(|modal| modal.random_maps_selected() || modal.campaigns_selected()) {
        return None;
    }
    chooser
        .and_then(|modal| modal.selected_record_index())
        .and_then(|record| maps.catalog().records().get(record))
        .and_then(|record| {
            maps.catalog()
                .shell_maps()
                .iter()
                .position(|map| map.file_name.eq_ignore_ascii_case(&record.file_name))
        })
        .or(Some(shell.selected_map_idx()))
}

pub fn ensure_selected_preview_texture(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    shell: &SkirmishShellState,
    screen: &GameScreen,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    mods: &Mods,
    maps: &mut Maps,
    process_assets: &ProcessAssets,
    settings: &RetailOptionsProfile,
    preview_box: RectPx,
) {
    if ensure_random_map_setup_preview_texture(renderer, shell_art, shell) {
        return;
    }
    let Some(selected_map_idx) = preview_map_idx(shell, maps) else {
        shell_art.clear_map_preview();
        return;
    };
    ensure_map_preview_texture(
        platform,
        config,
        renderer,
        shell_art,
        screen,
        multiplayer_shell_runtime,
        mods,
        maps,
        process_assets,
        settings,
        selected_map_idx,
        preview_box,
    );
}

/// Shared map preview cache used by offline and network setup/chooser pages,
/// for a preview drawn in `preview_box`.
pub fn ensure_map_preview_texture(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    screen: &GameScreen,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    mods: &Mods,
    maps: &mut Maps,
    process_assets: &ProcessAssets,
    settings: &RetailOptionsProfile,
    selected_map_idx: usize,
    preview_box: RectPx,
) {
    let selected_entry = maps.catalog().shell_maps().get(selected_map_idx).cloned();
    if let Some(entry) = selected_entry.as_ref() {
        multiplayer_shell_runtime.observe_map_preview(entry);
    }
    let selected_is_random_sentinel = selected_entry
        .as_ref()
        .is_some_and(is_random_map_sentinel_entry);
    let hd_setting = settings.shows_hd_map_previews(platform.capture.choices());
    let menus_draw = crate::app::shell_maps::menus_draw_pictures(screen);
    let empty = EmptyMapPreview {
        map: selected_map_idx,
        hd_setting,
        preview_box: (preview_box.w, preview_box.h),
        menus_draw,
    };
    if !selected_is_random_sentinel
        && (shell_art.shows_empty_map_preview(empty)
            || selected_preview_texture_is_current(
                platform,
                shell_art.map_preview(),
                settings,
                selected_map_idx,
                preview_box,
            ))
    {
        return;
    }
    let ra2_dir = crate::app::config::ra2_dir(config, process_assets);
    let decoded = selected_entry
        .as_ref()
        .and_then(|entry| decode_preview_for_map_entry(entry, ra2_dir, process_assets.manager()))
        .or_else(|| crate::app::map_library::catalog_preview(maps, selected_map_idx));
    if hd_setting
        && selected_entry.is_some()
        && !selected_is_random_sentinel
        && let Some(picture) = maps.picture_for_map(
            config,
            mods,
            process_assets,
            selected_map_idx,
            menus_draw,
        )
        && crate::app::frontend::shell_art::picture_fits(renderer, &picture)
    {
        // The picture shows the place of the map's own preview in that
        // preview's shape (`map_picture::placement`), so fitted by the
        // preview's size it fills the very rectangle the preview did and the
        // map stays put as one replaces the other. A picture of another
        // shape found no such place.
        let own = decoded
            .as_ref()
            .map(|own| (own.width, own.height))
            .filter(|&own| same_shape(own, (picture.width, picture.height)));
        let (fit_w, fit_h) = own.unwrap_or((picture.width, picture.height));
        let fitted = aspect_fit_rect(preview_box, fit_w, fit_h);
        shell_art.show_map_picture(
            renderer,
            selected_map_idx,
            hd_setting,
            picture,
            (fit_w, fit_h),
            (fitted.w, fitted.h),
            (preview_box.w, preview_box.h),
        );
        return;
    }
    // The map's own preview, from its file, shows while the HD picture is
    // drawn and after a run fails. A map with no preview shows nothing
    // rather than a black box.
    shell_art.show_map_thumbnail(renderer, selected_map_idx, hd_setting, decoded);
    // A box stays as made, an empty one too: made again every frame, it would
    // read the map's file each time and warn each time of a `[PreviewPack]`
    // that does not decode. With HD Map Previews on it would also look for the
    // picture each time: decode a kept one too large to show, or ask again for
    // one waiting to be drawn, which on Android restarts the helper's delay.
    if !selected_is_random_sentinel && shell_art.map_preview().is_none() {
        shell_art.show_empty_map_preview(empty);
    }
}

/// The briefing box's least distance from the enlarged picture's edges, and
/// its margin around its text, in retail pixels.
const BRIEFING_INSET: f32 = 12.0;
const BRIEFING_PADDING: f32 = 6.0;
/// The briefing box's most width, in retail pixels.
const BRIEFING_MAX_WIDTH: f32 = 560.0;
/// The last line of a briefing cut to fit.
const BRIEFING_CUT: &str = "...";

/// Where the enlarged preview's parts go, in window pixels.
pub struct ZoomLayout {
    /// The rectangle the picture fills.
    picture: RectPx,
    /// The map's briefing over the picture, while it shows.
    briefing: Option<BriefingBox>,
}

/// The map's briefing in a box over the middle of the enlarged picture.
struct BriefingBox {
    /// The box, darkened and framed as the screen behind the picture is.
    frame: RectPx,
    /// Its lines, wrapped to the box.
    lines: Vec<String>,
}

/// The enlarged `picture` (its width and height) fitted in `area`, with the
/// map's `briefing` over it ([`briefing_box`]).
fn zoom_layout(
    area: RectPx,
    picture: (u32, u32),
    briefing: Option<&str>,
    font: &BitFont,
    scale: f32,
) -> ZoomLayout {
    let fitted = aspect_fit_rect(area, picture.0, picture.1);
    ZoomLayout {
        picture: fitted,
        briefing: briefing.and_then(|text| briefing_box(fitted, text, font, scale)),
    }
}

/// `text` in a box centred over `picture`, as lobby programs show a map's
/// briefing over its preview: as wide as its widest line, at most
/// `BRIEFING_MAX_WIDTH`, and no taller than the picture, its last line "..."
/// when not every line fits. `None` when the picture has no room for a line.
fn briefing_box(picture: RectPx, text: &str, font: &BitFont, scale: f32) -> Option<BriefingBox> {
    let px = |retail: f32| (retail * scale).round() as i32;
    let (inset, padding) = (px(BRIEFING_INSET), px(BRIEFING_PADDING));
    let line_height = font.cell_height() * scale;
    let most_width = (picture.w - 2 * inset).min(px(BRIEFING_MAX_WIDTH));
    let most_lines = ((picture.h - 2 * inset - 2 * padding) as f32 / line_height) as usize;
    if most_width <= 2 * padding || most_lines == 0 {
        return None;
    }
    // Wrapped in the font's own pixels; the glyphs draw `scale` times their
    // size.
    let wrapped = font.wrap_layout(text, ((most_width - 2 * padding) as f32 / scale) as u32);
    let mut lines: Vec<String> = wrapped.line_texts(text).map(str::to_owned).collect();
    if lines.len() > most_lines {
        lines.truncate(most_lines - 1);
        lines.push(BRIEFING_CUT.to_owned());
    }
    let width = ((wrapped.width as f32 * scale).ceil() as i32 + 2 * padding).min(most_width);
    let height = (lines.len() as f32 * line_height).ceil() as i32 + 2 * padding;
    Some(BriefingBox {
        frame: RectPx::new(
            picture.x + (picture.w - width) / 2,
            picture.y + (picture.h - height) / 2,
            width,
            height,
        ),
        lines,
    })
}

/// Keep the enlarged preview's texture made for the window while it shows,
/// and close it once the box it enlarges is no longer `shown` or holds no
/// picture. Where its parts go, while it shows.
pub fn ensure_zoom_texture(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    screen: &GameScreen,
    aux: &mut SkirmishAuxOwner,
    dialogs: &mut DialogController,
    maps: &Maps,
    input: &MatchInputState,
    process_assets: &ProcessAssets,
    strings: &Strings,
    scale: ShellScale,
    shown: bool,
) -> Option<ZoomLayout> {
    if !crate::app::frontend::preview_zoom::is_open(aux.preview_zoom()) {
        shell_art.release_zoom_texture();
        return None;
    }
    let margin = (ZOOM_MARGIN * scale.factor()).round() as i32;
    let area = RectPx::new(
        margin,
        margin,
        renderer.window_chrome_width(screen) as i32 - 2 * margin,
        renderer.window_chrome_height(screen) as i32 - 2 * margin,
    );
    // The briefing is read the first time the enlarged preview shows it.
    if shown {
        shell_art.read_map_briefing(|map| {
            crate::app::map_library::briefing(config, maps, process_assets, strings, map)
        });
    }
    let layout = shell_art
        .map_preview()
        .filter(|_| shown)
        .map(|preview| {
            zoom_layout(
                area,
                preview.size(),
                preview.briefing(),
                &renderer.bit_font,
                scale.factor(),
            )
        })
        .filter(|layout| layout.picture.w > 0 && layout.picture.h > 0);
    let Some(mut layout) = layout else {
        crate::app::frontend::preview_zoom::close(&platform.window, aux, dialogs);
        return None;
    };
    if let Some(briefing) = &layout.briefing
        && !crate::app::frontend::preview_zoom::shows_briefing(
            aux,
            dialogs,
            input,
            briefing.frame,
        )
    {
        layout.briefing = None;
    }
    let fitted = layout.picture;
    shell_art.make_zoom_texture(renderer, (fitted.w, fitted.h));
    Some(layout)
}

/// The enlarged preview's draws, made before the pass that draws them
/// ([`draw_zoom`]), in order, each from its texture: the screen darkened
/// behind a framed picture, with the box's start markers placed over it as
/// the box places them, and over them the map's briefing in a darkened,
/// framed box.
pub struct ZoomDraws(Vec<(ZoomTexture, Vec<SpriteInstance>)>);

pub struct ZoomBuffers(Vec<(ZoomTexture, Option<(wgpu::Buffer, u32)>)>);

/// The texture a layer of the enlarged preview draws from.
#[derive(Clone, Copy)]
pub enum ZoomTexture {
    Atlas,
    Picture,
    Font,
}

/// The enlarged preview as `layout` places it, with the start markers of
/// `bounds` when the box draws them.
pub fn zoom_draws(
    renderer: &RendererState,
    screen: &GameScreen,
    atlas: &SkirmishShellChromeAtlas,
    layout: &ZoomLayout,
    bounds: Option<&PreviewSourceBounds>,
    scale: ShellScale,
) -> ZoomDraws {
    zoom_draws_for_page(renderer, screen, atlas, layout, bounds, scale, false)
}

pub(super) fn zoom_draws_for_page(
    renderer: &RendererState,
    screen: &GameScreen,
    atlas: &SkirmishShellChromeAtlas,
    layout: &ZoomLayout,
    bounds: Option<&PreviewSourceBounds>,
    scale: ShellScale,
    choosing_map: bool,
) -> ZoomDraws {
    let fitted = layout.picture;
    let font = &renderer.bit_font;
    // The screen and the briefing's box are darkened alike, and framed as
    // the picture is.
    let darken = |out: &mut Vec<SpriteInstance>, rect: RectPx| {
        out.extend(atlas.white_pixel.map(|pixel| SpriteInstance {
            position: [rect.x as f32, rect.y as f32],
            size: [rect.w as f32, rect.h as f32],
            uv_origin: pixel.uv_origin,
            uv_size: pixel.uv_size,
            depth: ZOOM_DEPTH,
            tint: [0.0; 3],
            alpha: ZOOM_DIM,
            ..Default::default()
        }));
    };
    let frame = |out: &mut Vec<SpriteInstance>, rect: RectPx| {
        super::chrome::push_rect_outline(
            out,
            atlas,
            RectPx::new(rect.x - 1, rect.y - 1, rect.w + 2, rect.h + 2),
            ZOOM_FRAME_RGB,
            ZOOM_DEPTH,
        );
    };
    let mut backdrop = Vec::new();
    darken(
        &mut backdrop,
        RectPx::new(
            0,
            0,
            renderer.window_chrome_width(screen) as i32,
            renderer.window_chrome_height(screen) as i32,
        ),
    );
    frame(&mut backdrop, fitted);
    let positions = bounds
        .map(|bounds| project_preview_start_positions(bounds, fitted))
        .unwrap_or_default();
    let mut markers = Vec::new();
    let mut numbers = Vec::new();
    push_preview_start_markers(
        &mut markers,
        &mut numbers,
        atlas,
        &renderer.bit_font,
        choosing_map.then_some(fitted),
        &positions,
        scale,
        ZOOM_DEPTH,
        ZOOM_DEPTH,
    );
    let mut briefing = Vec::new();
    let mut briefing_text = Vec::new();
    if let Some(shown) = &layout.briefing {
        darken(&mut briefing, shown.frame);
        frame(&mut briefing, shown.frame);
        let padding = (BRIEFING_PADDING * scale.factor()).round() as i32;
        let line_height = font.cell_height() * scale.factor();
        for (index, line) in shown.lines.iter().enumerate() {
            briefing_text.extend(font.build_text(
                line,
                (shown.frame.x + padding) as f32,
                (shown.frame.y + padding) as f32 + index as f32 * line_height,
                scale.factor(),
                ZOOM_DEPTH,
                super::SHELL_LABEL_TEXT_RGB,
                [0.0, 0.0],
            ));
        }
    }
    use ZoomTexture::{Atlas, Font, Picture};
    ZoomDraws(vec![
        (Atlas, backdrop),
        (Picture, vec![picture_instance(fitted, ZOOM_DEPTH)]),
        (Atlas, markers),
        (Font, numbers),
        (Atlas, briefing),
        (Font, briefing_text),
    ])
}

impl ZoomDraws {
    pub fn buffers(&self, renderer: &RendererState) -> ZoomBuffers {
        let (batch, gpu) = (&renderer.batch_renderer, &renderer.gpu);
        let layers = self.0.iter();
        ZoomBuffers(
            layers
                .map(|(texture, layer)| (*texture, batch.create_instance_buffer(gpu, layer)))
                .collect(),
        )
    }
}

/// Draw the enlarged preview over everything but the cursor; the caller's
/// scissor must cover the window.
pub fn draw_zoom<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    renderer: &'a RendererState,
    preview: Option<&'a SkirmishPreviewTexture>,
    atlas: &'a SkirmishShellChromeAtlas,
    buffers: &'a ZoomBuffers,
) {
    let batch = &renderer.batch_renderer;
    let Some(zoom) = preview.and_then(SkirmishPreviewTexture::zoom_texture) else {
        return;
    };
    for (texture, buffer) in &buffers.0 {
        let texture = match texture {
            ZoomTexture::Atlas => &atlas.texture,
            ZoomTexture::Picture => zoom,
            ZoomTexture::Font => renderer.bit_font.atlas(),
        };
        if let Some((buffer, count)) = buffer {
            batch.draw_with_buffer_passthrough(pass, texture, buffer, *count);
        }
    }
}

pub fn should_draw_start_marker_overlays(
    fitted_preview_rect: Option<RectPx>,
    projected_start_positions: &[(i32, i32)],
) -> bool {
    fitted_preview_rect.is_some() && !projected_start_positions.is_empty()
}

/// The header `DrawStartPositions 0x00640710` numbers the box's starts from:
/// a random map's preview takes the last Generate's (`generated`, the
/// `0x0058B820` globals), drawn only when `1 <= count <= 8`; any other map
/// its own.
pub fn start_marker_bounds(
    generated: Option<crate::map::preview::ScenarioStartStaging>,
    own: Option<&PreviewSourceBounds>,
) -> Option<PreviewSourceBounds> {
    match generated {
        Some(header) => header.preview_source_bounds(),
        None => own.cloned(),
    }
}

/// Whether `picture` has `own`'s proportions, each side rounded to within a
/// pixel.
fn same_shape(own: (u32, u32), picture: (u32, u32)) -> bool {
    let cross = |a: u32, b: u32| u64::from(a) * u64::from(b);
    cross(own.0, picture.1).abs_diff(cross(own.1, picture.0)) <= u64::from(own.0) + u64::from(own.1)
}

pub fn aspect_fit_rect(dst: RectPx, src_w: u32, src_h: u32) -> RectPx {
    if dst.w <= 0 || dst.h <= 0 || src_w == 0 || src_h == 0 {
        return RectPx::new(dst.x, dst.y, 0, 0);
    }

    let src_w = src_w as i32;
    let src_h = src_h as i32;
    let scale_w = dst.w * 1000 / src_w;
    let scale_h = dst.h * 1000 / src_h;
    let scale = scale_w.min(scale_h);
    let fitted_w = src_w * scale / 1000;
    let fitted_h = src_h * scale / 1000;
    RectPx::new(
        dst.x + dst.w / 2 - (src_w * scale) / 2000,
        dst.y + dst.h / 2 - (src_h * scale) / 2000,
        fitted_w,
        fitted_h,
    )
}

pub fn build_preview_surface_instance(
    dst: RectPx,
    preview_width: u32,
    preview_height: u32,
) -> Option<SpriteInstance> {
    let fitted = aspect_fit_rect(dst, preview_width, preview_height);
    (fitted.w > 0 && fitted.h > 0).then(|| picture_instance(fitted, SHELL_PREVIEW_SURFACE_DEPTH))
}

/// A whole picture texture drawn over `rect`.
fn picture_instance(rect: RectPx, depth: f32) -> SpriteInstance {
    SpriteInstance {
        position: [rect.x as f32, rect.y as f32],
        size: [rect.w as f32, rect.h as f32],
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
        depth,
        tint: [1.0, 1.0, 1.0],
        alpha: 1.0,
        ..Default::default()
    }
}

#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;

    #[test]
    fn the_briefing_box_hugs_its_lines_in_the_pictures_middle_and_cuts_what_does_not_fit() {
        let font = crate::render::bit_font::tests::make_test_font(&[(u16::from(b'x'), 6)], 3);
        let area = RectPx::new(12, 12, 776, 576);
        let (inset, padding) = (BRIEFING_INSET as i32, BRIEFING_PADDING as i32);

        // The picture fills the area as without a briefing; the box over its
        // middle is as wide as the widest line.
        let short = zoom_layout(area, (400, 100), Some("x\nxx\nx"), &font, 1.0);
        assert_eq!(short.picture, aspect_fit_rect(area, 400, 100));
        let briefing = short.briefing.expect("a briefing");
        let (picture, frame) = (short.picture, briefing.frame);
        assert_eq!(briefing.lines, ["x", "xx", "x"]);
        assert_eq!(frame.w, font.text_width("xx") as i32 + 2 * padding);
        assert_eq!(
            (frame.x, frame.y),
            (
                picture.x + (picture.w - frame.w) / 2,
                picture.y + (picture.h - frame.h) / 2
            )
        );

        // Forty lines over a low picture: cut to it, the last line shown "...".
        let long = zoom_layout(area, (400, 100), Some(&["x"; 40].join("\n")), &font, 1.0);
        let briefing = long.briefing.expect("a briefing");
        assert!(briefing.lines.len() < 40);
        assert_eq!(
            briefing.lines.last().map(String::as_str),
            Some(BRIEFING_CUT)
        );
        assert!(briefing.frame.y >= long.picture.y + inset);
        assert!(briefing.frame.y + briefing.frame.h <= long.picture.y + long.picture.h - inset);
    }

    #[test]
    fn hd_picture_of_the_preview_place_fits_the_preview_rectangle() {
        // A 160 x 81 preview's place drawn at most 576 wide is 576 x 292,
        // which fitted by its own size ends a pixel lower than the preview.
        let preview_box = RectPx::new(0, 0, 144, 112);
        assert!(same_shape((160, 81), (576, 292)));
        assert_ne!(
            aspect_fit_rect(preview_box, 576, 292),
            aspect_fit_rect(preview_box, 160, 81)
        );
        // A picture of [Header]'s square rectangle found no place.
        assert!(!same_shape((160, 81), (448, 448)));
    }

    #[test]
    fn verified_thirty_start_header_projects_every_marker_without_integer_wrap() {
        let mut text =
            "[Header]\nStartX=0\nStartY=0\nWidth=100\nHeight=100\nNumberStartingPoints=30\n"
                .to_owned();
        for index in 1..=30 {
            text.push_str(&format!("Waypoint{index}={index},{index}\n"));
        }
        let ini = IniFile::from_str(&text);
        let mut bounds =
            crate::map::scenario_menu::preview_source_bounds_from_verified_source(&ini).unwrap();
        let positions = project_preview_start_positions(&bounds, RectPx::new(10, 20, 200, 100));
        assert_eq!(
            positions.len(),
            30,
            "VERA's admitted start slots were truncated to the native eight-marker prefix"
        );
        assert!(positions.last().unwrap().0 > positions[7].0);
        bounds.origin_x = i32::MIN;
        bounds.width = 1;
        bounds.start_points.truncate(1);
        bounds.start_points[0].x = i32::MAX;
        assert!(
            project_preview_start_positions(&bounds, RectPx::new(10, 20, 200, 100)).is_empty(),
            "unrepresentable untrusted Header coordinates must not wrap into the preview"
        );
    }

    #[test]
    fn start_marker_picture_puts_art_and_number_at_the_shell_offsets() {
        let mut rgba = [10, 20, 30, 255].repeat(18 * 18);
        rgba[3] = 0;
        let art = crate::render::chrome_atlas::ChromePiece {
            label: "startbut".to_owned(),
            width: 18,
            height: 18,
            rgba,
        };
        let font = crate::assets::fnt_file::FntFile::solid_for_test(2);
        let picture = start_marker_picture(&art, &font, "10").unwrap();
        assert_eq!(
            (picture.width, picture.height, picture.origin),
            (18, 18, (9, 6))
        );
        let pixel = |x: usize, y: usize| &picture.rgba[(y * 18 + x) * 4..][..4];
        assert_eq!(pixel(0, 0), [0, 0, 0, 0], "clear art pixels stay clear");
        assert_eq!(pixel(0, 1), [10, 20, 30, 255]);
        // The number starts at anchor (-2, -6); its second glyph follows one
        // spacing pixel after the first.
        assert_eq!(pixel(7, 0), [255, 255, 0, 255]);
        assert_eq!(pixel(9, 0), [10, 20, 30, 255]);
        assert_eq!(pixel(10, 0), [255, 255, 0, 255]);
        assert_eq!(pixel(7, 1), [10, 20, 30, 255]);
    }

    #[test]
    fn start_marker_style_keeps_retail_for_small_maps_and_adapts_for_dense_previews() {
        let retail = crate::ui::shell::geom::RETAIL_SCALE;
        let scaled = crate::ui::shell::geom::shell_scale(1600, 900);
        let sidebar = RectPx::new(644, 37, 114, 112);
        let sidebar_scaled = scaled.scale_rect(sidebar);
        let zoomed_scaled = RectPx::new(368, 27, 864, 846);

        let grid = |rect: RectPx, cols: usize, rows: usize| -> Vec<(i32, i32)> {
            (0..rows)
                .flat_map(|r| {
                    (0..cols).map(move |c| {
                        (
                            rect.x + ((c as i32 * 2 + 1) * rect.w) / (cols as i32 * 2),
                            rect.y + ((r as i32 * 2 + 1) * rect.h) / (rows as i32 * 2),
                        )
                    })
                })
                .collect()
        };
        let ring = |rect: RectPx, count: usize| -> Vec<(i32, i32)> {
            let cx = rect.x as f32 + rect.w as f32 * 0.5;
            let cy = rect.y as f32 + rect.h as f32 * 0.5;
            let rx = rect.w as f32 * 0.44;
            let ry = rect.h as f32 * 0.44;
            (0..count)
                .map(|i| {
                    let angle = std::f32::consts::TAU * i as f32 / count as f32;
                    (
                        (cx + rx * angle.cos()).round() as i32,
                        (cy + ry * angle.sin()).round() as i32,
                    )
                })
                .collect()
        };

        // 2 and 8 starts always keep classic retail numbered markers.
        assert_eq!(
            preview_start_marker_style(sidebar, &grid(sidebar, 2, 1), retail),
            StartMarkerStyle::Retail
        );
        assert_eq!(
            preview_start_marker_style(sidebar, &grid(sidebar, 4, 2), retail),
            StartMarkerStyle::Retail
        );

        // 30-start ring and 120-start grid inside the small sidebar box switch
        // to crisp non-overlapping pips with no overlapping digits.
        assert_eq!(
            preview_start_marker_style(sidebar, &ring(sidebar, 30), retail),
            StartMarkerStyle::CompactPip { base_size: 4 }
        );
        assert_eq!(
            preview_start_marker_style(sidebar_scaled, &grid(sidebar_scaled, 10, 12), scaled),
            StartMarkerStyle::CompactPip { base_size: 4 }
        );

        // Opening the zoom brings back full numbered markers for 30 starts and
        // compact centred numbered markers for 120 starts.
        assert_eq!(
            preview_start_marker_style(zoomed_scaled, &ring(zoomed_scaled, 30), scaled),
            StartMarkerStyle::Retail
        );
        assert!(matches!(
            preview_start_marker_style(zoomed_scaled, &grid(zoomed_scaled, 10, 12), scaled),
            StartMarkerStyle::CompactNumbered { .. }
        ));

        // Verify sprite/label emission for pips (no text labels, clamped inside
        // fitted rect) vs compact numbered zoom (emits both sprites and labels).
        let font = crate::render::bit_font::tests::make_test_font(
            &(b'0'..=b'9').map(|b| (u16::from(b), 6)).collect::<Vec<_>>(),
            4,
        );
        let marker = SkirmishShellChromeEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [0.1, 0.1],
            pixel_size: [18.0, 18.0],
        };
        let white = SkirmishShellChromeEntry {
            uv_origin: [0.5, 0.5],
            uv_size: [0.01, 0.01],
            pixel_size: [1.0, 1.0],
        };

        let dense_sidebar = grid(sidebar_scaled, 10, 12);
        let (mut pip_sprites, mut pip_labels) = (Vec::new(), Vec::new());
        push_preview_start_markers_with(
            &mut pip_sprites,
            &mut pip_labels,
            Some(marker),
            Some(white),
            &font,
            sidebar_scaled,
            &dense_sidebar,
            scaled,
            0.00056,
            0.00040,
        );
        assert!(pip_labels.is_empty(), "dense sidebar preview omits labels");
        assert_eq!(
            pip_sprites.len(),
            120 * 3,
            "rim + body + core per pip at 1.5x"
        );
        for sprite in &pip_sprites {
            assert!(sprite.position[0] >= sidebar_scaled.x as f32);
            assert!(sprite.position[1] >= sidebar_scaled.y as f32);
            assert!(
                sprite.position[0] + sprite.size[0] <= (sidebar_scaled.x + sidebar_scaled.w) as f32
            );
            assert!(
                sprite.position[1] + sprite.size[1] <= (sidebar_scaled.y + sidebar_scaled.h) as f32
            );
        }

        let dense_zoom = grid(zoomed_scaled, 10, 12);
        let (mut zoom_sprites, mut zoom_labels) = (Vec::new(), Vec::new());
        push_preview_start_markers_with(
            &mut zoom_sprites,
            &mut zoom_labels,
            Some(marker),
            Some(white),
            &font,
            zoomed_scaled,
            &dense_zoom,
            scaled,
            ZOOM_DEPTH,
            ZOOM_DEPTH,
        );
        assert_eq!(zoom_sprites.len(), 120);
        assert!(
            !zoom_labels.is_empty(),
            "zoomed 120-start map keeps readable numbers"
        );
    }
}
