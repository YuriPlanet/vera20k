//! Dense entity storage with deterministic sorted iteration.
//!
//! `EntityStore` holds a contiguous array of `GameEntity` records in
//! ascending `stable_id` order alongside the hot columns, with an id -> slot
//! index for O(1) lookup and per-slot nonzero generations so [`EntitySlot`]
//! references detect reuse, replacement, or compaction. Stable ids are
//! monotonic and never reused, so a new entity normally appends; a removed one
//! leaves an empty slot until the next compaction, which keeps the order.
//! Iteration is always in ascending stable_id order, which lockstep relies on.
//!
//! ## Borrow patterns
//! - Callers outside simulation borrow stored entities through `get` or the
//!   ordered iterators. Store operations maintain the indexes when an entity
//!   enters, leaves, or changes owner.
//! - Within simulation, `store.get_mut(id)` borrows one actor for an update.
//! - Cross-entity reads during mutation: read target first (copy the facts
//!   needed), then get_mut on the other entity
//! - A walk that writes only each visited entity's own fields (and fields
//!   beside the store, such as an output channel): `for_each_entry_mut`,
//!   which needs no id list or lookup by id, and hands an entity out only
//!   through `EntryMut::into_mut` (every hand-out enters the touch logs; see
//!   `touched`)
//! - A sweep from the highest id down whose visits mutate the world:
//!   `descending_ids`, a cursor that copies no ids
//! - Only where neither fits, a copy of the ids: `keys_sorted()`, looping
//!   with `get_mut_if()` so an entity the walk leaves unchanged is not
//!   handed out
//! - [`EntityStore::written_this_pass`] tells which entities were written since
//!   [`EntityStore::begin_pass`].
//!
//! ## Dependency rules
//! - Part of sim/ — stores sim/game_entity; the shared AirTracker query reads
//!   existing Cell geometry and bucket kernels, never app/presentation state.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

mod blocker_changes;
mod chunked_ids;
mod components;
mod ground_motion;
mod hot_status;
mod mut_views;
mod views;

type SlotIndex = crate::sim::paged_index::PagedIndex<EntitySlot>;

pub(crate) use components::EntitySlot;
pub(crate) use ground_motion::{GroundPoseMut, GroundSteps};
use components::HotComponents;
pub use components::HotCore;
pub use components::HotRow;
pub use hot_status::HotStatus;
pub use mut_views::HotMut;
pub(crate) use mut_views::MovementHotMut;
pub use views::{
    AiColumns, ChecksumColumns, CombatColumns, MovementColumns, PresentationColumns,
    PresentationHot,
};

use crate::map::entities::EntityCategory;
use crate::sim::animation::{BodyFrameCounter, UnitDeathCounter, UnitFiringCounter};
use crate::sim::combat::gattling::{GattlingState, TurretAnimCounter};
use crate::sim::combat::rof::RearmTimer;
use crate::sim::combat::world_fire::LastFireFrame;
use crate::sim::combat::{TarCom, TargetKind};
use crate::sim::credit_income::ProduceCash;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::flashing::Flashing;
use crate::sim::game_entity::{GameEntity, GameEntityWire, GameEntityWireRef};
use crate::sim::house_threat::SpatialThreat;
use crate::sim::intern::InternedId;
use crate::sim::movement::FacingClass;
use crate::sim::movement::foot_mark::OccupationEnable;
use crate::sim::stage::StageClass;
use crate::sim::superweapon::airstrike_tint::AirstrikeTintState;
use crate::sim::touch_log::{TouchLogs, Touched};
use crate::sim::world::unit_post::TurretRotationLatch;
use crate::sim::world::{MoveSoundState, MoverFacts, PassiveScan, TurretRotateLatch};
use crate::util::lookup_hash::LookupMap;

pub(crate) use vera20k_sim_world::sim::authority_tokens::{
    AirMembershipAuthority, AnimHolderAuthority, OwnerChangeAuthority, UnreadNamesAuthority,
};

/// Slot bucket shift for parallel Phase 1 steady-foot clock commits.
/// Fixed size independent of worker thread count so execution is deterministic.
pub(crate) const CLOCK_BUCKET_SHIFT: usize = 10;
pub(crate) const CLOCK_BUCKET_SIZE: usize = 1 << CLOCK_BUCKET_SHIFT;

/// Compact per-slot work item for [`EntityStore::apply_parallel_clocks`].
#[derive(Clone, Copy)]
pub(crate) struct ParallelClockEntry {
    pub(crate) slot: EntitySlot,
    pub(crate) logic_idx: u32,
    pub(crate) flags: u8,
}

impl ParallelClockEntry {
    pub(crate) const FLAG_ADVANCE_STAGE: u8 = 1 << 0;
    pub(crate) const FLAG_TARGET_CHECK_COUNTED: u8 = 1 << 1;
}

/// Container for all game entities, keyed by stable_id.
///
/// All iteration methods return entities in ascending stable_id order, which
/// is critical for lockstep multiplayer.
///
/// A House's buildings in native order are its House+0x68 list
/// (`HouseBaseState::buildings`); its per-type counts are its
/// `HouseTracking`.
#[derive(Debug)]
pub struct EntityStore {
    /// Dense parallel columns owned directly by this store.
    cols: Columns,
    /// VERA-only: the id last given to [`Self::focus`] and its slot (`None`:
    /// not stored), so repeated lookups during an object’s turn share a single
    /// index lookup ([`Self::slot`]). `slot_of` is the
    /// source of truth: every function that writes it re-reads the focused
    /// id's slot ([`Self::refocus`]), so a lookup answers the same with or
    /// without it. Never saved or hashed.
    focus: (u64, Option<EntitySlot>),
    /// Lookups by id so far, and those of them the id index answered (test
    /// builds only), for checks of what a turn looks up.
    #[cfg(any(test, feature = "test-support"))]
    lookups: [std::sync::atomic::AtomicU64; 2],
    /// Which entities may have changed since each reader last took its log
    /// ([`Self::take_touched`]). Every route to a `&mut GameEntity` goes
    /// through the store, so an entity missing from a log has not changed,
    /// but for the mission AI counter and a building's tint sample, which
    /// change every frame and no reader derives from
    /// ([`Self::count_mission_ai_visit`], [`Self::capture_building_tint_sample`]),
    /// and the name note the pointer-expiry index alone reads and forgets
    /// ([`Self::take_unread_names`]).
    touched: TouchLogs<{ TouchReader::COUNT }>,
    /// Entry queries cache by slot. Their invalidations use the same domain.
    blocker_changes: blocker_changes::BlockerChanges,
    /// Which entities may draw differently since the presentation last took
    /// the log ([`Self::take_looks`]): stored, or given a new owner, type or
    /// disguise. [`Self::insert`] and [`Self::change_owner`] note it, and the
    /// in-place type and disguise writers call [`Self::note_look`]. The
    /// simulation never reads it; never saved, compared or hashed.
    looks: TouchLogs<1>,
    /// The empty stand-in of a presentation copy of the world
    /// ([`Self::detached`]), whose objects are in the presentation frame
    /// instead. Debug builds refuse reads of it.
    detached: bool,
    /// VERA-only: the pass [`Self::begin_pass`] began last (0: none), whose
    /// number every write stamps in its slot's [`SleepCell`] for
    /// [`Self::written_this_pass`]. Never saved or hashed.
    pass: u16,
    /// VERA-only monotonic counter bumped whenever [`Self::change_owner`] moves
    /// a live entity to a different house. Never saved or hashed.
    owner_changes: u64,
    /// VERA-only monotonic counter bumped whenever [`Self::remove`] removes a
    /// live entity. Never saved or hashed.
    removals: u64,
    /// VERA-only monotonic counter bumped whenever [`Self::insert_with_hot`]
    /// inserts or replaces an entity. Never saved or hashed.
    insertions: u64,
    /// VERA-only monotonic counter bumped whenever `cols.airborne` membership
    /// changes (insertion, removal, or bucket update). Never saved or hashed.
    airborne_generation: u64,
    /// VERA-only monotonic counter bumped whenever an entity enters a death
    /// sequence (`TerminalLifetime::begin`). Never saved or hashed.
    death_begins: u64,
    /// When true, [`Self::remove`] skips eager compaction so live-pass cached
    /// `EntitySlot` handles are never invalidated mid-pass. Flushed at tick end.
    defer_compaction: bool,
    /// Active Phase 3 visit's own slot (`usize::MAX` outside guarded visits)
    /// so any mutable write to another slot flags `visit_other_written`.
    /// Never saved or hashed.
    visit_guard_slot: usize,
    /// True if a guarded Phase 3 visit mutated any slot other than
    /// `visit_guard_slot`. Never saved or hashed.
    visit_other_written: bool,
}

/// The stored entities by slot and the indexes derived from them.
#[derive(Debug, Clone)]
struct Columns {
    /// The stored ids in ascending order, one per slot. A removed entity's
    /// slot keeps its id, with no entity, until [`EntityStore::compact`].
    ids: Vec<u64>,
    /// Monotonic nonzero generation for each live slot (`None` for removed
    /// tombstones). Checked by [`EntitySlot`] accesses so stale handles after
    /// removal, replacement, or compaction never alias a reused slot. Never
    /// saved or hashed; rebuilt sequentially on deserialize.
    generations: Vec<Option<NonZeroU32>>,
    /// Next unique nonzero generation to assign on insert/replace.
    next_generation: NonZeroU32,
    /// Records share the hot columns’ slot order. Movement, combat and team
    /// reads can address the actor without chasing an allocation per slot.
    entities: Vec<Option<GameEntity>>,
    /// Rebuilt from the ordered columns on load. Never iterated for gameplay.
    slot_of: SlotIndex,
    /// VERA-only: each slot's owner, beside the records for walks that
    /// ask only whose an object is ([`EntityStore::owner_of`]). The entity's
    /// own owner is the source of truth: [`EntityStore::insert`] copies it
    /// and [`EntityStore::change_owner`], its one live writer, writes both. A
    /// removed slot keeps a stale owner until compaction drops the slot.
    /// Rebuilt on load, never saved or hashed.
    owners: Vec<InternedId>,
    /// VERA-only: each slot's category, beside the records for walks
    /// that ask only what class an object is ([`EntityStore::category_of`]).
    /// A stored entity's category never changes (a replacement comes through
    /// [`EntityStore::insert`], which copies it). Kept and rebuilt as
    /// `owners` is.
    categories: Vec<EntityCategory>,
    /// VERA-only: `1` if the stored entity holds `Some(Animation)`, `0` if
    /// `None`, so frame-end [`crate::sim::animation::tick_animations`] skips
    /// non-animated voxel vehicles without touching cold `GameEntity` records.
    has_animation: Vec<u8>,
    /// Number of live slots with `has_animation[slot] != 0`, enabling an O(1)
    /// skip when no live entity carries a sprite `Animation`.
    animated_count: usize,
    /// VERA-only: each slot's sleep mark and turn marks ([`SleepCell`]),
    /// beside the records so the live object pass passes a sleeping
    /// object without loading it, and a quiet or steady one's turn skips
    /// steps without reading their state. Every route to a `&mut GameEntity`
    /// settles and clears them first ([`EntityStore::wake_slot`]), except the
    /// dedicated client-local UI helpers (`set_selected_without_waking`,
    /// `deselect_where_without_waking`, `assign_local_control_group_without_waking`),
    /// so a sleeping, quiet or steady entity is one no simulation write has
    /// touched since its last turn. Kept through compaction as `owners` is; a
    /// load starts every object awake and unmarked. Never saved or hashed: the
    /// save form and the state hash read a sleeping object as settled.
    sleep: Vec<SleepCell>,
    /// VERA-only dense 16-byte summary for `STEADY` slots so Phase 1
    /// `parallel_ai` and `PassScans::answer` skip loading cold `GameEntity`
    /// records. Cleared whenever `STEADY` is cleared; updated in place when a
    /// steady-preserving commit writes `dispatch_timer` or `on_bridge`.
    /// Never saved or hashed.
    steady_summaries: Vec<SteadySummary>,
    /// Dense slot-indexed SoA hot per-frame component columns (authoritative,
    /// serialized as part of each `"GameEntity"` wire record). Kept in lockstep
    /// with `ids`/`entities` across insert, replace and compaction.
    hot: components::HotComponents,
    /// VERA-only: the stored ids of each owner's objects of each category,
    /// ascending ([`EntityStore::owned_ids`]), for walks that want one
    /// house's objects of one class without loading the others. The
    /// entities' owners and categories are the source of truth:
    /// [`EntityStore::insert`] and [`EntityStore::remove`] keep it,
    /// [`EntityStore::change_owner`], the owners' one live writer, moves an
    /// id between lists, and compaction changes no id. Rebuilt on load
    /// ([`EntityStore::rebuild_class_registries`]), never saved or hashed,
    /// and only looked up, never iterated as a map.
    owned: LookupMap<(InternedId, EntityCategory), Vec<u64>>,
    /// Derived InfantryClass registry, in monotonic construction-ID order.
    /// Uninit retains an entry; remove compacts it. Class/category is immutable
    /// while stored, like indexed identity (replace through remove/insert).
    infantry_registry: chunked_ids::ChunkedIdVec,
    /// FootClass array8B3DC4, including Aircraft and stored limbo objects.
    /// Derived from the same monotonic constructor IDs as Techno below;
    /// parent Foot registration precedes its constructor-manager children.
    /// UnInit retains rows; removal/replacement/restore update this cache.
    foot_registry: chunked_ids::ChunkedIdVec,
    /// Derived TechnoClass registration index from monotonic constructor IDs.
    /// Production construction stores each parent before manager children;
    /// see construction33/55,world_spawn::store_with_constructor_managers,
    /// authored_health::unlimbo and reinforcement construction. Stable ID is
    /// authoritative, this cache is rebuilt on restore and never serialized.
    /// UnInit keeps a row; physical remove compacts the registry independently
    /// of the dense storage's empty slots and compaction schedule.
    /// RMG PreconsumedGenerated registration parity is not established here.
    techno_registry: chunked_ids::ChunkedIdVec,
    /// BuildingClass::Array A8EB40, derived from immutable class and the
    /// same constructor IDs. Insert/remove/replace/restore maintain it like
    /// the other class registries; UnInit alone retains its row.
    building_registry: chunked_ids::ChunkedIdVec,
    /// VERA-only: `(bucket, enter order, stable_id)` of every stored entity
    /// the AircraftTracker holds (an air bucket): each bucket's entries in
    /// the order [`EntityStore::airborne_in_query_order`] copies them. The
    /// entity's tracker membership is the source of truth:
    /// [`EntityStore::insert`] and [`EntityStore::remove`] keep this set, and
    /// [`EntityStore::set_air_membership`], the membership's one live writer,
    /// writes both. Rebuilt on load, never saved or hashed.
    airborne: BTreeSet<(u16, u64, u64)>,
    /// VERA-only: `(Anim, holder)` for each Anim a stored entity may hold in
    /// a field [`GameEntity::held_anims`] names, so an Anim's expiry
    /// (`Simulation::notify_anim_pointer_expired`, through
    /// [`EntityStore::take_anim_holders`]) visits those entities without
    /// refreshing the pointer-expiry index. A superset;
    /// the entities' fields are the truth. [`EntityStore::insert`] and
    /// [`EntityStore::write_held_anim`], the only route to storing an Anim in
    /// one of those fields, add pairs; the expiry takes an Anim's pairs, its
    /// callbacks clearing every field that names it; a removal drops the
    /// removed entity's. A field cleared otherwise leaves its pair until
    /// then. Rebuilt on load, never saved or hashed.
    anim_holders: BTreeSet<(u64, u64)>,
    /// VERA-only monotonic counter bumped whenever existing `EntitySlot`
    /// handles may shift or regenerate (compaction, out-of-order insert, or
    /// in-place replacement). Never saved or hashed.
    layout_version: u64,
}

impl Default for Columns {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            generations: Vec::new(),
            next_generation: NonZeroU32::MIN,
            entities: Vec::new(),
            slot_of: SlotIndex::default(),
            owners: Vec::new(),
            categories: Vec::new(),
            has_animation: Vec::new(),
            animated_count: 0,
            sleep: Vec::new(),
            steady_summaries: Vec::new(),
            hot: HotComponents::default(),
            owned: LookupMap::default(),
            infantry_registry: chunked_ids::ChunkedIdVec::default(),
            foot_registry: chunked_ids::ChunkedIdVec::default(),
            techno_registry: chunked_ids::ChunkedIdVec::default(),
            building_registry: chunked_ids::ChunkedIdVec::default(),
            airborne: BTreeSet::new(),
            anim_holders: BTreeSet::new(),
            layout_version: 0,
        }
    }
}

impl Columns {
    #[inline]
    fn alloc_generation(&mut self) -> NonZeroU32 {
        let generation = self.next_generation;
        self.next_generation = generation.checked_add(1).unwrap_or(NonZeroU32::MIN);
        generation
    }
}

/// Dense 16-byte per-slot summary populated when a Unit or Infantryman is
/// marked `STEADY`, letting Phase 1 `parallel_ai` and `PassScans::answer`
/// evaluate steady turns without loading cold `GameEntity` records.
/// Never serialized or hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SteadySummary {
    dispatch_timer: crate::sim::mission::MissionDispatchTimer,
    health: i32,
    flags: u16,
}

impl Default for SteadySummary {
    #[inline]
    fn default() -> Self {
        Self {
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::from_raw(0, 0),
            health: 0,
            flags: 0,
        }
    }
}

const _: () = assert!(std::mem::size_of::<SteadySummary>() == 16);

impl SteadySummary {
    const FLAG_VALID: u16 = 1 << 0;
    const FLAG_HAS_TARGET: u16 = 1 << 1;
    const FLAG_HAS_QUEUED: u16 = 1 << 2;
    const FLAG_IS_HURT: u16 = 1 << 3;
    const FLAG_IS_GATTLING: u16 = 1 << 4;
    const FLAG_ON_BRIDGE: u16 = 1 << 5;
    const FLAG_HANDLER_SCANS: u16 = 1 << 6;
    const FLAG_IS_ATTACK_MOVE: u16 = 1 << 7;
    const FLAG_PASSIVE_ACQUIRE_MISSION: u16 = 1 << 8;
    const FLAG_HAS_IDLE_ENTRY_LATCH: u16 = 1 << 9;
    const FLAG_OUT_OF_PLAYFIELD_BALLOON: u16 = 1 << 10;
    const FLAG_MAY_BE_HIGH_OR_OFFMAP: u16 = 1 << 11;

