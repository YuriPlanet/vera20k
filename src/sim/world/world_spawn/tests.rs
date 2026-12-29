use super::*;
use crate::map::resolved_terrain::DynamicTerrainCells;
use crate::map::resolved_terrain::RealCellBridgeFlags0x1180;
use crate::map::resolved_terrain::ResolvedTerrainCell;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ini_parser::IniFile;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::movement_tick::MovementPassCache;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ice::CrackedIce;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::clear_lifecycle_test_events_for_test;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::planning::reset_planning_after_player_load;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::world_spawn::construction::construct_runtime_techno;

const CONSTRUCTOR_RULES: &str = "[InfantryTypes]\n0=E1\n1=SLAV\n\n\
     [VehicleTypes]\n0=MTNK\n1=CARRIER\n2=SMIN\n\n\
     [AircraftTypes]\n0=ORCA\n1=HORN\n\n\
     [BuildingTypes]\n0=BASE\n1=UP1\n2=UP2\n3=YAREFN\n4=ANYWHERE\n\n\
     [E1]\nStrength=100\nSpeed=4\n\n\
     [SLAV]\nStrength=125\nSpeed=4\nStorage=4\n\n\
     [MTNK]\nStrength=300\nSpeed=6\n\n\
     [CARRIER]\nStrength=800\nSpeed=4\nSpawns=HORN\nSpawnsNumber=3\nSpawnRegenRate=600\nSpawnReloadRate=25\n\n\
     [SMIN]\nStrength=2000\nSpeed=3\nEnslaves=SLAV\nSlavesNumber=2\nSlaveRegenRate=500\nSlaveReloadRate=25\n\n\
     [ORCA]\nStrength=200\nSpeed=8\n\n\
     [HORN]\nStrength=75\nSpeed=14\nAmmo=1\n\n\
     [BASE]\nStrength=500\nFoundation=2x2\n\n\
     [UP1]\nStrength=100\nFoundation=1x1\n\n\
     [UP2]\nStrength=100\nFoundation=1x1\n\n\
     [YAREFN]\nStrength=2000\nFoundation=2x2\nEnslaves=SLAV\nSlavesNumber=2\nSlaveRegenRate=500\nSlaveReloadRate=25\n\n\
     [ANYWHERE]\nStrength=1\nFoundation=1x1\nPlaceAnywhere=yes\n";

fn constructor_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(CONSTRUCTOR_RULES))
        .expect("constructor fixture rules parse")
}

/// Eight original51DFF0 floor/Place controls, including full Scenario buffers.
/// The inherited native harness stops full lifecycle at Foot4D7170; these rows
/// therefore compare this shared class placement owner, not complete Reveal.
#[test]
fn infantry_unlimbo_placement_matches_original_coordinate_and_rng_controls() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "src/sim/world/world_spawn/fixtures/infantry_unlimbo_placement_native.json",
    ))
    .unwrap();
    for row in corpus["rows"].as_array().unwrap() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(row["rng_class_before"].as_str().unwrap());
        let input = &row["input"];
        let raw_z = input["raw_z"].as_i64().unwrap() as i32;
        let bits = input["bits"].as_u64().unwrap() as u8;
        if bits != 0 {
            sim.substrate.raw_cell_occupation.mark_ground(15, 15, bits);
        }
        let native_requested = &row["class_requested_coordinate"];
        let x = native_requested[0].as_i64().unwrap() as i32;
        let y = native_requested[1].as_i64().unwrap() as i32;
        let requested = RevealPosition::new(
            (x / 256) as u16,
            (y / 256) as u16,
            raw_z.div_euclid(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS) as u8, // The104 control proves the coarse input's raw-Z comparison too.
            (raw_z != 104).then_some(raw_z),
            crate::util::fixed_math::SimFixed::from_num(x % 256),
            crate::util::fixed_math::SimFixed::from_num(y % 256),
        );
        let result = if input["priority"].as_u64() == Some(0) {
            infantry_unlimbo_position(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                sim.object_placement_scope.depth(),
                &mut sim.scenario_rng,
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                requested,
                &rules,
            )
        } else {
            sim.with_object_placement_scope(|sim| {
                infantry_unlimbo_position(
                    sim.playfield_bounds(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    sim.object_placement_scope.depth(),
                    &mut sim.scenario_rng,
                    sim.map.path_grid.as_deref(),
                    sim.map.resolved_terrain.as_ref(),
                    requested,
                    &rules,
                )
            })
        };
        let foot = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event[0].as_str() == Some("foot_unlimbo"));
        assert_eq!(
            result.is_some(),
            row["result"].as_u64() == Some(1),
            "{input}"
        );
        if let (Some(position), Some(foot)) = (result, foot) {
            assert_eq!(
                {
                    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&position);
                    serde_json::json!([x, y, raw_z])
                },
                foot[2],
                "{input}"
            );
        }
        assert_eq!(
            sim.scenario_rng.native_state_hex(),
            row["rng_after"].as_str().unwrap(),
            "{input}"
        );
        assert!(
            !object_placement_scope_active(sim.object_placement_scope.depth()),
            "{input}: priority restored"
        );
    }
}

