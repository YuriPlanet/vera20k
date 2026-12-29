//! Pure ownership atlas for spatial regions.
//!
//! The atlas is a directory, not a second simulation. It records which region
//! owns every physical chunk and every stable object in one ownership epoch.
//! Topology and object-directory transitions are published only through a
//! fence captured at a quiescent frame boundary. Native stores and gameplay
//! rules remain outside this module.

use std::collections::{BTreeMap, BTreeSet};

use crate::ownership::{OwnershipEpoch, RegionId};

/// Errors returned by the ownership atlas. All mutating operations compute
/// every successor value before committing, so an error leaves the atlas
/// unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtlasError {
    InvalidEpoch,
    InvalidLayout,
    NoRegions,
    DuplicateRegion,
    UnknownRegion,
    UnknownChunk,
    DuplicateTile,
    MissingTile,
    InvalidCell,
    /// The fence's epoch/topology/layout no longer match this atlas.
    StaleFence,
    EpochOverflow,
    VersionOverflow,
    ObjectIdExhausted,
    GenerationOverflow,
    UnknownObject,
    StaleGeneration,
    UnchangedOwner,
    RegionHasObjects,
    /// Native stable object ID zero is reserved and cannot be attached.
    InvalidStableId,
    /// The native stable object ID is already attached to this atlas.
    DuplicateObject,
}

/// Canonical physical tile coordinate in the atlas layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkKey {
    pub x: u32,
    pub y: u32,
}

impl ChunkKey {
    pub const fn new(x: u32, y: u32) -> Self {
        Self { x, y }
    }
}

/// Canonical logical map cell coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellKey {
    pub x: u32,
    pub y: u32,
}

impl CellKey {
    pub const fn new(x: u32, y: u32) -> Self {
        Self { x, y }
    }
}

/// Globally allocated or attached native stable object identity. Transient
/// native slots and arbitrary numeric IDs are never used as this identity;
/// the native EntityStore stable_id may be attached directly through
/// [`OwnerAtlas::attach_native_object`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StableObjectId(pub u64);

/// Typed stable object identity plus its generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectKey {
    pub id: StableObjectId,
    pub generation: u32,
}

impl ObjectKey {
    pub const fn new(id: StableObjectId, generation: u32) -> Self {
        Self { id, generation }
    }

    pub const fn stable_id(self) -> StableObjectId {
        self.id
    }
}

/// Exactly one owner per authoritative object: one active region or the single
/// explicit global authority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ObjectOwner {
    Global,
    Region(RegionId),
}

/// Checked rectangular tile layout. The final column and row may be partial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileLayout {
    width: u32,
    height: u32,
    tile: u32,
    columns: u32,
    rows: u32,
    count: u32,
}

impl TileLayout {
    pub fn new(width: u32, height: u32, tile: u32) -> Result<Self, AtlasError> {
        if width == 0 || height == 0 || tile == 0 {
            return Err(AtlasError::InvalidLayout);
        }
        let columns = width.div_ceil(tile);
        let rows = height.div_ceil(tile);
        let count = columns.checked_mul(rows).ok_or(AtlasError::InvalidLayout)?;
        Ok(Self { width, height, tile, columns, rows, count })
    }

    pub fn width(self) -> u32 { self.width }
    pub fn height(self) -> u32 { self.height }
    pub fn tile_size(self) -> u32 { self.tile }
    pub fn columns(self) -> u32 { self.columns }
    pub fn rows(self) -> u32 { self.rows }
    pub fn chunk_count(self) -> u32 { self.count }

    pub fn contains_chunk(self, key: ChunkKey) -> bool {
        key.x < self.columns && key.y < self.rows
    }

    pub fn chunk_of_cell(self, cell: CellKey) -> Result<ChunkKey, AtlasError> {
        if cell.x >= self.width || cell.y >= self.height {
            return Err(AtlasError::InvalidCell);
        }
        Ok(ChunkKey::new(cell.x / self.tile, cell.y / self.tile))
    }

