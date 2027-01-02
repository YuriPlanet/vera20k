//! Phobos global defaults introduced by this port.
//!
//! Source: Phobos b90ab4bc `src/Ext/Rules/Body.{h,cpp}` (constructor defaults
//! and `RulesExt::LoadFromINIFile`). Only keys with a stock-safe default are
//! here; the switch itself is `rules.phobos()`.

use std::hash::{Hash, Hasher};

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::ini_value::PartialIntPair;
use crate::rules::phobos_shields::AffectedHouse;
use crate::util::native_x87::NativeF64Bits;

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
    /// `[General] AmbientDamage.IgnoreTarget=`, constructor default **no**
    /// (`Ext/Rules/Body.h:187`, read at `Body.cpp:271`): ambient damage skips
    /// the weapon's main target unless a weapon sets
    /// `AmbientDamage.IgnoreTarget=` itself (`Ext/Techno/Hooks.WeaponEffects.cpp`,
    /// hooks `0x70C862`/`0x70CA8B`/`0x75F415`).
    pub ambient_damage_ignore_target: bool,
    /// `[AudioVisual] FiringAnim.Update=`, constructor default **no**
    /// (`Ext/Rules/Body.h:430,989`): a firing anim (`Weapon.Anim=`) follows
    /// its owner's facing and muzzle each frame (`Ext/Anim/Body.cpp:72`, hook
    /// `0x423B95`). A WeaponType's `Anim.Update` overrides this.
    pub firing_anim_update: bool,
    /// `[AudioVisual] LaserZAdjust=`, constructor default `0`
    /// (`Ext/Rules/Body.h:196,736`): leptons added to a weapon laser's
    /// ZAdjust at `0x6FD3FD` (`Misc/Hooks.LaserDraw.cpp:60`). A WeaponType's
    /// `LaserZAdjust` overrides this. Prism support beams do not read it.
    pub laser_z_adjust: i32,
    /// `[General] BuildLimitGroup.ContentIfAnyMatch=`, default false: with
    /// per-type group limits, any member reaching its limit blocks the whole
    /// group. A TechnoType's `BuildLimitGroup.ContentIfAnyMatch` overrides it.
    pub build_limit_group_content_if_any_match: bool,
    /// `[General] BuildLimitGroup.NotBuildableIfQueueMatch=`, default false:
    /// a group's queued orders count toward its limit and are dropped once the
    /// group stops production. A TechnoType's own key overrides it.
    pub build_limit_group_not_buildable_if_queue_match: bool,
    /// `[CombatDamage] AllowBerzerkOnAllies=`, constructor default **no**
    /// (`Ext/Rules/Body.h:867-868`, read at `Body.cpp:425-426`): a
    /// `Psychedelic=yes` warhead may berserk allied targets after Phobos
    /// removes vanilla's hard-coded ally rejection (`Ext/Techno/ReceiveDamage`
    /// hook `0x701D2E`). `AffectsAllies=no` still filters the target first.
    pub allow_berzerk_on_allies: bool,
    /// `[CombatDamage] BerzerkMission=` (`Valueable<Mission>`, constructor
    /// `Hunt`, `Ext/Rules/Body.cpp:615`, `Body.h:513,1010`): the mission the
    /// berserk onset queues instead of stock's hard-coded Hunt.
    pub berzerk_mission: crate::rules::mission_data::MissionType,
    /// `[CombatDamage] BerzerkTargeting=`, constructor default **all**
    /// (`Ext/Rules/Body.h:846`, read at `Body.cpp:420`): a berserk firer may
    /// target only the houses this `AffectedHouse` admits
    /// (`Ext/Techno/Hooks.Firing.cpp:370`).
    pub berzerk_targeting: AffectedHouse,
    /// `[General] ForceWeapon.InRange.TechnoOnly=`, constructor default **yes**
    /// (`Ext/Rules/Body.cpp:233`, `Body.h:696`): InRange force-weapon lists
    /// apply to Techno targets only unless set to `no`.
    pub force_weapon_in_range_techno_only: bool,
    /// `[General] ForceWeapon.InRange.ApplyRangeModifiers=`, constructor
    /// default **no** (`Body.cpp:234`, `Body.h:697`): InRange force-weapon
    /// range checks apply `GetRangeWithModifiers`.
    pub force_weapon_in_range_apply_range_modifiers: bool,
    /// `[General] ForceAAWeapon.InRange.ApplyRangeModifiers=`, constructor
    /// default **no** (`Body.cpp:235`, `Body.h:698`).
    pub force_aa_weapon_in_range_apply_range_modifiers: bool,
    /// `[CombatDamage] AllowWeaponSelectAgainstWalls=`, constructor default
    /// **no** (`Ext/Rules/Body.h:175,720`, read at `Body.cpp:259`): when on,
    /// a type other than a non-Gattling turret (`TurretCount > 0 &&
    /// !IsGattling`) may select its secondary weapon against an intact wall
    /// (`Ext/Techno/WeaponHelpers.cpp:169..230`); Gattling types are not
    /// excluded. When off, `GetWeaponIndexAgainstWall` still returns the
    /// current weapon index. A TechnoType's `AllowWeaponSelectAgainstWalls`
    /// overrides this.
    pub allow_weapon_select_against_walls: bool,
    /// `[General] VeteranRange=`, constructor default `1.0`
    /// (`Ext/Rules/Body.h:297,830`, read at `Body.cpp:394`): the range
    /// multiplier a veteran or elite firer applies when its Phobos rank
    /// abilities include `RANGE` (`Ext/WeaponType/Body.cpp:424..468`). A
    /// TechnoType's `VeteranRange` overrides this.
    pub veteran_range: NativeF64Bits,
    /// `[General] ReloadInTransport=`, default **no**: a passenger that sets
    /// it reloads inside a transport (`Ext/Scenario/Body.cpp:112-121`).
    pub reload_in_transport: bool,
    /// `[General] OpenTopped.IgnoreRangefinding=`, default **no**: an
    /// open-topped transport does not cap its rangefinding by its passengers.
    pub open_topped_ignore_rangefinding: bool,
    /// `[General] OpenTopped.AllowFiringIfDeactivated=`, default **yes**.
    pub open_topped_allow_firing_if_deactivated: bool,
    /// `[General] OpenTopped.AllowFiringIfAttackedByLocomotor=`, default **yes**.
    pub open_topped_allow_firing_if_attacked_by_locomotor: bool,
    /// `[General] OpenTopped.ShareTransportTarget=`, default **yes**.
    pub open_topped_share_transport_target: bool,
    /// `[General] OpenTopped.DecloakToFire=`, `RulesExt` constructor default
    /// **no** (`Ext/Rules/Body.h:897`; Phobos docs list `true` but the
    /// constructor value governs the running game).
    pub open_topped_decloak_to_fire: bool,
    /// `[General] OpenTopped.FireWhileMoving=`, default **yes**.
    pub open_topped_fire_while_moving: bool,
    /// `[General] OpenTopped.FireWhileMoving.BasedOnDestination=`, default
    /// **no**.
    pub open_topped_fire_while_moving_based_on_destination: bool,
    /// `[General] OpenTransport.FireWhileMoving=`, default **yes**.
    pub open_transport_fire_while_moving: bool,
    /// `[General] Passengers.SyncOwner=`, default **no**.
    pub passengers_sync_owner: bool,
    /// `[General] Passengers.SyncOwner.RevertOnExit=`, default **yes**.
    pub passengers_sync_owner_revert_on_exit: bool,
    /// `[General] AutoTarget.NoThreatBuildings=`, default **no**: a human
    /// scanner may auto-target an enemy building that is unarmed or poses no
    /// threat (`Ext/Rules/Body.cpp:517`, `Ext/Techno/Hooks.cpp:1850-1852`).
    /// A weapon's `AttackNoThreatBuildings=` overrides it.
    pub auto_target_no_threat_buildings: bool,
    /// `[General] AutoTargetAI.NoThreatBuildings=`, default **yes**: the
    /// computer half of the same gate (`Ext/Rules/Body.cpp:518`).
    pub auto_target_ai_no_threat_buildings: bool,
    /// `[General] NoRearm.UnderEMP=` and the three companion globals, default
    /// `no` (`Ext/Rules/Body.cpp:383-386`, constructors `Body.h:804-807`):
    /// fallback values for the `NoRearm.*` / `NoReload.*` type keys.
    pub no_rearm_under_emp: bool,
    pub no_rearm_temporal: bool,
    pub no_reload_under_emp: bool,
    pub no_reload_temporal: bool,
    /// `[General] RecountBurst=`, default `no` (`Ext/Rules/Body.cpp:382`,
    /// constructor `Ext/Rules/Body.h:803`): a weapon change or an idle timeout
    /// recounts the retained burst index and re-arms the shot.
    pub recount_burst: bool,
    /// `[General] VeteranReload=`, default **1.0**
    /// (`Ext/Rules/Body.cpp:388`, `Ext/Rules/Body.h:808`): reload duration
    /// multiplier for a promoted object holding the `RELOAD` ability.
    pub veteran_reload: NativeF64Bits,
    /// `[General] VeteranEmptyReload=`, default unset
    /// (`Ext/Rules/Body.cpp:389`, `Ext/Rules/Body.h:809`): the empty-clip
    /// multiplier, falling back to `VeteranReload` when unset.
    pub veteran_empty_reload: Option<NativeF64Bits>,
    /// `[CombatDamage] DriverKilled.KeptPassengers=` / `.KillPassengers=`,
    /// default `no` (`Ext/Rules/Body.cpp:533-534`): fallbacks for unset type
    /// keys.
    pub driver_killed_kept_passengers: bool,
    pub driver_killed_kill_passengers: bool,
    /// `[AudioVisual] IsVoiceCreatedGlobal=`, default `no`
    /// (`Ext/Rules/Body.cpp:306`, constructor `Ext/Rules/Body.h:738`): a
    /// produced object speaks its `VoiceCreated=` through `QueueVoice`
    /// instead of the positional `VocClass::PlayAt`, and the hook suppresses
    /// the stock `EVA_UnitReady` line.
    pub is_voice_created_global: bool,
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
            ambient_damage_ignore_target: false,
            firing_anim_update: false,
            laser_z_adjust: 0,
            build_limit_group_content_if_any_match: false,
            build_limit_group_not_buildable_if_queue_match: false,
            allow_berzerk_on_allies: false,
            berzerk_mission: crate::rules::mission_data::MissionType::Hunt,
            berzerk_targeting: AffectedHouse::ALL,
            force_weapon_in_range_techno_only: true,
            force_weapon_in_range_apply_range_modifiers: false,
            force_aa_weapon_in_range_apply_range_modifiers: false,
            allow_weapon_select_against_walls: false,
            veteran_range: NativeF64Bits::ONE,
            reload_in_transport: false,
            open_topped_ignore_rangefinding: false,
            open_topped_allow_firing_if_deactivated: true,
            open_topped_allow_firing_if_attacked_by_locomotor: true,
            open_topped_share_transport_target: true,
            open_topped_decloak_to_fire: false,
            open_topped_fire_while_moving: true,
            open_topped_fire_while_moving_based_on_destination: false,
            open_transport_fire_while_moving: true,
            passengers_sync_owner: false,
            passengers_sync_owner_revert_on_exit: true,
            auto_target_no_threat_buildings: false,
            auto_target_ai_no_threat_buildings: true,
            no_rearm_under_emp: false,
            no_rearm_temporal: false,
            no_reload_under_emp: false,
            no_reload_temporal: false,
            recount_burst: false,
            veteran_reload: NativeF64Bits::ONE,
            veteran_empty_reload: None,
            driver_killed_kept_passengers: false,
            driver_killed_kill_passengers: false,
            is_voice_created_global: false,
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
            ambient_damage_ignore_target: general.map_or(
                defaults.ambient_damage_ignore_target,
                |section| {
                    section.read_bool(
                        "AmbientDamage.IgnoreTarget",
                        defaults.ambient_damage_ignore_target,
                    )
                },
            ),
            firing_anim_update: audio.map_or(defaults.firing_anim_update, |section| {
                section.read_bool("FiringAnim.Update", defaults.firing_anim_update)
            }),
            laser_z_adjust: audio.map_or(defaults.laser_z_adjust, |section| {
                section.read_phobos_int("LaserZAdjust", defaults.laser_z_adjust)
            }),
            build_limit_group_content_if_any_match: general.map_or(
                defaults.build_limit_group_content_if_any_match,
                |section| {
                    section.read_bool(
                        "BuildLimitGroup.ContentIfAnyMatch",
                        defaults.build_limit_group_content_if_any_match,
                    )
                },
            ),
            build_limit_group_not_buildable_if_queue_match: general.map_or(
                defaults.build_limit_group_not_buildable_if_queue_match,
                |section| {
                    section.read_bool(
                        "BuildLimitGroup.NotBuildableIfQueueMatch",
                        defaults.build_limit_group_not_buildable_if_queue_match,
                    )
                },
            ),
            allow_berzerk_on_allies: combat.map_or(defaults.allow_berzerk_on_allies, |section| {
                section.read_phobos_bool("AllowBerzerkOnAllies", defaults.allow_berzerk_on_allies)
            }),
            berzerk_mission: combat.map_or(defaults.berzerk_mission, |section| {
                section.read_phobos_mission("BerzerkMission", defaults.berzerk_mission)
            }),
            berzerk_targeting: combat.map_or(defaults.berzerk_targeting, |section| {
                crate::rules::phobos_shields::read_affected_house(
                    section,
                    "BerzerkTargeting",
                    defaults.berzerk_targeting,
                )
            }),
            force_weapon_in_range_techno_only: general.map_or(
                defaults.force_weapon_in_range_techno_only,
                |section| {
                    section.read_phobos_bool(
                        "ForceWeapon.InRange.TechnoOnly",
                        defaults.force_weapon_in_range_techno_only,
                    )
                },
            ),
            force_weapon_in_range_apply_range_modifiers: general.map_or(
                defaults.force_weapon_in_range_apply_range_modifiers,
                |section| {
                    section.read_phobos_bool(
                        "ForceWeapon.InRange.ApplyRangeModifiers",
                        defaults.force_weapon_in_range_apply_range_modifiers,
                    )
                },
            ),
            force_aa_weapon_in_range_apply_range_modifiers: general.map_or(
                defaults.force_aa_weapon_in_range_apply_range_modifiers,
                |section| {
                    section.read_phobos_bool(
                        "ForceAAWeapon.InRange.ApplyRangeModifiers",
                        defaults.force_aa_weapon_in_range_apply_range_modifiers,
                    )
                },
            ),
            allow_weapon_select_against_walls: combat.map_or(
                defaults.allow_weapon_select_against_walls,
                |section| {
                    section.read_phobos_bool(
                        "AllowWeaponSelectAgainstWalls",
                        defaults.allow_weapon_select_against_walls,
                    )
                },
            ),
            veteran_range: general.map_or(defaults.veteran_range, |section| {
                NativeF64Bits::from_bits(
                    section
                        .read_phobos_double(
                            "VeteranRange",
                            f64::from_bits(defaults.veteran_range.bits()),
                        )
                        .to_bits(),
                )
            }),
            reload_in_transport: general.map_or(defaults.reload_in_transport, |section| {
                section.read_bool("ReloadInTransport", defaults.reload_in_transport)
            }),
            open_topped_ignore_rangefinding: general.map_or(
                defaults.open_topped_ignore_rangefinding,
                |section| {
                    section.read_bool(
                        "OpenTopped.IgnoreRangefinding",
                        defaults.open_topped_ignore_rangefinding,
                    )
                },
            ),
            open_topped_allow_firing_if_deactivated: general.map_or(
                defaults.open_topped_allow_firing_if_deactivated,
                |section| {
                    section.read_bool(
                        "OpenTopped.AllowFiringIfDeactivated",
                        defaults.open_topped_allow_firing_if_deactivated,
                    )
                },
            ),
            open_topped_allow_firing_if_attacked_by_locomotor: general.map_or(
                defaults.open_topped_allow_firing_if_attacked_by_locomotor,
                |section| {
                    section.read_bool(
                        "OpenTopped.AllowFiringIfAttackedByLocomotor",
                        defaults.open_topped_allow_firing_if_attacked_by_locomotor,
                    )
                },
            ),
            open_topped_share_transport_target: general.map_or(
                defaults.open_topped_share_transport_target,
                |section| {
                    section.read_bool(
                        "OpenTopped.ShareTransportTarget",
                        defaults.open_topped_share_transport_target,
                    )
                },
            ),
            open_topped_decloak_to_fire: general.map_or(
                defaults.open_topped_decloak_to_fire,
                |section| {
                    section.read_bool(
                        "OpenTopped.DecloakToFire",
                        defaults.open_topped_decloak_to_fire,
                    )
                },
            ),
            open_topped_fire_while_moving: general.map_or(
                defaults.open_topped_fire_while_moving,
                |section| {
                    section.read_bool(
                        "OpenTopped.FireWhileMoving",
                        defaults.open_topped_fire_while_moving,
                    )
                },
            ),
            open_topped_fire_while_moving_based_on_destination: general.map_or(
                defaults.open_topped_fire_while_moving_based_on_destination,
                |section| {
                    section.read_bool(
                        "OpenTopped.FireWhileMoving.BasedOnDestination",
                        defaults.open_topped_fire_while_moving_based_on_destination,
                    )
                },
            ),
            open_transport_fire_while_moving: general.map_or(
                defaults.open_transport_fire_while_moving,
                |section| {
                    section.read_bool(
                        "OpenTransport.FireWhileMoving",
                        defaults.open_transport_fire_while_moving,
                    )
                },
            ),
            passengers_sync_owner: general.map_or(defaults.passengers_sync_owner, |section| {
                section.read_bool("Passengers.SyncOwner", defaults.passengers_sync_owner)
            }),
            passengers_sync_owner_revert_on_exit: general.map_or(
                defaults.passengers_sync_owner_revert_on_exit,
                |section| {
                    section.read_bool(
                        "Passengers.SyncOwner.RevertOnExit",
                        defaults.passengers_sync_owner_revert_on_exit,
                    )
                },
            ),
            auto_target_no_threat_buildings: general.map_or(
                defaults.auto_target_no_threat_buildings,
                |section| {
                    section.read_bool(
                        "AutoTarget.NoThreatBuildings",
                        defaults.auto_target_no_threat_buildings,
                    )
                },
            ),
            auto_target_ai_no_threat_buildings: general.map_or(
                defaults.auto_target_ai_no_threat_buildings,
                |section| {
                    section.read_bool(
                        "AutoTargetAI.NoThreatBuildings",
                        defaults.auto_target_ai_no_threat_buildings,
                    )
                },
            ),
            no_rearm_under_emp: general.map_or(defaults.no_rearm_under_emp, |section| {
                section.read_phobos_bool("NoRearm.UnderEMP", defaults.no_rearm_under_emp)
            }),
            no_rearm_temporal: general.map_or(defaults.no_rearm_temporal, |section| {
                section.read_phobos_bool("NoRearm.Temporal", defaults.no_rearm_temporal)
            }),
            no_reload_under_emp: general.map_or(defaults.no_reload_under_emp, |section| {
                section.read_phobos_bool("NoReload.UnderEMP", defaults.no_reload_under_emp)
            }),
            no_reload_temporal: general.map_or(defaults.no_reload_temporal, |section| {
                section.read_phobos_bool("NoReload.Temporal", defaults.no_reload_temporal)
            }),
            recount_burst: general.map_or(defaults.recount_burst, |section| {
                section.read_phobos_bool("RecountBurst", defaults.recount_burst)
            }),
            veteran_reload: general.map_or(defaults.veteran_reload, |section| {
                NativeF64Bits::from_bits(
                    section
                        .read_phobos_double(
                            "VeteranReload",
                            f64::from_bits(defaults.veteran_reload.bits()),
                        )
                        .to_bits(),
                )
            }),
            veteran_empty_reload: general.map_or(defaults.veteran_empty_reload, |section| {
                section
                    .read_phobos_nullable_double(
                        "VeteranEmptyReload",
                        defaults
                            .veteran_empty_reload
                            .map(|bits| f64::from_bits(bits.bits())),
                    )
                    .map(|value| NativeF64Bits::from_bits(value.to_bits()))
            }),
            driver_killed_kept_passengers: combat.map_or(
                defaults.driver_killed_kept_passengers,
                |section| {
                    section.read_phobos_bool(
                        "DriverKilled.KeptPassengers",
                        defaults.driver_killed_kept_passengers,
                    )
                },
            ),
            driver_killed_kill_passengers: combat.map_or(
                defaults.driver_killed_kill_passengers,
                |section| {
                    section.read_phobos_bool(
                        "DriverKilled.KillPassengers",
                        defaults.driver_killed_kill_passengers,
                    )
                },
            ),
            is_voice_created_global: audio.map_or(defaults.is_voice_created_global, |section| {
                section.read_phobos_bool("IsVoiceCreatedGlobal", defaults.is_voice_created_global)
            }),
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
    /// switch, `BuildingGuardRetryDelay` has its own digest block, and so do
    /// `FiringAnim.Update` and `AircraftWeapon.KickOutPassengers` with their
    /// per-weapon overrides; the legacy hash leaves those out so a game
    /// without them keeps the old digest. `LaserZAdjust` is visual only and
    /// never enters a digest.
    pub(crate) fn rules_digest_default(&self) -> bool {
        let mut gameplay = *self;
        gameplay.type_select_use_ifv_mode = false;
        gameplay.building_guard_retry_delay = None;
        gameplay.ambient_damage_ignore_target = false;
        gameplay.firing_anim_update = false;
        gameplay.laser_z_adjust = 0;
        gameplay.build_limit_group_content_if_any_match = false;
        gameplay.build_limit_group_not_buildable_if_queue_match = false;
        gameplay.allow_berzerk_on_allies = false;
        gameplay.berzerk_mission = crate::rules::mission_data::MissionType::Hunt;
        gameplay.berzerk_targeting = AffectedHouse::ALL;
        gameplay.force_weapon_in_range_techno_only = false;
        gameplay.force_weapon_in_range_apply_range_modifiers = false;
        gameplay.force_aa_weapon_in_range_apply_range_modifiers = false;
        gameplay.allow_weapon_select_against_walls = false;
        gameplay.veteran_range = NativeF64Bits::ONE;
        gameplay.reload_in_transport = false;
        gameplay.open_topped_ignore_rangefinding = false;
        gameplay.open_topped_allow_firing_if_deactivated = true;
        gameplay.open_topped_allow_firing_if_attacked_by_locomotor = true;
        gameplay.open_topped_share_transport_target = true;
        gameplay.open_topped_decloak_to_fire = false;
        gameplay.open_topped_fire_while_moving = true;
        gameplay.open_topped_fire_while_moving_based_on_destination = false;
        gameplay.open_transport_fire_while_moving = true;
        gameplay.passengers_sync_owner = false;
        gameplay.passengers_sync_owner_revert_on_exit = true;
        gameplay.auto_target_no_threat_buildings = false;
        gameplay.auto_target_ai_no_threat_buildings = true;
        gameplay.no_rearm_under_emp = false;
        gameplay.no_rearm_temporal = false;
        gameplay.no_reload_under_emp = false;
        gameplay.no_reload_temporal = false;
        gameplay.recount_burst = false;
        gameplay.veteran_reload = NativeF64Bits::ONE;
        gameplay.veteran_empty_reload = None;
        gameplay.driver_killed_kept_passengers = false;
        gameplay.driver_killed_kill_passengers = false;
        gameplay.is_voice_created_global = false;
        let mut defaults = Self::default();
        defaults.type_select_use_ifv_mode = false;
        defaults.building_guard_retry_delay = None;
        defaults.ambient_damage_ignore_target = false;
        defaults.force_weapon_in_range_techno_only = false;
        defaults.allow_weapon_select_against_walls = false;
        defaults.veteran_range = NativeF64Bits::ONE;
        gameplay == defaults
    }

    /// Whether any transport/passenger global differs from its constructor
    /// default. These keys live in their own digest block so existing games
    /// keep the legacy `phobos-globals-v3` hash.
    pub(crate) fn transport_globals_changed(&self) -> bool {
        let defaults = Self::default();
        self.reload_in_transport != defaults.reload_in_transport
            || self.open_topped_ignore_rangefinding != defaults.open_topped_ignore_rangefinding
            || self.open_topped_allow_firing_if_deactivated
                != defaults.open_topped_allow_firing_if_deactivated
            || self.open_topped_allow_firing_if_attacked_by_locomotor
                != defaults.open_topped_allow_firing_if_attacked_by_locomotor
            || self.open_topped_share_transport_target
                != defaults.open_topped_share_transport_target
            || self.open_topped_decloak_to_fire != defaults.open_topped_decloak_to_fire
            || self.passengers_sync_owner != defaults.passengers_sync_owner
            || self.passengers_sync_owner_revert_on_exit
                != defaults.passengers_sync_owner_revert_on_exit
    }
}