/// Original51DFF0/481180/578460/4525F0 frontend controls. The native fixture
/// supplies an admitted ground building and stable Door/Mission state; Foot
/// success is an observation seam. Compare its incoming FootXYZ and three RNG
/// buffers, not the later class Mark or complete Gate/Infantry lifecycle.
#[test]
fn infantry_unlimbo_matches_native_gate_incoming_membership_and_signed_xy() {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};
    use crate::sim::movement::ground_pose;
    use crate::sim::occupancy::CellListInsertion;

    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "src/sim/world/world_spawn/fixtures/infantry_unlimbo_gate_native.json",
    ))
    .unwrap();
    assert_eq!(corpus["schema_version"], 1);
    let mut compared = 0;
    for row in corpus["rows"].as_array().unwrap() {
        // The retained -123264 control exceeds the existing Position owner's
        // documented -32768 lower bound. It remains native-only range evidence.
        if row["representable_frontend_input"] == false {
            assert!(row["requested_xyz"][0].as_i64().unwrap() < -32768);
            continue;
        }
        let name = row["name"].as_str().unwrap();
        let input = &row["input"];
        let cell = &row["cell_before"];
        let cx = cell["coordinate"][0].as_u64().unwrap() as u16;
        let cy = cell["coordinate"][1].as_u64().unwrap() as u16;
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[BuildingTypes]\n0=GAGATE_A\n[GAGATE_A]\nGate={}\nStrength=1000\nFoundation=1x1\n",
            if row["gate_prior"]["gate_byte"] == 1 {
                "yes"
            } else {
                "no"
            }
        )))
        .unwrap();
        let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap());
        let mut terrain = ResolvedTerrainGrid::from_cells(
            32,
            32,
            (0..32)
                .flat_map(|y| {
                    (0..32).map(move |x| {
                        crate::sim::world::lifecycle_tests::common_raw_terrain_cell(x, y, 0, false)
                    })
                })
                .collect(),
        );
        let selected_cell = terrain.cell_mut_for_test(cx, cy).unwrap();
        selected_cell.level = cell["level_slope"][0].as_u64().unwrap() as u8;
        selected_cell.slope_type = cell["level_slope"][1].as_u64().unwrap() as u8;
        install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
            terrain,
        );
        let fields = row["map_fields"].as_array().unwrap();
        sim.playfield_bounds = Some(
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
                fields[0].as_i64().unwrap() as i32,
                fields[1].as_i64().unwrap() as i32,
                fields[2].as_i64().unwrap() as i32,
                fields[3].as_i64().unwrap() as i32,
                fields[4].as_i64().unwrap() as i32,
            ),
        );
        sim.substrate.raw_cell_occupation.mark_ground(
            cx,
            cy,
            cell["ground_bits"].as_u64().unwrap() as u8,
        );
        if input["gate_present"] == true {
            let owner = sim.interner.intern("Americans");
            let ty = sim.interner.intern("GAGATE_A");
            let (mut gate, mut gate_hot) = GameEntity::new_at_frame_for_test(
                1,
                cx,
                cy,
                0,
                0,
                owner,
                Health::new(1000),
                ty,
                EntityCategory::Structure,
                0,
                0,
                false,
                0,
            );
            if row["gate_prior"]["door_state"] == serde_json::json!([0, 1]) {
                gate.open_door(0, 0);
                gate.advance_door(0);
            }
            gate_hot
                .mission_mut_for_test()
                .apply_test_fixture(MissionTestFixture {
                    current: MissionId::from_raw(
                        row["gate_prior"]["current_mission"].as_i64().unwrap() as i32,
                    ),
                    suspended: MissionId::NONE,
                    queued: MissionId::from_raw(
                        row["gate_prior"]["queued_mission"].as_i64().unwrap() as i32
                    ),
                    movement_bypass_latch: 0,
                    handler_state: 0,
                    mission_start_frame: 0,
                    ai_counter: 0,
                    dispatch_timer: MissionDispatchTimer::from_raw(0, 0),
                });
            let gate_id = sim
                .substrate
                .entities
                .insert_with_hot_for_test(gate, gate_hot);
            let gate_status = sim.substrate.entities.status_mut_for_test(gate_id).unwrap();
            gate_status
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(false);
            gate_status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(true);
            gate_status.set_in_playfield_for_test(true);
            sim.substrate.occupancy.add(
                cx,
                cy,
                1,
                MovementLayer::Ground,
                None,
                CellListInsertion::AppendBuilding,
            );
        }
        sim.main_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
        sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
        sim.mapgen_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["mapgen"].as_str().unwrap());
        let xyz = &row["requested_xyz"];
        let mut requested = RevealPosition::new(
            0,
            0,
            0,
            Some(xyz[2].as_i64().unwrap() as i32),
            SimFixed::ZERO,
            SimFixed::ZERO,
        );
        requested.put_world_xy([
            xyz[0].as_i64().unwrap() as i32,
            xyz[1].as_i64().unwrap() as i32,
        ]);
        let positioned = if input["priority"] == 0 {
            infantry_unlimbo_position(
                sim.playfield_bounds(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                sim.object_placement_scope.depth(),
                &mut sim.scenario_rng,
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                requested,
                &rules,
            )
        } else {
            sim.with_object_placement_scope(|sim| {
                infantry_unlimbo_position(
                    sim.playfield_bounds(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    sim.object_placement_scope.depth(),
                    &mut sim.scenario_rng,
                    sim.map.path_grid.as_deref(),
                    sim.map.resolved_terrain.as_ref(),
                    requested,
                    &rules,
                )
            })
        };
        assert_eq!(positioned.is_some(), row["result"] == 1, "{name}");
        if let Some(position) = positioned {
            let coord = ground_pose::position_world_coord(&position);
            assert_eq!(
                serde_json::json!([coord.x, coord.y, coord.z]),
                row["foot_handoff"][0]["coordinate"],
                "{name}"
            );
        }
        for (stream, rng) in [
            ("main", sim.main_rng.native_state_hex()),
            ("scenario", sim.scenario_rng.native_state_hex()),
            ("mapgen", sim.mapgen_rng.native_state_hex()),
        ] {
            assert_eq!(
                rng,
                row["rng_after"][stream].as_str().unwrap(),
                "{name}: {stream}"
            );
        }
        assert!(
            !object_placement_scope_active(sim.object_placement_scope.depth()),
            "{name}: scope restored"
        );
        compared += 1;
    }
    assert_eq!(compared, 17);
}

/// The original5247D0 controls preserve positive raw Z and clamp-73 to0.
/// Body snap must occur after successful Mark and before the idle callback.
#[test]
fn constructed_infantry_commits_raw_z_and_facing_before_idle() {
    use crate::sim::world::lifecycle::{LifecycleTestEvent, UninitContext};
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "src/sim/world/world_spawn/fixtures/infantry_unlimbo_placement_native.json",
    ))
    .unwrap();
    for row in corpus["rows"].as_array().unwrap() {
        let raw_z = row["input"]["raw_z"].as_i64().unwrap() as i32;
        let (mut sim, rules, _registry) = crate::sim::world::entry_test_fixture::fixture();
        let id = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        clear_lifecycle_test_events_for_test(&mut sim.lifecycle_test_events);
        let request = RevealRequest {
            position: RevealPosition::new(
                15,
                15,
                0,
                Some(raw_z),
                crate::util::lepton::CELL_CENTER_LEPTON,
                crate::util::lepton::CELL_CENTER_LEPTON,
            ),
            placement: PlacementEvidence::MarkSucceeded,
            logic_eligible: true,
        };
        let outcome = sim.try_reveal_entity_with_context(
            id,
            request,
            UninitContext::new(&rules).with_unlimbo_facing(Some(128)),
        );
        assert!(matches!(outcome, RevealOutcome::Revealed { .. }));
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            entity.position.exact_z_leptons(),
            Some(row["type_clamped_coordinate"][2].as_i64().unwrap() as i32)
        );
        assert_eq!(
            sim.substrate
                .entities
                .body_facing_current(id, sim.session.binary_frame())
                .unwrap(),
            0x8000
        );
        let events = sim.lifecycle_test_events_for_test();
        let mark = events
            .iter()
            .position(|event| *event == LifecycleTestEvent::MarkPut)
            .unwrap();
        let facing = events
            .iter()
            .position(|event| *event == LifecycleTestEvent::UnlimboBodyFacingSnapped)
            .unwrap();
        let idle = events
            .iter()
            .position(|event| *event == LifecycleTestEvent::UnlimboIdleMode)
            .unwrap();
        assert!(mark < facing && facing < idle);

        let failed = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                16,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        clear_lifecycle_test_events_for_test(&mut sim.lifecycle_test_events);
        let mut refused = request;
        refused.placement = PlacementEvidence::MarkFailed;
        assert!(matches!(
            sim.try_reveal_entity_with_context(
                failed,
                refused,
                UninitContext::new(&rules).with_unlimbo_facing(Some(128))
            ),
            RevealOutcome::Failed(_)
        ));
        assert_eq!(
            sim.substrate
                .entities
                .body_facing_current(failed, sim.session.binary_frame())
                .unwrap(),
            0
        );
        assert!(
            !sim.lifecycle_test_events_for_test()
                .contains(&LifecycleTestEvent::UnlimboBodyFacingSnapped)
        );
        assert!(
            !sim.lifecycle_test_events_for_test()
                .contains(&LifecycleTestEvent::UnlimboIdleMode)
        );
    }
}

