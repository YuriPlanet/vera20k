//! Phobos `NoAlphaImageOnBuildup` and building `DeployFireDelay` resolution:
//! `[AudioVisual]` then the BuildingType key, through the production readers.

use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;

fn rules(global: &str, techno: &str, section: &str) -> RuleSet {
    let ini = format!(
        "[General]\nRadarCombatFlashTime=21\n[AudioVisual]\n{global}[{section}]\n0=TEST\n\
         [TEST]\nStrength=100\nPrimary=Gun\nDeployFire=yes\n{techno}\
         [Gun]\nDamage=10\nROF=20\nRange=6\nProjectile=Shell\nWarhead=AP\n\
         [Shell]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    );
    let processed = RulesLayerStack::new(IniFile::from_str(&ini))
        .process()
        .expect("rules processed");
    RuleSet::from_processed_rules(&processed).expect("rules read")
}

/// Retail leaves both keys unset: the global is off and the delay is the
/// native `RandomRanged(0, 2) + 14` arm. The global and the BuildingType key
/// each turn the visual filter on, and the type wins.
#[test]
fn no_alpha_image_on_buildup_resolves_the_building_key_then_the_general() {
    for (global, techno, expected) in [
        ("", "", false),
        ("NoAlphaImageOnBuildup=no\n", "", false),
        ("NoAlphaImageOnBuildup=yes\n", "", true),
        ("", "NoAlphaImageOnBuildup=yes\n", true),
        (
            "NoAlphaImageOnBuildup=no\n",
            "NoAlphaImageOnBuildup=yes\n",
            true,
        ),
        (
            "NoAlphaImageOnBuildup=yes\n",
            "NoAlphaImageOnBuildup=no\n",
            false,
        ),
    ] {
        let rules = rules(global, techno, "BuildingTypes");
        let ty = rules.object("TEST").expect("TEST type");
        assert_eq!(
            ty.no_alpha_image_on_buildup()
                .unwrap_or(rules.general.no_alpha_image_on_buildup),
            expected,
            "global {global:?} techno {techno:?}"
        );
    }
}

#[test]
fn no_alpha_image_on_buildup_keys_open_the_phobos_switch() {
    let global = rules("NoAlphaImageOnBuildup=yes\n", "", "BuildingTypes");
    assert!(global.phobos(), "the global key is a Phobos input");
    let per_type = rules("", "NoAlphaImageOnBuildup=yes\n", "BuildingTypes");
    assert!(per_type.phobos(), "the BuildingType key is a Phobos input");
    let off = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n[AudioVisual]\nNoAlphaImageOnBuildup=yes\n\
         [BuildingTypes]\n0=TEST\n[TEST]\nStrength=100\n",
    ))
    .unwrap();
    assert!(!off.phobos(), "[General] Phobos=no still wins");
}

#[test]
fn building_deploy_fire_delay_is_building_only_and_phobos_gated() {
    for (techno, expected) in [
        ("", None),
        ("DeployFireDelay=0\n", Some(0)),
        ("DeployFireDelay=3\n", Some(3)),
    ] {
        let rules = rules("", techno, "BuildingTypes");
        assert_eq!(
            rules.object("TEST").unwrap().deploy_fire_delay(),
            expected,
            "BuildingType {techno:?}"
        );
    }
    let off = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nPhobos=no\n[BuildingTypes]\n0=TEST\n\
         [TEST]\nStrength=100\nDeployFireDelay=3\n",
    ))
    .unwrap();
    assert!(!off.phobos(), "[General] Phobos=no still wins");
    let unit = rules("", "DeployFireDelay=3\n", "VehicleTypes");
    assert_eq!(
        unit.object("TEST").unwrap().deploy_fire_delay(),
        None,
        "DeployFireDelay is a BuildingTypeExt key"
    );
    assert!(
        !unit.phobos(),
        "a unit section must not read DeployFireDelay or open Phobos"
    );
}

#[test]
fn non_building_types_ignore_no_alpha_image_on_buildup_and_do_not_open_phobos() {
    let vehicle_key = rules("", "NoAlphaImageOnBuildup=yes\n", "VehicleTypes");
    assert!(
        !vehicle_key.phobos(),
        "a non-building section must not read NoAlphaImageOnBuildup or open Phobos"
    );
    assert_eq!(
        vehicle_key
            .object("TEST")
            .unwrap()
            .no_alpha_image_on_buildup(),
        None
    );
}
