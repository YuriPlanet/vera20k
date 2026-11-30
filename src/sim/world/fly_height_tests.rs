//! Native Fly height vectors exercised through the production cell transaction.

use super::lifecycle_tests::{insert_entity, install_common_raw_terrain};
use super::{PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation};
use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::snapshot::GameSnapshot;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::remove_entity_occupancy;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::util::fixed_math::SimFixed;

fn vectors() -> Vec<serde_json::Value> {
    serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_height.json",
    ))
    .unwrap()
}

fn fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    let input = &row["input"];
    let integer = |name: &str, default: i32| input[name].as_i64().map_or(default, |v| v as i32);
    let flag = |name: &str| input[name].as_bool().unwrap_or(false);
    let text = format!(
        "[General]\nFlightLevel=1500\n[AircraftTypes]\n0=TEST\n\
         [TEST]\nStrength=100\nSpeed={}\nLandable={}\n\
         Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         FlightLevel={}\nIsDropship={}\nCarryall={}\n\
         [BuildingTypes]\n0=PLAIN\n1=REPAIR\n2=HELIPAD\n\
         [PLAIN]\nStrength=100\n[REPAIR]\nStrength=100\nUnitRepair=yes\n\
         [HELIPAD]\nStrength=100\nHelipad=yes\n",
        integer("speed", 10),
        if input["landable"].as_bool().unwrap_or(true) {
            "yes"
        } else {
            "no"
        },
        integer("flight_level", -1),
        if flag("dropship") { "yes" } else { "no" },
        if flag("carryall") { "yes" } else { "no" },
    );
    // The corpora's rows share a few type settings; each is parsed once.
    let rules = crate::test_fixture::once_per_process(("fly height rules", text.clone()), || {
        Some(RuleSet::from_ini(&IniFile::from_str(&text)).unwrap())
    })
    .unwrap()
    .with_fresh_serial();
    let mut sim = Simulation::with_seed(0);
    install_common_raw_terrain(
        &mut sim,
        22,
        22,
        integer("level", 0) as u8,
        flag("bridge").then_some((10, 10)),
    );
    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(10, 10)
        .unwrap()
        .slope_type = integer("slope", 0) as u8;
    assert_eq!(sim.substrate.allocate_stable_id(), 1);
    let category = if input["kind"] == "unit" {
        EntityCategory::Unit
    } else {
        EntityCategory::Aircraft
    };
    insert_entity(&mut sim, 1, category);
    sim.substrate.entities.get_mut(1).unwrap().locomotor = Some(LocomotorState::from_object_type(
        rules.object("TEST").unwrap(),
        0,
    ));
    assert!(matches!(
        sim.try_reveal_entity(
            1,
            RevealRequest {
                position: RevealPosition::new(
                    10,
                    10,
                    integer("level", 0) as u8,
                    None,
                    SimFixed::from_num(128),
                    SimFixed::from_num(128)
                ),
                placement: PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            }
        ),
        RevealOutcome::Revealed { .. }
    ));
    remove_entity_occupancy(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        sim.bridge_state.as_ref(),
        &mut sim.overlay_grid,
        1,
    );
    if flag("loaded") {
        assert_eq!(sim.substrate.allocate_stable_id(), 2);
        insert_entity(&mut sim, 2, EntityCategory::Infantry);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));
        let mut cargo = PassengerCargo::new(1, 0.0);
        cargo.board_forced_chain(&[(2, 1.0)]);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::transport(cargo));
    }
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity
        .position
        .set_exact_z_leptons_for_test(Some(integer("z", 0)));
    entity.set_on_bridge(flag("on_bridge"));
    entity.health.set_for_test(integer("health", 100));
    let loco = entity.locomotor.as_mut().unwrap();
    if flag("landing") {
        loco.begin_fly_landing();
    }
    loco.set_fly_target_height(integer("target", 0));
    // Process steps the height of a moving Fly only (`0x004CDA0B`); a null
    // destination keeps Horizontal_Step and the landing drift out of it.
    loco.fly_runtime_mut().unwrap().retain_destination(
        crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 },
        None,
        || 0,
    );
    sim.add_entity_occupancy(1);
    (sim, rules)
}

