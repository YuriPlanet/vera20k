//! Retained BuildingType `ExtraPower=` (`+0xEE8` output, `+0xEEC` drain).
//!
//! The constructor zeroes both (`0x0045DF02`, `0x0045DF08`; ebx is zero).
//! Each reached BuildingType Rules section runs
//! `BuildingType::ReadINI @ 0x004610A0..0x004610D2`: the default is the
//! output when positive, else the negated drain; ReadInt (`0x005276D0`)
//! stores its result as the output, and only a negative result moves,
//! negated, into the drain and zeroes the output. A non-negative later read
//! keeps the earlier drain (`0x004610C8` skips the store), unlike `Power=`,
//! whose non-negative branch clears its drain (`0x0046109A`).

use crate::rules::ini_parser::IniSection;

/// ProcessedType owns mutation during Rules passes; ObjectType receives an
/// immutable projection.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BuildingExtraPower {
    output: i32,
    drain: i32,
}

impl BuildingExtraPower {
    /// `+0xEE8`: per-occupant output of a loaded absorber (GetPowerOutput
    /// `0x0044E809..0x0044E820`) and the absorber tests reading it `> 0`.
    pub const fn output(self) -> i32 {
        self.output
    }

    /// `+0xEEC`: a super-charged gap generator's GetPowerDrain addend
    /// (`0x0044E8AF`) and Building What_Action's surplus threshold
    /// (`0x004472DB`).
    pub const fn drain(self) -> i32 {
        self.drain
    }

    /// Call only for a reached, exact-case BuildingType Rules section.
    pub fn read_pass(&mut self, section: &IniSection) {
        let current = if self.output > 0 {
            self.output
        } else {
            self.drain.wrapping_neg()
        };
        let value = section.read_int("ExtraPower", current);
        self.output = value;
        if value < 0 {
            self.drain = value.wrapping_neg();
            self.output = 0;
        }
    }
}
