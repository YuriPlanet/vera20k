//! Phobos infantry and vehicle extension keys: rule reading, defaults and
//! the Phobos switch.
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::SlaveChangeOwnerType;
use crate::rules::ruleset::RuleSet;

fn rules_in(
    global: &str,
    inf_rules: &str,
    veh_rules: &str,
    inf_art: &str,
    veh_art: &str,
) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[General]\n{global}[InfantryTypes]\n0=INF\n[VehicleTypes]\n0=VEH\n\
         [INF]\nStrength=100\n{inf_rules}[VEH]\nStrength=100\n{veh_rules}"
    ));
    let art = IniFile::from_str(&format!("[INF]\n{inf_art}[VEH]\n{veh_art}"));
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("rules with art read");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn make_rules(
    global: &str,
    inf_rules: &str,
    veh_rules: &str,
    inf_art: &str,
    veh_art: &str,
) -> RuleSet {
    rules_in(global, inf_rules, veh_rules, inf_art, veh_art)
}

#[test]
fn infantry_art_state_offsets_and_burst_tables_are_read() {
    let rules = make_rules(
        "Phobos=yes\n",
        "",
        "",
        "PronePrimaryFireFLH=1,2,3\nProneSecondaryFireFLH=4,5,6\n\
         DeployedPrimaryFireFLH=7,8,9\nDeployedSecondaryFireFLH=10,11,12\n\
         PronePrimaryFireFLH.Burst0=21,22,23\nPronePrimaryFireFLH.Burst2=29,29,29\n\
         ProneSecondaryFireFLH.Burst1=31,32,33\n\
         ElitePronePrimaryFireFLH.Burst0=41,42,43\n\
         DeployedPrimaryFireFLH.Burst0=51,52,53\n\
         EliteDeployedSecondaryFireFLH.Burst0=61,62,63\n",
        "",
    );
    let ty = rules.object("INF").expect("INF type");
    assert_eq!(ty.prone_primary_fire_flh_raw(), Some([1, 2, 3]));
    assert_eq!(ty.deployed_secondary_fire_flh_raw(), Some([10, 11, 12]));
    assert!(ty.infantry_state_bursts_present());
    let prone = |weapon, elite, burst| {
        ty.infantry_state_burst_flh(weapon, elite, burst, false, true)
            .map(|flh| [flh.forward, flh.lateral, flh.height])
    };
    assert_eq!(prone(0, false, 0), Some([21, 22, 23]));
    // ParseBurstFLHs stops at the first missing Burst index: Burst1 and the
    // later Burst2 key are absent from the parsed table.
    assert_eq!(prone(1, false, 1), None);
    assert_eq!(prone(0, true, 0), Some([41, 42, 43]));
    assert_eq!(
        prone(0, true, 1),
        None,
        "elite state table does not fall back"
    );
    assert_eq!(prone(0, false, 1), None);
    assert_eq!(prone(0, false, 2), None);
    let deployed = |weapon, elite, burst| {
        ty.infantry_state_burst_flh(weapon, elite, burst, true, false)
            .map(|flh| [flh.forward, flh.lateral, flh.height])
    };
    assert_eq!(deployed(0, false, 0), Some([51, 52, 53]));
    assert_eq!(
        deployed(1, false, 0),
        Some([0, 0, 0]),
        "elite-only entry leaves its base slot at zero"
    );
    assert_eq!(deployed(1, true, 0), Some([61, 62, 63]));
    assert_eq!(
        ty.infantry_state_flh(0, false, true)
            .map(|flh| [flh.forward, flh.lateral, flh.height]),
        Some([1, 2, 3])
    );
    assert_eq!(
        ty.infantry_state_flh(1, true, true)
            .map(|flh| [flh.forward, flh.lateral, flh.height]),
        Some([10, 11, 12])
    );
}

#[test]
fn infantry_skill_keys_read_with_phobos_defaults_and_switch() {
    let rules = make_rules(
        "Phobos=yes\n",
        "Slaved.OwnerWhenMasterKilled=Neutral\nSlavesFreeSound=SlaveFree\n\
         NotHuman.RandomDeathSequence=yes\nConvert.Deploy=SLAVED\nConvert.Undeploy=MUTANT\n",
        "",
        "OnlyUseLandSequences=yes\n",
        "",
    );
    let ty = rules.object("INF").expect("INF type");
    assert_eq!(
        ty.slaved_owner_when_master_killed(),
        SlaveChangeOwnerType::Neutral
    );
    assert_eq!(ty.slaved_free_sound(), Some("SlaveFree"));
    assert_eq!(ty.not_human_random_death_sequence(), Some(true));
    assert!(rules.not_human_random_death_sequence_for(ty));
    assert_eq!(ty.convert_deploy(), Some("SLAVED"));
    assert_eq!(ty.convert_undeploy(), Some("MUTANT"));
    assert_eq!(ty.only_use_land_sequences(), Some(true));
    assert!(rules.only_use_land_sequences_for(ty));

    let defaults = make_rules("Phobos=yes\n", "", "", "", "");
    let ty = defaults.object("INF").unwrap();
    assert_eq!(
        ty.slaved_owner_when_master_killed(),
        SlaveChangeOwnerType::Killer
    );
    assert_eq!(ty.not_human_random_death_sequence(), None);
    assert!(!defaults.not_human_random_death_sequence_for(ty));
    assert!(!defaults.only_use_land_sequences_for(ty));

    let off = make_rules(
        "Phobos=no\nOnlyUseLandSequences=yes\nNotHuman.RandomDeathSequence=yes\n",
        "Slaved.OwnerWhenMasterKilled=Suicide\n",
        "",
        "OnlyUseLandSequences=yes\n",
        "",
    );
    let ty = off.object("INF").unwrap();
    assert!(!off.only_use_land_sequences_for(ty));
    assert!(!off.not_human_random_death_sequence_for(ty));
}