fn map_entity(type_id: &str, category: EntityCategory, cell: (u16, u16)) -> MapEntity {
    MapEntity {
        owner: "Americans".to_string(),
        type_id: type_id.to_string(),
        health: 256,
        cell_x: cell.0,
        cell_y: cell.1,
        facing: 0,
        category,
        sub_cell: 0,
        veterancy: Some(0),
        high: false,
        mission: None,
        recruitable_a: true,
        recruitable_b: true,
        group: -1,
        follows: None,
        structure_columns: Default::default(),
        structure_ai_sellable: false,
        structure_ai_repairable: false,
        structure_online: true,
        trigger_tag: None,
    }
}

#[test]
fn missing_map_infantry_cells_still_consume_constructor_ids_and_draws() {
    use crate::map::authored_overlay::NativeOverlayMapShape;
    let rules = constructor_rules();
    let mut terrain = crate::map::resolved_terrain::test_retail_clear_grid(64, 64);
    let cells: Vec<_> = NativeOverlayMapShape::new(32, 32)
        .recalc_cells()
        .into_iter()
        .map(|(x, y)| (x as u16, y as u16))
        .collect();
    terrain.test_set_native_allocated_cells(&cells);
    let mut later = None;
    for (point, admitted) in [
        ((17, 16), true), // Outside the local area, within the map.
        ((16, 16), false),
        ((49, 48), false),
        ((42, 10), false),
        ((10, 42), false),
        ((0, 0), false),
        ((48, 48), true),
    ] {
        let mut sim = Simulation::with_seed(519);
        install_american_house(&mut sim.interner, &mut sim.houses);
        sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(618));
        sim.set_playfield_bounds_for_test(Some(
            crate::map::playfield::PlayfieldBounds::from_raw_local_size(32, 32, [2, 4, 28, 22]),
        ));
        sim.install_resolved_terrain_for_new_map(terrain.clone());
        let mut first = map_entity("E1", EntityCategory::Infantry, point);
        first.sub_cell = 1;
        let second = map_entity("E1", EntityCategory::Infantry, (26, 26));
        let count = sim.spawn_from_map(&[first, second], Some(&rules));
        assert_eq!(count, 1 + u32::from(admitted), "{point:?}");
        assert_eq!(sim.entities().contains(1), admitted);
        let retained = sim.entities().get(2).unwrap();
        assert_eq!(retained.native_unique_id(), 620);
        let identity = (
            retained.techno_ctor_random_word(),
            sim.scenario_rng.logical_state(),
        );
        assert_eq!(later.get_or_insert_with(|| identity.clone()), &identity);
        let totals = sim.houses[&retained.owner()].tracking();
        assert_eq!(
            totals.active_count(EntityCategory::Infantry, retained.type_ref()),
            count as i32
        );
        assert_eq!(
            totals.owned_count_for_test(EntityCategory::Infantry, retained.type_ref()),
            count as i32
        );
        assert!(sim.raw_infantry_count_mismatches().is_empty());
    }
}

#[test]
fn generated_bindings_are_complete_and_in_map_order_before_any_actor_is_created() {
    let rules = constructor_rules();
    let mut sim = Simulation::with_seed(519);
    install_american_house(&mut sim.interner, &mut sim.houses);
    let mut map = [
        map_entity("MTNK", EntityCategory::Unit, (7, 9)),
        map_entity("MTNK", EntityCategory::Unit, (10, 11)),
    ];
    let row = |entity_index, cell| GeneratedTechnoInit {
        entity_index,
        techno_type: "mtnk".into(),
        cell,
        techno_ctor_random_word: 51 + entity_index as u16,
        native_unique_id: 723 + entity_index as i32,
    };
    let first = row(0, (7, 9));
    let second = row(1, (10, 11));
    assert_eq!(
        GeneratedTechnoInitTable::try_new([second.clone(), first.clone(), second.clone()])
            .unwrap_err(),
        GeneratedTechnoInitError::DuplicateEntityIndex(1),
    );
    let missing = GeneratedTechnoInitTable::try_new([second.clone()]).unwrap();
    assert_eq!(
        missing.validate(&map).unwrap_err(),
        GeneratedTechnoInitError::MissingEntityIndex(0)
    );
    let extra = GeneratedTechnoInitTable::try_new([row(3, (0, 0))]).unwrap();
    assert_eq!(
        extra.validate(&map).unwrap_err(),
        GeneratedTechnoInitError::UnexpectedEntityIndex(3)
    );

    let table = GeneratedTechnoInitTable::try_new([second, first]).unwrap();
    let rng = sim.scenario_rng.logical_state();
    sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(618));
    map[1].cell_x += 1;
    assert!(matches!(
        sim.spawn_generated_from_map_with_resolved(&map, &rules, None, &table),
        Err(GeneratedTechnoInitError::IdentityMismatch {
            entity_index: 1,
            ..
        })
    ));
    map[1].cell_x -= 1;
    map[1].owner = "Missing".into();
    assert!(matches!(
        sim.spawn_generated_from_map_with_resolved(&map, &rules, None, &table),
        Err(GeneratedTechnoInitError::UnresolvableEntity {
            entity_index: 1,
            ..
        })
    ));
    assert!(sim.entities().is_empty());
    assert_eq!(sim.scenario_rng.logical_state(), rng);
    map[1].owner = "Americans".into();
    assert_eq!(
        sim.spawn_generated_from_map_with_resolved(&map, &rules, None, &table),
        Ok(2),
    );
    assert_eq!(sim.scenario_rng.logical_state(), rng);
    assert_eq!(sim.native_unique_ids.as_ref().unwrap().current_raw(), 618);
    assert_eq!(
        sim.entities()
            .values()
            .map(|e| (e.techno_ctor_random_word(), e.native_unique_id()))
            .collect::<Vec<_>>(),
        [(51, 723), (52, 724)],
    );
}

fn install_american_house(interner: &mut StringInterner, houses: &mut Houses) {
    let owner = interner.intern("Americans");
    houses.register(crate::sim::house_state::HouseState::new(
        owner, 0, None, true, 0, 10,
    ));
}

