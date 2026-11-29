//! The browser build's picture budget: the sprite atlas's picture pages
//! (`render::picture_atlas`, `render::picture_zoom`) within a fixed number of
//! GPU bytes, however long the match runs. A phone's tab counts its WebGL
//! textures towards its memory limit, and a match keeps showing new object
//! types and house colours, whose picture frames were added on pages of
//! their own and never freed.
//!
//! The pages are a pool of fixed-size pages ([`PAGE_SIDE`] texels square,
//! one texel a game pixel, with the zoom-out mip level), each with a house
//! layer or without one, within the budget ([`DEFAULT_BUDGET_MB`], or the
//! page's `picture_budget_mb=` query parameter). Every picture frame the
//! atlas takes goes onto a page while the budget allows; once it is full,
//! the page drawn longest ago (not in this frame or the last) is emptied and
//! reused, its frames back to "not on a page". A frame not on a page keeps
//! its keys' entries, every offset and size as they were, on a blank page
//! (index 0 throughout, so it draws nothing); drawing it
//! ([`PictureBudget::drawn`], from `SpriteAtlas::get`) asks for it, and the
//! frame's hook ([`PictureBudget::frame`], from
//! `SpriteAtlas::stream_pictures`) draws the frames asked for again from
//! their files (`picture_atlas::redraw_page_sprites`), first asked first
//! served, within a few milliseconds and bytes a frame, and puts them back
//! on a page: they draw again a frame or two after they were first missed.
//! SHP and voxel pages are not part of it.

// The host builds this module only for its tests, which take the
// bookkeeping without the GPU side.
#![cfg_attr(
    not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")),
    allow(dead_code)
)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use super::{PictureFramePlace, ShpSpriteEntry, ShpSpriteKey};
use crate::render::picture_atlas::{PAGE_GAP, PictureFrameId, ZOOM_OUT_LEVELS};

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
use {
    super::SpriteAtlasPage,
    crate::render::batch::{BatchRenderer, BatchTexture},
    crate::render::picture_atlas::{PageSprite, PictureBytes, PictureFile, PicturePage},
    crate::render::picture_zoom::PictureHdPage,
    crate::util::time::Instant,
    std::collections::HashSet,
    std::time::Duration,
};

/// The pages' GPU bytes without a `picture_budget_mb=` query parameter:
/// five or six pages, which the screen of a phone at one render pixel per
/// CSS pixel draws from (wasm and GPU memory share an iPhone tab's 2 GiB).
const DEFAULT_BUDGET_MB: u64 = 160;
/// A page's side in texels (game pixels): 24 MiB without a house layer,
/// 34 MiB with one (mips and index plane included), so an eviction frees a
/// small part of the budget. A larger frame draws nothing.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const PAGE_SIDE: u32 = crate::render::picture_atlas::BROWSER_PAGE_SIDE;
/// A page's mip levels: one texel a game pixel and the zoom-out level
/// (`picture_atlas::page_levels(1)`).
const LEVELS: u32 = 1 + ZOOM_OUT_LEVELS;
/// Texel bytes of frames drawn in again a frame, and the time their reads
/// may take: past either, the frames still asked for wait for the next
/// frame. One file is always read.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const UPLOAD_BYTES_PER_FRAME: u64 = 8 << 20;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const SERVICE_TIME: Duration = Duration::from_millis(4);
/// Frames between two summaries in the log.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const SUMMARY_FRAMES: u64 = 600;
/// Frames no frame is drawn in again after one found no room: every page
/// was drawn in the last two frames, so what is on screen is more than the
/// budget, and reading files again each frame would gain nothing.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
const NO_ROOM_FRAMES: u64 = 30;

/// The budget in bytes: the page's `picture_budget_mb=` query parameter,
/// else [`DEFAULT_BUDGET_MB`].
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(super) fn budget_bytes() -> u64 {
    let from_query = || -> Option<u64> {
        let get = |target: &wasm_bindgen::JsValue, name: &str| {
            js_sys::Reflect::get(target, &wasm_bindgen::JsValue::from_str(name)).ok()
        };
        let location = get(js_sys::global().as_ref(), "location")?;
        let search = get(&location, "search")?.as_string()?;
        search
            .trim_start_matches('?')
            .split('&')
            .find_map(|pair| pair.strip_prefix("picture_budget_mb=")?.parse().ok())
    };
    let megabytes = from_query().unwrap_or(DEFAULT_BUDGET_MB);
    log::info!(
        "Picture budget: {megabytes} MiB of picture pages {PAGE_SIDE}x{PAGE_SIDE} texels \
         (picture_budget_mb= sets it)"
    );
    megabytes << 20
}

