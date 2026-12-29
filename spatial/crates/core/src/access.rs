//! Scoped access contracts for spatial region execution.
//!
//! A region grant is a capability, never a serializable claim. It is issued
//! only by a coordinator-owned `GrantBook`, prepared once, and consumed into
//! an `AccessAuthorization` whose read and write sets are exact upper bounds.
//!
//! Coordinator trust boundary: `GrantBook::new` is the public coordinator
//! factory for adapters outside this crate. Calling it declares coordinator
//! authority; it is not an authentication check. Every grant, authorization
//! and certificate carries this book's unique identity and grant serial, so a
//! capability minted by another book is rejected even with identical
//! session/epoch/stamp/region values. The coordinator is trusted to enforce
//! completed-frame boundaries before opening phases and issuing grants.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::ownership::{OwnershipEpoch, RegionId};
use crate::ownership_atlas::{CellKey, ObjectKey, ObjectOwner, OwnerAtlas};

static NEXT_BOOK_ID: AtomicU64 = AtomicU64::new(1);

fn allocate_book_id() -> Result<u64, AccessError> {
    NEXT_BOOK_ID
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |id| id.checked_add(1))
        .map_err(|_| AccessError::Exhausted)
}

/// Stable session identity. Numerically equal stamps from another session are
/// still rejected because the book is bound to one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u64);

impl SessionId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }
}

/// Access identity for one native phase. `execute_tick` is monotonic and is
/// kept separate from the wrapping `binary_frame` presentation counter;
/// ordering never uses `binary_frame`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessStamp {
    pub session: SessionId,
    pub execute_tick: u64,
    pub binary_frame: u32,
    pub native_phase_ordinal: u16,
    pub epoch: OwnershipEpoch,
    pub phase_version: u64,
    pub generation: u32,
}

impl AccessStamp {
    pub const fn new(
        session: SessionId,
        execute_tick: u64,
        binary_frame: u32,
        native_phase_ordinal: u16,
        epoch: OwnershipEpoch,
        phase_version: u64,
        generation: u32,
    ) -> Self {
        Self {
            session,
            execute_tick,
            binary_frame,
            native_phase_ordinal,
            epoch,
            phase_version,
            generation,
        }
    }

    pub fn validate(self) -> Result<(), AccessError> {
        if self.session.0 == 0
            || self.execute_tick == 0
            || self.epoch.0 == 0
            || self.phase_version == 0
            || self.generation == 0
        {
            return Err(AccessError::InvalidStamp);
        }
        Ok(())
    }

    fn progress(self) -> (u64, u16, u64, u32) {
        (self.execute_tick, self.native_phase_ordinal, self.phase_version, self.generation)
    }

    pub const fn next_binary_frame(frame: u32) -> u32 {
        frame.wrapping_add(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessKind {
    Read,
    Write,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessError {
    InvalidStamp,
    ForeignSession,
    ForeignGrant,
    ForeignToken,
    StaleStamp,
    StaleEpoch,
    NoActivePhase,
    DuplicateGrant,
    UnknownGrant,
    UnknownToken,
    GrantAlreadyUsed,
    TokenAlreadyConsumed,
    Revoked,
    BookClosed,
    WriteNotInReadSet,
    UnknownRegion,
    CrossOwner,
    UnknownObject,
    InvalidCell,
    OutOfBounds,
    DuplicateWorkKey,
    Exhausted,
}

/// Native stage identifier inside one object visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkStage(pub u32);

/// Exact native work identity. Repeated visits of the same object and stage
/// remain distinct because `visit_ordinal` is part of the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkKey {
    pub visit_ordinal: u64,
    pub object: ObjectKey,
    pub stage: WorkStage,
    pub effect_ordinal: u32,
}

impl WorkKey {
    pub const fn new(
        visit_ordinal: u64,
        object: ObjectKey,
        stage: WorkStage,
        effect_ordinal: u32,
    ) -> Self {
        Self { visit_ordinal, object, stage, effect_ordinal }
    }
}

/// Canonical sorted set of native works. Exact duplicate keys are rejected,
/// while legitimate repeated stage visits with different ordinals coexist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkSet {
    keys: BTreeSet<WorkKey>,
}

impl WorkSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, key: WorkKey) -> Result<(), AccessError> {
        if !self.keys.insert(key) {
            return Err(AccessError::DuplicateWorkKey);
        }
        Ok(())
    }

