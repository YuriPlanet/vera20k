//! Ordered native processing and constructor-oracle regression tests.

use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::IniSection;
use crate::rules::native_processing::ares_rules_ext::AresGlobalControls;
use crate::rules::native_processing::processed_type::RulesTypeFamily;
use crate::rules::native_processing::registry_state::NativeRulesRegistryState;
use crate::rules::native_processing::registry_state::NativeTypeConstructorFamily;
use crate::rules::native_processing::*;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::EvaRegistry;
use crate::util::save_codec;

#[test]
#[ignore = "slow; CI runs it"]
fn civilian_type_reads_preserve_physical_layers_save_and_reset() {
    // InfantryType5237A1/52455F: own-ID bool, false only at construction.
    let root = |civilian: &str| {
        IniFile::from_str(&format!(
            "[InfantryTypes]\n0=PROBE\n1=ALIAS\n2=COLD\n[AircraftTypes]\n0=PROBE\n\
             [PROBE]\nImage=ALIAS\nCivilian={civilian}\n[ALIAS]\nCivilian=no\n",
        ))
    };
    let mut layers = RulesLayerStack::new(root("yes"));
    layers.push(
        RulesLayerKind::LangRule,
        IniFile::from_str("[PROBE]\nCivilian=?\n"),
    );
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[InfantryTypes]\n3=LATE\n[LATE]\nStrength=50\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[PROBE]\ncivilian=no\nCivilian=\n"),
    );
    let processed = layers.process().unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    for object in rules.all_objects() {
        assert_eq!(
            object.civilian,
            object.category == ObjectCategory::Infantry && object.id == "PROBE",
            "{} {:?}",
            object.id,
            object.category
        );
    }
    let saved: ProcessedRulesLayers =
        save_codec::deserialize(&save_codec::serialize(&processed).unwrap()).unwrap();
    let (_, trace) = saved.into_ini_and_native_type_construction_trace();
    let state = trace.into_registry_state_discarding_events();
    let resumed = save_codec::deserialize(&save_codec::serialize(&state).unwrap()).unwrap();
    let next = RulesLayerStack::new(IniFile::from_str(
        "[InfantryTypes]\n0=PROBE\n[PROBE]\nName=Retained\n",
    ));
    let retained = RuleSet::from_processed_rules(
        &next
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), resumed)
            .unwrap(),
    )
    .unwrap();
    let reset = RuleSet::from_processed_rules(
        &next
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), state.destructive_reset())
            .unwrap(),
    )
    .unwrap();
    let is_civilian = |rules: &RuleSet| {
        rules
            .object_in_category(ObjectCategory::Infantry, "PROBE")
            .unwrap()
            .civilian
    };
    assert!(is_civilian(&retained));
    assert!(!is_civilian(&reset));
    let mut control = RulesLayerStack::new(root("no"));
    for (kind, ini) in layers.iter_passes().skip(1) {
        control.push(kind, ini.clone());
    }
    let (_, trace) = control
        .process()
        .unwrap()
        .into_ini_and_native_type_construction_trace();
    let control = RuleSet::from_processed_rules(
        &next
            .process_with_fixed_art_and_registry_state(
                &IniFile::empty(),
                trace.into_registry_state_discarding_events(),
            )
            .unwrap(),
    )
    .unwrap();
    assert!(!is_civilian(&control));
    assert_eq!(retained.source_ini_hash(), control.source_ini_hash());
    assert_ne!(
        retained.simulation_config_hash(),
        control.simulation_config_hash()
    );

    let Some(retail) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    let mut actual: Vec<_> = retail
        .all_objects()
        .filter(|object| object.civilian)
        .map(|object| object.id.as_str())
        .collect();
    actual.sort_unstable();
    let mut expected = [
        "COW", "CIV1", "CIV2", "CIV3", "CIVA", "CIVB", "CIVC", "CIVBBP", "CIVBFM", "CIVBF",
        "CIVBTM", "CIVSFM", "CIVSF", "CIVSTM", "CLNT", "ARND", "STLN", "EINS", "MUMY", "WWLF",
        "RMNV", "PRES", "CTECH",
    ];
    expected.sort_unstable();
    assert_eq!(actual, expected);
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let map = IniFile::from_bytes(assets.get_ref("ALL02UMD.MAP").unwrap()).unwrap();
    let early = assets
        .get_ref("ALL02UMD.INI")
        .map(IniFile::from_bytes)
        .transpose()
        .unwrap();
    let mut owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
    let campaign = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::Campaign(early.as_ref()),
            &map,
        )
        .unwrap();
    for name in ["CLNT", "ARND", "STLN"] {
        assert!(!campaign.rules().object(name).unwrap().civilian, "{name}");
    }
    assert!(campaign.rules().object("CIV1").unwrap().civilian);
}

#[test]
fn powerup_globals_preserve_raw_indices_through_save_and_type_reset() {
    let slot = crate::rules::powerups::POWERUP_MONEY;
    let first = RulesLayerStack::new(IniFile::from_str(
        "[Animations]\n0=OLD\n1=OLD_MONEY\n[Powerups]\nMoney=17,OLD_MONEY,yes,125%\n",
    ))
    .process()
    .unwrap();
    let table = first.powerups().clone();
    let (_, trace) = first.into_ini_and_native_type_construction_trace();
    let bytes = save_codec::serialize(&trace.into_registry_state_discarding_events()).unwrap();
    let saved: NativeRulesRegistryState = save_codec::deserialize(&bytes).unwrap();
    let next = RulesLayerStack::new(IniFile::from_str("[Animations]\n0=NEW\n1=NEW_MONEY\n"))
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), saved.destructive_reset())
        .unwrap();
    let rules = RuleSet::from_processed_rules(&next).unwrap();
    assert_eq!(rules.powerups, table);
    assert_eq!(
        rules.anim_type_name_by_index(rules.powerups.animation_index(slot)),
        Some("NEW_MONEY"),
        "SaveMisc/LoadMisc retain a raw index, not the retired type name"
    );
    let fresh =
        RuleSet::from_ini(&IniFile::from_str("[Animations]\n0=NEW\n1=NEW_MONEY\n")).unwrap();
    assert_eq!(rules.source_ini_hash(), fresh.source_ini_hash());
    assert_ne!(
        rules.simulation_config_hash(),
        fresh.simulation_config_hash()
    );
}

#[test]
fn airburst_retained_flag_matches_native_reads_and_registry_restore() {
    let native = crate::test_fixture::json("tools/projectile_oracle/airburst_retained.json");
    let initial = IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nName=shot\n",
    );
    let processed = RulesLayerStack::new(initial).process().unwrap();
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    let mut state = trace.into_registry_state_discarding_events();
    for row in native["rows"].as_array().unwrap() {
        let ini = IniFile::from_sections_for_test(row["sections"].as_object().unwrap().iter().map(
            |(name, values)| {
                let mut section = IniSection::new(name.clone());
                for (key, value) in values.as_object().unwrap() {
                    section.set(key, value.as_str().unwrap());
                }
                section
            },
        ));
        let restored: NativeRulesRegistryState =
            save_codec::deserialize(&save_codec::serialize(&state).unwrap()).unwrap();
        let next = RulesLayerStack::new(ini)
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), restored)
            .unwrap();
        let rules = crate::rules::ruleset::RuleSet::from_processed_rules(&next).unwrap();
        assert_eq!(
            rules.projectile("SHOT").unwrap().airburst,
            row["airburst"].as_bool().unwrap(),
            "{row}"
        );
        let (_, trace) = next.into_ini_and_native_type_construction_trace();
        state = trace.into_registry_state_discarding_events();
    }
}

#[test]
fn airburst_retained_flag_changes_effective_rules_hash() {
    let rules = |first| {
        let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nAirburst={first}\n",
        )));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[SHOT]\nAirburst=invalid\n"),
        );
        crate::rules::ruleset::RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap()
    };
    let enabled = rules("yes");
    let disabled = rules("no");
    assert!(enabled.projectile("SHOT").unwrap().airburst);
    assert!(!disabled.projectile("SHOT").unwrap().airburst);
    assert_ne!(
        enabled.simulation_config_hash(),
        disabled.simulation_config_hash()
    );
}

#[test]
fn ares_emp_ai_named_mission_reader_matches_native_histories() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let corpus = crate::test_fixture::json("tools/rules_oracle/ares_emp.json");
    for row in corpus["ai_mission_readers"].as_array().unwrap() {
        let mut controls = AresGlobalControls::default();
        assert!(controls.emp_ai_recover_mission().is_none());
        for (raw, result) in row["fixture"]["raw_steps"]
            .as_array()
            .unwrap()
            .iter()
            .zip(row["result"].as_array().unwrap())
        {
            let text = raw
                .as_str()
                .map_or(String::new(), |raw| format!("EMPAIRecoverMission={raw}\n"));
            controls.read_before_type_data(&IniFile::from_str(&format!("[CombatDamage]\n{text}")));
            let expected = result["present"]
                .as_bool()
                .unwrap()
                .then(|| result["value"].as_i64().unwrap() as i32);
            assert_eq!(
                controls
                    .emp_ai_recover_mission()
                    .map(|mission| mission as i32),
                expected,
                "{}: {result}",
                row["name"]
            );
        }
    }
}

