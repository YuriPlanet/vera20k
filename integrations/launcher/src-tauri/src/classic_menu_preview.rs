//! Runtime preview renderer for the Startup Chooser's "Original RA2 UI" card.
//!
//! Reads the player's own local retail archives (`language.mix`, `langmd.mix`,
//! `ra2md.mix`, `ra2.mix`) at runtime to composite VERA20k's default 800x600
//! classic Red Alert 2 / Yuri's Revenge main menu centered in a 16:9 frame:
//! - Unscaled `ra2ts_l.bik` glowing radar & logo monitor flush with the sidebar
//! - Unstretched native 632x32 metallic lower strip (`lwscrnl.shp`)
//! - Exact 9-row right sidebar (`sdtp`, `sdwrnanm`, `sdbtnbkgd`, `sdbtnanm`,
//!   clipped `sdbtm` at `y = 577`)
//! - Authentic yellow `#FFFF00` menu heading & button labels rendered from the
//!   player's own `GAME.FNT` and `ra2md.csf` / `ra2.csf`
//!
//! Caches the rendered PNG locally so repeat launches return in ~1 ms. Zero
//! retail assets are ever bundled with the launcher, and all untrusted asset
//! decoders enforce tight memory and dimension ceilings.

use crate::config::app_data_dir;
use crate::map_preview::{encode_rgb_png, make_png_thumbnail, write_file_atomic};
use base64::Engine as _;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use vera20k_assets::assets::bink_decode::{BinkDecoder, BinkFrame, ColorRange};
use vera20k_assets::assets::bink_file::BinkFile;
use vera20k_assets::assets::csf_file::CsfFile;
use vera20k_assets::assets::fnt_file::FntFile;
use vera20k_assets::assets::mix_archive::MixArchive;
use vera20k_assets::assets::mix_hash::mix_hash;
use vera20k_assets::assets::pal_file::Palette;
use vera20k_assets::assets::shp_file::ShpFile;

const PREVIEW_CACHE_VERSION: &str = "classic-menu-v4";

/// 16:9 frame holding VERA20k's default 800x600 classic shell centered on black
/// (`WideMainMenu=no`), so the right sidebar sits flush against the radar monitor
/// with zero gap and matches what launching Original RA2 UI shows by default.
const CANVAS_W: usize = 1066;
const CANVAS_H: usize = 600;
const SHELL_W: usize = 800;
const SHELL_ORIGIN_X: usize = (CANVAS_W - SHELL_W) / 2;
const RIGHT_PANEL_W: usize = 168;
const RIGHT_PANEL_X: usize = SHELL_ORIGIN_X + SHELL_W - RIGHT_PANEL_W;
const RIGHT_PANEL_TOP_H: usize = 199;
const RIGHT_PANEL_TILE_H: usize = 42;
/// Retail 800x600 panel fits 9 full 42px tile rows (199 + 9*42 = 577), leaving
/// the top 23px of SDBTM.SHP as the bottom metallic rail.
const RIGHT_PANEL_TILE_COUNT: usize = 9;
const RIGHT_PANEL_BOTTOM_Y: usize = RIGHT_PANEL_TOP_H + RIGHT_PANEL_TILE_COUNT * RIGHT_PANEL_TILE_H;
const BUTTON_CELL_W: usize = 156;
const BUTTON_CELL_X: usize = SHELL_ORIGIN_X + SHELL_W - BUTTON_CELL_W;
const LOWER_STRIP_H: usize = 32;
const LOWER_STRIP_Y: usize = CANVAS_H - LOWER_STRIP_H;
const MOVIE_BOX_W: usize = 632;
const MOVIE_BOX_H: usize = 570;
const MONITOR_REL_X: usize = 39;
const MONITOR_Y: usize = 47;
const MONITOR_W: usize = 93;
const MONITOR_H: usize = 55;

/// Advance into the looping radar animation so iconic backdrop silhouettes
/// (Statue of Liberty / Kirovs / Dominator) are visible instead of frame 0's reset.
const TARGET_MOVIE_FRAME: usize = 36;

/// Retail enabled shell label RGB (`#FFFF00`).
const SHELL_TEXT_YELLOW: [u8; 3] = [255, 255, 0];
/// Width of the painted red face inside a 156px `SDBTNANM` button cell.
const BUTTON_FACE_MAX_W: usize = 110;
const HEADING_BOX_REL_X: usize = 27;
const HEADING_BOX_Y: usize = 8;
const HEADING_BOX_W: usize = 114;
const HEADING_BOX_H: usize = 18;

const OUTPUT_MAX_W: u32 = 960;
const OUTPUT_MAX_H: u32 = 540;

