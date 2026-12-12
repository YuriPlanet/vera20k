//! Phobos `SecondaryFireSequenceLandOnly` resolution: the `[General]` default,
//! the ART image key, and the Phobos switch.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn rules_in(global: &str, test_art: &str, veh_art: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[General]\n{global}[InfantryTypes]\n0=TEST\n[VehicleTypes]\n0=VEH\n\
         [TEST]\nStrength=100\n[VEH]\nStrength=100\n"
    ));
    let art = IniFile::from_str(&format!("[TEST]\n{test_art}[VEH]\n{veh_art}"));
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("rules with art read");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn rules(global: &str, art: &str) -> RuleSet {
    rules_in(global, art, "")
}

/// Phobos's own default is true, so a game that turns Phobos on without either
/// key already sends a swimmer's secondary fire to `WetAttack`. Retail rules —
/// the switch off — keep Yuri's Revenge's land sequence. The image key overrides
/// the global, and `[General] Phobos=no` takes the feature back out.
#[test]
fn land_only_resolves_the_general_default_under_the_switch() {
    for (global, art, expected) in [
        ("", "", false),
        ("Phobos=yes\n", "", true),
        ("Phobos=yes\nSecondaryFireSequenceLandOnly=yes\n", "", true),
        ("Phobos=yes\nSecondaryFireSequenceLandOnly=no\n", "", false),
        ("SecondaryFireSequenceLandOnly=yes\n", "", true),
        ("Phobos=yes\n", "SecondaryFireSequenceLandOnly=no\n", false),
        ("Phobos=yes\n", "SecondaryFireSequenceLandOnly=yes\n", true),
        (
            "SecondaryFireSequenceLandOnly=yes\n",
            "SecondaryFireSequenceLandOnly=no\n",
            false,
        ),
        (
            "SecondaryFireSequenceLandOnly=no\n",
            "SecondaryFireSequenceLandOnly=yes\n",
            true,
        ),
        (
            "Phobos=no\nSecondaryFireSequenceLandOnly=yes\n",
            "SecondaryFireSequenceLandOnly=yes\n",
            false,
        ),
    ] {
        let rules = rules(global, art);
        let ty = rules.object("TEST").expect("TEST type");
        assert_eq!(
            rules.secondary_fire_sequence_land_only_for(ty),
            expected,
            "global {global:?} image {art:?}"
        );
    }
}

#[test]
fn the_image_key_reads_and_keeps_its_value_across_a_pass_without_it() {
    let keyed = rules("", "SecondaryFireSequenceLandOnly=no\n");
    let ty = keyed.object("TEST").expect("TEST type");
    assert_eq!(ty.secondary_fire_sequence_land_only(), Some(false));
    assert!(keyed.phobos(), "the image key is a Phobos input");

    let absent = rules("", "");
    assert_eq!(
        absent
            .object("TEST")
            .unwrap()
            .secondary_fire_sequence_land_only(),
        None,
        "an absent image key defers to [General]"
    );
}

#[test]
fn non_infantry_types_ignore_the_image_key() {
    let vehicle = rules_in("", "", "SecondaryFireSequenceLandOnly=no\n");
    assert!(
        !vehicle.phobos(),
        "a vehicle ART section is never read for it"
    );
    assert!(!vehicle.secondary_fire_sequence_land_only_for(vehicle.object("VEH").unwrap()));

    let global = rules("Phobos=yes\nSecondaryFireSequenceLandOnly=yes\n", "");
    assert!(global.phobos());
    assert!(
        !global.secondary_fire_sequence_land_only_for(global.object("VEH").unwrap()),
        "the key must not answer for a non-infantry type"
    );
}
