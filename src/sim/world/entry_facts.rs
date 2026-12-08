//! VERA-only: the facts a path search's Can_Enter_Cell asks share, copied once
//! per batch of searches. A batch's searches
//! ([`crate::sim::movement::path_batch`]) all read one unchanged world, and in
//! a jam each real cell is asked about ~36 times a batch and each blocker read
//! ~42 times, every time from scattered terrain, occupancy and entity records.
//! The first ask copies what Infantry `0x0051BF90` / Unit `0x0073F0A0` read of
//! the cell or blocker into a dense table and later asks read the copy;
//! searches asking at once never wait for one another ([`EntryFacts::cell`]).
//! The searches through a jam also price its moving friendlies by the same
//! urgency-0 code-2 chains (`AStar_compute_edge_cost @ 0x00429830`,
//! `0x00429886..0x00429984`), each a walk along up to ten Foots, so a cell's
//! chain is kept too ([`EntryFacts::code2_chain`]). A walk skips its own
//! search's mover, so one is kept only when it skipped none, with a bit for
//! each Foot it followed; a search whose mover's bit is set walks its own.
//! A core search a Foot runs at its own turn, after its Mark0, reads one
//! unchanged world too, so it keeps facts in the same tables, a batch of one;
//! it walks its chains itself, since no other search shares its world.
//! The world stays the source of truth: the tables are emptied before each
//! batch and each such search (the chains before each batch only), never
//! saved or hashed, and debug builds compare
//! every reuse with a fresh read. Other asks read the world directly. A batch
//! asks about a few thousand of the map's cells, so the tables mark what they
//! keep and the reset empties only those.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::SpeedCostProfile;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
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

/// Set in every kept [`EntryFacts::code2_chain`] word. Below the two flags the
/// word holds the walk's [`Code2Chain::named`] bits.
const CHAIN_KEPT: u64 = 1 << 63;
/// The kept chain jams.
const CHAIN_JAMS: u64 = 1 << 62;

/// Generation-stamped, lock-free per-batch cache slot for a `Copy` value.
///
/// Each batch advances an even generation `gen >= 2`:
/// - `state == gen`: initialized for this batch and immutable until `&mut reset`.
/// - `state == gen - 1`: one worker claimed the slot and is writing `value`;
///   concurrent readers do not wait and fall back to their own owned read.
/// - any other value: empty or stale from a previous batch.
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

    #[inline]
    fn get(&self, ready: u32) -> Option<&T> {
        if self.state.load(Ordering::Acquire) == ready {
            // SAFETY: `ready` is published with Release only after `value` is
            // initialized for this batch, and `value` is not mutated again
            // until `&mut EntryFacts::reset` advances the generation.
            Some(unsafe { (*self.value.get()).assume_init_ref() })
        } else {
            None
        }
    }

    #[inline]
    fn try_insert(&self, ready: u32, facts: T) -> Option<&T> {
        let writing = ready - 1;
        let prev = self.state.load(Ordering::Relaxed);
        if prev != ready
            && prev != writing
            && self
                .state
                .compare_exchange(prev, writing, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        {
            // SAFETY: Winning CAS into `writing` grants exclusive write access
            // to `value` for this generation. `facts: Copy` needs no Drop of
            // any stale bytes, and no reader observes `value` until Release
            // stores `ready`.
            unsafe {
                (*self.value.get()).write(facts);
            }
            self.state.store(ready, Ordering::Release);
            // SAFETY: Just initialized and published as immutable for `&self`.
            return Some(unsafe { (*self.value.get()).assume_init_ref() });
        }
        None
    }
}