const MAX_LOOSE_BIK_BYTES: u64 = 32 * 1024 * 1024;
const MAX_LOOSE_SHP_BYTES: u64 = 8 * 1024 * 1024;
const MAX_LOOSE_FONT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_LOOSE_CSF_BYTES: u64 = 8 * 1024 * 1024;
const MAX_LOOSE_PAL_BYTES: u64 = 4096;
/// Upper bound on total decompressed palette-index pixels in one UI SHP file.
/// Retail `sdwrnanm.shp` (92x53x91 ~ 444K) and `mnscrnl.shp` (632x568 ~ 359K)
/// sit well below this ceiling, while crafted 65k-frame bombs are rejected.
const MAX_SHP_DECODED_PIXELS: usize = 4_000_000;
/// Maximum Bink video dimensions decoded for a menu card preview (retail is 632x570).
const MAX_BINK_DIM: u32 = 2048;
/// Bounds for bitmap label rendering from untrusted CSF / FNT inputs.
const MAX_LABEL_CHARS: usize = 128;
const MAX_LABEL_MASK_PIXELS: usize = 64 * 1024;
const MAX_CACHED_PREVIEWS: usize = 8;

/// Retail archives and loose overrides inspected for cache fingerprinting.
const FINGERPRINT_FILES: &[&str] = &[
    "ra2ts_l.bik",
    "ra2ts_s.bik",
    "language.mix",
    "langmd.mix",
    "ra2md.mix",
    "ra2.mix",
    "ra2md.csf",
    "ra2.csf",
    "game.fnt",
    "shell.pal",
    "shell2.pal",
    "sdbtnanm.pal",
    "mnscrnl.shp",
    "sdtp.shp",
    "sdbtnbkgd.shp",
    "sdbtnanm.shp",
    "sdbtm.shp",
    "lwscrnl.shp",
    "sdwrnanm.shp",
];

/// Single-pass case-insensitive file index of `ra2_dir` so neither cache-hit
/// fingerprinting nor cold rendering rescans the directory repeatedly.
struct DirIndex {
    entries: HashMap<String, PathBuf>,
}

impl DirIndex {
    fn scan(dir: &Path) -> Self {
        let mut entries = HashMap::new();
        if let Ok(read_dir) = fs::read_dir(dir) {
            for entry in read_dir.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                if let Some(name) = entry.file_name().to_str() {
                    entries.entry(name.to_ascii_lowercase()).or_insert(path);
                }
            }
        }
        Self { entries }
    }

    fn find(&self, name: &str) -> Option<&Path> {
        self.entries
            .get(&name.to_ascii_lowercase())
            .map(PathBuf::as_path)
    }

    fn read_bounded(&self, name: &str, max_bytes: u64) -> Option<Vec<u8>> {
        let path = self.find(name)?;
        let meta = fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > max_bytes {
            return None;
        }
        fs::read(path).ok()
    }
}

fn cache_dir() -> PathBuf {
    app_data_dir().join("cache").join("classic-menu")
}

fn compute_cache_key(ra2_dir: &Path, dir_index: &DirIndex) -> String {
    let mut hasher = Sha256::new();
    hasher.update(PREVIEW_CACHE_VERSION.as_bytes());
    hasher.update(b"\0");
    let canon = fs::canonicalize(ra2_dir).unwrap_or_else(|_| ra2_dir.to_path_buf());
    hasher.update(canon.to_string_lossy().as_bytes());
    for name in FINGERPRINT_FILES {
        hasher.update(b"\0");
        hasher.update(name.as_bytes());
        if let Some(path) = dir_index.find(name) {
            if let Ok(meta) = fs::metadata(path) {
                hasher.update(meta.len().to_le_bytes());
                let mtime_ns = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0u128, |d| d.as_nanos());
                hasher.update(mtime_ns.to_le_bytes());
            }
        }
    }
    hex::encode(&hasher.finalize()[..16])
}

fn prune_cache_dir(dir: &Path, keep: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let is_png = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
            if path == keep || !path.is_file() || !is_png {
                return None;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(UNIX_EPOCH);
            Some((path, modified))
        })
        .collect();
    if files.len() < MAX_CACHED_PREVIEWS {
        return;
    }
    files.sort_by_key(|(_, modified)| *modified);
    let remove_count = files.len().saturating_sub(MAX_CACHED_PREVIEWS - 1);
    for (path, _) in files.into_iter().take(remove_count) {
        let _ = fs::remove_file(path);
    }
}

struct RetailSources<'a> {
    dir_index: &'a DirIndex,
    /// Ordered `[language.mix, langmd.mix]` so the default RA2 menu movie resolves first
    /// (matching VERA20k's unchecked `OriginalYrStyle`), while expansion localization
    /// (`GAME.FNT` / `ra2md.csf`) probes in reverse order (`langmd.mix` first).
    lang_archives: Vec<MixArchive>,
    shell_archives: Vec<MixArchive>,
}

