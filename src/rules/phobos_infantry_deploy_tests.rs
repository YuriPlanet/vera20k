//! Phobos `InfantryAutoDeploy` resolution: `[General]` then the InfantryType
//! key, through the production readers.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn rules(global: &str, techno: &str, section: &str) -> RuleSet {
    let ini = format!(
        "[General]\n{global}[{section}]\n0=TEST\n[TEST]\nStrength=100\n{techno}"
    );
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

/// Retail YR leaves both keys unset, which keeps the deploy arm dead; the
/// global and the TechnoType key each turn it on, and the type wins.
#[test]
fn auto_deploy_resolves_the_techno_key_then_the_general_default() {
    for (global, techno, expected) in [
        ("", "", false),
        ("InfantryAutoDeploy=no\n", "", false),
        ("InfantryAutoDeploy=yes\n", "", true),
        ("", "InfantryAutoDeploy=yes\n", true),
        ("InfantryAutoDeploy=no\n", "InfantryAutoDeploy=yes\n", true),
        ("InfantryAutoDeploy=yes\n", "InfantryAutoDeploy=no\n", false),
        ("Phobos=no\nInfantryAutoDeploy=yes\n", "", false),
        ("Phobos=no\n", "InfantryAutoDeploy=yes\n", false),
        ("Phobos=yes\n", "", false),
    ] {
        let rules = rules(global, techno, "InfantryTypes");
        let ty = rules.object("TEST").expect("TEST type");
        assert_eq!(
            rules.infantry_auto_deploy_for(ty),
            expected,
            "global {global:?} techno {techno:?}"
        );
    }
}

#[test]
fn auto_deploy_keys_open_the_phobos_switch() {
    let global = rules("InfantryAutoDeploy=yes\n", "", "InfantryTypes");
    assert!(global.phobos(), "the global key is a Phobos input");
    let per_type = rules("", "InfantryAutoDeploy=yes\n", "InfantryTypes");
    assert!(per_type.phobos(), "the InfantryType key is a Phobos input");
    let off = rules("Phobos=no\nInfantryAutoDeploy=yes\n", "", "InfantryTypes");
    assert!(!off.phobos(), "[General] Phobos=no still wins");
    assert!(!off.infantry_auto_deploy_for(off.object("TEST").unwrap()));
}

#[test]
fn non_infantry_types_ignore_infantry_auto_deploy_and_do_not_open_phobos() {
    let vehicle_key = rules("", "InfantryAutoDeploy=yes\n", "VehicleTypes");
    assert!(
        !vehicle_key.phobos(),
        "a non-infantry section must not read InfantryAutoDeploy or open Phobos"
    );
    assert!(!vehicle_key.infantry_auto_deploy_for(vehicle_key.object("TEST").unwrap()));

    let vehicle_under_global = rules("InfantryAutoDeploy=yes\n", "", "VehicleTypes");
    assert!(vehicle_under_global.phobos());
    assert!(
        !vehicle_under_global.infantry_auto_deploy_for(vehicle_under_global.object("TEST").unwrap()),
        "[General] InfantryAutoDeploy=yes must not apply to non-infantry types"
    );
}
