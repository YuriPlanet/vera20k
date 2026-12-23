//! State that `powered_by` owns.

/// Ares TechnoExt+1C PoweredUnitClass: LastScan and Powered ("a building
/// provides power", not "online").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PoweredBySource {
    last_scan: i32,
    powered: bool,
}

impl PoweredBySource {
    /// A scan at `frame`.
    pub fn stamp_scan(&mut self, frame: i32) {
        self.last_scan = frame;
    }

    /// The scan found a power source, or none.
    pub fn record_power(&mut self, powered: bool) {
        self.powered = powered;
    }

    /// PoweredUnitClass constructor: LastScan 0, Powered true.
    pub const fn new() -> Self {
        Self {
            last_scan: 0,
            powered: true,
        }
    }

    /// Whether the last scan found a power source.
    pub const fn powered(self) -> bool {
        self.powered
    }

    /// The frame of the last scan.
    pub const fn last_scan(self) -> i32 {
        self.last_scan
    }
}
