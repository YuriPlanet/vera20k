//! Retained last-recorded neighbor cell component for ground movers.

#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct FootNeighborState {
    cell: (i16, i16),
}

impl FootNeighborState {
    /// The last map cell recorded for neighbor-count tracking, unchanged while
    /// the object is in limbo.
    pub fn cell(&self) -> (i16, i16) {
        self.cell
    }

    /// Record the neighbor-tracking cell after placement or cell migration.
    pub fn record_cell(&mut self, cell: (i16, i16)) {
        self.cell = cell;
    }
}
