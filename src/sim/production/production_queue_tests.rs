//! Production queue tests — verifies build queue ordering, credit deduction, prerequisite
//! checks, multi-factory speed bonus, and queue pause/resume behavior.

use super::{
    BuildQueueState, ProductionCategory, cancel_production_for_owner,
    dispatch_production_changes_for_tests, enqueue_by_type, queue_view_for_owner,
    suspend_production,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
use crate::sim::world::{SimSoundEvent, Simulation};

// Re-use test helpers from the main production_tests module.
// P5d: build state is now constructed by ARMING the registry (`arm_build_via`), not by
// inserting `BuildQueueItem`s into the retired `queues_by_owner`.
use super::tests::{arm_build_via, spawn_structure};
use crate::sim::world::cost_of;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;

fn factory_constructor_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=E1\n1=E2\n\
         [VehicleTypes]\n0=MTNK\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=GAPILE\n1=GAWEAP\n\
         [E1]\nCost=200\nStrength=100\nSpeed=4\nTechLevel=1\nOwner=Americans\n\
         [E2]\nCost=300\nStrength=125\nSpeed=4\nTechLevel=1\nOwner=Americans\n\
         [MTNK]\nCost=700\nStrength=300\nSpeed=6\nTechLevel=1\nOwner=Americans\n\
         [GAPILE]\nOwner=Americans\nFactory=InfantryType\n\
         [GAWEAP]\nOwner=Americans\nFactory=UnitType\n",
    ))
    .expect("factory constructor rules")
}

/// Instruction-backed redirection inputs, through the production retail reader
/// and the existing flat-map/StartProduction fixtures. Native4444B3..444562
/// selects from House+68 and temporarily moves Building+524; this fixture does
/// not implement either decision. The saved original instructions are in
/// refactor-goal/unit-factory-fresh-critic-native-instructions-20261002.json,
/// exit_object_archive_and_busy_redirect. Whole multi-factory native execution
/// is separate from these control/order and restoration regressions.
fn busy_factory_exit_world() -> Option<(Simulation, RuleSet, InternedId)> {
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    let mut sim = Simulation::with_seed(0x4444_B300);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 50_000, 10,
        ));
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    for (id, cell) in [(1, (6, 6)), (2, (10, 20)), (3, (20, 10))] {
        spawn_structure(&mut sim, &rules, id, "Americans", "GAWEAP", cell.0, cell.1);
    }
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(vec![1, 3, 2]);
    sim.production.set_primary_factory_for_test(1);
    busy_factory_exit_mission(&mut sim, 1, crate::sim::mission::MissionType::Unload);
    for (id, archive) in [(1, (8, 8)), (2, (12, 24)), (3, (24, 14))] {
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_archive_target(Some(crate::sim::combat::TargetKind::Cell(
                archive.0, archive.1,
            )));
    }
    Some((sim, rules, owner))
}

fn busy_factory_exit_mission(
    sim: &mut Simulation,
    building: u64,
    mission: crate::sim::mission::MissionType,
) {
    sim.substrate
        .entities
        .mission_mut_for_test(building)
        .unwrap()
        .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
            current: crate::sim::mission::MissionId::from_known(mission),
            suspended: crate::sim::mission::MissionId::NONE,
            queued: crate::sim::mission::MissionId::NONE,
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 0,
            dispatch_timer: crate::sim::mission::MissionDispatchTimer::at_frame(0),
        });
}

fn busy_factory_exit_product(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    attached: bool,
) -> u64 {
    if !attached {
        arm_build_via(
            sim,
            rules,
            "Americans",
            "MTNK",
            ProductionCategory::Vehicle,
            70,
        );
        assert!(
            sim.production
                .factories_mut()
                .test_arm_ready(owner, ProductionCategory::Vehicle)
        );
        return super::factory_lifecycle::active_entity_id(
            &sim.substrate.entities,
            &sim.production,
            owner,
            ProductionCategory::Vehicle,
        )
        .unwrap();
    }
    let type_id = sim.intern("MTNK");
    let cost = cost_of(
        &sim.interner,
        &sim.houses,
        owner,
        rules.object("MTNK").unwrap(),
        rules,
    );
    sim.production
        .factories_mut_for_test()
        .create_building_factory_for_test(1, owner, ProductionCategory::Vehicle, type_id, 70, cost);
    let product = super::factory_lifecycle::start_active_production(
        sim,
        rules,
        super::factory::FactoryHolder::Building(1),
        type_id,
        &mut crate::sim::world::FrameEffects::default(),
        false,
    )
    .unwrap();
    let factory = sim.production.factories_mut().test_first_mut().unwrap();
    factory.set_progress_for_test(super::PRODUCTION_STEPS);
    factory.set_balance_for_test(0);
    factory.set_suspended_for_test(true);
    product
}

/// Invoke the same ExitObject owner used by the House and Building callers.
/// The return boundary deliberately precedes their successful factory release.
fn busy_factory_exit_attempt(
    sim: &mut Simulation,
    rules: &RuleSet,
    _owner: InternedId,
    product: u64,
) -> Option<u64> {
    (super::production_queue::exit_produced_object(
        sim,
        rules,
        1,
        product,
        (0, 0),
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ) == crate::sim::ai_base_building::BuildingExit::Placed)
        .then_some(product)
}

fn assert_busy_factory_exit_receiver(
    sim: &Simulation,
    rules: &RuleSet,
    product: u64,
    receiver: u64,
) {
    let (producer, producer_hot) = sim.substrate.entities.get_with_hot(receiver).unwrap();
    let producer_status = producer_hot.status();
    let expected = crate::sim::movement::building_exit_coordinate(
        crate::sim::movement::ground_pose::position_world_coord(&producer.position),
        rules.object(sim.resolve(producer.type_ref())).unwrap(),
        || {
            crate::sim::movement::ground_pose::object_get_coords(
                producer,
                producer_status.on_bridge(),
                sim.map.resolved_terrain.as_ref(),
            )
        },
    );
    let (placed, placed_status) = sim.substrate.entities.get_with_status(product).unwrap();
    assert_eq!(
        crate::sim::movement::ground_pose::position_world_coord(&placed.position),
        expected,
        "the existing coordinate owner uses the chosen receiver's supplied pose"
    );
    assert_eq!(placed.archive_target(), producer.archive_target());
    assert!(!placed_status.in_limbo());
    assert_eq!(
        producer_hot.mission().queued().known(),
        Some(crate::sim::mission::MissionType::Unload)
    );
}

/// Ares 3.0 BuildingClass_KickOutUnit_FindAlternateKickout (100415E0, hook
/// 0x4444E2): a guarding NAWEAP, another type with GAWEAP's `Factory=` and
/// `Naval=` that MTNK can be built at, takes the busy factory's product.
#[test]
fn ares_busy_factory_exit_takes_another_type_that_can_build_the_product() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    spawn_structure(&mut sim, &rules, 4, "Americans", "NAWEAP", 20, 20);
    busy_factory_exit_mission(&mut sim, 4, crate::sim::mission::MissionType::Guard);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(vec![1, 4, 3, 2]);
    let product = busy_factory_exit_product(&mut sim, &rules, owner, false);
    assert!(dispatch_production_changes_for_tests(&mut sim, &rules));
    assert_busy_factory_exit_receiver(&sim, &rules, product, 4);
}

