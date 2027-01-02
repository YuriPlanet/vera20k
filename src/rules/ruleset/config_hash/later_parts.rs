//! The rules digest's later parts: one entry each, folded after the inline
//! parts of [`RuleSet::simulation_config_hash`], in table order.
//!
//! A rule key that changes what a match plays enters the digest, so peers and
//! saves that read it differently do not start or load together. A new key
//! takes its declaration, its reader and one [`DigestPart`] at the end of
//! [`LATER_PARTS`]. Everything else follows from that entry: the digest folds
//! it, and a save written before it existed still loads; an ordinary
//! single-player load keeps the save's retained processed rules even when the
//! recorded digest differs. The inline parts stay where they are: moving one
//! would change every digest.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::util::native_x87::NativeF64Bits;
use crate::util::state_hasher::StateHasher;

use super::super::general::{
    DROPSHIP_COUNTDOWN_DEFAULT, DROPSHIP_START_COUNTDOWN_DEFAULT, DropshipDeliveryMode,
};
use super::super::{RadiationRules, RuleSet};
use crate::rules::object_type::ObjectCategory;

/// One later part of the rules digest.
#[allow(dead_code, reason = "only the key probe test reads `keys`")]
pub(in crate::rules) struct DigestPart {
    /// Folded before the part's first value: unique, ending in its version
    /// (`-v1`).
    pub tag: &'static str,
    /// The save layout this build wrote when the part was added, the newest
    /// in the save history (`sim::snapshot::migration::history`). A save
    /// written in that layout before the part existed does not fold it. When
    /// the same change also changes the save layout, name the new layout.
    pub under: u32,
    /// The keys whose values the part folds, as their readers ask for them.
    pub keys: &'static [&'static str],
    /// Folds the part's values. Rules that leave its keys at their defaults
    /// fold nothing, so they keep the digest they had before the part, and a
    /// part folds only while the extension that reads its keys plays.
    pub fold: fn(&RuleSet, &mut PartHasher<'_>),
}

