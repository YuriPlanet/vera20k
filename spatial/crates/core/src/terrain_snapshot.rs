//! Engine-independent terrain snapshot identity contract.
//!
//! A spatial terrain snapshot is only meaningful for the map, rules, session
//! and schema that produced it, and its cells must fill the exact rectangular
//! regional storage shape. This module validates those facts without depending
//! on native terrain types or rules. It does not replace the native
//! `ReplayCells` wire format, which intentionally stays cell-length only.

use std::fmt;

/// Smallest tile side accepted by the regional terrain layout.
pub const MIN_TILE: u16 = 8;
/// Largest tile side accepted by the regional terrain layout.
pub const MAX_TILE: u16 = 512;

/// Validated rectangular terrain shape with a real regional tile size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerrainShape {
    width: u16,
    height: u16,
    tile: u16,
}

/// Why a raw width/height/tile triple is not a real terrain shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerrainShapeError {
    ZeroWidth,
    ZeroHeight,
    InvalidTile(u16),
    CellCountOverflow,
}

impl TerrainShape {
    /// Validate a nonzero width and height and a tile side in `8..=512`.
    pub fn new(width: u16, height: u16, tile: u16) -> Result<Self, TerrainShapeError> {
        if width == 0 {
            return Err(TerrainShapeError::ZeroWidth);
        }
        if height == 0 {
            return Err(TerrainShapeError::ZeroHeight);
        }
        if !(MIN_TILE..=MAX_TILE).contains(&tile) {
            return Err(TerrainShapeError::InvalidTile(tile));
        }
        usize::from(width)
            .checked_mul(usize::from(height))
            .ok_or(TerrainShapeError::CellCountOverflow)?;
        Ok(Self { width, height, tile })
    }

    pub fn width(self) -> u16 {
        self.width
    }

    pub fn height(self) -> u16 {
        self.height
    }

    pub fn tile(self) -> u16 {
        self.tile
    }

    /// Number of row-major cells required by this shape.
    pub fn cell_count(self) -> usize {
        usize::from(self.width) * usize::from(self.height)
    }

    pub fn tile_columns(self) -> u16 {
        let whole = self.width / self.tile;
        if self.width % self.tile == 0 {
            whole
        } else {
            whole + 1
        }
    }

    pub fn tile_rows(self) -> u16 {
        let whole = self.height / self.tile;
        if self.height % self.tile == 0 {
            whole
        } else {
            whole + 1
        }
    }

    pub fn tile_count(self) -> usize {
        usize::from(self.tile_columns()) * usize::from(self.tile_rows())
    }

    pub fn index(self, rx: u16, ry: u16) -> Option<usize> {
        (rx < self.width && ry < self.height)
            .then(|| usize::from(ry) * usize::from(self.width) + usize::from(rx))
    }

    pub fn contains(self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry).is_some()
    }
}

impl fmt::Display for TerrainShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroWidth => f.write_str("terrain width must be nonzero"),
            Self::ZeroHeight => f.write_str("terrain height must be nonzero"),
            Self::InvalidTile(tile) => write!(f, "terrain tile {tile} is outside 8..=512"),
            Self::CellCountOverflow => f.write_str("terrain cell count overflowed"),
        }
    }
}

impl std::error::Error for TerrainShapeError {}

/// Identity of the world a terrain snapshot belongs to.
///
/// Every component is required; all-zero digests/IDs are rejected rather than
/// treated as a wildcard or a default world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldIdentity {
    map_source_sha256: [u8; 32],
    rules_hash: u64,
    session_id: u64,
    schema: u32,
}

/// Why a raw world identity cannot identify a real world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorldIdentityError {
    MissingMapSource,
    MissingRulesHash,
    MissingSession,
    MissingSchema,
}