#[test]
fn cold_root_colors_exist_without_langrule_or_rules_process() {
    let native = crate::test_fixture::json("tools/rules_oracle/cold_colors.json");
    let trace = process_native_rules_cold_start(
        NativeRulesRegistryState::default(),
        &IniFile::from_str(native["input"].as_str().unwrap()),
        &IniFile::empty(),
        None,
        &EvaRegistry::default(),
        &crate::rules::sound_ini::SoundRegistry::default(),
    )
    .unwrap();
    let colors = &trace.registry_state().colors;
    let rows = native["color_scheme_rows"].as_array().unwrap();
    // The retained reader stores one name/HSV source per key; consumers select
    // one of the two native schemes. Compare its identity with actual native
    // cold-start output, rather than a full Process which would hide the gap.
    assert_eq!(colors.len() * 2, rows.len());
    for (color, pair) in colors.iter().zip(rows.chunks_exact(2)) {
        assert_eq!(color.0, pair[0]["name"].as_str().unwrap());
        assert_eq!(color.0, pair[1]["name"].as_str().unwrap());
    }
}

#[test]
fn langrule_country_resolves_color_from_the_earlier_cold_root() {
    let native = crate::test_fixture::json("tools/rules_oracle/cold_colors.json");
    let name = native["color_scheme_rows"][1]["name"].as_str().unwrap();
    let langrule = IniFile::from_str(&format!(
        "[Countries]\n0=CONTROL\n[CONTROL]\nColor={name}\n"
    ));
    let trace = process_native_rules_cold_start(
        NativeRulesRegistryState::default(),
        &IniFile::from_str(native["input"].as_str().unwrap()),
        &IniFile::empty(),
        Some(&langrule),
        &EvaRegistry::default(),
        &crate::rules::sound_ini::SoundRegistry::default(),
    )
    .unwrap();
    let country = &trace.registry_state().families[&RulesTypeFamily::Country][0];
    assert_eq!(native["color_scheme_rows"][1]["kind"], 53);
    assert_eq!(
        country.country_color_scheme,
        native["color_scheme_rows"][1]["index"].as_i64().unwrap() as i32,
        "HouseType511850 selects the named kind53 scheme, not constructor zero"
    );
}

#[test]
fn campaign_prepass_applies_phobos_art_image_swap_when_enabled() {
    let named = IniFile::from_str(
        "[General]\nArtImageSwap=yes\n[VehicleTypes]\n0=PROBE\n[PROBE]\nImage=ORIG\n",
    );
    let art = IniFile::from_str("[ORIG]\nImage=SWAP\n");
    let process = |phobos_art_image_swap| {
        process_native_campaign_rules_prepass(
            NativeRulesRegistryState::default(),
            Some(&named),
            &art,
            &EvaRegistry::default(),
            &crate::rules::sound_ini::SoundRegistry::default(),
            false,
            phobos_art_image_swap,
        )
        .unwrap()
    };
    let swapped = process(true);
    let probe = &swapped.registry_state().families[&RulesTypeFamily::Vehicle][0];
    assert_eq!(probe.object_image.visual_image(), "SWAP");

    let kept = process(false);
    let probe = &kept.registry_state().families[&RulesTypeFamily::Vehicle][0];
    assert_eq!(probe.object_image.visual_image(), "ORIG");
}

#[test]
fn campaign_prepass_applies_phobos_art_image_swap_to_infantry_and_vehicle_shp() {
    let named = IniFile::from_str(
        "[General]\nArtImageSwap=yes\n\
         [InfantryTypes]\n0=GISWAP\n\
         [VehicleTypes]\n0=MTNKSWAP\n\
         [GISWAP]\nImage=GIORIG\n\
         [MTNKSWAP]\nImage=MTNKORIG\n",
    );
    let art = IniFile::from_str(
        "[GIORIG]\nImage=GIART\n\
         [MTNKORIG]\nImage=MTNKART\n",
    );
    let trace = process_native_campaign_rules_prepass(
        NativeRulesRegistryState::default(),
        Some(&named),
        &art,
        &EvaRegistry::default(),
        &crate::rules::sound_ini::SoundRegistry::default(),
        false,
        true,
    )
    .unwrap();
    let families = &trace.registry_state().families;

    let infantry = &families[&RulesTypeFamily::Infantry][0];
    assert!(!infantry.object_image.voxel());
    assert_eq!(
        infantry.object_image.visual_image(),
        "GIART",
        "Infantry's art Image names its SHP"
    );

    let vehicle = &families[&RulesTypeFamily::Vehicle][0];
    assert!(!vehicle.object_image.voxel());
    assert_eq!(
        vehicle.object_image.visual_image(),
        "MTNKART",
        "a non-voxel Unit uses its art Image as an SHP name"
    );
}

#[test]
fn campaign_prepass_art_image_swap_only_renames_voxel_aircraft() {
    let named = IniFile::from_str(
        "[General]\nArtImageSwap=yes\n\
         [AircraftTypes]\n0=ORCA\n1=SHPAIR\n\
         [ORCA]\nImage=ORCAORIG\n\
         [SHPAIR]\nImage=SHPAIRORIG\n",
    );
    let art = IniFile::from_str(
        "[ORCAORIG]\nImage=ORCAART\nVoxel=yes\n\
         [SHPAIRORIG]\nImage=SHPAIRART\nVoxel=no\n",
    );
    let trace = process_native_campaign_rules_prepass(
        NativeRulesRegistryState::default(),
        Some(&named),
        &art,
        &EvaRegistry::default(),
        &crate::rules::sound_ini::SoundRegistry::default(),
        false,
        true,
    )
    .unwrap();
    let families = &trace.registry_state().families;

    let voxel_aircraft = &families[&RulesTypeFamily::Aircraft][0];
    assert!(voxel_aircraft.object_image.voxel());
    assert_eq!(voxel_aircraft.object_image.visual_image(), "ORCAART");

    let shp_aircraft = &families[&RulesTypeFamily::Aircraft][1];
    assert!(!shp_aircraft.object_image.voxel());
    assert_eq!(
        shp_aircraft.object_image.visual_image(),
        "SHPAIRORIG",
        "ReplaceImageAircraft runs only for voxel Aircraft"
    );
}

#[test]
fn nominal_type_reader_matches_executed_physical_history() {
    use crate::rules::ruleset::RuleSet;
    let corpus = crate::test_fixture::json("tools/spatial_oracle/nominal_building_survivor.json");
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[InfantryTypes]\n0=CONTROL\n[CONTROL]\nStrength=50\n",
    ));
    assert!(
        !RuleSet::from_processed_rules(&layers.process().unwrap())
            .unwrap()
            .object("CONTROL")
            .unwrap()
            .nominal()
    );
    for row in corpus["reader_history"]["rows"].as_array().unwrap() {
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(row["physical_ini"].as_str().unwrap()),
        );
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        assert_eq!(
            rules.object("CONTROL").unwrap().nominal(),
            row["after"].as_u64().unwrap() != 0,
            "{}",
            row["physical_ini"]
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn object_alpha_image_uses_retail_values_and_retains_current_per_rules_pass() {
    use crate::rules::ruleset::RuleSet;

    let Some((retail_rules, fixed_art)) = crate::rules::retail_ini_fixture::retail_rules_and_art()
    else {
        return;
    };
    let mut layers = RulesLayerStack::new(retail_rules);
    let read = |layers: &RulesLayerStack| {
        let processed = layers.process_with_fixed_art(&fixed_art).unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        (
            rules.object("TSTLAMP").unwrap().alpha_image.clone(),
            rules.object("GALITE").unwrap().alpha_image.clone(),
        )
    };

    assert_eq!(read(&layers), ("ALPHATST".into(), "NONE".into()));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[TSTLAMP]\nAlphaImage=LIGHTPOST\n[GALITE]\nAlphaImage=LIGHTNONE\n"),
    );
    assert_eq!(read(&layers), ("LIGHTPOST".into(), "LIGHTNONE".into()));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TSTLAMP]\nStrength=601\n[GALITE]\nAlphaImage=\n"),
    );
    assert_eq!(read(&layers), ("LIGHTPOST".into(), "LIGHTNONE".into()));
}

///71592A reads exact-case ART ShadowIndex with the current field as default,
///after each retained Rules Image read. Neither retail zero nor final-image
///defaults can replace the previous section's selected value.
#[test]
fn voxel_shadow_index_retains_art_image_history_and_save_state() {
    use crate::rules::ruleset::RuleSet;
    let art = IniFile::from_str(
        "[FIRST]\nShadowIndex=2tail\n[OTHER]\nShadowindex=9\n[NEGATIVE]\nShadowIndex=-1\n",
    );
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[AircraftTypes]\n0=JET\n[JET]\nImage=FIRST\nShadowIndex=99\n",
    ));
    let read = |processed: &ProcessedRulesLayers| {
        RuleSet::from_processed_rules(processed)
            .unwrap()
            .object("JET")
            .unwrap()
            .voxel_shadow_index()
    };
    assert_eq!(read(&layers.process_with_fixed_art(&art).unwrap()), 2);
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[JET]\nImage=OTHER\n"),
    );
    assert_eq!(read(&layers.process_with_fixed_art(&art).unwrap()), 2);
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[JET]\nImage=NEGATIVE\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    assert_eq!(read(&processed), -1);
    let (_, receipt) = processed.into_ini_and_native_type_construction_trace();
    let retained = receipt.into_registry_state_discarding_events();
    let retained = save_codec::deserialize(&save_codec::serialize(&retained).unwrap()).unwrap();
    let next = RulesLayerStack::new(IniFile::from_str(
        "[AircraftTypes]\n0=JET\n[JET]\nImage=OTHER\n",
    ))
    .process_with_fixed_art_and_registry_state(&art, retained)
    .unwrap();
    assert_eq!(read(&next), -1);
    let cold = RulesLayerStack::new(IniFile::from_str(
        "[AircraftTypes]\n0=JET\n[JET]\nShadowIndex=99\n",
    ))
    .process_with_fixed_art(&art)
    .unwrap();
    assert_eq!(
        read(&cold),
        0,
        "constructor zero and no Rules ShadowIndex read"
    );
}