/// Original Unit743495, Infantry51FD54 and Aircraft41B308 execute the
/// optional token/CRTatoi/SetFromPercent7500E0 boundary before Unlimbo.
/// The corpus supplies already-tokenized pointers, not a whole native map
/// load. This regression takes those tokens through the real Rust map parser
/// and shared spawn owner, with physical retail Battle rules and ART.
#[test]
fn map_veterancy_seed_matches_native_percent_and_rank() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/input_oracle/selection_navigation.json",
    ))
    .unwrap();
    let rows = corpus["map_veterancy_seed_cases"].as_array().unwrap();
    let mut kinds = std::collections::BTreeSet::new();
    let mut compared = 0;
    for row in rows {
        let id = row["id"].as_str().unwrap();
        let kind = row["kind"].as_str().unwrap();
        let token = row["token"].as_str();
        // An empty string is an authored CRT boundary control, but strtok
        // cannot produce it. Missing tokens are comparable to this ordinary
        // fresh-constructor route only when the native input raw is zero.
        if token.is_some_and(str::is_empty)
            || (token.is_none() && row["raw_bits_before"].as_u64() != Some(0))
        {
            continue;
        }
        let (section, mut line) = match kind {
            "unit" => ("Units", "Americans,MTNK,256,30,40,0,Guard,None".to_string()),
            "infantry" => (
                "Infantry",
                "Americans,E1,256,30,40,0,Guard,0,None".to_string(),
            ),
            "aircraft" => (
                "Aircraft",
                "Americans,ORCA,256,30,40,0,Guard,None".to_string(),
            ),
            _ => panic!("unknown native map veterancy kind {kind}"),
        };
        if let Some(token) = token {
            line.push(',');
            line.push_str(token);
        }
        let ini = IniFile::from_str(&format!("[{section}]\n0={line}\n"));
        let placements = crate::map::entities::parse_map_entities(&ini, 4);
        assert_eq!(placements.len(), 1, "{id}: {token:?}");
        let native_percent = row["parsed_percent"]
            .as_i64()
            .map(|value| i32::try_from(value).unwrap());
        assert_eq!(placements[0].veterancy, native_percent, "{id}: {token:?}");
        let mut sim = Simulation::with_seed(0x0075_00E0);
        install_american_house(&mut sim.interner, &mut sim.houses);
        assert_eq!(
            sim.spawn_from_map(&placements, Some(&retail.rules)),
            1,
            "{id}: {token:?}"
        );
        let entity = sim.substrate.entities.values().next().unwrap();
        assert_eq!(
            u64::from(entity.veterancy.raw().bits()),
            row["raw_bits_after"].as_u64().unwrap(),
            "native map token {id}: {token:?}"
        );
        assert_eq!(
            i64::from(crate::sim::combat::veterancy::veterancy_level(
                entity.veterancy.raw()
            )),
            row["rank"].as_i64().unwrap(),
            "native rank after map token {id}: {token:?}"
        );
        assert_eq!(
            entity.veterancy.rank_cache(),
            crate::sim::combat::veterancy::LEVEL_UNSAMPLED,
            "percent seeding must not announce a promotion: {id}"
        );
        kinds.insert(kind);
        compared += 1;
    }
    assert_eq!(
        kinds,
        std::collections::BTreeSet::from(["aircraft", "infantry", "unit"])
    );
    assert_eq!(compared, 81, "native percent and atoi boundary controls");
}

/// Radio65A750 and Building43BCBD..43BCD5 execute unchanged in the retained
/// refinery packet. Both production construction routes must install those
/// actual slots before any HELLO; the component prefix consumes no RNG.
#[test]
fn building_contact_constructor_matches_original_slots_before_hello() {
    let native = crate::test_fixture::json("tools/spatial_oracle/refinery_dock.json");
    let rows = native["building_contact_constructor_controls"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 4);
    for row in rows {
        let count = row["input"]["type_number_of_docks"].as_i64().unwrap();
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[BuildingTypes]\n0=BASE\n[BASE]\nStrength=500\nFoundation=2x2\nNumberOfDocks={count}\n\
             [AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=200\nAmmo=6\n"
        )))
        .unwrap();
        let expected = &row["after"]["contacts"];
        let check = |entity: &GameEntity| {
            let contacts = &entity.seldom.radio_contacts;
            assert_eq!(
                serde_json::json!(contacts.capacity()),
                expected["count"],
                "NumberOfDocks={count}: constructed count"
            );
            let slots: Vec<_> = (0..contacts.capacity()).map(|i| contacts.slot(i)).collect();
            assert_eq!(
                serde_json::json!(slots),
                expected["slots"],
                "NumberOfDocks={count}: initial NULL slots"
            );
        };
        let mut sim = Simulation::with_seed(row["input"]["seed"].as_u64().unwrap());
        install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
        install_constructor_flat_terrain(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
        );
        install_american_house(&mut sim.interner, &mut sim.houses);
        let owner = sim.interner.get("Americans").unwrap();
        let type_id = sim.interner.intern("BASE");
        let (mut entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            6,
            5,
            0,
            0,
            owner,
            Health::new(500),
            type_id,
            EntityCategory::Structure,
            0,
            8,
            false,
        );
        let rng = || {
            let view = sim.scenario_rng.logical_view();
            serde_json::json!({"disabled":view.disabled,"index_a":view.index_a,
                "index_b":view.index_b,"state":view.words})
        };
        assert_eq!(rng(), row["after_radio_constructor"]["scenario_rng"]);
        Simulation::install_techno_components(
            &mut sim.interner,
            &sim.session,
            &sim.houses,
            &mut sim.scenario_rng,
            &mut sim.substrate.spawn_managers,
            &mut entity,
            &mut hot,
            rules.object("BASE").unwrap(),
            &rules,
            construction::ComponentOrigin::Runtime,
        );
        check(&entity);
        let view = sim.scenario_rng.logical_view();
        assert_eq!(
            serde_json::json!({"disabled":view.disabled,"index_a":view.index_a,
                "index_b":view.index_b,"state":view.words}),
            row["after"]["scenario_rng"],
            "contact allocation leaves all 250 Scenario words unchanged"
        );
        let held = sim
            .construct_object_limbo_at_height(
                "BASE",
                "Americans",
                0,
                0,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        check(sim.substrate.entities.get(held).unwrap());
        let mut authored = Simulation::with_seed(1);
        install_constructor_test_playfield(&mut authored.playfield_bounds, &mut authored.session);
        install_constructor_flat_terrain(
            &mut authored.terrain_objects,
            &mut authored.houses,
            &mut authored.movement_pass_cache,
            &mut authored.map.resolved_terrain,
            &mut authored.map.shared_cell_dummy,
            &mut authored.map.real_cell_bridge_flags_0x1180,
            &mut authored.map.dynamic_terrain_cells,
            &mut authored.map.ice_cracks,
        );
        install_american_house(&mut authored.interner, &mut authored.houses);
        assert_eq!(
            authored.spawn_from_map(
                &[map_entity("BASE", EntityCategory::Structure, (6, 5))],
                Some(&rules)
            ),
            1
        );
        check(authored.substrate.entities.values().next().unwrap());
        // Required airfield consumer: an aircraft's HELLO takes the
        // already-constructed slots in order, rather than sizing them on
        // demand.
        let base_id = authored
            .substrate
            .entities
            .values()
            .next()
            .unwrap()
            .stable_id();
        let pads = expected["count"].as_u64().unwrap() as u32;
        for pad in 0..pads {
            let aircraft = construct_object_limbo_at_height(
                &mut authored.substrate,
                &mut authored.interner,
                &authored.session,
                &authored.object_placement_scope,
                &mut authored.scenario_rng,
                &mut authored.native_unique_ids,
                &mut authored.houses,
                &mut authored.planning,
                "ORCA",
                "Americans",
                0,
                0,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
            let rng = authored.scenario_rng.logical_state();
            assert_eq!(
                crate::sim::radio::transmit(
                    &mut authored,
                    aircraft,
                    base_id,
                    crate::sim::radio::RadioMessage::Hello,
                    crate::sim::radio::RadioPayload::default(),
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                ),
                crate::sim::radio::RadioResponse::Roger
            );
            let base = authored.substrate.entities.get(base_id).unwrap();
            assert_eq!(base.seldom.radio_contacts.capacity(), pads as usize);
            assert_eq!(
                base.seldom.radio_contacts.slot(pad as usize),
                Some(aircraft)
            );
            assert_eq!(
                authored
                    .substrate
                    .entities
                    .get(aircraft)
                    .unwrap()
                    .seldom
                    .radio_contacts
                    .slot(0),
                Some(base_id)
            );
            assert_eq!(authored.scenario_rng.logical_state(), rng);
        }
    }
}

