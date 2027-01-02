//! VERA's HD art ground: the map's ground drawn from seamless materials laid
//! over the whole map, with the tiles as its plan.
//!
//! VERA-only presentation extension, part of HD art (`[VERA] HdArtWithPack=`,
//! `render::hd_switch`, on by default). A 60x30 tile, however far it is
//! upscaled, repeats every cell. Here a pack's `ground` folder says of every
//! tile which materials it shows where (grass, sand, earth, paving, water)
//! and how lit it is, and the ground draw's fragment (`hd_ground.wgsl`, after
//! `zdepth_shader.wgsl`'s own) lays those materials by world position, at the
//! target's resolution, at every zoom. What the plan leaves out (kerbs, road
//! paint, rocks, wrecks) keeps the tile's own picture. Instances, Z, cutout,
//! light and fog stay the tile draw's own. Open water moves with the clock of
//! the machine; nothing reaches `sim/`, a save, a replay or the network.
//!
//! The folder ([`load`]):
//! - `plans_<name>.tsv`: a line for each tile, `<hash>`, `x`, `y`, `width`,
//!   `height` in `plans_<name>.png`, and up to three material names, between
//!   tabs and commas. The hash is the tile's `hd_terrain::tile_hash`. A fourth
//!   name takes the weight the other three leave, or, after a `+`, grains
//!   the tile's own picture there. Lines
//!   `!deep`, `!middle` and `!shallow` give the water's colours.
//! - `plans_<name>.png`: RGBA, the weights of the three materials and the
//!   shade over 2. The material `water` weighs its depth; `sea` is the open
//!   water covering that much of the ground; `shallows` keeps the tile's own
//!   picture of water and lets waves of that strength pass over it.
//! - `<material>.png` (or `.webp`): a seamless 2048x2048 picture of 512x512
//!   world pixels, RGB in encoded colour and the height in alpha.
//! - `waves.png`: 1024x1024, the sea's slopes and height and slow noise.
//!
//! Not in the browser build: its GPU handles stay on one thread, and this
//! loads on others.
#![cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, reason = "nothing loads in the browser build")
)]

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};

use super::batch::{GroundPipeline, SpriteInstance};
use crate::util::time::Instant;

/// Texels along a material's side, and the levels it is stored with.
const MATERIAL_SIDE: u32 = 2048;
const MATERIAL_LEVELS: u32 = 10;
/// Texels along the waves picture's side.
const WAVES_SIDE: u32 = 1024;
const WAVES_LEVELS: u32 = 9;
/// World pixels a material's picture covers (`GROUND_PERIOD` in the shader).
const PERIOD: f32 = 512.0;
/// Materials one map can show: far more than a theater has.
const MAX_MATERIALS: usize = 32;
/// The ids page's marks beside material layers, as the shader reads them.
const WATER: u8 = 254;
const SEA: u8 = 253;
const SHALLOWS: u8 = 252;
const NONE: u8 = 255;
/// Added to a layer whose material only grains the tile's own picture.
const GRAIN: u8 = 128;
/// The water moves this many times a second: each step draws the kept
/// ground (`app::terrain_picture`) again.
const STEPS_PER_SECOND: f64 = 30.0;

/// The camera zoom at which the materials have faded into the tiles
/// (`GROUND_MIN_ZOOM` in the shader): at it or further out, a map's preview
/// among them, nothing is loaded and the plain ground draws.
pub const MIN_ZOOM: f32 = 0.30;

const MAX_LIST_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SHEET_BYTES: u64 = 64 * 1024 * 1024;

/// `hd_ground.wgsl`'s `GroundParams`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    info: [f32; 4],
    drift: [f32; 4],
    /// Deep, middle and shallow water.
    water: [[f32; 4]; 3],
}

impl Params {
    fn new(plan_per_id: u32, water: [[f32; 3]; 3]) -> Self {
        Self {
            info: [
                0.0,
                plan_per_id as f32,
                MATERIAL_SIDE as f32 / PERIOD,
                WAVES_SIDE as f32 / PERIOD,
            ],
            drift: [0.0; 4],
            water: water.map(|[r, g, b]| [r, g, b, 1.0]),
        }
    }

