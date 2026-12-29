//! Read-only halo snapshots and closure certificates.
//!
//! A halo snapshot records a bounded set of cross-owner read dependencies
//! captured under one access stamp. It is a contract object, not a copy of
//! native planes: the native adapter supplies the values and keeps canonical
//! iteration native. A missing key is always an error, never a fake default.
//!
//! Coordinator trust boundary: opening a `HaloReader` or constructing a
//! `HaloClosureCertificate` requires a `GrantBook` obtained from the public
//! coordinator factory plus its consumed `AccessAuthorization`. Constructing a
//! book declares coordinator authority; capabilities remain bound to that
//! book's unique identity, grant serial and phase generation, so cross-book
//! capabilities and open certificates are rejected.

use std::collections::{BTreeMap, BTreeSet};

use crate::access::{AccessAuthorization, AccessError, AccessKey, AccessStamp, GrantBook};
use crate::ownership::{OwnershipEpoch, RegionId};
use crate::ownership_atlas::{ChunkKey, OwnerAtlas};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HaloError {
    InvalidCapacity,
    InvalidStamp,
    StaleStamp,
    StaleEpoch,
    StaleVersion,
    VersionMismatch,
    /// Certificate is not closed; callers must not treat it as certification.
    NotClosed,
    UnknownOwner,
    UnknownRegion,
    DuplicateKey,
    EntryLimit,
    UnknownCell,
    UnknownObject,
    UnknownTile,
    InvalidTile,
    MissingKey,
    NotAuthorized,
}

/// One immutable halo entry with the versions it was captured under. Entries
/// are private to the snapshot and values are only returned through a
/// validated `HaloReader`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HaloEntry<T> {
    value: T,
    tile: Option<ChunkKey>,
    tile_version: Option<u64>,
    object_version: Option<u64>,
}

/// Bounded dependency snapshot captured for one owner and access stamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HaloSnapshot<T> {
    stamp: AccessStamp,
    owner: RegionId,
    epoch: OwnershipEpoch,
    topology_version: u64,
    layout_version: u64,
    object_directory_version: u64,
    tile_versions: BTreeMap<ChunkKey, u64>,
    tile_owners: BTreeMap<ChunkKey, RegionId>,
    entries: BTreeMap<AccessKey, HaloEntry<T>>,
    max_entries: usize,
}

impl<T> HaloSnapshot<T> {
    pub fn new(
        atlas: &OwnerAtlas,
        stamp: AccessStamp,
        owner: RegionId,
        max_entries: usize,
    ) -> Result<Self, HaloError> {
        if max_entries == 0 {
            return Err(HaloError::InvalidCapacity);
        }
        if stamp.validate().is_err() {
            return Err(HaloError::InvalidStamp);
        }
        if stamp.epoch != atlas.epoch() {
            return Err(HaloError::StaleEpoch);
        }
        if !atlas.contains_region(owner) {
            return Err(HaloError::UnknownRegion);
        }
        let versions = atlas.versions();
        Ok(Self {
            stamp,
            owner,
            epoch: atlas.epoch(),
            topology_version: versions.topology(),
            layout_version: versions.layout(),
            object_directory_version: versions.object_directory(),
            tile_versions: BTreeMap::new(),
            tile_owners: BTreeMap::new(),
            entries: BTreeMap::new(),
            max_entries,
        })
    }

    pub fn stamp(&self) -> AccessStamp { self.stamp }
    pub fn owner(&self) -> RegionId { self.owner }
    pub fn epoch(&self) -> OwnershipEpoch { self.epoch }
    pub fn topology_version(&self) -> u64 { self.topology_version }
    pub fn layout_version(&self) -> u64 { self.layout_version }
    pub fn object_directory_version(&self) -> u64 { self.object_directory_version }
    pub fn max_entries(&self) -> usize { self.max_entries }
    pub fn entry_count(&self) -> usize { self.entries.len() }
    pub fn tile_version(&self, tile: ChunkKey) -> Option<u64> {
        self.tile_versions.get(&tile).copied()
    }
    pub fn tile_owner(&self, tile: ChunkKey) -> Option<RegionId> {
        self.tile_owners.get(&tile).copied()
    }