    pub fn contains(&self, key: &WorkKey) -> bool {
        self.keys.contains(key)
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = WorkKey> + '_ {
        self.keys.iter().copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FootprintKey {
    pub object: ObjectKey,
    pub ordinal: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ManagerKey(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReservationKey(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AirBucketKey {
    pub x: u32,
    pub y: u32,
    pub layer: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackBucketKey {
    pub x: u32,
    pub y: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlobalKey(pub u64);

/// Typed access key. Ordering is canonical by enum variant and then fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AccessKey {
    Object(ObjectKey),
    Cell(CellKey),
    Footprint(FootprintKey),
    Manager(ManagerKey),
    Reservation(ReservationKey),
    AirBucket(AirBucketKey),
    TrackBucket(TrackBucketKey),
    Global(GlobalKey),
}

/// Canonical sorted deduplicated access set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccessSet {
    keys: BTreeSet<AccessKey>,
}

impl AccessSet {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_keys(keys: impl IntoIterator<Item = AccessKey>) -> Self {
        let mut set = Self::new();
        set.extend_keys(keys);
        set
    }

    pub fn insert(&mut self, key: AccessKey) -> bool {
        self.keys.insert(key)
    }

    pub fn extend_keys(&mut self, keys: impl IntoIterator<Item = AccessKey>) {
        self.keys.extend(keys);
    }

    pub fn contains(&self, key: &AccessKey) -> bool {
        self.keys.contains(key)
    }

    pub fn iter(&self) -> impl Iterator<Item = AccessKey> + '_ {
        self.keys.iter().copied()
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn is_subset_of(&self, other: &AccessSet) -> bool {
        self.keys.is_subset(&other.keys)
    }

    pub fn intersection(&self, other: &AccessSet) -> Self {
        Self { keys: self.keys.intersection(&other.keys).copied().collect() }
    }

    pub fn union(&self, other: &AccessSet) -> Self {
        Self { keys: self.keys.union(&other.keys).copied().collect() }
    }
}

impl FromIterator<AccessKey> for AccessSet {
    fn from_iter<T: IntoIterator<Item = AccessKey>>(iter: T) -> Self {
        Self::from_keys(iter)
    }
}

impl Extend<AccessKey> for AccessSet {
    fn extend<T: IntoIterator<Item = AccessKey>>(&mut self, iter: T) {
        self.keys.extend(iter);
    }
}

/// Coordinator-issued write/read authorization for one region and phase.
/// Fields are private and the type is intentionally neither `Clone` nor
/// deserializable. Only `GrantBook` can issue it.
#[derive(Debug, PartialEq, Eq)]
pub struct RegionGrant {
    book: u64,
    serial: u64,
    stamp: AccessStamp,
    region: RegionId,
    reads: AccessSet,
    writes: AccessSet,
}

impl RegionGrant {
    pub fn stamp(&self) -> AccessStamp { self.stamp }
    pub fn region(&self) -> RegionId { self.region }
    pub fn serial(&self) -> u64 { self.serial }
    pub fn reads(&self) -> &AccessSet { &self.reads }
    pub fn writes(&self) -> &AccessSet { &self.writes }
}

/// Result of preparing an issued grant. Preparation consumes the grant by
/// value and this token is consumed by `GrantBook::authorize`.
#[derive(Debug)]
pub struct PreparedToken {
    book: u64,
    serial: u64,
    stamp: AccessStamp,
    region: RegionId,
    reads: AccessSet,
    writes: AccessSet,
    consumed: bool,
}

impl PreparedToken {
    pub fn serial(&self) -> u64 { self.serial }
    pub fn stamp(&self) -> AccessStamp { self.stamp }
    pub fn region(&self) -> RegionId { self.region }
    pub fn is_consumed(&self) -> bool { self.consumed }
}

/// Exact read/write boundary proof produced by consuming a `PreparedToken`.
#[derive(Debug)]
pub struct AccessAuthorization {
    book: u64,
    serial: u64,
    stamp: AccessStamp,
    region: RegionId,
    reads: AccessSet,
    writes: AccessSet,
}

impl AccessAuthorization {
    /// Identity of the crate-issued `GrantBook` that produced this authorization.
    pub(crate) fn book_identity(&self) -> u64 { self.book }
    pub fn stamp(&self) -> AccessStamp { self.stamp }
    pub fn region(&self) -> RegionId { self.region }
    pub fn serial(&self) -> u64 { self.serial }
    pub fn reads(&self) -> &AccessSet { &self.reads }
    pub fn writes(&self) -> &AccessSet { &self.writes }

    pub fn check_read(&self, key: AccessKey) -> Result<(), AccessError> {
        if self.reads.contains(&key) { Ok(()) } else { Err(AccessError::OutOfBounds) }
    }

    pub fn check_write(&self, key: AccessKey) -> Result<(), AccessError> {
        if self.writes.contains(&key) { Ok(()) } else { Err(AccessError::OutOfBounds) }
    }

    pub fn check_access(&self, kind: AccessKind, key: AccessKey) -> Result<(), AccessError> {
        match kind {
            AccessKind::Read => self.check_read(key),
            AccessKind::Write => self.check_write(key),
        }
    }

    pub fn check_read_set(&self, keys: &AccessSet) -> Result<(), AccessError> {
        if keys.is_subset_of(&self.reads) { Ok(()) } else { Err(AccessError::OutOfBounds) }
    }

    pub fn check_write_set(&self, keys: &AccessSet) -> Result<(), AccessError> {
        if keys.is_subset_of(&self.writes) { Ok(()) } else { Err(AccessError::OutOfBounds) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GrantState {
    Issued,
    Prepared,
    Consumed,
    Revoked,
}

#[derive(Debug, Clone, Copy)]
struct GrantMeta {
    stamp: AccessStamp,
    region: RegionId,
    state: GrantState,
}

fn validate_atlas_keys(
    atlas: &OwnerAtlas,
    region: RegionId,
    keys: &AccessSet,
) -> Result<(), AccessError> {
    for key in keys.iter() {
        match key {
            AccessKey::Object(object) => match atlas.resolve_object(object) {
                Ok(ObjectOwner::Region(owner)) if owner == region => {}
                Ok(_) => return Err(AccessError::CrossOwner),
                Err(_) => return Err(AccessError::UnknownObject),
            },
            AccessKey::Cell(cell) => match atlas.owner_of_cell(cell) {
                Ok(owner) if owner == region => {}
                Ok(_) => return Err(AccessError::CrossOwner),
                Err(_) => return Err(AccessError::InvalidCell),
            },
            AccessKey::Footprint(footprint) => match atlas.resolve_object(footprint.object) {
                Ok(ObjectOwner::Region(owner)) if owner == region => {}
                Ok(_) => return Err(AccessError::CrossOwner),
                Err(_) => return Err(AccessError::UnknownObject),
            },
            AccessKey::Global(_) => return Err(AccessError::CrossOwner),
            AccessKey::Manager(_)
            | AccessKey::Reservation(_)
            | AccessKey::AirBucket(_)
            | AccessKey::TrackBucket(_) => {}
        }
    }
    Ok(())
}

/// Coordinator-owned grant book. It binds issuance to one session and epoch,
/// enforces strictly newer native phases, rejects duplicate region grants in
/// one phase, and invalidates prepared grants on the next phase.
///
/// Trust boundary: `new` is the public coordinator factory; any caller that
/// constructs a book is declaring coordinator authority, not proving it. Every
/// grant, authorization and certificate carries this book's unique identity
/// (and grants carry a monotonic serial), so a capability from another book
/// cannot validate even when session/epoch/stamp/region values are identical.
#[derive(Debug)]
pub struct GrantBook {
    book_id: u64,
    session: SessionId,
    epoch: OwnershipEpoch,
    regions: BTreeSet<RegionId>,
    active: Option<AccessStamp>,
    phase_regions: BTreeSet<RegionId>,
    next_serial: u64,
    grants: BTreeMap<u64, GrantMeta>,
    closed: bool,
}

impl GrantBook {
    /// Public coordinator factory for native adapters and other external
    /// coordinator crates. Constructing a book declares coordinator authority;
    /// it is a trust boundary rather than an authentication check. The unique
    /// book identity and grant serial bound into every capability prevent one
    /// book's grants or certificates from validating with another book. No
    /// frame quiescence check is performed here; the coordinator owns that
    /// barrier before opening phases and issuing grants.
    pub fn new(
        session: SessionId,
        epoch: OwnershipEpoch,
        regions: impl IntoIterator<Item = RegionId>,
    ) -> Result<Self, AccessError> {
        if session.0 == 0 || epoch.0 == 0 {
            return Err(AccessError::InvalidStamp);
        }
        let mut active_regions = BTreeSet::new();
        for region in regions {
            active_regions.insert(region);
        }
        if active_regions.is_empty() {
            return Err(AccessError::UnknownRegion);
        }
        let book_id = allocate_book_id()?;
        Ok(Self {
            book_id,
            session,
            epoch,
            regions: active_regions,
            active: None,
            phase_regions: BTreeSet::new(),
            next_serial: 1,
            grants: BTreeMap::new(),
            closed: false,
        })
    }

    /// Stable identity of this book; authorizations and certificates bind to it.
    pub(crate) fn identity(&self) -> u64 { self.book_id }

    pub fn session(&self) -> SessionId { self.session }
    pub fn epoch(&self) -> OwnershipEpoch { self.epoch }
    pub fn current_stamp(&self) -> Option<AccessStamp> { self.active }
    pub fn is_closed(&self) -> bool { self.closed }
    pub fn contains_region(&self, region: RegionId) -> bool { self.regions.contains(&region) }

    fn check_stamp_binding(&self, stamp: AccessStamp) -> Result<(), AccessError> {
        stamp.validate()?;
        if stamp.session != self.session {
            return Err(AccessError::ForeignSession);
        }
        if stamp.epoch != self.epoch {
            return Err(AccessError::StaleEpoch);
        }
        Ok(())
    }

    /// Open a strictly newer native phase. Outstanding issued/prepared grants
    /// from older phases are revoked and can no longer authorize access.
    pub fn begin_phase(&mut self, stamp: AccessStamp) -> Result<(), AccessError> {
        if self.closed {
            return Err(AccessError::BookClosed);
        }
        self.check_stamp_binding(stamp)?;
        let newer = match self.active {
            None => true,
            Some(active) => stamp.progress() > active.progress(),
        };
        if !newer {
            return Err(AccessError::StaleStamp);
        }
        for meta in self.grants.values_mut() {
            if matches!(meta.state, GrantState::Issued | GrantState::Prepared) {
                meta.state = GrantState::Revoked;
            }
        }
        self.active = Some(stamp);
        self.phase_regions.clear();
        Ok(())
    }

    /// Issue one region grant for the current phase. Write keys must be a
    /// subset of read keys; no key is implicitly readable or writable.
    pub fn issue_grant(
        &mut self,
        stamp: AccessStamp,
        region: RegionId,
        reads: AccessSet,
        writes: AccessSet,
    ) -> Result<RegionGrant, AccessError> {
        if self.closed {
            return Err(AccessError::BookClosed);
        }
        self.check_stamp_binding(stamp)?;
        let active = self.active.ok_or(AccessError::NoActivePhase)?;
        if stamp != active {
            return Err(AccessError::StaleStamp);
        }
        if !self.regions.contains(&region) {
            return Err(AccessError::UnknownRegion);
        }
        if !writes.is_subset_of(&reads) {
            return Err(AccessError::WriteNotInReadSet);
        }
        if self.phase_regions.contains(&region) {
            return Err(AccessError::DuplicateGrant);
        }
        let serial = self.next_serial;
        let next_serial = serial.checked_add(1).ok_or(AccessError::Exhausted)?;
        self.next_serial = next_serial;
        self.phase_regions.insert(region);
        self.grants.insert(serial, GrantMeta { stamp, region, state: GrantState::Issued });
        Ok(RegionGrant { book: self.book_id, serial, stamp, region, reads, writes })
    }

    /// Issue a grant after rejecting object, cell and footprint keys that are
    /// not owned by the granted region. Manager, reservation, air/track bucket
    /// and global keys have no atlas owner and stay the coordinator's preflight
    /// responsibility; global keys are not part of a region grant.
    pub fn issue_grant_for_atlas(
        &mut self,
        atlas: &OwnerAtlas,
        stamp: AccessStamp,
        region: RegionId,
        reads: AccessSet,
        writes: AccessSet,
    ) -> Result<RegionGrant, AccessError> {
        if atlas.epoch() != stamp.epoch {
            return Err(AccessError::StaleEpoch);
        }
        if !atlas.contains_region(region) {
            return Err(AccessError::UnknownRegion);
        }
        validate_atlas_keys(atlas, region, &reads)?;
        validate_atlas_keys(atlas, region, &writes)?;
        self.issue_grant(stamp, region, reads, writes)
    }

    pub fn verify_grant(&self, grant: &RegionGrant) -> Result<(), AccessError> {
        if self.closed {
            return Err(AccessError::BookClosed);
        }
        if grant.book != self.book_id {
            return Err(AccessError::ForeignGrant);
        }
        self.check_stamp_binding(grant.stamp)?;
        let meta = self.grants.get(&grant.serial).ok_or(AccessError::UnknownGrant)?;
        if meta.stamp != grant.stamp || meta.region != grant.region {
            return Err(AccessError::ForeignGrant);
        }
        if self.active != Some(grant.stamp) {
            return Err(AccessError::StaleStamp);
        }
        match meta.state {
            GrantState::Issued => Ok(()),
            GrantState::Prepared | GrantState::Consumed => Err(AccessError::GrantAlreadyUsed),
            GrantState::Revoked => Err(AccessError::Revoked),
        }
    }

    /// Consume a grant into a one-shot prepared token.
    pub fn prepare(&mut self, grant: RegionGrant) -> Result<PreparedToken, AccessError> {
        self.verify_grant(&grant)?;
        match self.grants.get_mut(&grant.serial) {
            Some(meta) => meta.state = GrantState::Prepared,
            None => return Err(AccessError::UnknownGrant),
        }
        let RegionGrant { serial, stamp, region, reads, writes, .. } = grant;
        Ok(PreparedToken {
            book: self.book_id,
            serial,
            stamp,
            region,
            reads,
            writes,
            consumed: false,
        })
    }

    /// Consume a prepared token exactly once and produce the authorization.
    /// A token from another book or another phase is rejected without changing
    /// the book's current phase.
    pub fn authorize(&mut self, token: PreparedToken) -> Result<AccessAuthorization, AccessError> {
        if self.closed {
            return Err(AccessError::BookClosed);
        }
        if token.consumed {
            return Err(AccessError::TokenAlreadyConsumed);
        }
        if token.book != self.book_id {
            return Err(AccessError::ForeignToken);
        }
        {
            let meta = self.grants.get(&token.serial).ok_or(AccessError::UnknownToken)?;
            if meta.stamp != token.stamp || meta.region != token.region {
                return Err(AccessError::ForeignToken);
            }
            if self.active != Some(token.stamp) {
                return Err(AccessError::StaleStamp);
            }
            match meta.state {
                GrantState::Prepared => {}
                GrantState::Consumed => return Err(AccessError::TokenAlreadyConsumed),
                GrantState::Revoked => return Err(AccessError::Revoked),
                GrantState::Issued => return Err(AccessError::UnknownToken),
            }
        }
        match self.grants.get_mut(&token.serial) {
            Some(meta) => meta.state = GrantState::Consumed,
            None => return Err(AccessError::UnknownToken),
        }
        let PreparedToken { serial, stamp, region, reads, writes, .. } = token;
        Ok(AccessAuthorization {
            book: self.book_id,
            serial,
            stamp,
            region,
            reads,
            writes,
        })
    }

    /// Check that an authorization is still bound to this book and the current
    /// phase. Older authorizations become stale as soon as a new phase opens.
    pub fn validate_authorization(
        &self,
        authorization: &AccessAuthorization,
    ) -> Result<(), AccessError> {
        if self.closed {
            return Err(AccessError::BookClosed);
        }
        if authorization.book != self.book_id {
            return Err(AccessError::ForeignGrant);
        }
        let meta = self
            .grants
            .get(&authorization.serial)
            .ok_or(AccessError::UnknownGrant)?;
        if meta.stamp != authorization.stamp || meta.region != authorization.region {
            return Err(AccessError::ForeignGrant);
        }
        if self.active != Some(authorization.stamp) {
            return Err(AccessError::StaleStamp);
        }
        match meta.state {
            GrantState::Consumed => Ok(()),
            GrantState::Revoked => Err(AccessError::Revoked),
            GrantState::Issued | GrantState::Prepared => Err(AccessError::UnknownGrant),
        }
    }

    pub fn read(
        &self,
        authorization: &AccessAuthorization,
        key: AccessKey,
    ) -> Result<(), AccessError> {
        self.validate_authorization(authorization)?;
        authorization.check_read(key)
    }

    pub fn write(
        &self,
        authorization: &AccessAuthorization,
        key: AccessKey,
    ) -> Result<(), AccessError> {
        self.validate_authorization(authorization)?;
        authorization.check_write(key)
    }

    /// Fatal session stop: all future operations are rejected.
    pub fn poison(&mut self) {
        self.closed = true;
        for meta in self.grants.values_mut() {
            if matches!(meta.state, GrantState::Issued | GrantState::Prepared) {
                meta.state = GrantState::Revoked;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownership_atlas::{ChunkKey, StableObjectId, TileLayout};

    fn atlas_with_objects() -> (OwnerAtlas, ObjectKey, ObjectKey, ObjectKey, RegionId, RegionId) {
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        let layout = TileLayout::new(19, 13, 8).unwrap();
        let mut atlas = OwnerAtlas::new(
            OwnershipEpoch(4),
            layout,
            [r0, r1],
            [
                (ChunkKey::new(0, 0), r0),
                (ChunkKey::new(1, 0), r0),
                (ChunkKey::new(2, 0), r0),
                (ChunkKey::new(0, 1), r0),
                (ChunkKey::new(1, 1), r0),
                (ChunkKey::new(2, 1), r1),
            ],
        )
        .unwrap();
        let fence = atlas.version_fence();
        let obj0 = atlas.spawn_object(fence, ObjectOwner::Region(r0)).unwrap();
        let fence = atlas.version_fence();
        let obj1 = atlas.spawn_object(fence, ObjectOwner::Region(r1)).unwrap();
        let fence = atlas.version_fence();
        let global = atlas.spawn_object(fence, ObjectOwner::Global).unwrap();
        (atlas, obj0, obj1, global, r0, r1)
    }

    #[test]
    fn spatial_access_set_is_canonical_and_deduplicated() {
        let object = ObjectKey::new(StableObjectId(5), 2);
        let keys = [
            AccessKey::Global(GlobalKey(9)),
            AccessKey::Object(object),
            AccessKey::Cell(CellKey::new(3, 4)),
            AccessKey::Footprint(FootprintKey { object, ordinal: 1 }),
            AccessKey::Manager(ManagerKey(2)),
            AccessKey::Reservation(ReservationKey(7)),
            AccessKey::AirBucket(AirBucketKey { x: 1, y: 2, layer: 3 }),
            AccessKey::TrackBucket(TrackBucketKey { x: 5, y: 6 }),
        ];
        let mut set = AccessSet::new();
        for key in keys.iter().rev() {
            assert!(set.insert(*key));
        }
        assert!(!set.insert(keys[0]));
        assert_eq!(set.len(), keys.len());
        let mut expected = keys.to_vec();
        expected.sort();
        assert_eq!(set.iter().collect::<Vec<_>>(), expected);
        let rebuilt = AccessSet::from_keys(keys.iter().copied().chain(keys.iter().copied()));
        assert_eq!(rebuilt, set);
        let subset = AccessSet::from_keys([keys[1], keys[2]]);
        assert!(subset.is_subset_of(&set));
        assert!(!set.is_subset_of(&subset));
        assert_eq!(subset.intersection(&set), subset);
        assert_eq!(set.union(&subset), set);
        assert!(AccessSet::new().is_empty());
    }

    #[test]
    fn spatial_work_key_preserves_repeated_native_stage_visits() {
        let object = ObjectKey::new(StableObjectId(1), 1);
        let mut work = WorkSet::new();
        let first = WorkKey::new(1, object, WorkStage(2), 0);
        let second = WorkKey::new(2, object, WorkStage(2), 0);
        let third = WorkKey::new(1, object, WorkStage(3), 0);
        work.insert(first).unwrap();
        assert_eq!(work.insert(first), Err(AccessError::DuplicateWorkKey));
        work.insert(second).unwrap();
        work.insert(third).unwrap();
        // Same object and stage with a new visit ordinal, and a new stage on
        // the same visit, are both legal native work identities.
        assert_eq!(work.len(), 3);
        assert!(work.contains(&first));
        assert!(work.contains(&second));
        assert!(work.contains(&third));
        let ordered: Vec<WorkKey> = work.iter().collect();
        let mut sorted = vec![first, second, third];
        sorted.sort();
        assert_eq!(ordered, sorted);
    }

    #[test]
    fn spatial_grant_rejects_foreign_and_stale_session() {
        let (atlas, obj0, _obj1, _global, r0, r1) = atlas_with_objects();
        let session = SessionId(7);
        let epoch = atlas.epoch();
        let mut book = GrantBook::new(session, epoch, [r0, r1]).unwrap();
        let key_obj = AccessKey::Object(obj0);
        let key_cell = AccessKey::Cell(CellKey::new(0, 0));
        let reads = AccessSet::from_keys([key_obj, key_cell]);
        let writes = AccessSet::from_keys([key_cell]);
        let stamp = AccessStamp::new(session, 1, u32::MAX, 0, epoch, 1, 1);
        assert_eq!(AccessStamp::next_binary_frame(u32::MAX), 0);
        book.begin_phase(stamp).unwrap();
        assert_eq!(book.begin_phase(stamp), Err(AccessError::StaleStamp));
        let foreign_stamp = AccessStamp::new(SessionId(8), 2, 0, 0, epoch, 1, 1);
        assert_eq!(book.begin_phase(foreign_stamp), Err(AccessError::ForeignSession));
        let grant = book.issue_grant(stamp, r0, reads.clone(), writes.clone()).unwrap();
        assert_eq!(
            book.issue_grant(stamp, r0, reads.clone(), writes.clone()).err(),
            Some(AccessError::DuplicateGrant)
        );
        assert_eq!(
            book.issue_grant(
                stamp,
                r1,
                AccessSet::from_keys([key_obj]),
                AccessSet::from_keys([key_cell]),
            )
            .err(),
            Some(AccessError::WriteNotInReadSet)
        );
        // A book bound to another session rejects this session's grant and a
        // foreign book's token is rejected without touching the first book.
        let mut other = GrantBook::new(SessionId(8), epoch, [r0, r1]).unwrap();
        assert_ne!(book.identity(), other.identity());
        assert_eq!(other.begin_phase(stamp), Err(AccessError::ForeignSession));
        assert_eq!(other.verify_grant(&grant), Err(AccessError::ForeignGrant));
        let other_stamp = AccessStamp::new(SessionId(8), 1, 0, 0, epoch, 1, 1);
        other.begin_phase(other_stamp).unwrap();
        let other_grant = other.issue_grant(other_stamp, r0, reads.clone(), writes.clone()).unwrap();
        let other_token = other.prepare(other_grant).unwrap();
        assert_eq!(book.authorize(other_token).err(), Some(AccessError::ForeignToken));
        // Normal single-use flow and exact access boundaries.
        let token = book.prepare(grant).unwrap();
        let auth = book.authorize(token).unwrap();
        book.validate_authorization(&auth).unwrap();
        book.read(&auth, key_obj).unwrap();
        book.write(&auth, key_cell).unwrap();
        assert_eq!(book.write(&auth, key_obj), Err(AccessError::OutOfBounds));
        assert_eq!(auth.check_read(key_obj), Ok(()));
        assert_eq!(auth.check_write(key_cell), Ok(()));
        assert_eq!(auth.check_write(key_obj), Err(AccessError::OutOfBounds));
        assert_eq!(auth.check_access(AccessKind::Read, key_cell), Ok(()));
        assert_eq!(auth.check_read(AccessKey::Cell(CellKey::new(1, 1))), Err(AccessError::OutOfBounds));
        assert_eq!(auth.check_read_set(&reads), Ok(()));
        assert_eq!(auth.check_write_set(&writes), Ok(()));
        assert_eq!(
            auth.check_write_set(&AccessSet::from_keys([key_obj])),
            Err(AccessError::OutOfBounds)
        );
        // A newer native phase (with the wrapped binary frame) stales the old
        // authorization and any prepared token from the old phase.
        let next_stamp = AccessStamp::new(session, 1, 0, 1, epoch, 1, 1);
        book.begin_phase(next_stamp).unwrap();
        assert_eq!(book.validate_authorization(&auth), Err(AccessError::StaleStamp));
        assert_eq!(book.read(&auth, key_obj), Err(AccessError::StaleStamp));
        let fresh_grant = book.issue_grant(next_stamp, r1, reads.clone(), writes.clone()).unwrap();
        let fresh_token = book.prepare(fresh_grant).unwrap();
        let third_stamp = AccessStamp::new(session, 2, 0, 0, epoch, 2, 2);
        book.begin_phase(third_stamp).unwrap();
        assert_eq!(book.authorize(fresh_token).err(), Some(AccessError::StaleStamp));
        book.poison();
        assert!(book.is_closed());
        assert_eq!(book.validate_authorization(&auth), Err(AccessError::BookClosed));
    }

    #[test]
    fn spatial_grant_for_atlas_rejects_cross_owner_and_out_of_bounds_keys() {
        let (atlas, obj0, obj1, global, r0, r1) = atlas_with_objects();
        let session = SessionId(9);
        let epoch = atlas.epoch();
        let mut book = GrantBook::new(session, epoch, [r0, r1]).unwrap();
        let stamp = AccessStamp::new(session, 1, 0, 0, epoch, 1, 1);
        book.begin_phase(stamp).unwrap();
        let valid_reads = AccessSet::from_keys([
            AccessKey::Object(obj0),
            AccessKey::Cell(CellKey::new(18, 12)),
            AccessKey::Manager(ManagerKey(3)),
        ]);
        // Cell (18,12) belongs to r1, so it is invalid for an r0 grant.
        // First prove a clean r0 grant using its own cells and manager.
        let r0_reads = AccessSet::from_keys([
            AccessKey::Object(obj0),
            AccessKey::Cell(CellKey::new(0, 0)),
            AccessKey::Manager(ManagerKey(3)),
        ]);
        let r0_writes = AccessSet::from_keys([AccessKey::Cell(CellKey::new(0, 0))]);
        let grant = book.issue_grant_for_atlas(&atlas, stamp, r0, r0_reads.clone(), r0_writes.clone()).unwrap();
        assert_eq!(grant.region(), r0);
        drop(grant);
        assert_eq!(
            book.issue_grant_for_atlas(
                &atlas,
                stamp,
                r0,
                AccessSet::from_keys([AccessKey::Object(obj1)]),
                AccessSet::new(),
            )
            .err(),
            Some(AccessError::CrossOwner)
        );
        assert_eq!(
            book.issue_grant_for_atlas(
                &atlas,
                stamp,
                r0,
                AccessSet::from_keys([AccessKey::Object(global)]),
                AccessSet::new(),
            )
            .err(),
            Some(AccessError::CrossOwner)
        );
        assert_eq!(
            book.issue_grant_for_atlas(
                &atlas,
                stamp,
                r0,
                AccessSet::from_keys([AccessKey::Cell(CellKey::new(19, 0))]),
                AccessSet::new(),
            )
            .err(),
            Some(AccessError::InvalidCell)
        );
        assert_eq!(
            book.issue_grant_for_atlas(&atlas, stamp, r0, valid_reads, AccessSet::new()).err(),
            Some(AccessError::CrossOwner)
        );
        assert_eq!(
            book.issue_grant_for_atlas(
                &atlas,
                stamp,
                r0,
                AccessSet::from_keys([AccessKey::Footprint(FootprintKey {
                    object: obj1,
                    ordinal: 0,
                })]),
                AccessSet::new(),
            )
            .err(),
            Some(AccessError::CrossOwner)
        );
        // Failed requests did not consume the r1 phase-region slot or the r0 slot;
        // a valid r1 grant still succeeds.
        let r1_reads = AccessSet::from_keys([
            AccessKey::Object(obj1),
            AccessKey::Cell(CellKey::new(18, 12)),
        ]);
        let r1_writes = AccessSet::from_keys([AccessKey::Cell(CellKey::new(18, 12))]);
        let r1_grant = book.issue_grant_for_atlas(&atlas, stamp, r1, r1_reads, r1_writes).unwrap();
        assert_eq!(r1_grant.region(), r1);
        assert_eq!(
            book.issue_grant_for_atlas(&atlas, stamp, r1, AccessSet::new(), AccessSet::new()).err(),
            Some(AccessError::DuplicateGrant)
        );
    }
}