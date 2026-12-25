//! State that `aircraft` owns.

/// Techno `+0x3D4` (VERA name; the native name is unconfirmed): the object
/// was placed for a mission rather than for its owner to command. The
/// constructor clears it (`0x006F2F55`); Aircraft UnLimbo writes the stock
/// Selectable/Landable/camera answer, or Phobos `IsALoaner` when authored,
/// and every other writer only sets it ([`Self::mark`]):
/// - `AircraftClass::Unlimbo` (`0x004143EB`), for a type that is not
///   `Selectable=`, not `Landable=` or whose weapon 0 is a Camera;
/// - the reinforcement spawners, `TeamTypeClass::SpawnReinforcements`
///   (`0x0065DBF2`, the drop pod plane) and `CreateReinforcementMembers`
///   (`0x0065DFA1`, an air transport with an unload script);
/// - `HouseClass::SendParadropPlanes` (`0x0065E6BE`) and `SendSpyPlanes`
///   (`0x0065EB10`).
///
/// `Create_Air_Reinforcement` (`0x0065E8FF`) sets it for AirstrikeClass's
/// planes too. Never infer the flag from the
/// current type, mission, cargo or `+0x3D5`. The aircraft missions read it
/// to leave the map, and the ordinary click action (`0x00692766`) reads it;
/// forced `ObjectSelect @ 0x005F4578` has a separate vt+0xA0 prerequisite.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct MissionOnly(bool);

impl MissionOnly {
    /// Whether the object is mission-only.
    pub const fn get(self) -> bool {
        self.0
    }

    /// Mark the object mission-only, for the rest of its life.
    pub fn mark(&mut self) {
        self.0 = true;
    }

    /// Apply an authored `IsALoaner` at UnLimbo. `no` must clear the stock
    /// determination as well as `yes` setting it.
    pub fn apply_is_a_loaner(&mut self, value: bool) {
        self.0 = value;
    }
}
