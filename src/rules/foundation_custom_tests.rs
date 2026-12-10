//! Synthetic production rules, compared with the two executed Ares controls.

use super::Foundation;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;
use serde_json::Value;

pub fn native_rows() -> Vec<Value> {
    let packet: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/rules_oracle/ares_foundation.json",
    ))
    .unwrap();
    packet["controls"].as_array().unwrap().clone()
}

fn base_ini() -> IniFile {
    IniFile::from_str(
        "[Clear]\nBuildable=yes\n[Countries]\n0=Americans\n[Americans]\nSide=GDI\n\
        [BuildingTypes]\n0=CUSTOM_TEST\n[CUSTOM_TEST]\nImage=CUSTOM_ART\n\
        Owner=Americans\nStrength=500\nTechLevel=1\nFoundation=4x4\n",
    )
}

pub fn fixed_art(row: &Value) -> IniFile {
    let mut text = String::from("[CUSTOM_ART]\nHeight=3\n");
    for (key, value) in row["authored"].as_object().unwrap() {
        text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
    }
    IniFile::from_str(&text)
}

pub fn rules(row: &Value) -> RuleSet {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let art = fixed_art(row);
    let processed = RulesLayerStack::new(base_ini())
        .process_with_fixed_art(&art)
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules
}

#[cfg(tests_rules_a_n)]
#[test]
fn fixed_art_custom_geometry_affects_configuration_hash_and_rejects_unsupported_sizes() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let row = native_rows().remove(0);
    let original = rules(&row);
    let mut changed = row.clone();
    changed["authored"]["FoundationOutline.0"] = Value::String("9,9".to_owned());
    let alternate = rules(&changed);
    assert_eq!(original.source_ini_hash(), alternate.source_ini_hash());
    assert_ne!(
        original.simulation_config_hash(),
        alternate.simulation_config_hash()
    );
    let art =
        IniFile::from_str("[CUSTOM_ART]\nFoundation=Custom\nFoundation.X=65536\nFoundation.Y=1\n");
    let processed = RulesLayerStack::new(base_ini())
        .process_with_fixed_art(&art)
        .unwrap();
    assert!(matches!(
        RuleSet::from_processed_rules(&processed),
        Err(crate::rules::error::RulesError::InvalidFoundation { type_id }) if type_id == "CUSTOM_TEST"
    ));
    assert_eq!(
        Foundation::from("Custom").dimensions(),
        (1, 1),
        "the stock token reader cannot construct an extension without its ART suffix"
    );
}