    /// Build a populated summary for a verified `STEADY` Unit or Infantryman
    /// without touching `SharedCellDummy`.
    pub(crate) fn of(
        entity: &GameEntity,
        hot: HotRow,
        object: &crate::rules::object_type::ObjectType,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> Self {
        use crate::sim::mission::{MissionId, MissionType};
        let health = hot.health().current();
        let status = hot.status();
        let mission = hot.mission();
        let has_target = hot.attack_target().target().is_some();
        let has_queued = mission.queued() != MissionId::NONE;
        let is_hurt = health < object.strength;
        let on_bridge = status.on_bridge();
        let handler_scans = !has_target
            && matches!(
                mission.current().known(),
                Some(MissionType::AreaGuard | MissionType::Hunt)
            );
        let is_attack_move = entity.seldom.mega_mission.is_attack_move();
        let passive_acquire_mission = matches!(
            mission.known_current(),
            MissionType::Move | MissionType::Guard | MissionType::Harvest
        );
        let has_idle_entry_latch = entity.mission_leaf.foot_idle_entry_latch() != 0;
        let out_of_playfield_balloon = !status.in_playfield() && object.balloon_hover;
        let may_be_high_or_offmap = Self::compute_may_be_high_or_offmap(entity, status, terrain);
        let mut flags = Self::FLAG_VALID;
        if has_target {
            flags |= Self::FLAG_HAS_TARGET;
        }
        if has_queued {
            flags |= Self::FLAG_HAS_QUEUED;
        }
        if is_hurt {
            flags |= Self::FLAG_IS_HURT;
        }
        if object.is_gattling {
            flags |= Self::FLAG_IS_GATTLING;
        }
        if on_bridge {
            flags |= Self::FLAG_ON_BRIDGE;
        }
        if handler_scans {
            flags |= Self::FLAG_HANDLER_SCANS;
        }
        if is_attack_move {
            flags |= Self::FLAG_IS_ATTACK_MOVE;
        }
        if passive_acquire_mission {
            flags |= Self::FLAG_PASSIVE_ACQUIRE_MISSION;
        }
        if has_idle_entry_latch {
            flags |= Self::FLAG_HAS_IDLE_ENTRY_LATCH;
        }
        if out_of_playfield_balloon {
            flags |= Self::FLAG_OUT_OF_PLAYFIELD_BALLOON;
        }
        if may_be_high_or_offmap {
            flags |= Self::FLAG_MAY_BE_HIGH_OR_OFFMAP;
        }
        Self {
            dispatch_timer: mission.dispatch_timer(),
            health,
            flags,
        }
    }

    #[inline]
    pub(crate) const fn is_valid(self) -> bool {
        self.flags & Self::FLAG_VALID != 0
    }
    #[inline]
    pub(crate) const fn dispatch_timer(self) -> crate::sim::mission::MissionDispatchTimer {
        self.dispatch_timer
    }
    #[inline]
    pub(crate) const fn health(self) -> i32 {
        self.health
    }
    #[inline]
    pub(crate) const fn has_target(self) -> bool {
        self.flags & Self::FLAG_HAS_TARGET != 0
    }
    #[inline]
    pub(crate) const fn has_queued(self) -> bool {
        self.flags & Self::FLAG_HAS_QUEUED != 0
    }
    #[inline]
    pub(crate) const fn is_hurt(self) -> bool {
        self.flags & Self::FLAG_IS_HURT != 0
    }
    #[inline]
    pub(crate) const fn is_gattling(self) -> bool {
        self.flags & Self::FLAG_IS_GATTLING != 0
    }
    #[inline]
    pub(crate) const fn on_bridge(self) -> bool {
        self.flags & Self::FLAG_ON_BRIDGE != 0
    }
    #[inline]
    pub(crate) const fn handler_scans(self) -> bool {
        self.flags & Self::FLAG_HANDLER_SCANS != 0
    }
    #[inline]
    pub(crate) const fn is_attack_move(self) -> bool {
        self.flags & Self::FLAG_IS_ATTACK_MOVE != 0
    }
    #[inline]
    pub(crate) const fn passive_acquire_mission(self) -> bool {
        self.flags & Self::FLAG_PASSIVE_ACQUIRE_MISSION != 0
    }
    #[inline]
    pub(crate) const fn has_idle_entry_latch(self) -> bool {
        self.flags & Self::FLAG_HAS_IDLE_ENTRY_LATCH != 0
    }
    #[inline]
    pub(crate) const fn out_of_playfield_balloon(self) -> bool {
        self.flags & Self::FLAG_OUT_OF_PLAYFIELD_BALLOON != 0
    }
    #[inline]
    pub(crate) const fn may_be_high_or_offmap(self) -> bool {
        self.flags & Self::FLAG_MAY_BE_HIGH_OR_OFFMAP != 0
    }

    #[inline]
    fn compute_may_be_high_or_offmap(
        entity: &GameEntity,
        status: HotStatus,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> bool {
        if !status.cell_marked() {
            false
        } else if status.on_bridge() {
            true
        } else if let Some(z) = entity.position.exact_z_leptons() {
            if let Some(t) = terrain {
                let xy = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
                // Match `is_high_flying` (`NativeCellQuery::find_world`) without
                // ever touching or stamping `SharedCellDummy`.
                let Some(real_index) = crate::map::resolved_terrain::NativeCellQuery::canonical(t)
                    .find_world(xy[0], xy[1])
                else {
                    return true;
                };
                if (0..crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32).contains(&z)
                    && t.level_span_min() >= 0
                {
                    false
                } else {
                    let (level, slope_type) = t.native_cell_ground_fields(
                        crate::map::cell_index::NativeCellIdentity::Real(real_index),
                    );
                    match crate::util::lepton::ground_height_leptons(
                        level, slope_type, xy[0], xy[1],
                    ) {
                        Ok(surface) => {
                            z.wrapping_sub(surface)
                                >= crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32
                        }
                        Err(_) => true,
                    }
                }
            } else {
                crate::sim::movement::ground_pose::height_at_z(z, 0, false)
                    >= crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32
            }
        } else {
            false
        }
    }

    #[inline]
    fn update_dispatch_timer(&mut self, timer: crate::sim::mission::MissionDispatchTimer) {
        self.dispatch_timer = timer;
    }

    #[inline]
    fn sync_pure_ground_pose(
        &mut self,
        entity: &GameEntity,
        status: HotStatus,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) {
        if status.on_bridge() {
            self.flags |= Self::FLAG_ON_BRIDGE | Self::FLAG_MAY_BE_HIGH_OR_OFFMAP;
            return;
        }
        self.flags &= !Self::FLAG_ON_BRIDGE;
        if Self::compute_may_be_high_or_offmap(entity, status, terrain) {
            self.flags |= Self::FLAG_MAY_BE_HIGH_OR_OFFMAP;
        } else {
            self.flags &= !Self::FLAG_MAY_BE_HIGH_OR_OFFMAP;
        }
    }
}

/// One slot's sleep mark (sim-scale; results unchanged). An idle object's
/// turn changes nothing but its per-visit counters until one of its timers
/// comes due, so the live object pass may count the visit as owed instead of
/// running it (`Simulation::advance_live_object_pass`).
#[derive(Debug, Clone, Copy, Default)]
struct SleepCell {
    /// The first frame whose turn must run; 0 while awake.
    wake_at: u32,
    /// Unsettled AI visit increments accumulated in the dense sleep column
    /// (both for sleeping objects and for awake visits counted without loading
    /// the cold `GameEntity`), folded into `MissionCom::ai_counter` on wake,
    /// hash, and save.
    owed: u32,
    /// What the sleeper's owner looked like when it fell asleep, for the
    /// pass to compare (`world::idle_sleep`).
    note: u8,
    /// The frame after the last turn that left the object fit to sleep,
    /// while awake; 0 for none ([`EntityStore::fit_to_sleep`]).
    fit_until: u32,
    /// What the object's last turn left it as ([`QUIET`], [`STEADY`]), with
    /// nothing handed it for writing since. Every mutable hand-out clears
    /// them, asleep or awake.
    marks: u8,
    /// The last pass ([`EntityStore::begin_pass`]) that wrote the slot's
    /// entity or this cell, except for pure counter/estimate/stage/wake writes
    /// ([`EntityStore::debit_estimated_health`],
    /// [`EntityStore::apply_estimated_health_recover_at_slot`],
    /// [`EntityStore::owe_visit`], [`EntityStore::count_mission_ai_visit`],
    /// [`EntityStore::count_visit_and_tick_stage_at_slot`],
    /// [`EntityStore::tick_non_building_stage_if_due`],
    /// [`EntityStore::wake_for_counted_infantry_at_slot`]). Not part of the
    /// mark: waking keeps it.
    written: u16,
}

// The stamp sits in what was padding: a cell stays a quarter of a line.
const _: () = assert!(std::mem::size_of::<SleepCell>() == 16);

impl SleepCell {
    /// Clear the sleep mark and turn marks and stamp the cell with `pass`;
    /// returns any owed mission AI visits which the waker settles onto
    /// `GameEntity::mission` ([`EntityStore::wake_slot`]).
    #[inline]
    fn wake(&mut self, pass: u16) -> u32 {
        let owed = self.owed;
        if self.wake_at == 0 {
            self.written = pass;
            self.marks = 0;
            self.owed = 0;
            return owed;
        }
        *self = SleepCell {
            written: pass,
            ..SleepCell::default()
        };
        owed
    }

    /// Clear sleep and `QUIET`/`LOCOMOTOR_RESTS` marks and take `owed`, while
    /// preserving `STEADY`, `QUIET_IMPOSSIBLE`, and `STEADY_IMPOSSIBLE` across
    /// pure Phase 1/2/3 commits that provably preserve `ai_rests`,
    /// `quiet_impossible`, and `steady_impossible`.
    #[inline]
    fn wake_preserving_steady(&mut self, pass: u16) -> u32 {
        let owed = self.owed;
        self.written = pass;
        self.owed = 0;
        self.marks &= !(QUIET | LOCOMOTOR_RESTS | WAITING_IN_TRAFFIC);
        if self.wake_at != 0 {
            self.wake_at = 0;
            self.note = 0;
            self.fit_until = 0;
        }
        owed
    }

    /// Clear sleep and `QUIET`/`LOCOMOTOR_RESTS` marks and stamp `pass`
    /// without taking `owed`, preserving `STEADY`, `QUIET_IMPOSSIBLE`, and
    /// `STEADY_IMPOSSIBLE` for pure hot-column writes (`body_frame_counter`,
    /// `move_sound`, `turret_anim_frame`, `ion_blast_lift`,
    /// `turret_rotation_latch`, `foot_occupation_enabled`, `stage`).
    #[inline]
    fn wake_quiet_only(&mut self, pass: u16) {
        self.written = pass;
        self.marks &= !WAITING_IN_TRAFFIC;
        self.wake_quiet_keep_written();
    }

    /// Clear sleep and `QUIET`/`LOCOMOTOR_RESTS` marks without taking `owed`
    /// or stamping `written`, preserving `STEADY`, `QUIET_IMPOSSIBLE`, and
    /// `STEADY_IMPOSSIBLE` (used for `estimated_health` recover and `stage`
    /// ticks).
    #[inline]
    fn wake_quiet_keep_written(&mut self) {
        self.marks &= !(QUIET | LOCOMOTOR_RESTS);
        if self.wake_at != 0 {
            self.wake_at = 0;
            self.note = 0;
            self.fit_until = 0;
        }
    }

    /// Record a pure post-movement turn's sleep decision and stamp `pass`:
    /// `None` leaves the object unfit to sleep; `Some((wake_at, note))` makes
    /// it fit, and puts it to sleep when the turn before already had.
    #[inline]
    fn record_turn(&mut self, pass: u16, frame: u32, sleep: Option<(u32, u8)>) {
        self.written = pass;
        match sleep {
            None => self.fit_until = 0,
            Some((wake_at, note)) => {
                debug_assert!(wake_at != 0, "wake frame 0 means awake");
                let rested = self.fit_until == frame;
                self.fit_until = frame.wrapping_add(1);
                if rested {
                    self.wake_at = wake_at;
                    self.note = note;
                }
            }
        }
    }
}

/// A [`SleepCell`] mark: the object is quiet (`world::quiet_units`), its
/// last turn having left every state its quiet turn skips off.
const QUIET: u8 = 1;
/// A [`SleepCell`] mark: the object is steady (`world::steady_ai`), its last
/// turn having left every step of its AI visit off but its counter, its
/// timers and its stage clock.
const STEADY: u8 = 2;
/// A [`SleepCell`] mark: the ground locomotor's next Process only samples slope.
const LOCOMOTOR_RESTS: u8 = 4;
/// A [`SleepCell`] mark: a steady Unit holds a condition (type flag, active
/// NavCom/target, or non-full health) that prevents going quiet until a
/// mutable write clears the marks, so `mark_resting_after_pass` skips loading
/// its cold `GameEntity`.
const QUIET_IMPOSSIBLE: u8 = 8;
/// A [`SleepCell`] mark: a Unit or Infantryman holds an entity-local or type
/// condition that prevents going steady until a mutable write clears the marks,
/// so `mark_resting_after_pass` and Phase 1 `parallel_ai` skip loading its
/// cold `GameEntity` and re-evaluating `steady_candidate`.
const STEADY_IMPOSSIBLE: u8 = 16;
/// The ground movement queue has a record for this unmodified actor.
/// Visit accounting, estimated health recovery and stage clocks do not
/// affect traffic. Other mutable handouts revoke the record.
const WAITING_IN_TRAFFIC: u8 = 32;

/// One live slot's columns and record, lent to a pure commit that writes
/// only that object's own state: the bucketed post-movement commit
/// ([`EntityStore::commit_slot_buckets`]) and the store's own pure-turn
/// writers ([`EntityStore::slot_commit`]), which share these writes. Each
/// writer wakes and stamps the slot as the store's direct-slot writer of the
/// same state does. A hand-out that a writer's serial counterpart notes in
/// the touch logs is the caller's to note, in order, before the commit
/// ([`EntityStore::note_hand_out_at_slot`]).
pub(crate) struct SlotCommit<'a> {
    pass: u16,
    sleep: &'a mut SleepCell,
    steady: &'a mut SteadySummary,
    core: &'a mut HotCore,
    aux: &'a mut components::HotAux,
    mission: &'a mut crate::sim::mission::MissionCom,
    entity: &'a mut Option<GameEntity>,
}

impl SlotCommit<'_> {
    /// [`EntityStore::wake_slot`] on this slot.
    #[inline]
    fn wake(&mut self) {
        let owed = self.sleep.wake(self.pass);
        *self.steady = SteadySummary::default();
        if owed != 0 {
            self.mission.add_owed_ai_visits(owed);
        }
    }

    /// [`EntityStore::wake_slot_preserving_steady`] on this slot.
    #[inline]
    fn wake_preserving_steady(&mut self) {
        let owed = self.sleep.wake_preserving_steady(self.pass);
        if owed != 0 {
            self.mission.add_owed_ai_visits(owed);
        }
    }

    /// The Foot body frame tick through
    /// [`EntityStore::body_frame_counter_mut_at_slot`].
    #[inline]
    pub(crate) fn tick_body_frame(&mut self) {
        self.sleep.wake_quiet_only(self.pass);
        crate::sim::animation::tick_foot_body_frame_counter(
            self.aux.body_frame_counter_mut(),
            true,
        );
    }

    /// The moving sound's countdown through
    /// [`EntityStore::move_sound_mut_at_slot`].
    #[inline]
    pub(crate) fn update_move_sound_countdown(&mut self, count: i32) {
        self.sleep.wake_quiet_only(self.pass);
        self.aux.move_sound_mut().update_countdown(count);
    }

    /// [`EntityStore::advance_turret_anim_frame_at_slot`] on this slot.
    #[inline]
    pub(crate) fn advance_turret_anim_frame(&mut self) {
        self.sleep.wake_quiet_only(self.pass);
        self.aux.turret_anim_frame_mut().advance();
    }

    /// [`EntityStore::record_sleep_after_turn_at_slot`] on this slot.
    #[inline]
    pub(crate) fn record_sleep_after_turn(&mut self, frame: u32, sleep: Option<(u32, u8)>) {
        self.sleep.record_turn(self.pass, frame, sleep);
    }

    /// [`EntityStore::clear_ion_blast_lift_at_slot`] on this slot.
    #[inline]
    pub(crate) fn clear_ion_blast_lift(&mut self) {
        if self.core.ion_blast_lift() != 0 {
            self.sleep.wake_quiet_only(self.pass);
            self.core.clear_ion_blast_lift();
        }
    }

    /// The writes of [`EntityStore::apply_pure_unit_facing_at_slot`]: the
    /// hull, and a turret's barrel, keeping `STEADY` and `QUIET_IMPOSSIBLE`;
    /// then the rotation latch.
    pub(crate) fn apply_pure_unit_facing(
        &mut self,
        write: crate::sim::world::unit_post::PureFacingWrite,
    ) {
        if write.facing_changed() {
            self.wake_preserving_steady();
            *self.core.ground_facing_mut() = write.hull();
            if write.barrel().is_some()
                && let Some(entity) = self.entity.as_mut()
            {
                entity.barrel_facing = write.barrel();
            }
        }
        if write.latch_changed() {
            self.sleep.wake_quiet_only(self.pass);
            self.core
                .turret_rotation_latch_mut()
                .record_arc_latch(write.latch());
        }
    }

    /// The writes of [`EntityStore::apply_pure_infantry_turn_at_slot`]: fear
    /// decay, firing-latch clear, completion facing snap and a pure action
    /// with its stage restart, keeping `STEADY` and `QUIET_IMPOSSIBLE`.
    pub(crate) fn apply_pure_infantry_turn(
        &mut self,
        binary_frame: u32,
        decrement_fear: bool,
        clear_firing_latch: bool,
        snap_facing: Option<u8>,
        action: Option<(i32, i32)>,
    ) {
        if !decrement_fear && !clear_firing_latch && snap_facing.is_none() && action.is_none() {
            return;
        }
        self.wake_preserving_steady();
        let Some(entity) = self.entity.as_mut() else {
            return;
        };
        if decrement_fear && let Some(infantry) = entity.infantry.as_mut() {
            infantry.decrement_fear_level();
        }
        if clear_firing_latch {
            entity.mission_leaf.set_foot_firing_sequence(0);
        }
        if let Some(facing) = snap_facing {
            crate::sim::animation::snap_completion_facing(
                self.core.ground_facing_mut(),
                facing,
                binary_frame,
            );
        }
        if let Some((new_doing, rate)) = action {
            let ok = entity
                .mission_leaf
                .set_infantry_doing_verified(new_doing)
                .is_ok();
            debug_assert!(ok, "a pure infantry action wrote invalid Doing {new_doing}");
            self.aux.stage_mut().restart(0, binary_frame as i32, rate);
        }
    }

    /// A Jumpjet locomotor's aim, through the hand-out its serial commit
    /// takes ([`EntityStore::get_mut`]).
    pub(crate) fn aim_jumpjet_facing(&mut self, facing: u16, frame: u32) {
        self.wake();
        if let Some(locomotor) = self
            .entity
            .as_mut()
            .and_then(|entity| entity.locomotor.as_mut())
        {
            locomotor.aim_jumpjet_facing(facing, frame);
        }
    }

    /// A planned Gattling tail's writes (`combat::gattling::TailPlan`): the
    /// stage call hands the object out, as the serial tail's write does, and
    /// stores `state` when the call changed it; the turret animation advance
    /// wakes the object as its serial counter hand-out does.
    pub(crate) fn commit_gattling_tail(
        &mut self,
        stage_call: bool,
        state: Option<GattlingState>,
        advance_turret: bool,
    ) {
        if stage_call {
            self.wake();
            if let Some(state) = state
                && let Some(entity) = self.entity.as_mut()
            {
                entity.set_gattling(state);
            }
        }
        if advance_turret {
            self.wake();
            self.aux.turret_anim_frame_mut().advance();
        }
    }
}

/// One task's share of [`EntityStore::commit_slot_buckets`]: the columns and
/// records of [`CLOCK_BUCKET_SIZE`] consecutive slots from `base`, and the
/// work listed for them.
struct SlotBucket<'a, T> {
    base: usize,
    generations: &'a [Option<NonZeroU32>],
    sleep: &'a mut [SleepCell],
    steady: &'a mut [SteadySummary],
    core: &'a mut [HotCore],
    aux: &'a mut [components::HotAux],
    missions: &'a mut [crate::sim::mission::MissionCom],
    entities: &'a mut [Option<GameEntity>],
    work: &'a [T],
}

/// A product derived from the entities that re-derives from the touch log.
/// Each reads its own log, so one reader's take leaves the others' intact.
#[derive(Debug, Clone, Copy)]
pub(crate) enum TouchReader {
    /// The movement pass's kept blocker plane.
    BlockerPlane = 0,
    /// The pointer-expiry broadcast's listener index, which re-reads only
    /// the noted entities among those logged ([`EntityStore::take_unread_names`]).
    ExpiryListeners = 1,
}

impl TouchReader {
    const COUNT: usize = 2;
}

impl Clone for EntityStore {
    /// A clone starts with an everything-touched log, as whatever was derived
    /// from the original says nothing certain about the copy's future, and with
    /// no slot written this pass.
    fn clone(&self) -> Self {
        let mut cols = self.cols.clone();
        for cell in &mut cols.sleep {
            cell.written = 0;
        }
        Self {
            cols,
            focus: self.focus,
            #[cfg(any(test, feature = "test-support"))]
            lookups: Default::default(),
            touched: TouchLogs::everything(),
            blocker_changes: Default::default(),
            looks: TouchLogs::everything(),
            detached: self.detached,
            pass: 0,
            owner_changes: 0,
            removals: 0,
            insertions: 0,
            airborne_generation: 0,
            death_begins: 0,
            defer_compaction: false,
            visit_guard_slot: usize::MAX,
            visit_other_written: false,
        }
    }
}

/// A live object of [`EntityStore::live_slot`].
#[derive(Clone, Copy)]
pub struct LiveSlot<'a> {
    store: &'a EntityStore,
    slot: EntitySlot,
}

impl<'a> LiveSlot<'a> {
    /// The object's stable ID, from the dense id column.
    #[inline]
    pub fn id(&self) -> u64 {
        self.store.cols.ids[self.slot.index()]
    }

    /// The owning house, from the dense owner column.
    #[inline]
    pub fn owner(&self) -> InternedId {
        self.store.owner_at(self.slot)
    }

    /// The object's category, from the dense category column.
    #[inline]
    pub fn category(&self) -> EntityCategory {
        self.store.category_at(self.slot)
    }

    /// The object's packed hot status flags from the dense `statuses` column.
    #[inline]
    pub fn status(&self) -> HotStatus {
        self.store.status_at(self.slot)
    }

    /// The object's record.
    #[inline]
    pub fn entity(&self) -> Option<&'a GameEntity> {
        self.store.get_slot(self.slot)
    }

    /// The clock debt belongs to the same slot as the mission counter
    /// into which a wake, save or hash folds it.
    #[inline]
    pub(crate) fn owed_visits(&self) -> u32 {
        self.store.cols.sleep[self.slot.index()].owed
    }

    /// The object's hot SoA row.
    #[inline]
    pub fn hot(&self) -> HotRow {
        self.store.hot_at(self.slot)
    }

    /// The object's attack target from the dense `attack_targets` column.
    #[inline]
    pub fn attack_target(&self) -> TarCom {
        self.store.attack_target_at(self.slot)
    }

    /// The object's body facing from the dense `body_facings` column.
    #[inline]
    pub fn body_facing(&self) -> FacingClass {
        self.store.body_facing_at(self.slot)
    }

    /// The object's rearm countdown from the dense `rearm_timers` column.
    #[inline]
    pub fn rearm_timer(&self) -> RearmTimer {
        self.store.rearm_timer_at(self.slot)
    }
}

impl EntityStore {
    /// Take `reader`'s touch log, leaving it empty.
    pub(crate) fn take_touched(&mut self, reader: TouchReader) -> Touched {
        self.touched.take(reader as usize)
    }

    /// Whether `reader`'s touch log keeps only buildings' hand-outs from now
    /// on ([`TouchLogs::set_narrow`]): the blocker plane's, while only
    /// buildings are its sources. A store hands out most objects through
    /// [`Self::get_mut`], [`Self::get_mut_if`] and [`EntryMut::into_mut`],
    /// which say which are buildings; any other hand-out is noted in every log.
    pub(crate) fn narrow_touched(&mut self, reader: TouchReader, narrow: bool) {
        self.touched.set_narrow(reader as usize, narrow);
    }

    /// Note the hand-out of `stable_id`, stored in `slot`, in the touch logs,
    /// where every object but a building is broad ([`Self::narrow_touched`]).
    /// Repeated hand-outs from one slot name it once until the log's reader
    /// takes it.
    #[inline]
    fn note_slot_write(&mut self, slot: usize) {
        if self.visit_guard_slot != usize::MAX && slot != self.visit_guard_slot {
            self.visit_other_written = true;
        }
    }

    #[inline]
    fn note_any_other_write(&mut self) {
        if self.visit_guard_slot != usize::MAX {
            self.visit_other_written = true;
        }
    }

    /// Arm the structural cross-entity write guard for one Phase 3 visit of
    /// `slot`. Any mutable write to another slot (excluding `debit_estimated_health`)
    /// is reported by [`Self::end_visit_write_guard`].
    #[inline]
    pub(crate) fn begin_visit_write_guard(&mut self, slot: Option<EntitySlot>) {
        self.visit_guard_slot = slot.map_or(usize::MAX - 1, EntitySlot::index);
        self.visit_other_written = false;
    }

    /// Disarm the Phase 3 cross-entity write guard and return whether any slot
    /// other than the guarded slot was mutably written during the visit.
    #[inline]
    pub(crate) fn end_visit_write_guard(&mut self) -> bool {
        self.visit_guard_slot = usize::MAX;
        let written = self.visit_other_written;
        self.visit_other_written = false;
        written
    }

    #[inline]
    fn note_hand_out(&mut self, stable_id: u64, slot: usize) {
        self.note_slot_write(slot);
        self.blocker_changes.mark(slot);
        let broad = self.cols.categories[slot] != EntityCategory::Structure;
        self.touched
            .note_kind_at(stable_id, slot, broad, self.cols.slot_of.len());
    }

    /// Note a mutable write to `stable_id` at `slot` for every touch reader
    /// except `TouchReader::ExpiryListeners`. Callers MUST guarantee no
    /// pointer-expiry id (`GameEntity::note_names` / `names_unread`) is written.
    #[inline]
    fn note_hand_out_without_expiry(&mut self, stable_id: u64, slot: usize) {
        self.note_slot_write(slot);
        let broad = self.cols.categories[slot] != EntityCategory::Structure;
        let stored = self.cols.slot_of.len();
        self.touched.note_reader_kind_at(
            TouchReader::BlockerPlane as usize,
            stable_id,
            slot,
            broad,
            stored,
        );
        self.blocker_changes.mark(slot);
    }

