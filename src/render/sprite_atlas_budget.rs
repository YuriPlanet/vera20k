//! The picture budget of the browser and Android builds (the
//! `picture_budget` cfg, build.rs): the sprite atlas's picture pages
//! (`render::picture_atlas`, `render::picture_zoom`) within a fixed number of
//! GPU bytes, however long the match runs. A phone's tab counts its WebGL
//! textures towards its memory limit, as a phone app does its GPU memory,
//! and a match keeps showing new object types and house colours, whose
//! picture frames were added on pages of their own and never freed.
//!
//! The pages are a pool of fixed-size pages ([`PAGE_SIDE`] texels square,
//! one texel a game pixel, with the zoom-out mip level), each with a house
//! layer or without one, within the budget (by device, [`device_budget_mb`],
//! or the page's `picture_budget_mb=` query parameter). Every picture frame the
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
//! A read also brings in the file's frames near the ones asked for, which
//! it decodes anyway ([`READ_AHEAD_FRAMES`]), and frames about to be drawn
//! can be asked for before they are ([`PictureBudget::want`]).
//!
//! A page holds frames of many types, and it counts as drawn while any one
//! of them is. On a phone's few pages every page can hold a frame on screen
//! while most of each holds frames no longer drawn; a frame then asked for
//! found no page to empty, waited for good, and a unit just built stayed
//! invisible until the camera left and came back. Such a frame now has a
//! page compacted for it ([`PictureBudget::compact`]): the page of its kind
//! with the fewest frames drawn in the last two frames is emptied, and
//! those frames are read again onto it in the same hook, before anything is
//! drawn, with the frame asked for.
//! SHP and voxel pages are not part of it.

// The host builds this module only for its tests, which take the
// bookkeeping without the GPU side.
#![cfg_attr(not(picture_budget), allow(dead_code))]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use super::{PictureFramePlace, ShpSpriteEntry, ShpSpriteKey};
use crate::render::picture_atlas::{PAGE_GAP, PictureFile, PictureFrameId, ZOOM_OUT_LEVELS};
use crate::render::picture_stream::{Shelf, tile_extent};

#[cfg(picture_budget)]
use {
    crate::render::batch::{BatchRenderer, BatchTexture},
    crate::render::picture_atlas::{PageSprite, PictureBytes, PicturePage},
    crate::render::picture_zoom::PictureHdPage,
    crate::util::time::Instant,
    std::collections::HashSet,
    std::time::Duration,
};

/// The pages' GPU bytes, without a `picture_budget_mb=` query parameter,
/// on an iPhone or iPad and on a device that says it has 4 GiB or less:
/// five or six pages, which the screen of a phone at one render pixel per
/// CSS pixel draws from. Safari on iOS and iPadOS closes a tab near 1.5 GiB,
/// and wasm and GPU memory share it.
#[cfg(any(test, not(any(target_os = "android", target_os = "horizon"))))]
const SMALL_BUDGET_MB: u64 = 160;
/// On other phones and tablets: twice the pages, so a battle's many types
/// and house colours stay on them.
#[cfg(any(test, not(any(target_os = "android", target_os = "horizon"))))]
const MOBILE_BUDGET_MB: u64 = 320;
/// On a desktop browser, or a device that says it has 8 GiB or more
/// (`navigator.deviceMemory` reports at most 8): the frames of a long
/// match seldom leave their pages.
#[cfg(any(test, not(target_os = "horizon")))]
const LARGE_BUDGET_MB: u64 = 512;
/// A page's side in texels (game pixels): 24 MiB without a house layer,
/// 34 MiB with one (mips and index plane included), so an eviction frees a
/// small part of the budget. A larger frame draws nothing.
#[cfg(picture_budget)]
const PAGE_SIDE: u32 = crate::render::picture_atlas::BROWSER_PAGE_SIDE;
/// A page's mip levels: one texel a game pixel and the zoom-out level
/// (`picture_atlas::page_levels(1)`).
const LEVELS: u32 = 1 + ZOOM_OUT_LEVELS;
/// Texel bytes of frames drawn in again a frame, and the time their reads
/// may take: past either, the frames still asked for wait for the next
/// frame. One file is always read.
#[cfg(picture_budget)]
const UPLOAD_BYTES_PER_FRAME: u64 = 8 << 20;
#[cfg(picture_budget)]
const SERVICE_TIME: Duration = Duration::from_millis(4);
/// Frames between two summaries in the log.
#[cfg(picture_budget)]
const SUMMARY_FRAMES: u64 = 600;
/// Frames of a file read ahead past the last one asked for: an animation
/// draws them next, and the read decodes the file a frame at a time from
/// its first (`picture_atlas::redraw_page_sprites`), so each later frame
/// asked for alone would be a fresh read from frame 0.
const READ_AHEAD_FRAMES: usize = 8;
/// Files a compaction ([`PictureBudget::compact`]) may read again for the
/// frames it keeps, all in one hook: a read decodes its file from frame 0,
/// tens of milliseconds for a long animation on a phone.
const COMPACT_FILES: usize = 2;
/// Hooks a frame waits for a page that [`COMPACT_FILES`] reads can compact
/// before a compaction may read any number: the frame is then drawn after a
/// second at most, at the cost of one longer hook.
const STARVED_HOOKS: u64 = 60;

/// The budget in bytes: the page's `picture_budget_mb=` query parameter,
/// else the device's ([`device_budget_mb`]), logged once with why.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(super) fn budget_bytes() -> u64 {
    let get = |target: &wasm_bindgen::JsValue, name: &str| {
        js_sys::Reflect::get(target, &wasm_bindgen::JsValue::from_str(name)).ok()
    };
    let global = js_sys::global();
    let from_query = || -> Option<u64> {
        let location = get(global.as_ref(), "location")?;
        let search = get(&location, "search")?.as_string()?;
        search
            .trim_start_matches('?')
            .split('&')
            .find_map(|pair| pair.strip_prefix("picture_budget_mb=")?.parse().ok())
    };
    let (megabytes, why) = match from_query() {
        Some(megabytes) => (megabytes, "picture_budget_mb= sets it".to_owned()),
        None => {
            // `navigator` is there on the page and in a worker alike;
            // web-sys's Navigator feature is not on, so it is read as an
            // object.
            let navigator = get(global.as_ref(), "navigator");
            let read = |name: &str| navigator.as_ref().and_then(|it| get(it, name));
            let agent = read("userAgent")
                .and_then(|it| it.as_string())
                .unwrap_or_default();
            let touch_points = read("maxTouchPoints")
                .and_then(|it| it.as_f64())
                .unwrap_or(0.0);
            let memory = read("deviceMemory").and_then(|it| it.as_f64());
            let (ios, mobile) = device_kind(&agent, touch_points);
            let (megabytes, why) = device_budget_mb(ios, mobile, memory);
            let memory = memory.map_or("not reported".to_owned(), |gib| format!("{gib} GiB"));
            (
                megabytes,
                format!("{why}; deviceMemory {memory}; picture_budget_mb= overrides it"),
            )
        }
    };
    log::info!(
        "Picture budget: {megabytes} MiB of picture pages {PAGE_SIDE}x{PAGE_SIDE} texels ({why})"
    );
    megabytes << 20
}