    /// The water `seconds` on: drifts in whole periods, so they never lose
    /// precision however long the match runs.
    fn at(mut self, seconds: f64) -> Self {
        let turn = |speed: f64| (seconds * speed / f64::from(PERIOD)).rem_euclid(1.0) as f32;
        self.info[0] = (seconds * 0.9).rem_euclid(std::f64::consts::TAU) as f32;
        self.drift = [turn(7.0), turn(2.2), turn(-9.0), turn(5.0)];
        self
    }
}

/// One tile's line of a plan list.
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    origin: [u32; 2],
    size: [u32; 2],
    materials: Vec<String>,
}

/// A plan list (`plans_<name>.tsv`).
#[derive(Default)]
struct PlanList {
    tiles: HashMap<u64, Plan>,
    water: [Option<[f32; 3]>; 3],
}

impl PlanList {
    /// Lines that do not read are left out: their tiles keep their pictures.
    fn parse(text: &str) -> Self {
        let mut list = Self::default();
        for line in text.lines() {
            if let Some(setting) = line.strip_prefix('!') {
                list.set(setting);
            } else if let Some((hash, plan)) = Self::tile(line) {
                list.tiles.insert(hash, plan);
            }
        }
        list
    }

    fn set(&mut self, setting: &str) {
        let Some((name, value)) = setting.split_once('\t') else {
            return;
        };
        let slot = match name {
            "deep" => 0,
            "middle" => 1,
            "shallow" => 2,
            _ => return,
        };
        let colour: Option<Vec<f32>> = value.split(',').map(|v| v.trim().parse().ok()).collect();
        self.water[slot] = colour
            .and_then(|colour| <[f32; 3]>::try_from(colour).ok())
            .filter(|colour| colour.iter().all(|c| c.is_finite()));
    }

    fn tile(line: &str) -> Option<(u64, Plan)> {
        let mut fields = line.split('\t');
        let hash = u64::from_str_radix(fields.next()?, 16).ok()?;
        let mut number = || fields.next()?.parse::<u32>().ok();
        let (origin, size) = ([number()?, number()?], [number()?, number()?]);
        let materials: Vec<String> = fields
            .next()?
            .split(',')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        let safe = |name: &str| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        let grain = |(at, name): (usize, &String)| match name.strip_prefix('+') {
            Some(name) => at + 1 == materials.len() && safe(name),
            None => safe(name),
        };
        (!materials.is_empty() && materials.len() <= 4 && materials.iter().enumerate().all(grain))
            .then_some((
                hash,
                Plan {
                    origin,
                    size,
                    materials,
                },
            ))
    }
}

/// The plan page and its ids for a tile atlas page.
struct PlanPage {
    /// RGBA, the atlas page's size.
    weights: Vec<u8>,
    /// The materials' layers (`layers`), a texel per `per_id` atlas
    /// texels each way.
    ids: Vec<u8>,
    per_id: u32,
    /// The layers' names, in order.
    materials: Vec<String>,
    /// Origins of the tiles that show water.
    wet: Vec<[u32; 2]>,
    planned: usize,
}

/// One picture of the atlas page: its origin, size and `tile_hash`.
#[derive(Clone, Copy)]
struct Tile {
    origin: [u32; 2],
    size: [u32; 2],
    hash: u64,
}