impl WorldIdentity {
    pub fn new(
        map_source_sha256: [u8; 32],
        rules_hash: u64,
        session_id: u64,
        schema: u32,
    ) -> Result<Self, WorldIdentityError> {
        if map_source_sha256 == [0; 32] {
            return Err(WorldIdentityError::MissingMapSource);
        }
        if rules_hash == 0 {
            return Err(WorldIdentityError::MissingRulesHash);
        }
        if session_id == 0 {
            return Err(WorldIdentityError::MissingSession);
        }
        if schema == 0 {
            return Err(WorldIdentityError::MissingSchema);
        }
        Ok(Self {
            map_source_sha256,
            rules_hash,
            session_id,
            schema,
        })
    }

    pub fn map_source_sha256(&self) -> [u8; 32] {
        self.map_source_sha256
    }

    pub fn rules_hash(&self) -> u64 {
        self.rules_hash
    }

    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    pub fn schema(&self) -> u32 {
        self.schema
    }
}

impl fmt::Display for WorldIdentityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingMapSource => f.write_str("world identity is missing the map source SHA-256"),
            Self::MissingRulesHash => f.write_str("world identity is missing the rules hash"),
            Self::MissingSession => f.write_str("world identity is missing the session ID"),
            Self::MissingSchema => f.write_str("world identity is missing the schema version"),
        }
    }
}

impl std::error::Error for WorldIdentityError {}

/// Explicit rejection reasons for constructing or restoring a terrain snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotError {
    Shape(TerrainShapeError),
    World(WorldIdentityError),
    CellCountMismatch { expected: usize, actual: usize },
    ShapeMismatch { expected: TerrainShape, actual: TerrainShape },
    WorldIdentityMismatch { expected: WorldIdentity, actual: WorldIdentity },
}

impl From<TerrainShapeError> for SnapshotError {
    fn from(error: TerrainShapeError) -> Self {
        Self::Shape(error)
    }
}

impl From<WorldIdentityError> for SnapshotError {
    fn from(error: WorldIdentityError) -> Self {
        Self::World(error)
    }
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape(error) => write!(f, "invalid terrain shape: {error}"),
            Self::World(error) => write!(f, "invalid world identity: {error}"),
            Self::CellCountMismatch { expected, actual } => {
                write!(f, "terrain cell count mismatch: expected {expected}, got {actual}")
            }
            Self::ShapeMismatch { expected, actual } => write!(
                f,
                "terrain shape mismatch: expected {}x{} tile {}, got {}x{} tile {}",
                expected.width, expected.height, expected.tile, actual.width, actual.height, actual.tile
            ),
            Self::WorldIdentityMismatch { .. } => {
                f.write_str("terrain world identity does not match the expected world")
            }
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Engine-independent terrain snapshot bound to its exact shape and world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpatialTerrainSnapshot<T> {
    shape: TerrainShape,
    world: WorldIdentity,
    cells: Vec<T>,
}

impl<T> SpatialTerrainSnapshot<T> {
    /// Construct a snapshot only when `cells` fills `shape` exactly.
    pub fn new(
        shape: TerrainShape,
        world: WorldIdentity,
        cells: Vec<T>,
    ) -> Result<Self, SnapshotError> {
        let expected = shape.cell_count();
        if cells.len() != expected {
            return Err(SnapshotError::CellCountMismatch {
                expected,
                actual: cells.len(),
            });
        }
        Ok(Self {
            shape,
            world,
            cells,
        })
    }

    /// Validate raw dimensions/tile before accepting the cell vector.
    pub fn from_raw(
        width: u16,
        height: u16,
        tile: u16,
        world: WorldIdentity,
        cells: Vec<T>,
    ) -> Result<Self, SnapshotError> {
        let shape = TerrainShape::new(width, height, tile)?;
        Self::new(shape, world, cells)
    }

    pub fn shape(&self) -> TerrainShape {
        self.shape
    }

    pub fn world(&self) -> &WorldIdentity {
        &self.world
    }

    pub fn cells(&self) -> &[T] {
        &self.cells
    }