/// The game pixels a frame of `size` takes on a page: its rectangle,
/// [`PAGE_GAP`] around it, rounded up to whole texels of the last mip
/// level, so every level's rectangle is whole and no level's filtering
/// reaches a neighbour.
fn tile_extent(size: [u32; 2]) -> [u32; 2] {
    size.map(|side| (side + 2 * PAGE_GAP).next_multiple_of(1 << ZOOM_OUT_LEVELS))
}

/// A page's texture bytes, as `PictureHdPage::empty_with` makes it: the
/// colour (4 bytes a texel) and, with `house`, the house layer (2) with
/// their [`LEVELS`] levels, and the level-0 index plane (1).
fn page_bytes(side: u32, house: bool) -> u64 {
    let side = u64::from(side);
    let texels: u64 = (0..LEVELS).map(|level| (side >> level).max(1).pow(2)).sum();
    texels * if house { 6 } else { 4 } + side * side
}

/// Shelf placement in game pixels on a square page `side` wide: rows left
/// to right, a new row under the tallest of the last.
struct Shelf {
    side: u32,
    x: u32,
    y: u32,
    row: u32,
}

impl Shelf {
    fn new(side: u32) -> Self {
        Self {
            side,
            x: 0,
            y: 0,
            row: 0,
        }
    }

    fn alloc(&mut self, [width, height]: [u32; 2]) -> Option<[u32; 2]> {
        if width > self.side || height > self.side {
            return None;
        }
        if self.x + width > self.side {
            (self.x, self.y, self.row) = (0, self.y + self.row, 0);
        }
        if self.y + height > self.side {
            return None;
        }
        let at = [self.x, self.y];
        self.x += width;
        self.row = self.row.max(height);
        Some(at)
    }
}

/// One page of the pool, apart from its textures.
struct PoolPage {
    house: bool,
    shelf: Shelf,
    /// The frames on it, by [`PictureBudget`] slot.
    slots: Vec<u32>,
    /// The hook clock when a frame on it was last drawn or placed.
    used: AtomicU64,
    /// Its index among the sprite atlas's pages, once it has textures.
    atlas_page: Option<usize>,
}

impl PoolPage {
    fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }
}

/// What [`Pool::place`] did.
#[derive(Debug, Default, PartialEq, Eq)]
struct Placement {
    /// The pool page and the tile's corner on it, in game pixels; None when
    /// no page has room (or the tile is larger than a page).
    place: Option<(usize, [u32; 2])>,
    /// The page is new: its textures are to be made (at its atlas page,
    /// when it took one a removed page left, else at a new one).
    created: bool,
    /// The frames on the pages emptied for room: no longer on a page.
    evicted: Vec<u32>,
    /// Pages emptied for room.
    emptied: usize,
    /// The atlas pages of pages taken out of the pool for room (they were
    /// of the other kind): their textures go.
    removed: Vec<usize>,
}

/// The picture pages' bookkeeping, apart from their textures: each page's
/// kind, shelf, frames and last use, within a byte budget.
struct Pool {
    /// None for a page taken out of the pool.
    pages: Vec<Option<PoolPage>>,
    budget: u64,
    /// A page's side in texels.
    side: u32,
    /// The atlas pages of pages taken out, for the next new pages.
    free_atlas: Vec<usize>,
}

impl Pool {
    fn new(budget: u64, side: u32) -> Self {
        Self {
            pages: Vec::new(),
            budget,
            side,
            free_atlas: Vec::new(),
        }
    }

    fn fits(&self, extent: [u32; 2]) -> bool {
        extent.iter().all(|&side| side <= self.side)
    }

    fn live(&self) -> impl Iterator<Item = &PoolPage> {
        self.pages.iter().flatten()
    }

    fn bytes(&self) -> u64 {
        self.live()
            .map(|page| page_bytes(self.side, page.house))
            .sum()
    }

