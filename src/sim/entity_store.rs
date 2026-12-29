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
//! - [`EntityStore::written_this_pass_at`] tells which entities were written since
//!   [`EntityStore::begin_pass`].
//!
//! ## Dependency rules
//! - Part of sim/ — stores sim/game_entity; the shared AirTracker query reads
//!   existing Cell geometry and bucket kernels, never app/presentation state.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

pub use vera20k_sim_storage::sim::slots::EntitySlot;
use vera20k_sim_storage::sim::slots::Slots;

mod berserk;
mod blocker_changes;
mod classes;
mod cohorts;
mod regional_anim_expiry;
mod regional_reference_expiry;
mod components;
mod damage_fires;
#[cfg(any(test, feature = "test-support"))]
mod fixtures;
mod ground_motion;
mod hot_status;
pub mod hot_status_state;
mod indexes;
mod layout;
pub use layout::SpatialRow;
mod mut_views;
mod records;
mod regional_column;
mod regional_transfer;
mod regional_passengers;
mod regional_turn;
mod rest;
mod rocking;
mod row_transfer;
mod turn;
mod views;
mod voxel_recoil;
mod walks;

pub use walks::DescendingIds;
pub use walks::LiveSlot;

use components::HotComponents;
pub use components::HotCore;
pub use cohorts::{CohortDispatchReport, RegionalCohortEvidence, RegionalCohortSchedule};
pub use components::HotMut;
pub use components::HotRow;
pub use components::MovementHotMut;
pub use ground_motion::{GroundPoseMut, GroundSteps};
pub use hot_status::HotStatus;
pub use rest::{RestDecision, RestState};
pub use views::ChecksumColumns;
pub use regional_column::RegionKey;
pub use regional_passengers::RegionalPassengerEvidence;
pub use regional_turn::RegionalTurnEdit;
pub use regional_transfer::{RegionalAddress, RegionalTransferEvidence, RegionalReceiverEvidence,
    RegionalAirSlotEvidence, RegionalAirTrackerEvidence};
pub use row_transfer::{PreparedRowTransfer, RowHandle, RowInsertRefusal, RowStoreFence,
    RowTransferError, RowTransferLimits, RowTransferReport, RowTransferRequest};

/// Diagnostics only; never serialized or used for gameplay admission.
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct RegionalWriteEvidence {
    pub phases:u64,
    pub writes:u64,
    pub multi_region_phases:u64,
    pub max_threads:usize,
    pub overlap_phases:u64,
}

/// Actual native closed walk phase publications; separate from pose-only
/// and motion-timer evidence. Never saved/hashed, never used for admission.
#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct RegionalClosedWalkEvidence {
    pub batches:u64,
    pub actor_writes:u64,
    pub cell_writes:u64,
    pub crossings:u64,
    pub cross_region_walks:u64,
    pub max_actor_regions:usize,
    pub max_cell_regions:usize,
    pub max_actor_threads:usize,
    pub max_cell_threads:usize,
    pub actor_overlap_phases:u64,
    pub cell_overlap_phases:u64,
}

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct RegionalClosedTrackEvidence {
    pub batches:u64,
    pub tracks:u64,
    pub starts:u64,
    pub raw_marks:u64,
    pub raw_clears:u64,
    pub crossings:u64,
    pub seam_crossings:u64,
    pub actor_writes:u64,
    pub raw_writes:u64,
    pub cell_writes:u64,
    pub max_actor_regions:usize,
    pub max_raw_regions:usize,
    pub max_cell_regions:usize,
    pub max_actor_threads:usize,
    pub max_raw_threads:usize,
    pub max_cell_threads:usize,
    pub actor_overlap_phases:u64,
    pub raw_overlap_phases:u64,
    pub cell_overlap_phases:u64,
}