#[test]
fn healthy_native_height_vectors_reach_production_coordinates() {
    let mut count = 0;
    for row in vectors() {
        // Health<=0 belongs to the preceding fall/crash controller, not the
        // healthy production transaction compared here. The kernel test also
        // checks those original bounded-range cases.
        if row["input"]["health"].as_i64().is_some_and(|h| h <= 0) {
            continue;
        }
        let (mut sim, rules) = fixture(&row);
        let before_rng = sim.scenario_rng.logical_state();
        sim.tick_air_movement_with_cell_lists_one(
            1,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let entity = sim.substrate.entities.get(1).unwrap();
        let expected_z = row["z"].as_i64().unwrap() as i32;
        let expected_height = row["height"].as_i64().unwrap() as i32;
        assert_eq!(
            entity.position.exact_z_leptons(),
            Some(expected_z),
            "{}",
            row["input"]
        );
        assert_eq!(
            entity.on_bridge(),
            row["on_bridge"].as_bool().unwrap(),
            "{}",
            row["input"]
        );
        assert_eq!(
            crate::sim::movement::air_movement::current_fly_height(
                entity,
                sim.resolved_terrain.as_ref()
            ),
            expected_height,
            "{}",
            row["input"]
        );
        assert_eq!(
            foot_navigation_coordinate(&sim.substrate.entities, sim.resolved_terrain.as_ref(), 1)
                .unwrap()
                .z,
            expected_z,
            "{}",
            row["input"]
        );
        assert_eq!(sim.scenario_rng.logical_state(), before_rng);
        count += 1;
    }
    assert_eq!(count, 132);
}

#[test]
fn fly_integer_target_flags_and_cargo_survive_save_and_continuation() {
    for name in [
        "wide_60000_65536",
        "dropship_True_200_0",
        "ordinary_True_1480",
    ] {
        let row = vectors()
            .into_iter()
            .find(|r| r["input"]["name"] == name)
            .unwrap();
        let (mut sim, rules) = fixture(&row);
        let terrain = (*sim.resolved_terrain).clone();
        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = GameSnapshot::save(&sim, 0, 0, "Fly native height continuation", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.resolved_terrain,
            &mut restored.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&sim),
        );
        *restored.resolved_terrain = terrain;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(restored.state_hash(), sim.state_hash(), "{name}");
        assert_eq!(
            restored
                .substrate
                .entities
                .get(1)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .fly_runtime(),
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .fly_runtime()
        );
        for frame in 1..=8 {
            for instance in [&mut sim, &mut restored] {
                instance.session.set_tick_for_test(frame);
                instance.session.set_binary_frame_for_test(frame as u32);
                instance
                    .tick_air_movement_with_cell_lists_one(
                        1,
                        &rules,
                        None,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .unwrap();
            }
            assert_eq!(
                restored.state_hash(),
                sim.state_hash(),
                "{name} frame {frame}"
            );
            if frame == 1 {
                assert_eq!(
                    sim.substrate
                        .entities
                        .get(1)
                        .unwrap()
                        .position
                        .exact_z_leptons(),
                    Some(row["z"].as_i64().unwrap() as i32)
                );
            }
        }
    }
}

#[test]
fn fly_hash_distinguishes_targets_and_native_flags() {
    let row = vectors()
        .into_iter()
        .find(|r| r["input"]["name"] == "ordinary_land_100")
        .unwrap();
    let (mut sim, _) = fixture(&row);
    let baseline = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .set_fly_target_height(65536);
    let target = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .begin_fly_takeoff(0);
    let takeoff = sim.state_hash();
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .begin_fly_landing();
    let landing = sim.state_hash();
    let unique = [baseline, target, takeoff, landing]
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        unique.len(),
        4,
        "target and each native flag are hash-visible"
    );
}

#[test]
fn repeated_aircraft_attack_visits_do_not_divide_the_fly_target() {
    use crate::sim::aircraft::tick_aircraft_missions;
    let row = vectors()
        .into_iter()
        .find(|r| r["input"]["name"] == "ordinary_False_1500")
        .unwrap();
    let (mut sim, rules) = fixture(&row);
    for sub_state in [3, 4, 3, 4] {
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .mission
            .set_current_for_test(
                crate::sim::mission::MissionId::from_known(
                    crate::sim::mission::MissionType::Attack,
                ),
                sub_state,
            );
        tick_aircraft_missions(&mut sim, &rules);
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .fly_target_height(),
            1500
        );
    }
}

fn landing_base_fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};

    let mut row = row.clone();
    let input = row["input"].as_object_mut().unwrap();
    input.entry("z").or_insert(serde_json::json!(100));
    input.insert("target".into(), serde_json::json!(37));
    let (mut sim, rules) = fixture(&row);
    let input = &row["input"];
    let contacts = input["contacts"].as_array().cloned().unwrap_or_default();
    let mut slots = crate::sim::radio::contacts::Contacts::with_capacity(contacts.len());
    let mut holes = Vec::new();
    for contact in contacts {
        let id = sim.substrate.allocate_stable_id();
        slots.insert(id).unwrap();
        let Some(kind) = contact.as_str() else {
            holes.push(id);
            continue;
        };
        insert_entity(
            &mut sim,
            id,
            if kind == "unit" {
                EntityCategory::Unit
            } else {
                EntityCategory::Structure
            },
        );
        let type_ref = sim.interner.intern(match kind {
            "repair" => "REPAIR",
            "helipad" => "HELIPAD",
            _ => "PLAIN",
        });
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_type_ref_for_test(type_ref);
    }
    for id in holes {
        slots.remove(id);
    }
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.seldom.radio_contacts = slots;
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(input["current"].as_i64().unwrap_or(7) as i32),
        queued: MissionId::from_raw(input["queued"].as_i64().unwrap_or(-1) as i32),
        suspended: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    // Supply captured native states, including both flags true; production
    // start verbs intentionally cannot construct that contradictory pair.
    *entity
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap() = serde_json::from_value(serde_json::json!({
    "target_height": 37,
    "taking_off": input["taking_off"].as_bool().unwrap_or(false),
    "landing": input["landing"].as_bool().unwrap_or(false),
    "destination": [0, 0, 0],
    }))
    .unwrap();
    if input["missing_cell"].as_bool().unwrap_or(false) {
        let terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(0, 0, vec![]);
        terrain.shared_cell_dummy().stamp_coord(-7, -8);
        *sim.resolved_terrain = Some(terrain);
    }
    (sim, rules)
}

