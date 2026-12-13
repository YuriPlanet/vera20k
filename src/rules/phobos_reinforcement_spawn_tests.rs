//! Phobos `AircraftTypeExt::SpawnDistanceFromTarget` and `SpawnHeight` through
//! the production rules reader: both are Aircraft-only, nullable, and the key
//! itself is what switches Phobos on.
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::object_type::AircraftEdgeMode;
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
fn edge_modes_are_aircraft_only_nullable_enums() {
    let rules = aircraft(
        "AircraftSpawnFromEdge=closest\nAircraftRetreatToEdge=random\n",
        "SpawnFromEdge=random\nRetreatToEdge=closest\n",
    );
    assert_eq!(
        rules.general.aircraft_spawn_from_edge,
        AircraftEdgeMode::Closest
    );
    assert_eq!(
        rules.general.aircraft_retreat_to_edge,
        AircraftEdgeMode::Random
    );
    let ty = rules.object("TEST").expect("TEST type");
    assert_eq!(ty.spawn_from_edge, Some(AircraftEdgeMode::Random));
    assert_eq!(ty.retreat_to_edge, Some(AircraftEdgeMode::Closest));
    assert_eq!(
        rules.aircraft_edge_mode("TEST", false),
        AircraftEdgeMode::Random,
        "the type overrides the global spawn edge"
    );
    assert_eq!(
        rules.aircraft_edge_mode("TEST", true),
        AircraftEdgeMode::Closest,
        "the type overrides the global retreat edge"
    );

    let cleared = aircraft("", "SpawnFromEdge=none\nRetreatToEdge=<default>\n");
    let ty = cleared.object("TEST").expect("TEST type");
    assert_eq!(ty.spawn_from_edge, None);
    assert_eq!(ty.retreat_to_edge, None);

    let invalid = aircraft(
        "AircraftSpawnFromEdge=bogus\nAircraftRetreatToEdge=closest\n",
        "SpawnFromEdge=bogus\n",
    );
    assert_eq!(
        invalid.general.aircraft_spawn_from_edge,
        AircraftEdgeMode::Owner,
        "an unknown global enum keeps owner"
    );
    assert_eq!(
        invalid.general.aircraft_retreat_to_edge,
        AircraftEdgeMode::Closest
    );
    assert_eq!(
        invalid.aircraft_edge_mode("TEST", false),
        AircraftEdgeMode::Owner,
        "a rejected type value falls back to the global"
    );

    let vehicle = vehicle("", "SpawnFromEdge=random\nRetreatToEdge=random\n");
    let ty = vehicle.object("TEST").expect("TEST type");
    assert_eq!(ty.spawn_from_edge, None);
    assert_eq!(ty.retreat_to_edge, None);
    assert!(!vehicle.phobos(), "a Vehicle section is not an edge reader");
}

#[test]
fn global_edge_values_keep_the_valueable_read_semantics_across_layers() {
    for token in ["none", "<none>", "<default>", "bogus"] {
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[General]\nAircraftSpawnFromEdge=closest\nAircraftRetreatToEdge=random\n",
        ));
        layers.push(
            RulesLayerKind::LangRule,
            IniFile::from_str(&format!(
                "[General]\nAircraftSpawnFromEdge={token}\nAircraftRetreatToEdge={token}\n"
            )),
        );
        let rules = RuleSet::from_rules_layers(&layers).expect("layered rules");
        assert_eq!(
            rules.general.aircraft_spawn_from_edge,
            AircraftEdgeMode::Closest,
            "{token} must keep the earlier global spawn edge"
        );
        assert_eq!(
            rules.general.aircraft_retreat_to_edge,
            AircraftEdgeMode::Random,
            "{token} must keep the earlier global retreat edge"
        );
    }

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[General]\nAircraftSpawnFromEdge=closest\nAircraftRetreatToEdge=random\n",
    ));
    layers.push(
        RulesLayerKind::LangRule,
        IniFile::from_str(
            "[General]\nAircraftSpawnFromEdge=owner\nAircraftRetreatToEdge=closest\n",
        ),
    );
    let rules = RuleSet::from_rules_layers(&layers).expect("layered rules");
    assert_eq!(
        rules.general.aircraft_spawn_from_edge,
        AircraftEdgeMode::Owner,
        "a valid later global value replaces the earlier one"
    );
    assert_eq!(
        rules.general.aircraft_retreat_to_edge,
        AircraftEdgeMode::Closest
    );
}

#[test]
fn edge_modes_are_ignored_while_phobos_is_off() {
    let rules = aircraft(
        "Phobos=no\n",
        "SpawnFromEdge=closest\nRetreatToEdge=closest\n",
    );
    assert!(!rules.phobos());
    assert_eq!(
        rules.aircraft_edge_mode("TEST", false),
        AircraftEdgeMode::Owner
    );
    assert_eq!(
        rules.aircraft_edge_mode("TEST", true),
        AircraftEdgeMode::Owner
    );
}

#[test]
fn the_digest_covers_aircraft_edge_overrides() {
    let base = aircraft("Phobos=yes\n", "");
    let mut spawn = base.clone();
    spawn.object_list[0].spawn_from_edge = Some(AircraftEdgeMode::Closest);
    assert_ne!(
        base.simulation_config_hash(),
        spawn.simulation_config_hash(),
        "a per-type spawn edge changes the digest while Phobos plays"
    );

    let mut retreat = base.clone();
    retreat.object_list[0].retreat_to_edge = Some(AircraftEdgeMode::Random);
    assert_ne!(
        base.simulation_config_hash(),
        retreat.simulation_config_hash(),
        "a per-type retreat edge changes the digest while Phobos plays"
    );

    let mut global = base.clone();
    global.general.aircraft_spawn_from_edge = AircraftEdgeMode::Closest;
    assert_ne!(
        base.simulation_config_hash(),
        global.simulation_config_hash(),
        "a global edge changes the digest while Phobos plays"
    );

    let mut off = spawn.clone();
    off.set_phobos_for_test(false);
    let mut off_without = off.clone();
    off_without.object_list[0].spawn_from_edge = None;
    assert_eq!(
        off.simulation_config_hash(),
        off_without.simulation_config_hash(),
        "the edge override is ignored while Phobos is off"
    );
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
