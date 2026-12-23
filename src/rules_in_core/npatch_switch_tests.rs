//! The per-game NPatch switch (`rules::npatch_switch`): a key only an NPatch
//! reader reads turns NPatch on, the same key read by a stock or Ares reader
//! does not, and retail data leaves the switch off.

use crate::rules::ares_switch;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::npatch_switch;
use crate::rules::ruleset::RuleSet;
use crate::util::npatch_launch::NpatchSetting;

fn rules_with(ini: &str, setting: NpatchSetting) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(ini))
        .with_npatch_setting(setting)
        .process()
        .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

/// The switch's answer for one recorded projection over `read`, with no pass
/// read of its own.
fn decides(ini: &IniFile, read: impl FnOnce(&IniSection)) -> bool {
    let (_, reads) = ares_switch::record(|| read(ini.section("General").unwrap()));
    npatch_switch::NPatchInputs::default().decide(None, &reads)
}

/// A key only an NPatch reader found turns NPatch on. The same key read by a
/// stock or an Ares reader is theirs, so it turns neither extension on.
#[test]
fn an_npatch_only_key_turns_npatch_on() {
    let ini = IniFile::from_str("[General]\nVehicleParachute=PARACH\n");
    assert!(decides(&ini, |section| {
        npatch_switch::npatch_read(|| section.read_name("VehicleParachute", 2048));
    }));
    assert!(!decides(&ini, |section| {
        section.read_name("VehicleParachute", 2048);
    }));
    assert!(!decides(&ini, |section| {
        let _ares = ares_switch::ares_reads();
        section.read_name("VehicleParachute", 2048);
    }));
}

/// A TechnoType key read during the passes reaches the switch through
/// `NPatchInputs`, before the projection runs.
#[test]
fn a_pass_key_turns_npatch_on() {
    let ini = IniFile::from_str("[TANK]\nAIBuildLimit=2\n");
    let (_, reads) = ares_switch::record(|| {
        npatch_switch::npatch_read(|| {
            ini.section("TANK")
                .unwrap()
                .read_int("AIBuildLimit", i32::MAX);
        });
    });
    let projection = ares_switch::record(|| {}).1;
    assert!(
        npatch_switch::NPatchInputs::from_passes(&reads, Default::default())
            .decide(None, &projection)
    );
}

/// The launch setting changes what a match plays without changing a byte of
/// its rules, so the config hash must differ from Auto's.
#[test]
fn the_launch_setting_changes_the_config_hash() {
    let auto = rules_with("[General]\n", NpatchSetting::Auto);
    let on = rules_with("[General]\n", NpatchSetting::On);
    assert!(!auto.npatch());
    assert!(on.npatch());
    assert_ne!(auto.simulation_config_hash(), on.simulation_config_hash());
}

/// The fixes change what a match plays, so a game with the same files and
/// feature key but no master switch must not agree with one that has it.
#[test]
fn the_fix_master_switch_changes_the_config_hash() {
    let mut feature = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nDisableParallelAIQueues=yes\n",
    ))
    .unwrap();
    let hash = feature.simulation_config_hash();
    feature.set_npatch_fixes_for_test(true);
    assert_ne!(hash, feature.simulation_config_hash());
}

/// A save carries the pass keys with the processed rules, so a loaded game
/// reaches the same answer from the same files.
#[test]
fn saved_npatch_inputs_restore_the_switch() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::util::save_codec;

    let processed = RulesLayerStack::new(IniFile::from_str(
        "[Animations]\n0=VEHCHUTE\n[General]\nVehicleParachute=VEHCHUTE\n",
    ))
    .process_with_fixed_art(&IniFile::from_str("[VEHCHUTE]\nRate=900\n"))
    .unwrap();
    let bytes = save_codec::serialize(&processed).unwrap();
    let restored =
        RuleSet::from_processed_rules(&save_codec::deserialize(&bytes).unwrap()).unwrap();
    assert!(restored.npatch());
    assert_eq!(
        restored.general.vehicle_parachute.as_deref(),
        Some("VEHCHUTE")
    );
}

