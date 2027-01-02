//! Phobos `Convert.Health*`, `Convert.HumanToComputer`, `Convert.ComputerToHuman`
//! and `Ammo.AutoConvert*` TechnoType keys: a Foot converts to another type
//! when its health ratio or its instance ammo enters a configured band, or
//! when its owner changes between a human and a computer house.
//!
//! Readers: `Ext/TechnoType/Body.cpp:1015-1016` (`Convert.HumanToComputer`,
//! `Convert.ComputerToHuman`), `:1193-1197` (`Convert.Health`,
//! `Convert.Health.AbovePercent`, `Convert.Health.BelowPercent`; a reversed
//! pair is stored as read and warns that no conversion will occur) and
//! `:1155` with `Body.h:794-795`
//! (`Ammo.AutoConvertType`, `Ammo.AutoConvertMinimumAmount`,
//! `Ammo.AutoConvertMaximumAmount`). Consumers:
//! `TechnoClass_Captured_UpdateTracking @ 0x7015C9`'s Foot arm
//! (`Ext/House/Hooks.cpp:203-300`), `FootExt::AmmoAutoConvertActions`
//! (`Ext/Foot/Body.cpp:888-909`) and `FootExt::HealthAutoConvertActions`
//! (`Ext/Foot/Body.cpp:909-927`), the latter two from the `FootClass_AI` tail
//! (`Ext/Techno/Hooks.cpp:42-47`), through `TechnoExt::IsHealthInThreshold`
//! (`Ext/Techno/Body.cpp:752-759`).
//!
//! - `Convert.HumanToComputer=` awaits an owner change from a human house to
//!   a computer house; `Convert.ComputerToHuman=` awaits the reverse. Both are
//!   `Nullable<TechnoTypeClass*>`: absent or `none` disables the conversion.
//!
//! - `Convert.Health=` is `Nullable<TechnoTypeClass*>`: absent or `none`
//!   disables the health arm. The bounds default to `-1.0`; both negative
//!   disables the arm, and a reversed pair is stored unchanged (native only
//!   warns) so the threshold can never be met.
//! - `Ammo.AutoConvertType=` is `Nullable<TechnoTypeClass*>`: absent or `none`
//!   disables the ammo arm. Both amounts default to `-1` (unbounded); both
//!   negative disables the arm, and a reversed pair is an empty band.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependency on sim/, render/, ui/, etc.

use crate::rules::ini_parser::IniSection;

/// The `Convert.*` owner-change/health and `Ammo.AutoConvert*` values of one
/// TechnoType.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PhobosConvert {
    /// `Convert.HumanToComputer=`: the type a Foot converts to when its owner
    /// changes from a human house to a computer house; absent or `none`
    /// disables.
    pub human_to_computer: Option<String>,
    /// `Convert.ComputerToHuman=`: the same for a computer-to-human change.
    pub computer_to_human: Option<String>,
    /// `Convert.Health=`: the type to convert to; absent or `none` disables.
    pub health: Option<String>,
    /// `Convert.Health.AbovePercent=`: the exclusive lower bound of the
    /// health ratio; `-1.0` disables when the other bound is also negative.
    pub above_percent: f64,
    /// `Convert.Health.BelowPercent=`: the inclusive upper bound.
    pub below_percent: f64,
    /// `Ammo.AutoConvertType=`: the type a Foot converts to when its instance
    /// ammo enters the band; absent or `none` disables.
    pub ammo_target: Option<String>,
    /// `Ammo.AutoConvertMinimumAmount=`, default -1 (unbounded).
    pub ammo_min: i32,
    /// `Ammo.AutoConvertMaximumAmount=`, default -1 (unbounded).
    pub ammo_max: i32,
}

impl Default for PhobosConvert {
    fn default() -> Self {
        Self {
            human_to_computer: None,
            computer_to_human: None,
            health: None,
            above_percent: -1.0,
            below_percent: -1.0,
            ammo_target: None,
            ammo_min: -1,
            ammo_max: -1,
        }
    }
}

impl PhobosConvert {
    pub fn from_section(section: &IniSection) -> Self {
        let above_percent = section.read_phobos_double("Convert.Health.AbovePercent", -1.0);
        let below_percent = section.read_phobos_double("Convert.Health.BelowPercent", -1.0);
        // `Ext/TechnoType/Body.cpp:1197`: a reversed pair is not swapped; the
        // reader only warns that no conversion will occur, so both bounds keep
        // their authored values.
        Self {
            human_to_computer: section
                .read_type_name("Convert.HumanToComputer", 0x800)
                .filter(|name| !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned),
            computer_to_human: section
                .read_type_name("Convert.ComputerToHuman", 0x800)
                .filter(|name| !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned),
            // `Nullable<TechnoTypeClass*>`: a plain Find read, `none` clears.
            health: section
                .read_type_name("Convert.Health", 0x800)
                .filter(|name| !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned),
            above_percent,
            below_percent,
            ammo_target: section
                .read_type_name("Ammo.AutoConvertType", 0x800)
                .filter(|name| !name.eq_ignore_ascii_case("none"))
                .map(str::to_owned),
            ammo_min: section.read_phobos_int("Ammo.AutoConvertMinimumAmount", -1),
            ammo_max: section.read_phobos_int("Ammo.AutoConvertMaximumAmount", -1),
        }
    }

    /// Whether the health arm is configured at all: both bounds negative
    /// disables it (`Ext/Foot/Body.cpp:918-921`).
    pub fn health_enabled(&self) -> bool {
        self.health.is_some() && !(self.above_percent < 0.0 && self.below_percent < 0.0)
    }
}
