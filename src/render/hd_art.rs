//! VERA's HD art: 2x upscaled SHP frames, theater tiles and overlays,
//! sampled by the ordinary world blitters while the camera is at zoom 1 or in.
//!
//! VERA-only presentation extension (HD art, `[VERA] HdArtWithPack=`,
//! `render::hd_switch`, on by default), experimental
//! (`docs/en/zoom-one-pass.md`, phase 2). The battlefield draws once, at the
//! window's resolution, through a camera whose zoom may be above 1; while it
//! is at 1 or above ([`HD_MIN_ZOOM`]) and HD art is on ([`bind_hd_twins`]),
//! the atlases bind HD twins of their pages in place of the 1x ones, and the
//! same instances read them: SHP frames from [`ShpHd`]'s pages (`sprite_source.wgsl`
//! `shp_hd_color`), tiles and overlays from their atlases' twins
//! (`render::hd_terrain::RgbaTwin`). Palette row, light and Z stay the 1x
//! pixel's; the colour comes from the art, and an SHP frame's outline is its 1x
//! one drawn smooth (`render::hd_outline`). Nothing reaches `sim/`, a save, a
//! replay or the network.
//!
//! The art lives in a pack folder (`hd_art/pack` beside the executable, or
//! `VERA20K_HD_ART_PACK`): `<hash>.png` per frame, 2x the frame's stored
//! rectangle, RGB in the pack's `reference.pal` and alpha for coverage. The
//! hash ([`frame_hash`]) is the FNV-1a of the frame's size and palette
//! indices, so a frame finds its art whichever type, theater or mod draws it.
//! A picture is right only for the palette it was made in: frames the game draws
//! in another than the units' (explosions and smoke in ANIM.PAL) have theirs in
//! a folder of the pack's `palettes`, with that palette for `reference.pal`
//! ([`Reference`]).
//! `VERA20K_HD_DUMP=<folder>` writes `<hash>.idx` (u16 width, u16 height,
//! indices) for every SHP frame the pack lacks, in the folders its picture
//! would go in, for the offline upscaler (`hd_art/tools`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use super::batch::{BatchRenderer, BatchTexture};
use super::hd_loader::HdLoader;
use super::hd_outline::{compose, pack_shadow};
use super::hd_shelves::Shelves;
use super::overlay_atlas::OverlayAtlas;
use super::sprite_atlas::{ShpSpriteEntry, ShpSpriteKey, SpriteAtlas};
use super::tile_atlas::TileAtlas;
use crate::util::time::Instant;

/// Native pixels per side of an SHP HD page at most; its twin is twice that.
const SHP_PAGE: u32 = 2048;

/// SHP HD pages at most, of 2x frames with colours, 2x shadows, and 4x frames
/// with colours: 2x colour pages hold 2048 1x px/side (80 MiB at 4096x4096),
/// shadows hold covers alone (16 MiB), and 4x colour pages hold 1024 1x px/side
/// (80 MiB at 4096x4096, created lazily only when 4x art is present).
const MAX_SHP_PAGES: [usize; 3] = [5, 5, 4];

/// How long frames that found no room draw 1x before they are tried again, in
/// milliseconds.
const RETRY_MS: u64 = 5_000;

/// Pictures asked of the pack readers (`render::hd_loader`) and not yet
/// back: a screen of new frames waits here instead of queueing every frame
/// of every building.
const MAX_IN_FLIGHT: usize = 256;

/// RGBA bytes of finished pictures put on the HD pages in one frame, so a
/// burst of arrivals spreads over a few frames.
const UPLOAD_BYTES_PER_FRAME: usize = 32 << 20;

/// Frames asked for that one frame looks at, at most; the rest are asked for
/// again by the next frame's draws.
const KEYS_PER_FRAME: usize = 512;

/// How many frames of an animation past the one drawn are read before they are
/// drawn: an explosion shows each of its frames for one or two of the screen's,
/// and a picture asked for only then would come too late.
const FRAMES_AHEAD: u16 = 64;

/// Frames read ahead that one frame looks at, at most.
const AHEAD_PER_FRAME: usize = 12;

/// None is read ahead while the readers have this many pictures to read, so
/// one drawn now does not wait behind them for long.
const AHEAD_IN_FLIGHT: usize = 16;

/// How far a frame's palette may be from a pack folder's `reference.pal`, as the
/// mean distance between their entries, for its pictures to suit the frame:
/// the snow units' palette is 32 from the other theaters', the ground's palettes
/// 49 and more from each other, ANIM.PAL 171 from the units'.
const NEAR_PALETTE: f32 = 40.0;

/// FNV-1a 64 of a frame: width and height (u16 little-endian), then its
/// palette indices row by row.
pub fn frame_hash(width: u32, height: u32, indices: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for byte in (width as u16)
        .to_le_bytes()
        .into_iter()
        .chain((height as u16).to_le_bytes())
    {
        eat(byte);
    }
    for &byte in indices {
        eat(byte);
    }
    hash
}

/// The pack folder: `VERA20K_HD_ART_PACK`, else the selected mod's
/// `hd_art/pack` (`Mods/<mod>/hd_art/pack`, docs/en/hd-art.md): an HD pack
/// installs like any mod. None without either.
pub fn pack_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("VERA20K_HD_ART_PACK") {
        return Some(PathBuf::from(dir));
    }
    crate::map::source::mod_dir()
        .map(|mod_dir| mod_dir.join("hd_art").join("pack"))
        .filter(|dir| dir.is_dir())
}

static PACK_AVAILABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Look for the pack again: once a start has chosen its mod
/// (`app::initialize`), and in tests.
pub fn refresh_pack_available() {
    let found = pack_dir().is_some_and(|dir| dir.is_dir());
    PACK_AVAILABLE.store(found, std::sync::atomic::Ordering::Relaxed);
}

/// Whether this start has an HD art pack ([`refresh_pack_available`]):
/// HD art can be on only with one.
pub fn pack_available() -> bool {
    PACK_AVAILABLE.load(std::sync::atomic::Ordering::Relaxed)
}

/// A folder of the pack (`terrain`, `sidebar`).
pub fn pack_subdir(name: &str) -> Option<PathBuf> {
    Some(pack_dir()?.join(name))
}

const MAX_REFERENCE_PALETTE_BYTES: u64 = 64 * 1024;

fn load_reference_palette(dir: &Path) -> Option<Vec<u8>> {
    let bytes = crate::util::content_crypt::read_bounded(
        &dir.join("reference.pal"),
        MAX_REFERENCE_PALETTE_BYTES,
    )
    .ok()?;
    if bytes.len() < 768 {
        return None;
    }
    // 6-bit VGA entries, as the game's PAL files.
    let mut rgba = Vec::with_capacity(1024);
    for entry in bytes[..768].chunks_exact(3) {
        for &c in entry {
            rgba.push(((u32::from(c) * 255) / 63).min(255) as u8);
        }
        rgba.push(255);
    }
    Some(rgba)
}

/// The PAL file of an RGBA palette ([`load_reference_palette`] the other way).
fn palette_file(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4)
        .flat_map(|entry| &entry[..3])
        .map(|&c| (u32::from(c) * 63).div_ceil(255) as u8)
        .collect()
}