/// A save carries the player's launch setting with the processed rules, so
/// a loaded game keeps On even where the data says no.
#[test]
fn a_save_restores_the_launch_setting() {
    use crate::util::save_codec;

    let processed = RulesLayerStack::new(IniFile::from_str("[General]\nNPatch=no\n"))
        .with_npatch_setting(NpatchSetting::On)
        .process()
        .unwrap();
    let bytes = save_codec::serialize(&processed).unwrap();
    let restored =
        RuleSet::from_processed_rules(&save_codec::deserialize(&bytes).unwrap()).unwrap();
    assert!(restored.npatch());
    assert!(restored.npatch_fixes());
}

#[test]
fn an_invalid_overlay_wall_keeps_the_stock_side_mapping() {
    for walls in [
        ",26,243,250",
        "2,26,,250",
        "2,26,   ,250",
        "2,26,243,",
        "2,26,abc,250",
        "2,26,243,65536,251",
        "2,26,65535,250",
        "2,26,0x1,250",
        "2,26,1a,250",
        "2,26,-1,250",
    ] {
        let rules = rules_with(
            &format!("[General]\nOverlayWalls={walls}\n"),
            NpatchSetting::Auto,
        );
        let types = &rules.general.building_types;
        assert!(types.overlay_walls.is_empty(), "{walls}");
        assert_eq!(types.wall_overlay_for_side(2), 243);
        assert_eq!(types.wall_overlay_for_side(3), 250);
        assert!(!types.is_wall_overlay(0));
    }
    let rules = rules_with(
        "[General]\nOverlayWalls= 2, 26, 0, 255\n",
        NpatchSetting::Auto,
    );
    assert_eq!(rules.general.building_types.overlay_walls, [2, 26, 0, 255]);
}

#[test]
fn a_malformed_later_wall_list_keeps_the_entire_previous_mapping() {
    use crate::rules::native_processing::RulesLayerKind;

    let mut stack =
        RulesLayerStack::new(IniFile::from_str("[General]\nOverlayWalls=2,26,41,42,43\n"));
    stack.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nOverlayWalls=2,26,,55\n"),
    );
    // A generated value can exceed the normal text loader's line limit.
    // Truncating before parsing would turn this into a valid shorter list.
    let mut scenario = IniFile::from_str("[General]\n");
    scenario
        .projection_section_mut("General")
        .set("OverlayWalls", &format!("2,26,77{},bad", " ".repeat(512)));
    stack.push(RulesLayerKind::Scenario, scenario);
    let rules = RuleSet::from_processed_rules(&stack.process().unwrap()).unwrap();
    let types = &rules.general.building_types;
    assert!(rules.npatch());
    assert_eq!(types.overlay_walls, [2, 26, 41, 42, 43]);
    assert_eq!(types.wall_overlay_for_side(2), 41);
    assert_eq!(types.wall_overlay_for_side(4), 43);
    assert!(types.is_wall_overlay(42));
    assert!(!types.is_wall_overlay(55));
}

/// NPatch's generic gate, overlay-wall and random-country keys are read as
/// one KeyReads group and turn the per-game switch on.
#[test]
fn npatch_side_features_are_read_and_turn_npatch_on() {
    let rules = rules_with(
        "[General]\n\
         SideGateOne=,,YAGATE\nSideGateTwo=,,YAGATE2\n\
         OverlayWalls=2,26,243,250,251\nPlayableCountries=12\n",
        NpatchSetting::Auto,
    );
    assert!(rules.npatch());
    assert_eq!(
        rules.general.building_types.side_gate_one[2].as_deref(),
        Some("YAGATE")
    );
    assert_eq!(
        rules.general.building_types.side_gate_two[2].as_deref(),
        Some("YAGATE2")
    );
    assert_eq!(
        rules.general.building_types.overlay_walls,
        vec![2, 26, 243, 250, 251]
    );
    assert_eq!(rules.general.building_types.playable_countries, Some(12));
    let baseline = rules_with("[General]\n", NpatchSetting::Auto);
    assert_ne!(
        rules.simulation_config_hash(),
        baseline.simulation_config_hash()
    );
}