#[derive(Debug,Clone,Copy,Default,PartialEq,Eq)]
pub struct RegionalUnifiedMovementEvidence {
    pub batches:u64,
    pub mixed_batches:u64,
    pub walks:u64,
    pub tracks:u64,
    pub unmarks:u64,
    pub raw_marks:u64,
    pub raw_clears:u64,
    pub crossings:u64,
    pub seam_crossings:u64,
    pub actor_writes:u64,
    pub raw_writes:u64,
    pub cell_writes:u64,
    pub max_actor_regions:usize,
    pub max_raw_regions:usize,
    pub max_cell_regions:usize,
    pub max_actor_threads:usize,
    pub max_raw_threads:usize,
    pub max_cell_threads:usize,
    pub actor_overlap_phases:u64,
    pub raw_overlap_phases:u64,
    pub cell_overlap_phases:u64,
}

#[derive(Debug,Clone,Copy)]
pub enum RegionalMotionEdit {
    AdvanceBody,
    SoundCountdown(i32),
}


use crate::map::entities::EntityCategory;
use crate::sim::anim_class::damage_fire_state::DamageFires;
use crate::sim::combat::BerserkState;
use crate::sim::game_entity::voxel_recoil_state::VoxelRecoil;
use crate::sim::game_entity_state::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::rocking::rocking_state::RockingState;
use crate::sim::touch_log::{TouchLog, Touched};
use crate::util::sparse::Sparse;

pub use crate::sim::authority_tokens::{
    AirMembershipAuthority, AnimHolderAuthority, OwnerChangeAuthority, UnreadNamesAuthority,
};

/// Container for all game entities, keyed by stable_id.
///
/// All iteration methods return entities in ascending stable_id order, which
/// is critical for lockstep multiplayer.
///
/// A House's buildings in native order are its House+0x68 list
/// (`HouseBaseState::buildings`); its per-type counts are its
/// `HouseTracking`.
#[derive(Debug, Default)]
pub struct EntityStore {
    /// Dense parallel columns owned directly by this store.
    cols: Columns,
    /// Lookups by id so far, and those of them the id index answered (test
    /// builds only), for checks of what a turn looks up.
    #[cfg(any(test, feature = "test-support"))]
    lookups: [std::sync::atomic::AtomicU64; 2],
    /// Which entities may have changed since each reader last took its log
    /// ([`Self::take_blocker_sources`], [`Self::take_unread_names`]). Every route to a `&mut GameEntity` goes
    /// through the store, so an entity missing from a log has not changed,
    /// but for the mission AI counter and a building's tint sample, which
    /// change every frame and no reader derives from
    /// ([`Self::count_mission_ai_visit`], [`Self::capture_building_tint_sample`]),
    /// and the name note the pointer-expiry index alone reads and forgets
    /// ([`Self::take_unread_names`]).
    touched: EntityChanges,
    /// Entry queries cache by slot. Their invalidations use the same domain.
    blocker_changes: blocker_changes::BlockerChanges,
    /// Which entities may draw differently since the presentation last took
    /// the log ([`Self::take_looks`]): stored, or given a new owner, type or
    /// disguise. [`Self::insert`] and [`Self::change_owner`] note it, and the
    /// in-place type and disguise writers call [`Self::note_look`]. The
    /// simulation never reads it; never saved, compared or hashed.
    looks: TouchLog,
    /// The empty stand-in of a presentation copy of the world
    /// ([`Self::detached`]), whose objects are in the presentation frame
    /// instead. Debug builds refuse reads of it.
    detached: bool,
    /// VERA-only monotonic counter bumped whenever [`Self::change_owner`] moves
    /// a live entity to a different house. Never saved or hashed.
    owner_changes: u64,
    /// VERA-only monotonic counter bumped whenever [`Self::remove`] removes a
    /// live entity. Never saved or hashed.
    removals: u64,
    /// When true, [`Self::remove`] skips eager compaction so live-pass cached
    /// `EntitySlot` handles are never invalidated mid-pass. Flushed at tick end.
    defer_compaction: bool,
}