fn assert_native_move_takeoff(sim: &mut Simulation, rules: &RuleSet, row: &serde_json::Value) {
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        crate::sim::aircraft::landing_base::landing_base(
            entity,
            &sim.substrate.entities,
            Some((rules, &sim.interner)),
        ),
        row["landing_base"].as_i64().unwrap() as i32,
        "{row}"
    );
    let before_rng = sim.scenario_rng.logical_state();
    let cells = sim
        .resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let coordinate = crate::sim::movement::target_cell_coord(12, 10, cells.as_ref());
    assert!(Simulation::move_air_coordinate(
        &mut sim.interner,
        &sim.session,
        &mut sim.substrate,
        &mut sim.sound_events,
        &sim.resolved_terrain,
        1,
        coordinate,
        None,
        rules
    ));
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        entity.locomotor.as_ref().unwrap().fly_target_height(),
        if row["begin_takeoff"].as_bool().unwrap() {
            1500
        } else {
            37
        },
        "{row}"
    );
    assert_eq!(sim.scenario_rng.logical_state(), before_rng);
    if row["input"]["missing_cell"].as_bool().unwrap_or(false) {
        let actual = sim
            .resolved_terrain
            .as_ref()
            .unwrap()
            .shared_cell_dummy()
            .snapshot()
            .coord;
        // The native base-decision corpus stops before4CCED9. Full MoveTo
        // then queries ground from the retained destination (4CCEE2), as
        // recorded by fly_destination.json. This production regression must
        // therefore see the final destination stamp, not the earlier prefix's
        // owner-height stamp. Base/BeginTakeoff remain the comparisons above.
        assert_eq!(
            [actual.0, actual.1],
            [12, 10],
            "final mode-query stamp: {row}"
        );
    }
}

#[test]
fn carryall_native_landing_base_reaches_production_move_orders() {
    let vectors: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_landing_base.json",
    ))
    .unwrap();
    let rows = vectors["moves"].as_array().unwrap();
    assert_eq!(rows.len(), 249);
    for row in rows {
        let (mut sim, rules) = landing_base_fixture(row);
        assert_native_move_takeoff(&mut sim, &rules, row);
    }
}

#[test]
fn carryall_landing_base_is_recomputed_from_saved_cargo_contacts_and_mission() {
    let vectors: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_landing_base.json",
    ))
    .unwrap();
    let rows = vectors["moves"].as_array().unwrap();
    for contacts in [
        serde_json::json!(["repair"]),
        serde_json::json!([null, "repair"]),
    ] {
        for loaded in [false, true] {
            let row = rows
                .iter()
                .find(|row| {
                    let input = &row["input"];
                    input["carryall"] == true
                        && input["loaded"] == loaded
                        && input["contacts"] == contacts
                        && input["current"] == -1
                        && input["queued"] == 7
                })
                .unwrap();
            let (mut sim, rules) = landing_base_fixture(row);
            *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
            let bytes = GameSnapshot::save(&sim, 0, 0, "Carryall move continuation", 0);
            let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
            retain_process_state_for_load(
                &mut restored.substrate.raw_cell_occupation,
                &mut restored.session,
                &mut restored.main_rng,
                &mut restored.mapgen_rng,
                &mut restored.resolved_terrain,
                &mut restored.shared_cell_dummy,
                crate::sim::world::SnapshotProcessState::Live(&sim),
            );
            *restored.resolved_terrain = (*sim.resolved_terrain).clone();
            restored.restore_after_snapshot_load().unwrap();
            assert_eq!(restored.state_hash(), sim.state_hash());
            assert_native_move_takeoff(&mut sim, &rules, row);
            assert_native_move_takeoff(&mut restored, &rules, row);
            assert_eq!(restored.state_hash(), sim.state_hash());
        }
    }
}

fn destination_vectors() -> Vec<serde_json::Value> {
    serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_destination.json",
    ))
    .unwrap()
}

fn destination_fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    use crate::sim::ammo::TechnoAmmo;
    use crate::sim::combat::TargetKind;
    let input = &row["input"];
    let height_row = serde_json::json!({"input": {
        "z": input["z"].as_i64().unwrap_or(500),
        "target": 37,
        "flight_level": input["flight_level"].as_i64().unwrap_or(-1),
        "landable": input["landable"].as_bool().unwrap_or(true),
    }});
    let (mut sim, rules) = fixture(&height_row);
    remove_entity_occupancy(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        sim.bridge_state.as_ref(),
        &mut sim.overlay_grid,
        1,
    );
    install_common_raw_terrain(&mut sim, 128, 128, 0, None);
    let target_cell = sim
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(64, 64)
        .unwrap();
    target_cell.level = input["level"].as_u64().unwrap_or(0) as u8;
    target_cell.slope_type = input["slope"].as_u64().unwrap_or(0) as u8;
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.position.set_rx_for_test(40);
    entity.position.set_ry_for_test(64);
    entity.install_ammo_for_test(Some(TechnoAmmo::new(
        input["ammo"].as_i64().unwrap_or(2) as i32
    )));
    entity.attack_target.set_for_test(
        input["target"]
            .as_bool()
            .unwrap_or(false)
            .then(|| TargetKind::Entity(2)),
    );
    entity
        .mission_leaf
        .set_aircraft_action_latch(input["ready"].as_bool().unwrap_or(false));
    let loco = entity.locomotor.as_mut().unwrap();
    loco.set_powered_for_test(input["powered"].as_bool().unwrap_or(true));
    *loco.fly_runtime_mut().unwrap() = serde_json::from_value(serde_json::json!({
        "target_height": 37,
        "taking_off": input["taking_off"].as_bool().unwrap_or(false),
        "landing": input["landing"].as_bool().unwrap_or(false),
        "destination": input.get("previous").cloned().unwrap_or(serde_json::json!([0,0,0])),
        "cruise_mode": input["mode"].as_bool().unwrap_or(false),
        "moving": input["moving"].as_bool().unwrap_or(false),
    }))
    .unwrap();
    sim.add_entity_occupancy(1);
    (sim, rules)
}

