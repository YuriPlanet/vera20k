//! Terrain cell storage the presentation copy of the world keeps in step by
//! copying only the chunks a write changed (docs/en/sim-thread.md,
//! [`SharedChunks`]).
//!
//! `CellClass::RecalcAttributes @ 0x0047D2B0` runs whenever an object marks
//! or leaves a cell, and almost always derives the attributes the cell
//! already holds. [`TerrainCells::begin_shadow`] gives that recalc a private copy
//! of its one cell: reads and writes of that index use the copy, and
//! [`TerrainCells::end_shadow`] writes it back only if it differs, so an
//! unchanged recalc marks nothing for the copy to take. Until then the stored
//! cell is the cell as the recalc found it ([`TerrainCells::before_recalc`]),
//! and only the fields a recalc writes can differ ([`recalc_fields_eq`]).

use std::ops::{Index, IndexMut};
use std::sync::OnceLock;

use super::ResolvedTerrainCell;
use crate::map::bridge_facts::{BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL};
use crate::rules::terrain_rules::LandType;
use crate::util::lookup_hash::LookupMap;
use crate::util::synced::SharedChunks;

/// Bridge flag mask covering every flag that can alter cliff or bridge-deck
/// height checks in line-of-fire and range queries.
const BRIDGE_HEIGHT_FLAGS: u32 = BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_ANCHOR_SELF;

/// Monotonic whole-grid summary maintained alongside [`TerrainCells::hot`].
///
/// Whenever `TerrainCells::hot_fast_valid` is true, this summary is a sound
/// superset of every cell in the grid (exact after construction or full
/// `refresh_hot`, and monotonically widened by incremental/shadow updates).
/// When `hot_fast_valid` is false, readers receive [`Self::CONSERVATIVE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TerrainSummary {
    pub has_water: bool,
    pub any_slope: bool,
    pub any_bridge_height_flag: bool,
    pub min_level_signed: i8,
    pub max_level_signed: i8,
    pub min_level_unsigned: u8,
    pub max_level_unsigned: u8,
    pub empty: bool,
}

impl TerrainSummary {
    pub const EMPTY: Self = Self {
        has_water: false,
        any_slope: false,
        any_bridge_height_flag: false,
        min_level_signed: i8::MAX,
        max_level_signed: i8::MIN,
        min_level_unsigned: u8::MAX,
        max_level_unsigned: u8::MIN,
        empty: true,
    };

    pub const CONSERVATIVE: Self = Self {
        has_water: true,
        any_slope: true,
        any_bridge_height_flag: true,
        min_level_signed: i8::MIN,
        max_level_signed: i8::MAX,
        min_level_unsigned: 0,
        max_level_unsigned: u8::MAX,
        empty: false,
    };

    #[inline]
    pub fn include(&mut self, cell: HotTerrainCell) {
        if cell.land_type == LandType::Water.as_index() {
            self.has_water = true;
        }
        if cell.slope_type != 0 {
            self.any_slope = true;
        }
        if (cell.raw_flags & BRIDGE_HEIGHT_FLAGS) != 0 {
            self.any_bridge_height_flag = true;
        }
        let signed = cell.level as i8;
        if self.empty {
            self.min_level_signed = signed;
            self.max_level_signed = signed;
            self.min_level_unsigned = cell.level;
            self.max_level_unsigned = cell.level;
            self.empty = false;
        } else {
            self.min_level_signed = self.min_level_signed.min(signed);
            self.max_level_signed = self.max_level_signed.max(signed);
            self.min_level_unsigned = self.min_level_unsigned.min(cell.level);
            self.max_level_unsigned = self.max_level_unsigned.max(cell.level);
        }
    }

    #[inline]
    pub fn merge(&mut self, other: Self) {
        if other.empty {
            return;
        }
        if self.empty {
            *self = other;
            return;
        }
        self.has_water |= other.has_water;
        self.any_slope |= other.any_slope;
        self.any_bridge_height_flag |= other.any_bridge_height_flag;
        self.min_level_signed = self.min_level_signed.min(other.min_level_signed);
        self.max_level_signed = self.max_level_signed.max(other.max_level_signed);
        self.min_level_unsigned = self.min_level_unsigned.min(other.min_level_unsigned);
        self.max_level_unsigned = self.max_level_unsigned.max(other.max_level_unsigned);
    }

    /// Single level shared by every cell when the grid is non-empty and has no
    /// sloped cells.
    #[inline]
    pub const fn uniform_flat_level(&self) -> Option<u8> {
        if !self.empty && !self.any_slope && self.min_level_unsigned == self.max_level_unsigned {
            Some(self.min_level_unsigned)
        } else {
            None
        }
    }

    /// True when no pair of cells in the grid can satisfy a cliff step (`>= 4`
    /// levels) under either signed or unsigned level rules, and no cell has a
    /// bridge-deck height flag.
    #[inline]
    pub const fn no_cliffs(&self) -> bool {
        if self.any_bridge_height_flag {
            return false;
        }
        if self.empty {
            return true;
        }
        (self.max_level_signed as i32 - self.min_level_signed as i32) < 4
            && (self.max_level_unsigned as i32 - self.min_level_unsigned as i32) < 4
    }

    /// True when every cell shares one flat level with zero slopes and zero
    /// bridge-deck height flags.
    #[inline]
    pub const fn uniform_flat_no_cliffs(&self) -> bool {
        self.uniform_flat_level().is_some() && !self.any_bridge_height_flag
    }
}

/// Dense 8-byte per-cell hot terrain column (level, slope, land, zone, raw
/// bridge flags). Keeps hot ground-height, bridge-flag, and `PlainCell` reads
/// inside L2 cache (~320 KB on a 200x200 map) instead of striding across the
/// ~256-byte `ResolvedTerrainCell` records (~10 MB).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HotTerrainCell {
    pub level: u8,
    pub slope_type: u8,
    pub land_type: u8,
    pub zone_type: u8,
    pub raw_flags: u32,
}

const _: () = assert!(std::mem::size_of::<HotTerrainCell>() == 8);

