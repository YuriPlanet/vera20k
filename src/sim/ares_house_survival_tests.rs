//! Production reader/lifecycle regressions; executable Ares controls live with
//! the existing house_defeat_gate oracle. These tests do not certify whole-mod
//! or downstream Blowup_All parity.

use super::HouseTracking;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::util::save_codec;

fn native_corpus() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/spatial_oracle/ares_house_survival.json")
}

#[test]
fn keep_alive_retains_nullable_input_through_rules_registry_save() {
    let resume = |setting: Option<&str>| {
        let row = setting.map_or_else(String::new, |value| format!("KeepAlive={value}\n"));
        let initial = RulesLayerStack::new(IniFile::from_str(&format!(
            "[VehicleTypes]\n0=CONTROL\n[CONTROL]\n{row}",
        )))
        .process()
        .unwrap();
        let (_, trace) = initial.into_ini_and_native_type_construction_trace();
        let registry = trace.into_registry_state_discarding_events();
        let registry = save_codec::deserialize(&save_codec::serialize(&registry).unwrap()).unwrap();
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=CONTROL\n[CONTROL]\nKeepAlive=<none>\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[CONTROL]\nName=Retained\n"),
        );
        let resumed = layers
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), registry)
            .unwrap();
        RuleSet::from_processed_rules(&resumed).unwrap()
    };
    let absent = resume(None);
    let yes = resume(Some("yes"));
    let no = resume(Some("none"));
    assert_eq!(absent.object("CONTROL").unwrap().keep_alive(), None);
    assert_eq!(
        yes.object("CONTROL").unwrap().keep_alive(),
        yes.ares_form().then_some(true)
    );
    assert_eq!(
        no.object("CONTROL").unwrap().keep_alive(),
        no.ares_form().then_some(false)
    );
    assert_eq!(
        yes.simulation_config_hash() != no.simulation_config_hash(),
        yes.ares_form(),
        "identical current layers retain the earlier effective input",
    );
    assert_eq!(
        absent.simulation_config_hash() != no.simulation_config_hash(),
        absent.ares_form(),
        "unset and explicit false are distinct type state",
    );
}

#[test]
fn keep_alive_counter_and_future_removal_input_are_hashed_independently() {
    use crate::util::state_hasher::StateHasher;
    use std::hash::Hasher;
    let _ares = crate::rules::ares_switch::read_ares_way(true);

    let hash = |tracking: &HouseTracking| {
        let mut hasher = StateHasher::new();
        tracking.hash_defeat_counters(&mut hasher);
        hasher.finish()
    };
    let mut tracking = HouseTracking::default();
    let empty = hash(&tracking);
    // The executed stream's event-history prior is never rebuilt from objects.
    let corpus = native_corpus();
    let stream = &corpus["stream_cases"][1];
    tracking.keep_alive = stream["input"]["keep_alive_count"].as_i64().unwrap() as i32;
    let negative = hash(&tracking);
    assert_ne!(negative, empty);
    let restored: HouseTracking =
        save_codec::deserialize(&save_codec::serialize(&tracking).unwrap()).unwrap();
    assert_eq!(
        restored.keep_alive as i64,
        stream["restored"]["keep_alive_count"].as_i64().unwrap()
    );
    assert_eq!(hash(&restored), negative);
    assert!(restored.game_alive(true, true, [], None, |_| panic!("KeepAlive precedes scans")));

    let input_hash = |keep_alive| {
        let mut hasher = StateHasher::new();
        super::TrackingFacts {
            keep_alive,
            ..Default::default()
        }
        .hash_retained_inputs(&mut hasher);
        hasher.finish()
    };
    assert_ne!(input_hash(true), input_hash(false));
}
