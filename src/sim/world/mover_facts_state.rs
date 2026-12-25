//! The crush, drive and radiation facts an object copies from its type when
//! `world::world_spawn` builds it.

use crate::rules::object_type::ObjectType;

fn default_true() -> bool {
    true
}

/// `OmniCrusher=`, `Crusher=`, `Accelerates=`, `OmniCrushResistant=` and
/// `ImmuneToRadiation=`, copied when the object is built for the crush, drive
/// and radiation passes (natively read through the type pointer). Only the
/// construction stamp writes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MoverFacts {
    /// `OmniCrusher=`: crushes targets that are not `Crushable=` (only the
    /// Battle Fortress in YR).
    omni_crusher: bool,
    /// `Crusher=`: the ordinary crush, kept apart from MovementZone and
    /// `OmniCrusher=`; it acts on the Drive PerCellProcess path.
    #[serde(default)]
    regular_crusher: bool,
    /// `Accelerates=`: Drive/Ship locomotion ramps toward its target speed
    /// fraction.
    #[serde(default = "default_true")]
    drive_accelerates: bool,
    /// `OmniCrushResistant=`: immune to every crush.
    omni_crush_resistant: bool,
    /// `ImmuneToRadiation=`: per-cell radiation does no damage.
    #[serde(default)]
    immune_to_radiation: bool,
}

impl Default for MoverFacts {
    /// The object before the stamp: accelerates, nothing else.
    fn default() -> Self {
        Self {
            omni_crusher: false,
            regular_crusher: false,
            drive_accelerates: true,
            omni_crush_resistant: false,
            immune_to_radiation: false,
        }
    }
}

impl MoverFacts {
    /// Copy the type's facts.
    pub fn stamp(obj: &ObjectType) -> Self {
        Self {
            omni_crusher: obj.omni_crusher,
            regular_crusher: obj.crusher,
            drive_accelerates: obj.accelerates,
            omni_crush_resistant: obj.omni_crush_resistant,
            immune_to_radiation: obj.immune_to_radiation,
        }
    }

    /// `OmniCrusher=`.
    pub const fn omni_crusher(self) -> bool {
        self.omni_crusher
    }

    /// `Crusher=`.
    pub const fn regular_crusher(self) -> bool {
        self.regular_crusher
    }

    /// `Accelerates=`.
    pub const fn drive_accelerates(self) -> bool {
        self.drive_accelerates
    }

    /// `OmniCrushResistant=`.
    pub const fn omni_crush_resistant(self) -> bool {
        self.omni_crush_resistant
    }

    /// `ImmuneToRadiation=`.
    pub const fn immune_to_radiation(self) -> bool {
        self.immune_to_radiation
    }

    /// Install a fixture's `OmniCrusher=`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_omni_crusher_for_test(&mut self, value: bool) {
        self.omni_crusher = value;
    }

    /// Install a fixture's `Crusher=`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_regular_crusher_for_test(&mut self, value: bool) {
        self.regular_crusher = value;
    }

    /// Install a fixture's `Accelerates=`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_drive_accelerates_for_test(&mut self, value: bool) {
        self.drive_accelerates = value;
    }

    /// Install a fixture's `OmniCrushResistant=`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_omni_crush_resistant_for_test(&mut self, value: bool) {
        self.omni_crush_resistant = value;
    }
}
