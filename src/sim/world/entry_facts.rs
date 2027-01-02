//! Entry checks in a batch read the same world. The first worker to
//! publish a cell or blocker lets the others reuse its answer. A worker
//! arriving during the write finishes its own check without waiting.
//!
//! Cell writes and changes to occupants invalidate individual entries.
//! Rotating and protected units also need fresh answers on a new frame.
//! The short tags for open ground wrap more often than the other stamps,
//! so their table is cleared when a tag would be reused.
//!
//! Congestion depends on the mover. Keep a chain only if the walk skipped
//! no mover and stayed on the map. A possible match in the chain's mask
//! makes the next mover repeat the walk. A chain lasts one pass.
//! None of these tables are saved or hashed.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::overlay_types::OverlayId;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntitySlot;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::movement::Code2Chain;
use crate::sim::movement::bump_crush::CrushTarget;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayCell;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectStore;

// The low word holds the even search generation and one jam bit.
// The high word identifies movers that may have appeared on the walk.
const CHAIN_JAMS: u32 = 1;

/// Generation-stamped, lock-free per-batch cache slot for a `Copy` value.
///
/// A table uses an even generation. An equal stamp means the value is
/// ready for readers. One less means a writer has claimed it and another
/// reader must use its own answer. All other stamps are stale.
struct GenSlot<T: Copy> {
    state: AtomicU32,
    value: UnsafeCell<MaybeUninit<T>>,
}

// SAFETY: `T: Copy + Send + Sync`; only the single worker winning the CAS into
// `gen - 1` writes `value` before publishing `gen` with Release, and readers
// synchronize via Acquire before borrowing `value` as `&T` for `&self`.
unsafe impl<T: Copy + Send + Sync> Sync for GenSlot<T> {}

impl<T: Copy> GenSlot<T> {
    #[inline]
    const fn new() -> Self {
        Self {
            state: AtomicU32::new(0),
            value: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }
}

/// A slot belongs to one generation of its table. Only an exclusive
/// borrow can invalidate an entry or start the next generation.
struct FactTable<T: Copy> {
    generation: u32,
    slots: Vec<GenSlot<T>>,
}
impl<T: Copy> FactTable<T> {
    fn new() -> Self {
        Self {
            generation: 2,
            slots: Vec::new(),
        }
    }
    fn resize(&mut self, len: usize) {
        self.slots.resize_with(len, GenSlot::new);
    }
    fn invalidate(&mut self, index: usize) {
        if let Some(slot) = self.slots.get_mut(index) {
            *slot.state.get_mut() = 0;
        }
    }
    fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(2);
        if self.generation == 0 {
            for slot in &mut self.slots {
                *slot.state.get_mut() = 0;
            }
            self.generation = 2;
        }
    }
    #[inline]
    fn get(&self, index: usize) -> Option<&T> {
        let slot = &self.slots[index];
        let ready = self.generation;
        if slot.state.load(Ordering::Acquire) == ready {
            // SAFETY: `ready` is published with Release only after `value` is
            // initialized for this batch, and `value` is not mutated again
            // until the next exclusive change to this table.
            Some(unsafe { (*slot.value.get()).assume_init_ref() })
        } else {
            None
        }
    }

    #[inline]
    fn try_insert(&self, index: usize, facts: T) -> Option<&T> {
        let slot = &self.slots[index];
        let ready = self.generation;
        let writing = ready - 1;
        let prev = slot.state.load(Ordering::Relaxed);
        if prev != ready
            && prev != writing
            && slot
                .state
                .compare_exchange(prev, writing, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        {
            // SAFETY: Winning CAS into `writing` grants exclusive write access
            // to `value` for this generation. `facts: Copy` needs no Drop of
            // any stale bytes, and no reader observes `value` until Release
            // stores `ready`.
            unsafe {
                (*slot.value.get()).write(facts);
            }
            slot.state.store(ready, Ordering::Release);
            // SAFETY: Just initialized and published as immutable for `&self`.
            return Some(unsafe { (*slot.value.get()).assume_init_ref() });
        }
        None
    }
    #[inline]
    fn resolve(
        &self,
        index: usize,
        read: impl FnOnce() -> Option<T>,
        published: impl FnOnce(&T),
    ) -> Option<Fact<'_, T>>
    where
        T: PartialEq,
    {
        if let Some(stored) = self.get(index) {
            debug_assert!(
                !crate::sim::live_read_check_enabled() || read() == Some(*stored),
                "entry facts at {index} changed during a search"
            );
            return Some(Fact::Ref(stored));
        }
        let value = read()?;
        if let Some(answer) = self.try_insert(index, value) {
            published(answer);
            Some(Fact::Ref(answer))
        } else {
            Some(Fact::Owned(value))
        }
    }
}

/// One batch's [`CellFacts`], [`PlainCell`] and code-2 chains by real cell
/// index and [`BlockerFacts`] by entity slot, each kept incrementally across
/// batches and ticks while its underlying world state is unchanged.
pub struct EntryFacts {
    cells: FactTable<CellFacts>,
    /// Each real cell's [`PlainCell`] word, 0 until a search asks. Four bytes
    /// a cell, so a search's flood over open ground touches as few cache
    /// lines as it can. Emptied with `cells`: wholly when every cell's facts
    /// are forgotten (a new `plain_tag`), one by one for the cells written
    /// since the last sync. A whole sync can come several times a tick (each
    /// search a Foot runs at its own turn syncs, and any ore or terrain write
    /// between two empties every cell), so the words are filled where
    /// searches ask rather than rebuilt for the whole map at each sync.
    plain: Vec<AtomicU32>,
    /// The [`PlainCell::TAG`] bits of the words kept since every cell's facts
    /// were last forgotten. Never 0, so a cleared word is never kept.
    plain_tag: u32,
    blockers: FactTable<BlockerFacts>,
    /// Bitset marking cached blocker slots whose `BlockerFacts` depends on
    /// `binary_frame` (actively rotating or invulnerable), cleared on frame
    /// advance so unchanged static blockers stay hot across ticks.
    frame_sensitive_slots: Vec<AtomicU64>,
    /// Entity layout and frame at the last reconciliation.
    last_blockers: Option<(u64, u32)>,
    cells_synced: bool,
    cells_terrain_writes: u64,
    cells_terrain_epoch: u64,
    cells_terrain_dims: (u16, u16),
    cells_has_tubes: bool,
    cells_tube_count: usize,
    cells_terrain_obj_epoch: u64,
    cells_overlay_writes: Option<u64>,
    cells_overlay_mask: Box<[u64; 1024]>,
    cells_bounds: Option<PlayfieldBounds>,
    cells_entity_layout: u64,
    /// Current even generation (>= 2) for `chains` (reset once per batch).
    chains_generation: u32,
    /// Each real cell's ground (`2 * index`) and deck (`2 * index + 1`)
    /// code-2 chain ([`EntryFacts::code2_chain`]).
    chains: Vec<AtomicU64>,
}

impl Default for EntryFacts {
    fn default() -> Self {
        Self {
            cells: FactTable::new(),
            plain: Vec::new(),
            plain_tag: PlainCell::FIRST_TAG,
            blockers: FactTable::new(),
            frame_sensitive_slots: Vec::new(),
            last_blockers: None,
            cells_synced: false,
            cells_terrain_writes: 0,
            cells_terrain_epoch: 0,
            cells_terrain_dims: (0, 0),
            cells_has_tubes: false,
            cells_tube_count: 0,
            cells_terrain_obj_epoch: 0,
            cells_overlay_writes: None,
            cells_overlay_mask: Box::new([0; 1024]),
            cells_bounds: None,
            cells_entity_layout: 0,
            chains_generation: 2,
            chains: Vec::new(),
        }
    }
}

/// A copy starts empty. The facts belong to the batch in flight, and the one
/// copy of a world, the presentation frame (docs/en/sim-thread.md), never
/// searches; a batch rebuilds them from its first ask.
impl Clone for EntryFacts {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for EntryFacts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntryFacts")
            .field("cells", &self.cells.slots.len())
            .field("blockers", &self.blockers.slots.len())
            .finish()
    }
}

impl EntryFacts {
    fn bump_cells_generation(&mut self) {
        self.cells.clear();
        let next_tag = (self.plain_tag + PlainCell::FIRST_TAG) & PlainCell::TAG;
        if next_tag == 0 {
            for word in &mut self.plain {
                *word.get_mut() = 0;
            }
            self.plain_tag = PlainCell::FIRST_TAG;
        } else {
            self.plain_tag = next_tag;
        }
    }

    fn fit_blockers(&mut self, slots: usize) {
        self.blockers.resize(slots);
        self.frame_sensitive_slots
            .resize_with(slots.div_ceil(64), AtomicU64::default);
    }

    fn clear_blockers(&mut self) {
        self.blockers.clear();
        for word in &mut self.frame_sensitive_slots {
            *word.get_mut() = 0;
        }
    }

