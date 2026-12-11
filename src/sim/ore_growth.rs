//! Ore growth and spread system — data-driven from rules.ini and map INI.
//!
//! The YR per-type queues read and write `OverlayGrid` directly; it is the
//! only tiberium store.
//! Native gates (see [`OreGrowthConfig::resolve`]):
//! - map INI [Basic] `TiberiumGrowthEnabled` (`ScenarioClass+0x34A6`) gates
//!   both per-type drivers;
//! - `ScenarioClass` flags bits `0x40`/`0x80` (`TiberiumGrows`/
//!   `TiberiumSpreads`), owned by the scenario session: forced on at every
//!   skirmish/multiplayer start, read from the map `[SpecialFlags]` only in
//!   GameMode 0.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/overlay_grid, sim/tiberium, sim/rng
//!   (SimRng), rules/.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use std::collections::BTreeSet;
use std::hash::{Hash, Hasher};

use crate::map::authored_overlay::NativeOverlayMapShape;
use crate::map::basic::BasicSection;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::{OverlayTypeRegistry, TiberiumImageError};
use crate::rules::ruleset::RuleSet;
use crate::rules::tiberium_type::{TiberiumTypeId, TiberiumTypeRegistry};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::houses::Houses;
use crate::sim::light_sources::LightingSources;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;

/// Initialize per-type tiberium growth/spread queues from the current overlay grid.
/// Returns `None` when no overlay grid exists (queues reset empty).
#[allow(clippy::too_many_arguments)]
pub fn initialize_native_tiberium_queues(
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &mut OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &crate::sim::scenario_session::ScenarioSession,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    basic: &BasicSection,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    native_rect: (u16, u16),
) -> Result<Option<NativeTiberiumRebuildStats>, TiberiumImageError> {
    ore_growth_config.reload_for_scenario(basic, session);
    let overlay_grid = overlays;
    let (width, height) = overlay_grid
        .map(|grid| (grid.width(), grid.height()))
        .or_else(|| resolved_terrain.map(|terrain| (terrain.width(), terrain.height())))
        .unwrap_or((0, 0));
    ore_growth_state.reset_for_cell_array(width, height);
    let mut source_object_cells = terrain_objects
        .cell_index()
        .keys()
        .copied()
        .collect::<BTreeSet<_>>();
    source_object_cells.extend(
        occupancy.occupied_cells_on_layer(crate::sim::movement::locomotor::MovementLayer::Ground),
    );
    let Some(overlay_grid) = overlay_grid else {
        ore_growth_state.reset_native_tiberium_classes_for_rect(
            native_rect,
            0,
            session.binary_frame(),
        );
        return Ok(None);
    };
    Ok(Some(
        ore_growth_state.rebuild_native_tiberium_queues_from_overlays(
            overlay_grid,
            overlay_registry,
            &rules.tiberium_types,
            resolved_terrain,
            &source_object_cells,
            ore_growth_config.grows(),
            ore_growth_config.spreads(),
            session.binary_frame(),
            native_rect,
        )?,
    ))
}
use crate::sim::overlay_mark_host::RuntimeOverlayError;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::tiberium::{
    ADJACENT_OFFSETS, NativeCellObjectView, NewTiberiumAdmission, TiberiumPlacementObjectContext,
    admit_new_tiberium_target, can_spread_tiberium, place_tiberium, spread_tiberium,
};
use crate::sim::timer::CdTimer;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::native_heap::NativeHeap;
use crate::util::native_x87::{NativeF64Bits, X87Chop53, X87Ordering};

/// The `1e-05` double at `0x007E3810` every tiberium percentage gate compares
/// against (`CanGrowTiberium @ 0x00483620`, `CanSpreadTiberium @ 0x00483690`,
/// `GrowthProcessor @ 0x00722F00`, `SpreadProcessor @ 0x00722440`).
const NATIVE_PERCENT_MIN_BITS: u64 = 0x3EE4_F8B5_88E3_68F1;
/// Growth queue admission literal: `AddToGrowthQueue @ 0x007235A0` and the
/// processor reinsert test `OverlayData < 0x0B` (not `MaxDensity - 1`).
const GROWTH_QUEUE_DENSITY_LIMIT: u8 = 0x0B;
/// `GrowthProcessor`: rebuild when `heap count > capacity - 2 * batch`.
const GROWTH_PROCESSOR_REBUILD_BATCH_FACTOR: i64 = 2;
/// `SpreadProcessor`: rebuild when `heap count > capacity - 0x14`.
const SPREAD_PROCESSOR_REBUILD_SLACK: i64 = 0x14;

/// Native AddToGrowthQueue priority jitter span.
const GROWTH_QUEUE_PRIORITY_WINDOW: u32 = 50;
const GROWTH_BATCH_MIN: u32 = 5;
const GROWTH_BATCH_MAX: u32 = 50;
const SPREAD_BATCH_MIN: u32 = 5;
const SPREAD_BATCH_MAX: u32 = 25;
/// `GrowthDriver_AllTypes @ 0x00722CA9`: the `0.3` double at `0x007E5138`
/// (bytes `33 33 33 33 33 33 D3 3F`) loaded when `ScenarioClass` flags bit
/// `0x40` (`TiberiumGrows`) is set.
const NATIVE_GROWTH_RELOAD_FAST_MULTIPLIER_BITS: u64 = 0x3FD3_3333_3333_3333;
/// `0x00722CB1`: the `1.0` double at `0x007E1718` (`00 .. F0 3F`) loaded
/// when the bit is clear.
const NATIVE_GROWTH_RELOAD_UNIT_MULTIPLIER_BITS: u64 = 0x3FF0_0000_0000_0000;

/// Effective ore growth configuration resolved once at map load.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OreGrowthConfig {
    /// `ScenarioClass+0x34A6` (`[Basic] TiberiumGrowthEnabled`, default 1 from
    /// `Set_Defaults @ 0x00683848`, read at `Read_INI_Basic @ 0x0068A57A`):
    /// the entry gate of both `GrowthDriver_AllTypes @ 0x00722C40` and
    /// `SpreadDriver_AllTypes @ 0x007221B0`, and of `CanGrowTiberium`.
    grows: bool,
    /// `ScenarioClass` flags bit `0x80` (`TiberiumSpreads`): the
    /// `CellClass::CanSpreadTiberium @ 0x00483690` gate.
    spreads: bool,
    /// `ScenarioClass` flags bit `0x40` (`TiberiumGrows`): selects the
    /// `Growth * 0.3` growth-timer reload (`0x00722CA4`).
    #[serde(default)]
    tiberium_grows_flag: bool,
}

impl OreGrowthConfig {
    pub const fn grows(&self) -> bool {
        self.grows
    }

    pub const fn spreads(&self) -> bool {
        self.spreads
    }