/// Phobos `[AudioVisual]` settings that only change what a voxel draw looks
/// like. They are read on the same switch as [`PhobosGlobals`] and stay out of
/// every rules digest: a player whose game sets them still joins a match that
/// plays identically.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhobosVisuals {
    /// `DrawTurretShadow=`, default **no**: a vehicle's VXL turret also draws
    /// a stencil shadow (`Ext/TechnoType/Hooks.MatrixOp.cpp`). A TechnoType's
    /// art `TurretShadow=` overrides it.
    pub draw_turret_shadow: bool,
    /// `AirShadowBaseScale=`, default **0.5**: the stencil scale of a
    /// `ConsideredAircraft` unit, taking the place of native's hard-coded
    /// halving while `HeightShadowScaling` is off.
    pub air_shadow_base_scale: f32,
    /// `HeightShadowScaling=`, default **no**: scale an airborne shadow by its
    /// height instead of by the constant base.
    pub height_shadow_scaling: bool,
    /// `HeightShadowScaling.MinScale=`, default **0.0**: the floor of that
    /// height-derived scale.
    pub height_shadow_scaling_min_scale: f32,
    /// `UseFixedVoxelLighting=`, default **no**: drop the `{0, 0, 1}` vector
    /// native `VXL_CalcNormals` (0x00753D86) adds to the light before it builds
    /// the Blinn-Phong halfway vector.
    pub use_fixed_voxel_lighting: bool,
    /// `VoxelLightSource=`, default unset (the native 0x00887470 light): the
    /// world-relative light position whose *direction* every voxel shades from.
    pub voxel_light_source: Option<[f32; 3]>,
    /// `EBoltZAdjust=`, default 0: the depth adjustment added to every electric
    /// bolt after the building initial-depth clamp (`Ext/Rules/Body.cpp:281`,
    /// `Ext/EBolt/Hooks.cpp:203-210`, hook `0x6FD4ED`).
    pub ebolt_z_adjust: i32,
    /// `EBoltZAdjust.ClampInitialDepthForBuilding=`, default **yes**: whether
    /// a building's positive initial EBolt depth is clamped to zero
    /// (`Ext/Rules/Body.cpp:282`, `Ext/EBolt/Hooks.cpp:194-200`, hook
    /// `0x6FD4E4`).
    pub ebolt_z_adjust_clamp_initial_depth_for_building: bool,
    /// `[AudioVisual] CombatLightDetailLevel=`, default 0: the lowest game
    /// detail level at which a warhead's `Bright=yes` flash may be created
    /// (`Ext/Rules/Body.cpp:408`, hook `0x48A62E`).
    pub combat_light_detail_level: i32,
    /// `[AudioVisual] CombatLightDetailLevel.CheckColored=`, default **no**:
    /// whether colored flashes (`CLDisable*`) also obey that detail threshold
    /// (`Ext/Rules/Body.cpp:409`, hook `0x48A62E`).
    pub combat_light_detail_level_check_colored: bool,
}

