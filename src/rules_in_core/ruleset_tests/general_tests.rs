//! Tests of the global rules readers (`[General]`, `[AudioVisual]`, `[AI]`,
//! `[CombatDamage]` and the smaller blocks) and their retail values.

use super::*;

/// Phobos `RulesExt` globals: `[AudioVisual] RadialIndicatorVisibility=`
/// defaults to Allies and `[General] AllowDeployControlledMCV=` to false.
#[test]
fn phobos_deploy_and_radial_globals_read_their_keys_and_defaults() {
    let defaults = GeneralRules::from_ini(&IniFile::from_str("[General]\n"));
    assert_eq!(
        defaults.radial_indicator_visibility,
        crate::rules::phobos_shields::AffectedHouse::ALLIES
    );
    assert!(!defaults.allow_deploy_controlled_mcv);

    let rules = GeneralRules::from_ini(&IniFile::from_str(
        "[General]\nAllowDeployControlledMCV=yes\n\
         [AudioVisual]\nRadialIndicatorVisibility=self,enemy\n",
    ));
    assert!(rules.allow_deploy_controlled_mcv);
    assert_eq!(
        rules.radial_indicator_visibility,
        crate::rules::phobos_shields::AffectedHouse::parse("self,enemy").unwrap()
    );

    let invalid = GeneralRules::from_ini(&IniFile::from_str(
        "[AudioVisual]\nRadialIndicatorVisibility=not-a-house\n",
    ));
    assert_eq!(
        invalid.radial_indicator_visibility,
        crate::rules::phobos_shields::AffectedHouse::ALLIES,
        "a rejected read retains the constructor default"
    );
}

/// Phobos `[General] MindControl.ThreatDelay=`, `[CombatDamage]
/// AllowBerzerkOnAllies=` and per-warhead `Nonprovocative=` /
/// `MindControl.ThreatDelay=` read their defaults and explicit values, with
/// the warhead delay nullable (`None` falls back to the global; `Some(0)`
/// overrides it).
#[test]
fn phobos_mind_control_delay_berzerk_and_nonprovocative_rules_read() {
    let defaults = RuleSet::from_ini(&IniFile::from_str("[Warheads]\n0=WH\n[WH]\n")).unwrap();
    assert!(!defaults.phobos());
    assert_eq!(defaults.mind_control.mind_control_threat_delay, 0);
    assert!(!defaults.phobos_globals.allow_berzerk_on_allies);
    let default_wh = defaults.warhead("WH").unwrap();
    assert!(!default_wh.nonprovocative());
    assert_eq!(default_wh.mind_control_threat_delay(), None);

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nMindControl.ThreatDelay=120\n\
         [CombatDamage]\nAllowBerzerkOnAllies=yes\n\
         [Warheads]\n0=WH\n1=WH2\n\
         [WH]\nNonprovocative=yes\nMindControl.ThreatDelay=0\n\
         [WH2]\nMindControl.ThreatDelay=-5\n",
    ))
    .unwrap();
    assert!(
        rules.phobos(),
        "a Phobos key switches Phobos on at run time"
    );
    assert_eq!(rules.mind_control.mind_control_threat_delay, 120);
    assert!(rules.phobos_globals.allow_berzerk_on_allies);
    let zero = rules.warhead("WH").unwrap();
    assert!(zero.nonprovocative());
    assert_eq!(zero.mind_control_threat_delay(), Some(0));
    let negative = rules.warhead("WH2").unwrap();
    assert!(!negative.nonprovocative());
    assert_eq!(negative.mind_control_threat_delay(), Some(-5));
}

#[test]
fn phobos_airstrike_colors_read_from_audio_visual() {
    let ini =
        IniFile::from_str("[AudioVisual]\nAirstrikeLineColor=0,64,0\nAirstrikeLineZAdjust=-5\n");
    let rules = GeneralRules::from_ini(&ini);
    assert_eq!(rules.airstrike_line_color, [0, 64, 0]);
    assert_eq!(rules.airstrike_line_z_adjust, -5);
}

#[test]
fn phobos_self_heal_pips_read_from_audio_visual() {
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [AudioVisual]\n\
         Pips.SelfHeal.Infantry=1,2\n\
         Pips.SelfHeal.Units=3,4\n\
         Pips.SelfHeal.Buildings=5,6\n\
         Pips.SelfHeal.Infantry.Offset=-1,2\n\
         Pips.SelfHeal.Units.Offset=-3,4\n\
         Pips.SelfHeal.Buildings.Offset=-5,6\n",
    );
    let audio_visual = ini.section("AudioVisual").expect("AudioVisual");
    assert_eq!(
        audio_visual.get_for_test("Pips.SelfHeal.Infantry"),
        Some("1,2")
    );
    assert_eq!(
        audio_visual.read_phobos_int_pair("Pips.SelfHeal.Infantry", [13, 20]),
        [1, 2]
    );
    let rules = GeneralRules::from_ini(&ini);
    assert_eq!(rules.self_heal_pips_infantry, [1, 2]);
    assert_eq!(rules.self_heal_pips_units, [3, 4]);
    assert_eq!(rules.self_heal_pips_buildings, [5, 6]);
    assert_eq!(rules.self_heal_pips_infantry_offset, [-1, 2]);
    assert_eq!(rules.self_heal_pips_units_offset, [-3, 4]);
    assert_eq!(rules.self_heal_pips_buildings_offset, [-5, 6]);
}