    /// Forget every kept fact and fit the tables to `cells` real cells and
    /// `slots` entity slots before a batch.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn reset(&mut self, cells: usize, slots: usize) {
        self.bump_cells_generation();
        self.clear_blockers();
        self.cells_synced = false;
        self.last_blockers = None;
        self.cells.resize(cells);
        self.plain.resize_with(cells, AtomicU32::default);
        self.fit_blockers(slots);
    }

    /// Incrementally reconcile kept cell and blocker facts against mutations
    /// since the last pass/search, invalidating only modified cells, touched
    /// entities, and (on frame advance) frame-sensitive blockers.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_for_pass(
        &mut self,
        entities: &mut crate::sim::entity_store::EntityStore,
        occupancy: &mut OccupancyGrid,
        raw_occupation: &mut RawCellOccupationGrid,
        terrain_objects: &TerrainObjectStore,
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        overlays: Option<&OverlayGrid>,
        playfield_bounds: Option<PlayfieldBounds>,
        binary_frame: u32,
        rules: &RuleSet,
    ) {
        let cells_len = terrain.cells().len();
        let slots_len = entities.slot_count();
        let entity_layout = entities.slot_layout_version();
        occupancy.sync_entity_slots(entities);

        // --- 1. Reconcile cells & plain ---
        let terrain_writes = terrain.cells_writes();
        let terrain_epoch = terrain.mutation_epoch();
        let terrain_dims = (terrain.width(), terrain.height());
        let has_tubes = terrain.has_tubes();
        let tube_count = terrain.tube_facts().len();
        let terrain_obj_epoch = terrain_objects.membership_epoch();
        let overlay_writes = overlays.map(OverlayGrid::cell_writes);
        let overlay_mask = *rules.overlay_registry().wall_or_crate_mask();
        let full_cells_reset = !self.cells_synced
            || !terrain.is_regular()
            || self.cells.slots.len() != cells_len
            || self.cells_terrain_writes != terrain_writes
            || self.cells_terrain_epoch != terrain_epoch
            || self.cells_terrain_dims != terrain_dims
            || self.cells_has_tubes != has_tubes
            || self.cells_tube_count != tube_count
            || self.cells_terrain_obj_epoch != terrain_obj_epoch
            || self.cells_overlay_writes != overlay_writes
            || *self.cells_overlay_mask != overlay_mask
            || self.cells_bounds != playfield_bounds
            || self.cells_entity_layout != entity_layout;

        if full_cells_reset {
            let _ = occupancy.drain_entry_dirty(|_| {});
            let _ = raw_occupation.drain_entry_dirty(|_| {});
            self.bump_cells_generation();
            self.cells.resize(cells_len);
            self.plain.resize_with(cells_len, AtomicU32::default);
            self.cells_synced = true;
            self.cells_terrain_writes = terrain_writes;
            self.cells_terrain_epoch = terrain_epoch;
            self.cells_terrain_dims = terrain_dims;
            self.cells_has_tubes = has_tubes;
            self.cells_tube_count = tube_count;
            self.cells_terrain_obj_epoch = terrain_obj_epoch;
            self.cells_overlay_writes = overlay_writes;
            *self.cells_overlay_mask = overlay_mask;
            self.cells_bounds = playfield_bounds;
            self.cells_entity_layout = entity_layout;
        } else {
            let cells_table = &mut self.cells;
            let plain_table = &mut self.plain;
            let mut invalidate_coord = |(rx, ry): (u16, u16)| {
                if let Some(index) = terrain.index(rx, ry) {
                    cells_table.invalidate(index);
                    *plain_table[index].get_mut() = 0;
                }
            };
            let occ_all = occupancy.drain_entry_dirty(&mut invalidate_coord);
            let raw_all = raw_occupation.drain_entry_dirty(&mut invalidate_coord);
            if occ_all || raw_all {
                self.bump_cells_generation();
            }
        }

        self.fit_blockers(slots_len);
        let last = self.last_blockers.replace((entity_layout, binary_frame));
        let changed =
            last.is_none_or(|(layout, frame)| layout != entity_layout || frame > binary_frame);
        let reset = entities.drain_blocker_changes(|index| {
            if !changed {
                self.blockers.invalidate(index);
            }
        });
        if changed || reset {
            self.clear_blockers();
        } else if last.is_some_and(|(_, frame)| frame < binary_frame) {
            for (i, word) in self.frame_sensitive_slots.iter_mut().enumerate() {
                let mut bits = std::mem::take(word.get_mut());
                while bits != 0 {
                    self.blockers
                        .invalidate(i * 64 + bits.trailing_zeros() as usize);
                    bits &= bits - 1;
                }
            }
        }
    }

    /// Forget every kept code-2 chain and fit the table to `cells` real
    /// cells, before a batch: only a batch's searches share chains.
    pub(crate) fn reset_chains(&mut self, cells: usize) {
        let next_gen = self.chains_generation.wrapping_add(2);
        if next_gen < 2 {
            for slot in &mut self.chains {
                *slot.get_mut() = 0;
            }
            self.chains_generation = 2;
        } else {
            self.chains_generation = next_gen;
        }
        self.chains.resize_with(2 * cells, AtomicU64::default);
    }

    /// Real cell `index`'s facts, kept from this batch's first ask, lent to
    /// `see`: most asks read a few fields of them.
    #[inline]
    pub(super) fn cell<R>(
        &self,
        index: usize,
        read: impl Fn() -> CellFacts,
        see: impl FnOnce(&CellFacts) -> R,
    ) -> R {
        let kept = self.cell_ref(index, read);
        see(kept.get())
    }

    /// Borrow real cell `index`'s kept [`CellFacts`] without copying on cache
    /// hit, falling back to an owned copy only when another search claimed the
    /// slot concurrently before its store landed.
    #[inline]
    pub(super) fn cell_ref<'a>(
        &'a self,
        index: usize,
        read: impl Fn() -> CellFacts,
    ) -> CellFactsRef<'a> {
        self.cells
            .resolve(index, || Some(read()), |_| {})
            .expect("a real cell supplies its facts")
    }

    /// Real cell `index`'s [`PlainCell`], kept from this batch's first ask.
    /// Searches asking at once may each read it and store the same bits:
    /// every read sees the one unchanged world. A word is whole in itself,
    /// so relaxed loads and stores (plain ones on every target) suffice.
    #[inline]
    pub(super) fn plain(&self, index: usize, read: impl Fn() -> PlainCell) -> PlainCell {
        let kept = &self.plain[index];
        let word = kept.load(Ordering::Relaxed);
        let cell = if word & PlainCell::TAG == self.plain_tag {
            PlainCell(word & !PlainCell::TAG)
        } else {
            let cell = read();
            debug_assert_eq!(cell.0 & PlainCell::TAG, 0, "a fact in the tag bits");
            kept.store(cell.0 | self.plain_tag, Ordering::Relaxed);
            cell
        };
        debug_assert!(
            !crate::sim::live_read_check_enabled() || cell == read(),
            "real cell {index} changed during a path search"
        );
        cell
    }

    /// The facts of the entity in `slot`, kept from this batch's first ask.
    #[cfg(all(test, tests_sim_world_c_o))]
    pub(super) fn blocker(&self, slot: usize, read: impl Fn() -> BlockerFacts) -> BlockerFacts {
        *self
            .blocker_ref(slot, || Some(read()))
            .expect("blocker closure returned Some")
            .get()
    }

    #[cold]
    #[inline(never)]
    fn record_frame_sensitive(&self, slot_index: usize) {
        let word = slot_index >> 6;
        let mask = 1u64 << (slot_index & 63);
        if let Some(atom) = self.frame_sensitive_slots.get(word)
            && atom.load(Ordering::Relaxed) & mask == 0
        {
            atom.fetch_or(mask, Ordering::Relaxed);
        }
    }

    /// Borrow the published blocker or use the caller's own read.
    #[inline]
    pub(super) fn blocker_ref<'a>(
        &'a self,
        slot_index: usize,
        read: impl Fn() -> Option<BlockerFacts>,
    ) -> Option<BlockerFactsRef<'a>> {
        self.blockers.resolve(slot_index, read, |facts| {
            if facts.is_frame_sensitive() {
                self.record_frame_sensitive(slot_index);
            }
        })
    }

    /// Whether the code-2 chain from real cell `index`'s `layer` list jams
    /// for a search whose mover is `unlisted`
    /// (`Simulation::astar_code2_chain`, which `walk` runs): the batch's
    /// kept answer unless that chain followed the mover. A walk is kept when
    /// every search whose mover it did not follow walks the same
    /// ([`Code2Chain::shared`]). Searches walking one chain at once may each
    /// store it: every walk sees the one unchanged world, so the words are
    /// equal.
    pub(crate) fn code2_chain(
        &self,
        index: usize,
        layer: MovementLayer,
        unlisted: Option<u64>,
        walk: impl Fn() -> Result<Code2Chain, String>,
    ) -> Result<bool, String> {
        let note = match layer {
            MovementLayer::Ground => 2 * index,
            MovementLayer::Bridge => 2 * index + 1,
            MovementLayer::Air | MovementLayer::Underground => {
                return walk().map(|chain| chain.jams);
            }
        };
        let slot = &self.chains[note];
        let word = slot.load(Ordering::Relaxed);
        if word as u32 & !CHAIN_JAMS == self.chains_generation
            && unlisted.is_none_or(|mover| (word >> 32) as u32 & Code2Chain::name_bit(mover) == 0)
        {
            let jams = word as u32 & CHAIN_JAMS != 0;
            debug_assert!(
                !crate::sim::live_read_check_enabled()
                    || walk().map(|chain| chain.jams) == Ok(jams),
                "the code-2 chain from real cell {index} changed during a path search"
            );
            return Ok(jams);
        }
        let chain = walk()?;
        if chain.shared {
            let state = self.chains_generation | u32::from(chain.jams);
            slot.store(
                u64::from(chain.named) << 32 | u64::from(state),
                Ordering::Relaxed,
            );
        }
        Ok(chain.jams)
    }
}