impl PlanPage {
    /// Lay `list`'s plans, cut from its `sheet`, over the page at the places
    /// of `tiles`.
    fn lay(page: [u32; 2], tiles: &[Tile], list: &PlanList, sheet: &image::RgbaImage) -> Self {
        // Slots normally start on multiples of 4 (the zoom-out levels'
        // alignment), so the ids need a sixteenth of the texels.
        let per_id = [4u32, 2, 1]
            .into_iter()
            .find(|step| {
                tiles
                    .iter()
                    .all(|tile| tile.origin.iter().all(|at| at % step == 0))
            })
            .unwrap_or(1);
        let id_size = page.map(|side| side.div_ceil(per_id));
        let mut laid = Self {
            weights: vec![0; (page[0] * page[1] * 4) as usize],
            ids: vec![NONE; (id_size[0] * id_size[1] * 4) as usize],
            per_id,
            materials: Vec::new(),
            wet: Vec::new(),
            planned: 0,
        };
        for tile in tiles {
            let Some(plan) = list.tiles.get(&tile.hash) else {
                continue;
            };
            let ([w, h], [px, py]) = (plan.size, plan.origin);
            let fits = |at: u32, side: u32, limit: u32| {
                at.checked_add(side).is_some_and(|end| end <= limit)
            };
            if plan.size != tile.size
                || !fits(px, w, sheet.width())
                || !fits(py, h, sheet.height())
                || !fits(tile.origin[0], w, page[0])
                || !fits(tile.origin[1], h, page[1])
            {
                continue;
            }
            let Some(ids) = laid.layers(&plan.materials) else {
                continue;
            };
            let row = (w * 4) as usize;
            for y in 0..h {
                let from = ((py + y) * sheet.width() + px) as usize * 4;
                let to = ((tile.origin[1] + y) * page[0] + tile.origin[0]) as usize * 4;
                laid.weights[to..to + row].copy_from_slice(&sheet.as_raw()[from..from + row]);
            }
            // The shader reads the id under the slot's first texel.
            let at = tile.origin.map(|at| at / per_id);
            let to = (at[1] * id_size[0] + at[0]) as usize * 4;
            laid.ids[to..to + 4].copy_from_slice(&ids);
            if ids.iter().any(|id| (SHALLOWS..=WATER).contains(id)) {
                laid.wet.push(tile.origin);
            }
            laid.planned += 1;
        }
        laid
    }

    /// The ids of a tile's materials; None past the layers a map can have.
    fn layers(&mut self, names: &[String]) -> Option<[u8; 4]> {
        let mut ids = [NONE; 4];
        for (slot, name) in names.iter().enumerate().take(ids.len()) {
            let (name, grain) = match name.strip_prefix('+') {
                Some(name) => (name, GRAIN),
                None => (name.as_str(), 0),
            };
            // A grain is always the fourth, whatever the count before it.
            let id = &mut ids[if grain == 0 { slot } else { 3 }];
            let wet = match name {
                "water" => Some(WATER),
                "sea" => Some(SEA),
                "shallows" => Some(SHALLOWS),
                _ => None,
            };
            *id = if let Some(wet) = wet {
                wet
            } else if let Some(at) = self.materials.iter().position(|known| known == name) {
                at as u8 + grain
            } else if self.materials.len() < MAX_MATERIALS {
                self.materials.push(name.to_owned());
                (self.materials.len() - 1) as u8 + grain
            } else {
                return None;
            };
        }
        Some(ids)
    }
}

/// `side`x`side` RGBA texels and their next levels, each the rounded average
/// of the 2x2 it covers.
fn with_levels(base: Vec<u8>, side: u32, levels: u32) -> Vec<Vec<u8>> {
    let mut chain = vec![base];
    let mut side = side as usize;
    for _ in 1..levels {
        let last = chain.last().map_or(&[][..], Vec::as_slice);
        let (half, row) = (side / 2, side * 4);
        let mut next = Vec::with_capacity(half * half * 4);
        for y in 0..half {
            let (top, bottom) = last[2 * y * row..(2 * y + 2) * row].split_at(row);
            let (top, bottom) = (top.as_chunks::<8>().0, bottom.as_chunks::<8>().0);
            for (a, b) in top.iter().zip(bottom) {
                for c in 0..4 {
                    let sum = u32::from(a[c])
                        + u32::from(a[c + 4])
                        + u32::from(b[c])
                        + u32::from(b[c + 4]);
                    next.push(((sum + 2) / 4) as u8);
                }
            }
        }
        chain.push(next);
        side = half;
    }
    chain
}

