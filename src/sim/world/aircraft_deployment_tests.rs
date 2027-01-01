//! Retained aircraft deployment history through production construction/reveal.
use super::{PlacementEvidence, Simulation};
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::sim_state_access::retain_process_state_for_load;

fn rules(selectable: bool, landable: bool, weapon: &str, elite: &str) -> RuleSet {
    rules_with(selectable, landable, weapon, elite, "", "")
}

fn rules_with(
    selectable: bool,
    landable: bool,
    weapon: &str,
    elite: &str,
    general: &str,
    aircraft_extra: &str,
) -> RuleSet {
    let yes = |value| if value { "yes" } else { "no" };
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\n{general}[AircraftTypes]\n0=PLANE\n[InfantryTypes]\n[VehicleTypes]\n[BuildingTypes]\n\
         [PLANE]\nStrength=100\nSpeed=10\nSelectable={}\nLandable={}\nPrimary={}\nElitePrimary={}\n\
         {aircraft_extra}Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         [gun]\nDamage=1\n[camera]\nDamage=1\nCamera=yes\n",
        yes(selectable),
        yes(landable),
        if weapon == "none" { "" } else { weapon },
        if elite == "none" { "" } else { elite },
    )))
    .unwrap()
}

fn revealed_mission_only(rules: &RuleSet) -> bool {
    let mut sim = Simulation::new();
    let id = sim
        .construct_object_limbo_at_height(
            "PLANE",
            "Americans",
            10,
            10,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert!(!sim.substrate.entities.mission_only(id).get());
    assert!(
        sim.reveal_constructed_object_at_height(
            id,
            10,
            10,
            0,
            0,
            PlacementEvidence::MarkSucceeded,
            rules,
            &mut crate::sim::world::FrameEffects::default()
        )
        .is_some()
    );
    sim.substrate.entities.mission_only(id).get()
}

#[test]
fn phobos_is_a_loaner_replaces_the_stock_unlimbo_flag() {
    // Phobos AircraftClass_UnLimbo_CargoPlane @ 0x4143A8 writes +0x3D4 from
    // the authored value and skips 0x4143EB. Both authored values must beat
    // the stock Selectable/Landable/camera answer.
    let cases = [
        (true, true, "gun", "yes", true),
        (true, true, "camera", "no", false),
        (false, true, "gun", "no", false),
        (false, true, "gun", "yes", true),
    ];
    for (selectable, landable, weapon, loaner, expected) in cases {
        let rules = rules_with(
            selectable,
            landable,
            weapon,
            "none",
            "",
            &format!("IsALoaner={loaner}\n"),
        );
        assert!(rules.phobos(), "{loaner}");
        assert_eq!(
            rules.object("PLANE").unwrap().phobos_is_a_loaner(),
            Some(loaner == "yes")
        );
        assert_eq!(revealed_mission_only(&rules), expected, "{loaner} {weapon}");
    }
}

#[test]
fn phobos_switch_off_keeps_the_stock_unlimbo_flag() {
    let normal = rules_with(true, true, "gun", "none", "Phobos=no\n", "IsALoaner=yes\n");
    assert!(!normal.phobos());
    assert!(!revealed_mission_only(&normal));

    let camera = rules_with(
        true,
        true,
        "camera",
        "none",
        "Phobos=no\n",
        "IsALoaner=no\n",
    );
    assert!(!camera.phobos());
    assert!(revealed_mission_only(&camera));
}

#[test]
fn is_a_loaner_is_only_read_for_aircraft_types() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n[TANK]\nIsALoaner=no\n",
    ))
    .unwrap();
    assert!(!rules.phobos());
    assert_eq!(rules.object("TANK").unwrap().phobos_is_a_loaner(), None);
}