#[test]
fn repair_inputs_retain_native_layer_defaults_through_reset_and_save() {
    use crate::rules::ruleset::RuleSet;

    // ReadGeneral670DE9/670E30/670E57 use current Rules scalars as defaults.
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[General]\nIRepairStep=20\nURepairRate=.25\nIRepairRate=.001\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nIRepairStep=-3tail\nIRepairRate=.5\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nIRepairStep=\nURepairRate=\nIRepairRate=\n"),
    );
    let processed = layers.process().unwrap();
    let assert_values = |rules: &RuleSet| {
        assert_eq!(rules.general.infantry_repair_step, -3);
        assert_eq!(rules.general.unit_repair_rate, 0.25);
        assert_eq!(rules.general.infantry_repair_rate, 0.5);
    };
    assert_values(&RuleSet::from_processed_rules(&processed).unwrap());
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    let state = trace.into_registry_state_discarding_events();
    let state: NativeRulesRegistryState =
        save_codec::deserialize(&save_codec::serialize(&state).unwrap()).unwrap();
    let next = RulesLayerStack::new(IniFile::from_str("[General]\nName=Next scene\n"))
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), state.destructive_reset())
        .unwrap();
    let retained = RuleSet::from_processed_rules(&next).unwrap();
    assert_values(&retained);
    let cold = RuleSet::from_ini(&IniFile::from_str("[General]\nName=Next scene\n")).unwrap();
    assert_eq!(retained.source_ini_hash(), cold.source_ini_hash());
    assert_ne!(
        retained.simulation_config_hash(),
        cold.simulation_config_hash()
    );
}

/// Rules+580 is a signed retained ReadInt/current-default, not stock300.
#[test]
fn maximum_cheer_rate_preserves_native_defaults_layers_and_rules_lifetime() {
    use crate::rules::ruleset::{GeneralRules, RuleSet};
    let publish =
        |processed: &ProcessedRulesLayers| RuleSet::from_processed_rules(processed).unwrap();
    assert_eq!(GeneralRules::default().maximum_cheer_rate(), 1);
    let mut layers = RulesLayerStack::new(IniFile::from_str("[General]\n"));
    assert_eq!(
        publish(&layers.process().unwrap())
            .general
            .maximum_cheer_rate(),
        1
    );
    for (kind, text, expected) in [
        (
            RulesLayerKind::LangRule,
            "[General]\nMaximumCheerRate=300\n",
            300,
        ),
        (
            RulesLayerKind::GameMode,
            "[General]\nMaximumCheerRate=-17tail\n",
            -17,
        ),
        (
            RulesLayerKind::Scenario,
            "[General]\nMaximumCheerRate=\n",
            -17,
        ),
        (
            RulesLayerKind::Scenario,
            "[General]\nMaximumcheerRate=99\n",
            -17,
        ),
        (
            RulesLayerKind::Scenario,
            "[General]\nMaximumCheerRate=0\n",
            0,
        ),
    ] {
        layers.push(kind, IniFile::from_str(text));
        assert_eq!(
            publish(&layers.process().unwrap())
                .general
                .maximum_cheer_rate(),
            expected,
            "{text}"
        );
    }
    let (_, trace) = layers
        .process()
        .unwrap()
        .into_ini_and_native_type_construction_trace();
    let state = trace.into_registry_state_discarding_events();
    let mut retained: NativeRulesRegistryState =
        save_codec::deserialize(&save_codec::serialize(&state).unwrap()).unwrap();
    for reset in [false, true] {
        if reset {
            retained = retained.destructive_reset();
        }
        let next = RulesLayerStack::new(IniFile::from_str("[General]\nName=Next scene\n"))
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), retained)
            .unwrap();
        assert_eq!(publish(&next).general.maximum_cheer_rate(), 0);
        let (_, trace) = next.into_ini_and_native_type_construction_trace();
        retained = trace.into_registry_state_discarding_events();
    }
    let continued = |value: i32| {
        let first = RulesLayerStack::new(IniFile::from_str(&format!(
            "[General]\nPrismSupportModifier=0\nMaximumCheerRate={value}\n"
        )))
        .process()
        .unwrap();
        let (_, trace) = first.into_ini_and_native_type_construction_trace();
        let next = RulesLayerStack::new(IniFile::from_str(
            "[General]\nPrismSupportModifier=0\nName=Same current sources\n",
        ))
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap();
        publish(&next)
    };
    let a = continued(1);
    let b = continued(2);
    assert_eq!(a.source_ini_hash(), b.source_ini_hash());
    assert_ne!(a.simulation_config_hash(), b.simulation_config_hash());
}

#[test]
fn retail_battle_cheer_rate_uses_the_production_layered_reader() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    assert_eq!(retail.rules.general.maximum_cheer_rate(), 300);
    assert_eq!(retail.rules.general.cheer_sound(), Some("Cheer"));
}

#[test]
fn survivor_divisor_histories_change_simulation_config_hash_independently() {
    use crate::rules::ruleset::RuleSet;

    let continued = |divisors: [i32; 3]| {
        let initial = RulesLayerStack::new(IniFile::from_str(&format!(
            "[General]\nPrismSupportModifier=0\nAlliedSurvivorDivisor={}\n\
             SovietSurvivorDivisor={}\nThirdSurvivorDivisor={}\n",
            divisors[0], divisors[1], divisors[2]
        )))
        .process()
        .unwrap();
        let (_, trace) = initial.into_ini_and_native_type_construction_trace();
        let next = RulesLayerStack::new(IniFile::from_str(
            "[General]\nPrismSupportModifier=0\nName=Next scene\n",
        ))
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap();
        RuleSet::from_processed_rules(&next).unwrap()
    };
    let baseline = continued([200, 100, 300]);
    let mut omitted = Vec::new();
    for (index, key) in [
        "AlliedSurvivorDivisor",
        "SovietSurvivorDivisor",
        "ThirdSurvivorDivisor",
    ]
    .into_iter()
    .enumerate()
    {
        let mut divisors = [200, 100, 300];
        divisors[index] += 1;
        let changed = continued(divisors);
        assert_eq!(baseline.source_ini_hash(), changed.source_ini_hash());
        assert_eq!(
            baseline.general.prism_support,
            changed.general.prism_support
        );
        assert_eq!(
            [
                changed.general.allied_survivor_divisor,
                changed.general.soviet_survivor_divisor,
                changed.general.third_survivor_divisor,
            ],
            divisors
        );
        if baseline.simulation_config_hash() == changed.simulation_config_hash() {
            omitted.push(key);
        }
    }
    assert!(omitted.is_empty(), "effective hash omits {omitted:?}");
}

/// Instruction-derived reader regression: Building460F87 keeps the current
/// triple on missing/blank keys; only a reached Building body can read it.
#[test]
fn target_coord_offset_retains_only_reached_building_rules_passes() {
    use crate::rules::ruleset::RuleSet;
    let art = IniFile::from_str("[HUT]\nTargetCoordOffset=900,900,900\n");
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=HUT\n[HUT]\nTargetCoordOffset=9,12,15\n\
         [VehicleTypes]\n0=TANK\n[TANK]\nTargetCoordOffset=100,100,100\n\
         [LATE]\nTargetCoordOffset=800,800,800\n",
    ));
    let get = |processed: &ProcessedRulesLayers, name: &str| {
        RuleSet::from_processed_rules(processed)
            .unwrap()
            .object(name)
            .unwrap()
            .target_coord_offset()
    };
    assert_eq!(
        get(&layers.process_with_fixed_art(&art).unwrap(), "HUT"),
        [9, 12, 15]
    );
    assert_eq!(
        get(&layers.process_with_fixed_art(&art).unwrap(), "TANK"),
        [0; 3]
    );
    for (kind, text, expected) in [
        (
            RulesLayerKind::LangRule,
            "[HUT]\ntargetcoordoffset=1,1,1\n",
            [9, 12, 15],
        ),
        (
            RulesLayerKind::GameMode,
            "[HUT]\nTargetCoordOffset=-7,20,4\n",
            [-7, 20, 4],
        ),
        (
            RulesLayerKind::Scenario,
            "[BuildingTypes]\n0=LATE\n[HUT]\nTargetCoordOffset=\n",
            [-7, 20, 4],
        ),
    ] {
        layers.push(kind, IniFile::from_str(text));
        assert_eq!(
            get(&layers.process_with_fixed_art(&art).unwrap(), "HUT"),
            expected
        );
    }
    let processed = layers.process_with_fixed_art(&art).unwrap();
    assert_eq!(
        get(&processed, "LATE"),
        [0; 3],
        "not allocated at the earlier body"
    );
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    let state = trace.into_registry_state_discarding_events();
    let restored = save_codec::deserialize(&save_codec::serialize(&state).unwrap()).unwrap();
    let tail = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=HUT\n[HUT]\nStrength=123\n",
    ));
    let retained = tail
        .process_with_fixed_art_and_registry_state(&art, restored)
        .unwrap();
    assert_eq!(get(&retained, "HUT"), [-7, 20, 4]);

    let reset = tail
        .process_with_fixed_art_and_registry_state(&art, state.destructive_reset())
        .unwrap();
    assert_eq!(get(&reset, "HUT"), [0; 3]);
}

