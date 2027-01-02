//! VERA's HD art terrain: 2x upscaled theater tiles, overlays, smudges and
//! terrain objects, sampled by the tile and overlay blitters while the camera
//! is at zoom 1 or in (`hd_art::HD_MIN_ZOOM`).
//!
//! VERA-only presentation extension, part of HD art (`[VERA] HdArtWithPack=`,
//! `render::hd_switch`, on by default), experimental
//! (`docs/en/zoom-one-pass.md`, phase 2). The tile atlas and the overlay atlas
//! each keep an [`RgbaTwin`]: a copy of their page at twice the resolution in
//! the same layout, each picture the pack's where it has one and the 1x one
//! doubled where not, with the 1x picture's coverage. While the camera is at
//! 100% or zoomed in with HD art on (`render::hd_art::bind_hd_twins`), the
//! atlas binds the twin in place of its page, and the same draws read it
//! (`zdepth_shader.wgsl`, `sprite_source.wgsl`); light, Z and palette
//! handling stay the draw's own. Nothing reaches `sim/`, a save, a replay or
//! the network.
//!
//! The pictures live in the art pack's `terrain` folder
//! (`hd_art/pack/terrain` beside the executable, or `VERA20K_HD_ART_PACK`):
//! `<hash>.png` per tile, exactly 2x the tile's rectangle, RGB in the
//! theater palette. The hash ([`tile_hash`]) is the FNV-1a of the tile's size
//! and the RGBA the engine colours it with (`TmpFile::tile_to_rgba`), so a
//! tile finds its picture whatever map, set or variant uses it.
//! A picture in the pack's `objects` folder goes before the one in `terrain`.
//! On the overlay and bridge atlases it cuts itself out by its own alpha
//! (`source_cover` in `sprite_source.wgsl`), so its outline need not be the
//! 1x picture's; and with such a folder the twins also draw zoomed out.
//! `VERA20K_HD_DUMP_TERRAIN=<folder>` writes `<hash>.rgba` (u16 width,
//! u16 height, RGBA) for every tile of the loaded theater the pack lacks, for
//! an offline upscaler.

use std::path::PathBuf;

use super::atlas_mips::SrgbTables;
use super::hd_art::{TwinSwap, compose_rgba_twin_scaled};
#[cfg(all(test, tests_render_a_r))]
use super::hd_art::compose_rgba_twin;
use super::hd_loader::HdLoader;
use crate::util::time::{Duration, Instant};

/// Pictures asked of the pack readers (`render::hd_loader`) and not yet
/// back: the whole map's ground arrives over a few frames instead of
/// stalling one. A phone holds fewer read pictures at once.
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
const MAX_IN_FLIGHT: usize = 512;
#[cfg(any(target_os = "android", target_os = "horizon"))]
const MAX_IN_FLIGHT: usize = 64;

/// RGBA bytes of finished pictures put on the twin in one frame, so a burst
/// of arrivals spreads over a few frames.
const UPLOAD_BYTES_PER_FRAME: usize = 16 << 20;

/// Render-thread time a twin spends putting finished pictures up in one
/// frame: past it the rest wait for the next frame, so the arrivals never
/// stretch a frame (the readers already composed them, `twin_chain`).
const UPLOAD_TIME_PER_FRAME: Duration = Duration::from_millis(3);

/// Levels a twin has at most, 2x, 1x and down to an eighth: as far out as
/// [`FAR_MIN_ZOOM`] reads. Fewer on a page that has fewer itself, as its
/// pictures stand closer.
const MAX_LEVELS: u32 = 5;

/// The camera zoom down to which a page with pictures of the pack's `objects`
/// folder draws its twin, as far as the pack's ground shows
/// (`hd_ground::MIN_ZOOM`); without them only from 100% in.
pub const FAR_MIN_ZOOM: f32 = super::hd_ground::MIN_ZOOM;

/// The size of level `level` of a twin of `size` texels.
fn level_size(size: [u32; 2], level: u32) -> [u32; 2] {
    size.map(|side| side.div_ceil(1 << level))
}

/// Four premultiplied texels averaged as light, as the 1x page's own levels
/// are (`atlas_mips`): averaged as they are encoded, thin bright lines such as
/// road paint would fade zoomed out.
fn average_light(four: [[u8; 4]; 4], srgb: &SrgbTables) -> [u8; 4] {
    let cover: u32 = four.iter().map(|texel| u32::from(texel[3])).sum();
    if cover == 0 {
        return [0; 4];
    }
    let alpha = (cover + 2) / 4;
    let colour = |channel: usize| {
        let shown = four.iter().filter(|texel| texel[3] > 0);
        let light: f32 = shown
            .map(|texel| {
                let whole = u32::from(texel[channel]) * 255 / u32::from(texel[3]);
                srgb.decode[whole.min(255) as usize] * f32::from(texel[3])
            })
            .sum();
        let encoded = u32::from(srgb.encode_u8(light / cover as f32));
        ((encoded * alpha + 127) / 255) as u8
    };
    [colour(0), colour(1), colour(2), alpha as u8]
}

/// Whether `native` (1x RGBA) is a pure black shadow stencil (as produced by
/// `bridge_atlas::shadow_stencil_to_rgba`), which gains a smooth 2x outline
/// automatically when `own_cover` is enabled and no custom picture is present.
fn is_shadow_stencil(native: &[u8]) -> bool {
    let mut has_cover = false;
    for px in native.chunks_exact(4) {
        if px[3] > 0 {
            if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                return false;
            }
            has_cover = true;
        }
    }
    has_cover
}

/// A picture's twin texels, premultiplied, level after level at `target_scale`
/// (2 or 4): `art` (`art_scale`x), by its own alpha when `own` (2x), else by
/// the 1x picture's (`compose_rgba_twin_scaled`). Pure shadow stencils without
/// pack art gain a smooth 2x cover automatically when `own` is true.
fn twin_chain_scaled(
    native: &[u8],
    size: [u32; 2],
    art: Option<(&[u8], u32)>,
    target_scale: u32,
    own: bool,
    debug: [u8; 3],
    levels: u32,
    srgb: &SrgbTables,
) -> Vec<u8> {
    let full = size.map(|side| side * target_scale);
    let mut chain = match art.filter(|&(bytes, art_scale)| {
        own && art_scale == target_scale && bytes.len() == (full[0] * full[1] * 4) as usize
    }) {
        Some((art, _)) => art
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, alpha]| {
                let lit = |c: u8| ((u32::from(c) * u32::from(alpha) + 127) / 255) as u8;
                let [r, g, b] = super::hd_art::debug_tint([r, g, b], debug).map(lit);
                [r, g, b, alpha]
            })
            .collect(),
        None if own && target_scale == 2 && is_shadow_stencil(native) => {
            let mask: Vec<bool> = native.chunks_exact(4).map(|px| px[3] > 0).collect();
            let cover = super::hd_outline::smooth_cover(&mask, size.map(|side| side as usize));
            cover.into_iter().flat_map(|a| [0, 0, 0, a]).collect()
        }
        None => compose_rgba_twin_scaled(native, size, art, target_scale, debug),
    };
    let mut start = 0;
    for level in 1..levels {
        let [from_w, from_h] = level_size(full, level - 1).map(|side| side as usize);
        let [w, h] = level_size(full, level).map(|side| side as usize);
        let end = chain.len();
        for y in 0..h {
            for x in 0..w {
                let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| {
                    let (x, y) = (2 * x + dx, 2 * y + dy);
                    if x < from_w && y < from_h {
                        let at = start + (y * from_w + x) * 4;
                        [chain[at], chain[at + 1], chain[at + 2], chain[at + 3]]
                    } else {
                        [0; 4]
                    }
                });
                chain.extend(if level == 1 && target_scale == 2 {
                    [0, 1, 2, 3].map(|channel| {
                        let sum: u32 = four.iter().map(|texel| u32::from(texel[channel])).sum();
                        ((sum + 2) / 4) as u8
                    })
                } else {
                    average_light(four, srgb)
                });
            }
        }
        start = end;
    }
    chain
}