#[test]
fn busy_factory_exit_restores_building_attachment_after_success() {
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    let product = busy_factory_exit_product(&mut sim, &rules, owner, true);
    let registry = sim.production.factories().clone();
    let credits = sim.houses[&owner].economy().credits();
    let next_id = sim.next_stable_object_id();
    let (exit, receiver) = super::production_queue::exit_produced_object_with_receiver(
        &mut sim, &rules, 1, product, (0, 0), None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_eq!(exit, crate::sim::ai_base_building::BuildingExit::Placed);
    assert_eq!(receiver, Some(3), "actual alternate, not originally selected factory 1");
    assert_busy_factory_exit_receiver(&sim, &rules, product, 3);
    assert_eq!(*sim.production.factories(), registry);
    assert!(sim.production.factories().building_factory(3).is_none());
    assert_eq!(sim.houses[&owner].economy().credits(), credits);
    assert_eq!(sim.next_stable_object_id(), next_id);
    assert!(sim.production.is_primary_factory(1));
    assert!(!sim.object_placement_scope_active());
}

#[test]
fn busy_factory_exit_failed_chosen_receiver_returns_once_and_restores_attachment() {
    for attached in [false, true] {
        let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
            return;
        };
        let product = busy_factory_exit_product(&mut sim, &rules, owner, attached);
        // Explicit existing Reveal early-refusal control. This tests the
        // caller's failure/restoration ordering, not a native production cause
        // for refusal or an invented ScenarioActive flag. Both later receivers
        // would see the same refusal; their distinct archives witness whether
        // the caller incorrectly attempts another eligible candidate.
        sim.substrate
            .entities
            .status_mut_for_test(product)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(true);
        let registry = sim.production.factories().clone();
        let credits = sim.houses[&owner].economy().credits();
        let next_id = sim.next_stable_object_id();
        let rng = (
            sim.main_rng.logical_state(),
            sim.scenario_rng.logical_state(),
            sim.mapgen_rng.logical_state(),
        );
        let (exit, receiver) = super::production_queue::exit_produced_object_with_receiver(
            &mut sim, &rules, 1, product, (0, 0), None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_ne!(exit, crate::sim::ai_base_building::BuildingExit::Placed);
        assert_eq!(receiver, None, "refusal cannot fabricate a receiver");
        let (held, held_status) = sim.substrate.entities.get_with_status(product).unwrap();
        assert!(held_status.in_limbo());
        assert_eq!(
            held.archive_target(),
            sim.substrate.entities.get(3).unwrap().archive_target(),
            "the first eligible receiver copies its archive before failing; no later receiver runs"
        );
        assert_eq!(*sim.production.factories(), registry);
        assert!(sim.production.factories().building_factory(3).is_none());
        assert_eq!(sim.houses[&owner].economy().credits(), credits);
        assert_eq!(sim.next_stable_object_id(), next_id);
        assert_eq!(
            (
                sim.main_rng.logical_state(),
                sim.scenario_rng.logical_state(),
                sim.mapgen_rng.logical_state()
            ),
            rng
        );
        assert!(!sim.object_placement_scope_active());
    }
}

/// Stock gamemd rows; Ares 100415E0 (hook 0x4444E2) admits other factory
/// types they hold as refused candidates.
#[test]
#[ignore = "slow; CI runs it"]
fn busy_factory_exit_original_rows_compare_receiver_archive_restoration_and_rng() {
    use crate::map::resolved_terrain::ResolvedTerrainGrid;
    use crate::sim::combat::TargetKind;
    use crate::sim::components::DriveCoord;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};
    use crate::sim::movement::ground_pose;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    let data = crate::test_fixture::json("tools/spatial_oracle/anytown_damage/unit_unlimbo.json");
    assert_eq!(data["schema_version"], 1);
    let rows = data["factory_busy_redirect_rows"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    let Some((ini, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let terrain_rules = crate::rules::terrain_rules::TerrainRules::from_ini(&ini);
    let road = terrain_rules.semantics_for_land_type(1).unwrap();
    let int = |value: &Value| i32::try_from(value.as_i64().unwrap()).unwrap();
    let coord = |value: &Value| DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    };
    let archive = |value: &Value| {
        value.as_array().map(|cell| {
            TargetKind::Cell(
                u16::try_from(cell[0].as_u64().unwrap()).unwrap(),
                u16::try_from(cell[1].as_u64().unwrap()).unwrap(),
            )
        })
    };
    let archive_cell = |value: Option<TargetKind>| match value {
        Some(TargetKind::Cell(rx, ry)) => json!([rx, ry]),
        None => Value::Null,
        other => panic!("unmeasured redirect archive {other:?}"),
    };
    let controls = data["factory_exit_coordinate_rows"].as_array().unwrap();
    assert_eq!(controls.len(), 5);
    let busy_controls: Vec<_> = controls
        .iter()
        .filter(|row| row["input"]["route"] == "busy")
        .collect();
    assert_eq!(busy_controls.len(), 2);
    for (row, control) in rows.iter().map(|row| (row, None)).chain(
        busy_controls
            .iter()
            .map(|control| (&control["whole_exit"], Some(*control))),
    ) {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let mut fixture_ini = ini.clone();
        if let Some(control) = control {
            if input["exit_coord_control"] == "constructor_missing" {
                fixture_ini = fixture_ini.without_entry_for_test("GAWEAP", "ExitCoord");
            } else {
                let raw = control["setup"]["exit_coord"]["read_passes"]
                    .as_array()
                    .unwrap()
                    .last()
                    .unwrap()["supplied_section"]["ExitCoord"]
                    .as_str()
                    .unwrap();
                fixture_ini.merge(&IniFile::from_str(&format!("[GAWEAP]\nExitCoord={raw}\n")));
            }
        }
        // Uncontrolled rows read the stock rules other tests share.
        let rules = if control.is_some() {
            let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&fixture_ini, &art).unwrap();
            rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
            rules
        } else {
            crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art().unwrap()
        };
        if let Some(control) = control {
            let exit = rules.object("GAWEAP").unwrap().exit_coord;
            assert_eq!(
                exit.is_none(),
                input["exit_coord_control"] == "constructor_missing"
            );
            let supplied = exit.map_or_else(
                || control["setup"]["exit_coord"]["ctor_exit_coord"].clone(),
                |(x, y, z)| json!([x, y, z]),
            );
            assert_eq!(supplied, control["setup"]["exit_coord"]["final_coord"]);
        }
        let before = &row["before"];
        let after = &row["after"];
        assert_eq!(row["entry"], "0x00443C60");
        assert_eq!(before["counter"], 0, "these callers begin outside scope");
        assert_eq!(
            row["before"]["factory_bytes"],
            row["after"]["factory_bytes"]
        );
        let mut sim = Simulation::with_seed(0);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        // Preserve the packet's real XYZ. The surrounding Road/level4 cells
        // are allocated fixture storage; the native placement cells below
        // supply their actual derived terrain, not a full map-load claim.
        let cells = (0..128)
            .flat_map(|ry| {
                (0..128).map(move |rx| {
                    let mut cell =
                        crate::sim::world::common_raw_test_terrain_cell(rx, ry, 4, false);
                    cell.land_type = 1;
                    cell.speed_costs = road.speed_costs;
                    cell.base_speed_costs = road.speed_costs;
                    cell
                })
            })
            .collect();
        sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(128, 128, cells));
        let placement_cells = row["placement_cells_before"].as_object().unwrap();
        assert_eq!(placement_cells.len(), if control.is_some() { 4 } else { 3 });
        for native in placement_cells.values() {
            let rx = native["coord"][0].as_u64().unwrap() as u16;
            let ry = native["coord"][1].as_u64().unwrap() as u16;
            let land = native["land"].as_u64().unwrap() as u8;
            let semantics = terrain_rules.semantics_for_land_type(land).unwrap();
            let target = sim
                .map
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(rx, ry)
                .unwrap();
            target.level = native["level"].as_u64().unwrap() as u8;
            target.slope_type = native["slope"].as_u64().unwrap() as u8;
            target.land_type = land;
            target.zone_type = native["zone_type"].as_u64().unwrap() as u8;
            target.speed_costs = semantics.speed_costs;
            target.base_speed_costs = semantics.speed_costs;
            target.final_tile_index = int(&native["tile"]);
            target.final_sub_tile = native["subtile"].as_u64().unwrap() as u8;
            target.bridge_facts.raw_flags = native["flags"].as_u64().unwrap() as u32;
            assert_eq!(
                target.bridge_facts.raw_flags & 0x100,
                0,
                "{name}: these three measured placement cells have no bridge"
            );
        }
        sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
            base: 0,
            off_fc: -128,
            off_100: -128,
            off_104: 256,
            off_108: 256,
        }));
        sim.session.set_map_width_for_test(128);
        sim.session.set_map_height_for_test(128);
        sim.session
            .set_binary_frame_for_test(before["product"]["frame"].as_u64().unwrap() as u32);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                int(&before["actual_game_mode"]) != 0,
            ),
        );
        let owner = sim.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 50_000, 10,
            ));
        let mut labels = BTreeMap::new();
        let mut producer_types = vec![("source", input["producer_type"].as_str().unwrap())];
        producer_types.extend(
            input["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .map(|candidate| {
                    (
                        candidate["label"].as_str().unwrap(),
                        candidate["type"].as_str().unwrap(),
                    )
                }),
        );
        for (label, type_name) in &producer_types {
            let native = &before["producers"][label];
            let id = sim
                .construct_object_limbo_at_height(
                    type_name,
                    "Americans",
                    0,
                    0,
                    0,
                    0,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            assert!(labels.insert(*label, id).is_none());
            let (entity, mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
            entity.position.put_location(coord(&native["xyz"]));
            entity.set_archive_target(archive(&native["archive_cell"]));
            mission.apply_test_fixture(MissionTestFixture {
                current: MissionId::from_raw(int(&native["current"])),
                suspended: MissionId::NONE,
                queued: MissionId::from_raw(int(&native["queued"])),
                movement_bypass_latch: 0,
                handler_state: native["status"].as_u64().unwrap() as u32,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::at_frame(sim.session.binary_frame()),
            });
        }
        assert_eq!(
            labels["source"], 1,
            "existing queue fixture source identity"
        );
        let order = input["house_order"]
            .as_array()
            .unwrap()
            .iter()
            .map(|label| labels[label.as_str().unwrap()])
            .collect();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .base_projection_mut()
            .replace_buildings_for_test(order);
        sim.production
            .set_primary_factory_for_test(labels["source"]);
        let source_attached = before["producers"]["source"]["attachment"] != "0x0";
        assert_eq!(source_attached, input["source_attachment"] == "Building");
        let product = busy_factory_exit_product(&mut sim, &rules, owner, source_attached);
        let type_id = sim.intern("MTNK");
        let cost = cost_of(
            &sim.interner,
            &sim.houses,
            owner,
            rules.object("MTNK").unwrap(),
            &rules,
        );
        for (label, _) in &producer_types {
            if *label != "source" && before["producers"][label]["attachment"] != "0x0" {
                sim.production
                    .factories_mut_for_test()
                    .create_building_factory_for_test(
                        labels[label],
                        owner,
                        ProductionCategory::Vehicle,
                        type_id,
                        90 + labels[label],
                        cost,
                    );
            }
        }
        let (actor, mut actor_hot) = sim
            .substrate
            .entities
            .hot_slot_mut_for_test(product)
            .unwrap();
        actor
            .position
            .put_location(coord(&before["product"]["position"]));
        actor.set_archive_target(archive(&before["product_archive_cell"]));
        actor_hot.mission_mut().apply_test_fixture(MissionTestFixture {
            current: MissionId::from_raw(int(&before["product"]["mission"])),
            suspended: MissionId::NONE,
            queued: MissionId::from_raw(int(&before["product"]["queued"])),
            movement_bypass_latch: 0,
            handler_state: before["product"]["status"].as_u64().unwrap() as u32,
            mission_start_frame: 0,
            ai_counter: before["product"]["mission_visit_count"].as_u64().unwrap() as u32,
            dispatch_timer: MissionDispatchTimer::from_raw(
                int(&before["product"]["dispatch"][0]),
                int(&before["product"]["dispatch"][1]),
            ),
        });
        if before["scenario_active"] == 0 {
            // Native executes Object5F4EC0's actual ScenarioActive refusal.
            // Rust has no ScenarioActive owner: use its represented early
            // Reveal refusal solely to compare caller selection, archive,
            // delayed result, restoration and RNG. Mark/lifecycle parity for
            // this different refusal cause is explicitly excluded.
            assert_eq!(before["product"]["marked"], 0);
            actor_hot
                .status_mut()
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(true);
        }
        // Native before is post-constructor. Import that declared boundary;
        // this compares ExitObject, not Factory construction/charge or release.
        sim.main_rng = serde_json::from_value(row["rng_before"]["main"].clone()).unwrap();
        sim.scenario_rng = serde_json::from_value(row["rng_before"]["scenario"].clone()).unwrap();
        sim.mapgen_rng = serde_json::from_value(row["rng_before"]["mapgen"].clone()).unwrap();
        let registry = sim.production.factories().clone();
        let credits = sim.houses[&owner].economy().credits();
        let next_id = sim.next_stable_object_id();
        for (label, id) in &labels {
            assert_eq!(
                json!(
                    sim.substrate
                        .entities
                        .mission(*id)
                        .unwrap()
                        .effective()
                        .raw()
                ),
                row["effective_before"][label],
                "{name}: supplied effective mission for {label}"
            );
        }
        for (stream, rng) in [
            ("main", sim.main_rng.native_state_hex()),
            ("scenario", sim.scenario_rng.native_state_hex()),
            ("mapgen", sim.mapgen_rng.native_state_hex()),
        ] {
            assert!(
                rng == row["rng_pair"][stream]["before_hex"].as_str().unwrap(),
                "{name}: complete native {stream} caller RNG"
            );
        }
        let result = busy_factory_exit_attempt(&mut sim, &rules, owner, product);
        // The original returns 0 for a refused Unlimbo, 1 for a held exit,
        // and 2 for delivery. This caller's Option reports delivery only.
        assert!(matches!(row["returned_eax"].as_u64(), Some(0..=2)));
        assert_eq!(
            result,
            (row["returned_eax"] == 2).then_some(product),
            "{name}"
        );
        let placed = sim.substrate.entities.get(product).unwrap();
        let actual_archive = archive_cell(placed.archive_target());
        assert_eq!(
            actual_archive, after["product_archive_cell"],
            "{name}: archive"
        );
        // Distinct original Cell archives witness the recursive receiver even
        // when placement fails. This does not reimplement its eligibility.
        let archive_witnesses: Vec<_> = producer_types
            .iter()
            .filter(|(label, _)| before["producers"][label]["archive_cell"] == actual_archive)
            .map(|(label, _)| *label)
            .collect();
        assert_eq!(
            archive_witnesses.len(),
            1,
            "{name}: unique receiver witness"
        );
        let receiver = archive_witnesses[0];
        let recursive_receiver = (receiver != "source").then_some(receiver);
        assert_eq!(
            json!(recursive_receiver),
            row["selected_receiver"],
            "{name}: first receiver"
        );
        assert_eq!(
            row["recursive_return_eax"].as_array().unwrap().len(),
            usize::from(recursive_receiver.is_some()),
            "{name}: original nested call count"
        );
        if result.is_some() {
            assert_eq!(placed.seldom.radio_contacts.slot(0), Some(labels[receiver]));
        }
        let location = ground_pose::position_world_coord(&placed.position);
        assert_eq!(
            json!([location.x, location.y, location.z]),
            after["product"]["position"],
            "{name}: original placement XYZ"
        );
        if let Some(control) = control {
            let cell = &control["actual_cell"]["coord"];
            let (rx, ry) = (
                cell[0].as_u64().unwrap() as u16,
                cell[1].as_u64().unwrap() as u16,
            );
            assert_eq!(json!([placed.position.rx(), placed.position.ry()]), *cell);
            let plane = &control["actual_cell"]["plane_after"];
            assert_eq!(
                json!(sim.substrate.raw_cell_occupation.ground_bits(rx, ry)),
                plane[2]
            );
            assert_eq!(
                json!(sim.substrate.raw_cell_occupation.deck_bits(rx, ry)),
                plane[3]
            );
        }
        assert_eq!(
            *sim.production.factories(),
            registry,
            "{name}: same Factory values"
        );
        assert_eq!(sim.houses[&owner].economy().credits(), credits);
        assert_eq!(sim.next_stable_object_id(), next_id);
        assert!(sim.production.is_primary_factory(labels["source"]));
        for (label, id) in &labels {
            let (entity, hot) = sim.substrate.entities.get_with_hot(*id).unwrap();
            let mission = hot.mission();
            let native = &after["producers"][label];
            assert_eq!(
                native["attachment"],
                before["producers"][label]["attachment"]
            );
            assert_eq!(
                sim.production.factories().building_factory(*id).is_some(),
                native["attachment"] != "0x0",
                "{name}: restored attachment for {label}"
            );
            assert_eq!(
                archive_cell(entity.archive_target()),
                native["archive_cell"]
            );
            assert_eq!(json!(mission.current().raw()), native["current"]);
            assert_eq!(json!(mission.queued().raw()), native["queued"]);
            assert_eq!(
                json!(mission.effective().raw()),
                row["effective_after"][label]
            );
        }
        assert_eq!(after["counter"], before["counter"]);
        assert!(!sim.object_placement_scope_active());
        for (stream, rng) in [
            ("main", sim.main_rng.native_state_hex()),
            ("scenario", sim.scenario_rng.native_state_hex()),
            ("mapgen", sim.mapgen_rng.native_state_hex()),
        ] {
            assert!(
                rng == row["rng_pair"][stream]["after_hex"].as_str().unwrap(),
                "{name}: complete native {stream} return RNG"
            );
        }
    }
}

