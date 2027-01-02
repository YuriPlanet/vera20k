//! Per-Rules-pass state for Phobos `TechnoTypeExt::InitialStrength`.
//!
//! `Body.cpp:807..809` reads the nullable key and then, whenever it is set,
//! clamps it against the type's current `Strength` after every reached
//! `TechnoTypeClass::ReadINI` pass. A later pass that raises `Strength`
//! without naming `InitialStrength` keeps the already-clamped value; a later
//! pass that lowers `Strength` clamps it again. The flat `IniSection`
//! projection cannot express that relation, so the ordered Rules owner
//! retains this small state per type and projects its result into `ObjectType`.

use crate::rules::ini_parser::IniSection;
use crate::rules::object_type::clamp_initial_strength;
use crate::rules::phobos_switch::phobos_read;

/// Retained `InitialStrength` state after the reached Rules passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct PhobosInitialStrengthState {
    /// Current `TechnoTypeClass::Strength` (constructor default 0).
    strength: i32,
    /// Current nullable `InitialStrength`, or `None` after `<default>`,
    /// `none` or `<none>`.
    initial_strength: Option<i32>,
    /// Whether at least one pass reached this type's section. Older saves
    /// deserialize `false` and keep the flat-projection reader answer.
    reached_section: bool,
}

impl PhobosInitialStrengthState {
    /// Apply one reached Rules pass after its `Strength=` read.
    pub fn apply_pass(&mut self, section: &IniSection) {
        self.strength = section.read_int("Strength", self.strength);
        let current = self.initial_strength;
        let read = phobos_read(|| section.read_phobos_nullable_int("InitialStrength", current));
        self.initial_strength = read.map(|value| clamp_initial_strength(value, self.strength));
        self.reached_section = true;
    }

    pub fn reached_section(self) -> bool {
        self.reached_section
    }

    pub fn initial_strength(self) -> Option<i32> {
        self.initial_strength
    }
}