#[test]
fn target_coord_offset_hashes_effective_retained_value() {
    use crate::rules::ruleset::RuleSet;
    let tail = RulesLayerStack::new(IniFile::from_str("[HUT]\nStrength=123\n"));
    let continued = |offset: &str| {
        let prior = RulesLayerStack::new(IniFile::from_str(&format!(
            "[BuildingTypes]\n0=HUT\n[HUT]\nTargetCoordOffset={offset}\n"
        )))
        .process()
        .unwrap();
        let (_, trace) = prior.into_ini_and_native_type_construction_trace();
        let processed = tail
            .process_with_fixed_art_and_registry_state(
                &IniFile::empty(),
                trace.into_registry_state_discarding_events(),
            )
            .unwrap();
        RuleSet::from_processed_rules(&processed).unwrap()
    };
    let first = continued("10,20,30");
    let second = continued("10,20,31");
    assert_eq!(first.source_ini_hash(), second.source_ini_hash());
    assert_ne!(
        first.simulation_config_hash(),
        second.simulation_config_hash()
    );
}

/// Rules constructor +7AC=-1 and ReadGeneral66F2AF..66F2CF's prior-value
/// ReadInt. Reset clears type registries, not this scalar. The original
/// constructor is consumed from the Smoke corpus; the remaining assertions
/// exercise the production reader/registry handoff, not an AI wind index.
#[test]
fn smoke_wind_reader_retains_layer_history_and_registry_reset() {
    use crate::rules::ruleset::RuleSet;
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/damage_smoke.json",
    ))
    .unwrap();
    let mut layers = RulesLayerStack::new(IniFile::empty());
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .general
            .wind_direction(),
        native["wind_constructor"].as_i64().unwrap() as i32
    );
    for (text, expected) in [
        ("[General]\nWindDirection=1\n", 1),
        ("[General]\nOther=4\n", 1),
        // ReadInt defaults only on absence; present junk takes atoi's0.
        ("[General]\nWindDirection=oops\n", 0),
        ("[General]\nWindDirection=-7\n", -7),
        ("[General]\nWindDirection=17\n", 17),
    ] {
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(text));
        assert_eq!(
            RuleSet::from_rules_layers(&layers)
                .unwrap()
                .general
                .wind_direction(),
            expected
        );
    }
    let processed = layers.process().unwrap();
    let (_, receipt) = processed.into_ini_and_native_type_construction_trace();
    let reset = receipt
        .into_registry_state_discarding_events()
        .destructive_reset();
    let continued = RulesLayerStack::new(IniFile::from_str("[General]\nOther=9\n"))
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), reset)
        .unwrap();
    assert_eq!(continued.wind_direction(), 17);
}

/// Rust regression for RulesClass666163/66616D defaults and
/// ReadGeneral66F30E..66F350 current-value defaults. Exercise the production
/// pass reader, its RuleSet publication and the process-resident registry
/// handoff; these are instruction-derived expectations, not native goldens.
#[test]
fn falling_rate_limits_retain_layer_and_scene_reader_history() {
    use crate::rules::ruleset::RuleSet;
    let values = |processed: &ProcessedRulesLayers| {
        let rules = RuleSet::from_processed_rules(processed).unwrap();
        let published = (
            rules.general.parachute_max_fall_rate,
            rules.general.no_parachute_max_fall_rate,
        );
        assert_eq!(published, processed.fall_rate_controls());
        published
    };
    let mut layers = RulesLayerStack::new(IniFile::empty());
    assert_eq!(values(&layers.process().unwrap()), (-3, -100));
    for (kind, text, expected) in [
        (
            RulesLayerKind::LangRule,
            "[General]\nParachuteMaxFallRate=-7\nNoParachuteMaxFallRate=-123\n",
            (-7, -123),
        ),
        (
            RulesLayerKind::GameMode,
            "[General]\nParachuteMaxFallRate=-2\n",
            (-2, -123),
        ),
        (
            RulesLayerKind::Scenario,
            "[General]\nParachuteMaxFallRate=\nNoParachuteMaxFallRate=\n",
            (-2, -123),
        ),
        (
            RulesLayerKind::Scenario,
            "[General]\nParachutemaxFallRate=99\nNoparachuteMaxFallRate=99\n",
            (-2, -123),
        ),
        (
            RulesLayerKind::Scenario,
            "[General]\nNoParachuteMaxFallRate=invalid\n",
            (-2, 0),
        ),
        (
            RulesLayerKind::Scenario,
            "[General]\nParachuteMaxFallRate=12tail\nNoParachuteMaxFallRate=-2147483648\n",
            (12, i32::MIN),
        ),
    ] {
        layers.push(kind, IniFile::from_str(text));
        assert_eq!(values(&layers.process().unwrap()), expected, "{text}");
    }
    let processed = layers.process().unwrap();
    let (_, receipt) = processed.into_ini_and_native_type_construction_trace();
    let mut registry = receipt.into_registry_state_discarding_events();
    for reset in [false, true] {
        if reset {
            registry = registry.destructive_reset();
        }
        let continued = RulesLayerStack::new(IniFile::from_str("[General]\nName=Next scene\n"))
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), registry)
            .unwrap();
        assert_eq!(values(&continued), (12, i32::MIN));
        let fresh = RulesLayerStack::new(IniFile::from_str("[General]\nName=Next scene\n"))
            .process_with_fixed_art(&IniFile::empty())
            .unwrap();
        let retained_rules = RuleSet::from_processed_rules(&continued).unwrap();
        let fresh_rules = RuleSet::from_processed_rules(&fresh).unwrap();
        assert_eq!(
            retained_rules.source_ini_hash(),
            fresh_rules.source_ini_hash()
        );
        assert_ne!(
            retained_rules.simulation_config_hash(),
            fresh_rules.simulation_config_hash(),
            "identical current INIs must not hide retained fall-rate differences"
        );
        let (_, receipt) = continued.into_ini_and_native_type_construction_trace();
        registry = receipt.into_registry_state_discarding_events();
    }
}

/// Retail RulesMD followed by production mode/map readers, rather than text
/// matching or manual constants in the simulation. The retail source authors
/// the same -3/-100 values as RulesClass's constructor defaults.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_falling_rate_limits_survive_mode_and_map_layers() {
    use crate::rules::ruleset::RuleSet;
    let Some((ini, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let mut layers = RulesLayerStack::new(ini);
    let read = |layers: &RulesLayerStack| {
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        (
            rules.general.parachute_max_fall_rate,
            rules.general.no_parachute_max_fall_rate,
        )
    };
    assert_eq!(read(&layers), (-3, -100));
    layers.push(RulesLayerKind::LangRule, IniFile::empty());
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nNoParachuteMaxFallRate=-61\n"),
    );
    assert_eq!(read(&layers), (-3, -61));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nParachuteMaxFallRate=-5\n"),
    );
    assert_eq!(read(&layers), (-5, -61));
}

/// Rules ctor665EDE and retained ReadGeneral67181C..67183C, compared with
/// original5276D0 reads. Physical-empty lines and deliberately stored-empty
/// cache values have different admission; the shared INI owner preserves it.
#[test]
#[ignore = "slow; CI runs it"]
fn native_trigger_reveal_radius_retains_original_reader_history() {
    use crate::rules::ruleset::RuleSet;
    let corpus: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/trigger_action_values.json",
    ))
    .unwrap();
    let native = &corpus
        .iter()
        .find(|row| row["case_kind"] == "trigger_reveal")
        .unwrap()["radius_reader"];
    let integer = |value: &serde_json::Value| value.as_i64().unwrap() as i32;
    let mut layers = RulesLayerStack::new(IniFile::empty());
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .reveal_trigger_radius(),
        integer(&native["constructor"])
    );
    let rows = native["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 22);
    for row in rows {
        let name = row["name"].as_str().unwrap();
        assert_eq!(
            RuleSet::from_rules_layers(&layers)
                .unwrap()
                .reveal_trigger_radius(),
            integer(&row["prior"]),
            "{name}: retained reader default"
        );
        let pass = if let Some(text) = row["physical_text"].as_str() {
            IniFile::from_str(text)
        } else {
            // Supplied cached entries are the same seam as the original
            // comparison, including its explicit stored-empty control.
            let mut ini = IniFile::empty();
            for (section, entries) in row["sections"].as_object().unwrap() {
                for (key, value) in entries.as_object().unwrap() {
                    ini.projection_section_mut(section)
                        .set(key, value.as_str().unwrap());
                }
            }
            ini
        };
        layers.push(RulesLayerKind::Scenario, pass);
        assert_eq!(
            RuleSet::from_rules_layers(&layers)
                .unwrap()
                .reveal_trigger_radius(),
            integer(&row["value"]),
            "{name}: original signed unclamped read"
        );
        let read = &row["reads"][0];
        assert_eq!(read["section"], native["section"]);
        assert_eq!(read["key"], native["key"]);
        assert_eq!(read["default"], row["prior"]);
    }
    assert_eq!(native["rng_before"], native["rng_after"]);
    assert!(native["rng_calls"].as_array().unwrap().is_empty());
}