impl Default for PhobosVisuals {
    fn default() -> Self {
        Self {
            draw_turret_shadow: false,
            air_shadow_base_scale: 0.5,
            height_shadow_scaling: false,
            height_shadow_scaling_min_scale: 0.0,
            use_fixed_voxel_lighting: false,
            voxel_light_source: None,
            ebolt_z_adjust: 0,
            ebolt_z_adjust_clamp_initial_depth_for_building: true,
            combat_light_detail_level: 0,
            combat_light_detail_level_check_colored: false,
        }
    }
}

impl PhobosVisuals {
    /// `RulesExt::LoadFromINIFile`'s `[AudioVisual]` reads.
    pub fn from_ini(ini: &IniFile) -> Self {
        crate::rules::phobos_switch::phobos_read(|| Self::read_ini(ini))
    }

    fn read_ini(ini: &IniFile) -> Self {
        let defaults = Self::default();
        let Some(audio) = ini.section("AudioVisual") else {
            return defaults;
        };
        // `Vector3D<float>` stays unset unless the key is present; its tokens
        // go through the same CRT atof the native value readers use.
        let voxel_light_source = audio
            .read_list("VoxelLightSource", 0x200)
            .map(|_| {
                audio
                    .read_float_tokens(
                        "VoxelLightSource",
                        [0.0_f32; 3].map(|value| {
                            crate::util::native_x87::NativeF32Bits::from_bits(value.to_bits())
                        }),
                    )
                    .map(|bits| f32::from_bits(bits.bits()))
            })
            .filter(|source| source.iter().all(|value| value.is_finite()));
        Self {
            draw_turret_shadow: audio.read_bool("DrawTurretShadow", defaults.draw_turret_shadow),
            air_shadow_base_scale: audio.read_double(
                "AirShadowBaseScale",
                f64::from(defaults.air_shadow_base_scale),
            ) as f32,
            height_shadow_scaling: audio
                .read_bool("HeightShadowScaling", defaults.height_shadow_scaling),
            height_shadow_scaling_min_scale: audio.read_double(
                "HeightShadowScaling.MinScale",
                f64::from(defaults.height_shadow_scaling_min_scale),
            ) as f32,
            use_fixed_voxel_lighting: audio
                .read_bool("UseFixedVoxelLighting", defaults.use_fixed_voxel_lighting),
            voxel_light_source,
            ebolt_z_adjust: audio.read_phobos_int("EBoltZAdjust", defaults.ebolt_z_adjust),
            ebolt_z_adjust_clamp_initial_depth_for_building: audio.read_phobos_bool(
                "EBoltZAdjust.ClampInitialDepthForBuilding",
                defaults.ebolt_z_adjust_clamp_initial_depth_for_building,
            ),
            combat_light_detail_level: audio
                .read_phobos_int("CombatLightDetailLevel", defaults.combat_light_detail_level),
            combat_light_detail_level_check_colored: audio.read_phobos_bool(
                "CombatLightDetailLevel.CheckColored",
                defaults.combat_light_detail_level_check_colored,
            ),
        }
    }