#[cfg(all(test, tests_render_a_r))]
fn twin_chain(
    native: &[u8],
    size: [u32; 2],
    art: Option<&[u8]>,
    own: bool,
    debug: [u8; 3],
    levels: u32,
    srgb: &SrgbTables,
) -> Vec<u8> {
    twin_chain_scaled(native, size, art.map(|bytes| (bytes, 2)), 2, own, debug, levels, srgb)
}

/// Premultiplied mip chain for a 4x object picture (`art`, `4*w x 4*h` RGBA,
/// own alpha cover): level 0 is 4x, level 1 is 2x, level 2 is 1x, and further
/// levels downsample in linear light (`average_light`).
pub(crate) fn twin_chain_4x(
    size: [u32; 2],
    art: &[u8],
    debug: [u8; 3],
    levels: u32,
    srgb: &SrgbTables,
) -> Vec<u8> {
    let full = size.map(|side| side * 4);
    let mut chain: Vec<u8> = art
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, alpha]| {
            let lit = |c: u8| ((u32::from(c) * u32::from(alpha) + 127) / 255) as u8;
            let [r, g, b] = super::hd_art::debug_tint([r, g, b], debug).map(lit);
            [r, g, b, alpha]
        })
        .collect();
    let mut start = 0;
    for level in 1..levels {
        let [from_w, from_h] = level_size(full, level - 1).map(|side| side as usize);
        let [w, h] = level_size(full, level).map(|side| side as usize);
        let end = chain.len();
        for y in 0..h {
            for x in 0..w {
                let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| {
                    let (x, y) = (2 * x + dx, 2 * y + dy);
                    if x < from_w && y < from_h {
                        let at = start + (y * from_w + x) * 4;
                        [chain[at], chain[at + 1], chain[at + 2], chain[at + 3]]
                    } else {
                        [0; 4]
                    }
                });
                chain.extend(average_light(four, srgb));
            }
        }
        start = end;
    }
    chain
}

/// FNV-1a 64 of a tile: width and height (u16 little-endian), then its RGBA.
pub fn tile_hash(width: u32, height: u32, rgba: &[u8]) -> u64 {
    super::hd_art::frame_hash(width, height, rgba)
}

/// The names in the pack's `objects` folder, read once for a page: whether a
/// picture is there decides how it is cut out, before a reader opens it.
fn object_names(dir: &std::path::Path) -> std::collections::HashSet<u64> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Default::default();
    };
    entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name();
            u64::from_str_radix(name.to_str()?.split('.').next()?, 16).ok()
        })
        .collect()
}

/// The pack's terrain folder (`hd_art::pack_dir`).
fn pack_dir() -> Option<PathBuf> {
    super::hd_art::pack_subdir("terrain")
}

/// Whether the pack has pictures for a twin: a `terrain` or an `objects`
/// folder.
fn has_pictures() -> bool {
    ["terrain", "objects"]
        .into_iter()
        .any(|name| super::hd_art::pack_subdir(name).is_some_and(|dir| dir.is_dir()))
}

/// Whether a 2x terrain/overlay HD twin (`RgbaTwin`) can be created and bound
/// on `device`: requires an installed HD pack with pictures for one and a
/// non-WebGL2 device (`hd_art::twins_on` is always false on WebGL2 fallback).
pub fn twin_available(device: &wgpu::Device) -> bool {
    !super::gpu::webgl_fallback(device) && super::hd_art::pack_available() && has_pictures()
}

/// Write every tile of `images` the pack lacks as `<hash>.rgba` into the
/// `VERA20K_HD_DUMP_TERRAIN` folder. Nothing when it is unset.
pub fn dump_tiles<'a>(images: impl IntoIterator<Item = &'a crate::map::theater::TileImage>) {
    dump_rgba(
        images
            .into_iter()
            .map(|tile| (tile.width, tile.height, tile.rgba.as_slice())),
        "rgba",
    );
}

/// Write each `(width, height, rgba)` picture the pack lacks as
/// `<hash>.<extension>` into the `VERA20K_HD_DUMP_TERRAIN` folder: `rgba` for
/// tiles, which the upscaler pads with copies of themselves, `srgba` for
/// overlay and terrain object sprites, padded with their edge colours.
pub fn dump_rgba<'a>(pictures: impl IntoIterator<Item = (u32, u32, &'a [u8])>, extension: &str) {
    let Some(dump) = std::env::var_os("VERA20K_HD_DUMP_TERRAIN").map(PathBuf::from) else {
        return;
    };
    let pack = ["terrain", "objects"].map(super::hd_art::pack_subdir);
    let _ = std::fs::create_dir_all(&dump);
    let mut written = 0;
    for (width, height, rgba) in pictures {
        if width == 0 || height == 0 || rgba.len() != (width * height * 4) as usize {
            continue;
        }
        let name = format!("{:016x}", tile_hash(width, height, rgba));
        let in_folder = |folder: &PathBuf| {
            super::hd_loader::resolve(&folder.join(format!("{name}.png"))).is_some()
        };
        if pack.iter().flatten().any(in_folder) {
            continue;
        }
        let path = dump.join(format!("{name}.{extension}"));
        if path.exists() {
            continue;
        }
        let mut bytes = Vec::with_capacity(4 + rgba.len());
        bytes.extend_from_slice(&(width as u16).to_le_bytes());
        bytes.extend_from_slice(&(height as u16).to_le_bytes());
        bytes.extend_from_slice(rgba);
        if std::fs::write(path, bytes).is_ok() {
            written += 1;
        }
    }
    log::info!(
        "HD art terrain dump: {written} new .{extension} in {}",
        dump.display()
    );
}

/// Where a dumped sprite was decoded from: its SHP file, frame index and
/// palette file, as the sprite's renderer read them.
pub struct SpriteSource {
    pub file: String,
    pub frame: usize,
    /// The palette file the sprite was decoded with; a TerrainType ART
    /// `Palette=` supplies a name that is not known at compile time.
    pub palette: String,
}

/// One dumped sprite and its origin, for [`dump_manifest`].
pub struct ManifestRow<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
    pub source: &'a SpriteSource,
    /// `overlay`, `terrain`, `rubble` or `smudge`.
    pub category: &'a str,
}

