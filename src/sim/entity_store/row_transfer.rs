//! Checked native row transfer between EntityStore instances.
//!
//! A row is the complete six-column native record (`GameEntity`, hot SoA row,
//! damage fires, voxel recoil, rocking and berserk). These entry points move
//! those values by ownership without serialization, clone, UnInit or
//! reconstruction. Stable IDs and the canonical stable-ID order remain the
//! native identity; physical region ownership is stored separately and is
//! updated through the explicit destination region.
//!
//! `prepare_row_transfer` performs the complete preflight (quiescent stores,
//! source/destination region configuration, existing IDs, live row generations,
//! destination ID absence, canonical ascending order and caller-supplied
//! capacity). Its opaque token can only be consumed by `apply`. Every
//! rejection before the first write leaves both stores unchanged.

use std::collections::BTreeSet;

use super::{EntitySlot, EntityStore, SpatialRow};
use crate::sim::combat::BerserkState;
use crate::util::sparse::Sparse;

/// Reason a native row transfer was refused. All variants returned by
/// `prepare_row_transfer` and `PreparedRowTransfer::validate` occur before any
/// store write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowTransferError {
    /// A store is detached or currently inside a native pass.
    UnsupportedState,
    /// The request contains no actors.
    EmptyBatch,
    /// Actor ID zero is reserved and cannot be migrated.
    InvalidActor,
    /// The request repeats an actor ID.
    DuplicateActor,
    /// Actors must be given in canonical ascending stable-ID order.
    InvalidOrder,
    /// The actor does not exist in the source store.
    UnknownActor,
    /// The source row generation, slot layout or physical region changed.
    StaleRow,
    /// The source or destination store changed after preparation.
    StaleFence,
    /// The store's partition mode does not match the supplied region owner.
    InvalidOwner,
    /// The row is no longer stored in the declared source region.
    SourceOwnerMismatch,
    /// The destination store already contains the actor ID.
    DestinationConflict,
    /// Source and destination owners are identical.
    SameOwner,
    /// Destination store or region capacity would be exceeded.
    InsufficientDestination,
    /// The ownership epoch cannot be advanced (checked arithmetic).
    EpochExhausted,
}

/// Exact live-row generation handle inside one EntityStore.
///
/// The handle binds the stable actor ID, its generational `EntitySlot`, the
/// store's slot layout version and, for regionalized stores, the physical
/// `RegionKey` bucket. A replacement, removal, relocation, out-of-order insert
/// or compaction retires it. It is not a serializable or cross-store identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowHandle {
    actor: u64,
    slot: EntitySlot,
    layout_version: u64,
    region: Option<super::RegionKey>,
}

impl RowHandle {
    pub fn actor(self) -> u64 { self.actor }
    pub fn region(self) -> Option<super::RegionKey> { self.region }
}

/// Structural identity of one store at preflight time. Any insert, replace,
/// remove, compaction, relocation, install or clone advances one of these
/// fields, so a prepared transfer cannot write against a changed store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowStoreFence {
    rows: usize,
    layout_version: u64,
    store_epoch: u64,
}

impl RowStoreFence {
    pub fn rows(self) -> usize { self.rows }
    pub fn layout_version(self) -> u64 { self.layout_version }
    pub fn store_epoch(self) -> u64 { self.store_epoch }
}

/// Caller-supplied capacity for a destination store and, when regionalized,
/// one destination physical region. The counts are live row counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowTransferLimits {
    pub destination_rows: usize,
    pub destination_region_rows: usize,
}

impl RowTransferLimits {
    pub const UNBOUNDED: Self = Self {
        destination_rows: usize::MAX,
        destination_region_rows: usize::MAX,
    };

    pub const fn new(destination_rows: usize, destination_region_rows: usize) -> Self {
        Self { destination_rows, destination_region_rows }
    }
}

/// Refused native insertion: the destination store was not written and the
/// complete row is returned to the caller so a refusal never destroys state.
pub struct RowInsertRefusal {
    pub error: RowTransferError,
    pub row: SpatialRow,
}

