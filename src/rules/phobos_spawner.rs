// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Phobos Spawner / Spawns / Aircraft image extensions.
//!
//! Source: Phobos b90ab4bc `src/Ext/TechnoType/Body.cpp:793..803,1176..1187`,
//! `src/Ext/AircraftType/Body.cpp:42..43` and `src/Ext/Rules/Body.cpp:210..214`.

use crate::rules::object_type::ObjectType;
use crate::rules::phobos_globals::PhobosGlobals;
use crate::rules::superweapon_type::TechnoTypeReference;
use serde::{Deserialize, Serialize};

/// Per-TechnoType Phobos Spawner keys and the aircraft damaged-image models.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PhobosSpawnerRules {
    /// `Spawner.LimitRange=`, default no: clear the spawn manager target when
    /// the parent distance to it exceeds the spawner weapon range.
    pub limit_range: bool,
    /// `Spawner.ExtraLimitRange=`, cells added to that weapon range.
    pub extra_limit_range: i32,
    /// `Spawner.DelayFrames=`, nullable; unset keeps the native 9 (missile
    /// parent) or 20 frame launch delay.
    pub delay_frames: Option<i32>,
    /// `Spawner.AttackImmediately=`, nullable global fallback (`no`).
    pub attack_immediately: Option<bool>,
    /// `Spawner.UseTurretFacing=`, nullable global fallback (`no`).
    pub use_turret_facing: Option<bool>,
    /// `Spawner.RecycleRange=`, nullable leptons; unset uses the global
    /// (`-1` leptons).
    pub recycle_range: Option<i32>,
    /// `Spawner.RecycleAnim=`: resolved AnimType IDs, in authored order.
    pub recycle_anim: Vec<String>,
    /// `Spawner.RecycleCoord=`: Forward, Lateral, Height.
    pub recycle_coord: [i32; 3],
    /// `Spawner.RecycleOnTurret=`, nullable global fallback (`no`).
    pub recycle_on_turret: Option<bool>,
    /// `Promote.IncludeSpawns=`, nullable global fallback (`no`).
    pub promote_include_spawns: Option<bool>,
    /// `Spawns.Queue=`: resolved AircraftType IDs, in queue order.
    pub spawns_queue: Vec<String>,
    /// `InitialSpawnsNumber=`, nullable; unset uses `SpawnsNumber`.
    pub initial_spawns_number: Option<i32>,
    /// `Image.ConditionYellow=`: resolved TechnoType shown while yellow.
    pub image_condition_yellow: Option<TechnoTypeReference>,
    /// `Image.ConditionRed=`: resolved TechnoType shown while red.
    pub image_condition_red: Option<TechnoTypeReference>,
    /// AircraftType `Missile.Cruise=` (default no; requires
    /// `Missile.Custom=yes`).
    pub missile_cruise: bool,
    /// AircraftType `Missile.TakeOffSeparation=` (default 24 frames).
    pub missile_take_off_separation: i32,
    /// AircraftType `Missile.TakeOffAnim=`: Phobos reads the same key as
    /// Ares, seeded with `V3TAKOFF`; an unrecognised non-blank name keeps
    /// that seed and none/blank clears it.
    pub missile_take_off_anim: MissileTakeOffAnimRule,
}

/// The Phobos `AircraftTypeExt::Missile_TakeOffAnim` value after INI reading.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MissileTakeOffAnimRule {
    /// Key absent or an unrecognised non-blank name: the `V3TAKOFF` seed.
    #[default]
    Default,
    /// Blank or `none`/`<none>`/`<default>`: the pointer is cleared.
    None,
    /// A named AnimType, resolved when the type is used.
    Named(String),
}

impl Default for PhobosSpawnerRules {
    fn default() -> Self {
        Self {
            limit_range: false,
            extra_limit_range: 0,
            delay_frames: None,
            attack_immediately: None,
            use_turret_facing: None,
            recycle_range: None,
            recycle_anim: Vec::new(),
            recycle_coord: [0, 0, 0],
            recycle_on_turret: None,
            promote_include_spawns: None,
            spawns_queue: Vec::new(),
            initial_spawns_number: None,
            image_condition_yellow: None,
            image_condition_red: None,
            missile_cruise: false,
            missile_take_off_separation: 24,
            missile_take_off_anim: MissileTakeOffAnimRule::Default,
        }
    }
}