    /// The hot column changed a fact used by movement entry queries.
    #[inline]
    fn note_entry_blocker_at(&mut self, stable_id: u64, slot: usize) {
        debug_assert_eq!(self.cols.ids[slot], stable_id);
        self.note_slot_write(slot);
        self.blocker_changes.mark(slot);
    }

    /// True asks for a full rebuild. The caller also discards its generation
    /// on a layout change, so marks predating compaction can never be reused.
    pub(crate) fn drain_blocker_changes(&mut self, invalidate: impl FnMut(usize)) -> bool {
        self.blocker_changes.drain(invalidate)
    }

    /// The entities the pointer-expiry index must re-read (sim-scale;
    /// results unchanged): of those handed out since it last asked, the
    /// removed ones and the stored ones noted since
    /// ([`GameEntity::note_names`]), or every one when the log cannot say
    /// which. A field that names an object takes an id only through a writer
    /// that takes that note, so an entity left out names at most what the
    /// index last read of it. Not a hand-out and no lookup for a caller:
    /// forgetting the transient note neither wakes an object nor notes it in
    /// the logs or the lookup counts.
    pub(crate) fn take_unread_names(&mut self) -> Touched {
        let logged = self.touched.take(TouchReader::ExpiryListeners as usize);
        let cols = &mut self.cols;
        match logged {
            Touched::All => {
                for entity in cols.entities.iter_mut().filter_map(Option::as_mut) {
                    if entity.names_unread() {
                        entity.take_names_unread(UnreadNamesAuthority::issue());
                    }
                }
                Touched::All
            }
            Touched::Ids(mut ids) => {
                // Most logged entities were noted at no earlier hand-out
                // either, or are logged again: check before dirtying the line.
                let mut write = 0usize;
                for read in 0..ids.len() {
                    if crate::util::prefetch::ENABLED
                        && let Some(&ahead) = ids.get(read + 4)
                        && let Some(&slot) = cols.slot_of.get(&ahead)
                        && let Some(entity) = cols.entities[slot.index()].as_ref()
                    {
                        crate::util::prefetch::prefetch(entity);
                    }
                    let id = ids[read];
                    let keep = match cols.slot_of.get(&id) {
                        Some(&slot) => {
                            cols.entities[slot.index()]
                                .as_mut()
                                .is_some_and(|entity| {
                                    entity.names_unread()
                                        && entity.take_names_unread(UnreadNamesAuthority::issue())
                                })
                        }
                        None => true,
                    };
                    if keep {
                        ids[write] = id;
                        write += 1;
                    }
                }
                ids.truncate(write);
                Touched::Ids(ids)
            }
        }
    }

    /// Take the look log, leaving it empty.
    pub(crate) fn take_looks(&mut self) -> Touched {
        self.looks.take(0)
    }

    /// Note that an in-place write changed how `stable_id` draws: its type
    /// or a disguise it puts on.
    pub(crate) fn note_look(&mut self, stable_id: u64) {
        self.looks.note(stable_id, self.cols.slot_of.len());
    }