#[test]
fn phobos_custom_pip_sizes_and_tiberium_pips_read_from_audio_visual() {
    let rules_ini = IniFile::from_str(
        "[AudioVisual]\n\
         Pips.Generic.Size=6,-2\n\
         Pips.Generic.Buildings.Size=6,1\n\
         Pips.Ammo.Size=2,3\n\
         Pips.Ammo.Buildings.Size=2,4\n\
         Pips.Tiberiums.EmptyFrame=9\n\
         Pips.Tiberiums.Frames=7,8,-1\n\
         Pips.Tiberiums.DisplayOrder=3,1,3,9\n\
         Pips.Tiberiums.WeedEmptyFrame=6\n\
         Pips.Tiberiums.WeedFrame=5\n",
    );
    let audio_visual = rules_ini.section("AudioVisual").expect("AudioVisual");
    assert_eq!(audio_visual.get_for_test("Pips.Generic.Size"), Some("6,-2"));
    assert_eq!(
        audio_visual.read_phobos_int_pair("Pips.Generic.Size", [4, 0]),
        [6, -2]
    );
    let rules = GeneralRules::from_ini(&rules_ini);
    assert_eq!(rules.pip_generic_size, [6, -2]);
    assert_eq!(rules.pip_generic_buildings_size, [6, 1]);
    assert_eq!(rules.pip_ammo_size, [2, 3]);
    assert_eq!(rules.pip_ammo_buildings_size, [2, 4]);
    assert_eq!(rules.pip_tiberiums_empty_frame, 9);
    assert_eq!(
        rules.pip_tiberiums_frames,
        [7, 8, -1],
        "the reader keeps negative entries for the draw fallbacks"
    );
    assert_eq!(
        rules.pip_tiberiums_display_order,
        [3, 1, 3, 9],
        "the draw owner drops the duplicate and out-of-range indices"
    );
    assert_eq!(rules.pip_tiberiums_weed_empty_frame, 6);
    assert_eq!(rules.pip_tiberiums_weed_frame, 5);
}

#[test]
fn phobos_custom_pip_defaults_match_the_documented_values() {
    let rules = GeneralRules::default();
    assert_eq!(rules.pip_generic_size, [4, 0]);
    assert_eq!(rules.pip_generic_buildings_size, [4, 2]);
    assert_eq!(rules.pip_ammo_size, [4, 0]);
    assert_eq!(rules.pip_ammo_buildings_size, [4, 2]);
    assert_eq!(rules.pip_tiberiums_empty_frame, 0);
    assert!(rules.pip_tiberiums_frames.is_empty());
    assert!(rules.pip_tiberiums_display_order.is_empty());
    assert_eq!(rules.pip_tiberiums_weed_frame, 1);
    assert_eq!(rules.pip_tiberiums_weed_empty_frame, 0);
}

#[test]
fn phobos_self_heal_pip_defaults_match_phobos_body() {
    let rules = GeneralRules::default();
    assert_eq!(rules.self_heal_pips_infantry, [13, 20]);
    assert_eq!(rules.self_heal_pips_units, [13, 20]);
    assert_eq!(rules.self_heal_pips_buildings, [13, 20]);
    assert_eq!(rules.self_heal_pips_infantry_offset, [25, -35]);
    assert_eq!(rules.self_heal_pips_units_offset, [33, -32]);
    assert_eq!(rules.self_heal_pips_buildings_offset, [15, 10]);
}

#[test]
fn phobos_self_heal_caps_are_nullable_and_share_defaults() {
    let defaults = GeneralRules::default();
    assert_eq!(defaults.infantry_gain_self_heal_cap, None);
    assert_eq!(defaults.units_gain_self_heal_cap, None);
    assert!(defaults.gain_self_heal_allow_multiplay_passive);
    assert!(!defaults.gain_self_heal_from_player_control);
    assert!(!defaults.gain_self_heal_from_allies);

    let rules = GeneralRules::from_ini(&IniFile::from_str(
        "[General]\nInfantryGainSelfHealCap=0\nUnitsGainSelfHealCap=-3\n\
         GainSelfHealAllowMultiplayPassive=no\nGainSelfHealFromPlayerControl=yes\n\
         GainSelfHealFromAllies=yes\n",
    ));
    assert_eq!(rules.infantry_gain_self_heal_cap, Some(0));
    assert_eq!(rules.units_gain_self_heal_cap, Some(-3));
    assert!(!rules.gain_self_heal_allow_multiplay_passive);
    assert!(rules.gain_self_heal_from_player_control);
    assert!(rules.gain_self_heal_from_allies);
}

#[test]
fn phobos_self_heal_caps_and_sharing_enter_the_config_hash() {
    let mut rules =
        RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).expect("Phobos rules");
    let original = rules.simulation_config_hash();
    rules.general.infantry_gain_self_heal_cap = Some(1);
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.infantry_gain_self_heal_cap = None;
    assert_eq!(original, rules.simulation_config_hash());

    rules.general.gain_self_heal_from_allies = true;
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.gain_self_heal_from_allies = false;

    rules.general.gain_self_heal_from_player_control = true;
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.gain_self_heal_from_player_control = false;

    rules.general.gain_self_heal_allow_multiplay_passive = false;
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.gain_self_heal_allow_multiplay_passive = true;
    assert_eq!(original, rules.simulation_config_hash());
}

#[test]
fn retail_battle_hills_retains_empulse_warhead_from_rulesmd() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("Hills.mmx")
    else {
        return;
    };
    assert_eq!(
        retail.rules.general.empulse_warhead.as_deref(),
        Some("EMPuls"),
        "RulesMD EMPulseWarhead survives Battle and map passes without an override"
    );
}

#[test]
fn empulse_warhead_pointer_keeps_native_empty_reads_and_clears_none() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

    assert_eq!(
        RuleSet::from_ini(&IniFile::empty())
            .unwrap()
            .general
            .empulse_warhead,
        None,
        "native constructor initializes Rules+0xFA0 to null"
    );
    let root = IniFile::from_str(
        "[Warheads]\n0=EMPuls\n[EMPuls]\n\
             Verses=100%,90%,80%,70%,60%,50%,40%,30%,20%,10%,0%\n\
             [SpecialWeapons]\nEMPulseWarhead=EMPuls\n",
    );
    let mut layers = RulesLayerStack::new(root);
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[SpecialWeapons]\nEMPulseWarhead=\n"),
    );
    layers.push(RulesLayerKind::Scenario, IniFile::from_str("[General]\n"));
    let retained = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert_eq!(retained.general.empulse_warhead.as_deref(), Some("EMPuls"));

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[SpecialWeapons]\nEMPulseWarhead=none\n"),
    );
    let cleared = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert_eq!(cleared.general.empulse_warhead, None);
}