    /// The base scale native's `0.5` becomes, clamped the way Phobos's
    /// `-log(min(scale, 1.0))` clamps it: a scale at or above 1 is 1, and the
    /// height arm only runs while the base stays at or below 0.98.
    pub fn effective_air_shadow_base_scale(self) -> f32 {
        let scale = self.air_shadow_base_scale;
        if scale.is_finite() && scale > 0.0 {
            scale.min(1.0)
        } else {
            Self::default().air_shadow_base_scale
        }
    }

    /// Whether the height-derived arm is live for this base scale.
    pub fn height_scaling_active(self) -> bool {
        self.height_shadow_scaling && self.effective_air_shadow_base_scale() <= 0.98
    }

    /// `Max(AirShadowBaseScale ^ (height / characteristic), MinScale)` for a
    /// positive height; a non-positive height or characteristic height keeps
    /// the shadow unscaled. The aircraft Fly arm and the Unit jumpjet arm read
    /// it this way (`Hooks.MatrixOp.cpp` 970, 677).
    pub fn height_shadow_scale(self, height: i32, characteristic_height: i32) -> f32 {
        if !self.height_scaling_active() || height <= 0 || characteristic_height <= 0 {
            return 1.0;
        }
        let exponent = f64::from(height) / f64::from(characteristic_height);
        let base = f64::from(self.effective_air_shadow_base_scale());
        let scale = libm::pow(base, exponent) as f32;
        let minimum = if self.height_shadow_scaling_min_scale.is_finite() {
            self.height_shadow_scaling_min_scale.clamp(0.0, 1.0)
        } else {
            0.0
        };
        scale.max(minimum)
    }