    /// A place for a tile of `extent` game pixels (with a house layer when
    /// `house`) at hook `frame`: a page of its kind with room; else a new
    /// page while the budget allows and an atlas page is left (`can_grow`,
    /// or one a removed page left); else the page drawn longest ago, not in
    /// this or the last frame, emptied: reused when it is of the tile's
    /// kind, else taken out of the pool and the search goes on. The pages
    /// in the pool never pass the budget.
    fn place(&mut self, house: bool, extent: [u32; 2], frame: u64, can_grow: bool) -> Placement {
        let mut placement = Placement::default();
        if !self.fits(extent) {
            return placement;
        }
        for (index, page) in self.pages.iter_mut().enumerate() {
            if let Some(page) = page
                && page.house == house
                && let Some(at) = page.shelf.alloc(extent)
            {
                page.used.store(frame, Ordering::Relaxed);
                placement.place = Some((index, at));
                return placement;
            }
        }
        let new_bytes = page_bytes(self.side, house);
        loop {
            if self.bytes() + new_bytes <= self.budget && (can_grow || !self.free_atlas.is_empty())
            {
                let mut page = PoolPage {
                    house,
                    shelf: Shelf::new(self.side),
                    slots: Vec::new(),
                    used: AtomicU64::new(frame),
                    atlas_page: self.free_atlas.pop(),
                };
                // It fits an empty page (checked above).
                let at = page.shelf.alloc(extent).unwrap_or([0, 0]);
                let index = match self.pages.iter().position(Option::is_none) {
                    Some(index) => {
                        self.pages[index] = Some(page);
                        index
                    }
                    None => {
                        self.pages.push(Some(page));
                        self.pages.len() - 1
                    }
                };
                placement.place = Some((index, at));
                placement.created = true;
                return placement;
            }
            let Some(victim) = self
                .pages
                .iter()
                .enumerate()
                .filter_map(|(index, page)| Some((index, page.as_ref()?.used())))
                .filter(|&(_, used)| used + 2 <= frame)
                .min_by_key(|&(_, used)| used)
                .map(|(index, _)| index)
            else {
                return placement;
            };
            placement.emptied += 1;
            let side = self.side;
            let Some(page) = self.pages[victim].as_mut() else {
                return placement;
            };
            placement.evicted.append(&mut page.slots);
            if page.house == house {
                page.shelf = Shelf::new(side);
                page.used.store(frame, Ordering::Relaxed);
                let at = page.shelf.alloc(extent).unwrap_or([0, 0]);
                placement.place = Some((victim, at));
                return placement;
            }
            if let Some(atlas_page) = self.pages[victim].take().and_then(|page| page.atlas_page) {
                self.free_atlas.push(atlas_page);
                placement.removed.push(atlas_page);
            }
        }
    }
}

/// One picture frame the atlas holds.
struct Slot {
    id: PictureFrameId,
    /// Its drawn rectangle on its canvas, in game pixels.
    origin: [u32; 2],
    size: [u32; 2],
    /// Every key drawn from it.
    keys: Vec<ShpSpriteKey>,
    /// Asked for since the last hook.
    wanted: AtomicBool,
    /// Its pool page while it is on one.
    page: Option<usize>,
    /// It cannot be drawn again: its keys draw nothing for good.
    failed: bool,
}

/// What happened since the last summary.
#[derive(Default)]
struct Stats {
    misses: u64,
    drawn_in: u64,
    reads: u64,
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    read_time: Duration,
    emptied: u64,
    evicted: u64,
    waited: u64,
    no_room: u64,
}

/// A frame placed on a page: its atlas page and UV rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Resident {
    page: u8,
    uv_origin: [f32; 2],
    uv_size: [f32; 2],
}

/// The sprite atlas parts the budget changes: its pages, which of them are
/// RGBA pages, its entries and its picture frames' places.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(super) struct AtlasParts<'a> {
    pub pages: &'a mut Vec<SpriteAtlasPage>,
    pub picture_pages: &'a mut HashSet<usize>,
    pub entries: &'a mut HashMap<ShpSpriteKey, ShpSpriteEntry>,
    pub frames: &'a mut HashMap<PictureFrameId, Option<PictureFramePlace>>,
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(super) struct Gpu<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub batch: &'a BatchRenderer,
}

/// The picture frames, their keys and their pages, owned by the sprite
/// atlas.
pub(super) struct PictureBudget {
    pool: Pool,
    slots: Vec<Slot>,
    slot_index: HashMap<PictureFrameId, u32>,
    keys: HashMap<ShpSpriteKey, u32>,
    /// The pool page of each atlas page that is one.
    atlas_pool: Vec<Option<usize>>,
    /// Slots [`Self::drawn`] found not on a page since the last hook.
    demand: Mutex<Vec<u32>>,
    /// The blank page every frame not on a page names.
    blank: Option<u8>,
    /// Hooks so far: the clock of the pages' last use.
    frame: u64,
    /// No frame is drawn in again before this hook.
    no_room_until: u64,
    stats: Stats,
    /// Each frame's file, to draw it again from.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    sources: HashMap<PictureFile, (PictureBytes, Option<[u32; 2]>)>,
    /// The textures of each pool page.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    gpu: Vec<Option<PictureHdPage>>,
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    blank_texture: Option<BatchTexture>,
    /// Files whose frames could not be drawn again, logged.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    told_failed: HashSet<String>,
}

