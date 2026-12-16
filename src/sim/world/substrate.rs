//! Shared object storage, registration order and spatial occupation authority.
//!
//! ObjectSubstrate owns the entity, animation, voxel-animation and particle-system
//! stores, independent Logic/display vectors, counters and occupation planes.
//! Terrain, projectile and wave stores remain in their mechanism owners and
//! participate in the same lifecycle dispatch and global object-ID namespace.
//!
//! Lifecycle operations live on Simulation because Reveal/Conceal/UnInit also
//! coordinate houses, terrain and other mechanism state. Storage order, active
//! Logic order and per-cell object order are distinct contracts. Field comments
//! identify serialized authority versus caches rebuilt after snapshot loading.
//!
//! Dependency rules: part of sim/; no presentation, audio or network dependency.

use serde::{Deserialize, Serialize};
use std::hash::Hash;

use super::LogicVector;
use crate::sim::anim_class::AnimStore;
use crate::sim::cell_rect::CellReservationGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::occupancy::{
    AirSlotGrid, HiddenOccupationGrid, OccupancyGrid, RawCellOccupationGrid,
};
use crate::sim::particles::ParticleSystemStore;
use crate::sim::voxel_anim::VoxelAnimStore;

pub use super::deferred_delete::{DeferredDeleteQueue, DeferredDeleteTicket};

/// Monotonic source for the AirTracker's registration order. Each airborne
/// entity stores the value assigned when it entered its bucket; this counter
/// hands out the next one. The sole mutator is `next()` — callers cannot mis-increment
/// or skip the saturating semantics. Serialized + hashed at its `ObjectSubstrate` field
/// (a `#[serde(transparent)]` + derived-`Hash` newtype is byte- and hash-identical to the
/// bare `u64` it replaces).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EnterOrderCounter(u64);

impl EnterOrderCounter {
    /// Fresh counter. Starts at 1; 0 is the reserved sentinel.
    pub(crate) const fn new() -> Self {
        Self(1)
    }

    /// Return the current order value and advance. Saturating — never wraps,
    /// matching the pre-consolidation `saturating_add(1)` at every assign-site.
    pub(crate) fn next(&mut self) -> u64 {
        let order = self.0;
        self.0 = self.0.saturating_add(1);
        order
    }

    /// Next value that will be handed out.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn current(self) -> u64 {
        self.0
    }
}

/// Monotonic per-instance id source (never reused). Each spawned object draws
/// the next value, so a stale reference degrades to `None` rather than
/// aliasing a reused slot. The sole mutator is `allocate`. Serialized + hashed
/// at its `ObjectSubstrate` field like `EnterOrderCounter`: the transparent
/// newtype is byte- and hash-identical to the bare `u64` it replaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StableIdCursor(u64);

impl StableIdCursor {
    /// Fresh cursor. Starts at 1; 0 is the reserved sentinel.
    pub(crate) const fn new() -> Self {
        Self(1)
    }

    /// Next value `allocate` hands out.
    pub(crate) const fn peek(self) -> u64 {
        self.0
    }

    /// Sole stable-ID allocator, also used while a constructor borrows the
    /// map and other disjoint substrate fields. Native numeric IDs have their
    /// separate Scenario cursor; every Rust object shares this namespace.
    pub(crate) fn allocate(&mut self, entities: &EntityStore) -> u64 {
        let id = self.0;
        // Fixtures may insert entities directly without advancing the cursor.
        #[cfg(any(test, feature = "test-support"))]
        let id = {
            let mut id = id;
            while entities.contains(id) {
                id += 1;
            }
            id
        };
        #[cfg(not(any(test, feature = "test-support")))]
        debug_assert!(!entities.contains(id), "stable id {id} is already live");
        self.0 = id.saturating_add(1);
        id
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, next: u64) {
        self.0 = next;
    }
}