impl<'a> RetailSources<'a> {
    fn open(dir_index: &'a DirIndex) -> Self {
        let mut lang_archives = Vec::new();
        for name in ["language.mix", "langmd.mix"] {
            if let Some(path) = dir_index.find(name) {
                if let Ok(mix) = MixArchive::load(path) {
                    lang_archives.push(mix);
                }
            }
        }

        let mut shell_archives = Vec::new();
        for (top_name, nested_names) in [
            (
                "ra2md.mix",
                &["cachemd.mix", "localmd.mix", "neutral.mix"][..],
            ),
            ("ra2.mix", &["cache.mix", "local.mix", "neutral.mix"][..]),
        ] {
            if let Some(path) = dir_index.find(top_name) {
                if let Ok(top) = MixArchive::load(path) {
                    for nested_name in nested_names {
                        if let Ok(Some(child)) = top.nested_archive_by_id(mix_hash(nested_name)) {
                            shell_archives.push(child);
                        }
                    }
                    shell_archives.push(top);
                }
            }
        }

        Self {
            dir_index,
            lang_archives,
            shell_archives,
        }
    }

    fn read_movie_bytes(&self, name: &str) -> Option<Vec<u8>> {
        if let Some(loose) = self.dir_index.read_bounded(name, MAX_LOOSE_BIK_BYTES) {
            return Some(loose);
        }
        for archive in &self.lang_archives {
            if let Some(bytes) = archive.get_by_name(name) {
                if !bytes.is_empty() && bytes.len() as u64 <= MAX_LOOSE_BIK_BYTES {
                    return Some(bytes.to_vec());
                }
            }
        }
        None
    }

    fn read_localization_asset(&self, name: &str, max_bytes: u64) -> Option<Vec<u8>> {
        if let Some(loose) = self.dir_index.read_bounded(name, max_bytes) {
            return Some(loose);
        }
        for archive in self
            .lang_archives
            .iter()
            .rev()
            .chain(self.shell_archives.iter())
        {
            if let Some(bytes) = archive.get_by_name(name) {
                if !bytes.is_empty() && bytes.len() as u64 <= max_bytes {
                    return Some(bytes.to_vec());
                }
            }
        }
        None
    }

    fn read_shell_asset(&self, name: &str, max_bytes: u64) -> Option<Vec<u8>> {
        if let Some(loose) = self.dir_index.read_bounded(name, max_bytes) {
            return Some(loose);
        }
        for archive in self.shell_archives.iter().chain(self.lang_archives.iter()) {
            if let Some(bytes) = archive.get_by_name(name) {
                if !bytes.is_empty() && bytes.len() as u64 <= max_bytes {
                    return Some(bytes.to_vec());
                }
            }
        }
        None
    }

    fn load_palette(&self, name: &str) -> Option<Palette> {
        let bytes = self.read_shell_asset(name, MAX_LOOSE_PAL_BYTES)?;
        Palette::from_bytes(&bytes).ok()
    }

    fn load_shp(&self, name: &str) -> Option<ShpFile> {
        let bytes = self.read_shell_asset(name, MAX_LOOSE_SHP_BYTES)?;
        ShpFile::from_bytes_bounded(&bytes, MAX_SHP_DECODED_PIXELS).ok()
    }

    fn load_game_font(&self) -> Option<FntFile> {
        let bytes = self.read_localization_asset("GAME.FNT", MAX_LOOSE_FONT_BYTES)?;
        FntFile::from_bytes(&bytes).ok()
    }

    fn load_csf(&self) -> Option<CsfFile> {
        let bytes = self
            .read_localization_asset("ra2md.csf", MAX_LOOSE_CSF_BYTES)
            .or_else(|| self.read_localization_asset("ra2.csf", MAX_LOOSE_CSF_BYTES))?;
        CsfFile::from_bytes(&bytes).ok()
    }
}

#[derive(Clone, Copy)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

struct RgbImage {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

impl RgbImage {
    fn new_filled(width: usize, height: usize, color: [u8; 3]) -> Self {
        let mut rgb = Vec::with_capacity(width * height * 3);
        for _ in 0..(width * height) {
            rgb.extend_from_slice(&color);
        }
        Self { width, height, rgb }
    }

    #[inline]
    fn set_pixel(&mut self, x: usize, y: usize, r: u8, g: u8, b: u8) {
        if x < self.width && y < self.height {
            let idx = (y * self.width + x) * 3;
            self.rgb[idx] = r;
            self.rgb[idx + 1] = g;
            self.rgb[idx + 2] = b;
        }
    }

