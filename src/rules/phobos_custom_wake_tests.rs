//! Phobos `Wake`, `Wake.Grapple`, `Wake.Sinking` and `MakesWake`:
//! `Ext/TechnoType/Body.cpp` plus the `[AudioVisual]` locomotor switches.
//! The tests read the production type projection, not a copied parser.
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;

fn wake_rules(general: &str, audio_visual: &str, type_body: &str) -> RuleSet {
    let text = format!(
        "[General]\nWake=STOCK\n{general}\n\
         [AudioVisual]\n{audio_visual}\n\
         [InfantryTypes]\n0=WAKE_TEST\n\
         [VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [WAKE_TEST]\nStrength=125\nArmor=none\nSpeed=4\n\
         Image=GI\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n\
         MovementZone=Infantry\n{type_body}\n"
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &IniFile::from_str("[GI]\n[WAKE_TEST]\n"),
    )
    .expect("wake rules")
}

#[test]
fn a_type_wake_replaces_the_general_animation_and_grapple_and_sinking_fall_back_to_it() {
    let rules = wake_rules("", "", "Wake=TYPE_WAKE");
    let object = rules.object("WAKE_TEST").expect("wake type");

    assert_eq!(object.wake_name(&rules), "TYPE_WAKE");
    assert_eq!(object.grapple_wake_name(&rules), "TYPE_WAKE");
    assert_eq!(object.sinking_wake_name(&rules), "TYPE_WAKE");
}

#[test]
fn the_type_grapple_and_sinking_layers_precede_the_general_layers() {
    let rules = wake_rules(
        "Wake.Grapple=GLOBAL_GRAPPLE\nWake.Sinking=GLOBAL_SINKING",
        "",
        "Wake=TYPE_WAKE\nWake.Grapple=TYPE_GRAPPLE\nWake.Sinking=TYPE_SINKING",
    );
    let object = rules.object("WAKE_TEST").expect("wake type");

    assert_eq!(object.wake_name(&rules), "TYPE_WAKE");
    assert_eq!(object.grapple_wake_name(&rules), "TYPE_GRAPPLE");
    assert_eq!(object.sinking_wake_name(&rules), "TYPE_SINKING");
}

#[test]
fn the_general_grapple_and_sinking_layers_precede_the_type_wake() {
    let rules = wake_rules(
        "Wake.Grapple=GLOBAL_GRAPPLE\nWake.Sinking=GLOBAL_SINKING",
        "",
        "Wake=TYPE_WAKE",
    );
    let object = rules.object("WAKE_TEST").expect("wake type");

    assert_eq!(object.wake_name(&rules), "TYPE_WAKE");
    assert_eq!(object.grapple_wake_name(&rules), "GLOBAL_GRAPPLE");
    assert_eq!(object.sinking_wake_name(&rules), "GLOBAL_SINKING");
}

#[test]
fn makes_wake_defaults_follow_the_active_locomotor_and_the_type_overrides_both() {
    let defaults = wake_rules("", "", "");
    let object = defaults.object("WAKE_TEST").expect("wake type");
    assert!(!object.makes_wake(LocomotorKind::Walk, &defaults));
    assert!(object.makes_wake(LocomotorKind::Hover, &defaults));
    assert!(object.makes_wake(LocomotorKind::Drive, &defaults));
    assert!(object.makes_wake(LocomotorKind::Ship, &defaults));

    let rules = wake_rules(
        "",
        "WalkLocomotorMakesWake=yes\nDriveLocomotorMakesWake=no\n\
         HoverLocomotorMakesWake=no\nShipLocomotorMakesWake=yes",
        "MakesWake=yes",
    );
    let object = rules.object("WAKE_TEST").expect("wake type");

    assert!(object.makes_wake(LocomotorKind::Walk, &rules));
    assert!(object.makes_wake(LocomotorKind::Drive, &rules));
    assert!(object.makes_wake(LocomotorKind::Hover, &rules));
    assert!(object.makes_wake(LocomotorKind::Ship, &rules));

    let switched_off = wake_rules(
        "",
        "WalkLocomotorMakesWake=yes\nHoverLocomotorMakesWake=no",
        "MakesWake=no",
    );
    let object = switched_off.object("WAKE_TEST").expect("wake type");
    assert!(!object.makes_wake(LocomotorKind::Walk, &switched_off));
    assert!(!object.makes_wake(LocomotorKind::Drive, &switched_off));
    assert!(!object.makes_wake(LocomotorKind::Hover, &switched_off));
    assert!(!object.makes_wake(LocomotorKind::Ship, &switched_off));

    let without_override = wake_rules("", "WalkLocomotorMakesWake=yes", "");
    let object = without_override.object("WAKE_TEST").expect("wake type");
    assert!(object.makes_wake(LocomotorKind::Walk, &without_override));
    assert!(object.makes_wake(LocomotorKind::Drive, &without_override));
    assert!(!object.makes_wake(LocomotorKind::Fly, &without_override));
}