/// The later parts, oldest first. Append only: every entry folds into the
/// digest peers and saves compare.
pub(in crate::rules) const LATER_PARTS: &[DigestPart] = &[
    DigestPart {
        tag: "phobos-radiation-building-damage-max-count-v1",
        under: 0xE6BC_4DF9,
        keys: &["RadBuildingDamageMaxCount"],
        fold: fold_radiation_building_damage_max_count,
    },
    DigestPart {
        tag: "vera-dropship-loadout-v1",
        under: 0x9105_1694,
        keys: &[
            "DropshipLoadout.StartingDropships",
            "DropshipLoadout.Money",
            "DropshipLoadout.CostMultiplier",
            "DropshipLoadout.OpenAtStart",
            "DropshipLoadout.AddUnusedMoneyToPlayer",
            "DropshipCount",
            "DropshipDefaultCount",
            "DropshipMoney",
            "DropshipCostMultiplier",
            "DropshipOpenAtStart",
            "DropshipAddUnusedMoney",
            "DropshipAllowableUnits",
            "DropshipAllowableUnitMaximums",
            "Dropship1FixedUnits",
            "Dropship2FixedUnits",
            "Dropship3FixedUnits",
            "Dropship1InitialUnits",
            "Dropship2InitialUnits",
            "Dropship3InitialUnits",
            "DropshipCarriers",
            "DropshipCarrierSizeLimit",
            "DropshipWait",
            "DropshipCountdown",
            "DropshipStartCountdown",
            "DropshipDelivery",
        ],
        fold: fold_dropship_loadout,
    },
    DigestPart {
        tag: "phobos-multi-weapon-v1",
        under: 0x8FD1_415D,
        keys: &[
            "MultiWeapon",
            "MultiWeapon.SelectCount",
            "MultiWeapon.IsSecondary",
        ],
        fold: fold_phobos_multi_weapon,
    },
    DigestPart {
        tag: "phobos-no-queue-up-to-enter-unload-v1",
        under: 0x8FD1_415D,
        keys: &[
            "NoQueueUpToEnter",
            "NoQueueUpToEnter.Buildings",
            "NoQueueUpToEnter.BoardDistance",
            "NoQueueUpToUnload",
            "NoQueueUpToUnload.Buildings",
        ],
        fold: fold_phobos_no_queue,
    },
    DigestPart {
        tag: "phobos-multiweapon-warp-v1",
        under: 0x8FD1_415D,
        keys: &[
            "ForceWeapon.Naval.Decloaked",
            "ForceWeapon.Cloaked",
            "ForceWeapon.Disguised",
            "ForceWeapon.UnderEMP",
            "ForceWeapon.Buildings",
            "ForceWeapon.Defenses",
            "ForceWeapon.Infantry",
            "ForceWeapon.Naval.Units",
            "ForceWeapon.Units",
            "ForceWeapon.Aircraft",
            "ForceAAWeapon.Infantry",
            "ForceAAWeapon.Units",
            "ForceAAWeapon.Aircraft",
            "ForceWeapon.InRange",
            "ForceWeapon.InRange.Overrides",
            "ForceWeapon.InRange.TechnoOnly",
            "ForceWeapon.InRange.ApplyRangeModifiers",
            "ForceAAWeapon.InRange",
            "ForceAAWeapon.InRange.Overrides",
            "ForceAAWeapon.InRange.ApplyRangeModifiers",
            "NoSecondaryWeaponFallback",
            "NoSecondaryWeaponFallback.AllowAA",
            "WarpInWeapon",
            "WarpInMinRangeWeapon",
            "WarpInWeapon.UseDistanceAsDamage",
            "WarpOutWeapon",
            "VoiceIFVRepair",
            "VoiceWeapon1Attack",
            "VoiceWeapon2Attack",
            "VoiceEliteWeapon1Attack",
            "VoiceEliteWeapon2Attack",
        ],
        fold: fold_multiweapon,
    },
    DigestPart {
        tag: "phobos-multiweapon-selection-range-v1",
        under: 0x8FD1_415D,
        keys: &[
            "AllowWeaponSelectAgainstWalls",
            "NoAmmoWeapons",
            "NoAmmoWeapons.IgnoreNeverUse",
            "NoAmmoAmount",
            "NoAmmoWeapon",
            "VeteranRange",
        ],
        fold: fold_multiweapon_selection_range,
    },
    DigestPart {
        tag: "phobos-initial-strength-v1",
        under: 0xCDAE_60BC,
        keys: &["InitialStrength", "InitialStrength.Cloning"],
        fold: fold_phobos_initial_strength,
    },
    DigestPart {
        tag: "phobos-rate-down-v1",
        under: 0x8606_BD7C,
        keys: &[
            "RateDown.Delay",
            "RateDown.Reset",
            "RateDown.Cover.Value",
            "RateDown.Cover.AmmoBelow",
        ],
        fold: fold_phobos_rate_down,
    },
    DigestPart {
        tag: "phobos-transport-passengers-v1",
        under: 0xB73C_7FE7,
        keys: &[
            "ReloadInTransport",
            "OpenTopped.RangeBonus",
            "OpenTopped.WarpDistance",
            "OpenTopped.IgnoreRangefinding",
            "OpenTopped.AllowFiringIfDeactivated",
            "OpenTopped.AllowFiringIfAttackedByLocomotor",
            "OpenTopped.ShareTransportTarget",
            "OpenTopped.DecloakToFire",
            "OpenTransport.RangeBonus",
            "Ammo.Shared",
            "Ammo.Shared.Group",
            "Passengers.SyncOwner",
            "Passengers.SyncOwner.RevertOnExit",
        ],
        fold: fold_phobos_transport_passengers,
    },
    DigestPart {
        tag: "phobos-mind-control-v1",
        under: 0xB73C_7FE7,
        keys: &[
            "MindControlRangeLimit",
            "MindControl.IgnoreSize",
            "MindControlSize",
            "MindControlLink.VisibleToHouse",
            "MultiMindControl.ReleaseVictim",
            "MindControl.Anim",
            "Convert.ResetMindControl",
            "Overload.Count",
            "Overload.Damage",
            "Overload.Frames",
            "Overload.DeathSound",
            "Overload.ParticleSys",
            "Overload.ParticleSysCount",
        ],
        fold: fold_phobos_mind_control,
    },
    DigestPart {
        tag: "phobos-superweapons-list-v1",
        under: 0xB73C_7FE7,
        keys: &["SuperWeapons"],
        fold: fold_phobos_superweapons_list,
    },
    DigestPart {
        tag: "phobos-superweapon-extensions-v1",
        under: 0x8C9A_1BA7,
        keys: &[
            "AISuperWeaponDelay",
            "Convert.ResetValues",
            "Convert.To",
            "Convert0.To",
            "Detonate.AtFirer",
            "Detonate.Damage",
            "Detonate.Warhead",
            "Detonate.Warhead.Full",
            "Detonate.Weapon",
            "EMPulse.SuspendOthers",
            "EMPulse.WeaponIndex",
            "EVA.Activated.Allies",
            "EVA.Activated.Enemies",
            "EVA.Activated.Owner",
            "EVA.LinkedSWAcquired",
            "LimboDelivery.IDs",
            "LimboDelivery.RandomWeights",
            "LimboDelivery.RandomWeights0",
            "LimboDelivery.RollChances",
            "LimboDelivery.Types",
            "LimboKill.Affected",
            "LimboKill.AffectsHouse",
            "LimboKill.Counts",
            "LimboKill.IDs",
            "Message.Activated.Allies",
            "Message.Activated.Enemies",
            "Message.Activated.Owner",
            "Message.LinkedSWAcquired",
            "RadType",
            "SW.AllowAI",
            "SW.AllowPlayer",
            "SW.AnyDesignator",
            "SW.AnyInhibitor",
            "SW.AuxTechnos",
            "SW.Designators",
            "SW.Inhibitors",
            "SW.InitialReady",
            "SW.Link",
            "SW.Link.Grant",
            "SW.Link.RandomWeights",
            "SW.Link.RandomWeights0",
            "SW.Link.Ready",
            "SW.Link.Reset",
            "SW.Link.RollChances",
            "SW.NegTechnos",
            "SW.Next",
            "SW.Next.IgnoreDesignators",
            "SW.Next.IgnoreInhibitors",
            "SW.Next.RandomWeights",
            "SW.Next.RandomWeights0",
            "SW.Next.RealLaunch",
            "SW.Next.RollChances",
            "SW.Shots",
            "SW.TechLevel",
            "SuperWeaponSidebar.Allow",
            "SuperWeaponSidebar.PriorityHouses",
            "SuperWeaponSidebar.RequiredHouses",
            "SuperWeaponSidebar.Significance",
            "TabIndex",
            "UseWeeds",
            "UseWeeds.Amount",
        ],
        fold: fold_phobos_superweapon_extensions,
    },
    DigestPart {
        tag: "phobos-build-limit-group-v1",
        under: 0xC227_B025,
        keys: &[
            "BuildLimitGroup.Types",
            "BuildLimitGroup.Nums",
            "BuildLimitGroup.Factor",
            "BuildLimitGroup.ContentIfAnyMatch",
            "BuildLimitGroup.NotBuildableIfQueueMatch",
            "BuildLimitGroup.ExtraLimit.Types",
            "BuildLimitGroup.ExtraLimit.Nums",
            "BuildLimitGroup.ExtraLimit.MaxCount",
            "BuildLimitGroup.ExtraLimit.MaxNum",
        ],
        fold: fold_phobos_build_limit_group,
    },
    DigestPart {
        tag: "phobos-autofire-revenge-v1",
        under: 0x89A5_B05D,
        keys: &[
            "AutoFire",
            "AutoTargetOwnPosition",
            "AutoFire.TargetSelf",
            "AutoTargetOwnPosition.Self",
            "RevengeWeapon",
            "RevengeWeapon.AffectsHouses",
            "RevengeWeapon.AffectsHouse",
            "SuppressRevengeWeapons",
            "SuppressRevengeWeapons.Types",
        ],
        fold: fold_phobos_autofire_revenge,
    },
    DigestPart {
        tag: "phobos-infantry-vehicle-extensions-v1",
        under: 0x8813_113D,
        keys: &[
            "OnlyUseLandSequences",
            "NotHuman.RandomDeathSequence",
            "PronePrimaryFireFLH",
            "ProneSecondaryFireFLH",
            "DeployedPrimaryFireFLH",
            "DeployedSecondaryFireFLH",
            "ProneWeapon1FLH",
            "ProneWeapon2FLH",
            "DeployedWeapon1FLH",
            "DeployedWeapon2FLH",
            "Slaved.OwnerWhenMasterKilled",
            "SlavesFreeSound",
            "Convert.Deploy",
            "Convert.Undeploy",
            "AmphibiousEnter",
            "AmphibiousUnload",
            "Ammo.AutoDeployMinimumAmount",
            "Ammo.AutoDeployMaximumAmount",
            "Ammo.DeployUnlockMinimumAmount",
            "Ammo.DeployUnlockMaximumAmount",
            "Ammo.AddOnDeploy",
            "Image.ConditionYellow",
            "Image.ConditionRed",
            "WaterImage.ConditionYellow",
            "WaterImage.ConditionRed",
            "JumpjetTilt",
            "JumpjetTilt.ForwardAccelFactor",
            "JumpjetTilt.ForwardSpeedFactor",
            "JumpjetTilt.SidewaysRotationFactor",
            "JumpjetTilt.SidewaysSpeedFactor",
            "TurretResponse",
            "FireUp",
            "FireUp.ResetInRetarget",
            "Deploy.SkipPassengerUnload",
            "Deploy.NoPassenger",
            "Deploy.NoTiberium",
            "HoverDrownable",
            "DefaultMirageDisguises",
            "ExtraBarrelCount",
            "BarrelOffset",
            "ExtraBarrelOffset",
            "BarrelOverTurret",
        ],
        fold: fold_phobos_infantry_vehicle_extensions,
    },
    DigestPart {
        tag: "phobos-weapon-burst-sequence-v1",
        under: 0x8813_113D,
        keys: &["Burst.Delays", "Burst.FireWithinSequence"],
        fold: fold_phobos_weapon_burst_sequence,
    },
];

