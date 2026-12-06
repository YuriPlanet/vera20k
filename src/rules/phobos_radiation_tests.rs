//! Phobos custom radiation type reads and effective resolution.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

#[test]
fn the_catalog_survives_a_processed_rules_round_trip() {
    use crate::rules::native_processing::RulesLayerStack;
    let layers = RulesLayerStack::new(IniFile::from_str(
        "[RadiationTypes]\n0=ToxicField\n[ToxicField]\nRadLevelFactor=1.0\n",
    ))
    .process()
    .expect("process");
    let bytes = crate::util::save_codec::serialize(&layers).expect("serialize");
    let restored: crate::rules::native_processing::ProcessedRulesLayers =
        crate::util::save_codec::deserialize(&bytes).expect("deserialize");
    let rules = RuleSet::from_processed_rules(&restored).expect("project");
    assert_eq!(
        effective_radiation(&rules, Some("ToxicField")).level_factor,
        1.0,
        "the retained catalog crosses the save boundary"
    );
}
