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
use super::hd_art::{TwinSwap, compose_rgba_twin};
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

/// A picture's twin texels, premultiplied, level after level: `art` (2x), by
/// its own alpha when `own`, else by the 1x picture's (`compose_rgba_twin`).
/// Each level averages the one before, a missing row or column as clear: the
/// 1x one plainly, the smaller ones as light ([`average_light`]).
fn twin_chain(
    native: &[u8],
    size: [u32; 2],
    art: Option<&[u8]>,
    own: bool,
    debug: [u8; 3],
    levels: u32,
    srgb: &SrgbTables,
) -> Vec<u8> {
    let full = size.map(|side| side * 2);
    let mut chain = match art.filter(|art| own && art.len() == (full[0] * full[1] * 4) as usize) {
        Some(art) => art
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, alpha]| {
                let lit = |c: u8| ((u32::from(c) * u32::from(alpha) + 127) / 255) as u8;
                let [r, g, b] = super::hd_art::debug_tint([r, g, b], debug).map(lit);
                [r, g, b, alpha]
            })
            .collect(),
        None => compose_rgba_twin(native, size, art, debug),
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
                chain.extend(if level == 1 {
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

    /// Where picture `index`'s art is in the pack, its size there, the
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
            size.map(|v| v * 2),
            native,
            object && self.own_cover,
        )
    }

    /// Put `chain`, picture `index`'s texels (`twin_chain`), on the twin.
    fn put_chain(&self, queue: &wgpu::Queue, texture: &wgpu::Texture, index: usize, chain: &[u8]) {
        let Some(&(origin, size)) = self.pictures.get(index) else {
            return;
        };
        let mut start = 0;
        for level in 0..self.levels {
            // Shadow stencils stand closer than the deeper levels' texels
            // (`atlas_mips::AtlasLayoutOptions::needs_mips`): they read the
            // first two only (`cover_texel` in `sprite_source.wgsl`).
            if origin.iter().any(|at| (at * 2) % (1 << level) != 0) {
                return;
            }
            let [width, height] = level_size(size.map(|side| side * 2), level);
            let end = start + (width * height * 4) as usize;
            let Some(texels) = chain.get(start..end).filter(|texels| !texels.is_empty()) else {
                return;
            };
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: level,
                    origin: wgpu::Origin3d {
                        x: (origin[0] * 2) >> level,
                        y: (origin[1] * 2) >> level,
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
            let size = self.size.map(|side| side * 2);
            let max = device.limits().max_texture_dimension_2d;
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
                    "HD art: {} twin {}x{}, {} pictures",
                    self.label,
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
                        let chain = twin_chain(&native, size, None, false, debug, levels, srgb);
                        self.put_chain(queue, texture, index, &chain);
                    }
                }
                self.generation += 1;
            }
            if on && self.asked < self.pictures.len() {
                if super::hd_art::read_at_once() {
                    for index in self.asked..self.pictures.len() {
                        let (path, size, native, own) = self.art_path(index);
                        let art = super::hd_loader::read_picture(&path, size);
                        let size = self.pictures[index].1;
                        let (debug, levels, srgb) = (self.debug, self.levels, &self.srgb);
                        let art = art.as_deref();
                        let chain = twin_chain(&native, size, art, own, debug, levels, srgb);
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
                        let (native_size, debug, levels) =
                            (self.pictures[index].1, self.debug, self.levels);
                        let srgb = std::sync::Arc::clone(&self.srgb);
                        self.loader
                            .get_or_insert_with(|| HdLoader::new("HD terrain reader"))
                            .request_prepared(
                                index as u64,
                                path,
                                size,
                                Box::new(move |art| {
                                    let art = art?;
                                    Some(twin_chain(
                                        &native,
                                        native_size,
                                        Some(&art),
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
}