impl PictureBudget {
    /// A budget of `budget` bytes of pages `side` texels square.
    pub(super) fn new(budget: u64, side: u32) -> Self {
        Self {
            pool: Pool::new(budget, side),
            slots: Vec::new(),
            slot_index: HashMap::new(),
            keys: HashMap::new(),
            atlas_pool: Vec::new(),
            demand: Mutex::new(Vec::new()),
            blank: None,
            frame: 0,
            no_room_until: 0,
            stats: Stats::default(),
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            sources: HashMap::new(),
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            gpu: Vec::new(),
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            blank_texture: None,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            told_failed: HashSet::new(),
        }
    }

    /// The blank page's index, once there is one.
    pub(super) fn blank(&self) -> Option<u8> {
        self.blank
    }

    /// Frame `id`, drawn in `origin`, `size` on its canvas, as a slot.
    fn add_slot(&mut self, id: &PictureFrameId, origin: [u32; 2], size: [u32; 2]) -> u32 {
        if let Some(&slot) = self.slot_index.get(id) {
            return slot;
        }
        let slot = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
        self.slot_index.insert(id.clone(), slot);
        self.slots.push(Slot {
            id: id.clone(),
            origin,
            size,
            keys: Vec::new(),
            wanted: AtomicBool::new(false),
            page: None,
            failed: false,
        });
        slot
    }

    /// Atlas key `key`, drawn from `frame`, follows the frame on and off
    /// pages.
    pub(super) fn add_key(&mut self, key: &ShpSpriteKey, frame: &PictureFrameId) {
        let Some(&slot) = self.slot_index.get(frame) else {
            return;
        };
        if self.keys.contains_key(key) {
            return;
        }
        self.slots[slot as usize].keys.push(key.clone());
        self.keys.insert(key.clone(), slot);
    }

    /// `key`'s `entry` is drawn this frame: its page was drawn now, or, on
    /// the blank page, its frame is asked for (once until the next hook).
    pub(super) fn drawn(&self, key: &ShpSpriteKey, entry: &ShpSpriteEntry) {
        if self.blank == Some(entry.page) {
            if let Some(&slot) = self.keys.get(key) {
                let it = &self.slots[slot as usize];
                if !it.failed && !it.wanted.swap(true, Ordering::Relaxed) {
                    self.demand
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(slot);
                }
            }
            return;
        }
        if let Some(Some(page)) = self.atlas_pool.get(usize::from(entry.page))
            && let Some(Some(page)) = self.pool.pages.get(*page)
        {
            page.used.store(self.frame, Ordering::Relaxed);
        }
    }

    /// The slots asked for since the last hook, each once, first asked
    /// first; their asks are cleared.
    fn take_demand(&mut self) -> Vec<u32> {
        let demand =
            std::mem::take(&mut *self.demand.lock().unwrap_or_else(PoisonError::into_inner));
        for &slot in &demand {
            self.slots[slot as usize]
                .wanted
                .store(false, Ordering::Relaxed);
        }
        demand
    }

    /// `slots` are no longer on a page: their places and their keys'
    /// entries name the blank page, everything else as it was.
    fn evict(
        &mut self,
        slots: &[u32],
        entries: &mut HashMap<ShpSpriteKey, ShpSpriteEntry>,
        frames: &mut HashMap<PictureFrameId, Option<PictureFramePlace>>,
    ) {
        let Some(blank) = self.blank else {
            return;
        };
        self.stats.evicted += slots.len() as u64;
        for &slot in slots {
            let it = &mut self.slots[slot as usize];
            it.page = None;
            if let Some(Some(place)) = frames.get_mut(&it.id) {
                place.page = blank;
            }
            for key in &it.keys {
                if let Some(entry) = entries.get_mut(key) {
                    entry.page = blank;
                }
            }
        }
    }

    /// `slot` is on pool page `page` with its tile at `at`: its place and its
    /// keys' entries name that page and the frame's rectangle there.
    fn set_resident(
        &mut self,
        slot: u32,
        page: usize,
        at: [u32; 2],
        entries: &mut HashMap<ShpSpriteKey, ShpSpriteEntry>,
        frames: &mut HashMap<PictureFrameId, Option<PictureFramePlace>>,
    ) -> Option<Resident> {
        let side = self.pool.side as f32;
        let pool_page = self.pool.pages.get_mut(page)?.as_mut()?;
        let atlas_page = u8::try_from(pool_page.atlas_page?).ok()?;
        pool_page.slots.push(slot);
        let it = &mut self.slots[slot as usize];
        it.page = Some(page);
        let resident = Resident {
            page: atlas_page,
            uv_origin: at.map(|corner| (corner + PAGE_GAP) as f32 / side),
            uv_size: it.size.map(|length| length as f32 / side),
        };
        if let Some(Some(place)) = frames.get_mut(&it.id) {
            place.page = resident.page;
            place.uv_origin = resident.uv_origin;
            place.uv_size = resident.uv_size;
        }
        for key in &it.keys {
            if let Some(entry) = entries.get_mut(key) {
                entry.page = resident.page;
                entry.uv_origin = resident.uv_origin;
                entry.uv_size = resident.uv_size;
            }
        }
        Some(resident)
    }
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
impl PictureBudget {
    /// Draw `file`'s frames again from `bytes`, shrunk to `canvas`.
    pub(super) fn add_source(
        &mut self,
        file: PictureFile,
        bytes: PictureBytes,
        canvas: Option<[u32; 2]>,
    ) {
        self.sources.entry(file).or_insert((bytes, canvas));
    }

