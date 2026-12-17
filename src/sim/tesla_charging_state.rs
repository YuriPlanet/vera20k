//! State that `tesla_charging` owns.

use serde::{Deserialize, Serialize};

/// Foot+68E, initially clear (constructor4D33CC). It records an automatically
/// acquired charging target, not whether a shot has reached the building.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TeslaCharger {
    active: bool,
}

impl TeslaCharger {
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(active: bool) -> Self {
        Self { active }
    }

    pub fn is_active(self) -> bool {
        self.active
    }

    /// Infantry51B310/51B33F and a successful charging Attack scan4D4E53.
    pub fn clear(&mut self) {
        self.active = false;
    }

    /// The adjacency scan took a coil
    /// ([`acquire_adjacent_tesla_coil`]).
    pub fn engage(&mut self) {
        self.active = true;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl TeslaCharger {
    /// Switch a fixture's charger on.
    pub fn activate_for_test(&mut self) {
        self.active = true;
    }
}