#[test]
fn the_removed_fourth_keys_no_longer_select_a_gate() {
    let rules = rules_with(
        "[General]\nThirdGateOne=YAGATE\nFourthGateOne=FGATE\n",
        NpatchSetting::Auto,
    );
    assert!(!rules.npatch());
    assert!(rules.general.building_types.side_gate_one.is_empty());
}

#[test]
fn a_side_gate_list_alone_turns_npatch_on() {
    let rules = rules_with("[General]\nSideGateOne=,,YAGATE\n", NpatchSetting::Auto);
    assert!(rules.npatch());
    assert_eq!(
        rules.general.building_types.side_gate_one[2].as_deref(),
        Some("YAGATE")
    );
}

#[test]
fn playable_countries_alone_turns_npatch_on() {
    let rules = rules_with("[General]\nPlayableCountries=4\n", NpatchSetting::Auto);
    assert!(rules.npatch());
    assert_eq!(rules.general.building_types.playable_countries, Some(4));
}

/// `SideGateOne/Two=` are side-indexed lists: an empty token keeps its slot,
/// so a fifth Side does not shift the fourth Side's gate.
#[test]
fn npatch_side_gate_lists_keep_their_side_index() {
    let rules = rules_with(
        "[General]\nSideGateOne=,,YAGATE,FGATE,XGATE\n\
         SideGateTwo=,,YAGATE2,FGATE2,XGATE2\n\
         OverlayWalls=2,26,243,250,251\n",
        NpatchSetting::Auto,
    );
    assert!(rules.npatch());
    let gates_one = &rules.general.building_types.side_gate_one;
    let gates_two = &rules.general.building_types.side_gate_two;
    assert_eq!(gates_one.len(), 5);
    assert_eq!(gates_two.len(), 5);
    assert_eq!(gates_one[0].as_deref(), None);
    assert_eq!(gates_one[2].as_deref(), Some("YAGATE"));
    assert_eq!(gates_one[3].as_deref(), Some("FGATE"));
    assert_eq!(gates_one[4].as_deref(), Some("XGATE"));
    let baseline = rules_with("[General]\n", NpatchSetting::Auto);
    assert_ne!(
        rules.simulation_config_hash(),
        baseline.simulation_config_hash()
    );
}

const NPATCH_ACTION_INI: &str = "[SuperWeaponTypes]\n\
    0=IronCurtainSpecial\n\
    [IronCurtainSpecial]\n\
    Type=IronCurtain\n\
    Action=NewIronCurtain\n";

/// NPatch's extra `Action=` names are a feature key, but `NPatch=Off` and
/// `[General] NPatch=no` still own the answer: a stock game must not keep the
/// name and launch where gamemd keeps None.
#[test]
fn npatch_superweapon_action_names_follow_the_switch() {
    let auto = rules_with(NPATCH_ACTION_INI, NpatchSetting::Auto);
    assert!(auto.npatch());
    assert_eq!(
        auto.super_weapon("IronCurtainSpecial")
            .unwrap()
            .action
            .as_deref(),
        Some("NewIronCurtain")
    );

    let on = rules_with(NPATCH_ACTION_INI, NpatchSetting::On);
    assert!(on.npatch());
    assert_eq!(
        on.super_weapon("IronCurtainSpecial")
            .unwrap()
            .action
            .as_deref(),
        Some("NewIronCurtain")
    );

    let off = rules_with(NPATCH_ACTION_INI, NpatchSetting::Off);
    assert!(!off.npatch());
    assert_eq!(
        off.super_weapon("IronCurtainSpecial")
            .unwrap()
            .action
            .as_deref(),
        None
    );

    let no = rules_with(
        "[General]\nNPatch=no\n\
         [SuperWeaponTypes]\n0=IronCurtainSpecial\n\
         [IronCurtainSpecial]\nType=IronCurtain\nAction=NewIronCurtain\n",
        NpatchSetting::Auto,
    );
    assert!(!no.npatch());
    assert_eq!(
        no.super_weapon("IronCurtainSpecial")
            .unwrap()
            .action
            .as_deref(),
        None
    );
}