/// The plan list of the pack that knows the most of `tiles`, and its sheet.
fn best_list(dir: &Path, tiles: &[Tile]) -> Option<(PlanList, image::RgbaImage)> {
    let mut best: Option<(usize, PlanList, std::path::PathBuf)> = None;
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "tsv")
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("plans_"))
        })
        .collect();
    files.sort();
    for path in files {
        let Ok(bytes) = crate::util::content_crypt::read_bounded(&path, MAX_LIST_BYTES) else {
            continue;
        };
        let list = PlanList::parse(&String::from_utf8_lossy(&bytes));
        let known = tiles
            .iter()
            .filter(|tile| list.tiles.contains_key(&tile.hash))
            .count();
        if known > best.as_ref().map_or(0, |(most, ..)| *most) {
            best = Some((known, list, path));
        }
    }
    let (_, list, path) = best?;
    let sheet = super::hd_loader::resolve(&path.with_extension("png"))?;
    let bytes = crate::util::content_crypt::read_bounded(&sheet, MAX_SHEET_BYTES).ok()?;
    let header = crate::assets::picture_file::PictureHeader::read(&bytes).ok()?;
    let (w, h) = (header.width, header.height);
    if header.frames != 1 || u64::from(w) * u64::from(h) > MAX_SHEET_BYTES / 4 {
        return None;
    }
    let pixels = super::hd_loader::decode_picture(&bytes, [w, h])?;
    let sheet = image::RgbaImage::from_raw(w, h, pixels)?;
    Some((list, sheet))
}

/// What the ground draw binds, once it is all on the GPU.
struct Ready {
    pipeline: GroundPipeline,
    binding: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    params: Params,
    wet: Vec<[u32; 2]>,
}

/// Everything the loading thread works from.
struct Request {
    device: wgpu::Device,
    queue: wgpu::Queue,
    maker: super::batch::GroundPipelineMaker,
    dir: std::path::PathBuf,
    page: [u32; 2],
    tiles: Vec<Tile>,
}

fn material_mip_bias(layers: u32) -> u32 {
    u32::from(layers > 8)
}