#[test]
fn signed_rot_reaches_spawn_combat_turn_and_snapshot_restore() {
    use crate::sim::combat::UnitFacingUpdate;
    use crate::sim::snapshot::GameSnapshot;

    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/facing_class.json",
    ))
    .unwrap();
    for row in rows.as_array().unwrap().iter().filter(|row| {
        row["input"]["rate_constructor"] == false
            && row["input"]["start"] == 100
            && row["input"]["operations"].as_array().unwrap().len() == 9
    }) {
        let rot = row["input"]["rot"].as_i64().unwrap() as i32;
        let expected = &row["observations"][0];
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nTurret=yes\nROT={rot}\n"
        )))
        .unwrap();
        let mut sim = Simulation::with_seed(0);
        install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
        install_constructor_flat_terrain(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
        );
        install_american_house(&mut sim.interner, &mut sim.houses);
        let id = sim
            .spawn_object_at_height("MTNK", "Americans", 6, 5, 64, 0, &rules)
            .unwrap();
        let barrel = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .barrel_facing
            .unwrap();
        assert_eq!(
            serde_json::json!(barrel.rot_per_frame()),
            expected["rate"],
            "ROT={rot}"
        );

        crate::sim::world::unit_post::apply_unit_facing(
            &mut sim.substrate.entities,
            &[UnitFacingUpdate {
                entity_id: id,
                turret_destination: Some(0xC000),
                turret_spins: false,
                hull_destination: Some(0xC000),
                turret_destination_is_idle_return: false,
                held: None,
                halted: false,
            }],
            &rules,
            &sim.interner,
            100,
        );
        let entity = sim.substrate.entities.get(id).unwrap();
        let body_facing = sim.substrate.entities.body_facing(id).unwrap();
        for facing in [body_facing, entity.barrel_facing.unwrap()] {
            assert_eq!(
                serde_json::json!(facing.rot_per_frame()),
                expected["rate"],
                "ROT={rot}"
            );
            assert_eq!(
                serde_json::json!(facing.current(100)),
                expected["animated"],
                "ROT={rot}"
            );
            assert_eq!(
                serde_json::json!(facing.is_rotating(100)),
                expected["rotating"],
                "ROT={rot}"
            );
        }
        assert_eq!(
            serde_json::json!(
                sim.substrate
                    .entities
                    .turret_rotation_latch(entity.stable_id())
                    .unwrap()
                    .is_set()
            ),
            expected["rotating"]
        );
        // Match native load-time resets of Scenario RNG and the unsaved
        // active planner before comparing whole state and continuing both.
        sim.scenario_rng = SimRng::new(0);
        reset_planning_after_player_load(&mut sim.planning);
        let hash = sim.state_hash();
        let saved = GameSnapshot::save(&sim, 0, 0, "signed facing ROT", 0);
        let mut restored = GameSnapshot::load(&saved).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(restored.state_hash(), hash, "ROT={rot}");
        for _ in 0..3 {
            sim.advance_tick(&[], Some(&rules), None, None, 67);
            restored.advance_tick(&[], Some(&rules), None, None, 67);
            assert_eq!(sim.state_hash(), restored.state_hash(), "ROT={rot}");
        }
    }
}

#[test]
fn discovery_owner_entry_and_lifetime_match_original_history_blocks() {
    use crate::sim::snapshot::GameSnapshot;
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/jumpjet_entry_discovery.json",
    ))
    .unwrap();
    let foreign = native
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["input"]["foreign_constructor"] == true && row["input"]["repeat_entry"] == true
        })
        .unwrap();
    let bytes = |history: crate::sim::world::TechnoDiscoveryHistory| {
        [
            u8::from(history.owned_by_current_house()),
            u8::from(history.discovered_by_current_house()),
            u8::from(history.discovered_by_other_house()),
        ]
    };
    for sight in [8, 0] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\nSight={sight}\n"
        )))
        .unwrap();
        let mut sim = Simulation::with_seed(17);
        install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
        install_constructor_flat_terrain(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
        );
        install_american_house(&mut sim.interner, &mut sim.houses);
        let owner = sim.interner.get("Americans").unwrap();
        let other = sim.interner.intern("Other");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                other, 0, None, false, 0, 10,
            ));
        sim.houses.reorder_for_test(&[owner, other]);
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let entity = construct_runtime_techno(
            &mut sim.substrate,
            &mut sim.interner,
            &sim.session,
            sim.object_placement_scope.depth(),
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &sim.houses,
            "E1",
            "Americans",
            6,
            5,
            0,
            0,
            &rules,
        )
        .unwrap();
        let (entity, hot, voxel_recoil) = entity;
        let row = if sight == 0 { &native[2] } else { &native[1] };
        assert_eq!(
            serde_json::json!(bytes(entity.seldom.discovery)),
            row["output"]["constructor"]["object"]
        );
        let (id, outcome) = sim.unlimbo_after_constructor_managers(
            entity,
            hot,
            voxel_recoil,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(matches!(outcome, RevealOutcome::Revealed { .. }));
        assert!(sim.substrate.occupancy.contains_entity(6, 5, id));
        assert_eq!(
            serde_json::json!(bytes(
                sim.substrate.entities.get(id).unwrap().seldom.discovery
            )),
            row["output"]["sight"]["object"]
        );
        if sight == 0 {
            continue;
        }

        sim.object_conceal(id);
        assert!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .discovery
                .discovered_by_current_house(),
            "human Conceal retains the actual observation"
        );
        assert!(
            sim.reveal_constructed_object_at_height(
                id,
                6,
                5,
                0,
                0,
                PlacementEvidence::EvaluateMark,
                &rules,
                &mut crate::sim::world::FrameEffects::default()
            )
            .is_some()
        );
        sim.change_owner(id, other);
        let transferred = sim.substrate.entities.get(id).unwrap().seldom.discovery;
        assert_eq!(bytes(transferred), [0, 1, 0]);
        // Match the admitted Scenario Seed0 and lost active-planner state
        // before comparing this discovery-state roundtrip's whole hash.
        sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        reset_planning_after_player_load(&mut sim.planning);
        let hash = sim.state_hash();
        let saved = GameSnapshot::save(&sim, 0, 0, "discovery", 0);
        let mut restored = GameSnapshot::load(&saved).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(
            restored
                .substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .discovery,
            transferred
        );
        assert_eq!(restored.state_hash(), hash);
        restored.object_conceal(id);
        assert_eq!(
            bytes(
                restored
                    .substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .seldom
                    .discovery
            ),
            [0, 0, 0]
        );
        assert!(
            restored
                .reveal_constructed_object_at_height(
                    id,
                    6,
                    5,
                    0,
                    0,
                    PlacementEvidence::MarkSucceeded,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default()
                )
                .is_some()
        );
        assert_eq!(
            serde_json::json!(bytes(
                restored
                    .substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .seldom
                    .discovery
            )),
            foreign["output"]["put"]["object"],
            "full reentry includes CellPUT47E8A0 -> Discovered6F4960(PlayerPtr); the original entry/sight boundary alone has [0,0,1]"
        );
        assert_eq!(
            serde_json::json!(restored.houses[&other].discovered_by_current_house()),
            foreign["output"]["put"]["houses"][1]["byte_1f4"],
            "first current-viewer discovery notifies the object's noncurrent owner"
        );
    }
}