/// `VERA20K_HD_ART=debug` (`hd_switch::env_override`): HD texels are tinted
/// as they are put on their twins, `colour` at 35%.
pub fn debug_tint(rgb: [u8; 3], colour: [u8; 3]) -> [u8; 3] {
    if !super::hd_switch::env_override().is_some_and(|(_, debug)| debug) {
        return rgb;
    }
    std::array::from_fn(|c| ((u32::from(rgb[c]) * 65 + u32::from(colour[c]) * 35) / 100) as u8)
}

/// The colour the HD art of an indexed SHP frame tints with in debug.
pub const SHP_DEBUG: [u8; 3] = [0, 255, 0];

/// Whether this frame's world reads HD twins: HD art is on and the camera
/// is at its own scale or zoomed in ([`HD_MIN_ZOOM`]). Not on the WebGL2
/// fallback.
pub fn twins_on(device: &wgpu::Device, camera_zoom: f32, hd_art_on: bool) -> bool {
    camera_zoom >= HD_MIN_ZOOM - ZOOM_SLACK && hd_art_on && !super::gpu::webgl_fallback(device)
}

/// How far under [`HD_MIN_ZOOM`] the camera may be and still count as at it:
/// the wheel multiplies its zoom by `exp2(±0.25)` a notch, so notches in and
/// as many out come back a rounding error short of 1.
const ZOOM_SLACK: f32 = 1e-4;

/// The least camera zoom HD art draws at: 1, so the middle button's reset
/// (`input::camera::middle_press_resets_view_distance`) keeps it. At 1 a
/// twin's level 1 (its art averaged to 1x) is what the camera samples;
/// zoomed out, the twins' two levels would shimmer, and the 1x art draws.
pub const HD_MIN_ZOOM: f32 = 1.0;

/// VERA-only, experimental (`docs/en/zoom-one-pass.md`): the frame's one HD art
/// hook, called once per frame before the world's instances are built and
/// drawn (and after the unit atlas uploads). While the camera is at zoom 1
/// or in (`camera_zoom`, the world camera's zoom, [`twins_on`]) with HD art
/// on (`hd_art_on`, `app::state::hd_art_on`), the SHP atlas hands out its HD
/// page entries ([`SpriteAtlas::bind_hd_art`]) and the tile, overlay and bridge atlases bind
/// their twins ([`TileAtlas::bind_hd_twin`], [`OverlayAtlas::bind_hd_twin`]); each
/// reads a few more pack files a frame until it has them all. Otherwise
/// every page has its 1x binding back. A twin with the pack's `objects`
/// pictures, and the pack's ground, go on zoomed out
/// (`hd_terrain::FAR_MIN_ZOOM`). Voxels need no call: their HD pages
/// are bound beside the 1x ones and read by the camera's zoom
/// (`sprite_voxel_shader.wgsl` `voxel_byte_at`).
#[allow(clippy::too_many_arguments)]
pub fn bind_hd_twins(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    sprites: Option<&mut SpriteAtlas>,
    tiles: Option<&mut TileAtlas>,
    overlays: Option<&mut OverlayAtlas>,
    bridges: Option<&mut super::bridge_atlas::BridgeAtlas>,
    camera_zoom: f32,
    hd_art_on: bool,
) {
    let on = twins_on(device, camera_zoom, hd_art_on);
    batch.set_hd_edges(queue, on);
    let far = hd_art_on
        && camera_zoom > super::hd_terrain::FAR_MIN_ZOOM
        && !super::gpu::webgl_fallback(device);
    if let Some(sprites) = sprites {
        sprites.bind_hd_art(device, queue, batch, on);
    }
    if let Some(tiles) = tiles {
        tiles.bind_hd_twin(device, queue, batch, on);
        tiles.update_ground(device, queue, batch, far);
    }
    if let Some(overlays) = overlays {
        overlays.bind_hd_twin(device, queue, batch, on, far);
    }
    if let Some(bridges) = bridges {
        bridges.bind_hd_twin(device, queue, batch, on, far);
    }
}

/// Whether pack pictures are read at once on the render thread instead of
/// by the readers: a capture (`hd_switch::capture_zoom`) shows one frame, so
/// it reads all it needs before drawing it.
pub fn read_at_once() -> bool {
    super::hd_switch::capture_zoom().is_some()
}

/// The twin texels of an RGBA picture: `native` (`size`, encoded RGBA whose
/// alpha is its coverage) at twice its size, each 2x texel with its 1x
/// pixel's coverage and the colour of `art` (twice `size`, encoded RGBA) where
/// the art covers it, else the 1x colour, tinted with `debug` in debug
/// (`debug_tint`); premultiplied.
/// Build one tile's `target_scale`x premultiplied RGBA from its 1x `native`
/// pixels and optional `art` (at `art_scale`x, where `target_scale` and
/// `art_scale` are 2 or 4). The 1x alpha cutout is always preserved: opaque 1x
/// pixels take `art` RGB (tinted by `debug`), downsampling 2x2 when a 4x file
/// feeds a 2x twin or doubling 2x2 when a 2x file feeds a 4x twin; missing
/// art repeats the 1x pixel.
pub fn compose_rgba_twin_scaled(
    native: &[u8],
    [width, height]: [u32; 2],
    art: Option<(&[u8], u32)>,
    target_scale: u32,
    debug: [u8; 3],
) -> Vec<u8> {
    let s = target_scale as usize;
    let (wt, ht) = (s * width as usize, s * height as usize);
    let mut texels = vec![0u8; wt * ht * 4];
    if s == 0 || native.len() != width as usize * height as usize * 4 {
        return texels;
    }
    let art = art.and_then(|(bytes, art_scale)| {
        let a = art_scale as usize;
        (a > 0 && bytes.len() == (a * width as usize) * (a * height as usize) * 4)
            .then_some((bytes, a))
    });
    for y in 0..ht {
        for x in 0..wt {
            let from = ((y / s) * width as usize + x / s) * 4;
            let alpha = native[from + 3];
            if alpha == 0 {
                continue;
            }
            let at = (y * wt + x) * 4;
            let rgb = match art {
                Some((bytes, a)) if a == s => {
                    let src = (y * wt + x) * 4;
                    if bytes[src + 3] >= 128 {
                        debug_tint([bytes[src], bytes[src + 1], bytes[src + 2]], debug)
                    } else {
                        [native[from], native[from + 1], native[from + 2]]
                    }
                }
                Some((bytes, a)) if a < s && s % a == 0 => {
                    let step = s / a;
                    let aw = a * width as usize;
                    let src = ((y / step) * aw + x / step) * 4;
                    if bytes[src + 3] >= 128 {
                        debug_tint([bytes[src], bytes[src + 1], bytes[src + 2]], debug)
                    } else {
                        [native[from], native[from + 1], native[from + 2]]
                    }
                }
                Some((bytes, a)) if a > s && a % s == 0 => {
                    let ratio = a / s;
                    let aw = a * width as usize;
                    let mut sum = [0u32; 3];
                    let mut covered = 0u32;
                    for dy in 0..ratio {
                        for dx in 0..ratio {
                            let src = ((y * ratio + dy) * aw + (x * ratio + dx)) * 4;
                            if bytes[src + 3] >= 128 {
                                for c in 0..3 {
                                    sum[c] += u32::from(bytes[src + c]);
                                }
                                covered += 1;
                            }
                        }
                    }
                    if covered > 0 {
                        let avg = [0, 1, 2].map(|c| ((sum[c] + covered / 2) / covered) as u8);
                        debug_tint(avg, debug)
                    } else {
                        [native[from], native[from + 1], native[from + 2]]
                    }
                }
                _ => [native[from], native[from + 1], native[from + 2]],
            };
            for c in 0..3 {
                texels[at + c] = ((u32::from(rgb[c]) * u32::from(alpha) + 127) / 255) as u8;
            }
            texels[at + 3] = alpha;
        }
    }
    texels
}