    pub fn chunk_origin(self, key: ChunkKey) -> Result<CellKey, AtlasError> {
        if !self.contains_chunk(key) {
            return Err(AtlasError::UnknownChunk);
        }
        let x = key.x.checked_mul(self.tile).ok_or(AtlasError::InvalidLayout)?;
        let y = key.y.checked_mul(self.tile).ok_or(AtlasError::InvalidLayout)?;
        Ok(CellKey::new(x, y))
    }

    /// Inclusive origin and exclusive end of one chunk, clamped to the map.
    pub fn chunk_bounds(self, key: ChunkKey) -> Result<(u32, u32, u32, u32), AtlasError> {
        let origin = self.chunk_origin(key)?;
        let end_x = origin.x.saturating_add(self.tile).min(self.width);
        let end_y = origin.y.saturating_add(self.tile).min(self.height);
        Ok((origin.x, origin.y, end_x, end_y))
    }

    /// Canonical row-major chunk iteration.
    pub fn chunks(self) -> impl Iterator<Item = ChunkKey> {
        let columns = self.columns;
        (0..self.count).map(move |index| ChunkKey::new(index % columns, index / columns))
    }

    pub fn chunk_cells(self, key: ChunkKey) -> Result<Vec<CellKey>, AtlasError> {
        let (x0, y0, x1, y1) = self.chunk_bounds(key)?;
        let mut cells = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                cells.push(CellKey::new(x, y));
            }
        }
        Ok(cells)
    }
}

/// Monotonic atlas versions. Layout and topology versions retire old layout
/// stamps; per-tile versions pin halo reads to the tile they observed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtlasVersions {
    topology: u64,
    layout: u64,
    object_directory: u64,
    tiles: BTreeMap<ChunkKey, u64>,
}

impl AtlasVersions {
    pub fn topology(&self) -> u64 { self.topology }
    pub fn layout(&self) -> u64 { self.layout }
    pub fn object_directory(&self) -> u64 { self.object_directory }
    pub fn tile(&self, key: ChunkKey) -> Option<u64> { self.tiles.get(&key).copied() }
}

/// Version/epoch capability for atlas topology transitions.
///
/// A fence captures only `(epoch, topology, layout)` when it is obtained. It
/// is NOT a proof that a native frame is quiescent, committed, or that workers
/// are stopped: the atlas stores no frame counter and never validates one.
/// The coordinator must enforce the completed-frame barrier before acquiring
/// this capability. The fence only rejects transitions once a newer epoch,
/// topology or layout version has been published.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionFence {
    epoch: OwnershipEpoch,
    topology: u64,
    layout: u64,
}

impl VersionFence {
    pub fn epoch(self) -> OwnershipEpoch { self.epoch }
    pub fn topology(self) -> u64 { self.topology }
    pub fn layout(self) -> u64 { self.layout }
}

/// Legacy compatibility name for [`VersionFence`]. It is not a quiescence
/// proof; its former `frame` label was never checked and is no longer stored.
pub type QuiescentFence = VersionFence;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OwnedObject {
    owner: ObjectOwner,
    generation: u32,
    version: u64,
}

fn bump(value: u64) -> Result<u64, AtlasError> {
    value.checked_add(1).ok_or(AtlasError::VersionOverflow)
}

fn validate_regions(
    regions: impl IntoIterator<Item = RegionId>,
) -> Result<BTreeSet<RegionId>, AtlasError> {
    let mut set = BTreeSet::new();
    for region in regions {
        if !set.insert(region) {
            return Err(AtlasError::DuplicateRegion);
        }
    }
    if set.is_empty() {
        return Err(AtlasError::NoRegions);
    }
    Ok(set)
}