/// The stored entities by slot and the indexes derived from them.
#[derive(Debug, Clone, Default)]
struct Columns {
    slots: Slots,
    indexes: indexes::Indexes,
    /// Records share the hot columns’ slot order. Movement, combat and team
    /// reads can address the actor without chasing an allocation per slot.
    entities: regional_column::Column<Option<GameEntity>>,
    regional_storage: Option<regional_column::StorageConfig>,
    regional_cohorts: RegionalCohortSchedule,
    regional_writes: RegionalWriteEvidence,
    regional_motion_writes: RegionalWriteEvidence,
    regional_turn_writes: RegionalWriteEvidence,
    regional_anim_expiry: RegionalWriteEvidence,
    regional_reference_expiry: RegionalWriteEvidence,
    regional_epoch: u64,
    /// Monotonic native store mutation epoch. Bumped by every operation that
    /// can replace, remove, relocate or compact rows (and by clone/install),
    /// so prepared row transfers can reject stale store fences before write.
    /// Never serialized or hashed.
    store_epoch: u64,
    regional_transfer: RegionalTransferEvidence,
    regional_receiver: RegionalReceiverEvidence,
    regional_air_slots: RegionalAirSlotEvidence,
    regional_air_tracker: RegionalAirTrackerEvidence,
    regional_passengers: RegionalPassengerEvidence,
    regional_closed_walk: RegionalClosedWalkEvidence,
    regional_closed_track: RegionalClosedTrackEvidence,
    regional_unified_movement: RegionalUnifiedMovementEvidence,
    regional_closed_ready_routes: u64,
    regional_closed_ready_route_tails: u64,
    regional_closed_ready_route_reorders: u64,
    regional_closed_ready_mixed_cell_batches: u64,
    /// VERA-only: each slot's owner, beside the records for walks that
    /// ask only whose an object is ([`EntityStore::owner_of`]). The entity's
    /// own owner is the source of truth: [`EntityStore::insert`] copies it
    /// and [`EntityStore::change_owner`], its one live writer, writes both. A
    /// removed slot keeps a stale owner until compaction drops the slot.
    /// Rebuilt on load, never saved or hashed.
    owners: Vec<InternedId>,
    classes: classes::Classes,
    /// Derived sleep and turn marks. A simulation write wakes the actor.
    /// Client selection and local control groups do not. Keep marks through
    /// compaction and start awake after a load.
    rest: rest::Rest,
    /// Dense slot-indexed SoA hot per-frame component columns (authoritative,
    /// joined to each actor when saving). Row placement keeps the columns aligned.
    hot: components::HotComponents,
    /// Damage-fire transition cache and animation slots, slot-aligned with
    /// `slots.ids()`. An absent row reads as the default; `insert` stores
    /// `Sparse::EMPTY` and a load transfers the wire's value by move.
    damage_fires: Vec<Sparse<DamageFires>>,
    /// Voxel turret/barrel recoil, slot-aligned with `slots.ids()`.
    /// `Some` only for types enabling `TurretRecoil` at construction; the
    /// payload is boxed so ordinary actors carry only the 8-byte pointer.
    voxel_recoil: Vec<Option<Box<VoxelRecoil>>>,
    /// Body rocking, slot-aligned with `slots.ids()`. `None` until a
    /// producer's first write materialises a `Box`; `Some(default)` is a
    /// real saved/hash state, distinct from `None`. `insert` installs
    /// `None` and a load transfers the wire's value by move.
    rocking: Vec<Option<Box<RockingState>>>,
    /// Berserk status and countdown, slot-aligned with `slots.ids()`. A
    /// dense value column: `CALM` is a real value, and an inactive state
    /// with a nonzero timer is distinct from `CALM`. `insert` installs
    /// `CALM` and a load transfers the wire's value by move.
    berserk: Vec<BerserkState>,
}

