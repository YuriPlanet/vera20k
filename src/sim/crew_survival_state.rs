//! State that `crew_survival` owns.

/// A building's HasBeenCaptured byte, `BuildingClass+0x6E3`. The
/// BuildingClass constructor clears it (`0x0043B96C`) and every
/// `BuildingClass::ChangeOwner` sets it (`0x00448723`, [`Self::mark`]). The
/// survivor count, the survivor roll and the building crew pick read it.
/// Hashed and persisted (v194).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct HasBeenCaptured {
    set: bool,
}

impl HasBeenCaptured {
    /// The building has changed owner.
    pub const fn is_set(self) -> bool {
        self.set
    }

    /// `BuildingClass::ChangeOwner`'s write (`0x00448723`).
    pub fn mark(&mut self) {
        self.set = true;
    }

    /// Install a fixture's byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, set: bool) {
        self.set = set;
    }
}

/// A building's NoSurvivor byte, `BuildingClass+0x6E0`. The constructor
/// clears it (`0x0043B95A`) and DestructionEffects sets it from the killing
/// ReceiveDamage's IgnoreDefenses (`0x00441EFC..0x00441F0B`, [`Self::mark`]).
/// With Ares, or under Fix Original Gameplay Bugs, Mission_Selling's stage-1
/// tail sets it once the sale's survivors are out
/// (BuildingClass_Mi_Selling_Crew 1005C530, hook 0x44A8A2).
/// How_Many_Survivors (`0x00451334`), SpawnSurvivors' absorbed passengers
/// (`0x00442F2A`) and Mission_Selling (`0x0044A4CA`) read it, and the frame CRC
/// hashes it (`0x00454407`). A building that outlives its killing blow at
/// Health 0 keeps it for its Update's second SpawnSurvivors (`0x004400D4`).
/// Hashed and persisted (v453).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct NoSurvivor {
    set: bool,
}

impl NoSurvivor {
    /// No survivor leaves the building.
    pub const fn is_set(self) -> bool {
        self.set
    }

    /// DestructionEffects' write (`0x00441F0B`).
    pub fn mark(&mut self) {
        self.set = true;
    }

    /// Install a fixture's byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, set: bool) {
        self.set = set;
    }
}