impl HotTerrainCell {
    #[inline]
    pub(crate) fn of(cell: &ResolvedTerrainCell) -> Self {
        Self {
            level: cell.level,
            slope_type: cell.slope_type,
            land_type: cell.land_type,
            zone_type: cell.zone_type,
            raw_flags: cell.bridge_facts.raw_flags,
        }
    }
}

/// Immutable terrain for a map picture. Most cells differ only by position.
/// Keep one copy of each exact combination of tile, bridge, land and other
/// attributes. Position is implicit in a regular row-major slot. Hot draw
/// loops borrow the attributes directly. Sparse queries that require a
/// positioned reference materialize only their individual cells.
#[derive(Debug, Clone)]
struct PictureTerrain {
    width: usize,
    keys: Vec<u32>,
    variants: Vec<ResolvedTerrainCell>,
    positioned: Vec<OnceLock<Box<ResolvedTerrainCell>>>,
    expanded: OnceLock<SharedChunks<ResolvedTerrainCell>>,
}

/// Only needed during the two ordered map sweeps. Recalculation borrows a
/// single positioned cell, and publishes its new attribute index before the
/// next cell reads its neighbours. The lookup never supplies iteration order.
#[derive(Debug, Clone, Default)]
struct PictureLoad {
    lookup: LookupMap<ResolvedTerrainCell, u32>,
    original: Option<ResolvedTerrainCell>,
    writes: u64,
}

impl PictureTerrain {
    fn new(width: usize, count: usize) -> Self {
        Self {
            width,
            keys: Vec::with_capacity(count),
            variants: Vec::new(),
            positioned: (0..count).map(|_| OnceLock::new()).collect(),
            expanded: OnceLock::new(),
        }
    }

    fn intern(
        &mut self,
        load: &mut PictureLoad,
        index: usize,
        mut cell: ResolvedTerrainCell,
    ) -> u32 {
        use std::collections::hash_map::Entry;
        let position = (cell.rx, cell.ry);
        cell.rx = 0;
        cell.ry = 0;
        match load.lookup.entry(cell) {
            Entry::Occupied(slot) => *slot.get(),
            Entry::Vacant(slot) if self.variants.len() < (self.positioned.len() / 12).max(256) => {
                let id = self.variants.len() as u32;
                self.variants.push(slot.key().clone());
                slot.insert(id);
                id
            }
            Entry::Vacant(slot) => {
                // Bound the lookup on high-entropy maps. A unique record
                // beyond the budget lives only at its own position.
                let mut cell = slot.into_key();
                (cell.rx, cell.ry) = position;
                self.positioned[index] = OnceLock::from(Box::new(cell));
                u32::MAX
            }
        }
    }

    fn pack(cells: &SharedChunks<ResolvedTerrainCell>, width: u16) -> Option<Self> {
        let width = usize::from(width);
        if width == 0 || cells.is_empty() {
            return None;
        }
        let mut picture = Self::new(width, cells.len());
        let mut load = PictureLoad::default();
        for (index, cell) in cells.iter().enumerate() {
            if usize::from(cell.rx) != index % width || usize::from(cell.ry) != index / width {
                return None;
            }
            let id = picture.intern(&mut load, index, cell.clone());
            if id == u32::MAX {
                return None;
            }
            picture.keys.push(id);
        }
        Some(picture)
    }

    // Direct object/bridge writes override their slots. Bulk readers can
    // still borrow the common attributes without allocating a positioned copy.
    fn attributes(&self, index: usize) -> Option<&ResolvedTerrainCell> {
        if let Some(cell) = self.positioned.get(index)?.get() {
            return Some(cell);
        }
        Some(&self.variants[*self.keys.get(index)? as usize])
    }

    fn decode(&self, index: usize) -> ResolvedTerrainCell {
        let mut cell = self
            .attributes(index)
            .expect("existing terrain slot")
            .clone();
        cell.rx = (index % self.width) as u16;
        cell.ry = (index / self.width) as u16;
        cell
    }

    fn get(&self, index: usize) -> Option<&ResolvedTerrainCell> {
        if let Some(full) = self.expanded.get() {
            return full.get(index);
        }
        Some(
            self.positioned
                .get(index)?
                .get_or_init(|| Box::new(self.decode(index))),
        )
    }

    fn edit(&mut self, index: usize) -> Option<&mut ResolvedTerrainCell> {
        self.get(index)?;
        self.positioned[index].get_mut().map(Box::as_mut)
    }

    // Preserve the ordinary whole-grid and mutation contracts for uncommon
    // callers. Rendering itself has no need to reconstruct this array.
    fn expand(&self) -> SharedChunks<ResolvedTerrainCell> {
        log::info!("Expanding map picture terrain for a full grid query");
        let mut cells = SharedChunks::new();
        for i in 0..self.keys.len() {
            cells.push(self.decode(i));
        }
        cells
    }
}

#[derive(Debug, Clone)]
pub struct TerrainCells {
    picture: Option<Box<PictureTerrain>>,
    loading: Option<Box<PictureLoad>>,
    cells: SharedChunks<ResolvedTerrainCell>,
    /// Dense 8-byte hot column kept in sync with `cells` outside active shadows.
    hot: Vec<HotTerrainCell>,
    /// Maintained whole-grid summary valid whenever `hot_fast_valid` is true.
    summary: TerrainSummary,
    /// True iff `shadow.is_none() && !hot_all_dirty && hot_dirty_indices.is_empty()`.
    /// Lets `hot_cell` dispatch to a single branch + indexed load in hot loops.
    hot_fast_valid: bool,
    /// True when whole-grid mutable access or >16 single-cell mutable accesses
    /// outside a shadow may have diverged `cells` from `hot` until `refresh_hot`.
    hot_all_dirty: bool,
    /// Single-cell indices handed out mutably outside a shadow and not yet
    /// mirrored into `hot`.
    hot_dirty_indices: Vec<usize>,
    /// The recalc's private copy of one cell, by index.
    shadow: Option<(usize, ResolvedTerrainCell)>,
    /// Lock-free per-cell memo of `recalc_resident_bridge_cell_is_noop`.
    /// Transient and never synced or cloned; cleared on any terrain cell write.
    recalc_noop_memo: super::recalc_catalog::RecalcNoopMemo,
}