/// A worker borrows a published answer or keeps the one it read
/// concurrently with the first writer. No worker waits for another.
#[derive(Clone, Copy)]
pub(super) enum Fact<'a, T> {
    Ref(&'a T),
    Owned(T),
}
impl<T> Fact<'_, T> {
    #[inline]
    pub(super) fn get(&self) -> &T {
        match self {
            Self::Ref(value) => value,
            Self::Owned(value) => value,
        }
    }
}
pub(super) type CellFactsRef<'a> = Fact<'a, CellFacts>;
pub(super) type BlockerFactsRef<'a> = Fact<'a, BlockerFacts>;

/// Occupant summary cached inside [`CellFacts`] so single-occupant cells
/// avoid probing `OccupancyGrid` during `full_foot_entry`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CellOccupantsHint {
    Empty,
    One {
        id: u64,
        slot: Option<EntitySlot>,
        is_building: bool,
    },
    Multi,
}

/// What Can_Enter_Cell reads of one real cell, packed to fit [`GenSlot<CellFacts>`]
/// into a single 64-byte cache line (56 bytes). Its multi-occupant object lists,
/// tube, first-Building lookups and MovementRestrictedTo's land/tile/overlay
/// reads stay live; single-occupant ground/bridge cells carry their occupant
/// inline; a [`PlainCell`] keeps only whether it has a tube.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CellFacts {
    single_occ_id: u64,
    single_occ_slot: Option<EntitySlot>,
    pub(super) flags: u32,
    ground_owner: u32,
    deck_owner: u32,
    wall_owner: u32,
    pub(super) coord: (i16, i16),
    /// Bits `0..8`: land row present for `PlainCell::SPEEDS[n]`;
    /// bits `8..16`: land row nonzero for `PlainCell::SPEEDS[n]`.
    speed_mask: u16,
    packed_flags: u16,
    ground_bits: u8,
    deck_bits: u8,
    pub(super) level: i8,
    pub(super) slope: u8,
    overlay_id: OverlayId,
    overlay_data: u8,
}

const _: () = assert!(std::mem::size_of::<CellFacts>() <= 64);
const _: () = assert!(std::mem::size_of::<GenSlot<CellFacts>>() <= 64);

impl CellFacts {
    const FLAG_IN_PLAYFIELD: u16 = 1 << 0;
    const FLAG_TERRAIN_OBJECT: u16 = 1 << 1;
    const FLAG_GROUND_LISTED: u16 = 1 << 2;
    const FLAG_DECK_LISTED: u16 = 1 << 3;
    const FLAG_GROUND_OWNER_SOME: u16 = 1 << 4;
    const FLAG_DECK_OWNER_SOME: u16 = 1 << 5;
    const FLAG_WALL_OWNER_SOME: u16 = 1 << 6;
    const FLAG_OVERLAY_ID_SOME: u16 = 1 << 7;
    const OCC_KIND_SHIFT: u32 = 8;
    const OCC_KIND_MASK: u16 = 0b11 << Self::OCC_KIND_SHIFT;
    const OCC_NONE: u16 = 0;
    const OCC_SINGLE_GROUND: u16 = 1;
    const OCC_SINGLE_BRIDGE: u16 = 2;
    const OCC_MULTI: u16 = 3;
    const FLAG_SINGLE_OCC_BUILDING: u16 = 1 << 10;

    #[inline]
    pub(super) fn speed_mask_of(profile: &SpeedCostProfile) -> u16 {
        let mut mask = 0u16;
        for (n, &speed) in PlainCell::SPEEDS.iter().enumerate() {
            if let Some(cost) = profile.cost_for_speed_type(speed) {
                mask |= (1u16 << n) | (u16::from(!cost.is_zero()) << (8 + n));
            }
        }
        mask
    }

    #[inline]
    pub(super) fn row_nonzero(&self, speed: SpeedType) -> Option<bool> {
        let n = PlainCell::speed_row(speed)?;
        ((self.speed_mask >> n) & 1 != 0).then_some((self.speed_mask >> (8 + n)) & 1 != 0)
    }

    #[inline]
    pub(super) fn ground(&self) -> (u8, Option<InternedId>) {
        (
            self.ground_bits,
            (self.packed_flags & Self::FLAG_GROUND_OWNER_SOME != 0)
                .then_some(InternedId::from_index(self.ground_owner)),
        )
    }

    #[inline]
    pub(super) fn deck(&self) -> (u8, Option<InternedId>) {
        (
            self.deck_bits,
            (self.packed_flags & Self::FLAG_DECK_OWNER_SOME != 0)
                .then_some(InternedId::from_index(self.deck_owner)),
        )
    }

    #[inline]
    pub(super) fn in_playfield(&self) -> bool {
        self.packed_flags & Self::FLAG_IN_PLAYFIELD != 0
    }

    #[inline]
    pub(super) fn terrain_object(&self) -> bool {
        self.packed_flags & Self::FLAG_TERRAIN_OBJECT != 0
    }

    #[inline]
    pub(super) fn overlay(&self) -> OverlayCell {
        OverlayCell {
            overlay_id: (self.packed_flags & Self::FLAG_OVERLAY_ID_SOME != 0)
                .then_some(self.overlay_id),
            overlay_data: self.overlay_data,
            wall_owner: (self.packed_flags & Self::FLAG_WALL_OWNER_SOME != 0)
                .then_some(InternedId::from_index(self.wall_owner)),
            rubble_building_type: None,
        }
    }

    /// Cached entity occupant hint for `layer` (independent of any terrain
    /// object in the cell).
    #[inline]
    pub(super) fn occupants_hint(&self, layer: MovementLayer) -> CellOccupantsHint {
        let kind = (self.packed_flags & Self::OCC_KIND_MASK) >> Self::OCC_KIND_SHIFT;
        match (kind, layer) {
            (Self::OCC_NONE, _) => CellOccupantsHint::Empty,
            (Self::OCC_SINGLE_GROUND, MovementLayer::Ground)
            | (Self::OCC_SINGLE_BRIDGE, MovementLayer::Bridge) => CellOccupantsHint::One {
                id: self.single_occ_id,
                slot: self.single_occ_slot,
                is_building: self.packed_flags & Self::FLAG_SINGLE_OCC_BUILDING != 0,
            },
            (Self::OCC_SINGLE_GROUND | Self::OCC_SINGLE_BRIDGE, _) => CellOccupantsHint::Empty,
            _ => CellOccupantsHint::Multi,
        }
    }

    /// Real cell `index` as the world holds it now. Reads no lookup, so it
    /// never stamps the shared Dummy.
    #[inline(never)]
    pub(super) fn of(
        playfield_bounds: Option<PlayfieldBounds>,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        index: usize,
    ) -> Self {
        let terrain = resolved_terrain.expect("live cell-entry terrain");
        let c = &terrain.cells()[index];
        let (rx, ry) = (c.rx, c.ry);
        let level = c.level as i8;
        let slope = c.slope_type;
        let has_terrain_object = terrain_objects.id_at_canonical(rx, ry).is_some();
        let ((ground_bits, ground_owner), (deck_bits, deck_owner)) =
            raw_occupation.occupants_both_at_xy(rx, ry);
        let (ground_ent, deck_ent, occ_kind, single_occ_id, single_occ_slot, single_occ_building) =
            match occupancy.get(rx, ry).map(|cell| cell.as_slice()) {
                None | Some([]) => (false, false, Self::OCC_NONE, 0, None, false),
                Some([only]) if only.layer == MovementLayer::Ground => (
                    true,
                    false,
                    Self::OCC_SINGLE_GROUND,
                    only.entity_id,
                    only.slot,
                    only.is_building,
                ),
                Some([only]) if only.layer == MovementLayer::Bridge => (
                    false,
                    true,
                    Self::OCC_SINGLE_BRIDGE,
                    only.entity_id,
                    only.slot,
                    only.is_building,
                ),
                Some(slice) => {
                    let mut g = false;
                    let mut d = false;
                    for occ in slice {
                        match occ.layer {
                            MovementLayer::Ground => g = true,
                            MovementLayer::Bridge => d = true,
                            _ => {}
                        }
                        if g && d {
                            break;
                        }
                    }
                    (g, d, Self::OCC_MULTI, 0, None, false)
                }
            };
        let overlay = overlays.map_or_else(OverlayCell::default, |grid| *grid.cell(rx, ry));
        let in_playfield = playfield_bounds.is_some_and(|bounds| {
            bounds.contains_height_aware_packed(i32::from(rx), i32::from(ry), level, slope)
        });
        let mut packed_flags = (occ_kind << Self::OCC_KIND_SHIFT)
            | if in_playfield {
                Self::FLAG_IN_PLAYFIELD
            } else {
                0
            }
            | if has_terrain_object {
                Self::FLAG_TERRAIN_OBJECT
            } else {
                0
            }
            | if ground_ent || has_terrain_object {
                Self::FLAG_GROUND_LISTED
            } else {
                0
            }
            | if deck_ent { Self::FLAG_DECK_LISTED } else { 0 }
            | if single_occ_building {
                Self::FLAG_SINGLE_OCC_BUILDING
            } else {
                0
            };
        if ground_owner.is_some() {
            packed_flags |= Self::FLAG_GROUND_OWNER_SOME;
        }
        if deck_owner.is_some() {
            packed_flags |= Self::FLAG_DECK_OWNER_SOME;
        }
        if overlay.wall_owner.is_some() {
            packed_flags |= Self::FLAG_WALL_OWNER_SOME;
        }
        if overlay.overlay_id.is_some() {
            packed_flags |= Self::FLAG_OVERLAY_ID_SOME;
        }
        Self {
            single_occ_id,
            single_occ_slot,
            flags: c.bridge_facts.raw_flags,
            ground_owner: ground_owner.map_or(0, InternedId::index),
            deck_owner: deck_owner.map_or(0, InternedId::index),
            wall_owner: overlay.wall_owner.map_or(0, InternedId::index),
            coord: (rx as i16, ry as i16),
            speed_mask: Self::speed_mask_of(&c.speed_costs),
            packed_flags,
            ground_bits,
            deck_bits,
            level,
            slope,
            overlay_id: overlay.overlay_id.unwrap_or(0),
            overlay_data: overlay.overlay_data,
        }
    }