impl PhobosSpawnerRules {
    pub fn delay_frames(&self, missle_parent: bool) -> i32 {
        self.delay_frames
            .unwrap_or(if missle_parent { 9 } else { 20 })
    }

    pub fn attack_immediately(&self, globals: &PhobosGlobals) -> bool {
        self.attack_immediately
            .unwrap_or(globals.spawner_attack_immediately)
    }

    pub fn use_turret_facing(&self, globals: &PhobosGlobals) -> bool {
        self.use_turret_facing
            .unwrap_or(globals.spawner_use_turret_facing)
    }

    pub fn recycle_range(&self, globals: &PhobosGlobals) -> i32 {
        self.recycle_range.unwrap_or(globals.spawner_recycle_range)
    }

    pub fn recycle_on_turret(&self, globals: &PhobosGlobals) -> bool {
        self.recycle_on_turret
            .unwrap_or(globals.spawner_recycle_on_turret)
    }

    pub fn promote_include_spawns(&self, globals: &PhobosGlobals) -> bool {
        self.promote_include_spawns
            .unwrap_or(globals.promote_include_spawns)
    }

    pub fn initial_spawns_number(&self, spawns_number: i32) -> i32 {
        self.initial_spawns_number.unwrap_or(spawns_number)
    }

    pub fn has_recycle_coord(&self) -> bool {
        self.recycle_coord != [0, 0, 0]
    }

