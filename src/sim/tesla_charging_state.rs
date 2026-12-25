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
    /// (`acquire_adjacent_tesla_coil`).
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

/// Building+66C's ordered pointers and +661's independent weapon latch.
/// Constructor43B889/43B8D6 clears both. Save4541B2..4541F8 writes the list
/// in order; Load453FD8..45406B restores and swizzles it. The raw object save
/// and no-init constructor43B680 preserve +661 without re-sampling power.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BuildingCharge {
    chargers: Vec<u64>,
    overpowered: bool,
}

impl BuildingCharge {
    /// Ares' `Battery.Overpower` (BuildingClass_Update_Battery10014690)
    /// latches `+0x661`; nothing clears it for a type that is not
    /// Overpowerable.
    pub fn overpower(&mut self) {
        self.overpowered = true;
    }

    /// The Building update's `+0x661` sample.
    pub fn latch_overpowered(&mut self, overpowered: bool) {
        self.overpowered = overpowered;
    }

    /// The update's prune drops the charger at `index`.
    pub fn prune_charger(&mut self, index: usize) {
        self.chargers.remove(index);
    }

    pub fn chargers(&self) -> &[u64] {
        &self.chargers
    }

    pub fn is_overpowered(&self) -> bool {
        self.overpowered
    }

    pub fn is_default(&self) -> bool {
        self.chargers.is_empty() && !self.overpowered
    }

    /// Building::PointerExpired44EA77..44EAB6 removes the first matching
    /// pointer for either callback control, without changing +661.
    pub fn pointer_expired(&mut self, id: u64) {
        if let Some(index) = self.chargers.iter().position(|&charger| charger == id) {
            self.chargers.remove(index);
        }
    }

    /// Building::MoveOverpowererToBack452820. A repeat hit refreshes order
    /// without counting the same infantry twice.
    pub fn refresh(&mut self, id: u64, _: crate::sim::authority_tokens::NameNote) {
        self.pointer_expired(id);
        self.chargers.push(id);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl BuildingCharge {
    /// Install a fixture's chargers, in order.
    pub fn set_chargers_for_test(&mut self, chargers: Vec<u64>) {
        self.chargers = chargers;
    }
}
