use super::*;
use crate::map::resolved_terrain::DynamicTerrainCells;
use crate::map::resolved_terrain::RealCellBridgeFlags0x1180;
use crate::map::resolved_terrain::ResolvedTerrainCell;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ini_parser::IniFile;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::light_building;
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
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::spotlight::building_spotlight;
use crate::sim::world::techno_ai::selected_weapon_fire_error;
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
        *sim.scenario_rng =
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
        *sim.playfield_bounds = Some(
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
            let mut gate = GameEntity::new_at_frame_for_test(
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
            gate.mission.apply_test_fixture(MissionTestFixture {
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
            gate.lifecycle.set_in_limbo_for_test(false);
            gate.lifecycle.set_cell_marked_for_test(true);
            gate.set_in_playfield(true);
            sim.substrate.entities.insert(gate);
            sim.substrate.occupancy.add(
                cx,
                cy,
                1,
                MovementLayer::Ground,
                None,
                CellListInsertion::AppendBuilding,
            );
        }
        *sim.main_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["main"].as_str().unwrap());
        *sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(row["rng_before"]["scenario"].as_str().unwrap());
        *sim.mapgen_rng =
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
            entity.body_facing.current(sim.session.binary_frame()),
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
                .get(failed)
                .unwrap()
                .body_facing
                .current(sim.session.binary_frame()),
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

/// `UnitClass::Read_INI` queues and commences a map line's mission after
/// Unlimbo (`0x0074361B..0x0074363B`) for every Unit, miners included.
/// SOV03's Chrono Miner (`Civie2,CMIN,...,Sleep,06B56D1C`) sleeps instead of
/// keeping the Harvest its Unlimbo idle mode chose. An authored Harvest
/// leaves the miner harvesting.
#[test]
fn a_map_placed_chrono_miner_takes_its_authored_mission() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let place = |mission: &str| {
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 1);
        intern_rule_type_ids(&mut sim.interner, rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
        let ini = IniFile::from_str(&format!(
            "[Units]\n0=Russians,CMIN,256,16,16,64,{mission},None\n"
        ));
        let placements = crate::map::entities::parse_map_entities(&ini, 4);
        assert_eq!(sim.spawn_from_map(&placements, Some(rules)), 1);
        let miner = sim.substrate.entities.values().next().unwrap();
        assert!(miner.is_harvester());
        let id = miner.stable_id();
        (sim, id)
    };
    use crate::sim::mission::MissionType;
    let current = |sim: &Simulation, id: u64| {
        let mission = sim.substrate.entities.get(id).unwrap().mission.clone();
        (mission.current().known(), mission.queued().known())
    };

    let (sim, miner) = place("Sleep");
    assert_eq!(current(&sim, miner), (Some(MissionType::Sleep), None));

    let (sim, miner) = place("Harvest");
    assert_eq!(current(&sim, miner), (Some(MissionType::Harvest), None));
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
        let mut entity = GameEntity::new_at_frame_zero_for_test(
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
            &mut entity,
            rules.object("BASE"),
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
            let aircraft = authored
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
            }],
            &rules,
            &sim.interner,
            100,
        );
        let entity = sim.substrate.entities.get(id).unwrap();
        for facing in [entity.body_facing, entity.barrel_facing.unwrap()] {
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
            serde_json::json!(entity.turret_rotation_latch.is_set()),
            expected["rotating"]
        );
        // Match native load-time resets of Scenario RNG and the unsaved
        // active planner before comparing whole state and continuing both.
        *sim.scenario_rng = SimRng::new(0);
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
            TechnoConstructorInit::FreshScenario,
        )
        .unwrap()
        .unwrap();
        let row = if sight == 0 { &native[2] } else { &native[1] };
        assert_eq!(
            serde_json::json!(bytes(entity.seldom.discovery)),
            row["output"]["constructor"]["object"]
        );
        let (id, outcome) = sim.unlimbo_after_constructor_managers(
            entity,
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
        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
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
fn outside_reentry_clears_current_discovery_only_after_successful_alive_mark() {
    for (placement, alive, expected_b, expected_c) in [
        (PlacementEvidence::MarkFailed, true, true, false),
        (PlacementEvidence::MarkSucceeded, true, false, true),
        (PlacementEvidence::MarkSucceeded, false, true, true),
    ] {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\nSight=8\n",
        ))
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
        let owner = sim.interner.get("Americans").unwrap();
        let other = sim.interner.intern("OtherHuman");
        sim.houses
            .register(crate::sim::house_state::HouseState::new(
                other, 0, None, true, 0, 10,
            ));
        sim.houses.reorder_for_test(&[owner, other]);
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let id = sim
            .spawn_object_at_height("E1", "Americans", 6, 5, 0, 0, &rules)
            .unwrap();
        assert!(sim.substrate.entities.get(id).unwrap().in_playfield());
        assert!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .discovery
                .discovered_by_current_house()
        );
        sim.change_owner(id, other);
        sim.object_conceal(id);
        assert!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .discovery
                .discovered_by_current_house(),
            "other human Conceal retains historical B"
        );
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .lifecycle
            .set_object_alive_for_test(alive);
        // Caller-supplied successful Mark admits an outside cell, as existing
        // release callers can. Techno6F6CB8 returns after failed Object Mark
        // before the membership writer6F6CFE, retaining the prior true byte.
        // Only successful Mark reaches that writer and the mode-one query.
        let result = sim.reveal_constructed_object_at_height(
            id,
            5,
            5,
            0,
            0,
            placement,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(result.is_some(), placement != PlacementEvidence::MarkFailed);
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            entity.in_playfield(),
            placement == PlacementEvidence::MarkFailed
        );
        assert!(!entity.seldom.discovery.owned_by_current_house());
        assert_eq!(
            entity.seldom.discovery.discovered_by_current_house(),
            expected_b
        );
        assert_eq!(
            entity.seldom.discovery.discovered_by_other_house(),
            expected_c
        );
        assert_eq!(
            sim.substrate.occupancy.contains_entity(5, 5, id),
            placement != PlacementEvidence::MarkFailed
        );
    }
}