impl Default for TerrainCells {
    fn default() -> Self {
        Self {
            cells: SharedChunks::new(),
            hot: Vec::new(),
            summary: TerrainSummary::EMPTY,
            picture: None,
            loading: None,
            hot_fast_valid: true,
            hot_all_dirty: false,
            hot_dirty_indices: Vec::new(),
            shadow: None,
            recalc_noop_memo: super::recalc_catalog::RecalcNoopMemo::default(),
        }
    }
}

impl TerrainCells {
    pub(super) fn new(cells: Vec<ResolvedTerrainCell>) -> Self {
        Self::from_chunks(cells.into())
    }

    pub(super) fn from_chunks(cells: SharedChunks<ResolvedTerrainCell>) -> Self {
        let mut hot = Vec::with_capacity(cells.len());
        let mut summary = TerrainSummary::EMPTY;
        for cell in &cells {
            let entry = HotTerrainCell::of(cell);
            summary.include(entry);
            hot.push(entry);
        }
        Self {
            cells,
            hot,
            summary,
            picture: None,
            loading: None,
            hot_fast_valid: true,
            hot_all_dirty: false,
            hot_dirty_indices: Vec::new(),
            shadow: None,
            recalc_noop_memo: super::recalc_catalog::RecalcNoopMemo::default(),
        }
    }

    pub(super) fn start_picture(width: u16, count: usize) -> Self {
        Self {
            picture: Some(Box::new(PictureTerrain::new(usize::from(width), count))),
            loading: Some(Box::default()),
            hot: Vec::with_capacity(count),
            ..Self::default()
        }
    }

    pub(super) fn push_picture(&mut self, cell: ResolvedTerrainCell) {
        let picture = self.picture.as_mut().expect("building a picture");
        let load = self.loading.as_mut().expect("picture lookup");
        let index = picture.keys.len();
        debug_assert_eq!(
            index,
            usize::from(cell.ry) * picture.width + usize::from(cell.rx)
        );
        let hot = HotTerrainCell::of(&cell);
        self.summary.include(hot);
        self.hot.push(hot);
        let key = picture.intern(load, index, cell);
        picture.keys.push(key);
    }

    pub(super) fn finish_picture(&mut self) {
        debug_assert!(self.shadow.is_none());
        self.refresh_hot();
        if let Some(mut load) = self.loading.take() {
            // One-off references and sparse writes made by object placement
            // can now go back into the same shared attribute table.
            let picture = self.picture.as_mut().expect("picture storage");
            for i in 0..picture.keys.len() {
                if let Some(cell) = picture.positioned[i].take() {
                    picture.keys[i] = picture.intern(&mut load, i, *cell);
                }
            }
            log::info!(
                "Loaded picture terrain directly with {} slots and {} shared records",
                picture.keys.len(),
                picture.variants.len()
            );
        }
    }

    pub(super) fn picture(&mut self, width: u16) -> Option<Self> {
        debug_assert!(self.shadow.is_none());
        self.refresh_hot();
        let picture = match &self.picture {
            Some(ready) => (**ready).clone(),
            None => PictureTerrain::pack(&self.cells, width)?,
        };
        Some(Self {
            hot: self.hot.clone(),
            summary: self.summary,
            picture: Some(Box::new(picture)),
            ..Self::default()
        })
    }

    pub(super) fn regional_summary(&self) -> Option<(u16, usize, usize)> {
        self.cells.regional_summary()
    }

    pub(super) fn enable_regional_storage(&mut self, width: u16, height: u16, tile: u16) -> bool {
        if self.loading.is_some() || self.shadow.is_some() {
            return false;
        }
        if self.regional_summary().is_some() {
            return self.cells.has_regional_layout(width, height, tile);
        }
        if usize::from(width).checked_mul(usize::from(height)) != Some(self.len())
            || width == 0 || height == 0 || !(8..=512).contains(&tile)
        {
            return false;
        }
        // A completed compressed map must be materialized before claiming
        // independent physical tile storage. The dense hot cache is derived.
        self.refresh_hot();
        self.thaw();
        self.cells.enable_regional_storage(width, height, tile)
    }