fn ready_infantry_prefix_world(
    rules: &RuleSet,
) -> (Simulation, InternedId, crate::sim::command::CommandEnvelope) {
    let mut sim = Simulation::with_seed(0xFAC7_0003);
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 14, 14);
    let owner = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(owner));
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(owner, ProductionCategory::Infantry)
    );
    // This unrelated future event belongs to the scheduler throughout both
    // frames; admitting the prefix must not drain or retime it.
    let future = crate::sim::command::CommandEnvelope::new(
        owner,
        9,
        crate::sim::command::Command::Stop { entity_id: 999 },
    );
    sim.queue_command(future.clone());
    (sim, owner, future)
}

fn phobos_barracks_exit_cell_rules(exit_cell: &str) -> RuleSet {
    let ini = format!(
        "[Countries]\n0=Americans\n[InfantryTypes]\n0=E1\n\
         [VehicleTypes]\n0=MTNK\n[AircraftTypes]\n[BuildingTypes]\n0=GAPILE\n\
         [E1]\nCost=200\nStrength=100\nSpeed=4\nTechLevel=1\nOwner=Americans\n\
         [MTNK]\nCost=700\nStrength=300\nSpeed=6\nTechLevel=1\nOwner=Americans\n\
         [GAPILE]\nOwner=Americans\nFactory=InfantryType\nGDIBarracks=yes\n\
         BarracksExitCell={exit_cell}\n"
    );
    RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&ini),
        &IniFile::from_str("[GAPILE]\nFoundation=1x1\n"),
    )
    .expect("barracks exit cell rules")
}