#[test]
fn exact_sight_zero_survives_save_and_rules_less_reentry() {
    use crate::sim::snapshot::GameSnapshot;
    for sight in [0, -1, 65536] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\nSight={sight}\n"
        )))
        .unwrap();
        let mut sim = Simulation::with_seed(19);
        install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
        install_constructor_flat_terrain(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
        );
        install_american_house(&mut sim.interner, &mut sim.houses);
        let owner = sim.interner.get("Americans").unwrap();
        sim.houses.reorder_for_test(&[owner]);
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let entity = construct_runtime_techno(
            &mut sim.substrate,
            &mut sim.interner,
            &sim.session,
            sim.object_placement_scope.depth(),
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &sim.houses,
            "E1",
            "Americans",
            6,
            5,
            0,
            0,
            &rules,
        )
        .unwrap();
        let (entity, hot, voxel_recoil) = entity;
        assert_eq!(
            entity.seldom.sight.range(),
            sight,
            "the native signed Type Sight survives construction"
        );
        assert_eq!(entity.seldom.sight.is_zero(), sight == 0);
        let (id, outcome) = sim.unlimbo_after_constructor_managers(
            entity,
            hot,
            voxel_recoil,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(matches!(outcome, RevealOutcome::Revealed { .. }));
        sim.object_conceal(id);
        let saved = GameSnapshot::save(&sim, 0, 0, "exact Sight predicate", 0);
        let mut restored = GameSnapshot::load(&saved).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        assert_eq!(
            restored
                .substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .sight
                .is_zero(),
            sight == 0
        );
        let hash = restored.state_hash();
        let mut changed_type_predicate = GameSnapshot::load(&saved).unwrap().sim;
        changed_type_predicate
            .restore_after_snapshot_load()
            .unwrap();
        changed_type_predicate
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .seldom
            .sight
            .stamp_type_sight(if sight == 0 { 1 } else { 0 });
        assert_ne!(
            changed_type_predicate.state_hash(),
            hash,
            "type predicate is shared input"
        );
        // The same rules-less transaction used by admitted passenger/re-entry
        // callers must run +198(owner) and then the exact raw-Type zero gate.
        assert!(matches!(
            restored.reveal(id),
            RevealOutcome::Revealed { .. }
        ));
        assert_eq!(
            restored
                .substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .discovery
                .discovered_by_current_house(),
            sight != 0,
            "raw Sight={sight}"
        );
    }
}

fn install_constructor_test_playfield(
    playfield_bounds: &mut Option<crate::sim::cell_rect::PlayfieldBounds>,
    session: &mut ScenarioSession,
) {
    session.set_map_width_for_test(10);
    session.set_map_height_for_test(10);
    *playfield_bounds = Some(crate::map::playfield::PlayfieldBounds {
        base: 10,
        off_fc: 0,
        off_100: 0,
        off_104: 10,
        off_108: 10,
    });
}

fn install_constructor_flat_terrain(
    terrain_objects: &mut TerrainObjectStore,
    houses: &mut Houses,
    movement_pass_cache: &mut MovementPassCache,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &mut SharedCellDummy,
    real_cell_bridge_flags_0x1180: &mut RealCellBridgeFlags0x1180,
    dynamic_terrain_cells: &mut DynamicTerrainCells,
    ice_cracks: &mut Vec<CrackedIce>,
) {
    install_resolved_terrain_for_new_map(
        terrain_objects,
        houses,
        movement_pass_cache,
        resolved_terrain,
        shared_cell_dummy,
        real_cell_bridge_flags_0x1180,
        dynamic_terrain_cells,
        ice_cracks,
        crate::map::resolved_terrain::test_grid(10, 10, |rx, ry| ResolvedTerrainCell {
            speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            ..crate::map::resolved_terrain::test_clear_cell(rx, ry)
        }),
    );
}

/// No layer of an Aircraft's Unlimbo refuses on the playfield: Aircraft
/// (`0x00414310`) asks IsCellInPlayfield (`0x005785F0` -> `0x00578460`, at
/// `0x00414352`) only for its Z, Techno (`0x006F6CA0`) only to write
/// `+0x3D5` and clear `+0x41B`, and Foot (`0x004D7170`) and Object
/// (`0x005F4EC0`) do not ask. An Aircraft its class query admits is placed
/// on a map cell outside the playfield.
#[test]
fn an_admitted_aircraft_takes_no_playfield_gate() {
    let rules = constructor_rules();
    let mut sim = Simulation::with_seed(0x1a45);
    install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
    install_constructor_flat_terrain(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
    );
    install_american_house(&mut sim.interner, &mut sim.houses);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let (rx, ry) = (0..10u16)
        .flat_map(|ry| (0..10u16).map(move |rx| (rx, ry)))
        .find(|&(rx, ry)| {
            !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(rx), i32::from(ry)),
                sim.playfield_bounds,
                sim.map.resolved_terrain.as_ref(),
            )
        })
        .expect("a map cell outside the playfield");
    let held = sim
        .construct_object_limbo_at_height(
            "ORCA",
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("construct held aircraft");
    assert!(
        sim.reveal_constructed_object_at_height(
            held,
            rx,
            ry,
            0,
            0,
            PlacementEvidence::EvaluateMark,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_some()
    );
    // Off the playfield, the same query raises it to FlightLevel above the
    // floor (`0x0041436C..0x0041438B`).
    let aircraft = sim.substrate.entities.get(held).expect("placed aircraft");
    let flight_level = sim
        .object_type(aircraft.type_ref(), &rules)
        .expect("ORCA")
        .flight_level(rules.general.flight_level);
    assert_eq!(
        crate::sim::movement::ground_pose::position_world_coord(&aircraft.position).z,
        flight_level
    );
}

/// No Unlimbo layer refuses a building on the playfield: Building
/// (`0x00440580..0x004415E6`), Techno (`0x006F6CA0`) and Object
/// (`0x005F4EC0`). Its own Can_Enter_Cell (`0x00449440`) does, through each
/// foundation cell's Is_Clear_To_Build (`0x0047C620`), unless CanPlaceAt
/// (`0x00464AC0`) admits a `PlaceAnywhere=` type first. Cell (5,5) lies just
/// outside this playfield.
#[test]
fn a_place_anywhere_building_is_placed_just_outside_the_playfield() {
    let rules = constructor_rules();
    let mut sim = Simulation::with_seed(0x2393);
    install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
    install_constructor_flat_terrain(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
    );
    install_american_house(&mut sim.interner, &mut sim.houses);
    let held = sim
        .construct_object_limbo_at_height(
            "ANYWHERE",
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("construct held building");
    assert_eq!(
        sim.reveal_constructed_object_at_height(
            held,
            5,
            5,
            0,
            0,
            PlacementEvidence::EvaluateMark,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        Some(held)
    );
}

#[test]
fn diagnostic_construction_spends_one_word_and_leaves_the_numeric_id_cursor_alone() {
    let mut sim = Simulation::with_seed(519);
    sim.native_unique_ids = Some(NativeUniqueIdCursor::test_at_current_value(618));
    let mut rng = sim.scenario_rng.clone();
    let owner = sim.interner.intern("Americans");
    let unit = sim.interner.intern("MTNK");
    for cell in 1..=4 {
        let id = sim.insert_synthetic_techno_for_diagnostics(
            cell,
            2,
            0,
            0,
            owner,
            Health::new(100),
            unit,
            EntityCategory::Unit,
            0,
            6,
            true,
        );
        let entity = sim.entities().get(id).unwrap();
        assert_eq!(entity.stable_id(), id);
        assert_eq!(entity.native_unique_id(), 0);
        assert_eq!(entity.techno_ctor_random_word(), rng.next_u32() as u16);
        assert_eq!(sim.scenario_rng.logical_state(), rng.logical_state());
        assert_eq!(sim.native_unique_ids.as_ref().unwrap().current_raw(), 618);
    }
}

fn signed_health_rules(strength: i32) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=UNIT\n[AircraftTypes]\n0=AIR\n[InfantryTypes]\n0=INF\n[BuildingTypes]\n0=BLD\n\
         [UNIT]\nStrength={strength}\nSpeed=4\n[AIR]\nStrength={strength}\nSpeed=4\n\
         [INF]\nStrength={strength}\nSpeed=4\n[BLD]\nStrength={strength}\nFoundation=1x1\n"
    ))).unwrap()
}