    /// Publish already-computed local overlay projections at one barrier.
    /// The hot column and summary stay with the ordered coordinator.
    pub(super) fn publish_regional_projections<R>(
        &mut self,
        edits: Vec<(usize, ResolvedTerrainCell)>,
        dispatch: impl FnOnce(Vec<crate::util::synced::RegionalChunkEdit<'_, ResolvedTerrainCell>>) -> R,
    ) -> Option<R> {
        if self.shadow.is_some() || self.picture.is_some() || self.regional_summary().is_none() {
            return None;
        }
        let hot: Vec<_> = edits.iter().map(|(index, cell)| (*index, HotTerrainCell::of(cell))).collect();
        let report = self.cells.publish_regional_unique(edits, dispatch)?;
        if !hot.is_empty() {
            self.recalc_noop_memo.clear();
            for (index, cell) in hot {
                if let Some(dst) = self.hot.get_mut(index) {
                    *dst = cell;
                }
                self.summary.include(cell);
            }
            // Match the original shadow commit: unrelated pending direct
            // edits remain pending until the native refresh boundary.
            self.hot_fast_valid = !self.hot_all_dirty && self.hot_dirty_indices.is_empty();
        }
        Some(report)
    }

    pub(super) fn is_picture(&self) -> bool {
        self.picture.is_some()
    }

    pub(super) fn coord(&self, index: usize) -> (u16, u16) {
        match &self.picture {
            Some(p) => ((index % p.width) as u16, (index / p.width) as u16),
            None => (self[index].rx, self[index].ry),
        }
    }

    fn thaw(&mut self) {
        self.loading = None;
        if let Some(mut picture) = self.picture.take() {
            self.cells = picture.expanded.take().unwrap_or_else(|| picture.expand());
        }
    }

    #[inline]
    pub(super) fn attributes(&self, index: usize) -> Option<&ResolvedTerrainCell> {
        match &self.picture {
            Some(picture) if !self.is_shadowed(index) => picture.attributes(index),
            _ => self.get(index),
        }
    }

    /// Sound whole-grid summary: O(1) read of the maintained summary when
    /// `hot_fast_valid` is true, or conservative fallback while unrefreshed
    /// direct mutations or an active shadow exist.
    #[inline]
    pub(super) fn summary(&self) -> TerrainSummary {
        if self.hot_fast_valid {
            self.summary
        } else {
            TerrainSummary::CONSERVATIVE
        }
    }

    #[inline]
    fn mark_hot_dirty(&mut self, index: usize) {
        self.recalc_noop_memo.clear();
        self.hot_fast_valid = false;
        if self.hot_all_dirty {
            return;
        }
        if self.hot_dirty_indices.len() >= 16 {
            self.hot_all_dirty = true;
            self.hot_dirty_indices.clear();
        } else if !self.hot_dirty_indices.contains(&index) {
            self.hot_dirty_indices.push(index);
        }
    }

    /// Read the 8-byte hot projection of real cell `index`, falling back to
    /// the cold cell only when shadowed or pending `refresh_hot`.
    #[inline]
    pub(super) fn hot_cell(&self, index: usize) -> HotTerrainCell {
        if self.hot_fast_valid {
            let entry = self.hot[index];
            debug_assert_eq!(
                entry,
                HotTerrainCell::of(self.attributes(index).expect("hot cell exists")),
                "hot terrain column out of sync at index {index}"
            );
            return entry;
        }
        self.hot_cell_slow(index)
    }

    #[cold]
    #[inline(never)]
    fn hot_cell_slow(&self, index: usize) -> HotTerrainCell {
        if let Some((shadowed, cell)) = &self.shadow
            && *shadowed == index
        {
            return HotTerrainCell::of(cell);
        }
        if self.hot_all_dirty || self.hot_dirty_indices.contains(&index) {
            return HotTerrainCell::of(self.attributes(index).expect("real slot"));
        }
        let entry = self.hot[index];
        debug_assert_eq!(
            entry,
            HotTerrainCell::of(self.attributes(index).expect("hot cell exists")),
            "hot terrain column out of sync at index {index}"
        );
        entry
    }

    /// Checked 8-byte hot projection of real cell `index`, returning `None`
    /// when `index >= self.cells.len()` (e.g. sparse/partial test grids).
    #[inline]
    pub(super) fn get_hot(&self, index: usize) -> Option<HotTerrainCell> {
        (index < self.len()).then(|| self.hot_cell(index))
    }

    /// Re-mirror any cells mutated directly outside a shadow into `hot`.
    pub(super) fn refresh_hot(&mut self) {
        if let Some(picture) = &self.picture {
            if self.hot_all_dirty {
                self.summary = TerrainSummary::EMPTY;
                for (i, entry) in self.hot.iter_mut().enumerate() {
                    *entry = HotTerrainCell::of(picture.attributes(i).expect("real slot"));
                    self.summary.include(*entry);
                }
            } else {
                for &i in &self.hot_dirty_indices {
                    if let Some(cell) = picture.attributes(i) {
                        self.hot[i] = HotTerrainCell::of(cell);
                        self.summary.include(self.hot[i]);
                    }
                }
            }
            self.hot_dirty_indices.clear();
            self.hot_all_dirty = false;
            self.hot_fast_valid = self.shadow.is_none();
            return;
        }
        if self.hot_all_dirty {
            let mut summary = TerrainSummary::EMPTY;
            if self.hot.len() == self.cells.len() {
                for (dst, cell) in self.hot.iter_mut().zip(self.cells.iter()) {
                    let entry = HotTerrainCell::of(cell);
                    summary.include(entry);
                    *dst = entry;
                }
            } else {
                self.hot.clear();
                self.hot.reserve(self.cells.len());
                for cell in self.cells.iter() {
                    let entry = HotTerrainCell::of(cell);
                    summary.include(entry);
                    self.hot.push(entry);
                }
            }
            self.summary = summary;
            self.hot_all_dirty = false;
            self.hot_dirty_indices.clear();
        } else if !self.hot_dirty_indices.is_empty() {
            if self.hot.len() != self.cells.len() {
                let mut summary = TerrainSummary::EMPTY;
                self.hot.clear();
                self.hot.reserve(self.cells.len());
                for cell in self.cells.iter() {
                    let entry = HotTerrainCell::of(cell);
                    summary.include(entry);
                    self.hot.push(entry);
                }
                self.summary = summary;
                self.hot_dirty_indices.clear();
            } else {
                for index in self.hot_dirty_indices.drain(..) {
                    if let Some(cell) = self.cells.get(index) {
                        let entry = HotTerrainCell::of(cell);
                        self.hot[index] = entry;
                        self.summary.include(entry);
                    }
                }
            }
        }
        self.hot_fast_valid = self.shadow.is_none();
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.picture
            .as_ref()
            .map_or(self.cells.len(), |p| p.keys.len())
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub(super) fn recalc_noop_memo(&self) -> &super::recalc_catalog::RecalcNoopMemo {
        &self.recalc_noop_memo
    }

    #[inline]
    pub(super) fn clear_recalc_noop_memo(&mut self) {
        self.recalc_noop_memo.clear();
    }

    pub(super) fn writes(&self) -> u64 {
        self.loading
            .as_ref()
            .map_or(self.cells.writes(), |p| p.writes)
    }

    #[inline]
    pub(super) fn get(&self, index: usize) -> Option<&ResolvedTerrainCell> {
        if let Some((shadowed, cell)) = &self.shadow
            && *shadowed == index
        {
            return Some(cell);
        }
        match &self.picture {
            Some(picture) => picture.get(index),
            None => self.cells.get(index),
        }
    }

    pub(super) fn get_mut(&mut self, index: usize) -> Option<&mut ResolvedTerrainCell> {
        if matches!(&self.shadow, Some((shadowed, _)) if *shadowed == index) {
            return self.shadow.as_mut().map(|(_, cell)| cell);
        }
        if self.loading.is_none()
            || self
                .picture
                .as_ref()
                .is_some_and(|p| p.expanded.get().is_some())
        {
            self.thaw();
        }
        self.mark_hot_dirty(index);
        if let (Some(picture), Some(load)) = (&mut self.picture, &mut self.loading) {
            picture.expanded.take();
            load.writes = load.writes.wrapping_add(1);
            return picture.edit(index);
        }
        self.cells.get_mut(index)
    }

    /// Every cell, for whole-grid readers; never inside a shadowed recalc.
    pub(super) fn all(&self) -> &SharedChunks<ResolvedTerrainCell> {
        debug_assert!(self.shadow.is_none(), "whole-grid read inside a recalc");
        match &self.picture {
            Some(picture) => picture.expanded.get_or_init(|| picture.expand()),
            None => &self.cells,
        }
    }

    /// Every cell, for whole-grid writers; never inside a shadowed recalc.
    /// A write still copies only the chunk it lands in.
    pub(super) fn all_mut(&mut self) -> &mut SharedChunks<ResolvedTerrainCell> {
        self.thaw();
        debug_assert!(self.shadow.is_none(), "whole-grid write inside a recalc");
        self.recalc_noop_memo.clear();
        self.hot_fast_valid = false;
        self.hot_all_dirty = true;
        self.hot_dirty_indices.clear();
        &mut self.cells
    }

    pub(super) fn iter(&self) -> impl DoubleEndedIterator<Item = &ResolvedTerrainCell> + '_ {
        self.all().iter()
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut ResolvedTerrainCell> + '_ {
        self.all_mut().iter_mut()
    }

    /// Give a recalc of `index` a private copy of that cell.
    pub(super) fn begin_shadow(&mut self, index: usize) {
        debug_assert!(self.shadow.is_none(), "nested cell recalc");
        if self
            .picture
            .as_ref()
            .is_some_and(|p| p.expanded.get().is_some())
        {
            self.thaw();
        }
        if let (Some(picture), Some(load)) = (&self.picture, &mut self.loading) {
            load.original = (index < picture.keys.len()).then(|| picture.decode(index));
            self.shadow = load.original.clone().map(|cell| (index, cell));
        } else {
            self.thaw();
            self.shadow = self.cells.get(index).cloned().map(|cell| (index, cell));
        }
        if self.shadow.is_some() {
            self.hot_fast_valid = false;
        }
    }

    /// The shadowed cell `index` as the recalc found it, which the stored
    /// cell stays until [`Self::end_shadow`]; none out of range.
    pub(super) fn before_recalc(&self, index: usize) -> Option<&ResolvedTerrainCell> {
        debug_assert!(
            matches!(&self.shadow, Some((shadowed, _)) if *shadowed == index)
                || index >= self.len(),
            "cell {index} read as before a recalc outside its shadow"
        );
        if let Some(load) = &self.loading {
            return load.original.as_ref();
        }
        self.cells.get(index)
    }

    /// Write the recalc's copy back if it changed; an unchanged cell marks
    /// no chunk for the presentation copy to take.
    pub(super) fn end_shadow(&mut self) -> bool {
        let mut published = false;
        if let Some((index, cell)) = self.shadow.take() {
            let original = self.loading.as_mut().and_then(|load| load.original.take());
            let stored = original.as_ref().unwrap_or_else(|| &self.cells[index]);
            let unchanged = recalc_fields_eq(&cell, stored);
            debug_assert_eq!(
                unchanged,
                cell == *stored,
                "a recalc wrote a field recalc_fields_eq does not compare"
            );
            if !unchanged {
                self.recalc_noop_memo.clear();
                let hot_entry = HotTerrainCell::of(&cell);
                if let (Some(picture), Some(load)) = (&mut self.picture, &mut self.loading) {
                    picture.expanded.take();
                    picture.positioned[index].take();
                    picture.keys[index] = picture.intern(load, index, cell);
                    load.writes = load.writes.wrapping_add(1);
                } else {
                    self.cells[index] = cell;
                }
                published = true;
                if let Some(dst) = self.hot.get_mut(index) {
                    *dst = hot_entry;
                }
                self.summary.include(hot_entry);
            }
        }
        self.hot_fast_valid = !self.hot_all_dirty && self.hot_dirty_indices.is_empty();
        published
    }

    pub(super) fn is_shadowed(&self, index: usize) -> bool {
        self.shadow.as_ref().is_some_and(|(slot, _)| *slot == index)
    }

    /// Bring `mirror`, the presentation copy, up to these cells.
    pub(super) fn sync_into(&mut self, mirror: &mut Self) {
        debug_assert!(self.shadow.is_none(), "a sync inside a recalc");
        self.refresh_hot();
        self.thaw();
        mirror.thaw();
        mirror.refresh_hot();
        let src_hot = &self.hot;
        let dst_hot = &mut mirror.hot;
        let mut replaced_all = false;
        let mut synced_ranges = false;
        self.cells.sync_into_ranges(&mut mirror.cells, |range| {
            synced_ranges = true;
            if (range.start == 0 && range.end == src_hot.len()) || dst_hot.len() != src_hot.len() {
                dst_hot.clone_from(src_hot);
                replaced_all = true;
            } else {
                dst_hot[range.clone()].copy_from_slice(&src_hot[range]);
            }
        });
        mirror.shadow = None;
        mirror.hot_fast_valid = true;
        if replaced_all {
            mirror.recalc_noop_memo.clear();
            mirror.summary = self.summary;
        } else if synced_ranges {
            mirror.recalc_noop_memo.clear();
            mirror.summary.merge(self.summary);
        }
    }
}

/// Whether `a` and `b` agree on every field a shadowed recalc writes: the
/// cell recalc (`cell_recalc`) and the overlay projection (`mutation`). The
/// rest keep the stored value through the shadow, so for a shadow and its
/// stored cell this is their equality with fewer compares. A field either
/// comes to write must move to the compared list: a write to an uncompared
/// field is lost whenever the compared ones are unchanged, as
/// [`TerrainCells::end_shadow`] then keeps the stored cell, and only its
/// debug assertion would notice.
pub(super) fn recalc_fields_eq(a: &ResolvedTerrainCell, b: &ResolvedTerrainCell) -> bool {
    let ResolvedTerrainCell {
        // Never written by a recalc.
        rx: _,
        ry: _,
        source_tile_index: _,
        source_sub_tile: _,
        legacy_ice_byte: _,
        filled_clear: _,
        render_offset_x: _,
        render_offset_y: _,
        variant: _,
        terrain_object_blocks: _,
        terrain_object_occupation: _,
        terrain_object_minimap_color: _,
        bridge_facts: _,
        radar_left: _,
        radar_right: _,
        has_damaged_data: _,
        // Compared.
        final_tile_index,
        final_sub_tile,
        is_wood_bridge_repair_tile,
        level,
        tileset_index,
        land_type,
        slope_type,
        template_height,
        height_in_pixels,
        speed_costs,
        accepts_smudge,
        allows_tiberium,
        has_ramp,
        canonical_ramp,
        ground_walk_blocked,
        overlay_blocks,
        overlay_zone_type,
        outside_playfield,
        zone_type,
        base_ground_walk_blocked,
        base_build_blocked,
        base_land_type,
        base_speed_costs,
        has_bridge_deck,
        bridge_walkable,
        bridge_transition,
        bridge_deck_level,
        bridge_layer,
        tube_index,
    } = a;
    *final_tile_index == b.final_tile_index
        && *final_sub_tile == b.final_sub_tile
        && *is_wood_bridge_repair_tile == b.is_wood_bridge_repair_tile
        && *level == b.level
        && *tileset_index == b.tileset_index
        && *land_type == b.land_type
        && *slope_type == b.slope_type
        && *template_height == b.template_height
        && *height_in_pixels == b.height_in_pixels
        && *accepts_smudge == b.accepts_smudge
        && *allows_tiberium == b.allows_tiberium
        && *has_ramp == b.has_ramp
        && *canonical_ramp == b.canonical_ramp
        && *ground_walk_blocked == b.ground_walk_blocked
        && *overlay_blocks == b.overlay_blocks
        && *overlay_zone_type == b.overlay_zone_type
        && *outside_playfield == b.outside_playfield
        && *zone_type == b.zone_type
        && *base_ground_walk_blocked == b.base_ground_walk_blocked
        && *base_build_blocked == b.base_build_blocked
        && *base_land_type == b.base_land_type
        && *has_bridge_deck == b.has_bridge_deck
        && *bridge_walkable == b.bridge_walkable
        && *bridge_transition == b.bridge_transition
        && *bridge_deck_level == b.bridge_deck_level
        && *bridge_layer == b.bridge_layer
        && *tube_index == b.tube_index
        && *speed_costs == b.speed_costs
        && *base_speed_costs == b.base_speed_costs
}

/// Equal cells.
impl PartialEq for TerrainCells {
    fn eq(&self, other: &Self) -> bool {
        self.all() == other.all()
    }
}

impl Index<usize> for TerrainCells {
    type Output = ResolvedTerrainCell;