fn collect_assignments(
    layout: TileLayout,
    regions: &BTreeSet<RegionId>,
    assignments: impl IntoIterator<Item = (ChunkKey, RegionId)>,
) -> Result<BTreeMap<ChunkKey, RegionId>, AtlasError> {
    let mut tiles = BTreeMap::new();
    for (chunk, region) in assignments {
        if !layout.contains_chunk(chunk) {
            return Err(AtlasError::UnknownChunk);
        }
        if !regions.contains(&region) {
            return Err(AtlasError::UnknownRegion);
        }
        if tiles.insert(chunk, region).is_some() {
            return Err(AtlasError::DuplicateTile);
        }
    }
    if tiles.len() != layout.chunk_count() as usize {
        return Err(AtlasError::MissingTile);
    }
    Ok(tiles)
}

/// Immutable-style ownership directory for one epoch. Every layout chunk maps
/// to exactly one active region; every object maps to exactly one region or
/// the explicit global owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerAtlas {
    epoch: OwnershipEpoch,
    layout: TileLayout,
    regions: BTreeSet<RegionId>,
    tile_owner: BTreeMap<ChunkKey, RegionId>,
    object_owners: BTreeMap<StableObjectId, OwnedObject>,
    versions: AtlasVersions,
    next_object_id: Option<u64>,
}

impl OwnerAtlas {
    pub fn new(
        epoch: OwnershipEpoch,
        layout: TileLayout,
        regions: impl IntoIterator<Item = RegionId>,
        assignments: impl IntoIterator<Item = (ChunkKey, RegionId)>,
    ) -> Result<Self, AtlasError> {
        if epoch.0 == 0 {
            return Err(AtlasError::InvalidEpoch);
        }
        let regions = validate_regions(regions)?;
        let tile_owner = collect_assignments(layout, &regions, assignments)?;
        let mut tiles = BTreeMap::new();
        for chunk in layout.chunks() {
            tiles.insert(chunk, 1);
        }
        let versions = AtlasVersions {
            topology: 1,
            layout: 1,
            object_directory: 1,
            tiles,
        };
        Ok(Self {
            epoch,
            layout,
            regions,
            tile_owner,
            object_owners: BTreeMap::new(),
            versions,
            next_object_id: Some(1),
        })
    }

    pub fn epoch(&self) -> OwnershipEpoch { self.epoch }
    pub fn layout(&self) -> TileLayout { self.layout }
    pub fn versions(&self) -> &AtlasVersions { &self.versions }
    pub fn contains_region(&self, region: RegionId) -> bool { self.regions.contains(&region) }
    pub fn region_count(&self) -> usize { self.regions.len() }
    pub fn regions(&self) -> impl Iterator<Item = RegionId> + '_ { self.regions.iter().copied() }
    pub fn tile_count(&self) -> usize { self.tile_owner.len() }
    pub fn object_count(&self) -> usize { self.object_owners.len() }

    pub fn region_of_chunk(&self, chunk: ChunkKey) -> Option<RegionId> {
        self.tile_owner.get(&chunk).copied()
    }

    pub fn tile_version(&self, chunk: ChunkKey) -> Option<u64> {
        self.versions.tile(chunk)
    }

    pub fn owner_of_cell(&self, cell: CellKey) -> Result<RegionId, AtlasError> {
        let chunk = self.layout.chunk_of_cell(cell)?;
        self.tile_owner.get(&chunk).copied().ok_or(AtlasError::MissingTile)
    }

    pub fn resolve_object(&self, key: ObjectKey) -> Result<ObjectOwner, AtlasError> {
        if key.generation == 0 {
            return Err(AtlasError::StaleGeneration);
        }
        let object = self.object_owners.get(&key.id).ok_or(AtlasError::UnknownObject)?;
        if object.generation != key.generation {
            return Err(AtlasError::StaleGeneration);
        }
        Ok(object.owner)
    }

    pub fn object_owner(&self, key: ObjectKey) -> Option<ObjectOwner> {
        self.resolve_object(key).ok()
    }

    pub fn object_version(&self, key: ObjectKey) -> Option<u64> {
        let object = self.object_owners.get(&key.id)?;
        (object.generation == key.generation).then_some(object.version)
    }