/// RulesClass constructor @ 0x00667588 stores 0x280 leptons; ReadGeneral
/// @ 0x00670EDD calls ReadRange @ 0x00474620 for [General] CloseEnough.
/// This pins the Rust reader against the absent key and physical retail
/// input; the arithmetic claim is still instruction-level native evidence.
#[test]
#[ignore = "slow; CI runs it"]
fn close_enough_keeps_constructor_default_and_reads_retail_range() {
    let absent = RuleSet::from_ini(&IniFile::from_str("[General]\n"))
        .expect("rules with absent CloseEnough parse");
    assert_eq!(absent.general.close_enough, 0x280);

    let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    assert!(
        ini.section("General")
            .and_then(|section| section.get_for_test("CloseEnough"))
            .is_some(),
        "retail General CloseEnough key is present"
    );
    let retail = RuleSet::from_ini(&ini).expect("retail rules parse");
    assert_eq!(retail.general.close_enough, 576);
}

/// `[CombatDamage] PsychicRevealRadius=` (ReadInteger at `0x0066C665`)
/// and `[AudioVisual] AllyReveal=` (ReadBool at `0x0066B318`) keep the
/// constructor's 3 and 1 (`0x00666BCA`, `0x0066773F`) when absent;
/// retail RULESMD.INI sets 15 and yes.
#[test]
fn psychic_reveal_radius_and_ally_reveal_read_over_constructor_defaults() {
    let absent = GeneralRules::from_ini(&IniFile::from_str("[General]\nFlightLevel=500\n"));
    assert_eq!(absent.psychic_reveal_radius, 3);
    assert!(absent.ally_reveal);
    let off = GeneralRules::from_ini(&IniFile::from_str(
        "[General]\nFlightLevel=500\n[AudioVisual]\nAllyReveal=no\n",
    ));
    assert!(!off.ally_reveal);
    // Both readers run whether or not [General] exists (`0x00668F36`,
    // `0x00668F56`), and so does the case's activate sound.
    let alone = RuleSet::from_ini_with_sounds_for_test(
        &IniFile::from_str(
            "[CombatDamage]\nPsychicRevealRadius=7\n[AudioVisual]\nAllyReveal=no\n\
             PsychicRevealActivateSound=PsychicRevealActivate\n",
        ),
        &["PsychicRevealActivate"],
    )
    .unwrap()
    .general;
    assert_eq!((alone.psychic_reveal_radius, alone.ally_reveal), (7, false));
    assert_eq!(
        alone.psychic_reveal_activate_sound.as_deref(),
        Some("PsychicRevealActivate")
    );
    let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let general = GeneralRules::from_ini(&ini);
    assert_eq!(general.psychic_reveal_radius, 15);
    assert!(general.ally_reveal);
}

/// `[MultiplayerDialogSettings] AlliesAllowed=` (`0x0067215B`) and `[AI]
/// Paranoid=` (`0x00673D43`) keep the constructor's 0 and 1
/// (`0x006672D5`, `0x00667715`) when absent, and both readers run whether
/// or not [General] exists (`0x00668EC0`, `0x00668EC8`). The Battle mode
/// layers MPBATTLEMD's `AlliesAllowed=yes` over RULESMD's `no`;
/// FreeForAll's MPFREEFORALLMD says `no`.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn allies_allowed_and_paranoid_read_over_constructor_defaults() {
    let absent = GeneralRules::from_ini(&IniFile::from_str("[General]\nFlightLevel=500\n"));
    assert!(!absent.allies_allowed);
    assert!(absent.paranoid);
    let alone = GeneralRules::from_ini(&IniFile::from_str(
        "[MultiplayerDialogSettings]\nAlliesAllowed=yes\n[AI]\nParanoid=no\n",
    ));
    assert!(alone.allies_allowed);
    assert!(!alone.paranoid);
    let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let general = GeneralRules::from_ini(&ini);
    assert!(!general.allies_allowed);
    assert!(general.paranoid);
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    assert!(battle.rules.general.allies_allowed);
    assert!(battle.rules.general.paranoid);
    let free_for_all = crate::rules::retail_ini_fixture::retail_mode_rules_for_map(2, "Hills.mmx")
        .expect("retail FreeForAll rules beside the Battle ones");
    assert!(!free_for_all.rules.general.allies_allowed);
    assert!(free_for_all.rules.general.paranoid);
}

#[test]
fn unit_delivery_activation_sound_binding_keeps_known_values_across_unknown_layers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=DeliveryCue\n",
    ));
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[SuperWeaponTypes]\n0=Delivery\n[Delivery]\nType=UnitDelivery\nSW.ActivationSound=deliverycue",
    ));
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[Delivery]\nSW.ActivationSound=Unknown"),
    );
    let inspect = |layers: &RulesLayerStack| {
        let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.bind_type_sound_references(processed.ini(), &sounds);
        rules
            .super_weapon("Delivery")
            .unwrap()
            .unit_delivery
            .as_ref()
            .unwrap()
            .activation_sound
            .clone()
    };
    assert_eq!(inspect(&layers).as_deref(), Some("DeliveryCue"));
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[Delivery]\nSW.ActivationSound=none"),
    );
    assert_eq!(inspect(&layers), None);
}