#[test]
#[ignore = "slow; CI runs it"]
fn campaign_difficulty_process_layers_match_original_nine_scalar_outputs() {
    use crate::rules::ruleset::{DifficultyRules, RuleSet};
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/house_difficulty_readers.json",
    ))
    .unwrap();
    let Some(root_bytes) = crate::rules::retail_ini_fixture::retail_ini_bytes("rulesmd.ini") else {
        return;
    };
    let Some(art_bytes) = crate::rules::retail_ini_fixture::retail_ini_bytes("artmd.ini") else {
        return;
    };
    assert_eq!(
        crate::util::sha256::sha256_hex(&root_bytes),
        native["rulesmd_sha256"]
    );
    let art = IniFile::from_bytes(&art_bytes).unwrap();
    let rows = native["layers"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    fn recorded_row(row: &serde_json::Value) -> DifficultyRules {
        let bits = |key: &str| {
            f64::from_bits(u64::from_str_radix(row["biases"][key].as_str().unwrap(), 16).unwrap())
        };
        DifficultyRules {
            firepower: bits("firepower"),
            ground_speed: bits("groundspeed"),
            air_speed: bits("airspeed"),
            armor: bits("armor"),
            rof: bits("rof"),
            cost: bits("cost"),
            build_time: bits("build_time"),
            repair_delay: bits("repair_delay"),
            build_delay: bits("build_delay"),
            ..DifficultyRules::default()
        }
    }
    fn row_bits(row: DifficultyRules) -> [u64; 9] {
        [
            row.firepower,
            row.ground_speed,
            row.air_speed,
            row.armor,
            row.rof,
            row.cost,
            row.build_time,
            row.repair_delay,
            row.build_delay,
        ]
        .map(f64::to_bits)
    }
    let names = ["Easy", "Normal", "Difficult"];
    // The native reader fixture starts with explicit current fields. Seed
    // those observed inputs on the sole Process owner, then retain its state
    // through the same eight layers; do not synthesize decimal INI defaults.
    let mut registry = NativeRulesRegistryState::default();
    registry.rules_difficulty_rows = names.map(|name| recorded_row(&rows[0]["before"][name]));
    for row in rows {
        assert_eq!(
            registry.rules_difficulty_rows.map(row_bits),
            names.map(|name| row_bits(recorded_row(&row["before"][name]))),
            "{}: retained input",
            row["name"]
        );
        let pass = if row["name"] == "physical_rules" {
            IniFile::from_bytes(&root_bytes).unwrap()
        } else {
            IniFile::from_sections_for_test(row["sections"].as_object().unwrap().iter().map(
                |(name, entries)| {
                    let mut section = IniSection::new(name.clone());
                    for (key, value) in entries.as_object().unwrap() {
                        section.set(key, value.as_str().unwrap());
                    }
                    section
                },
            ))
        };
        let processed = RulesLayerStack::new(pass)
            .process_with_fixed_art_and_registry_state(&art, registry)
            .unwrap();
        let expected = names.map(|name| row_bits(recorded_row(&row["after"][name])));
        assert_eq!(
            processed.difficulty_rows().map(row_bits),
            expected,
            "{}: live Process fields",
            row["name"]
        );
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.general.difficulty_rows.map(row_bits),
            expected,
            "{}: production projection",
            row["name"]
        );
        registry = processed
            .into_ini_and_native_type_construction_trace()
            .1
            .into_registry_state_discarding_events();
    }
}

#[test]
fn building_foundation_pass_matches_original_art_reads() {
    let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/engineer_bridge_cursor_caller.json",
    ))
    .unwrap();
    let rows = oracle["foundation_reads"].as_array().unwrap();
    assert_eq!(rows.len(), 80);
    for row in rows {
        let input = &row["input"];
        let type_id = input["type_id"].as_str().unwrap();
        let mut fixed_art = IniFile::empty();
        for (name, entries) in input["art_entries"].as_object().unwrap() {
            let mut section = IniSection::new(name.to_owned());
            for (key, value) in entries.as_object().unwrap() {
                section.set(key, value.as_str().unwrap());
            }
            fixed_art.replace_first_section(section);
        }
        // The native corpus supplies a current +EF0 field, including nonzero
        // retained-state controls. Seed that exact fixture on the sole registry
        // owner; the production Process pass performs both actual ART reads.
        let registered = RulesLayerStack::new(IniFile::from_str(&format!(
            "[BuildingTypes]\n0={type_id}\n"
        )))
        .process()
        .unwrap();
        let mut registry = registered
            .into_ini_and_native_type_construction_trace()
            .1
            .into_registry_state_discarding_events();
        registry
            .families
            .get_mut(&RulesTypeFamily::Building)
            .unwrap()[0]
            .building_foundation = crate::rules::foundation::Foundation::Stock(
            input["initial_foundation_id"].as_u64().unwrap() as u8,
        );
        let mut raw = IniSection::new(type_id.to_owned());
        raw.set("Image", input["image"].as_str().unwrap());
        if let Some(poison) = input["rules_foundation_poison"].as_str() {
            raw.set("Foundation", poison);
        }
        if input["undeploy_pointer"].as_bool().unwrap() {
            raw.set("UndeploysInto", "TESTUNIT");
        }
        let mut pass = IniFile::empty();
        pass.replace_first_section(raw);
        let processed = RulesLayerStack::new(pass)
            .process_with_fixed_art_and_registry_state(&fixed_art, registry)
            .unwrap();
        assert_eq!(
            processed.building_foundation_states().collect::<Vec<_>>(),
            vec![(
                type_id,
                row["output"]["foundation_id"].as_u64().unwrap() as u8
            )],
            "{}",
            input["name"]
        );
        let mut rules = crate::rules::ruleset::RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&fixed_art));
        let object = rules.object(type_id).unwrap();
        assert_eq!(
            object.foundation.selector(),
            row["output"]["foundation_id"].as_u64().unwrap() as u8,
            "{}: projected and installed native field",
            input["name"]
        );
        assert_eq!(
            object.foundation.dimensions(),
            (
                row["output"]["width"].as_u64().unwrap() as u16,
                row["output"]["height"].as_u64().unwrap() as u16,
            )
        );
        assert_eq!(
            object.is_1x1_with_undeploy(),
            row["output"]["is_1x1_with_undeploy"].as_bool().unwrap(),
            "{}: Undeploy gate consumes the native field",
            input["name"]
        );
    }
}

