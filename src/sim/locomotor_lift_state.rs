//! State that `locomotor_lift` owns.

/// The kill credit a fall carries: IsBeingManipulated (`Techno+0x427`,
/// constructor `0x006F3005` zero), BeingManipulatedBy (`+0x428`) and
/// ChronoWarpedByHouse (`+0x42C`).
///
/// A Magnetron that lets its object go in the air sets all three
/// (`0x0070FF32`, `0x0070FF3F`, `0x0070FF51`), so its Jumpjet State 5 lands it
/// on whatever is below (`0x0054CC39`) and the Magnetron and its house are
/// credited with what the fall kills; a Chronosphere warp credits the house
/// alone (`0x006CCC67`, [`Self::credit_warp`]). Every Jumpjet touchdown clears
/// `+0x427` (`0x0054CA08`, [`Self::land`]). The fall's end, `End_Piggyback`
/// (Jumpjet and Teleport) and the Chrono Warp's arrival drop `+0x428` and
/// `+0x42C` ([`Self::forget`]); pointer expiry drops the Magnetron
/// (`0x0070783B`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DropCredit {
    #[serde(default)]
    being_manipulated: bool,
    #[serde(default)]
    manipulated_by: Option<u64>,
    #[serde(default)]
    warped_by_house: Option<crate::sim::intern::InternedId>,
}

impl DropCredit {
    /// A Magnetron's lift takes hold of the object (`0x0070FF25`): who holds
    /// it and for which house.
    pub fn manipulate(&mut self, firer: u64, firer_house: crate::sim::intern::InternedId) {
        self.being_manipulated = true;
        self.manipulated_by = Some(firer);
        self.warped_by_house = Some(firer_house);
    }

    /// The lifting object is gone.
    pub fn forget_manipulator(&mut self) {
        self.manipulated_by = None;
    }

    /// `+0x427`: a Magnetron let this object go in the air.
    pub const fn being_manipulated(self) -> bool {
        self.being_manipulated
    }

    /// `+0x428`: the Magnetron that dropped this object.
    pub const fn manipulated_by(self) -> Option<u64> {
        self.manipulated_by
    }

    /// `+0x42C`: the house credited with this object's death on landing.
    pub const fn warped_by_house(self) -> Option<crate::sim::intern::InternedId> {
        self.warped_by_house
    }

    /// The Chronosphere warp's credit (`0x006CCC67`): the Super's owner.
    pub fn credit_warp(&mut self, house: crate::sim::intern::InternedId) {
        self.warped_by_house = Some(house);
    }

    /// A Jumpjet touchdown's clear of `+0x427` (`0x0054CA08`).
    pub fn land(&mut self) {
        self.being_manipulated = false;
    }

    /// The drop and warp credits go (`+0x428`, `+0x42C`).
    pub fn forget(&mut self) {
        self.manipulated_by = None;
        self.warped_by_house = None;
    }

    /// Install a fixture's drop latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_being_manipulated_for_test(&mut self, being_manipulated: bool) {
        self.being_manipulated = being_manipulated;
    }

    /// Install a fixture's dropping Magnetron.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_manipulated_by_for_test(&mut self, manipulated_by: Option<u64>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.manipulated_by = manipulated_by;
    }

    /// Install a fixture's credited house.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_warped_by_house_for_test(
        &mut self,
        warped_by_house: Option<crate::sim::intern::InternedId>,
    ) {
        self.warped_by_house = warped_by_house;
    }
}

impl crate::util::sparse::SparseDefault for DropCredit {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<DropCredit> =
            std::sync::LazyLock::new(<DropCredit>::default);
        &DEFAULT
    }
}