    /// Current typed generation key for an attached native stable object ID.
    pub fn object_key(&self, id: StableObjectId) -> Option<ObjectKey> {
        self.object_owners.get(&id).map(|object| ObjectKey::new(id, object.generation))
    }

    /// Attach an existing native stable object ID (for example the stable_id
    /// of a native EntityStore row) without allocating a second identity.
    /// Zero is reserved; duplicates and invalid owners are refused before any
    /// version changes. Subsequent `spawn_object` allocations skip attached IDs.
    pub fn attach_native_object(
        &mut self,
        fence: VersionFence,
        stable_id: StableObjectId,
        owner: ObjectOwner,
    ) -> Result<ObjectKey, AtlasError> {
        self.check_fence(fence)?;
        self.check_object_owner(owner)?;
        if stable_id.0 == 0 {
            return Err(AtlasError::InvalidStableId);
        }
        if self.object_owners.contains_key(&stable_id) {
            return Err(AtlasError::DuplicateObject);
        }
        let topology = bump(self.versions.topology)?;
        let object_directory = bump(self.versions.object_directory)?;
        self.object_owners.insert(stable_id, OwnedObject { owner, generation: 1, version: 1 });
        self.versions.topology = topology;
        self.versions.object_directory = object_directory;
        Ok(ObjectKey::new(stable_id, 1))
    }

    /// Capture the current `(epoch, topology, layout)` version capability.
    ///
    /// This performs no frame-quiescence check. The coordinator must call it
    /// only at its own completed-frame boundary; the returned value proves
    /// only which atlas versions the caller observed.
    pub fn version_fence(&self) -> VersionFence {
        VersionFence {
            epoch: self.epoch,
            topology: self.versions.topology,
            layout: self.versions.layout,
        }
    }

    /// Legacy wrapper retained for source compatibility. `_frame` is ignored,
    /// stored nowhere and validated by nothing; this is not a frame-quiescence
    /// check. Prefer [`OwnerAtlas::version_fence`].
    pub fn quiescent_fence(&self, _frame: u64) -> VersionFence {
        self.version_fence()
    }

    fn check_fence(&self, fence: VersionFence) -> Result<(), AtlasError> {
        if fence.epoch != self.epoch
            || fence.topology != self.versions.topology
            || fence.layout != self.versions.layout
        {
            return Err(AtlasError::StaleFence);
        }
        Ok(())
    }

    fn check_object_owner(&self, owner: ObjectOwner) -> Result<(), AtlasError> {
        match owner {
            ObjectOwner::Global => Ok(()),
            ObjectOwner::Region(region) if self.regions.contains(&region) => Ok(()),
            ObjectOwner::Region(_) => Err(AtlasError::UnknownRegion),
        }
    }

    /// Allocate one stable object in the active directory. The new object gets
    /// generation 1 and a fresh never-reused stable ID.
    pub fn spawn_object(
        &mut self,
        fence: VersionFence,
        owner: ObjectOwner,
    ) -> Result<ObjectKey, AtlasError> {
        self.check_fence(fence)?;
        self.check_object_owner(owner)?;
        let mut raw_id = self.next_object_id.ok_or(AtlasError::ObjectIdExhausted)?;
        loop {
            let id = StableObjectId(raw_id);
            if !self.object_owners.contains_key(&id) {
                let next_object_id = raw_id.checked_add(1);
                let topology = bump(self.versions.topology)?;
                let object_directory = bump(self.versions.object_directory)?;
                self.next_object_id = next_object_id;
                self.object_owners.insert(id, OwnedObject { owner, generation: 1, version: 1 });
                self.versions.topology = topology;
                self.versions.object_directory = object_directory;
                return Ok(ObjectKey::new(id, 1));
            }
            raw_id = raw_id.checked_add(1).ok_or(AtlasError::ObjectIdExhausted)?;
        }
    }