    /// Resolve Phobos `AircraftTypeExt::Missile_TakeOffAnim`. The class
    /// seeds `AnimTypeClass::Find("V3TAKOFF")` before INI reading; an absent
    /// or unknown non-blank key keeps that pointer, while `none`/blank clears
    /// it (`Utilities/TemplateDef.h` `detail::read`).
    pub fn missile_take_off_anim<'a>(
        &'a self,
        rules: &'a crate::rules::ruleset::RuleSet,
    ) -> Option<&'a str> {
        let default = rules.has_anim_type("V3TAKOFF").then_some("V3TAKOFF");
        match &self.missile_take_off_anim {
            MissileTakeOffAnimRule::Default => default,
            MissileTakeOffAnimRule::None => None,
            MissileTakeOffAnimRule::Named(name) => {
                if rules.has_anim_type(name) {
                    Some(name.as_str())
                } else {
                    default
                }
            }
        }
    }

    /// Resolve the spawner type's image override for a health condition.
    /// Phobos `AircraftExt::GetAircraftTypeExtra`: red takes red, else yellow,
    /// else the original; yellow takes yellow, else the original.
    pub fn image_type(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
        base: &ObjectType,
        red: bool,
        yellow: bool,
    ) -> TechnoTypeReference {
        let own = TechnoTypeReference {
            category: base.category,
            id: base.id.clone(),
        };
        let pick = |reference: &Option<TechnoTypeReference>| {
            reference.as_ref().and_then(|reference| {
                (reference.category == crate::rules::object_type::ObjectCategory::Aircraft
                    && reference.category == base.category
                    && rules
                        .object_in_category(reference.category, &reference.id)
                        .is_some())
                .then(|| reference.clone())
            })
        };
        if red {
            pick(&self.image_condition_red)
                .or_else(|| pick(&self.image_condition_yellow))
                .unwrap_or(own)
        } else if yellow {
            pick(&self.image_condition_yellow).unwrap_or(own)
        } else {
            own
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    fn aircraft_ini(hornet_keys: &str) -> IniFile {
        IniFile::from_str(&format!(
            "[General]\nDamageFireTypes=\n\
             [AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n\
             [InfantryTypes]\n\
             [VehicleTypes]\n0=GROUND\n\
             [AircraftTypes]\n0=HORNET\n1=YELLOW\n2=RED\n\
             [BuildingTypes]\n\
             [Animations]\n0=V3TAKOFF\n1=CUSTOM\n\
             [Weapons]\n\
             [HORNET]\nStrength=200\nArmor=light\nSpeed=14\nSight=8\n{hornet_keys}\
             [YELLOW]\nStrength=200\nArmor=light\nSpeed=14\nSight=8\n\
             [RED]\nStrength=200\nArmor=light\nSpeed=14\nSight=8\n\
             [GROUND]\nStrength=100\n",
        ))
    }

    fn parse(ini: &IniFile) -> RuleSet {
        RuleSet::from_ini_with_fixed_art_for_test(ini, &IniFile::from_str(""))
            .expect("aircraft rules parse")
    }

    #[test]
    fn image_condition_models_pick_aircraft_and_fall_back_to_yellow() {
        let rules = parse(&aircraft_ini(
            "Image.ConditionYellow=YELLOW\nImage.ConditionRed=RED\n",
        ));
        assert!(rules.phobos());
        let hornet = rules.object("HORNET").expect("HORNET");
        let spawner = &hornet.phobos_spawner;
        assert_eq!(spawner.image_type(&rules, hornet, true, false).id, "RED");
        assert_eq!(spawner.image_type(&rules, hornet, false, true).id, "YELLOW");
        assert_eq!(spawner.image_type(&rules, hornet, true, true).id, "RED");
        assert_eq!(
            spawner.image_type(&rules, hornet, false, false).id,
            "HORNET"
        );

        let rules = parse(&aircraft_ini(
            "Image.ConditionYellow=YELLOW\nImage.ConditionRed=GROUND\n",
        ));
        let hornet = rules.object("HORNET").expect("HORNET");
        assert_eq!(
            hornet
                .phobos_spawner
                .image_type(&rules, hornet, true, false)
                .id,
            "YELLOW",
            "a non-Aircraft condition model is ignored and red falls back to yellow"
        );
    }

    #[test]
    fn missile_cruise_needs_custom_while_takeoff_separation_reads_directly() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = parse(&aircraft_ini(
            "Missile.Custom=yes\nMissile.Cruise=yes\nMissile.TakeOffSeparation=7\n",
        ));
        assert!(rules.ares(), "Missile.Custom is an Ares key");
        assert!(rules.phobos());
        let hornet = rules.object("HORNET").expect("HORNET");
        assert!(hornet.phobos_spawner.missile_cruise);
        assert_eq!(hornet.phobos_spawner.missile_take_off_separation, 7);
        assert!(
            rules.ares_custom_missile("HORNET"),
            "Missile.Custom marks HORNET as a custom missile"
        );

        let rules = parse(&aircraft_ini(
            "Missile.Cruise=yes\nMissile.TakeOffSeparation=5\n",
        ));
        let hornet = rules.object("HORNET").expect("HORNET");
        assert!(
            hornet.phobos_spawner.missile_cruise,
            "the raw Missile.Cruise key still reads"
        );
        assert!(
            !rules.ares_custom_missile("HORNET"),
            "the runtime cruise path requires Missile.Custom=yes"
        );
        assert_eq!(
            hornet.phobos_spawner.missile_take_off_separation, 5,
            "Missile.TakeOffSeparation does not require Missile.Custom"
        );
    }

    #[test]
    fn missile_take_off_anim_reads_phobos_value_with_v3takeoff_fallback() {
        let rules = parse(&aircraft_ini("Spawner.LimitRange=no\n"));
        assert!(rules.phobos());
        let hornet = rules.object("HORNET").expect("HORNET");
        assert_eq!(
            hornet.phobos_spawner.missile_take_off_anim(&rules),
            Some("V3TAKOFF"),
            "absent key keeps the Initialize seed"
        );
        assert_eq!(
            rules.rocket_type_ext("HORNET").phobos_takeoff_anim,
            Some(Some("V3TAKOFF")),
            "Phobos reads its own takeoff animation without Ares or Missile.Custom"
        );

        let rules = parse(&aircraft_ini("Missile.TakeOffAnim=CUSTOM\n"));
        let hornet = rules.object("HORNET").expect("HORNET");
        assert_eq!(
            hornet.phobos_spawner.missile_take_off_anim(&rules),
            Some("CUSTOM")
        );

        let rules = parse(&aircraft_ini("Missile.TakeOffAnim=MISSING\n"));
        let hornet = rules.object("HORNET").expect("HORNET");
        assert_eq!(
            hornet.phobos_spawner.missile_take_off_anim(&rules),
            Some("V3TAKOFF"),
            "an unknown non-blank name keeps the previous V3TAKOFF pointer"
        );

        let rules = parse(&aircraft_ini("Missile.TakeOffAnim=<none>\n"));
        let hornet = rules.object("HORNET").expect("HORNET");
        assert_eq!(
            hornet.phobos_spawner.missile_take_off_anim(&rules),
            None,
            "none/blank clears the takeoff animation"
        );
    }
}