    pub const fn tiberium_grows_flag(&self) -> bool {
        self.tiberium_grows_flag
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_grows_for_test(&mut self, grows: bool) {
        self.grows = grows;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spreads_for_test(&mut self, spreads: bool) {
        self.spreads = spreads;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(grows: bool, spreads: bool, tiberium_grows_flag: bool) -> Self {
        Self {
            grows,
            spreads,
            tiberium_grows_flag,
        }
    }

    /// Execute86 at6DDBB4 stores Action+90's low byte at Scenario+34A6.
    /// CanGrow483620 and drivers722C40/7221B0 test that byte for nonzero.
    /// This is independent of the SpecialFlags growth/spread bits.
    pub(crate) fn set_enabled_from_trigger(&mut self, value: i32) {
        self.grows = value as u8 != 0;
    }

    /// The gate is mutable through86, so it must distinguish worlds before
    /// their queues next run. Preserve the unloaded, disabled legacy fold.
    pub(crate) fn hash_enabled(&self, hasher: &mut impl Hasher) {
        if self.grows {
            b"ore-growth-enabled-v1".hash(hasher);
            self.grows.hash(hasher);
        }
    }

    /// Resolve the native gates for this session.
    ///
    /// `[Basic] TiberiumGrowthEnabled` is read in every game mode. An offline
    /// skirmish copies the process flags at 0x00687C23. Network PregameSetup
    /// (0x005E74CD) sets both bits. The campaign reader (0x006B8CA0)
    /// takes the map overrides, with the retained bits as defaults.
    /// `[General] TiberiumGrows/TiberiumSpreads` have no gamemd reader (the
    /// only readers of those key strings are `[SpecialFlags]` I/O at
    /// `0x006B8B30`/`0x006B8CA0` and `[MultiplayerDialogSettings]` at
    /// `0x006720AA`).
    pub fn resolve(
        basic: &BasicSection,
        session: &crate::sim::scenario_session::ScenarioSession,
    ) -> Self {
        let grows = basic.tiberium_growth_enabled.unwrap_or(true);
        let tiberium_grows_flag = session.tiberium_grows_flag();
        let spreads = session.tiberium_spreads_flag();
        log::info!(
            "OreGrowthConfig: grows={}, spreads={}, tiberium_grows_flag={}",
            grows,
            spreads,
            tiberium_grows_flag,
        );

        Self {
            grows,
            spreads,
            tiberium_grows_flag,
        }
    }

    /// Re-read the gates for the scenario being loaded ([`Self::resolve`]).
    pub fn reload_for_scenario(
        &mut self,
        basic: &BasicSection,
        session: &crate::sim::scenario_session::ScenarioSession,
    ) {
        *self = Self::resolve(basic, session);
    }

    /// Disabled config — no growth or spread.
    pub fn disabled() -> Self {
        Self {
            grows: false,
            spreads: false,
            tiberium_grows_flag: false,
        }
    }
}

/// `TiberiumClass::GrowthDriver_AllTypes @ 0x00722C40`, reload at
/// `0x00722C9E..0x00722CE3`: after `GrowthProcessor` returns, `FLD` the `0.3`
/// double (`ScenarioClass` flags `& 0x40`) or `1.0`, `FILD` the `Growth=`
/// int (`TiberiumClass+0xA8`), `FMUL`, then `Math::ftol @ 0x007C5F00`
/// (`FISTP qword`), storing the low dword into the timer duration
/// (`TiberiumClass+0x124`).
///
/// Rounding: `WinMain @ 0x006BBFC1` calls `_controlfp(_RC_CHOP, _MCW_RC)`
/// (`0x300, 0x300`) and `0x007C5EE4` then captures that control word
/// (`0x0E7F`: 53-bit precision, round toward zero) for `ftol`, so both the
/// multiply and the conversion truncate. Stock `Growth=2200` therefore reloads
/// to **659** (2200 x 0.3 chops just below 660), `Growth=10000` to 2999.
pub(crate) fn native_growth_timer_reload(growth: i32, tiberium_grows_flag: bool) -> i32 {
    let multiplier_bits = if tiberium_grows_flag {
        NATIVE_GROWTH_RELOAD_FAST_MULTIPLIER_BITS
    } else {
        NATIVE_GROWTH_RELOAD_UNIT_MULTIPLIER_BITS
    };
    let multiplier = X87Chop53::load_f64(NativeF64Bits::from_bits(multiplier_bits))
        .expect("retail reload multipliers are finite normals");
    let product = X87Chop53::mul(X87Chop53::load_i32(growth), multiplier);
    // The signed-dword input and multiplier at most 1.0 fit signed64;
    // native keeps EAX (the low dword).
    X87Chop53::ftol_i32_low_masked(product)
}

/// Native `TiberiumClass` queue/timer state shell.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct NativeTiberiumState {
    pub classes: Vec<NativeTiberiumClassState>,
}

/// Per-type native growth/spread scheduler state.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct NativeTiberiumClassState {
    pub growth_timer: CdTimer,
    pub spread_timer: CdTimer,
    /// `TiberiumClass+0x110/+0x114/+0x118` growth queue store.
    pub growth: NativeTiberiumQueue,
    /// `TiberiumClass+0xF4/+0xF8/+0xFC` spread queue store.
    pub spread: NativeTiberiumQueue,
    /// Growth flag-byte plane (`+0x114`), one flag per real cell.
    pub growth_bitmap: BTreeSet<(u16, u16)>,
    /// Spread flag-byte plane (`+0xF8`).
    pub spread_bitmap: BTreeSet<(u16, u16)>,
}

/// One native `TiberiumClass` queue store: the append-only entry array with
/// its monotonically increasing counter, the float min-heap of entry
/// references, and the store capacity.
///
/// gamemd-derived: `TiberiumClass::InitGrowthQueues_All @ 0x00722D00` /
/// `InitSpreadQueues_All @ 0x00722240` size the entry array, the flag plane,
/// and the heap from `FUN_0042B1F0 = (MapRect.Height + 4) * MapRect.Width *
/// 2`. Every insert site (`RebuildGrowthQueue @ 0x007233A0`,
/// `RebuildSpreadQueue @ 0x007228B0`, `AddToGrowthQueue @ 0x007235A0`,
/// `AddToSpreadQueue @ 0x00722AF0`, the processor reinserts at
/// `0x00723060..0x007230D8` and `0x0072259A..0x00722614`) appends the entry
/// at the array counter unconditionally, increments the counter, and then
/// inserts its reference into the shared native heap, which drops it when the
/// heap is full. The processors pop the heap (`FloatMinHeap::SiftDown @
/// 0x005AD870`). The array contents past the popped references are never
/// reused before a rebuild.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NativeTiberiumQueue {
    /// Entry array in insertion order (the native counter is its length).
    entries: Vec<NativeTiberiumQueueEntry>,
    /// The entry-array indices by priority; its size word is the store
    /// capacity.
    heap: NativeHeap<u32>,
}

impl Default for NativeTiberiumQueue {
    /// An unsized store (capacity 0): every insert stays array-only until a
    /// rebuild sizes it.
    fn default() -> Self {
        Self::with_capacity(0)
    }
}

/// Where one native insert landed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeQueueInsert {
    /// Appended to the array and sifted into the heap.
    Heaped,
    /// Appended to the array only: the heap already holds `capacity - 1`
    /// references, so the native insert skips the heap.
    ArrayOnly,
}