/// Each row is the next original ReadGeneral call on the same RulesClass.
/// Exercise the production pass owner and its RuleSet publication, not a second
/// list parser. The native corpus also checks ctor emptiness and factory order.
// Read the stock way: Ares reads these lists Find-only through ParseList
// (Misc/Bugfixes.Buffer.cpp).
#[test]
fn bridge_animation_lists_match_original_retained_vectors() {
    use crate::rules::ruleset::RuleSet;
    let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/rules_oracle/bridge_anim_lists.json",
    ))
    .unwrap();
    let mut layers = RulesLayerStack::new(IniFile::empty());
    let initial = RuleSet::from_rules_layers(&layers).unwrap();
    assert!(initial.general.metallic_debris.is_empty());
    assert!(initial.bridge_rules.explosions.is_empty());
    for (index, row) in oracle["rows"].as_array().unwrap().iter().enumerate() {
        let key = row["key"].as_str().unwrap();
        let mut pass = IniFile::empty();
        if let Some(raw) = row["raw"].as_str() {
            // Set allows cached empty/whitespace inputs that the physical file
            // loader drops. ReadString must retain the vector for either path.
            let mut general = IniSection::new("General".to_owned());
            general.set(key, raw);
            pass.replace_first_section(general);
        }
        layers.push(RulesLayerKind::Scenario, pass);
        let processed = layers.process().unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        let actual = if key == "MetallicDebris" {
            assert_eq!(rules.general.metallic_debris, processed.metallic_debris());
            &rules.general.metallic_debris
        } else {
            assert_eq!(rules.bridge_rules.explosions, processed.bridge_explosions());
            &rules.bridge_rules.explosions
        };
        let expected = row["result"]["names"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect::<Vec<_>>();
        // The native receipt prints each pointed-to object's stored ID, not
        // its pointer. Resolve our distinct runtime keys through that same
        // catalog before comparing those names; slot identity is tested above.
        let names = (0..rules.anim_type_art_read_states().len())
            .map(|slot| {
                (
                    rules
                        .anim_type_runtime_key_by_index(slot as i32)
                        .unwrap()
                        .into_owned(),
                    rules.anim_type_name_by_index(slot as i32).unwrap(),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        let actual_names = actual.iter().map(|key| names[key]).collect::<Vec<_>>();
        assert_eq!(
            actual_names, expected,
            "native sequential row {index}: {row}"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_bridge_animation_vectors_match_original_reader_and_unread_d() {
    use crate::rules::{art_data::ArtRegistry, ruleset::RuleSet};
    let Some((ini, fixed_art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/rules_oracle/bridge_anim_lists.json",
    ))
    .unwrap();
    let processed = RulesLayerStack::new(ini)
        .process_with_fixed_art(&fixed_art)
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    for (key, actual) in [
        ("MetallicDebris", &rules.general.metallic_debris),
        ("BridgeExplosions", &rules.bridge_rules.explosions),
    ] {
        let row = oracle["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["file"] == "RULESMD.INI" && row["key"] == key)
            .unwrap();
        let expected = row["result"]["names"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(actual, &expected);
    }
    assert_eq!(rules.general.metallic_debris.len(), 15);
    assert_eq!(
        rules.general.metallic_debris.last().map(String::as_str),
        Some("D")
    );
    assert!(
        rules
            .anim_type_art_read_states()
            .iter()
            .any(|(name, read)| name == "D" && !read)
    );
    assert!(fixed_art.section("D").is_none());
    rules.install_art_data(ArtRegistry::from_ini(&fixed_art));
    let d = rules
        .art()
        .anim_runtime_config("D")
        .expect("registered unread D");
    assert!(!d.art_body_read);
    assert!(!d.bouncer);
    assert_eq!(d.end, 0);
    assert_eq!(d.loop_end, 0);
    assert_eq!(d.rate_logic_frames, 1);
    assert_eq!(d.raw_shp_frame_count, None);
}

#[test]
fn projectile_flat_matches_original_art_reader_and_retained_defaults() {
    use crate::rules::ruleset::RuleSet;
    let cases: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/projectile_oracle/flat_art.json",
    ))
    .unwrap();
    let cases = cases.as_array().unwrap();
    assert_eq!(cases.len(), 38);
    for case in cases {
        let prior = case["prior"].as_bool().unwrap();
        let mut art = format!(
            "[PRIOR]\nFlat={}\n[{}]\nImage=UNREAD_REDIRECT\n",
            if prior { "yes" } else { "no" },
            case["art_section"].as_str().unwrap()
        );
        if let Some(flat) = case["flat"].as_str() {
            art.push_str(&format!("Flat={flat}\n"));
        }
        // A redirected ART body must not become the source of Flat.
        art.push_str(&format!(
            "[UNREAD_REDIRECT]\nFlat={}\n",
            if prior { "no" } else { "yes" }
        ));
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n\
             [GUN]\nProjectile=SHOT\n[SHOT]\nImage=PRIOR\n",
        ));
        let mut pass = format!("[SHOT]\nROT=1\nFlat={}\n", if prior { "no" } else { "yes" });
        if let Some(image) = case["image"].as_str() {
            pass.push_str(&format!("Image={image}\n"));
        }
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(&pass));
        let processed = layers
            .process_with_fixed_art(&IniFile::from_str(&art))
            .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.projectile("SHOT").unwrap().flat,
            case["effective_flat"].as_bool().unwrap(),
            "{}",
            case["name"]
        );
    }
}

fn process_rules_passes(root: &str, later: &str) -> ProcessedRulesLayers {
    let mut layers = RulesLayerStack::new(IniFile::from_str(root));
    layers.push(RulesLayerKind::Scenario, IniFile::from_str(later));
    layers.process().expect("synthetic Rules passes process")
}

#[test]
fn native_type_construction_trace_preserves_first_new_process_and_lazy_order() {
    let processed = process_rules_passes(
        "[Countries]\n0=Americans\n\
         [Sides]\nGDI=Americans,French\n\
         [SuperWeaponTypes]\n0=SW1\n1=SW2\n\
         [VehicleTypes]\n0=TANK\n\
         [Particles]\n0=SmokeParticle\n\
         [TANK]\nPrimary=Gun\n\
         [Gun]\nProjectile=Shell\n",
        "[Countries]\n0=americans\n1=British\n\
         [Sides]\nGDI=British\nNod=Russians\n\
         [SuperWeaponTypes]\n0=sw1\n2=SW3\n\
         [VehicleTypes]\n0=tank\n1=NEW\n\
         [Particles]\n1=SparkParticle\n\
         [NEW]\nPrimary=gun\n",
    );

    let actual = processed
        .native_type_construction_trace()
        .events()
        .iter()
        .map(|event| (event.family(), event.native_stored_id()))
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        vec![
            (NativeTypeConstructorFamily::HouseType, "Americans"),
            (NativeTypeConstructorFamily::Side, "GDI"),
            (NativeTypeConstructorFamily::SuperWeaponType, "SW1"),
            (NativeTypeConstructorFamily::SuperWeaponType, "SW2"),
            (NativeTypeConstructorFamily::UnitType, "TANK"),
            (NativeTypeConstructorFamily::WeaponType, "Gun"),
            (NativeTypeConstructorFamily::BulletType, "Shell"),
            (NativeTypeConstructorFamily::HouseType, "British"),
            (NativeTypeConstructorFamily::Side, "Nod"),
            (NativeTypeConstructorFamily::SuperWeaponType, "SW3"),
            (NativeTypeConstructorFamily::UnitType, "NEW"),
        ]
    );
    assert_eq!(
        processed
            .native_type_construction_trace()
            .allocated_super_weapon_type_count(),
        3
    );
    assert_eq!(
        processed
            .ini()
            .section("Sides")
            .unwrap()
            .get_for_test("GDI"),
        Some("British"),
        "Side constructor identity is the key, while the compatibility value remains the membership list"
    );
    assert!(
        actual
            .iter()
            .all(|(_, name)| !name.eq_ignore_ascii_case("SmokeParticle")
                && !name.eq_ignore_ascii_case("SparkParticle")),
        "ParticleType constructors do not call AssignUniqueID"
    );
}

/// Retail `[KTSTLEXP]` is an Animation and the elite Kirov bomb's warhead.
/// The AnimType reads only ART, so its empty Rules body must not replace the
/// warhead's keys in the projection.
#[test]
fn an_animation_keeps_the_rules_body_of_a_warhead_of_the_same_name() {
    use crate::rules::ruleset::RuleSet;
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[Warheads]\n0=BOOM\n[Animations]\n0=BOOM\n\
         [BOOM]\nCellSpread=2\nWall=yes\nProneDamage=70%\n",
    ))
    .process()
    .unwrap();
    let body = processed.ini().section("BOOM").expect("Rules body");
    assert_eq!(body.get_for_test("CellSpread"), Some("2"));
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let warhead = rules.warhead("BOOM").unwrap();
    assert_eq!(warhead.cell_spread_f64, 2.0);
    assert!(warhead.wall);
    assert_eq!(warhead.prone_damage_f64.to_bits(), 0x3fe6_6666_6666_6666);
}

/// Only a read the Ares way grows the weapon arrays past the eighteen (Ares
/// loader 10040020), and a launch restores only Rules read the way its game
/// reads (a test restores both): a saved stock registry holding extension
/// slots is refused before projection.
#[test]
fn saved_rules_refuse_ares_weapon_slots_and_modes_this_build_never_reads() {
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n",
    ))
    .process()
    .unwrap();
    let mut saved = serde_json::to_value(processed).unwrap();
    let registry = &mut saved["native_type_construction_trace"]["registry_state"];
    registry["reads_ares_way"] = false.into();
    registry["ares_armors"] = serde_json::Value::Null;
    registry["ares_prerequisites"] = serde_json::Value::Null;
    let validate = |saved: &serde_json::Value| {
        serde_json::from_value::<ProcessedRulesLayers>(saved.clone())
            .unwrap()
            .validate_saved_state()
    };
    assert!(validate(&saved).is_ok());
    saved["native_type_construction_trace"]["registry_state"]["families"]["Vehicle"][0]["weapon_slots"]
        ["extra_base"] = serde_json::json!(["GUN"]);
    assert!(matches!(
        validate(&saved),
        Err(crate::rules::error::RulesError::InvalidSavedState(_))
    ));
}

#[test]
fn rules_hash_preserves_pass_boundaries() {
    let single = RulesLayerStack::new(IniFile::from_str("[General]\nBuildSpeed=.58\n"));
    let mut layered = RulesLayerStack::new(IniFile::from_str("[General]\nBuildSpeed=.7\n"));
    layered.push(
        RulesLayerKind::LangRule,
        IniFile::from_str("[General]\nBuildSpeed=.58\n"),
    );
    assert_eq!(
        single
            .process()
            .expect("single Rules pass processes")
            .ini()
            .section("General")
            .unwrap()
            .get_for_test("BuildSpeed"),
        layered
            .process()
            .expect("layered Rules passes process")
            .ini()
            .section("General")
            .unwrap()
            .get_for_test("BuildSpeed")
    );
    assert_ne!(single.content_hash(), layered.content_hash());
}

/// Both stateful readers run through the normal ordered Process owner. Expected
/// identities come from original reader execution, not a second Rust parser.
#[test]
fn secret_lab_readers_match_original_constructor_retention_null_and_case_controls() {
    use crate::rules::ruleset::RuleSet;
    use serde_json::{Value, json};
    let native: Value =
        serde_json::from_str(crate::test_fixture::text("tools/can_build_secret_lab.json")).unwrap();
    for section in ["retained_history", "scalar_history"] {
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            // Original reader fixture supplies registered uppercase identities
            // before any lookup, including U0/B1 not named by its first pass.
            "[InfantryTypes]\n0=I0\n1=I1\n[VehicleTypes]\n0=U0\n1=U1\n\
             [BuildingTypes]\n0=B0\n1=B1\n2=LAB\n[LAB]\nStrength=100\n",
        ));
        let rows = std::iter::once((&native["readers"]["constructor"], None)).chain(
            native["readers"][section]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| (&row["state"], Some(row))),
        );
        for (expected, row) in rows {
            if let Some(row) = row {
                let mut ini = IniFile::empty();
                for (name, entries) in row["sections"].as_object().unwrap() {
                    let mut section = IniSection::new(name.to_owned());
                    for (key, value) in entries.as_object().unwrap() {
                        section.set(key, value.as_str().unwrap());
                    }
                    // Native skips absent sections; an empty [LAB] here is a
                    // reached body only if entries exist, as in physical INIs.
                    if !entries.as_object().unwrap().is_empty() {
                        ini.replace_first_section(section);
                    }
                }
                layers.push(RulesLayerKind::Scenario, ini);
            }
            let processed = layers.process().unwrap();
            let rules = RuleSet::from_processed_rules(&processed).unwrap();
            let lab = rules.object("LAB").unwrap().secret_lab();
            let lists = rules.general.secret_lab_choices();
            let overrides = lab.overrides_for_test();
            assert_eq!(
                json!({
                    "secret_lab": lab.enabled(),
                    "overrides": { "infantry": overrides[0], "unit": overrides[1], "building": overrides[2] },
                    "lists": { "infantry": lists[0], "unit": lists[1], "building": lists[2] },
                    "total": lists.iter().map(Vec::len).sum::<usize>(),
                }),
                *expected,
                "{section}: {row:?}"
            );
        }
    }
}