    fn check_current(&self, atlas: &OwnerAtlas) -> Result<(), HaloError> {
        if atlas.epoch() != self.epoch {
            return Err(HaloError::StaleEpoch);
        }
        let versions = atlas.versions();
        if versions.topology() != self.topology_version
            || versions.layout() != self.layout_version
            || versions.object_directory() != self.object_directory_version
        {
            return Err(HaloError::StaleVersion);
        }
        if !atlas.contains_region(self.owner) {
            return Err(HaloError::UnknownOwner);
        }
        for (tile, version) in &self.tile_versions {
            if atlas.tile_version(*tile) != Some(*version) {
                return Err(HaloError::StaleVersion);
            }
            if atlas.region_of_chunk(*tile) != self.tile_owners.get(tile).copied() {
                return Err(HaloError::StaleVersion);
            }
        }
        Ok(())
    }

    /// Add one dependency while the snapshot is being constructed. The entry
    /// limit is strict; duplicate keys and out-of-range cells fail closed.
    pub fn insert(
        &mut self,
        atlas: &OwnerAtlas,
        key: AccessKey,
        tile: Option<ChunkKey>,
        value: T,
    ) -> Result<(), HaloError> {
        self.check_current(atlas)?;
        if self.entries.contains_key(&key) {
            return Err(HaloError::DuplicateKey);
        }
        if self.entries.len() >= self.max_entries {
            return Err(HaloError::EntryLimit);
        }
        let resolved_tile = match key {
            AccessKey::Cell(cell) => {
                let derived = atlas
                    .layout()
                    .chunk_of_cell(cell)
                    .map_err(|_| HaloError::UnknownCell)?;
                if let Some(explicit) = tile {
                    if explicit != derived {
                        return Err(HaloError::InvalidTile);
                    }
                }
                Some(derived)
            }
            _ => tile,
        };
        let mut pinned_tile_version = None;
        let mut pinned_tile_owner = None;
        if let Some(chunk) = resolved_tile {
            let version = atlas.tile_version(chunk).ok_or(HaloError::UnknownTile)?;
            let owner = atlas.region_of_chunk(chunk).ok_or(HaloError::UnknownTile)?;
            if let Some(existing) = self.tile_versions.get(&chunk) {
                if *existing != version || self.tile_owners.get(&chunk).copied() != Some(owner) {
                    return Err(HaloError::StaleVersion);
                }
            }
            pinned_tile_version = Some(version);
            pinned_tile_owner = Some(owner);
        }
        let object_version = match key {
            AccessKey::Object(object) => {
                Some(atlas.object_version(object).ok_or(HaloError::UnknownObject)?)
            }
            AccessKey::Footprint(footprint) => {
                Some(atlas.object_version(footprint.object).ok_or(HaloError::UnknownObject)?)
            }
            _ => None,
        };
        if let (Some(chunk), Some(version), Some(owner)) =
            (resolved_tile, pinned_tile_version, pinned_tile_owner)
        {
            self.tile_versions.insert(chunk, version);
            self.tile_owners.insert(chunk, owner);
        }
        self.entries.insert(
            key,
            HaloEntry {
                value,
                tile: resolved_tile,
                tile_version: pinned_tile_version,
                object_version,
            },
        );
        Ok(())
    }
}

/// Immutable, validated read view over one halo snapshot. Opening a reader
/// requires the consumed authorization and the grant book that issued it.
#[derive(Debug)]
pub struct HaloReader<'a, T> {
    snapshot: &'a HaloSnapshot<T>,
    authorization: &'a AccessAuthorization,
    book: &'a GrantBook,
    atlas: &'a OwnerAtlas,
}

fn map_access_error(error: AccessError) -> HaloError {
    match error {
        AccessError::OutOfBounds => HaloError::NotAuthorized,
        _ => HaloError::StaleStamp,
    }
}

impl<'a, T> HaloReader<'a, T> {
    pub fn new(
        book: &'a GrantBook,
        authorization: &'a AccessAuthorization,
        snapshot: &'a HaloSnapshot<T>,
        atlas: &'a OwnerAtlas,
    ) -> Result<Self, HaloError> {
        book.validate_authorization(authorization)
            .map_err(map_access_error)?;
        let stamp = authorization.stamp();
        if stamp.validate().is_err() {
            return Err(HaloError::InvalidStamp);
        }
        if snapshot.stamp != stamp {
            return Err(HaloError::StaleStamp);
        }
        if snapshot.owner != authorization.region() {
            return Err(HaloError::NotAuthorized);
        }
        snapshot.check_current(atlas)?;
        Ok(Self { snapshot, authorization, book, atlas })
    }

