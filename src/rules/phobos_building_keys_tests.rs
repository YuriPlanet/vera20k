//! Phobos building keys: `[General] BuildingWaypoints`, a BuildingType's
//! `Cloning.Powered` and the ART `IsAnimDelayedBurst` switch.
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn parsed_rules(global: &str, building: &str, art: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[General]\n{global}[BuildingTypes]\n0=TEST\n\
         [TEST]\nStrength=100\nFoundation=1x1\n{building}"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(""))
        .expect("rules with the building read");
    rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(art)));
    rules
}

fn building(rules: &RuleSet) -> &crate::rules::object_type::ObjectType {
    rules.object("TEST").expect("TEST building")
}

#[test]
fn building_waypoints_default_to_off_and_global_yes_opens_the_type() {
    let rules = parsed_rules("", "", "");
    let object = building(&rules);
    assert!(!rules.general.building_waypoints);
    assert!(!object.can_use_waypoint(false, rules.general.building_waypoints));
    assert!(!rules.phobos(), "no Phobos key was read");

    let rules = parsed_rules("BuildingWaypoints=yes\n", "", "");
    let object = building(&rules);
    assert!(rules.general.building_waypoints);
    assert!(object.can_use_waypoint(false, rules.general.building_waypoints));
    assert!(rules.phobos(), "BuildingWaypoints is a Phobos input");
}

#[test]
fn cloning_powered_defaults_true_and_a_building_type_can_turn_it_off() {
    let rules = parsed_rules("", "", "");
    assert!(building(&rules).cloning_powered);

    let rules = parsed_rules("", "Cloning=yes\nCloning.Powered=no\n", "");
    let object = building(&rules);
    assert!(object.cloning);
    assert!(!object.cloning_powered);
    assert!(rules.phobos(), "Cloning.Powered is a Phobos input");
}

#[test]
fn anim_delayed_burst_defaults_true_and_art_can_turn_it_off() {
    let default_art = "[TESTART]\nIsAnimDelayedFire=yes\nDelayedFireDelay=2\n";
    let rules = parsed_rules("", "Image=TESTART\n", default_art);
    let object = building(&rules);
    let art = rules
        .art()
        .resolve_metadata_entry(&object.id, &object.image)
        .expect("TESTART");
    assert!(art.is_anim_delayed_burst, "absent means the stock charge");

    let instant_art = "[TESTART]\nIsAnimDelayedFire=yes\nDelayedFireDelay=2\n\
         IsAnimDelayedBurst=no\n";
    let rules = parsed_rules("", "Image=TESTART\n", instant_art);
    let object = building(&rules);
    let art = rules
        .art()
        .resolve_metadata_entry(&object.id, &object.image)
        .expect("TESTART");
    assert!(!art.is_anim_delayed_burst);
}

fn loaded_rules(global: &str, building: &str, art: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[General]\n{global}[BuildingTypes]\n0=TEST\n\
         [TEST]\nStrength=100\nFoundation=1x1\n{building}"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &ini,
        &IniFile::from_str(art),
        &[],
    )
    .expect("production rules loader");
    rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(art)));
    rules
}

#[test]
fn art_burst_key_alone_is_a_phobos_input_in_the_loaded_rules() {
    let art = "[TESTART]\nIsAnimDelayedFire=yes\nDelayedFireDelay=2\nIsAnimDelayedBurst=no\n";
    let rules = loaded_rules("", "Image=TESTART\n", art);
    assert!(
        rules.phobos(),
        "the ART key alone must turn the Phobos switch on"
    );
    let object = rules.object("TEST").expect("TEST building");
    assert!(
        !rules
            .art()
            .resolve_metadata_entry(&object.id, &object.image)
            .expect("TESTART")
            .is_anim_delayed_burst
    );
}

#[test]
fn art_burst_switch_is_gated_by_the_phobos_master_switch() {
    let default_art = "[TESTART]\nIsAnimDelayedFire=yes\nIsAnimDelayedBurst=yes\n";
    let instant_art = "[TESTART]\nIsAnimDelayedFire=yes\nIsAnimDelayedBurst=no\n";
    let default = loaded_rules("", "Image=TESTART\n", default_art);
    let instant = loaded_rules("", "Image=TESTART\n", instant_art);
    assert!(default.phobos(), "the ART key alone turns Phobos on");
    assert!(instant.phobos(), "the ART key alone turns Phobos on");
    assert_ne!(
        default.simulation_config_hash(),
        instant.simulation_config_hash(),
        "the ART answer is a simulation identity input while Phobos is on"
    );

    let off_default = loaded_rules("Phobos=no\n", "Image=TESTART\n", default_art);
    let off_instant = loaded_rules("Phobos=no\n", "Image=TESTART\n", instant_art);
    assert!(!off_default.phobos(), "[General] Phobos=no wins");
    assert!(!off_instant.phobos(), "[General] Phobos=no wins");
    assert_eq!(
        off_default.simulation_config_hash(),
        off_instant.simulation_config_hash(),
        "with Phobos off the retained ART answer changes no simulation behavior"
    );
}
