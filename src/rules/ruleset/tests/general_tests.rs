//! Tests of the global rules readers (`[General]`, `[AudioVisual]`, `[AI]`,
//! `[CombatDamage]` and the smaller blocks) and their retail values.

use super::*;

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