fn dock_cell_for_infantry(
    sim: &Simulation,
    rules: &RuleSet,
    product: u64,
    offered: (i16, i16),
) -> Option<(u16, u16)> {
    crate::sim::docking::building_dock::building_dock_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        1,
        product,
        offered,
        rules,
    )
}

#[test]
fn phobos_barracks_exit_cell_replaces_the_stock_preferred_cells() {
    let rules = phobos_barracks_exit_cell_rules("1,0");
    let (sim, _, _) = ready_infantry_prefix_world(&rules);
    let owner = sim.interner.get("Americans").unwrap();
    let product = super::factory_lifecycle::active_entity_id(
        &sim.substrate.entities,
        &sim.production,
        owner,
        ProductionCategory::Infantry,
    )
    .expect("the armed E1");
    assert_eq!(
        dock_cell_for_infantry(&sim, &rules, product, (0, 0)),
        Some((15, 14)),
        "BarracksExitCell=1,0 selects nw + (1,0), not the GDIBarracks (1,2) cell"
    );
}

#[test]
fn refused_phobos_barracks_exit_cell_skips_the_stock_flag_cells() {
    // The building occupies its own cell, so the authored (0,0) offset is
    // refused. The stock GDIBarracks cell (15,16) is clear, but Phobos'
    // hook resumes after all three flag tests; the offered cell wins.
    let rules = phobos_barracks_exit_cell_rules("0,0");
    let (sim, _, _) = ready_infantry_prefix_world(&rules);
    let owner = sim.interner.get("Americans").unwrap();
    let product = super::factory_lifecycle::active_entity_id(
        &sim.substrate.entities,
        &sim.production,
        owner,
        ProductionCategory::Infantry,
    )
    .expect("the armed E1");
    assert_eq!(
        dock_cell_for_infantry(&sim, &rules, product, (14, 16)),
        Some((14, 16)),
        "a refused custom cell must not fall back to GDIBarracks"
    );
}