/// One batch's [`CellFacts`], [`PlainCell`] and code-2 chains by real cell
/// index and [`BlockerFacts`] by entity slot, each kept from its first ask.
pub(crate) struct EntryFacts {
    /// Current even generation (>= 2) for `cells`, `plain`, and `blockers`.
    generation: u32,
    cells: Vec<GenSlot<CellFacts>>,
    /// Each real cell's `(generation << 32) | PlainCell.0`.
    plain: Vec<AtomicU64>,
    blockers: Vec<GenSlot<BlockerFacts>>,
    /// Current even generation (>= 2) for `chains` (reset once per batch).
    chains_generation: u32,
    /// Each real cell's ground (`2 * index`) and deck (`2 * index + 1`)
    /// code-2 chain ([`EntryFacts::code2_chain`]).
    chains: Vec<GenSlot<u64>>,
}

impl Default for EntryFacts {
    fn default() -> Self {
        Self {
            generation: 2,
            cells: Vec::new(),
            plain: Vec::new(),
            blockers: Vec::new(),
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
            .field("cells", &self.cells.len())
            .field("blockers", &self.blockers.len())
            .finish()
    }
}

impl EntryFacts {
    /// Forget every kept fact and fit the tables to `cells` real cells and
    /// `slots` entity slots, before a batch. Runs in O(1) via generation bump.
    pub(crate) fn reset(&mut self, cells: usize, slots: usize) {
        let next_gen = self.generation.wrapping_add(2);
        if next_gen < 2 {
            for slot in &mut self.cells {
                *slot.state.get_mut() = 0;
            }
            for slot in &mut self.plain {
                *slot.get_mut() = 0;
            }
            for slot in &mut self.blockers {
                *slot.state.get_mut() = 0;
            }
            self.generation = 2;
        } else {
            self.generation = next_gen;
        }
        self.cells.resize_with(cells, GenSlot::new);
        self.plain.resize_with(cells, AtomicU64::default);
        self.blockers.resize_with(slots, GenSlot::new);
    }

    /// Forget every kept code-2 chain and fit the table to `cells` real
    /// cells, before a batch: only a batch's searches share chains.
    pub(crate) fn reset_chains(&mut self, cells: usize) {
        let next_gen = self.chains_generation.wrapping_add(2);
        if next_gen < 2 {
            for slot in &mut self.chains {
                *slot.state.get_mut() = 0;
            }
            self.chains_generation = 2;
        } else {
            self.chains_generation = next_gen;
        }
        self.chains.resize_with(2 * cells, GenSlot::new);
    }