#[test]
fn yuri_global_sound_references_retain_valid_voc_across_invalid_map_overrides() {
    use crate::rules::native_processing::RulesLayerKind;

    let sounds = crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n\
         0=PsychicDominatorActivate\n\
         1=GeneticMutatorActivate\n\
         2=SlavesFreed\n\
         3=AltDominator\n\
         [PsychicDominatorActivate]\nSounds=$spsydom\n\
         [GeneticMutatorActivate]\nSounds=$sgenmut\n\
         [SlavesFreed]\nSounds=islavfr\n\
         [AltDominator]\nSounds=altdom\n",
    ));
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[AudioVisual]\n\
         PsychicDominatorActivateSound=psychicdominatoractivate\n\
         GeneticMutatorActivateSound=GENETICMUTATORACTIVATE\n\
         SlavesFreeSound=slavesfreed\n",
    ));
    let inspect = |layers: &RulesLayerStack| {
        let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.bind_type_sound_references(&processed, &sounds);
        (
            rules.general.psychic_dominator_activate_sound.clone(),
            rules.general.genetic_mutator_activate_sound.clone(),
            rules.general.slaves_free_sound.clone(),
        )
    };
    assert_eq!(
        inspect(&layers),
        (
            Some("PsychicDominatorActivate".to_string()),
            Some("GeneticMutatorActivate".to_string()),
            Some("SlavesFreed".to_string()),
        )
    );
    // Invalid or empty map overrides must retain the prior valid Voc IDs.
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[AudioVisual]\n\
             PsychicDominatorActivateSound=NoSuchSound\n\
             GeneticMutatorActivateSound=\n\
             SlavesFreeSound=BogusCue\n",
        ),
    );
    assert_eq!(
        inspect(&layers),
        (
            Some("PsychicDominatorActivate".to_string()),
            Some("GeneticMutatorActivate".to_string()),
            Some("SlavesFreed".to_string()),
        )
    );
    // A subsequent valid map override replaces the retained Voc ID.
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[AudioVisual]\nPsychicDominatorActivateSound=altdominator\n"),
    );
    assert_eq!(
        inspect(&layers),
        (
            Some("AltDominator".to_string()),
            Some("GeneticMutatorActivate".to_string()),
            Some("SlavesFreed".to_string()),
        )
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn ai_hate_delays_retain_layers_and_saved_rules_lifetime() {
    use crate::rules::native_processing::RulesLayerKind;
    let Some(root) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let mut layers = RulesLayerStack::new(root);
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .general
            .ai_hate_delays(),
        [30, 50, 70]
    );
    layers.push(
        RulesLayerKind::LangRule,
        IniFile::from_str("[General]\nAIHateDelays=31,51,71\n"),
    );
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .general
            .ai_hate_delays(),
        [31, 51, 71]
    );
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nAIHateDelays=32,52,72\n"),
    );
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .general
            .ai_hate_delays(),
        [32, 52, 72]
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nAIHateDelays=-7junk,0,15,99\n"),
    );
    let processed = layers.process().unwrap();
    assert_eq!(
        RuleSet::from_processed_rules(&processed)
            .unwrap()
            .general
            .ai_hate_delays(),
        [-7, 0, 15, 99]
    );
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    let retained = trace
        .into_registry_state_discarding_events()
        .destructive_reset();
    let bytes = crate::util::save_codec::serialize(&retained).unwrap();
    let retained = crate::util::save_codec::deserialize(&bytes).unwrap();
    let missing = IniFile::from_str("[General]\naihatedelays=1,2,3\nAIHateDelays=\n");
    let processed = RulesLayerStack::new(missing.clone())
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), retained)
        .unwrap();
    let retained = RuleSet::from_processed_rules(&processed).unwrap();
    assert_eq!(retained.general.ai_hate_delays(), [-7, 0, 15, 99]);
    let fresh = RuleSet::from_ini(&missing).unwrap();
    assert!(fresh.general.ai_hate_delays().is_empty());
    assert_ne!(
        retained.simulation_config_hash(),
        fresh.simulation_config_hash()
    );
}

#[test]
fn gsi_01_04_savour_delay_parses_from_audio_visual_with_native_default() {
    // The already-executed C4 scalar controls exercise the same double
    // *900/Math__ftol body and FPCW as FlagWin4FCA35/FlagLose4FCC61.
    // This is a bounded arithmetic reuse, not a full Flag-body replay.
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/rules_oracle/read_double_percent.json",
    ))
    .unwrap();
    let compare_scalar = |minutes: f64, raw: Option<&str>| {
        let row = native["c4"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["raw"].as_str() == raw)
            .unwrap();
        assert_eq!(
            format!("{:016x}", minutes.to_bits()),
            row["bits"].as_str().unwrap()
        );
        assert_eq!(
            i64::from(native_minutes_to_frames(minutes)),
            row["fuse"].as_i64().unwrap()
        );
    };
    let ctor_default = GeneralRules::default().savour_delay_minutes;
    assert_eq!(ctor_default, 0.03);
    compare_scalar(ctor_default, None);
    let stock = GeneralRules::from_ini(&IniFile::from_str(
        "[General]\nFlightLevel=500\n[AudioVisual]\nSavourDelay=.1\n",
    ));
    assert_eq!(stock.savour_delay_minutes, 0.1_f32 as f64);
    compare_scalar(stock.savour_delay_minutes, Some("0.1"));
    let explicit_point_zero_three = GeneralRules::from_ini(&IniFile::from_str(
        "[General]\nFlightLevel=500\n[AudioVisual]\nSavourDelay=.03\n",
    ));
    assert_eq!(
        explicit_point_zero_three.savour_delay_minutes,
        0.03_f32 as f64
    );
    compare_scalar(explicit_point_zero_three.savour_delay_minutes, Some(".03"));
    let absent = GeneralRules::from_ini(&IniFile::from_str(
        "[General]\nFlightLevel=500\n[AudioVisual]\n",
    ));
    assert_eq!(absent.savour_delay_minutes, 0.03);
    compare_scalar(absent.savour_delay_minutes, None);
}

#[test]
fn shroud_growth_controls_retain_native_defaults_through_process_reset_and_save() {
    assert!(!GeneralRules::default().shroud_grow);
    assert_eq!(GeneralRules::default().shroud_rate, default_shroud_rate());
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[AudioVisual]\nShroudGrow=yes\nShroudRate=.5\n",
    ));
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[AudioVisual]\nshroudgrow=no\n"),
    );
    let processed = layers.process().unwrap();
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    let retained = trace
        .into_registry_state_discarding_events()
        .destructive_reset();
    let saved = crate::util::save_codec::serialize(&retained).unwrap();
    let retained = crate::util::save_codec::deserialize(&saved).unwrap();
    let after_reset = RulesLayerStack::new(IniFile::empty())
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), retained)
        .unwrap();
    let rules = RuleSet::from_processed_rules(&after_reset).unwrap();
    assert!(rules.general.shroud_grow);
    assert_eq!(rules.general.shroud_rate.bits(), (0.5_f32 as f64).to_bits());
    assert_eq!(rules.general.shroud_growth_interval_frames(), 450);
    if let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() {
        assert!(!retail.rules.general.shroud_grow);
        assert_eq!(retail.rules.general.shroud_rate, default_shroud_rate());
        assert_eq!(retail.rules.general.shroud_growth_interval_frames(), 3600);
    }
}