#[test]
fn phobos_off_keeps_the_stock_flag_cells() {
    let mut rules = phobos_barracks_exit_cell_rules("1,0");
    rules.set_phobos_for_test(false);
    assert!(!rules.phobos());
    let (sim, _, _) = ready_infantry_prefix_world(&rules);
    let owner = sim.interner.get("Americans").unwrap();
    let product = super::factory_lifecycle::active_entity_id(
        &sim.substrate.entities,
        &sim.production,
        owner,
        ProductionCategory::Infantry,
    )
    .expect("the armed E1");
    assert_eq!(
        dock_cell_for_infantry(&sim, &rules, product, (0, 0)),
        Some((15, 16)),
        "with Phobos off the GDIBarracks cell still wins over BarracksExitCell"
    );
}

#[test]
fn full_local_outlist_drops_strip_place_and_replay_keeps_it_dropped() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::{FrameEffects, TickLane};

    let rules = factory_constructor_rules();
    let (mut live, owner, future) = ready_infantry_prefix_world(&rules);
    let held = live
        .production
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap()
        .object
        .unwrap()
        .entity_id
        .unwrap();
    let free = live.available_local_command_slots();
    let stop = CommandEnvelope::new(owner, 0, Command::Stop { entity_id: 999 });
    assert!(live.issue_local_commands(std::iter::repeat_n(stop, free)));
    // The app's pre-Logic drain must not free any of the local slots.
    let due = live.take_due_commands();
    assert!(due.is_empty());
    assert!(!live.issue_local_command(CommandEnvelope::new(
        owner,
        0,
        Command::LiveGameSpeed { speed: 6 },
    )));

    // Pending local occupancy is part of the save, not a transient counter.
    let saved = crate::util::save_codec::serialize(&live).unwrap();
    let mut loaded: Simulation = crate::util::save_codec::deserialize(&saved).unwrap();
    assert_eq!(
        loaded.pending_command_snapshot(),
        live.pending_command_snapshot()
    );
    assert!(!loaded.issue_local_command(CommandEnvelope::new(
        owner,
        0,
        Command::LiveGameSpeed { speed: 6 },
    )));

    let visits = live.production.factories().strip_visits_for_test(owner);
    let clears = std::cell::Cell::new(0);
    let mut clear = |_| clears.set(clears.get() + 1);
    let mut before_logic = |_: &Simulation| {
        assert_eq!(
            clears.get(),
            1,
            "request clear precedes the save boundary even after rejected append"
        )
    };
    let mut output = live
        .advance_app_frame(
            &due,
            &rules,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default()
                .with_production_strip(&visits)
                .with_production_request_cleared(&mut clear)
                .with_before_logic(&mut before_logic),
        )
        .unwrap();
    let admitted = output.take_admitted_commands();
    assert_eq!(admitted.len(), free + 1);
    assert_eq!(admitted[0], future);
    assert!(
        admitted[1..]
            .iter()
            .all(|command| matches!(command.payload, Command::Stop { .. }))
    );
    assert!(live.substrate.entities.in_limbo(held));
    assert_eq!(live.pending_command_snapshot(), [future.clone()]);

    // Playback has no saturated local queue. The recorded admitted batch
    // nevertheless excludes PLACE, so regenerating Strip cannot invent it.
    let recorded = serde_json::to_vec(&admitted).unwrap();
    let admitted: Vec<CommandEnvelope> = serde_json::from_slice(&recorded).unwrap();
    let (mut replay, _, _) = ready_infantry_prefix_world(&rules);
    let due = replay.take_due_replay_commands(admitted.clone());
    let mut replay_output = replay
        .advance_app_frame(
            &due,
            &rules,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default().with_production_strip(&visits),
        )
        .unwrap();
    assert_eq!(replay_output.take_admitted_commands(), admitted);
    assert_eq!(replay_output.tick.state_hash, output.tick.state_hash);
    assert!(replay.substrate.entities.in_limbo(held));

    // Strip consumed its completion link even though append failed. It must
    // not retry that PLACE after the next transfer reopens the local queue.
    for (sim, playback) in [(&mut live, false), (&mut replay, true)] {
        let due = if playback {
            sim.take_due_replay_commands([])
        } else {
            sim.take_due_commands()
        };
        let mut next = sim
            .advance_app_frame(
                &due,
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default().with_production_strip(&visits),
            )
            .unwrap();
        assert!(next.take_admitted_commands().is_empty());
        assert!(sim.substrate.entities.in_limbo(held));
        assert_eq!(sim.pending_command_snapshot(), [future.clone()]);
    }
}