impl std::fmt::Debug for RowInsertRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RowInsertRefusal")
            .field("error", &self.error)
            .field("actor", &self.row.actor_id())
            .finish()
    }
}

/// One native single-row or batch transfer request between two stores.
/// `actors` must be non-empty, unique and strictly ascending (canonical
/// stable-ID order). `source_region` must be `Some` exactly when the source
/// store has regional columns installed; `destination_region` likewise for
/// the destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowTransferRequest {
    pub actors: Vec<u64>,
    pub source_region: Option<super::RegionKey>,
    pub destination_region: Option<super::RegionKey>,
}

impl RowTransferRequest {
    pub fn single(
        actor: u64,
        source_region: Option<super::RegionKey>,
        destination_region: Option<super::RegionKey>,
    ) -> Self {
        Self { actors: vec![actor], source_region, destination_region }
    }

    pub fn batch(
        actors: impl IntoIterator<Item = u64>,
        source_region: Option<super::RegionKey>,
        destination_region: Option<super::RegionKey>,
    ) -> Self {
        Self { actors: actors.into_iter().collect(), source_region, destination_region }
    }
}

/// Result of one consumed native row transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowTransferReport {
    pub moved: usize,
    pub actors: Vec<u64>,
    pub destination_region: Option<super::RegionKey>,
}

/// Opaque one-shot native transfer token produced by
/// `EntityStore::prepare_row_transfer`. It owns the pinned row handles and
/// store fences; fields are private and it is neither Clone nor serializable.
#[derive(Debug)]
pub struct PreparedRowTransfer {
    actors: Vec<u64>,
    handles: Vec<RowHandle>,
    source_region: Option<super::RegionKey>,
    destination_region: Option<super::RegionKey>,
    source_fence: RowStoreFence,
    destination_fence: RowStoreFence,
    limits: RowTransferLimits,
}

impl PreparedRowTransfer {
    pub fn actor_ids(&self) -> &[u64] { &self.actors }
    pub fn row_count(&self) -> usize { self.actors.len() }
    pub fn source_region(&self) -> Option<super::RegionKey> { self.source_region }
    pub fn destination_region(&self) -> Option<super::RegionKey> { self.destination_region }

    /// Revalidate the pinned fences, row handles, destination ID absence and
    /// capacity without writing. Multi-store coordinators can validate every
    /// prepared token before consuming the first one.
    pub fn validate(
        &self,
        source: &EntityStore,
        destination: &EntityStore,
    ) -> Result<(), RowTransferError> {
        if source.row_store_fence() != self.source_fence
            || destination.row_store_fence() != self.destination_fence
        {
            return Err(RowTransferError::StaleFence);
        }
        match (source.cols.regional_storage.is_some(), self.source_region) {
            (true, Some(_)) | (false, None) => {}
            _ => return Err(RowTransferError::InvalidOwner),
        }
        match (destination.cols.regional_storage.is_some(), self.destination_region) {
            (true, Some(_)) | (false, None) => {}
            _ => return Err(RowTransferError::InvalidOwner),
        }
        if !source.spatial_rows_extractable() || !destination.spatial_rows_extractable() {
            return Err(RowTransferError::UnsupportedState);
        }
        for (&actor, &handle) in self.actors.iter().zip(&self.handles) {
            if handle.actor() != actor || source.row_handle(actor) != Some(handle) {
                return Err(RowTransferError::StaleRow);
            }
            source.validate_row_handle(handle)?;
            if handle.region() != self.source_region {
                return Err(RowTransferError::SourceOwnerMismatch);
            }
            if destination.contains(actor) {
                return Err(RowTransferError::DestinationConflict);
            }
        }
        if destination.len().saturating_add(self.actors.len()) > self.limits.destination_rows {
            return Err(RowTransferError::InsufficientDestination);
        }
        if let Some(region) = self.destination_region
            && destination.regional_live_rows(region).saturating_add(self.actors.len())
                > self.limits.destination_region_rows
        {
            return Err(RowTransferError::InsufficientDestination);
        }
        Ok(())
    }

