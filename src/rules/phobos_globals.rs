//! `[CombatDamage]` defaults introduced by Phobos and read by this port.
//!
//! Source: Phobos b90ab4bc `src/Ext/Rules/Body.{h,cpp}` (constructor defaults
//! and `RulesExt::LoadFromINIFile`). Only keys with a stock-safe default are
//! here; the switch itself is `rules.phobos()`.

use crate::rules::ini_parser::IniFile;

/// Phobos globals consumed by shrapnel admission and targeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhobosGlobals {
    /// `Shrapnel.AffectsGround=`, default `no`: admit shrapnel when the impact
    /// cell holds no ground object (`Ext/Bullet/Hooks.cpp:276`).
    pub shrapnel_affects_ground: bool,
    /// `Shrapnel.AffectsBuildings=`, default `no`: admit shrapnel when the
    /// impact cell's first ground object is a building (`:270`).
    pub shrapnel_affects_buildings: bool,
    /// `Shrapnel.IgnoreHitBuildings=`, default `no`: a fragment does not target
    /// the same multi-cell building twice (`:348`).
    pub shrapnel_ignore_hit_buildings: bool,
    /// `Shrapnel.UseWeaponTargeting=`, default `no`: replace the ally test with
    /// the child weapon's own target eligibility (`:309`).
    pub shrapnel_use_weapon_targeting: bool,
    /// `Shrapnel.ObeyWarheadTriggerConditions=`, default **yes**
    /// (`Ext/Rules/Body.cpp:557`): a fragment hit checks the warhead's trigger
    /// conditions before detonating (`Ext/Bullet/Hooks.DetonateLogics.cpp`).
    pub shrapnel_obey_warhead_trigger_conditions: bool,
    /// `[CombatDamage] IgnoreInvokerState=`, constructor default **yes**
    /// (`Ext/Rules/Body.h:923`): with no invoker, `AffectsInvokerOnly` lets the
    /// target through unless the warhead overrides this to `no`.
    pub ignore_invoker_state: bool,
}

impl Default for PhobosGlobals {
    fn default() -> Self {
        Self {
            shrapnel_affects_ground: false,
            shrapnel_affects_buildings: false,
            shrapnel_ignore_hit_buildings: false,
            shrapnel_use_weapon_targeting: false,
            shrapnel_obey_warhead_trigger_conditions: true,
            ignore_invoker_state: true,
        }
    }
}

impl PhobosGlobals {
    /// `RulesExt::LoadFromINIFile` reads these from `[CombatDamage]`.
    pub fn from_ini(ini: &IniFile) -> Self {
        crate::rules::phobos_switch::phobos_read(|| Self::read_ini(ini))
    }

    fn read_ini(ini: &IniFile) -> Self {
        let Some(section) = ini.section("CombatDamage") else {
            return Self::default();
        };
        let defaults = Self::default();
        Self {
            shrapnel_affects_ground: section
                .read_bool("Shrapnel.AffectsGround", defaults.shrapnel_affects_ground),
            shrapnel_affects_buildings: section.read_bool(
                "Shrapnel.AffectsBuildings",
                defaults.shrapnel_affects_buildings,
            ),
            shrapnel_ignore_hit_buildings: section.read_bool(
                "Shrapnel.IgnoreHitBuildings",
                defaults.shrapnel_ignore_hit_buildings,
            ),
            shrapnel_use_weapon_targeting: section.read_bool(
                "Shrapnel.UseWeaponTargeting",
                defaults.shrapnel_use_weapon_targeting,
            ),
            shrapnel_obey_warhead_trigger_conditions: section.read_bool(
                "Shrapnel.ObeyWarheadTriggerConditions",
                defaults.shrapnel_obey_warhead_trigger_conditions,
            ),
            ignore_invoker_state: section
                .read_bool("IgnoreInvokerState", defaults.ignore_invoker_state),
        }
    }
}
