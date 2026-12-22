//! State that `building_art_admission` owns.

/// HasEngineer, `BuildingClass+0x6CC`. The constructor clears it; every
/// changed-owner Building path sets it (`0x004484AF`), including transfers
/// without an engineer. An authored `NeedsEngineer=` building without it
/// starts disabled. Never infer it from the owner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct HasEngineer {
    set: bool,
}

impl HasEngineer {
    /// A changed owner, or an engineer, sets it (`0x004484AF`).
    pub fn grant(&mut self) {
        self.set = true;
    }

    /// Ares' return of a `NeedsEngineer=` building to its first owner
    /// clears it.
    pub fn revoke(&mut self) {
        self.set = false;
    }

    /// The building has had an engineer, or a new owner.
    pub const fn is_set(self) -> bool {
        self.set
    }
}