#[test]
fn fog_configuration_preserves_native_read_defaults_and_campaign_reset() {
    use crate::map::basic::parse_special_flags_section;

    assert_eq!(GeneralRules::default().fog_rate, default_fog_rate());
    let mut layers = RulesLayerStack::new(IniFile::from_str("[AudioVisual]\nFogRate=.05\n"));
    layers.push(
        crate::rules::native_processing::RulesLayerKind::Scenario,
        IniFile::from_str("[AudioVisual]\nfograte=invalid\n"),
    );
    let processed = layers.process().unwrap();
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    let retained = trace
        .into_registry_state_discarding_events()
        .destructive_reset();
    let after_reset = RulesLayerStack::new(IniFile::empty())
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), retained)
        .unwrap();
    let rules = RuleSet::from_processed_rules(&after_reset).unwrap();
    assert_eq!(rules.general.fog_rate.bits(), (0.05_f32 as f64).to_bits());

    let prior = parse_special_flags_section(&IniFile::from_str("[SpecialFlags]\nFogOfWar=yes\n"));
    assert_eq!(prior.fog_of_war, Some(true));
    let mut fresh = parse_special_flags_section(&IniFile::empty());
    fresh.resolve_campaign_defaults(Some(&prior));
    assert_eq!(fresh.fog_of_war, None);
    let mut authored = prior.clone();
    authored.resolve_campaign_defaults(Some(&fresh));
    assert_eq!(authored.fog_of_war, Some(true));

    if let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() {
        assert_eq!(
            retail.rules.general.fog_rate.bits(),
            (0.01_f32 as f64).to_bits(),
        );
        assert_eq!(retail.rules.general.fog_regrowth_interval_frames(), 8);
    }
}

#[test]
fn resolved_bridge_animation_order_and_duplicates_affect_simulation_hash() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        // X and Y are registered for Ares's Find-only BridgeExplosions.
        "[Animations]\n0=X\n1=Y\n[General]\nMetallicDebris=A,B,A\nBridgeExplosions=X,Y\n",
    ))
    .unwrap();
    let original = rules.simulation_config_hash();
    rules.general.metallic_debris.swap(0, 1);
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.metallic_debris.swap(0, 1);
    rules.general.metallic_debris.pop();
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.metallic_debris.push("A".to_owned());
    assert_eq!(original, rules.simulation_config_hash());
    rules.bridge_rules.explosions.reverse();
    assert_ne!(original, rules.simulation_config_hash());
}

/// Original constructor6656A7..6656B0 and ReadGeneral66E6E2..66E74B.
/// The retained corpus distinguishes physical empty-value omission from
/// an explicitly prepared stored-empty native cache entry.
#[test]
fn house_self_heal_defaults_and_retained_readers_match_native_execution() {
    use crate::rules::native_processing::RulesLayerKind;

    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/self_heal_status.json");
    let controls = &native["reader_controls"];
    let state = |general: &GeneralRules| {
        serde_json::json!({
            "SelfHealInfantryFrames": general.self_heal_infantry_frames,
            "SelfHealInfantryAmount": general.self_heal_infantry_amount,
            "SelfHealUnitFrames": general.self_heal_unit_frames,
            "SelfHealUnitAmount": general.self_heal_unit_amount,
        })
    };
    assert_eq!(state(&GeneralRules::default()), controls["constructor"]);
    let mut layers = RulesLayerStack::new(IniFile::empty());
    let mut rules = RuleSet::from_rules_layers(&layers).unwrap();
    assert_eq!(state(&rules.general), controls["constructor"]);
    let rows = controls["retained_history"].as_array().unwrap();
    assert_eq!(rows.len(), 11);
    for row in rows {
        assert_eq!(state(&rules.general), row["before"], "{}", row["name"]);
        let mut pass = IniFile::from_str(row["input_text"].as_str().unwrap());
        if row["raw_cached_values"] == true {
            // This row supplies a native cache, rather than a physical
            // file. Use the existing cache API; do not reinterpret empty
            // authored values that the normal lexical loader omits.
            for (name, keys) in row["sections"].as_object().unwrap() {
                let mut section = IniSection::new(name.clone());
                for (key, value) in keys.as_object().unwrap() {
                    section.set(key, value.as_str().unwrap());
                }
                pass.replace_first_section(section);
            }
        }
        layers.push(RulesLayerKind::Scenario, pass);
        rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_eq!(state(&rules.general), row["after"], "{}", row["name"]);
    }
}

/// The two OreTwinkle keys are read by different native readers: the anim
/// name from `[General]` (ReadGeneral) and the chance from `[AudioVisual]`
/// (ReadAudioVisual). A key in the other section is invisible to gamemd.
#[test]
fn ore_twinkle_keys_follow_the_native_reader_sections() {
    let ini = IniFile::from_str(
        "[General]\nOreTwinkle=TWNK1\nOreTwinkleChance=7\n\
             [AudioVisual]\nOreTwinkleChance=30\nOreTwinkle=WRONG\n",
    );
    let general = RuleSet::from_ini(&ini).unwrap().general;
    assert_eq!(general.ore_twinkle.as_deref(), Some("TWNK1"));
    assert_eq!(general.ore_twinkle_chance, 30);

    let defaults = RuleSet::from_ini(&IniFile::from_str("[General]\nOreTwinkle=\n"))
        .unwrap()
        .general;
    assert_eq!(
        defaults.ore_twinkle, None,
        "an empty value keeps the null pointer"
    );
    assert_eq!(
        defaults.ore_twinkle_chance, 50,
        "RulesClass constructor default 0x32"
    );
}

