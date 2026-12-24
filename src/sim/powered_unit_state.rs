//! State that `powered_unit` owns.

/// A `PowersUnit=` building's share in its house's powered centers,
/// `BuildingClass+0x662`: the operational edge counts it on and off
/// (`0x004549D1..0x004549F3`, `0x00454B16..0x00454B38`) and
/// Removed_From_Game stops it counting (`0x0050269F`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PoweredCenter {
    counted: bool,
}

impl PoweredCenter {
    /// The operational edge counts the building on or off.
    pub fn count_operational(&mut self, operational: bool) {
        self.counted = operational;
    }

    /// Removed_From_Game stops it counting (`0x0050269F`).
    pub fn stop_counting(&mut self) {
        self.counted = false;
    }

    /// The building counts among its house's powered centers.
    pub const fn is_counted(self) -> bool {
        self.counted
    }

    /// Install a fixture's share.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, counted: bool) {
        self.counted = counted;
    }
}

/// `TechnoClass+0x1C8`: offline for want of a powering building (a Robot
/// Tank). `TechnoClass::Deactivate @ 0x0070FC90` raises it and `Reactivate @
/// 0x0070FBE0` clears it; selection, orders, fire, the select voice and the
/// voxel draw read it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Deactivation {
    offline: bool,
}

impl Deactivation {
    /// The object is offline.
    pub const fn is_offline(self) -> bool {
        self.offline
    }

    /// `Deactivate`'s raise or `Reactivate`'s clear (`0x0070FD0E..0x0070FD62`,
    /// `0x0070FC18..0x0070FC7A`).
    pub fn latch(&mut self, deactivated: bool) {
        self.offline = deactivated;
    }

    /// Install a fixture's state.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, offline: bool) {
        self.offline = offline;
    }
}