    /// Consume the token, validate everything once more before the first write,
    /// then take all rows by move and insert them into the destination. Any
    /// failure is returned before any write; after the validated point the
    /// take/insert calls are infallible (an internal invariant failure is a
    /// fail-stop panic, never a partial success).
    pub fn apply(
        self,
        source: &mut EntityStore,
        destination: &mut EntityStore,
    ) -> Result<RowTransferReport, RowTransferError> {
        self.validate(source, destination)?;
        let mut rows = Vec::with_capacity(self.handles.len());
        for &handle in &self.handles {
            rows.push(source.take_spatial_row(handle).expect("preflighted native row handle"));
        }
        for row in rows {
            destination
                .insert_transferred_row(row, self.destination_region)
                .expect("preflighted native destination row");
        }
        source.compact_if_needed();
        Ok(RowTransferReport {
            moved: self.actors.len(),
            actors: self.actors,
            destination_region: self.destination_region,
        })
    }
}

impl EntityStore {
    /// Structural fence capturing live row count, slot layout version and store
    /// mutation epoch. Not serialized or hashed.
    pub fn row_store_fence(&self) -> RowStoreFence {
        RowStoreFence {
            rows: self.cols.slots.len(),
            layout_version: self.cols.slots.version(),
            store_epoch: self.cols.store_epoch,
        }
    }

    /// Native store mutation epoch (structural changes only). Not game state.
    pub fn store_epoch(&self) -> u64 { self.cols.store_epoch }

    /// Capture the exact live-row generation handle, or `None` when absent.
    pub fn row_handle(&self, actor: u64) -> Option<RowHandle> {
        let slot = self.slot_of(actor)?;
        let region = if self.cols.regional_storage.is_some() {
            self.cols.entities.region(slot.index())
        } else {
            None
        };
        Some(RowHandle {
            actor,
            slot,
            layout_version: self.cols.slots.version(),
            region,
        })
    }

    /// Validate a previously issued row handle without writing. Checks that the
    /// row is still live with the exact slot generation, that slot layout and
    /// physical region are unchanged, and that every hot column follows the
    /// same region as the cold entity row.
    pub fn validate_row_handle(&self, handle: RowHandle) -> Result<(), RowTransferError> {
        if !self.spatial_rows_extractable() {
            return Err(RowTransferError::UnsupportedState);
        }
        if self.cols.slots.version() != handle.layout_version
            || self.slot_of(handle.actor) != Some(handle.slot)
            || self.cols.entities[handle.slot.index()].is_none()
        {
            return Err(RowTransferError::StaleRow);
        }
        let region = if self.cols.regional_storage.is_some() {
            self.cols.entities.region(handle.slot.index())
        } else {
            None
        };
        if region != handle.region {
            return Err(RowTransferError::StaleRow);
        }
        if let Some(region) = handle.region
            && !self.cols.hot.matches_region(handle.slot.index(), region)
        {
            return Err(RowTransferError::UnsupportedState);
        }
        Ok(())
    }