fn native_health_class(kind: &str) -> (EntityCategory, &'static str) {
    match kind {
        "unit" => (EntityCategory::Unit, "UNIT"),
        "aircraft" => (EntityCategory::Aircraft, "AIR"),
        "infantry" => (EntityCategory::Infantry, "INF"),
        "building" => (EntityCategory::Structure, "BLD"),
        other => panic!("unknown native class {other}"),
    }
}

#[test]
fn signed_constructor_and_authored_health_consume_original_corpus() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/object_health.json",
    ))
    .unwrap();
    assert_eq!(corpus["constructors"].as_array().unwrap().len(), 32);
    assert_eq!(corpus["map_health"].as_array().unwrap().len(), 416);
    for row in corpus["constructors"].as_array().unwrap() {
        let input = &row["input"];
        let (category, name) = native_health_class(input["kind"].as_str().unwrap());
        let strength = input["strength"].as_i64().unwrap() as i32;
        let rules = signed_health_rules(strength);
        let mut sim = Simulation::with_seed(7);
        let entity = construct_runtime_techno(
            &mut sim.substrate,
            &mut sim.interner,
            &sim.session,
            sim.object_placement_scope.depth(),
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &sim.houses,
            name,
            "Americans",
            6,
            5,
            0,
            0,
            &rules,
        )
        .unwrap();
        let (entity, hot, voxel_recoil) = entity;
        assert_eq!(entity.category(), category);
        assert_eq!(
            hot.health().current(),
            row["output"]["actual"].as_i64().unwrap() as i32,
            "{row}"
        );
        // The estimate lives in the object's store row, which the spawn
        // boundary seeds from the admitted health as the object joins it.
        let id =
            Simulation::create_limbo(
                &mut sim.substrate,
                &mut sim.houses,
                entity,
                hot,
                voxel_recoil,
                None,
            );
        assert_eq!(
            sim.substrate.entities.estimated_health(id).unwrap().get(),
            row["output"]["estimated"].as_i64().unwrap() as i32,
            "{row}"
        );
    }
    for row in corpus["map_health"].as_array().unwrap() {
        let input = &row["input"];
        let (category, _) = native_health_class(input["kind"].as_str().unwrap());
        assert_eq!(
            authored_health::authored_health(
                category,
                input["authored"].as_i64().unwrap() as i32,
                input["strength"].as_i64().unwrap() as i32
            ),
            row["output"]["actual"].as_i64().unwrap() as i32,
            "{row}"
        );
    }
}

#[test]
fn aircraft_spawn_initializes_both_facings_without_a_turret_flag() {
    // Native rate observations plus the traced Unlimbo snaps at6F6DAA/414417.
    // Exercise both authored and runtime consumers of component construction.
    let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/facing_class.json",
    ))
    .unwrap();
    for row in rows.as_array().unwrap().iter().filter(|row| {
        row["input"]["rate_constructor"] == false
            && row["input"]["start"] == 100
            && row["input"]["operations"].as_array().unwrap().len() == 9
    }) {
        let rot = row["input"]["rot"].as_i64().unwrap();
        let rate = &row["observations"][0]["rate"];
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[AircraftTypes]\n0=AIR\n[AIR]\nStrength=100\nTurret=no\nROT={rot}\n"
        )))
        .unwrap();
        for direction in [0, 64, 255] {
            let mut sim = Simulation::with_seed(7);
            sim.session.set_binary_frame_for_test(100);
            let (runtime, runtime_hot, _voxel_recoil) = construct_runtime_techno(
                &mut sim.substrate,
                &mut sim.interner,
                &sim.session,
                sim.object_placement_scope.depth(),
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &sim.houses,
                "AIR",
                "Americans",
                6,
                5,
                direction,
                0,
                &rules,
            )
            .unwrap();
            let mut placement = map_entity("AIR", EntityCategory::Aircraft, (6, 5));
            placement.facing = direction;
            assert_eq!(sim.spawn_from_map(&[placement], Some(&rules)), 1);
            let authored = sim.substrate.entities.values().next().unwrap();
            let authored_facing = sim
                .substrate
                .entities
                .body_facing(authored.stable_id())
                .unwrap();
            for (body_facing, entity) in [(runtime_hot.body_facing(), &runtime), (authored_facing, authored)] {
                for facing in [body_facing, entity.barrel_facing.unwrap()] {
                    assert_eq!(
                        serde_json::json!(facing.rot_per_frame()),
                        *rate,
                        "ROT={rot}"
                    );
                    assert_eq!(facing.destination(), u16::from(direction) << 8);
                    assert_eq!(facing.current(100), u16::from(direction) << 8);
                    assert_eq!(facing.timer_start_frame(), Some(100));
                    assert!(!facing.is_rotating(100));
                }
            }
        }
    }
}

