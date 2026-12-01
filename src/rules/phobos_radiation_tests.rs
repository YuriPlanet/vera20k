//! Phobos custom radiation type reads and effective resolution.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn catalog(ini: &str) -> RadiationTypeCatalog {
    let mut catalog = RadiationTypeCatalog::with_default();
    catalog.apply_pass(&IniFile::from_str(ini));
    catalog
}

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

/// The projected catalog of a rules value, for tests that hold one.
fn rules_radiation_types(rules: &RuleSet) -> RadiationTypeCatalog {
    rules.radiation.radiation_types.clone()
}

/// The demo mod shape: retail-style `[Radiation]` globals, an appended
/// `[RadiationTypes]` list, two custom entries and a weapon that binds one.
const DEMO_MOD: &str = "[Radiation]\n\
RadDurationMultiple=1\t\t; frames per level\n\
RadApplicationDelay=16\n\
RadLevelMax=500\n\
RadLevelDelay=90\n\
RadLevelFactor=.2\n\
RadLightFactor=.1\n\
RadTintFactor=1.0\n\
RadColor=0,255,0\n\
RadSiteWarhead=RadSite\n\
\n\
[RadEruptionWeapon]\n\
Damage=1\t\t; comment\n\
ROF=60\n\
Range=4\n\
AreaFire=yes\n\
Warhead=RadEruptionWarhead\n\
RadLevel=500\n\
\n\
; Fire by Prism Cannon\n\
RadType=PurpleRad\n\
\n\
[InfantryTypes]\n\
0=DESO\n\
\n\
[DESO]\n\
Strength=150\n\
Secondary=RadEruptionWeapon\n\
Deployer=yes\n\
\n\
[RadiationTypes]\n\
0=GreenRad\n\
1=PurpleRad\n\
\n\
[GreenRad]\n\
RadDurationMultiple=2\n\
RadLevelMax=250\n\
RadLevelFactor=0.5\n\
RadLightFactor=0.2\n\
RadColor=0,255,0\n\
\n\
[PurpleRad]\n\
RadDurationMultiple=3\n\
RadLevelMax=400\n\
RadLevelFactor=0.1\n\
RadLightFactor=0.3\n\
RadTintFactor=1.5\n\
RadColor=128,0,255\n";
