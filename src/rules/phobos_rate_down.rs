//! Phobos custom Gattling rate-down rules (`Ext/TechnoType/Body.cpp`).
//!
//! These are non-native `TechnoTypeExt` values. Runtime behavior is switched
//! on by [`crate::rules::ruleset::RuleSet::phobos`], like the other Phobos
//! extension paths.

use crate::rules::ini_parser::IniSection;

/// Phobos `RateDown.*` values read from a TechnoType section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhobosRateDown {
    /// Frames after firing stops before the accumulated rate-down advances.
    /// Negative disables the decay body in the Phobos hook.
    pub delay: i32,
    /// Reset the Gattling value and stage when the target changes or is lost.
    pub reset: bool,
    /// `RateDown` replacing the stock value while ammo is at or below
    /// [`Self::cover_ammo_below`].
    pub cover_value: i32,
    /// Ammo threshold for [`Self::cover_value`]. Default `-2`.
    pub cover_ammo_below: i32,
}

impl Default for PhobosRateDown {
    fn default() -> Self {
        Self {
            delay: 0,
            reset: false,
            cover_value: 0,
            cover_ammo_below: -2,
        }
    }
}

impl PhobosRateDown {
    /// Read the four `TechnoTypeExt::LoadFromINIFile` values in source order.
    pub fn read(section: &IniSection) -> Self {
        Self {
            delay: section.read_phobos_int("RateDown.Delay", 0),
            reset: section.read_phobos_bool("RateDown.Reset", false),
            cover_value: section.read_phobos_int("RateDown.Cover.Value", 0),
            cover_ammo_below: section.read_phobos_int("RateDown.Cover.AmmoBelow", -2),
        }
    }

    /// The Phobos `DecreaseValue` / `UpdateGattlingStage` hooks both choose
    /// the cover value at `Ammo <= RateDown.Cover.AmmoBelow`, otherwise the
    /// stock `RateDown`.
    pub const fn rate_down(self, stock_rate: i32, ammo: i32) -> i32 {
        if ammo <= self.cover_ammo_below {
            self.cover_value
        } else {
            stock_rate
        }
    }
}