    pub fn remove_object(&mut self, fence: VersionFence, key: ObjectKey) -> Result<(), AtlasError> {
        self.check_fence(fence)?;
        let object = *self.object_owners.get(&key.id).ok_or(AtlasError::UnknownObject)?;
        if object.generation != key.generation {
            return Err(AtlasError::StaleGeneration);
        }
        let topology = bump(self.versions.topology)?;
        let object_directory = bump(self.versions.object_directory)?;
        self.object_owners.remove(&key.id);
        self.versions.topology = topology;
        self.versions.object_directory = object_directory;
        Ok(())
    }

    /// Move one object to another active region or to the global owner. The
    /// old key becomes stale because the generation increments.
    pub fn transition_object(
        &mut self,
        fence: VersionFence,
        key: ObjectKey,
        new_owner: ObjectOwner,
    ) -> Result<ObjectKey, AtlasError> {
        self.check_fence(fence)?;
        self.check_object_owner(new_owner)?;
        let object = *self.object_owners.get(&key.id).ok_or(AtlasError::UnknownObject)?;
        if object.generation != key.generation {
            return Err(AtlasError::StaleGeneration);
        }
        if object.owner == new_owner {
            return Err(AtlasError::UnchangedOwner);
        }
        let generation = object.generation.checked_add(1).ok_or(AtlasError::GenerationOverflow)?;
        let version = bump(object.version)?;
        let topology = bump(self.versions.topology)?;
        let object_directory = bump(self.versions.object_directory)?;
        self.object_owners.insert(
            key.id,
            OwnedObject { owner: new_owner, generation, version },
        );
        self.versions.topology = topology;
        self.versions.object_directory = object_directory;
        Ok(ObjectKey::new(key.id, generation))
    }

    /// Replace the active region set and full tile assignment at a completed-
    /// frame boundary enforced by the coordinator. The fence validates only
    /// epoch/topology/layout versions, never frame quiescence. The epoch
    /// increments with checked arithmetic; stale or partial assignments are
    /// rejected before anything changes.
    pub fn republish_tiles(
        &mut self,
        fence: VersionFence,
        regions: impl IntoIterator<Item = RegionId>,
        assignments: impl IntoIterator<Item = (ChunkKey, RegionId)>,
    ) -> Result<OwnershipEpoch, AtlasError> {
        self.check_fence(fence)?;
        let regions = validate_regions(regions)?;
        let new_tile_owner = collect_assignments(self.layout, &regions, assignments)?;
        for object in self.object_owners.values() {
            if let ObjectOwner::Region(region) = object.owner {
                if !regions.contains(&region) {
                    return Err(AtlasError::RegionHasObjects);
                }
            }
        }
        let next_epoch = self.epoch.0.checked_add(1).ok_or(AtlasError::EpochOverflow)?;
        let topology = bump(self.versions.topology)?;
        let layout = bump(self.versions.layout)?;
        let mut tile_updates = Vec::new();
        for chunk in self.layout.chunks() {
            let old_owner = self.tile_owner.get(&chunk).copied();
            let new_owner = new_tile_owner.get(&chunk).copied();
            if old_owner != new_owner {
                let old_version = self
                    .versions
                    .tiles
                    .get(&chunk)
                    .copied()
                    .ok_or(AtlasError::MissingTile)?;
                tile_updates.push((chunk, bump(old_version)?));
            }
        }
        self.epoch = OwnershipEpoch(next_epoch);
        self.regions = regions;
        self.tile_owner = new_tile_owner;
        self.versions.topology = topology;
        self.versions.layout = layout;
        for (chunk, version) in tile_updates {
            self.versions.tiles.insert(chunk, version);
        }
        Ok(self.epoch)
    }

