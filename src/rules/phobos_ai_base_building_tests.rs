//! Phobos `[AI]` base-building keys (`Ext/Rules/Body.cpp` rules ext,
//! `Ext/BuildingType/Hooks.Placing.cpp`): the six switches, their documented
//! defaults and the data trigger that keeps them out of a build feature.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn rules(ai: &str) -> RuleSet {
    let text = format!(
        "[General]\n[BuildingTypes]\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[AI]\n{ai}"
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &IniFile::from_str("[General]\n"),
    )
    .unwrap()
}

#[test]
fn the_ai_base_building_keys_keep_their_defaults_without_a_phobos_entry() {
    let rules = rules("");

    assert!(rules.general.ai_auto_deploy_mcv);
    assert!(rules.general.ai_set_base_center);
    assert!(!rules.general.ai_bias_spawn_cell);
    assert!(!rules.general.ai_forbid_con_yard);
    assert!(!rules.general.ai_node_walls_only);
    assert!(!rules.general.ai_clean_wall_node);
    assert!(!rules.phobos());
}

#[test]
fn every_ai_base_building_key_is_a_phobos_input() {
    let rules = rules(
        "AIAutoDeployMCV=no\nAISetBaseCenter=no\nAIBiasSpawnCell=yes\n\
         AIForbidConYard=yes\nAINodeWallsOnly=yes\nAICleanWallNode=yes\n",
    );

    assert!(!rules.general.ai_auto_deploy_mcv);
    assert!(!rules.general.ai_set_base_center);
    assert!(rules.general.ai_bias_spawn_cell);
    assert!(rules.general.ai_forbid_con_yard);
    assert!(rules.general.ai_node_walls_only);
    assert!(rules.general.ai_clean_wall_node);
    // A key's presence is the Phobos input, so `[General] Phobos=` defaults on.
    assert!(rules.phobos());
}