    /// Whether `layer`'s object list yields anything. Other layers' lists are
    /// walked live.
    #[inline]
    pub(super) fn listed(&self, layer: MovementLayer) -> bool {
        match layer {
            MovementLayer::Ground => self.packed_flags & Self::FLAG_GROUND_LISTED != 0,
            MovementLayer::Bridge => self.packed_flags & Self::FLAG_DECK_LISTED != 0,
            MovementLayer::Air | MovementLayer::Underground => true,
        }
    }
}

/// What a step from a flat cell onto an empty one reads of each cell
/// ([`super::plain_entry`]), packed in one word: a search floods mostly open
/// ground, and these asks then read four bytes per cell instead of its
/// [`CellFacts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PlainCell(u32);

impl PlainCell {
    /// Set in every word of facts, so none is 0.
    const KNOWN: u32 = 1 << 31;
    /// Bits 24..28, which hold no fact: the tag [`EntryFacts::plain`] keeps a
    /// word under, so forgetting every kept word needs no pass over them.
    const TAG: u32 = 0xf << 24;
    /// The first tag, and the step from one tag to the next.
    const FIRST_TAG: u32 = 1 << 24;
    /// No structural bridge (`0x100`) and no tube: a step into or out of the
    /// cell reads nothing else of its bridge or tube.
    const FLAT: u32 = 1 << 30;
    /// Also no raw ground occupation, nothing in the ground object list (a
    /// terrain object included), and inside the playfield.
    const EMPTY: u32 = 1 << 29;
    /// An overlay whose type is a wall, a crate, or unregistered (so
    /// `plain_entry` must defer to `full_foot_entry`). Ore, gems, and other
    /// non-wall/non-crate overlays leave this bit clear so `plain_entry` never
    /// reloads `CellFacts` or `overlay_registry` for them.
    const WALL_OR_CRATE: u32 = 1 << 28;
    /// The SpeedTypes this word answers for, in discriminant order.
    const SPEEDS: [SpeedType; 8] = [
        SpeedType::Foot,
        SpeedType::Track,
        SpeedType::Wheel,
        SpeedType::Hover,
        SpeedType::Winged,
        SpeedType::Float,
        SpeedType::Amphibious,
        SpeedType::FloatBeach,
    ];

    /// Compute real cell `index`'s [`PlainCell`] directly from the live map
    /// without populating `EntryFacts::cells`. Empty cells are answered
    /// completely by [`PlainCell`] and never need full [`CellFacts`], avoiding
    /// ~70% of full-cell fills.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(super) fn of(
        playfield_bounds: Option<PlayfieldBounds>,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
        terrain_objects: &TerrainObjectStore,
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        overlays: Option<&OverlayGrid>,
        has_tubes: bool,
        index: usize,
        rules: &RuleSet,
    ) -> Self {
        let hot = terrain.hot_cell(index);
        let level = hot.level as i8;
        let flat = hot.raw_flags & 0x100 == 0
            && (!has_tubes
                || terrain
                    .tube_for_native_cell(crate::map::cell_index::NativeCellIdentity::Real(index))
                    .is_none());
        if !flat {
            return Self(Self::KNOWN | u32::from(level as u8));
        }
        let (rx, ry) = if terrain.is_regular() {
            let width = usize::from(terrain.width());
            ((index % width) as u16, (index / width) as u16)
        } else {
            let c = &terrain.cells()[index];
            (c.rx, c.ry)
        };
        // Short-circuit immediately for occupied cells without touching
        // occupancy lists, terrain objects, playfield bounds, overlays, or
        // speed rows (or the cold ~256-byte ResolvedTerrainCell).
        let ((ground_bits, ground_owner), _) = raw_occupation.occupants_both_at_xy(rx, ry);
        if ground_bits != 0 || ground_owner.is_some() {
            return Self(Self::KNOWN | Self::FLAT | u32::from(level as u8));
        }
        let (ground_ent, _) = occupancy.has_ground_and_deck_objects(rx, ry);
        if ground_ent || terrain_objects.id_at_canonical(rx, ry).is_some() {
            return Self(Self::KNOWN | Self::FLAT | u32::from(level as u8));
        }
        let in_playfield = playfield_bounds.is_some_and(|bounds| {
            bounds.contains_height_aware_packed(i32::from(rx), i32::from(ry), level, hot.slope_type)
        });
        if !in_playfield {
            return Self(Self::KNOWN | Self::FLAT | u32::from(level as u8));
        }
        let wall_or_crate = overlays
            .filter(|grid| grid.has_any_wall_or_crate(rules.overlay_registry()))
            .and_then(|grid| grid.cell(rx, ry).overlay_id)
            .is_some_and(|overlay| {
                rules
                    .overlay_registry()
                    .flags(overlay)
                    .is_none_or(|flags| flags.crate_type || flags.wall)
            });
        let rows = if !wall_or_crate {
            let c = &terrain.cells()[index];
            Self::SPEEDS
                .iter()
                .enumerate()
                .map(|(n, &speed)| {
                    c.speed_costs.cost_for_speed_type(speed).map_or(0, |cost| {
                        (1 << (8 + n)) | (u32::from(!cost.is_zero()) << (16 + n))
                    })
                })
                .fold(0, |rows, row| rows | row)
        } else {
            0
        };
        Self(
            Self::KNOWN
                | Self::FLAT
                | Self::EMPTY
                | if wall_or_crate {
                    Self::WALL_OR_CRATE
                } else {
                    0
                }
                | rows
                | u32::from(level as u8),
        )
    }

    #[inline]
    pub(super) fn flat(self) -> bool {
        self.0 & Self::FLAT != 0
    }

    #[inline]
    pub(super) fn empty(self) -> bool {
        self.0 & Self::EMPTY != 0
    }

    #[inline]
    pub(super) fn wall_or_crate(self) -> bool {
        self.0 & Self::WALL_OR_CRATE != 0
    }

    #[inline]
    pub(super) fn level(self) -> i8 {
        self.0 as u8 as i8
    }

    /// The row the word keeps for SpeedType `speed`, for
    /// [`Self::row_nonzero`]; `None` for one it keeps none for.
    #[inline]
    pub(super) fn speed_row(speed: SpeedType) -> Option<u32> {
        Some(match speed {
            SpeedType::Foot => 0,
            SpeedType::Track => 1,
            SpeedType::Wheel => 2,
            SpeedType::Hover => 3,
            SpeedType::Winged => 4,
            SpeedType::Float => 5,
            SpeedType::Amphibious => 6,
            SpeedType::FloatBeach => 7,
            SpeedType::Invalid => return None,
        })
    }

    /// Whether the land row `n` ([`Self::speed_row`]) is nonzero, when the
    /// cell has one ([`CellFacts::speed_costs`]).
    #[inline]
    pub(super) fn row_nonzero(self, n: u32) -> Option<bool> {
        (self.0 >> (8 + n) & 1 != 0).then_some(self.0 >> (16 + n) & 1 != 0)
    }
}

// The tag bits hold no fact: the flags, the rows (bits 8..24) and the level.
const _: () = assert!(
    PlainCell::TAG
        & (PlainCell::KNOWN
            | PlainCell::FLAT
            | PlainCell::EMPTY
            | PlainCell::WALL_OR_CRATE
            | 0x00ff_ffff)
        == 0
);

/// What Can_Enter_Cell reads of one blocker in a cell's object list, at one
/// frame, packed into 28 bytes so [`GenSlot<BlockerFacts>`] is 32 bytes (two
/// blockers per 64-byte cache line).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BlockerFacts {
    pub(super) position: DriveCoord,
    pub(super) owner: InternedId,
    pub(super) type_ref: InternedId,
    pub(super) rx: u16,
    pub(super) facing: u16,
    flags: u16,
    pub(super) category: EntityCategory,
}

const _: () = assert!(std::mem::size_of::<GenSlot<BlockerFacts>>() <= 32);