    pub fn cells_mut(&mut self) -> &mut [T] {
        &mut self.cells
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn into_cells(self) -> Vec<T> {
        self.cells
    }

    /// Refuse a snapshot whose shape or world differs from the expected one.
    pub fn validate_against(
        &self,
        expected_shape: TerrainShape,
        expected_world: &WorldIdentity,
    ) -> Result<(), SnapshotError> {
        let expected_cells = self.shape.cell_count();
        if self.cells.len() != expected_cells {
            return Err(SnapshotError::CellCountMismatch {
                expected: expected_cells,
                actual: self.cells.len(),
            });
        }
        if self.shape != expected_shape {
            return Err(SnapshotError::ShapeMismatch {
                expected: expected_shape,
                actual: self.shape,
            });
        }
        if self.world != *expected_world {
            return Err(SnapshotError::WorldIdentityMismatch {
                expected: *expected_world,
                actual: self.world,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_world(marker: u8) -> WorldIdentity {
        WorldIdentity::new([marker; 32], 0x0102_0304_0506_0708, 41, 1)
            .expect("valid world identity")
    }

    #[test]
    fn spatial_terrain_snapshot_requires_real_shape_and_world_identity() {
        let shape = TerrainShape::new(19, 13, 8).expect("19x13 tile8 shape");
        assert_eq!((shape.width(), shape.height(), shape.tile()), (19, 13, 8));
        assert_eq!(shape.cell_count(), 247);
        assert_eq!(
            (shape.tile_columns(), shape.tile_rows(), shape.tile_count()),
            (3, 2, 6)
        );
        assert_eq!(shape.index(18, 12), Some(246));
        assert_eq!(shape.index(19, 0), None);
        assert_eq!(shape.index(0, 13), None);
        assert!(shape.contains(0, 0));
        assert!(shape.contains(18, 12));
        assert!(!shape.contains(19, 12));
        assert!(!shape.contains(18, 13));

        let world = valid_world(0x5a);
        assert_eq!(world.map_source_sha256(), [0x5a; 32]);
        assert_eq!(world.rules_hash(), 0x0102_0304_0506_0708);
        assert_eq!(world.session_id(), 41);
        assert_eq!(world.schema(), 1);

        let cells: Vec<u16> = (0..shape.cell_count())
            .map(|index| (index % 251) as u16)
            .collect();
        let mut snapshot = SpatialTerrainSnapshot::new(shape, world, cells.clone())
            .expect("matching rectangular snapshot");
        assert_eq!(snapshot.shape(), shape);
        assert_eq!(snapshot.world(), &world);
        assert_eq!(snapshot.len(), 247);
        assert_eq!(snapshot.cells(), cells.as_slice());
        snapshot.cells_mut()[246] = 900;
        assert_eq!(snapshot.cells()[246], 900);
        let mut expected_cells = cells;
        expected_cells[246] = 900;
        assert_eq!(snapshot.clone().into_cells(), expected_cells);
        assert_eq!(snapshot.validate_against(shape, &world), Ok(()));
    }

    #[test]
    fn spatial_terrain_snapshot_rejects_invalid_shape_and_wrong_cell_count() {
        assert_eq!(
            TerrainShape::new(0, 13, 8),
            Err(TerrainShapeError::ZeroWidth)
        );
        assert_eq!(
            TerrainShape::new(19, 0, 8),
            Err(TerrainShapeError::ZeroHeight)
        );
        assert_eq!(
            TerrainShape::new(19, 13, 0),
            Err(TerrainShapeError::InvalidTile(0))
        );
        assert_eq!(
            TerrainShape::new(19, 13, 7),
            Err(TerrainShapeError::InvalidTile(7))
        );
        assert_eq!(
            TerrainShape::new(19, 13, 513),
            Err(TerrainShapeError::InvalidTile(513))
        );

        let shape = TerrainShape::new(19, 13, 8).expect("valid shape");
        let world = valid_world(0x11);
        let short = SpatialTerrainSnapshot::new(shape, world, vec![0u8; 246]);
        assert_eq!(
            short,
            Err(SnapshotError::CellCountMismatch {
                expected: 247,
                actual: 246,
            })
        );
        let long = SpatialTerrainSnapshot::new(shape, world, vec![0u8; 248]);
        assert_eq!(
            long,
            Err(SnapshotError::CellCountMismatch {
                expected: 247,
                actual: 248,
            })
        );
        let invalid = SpatialTerrainSnapshot::from_raw(19, 13, 7, world, vec![0u8; 247]);
        assert_eq!(
            invalid,
            Err(SnapshotError::Shape(TerrainShapeError::InvalidTile(7)))
        );
        let zero = SpatialTerrainSnapshot::from_raw(0, 13, 8, world, Vec::<u8>::new());
        assert_eq!(
            zero,
            Err(SnapshotError::Shape(TerrainShapeError::ZeroWidth))
        );
        let mismatch = SpatialTerrainSnapshot::from_raw(19, 12, 8, world, vec![0u8; 247]);
        assert_eq!(
            mismatch,
            Err(SnapshotError::CellCountMismatch {
                expected: 228,
                actual: 247,
            })
        );
    }

    #[test]
    fn spatial_terrain_snapshot_rejects_missing_or_foreign_world_identity() {
        assert_eq!(
            WorldIdentity::new([0; 32], 1, 1, 1),
            Err(WorldIdentityError::MissingMapSource)
        );
        assert_eq!(
            WorldIdentity::new([0x33; 32], 0, 1, 1),
            Err(WorldIdentityError::MissingRulesHash)
        );
        assert_eq!(
            WorldIdentity::new([0x33; 32], 1, 0, 1),
            Err(WorldIdentityError::MissingSession)
        );
        assert_eq!(
            WorldIdentity::new([0x33; 32], 1, 1, 0),
            Err(WorldIdentityError::MissingSchema)
        );

        let identity = valid_world(0x44);
        assert_ne!(valid_world(0x45), identity);
        assert_ne!(
            WorldIdentity::new([0x44; 32], 2, 41, 1).unwrap(),
            identity
        );
        assert_ne!(
            WorldIdentity::new([0x44; 32], identity.rules_hash(), 42, 1).unwrap(),
            identity
        );
        assert_ne!(
            WorldIdentity::new(
                [0x44; 32],
                identity.rules_hash(),
                identity.session_id(),
                2
            )
            .unwrap(),
            identity
        );

        let shape = TerrainShape::new(19, 13, 8).unwrap();
        let snapshot = SpatialTerrainSnapshot::new(shape, identity, vec![0u8; 247]).unwrap();
        assert_eq!(snapshot.validate_against(shape, &identity), Ok(()));
        let foreign = valid_world(0x45);
        assert_eq!(
            snapshot.validate_against(shape, &foreign),
            Err(SnapshotError::WorldIdentityMismatch {
                expected: foreign,
                actual: identity,
            })
        );
    }

    #[test]
    fn spatial_terrain_snapshot_rejects_shape_mismatch() {
        let shape = TerrainShape::new(19, 13, 8).unwrap();
        let world = valid_world(0x77);
        let snapshot = SpatialTerrainSnapshot::new(shape, world, vec![0u8; 247]).unwrap();
        let wrong_dims = TerrainShape::new(19, 12, 8).unwrap();
        assert_eq!(
            snapshot.validate_against(wrong_dims, &world),
            Err(SnapshotError::ShapeMismatch {
                expected: wrong_dims,
                actual: shape,
            })
        );
        let same_count_wrong_dims = TerrainShape::new(13, 19, 8).unwrap();
        assert_eq!(same_count_wrong_dims.cell_count(), shape.cell_count());
        assert_eq!(
            snapshot.validate_against(same_count_wrong_dims, &world),
            Err(SnapshotError::ShapeMismatch {
                expected: same_count_wrong_dims,
                actual: shape,
            })
        );
        let wrong_tile = TerrainShape::new(19, 13, 16).unwrap();
        assert_eq!(
            snapshot.validate_against(wrong_tile, &world),
            Err(SnapshotError::ShapeMismatch {
                expected: wrong_tile,
                actual: shape,
            })
        );
        assert_eq!(snapshot.shape(), shape);
        assert_eq!(snapshot.validate_against(shape, &world), Ok(()));
    }
}