/// The manifest's file name in the `VERA20K_HD_DUMP_TERRAIN` folder.
const MANIFEST: &str = "manifest.tsv";

/// The manifest's header line.
const MANIFEST_HEADER: &str = "hash\tfile\tframe\tpalette\tcategory\ttheater";

/// Append a line to `manifest.tsv` in the `VERA20K_HD_DUMP_TERRAIN` folder
/// for each of `rows` whose hash it lacks, whether or not the pack has its
/// picture: the hash of [`dump_rgba`]'s `<hash>.srgba`, then the SHP file,
/// frame, palette, category and `theater`, tab-separated. Nothing when the
/// variable is unset.
pub fn dump_manifest<'a>(theater: &str, rows: impl IntoIterator<Item = ManifestRow<'a>>) {
    let Some(dump) = std::env::var_os("VERA20K_HD_DUMP_TERRAIN").map(PathBuf::from) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dump);
    let path = dump.join(MANIFEST);
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            log::warn!("HD art dump: {} not read: {error}", path.display());
            return;
        }
    };
    let mut text = String::new();
    let added = manifest_lines(&existing, theater, rows, &mut text);
    if existing.is_empty() {
        text.insert_str(0, &format!("{MANIFEST_HEADER}\n"));
    } else if text.is_empty() {
        return;
    } else if !existing.ends_with('\n') {
        text.insert(0, '\n');
    }
    use std::io::Write as _;
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(text.as_bytes()));
    match written {
        Ok(()) => log::info!(
            "HD art dump: {added} new manifest lines in {}",
            path.display()
        ),
        Err(error) => log::warn!("HD art dump: {} not written: {error}", path.display()),
    }
}

/// The lines [`dump_manifest`] appends to a manifest holding `existing`, into
/// `out`: one per row whose hash neither `existing` nor an earlier row has.
/// Returns how many.
fn manifest_lines<'a>(
    existing: &str,
    theater: &str,
    rows: impl IntoIterator<Item = ManifestRow<'a>>,
    out: &mut String,
) -> usize {
    let mut seen: std::collections::HashSet<String> = existing
        .lines()
        .skip(1)
        .filter_map(|line| line.split('\t').next())
        .map(str::to_owned)
        .collect();
    let mut added = 0;
    for row in rows {
        if row.width == 0
            || row.height == 0
            || row.rgba.len() != (row.width * row.height * 4) as usize
        {
            continue;
        }
        let hash = format!("{:016x}", tile_hash(row.width, row.height, row.rgba));
        if !seen.insert(hash.clone()) {
            continue;
        }
        out.push_str(&format!(
            "{hash}\t{}\t{}\t{}\t{}\t{theater}\n",
            row.source.file, row.source.frame, row.source.palette, row.category
        ));
        added += 1;
    }
    added
}

/// VERA-only, experimental (`docs/en/zoom-one-pass.md`): an RGBA atlas page's
/// HD twin, the tile atlas's or the overlay atlas's. Made empty the first
/// frame it is asked for; the pack readers (`render::hd_loader`, at most
/// [`MAX_IN_FLIGHT`] at a time) then read every picture's art and compose
/// its texels, which go up when they are back ([`UPLOAD_BYTES_PER_FRAME`]
/// and [`UPLOAD_TIME_PER_FRAME`] a frame); a picture the pack lacks takes
/// its 1x pixels doubled (nearest). The page draws 1x until every picture
/// is on the twin, then swaps to it, so no frame puts the whole page up.
/// A twin the device cannot hold is left out, and the page stays 1x.
pub struct RgbaTwin {
    dir: PathBuf,
    /// The pack's `objects` folder and the pictures in it.
    objects: (PathBuf, std::collections::HashSet<u64>),
    /// Whether a picture of that folder cuts itself out by its own alpha.
    own_cover: bool,
    /// Whether this twin may promote itself lazily to 4x when `terrain/` has
    /// any 4x picture (used for `TileAtlas`, while `OverlayAtlas`/`BridgeAtlas`
    /// use the compact `OverlayHd4x` shelf).
    allow_4x: bool,
    /// Active twin scale (2 by default; promoted to 4 lazily if `allow_4x`
    /// finds any 4x tile picture and `size * 4` fits in GPU limits).
    scale: u32,
    levels: u32,
    srgb: std::sync::Arc<SrgbTables>,
    /// The 1x page's encoded RGBA, until every picture's art is back.
    rgba: Vec<u8>,
    size: [u32; 2],
    /// Each picture's 1x origin and size on the page.
    pictures: Vec<([u32; 2], [u32; 2])>,
    label: &'static str,
    /// The debug tint (`hd_art::debug_tint`).
    debug: [u8; 3],
    texture: Option<wgpu::Texture>,
    binding: Option<wgpu::BindGroup>,
    /// Pictures whose art was put on `texture`, which `binding` then shows.
    generation: u64,
    /// Pictures whose art was asked for, in `pictures` order.
    asked: usize,
    /// The pack readers while art is being read; a finished picture's key
    /// is its index in `pictures`.
    loader: Option<HdLoader>,
    /// Too big for the device: no twin.
    left_out: bool,
    /// Every picture is on the twin: the page may draw it.
    complete: bool,
    swap: TwinSwap,
}

impl RgbaTwin {
    /// The twin of page `rgba` (`size`, encoded RGBA) holding `pictures`;
    /// None when the pack has none for it. `own_cover`: pictures of the pack's
    /// `objects` folder bring their own outline. `mip_levels`: how many levels
    /// the page's own places are aligned for (`atlas_mips`).
    pub fn new(
        label: &'static str,
        rgba: Vec<u8>,
        size: [u32; 2],
        pictures: Vec<([u32; 2], [u32; 2])>,
        debug: [u8; 3],
        own_cover: bool,
        mip_levels: u32,
    ) -> Option<Self> {
        if !has_pictures() {
            return None;
        }
        let dir = pack_dir()?;
        let objects_dir = super::hd_art::pack_subdir("objects")?;
        let objects = object_names(&objects_dir);
        // The page's levels and the 2x one before them; zoomed out, only a
        // page with `objects` pictures draws its twin (`draws`).
        let deepest = if own_cover && !objects.is_empty() { MAX_LEVELS } else { 2 };
        (rgba.len() == (size[0] * size[1] * 4) as usize).then_some(Self {
            dir,
            objects: (objects_dir, objects),
            own_cover,
            allow_4x: !own_cover,
            scale: 2,
            levels: (mip_levels + 1).min(deepest),
            srgb: std::sync::Arc::new(SrgbTables::new()),
            rgba,
            size,
            pictures,
            label,
            debug,
            texture: None,
            binding: None,
            generation: 0,
            asked: 0,
            loader: None,
            left_out: false,
            complete: false,
            swap: TwinSwap::default(),
        })
    }

