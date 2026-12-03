//! Production Rules reader regressions for installed Ares FactoryOwners.
//! Reader/constructor/phase expectations currently rest on instructions
//! 1003CB1D,1003DEC0,1003E973,1003FAE0,1003C310,1001BA90, not executed
//! FactoryOwners list goldens. This does not claim full production/save parity.
//! Shared Country Find below separately consumes the existing executed
//! ares_country_veterancy parent_find controls; qualification suffix execution
//! is retained in tools/rules_oracle/ares_factory_owners.{json,md}.

use super::*;
use crate::rules::ruleset::{CountryIdx, RuleSet};
use crate::util::save_codec;

#[test]
fn shared_ares_country_find_matches_native_controls_and_rules_projection() {
    let native =
        &crate::test_fixture::json("tools/rules_oracle/ares_country_veterancy.json")["parent_find"];
    let ids: Vec<_> = native["registry_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    let mut text = String::from("[Countries]\n");
    for (index, id) in ids.iter().enumerate() {
        text.push_str(&format!("{index}={id}\n"));
    }
    text.push_str("[PARENT]\nName=PARENT_ALIAS\n");
    let rules = RuleSet::from_ini(&IniFile::from_str(&text)).unwrap();
    for row in native["rows"].as_array().unwrap() {
        let token = row["token"].as_str().unwrap();
        let expected = row["returned_registry_index"]
            .as_u64()
            .map(|index| CountryIdx(u16::try_from(index).unwrap()));
        assert_eq!(
            ares_country_index_of_name(token, ids.iter().copied()),
            expected,
            "{row}"
        );
        // The production allocator excludes sentinel IDs and duplicate case
        // variants. Compare the same native returned identity in that registry.
        let expected = row["returned_id"]
            .as_str()
            .and_then(|id| rules.country_index(id));
        assert_eq!(rules.ares_find_country(token), expected, "{row}");
    }
    {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let mut reader = RulesPassProcessor::default();
        for id in ids {
            reader.find_or_construct(RulesTypeFamily::Country, id);
        }
        let building = reader.find_or_construct(RulesTypeFamily::Building, "CONTROL");
        reader.process_techno_family(
            RulesTypeFamily::Building,
            &IniFile::from_str("[CONTROL]\nFactoryOwners=NoNe,<NONE>,dup,parent\n"),
            &IniFile::empty(),
            &crate::rules::sound_ini::SoundRegistry::default(),
        );
        assert_eq!(
            reader.families[&RulesTypeFamily::Building][building]
                .factory_owners
                .as_ref()
                .unwrap()
                .allowed,
            vec![CountryIdx(3), CountryIdx(0)],
            "FactoryOwners uses the same Find even with registered sentinel IDs"
        );
        let child = reader.find_or_construct(RulesTypeFamily::Country, "CHILD");
        reader.family_mut(RulesTypeFamily::Country)[child].country_parent = "none".to_owned();
        reader.family_mut(RulesTypeFamily::Country)[1]
            .country_veterancy
            .ares
            .buildings = vec!["CONTROL".to_owned()];
        reader.process_ares_country(child, &IniFile::empty(), false);
        let state = &reader.families[&RulesTypeFamily::Country][child]
            .country_veterancy
            .ares;
        assert!(state.parent_initialized);
        assert!(
            state.buildings.is_empty(),
            "Country inheritance also rejects the registered sentinel"
        );
    }
}

#[test]
fn factory_state_save_restore_hash_validation_and_reset_preserve_one_owner() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let initial = RulesLayerStack::new(IniFile::from_str(
        "[Countries]\n0=A\n1=B\n[BuildingTypes]\n0=CONTROL\n[CONTROL]\n\
         FactoryOwners=A,A,B\nFactoryOwners.Forbidden=B\n\
         BuiltAt=CONTROL,CONTROL\nFactory.ExplicitOnly=yes\n\
         FactoryOwners.Permanent=yes\nFactoryOwners.HasAllPlans=yes\n",
    ))
    .process()
    .unwrap();
    let bytes = save_codec::serialize(&initial).unwrap();
    let restored: ProcessedRulesLayers = save_codec::deserialize(&bytes).unwrap();
    let rules = RuleSet::from_processed_rules(&restored).unwrap();
    assert_eq!(
        rules.object("CONTROL").unwrap().factory_owners(),
        &[CountryIdx(0), CountryIdx(0), CountryIdx(1)]
    );
    assert_eq!(rules.object("CONTROL").unwrap().built_at(), &[0, 0]);
    assert!(rules.object("CONTROL").unwrap().factory_explicit_only());
    let mut altered = serde_json::to_value(&restored).unwrap();
    let state = &mut altered["native_type_construction_trace"]["registry_state"]["families"]["Building"]
        [0]["factory_owners"];
    state["phase"] = 3.into();
    let altered: ProcessedRulesLayers = serde_json::from_value(altered).unwrap();
    let other = RuleSet::from_processed_rules(&altered).unwrap();
    assert_ne!(
        rules.simulation_config_hash(),
        other.simulation_config_hash(),
        "phase changes future read admission"
    );
    let mut bad = serde_json::to_value(&restored).unwrap();
    bad["native_type_construction_trace"]["registry_state"]["families"]["Building"][0]["factory_owners"]
        ["allowed"] = serde_json::json!([2]);
    let bad: ProcessedRulesLayers = serde_json::from_value(bad).unwrap();
    assert!(RuleSet::from_processed_rules(&bad).is_err());
    let mut bad = serde_json::to_value(&restored).unwrap();
    bad["native_type_construction_trace"]["registry_state"]["families"]["Building"][0]["factory_owners"]
        ["built_at"] = serde_json::json!([-1]);
    let bad: ProcessedRulesLayers = serde_json::from_value(bad).unwrap();
    assert!(RuleSet::from_processed_rules(&bad).is_err());

    let (_, trace) = restored.into_ini_and_native_type_construction_trace();
    let reset = RulesLayerStack::new(IniFile::from_str(
        "[Countries]\n0=A\n[BuildingTypes]\n0=CONTROL\n[CONTROL]\nStrength=100\n",
    ))
    .process_with_fixed_art_and_registry_state(
        &IniFile::empty(),
        trace
            .into_registry_state_discarding_events()
            .destructive_reset(),
    )
    .unwrap();
    let reset = RuleSet::from_processed_rules(&reset).unwrap();
    let object = reset.object("CONTROL").unwrap();
    assert!(object.factory_owners().is_empty());
    assert!(object.forbidden_factory_owners().is_empty());
    assert!(!object.factory_owners_permanent());
    assert!(!object.factory_has_all_plans());
    assert!(object.built_at().is_empty());
    assert!(!object.factory_explicit_only());
}