/// Only the entity store decides which mutations affect each reader.
/// A building-only plane still needs unclassified inserts and removals.
#[derive(Debug, Default)]
struct EntityChanges {
    blockers: TouchLog,
    expiry: TouchLog,
    buildings_only: bool,
    #[cfg(any(test, feature = "test-support"))]
    hand_outs: u64,
}

impl EntityChanges {
    #[inline]
    fn record_access(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.hand_outs += 1;
        }
    }

    fn note_all(&mut self) {
        self.record_access();
        self.blockers.note_all();
        self.expiry.note_all();
    }

    #[inline]
    fn note(&mut self, id: u64, stored: usize) {
        self.record_access();
        self.blockers.note(id, stored);
        self.expiry.note(id, stored);
    }
}

impl Clone for EntityStore {
    /// A clone starts with an everything-touched log, as whatever was derived
    /// from the original says nothing certain about the copy's future, and with
    /// no slot written this pass.
    fn clone(&self) -> Self {
        let mut cloned=Self {
            cols: self.cols.clone(),
            detached: self.detached,
            ..Self::default()
        };
        cloned.retire_regional_addresses();
        cloned
    }
}

impl EntityStore {
    /// Handing out a whole actor can change positions and stored IDs.
    /// Keep the wake and both invalidations together, including for paired
    /// borrows and for a walk that already knows the row.
    #[inline]
    fn prepare_actor_edit(&mut self, id: u64, slot: usize) {
        self.note_hand_out(id, slot);
        self.cols.rest.wake(slot);
    }

    #[inline]
    fn actor_with<'a, T>(
        &'a mut self,
        id: u64,
        column: impl FnOnce(&'a mut HotComponents, usize) -> T,
    ) -> Option<(&'a mut GameEntity, T)> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        let actor = self.cols.entities[slot].as_mut()?;
        Some((actor, column(&mut self.cols.hot, slot)))
    }

    /// Timers and other local state can wake an actor but cannot change
    /// its footprint or its references to other objects.
    #[inline]
    fn local_component<T: Copy>(
        &mut self,
        id: u64,
        column: fn(&mut HotComponents, usize) -> &mut T,
    ) -> Option<&mut T> {
        self.local_component_if(id, column, |_| true)
    }

    #[inline]
    fn local_component_if<T: Copy>(
        &mut self,
        id: u64,
        column: fn(&mut HotComponents, usize) -> &mut T,
        admit: impl FnOnce(T) -> bool,
    ) -> Option<&mut T> {
        let slot = self.slot(id)?;
        let item = column(&mut self.cols.hot, slot);
        if !admit(*item) {
            return None;
        }
        self.cols.rest.wake(slot);
        Some(item)
    }

    /// The current plane chooses the sources for the next update. Switching
    /// overlay mode always rebuilds the plane before it consumes a narrower log.
    pub fn take_blocker_sources(&mut self, buildings_only: bool) -> Touched {
        self.touched.buildings_only = buildings_only;
        self.touched.blockers.take()
    }

    #[inline]
    fn note_hand_out(&mut self, stable_id: u64, slot: usize) {
        self.note_hand_out_without_expiry(stable_id, slot);
        self.touched
            .expiry
            .note_at(stable_id, slot, self.cols.slots.len());
    }

    /// The caller guarantees that the write cannot change a reference
    /// tracked by the pointer-expiry index.
    #[inline]
    fn note_hand_out_without_expiry(&mut self, stable_id: u64, slot: usize) {
        self.note_blocker_source(stable_id, slot);
        self.blocker_changes.mark(slot);
    }

    #[inline]
    fn note_blocker_source(&mut self, id: u64, slot: usize) {
        self.touched.record_access();
        if !self.touched.buildings_only || self.cols.classes.live(slot).is_structure()
        {
            self.touched
                .blockers
                .note_at(id, slot, self.cols.slots.len());
        }
    }

    /// The hot column changed a fact used by movement entry queries.
    #[inline]
    fn note_entry_blocker_at(&mut self, stable_id: u64, slot: usize) {
        debug_assert_eq!(self.cols.slots.ids()[slot], stable_id);
        self.blocker_changes.mark(slot);
    }

