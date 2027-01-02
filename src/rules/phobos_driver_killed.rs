//! Phobos `DriverKilled.KeptPassengers=` and
//! `DriverKilled.KillPassengers=` (`Ext/TechnoType/Body.cpp:969-970`,
//! `Nullable<bool>`) over their `[CombatDamage]` globals
//! (`Ext/Rules/Body.cpp:533-534`, `Valueable<bool>`, both default `no`).
//!
//! Consumer: `Simulation::ares_replace_driver` (`TechnoExt::ApplyKillDriver`,
//! `Ext/Techno/Body.cpp:930-1017`).

use crate::rules::ini_parser::IniSection;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct PhobosDriverKilled {
    /// `DriverKilled.KeptPassengers=`: with a neutral new owner, leave every
    /// remaining passenger aboard. `None` falls back to the global.
    pub kept_passengers: Option<bool>,
    /// `DriverKilled.KillPassengers=`: destroy each departing passenger
    /// instead of attempting ejection. `None` falls back to the global.
    pub kill_passengers: Option<bool>,
}

impl PhobosDriverKilled {
    pub fn from_section(section: &IniSection) -> Self {
        Self {
            kept_passengers: section.read_phobos_nullable_bool("DriverKilled.KeptPassengers", None),
            kill_passengers: section.read_phobos_nullable_bool("DriverKilled.KillPassengers", None),
        }
    }

    pub fn kept_passengers(&self, global: bool) -> bool {
        self.kept_passengers.unwrap_or(global)
    }

    pub fn kill_passengers(&self, global: bool) -> bool {
        self.kill_passengers.unwrap_or(global)
    }
}
