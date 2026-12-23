//! Kratos PP v0.2.4 building nodes for non-building TechnoTypes.
//!
//! Kratos' `BaseNormalData` (`src/Ext/TechnoType/BaseNormalData.h`) extends
//! stock's `BaseNormal`/`EligibileForAllyBuilding` BuildingType keys to every
//! TechnoType and registers non-building objects with `BaseNormal=yes` in
//! `BaseUnitArray`. Its `DisplayClass::Passes_Proximity_Check` hook
//! (`0x4A904E`, `src/Hooks/MapExtHook.cpp`) admits those units as providers
//! when `[CombatDamage] AllowUnitAsBaseNormal=` is on and admits stationary
//! Stand objects through `AllowStandAsBaseNormal=`.
//!
//! VERA intentionally differs on `AllowJumpjetAsBaseNormal=`: upstream reads
//! the key but leaves it unused, and gates its whole mobile scan on
//! `AllowUnitAsBaseNormal=`. Here the documented key works independently and
//! splits stationary jumpjets (ordinary-unit rules) from moving jumpjets
//! (`AllowJumpjetAsBaseNormal=`). VERA has no Stand object system yet, so
//! `AllowStandAsBaseNormal=` is parsed and hashed but cannot admit providers.
//!
//! The global switches live here, while the effective per-type flags stay in
//! `ObjectType::{base_normal, eligibile_for_ally_building}` so every provider
//! query reads one owner.

use crate::rules::ini_parser::IniSection;
use crate::rules::kratos_switch::kratos_read;

/// `[CombatDamage]` building-node permissions. Each defaults to false.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct KratosBaseNormal {
    allow_unit: bool,
    allow_jumpjet: bool,
    allow_stand: bool,
}

impl KratosBaseNormal {
    /// Read `[CombatDamage]`. The keys are read inside [`kratos_read`] so
    /// their presence can turn Kratos on in Auto mode.
    pub fn read(section: &IniSection) -> Self {
        kratos_read(|| Self {
            allow_unit: section.read_bool("AllowUnitAsBaseNormal", false),
            allow_jumpjet: section.read_bool("AllowJumpjetAsBaseNormal", false),
            allow_stand: section.read_bool("AllowStandAsBaseNormal", false),
        })
    }

    /// Whether ordinary mobile units may lend base space.
    pub fn allows_unit(&self, kratos: bool) -> bool {
        kratos && self.allow_unit
    }

    /// Whether jumpjet units may lend base space.
    pub fn allows_jumpjet(&self, kratos: bool) -> bool {
        kratos && self.allow_jumpjet
    }

    /// Whether Kratos Stand objects may lend base space. VERA has no Stand
    /// owner yet; the key is read for the switch and parity when it lands.
    pub fn allows_stand(&self, kratos: bool) -> bool {
        kratos && self.allow_stand
    }

    /// Whether any non-building provider scan is enabled. Stand objects do not
    /// exist yet, so only the unit and jumpjet arms can produce providers.
    pub fn allows_mobile_build_area(&self, kratos: bool) -> bool {
        self.allows_unit(kratos) || self.allows_jumpjet(kratos)
    }

    /// Whether any of the three global keys is true, for the rules digest.
    pub fn any_enabled(&self) -> bool {
        self.allow_unit || self.allow_jumpjet || self.allow_stand
    }
}

/// Kratos `BaseNormalData::Read` for a non-building TechnoType section:
/// returns `(BaseNormal, EligibileForAllyBuilding)`.
///
/// `EligibileForAllyBuilding` defaults false and `BaseNormal` defaults to the
/// effective `EligibileForAllyBuilding` value, reproducing Kratos' "覆盖上一条"
/// default. An explicit `BaseNormal=no` still disables the type completely
/// (`Enable = BaseNormal` in Kratos).
pub fn read_type_fields(section: &IniSection) -> (bool, bool) {
    kratos_read(|| {
        let eligibile_for_ally_building = section.read_bool("EligibileForAllyBuilding", false);
        let base_normal = section.read_bool("BaseNormal", eligibile_for_ally_building);
        (base_normal, eligibile_for_ally_building)
    })
}