pub fn compose_rgba_twin(
    native: &[u8],
    size: [u32; 2],
    art: Option<&[u8]>,
    debug: [u8; 3],
) -> Vec<u8> {
    compose_rgba_twin_scaled(native, size, art.map(|bytes| (bytes, 2)), 2, debug)
}

/// VERA-only, experimental (`docs/en/zoom-one-pass.md`): a page's 1x bind group
/// while its HD binding stands in for it, to put back.
#[derive(Default)]
pub struct TwinSwap {
    low: Option<wgpu::BindGroup>,
}

impl TwinSwap {
    /// Put `hd` in `slot`, keeping the 1x binding, when `on` and there is an
    /// HD binding; otherwise the 1x binding back.
    pub fn set(&mut self, slot: &mut wgpu::BindGroup, hd: Option<&wgpu::BindGroup>, on: bool) {
        match hd.filter(|_| on) {
            Some(hd) => {
                let low = std::mem::replace(slot, hd.clone());
                self.low.get_or_insert(low);
            }
            None => {
                if let Some(low) = self.low.take() {
                    *slot = low;
                }
            }
        }
    }
}

/// One SHP HD page: its two planes, of twice its size, which a page among the
/// atlas's `pages` binds (`BatchRenderer::create_shp_hd_binding`).
struct ShpHdPage {
    atlas_page: usize,
    /// The palette indices; None on a page of shadows, whose index is 1.
    indices: Option<wgpu::TextureView>,
    /// The colours with their cover, or a shadow's cover alone.
    twin: wgpu::TextureView,
}

/// The HD pages of one kind of frame.
struct ShpHdPages {
    shelves: Shelves,
    pages: Vec<ShpHdPage>,
    /// What lies in each slot of the shelves, by its number: the frame
    /// ([`ShpHd::frame_id`]), and the keys that draw it.
    held: HashMap<usize, (u64, Vec<ShpSpriteKey>)>,
}

/// The kinds of HD pages.
const COLOURS: usize = 0;
const SHADOWS: usize = 1;
const COLOURS_4X: usize = 2;

/// A frame's place on the HD pages.
#[derive(Clone, Copy)]
struct Spot {
    kind: usize,
    /// Its page among the kind's, and its 1x origin there.
    page: usize,
    origin: [u32; 2],
    slot: usize,
}

/// The pictures a pack has for frames drawn in one palette: the pack folder's own
/// are for the unit palettes, those in each folder of its `palettes` for the
/// palette beside them. A picture goes on its HD page as it differs from the
/// reference palette's colour at each texel's index (`hd_outline::compose`), so
/// the frame's own palette (a theater's, a house's) comes through; a picture
/// made in a palette unlike the frame's is specks of any colour.
struct Reference {
    dir: PathBuf,
    /// `reference.pal`, as RGBA.
    palette: std::sync::Arc<Vec<u8>>,
}

impl Reference {
    fn open(dir: PathBuf) -> Option<Self> {
        let palette = std::sync::Arc::new(load_reference_palette(&dir)?);
        Some(Self { dir, palette })
    }

    /// The pack `dir`'s own, then those of its `palettes`, by name.
    fn all_of(dir: &Path) -> Option<Vec<Self>> {
        let mut references = vec![Self::open(dir.to_path_buf())?];
        let mut folders: Vec<PathBuf> = std::fs::read_dir(dir.join(PALETTES))
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        folders.sort();
        references.extend(folders.into_iter().filter_map(Self::open));
        Some(references)
    }

    /// Which of `references` has the pictures for frames drawn in the palette
    /// `row` (RGBA): the closest one, None when none is near.
    fn for_row(references: &[Self], row: &[u8]) -> Option<usize> {
        references
            .iter()
            .map(|reference| palette_distance(&reference.palette, row))
            .enumerate()
            .filter(|(_, far)| *far < NEAR_PALETTE)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(at, _)| at)
    }
}

/// The folder of a pack, and of a dump, whose folders each hold the pictures of
/// one palette.
const PALETTES: &str = "palettes";

/// The colours of an RGBA palette, without the clear entry and the owner's,
/// which differ by house.
fn shared_colours(palette: &[u8]) -> Vec<[u8; 3]> {
    palette
        .chunks_exact(4)
        .enumerate()
        .filter(|(at, _)| *at != 0 && !super::hd_outline::HOUSE.contains(&(*at as u8)))
        .map(|(_, entry)| [entry[0], entry[1], entry[2]])
        .collect()
}

/// The dump folder for a palette the pack lacks, shared across house colours.
fn dump_palette_id(palette: &[u8]) -> u64 {
    let colours = shared_colours(palette).concat();
    frame_hash(colours.len() as u32, 1, &colours)
}

/// The mean distance between the [`shared_colours`] of two palettes.
fn palette_distance(a: &[u8], b: &[u8]) -> f32 {
    let (a, b) = (shared_colours(a), shared_colours(b));
    if a.is_empty() || a.len() != b.len() {
        return f32::MAX;
    }
    let sum: f32 = a
        .iter()
        .zip(&b)
        .map(|(a, b)| super::hd_outline::distance(a.map(f32::from), b.map(f32::from)))
        .sum();
    sum / a.len() as f32
}

/// A frame the readers have the picture of.
struct Waiting {
    /// Its [`frame_hash`], 1x size and indices.
    hash: u64,
    size: [u32; 2],
    indices: Vec<u8>,
    /// The keys that asked for it, with their 1x entries.
    keys: Vec<(ShpSpriteKey, ShpSpriteEntry)>,
    /// Which [`Reference`] its picture is of, None when none is near its palette.
    reference: Option<usize>,
    /// That palette then, when there is a dump to write.
    palette: Option<Vec<u8>>,
}

/// Whether a frame is a shadow: the second half of a building's or an
/// animation's SHP holds its shadows, drawn as masks of index 1. They have no
/// colours for a pack to redraw; on an HD page they gain the smooth outline.
fn shadow_frame(indices: &[u8]) -> bool {
    indices.iter().all(|&index| index <= 1) && indices.contains(&1)
}