/// Older rules with ordinary turrets can have allocated but empty voice
/// slots. They must keep their existing digest. Resolved voice overrides
/// participate because they can change the number of random draws.
fn fold_multiweapon(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let global = &rules.phobos_globals;
    let modifiers = (
        global.force_weapon_in_range_techno_only,
        global.force_weapon_in_range_apply_range_modifiers,
        global.force_aa_weapon_in_range_apply_range_modifiers,
    );
    if modifiers != (true, false, false) {
        0_u8.hash(hasher);
        modifiers.hash(hasher);
    }
    for object in &rules.object_list {
        let selection = &object.phobos_weapon_selection;
        if selection.is_non_default()
            || object.warp_in_weapon.is_some()
            || object.warp_in_min_range_weapon.is_some()
            || object.warp_out_weapon.is_some()
            || object.warp_in_weapon_use_distance_as_damage
            || object.voice_weapon_attacks().iter().any(Option::is_some)
            || object
                .voice_elite_weapon_attacks()
                .iter()
                .any(Option::is_some)
            || object.phobos_voice_ifv_repair().is_some()
        {
            1_u8.hash(hasher);
            object.category.hash(hasher);
            object.id.to_ascii_uppercase().hash(hasher);
            object.voice_weapon_attacks().hash(hasher);
            object.voice_elite_weapon_attacks().hash(hasher);
            object.voice_elite_weapon_attack_suppressed().hash(hasher);
            object.phobos_voice_ifv_repair().hash(hasher);
            object.warp_in_weapon.hash(hasher);
            object.warp_in_min_range_weapon.hash(hasher);
            object.warp_out_weapon.hash(hasher);
            object.warp_in_weapon_use_distance_as_damage.hash(hasher);
            selection.hash_state(hasher);
        }
    }
}

