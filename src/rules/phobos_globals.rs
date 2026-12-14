//! Phobos global defaults introduced by this port.
//!
//! Source: Phobos b90ab4bc `src/Ext/Rules/Body.{h,cpp}` (constructor defaults
//! and `RulesExt::LoadFromINIFile`). Only keys with a stock-safe default are
//! here; the switch itself is `rules.phobos()`.

use std::hash::{Hash, Hasher};

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::ini_value::PartialIntPair;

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
    /// `[AudioVisual] LaserPositionUpdate.StopOnFirerConvert=`, constructor
    /// default **no**: a tracked laser stops following a firer whose type
    /// changes while this is set (`Ext/Rules/Body.cpp:279`).
    pub laser_position_update_stop_on_firer_convert: bool,
    /// `[General] AllowBeaconHotKeyInSinglePlayer=`, constructor default **no**
    /// (`Ext/Rules/Body.h:1050`): the PlaceBeacon key also enters the mode in
    /// campaign and skirmish games (`Ext/Beacon/Hooks.cpp`: hook
    /// `0x5370A0` skips the GameMode test and resumes at `0x5370AE`).
    pub allow_beacon_hot_key_in_single_player: bool,
    /// `[General] AutoRemoveEarliestBeacon=`, constructor default **no**
    /// (`Ext/Rules/Body.h:1048`): placing a fourth beacon removes the oldest
    /// one instead of refusing (`Ext/House/Hooks.cpp`: the
    /// `BeaconsPlacedOrder` hooks and `0x4AC9B2`).
    pub auto_remove_earliest_beacon: bool,
    /// `[General] BuildingGuardRetryDelay=`, constructor default unset
    /// (`Ext/Rules/Body.cpp:579`): the armed building `Mission_Guard` retry in
    /// frames, a single value or a two-value range. A BuildingType's
    /// `GuardRetryDelay=` wins.
    pub building_guard_retry_delay: Option<PartialIntPair>,
    /// `[General] DestroyAnim.Random=`, constructor default **yes**
    /// (`Ext/Rules/Body.cpp:222`, `Body.h:681`): a destroyed unit's
    /// `DestroyAnim=` list takes a random entry; `no` selects by facing.
    /// A TechnoType's `DestroyAnim.Random` overrides this.
    pub destroy_anim_random: bool,
    /// `[General] TypeSelectUseIFVMode=`, constructor default **no**
    /// (`Ext/Rules/Body.h`): a Gunner unit's type-select key includes its
    /// current weapon mode. The player's `[Phobos] TypeSelectUseIFVMode`
    /// switch must also be on for the mode to become the default group;
    /// explicit `WeaponGroupAsN` labels still separate modes.
    pub type_select_use_ifv_mode: bool,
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
            laser_position_update_stop_on_firer_convert: false,
            allow_beacon_hot_key_in_single_player: false,
            auto_remove_earliest_beacon: false,
            building_guard_retry_delay: None,
            destroy_anim_random: true,
            type_select_use_ifv_mode: false,
        }
    }
}

impl PhobosGlobals {
    /// `RulesExt::LoadFromINIFile` reads these from `[General]`,
    /// `[CombatDamage]` and `[AudioVisual]`.
    pub fn from_ini(ini: &IniFile) -> Self {
        crate::rules::phobos_switch::phobos_read(|| Self::read_ini(ini))
    }