#[test]
fn secret_lab_stock_rules_and_mode_use_native_lists_and_unoverridden_lab() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let native = crate::test_fixture::json("tools/can_build_secret_lab.json");
    let expected = &native["readers"]["physical_layers"][0]["state"];
    let lists = retail.rules.general.secret_lab_choices();
    for (slot, key) in ["infantry", "unit", "building"].into_iter().enumerate() {
        assert_eq!(
            serde_json::to_value(&lists[slot]).unwrap(),
            expected["lists"][key]
        );
    }
    let lab = retail.rules.object("CASLAB").unwrap().secret_lab();
    assert!(lab.enabled());
    assert_eq!(lab.production_override(), None);
}

/// Original full Rules ctor and66E5D5/66B385 read-block controls, Steam
///gamemd: pointer identity/empty retention and signed ReadRange.
#[test]
fn waypoint_cue_drop_zone_rules_keep_native_defaults_layers_and_saved_state() {
    use crate::rules::ruleset::RuleSet;
    let publish = |p: &ProcessedRulesLayers| RuleSet::from_processed_rules(p).unwrap();
    let mut layers = RulesLayerStack::new(IniFile::empty());
    let initial = publish(&layers.process().unwrap());
    assert_eq!(initial.general.drop_zone_anim, None);
    assert_eq!(initial.general.drop_zone_radius, 1024);
    for (text, name, radius) in [
        (
            "[General]\nDropZoneAnim=BEACON\n[AudioVisual]\nDropZoneRadius=4\n",
            Some("BEACON"),
            1024,
        ),
        (
            "[General]\nDropZoneAnim=\n[AudioVisual]\nDropZoneRadius=\n",
            Some("BEACON"),
            1024,
        ),
        ("[AudioVisual]\nDropZoneRadius=2.75\n", Some("BEACON"), 704),
        ("[AudioVisual]\nDropZoneRadius=-1\n", Some("BEACON"), 704),
        ("[AudioVisual]\nDropZoneRadius=-0.5\n", Some("BEACON"), -128),
        (
            "[General]\ndropzoneanim=OTHER\n[AudioVisual]\ndropzoneradius=12\n",
            Some("BEACON"),
            -128,
        ),
        ("[General]\nDropZoneAnim=none\n", None, -128),
        ("[General]\nName=Missing keys\n", None, -128),
        ("[General]\nDropZoneAnim=beacon\n", Some("BEACON"), -128),
        ("[General]\nDropZoneAnim=<none>\n", None, -128),
    ] {
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(text));
        let current = publish(&layers.process().unwrap());
        assert_eq!(current.general.drop_zone_anim.as_deref(), name, "{text}");
        assert_eq!(current.general.drop_zone_radius, radius, "{text}");
    }
    let first = RulesLayerStack::new(IniFile::from_str(
        "[General]\nDropZoneAnim=BEACON\n[AudioVisual]\nDropZoneRadius=2.75\n",
    ))
    .process()
    .unwrap();
    let (_, trace) = first.into_ini_and_native_type_construction_trace();
    let saved = save_codec::serialize(&trace.into_registry_state_discarding_events()).unwrap();
    let retained: NativeRulesRegistryState = save_codec::deserialize(&saved).unwrap();
    let next_layers = RulesLayerStack::new(IniFile::from_str("[General]\nName=Same sources\n"));
    let continued = next_layers
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            save_codec::deserialize(&saved).unwrap(),
        )
        .unwrap();
    let continued = publish(&continued);
    assert_eq!(continued.general.drop_zone_anim.as_deref(), Some("BEACON"));
    assert_eq!(continued.general.drop_zone_radius, 704);
    let cold = publish(&next_layers.process().unwrap());
    assert_ne!(
        continued.simulation_config_hash(),
        cold.simulation_config_hash()
    );
    let reset = next_layers
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), retained.destructive_reset())
        .unwrap();
    let reset = publish(&reset);
    assert_eq!(
        reset.general.drop_zone_anim, None,
        "retired type references are cleared"
    );
    assert_eq!(
        reset.general.drop_zone_radius, 704,
        "Rules numeric field survives Type reset"
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    // The original reader on physical RULESMD's exact keys yields BEACON/1024.
    // The production fixture also reads optional LANGRULE, Battle, Hills and ARTMD.
    assert_eq!(
        retail.rules.general.drop_zone_anim.as_deref(),
        Some("BEACON")
    );
    assert_eq!(retail.rules.general.drop_zone_radius, 1024);
}

#[test]
fn warhead_cell_inset_uses_layered_float_reader_and_stock_battle_value() {
    use crate::rules::ruleset::RuleSet;

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[Warheads]\n0=WH\n[WH]\nCellInset=1.25\n",
    ));
    let first = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert_eq!(first.warhead("WH").unwrap().cell_inset_f32, 1.25);

    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[WH]\nCellInset=2.5\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[WH]\nCellSpread=4\n"),
    );
    let layered = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert_eq!(layered.warhead("WH").unwrap().cell_inset_f32, 2.5);

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    assert_eq!(
        retail
            .rules
            .warhead("RadEruptionWarhead")
            .expect("stock Battle RadEruptionWarhead")
            .cell_inset_f32,
        3.0
    );
}

/// Control-flow regression for71582B/717820 and the active repeated
/// ReadTypeData679A10 path; see tools/rules_oracle/techno_palette_binding.md.
#[test]
fn palette_binding_survives_image_changes_handoff_and_asset_refresh() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::rules::{art_data::ArtRegistry, ruleset::RuleSet};

    let art = IniFile::from_str("[FIRST]\nPalette= LiB \n[EMPTY]\nPalette= \n");
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=TYPE\n[TYPE]\nImage=FIRST\nStrength=10\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TYPE]\nImage=EMPTY\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    let state = trace.into_registry_state_discarding_events();
    let state = save_codec::deserialize(&save_codec::serialize(&state).unwrap()).unwrap();
    // No [TYPE] in this further pass: it must not reread its final Image.
    let continued = RulesLayerStack::new(IniFile::empty())
        .process_with_fixed_art_and_registry_state(&art, state)
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&continued).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    assert_eq!(rules.object("TYPE").unwrap().image, "EMPTY");
    assert_eq!(
        rules.object("TYPE").unwrap().custom_palette_name(),
        Some("lib")
    );

    let root = TestDirectory::new("palette-binding-refresh");
    let assets = AssetManager::from_loose_root_for_test(root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    assert!(
        rules
            .loaded_custom_palette_name(rules.object("TYPE").unwrap())
            .is_none()
    );
    assert!(
        rules
            .load_extra_building_palette(&assets, "tem", None)
            .is_none()
    );
    std::fs::write(root.path().join("LIBTEM.PAL"), [0u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    assert_eq!(
        rules.loaded_custom_palette_name(rules.object("TYPE").unwrap()),
        Some("lib")
    );
    assert!(
        rules
            .load_extra_building_palette(&assets, "tem", None)
            .is_some()
    );
    // A new theater binding replaces the entire capability catalog.
    rules.bind_effect_assets(&assets, "sno", "SNOW");
    assert!(
        rules
            .loaded_custom_palette_name(rules.object("TYPE").unwrap())
            .is_none()
    );

    let (_, trace) = continued.into_ini_and_native_type_construction_trace();
    let reset = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=TYPE\n[TYPE]\nImage=EMPTY\nStrength=10\n",
    ))
    .process_with_fixed_art_and_registry_state(
        &art,
        trace
            .into_registry_state_discarding_events()
            .destructive_reset(),
    )
    .unwrap();
    let mut rules = RuleSet::from_processed_rules(&reset).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    assert_eq!(rules.object("TYPE").unwrap().custom_palette_name(), None);
}

#[test]
fn palette_binding_requires_a_reached_type_read_and_replaces_nonempty_names() {
    use crate::rules::{art_data::ArtRegistry, ruleset::RuleSet};
    let art = IniFile::from_str(
        "[FIRST]\nPalette=one\n[SECOND]\nPalette=none\n[UNREAD]\nPalette=orphan\n",
    );
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=TYPE\n1=UNREAD\n[TYPE]\nImage=FIRST\nStrength=10\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TYPE]\nImage=SECOND\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    // Installation cannot run a second Palette reader, even with a different
    // ART snapshot or with a constructor-only [UNREAD] entry in that snapshot.
    rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
        "[SECOND]\nPalette=wrong\n[UNREAD]\nPalette=orphan\n",
    )));
    assert_eq!(
        rules.object("TYPE").unwrap().custom_palette_name(),
        Some("none")
    );
    assert_eq!(rules.object("UNREAD").unwrap().custom_palette_name(), None);
}