/// The budget in bytes on an Android app: a desktop browser's. The
/// app has its own memory limit, larger than a tab's, and its GPU memory
/// counts towards it, so the pictures of a long match stay within it
/// instead of growing with every new type and house colour.
#[cfg(all(picture_budget, target_os = "android"))]
pub(super) fn budget_bytes() -> u64 {
    log::info!(
        "Picture budget: {LARGE_BUDGET_MB} MiB of picture pages {PAGE_SIDE}x{PAGE_SIDE} texels (a phone app)"
    );
    LARGE_BUDGET_MB << 20
}

/// The budget in bytes on Horizon (Nintendo Switch unified memory): GPU and CPU
/// share the application heap, so keep picture pages bounded to 256 MiB.
#[cfg(all(picture_budget, target_os = "horizon"))]
pub(super) fn budget_bytes() -> u64 {
    const HORIZON_BUDGET_MB: u64 = 256;
    log::info!(
        "Picture budget: {HORIZON_BUDGET_MB} MiB of picture pages {PAGE_SIDE}x{PAGE_SIDE} texels (Horizon unified memory)"
    );
    HORIZON_BUDGET_MB << 20
}

/// Whether the browser with user agent `agent` and `touch_points` touch
/// points runs on iOS or iPadOS, and whether it is a phone or tablet at all.
/// iPadOS Safari names itself a Mac by default; a Mac has no touch points.
#[cfg(any(test, not(any(target_os = "android", target_os = "horizon"))))]
fn device_kind(agent: &str, touch_points: f64) -> (bool, bool) {
    let ios = ["iPhone", "iPad", "iPod"]
        .iter()
        .any(|name| agent.contains(name))
        || (agent.contains("Macintosh") && touch_points > 1.0);
    let mobile = ios || agent.contains("Android") || agent.contains("Mobi");
    (ios, mobile)
}

/// The budget in MiB for a device (`ios`, `mobile` from [`device_kind`]) with
/// `memory` GiB (`navigator.deviceMemory`, Chromium's only, at most 8), and
/// why: an iPhone or iPad [`SMALL_BUDGET_MB`] (Safari closes the tab near
/// 1.5 GiB, and reports no memory); 8 GiB or more, or a desktop browser,
/// [`LARGE_BUDGET_MB`]; a phone or tablet that says 4 GiB or less
/// [`SMALL_BUDGET_MB`]; any other [`MOBILE_BUDGET_MB`].
#[cfg(any(test, not(any(target_os = "android", target_os = "horizon"))))]
fn device_budget_mb(ios: bool, mobile: bool, memory: Option<f64>) -> (u64, &'static str) {
    if ios {
        (SMALL_BUDGET_MB, "an iPhone or iPad")
    } else if memory.is_some_and(|gib| gib >= 8.0) {
        (LARGE_BUDGET_MB, "8 GiB or more of memory")
    } else if !mobile {
        (LARGE_BUDGET_MB, "a desktop browser")
    } else if memory.is_some_and(|gib| gib <= 4.0) {
        (
            SMALL_BUDGET_MB,
            "a phone or tablet with 4 GiB or less of memory",
        )
    } else {
        (MOBILE_BUDGET_MB, "a phone or tablet")
    }
}

/// A page's texture bytes, as `PictureHdPage::empty_with` makes it: the
/// colour (4 bytes a texel) and, with `house`, the house layer (2) with
/// their [`LEVELS`] levels, and the level-0 index plane (1).
fn page_bytes(side: u32, house: bool) -> u64 {
    let side = u64::from(side);
    let texels: u64 = (0..LEVELS).map(|level| (side >> level).max(1).pow(2)).sum();
    texels * if house { 6 } else { 4 } + side * side
}

/// A tile's bytes as [`PictureBudget`]'s upload writes them, for a tile of
/// `extent` game pixels: as [`page_bytes`] counts a page's.
fn tile_bytes([width, height]: [u32; 2], house: bool) -> u64 {
    let (width, height) = (u64::from(width), u64::from(height));
    let texels: u64 = (0..LEVELS)
        .map(|level| (width >> level).max(1) * (height >> level).max(1))
        .sum();
    texels * if house { 6 } else { 4 } + width * height
}

/// One page of the pool, apart from its textures.
struct PoolPage {
    house: bool,
    shelf: Shelf,
    /// The frames on it, by [`PictureBudget`] slot.
    slots: Vec<u32>,
    /// The hook clock when a frame on it was last drawn or placed: a frame
    /// placed counts as drawn, so it is not emptied again at the next hook,
    /// before it was drawn.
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

    /// Whether [`Self::place`] would find a place for the tile, without
    /// placing it: a page of its kind with room, a new page, or (with
    /// `evict`) a page to empty. Room the search finds by taking out pages
    /// of the other kind is not counted on: place may still find none.
    fn has_room(
        &self,
        house: bool,
        extent: [u32; 2],
        frame: u64,
        can_grow: bool,
        evict: bool,
    ) -> bool {
        self.fits(extent)
            && (self
                .live()
                .any(|page| page.house == house && page.shelf.clone().alloc(extent).is_some())
                || (self.bytes() + page_bytes(self.side, house) <= self.budget
                    && (can_grow || !self.free_atlas.is_empty()))
                || (evict && self.live().any(|page| page.used() + 2 <= frame)))
    }

