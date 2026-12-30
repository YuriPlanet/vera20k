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

/// The Magnetron lift on both ends. On the held Foot: the swap latch
/// (`Foot+0x6AD`, constructor `0x004D3414` zero), the end latch (`+0x6AE`,
/// constructor `0x004D341A` zero) and its holder (`Techno+0x2B0`
/// LocomotorSource, `0x00710318`). On the Magnetron: what it holds aloft
/// (`Techno+0x2AC` LocomotorTarget, `0x00710307`).
///
/// `TechnoClass::ImbueLocomotor @ 0x00710000` raises the swap latch
/// (`0x00710352`) and links both ends; the release, Foot's null destination
/// and pointer expiry in this module unlink them. A release on the ground
/// (`0x0070FFBB`), Foot's null destination with a holder (`0x004D9538`) and
/// every Jumpjet touchdown (`0x0054C9FE`, [`Self::allow_end`]) raise the end
/// latch; Jumpjet `Is_Ok_To_End @ 0x0054DB00` reads it and only Jumpjet
/// `End_Piggyback @ 0x0054DA50` clears both latches ([`Self::end`]). The swap
/// latch is independent of MCV Unit+68C and the infantry deploy animation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LocomotorLift {
    #[serde(default)]
    swap_active: bool,
    #[serde(default)]
    may_end: bool,
    #[serde(default)]
    target: Option<u64>,
    #[serde(default)]
    source: Option<u64>,
}

pub const DEFAULT_LOCOMOTOR_LIFT: LocomotorLift = LocomotorLift {
    swap_active: false,
    may_end: false,
    target: None,
    source: None,
};

impl crate::util::sparse::SparseDefault for LocomotorLift {
    fn sparse_default() -> &'static Self {
        &DEFAULT_LOCOMOTOR_LIFT
    }
}

impl LocomotorLift {
    /// A Magnetron's beam lifts this object (`+0x2B0`).
    pub fn lift_by(&mut self, holder: u64) {
        self.source = Some(holder);
    }

    /// The Magnetron holds `target` aloft (`+0x2AC`).
    pub fn hold(&mut self, target: u64) {
        self.target = Some(target);
    }

    /// The lift swaps the object's locomotor (`+0x6AD`).
    pub fn start_swap(&mut self) {
        self.swap_active = true;
    }

    /// The holder lets go of this object.
    pub fn drop_holder(&mut self) {
        self.source = None;
    }

    /// The Magnetron lets go of its target.
    pub fn drop_target(&mut self) {
        self.target = None;
    }

    /// The lift counts for nothing more; the borrowed locomotor stays.
    pub fn clear_swap(&mut self) {
        self.swap_active = false;
    }

    /// `+0x6AD`: a Magnetron lifted this object.
    pub const fn swap_active(self) -> bool {
        self.swap_active
    }

    /// `+0x6AE`: the lift may end.
    pub const fn may_end(self) -> bool {
        self.may_end
    }

    /// `+0x2AC`: the object this Magnetron holds aloft.
    pub const fn target(self) -> Option<u64> {
        self.target
    }

    /// `+0x2B0`: the Magnetron holding this object.
    pub const fn source(self) -> Option<u64> {
        self.source
    }

    /// A Jumpjet touchdown's write (`0x0054C9FE`).
    pub fn allow_end(&mut self) {
        self.may_end = true;
    }

    /// Jumpjet `End_Piggyback`'s clear of both latches. Answers whether
    /// either was set, that is whether a lift ended.
    pub fn end(&mut self) -> bool {
        let lifted = self.swap_active || self.may_end;
        self.swap_active = false;
        self.may_end = false;
        lifted
    }

    /// Install a fixture's swap latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_swap_active_for_test(&mut self, swap_active: bool) {
        self.swap_active = swap_active;
    }

    /// Install a fixture's end latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_may_end_for_test(&mut self, may_end: bool) {
        self.may_end = may_end;
    }

    /// Install a fixture's held object.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_for_test(&mut self, target: Option<u64>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.target = target;
    }

    /// Install a fixture's holder.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_source_for_test(&mut self, source: Option<u64>) {
        crate::sim::authority_tokens::NameNote::fixture();
        self.source = source;
    }
}
