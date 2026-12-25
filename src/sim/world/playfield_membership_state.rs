//! Whether an object is inside the playfield, which
//! `world::playfield_membership` stores.

/// `TechnoClass+0x3D5`, the stored fact that the object is inside the map's
/// playfield. Consumers read it rather than a fresh bounds query, which would
/// erase the native movement hysteresis. The constructor clears it
/// (`0x006F2F5B`).
///
/// Writers:
/// - [`Self::enter`]: `BuildingClass::ExitObject_Main`'s prelude
///   (`0x00443C81`), whatever the exit's outcome; Fly's playfield latch
///   (`0x004CD5F0`); FootAI's BalloonHover admission (`0x004DA63B..0x004DA670`);
///   ordinary cell movement (`0x006F511A..0x006F5139`, the Teleport warp's
///   PerCell(2) included); and, under Fix Original Gameplay Bugs only, a
///   Jumpjet's flight into a playfield cell
///   ([`RuleSet::jumpjet_flight_enters_playfield`](crate::rules::ruleset::RuleSet::jumpjet_flight_enters_playfield)).
///   These writers only promote.
/// - [`Self::store`]: the exact mode-one result of `TechnoClass::Unlimbo`
///   (`0x006F6CFE`) and of `MapClass::Set_Clipped_LocalSize @ 0x00567230`
///   (`0x0056730E`), which may demote as well as promote.
/// - [`Self::leave`]: the Chronosphere warp's arrival outside the playfield
///   (`0x00719A99`, `movement::teleport_chrono`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PlayfieldMembership(bool);

impl PlayfieldMembership {
    /// The stored membership.
    pub const fn get(self) -> bool {
        self.0
    }

    /// Promote to a member through the admitted native writer.
    pub fn enter(&mut self) {
        self.0 = true;
    }

    /// Store an exact recomputation: Unlimbo and `Set_Clipped_LocalSize`.
    pub fn store(&mut self, member: bool) {
        self.0 = member;
    }

    /// The Chronosphere arrival's clear outside the playfield.
    pub fn leave(&mut self) {
        self.0 = false;
    }
}
