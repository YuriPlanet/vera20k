//! Shared attack target enum (`TargetKind`) used by commands, ECS components,
//! and combat/mission systems.

use crate::map::resolved_terrain::ResolvedTerrainGrid;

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
    pub fn cell_identity(
        self,
        terrain: &ResolvedTerrainGrid,
    ) -> Option<crate::map::cell_index::NativeCellIdentity> {
        let Self::Cell(x, y) = self else {
            return None;
        };
        Some(terrain.native_fixed_cell_index(x as i16, y as i16).map_or(
            crate::map::cell_index::NativeCellIdentity::Dummy,
            crate::map::cell_index::NativeCellIdentity::Real,
        ))
    }

    /// The cell a cell target centers on, reading the shared fallback cell when
    /// off-map without restamping it. `None` for an Object.
    pub fn tarcom_cell(self, terrain: Option<&ResolvedTerrainGrid>) -> Option<(u16, u16)> {
        let Self::Cell(rx, ry) = self else {
            return None;
        };
        Some(
            match terrain.filter(|terrain| {
                self.cell_identity(terrain)
                    == Some(crate::map::cell_index::NativeCellIdentity::Dummy)
            }) {
                Some(terrain) => {
                    let (x, y) = terrain.shared_cell_dummy().snapshot().coord;
                    (x as u16, y as u16)
                }
                None => (rx, ry),
            },
        )
    }
}

impl From<crate::sim::nav_target_ref::NavTargetRef> for TargetKind {
    fn from(target: crate::sim::nav_target_ref::NavTargetRef) -> Self {
        use crate::sim::nav_target_ref::NavTargetRef;
        match target {
            NavTargetRef::Cell { rx, ry } => Self::Cell(rx, ry),
            NavTargetRef::Object { id } => Self::Entity(id),
        }
    }
}

impl From<TargetKind> for crate::sim::nav_target_ref::NavTargetRef {
    fn from(target: TargetKind) -> Self {
        match target {
            TargetKind::Entity(id) => Self::Object { id },
            TargetKind::Cell(rx, ry) => Self::cell(rx, ry),
        }
    }
}