#[test]
fn custom_wake_names_enter_the_anim_asset_roots() {
    let rules = wake_rules(
        "Wake.Grapple=GLOBAL_GRAPPLE\nWake.Sinking=GLOBAL_SINKING",
        "",
        "Wake=TYPE_WAKE\nWake.Grapple=TYPE_GRAPPLE\nWake.Sinking=TYPE_SINKING",
    );
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
    for name in [
        "GLOBAL_GRAPPLE",
        "GLOBAL_SINKING",
        "TYPE_WAKE",
        "TYPE_GRAPPLE",
        "TYPE_SINKING",
    ] {
        assert!(roots.iter().any(|root| root == name), "{name} missing");
    }

    let stock = wake_rules(
        "Phobos=no\nWake.Grapple=GLOBAL_GRAPPLE\nWake.Sinking=GLOBAL_SINKING",
        "",
        "Wake=TYPE_WAKE\nWake.Grapple=TYPE_GRAPPLE\nWake.Sinking=TYPE_SINKING",
    );
    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&stock);
    for name in [
        "GLOBAL_GRAPPLE",
        "GLOBAL_SINKING",
        "TYPE_WAKE",
        "TYPE_GRAPPLE",
        "TYPE_SINKING",
    ] {
        assert!(
            !roots.iter().any(|root| root == name),
            "{name} must stay unbound while Phobos is off"
        );
    }
}

#[test]
fn wake_inputs_enter_the_multiplayer_rules_digest() {
    let base = wake_rules("Phobos=yes", "", "");
    let same = wake_rules("Phobos=yes", "", "");
    assert_eq!(base.simulation_config_hash(), same.simulation_config_hash());

    let switched = wake_rules("Phobos=yes", "DriveLocomotorMakesWake=no", "");
    assert_ne!(
        base.simulation_config_hash(),
        switched.simulation_config_hash()
    );

    let overridden = wake_rules("Phobos=yes", "", "MakesWake=yes\nWake=TYPE_WAKE");
    assert_ne!(
        base.simulation_config_hash(),
        overridden.simulation_config_hash()
    );
}

#[test]
fn the_master_switch_keeps_stock_wakes_and_stock_wake_animation() {
    let rules = wake_rules(
        "Phobos=no\nWake.Grapple=GLOBAL_GRAPPLE\nWake.Sinking=GLOBAL_SINKING",
        "",
        "Wake=TYPE_WAKE\nWake.Grapple=TYPE_GRAPPLE\nWake.Sinking=TYPE_SINKING\nMakesWake=no",
    );
    let object = rules.object("WAKE_TEST").expect("wake type");

    assert!(!rules.phobos());
    assert_eq!(object.wake_name(&rules), "STOCK");
    assert_eq!(object.grapple_wake_name(&rules), "STOCK");
    assert_eq!(object.sinking_wake_name(&rules), "STOCK");
    assert!(object.makes_wake(LocomotorKind::Drive, &rules));
    assert!(!object.makes_wake(LocomotorKind::Walk, &rules));
}