    /// The picture at `origin`, `size`, of the 1x page.
    fn picture(&self, [x, y]: [u32; 2], [width, height]: [u32; 2]) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in y..y + height {
            let start = ((row * self.size[0] + x) * 4) as usize;
            rgba.extend_from_slice(&self.rgba[start..start + (width * 4) as usize]);
        }
        rgba
    }

    /// Where picture `index`'s art is in the pack, its 1x size, the
    /// picture's own 1x RGBA, and whether the art cuts itself out.
    fn art_path(&self, index: usize) -> (PathBuf, [u32; 2], Vec<u8>, bool) {
        let (origin, size) = self.pictures[index];
        let native = self.picture(origin, size);
        let hash = tile_hash(size[0], size[1], &native);
        let (objects, names) = &self.objects;
        let object = names.contains(&hash);
        let dir = if object { objects } else { &self.dir };
        (
            dir.join(format!("{hash:016x}.png")),
            size,
            native,
            object && self.own_cover,
        )
    }

    /// True if any picture on this page has a 4x file in `terrain/` (stops on
    /// the first match; only called lazily when HD Art is turned ON).
    fn has_any_4x_picture(&self) -> bool {
        let terrain_names = object_names(&self.dir);
        if terrain_names.is_empty() {
            return false;
        }
        for &(origin, size) in &self.pictures {
            let native = self.picture(origin, size);
            let hash = tile_hash(size[0], size[1], &native);
            if !terrain_names.contains(&hash) {
                continue;
            }
            let path = self.dir.join(format!("{hash:016x}.png"));
            let want = [size[0].saturating_mul(4), size[1].saturating_mul(4)];
            if super::hd_loader::read_picture_header_size(&path) == Some(want) {
                return true;
            }
        }
        false
    }

    /// Put `chain`, picture `index`'s texels (`twin_chain_scaled`), on the twin.
    fn put_chain(&self, queue: &wgpu::Queue, texture: &wgpu::Texture, index: usize, chain: &[u8]) {
        let Some(&(origin, size)) = self.pictures.get(index) else {
            return;
        };
        let scale = self.scale;
        let mut start = 0;
        for level in 0..self.levels {
            // Shadow stencils stand closer than the deeper levels' texels
            // (`atlas_mips::AtlasLayoutOptions::needs_mips`): they read the
            // first two only (`cover_texel` in `sprite_source.wgsl`).
            if origin.iter().any(|at| (at * scale) % (1 << level) != 0) {
                return;
            }
            let [width, height] = level_size(size.map(|side| side * scale), level);
            let end = start + (width * height * 4) as usize;
            let Some(texels) = chain.get(start..end).filter(|texels| !texels.is_empty()) else {
                return;
            };
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: level,
                    origin: wgpu::Origin3d {
                        x: (origin[0] * scale) >> level,
                        y: (origin[1] * scale) >> level,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                texels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            start = end;
        }
    }

    /// Whether the twin has pictures that cut themselves out by their own
    /// alpha (`source_cover` in `sprite_source.wgsl`).
    pub fn own_cover(&self) -> bool {
        self.own_cover && !self.objects.1.is_empty()
    }

    /// Whether the page draws its twin: `on` from 100% in, `far` further out
    /// (down to [`FAR_MIN_ZOOM`]) when the pack has an `objects` folder.
    pub fn draws(&self, on: bool, far: bool) -> bool {
        on || (far && !self.objects.1.is_empty())
    }

    /// A number that changes whenever the twin's texels change under its
    /// binding. The page binds the twin only once every picture is on it
    /// ([`Self::bind`]), so until then nothing drawn changes: 0.
    pub fn generation(&self) -> u64 {
        if self.complete { self.generation } else { 0 }
    }

    /// Put the twin's binding (`make` makes it from the twin's view) in
    /// `slot` when `on`, making the twin first and reading more of its art;
    /// otherwise the 1x binding back. Returns whether the twin's is in.
    pub fn bind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: &mut wgpu::BindGroup,
        on: bool,
        make: impl FnOnce(&wgpu::TextureView) -> wgpu::BindGroup,
    ) -> bool {
        if on && !self.left_out && self.texture.is_none() {
            let max = device.limits().max_texture_dimension_2d;
            if self.allow_4x {
                let size4 = self.size.map(|side| side.saturating_mul(4));
                if size4[0] <= max && size4[1] <= max && self.has_any_4x_picture() {
                    self.scale = 4;
                    // 4x, 2x, 1x mip levels for zoom >= 100%.
                    self.levels = self.levels.max(3).min(MAX_LEVELS);
                } else if (size4[0] > max || size4[1] > max) && self.has_any_4x_picture() {
                    log::warn!(
                        "HD art: {} 4x twin ({}x{}) exceeds GPU max {max} px; keeping 2x twin",
                        self.label,
                        size4[0],
                        size4[1]
                    );
                }
            }
            let size = self.size.map(|side| side * self.scale);
            if size[0] > max || size[1] > max {
                log::warn!(
                    "HD art: the {} twin ({}x{}) is past this GPU's {max} px; it stays 1x",
                    self.label,
                    size[0],
                    size[1]
                );
                self.left_out = true;
                self.rgba = Vec::new();
            } else {
                // No level's size may pass the page's own: a small page
                // has fewer.
                self.levels = self.levels.min(size[0].min(size[1]).ilog2() + 1);
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    texture_binding_view_dimension: None,
                    label: Some(self.label),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: self.levels,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                self.binding = Some(make(&texture.create_view(&Default::default())));
                self.texture = Some(texture);
                log::info!(
                    "HD art: {} {}x twin {}x{}, {} pictures",
                    self.label,
                    self.scale,
                    size[0],
                    size[1],
                    self.pictures.len()
                );
            }
        }
        if let Some(texture) = &self.texture {
            let (mut uploaded, started) = (0, Instant::now());
            while uploaded < UPLOAD_BYTES_PER_FRAME && started.elapsed() < UPLOAD_TIME_PER_FRAME {
                let Some(loaded) = self.loader.as_mut().and_then(HdLoader::take) else {
                    break;
                };
                match loaded.rgba {
                    Some(chain) => {
                        uploaded += chain.len();
                        self.put_chain(queue, texture, loaded.key as usize, &chain);
                    }
                    None => {
                        let index = loaded.key as usize;
                        let (origin, size) = self.pictures[index];
                        let native = self.picture(origin, size);
                        let (debug, levels, srgb) = (self.debug, self.levels, &self.srgb);
                        let smooth_shadow =
                            self.own_cover && self.scale == 2 && is_shadow_stencil(&native);
                        let chain = twin_chain_scaled(
                            &native,
                            size,
                            None,
                            self.scale,
                            smooth_shadow,
                            debug,
                            levels,
                            srgb,
                        );
                        self.put_chain(queue, texture, index, &chain);
                    }
                }
                self.generation += 1;
            }
            if on && self.asked < self.pictures.len() {
                let target_scale = self.scale;
                let scales: &[u32] = if self.allow_4x { &[4, 2] } else { &[2] };
                if super::hd_art::read_at_once() {
                    for index in self.asked..self.pictures.len() {
                        let (path, size, native, own) = self.art_path(index);
                        let loaded = super::hd_loader::read_picture_scaled(&path, size, scales);
                        let (debug, levels, srgb) = (self.debug, self.levels, &self.srgb);
                        let art = loaded.as_ref().map(|(s, bytes)| (bytes.as_slice(), *s));
                        let use_own = own
                            || (self.own_cover
                                && target_scale == 2
                                && art.is_none()
                                && is_shadow_stencil(&native));
                        let chain = twin_chain_scaled(
                            &native,
                            size,
                            art,
                            target_scale,
                            use_own,
                            debug,
                            levels,
                            srgb,
                        );
                        self.put_chain(queue, texture, index, &chain);
                        self.generation += 1;
                    }
                    self.asked = self.pictures.len();
                } else {
                    while self.asked < self.pictures.len()
                        && self
                            .loader
                            .as_ref()
                            .is_none_or(|loader| loader.in_flight() < MAX_IN_FLIGHT)
                    {
                        let index = self.asked;
                        let (path, size, native, own) = self.art_path(index);
                        let (debug, levels) = (self.debug, self.levels);
                        let srgb = std::sync::Arc::clone(&self.srgb);
                        self.loader
                            .get_or_insert_with(|| HdLoader::new("HD terrain reader"))
                            .request_prepared_scaled(
                                index as u64,
                                path,
                                size,
                                scales.to_vec(),
                                Box::new(move |loaded| {
                                    let (art_scale, art) = loaded?;
                                    Some(twin_chain_scaled(
                                        &native,
                                        size,
                                        Some((&art, art_scale)),
                                        target_scale,
                                        own,
                                        debug,
                                        levels,
                                        &srgb,
                                    ))
                                }),
                            );
                        self.asked += 1;
                    }
                }
            }
            if self.asked == self.pictures.len()
                && self
                    .loader
                    .as_ref()
                    .is_none_or(|loader| loader.in_flight() == 0)
            {
                // Every picture's art is in: the 1x copy and the readers go,
                // and the page draws the twin.
                self.rgba = Vec::new();
                self.loader = None;
                self.complete = true;
            }
        }
        let binding = self.binding.as_ref().filter(|_| self.complete);
        self.swap.set(slot, binding, on);
        on && binding.is_some()
    }
}