/// Read the pack's ground for `request`'s page and put it on the GPU.
#[cfg(not(target_arch = "wasm32"))]
fn load(request: &Request) -> Option<Ready> {
    let started = Instant::now();
    let Request {
        device,
        queue,
        dir,
        page,
        tiles,
        ..
    } = request;
    let (list, sheet) = best_list(dir, tiles)?;
    let mut laid = PlanPage::lay(*page, tiles, &list, &sheet);
    drop(sheet);
    laid.wet.sort_unstable();
    let layers = laid.materials.len() as u32;
    if laid.planned == 0 || layers > device.limits().max_texture_array_layers {
        return None;
    }
    let texture = |label, [width, height]: [u32; 2], depth, levels, format| {
        device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: depth,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    };
    let write =
        |texture: &wgpu::Texture, level, layer, [width, height]: [u32; 2], texels: &[u8]| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: level,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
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
        };
    let unorm = wgpu::TextureFormat::Rgba8Unorm;
    let id_size = page.map(|side| side.div_ceil(laid.per_id));
    let plan = texture("HD ground plan", *page, 1, 1, unorm);
    write(&plan, 0, 0, *page, &laid.weights);
    let ids = texture(
        "HD ground ids",
        id_size,
        1,
        1,
        wgpu::TextureFormat::Rgba8Uint,
    );
    write(&ids, 0, 0, id_size, &laid.ids);

    // At most eight full-resolution layers or 32 half-resolution ones
    // occupy about 171 MiB with mips. Keep the same world-space period.
    let skip = material_mip_bias(layers);
    let side = MATERIAL_SIDE >> skip;
    let materials = texture(
        "HD ground materials",
        [side; 2],
        layers.max(1),
        MATERIAL_LEVELS - skip,
        unorm,
    );
    let read_layer = |layer: usize, name: &str| {
        let path = dir.join(format!("{name}.png"));
        let base = super::hd_loader::read_picture(&path, [MATERIAL_SIDE; 2])?;
        let chain = with_levels(base, MATERIAL_SIDE, MATERIAL_LEVELS);
        for (level, texels) in chain.iter().skip(skip as usize).enumerate() {
            write(&materials, level as u32, layer as u32, [side >> level; 2], texels);
        }
        Some(())
    };
    // This loader already runs off the frame thread. Keep just one other
    // decoder active so peak CPU memory is independent of the layer count.
    for (pair, names) in laid.materials.chunks(2).enumerate() {
        std::thread::scope(|scope| {
            let read = &read_layer;
            let other = names.get(1).map(|name| scope.spawn(move || read(2 * pair + 1, name)));
            let first = read_layer(2 * pair, &names[0]);
            if let Some(reader) = other {
                reader.join().ok()??;
            }
            first
        })?;
    }
    let waves_size = [WAVES_SIDE; 2];
    let waves = texture("HD ground waves", waves_size, 1, WAVES_LEVELS, unorm);
    let base = super::hd_loader::read_picture(&dir.join("waves.png"), waves_size)?;
    for (level, texels) in with_levels(base, WAVES_SIDE, WAVES_LEVELS)
        .iter()
        .enumerate()
    {
        write(&waves, level as u32, 0, [WAVES_SIDE >> level; 2], texels);
    }

    let mut params = Params::new(
        laid.per_id,
        [
            list.water[0].unwrap_or([0.205, 0.255, 0.375]),
            list.water[1].unwrap_or([0.235, 0.43, 0.455]),
            list.water[2].unwrap_or([0.56, 0.66, 0.52]),
        ],
    );
    params.info[2] = side as f32 / PERIOD;
    let uniform = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("HD ground params"),
        size: std::mem::size_of::<Params>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&params));
    let sampler = |label, mode| {
        device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            address_mode_u: mode,
            address_mode_v: mode,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        })
    };
    let clamped = sampler("HD ground plan sampler", wgpu::AddressMode::ClampToEdge);
    let repeat = sampler("HD ground sampler", wgpu::AddressMode::Repeat);
    let view = |texture: &wgpu::Texture| texture.create_view(&Default::default());
    let array = materials.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let pipeline = request.maker.make(device)?;
    let binding = pipeline.bind(
        device,
        [&view(&plan), &view(&ids), &array, &view(&waves)],
        [&clamped, &repeat],
        &uniform,
    );
    log::info!(
        "HD art ground: {} of {} tiles from {layers} materials ({}), {:.0} ms",
        laid.planned,
        tiles.len(),
        laid.materials.join(" "),
        started.elapsed().as_secs_f64() * 1000.0
    );
    Some(Ready {
        pipeline,
        binding,
        uniform,
        params,
        wet: laid.wet,
    })
}

enum Stage {
    /// The page's pictures, until the ground is first asked for.
    Waiting(Vec<Tile>),
    Loading(Receiver<Option<Ready>>),
    Ready(Box<Ready>),
    /// The pack has no ground for this map, or it did not load.
    Nothing,
}

/// A tile atlas's HD ground. Loads on threads the first frame HD art is on;
/// the tiles' own pictures draw until it is ready.
pub struct HdGround {
    page: [u32; 2],
    stage: Stage,
    on: bool,
    started: Instant,
    /// The water's step drawn, and a count of the pictures the ground had.
    step: u64,
    generation: u64,
    /// Whether the last ground drawn showed water.
    wet: AtomicBool,
}

/// `VERA20K_HD_GROUND_TIME=<seconds>` holds the water there, and `run` lets
/// it move where it is held otherwise: a capture (`hd_art::read_at_once`)
/// holds it at 0, so equal captures are equal.
fn held_time() -> Option<f64> {
    static TIME: std::sync::OnceLock<Option<f64>> = std::sync::OnceLock::new();
    *TIME.get_or_init(|| match std::env::var("VERA20K_HD_GROUND_TIME") {
        Ok(text) if text.trim() == "run" => None,
        Ok(text) => text
            .trim()
            .parse()
            .ok()
            .filter(|seconds: &f64| seconds.is_finite()),
        Err(_) => super::hd_art::read_at_once().then_some(0.0),
    })
}