    /// A place for a tile of `extent` game pixels (with a house layer when
    /// `house`) at hook `frame`: a page of its kind with room; else a new
    /// page while the budget allows and an atlas page is left (`can_grow`,
    /// or one a removed page left); else, with `evict`, the page drawn
    /// longest ago, not in this or the last frame, emptied: reused when it
    /// is of the tile's kind, else taken out of the pool and the search goes
    /// on. The pages in the pool never pass the budget.
    ///
    /// The page the tile lands on counts as drawn at `frame`. While the
    /// clock stands still (a map load, one growth of the atlas: every frame
    /// added between two hooks), the pages filled earlier in that span are
    /// therefore never emptied for a later frame of it. That is on purpose:
    /// nothing in the span has been drawn yet, so no frame of it is needed
    /// more than another, and emptying them would only trade one undrawn
    /// frame for another and write both. The rest of the span waits on the
    /// blank page and is read when drawn; at the second hook after the span
    /// its pages may go if they were not drawn. The stall this used to
    /// cause came from the hooks no read was made in after one found no
    /// room, which [`PictureBudget::frame`] no longer has.
    fn place(
        &mut self,
        house: bool,
        extent: [u32; 2],
        frame: u64,
        can_grow: bool,
        evict: bool,
    ) -> Placement {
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
            if !evict {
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
    /// It had a house layer when it was added: whether a page has room for
    /// it is asked before its file is read again.
    house: bool,
    /// The hook clock when it was last drawn from a page or placed on one:
    /// whether a compaction ([`PictureBudget::compact`]) keeps it.
    drawn: AtomicU64,
}

/// What happened since the last summary.
#[derive(Default)]
struct Stats {
    /// Frames asked for: drawn from the blank page, or wanted before they
    /// are drawn ([`PictureBudget::want`]).
    misses: u64,
    drawn_in: u64,
    /// Frames not asked for that a read brought in with those asked for.
    read_ahead: u64,
    reads: u64,
    #[cfg(picture_budget)]
    read_time: Duration,
    emptied: u64,
    evicted: u64,
    waited: u64,
    /// Misses not read or not placed for want of room.
    no_room: u64,
    /// Pages compacted for a frame no page had room for, and the frames
    /// still drawn that they read again.
    compacted: u64,
    kept: u64,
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
#[cfg(picture_budget)]
pub(super) struct AtlasParts<'a> {
    pub pages: &'a mut Vec<BatchTexture>,
    pub picture_pages: &'a mut HashSet<usize>,
    pub entries: &'a mut HashMap<ShpSpriteKey, ShpSpriteEntry>,
    pub frames: &'a mut HashMap<PictureFrameId, Option<PictureFramePlace>>,
}

#[cfg(picture_budget)]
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
    /// Each file's slots, in the order they were added: the frames one read
    /// of it can bring in ([`Self::read_list`]).
    file_slots: HashMap<PictureFile, Vec<u32>>,
    keys: HashMap<ShpSpriteKey, u32>,
    /// Each key type's slots, each once: the frames [`Self::warm_type`]
    /// keeps on pages.
    type_slots: HashMap<smol_str::SmolStr, Vec<u32>>,
    /// The pool page of each atlas page that is one.
    atlas_pool: Vec<Option<usize>>,
    /// Slots [`Self::drawn`] found not on a page since the last hook.
    demand: Mutex<Vec<u32>>,
    /// The blank page every frame not on a page names.
    blank: Option<u8>,
    /// Hooks so far: the clock of the pages' last use.
    frame: u64,
    /// Hooks in a row a frame no page had room for found no page to
    /// compact ([`STARVED_HOOKS`]).
    starved: u64,
    stats: Stats,
    /// Each frame's file, to draw it again from.
    #[cfg(picture_budget)]
    sources: HashMap<PictureFile, (PictureBytes, Option<[u32; 2]>)>,
    /// The textures of each pool page.
    #[cfg(picture_budget)]
    gpu: Vec<Option<PictureHdPage>>,
    #[cfg(picture_budget)]
    blank_texture: Option<BatchTexture>,
    /// Files whose frames could not be drawn again, logged.
    #[cfg(picture_budget)]
    told_failed: HashSet<String>,
}

impl PictureBudget {
    /// A budget of `budget` bytes of pages `side` texels square.
    pub(super) fn new(budget: u64, side: u32) -> Self {
        Self {
            pool: Pool::new(budget, side),
            slots: Vec::new(),
            slot_index: HashMap::new(),
            file_slots: HashMap::new(),
            keys: HashMap::new(),
            type_slots: HashMap::new(),
            atlas_pool: Vec::new(),
            demand: Mutex::new(Vec::new()),
            blank: None,
            frame: 0,
            starved: 0,
            stats: Stats::default(),
            #[cfg(picture_budget)]
            sources: HashMap::new(),
            #[cfg(picture_budget)]
            gpu: Vec::new(),
            #[cfg(picture_budget)]
            blank_texture: None,
            #[cfg(picture_budget)]
            told_failed: HashSet::new(),
        }
    }

    /// The blank page's index, once there is one.
    pub(super) fn blank(&self) -> Option<u8> {
        self.blank
    }