impl BlockerFacts {
    const FLAG_CRUSHABLE: u16 = 1 << 0;
    const FLAG_DEPLOY_CRUSH_IMMUNE: u16 = 1 << 1;
    const FLAG_OMNI_CRUSH_RESISTANT: u16 = 1 << 2;
    const FLAG_IRON_CURTAINED: u16 = 1 << 3;
    const MOVING_SHIFT: u32 = 4;
    const MOVING_MASK: u16 = 0b11 << Self::MOVING_SHIFT;
    const MOVING_NONE: u16 = 0;
    const MOVING_FALSE: u16 = 1;
    const MOVING_TRUE: u16 = 2;
    const FLAG_NAV_COM: u16 = 1 << 6;
    const FLAG_ROTATING: u16 = 1 << 7;
    const FLAG_WARPED_OUT: u16 = 1 << 8;
    const FLAG_FULLY_CLOAKED: u16 = 1 << 9;
    const FLAG_DISGUISED: u16 = 1 << 10;
    const FLAG_OPEN_GATE: u16 = 1 << 11;
    const FLAG_BUNKER_OCCUPIED: u16 = 1 << 12;
    const FLAG_FOOT_OCCUPATION: u16 = 1 << 13;
    const FLAG_OCCUPANT_SLOT_A4: u16 = 1 << 14;
    /// Set when `BlockerFacts` contains frame-dependent state (rotating body
    /// facing or active/armed invulnerability) that must expire on the next
    /// frame even without an entity write.
    const FLAG_FRAME_SENSITIVE: u16 = 1 << 15;

    #[inline]
    pub(super) fn is_frame_sensitive(&self) -> bool {
        self.flags & Self::FLAG_FRAME_SENSITIVE != 0
    }

    /// VERA-only: a per-batch read-only copy of each blocker's category,
    /// owner, type, cloak, crush target, motion, facing and position, with
    /// its warp, disguise, gate, bunker, occupation and track-slot bits, for
    /// `classify_foot_entry` (Infantry `0x0051BF90` / Unit `0x0073F0A0`); the
    /// entity records are the source of truth, synced incrementally across
    /// phases and ticks. An individual step reads the same facts directly.
    pub(super) fn of(
        b: &GameEntity,
        cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
        mover_facts: crate::sim::world::MoverFacts,
        body_facing: crate::sim::movement::FacingClass,
        status: crate::sim::entity_store::HotStatus,
        mission: crate::sim::mission::MissionCom,
        foot_occupation_enabled: bool,
        frame: u32,
        blocks_landing: bool,
        invulnerability: Option<crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    ) -> Self {
        let crush = CrushTarget::from_entity(b, mover_facts, frame, invulnerability);
        let (moving, slot_a4) =
            crate::sim::movement::motion_query::blocker_motion_and_slot_a4(b, blocks_landing);
        let moving_bits = match moving {
            None => Self::MOVING_NONE,
            Some(false) => Self::MOVING_FALSE,
            Some(true) => Self::MOVING_TRUE,
        };
        let rotating = body_facing.is_rotating(frame);
        let mut flags = moving_bits << Self::MOVING_SHIFT;
        if crush.crushable {
            flags |= Self::FLAG_CRUSHABLE;
        }
        if crush.deploy_crush_immune {
            flags |= Self::FLAG_DEPLOY_CRUSH_IMMUNE;
        }
        if crush.omni_crush_resistant {
            flags |= Self::FLAG_OMNI_CRUSH_RESISTANT;
        }
        if crush.iron_curtained {
            flags |= Self::FLAG_IRON_CURTAINED;
        }
        if b.navigation.nav_com().is_some() {
            flags |= Self::FLAG_NAV_COM;
        }
        if rotating {
            flags |= Self::FLAG_ROTATING;
        }
        if rotating || invulnerability.is_some() {
            flags |= Self::FLAG_FRAME_SENSITIVE;
        }
        if status.is_warped_out() {
            flags |= Self::FLAG_WARPED_OUT;
        }
        if cloak.is_some_and(|s| s.is_fully_cloaked()) {
            flags |= Self::FLAG_FULLY_CLOAKED;
        }
        if crush.category.is_infantry() && b.active_disguise().is_some() {
            flags |= Self::FLAG_DISGUISED;
        }
        if crush.category.is_structure() {
            if b.is_open_gate(mission) {
                flags |= Self::FLAG_OPEN_GATE;
            }
            if b.bunker.occupant().is_some() {
                flags |= Self::FLAG_BUNKER_OCCUPIED;
            }
        }
        if foot_occupation_enabled {
            flags |= Self::FLAG_FOOT_OCCUPATION;
        }
        if slot_a4 {
            flags |= Self::FLAG_OCCUPANT_SLOT_A4;
        }
        debug_assert_eq!(crush.owner, b.owner());
        Self {
            position: crate::sim::movement::ground_pose::position_world_coord(&b.position),
            owner: b.owner(),
            type_ref: b.type_ref(),
            rx: b.position.rx(),
            facing: body_facing.current(frame),
            flags,
            category: crush.category,
        }
    }

    #[inline]
    pub(super) fn crush(&self) -> CrushTarget {
        CrushTarget {
            category: self.category,
            crushable: self.flags & Self::FLAG_CRUSHABLE != 0,
            deploy_crush_immune: self.flags & Self::FLAG_DEPLOY_CRUSH_IMMUNE != 0,
            omni_crush_resistant: self.flags & Self::FLAG_OMNI_CRUSH_RESISTANT != 0,
            iron_curtained: self.flags & Self::FLAG_IRON_CURTAINED != 0,
            owner: self.owner,
        }
    }

    #[inline]
    pub(super) fn moving(&self) -> Option<bool> {
        match (self.flags & Self::MOVING_MASK) >> Self::MOVING_SHIFT {
            Self::MOVING_FALSE => Some(false),
            Self::MOVING_TRUE => Some(true),
            _ => None,
        }
    }

    #[inline]
    pub(super) fn invulnerable(&self) -> bool {
        self.flags & Self::FLAG_IRON_CURTAINED != 0
    }

    #[inline]
    pub(super) fn nav_com(&self) -> bool {
        self.flags & Self::FLAG_NAV_COM != 0
    }

    #[inline]
    pub(super) fn rotating(&self) -> bool {
        self.flags & Self::FLAG_ROTATING != 0
    }

    #[inline]
    pub(super) fn warped_out(&self) -> bool {
        self.flags & Self::FLAG_WARPED_OUT != 0
    }

    #[inline]
    pub(super) fn fully_cloaked(&self) -> bool {
        self.flags & Self::FLAG_FULLY_CLOAKED != 0
    }

    #[inline]
    pub(super) fn disguised(&self) -> bool {
        self.flags & Self::FLAG_DISGUISED != 0
    }

    #[inline]
    pub(super) fn open_gate(&self) -> bool {
        self.flags & Self::FLAG_OPEN_GATE != 0
    }

    #[inline]
    pub(super) fn bunker_occupied(&self) -> bool {
        self.flags & Self::FLAG_BUNKER_OCCUPIED != 0
    }

    #[inline]
    pub(super) fn foot_occupation(&self) -> bool {
        self.flags & Self::FLAG_FOOT_OCCUPATION != 0
    }

    #[inline]
    pub(super) fn occupant_slot_a4(&self) -> bool {
        self.flags & Self::FLAG_OCCUPANT_SLOT_A4 != 0
    }
}