    fn read_ini(ini: &IniFile) -> Self {
        let defaults = Self::default();
        let combat = ini.section("CombatDamage");
        let audio = ini.section("AudioVisual");
        let general = ini.section("General");
        Self {
            shrapnel_affects_ground: combat.map_or(defaults.shrapnel_affects_ground, |section| {
                section.read_bool("Shrapnel.AffectsGround", defaults.shrapnel_affects_ground)
            }),
            shrapnel_affects_buildings: combat.map_or(
                defaults.shrapnel_affects_buildings,
                |section| {
                    section.read_bool(
                        "Shrapnel.AffectsBuildings",
                        defaults.shrapnel_affects_buildings,
                    )
                },
            ),
            shrapnel_ignore_hit_buildings: combat.map_or(
                defaults.shrapnel_ignore_hit_buildings,
                |section| {
                    section.read_bool(
                        "Shrapnel.IgnoreHitBuildings",
                        defaults.shrapnel_ignore_hit_buildings,
                    )
                },
            ),
            shrapnel_use_weapon_targeting: combat.map_or(
                defaults.shrapnel_use_weapon_targeting,
                |section| {
                    section.read_bool(
                        "Shrapnel.UseWeaponTargeting",
                        defaults.shrapnel_use_weapon_targeting,
                    )
                },
            ),
            shrapnel_obey_warhead_trigger_conditions: combat.map_or(
                defaults.shrapnel_obey_warhead_trigger_conditions,
                |section| {
                    section.read_bool(
                        "Shrapnel.ObeyWarheadTriggerConditions",
                        defaults.shrapnel_obey_warhead_trigger_conditions,
                    )
                },
            ),
            ignore_invoker_state: combat.map_or(defaults.ignore_invoker_state, |section| {
                section.read_bool("IgnoreInvokerState", defaults.ignore_invoker_state)
            }),
            laser_position_update_stop_on_firer_convert: audio.map_or(
                defaults.laser_position_update_stop_on_firer_convert,
                |section| {
                    section.read_bool(
                        "LaserPositionUpdate.StopOnFirerConvert",
                        defaults.laser_position_update_stop_on_firer_convert,
                    )
                },
            ),
            allow_beacon_hot_key_in_single_player: general.map_or(
                defaults.allow_beacon_hot_key_in_single_player,
                |section| {
                    section.read_bool(
                        "AllowBeaconHotKeyInSinglePlayer",
                        defaults.allow_beacon_hot_key_in_single_player,
                    )
                },
            ),
            auto_remove_earliest_beacon: general.map_or(
                defaults.auto_remove_earliest_beacon,
                |section| {
                    section.read_bool(
                        "AutoRemoveEarliestBeacon",
                        defaults.auto_remove_earliest_beacon,
                    )
                },
            ),
            building_guard_retry_delay: general.map_or(
                defaults.building_guard_retry_delay,
                |section| {
                    section.read_phobos_nullable_partial_int_pair(
                        "BuildingGuardRetryDelay",
                        defaults.building_guard_retry_delay,
                    )
                },
            ),
            destroy_anim_random: general.map_or(defaults.destroy_anim_random, |section| {
                section.read_bool("DestroyAnim.Random", defaults.destroy_anim_random)
            }),
            type_select_use_ifv_mode: general.map_or(
                defaults.type_select_use_ifv_mode,
                |section| {
                    section.read_bool("TypeSelectUseIFVMode", defaults.type_select_use_ifv_mode)
                },
            ),
        }
    }

    /// The fields of the legacy `phobos-globals-v3` digest, in the order
    /// `derive(Hash)` uses before `BuildingGuardRetryDelay` existed: a game
    /// that leaves the key unset keeps the old digest. The retry delay gets
    /// its own block.
    pub(crate) fn hash_legacy<H: Hasher>(&self, state: &mut H) {
        self.shrapnel_affects_ground.hash(state);
        self.shrapnel_affects_buildings.hash(state);
        self.shrapnel_ignore_hit_buildings.hash(state);
        self.shrapnel_use_weapon_targeting.hash(state);
        self.shrapnel_obey_warhead_trigger_conditions.hash(state);
        self.ignore_invoker_state.hash(state);
        self.laser_position_update_stop_on_firer_convert.hash(state);
        self.allow_beacon_hot_key_in_single_player.hash(state);
        self.auto_remove_earliest_beacon.hash(state);
        self.destroy_anim_random.hash(state);
        self.type_select_use_ifv_mode.hash(state);
    }