#[test]
fn weight_reads_keep_the_current_value_between_rules_passes() {
    // TechnoType ctor710C66..710C71 initializes double1.0; reader
    //7124CF..7124EA passes that current value to ReadDouble5283D0.
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n",
    ));
    for (text, expected) in [
        ("[MTNK]\nArmor=heavy\n", SimFixed::ONE),
        ("[MTNK]\nWeight=3.5\n", SimFixed::lit("3.5")),
        ("[MTNK]\nSpeed=6\n", SimFixed::lit("3.5")),
        // Native ReadDouble scans malformed authored text as zero; only
        // an absent key retains the current field.
        ("[MTNK]\nWeight=invalid\n", SimFixed::ZERO),
        ("[MTNK]\nSpeed=7\n", SimFixed::ZERO),
    ] {
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(text));
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_eq!(rules.object("MTNK").unwrap().weight, expected);
    }
}

#[test]
fn bunker_range_default_and_layered_reads_match_original() {
    use crate::rules::native_processing::RulesLayerKind;

    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/walk_cell_range_bunker.json",
    ))
    .unwrap();
    assert_eq!(
        i64::from(GarrisonRules::default().bunker_weapon_range_bonus),
        native["inputs"]["constructor"]["bunker_bonus"]
            .as_i64()
            .unwrap()
    );
    for row in native["inputs"]["bunker_reader_controls"]
        .as_array()
        .unwrap()
    {
        let mut layers = RulesLayerStack::new(IniFile::empty());
        for (keys, expected) in row["layers"]
            .as_array()
            .unwrap()
            .iter()
            .zip(row["values"].as_array().unwrap())
        {
            let mut text = String::from("[CombatDamage]\n");
            for (key, value) in keys.as_object().unwrap() {
                text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
            }
            layers.push(RulesLayerKind::Scenario, IniFile::from_str(&text));
            let rules = RuleSet::from_rules_layers(&layers).unwrap();
            assert_eq!(
                i64::from(rules.garrison_rules.bunker_weapon_range_bonus),
                expected.as_i64().unwrap(),
                "{}",
                row["name"]
            );
        }
    }
}

#[test]
fn retail_lasher_range_inputs_match_original_readers() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/walk_cell_range_bunker.json",
    ))
    .unwrap();
    let tank = rules.object("LTNK").unwrap();
    let primary = tank.primary().unwrap();
    let weapon = rules.weapon(primary).unwrap();
    let projectile_name = weapon.projectile.as_deref().unwrap();
    let projectile = rules.projectile(projectile_name).unwrap();
    // This check compares the same physical RULESMD pass. The joined
    // Battle/map fixture separately covers production scenario loading.
    assert_eq!(
        serde_json::json!({
            "primary": primary,
            "projectile": projectile_name,
            "range": weapon.range_leptons,
            "minimum": weapon.minimum_range_leptons,
            "cell_rangefinding": weapon.cell_rangefinding,
            "arcing": projectile.arcing,
            "subject_to_elevation": projectile.subject_to_elevation,
            "floater": projectile.floater,
            "gravity": rules.general.gravity,
            "bunker_bonus": rules.garrison_rules.bunker_weapon_range_bonus,
            "open_topped_bonus": rules.garrison_rules.open_topped_range_bonus,
        }),
        native["inputs"]["layers"][0]["state"],
    );
}

/// Fix Original Gameplay Bugs turns on the NPatch ports below without the
/// rest of NPatch: each predicate holds under NPatch's fixes or the switch,
/// and a fix Ares makes its own way only where Ares does not play
/// (docs/en/original-bug-fixes.md).
#[test]
fn fix_original_bugs_turns_on_npatch_ports() {
    type Predicate = fn(&RuleSet) -> bool;
    let either: &[(&str, Predicate)] = &[
        ("#2978", RuleSet::prism_support_skips_unfinished_tower),
        ("#2942", RuleSet::pays_temporal_erase_once),
        ("#2982", RuleSet::credits_garrison_shooter),
        ("#2963", RuleSet::refuses_crashing_techno),
        ("#2951", RuleSet::drops_expired_low_aircraft_target),
        ("#2959", RuleSet::ends_paralysis_with_dead_squid),
        ("#2962", RuleSet::releases_lift_without_beam),
        ("#2956", RuleSet::lifts_magnetron_victim_unpowered),
        ("#2950", RuleSet::spares_dead_infantry_from_radiation),
        ("#2936", RuleSet::refuses_warp_of_held_chronosphere),
        ("#2965", RuleSet::deletes_refused_repack_unit),
        ("#2953", RuleSet::refuses_naval_rally_on_land),
        ("#2954", RuleSet::holds_unfinished_war_factory_exit),
        ("#2967", RuleSet::keeps_garrison_without_exit),
        ("#2969", RuleSet::capture_dissolves_mind_control),
        ("#2973", RuleSet::capture_clears_stale_targets),
        ("#2933", RuleSet::draws_secret_lab_types_fairly),
        ("#2955", RuleSet::guard_key_asks_miner_owner),
        ("#2938", RuleSet::books_dominator_kills_to_owner),
        ("#2961", RuleSet::refuses_naval_targeting_on_water),
        ("#2985", RuleSet::refuses_shore_trees_to_submerged),
        ("#2957", RuleSet::keeps_air_parasite_eject_aloft),
    ];
    let unless_ares: &[(&str, Predicate)] = &[
        ("#2986", RuleSet::bounds_magnetic_wave_tracking),
        ("#2944", RuleSet::waves_follow_emitting_weapon),
    ];
    for npatch in [false, true] {
        for fix in [false, true] {
            for ares in [false, true] {
                let mut rules = RuleSet::from_ini(&IniFile::from_str(if fix {
                    "[General]\nFixOriginalBugs=yes\n"
                } else {
                    "[General]\nFixOriginalBugs=no\n"
                }))
                .unwrap();
                rules.set_npatch_fixes_for_test(npatch);
                rules.set_ares_for_test(ares);
                assert_eq!(rules.fixes_original_bugs(), fix);
                for (issue, predicate) in either {
                    assert_eq!(
                        predicate(&rules),
                        npatch || fix,
                        "{issue} {npatch} {fix} {ares}"
                    );
                }
                for (issue, predicate) in unless_ares {
                    assert_eq!(
                        predicate(&rules),
                        npatch || (fix && !ares),
                        "{issue} {npatch} {fix} {ares}"
                    );
                }
                // #2972 asks the Ares form, which a game Ares turned on by
                // its keys may not take.
                for form in [false, true] {
                    let mut rules = rules.clone();
                    rules.set_ares_form_for_test(form);
                    assert_eq!(
                        rules.stamps_built_sensor_array(),
                        npatch || (fix && !form),
                        "#2972 {npatch} {fix} {ares} {form}"
                    );
                }
            }
        }
    }
}