fn issue_coordinate(sim: &mut Simulation, rules: &RuleSet, xyz: [i32; 3]) -> bool {
    Simulation::move_air_coordinate(
        &mut sim.interner,
        &sim.session,
        &mut sim.substrate,
        &mut sim.sound_events,
        &sim.resolved_terrain,
        1,
        crate::sim::components::DriveCoord {
            x: xyz[0],
            y: xyz[1],
            z: xyz[2],
        },
        Some(crate::sim::movement::DestinationTiming::from_rules(
            sim.session.binary_frame(),
            rules,
        )),
        rules,
    )
}

#[test]
fn fly_destination_orders_match_original_retained_xyz_and_refusals() {
    let rows = destination_vectors();
    assert_eq!(rows.len(), 26);
    for row in rows {
        let (mut sim, rules) = destination_fixture(&row);
        let input = &row["input"];
        let request: [i32; 3] = serde_json::from_value(
            input
                .get("request")
                .cloned()
                .unwrap_or(serde_json::json!([16512, 16512, 0])),
        )
        .unwrap();
        let before_rng = sim.scenario_rng.logical_state();
        sim.shared_cell_dummy.stamp_coord(-7, -8);
        let accepted = issue_coordinate(&mut sim, &rules, request);
        // All admitted original cases reach the Aircraft auxiliary call;
        // same-cell landing and power refusals return before any recorded call.
        assert_eq!(
            accepted,
            !row["events"].as_array().unwrap().is_empty(),
            "{input}"
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        let state = entity.locomotor.as_ref().unwrap().fly_runtime().unwrap();
        let actual = state.destination();
        assert_eq!(
            serde_json::json!([actual.x, actual.y, actual.z]),
            row["destination"],
            "{input}"
        );
        assert_eq!(
            state.target_height(),
            row["height"].as_i64().unwrap() as i32,
            "{input}"
        );
        assert_eq!(sim.scenario_rng.logical_state(), before_rng);
        if !accepted {
            assert_eq!(sim.shared_cell_dummy.snapshot().coord, (-7, -8), "{input}");
        }
        assert_eq!(
            state.cruise_mode(),
            row["mode"].as_bool().unwrap(),
            "{input}"
        );
        assert_eq!(state.moving(), row["moving"].as_bool().unwrap(), "{input}");
    }
}

#[test]
fn fly_cell_orders_resolve_ground_before_retaining_the_coordinate() {
    let row = destination_vectors()
        .into_iter()
        .find(|r| r["input"]["name"] == "ground_3_4")
        .unwrap();
    let (mut sim, rules) = destination_fixture(&row);
    let cells = sim
        .resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let coordinate = crate::sim::movement::target_cell_coord(64, 64, cells.as_ref());
    assert!(Simulation::move_air_coordinate(
        &mut sim.interner,
        &sim.session,
        &mut sim.substrate,
        &mut sim.sound_events,
        &sim.resolved_terrain,
        1,
        coordinate,
        None,
        &rules
    ));
    let destination = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .fly_runtime()
        .unwrap()
        .destination();
    assert_eq!(
        serde_json::json!([destination.x, destination.y, destination.z]),
        row["destination"]
    );
}

#[test]
fn fly_retained_destination_drives_subcell_arrival_after_save_and_restore() {
    let row = destination_vectors()
        .into_iter()
        .find(|r| r["input"]["name"] == "subcell")
        .unwrap();
    let (mut sim, rules) = destination_fixture(&row);
    assert!(issue_coordinate(&mut sim, &rules, [16519, 16523, 333]));
    remove_entity_occupancy(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.lifecycle_test_events,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        sim.bridge_state.as_ref(),
        &mut sim.overlay_grid,
        1,
    );
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    entity.position.set_rx_for_test(64);
    entity.position.set_ry_for_test(64);
    entity.position.set_sub_x_for_test(SimFixed::from_num(135));
    entity.position.set_sub_y_for_test(SimFixed::from_num(139));
    sim.add_entity_occupancy(1);
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let bytes = GameSnapshot::save(&sim, 0, 0, "Fly retained destination", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    *restored.resolved_terrain = (*sim.resolved_terrain).clone();
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.state_hash(), sim.state_hash());
    for instance in [&mut sim, &mut restored] {
        instance
            .tick_air_movement_with_cell_lists_one(
                1,
                &rules,
                None,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let entity = instance.substrate.entities.get(1).unwrap();
        // Arrival must not invent a native destination clear.
        assert_eq!(
            entity
                .locomotor
                .as_ref()
                .unwrap()
                .fly_runtime()
                .unwrap()
                .destination()
                .z,
            333
        );
    }
    assert_eq!(restored.state_hash(), sim.state_hash());
}

#[test]
fn fly_destination_is_hashed_and_persisted_in_active_and_stashed_runtime() {
    use crate::rules::locomotor_type::LocomotorKind;
    let row = destination_vectors().remove(0);
    for stashed in [false, true] {
        let (mut sim, rules) = destination_fixture(&row);
        assert!(issue_coordinate(&mut sim, &rules, [16519, 16523, 111]));
        let before = sim.state_hash();
        assert!(issue_coordinate(&mut sim, &rules, [16519, 16523, 333]));
        assert_ne!(
            before,
            sim.state_hash(),
            "retained Z changes the hash without changing cell cache"
        );
        if stashed {
            let loco = sim
                .substrate
                .entities
                .get_mut(1)
                .unwrap()
                .locomotor
                .as_mut()
                .unwrap();
            assert!(loco.begin_piggyback(LocomotorKind::Drive, 0));
        }
        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = GameSnapshot::save(&sim, 0, 0, "Fly active/stashed destination", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.resolved_terrain,
            &mut restored.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&sim),
        );
        *restored.resolved_terrain = (*sim.resolved_terrain).clone();
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(restored.state_hash(), sim.state_hash());
        let loco = restored
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .locomotor
            .as_mut()
            .unwrap();
        if stashed {
            assert!(loco.end_piggyback().is_some());
        }
        let destination = loco.fly_runtime().unwrap().destination();
        assert_eq!(
            [destination.x, destination.y, destination.z],
            [16519, 16523, 333]
        );
        assert!(loco.fly_runtime().unwrap().cruise_mode());
    }
}

fn takeoff_fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    let input = &row["input"];
    let mut height_row = row.clone();
    height_row["input"]["target"] = input
        .get("target")
        .cloned()
        .unwrap_or(serde_json::json!(1500));
    let (mut sim, rules) = fixture(&height_row);
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    let rot = input["rot"].as_i64().unwrap_or(5) as i32;
    let facing = |initial, destination| {
        let mut facing = crate::sim::movement::FacingClass::new(initial, rot);
        facing.snap(initial, 90);
        facing.set(destination, 90);
        facing
    };
    entity.body_facing = facing(0x4000, 0xC000);
    entity.barrel_facing = Some(facing(0x6000, 0x2000));
    let loco = entity.locomotor.as_mut().unwrap();
    *loco.fly_runtime_mut().unwrap() = serde_json::from_value(serde_json::json!({
        "target_height": input["target"].as_i64().unwrap_or(1500),
        "taking_off": input["taking_off"].as_bool().unwrap_or(true),
        "landing": input["landing"].as_bool().unwrap_or(false),
        "destination": input.get("destination").cloned().unwrap_or(serde_json::json!([3456,2688,0])),
        "cruise_mode": input["mode"].as_bool().unwrap_or(false),
        "moving": input["moving"].as_bool().unwrap_or(false),
    })).unwrap();
    loco.fly_runtime_mut()
        .unwrap()
        .set_target_speed_for_test(SimFixed::lit("0.25"));
    sim.session.set_binary_frame_for_test(100);
    (sim, rules)
}