/// Wall weapon selection, no-ammo weapon lists and `VeteranRange` are folded
/// separately so rules that leave them unset keep the digest written before
/// this part existed.
fn fold_multiweapon_selection_range(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let global = &rules.phobos_globals;
    if global.allow_weapon_select_against_walls
        || global.veteran_range.bits() != NativeF64Bits::ONE.bits()
    {
        0_u8.hash(hasher);
        global.allow_weapon_select_against_walls.hash(hasher);
        global.veteran_range.bits().hash(hasher);
    }
    for object in &rules.object_list {
        let selection = &object.phobos_weapon_selection;
        let no_ammo_weapons = !selection.no_ammo_weapons.is_empty();
        if selection.allow_weapon_select_against_walls.is_some()
            || no_ammo_weapons
            || selection.no_ammo_amount != 0
            || selection.no_ammo_weapon >= 0
            || object.veteran_range.is_some()
        {
            1_u8.hash(hasher);
            object.category.hash(hasher);
            object.id.to_ascii_uppercase().hash(hasher);
            selection.allow_weapon_select_against_walls.hash(hasher);
            selection.no_ammo_weapons.hash(hasher);
            if no_ammo_weapons {
                selection.no_ammo_weapons_ignore_never_use.hash(hasher);
            }
            selection.no_ammo_amount.hash(hasher);
            selection.no_ammo_weapon.hash(hasher);
            object.veteran_range.map(f64::to_bits).hash(hasher);
        }
    }
}

/// How many hits one radiation site may land on a building in one pass: the
/// `[Radiation]` limit and each type's own.
fn fold_radiation_building_damage_max_count(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    let global = rules.radiation.building_damage_max_count;
    let types: Vec<(&str, i32)> = rules
        .radiation
        .radiation_types
        .building_damage_max_counts()
        .collect();
    let unset = global == RadiationRules::default().building_damage_max_count && types.is_empty();
    if rules.phobos() && !unset {
        global.hash(hasher);
        types.hash(hasher);
    }
}

/// The dropship loadout's settings, units and carriers, and `[General]`'s
/// waits and delivery.
fn fold_dropship_loadout(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    rules.dropship_loadout.hash_into(rules.phobos(), hasher);
    let general = &rules.general;
    let phase = (
        general.dropship_wait_all,
        general.dropship_countdown,
        general.dropship_start_countdown,
        general.dropship_delivery,
    );
    let unset = (
        false,
        DROPSHIP_COUNTDOWN_DEFAULT,
        DROPSHIP_START_COUNTDOWN_DEFAULT,
        DropshipDeliveryMode::Default,
    );
    if phase != unset {
        phase.hash(hasher);
    }
}