/// Fix Original Gameplay Bugs turns on the Ares bug fixes below without
/// Ares: each predicate holds where Ares plays (or takes its form, for the
/// code that follows [`RuleSet::ares_form`]) or under the switch
/// (docs/en/original-bug-fixes.md).
#[test]
fn fix_original_bugs_turns_on_ares_ports() {
    type Predicate = fn(&RuleSet) -> bool;
    let when_ares: &[(&str, Predicate)] = &[
        ("0x730EE5", RuleSet::stop_skips_berserk),
        ("0x7440BD", RuleSet::removed_unit_leaves_bunker),
        ("0x51DF27", RuleSet::limbo_forgets_teleport_mark),
        ("0x718871", RuleSet::chrono_floats_amphibious),
        ("0x455E4C", RuleSet::repair_seek_takes_only_roger),
        ("0x51F716", RuleSet::undeploy_resumes_promptly),
    ];
    let in_ares_form: &[(&str, Predicate)] = &[
        ("0x44A8A2", RuleSet::marks_sold_building_survivors_out),
        ("0x4DB87E", RuleSet::parasite_follows_set_location),
        ("0x4586D6", RuleSet::books_assault_kills_to_assaulter),
        ("0x700E47", RuleSet::refuses_deploy_while_falling),
        ("0x62C2ED", RuleSet::particles_name_techno_attacker),
    ];
    for fix in [false, true] {
        for ares in [false, true] {
            for form in [false, true] {
                let mut rules = RuleSet::from_ini(&IniFile::from_str(if fix {
                    "[General]\nFixOriginalBugs=yes\n"
                } else {
                    "[General]\nFixOriginalBugs=no\n"
                }))
                .unwrap();
                rules.set_ares_for_test(ares);
                rules.set_ares_form_for_test(form);
                assert_eq!(rules.ares_form(), form);
                for (hook, predicate) in when_ares {
                    assert_eq!(predicate(&rules), ares || fix, "{hook} {fix} {ares} {form}");
                }
                for (hook, predicate) in in_ares_form {
                    assert_eq!(predicate(&rules), form || fix, "{hook} {fix} {ares} {form}");
                }
                // 0x75F46E stays Ares's own: the switch leaves the Dolphin's
                // wave breaking walls, as the original does.
                assert_eq!(
                    rules.wave_wall_needs_wall_warhead(),
                    ares,
                    "0x75F46E {fix} {ares} {form}"
                );
            }
        }
    }
}

#[test]
fn phobos_building_start_facing_defaults_and_reads() {
    let defaults = GeneralRules::default();
    assert_eq!(defaults.building_start_facing, 0);
    assert!(!defaults.building_start_facing_random);

    let rules = GeneralRules::from_ini(&IniFile::from_str(
        "[General]\nBuildingStartFacing=64\nBuildingStartFacing.Random=yes\n",
    ));
    assert_eq!(rules.building_start_facing, 64);
    assert!(rules.building_start_facing_random);
}

#[test]
fn phobos_pose_dir_split_reads_and_falls_back() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AudioVisual]\nPoseDir=2\nPoseDir.Production=64\nPoseDir.Field=128\n",
    ))
    .expect("pose direction rules");
    assert!(rules.phobos(), "the pose direction keys turn Phobos on");
    assert_eq!(rules.general.pose_dir, 2);
    assert_eq!(rules.general.pose_dir_production_override, Some(64));
    assert_eq!(rules.general.pose_dir_field_override, Some(128));
    assert_eq!(rules.pose_dir_production(), 64);
    assert_eq!(rules.pose_dir_field(), 128);

    let stock = RuleSet::from_ini(&IniFile::from_str("[AudioVisual]\nPoseDir=2\n"))
        .expect("stock pose direction rules");
    assert_eq!(stock.general.pose_dir_production_override, None);
    assert_eq!(stock.general.pose_dir_field_override, None);
    assert_eq!(stock.pose_dir_production(), 2);
    assert_eq!(
        stock.pose_dir_field(),
        64,
        "the stock field direction is 32*2"
    );
}

#[test]
fn phobos_pose_dir_split_stays_inert_with_the_master_switch_off() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n\
         [AudioVisual]\nPoseDir=2\nPoseDir.Production=64\nPoseDir.Field=128\n",
    ))
    .expect("pose direction rules");
    assert!(!rules.phobos());
    // The Phobos readers still retain the keys; the switch keeps them out of
    // the resolved behaviour, as `phobos_read` does for other global keys.
    assert_eq!(rules.general.pose_dir_production_override, Some(64));
    assert_eq!(rules.general.pose_dir_field_override, Some(128));
    assert_eq!(rules.pose_dir_production(), 2);
    assert_eq!(rules.pose_dir_field(), 64);
}

#[test]
fn phobos_pose_dir_split_enters_the_config_hash() {
    let mut rules =
        RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).expect("Phobos rules");
    let original = rules.simulation_config_hash();
    rules.general.pose_dir_production_override = Some(64);
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.pose_dir_production_override = None;
    rules.general.pose_dir_field_override = Some(128);
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.pose_dir_field_override = None;
    assert_eq!(original, rules.simulation_config_hash());
}

#[test]
fn phobos_building_start_facing_enters_the_config_hash() {
    let mut rules =
        RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).expect("Phobos rules");
    let original = rules.simulation_config_hash();
    rules.general.building_start_facing = 64;
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.building_start_facing = 0;
    assert_eq!(original, rules.simulation_config_hash());

    rules.general.building_start_facing_random = true;
    assert_ne!(original, rules.simulation_config_hash());
    rules.general.building_start_facing_random = false;
    assert_eq!(original, rules.simulation_config_hash());
}

