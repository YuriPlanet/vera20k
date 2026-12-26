//! Shared attack target enum (`TargetKind`) used by commands, ECS components,
//! and combat/mission systems.
//!
//! Lives in `vera20k-values` so command records, map and rules carry it without
//! depending on one another. Terrain-specific cell identity queries go through
//! [`TargetTerrain`], implemented by the map's resolved terrain grid.

/// Retained CellClass allocation identity after a fixed-stride lookup. A real
/// index addresses the loaded terrain storage; Dummy always names the same
/// process object even when a later failed lookup changes its coordinate.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum NativeCellIdentity {
    Real(usize),
    Dummy,
}

/// The map-side cell storage operations [`TargetKind`] needs without making
/// the shared vocabulary crate depend on the map crate.
pub trait TargetTerrain {
    fn native_fixed_cell_index(&self, x: i16, y: i16) -> Option<usize>;
    fn shared_cell_dummy_coord(&self) -> (i32, i32);
}

impl<T: TargetTerrain + ?Sized> TargetTerrain for &T {
    #[inline]
    fn native_fixed_cell_index(&self, x: i16, y: i16) -> Option<usize> {
        <T as TargetTerrain>::native_fixed_cell_index(*self, x, y)
    }

    #[inline]
    fn shared_cell_dummy_coord(&self) -> (i32, i32) {
        <T as TargetTerrain>::shared_cell_dummy_coord(*self)
    }
}

/// What a target pointer names: an Object stable ID or a ground cell.
///
/// Force-fire on empty terrain (Ctrl + click cell) sets the `Cell` variant.
/// Object orders and blocker overrides retain their Object ID as `Entity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TargetKind {
    /// Object-targeted attack. `Entity` is the retained Rust/wire spelling;
    /// the ID can name a Techno or Terrain in its authoritative store.
    Entity(u64),
    /// Ground-targeted attack (force-fire on a cell). Cell coord in map space.
    Cell(u16, u16),
}

impl TargetKind {
    /// The object's id; `None` for a cell.
    pub const fn object_id(self) -> Option<u64> {
        match self {
            Self::Entity(id) => Some(id),
            Self::Cell(..) => None,
        }
    }

    /// Recover an already-retained native cell allocation without a map lookup.
    pub fn cell_identity<T: TargetTerrain + ?Sized>(
        self,
        terrain: &T,
    ) -> Option<NativeCellIdentity> {
        let Self::Cell(x, y) = self else {
            return None;
        };
        Some(
            terrain
                .native_fixed_cell_index(x as i16, y as i16)
                .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real),
        )
    }

    /// The cell a cell target centers on, reading the shared fallback cell when
    /// off-map without restamping it. `None` for an Object.
    pub fn tarcom_cell<T: TargetTerrain + ?Sized>(self, terrain: Option<&T>) -> Option<(u16, u16)> {
        let Self::Cell(rx, ry) = self else {
            return None;
        };
        Some(
            match terrain
                .filter(|terrain| self.cell_identity(*terrain) == Some(NativeCellIdentity::Dummy))
            {
                Some(terrain) => {
                    let (x, y) = terrain.shared_cell_dummy_coord();
                    (x as u16, y as u16)
                }
                None => (rx, ry),
            },
        )
    }
}