/// Phobos `MultiWeapon.*` techno rules and `Burst.FLH` ART overrides.
fn fold_phobos_multi_weapon(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let mut entries = Vec::new();
    for object in &rules.object_list {
        let (base_burst, elite_burst) = object.burst_flh_entries();
        let has_multi = object.multi_weapon
            || object.multi_weapon_select_count != 2
            || !object.multi_weapon_is_secondary.is_empty();
        if has_multi || !base_burst.is_empty() || !elite_burst.is_empty() {
            entries.push((
                object.id.to_ascii_uppercase(),
                object.multi_weapon,
                object.multi_weapon_select_count,
                object.multi_weapon_is_secondary.as_slice(),
                base_burst,
                elite_burst,
            ));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    if !entries.is_empty() {
        entries.hash(hasher);
    }
}

/// Phobos mind-control globals, per-type limits, overload rows and warhead
/// animation. The older mind-control keys also stay in their inline blocks so
/// their existing tags and saves keep their digests; this part names the full
/// runtime-read set and folds it whenever Phobos is active and any value is
/// non-default.
fn fold_phobos_mind_control(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let globals = (
        rules.mind_control.mind_control_ignore_size,
        rules.mind_control.mind_control_link_visible_to_house.bits(),
        rules.mind_control.multi_mind_control_release_victim,
        rules.mind_control.convert_reset_mind_control,
        rules.mind_control.overload_particle_system_count,
    );
    let default_globals = (
        true,
        crate::rules::phobos_shields::AffectedHouse::ALL.bits(),
        false,
        false,
        5,
    );
    let objects = RuleSet::by_upper_id(rules.object_list.iter().filter_map(|object| {
        let value = (
            object.mind_control_range_limit,
            object.mind_control_ignore_size,
            object.mind_control_size,
            object
                .mind_control_link_visible_to_house
                .map(|house| house.bits()),
            object.multi_mind_control_release_victim,
            object.overload_count.as_ref(),
            object.overload_damage.as_ref(),
            object.overload_frames.as_ref(),
            object.overload_death_sound.as_ref(),
            object.overload_particle_sys.as_ref(),
            object.overload_particle_sys_count,
            object.convert_reset_mind_control,
        );
        (value
            != (
                0, None, 1, None, None, None, None, None, None, None, None, None,
            ))
            .then_some((&object.id, value))
    }));
    let warheads = RuleSet::by_upper_id(rules.warhead_entries().filter_map(|(name, wh)| {
        wh.mind_control_anim
            .as_ref()
            .map(|anim| (name, anim.to_ascii_uppercase()))
    }));
    if globals != default_globals || !objects.is_empty() || !warheads.is_empty() {
        (globals, objects, warheads).hash(hasher);
    }
}

/// Phobos reads Ares' `SuperWeapons=` building list without Ares switching on.
/// The non-Ares case folds here; an Ares game stays in its inline block, and
/// an empty or inactive list folds nothing.
fn fold_phobos_superweapons_list(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() || rules.ares() {
        return;
    }
    let entries: Vec<_> = rules
        .object_list
        .iter()
        .filter(|object| !object.additional_super_weapons().is_empty())
        .map(|object| (&object.id, object.additional_super_weapons()))
        .collect();
    if !entries.is_empty() {
        entries.hash(hasher);
    }
}

/// Phobos `NoQueueUpToEnter`/`NoQueueUpToUnload` global and per-type keys.
fn fold_phobos_no_queue(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let general = &rules.general;
    let globals = (
        general.phobos_no_queue_up_to_enter,
        general.phobos_no_queue_up_to_enter_buildings,
        general.phobos_no_queue_up_to_enter_board_distance,
        general.phobos_no_queue_up_to_unload,
        general.phobos_no_queue_up_to_unload_buildings,
    );
    let mut entries = Vec::new();
    for object in &rules.object_list {
        let fields = (
            object.phobos_no_queue_up_to_enter,
            object.phobos_no_queue_up_to_unload,
            object.phobos_no_queue_up_to_enter_board_distance,
        );
        if fields != (None, None, None) {
            entries.push((object.id.to_ascii_uppercase(), fields));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    if globals != (false, None, 384, false, None) || !entries.is_empty() {
        globals.hash(hasher);
        entries.hash(hasher);
    }
}

/// Phobos `InitialStrength` (every constructed object's starting health) and
/// `InitialStrength.Cloning` (infantry exiting a Cloning=yes building).
/// Values that match the stock answer fold nothing, so a Phobos game without
/// them keeps the digest it had before this part.
fn fold_phobos_initial_strength(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let initial_strengths: BTreeMap<(ObjectCategory, String), i32> = rules
        .object_list
        .iter()
        .filter_map(|object| {
            let strength = object.initial_strength?;
            if strength == object.strength {
                return None;
            }
            Some(((object.category, object.id.to_ascii_uppercase()), strength))
        })
        .collect();
    if !initial_strengths.is_empty() {
        b"initial-strength".hash(hasher);
        initial_strengths.hash(hasher);
    }
    let cloning_initial_strengths: BTreeMap<(ObjectCategory, String), (u64, u64)> = rules
        .object_list
        .iter()
        .filter_map(|object| {
            if object.category != ObjectCategory::Building || !object.cloning {
                return None;
            }
            let range = object.initial_strength_cloning;
            if range.is_single() && range.low.to_bits() == 1.0_f64.to_bits() {
                return None;
            }
            Some((
                (object.category, object.id.to_ascii_uppercase()),
                (
                    range.low.to_bits(),
                    if range.is_single() {
                        0
                    } else {
                        range.high.to_bits()
                    },
                ),
            ))
        })
        .collect();
    if !cloning_initial_strengths.is_empty() {
        b"initial-strength-cloning".hash(hasher);
        cloning_initial_strengths.hash(hasher);
    }
}

/// Phobos extended Gattling rate-down keys. Non-default type values fold the
/// type table; stock values fold nothing.
fn fold_phobos_rate_down(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let changed = rules
        .object_list
        .iter()
        .any(|object| object.phobos_rate_down != Default::default());
    if !changed {
        return;
    }
    rules
        .object_list
        .iter()
        .map(|object| {
            (
                (object.category, object.id.to_ascii_uppercase()),
                object.phobos_rate_down,
            )
        })
        .collect::<BTreeMap<_, _>>()
        .hash(hasher);
}

/// Phobos transport/passenger globals and per-type keys. A game that leaves
/// them at their defaults folds nothing and keeps its previous digest.
fn fold_phobos_transport_passengers(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let transport_passenger_types = rules.object_list.iter().any(|object| {
        object.reload_in_transport().is_some()
            || object.open_topped_range_bonus().is_some()
            || object.open_topped_warp_distance().is_some()
            || object.open_topped_ignore_rangefinding().is_some()
            || object.open_topped_allow_firing_if_deactivated().is_some()
            || object
                .open_topped_allow_firing_if_attacked_by_locomotor()
                .is_some()
            || object.open_topped_share_transport_target().is_some()
            || object.open_topped_decloak_to_fire().is_some()
            || object.open_transport_range_bonus().is_some()
            || object.ammo_shared()
            || object.ammo_shared_group() != -1
            || object.passengers_sync_owner().is_some()
            || object.passengers_sync_owner_revert_on_exit().is_some()
    });
    if !(rules.phobos_globals.transport_globals_changed()
        || rules.garrison_rules.open_transport_range_bonus != 0
        || transport_passenger_types)
    {
        return;
    }
    rules.phobos_globals.reload_in_transport.hash(hasher);
    rules
        .phobos_globals
        .open_topped_ignore_rangefinding
        .hash(hasher);
    rules
        .phobos_globals
        .open_topped_allow_firing_if_deactivated
        .hash(hasher);
    rules
        .phobos_globals
        .open_topped_allow_firing_if_attacked_by_locomotor
        .hash(hasher);
    rules
        .phobos_globals
        .open_topped_share_transport_target
        .hash(hasher);
    rules
        .phobos_globals
        .open_topped_decloak_to_fire
        .hash(hasher);
    rules.phobos_globals.passengers_sync_owner.hash(hasher);
    rules
        .phobos_globals
        .passengers_sync_owner_revert_on_exit
        .hash(hasher);
    rules.garrison_rules.open_transport_range_bonus.hash(hasher);
    for object in &rules.object_list {
        let default = object.reload_in_transport().is_none()
            && object.open_topped_range_bonus().is_none()
            && object.open_topped_warp_distance().is_none()
            && object.open_topped_ignore_rangefinding().is_none()
            && object.open_topped_allow_firing_if_deactivated().is_none()
            && object
                .open_topped_allow_firing_if_attacked_by_locomotor()
                .is_none()
            && object.open_topped_share_transport_target().is_none()
            && object.open_topped_decloak_to_fire().is_none()
            && object.open_transport_range_bonus().is_none()
            && !object.ammo_shared()
            && object.ammo_shared_group() == -1
            && object.passengers_sync_owner().is_none()
            && object.passengers_sync_owner_revert_on_exit().is_none();
        if !default {
            object.id.hash(hasher);
            object.reload_in_transport().hash(hasher);
            object.open_topped_range_bonus().hash(hasher);
            object.open_topped_warp_distance().hash(hasher);
            object.open_topped_ignore_rangefinding().hash(hasher);
            object
                .open_topped_allow_firing_if_deactivated()
                .hash(hasher);
            object
                .open_topped_allow_firing_if_attacked_by_locomotor()
                .hash(hasher);
            object.open_topped_share_transport_target().hash(hasher);
            object.open_topped_decloak_to_fire().hash(hasher);
            object.open_transport_range_bonus().hash(hasher);
            object.ammo_shared().hash(hasher);
            object.ammo_shared_group().hash(hasher);
            object.passengers_sync_owner().hash(hasher);
            object.passengers_sync_owner_revert_on_exit().hash(hasher);
        }
    }
}

/// Phobos `SWTypeExt` extensions and `[General] AISuperWeaponDelay=`. The
/// metadata is folded per superweapon only when it differs from its default,
/// and the weed-charge fields only when set, so rules that use none of these
/// keys keep the digest they had before the part.
fn fold_phobos_superweapon_extensions(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let default = crate::rules::phobos_superweapon::PhobosSuperWeaponMetadata::default();
    let metadata: Vec<_> = rules
        .phobos_super_weapon_metadata
        .iter()
        .filter(|(_, metadata)| **metadata != default)
        .collect();
    let weed_charge: Vec<(&str, bool, Option<i32>)> = rules
        .super_weapon_order
        .iter()
        .filter_map(|name| {
            let sw = rules.super_weapon(name)?;
            (sw.use_weeds || sw.use_weeds_amount.is_some()).then_some((
                name.as_str(),
                sw.use_weeds,
                sw.use_weeds_amount,
            ))
        })
        .collect();
    let ai_delay = rules.general.phobos_ai_super_weapon_delay;
    if metadata.is_empty() && weed_charge.is_empty() && ai_delay.is_none() {
        return;
    }
    metadata.hash(hasher);
    ai_delay.hash(hasher);
    weed_charge.hash(hasher);
}

/// Phobos `BuildLimitGroup.*` per-type blocks and global defaults. A game that
/// leaves every key unset folds nothing and keeps its previous digest.
fn fold_phobos_build_limit_group(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let groups = RuleSet::by_upper_id(
        rules
            .object_list
            .iter()
            .filter(|object| object.build_limit_group.authored)
            .map(|object| (&object.id, &object.build_limit_group)),
    );
    if rules.phobos_globals.build_limit_group_content_if_any_match
        || rules
            .phobos_globals
            .build_limit_group_not_buildable_if_queue_match
        || !groups.is_empty()
    {
        rules
            .phobos_globals
            .build_limit_group_content_if_any_match
            .hash(hasher);
        rules
            .phobos_globals
            .build_limit_group_not_buildable_if_queue_match
            .hash(hasher);
        groups.hash(hasher);
    }
}

/// Phobos `AutoTargetOwnPosition=` / `RevengeWeapon=` techno rules and
/// `SuppressRevengeWeapons=` warhead rules.
fn fold_phobos_autofire_revenge(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let all = crate::rules::phobos_shields::AffectedHouse::ALL;
    let mut techno = Vec::new();
    for object in &rules.object_list {
        if object.auto_target_own_position
            || object.auto_target_own_position_self
            || object.revenge_weapon.is_some()
            || object.revenge_weapon_affects_house != all
        {
            techno.push((
                object.id.to_ascii_uppercase(),
                object.auto_target_own_position,
                object.auto_target_own_position_self,
                object
                    .revenge_weapon
                    .as_deref()
                    .map(str::to_ascii_uppercase),
                object.revenge_weapon_affects_house,
            ));
        }
    }
    techno.sort_by(|a, b| a.0.cmp(&b.0));
    if !techno.is_empty() {
        b"phobos-autofire-revenge-techno".hash(hasher);
        techno.hash(hasher);
    }
    let mut warheads = Vec::new();
    for warhead in &rules.warhead_types {
        if warhead.suppress_revenge_weapons {
            warheads.push((
                warhead.id.to_ascii_uppercase(),
                warhead
                    .suppress_revenge_weapon_types
                    .iter()
                    .map(|name| name.to_ascii_uppercase())
                    .collect::<Vec<_>>(),
            ));
        }
    }
    warheads.sort_by(|a, b| a.0.cmp(&b.0));
    if !warheads.is_empty() {
        b"phobos-autofire-revenge-warhead".hash(hasher);
        warheads.hash(hasher);
    }
}

fn fold_phobos_infantry_vehicle_extensions(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let general = (
        rules.general.only_use_land_sequences,
        rules.general.not_human_random_death_sequence,
        rules.general.amphibious_enter,
        rules.general.amphibious_unload,
        rules.general.jumpjet_tilt,
        rules.general.jumpjet_tilt_forward_accel_factor.to_bits(),
        rules.general.jumpjet_tilt_forward_speed_factor.to_bits(),
        rules
            .general
            .jumpjet_tilt_sideways_rotation_factor
            .to_bits(),
        rules.general.jumpjet_tilt_sideways_speed_factor.to_bits(),
        rules.general.hover_drownable,
    );
    let general_default = (
        false,
        false,
        false,
        false,
        false,
        1.0_f64.to_bits(),
        1.0_f64.to_bits(),
        1.0_f64.to_bits(),
        1.0_f64.to_bits(),
        true,
    );
    if general != general_default {
        b"phobos-infantry-vehicle-general".hash(hasher);
        general.hash(hasher);
    }
    let mut objects: Vec<&crate::rules::object_type::ObjectType> = Vec::new();
    for object in &rules.object_list {
        let simple = (
            object.prone_primary_fire_flh_raw(),
            object.prone_secondary_fire_flh_raw(),
            object.deployed_primary_fire_flh_raw(),
            object.deployed_secondary_fire_flh_raw(),
        );
        let (prone_burst, elite_prone_burst, deployed_burst, elite_deployed_burst) =
            object.infantry_state_burst_entries();
        let has_infantry = object.only_use_land_sequences().is_some()
            || simple != (None, None, None, None)
            || !prone_burst.is_empty()
            || !elite_prone_burst.is_empty()
            || !deployed_burst.is_empty()
            || !elite_deployed_burst.is_empty()
            || object.slaved_owner_when_master_killed()
                != crate::rules::object_type::SlaveChangeOwnerType::Killer
            || object.slaved_free_sound().is_some()
            || object.not_human_random_death_sequence().is_some()
            || object.convert_deploy().is_some()
            || object.convert_undeploy().is_some();
        let has_vehicle = object.ammo_auto_deploy_min() != -1
            || object.ammo_auto_deploy_max() != -1
            || object.ammo_deploy_unlock_min() != -1
            || object.ammo_deploy_unlock_max() != -1
            || object.ammo_add_on_deploy != 0
            || object.amphibious_enter().is_some()
            || object.amphibious_unload().is_some()
            || object.image_condition_yellow().is_some()
            || object.image_condition_red().is_some()
            || object.water_image_condition_yellow().is_some()
            || object.water_image_condition_red().is_some()
            || object.jumpjet_tilt().is_some()
            || object.jumpjet_tilt_forward_accel_factor().is_some()
            || object.jumpjet_tilt_forward_speed_factor().is_some()
            || object.jumpjet_tilt_sideways_rotation_factor().is_some()
            || object.jumpjet_tilt_sideways_speed_factor().is_some()
            || object.turret_response().is_some()
            || object.deploy_skip_passenger_unload()
            || object.deploy_no_passenger()
            || object.deploy_no_tiberium()
            || object.hover_drownable().is_some()
            || object.default_mirage_disguises().is_some()
            || object.fire_up() != -1
            || !object.fire_up_reset_in_retarget()
            || object.barrel_over_turret().is_some()
            || object.barrel_offset() != 0
            || object.extra_barrel_count() != 0
            || !object.extra_barrel_offsets().is_empty();
        if has_infantry || has_vehicle {
            objects.push(object);
        }
    }
    objects.sort_by(|a, b| a.id.to_ascii_uppercase().cmp(&b.id.to_ascii_uppercase()));
    if objects.is_empty() {
        return;
    }
    b"phobos-infantry-vehicle-objects".hash(hasher);
    objects.len().hash(hasher);
    for object in objects {
        object.id.to_ascii_uppercase().hash(hasher);
        object.category.hash(hasher);
        object.only_use_land_sequences().hash(hasher);
        object.prone_primary_fire_flh_raw().hash(hasher);
        object.prone_secondary_fire_flh_raw().hash(hasher);
        object.deployed_primary_fire_flh_raw().hash(hasher);
        object.deployed_secondary_fire_flh_raw().hash(hasher);
        object.infantry_state_bursts_present().hash(hasher);
        let (a, b, c, d) = object.infantry_state_burst_entries();
        a.hash(hasher);
        b.hash(hasher);
        c.hash(hasher);
        d.hash(hasher);
        object.slaved_owner_when_master_killed().hash(hasher);
        object
            .slaved_free_sound()
            .map(str::to_ascii_uppercase)
            .hash(hasher);
        object.not_human_random_death_sequence().hash(hasher);
        object
            .convert_deploy()
            .map(str::to_ascii_uppercase)
            .hash(hasher);
        object
            .convert_undeploy()
            .map(str::to_ascii_uppercase)
            .hash(hasher);
        object.ammo_auto_deploy_min().hash(hasher);
        object.ammo_auto_deploy_max().hash(hasher);
        object.ammo_deploy_unlock_min().hash(hasher);
        object.ammo_deploy_unlock_max().hash(hasher);
        object.ammo_add_on_deploy.hash(hasher);
        object.amphibious_enter().hash(hasher);
        object.amphibious_unload().hash(hasher);
        object
            .image_condition_yellow()
            .map(str::to_ascii_uppercase)
            .hash(hasher);
        object
            .image_condition_red()
            .map(str::to_ascii_uppercase)
            .hash(hasher);
        object
            .water_image_condition_yellow()
            .map(str::to_ascii_uppercase)
            .hash(hasher);
        object
            .water_image_condition_red()
            .map(str::to_ascii_uppercase)
            .hash(hasher);
        object.jumpjet_tilt().hash(hasher);
        object
            .jumpjet_tilt_forward_accel_factor()
            .map(f64::to_bits)
            .hash(hasher);
        object
            .jumpjet_tilt_forward_speed_factor()
            .map(f64::to_bits)
            .hash(hasher);
        object
            .jumpjet_tilt_sideways_rotation_factor()
            .map(f64::to_bits)
            .hash(hasher);
        object
            .jumpjet_tilt_sideways_speed_factor()
            .map(f64::to_bits)
            .hash(hasher);
        object.turret_response().hash(hasher);
        object.deploy_skip_passenger_unload().hash(hasher);
        object.deploy_no_passenger().hash(hasher);
        object.deploy_no_tiberium().hash(hasher);
        object.hover_drownable().hash(hasher);
        object
            .default_mirage_disguises()
            .map(|names| {
                names
                    .iter()
                    .map(|name| name.to_ascii_uppercase())
                    .collect::<Vec<_>>()
            })
            .hash(hasher);
        object.fire_up().hash(hasher);
        object.fire_up_reset_in_retarget().hash(hasher);
        object.barrel_over_turret().hash(hasher);
        object.barrel_offset().hash(hasher);
        object.extra_barrel_count().hash(hasher);
        object.extra_barrel_offsets().hash(hasher);
    }
}

/// Phobos weapon `Burst.Delays=` and `Burst.FireWithinSequence=`: both
/// change how many shots a weapon gets and when, so a match with different
/// values must not start together.
fn fold_phobos_weapon_burst_sequence(rules: &RuleSet, hasher: &mut PartHasher<'_>) {
    if !rules.phobos() {
        return;
    }
    let entries = RuleSet::by_upper_id(
        rules
            .weapon_entries()
            .filter(|(_, weapon)| {
                weapon.phobos_burst_fire_within_sequence || !weapon.phobos_burst_delays.is_empty()
            })
            .map(|(id, weapon)| {
                (
                    id,
                    (
                        weapon.phobos_burst_fire_within_sequence,
                        &weapon.phobos_burst_delays,
                    ),
                )
            }),
    );
    if !entries.is_empty() {
        entries.hash(hasher);
    }
}

/// The hasher a [`DigestPart`] folds into. The part's tag goes in before its
/// first value, so a part that folds nothing leaves the digest as it was.
pub(in crate::rules) struct PartHasher<'a> {
    hasher: &'a mut StateHasher,
    tag: Option<&'static str>,
}

impl PartHasher<'_> {
    fn hasher(&mut self) -> &mut StateHasher {
        if let Some(tag) = self.tag.take() {
            tag.hash(&mut *self.hasher);
        }
        &mut *self.hasher
    }
}

impl Hasher for PartHasher<'_> {
    fn finish(&self) -> u64 {
        self.hasher.finish()
    }

    fn write(&mut self, bytes: &[u8]) {
        self.hasher().write(bytes);
    }

    fn write_u8(&mut self, value: u8) {
        self.hasher().write_u8(value);
    }

    fn write_u16(&mut self, value: u16) {
        self.hasher().write_u16(value);
    }

    fn write_u32(&mut self, value: u32) {
        self.hasher().write_u32(value);
    }

    fn write_u64(&mut self, value: u64) {
        self.hasher().write_u64(value);
    }

    fn write_u128(&mut self, value: u128) {
        self.hasher().write_u128(value);
    }

    fn write_usize(&mut self, value: usize) {
        self.hasher().write_usize(value);
    }

    fn write_i8(&mut self, value: i8) {
        self.hasher().write_i8(value);
    }

    fn write_i16(&mut self, value: i16) {
        self.hasher().write_i16(value);
    }

    fn write_i32(&mut self, value: i32) {
        self.hasher().write_i32(value);
    }

    fn write_i64(&mut self, value: i64) {
        self.hasher().write_i64(value);
    }

    fn write_i128(&mut self, value: i128) {
        self.hasher().write_i128(value);
    }

    fn write_isize(&mut self, value: isize) {
        self.hasher().write_isize(value);
    }
}

impl RuleSet {
    /// The digest of the inline parts, then of `parts` in order.
    pub(super) fn digest_with(&self, parts: &[DigestPart]) -> u64 {
        let mut hasher = self.config_hash_parts();
        for part in parts {
            (part.fold)(
                self,
                &mut PartHasher {
                    hasher: &mut hasher,
                    tag: Some(part.tag),
                },
            );
        }
        hasher.finish()
    }

    /// Whether `saved`, the digest of a player save written in `layout`, is
    /// these rules' digest without some of the newest [`LATER_PARTS`]: the
    /// parts added while `layout` was the newest save layout, which a save of
    /// that layout may predate. Saves of an older layout are converted, so
    /// they never come here. The caller compares the whole digest first.
    pub fn matches_save_without_newest_parts(&self, layout: u32, saved: u64) -> bool {
        self.matches_without_newest(LATER_PARTS, layout, saved)
    }

    fn matches_without_newest(&self, parts: &[DigestPart], layout: u32, saved: u64) -> bool {
        let newest = parts
            .iter()
            .rev()
            .take_while(|part| part.under == layout)
            .count();
        (parts.len() - newest..parts.len()).any(|kept| self.digest_with(&parts[..kept]) == saved)
    }

    /// Test builds only: each later part's tag and the save layout it was
    /// added under, oldest first.
    #[cfg(any(test, feature = "test-support"))]
    pub fn later_digest_part_layouts() -> impl Iterator<Item = (&'static str, u32)> {
        LATER_PARTS.iter().map(|part| (part.tag, part.under))
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "later_parts_tests.rs"]
mod tests;