#[test]
fn first_nonhuman_owner_entry_queues_hunt_from_ambush_but_repeat_does_not() {
    use crate::sim::mission::{MissionId, MissionType};
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\nSight=8\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    ))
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
    let current = sim.interner.get("Americans").unwrap();
    let other = sim.interner.intern("Computer1");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            other, 0, None, false, 0, 10,
        ));
    sim.houses.reorder_for_test(&[current, other]);
    sim.session.set_current_house_for_test(Some(current));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let id = sim
        .construct_object_limbo_at_height(
            "E1",
            "Computer1",
            6,
            5,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let ambush = MissionId::from_known(MissionType::Ambush);
    let hunt = MissionId::from_known(MissionType::Hunt);
    let guard = MissionId::from_known(MissionType::Guard);
    // TechnoClass::Unlimbo runs Enter_Idle_Mode and Commence (`0x006F6E2A`)
    // before FootClass::Unlimbo's owner discovery (`0x004D722F`), so a
    // queued Ambush is already replaced by Guard when discovery looks.
    crate::sim::mission::authority::queue_entity_mission_deferred(
        sim.substrate.entities.get_mut(id).unwrap(),
        ambush,
    );
    assert!(
        sim.reveal_constructed_object_at_height(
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
    let entity = sim.substrate.entities.get(id).unwrap();
    assert!(entity.seldom.discovery.discovered_by_other_house());
    assert_eq!(entity.mission.current(), guard);
    assert_eq!(entity.mission.queued(), MissionId::NONE);
    // The discovery arm itself (`TechnoClass 0x006F4960`, reached again when
    // another house first sees the object): an Ambush queue on a computer
    // house's object turns to Hunt on the first entry only.
    for first in [true, false] {
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity
            .seldom
            .discovery
            .set_discovered_by_other_house_for_test(!first);
        entity
            .mission
            .apply_test_fixture(crate::sim::mission::state::MissionTestFixture {
                current: MissionId::NONE,
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: 0,
                ai_counter: 0,
                dispatch_timer: crate::sim::mission::timer::MissionDispatchTimer::at_frame(0),
            });
        crate::sim::mission::authority::queue_entity_mission_deferred(entity, ambush);
        assert_eq!(entity.mission.effective(), ambush);
        sim.discover_techno(id, other, crate::sim::world::UninitContext::default());
        let entity = sim.substrate.entities.get(id).unwrap();
        assert!(entity.seldom.discovery.discovered_by_other_house());
        assert_eq!(entity.mission.queued(), if first { hunt } else { ambush });
        assert_eq!(
            entity.mission.current(),
            MissionId::NONE,
            "Queue(false) does not commence"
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
            TechnoConstructorInit::FreshScenario,
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            entity.seldom.sight.range(),
            sight,
            "the native signed Type Sight survives construction"
        );
        assert_eq!(entity.seldom.sight.is_zero(), sight == 0);
        let (id, outcome) = sim.unlimbo_after_constructor_managers(
            entity,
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

#[test]
fn infantry_owner_discovery_leaves_building_power_radar_and_spysat_inputs_unchanged() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n[BuildingTypes]\n0=OBS\n\
         [E1]\nStrength=100\nSpeed=4\nSight=8\n\
         [OBS]\nStrength=500\nFoundation=1x1\nPower=100\nRadar=yes\nSpySat=yes\nSight=8\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(18);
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
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    assert_eq!(
        sim.spawn_from_map(
            &[map_entity("OBS", EntityCategory::Structure, (6, 5))],
            Some(&rules),
        ),
        1
    );
    sim.advance_tick(&[], Some(&rules), None, None, 66);
    let before = (
        sim.power_states[&owner].total_output(),
        sim.power_states[&owner].total_drain(),
        crate::sim::radar::has_radar_for_owner(&sim, &rules, "Americans"),
        sim.houses[&owner].spy_sat_active(),
    );
    let id = sim
        .spawn_object("E1", "Americans", 7, 5, 0, &rules)
        .unwrap();
    assert!(
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .seldom
            .discovery
            .discovered_by_current_house()
    );
    sim.advance_tick(&[], Some(&rules), None, None, 66);
    let after = (
        sim.power_states[&owner].total_output(),
        sim.power_states[&owner].total_drain(),
        crate::sim::radar::has_radar_for_owner(&sim, &rules, "Americans"),
        sim.houses[&owner].spy_sat_active(),
    );
    assert_eq!(before, (100, 0, true, true));
    assert_eq!(after, before);
}

#[test]
fn building_light_allocates_only_after_authored_or_held_placement_succeeds() {
    // A campaign Unlimbo lights its building (`0x00440D6C..0x00440E02`) only
    // after a successful placement. Exercise both actual Unlimbo paths,
    // including failed marks.
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=GALITE\n[GALITE]\nStrength=100\n\
         LightVisibility=5000\nLightIntensity=.2\n",
    ))
    .unwrap();
    let mut authored = Simulation::with_seed(0x1a41);
    install_constructor_test_playfield(&mut authored.playfield_bounds, &mut authored.session);
    assert_eq!(
        authored.spawn_from_map(
            &[map_entity("GALITE", EntityCategory::Structure, (6, 5))],
            Some(&rules),
        ),
        1
    );
    let (&authored_id, source) = authored
        .lighting_sources
        .buildings()
        .first_key_value()
        .unwrap();
    assert!(source.active);
    assert_eq!(
        (source.center_x, source.center_y),
        (6 * 256 + 128, 5 * 256 + 128)
    );
    assert_eq!(authored.lighting_sources.pending().len(), 1);
    authored.lighting_sources.discard_pending();
    authored
        .lighting_sources
        .set_building_light_active(authored_id, false);
    light_building(
        &authored.substrate.entities,
        &authored.interner,
        &mut authored.lighting_sources,
        authored_id,
        &rules,
    );
    assert!(
        authored.lighting_sources.buildings()[&authored_id].active,
        "the light block Enables an existing614 (0x00554A60)"
    );
    assert_eq!(authored.lighting_sources.pending().len(), 2);

    let mut held = Simulation::with_seed(0x1a42);
    install_constructor_test_playfield(&mut held.playfield_bounds, &mut held.session);
    let held_id = held
        .construct_object_limbo_at_height(
            "GALITE",
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("construct held lamp");
    assert!(held.lighting_sources.buildings().is_empty());
    assert!(held.lighting_sources.pending().is_empty());
    assert!(
        held.reveal_constructed_object_at_height(
            held_id,
            6,
            5,
            0,
            0,
            PlacementEvidence::MarkFailed,
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        )
        .is_none()
    );
    assert!(held.lighting_sources.buildings().is_empty());
    assert!(held.lighting_sources.pending().is_empty());
    let rng_after_constructor = held.scenario_rng.logical_state();
    assert_eq!(
        held.reveal_constructed_object_at_height(
            held_id,
            6,
            5,
            0,
            0,
            PlacementEvidence::EvaluateMark,
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ),
        Some(held_id)
    );
    assert_eq!(held.scenario_rng.logical_state(), rng_after_constructor);
    assert!(held.lighting_sources.buildings()[&held_id].active);
    assert_eq!(held.lighting_sources.pending().len(), 1);

    // Is_Clear_To_Build (`0x0047C620`) refuses (1,1), outside the playfield.
    let mut failed_new = Simulation::with_seed(0x1a43);
    install_constructor_test_playfield(&mut failed_new.playfield_bounds, &mut failed_new.session);
    install_constructor_flat_terrain(
        &mut failed_new.terrain_objects,
        &mut failed_new.houses,
        &mut failed_new.movement_pass_cache,
        &mut failed_new.map.resolved_terrain,
        &mut failed_new.map.shared_cell_dummy,
        &mut failed_new.map.real_cell_bridge_flags_0x1180,
        &mut failed_new.map.dynamic_terrain_cells,
        &mut failed_new.map.ice_cracks,
    );
    assert!(
        failed_new
            .spawn_object_at_height("GALITE", "Americans", 1, 1, 0, 0, &rules)
            .is_none()
    );
    assert!(failed_new.lighting_sources.buildings().is_empty());
    assert!(failed_new.lighting_sources.pending().is_empty());
}

/// A campaign Unlimbo skips the light block for a building the player has
/// not discovered on ground open to the player (`Cell+0x12C & 0x10`,
/// `0x00440D25..0x00440D4B`) and discovers it for the player instead
/// (`0x00440D61`). A human-owned one CellPUT missed, here on open but
/// unmapped ground, opens and so lights (`0x004466D5`).
#[test]
fn campaign_unlimbo_discovers_a_building_on_open_ground_instead_of_lighting_it() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=GALITE\n[GALITE]\nStrength=100\n\
         LightVisibility=5000\nLightIntensity=.2\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(0x1a44);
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
    let player = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(player));
    *sim.fog = crate::sim::vision::FogState::new(10, 10);
    sim.fog.set_ground_bits_for_test(player, 6, 5, 0x10);
    assert_eq!(
        sim.spawn_from_map(
            &[map_entity("GALITE", EntityCategory::Structure, (6, 5))],
            Some(&rules),
        ),
        1
    );
    let (&id, light) = sim
        .lighting_sources
        .buildings()
        .first_key_value()
        .expect("the opening lights the lamp");
    assert!(light.active);
    let lamp = sim.substrate.entities.get(id).unwrap();
    assert!(lamp.seldom.discovery.discovered_by_current_house());
    assert!(lamp.building_art.actually_placed());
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

/// Object's Unlimbo (`0x005F4F3C`) asks an Aircraft's own +1AC,
/// AircraftClass::Can_Enter_Cell (`0x004196B0`): in game mode 0 the current
/// house's aircraft is refused a cell its house has not mapped. Any other
/// game mode, or a mapped cell, admits it.
#[test]
fn an_aircraft_unlimbo_asks_the_aircraft_entry_query() {
    let rules = constructor_rules();
    let reveal = |game_mode_nonzero: bool, mapped: bool| {
        let mut sim = Simulation::with_seed(0x1a44);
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
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(game_mode_nonzero),
        );
        let owner = sim.interner.get("Americans").unwrap();
        sim.fog.set_width_for_test(10);
        sim.fog.set_height_for_test(10);
        if mapped {
            sim.fog.reveal_all_for_owner(owner);
        }
        assert_eq!(sim.fog.is_cell_revealed(owner, 6, 5), mapped);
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
        sim.substrate
            .entities
            .get_mut(held)
            .unwrap()
            .seldom
            .discovery
            .set_owned_by_current_house_for_test(true);
        sim.reveal_constructed_object_at_height(
            held,
            6,
            5,
            0,
            0,
            PlacementEvidence::EvaluateMark,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
    };
    assert_eq!(reveal(false, false), None);
    assert!(reveal(false, true).is_some());
    assert!(reveal(true, false).is_some());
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
                *sim.playfield_bounds,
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

fn assert_generated_projection_rejects_before_mutation(
    seed: u64,
    entities: &[MapEntity],
    table: &GeneratedTechnoInitTable,
    expected_error: GeneratedTechnoInitError,
) {
    let rules = constructor_rules();
    let mut sim = Simulation::with_seed(seed);
    install_american_house(&mut sim.interner, &mut sim.houses);
    let scenario_before = sim.scenario_rng.logical_state();
    let stable_id_before = sim.next_stable_object_id();
    let enter_order_before = sim.substrate.next_air_tracker_order.current();
    let occupancy_generation_before = sim.substrate.occupancy.generation();
    let raw_occupation_entries_before = sim.substrate.raw_cell_occupation.entry_count();

    assert_eq!(
        sim.spawn_generated_from_map_with_resolved(entities, &rules, None, table,),
        Err(expected_error)
    );
    assert_eq!(sim.scenario_rng.logical_state(), scenario_before);
    assert_eq!(sim.next_stable_object_id(), stable_id_before);
    assert_eq!(
        sim.substrate.next_air_tracker_order.current(),
        enter_order_before
    );
    assert_eq!(
        sim.substrate.occupancy.generation(),
        occupancy_generation_before
    );
    assert_eq!(sim.substrate.occupancy.occupied_cell_count(), 0);
    assert_eq!(sim.substrate.logic.len(), 0);
    assert!(sim.substrate.entities.is_empty());
    assert_eq!(
        sim.substrate.raw_cell_occupation.entry_count(),
        raw_occupation_entries_before
    );
    for entity in entities {
        assert!(sim.substrate.occupancy.is_empty_on_layer(
            entity.cell_x,
            entity.cell_y,
            MovementLayer::Ground,
        ));
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .ground_bits(entity.cell_x, entity.cell_y),
            0
        );
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .deck_bits(entity.cell_x, entity.cell_y),
            0
        );
    }
}

/// The constructor rules with an ore and a wall OverlayType: the match's
/// overlay table is its rules'.
fn constructor_overlay_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "{CONSTRUCTOR_RULES}\n[OverlayTypes]\n0=TESTORE\n1=TESTWALL\n\
         [TESTORE]\nTiberium=yes\nLand=Tiberium\n\
         [TESTWALL]\nWall=yes\nCrushable=yes\nLand=Wall\n"
    )))
    .expect("constructor overlay rules parse")
}