impl HdGround {
    /// The ground of the page `rgba` (`page` texels) holding `pictures`
    /// (origins and sizes); None without the pack's `ground` folder, and
    /// where HD art never draws (`hd_art::twins_on`).
    pub fn new(
        device: &wgpu::Device,
        rgba: &[u8],
        page: [u32; 2],
        pictures: &[([u32; 2], [u32; 2])],
    ) -> Option<Self> {
        if cfg!(target_arch = "wasm32")
            || super::gpu::webgl_fallback(device)
            || !super::hd_art::pack_available()
            || !Self::dir()?.is_dir()
        {
            return None;
        }
        let mut texels = Vec::new();
        let tiles = pictures
            .iter()
            .map(|&(origin, size)| {
                texels.clear();
                for y in origin[1]..origin[1] + size[1] {
                    let from = (y * page[0] + origin[0]) as usize * 4;
                    texels.extend_from_slice(&rgba[from..from + size[0] as usize * 4]);
                }
                let hash = super::hd_terrain::tile_hash(size[0], size[1], &texels);
                Tile { origin, size, hash }
            })
            .collect();
        Some(Self {
            page,
            stage: Stage::Waiting(tiles),
            on: false,
            started: Instant::now(),
            step: 0,
            generation: 0,
            wet: AtomicBool::new(false),
        })
    }

    /// The ground of the pack folder `dir`, loaded here and now and on.
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub fn loaded(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &super::batch::BatchRenderer,
        dir: &Path,
        page: [u32; 2],
        tiles: &[([u32; 2], [u32; 2], u64)],
    ) -> Option<Self> {
        let ready = load(&Request {
            device: device.clone(),
            queue: queue.clone(),
            maker: batch.ground_pipeline_maker(),
            dir: dir.to_path_buf(),
            page,
            tiles: tiles
                .iter()
                .map(|&(origin, size, hash)| Tile { origin, size, hash })
                .collect(),
        })?;
        Some(Self {
            page,
            stage: Stage::Ready(Box::new(ready)),
            on: true,
            started: Instant::now(),
            step: 0,
            generation: 1,
            wet: AtomicBool::new(false),
        })
    }

    fn dir() -> Option<std::path::PathBuf> {
        super::hd_art::pack_subdir("ground")
    }