/// VERA-only, experimental (`docs/en/zoom-one-pass.md`): the pack's art of the
/// SHP frames the zoomed-in world has drawn, on HD pages of the sprite
/// atlas. An HD page is an indexed page like the atlas's own, its frames'
/// indices resolved through the same palette rows, at twice the scale: its
/// two planes hold what `hd_outline::compose` makes of a frame and its
/// picture. A frame's key then has an HD entry, the 1x entry on that page
/// ([`SpriteAtlas::get`]). Frames are read only when asked for, by the pack
/// readers (`render::hd_loader`, at most [`MAX_IN_FLIGHT`] at a time), go up
/// when they are back ([`UPLOAD_BYTES_PER_FRAME`] a frame) and stay until
/// others need the room and nothing has drawn them for a while: an entry handed
/// out holds until the next [`Self::load`]. A frame draws 1x until then, and
/// always when the pack has no pictures for its palette ([`Reference`]).
/// A shadow frame needs no picture ([`shadow_frame`]) and has pages of its own.
pub struct ShpHd {
    dump: Option<PathBuf>,
    references: Vec<Reference>,
    /// Palette row of the atlas -> which of `references` is for its frames.
    rows: HashMap<u32, Option<usize>>,
    /// 1x pixels per side of a 2x HD page.
    side: u32,
    /// 1x pixels per side of a 4x HD page (`side / 2`, same 4096x4096 GPU size).
    side_4x: u32,
    /// The pages of [`COLOURS`], [`SHADOWS`], and [`COLOURS_4X`].
    kinds: [ShpHdPages; 3],
    /// Frame ([`Self::frame_id`]) → its place, or None when the pack has no
    /// art for it or it found no room.
    frames: HashMap<u64, Option<Spot>>,
    /// Each key with art: its HD page entry, and its place.
    entries: HashMap<ShpSpriteKey, (ShpSpriteEntry, Spot)>,
    /// Keys looked at: with an entry, waiting for one, or with none to have.
    checked: HashSet<ShpSpriteKey>,
    /// Keys drawn this frame and not yet looked at ([`Self::entry`]).
    demand: std::sync::Mutex<HashSet<ShpSpriteKey>>,
    /// Animations drawn whose next frames are read before they are: the last
    /// key looked at, and how many are left.
    ahead: VecDeque<(ShpSpriteKey, u16)>,
    /// The frames whose picture the readers have ([`Self::frame_id`]).
    waiting: HashMap<u64, Waiting>,
    /// The pack readers, started when the first picture is asked for.
    loader: Option<HdLoader>,
    active: bool,
    /// Frames that found no room, and when to try them again (0 before any).
    turned_away: Vec<u64>,
    retry_at: u64,
    /// The clock [`Shelves`] go by, and what it showed at the last
    /// [`Self::load`], in milliseconds.
    clock: Instant,
    now: u64,
}

impl ShpHd {
    /// The pack, or None without a pack folder with a reference palette.
    pub fn open(device: &wgpu::Device) -> Option<Self> {
        let dir = pack_dir()?;
        let references = Reference::all_of(&dir)?;
        log::info!(
            "HD art pack: {} ({} palettes)",
            dir.display(),
            references.len()
        );
        let side = SHP_PAGE.min(device.limits().max_texture_dimension_2d / 2);
        Some(Self::new(references, side))
    }

    /// The pack with `references`, for HD pages of `side` 1x pixels square.
    fn new(references: Vec<Reference>, side: u32) -> Self {
        let side_4x = (side / 2).max(1);
        Self {
            dump: std::env::var("VERA20K_HD_DUMP").ok().map(PathBuf::from),
            references,
            rows: HashMap::new(),
            side,
            side_4x,
            kinds: [
                ShpHdPages {
                    shelves: Shelves::new(side),
                    pages: Vec::new(),
                    held: HashMap::new(),
                },
                ShpHdPages {
                    shelves: Shelves::new(side),
                    pages: Vec::new(),
                    held: HashMap::new(),
                },
                ShpHdPages {
                    shelves: Shelves::new(side_4x),
                    pages: Vec::new(),
                    held: HashMap::new(),
                },
            ],
            frames: HashMap::new(),
            entries: HashMap::new(),
            checked: HashSet::new(),
            demand: std::sync::Mutex::new(HashSet::new()),
            ahead: VecDeque::new(),
            waiting: HashMap::new(),
            loader: None,
            active: false,
            turned_away: Vec::new(),
            retry_at: 0,
            clock: Instant::now(),
            now: 1,
        }
    }

    fn kind_scale(kind: usize) -> u32 {
        if kind == COLOURS_4X { 4 } else { 2 }
    }

    fn kind_border(kind: usize) -> u32 {
        if kind == COLOURS_4X { 2 } else { 1 }
    }

    fn kind_side(&self, kind: usize) -> u32 {
        if kind == COLOURS_4X {
            self.side_4x
        } else {
            self.side
        }
    }

    pub fn set_active(&mut self, on: bool) {
        self.active = on;
    }

    /// `key`'s HD entry while on; a key not yet looked at is remembered for
    /// the next [`Self::load`].
    pub fn entry(&self, key: &ShpSpriteKey) -> Option<&ShpSpriteEntry> {
        if !self.active {
            return None;
        }
        if let Some((entry, spot)) = self.entries.get(key) {
            self.kinds[spot.kind].shelves.mark(spot.slot, self.now);
            return Some(entry);
        }
        if !self.checked.contains(key) {
            self.demand
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(key.clone());
        }
        None
    }

    /// Whether atlas page `page` is an HD page.
    pub fn is_page(&self, page: usize) -> bool {
        self.all_pages().any(|hd| hd.atlas_page == page)
    }

    fn all_pages(&self) -> impl Iterator<Item = &ShpHdPage> {
        self.kinds.iter().flat_map(|kind| &kind.pages)
    }

    /// Bind each HD page again with the atlas's grown `palette_rows`.
    pub fn rebind(
        &self,
        device: &wgpu::Device,
        batch: &BatchRenderer,
        pages: &mut [BatchTexture],
        palette_rows: &wgpu::TextureView,
    ) {
        for (kind, group) in self.kinds.iter().enumerate() {
            let scale = Self::kind_scale(kind);
            for hd in &group.pages {
                if let Some(page) = pages.get_mut(hd.atlas_page) {
                    let indices = hd.indices.as_ref();
                    page.bind_group = batch.create_shp_hd_binding_scaled(
                        device,
                        palette_rows,
                        indices,
                        &hd.twin,
                        scale,
                    );
                }
            }
        }
    }

    /// The key of the frame `hash` ([`frame_hash`]) with its picture from the
    /// [`Reference`] `reference`: one frame may be drawn in two palettes and
    /// have a picture for each. While dumping, each missing palette folder
    /// needs its own request even when the indices are identical.
    fn frame_id(&self, hash: u64, reference: Option<usize>, palette: &[u8]) -> u64 {
        let which = match reference {
            Some(at) => at as u64,
            None if self.dump.is_some() => dump_palette_id(palette),
            None => self.references.len() as u64,
        };
        hash ^ which.wrapping_mul(0x9e37_79b9_7f4a_7c15)
    }

    /// Put the pictures the readers finished on the HD pages, then look at
    /// the keys asked for since the last call, and at the frames that follow
    /// those of animations ([`FRAMES_AHEAD`]): `lookup` gives a key's 1x entry,
    /// None while the atlas has none, its frame's indices, none when it is not
    /// an indexed one, and the RGBA palette they are drawn in. A frame the pack
    /// has art for is put on an HD page (`pages`, the atlas's, gains one when
    /// the last is full) once its picture is back, and each key that asked for
    /// it then gets an HD entry.
    #[allow(clippy::too_many_arguments)]
    pub fn load<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<BatchTexture>,
        palette_rows: &wgpu::TextureView,
        lookup: impl Fn(&ShpSpriteKey) -> Option<(ShpSpriteEntry, Vec<u8>, &'a [u8])>,
    ) {
        self.now = 1 + self.clock.elapsed().as_millis() as u64;
        self.load_now(device, queue, batch, pages, palette_rows, lookup);
    }