impl NativeTiberiumQueue {
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_parts_for_test(
        entries: Vec<NativeTiberiumQueueEntry>,
        heap: NativeHeap<u32>,
    ) -> Self {
        Self { entries, heap }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn entries_for_test(&self) -> &[NativeTiberiumQueueEntry] {
        &self.entries
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn heap_slice_for_test(&self) -> &[u32] {
        self.heap.as_slice()
    }

    pub fn with_capacity(capacity: u32) -> Self {
        Self {
            entries: Vec::new(),
            heap: NativeHeap::new(capacity as usize),
        }
    }

    /// Heap count (`+0x110` / `+0xF4` first dword).
    pub fn len(&self) -> usize {
        self.heap.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Entry-array counter (`+0x10C` / `+0xF0`).
    pub fn array_len(&self) -> usize {
        self.entries.len()
    }

    pub fn capacity(&self) -> u32 {
        u32::try_from(self.heap.size()).expect("the store capacity is a native dword")
    }

    /// Rebuilds reset the logical stores; retain their backing allocations.
    fn reset_for_rebuild(&mut self, capacity: u32) {
        self.entries.clear();
        self.heap.reset(capacity as usize);
    }

    /// Entries referenced by the heap, in heap slot order (slot 1 first).
    #[cfg(any(test, feature = "test-support"))]
    pub fn iter_heap(&self) -> impl Iterator<Item = &NativeTiberiumQueueEntry> + '_ {
        self.heap
            .as_slice()
            .iter()
            .map(move |&index| &self.entries[index as usize])
    }

    /// The entry at heap slot `slot + 1` (slot 0 is the root).
    #[cfg(any(test, feature = "test-support"))]
    pub fn heap_entry(&self, slot: usize) -> Option<&NativeTiberiumQueueEntry> {
        self.heap
            .as_slice()
            .get(slot)
            .map(|&index| &self.entries[index as usize])
    }

    /// Native insert: append, then heap-insert while capacity allows.
    pub fn push(&mut self, entry: NativeTiberiumQueueEntry) -> NativeQueueInsert {
        let index = u32::try_from(self.entries.len()).expect("queue array fits u32");
        self.entries.push(entry);
        if self.heap.push(index, by_priority(&self.entries)) {
            NativeQueueInsert::Heaped
        } else {
            NativeQueueInsert::ArrayOnly
        }
    }

    /// Native processor pop: take slot 1, move the last slot to the root, and
    /// sift it down (`FloatMinHeap::SiftDown @ 0x005AD870`).
    pub fn pop_root(&mut self) -> Option<NativeTiberiumQueueEntry> {
        let root = self.heap.pop(by_priority(&self.entries))?;
        Some(self.entries[root as usize])
    }

    fn hash_into(&self, hasher: &mut impl Hasher) {
        self.capacity().hash(hasher);
        self.entries.len().hash(hasher);
        for entry in &self.entries {
            entry.rx.hash(hasher);
            entry.ry.hash(hasher);
            entry.priority_bits.hash(hasher);
        }
        self.heap.as_slice().hash(hasher);
    }
}

/// The queues' order: their entries' float priorities, compared as native's
/// `FCOMP` does for finite floats.
fn by_priority(entries: &[NativeTiberiumQueueEntry]) -> impl Fn(&u32, &u32) -> bool + '_ {
    move |&a, &b| priority_f32(&entries[a as usize]) < priority_f32(&entries[b as usize])
}

/// `FUN_0042B1F0`: `(MapRect.Height + 4) * MapRect.Width * 2`.
pub fn native_tiberium_queue_capacity(native_rect: (u16, u16)) -> u32 {
    (u32::from(native_rect.1) + 4) * u32::from(native_rect.0) * 2
}

/// `pct >= 1e-05` in native double arithmetic: the admission gate of
/// `CanGrowTiberium`/`CanSpreadTiberium` (reject when `pct < 1e-05`).
pub(crate) fn native_percentage_admits(bits: u64) -> bool {
    let Ok(value) = X87Chop53::load_f64(NativeF64Bits::from_bits(bits)) else {
        return false;
    };
    let Ok(min) = X87Chop53::load_f64(NativeF64Bits::from_bits(NATIVE_PERCENT_MIN_BITS)) else {
        return false;
    };
    X87Chop53::compare(value, min) != X87Ordering::Less
}

/// `pct > 1e-05`: the processor entry gate (`FCOMP` then `TEST AH,0x41`
/// returns on below-or-equal).
fn native_percentage_drives(bits: u64) -> bool {
    let Ok(value) = X87Chop53::load_f64(NativeF64Bits::from_bits(bits)) else {
        return false;
    };
    let Ok(min) = X87Chop53::load_f64(NativeF64Bits::from_bits(NATIVE_PERCENT_MIN_BITS)) else {
        return false;
    };
    X87Chop53::compare(value, min) == X87Ordering::Greater
}

/// Processor batch: `FILD heap_count; FMUL [pct]; call _ftol` under the
/// process's 53-bit chop control word, then the signed clamp `[min, max]` of
/// EAX alone, the low dword of the `ftol` result (`0x00722F3C..0x00722F68`
/// growth, `0x00722480..0x007224AC` spread).
fn native_processor_batch(heap_count: usize, percentage_bits: u64, min: u32, max: u32) -> u32 {
    let count = i32::try_from(heap_count).unwrap_or(i32::MAX);
    let scaled = X87Chop53::load_f64(NativeF64Bits::from_bits(percentage_bits))
        .map(|percentage| X87Chop53::mul(X87Chop53::load_i32(count), percentage))
        .map_or(0, X87Chop53::ftol_i32_low_masked);
    scaled.clamp(min as i32, max as i32) as u32
}

/// Heap entry shell for native growth/spread queues.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NativeTiberiumQueueEntry {
    pub rx: u16,
    pub ry: u16,
    /// Raw IEEE bits for GameMD's float priority.
    pub priority_bits: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeTiberiumRebuildStats {
    pub growth_entries: usize,
    pub spread_entries: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeGrowthProcessStats {
    pub processor_calls: u32,
    pub attempt_rng_draws: u32,
    pub requested_attempts: u32,
    pub popped_entries: u32,
    pub stale_entries: u32,
    pub grown_entries: u32,
    pub reinserted_entries: u32,
    pub full_clears: u32,
    pub spread_feed_calls: u32,
    pub spread_enqueued_entries: u32,
}

impl NativeGrowthProcessStats {
    fn add(&mut self, other: Self) {
        self.processor_calls += other.processor_calls;
        self.attempt_rng_draws += other.attempt_rng_draws;
        self.requested_attempts += other.requested_attempts;
        self.popped_entries += other.popped_entries;
        self.stale_entries += other.stale_entries;
        self.grown_entries += other.grown_entries;
        self.reinserted_entries += other.reinserted_entries;
        self.full_clears += other.full_clears;
        self.spread_feed_calls += other.spread_feed_calls;
        self.spread_enqueued_entries += other.spread_enqueued_entries;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NativeSpreadProcessStats {
    pub processor_calls: u32,
    pub budget_rng_draws: u32,
    pub requested_budget: u32,
    pub popped_entries: u32,
    pub zero_target_entries: u32,
    pub spread_calls: u32,
    pub placed_entries: u32,
    pub reinserted_entries: u32,
    pub bitmap_clears: u32,
}

impl NativeSpreadProcessStats {
    fn add(&mut self, other: Self) {
        self.processor_calls += other.processor_calls;
        self.budget_rng_draws += other.budget_rng_draws;
        self.requested_budget += other.requested_budget;
        self.popped_entries += other.popped_entries;
        self.zero_target_entries += other.zero_target_entries;
        self.spread_calls += other.spread_calls;
        self.placed_entries += other.placed_entries;
        self.reinserted_entries += other.reinserted_entries;
        self.bitmap_clears += other.bitmap_clears;
    }
}

impl NativeTiberiumClassState {
    /// Both timers due now, as the TiberiumClass constructor leaves them
    /// (`0x0072176A..0x007217A0`, duration 0).
    ///
    /// INTENTIONAL DIFFERENCE: gamemd constructs TiberiumClass once per
    /// process (Init_Game -> RulesClass::Process `0x00668F65` -> ReadINI_All
    /// `0x00721D10`), the scenario reset `0x006686C0` keeps it, and every
    /// scenario load zeroes the frame counter `0x00A8ED84`. Its signed timer
    /// tests (`0x00722C87..0x00722C97`, `0x007221EE..0x007221FE`) then hold
    /// growth and spread in a second match until about the previous match's
    /// last reload frame. VERA gives every match the first match's state:
    /// a match must not depend on what the process played before it, which
    /// multiplayer peers and replays could not share.
    pub fn new_due(current_frame: u32, queue_capacity: u32) -> Self {
        Self {
            growth_timer: CdTimer::started(current_frame as i32, 0),
            spread_timer: CdTimer::started(current_frame as i32, 0),
            growth: NativeTiberiumQueue::with_capacity(queue_capacity),
            spread: NativeTiberiumQueue::with_capacity(queue_capacity),
            growth_bitmap: BTreeSet::new(),
            spread_bitmap: BTreeSet::new(),
        }
    }
}

/// Persistent tiberium growth and spread state. Lives in ProductionState.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OreGrowthState {
    /// Cells in the overlay storage (map_width * map_height).
    total_cells: usize,
    /// Map dimensions for cell coordinate conversion.
    map_width: u16,
    /// Map height for native neighbor bounds checks.
    #[serde(default)]
    map_height: u16,
    /// Native per-`TiberiumClass` state shell for the YR queue model.
    #[serde(default)]
    native_tiberium: NativeTiberiumState,
    /// The native `MapRect` (`[Map] Size` width/height, `0x0087F8DC` /
    /// `0x0087F8E0`) that sizes every queue store and orders every rebuild
    /// walk. The storage dimensions stand in until a rebuild supplies it.
    #[serde(default)]
    native_rect: (u16, u16),
}

impl OreGrowthState {
    #[cfg(any(test, feature = "test-support"))]
    pub fn native_tiberium_for_test(&self) -> &NativeTiberiumState {
        &self.native_tiberium
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn native_tiberium_mut_for_test(&mut self) -> &mut NativeTiberiumState {
        &mut self.native_tiberium
    }

    /// Empty growth and spread state for a map of the given dimensions.
    pub fn new(map_width: u16, map_height: u16) -> Self {
        Self {
            total_cells: map_width as usize * map_height as usize,
            map_width,
            map_height,
            native_tiberium: NativeTiberiumState::default(),
            native_rect: (map_width, map_height),
        }
    }

    /// Drop every queue and size the state for a `map_width` x `map_height`
    /// cell array, as a scenario load does before it rebuilds the queues
    /// ([`initialize_native_tiberium_queues`](crate::sim::runtime::initialize_native_tiberium_queues)).
    ///
    /// gamemd-derived: `TiberiumClass::FreeSpreadQueues_All @ 0x00722390` and
    /// `FreeGrowthQueues_All @ 0x00722E50` (`Clear_Scene @ 0x00685515/1A`,
    /// `RandomMapGenerator::InitMapFromSyntheticINI @ 0x00599A13/18`, the
    /// exit-time free `0x00581128/31` and the `MapClass` destructor) free each
    /// class's heap, entry array and flag plane and zero its array counter.
    /// They leave the timers alone, as this does not: the scenario load that
    /// follows re-arms them ([`NativeTiberiumClassState::new_due`]). Between
    /// the free and `InitGrowthQueues_All` no driver runs, so the null queues
    /// native holds there need no state of their own.
    pub(crate) fn reset_for_cell_array(&mut self, map_width: u16, map_height: u16) {
        *self = Self::new(map_width, map_height);
    }

    /// The native `MapRect` the queue stores are sized and walked from.
    pub fn native_rect(&self) -> (u16, u16) {
        self.native_rect
    }

    /// Mimic a snapshot written before the rect was serialized, whose
    /// `native_rect` deserializes to the serde default.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_native_rect_for_tests(&mut self, native_rect: (u16, u16)) {
        self.native_rect = native_rect;
    }

    /// Store the native `MapRect` the caller loaded with, then allocate the
    /// class stores from it. Used where no overlay grid exists yet, so that a
    /// later snapshot restore still rebuilds from the `[Map] Size` rect.
    pub fn reset_native_tiberium_classes_for_rect(
        &mut self,
        native_rect: (u16, u16),
        type_count: usize,
        current_frame: u32,
    ) {
        self.native_rect = native_rect;
        self.reset_native_tiberium_classes(type_count, current_frame);
    }

    /// Allocate native per-type tiberium state with due timers and stores
    /// sized from the current native rect.
    pub fn reset_native_tiberium_classes(&mut self, type_count: usize, current_frame: u32) {
        let capacity = native_tiberium_queue_capacity(self.native_rect);
        self.native_tiberium.classes = (0..type_count)
            .map(|_| NativeTiberiumClassState::new_due(current_frame, capacity))
            .collect();
    }

    /// Set a cell's spread flag byte (`TiberiumClass+0xF8`) without queueing it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mark_native_spread_bitmap_for_tests(
        &mut self,
        type_index: usize,
        cell: (u16, u16),
    ) {
        self.native_tiberium.classes[type_index]
            .spread_bitmap
            .insert(cell);
    }

    /// Native per-type tiberium queue/timer shell.
    pub fn native_tiberium_state(&self) -> &NativeTiberiumState {
        &self.native_tiberium
    }

    /// `TiberiumClass::AddToGrowthQueue7235A0`: explicit receiver class,
    /// no overlay/type gate or dedupe, density-gated, one RNG on insert.
    /// The receiver survives Overlay construction refusal (tibtre.json).
    pub fn add_native_growth_queue_cell(
        &mut self,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        growth_enabled: bool,
        type_id: TiberiumTypeId,
        rx: u16,
        ry: u16,
        native_frame: u32,
        rng: &mut SimRng,
    ) -> Result<Option<NativeTiberiumQueueEntry>, TiberiumImageError> {
        let cell = overlay_grid.cell(rx, ry);
        // 7235C1..7235E2: density admission precedes the signed ARRAY-counter
        // check, distinct from the processor's heap-count check. Rebuild does
        // not repeat admission; the original request can duplicate a seed.
        // Original execution/goldens: tools/spatial_oracle/ore_queue.{json,md}.
        if cell.overlay_data >= GROWTH_QUEUE_DENSITY_LIMIT {
            return Ok(None);
        }
        let Some(class) = self.native_tiberium.classes.get(type_id.0 as usize) else {
            return Ok(None);
        };
        if class.growth.array_len() as i64
            > i64::from(native_tiberium_queue_capacity(self.native_rect)) - 10
        {
            let cells = native_rebuild_cells(self.native_rect, overlay_grid);
            self.rebuild_growth_queue_for_type(
                type_id,
                overlay_grid,
                overlay_registry,
                tiberium_types,
                resolved_terrain,
                growth_enabled,
                &cells,
            )?;
        }
        let Some(class) = self.native_tiberium.classes.get_mut(type_id.0 as usize) else {
            return Ok(None);
        };
        let entry = NativeTiberiumQueueEntry {
            rx,
            ry,
            priority_bits: growth_queue_priority(native_frame, rng.next_u32()).to_bits(),
        };
        class.growth.push(entry);
        class.growth_bitmap.insert((rx, ry));
        Ok(Some(entry))
    }

    /// `AddToSpreadQueue @ 0x00722AF0` with an explicit receiver (`this`):
    /// `store_type` names the store and flag plane that take the cell, while
    /// `CanSpreadTiberium @ 0x00483690` admits the cell on its OWN class.
    /// `Reduce_Tiberium @ 0x00480A80` calls the REMOVED class's
    /// `AddToSpreadQueue` on every in-bounds neighbour, so a store may hold a
    /// cell of another class (a harvested gem queues its ore neighbours).
    pub fn add_native_spread_queue_cell(
        &mut self,
        store_type: TiberiumTypeId,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<NativeCellObjectView<'_>>,
        rx: u16,
        ry: u16,
        native_frame: u32,
        spread_enabled: bool,
        rng: &mut SimRng,
    ) -> Result<Option<NativeTiberiumQueueEntry>, TiberiumImageError> {
        if can_spread_tiberium(
            overlay_grid,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            cell_has_native_object(source_object_cells, live_objects, (rx, ry)),
            rx,
            ry,
            spread_enabled,
        )?
        .is_none()
        {
            return Ok(None);
        }
        let Some(class) = self.native_tiberium.classes.get(store_type.0 as usize) else {
            return Ok(None);
        };
        if class.spread_bitmap.contains(&(rx, ry)) {
            return Ok(None);
        }
        // 722B12..722B43: both admission and receiver bitmap precede the
        // signed ARRAY-counter >= capacity-20 check. No post-rebuild dedupe:
        // a newly seeded cell is appended again, with exactly one RNG draw.
        // Original execution/goldens: tools/spatial_oracle/ore_queue.{json,md}.
        if class.spread.array_len() as i64
            >= i64::from(native_tiberium_queue_capacity(self.native_rect)) - 0x14
        {
            let cells = native_rebuild_cells(self.native_rect, overlay_grid);
            let occupied_cells = native_occupied_cells(source_object_cells, live_objects);
            self.rebuild_spread_queue_for_type(
                store_type,
                overlay_grid,
                overlay_registry,
                tiberium_types,
                resolved_terrain,
                &occupied_cells,
                spread_enabled,
                &cells,
            )?;
        }
        let class = &mut self.native_tiberium.classes[store_type.0 as usize];
        let entry = NativeTiberiumQueueEntry {
            rx,
            ry,
            priority_bits: growth_queue_priority(native_frame, rng.next_u32()).to_bits(),
        };
        class.spread.push(entry);
        class.spread_bitmap.insert((rx, ry));
        Ok(Some(entry))
    }

    /// Rebuild native growth then spread queues from the current cells.
    ///
    /// gamemd-derived: `TiberiumClass::InitGrowthQueues_All @ 0x00722D00`
    /// then `InitSpreadQueues_All @ 0x00722240` (authored `Full_Init` between
    /// the Terrain and Techno sections, the generator tail before
    /// `InitCellAttributes(1)`, and `Load_Game_From_File`), each freeing and
    /// re-sizing every TiberiumClass's store from the `MapRect` and calling
    /// that type's `RebuildGrowthQueue @ 0x007233A0` / `RebuildSpreadQueue @
    /// 0x007228B0`, which walk every real cell in `CellIterator` order.
    /// `occupied_cells` is the set of cells whose `CellClass+0xE4 FirstObject`
    /// is non-null (terrain objects and every ground-list Techno).
    ///
    /// The per-class `InitSpreadQueue @ 0x00722770`, `InitGrowthQueue @
    /// 0x00723260`, `FreeSpreadQueue @ 0x00722A20` and `FreeGrowthQueue @
    /// 0x00723510` are out-of-line copies of the bodies the `_All` loops
    /// inline (identical per item). Nothing reaches them: Ghidra has no
    /// reference to any of the four and the image holds no pointer to them,
    /// so they have no port.
    pub fn rebuild_native_tiberium_queues_from_overlays(
        &mut self,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        occupied_cells: &BTreeSet<(u16, u16)>,
        basic_growth_enabled: bool,
        tiberium_spreads_enabled: bool,
        current_frame: u32,
        native_rect: (u16, u16),
    ) -> Result<NativeTiberiumRebuildStats, TiberiumImageError> {
        self.native_rect = native_rect;
        self.reset_native_tiberium_classes(tiberium_types.len(), current_frame);
        let cells = native_rebuild_cells(native_rect, overlay_grid);
        let mut stats = NativeTiberiumRebuildStats::default();
        for ty in tiberium_types.types() {
            stats.growth_entries += self.rebuild_growth_queue_for_type(
                ty.id,
                overlay_grid,
                overlay_registry,
                tiberium_types,
                resolved_terrain,
                basic_growth_enabled,
                &cells,
            )?;
        }
        for ty in tiberium_types.types() {
            stats.spread_entries += self.rebuild_spread_queue_for_type(
                ty.id,
                overlay_grid,
                overlay_registry,
                tiberium_types,
                resolved_terrain,
                occupied_cells,
                tiberium_spreads_enabled,
                &cells,
            )?;
        }
        Ok(stats)
    }

    /// `TiberiumClass::RebuildGrowthQueue @ 0x007233A0`: reset this type's
    /// growth store, then push every real cell of this type that
    /// `CellClass::CanGrowTiberium @ 0x00483620` admits, priority 0, in
    /// `CellIterator` order.
    fn rebuild_growth_queue_for_type(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        growth_enabled: bool,
        cells: &[(u16, u16)],
    ) -> Result<usize, TiberiumImageError> {
        let capacity = native_tiberium_queue_capacity(self.native_rect);
        let Some(ty) = tiberium_types.get(type_id) else {
            return Ok(0);
        };
        let Some(class) = self.native_tiberium.classes.get_mut(type_id.0 as usize) else {
            return Ok(0);
        };
        class.growth.reset_for_rebuild(capacity);
        class.growth_bitmap.clear();
        let mut seeded = 0;
        for &(rx, ry) in cells {
            if current_tiberium_type(overlay_grid, overlay_registry, tiberium_types, rx, ry)?
                != Some(type_id)
                || !native_can_grow_tiberium(
                    ty,
                    overlay_grid.cell(rx, ry).overlay_data,
                    resolved_terrain,
                    (rx, ry),
                    growth_enabled,
                )
            {
                continue;
            }
            class.growth.push(NativeTiberiumQueueEntry {
                rx,
                ry,
                priority_bits: 0.0f32.to_bits(),
            });
            class.growth_bitmap.insert((rx, ry));
            seeded += 1;
        }
        Ok(seeded)
    }

    /// `TiberiumClass::RebuildSpreadQueue @ 0x007228B0`: the spread twin,
    /// admitting through `CellClass::CanSpreadTiberium @ 0x00483690`.
    fn rebuild_spread_queue_for_type(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        occupied_cells: &BTreeSet<(u16, u16)>,
        spread_enabled: bool,
        cells: &[(u16, u16)],
    ) -> Result<usize, TiberiumImageError> {
        let capacity = native_tiberium_queue_capacity(self.native_rect);
        if tiberium_types.get(type_id).is_none() {
            return Ok(0);
        }
        if self
            .native_tiberium
            .classes
            .get(type_id.0 as usize)
            .is_none()
        {
            return Ok(0);
        }
        {
            let class = &mut self.native_tiberium.classes[type_id.0 as usize];
            class.spread.reset_for_rebuild(capacity);
            class.spread_bitmap.clear();
        }
        let mut seeded = 0;
        for &(rx, ry) in cells {
            // `RebuildSpreadQueue` alone tests `GetTiberiumType == class`
            // before `CanSpreadTiberium`.
            if current_tiberium_type(overlay_grid, overlay_registry, tiberium_types, rx, ry)?
                != Some(type_id)
            {
                continue;
            }
            if can_spread_tiberium(
                overlay_grid,
                overlay_registry,
                tiberium_types,
                resolved_terrain,
                occupied_cells.contains(&(rx, ry)),
                rx,
                ry,
                spread_enabled,
            )?
            .is_none()
            {
                continue;
            }
            let class = &mut self.native_tiberium.classes[type_id.0 as usize];
            class.spread.push(NativeTiberiumQueueEntry {
                rx,
                ry,
                priority_bits: 0.0f32.to_bits(),
            });
            class.spread_bitmap.insert((rx, ry));
            seeded += 1;
        }
        Ok(seeded)
    }

    /// Native `ClearSpreadBitmaps_AllTypes` for one removed cell. Heap entries
    /// intentionally remain stale and are rejected when popped.
    pub fn clear_native_spread_bitmap_cell(&mut self, rx: u16, ry: u16) {
        for class in &mut self.native_tiberium.classes {
            class.spread_bitmap.remove(&(rx, ry));
        }
    }

    /// Native `Reduce_Tiberium @ 0x00480A80` full-removal spread reseed.
    ///
    /// After the caller clears the removed cell's spread bitmap bit for every
    /// tiberium class (`ClearSpreadBitmaps_AllTypes @ 0x00722AB0`), calls the
    /// REMOVED class's `AddToSpreadQueue` for each in-bounds neighbour, which
    /// admits the neighbour on its own class. Existing heap entries are
    /// intentionally left stale.
    pub fn reseed_native_spread_neighbors_after_reduction(
        &mut self,
        removed_type: TiberiumTypeId,
        overlay_grid: &OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<NativeCellObjectView<'_>>,
        removed_cell: (u16, u16),
        native_frame: u32,
        spread_enabled: bool,
        rng: &mut SimRng,
    ) -> Result<usize, TiberiumImageError> {
        let map_height = self.effective_map_height();
        // `Reduce_Tiberium @ 0x00480A80` offers each direction to
        // `Cell_in_bounds_check @ 0x00568300`, the MapRect diamond, not a
        // rectangle. The storage bounds stay because Rust indexes a
        // rectangular grid; a zero rect means no rebuild has supplied the
        // MapRect yet (headless fixtures only), where the storage extent is
        // the only bound available.
        let shape = (self.native_rect != (0, 0)).then(|| {
            NativeOverlayMapShape::new(i32::from(self.native_rect.0), i32::from(self.native_rect.1))
        });
        let mut inserted = 0usize;
        for &(dx, dy) in &ADJACENT_OFFSETS {
            let nx = removed_cell.0 as i32 + dx;
            let ny = removed_cell.1 as i32 + dy;
            if nx < 0 || ny < 0 || nx >= self.map_width as i32 || ny >= map_height as i32 {
                continue;
            }
            if let (Some(shape), Ok(sx), Ok(sy)) = (shape, i16::try_from(nx), i16::try_from(ny))
                && !shape.admits(sx, sy)
            {
                continue;
            }
            let neighbor = (nx as u16, ny as u16);
            if self
                .add_native_spread_queue_cell(
                    removed_type,
                    overlay_grid,
                    overlay_registry,
                    tiberium_types,
                    resolved_terrain,
                    source_object_cells,
                    live_objects,
                    neighbor.0,
                    neighbor.1,
                    native_frame,
                    spread_enabled,
                    rng,
                )?
                .is_some()
            {
                inserted += 1;
            }
        }
        Ok(inserted)
    }

    fn effective_map_height(&self) -> u16 {
        if self.map_height != 0 || self.map_width == 0 {
            return self.map_height;
        }
        (self.total_cells / self.map_width as usize) as u16
    }

    /// Hash persistent ore-growth scheduler state for replay/desync checks.
    /// `retired_scanner_fold` reproduces the pre-174 stream for a sim whose
    /// node-era scan never advanced and whose node-era queues were never
    /// written, which is what the pinned fixtures held: the scanner's cursor,
    /// two candidate lists and two sample counters sat here as zero/empty, and
    /// its three queue folds were unframed loops over empty stores.
    pub fn hash_state(&self, hasher: &mut impl Hasher, retired_scanner_fold: bool) {
        if retired_scanner_fold {
            0usize.hash(hasher);
        }
        self.total_cells.hash(hasher);
        self.map_width.hash(hasher);
        self.effective_map_height().hash(hasher);
        if retired_scanner_fold {
            let no_candidates: Vec<(u16, u16)> = Vec::new();
            no_candidates.hash(hasher);
            no_candidates.hash(hasher);
            0usize.hash(hasher);
            0usize.hash(hasher);
        }
        self.native_rect.hash(hasher);
        self.native_tiberium.classes.len().hash(hasher);
        for class in &self.native_tiberium.classes {
            class.growth_timer.start_frame().hash(hasher);
            class.growth_timer.duration().hash(hasher);
            class.spread_timer.start_frame().hash(hasher);
            class.spread_timer.duration().hash(hasher);
            class.growth.hash_into(hasher);
            class.spread.hash_into(hasher);
            class.growth_bitmap.hash(hasher);
            class.spread_bitmap.hash(hasher);
        }
    }
}

/// Real cells of the native `MapRect` in `CellIterator_Init/Next @
/// 0x00578350/0x00578290` order, restricted to the rectangular overlay
/// storage.
fn native_rebuild_cells(native_rect: (u16, u16), overlay_grid: &OverlayGrid) -> Vec<(u16, u16)> {
    NativeOverlayMapShape::new(i32::from(native_rect.0), i32::from(native_rect.1))
        .recalc_cells()
        .into_iter()
        .filter_map(|(x, y)| {
            let (rx, ry) = (u16::try_from(x).ok()?, u16::try_from(y).ok()?);
            (rx < overlay_grid.width() && ry < overlay_grid.height()).then_some((rx, ry))
        })
        .collect()
}

/// `CellClass+0xE4 FirstObject != 0` for one cell: a terrain object or any
/// ground-list Techno stands there.
pub(crate) fn cell_has_native_object(
    source_object_cells: &BTreeSet<(u16, u16)>,
    live_objects: Option<NativeCellObjectView<'_>>,
    cell: (u16, u16),
) -> bool {
    source_object_cells.contains(&cell)
        || live_objects.is_some_and(|objects| objects.ground_object_present(cell))
}

/// The complete `FirstObject != 0` cell set for a rebuild.
fn native_occupied_cells(
    source_object_cells: &BTreeSet<(u16, u16)>,
    live_objects: Option<NativeCellObjectView<'_>>,
) -> BTreeSet<(u16, u16)> {
    let mut cells = source_object_cells.clone();
    if let Some(objects) = live_objects {
        cells.extend(objects.occupied_ground_cells());
    }
    cells
}

/// `CellClass::CanGrowTiberium @ 0x00483620` after the type match: the
/// scenario growth flag (`+0x34A6`), flat slope (`+0x11C == 0`),
/// `OverlayData < MaxDensity - 1`, and `GrowthPercentage >= 1e-05`.
fn native_can_grow_tiberium(
    ty: &crate::rules::tiberium_type::TiberiumType,
    overlay_data: u8,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
    growth_enabled: bool,
) -> bool {
    growth_enabled
        && cell_is_flat(resolved_terrain, cell.0, cell.1)
        && i32::from(overlay_data) < ty.image().density_levels().wrapping_sub(1)
        && native_percentage_admits(ty.growth_percentage_bits)
}

fn cell_is_flat(resolved_terrain: Option<&ResolvedTerrainGrid>, rx: u16, ry: u16) -> bool {
    resolved_terrain
        .and_then(|grid| grid.cell(rx, ry))
        .is_none_or(|cell| cell.slope_type == 0)
}

fn priority_f32(entry: &NativeTiberiumQueueEntry) -> f32 {
    f32::from_bits(entry.priority_bits)
}

/// Processor attempts/budget: `CDQ; XOR; SUB` (signed `abs`, which keeps
/// `0x80000000` as `i32::MIN`), `CDQ; IDIV modulus` (signed remainder), `+1`
/// (`0x00722F7A..0x00722F8C`, `0x007224BE..0x007224D0`). The result is at
/// most zero only for the one word `0x80000000`; the caller then returns after
/// its first pop (`0x00722FEA JLE`).
fn signed_abs_mod_plus_one(raw: u32, modulus: u32) -> i32 {
    debug_assert!(modulus > 0);
    let signed = raw as i32;
    signed
        .wrapping_abs()
        .wrapping_rem(modulus as i32)
        .wrapping_add(1)
}

/// `GrowthProcessor` reinsert priority (`0x0072303F..0x00723064`):
/// `abs(raw % 50) + frame` as a float, versus `AddToGrowthQueue`'s
/// `abs(raw) % 50 + frame`; the two differ only for the word `0x80000000`.
fn processor_reinsert_priority(native_frame: u32, raw: u32) -> f32 {
    let remainder = (raw as i32).wrapping_rem(GROWTH_QUEUE_PRIORITY_WINDOW as i32);
    queue_priority_float((native_frame as i32).wrapping_add(remainder.wrapping_abs()))
}

fn current_tiberium_type(
    overlay_grid: &OverlayGrid,
    overlay_registry: &OverlayTypeRegistry,
    tiberium_types: &TiberiumTypeRegistry,
    rx: u16,
    ry: u16,
) -> Result<Option<TiberiumTypeId>, TiberiumImageError> {
    let Some(overlay_id) = overlay_grid.cell(rx, ry).overlay_id else {
        return Ok(None);
    };
    overlay_registry.tiberium_type_for_overlay(tiberium_types, overlay_id)
}

/// Count admitted neighbors without RNG, retaining every native map lookup's
/// shared-dummy side effect before the source's own spread admission.
fn count_native_spread_targets(
    overlay_grid: &OverlayGrid,
    source_object_cells: &BTreeSet<(u16, u16)>,
    new_cell_admission: Option<NewTiberiumAdmission<'_>>,
    rx: u16,
    ry: u16,
) -> u8 {
    let mut count = 0u8;
    for &(dx, dy) in &ADJACENT_OFFSETS {
        let target = (
            (rx as i16).wrapping_add(dx as i16) as u16,
            (ry as i16).wrapping_add(dy as i16) as u16,
        );
        if new_cell_admission.is_some_and(|admission| {
            admit_new_tiberium_target(overlay_grid, source_object_cells, admission, target)
                .is_some()
        }) {
            count = count.saturating_add(1);
        }
    }
    count
}

/// Native-shaped AddToGrowthQueue priority from one raw RNG word.
/// `AddToGrowthQueue @ 0x007235F9..0x00723612` / `AddToSpreadQueue @
/// 0x00722B5B..0x00722B74`: `abs(raw) % 50 + frame` in signed 32-bit
/// arithmetic, stored as a float. `abs(0x80000000)` stays `i32::MIN`, whose
/// remainder is `-48`.
fn growth_queue_priority(native_frame: u32, raw: u32) -> f32 {
    queue_priority_float((native_frame as i32).wrapping_add(growth_queue_priority_delay(raw)))
}

/// The enqueue and growth-reinsert `FILD/FSTP` stores use process RC_CHOP.
/// Rust's nearest-rounded `as f32` changes heap ordering beyond 2^24 frames.
/// Native boundary execution: tools/spatial_oracle/ore_queue.{json,md}.
fn queue_priority_float(value: i32) -> f32 {
    f32::from_bits(
        X87Chop53::store_f32(X87Chop53::load_i32(value))
            .expect("signed dword priorities fit finite f32")
            .bits(),
    )
}

fn growth_queue_priority_delay(raw: u32) -> i32 {
    (raw as i32)
        .wrapping_abs()
        .wrapping_rem(GROWTH_QUEUE_PRIORITY_WINDOW as i32)
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_native_growth_driver(
        &mut self,
        rules: &RuleSet,
        overlay_registry: &OverlayTypeRegistry,
    ) -> Result<NativeGrowthProcessStats, RuntimeOverlayError> {
        tick_native_growth_driver(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.load_objects,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.projectiles,
            &mut self.waves,
            &self.houses,
            &mut self.map,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            overlay_registry,
        )
    }
}

/// The growth and spread drivers take the owners they use and hand a
/// placement ([`crate::sim::tiberium::place_tiberium`], whose Mark runs its
/// synchronous callbacks) the ones it uses, the growth state among them.
/// Queue storage and pure rebuild logic remain private to OreGrowthState in
/// this module.
pub(crate) fn tick_native_growth_driver(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &crate::sim::ore_growth::OreGrowthConfig,
    ore_growth_state: &mut crate::sim::ore_growth::OreGrowthState,
    session: &crate::sim::scenario_session::ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut crate::sim::dirty_cells::DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
) -> Result<NativeGrowthProcessStats, RuntimeOverlayError> {
    let tiberium_types = &rules.tiberium_types;
    let current_frame = session.binary_frame();
    let growth_enabled = ore_growth_config.grows();
    let tiberium_grows_flag = ore_growth_config.tiberium_grows_flag();

    // `0x00722C48`: `ScenarioClass+0x34A6` gates the whole driver.
    if !growth_enabled {
        return Ok(NativeGrowthProcessStats::default());
    }
    let due_ids: Vec<TiberiumTypeId> = ore_growth_state
        .native_tiberium
        .classes
        .iter()
        .enumerate()
        .filter_map(|(idx, class)| {
            class
                .growth_timer
                .expired(current_frame as i32)
                .then(|| u8::try_from(idx).ok().map(TiberiumTypeId))
                .flatten()
        })
        .collect();
    let mut stats = NativeGrowthProcessStats::default();
    for type_id in due_ids {
        stats.add(process_native_growth_for_type_with_placement(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            rng,
            native_unique_ids_slot,
            load_objects,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            type_id,
            rules,
            overlay_registry,
        )?);
        if let (Some(class), Some(ty)) = (
            ore_growth_state
                .native_tiberium
                .classes
                .get_mut(type_id.0 as usize),
            tiberium_types.get(type_id),
        ) {
            // `0x00722C9E..0x00722CE3`: see `native_growth_timer_reload`.
            class.growth_timer = CdTimer::started(
                current_frame as i32,
                native_growth_timer_reload(ty.growth, tiberium_grows_flag),
            );
        }
    }
    Ok(stats)
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_native_growth_for_type_with_placement(
        &mut self,
        type_id: TiberiumTypeId,
        rules: &RuleSet,
        overlay_registry: &OverlayTypeRegistry,
    ) -> Result<NativeGrowthProcessStats, RuntimeOverlayError> {
        process_native_growth_for_type_with_placement(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.load_objects,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.projectiles,
            &mut self.waves,
            &self.houses,
            &mut self.map,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            type_id,
            rules,
            overlay_registry,
        )
    }
}

pub(crate) fn process_native_growth_for_type_with_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &crate::sim::ore_growth::OreGrowthConfig,
    ore_growth_state: &mut crate::sim::ore_growth::OreGrowthState,
    session: &crate::sim::scenario_session::ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut crate::sim::dirty_cells::DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    type_id: TiberiumTypeId,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
) -> Result<NativeGrowthProcessStats, RuntimeOverlayError> {
    let tiberium_types = &rules.tiberium_types;
    let current_frame = session.binary_frame();
    let growth_enabled = ore_growth_config.grows();
    let spread_enabled = ore_growth_config.spreads();

    let Some(ty) = tiberium_types.get(type_id) else {
        return Ok(NativeGrowthProcessStats::default());
    };
    let class_idx = type_id.0 as usize;
    let Some(class) = ore_growth_state.native_tiberium.classes.get(class_idx) else {
        return Ok(NativeGrowthProcessStats::default());
    };
    // `GrowthProcessor @ 0x00722F00` entry gate (`0x00722F09..0x00722F36`):
    // no heap, empty heap, or `GrowthPercentage <= 1e-05` returns.
    if class.growth.is_empty() || !native_percentage_drives(ty.growth_percentage_bits) {
        return Ok(NativeGrowthProcessStats::default());
    }

    let batch = native_processor_batch(
        class.growth.len(),
        ty.growth_percentage_bits,
        GROWTH_BATCH_MIN,
        GROWTH_BATCH_MAX,
    );
    let actual_attempts = signed_abs_mod_plus_one(rng.next_u32(), batch);
    let mut stats = NativeGrowthProcessStats {
        processor_calls: 1,
        attempt_rng_draws: 1,
        requested_attempts: actual_attempts.max(0) as u32,
        ..NativeGrowthProcessStats::default()
    };
    // `0x00722F85..0x00722F9C`: `heap count > capacity - 2 * attempts`
    // rebuilds this type's growth queue before the first pop.
    {
        let class = &ore_growth_state.native_tiberium.classes[class_idx];
        let heap_count = class.growth.len() as i64;
        let threshold = i64::from(class.growth.capacity())
            - GROWTH_PROCESSOR_REBUILD_BATCH_FACTOR * i64::from(actual_attempts);
        if threshold < heap_count {
            let cells = native_rebuild_cells(
                ore_growth_state.native_rect,
                map.overlay_grid
                    .as_ref()
                    .expect("ore driver has a live grid"),
            );
            ore_growth_state.rebuild_growth_queue_for_type(
                type_id,
                map.overlay_grid
                    .as_ref()
                    .expect("ore driver has a live grid"),
                overlay_registry,
                tiberium_types,
                map.resolved_terrain.as_ref(),
                growth_enabled,
                &cells,
            )?;
        }
    }

    // `0x00722F9C..0x00722FEA`: the first root is popped before the
    // attempts test, so a non-positive attempts word (`0x80000000` only)
    // drops one entry and returns.
    let mut pending = ore_growth_state.native_tiberium.classes[class_idx]
        .growth
        .pop_root();
    if pending.is_some() {
        stats.popped_entries += 1;
    }
    if actual_attempts < 1 {
        return Ok(stats);
    }
    let mut processed: i32 = 0;
    while let Some(entry) = pending.take() {
        let current_type = current_tiberium_type(
            map.overlay_grid
                .as_ref()
                .expect("ore driver has a live grid"),
            overlay_registry,
            tiberium_types,
            entry.rx,
            entry.ry,
        )?;
        if current_type == Some(type_id) {
            let spread_was_queued = ore_growth_state.native_tiberium.classes[class_idx]
                .spread_bitmap
                .contains(&(entry.rx, entry.ry));
            let placed = place_tiberium(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                debug_tools,
                rng,
                native_unique_ids_slot,
                load_objects,
                lifecycle_test_events,
                sounds,
                lighting_sources,
                projectiles,
                waves,
                houses,
                map,
                dirty_cells,
                alpha_shapes,
                rules,
                overlay_registry,
                (entry.rx, entry.ry),
                type_id,
                1,
            )?
            .is_some();
            if placed {
                stats.grown_entries += 1;
                stats.spread_feed_calls += 1;
                if !spread_was_queued
                    && ore_growth_state.native_tiberium.classes[class_idx]
                        .spread_bitmap
                        .contains(&(entry.rx, entry.ry))
                {
                    stats.spread_enqueued_entries += 1;
                }
            }

            // `0x00723030..0x007230D8`: the literal `< 0x0B` reinsert
            // test, one Scenario draw for the new priority
            // (`abs(raw % 50)`), heap insert, flag set, then
            // `AddToSpreadQueue` (a no-op when the `PlaceTiberium` feed
            // already set the spread flag).
            let post_data = map
                .overlay_grid
                .as_ref()
                .expect("ore driver has a live grid")
                .cell(entry.rx, entry.ry)
                .overlay_data;
            if post_data < GROWTH_QUEUE_DENSITY_LIMIT {
                let replacement = NativeTiberiumQueueEntry {
                    rx: entry.rx,
                    ry: entry.ry,
                    priority_bits: processor_reinsert_priority(current_frame, rng.next_u32())
                        .to_bits(),
                };
                let class = &mut ore_growth_state.native_tiberium.classes[class_idx];
                class.growth.push(replacement);
                class.growth_bitmap.insert((entry.rx, entry.ry));
                stats.reinserted_entries += 1;
                ore_growth_state.add_native_spread_queue_cell(
                    type_id,
                    map.overlay_grid
                        .as_ref()
                        .expect("ore driver has a live grid"),
                    overlay_registry,
                    tiberium_types,
                    map.resolved_terrain.as_ref(),
                    terrain_objects.spawning_cells(),
                    Some(NativeCellObjectView::new(
                        &substrate.occupancy,
                        terrain_objects.cell_index(),
                    )),
                    entry.rx,
                    entry.ry,
                    current_frame,
                    spread_enabled,
                    &mut *rng,
                )?;
            } else {
                ore_growth_state.native_tiberium.classes[class_idx]
                    .growth_bitmap
                    .remove(&(entry.rx, entry.ry));
                stats.full_clears += 1;
            }
        } else {
            // A type mismatch drops the entry without touching the flag.
            stats.stale_entries += 1;
        }
        // `0x0072312B..0x0072313E`: every popped entry counts as one
        // attempt; the next root is popped only while attempts remain.
        processed += 1;
        if actual_attempts <= processed {
            break;
        }
        pending = ore_growth_state.native_tiberium.classes[class_idx]
            .growth
            .pop_root();
        if pending.is_some() {
            stats.popped_entries += 1;
        }
    }

    Ok(stats)
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_native_spread_driver(
        &mut self,
        rules: &RuleSet,
        overlay_registry: &OverlayTypeRegistry,
    ) -> Result<NativeSpreadProcessStats, RuntimeOverlayError> {
        tick_native_spread_driver(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.load_objects,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.projectiles,
            &mut self.waves,
            &self.houses,
            &mut self.map,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            overlay_registry,
        )
    }
}

pub(crate) fn tick_native_spread_driver(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &crate::sim::ore_growth::OreGrowthConfig,
    ore_growth_state: &mut crate::sim::ore_growth::OreGrowthState,
    session: &crate::sim::scenario_session::ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut crate::sim::dirty_cells::DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
) -> Result<NativeSpreadProcessStats, RuntimeOverlayError> {
    let tiberium_types = &rules.tiberium_types;
    let current_frame = session.binary_frame();
    let growth_enabled = ore_growth_config.grows();

    // `SpreadDriver_AllTypes @ 0x007221B0` tests only Basic growth
    // (`0x007221B8`, Scenario+0x34A6). The spread bit gates sources inside
    // the processor; due queues still consume budget RNG and reload while
    // it is off. Executed histories: tools/spatial_oracle/ore_queue.md.
    if !growth_enabled {
        return Ok(NativeSpreadProcessStats::default());
    }
    let due_ids: Vec<TiberiumTypeId> = ore_growth_state
        .native_tiberium
        .classes
        .iter()
        .enumerate()
        .filter_map(|(idx, class)| {
            class
                .spread_timer
                .expired(current_frame as i32)
                .then(|| u8::try_from(idx).ok().map(TiberiumTypeId))
                .flatten()
        })
        .collect();
    let mut stats = NativeSpreadProcessStats::default();
    for type_id in due_ids {
        stats.add(process_native_spread_for_type_with_placement(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            rng,
            native_unique_ids_slot,
            load_objects,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            type_id,
            rules,
            overlay_registry,
        )?);
        if let (Some(class), Some(ty)) = (
            ore_growth_state
                .native_tiberium
                .classes
                .get_mut(type_id.0 as usize),
            tiberium_types.get(type_id),
        ) {
            // `SpreadDriver_AllTypes @ 0x00722205..0x00722227`: the raw
            // `Spread=` int (`TiberiumClass+0x9C`) reloads the timer; no
            // multiplier and no flag test on this driver.
            class.spread_timer = CdTimer::started(current_frame as i32, ty.spread);
        }
    }
    Ok(stats)
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_native_spread_for_type_with_placement(
        &mut self,
        type_id: TiberiumTypeId,
        rules: &RuleSet,
        overlay_registry: &OverlayTypeRegistry,
    ) -> Result<NativeSpreadProcessStats, RuntimeOverlayError> {
        process_native_spread_for_type_with_placement(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.load_objects,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.projectiles,
            &mut self.waves,
            &self.houses,
            &mut self.map,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            type_id,
            rules,
            overlay_registry,
        )
    }
}

pub(crate) fn process_native_spread_for_type_with_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &crate::sim::ore_growth::OreGrowthConfig,
    ore_growth_state: &mut crate::sim::ore_growth::OreGrowthState,
    session: &crate::sim::scenario_session::ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    load_objects: &mut LoadObjectLifecycle,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut crate::sim::dirty_cells::DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    type_id: TiberiumTypeId,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
) -> Result<NativeSpreadProcessStats, RuntimeOverlayError> {
    let tiberium_types = &rules.tiberium_types;
    let spread_enabled = ore_growth_config.spreads();

    let Some(ty) = tiberium_types.get(type_id) else {
        return Ok(NativeSpreadProcessStats::default());
    };
    let class_idx = type_id.0 as usize;
    if ore_growth_state
        .native_tiberium
        .classes
        .get(class_idx)
        .is_none()
    {
        return Ok(NativeSpreadProcessStats::default());
    };
    // `SpreadProcessor @ 0x00722440` entry gate: empty heap or
    // `SpreadPercentage <= 1e-05` returns.
    if ore_growth_state.native_tiberium.classes[class_idx]
        .spread
        .is_empty()
        || !native_percentage_drives(ty.spread_percentage_bits)
    {
        return Ok(NativeSpreadProcessStats::default());
    }

    let batch = native_processor_batch(
        ore_growth_state.native_tiberium.classes[class_idx]
            .spread
            .len(),
        ty.spread_percentage_bits,
        SPREAD_BATCH_MIN,
        SPREAD_BATCH_MAX,
    );
    let budget = signed_abs_mod_plus_one(rng.next_u32(), batch);
    let mut stats = NativeSpreadProcessStats {
        processor_calls: 1,
        budget_rng_draws: 1,
        requested_budget: budget.max(0) as u32,
        ..NativeSpreadProcessStats::default()
    };
    // `0x007224C9..0x007224E3`: `heap count > capacity - 0x14` rebuilds
    // this type's spread queue before the first pop.
    {
        let class = &ore_growth_state.native_tiberium.classes[class_idx];
        let heap_count = class.spread.len() as i64;
        if i64::from(class.spread.capacity()) - SPREAD_PROCESSOR_REBUILD_SLACK < heap_count {
            let cells = native_rebuild_cells(
                ore_growth_state.native_rect,
                map.overlay_grid
                    .as_ref()
                    .expect("ore driver has a live grid"),
            );
            let occupied_cells = native_occupied_cells(
                terrain_objects.spawning_cells(),
                map.resolved_terrain
                    .as_ref()
                    .map(|terrain| {
                        NewTiberiumAdmission::runtime(
                            terrain,
                            TiberiumPlacementObjectContext::new(
                                &substrate.entities,
                                &substrate.occupancy,
                                &substrate.raw_cell_occupation,
                                rules,
                                &*interner,
                                terrain_objects.cell_index(),
                            ),
                        )
                    })
                    .map(|admission| admission.live_objects().object_view()),
            );
            ore_growth_state.rebuild_spread_queue_for_type(
                type_id,
                map.overlay_grid
                    .as_ref()
                    .expect("ore driver has a live grid"),
                overlay_registry,
                tiberium_types,
                map.resolved_terrain.as_ref(),
                &occupied_cells,
                spread_enabled,
                &cells,
            )?;
        }
    }
    // `0x007224E8..0x0072252E`: the first root is popped before the budget
    // test (a non-positive budget word drops it and returns).
    let mut pending = ore_growth_state.native_tiberium.classes[class_idx]
        .spread
        .pop_root();
    if pending.is_some() {
        stats.popped_entries += 1;
    }
    if budget < 1 {
        return Ok(stats);
    }
    let mut processed_sources: i32 = 0;
    while let Some(entry) = pending.take() {
        let valid_targets = count_native_spread_targets(
            map.overlay_grid
                .as_ref()
                .expect("ore driver has a live grid"),
            terrain_objects.spawning_cells(),
            map.resolved_terrain.as_ref().map(|terrain| {
                NewTiberiumAdmission::runtime(
                    terrain,
                    TiberiumPlacementObjectContext::new(
                        &substrate.entities,
                        &substrate.occupancy,
                        &substrate.raw_cell_occupation,
                        rules,
                        &*interner,
                        terrain_objects.cell_index(),
                    ),
                )
            }),
            entry.rx,
            entry.ry,
        );
        if valid_targets == 0 {
            ore_growth_state.native_tiberium.classes[class_idx]
                .spread_bitmap
                .remove(&(entry.rx, entry.ry));
            stats.zero_target_entries += 1;
            stats.bitmap_clears += 1;
            // Zero targets spend no budget; the loop pops the next root.
            pending = ore_growth_state.native_tiberium.classes[class_idx]
                .spread
                .pop_root();
            if pending.is_some() {
                stats.popped_entries += 1;
            }
            continue;
        }

        stats.spread_calls += 1;
        processed_sources += 1;
        // `CellClass::SpreadTiberium @ 0x00483780` spreads the cell's
        // CURRENT TiberiumClass (a stale entry of another class still
        // spreads whatever now sits there; an empty cell fails its own
        // `CanSpreadTiberium` re-check without a draw).
        if spread_tiberium(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            debug_tools,
            rng,
            native_unique_ids_slot,
            load_objects,
            lifecycle_test_events,
            sounds,
            lighting_sources,
            projectiles,
            waves,
            houses,
            map,
            dirty_cells,
            alpha_shapes,
            rules,
            overlay_registry,
            (entry.rx, entry.ry),
            false,
            None,
        )?
        .is_some()
        {
            stats.placed_entries += 1;
        }

        // `0x0072259A..0x00722614`: more than one valid target reinserts
        // the source at priority 0 without an RNG draw.
        if valid_targets > 1 {
            let class = &mut ore_growth_state.native_tiberium.classes[class_idx];
            class.spread.push(NativeTiberiumQueueEntry {
                rx: entry.rx,
                ry: entry.ry,
                priority_bits: 0.0f32.to_bits(),
            });
            class.spread_bitmap.insert((entry.rx, entry.ry));
            stats.reinserted_entries += 1;
        }
        // `0x00722619..0x00722630`: the budget is checked after each
        // processed source; the next root is popped only while it remains.
        if budget <= processed_sources {
            break;
        }
        pending = ore_growth_state.native_tiberium.classes[class_idx]
            .spread
            .pop_root();
        if pending.is_some() {
            stats.popped_entries += 1;
        }
    }

    Ok(stats)
}