/// Original Factory4C9C70 constructs GAPOWR750/sample544=0 in limbo.
/// Abandon4C9FF0 -> scalar459F20 -> Building43BCF0 runs under A8E7AC=1;
/// 43BF11 dirties power alone, with no UnInit/loss/deferred deletion or RNG.
/// Source: building_death_anims constructed-cancel original controls,
/// active gamemd.
#[test]
fn cancelled_constructor_building_runs_shared_destructor_without_uninit() {
    use crate::sim::power_system::PowerState;
    use serde_json::{Value, json};

    // Retained physical scenario layers, parsed by the production reader.
    let corpus: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/building_death_anims_limbo_cancel.json",
    ))
    .unwrap();
    let mut ini = IniFile::from_str("[BuildingTypes]\n0=GAPOWR\n[VehicleTypes]\n0=MTNK\n");
    for layer in corpus["death_layers"].as_array().unwrap() {
        if let Some(sections) = layer["physical_input_sections"].as_object() {
            let mut text = String::new();
            for (section, keys) in sections {
                if let Some(keys) = keys.as_object() {
                    text.push_str(&format!("[{section}]\n"));
                    for (key, value) in keys {
                        text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
                    }
                }
            }
            ini.merge(&IniFile::from_str(&text));
        }
    }
    let rules = RuleSet::from_ini(&ini).unwrap();
    assert_eq!(corpus["controls"].as_array().unwrap().len(), 5);
    for control in corpus["controls"].as_array().unwrap() {
        let cancellation = control["boundaries"].as_array().unwrap().last().unwrap();
        let before = &cancellation["before"];
        let after = &cancellation["after"];
        let mut sim = Simulation::with_seed(control["input"]["seed"].as_u64().unwrap());
        let owner = sim.intern("Americans");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                owner,
                0,
                None,
                control["input"]["owner_human"].as_bool().unwrap(),
                5000,
                10,
            ));
        arm_build_via(
            &mut sim,
            &rules,
            "Americans",
            "GAPOWR",
            ProductionCategory::Building,
            0,
        );
        let object = sim
            .production
            .factories()
            .view(owner, ProductionCategory::Building)
            .unwrap()
            .object
            .unwrap()
            .entity_id
            .unwrap();
        let (building, building_core) = sim.substrate.entities.get_with_core(object).unwrap();
        let building_status = building_core.status();
        let ctor = control["boundaries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|boundary| boundary["label"] == "held_ctor_complete_gapowr")
            .unwrap();
        assert_eq!(
            i64::from(building_core.health().current()),
            ctor["state"]["building"]["health"].as_i64().unwrap()
        );
        assert_eq!(
            i64::from(building.building_power_health_sample().unwrap()),
            ctor["state"]["building"]["sampled_health"]
                .as_i64()
                .unwrap()
        );
        assert!(building_status.in_limbo() && !building_status.cell_marked());
        assert!(!sim.in_logic_vector(building.stable_id()));
        if control["input"]["equal_sample_control"] == true {
            // Same isolated health-sampling rung as the native equality control;
            // a held product receives no normal AI turn.
            Simulation::sample_building_health_for_house_update(
                &mut sim.substrate,
                &sim.houses,
                &mut sim.power_states,
                object,
            );
        }
        let observer = if control["input"]["targeted_observer_control"] == true {
            // Explicit callback prior, not player acquisition of a limbo target.
            // Only matching Target, active45 timer and constructor Techno state
            // are required by the compared expiry arm; Unlimbo is not compared.
            let observer = sim
                .construct_object_limbo_at_height(
                    "MTNK",
                    "Americans",
                    10,
                    11,
                    0,
                    0,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            sim.assign_target_represented(
                observer,
                Some(crate::sim::combat::TargetKind::Entity(object)),
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
            Some(observer)
        } else {
            None
        };
        assert_eq!(
            i64::from(
                sim.substrate
                    .entities
                    .get(object)
                    .unwrap()
                    .building_power_health_sample()
                    .unwrap()
            ),
            before["building"]["sampled_health"].as_i64().unwrap()
        );
        let mut state = serde_json::to_value(PowerState::default()).unwrap();
        state["power_dirty"] = json!(before["house"]["dirty"][0] == 1);
        state["radar_dirty"] = json!(before["house"]["dirty"][1] == 1);
        sim.power_states
            .map_mut_for_test()
            .insert(owner, serde_json::from_value(state).unwrap());
        // The native reader fixture also has an admitted plant and MTNK. Adopt
        // its declared pre-cancel full cursors; their construction is outside
        // this selected-field cancellation comparison.
        sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(before["rng"]["scenario"].as_str().unwrap());
        sim.main_rng =
            SimRng::from_native_state_hex_for_test(before["rng"]["main"].as_str().unwrap());
        sim.mapgen_rng =
            SimRng::from_native_state_hex_for_test(before["rng"]["mapgen"].as_str().unwrap());
        sim.session
            .set_binary_frame_for_test(before["frame"].as_u64().unwrap() as u32);

        assert!(cancel_production_for_owner(
            &mut sim,
            &rules,
            "Americans",
            crate::sim::production::ProductionCancellation::Type {
                type_id: "GAPOWR".into(),
                naval: false
            },
            false,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        assert!(sim.substrate.entities.get(object).is_none());
        let state = serde_json::to_value(&sim.power_states[&owner]).unwrap();
        assert_eq!(
            state["power_dirty"],
            after["house"]["dirty"][0] == 1,
            "43BF11 unsampled/equal ctor health"
        );
        assert_eq!(
            state["radar_dirty"],
            after["house"]["dirty"][1] == 1,
            "destructor preserves radar dirty"
        );
        assert_eq!(sim.houses[&owner].tracking().buildings(), 0);
        assert_eq!(sim.houses[&owner].stats().units_lost(), 0);
        assert_eq!(sim.houses[&owner].stats().buildings_lost(), 0);
        assert!(sim.substrate.pending_delete.is_empty());
        assert!(!sim.object_placement_scope_active());
        for (name, rng) in [
            ("scenario", sim.scenario_rng.native_state_hex()),
            ("main", sim.main_rng.native_state_hex()),
            ("mapgen", sim.mapgen_rng.native_state_hex()),
        ] {
            assert_eq!(
                rng,
                after["rng"][name].as_str().unwrap(),
                "cancel full {name} state"
            );
        }
        if let Some(observer) = observer {
            let actor = sim.substrate.entities.get(observer).unwrap();
            assert!(
                sim.substrate.entities.attack_target_of(observer).is_none(),
                "43BD67 expiry clears Target"
            );
            let passive = sim
                .substrate
                .entities
                .passive_scan(actor.stable_id())
                .unwrap();
            assert_eq!(
                [
                    i64::from(passive.timer().start_frame()),
                    i64::from(passive.timer().duration())
                ],
                [
                    after["observer"]["passive_scan_timer"][0].as_i64().unwrap(),
                    after["observer"]["passive_scan_timer"][2].as_i64().unwrap()
                ],
                "A8E7AC preserves the active passive scan timer"
            );
        }
        assert!(sim.sound_events.iter().any(|event| matches!(event,
        SimSoundEvent::ObjectSoundReleased { owner } if *owner == object)));
    }
}

fn hold_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Americans\n1=Alliance\n2=Russians\n3=Soviet\n[General]\nMaximumQueuedObjects=2\n\
         [InfantryTypes]\n\
         [VehicleTypes]\n0=MTNK\n1=AMCV\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=GAWEAP\n\
         [MTNK]\nCost=700\nStrength=300\nSpeed=6\nTechLevel=1\nOwner=Americans\n\
         [AMCV]\nCost=3000\nStrength=1000\nSpeed=4\nTechLevel=1\nOwner=Americans\nBuildLimit=1\n\
         [GAWEAP]\nOwner=Americans\nFactory=UnitType\n",
    ))
    .expect("hold rules")
}

/// A funded American house with a war factory, for the hold and queue-cap tests.
fn hold_world() -> (Simulation, RuleSet, InternedId) {
    let rules = hold_rules();
    let mut sim = Simulation::new();
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 10, 10);
    super::house_for_test(&mut sim.interner, &mut sim.houses, "Americans")
        .economy_mut()
        .set_credits_for_test(50_000);
    let owner = sim.interner.intern("Americans");
    (sim, rules, owner)
}