    /// [`Self::load`], with [`Self::now`] set.
    #[allow(clippy::too_many_arguments)]
    fn load_now<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<BatchTexture>,
        palette_rows: &wgpu::TextureView,
        lookup: impl Fn(&ShpSpriteKey) -> Option<(ShpSpriteEntry, Vec<u8>, &'a [u8])>,
    ) {
        if !self.turned_away.is_empty() && self.now >= self.retry_at {
            for frame in self.turned_away.drain(..) {
                self.frames.remove(&frame);
            }
            self.checked.retain(|key| self.entries.contains_key(key));
        }
        let mut uploaded = 0;
        while uploaded < UPLOAD_BYTES_PER_FRAME {
            let Some(loaded) = self.loader.as_mut().and_then(HdLoader::take) else {
                break;
            };
            uploaded += self.finish(
                device,
                queue,
                batch,
                pages,
                palette_rows,
                loaded.key,
                loaded.rgba,
            );
        }
        let demand = std::mem::take(
            &mut *self
                .demand
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        let at_once = read_at_once();
        let keys = if at_once { usize::MAX } else { KEYS_PER_FRAME };
        let mut look_at = |hd: &mut Self, key: &ShpSpriteKey| {
            hd.look_at(device, queue, batch, pages, palette_rows, key, &lookup)
        };
        // A capture draws a moment after what asked for its pictures.
        let frames = if at_once { 4 } else { FRAMES_AHEAD };
        for key in demand.into_iter().take(keys) {
            look_at(self, &key);
            if key.is_animation() && !self.reads_ahead_of(&key) {
                self.ahead.push_back((key, frames));
            }
        }
        // One frame of each animation in turn, so none waits for a long one.
        let mut left = if at_once { usize::MAX } else { AHEAD_PER_FRAME };
        while left > 0
            && self.in_flight() < AHEAD_IN_FLIGHT
            && let Some((mut key, frames)) = self.ahead.pop_front()
        {
            key.frame = key.frame.saturating_add(1);
            left -= usize::from(look_at(self, &key));
            if frames > 1 {
                self.ahead.push_back((key, frames - 1));
            }
        }
    }

    /// Pictures the readers were asked for and have not brought back.
    fn in_flight(&self) -> usize {
        self.loader.as_ref().map_or(0, HdLoader::in_flight)
    }

    /// Whether the frame of `key` and those after it are being read already.
    fn reads_ahead_of(&self, key: &ShpSpriteKey) -> bool {
        self.ahead.iter().any(|(at, frames)| {
            at.type_id == key.type_id
                && at.palette_context == key.palette_context
                && at.house_color == key.house_color
                && at.facing == key.facing
                && at.frame <= key.frame
                && key.frame - at.frame < *frames
        })
    }

    /// Ask for the picture of `key`'s frame, or give the key its entry when the
    /// frame is on an HD page already. Whether that took any work: a key looked
    /// at before took none, nor one the atlas has no frame for.
    #[allow(clippy::too_many_arguments)]
    fn look_at<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<BatchTexture>,
        palette_rows: &wgpu::TextureView,
        key: &ShpSpriteKey,
        lookup: &impl Fn(&ShpSpriteKey) -> Option<(ShpSpriteEntry, Vec<u8>, &'a [u8])>,
    ) -> bool {
        if self.checked.contains(key) {
            return false;
        }
        // A type first drawn now may still be on its way to the atlas: its key
        // is looked at again when it is drawn again.
        let Some((entry, indices, palette)) = lookup(key) else {
            return false;
        };
        let size = entry.pixel_size.map(|side| side as u32);
        if !super::sprite_atlas::source_palette_indexed(entry.source_palette)
            || size.contains(&0)
            || indices.len() != (size[0] * size[1]) as usize
        {
            self.checked.insert(key.clone());
            return true;
        }
        let hash = frame_hash(size[0], size[1], &indices);
        let references = &self.references;
        let reference = *self
            .rows
            .entry(entry.source_palette)
            .or_insert_with(|| Reference::for_row(references, palette));
        let frame = self.frame_id(hash, reference, palette);
        if let Some(waiting) = self.waiting.get_mut(&frame) {
            waiting.keys.push((key.clone(), entry));
        } else if let Some(spot) = self.frames.get(&frame) {
            if let Some(spot) = *spot {
                self.enter(key.clone(), entry, spot);
            }
        } else if size[0] >= self.side || size[1] >= self.side {
            self.frames.insert(frame, None);
        } else {
            if self.in_flight() >= MAX_IN_FLIGHT {
                // Asked for again by the next frame's draws.
                return true;
            }
            // No path, no picture.
            let path = reference.map_or_else(PathBuf::new, |at| {
                self.references[at].dir.join(format!("{hash:016x}.png"))
            });
            let scales = if size[0] + 2 <= self.side_4x && size[1] + 2 <= self.side_4x {
                vec![4, 2]
            } else {
                vec![2]
            };
            let prepare = self.prepare(&indices, size, reference);
            let waiting = Waiting {
                hash,
                size,
                indices,
                keys: vec![(key.clone(), entry)],
                reference,
                palette: (reference.is_none() && self.dump.is_some()).then(|| palette.to_vec()),
            };
            self.waiting.insert(frame, waiting);
            if read_at_once() {
                let prepared = prepare(super::hd_loader::read_picture_scaled(&path, size, &scales));
                self.finish(device, queue, batch, pages, palette_rows, frame, prepared);
            } else {
                self.loader
                    .get_or_insert_with(|| HdLoader::new("HD art reader"))
                    .request_prepared_scaled(frame, path, size, scales, prepare);
            }
        }
        self.checked.insert(key.clone());
        true
    }

    /// Give `key`, whose 1x entry is `entry`, its frame's place on an HD page.
    fn enter(&mut self, key: ShpSpriteKey, entry: ShpSpriteEntry, spot: Spot) {
        let side = self.kind_side(spot.kind) as f32;
        let kind = &mut self.kinds[spot.kind];
        let Some(page) = kind
            .pages
            .get(spot.page)
            .and_then(|hd| u8::try_from(hd.atlas_page).ok())
        else {
            return;
        };
        let entry = ShpSpriteEntry {
            custom_palette: false,
            uv_origin: spot.origin.map(|v| v as f32 / side),
            uv_size: entry.pixel_size.map(|v| v / side),
            page,
            ..entry
        };
        if let Some((_, keys)) = kind.held.get_mut(&spot.slot) {
            keys.push(key.clone());
        }
        self.entries.insert(key, (entry, spot));
    }

    /// What a reader does with the picture of the frame `indices` (`size` 1x
    /// pixels), which is of the [`Reference`] `reference`: 4x or 2x composed
    /// planes (`HdFrame::pack_scaled`), a shadow's cover alone (`pack_shadow`),
    /// or None when the pack has no picture and the frame needs one.
    fn prepare(
        &self,
        indices: &[u8],
        size: [u32; 2],
        reference: Option<usize>,
    ) -> super::hd_loader::PrepareScaled {
        let palette = reference.map(|at| self.references[at].palette.clone());
        let indices = indices.to_vec();
        Box::new(move |art| match art.zip(palette) {
            Some(((4, art), palette)) => Some(
                super::hd_outline::compose_4x(&indices, size, &art, &palette)
                    .pack_scaled(size, 4, 2),
            ),
            Some(((_, art), palette)) => Some(compose(&indices, size, Some(&art), &palette).pack(size)),
            None => shadow_frame(&indices).then(|| pack_shadow(&indices, size)),
        })
    }

    /// Put the frame `frame` as a reader prepared it ([`Self::prepare`]) on an
    /// HD page, or note that it has no place on one: the pack lacks its picture
    /// (the frame is dumped then) or nothing gives it room. Returns the bytes
    /// put up.
    #[allow(clippy::too_many_arguments)]
    fn finish(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        pages: &mut Vec<BatchTexture>,
        palette_rows: &wgpu::TextureView,
        frame: u64,
        prepared: Option<Vec<u8>>,
    ) -> usize {
        let Some(waiting) = self.waiting.remove(&frame) else {
            return 0;
        };
        let [width, height] = waiting.size;
        let Some(packed) = prepared else {
            self.dump(&waiting);
            self.frames.insert(frame, None);
            return 0;
        };
        let texels_2x = ((2 * width + 2) * (2 * height + 2)) as usize;
        let texels_4x = ((4 * width + 4) * (4 * height + 4)) as usize;
        let kind = if packed.len() == texels_2x {
            SHADOWS
        } else if packed.len() == 5 * texels_4x {
            COLOURS_4X
        } else {
            COLOURS
        };
        let scale = Self::kind_scale(kind);
        let border = Self::kind_border(kind);
        let size = [scale * width + 2 * border, scale * height + 2 * border];
        let texels = (size[0] * size[1]) as usize;
        let spot = self.place(device, batch, pages, palette_rows, kind, [width, height]);
        if let Some(spot) = spot {
            let hd = &self.kinds[kind].pages[spot.page];
            let origin = spot.origin.map(|v| scale * v - border);
            let put = |plane: &wgpu::TextureView, bytes, texels: &[u8]| {
                let texture = plane.texture();
                super::atlas_growth::write_texels(queue, texture, origin, size, bytes, texels);
            };
            match &hd.indices {
                Some(indices) => {
                    let (index, colour) = packed.split_at(texels);
                    put(indices, 1, index);
                    put(&hd.twin, 4, colour);
                }
                None => put(&hd.twin, 1, &packed),
            }
            self.kinds[kind].held.insert(spot.slot, (frame, Vec::new()));
        } else {
            if self.retry_at == 0 {
                log::info!("HD art: every HD page is being drawn from; some frames draw 1x");
            }
            if self.turned_away.is_empty() {
                self.retry_at = self.now + RETRY_MS;
            }
            self.turned_away.push(frame);
        }
        self.frames.insert(frame, spot);
        if let Some(spot) = spot {
            for (key, entry) in waiting.keys {
                self.enter(key, entry, spot);
            }
        }
        packed.len()
    }

    /// Write a frame the pack has no picture of to `VERA20K_HD_DUMP`, in the
    /// folder that its [`Reference`] is of the pack. One drawn in a palette
    /// the pack has none for goes to a new folder of [`PALETTES`], named by
    /// that palette's colours, beside the palette.
    fn dump(&self, frame: &Waiting) {
        let Some(dump) = &self.dump else {
            return;
        };
        let mut dir = dump.clone();
        if let Some(palette) = &frame.palette {
            let name = dump_palette_id(palette);
            dir = dir.join(PALETTES).join(format!("{name:016x}"));
        } else if let Some(at) = frame.reference
            && let Ok(within) = self.references[at]
                .dir
                .strip_prefix(&self.references[0].dir)
        {
            dir = dir.join(within);
        }
        let mut bytes = Vec::with_capacity(4 + frame.indices.len());
        for side in frame.size {
            bytes.extend_from_slice(&(side as u16).to_le_bytes());
        }
        bytes.extend_from_slice(&frame.indices);
        let _ = std::fs::create_dir_all(&dir);
        if let Some(palette) = &frame.palette {
            let _ = std::fs::write(dir.join("reference.pal"), palette_file(palette));
        }
        let _ = std::fs::write(dir.join(format!("{:016x}.idx", frame.hash)), bytes);
    }

    /// Room for a frame of `size` 1x pixels on a page of `kind`, with a new page
    /// made or other frames forgotten for it; None when there is none.
    fn place(
        &mut self,
        device: &wgpu::Device,
        batch: &BatchRenderer,
        pages: &mut Vec<BatchTexture>,
        palette_rows: &wgpu::TextureView,
        kind: usize,
        size: [u32; 2],
    ) -> Option<Spot> {
        let hd = &mut self.kinds[kind];
        let most = if u8::try_from(pages.len()).is_ok() {
            MAX_SHP_PAGES[kind]
        } else {
            hd.pages.len()
        };
        let place = hd.shelves.place(size, self.now, most)?;
        for slot in &place.emptied {
            let Some((frame, keys)) = hd.held.remove(slot) else {
                continue;
            };
            self.frames.remove(&frame);
            for key in keys {
                self.entries.remove(&key);
                self.checked.remove(&key);
            }
        }
        if place.page == hd.pages.len() {
            // New textures are clear: no cover until a frame is written.
            let scale = Self::kind_scale(kind);
            let side = if kind == COLOURS_4X {
                self.side_4x
            } else {
                self.side
            };
            let tex_side = side * scale;
            let plane = |label, format| {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        texture_binding_view_dimension: None,
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: tex_side,
                            height: tex_side,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            let (indices, twin) = if kind == SHADOWS {
                (None, plane("HD art shadows", wgpu::TextureFormat::R8Unorm))
            } else if kind == COLOURS_4X {
                (
                    Some(plane("HD art 4x indices", wgpu::TextureFormat::R8Uint)),
                    plane("HD art 4x colours", wgpu::TextureFormat::Rgba8Unorm),
                )
            } else {
                (
                    Some(plane("HD art indices", wgpu::TextureFormat::R8Uint)),
                    plane("HD art colours", wgpu::TextureFormat::Rgba8Unorm),
                )
            };
            let index_view = indices.as_ref().unwrap_or(batch.lone_index()).clone();
            pages.push(BatchTexture {
                bind_group: batch.create_shp_hd_binding_scaled(
                    device,
                    palette_rows,
                    indices.as_ref(),
                    &twin,
                    scale,
                ),
                view: index_view.clone(),
                source_indices: index_view,
                width: side,
                height: side,
                own_cover: false,
                hd: None,
            });
            log::info!(
                "HD art page {} of {} (sprite atlas page {}, {side}x{side} @ {scale}x)",
                hd.pages.len() + 1,
                ["frames", "shadows", "4x frames"][kind],
                pages.len() - 1,
            );
            hd.pages.push(ShpHdPage {
                atlas_page: pages.len() - 1,
                indices,
                twin,
            });
        }
        Some(Spot {
            kind,
            page: place.page,
            origin: place.origin,
            slot: place.slot,
        })
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::render::sprite_atlas::ShpPaletteContext;

    fn key(type_id: &str, frame: u16) -> ShpSpriteKey {
        ShpSpriteKey {
            palette_context: ShpPaletteContext::SelectedScheme,
            type_id: type_id.into(),
            facing: 0,
            frame,
            house_color: crate::rules::house_colors::HouseColorIndex(0),
        }
    }

    /// The 1x entry of a frame `side` pixels square in palette row `row`.
    fn low_entry(side: u32, row: u32) -> ShpSpriteEntry {
        ShpSpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [side as f32; 2],
            offset_x: 0.0,
            offset_y: 0.0,
            canvas_rect: [0.0; 4],
            extended: false,
            page: 0,
            source_palette: row,
            custom_palette: false,
        }
    }

    /// Full pages give a frame drawn now the room of one that nothing draws:
    /// the old one's key draws 1x again and is asked for, the new one's texels
    /// replace all of the old ones, and every other entry stays as it was.
    #[test]
    #[ignore = "requires a GPU; frames changing places on the HD pages"]
    fn full_pages_give_the_room_of_undrawn_frames_away() {
        use crate::render::terrain_draw_gpu_tests::Gpu;
        const SIDE: u32 = 30;
        let gpu = Gpu::new();
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let palette = batch.create_texture_on_device(&gpu.device, &gpu.queue, &[0; 4], 1, 1, None);
        // Two frames fill a page of 64, so ten the five pages of shadows.
        let full = 2 * MAX_SHP_PAGES[SHADOWS] as u16;
        let mut hd = ShpHd::new(Vec::new(), 64);
        hd.set_active(true);
        let mut pages = Vec::new();
        let key = |frame| key("SHADOW", frame);
        // Each frame a disc of its own size.
        let indices = |frame: u16| -> Vec<u8> {
            (0..SIDE * SIDE)
                .map(|at| {
                    let (x, y) = (at % SIDE, at / SIDE);
                    let far = (x as i32 - 15).pow(2) + (y as i32 - 15).pow(2);
                    u8::from(far < (i32::from(frame) + 4).pow(2))
                })
                .collect()
        };
        let entry = low_entry(SIDE, 1);
        let mut draw = |hd: &mut ShpHd, now: u64, frames: &[u16]| -> Vec<Option<ShpSpriteEntry>> {
            hd.now = now;
            for _ in 0..500 {
                for &frame in frames {
                    let _ = hd.entry(&key(frame));
                }
                hd.load_now(
                    &gpu.device,
                    &gpu.queue,
                    &batch,
                    &mut pages,
                    &palette.view,
                    |key| Some((entry, indices(key.frame), &[0; 1024][..])),
                );
                let settled = frames.iter().all(|&frame| hd.checked.contains(&key(frame)));
                if settled && hd.waiting.is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            frames
                .iter()
                .map(|&frame| hd.entry(&key(frame)).copied())
                .collect()
        };
        let place = |entry: &Option<ShpSpriteEntry>| {
            let entry = entry.expect("on an HD page");
            (entry.page, entry.uv_origin.map(|at| (at * 64.0) as u32))
        };
        let all: Vec<u16> = (0..full).collect();
        let first = draw(&mut hd, 1, &all);
        assert!(first.iter().all(Option::is_some));
        assert!(
            draw(&mut hd, 2, &[full])[0].is_none(),
            "no room for another"
        );
        // All but the third are still drawn when the pages are looked at again.
        let kept: Vec<u16> = all.iter().copied().filter(|&frame| frame != 2).collect();
        for now in [6_000, 12_000] {
            let still = draw(&mut hd, now, &kept);
            for (entry, &frame) in still.iter().zip(&kept) {
                assert_eq!(place(entry), place(&first[frame as usize]));
            }
        }
        let new = draw(&mut hd, 18_000, &[full]);
        assert_eq!(place(&new[0]), place(&first[2]));
        assert!(hd.entry(&key(2)).is_none(), "its room is taken");
        assert!(hd.demand.lock().unwrap().contains(&key(2)));
        for (entry, &frame) in draw(&mut hd, 18_001, &kept).iter().zip(&kept) {
            assert_eq!(place(entry), place(&first[frame as usize]));
        }
        let (page, [x, y]) = place(&new[0]);
        let twin = &hd.kinds[SHADOWS].pages[page as usize].twin;
        let texels = gpu.read_float_texels(twin, [2 * x - 1, 2 * y - 1], [2 * SIDE + 2; 2]);
        let covers: Vec<u8> = texels
            .iter()
            .map(|texel| (texel[0] * 255.0).round() as u8)
            .collect();
        assert_eq!(covers, pack_shadow(&indices(full), [SIDE; 2]));
    }

    /// An RGBA palette whose entry `at` is `colour(at)`.
    fn palette(colour: impl Fn(u8) -> [u8; 3]) -> Vec<u8> {
        (0..=255)
            .flat_map(|at| {
                let [r, g, b] = colour(at);
                [r, g, b, 255]
            })
            .collect()
    }

    /// A frame takes its picture from the folder of the pack made in the
    /// palette nearest its own, and none when all are far from it.
    #[test]
    fn a_frame_takes_the_pictures_of_the_nearest_palette() {
        let references: Vec<Reference> = [[0; 3], [100, 0, 0], [100, 90, 0]]
            .into_iter()
            .map(|colour| Reference {
                dir: PathBuf::new(),
                palette: std::sync::Arc::new(palette(|_| colour)),
            })
            .collect();
        let of = |row: &[u8]| Reference::for_row(&references, row);
        // Another house's colours do not count.
        let house = palette(|at| {
            if (16..32).contains(&at) {
                [0, 255, 255]
            } else {
                [20, 10, 0]
            }
        });
        assert_eq!(of(&house), Some(0));
        assert_eq!(of(&palette(|_| [90, 20, 0])), Some(1));
        assert_eq!(of(&palette(|_| [90, 60, 0])), Some(2));
        assert_eq!(of(&palette(|_| [0, 0, 200])), None);
        // A row of another length is no palette.
        assert_eq!(of(&[0; 4]), None);
    }

    /// The reference palette a dump writes reads back as the row it was.
    #[test]
    fn a_dumped_palette_reads_back() {
        let dir = std::env::temp_dir().join(format!("vera-hd-dump-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let six_bit: Vec<u8> = (0..768u32).map(|at| (at % 64) as u8).collect();
        std::fs::write(dir.join("reference.pal"), &six_bit).unwrap();
        let rgba = load_reference_palette(&dir).unwrap();
        assert_eq!(palette_file(&rgba), six_bit);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn identical_frames_need_one_dump_request_per_missing_palette_folder() {
        let mut hd = ShpHd::new(Vec::new(), 64);
        let hash = frame_hash(2, 1, &[5, 6]);
        let blue = palette(|_| [0, 0, 255]);
        let green = palette(|_| [0, 255, 0]);
        let mut other_house = blue.clone();
        other_house[16 * 4] = 255;
        hd.dump = None;
        assert_eq!(
            hd.frame_id(hash, None, &blue),
            hd.frame_id(hash, None, &green)
        );
        hd.dump = Some(PathBuf::from("dump"));
        let first = hd.frame_id(hash, None, &blue);
        assert_ne!(first, hd.frame_id(hash, None, &green));
        assert_eq!(first, hd.frame_id(hash, None, &other_house));
    }

    /// The first two palettes have pictures. The other two draw 1x and
    /// each get both frames in their own dump folder.
    #[test]
    #[ignore = "requires a GPU; pictures by palette on the HD pages"]
    fn each_palette_has_its_own_pictures() {
        use crate::render::terrain_draw_gpu_tests::Gpu;
        const SIDE: u32 = 8;
        let gpu = Gpu::new();
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let view = batch.create_texture_on_device(&gpu.device, &gpu.queue, &[0; 4], 1, 1, None);
        let root = std::env::temp_dir().join(format!("vera-hd-palettes-{}", std::process::id()));
        let effects = root.join(PALETTES).join("effects");
        std::fs::create_dir_all(&effects).unwrap();
        let rows = [[80, 80, 80], [255, 200, 90], [0, 0, 255], [0, 255, 0]]
            .map(|colour| palette(|_| colour));
        let indices = |frame: u16| vec![7 + frame as u8; (SIDE * SIDE) as usize];
        for (dir, row, rgba) in [
            (&root, &rows[0], [90, 70, 60, 255]),
            (&effects, &rows[1], [240, 180, 130, 255]),
        ] {
            std::fs::write(dir.join("reference.pal"), palette_file(row)).unwrap();
            let name = format!("{:016x}.png", frame_hash(SIDE, SIDE, &indices(0)));
            image::RgbaImage::from_pixel(SIDE * 2, SIDE * 2, image::Rgba(rgba))
                .save(dir.join(name))
                .unwrap();
        }
        let mut hd = ShpHd::new(Reference::all_of(&root).unwrap(), 64);
        hd.dump = Some(root.join("dump"));
        hd.set_active(true);
        let mut pages = Vec::new();
        // The type's name says the row, its frame which picture.
        let keys: Vec<ShpSpriteKey> = ["1", "2", "3", "4"]
            .into_iter()
            .flat_map(|row| [key(row, 0), key(row, 1)])
            .collect();
        for _ in 0..500 {
            for key in &keys {
                let _ = hd.entry(key);
            }
            hd.load_now(
                &gpu.device,
                &gpu.queue,
                &batch,
                &mut pages,
                &view.view,
                |key| {
                    let row: u32 = key.type_id.parse().unwrap();
                    let entry = low_entry(SIDE, row);
                    Some((entry, indices(key.frame), &rows[row as usize - 1][..]))
                },
            );
            if keys.iter().all(|key| hd.checked.contains(key)) && hd.waiting.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let shown: Vec<Option<[i32; 3]>> = keys
            .iter()
            .map(|key| {
                let entry = hd.entry(key)?;
                let twin = &hd.kinds[COLOURS].pages[0].twin;
                let middle = entry.uv_origin.map(|at| (at * 128.0) as u32 + SIDE);
                let texel = gpu.read_float_texels(twin, middle, [1, 1])[0];
                let row = &rows[entry.source_palette as usize - 1];
                Some(std::array::from_fn(|c| {
                    let stored = (texel[c] * 255.0).round() as i32;
                    i32::from(row[7 * 4 + c]) + 2 * (stored - 128)
                }))
            })
            .collect();
        let expected = [
            Some([90, 70, 60]),
            None,
            Some([240, 180, 130]),
            None,
            None,
            None,
            None,
            None,
        ];
        for (shown, expected) in shown.iter().zip(expected) {
            let near = shown.zip(expected).is_none_or(|(shown, expected)| {
                shown.iter().zip(expected).all(|(a, b)| (a - b).abs() <= 3)
            });
            assert!(near && shown.is_some() == expected.is_some(), "{shown:?}");
        }
        let missing = |dir: &str, frame: u16| {
            let name = format!("{:016x}.idx", frame_hash(SIDE, SIDE, &indices(frame)));
            root.join("dump").join(dir).join(name).is_file()
        };
        assert!(!missing("", 0) && missing("", 1));
        assert!(!missing("palettes/effects", 0) && missing("palettes/effects", 1));
        for row in &rows[2..] {
            let colours = shared_colours(row).concat();
            let new = format!("palettes/{:016x}", frame_hash(717, 1, &colours));
            assert!(missing(&new, 0) && missing(&new, 1));
            let palette = std::fs::read(root.join("dump").join(new).join("reference.pal")).unwrap();
            assert_eq!(palette, palette_file(row));
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// The frames that follow one drawn of an animation are read before they are
    /// drawn, those of an object are not; and a key the atlas has no frame for
    /// yet gets its picture once it has.
    #[test]
    #[ignore = "requires a GPU; frames read ahead onto the HD pages"]
    fn an_animations_next_frames_are_read_ahead() {
        use crate::render::terrain_draw_gpu_tests::Gpu;
        const SIDE: u32 = 6;
        let gpu = Gpu::new();
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let view = batch.create_texture_on_device(&gpu.device, &gpu.queue, &[0; 4], 1, 1, None);
        let mut hd = ShpHd::new(Vec::new(), 64);
        hd.set_active(true);
        let mut pages = Vec::new();
        let boom = |frame| ShpSpriteKey {
            palette_context: ShpPaletteContext::GlobalAnim,
            ..key("BOOM", frame)
        };
        // Shadows, which need no picture. The animation has frames 0 to 6 but
        // for an empty one; frame 0 of the object is late.
        let lookup = |late: bool, key: &ShpSpriteKey| {
            let there = match key.type_id.as_str() {
                "BOOM" => key.frame < 7 && key.frame != 3,
                _ => key.frame > 0 || !late,
            };
            there.then(|| {
                let mut indices = vec![1u8; (SIDE * SIDE) as usize];
                indices[key.frame as usize] = 0;
                (low_entry(SIDE, 1), indices, &[0u8; 1024][..])
            })
        };
        let mut run = |hd: &mut ShpHd, late: bool, drawn: &[&ShpSpriteKey]| {
            for _ in 0..200 {
                for key in drawn {
                    let _ = hd.entry(key);
                }
                hd.load_now(
                    &gpu.device,
                    &gpu.queue,
                    &batch,
                    &mut pages,
                    &view.view,
                    |key| lookup(late, key),
                );
                if hd.in_flight() == 0 && hd.ahead.is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        run(&mut hd, true, &[&boom(1), &key("OBJECT", 0)]);
        for frame in [1, 2, 4, 5, 6] {
            assert!(hd.entry(&boom(frame)).is_some(), "frame {frame}");
        }
        assert!(hd.entry(&boom(0)).is_none(), "only those that follow");
        assert!(
            hd.entry(&key("OBJECT", 0)).is_none(),
            "not in the atlas yet"
        );
        run(&mut hd, false, &[&key("OBJECT", 0)]);
        assert!(hd.entry(&key("OBJECT", 0)).is_some());
        assert!(hd.entry(&key("OBJECT", 1)).is_none(), "no animation");
    }

    /// The offline upscaler (`hd_art/tools`) names files by the same hash;
    /// this pins its byte order.
    #[test]
    fn frame_hash_covers_size_and_indices() {
        // The same value the Python tool computes for this frame.
        assert_eq!(frame_hash(2, 1, &[5, 6]), 0xf10c_ed57_af42_a1d5);
        assert_ne!(frame_hash(2, 1, &[5, 6]), frame_hash(1, 2, &[5, 6]));
        assert_ne!(frame_hash(2, 1, &[5, 6]), frame_hash(2, 1, &[6, 5]));
    }

    /// An HD pack installs as a mod: the selected mod's `hd_art/pack` is the
    /// pack, and a mod without one, or no mod, leaves none.
    #[test]
    fn the_selected_mods_pack_is_the_pack() {
        if std::env::var_os("VERA20K_HD_ART_PACK").is_some() {
            return;
        }
        let root = std::env::temp_dir().join(format!("vera-hd-pack-{}", std::process::id()));
        let with_pack = root.join("Mods").join("HD Pack");
        std::fs::create_dir_all(with_pack.join("hd_art").join("pack")).unwrap();
        let without = root.join("Mods").join("Gameplay");
        std::fs::create_dir_all(&without).unwrap();

        crate::map::source::set_mod_dir(Some(with_pack.clone()));
        refresh_pack_available();
        assert!(pack_available());
        assert_eq!(pack_dir(), Some(with_pack.join("hd_art").join("pack")));
        assert_eq!(
            pack_subdir("terrain"),
            Some(with_pack.join("hd_art").join("pack").join("terrain"))
        );
        crate::map::source::set_mod_dir(Some(without));
        refresh_pack_available();
        assert!(!pack_available());
        assert_eq!(pack_dir(), None);
        crate::map::source::set_mod_dir(None);
        refresh_pack_available();
        assert!(!pack_available());
        assert_eq!(pack_dir(), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