/// Saving and restoring processed rules with an NPatch superweapon `Action=`
/// preserves the recorded key and keeps NPatch enabled.
#[test]
fn saved_npatch_superweapon_action_restores_the_switch() {
    use crate::util::save_codec;

    let processed = RulesLayerStack::new(IniFile::from_str(NPATCH_ACTION_INI))
        .with_npatch_setting(NpatchSetting::Auto)
        .process()
        .unwrap();
    let bytes = save_codec::serialize(&processed).unwrap();
    let restored =
        RuleSet::from_processed_rules(&save_codec::deserialize(&bytes).unwrap()).unwrap();
    assert!(restored.npatch());
    assert_eq!(
        restored
            .super_weapon("IronCurtainSpecial")
            .unwrap()
            .action
            .as_deref(),
        Some("NewIronCurtain")
    );
}

/// A retail skirmish map holds no key that only an NPatch reader reads, so the
/// switch stays off where Ares stays off.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_data_keeps_npatch_off() {
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    use crate::rules::retail_ini_fixture::{retail_assets, retail_rules_owner};

    let Some((root, mut assets)) = retail_assets() else {
        return;
    };
    assets.register_neutral_archives().unwrap();
    let map =
        crate::map::source::load_map_by_name_or_path_with_assets(&root, "XMP03T4.MAP", &assets)
            .unwrap();
    let roster = crate::rules::retail_sources::select_ini(&assets, "MPModesMD.ini").unwrap();
    let modes = crate::skirmish_modes::skirmish_modes_from_selected_ini(
        &assets,
        &roster.ini,
        &roster.source.source_archive,
    )
    .unwrap();
    let mode = modes.first().expect("retail modes");
    let mode_ini =
        crate::rules::retail_sources::select_mode_ini(&assets, Some(&mode.override_file)).unwrap();
    let mut owner: NativeRulesProcessOwner = retail_rules_owner(&assets).with_ares_mix(false);
    let rules = owner
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(mode_ini.as_ref()),
            &map.map.ini,
        )
        .unwrap()
        .into_parts()
        .0;
    assert!(!rules.ares(), "{}", mode.override_file);
    assert!(!rules.npatch(), "{}", mode.override_file);
}