    /// Take new frame `id` on `canvas`, drawn as `sprite`: on a page while
    /// the budget has room, else on the blank page until it is drawn. Its
    /// place, or None when it draws nothing (larger than a page, or no
    /// atlas page is left for the blank one).
    pub(super) fn add_frame(
        &mut self,
        gpu: &Gpu<'_>,
        atlas: &mut AtlasParts<'_>,
        id: &PictureFrameId,
        canvas: [u32; 2],
        sprite: &PageSprite,
    ) -> Option<PictureFramePlace> {
        if !self.pool.fits(tile_extent(sprite.size)) {
            let side = self.pool.side - 2 * PAGE_GAP;
            log::warn!(
                "[{}] frame {} is {}x{}, larger than a {side} page",
                id.file,
                id.frame,
                sprite.size[0],
                sprite.size[1]
            );
            crate::rules::art_problems::report(
                &id.file,
                "Picture=",
                &format!("a frame is larger than a {side}x{side} page"),
                "such frames draw nothing",
            );
            return None;
        }
        let blank = self.ensure_blank(gpu, atlas)?;
        let slot = self.add_slot(id, sprite.origin, sprite.size);
        let mut place = PictureFramePlace {
            page: blank,
            uv_origin: [0.0; 2],
            uv_size: [0.0; 2],
            canvas,
            origin: sprite.origin,
            size: sprite.size,
        };
        if let Some((_, resident)) = self.upload(gpu, atlas, slot, sprite) {
            place.page = resident.page;
            place.uv_origin = resident.uv_origin;
            place.uv_size = resident.uv_size;
        }
        Some(place)
    }

    /// The frame's hook, before the world's instances are built: draw the
    /// frames asked for since the last hook again from their files, a file
    /// at a time in the order they were first asked for, while this frame's
    /// time and bytes last, and put them on pages.
    pub(super) fn frame(&mut self, gpu: &Gpu<'_>, atlas: &mut AtlasParts<'_>) {
        self.frame += 1;
        let demand = self.take_demand();
        self.stats.misses += demand.len() as u64;
        let mut files: Vec<(PictureFile, Vec<u32>)> = Vec::new();
        let mut file_index: HashMap<PictureFile, usize> = HashMap::new();
        for slot in demand {
            let it = &self.slots[slot as usize];
            if it.page.is_some() || it.failed {
                continue;
            }
            let file = (it.id.file.clone(), it.id.size);
            let at = *file_index.entry(file.clone()).or_insert_with(|| {
                files.push((file, Vec::new()));
                files.len() - 1
            });
            files[at].1.push(slot);
        }
        let started = Instant::now();
        let mut bytes = 0;
        for (file, mut slots) in files {
            if self.frame < self.no_room_until
                || bytes >= UPLOAD_BYTES_PER_FRAME
                || started.elapsed() >= SERVICE_TIME
            {
                // Still drawn next frame: asked for again then.
                self.stats.waited += slots.len() as u64;
                continue;
            }
            slots.sort_by_key(|&slot| {
                let id = &self.slots[slot as usize].id;
                (id.frame, id.deferred)
            });
            let wanted: Vec<(usize, bool)> = slots
                .iter()
                .map(|&slot| {
                    let id = &self.slots[slot as usize].id;
                    (id.frame, id.deferred)
                })
                .collect();
            let read = Instant::now();
            let sprites = match self.sources.get(&file) {
                Some((picture, canvas)) => {
                    crate::render::picture_atlas::redraw_page_sprites(picture, *canvas, &wanted)
                        .map_err(|error| error.to_string())
                }
                None => Err("its file was not kept".to_owned()),
            };
            self.stats.reads += 1;
            self.stats.read_time += read.elapsed();
            let sprites = match sprites {
                Ok(sprites) => sprites,
                Err(error) => {
                    for &slot in &slots {
                        self.slots[slot as usize].failed = true;
                    }
                    if self.told_failed.insert(file.0.clone()) {
                        log::warn!("Picture budget: {} cannot be drawn again: {error}", file.0);
                    }
                    continue;
                }
            };
            for (slot, sprite) in slots.into_iter().zip(sprites) {
                let it = &self.slots[slot as usize];
                let Some(sprite) =
                    sprite.filter(|sprite| sprite.origin == it.origin && sprite.size == it.size)
                else {
                    self.slots[slot as usize].failed = true;
                    if self.told_failed.insert(file.0.clone()) {
                        log::warn!(
                            "Picture budget: a frame of {} draws differently again; it draws \
                             nothing",
                            file.0
                        );
                    }
                    continue;
                };
                match self.upload(gpu, atlas, slot, &sprite) {
                    Some((tile, _)) => {
                        bytes += tile;
                        self.stats.drawn_in += 1;
                    }
                    None => {
                        self.stats.no_room += 1;
                        self.no_room_until = self.frame + NO_ROOM_FRAMES;
                    }
                }
            }
        }
        self.summary();
    }