// Fixture adapters only; production drivers take the world's owners.
impl OreGrowthState {
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_native_growth_for_type_with_placement(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<TiberiumPlacementObjectContext<'_>>,
        rng: &mut SimRng,
        current_frame: u32,
        growth_enabled: bool,
        spread_enabled: bool,
        dirty_cells: Option<&mut crate::sim::dirty_cells::DirtyCells>,
    ) -> NativeGrowthProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission: resolved_terrain
                .zip(live_objects)
                .map(|(terrain, objects)| NewTiberiumAdmission::runtime(terrain, objects)),
            live_objects: live_objects.map(|objects| objects.object_view()),
            rng,
            binary_frame: current_frame,
            growth_enabled,
            spread_enabled,
            dirty_cells,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                process_native_growth_for_type_with_placement(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.load_objects,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.lighting_sources,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    type_id,
                    rules,
                    registry,
                )
            },
        )
        .expect("valid queue fixture")
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_native_growth_driver(
        &mut self,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<TiberiumPlacementObjectContext<'_>>,
        rng: &mut SimRng,
        current_frame: u32,
        growth_enabled: bool,
        spread_enabled: bool,
        tiberium_grows_flag: bool,
        dirty_cells: Option<&mut crate::sim::dirty_cells::DirtyCells>,
    ) -> NativeGrowthProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission: resolved_terrain
                .zip(live_objects)
                .map(|(terrain, objects)| NewTiberiumAdmission::runtime(terrain, objects)),
            live_objects: live_objects.map(|objects| objects.object_view()),
            rng,
            binary_frame: current_frame,
            growth_enabled,
            spread_enabled,
            dirty_cells,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                sim.ore_growth_config =
                    OreGrowthConfig::for_test(growth_enabled, spread_enabled, tiberium_grows_flag);
                tick_native_growth_driver(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.load_objects,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.lighting_sources,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    registry,
                )
            },
        )
        .expect("valid queue fixture")
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_native_growth_for_type(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        rng: &mut SimRng,
        current_frame: u32,
        spread_enabled: bool,
    ) -> NativeGrowthProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission: None,
            live_objects: None,
            rng,
            binary_frame: current_frame,
            growth_enabled: true,
            spread_enabled,
            dirty_cells: None,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                sim.ore_growth_config = OreGrowthConfig::for_test(true, spread_enabled, false);
                process_native_growth_for_type_with_placement(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.load_objects,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.lighting_sources,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    type_id,
                    rules,
                    registry,
                )
            },
        )
        .expect("valid queue fixture")
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_native_spread_driver(
        &mut self,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        live_objects: Option<TiberiumPlacementObjectContext<'_>>,
        rng: &mut SimRng,
        current_frame: u32,
        growth_enabled: bool,
        spread_enabled: bool,
        dirty_cells: Option<&mut crate::sim::dirty_cells::DirtyCells>,
    ) -> NativeSpreadProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission: resolved_terrain
                .zip(live_objects)
                .map(|(terrain, objects)| NewTiberiumAdmission::runtime(terrain, objects)),
            live_objects: live_objects.map(|objects| objects.object_view()),
            rng,
            binary_frame: current_frame,
            growth_enabled,
            spread_enabled,
            dirty_cells,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                sim.ore_growth_config =
                    OreGrowthConfig::for_test(growth_enabled, spread_enabled, false);
                tick_native_spread_driver(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.load_objects,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.lighting_sources,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    registry,
                )
            },
        )
        .expect("valid queue fixture")
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn process_native_spread_for_type_with_placement(
        &mut self,
        type_id: TiberiumTypeId,
        overlay_grid: &mut OverlayGrid,
        overlay_registry: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        source_object_cells: &BTreeSet<(u16, u16)>,
        new_cell_admission: Option<NewTiberiumAdmission<'_>>,
        rng: &mut SimRng,
        current_frame: u32,
        spread_enabled: bool,
        dirty_cells: Option<&mut crate::sim::dirty_cells::DirtyCells>,
    ) -> NativeSpreadProcessStats {
        let mut context = crate::sim::tiberium::PlaceTiberiumContext {
            overlay_grid,
            ore_growth_state: self,
            overlay_registry,
            tiberium_types,
            resolved_terrain,
            source_object_cells,
            new_cell_admission,
            live_objects: new_cell_admission
                .map(|admission| admission.live_objects().object_view()),
            rng,
            binary_frame: current_frame,
            growth_enabled: true,
            spread_enabled,
            dirty_cells,
        };
        crate::sim::tiberium::test_support::with_placement_fixture(
            &mut context,
            |sim, rules, registry| {
                sim.ore_growth_config = OreGrowthConfig::for_test(true, spread_enabled, false);
                process_native_spread_for_type_with_placement(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &sim.debug_tools,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.load_objects,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.lighting_sources,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    type_id,
                    rules,
                    registry,
                )
            },
        )
        .expect("valid queue fixture")
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    fn make_state(width: u16, height: u16) -> OreGrowthState {
        OreGrowthState::new(width, height)
    }

    #[test]
    fn growth_queue_priority_uses_signed_abs_raw_modulo() {
        assert_eq!(growth_queue_priority_delay(0), 0);
        assert_eq!(growth_queue_priority_delay(0xFFFF_FFFF), 1);
        assert_eq!(growth_queue_priority_delay(51), 1);
        // `abs(0x80000000)` stays `i32::MIN` (`CDQ; XOR; SUB`), whose signed
        // remainder by 50 is -48; the processor's `abs(raw % 50)` form yields
        // +48 for the same word, and both are the native results.
        assert_eq!(growth_queue_priority_delay(0x8000_0000), -48);
        assert_eq!(growth_queue_priority(100, 0x8000_0000), 52.0);
        assert_eq!(processor_reinsert_priority(100, 0x8000_0000), 148.0);
        assert_eq!(processor_reinsert_priority(100, 51), 101.0);
        assert_eq!(signed_abs_mod_plus_one(0x8000_0000, 5), -2);
        assert_eq!(signed_abs_mod_plus_one(0xFFFF_FFFB, 5), 1);
        assert_eq!(signed_abs_mod_plus_one(7, 5), 3);
    }

    #[test]
    fn native_tiberium_shell_hashes_timers_heaps_and_bitmaps() {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::Hasher;

        let mut base = make_state(20, 20);
        base.reset_native_tiberium_classes(1, 10);

        let mut changed = base.clone();
        let class = &mut changed.native_tiberium.classes[0];
        class.growth_timer = CdTimer::started(class.growth_timer.start_frame(), 2200);
        class.growth.push(NativeTiberiumQueueEntry {
            rx: 4,
            ry: 7,
            priority_bits: 0.0f32.to_bits(),
        });
        class.spread_bitmap.insert((5, 8));

        let mut base_hasher = DefaultHasher::new();
        base.hash_state(&mut base_hasher, false);
        let mut changed_hasher = DefaultHasher::new();
        changed.hash_state(&mut changed_hasher, false);

        assert_ne!(base_hasher.finish(), changed_hasher.finish());
    }

    /// `GrowthDriver_AllTypes @ 0x00722C9E..0x00722CE3` under the chop control
    /// word `0x0E7F`: `ftol(2200 * 0.3)` is 659, not 660, because the 53-bit
    /// truncated product sits one ulp below 660; `Growth=10000` gives 2999.
    /// Without flags bit `0x40` the raw `Growth=` reloads.
    #[test]
    fn gsi_09_04_growth_reload_is_chopped_growth_times_point_three_when_flag_set() {
        assert_eq!(native_growth_timer_reload(2200, true), 659);
        assert_eq!(native_growth_timer_reload(10000, true), 2999);
        assert_eq!(native_growth_timer_reload(2200, false), 2200);
        assert_eq!(native_growth_timer_reload(10000, false), 10000);
        assert_eq!(native_growth_timer_reload(0, true), 0);
        assert_eq!(native_growth_timer_reload(1, true), 0);
        // `10 * 0.3` chops one ulp below 3.0, so the truncating `ftol` gives 2.
        assert_eq!(native_growth_timer_reload(10, true), 2);
    }

    fn entry(rx: u16, ry: u16, priority: f32) -> NativeTiberiumQueueEntry {
        NativeTiberiumQueueEntry {
            rx,
            ry,
            priority_bits: priority.to_bits(),
        }
    }

    /// `count + 1 < capacity` guards the heap insert only: the entry still
    /// lands in the array and the counter still advances.
    #[test]
    fn native_queue_over_capacity_insert_appends_to_the_array_only() {
        let mut queue = NativeTiberiumQueue::with_capacity(3);
        assert_eq!(queue.push(entry(1, 1, 0.0)), NativeQueueInsert::Heaped);
        assert_eq!(queue.push(entry(2, 1, 0.0)), NativeQueueInsert::Heaped);
        assert_eq!(queue.push(entry(3, 1, 0.0)), NativeQueueInsert::ArrayOnly);
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.array_len(), 3);
        assert_eq!(
            native_tiberium_queue_capacity((100, 100)),
            20_800,
            "FUN_0042B1F0: (H + 4) * W * 2"
        );
    }

    /// `GrowthProcessor @ 0x00722F3C..0x00722F68`: `FILD count; FMUL [pct];
    /// _ftol` under the 53-bit chop control word. `50 * 0.06` chops to 2
    /// (clamped up to 5) where round-to-nearest would give 3; `150 * 0.06`
    /// chops to 8.
    #[test]
    fn native_processor_batch_chops_the_x87_product() {
        let pct = 0.06f64.to_bits();
        assert_eq!(native_processor_batch(50, pct, 5, 50), 5);
        assert_eq!(native_processor_batch(100, pct, 5, 50), 5);
        assert_eq!(native_processor_batch(150, pct, 5, 50), 8);
        assert_eq!(native_processor_batch(175, pct, 5, 50), 10);
        assert_eq!(native_processor_batch(1000, pct, 5, 50), 50);
        assert_eq!(native_processor_batch(1000, pct, 5, 25), 25);
        assert_eq!(native_processor_batch(0, pct, 5, 50), 5);
    }

    /// The clamp reads EAX only (`0x00722F4B CMP EAX,0x5`): a product past
    /// 2^32 keeps its low dword, and one whose low dword is negative clamps
    /// up to the minimum, where the full 64-bit result would clamp to the max.
    #[test]
    fn native_processor_batch_clamps_the_ftol_low_dword() {
        let low_seven = 4_294_967_303.0f64.to_bits();
        assert_eq!(native_processor_batch(1, low_seven, 5, 50), 7);
        let negative_low = 2_147_483_664.0f64.to_bits();
        assert_eq!(native_processor_batch(1, negative_low, 5, 25), 5);
    }

    /// `CanGrow/CanSpreadTiberium` reject `pct < 1e-05`; the processors
    /// return on `pct <= 1e-05`.
    #[test]
    fn native_percentage_gates_compare_against_the_1e_minus_5_double() {
        let min = 0.00001f64.to_bits();
        assert_eq!(min, NATIVE_PERCENT_MIN_BITS);
        assert!(native_percentage_admits(min));
        assert!(!native_percentage_drives(min));
        assert!(!native_percentage_admits(0.000009f64.to_bits()));
        assert!(!native_percentage_admits(0.0f64.to_bits()));
        assert!(native_percentage_drives(0.00001001f64.to_bits()));
        assert!(native_percentage_drives(0.06f64.to_bits()));
    }
}