    pub fn stamp(&self) -> AccessStamp { self.authorization.stamp() }
    pub fn owner(&self) -> RegionId { self.snapshot.owner }

    fn validate_entry(&self, key: AccessKey, entry: &HaloEntry<T>) -> Result<(), HaloError> {
        if let Some(tile) = entry.tile {
            if entry.tile_version != self.snapshot.tile_version(tile) {
                return Err(HaloError::VersionMismatch);
            }
            if self.atlas.tile_version(tile) != entry.tile_version {
                return Err(HaloError::StaleVersion);
            }
            if self.atlas.region_of_chunk(tile) != self.snapshot.tile_owner(tile) {
                return Err(HaloError::StaleVersion);
            }
        }
        if let Some(expected) = entry.object_version {
            let object = match key {
                AccessKey::Object(object) => object,
                AccessKey::Footprint(footprint) => footprint.object,
                _ => return Err(HaloError::VersionMismatch),
            };
            if self.atlas.object_version(object) != Some(expected) {
                return Err(HaloError::StaleVersion);
            }
        }
        Ok(())
    }

    /// Read one dependency. A live consumed authorization for this book and
    /// phase, its matching read set, atlas versions and entry versions are all
    /// checked before returning the stored value.
    pub fn read(&self, key: AccessKey) -> Result<&T, HaloError> {
        self.book.read(self.authorization, key).map_err(map_access_error)?;
        self.snapshot.check_current(self.atlas)?;
        let entry = self.snapshot.entries.get(&key).ok_or(HaloError::MissingKey)?;
        self.validate_entry(key, entry)?;
        Ok(&entry.value)
    }
}

/// Deterministic blocking reasons for a halo closure certificate. Variant
/// order is the priority order; key-bearing reasons sort by key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClosureReason {
    StaleStamp,
    StaleVersion,
    InvalidDependency,
    MissingKey(AccessKey),
    UnauthorizedKey(AccessKey),
}

fn base_reason(error: HaloError) -> ClosureReason {
    match error {
        HaloError::InvalidStamp | HaloError::StaleStamp => ClosureReason::StaleStamp,
        HaloError::StaleEpoch | HaloError::StaleVersion | HaloError::VersionMismatch => {
            ClosureReason::StaleVersion
        }
        _ => ClosureReason::InvalidDependency,
    }
}

/// Whether a phase's halo reads are closed. The certificate carries ordered,
/// deduplicated reasons; an empty reason list is the only success outcome.
/// Certificates are constructed only by `evaluate` from a live grant-book
/// authorization; there is no public reason-injection constructor. Each
/// certificate records the issuing book identity, grant serial and phase
/// generation and can be validated against that live capability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HaloClosureCertificate {
    book_id: u64,
    grant_serial: u64,
    stamp: AccessStamp,
    owner: RegionId,
    closed: bool,
    reasons: Vec<ClosureReason>,
}

impl HaloClosureCertificate {
    fn from_reasons(
        book_id: u64,
        grant_serial: u64,
        stamp: AccessStamp,
        owner: RegionId,
        reasons: impl IntoIterator<Item = ClosureReason>,
    ) -> Self {
        let unique: BTreeSet<ClosureReason> = reasons.into_iter().collect();
        let ordered: Vec<ClosureReason> = unique.into_iter().collect();
        let closed = ordered.is_empty();
        Self { book_id, grant_serial, stamp, owner, closed, reasons: ordered }
    }

    /// Evaluate the required dependency keys through an authorization issued by
    /// `book`. Every missing, unauthorized or stale dependency becomes a reason.
    /// The output is bound to the issuing book, grant serial and phase generation.
    pub fn evaluate<T>(
        book: &GrantBook,
        authorization: &AccessAuthorization,
        snapshot: &HaloSnapshot<T>,
        atlas: &OwnerAtlas,
        required: impl IntoIterator<Item = AccessKey>,
    ) -> Self {
        let owner = snapshot.owner();
        let stamp = authorization.stamp();
        let book_id = authorization.book_identity();
        let grant_serial = authorization.serial();
        let mut reasons = BTreeSet::new();
        match HaloReader::new(book, authorization, snapshot, atlas) {
            Err(error) => {
                reasons.insert(base_reason(error));
            }
            Ok(reader) => {
                for key in required {
                    if let Err(error) = reader.read(key) {
                        reasons.insert(match error {
                            HaloError::MissingKey => ClosureReason::MissingKey(key),
                            HaloError::NotAuthorized => ClosureReason::UnauthorizedKey(key),
                            other => base_reason(other),
                        });
                    }
                }
            }
        }
        Self::from_reasons(book_id, grant_serial, stamp, owner, reasons)
    }