#[test]
fn techno_constructor_live_overlay_context_admits_ore_and_structural_bridge() {
    let seed = 0xC701_0017;
    let rules = constructor_overlay_rules();
    let registry = rules.overlay_registry();
    let mut sim = Simulation::with_seed(seed);
    install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
    *sim.playfield_bounds = Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -100,
        off_100: -100,
        off_104: 200,
        off_108: 200,
    });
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

    let ore_authored = (6, 5);
    let ore_runtime = (7, 5);
    let bridge_cell = (8, 5);
    {
        let bridge = sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(bridge_cell.0, bridge_cell.1)
            .unwrap();
        bridge.level = 3;
        bridge.bridge_deck_level = 7;
        bridge.has_bridge_deck = true;
        bridge.bridge_walkable = true;
        bridge.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    }
    *sim.map.bridge_state = Some(
        crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain(
            sim.map.resolved_terrain.as_ref().unwrap(),
            true,
            300,
        ),
    );
    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(10, 10);
    for cell in [ore_authored, ore_runtime, bridge_cell] {
        overlays.place_overlay(cell.0, cell.1, 0, 0);
    }
    *sim.map.overlay_grid = Some(overlays);

    assert_eq!(
        sim.spawn_from_map_with_resolved_and_overlay_registry(
            &[
                map_entity("MTNK", EntityCategory::Unit, ore_authored),
                MapEntity {
                    high: true,
                    ..map_entity("MTNK", EntityCategory::Unit, bridge_cell)
                },
            ],
            &rules,
            None,
            Some(registry),
        ),
        2,
    );
    let authored = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        (authored.position.rx(), authored.position.ry()),
        ore_authored
    );
    assert!(!authored.on_bridge());
    let bridge = sim.substrate.entities.get(2).unwrap();
    assert_eq!((bridge.position.rx(), bridge.position.ry()), bridge_cell);
    assert_eq!(bridge.position.z(), 7);
    assert!(bridge.on_bridge());
    assert_ne!(
        sim.substrate
            .raw_cell_occupation
            .deck_bits(bridge_cell.0, bridge_cell.1)
            & crate::sim::occupancy::VEHICLE_OCCUPATION_BIT,
        0,
    );

    let runtime = sim
        .spawn_object_with_overlay_registry(
            "MTNK",
            "Americans",
            ore_runtime.0,
            ore_runtime.1,
            0,
            &rules,
            registry,
        )
        .expect("non-wall overlay must not veto runtime Unit Unlimbo");
    assert_eq!(
        (
            sim.substrate.entities.get(runtime).unwrap().position.rx(),
            sim.substrate.entities.get(runtime).unwrap().position.ry()
        ),
        ore_runtime
    );

    let mut expected = SimRng::new(seed);
    for _ in 0..3 {
        let _ = expected.next_u32();
    }
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
}