    /// Preflight a single-row or batch native transfer between this source
    /// store and `destination`. Performs no writes.
    pub fn prepare_row_transfer(
        &self,
        destination: &EntityStore,
        request: &RowTransferRequest,
        limits: RowTransferLimits,
    ) -> Result<PreparedRowTransfer, RowTransferError> {
        if request.actors.is_empty() {
            return Err(RowTransferError::EmptyBatch);
        }
        if !self.spatial_rows_extractable() || !destination.spatial_rows_extractable() {
            return Err(RowTransferError::UnsupportedState);
        }
        match (self.cols.regional_storage.is_some(), request.source_region) {
            (true, Some(_)) | (false, None) => {}
            _ => return Err(RowTransferError::InvalidOwner),
        }
        match (destination.cols.regional_storage.is_some(), request.destination_region) {
            (true, Some(_)) | (false, None) => {}
            _ => return Err(RowTransferError::InvalidOwner),
        }
        let mut unique = BTreeSet::new();
        let mut previous = None;
        for &actor in &request.actors {
            if actor == 0 {
                return Err(RowTransferError::InvalidActor);
            }
            if !unique.insert(actor) {
                return Err(RowTransferError::DuplicateActor);
            }
            if previous.is_some_and(|last| actor <= last) {
                return Err(RowTransferError::InvalidOrder);
            }
            previous = Some(actor);
        }
        let mut handles = Vec::with_capacity(request.actors.len());
        for &actor in &request.actors {
            let handle = self.row_handle(actor).ok_or(RowTransferError::UnknownActor)?;
            if handle.region() != request.source_region {
                return Err(RowTransferError::SourceOwnerMismatch);
            }
            self.validate_row_handle(handle)?;
            if destination.contains(actor) {
                return Err(RowTransferError::DestinationConflict);
            }
            handles.push(handle);
        }
        if destination.len().saturating_add(request.actors.len()) > limits.destination_rows {
            return Err(RowTransferError::InsufficientDestination);
        }
        if let Some(region) = request.destination_region
            && destination.regional_live_rows(region).saturating_add(request.actors.len())
                > limits.destination_region_rows
        {
            return Err(RowTransferError::InsufficientDestination);
        }
        Ok(PreparedRowTransfer {
            actors: request.actors.clone(),
            handles,
            source_region: request.source_region,
            destination_region: request.destination_region,
            source_fence: self.row_store_fence(),
            destination_fence: destination.row_store_fence(),
            limits,
        })
    }

    /// Take one complete six-column native row by move. All checks happen
    /// before the first write: unsupported state, stale handle, missing slot or
    /// inconsistent regional hot columns return an error and leave the store
    /// byte-for-byte unchanged. On success the source slot becomes a tombstone
    /// (the caller may compact later) and every source regional address is
    /// retired.
    pub fn take_spatial_row(&mut self, handle: RowHandle) -> Result<SpatialRow, RowTransferError> {
        self.validate_row_handle(handle)?;
        let slot = handle.slot.index();
        if self.cols.entities[slot].is_none() {
            return Err(RowTransferError::StaleRow);
        }
        let removed_slot = self.cols.slots.remove(handle.actor);
        debug_assert_eq!(removed_slot, Some(slot));
        assert_eq!(removed_slot, Some(slot), "validated native row slot");
        self.retire_regional_addresses();
        self.cols.rest.wake(slot);
        self.blocker_changes.mark(slot);
        let cols = &mut self.cols;
        let hot = cols.hot.take_row(slot);
        let damage_fires = std::mem::replace(&mut cols.damage_fires[slot], Sparse::EMPTY);
        let voxel_recoil = cols.voxel_recoil[slot].take();
        let rocking = cols.rocking[slot].take();
        let berserk = std::mem::replace(&mut cols.berserk[slot], BerserkState::CALM);
        let entity = cols.entities[slot].take().expect("validated native row");
        cols.indexes.remove(handle.actor, &entity);
        cols.classes.remove(slot);
        let stored = self.cols.slots.len();
        self.touched.note(handle.actor, stored);
        self.looks.note(handle.actor, stored);
        Ok(SpatialRow::from_parts(entity, hot, damage_fires, voxel_recoil, rocking, berserk))
    }

