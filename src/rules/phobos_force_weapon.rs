//! Phobos `ForceWeapon` / `ForceAAWeapon` TechnoType settings.
//!
//! Source: Phobos b90ab4bc `src/Ext/TechnoType/Body.{h,cpp}` (`TechnoTypeExt`
//! constructor defaults at `Body.h:185-205,694-714` and `LoadFromINIFile` at
//! `Body.cpp:921-958`). Every key is read from the type's own section in
//! Phobos order; [`crate::rules::object_type::reader`] wraps the whole block
//! in `phobos_read`, so a present key also switches Phobos on.

use std::hash::{Hash, Hasher};

use crate::rules::ini_parser::IniSection;

/// A TechnoType's `ForceWeapon.*` and `ForceAAWeapon.*` override settings.
///
/// Defaults match `TechnoTypeExt`'s constructor: every weapon index is `-1`
/// (off), both range lists and their overrides are empty, and the three
/// nullable booleans are unset (the `[General]` default answers).
#[derive(Debug, Clone, PartialEq)]
pub struct ForceWeaponSettings {
    pub naval_decloaked: i32,
    pub cloaked: i32,
    pub disguised: i32,
    pub under_emp: i32,
    pub in_range_techno_only: Option<bool>,
    pub in_range: Vec<i32>,
    pub in_range_overrides: Vec<f64>,
    pub in_range_apply_range_modifiers: Option<bool>,
    pub aa_in_range: Vec<i32>,
    pub aa_in_range_overrides: Vec<f64>,
    pub aa_in_range_apply_range_modifiers: Option<bool>,
    pub buildings: i32,
    pub defenses: i32,
    pub infantry: i32,
    pub naval_units: i32,
    pub units: i32,
    pub aircraft: i32,
    pub aa_infantry: i32,
    pub aa_units: i32,
    pub aa_aircraft: i32,
}

impl Default for ForceWeaponSettings {
    fn default() -> Self {
        Self {
            naval_decloaked: -1,
            cloaked: -1,
            disguised: -1,
            under_emp: -1,
            in_range_techno_only: None,
            in_range: Vec::new(),
            in_range_overrides: Vec::new(),
            in_range_apply_range_modifiers: None,
            aa_in_range: Vec::new(),
            aa_in_range_overrides: Vec::new(),
            aa_in_range_apply_range_modifiers: None,
            buildings: -1,
            defenses: -1,
            infantry: -1,
            naval_units: -1,
            units: -1,
            aircraft: -1,
            aa_infantry: -1,
            aa_units: -1,
            aa_aircraft: -1,
        }
    }
}

impl ForceWeaponSettings {
    /// Read `TechnoTypeExt::LoadFromINIFile`'s ForceWeapon block in Phobos
    /// order (`Body.cpp:921-940`). The caller holds `phobos_read`.
    pub fn from_section(section: &IniSection) -> Self {
        Self {
            naval_decloaked: section.read_phobos_int("ForceWeapon.Naval.Decloaked", -1),
            cloaked: section.read_phobos_int("ForceWeapon.Cloaked", -1),
            disguised: section.read_phobos_int("ForceWeapon.Disguised", -1),
            under_emp: section.read_phobos_int("ForceWeapon.UnderEMP", -1),
            in_range_techno_only: section
                .read_phobos_nullable_bool("ForceWeapon.InRange.TechnoOnly", None),
            in_range: section
                .read_phobos_int_list("ForceWeapon.InRange")
                .unwrap_or_default(),
            in_range_overrides: section
                .read_phobos_double_list("ForceWeapon.InRange.Overrides")
                .unwrap_or_default(),
            in_range_apply_range_modifiers: section
                .read_phobos_nullable_bool("ForceWeapon.InRange.ApplyRangeModifiers", None),
            aa_in_range: section
                .read_phobos_int_list("ForceAAWeapon.InRange")
                .unwrap_or_default(),
            aa_in_range_overrides: section
                .read_phobos_double_list("ForceAAWeapon.InRange.Overrides")
                .unwrap_or_default(),
            aa_in_range_apply_range_modifiers: section
                .read_phobos_nullable_bool("ForceAAWeapon.InRange.ApplyRangeModifiers", None),
            buildings: section.read_phobos_int("ForceWeapon.Buildings", -1),
            defenses: section.read_phobos_int("ForceWeapon.Defenses", -1),
            infantry: section.read_phobos_int("ForceWeapon.Infantry", -1),
            naval_units: section.read_phobos_int("ForceWeapon.Naval.Units", -1),
            units: section.read_phobos_int("ForceWeapon.Units", -1),
            aircraft: section.read_phobos_int("ForceWeapon.Aircraft", -1),
            aa_infantry: section.read_phobos_int("ForceAAWeapon.Infantry", -1),
            aa_units: section.read_phobos_int("ForceAAWeapon.Units", -1),
            aa_aircraft: section.read_phobos_int("ForceAAWeapon.Aircraft", -1),
        }
    }

    /// Phobos `ForceWeapon_Check` (`Body.cpp:942-958`), computed from the
    /// immutable per-scenario fields: whether any ForceWeapon condition can
    /// select a weapon at all.
    pub fn is_active(&self) -> bool {
        self.naval_decloaked >= 0
            || self.cloaked >= 0
            || self.disguised >= 0
            || self.under_emp >= 0
            || !self.in_range.is_empty()
            || !self.aa_in_range.is_empty()
            || self.buildings >= 0
            || self.defenses >= 0
            || self.infantry >= 0
            || self.naval_units >= 0
            || self.units >= 0
            || self.aircraft >= 0
            || self.aa_infantry >= 0
            || self.aa_units >= 0
            || self.aa_aircraft >= 0
    }

    /// Feed every gameplay field into a rules digest. Overrides are hashed by
    /// value bits so the digest stays deterministic for the same INI text.
    pub(crate) fn hash_rules<H: Hasher>(&self, state: &mut H) {
        self.naval_decloaked.hash(state);
        self.cloaked.hash(state);
        self.disguised.hash(state);
        self.under_emp.hash(state);
        self.in_range.hash(state);
        self.in_range_overrides.len().hash(state);
        for value in &self.in_range_overrides {
            value.to_bits().hash(state);
        }
        self.aa_in_range.hash(state);
        self.aa_in_range_overrides.len().hash(state);
        for value in &self.aa_in_range_overrides {
            value.to_bits().hash(state);
        }
        self.in_range_techno_only.hash(state);
        self.in_range_apply_range_modifiers.hash(state);
        self.aa_in_range_apply_range_modifiers.hash(state);
        self.buildings.hash(state);
        self.defenses.hash(state);
        self.infantry.hash(state);
        self.naval_units.hash(state);
        self.units.hash(state);
        self.aircraft.hash(state);
        self.aa_infantry.hash(state);
        self.aa_units.hash(state);
        self.aa_aircraft.hash(state);
    }
}
