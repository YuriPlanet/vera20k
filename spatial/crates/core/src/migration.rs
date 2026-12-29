//! Pure ownership-fence contract for complete native row migration batches.
//! Native adapters must still move real rows and side state; this module only
//! rejects incomplete batches before any write and publishes one epoch change.

use std::collections::{BTreeMap, BTreeSet};

use crate::ownership::{OwnershipEpoch, RegionId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SideStateKey {
    LogicVector,
    DisplayList,
    CellList,
    PassExpiryBlockerStamps,
    Reservation,
    AirSlotTracker,
    CargoRadioMindParasiteTemporal,
    ProjectileWaveAnimParticleVoxel,
    ManagerHeldFactory,
    LocomotorPathContinuation,
    NativeIdAndRngCursor,
    DirtyHistoryBridge,
}

pub const REQUIRED_SIDE_STATE: [SideStateKey; 12] = [
    SideStateKey::LogicVector,
    SideStateKey::DisplayList,
    SideStateKey::CellList,
    SideStateKey::PassExpiryBlockerStamps,
    SideStateKey::Reservation,
    SideStateKey::AirSlotTracker,
    SideStateKey::CargoRadioMindParasiteTemporal,
    SideStateKey::ProjectileWaveAnimParticleVoxel,
    SideStateKey::ManagerHeldFactory,
    SideStateKey::LocomotorPathContinuation,
    SideStateKey::NativeIdAndRngCursor,
    SideStateKey::DirtyHistoryBridge,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowMigration {
    pub actor_id: u64,
    pub source: RegionId,
    pub destination: RegionId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationBatch {
    pub rows: Vec<RowMigration>,
    pub side_state: BTreeSet<SideStateKey>,
    /// Original native Logic/Display order; must contain exactly each moved id once.
    pub logic_order: Vec<u64>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PreparedMigration {
    pub epoch: OwnershipEpoch,
    pub owners: BTreeMap<u64, RegionId>,
    pub moved: Vec<RowMigration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationError {
    OutstandingGrant,
    WrongFence,
    EpochOverflow,
    InvalidEpoch,
    EmptyBatch,
    DuplicateActor,
    UnknownActor,
    StaleOwner,
    SameOwner,
    IncompleteSideState,
    WrongLogicOrder,
    InsufficientDestination,
}

pub fn prepare_migration(
    current_epoch: OwnershipEpoch,
    current_owners: &BTreeMap<u64, RegionId>,
    batch: &MigrationBatch,
    outstanding_grants: bool,
    completed_frame_fence: bool,
) -> Result<PreparedMigration, MigrationError> {
    if outstanding_grants { return Err(MigrationError::OutstandingGrant); }
    if !completed_frame_fence { return Err(MigrationError::WrongFence); }
    if current_epoch.0 == 0 { return Err(MigrationError::InvalidEpoch); }
    if batch.rows.is_empty() { return Err(MigrationError::EmptyBatch); }
    let required: BTreeSet<SideStateKey> = REQUIRED_SIDE_STATE.into_iter().collect();
    if !batch.side_state.is_superset(&required) {
        return Err(MigrationError::IncompleteSideState);
    }
    let mut seen = BTreeSet::new();
    let mut order = BTreeSet::new();
    for id in &batch.logic_order {
        if !order.insert(*id) { return Err(MigrationError::WrongLogicOrder); }
    }
    for row in &batch.rows {
        if row.actor_id == 0 || !seen.insert(row.actor_id) { return Err(MigrationError::DuplicateActor); }
        if row.source == row.destination { return Err(MigrationError::SameOwner); }
        match current_owners.get(&row.actor_id) {
            Some(owner) if *owner == row.source => {}
            Some(_) => return Err(MigrationError::StaleOwner),
            None => return Err(MigrationError::UnknownActor),
        }
        if !order.remove(&row.actor_id) { return Err(MigrationError::WrongLogicOrder); }
    }
    if !order.is_empty() { return Err(MigrationError::WrongLogicOrder); }
    let next = current_epoch.0.checked_add(1).ok_or(MigrationError::EpochOverflow)?;
    let mut owners = current_owners.clone();
    for row in &batch.rows { owners.insert(row.actor_id, row.destination); }
    Ok(PreparedMigration {
        epoch: OwnershipEpoch(next),
        owners,
        moved: batch.rows.clone(),
    })
}

/// Full-set-checked native batch admission. A destination conflict in any row
/// rejects before the caller takes/writes the first real row.
pub fn validate_destination_capacity(
    prepared: &PreparedMigration,
    capacity: impl Fn(RegionId) -> usize,
    load: impl Fn(RegionId) -> usize,
    incoming: impl Fn(RegionId) -> usize,
) -> Result<(), MigrationError> {
    let mut per_destination: BTreeMap<RegionId, usize> = BTreeMap::new();
    for row in &prepared.moved { *per_destination.entry(row.destination).or_default() += 1; }
    for (region, count) in per_destination {
        if load(region).saturating_add(incoming(region)).saturating_add(count) > capacity(region) {
            return Err(MigrationError::InsufficientDestination);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(rows: &[(u64, u16, u16)]) -> MigrationBatch {
        MigrationBatch {
            rows: rows.iter().map(|&(id, s, d)| RowMigration { actor_id: id, source: RegionId(s), destination: RegionId(d) }).collect(),
            side_state: REQUIRED_SIDE_STATE.into_iter().collect(),
            logic_order: rows.iter().map(|row| row.0).collect(),
        }
    }

    fn owners() -> BTreeMap<u64, RegionId> {
        BTreeMap::from([(10, RegionId(0)), (11, RegionId(0)), (12, RegionId(1))])
    }

    #[test]
    fn spatial_migration_batch_requires_complete_side_state_and_empty_grants() {
        let mut b = batch(&[(10, 0, 1)]);
        assert_eq!(prepare_migration(OwnershipEpoch(1), &owners(), &b, true, true), Err(MigrationError::OutstandingGrant));
        assert_eq!(prepare_migration(OwnershipEpoch(1), &owners(), &b, false, false), Err(MigrationError::WrongFence));
        b.side_state.remove(&SideStateKey::LogicVector);
        assert_eq!(prepare_migration(OwnershipEpoch(1), &owners(), &b, false, true), Err(MigrationError::IncompleteSideState));
    }

    #[test]
    fn spatial_migration_prepares_single_epoch_and_rejects_stale_or_duplicate() {
        let prepared = prepare_migration(OwnershipEpoch(7), &owners(), &batch(&[(10, 0, 1)]), false, true).unwrap();
        assert_eq!(prepared.epoch, OwnershipEpoch(8));
        assert_eq!(prepared.owners.get(&10), Some(&RegionId(1)));
        assert_eq!(prepared.owners.get(&12), Some(&RegionId(1)));
        assert_eq!(prepare_migration(OwnershipEpoch(7), &owners(), &batch(&[(10, 1, 0)]), false, true), Err(MigrationError::StaleOwner));
        assert_eq!(prepare_migration(OwnershipEpoch(7), &owners(), &batch(&[(10, 0, 1), (10, 0, 1)]), false, true), Err(MigrationError::DuplicateActor));
    }

    #[test]
    fn spatial_migration_rejects_wrong_logic_order_and_no_destination_space() {
        let mut b = batch(&[(10, 0, 1)]);
        b.logic_order = vec![11];
        assert_eq!(prepare_migration(OwnershipEpoch(7), &owners(), &b, false, true), Err(MigrationError::WrongLogicOrder));
        let prepared = prepare_migration(OwnershipEpoch(7), &owners(), &batch(&[(10, 0, 1)]), false, true).unwrap();
        assert_eq!(validate_destination_capacity(&prepared, |_| 1, |_| 1, |_| 0), Err(MigrationError::InsufficientDestination));
        assert!(validate_destination_capacity(&prepared, |_| 2, |_| 1, |_| 0).is_ok());
    }

    #[test]
    fn spatial_migration_reports_unknown_actor_and_epoch_edges() {
        let mut unknown = batch(&[(10, 0, 1)]);
        unknown.rows.push(RowMigration {
            actor_id: 99,
            source: RegionId(0),
            destination: RegionId(1),
        });
        unknown.logic_order.push(99);
        assert_eq!(
            prepare_migration(OwnershipEpoch(7), &owners(), &unknown, false, true),
            Err(MigrationError::UnknownActor)
        );
        // A present actor with the wrong source is still a stale owner.
        assert_eq!(
            prepare_migration(OwnershipEpoch(7), &owners(), &batch(&[(10, 1, 0)]), false, true),
            Err(MigrationError::StaleOwner)
        );
        // Only epoch zero is invalid; u64::MAX reaches checked_add and reports overflow.
        let valid = batch(&[(10, 0, 1)]);
        assert_eq!(
            prepare_migration(OwnershipEpoch(0), &owners(), &valid, false, true),
            Err(MigrationError::InvalidEpoch)
        );
        assert_eq!(
            prepare_migration(OwnershipEpoch(u64::MAX), &owners(), &valid, false, true),
            Err(MigrationError::EpochOverflow)
        );
    }
}