#[cfg(any(test, feature = "test-support"))]
impl EntryFacts {
    /// An empty table fitted to `sim`, as a batch starts.
    pub(crate) fn fitted(
        entities: &crate::sim::entity_store::EntityStore,
        resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> Self {
        let mut facts = Self::default();
        let cells = resolved_terrain.map_or(0, |terrain| terrain.cells().len());
        facts.reset(cells, entities.slot_count());
        facts.reset_chains(cells);
        facts
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;

    fn cell_facts(level: i8) -> CellFacts {
        CellFacts {
            single_occ_id: 0,
            single_occ_slot: None,
            flags: 0,
            ground_owner: 0,
            deck_owner: 0,
            wall_owner: 0,
            coord: (1, 2),
            speed_mask: 0,
            packed_flags: CellFacts::FLAG_IN_PLAYFIELD,
            ground_bits: 0,
            deck_bits: 0,
            level,
            slope: 0,
            overlay_id: 0,
            overlay_data: 0,
        }
    }

    #[test]
    fn compact_cell_and_blocker_facts_preserve_speed_mask_and_packed_fields() {
        use crate::util::native_x87::NativeF32Bits;
        let profile = SpeedCostProfile {
            foot: Some(NativeF32Bits::ONE),
            track: Some(NativeF32Bits::POSITIVE_ZERO),
            wheel: None,
            float: Some(NativeF32Bits::from_bits(0x3f00_0000)),
            amphibious: Some(NativeF32Bits::from_bits(0x8000_0000)), // -0.0 is zero
            float_beach: None,
            hover: Some(NativeF32Bits::ONE),
            winged: Some(NativeF32Bits::POSITIVE_ZERO),
        };
        let mut facts = cell_facts(3);
        facts.speed_mask = CellFacts::speed_mask_of(&profile);
        for speed in [
            SpeedType::Foot,
            SpeedType::Track,
            SpeedType::Wheel,
            SpeedType::Hover,
            SpeedType::Winged,
            SpeedType::Float,
            SpeedType::Amphibious,
            SpeedType::FloatBeach,
            SpeedType::Invalid,
        ] {
            let expected = profile
                .cost_for_speed_type(speed)
                .map(|bits| !bits.is_zero());
            assert_eq!(facts.row_nonzero(speed), expected, "speed={speed:?}");
        }
        assert!(std::mem::size_of::<GenSlot<CellFacts>>() <= 64);
        assert!(std::mem::size_of::<GenSlot<BlockerFacts>>() <= 32);
    }

    #[test]
    fn cell_facts_preserves_zero_interned_ids_and_overlay_zero() {
        let (mut sim, _rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules("");
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let rx = 15u16;
        let ry = 15u16;
        let idx = terrain
            .native_fixed_cell_index(rx as i16, ry as i16)
            .unwrap();
        let zero_id = InternedId::from_index(0);
        sim.substrate.raw_cell_occupation.write_occupant(
            crate::sim::occupancy::RawCellKey::Real(rx, ry),
            MovementLayer::Ground,
            0x04,
            Some(zero_id),
            true,
        );
        sim.substrate.raw_cell_occupation.write_occupant(
            crate::sim::occupancy::RawCellKey::Real(rx, ry),
            MovementLayer::Bridge,
            0x08,
            Some(zero_id),
            true,
        );
        let mut overlays = OverlayGrid::new(terrain.width(), terrain.height());
        overlays.place_overlay(rx, ry, 0, 7);
        overlays.set_wall_owner(rx, ry, zero_id);
        let facts = CellFacts::of(
            sim.playfield_bounds(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.terrain_objects,
            Some(terrain),
            Some(&overlays),
            idx,
        );
        assert_eq!(facts.ground(), (0x04, Some(zero_id)));
        assert_eq!(facts.deck(), (0x08, Some(zero_id)));
        let ov = facts.overlay();
        assert_eq!(ov.overlay_id, Some(0));
        assert_eq!(ov.overlay_data, 7);
        assert_eq!(ov.wall_owner, Some(zero_id));
    }

    #[test]
    fn blocker_facts_packed_flags_match_live_blocker() {
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::components::NavTargetRef;
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};
        use crate::sim::timer::CdTimer;

        let check_parity =
            |entity: &GameEntity,
            cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
             mover_facts: crate::sim::world::MoverFacts,
             body_facing: crate::sim::movement::FacingClass,
             status: crate::sim::entity_store::HotStatus,
             mission: crate::sim::mission::MissionCom,
             foot_occ: bool,
             frame: u32,
             invulnerability: Option<InvulnerabilityState>| {
                let kept = BlockerFacts::of(
                    entity,
                cloak,
                    mover_facts,
                    body_facing,
                    status,
                    mission,
                    foot_occ,
                    frame,
                    false,
                    invulnerability,
                );
                assert_eq!(kept.category, entity.category());
                assert_eq!(
                    kept.invulnerable(),
                    crate::sim::superweapon::invulnerability::is_invulnerable(
                        invulnerability.as_ref(),
                        frame
                    )
                );
                assert_eq!(kept.owner, entity.owner());
                assert_eq!(kept.type_ref, entity.type_ref());
                assert_eq!(
                    kept.crush(),
                    CrushTarget::from_entity(entity, mover_facts, frame, invulnerability)
                );
                assert_eq!(
                    kept.position,
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position)
                );
                assert_eq!(kept.rx, entity.position.rx());
                assert_eq!(kept.facing, body_facing.current(frame));
                assert_eq!(
                    kept.moving(),
                    crate::sim::movement::motion_query::is_moving(entity, false)
                );
                assert_eq!(kept.nav_com(), entity.navigation.nav_com().is_some());
                assert_eq!(kept.rotating(), body_facing.is_rotating(frame));
                assert_eq!(kept.warped_out(), status.is_warped_out());
                assert_eq!(
                    kept.fully_cloaked(),
                    cloak.is_some_and(|s| s.is_fully_cloaked())
                );
                assert_eq!(
                    kept.disguised(),
                    entity.category().is_infantry() && entity.active_disguise().is_some()
                );
                assert_eq!(
                    kept.open_gate(),
                    entity.category().is_structure() && entity.is_open_gate(mission)
                );
                assert_eq!(
                    kept.bunker_occupied(),
                    entity.category().is_structure() && entity.bunker.occupant().is_some()
                );
                assert_eq!(kept.foot_occupation(), foot_occ);
                assert_eq!(
                    kept.occupant_slot_a4(),
                    crate::sim::movement::drive_track::occupant_slot_a4_answers_true(entity)
                );
            };

        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=125\nCrushable=yes\nOmniCrushResistant=yes\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("rules");
        let omni_resistant_facts =
            crate::sim::world::MoverFacts::stamp(rules.object("E1").unwrap());

        // 1. Stationary unit with no locomotor (`moving == None`).
        let base = GameEntity::test_default(1, "MTNK", "Americans", 10, 12);
        let default_facing = crate::sim::movement::FacingClass::default();
        let default_status = crate::sim::entity_store::HotStatus::default();
        let default_mission = crate::sim::mission::MissionCom::default();
        check_parity(
            &base,
            None,
            crate::sim::world::MoverFacts::default(),
            default_facing,
            default_status,
            default_mission,
            false,
            100,
            None,
        );
        assert_eq!(
            BlockerFacts::of(
                &base,
                None,
                Default::default(),
                default_facing,
                default_status,
                default_mission,
                false,
                100,
                false,
                None,
            )
            .moving(),
            None
        );

        // 2. Stationary walk locomotor (`moving == Some(false)`), rotated, nav_com, invulnerable,
        //    foot_occupation, omni_crush_resistant.
        let mut rich = GameEntity::test_default(2, "E1", "Russians", 14, 15);
        rich.set_category_for_test(EntityCategory::Infantry);
        rich.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
        rich.navigation
            .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 16, ry: 15 }));
        let mut rich_facing = crate::sim::movement::FacingClass::default();
        rich_facing.set_rot(10);
        rich_facing.set(0x4000, 100);
        let rich_invulnerability = Some(InvulnerabilityState::new(
            CdTimer::started(50, 200),
            InvulnKind::IronCurtain,
        ));
        check_parity(
            &rich,
            None,
            omni_resistant_facts,
            rich_facing,
            default_status,
            default_mission,
            true,
            100,
            rich_invulnerability,
        );
        let rich_facts = BlockerFacts::of(
            &rich,
            None,
            omni_resistant_facts,
            rich_facing,
            default_status,
            default_mission,
            true,
            100,
            false,
            rich_invulnerability,
        );
        assert_eq!(rich_facts.moving(), Some(false));
        assert!(rich_facts.nav_com());
        assert!(rich_facts.rotating());
        assert!(rich_facts.invulnerable());
        assert!(rich_facts.crush().omni_crush_resistant);
        assert!(rich_facts.foot_occupation());