    /// Retire layout stamps after compaction or another local storage rebuild.
    /// The fence checks only version/epoch identity, not frame quiescence. The
    /// ownership epoch and tile owners stay unchanged.
    pub fn retire_layout(&mut self, fence: VersionFence) -> Result<u64, AtlasError> {
        self.check_fence(fence)?;
        let topology = bump(self.versions.topology)?;
        let layout = bump(self.versions.layout)?;
        self.versions.topology = topology;
        self.versions.layout = layout;
        Ok(layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial_atlas_single_region_and_partial_tiles() {
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        let r2 = RegionId(2);
        let layout = TileLayout::new(19, 13, 8).unwrap();
        assert_eq!((layout.width(), layout.height(), layout.tile_size()), (19, 13, 8));
        assert_eq!((layout.columns(), layout.rows(), layout.chunk_count()), (3, 2, 6));
        assert_eq!(layout.chunks().count(), 6);
        assert_eq!(layout.chunk_bounds(ChunkKey::new(2, 1)), Ok((16, 8, 19, 13)));
        assert_eq!(layout.chunk_cells(ChunkKey::new(2, 1)).unwrap().len(), 3 * 5);
        assert_eq!(layout.chunk_of_cell(CellKey::new(18, 12)), Ok(ChunkKey::new(2, 1)));
        assert_eq!(layout.chunk_of_cell(CellKey::new(19, 12)), Err(AtlasError::InvalidCell));
        let chunks: Vec<ChunkKey> = layout.chunks().collect();
        let assignments: Vec<(ChunkKey, RegionId)> = chunks.iter().map(|&c| (c, r0)).collect();
        // A whole-world merge leaves exactly one active region, which is legal.
        let merged = OwnerAtlas::new(OwnershipEpoch(1), layout, [r0], assignments.clone()).unwrap();
        assert_eq!(merged.region_count(), 1);
        assert_eq!(merged.tile_count(), 6);
        assert_eq!(merged.region_of_chunk(ChunkKey::new(2, 1)), Some(r0));
        assert_eq!(merged.owner_of_cell(CellKey::new(18, 12)), Ok(r0));
        // Extra active regions are legal even when they own zero tiles or work.
        let sparse = OwnerAtlas::new(OwnershipEpoch(2), layout, [r0, r1, r2], assignments.clone()).unwrap();
        assert_eq!(sparse.region_count(), 3);
        assert!(sparse.contains_region(r2));
        assert_eq!(sparse.tile_count(), 6);
        // Duplicate, missing, out-of-range and inactive assignments all fail closed.
        let mut duplicate = assignments.clone();
        duplicate.push((ChunkKey::new(0, 0), r0));
        assert_eq!(
            OwnerAtlas::new(OwnershipEpoch(3), layout, [r0], duplicate).err(),
            Some(AtlasError::DuplicateTile)
        );
        let mut missing = assignments.clone();
        missing.pop();
        assert_eq!(
            OwnerAtlas::new(OwnershipEpoch(3), layout, [r0], missing).err(),
            Some(AtlasError::MissingTile)
        );
        let mut unknown_chunk = assignments.clone();
        unknown_chunk.push((ChunkKey::new(3, 0), r0));
        assert_eq!(
            OwnerAtlas::new(OwnershipEpoch(3), layout, [r0], unknown_chunk).err(),
            Some(AtlasError::UnknownChunk)
        );
        let mut unknown_region = assignments.clone();
        unknown_region[0].1 = r1;
        assert_eq!(
            OwnerAtlas::new(OwnershipEpoch(3), layout, [r0], unknown_region).err(),
            Some(AtlasError::UnknownRegion)
        );
        assert_eq!(
            OwnerAtlas::new(OwnershipEpoch(0), layout, [r0], assignments.clone()).err(),
            Some(AtlasError::InvalidEpoch)
        );
        assert_eq!(
            OwnerAtlas::new(OwnershipEpoch(3), layout, [r0, r0], assignments.clone()).err(),
            Some(AtlasError::DuplicateRegion)
        );
        assert_eq!(
            OwnerAtlas::new(OwnershipEpoch(3), layout, Vec::<RegionId>::new(), assignments.clone()).err(),
            Some(AtlasError::NoRegions)
        );
        let retired = {
            let mut atlas = merged.clone();
            let old_layout = atlas.versions().layout();
            let old_topology = atlas.versions().topology();
            let fence = atlas.version_fence();
            assert_eq!(atlas.retire_layout(fence), Ok(old_layout + 1));
            assert_eq!(atlas.versions().layout(), old_layout + 1);
            assert_eq!(atlas.versions().topology(), old_topology + 1);
            assert_eq!(atlas.retire_layout(fence), Err(AtlasError::StaleFence));
            atlas
        };
        assert_eq!(retired.region_of_chunk(ChunkKey::new(0, 0)), Some(r0));
    }

    #[test]
    fn spatial_atlas_object_generations_and_epoch_overflow() {
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        let layout = TileLayout::new(19, 13, 8).unwrap();
        let chunks: Vec<ChunkKey> = layout.chunks().collect();
        let mut assignments: Vec<(ChunkKey, RegionId)> =
            chunks.iter().map(|&c| (c, r0)).collect();
        assignments[5].1 = r1;
        let mut atlas = OwnerAtlas::new(OwnershipEpoch(7), layout, [r0, r1], assignments).unwrap();
        let fence = atlas.version_fence();
        let a = atlas.spawn_object(fence, ObjectOwner::Region(r0)).unwrap();
        assert_eq!(a, ObjectKey::new(StableObjectId(1), 1));
        let fence = atlas.version_fence();
        let g = atlas.spawn_object(fence, ObjectOwner::Global).unwrap();
        assert_ne!(a.stable_id(), g.stable_id());
        assert_eq!(atlas.resolve_object(a), Ok(ObjectOwner::Region(r0)));
        assert_eq!(atlas.resolve_object(g), Ok(ObjectOwner::Global));
        let old_fence = atlas.version_fence();
        let moved = atlas.transition_object(old_fence, a, ObjectOwner::Region(r1)).unwrap();
        assert_eq!(moved, ObjectKey::new(a.id, 2));
        assert_eq!(atlas.resolve_object(a), Err(AtlasError::StaleGeneration));
        assert_eq!(atlas.resolve_object(moved), Ok(ObjectOwner::Region(r1)));
        assert_eq!(
            atlas.transition_object(old_fence, moved, ObjectOwner::Global),
            Err(AtlasError::StaleFence)
        );
        let all_r0: Vec<(ChunkKey, RegionId)> = chunks.iter().map(|&c| (c, r0)).collect();
        let guard_fence = atlas.version_fence();
        let before = atlas.clone();
        assert_eq!(
            atlas.republish_tiles(guard_fence, [r0], all_r0.clone()),
            Err(AtlasError::RegionHasObjects)
        );
        assert_eq!(atlas, before);
        let fresh = atlas.version_fence();
        assert_eq!(
            atlas.transition_object(fresh, moved, ObjectOwner::Region(r1)),
            Err(AtlasError::UnchangedOwner)
        );
        let fresh = atlas.version_fence();
        assert_eq!(
            atlas.remove_object(fresh, a),
            Err(AtlasError::StaleGeneration)
        );
        let fresh = atlas.version_fence();
        atlas.remove_object(fresh, moved).unwrap();
        assert_eq!(atlas.resolve_object(moved), Err(AtlasError::UnknownObject));
        let fresh = atlas.version_fence();
        let respawned = atlas.spawn_object(fresh, ObjectOwner::Region(r0)).unwrap();
        assert_eq!(respawned.stable_id(), StableObjectId(3));
        assert_eq!(respawned.generation, 1);
        // Republishing tiles needs a full fresh assignment and a new epoch.
        let fresh = atlas.version_fence();
        let old_epoch = atlas.epoch();
        let old_layout = atlas.versions().layout();
        let last_tile = ChunkKey::new(2, 1);
        let old_tile_version = atlas.tile_version(last_tile).unwrap();
        assert_eq!(
            atlas.republish_tiles(fresh, [r0], all_r0),
            Ok(OwnershipEpoch(old_epoch.0 + 1))
        );
        assert_eq!(atlas.epoch(), OwnershipEpoch(old_epoch.0 + 1));
        assert_eq!(atlas.versions().layout(), old_layout + 1);
        assert_eq!(atlas.tile_version(last_tile), Some(old_tile_version + 1));
        assert_eq!(atlas.region_of_chunk(last_tile), Some(r0));
        assert_eq!(atlas.region_count(), 1);
    }

    #[test]
    fn spatial_atlas_rejects_epoch_overflow_without_mutation() {
        let r0 = RegionId(0);
        let layout = TileLayout::new(8, 8, 8).unwrap();
        let assignments = [(ChunkKey::new(0, 0), r0)];
        let mut atlas = OwnerAtlas::new(
            OwnershipEpoch(u64::MAX),
            layout,
            [r0],
            assignments,
        )
        .unwrap();
        let before = atlas.clone();
        let fence = atlas.version_fence();
        assert_eq!(
            atlas.republish_tiles(fence, [r0], assignments),
            Err(AtlasError::EpochOverflow)
        );
        assert_eq!(atlas, before);
    }

    #[test]
    fn spatial_atlas_attaches_native_stable_ids_and_transitions_generations() {
        let r0 = RegionId(0);
        let r1 = RegionId(1);
        let layout = TileLayout::new(16, 16, 8).unwrap();
        let assignments: Vec<(ChunkKey, RegionId)> = layout
            .chunks()
            .map(|chunk| (chunk, if chunk == ChunkKey::new(1, 0) { r1 } else { r0 }))
            .collect();
        let mut atlas = OwnerAtlas::new(OwnershipEpoch(3), layout, [r0, r1], assignments).unwrap();
        let fence = atlas.version_fence();
        let native_a = atlas
            .attach_native_object(fence, StableObjectId(18), ObjectOwner::Region(r0))
            .unwrap();
        assert_eq!(native_a, ObjectKey::new(StableObjectId(18), 1));
        let fence = atlas.version_fence();
        let native_b = atlas
            .attach_native_object(fence, StableObjectId(33), ObjectOwner::Region(r1))
            .unwrap();
        assert_eq!(atlas.object_key(StableObjectId(18)), Some(native_a));
        assert_eq!(atlas.resolve_object(native_a), Ok(ObjectOwner::Region(r0)));
        assert_eq!(atlas.resolve_object(native_b), Ok(ObjectOwner::Region(r1)));
        // Duplicate, reserved zero and unknown owner are refused without mutation.
        let before = atlas.clone();
        let fence = atlas.version_fence();
        assert_eq!(
            atlas.attach_native_object(fence, StableObjectId(18), ObjectOwner::Region(r0)),
            Err(AtlasError::DuplicateObject)
        );
        assert_eq!(
            atlas.attach_native_object(fence, StableObjectId(0), ObjectOwner::Region(r0)),
            Err(AtlasError::InvalidStableId)
        );
        assert_eq!(
            atlas.attach_native_object(fence, StableObjectId(7), ObjectOwner::Region(RegionId(9))),
            Err(AtlasError::UnknownRegion)
        );
        assert_eq!(atlas, before);
        // A native owner transition advances the atlas generation only; the
        // native stable ID is preserved and the old key is stale.
        let fence = atlas.version_fence();
        let moved = atlas
            .transition_object(fence, native_a, ObjectOwner::Region(r1))
            .unwrap();
        assert_eq!(moved, ObjectKey::new(StableObjectId(18), 2));
        assert_eq!(atlas.resolve_object(native_a), Err(AtlasError::StaleGeneration));
        assert_eq!(atlas.resolve_object(moved), Ok(ObjectOwner::Region(r1)));
        // Fresh allocation skips an attached native ID so no second identity collides.
        let fence = atlas.version_fence();
        atlas
            .attach_native_object(fence, StableObjectId(1), ObjectOwner::Region(r0))
            .unwrap();
        let fence = atlas.version_fence();
        let allocated = atlas.spawn_object(fence, ObjectOwner::Region(r0)).unwrap();
        assert_eq!(allocated, ObjectKey::new(StableObjectId(2), 1));
        assert_eq!(atlas.object_key(StableObjectId(1)), Some(ObjectKey::new(StableObjectId(1), 1)));
    }
}