    /// Mark `stable_id` asleep until frame `wake_at` (above 0): the pass may
    /// count its visits before that frame as owed. Any mutable hand-out wakes
    /// it first.
    pub(crate) fn sleep_until(&mut self, stable_id: u64, wake_at: u32, note: u8) {
        debug_assert!(wake_at != 0, "wake frame 0 means awake");
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.wake_at = wake_at;
            cell.note = note;
        }
    }

    /// `stable_id`'s turn at `frame` left it fit to sleep. Answers whether
    /// its turn the frame before did too: only then did this whole turn run
    /// on a resting object, so its samplers hold what a next turn would
    /// sample. Waking forgets it.
    pub(crate) fn fit_to_sleep(&mut self, stable_id: u64, frame: u32) -> bool {
        let Some(cell) = self.cell_mut(stable_id) else {
            return false;
        };
        let rested = cell.fit_until == frame;
        cell.fit_until = frame.wrapping_add(1);
        rested
    }

    /// `stable_id`'s turn at `frame` left something in progress.
    pub(crate) fn unfit_to_sleep(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.fit_until = 0;
        }
    }

    /// The frame `stable_id` sleeps until and its note, if it is asleep.
    #[inline]
    pub fn sleeps_until(&self, stable_id: u64) -> Option<(u32, u8)> {
        let cell = self.cell(stable_id)?;
        (cell.wake_at != 0).then_some((cell.wake_at, cell.note))
    }

    /// Direct-slot check for sleep state without hashing `stable_id`.
    #[inline]
    pub(crate) fn sleeps_until_at(&self, slot: EntitySlot) -> Option<(u32, u8)> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        let cell = self.cols.sleep[slot.index()];
        (cell.wake_at != 0).then_some((cell.wake_at, cell.note))
    }

    /// Count the visit the pass makes to sleeping `stable_id` instead of
    /// running its turn. Leaves `written` untouched: no other entity's
    /// Phase 1 target/nav check or Phase 3 fire decision reads `owed`.
    pub(crate) fn owe_visit(&mut self, stable_id: u64) {
        if let Some(slot) = self.slot(stable_id) {
            let cell = &mut self.cols.sleep[slot as usize];
            cell.owed = cell.owed.wrapping_add(1);
        }
    }

    /// Direct-slot [`Self::owe_visit`] avoiding id-index hashing when `slot`
    /// still matches its live generation. Leaves `written` untouched.
    #[inline]
    pub(crate) fn owe_visit_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            let cell = &mut self.cols.sleep[idx];
            cell.owed = cell.owed.wrapping_add(1);
            return;
        }
        self.owe_visit(stable_id);
    }

    /// Wake a counted sleeping infantryman for Phases 2 and 3 (settling any
    /// owed visits onto `mission.ai_counter` and recording `fit_until = frame`)
    /// without stamping `written`, since none of those fields are read by
    /// another entity's Phase 1 target/nav checks.
    #[inline]
    pub(crate) fn wake_for_counted_infantry_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        frame: u32,
    ) -> Option<EntitySlot> {
        let actual = self.resolve_slot(Some(slot), stable_id)?;
        let idx = actual.index();
        let written = self.cols.sleep[idx].written;
        self.wake_slot(idx);
        let cell = &mut self.cols.sleep[idx];
        cell.written = written;
        cell.fit_until = frame;
        Some(actual)
    }

    /// Direct-slot sleep record after a pure post-movement turn, preserving the
    /// exact `unfit_to_sleep` / `fit_to_sleep` / `sleep_until` state machine.
    #[inline]
    pub(crate) fn record_sleep_after_turn_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        frame: u32,
        sleep: Option<(u32, u8)>,
    ) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            let pass = self.pass;
            self.cols.sleep[idx].record_turn(pass, frame, sleep);
            return;
        }
        match sleep {
            None => self.unfit_to_sleep(stable_id),
            Some((wake_at, note)) => {
                if self.fit_to_sleep(stable_id, frame) {
                    self.sleep_until(stable_id, wake_at, note);
                }
            }
        }
    }

    /// Undo one probe visit counted by `owe_visit` without discarding earlier
    /// owed visits: the sleep check's, which adds one only to hash the skipped
    /// turn (`world::idle_sleep`).
    pub(crate) fn unowe_visit(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.owed = cell.owed.wrapping_sub(1);
        }
    }

    /// Effective mission AI visit counter including unsettled dense-column
    /// owed visits, read directly from dense columns without touching the
    /// cold `GameEntity` record.
    #[inline]
    pub fn mission_ai_counter(&self, stable_id: u64) -> Option<u32> {
        let slot = self.slot(stable_id)? as usize;
        Some(
            self.cols
                .hot
                .mission(slot)
                .ai_counter()
                .wrapping_add(self.cols.sleep[slot].owed),
        )
    }

    /// The unsettled AI visits `stable_id` is owed in the dense sleep column,
    /// which `MissionCom::ai_counter` does not hold yet until woken.
    pub fn owed_visits(&self, stable_id: u64) -> u32 {
        self.cell(stable_id).map_or(0, |cell| cell.owed)
    }

    /// Wake `stable_id`, settling its owed visits.
    pub(crate) fn wake(&mut self, stable_id: u64) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        self.wake_slot(slot as usize);
    }

    /// Wake every object: for a change that sleeping objects read without
    /// being written, such as a change in terrain height.
    pub(crate) fn wake_all(&mut self) {
        for slot in 0..self.cols.sleep.len() {
            self.wake_slot(slot);
        }
    }

    /// Sleeping and steady actors depend on the hidden count at their
    /// centre. The occupancy list can omit an actor in transit or place a
    /// building in several cells, so use the same coordinates as the
    /// behind indicator. A change must also wake an actor newly in view.
    pub(crate) fn wake_hidden_cells(&mut self, cells: &BTreeSet<(u16, u16)>) {
        let (Some(&(first, _)), Some(&(last, _))) = (cells.first(), cells.last()) else {
            return;
        };
        for slot in 0..self.cols.sleep.len() {
            let sleep = self.cols.sleep[slot];
            if sleep.marks & !WAITING_IN_TRAFFIC == 0
                && sleep.wake_at == 0
                && sleep.fit_until == 0
                && sleep.owed == 0
            {
                continue;
            }
            let Some(entity) = self.cols.entities[slot].as_ref() else {
                continue;
            };
            let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
            let x = x / 256;
            if (i32::from(first)..=i32::from(last)).contains(&x)
                && let Ok(y) = u16::try_from(y / 256)
                && cells.contains(&(x as u16, y))
            {
                self.wake_slot(slot);
            }
        }
    }

    /// Whether `stable_id` is quiet: its last turn left it so, and nothing
    /// has been handed it for writing since (`world::quiet_units`).
    #[inline]
    pub(crate) fn is_quiet(&self, stable_id: u64) -> bool {
        self.cell(stable_id)
            .is_some_and(|cell| cell.marks & QUIET != 0)
    }

    /// Ask the processor to start loading `stable_id`'s record, if it is
    /// stored and awake (a sleeper's visit reads its sleep cell alone): for
    /// the live object pass, a few slots before the object's turn
    /// (`util::prefetch`). Sim-scale, results unchanged: it reads no entity,
    /// counts as no lookup and leaves the focus alone.
    #[inline]
    pub(crate) fn warm(&self, stable_id: u64) {
        if !crate::util::prefetch::ENABLED {
            return;
        }
        let Some(&slot) = self.cols.slot_of.get(&stable_id) else {
            return;
        };
        let idx = slot.index();
        if self.cols.sleep[idx].wake_at != 0 {
            return;
        }
        if let Some(entity) = self.cols.entities[idx].as_ref() {
            crate::util::prefetch::prefetch(entity);
        }
    }

    /// [`Self::warm`] for the object at `slot`, for a commit or turn that
    /// takes it for writing. Sim-scale, results unchanged: it reads no entity,
    /// counts as no lookup and leaves the focus alone.
    #[inline]
    pub(crate) fn warm_at_slot(&self, slot: EntitySlot) {
        if !crate::util::prefetch::ENABLED || !self.slot_matches(slot) {
            return;
        }
        let idx = slot.index();
        if self.cols.sleep[idx].wake_at != 0 {
            return;
        }
        if let Some(entity) = self.cols.entities[idx].as_ref() {
            crate::util::prefetch::prefetch(entity);
        }
    }

    /// [`Self::warm`] using an optional cached generational `EntitySlot` hint,
    /// falling back to `slot_of` without incrementing lookup counters or
    /// modifying focus.
    #[inline]
    pub(crate) fn warm_with_slot_hint(&self, hint: Option<EntitySlot>, stable_id: u64) {
        if !crate::util::prefetch::ENABLED {
            return;
        }
        if let Some(slot) = hint
            && self.slot_matches(slot)
        {
            let idx = slot.index();
            if self.cols.sleep[idx].wake_at == 0
                && let Some(entity) = self.cols.entities[idx].as_ref()
            {
                crate::util::prefetch::prefetch(entity);
            }
            return;
        }
        self.warm(stable_id);
    }

    /// Ask the processor to start loading the dense sleep cell and, with
    /// `stage`, the dense stage column for a planned steady count
    /// ([`Self::count_visit_and_tick_stage_at_slot`]). Sim-scale, results
    /// unchanged: reads no entity, counts as no lookup and leaves focus alone.
    #[cfg(test)]
    #[inline]
    pub(crate) fn warm_steady_count_at(&self, slot: EntitySlot, stage: bool) {
        if !crate::util::prefetch::ENABLED || !self.slot_matches(slot) {
            return;
        }
        let idx = slot.index();
        crate::util::prefetch::prefetch(&self.cols.sleep[idx]);
        if stage {
            crate::util::prefetch::prefetch(self.cols.hot.stage_ref(idx));
        }
    }

    /// Ask the processor to start loading what a planned move of the object
    /// at `slot` most often writes (`movement::parallel_pass`'s commit): the
    /// fields [`GameEntity::warm_movement_writes`] names. Sim-scale, results
    /// unchanged: it reads no entity, counts as no lookup and leaves the focus
    /// alone.
    #[inline]
    pub(crate) fn warm_movement_at(&self, slot: EntitySlot) {
        if !crate::util::prefetch::ENABLED || !self.slot_matches(slot) {
            return;
        }
        let idx = slot.index();
        crate::util::prefetch::prefetch(self.cols.hot.body_facing_ref(idx));
        if let Some(entity) = self.cols.entities[idx].as_ref() {
            entity.warm_movement_writes();
        }
    }

    /// Mark `stable_id` quiet until its next mutable hand-out.
    #[cfg(test)]
    pub(crate) fn set_quiet(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.marks |= QUIET;
        }
    }

    /// Direct-slot resting mark publication for [`crate::sim::world::steady_ai::mark_resting_after_pass`].
    /// Only updates cache mark bits — does not mutate game state or stamp `written`.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn publish_resting_marks_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        quiet: Option<bool>,
        steady: bool,
        quiet_impossible: bool,
        steady_impossible: bool,
        steady_summary: Option<SteadySummary>,
    ) {
        let mut bits = 0u8;
        if let Some(locomotor_rests) = quiet {
            bits |= QUIET;
            if locomotor_rests {
                bits |= LOCOMOTOR_RESTS;
            }
        } else if quiet_impossible {
            bits |= QUIET_IMPOSSIBLE;
        }
        if steady {
            bits |= STEADY;
        } else if steady_impossible {
            bits |= STEADY_IMPOSSIBLE;
        }
        if bits == 0 {
            return;
        }
        let idx = if self.slot_matches(slot) {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            slot.index()
        } else if let Some(idx) = self.slot(stable_id) {
            idx as usize
        } else {
            return;
        };
        self.cols.sleep[idx].marks |= bits;
        if steady && let Some(summary) = steady_summary {
            self.cols.steady_summaries[idx] = summary;
        }
    }

    /// Direct-slot `SteadySummary` read without hashing `stable_id` or loading
    /// the cold `GameEntity`.
    #[inline]
    pub(crate) fn steady_summary_at(&self, slot: EntitySlot) -> SteadySummary {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.steady_summaries[slot.index()]
    }

    /// Direct-slot check for `QUIET_IMPOSSIBLE` without hashing `stable_id`.
    #[inline]
    pub(crate) fn is_quiet_impossible_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.sleep[slot.index()].marks & QUIET_IMPOSSIBLE != 0
    }

    /// Direct-slot check for `STEADY_IMPOSSIBLE` without hashing `stable_id`.
    #[inline]
    pub(crate) fn is_steady_impossible_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.sleep[slot.index()].marks & STEADY_IMPOSSIBLE != 0
    }

    /// Whether `stable_id`'s ground Process may take the resting fast path.
    #[inline]
    pub(crate) fn is_locomotor_resting(&self, stable_id: u64) -> bool {
        self.cell(stable_id)
            .is_some_and(|cell| cell.marks & LOCOMOTOR_RESTS != 0)
    }

    /// Direct-slot check for `LOCOMOTOR_RESTS` without hashing `stable_id`.
    #[inline]
    pub(crate) fn is_locomotor_resting_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.sleep[slot.index()].marks & LOCOMOTOR_RESTS != 0
    }

    /// Direct-slot check for `QUIET` without hashing `stable_id`.
    #[inline]
    pub(crate) fn is_quiet_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.sleep[slot.index()].marks & QUIET != 0
    }

    /// Whether `stable_id` is steady: its last turn left it so, and nothing
    /// has been handed it for writing since (`world::steady_ai`).
    #[inline]
    pub(crate) fn is_steady(&self, stable_id: u64) -> bool {
        self.cell(stable_id)
            .is_some_and(|cell| cell.marks & STEADY != 0)
    }

    /// Direct-slot check for `STEADY` without hashing `stable_id`.
    #[inline]
    pub(crate) fn is_steady_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.sleep[slot.index()].marks & STEADY != 0
    }

    #[inline]
    pub(crate) fn traffic_wait_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot));
        self.cols.sleep[slot.index()].marks & WAITING_IN_TRAFFIC != 0
    }

    #[inline]
    pub(crate) fn mark_traffic_wait(&mut self, slot: EntitySlot) {
        debug_assert!(self.slot_matches(slot));
        self.cols.sleep[slot.index()].marks |= WAITING_IN_TRAFFIC;
    }

    /// Direct-slot owner read without hashing `stable_id`.
    #[inline]
    pub(crate) fn owner_at(&self, slot: EntitySlot) -> InternedId {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.owners[slot.index()]
    }

    /// Direct-slot category read without hashing `stable_id`.
    #[inline]
    pub(crate) fn category_at(&self, slot: EntitySlot) -> EntityCategory {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.categories[slot.index()]
    }

    /// Mark `stable_id` steady until its next mutable hand-out.
    #[cfg(test)]
    pub(crate) fn set_steady(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.marks |= STEADY;
        }
    }

    /// How many objects are asleep.
    pub(crate) fn sleeping_count(&self) -> usize {
        self.cols
            .sleep
            .iter()
            .filter(|cell| cell.wake_at != 0)
            .count()
    }

    /// `stable_id`'s sleep cell as the store reads it.
    #[inline]
    fn cell(&self, stable_id: u64) -> Option<SleepCell> {
        Some(self.cols.sleep[self.slot(stable_id)? as usize])
    }

    /// `stable_id`'s sleep cell for writing, stamped with the pass.
    #[inline]
    fn cell_mut(&mut self, stable_id: u64) -> Option<&mut SleepCell> {
        let slot = self.slot(stable_id)? as usize;
        self.note_slot_write(slot);
        let cell = &mut self.cols.sleep[slot];
        cell.written = self.pass;
        Some(cell)
    }

    /// Clear `slot`'s sleep mark and turn marks and settle any owed visits
    /// directly onto the dense `MissionCom` column without touching the cold
    /// `GameEntity` record; stamp it with the pass.
    #[inline]
    fn wake_slot(&mut self, slot: usize) {
        self.note_slot_write(slot);
        let owed = self.cols.sleep[slot].wake(self.pass);
        self.cols.steady_summaries[slot] = SteadySummary::default();
        if owed == 0 {
            return;
        }
        // Waking is not a hand-out: no note in the touch logs.
        self.cols.hot.mission_mut(slot).add_owed_ai_visits(owed);
    }

    /// Clear `slot`'s sleep and `QUIET`/`LOCOMOTOR_RESTS` marks while
    /// preserving `STEADY`, `QUIET_IMPOSSIBLE`, `STEADY_IMPOSSIBLE`, and
    /// `steady_summaries[slot]`, settling any owed visits directly onto the
    /// dense `MissionCom` column.
    #[inline]
    fn wake_slot_preserving_steady(&mut self, slot: usize) {
        self.note_slot_write(slot);
        let owed = self.cols.sleep[slot].wake_preserving_steady(self.pass);
        if owed == 0 {
            return;
        }
        self.cols.hot.mission_mut(slot).add_owed_ai_visits(owed);
    }

    /// A new slot's cell: awake, unmarked, written this pass.
    fn fresh_cell(&self) -> SleepCell {
        SleepCell {
            written: self.pass,
            ..SleepCell::default()
        }
    }

    /// How many mutable hand-outs the store has made (test builds only).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn hand_outs(&self) -> u64 {
        self.touched.hand_outs()
    }

    /// How many lookups by id the store has answered, and how many of them
    /// through the id index rather than the focused slot (test builds only).
    #[cfg(any(test, feature = "test-support"))]
    pub fn lookups_for_test(&self) -> (u64, u64) {
        let count = |counter: &std::sync::atomic::AtomicU64| {
            counter.load(std::sync::atomic::Ordering::Relaxed)
        };
        (count(&self.lookups[0]), count(&self.lookups[1]))
    }

    /// Create an empty store.
    pub fn new() -> Self {
        Self {
            cols: Columns::default(),
            // An empty store holds no id.
            focus: (0, None),
            #[cfg(any(test, feature = "test-support"))]
            lookups: Default::default(),
            touched: TouchLogs::everything(),
            blocker_changes: Default::default(),
            looks: TouchLogs::everything(),
            detached: false,
            pass: 0,
            owner_changes: 0,
            removals: 0,
            insertions: 0,
            airborne_generation: 0,
            death_begins: 0,
            defer_compaction: false,
            visit_guard_slot: usize::MAX,
            visit_other_written: false,
        }
    }

    /// Monotonic counter bumped whenever [`Self::change_owner`] transfers an
    /// entity to a different owner.
    #[inline]
    pub const fn owner_changes(&self) -> u64 {
        self.owner_changes
    }

    /// Monotonic counter bumped whenever [`Self::remove`] removes a live
    /// entity.
    #[inline]
    pub(crate) const fn removals(&self) -> u64 {
        self.removals
    }

    /// Monotonic counter bumped whenever [`Self::insert_with_hot`] inserts or
    /// replaces an entity.
    #[inline]
    pub(crate) const fn insertions(&self) -> u64 {
        self.insertions
    }

    /// Monotonic counter bumped whenever `cols.airborne` membership changes.
    #[inline]
    pub(crate) const fn airborne_generation(&self) -> u64 {
        self.airborne_generation
    }

    /// Monotonic counter bumped whenever an entity enters its death sequence.
    #[inline]
    pub(crate) const fn death_begins(&self) -> u64 {
        self.death_begins
    }

    /// Note that an entity entered its death sequence so Phase 4a invalidates
    /// cached area-damage snapshots even while a corpse stays in the store.
    #[inline]
    pub(crate) fn note_death_begin(&mut self) {
        self.death_begins = self.death_begins.wrapping_add(1);
    }

    /// The empty store a presentation copy of the world holds in place of
    /// the objects (`Simulation::presentation_copy`): drawing reads them
    /// from its presentation frame. Debug builds panic on a read of it, so a
    /// reader still reaching for the world's objects shows up in any draw.
    pub(crate) fn detached() -> Self {
        Self {
            detached: true,
            ..Self::new()
        }
    }

    /// Debug builds: refuse a read of a [`Self::detached`] store.
    #[inline]
    fn check_attached(&self) {
        debug_assert!(
            !self.detached,
            "read of the objects of a presentation copy of the world: read the presentation frame's records instead"
        );
    }

    /// Whether `slot` still refers to the same live entity (not removed,
    /// replaced, or shifted by compaction).
    #[inline]
    fn slot_matches(&self, slot: EntitySlot) -> bool {
        self.check_attached();
        self.cols.generations.get(slot.index()).copied().flatten() == Some(slot.generation())
    }

    /// Insert a fixture entity built via `GameEntity::test_default*` with
    /// default hot SoA components (health 100, facing 0), replacing one of
    /// the same id. Tests constructing custom health or facing should pass
    /// `(entity, hot)` to [`Self::insert_pair`] or [`Self::insert_with_hot_for_test`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn insert(&mut self, entity: GameEntity) -> u64 {
        let hot = HotRow::constructed(entity.construction_frame_hint(), 100);
        self.insert_with_hot(entity, hot)
    }

    /// Insert a `(GameEntity, HotRow)` pair returned by test constructors.
    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_pair(&mut self, pair: (GameEntity, HotRow)) -> u64 {
        self.insert_with_hot(pair.0, pair.1)
    }

    /// Insert an entity together with its explicitly initialized [`HotRow`]
    /// SoA components, replacing one of the same id. Returns its stable_id.
    pub(crate) fn insert_with_hot(&mut self, mut entity: GameEntity, hot: HotRow) -> u64 {
        self.insertions = self.insertions.wrapping_add(1);
        self.note_any_other_write();
        let id = entity.stable_id();
        // The pointer-expiry index reads a stored entity whole, whatever
        // was written to it outside the store.
        let _ = entity.note_names();
        self.touched.note(id, self.len());
        self.looks.note(id, self.len());
        let category = entity.category();
        let infantry = category == EntityCategory::Infantry;
        let owner = entity.owner();
        let foot = category.is_foot();
        // A replaced entity leaves its owner's list and the airborne set;
        // this one joins its owner's list, and the airborne set if the
        // tracker holds it.
        if let Some((key, entry)) = self.get(id).map(|replaced| {
            (
                (replaced.owner(), replaced.category()),
                airborne_entry(replaced),
            )
        }) {
            self.unlist_owned(id, key);
            if key.0 != owner {
                self.owner_changes = self.owner_changes.wrapping_add(1);
            }
            if let Some(entry) = entry {
                self.cols.airborne.remove(&entry);
                self.airborne_generation = self.airborne_generation.wrapping_add(1);
            }
        }
        self.list_owned(id, (owner, category));
        if let Some(entry) = airborne_entry(&entity) {
            self.cols.airborne.insert(entry);
            self.airborne_generation = self.airborne_generation.wrapping_add(1);
        }
        self.cols
            .anim_holders
            .extend(entity.held_anims().map(|anim| (anim, id)));
        let has_anim = u8::from(entity.animation.is_some());
        let entity = Some(entity);
        let cell = self.fresh_cell();
        let cols = &mut self.cols;
        let mut generation = cols.alloc_generation();
        let replaced_category = if let Some(&existing) = cols.slot_of.get(&id) {
            if generation == existing.generation() {
                generation = cols.alloc_generation();
            }
            let idx = existing.index();
            let old_cat = cols.categories[idx];
            let fresh = EntitySlot::new(existing.raw(), generation);
            cols.slot_of.insert(id, fresh);
            cols.generations[idx] = Some(generation);
            cols.entities[idx] = entity;
            cols.owners[idx] = owner;
            cols.categories[idx] = category;
            if cols.has_animation[idx] != 0 {
                cols.animated_count -= 1;
            }
            cols.has_animation[idx] = has_anim;
            cols.animated_count += usize::from(has_anim);
            cols.sleep[idx] = cell;
            cols.steady_summaries[idx] = SteadySummary::default();
            cols.hot.write_row(idx, hot);
            cols.layout_version = cols.layout_version.wrapping_add(1);
            Some(old_cat)
        } else if cols.ids.last().is_none_or(|&last| last < id) {
            let raw = cols.ids.len() as u32;
            cols.slot_of.insert(id, EntitySlot::new(raw, generation));
            cols.ids.push(id);
            cols.generations.push(Some(generation));
            cols.entities.push(entity);
            cols.owners.push(owner);
            cols.categories.push(category);
            cols.has_animation.push(has_anim);
            cols.animated_count += usize::from(has_anim);
            cols.sleep.push(cell);
            cols.steady_summaries.push(SteadySummary::default());
            cols.hot.push(hot);
            None
        } else {
            // An id below the newest: a fixture's, or a removed id stored again.
            let slot = cols.ids.partition_point(|&stored| stored < id);
            if cols.ids[slot] == id {
                cols.generations[slot] = Some(generation);
                cols.entities[slot] = entity;
                cols.owners[slot] = owner;
                cols.categories[slot] = category;
                if cols.has_animation[slot] != 0 {
                    cols.animated_count -= 1;
                }
                cols.has_animation[slot] = has_anim;
                cols.animated_count += usize::from(has_anim);
                cols.sleep[slot] = cell;
                cols.steady_summaries[slot] = SteadySummary::default();
                cols.hot.write_row(slot, hot);
                cols.slot_of
                    .insert(id, EntitySlot::new(slot as u32, generation));
                cols.layout_version = cols.layout_version.wrapping_add(1);
            } else {
                cols.ids.insert(slot, id);
                cols.generations.insert(slot, Some(generation));
                cols.entities.insert(slot, entity);
                cols.owners.insert(slot, owner);
                cols.categories.insert(slot, category);
                cols.has_animation.insert(slot, has_anim);
                cols.animated_count += usize::from(has_anim);
                cols.sleep.insert(slot, cell);
                cols.steady_summaries.insert(slot, SteadySummary::default());
                cols.hot.insert(slot, hot);
                self.reindex_from(slot);
            }
            None
        };
        self.refocus();
        if let Some(old_cat) = replaced_category {
            if old_cat != category {
                let cols = &mut self.cols;
                if old_cat == EntityCategory::Structure {
                    cols.building_registry.remove(id);
                }
                if old_cat == EntityCategory::Infantry {
                    self.remove_infantry_index(id);
                }
                let cols = &mut self.cols;
                if old_cat != EntityCategory::Structure && !foot {
                    cols.foot_registry.remove(id);
                }
                if category == EntityCategory::Structure {
                    cols.building_registry.insert_sorted(id);
                }
                if infantry {
                    cols.infantry_registry.insert_sorted(id);
                }
                if foot {
                    cols.foot_registry.insert_sorted(id);
                }
            }
        } else {
            let cols = &mut self.cols;
            cols.techno_registry.insert_sorted(id);
            if category == EntityCategory::Structure {
                cols.building_registry.insert_sorted(id);
            } else {
                if infantry {
                    cols.infantry_registry.insert_sorted(id);
                }
                if foot {
                    cols.foot_registry.insert_sorted(id);
                }
            }
        }
        self.blocker_changes
            .mark(self.cols.slot_of.get(&id).unwrap().index());
        id
    }

    /// Remove an entity by stable_id. Returns the removed entity if it existed.
    pub fn remove(&mut self, stable_id: u64) -> Option<GameEntity> {
        let slot = self.cols.slot_of.get(&stable_id)?.index();
        self.removals = self.removals.wrapping_add(1);
        self.wake_slot(slot);
        self.blocker_changes.mark(slot);
        self.cols.slot_of.remove(&stable_id);
        self.cols.generations[slot] = None;
        if self.cols.has_animation[slot] != 0 {
            self.cols.has_animation[slot] = 0;
            self.cols.animated_count -= 1;
        }
        self.refocus();
        let removed = self.cols.entities[slot].take();
        let removed_cat = removed.as_ref().map(|entity| entity.category());
        if let Some(entity) = &removed {
            self.unlist_owned(stable_id, (entity.owner(), entity.category()));
            if let Some(entry) = airborne_entry(entity) {
                self.cols.airborne.remove(&entry);
                self.airborne_generation = self.airborne_generation.wrapping_add(1);
            }
            for anim in entity.held_anims() {
                self.cols.anim_holders.remove(&(anim, stable_id));
            }
        }
        self.touched.note(stable_id, self.len());
        if removed_cat == Some(EntityCategory::Infantry) {
            self.remove_infantry_index(stable_id);
        }
        let cols = &mut self.cols;
        if removed_cat != Some(EntityCategory::Structure) {
            cols.foot_registry.remove(stable_id);
        }
        cols.techno_registry.remove(stable_id);
        if removed_cat == Some(EntityCategory::Structure) {
            cols.building_registry.remove(stable_id);
        }
        // Compact once a quarter of the slots are empty, unless compaction is
        // deferred across an active pass or delete drain.
        if !self.defer_compaction {
            let empty = cols.ids.len() - cols.slot_of.len();
            if empty >= 64 && empty * 4 >= cols.ids.len() {
                self.compact();
            }
        }
        removed
    }

    /// Defer automatic slot compaction during a pass or delete drain so cached
    /// `EntitySlot` handles remain stable until [`Self::compact_if_needed`].
    #[inline]
    pub(crate) fn set_defer_compaction(&mut self, defer: bool) {
        self.defer_compaction = defer;
    }

    /// Run slot compaction if tombstones exceed the quarter-full threshold.
    pub(crate) fn compact_if_needed(&mut self) {
        let empty = self.cols.ids.len() - self.cols.slot_of.len();
        if empty >= 64 && empty * 4 >= self.cols.ids.len() {
            self.compact();
        }
    }

    /// Monotonic counter bumped whenever existing `EntitySlot` handles may
    /// shift or regenerate (compaction, out-of-order insert, replacement).
    #[inline]
    pub(crate) fn slot_layout_version(&self) -> u64 {
        self.cols.layout_version
    }

    /// The stored id of each slot, in ascending order. A removed entity's
    /// slot keeps its id until compaction drops the slot, so a table indexed
    /// by slot can check a slot it kept against this, and slot order is id
    /// order. Reading it counts no lookup.
    #[inline]
    pub(crate) fn slot_ids(&self) -> &[u64] {
        self.check_attached();
        &self.cols.ids
    }

    /// Drop the empty slots, keeping the order, and re-index. A slot's cell,
    /// generation, and stamp move with it.
    fn compact(&mut self) {
        self.note_any_other_write();
        let cols = &mut self.cols;
        let mut kept = 0;
        for slot in 0..cols.ids.len() {
            if cols.generations[slot].is_some() {
                if kept == slot {
                    kept += 1;
                    continue;
                }
                cols.ids.swap(kept, slot);
                cols.generations.swap(kept, slot);
                cols.owners.swap(kept, slot);
                cols.categories.swap(kept, slot);
                cols.has_animation.swap(kept, slot);
                cols.sleep.swap(kept, slot);
                cols.steady_summaries.swap(kept, slot);
                cols.hot.swap(kept, slot);
                kept += 1;
            }
        }
        cols.ids.truncate(kept);
        cols.generations.truncate(kept);
        // Preserve the same order while moving the large records only once.
        cols.entities.retain(Option::is_some);
        debug_assert_eq!(cols.entities.len(), kept);
        cols.owners.truncate(kept);
        cols.categories.truncate(kept);
        cols.has_animation.truncate(kept);
        cols.sleep.truncate(kept);
        cols.steady_summaries.truncate(kept);
        cols.hot.truncate(kept);
        self.reindex_from(0);
    }

    /// Re-point the index at every stored slot from `first` on.
    fn reindex_from(&mut self, first: usize) {
        let cols = &mut self.cols;
        cols.layout_version = cols.layout_version.wrapping_add(1);
        for slot in first..cols.ids.len() {
            if let Some(generation) = cols.generations[slot] {
                cols.slot_of
                    .insert(cols.ids[slot], EntitySlot::new(slot as u32, generation));
            }
        }
        self.refocus();
    }

    /// Remember `stable_id`'s slot, so lookups of it skip the id index until
    /// another id is focused. For the object whose turn it is; an id the
    /// store does not hold is remembered as absent. No lookup's answer
    /// changes.
    pub(crate) fn focus(&mut self, stable_id: u64) {
        // Every writer of `slot_of` re-reads the focused slot, so focusing
        // the same id again has nothing to look up.
        if self.focus.0 == stable_id {
            return;
        }
        self.focus.0 = stable_id;
        self.refocus();
    }

    /// Return `stable_id`'s generational storage slot, using focus when matched.
    #[inline]
    pub(crate) fn focused_slot(&self, stable_id: u64) -> Option<EntitySlot> {
        self.slot_of(stable_id)
    }

    /// Look up `stable_id`'s checked generational [`EntitySlot`].
    #[inline]
    pub(crate) fn slot_of(&self, stable_id: u64) -> Option<EntitySlot> {
        self.slot_entry(stable_id)
    }

    /// Resolve `stable_id`'s live generational [`EntitySlot`], accepting an
    /// optional cached slot hint when its generation still matches so hot grid
    /// walks avoid hashing `stable_id`.
    #[inline]
    pub(crate) fn resolve_slot(
        &self,
        hint: Option<EntitySlot>,
        stable_id: u64,
    ) -> Option<EntitySlot> {
        self.check_attached();
        if let Some(slot) = hint
            && self.slot_matches(slot)
        {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            return Some(slot);
        }
        self.slot_entry(stable_id)
    }

    /// Look up `stable_id`'s owner using a generational slot hint when valid,
    /// avoiding id-index hashing and cold entity loads on hot grid scans.
    #[inline]
    pub(crate) fn owner_with_slot_hint(
        &self,
        hint: Option<EntitySlot>,
        stable_id: u64,
    ) -> Option<InternedId> {
        self.check_attached();
        if let Some(slot) = hint
            && self.slot_matches(slot)
        {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            let owner = self.cols.owners[idx];
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled()
                    || self.cols.entities[idx].as_ref().map(GameEntity::owner) == Some(owner),
                "the owner column disagrees with entity {stable_id}"
            );
            return Some(owner);
        }
        self.owner_of(stable_id)
    }

    /// Look up `stable_id`'s slot and cold entity using a generational slot
    /// hint when valid.
    #[inline]
    pub(crate) fn get_with_slot_hint(
        &self,
        hint: Option<EntitySlot>,
        stable_id: u64,
    ) -> Option<(EntitySlot, &GameEntity)> {
        if let Some(slot) = hint
            && let Some(entity) = self.get_slot(slot)
        {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            return Some((slot, entity));
        }
        self.get_in_hot_slot(stable_id)
    }

    /// Direct dense slot access by table index, returning `(slot, stable_id)`
    /// if the slot currently holds a live entity. Avoids the `slot_of(id)` index
    /// lookups during full-store scans such as `mark_resting_after_pass`.
    #[inline]
    pub(crate) fn live_slot_at(&self, index: usize) -> Option<(EntitySlot, u64)> {
        let generation = (*self.cols.generations.get(index)?)?;
        let id = self.cols.ids[index];
        Some((EntitySlot::new(index as u32, generation), id))
    }

    /// Whether `slot` still refers to the same live entity.
    #[cfg(test)]
    #[inline]
    pub(crate) fn is_live_slot(&self, slot: EntitySlot) -> bool {
        self.slot_matches(slot)
    }

    /// Return the `stable_id` stored at `slot` if its generation still matches.
    #[cfg(test)]
    #[inline]
    pub(crate) fn id_at_slot(&self, slot: EntitySlot) -> Option<u64> {
        self.slot_matches(slot).then(|| self.cols.ids[slot.index()])
    }

    /// Reuse-checked immutable lookup by generational [`EntitySlot`] alone.
    #[inline]
    pub(crate) fn get_slot(&self, slot: EntitySlot) -> Option<&GameEntity> {
        self.slot_matches(slot)
            .then(|| self.cols.entities[slot.index()].as_ref())
            .flatten()
    }

    /// Reuse-checked mutable lookup by generational [`EntitySlot`] alone.
    #[cfg(test)]
    #[inline]
    pub(super) fn get_slot_mut(&mut self, slot: EntitySlot) -> Option<&mut GameEntity> {
        if !self.slot_matches(slot) {
            return None;
        }
        let idx = slot.index();
        let stable_id = self.cols.ids[idx];
        self.note_hand_out(stable_id, idx);
        self.wake_slot(idx);
        self.cols.entities[idx].as_mut()
    }

    /// Focus `stable_id` at a known `slot`, skipping the id-index hash lookup
    /// when `slot` still matches its live generation.
    #[inline]
    pub(crate) fn focus_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        if self.focus.0 == stable_id {
            return;
        }
        if self.slot_matches(slot) {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            self.focus = (stable_id, Some(slot));
            return;
        }
        self.focus(stable_id);
    }

    /// Direct-slot immutable lookup of `stable_id`, skipping the id-index hash
    /// lookup when `slot` still matches its live generation.
    #[inline]
    pub(crate) fn get_at_slot(
        &self,
        slot: EntitySlot,
        stable_id: u64,
    ) -> Option<(EntitySlot, &GameEntity)> {
        if let Some(entity) = self.get_slot(slot) {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            return Some((slot, entity));
        }
        self.get_in_hot_slot(stable_id)
    }

    /// Re-read the focused id's slot after a write to `slot_of`.
    fn refocus(&mut self) {
        self.focus.1 = self.cols.slot_of.get(&self.focus.0).copied();
    }

    /// `stable_id`'s generational storage slot, if it is stored: the focused
    /// id's without the id index. Debug builds check the focused slot against
    /// the index (the live-read check).
    #[inline]
    fn slot_entry(&self, stable_id: u64) -> Option<EntitySlot> {
        self.check_attached();
        #[cfg(any(test, feature = "test-support"))]
        self.lookups[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if self.focus.0 != stable_id {
            #[cfg(any(test, feature = "test-support"))]
            self.lookups[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return self.cols.slot_of.get(&stable_id).copied();
        }
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self.focus.1 == self.cols.slot_of.get(&stable_id).copied(),
            "the focused slot disagrees with the id index for entity {stable_id}"
        );
        self.focus.1
    }

    /// `stable_id`'s raw storage slot index, if stored.
    #[inline]
    fn slot(&self, stable_id: u64) -> Option<u32> {
        self.slot_entry(stable_id).map(EntitySlot::raw)
    }

    /// The stored entities in ascending stable_id order, with their ids.
    fn stored(&self) -> Stored<'_> {
        self.check_attached();
        Stored {
            ids: self.cols.ids.iter(),
            entities: self.cols.entities.iter(),
            remaining: self.cols.slot_of.len(),
        }
    }

    /// Clear all RadioClass-style live contacts involving `stable_id`.
    ///
    /// Idempotent. Safe if `stable_id` is absent.
    pub fn clear_radio_contacts_for(&mut self, stable_id: u64) {
        // The walk below writes every entity.
        self.wake_all();
        let stored = self.len();
        self.touched.note(stable_id, stored);
        if let Some(slot) = self.cols.slot_of.get(&stable_id) {
            self.blocker_changes.mark(slot.index());
        }
        for (index, entity) in self.cols.entities.iter_mut().enumerate() {
            let Some(entity) = entity.as_mut() else {
                continue;
            };
            if entity.has_live_contact_with(stable_id)
                || entity.seldom.tether.partner() == Some(stable_id)
            {
                self.blocker_changes.mark(index);
                self.touched.note(entity.stable_id(), stored);
            }
            entity.clear_live_contact_with(stable_id);
            // Drop a dangling tether to the departing entity (the BREAK
            // cascade a limbo'd dock partner would otherwise miss).
            entity.forget_tether(stable_id);
            if entity.stable_id() == stable_id {
                entity.seldom.radio_contacts.clear_all();
                entity.release_tether();
            }
        }
    }

    /// Look up an entity by stable_id (immutable).
    #[inline]
    pub fn get(&self, stable_id: u64) -> Option<&GameEntity> {
        let slot = self.slot(stable_id)?;
        self.cols.entities[slot as usize].as_ref()
    }

    /// `stable_id`'s owner, read from the owner column without touching the
    /// entity. Debug builds check it against the entity (the live-read check).
    #[inline]
    pub(crate) fn owner_of(&self, stable_id: u64) -> Option<InternedId> {
        let slot = self.slot(stable_id)? as usize;
        let owner = self.cols.owners[slot];
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self.cols.entities[slot].as_ref().map(GameEntity::owner) == Some(owner),
            "the owner column disagrees with entity {stable_id}"
        );
        Some(owner)
    }

    /// `stable_id`'s category, read from the category column without touching
    /// the entity. Debug builds check it against the entity (the live-read
    /// check).
    #[inline]
    pub(crate) fn category_of(&self, stable_id: u64) -> Option<EntityCategory> {
        let slot = self.slot(stable_id)? as usize;
        let category = self.cols.categories[slot];
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self.cols.entities[slot]
                    .as_ref()
                    .map(GameEntity::category)
                    == Some(category),
            "the category column disagrees with entity {stable_id}"
        );
        Some(category)
    }

    /// `stable_id`'s entity and the slot it is stored in. Slots stay put
    /// while the store is borrowed, so tables built under one borrow may
    /// index by them; every slot is below [`Self::slot_count`].
    #[cfg(test)]
    pub(crate) fn get_in_slot(&self, stable_id: u64) -> Option<(usize, &GameEntity)> {
        let slot = self.slot(stable_id)? as usize;
        Some((slot, self.cols.entities[slot].as_ref()?))
    }

    /// `stable_id`'s generational storage slot and cold entity record in one lookup.
    #[inline]
    pub(crate) fn get_in_hot_slot(&self, stable_id: u64) -> Option<(EntitySlot, &GameEntity)> {
        let slot = self.slot_entry(stable_id)?;
        Some((slot, self.cols.entities[slot.index()].as_ref()?))
    }

    /// The hot SoA components stored at `slot`.
    #[inline]
    pub(crate) fn hot_at(&self, slot: EntitySlot) -> HotRow {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.hot.row(slot.index())
    }

    /// Read one hot SoA column at `slot` without touching the other columns.
    #[inline]
    fn read_col_at<T>(
        &self,
        slot: EntitySlot,
        from_cols: impl FnOnce(&HotComponents, usize) -> T,
    ) -> T {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        from_cols(&self.cols.hot, slot.index())
    }

    /// Read one hot SoA column for `stable_id` without touching the other
    /// columns.
    #[inline]
    fn read_col_of<T>(
        &self,
        stable_id: u64,
        from_cols: impl FnOnce(&HotComponents, usize) -> T,
    ) -> Option<T> {
        let slot = self.slot(stable_id)? as usize;
        Some(from_cols(&self.cols.hot, slot))
    }

    /// Single-column `BodyFrameCounter` read at `slot` without loading the
    /// other hot SoA columns.
    #[inline]
    pub(crate) fn body_frame_counter_at(&self, slot: EntitySlot) -> BodyFrameCounter {
        self.read_col_at(slot, HotComponents::body_frame_counter)
    }

    /// Single-column `UnitFiringCounter` read at `slot`.
    #[inline]
    pub(crate) fn unit_firing_counter_at(&self, slot: EntitySlot) -> UnitFiringCounter {
        self.read_col_at(slot, HotComponents::unit_firing_counter)
    }

    /// Single-column `UnitDeathCounter` read at `slot`.
    #[inline]
    pub(crate) fn unit_death_counter_at(&self, slot: EntitySlot) -> UnitDeathCounter {
        self.read_col_at(slot, HotComponents::unit_death_counter)
    }

    /// Single-column `EstimatedHealth` read at `slot`.
    #[inline]
    pub(crate) fn estimated_health_at(&self, slot: EntitySlot) -> EstimatedHealth {
        self.read_col_at(slot, HotComponents::estimated_health)
    }

    /// Single-column `TurretRotationLatch` read at `slot`.
    #[inline]
    pub(crate) fn turret_rotation_latch_at(&self, slot: EntitySlot) -> TurretRotationLatch {
        self.read_col_at(slot, HotComponents::turret_rotation_latch)
    }

    /// Single-column `LastFireFrame` read at `slot`.
    #[inline]
    pub(crate) fn last_fire_frame_at(&self, slot: EntitySlot) -> LastFireFrame {
        self.read_col_at(slot, HotComponents::last_fire_frame)
    }

    /// Single-column `TurretAnimCounter` read at `slot`.
    #[cfg(test)]
    #[inline]
    pub(crate) fn turret_anim_frame_at(&self, slot: EntitySlot) -> TurretAnimCounter {
        self.read_col_at(slot, HotComponents::turret_anim_frame)
    }

    /// Single-column `TurretRotateLatch` read at `slot`.
    #[inline]
    pub(crate) fn turret_rotate_latch_at(&self, slot: EntitySlot) -> TurretRotateLatch {
        self.read_col_at(slot, HotComponents::turret_rotate_latch)
    }

    /// Single-column `AirstrikeTintState` read at `slot`.
    #[inline]
    pub(crate) fn airstrike_tint_at(&self, slot: EntitySlot) -> AirstrikeTintState {
        self.read_col_at(slot, HotComponents::airstrike_tint)
    }

    /// Single-column `MoverFacts` read at `slot`.
    #[inline]
    pub(crate) fn mover_facts_at(&self, slot: EntitySlot) -> MoverFacts {
        self.read_col_at(slot, HotComponents::mover_facts)
    }

    /// Single-column `MoveSoundState` read at `slot`.
    #[inline]
    pub(crate) fn move_sound_at(&self, slot: EntitySlot) -> MoveSoundState {
        self.read_col_at(slot, HotComponents::move_sound)
    }

    /// Single-column `PassiveScan` read at `slot`.
    #[inline]
    pub(crate) fn passive_scan_at(&self, slot: EntitySlot) -> PassiveScan {
        self.read_col_at(slot, HotComponents::passive_scan)
    }

    /// Single-column `Foot+0x6B6` occupation enable read at `slot`.
    #[inline]
    pub(crate) fn foot_occupation_enabled_at(&self, slot: EntitySlot) -> bool {
        self.read_col_at(slot, HotComponents::foot_occupation_enabled)
            .get()
    }

    /// Single-column `Foot+0x6B4` transient ion-blast draw lift read at `slot`.
    #[inline]
    pub(crate) fn ion_blast_lift_pixels_at(&self, slot: EntitySlot) -> i8 {
        self.read_col_at(slot, HotComponents::ion_blast_lift)
    }

    /// Single-column `Techno+0xF0` flash countdown read at `slot`.
    #[inline]
    pub(crate) fn flashing_at(&self, slot: EntitySlot) -> Flashing {
        self.read_col_at(slot, HotComponents::flashing)
    }

    /// Single-column `StageClass` (`Techno+0xF8..+0x110`) read at `slot`.
    #[inline]
    pub(crate) fn stage_at(&self, slot: EntitySlot) -> StageClass {
        self.read_col_at(slot, HotComponents::stage)
    }

    /// Single-column `RearmTimer` read at `slot`.
    #[inline]
    pub(crate) fn rearm_timer_at(&self, slot: EntitySlot) -> RearmTimer {
        self.read_col_at(slot, HotComponents::rearm_timer)
    }

    /// Single-column `FacingClass` body facing read at `slot`.
    #[inline]
    pub(crate) fn body_facing_at(&self, slot: EntitySlot) -> FacingClass {
        self.read_col_at(slot, HotComponents::body_facing)
    }

    /// Single-column body facing current 16-bit direction read at `slot`.
    #[inline]
    pub(crate) fn body_facing_current_at(&self, slot: EntitySlot, frame: u32) -> u16 {
        self.body_facing_at(slot).current(frame)
    }

    /// Single-column `TarCom` read at `slot`.
    #[inline]
    pub(crate) fn attack_target_at(&self, slot: EntitySlot) -> TarCom {
        self.read_col_at(slot, HotComponents::attack_target)
    }

    /// Snapshot of `stable_id`'s hot per-frame SoA components.
    #[inline]
    pub fn hot_of(&self, stable_id: u64) -> Option<HotRow> {
        let slot = self.slot(stable_id)?;
        Some(self.cols.hot.row(slot as usize))
    }

    /// `stable_id`'s `BodyFrameCounter` (`FootClass+0x538`).
    #[inline]
    pub fn body_frame_counter(&self, stable_id: u64) -> Option<BodyFrameCounter> {
        self.read_col_of(stable_id, HotComponents::body_frame_counter)
    }

    /// `stable_id`'s `UnitFiringCounter` (`UnitClass+0x6C0`).
    #[inline]
    pub fn unit_firing_counter(&self, stable_id: u64) -> Option<UnitFiringCounter> {
        self.read_col_of(stable_id, HotComponents::unit_firing_counter)
    }

    /// `stable_id`'s `UnitDeathCounter` (`UnitClass+0x6D8`).
    #[inline]
    pub fn unit_death_counter(&self, stable_id: u64) -> Option<UnitDeathCounter> {
        self.read_col_of(stable_id, HotComponents::unit_death_counter)
    }

    /// `stable_id`'s `EstimatedHealth` (`Object+0x70`).
    #[inline]
    pub fn estimated_health(&self, stable_id: u64) -> Option<EstimatedHealth> {
        self.read_col_of(stable_id, HotComponents::estimated_health)
    }

    /// `stable_id`'s `TurretRotationLatch` (`UnitClass+0x6AF`).
    #[inline]
    pub(crate) fn turret_rotation_latch(&self, stable_id: u64) -> Option<TurretRotationLatch> {
        self.read_col_of(stable_id, HotComponents::turret_rotation_latch)
    }

    /// `stable_id`'s `LastFireFrame` (`TechnoClass+0x120`).
    #[inline]
    pub fn last_fire_frame(&self, stable_id: u64) -> Option<LastFireFrame> {
        self.read_col_of(stable_id, HotComponents::last_fire_frame)
    }

    /// `stable_id`'s `TurretRotateLatch` (`TechnoClass+0x49C`).
    #[inline]
    pub(crate) fn turret_rotate_latch(&self, stable_id: u64) -> Option<TurretRotateLatch> {
        self.read_col_of(stable_id, HotComponents::turret_rotate_latch)
    }

    /// `stable_id`'s `AirstrikeTintState` (`Techno+0x1A8/+0x1B4/+0x1C0`).
    #[inline]
    pub fn airstrike_tint(&self, stable_id: u64) -> Option<AirstrikeTintState> {
        self.read_col_of(stable_id, HotComponents::airstrike_tint)
    }

    /// `stable_id`'s `MoverFacts`.
    #[inline]
    pub(crate) fn mover_facts(&self, stable_id: u64) -> Option<MoverFacts> {
        self.read_col_of(stable_id, HotComponents::mover_facts)
    }

    /// `stable_id`'s `MoveSoundState` (`Foot+0x53C/+0x540`).
    #[inline]
    pub fn move_sound(&self, stable_id: u64) -> Option<MoveSoundState> {
        self.read_col_of(stable_id, HotComponents::move_sound)
    }

    /// `stable_id`'s `PassiveScan` (`Techno+0x180/+0x188/+0x4FC/+0x50C`).
    #[inline]
    pub fn passive_scan(&self, stable_id: u64) -> Option<PassiveScan> {
        self.read_col_of(stable_id, HotComponents::passive_scan)
    }

    /// `stable_id`'s `ProduceCash` timer (`BuildingClass+0x6D0/+0x6D8`).
    #[inline]
    pub(crate) fn produce_cash(&self, stable_id: u64) -> Option<ProduceCash> {
        self.read_col_of(stable_id, HotComponents::produce_cash)
    }

    /// `stable_id`'s `TurretAnimCounter` (`TechnoClass+0x148`).
    #[inline]
    pub fn turret_anim_frame(&self, stable_id: u64) -> Option<TurretAnimCounter> {
        self.read_col_of(stable_id, HotComponents::turret_anim_frame)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cached_spatial_threat_for_test(&self, stable_id: u64) -> Option<i32> {
        self.cached_spatial_threat(stable_id)
    }

    /// `stable_id`'s `SpatialThreat` (`Techno+0x508`).
    #[inline]
    pub fn cached_spatial_threat(&self, stable_id: u64) -> Option<i32> {
        self.read_col_of(stable_id, HotComponents::cached_spatial_threat)?
            .get()
    }

    /// `stable_id`'s `Foot+0x6B6` occupation enable (`false` if absent).
    #[inline]
    pub fn foot_occupation_enabled(&self, stable_id: u64) -> bool {
        self.read_col_of(stable_id, HotComponents::foot_occupation_enabled)
            .is_some_and(OccupationEnable::get)
    }

    /// `stable_id`'s `Foot+0x6B4` transient ion-blast draw lift (`0` if absent).
    #[inline]
    pub fn ion_blast_lift_pixels(&self, stable_id: u64) -> i8 {
        self.read_col_of(stable_id, HotComponents::ion_blast_lift)
            .unwrap_or(0)
    }

    /// `stable_id`'s `Techno+0xF0` flash countdown.
    #[inline]
    pub fn flashing(&self, stable_id: u64) -> Option<Flashing> {
        self.read_col_of(stable_id, HotComponents::flashing)
    }

    /// `stable_id`'s native `StageClass` clock (`Techno+0xF8..+0x110`).
    #[inline]
    pub fn stage(&self, stable_id: u64) -> Option<StageClass> {
        self.read_col_of(stable_id, HotComponents::stage)
    }

    /// `stable_id`'s weapon rearm countdown.
    #[inline]
    pub fn rearm_timer(&self, stable_id: u64) -> Option<RearmTimer> {
        self.read_col_of(stable_id, HotComponents::rearm_timer)
    }

    /// `stable_id`'s primary body facing controller.
    #[inline]
    pub fn body_facing(&self, stable_id: u64) -> Option<FacingClass> {
        self.read_col_of(stable_id, HotComponents::body_facing)
    }

    /// `stable_id`'s body heading at `frame` (16-bit DirStruct).
    #[inline]
    pub fn body_facing_current(&self, stable_id: u64, frame: u32) -> Option<u16> {
        Some(self.body_facing(stable_id)?.current(frame))
    }

    /// `stable_id`'s body heading at `frame` using Ares's current formula.
    #[inline]
    pub fn body_facing_current_ares(&self, stable_id: u64, frame: u32) -> Option<u16> {
        Some(self.body_facing(stable_id)?.current_ares(frame))
    }

    /// `stable_id`'s body heading high byte at `frame`.
    #[inline]
    pub fn body_facing_byte(&self, stable_id: u64, frame: u32) -> Option<u8> {
        Some((self.body_facing(stable_id)?.current(frame) >> 8) as u8)
    }

    /// `stable_id`'s rounded 8-bit direction byte at `frame`.
    #[inline]
    pub(crate) fn body_facing_dir(&self, stable_id: u64, frame: u32) -> Option<u8> {
        Some(crate::util::direction_tables::round_facing16_to_8(
            self.body_facing(stable_id)?.current(frame),
        ))
    }

    /// `stable_id`'s attack target (`TarCom`).
    #[inline]
    pub fn attack_target(&self, stable_id: u64) -> Option<TarCom> {
        self.read_col_of(stable_id, HotComponents::attack_target)
    }

    /// `stable_id`'s held attack target kind, if present and non-null.
    #[inline]
    pub fn attack_target_of(&self, stable_id: u64) -> Option<TargetKind> {
        self.attack_target(stable_id)?.target()
    }

    /// `stable_id`'s native `StageClass` value (`+0xF8`).
    #[inline]
    pub fn construction_stage_value(&self, stable_id: u64) -> Option<i32> {
        self.stage(stable_id).map(|stage| stage.value())
    }

    /// `stable_id`'s infantry sprite `(doing, stage_value)` pose for SHP draw.
    #[inline]
    pub fn infantry_sprite_pose(&self, stable_id: u64) -> Option<(i32, i32)> {
        let (slot, entity) = self.get_in_hot_slot(stable_id)?;
        entity.infantry_sprite_pose(self.stage_at(slot))
    }

    /// `vt+0x37C IsUnderEMP` for `stable_id`, reading `emp` from `GameEntity`
    /// and `unit_death_counter` from the dense hot column.
    #[inline]
    pub fn is_under_emp(&self, stable_id: u64) -> bool {
        self.get_in_hot_slot(stable_id)
            .is_some_and(|(slot, entity)| entity.is_under_emp(self.unit_death_counter_at(slot)))
    }

    /// Firestorm 2.0 `Is_Immobilized` (`vt+0x2A4`) for `stable_id`.
    #[inline]
    pub fn is_immobilized(&self, stable_id: u64, frame: i32) -> bool {
        self.get_in_hot_slot(stable_id)
            .is_some_and(|(slot, entity)| {
                entity.is_immobilized(frame, self.unit_death_counter_at(slot))
            })
    }

    #[inline]
    pub fn body_frame_counter_mut(&mut self, stable_id: u64) -> Option<&mut BodyFrameCounter> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.body_frame_counter_mut(slot))
    }

    /// Direct-slot `BodyFrameCounter` mutator avoiding the id index and cold
    /// `GameEntity` loads when `slot` still matches its live generation.
    #[inline]
    pub(super) fn body_frame_counter_mut_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
    ) -> Option<&mut BodyFrameCounter> {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            self.cols.sleep[idx].wake_quiet_only(self.pass);
            return Some(self.cols.hot.body_frame_counter_mut(idx));
        }
        self.body_frame_counter_mut(stable_id)
    }

    /// Direct-slot `MoveSoundState` mutator avoiding the id index and cold
    /// `GameEntity` loads when `slot` still matches its live generation.
    #[inline]
    pub(super) fn move_sound_mut_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
    ) -> Option<&mut MoveSoundState> {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            self.cols.sleep[idx].wake_quiet_only(self.pass);
            return Some(self.cols.hot.move_sound_mut(idx));
        }
        self.move_sound_mut(stable_id)
    }

    #[inline]
    pub(super) fn unit_firing_counter_mut(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut UnitFiringCounter> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.unit_firing_counter_mut(slot))
    }

    #[inline]
    pub(super) fn unit_firing_counter_mut_if(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(UnitFiringCounter) -> bool,
    ) -> Option<&mut UnitFiringCounter> {
        if !admit(self.unit_firing_counter(stable_id)?) {
            return None;
        }
        self.unit_firing_counter_mut(stable_id)
    }

    #[inline]
    pub(super) fn unit_death_counter_mut(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut UnitDeathCounter> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.unit_death_counter_mut(slot))
    }

    #[inline]
    pub(super) fn estimated_health_mut(&mut self, stable_id: u64) -> Option<&mut EstimatedHealth> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.estimated_health_mut(slot))
    }

    /// Direct-slot recover of `stable_id`'s estimated health toward a
    /// prevalidated `actual_health` without loading the cold `GameEntity`.
    #[inline]
    pub(crate) fn apply_estimated_health_recover_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        actual_health: i32,
        binary_frame: u32,
    ) -> bool {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            debug_assert_eq!(self.cols.hot.health(idx).current(), actual_health);
            if !self
                .cols
                .hot
                .estimated_health(idx)
                .recovers(actual_health, binary_frame)
            {
                return false;
            }
            // Only `Greatest_Threat` scoring reads `estimated_health`, never
            // Phase 1 target/nav validity checks or Phase 3 `FireAnswers`
            // (same invariant as `debit_estimated_health`), so keep `written`.
            self.cols.sleep[idx].wake_quiet_keep_written();
            self.cols
                .hot
                .estimated_health_mut(idx)
                .recover(actual_health, binary_frame);
            return true;
        }
        self.recover_estimated_health(stable_id, binary_frame)
    }

    /// Techno6F9F6E's recover of `stable_id`'s estimated health toward its
    /// actual health at `binary_frame` (`EstimatedHealth::recover`), as the
    /// full AI visit makes it (`world::techno_ai`): when the estimate moves,
    /// a write that wakes the object. Whether it moved.
    pub(crate) fn recover_estimated_health_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        binary_frame: u32,
    ) -> bool {
        let actual_slot = if self.slot_matches(slot) {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            slot
        } else {
            let Some(found) = self.slot_of(stable_id) else {
                return false;
            };
            found
        };
        let actual_health = self.cols.hot.health(actual_slot.index()).current();
        self.apply_estimated_health_recover_at_slot(
            actual_slot,
            stable_id,
            actual_health,
            binary_frame,
        )
    }

    /// [`Self::recover_estimated_health_at_slot`] by id.
    pub(crate) fn recover_estimated_health(&mut self, stable_id: u64, binary_frame: u32) -> bool {
        let Some((slot, _)) = self.get_in_hot_slot(stable_id) else {
            return false;
        };
        self.recover_estimated_health_at_slot(slot, stable_id, binary_frame)
    }

    /// Take `estimate` off `stable_id`'s estimated health for a shot fired
    /// at it (`TechnoClass::FireAt`'s debit), waking it as every write does
    /// but leaving its stamp for the pass ([`Self::written_this_pass`]). Only
    /// target choice reads the estimate, never a fire decision against the
    /// object, so a shot leaves standing the decisions other shooters are
    /// offered against it (`combat::parallel_fire::FireAnswers`).
    pub(super) fn debit_estimated_health(&mut self, stable_id: u64, estimate: i32) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let slot = slot as usize;
        let written = self.cols.sleep[slot].written;
        let other_written = self.visit_other_written;
        self.wake_slot(slot);
        self.visit_other_written = other_written;
        self.cols.sleep[slot].written = written;
        self.cols.hot.estimated_health_mut(slot).debit(estimate);
    }

    #[inline]
    pub(super) fn turret_rotation_latch_mut(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut TurretRotationLatch> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.turret_rotation_latch_mut(slot))
    }

    #[inline]
    pub(super) fn last_fire_frame_mut(&mut self, stable_id: u64) -> Option<&mut LastFireFrame> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.last_fire_frame_mut(slot))
    }

    #[inline]
    pub(super) fn turret_rotate_latch_mut(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut TurretRotateLatch> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.turret_rotate_latch_mut(slot))
    }

    #[inline]
    pub(super) fn airstrike_tint_mut(&mut self, stable_id: u64) -> Option<&mut AirstrikeTintState> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.airstrike_tint_mut(slot))
    }

    #[inline]
    pub(super) fn airstrike_tint_mut_if(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(AirstrikeTintState) -> bool,
    ) -> Option<&mut AirstrikeTintState> {
        if !admit(self.airstrike_tint(stable_id)?) {
            return None;
        }
        self.airstrike_tint_mut(stable_id)
    }

    #[inline]
    pub(super) fn mover_facts_mut(&mut self, stable_id: u64) -> Option<&mut MoverFacts> {
        let slot = self.slot(stable_id)? as usize;
        self.note_entry_blocker_at(stable_id, slot);
        self.wake_slot(slot);
        Some(self.cols.hot.mover_facts_mut(slot))
    }

    #[inline]
    pub fn move_sound_mut(&mut self, stable_id: u64) -> Option<&mut MoveSoundState> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.move_sound_mut(slot))
    }

    #[inline]
    pub(super) fn passive_scan_mut(&mut self, stable_id: u64) -> Option<&mut PassiveScan> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.passive_scan_mut(slot))
    }

    #[inline]
    pub(super) fn produce_cash_mut(&mut self, stable_id: u64) -> Option<&mut ProduceCash> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.produce_cash_mut(slot))
    }

    #[inline]
    pub(super) fn turret_anim_frame_mut(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut TurretAnimCounter> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.turret_anim_frame_mut(slot))
    }

    #[inline]
    pub(super) fn cached_spatial_threat_mut(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut SpatialThreat> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.cached_spatial_threat_mut(slot))
    }

    /// Suspend `Foot+0x6B6` raw occupation writing while a mover carries `stable_id`.
    #[inline]
    pub(crate) fn suspend_foot_occupation(&mut self, stable_id: u64) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let idx = slot as usize;
        self.note_entry_blocker_at(stable_id, idx);
        self.wake_slot(idx);
        self.cols.hot.foot_occupation_enabled_mut(idx).suspend();
    }

    /// Direct-slot variant of [`Self::suspend_foot_occupation`] avoiding id hashing.
    #[inline]
    pub(crate) fn suspend_foot_occupation_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            self.note_entry_blocker_at(stable_id, idx);
            self.cols.sleep[idx].wake_quiet_only(self.pass);
            self.cols.hot.foot_occupation_enabled_mut(idx).suspend();
            return;
        }
        self.suspend_foot_occupation(stable_id);
    }

    /// Resume `Foot+0x6B6` raw occupation writing on arrival, warp, or new locomotor.
    #[inline]
    pub(crate) fn resume_foot_occupation(&mut self, stable_id: u64) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let idx = slot as usize;
        self.note_entry_blocker_at(stable_id, idx);
        self.wake_slot(idx);
        self.cols.hot.foot_occupation_enabled_mut(idx).resume();
    }

    /// IonBlast (`0x0053CF7F`) stores the ripple's signed pixel lift on `stable_id`.
    #[inline]
    pub(crate) fn lift_by_ion_blast(&mut self, stable_id: u64, pixels: i8) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let idx = slot as usize;
        self.wake_slot(idx);
        self.cols.hot.lift_by_ion_blast(idx, pixels);
    }

    /// FootAI (`0x004DAECA`) clears the transient draw lift if nonzero.
    #[inline]
    pub(crate) fn clear_ion_blast_lift(&mut self, stable_id: u64) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let idx = slot as usize;
        if self.cols.hot.ion_blast_lift(idx) == 0 {
            return;
        }
        self.wake_slot(idx);
        self.cols.hot.clear_ion_blast_lift(idx);
    }

    /// Direct-slot [`Self::clear_ion_blast_lift`] avoiding id-index hashing
    /// and cold entity loads.
    #[inline]
    pub(crate) fn clear_ion_blast_lift_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            if self.cols.hot.ion_blast_lift(idx) != 0 {
                self.cols.sleep[idx].wake_quiet_only(self.pass);
                self.cols.hot.clear_ion_blast_lift(idx);
            }
            return;
        }
        self.clear_ion_blast_lift(stable_id);
    }

    /// Direct-slot `+0x148` turret animation counter advance (`0x007370D5`).
    #[inline]
    pub(crate) fn advance_turret_anim_frame_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            self.cols.sleep[idx].wake_quiet_only(self.pass);
            self.cols.hot.turret_anim_frame_mut(idx).advance();
            return;
        }
        if let Some(counter) = self.turret_anim_frame_mut(stable_id) {
            counter.advance();
        }
    }

    /// Apply a precomputed Unit facing delta directly at `slot`, preserving
    /// exact wake and touch-log semantics of [`crate::sim::world::unit_post::apply_unit_facing`]
    /// while retaining `STEADY`/`QUIET_IMPOSSIBLE` (none of `ai_rests`,
    /// `quiet_impossible`, or `SteadySummary` reads hull/barrel facing or latch).
    #[inline]
    pub(crate) fn apply_pure_unit_facing_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        write: crate::sim::world::unit_post::PureFacingWrite,
    ) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            if write.facing_changed() {
                self.note_hand_out_without_expiry(stable_id, idx);
            }
            self.slot_commit(idx).apply_pure_unit_facing(write);
            return;
        }
        if write.facing_changed()
            && let Some((entity, body_facing)) = self.get_mut_with_body_facing(stable_id)
        {
            *body_facing = write.hull();
            entity.barrel_facing = write.barrel();
        }
        if write.latch_changed()
            && let Some(latch) = self.turret_rotation_latch_mut(stable_id)
        {
            latch.record_arc_latch(write.latch());
        }
    }

    /// Apply pure Phase 3 infantry deltas (fear decay, firing-latch clear,
    /// optional sequencer completion facing snap, and pure `Do_Action` doing +
    /// stage restart) directly at `slot` in one cold-record touch, preserving
    /// `STEADY`/`QUIET_IMPOSSIBLE` (none of those fields is read by `ai_rests`,
    /// `quiet_impossible`, or `SteadySummary`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_pure_infantry_turn_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        binary_frame: u32,
        decrement_fear: bool,
        clear_firing_latch: bool,
        snap_facing: Option<u8>,
        action: Option<(i32, i32)>,
    ) {
        if !decrement_fear && !clear_firing_latch && snap_facing.is_none() && action.is_none() {
            return;
        }
        let idx = if self.slot_matches(slot) {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            slot.index()
        } else {
            let Some(found) = self.slot(stable_id) else {
                return;
            };
            found as usize
        };
        self.note_hand_out_without_expiry(stable_id, idx);
        self.slot_commit(idx).apply_pure_infantry_turn(
            binary_frame,
            decrement_fear,
            clear_firing_latch,
            snap_facing,
            action,
        );
    }

    #[inline]
    pub(super) fn rearm_timer_mut(&mut self, stable_id: u64) -> Option<&mut RearmTimer> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.rearm_timer_mut(slot))
    }

    /// Borrow both the entity and its `RearmTimer` column disjointly.
    #[inline]
    pub(super) fn get_mut_with_rearm_timer(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut RearmTimer)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.rearm_timer_mut(slot)))
    }

    #[inline]
    pub(super) fn body_facing_mut(&mut self, stable_id: u64) -> Option<&mut FacingClass> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out_without_expiry(stable_id, slot);
        self.wake_slot(slot);
        Some(self.cols.hot.body_facing_mut(slot))
    }

    /// Borrow both the entity and its `FacingClass` column disjointly.
    #[inline]
    pub(super) fn get_mut_with_body_facing(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut FacingClass)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.body_facing_mut(slot)))
    }

    /// Borrow both the entity and its `TarCom` column disjointly, noting the
    /// hand-out in `ExpiryListeners` so pointer-expiry refreshes see new names.
    #[inline]
    pub(super) fn get_mut_with_attack_target(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut TarCom)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.attack_target_mut(slot)))
    }

    /// Borrow the entity, `TarCom`, and `PassiveScan` disjointly for target
    /// assignment admission.
    #[inline]
    pub(super) fn get_mut_with_target_and_passive_scan(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut TarCom, &mut PassiveScan)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        let (target, scan) = self.cols.hot.attack_target_and_passive_scan_mut(slot);
        Some((entity, target, scan))
    }

    #[inline]
    pub(super) fn flashing_mut(&mut self, stable_id: u64) -> Option<&mut Flashing> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.flashing_mut(slot))
    }

    /// `TechnoClass::Flash @ 0x006F9DD0` for a building or aircraft: starts the
    /// flash countdown unless disguised.
    pub(crate) fn flash_base(&mut self, stable_id: u64, frames: i32) {
        let hidden = self.get(stable_id).is_none_or(|entity| {
            entity
                .seldom
                .disguise
                .as_ref()
                .is_some_and(|disguise| disguise.is_disguised())
        });
        if !hidden && let Some(flashing) = self.flashing_mut(stable_id) {
            flashing.start(frames);
        }
    }

    /// Borrow both the entity and its `Flashing` column disjointly.
    #[inline]
    pub(super) fn get_mut_with_flashing(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut Flashing)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.flashing_mut(slot)))
    }

    /// Borrow both the entity and its `ProduceCash` column disjointly.
    #[inline]
    pub(super) fn get_mut_with_produce_cash(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut ProduceCash)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.produce_cash_mut(slot)))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn get_mut_with_passive_scan_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut PassiveScan)> {
        self.get_mut_with_passive_scan(stable_id)
    }

    /// Borrow both the entity and its `PassiveScan` column disjointly.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub(super) fn get_mut_with_passive_scan(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut PassiveScan)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.passive_scan_mut(slot)))
    }

    #[inline]
    pub(super) fn stage_mut(&mut self, stable_id: u64) -> Option<&mut StageClass> {
        let slot = self.slot(stable_id)? as usize;
        self.wake_slot(slot);
        Some(self.cols.hot.stage_mut(slot))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn get_mut_with_stage_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut StageClass)> {
        self.get_mut_with_stage(stable_id)
    }

    /// Borrow both the entity and its `StageClass` column disjointly.
    #[inline]
    pub(super) fn get_mut_with_stage(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut StageClass)> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.stage_mut(slot)))
    }

    /// Conditional dual entity + `StageClass` hand-out: entities `admit`
    /// refuses stay out of the touch logs and keep their resting marks.
    #[inline]
    pub(super) fn get_mut_if_with_stage(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(&GameEntity, StageClass) -> bool,
    ) -> Option<(&mut GameEntity, &mut StageClass)> {
        let slot = self.slot(stable_id)? as usize;
        let entity = self.cols.entities[slot].as_ref()?;
        let stage = self.cols.hot.stage(slot);
        if !admit(entity, stage) {
            return None;
        }
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        Some((entity, self.cols.hot.stage_mut(slot)))
    }

    /// Start a class action/control stage without altering independent FC/110 state.
    #[inline]
    pub(crate) fn restart_native_stage(&mut self, stable_id: u64, value: i32, now: i32, rate: i32) {
        if let Some(stage) = self.stage_mut(stable_id) {
            stage.restart(value, now, rate);
        }
    }

    /// Set the current `StageClass` value (`+0xF8`) without restarting its clock.
    #[inline]
    pub(crate) fn set_native_stage_value(&mut self, stable_id: u64, value: i32) {
        if let Some(stage) = self.stage_mut(stable_id) {
            stage.set_value(value);
        }
    }

    /// Advance `stable_id`'s `StageClass` clock directly in the dense column.
    #[cfg(test)]
    #[inline]
    pub(crate) fn tick_native_stage(&mut self, stable_id: u64, now: i32) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let idx = slot as usize;
        self.cols.sleep[idx].wake_quiet_only(self.pass);
        self.cols.hot.stage_mut(idx).advance(now)
    }

    /// Advance `stable_id`'s `StageClass` clock only when `advances(now)` holds
    /// and it is not a Structure, preserving `stage_step` wake semantics
    /// without touching the cold `GameEntity` or stamping `written`.
    #[inline]
    pub(crate) fn tick_non_building_stage_if_due(&mut self, stable_id: u64, now: i32) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let idx = slot as usize;
        if self.cols.categories[idx] == EntityCategory::Structure
            || !self.cols.hot.stage(idx).advances(now)
        {
            return;
        }
        self.cols.sleep[idx].wake_quiet_keep_written();
        self.cols.hot.stage_mut(idx).advance(now);
    }

    /// Begin a building body animation mode directly against `stable_id`'s
    /// `BuildingBody` and dense `StageClass`/`MissionCom` columns.
    pub(crate) fn begin_building_body(
        &mut self,
        stable_id: u64,
        mode: crate::sim::building_construction::BuildingBodyMode,
        now: i32,
    ) {
        if let Some((entity, mut hot)) = self.hot_slot_mut(stable_id) {
            let mission = hot.mission();
            entity.begin_building_body(hot.stage_mut(), mission, mode, now);
        }
    }

    /// Initialize a building's idle body directly against `stable_id`'s
    /// `BuildingBody` and dense `StageClass`.
    pub(crate) fn initialize_building_idle_body(&mut self, stable_id: u64, now: i32) {
        if let Some((entity, stage)) = self.get_mut_with_stage(stable_id) {
            entity.initialize_building_idle_body(stage, now);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn stage_mut_for_test(&mut self, stable_id: u64) -> Option<&mut StageClass> {
        self.stage_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_native_stage_value_for_test(&mut self, stable_id: u64, value: i32) {
        self.set_native_stage_value(stable_id, value);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install_native_stage_fixture(&mut self, stable_id: u64, stage: StageClass) {
        if let Some(slot) = self.stage_mut(stable_id) {
            *slot = stage;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_building_up_for_test(
        &mut self,
        stable_id: u64,
        entry: crate::sim::building_construction::BuildingUp,
        now: i32,
    ) {
        if let Some((entity, mut hot)) = self.hot_slot_mut(stable_id) {
            let (stage, mission) = hot.stage_and_mission_mut();
            entity.install_building_up(stage, mission, entry, now);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn finish_building_construction_for_test(&mut self, stable_id: u64) {
        if let Some((entity, mut hot)) = self.hot_slot_mut(stable_id) {
            let (stage, mission) = hot.stage_and_mission_mut();
            entity.finish_building_construction_for_test(stage, mission);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn body_frame_counter_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut BodyFrameCounter> {
        self.body_frame_counter_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn unit_firing_counter_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut UnitFiringCounter> {
        self.unit_firing_counter_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn unit_death_counter_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut UnitDeathCounter> {
        self.unit_death_counter_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn estimated_health_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut EstimatedHealth> {
        self.estimated_health_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn last_fire_frame_mut_for_test(&mut self, stable_id: u64) -> Option<&mut LastFireFrame> {
        self.last_fire_frame_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn turret_anim_frame_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut TurretAnimCounter> {
        self.turret_anim_frame_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn passive_scan_mut_for_test(&mut self, stable_id: u64) -> Option<&mut PassiveScan> {
        self.passive_scan_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn move_sound_mut_for_test(&mut self, stable_id: u64) -> Option<&mut MoveSoundState> {
        self.move_sound_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn airstrike_tint_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut AirstrikeTintState> {
        self.airstrike_tint_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_foot_occupation_enabled_for_test(&mut self, stable_id: u64, enabled: bool) {
        if enabled {
            self.resume_foot_occupation(stable_id);
        } else {
            self.suspend_foot_occupation(stable_id);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn lift_by_ion_blast_for_test(&mut self, stable_id: u64, pixels: i8) {
        self.lift_by_ion_blast(stable_id, pixels);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn flashing_mut_for_test(&mut self, stable_id: u64) -> Option<&mut Flashing> {
        self.flashing_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mover_facts_mut_for_test(&mut self, stable_id: u64) -> Option<&mut MoverFacts> {
        self.mover_facts_mut(stable_id)
    }

    /// Install object `stable_id`'s `OmniCrushResistant=` fact; false when
    /// the object is not stored.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_omni_crush_resistant_for_test(&mut self, stable_id: u64, value: bool) -> bool {
        self.mover_facts_mut(stable_id)
            .map(|facts| facts.set_omni_crush_resistant_for_test(value))
            .is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn turret_rotation_latch_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut TurretRotationLatch> {
        self.turret_rotation_latch_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn turret_rotate_latch_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut TurretRotateLatch> {
        self.turret_rotate_latch_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn cached_spatial_threat_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut SpatialThreat> {
        self.cached_spatial_threat_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn rearm_timer_mut_for_test(&mut self, stable_id: u64) -> Option<&mut RearmTimer> {
        self.rearm_timer_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn body_facing_mut_for_test(&mut self, stable_id: u64) -> Option<&mut FacingClass> {
        self.body_facing_mut(stable_id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn attack_target_mut_for_test(&mut self, stable_id: u64) -> Option<&mut TarCom> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        if let Some(entity) = self.cols.entities[slot].as_mut() {
            let _ = entity.note_names();
        }
        Some(self.cols.hot.attack_target_mut(slot))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_with_hot_for_test(&mut self, entity: GameEntity, hot: HotRow) -> u64 {
        self.insert_with_hot(entity, hot)
    }

    /// One more than the highest slot: [`Self::live_slot`] reads any below it.
    pub fn slot_count(&self) -> usize {
        self.cols.entities.len()
    }

    /// The live object in slot `index`, if any. Its owner and category come
    /// from dense columns, so a scan that skips most objects by owner or
    /// category never loads their records.
    #[inline]
    pub fn live_slot(&self, index: usize) -> Option<LiveSlot<'_>> {
        let (slot, _) = self.live_slot_at(index)?;
        Some(LiveSlot { store: self, slot })
    }

    /// Every live object in slot order ([`Self::live_slot`]), which is
    /// deterministic.
    pub fn live_slots(&self) -> impl Iterator<Item = LiveSlot<'_>> + '_ {
        (0..self.slot_count()).filter_map(|index| self.live_slot(index))
    }

    /// Mutate ordinary entity payload. Indexed identity is read through accessors;
    /// live ownership changes use the world lifecycle and `change_owner` below.
    /// Replacing a stored entity wholesale is unsupported: remove/insert through
    /// the owning lifecycle instead so its indexes and registrations are updated.
    pub fn get_mut(&mut self, stable_id: u64) -> Option<&mut GameEntity> {
        let slot = self.slot(stable_id)? as usize;
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        self.cols.entities[slot].as_mut()
    }

    /// Edit one actor when a fixture holds the store directly. A fixture's
    /// setters may store any id, so the entity is noted for the
    /// pointer-expiry index too ([`GameEntity::note_names`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn get_mut_for_test(&mut self, stable_id: u64) -> Option<&mut GameEntity> {
        let entity = self.get_mut(stable_id)?;
        let _ = entity.note_names();
        Some(entity)
    }

    /// `get_mut` for an entity `admit` accepts, which it reads first: one it
    /// refuses is not handed out, so it stays out of the touch logs. For walks
    /// that visit every entity and change few.
    pub(super) fn get_mut_if(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(&GameEntity) -> bool,
    ) -> Option<&mut GameEntity> {
        let slot = self.slot(stable_id)? as usize;
        // Read through a shared reference: only an admitted entity is
        // handed out and noted in the touch logs.
        if !admit(self.cols.entities[slot].as_ref()?) {
            return None;
        }
        self.note_hand_out(stable_id, slot);
        self.wake_slot(slot);
        self.cols.entities[slot].as_mut()
    }

    /// Direct-slot [`Self::with_non_expiry_mut_at_slot`] variant for pure Phase 2
    /// ground movement commits that preserve `ai_rests` and `quiet_impossible`
    /// when `preserve_steady` holds, keeping `STEADY`/`QUIET_IMPOSSIBLE` and
    /// syncing `SteadySummary::on_bridge` without a re-scan in
    /// `mark_resting_after_pass`.
    #[inline]
    pub(crate) fn with_steady_preserving_mut_at_slot<R>(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        preserve_steady: bool,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        f: impl FnOnce(&mut GameEntity) -> R,
    ) -> Option<R> {
        self.with_steady_preserving_mut_hot_at_slot(
            slot,
            stable_id,
            preserve_steady,
            terrain,
            |entity, _| f(entity),
        )
    }

    /// Direct-slot steady-preserving mutation handing out both the entity and
    /// its narrow non-expiry movement hot columns (`status`, `body_facing`)
    /// disjointly.
    #[inline]
    pub(crate) fn with_steady_preserving_mut_hot_at_slot<R>(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        preserve_steady: bool,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        f: impl FnOnce(&mut GameEntity, MovementHotMut<'_>) -> R,
    ) -> Option<R> {
        let idx = if self.slot_matches(slot) {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            slot.index()
        } else {
            self.slot(stable_id)? as usize
        };
        self.note_hand_out_without_expiry(stable_id, idx);
        if preserve_steady {
            self.wake_slot_preserving_steady(idx);
        } else {
            self.wake_slot(idx);
        }
        let entity = self.cols.entities[idx].as_mut()?;
        let track_pose = preserve_steady && self.cols.steady_summaries[idx].is_valid();
        let status_before = self.cols.hot.status(idx);
        let pose_before = track_pose.then(|| {
            (
                entity.position.rx(),
                entity.position.ry(),
                entity.position.sub_x(),
                entity.position.sub_y(),
                entity.position.exact_z_leptons(),
                status_before.on_bridge(),
            )
        });
        #[cfg(debug_assertions)]
        let was_unread = entity.names_unread();
        let out = f(entity, self.cols.hot.movement_hot_mut(idx));
        #[cfg(debug_assertions)]
        debug_assert_eq!(
            entity.names_unread(),
            was_unread,
            "with_steady_preserving_mut_hot_at_slot mutated pointer-expiry names on entity {stable_id}"
        );
        if let Some(before) = pose_before {
            let status_after = self.cols.hot.status(idx);
            let after = (
                entity.position.rx(),
                entity.position.ry(),
                entity.position.sub_x(),
                entity.position.sub_y(),
                entity.position.exact_z_leptons(),
                status_after.on_bridge(),
            );
            if after != before {
                self.cols.steady_summaries[idx].sync_pure_ground_pose(
                    entity,
                    status_after,
                    terrain,
                );
            }
        }
        Some(out)
    }

    /// Direct-slot steady-preserving mutation handing out both the entity and
    /// its dense `body_facing` column disjointly.
    #[inline]
    pub(crate) fn with_steady_preserving_mut_and_facing_at_slot<R>(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        preserve_steady: bool,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        f: impl FnOnce(&mut GameEntity, &mut FacingClass) -> R,
    ) -> Option<R> {
        self.with_steady_preserving_mut_hot_at_slot(
            slot,
            stable_id,
            preserve_steady,
            terrain,
            |entity, mut hot| f(entity, hot.body_facing_mut()),
        )
    }

    /// Direct-slot `MissionCom::write_dispatch_epilogue` for Phase 1 steady due
    /// handlers, updating `SteadySummary::dispatch_timer` in place while
    /// preserving `STEADY`/`QUIET_IMPOSSIBLE`.
    #[inline]
    pub(crate) fn write_steady_dispatch_epilogue_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        now: i32,
        delay: i32,
    ) {
        let idx = if self.slot_matches(slot) {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            slot.index()
        } else {
            let Some(found) = self.slot(stable_id) else {
                return;
            };
            found as usize
        };
        let broad = self.cols.categories[idx] != EntityCategory::Structure;
        self.touched.note_reader_kind_at(
            TouchReader::BlockerPlane as usize,
            stable_id,
            idx,
            broad,
            self.cols.slot_of.len(),
        );
        self.wake_slot_preserving_steady(idx);
        let mission = self.cols.hot.mission_mut(idx);
        mission.write_dispatch_epilogue(now, delay);
        let timer = mission.dispatch_timer();
        if self.cols.steady_summaries[idx].is_valid() {
            self.cols.steady_summaries[idx].update_dispatch_timer(timer);
        }
    }

    /// Run a pure movement/facing/timer mutation on the entity at `slot`
    /// (falling back to `stable_id` lookup if the slot moved) without polluting
    /// the `ExpiryListeners` touch log. Debug builds assert that `f` never
    /// notes any unread pointer-expiry names.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub(crate) fn with_non_expiry_mut_at_slot<R>(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        f: impl FnOnce(&mut GameEntity) -> R,
    ) -> Option<R> {
        let idx = if self.slot_matches(slot) {
            debug_assert_eq!(self.cols.ids[slot.index()], stable_id);
            slot.index()
        } else {
            self.slot(stable_id)? as usize
        };
        self.note_hand_out_without_expiry(stable_id, idx);
        self.wake_slot(idx);
        let entity = self.cols.entities[idx].as_mut()?;
        #[cfg(debug_assertions)]
        let was_unread = entity.names_unread();
        let out = f(entity);
        #[cfg(debug_assertions)]
        debug_assert_eq!(
            entity.names_unread(),
            was_unread,
            "with_non_expiry_mut_at_slot mutated pointer-expiry names on entity {stable_id}"
        );
        Some(out)
    }

    /// Visit the stored entities whose category `keep` selects, in ascending
    /// stable_id order, without an id list or a lookup by id. `visit` reads
    /// each through [`EntryMut::get`] and borrows it for writing through
    /// [`EntryMut::into_mut`], which is a hand-out as [`Self::get_mut`] makes
    /// one; an entity only read stays out of the touch logs. For walks that
    /// write only the visited entity's own fields.
    pub(super) fn for_each_entry_mut(
        &mut self,
        keep: impl Fn(EntityCategory) -> bool,
        mut visit: impl FnMut(EntryMut<'_>),
    ) {
        self.check_attached();
        for slot in 0..self.cols.entities.len() {
            if self.cols.generations[slot].is_some() && keep(self.cols.categories[slot]) {
                visit(EntryMut { store: self, slot });
            }
        }
    }

    /// Update client-local UI selection on `stable_id` without waking resting
    /// marks or recording touch-log hand-outs. Selection never affects sleep,
    /// steady/quiet invariants, blockers, or pointer-expiry names, so local
    /// clicks must not perturb simulation wake state on a single peer.
    ///
    /// Returns `None` if `stable_id` is absent, or `Some(changed)` indicating
    /// whether `is_selected()` changed.
    pub(crate) fn set_selected_without_waking(
        &mut self,
        stable_id: u64,
        selected: bool,
    ) -> Option<bool> {
        let slot = self.slot(stable_id)? as usize;
        let entity = self.cols.entities[slot].as_mut()?;
        let was_selected = entity.seldom.selection.is_selected();
        if selected {
            entity.seldom.selection.select();
        } else {
            entity.seldom.selection.deselect();
        }
        Some(was_selected != selected)
    }

    /// Clear client-local UI selection on every selected entity for which
    /// `keep(stable_id)` is `false`, in store (id) order, without waking
    /// resting marks or recording touch-log hand-outs.
    pub(crate) fn deselect_where_without_waking(
        &mut self,
        mut keep: impl FnMut(u64) -> bool,
        mut on_deselected: impl FnMut(u64),
    ) {
        self.check_attached();
        for slot in 0..self.cols.entities.len() {
            let Some(entity) = self.cols.entities[slot].as_mut() else {
                continue;
            };
            let id = self.cols.ids[slot];
            if entity.seldom.selection.is_selected() && !keep(id) {
                entity.seldom.selection.deselect();
                on_deselected(id);
            }
        }
    }

    /// Update client-local lockstep control-group assignment (`Ctrl+0..9`) on
    /// `stable_id` without waking resting marks or recording touch-log
    /// hand-outs. In lockstep multiplayer, local control groups are UI-only
    /// state unread by simulation, hashes, blockers, or pointer expiry.
    pub(crate) fn assign_local_control_group_without_waking(
        &mut self,
        stable_id: u64,
        group: i32,
    ) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let Some(entity) = self.cols.entities[slot as usize].as_mut() else {
            return false;
        };
        entity.assign_local_control_group(group);
        true
    }

    /// Walk only live entries with `has_animation` set matching `keep`, skipping
    /// non-animated voxel vehicles without loading their cold `GameEntity`.
    pub(super) fn for_each_animated_entry_mut(
        &mut self,
        keep: impl Fn(EntityCategory) -> bool,
        mut visit: impl FnMut(EntryMut<'_>),
    ) {
        self.check_attached();
        if self.cols.animated_count == 0 {
            return;
        }
        for slot in 0..self.cols.entities.len() {
            if self.cols.has_animation[slot] != 0
                && self.cols.generations[slot].is_some()
                && keep(self.cols.categories[slot])
            {
                visit(EntryMut { store: self, slot });
            }
        }
    }

    /// Update an already-stored entity's `animation` field in tests while keeping
    /// the dense `has_animation` column in sync.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_animation_for_test(
        &mut self,
        stable_id: u64,
        animation: Option<crate::sim::animation::Animation>,
    ) {
        let has_anim = u8::from(animation.is_some());
        if let Some(slot) = self.slot(stable_id) {
            let idx = slot as usize;
            if self.cols.has_animation[idx] != has_anim {
                if has_anim != 0 {
                    self.cols.animated_count += 1;
                } else {
                    self.cols.animated_count -= 1;
                }
                self.cols.has_animation[idx] = has_anim;
            }
        }
        if let Some(entity) = self.get_mut(stable_id) {
            entity.animation = animation;
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn debug_assert_animation_column_matches(
        &self,
        keep: impl Fn(EntityCategory) -> bool,
    ) {
        for slot in 0..self.cols.entities.len() {
            if let Some(entity) = self.cols.entities[slot].as_ref()
                && keep(self.cols.categories[slot])
            {
                debug_assert_eq!(
                    self.cols.has_animation[slot] != 0,
                    entity.animation.is_some(),
                    "entity {} animation column disagreed with GameEntity::animation",
                    self.cols.ids[slot]
                );
            }
        }
    }

    /// Step `stable_id`'s mission AI counter (`+0xC4`) for one AI visit
    /// (`0x006FA646..0x006FA64F`) in the dense sleep cell without touching the
    /// cold `GameEntity` record or noting the touch logs: every techno steps it
    /// every frame, and the counter settles onto `GameEntity::mission` on the
    /// next mutable entity hand-out, hash, or save. No-op if absent.
    pub(crate) fn count_mission_ai_visit(&mut self, stable_id: u64) {
        // Not a hand-out: stepping the counter neither wakes the object nor
        // notes it in the logs, and stays in the dense SleepCell column.
        // Leaves `written` untouched: no other entity reads `owed`.
        if let Some(slot) = self.slot(stable_id) {
            let slot = slot as usize;
            let cell = &mut self.cols.sleep[slot];
            cell.owed = cell.owed.wrapping_add(1);
        }
    }

    /// Direct-slot [`Self::count_mission_ai_visit`] avoiding id-index hashing
    /// and cold entity loads. Leaves `written` untouched.
    #[cfg(test)]
    #[inline]
    pub(crate) fn count_mission_ai_visit_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.ids[idx], stable_id);
            let cell = &mut self.cols.sleep[idx];
            cell.owed = cell.owed.wrapping_add(1);
            return;
        }
        self.count_mission_ai_visit(stable_id);
    }

    /// Direct-slot [`crate::sim::world::techno_ai::stage_step`] for a non-quiet,
    /// non-building entity whose stage advances at `now`, mutating the dense
    /// `StageClass` column without touching the cold `GameEntity` or stamping
    /// `written` (no other entity's Phase 1 target/nav check or Phase 3
    /// `FireAnswers` reads another entity's stage clock).
    #[cfg(test)]
    #[inline]
    pub(crate) fn tick_native_stage_at_slot(&mut self, slot: EntitySlot, stable_id: u64, now: i32) {
        let Some(actual) = self.resolve_slot(Some(slot), stable_id) else {
            return;
        };
        let idx = actual.index();
        self.cols.sleep[idx].wake_quiet_keep_written();
        self.cols.hot.stage_mut(idx).advance(now);
    }

    /// Counts one AI visit in `SleepCell::owed`, then, at `stage_now`,
    /// advances the dense `StageClass` column, touching only dense SoA columns
    /// (zero cold `GameEntity` loads or writes). Leaves `written` untouched so
    /// a steady Foot targeting another steady Foot does not fall back to a
    /// serial Phase 1 visit solely because its target counted a visit or
    /// ticked its own stage clock.
    #[inline]
    pub(crate) fn count_visit_and_tick_stage_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        stage_now: Option<i32>,
    ) {
        let Some(actual) = self.resolve_slot(Some(slot), stable_id) else {
            return;
        };
        let idx = actual.index();
        let cell = &mut self.cols.sleep[idx];
        cell.owed = cell.owed.wrapping_add(1);
        if let Some(now) = stage_now {
            cell.wake_quiet_keep_written();
            self.cols.hot.stage_mut(idx).advance(now);
        }
    }

    /// Number of allocated dense entity slots (including removed tombstones).
    #[inline]
    pub(crate) fn slot_len(&self) -> usize {
        self.cols.ids.len()
    }

    /// Apply counter-only Phase 1 steady-foot clock commits in parallel over
    /// disjoint [`CLOCK_BUCKET_SIZE`] slot ranges of `sleep` and `hot.aux`.
    ///
    /// Returns `(steady_applied, target_checks_applied, rejected_logic_indices)`
    /// where `rejected_logic_indices` (sorted ascending) holds any entry whose
    /// slot generation/id or `STEADY` mark no longer matched, so the caller can
    /// fall back to the serial Phase 1 walk for it.
    pub(crate) fn apply_parallel_clocks(
        &mut self,
        buckets: &[Vec<ParallelClockEntry>],
        initial_logic: &[u64],
        stage_now: i32,
    ) -> (u64, u64, Vec<usize>) {
        let ids = self.cols.ids.as_slice();
        let gens = self.cols.generations.as_slice();
        let mut work: Vec<(
            usize,
            &[u64],
            &[Option<NonZeroU32>],
            &mut [SleepCell],
            &mut [components::HotAux],
            &[ParallelClockEntry],
            u64,
            u64,
            Vec<usize>,
        )> = ids
            .chunks(CLOCK_BUCKET_SIZE)
            .zip(gens.chunks(CLOCK_BUCKET_SIZE))
            .zip(self.cols.sleep.chunks_mut(CLOCK_BUCKET_SIZE))
            .zip(self.cols.hot.aux_mut_slice().chunks_mut(CLOCK_BUCKET_SIZE))
            .zip(buckets.iter())
            .enumerate()
            .filter_map(|(b, ((((id_c, gen_c), sleep_c), aux_c), entries))| {
                (!entries.is_empty()).then_some((
                    b << CLOCK_BUCKET_SHIFT,
                    id_c,
                    gen_c,
                    sleep_c,
                    aux_c,
                    entries.as_slice(),
                    0u64,
                    0u64,
                    Vec::new(),
                ))
            })
            .collect();

        crate::sim::parallel::for_each_mut(
            &mut work,
            |(base, id_c, gen_c, sleep_c, aux_c, entries, steady_out, checks_out, rejected)| {
                let base_slot = *base;
                let mut steady = 0u64;
                let mut checks = 0u64;
                for entry in *entries {
                    let local = entry.slot.index() - base_slot;
                    let logic_idx = entry.logic_idx as usize;
                    if gen_c[local] != Some(entry.slot.generation())
                        || id_c[local] != initial_logic[logic_idx]
                        || (sleep_c[local].marks & STEADY) == 0
                    {
                        rejected.push(logic_idx);
                        continue;
                    }
                    let cell = &mut sleep_c[local];
                    cell.owed = cell.owed.wrapping_add(1);
                    if entry.flags & ParallelClockEntry::FLAG_ADVANCE_STAGE != 0 {
                        cell.wake_quiet_keep_written();
                        aux_c[local].stage_mut().advance(stage_now);
                    }
                    steady += 1;
                    checks += u64::from(
                        (entry.flags & ParallelClockEntry::FLAG_TARGET_CHECK_COUNTED) != 0,
                    );
                }
                *steady_out = steady;
                *checks_out = checks;
            },
        );

        let mut total_steady = 0u64;
        let mut total_checks = 0u64;
        let mut rejected_all = Vec::new();
        for (_, _, _, _, _, _, steady, checks, rejected) in work {
            total_steady += steady;
            total_checks += checks;
            rejected_all.extend(rejected);
        }
        if !rejected_all.is_empty() {
            rejected_all.sort_unstable();
        }
        (total_steady, total_checks, rejected_all)
    }

    /// Whether `slot` still holds `stable_id`, live.
    #[inline]
    pub(crate) fn holds_at_slot(&self, slot: EntitySlot, stable_id: u64) -> bool {
        self.slot_matches(slot) && self.cols.ids[slot.index()] == stable_id
    }

    /// Note the mutable hand-out of `stable_id`, live at `slot`, in the touch
    /// logs as [`Self::get_mut`] notes it, for a write that
    /// [`Self::commit_slot_buckets`] makes later in the same commit.
    #[inline]
    pub(crate) fn note_hand_out_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        debug_assert!(
            self.holds_at_slot(slot, stable_id),
            "stale slot {slot:?} for entity {stable_id}"
        );
        self.note_hand_out(stable_id, slot.index());
    }

    /// [`Self::note_hand_out_at_slot`] for every reader but the
    /// pointer-expiry listeners, as the pure facing and infantry writers note
    /// theirs ([`Self::apply_pure_unit_facing_at_slot`],
    /// [`Self::apply_pure_infantry_turn_at_slot`]).
    #[inline]
    pub(crate) fn note_hand_out_without_expiry_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
    ) {
        debug_assert!(
            self.holds_at_slot(slot, stable_id),
            "stale slot {slot:?} for entity {stable_id}"
        );
        self.note_hand_out_without_expiry(stable_id, slot.index());
    }

    /// The columns and record of stored slot `idx`, for the store's own
    /// pure-turn writers ([`SlotCommit`]).
    fn slot_commit(&mut self, idx: usize) -> SlotCommit<'_> {
        let pass = self.pass;
        let cols = &mut self.cols;
        let (cores, auxes, missions) = cols.hot.cohorts_mut();
        SlotCommit {
            pass,
            sleep: &mut cols.sleep[idx],
            steady: &mut cols.steady_summaries[idx],
            core: &mut cores[idx],
            aux: &mut auxes[idx],
            mission: &mut missions[idx],
            entity: &mut cols.entities[idx],
        }
    }

    /// Run `work` on the listed slots, one bucket of [`CLOCK_BUCKET_SIZE`]
    /// slots per task and in list order within each bucket: `buckets[b]`
    /// lists the work for slots `b * CLOCK_BUCKET_SIZE` up to the next
    /// bucket's, and `slot_of` names each item's slot, which the caller has
    /// checked is live and listed once ([`Self::holds_at_slot`]). A task
    /// writes only its own slots' columns and records ([`SlotCommit`]), so
    /// the result is the same in any order and on any number of workers.
    /// The touch logs are the caller's ([`Self::note_hand_out_at_slot`]).
    pub(crate) fn commit_slot_buckets<T: Sync>(
        &mut self,
        buckets: &[Vec<T>],
        slot_of: impl Fn(&T) -> EntitySlot + Sync,
        work: impl Fn(&T, &mut SlotCommit<'_>) + Sync,
    ) {
        let pass = self.pass;
        let cols = &mut self.cols;
        let (cores, auxes, missions) = cols.hot.cohorts_mut();
        let mut tasks: Vec<SlotBucket<'_, T>> = cols
            .generations
            .chunks(CLOCK_BUCKET_SIZE)
            .zip(cols.sleep.chunks_mut(CLOCK_BUCKET_SIZE))
            .zip(cols.steady_summaries.chunks_mut(CLOCK_BUCKET_SIZE))
            .zip(cores.chunks_mut(CLOCK_BUCKET_SIZE))
            .zip(auxes.chunks_mut(CLOCK_BUCKET_SIZE))
            .zip(missions.chunks_mut(CLOCK_BUCKET_SIZE))
            .zip(cols.entities.chunks_mut(CLOCK_BUCKET_SIZE))
            .zip(buckets)
            .enumerate()
            .filter(|(_, (_, listed))| !listed.is_empty())
            .map(|(bucket, (columns, listed))| {
                let ((((((generations, sleep), steady), core), aux), missions), entities) = columns;
                SlotBucket {
                    base: bucket << CLOCK_BUCKET_SHIFT,
                    generations,
                    sleep,
                    steady,
                    core,
                    aux,
                    missions,
                    entities,
                    work: listed.as_slice(),
                }
            })
            .collect();
        crate::sim::parallel::for_each_mut(&mut tasks, |task| {
            for item in task.work {
                let slot = slot_of(item);
                let local = slot.index() - task.base;
                debug_assert_eq!(
                    task.generations[local],
                    Some(slot.generation()),
                    "stale slot {slot:?} in a bucketed commit"
                );
                let mut commit = SlotCommit {
                    pass,
                    sleep: &mut task.sleep[local],
                    steady: &mut task.steady[local],
                    core: &mut task.core[local],
                    aux: &mut task.aux[local],
                    mission: &mut task.missions[local],
                    entity: &mut task.entities[local],
                };
                work(item, &mut commit);
            }
        });
    }

    /// Keep a building's relight light at `frame` for the draw
    /// ([`crate::sim::building_art::BuildingArt::capture_tint_sample`]),
    /// unless the kept one is current
    /// ([`crate::sim::building_art::BuildingArt::tint_sample_is_current`]),
    /// without a note in the touch logs: every building relights every
    /// frame, and no product derived from the logs reads the sample. No-op
    /// for an absent entity or one that is not a building.
    pub(crate) fn capture_building_tint_sample(
        &mut self,
        stable_id: u64,
        frame: u32,
        airstrike_active: bool,
    ) {
        // Read first: a building whose sample already says what the draw
        // would read is not handed out.
        let Some((slot, entity)) = self.get_in_hot_slot(stable_id) else {
            return;
        };
        if entity.category() != EntityCategory::Structure {
            return;
        }
        let airstrike_tint = self.airstrike_tint_at(slot);
        let flashed = self.flashing_at(slot).flashed();
        if entity.building_art.tint_sample_is_current(
            flashed,
            entity.invulnerability(),
            &airstrike_tint,
            airstrike_active,
        ) {
            return;
        }
        let idx = slot.index();
        self.wake_slot(idx);
        if let Some(entity) = self.cols.entities[idx].as_mut() {
            let invulnerability = entity.invulnerability().copied();
            entity.building_art.capture_tint_sample(
                frame,
                flashed,
                invulnerability.as_ref(),
                &airstrike_tint,
                airstrike_active,
            );
        }
    }

    /// Check if an entity exists.
    #[inline]
    pub fn contains(&self, stable_id: u64) -> bool {
        self.slot(stable_id).is_some()
    }

    /// Number of entities in the store.
    pub fn len(&self) -> usize {
        self.check_attached();
        self.cols.slot_of.len()
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.check_attached();
        self.cols.slot_of.is_empty()
    }

    /// A copy of the stored ids in ascending order. Right only where the
    /// walk needs the ids as they stood when it began, in ascending order,
    /// while its visits change the store through the whole world: a visit
    /// that may insert or remove entities below the walk, or callers outside
    /// the simulation. A walk that writes only the visited entity uses
    /// [`Self::for_each_entry_mut`]; a sweep from the highest id down uses
    /// [`Self::descending_ids`]; both copy no ids.
    pub fn keys_sorted(&self) -> Vec<u64> {
        self.stored().map(|(id, _)| id).collect()
    }

    /// A walk of the stored ids whose category `keep` selects, from the
    /// highest down, that holds no borrow of the store between steps
    /// ([`DescendingIds::next`]): for sweeps whose visits mutate the world,
    /// without a copy of every id.
    pub(crate) fn descending_ids(keep: fn(EntityCategory) -> bool) -> DescendingIds {
        DescendingIds { below: None, keep }
    }

    /// The stored ids of the entities whose category `keep` selects, in
    /// ascending stable_id order, chosen by the category column without
    /// loading an entity.
    pub(crate) fn ids_of_categories(&self, keep: impl Fn(EntityCategory) -> bool) -> Vec<u64> {
        self.check_attached();
        self.cols
            .ids
            .iter()
            .zip(&self.cols.categories)
            .zip(&self.cols.entities)
            .filter(|&((_, &category), entity)| entity.is_some() && keep(category))
            .map(|((&id, _), _)| id)
            .collect()
    }

    /// The ids of the stored entities `keep` selects, in ascending stable_id
    /// order. `keep` runs on worker threads ([`crate::sim::parallel`]), so it
    /// only reads.
    pub(crate) fn par_select(&self, keep: impl Fn(u64, &GameEntity) -> bool + Sync) -> Vec<u64> {
        let cols = &self.cols;
        crate::sim::parallel::select_indices(cols.ids.len(), |slot| {
            cols.entities[slot]
                .as_ref()
                .is_some_and(|entity| keep(cols.ids[slot], entity))
        })
        .into_iter()
        .map(|slot| cols.ids[slot])
        .collect()
    }

    /// `work`'s answer for every stored entity, in ascending stable_id
    /// order, each written in its place in the result. `work` runs on worker
    /// threads ([`crate::sim::parallel`]), so it only reads.
    pub fn par_map<'a, R: Send>(
        &'a self,
        work: impl Fn(u64, &'a GameEntity) -> R + Sync,
    ) -> Vec<R> {
        let stored: Vec<(u64, &GameEntity)> = self.stored().collect();
        crate::sim::parallel::map(&stored, |&(id, entity)| work(id, entity))
    }

    /// `pick`'s answers for the stored entities it answers, in ascending
    /// stable_id order. `pick` runs on worker threads
    /// ([`crate::sim::parallel`]), so it only reads.
    pub fn par_filter_map<'a, R: Send>(
        &'a self,
        pick: impl Fn(u64, &'a GameEntity) -> Option<R> + Sync,
    ) -> Vec<R> {
        let cols = &self.cols;
        crate::sim::parallel::filter_map_indices(cols.ids.len(), |slot| {
            let entity = cols.entities[slot].as_ref()?;
            pick(cols.ids[slot], entity)
        })
    }

    /// [`Self::par_filter_map`] over the entities whose owner `keep` takes,
    /// chosen by the owner column without loading the others. Both run on
    /// worker threads once the store holds [`OWNER_WALK_POOLED_FROM`] slots,
    /// so they only read. Debug builds check every stored owner against its
    /// entity (the live-read check).
    pub(crate) fn par_filter_map_of_owners<'a, R: Send>(
        &'a self,
        keep: impl Fn(InternedId) -> bool + Sync,
        pick: impl Fn(u64, &'a GameEntity) -> Option<R> + Sync,
    ) -> Vec<R> {
        let cols = &self.cols;
        let check_owners = crate::sim::touch_log::live_read_check_enabled();
        let pick_slot = |slot: usize| {
            let owner = cols.owners[slot];
            let kept = keep(owner);
            // Debug builds check every stored slot's owner, so a stale
            // column cannot leave out an object its owner would keep.
            if !kept && !check_owners {
                return None;
            }
            let entity = cols.entities[slot].as_ref()?;
            let id = cols.ids[slot];
            debug_assert!(
                !check_owners || entity.owner() == owner,
                "the owner column disagrees with entity {id}"
            );
            if !kept {
                return None;
            }
            pick(id, entity)
        };
        // Waking the workers costs more than a small store's walk.
        if cols.ids.len() < OWNER_WALK_POOLED_FROM {
            return (0..cols.ids.len()).filter_map(pick_slot).collect();
        }
        crate::sim::parallel::filter_map_indices(cols.ids.len(), pick_slot)
    }

    /// Action14's full Techno array, independent of Logic and Display order.
    /// Read length/slot afresh after callbacks; append/removal is visible.
    pub(crate) fn techno_registry_at(&self, index: usize) -> Option<u64> {
        self.cols.techno_registry.get(index)
    }
    pub(crate) fn techno_registry_len(&self) -> usize {
        self.cols.techno_registry.len()
    }

    /// UnitClass::Array8B410C is the Unit subset of constructor registration
    /// order. Derive this one-shot reader view from the existing registry;
    /// there is no second class list to save or keep in sync.
    pub(crate) fn unit_registry_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.cols
            .techno_registry
            .iter()
            .filter(|&id| self.category_of(id) == Some(EntityCategory::Unit))
    }

    pub fn building_registry_at(&self, index: usize) -> Option<u64> {
        self.cols.building_registry.get(index)
    }
    pub fn building_registry_len(&self) -> usize {
        self.cols.building_registry.len()
    }

    pub fn foot_registry_at(&self, index: usize) -> Option<u64> {
        self.cols.foot_registry.get(index)
    }

    pub fn foot_registry_len(&self) -> usize {
        self.cols.foot_registry.len()
    }

    /// Native InfantryClass array index. Read afresh after a callback: removing
    /// a row shifts successors left, while a newly constructed row is visible.
    /// This is distinct from the live Logic vector and includes dead/limbo rows.
    pub(crate) fn infantry_registry_at(&self, index: usize) -> Option<u64> {
        self.cols.infantry_registry.get(index)
    }

    /// The native InfantryClass array's length.
    pub(crate) fn infantry_registry_len(&self) -> usize {
        self.cols.infantry_registry.len()
    }

    fn remove_infantry_index(&mut self, id: u64) {
        self.cols.infantry_registry.remove(id);
    }

    /// Iterate all entities in deterministic stable_id order (immutable).
    pub fn iter_sorted(
        &self,
    ) -> impl DoubleEndedIterator<Item = (u64, &GameEntity)> + ExactSizeIterator {
        self.stored()
    }

    /// [`Self::iter_sorted`] from the first id not below `after`, reached
    /// without walking those before it.
    pub fn iter_sorted_from(&self, after: u64) -> impl Iterator<Item = (u64, &GameEntity)> {
        self.check_attached();
        let start = self.cols.ids.partition_point(|&id| id < after);
        self.cols.ids[start..]
            .iter()
            .zip(&self.cols.entities[start..])
            .filter_map(|(&id, entity)| Some((id, entity.as_ref()?)))
    }

    /// Iterate all entity values in deterministic stable_id order (immutable).
    pub fn values_sorted(&self) -> impl ExactSizeIterator<Item = &GameEntity> {
        self.stored().map(|(_, entity)| entity)
    }

    /// Iterate all entities in stable_id order (immutable).
    pub fn values(&self) -> impl ExactSizeIterator<Item = &GameEntity> {
        self.stored().map(|(_, entity)| entity)
    }

    /// The entities of `category` in stable_id order, chosen by the category
    /// column without loading the others.
    pub fn values_of_category(
        &self,
        category: EntityCategory,
    ) -> impl Iterator<Item = &GameEntity> {
        self.values_filtered(move |stored| stored == category)
    }

    /// The entities whose category matches `keep`, in stable_id order, chosen
    /// from the dense category column without loading other records.
    pub(crate) fn values_filtered(
        &self,
        mut keep: impl FnMut(EntityCategory) -> bool,
    ) -> impl Iterator<Item = &GameEntity> {
        self.check_attached();
        self.cols
            .categories
            .iter()
            .zip(&self.cols.entities)
            .filter(move |&(&stored, _)| keep(stored))
            .filter_map(|(_, entity)| entity.as_ref())
    }

    /// The entities `keep` selects by id and owner, in stable_id order,
    /// chosen from the id and owner columns without loading the others.
    /// Debug builds check each owner against its entity (the live-read
    /// check).
    pub(crate) fn values_of_owners(
        &self,
        mut keep: impl FnMut(u64, InternedId) -> bool,
    ) -> impl Iterator<Item = &GameEntity> {
        self.cols
            .ids
            .iter()
            .zip(&self.cols.owners)
            .zip(&self.cols.entities)
            .filter_map(move |((&id, &owner), entity)| {
                let entity = entity.as_ref()?;
                debug_assert!(
                    !crate::sim::touch_log::live_read_check_enabled() || entity.owner() == owner,
                    "the owner column disagrees with entity {id}"
                );
                keep(id, owner).then_some(entity)
            })
    }

    /// Iterate all entities mutably in stable_id order.
    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut GameEntity> {
        self.note_any_other_write();
        self.touched.note_all();
        self.blocker_changes.invalidate_all();
        self.looks.note_all();
        self.wake_all();
        self.cols
            .entities
            .iter_mut()
            .filter_map(Option::as_mut)
    }

    pub(super) fn hold_parachute_animation(&mut self, holder: u64, anim: u64) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_parachute_animation(anim, authority)
        })
    }

    pub(super) fn hold_emp_sparkle(&mut self, holder: u64, anim: u64) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_emp_sparkle(anim, authority)
        })
    }

    /// Return the Anim replaced at `index`, if the effect held one.
    pub(super) fn hold_attached_effect_anim(
        &mut self,
        holder: u64,
        index: usize,
        anim: u64,
    ) -> Option<u64> {
        self.write_held_anim(holder, |entity, authority| {
            entity.hold_attached_effect_anim(index, anim, authority)
        })
        .flatten()
    }

    pub(super) fn begin_parasite_grapple(&mut self, holder: u64, anim: Option<u64>) -> Option<()> {
        self.write_held_anim(holder, |entity, authority| {
            entity.parasite_if_stored_mut()?.begin_grapple(anim, authority)
        })
        .flatten()
    }

    /// Store an Anim in one of `holder`'s fields [`GameEntity::held_anims`]
    /// names through `write`, that field's own write, then note every Anim
    /// the holder holds for [`Self::take_anim_holders`]. The only route to
    /// such a store: those writes take an [`AnimHolderAuthority`], which
    /// only this module makes. Clearing a field needs no note. `None` when
    /// `holder` is not stored.
    fn write_held_anim<R>(
        &mut self,
        holder: u64,
        write: impl FnOnce(&mut GameEntity, AnimHolderAuthority) -> R,
    ) -> Option<R> {
        let slot = self.slot(holder)? as usize;
        self.blocker_changes.mark(slot);
        self.touched.note(holder, self.cols.slot_of.len());
        self.wake_slot(slot);
        let entity = self.cols.entities[slot].as_mut()?;
        // A held Anim is one of the names the pointer-expiry index reads.
        let _ = entity.note_names();
        let written = write(entity, AnimHolderAuthority::issue());
        self.cols
            .anim_holders
            .extend(entity.held_anims().map(|anim| (anim, holder)));
        Some(written)
    }

    /// The stored entities that may hold `anim` in a field
    /// [`GameEntity::held_anims`] names, ascending, leaving none noted for
    /// it: the caller, `Simulation::notify_anim_pointer_expired`, clears
    /// every such field naming it. Debug builds check that every stored
    /// entity holding it is among them (the live-read check).
    pub(crate) fn take_anim_holders(&mut self, anim: u64) -> Vec<u64> {
        let noted: Vec<u64> = self
            .cols
            .anim_holders
            .range((anim, 0)..=(anim, u64::MAX))
            .map(|&(_, holder)| holder)
            .collect();
        // An Anim nothing holds leaves the index as it is.
        for &holder in &noted {
            self.cols.anim_holders.remove(&(anim, holder));
        }
        let holders: Vec<u64> = noted
            .into_iter()
            .filter(|&holder| self.contains(holder))
            .collect();
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || self
                    .par_select(|_, entity| entity.held_anims().any(|held| held == anim))
                    .iter()
                    .all(|holder| holders.binary_search(holder).is_ok()),
            "an entity holds Anim {anim} without a noted pair"
        );
        holders
    }

    /// `(Anim, holder)` for every Anim a stored entity holds.
    fn walk_anim_holders(&self) -> BTreeSet<(u64, u64)> {
        self.stored()
            .flat_map(|(id, entity)| entity.held_anims().map(move |anim| (anim, id)))
            .collect()
    }

    /// Move an entity to a new owner. It does NOT touch the houses' tracking
    /// or lists; `Simulation::change_owner`, the only production caller,
    /// moves them.
    /// No-op if the entity is absent or already owned by `new_owner`.
    pub fn change_owner(&mut self, stable_id: u64, new_owner: crate::sim::intern::InternedId) {
        self.touched.note(stable_id, self.len());
        if let Some(slot) = self.slot(stable_id) {
            let idx = slot as usize;
            self.blocker_changes.mark(idx);
            self.wake_slot(idx);
            if let Some(e) = self.cols.entities[idx].as_mut()
                && e.owner() != new_owner
            {
                let (old_owner, category) = (e.owner(), e.category());
                e.set_owner_from_store(new_owner, OwnerChangeAuthority::issue());
                self.cols.owners[idx] = new_owner;
                self.unlist_owned(stable_id, (old_owner, category));
                self.list_owned(stable_id, (new_owner, category));
                self.looks.note(stable_id, self.cols.slot_of.len());
                self.owner_changes = self.owner_changes.wrapping_add(1);
            }
        }
    }

    /// The stored ids of `owner`'s objects of `category`, ascending: the ids
    /// a walk of every entity in stable_id order keeps for that owner and
    /// category, without loading the others. Debug builds check them against
    /// that walk (the live-read check).
    pub fn owned_ids(&self, owner: InternedId, category: EntityCategory) -> &[u64] {
        let ids = self
            .cols
            .owned
            .get(&(owner, category))
            .map_or(&[][..], Vec::as_slice);
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || ids.iter().copied().eq(self
                    .stored()
                    .filter(|(_, entity)| entity.owner() == owner && entity.category() == category)
                    .map(|(id, _)| id)),
            "the owned index disagrees with the entities of {owner:?}'s {category:?}"
        );
        ids
    }

    /// Put `id` on the `key` owner's list, in order. Ids mostly arrive
    /// ascending, so this mostly appends.
    fn list_owned(&mut self, id: u64, key: (InternedId, EntityCategory)) {
        let ids = self.cols.owned.entry(key).or_default();
        if let Err(index) = ids.binary_search(&id) {
            ids.insert(index, id);
        }
    }

    /// Take `id` off the `key` owner's list.
    fn unlist_owned(&mut self, id: u64, key: (InternedId, EntityCategory)) {
        if let Some(ids) = self.cols.owned.get_mut(&key)
            && let Ok(index) = ids.binary_search(&id)
        {
            ids.remove(index);
        }
    }

    /// Write `stable_id`'s AircraftTracker membership, its bucket (`None`:
    /// not tracked) and enter order, and the airborne set with it. The
    /// tracker's Add, Remove and Update (`Simulation::aircraft_tracker_add`
    /// and its siblings) are the only callers. No-op if the entity is absent.
    pub(crate) fn set_air_membership(
        &mut self,
        stable_id: u64,
        bucket: Option<u16>,
        enter_order: u64,
    ) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let idx = slot as usize;
        self.blocker_changes.mark(idx);
        self.touched.note(stable_id, self.cols.slot_of.len());
        self.wake_slot(idx);
        let Some(entity) = self.cols.entities[idx].as_mut() else {
            return;
        };
        let previous = airborne_entry(entity);
        let next = bucket.map(|bucket| (bucket, enter_order, stable_id));
        if let Some(entry) = previous {
            self.cols.airborne.remove(&entry);
        }
        entity.set_air_membership_from_store(bucket, enter_order, AirMembershipAuthority::issue());
        if let Some(entry) = next {
            self.cols.airborne.insert(entry);
        }
        if previous != next {
            self.airborne_generation = self.airborne_generation.wrapping_add(1);
        }
    }

    /// The ids the AircraftTracker holds, in no order a caller may rely on.
    pub(crate) fn airborne_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.cols.airborne.iter().map(|&(_, _, id)| id)
    }

    /// The stored entities the AircraftTracker holds, by enter order and,
    /// for the ties only fixtures make, stable_id.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn airborne(&self) -> impl Iterator<Item = &GameEntity> {
        let mut entries: Vec<(u64, u64)> = self
            .cols
            .airborne
            .iter()
            .map(|&(_, order, id)| (order, id))
            .collect();
        entries.sort_unstable();
        entries.into_iter().filter_map(|(_, id)| self.get(id))
    }

    /// AircraftTracker412B40/4137A0's copy, in retained per-bucket entry
    /// order. Shared by GreatestThreat6F91D3 and area damage4892D8. Current
    /// object coordinates do not relocate entries; FootAir owns that update.
    /// Repeated query buckets deliberately copy their vectors again. Each
    /// bucket's entries come from the airborne set, which debug builds check
    /// against a walk of every entity on every call (the live-read check).
    /// The ids are read as the caller takes them, from the store it borrows,
    /// so the copy needs no list of its own.
    pub(crate) fn airborne_in_query_order(
        &self,
        center_cell: &crate::sim::cell_rect::CellRef<'_>,
        radius_cells: i32,
        map_extent: (u16, u16),
    ) -> impl Iterator<Item = u64> + use<'_> {
        //412B6E calls Cell vt+48;413A30 truncates the returned XYZ's
        // X/Y toward zero and packs16. Read the resolved live Cell rather
        // than its lookup argument: aliases and the shared Dummy can differ.
        let point = center_cell
            .center_coordinate()
            .expect("admitted Cell ground coordinate");
        let center = (
            crate::util::lepton::lepton_to_cell_packed(point.x) as u16,
            crate::util::lepton::lepton_to_cell_packed(point.y) as u16,
        );
        let airborne = &self.cols.airborne;
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled() || *airborne == self.walk_airborne(),
            "the airborne set disagrees with the entities"
        );
        crate::sim::occupancy::air_spatial_query_bucket_order(
            center.0,
            center.1,
            radius_cells,
            map_extent.0,
            map_extent.1,
        )
        .flat_map(move |bucket| {
            airborne
                .range((bucket, 0, 0)..=(bucket, u64::MAX, u64::MAX))
                .map(|&(_, _, id)| id)
        })
    }

    /// `(bucket, enter order, stable_id)` of every stored entity the tracker
    /// holds.
    fn walk_airborne(&self) -> BTreeSet<(u16, u64, u64)> {
        self.values().filter_map(airborne_entry).collect()
    }

    /// Rebuild class registries, and the owners' lists, from primary storage.
    /// Owned by Deserialize; synthetic fixtures may also rebuild after raw
    /// setup.
    pub(crate) fn rebuild_class_registries(&mut self) {
        let mut owned: LookupMap<(InternedId, EntityCategory), Vec<u64>> = LookupMap::default();
        // Storage iterates in ascending stable_id order, so each list comes
        // out sorted.
        for (id, entity) in self.stored() {
            owned
                .entry((entity.owner(), entity.category()))
                .or_default()
                .push(id);
        }
        self.cols.owned = owned;
        self.cols.infantry_registry = chunked_ids::ChunkedIdVec::from_sorted_iter(
            self.stored()
                .filter(|(_, entity)| entity.category() == EntityCategory::Infantry)
                .map(|(id, _)| id),
        );
        self.cols.foot_registry = chunked_ids::ChunkedIdVec::from_sorted_iter(
            self.stored()
                .filter(|(_, entity)| entity.category().is_foot())
                .map(|(id, _)| id),
        );
        self.cols.techno_registry =
            chunked_ids::ChunkedIdVec::from_sorted_iter(self.stored().map(|(id, _)| id));
        self.cols.building_registry = chunked_ids::ChunkedIdVec::from_sorted_iter(
            self.stored()
                .filter(|(_, entity)| entity.category() == EntityCategory::Structure)
                .map(|(id, _)| id),
        );
    }

    /// Begin a pass for [`Self::written_this_pass`]: from here every mutable
    /// hand-out and sleep-cell write stamps its slot.
    pub(crate) fn begin_pass(&mut self) {
        self.pass = self.pass.wrapping_add(1);
        if self.pass == 0 {
            // A number come round again could match a stamp 65,535 passes
            // old.
            for cell in &mut self.cols.sleep {
                cell.written = 0;
            }
            self.pass = 1;
        }
    }

    /// Whether `stable_id`'s entity or sleep cell was written since
    /// [`Self::begin_pass`]: handed out for writing (or stepped, woken,
    /// marked), aside from hot-column writes no other entity's Phase 1
    /// target/nav check or Phase 3 `FireAnswers` reads
    /// ([`Self::debit_estimated_health`], [`Self::owe_visit_at_slot`],
    /// [`Self::count_visit_and_tick_stage_at_slot`],
    /// [`Self::apply_estimated_health_recover_at_slot`], and
    /// [`Self::wake_for_counted_infantry_at_slot`]). False before the first
    /// pass and for an id the store does not hold.
    pub(crate) fn written_this_pass(&self, stable_id: u64) -> bool {
        self.slot(stable_id)
            .is_some_and(|slot| self.stamped(slot as usize))
    }

    /// Revalidate a group decision made at the start of the current
    /// object pass. Missing, replaced and newly written members all
    /// require the caller to use live orders.
    #[inline]
    pub fn unchanged_in_pass(&self, id: u64) -> bool {
        self.pass != 0
            && self
                .slot(id)
                .is_some_and(|slot| !self.stamped(slot as usize))
    }

    /// Current pass number from [`Self::begin_pass`] (`0` before the first pass).
    #[inline]
    pub fn current_pass(&self) -> u16 {
        self.pass
    }

    /// Direct-slot [`Self::written_this_pass`] without id hashing.
    #[inline]
    pub(crate) fn written_this_pass_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.stamped(slot.index())
    }

    /// Whether `slot` was written since [`Self::begin_pass`].
    #[inline]
    fn stamped(&self, slot: usize) -> bool {
        self.pass != 0 && self.cols.sleep[slot].written == self.pass
    }
}

/// [`EntityStore`]'s stored entities in ascending stable_id order, skipping
/// empty slots. Its length is exact, so a collect allocates once.
struct Stored<'a> {
    ids: std::slice::Iter<'a, u64>,
    entities: std::slice::Iter<'a, Option<GameEntity>>,
    /// Stored entities not yet yielded from either end.
    remaining: usize,
}

impl<'a> Stored<'a> {
    fn yielded(&mut self, id: u64, entity: &'a GameEntity) -> (u64, &'a GameEntity) {
        self.remaining -= 1;
        (id, entity)
    }
}

impl<'a> Iterator for Stored<'a> {
    type Item = (u64, &'a GameEntity);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let id = *self.ids.next()?;
            if let Some(entity) = self.entities.next()?.as_ref() {
                return Some(self.yielded(id, entity));
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl DoubleEndedIterator for Stored<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        loop {
            let id = *self.ids.next_back()?;
            if let Some(entity) = self.entities.next_back()?.as_ref() {
                return Some(self.yielded(id, entity));
            }
        }
    }
}

impl ExactSizeIterator for Stored<'_> {}

/// One stored entity of an [`EntityStore::for_each_entry_mut`] walk. It holds
/// the store, so the visit can neither add nor remove an entity: the slot
/// stays filled for as long as the entry lives.
pub(super) struct EntryMut<'a> {
    store: &'a mut EntityStore,
    slot: usize,
}

impl<'a> EntryMut<'a> {
    pub(super) fn id(&self) -> u64 {
        self.store.cols.ids[self.slot]
    }

    /// Read the entity without handing it out.
    pub(super) fn get(&self) -> &GameEntity {
        self.store.cols.entities[self.slot]
            .as_ref()
            .expect("the walk visits filled slots only")
    }

    /// Hand the entity out for writing, as [`EntityStore::get_mut`] does:
    /// noted in the touch logs and woken first.
    pub(super) fn into_mut(self) -> &'a mut GameEntity {
        let id = self.id();
        let store = self.store;
        store.note_hand_out(id, self.slot);
        store.wake_slot(self.slot);
        store.cols.entities[self.slot]
            .as_mut()
            .expect("the walk visits filled slots only")
    }
}

/// A descending walk of an [`EntityStore`]'s stored ids
/// ([`EntityStore::descending_ids`]). Each step looks up the highest stored id
/// below the last one it gave, so between steps the store may change:
///
/// - An entity removed before the walk reaches it is not visited, as a
///   snapshot walk's lookup of it finds nothing.
/// - An entity stored during the walk has a fresh id, above every id the
///   store held ([`crate::sim::world::StableIdCursor::allocate`] counts
///   up and a load refuses a counter behind the highest id), so the walk,
///   which only goes down, never visits it: again as a snapshot taken at
///   the start would not. This holds for allocated ids only; a test that
///   stores hand-picked ids with gaps can be handed an id in a gap.
/// - Compaction moves slots, not ids, and the cursor is an id.
///
/// The walk therefore visits exactly the ids a copy of the stored ids taken
/// at its start would, in the same order, less those removed before their
/// turn.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DescendingIds {
    /// The last id given; `None` before the first step.
    below: Option<u64>,
    keep: fn(EntityCategory) -> bool,
}

impl DescendingIds {
    /// The next stored id down whose category the walk keeps.
    pub(crate) fn next(&mut self, store: &EntityStore) -> Option<u64> {
        store.check_attached();
        let cols = &store.cols;
        let end = self.below.map_or(cols.ids.len(), |below| {
            cols.ids.partition_point(|&id| id < below)
        });
        let slot = (0..end)
            .rev()
            .find(|&slot| cols.generations[slot].is_some() && (self.keep)(cols.categories[slot]))?;
        let id = cols.ids[slot];
        self.below = Some(id);
        Some(id)
    }
}

impl serde::Serialize for EntityStore {
    /// The stored entities as a map from stable_id, in ascending order: the
    /// form the former `BTreeMap` storage wrote, joining each cold entity
    /// record with its dense SoA [`HotRow`] under the `"GameEntity"` wire name.
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        self.check_attached();
        let cols = &self.cols;
        // The save codec needs the length up front, which a filtering iterator
        // cannot give `collect_map`.
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for slot in 0..cols.ids.len() {
            let Some(entity) = cols.entities[slot].as_ref() else {
                continue;
            };
            let id = cols.ids[slot];
            // A sleeping entity is saved as its next turn would find it.
            let wire =
                GameEntityWireRef::from_parts(entity, cols.hot.row(slot), cols.sleep[slot].owed);
            map.serialize_entry(&id, &wire)?;
        }
        map.end()
    }
}

impl<'de> serde::Deserialize<'de> for EntityStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entities = BTreeMap::<u64, Box<GameEntityWire>>::deserialize(deserializer)?;
        let mut store = Self::new();
        let cols = &mut store.cols;
        cols.ids.reserve(entities.len());
        cols.generations.reserve(entities.len());
        cols.entities.reserve(entities.len());
        cols.owners.reserve(entities.len());
        cols.categories.reserve(entities.len());
        cols.has_animation.reserve(entities.len());
        cols.sleep.reserve(entities.len());
        cols.steady_summaries.reserve(entities.len());
        cols.hot.reserve(entities.len());
        for (id, wire) in entities {
            let (entity, hot) = wire.into_parts();
            let has_anim = u8::from(entity.animation.is_some());
            let generation = cols.alloc_generation();
            let raw = cols.ids.len() as u32;
            cols.slot_of.insert(id, EntitySlot::new(raw, generation));
            cols.ids.push(id);
            cols.generations.push(Some(generation));
            cols.owners.push(entity.owner());
            cols.categories.push(entity.category());
            cols.has_animation.push(has_anim);
            cols.animated_count += usize::from(has_anim);
            cols.sleep.push(SleepCell::default());
            cols.steady_summaries.push(SteadySummary::default());
            cols.hot.push(hot);
            cols.entities.push(Some(entity));
        }
        store.refocus();
        store.rebuild_class_registries();
        store.cols.airborne = store.walk_airborne();
        store.cols.anim_holders = store.walk_anim_holders();
        Ok(store)
    }
}

impl Default for EntityStore {
    fn default() -> Self {
        Self::new()
    }
}

/// The fewest slots [`EntityStore::par_filter_map_of_owners`] walks on the
/// worker pool: a small store's walk costs less than waking the workers.
const OWNER_WALK_POOLED_FROM: usize = 4096;

/// `entity`'s entry in the airborne set, if the AircraftTracker holds it.
fn airborne_entry(entity: &GameEntity) -> Option<(u16, u64, u64)> {
    entity
        .air_spatial_bucket()
        .map(|bucket| (bucket, entity.air_spatial_enter_order(), entity.stable_id()))
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "entity_store_tests.rs"]
mod tests;