    /// Insert one complete six-column native row by move into an explicit
    /// destination owner. Existing stable IDs are refused, so a transferred
    /// row can never silently overwrite a destination actor. A refusal returns
    /// the untouched row to the caller and leaves the destination store
    /// unchanged.
    pub fn insert_transferred_row(
        &mut self,
        row: SpatialRow,
        destination_region: Option<super::RegionKey>,
    ) -> Result<u64, RowInsertRefusal> {
        let actor = row.actor_id();
        if !self.spatial_rows_extractable() {
            return Err(RowInsertRefusal { error: RowTransferError::UnsupportedState, row });
        }
        if actor == 0 {
            return Err(RowInsertRefusal { error: RowTransferError::InvalidActor, row });
        }
        match (self.cols.regional_storage.is_some(), destination_region) {
            (true, Some(_)) | (false, None) => {}
            _ => return Err(RowInsertRefusal { error: RowTransferError::InvalidOwner, row }),
        }
        if self.contains(actor) {
            return Err(RowInsertRefusal { error: RowTransferError::DestinationConflict, row });
        }
        let (mut entity, hot, damage_fires, voxel_recoil, rocking, berserk) = row.into_parts();
        let _ = entity.note_names();
        let stored = self.len();
        self.touched.note(actor, stored);
        self.looks.note(actor, stored);
        self.retire_regional_addresses();
        let (index, changed_owner) = self.cols.put_in_region(
            actor,
            entity,
            hot,
            damage_fires,
            voxel_recoil,
            rocking,
            berserk,
            destination_region.unwrap_or((0, 0)),
        );
        if changed_owner {
            self.owner_changes = self.owner_changes.wrapping_add(1);
        }
        self.blocker_changes.mark(index);
        Ok(actor)
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use super::super::HotRow;
    use crate::rules::recoil::RecoilControl;
    use crate::sim::combat::BerserkState;
    use crate::sim::game_entity::voxel_recoil_state::{Recoil, VoxelRecoil};
    use crate::sim::game_entity_state::GameEntity;
    use crate::sim::rocking::rocking_state::RockingState;
    use crate::util::native_x87::NativeF32Bits;
    use std::collections::BTreeMap;

    fn save(store: &EntityStore) -> Vec<u8> {
        crate::util::save_codec::serialize(store).unwrap()
    }

    fn recoil() -> Option<Box<VoxelRecoil>> {
        Some(Box::new(VoxelRecoil::new([
            Recoil::new(RecoilControl::default()),
            Recoil::new(RecoilControl::default()),
        ])))
    }

    fn rocking(sideways: f32, forwards: f32) -> RockingState {
        RockingState::from_native_for_test(
            NativeF32Bits::from_bits(sideways.to_bits()),
            NativeF32Bits::from_bits(forwards.to_bits()),
            NativeF32Bits::from_bits(0.0f32.to_bits()),
            NativeF32Bits::from_bits(0.0f32.to_bits()),
        )
    }

    fn records(store: &EntityStore) -> BTreeMap<String, serde_json::Value> {
        serde_json::to_value(store)
            .unwrap()
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, record)| (id.clone(), record.clone()))
            .collect()
    }

    fn merged_records(
        first: &EntityStore,
        second: &EntityStore,
    ) -> BTreeMap<String, serde_json::Value> {
        let mut merged = records(first);
        for (id, record) in records(second) {
            assert!(merged.insert(id, record).is_none(), "duplicate native actor across stores");
        }
        merged
    }

    fn populated_store(tile: u16) -> (EntityStore, u64, u64, u64, u64) {
        let mut store = EntityStore::new();
        let mut selected = HotRow::constructed(7, 77);
        selected.set_selected_for_test(true);
        store.insert_with_hot_and_voxel_recoil(
            GameEntity::test_default(18, "MTNK", "Americans", 18, 5),
            selected,
            recoil(),
        );
        store.insert_with_hot_and_voxel_recoil(
            GameEntity::test_default(2, "MTNK", "Americans", 2, 5),
            HotRow::constructed(0, 100),
            None,
        );
        store.insert_with_hot_and_voxel_recoil(
            GameEntity::test_default(33, "MTNK", "Americans", 20, 5),
            HotRow::constructed(0, 100),
            None,
        );
        store.insert_with_hot_and_voxel_recoil(
            GameEntity::test_default(70, "MTNK", "Americans", 70, 5),
            HotRow::constructed(0, 100),
            None,
        );
        store.fill_damage_fire_slot(18, 2, 314);
        store.store_damage_fire_transition(18, true);
        assert!(store.set_rocking_for_test(18, Some(rocking(0.5, 0.0))));
        assert!(store.set_berserk_for_test(18, BerserkState::for_test(true, 4)));
        assert!(store.enable_regional_storage(tile, true));
        (store, 2, 18, 33, 70)
    }

    #[test]
    fn spatial_row_transfer_moves_all_columns_by_value_and_preserves_bytes_and_order() {
        let (mut source, id2, id18, id33, id70) = populated_store(16);
        let mut destination = EntityStore::new();
        assert!(destination.enable_regional_storage(16, true));
        let baseline_bytes = save(&source);
        let baseline_records = records(&source);
        let hot18 = source.hot_of(id18).unwrap();
        let slot18 = source.slot_of(id18).unwrap();
        let voxel_before = source.voxel_recoil_slot_at(slot18)
            .as_deref()
            .map(|value| value as *const VoxelRecoil as usize);
        let rocking_before = source.rocking_at(slot18)
            .map(|value| value as *const RockingState as usize);
        assert!(voxel_before.is_some() && rocking_before.is_some());

        let request = RowTransferRequest::batch([id18, id33], Some((1, 0)), Some((3, 0)));
        let prepared = source
            .prepare_row_transfer(&destination, &request, RowTransferLimits::new(2, 2))
            .unwrap();
        assert_eq!(prepared.actor_ids(), &[id18, id33]);
        assert_eq!(prepared.row_count(), 2);
        assert_eq!(prepared.source_region(), Some((1, 0)));
        assert_eq!(prepared.destination_region(), Some((3, 0)));
        prepared.validate(&source, &destination).unwrap();
        let report = prepared.apply(&mut source, &mut destination).unwrap();
        assert_eq!(report.moved, 2);
        assert_eq!(report.actors, vec![id18, id33]);
        assert_eq!(report.destination_region, Some((3, 0)));

        assert_eq!(source.keys_sorted(), vec![id2, id70]);
        assert_eq!(destination.keys_sorted(), vec![id18, id33]);
        assert_eq!(destination.regional_owner(id18), Some((3, 0)));
        assert_eq!(destination.regional_owner(id33), Some((3, 0)));
        assert_eq!(source.regional_live_rows((1, 0)), 0);
        assert_eq!(source.regional_live_rows((2, 0)), 0);
        assert_eq!(destination.regional_live_rows((3, 0)), 2);
        assert_eq!(merged_records(&source, &destination), baseline_records);

        // Every six-part column survived; boxed columns kept their allocations
        // (the transfer moved values instead of cloning or reconstructing them).
        let moved_slot = destination.slot_of(id18).unwrap();
        assert_eq!(destination.hot_of(id18), Some(hot18));
        assert_eq!(
            destination.voxel_recoil_slot_at(moved_slot)
                .as_deref()
                .map(|value| value as *const VoxelRecoil as usize),
            voxel_before,
        );
        assert_eq!(
            destination.rocking_at(moved_slot)
                .map(|value| value as *const RockingState as usize),
            rocking_before,
        );
        assert_eq!(destination.damage_fire_slot_id(id18, 2), Some(314));
        assert!(destination.damage_fires(id18).is_active());
        assert_eq!(destination.berserk(id18), BerserkState::for_test(true, 4));
        assert!(destination.hot_of(id18).unwrap().is_selected());

        // Reassembling both stores in canonical order restores exact native bytes.
        let mut joined = EntityStore::new();
        assert!(joined.enable_regional_storage(16, true));
        for store in [&mut source, &mut destination] {
            for actor in store.keys_sorted() {
                let handle = store.row_handle(actor).unwrap();
                let region = handle.region();
                let row = store.take_spatial_row(handle).unwrap();
                joined.insert_transferred_row(row, region).unwrap();
            }
        }
        assert_eq!(joined.keys_sorted(), vec![id2, id18, id33, id70]);
        assert_eq!(save(&joined), baseline_bytes);
        assert!(source.is_empty() && destination.is_empty());
        eprintln!("spatial_row_transfer moved=2 order_preserved=true bytes_equal=true side_columns=true allocations_preserved=true");
    }

    #[test]
    fn spatial_row_transfer_refuses_before_write_and_retires_stale_generations() {
        let (mut source, _id2, id18, id33, id70) = populated_store(16);
        let mut destination = EntityStore::new();
        assert!(destination.enable_regional_storage(16, true));
        let source_bytes = save(&source);
        let destination_bytes = save(&destination);
        let source_fence = source.row_store_fence();
        let destination_fence = destination.row_store_fence();
        let none: Option<super::super::RegionKey> = None;
        let cases = [
            (
                RowTransferRequest { actors: vec![], source_region: Some((1, 0)), destination_region: Some((3, 0)) },
                RowTransferLimits::UNBOUNDED,
                RowTransferError::EmptyBatch,
            ),
            (
                RowTransferRequest::batch([id33, id18], Some((1, 0)), Some((3, 0))),
                RowTransferLimits::UNBOUNDED,
                RowTransferError::InvalidOrder,
            ),
            (
                RowTransferRequest::batch([id18, id18], Some((1, 0)), Some((3, 0))),
                RowTransferLimits::UNBOUNDED,
                RowTransferError::DuplicateActor,
            ),
            (
                RowTransferRequest::batch([0], Some((1, 0)), Some((3, 0))),
                RowTransferLimits::UNBOUNDED,
                RowTransferError::InvalidActor,
            ),
            (
                RowTransferRequest::single(999, Some((1, 0)), Some((3, 0))),
                RowTransferLimits::UNBOUNDED,
                RowTransferError::UnknownActor,
            ),
            (
                RowTransferRequest::single(id18, none, Some((3, 0))),
                RowTransferLimits::UNBOUNDED,
                RowTransferError::InvalidOwner,
            ),
            (
                RowTransferRequest::single(id18, Some((1, 0)), none),
                RowTransferLimits::UNBOUNDED,
                RowTransferError::InvalidOwner,
            ),
            (
                RowTransferRequest::single(id18, Some((2, 0)), Some((3, 0))),
                RowTransferLimits::UNBOUNDED,
                RowTransferError::SourceOwnerMismatch,
            ),
            (
                RowTransferRequest::single(id18, Some((1, 0)), Some((3, 0))),
                RowTransferLimits::new(0, 1),
                RowTransferError::InsufficientDestination,
            ),
            (
                RowTransferRequest::single(id18, Some((1, 0)), Some((3, 0))),
                RowTransferLimits::new(1, 0),
                RowTransferError::InsufficientDestination,
            ),
        ];
        for (request, limits, error) in cases {
            assert_eq!(
                source.prepare_row_transfer(&destination, &request, limits).unwrap_err(),
                error,
            );
        }
        assert_eq!(save(&source), source_bytes);
        assert_eq!(save(&destination), destination_bytes);
        assert_eq!(source.row_store_fence(), source_fence);
        assert_eq!(destination.row_store_fence(), destination_fence);

        // Destination stable-ID collision is refused without touching either store.
        let mut occupied = destination.clone();
        occupied.insert(GameEntity::test_default(id18, "MTNK", "Russians", 40, 5));
        let occupied_bytes = save(&occupied);
        let request = RowTransferRequest::single(id18, Some((1, 0)), Some((3, 0)));
        assert_eq!(
            source.prepare_row_transfer(&occupied, &request, RowTransferLimits::UNBOUNDED).unwrap_err(),
            RowTransferError::DestinationConflict,
        );
        assert_eq!(save(&occupied), occupied_bytes);
        assert_eq!(save(&source), source_bytes);

        // A changed destination fence retires the prepared token before write.
        let mut fence_source = populated_store(16).0;
        let mut fence_destination = EntityStore::new();
        assert!(fence_destination.enable_regional_storage(16, true));
        fence_destination.insert(GameEntity::test_default(5, "MTNK", "Americans", 5, 5));
        let prepared = fence_source
            .prepare_row_transfer(&fence_destination, &request, RowTransferLimits::UNBOUNDED)
            .unwrap();
        fence_destination.insert(GameEntity::test_default(6, "MTNK", "Americans", 6, 5));
        let fence_destination_bytes = save(&fence_destination);
        let fence_source_bytes = save(&fence_source);
        assert_eq!(
            prepared.apply(&mut fence_source, &mut fence_destination).unwrap_err(),
            RowTransferError::StaleFence,
        );
        assert_eq!(save(&fence_source), fence_source_bytes);
        assert_eq!(save(&fence_destination), fence_destination_bytes);
        assert!(fence_source.contains(id18));

        // A prepared token is retired by any structural source mutation.
        let prepared = source
            .prepare_row_transfer(&destination, &request, RowTransferLimits::UNBOUNDED)
            .unwrap();
        assert!(source.remove(id70).is_some());
        let mutated_source = save(&source);
        assert_eq!(prepared.validate(&source, &destination).unwrap_err(), RowTransferError::StaleFence);
        assert_eq!(
            prepared.apply(&mut source, &mut destination).unwrap_err(),
            RowTransferError::StaleFence,
        );
        assert_eq!(save(&source), mutated_source);
        assert_eq!(save(&destination), destination_bytes);
        assert!(source.contains(id18));

        // Taking with a retired row generation is refused before write.
        let mut revised = populated_store(16).0;
        let old_handle = revised.row_handle(id18).unwrap();
        revised.insert(GameEntity::test_default(id18, "MTNK", "Americans", 18, 5));
        let before_take = save(&revised);
        assert!(matches!(revised.take_spatial_row(old_handle), Err(RowTransferError::StaleRow)));
        assert_eq!(save(&revised), before_take);

        // Deferred compaction / live pass refuses preparation before write.
        let mut busy = populated_store(16).0;
        busy.set_defer_compaction(true);
        let busy_bytes = save(&busy);
        assert_eq!(
            busy.prepare_row_transfer(&destination, &request, RowTransferLimits::UNBOUNDED).unwrap_err(),
            RowTransferError::UnsupportedState,
        );
        assert_eq!(save(&busy), busy_bytes);

        // Direct insertion refusal returns the untouched row and leaves the
        // destination byte-identical; the row can then be installed back.
        let mut direct = populated_store(16).0;
        let direct_bytes = save(&direct);
        let occupied_before = save(&occupied);
        let handle = direct.row_handle(id18).unwrap();
        let row = direct.take_spatial_row(handle).unwrap();
        let refusal = occupied.insert_transferred_row(row, Some((3, 0))).unwrap_err();
        assert_eq!(refusal.error, RowTransferError::DestinationConflict);
        assert_eq!(save(&occupied), occupied_before);
        direct.insert_transferred_row(refusal.row, Some((1, 0))).unwrap();
        assert_eq!(save(&direct), direct_bytes);
        eprintln!("spatial_row_transfer refusals_before_write_unchanged=true stale_generation=true capacity=true conflict=true");
    }

    #[test]
    fn spatial_row_transfer_stable_ids_attach_to_owner_atlas() {
        use vera20k_spatial_core::ownership::{OwnershipEpoch, RegionId};
        use vera20k_spatial_core::ownership_atlas::{
            AtlasError, ChunkKey, ObjectKey, ObjectOwner, OwnerAtlas, StableObjectId, TileLayout,
        };
        let (source, _id2, id18, _id33, _id70) = populated_store(16);
        let layout = TileLayout::new(64, 64, 16).unwrap();
        let assignments: Vec<(ChunkKey, RegionId)> = layout
            .chunks()
            .map(|chunk| (chunk, if chunk == ChunkKey::new(3, 0) { RegionId(1) } else { RegionId(0) }))
            .collect();
        let mut atlas = OwnerAtlas::new(
            OwnershipEpoch(1),
            layout,
            [RegionId(0), RegionId(1)],
            assignments,
        )
        .unwrap();
        let handle = source.row_handle(id18).unwrap();
        let fence = atlas.version_fence();
        let key = atlas
            .attach_native_object(fence, StableObjectId(handle.actor()), ObjectOwner::Region(RegionId(0)))
            .unwrap();
        assert_eq!(key, ObjectKey::new(StableObjectId(id18), 1));
        let fence = atlas.version_fence();
        let moved = atlas
            .transition_object(fence, key, ObjectOwner::Region(RegionId(1)))
            .unwrap();
        assert_eq!(moved, ObjectKey::new(StableObjectId(id18), 2));
        assert_eq!(atlas.resolve_object(key), Err(AtlasError::StaleGeneration));
        assert_eq!(atlas.resolve_object(moved), Ok(ObjectOwner::Region(RegionId(1))));
    }
}
