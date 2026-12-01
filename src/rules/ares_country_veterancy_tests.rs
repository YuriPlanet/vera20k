//! Retained Country owner against executed Ares component controls. The native
//! fixture declares cached INI/prior registry state; production layer, save and
//! reset checks below separately exercise the connected Rules owner.

use super::*;
use crate::rules::ruleset::RuleSet;
use crate::util::save_codec;

fn continue_process(processed: ProcessedRulesLayers, pass: IniFile) -> ProcessedRulesLayers {
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    RulesLayerStack::new(pass)
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap()
}

#[test]
fn ares_country_veterancy_reaches_layers_save_hash_validation_and_reset() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[Countries]\n0=PARENT\n1=CHILD\n\
         [PARENT]\nParentCountry=PARENT\nVeteranBuildings=KNOWN\n\
         [CHILD]\nParentCountry=PARENT\n\
         [BuildingTypes]\n0=KNOWN\n1=PRIOR\n[KNOWN]\nStrength=100\n[PRIOR]\nStrength=100\n",
    ))
    .process()
    .unwrap();
    let bytes = save_codec::serialize(&processed).unwrap();
    let restored: ProcessedRulesLayers = save_codec::deserialize(&bytes).unwrap();
    let continued = continue_process(
        restored,
        IniFile::from_str("[PARENT]\nVeteranBuildings=PRIOR\n"),
    );
    let rules = RuleSet::from_processed_rules(&continued).unwrap();
    assert!(rules.country_starts_veteran("CHILD", rules.object("KNOWN").unwrap()));
    assert!(!rules.country_starts_veteran("CHILD", rules.object("PRIOR").unwrap()));
    assert!(rules.country_starts_veteran("PARENT", rules.object("PRIOR").unwrap()));

    let mut altered = serde_json::to_value(&continued).unwrap();
    altered["native_type_construction_trace"]["registry_state"]["families"]["Country"][1]["country_veterancy"]
        ["ares"]["parent_initialized"] = false.into();
    let altered: ProcessedRulesLayers = serde_json::from_value(altered).unwrap();
    let other = RuleSet::from_processed_rules(&altered).unwrap();
    assert_ne!(
        rules.simulation_config_hash(),
        other.simulation_config_hash(),
        "the first-attempt flag affects future reads even when current lists match"
    );
    let retried = continue_process(altered, IniFile::empty());
    let retried = RuleSet::from_processed_rules(&retried).unwrap();
    assert!(retried.country_starts_veteran("CHILD", retried.object("PRIOR").unwrap()));

    let mut bad = serde_json::to_value(&continued).unwrap();
    bad["native_type_construction_trace"]["registry_state"]["families"]["Country"][1]["country_veterancy"]
        ["ares"]["buildings"] = serde_json::json!(["UNREGISTERED"]);
    let bad: ProcessedRulesLayers = serde_json::from_value(bad).unwrap();
    assert!(RuleSet::from_processed_rules(&bad).is_err());
    let (_, trace) = continued.into_ini_and_native_type_construction_trace();
    let reset = RulesLayerStack::new(IniFile::from_str(
        "[Countries]\n0=CHILD\n[BuildingTypes]\n0=KNOWN\n[KNOWN]\nStrength=100\n",
    ))
    .process_with_fixed_art_and_registry_state(
        &IniFile::empty(),
        trace
            .into_registry_state_discarding_events()
            .destructive_reset(),
    )
    .unwrap();
    let reset = RuleSet::from_processed_rules(&reset).unwrap();
    assert!(!reset.country_starts_veteran("CHILD", reset.object("KNOWN").unwrap()));
}
