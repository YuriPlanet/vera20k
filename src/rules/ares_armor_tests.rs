//! Native inputs/results are consumed at the fixture boundary; the production
//! RulesLayerStack owns all registrations, binding, layering and projections.

use crate::rules::armor::ArmorId;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

use super::*;
use crate::rules::native_processing::ProcessedRulesLayers;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::util::save_codec;
use serde_json::Value;

fn native() -> &'static Value {
    crate::test_fixture::json("tools/rules_oracle/ares_armor.json")
}

fn row(name: &str) -> &'static Value {
    native()["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("native armor control {name}"))
}

fn assert_versus(actual: Versus, expected: &Value) {
    assert_eq!(
        actual.multiplier.bits(),
        u64::from_str_radix(expected["multiplier_bits"].as_str().unwrap(), 16).unwrap()
    );
    assert_eq!(actual.force_fire, expected["force_fire"].as_bool().unwrap());
    assert_eq!(actual.retaliate, expected["retaliate"].as_bool().unwrap());
    assert_eq!(
        actual.passive_acquire,
        expected["passive_acquire"].as_bool().unwrap()
    );
}

fn native_pass(control: &Value) -> IniFile {
    let mut ini = IniFile::empty();
    for event in control["events"].as_array().unwrap() {
        if event["service"] != "supplied_ReadString" && event["service"] != "supplied_ReadBool" {
            continue;
        }
        let Some(value) = event["value"].as_str() else {
            continue;
        };
        let name = event["section"].as_str().unwrap();
        let mut section = ini
            .section(name)
            .cloned()
            .unwrap_or_else(|| IniSection::new(name.into()));
        section.set(event["key"].as_str().unwrap(), value);
        ini.replace_first_section(section);
    }
    ini
}

fn inherited_layers() -> RulesLayerStack {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut root = native_pass(row("warhead_inline_inheritance"));
    root.merge(&IniFile::from_str(
        "[Warheads]\n0=TestWH\n[VehicleTypes]\n0=TARGET\n[TARGET]\nArmor=paper\n",
    ));
    RulesLayerStack::new(root)
}

fn compare_wh(processed: &ProcessedRulesLayers, expected: &Value) {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_processed_rules(processed).unwrap();
    let catalog = processed.ares_armors().unwrap();
    let state = rules.warhead("TestWH").unwrap();
    for (name, expected) in expected.as_object().unwrap() {
        let armor = catalog.find(name).unwrap();
        let actual = state.ares_verses_hash_state().unwrap().entries[armor.index()];
        assert_versus(actual, expected);
        assert_eq!(state.interaction(armor).multiplier(), actual.multiplier);
    }
}

fn continue_process(processed: ProcessedRulesLayers, pass: IniFile) -> ProcessedRulesLayers {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    RulesLayerStack::new(pass)
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap()
}

#[test]
fn retained_binding_changes_hash_even_when_current_source_and_catalog_match() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut unknown_first = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=TARGET\n[TARGET]\nArmor=future\n",
    ));
    unknown_first.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[ArmorTypes]\nfuture=steel\n[TARGET]\nStrength=100\n"),
    );
    let unknown = continue_process(unknown_first.process().unwrap(), IniFile::empty());
    let mut known_first = RulesLayerStack::new(IniFile::from_str(
        "[ArmorTypes]\nfuture=steel\n[VehicleTypes]\n0=TARGET\n[TARGET]\nArmor=future\n",
    ));
    known_first.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TARGET]\nStrength=100\n"),
    );
    let known = continue_process(known_first.process().unwrap(), IniFile::empty());
    let unknown = RuleSet::from_processed_rules(&unknown).unwrap();
    let known = RuleSet::from_processed_rules(&known).unwrap();
    assert_eq!(unknown.source_ini_hash(), known.source_ini_hash());
    assert_ne!(
        unknown.object("TARGET").unwrap().armor_id(),
        known.object("TARGET").unwrap().armor_id()
    );
    assert_ne!(
        unknown.simulation_config_hash(),
        known.simulation_config_hash()
    );
}