    /// Real cell `index`'s facts, kept from this batch's first ask, lent to
    /// `see`: most asks read a few fields of them.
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
        let ready = self.generation;
        let slot = &self.cells[index];
        if let Some(facts) = slot.get(ready) {
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled() || *facts == read(),
                "real cell {index} changed during a path search"
            );
            return CellFactsRef::Ref(facts);
        }
        let facts = read();
        if let Some(stored) = slot.try_insert(ready, facts) {
            return CellFactsRef::Ref(stored);
        }
        CellFactsRef::Owned(facts)
    }

    /// Real cell `index`'s [`PlainCell`], kept from this batch's first ask.
    /// Searches asking at once may each read it and store the same bits:
    /// every read sees the one unchanged world.
    #[inline]
    pub(super) fn plain(&self, index: usize, read: impl Fn() -> PlainCell) -> PlainCell {
        let ready = self.generation;
        let kept = &self.plain[index];
        let word = kept.load(Ordering::Relaxed);
        let cell = if (word >> 32) as u32 == ready {
            PlainCell(word as u32)
        } else {
            let cell = read();
            kept.store(
                (u64::from(ready) << 32) | u64::from(cell.0),
                Ordering::Relaxed,
            );
            cell
        };
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled() || cell == read(),
            "real cell {index} changed during a path search"
        );
        cell
    }

    /// The facts of the entity in `slot`, kept from this batch's first ask.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn blocker(&self, slot: usize, read: impl Fn() -> BlockerFacts) -> BlockerFacts {
        *self
            .blocker_ref(slot, || Some(read()))
            .expect("blocker closure returned Some")
            .get()
    }

    /// Like [`Self::blocker`], returning a borrowed [`BlockerFactsRef`] so
    /// cached hits never load the cold `GameEntity` record or copy the
    /// 64-byte [`BlockerFacts`] struct.
    #[inline]
    pub(super) fn blocker_ref<'a>(
        &'a self,
        slot_index: usize,
        read: impl Fn() -> Option<BlockerFacts>,
    ) -> Option<BlockerFactsRef<'a>> {
        let ready = self.generation;
        let slot = &self.blockers[slot_index];
        if let Some(facts) = slot.get(ready) {
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled() || read() == Some(*facts),
                "the entity in slot {slot_index} changed during a path search"
            );
            return Some(BlockerFactsRef::Ref(facts));
        }
        let facts = read()?;
        if let Some(stored) = slot.try_insert(ready, facts) {
            return Some(BlockerFactsRef::Ref(stored));
        }
        Some(BlockerFactsRef::Owned(facts))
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
        let ready = self.chains_generation;
        let slot = &self.chains[note];
        if let Some(&word) = slot.get(ready)
            && word & CHAIN_KEPT != 0
            && unlisted.is_none_or(|mover| word & Code2Chain::name_bit(mover) == 0)
        {
            let jams = word & CHAIN_JAMS != 0;
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled()
                    || walk().map(|chain| chain.jams) == Ok(jams),
                "the code-2 chain from real cell {index} changed during a path search"
            );
            return Ok(jams);
        }
        let chain = walk()?;
        if chain.shared {
            let jams = if chain.jams { CHAIN_JAMS } else { 0 };
            let _ = slot.try_insert(ready, CHAIN_KEPT | jams | chain.named);
        }
        Ok(chain.jams)
    }
}

/// Borrowed or owned [`CellFacts`] returned by [`EntryFacts::cell_ref`].
#[derive(Clone, Copy)]
pub(super) enum CellFactsRef<'a> {
    Ref(&'a CellFacts),
    Owned(CellFacts),
}

impl CellFactsRef<'_> {
    #[inline]
    pub(super) fn get(&self) -> &CellFacts {
        match self {
            Self::Ref(facts) => facts,
            Self::Owned(facts) => facts,
        }
    }
}

/// Borrowed or owned [`BlockerFacts`] returned by [`EntryFacts::blocker_ref`].
#[derive(Clone, Copy)]
pub(super) enum BlockerFactsRef<'a> {
    Ref(&'a BlockerFacts),
    Owned(BlockerFacts),
}

impl BlockerFactsRef<'_> {
    #[inline]
    pub(super) fn get(&self) -> &BlockerFacts {
        match self {
            Self::Ref(facts) => facts,
            Self::Owned(facts) => facts,
        }
    }
}

/// What Can_Enter_Cell reads of one real cell. Its object lists' members, its
/// tube, the first-Building lookups and MovementRestrictedTo's land, tile and
/// overlay reads stay live; a [`PlainCell`] keeps only whether it has a tube.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CellFacts {
    pub(super) coord: (i16, i16),
    pub(super) level: i8,
    pub(super) slope: u8,
    pub(super) flags: u32,
    /// The raw ground and deck occupation bytes, each with its infantry owner.
    pub(super) ground: (u8, Option<InternedId>),
    pub(super) deck: (u8, Option<InternedId>),
    pub(super) in_playfield: bool,
    pub(super) overlay: OverlayCell,
    pub(super) terrain_object: bool,
    /// Whether the ground and deck object lists yield anything, a terrain
    /// object included.
    pub(super) ground_listed: bool,
    pub(super) deck_listed: bool,
    pub(super) speed_costs: SpeedCostProfile,
}