    #[inline]
    fn sample_bilinear(&self, u: f32, v: f32) -> [u8; 3] {
        let fx = (u * (self.width.saturating_sub(1) as f32)).clamp(0.0, (self.width - 1) as f32);
        let fy = (v * (self.height.saturating_sub(1) as f32)).clamp(0.0, (self.height - 1) as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;

        let p = |x: usize, y: usize| -> [f32; 3] {
            let idx = (y * self.width + x) * 3;
            [
                self.rgb[idx] as f32,
                self.rgb[idx + 1] as f32,
                self.rgb[idx + 2] as f32,
            ]
        };
        let c00 = p(x0, y0);
        let c10 = p(x1, y0);
        let c01 = p(x0, y1);
        let c11 = p(x1, y1);
        let mut out = [0u8; 3];
        for ch in 0..3 {
            let top = c00[ch] * (1.0 - tx) + c10[ch] * tx;
            let bot = c01[ch] * (1.0 - tx) + c11[ch] * tx;
            out[ch] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
        }
        out
    }

    fn blit_rgb_scaled(&mut self, src: &RgbImage, dst: Rect) {
        if src.width == 0 || src.height == 0 || dst.w == 0 || dst.h == 0 {
            return;
        }
        if src.width == dst.w && src.height == dst.h {
            for dy in 0..dst.h {
                let y = dst.y + dy;
                if y >= self.height {
                    break;
                }
                let copy_w = dst.w.min(self.width.saturating_sub(dst.x));
                let s_off = dy * src.width * 3;
                let d_off = (y * self.width + dst.x) * 3;
                self.rgb[d_off..d_off + copy_w * 3]
                    .copy_from_slice(&src.rgb[s_off..s_off + copy_w * 3]);
            }
            return;
        }
        for dy in 0..dst.h {
            let y = dst.y + dy;
            if y >= self.height {
                break;
            }
            let v = (dy as f32 + 0.5) / dst.h as f32;
            for dx in 0..dst.w {
                let x = dst.x + dx;
                if x >= self.width {
                    break;
                }
                let u = (dx as f32 + 0.5) / dst.w as f32;
                let [r, g, b] = src.sample_bilinear(u, v);
                self.set_pixel(x, y, r, g, b);
            }
        }
    }

    fn blit_shp_frame(
        &mut self,
        shp: &ShpFile,
        frame_index: usize,
        pal: &Palette,
        dst_x: usize,
        dst_y: usize,
        opaque_zero: bool,
    ) -> bool {
        let Some(frame) = shp.frames.get(frame_index) else {
            return false;
        };
        let fw = usize::from(frame.frame_width);
        let fh = usize::from(frame.frame_height);
        if fw == 0 || fh == 0 || frame.pixels.len() < fw * fh {
            return false;
        }
        let fx = usize::from(frame.frame_x);
        let fy = usize::from(frame.frame_y);
        for py in 0..fh {
            let y = dst_y + fy + py;
            if y >= self.height {
                break;
            }
            let row = py * fw;
            for px in 0..fw {
                let x = dst_x + fx + px;
                if x >= self.width {
                    break;
                }
                let index = frame.pixels[row + px];
                if index == 0 && !opaque_zero {
                    continue;
                }
                let c = pal.color(index);
                self.set_pixel(x, y, c.r, c.g, c.b);
            }
        }
        true
    }

    /// Draws single-line `GAME.FNT` text centered inside `box_rect` in `color`,
    /// squeezing horizontally if needed so localized labels never overflow.
    fn draw_fnt_centered(
        &mut self,
        font: &FntFile,
        text: &str,
        box_rect: Rect,
        max_text_w: usize,
        color: [u8; 3],
    ) {
        let glyphs: Vec<_> = text
            .chars()
            .take(MAX_LABEL_CHARS)
            .filter_map(|ch| {
                let cp = u16::try_from(ch as u32).ok()?;
                if font.draws(cp) {
                    font.glyph(cp)
                } else {
                    None
                }
            })
            .collect();
        if glyphs.is_empty() {
            return;
        }
        let mut raw_w: usize = 0;
        for (i, g) in glyphs.iter().enumerate() {
            let Some(next) = raw_w
                .checked_add(g.width as usize)
                .and_then(|v| v.checked_add(usize::from(i > 0)))
            else {
                return;
            };
            raw_w = next;
        }
        let rows = font.bitmap_rows as usize;
        if raw_w == 0 || rows == 0 {
            return;
        }
        let Some(mask_len) = raw_w.checked_mul(rows) else {
            return;
        };
        if mask_len > MAX_LABEL_MASK_PIXELS {
            return;
        }

        let limit_w = max_text_w.min(box_rect.w).max(1);
        let scale_x = if raw_w > limit_w {
            limit_w as f32 / raw_w as f32
        } else {
            1.0
        };
        let drawn_w = ((raw_w as f32) * scale_x).round() as usize;
        let start_x = box_rect.x + box_rect.w.saturating_sub(drawn_w) / 2;
        let start_y = box_rect.y + box_rect.h.saturating_sub(rows) / 2;

        // Render unscaled glyph line to a bounded 1-channel mask first, then blit.
        let mut mask = vec![false; mask_len];
        let mut pen_x = 0usize;
        for glyph in &glyphs {
            let gw = glyph.width as usize;
            for py in 0..rows {
                let mask_row = py * raw_w + pen_x;
                for px in 0..gw {
                    let alpha = glyph.rgba.get((py * gw + px) * 4 + 3).copied().unwrap_or(0);
                    if alpha > 0 {
                        mask[mask_row + px] = true;
                    }
                }
            }
            pen_x += gw + 1;
        }

        for py in 0..rows {
            let y = start_y + py;
            if y >= self.height {
                break;
            }
            for dx in 0..drawn_w {
                let sx = if scale_x < 1.0 {
                    ((dx as f32) / scale_x).floor() as usize
                } else {
                    dx
                };
                if sx < raw_w && mask[py * raw_w + sx] {
                    self.set_pixel(start_x + dx, y, color[0], color[1], color[2]);
                }
            }
        }
    }
}

#[inline]
fn clip_u8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

fn bink_frame_to_rgb(frame: &BinkFrame) -> RgbImage {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let mut rgb = vec![0u8; w * h * 3];
    for y in 0..h {
        let y_row = y * frame.stride_y;
        let uv_row = (y / 2) * frame.stride_uv;
        let out_row = y * w * 3;
        for x in 0..w {
            let y_val = i32::from(frame.y[y_row + x]);
            let u_val = i32::from(frame.u[uv_row + (x / 2)]);
            let v_val = i32::from(frame.v[uv_row + (x / 2)]);
            let (r, g, b) = match frame.color_range {
                ColorRange::Mpeg => {
                    let c = (y_val - 16) * 298;
                    let d = u_val - 128;
                    let e = v_val - 128;
                    (
                        clip_u8((c + 409 * e + 128) >> 8),
                        clip_u8((c - 100 * d - 208 * e + 128) >> 8),
                        clip_u8((c + 516 * d + 128) >> 8),
                    )
                }
                ColorRange::Jpeg => {
                    let d = u_val - 128;
                    let e = v_val - 128;
                    (
                        clip_u8(y_val + ((359 * e + 128) >> 8)),
                        clip_u8(y_val + ((-88 * d - 183 * e + 128) >> 8)),
                        clip_u8(y_val + ((454 * d + 128) >> 8)),
                    )
                }
            };
            let idx = out_row + x * 3;
            rgb[idx] = r;
            rgb[idx + 1] = g;
            rgb[idx + 2] = b;
        }
    }
    RgbImage {
        width: w,
        height: h,
        rgb,
    }
}

fn decode_bink_bytes(bytes: Vec<u8>) -> Option<RgbImage> {
    let bink = BinkFile::parse(Arc::from(bytes)).ok()?;
    if bink.header.width == 0
        || bink.header.height == 0
        || bink.header.width > MAX_BINK_DIM
        || bink.header.height > MAX_BINK_DIM
    {
        return None;
    }
    let mut decoder = BinkDecoder::new(&bink.header).ok()?;
    let total = bink.frame_index.len();
    if total == 0 {
        return None;
    }
    let target = TARGET_MOVIE_FRAME.min(total - 1);
    for idx in 0..=target {
        let packet = bink.video_packet(idx).ok()?;
        if decoder.decode_frame(packet).is_err() {
            if idx == 0 {
                return None;
            }
            break;
        }
    }
    Some(bink_frame_to_rgb(&decoder.cur))
}

fn decode_menu_movie_frame(sources: &RetailSources<'_>) -> Option<RgbImage> {
    let bytes = sources
        .read_movie_bytes("ra2ts_l.bik")
        .or_else(|| sources.read_movie_bytes("ra2ts_s.bik"))?;
    decode_bink_bytes(bytes)
}

fn resolve_label<'a>(csf: Option<&'a CsfFile>, key: &'a str, fallback: &'a str) -> &'a str {
    csf.and_then(|table| table.get(key))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
}