    /// Production closure form: derive the required keys from the live
    /// authorized grant's actual read set instead of a caller-supplied list.
    /// An empty read set is never a closed certificate.
    pub fn evaluate_authorized<T>(
        book: &GrantBook,
        authorization: &AccessAuthorization,
        snapshot: &HaloSnapshot<T>,
        atlas: &OwnerAtlas,
    ) -> Self {
        if authorization.reads().is_empty() {
            return Self::from_reasons(
                authorization.book_identity(),
                authorization.serial(),
                authorization.stamp(),
                snapshot.owner(),
                [ClosureReason::InvalidDependency],
            );
        }
        Self::evaluate(book, authorization, snapshot, atlas, authorization.reads().iter())
    }

    /// Issuing book identity recorded on this certificate.
    pub fn book_identity(&self) -> u64 { self.book_id }
    /// Grant serial recorded on this certificate.
    pub fn grant_serial(&self) -> u64 { self.grant_serial }
    /// Native phase generation recorded on this certificate.
    pub fn generation(&self) -> u32 { self.stamp.generation }
    pub fn stamp(&self) -> AccessStamp { self.stamp }
    pub fn owner(&self) -> RegionId { self.owner }
    pub fn is_closed(&self) -> bool { self.closed }
    pub fn reasons(&self) -> &[ClosureReason] { &self.reasons }