impl CellFacts {
    /// Real cell `index` as the world holds it now. Reads no lookup, so it
    /// never stamps the shared Dummy.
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
        let (ground, deck) = raw_occupation.occupants_both_at_xy(rx, ry);
        let (ground_ent, deck_ent) = occupancy.has_ground_and_deck_objects(rx, ry);
        let overlay = overlays.map_or_else(OverlayCell::default, |grid| *grid.cell(rx, ry));
        let in_playfield = playfield_bounds.is_some_and(|bounds| {
            bounds.contains_height_aware_packed(i32::from(rx), i32::from(ry), level, slope)
        });
        Self {
            coord: (rx as i16, ry as i16),
            level,
            slope,
            flags: c.bridge_facts.raw_flags,
            ground,
            deck,
            in_playfield,
            overlay,
            terrain_object: has_terrain_object,
            ground_listed: ground_ent || has_terrain_object,
            deck_listed: deck_ent,
            speed_costs: c.speed_costs,
        }
    }

    /// Whether `layer`'s object list yields anything. Other layers' lists are
    /// walked live.
    pub(super) fn listed(&self, layer: MovementLayer) -> bool {
        match layer {
            MovementLayer::Ground => self.ground_listed,
            MovementLayer::Bridge => self.deck_listed,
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
    /// Set in every kept word, so 0 is "not asked yet".
    const KNOWN: u32 = 1 << 31;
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
    /// without populating `EntryFacts::cells` (`OnceLock<CellFacts>`). Empty
    /// cells are answered completely by [`PlainCell`] and never need full
    /// [`CellFacts`], avoiding ~70% of `OnceLock` fills and reset churn.
    #[allow(clippy::too_many_arguments)]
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
                    c.speed_costs
                        .cost_for_speed_type(speed)
                        .map_or(0, |cost| {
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

    /// The bits of the cell with `facts`, holding a tube when `tube`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn new(facts: &CellFacts, tube: bool, rules: &RuleSet) -> Self {
        let flat = facts.flags & 0x100 == 0 && !tube;
        let empty = flat && facts.ground == (0, None) && !facts.ground_listed && facts.in_playfield;
        let wall_or_crate = empty
            && facts.overlay.overlay_id.is_some_and(|overlay| {
                rules
                    .overlay_registry()
                    .flags(overlay)
                    .is_none_or(|flags| flags.crate_type || flags.wall)
            });
        // Bits 8..16: the land row resolved for SpeedType n; 16..24: nonzero.
        // Only empty cells without wall/crate overlays are asked for
        // `row_nonzero` in `plain_entry`.
        let rows = if empty && !wall_or_crate {
            Self::SPEEDS
                .iter()
                .enumerate()
                .map(|(n, &speed)| {
                    facts
                        .speed_costs
                        .cost_for_speed_type(speed)
                        .map_or(0, |cost| {
                            (1 << (8 + n)) | (u32::from(!cost.is_zero()) << (16 + n))
                        })
                })
                .fold(0, |rows, row| rows | row)
        } else {
            0
        };
        Self(
            Self::KNOWN
                | if flat { Self::FLAT } else { 0 }
                | if empty { Self::EMPTY } else { 0 }
                | if wall_or_crate {
                    Self::WALL_OR_CRATE
                } else {
                    0
                }
                | rows
                | u32::from(facts.level as u8),
        )
    }

    pub(super) fn flat(self) -> bool {
        self.0 & Self::FLAT != 0
    }

    pub(super) fn empty(self) -> bool {
        self.0 & Self::EMPTY != 0
    }

    pub(super) fn wall_or_crate(self) -> bool {
        self.0 & Self::WALL_OR_CRATE != 0
    }

    pub(super) fn level(self) -> i8 {
        self.0 as u8 as i8
    }

    /// The row the word keeps for SpeedType `speed`, for
    /// [`Self::row_nonzero`]; `None` for one it keeps none for.
    pub(super) fn speed_row(speed: SpeedType) -> Option<u32> {
        Self::SPEEDS
            .iter()
            .position(|&known| known == speed)
            .map(|n| n as u32)
    }

    /// Whether the land row `n` ([`Self::speed_row`]) is nonzero, when the
    /// cell has one ([`CellFacts::speed_costs`]).
    pub(super) fn row_nonzero(self, n: u32) -> Option<bool> {
        (self.0 >> (8 + n) & 1 != 0).then_some(self.0 >> (16 + n) & 1 != 0)
    }
}

/// One blocker in a cell's object list as Can_Enter_Cell reads it: a path
/// search's kept [`BlockerFacts`], or the entity itself at a frame. An ask
/// outside a search reads each fact only where its branch tests it, with the
/// read [`BlockerFacts::of`] makes, so it answers as the copy would
/// (VERA-only; every read is of the blocker's own record and stamps no
/// Dummy).
#[derive(Clone, Copy)]
pub(super) enum Blocker<'a> {
    Kept(BlockerFactsRef<'a>),
    Live(&'a GameEntity, crate::sim::world::MoverFacts, bool, u32),
}

impl Blocker<'_> {
    #[inline]
    pub(super) fn category(&self) -> EntityCategory {
        match self {
            Self::Kept(facts) => facts.get().crush.category,
            Self::Live(b, _, _, _) => b.category(),
        }
    }

    /// Iron Curtain or Force Shield at that frame.
    #[inline]
    pub(super) fn invulnerable(&self) -> bool {
        self.crush().iron_curtained
    }
}

/// [`BlockerFacts`] and the [`Blocker`] read of each of its facts, from one
/// list of each fact's read of the blocker `$b` at frame `$frame`.
macro_rules! blocker_facts {
    (|$b:ident, $mover_facts:ident, $foot_occupation:ident, $frame:ident| $($(#[$doc:meta])* $fact:ident: $ty:ty = $read:expr,)*) => {
        /// What Can_Enter_Cell reads of one blocker in a cell's object list,
        /// at one frame.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(super) struct BlockerFacts {
            $($(#[$doc])* pub(super) $fact: $ty,)*
        }

        impl BlockerFacts {
            /// VERA-only: a per-batch read-only copy of each blocker's
            /// category, owner, type, cloak, crush target, motion, facing and
            /// position, with its warp, disguise, gate, bunker, occupation and
            /// track-slot bits, for classify_foot_entry (Infantry
            /// `0x0051BF90` / Unit `0x0073F0A0`); the entity records are the
            /// source of truth, rebuilt every batch. An ask outside a batch
            /// reads them fresh ([`Blocker::Live`]).
            pub(super) fn of(
                $b: &GameEntity,
                $mover_facts: crate::sim::world::MoverFacts,
                $foot_occupation: bool,
                $frame: u32,
            ) -> Self {
                Self { $($fact: $read,)* }
            }
        }

        impl Blocker<'_> {
            $(
                #[inline]
                #[allow(dead_code, unused_variables)]
                pub(super) fn $fact(&self) -> $ty {
                    match *self {
                        Self::Kept(ref facts) => facts.get().$fact,
                        Self::Live($b, $mover_facts, $foot_occupation, $frame) => $read,
                    }
                }
            )*
        }
    };
}

blocker_facts! { |b, mover_facts, foot_occupation_enabled, frame|
    owner: InternedId = b.owner(),
    type_ref: InternedId = b.type_ref(),
    /// Its crush inputs, with its category and Iron Curtain.
    crush: CrushTarget = CrushTarget::from_entity(b, mover_facts, frame),
    /// Its world coordinate, its cell's x and its body facing.
    position: DriveCoord = crate::sim::movement::ground_pose::position_world_coord(&b.position),
    rx: u16 = b.position.rx(),
    facing: u16 = b.body_facing_current(frame),
    /// `motion_query::is_moving`, and whether it has a NavCom or turns.
    moving: Option<bool> = crate::sim::movement::motion_query::is_moving(b),
    nav_com: bool = b.navigation.nav_com().is_some(),
    rotating: bool = b.body_facing.is_rotating(frame),
    warped_out: bool = b.is_warped_out(),
    fully_cloaked: bool = b.cloak().is_some_and(|s| s.is_fully_cloaked()),
    disguised: bool = b.seldom.disguise.as_ref().is_some_and(|s| s.is_disguised()),
    open_gate: bool = b.is_open_gate(),
    bunker_occupied: bool = b.bunker.occupant().is_some(),
    foot_occupation: bool = foot_occupation_enabled,
    occupant_slot_a4: bool =
        crate::sim::movement::drive_track::occupant_slot_a4_answers_true(b),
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
            coord: (1, 2),
            level,
            slope: 0,
            flags: 0,
            ground: (0, None),
            deck: (0, None),
            in_playfield: true,
            overlay: OverlayCell::default(),
            terrain_object: false,
            ground_listed: false,
            deck_listed: false,
            speed_costs: SpeedCostProfile::default(),
        }
    }

    fn blocker(id: u64, rx: u16) -> BlockerFacts {
        BlockerFacts::of(
            &GameEntity::test_default(id, "MTNK", "Americans", rx, 0),
            crate::sim::world::MoverFacts::default(),
            true,
            0,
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
            assert_eq!(
                facts.cells[index].get(facts.generation),
                Some(&cell_facts(2))
            );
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
        assert_eq!(
            facts.blockers[69].get(facts.generation),
            Some(&blocker(2, 9))
        );
    }

    /// Generation wraparound clears stale slots cleanly so a wrapped table
    /// never aliases a previously cached entry.
    #[test]
    fn generation_wraparound_clears_stale_entries() {
        let mut facts = EntryFacts::default();
        facts.generation = u32::MAX - 1;
        facts.chains_generation = u32::MAX - 1;
        facts.reset(4, 4);
        facts.reset_chains(4);
        assert_eq!(facts.generation, 2);
        assert_eq!(facts.chains_generation, 2);
        facts.cell(0, || cell_facts(5), |_| ());
        facts.plain(0, || PlainCell(PlainCell::KNOWN | 5));
        facts.blocker(0, || blocker(1, 5));
        assert_eq!(
            facts.code2_chain(0, MovementLayer::Ground, None, || Ok(shared_walk(true))),
            Ok(true)
        );
        facts.generation = u32::MAX - 1;
        facts.chains_generation = u32::MAX - 1;
        facts.reset(4, 4);
        facts.reset_chains(4);
        assert!(facts.cells[0].get(facts.generation).is_none());
        assert!(facts.blockers[0].get(facts.generation).is_none());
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
        let writing = facts.generation - 1;
        facts.cells[0].state.store(writing, Ordering::Relaxed);
        facts.blockers[0].state.store(writing, Ordering::Relaxed);
        assert_eq!(facts.cell(0, || cell_facts(4), |&own| own), cell_facts(4));
        assert_eq!(facts.cell_ref(0, || cell_facts(5)).get().level, 5);
        assert_eq!(facts.blocker(0, || blocker(1, 7)), blocker(1, 7));
        assert_eq!(
            facts.blocker_ref(0, || Some(blocker(1, 8))).map(|r| *r.get()),
            Some(blocker(1, 8))
        );
        assert!(facts.cells[0].get(facts.generation).is_none());
        assert!(facts.blockers[0].get(facts.generation).is_none());

        // `blocker_ref` with `None` does not claim or populate the slot.
        facts.reset(1, 2);
        assert!(facts.blocker_ref(1, || None).is_none());
        assert!(facts.blockers[1].get(facts.generation).is_none());
        assert_eq!(
            facts.blocker_ref(1, || Some(blocker(2, 11))).map(|r| *r.get()),
            Some(blocker(2, 11))
        );
        assert_eq!(
            facts.blockers[1].get(facts.generation),
            Some(&blocker(2, 11))
        );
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
}