/// Candidate overlay/terrain sprite that exists in `objects/` and may carry a
/// 4x picture (`4*w x 4*h`). Scanned lazily only when HD Art is turned ON.
pub(crate) struct Overlay4xCandidate<K, E> {
    pub key: K,
    pub entry: E,
    pub hash: u64,
    pub size: [u32; 2],
    pub indices: Vec<u8>,
}

struct Packed4xSlot<K, E> {
    key: K,
    entry: E,
    hash: u64,
    origin: [u32; 2],
    size: [u32; 2],
}

/// Compact per-map 4x GPU page for `OverlayAtlas` sprites whose pack file in
/// `objects/<hash>.png` is `4*w x 4*h`. Allocates zero GPU memory and performs
/// zero header reads while HD Art is off or when no 4x object files exist.
pub(crate) struct OverlayHd4x<K, E> {
    objects_dir: PathBuf,
    candidates: Vec<Overlay4xCandidate<K, E>>,
    debug: [u8; 3],
    srgb: std::sync::Arc<SrgbTables>,
    scanned: bool,
    slots: Vec<Packed4xSlot<K, E>>,
    page_size: [u32; 2],
    levels: u32,
    texture: Option<super::batch::BatchTexture>,
    gpu_texture: Option<wgpu::Texture>,
    loader: Option<HdLoader>,
    asked: usize,
    complete: bool,
    active: bool,
    generation: u64,
    entries: crate::util::lookup_hash::LookupMap<K, E>,
}