/// VERA improvement: all five default-on polish switches read `true` by default
/// (and on explicit `=yes`), read `false` on explicit `=no`, preserve stock
/// default `simulation_config_hash` when on, and produce distinct
/// `simulation_config_hash` values when explicitly turned off.
#[test]
fn default_polish_switches_preserve_default_config_hash_and_differ_when_off() {
    let base = RuleSet::from_ini(&IniFile::from_str("[General]\n")).unwrap();
    assert!(base.general.pause_uncaptured_tech_anims);
    assert!(base.general.stop_sold_gattling_sound);
    assert!(base.general.unselectable_spawned_aircraft);
    assert!(base.general.reset_scenario_screen_shake);
    assert!(base.general.clear_held_scroll_keys_on_pause);

    type FieldAccessor = fn(&crate::rules::ruleset::GeneralRules) -> bool;
    type FieldMutator = fn(&mut crate::rules::ruleset::GeneralRules, bool);
    let switches: [(&str, FieldAccessor, FieldMutator); 5] = [
        (
            "PauseUncapturedTechAnims",
            |g| g.pause_uncaptured_tech_anims,
            |g, v| g.pause_uncaptured_tech_anims = v,
        ),
        (
            "StopSoldGattlingSound",
            |g| g.stop_sold_gattling_sound,
            |g, v| g.stop_sold_gattling_sound = v,
        ),
        (
            "UnselectableSpawnedAircraft",
            |g| g.unselectable_spawned_aircraft,
            |g, v| g.unselectable_spawned_aircraft = v,
        ),
        (
            "ResetScenarioScreenShake",
            |g| g.reset_scenario_screen_shake,
            |g, v| g.reset_scenario_screen_shake = v,
        ),
        (
            "ClearHeldScrollKeysOnPause",
            |g| g.clear_held_scroll_keys_on_pause,
            |g, v| g.clear_held_scroll_keys_on_pause = v,
        ),
    ];

    let mut seen_hashes = std::collections::HashSet::new();
    let base_hash = base.simulation_config_hash();
    seen_hashes.insert(base_hash);
    for (key, get, set) in switches {
        let explicit_yes =
            RuleSet::from_ini(&IniFile::from_str(&format!("[General]\n{key}=yes\n"))).unwrap();
        assert!(get(&explicit_yes.general), "{key}=yes must parse as true");
        assert!(
            !explicit_yes.npatch() && !explicit_yes.ares(),
            "{key}=yes must not activate NPatch or Ares"
        );

        let explicit_no =
            RuleSet::from_ini(&IniFile::from_str(&format!("[General]\n{key}=no\n"))).unwrap();
        assert!(!get(&explicit_no.general), "{key}=no must parse as false");
        assert!(
            !explicit_no.npatch() && !explicit_no.ares(),
            "{key}=no must not activate NPatch or Ares"
        );

        // Compare on a clone of `base` (identical `source_ini_hash`) so we
        // verify the switch's own hash domain directly.
        let mut flipped = base.clone();
        set(&mut flipped.general, false);
        let off_hash = flipped.simulation_config_hash();
        assert_ne!(
            off_hash, base_hash,
            "explicit {key}=no must hash differently from default"
        );
        assert!(
            seen_hashes.insert(off_hash),
            "explicit {key}=no must have its own distinct simulation_config_hash tag"
        );
        set(&mut flipped.general, true);
        assert_eq!(
            flipped.simulation_config_hash(),
            base_hash,
            "re-enabling {key} must restore the default simulation_config_hash"
        );
    }
}

/// `AlternateSingleBurstUnitSides=` (#2949, VERA's form): without the key Fix
/// Original Gameplay Bugs decides it; an explicit key decides it whatever the
/// switch says. Stock rules keep their config hash; each explicit value and
/// the switch hash apart, and `=yes` adds no tag of its own (the digest saves
/// and replays written before the key followed the switch carry), its key
/// text alone setting it apart from stock.
#[test]
fn alternate_single_burst_unit_sides_follows_the_switch_unless_set() {
    let read = |text: &str| RuleSet::from_ini(&IniFile::from_str(text)).unwrap();
    let base = read("[General]\n");
    assert_eq!(base.general.alternate_single_burst_unit_sides, None);
    assert!(!base.alternates_single_burst_unit_sides());
    let fix = read("[General]\nFixOriginalBugs=yes\n");
    assert!(fix.alternates_single_burst_unit_sides());
    let yes = read("[General]\nAlternateSingleBurstUnitSides=yes\n");
    assert!(yes.alternates_single_burst_unit_sides());
    let fix_no = read("[General]\nFixOriginalBugs=yes\nAlternateSingleBurstUnitSides=no\n");
    assert!(!fix_no.alternates_single_burst_unit_sides());
    assert!(!fix_no.npatch() && !fix_no.ares());

    let no = read("[General]\nAlternateSingleBurstUnitSides=no\n");
    let mut hashes = std::collections::HashSet::new();
    for rules in [&base, &fix, &yes, &no, &fix_no] {
        assert!(hashes.insert(rules.simulation_config_hash()));
    }
    let mut untagged = yes.clone();
    untagged.general.alternate_single_burst_unit_sides = None;
    assert_eq!(
        untagged.simulation_config_hash(),
        yes.simulation_config_hash()
    );
    let mut tagged = base.clone();
    tagged.general.alternate_single_burst_unit_sides = Some(false);
    assert_ne!(
        tagged.simulation_config_hash(),
        base.simulation_config_hash()
    );
}
