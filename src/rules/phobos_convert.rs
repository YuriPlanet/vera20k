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
//!   `Valueable<TechnoTypeClass*>`: `none`/`<none>` clears the pointer, a
//!   valid name resolves against the types registered at that Rules pass, and
//!   an unknown name or `<default>` retains the earlier value.
//!
//! - `Convert.Health=` is `Nullable<TechnoTypeClass*>`: `<default>`,
//!   `none`/`<none>` or a blank value clears it, a valid name resolves against
//!   the types registered at that Rules pass, and an unknown name retains the
//!   earlier value. The bounds default to `-1.0`; both negative disables the
//!   arm, and a reversed pair is stored unchanged (native only warns) so the
//!   threshold can never be met.
//! - `Ammo.AutoConvertType=` is `Nullable<TechnoTypeClass*>` with the same
//!   clearing and retention rules. Both amounts default to `-1` (unbounded);
//!   both negative disables the arm, and a reversed pair is an empty band.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependency on sim/, render/, ui/, etc.

use crate::rules::ini_parser::{IniSection, is_native_none_type_name};
use crate::rules::phobos_switch::phobos_read;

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
            // The pointer fields are replaced per Rules pass by
            // `PhobosConvertTargets::apply_pass`; the raw names here remain
            // for direct section readers and the switch's key scan.
            human_to_computer: section
                .read_type_name("Convert.HumanToComputer", 0x800)
                .map(str::to_owned),
            computer_to_human: section
                .read_type_name("Convert.ComputerToHuman", 0x800)
                .map(str::to_owned),
            health: section
                .read_type_name("Convert.Health", 0x800)
                .map(str::to_owned),
            above_percent,
            below_percent,
            ammo_target: section
                .read_type_name("Ammo.AutoConvertType", 0x800)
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

/// Resolved `TechnoTypeClass*` targets retained across the ordered Rules
/// passes. `Valueable` clears on `none`/`<none>` and keeps the previous
/// pointer on an unknown name or `<default>`; `Nullable` also clears on
/// `<default>` and keeps the previous pointer on an unknown name.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PhobosConvertTargets {
    #[serde(default)]
    pub human_to_computer: Option<String>,
    #[serde(default)]
    pub computer_to_human: Option<String>,
    #[serde(default)]
    pub health: Option<String>,
    #[serde(default)]
    pub ammo_target: Option<String>,
}

impl PhobosConvertTargets {
    /// One raw Rules pass (`Ext/TechnoType/Body.cpp` reads the four pointers
    /// through `Valueable`/`Nullable` while the pass's type registry is live).
    pub fn apply_pass(
        &mut self,
        section: &IniSection,
        mut find: impl FnMut(&str) -> Option<String>,
    ) {
        phobos_read(|| {
            let current = self.human_to_computer.take();
            self.human_to_computer =
                read_valueable_target(section, "Convert.HumanToComputer", current, &mut find);
            let current = self.computer_to_human.take();
            self.computer_to_human =
                read_valueable_target(section, "Convert.ComputerToHuman", current, &mut find);
            let current = self.health.take();
            self.health = read_nullable_target(section, "Convert.Health", current, &mut find);
            let current = self.ammo_target.take();
            self.ammo_target =
                read_nullable_target(section, "Ammo.AutoConvertType", current, &mut find);
        });
    }
}

fn read_valueable_target(
    section: &IniSection,
    key: &str,
    current: Option<String>,
    find: &mut impl FnMut(&str) -> Option<String>,
) -> Option<String> {
    let Some(name) = section.read_name(key, 0x800) else {
        return current;
    };
    if let Some(target) = find(name) {
        Some(target)
    } else if is_native_none_type_name(name) {
        None
    } else {
        current
    }
}

fn read_nullable_target(
    section: &IniSection,
    key: &str,
    current: Option<String>,
    find: &mut impl FnMut(&str) -> Option<String>,
) -> Option<String> {
    let Some(name) = section.read_name(key, 0x800) else {
        return current;
    };
    if name.eq_ignore_ascii_case("<default>") || is_native_none_type_name(name) {
        None
    } else if let Some(target) = find(name) {
        Some(target)
    } else {
        current
    }
}