impl<K: std::hash::Hash + Eq + Clone + Ord, E: Clone> OverlayHd4x<K, E> {
    /// Create a lazy 4x page holder for `candidates` whose hashes exist in
    /// `objects/`. Returns `None` when `objects/` or `candidates` is empty.
    pub fn new(candidates: Vec<Overlay4xCandidate<K, E>>, debug: [u8; 3]) -> Option<Self> {
        if candidates.is_empty() {
            return None;
        }
        let objects_dir = super::hd_art::pack_subdir("objects")?;
        if !objects_dir.is_dir() {
            return None;
        }
        Some(Self {
            objects_dir,
            candidates,
            debug,
            srgb: std::sync::Arc::new(SrgbTables::new()),
            scanned: false,
            slots: Vec::new(),
            page_size: [0, 0],
            levels: 1,
            texture: None,
            gpu_texture: None,
            loader: None,
            asked: 0,
            complete: false,
            active: false,
            generation: 0,
            entries: Default::default(),
        })
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn entry(&self, key: &K) -> Option<&E> {
        if !self.active {
            return None;
        }
        self.entries.get(key)
    }

    pub fn texture(&self) -> Option<&super::batch::BatchTexture> {
        self.texture.as_ref()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Update the 4x page for this frame. When `draws` is false (HD Art off or
    /// zoomed too far out), performs no I/O or GPU work and deactivates entries.
    pub fn bind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &super::batch::BatchRenderer,
        draws: bool,
        mut make_entry: impl FnMut(&E, [u32; 2], [u32; 2], [u32; 2]) -> E,
    ) {
        if !draws {
            if self.active {
                self.active = false;
                self.generation += 1;
            }
            return;
        }
        if !self.scanned {
            self.scanned = true;
            self.init_layout(device, queue, batch);
        }
        if let Some(gpu_tex) = &self.gpu_texture {
            let (mut uploaded, started) = (0, Instant::now());
            while uploaded < UPLOAD_BYTES_PER_FRAME && started.elapsed() < UPLOAD_TIME_PER_FRAME {
                let Some(loaded) = self.loader.as_mut().and_then(HdLoader::take) else {
                    break;
                };
                if let Some(chain) = loaded.rgba {
                    uploaded += chain.len();
                    self.put_chain(queue, gpu_tex, loaded.key as usize, &chain);
                }
            }
            if self.asked < self.slots.len() {
                if super::hd_art::read_at_once() {
                    for index in self.asked..self.slots.len() {
                        let slot = &self.slots[index];
                        let path = self.objects_dir.join(format!("{:016x}.png", slot.hash));
                        let want = slot.size.map(|s| s * 4);
                        if let Some(art) = super::hd_loader::read_picture(&path, want) {
                            let chain =
                                twin_chain_4x(slot.size, &art, self.debug, self.levels, &self.srgb);
                            self.put_chain(queue, gpu_tex, index, &chain);
                        }
                    }
                    self.asked = self.slots.len();
                } else {
                    while self.asked < self.slots.len()
                        && self
                            .loader
                            .as_ref()
                            .is_none_or(|loader| loader.in_flight() < MAX_IN_FLIGHT)
                    {
                        let index = self.asked;
                        let slot = &self.slots[index];
                        let path = self.objects_dir.join(format!("{:016x}.png", slot.hash));
                        let size = slot.size;
                        let want = size.map(|s| s * 4);
                        let (debug, levels) = (self.debug, self.levels);
                        let srgb = std::sync::Arc::clone(&self.srgb);
                        self.loader
                            .get_or_insert_with(|| HdLoader::new("HD 4x object reader"))
                            .request_prepared(
                                index as u64,
                                path,
                                want,
                                Box::new(move |art| {
                                    let art = art?;
                                    Some(twin_chain_4x(size, &art, debug, levels, &srgb))
                                }),
                            );
                        self.asked += 1;
                    }
                }
            }
            if !self.complete
                && self.asked == self.slots.len()
                && self
                    .loader
                    .as_ref()
                    .is_none_or(|loader| loader.in_flight() == 0)
            {
                self.loader = None;
                self.complete = true;
                let page_size = self.page_size;
                self.entries.reserve(self.slots.len());
                for slot in &self.slots {
                    let e = make_entry(&slot.entry, slot.origin, slot.size, page_size);
                    self.entries.insert(slot.key.clone(), e);
                }
                self.slots.clear();
                self.slots.shrink_to_fit();
            }
        }
        if self.complete && !self.active {
            self.active = true;
            self.generation += 1;
        }
    }

    fn init_layout(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &super::batch::BatchRenderer,
    ) {
        const ALIGN: u32 = 16;
        const GAP: u32 = 4;
        let max_native = device.limits().max_texture_dimension_2d / 4;
        let candidates = std::mem::take(&mut self.candidates);
        let mut matched: Vec<Overlay4xCandidate<K, E>> = Vec::new();
        let mut header_cache: std::collections::HashMap<u64, Option<[u32; 2]>> =
            std::collections::HashMap::new();
        for cand in candidates {
            let want = cand.size.map(|s| s * 4);
            let actual = *header_cache.entry(cand.hash).or_insert_with(|| {
                let path = self.objects_dir.join(format!("{:016x}.png", cand.hash));
                super::hd_loader::read_picture_header_size(&path)
            });
            if actual == Some(want)
                && cand.size[0] + GAP <= max_native
                && cand.size[1] + GAP <= max_native
            {
                matched.push(cand);
            }
        }
        if matched.is_empty() {
            return;
        }
        // Sort tallest first for tight shelf packing, breaking ties by hash
        // and key so equal-size (and even identical-hash) sprites pack
        // independently of `LookupMap` iteration order.
        sort_4x_candidates(&mut matched);
        let align_up = |v: u32| v.div_ceil(ALIGN) * ALIGN;
        let total_area: u64 = matched
            .iter()
            .map(|c| u64::from(align_up(c.size[0] + GAP)) * u64::from(align_up(c.size[1] + GAP)))
            .sum();
        let max_w = matched
            .iter()
            .map(|c| align_up(c.size[0] + GAP))
            .max()
            .unwrap_or(ALIGN);
        let target_w = ((total_area as f64).sqrt() * 1.15).ceil() as u32;
        let page_w = align_up(target_w.max(max_w).max(64)).min(max_native / ALIGN * ALIGN);

        let mut x = 0u32;
        let mut y = 0u32;
        let mut row_h = 0u32;
        let mut placed: Vec<(Overlay4xCandidate<K, E>, [u32; 2])> = Vec::with_capacity(matched.len());
        for cand in matched {
            let sw = align_up(cand.size[0] + GAP);
            let sh = align_up(cand.size[1] + GAP);
            if x > 0 && x + sw > page_w {
                y += row_h;
                x = 0;
                row_h = 0;
            }
            if y + sh > max_native {
                log::warn!(
                    "HD art: 4x overlay page reached GPU limit ({}x{}); skipping remaining 4x objects",
                    page_w * 4,
                    max_native * 4
                );
                break;
            }
            placed.push((cand, [x, y]));
            x += sw;
            row_h = row_h.max(sh);
        }
        let page_h = align_up((y + row_h).max(64)).min(max_native / ALIGN * ALIGN);
        if placed.is_empty() || page_w == 0 || page_h == 0 {
            return;
        }
        let mut index_plane = vec![0u8; (page_w * page_h) as usize];
        for (cand, [ox, oy]) in &placed {
            let [w, h] = cand.size;
            for row in 0..h as usize {
                let src = row * w as usize;
                let dst = (*oy as usize + row) * page_w as usize + *ox as usize;
                if src + w as usize <= cand.indices.len()
                    && dst + w as usize <= index_plane.len()
                {
                    index_plane[dst..dst + w as usize]
                        .copy_from_slice(&cand.indices[src..src + w as usize]);
                }
            }
        }
        let tex_w = page_w * 4;
        let tex_h = page_h * 4;
        // Up to 6 levels (4x, 2x, 1x, 0.5x, 0.25x, 0.125x), bounded by alignment (ALIGN*4 = 64 -> 7 levels).
        let levels = 6u32.min(tex_w.min(tex_h).ilog2() + 1);
        let gpu_tex = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("HD art overlay 4x page"),
            size: wgpu::Extent3d {
                width: tex_w,
                height: tex_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = gpu_tex.create_view(&Default::default());
        let index_view =
            super::batch::source_index_texture_on_device(device, queue, &index_plane, page_w, page_h);
        let bind_group = batch.create_twin_binding(device, &view, &index_view, true);
        let batch_tex = super::batch::BatchTexture {
            bind_group,
            view,
            source_indices: index_view,
            width: page_w,
            height: page_h,
            own_cover: true,
            hd: None,
        };
        log::info!(
            "HD art: overlay 4x page {}x{} ({} mip levels), {} sprites",
            tex_w,
            tex_h,
            levels,
            placed.len()
        );
        self.slots = placed
            .into_iter()
            .map(|(cand, origin)| Packed4xSlot {
                key: cand.key,
                entry: cand.entry,
                hash: cand.hash,
                origin,
                size: cand.size,
            })
            .collect();
        self.page_size = [page_w, page_h];
        self.levels = levels;
        self.texture = Some(batch_tex);
        self.gpu_texture = Some(gpu_tex);
    }

    fn put_chain(&self, queue: &wgpu::Queue, texture: &wgpu::Texture, index: usize, chain: &[u8]) {
        let Some(slot) = self.slots.get(index) else {
            return;
        };
        let full = slot.size.map(|s| s * 4);
        let mut start = 0;
        for level in 0..self.levels {
            if slot.origin.iter().any(|at| (at * 4) % (1 << level) != 0) {
                return;
            }
            let [width, height] = level_size(full, level);
            let end = start + (width * height * 4) as usize;
            let Some(texels) = chain.get(start..end).filter(|texels| !texels.is_empty()) else {
                return;
            };
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: level,
                    origin: wgpu::Origin3d {
                        x: (slot.origin[0] * 4) >> level,
                        y: (slot.origin[1] * 4) >> level,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                texels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            start = end;
        }
    }
}

/// Public helper exposing the hash set of files inside `objects/` for
/// [`OverlayAtlas`] 4x candidate filtering without opening any image files.
pub(crate) fn pack_object_names() -> std::collections::HashSet<u64> {
    super::hd_art::pack_subdir("objects")
        .map(|dir| object_names(&dir))
        .unwrap_or_default()
}

/// Sort matched 4x candidates tallest-first, breaking equal-size ties by
/// content hash and key for a deterministic total order independent of map
/// iteration.
fn sort_4x_candidates<K: Ord, E>(matched: &mut [Overlay4xCandidate<K, E>]) {
    matched.sort_by(|a, b| {
        b.size[1]
            .cmp(&a.size[1])
            .then(b.size[0].cmp(&a.size[0]))
            .then(a.hash.cmp(&b.hash))
            .then_with(|| a.key.cmp(&b.key))
    });
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    /// A manifest line names the `.srgba` hash and the sprite's origin; a hash
    /// already there, or twice in one dump, gets no second line.
    #[test]
    fn manifest_lines_name_each_hash_once() {
        let source = |file: &str| SpriteSource {
            file: file.to_owned(),
            frame: 7,
            palette: "isolun.pal".to_owned(),
        };
        let (a, b) = (source("a.shp"), source("b.shp"));
        let row = |source| ManifestRow {
            width: 1,
            height: 1,
            rgba: &[1, 2, 3, 4],
            source,
            category: "rubble",
        };
        let mut out = String::new();
        let added = manifest_lines("", "LUNAR", [row(&a), row(&b)], &mut out);
        assert_eq!(added, 1);
        assert_eq!(
            out,
            "d7b87d53beb41a45\ta.shp\t7\tisolun.pal\trubble\tLUNAR\n"
        );
        let existing = format!("{MANIFEST_HEADER}\n{out}");
        let mut again = String::new();
        assert_eq!(manifest_lines(&existing, "LUNAR", [row(&a)], &mut again), 0);
        assert!(again.is_empty());
    }

    /// A picture that brings its own outline keeps it, whatever the 1x one
    /// covers; every level averages the one before, clear past its edge.
    #[test]
    fn an_object_picture_keeps_its_own_cover() {
        let native = [0u8; 3 * 4];
        let mut art = [[200, 100, 50, 255]; 12].concat();
        art[3] = 0;
        let srgb = SrgbTables::new();
        let chain = twin_chain(&native, [3, 1], Some(&art), true, [255, 0, 255], 3, &srgb);
        assert_eq!(chain.len(), (6 * 2 + 3 + 2) * 4);
        assert_eq!(chain[3], 0);
        assert_eq!(chain[7], 255);
        assert_eq!(chain[12 * 4 + 3], 191);
        assert_eq!(chain[13 * 4 + 3], 255);
        // The last texel of the last level covers one of four texels.
        assert_eq!(chain[16 * 4 + 3], 64);
        let cut = twin_chain(&native, [3, 1], Some(&art), false, [255, 0, 255], 1, &srgb);
        assert!(cut.iter().all(|&byte| byte == 0));
    }

    /// Zoomed out, black and white lines average to half their light, as on
    /// the 1x page, whatever part of them is clear.
    #[test]
    fn the_smaller_levels_average_light() {
        let srgb = SrgbTables::new();
        let line = |x: usize| [[0; 3], [255; 3]][x / 2 % 2];
        let art: Vec<u8> = (0..8 * 4)
            .flat_map(|at| {
                let ([r, g, b], alpha) = (line(at % 8), if at / 8 < 2 { 255 } else { 0 });
                [r, g, b, alpha]
            })
            .collect();
        let chain = twin_chain(&[0; 4 * 2 * 4], [4, 2], Some(&art), true, [0; 3], 3, &srgb);
        let [one, two] = [8 * 4 * 4, (8 * 4 + 4 * 2) * 4];
        assert_eq!(chain[one..one + 8], [0, 0, 0, 255, 255, 255, 255, 255]);
        // Half the light is 188 encoded; half covered, premultiplied, 94.
        assert_eq!(chain[two..two + 4], [94, 94, 94, 128]);
        assert_eq!(chain.len(), two + 2 * 4);
    }

    /// On a twin whose pictures bring their own outline they cut themselves
    /// out by it, also where the 1x page is clear; on any other the 1x page
    /// still cuts them (`BatchRenderer::create_twin_binding`). So do trees,
    /// which a pass of their own draws, and what is drawn behind one later, its
    /// shadow, stays off all of it.
    #[test]
    #[ignore = "requires a GPU adapter"]
    fn gpu_a_twin_cuts_by_its_own_outline_only_where_its_pictures_bring_one() {
        use crate::render::batch::{BatchRenderer, BatchTexture};
        use crate::render::tactical_draw_plan::RenderZPolicy;
        use crate::render::terrain_draw::{
            DestinationEditCommand, TerrainDrawRenderer, TerrainPiece,
        };
        use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, extent, sprite};
        use wgpu::util::DeviceExt;

        const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        const SIDE: u32 = 8;
        let gpu = Gpu::new();
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
        batch.write_camera(&gpu.queue, camera([SIDE; 2]));
        let plane = |side: u32, format, bytes: &[u8]| {
            let descriptor = wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("Twin outline test plane"),
                size: extent([side; 2]),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            };
            let order = wgpu::util::TextureDataOrder::LayerMajor;
            gpu.device
                .create_texture_with_data(&gpu.queue, &descriptor, order, bytes)
                .create_view(&Default::default())
        };
        // All black: the 1x page covers the left half, the art the upper one.
        let indices: Vec<u8> = (0..SIDE * SIDE)
            .map(|at| u8::from(at % SIDE < SIDE / 2))
            .collect();
        let native: Vec<u8> = indices.iter().flat_map(|i| [0, 0, 0, i * 255]).collect();
        let art: Vec<u8> = (0..4 * SIDE * SIDE)
            .flat_map(|at| [0, 0, 0, if at < 2 * SIDE * SIDE { 255 } else { 0 }])
            .collect();
        let indices = plane(SIDE, wgpu::TextureFormat::R8Uint, &indices);
        let color = gpu.target([SIDE; 2], FORMAT);
        let depth = gpu.target([SIDE; 2], wgpu::TextureFormat::Depth32Float);
        let views = [&color, &depth].map(|target| target.create_view(&Default::default()));
        let mut trees = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, FORMAT, &batch);
        trees.prepare(&gpu.device, &color, &views[1], batch.camera_uniform());
        let instances = [-8.0, -2.0].map(|z| sprite([0.0; 2], [SIDE as f32; 2], z));
        let buffer = gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Twin outline test instances"),
                contents: bytemuck::cast_slice(&instances),
                usage: wgpu::BufferUsages::VERTEX,
            });
        for (own, tree) in [(false, false), (true, false), (false, true), (true, true)] {
            let srgb = SrgbTables::new();
            let twin = twin_chain(&native, [SIDE; 2], Some(&art), own, [0; 3], 1, &srgb);
            let picture = plane(2 * SIDE, wgpu::TextureFormat::Rgba8Unorm, &twin);
            let page = BatchTexture {
                bind_group: batch.create_twin_binding(&gpu.device, &picture, &indices, own),
                view: picture.clone(),
                source_indices: indices.clone(),
                width: SIDE,
                height: SIDE,
                own_cover: own,
                hd: None,
            };
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let white = wgpu::LoadOp::Clear(wgpu::Color::WHITE);
            clear(&mut encoder, &views[0], &views[1], 65535, white);
            if tree {
                let piece = |index, piece| DestinationEditCommand {
                    index,
                    piece,
                    render_z: RenderZPolicy::ReadWrite,
                    atlas_slot: 0,
                };
                let commands = [piece(0, TerrainPiece::Body), piece(1, TerrainPiece::Shadow)];
                trees.draw_span(
                    &mut encoder,
                    &views[0],
                    &views[1],
                    &batch,
                    |_| Some(&page),
                    &buffer,
                    &instances,
                    commands,
                    [0, 0, SIDE, SIDE],
                );
            } else {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Twin outline test"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &views[0],
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &views[1],
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let shape = batch.default_zshape_bind_group();
                batch.draw_zsprite_range(&mut pass, &page, shape, &buffer, 0, 1, true);
            }
            let reads = [gpu.read(&mut encoder, &color)];
            let pixels = gpu.finish(encoder, &reads, [SIDE; 2]).remove(0);
            for (at, pixel) in pixels.chunks_exact(4).enumerate() {
                let (x, y) = (at as u32 % SIDE, at as u32 / SIDE);
                let drawn = if own { y } else { x } < SIDE / 2;
                let expected = if drawn { 0 } else { 255 };
                let what = format!("own outline {own}, tree {tree}, pixel {x},{y}");
                assert_eq!(pixel[..3], [expected; 3], "{what}");
            }
        }
    }

    /// A tile without art doubles into its twin with its own coverage; with
    /// art, the art's colour shows where the tile covers, and nowhere else.
    #[test]
    fn twin_pictures_keep_the_1x_coverage() {
        let native = [10, 20, 30, 255, 0, 0, 0, 0];
        let doubled = compose_rgba_twin(&native, [2, 1], None, [255, 0, 255]);
        assert_eq!(&doubled[..4], &[10, 20, 30, 255]);
        assert_eq!(&doubled[2 * 4..3 * 4], &[0; 4]);
        let art = [[90, 80, 70, 255]; 8].concat();
        let with_art = compose_rgba_twin(&native, [2, 1], Some(&art), [255, 0, 255]);
        if !crate::render::hd_switch::env_override().is_some_and(|(_, debug)| debug) {
            assert_eq!(&with_art[4..8], &[90, 80, 70, 255]);
        }
        assert_eq!(&with_art[3 * 4..4 * 4], &[0; 4]);
    }

    #[test]
    fn black_shadow_stencil_gains_smooth_2x_cover_without_pack_art() {
        // 4x4 diagonal shadow stencil (black RGB, 0/255 alpha).
        let mut native = vec![0u8; 4 * 4 * 4];
        for y in 0..4usize {
            for x in 0..4usize {
                if x >= y {
                    native[(y * 4 + x) * 4 + 3] = 255;
                }
            }
        }
        assert!(is_shadow_stencil(&native));
        let srgb = SrgbTables::new();
        let chain = twin_chain(&native, [4, 4], None, true, [0; 3], 2, &srgb);
        // Level 0 is 8x8 RGBA; smooth_cover produces intermediate alpha along the diagonal.
        let level0 = &chain[..8 * 8 * 4];
        let has_smooth = level0
            .chunks_exact(4)
            .any(|px| px[3] > 0 && px[3] < 255 && px[0] == 0 && px[1] == 0 && px[2] == 0);
        assert!(has_smooth, "expected smooth intermediate alpha on shadow diagonal");
    }

    #[test]
    fn twin_chain_4x_builds_linear_mip_levels() {
        let srgb = SrgbTables::new();
        let art = [[200, 100, 50, 255]; 8 * 4].concat(); // 4x of 2x1
        let chain = twin_chain_4x([2, 1], &art, [0; 3], 3, &srgb);
        // Level 0: 8x4 (32 px), Level 1: 4x2 (8 px), Level 2: 2x1 (2 px)
        assert_eq!(chain.len(), (32 + 8 + 2) * 4);
        assert_eq!(&chain[..4], &[200, 100, 50, 255]);
        assert_eq!(&chain[32 * 4..32 * 4 + 4], &[200, 100, 50, 255]);
    }

    #[test]
    fn tile_twin_4x_keeps_1x_cutout_and_handles_mixed_scales() {
        let srgb = SrgbTables::new();
        // 2x1 native tile: left pixel opaque, right pixel transparent.
        let native = [10, 20, 30, 255, 0, 0, 0, 0];
        // 4x art (8x4) on a 4x twin keeps 4x RGB on left 4x4 and transparent on right 4x4.
        let art4 = [[180, 120, 60, 255]; 8 * 4].concat();
        let chain4 =
            twin_chain_scaled(&native, [2, 1], Some((&art4, 4)), 4, false, [0; 3], 3, &srgb);
        assert_eq!(chain4.len(), (32 + 8 + 2) * 4);
        if !crate::render::hd_switch::env_override().is_some_and(|(_, debug)| debug) {
            assert_eq!(&chain4[0..4], &[180, 120, 60, 255]);
        }
        assert_eq!(&chain4[4 * 4..5 * 4], &[0, 0, 0, 0]);
        // 2x art (4x2) mixed into a 4x twin doubles 2x2 cleanly inside opaque 1x cutout.
        let art2 = [[80, 160, 240, 255]; 4 * 2].concat();
        let chain_mix =
            twin_chain_scaled(&native, [2, 1], Some((&art2, 2)), 4, false, [0; 3], 3, &srgb);
        if !crate::render::hd_switch::env_override().is_some_and(|(_, debug)| debug) {
            assert_eq!(&chain_mix[0..4], &[80, 160, 240, 255]);
        }
        assert_eq!(&chain_mix[4 * 4..5 * 4], &[0, 0, 0, 0]);
        // 4x art downsampled onto a 2x twin (GPU limit fallback) keeps crisp 2x instead of 1x.
        let chain_down =
            twin_chain_scaled(&native, [2, 1], Some((&art4, 4)), 2, false, [0; 3], 2, &srgb);
        assert_eq!(chain_down.len(), (8 + 2) * 4);
        if !crate::render::hd_switch::env_override().is_some_and(|(_, debug)| debug) {
            assert_eq!(&chain_down[0..4], &[180, 120, 60, 255]);
        }
        assert_eq!(&chain_down[2 * 4..3 * 4], &[0, 0, 0, 0]);
    }

    #[test]
    fn overlay_4x_candidates_sort_deterministically_for_equal_sizes() {
        let make = |id: u8, size: [u32; 2], hash: u64| Overlay4xCandidate {
            key: id,
            entry: id,
            hash,
            size,
            indices: Vec::new(),
        };
        let items = || {
            vec![
                make(1, [60, 30], 0x30),
                make(5, [60, 30], 0x10),
                make(2, [60, 30], 0x10),
                make(3, [60, 30], 0x20),
                make(4, [40, 50], 0x99),
            ]
        };
        let mut forward = items();
        let mut reversed = items();
        reversed.reverse();
        sort_4x_candidates(&mut forward);
        sort_4x_candidates(&mut reversed);
        let order = |v: &[Overlay4xCandidate<u8, u8>]| v.iter().map(|c| c.key).collect::<Vec<_>>();
        assert_eq!(order(&forward), vec![4, 2, 5, 3, 1]);
        assert_eq!(order(&reversed), order(&forward));
    }
}
