//! State that `building_entry` owns.

/// A Foot's building-entry latches. Only this module writes them.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BuildingEntryLatches {
    /// `+0x68F` ShouldEnterAbsorber.
    should_enter_absorber: bool,
    /// `+0x690` ShouldEnterOccupiable.
    should_enter_occupiable: bool,
    /// `+0x691`: seek across the entire BuildingClass registry.
    #[serde(default)]
    should_enter_nearest_occupiable: bool,
}

impl BuildingEntryLatches {
    /// The absorber seek found a building, or not.
    pub fn seek_absorber(&mut self, found: bool) {
        self.should_enter_absorber = found;
    }

    /// The occupiable seek found a building, or not.
    pub fn seek_occupiable(&mut self, found: bool) {
        self.should_enter_occupiable = found;
    }

    /// Ares10046A8B/10046ACC reuses the native +691 seek latch.
    pub fn set_nearest_occupiable_seek(&mut self, value: bool) {
        self.should_enter_nearest_occupiable = value;
    }
    /// `+0x68F`, which the Guard and AreaGuard heads test.
    pub const fn should_enter_absorber(self) -> bool {
        self.should_enter_absorber
    }

    /// Phobos `ChangeOwnerMissionFix` (`Ext/Techno/Body.Internal.cpp:234-260`)
    /// clears `+0x68F`, `+0x690` and `+0x691` (`ShouldGarrisonStructure`) on
    /// every converted Foot, before the link, ResourceGatherer and mission
    /// early returns.
    pub fn clear_mission_fix_seeks(&mut self) {
        self.should_enter_absorber = false;
        self.should_enter_occupiable = false;
        self.should_enter_nearest_occupiable = false;
    }

    /// `+0x690`, which the heads test after `+0x68F`.
    pub const fn should_enter_occupiable(self) -> bool {
        self.should_enter_occupiable
    }

    /// `+0x691`, tested after the two house-list seeks.
    pub const fn should_enter_nearest_occupiable(self) -> bool {
        self.should_enter_nearest_occupiable
    }

    /// `FootClass::Is_Seeking_Building_Entry @ 0x004E0080`: any of
    /// `+0x68F`/`+0x690`/`+0x691`.
    pub const fn seeking(self) -> bool {
        self.should_enter_absorber
            || self.should_enter_occupiable
            || self.should_enter_nearest_occupiable
    }

    /// The clear of a human house's occupant's `+0x691` and `+0x690` by
    /// AddGarrisonOccupant (`0x005229F4..0x005229FA`) and SellBuilding's
    /// eject (`0x004580DB..0x004580E2`).
    pub fn clear_occupy_seeks(&mut self) {
        self.should_enter_occupiable = false;
        self.should_enter_nearest_occupiable = false;
    }

    /// `BuildingClass::Mission_Unload @ 0x0044DBEA` clears `+0x68F` only for
    /// a human-controlled passenger owner after successful InfantryAbsorb
    /// Unlimbo.
    pub fn clear_absorber_seek(&mut self) {
        self.should_enter_absorber = false;
    }
}

/// The Phobos grinder weapon's own accumulator and ROF stamp
/// (`BuildingExt::GrindingWeapon_LastFiredFrame`/`_AccumulatedCredits`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GrindingWeaponState {
    last_fired_frame: i64,
    accumulated_credits: i32,
}

impl GrindingWeaponState {
    /// Phobos `GrindingWeapon_AccumulatedCredits += refund`, with saturation
    /// where an authored refund could overflow the native `int`.
    pub fn accumulate_refund(&mut self, refund: i32) {
        self.accumulated_credits = self.accumulated_credits.saturating_add(refund);
    }

    /// `Unsorted::CurrentFrame >= LastFiredFrame + Grinding.Weapon.ROF` and
    /// `AccumulatedCredits >= Grinding.Weapon.RequiredCredits`.
    pub fn ready_to_fire(&self, frame: i64, rof: i32, required_credits: i32) -> bool {
        frame >= self.last_fired_frame.saturating_add(i64::from(rof))
            && self.accumulated_credits >= required_credits
    }

    /// `DoGrindingExtras` records the shot frame and clears the accumulator.
    pub fn record_fire(&mut self, frame: i64) {
        self.last_fired_frame = frame;
        self.accumulated_credits = 0;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_last_fired_frame_for_test(&mut self, frame: i64) {
        self.last_fired_frame = frame;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn state_for_test(&self) -> (i64, i32) {
        (self.last_fired_frame, self.accumulated_credits)
    }
}