#[test]
fn retained_global_controls_match_native_constructor_and_eight_read_history_controls() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let native = &crate::test_fixture::json("tools/rules_oracle/ares_factory_owners.json")["global_controls"];
    let mut state = AresGlobalControls::default();
    assert_eq!(
        i64::from(state.phase),
        native["initial"]["phase"].as_i64().unwrap()
    );
    assert_eq!(
        state.allow_bypass_build_limit.map(u8::from).as_slice(),
        native["initial"]["allow_bypass_by_difficulty"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() as u8)
            .collect::<Vec<_>>()
    );
    state.phase = 2; // Native controls explicitly bypass unrelated first-phase initialization.
    for row in native["rows"].as_array().unwrap() {
        let before: Vec<_> = row["before"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() != 0)
            .collect();
        assert_eq!(state.allow_bypass_build_limit.as_slice(), before, "{row}");
        let pass = match row["supplied_ascii"].as_str() {
            Some(value) => IniFile::from_str(&format!(
                "[GlobalControls]\nAllowBypassBuildLimit={value}\n"
            )),
            None => IniFile::empty(),
        };
        state.read_pass(&pass);
        let after: Vec<_> = row["after"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_u64().unwrap() != 0)
            .collect();
        assert_eq!(state.allow_bypass_build_limit.as_slice(), after, "{row}");
        assert_eq!(i64::from(state.phase), row["phase_after"].as_i64().unwrap());
    }
    for phase in [-1, 0, 1, 2, 3] {
        let mut state = AresGlobalControls {
            phase,
            allow_bypass_build_limit: [true; 3],
            ..Default::default()
        };
        state.read_pass(&IniFile::from_str(
            "[GlobalControls]\nAllowBypassBuildLimit=no,bad,yes\n",
        ));
        assert_eq!(
            state.allow_bypass_build_limit,
            if (0..=2).contains(&phase) {
                [true, true, false]
            } else {
                [true; 3]
            }
        );
        assert_eq!(
            state.phase,
            if (0..=2).contains(&phase) { 2 } else { phase }
        );
    }
}