    /// Validate this certificate for a live authorization. A non-closed
    /// certificate is rejected first with `HaloError::NotClosed`; only a closed
    /// certificate is then checked for matching issuing book, grant serial,
    /// phase generation, region and a live consumed authorization.
    pub fn validate_for(
        &self,
        book: &GrantBook,
        authorization: &AccessAuthorization,
    ) -> Result<(), HaloError> {
        if !self.closed {
            return Err(HaloError::NotClosed);
        }
        if self.book_id != book.identity() || self.book_id != authorization.book_identity() {
            return Err(HaloError::StaleStamp);
        }
        if self.grant_serial != authorization.serial() {
            return Err(HaloError::StaleStamp);
        }
        if self.stamp != authorization.stamp() {
            return Err(HaloError::StaleStamp);
        }
        if self.owner != authorization.region() {
            return Err(HaloError::NotAuthorized);
        }
        book.validate_authorization(authorization).map_err(map_access_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::{AccessSet, SessionId};
    use crate::ownership_atlas::{CellKey, ObjectKey, ObjectOwner, TileLayout};

    fn atlas_with_two_regions() -> (OwnerAtlas, RegionId, RegionId, ObjectKey) {
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        let layout = TileLayout::new(19, 13, 8).unwrap();
        let mut atlas = OwnerAtlas::new(
            OwnershipEpoch(5),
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
        let object = atlas.spawn_object(fence, ObjectOwner::Region(r1)).unwrap();
        (atlas, r0, r1, object)
    }

    fn authorized(
        atlas: &OwnerAtlas,
        stamp: AccessStamp,
        region: RegionId,
        reads: AccessSet,
    ) -> (GrantBook, AccessAuthorization) {
        let mut book =
            GrantBook::new(stamp.session, atlas.epoch(), [RegionId(0), RegionId(1)]).unwrap();
        book.begin_phase(stamp).unwrap();
        let grant = book.issue_grant(stamp, region, reads, AccessSet::new()).unwrap();
        let token = book.prepare(grant).unwrap();
        let authorization = book.authorize(token).unwrap();
        (book, authorization)
    }

    #[test]
    fn spatial_halo_reader_rejects_missing_stale_and_unauthorized_keys() {
        let (atlas, r0, _r1, object) = atlas_with_two_regions();
        let epoch = atlas.epoch();
        let stamp = AccessStamp::new(SessionId(3), 1, u32::MAX, 0, epoch, 1, 1);
        let cell = CellKey::new(18, 12);
        let other_cell = CellKey::new(0, 0);
        let cell_key = AccessKey::Cell(cell);
        let other_key = AccessKey::Cell(other_cell);
        let object_key = AccessKey::Object(object);
        assert!(matches!(
            HaloSnapshot::<u32>::new(&atlas, stamp, r0, 0),
            Err(HaloError::InvalidCapacity)
        ));
        let mut snapshot = HaloSnapshot::new(&atlas, stamp, r0, 2).unwrap();
        snapshot.insert(&atlas, cell_key, None, 7u32).unwrap();
        snapshot.insert(&atlas, object_key, None, 9u32).unwrap();
        assert_eq!(snapshot.entry_count(), 2);
        assert_eq!(snapshot.tile_version(ChunkKey::new(2, 1)), Some(1));
        assert_eq!(snapshot.tile_owner(ChunkKey::new(2, 1)), Some(RegionId(1)));
        assert_eq!(snapshot.insert(&atlas, object_key, None, 1u32), Err(HaloError::DuplicateKey));
        assert_eq!(snapshot.insert(&atlas, other_key, None, 1u32), Err(HaloError::EntryLimit));
        let access = AccessSet::from_keys([cell_key, other_key]);
        let (book, authorization) = authorized(&atlas, stamp, r0, access);
        let reader = HaloReader::new(&book, &authorization, &snapshot, &atlas).unwrap();
        assert_eq!(reader.read(cell_key), Ok(&7u32));
        // Authorized but absent: never a fake default.
        assert_eq!(reader.read(other_key), Err(HaloError::MissingKey));
        // Present but not in the access set.
        assert_eq!(reader.read(object_key), Err(HaloError::NotAuthorized));
        // Neither present nor authorized.
        let denied = AccessKey::Cell(CellKey::new(1, 1));
        assert_eq!(reader.read(denied), Err(HaloError::NotAuthorized));
        // A different access stamp cannot open the snapshot even with a live authorization.
        let wrong_stamp = AccessStamp::new(SessionId(3), 2, 0, 0, epoch, 1, 1);
        let (wrong_book, wrong_authorization) =
            authorized(&atlas, wrong_stamp, r0, AccessSet::from_keys([cell_key, other_key]));
        assert!(matches!(
            HaloReader::new(&wrong_book, &wrong_authorization, &snapshot, &atlas),
            Err(HaloError::StaleStamp)
        ));
        // Wrong tile pins and out-of-range entries fail closed.
        let mut probe = HaloSnapshot::new(&atlas, stamp, r0, 3).unwrap();
        assert_eq!(
            probe.insert(&atlas, cell_key, Some(ChunkKey::new(0, 0)), 1u32),
            Err(HaloError::InvalidTile)
        );
        assert_eq!(
            probe.insert(&atlas, AccessKey::Cell(CellKey::new(19, 0)), None, 1u32),
            Err(HaloError::UnknownCell)
        );
        assert_eq!(
            probe.insert(&atlas, object_key, Some(ChunkKey::new(9, 0)), 1u32),
            Err(HaloError::UnknownTile)
        );
        assert_eq!(probe.entry_count(), 0);
    }

    #[test]
    fn spatial_halo_invalidates_on_layout_and_object_version_change() {
        let (mut atlas, r0, _r1, object) = atlas_with_two_regions();
        let epoch = atlas.epoch();
        let stamp = AccessStamp::new(SessionId(4), 2, 0, 1, epoch, 1, 1);
        let cell_key = AccessKey::Cell(CellKey::new(18, 12));
        let object_key = AccessKey::Object(object);
        let mut snapshot = HaloSnapshot::new(&atlas, stamp, r0, 4).unwrap();
        snapshot.insert(&atlas, cell_key, None, 11u32).unwrap();
        snapshot.insert(&atlas, object_key, None, 12u32).unwrap();
        let (book, authorization) =
            authorized(&atlas, stamp, r0, AccessSet::from_keys([cell_key, object_key]));
        {
            let reader = HaloReader::new(&book, &authorization, &snapshot, &atlas).unwrap();
            assert_eq!(reader.read(cell_key), Ok(&11u32));
            assert_eq!(reader.read(object_key), Ok(&12u32));
        }
        // Compaction retires the layout stamp without changing the epoch.
        let fence = atlas.version_fence();
        atlas.retire_layout(fence).unwrap();
        assert!(matches!(
            HaloReader::new(&book, &authorization, &snapshot, &atlas),
            Err(HaloError::StaleVersion)
        ));
        let cert = HaloClosureCertificate::evaluate(
            &book,
            &authorization,
            &snapshot,
            &atlas,
            [cell_key, object_key],
        );
        assert!(!cert.is_closed());
        assert_eq!(cert.reasons(), [ClosureReason::StaleVersion].as_slice());
        // A fresh snapshot still goes stale when its object generation moves.
        let stamp2 = AccessStamp::new(SessionId(4), 2, 0, 2, epoch, 2, 2);
        let mut snapshot2 = HaloSnapshot::new(&atlas, stamp2, r0, 4).unwrap();
        snapshot2.insert(&atlas, object_key, None, 21u32).unwrap();
        let (book2, authorization2) =
            authorized(&atlas, stamp2, r0, AccessSet::from_keys([object_key]));
        {
            let reader = HaloReader::new(&book2, &authorization2, &snapshot2, &atlas).unwrap();
            assert_eq!(reader.read(object_key), Ok(&21u32));
        }
        let fence = atlas.version_fence();
        atlas.transition_object(fence, object, ObjectOwner::Global).unwrap();
        assert!(matches!(
            HaloReader::new(&book2, &authorization2, &snapshot2, &atlas),
            Err(HaloError::StaleVersion)
        ));
    }

    #[test]
    fn spatial_halo_closure_lists_ordered_reasons() {
        let (atlas, r0, _r1, object) = atlas_with_two_regions();
        let epoch = atlas.epoch();
        let stamp = AccessStamp::new(SessionId(5), 3, 0, 0, epoch, 1, 1);
        let present = AccessKey::Cell(CellKey::new(18, 12));
        let missing = AccessKey::Cell(CellKey::new(0, 0));
        let unauthorized = AccessKey::Cell(CellKey::new(1, 1));
        let object_key = AccessKey::Object(object);
        let mut snapshot = HaloSnapshot::new(&atlas, stamp, r0, 3).unwrap();
        snapshot.insert(&atlas, present, None, 5u32).unwrap();
        let access = AccessSet::from_keys([present, missing, object_key]);
        let (book, authorization) = authorized(&atlas, stamp, r0, access);
        let cert = HaloClosureCertificate::evaluate(
            &book,
            &authorization,
            &snapshot,
            &atlas,
            [present, missing, unauthorized, missing],
        );
        assert!(!cert.is_closed());
        assert_eq!(cert.stamp(), stamp);
        assert_eq!(cert.owner(), r0);
        assert_eq!(
            cert.reasons(),
            [
                ClosureReason::MissingKey(missing),
                ClosureReason::UnauthorizedKey(unauthorized),
            ]
            .as_slice()
        );
        let closed = HaloClosureCertificate::evaluate(
            &book,
            &authorization,
            &snapshot,
            &atlas,
            [present],
        );
        assert!(closed.is_closed());
        assert!(closed.reasons().is_empty());
        // Private ordering/dedup helper: tests are a child module of halo.rs.
        let manual = HaloClosureCertificate::from_reasons(
            book.identity(),
            authorization.serial(),
            stamp,
            r0,
            [
                ClosureReason::UnauthorizedKey(unauthorized),
                ClosureReason::StaleStamp,
                ClosureReason::MissingKey(missing),
                ClosureReason::StaleStamp,
            ],
        );
        assert_eq!(
            manual.reasons(),
            [
                ClosureReason::StaleStamp,
                ClosureReason::MissingKey(missing),
                ClosureReason::UnauthorizedKey(unauthorized),
            ]
            .as_slice()
        );
        let wrong_stamp = AccessStamp::new(SessionId(5), 4, 0, 0, epoch, 1, 1);
        let (wrong_book, wrong_authorization) =
            authorized(&atlas, wrong_stamp, r0, AccessSet::from_keys([present]));
        let stale = HaloClosureCertificate::evaluate(
            &wrong_book,
            &wrong_authorization,
            &snapshot,
            &atlas,
            [present],
        );
        assert_eq!(stale.reasons(), [ClosureReason::StaleStamp].as_slice());
    }

    #[test]
    fn spatial_halo_authorized_closure_uses_grant_reads_and_rejects_empty() {
        let (atlas, r0, _r1, _object) = atlas_with_two_regions();
        let epoch = atlas.epoch();
        let stamp = AccessStamp::new(SessionId(8), 4, 0, 0, epoch, 1, 1);
        let present = AccessKey::Cell(CellKey::new(18, 12));
        let absent = AccessKey::Cell(CellKey::new(0, 0));
        let mut snapshot = HaloSnapshot::new(&atlas, stamp, r0, 2).unwrap();
        snapshot.insert(&atlas, present, None, 5u32).unwrap();

        let (book, authorization) = authorized(&atlas, stamp, r0, AccessSet::from_keys([present]));
        let closed = HaloClosureCertificate::evaluate_authorized(
            &book, &authorization, &snapshot, &atlas,
        );
        assert!(closed.is_closed());
        assert!(closed.validate_for(&book, &authorization).is_ok());

        let (missing_book, missing_auth) = authorized(&atlas, stamp, r0, AccessSet::from_keys([absent]));
        let missing = HaloClosureCertificate::evaluate_authorized(
            &missing_book, &missing_auth, &snapshot, &atlas,
        );
        assert!(!missing.is_closed());
        assert_eq!(missing.reasons(), [ClosureReason::MissingKey(absent)].as_slice());

        let (empty_book, empty_auth) = authorized(&atlas, stamp, r0, AccessSet::new());
        let empty = HaloClosureCertificate::evaluate_authorized(
            &empty_book, &empty_auth, &snapshot, &atlas,
        );
        assert!(!empty.is_closed());
        assert_eq!(empty.reasons(), [ClosureReason::InvalidDependency].as_slice());
    }

    #[test]
    fn spatial_halo_requires_matching_grant_book_and_live_authorization() {
        let (atlas, r0, r1, object) = atlas_with_two_regions();
        let epoch = atlas.epoch();
        let stamp = AccessStamp::new(SessionId(6), 4, 0, 0, epoch, 1, 1);
        let cell_key = AccessKey::Cell(CellKey::new(18, 12));
        let other_key = AccessKey::Cell(CellKey::new(0, 0));
        let object_key = AccessKey::Object(object);
        let mut snapshot = HaloSnapshot::new(&atlas, stamp, r0, 4).unwrap();
        snapshot.insert(&atlas, cell_key, None, 31u32).unwrap();
        snapshot.insert(&atlas, other_key, None, 32u32).unwrap();
        let reads = AccessSet::from_keys([cell_key, other_key]);
        let (mut book, authorization) = authorized(&atlas, stamp, r0, reads.clone());
        // Same session, stamp and read set, but issued by another grant book.
        let (other_book, other_authorization) = authorized(&atlas, stamp, r0, reads.clone());
        let valid_cert = HaloClosureCertificate::evaluate(
            &book,
            &authorization,
            &snapshot,
            &atlas,
            [cell_key, other_key],
        );
        assert!(valid_cert.is_closed());
        assert_eq!(valid_cert.book_identity(), book.identity());
        assert_eq!(valid_cert.grant_serial(), authorization.serial());
        assert_eq!(valid_cert.generation(), stamp.generation);
        assert_eq!(valid_cert.validate_for(&book, &authorization), Ok(()));
        assert_eq!(
            valid_cert.validate_for(&other_book, &other_authorization),
            Err(HaloError::StaleStamp)
        );
        assert_eq!(
            valid_cert.validate_for(&book, &other_authorization),
            Err(HaloError::StaleStamp)
        );
        assert_eq!(
            valid_cert.validate_for(&other_book, &authorization),
            Err(HaloError::StaleStamp)
        );
        assert!(matches!(
            HaloReader::new(&book, &other_authorization, &snapshot, &atlas),
            Err(HaloError::StaleStamp)
        ));
        assert!(matches!(
            HaloReader::new(&other_book, &authorization, &snapshot, &atlas),
            Err(HaloError::StaleStamp)
        ));
        let foreign_cert = HaloClosureCertificate::evaluate(
            &book,
            &other_authorization,
            &snapshot,
            &atlas,
            [cell_key],
        );
        assert!(!foreign_cert.is_closed());
        assert_eq!(foreign_cert.reasons(), [ClosureReason::StaleStamp].as_slice());
        assert_eq!(
            foreign_cert.validate_for(&book, &other_authorization),
            Err(HaloError::NotClosed)
        );
        // An authorization for another region cannot open this owner's snapshot.
        let (r1_book, r1_authorization) =
            authorized(&atlas, stamp, r1, AccessSet::from_keys([object_key]));
        assert!(matches!(
            HaloReader::new(&r1_book, &r1_authorization, &snapshot, &atlas),
            Err(HaloError::NotAuthorized)
        ));
        // Opening a newer phase stales the consumed authorization.
        let next_stamp = AccessStamp::new(SessionId(6), 5, 0, 0, epoch, 2, 2);
        book.begin_phase(next_stamp).unwrap();
        assert!(matches!(
            HaloReader::new(&book, &authorization, &snapshot, &atlas),
            Err(HaloError::StaleStamp)
        ));
        assert_eq!(
            valid_cert.validate_for(&book, &authorization),
            Err(HaloError::StaleStamp)
        );
        let stale_cert = HaloClosureCertificate::evaluate(
            &book,
            &authorization,
            &snapshot,
            &atlas,
            [cell_key],
        );
        assert!(!stale_cert.is_closed());
        assert_eq!(stale_cert.reasons(), [ClosureReason::StaleStamp].as_slice());
        assert_eq!(
            stale_cert.validate_for(&book, &authorization),
            Err(HaloError::NotClosed)
        );
    }

    #[test]
    fn spatial_halo_validate_for_rejects_open_missing_and_unauthorized() {
        let (atlas, r0, r1, object) = atlas_with_two_regions();
        let epoch = atlas.epoch();
        let stamp = AccessStamp::new(SessionId(7), 5, 0, 0, epoch, 1, 1);
        let present = AccessKey::Cell(CellKey::new(18, 12));
        let missing = AccessKey::Cell(CellKey::new(0, 0));
        let unauthorized = AccessKey::Cell(CellKey::new(1, 1));
        let object_key = AccessKey::Object(object);
        let mut snapshot = HaloSnapshot::new(&atlas, stamp, r0, 3).unwrap();
        snapshot.insert(&atlas, present, None, 41u32).unwrap();
        // Missing snapshot key: authorized by the grant but absent from the snapshot.
        let (book, authorization) =
            authorized(&atlas, stamp, r0, AccessSet::from_keys([present, missing]));
        let missing_cert = HaloClosureCertificate::evaluate(
            &book,
            &authorization,
            &snapshot,
            &atlas,
            [present, missing],
        );
        assert!(!missing_cert.is_closed());
        assert_eq!(
            missing_cert.reasons(),
            [ClosureReason::MissingKey(missing)].as_slice()
        );
        assert_eq!(
            missing_cert.validate_for(&book, &authorization),
            Err(HaloError::NotClosed)
        );
        // Unauthorized key: absent from the live read set.
        let (book2, authorization2) =
            authorized(&atlas, stamp, r0, AccessSet::from_keys([present]));
        let unauthorized_cert = HaloClosureCertificate::evaluate(
            &book2,
            &authorization2,
            &snapshot,
            &atlas,
            [present, unauthorized],
        );
        assert!(!unauthorized_cert.is_closed());
        assert_eq!(
            unauthorized_cert.reasons(),
            [ClosureReason::UnauthorizedKey(unauthorized)].as_slice()
        );
        assert_eq!(
            unauthorized_cert.validate_for(&book2, &authorization2),
            Err(HaloError::NotClosed)
        );
        // An authorization for another region cannot open this snapshot; the
        // resulting open certificate is rejected before any binding check.
        let (r1_book, r1_authorization) =
            authorized(&atlas, stamp, r1, AccessSet::from_keys([object_key]));
        let wrong_owner_cert = HaloClosureCertificate::evaluate(
            &r1_book,
            &r1_authorization,
            &snapshot,
            &atlas,
            [object_key],
        );
        assert!(!wrong_owner_cert.is_closed());
        assert_eq!(
            wrong_owner_cert.validate_for(&r1_book, &r1_authorization),
            Err(HaloError::NotClosed)
        );
        // A closed certificate with the matching live authorization validates.
        let closed = HaloClosureCertificate::evaluate(
            &book,
            &authorization,
            &snapshot,
            &atlas,
            [present],
        );
        assert!(closed.is_closed());
        assert_eq!(closed.validate_for(&book, &authorization), Ok(()));
    }
}