/// The optional Ares limit hook changes group admission, not the retained
/// Image/Palette reader or missing-file fallback (715857 ->715876).
#[test]
fn ares_palette_requests_use_retained_names_and_resolve_each_loaded_group() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::rules::{art_data::ArtRegistry, ruleset::RuleSet};
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let art = IniFile::from_str(
            "[FIRST]\nPalette=first\n[EMPTY]\n[A]\nPalette=wrong\n[B]\nPalette=second\n[MISS]\nPalette=absent\n",
        );
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[BuildingTypes]\n0=A\n1=B\n2=MISS\n[A]\nImage=FIRST\nStrength=10\n[B]\nStrength=10\n[MISS]\nStrength=10\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[A]\nImage=EMPTY\n"),
        );
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        assert_eq!(rules.object("A").unwrap().image, "EMPTY");
        assert_eq!(
            rules.object("A").unwrap().custom_palette_name(),
            Some("first")
        );
        assert_eq!(
            rules.object("B").unwrap().custom_palette_name(),
            Some("second")
        );
        let root = TestDirectory::new("ares-per-type-palette");
        std::fs::write(root.path().join("FIRSTTEM.PAL"), [1u8; 768]).unwrap();
        std::fs::write(root.path().join("SECONDTEM.PAL"), [2u8; 768]).unwrap();
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let (first_name, first) = rules
            .load_extra_building_palette(&assets, "tem", Some("first"))
            .unwrap();
        assert_eq!(first_name, "first");
        let second = rules.load_extra_building_palette(&assets, "tem", Some("second"));
        assert_eq!(second.is_some(), ares_way);
        if let Some((name, palette)) = second {
            assert_eq!(name, "second");
            assert_ne!(palette.to_rgba_bytes(), first.to_rgba_bytes());
        }
        assert!(
            rules
                .load_extra_building_palette(&assets, "tem", Some("absent"))
                .is_none()
        );
        assert_eq!(
            rules
                .load_extra_building_palette(&assets, "tem", None)
                .unwrap()
                .0,
            "first"
        );
    }
}

#[test]
fn late_map_building_preserves_the_wall_and_crater() {
    let mut stack = RulesLayerStack::new(IniFile::from_str(
        "[OverlayTypes]\n0=DUAL\n[DUAL]\nRadarColor=100,0,0\nWall=yes\n\
         [SmudgeTypes]\n0=SCAR\n[SCAR]\nWidth=3\nCrater=yes\n",
    ));
    stack.push(
        RulesLayerKind::Scenario,
        IniFile::from_str(
            "[BuildingTypes]\n0=DUAL\n1=SCAR\n[DUAL]\nStrength=300\n[SCAR]\nStrength=150\n",
        ),
    );
    let art = IniFile::from_str("[DUAL]\nDamageLevels=3\n");
    let processed = stack.process_with_fixed_art(&art).unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert_eq!(rules.object("DUAL").unwrap().strength, 300);
    let overlays = rules.overlay_registry();
    let wall = overlays.flags_by_name("DUAL").unwrap();
    let crater = rules.smudge_types.get(0).unwrap();
    assert_eq!(wall.damage_levels, 3);
    let mut terrain = crate::map::resolved_terrain::test_grid(
        12,
        12,
        crate::map::resolved_terrain::test_loader_clear_cell,
    );
    terrain.set_overlay_types_for_test(overlays);
    let mut grid = crate::sim::overlay_grid::OverlayGrid::new(12, 12);
    grid.place_overlay(6, 6, overlays.id_for_name("DUAL").unwrap(), 0);
    crate::sim::overlay_grid::damage_wall_overlay_with_terrain(
        &mut grid,
        overlays,
        Some(&mut terrain),
        6,
        6,
        300,
        &mut crate::sim::rng::SimRng::new(740),
    );
    assert_eq!(grid.cell(6, 6).overlay_data, 16, "one level of wall damage");
    assert_eq!(wall.y_draw_offset(), -12.0);
    assert_eq!(crater.encoded_cell_offset(2), Some((2, 0)));
    assert_eq!(wall.radar_color, Some([100, 0, 0]));
    assert!(wall.wall);
    assert_eq!(overlays.wall_mask()[0] & 1, 1);
    assert_eq!(wall.strength, 300);
    assert_eq!(crater.width, 3);
    assert!(crater.crater);
}

#[test]
#[ignore = "requires retail rules and art"]
fn stock_walls_keep_their_building_and_overlay_values() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    for name in ["GAWALL", "NAWALL"] {
        let building = rules.object(name).unwrap();
        let overlay = rules.overlay_registry().flags_by_name(name).unwrap();
        assert_eq!(building.strength, 300);
        assert!(overlay.wall);
        assert_eq!(overlay.strength, building.strength);
    }
    assert!(rules.smudge_types.find_by_name("CR1").is_some());
    assert!(rules.country_multiplay_passive("Special"));
    assert!(rules.warhead("Special").is_some());
}

/// #5711: a weapon's `Anim=` names an AnimType no `[Animations]` sweep
/// registered. Stock gamemd FindOrAllocates the type while reading the weapon
/// body, after this pass's Anim sweep, so its fixed-ART body is read on the
/// next `RulesClass::Process` pass. Ares' ParseList hook is Find-only and used
/// to drop the name entirely; VERA keeps the stock allocation in both modes so
/// the muzzle flash resolves like every other named animation.
#[test]
fn weapon_anim_names_join_the_animation_family_and_read_art_on_a_later_pass() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let root = IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[Animations]\n0=REGISTERED\n\
             [TANK]\nPrimary=GUN\n\
             [GUN]\nDamage=1\nAnim=FLASH,REGISTERED\n",
        );
        let art = IniFile::from_str("[FLASH]\nRate=450\n[REGISTERED]\nRate=300\n");
        let mut layers = RulesLayerStack::new(root);
        let read = |layers: &RulesLayerStack| {
            let rules =
                RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap())
                    .unwrap();
            let art_read = |name: &str| {
                rules
                    .anim_type_art_read_states()
                    .iter()
                    .find(|(id, _)| id == name)
                    .map(|(_, read)| *read)
            };
            (
                rules.weapon("GUN").unwrap().anim.clone(),
                art_read("FLASH"),
                art_read("REGISTERED"),
            )
        };

        let (anims, flash, registered) = read(&layers);
        assert_eq!(
            anims,
            vec!["FLASH".to_owned(), "REGISTERED".to_owned()],
            "the weapon keeps every Anim= name, including one no registry held ({ares_way})"
        );
        assert_eq!(
            flash,
            Some(false),
            "a weapon-minted Anim joins the family after this pass's Anim sweep ({ares_way})"
        );
        assert_eq!(
            registered,
            Some(true),
            "an [Animations] type reads its ART body on the first pass ({ares_way})"
        );

        // The launch chain's next Process layer (game mode, then the map)
        // sweeps the whole live Anim registry and reads FLASH's ART body.
        layers.push(RulesLayerKind::Scenario, IniFile::empty());
        let (anims, flash, _) = read(&layers);
        assert_eq!(
            flash,
            Some(true),
            "the later pass reads the weapon-named Anim's ART body ({ares_way})"
        );
        assert_eq!(
            anims,
            vec!["FLASH".to_owned(), "REGISTERED".to_owned()],
            "an empty later layer retains the resolved names ({ares_way})"
        );
    }
}

/// #5711: the Ares warhead `AnimList=` keeps its Find-only read, but it runs
/// after the weapon family, so a name the weapon family just allocated is
/// found there too. Stock gamemd resolves the same name in both places.
#[test]
fn the_warhead_anim_list_finds_a_weapon_allocated_animation() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let root = IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[Animations]\n0=REGISTERED\n\
             [Warheads]\n0=HEAD\n[TANK]\nPrimary=GUN\n\
             [GUN]\nDamage=1\nAnim=MINTED\n\
             [HEAD]\nAnimList=MINTED\n",
        );
        let art = IniFile::from_str("[MINTED]\nRate=450\n[REGISTERED]\nRate=300\n");
        let layers = RulesLayerStack::new(root);
        let rules =
            RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap();
        assert_eq!(
            rules.warhead("HEAD").unwrap().anim_list,
            vec!["MINTED".to_owned()],
            "the warhead AnimList finds the name the weapon family allocated ({ares_way})"
        );
    }
}

/// #5711: the resolution contract of the weapon `Anim=` list. `none` drops the
/// names, and a name no artmd section holds joins the family without an ART
/// body.
#[test]
fn weapon_anim_list_keeps_the_stock_resolution_contract() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let art = IniFile::from_str("[KEPT]\nRate=450\n[REGISTERED]\nRate=300\n");
        let read = |weapon_anim: &str| {
            let root = IniFile::from_str(&format!(
                "[VehicleTypes]\n0=TANK\n[Animations]\n0=REGISTERED\n\
                 [TANK]\nPrimary=GUN\n[GUN]\nDamage=1\nAnim={weapon_anim}\n"
            ));
            let layers = RulesLayerStack::new(root);
            let rules =
                RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap())
                    .unwrap();
            (
                rules.weapon("GUN").unwrap().anim.clone(),
                rules
                    .anim_type_art_read_states()
                    .iter()
                    .find(|(id, _)| *id == "NOART")
                    .map(|(_, read)| *read),
            )
        };

        assert!(
            read("none").0.is_empty(),
            "Anim=none drops the names ({ares_way})"
        );
        let (anims, noart) = read("NOART");
        assert_eq!(
            anims,
            vec!["NOART".to_owned()],
            "a name no registry holds still joins the family ({ares_way})"
        );
        assert_eq!(
            noart, Some(false),
            "a name no artmd section holds reads no ART body ({ares_way})"
        );
    }
}