/// A PRODUCE resumes a held build even at its type's build limit: the held build
/// counts toward the limit, and `CanBuild(type, 1, 1)` passes a type one of the
/// house's factories holds (`0x004F8348`). The build start (`0x004C9EA0`)
/// restarts the rate from the resume frame and queues nothing.
#[test]
fn a_held_build_at_its_build_limit_resumes_on_produce() {
    let (mut sim, rules, owner) = hold_world();
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "AMCV",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(suspend_production(
        &sim.interner,
        &mut sim.production,
        &sim.session,
        "Americans",
        ProductionCategory::Vehicle
    ));
    // The factory is already stopped, so a second hold is refused (0x004C9E60).
    assert!(!suspend_production(
        &sim.interner,
        &mut sim.production,
        &sim.session,
        "Americans",
        ProductionCategory::Vehicle
    ));
    assert_eq!(
        queue_view_for_owner(&sim, &rules, "Americans")[0].state,
        BuildQueueState::Paused
    );
    let option = super::production_tech::build_option_for_owner(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        &sim.ext_modules,
        &rules,
        sim.interner.get("Americans"),
        "AMCV",
    )
    .expect("the type stays listed");
    assert_eq!(
        option.reason,
        Some(super::BuildDisabledReason::AtBuildLimit)
    );

    sim.session.set_binary_frame_for_test(300);
    assert!(
        enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "AMCV",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    let factory = sim
        .production
        .factories_mut()
        .test_factory_mut(owner, ProductionCategory::Vehicle)
        .unwrap();
    assert!(!factory.suspended());
    assert!(factory.step_rate_frames() > 0);
    assert_eq!(
        *factory.step_timer(),
        CdTimer::started(300, i32::from(factory.step_rate_frames()))
    );
    assert!(factory.queue().is_empty(), "a resume queues nothing");
    assert_eq!(
        queue_view_for_owner(&sim, &rules, "Americans")[0].state,
        BuildQueueState::Building
    );
    // Running, the build no longer passes the limit: StartProduction refuses
    // the append (CheckBuildLimit, 0x004C9CEA) and scolds the house's player.
    assert!(
        !enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "AMCV",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(sim.sound_events.iter().any(|event| {
        matches!(event, SimSoundEvent::ProductionRefused { owner: refused } if *refused == owner)
    }));
}

/// ExitObject's generic arm (`0x00444638..0x00444984`), here for retail
/// GAWEAP without its `WeaponsFactory=` key. The object leaves inside the
/// producer at its dock Cell, queues Move and takes that Cell as its
/// destination. The arm never reads the producer's rally (`+0x218`) and
/// makes no radio contact. A computer owner also queues Area_Guard, and its
/// House500200 post draws Scenario RNG and becomes the archive.
#[test]
#[ignore = "slow; CI runs it"]
fn a_producer_without_weapons_factory_takes_the_generic_exit_arm() {
    use super::production_spawn::{ExitArm, exit_arm};
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::MissionType;

    let Some((ini, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let ini = ini.without_entry_for_test("GAWEAP", "WeaponsFactory");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
    let gaweap = rules.object("GAWEAP").unwrap();
    assert_eq!(exit_arm(gaweap), ExitArm::Generic);
    let (width, height) = gaweap.foundation.dimensions();
    for human in [true, false] {
        let mut sim = Simulation::with_seed(0x4446_3800);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, human, 50_000, 10);
        house.set_base_center_for_test(Some((20, 20)));
        sim.houses.register(house);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        spawn_structure(&mut sim, &rules, 1, "Americans", "GAWEAP", 12, 12);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .set_archive_target(Some(TargetKind::Cell(24, 24)));
        arm_build_via(
            &mut sim,
            &rules,
            "Americans",
            "MTNK",
            ProductionCategory::Vehicle,
            70,
        );
        assert!(
            sim.production
                .factories_mut()
                .test_arm_ready(owner, ProductionCategory::Vehicle)
        );
        let product = super::factory_lifecycle::active_entity_id(
            &sim.substrate.entities,
            &sim.production,
            owner,
            ProductionCategory::Vehicle,
        )
        .unwrap();
        let dock = crate::sim::docking::building_dock::building_dock_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.substrate.slave_managers,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            1,
            product,
            (0, 0),
            &rules,
        )
        .expect("a free dock Cell");
        let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
        assert_eq!(
            super::production_queue::exit_produced_object(
                &mut sim,
                &rules,
                1,
                product,
                (0, 0),
                None,
                &mut crate::sim::world::FrameEffects::default(),
            ),
            crate::sim::ai_base_building::BuildingExit::Placed,
            "human {human}"
        );
        let (unit, unit_hot) = sim.substrate.entities.get_with_hot(product).unwrap();
        assert!(!unit_hot.status().in_limbo());
        let at = (unit.position.rx(), unit.position.ry());
        assert!(
            (12..12 + width).contains(&at.0) && (12..12 + height).contains(&at.1),
            "{at:?} lies inside the producer"
        );
        assert_eq!(
            unit.navigation.nav_com(),
            Some(NavTargetRef::cell(dock.0, dock.1))
        );
        assert!(!unit.has_live_contact_with(1));
        assert_eq!(unit.seldom.tether.partner(), None);
        if human {
            assert_eq!(unit_hot.mission().queued().known(), Some(MissionType::Move));
            assert_eq!(unit.archive_target(), None);
            assert_eq!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng
            );
        } else {
            assert_eq!(
                unit_hot.mission().queued().known(),
                Some(MissionType::AreaGuard)
            );
            assert!(
                matches!(unit.archive_target(), Some(TargetKind::Cell(..))),
                "{:?}",
                unit.archive_target()
            );
            assert_ne!(
                unit.archive_target(),
                Some(TargetKind::Cell(24, 24)),
                "the post, not the producer's rally"
            );
            assert_ne!(
                rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
                rng,
                "House500200 draws its post"
            );
        }
    }
}

/// Local Strip6A8DC6 consumes only its validated Factory references. Actual
/// completed-object facts, not a stale cameo's type, select EventCtor4C6AE0.
#[test]
fn local_strip_raw_place_preserves_remote_change_and_shared_hash() {
    use crate::sim::command::PlaceRecord;
    use crate::sim::world::FrameEffects;
    let rules = factory_constructor_rules();
    let (mut sim, owner, _) = ready_infantry_prefix_world(&rules);
    spawn_structure(&mut sim, &rules, 9, "Russians", "GAPILE", 28, 28);
    let remote = sim.interner.get("Russians").unwrap();
    arm_build_via(
        &mut sim,
        &rules,
        "Russians",
        "E1",
        ProductionCategory::Infantry,
        99,
    );
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(remote, ProductionCategory::Infantry)
    );
    let hash = sim.state_hash();
    super::publish_production_changes(&mut sim, &rules, &mut FrameEffects::default());
    assert!(
        sim.network_command_queues()
            .local_records()
            .unwrap()
            .is_empty(),
        "no inferred local strip"
    );
    let mut local = sim.production.factories().strip_visits_for_test(owner)[0];
    local.type_id = sim.interner.get("E2").unwrap(); // A retained older cameo may share this Factory.
    let mut stale = local;
    stale.construction_order = stale.construction_order.wrapping_add(1);
    let visits = [stale, local, local];
    let cleared = std::cell::RefCell::new(Vec::new());
    let mut clear = |id| cleared.borrow_mut().push(id);
    super::publish_production_changes(
        &mut sim,
        &rules,
        &mut FrameEffects::default()
            .with_production_strip(&visits)
            .with_production_request_cleared(&mut clear),
    );
    assert_eq!(
        *cleared.borrow(),
        [local.category.build_type(local.type_id)]
    );
    let raw = sim.network_command_queues().local_records().unwrap()[0].clone();
    let place = PlaceRecord::decode(&raw).unwrap();
    assert_eq!(
        (
            place.house_id,
            place.frame,
            place.rtti,
            place.type_index,
            place.naval,
            (place.x, place.y)
        ),
        (0, 0, 15, -1, 0, (0, 0))
    );
    assert_eq!(sim.network_command_queues().local_len(), 1);
    assert_eq!(
        sim.state_hash(),
        hash,
        "local notification latches are not shared gameplay state"
    );
    sim.session.set_current_house_for_test(Some(remote));
    let remote_visits = sim.production.factories().strip_visits_for_test(remote);
    super::publish_production_changes(
        &mut sim,
        &rules,
        &mut FrameEffects::default().with_production_strip(&remote_visits),
    );
    let records = sim
        .network_command_queues()
        .local_records()
        .unwrap()
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(
        records.len(),
        2,
        "the remote change was untouched by local publication"
    );
    assert_eq!(PlaceRecord::decode(&records[1]).unwrap().house_id, 1);
    assert_eq!(sim.state_hash(), hash);
}

/// CLEG moves as in the original RULESMD.INI: `Teleporter=` and the Teleport
/// locomotor.
const CHRONO_EXIT_RULES: &str = "\
[Countries]
0=Americans
1=Russians
[InfantryTypes]
0=CLEG
1=E1
[VehicleTypes]
0=MTNK
[AircraftTypes]
[BuildingTypes]
0=GAPILE
[CLEG]
Strength=125
Speed=5
Owner=Americans
Teleporter=yes
SpeedType=Foot
MovementZone=Infantry
Locomotor={4A582747-9839-11d1-B709-00A024DDAFD1}
[E1]
Strength=125
Speed=4
Owner=Americans,Russians
SpeedType=Foot
MovementZone=Infantry
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
[MTNK]
Strength=300
Speed=6
ROT=5
Owner=Americans,Russians
SpeedType=Track
MovementZone=Normal
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
[GAPILE]
Strength=500
Owner=Americans
Factory=InfantryType
GDIBarracks=yes
";