#[test]
fn armor_id_above_255_reaches_the_same_warhead_record_after_saved_roundtrip() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut text = String::from("[ArmorTypes]\n");
    for index in 0..260 {
        text.push_str(&format!("custom{index}=steel\n"));
    }
    text.push_str(
        "[VehicleTypes]\n0=TARGET\n[TARGET]\nArmor=custom259\n[Warheads]\n0=TestWH\n\
                   [TestWH]\nVersus.custom259=25%\n",
    );
    let processed = RulesLayerStack::new(IniFile::from_str(&text))
        .process()
        .unwrap();
    let bytes = save_codec::serialize(&processed).unwrap();
    let restored: ProcessedRulesLayers = save_codec::deserialize(&bytes).unwrap();
    let rules = RuleSet::from_processed_rules(&restored).unwrap();
    let armor = rules.object("TARGET").unwrap().armor_id();
    assert!(armor.index() > usize::from(u8::MAX));
    assert_eq!(
        rules
            .warhead("TestWH")
            .unwrap()
            .interaction(armor)
            .multiplier()
            .bits(),
        u64::from_str_radix(
            row("warhead_inline_inheritance")["result"]["steel"]["multiplier_bits"]
                .as_str()
                .unwrap(),
            16,
        )
        .unwrap()
    );
    assert_eq!(
        rules.simulation_config_hash(),
        RuleSet::from_processed_rules(&processed)
            .unwrap()
            .simulation_config_hash()
    );
}

#[test]
fn saved_handoff_retains_extension_history_but_scenario_reset_rebuilds_it() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut layers = inherited_layers();
    layers.push(
        RulesLayerKind::Scenario,
        native_pass(row("warhead_reread_retains_custom")),
    );
    let processed = layers.process().unwrap();
    let original_hash = RuleSet::from_processed_rules(&processed)
        .unwrap()
        .simulation_config_hash();
    let bytes = save_codec::serialize(&processed).unwrap();
    let restored: ProcessedRulesLayers = save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        RuleSet::from_processed_rules(&restored)
            .unwrap()
            .simulation_config_hash(),
        original_hash
    );
    let continued = continue_process(restored, IniFile::empty());
    compare_wh(&continued, &row("warhead_reread_retains_custom")["result"]);
    let (_, trace) = continued.into_ini_and_native_type_construction_trace();
    let reset = RulesLayerStack::new(IniFile::from_str("[Warheads]\n0=TestWH\n"))
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace
                .into_registry_state_discarding_events()
                .destructive_reset(),
        )
        .unwrap();
    assert_eq!(reset.ares_armors().unwrap().len(), 11);
    let rules = RuleSet::from_processed_rules(&reset).unwrap();
    assert_eq!(
        rules
            .warhead("TestWH")
            .unwrap()
            .interaction(ArmorId::NONE)
            .multiplier(),
        NativeF64Bits::ONE
    );
}

#[test]
fn effective_extension_records_change_hash_for_identical_current_source() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let first = continue_process(inherited_layers().process().unwrap(), IniFile::empty());
    let mut later = inherited_layers();
    later.push(
        RulesLayerKind::Scenario,
        native_pass(row("warhead_reread_retains_custom")),
    );
    let second = continue_process(later.process().unwrap(), IniFile::empty());
    let first = RuleSet::from_processed_rules(&first).unwrap();
    let second = RuleSet::from_processed_rules(&second).unwrap();
    assert_eq!(first.source_ini_hash(), second.source_ini_hash());
    assert_ne!(
        first.simulation_config_hash(),
        second.simulation_config_hash()
    );
}

#[test]
fn malformed_saved_catalog_bound_indices_and_record_vectors_are_rejected() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let original = serde_json::to_value(inherited_layers().process().unwrap()).unwrap();
    for defect in [
        "catalog_index",
        "object_index",
        "warhead_vector",
        "missing_extension",
    ] {
        let mut saved = original.clone();
        let registry = &mut saved["native_type_construction_trace"]["registry_state"];
        match defect {
            "catalog_index" => {
                registry["ares_armors"]["armors"][11]["default_index"] = u32::MAX.into()
            }
            "object_index" => registry["families"]["Vehicle"][0]["armor_id"] = u32::MAX.into(),
            "warhead_vector" => {
                registry["families"]["Warhead"][0]["ares_verses"]["entries"] = serde_json::json!([])
            }
            "missing_extension" => registry["families"]["Warhead"][0]["ares_verses"] = Value::Null,
            _ => unreachable!(),
        }
        let restored: ProcessedRulesLayers = serde_json::from_value(saved).unwrap();
        assert!(
            RuleSet::from_processed_rules(&restored).is_err(),
            "{defect}"
        );
    }
}