fn compose_classic_menu_png(dir_index: &DirIndex) -> Option<Vec<u8>> {
    let sources = RetailSources::open(dir_index);
    let movie = decode_menu_movie_frame(&sources);
    let shell_pal = sources.load_palette("shell.pal");
    let shell2_pal = sources.load_palette("shell2.pal");
    let btn_pal = sources
        .load_palette("sdbtnanm.pal")
        .or_else(|| shell2_pal.clone());

    let mnscrnl = sources.load_shp("mnscrnl.shp");
    if movie.is_none() && (mnscrnl.is_none() || shell_pal.is_none()) {
        return None;
    }

    let mut canvas = RgbImage::new_filled(CANVAS_W, CANVAS_H, [0, 0, 0]);
    let mut drew_primary = false;

    // 1. Retail 800x600 parent background (`MNSCRNL.SHP`) behind the movie area.
    if let (Some(bg), Some(pal)) = (&mnscrnl, &shell_pal) {
        drew_primary |= canvas.blit_shp_frame(bg, 0, pal, SHELL_ORIGIN_X, 0, true);
    }

    // 2. Classic RA2 / YR glowing radar & logo monitor flush with the right panel.
    if let Some(ref frame) = movie {
        canvas.blit_rgb_scaled(
            frame,
            Rect {
                x: SHELL_ORIGIN_X,
                y: 0,
                w: MOVIE_BOX_W,
                h: MOVIE_BOX_H,
            },
        );
        drew_primary = true;
    }

    if !drew_primary {
        return None;
    }

    // 3. Unstretched native 632x32 metallic lower strip flush below the monitor.
    if let (Some(lower), Some(pal)) = (sources.load_shp("lwscrnl.shp"), &shell_pal) {
        canvas.blit_shp_frame(&lower, 0, pal, SHELL_ORIGIN_X, LOWER_STRIP_Y, true);
    }

    // 4. Right sidebar top cap + warning monitor display.
    if let (Some(sdtp), Some(pal)) = (sources.load_shp("sdtp.shp"), &shell_pal) {
        canvas.blit_shp_frame(&sdtp, 0, pal, RIGHT_PANEL_X, 0, true);
    }
    if let (Some(monitor), Some(pal)) = (sources.load_shp("sdwrnanm.shp"), &shell2_pal) {
        let frame_idx = 4.min(monitor.frames.len().saturating_sub(1));
        let mw = usize::from(monitor.width);
        let mh = usize::from(monitor.height);
        let mx = RIGHT_PANEL_X + MONITOR_REL_X + MONITOR_W.saturating_sub(mw) / 2;
        let my = MONITOR_Y + MONITOR_H.saturating_sub(mh) / 2;
        canvas.blit_shp_frame(&monitor, frame_idx, pal, mx, my, false);
    }

    // 5. Right sidebar 9-row tiled button backdrop + retail default red buttons.
    if let (Some(tile), Some(pal)) = (sources.load_shp("sdbtnbkgd.shp"), &shell2_pal) {
        for row in 0..RIGHT_PANEL_TILE_COUNT {
            canvas.blit_shp_frame(
                &tile,
                0,
                pal,
                RIGHT_PANEL_X,
                RIGHT_PANEL_TOP_H + row * RIGHT_PANEL_TILE_H,
                true,
            );
        }
    }
    let menu_buttons: &[(usize, &str, &str)] = &[
        (0, "GUI:SinglePlayer", "Single Player"),
        (1, "GUI:WWOnline", "Internet"),
        (2, "GUI:Network", "Network"),
        (3, "GUI:MoviesAndCredits", "Movies & Credits"),
        (4, "GUI:Options", "Options"),
        (8, "GUI:ExitGame", "Exit Game"),
    ];
    if let (Some(btns), Some(pal)) = (sources.load_shp("sdbtnanm.shp"), &btn_pal) {
        let default_frame = 2.min(btns.frames.len().saturating_sub(1));
        for &(row, _, _) in menu_buttons {
            canvas.blit_shp_frame(
                &btns,
                default_frame,
                pal,
                BUTTON_CELL_X,
                RIGHT_PANEL_TOP_H + row * RIGHT_PANEL_TILE_H,
                false,
            );
        }
    }

    // 6. Right sidebar bottom metallic rail (clipped naturally at y = 600).
    if let (Some(sdbtm), Some(pal)) = (sources.load_shp("sdbtm.shp"), &shell_pal) {
        canvas.blit_shp_frame(&sdbtm, 0, pal, RIGHT_PANEL_X, RIGHT_PANEL_BOTTOM_Y, true);
    }

    // 7. Authentic retail yellow bitmap text from GAME.FNT + RA2MD.CSF / RA2.CSF.
    if let Some(font) = sources.load_game_font() {
        let csf = sources.load_csf();
        let heading = resolve_label(csf.as_ref(), "GUI:MainMenu", "Main Menu");
        canvas.draw_fnt_centered(
            &font,
            heading,
            Rect {
                x: RIGHT_PANEL_X + HEADING_BOX_REL_X,
                y: HEADING_BOX_Y,
                w: HEADING_BOX_W,
                h: HEADING_BOX_H,
            },
            HEADING_BOX_W,
            SHELL_TEXT_YELLOW,
        );
        for &(row, key, fallback) in menu_buttons {
            let label = resolve_label(csf.as_ref(), key, fallback);
            canvas.draw_fnt_centered(
                &font,
                label,
                Rect {
                    x: BUTTON_CELL_X,
                    y: RIGHT_PANEL_TOP_H + row * RIGHT_PANEL_TILE_H,
                    w: BUTTON_CELL_W,
                    h: RIGHT_PANEL_TILE_H,
                },
                BUTTON_FACE_MAX_W,
                SHELL_TEXT_YELLOW,
            );
        }
    }

    let full_png = encode_rgb_png(CANVAS_W as u32, CANVAS_H as u32, &canvas.rgb).ok()?;
    make_png_thumbnail(&full_png, OUTPUT_MAX_W, OUTPUT_MAX_H)
        .ok()
        .or(Some(full_png))
}