#[test]
fn aircraft_ammo_initialization_matches_native_for_authored_and_runtime_objects() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_attack_release.json",
    ))
    .unwrap();
    let rows = corpus["initialization"].as_array().unwrap();
    assert_eq!(rows.len(), 21);
    for row in rows {
        let maximum = row["input"]["maximum"].as_i64().unwrap() as i32;
        let initial = row["input"]["initial"].as_i64().unwrap() as i32;
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[AircraftTypes]\n0=AIR\n[AIR]\nStrength=150\nAmmo={maximum}\nInitialAmmo={initial}\n"
        )))
        .unwrap();
        let mut sim = Simulation::with_seed(7);
        let (runtime, _runtime_hot, _voxel_recoil) = construct_runtime_techno(
            &mut sim.substrate,
            &mut sim.interner,
            &sim.session,
            sim.object_placement_scope.depth(),
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &sim.houses,
            "AIR",
            "Americans",
            6,
            5,
            0,
            0,
            &rules,
        )
        .unwrap();
        let placement = map_entity("AIR", EntityCategory::Aircraft, (6, 5));
        assert_eq!(sim.spawn_from_map(&[placement], Some(&rules)), 1);
        let authored = sim.substrate.entities.values().next().unwrap();
        for entity in [&runtime, authored] {
            let ammo = entity.ammo().unwrap();
            assert_eq!(
                ammo.current(),
                row["ammo"].as_i64().unwrap() as i32,
                "{row}"
            );
            assert_eq!(ammo.max(), maximum);
            assert!(!ammo.release_pending());
        }
    }
}

#[test]
fn map_admission_uses_class_health_and_rejects_unresolved_types() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/object_health.json",
    ))
    .unwrap();
    for row in corpus["map_health"].as_array().unwrap() {
        let input = &row["input"];
        let strength = input["strength"].as_i64().unwrap() as i32;
        if ![100, 65536].contains(&strength) {
            continue;
        }
        let rules = signed_health_rules(strength);
        let (category, name) = native_health_class(input["kind"].as_str().unwrap());
        let mut sim = Simulation::with_seed(9);
        let mut placement = map_entity(name, category, (6, 5));
        placement.health = input["authored"].as_i64().unwrap() as i32;
        assert_eq!(sim.spawn_from_map(&[placement], Some(&rules)), 1, "{row}");
        let (entity_id, _, core) = sim.substrate.entities.iter_with_core().next().unwrap();
        assert_eq!(
            core.health().current(),
            row["output"]["actual"].as_i64().unwrap() as i32,
            "{row}"
        );
        assert_eq!(
            sim.substrate
                .entities
                .estimated_health(entity_id)
                .unwrap()
                .get(),
            row["output"]["estimated"].as_i64().unwrap() as i32,
            "{row}"
        );
    }
    let rules = signed_health_rules(100);
    for kind in ["unit", "aircraft", "infantry", "building"] {
        let (category, _) = native_health_class(kind);
        let mut sim = Simulation::with_seed(9);
        let before = sim.scenario_rng.logical_state();
        let missing = map_entity("MISSING", category, (6, 5));
        let wrong_class = map_entity(
            if category.is_unit() {
                "BLD"
            } else {
                "UNIT"
            },
            category,
            (6, 5),
        );
        assert_eq!(sim.spawn_from_map(&[missing, wrong_class], Some(&rules)), 0);
        assert_eq!(sim.scenario_rng.logical_state(), before);
        assert!(sim.substrate.entities.is_empty());
    }
}

/// The real map reader's Unit line reaches the shared component installer,
/// which attaches the type's `AttachEffect.AttachTypes` list: each catalog
/// name once, paired with its index's `DurationOverrides`/`Delays` and the
/// documented defaults for an absent list.
#[test]
fn map_spawn_attaches_the_type_attach_effect_list() {
    use crate::map::entities::parse_map_entities;

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AttachEffectTypes]\n0=ARMOR\n1=SPEEDUP\n\n\
         [ARMOR]\nDuration=40\n\n\
         [SPEEDUP]\nDuration=60\n\n\
         [VehicleTypes]\n0=MTNK\n\n\
         [MTNK]\nName=Apocalypse\nStrength=300\nSpeed=6\n\
         AttachEffect.AttachTypes=ARMOR,SPEEDUP,MISSING\n\
         AttachEffect.DurationOverrides=12,0\n\
         AttachEffect.Delays=5,7\n\
         AttachEffect.InitialDelays=3\n",
    ))
    .expect("attach effect rules");
    let placements = parse_map_entities(
        &IniFile::from_str("[Units]\n0=Americans,MTNK,256,30,40,0,Guard,None\n"),
        4,
    );
    assert_eq!(placements.len(), 1, "the map reader keeps the Unit line");

    let mut sim = Simulation::with_seed(0xAE6);
    install_american_house(&mut sim.interner, &mut sim.houses);
    assert_eq!(sim.spawn_from_map(&placements, Some(&rules)), 1);
    let entity = sim
        .substrate
        .entities
        .values()
        .next()
        .expect("spawned unit");
    let instances = entity.phobos_attach_effects().instances();
    assert_eq!(instances.len(), 2, "only catalog names attach");
    assert_eq!(instances[0].type_index(), 0, "ARMOR keeps its list index");
    assert_eq!(
        instances[0].remaining(),
        12,
        "index 0 takes its DurationOverrides entry"
    );
    assert_eq!(instances[1].type_index(), 1, "SPEEDUP keeps its list index");
    assert_eq!(
        instances[1].remaining(),
        60,
        "a zero override keeps the type's Duration"
    );
    assert!(
        !instances[0].is_active(true),
        "InitialDelays=3 holds the effect inactive until its first AI frames"
    );
}

/// A Slave Miner that is made and found no place for: its slaves go with it,
/// in a recording at the end of the frame, as its destructor UnInits them
/// (`0x006F4571`).
#[test]
fn a_recorded_abandoned_slave_miners_slaves_go_at_the_end_of_the_frame() {
    use crate::rules::cncnet_client::CncnetClient::{V9_5_3, V9_5_4};
    use crate::rules::recording_rules::RecordingRules;
    for client in [None, Some(V9_5_3), Some(V9_5_4)] {
        let mut rules = constructor_rules();
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let mut sim = Simulation::new();
        let effects = &mut crate::sim::world::FrameEffects::default();
        let miner = sim
            .construct_object_limbo_at_height("SMIN", "YuriCountry", 5, 5, 0, 0, &rules, effects)
            .expect("Slave Miner");
        let slaves: Vec<u64> = sim
            .substrate
            .slave_manager(miner)
            .expect("its manager")
            .slaves()
            .collect();
        assert_eq!(slaves.len(), 2);
        assert!(sim.discard_constructed_limbo(miner, &rules, effects));
        assert!(!sim.substrate.entities.contains(miner));
        let left = |sim: &Simulation| {
            let entities = &sim.substrate.entities;
            slaves.iter().filter(|&&id| entities.contains(id)).count()
        };
        assert_eq!(
            left(&sim),
            if client.is_some() { 2 } else { 0 },
            "{client:?}"
        );
        sim.process_pending_delete();
        assert_eq!(left(&sim), 0, "{client:?}");
    }
}

#[path = "country_veterancy_tests.rs"]
mod country_veterancy_tests;