fn assert_native_takeoff_result(sim: &Simulation, row: &serde_json::Value) {
    let entity = sim.substrate.entities.get(1).unwrap();
    let loco = entity.locomotor.as_ref().unwrap();
    let (_, taking_off, landing) = loco.fly_runtime().unwrap().height_hash_fields();
    assert_eq!(
        serde_json::json!([u8::from(taking_off), u8::from(landing)]),
        row["phase"],
        "{row}"
    );
    assert_eq!(
        loco.fly_runtime().unwrap().target_speed(),
        crate::util::native_x87::NativeF64Bits::from_bits(row["speed"].as_f64().unwrap().to_bits()),
        "{row}"
    );
    let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    assert_eq!(
        serde_json::json!([coord.x, coord.y, coord.z]),
        row["coordinates"],
        "{row}"
    );
    assert_eq!(
        entity.on_bridge(),
        row["on_bridge"].as_bool().unwrap(),
        "{row}"
    );
    for (facing, expected) in [entity.body_facing, entity.barrel_facing.unwrap()]
        .into_iter()
        .zip(row["facings"].as_array().unwrap())
    {
        let fields = serde_json::to_value(facing).unwrap();
        assert_eq!(fields["current"], expected["destination"], "{row}");
        assert_eq!(fields["prev"], expected["previous"], "{row}");
        assert_eq!(fields["start_frame"], expected["start"], "{row}");
        assert_eq!(fields["duration_frames"], expected["duration"], "{row}");
        assert_eq!(
            serde_json::json!(facing.rot_per_frame()),
            expected["rate"],
            "{row}"
        );
        assert_eq!(
            serde_json::json!(facing.current(100)),
            expected["current"],
            "{row}"
        );
    }
}

#[test]
fn fly_takeoff_callback_matches_all_original_histories() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_takeoff.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 80);
    for row in rows {
        let (mut sim, rules) = takeoff_fixture(&row);
        let rng = sim.scenario_rng.logical_state();
        Simulation::apply_fly_takeoff_callback(
            &sim.interner,
            &sim.session,
            &mut sim.substrate,
            &sim.resolved_terrain,
            1,
            &rules,
        );
        assert_native_takeoff_result(&sim, &row);
        assert_eq!(sim.scenario_rng.logical_state(), rng);
    }
}