#[test]
fn mission_only_aircraft_reveal_matches_original_flag_histories() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_mission_only.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 96);
    for row in rows {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap();
        let rules = rules(
            flag("selectable"),
            flag("landable"),
            input["weapon"].as_str().unwrap(),
            input["elite_weapon"].as_str().unwrap(),
        );
        let mut sim = Simulation::new();
        let id = sim
            .construct_object_limbo_at_height(
                "PLANE",
                "Americans",
                10,
                10,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        assert!(
            !sim.substrate.entities.mission_only(id).get(),
            "construction is not successful Unlimbo"
        );
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .veterancy
            .set_rank_for_test(input["veterancy"].as_u64().unwrap() as u16 * 100);
        if flag("previous") {
            sim.substrate
                .entities
                .set_mission_only_for_test(id, true);
        }
        let placement = if flag("success") {
            PlacementEvidence::MarkSucceeded
        } else {
            PlacementEvidence::MarkFailed
        };
        let rng = sim.scenario_rng.logical_state();
        let result = sim.reveal_constructed_object_at_height(
            id,
            10,
            10,
            0,
            0,
            placement,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(result.is_some(), flag("success"), "{row}");
        assert_eq!(
            sim.substrate.entities.mission_only(id).get(),
            row["mission_only"].as_bool().unwrap(),
            "{row}"
        );
        assert_eq!(
            sim.scenario_rng.logical_state(),
            rng,
            "flag suffix draws no RNG"
        );
    }
}

#[test]
fn mission_only_survives_snapshot_limbo_and_ordinary_type_reveal() {
    let special = rules(true, true, "camera", "none");
    let normal = rules(true, true, "gun", "none");
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object_at_height("PLANE", "Americans", 10, 10, 0, 0, &special)
        .unwrap();
    assert!(sim.substrate.entities.mission_only(id).get());
    sim.conceal(id);
    sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let saved = GameSnapshot::save(&sim, 0, 0, "deployment", 0);
    let mut restored = GameSnapshot::load(&saved).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.map.resolved_terrain,
        &mut restored.map.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    for world in [&mut sim, &mut restored] {
        assert!(world.substrate.entities.mission_only(id).get());
        assert!(
            world
                .reveal_constructed_object_at_height(
                    id,
                    11,
                    10,
                    0,
                    0,
                    PlacementEvidence::MarkSucceeded,
                    &normal,
                    &mut crate::sim::world::FrameEffects::default()
                )
                .is_some()
        );
        assert!(
            world.substrate.entities.mission_only(id).get(),
            "ordinary type cannot clear deployment history"
        );
    }
    assert_eq!(sim.state_hash(), restored.state_hash());
}

#[test]
fn mission_only_has_its_own_hash_fold() {
    let rules = rules(true, true, "gun", "none");
    let mut sim = Simulation::new();
    let id = sim
        .construct_object_limbo_at_height(
            "PLANE",
            "Americans",
            10,
            10,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let before = sim.state_hash();
    sim.substrate
        .entities
        .set_mission_only_for_test(id, true);
    assert_ne!(sim.state_hash(), before);
}

/// AircraftClass::Unlimbo through production construction and reveal against
/// the original's runs (tools/spatial_oracle/aircraft_unlimbo_height.json):
/// the Z it hands Foot Unlimbo, then its tail's +3D4, Stage restart and speed
/// fraction. The run's input Z is staged on the limbo Location, where the
/// spawn launch puts its coordinate; a `MissileSpawn=` type keeps it.
#[test]
fn aircraft_unlimbo_height_and_tail_match_original_runs() {
    use crate::map::playfield::PlayfieldBounds;
    use crate::util::fixed_math::{SIM_ONE, SIM_ZERO};

    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_unlimbo_height.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 146);
    let bounds = PlayfieldBounds::from_normalized_local_size(32, 2, 2, 24, 20);
    for row in rows {
        let input = &row["input"];
        let flag = |key: &str| input[key].as_bool().unwrap();
        let int = |key: &str| input[key].as_i64().unwrap() as i32;
        let type_level = int("type_flight_level");
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[AircraftTypes]\n0=PLANE\n[InfantryTypes]\n[VehicleTypes]\n[BuildingTypes]\n\
             [General]\nFlightLevel={}\n\
             [PLANE]\nStrength=100\nSpeed=10\nSelectable=yes\nLandable=yes\nMissileSpawn={}\n{}\
             Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n",
            int("rules_flight_level"),
            if flag("missile_spawn") { "yes" } else { "no" },
            if type_level == -1 {
                String::new()
            } else {
                format!("FlightLevel={type_level}\n")
            },
        )))
        .unwrap();
        // The supplied floor: flat level 0, the slope-1 ramp at the cell
        // centre (ramp_1_sub_128_128 in tools/ramp_height_vectors.json), or
        // flat level 4.
        let (level, slope) = match int("ground") {
            0 => (0, 0),
            52 => (0, 1),
            416 => (4, 0),
            ground => panic!("no fixture floor {ground}"),
        };
        let in_playfield = flag("in_playfield");
        let cell = (0u16..32)
            .flat_map(|ry| (0u16..32).map(move |rx| (rx, ry)))
            .find(|&(rx, ry)| {
                bounds.contains_height_aware_packed(rx.into(), ry.into(), level as i8, slope)
                    == in_playfield
            })
            .expect("a cell on each side of the playfield");
        let mut sim = Simulation::new();
        super::lifecycle_tests::install_common_raw_terrain(&mut sim, 32, 32, level, None);
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap()
            .slope_type = slope;
        sim.playfield_bounds = Some(bounds);
        sim.session.set_binary_frame_for_test(1000);
        let id = sim
            .construct_object_limbo_at_height(
                "PLANE",
                "Americans",
                cell.0,
                cell.1,
                0,
                level,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .position
            .put_location(crate::sim::components::DriveCoord {
                x: i32::from(cell.0) * 256 + 128,
                y: i32::from(cell.1) * 256 + 128,
                z: input["input"][2].as_i64().unwrap() as i32,
            });
        if flag("mission_only") {
            sim.substrate
                .entities
                .set_mission_only_for_test(id, true);
        }
        let before = (
            sim.substrate.entities.stage(id).unwrap(),
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .foot_speed
                .applied_fraction(),
        );
        let placement = if flag("success") {
            PlacementEvidence::MarkSucceeded
        } else {
            PlacementEvidence::MarkFailed
        };
        let revealed = sim.reveal_constructed_object_at_height(
            id,
            cell.0,
            cell.1,
            0,
            level,
            placement,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(revealed.is_some(), flag("success"), "{row}");
        let (entity, entity_status) = sim.substrate.entities.get_with_status(id).unwrap();
        let entity_stage = sim.substrate.entities.stage(id).unwrap();
        if !flag("success") {
            assert_eq!(
                (entity_stage, entity.foot_speed.applied_fraction()),
                before,
                "{row}"
            );
            continue;
        }
        let xy = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        assert_eq!(
            crate::sim::movement::ground_pose::ground_surface_z_at(
                xy,
                false,
                sim.map.resolved_terrain.as_ref(),
                None
            ),
            Some(int("ground")),
            "fixture floor"
        );
        assert_eq!(
            sim.substrate.entities.mission_only(id).get(),
            row["mission_only"].as_bool().unwrap(),
            "{row}"
        );
        let stage = &row["stage"];
        let stage_int = |key: &str| stage[key].as_i64().unwrap() as i32;
        assert_eq!(entity_stage.value(), stage_int("value"), "{row}");
        assert_eq!(entity_stage.rate(), stage_int("rate"), "{row}");
        assert_eq!(
            entity_stage.timer(),
            crate::sim::timer::CdTimer::started(stage_int("start"), stage_int("left")),
            "{row}"
        );
        let z = row["unlimbo_coord"][2].as_i64().unwrap() as i32;
        assert_eq!(entity.position.exact_z_leptons(), Some(z), "{row}");
        // GetHeight reads the committed Location Z.
        assert_eq!(
            crate::sim::movement::air_movement::current_fly_height(
                entity,
                entity_status.on_bridge(),
                sim.map.resolved_terrain.as_ref()
            ),
            z - int("ground"),
            "{row}"
        );
        let fraction = match row["speed_fraction_bits"].as_str().unwrap() {
            "0x3FF0000000000000" => SIM_ONE,
            "0x0000000000000000" => SIM_ZERO,
            bits => panic!("unexpected speed fraction {bits}"),
        };
        assert_eq!(entity.foot_speed.applied_fraction(), fraction, "{row}");
    }
}