#[test]
fn techno_constructor_wall_rejection_precedes_mutation_and_keeps_graph_draws_spent() {
    let seed = 0xC701_0018;
    let rules = constructor_overlay_rules();
    let registry = rules.overlay_registry();
    let mut sim = Simulation::with_seed(seed);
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
    let wall_cell = (6, 5);
    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(10, 10);
    overlays.place_overlay(wall_cell.0, wall_cell.1, 1, 0);
    // Unit73F0A0 reads the Cell's live overlay identity, which OverlayGrid
    // owns.
    *sim.map.overlay_grid = Some(overlays);

    let parent_id = sim
        .construct_object_limbo_at_height(
            "CARRIER",
            "Americans",
            2,
            2,
            9,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("constructor-complete carrier graph");
    let child_ids = sim
        .substrate
        .entities
        .get(parent_id)
        .unwrap()
        .spawn_manager()
        .unwrap()
        .slots()
        .iter()
        .filter_map(|slot| slot.spawn())
        .collect::<Vec<_>>();
    assert_eq!(child_ids.len(), 3);
    assert!(
        sim.reveal_constructed_object_at_height_with_overlay_context(
            parent_id,
            wall_cell.0,
            wall_cell.1,
            0x80,
            7,
            PlacementEvidence::EvaluateMark,
            &rules,
            Some(registry),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_none()
    );
    let rejected = sim.substrate.entities.get(parent_id).unwrap();
    assert_eq!(
        (
            rejected.position.rx(),
            rejected.position.ry(),
            rejected.position.z()
        ),
        (0, 0, 0)
    );
    assert_eq!(rejected.body_facing.destination(), 9 << 8);
    assert!(rejected.lifecycle.in_limbo() && !rejected.lifecycle.cell_marked());
    assert!(
        child_ids
            .iter()
            .all(|id| sim.substrate.entities.contains(*id))
    );

    let mut expected = SimRng::new(seed);
    for _ in 0..4 {
        let _ = expected.next_u32();
    }
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    assert!(sim.discard_constructed_limbo(
        parent_id,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.substrate.entities.is_empty());
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
}

#[test]
#[ignore = "slow; CI runs it"]
fn techno_constructor_raw_entity_constructor_is_world_spawn_only() {
    fn collect_rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read source directory") {
            let path = entry.expect("read source entry").path();
            if path.is_dir() {
                collect_rust_files(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    let root = crate::test_fixture::checkout_root();
    let mut files = Vec::new();
    collect_rust_files(&root.join("src"), &mut files);
    let needle = ["GameEntity::", "new_at_frame_from_constructor_word("].concat();
    let mut owners = Vec::new();
    for path in files {
        let source = std::fs::read_to_string(&path).expect("read Rust source");
        let count = source.matches(&needle).count();
        if count != 0 {
            let relative = path
                .strip_prefix(root)
                .expect("source under manifest root")
                .to_string_lossy()
                .replace('\\', "/");
            owners.push(relative);
        }
    }
    owners.sort();
    assert_eq!(
        owners,
        vec![
            "src/sim/world/world_spawn.rs".to_string(),
            "src/sim/world/world_spawn/construction.rs".to_string(),
        ]
    );

    let production_zero_helper = ["new_at_frame_", "zero_for_diagnostics"].concat();
    let game_entity_source = std::fs::read_to_string(root.join("src/sim/game_entity.rs"))
        .expect("read GameEntity source");
    assert!(
        !game_entity_source.contains(&production_zero_helper),
        "production diagnostics must not synthesize a Techno constructor word"
    );
}

#[test]
fn techno_constructor_diagnostic_path_is_simulation_owned_and_draws_once() {
    let seed = 0xC701_0006;
    let mut sim = Simulation::with_seed(seed);
    let mut expected = SimRng::new(seed);
    let expected_word = (expected.next_u32() & 0xFFFF) as u16;
    let owner = sim.interner.intern("Americans");
    let type_ref = sim.interner.intern("GACNST");

    let stable_id = insert_synthetic_techno_for_diagnostics(
        &mut sim.substrate,
        &mut sim.scenario_rng,
        sim.session.binary_frame(),
        10,
        12,
        0,
        0,
        owner,
        Health::new(1000),
        type_ref,
        EntityCategory::Structure,
        0,
        6,
        false,
    );

    assert_eq!(stable_id, 1);
    assert_eq!(
        sim.substrate
            .entities
            .get(stable_id)
            .expect("diagnostic Techno stored")
            .techno_ctor_random_word(),
        expected_word
    );
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
}

#[test]
fn techno_constructor_runtime_fresh_paths_draw_once_after_type_resolution() {
    let seed = 0xC701_0001;
    let rules = constructor_rules();
    let mut sim = Simulation::with_seed(seed);
    install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
    // BASE fails at (1,1), outside the playfield: Is_Clear_To_Build
    // (`0x0047C620`) refuses it.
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
    let mut expected = SimRng::new(seed);

    let before_invalid = sim.scenario_rng.logical_state();
    assert!(
        sim.spawn_object("MISSING", "Americans", 1, 1, 0, &rules)
            .is_none()
    );
    assert_eq!(sim.scenario_rng.logical_state(), before_invalid);

    let placed_word = (expected.next_u32() & 0xFFFF) as u16;
    let placed = sim
        .spawn_object("MTNK", "Americans", 6, 5, 0, &rules)
        .expect("placed runtime Techno");
    assert_eq!(
        sim.substrate
            .entities
            .get(placed)
            .unwrap()
            .techno_ctor_random_word(),
        placed_word
    );

    let _failed_word = (expected.next_u32() & 0xFFFF) as u16;
    assert!(
        sim.spawn_object("BASE", "Americans", 1, 1, 0, &rules)
            .is_none()
    );
    assert!(sim.substrate.entities.get(2).is_none());

    let limbo_word = (expected.next_u32() & 0xFFFF) as u16;
    let limbo = sim
        .spawn_object_limbo_at_height("E1", "Americans", 6, 6, 0, 0, &rules)
        .expect("limbo runtime Techno");
    let limbo_entity = sim.substrate.entities.get(limbo).unwrap();
    assert_eq!(limbo_entity.techno_ctor_random_word(), limbo_word);
    assert!(limbo_entity.lifecycle.in_limbo());
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
}

#[test]
fn techno_constructor_manager_pools_draw_parent_then_children_and_cancel_as_one_graph() {
    {
        let seed = 0xC701_0010;
        let rules = constructor_rules();
        let mut sim = Simulation::with_seed(seed);
        install_american_house(&mut sim.interner, &mut sim.houses);
        let mut expected = SimRng::new(seed);
        let words = (0..4)
            .map(|_| (expected.next_u32() & 0xFFFF) as u16)
            .collect::<Vec<_>>();

        let parent_id = sim
            .construct_object_limbo_at_height(
                "CARRIER",
                "Americans",
                0,
                0,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("factory-held carrier constructor");
        let parent = sim
            .substrate
            .entities
            .get(parent_id)
            .expect("carrier parent");
        assert_eq!(parent.techno_ctor_random_word(), words[0]);
        let child_ids = parent
            .spawn_manager()
            .expect("constructor spawn manager")
            .slots()
            .iter()
            .map(|slot| slot.spawn().expect("constructor-filled spawn slot"))
            .collect::<Vec<_>>();
        assert_eq!(child_ids, vec![2, 3, 4]);
        for (index, child_id) in child_ids.iter().copied().enumerate() {
            let child = sim.substrate.entities.get(child_id).expect("spawn child");
            assert_eq!(child.techno_ctor_random_word(), words[index + 1]);
            assert_eq!(child.seldom.spawn_owner_id.owner(), Some(parent_id));
            assert!(child.lifecycle.in_limbo() && !child.lifecycle.cell_marked());
        }
        assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());

        let after_constructor = sim.scenario_rng.logical_state();
        assert!(sim.discard_constructed_limbo(
            parent_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ));
        assert!(sim.substrate.entities.is_empty());
        assert_eq!(sim.scenario_rng.logical_state(), after_constructor);
    }
    {
        let seed = 0xC701_0011;
        let rules = constructor_rules();
        let mut sim = Simulation::with_seed(seed);
        install_american_house(&mut sim.interner, &mut sim.houses);
        let mut expected = SimRng::new(seed);
        let words = (0..3)
            .map(|_| (expected.next_u32() & 0xFFFF) as u16)
            .collect::<Vec<_>>();

        let parent_id = sim
            .construct_object_limbo_at_height(
                "SMIN",
                "Americans",
                0,
                0,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("factory-held slave miner constructor");
        let slave_ids = sim
            .substrate
            .entities
            .get(parent_id)
            .and_then(|parent| parent.slave_manager())
            .expect("constructor slave manager")
            .slaves()
            .collect::<Vec<_>>();
        assert_eq!(slave_ids, vec![2, 3]);
        assert_eq!(
            sim.substrate
                .entities
                .get(parent_id)
                .unwrap()
                .techno_ctor_random_word(),
            words[0]
        );
        for (index, slave_id) in slave_ids.iter().copied().enumerate() {
            let slave = sim.substrate.entities.get(slave_id).expect("slave child");
            assert_eq!(slave.techno_ctor_random_word(), words[index + 1]);
            assert_eq!(slave.seldom.slave.owner(), Some(parent_id));
            assert!(slave.lifecycle.in_limbo() && !slave.lifecycle.cell_marked());
        }
        assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());

        let after_constructor = sim.scenario_rng.logical_state();
        assert!(sim.discard_constructed_limbo(
            parent_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default()
        ));
        assert!(sim.substrate.entities.is_empty());
        assert_eq!(sim.scenario_rng.logical_state(), after_constructor);
    }
}

#[test]
fn techno_constructor_manager_pools_survive_delivery_without_reconstruction() {
    let rules = constructor_rules();
    for (seed, parent_type, expected_child_count) in [
        (0xC701_0012, "CARRIER", 3usize),
        (0xC701_0013, "SMIN", 2usize),
    ] {
        let mut sim = Simulation::with_seed(seed);
        install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
        let parent_id = sim
            .construct_object_limbo_at_height(
                parent_type,
                "Americans",
                0,
                0,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("held manager parent");
        let child_ids = if parent_type == "CARRIER" {
            sim.substrate
                .entities
                .get(parent_id)
                .unwrap()
                .spawn_manager()
                .unwrap()
                .slots()
                .iter()
                .filter_map(|slot| slot.spawn())
                .collect::<Vec<_>>()
        } else {
            sim.substrate
                .entities
                .get(parent_id)
                .unwrap()
                .slave_manager()
                .unwrap()
                .slaves()
                .collect::<Vec<_>>()
        };
        assert_eq!(child_ids.len(), expected_child_count);
        let after_constructor = sim.scenario_rng.logical_state();

        assert_eq!(
            sim.reveal_constructed_object_at_height(
                parent_id,
                6,
                5,
                0,
                0,
                PlacementEvidence::EvaluateMark,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            ),
            Some(parent_id)
        );
        assert_eq!(sim.scenario_rng.logical_state(), after_constructor);
        let retained_ids = if parent_type == "CARRIER" {
            sim.substrate
                .entities
                .get(parent_id)
                .unwrap()
                .spawn_manager()
                .unwrap()
                .slots()
                .iter()
                .filter_map(|slot| slot.spawn())
                .collect::<Vec<_>>()
        } else {
            sim.substrate
                .entities
                .get(parent_id)
                .unwrap()
                .slave_manager()
                .unwrap()
                .slaves()
                .collect::<Vec<_>>()
        };
        assert_eq!(retained_ids, child_ids);
    }
}

#[test]
fn techno_constructor_failed_parent_placement_discards_both_manager_pool_kinds_without_rewind() {
    let rules = constructor_rules();
    for (seed, parent_type, draw_count) in [
        (0xC701_0014, "CARRIER", 4usize),
        (0xC701_0015, "SMIN", 3usize),
    ] {
        let mut sim = Simulation::with_seed(seed);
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
        let mut expected = SimRng::new(seed);
        // UnitClass::Can_Enter_Cell refuses the parent on the authored
        // blocker's cell; the blocker took one draw first.
        assert_eq!(
            sim.spawn_from_map(
                &[map_entity("MTNK", EntityCategory::Unit, (6, 5))],
                Some(&rules),
            ),
            1
        );
        for _ in 0..=draw_count {
            let _ = expected.next_u32();
        }

        assert!(
            sim.spawn_object_at_height(parent_type, "Americans", 6, 5, 0, 0, &rules)
                .is_none()
        );
        assert_eq!(sim.substrate.entities.len(), 1);
        assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    }
}

#[test]
fn techno_constructor_unit_can_enter_rejection_discards_eager_pool_without_refunding_draws() {
    let seed = 0xC701_0016;
    let rules = constructor_rules();
    let mut sim = Simulation::with_seed(seed);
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
    let mut expected = SimRng::new(seed);

    let blocker_word = (expected.next_u32() & 0xFFFF) as u16;
    assert_eq!(
        sim.spawn_from_map(
            &[map_entity("MTNK", EntityCategory::Unit, (6, 5))],
            Some(&rules),
        ),
        1
    );
    // Authored placement retains nonzero A8E7AC and skips Object5F4F1B's
    // class gate (saved unit_unlimbo.json authored_rows). Runtime placement
    // outside that scope still asks UnitClass::Can_Enter_Cell. Its parent and
    // three SpawnManager children are constructed before that refusal.
    assert!(!object_placement_scope_active(
        sim.object_placement_scope.depth()
    ));
    for _ in 0..4 {
        let _ = expected.next_u32();
    }
    assert!(
        sim.spawn_object("CARRIER", "Americans", 6, 5, 0, &rules)
            .is_none()
    );
    let blocker_id = 1;
    assert_eq!(
        sim.substrate
            .entities
            .get(blocker_id)
            .unwrap()
            .techno_ctor_random_word(),
        blocker_word
    );

    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    assert_eq!(sim.next_stable_object_id(), 6);
    assert_eq!(sim.substrate.entities.len(), 1);
    let blocker = sim.substrate.entities.get(blocker_id).unwrap();
    assert!(blocker.lifecycle.cell_marked() && !blocker.lifecycle.in_limbo());
    assert!(
        sim.substrate.entities.values().all(|entity| {
            !matches!(sim.interner.resolve(entity.type_ref()), "CARRIER" | "HORN")
        })
    );
}

#[test]
fn techno_constructor_fixed_map_uses_native_category_order_after_prior_mark_draw() {
    let seed = 0xC701_0002;
    let rules = constructor_rules();
    let mut sim = Simulation::with_seed(seed);
    install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
    install_american_house(&mut sim.interner, &mut sim.houses);
    let mut expected = SimRng::new(seed);
    assert_eq!(sim.scenario_rng.next_u32(), expected.next_u32());
    let mut invalid_owner = map_entity("MTNK", EntityCategory::Unit, (3, 3));
    invalid_owner.owner = "UnresolvableHouse".to_string();
    let entities = vec![
        map_entity("MISSING", EntityCategory::Unit, (2, 2)),
        invalid_owner,
        map_entity("MTNK", EntityCategory::Unit, (6, 5)),
        map_entity("ORCA", EntityCategory::Aircraft, (7, 5)),
        map_entity("E1", EntityCategory::Infantry, (8, 5)),
        map_entity("BASE", EntityCategory::Structure, (9, 5)),
        map_entity("BASE", EntityCategory::Structure, (1, 1)),
    ];
    let expected_words: Vec<u16> = (0..5)
        .map(|_| (expected.next_u32() & 0xFFFF) as u16)
        .collect();

    // Authored scope skips ordinary admission at Object5F4F1B, so the fifth
    // outside BASE remains a live marked object. Techno6F6CFE still publishes
    // its actual outside membership; scope does not make that byte true.
    assert_eq!(sim.spawn_from_map(&entities, Some(&rules)), 5);
    let actual_words: Vec<u16> = sim
        .substrate
        .entities
        .values()
        .map(|entity| entity.techno_ctor_random_word())
        .collect();
    assert_eq!(actual_words, expected_words);
    let outside = sim.substrate.entities.get(5).unwrap();
    assert_eq!((outside.position.rx(), outside.position.ry()), (1, 1));
    assert!(!outside.in_playfield());
    assert!(outside.lifecycle.object_alive());
    assert!(outside.lifecycle.cell_marked() && !outside.lifecycle.in_limbo());
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
}

#[test]
fn techno_constructor_generated_projection_installs_without_a_second_draw() {
    let rules = constructor_rules();
    let entity = map_entity("MTNK", EntityCategory::Unit, (7, 9));
    let table = GeneratedTechnoInitTable::try_new([GeneratedTechnoInit {
        entity_index: 0,
        techno_type: "MTNK".to_string(),
        cell: (7, 9),
        techno_ctor_random_word: 0xA55A,
        native_unique_id: -17,
    }])
    .unwrap();
    let mut sim = Simulation::with_seed(0xC701_0003);
    install_american_house(&mut sim.interner, &mut sim.houses);
    let before = sim.scenario_rng.logical_state();
    let native_before = sim.native_unique_ids.as_ref().unwrap().current_raw();

    assert_eq!(
        sim.spawn_generated_from_map_with_resolved(&[entity], &rules, None, &table,)
            .unwrap(),
        1
    );
    assert_eq!(sim.scenario_rng.logical_state(), before);
    assert_eq!(
        sim.native_unique_ids.as_ref().unwrap().current_raw(),
        native_before
    );
    assert_eq!(
        sim.substrate.entities.get(1).unwrap().native_unique_id(),
        -17
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .techno_ctor_random_word(),
        0xA55A
    );

    assert!(matches!(
        GeneratedTechnoInitTable::try_new([
            GeneratedTechnoInit {
                entity_index: 0,
                techno_type: "MTNK".to_string(),
                cell: (7, 9),
                techno_ctor_random_word: 1,
                native_unique_id: 0,
            },
            GeneratedTechnoInit {
                entity_index: 0,
                techno_type: "MTNK".to_string(),
                cell: (7, 9),
                techno_ctor_random_word: 2,
                native_unique_id: 0,
            },
        ]),
        Err(GeneratedTechnoInitError::DuplicateEntityIndex(0))
    ));
}

#[test]
fn generated_projection_validates_the_whole_table_before_any_mutation() {
    // Every missing/mismatched slot is deliberately after a valid index 0.
    // An inline validator would therefore construct or mark the first map
    // entity before discovering the fault; the shared postconditions below
    // prove the complete table remains a preflight transaction.
    let entities = [
        map_entity("MTNK", EntityCategory::Unit, (7, 9)),
        map_entity("MTNK", EntityCategory::Unit, (8, 9)),
    ];
    let valid_first = || GeneratedTechnoInit {
        entity_index: 0,
        techno_type: "MTNK".to_string(),
        cell: (7, 9),
        techno_ctor_random_word: 0x1111,
        native_unique_id: 0,
    };

    let missing = GeneratedTechnoInitTable::try_new([valid_first()]).unwrap();
    assert_generated_projection_rejects_before_mutation(
        0xC701_0004,
        &entities,
        &missing,
        GeneratedTechnoInitError::MissingEntityIndex(1),
    );

    let unexpected = GeneratedTechnoInitTable::try_new([
        valid_first(),
        GeneratedTechnoInit {
            entity_index: 2,
            techno_type: "MTNK".to_string(),
            cell: (9, 9),
            techno_ctor_random_word: 0x2222,
            native_unique_id: 0,
        },
    ])
    .unwrap();
    assert_generated_projection_rejects_before_mutation(
        0xC701_0005,
        &entities,
        &unexpected,
        GeneratedTechnoInitError::UnexpectedEntityIndex(2),
    );

    let type_mismatch = GeneratedTechnoInitTable::try_new([
        valid_first(),
        GeneratedTechnoInit {
            entity_index: 1,
            techno_type: "ORCA".to_string(),
            cell: (8, 9),
            techno_ctor_random_word: 0x3333,
            native_unique_id: 0,
        },
    ])
    .unwrap();
    assert_generated_projection_rejects_before_mutation(
        0xC701_0006,
        &entities,
        &type_mismatch,
        GeneratedTechnoInitError::IdentityMismatch {
            entity_index: 1,
            expected_type: "ORCA".to_string(),
            found_type: "MTNK".to_string(),
            expected_cell: (8, 9),
            found_cell: (8, 9),
        },
    );

    let cell_mismatch = GeneratedTechnoInitTable::try_new([
        valid_first(),
        GeneratedTechnoInit {
            entity_index: 1,
            techno_type: "MTNK".to_string(),
            cell: (9, 9),
            techno_ctor_random_word: 0x4444,
            native_unique_id: 0,
        },
    ])
    .unwrap();
    assert_generated_projection_rejects_before_mutation(
        0xC701_0007,
        &entities,
        &cell_mismatch,
        GeneratedTechnoInitError::IdentityMismatch {
            entity_index: 1,
            expected_type: "MTNK".to_string(),
            found_type: "MTNK".to_string(),
            expected_cell: (9, 9),
            found_cell: (8, 9),
        },
    );
}

fn authored_retail_upgrade_scene(
    upgrade_keys: &str,
    weapon_sections: &str,
    target_type: &str,
) -> Option<(Simulation, RuleSet, u64)> {
    // ReadScenarioBuildings44FD50 -> Unlimbo440871 -> GetWeapon4526F0.
    // The map must admit a real upgrade; its selector alone cannot install one.
    let map = IniFile::from_str(&format!(
        "[GAPILL]\nPowersUpBuilding=GAPOWR\n{upgrade_keys}\n{weapon_sections}\n[Structures]\n\
         0=Americans,GAPOWR,256,10,12,0,None,1,0,1,1,0,GAPILL,None,None,0,1\n",
    ));
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&map)?;
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4526_F0);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.session
        .set_current_house_for_test(sim.interner.get("Americans"));
    // This bounded arena gives the opponent a vehicle, without a starting base.
    sim.session.game_options_mut_for_test().short_game = false;
    let placements = crate::map::entities::parse_map_entities(&map, 4);
    assert_eq!(sim.spawn_from_map(&placements, Some(&rules)), 2);
    let host = sim.substrate.entities.get(1).unwrap();
    assert!(host.building_upgrades().count() > 0);
    assert!(
        host.building_upgrades()
            .types()
            .contains(&sim.interner.get("GAPILL"))
    );
    assert!(!sim.substrate.entities.get(2).unwrap().is_object_alive());
    let target = sim
        .spawn_object(target_type, "Russians", 14, 12, 0, &rules)
        .unwrap();
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    Some((sim, rules, target))
}

#[test]
#[ignore = "slow; CI runs it"]
fn authored_retail_wall_tower_zero_capacity_upgrade_is_retained() {
    // ReadScenarioBuildings44FD50 -> Unlimbo4408DF -> PowerUp451400:
    // Rules.WallTower bypasses the ordinary equal-capacity rejection, so
    // a first upgrade increments count0 to1 even when Upgrades defaults to0.
    let map = IniFile::from_str(
        "[GAPILL]\nPowersUpBuilding=GADUMY\n[Structures]\n\
         0=Americans,GADUMY,256,10,12,0,None,1,0,1,1,0,GAPILL,None,None,0,1\n",
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&map)
    else {
        return;
    };
    let rules = retail.rules;
    assert_eq!(
        rules.general.building_types.wall_tower.as_deref(),
        Some("GADUMY")
    );
    let host_type = rules.object("GADUMY").unwrap();
    assert_eq!(host_type.image, "NTIRON");
    assert!(!host_type.has_turret);
    assert!(!rules.object("GAPILL").unwrap().has_turret);
    assert!(!host_type.turret_anim_is_voxel);
    assert!(host_type.turret_anim.is_none());
    assert_eq!((host_type.turret_anim_x, host_type.turret_anim_y), (0, 0));
    //451890 ->427CB0 fails the actual retail registry lookup. Neither an
    // ART section alone nor this failed lookup may skip retained6E6 sync.
    assert!(!rules.anim_type_names.contains("NTIRON_B"));
    assert!(rules.art().get("NTIRON_B").is_none());
    assert_eq!(host_type.building_upgrade().slots(), 0);
    assert_eq!(
        rules.object("GAPILL").unwrap().building_upgrade().level(),
        -1
    );

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4514_0000);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.session
        .set_current_house_for_test(sim.interner.get("Americans"));
    sim.session.game_options_mut_for_test().short_game = false;
    let placements = crate::map::entities::parse_map_entities(&map, 4);
    assert_eq!(sim.spawn_from_map(&placements, Some(&rules)), 2);

    let host = sim.substrate.entities.get(1).unwrap();
    assert!(host.is_object_alive());
    assert!(!host.lifecycle.in_limbo());
    assert_eq!(sim.interner.resolve(host.type_ref()), "GADUMY");
    assert_eq!((host.position.rx(), host.position.ry()), (10, 12));
    assert_eq!(host.health.current(), host_type.strength);
    assert!(
        !sim.substrate.entities.get(2).unwrap().is_object_alive(),
        "the admitted map upgrade must be consumed before checking its host count"
    );
    assert_eq!(
        host.building_upgrades().count(),
        1,
        "451400 WallTower must retain its first upgrade despite zero ordinary capacity"
    );
    assert_eq!(
        host.building_upgrades().types()[0],
        sim.interner.get("GAPILL")
    );
    assert_eq!(host.building_art.wall_tower_variant(), 0);
    assert!(!host.building_art.damage_state_active());
    assert!(host.building_art.anim_slots()[9].is_none());
    // The retained pointer must feed the existing shared weapon receiver,
    // not merely change the count on an otherwise unarmed dummy host.
    let weapon = crate::sim::combat::combat_weapon::get_weapon(
        host,
        host_type,
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    );
    assert_eq!(
        weapon.map(|weapon| weapon.id.as_str()),
        rules.object("GAPILL").unwrap().primary(),
    );
    assert!(crate::sim::combat::combat_weapon::is_armed(
        host,
        host_type,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    ));
}

#[test]
#[ignore = "slow; CI runs it"]
fn authored_retail_upgrade_lends_its_weapon_and_fire_offset() {
    let Some((mut sim, rules, target)) = authored_retail_upgrade_scene("", "", "HTNK") else {
        return;
    };
    let host = sim.substrate.entities.get(1).unwrap();
    assert_eq!(host.building_upgrades().count(), 1);
    assert_eq!(
        host.building_upgrades().types()[0],
        sim.interner.get("GAPILL")
    );
    let object = rules
        .object_in_category(
            crate::rules::object_type::ObjectCategory::Building,
            "GAPOWR",
        )
        .unwrap();
    let weapon = crate::sim::combat::combat_weapon::get_weapon(
        host,
        object,
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    );
    assert_eq!(weapon.map(|weapon| weapon.id.as_str()), Some("Vulcan2"));
    assert!(crate::sim::combat::combat_weapon::is_armed(
        host,
        object,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    ));
    // GetFLH6F3B28 reads the selected record's coordinates, not the host ART.
    let source = crate::sim::combat::fire_coord::FireSource::of_entity(host);
    let fire = crate::sim::combat::fire_coord::fire_coordinate(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &rules,
        &source,
        object,
        0,
        0,
        crate::rules::flh::Flh::default(),
    );
    assert_eq!(fire.coord.z - fire.source_z, 40);
    // Mission_Attack44B2C6 queries the first upgrade's normal records at
    // 712130. Vulcan2's constructor-default Burst=1 and absent Secondary
    // refuse the special firing arm, although GetWeapon/IsArmed succeed.
    assert_eq!(rules.weapon("Vulcan2").unwrap().burst, 1);
    assert!(rules.object("GAPILL").unwrap().secondary().is_none());
    let mut entered_attack = false;
    for frame in 1..=360 {
        sim.session.set_binary_frame_for_test(frame);
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert!(output.tick.frame_committed);
        assert!(
            output
                .fire_events
                .iter()
                .all(|event| event.attacker_id != 1),
            "a single non-bursting upgrade must not reach FireAt"
        );
        let host = sim.substrate.entities.get(1).unwrap();
        entered_attack |=
            host.mission.current().known() == Some(crate::sim::mission::MissionType::Attack);
        assert_eq!(host.seldom.rearm_timer.remaining(frame as i32), 0);
    }
    assert!(
        entered_attack,
        "the armed host must reach its Attack handler"
    );
    assert_eq!(
        sim.substrate.entities.get(target).unwrap().health.current(),
        rules.object("HTNK").unwrap().strength
    );
    // The upgrade loop always uses the normal record, including on an elite host.
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .veterancy
        .set_elite();
    let host = sim.substrate.entities.get(1).unwrap();
    assert_eq!(
        crate::sim::combat::combat_weapon::current_weapon(
            host,
            object,
            &sim.substrate.entities,
            &rules,
            &sim.interner,
        )
        .map(|weapon| weapon.id.as_str()),
        Some("Vulcan2"),
    );
    let record = crate::sim::combat::combat_weapon::get_weapon_record(
        host,
        object,
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    )
    .unwrap();
    assert_eq!(
        [record.flh.forward, record.flh.lateral, record.flh.height],
        [90, 0, 40]
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn authored_upgrade_attack_uses_fixed_slots_and_live_target() {
    //44B2C6/712130: shared records or a bursting Secondary admit the fixed
    //0->1 pair. A real level-two install leaves slot0 null and instead takes
    //the ordinary single selected-weapon path. Each goes through real frames
    //and the existing FireAt receiver, including the first shot's rearm.
    //FireOnce clears the live target before the second call can reach it.
    for (upgrade_keys, weapon_sections, expected, slot_zero_hole) in [
        (
            "Secondary=Vulcan2\n",
            "",
            &["Vulcan2", "Vulcan2"][..],
            false,
        ),
        (
            "Secondary=105mm\n",
            "[105mm]\nBurst=2\n",
            &["Vulcan2", "105mm"][..],
            false,
        ),
        (
            "PowersUpToLevel=2\nSecondary=Vulcan2\n",
            "",
            &["Vulcan2"][..],
            true,
        ),
        (
            "Secondary=Vulcan2\n",
            "[Vulcan2]\nFireOnce=yes\n",
            &["Vulcan2"][..],
            false,
        ),
        ("", "[Vulcan2]\nBurst=2\n", &["Vulcan2"][..], false),
    ] {
        let Some((mut sim, rules, target)) =
            authored_retail_upgrade_scene(upgrade_keys, weapon_sections, "HTNK")
        else {
            return;
        };
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .building_upgrades()
                .types()[0]
                .is_none(),
            slot_zero_hole,
        );
        let mut fired = false;
        for frame in 1..=360 {
            sim.session.set_binary_frame_for_test(frame);
            let output = sim
                .advance_app_frame(
                    &[],
                    &rules,
                    33,
                    crate::sim::world::TickLane::Ordinary,
                    &mut FrameEffects::default(),
                )
                .unwrap();
            let shots: Vec<_> = output
                .fire_events
                .iter()
                .filter(|event| event.attacker_id == 1)
                .collect();
            if shots.is_empty() {
                continue;
            }
            assert_eq!(
                shots
                    .iter()
                    .map(|event| sim.interner.resolve(event.weapon_id))
                    .collect::<Vec<_>>(),
                expected,
                "{upgrade_keys}",
            );
            assert!(
                shots
                    .iter()
                    .all(|event| event.target == crate::sim::combat::TargetKind::Entity(target))
            );
            assert_eq!(shots[0].fire_coord.z, 40);
            if rules.object("GAPILL").unwrap().secondary().is_none() {
                //712130's Primary.Burst arm still calls the empty second
                //weapon; FireAt's null-weapon return must keep TarCom.
                assert_eq!(
                    sim.substrate
                        .entities
                        .get(1)
                        .unwrap()
                        .attack_target
                        .target(),
                    Some(crate::sim::combat::TargetKind::Entity(target)),
                );
            }
            assert!(
                sim.substrate
                    .entities
                    .get(1)
                    .unwrap()
                    .seldom
                    .rearm_timer
                    .remaining(frame as i32)
                    > 0
            );
            fired = true;
            break;
        }
        assert!(
            fired,
            "the admitted upgrade must reach its firing arm: {upgrade_keys}"
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn authored_upgrade_turret_waits_for_the_host_to_aim_before_firing() {
    use crate::sim::combat::{TargetKind, combat_weapon, fire_coord, fire_error::FireError};

    // HasTurret4527D0 -> GetFireError447FE3 -> MissionAttack44B187:
    // a real retained upgrade lends its flag, but the host keeps its facing/ROT.
    let Some((mut sim, rules, target)) = authored_retail_upgrade_scene(
        "Turret=yes\nSecondary=Vulcan2\n",
        "[GAPOWR]\nTurret=no\nTurretAnimIsVoxel=no\nROT=10\n",
        "SMCV",
    ) else {
        return;
    };
    let host = sim.substrate.entities.get(1).unwrap();
    let object = rules.object("GAPOWR").unwrap();
    assert!(!object.has_turret && !object.turret_anim_is_voxel);
    assert_eq!(object.turret_rot, 10);
    assert!(object.turret_anim.is_none());
    assert_eq!(object.building_upgrade().slots(), 2);
    assert_eq!(host.building_upgrades().count(), 1);
    assert_eq!(
        host.building_upgrades().types()[0],
        sim.interner.get("GAPILL")
    );
    assert!(rules.object("GAPILL").unwrap().has_turret);
    let enemy = sim.substrate.entities.get(target).unwrap();
    assert!(!combat_weapon::is_armed(
        enemy,
        rules.object("SMCV").unwrap(),
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    ));
    let target = TargetKind::Entity(target);
    let initial = host.body_facing_current(sim.session.binary_frame());
    let desired = fire_coord::building_direction_to(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        &rules,
        host,
        target,
    )
    .unwrap();
    assert!(i32::from(initial.wrapping_sub(desired) as i16).abs() > 0x0800);
    assert_eq!(
        selected_weapon_fire_error(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &rules,
            1,
            target,
            true
        ),
        FireError::Facing,
        "an installed turret must admit the native facing gate",
    );

    let mut turned = false;
    for frame in 1..=360 {
        sim.session.set_binary_frame_for_test(frame);
        let current = sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .body_facing_current(frame);
        turned |= current != initial;
        let host = sim.substrate.entities.get(1).unwrap();
        let desired = fire_coord::building_direction_to(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &rules,
            host,
            target,
        )
        .unwrap();
        if host.attack_target.target() == Some(target) {
            let fire = fire_coord::fire_coordinate(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &rules,
                &fire_coord::FireSource::of_entity(host),
                object,
                0,
                0,
                crate::rules::flh::Flh::default(),
            );
            assert_eq!(
                fire.aim_facing16,
                u16::from(crate::util::direction_tables::step32_from_facing16(current)) << 11,
                "GetFireFacing44D80A must use the host Current for an installed turret",
            );
        }
        let before = selected_weapon_fire_error(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &rules,
            1,
            target,
            true,
        );
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                33,
                crate::sim::world::TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let shots: Vec<_> = output
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == 1)
            .collect();
        if before == FireError::Facing {
            assert!(
                shots.is_empty(),
                "frame{frame}: fired before the host aimed"
            );
        }
        if shots.is_empty() {
            continue;
        }
        assert!(
            turned,
            "the existing host facing must turn through ordinary frames"
        );
        assert!(i32::from(current.wrapping_sub(desired) as i16).abs() <= 0x0800);
        assert_eq!(shots.len(), 2, "712130 admits the shared-record pair");
        assert!(shots.iter().all(|shot| shot.target == target));
        return;
    }
    panic!("the installed turret never reached its firing arm");
}

#[test]
fn techno_constructor_authored_upgrades_consume_temporaries_with_native_ids() {
    let seed = 0xC701_0005;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=BASE\n1=UP1\n2=UP2\n\
         [BASE]\nStrength=500\nFoundation=2x2\nUpgrades=2\n\
         [UP1]\nStrength=100\nPowersUpBuilding=BASE\n\
         [UP2]\nStrength=100\nPowersUpBuilding=BASE\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(seed);
    *sim.native_unique_ids = Some(
        crate::sim::native_identity::build_noncampaign_fresh_id_prefix(0, 0, 0, 0, 0, 0, 1, 1)
            .into_cursor(),
    );
    let native_before = sim
        .native_unique_ids
        .as_ref()
        .expect("native cursor")
        .current_raw();
    let mut expected = SimRng::new(seed);
    let mut base = map_entity("BASE", EntityCategory::Structure, (10, 12));
    base.structure_columns.upgrade_count = 2;
    base.structure_columns.upgrade_tokens =
        [Some("UP1".to_string()), Some("UP2".to_string()), None];
    let words = [
        (expected.next_u32() & 0xFFFF) as u16,
        (expected.next_u32() & 0xFFFF) as u16,
        (expected.next_u32() & 0xFFFF) as u16,
    ];

    assert_eq!(sim.spawn_from_map(&[base], Some(&rules)), 3);
    let parent = sim.substrate.entities.get(1).unwrap();
    assert_eq!(parent.techno_ctor_random_word(), words[0]);
    assert_eq!(
        parent.native_unique_id(),
        native_before.wrapping_add(1) as i32
    );
    assert!(parent.lifecycle.cell_marked());
    assert_eq!(parent.building_upgrades().count(), 2);
    assert_eq!(
        *parent.building_upgrades().types(),
        [sim.interner.get("UP1"), sim.interner.get("UP2"), None]
    );
    for (stable_id, slot) in [(2, 0), (3, 1)] {
        let upgrade = sim.substrate.entities.get(stable_id).unwrap();
        assert_eq!(upgrade.techno_ctor_random_word(), words[slot + 1]);
        assert_eq!(
            upgrade.native_unique_id(),
            native_before.wrapping_add(slot as u32 + 2) as i32
        );
        assert!(!upgrade.lifecycle.object_alive());
        assert!(upgrade.lifecycle.in_limbo());
        assert!(!upgrade.lifecycle.cell_marked());
        assert!(!upgrade.seldom.in_logic_vector.is_member());
    }
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    assert_eq!(
        sim.native_unique_ids.as_ref().unwrap().current_raw(),
        native_before.wrapping_add(3),
        "the parent and both accepted upgrade constructors consume one shared native ID each"
    );
}

#[test]
fn techno_constructor_failed_reveal_keeps_one_draw_and_reuses_identity() {
    let seed = 0xC701_0006;
    let rules = constructor_rules();
    let mut sim = Simulation::with_seed(seed);
    *sim.native_unique_ids =
        Some(crate::sim::native_identity::NativeUniqueIdCursor::test_at_current_value(1000));
    let mut expected = SimRng::new(seed);
    let word = (expected.next_u32() & 0xFFFF) as u16;
    let stable_id = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            3,
            3,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();

    assert!(
        sim.reveal_constructed_object_at_height(
            stable_id,
            3,
            3,
            0,
            0,
            PlacementEvidence::MarkFailed,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_none()
    );
    let held = sim.substrate.entities.get(stable_id).unwrap();
    assert!(held.lifecycle.in_limbo());
    assert_eq!(held.techno_ctor_random_word(), word);
    assert_eq!(held.native_unique_id(), 1001);
    assert_eq!(sim.native_unique_ids.as_ref().unwrap().current_raw(), 1001);
    assert_eq!(sim.scenario_rng.logical_state(), expected.logical_state());
    assert!(sim.discard_constructed_limbo(
        stable_id,
        &rules,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.substrate.entities.get(stable_id).is_none());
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
            TechnoConstructorInit::FreshScenario,
        )
        .unwrap()
        .unwrap();
        assert_eq!(entity.category(), category);
        assert_eq!(
            entity.health.current(),
            row["output"]["actual"].as_i64().unwrap() as i32,
            "{row}"
        );
        assert_eq!(
            entity.estimated_health.get(),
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
            let runtime = construct_runtime_techno(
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
                TechnoConstructorInit::FreshScenario,
            )
            .unwrap()
            .unwrap();
            let mut placement = map_entity("AIR", EntityCategory::Aircraft, (6, 5));
            placement.facing = direction;
            assert_eq!(sim.spawn_from_map(&[placement], Some(&rules)), 1);
            let authored = sim.substrate.entities.values().next().unwrap();
            for entity in [&runtime, authored] {
                for facing in [entity.body_facing, entity.barrel_facing.unwrap()] {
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
        let runtime = construct_runtime_techno(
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
            TechnoConstructorInit::FreshScenario,
        )
        .unwrap()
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
        let entity = sim.substrate.entities.values().next().unwrap();
        assert_eq!(
            entity.health.current(),
            row["output"]["actual"].as_i64().unwrap() as i32,
            "{row}"
        );
        assert_eq!(
            entity.estimated_health.get(),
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
            if category == EntityCategory::Unit {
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

/// The AI sale byte (`BuildingClass+0x6DC`): the constructor sets it and
/// Init_Managers clears it for a type without a Buildup (`0x00442CBC`); a
/// map-placed building takes its line's AI Sellable field instead
/// (`BuildingClass::ReadFromINI` `0x0044FB5B`).
#[test]
fn a_building_s_ai_sale_byte_follows_its_buildup_or_its_map_line() {
    let mut rules = constructor_rules();
    rules.set_buildup_control_for_test("BASE", [0, 25, 2]);
    let byte = |sim: &Simulation, id: u64| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .seldom
            .ai_sell_repair
            .ai_sellable()
    };

    let mut built = Simulation::with_seed(0x6DC);
    install_constructor_test_playfield(&mut built.playfield_bounds, &mut built.session);
    let base = built
        .spawn_object("BASE", "Americans", 9, 5, 0, &rules)
        .expect("BASE");
    let bare = built
        .spawn_object("UP1", "Americans", 6, 5, 0, &rules)
        .expect("UP1");
    assert!(byte(&built, base), "a Buildup keeps the byte");
    assert!(!byte(&built, bare), "no Buildup clears it");

    let mut authored = Simulation::with_seed(0x6DD);
    install_constructor_test_playfield(&mut authored.playfield_bounds, &mut authored.session);
    let mut sellable = map_entity("UP1", EntityCategory::Structure, (6, 5));
    sellable.structure_ai_sellable = true;
    let unsellable = map_entity("BASE", EntityCategory::Structure, (9, 5));
    assert_eq!(
        authored.spawn_from_map(&[sellable, unsellable], Some(&rules)),
        2
    );
    let bytes: Vec<bool> = authored
        .substrate
        .entities
        .keys_sorted()
        .into_iter()
        .map(|id| byte(&authored, id))
        .collect();
    assert_eq!(bytes, [true, false], "the map line decides");
}

/// The AI repair byte (`BuildingClass+0x6CB`): a map line's AI Repairable
/// field (`BuildingClass::ReadFromINI` `0x0044FB70`), which Unlimbo sets
/// outside a campaign for a house no human controls whose type is not
/// `MultiplayPassive=` (`0x00440B4F..0x00440B7A`), and never clears.
#[test]
fn a_building_s_ai_repair_byte_follows_its_map_line_or_its_computer_owner() {
    let rules = constructor_rules();
    for (game_mode_nonzero, owner, field, expected) in [
        (true, "Computer", false, true),
        (true, "Human", false, false),
        (true, "Passive", false, false),
        (true, "Human", true, true),
        (false, "Computer", false, false),
        (false, "Human", false, false),
        (false, "Computer", true, true),
    ] {
        let mut sim = Simulation::with_seed(0x6CB);
        install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(game_mode_nonzero),
        );
        for (name, human, passive) in [
            ("Computer", false, false),
            ("Human", true, false),
            ("Passive", false, true),
        ] {
            let id = sim.interner.intern(name);
            let mut house = crate::sim::house_state::HouseState::new(id, 0, None, human, 0, 10);
            house.set_player_control_for_test(human);
            house.set_multiplay_passive_for_test(passive);
            sim.houses.register(house);
        }
        let mut line = map_entity("UP1", EntityCategory::Structure, (6, 5));
        line.owner = owner.to_string();
        line.structure_ai_repairable = field;
        assert_eq!(sim.spawn_from_map(&[line], Some(&rules)), 1);
        let building = sim.substrate.entities.values().next().unwrap();
        assert_eq!(
            building.seldom.ai_sell_repair.ai_repairable(),
            expected,
            "game mode {game_mode_nonzero}, {owner}, field {field}"
        );
    }
}

/// The real map reader's Unit line reaches the shared component installer,
/// which attaches the type's `AttachEffect.AttachTypes` list: each catalog
/// name once, paired with its index's `DurationOverrides`/`Delays` and the
/// documented defaults for an absent list.
#[cfg(feature = "phobos")]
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
    assert_eq!(instances[0].type_index, 0, "ARMOR keeps its list index");
    assert_eq!(
        instances[0].remaining(),
        12,
        "index 0 takes its DurationOverrides entry"
    );
    assert_eq!(instances[1].type_index, 1, "SPEEDUP keeps its list index");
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

#[path = "country_veterancy_tests.rs"]
mod country_veterancy_tests;

/// ReadScenarioBuildings sets its upgrade slots to -1 once, before the loop
/// (`0x0044F838..0x0044F846`), and overwrites one only for a present token
/// (`0x0044FA82..0x0044FAAB`): a line that stops after its count reuses the
/// previous line's upgrade types.
#[test]
fn a_short_structures_line_reuses_the_previous_lines_upgrade_types() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=BASE\n1=UP1\n\
         [BASE]\nStrength=500\nFoundation=2x2\nUpgrades=1\n\
         [UP1]\nStrength=100\nPowersUpBuilding=BASE\n",
    ))
    .unwrap();
    let entities = crate::map::entities::parse_map_entities(
        &IniFile::from_str(
            "[Structures]\n\
         0=Americans,BASE,256,10,12,0,None,0,0,1,1,0,UP1,None,None,0,0\n\
         1=Americans,BASE,256,14,12,0,None,0,0,1,1,0\n",
        ),
        4,
    );
    let mut sim = Simulation::with_seed(0xC701_0007);

    assert_eq!(sim.spawn_from_map(&entities, Some(&rules)), 4);
    let up1 = sim.interner.get("UP1");
    for parent in sim
        .substrate
        .entities
        .values()
        .filter(|entity| sim.interner.resolve(entity.type_ref()) == "BASE")
    {
        assert_eq!(*parent.building_upgrades().types(), [up1, None, None]);
    }
}

/// `0x0044FC07..0x0044FC16` hands field 11 to the light Unlimbo gave a
/// HasSpotlight building (BuildingLightClass::SetBehaviour `0x00436BE0`); a
/// line that stops short passes 1. Retail maps author 0, which stops the light.
#[test]
fn structures_field_11_sets_the_building_lights_behaviour() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=LIGHT\n[LIGHT]\nHasSpotlight=yes\nStrength=100\nFoundation=1x1\n",
    ))
    .unwrap();
    let entities = crate::map::entities::parse_map_entities(
        &IniFile::from_str(
            "[Structures]\n\
         0=Americans,LIGHT,256,4,4,0,None,0,0,1,0,0,None,None,None,0,0\n\
         1=Americans,LIGHT,256,7,4,0,None,0,0,1\n",
        ),
        4,
    );
    let mut sim = Simulation::with_seed(0xC701_0008);
    install_constructor_test_playfield(&mut sim.playfield_bounds, &mut sim.session);
    install_american_house(&mut sim.interner, &mut sim.houses);

    assert_eq!(sim.spawn_from_map(&entities, Some(&rules)), 2);
    let drawn: Vec<bool> = [(4, 4), (7, 4)]
        .into_iter()
        .map(|cell| {
            let light = sim
                .substrate
                .entities
                .values()
                .find(|entity| (entity.position.rx(), entity.position.ry()) == cell)
                .and_then(|entity| entity.building.building_light.light())
                .expect("HasSpotlight building owns a light");
            building_spotlight(
                &sim.substrate.entities,
                &sim.substrate.spotlights,
                &sim.interner,
                &sim.fog,
                sim.map.resolved_terrain.as_ref(),
                &sim.power_states,
                sim.session.binary_frame(),
                light,
                None,
                &rules,
            )
            .is_some()
        })
        .collect();
    assert_eq!(drawn, [false, true]);
}

/// Ares 3.0 UnitClass_CTOR_TurretROT (1004BC40, hook 0x735584): the
/// turret's controller turns at `TurretROT=`, the body at `ROT=`.
#[test]
fn ares_turret_rot_sets_the_secondary_rate() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nTurret=yes\nROT=5\nTurretROT=2\n",
    ))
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
    let entity = sim.substrate.entities.get(id).unwrap();
    let rate = |rot| crate::sim::movement::FacingClass::new(0, rot).rot_per_frame();
    assert_eq!(entity.barrel_facing.unwrap().rot_per_frame(), rate(2));
    assert_eq!(entity.body_facing.rot_per_frame(), rate(5));
}