        // 3. Actively moving walk unit (`moving == Some(true)`).
        let mut mover = GameEntity::test_default(3, "E1", "Americans", 12, 12);
        let mut walk = LocomotorState::for_test_kind(LocomotorKind::Walk);
        walk.set_walk_destination(Some(DriveCoord {
            x: 4096,
            y: 4096,
            z: 0,
        }));
        walk.begin_walk_motion();
        mover.locomotor = Some(walk);
        check_parity(
            &mover,
            None,
            crate::sim::world::MoverFacts::default(),
            default_facing,
            default_status,
            default_mission,
            false,
            10,
            None,
        );
        assert_eq!(
            BlockerFacts::of(
                &mover,
                None,
                Default::default(),
                default_facing,
                default_status,
                default_mission,
                false,
                10,
                false,
                None,
            )
            .moving(),
            Some(true)
        );
    }

    fn blocker(id: u64, rx: u16) -> BlockerFacts {
        BlockerFacts::of(
            &GameEntity::test_default(id, "MTNK", "Americans", rx, 0),
            None,
            crate::sim::world::MoverFacts::default(),
            crate::sim::movement::FacingClass::default(),
            crate::sim::entity_store::HotStatus::default(),
            crate::sim::mission::MissionCom::default(),
            true,
            0,
            false,
            None,
        )
    }

    /// A code-2 chain walk every search may share.
    fn shared_walk(jams: bool) -> Code2Chain {
        Code2Chain {
            jams,
            named: 0,
            shared: true,
        }
    }

    #[test]
    fn a_possible_mover_in_the_chain_requires_a_fresh_walk() {
        assert_eq!(std::mem::size_of::<AtomicU64>(), 8);
        let mut facts = EntryFacts::default();
        facts.reset_chains(1);
        let sample = Code2Chain {
            shared: true,
            jams: true,
            named: Code2Chain::name_bit(3),
        };
        assert_eq!(
            facts.code2_chain(0, MovementLayer::Ground, None, || Ok(sample)),
            Ok(true)
        );
        for id in [3, 35] {
            assert_eq!(
                facts.code2_chain(0, MovementLayer::Ground, Some(id), || Ok(Code2Chain {
                    shared: false,
                    ..shared_walk(false)
                })),
                Ok(false)
            );
        }
        assert_eq!(
            facts.code2_chain(0, MovementLayer::Bridge, None, || Ok(shared_walk(false))),
            Ok(false)
        );
        assert_eq!(
            facts.code2_chain(0, MovementLayer::Ground, None, || Ok(sample)),
            Ok(true)
        );
    }

    /// A reset empties what the last batch kept on both sides of a mark-word
    /// boundary, and a slot kept before the table shrinks comes back empty
    /// when it regrows. It forgets the claims too, so the next batch's first
    /// asks keep their facts again. A chain reset empties the kept chains the
    /// same way.
    #[test]
    fn a_reset_forgets_every_fact_the_last_batch_kept() {
        let mut facts = EntryFacts::default();
        facts.reset(130, 70);
        facts.reset_chains(130);
        for index in [0, 63, 64, 129] {
            facts.cell(index, || cell_facts(1), |_| ());
            facts.plain(index, || PlainCell(PlainCell::KNOWN | 1));
            let jams = || Ok(shared_walk(true));
            assert_eq!(
                facts.code2_chain(index, MovementLayer::Bridge, None, jams),
                Ok(true)
            );
        }
        facts.blocker(69, || blocker(1, 5));
        facts.reset(130, 10);
        facts.reset(130, 70);
        facts.reset_chains(130);
        for index in [0, 63, 64, 129] {
            assert_eq!(facts.cell(index, || cell_facts(2), |kept| kept.level), 2);
            assert_eq!(facts.cells.get(index), Some(&cell_facts(2)));
            assert_eq!(
                facts.plain(index, || PlainCell(PlainCell::KNOWN | 2)),
                PlainCell(PlainCell::KNOWN | 2)
            );
            let clears = || Ok(shared_walk(false));
            assert_eq!(
                facts.code2_chain(index, MovementLayer::Bridge, None, clears),
                Ok(false)
            );
        }
        assert_eq!(facts.blocker(69, || blocker(2, 9)).rx, 9);
        assert_eq!(facts.blockers.get(69), Some(&blocker(2, 9)));
    }

    /// The word [`EntryFacts::plain`] keeps for real cell `index`, if any.
    fn kept_plain(facts: &EntryFacts, index: usize) -> Option<PlainCell> {
        let word = facts.plain[index].load(Ordering::Relaxed);
        (word & PlainCell::TAG == facts.plain_tag).then_some(PlainCell(word & !PlainCell::TAG))
    }

    /// Every reset forgets every kept plain word, whether it only moves to
    /// the next tag or the tags run out and the words are cleared, so no
    /// word one batch kept comes back in a later one. Each reset also ends the
    /// sharing of ground lists until the next chain reset.
    #[test]
    fn every_reset_forgets_every_plain_word_across_tag_wraparound() {
        let mut facts = EntryFacts::default();
        facts.reset(3, 2);
        // More resets than there are tags, keeping one cell only now and then.
        for round in 0..40u32 {
            for index in 0..3 {
                assert_eq!(
                    kept_plain(&facts, index),
                    None,
                    "round {round}, cell {index}"
                );
            }
            let word = PlainCell(PlainCell::KNOWN | PlainCell::FLAT | (round & 0xff));
            assert_eq!(facts.plain(0, || word), word);
            assert_eq!(kept_plain(&facts, 0), Some(word));
            if round % 4 == 0 {
                assert_eq!(facts.plain(2, || word), word);
            }
            facts.reset_chains(3);
            facts.reset(3, 2);
        }
    }

    /// An incremental sync keeps the plain word of a cell nothing wrote, and
    /// empties a written cell's. A sync after an overlay write forgets every
    /// word at once.
    #[test]
    fn sync_for_pass_empties_only_the_plain_words_of_written_cells() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules("");
        let (clean, dirty) = {
            let terrain = sim.map.resolved_terrain.as_ref().unwrap();
            (
                terrain.index(10, 10).unwrap(),
                terrain.index(11, 10).unwrap(),
            )
        };
        let sync = |facts: &mut EntryFacts, sim: &mut crate::sim::world::Simulation| {
            let bounds = sim.playfield_bounds();
            let frame = sim.session.binary_frame();
            let terrain = sim.map.resolved_terrain.as_ref().unwrap();
            facts.sync_for_pass(
                &mut sim.substrate.entities,
                &mut sim.substrate.occupancy,
                &mut sim.substrate.raw_cell_occupation,
                &sim.terrain_objects,
                terrain,
                sim.map.overlay_grid.as_ref(),
                bounds,
                frame,
                &rules,
            );
        };
        let words = |facts: &EntryFacts| (kept_plain(facts, clean), kept_plain(facts, dirty));
        let mut facts = EntryFacts::default();
        sync(&mut facts, &mut sim);
        let (one, two) = (
            PlainCell(PlainCell::KNOWN | 1),
            PlainCell(PlainCell::KNOWN | 2),
        );
        facts.plain(clean, || one);
        facts.plain(dirty, || two);
        sim.substrate.raw_cell_occupation.write_occupant(
            crate::sim::occupancy::RawCellKey::Real(11, 10),
            MovementLayer::Ground,
            0x01,
            None,
            true,
        );
        sync(&mut facts, &mut sim);
        assert_eq!(words(&facts), (Some(one), None));
        // Nothing written: both words stay.
        facts.plain(dirty, || two);
        sync(&mut facts, &mut sim);
        assert_eq!(words(&facts), (Some(one), Some(two)));
        // An overlay write forgets every cell's facts at once.
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(20, 20, 5, 0);
        sync(&mut facts, &mut sim);
        assert_eq!(words(&facts), (None, None));
    }

    /// Generation wraparound clears stale slots cleanly so a wrapped table
    /// never aliases a previously cached entry.
    #[test]
    fn generation_wraparound_clears_stale_entries() {
        let mut facts = EntryFacts::default();
        facts.cells.generation = u32::MAX - 1;
        facts.blockers.generation = u32::MAX - 1;
        facts.chains_generation = u32::MAX - 1;
        facts.reset(4, 4);
        facts.reset_chains(4);
        assert_eq!(facts.cells.generation, 2);
        assert_eq!(facts.blockers.generation, 2);
        assert_eq!(facts.chains_generation, 2);
        facts.cell(0, || cell_facts(5), |_| ());
        facts.plain(0, || PlainCell(PlainCell::KNOWN | 5));
        facts.blocker(0, || blocker(1, 5));
        assert_eq!(
            facts.code2_chain(0, MovementLayer::Ground, None, || Ok(shared_walk(true))),
            Ok(true)
        );
        facts.cells.generation = u32::MAX - 1;
        facts.blockers.generation = u32::MAX - 1;
        facts.chains_generation = u32::MAX - 1;
        facts.reset(4, 4);
        facts.reset_chains(4);
        assert!(facts.cells.get(0).is_none());
        assert!(facts.blockers.get(0).is_none());
        assert_eq!(
            facts.plain(0, || PlainCell(PlainCell::KNOWN | 9)),
            PlainCell(PlainCell::KNOWN | 9)
        );
        assert_eq!(
            facts.code2_chain(0, MovementLayer::Ground, None, || Ok(shared_walk(false))),
            Ok(false)
        );
    }

    /// A search asking while another holds an entry's writing state answers
    /// from its own read at once without waiting and leaves the slot to the
    /// active writer.
    #[test]
    fn an_ask_before_the_claimer_keeps_answers_from_its_own_read() {
        let mut facts = EntryFacts::default();
        facts.reset(1, 1);
        let cell_writing = facts.cells.generation - 1;
        let blocker_writing = facts.blockers.generation - 1;
        facts.cells.slots[0]
            .state
            .store(cell_writing, Ordering::Relaxed);
        facts.blockers.slots[0]
            .state
            .store(blocker_writing, Ordering::Relaxed);
        assert_eq!(facts.cell(0, || cell_facts(4), |&own| own), cell_facts(4));
        assert_eq!(facts.cell_ref(0, || cell_facts(5)).get().level, 5);
        assert_eq!(facts.blocker(0, || blocker(1, 7)), blocker(1, 7));
        assert_eq!(
            facts
                .blocker_ref(0, || Some(blocker(1, 8)))
                .map(|r| *r.get()),
            Some(blocker(1, 8))
        );
        assert!(facts.cells.get(0).is_none());
        assert!(facts.blockers.get(0).is_none());

        // `blocker_ref` with `None` does not claim or populate the slot.
        facts.reset(1, 2);
        assert!(facts.blocker_ref(1, || None).is_none());
        assert!(facts.blockers.get(1).is_none());
        assert_eq!(
            facts
                .blocker_ref(1, || Some(blocker(2, 11)))
                .map(|r| *r.get()),
            Some(blocker(2, 11))
        );
        assert_eq!(facts.blockers.get(1), Some(&blocker(2, 11)));
        assert!(matches!(
            facts.blocker_ref(1, || Some(blocker(2, 11))),
            Some(BlockerFactsRef::Ref(stored)) if *stored == blocker(2, 11)
        ));
        // `cell_ref` caches on first ask and borrows on subsequent asks.
        assert_eq!(facts.cell_ref(0, || cell_facts(9)).get().level, 9);
        assert!(matches!(
            facts.cell_ref(0, || cell_facts(9)),
            CellFactsRef::Ref(stored) if stored.level == 9
        ));
    }

    /// Two searches asking about one cell, or one blocker, at once both
    /// read it, neither waiting for the other's read, and both get the facts
    /// the table keeps.
    #[test]
    fn searches_asking_at_once_read_side_by_side() {
        use std::sync::atomic::AtomicUsize;
        let mut facts = EntryFacts::default();
        facts.reset(1, 1);
        let reading = AtomicUsize::new(0);
        // Each search's first read waits until the other's has started.
        let side_by_side = || {
            reading.fetch_add(1, Ordering::SeqCst);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while reading.load(Ordering::SeqCst) % 2 != 0 {
                assert!(
                    std::time::Instant::now() < deadline,
                    "a search waited for the other's read"
                );
                std::thread::yield_now();
            }
        };
        let at_once = |ask: &(dyn Fn(&dyn Fn()) + Sync)| {
            std::thread::scope(|scope| {
                for _ in 0..2 {
                    scope.spawn(|| ask(&side_by_side));
                }
            });
        };
        at_once(&|wait| {
            let first = std::cell::Cell::new(true);
            let kept = facts.cell(
                0,
                || {
                    if first.replace(false) {
                        wait();
                    }
                    cell_facts(3)
                },
                |&kept| kept,
            );
            assert_eq!(kept, cell_facts(3));
        });
        at_once(&|wait| {
            let first = std::cell::Cell::new(true);
            let kept = facts.blocker(0, || {
                if first.replace(false) {
                    wait();
                }
                blocker(1, 5)
            });
            assert_eq!(kept, blocker(1, 5));
        });
    }

    #[test]
    fn non_unit_drive_blocker_preserves_occupant_slot_a4_parity() {
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::components::TrackProgress;
        use crate::sim::movement::drive_track::{
            occupant_can_use_track, occupant_slot_a4_answers_true, raw_track_meta, turn_track_at,
        };
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::sim::movement::track_process::TrackFamily;

        let (turn_index, cursor, head) = (0..64)
            .find_map(|ti| {
                let turn = turn_track_at(ti)?;
                let cursor = i32::from(raw_track_meta(turn.normal_track)?.chain_index);
                (0u8..8).find_map(|h| {
                    let progress = TrackProgress::for_test(ti as i32, cursor, false, 0);
                    occupant_can_use_track(&progress, Some(h)).then_some((ti as i32, cursor, h))
                })
            })
            .expect("retail drive track table must have a chainable turn");

        let mut inf = GameEntity::test_default_of_category(
            77,
            "E1",
            "Americans",
            4,
            4,
            EntityCategory::Infantry,
        );
        let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
        assert!(loco.ensure_installed_track_state());
        assert!(loco.store_track_progress(
            TrackFamily::Drive,
            TrackProgress::for_test(turn_index, cursor, false, 0),
        ));
        inf.locomotor = Some(loco);
        inf.navigation
            .path_replay_mut()
            .install_directions(&[i32::from(head)], false);

        let live_a4 = occupant_slot_a4_answers_true(&inf);
        assert!(live_a4, "fixture must exercise positive occupant_slot_a4");
        let kept = BlockerFacts::of(
            &inf,
            None,
            crate::sim::world::MoverFacts::default(),
            crate::sim::movement::FacingClass::default(),
            crate::sim::entity_store::HotStatus::default(),
            crate::sim::mission::MissionCom::default(),
            false,
            10,
            false,
            None,
        );
        assert_eq!(kept.occupant_slot_a4(), live_a4);
    }

    #[test]
    fn sync_for_pass_keeps_untouched_facts_and_invalidates_dirty_cells_touched_and_frame_sensitive()
    {
        use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};
        use crate::sim::timer::CdTimer;

        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n",
        );
        let static_id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let rotating_id = sim
            .spawn_object("MTNK", "Americans", 12, 10, 0, &rules)
            .unwrap();
        let invuln_id = sim
            .spawn_object("MTNK", "Americans", 14, 10, 0, &rules)
            .unwrap();
        sim.session.set_binary_frame_for_test(100);
        {
            let rot = sim
                .substrate
                .entities
                .body_facing_mut_for_test(rotating_id)
                .unwrap();
            rot.set_rot(8);
            rot.set(0x4000, 100);
        }
        sim.substrate.entities.set_invulnerability(
            invuln_id,
            Some(InvulnerabilityState::new(
                CdTimer::started(99, 2),
                InvulnKind::IronCurtain,
            )),
        );

        let static_slot = sim.substrate.entities.slot_of(static_id).unwrap().index();
        let rotating_slot = sim.substrate.entities.slot_of(rotating_id).unwrap().index();
        let invuln_slot = sim.substrate.entities.slot_of(invuln_id).unwrap().index();
        let (clean_idx, dirty_idx) = {
            let terrain = sim.map.resolved_terrain.as_ref().unwrap();
            (
                terrain.index(10, 10).unwrap(),
                terrain.index(11, 10).unwrap(),
            )
        };

        let mut facts = EntryFacts::default();
        let sync = |facts: &mut EntryFacts, sim: &mut crate::sim::world::Simulation| {
            let bounds = sim.playfield_bounds();
            let frame = sim.session.binary_frame();
            let terrain = sim.map.resolved_terrain.as_ref().unwrap();
            facts.sync_for_pass(
                &mut sim.substrate.entities,
                &mut sim.substrate.occupancy,
                &mut sim.substrate.raw_cell_occupation,
                &sim.terrain_objects,
                terrain,
                sim.map.overlay_grid.as_ref(),
                bounds,
                frame,
                &rules,
            );
        };

        // Initial sync populates both tables cleanly.
        sync(&mut facts, &mut sim);
        let cells_gen = facts.cells.generation;
        let blockers_gen = facts.blockers.generation;
        let read_blocker = |sim: &crate::sim::world::Simulation, id| {
            let blocks_landing = sim.substrate.entities.flight_attitude(id).blocks_landing();
            let e = sim.substrate.entities.get(id).unwrap();
            let slot = sim.substrate.entities.slot_of(id).unwrap();
            BlockerFacts::of(
                e,
                sim.substrate.entities.cloak(id),
                sim.substrate.entities.mover_facts_at(slot),
                sim.substrate.entities.body_facing_at(slot),
                sim.substrate.entities.status_at(slot),
                sim.substrate.entities.mission_at(slot),
                sim.substrate.entities.foot_occupation_enabled_at(slot),
                sim.session.binary_frame(),
                blocks_landing,
                sim.substrate.entities.invulnerability_at(slot),
            )
        };
        facts.cell(clean_idx, || cell_facts(1), |_| ());
        facts.cell(dirty_idx, || cell_facts(2), |_| ());
        facts.plain(clean_idx, || PlainCell(PlainCell::KNOWN | 1));
        facts.plain(dirty_idx, || PlainCell(PlainCell::KNOWN | 2));
        facts.blocker(static_slot, || read_blocker(&sim, static_id));
        facts.blocker(rotating_slot, || read_blocker(&sim, rotating_id));
        facts.blocker(invuln_slot, || read_blocker(&sim, invuln_id));

        // Same frame, dirty cell (11, 10) only: clean cell & all 3 blockers stay cached.
        sim.substrate.raw_cell_occupation.write_occupant(
            crate::sim::occupancy::RawCellKey::Real(11, 10),
            MovementLayer::Ground,
            0x01,
            None,
            true,
        );
        sync(&mut facts, &mut sim);
        assert_eq!(facts.cells.generation, cells_gen);
        assert_eq!(facts.blockers.generation, blockers_gen);
        assert!(facts.cells.get(clean_idx).is_some());
        assert!(facts.cells.get(dirty_idx).is_none());
        assert!(facts.blockers.get(static_slot).is_some());
        assert!(facts.blockers.get(rotating_slot).is_some());
        assert!(facts.blockers.get(invuln_slot).is_some());

        // Advance frame with zero entity mutations: rotating & invulnerable expire, static stays!
        sim.session.set_binary_frame_for_test(101);
        sync(&mut facts, &mut sim);
        assert_eq!(facts.blockers.generation, blockers_gen);
        assert!(
            facts.blockers.get(static_slot).is_some(),
            "untouched non-frame-sensitive blocker must stay cached across frames"
        );
        assert!(
            facts.blockers.get(rotating_slot).is_none(),
            "rotating blocker must expire on frame advance"
        );
        assert!(
            facts.blockers.get(invuln_slot).is_none(),
            "invulnerable blocker must expire on frame advance"
        );

        // Mutating the static entity invalidates its blocker slot incrementally.
        sim.substrate
            .entities
            .body_facing_mut_for_test(static_id)
            .unwrap()
            .snap(0x8000, 101);
        sync(&mut facts, &mut sim);
        assert_eq!(facts.blockers.generation, blockers_gen);
        assert!(
            facts.blockers.get(static_slot).is_none(),
            "touched blocker must be invalidated"
        );

        // SoA-only `suspend_foot_occupation` invalidates the blocker slot too.
        facts.blocker(static_slot, || read_blocker(&sim, static_id));
        sim.substrate.entities.suspend_foot_occupation(static_id);
        sync(&mut facts, &mut sim);
        assert_eq!(facts.blockers.generation, blockers_gen);
        assert!(
            facts.blockers.get(static_slot).is_none(),
            "SoA-only foot_occupation mutation must invalidate blocker slot"
        );

        // Backward frame jump triggers a full blocker generation bump.
        facts.blocker(static_slot, || read_blocker(&sim, static_id));
        sim.session.set_binary_frame_for_test(99);
        sync(&mut facts, &mut sim);
        assert_ne!(facts.blockers.generation, blockers_gen);
        assert!(
            facts.blockers.get(static_slot).is_none(),
            "backward frame jump must reset blocker generation"
        );
    }
}