#[test]
fn vehicle_rules_read_and_fall_back_to_general_audio_visual() {
    let rules = make_rules(
        "Phobos=yes\nAmphibiousEnter=yes\nAmphibiousUnload=yes\nHoverDrownable=no\n\
         [AudioVisual]\nJumpjetTilt=yes\nJumpjetTilt.ForwardAccelFactor=2.0\n\
         JumpjetTilt.ForwardSpeedFactor=3.0\nJumpjetTilt.SidewaysRotationFactor=4.0\n\
         JumpjetTilt.SidewaysSpeedFactor=5.0\n",
        "",
        "AmphibiousEnter=no\nAmphibiousUnload=no\nHoverDrownable=yes\n\
         Ammo.AutoDeployMinimumAmount=2\nAmmo.AutoDeployMaximumAmount=5\n\
         Ammo.DeployUnlockMinimumAmount=1\nAmmo.DeployUnlockMaximumAmount=4\n\
         Image.ConditionYellow=VEH_Y\nImage.ConditionRed=VEH_R\n\
         WaterImage.ConditionYellow=VEH_WY\nWaterImage.ConditionRed=VEH_WR\n\
         JumpjetTilt=no\nJumpjetTilt.ForwardAccelFactor=6.0\n\
         TurretResponse=no\nDeploy.SkipPassengerUnload=yes\nDeploy.NoPassenger=yes\n\
         Deploy.NoTiberium=yes\nDefaultMirageDisguises=TREE1, TREE2\n",
        "",
        "FireUp=4\nFireUp.ResetInRetarget=no\nBarrelOverTurret=yes\nBarrelOffset=12\n\
         ExtraBarrelCount=2\nExtraBarrelOffset0=7\nExtraBarrelOffset1=-3\n\
         ExtraTurretCount=1\nExtraTurretOffset0=9,8,7\nBurstPerTurret=2\n",
    );
    let ty = rules.object("VEH").expect("VEH type");
    assert_eq!(ty.ammo_auto_deploy_min(), 2);
    assert_eq!(ty.ammo_auto_deploy_max(), 5);
    assert_eq!(ty.ammo_deploy_unlock_min(), 1);
    assert_eq!(ty.ammo_deploy_unlock_max(), 4);
    assert!(!rules.amphibious_enter_for(ty));
    assert!(!rules.amphibious_unload_for(ty));
    assert!(rules.hover_drownable_for(ty));
    assert_eq!(ty.image_condition_yellow(), Some("VEH_Y"));
    assert_eq!(ty.image_condition_red(), Some("VEH_R"));
    assert_eq!(ty.water_image_condition_yellow(), Some("VEH_WY"));
    assert_eq!(ty.water_image_condition_red(), Some("VEH_WR"));
    assert!(!rules.jumpjet_tilt_for(ty));
    assert_eq!(rules.jumpjet_tilt_forward_accel_factor_for(ty), 6.0);
    assert_eq!(rules.jumpjet_tilt_forward_speed_factor_for(ty), 3.0);
    assert_eq!(rules.jumpjet_tilt_sideways_rotation_factor_for(ty), 4.0);
    assert_eq!(rules.jumpjet_tilt_sideways_speed_factor_for(ty), 5.0);
    assert_eq!(ty.turret_response(), Some(false));
    assert!(ty.deploy_skip_passenger_unload());
    assert!(ty.deploy_no_passenger());
    assert!(ty.deploy_no_tiberium());
    assert_eq!(
        rules.default_mirage_disguises_for(ty),
        &["TREE1".to_owned(), "TREE2".to_owned()]
    );
    assert_eq!(ty.fire_up(), 4);
    assert!(!ty.fire_up_reset_in_retarget());
    assert_eq!(ty.barrel_over_turret(), Some(true));
    assert_eq!(ty.barrel_offset(), 12);
    assert_eq!(ty.extra_barrel_count(), 2);
    assert_eq!(ty.extra_barrel_offset(0), 7);
    assert_eq!(ty.extra_barrel_offset(1), -3);
    assert_eq!(ty.extra_barrel_offset(2), 0);
    assert_eq!(ty.extra_turret_count(), 1);
    assert_eq!(
        ty.extra_turret_offset(0)
            .map(|flh| [flh.forward, flh.lateral, flh.height]),
        Some([9, 8, 7])
    );
    assert_eq!(ty.burst_per_turret(), 2);

    let defaults = make_rules("Phobos=yes\n", "", "", "", "");
    let ty = defaults.object("VEH").unwrap();
    assert_eq!(ty.ammo_auto_deploy_min(), -1);
    assert_eq!(ty.ammo_deploy_unlock_max(), -1);
    assert!(defaults.hover_drownable_for(ty));
    assert!(!defaults.amphibious_enter_for(ty));
    assert_eq!(ty.turret_response(), None);
    assert_eq!(ty.fire_up(), -1);
    assert!(ty.fire_up_reset_in_retarget());
    assert_eq!(ty.barrel_over_turret(), None);
    assert_eq!(ty.extra_barrel_count(), 0);
    assert_eq!(defaults.jumpjet_tilt_forward_accel_factor_for(ty), 1.0);
    assert_eq!(defaults.default_mirage_disguises_for(ty).len(), 0);
}

