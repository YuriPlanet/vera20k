//! VERA's HD art terrain: 2x upscaled theater tiles, overlays, smudges and
//! terrain objects, sampled by the tile and overlay blitters while the camera
//! is at zoom 1 or in (`hd_art::HD_MIN_ZOOM`).
//!
//! VERA-only presentation extension, part of HD art (`[VERA] HdArt=`,
//! `render::hd_switch`, off by default), experimental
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
//! `VERA20K_HD_DUMP_TERRAIN=<folder>` writes `<hash>.rgba` (u16 width,
//! u16 height, RGBA) for every tile of the loaded theater the pack lacks, for
//! an offline upscaler.

use std::path::PathBuf;

use super::hd_art::{
    TwinSwap, compose_rgba_twin, create_twin_texture, with_half_level, write_twin,
    write_twin_levels,
};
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
/// stretch a frame (the readers already composed them, `put_prepared`).
const UPLOAD_TIME_PER_FRAME: Duration = Duration::from_millis(3);

/// FNV-1a 64 of a tile: width and height (u16 little-endian), then its RGBA.
pub fn tile_hash(width: u32, height: u32, rgba: &[u8]) -> u64 {
    super::hd_art::frame_hash(width, height, rgba)
}

/// The pack's terrain folder (`hd_art::pack_dir`).
fn pack_dir() -> Option<PathBuf> {
    super::hd_art::pack_subdir("terrain")
}

/// Whether a 2x terrain/overlay HD twin (`RgbaTwin`) can be created and bound
/// on `device`: requires an installed HD pack with a `terrain/` folder and a
/// non-WebGL2 device (`hd_art::twins_on` is always false on WebGL2 fallback).
pub fn twin_available(device: &wgpu::Device) -> bool {
    !super::gpu::webgl_fallback(device)
        && super::hd_art::pack_available()
        && pack_dir().is_some_and(|dir| dir.is_dir())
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
    let pack = pack_dir();
    let _ = std::fs::create_dir_all(&dump);
    let mut written = 0;
    for (width, height, rgba) in pictures {
        if width == 0 || height == 0 || rgba.len() != (width * height * 4) as usize {
            continue;
        }
        let name = format!("{:016x}", tile_hash(width, height, rgba));
        if pack.as_ref().is_some_and(|pack| {
            super::hd_loader::resolve(&pack.join(format!("{name}.png"))).is_some()
        }) {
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
    /// None without the pack's terrain folder.
    pub fn new(
        label: &'static str,
        rgba: Vec<u8>,
        size: [u32; 2],
        pictures: Vec<([u32; 2], [u32; 2])>,
        debug: [u8; 3],
    ) -> Option<Self> {
        let dir = pack_dir().filter(|dir| dir.is_dir())?;
        (rgba.len() == (size[0] * size[1] * 4) as usize).then_some(Self {
            dir,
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

    /// Where picture `index`'s art is in the pack, its size there, and the
    /// picture's own 1x RGBA.
    fn art_path(&self, index: usize) -> (PathBuf, [u32; 2], Vec<u8>) {
        let (origin, size) = self.pictures[index];
        let native = self.picture(origin, size);
        let hash = tile_hash(size[0], size[1], &native);
        (
            self.dir.join(format!("{hash:016x}.png")),
            size.map(|v| v * 2),
            native,
        )
    }

    /// Put picture `index`'s twin texels, composed and with their level 1 on
    /// a reader (`compose_rgba_twin`, `with_half_level`), on the twin.
    fn put_prepared(
        &self,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        index: usize,
        levels: &[u8],
    ) {
        let Some(&(origin, size)) = self.pictures.get(index) else {
            return;
        };
        write_twin_levels(
            queue,
            texture,
            origin.map(|v| v * 2),
            size.map(|v| v * 2),
            levels,
        );
    }

    /// Put `art`, the pack's picture of picture `index`, on the twin; with
    /// None, its 1x pixels doubled.
    fn put_art(
        &self,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        index: usize,
        art: Option<&[u8]>,
    ) {
        let Some(&(origin, size)) = self.pictures.get(index) else {
            return;
        };
        let native = self.picture(origin, size);
        let texels = compose_rgba_twin(&native, size, art, self.debug);
        write_twin(
            queue,
            texture,
            origin.map(|v| v * 2),
            size.map(|v| v * 2),
            &texels,
        );
    }

    /// A number that changes whenever the twin's texels change under its
    /// binding. The page binds the twin only once every picture is on it
    /// ([`Self::bind`]), so until then nothing drawn changes: 0.
    pub fn generation(&self) -> u64 {
        if self.complete { self.generation } else { 0 }
    }

    /// Put the twin's binding (`make` makes it from the twin's view) in
    /// `slot` when `on`, making the twin first and reading more of its art;
    /// otherwise the 1x binding back.
    pub fn bind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: &mut wgpu::BindGroup,
        on: bool,
        make: impl FnOnce(&wgpu::TextureView) -> wgpu::BindGroup,
    ) {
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
                let texture = create_twin_texture(device, self.label, size);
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
                    Some(levels) => {
                        uploaded += levels.len();
                        self.put_prepared(queue, texture, loaded.key as usize, &levels);
                    }
                    None => self.put_art(queue, texture, loaded.key as usize, None),
                }
                self.generation += 1;
            }
            if on && self.asked < self.pictures.len() {
                if super::hd_art::read_at_once() {
                    for index in self.asked..self.pictures.len() {
                        let (path, size, _) = self.art_path(index);
                        let art = super::hd_loader::read_picture(&path, size);
                        self.put_art(queue, texture, index, art.as_deref());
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
                        let (path, size, native) = self.art_path(index);
                        let (native_size, debug) = (self.pictures[index].1, self.debug);
                        self.loader
                            .get_or_insert_with(|| HdLoader::new("HD terrain reader"))
                            .request_prepared(
                                index as u64,
                                path,
                                size,
                                Box::new(move |art| {
                                    with_half_level(
                                        compose_rgba_twin(&native, native_size, Some(&art), debug),
                                        size,
                                    )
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