#[test]
fn a_building_types_start_facing_overrides_and_a_vehicle_ignores_it() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBuildingStartFacing=64\n\
         [BuildingTypes]\n0=GAPOWR\n1=GAPOWR2\n\
         [VehicleTypes]\n0=MTNK\n\
         [GAPOWR]\nStrength=750\n\
         [GAPOWR2]\nStrength=750\nStartFacing=192\nStartFacing.Random=no\n\
         [MTNK]\nStrength=300\nStartFacing=40\n",
    ))
    .expect("facing rules");

    assert!(rules.phobos(), "the facing keys turn Phobos on");
    let inherited = rules.object("GAPOWR").expect("GAPOWR");
    assert_eq!(inherited.start_facing(), None);
    assert_eq!(inherited.start_facing_random(), None);
    let overridden = rules.object("GAPOWR2").expect("GAPOWR2");
    assert_eq!(overridden.start_facing(), Some(192));
    assert_eq!(overridden.start_facing_random(), Some(false));
    assert_eq!(
        rules.object("MTNK").expect("MTNK").start_facing(),
        None,
        "a vehicle never reads a BuildingType key"
    );
}

/// Phobos `[General] DisableOveroptimizationInTargeting` (`Ext/Rules/Body.cpp`,
/// `RulesExt`) is a plain `ReadBool` whose default is false, and its presence is
/// also a Phobos input: retail data, which has no such key, keeps the native
/// band early return in the ring walk.
#[test]
fn phobos_targeting_overoptimization_switch_defaults_off_and_opens_the_switch() {
    let absent = IniFile::from_str("[General]\n");
    assert!(!GeneralRules::from_ini(&absent).disable_overoptimization_in_targeting);

    let authored = IniFile::from_str("[General]\nDisableOveroptimizationInTargeting=yes\n");
    assert!(GeneralRules::from_ini(&authored).disable_overoptimization_in_targeting);
    assert!(
        RuleSet::from_ini(&authored).expect("rules").phobos(),
        "the key alone turns the Phobos paths on"
    );
}

/// The switch decides which target a walk takes, so a game where it differs
/// cannot play together. `source_ini_hash` already covers the text, so this
/// reads the resolved flag instead: two games built from the same INI disagree
/// only through the Phobos tag, and only while Phobos plays.
#[test]
fn phobos_targeting_overoptimization_switch_enters_the_config_hash() {
    let make = || RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).expect("rules");
    let stock = make();
    let mut switched = make();
    assert_eq!(stock.source_ini_hash(), switched.source_ini_hash());
    switched.general.disable_overoptimization_in_targeting = true;
    assert_ne!(
        stock.simulation_config_hash(),
        switched.simulation_config_hash(),
        "the switch changes what a match plays"
    );

    let mut off = make();
    off.set_phobos_for_test(false);
    let mut off_switched = make();
    off_switched.set_phobos_for_test(false);
    off_switched.general.disable_overoptimization_in_targeting = true;
    assert_eq!(
        off.simulation_config_hash(),
        off_switched.simulation_config_hash(),
        "with Phobos off the switch changes nothing"
    );
}

/// Phobos `[General] FixRepairStepCost` (`Ext/Rules/Body.cpp`, `RulesExt`):
/// a plain `ReadBool` defaulting to false; the key alone is a Phobos input.
#[test]
fn phobos_fix_repair_step_cost_defaults_off_and_opens_the_switch() {
    assert!(!GeneralRules::from_ini(&IniFile::from_str("[General]\n")).fix_repair_step_cost);

    let authored = IniFile::from_str("[General]\nFixRepairStepCost=yes\n");
    assert!(GeneralRules::from_ini(&authored).fix_repair_step_cost);
    let rules = RuleSet::from_ini(&authored).expect("rules");
    assert!(rules.phobos(), "the key alone turns the Phobos paths on");
    assert!(rules.fix_repair_step_cost());
}

/// `[General] ReadyToNextMission.MovingCheck` defaults to false, so with
/// Phobos playing a moving Unit/Infantry commences its next mission; leaving
/// the key unset in a stock or Phobos-off game keeps the retail defer.
#[test]
fn phobos_moving_check_defaults_off_and_opens_the_switch() {
    assert!(
        !GeneralRules::from_ini(&IniFile::from_str("[General]\n"))
            .ready_to_next_mission_moving_check
    );
    let stock = RuleSet::from_ini(&IniFile::from_str("[General]\n")).expect("stock rules");
    assert!(
        stock.ready_to_next_mission_moving_check(),
        "without Phobos the retail moving defer stays"
    );

    let phobos_on =
        RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).expect("phobos rules");
    assert!(!phobos_on.ready_to_next_mission_moving_check());

    let authored = IniFile::from_str("[General]\nReadyToNextMission.MovingCheck=yes\n");
    let keyed = RuleSet::from_ini(&authored).expect("keyed rules");
    assert!(keyed.phobos(), "the key alone turns the Phobos paths on");
    assert!(keyed.ready_to_next_mission_moving_check());

    let off = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\nReadyToNextMission.MovingCheck=yes\n",
    ))
    .expect("switch-off rules");
    assert!(
        off.ready_to_next_mission_moving_check(),
        "Phobos=no keeps retail"
    );
}

/// Both switches decide what a match plays, so their values enter the digest
/// while Phobos plays; the repair switch only when it is on.
#[test]
fn phobos_repair_and_moving_switches_enter_the_config_hash() {
    let make = || RuleSet::from_ini(&IniFile::from_str("[General]\nPhobos=yes\n")).expect("rules");

    let stock = make();
    let mut repaired = make();
    repaired.general.fix_repair_step_cost = true;
    assert_ne!(
        stock.simulation_config_hash(),
        repaired.simulation_config_hash(),
        "the repair precision changes what a repair charges"
    );
    let mut moved = make();
    moved.general.ready_to_next_mission_moving_check = true;
    assert_ne!(
        stock.simulation_config_hash(),
        moved.simulation_config_hash(),
        "the moving check changes who takes a mission in motion"
    );

    let mut off = make();
    off.set_phobos_for_test(false);
    let mut off_repaired = make();
    off_repaired.set_phobos_for_test(false);
    off_repaired.general.fix_repair_step_cost = true;
    assert_eq!(
        off.simulation_config_hash(),
        off_repaired.simulation_config_hash(),
        "with Phobos off the repair switch changes nothing"
    );
}