#[test]
fn default_mirage_disguises_default_token_falls_back_to_general() {
    let rules = make_rules(
        "Phobos=yes\nDefaultMirageDisguises=TREE_GLOBAL\n",
        "",
        "DefaultMirageDisguises=<DEFAULT>\n",
        "",
        "",
    );
    let ty = rules.object("VEH").expect("VEH type");
    assert_eq!(
        ty.default_mirage_disguises(),
        None,
        "NullableVector `<default>` clears the per-type override"
    );
    assert_eq!(
        rules.default_mirage_disguises_for(ty),
        &["TREE_GLOBAL".to_owned()]
    );
}

#[test]
fn vehicle_art_keys_are_not_read_on_infantry_and_condition_names_clear_on_none() {
    let rules = make_rules(
        "Phobos=yes\n",
        "",
        "Image.ConditionYellow=none\n",
        "FireUp=3\nExtraBarrelCount=2\n",
        "ExtraTurretCount=0\nBurstPerTurret=4\n",
    );
    let inf = rules.object("INF").unwrap();
    assert_eq!(inf.fire_up(), -1);
    assert_eq!(inf.extra_barrel_count(), 0);
    assert_eq!(rules.object("VEH").unwrap().image_condition_yellow(), None);
    let veh = rules.object("VEH").unwrap();
    assert_eq!(veh.extra_turret_count(), 0);
    assert_eq!(veh.burst_per_turret(), 0);
}

#[test]
fn weapon_burst_delays_and_fire_within_sequence_read_only_under_phobos() {
    let weapon_rules = |phobos: &str, extra: &str| {
        let ini = IniFile::from_str(&format!(
            "[General]\nPhobos={phobos}\n[VehicleTypes]\n0=VEH\n[VEH]\nStrength=100\nPrimary=GUN\n\
             [WeaponTypes]\n0=GUN\n[GUN]\nDamage=1\nRange=3\nROF=10\nSpeed=100\n\
             Projectile=P\nWarhead=W\nBurst=3\n{extra}\
             [Projectiles]\n0=P\n[P]\nInviso=yes\n\
             [Warheads]\n0=W\n[W]\nVerses=100%\n"
        ));
        RuleSet::from_ini(&ini).expect("weapon rules")
    };
    let rules = weapon_rules("yes", "Burst.Delays=4, 7\nBurst.FireWithinSequence=yes\n");
    let weapon = rules.weapon("GUN").expect("GUN weapon");
    assert_eq!(weapon.phobos_burst_delays, vec![4, 7]);
    assert!(weapon.phobos_burst_fire_within_sequence);
    assert_eq!(weapon.burst_delay(0), 0);
    assert_eq!(weapon.burst_delay(1), 4);
    assert_eq!(weapon.burst_delay(2), 7);
    assert_eq!(
        weapon.burst_delay(3),
        7,
        "past the list reuses its last entry"
    );
    assert!(weapon.burst_fire_within_sequence(true));
    assert!(!weapon.burst_fire_within_sequence(false));

    let off = weapon_rules("no", "Burst.Delays=4, 7\nBurst.FireWithinSequence=yes\n");
    assert!(!off.phobos());
    let weapon = off.weapon("GUN").expect("GUN weapon");
    assert!(!weapon.burst_fire_within_sequence(off.phobos()));
    assert_eq!(weapon.burst_delay(1), 4, "raw parse stays on the type");
    assert!(!weapon.burst_fire_within_sequence(false));

    let defaults = weapon_rules("yes", "");
    let weapon = defaults.weapon("GUN").unwrap();
    assert!(weapon.phobos_burst_delays.is_empty());
    assert!(!weapon.phobos_burst_fire_within_sequence);
    assert_eq!(weapon.burst_delay(1), -1);
}