    /// A Unit shadow on a locomotion other than Jumpjet scales by its height
    /// above 208 leptons only (`Hooks.MatrixOp.cpp` 697): Phobos gates that arm
    /// on `height > 208` and divides `height - 208` by `CruiseHeight`.
    pub fn lifted_height_shadow_scale(self, height: i32, characteristic_height: i32) -> f32 {
        if height <= 208 {
            return 1.0;
        }
        self.height_shadow_scale(height - 208, characteristic_height)
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::PhobosGlobals;
    use super::PhobosVisuals;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::phobos_shields::AffectedHouse;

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
    fn berzerk_targeting_reads_combat_damage_affected_house() {
        let plain = PhobosGlobals::from_ini(&IniFile::from_str("[CombatDamage]\n"));
        assert_eq!(plain.berzerk_targeting, AffectedHouse::ALL);
        let enemies = PhobosGlobals::from_ini(&IniFile::from_str(
            "[CombatDamage]\nBerzerkTargeting=enemies\n",
        ));
        assert_eq!(enemies.berzerk_targeting, AffectedHouse::ENEMIES);
        let invalid = PhobosGlobals::from_ini(&IniFile::from_str(
            "[CombatDamage]\nBerzerkTargeting=not-a-house\n",
        ));
        assert_eq!(invalid.berzerk_targeting, AffectedHouse::ALL);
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
    fn visuals_read_the_audio_visual_keys_with_native_defaults() {
        let plain = PhobosVisuals::from_ini(&IniFile::from_str("[AudioVisual]\n"));
        assert_eq!(plain, PhobosVisuals::default());
        assert_eq!(plain.effective_air_shadow_base_scale(), 0.5);
        assert!(!plain.height_scaling_active());

        let tuned = PhobosVisuals::from_ini(&IniFile::from_str(
            "[AudioVisual]\nDrawTurretShadow=yes\nAirShadowBaseScale=0.25\n\
             HeightShadowScaling=yes\nHeightShadowScaling.MinScale=0.125\n\
             UseFixedVoxelLighting=yes\nVoxelLightSource=0.2,-0.9,-0.36\n",
        ));
        assert!(tuned.draw_turret_shadow);
        assert_eq!(tuned.air_shadow_base_scale, 0.25);
        assert!(tuned.height_scaling_active());
        assert_eq!(tuned.height_shadow_scaling_min_scale, 0.125);
        assert!(tuned.use_fixed_voxel_lighting);
        let source = tuned.voxel_light_source.expect("VoxelLightSource");
        for (read, written) in source.into_iter().zip([0.2_f32, -0.9, -0.36]) {
            assert!((read - written).abs() < 1e-6, "{read} vs {written}");
        }
    }

    #[test]
    fn air_shadow_scale_follows_the_base_power_and_its_floor() {
        let mut visuals = PhobosVisuals {
            height_shadow_scaling: true,
            ..Default::default()
        };
        // `Max(AirShadowBaseScale ^ (height / characteristic), MinScale)`.
        assert!((visuals.height_shadow_scale(1000, 2000) - 0.5_f32.sqrt()).abs() < 1e-6);
        assert!((visuals.height_shadow_scale(2000, 2000) - 0.5).abs() < 1e-6);
        assert!((visuals.height_shadow_scale(4000, 2000) - 0.25).abs() < 1e-6);
        visuals.height_shadow_scaling_min_scale = 0.4;
        assert_eq!(visuals.height_shadow_scale(4000, 2000), 0.4);
        // A non-positive height or characteristic height keeps it unscaled.
        assert_eq!(visuals.height_shadow_scale(0, 2000), 1.0);
        assert_eq!(visuals.height_shadow_scale(500, 0), 1.0);
        for invalid in [0.0, -0.5, f32::NAN] {
            visuals.air_shadow_base_scale = invalid;
            assert_eq!(visuals.effective_air_shadow_base_scale(), 0.5);
        }
        // Phobos closes the height arm only above a base of 0.98.
        visuals.air_shadow_base_scale = 0.98;
        assert!(visuals.height_scaling_active());
        assert!((visuals.height_shadow_scale(1000, 2000) - 0.98_f32.sqrt()).abs() < 1e-6);
        visuals.air_shadow_base_scale = 0.99;
        assert!(!visuals.height_scaling_active());
        assert_eq!(visuals.height_shadow_scale(1000, 2000), 1.0);
    }

    #[test]
    fn a_lifted_unit_shadow_scales_above_the_208_lepton_offset() {
        let visuals = PhobosVisuals {
            height_shadow_scaling: true,
            ..Default::default()
        };
        // `Hooks.MatrixOp.cpp` 697: a Unit on a locomotion other than Jumpjet
        // scales by `height - 208` over `CruiseHeight`, and only above 208.
        assert_eq!(visuals.lifted_height_shadow_scale(208, 400), 1.0);
        assert_eq!(visuals.lifted_height_shadow_scale(100, 400), 1.0);
        assert!(
            (visuals.lifted_height_shadow_scale(408, 400) - 0.5_f32.sqrt()).abs() < 1e-6,
            "200 leptons over the offset halves the shadow at 0.5 per 400"
        );
        let mut floored = visuals;
        floored.height_shadow_scaling_min_scale = 0.6;
        assert_eq!(floored.lifted_height_shadow_scale(2008, 400), 0.6);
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
