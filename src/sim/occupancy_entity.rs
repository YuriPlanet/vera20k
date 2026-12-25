//! The GameEntity methods of `occupancy`.

use super::GameEntity;
use crate::sim::occupancy_state::entity_occupancy_cells;

impl GameEntity {
    /// Derived membership in this object's retained Mark footprint. Lifecycle
    /// admission and actual per-cell lists remain with their existing owners.
    /// This exposes a read decision across the app/core boundary, not the list.
    pub fn footprint_contains_cell(&self, cell: (u16, u16)) -> bool {
        entity_occupancy_cells(self).contains(&cell)
    }
}
