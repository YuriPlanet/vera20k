//! Phobos `AircraftTypeExt::SpawnDistanceFromTarget` and `SpawnHeight` through
//! the production rules reader: both are Aircraft-only, nullable, and the key
//! itself is what switches Phobos on.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn aircraft(global: &str, techno: &str) -> RuleSet {
    let ini = format!("[General]\n{global}[AircraftTypes]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

fn vehicle(global: &str, techno: &str) -> RuleSet {
    let ini = format!("[General]\n{global}[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

fn infantry(global: &str, techno: &str) -> RuleSet {
    let ini = format!("[General]\n{global}[InfantryTypes]\n0=TEST\n[TEST]\nStrength=100\n{techno}");
    RuleSet::from_ini(&IniFile::from_str(&ini)).expect("rules read")
}

#[test]
fn aircraft_keys_are_read_as_cells_and_leptons() {
    let rules = aircraft("", "SpawnDistanceFromTarget=5.9\nSpawnHeight=1234\n");
    assert!(rules.phobos(), "the key is a Phobos input");
    let ty = rules.object("TEST").expect("TEST type");
    assert_eq!(
        ty.spawn_distance_from_target,
        Some(1510),
        "5.9 cells truncate to 1510 leptons"
    );
    assert_eq!(ty.spawn_height, Some(1234));

    let cleared = aircraft("", "SpawnDistanceFromTarget=none\nSpawnHeight=<default>\n");
    let ty = cleared.object("TEST").expect("TEST type");
    assert_eq!(ty.spawn_distance_from_target, None);
    assert_eq!(ty.spawn_height, None);
}

#[test]
fn only_aircraft_sections_are_readers() {
    let vehicle = vehicle("", "SpawnDistanceFromTarget=5\nSpawnHeight=600\n");
    let ty = vehicle.object("TEST").expect("TEST type");
    assert_eq!(ty.spawn_distance_from_target, None);
    assert_eq!(ty.spawn_height, None);
    assert!(!vehicle.phobos(), "a Vehicle section is not a reader");

    let infantry = infantry("", "SpawnDistanceFromTarget=5\nSpawnHeight=600\n");
    let ty = infantry.object("TEST").expect("TEST type");
    assert_eq!(ty.spawn_distance_from_target, None);
    assert_eq!(ty.spawn_height, None);
    assert!(!infantry.phobos(), "an Infantry section is not a reader");

    let off = aircraft("Phobos=no\n", "SpawnDistanceFromTarget=5\n");
    assert!(!off.phobos());
}

#[test]
fn the_digest_covers_aircraft_spawn_overrides() {
    let base = aircraft("Phobos=yes\n", "");
    let mut distance = base.clone();
    distance.object_list[0].spawn_distance_from_target = Some(512);
    assert_ne!(
        base.simulation_config_hash(),
        distance.simulation_config_hash(),
        "a distance changes the digest while Phobos plays"
    );

    let mut height = base.clone();
    height.object_list[0].spawn_height = Some(1200);
    assert_ne!(
        base.simulation_config_hash(),
        height.simulation_config_hash(),
        "a height changes the digest while Phobos plays"
    );

    let mut off = distance.clone();
    off.set_phobos_for_test(false);
    let mut off_without = off.clone();
    off_without.object_list[0].spawn_distance_from_target = None;
    assert_eq!(
        off.simulation_config_hash(),
        off_without.simulation_config_hash(),
        "the override is ignored while Phobos is off"
    );
}