const CHRONO_EXIT_RALLY: (u16, u16) = (18, 14);

/// A human player's barracks (id 1) with its rally point set.
fn chrono_exit_world() -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(CHRONO_EXIT_RULES)).expect("rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x7181);
    sim.set_input_delay_ticks(0);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    spawn_structure(&mut sim, &rules, 1, "Americans", "GAPILE", 12, 12);
    let (x, y) = CHRONO_EXIT_RALLY;
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .set_archive_target(Some(crate::sim::combat::TargetKind::Cell(x, y)));
    (sim, rules)
}

fn chrono_exit_occupant(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str) -> u64 {
    let (x, y) = CHRONO_EXIT_RALLY;
    sim.spawn_object(kind, owner, x, y, 0, rules)
        .expect("occupant")
}

fn chrono_exit_product(sim: &mut Simulation, rules: &RuleSet, kind: &str) -> u64 {
    let effects = &mut crate::sim::world::FrameEffects::default();
    let id = sim
        .construct_resolved_object_limbo_at_height(
            rules.object(kind).unwrap(),
            "Americans",
            0,
            0,
            0,
            0,
            rules,
            effects,
        )
        .expect("product");
    assert_eq!(
        super::production_queue::exit_produced_object(sim, rules, 1, id, (0, 0), None, effects),
        crate::sim::ai_base_building::BuildingExit::Placed
    );
    id
}

fn chrono_exit_cell(sim: &Simulation, id: u64) -> (u16, u16) {
    let position = &sim.substrate.entities.get(id).unwrap().position;
    (position.rx(), position.ry())
}

fn chrono_exit_nav_com(sim: &Simulation, id: u64) -> Option<crate::sim::components::NavTargetRef> {
    sim.substrate.entities.get(id).unwrap().navigation.nav_com()
}

/// A rally cell full of infantry, the player's or an enemy's, empties for a new
/// Chrono Legionnaire, who warps there. He used to lose the order and stay at
/// the barracks' door. Matches batch their path searches; both ways agree.
#[test]
fn chrono_exit_clears_a_rally_cell_full_of_infantry() {
    for owner in ["Americans", "Russians"] {
        for batched in [false, true] {
            let (mut sim, rules) = chrono_exit_world();
            if batched {
                sim.batch_path_searches();
            }
            let men = [(); 3].map(|()| chrono_exit_occupant(&mut sim, &rules, "E1", owner));
            let legionnaire = chrono_exit_product(&mut sim, &rules, "CLEG");
            assert_eq!(sim.path_batch.is_some(), batched);
            let grid = crate::sim::pathfinding::PathGrid::new(32, 32);
            for _ in 0..200 {
                let commands = sim.take_due_commands();
                sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
            }
            assert_eq!(
                chrono_exit_cell(&sim, legionnaire),
                CHRONO_EXIT_RALLY,
                "{owner} batched={batched}"
            );
            for man in men {
                assert_ne!(
                    chrono_exit_cell(&sim, man),
                    CHRONO_EXIT_RALLY,
                    "{owner} batched={batched}"
                );
            }
        }
    }
}

/// Teleport Move_To's Scatter (`0x0071816F..0x0071819F`) belongs to an
/// infantryman in Unlimbo with an admitted request, and reaches the ground
/// list only. A parked tank has only its order by the time the cell is read
/// (`0x0048127D..0x00481296`), so the legionnaire's own request still fails.
#[test]
fn chrono_exit_scatter_scope() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::world::FrameEffects;
    let (x, y) = CHRONO_EXIT_RALLY;
    for case in ["exit", "walker", "order", "warped out", "deck"] {
        let (mut sim, rules) = chrono_exit_world();
        let tank = chrono_exit_occupant(&mut sim, &rules, "MTNK", "Russians");
        if case == "deck" {
            sim.substrate.occupancy.remove(x, y, tank);
            sim.substrate.occupancy.add(
                x,
                y,
                tank,
                MovementLayer::Bridge,
                None,
                crate::sim::occupancy::CellListInsertion::PrependNonBuilding,
            );
        }
        let id = match case {
            "exit" | "deck" => chrono_exit_product(&mut sim, &rules, "CLEG"),
            "walker" => chrono_exit_product(&mut sim, &rules, "E1"),
            _ => sim
                .spawn_object("CLEG", "Americans", 10, 16, 0, &rules)
                .unwrap(),
        };
        let effects = &mut FrameEffects::default();
        if case == "order" {
            sim.assign_infantry_destination(id, NavTargetRef::cell(x, y), &rules, None, effects)
                .unwrap();
        } else if case == "warped out" {
            let (man, status) = sim
                .substrate
                .entities
                .get_mut_with_status_for_test(id)
                .unwrap();
            man.mission_leaf.set_foot_idle_entry_latch(0);
            man.set_archive_target(Some(crate::sim::combat::TargetKind::Cell(x, y)));
            status.set_warped_out_for_test(true);
            crate::sim::world::techno_unlimbo_idle_mode(&mut sim, id, &rules, None, effects);
            assert_eq!(
                sim.substrate.entities.get(id).unwrap().archive_target(),
                None,
                "his idle entry made the request"
            );
        }
        assert_eq!(
            chrono_exit_nav_com(&sim, tank).is_some(),
            case == "exit",
            "{case}: the tank's order"
        );
        if case != "walker" && case != "deck" {
            assert_eq!(chrono_exit_nav_com(&sim, id), None, "{case}: his own");
        }
        assert!(
            !sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .setter_force_reassign
                .is_raised(),
            "{case}"
        );
    }
}

/// The actual alternate receiver of a busy land-factory exit is the Birth
/// producer witness, never the originally selected building that delegated.
#[test]
fn ares_busy_factory_exit_birth_names_the_exact_alternate_receiver() {
    use super::lifecycle_events_tests::{begin_capture, captured, listen_for};
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some((mut sim, rules, owner)) = busy_factory_exit_world() else {
        return;
    };
    spawn_structure(&mut sim, &rules, 4, "Americans", "NAWEAP", 20, 20);
    busy_factory_exit_mission(&mut sim, 4, crate::sim::mission::MissionType::Guard);
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .base_projection_mut()
        .replace_buildings_for_test(vec![1, 4, 3, 2]);
    let product = busy_factory_exit_product(&mut sim, &rules, owner, false);
    listen_for(&mut sim, &[vera20k_wasm_ext_abi::triggers::EVENT_BIRTH]);
    begin_capture();
    assert!(dispatch_production_changes_for_tests(&mut sim, &rules));
    let events = captured();
    let birth = events
        .iter()
        .find(|captured| captured.event.kind == vera20k_wasm_ext_abi::triggers::EVENT_BIRTH)
        .expect("delivered product raises Birth");
    assert_eq!(
        (birth.event.subject, birth.event.other),
        (product, 4),
        "the delegated alternate receiver, not the original building 1"
    );
    assert!(birth.subject_alive && birth.other_alive);
    assert!(!sim.entities().in_limbo(product));
}
