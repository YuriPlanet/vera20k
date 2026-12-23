//! Phobos `ExtendedAircraftMissions`: the global switches, the per-AircraftType
//! nullables and their fallbacks.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn rules(global: &str, aircraft: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[General]\n{global}[AircraftTypes]\n0=TEST\n\
         [TEST]\nStrength=100\n{aircraft}"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(""))
        .expect("rules with the aircraft read");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str(""),
    ));
    rules
}

fn aircraft(rules: &RuleSet) -> &crate::rules::object_type::ObjectType {
    rules.object("TEST").expect("TEST aircraft")
}

#[test]
fn the_global_switch_and_unland_damage_default_off_and_to_minus_one() {
    let rules = rules("", "");
    let object = aircraft(&rules);
    assert!(!object.extended_aircraft_missions(rules.general.extended_aircraft_missions));
    assert!(!object.can_use_waypoint(false, false));
    assert_eq!(object.extended_aircraft_unland_damage(-1), -1);
    assert!(!rules.phobos(), "no Phobos key was read");
}

#[test]
fn a_type_override_turns_the_family_on_and_defaults_the_subkeys_to_it() {
    let rules = rules("", "ExtendedAircraftMissions=yes\n");
    let object = aircraft(&rules);
    let extended = object.extended_aircraft_missions(rules.general.extended_aircraft_missions);
    assert!(extended);
    assert!(object.extended_aircraft_smooth_moving(extended));
    assert!(object.extended_aircraft_early_descend(extended));
    assert!(object.extended_aircraft_rear_approach(extended));
    assert!(object.extended_aircraft_fast_scramble(extended));
    assert!(object.can_use_waypoint(extended, rules.general.building_waypoints));
    assert!(rules.phobos(), "the type key is a Phobos input");
}

#[test]
fn a_type_no_overrides_a_global_yes_and_leaves_the_subkeys_off() {
    let rules = rules(
        "ExtendedAircraftMissions=yes\n",
        "ExtendedAircraftMissions=no\n",
    );
    let object = aircraft(&rules);
    let extended = object.extended_aircraft_missions(rules.general.extended_aircraft_missions);
    assert!(!extended);
    assert!(!object.extended_aircraft_smooth_moving(extended));
    assert!(!object.extended_aircraft_early_descend(extended));
    assert!(!object.extended_aircraft_rear_approach(extended));
    assert!(!object.extended_aircraft_fast_scramble(extended));
    assert!(!object.can_use_waypoint(extended, false));
}

#[test]
fn each_subkey_overrides_the_effective_type_value() {
    let rules = rules(
        "ExtendedAircraftMissions=yes\n\
         ExtendedAircraftMissions.UnlandDamage=8\n",
        "ExtendedAircraftMissions=yes\n\
         ExtendedAircraftMissions.SmoothMoving=no\n\
         ExtendedAircraftMissions.EarlyDescend=no\n\
         ExtendedAircraftMissions.RearApproach=no\n\
         ExtendedAircraftMissions.FastScramble=no\n\
         ExtendedAircraftMissions.UnlandDamage=3\n",
    );
    let object = aircraft(&rules);
    let extended = object.extended_aircraft_missions(rules.general.extended_aircraft_missions);
    assert!(extended);
    assert!(!object.extended_aircraft_smooth_moving(extended));
    assert!(!object.extended_aircraft_early_descend(extended));
    assert!(!object.extended_aircraft_rear_approach(extended));
    assert!(!object.extended_aircraft_fast_scramble(extended));
    assert_eq!(object.extended_aircraft_unland_damage(8), 3);
    assert_eq!(rules.general.extended_aircraft_missions_unland_damage, 8);
}

#[test]
fn unland_damage_inherits_the_global_value_when_the_type_has_none() {
    let rules = rules("ExtendedAircraftMissions.UnlandDamage=4\n", "");
    let object = aircraft(&rules);
    assert_eq!(object.extended_aircraft_unland_damage(4), 4);
}

#[test]
fn a_non_aircraft_type_ignores_the_keys() {
    let ini = IniFile::from_str(
        "[General]\nExtendedAircraftMissions=yes\n\
         [VehicleTypes]\n0=VEH\n[VEH]\nStrength=100\nExtendedAircraftMissions=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str(""))
        .expect("rules with the vehicle read");
    let object = rules.object("VEH").expect("VEH");
    assert!(!object.extended_aircraft_missions(true));
    // Waypoints are already allowed for vehicles; only the Phobos fields stay unset.
    assert!(object.can_use_waypoint(true, false));
    assert!(!object.extended_aircraft_smooth_moving(true));
}