/// Renders (or loads from local disk cache) the player's actual retail RA2 / YR
/// main menu still as a `data:image/png;base64,...` URL.
pub fn get_classic_menu_preview_blocking(ra2_dir: &str) -> Result<Option<String>, String> {
    let trimmed = ra2_dir.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let dir = Path::new(trimmed);
    if !dir.is_dir() {
        return Ok(None);
    }

    let dir_index = DirIndex::scan(dir);
    let key = compute_cache_key(dir, &dir_index);
    let cdir = cache_dir();
    let cache_path = cdir.join(format!("{key}.png"));

    if cache_path.is_file() {
        if let Ok(bytes) = fs::read(&cache_path) {
            if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
                return Ok(Some(format!("data:image/png;base64,{encoded}")));
            }
        }
    }

    let Some(png_bytes) = compose_classic_menu_png(&dir_index) else {
        return Ok(None);
    };

    write_file_atomic(&cache_path, &png_bytes);
    prune_cache_dir(&cdir, &cache_path);

    let encoded = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    Ok(Some(format!("data:image/png;base64,{encoded}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn make_synthetic_palette() -> Vec<u8> {
        let mut pal = vec![0u8; 768];
        pal[3] = 48;
        pal[4] = 8;
        pal[5] = 8;
        pal[6] = 36;
        pal[7] = 38;
        pal[8] = 40;
        pal[9] = 63;
        pal[10] = 48;
        pal[11] = 12;
        pal
    }

    fn make_synthetic_shp(width: u16, height: u16, fill_index: u8) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&width.to_le_bytes());
        data.extend_from_slice(&height.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        let data_offset: u32 = 8 + 24;
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&width.to_le_bytes());
        data.extend_from_slice(&height.to_le_bytes());
        data.push(0x00);
        data.extend_from_slice(&[0u8; 11]);
        data.extend_from_slice(&data_offset.to_le_bytes());
        data.resize(
            data.len() + usize::from(width) * usize::from(height),
            fill_index,
        );
        data
    }

    fn make_synthetic_fnt_for_ascii_a() -> FntFile {
        // Minimal valid "fonT" file with glyph 'A' (0x41) = 4x4 filled square.
        let mut data = Vec::with_capacity(28 + 65536 * 2 + 64);
        data.extend_from_slice(&0x546E_6F66u32.to_le_bytes()); // magic "fonT"
        data.extend_from_slice(&0u32.to_le_bytes()); // unused
        data.extend_from_slice(&1u32.to_le_bytes()); // bytes_per_row
        data.extend_from_slice(&4u32.to_le_bytes()); // bitmap_rows
        data.extend_from_slice(&5u32.to_le_bytes()); // cell_height
        data.extend_from_slice(&2u32.to_le_bytes()); // num_glyph_slots
        data.extend_from_slice(&5u32.to_le_bytes()); // glyph_stride (1 + 1*4)
        let mut table = vec![0u8; 65536 * 2];
        table[0x41 * 2..0x41 * 2 + 2].copy_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&table);
        // 1-based glyph slot 1 ('A': width=4, 4 solid rows 0xF0) starts at offset 0 of bitmap_data.
        data.extend_from_slice(&[4, 0xF0, 0xF0, 0xF0, 0xF0]);
        data.extend_from_slice(&[0u8; 5]);
        FntFile::from_bytes(&data).expect("synthetic FNT must parse")
    }

    #[test]
    fn missing_or_empty_ra2_dir_returns_none() {
        assert_eq!(get_classic_menu_preview_blocking("").unwrap(), None);
        assert_eq!(
            get_classic_menu_preview_blocking("/nonexistent/ra2/folder/vera20k-test").unwrap(),
            None
        );
    }

    #[test]
    fn empty_directory_without_retail_assets_returns_none() {
        let tmp = std::env::temp_dir().join(format!(
            "vera20k-classic-menu-empty-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&tmp).unwrap();
        let idx = DirIndex::scan(&tmp);
        let res = compose_classic_menu_png(&idx);
        let _ = fs::remove_dir_all(&tmp);
        assert!(res.is_none());
    }

    #[test]
    fn mnscrnl_without_shell_palette_returns_none_instead_of_black_png() {
        let tmp = std::env::temp_dir().join(format!(
            "vera20k-classic-menu-nopal-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("MNSCRNL.SHP"), make_synthetic_shp(8, 8, 1)).unwrap();
        let idx = DirIndex::scan(&tmp);
        let res = compose_classic_menu_png(&idx);
        let _ = fs::remove_dir_all(&tmp);
        assert!(res.is_none());
    }

    #[test]
    fn rejects_oversized_shp_bomb_and_oversized_bink_header() {
        // SHP with 500 frames x 100x100 (= 5M pixels > 4M budget) sharing one payload slice.
        let mut bomb = Vec::new();
        let frames: u16 = 500;
        let payload_off = 8u32 + u32::from(frames) * 24;
        bomb.extend_from_slice(&0u16.to_le_bytes());
        bomb.extend_from_slice(&100u16.to_le_bytes());
        bomb.extend_from_slice(&100u16.to_le_bytes());
        bomb.extend_from_slice(&frames.to_le_bytes());
        for _ in 0..frames {
            bomb.extend_from_slice(&0u16.to_le_bytes());
            bomb.extend_from_slice(&0u16.to_le_bytes());
            bomb.extend_from_slice(&100u16.to_le_bytes());
            bomb.extend_from_slice(&100u16.to_le_bytes());
            bomb.push(0x00);
            bomb.extend_from_slice(&[0u8; 11]);
            bomb.extend_from_slice(&payload_off.to_le_bytes());
        }
        bomb.resize(bomb.len() + 100 * 100, 1);

        let tmp = std::env::temp_dir().join(format!(
            "vera20k-classic-menu-bomb-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("MNSCRNL.SHP"), bomb).unwrap();
        let idx = DirIndex::scan(&tmp);
        let sources = RetailSources::open(&idx);
        assert!(sources.load_shp("mnscrnl.shp").is_none());
        let _ = fs::remove_dir_all(&tmp);

        // Oversized BIKi header (7680 x 4800) must be rejected before BinkDecoder allocates.
        let mut bik = Vec::new();
        bik.extend_from_slice(&0x694B_4942u32.to_le_bytes()); // "BIKi"
        bik.extend_from_slice(&64u32.to_le_bytes()); // file_size - 8
        bik.extend_from_slice(&1u32.to_le_bytes()); // num_frames
        bik.extend_from_slice(&8u32.to_le_bytes()); // largest_frame
        bik.extend_from_slice(&0u32.to_le_bytes()); // unused
        bik.extend_from_slice(&7680u32.to_le_bytes()); // width > MAX_BINK_DIM
        bik.extend_from_slice(&4800u32.to_le_bytes()); // height > MAX_BINK_DIM
        bik.extend_from_slice(&15u32.to_le_bytes()); // fps_num
        bik.extend_from_slice(&1u32.to_le_bytes()); // fps_den
        bik.extend_from_slice(&0u32.to_le_bytes()); // video_flags
        bik.extend_from_slice(&0u32.to_le_bytes()); // num_audio_tracks
        bik.extend_from_slice(&52u32.to_le_bytes()); // frame 0 offset (keyframe bit clear -> 52)
        bik.extend_from_slice(&60u32.to_le_bytes()); // end offset
        bik.extend_from_slice(&[0u8; 16]);
        assert!(decode_bink_bytes(bik).is_none());
    }

    #[test]
    fn draw_fnt_centered_bounds_long_labels_and_draws_yellow_pixels() {
        let font = make_synthetic_fnt_for_ascii_a();
        let mut img = RgbImage::new_filled(40, 20, [0, 0, 0]);
        let long_text = "A".repeat(10_000);
        img.draw_fnt_centered(
            &font,
            &long_text,
            Rect {
                x: 4,
                y: 4,
                w: 32,
                h: 12,
            },
            20,
            SHELL_TEXT_YELLOW,
        );
        let yellow_pixels = img
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|px| **px == SHELL_TEXT_YELLOW)
            .count();
        assert!(yellow_pixels > 0);
    }

    #[test]
    fn prune_cache_dir_keeps_tmp_files_and_caps_png_entries() {
        let tmp = std::env::temp_dir().join(format!(
            "vera20k-classic-menu-prune-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&tmp).unwrap();
        let keep = tmp.join("keep.png");
        fs::write(&keep, b"png").unwrap();
        let staging = tmp.join("inflight.png.123.tmp");
        fs::write(&staging, b"tmp").unwrap();
        for i in 0..10 {
            fs::write(tmp.join(format!("old-{i}.png")), b"png").unwrap();
        }
        prune_cache_dir(&tmp, &keep);
        assert!(keep.is_file());
        assert!(staging.is_file(), "pruning must never delete atomic .tmp files");
        let remaining_pngs = fs::read_dir(&tmp)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.path()
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s == "png")
            })
            .count();
        assert!(remaining_pngs <= MAX_CACHED_PREVIEWS);
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn synthetic_loose_shell_assets_compose_valid_png_and_update_fingerprint() {
        let tmp = std::env::temp_dir().join(format!(
            "vera20k-classic-menu-synth-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&tmp).unwrap();
        fs::write(tmp.join("SHELL.PAL"), make_synthetic_palette()).unwrap();
        fs::write(tmp.join("MNSCRNL.SHP"), make_synthetic_shp(8, 8, 1)).unwrap();
        fs::write(tmp.join("SDTP.SHP"), make_synthetic_shp(8, 8, 2)).unwrap();
        fs::write(tmp.join("SDBTNANM.SHP"), make_synthetic_shp(8, 8, 3)).unwrap();

        let idx_before = DirIndex::scan(&tmp);
        let png =
            compose_classic_menu_png(&idx_before).expect("synthetic shell assets should render");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        // Fingerprint changes when a tracked archive or loose override changes.
        let key_before = compute_cache_key(&tmp, &idx_before);
        std::thread::sleep(Duration::from_millis(20));
        fs::write(tmp.join("ra2md.csf"), b"override-csf").unwrap();
        let idx_after = DirIndex::scan(&tmp);
        let key_after = compute_cache_key(&tmp, &idx_after);
        assert_ne!(key_before, key_after);

        let _ = fs::remove_dir_all(&tmp);
    }
}