    /// Frame `id`, drawn in `origin`, `size` on its canvas (with a house
    /// layer when `house`), as a slot.
    fn add_slot(
        &mut self,
        id: &PictureFrameId,
        origin: [u32; 2],
        size: [u32; 2],
        house: bool,
    ) -> u32 {
        if let Some(&slot) = self.slot_index.get(id) {
            return slot;
        }
        let slot = u32::try_from(self.slots.len()).unwrap_or(u32::MAX);
        self.slot_index.insert(id.clone(), slot);
        self.file_slots
            .entry((id.file.clone(), id.size))
            .or_default()
            .push(slot);
        self.slots.push(Slot {
            id: id.clone(),
            origin,
            size,
            keys: Vec::new(),
            wanted: AtomicBool::new(false),
            page: None,
            failed: false,
            house,
            drawn: AtomicU64::new(0),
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
        let keys = &mut self.slots[slot as usize].keys;
        // A slot's keys are its house colours and palettes: a few.
        if !keys.iter().any(|other| other.type_id == key.type_id) {
            self.type_slots
                .entry(key.type_id.clone())
                .or_default()
                .push(slot);
        }
        keys.push(key.clone());
        self.keys.insert(key.clone(), slot);
    }

    /// `key`'s `entry` is drawn this frame: its page was drawn now, or, on
    /// the blank page, its frame is asked for (once until the next hook).
    pub(super) fn drawn(&self, key: &ShpSpriteKey, entry: &ShpSpriteEntry) {
        if self.blank == Some(entry.page) {
            if let Some(&slot) = self.keys.get(key) {
                self.ask(slot);
            }
            return;
        }
        if let Some(Some(page)) = self.atlas_pool.get(usize::from(entry.page))
            && let Some(Some(page)) = self.pool.pages.get(*page)
        {
            page.used.store(self.frame, Ordering::Relaxed);
            if let Some(&slot) = self.keys.get(key) {
                self.slots[slot as usize]
                    .drawn
                    .store(self.frame, Ordering::Relaxed);
            }
        }
    }

    /// `key` is about to be drawn: its frame, when it is not on a page, is
    /// asked for as a draw of it would ask, without drawing it, so the next
    /// hook reads it before it is drawn. A building's build-up is drawn a
    /// frame of it once each, and a frame first drawn when it is shown
    /// would always be missed. A frame on a page is left as it is: its page
    /// counts as drawn only when it is.
    pub(super) fn want(&self, key: &ShpSpriteKey) {
        if let Some(&slot) = self.keys.get(key) {
            self.ask(slot);
        }
    }

    /// Every frame of key type `type_id` is about to be drawn: one on a page
    /// counts as drawn now, so its page is not emptied, and one off a page
    /// is asked for ([`Self::want`]). For an object not drawn yet that will
    /// be soon, such as a factory's product nearly built: it waits in limbo,
    /// drawn by nothing, so its frames would be the first emptied and it
    /// would leave the factory invisible until they were read again.
    pub(super) fn warm_type(&self, type_id: &str) {
        let Some(slots) = self.type_slots.get(type_id) else {
            return;
        };
        for &slot in slots {
            let it = &self.slots[slot as usize];
            match it.page {
                Some(page) => {
                    if let Some(Some(page)) = self.pool.pages.get(page) {
                        page.used.store(self.frame, Ordering::Relaxed);
                    }
                    it.drawn.store(self.frame, Ordering::Relaxed);
                }
                None => self.ask(slot),
            }
        }
    }

    /// `slot` is asked for until the next hook, once, unless it is on a
    /// page or cannot be drawn again.
    fn ask(&self, slot: u32) {
        let it = &self.slots[slot as usize];
        if it.page.is_none() && !it.failed && !it.wanted.swap(true, Ordering::Relaxed) {
            self.demand
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(slot);
        }
    }

    /// Whether a page has room for `slot` at this hook ([`Pool::has_room`]).
    fn has_room(&self, slot: u32, can_grow: bool, evict: bool) -> bool {
        let it = &self.slots[slot as usize];
        self.pool
            .has_room(it.house, tile_extent(it.size), self.frame, can_grow, evict)
    }

    /// Make room for `slot`, which no page has room for even by emptying
    /// one (every page of its kind holds a frame drawn in this or the last
    /// frame, the budget spent): of the pages of its kind whose frames drawn
    /// then come from at most `max_files` files and take, with `slot`, at
    /// most half the page (so it gains room and a shelf packs them again),
    /// the one with the fewest such files, then the least such room, is
    /// emptied. Its frames go to the blank page; those drawn then are
    /// returned, to be read again onto it in this hook before anything is
    /// drawn ([`Self::frame`]). None when no page qualifies.
    ///
    /// Without it such a frame waited until the frames on screen left every
    /// page of its kind: a unit just built, standing where the camera
    /// looked, was not drawn until the camera left and came back.
    fn compact(
        &mut self,
        slot: u32,
        max_files: usize,
        entries: &mut HashMap<ShpSpriteKey, ShpSpriteEntry>,
        frames: &mut HashMap<PictureFrameId, Option<PictureFramePlace>>,
    ) -> Option<Vec<u32>> {
        let area = |extent: [u32; 2]| u64::from(extent[0]) * u64::from(extent[1]);
        let it = &self.slots[slot as usize];
        if !self.pool.fits(tile_extent(it.size)) {
            return None;
        }
        let (house, need) = (it.house, area(tile_extent(it.size)));
        let half = area([self.pool.side; 2]) / 2;
        let (victim, kept) = self
            .pool
            .pages
            .iter()
            .enumerate()
            .filter_map(|(index, page)| {
                let page = page.as_ref().filter(|page| page.house == house)?;
                let kept: Vec<u32> = page
                    .slots
                    .iter()
                    .copied()
                    .filter(|&slot| {
                        self.slots[slot as usize].drawn.load(Ordering::Relaxed) + 2 > self.frame
                    })
                    .collect();
                let room: u64 = kept
                    .iter()
                    .map(|&slot| area(tile_extent(self.slots[slot as usize].size)))
                    .sum();
                let mut files: Vec<PictureFile> = Vec::new();
                for &slot in &kept {
                    let id = &self.slots[slot as usize].id;
                    let file = (id.file.clone(), id.size);
                    if !files.contains(&file) {
                        files.push(file);
                    }
                }
                let files = files.len();
                (room + need <= half && files <= max_files).then_some((index, kept, (files, room)))
            })
            .min_by_key(|&(_, _, cost)| cost)
            .map(|(index, kept, _)| (index, kept))?;
        let side = self.pool.side;
        let page = self.pool.pages[victim].as_mut()?;
        let emptied = std::mem::take(&mut page.slots);
        page.shelf = Shelf::new(side);
        page.used.store(self.frame, Ordering::Relaxed);
        self.stats.compacted += 1;
        self.stats.emptied += 1;
        self.stats.kept += kept.len() as u64;
        self.evict(&emptied, entries, frames);
        Some(kept)
    }

    /// The slots one read of `file` draws in, each with whether it was
    /// asked for, in frame order (as `redraw_page_sprites` takes them):
    /// `demanded`, then the file's other frames not on a page up to
    /// [`READ_AHEAD_FRAMES`] past the last asked for, as long as their
    /// tiles' bytes stay within `room_bytes` (with those asked for) and a
    /// page has room for them without emptying one. The read decodes every
    /// frame up to the last one it draws anyway, so these cost only their
    /// shrinking and upload, and an animation's next frames are on a page
    /// before it draws them. The frames after the last asked for come
    /// first (drawn next), then those before it, nearest first.
    fn read_list(
        &self,
        file: &PictureFile,
        demanded: &[u32],
        room_bytes: u64,
        can_grow: bool,
    ) -> Vec<(u32, bool)> {
        let estimate = |slot: u32| {
            let it = &self.slots[slot as usize];
            tile_bytes(tile_extent(it.size), it.house)
        };
        let frame_of = |slot: u32| self.slots[slot as usize].id.frame;
        let mut list: Vec<(u32, bool)> = demanded.iter().map(|&slot| (slot, true)).collect();
        let mut left = room_bytes.saturating_sub(demanded.iter().map(|&slot| estimate(slot)).sum());
        let last = demanded.iter().map(|&slot| frame_of(slot)).max();
        if let (Some(last), Some(all)) = (last, self.file_slots.get(file)) {
            let mut asked = demanded.to_vec();
            asked.sort_unstable();
            let mut extras: Vec<u32> = all
                .iter()
                .copied()
                .filter(|&slot| {
                    let it = &self.slots[slot as usize];
                    it.page.is_none()
                        && !it.failed
                        && it.id.frame <= last + READ_AHEAD_FRAMES
                        && asked.binary_search(&slot).is_err()
                })
                .collect();
            extras.sort_by_key(|&slot| {
                let frame = frame_of(slot);
                (frame <= last, frame.abs_diff(last))
            });
            for slot in extras {
                let bytes = estimate(slot);
                if bytes > left || !self.has_room(slot, can_grow, false) {
                    continue;
                }
                left -= bytes;
                list.push((slot, false));
            }
        }
        list.sort_by_key(|&(slot, _)| {
            let id = &self.slots[slot as usize].id;
            (id.frame, id.deferred)
        });
        list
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
        it.drawn.store(self.frame, Ordering::Relaxed);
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

#[cfg(picture_budget)]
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
    /// the budget has room, else on the blank page until it is drawn. Returns
    /// its place and the exact GPU texel bytes uploaded (0 when placed on the
    /// blank page), or None when it draws nothing (larger than a page, or no
    /// atlas page is left for the blank one).
    pub(super) fn add_frame(
        &mut self,
        gpu: &Gpu<'_>,
        atlas: &mut AtlasParts<'_>,
        id: &PictureFrameId,
        canvas: [u32; 2],
        sprite: &PageSprite,
    ) -> Option<(PictureFramePlace, u64)> {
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
        let slot = self.add_slot(id, sprite.origin, sprite.size, sprite.house.is_some());
        let mut place = PictureFramePlace {
            page: blank,
            uv_origin: [0.0; 2],
            uv_size: [0.0; 2],
            canvas,
            origin: sprite.origin,
            size: sprite.size,
        };
        let mut uploaded = 0u64;
        if let Some((bytes, resident)) = self.upload(gpu, atlas, slot, sprite, true) {
            place.page = resident.page;
            place.uv_origin = resident.uv_origin;
            place.uv_size = resident.uv_size;
            uploaded = bytes;
        }
        Some((place, uploaded))
    }

    /// The frame's hook, before the world's instances are built: draw the
    /// frames asked for since the last hook again from their files, a file
    /// at a time in the order they were first asked for, while this frame's
    /// time and bytes last, and put them on pages. A read brings in the
    /// file's frames near those asked for with them ([`Self::read_list`]).
    ///
    /// A frame no page has room for (every page drawn in this or the last
    /// frame, the budget spent) is not read: only it waits, and the files
    /// whose frames fit are still read. Its read would gain nothing, and a
    /// pause of every read after one found no room left frames that did fit
    /// (a new type's, a build-up's) blank for half a second.
    ///
    /// The first frame asked for that no page has room for, even by
    /// emptying one, has a page compacted for it ([`Self::compact`]); the
    /// frames still drawn that the page held are read again first, past
    /// this frame's time and bytes, so none of them misses a draw.
    pub(super) fn frame(&mut self, gpu: &Gpu<'_>, atlas: &mut AtlasParts<'_>) {
        self.frame += 1;
        let demand = self.take_demand();
        self.stats.misses += demand.len() as u64;
        let demand: Vec<u32> = demand
            .into_iter()
            .filter(|&slot| {
                let it = &self.slots[slot as usize];
                it.page.is_none() && !it.failed
            })
            .collect();
        let can_grow = u8::try_from(atlas.pages.len()).is_ok();
        let starving = demand
            .iter()
            .copied()
            .find(|&slot| !self.has_room(slot, can_grow, true));
        let max_files = if self.starved >= STARVED_HOOKS {
            usize::MAX
        } else {
            COMPACT_FILES
        };
        let compacted =
            starving.and_then(|slot| self.compact(slot, max_files, atlas.entries, atlas.frames));
        self.starved = match (starving, &compacted) {
            (Some(_), None) => self.starved + 1,
            _ => 0,
        };
        let kept = compacted.unwrap_or_default();
        // Each file's slots, the kept ones' files first, a file's kept and
        // asked-for slots apart.
        let mut files: Vec<(PictureFile, Vec<u32>, bool)> = Vec::new();
        let mut file_index: HashMap<(PictureFile, bool), usize> = HashMap::new();
        let all = kept.iter().map(|&slot| (slot, true));
        for (slot, is_kept) in all.chain(demand.iter().map(|&slot| (slot, false))) {
            let it = &self.slots[slot as usize];
            let file = (it.id.file.clone(), it.id.size);
            let at = *file_index
                .entry((file.clone(), is_kept))
                .or_insert_with(|| {
                    files.push((file, Vec::new(), is_kept));
                    files.len() - 1
                });
            files[at].1.push(slot);
        }
        let started = Instant::now();
        let mut bytes = 0;
        for (file, demanded, is_kept) in files {
            if !is_kept && (bytes >= UPLOAD_BYTES_PER_FRAME || started.elapsed() >= SERVICE_TIME) {
                // Still drawn next frame: asked for again then.
                self.stats.waited += demanded.len() as u64;
                continue;
            }
            let can_grow = u8::try_from(atlas.pages.len()).is_ok();
            let (demanded, no_room): (Vec<u32>, Vec<u32>) = demanded
                .into_iter()
                .partition(|&slot| is_kept || self.has_room(slot, can_grow, true));
            self.stats.no_room += no_room.len() as u64;
            if demanded.is_empty() {
                continue;
            }
            // A kept frame's read brings in nothing else: it only puts back
            // what the compaction took.
            let room = if is_kept {
                0
            } else {
                UPLOAD_BYTES_PER_FRAME.saturating_sub(bytes)
            };
            let slots = self.read_list(&file, &demanded, room, can_grow);
            let wanted: Vec<(usize, bool)> = slots
                .iter()
                .map(|&(slot, _)| {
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
                    for &(slot, _) in &slots {
                        self.slots[slot as usize].failed = true;
                    }
                    if self.told_failed.insert(file.0.clone()) {
                        log::warn!("Picture budget: {} cannot be drawn again: {error}", file.0);
                    }
                    continue;
                }
            };
            for ((slot, asked), sprite) in slots.into_iter().zip(sprites) {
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
                // A frame read ahead only takes room a page has: it never
                // empties one, which may hold frames on screen next frame;
                // nor does a kept frame, which has the compacted page.
                match self.upload(gpu, atlas, slot, &sprite, asked && !is_kept) {
                    Some((tile, _)) => {
                        bytes += tile;
                        if asked && !is_kept {
                            self.stats.drawn_in += 1;
                        } else if !asked {
                            self.stats.read_ahead += 1;
                        }
                    }
                    None if asked => self.stats.no_room += 1,
                    None => {}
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
        atlas.pages.push(texture.clone());
        atlas.picture_pages.insert(index);
        self.blank_texture = Some(texture);
        self.blank = Some(byte);
        Some(byte)
    }

    /// Put `slot`'s `sprite` on a page, emptying the page drawn longest ago
    /// when the budget is full (and `evict`), and point its keys at it: the
    /// bytes written and where it is, or None when no page has room. Its
    /// page counts as drawn at this hook ([`Pool::place`]).
    fn upload(
        &mut self,
        gpu: &Gpu<'_>,
        atlas: &mut AtlasParts<'_>,
        slot: u32,
        sprite: &PageSprite,
        evict: bool,
    ) -> Option<(u64, Resident)> {
        let blank_texture = self.blank_texture.clone()?;
        let house = sprite.house.is_some();
        let extent = tile_extent(sprite.size);
        let can_grow = u8::try_from(atlas.pages.len()).is_ok();
        let placement = self.pool.place(house, extent, self.frame, can_grow, evict);
        self.stats.emptied += placement.emptied as u64;
        self.evict(&placement.evicted, atlas.entries, atlas.frames);
        for &atlas_page in &placement.removed {
            if let Some(page) = self.atlas_pool.get_mut(atlas_page).and_then(Option::take)
                && let Some(textures) = self.gpu.get_mut(page)
            {
                *textures = None;
            }
            atlas.pages[atlas_page] = blank_texture.clone();
        }
        let (page, at) = placement.place?;
        if placement.created {
            let textures = PictureHdPage::empty_with(gpu.device, self.pool.side, LEVELS, house);
            let texture = textures.texture(gpu.device, gpu.batch);
            let pool_page = self.pool.pages[page].as_mut()?;
            let atlas_page = match pool_page.atlas_page {
                Some(atlas_page) => {
                    atlas.pages[atlas_page] = texture;
                    atlas_page
                }
                None => {
                    let atlas_page = atlas.pages.len();
                    atlas.pages.push(texture);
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
             in and {} read ahead from {} reads ({} ms), {} pages emptied ({} frames off), {} \
             misses waited a frame, {} found no room, {} pages compacted ({} frames kept)",
            self.usage(),
            self.slots.len(),
            stats.misses,
            stats.drawn_in,
            stats.read_ahead,
            stats.reads,
            stats.read_time.as_millis(),
            stats.emptied,
            stats.evicted,
            stats.waited,
            stats.no_room,
            stats.compacted,
            stats.kept,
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
        let first = pool.place(false, extent, 1, true, true);
        assert_eq!((first.place, first.created), (Some((0, [0, 0])), true));
        pool.pages[0].as_mut().unwrap().atlas_page = Some(10);
        pool.pages[0].as_mut().unwrap().slots.push(7);
        let second = pool.place(true, extent, 2, true, true);
        assert_eq!((second.place, second.created), (Some((1, [0, 0])), true));
        pool.pages[1].as_mut().unwrap().atlas_page = Some(11);
        pool.pages[1].as_mut().unwrap().slots.push(8);
        assert_eq!(pool.bytes(), plain + house);

        // No room for a third page: the plain page, drawn at frame 1, is
        // emptied and reused at frame 3.
        let third = pool.place(false, extent, 3, true, true);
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
        let none = pool.place(false, extent, 4, true, true);
        assert_eq!(none, Placement::default());
        assert_eq!(pool.bytes(), plain + house);

        // A house tile at frame 6: the plain page (older) is taken out, its
        // atlas page freed, and a house page made there within the budget.
        pool.pages[1]
            .as_mut()
            .unwrap()
            .used
            .store(5, Ordering::Relaxed);
        let fourth = pool.place(true, extent, 6, false, true);
        assert_eq!(fourth.place, Some((0, [0, 0])));
        assert!(fourth.created);
        assert_eq!((fourth.evicted, fourth.removed), (vec![9], vec![10]));
        let page = pool.pages[0].as_ref().unwrap();
        assert_eq!((page.house, page.atlas_page), (true, Some(10)));
        assert_eq!(pool.bytes(), 2 * house);
        assert!(pool.bytes() <= pool.budget);

        // Too large for a page at all.
        assert_eq!(
            pool.place(false, tile_extent([16, 4]), 9, true, true),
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
        let slot = budget.add_slot(&id, [1, 2], [3, 4], false);
        budget.add_key(&key(0), &id);
        let blank = ShpSpriteEntry {
            custom_palette: false,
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
        let placement = budget.pool.place(false, tile_extent([3, 4]), 3, true, true);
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

    /// A full pool with every page drawn in the last two frames has room
    /// only on the shelves left; without `evict` no page is emptied, and a
    /// page placed on counts as drawn then.
    #[test]
    fn a_pool_says_whether_it_has_room_and_places_without_emptying() {
        let mut pool = Pool::new(page_bytes(16, false), 16);
        let extent = tile_extent([8, 8]);
        assert!(pool.has_room(false, extent, 1, true, false));
        assert!(
            !pool.has_room(false, extent, 1, false, false),
            "no atlas page"
        );
        pool.place(false, extent, 1, true, true);
        assert_eq!(
            pool.pages[0].as_ref().unwrap().used(),
            1,
            "placed counts as drawn"
        );
        pool.pages[0].as_mut().unwrap().slots.push(3);
        // The one page is full and was placed on at frame 1.
        assert!(!pool.has_room(false, extent, 2, true, true));
        assert!(
            !pool.has_room(true, extent, 2, true, true),
            "no budget for a house page"
        );
        assert!(pool.has_room(false, extent, 3, true, true));
        assert!(!pool.has_room(false, extent, 3, true, false));
        assert_eq!(
            pool.place(false, extent, 3, true, false),
            Placement::default()
        );
        assert_eq!(pool.pages[0].as_ref().unwrap().slots, [3], "not emptied");
        let emptied = pool.place(false, extent, 3, true, true);
        assert_eq!(
            (emptied.place, emptied.evicted),
            (Some((0, [0, 0])), vec![3])
        );
    }

    fn frame_id(frame: usize, deferred: bool) -> PictureFrameId {
        PictureFrameId {
            file: "ANIM.png".into(),
            size: None,
            frame,
            deferred,
        }
    }

    /// One read of a file brings in its frames not on a page around the
    /// last asked for: up to [`READ_AHEAD_FRAMES`] past it first, then those
    /// before it, within the bytes left, in frame order.
    #[test]
    fn a_read_brings_in_the_files_frames_near_those_asked_for() {
        let mut budget = PictureBudget::new(4 * page_bytes(64, false), 64);
        let slots: Vec<u32> = (0..20)
            .map(|frame| budget.add_slot(&frame_id(frame, false), [0, 0], [8, 8], false))
            .collect();
        let other = PictureFrameId {
            file: "OTHER.png".into(),
            ..frame_id(5, false)
        };
        budget.add_slot(&other, [0, 0], [8, 8], false);
        budget.slots[slots[4] as usize].page = Some(0);
        budget.slots[slots[6] as usize].failed = true;
        let file: PictureFile = ("ANIM.png".into(), None);
        let all = budget.read_list(&file, &[slots[5]], u64::MAX, true);
        let frames: Vec<(usize, bool)> = all
            .iter()
            .map(|&(slot, asked)| (budget.slots[slot as usize].id.frame, asked))
            .collect();
        let mut expected: Vec<(usize, bool)> = (0..=5 + READ_AHEAD_FRAMES)
            .filter(|&frame| frame != 4 && frame != 6)
            .map(|frame| (frame, frame == 5))
            .collect();
        expected.sort();
        assert_eq!(frames, expected);

        // Room for the frame asked for and two more: the two after it.
        let tile = tile_bytes(tile_extent([8, 8]), false);
        let few = budget.read_list(&file, &[slots[5]], 3 * tile, true);
        let frames: Vec<usize> = few
            .iter()
            .map(|&(slot, _)| budget.slots[slot as usize].id.frame)
            .collect();
        assert_eq!(frames, [5, 7, 8]);
    }

    /// A key wanted before it is drawn is asked for like a drawn one, once,
    /// and not while its frame is on a page.
    #[test]
    fn a_wanted_frame_is_asked_for_without_a_draw() {
        let mut budget = PictureBudget::new(page_bytes(16, false), 16);
        let id = frame_id(0, false);
        let slot = budget.add_slot(&id, [0, 0], [3, 4], false);
        budget.add_key(&key(0), &id);
        budget.want(&key(0));
        budget.want(&key(0));
        budget.want(&key(1));
        assert_eq!(budget.take_demand(), [slot]);
        budget.slots[slot as usize].page = Some(0);
        budget.want(&key(0));
        assert!(budget.take_demand().is_empty(), "on a page: not asked for");

        // Warming its type asks for it off a page, and on one marks its
        // page drawn.
        budget.slots[slot as usize].page = None;
        let other_house = ShpSpriteKey {
            house_color: crate::rules::house_colors::HouseColorIndex(1),
            ..key(0)
        };
        budget.add_key(&other_house, &id);
        assert_eq!(budget.type_slots["BOOM"], [slot], "each slot once");
        budget.warm_type("BOOM");
        budget.warm_type("NONE");
        assert_eq!(budget.take_demand(), [slot]);
        let placement = budget.pool.place(false, tile_extent([3, 4]), 1, true, true);
        let (page, _) = placement.place.unwrap();
        budget.slots[slot as usize].page = Some(page);
        budget.frame = 7;
        budget.warm_type("BOOM");
        assert_eq!(budget.pool.pages[page].as_ref().unwrap().used(), 7);
        assert!(budget.take_demand().is_empty());
    }

    /// A budget of two plain pages 64 texels square, four 20x20 frames of
    /// `INF.png` on each (keys frames 0-7), drawn from atlas pages 10 and 11,
    /// and a ninth frame of the file on the blank page (atlas page 5): a
    /// phone's pool, every page full of one infantry's frames.
    fn full_budget() -> (
        PictureBudget,
        HashMap<ShpSpriteKey, ShpSpriteEntry>,
        HashMap<PictureFrameId, Option<PictureFramePlace>>,
    ) {
        let mut budget = PictureBudget::new(2 * page_bytes(64, false), 64);
        budget.blank = Some(5);
        budget.atlas_pool = vec![None; 12];
        let (mut entries, mut frames) = (HashMap::new(), HashMap::new());
        for frame in 0..9 {
            let id = PictureFrameId {
                file: "INF.png".into(),
                size: None,
                frame,
                deferred: false,
            };
            let slot = budget.add_slot(&id, [0, 0], [20, 20], false);
            budget.add_key(&key(frame as u16), &id);
            let blank = ShpSpriteEntry {
                custom_palette: false,
                uv_origin: [0.0; 2],
                uv_size: [0.0; 2],
                pixel_size: [20.0; 2],
                offset_x: 0.0,
                offset_y: 0.0,
                canvas_rect: [0.0, 0.0, 20.0, 20.0],
                extended: true,
                page: 5,
                source_palette: 0,
            };
            entries.insert(key(frame as u16), blank);
            frames.insert(
                id,
                Some(PictureFramePlace {
                    page: 5,
                    uv_origin: [0.0; 2],
                    uv_size: [0.0; 2],
                    canvas: [20, 20],
                    origin: [0, 0],
                    size: [20, 20],
                }),
            );
            if frame == 8 {
                break;
            }
            let placement = budget
                .pool
                .place(false, tile_extent([20, 20]), 0, true, true);
            let (page, at) = placement.place.unwrap();
            if placement.created {
                let atlas_page = 10 + page;
                budget.pool.pages[page].as_mut().unwrap().atlas_page = Some(atlas_page);
                budget.atlas_pool[atlas_page] = Some(page);
            }
            budget
                .set_resident(slot, page, at, &mut entries, &mut frames)
                .unwrap();
        }
        assert_eq!(budget.pool.pages.len(), 2, "the budget is spent");
        (budget, entries, frames)
    }

    /// The invisible new unit (an iPhone, 160 MiB of pages): every page
    /// holds a frame on screen, so the frame of a unit just built, drawn
    /// from the blank page, finds no page to empty however long the camera
    /// stays, and the hook used to drop its ask every frame. A compaction
    /// empties the page whose frames on screen take the least room, keeps
    /// those to be read again, and leaves room for both; the page with the
    /// other frame on screen is not touched.
    #[test]
    fn a_frame_no_page_has_room_for_has_a_page_compacted_for_it() {
        let (mut budget, mut entries, mut frames) = full_budget();
        let new_unit = budget.slot_index[&PictureFrameId {
            file: "INF.png".into(),
            size: None,
            frame: 8,
            deferred: false,
        }];
        let extent = tile_extent([20, 20]);
        for hook in 1..=30 {
            budget.frame = hook;
            // One frame on screen on each page, and the new unit's.
            for frame in [0, 4, 8] {
                let entry = entries[&key(frame)];
                budget.drawn(&key(frame), &entry);
            }
            assert_eq!(budget.take_demand(), [new_unit], "asked for every frame");
            assert!(
                !budget.has_room(new_unit, true, true),
                "hook {hook}: no page can be emptied while its frame on screen is drawn"
            );
        }

        let kept = budget
            .compact(new_unit, COMPACT_FILES, &mut entries, &mut frames)
            .expect("a page compacted");
        assert_eq!(kept, [0], "only the frame on screen is kept");
        for frame in 0..4 {
            assert_eq!(entries[&key(frame)].page, 5, "frame {frame} off its page");
        }
        for frame in 4..8 {
            assert_eq!(entries[&key(frame)].page, 11, "the other page is untouched");
        }
        assert_eq!(budget.stats.compacted, 1);
        assert!(
            budget.has_room(new_unit, true, false),
            "room without emptying"
        );
        // The hook then reads the kept frame and the new one onto it.
        for slot in [kept[0], new_unit] {
            let placement = budget.pool.place(false, extent, budget.frame, true, false);
            let (page, at) = placement.place.expect("room on the compacted page");
            assert_eq!((page, placement.evicted.len()), (0, 0));
            budget
                .set_resident(slot, page, at, &mut entries, &mut frames)
                .unwrap();
        }
        assert_eq!(entries[&key(0)].page, 10);
        assert_eq!(entries[&key(8)].page, 10, "the new unit is drawn");
    }

    /// A page is compacted only when its frames on screen and the frame
    /// asked for take at most half of it: with more on screen the frame
    /// waits, as the screen's frames come first.
    #[test]
    fn a_page_mostly_on_screen_is_not_compacted() {
        let (mut budget, mut entries, mut frames) = full_budget();
        budget.frame = 5;
        for frame in [0, 1, 2, 4, 5, 6] {
            let entry = entries[&key(frame)];
            budget.drawn(&key(frame), &entry);
        }
        assert_eq!(
            budget.compact(8, COMPACT_FILES, &mut entries, &mut frames),
            None
        );
        assert_eq!(entries[&key(3)].page, 10, "nothing emptied");
        assert_eq!(budget.stats.compacted, 0);

        // Two hooks later nothing on page 11 is drawn any more: an ordinary
        // eviction has room, a compaction keeps nothing of it.
        budget.frame = 7;
        for frame in [0, 1, 2] {
            let entry = entries[&key(frame)];
            budget.drawn(&key(frame), &entry);
        }
        assert!(budget.has_room(8, true, true));
        assert_eq!(
            budget.compact(8, COMPACT_FILES, &mut entries, &mut frames),
            Some(vec![])
        );
        assert_eq!(entries[&key(4)].page, 5);
        assert_eq!(entries[&key(0)].page, 10, "the page on screen stays");
    }

    /// A compaction reads again at most `max_files` files for the frames
    /// it keeps: a page whose frames on screen come from more waits, until
    /// the frame asked for has waited [`STARVED_HOOKS`] hooks and the hook
    /// lifts the limit.
    #[test]
    fn a_compaction_reads_few_files_again() {
        let (mut budget, mut entries, mut frames) = full_budget();
        budget.slots[5].id.file = "OTHER.png".into();
        budget.frame = 5;
        // Page 10 has three frames on screen (too many to compact); page 11
        // two, from two files.
        for frame in [0, 1, 2, 4, 5] {
            let entry = entries[&key(frame)];
            budget.drawn(&key(frame), &entry);
        }
        assert_eq!(budget.compact(8, 1, &mut entries, &mut frames), None);
        assert_eq!(entries[&key(4)].page, 11, "nothing emptied");
        assert_eq!(
            budget.compact(8, 2, &mut entries, &mut frames),
            Some(vec![4, 5])
        );
        assert_eq!(entries[&key(7)].page, 5);
        assert_eq!(entries[&key(0)].page, 10);
    }

    /// The budget by device: iPhone and iPad small, desktop and 8 GiB large,
    /// other phones in between unless they say 4 GiB or less.
    #[test]
    fn the_budget_follows_the_device() {
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Safari/604.1";
        let ipad = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Version/18.0 Safari/605.1.15";
        let android = "Mozilla/5.0 (Linux; Android 14; Pixel 8) Chrome/130.0 Mobile Safari/537.36";
        let desktop = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/130.0 Safari/537.36";
        assert_eq!(device_kind(iphone, 5.0), (true, true));
        assert_eq!(device_kind(ipad, 5.0), (true, true));
        assert_eq!(device_kind(ipad, 0.0), (false, false), "a Mac");
        assert_eq!(device_kind(android, 5.0), (false, true));
        assert_eq!(device_kind(desktop, 0.0), (false, false));
        assert_eq!(device_budget_mb(true, true, None).0, SMALL_BUDGET_MB);
        assert_eq!(device_budget_mb(true, true, Some(8.0)).0, SMALL_BUDGET_MB);
        assert_eq!(device_budget_mb(false, false, None).0, LARGE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, false, Some(4.0)).0, LARGE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, true, Some(8.0)).0, LARGE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, true, None).0, MOBILE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, true, Some(6.0)).0, MOBILE_BUDGET_MB);
        assert_eq!(device_budget_mb(false, true, Some(4.0)).0, SMALL_BUDGET_MB);
    }
}
