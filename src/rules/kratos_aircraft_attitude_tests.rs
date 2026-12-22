//! Kratos `AircraftAttitude.*` rule reader tests.

use super::kratos_aircraft_attitude::{KratosAircraftAttitudeData, KratosAircraftAttitudeGlobals};
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;

fn aircraft_rules(audio_visual: &str, hornet_extra: &str) -> RuleSet {
    let ini = IniFile::from_str(&format!(
        "[AircraftTypes]\n0=HORNET\n[AudioVisual]\n{audio_visual}\n\
         [HORNET]\nStrength=75\nSpeed=12\n{hornet_extra}\n"
    ));
    RuleSet::from_ini(&ini).expect("AircraftAttitude fixture rules should parse")
}

#[test]
fn audio_visual_defaults_cascade_into_aircraft_sections_only() {
    let rules = aircraft_rules(
        "DisableAircraftAutoPitch=yes\nSpawnTakingOffDir=4\nSpawnLandingDir=10\n",
        "SpawnTakingOffDir=14\nDisableAircraftAutoPitch=no\n",
    );
    let hornet = rules.object("HORNET").expect("HORNET");
    let attitude = *hornet.kratos_aircraft_attitude();
    assert!(attitude.auto_pitch_enabled());
    assert_eq!(
        attitude.spawn_takeoff_dir, 14,
        "the type section overrides the global takeoff direction"
    );
    assert_eq!(
        attitude.spawn_land_dir, 14,
        "an omitted SpawnLandingDir defaults to the resolved SpawnTakingOffDir"
    );

    let globals = KratosAircraftAttitudeGlobals::from_ini(&IniFile::from_str(
        "[AudioVisual]\nSpawnTakingOffDir=4\n",
    ));
    let section_ini = IniFile::from_str("[YARD]\nSpawnTakingOffDir=9\n");
    assert_eq!(
        globals.read_type(
            section_ini.section("YARD").unwrap(),
            ObjectCategory::Building
        ),
        KratosAircraftAttitudeData::default(),
        "non-aircraft sections never read AircraftAttitude keys"
    );
}

#[test]
fn landing_dir_defaults_to_the_updated_takeoff_dir_and_directions_clamp() {
    let rules = aircraft_rules("SpawnTakingOffDir=6\n", "");
    let hornet = rules.object("HORNET").expect("HORNET");
    assert_eq!(hornet.kratos_aircraft_attitude().spawn_land_dir, 6);

    let clamped = IniFile::from_str(
        "[AudioVisual]\nSpawnTakingOffDir=-3\nSpawnLandingDir=99\n\
         [PLANE]\nSpawnLandingDir=-9\n",
    );
    let globals = KratosAircraftAttitudeGlobals::from_ini(&clamped);
    assert_eq!(
        globals.global(),
        &KratosAircraftAttitudeData {
            disable_auto_pitch: false,
            spawn_takeoff_dir: 0,
            spawn_land_dir: 15,
        }
    );
    let plane = globals.read_type(clamped.section("PLANE").unwrap(), ObjectCategory::Aircraft);
    assert_eq!(plane.spawn_takeoff_dir, 0);
    assert_eq!(plane.spawn_land_dir, 0);
}