#[test]
fn fly_takeoff_phase_matches_native_display_reordering_and_gates() {
    use super::display_layers::DisplayLayer;
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_takeoff_phase.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 75);
    for row in rows {
        let (mut sim, rules) = takeoff_fixture(&row);
        if !row["input"]["marked"].as_bool().unwrap_or(false) {
            remove_entity_occupancy(
                sim.playfield_bounds(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.lifecycle_test_events,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &mut sim.structure_navigation_cells,
                &mut sim.resolved_terrain,
                sim.bridge_state.as_ref(),
                &mut sim.overlay_grid,
                1,
            );
        }
        let peer = sim.substrate.allocate_stable_id();
        insert_entity(&mut sim, peer, EntityCategory::Aircraft);
        let owner = sim.substrate.entities.get(1).unwrap();
        let (position, on_bridge, loco) =
            (owner.position, owner.on_bridge(), owner.locomotor.clone());
        let other = sim.substrate.entities.get_mut(peer).unwrap();
        other.position = position;
        other.set_on_bridge(on_bridge);
        other.locomotor = loco;
        Simulation::submit_entity_display(
            &sim.interner,
            &mut sim.substrate,
            &sim.resolved_terrain,
            1,
            &rules,
            None,
        );
        Simulation::submit_entity_display(
            &sim.interner,
            &mut sim.substrate,
            &sim.resolved_terrain,
            peer,
            &rules,
            None,
        );
        let rng = sim.scenario_rng.logical_state();
        let admitted = sim.complete_fly_phase(
            1,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            admitted,
            !row["phase_calls"].as_array().unwrap().is_empty(),
            "{row}"
        );
        assert_native_takeoff_result(&sim, &row);
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .lifecycle
                .cell_marked(),
            row["marked"].as_bool().unwrap(),
            "{row}"
        );
        for index in 0..5 {
            let actual: Vec<u64> = sim
                .substrate
                .display
                .members(DisplayLayer::from_index(index).unwrap())
                .iter()
                .filter_map(|&id| {
                    if id == 1 {
                        Some(0)
                    } else if id == peer {
                        Some(1)
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(
                serde_json::json!(actual),
                row["layers"][index as usize],
                "{row}"
            );
        }
        assert_eq!(sim.scenario_rng.logical_state(), rng);
    }
}

#[test]
fn fly_nonlandable_phase_matches_native_without_display_resubmission() {
    use super::display_layers::DisplayLayer;
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_nonlandable_phase.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 64);
    for row in rows {
        let (mut sim, rules) = takeoff_fixture(&row);
        let peer = sim.substrate.allocate_stable_id();
        insert_entity(&mut sim, peer, EntityCategory::Aircraft);
        let owner = sim.substrate.entities.get(1).unwrap();
        let (position, on_bridge, loco) =
            (owner.position, owner.on_bridge(), owner.locomotor.clone());
        let other = sim.substrate.entities.get_mut(peer).unwrap();
        other.position = position;
        other.set_on_bridge(on_bridge);
        other.locomotor = loco;
        Simulation::submit_entity_display(
            &sim.interner,
            &mut sim.substrate,
            &sim.resolved_terrain,
            1,
            &rules,
            None,
        );
        Simulation::submit_entity_display(
            &sim.interner,
            &mut sim.substrate,
            &sim.resolved_terrain,
            peer,
            &rules,
            None,
        );
        let rng = sim.scenario_rng.logical_state();
        assert!(!sim.complete_fly_phase(
            1,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
        assert_native_takeoff_result(&sim, &row);
        let entity = sim.substrate.entities.get(1).unwrap();
        let state = entity.locomotor.as_ref().unwrap().fly_runtime().unwrap();
        assert_eq!(state.cruise_mode(), row["mode"].as_bool().unwrap(), "{row}");
        assert_eq!(
            state.target_height(),
            row["target_height"].as_i64().unwrap() as i32,
            "{row}"
        );
        assert_eq!(
            entity.lifecycle.cell_marked(),
            row["marked"].as_bool().unwrap(),
            "{row}"
        );
        for index in 0..5 {
            let actual: Vec<_> = sim
                .substrate
                .display
                .members(DisplayLayer::from_index(index).unwrap())
                .iter()
                .map(|&id| {
                    if id == 1 {
                        0
                    } else if id == peer {
                        1
                    } else {
                        -1
                    }
                })
                .collect();
            assert_eq!(
                serde_json::json!(actual),
                row["layers"][index as usize],
                "{row}"
            );
        }
        assert_eq!(rng, sim.scenario_rng.logical_state());
    }
}

#[test]
fn fly_nonlandable_production_tick_replaces_landing_target_and_restores() {
    // A landing Fly still holds its move (`+0x34`): Process steps its height.
    let row = serde_json::json!({"input": {
        "z":900, "target":0, "taking_off":false, "landing":true,
        "landable":false, "flight_level":40000, "moving":true,
    }});
    let (mut sim, rules) = takeoff_fixture(&row);
    Simulation::submit_entity_display(
        &sim.interner,
        &mut sim.substrate,
        &sim.resolved_terrain,
        1,
        &rules,
        None,
    );
    sim.tick_air_movement_with_cell_lists_one(
        1,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    let entity = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        entity.position.exact_z_leptons(),
        Some(855),
        "movement precedes phase override"
    );
    let state = entity.locomotor.as_ref().unwrap().fly_runtime().unwrap();
    assert!(state.cruise_mode());
    assert!(!state.has_phase_callback());
    assert_eq!(state.target_height(), 40000);
    let bytes = GameSnapshot::save(&sim, 0, 0, "Non-Landable Fly continuation", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    *restored.resolved_terrain = (*sim.resolved_terrain).clone();
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(restored.state_hash(), sim.state_hash());
    for frame in 101..105 {
        for instance in [&mut sim, &mut restored] {
            instance.session.set_binary_frame_for_test(frame);
            instance
                .tick_air_movement_with_cell_lists_one(
                    1,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            assert_eq!(
                instance
                    .substrate
                    .entities
                    .get(1)
                    .unwrap()
                    .position
                    .exact_z_leptons(),
                Some(855 + (frame as i32 - 100) * 20)
            );
        }
        assert_eq!(restored.state_hash(), sim.state_hash(), "frame{frame}");
    }
}

#[test]
fn fly_phase_outer_health_power_and_life_gates_precede_nonlandable_override() {
    for gate in ["health", "power", "life"] {
        let row = serde_json::json!({"input": {
            "z":900, "target":123, "landing":true, "landable":false,
        }});
        let (mut sim, rules) = takeoff_fixture(&row);
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        match gate {
            "health" => entity.health.set_for_test(0),
            "power" => entity
                .locomotor
                .as_mut()
                .unwrap()
                .set_powered_for_test(false),
            "life" => entity.lifecycle.set_object_alive_for_test(false),
            _ => unreachable!(),
        }
        let before = sim.state_hash();
        assert!(!sim.complete_fly_phase(
            1,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
        assert_eq!(sim.state_hash(), before, "{gate}");
    }
}

#[test]
fn fly_landing_state_hashes_and_restores_active_and_stashed_instances() {
    use crate::rules::locomotor_type::LocomotorKind;
    for stashed in [false, true] {
        for field in ["moving", "landing_effect_latched", "airport_bound", "pitch"] {
            let row = destination_vectors().remove(0);
            let (mut before, _) = destination_fixture(&row);
            let (mut changed, _) = destination_fixture(&row);
            let e = changed.substrate.entities.get_mut(1).unwrap();
            if field == "pitch" {
                e.flight_attitude = serde_json::from_value(serde_json::json!({
                    "pitch": SimFixed::lit("0.25")
                }))
                .unwrap();
            } else {
                let state = e.locomotor.as_mut().unwrap().fly_runtime_mut().unwrap();
                let mut data = serde_json::to_value(&*state).unwrap();
                data[field] = serde_json::json!(true);
                *state = serde_json::from_value(data).unwrap();
            }
            for instance in [&mut before, &mut changed] {
                if stashed {
                    let loco = instance
                        .substrate
                        .entities
                        .get_mut(1)
                        .unwrap()
                        .locomotor
                        .as_mut()
                        .unwrap();
                    assert!(loco.begin_piggyback(LocomotorKind::Drive, 0));
                }
                *instance.scenario_rng = crate::sim::rng::SimRng::new(0);
            }
            assert_ne!(
                before.state_hash(),
                changed.state_hash(),
                "{field}, stashed={stashed}"
            );
            let bytes = GameSnapshot::save(&changed, 0, 0, "Fly landing state", 0);
            let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
            retain_process_state_for_load(
                &mut restored.substrate.raw_cell_occupation,
                &mut restored.session,
                &mut restored.main_rng,
                &mut restored.mapgen_rng,
                &mut restored.resolved_terrain,
                &mut restored.shared_cell_dummy,
                crate::sim::world::SnapshotProcessState::Live(&changed),
            );
            *restored.resolved_terrain = (*changed.resolved_terrain).clone();
            restored.restore_after_snapshot_load().unwrap();
            assert_eq!(
                changed.state_hash(),
                restored.state_hash(),
                "{field}, stashed={stashed}"
            );
            for instance in [&mut changed, &mut restored] {
                if stashed {
                    assert!(
                        instance
                            .substrate
                            .entities
                            .get_mut(1)
                            .unwrap()
                            .locomotor
                            .as_mut()
                            .unwrap()
                            .end_piggyback()
                            .is_some()
                    );
                }
            }
            let source = changed.substrate.entities.get(1).unwrap();
            let copy = restored.substrate.entities.get(1).unwrap();
            assert_eq!(source.flight_attitude, copy.flight_attitude);
            assert_eq!(
                source.locomotor.as_ref().unwrap().fly_runtime(),
                copy.locomotor.as_ref().unwrap().fly_runtime()
            );
        }
    }
}

#[test]
fn fly_cruise_mode_hashes_separately_from_destination() {
    let row = destination_vectors().remove(0);
    let (mut sim, _) = destination_fixture(&row);
    let before = sim.state_hash();
    // A readiness change can change mode for the identical retained XYZ.
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .fly_runtime_mut()
        .unwrap()
        .select_destination_mode(0, false, true, false);
    assert_ne!(sim.state_hash(), before);
}

#[test]
fn fly_production_process_resets_enter_mode_using_native_mission_precedence() {
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_mission_mode.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 30);
    for row in rows {
        let (mut sim, rules) = fixture(&serde_json::json!({"input":{"z":900,"target":900}}));
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        let mut mission = serde_json::to_value(entity.mission.clone()).unwrap();
        mission["current"] = row["current"].clone();
        mission["queued"] = row["queued"].clone();
        entity.mission = serde_json::from_value(mission).unwrap();
        // Not ready (`+0x6D4`): Process's Commence (`0x004CCB84`) would
        // promote the queued mission before the Enter test.
        entity.mission_leaf.set_aircraft_transition_ready(0);
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .select_destination_mode(0, false, row["before"].as_bool().unwrap(), false);
        let rng = sim.scenario_rng.logical_state();
        sim.tick_air_movement_with_cell_lists_one(
            1,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let mode = sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .fly_runtime()
            .unwrap()
            .cruise_mode();
        assert_eq!(mode, row["after"].as_bool().unwrap(), "{row}");
        assert_eq!(sim.scenario_rng.logical_state(), rng);
    }
}

#[test]
fn fly_production_tick_uses_primary_current_and_continues_after_restore() {
    // No destination: Horizontal_Step would turn Primary toward one once the
    // callback clears the takeoff (`0x004CCBE9`).
    let row = serde_json::json!({"input":{"z":900, "destination":[0, 0, 0]}});
    let (mut sim, rules) = takeoff_fixture(&row);
    // Tick remains stationary so the native phase evidence applies at z900.
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap()
        .set_fly_target_height(900);
    let primary = sim.substrate.entities.get(1).unwrap().body_facing;
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let bytes = GameSnapshot::save(&sim, 0, 0, "Fly takeoff continuation", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    *restored.resolved_terrain = (*sim.resolved_terrain).clone();
    restored.restore_after_snapshot_load().unwrap();
    for frame in 100..104 {
        for instance in [&mut sim, &mut restored] {
            instance.session.set_binary_frame_for_test(frame);
            instance
                .tick_air_movement_with_cell_lists_one(
                    1,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            let entity = instance.substrate.entities.get(1).unwrap();
            assert_eq!(
                entity.body_facing, primary,
                "callback copies Primary destination to Secondary"
            );
            assert_eq!(
                entity.barrel_facing.unwrap().destination(),
                primary.destination()
            );
            assert!(
                !entity
                    .locomotor
                    .as_ref()
                    .unwrap()
                    .fly_runtime()
                    .unwrap()
                    .has_phase_callback()
            );
        }
        assert_eq!(restored.state_hash(), sim.state_hash(), "frame{frame}");
    }
}

#[test]
fn fly_paid_step_matches_native_math_and_production_type_speed() {
    use crate::sim::movement::ground_pose::position_world_coord;
    let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/fly_paid_step.json",
    ))
    .unwrap();
    assert_eq!(rows.len(), 199);
    let mut production_cases = 0;
    for row in rows {
        let input = &row["input"];
        let integer = |key: &str| input[key].as_i64().unwrap() as i32;
        let current: [i32; 3] =
            std::array::from_fn(|axis| input["current"][axis].as_i64().unwrap() as i32);
        let native_type_speed =
            crate::util::fixed_math::ra2_speed_to_leptons_per_frame(integer("ini_speed"));
        assert_eq!(
            i64::from(native_type_speed),
            row["type_speed"].as_i64().unwrap(),
            "{input}"
        );
        let fraction = SimFixed::from_bits(integer("fraction_bits"));
        let speed = crate::sim::movement::air_movement::current_fly_speed(
            native_type_speed,
            crate::util::native_x87::NativeF64Bits::from_bits(fraction.to_num::<f64>().to_bits()),
        );
        assert_eq!(i64::from(speed), row["speed"].as_i64().unwrap(), "{input}");
        let rot = input["rot"].as_i64().unwrap_or(5) as i32;
        let mut primary = crate::sim::movement::FacingClass::new(integer("facing") as u16, rot);
        primary.snap(integer("facing") as u16, 90);
        if let Some(destination) = input["destination"].as_u64() {
            primary.set(destination as u16, 90);
        }
        let frame = input["frame"].as_u64().unwrap_or(100) as u32;
        let facing = primary.current(frame);
        assert_eq!(
            u64::from(facing),
            row["facing"].as_u64().unwrap(),
            "{input}"
        );
        let proposed = if speed > 0 {
            crate::util::native_trig::facing_step_world_xy([current[0], current[1]], facing, speed)
        } else {
            [current[0], current[1]]
        };
        assert_eq!(
            serde_json::json!([proposed[0], proposed[1], current[2]]),
            row["proposed"],
            "{input}"
        );

        // The candidate-placement/map-edge correction is a separate open
        // branch. Every in-grid paid candidate also reaches production here.
        if [current[0], current[1], proposed[0], proposed[1]]
            .into_iter()
            .any(|v| !(0..131072).contains(&v))
        {
            continue;
        }
        production_cases += 1;
        let (mut sim, rules) = fixture(&serde_json::json!({"input": {
            "z":current[2], "target":current[2], "speed":integer("ini_speed"),
        }}));
        remove_entity_occupancy(
            sim.playfield_bounds(),
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.lifecycle_test_events,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &mut sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            sim.bridge_state.as_ref(),
            &mut sim.overlay_grid,
            1,
        );
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity.position.set_rx_for_test((current[0] / 256) as u16);
        entity.position.set_ry_for_test((current[1] / 256) as u16);
        entity
            .position
            .set_sub_x_for_test(SimFixed::from_num(current[0] % 256));
        entity
            .position
            .set_sub_y_for_test(SimFixed::from_num(current[1] % 256));
        entity.body_facing = primary;
        entity.veterancy.set_rank_for_test(2); // Fly's getter bypasses Foot's FASTER path
        sim.add_entity_occupancy(1);
        assert!(issue_coordinate(
            &mut sim,
            &rules,
            [current[0] + 5000, current[1] + 5000, 0]
        ));
        let entity = sim.substrate.entities.get_mut(1).unwrap();
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .set_current_speed_for_test(fraction);
        sim.session.set_binary_frame_for_test(frame);
        let mut restored = if input["name"] == "turn_5_100" {
            *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
            let bytes = GameSnapshot::save(&sim, 0, 0, "Fly paid movement", 0);
            let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
            retain_process_state_for_load(
                &mut restored.substrate.raw_cell_occupation,
                &mut restored.session,
                &mut restored.main_rng,
                &mut restored.mapgen_rng,
                &mut restored.resolved_terrain,
                &mut restored.shared_cell_dummy,
                crate::sim::world::SnapshotProcessState::Live(&sim),
            );
            *restored.resolved_terrain = (*sim.resolved_terrain).clone();
            restored.restore_after_snapshot_load().unwrap();
            assert_eq!(restored.state_hash(), sim.state_hash());
            Some(restored)
        } else {
            None
        };
        let rng = sim.scenario_rng.logical_state();
        sim.tick_air_movement_with_cell_lists_one(
            1,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
        let actual = position_world_coord(&sim.substrate.entities.get(1).unwrap().position);
        assert_eq!(
            serde_json::json!([actual.x, actual.y, actual.z]),
            row["proposed"],
            "production {input}"
        );
        assert_eq!(sim.scenario_rng.logical_state(), rng);
        if let Some(restored) = restored.as_mut() {
            restored
                .tick_air_movement_with_cell_lists_one(
                    1,
                    &rules,
                    None,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            assert_eq!(restored.state_hash(), sim.state_hash());
            for next_frame in frame + 1..frame + 5 {
                for instance in [&mut sim, &mut *restored] {
                    instance.session.set_binary_frame_for_test(next_frame);
                    instance
                        .tick_air_movement_with_cell_lists_one(
                            1,
                            &rules,
                            None,
                            &mut crate::sim::world::FrameEffects::default(),
                        )
                        .unwrap();
                }
                assert_eq!(restored.state_hash(), sim.state_hash(), "frame{next_frame}");
            }
        }
    }
    assert_eq!(production_cases, 196);
}