    /// The blank page's index, made on first use; None when no atlas page
    /// is left for it.
    fn ensure_blank(&mut self, gpu: &Gpu<'_>, atlas: &mut AtlasParts<'_>) -> Option<u8> {
        if let Some(blank) = self.blank {
            return Some(blank);
        }
        let index = atlas.pages.len();
        let Ok(byte) = u8::try_from(index) else {
            log::warn!("Sprite atlas: no page left for the picture budget's blank page");
            return None;
        };
        // Index 0 at every texel: transparent in every source mode
        // (`sprite_source.wgsl`).
        let texture =
            PictureHdPage::empty_with(gpu.device, 2, 1, false).texture(gpu.device, gpu.batch);
        atlas.pages.push(SpriteAtlasPage {
            texture: texture.clone(),
        });
        atlas.picture_pages.insert(index);
        self.blank_texture = Some(texture);
        self.blank = Some(byte);
        Some(byte)
    }

    /// Put `slot`'s `sprite` on a page, emptying the page drawn longest ago
    /// when the budget is full, and point its keys at it: the bytes written
    /// and where it is, or None when no page has room.
    fn upload(
        &mut self,
        gpu: &Gpu<'_>,
        atlas: &mut AtlasParts<'_>,
        slot: u32,
        sprite: &PageSprite,
    ) -> Option<(u64, Resident)> {
        let blank_texture = self.blank_texture.clone()?;
        let house = sprite.house.is_some();
        let extent = tile_extent(sprite.size);
        let can_grow = u8::try_from(atlas.pages.len()).is_ok();
        let placement = self.pool.place(house, extent, self.frame, can_grow);
        self.stats.emptied += placement.emptied as u64;
        self.evict(&placement.evicted, atlas.entries, atlas.frames);
        for &atlas_page in &placement.removed {
            if let Some(page) = self.atlas_pool.get_mut(atlas_page).and_then(Option::take)
                && let Some(textures) = self.gpu.get_mut(page)
            {
                *textures = None;
            }
            atlas.pages[atlas_page].texture = blank_texture.clone();
        }
        let (page, at) = placement.place?;
        if placement.created {
            let textures = PictureHdPage::empty_with(gpu.device, self.pool.side, LEVELS, house);
            let texture = textures.texture(gpu.device, gpu.batch);
            let pool_page = self.pool.pages[page].as_mut()?;
            let atlas_page = match pool_page.atlas_page {
                Some(atlas_page) => {
                    atlas.pages[atlas_page].texture = texture;
                    atlas_page
                }
                None => {
                    let atlas_page = atlas.pages.len();
                    atlas.pages.push(SpriteAtlasPage { texture });
                    atlas.picture_pages.insert(atlas_page);
                    pool_page.atlas_page = Some(atlas_page);
                    atlas_page
                }
            };
            if self.atlas_pool.len() <= atlas_page {
                self.atlas_pool.resize(atlas_page + 1, None);
            }
            self.atlas_pool[atlas_page] = Some(page);
            if self.gpu.len() <= page {
                self.gpu.resize_with(page + 1, || None);
            }
            self.gpu[page] = Some(textures);
            const MIB: f64 = (1u64 << 20) as f64;
            log::info!(
                "Picture budget page {atlas_page}: {side}x{side} texels{}, {:.1} MiB \
                 ({:.1} of {:.0} MiB)",
                if house { " with a house layer" } else { "" },
                page_bytes(self.pool.side, house) as f64 / MIB,
                self.pool.bytes() as f64 / MIB,
                self.pool.budget as f64 / MIB,
                side = self.pool.side,
            );
        }
        // The whole tile, gap included, so a reused page keeps nothing of
        // the frames it held.
        let tile = PicturePage::compose(1, extent, u32::MAX, &[(sprite, [PAGE_GAP; 2])]);
        let (color, levels) = tile.mip_chain();
        let house_layer = tile.house_mip_chain().unwrap_or_default();
        self.gpu.get(page)?.as_ref()?.write(
            gpu.queue,
            at,
            tile.size,
            levels,
            &color,
            &house_layer,
            &tile.indices,
        );
        let bytes = (color.len() + house_layer.len() + tile.indices.len()) as u64;
        let resident = self.set_resident(slot, page, at, atlas.entries, atlas.frames)?;
        Some((bytes, resident))
    }