    /// True asks for a full rebuild. The caller also discards its generation
    /// on a layout change, so marks predating compaction can never be reused.
    pub fn drain_blocker_changes(&mut self, invalidate: impl FnMut(usize)) -> bool {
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
    pub fn take_unread_names(&mut self) -> Touched {
        let logged = self.touched.expiry.take();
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
                        && let Some(slot) = cols.slots.get(ahead)
                        && let Some(entity) = cols.entities[slot.index()].as_ref()
                    {
                        crate::util::prefetch::prefetch(entity);
                    }
                    let id = ids[read];
                    let keep = match cols.slots.get(id) {
                        Some(slot) => cols.entities[slot.index()].as_mut().is_some_and(|entity| {
                            entity.names_unread()
                                && entity.take_names_unread(UnreadNamesAuthority::issue())
                        }),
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
    pub fn take_looks(&mut self) -> Touched {
        self.looks.take()
    }

    /// Note that an in-place write changed how `stable_id` draws: its type
    /// or a disguise it puts on.
    pub fn note_look(&mut self, stable_id: u64) {
        self.looks.note(stable_id, self.cols.slots.len());
    }

    /// Hint at an upcoming awake actor without touching its marks or focus.
    #[inline]
    pub fn warm_at_slot(&self, slot: EntitySlot) {
        if !crate::util::prefetch::ENABLED || !self.slot_matches(slot) {
            return;
        }
        let idx = slot.index();
        if self.sleeps_until_at(slot).is_some() {
            return;
        }
        if let Some(entity) = self.cols.entities[idx].as_ref() {
            crate::util::prefetch::prefetch(entity);
        }
    }

    /// Use the same hint for a turn that has only an ID or a stale slot.
    #[inline]
    pub fn warm_with_slot_hint(&self, hint: Option<EntitySlot>, stable_id: u64) {
        if crate::util::prefetch::ENABLED
            && let Some(slot) = hint
                .filter(|&slot| self.slot_matches(slot))
                .or_else(|| self.cols.slots.get(stable_id))
        {
            self.warm_at_slot(slot);
        }
    }

    /// Ask the processor to start loading what a planned move of the object
    /// at `slot` most often writes (`movement::parallel_pass`'s commit): the
    /// fields [`GameEntity::warm_movement_writes`] names. Sim-scale, results
    /// unchanged: it reads no entity, counts as no lookup and leaves the focus
    /// alone.
    #[inline]
    pub fn warm_movement_at(&self, slot: EntitySlot) {
        if !crate::util::prefetch::ENABLED || !self.slot_matches(slot) {
            return;
        }
        let idx = slot.index();
        crate::util::prefetch::prefetch(self.cols.hot.body_facing_ref(idx));
        if let Some(entity) = self.cols.entities[idx].as_ref() {
            entity.warm_movement_writes();
        }
    }

    /// How many mutable hand-outs the store has made (test builds only).
    #[cfg(any(test, feature = "test-support"))]
    pub fn hand_outs(&self) -> u64 {
        self.touched.hand_outs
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
        Self::default()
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
    pub const fn removals(&self) -> u64 {
        self.removals
    }

    /// The empty store a presentation copy of the world holds in place of
    /// the objects (`Simulation::presentation_copy`): drawing reads them
    /// from its presentation frame. Debug builds panic on a read of it, so a
    /// reader still reaching for the world's objects shows up in any draw.
    pub fn detached() -> Self {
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
    pub fn slot_matches(&self, slot: EntitySlot) -> bool {
        self.check_attached();
        self.cols.slots.matches(slot)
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

    /// Defer automatic slot compaction during a pass or delete drain so cached
    /// `EntitySlot` handles remain stable until [`Self::compact_if_needed`].
    #[inline]
    pub fn set_defer_compaction(&mut self, defer: bool) {
        self.defer_compaction = defer;
    }

    /// Monotonic counter bumped whenever existing `EntitySlot` handles may
    /// shift or regenerate (compaction, out-of-order insert, replacement).
    #[inline]
    pub fn slot_layout_version(&self) -> u64 {
        self.cols.slots.version()
    }

    /// The stored id of each slot, in ascending order. A removed entity's
    /// slot keeps its id until compaction drops the slot, so a table indexed
    /// by slot can check a slot it kept against this, and slot order is id
    /// order. Reading it counts no lookup.
    #[inline]
    pub fn slot_ids(&self) -> &[u64] {
        self.check_attached();
        self.cols.slots.ids()
    }

    /// Cache this object's slot or its absence for the rest of the turn.
    #[inline]
    pub fn focus(&mut self, stable_id: u64) {
        self.cols.slots.focus(stable_id, None);
    }

    /// Resolve `stable_id`'s live generational [`EntitySlot`], accepting an
    /// optional cached slot hint when its generation still matches so hot grid
    /// walks avoid hashing `stable_id`.
    #[inline]
    pub fn resolve_slot(&self, hint: Option<EntitySlot>, stable_id: u64) -> Option<EntitySlot> {
        if let Some(slot) = hint
            && self.slot_matches(slot)
        {
            debug_assert_eq!(self.cols.slots.ids()[slot.index()], stable_id);
            return Some(slot);
        }
        self.slot_of(stable_id)
    }

    /// Direct dense slot access by table index, returning `(slot, stable_id)`
    /// if the slot currently holds a live entity. Avoids the `slot_of(id)` index
    /// lookups during full-store scans such as `mark_resting_after_pass`.
    #[inline]
    pub fn live_slot_at(&self, index: usize) -> Option<(EntitySlot, u64)> {
        Some((self.cols.slots.at(index)?, self.cols.slots.ids()[index]))
    }

    /// Whether `slot` still refers to the same live entity.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn is_live_slot(&self, slot: EntitySlot) -> bool {
        self.slot_matches(slot)
    }

    /// Return the `stable_id` stored at `slot` if its generation still matches.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn id_at_slot(&self, slot: EntitySlot) -> Option<u64> {
        self.slot_matches(slot)
            .then(|| self.cols.slots.ids()[slot.index()])
    }

    /// Reuse-checked immutable lookup by generational [`EntitySlot`] alone.
    #[inline]
    pub fn get_slot(&self, slot: EntitySlot) -> Option<&GameEntity> {
        self.slot_matches(slot)
            .then(|| self.cols.entities[slot.index()].as_ref())
            .flatten()
    }

    /// Reuse-checked mutable lookup by generational [`EntitySlot`] alone.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn get_slot_mut(&mut self, slot: EntitySlot) -> Option<&mut GameEntity> {
        if !self.slot_matches(slot) {
            return None;
        }
        let idx = slot.index();
        let stable_id = self.cols.slots.ids()[idx];
        self.prepare_actor_edit(stable_id, idx);
        self.cols.entities[idx].as_mut()
    }

    /// Focus `stable_id` at a known `slot`, skipping the id-index hash lookup
    /// when `slot` still matches its live generation.
    #[inline]
    pub fn focus_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        self.cols.slots.focus(stable_id, Some(slot));
    }

    /// Direct-slot immutable lookup of `stable_id`, skipping the id-index hash
    /// lookup when `slot` still matches its live generation.
    #[inline]
    pub fn get_at_slot(
        &self,
        slot: EntitySlot,
        stable_id: u64,
    ) -> Option<(EntitySlot, &GameEntity)> {
        self.get_with_slot_hint(Some(slot), stable_id)
    }

    /// Resolve a live handle. Repeated reads of the focused ID skip the index.
    #[inline]
    pub fn slot_of(&self, stable_id: u64) -> Option<EntitySlot> {
        self.cols.slots.at(self.slot(stable_id)?)
    }

    /// Repeated reads of the focused ID skip the index. Only clients
    /// retaining a handle need the generation.
    #[inline]
    fn slot(&self, stable_id: u64) -> Option<usize> {
        self.check_attached();
        #[cfg(any(test, feature = "test-support"))]
        {
            use std::sync::atomic::Ordering;
            self.lookups[0].fetch_add(1, Ordering::Relaxed);
            if self.cols.slots.focused_id() != stable_id {
                self.lookups[1].fetch_add(1, Ordering::Relaxed);
            }
        }
        self.cols.slots.position(stable_id)
    }

    /// Clear all RadioClass-style live contacts involving `stable_id`.
    ///
    /// Idempotent. Safe if `stable_id` is absent.
    pub fn clear_radio_contacts_for(&mut self, stable_id: u64) {
        // The walk below writes every entity.
        self.wake_all();
        let stored = self.len();
        self.touched.note(stable_id, stored);
        if let Some(slot) = self.cols.slots.get(stable_id) {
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
    ///
    /// This is the raw store resolver: it intentionally keeps returning a
    /// logically dead row from `begin_uninit` until the frame-tail
    /// pending-delete drain physically removes it.
    ///
    /// Retained-coordinate readers and the native array/destructor walks may
    /// use this resolver. System passes that update, target, damage, trigger
    /// events or schedule work must use [`Self::get_if_object_alive`] /
    /// [`Self::get_mut_if_object_alive`] instead of hand-gating a raw row.
    #[inline]
    pub fn get(&self, stable_id: u64) -> Option<&GameEntity> {
        let slot = self.slot(stable_id)?;
        self.cols.entities[slot].as_ref()
    }

    /// Look up an entity only while its object-alive status still holds.
    ///
    /// Use this for update, targeting, damage, trigger-event and other live
    /// system paths that must not treat a logically dead row awaiting
    /// pending delete as an ordinary object. Native-array scans and
    /// destructor/coordinate readers intentionally keep using [`Self::get`]
    /// for pending-delete rows.
    #[inline]
    pub fn get_if_object_alive(&self, stable_id: u64) -> Option<&GameEntity> {
        if !self.is_object_alive(stable_id) {
            return None;
        }
        self.get(stable_id)
    }

    /// Mutable live-object lookup: returns `None` once `begin_uninit` cleared
    /// the hot alive byte, before pending delete removes the row.
    #[inline]
    pub fn get_mut_if_object_alive(&mut self, stable_id: u64) -> Option<&mut GameEntity> {
        if !self.is_object_alive(stable_id) {
            return None;
        }
        self.get_mut(stable_id)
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
        let slot = self.slot(stable_id)?;
        Some(from_cols(&self.cols.hot, slot))
    }

    /// Suspend `Foot+0x6B6` raw occupation writing while a mover carries `stable_id`.
    #[inline]
    pub fn suspend_foot_occupation(&mut self, stable_id: u64) {
        let Some(idx) = self.slot(stable_id) else {
            return;
        };
        self.note_entry_blocker_at(stable_id, idx);
        self.cols.rest.wake(idx);
        self.cols.hot.foot_occupation_enabled_mut(idx).suspend();
    }

    /// Direct-slot variant of [`Self::suspend_foot_occupation`] avoiding id hashing.
    #[inline]
    pub fn suspend_foot_occupation_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.slots.ids()[idx], stable_id);
            self.note_entry_blocker_at(stable_id, idx);
            self.cols.rest.wake_preserving_steady(idx);
            self.cols.hot.foot_occupation_enabled_mut(idx).suspend();
            return;
        }
        self.suspend_foot_occupation(stable_id);
    }

    /// Resume `Foot+0x6B6` raw occupation writing on arrival, warp, or new locomotor.
    #[inline]
    pub fn resume_foot_occupation(&mut self, stable_id: u64) {
        let Some(idx) = self.slot(stable_id) else {
            return;
        };
        self.note_entry_blocker_at(stable_id, idx);
        self.cols.rest.wake(idx);
        self.cols.hot.foot_occupation_enabled_mut(idx).resume();
    }

    /// IonBlast (`0x0053CF7F`) stores the ripple's signed pixel lift on `stable_id`.
    #[inline]
    pub fn lift_by_ion_blast(&mut self, stable_id: u64, pixels: i8) {
        let Some(idx) = self.slot(stable_id) else {
            return;
        };
        self.cols.rest.wake(idx);
        self.cols.hot.lift_by_ion_blast(idx, pixels);
    }

    /// FootAI (`0x004DAECA`) clears the transient draw lift if nonzero.
    #[inline]
    pub fn clear_ion_blast_lift(&mut self, stable_id: u64) {
        let Some(idx) = self.slot(stable_id) else {
            return;
        };
        if self.cols.hot.ion_blast_lift(idx) == 0 {
            return;
        }
        self.cols.rest.wake(idx);
        self.cols.hot.clear_ion_blast_lift(idx);
    }

    /// Direct-slot [`Self::clear_ion_blast_lift`] avoiding id-index hashing
    /// and cold entity loads.
    #[inline]
    pub fn clear_ion_blast_lift_at_slot(&mut self, slot: EntitySlot, stable_id: u64) {
        if self.slot_matches(slot) {
            let idx = slot.index();
            debug_assert_eq!(self.cols.slots.ids()[idx], stable_id);
            if self.cols.hot.ion_blast_lift(idx) != 0 {
                self.cols.rest.wake_preserving_steady(idx);
                self.cols.hot.clear_ion_blast_lift(idx);
            }
            return;
        }
        self.clear_ion_blast_lift(stable_id);
    }

    /// Mutate ordinary entity payload. Indexed identity is read through accessors;
    /// live ownership changes use the world lifecycle and `change_owner` below.
    /// Like [`Self::get`], this raw resolver keeps a logically dead row mutable
    /// for destructor callbacks until pending delete removes it; live-system
    /// mutation must use [`Self::get_mut_if_object_alive`] (or gate on
    /// `is_object_alive`).
    ///
    /// Replacing a stored entity wholesale is unsupported: remove/insert through
    /// the owning lifecycle instead so its indexes and registrations are updated.
    pub fn get_mut(&mut self, stable_id: u64) -> Option<&mut GameEntity> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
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
    pub fn get_mut_if(
        &mut self,
        stable_id: u64,
        admit: impl FnOnce(&GameEntity) -> bool,
    ) -> Option<&mut GameEntity> {
        let slot = self.slot(stable_id)?;
        // Read through a shared reference: only an admitted entity is
        // handed out and noted in the touch logs.
        if !admit(self.cols.entities[slot].as_ref()?) {
            return None;
        }
        self.prepare_actor_edit(stable_id, slot);
        self.cols.entities[slot].as_mut()
    }

    /// Update client-local lockstep control-group assignment (`Ctrl+0..9`) on
    /// `stable_id` without waking resting marks or recording touch-log
    /// hand-outs. In lockstep multiplayer, local control groups are UI-only
    /// state unread by simulation, hashes, blockers, or pointer expiry.
    pub fn assign_local_control_group_without_waking(
        &mut self,
        stable_id: u64,
        group: i32,
    ) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let Some(entity) = self.cols.entities[slot].as_mut() else {
            return false;
        };
        entity.assign_local_control_group(group);
        true
    }

    /// Check if an entity exists.
    #[inline]
    pub fn contains(&self, stable_id: u64) -> bool {
        self.slot(stable_id).is_some()
    }

    /// Number of entities in the store.
    pub fn len(&self) -> usize {
        self.check_attached();
        self.cols.slots.len()
    }

    /// Whether the store is empty.
    pub fn is_empty(&self) -> bool {
        self.check_attached();
        self.cols.slots.is_empty()
    }
}

#[cfg(all(test, tests_sim_world))]
#[path = "entity_store_tests.rs"]
mod tests;