#[test]
fn global_controls_process_save_and_hash_retain_flag_prefix_and_reader_phase() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let initial = RulesLayerStack::new(IniFile::from_str(
        "[GlobalControls]\nAllowBypassBuildLimit=yes,yes,yes\n",
    ))
    .process()
    .unwrap();
    let (_, trace) = initial.into_ini_and_native_type_construction_trace();
    let continued = RulesLayerStack::new(IniFile::from_str(
        "[GlobalControls]\nAllowBypassBuildLimit=no,bad,yes\n",
    ))
    .process_with_fixed_art_and_registry_state(
        &IniFile::empty(),
        trace.into_registry_state_discarding_events(),
    )
    .unwrap();
    let bytes = save_codec::serialize(&continued).unwrap();
    let restored: ProcessedRulesLayers = save_codec::deserialize(&bytes).unwrap();
    let rules = RuleSet::from_processed_rules(&restored).unwrap();
    assert!(rules.ares_ai_bypasses_build_limit(0));
    assert!(rules.ares_ai_bypasses_build_limit(1));
    assert!(!rules.ares_ai_bypasses_build_limit(2));
    let mut altered = serde_json::to_value(&restored).unwrap();
    altered["native_type_construction_trace"]["registry_state"]["ares_global_controls"]["phase"] =
        3.into();
    let altered: ProcessedRulesLayers = serde_json::from_value(altered).unwrap();
    assert_ne!(
        rules.simulation_config_hash(),
        RuleSet::from_processed_rules(&altered)
            .unwrap()
            .simulation_config_hash()
    );
    let (_, trace) = altered.into_ini_and_native_type_construction_trace();
    let skipped = RulesLayerStack::new(IniFile::from_str(
        "[GlobalControls]\nAllowBypassBuildLimit=no,no,yes\n",
    ))
    .process_with_fixed_art_and_registry_state(
        &IniFile::empty(),
        trace.into_registry_state_discarding_events(),
    )
    .unwrap();
    assert_eq!(
        skipped.ares_global_controls().allow_bypass_build_limit,
        [true, true, false]
    );
    let (_, trace) = restored.into_ini_and_native_type_construction_trace();
    let type_reset = trace
        .into_registry_state_discarding_events()
        .destructive_reset();
    assert_eq!(
        type_reset.ares_global_controls.allow_bypass_build_limit,
        [true, true, false]
    );
    assert_eq!(type_reset.ares_global_controls.phase, 2);
    let retained = RulesLayerStack::new(IniFile::empty())
        .process_with_fixed_art_and_registry_state(&IniFile::empty(), type_reset)
        .unwrap();
    assert_eq!(
        retained.ares_global_controls().allow_bypass_build_limit,
        [true, true, false]
    );
    let (_, trace) = retained.into_ini_and_native_type_construction_trace();
    let mut cleared = trace.into_registry_state_discarding_events();
    cleared.clear_scenario_global_controls();
    assert_eq!(
        cleared.ares_global_controls,
        AresGlobalControls::default(),
        "actual ScenarioClear reconstructs RulesExt separately from TypeReset"
    );
}