    /// Whether this frame's ground draws from the materials (`on`: HD art is
    /// on), once a frame before it draws: starts the loading, takes what it
    /// made, and moves the water on.
    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &super::batch::BatchRenderer,
        on: bool,
    ) {
        if on && let Stage::Waiting(tiles) = &mut self.stage {
            let tiles = std::mem::take(tiles);
            self.stage = Self::start(device, queue, batch, self.page, tiles);
        }
        if let Stage::Loading(finished) = &self.stage {
            let taken = if super::hd_art::read_at_once() {
                finished.recv().map_err(|_| TryRecvError::Disconnected)
            } else {
                finished.try_recv()
            };
            self.stage = match taken {
                Ok(Some(ready)) => {
                    self.generation += 1;
                    self.step = u64::MAX;
                    self.wet.store(true, Ordering::Relaxed);
                    Stage::Ready(Box::new(ready))
                }
                Ok(None) | Err(TryRecvError::Disconnected) => Stage::Nothing,
                Err(TryRecvError::Empty) => return,
            };
        }
        if on != self.on {
            self.on = on;
            self.generation += 1;
        }
        if on && let Stage::Ready(ready) = &self.stage {
            let seconds = held_time().unwrap_or_else(|| self.started.elapsed().as_secs_f64());
            let step = (seconds * STEPS_PER_SECOND) as u64;
            if step != self.step && self.wet.load(Ordering::Relaxed) && !ready.wet.is_empty() {
                self.step = step;
                self.generation += 1;
                let params = ready.params.at(step as f64 / STEPS_PER_SECOND);
                queue.write_buffer(&ready.uniform, 0, bytemuck::bytes_of(&params));
            }
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn start(
        _device: &wgpu::Device,
        _queue: &wgpu::Queue,
        _batch: &super::batch::BatchRenderer,
        _page: [u32; 2],
        _tiles: Vec<Tile>,
    ) -> Stage {
        Stage::Nothing
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn start(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &super::batch::BatchRenderer,
        page: [u32; 2],
        tiles: Vec<Tile>,
    ) -> Stage {
        let Some(dir) = Self::dir() else {
            return Stage::Nothing;
        };
        let request = Request {
            device: device.clone(),
            queue: queue.clone(),
            maker: batch.ground_pipeline_maker(),
            dir,
            page,
            tiles,
        };
        let (done, finished) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("HD ground reader".to_owned())
            .spawn(move || {
                let _ = done.send(load(&request));
            });
        match spawned {
            Ok(_) => Stage::Loading(finished),
            Err(error) => {
                log::warn!("HD art ground: no reader thread: {error}");
                Stage::Nothing
            }
        }
    }

    /// The pipeline and binding the ground draws with this frame, if it draws
    /// from the materials.
    pub fn draw(&self) -> Option<(&wgpu::RenderPipeline, &wgpu::BindGroup)> {
        match &self.stage {
            Stage::Ready(ready) if self.on => Some((ready.pipeline.pipeline(), &ready.binding)),
            _ => None,
        }
    }

    /// A number that changes whenever [`Self::draw`]'s pixels would.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Note whether `tiles`, the ground this frame shows, has water: only
    /// then does the next frame move it on. `page` is the atlas's size.
    pub fn see(&self, tiles: &[SpriteInstance]) {
        let Stage::Ready(ready) = &self.stage else {
            return;
        };
        if !self.on || ready.wet.is_empty() {
            return;
        }
        let page = self.page.map(|side| side as f32);
        let wet = tiles.iter().any(|tile| {
            let origin = [0, 1].map(|axis| (tile.uv_origin[axis] * page[axis]).round() as u32);
            ready.wet.binary_search(&origin).is_ok()
        });
        self.wet.store(wet, Ordering::Relaxed);
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    const LIST: &str = "!deep\t0.1,0.2,0.3\n!shallow\tnot,a,colour\n\
        00000000000000aa\t0\t0\t4\t2\tgrass,sand\n\
        00000000000000bb\t4\t0\t4\t2\tsand,water\n\
        broken line\n00000000000000cc\t0\t0\t4\t2\t../secret\n";

    #[test]
    fn material_arrays_stay_within_the_texture_budget() {
        for layers in 1..=MAX_MATERIALS as u32 {
            let skip = material_mip_bias(layers);
            let bytes: u64 = (skip..MATERIAL_LEVELS)
                .map(|level| u64::from(MATERIAL_SIDE >> level).pow(2) * 4 * u64::from(layers))
                .sum();
            assert!(bytes <= 171 << 20);
        }
    }

    /// The ground's shader is the tile shader with the materials called in.
    #[test]
    fn the_ground_shader_validates() {
        let source =
            crate::render::tactical_shader::world_source(&crate::render::batch::ground_shader());
        assert!(source.contains("color = ground_over("));
        assert!(source.contains(&format!("GROUND_MIN_ZOOM: f32 = {MIN_ZOOM:.2};")));
        let module = naga::front::wgsl::parse_str(&source).expect("the ground shader parses");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("the ground shader validates");
    }

    /// Lines that do not read, and material names that are paths, are left
    /// out; the colours that read are taken.
    #[test]
    fn a_plan_list_keeps_only_lines_that_read() {
        let list = PlanList::parse(LIST);
        assert_eq!(list.tiles.len(), 2);
        assert_eq!(list.tiles[&0xbb].materials, ["sand", "water"]);
        assert_eq!(list.water, [Some([0.1, 0.2, 0.3]), None, None]);
    }

    /// Each known tile gets its plan at its own place, and ids that name its
    /// materials' layers; an unknown tile, or one of another size, none.
    #[test]
    fn plans_land_at_their_tiles() {
        let list = PlanList::parse(LIST);
        let mut sheet = image::RgbaImage::new(8, 2);
        for (x, _, pixel) in sheet.enumerate_pixels_mut() {
            pixel.0 = [x as u8 + 1, 0, 0, 128];
        }
        let tile = |origin, size, hash| Tile { origin, size, hash };
        let tiles = [
            tile([0, 0], [4, 2], 0xaa),
            tile([8, 0], [4, 2], 0xbb),
            tile([0, 4], [4, 2], 0xdd),
            tile([8, 4], [2, 2], 0xaa),
        ];
        let laid = PlanPage::lay([16, 8], &tiles, &list, &sheet);
        assert_eq!((laid.per_id, laid.planned), (4, 2));
        assert_eq!(laid.materials, ["grass", "sand"]);
        assert_eq!(laid.ids[..4], [0, 1, NONE, NONE]);
        assert_eq!(laid.ids[2 * 4..3 * 4], [1, WATER, NONE, NONE]);
        assert!(laid.ids[4 * 4..].iter().all(|&id| id == NONE));
        assert_eq!(laid.weights[8 * 4], 5);
        assert_eq!(laid.weights[4 * 16 * 4], 0);
        assert_eq!(laid.wet, [[8, 0]]);
    }

    /// A fourth plain material is a layer; one after `+` marks its layer as
    /// grain, always in the fourth place.
    #[test]
    fn a_fourth_material_fills_or_grains() {
        let list = PlanList::parse(
            "00000000000000aa\t0\t0\t4\t4\ta,b,water,c\n\
             00000000000000bb\t0\t0\t4\t4\ta,+c\n\
             00000000000000cc\t0\t0\t4\t4\t+c,a\n\
             00000000000000dd\t0\t0\t4\t4\ta,b,c,d,e\n\
             00000000000000ee\t0\t0\t4\t4\ta,+\n",
        );
        assert_eq!(list.tiles.len(), 2);
        let sheet = image::RgbaImage::new(4, 4);
        let tile = |x, hash| Tile {
            origin: [x, 0],
            size: [4, 4],
            hash,
        };
        let laid = PlanPage::lay([8, 4], &[tile(0, 0xaa), tile(4, 0xbb)], &list, &sheet);
        assert_eq!(laid.materials, ["a", "b", "c"]);
        assert_eq!(laid.ids, [0, 1, WATER, 2, 0, NONE, NONE, GRAIN + 2]);
    }

    /// The three kinds of water are marks, not layers, and all of them move.
    #[test]
    fn every_kind_of_water_is_wet() {
        let list = PlanList::parse(
            "00000000000000aa\t0\t0\t4\t4\tsand,sea,shallows\n\
             00000000000000bb\t0\t0\t4\t4\tsand,+sand\n",
        );
        let sheet = image::RgbaImage::new(4, 4);
        let tile = |x, hash| Tile {
            origin: [x, 0],
            size: [4, 4],
            hash,
        };
        let laid = PlanPage::lay([8, 4], &[tile(0, 0xaa), tile(4, 0xbb)], &list, &sheet);
        assert_eq!(laid.ids[..4], [0, SEA, SHALLOWS, NONE]);
        assert_eq!((laid.materials.len(), laid.wet), (1, vec![[0, 0]]));
    }

    /// Every level averages the one before, down to the last.
    #[test]
    fn levels_average_the_texels_they_cover() {
        let base = (0..4 * 4 * 4).map(|i| (i / 4) as u8 * 10).collect();
        let chain = with_levels(base, 4, 3);
        assert_eq!(chain.iter().map(Vec::len).collect::<Vec<_>>(), [64, 16, 4]);
        assert_eq!(chain[1][0], 25);
        assert_eq!(chain[2][0], 75);
    }

    /// The drift stays inside one period however long a match runs.
    #[test]
    fn the_water_drifts_within_a_period() {
        let params = Params::new(4, [[0.0; 3]; 3]);
        for seconds in [0.0, 1.0, 86_400.0 * 30.0] {
            let now = params.at(seconds);
            assert!(now.drift.iter().all(|turn| (0.0..=1.0).contains(turn)));
            assert!((0.0..=std::f32::consts::TAU).contains(&now.info[0]));
        }
        assert_ne!(params.at(1.0), params.at(2.0));
    }
}