    #[inline]
    fn index(&self, index: usize) -> &ResolvedTerrainCell {
        self.get(index).expect("terrain cell index in range")
    }
}

impl IndexMut<usize> for TerrainCells {
    #[inline]
    fn index_mut(&mut self, index: usize) -> &mut ResolvedTerrainCell {
        self.get_mut(index).expect("terrain cell index in range")
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn cells() -> TerrainCells {
        TerrainCells::new(
            (0..600)
                .map(|x| super::super::test_flat_cell(x % 300, x / 300))
                .collect(),
        )
    }

    #[test]
    fn direct_picture_load_publishes_one_cell_at_a_time() {
        let mut actual = TerrainCells::start_picture(300, 600);
        let mut expected = cells();
        for cell in expected.iter() {
            actual.push_picture(cell.clone());
        }
        for grid in [&mut actual, &mut expected] {
            for i in 0..600 {
                grid.begin_shadow(i);
                let before = grid.before_recalc(i).unwrap().clone();
                grid[i].slope_type = (i % 5) as u8;
                assert_eq!(grid.before_recalc(i).unwrap(), &before);
                assert_eq!(grid.hot_cell(i).slope_type, (i % 5) as u8);
                assert_eq!(grid.end_shadow(), i % 5 != 0);
            }
            // Direct writes interleaved with another recalc, including
            // enough positions to require a full hot-column refresh.
            for i in 0..20 {
                grid[i].bridge_facts.raw_flags = BRIDGE_HEIGHT_FLAGS;
            }
            grid.begin_shadow(5);
            grid[5].land_type = LandType::Water.as_index();
            grid.end_shadow();
            grid.refresh_hot();
        }
        assert!(actual.cells.is_empty());
        assert!(actual.picture.as_ref().unwrap().expanded.get().is_none());
        assert_eq!(actual.hot, expected.hot);
        assert_eq!(actual.coord(545), (245, 1));
        let snapshot = actual.picture(300).unwrap();
        actual[0].zone_type = 6;
        expected[0].zone_type = 6;
        actual.finish_picture();
        assert!(actual.loading.is_none());
        assert!(actual.is_picture());
        assert!(
            actual
                .picture
                .as_ref()
                .unwrap()
                .positioned
                .iter()
                .all(|slot| slot.get().is_none())
        );
        assert_ne!(snapshot[0], actual[0]);
        for i in 0..600 {
            assert_eq!(actual[i], expected[i]);
        }
        assert!(actual.picture.as_ref().unwrap().expanded.get().is_none());
    }

    #[test]
    fn direct_picture_load_bounds_the_lookup_without_losing_unique_cells() {
        let mut actual = TerrainCells::start_picture(300, 600);
        let mut expected = cells();
        for (index, cell) in expected.iter_mut().enumerate() {
            cell.final_tile_index = index as i32;
            actual.push_picture(cell.clone());
        }
        assert_eq!(actual.loading.as_ref().unwrap().lookup.len(), 256);
        actual.begin_shadow(500);
        actual[500].final_tile_index = 3;
        actual.end_shadow();
        expected[500].final_tile_index = 3;
        actual.finish_picture();
        assert_eq!(actual, expected);
    }

    #[test]
    fn compact_picture_terrain_is_lossless_and_drawing_stays_compact() {
        use super::super::{test_flat_cell, test_grid};
        let mut live = test_grid(700, 4, |x, y| {
            let mut cell = test_flat_cell(x, y);
            cell.level = (x % 5) as u8;
            cell.variant = (x % 3) as u8;
            cell.slope_type = y as u8;
            if x == 410 {
                cell.bridge_facts.raw_flags |= BRIDGE_HEIGHT_FLAGS;
                cell.has_damaged_data = true;
                cell.radar_left = [7, 8, 9];
            }
            cell
        });
        let mut picture = live.picture_placement_snapshot();
        assert!(picture.is_picture());
        assert!(picture.heights().eq(live.heights()));
        for cell in live.iter() {
            let (x, y) = (cell.rx, cell.ry);
            assert_eq!(
                picture.tactical_draw_tile(x, y),
                live.tactical_draw_tile(x, y)
            );
            assert_eq!(picture.hot_cell_at(x, y), live.hot_cell_at(x, y));
            assert_eq!(
                picture.current_tile_radar_metadata(x, y),
                live.current_tile_radar_metadata(x, y)
            );
        }
        let packed = picture.cells.picture.as_ref().unwrap();
        assert!(packed.variants.len() < 100);
        assert!(packed.positioned.iter().all(|slot| slot.get().is_none()));
        assert!(packed.expanded.get().is_none());
        assert_eq!(picture.cell(410, 2), live.cell(410, 2));
        assert_eq!(picture.cell(700, 0), None);
        assert_eq!(
            picture
                .cells
                .picture
                .as_ref()
                .unwrap()
                .positioned
                .iter()
                .filter(|s| s.get().is_some())
                .count(),
            1
        );
        picture.set_cell_level(100, 22);
        assert!(!picture.is_picture());
        assert_ne!(live.cell(100, 0), picture.cell(100, 0));
        live.set_cell_level(100, 22);
        assert!(live.iter().eq(picture.iter()));
    }

    #[test]
    fn compact_picture_terrain_keeps_noncanonical_coordinates() {
        let mut cells = cells();
        cells[3].rx = 200;
        assert!(cells.picture(300).is_none());
        assert_eq!(cells[3].rx, 200);
    }

    /// A copy synced, then changed where `live` was not written, keeps that
    /// change after the next sync only if `live` left the cell alone.
    fn kept_after_sync(live: &mut TerrainCells, index: usize) -> bool {
        let mut copy = TerrainCells::default();
        live.sync_into(&mut copy);
        copy[index].level = copy[index].level.wrapping_add(7);
        let marked = copy[index].level;
        live.sync_into(&mut copy);
        copy[index].level == marked
    }

    #[test]
    fn an_unchanged_recalc_marks_nothing_for_the_copy() {
        let mut live = cells();
        let mut copy = TerrainCells::default();
        live.sync_into(&mut copy);
        live.begin_shadow(2);
        let level = live[2].level;
        live[2].level = level.wrapping_add(1);
        live[2].level = level;
        live.end_shadow();
        copy[2].level = 9;
        live.sync_into(&mut copy);
        assert_eq!(copy[2].level, 9, "the unchanged chunk was not copied");
    }

    /// A change to any field a recalc writes is a change to the cell.
    #[test]
    fn the_recalc_fields_compare_each_field_a_recalc_writes() {
        use super::super::{BridgeLayer, RampDirection};
        use crate::map::tube_facts::TubeId;
        use crate::rules::terrain_rules::SpeedCostProfile;
        let cell = super::super::test_flat_cell(3, 4);
        let writes: [fn(&mut ResolvedTerrainCell); 29] = [
            |c| c.final_tile_index = 7,
            |c| c.final_sub_tile = 7,
            |c| c.is_wood_bridge_repair_tile = true,
            |c| c.level = 7,
            |c| c.tileset_index = None,
            |c| c.land_type = 7,
            |c| c.slope_type = 7,
            |c| c.template_height = 7,
            |c| c.height_in_pixels = 7,
            |c| c.speed_costs = SpeedCostProfile::ZERO,
            |c| c.accepts_smudge = true,
            |c| c.allows_tiberium = true,
            |c| c.has_ramp = true,
            |c| c.canonical_ramp = Some(RampDirection::West),
            |c| c.ground_walk_blocked = true,
            |c| c.overlay_blocks = true,
            |c| c.overlay_zone_type = Some(0),
            |c| c.outside_playfield = true,
            |c| c.zone_type = 7,
            |c| c.base_ground_walk_blocked = true,
            |c| c.base_build_blocked = true,
            |c| c.base_land_type = 7,
            |c| c.base_speed_costs = SpeedCostProfile::ZERO,
            |c| c.has_bridge_deck = true,
            |c| c.bridge_walkable = true,
            |c| c.bridge_transition = true,
            |c| c.bridge_deck_level = 7,
            |c| c.bridge_layer = Some(BridgeLayer::for_overlay(0x18, 0)),
            |c| c.tube_index = Some(TubeId(0)),
        ];
        assert!(recalc_fields_eq(&cell, &cell.clone()));
        for (field, write) in writes.into_iter().enumerate() {
            let mut written = cell.clone();
            write(&mut written);
            assert_ne!(written, cell, "write {field} changes the cell");
            assert!(!recalc_fields_eq(&written, &cell), "write {field}");
        }
    }

    #[test]
    fn a_changed_cell_reaches_the_copy_with_its_chunk_only() {
        let mut live = cells();
        let mut copy = TerrainCells::default();
        live.sync_into(&mut copy);
        live.begin_shadow(1);
        live[1].level = 3;
        // The recalc reads its own write.
        assert_eq!(live.get(1).map(|cell| cell.level), Some(3));
        live.end_shadow();
        copy[599].level = 9;
        live.sync_into(&mut copy);
        assert_eq!(copy[1].level, 3);
        assert_eq!(copy[599].level, 9, "another chunk was not copied");
        assert!(kept_after_sync(&mut live, 300));
    }

    #[test]
    fn spatial_rect_terrain_picture_thaw_and_hot_mirror() {
        let mut live = cells();
        let mut picture = live.picture(300).unwrap();
        let before = live.all().to_vec();
        assert!(picture.enable_regional_storage(300, 2, 8));
        assert!(!picture.is_picture());
        assert_eq!(picture.regional_summary(), Some((8, 38, 600)));
        assert_eq!(picture.all().to_vec(), before);
        let mut mirror = TerrainCells::default();
        picture.sync_into(&mut mirror);
        // Same physical tile, different logical row: both cold and hot
        // copies must cover the actual rectangular dirty tile.
        picture.begin_shadow(300);
        picture[300].level = 4;
        assert!(picture.end_shadow());
        mirror[8].level = 9;
        picture.sync_into(&mut mirror);
        assert_eq!(mirror[300].level, 4);
        assert_eq!(mirror.hot_cell(300).level, 4);
        assert_eq!(mirror[8].level, 9);
        assert_eq!(mirror.hot_cell(8).level, 9);
        assert_eq!(live[300].level, 0);
    }

    #[test]
    fn hot_terrain_column_tracks_shadow_direct_bulk_and_sync_writes() {
        let mut live = cells();
        assert_eq!(live.hot_cell(5), HotTerrainCell::of(&live[5]));

        // Shadow write updates hot on end_shadow and reflects live write mid-shadow.
        live.begin_shadow(5);
        live[5].level = 4;
        live[5].slope_type = 2;
        assert_eq!(live.hot_cell(5).level, 4);
        assert_eq!(live.hot_cell(5).slope_type, 2);
        live.end_shadow();
        assert_eq!(live.hot_cell(5).level, 4);
        assert_eq!(live.hot_cell(5).slope_type, 2);

        // Single-cell direct mutations stay accurate before and after refresh_hot,
        // including overflow past 16 dirty indices.
        for i in 10..30 {
            live[i].bridge_facts.raw_flags = 0x100 + i as u32;
            live[i].zone_type = (i % 7) as u8;
            assert_eq!(live.hot_cell(i).raw_flags, 0x100 + i as u32);
            assert_eq!(live.hot_cell(i).zone_type, (i % 7) as u8);
        }
        live.refresh_hot();
        for i in 10..30 {
            assert_eq!(live.hot_cell(i), HotTerrainCell::of(&live[i]));
        }

        // Presentation mirror sync preserves un-synced direct edits on mirror
        // across both 0-write syncs and subsequent incremental chunk syncs,
        // while replacing mirror's hot column completely on a new/cloned source.
        let mut mirror = TerrainCells::default();
        live.sync_into(&mut mirror);
        assert_eq!(mirror.hot_cell(15), live.hot_cell(15));
        mirror[500].level = 11;
        assert_eq!(mirror.hot_cell(500).level, 11);
        live.sync_into(&mut mirror);
        assert_eq!(mirror.hot_cell(500).level, 11);
        assert_eq!(mirror.hot_cell(500), HotTerrainCell::of(&mirror[500]));
        // Subsequent live edit in chunk 0 copies only chunk 0 into mirror.hot.
        live[1].level = 2;
        live.sync_into(&mut mirror);
        assert_eq!(mirror.hot_cell(1).level, 2);
        assert_eq!(mirror.hot_cell(500).level, 11);
        assert_eq!(mirror.hot_cell(500), HotTerrainCell::of(&mirror[500]));
        // Brand-new source with same cell count and writes == 0 replaces mirror.hot.
        let mut replacement = cells();
        replacement.begin_shadow(5);
        replacement[5].level = 9;
        replacement.end_shadow();
        let mut cloned = replacement.clone();
        assert_eq!(cloned.writes(), 0);
        cloned.sync_into(&mut mirror);
        assert_eq!(mirror.hot_cell(5).level, 9);
        assert_eq!(mirror.hot_cell(1).level, 0);
        assert_eq!(mirror.hot_cell(500).level, 0);
        assert_eq!(mirror.hot_cell(500), HotTerrainCell::of(&mirror[500]));

        // Shadow edge cases: out-of-bounds begin_shadow, direct edit to another
        // cell while shadowed, and refresh_hot called mid-shadow.
        live.begin_shadow(9999);
        live[20].level = 6;
        assert_eq!(live.hot_cell(20).level, 6);
        live.end_shadow();
        assert_eq!(live.hot_cell(20).level, 6);

        live.begin_shadow(25);
        live[25].level = 8;
        live[26].level = 5;
        live.refresh_hot();
        assert_eq!(live.hot_cell(25).level, 8);
        assert_eq!(live.hot_cell(26).level, 5);
        live.end_shadow();
        assert_eq!(live.hot_cell(25).level, 8);
        assert_eq!(live.hot_cell(26).level, 5);
    }

    #[test]
    fn terrain_summary_tracks_water_flat_and_cliff_invariants() {
        let mut live = cells();
        let s = live.summary();
        assert!(!s.has_water);
        assert_eq!(s.uniform_flat_level(), Some(0));
        assert!(s.uniform_flat_no_cliffs());
        assert!(s.no_cliffs());

        // Shadow write adding a small elevation change (< 4) breaks flat, keeps no_cliffs.
        live.begin_shadow(5);
        // Mid-shadow reads conservative fallback.
        assert!(live.summary().has_water);
        assert!(!live.summary().no_cliffs());
        live[5].level = 3;
        live.end_shadow();
        let s = live.summary();
        assert!(!s.has_water);
        assert_eq!(s.uniform_flat_level(), None);
        assert!(!s.uniform_flat_no_cliffs());
        assert!(s.no_cliffs());

        // Raising a cell to level 4 breaks no_cliffs (4 - 0 >= 4).
        live.begin_shadow(6);
        live[6].level = 4;
        live.end_shadow();
        assert!(!live.summary().no_cliffs());
        assert!(!live.summary().has_water);

        // Direct write sets hot_fast_valid = false -> conservative until refresh_hot.
        live[10].land_type = LandType::Water.as_index();
        assert!(live.summary().has_water);
        live.refresh_hot();
        assert!(live.summary().has_water);

        // Structural bridge flag breaks uniform_flat_no_cliffs and no_cliffs.
        let mut flat = cells();
        flat[2].bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
        assert!(!flat.summary().no_cliffs());
        flat.refresh_hot();
        assert!(!flat.summary().no_cliffs());
        assert!(!flat.summary().uniform_flat_no_cliffs());
        assert_eq!(flat.summary().uniform_flat_level(), Some(0));
    }
}