/// Declares [`ObjectKind`] and [`ObjectKind::ALL`] from one list, so every
/// walk over `ALL` covers a new kind.
macro_rules! object_kinds {
    ($($(#[$doc:meta])* $kind:ident,)+) => {
        /// The ObjectClass kinds the stores hold, one per store. Object IDs are
        /// unique across stores (one monotonic `next_stable_object_id`
        /// namespace), so an ID names one kind ([`Simulation::classify_object`]).
        /// Each lifecycle dispatch matches on the kind without a wildcard, so a
        /// new kind must take a side in every one:
        ///
        /// | Kind | Logic | Pointer expiry | Ready to delete |
        /// | --- | --- | --- | --- |
        /// | `Entity` | member | listens | `!ObjectAlive` |
        /// | `Anim` | member | listens | out of Logic |
        /// | `VoxelAnim` | member | Object's (`0x005F5230`): nothing to clear | VERA removes it on its AI's Delete (`visit_voxel_anim`); native's UnInit (`0x005F65F0`) queues it |
        /// | `Spotlight` | member | `0x00436A00`, apart from the roster | `!ObjectAlive` |
        /// | `ParticleSystem` | member | listens | done and empty (`0x0062FE60`) |
        /// | `Terrain` | member | `0x0071CFD0`: Object's retained successor relink | dead and out of Logic |
        /// | `Projectile` | member | listens | out of Logic |
        /// | `Wave` | member | listens | out of Logic |
        /// | `Smudge` | never | Object's: nothing to clear | `!ObjectAlive` |
        /// | `Particle` | never: its type's Logic byte (`+0x234`, zeroed at `0x00644DB5`) is clear, so Unlimbo skips RegisterObject (`0x005F4FEF`); its system runs it | Object's: nothing to clear | `!ObjectAlive` (`0x005F6690`) |
        ///
        /// A snapshot restore registers every kind's IDs (`RestoredObjectIndex`).
        ///
        /// [`Simulation::classify_object`]: super::Simulation::classify_object
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum ObjectKind {
            $($(#[$doc])* $kind,)+
        }

        impl ObjectKind {
            /// Every kind, in the order [`Simulation::classify_object`] probes
            /// the stores it has not already asked.
            ///
            /// [`Simulation::classify_object`]: super::Simulation::classify_object
            pub(crate) const ALL: [Self; [$(ObjectKind::$kind),+].len()] = [$(Self::$kind),+];
        }
    };
}

object_kinds! {
    Entity,
    Anim,
    VoxelAnim,
    Spotlight,
    ParticleSystem,
    Terrain,
    Projectile,
    Wave,
    Smudge,
    /// A `ParticleClass` (vtable `0x007EF954`) in its system or detached
    /// from it; the Display Air layer holds it (`reveal_particle`). Finding
    /// one walks the systems, so it is probed last.
    Particle,
}

impl ObjectKind {
    /// Whether this kind's objects join LogicClass (`RegisterObject @
    /// 0x0055BAA0`). A smudge never does, and a particle is run by its
    /// system's AI.
    pub(crate) const fn joins_logic(self) -> bool {
        match self {
            Self::Smudge | Self::Particle => false,
            Self::Entity
            | Self::Anim
            | Self::VoxelAnim
            | Self::Spotlight
            | Self::ParticleSystem
            | Self::Terrain
            | Self::Projectile
            | Self::Wave => true,
        }
    }
}

/// Owns the active-object order and the substrate's monotonic counters. Field
/// paths are `Simulation.substrate.*`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectSubstrate {
    /// Monotonic per-instance id source shared by every object store.
    pub(crate) next_stable_object_id: StableIdCursor,
    /// Monotonic source for the independently ordered AirTracker. Cell lists
    /// keep their own insertion order. See `EnterOrderCounter`.
    pub(crate) next_air_tracker_order: EnterOrderCounter,
    /// LogicClass active-object vector — the authority on AI visitation order.
    /// Tail-append on reveal, compacting-remove on conceal. Serialized verbatim.
    #[serde(default)]
    pub(crate) logic: LogicVector,
    /// Independent persistent DisplayClass layers, including the Ground vector
    /// read by crate effects. Never reconstructed from Logic or storage order.
    pub(crate) display: super::display_layers::DisplayLayers,
    /// Actual CellClass-style memberships/order, preserved across save/restore.
    /// Cell483C10/4839F0 saves and swizzles its ground/deck heads; rebuilding
    /// from current locomotor phase or terrain cannot recover those histories.
    pub(crate) occupancy: OccupancyGrid,
    /// Authoritative raw CellClass occupation bytes. These destructive
    /// OR/AND-not bytes are serialized verbatim and are never rebuilt from
    /// entity lists.
    #[serde(default)]
    pub(crate) raw_cell_occupation: RawCellOccupationGrid,
    /// Separate authoritative building hidden-object counters. Serialized
    /// verbatim because RemoveOccupy's enter-only cancellation is not
    /// reconstructible from the currently placed entity set.
    #[serde(default)]
    pub(crate) hidden_occupation: HiddenOccupationGrid,
    /// Authoritative CellClass `+0xE0` AltObject slots — the one airborne
    /// object each cell holds. Serialized verbatim: a hovering Jumpjet's claim
    /// is not reconstructible from its position or locomotor phase.
    #[serde(default)]
    pub(crate) air_slots: AirSlotGrid,
    /// Authoritative CellClass `+0xDC` per-house Building base reservations,
    /// including the single shared dummy CellClass mask.
    #[serde(default)]
    pub(crate) base_reservations: CellReservationGrid,
    /// Plain-struct entity storage (dense, in stable_id order, + infantry registry).
    /// The authoritative object store — serialized verbatim (NOT skipped).
    pub(crate) entities: EntityStore,
    /// Authoritative controller→CaptureManagerClass records. Entity manager
    /// boxes are derived read/save caches; a load rebuilds this table.
    #[serde(skip)]
    pub(crate) capture_managers: crate::sim::capture_manager::CaptureManagerStore,
    /// Authoritative parent→SpawnManagerClass records. Entity manager boxes
    /// are derived read/save caches; a load rebuilds this table.
    #[serde(skip)]
    pub(crate) spawn_managers: crate::sim::spawn_manager::SpawnManagerStore,
    /// Authoritative master→SlaveManagerClass records. No entity slot
    /// mirrors them: a current save carries the table, and an old layout's
    /// entity cache is moved here by the layout converter.
    #[serde(skip)]
    pub(crate) slave_managers: crate::sim::slave_manager::SlaveManagerStore,
    /// Authoritative entity→CloakRuntime records. Entity cloak boxes are
    /// derived read/save caches; a load rebuilds this table.
    #[serde(skip)]
    pub(crate) cloaks: crate::sim::cloak_disguise::CloakStore,
    /// Authoritative entity→Miner records (harvester hold and latches). The
    /// entity carries no copy; a load rebuilds this table.
    #[serde(skip)]
    pub(crate) miners: crate::sim::miner::MinerStore,
    /// Synchronous Phobos limbo hook controls. Not saved: between frames they
    /// are on exactly when the game plays Phobos, and a load settles them so.
    #[serde(skip)]
    pub(crate) phobos_limbo_control: crate::sim::world::gated::PhobosLimboControl,
    /// Separate AnimClass registry sharing the global object ID namespace and
    /// LogicVector with entities.
    #[serde(default)]
    pub(crate) anims: AnimStore,
    /// What new discoveries left for the world
    /// ([`crate::sim::world::DiscoveryFollowUp`]); never saved: the world
    /// applies them in the frame that left them.
    #[serde(skip)]
    pub(crate) discovery_follow_ups: crate::sim::world::DiscoveryFollowUps,
    /// What calls left for the world ([`crate::sim::world::CallFollowUp`]):
    /// the locomotor stops' follow-ups and damage notes. Never saved: the
    /// caller that called into the chain applies them before it goes on.
    #[serde(skip)]
    pub(crate) call_follow_ups: crate::sim::world::CallFollowUps,
    /// `VoxelAnimClass` registry — the flying VXL debris a death throws. Shares
    /// the global object-ID namespace and the LogicVector with entities and
    /// anims, exactly as native's `VoxelAnimClass::Constructor` does through
    /// `AbstractClass::Create_ID` and `ObjectClass::Unlimbo`.
    #[serde(default)]
    pub(crate) voxel_anims: VoxelAnimStore,
    #[serde(default)]
    pub(crate) spotlights: super::spotlight::SpotlightStore,
    /// ParticleSystemClass registry. Systems share the global object-ID
    /// namespace and LogicVector; individual particles remain container-owned.
    #[serde(default)]
    pub(crate) particle_systems: ParticleSystemStore,
    /// Deferred-delete queue (the native `PendingDeleteList`). Ordered tickets may
    /// survive a Rust snapshot boundary: between enqueue and the ordinary late
    /// drain an entity remains resolvable in storage while its independent
    /// lifecycle facts describe dead/limbo/cell/logic state. Serialized verbatim;
    /// the state hash folds queue identities in insertion order.
    #[serde(default)]
    pub(crate) pending_delete: DeferredDeleteQueue,
    /// Buildings whose Temporal online latch changed since the last factory
    /// sweep, in order, for the Ares factory queue refresh
    /// (`building_power::ares_refresh_temporal_factories`). Empty in a game
    /// without Ares.
    #[serde(default)]
    ares_temporal_factory_refresh: Vec<u64>,
}

impl ObjectSubstrate {
    /// The buildings waiting for the Ares factory queue refresh, in order.
    pub(crate) fn ares_temporal_factory_refresh(&self) -> &[u64] {
        &self.ares_temporal_factory_refresh
    }

    /// A building's Temporal online latch changed: queue it for the next
    /// factory sweep.
    pub(crate) fn queue_ares_temporal_factory_refresh(&mut self, id: u64) {
        self.ares_temporal_factory_refresh.push(id);
    }

    /// The factory sweep takes the queued buildings and leaves none.
    pub(crate) fn take_ares_temporal_factory_refresh(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.ares_temporal_factory_refresh)
    }
}

impl ObjectSubstrate {
    /// Fresh substrate for a new world. Counters start at 1 (0 is a reserved
    /// sentinel), matching the pre-consolidation `Simulation::new` initializers.
    pub(crate) fn new() -> Self {
        Self {
            next_stable_object_id: StableIdCursor::new(),
            next_air_tracker_order: EnterOrderCounter::new(),
            logic: LogicVector::new(),
            display: Default::default(),
            occupancy: OccupancyGrid::new(),
            raw_cell_occupation: RawCellOccupationGrid::new(),
            hidden_occupation: HiddenOccupationGrid::new(),
            air_slots: AirSlotGrid::default(),
            base_reservations: CellReservationGrid::new(),
            entities: EntityStore::new(),
            capture_managers: Default::default(),
            spawn_managers: Default::default(),
            slave_managers: Default::default(),
            cloaks: Default::default(),
            miners: Default::default(),
            phobos_limbo_control: Default::default(),
            anims: AnimStore::default(),
            discovery_follow_ups: Default::default(),
            call_follow_ups: Default::default(),
            voxel_anims: VoxelAnimStore::default(),
            spotlights: Default::default(),
            particle_systems: ParticleSystemStore::default(),
            pending_delete: DeferredDeleteQueue::default(),
            ares_temporal_factory_refresh: Vec::new(),
        }
    }
}

impl ObjectSubstrate {
    /// Install the authoritative tables that still have an entity read cache
    /// (capture, cloak) into every entity. A load calls this once after the
    /// tables are in place; runtime writers keep the two in step themselves.
    /// The slave manager, the miner and the spawn manager have no entity cache.
    pub(crate) fn mirror_manager_caches(&mut self) {
        for id in self.entities.keys_sorted() {
            let capture_manager = self.capture_managers.records().get(&id).cloned();
            let cloak = self.cloaks.records().get(&id).copied();
            let Some(entity) = self.entities.get_mut(id) else {
                continue;
            };
            match capture_manager {
                Some(record) => entity.install_capture_manager(Box::new(record)),
                None => entity.clear_capture_manager(),
            }
            entity.install_cloak(cloak.map(Box::new));
        }
        #[cfg(debug_assertions)]
        {
            self.debug_assert_capture_managers();
            self.debug_assert_spawn_managers();
            self.debug_assert_cloaks();
        }
    }
}

impl ObjectSubstrate {
    /// Shared identity source for every modeled runtime `AbstractClass` analogue.
    ///
    /// `AbstractClass::Create_ID @ 0x00410230` delegates to
    /// `ScenarioClass::NextUniqueID @ 0x0068BCB0`; individual stores therefore
    /// must not own independent counters.
    pub fn allocate_stable_id(&mut self) -> u64 {
        self.next_stable_object_id.allocate(&self.entities)
    }

    /// Restore-time validation of the substrate's monotonic counters and the
    /// deserialized LogicVector (F13; moved verbatim from
    /// `restore_after_snapshot_load`, which remains the ordered coordinator).
    /// Returns the validated logic-member set so the coordinator's store
    /// cross-checks read exactly what was admitted here.
    pub(crate) fn validate_restored_counters_and_logic(
        &self,
        highest_id: u64,
        identities: &std::collections::BTreeMap<u64, &'static str>,
    ) -> Result<std::collections::BTreeSet<u64>, crate::sim::snapshot_restore::SnapshotRestoreError> {
        use crate::sim::snapshot_restore::SnapshotRestoreError;
        if self.next_stable_object_id.peek() <= highest_id {
            return Err(SnapshotRestoreError::ObjectIdCounterBehind {
                next_id: self.next_stable_object_id.peek(),
                highest_id,
            });
        }

        let mut seen_logic = std::collections::BTreeSet::new();
        for &object_id in self.display.ordered_ids() {
            if !identities.contains_key(&object_id) {
                return Err(SnapshotRestoreError::MissingDisplayIdentity { object_id });
            }
        }
        for object_id in self.logic.iter() {
            if !seen_logic.insert(object_id) {
                return Err(SnapshotRestoreError::DuplicateLogicIdentity { object_id });
            }
            if !identities.contains_key(&object_id) {
                return Err(SnapshotRestoreError::MissingLogicIdentity { object_id });
            }
        }
        Ok(seen_logic)
    }

    // State-hash folds over substrate-owned occupation state (F13).
    // Called from `state_hash` at fixed positions; the fold
    // order and byte layout are part of the hash contract.

    /// Fold the authoritative sparse raw occupation bytes without conflating
    /// coordinates or the ground/deck planes. Empty raw state contributes no
    /// bytes, preserving established hashes while every modeled zero remains
    /// represented canonically by the absence of a sparse entry.
    pub(crate) fn fold_raw_cell_occupation(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(dummy) = self.raw_cell_occupation.dummy_for_hash() {
            b"raw-dummy-occupation-v1".hash(hasher);
            dummy.hash(hasher);
        }
        let entry_count = self.raw_cell_occupation.entry_count();
        if entry_count == 0 {
            return;
        }

        b"raw-cell-occupation-v2".hash(hasher);
        entry_count.hash(hasher);
        for (rx, ry, ground, deck, ground_owner, deck_owner) in self.raw_cell_occupation.entries() {
            0xC1u8.hash(hasher); // entry delimiter
            rx.hash(hasher);
            ry.hash(hasher);
            0u8.hash(hasher); // ground-plane tag
            ground.hash(hasher);
            1u8.hash(hasher); // deck-plane tag
            deck.hash(hasher);
            ground_owner.hash(hasher);
            deck_owner.hash(hasher);
        }
    }

    /// Fold the cell AltObject slots. Empty stays silent so a save with no
    /// hovering Jumpjet hashes exactly as it did before the slots existed.
    pub(crate) fn fold_air_slots(&self, hasher: &mut impl std::hash::Hasher) {
        let entry_count = self.air_slots.entry_count();
        if entry_count == 0 {
            return;
        }

        b"cell-air-slots-v1".hash(hasher);
        entry_count.hash(hasher);
        for (rx, ry, owner) in self.air_slots.entries() {
            rx.hash(hasher);
            ry.hash(hasher);
            owner.hash(hasher);
        }
    }

    pub(crate) fn fold_hidden_occupation(&self, hasher: &mut impl std::hash::Hasher) {
        let entry_count = self.hidden_occupation.entry_count();
        if entry_count == 0 {
            return;
        }

        b"hidden-cell-occupation-v1".hash(hasher);
        entry_count.hash(hasher);
        for (rx, ry, count) in self.hidden_occupation.entries() {
            rx.hash(hasher);
            ry.hash(hasher);
            count.hash(hasher);
        }
    }

    pub(crate) fn fold_base_reservations(&self, hasher: &mut impl std::hash::Hasher) {
        b"building-base-reservation-v1".hash(hasher);
        let entry_count = self.base_reservations.entries().len();
        entry_count.hash(hasher);
        for (rx, ry, mask) in self.base_reservations.entries() {
            rx.hash(hasher);
            ry.hash(hasher);
            (mask as u32).hash(hasher);
            if mask > u128::from(u32::MAX) {
                // An impossible cell coordinate distinguishes the upper words
                // from the next real cell. Legacy cells keep their four bytes.
                u16::MAX.hash(hasher);
                (mask >> u32::BITS).hash(hasher);
            }
        }
        let dummy = self.base_reservations.dummy_mask();
        (dummy as u32).hash(hasher);
        if dummy > u128::from(u32::MAX) {
            b"extended-reservation-dummy".hash(hasher);
            (dummy >> u32::BITS).hash(hasher);
        }
    }
}

impl Default for ObjectSubstrate {
    fn default() -> Self {
        Self::new()
    }
}