    /// Whether the gameplay inputs in the legacy `phobos-globals-v3` block
    /// differ from their defaults. `TypeSelectUseIFVMode` is a client input
    /// switch, and `BuildingGuardRetryDelay` has its own digest block; the
    /// legacy hash leaves both out so a game without them keeps the old digest.
    pub(crate) fn rules_digest_default(&self) -> bool {
        let mut gameplay = *self;
        gameplay.type_select_use_ifv_mode = false;
        gameplay.building_guard_retry_delay = None;
        let mut defaults = Self::default();
        defaults.type_select_use_ifv_mode = false;
        defaults.building_guard_retry_delay = None;
        gameplay == defaults
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::PhobosGlobals;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn building_guard_retry_delay_reads_single_and_range() {
        use crate::rules::ini_parser::ini_value::PartialIntPair;

        let read = |value: &str| {
            PhobosGlobals::from_ini(&IniFile::from_str(&format!(
                "[General]\nBuildingGuardRetryDelay={value}\n"
            )))
            .building_guard_retry_delay
        };
        assert_eq!(read(""), None, "an absent key leaves the stock delay");
        assert_eq!(
            read("5"),
            Some(PartialIntPair {
                low: 5,
                high: 0,
                values: 1,
            })
        );
        assert_eq!(
            read("5,9"),
            Some(PartialIntPair {
                low: 5,
                high: 9,
                values: 2,
            })
        );
    }

    #[test]
    fn audio_visual_stop_on_firer_convert_reads_independently() {
        let audio_only =
            IniFile::from_str("[AudioVisual]\nLaserPositionUpdate.StopOnFirerConvert=yes\n");
        assert!(
            PhobosGlobals::from_ini(&audio_only).laser_position_update_stop_on_firer_convert,
            "the AudioVisual key does not require a CombatDamage section"
        );

        let both = IniFile::from_str(
            "[CombatDamage]\nShrapnel.AffectsGround=yes\n\
             [AudioVisual]\nLaserPositionUpdate.StopOnFirerConvert=yes\n",
        );
        let globals = PhobosGlobals::from_ini(&both);
        assert!(globals.shrapnel_affects_ground);
        assert!(globals.laser_position_update_stop_on_firer_convert);
    }

    #[test]
    fn general_beacon_keys_default_off_and_read_independently() {
        let plain = IniFile::from_str("[General]\nPhobos=yes\n");
        let globals = PhobosGlobals::from_ini(&plain);
        assert!(!globals.allow_beacon_hot_key_in_single_player);
        assert!(!globals.auto_remove_earliest_beacon);

        let hotkey = IniFile::from_str("[General]\nAllowBeaconHotKeyInSinglePlayer=yes\n");
        let globals = PhobosGlobals::from_ini(&hotkey);
        assert!(globals.allow_beacon_hot_key_in_single_player);
        assert!(
            !globals.auto_remove_earliest_beacon,
            "each [General] key reads on its own"
        );

        let removal = IniFile::from_str("[General]\nAutoRemoveEarliestBeacon=yes\n");
        let globals = PhobosGlobals::from_ini(&removal);
        assert!(globals.auto_remove_earliest_beacon);
        assert!(!globals.allow_beacon_hot_key_in_single_player);
    }

    #[test]
    fn general_destroy_anim_random_reads_independently() {
        let no = IniFile::from_str("[General]\nDestroyAnim.Random=no\n");
        assert!(!PhobosGlobals::from_ini(&no).destroy_anim_random);
        let yes = IniFile::from_str("[General]\nDestroyAnim.Random=yes\n");
        assert!(PhobosGlobals::from_ini(&yes).destroy_anim_random);
        assert!(
            PhobosGlobals::from_ini(&IniFile::from_str("")).destroy_anim_random,
            "the constructor default is yes"
        );
    }

    #[test]
    fn general_type_select_use_ifv_mode_defaults_off() {
        let plain = IniFile::from_str("[General]\nPhobos=yes\n");
        assert!(!PhobosGlobals::from_ini(&plain).type_select_use_ifv_mode);

        let yes = IniFile::from_str("[General]\nTypeSelectUseIFVMode=yes\n");
        assert!(PhobosGlobals::from_ini(&yes).type_select_use_ifv_mode);

        let no = IniFile::from_str("[General]\nTypeSelectUseIFVMode=no\n");
        assert!(!PhobosGlobals::from_ini(&no).type_select_use_ifv_mode);
    }
}