    /// The pages in one line, for the atlas's log.
    pub(super) fn usage(&self) -> String {
        const MIB: f64 = (1u64 << 20) as f64;
        format!(
            "{} picture pages, {:.0} of {:.0} MiB",
            self.pool.live().count(),
            self.pool.bytes() as f64 / MIB,
            self.pool.budget as f64 / MIB
        )
    }

    /// Every [`SUMMARY_FRAMES`] hooks, the budget in one log line.
    fn summary(&mut self) {
        if !self.frame.is_multiple_of(SUMMARY_FRAMES) || self.slots.is_empty() {
            return;
        }
        let stats = std::mem::take(&mut self.stats);
        let resident = self.slots.iter().filter(|slot| slot.page.is_some()).count();
        let failed = self.slots.iter().filter(|slot| slot.failed).count();
        let house = self.pool.live().filter(|page| page.house).count();
        log::info!(
            "Picture budget: {} ({house} with a house layer); {resident} of {} frames on them, \
             {failed} cannot be drawn; last {SUMMARY_FRAMES} frames: {} misses, {} frames drawn \
             in from {} reads ({} ms), {} pages emptied ({} frames off), {} misses waited a \
             frame, {} found no room",
            self.usage(),
            self.slots.len(),
            stats.misses,
            stats.drawn_in,
            stats.reads,
            stats.read_time.as_millis(),
            stats.emptied,
            stats.evicted,
            stats.waited,
            stats.no_room,
        );
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    /// A page's bytes: colour and house layer with their two levels, the
    /// level-0 index plane.
    #[test]
    fn a_pages_bytes_count_each_plane_and_level() {
        let texels = 2048 * 2048 + 1024 * 1024;
        assert_eq!(page_bytes(2048, false), texels * 4 + 2048 * 2048);
        assert_eq!(page_bytes(2048, true), texels * 6 + 2048 * 2048);
        assert_eq!(page_bytes(2048, false) >> 20, 24);
        assert_eq!(page_bytes(2048, true) >> 20, 34);
        assert_eq!(tile_extent([8, 9]), [12, 14]);
    }

    /// Pages fill by kind; past the budget the page drawn longest ago is
    /// emptied, never one drawn this or the last frame; a page of the other
    /// kind is taken out and its atlas page reused; the pool never passes
    /// its budget.
    #[test]
    fn a_full_pool_empties_its_least_recently_drawn_page() {
        // Pages 16 game pixels square, one 12x12 tile each.
        let (plain, house) = (page_bytes(16, false), page_bytes(16, true));
        let mut pool = Pool::new(2 * house, 16);
        let extent = tile_extent([8, 8]);
        let first = pool.place(false, extent, 1, true);
        assert_eq!((first.place, first.created), (Some((0, [0, 0])), true));
        pool.pages[0].as_mut().unwrap().atlas_page = Some(10);
        pool.pages[0].as_mut().unwrap().slots.push(7);
        let second = pool.place(true, extent, 2, true);
        assert_eq!((second.place, second.created), (Some((1, [0, 0])), true));
        pool.pages[1].as_mut().unwrap().atlas_page = Some(11);
        pool.pages[1].as_mut().unwrap().slots.push(8);
        assert_eq!(pool.bytes(), plain + house);

        // No room for a third page: the plain page, drawn at frame 1, is
        // emptied and reused at frame 3.
        let third = pool.place(false, extent, 3, true);
        assert_eq!(third.place, Some((0, [0, 0])));
        assert_eq!(
            (third.created, third.evicted, third.emptied),
            (false, vec![7], 1)
        );
        pool.pages[0].as_mut().unwrap().slots.push(9);
        // Both drawn in the last two frames: nothing can go.
        pool.pages[1]
            .as_mut()
            .unwrap()
            .used
            .store(3, Ordering::Relaxed);
        let none = pool.place(false, extent, 4, true);
        assert_eq!(none, Placement::default());
        assert_eq!(pool.bytes(), plain + house);

        // A house tile at frame 6: the plain page (older) is taken out, its
        // atlas page freed, and a house page made there within the budget.
        pool.pages[1]
            .as_mut()
            .unwrap()
            .used
            .store(5, Ordering::Relaxed);
        let fourth = pool.place(true, extent, 6, false);
        assert_eq!(fourth.place, Some((0, [0, 0])));
        assert!(fourth.created);
        assert_eq!((fourth.evicted, fourth.removed), (vec![9], vec![10]));
        let page = pool.pages[0].as_ref().unwrap();
        assert_eq!((page.house, page.atlas_page), (true, Some(10)));
        assert_eq!(pool.bytes(), 2 * house);
        assert!(pool.bytes() <= pool.budget);

        // Too large for a page at all.
        assert_eq!(
            pool.place(false, tile_extent([16, 4]), 9, true),
            Placement::default()
        );
    }

    fn key(frame: u16) -> ShpSpriteKey {
        ShpSpriteKey {
            palette_context: super::super::ShpPaletteContext::GlobalAnim,
            type_id: "BOOM".into(),
            facing: 0,
            frame,
            house_color: crate::rules::house_colors::HouseColorIndex(0),
        }
    }

    /// A key on the blank page is asked for once until the next hook; once
    /// its frame is on a page its entry names that page with only its UV
    /// changed, drawing it marks the page drawn, and an eviction puts it
    /// back on the blank page.
    #[test]
    fn a_frame_off_its_page_is_asked_for_then_drawn_in_and_evicted() {
        let mut budget = PictureBudget::new(page_bytes(16, false), 16);
        budget.blank = Some(5);
        let id = PictureFrameId {
            file: "BOOM.png".into(),
            size: None,
            frame: 0,
            deferred: false,
        };
        let slot = budget.add_slot(&id, [1, 2], [3, 4]);
        budget.add_key(&key(0), &id);
        let blank = ShpSpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [0.0; 2],
            pixel_size: [3.0, 4.0],
            offset_x: -3.0,
            offset_y: -2.0,
            canvas_rect: [-4.0, -4.0, 8.0, 8.0],
            extended: true,
            page: 5,
            source_palette: 0,
        };
        let mut entries = HashMap::from([(key(0), blank)]);
        let mut frames = HashMap::from([(
            id.clone(),
            Some(PictureFramePlace {
                page: 5,
                uv_origin: [0.0; 2],
                uv_size: [0.0; 2],
                canvas: [8, 8],
                origin: [1, 2],
                size: [3, 4],
            }),
        )]);
        budget.drawn(&key(0), &entries[&key(0)]);
        budget.drawn(&key(0), &entries[&key(0)]);
        budget.drawn(&key(1), &entries[&key(0)]);
        assert_eq!(budget.take_demand(), [slot], "asked for once");
        budget.drawn(&key(0), &entries[&key(0)]);
        assert_eq!(
            budget.take_demand(),
            [slot],
            "asked for again after the hook"
        );

        budget.frame = 3;
        let placement = budget.pool.place(false, tile_extent([3, 4]), 3, true);
        let (page, at) = placement.place.unwrap();
        budget.pool.pages[page].as_mut().unwrap().atlas_page = Some(9);
        budget.atlas_pool = vec![None; 10];
        budget.atlas_pool[9] = Some(page);
        let resident = budget
            .set_resident(slot, page, at, &mut entries, &mut frames)
            .unwrap();
        let entry = entries[&key(0)];
        assert_eq!(entry.page, 9);
        assert_eq!(entry.uv_origin, [2.0 / 16.0, 2.0 / 16.0]);
        assert_eq!(entry.uv_size, [3.0 / 16.0, 4.0 / 16.0]);
        assert_eq!(
            (entry.pixel_size, entry.offset_x, entry.offset_y),
            (blank.pixel_size, -3.0, -2.0)
        );
        assert_eq!(entry.canvas_rect, blank.canvas_rect);
        let place = frames[&id].unwrap();
        assert_eq!(
            (place.page, place.uv_origin),
            (resident.page, resident.uv_origin)
        );

        budget.frame = 8;
        budget.drawn(&key(0), &entry);
        assert!(budget.take_demand().is_empty(), "on a page: not asked for");
        assert_eq!(budget.pool.pages[page].as_ref().unwrap().used(), 8);

        let evicted = std::mem::take(&mut budget.pool.pages[page].as_mut().unwrap().slots);
        assert_eq!(evicted, [slot]);
        budget.evict(&evicted, &mut entries, &mut frames);
        assert_eq!(entries[&key(0)].page, 5);
        assert_eq!(frames[&id].unwrap().page, 5);
        assert!(budget.slots[slot as usize].page.is_none());
        budget.drawn(&key(0), &entries[&key(0)]);
        assert_eq!(budget.take_demand(), [slot], "drawn in again when drawn");
    }
}
