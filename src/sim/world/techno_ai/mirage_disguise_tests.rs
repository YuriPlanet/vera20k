//! Standing Mirage lifecycle through the shared post-Foot disguise owner.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::cloak_disguise::update_unit_disguise;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;

fn mirage(destination: Option<DriveCoord>) -> (Simulation, RuleSet) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MGTK\n[MGTK]\nStrength=400\nSpeed=6\nCanDisguise=yes\nDisguiseWhenStill=yes\n",
    ))
    .expect("rules");
    rules.general.default_mirage_disguises = vec!["TREE01".to_string()];
    let mut sim = Simulation::new();
    sim.map.resolved_terrain = Some(crate::map::resolved_terrain::test_flat_ground_grid(16));
    let mut entity = GameEntity::test_default(1, "MGTK", "Americans", 5, 5);
    entity.set_category_for_test(EntityCategory::Unit);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_destination_for_test(destination)
            ))
    );
    sim.substrate.entities.insert(entity);
    sim.interner = crate::sim::intern::test_interner();
    (sim, rules)
}

fn disguised(sim: &Simulation) -> bool {
    sim.substrate
        .entities
        .get(1)
        .and_then(|entity| entity.disguise_state())
        .is_some_and(|disguise| disguise.is_disguised())
}

/// Original7468CD tests IsDisguised before setting the acquisition flag;
/// a retained idle disguise therefore cannot spend another Scenario pick.
/// Use the retail layered list, not the singleton authored motion fixture.
#[test]
#[ignore = "slow; run when changing what it covers"]
fn an_idle_retail_mirage_retains_its_disguise_without_another_scenario_draw() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    assert!(retail.rules.general.default_mirage_disguises.len() > 1);
    let (mut sim, _) = mirage(None);
    sim.session.set_binary_frame_for_test(100);
    update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        1,
        &retail.rules,
    )
    .unwrap();
    assert!(disguised(&sim));
    let initial = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .disguise_state()
        .copied();
    let scenario = sim.scenario_rng.logical_state();
    sim.session.set_binary_frame_for_test(101);
    update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        1,
        &retail.rules,
    )
    .unwrap();
    assert_eq!(
        sim.scenario_rng.logical_state(),
        scenario,
        "an already-disguised idle visit must not choose another tree"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .disguise_state()
            .copied(),
        initial
    );
}

/// Original746A72/746A78 acquire a terrain type and NULL disguise house;
/// Unit746750 accepts that NULL house for an ordinary enemy observer.
#[test]
fn an_idle_retail_mirage_hides_from_an_ordinary_enemy_observer() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let (mut sim, _) = mirage(None);
    let enemy = sim.interner.intern("Russians");
    update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        1,
        &retail.rules,
    )
    .unwrap();
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(entity.is_disguised_to(enemy, None, None, &sim.interner,));
}

/// A Mirage whose Drive has a destination is moving, so UpdateDisguise takes
/// its clear arm (Is_Moving at `0x0074693D`, then ClearDisguise at
/// `0x00746AFF`) even without an order.
#[test]
fn a_disguised_mirage_whose_drive_has_a_destination_drops_its_disguise() {
    let (mut sim, rules) = mirage(Some(DriveCoord::cell(9, 5, 0)));
    let tree = sim.interner.intern("TREE01");
    let entity = sim.substrate.entities.get_mut(1).expect("mirage");
    entity.disguise_mut_for_test().acquire(0, Some(tree), None);
    assert!(disguised(&sim));
    update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        1,
        &rules,
    )
    .unwrap();
    assert!(!disguised(&sim));
}

// The shared Foot fixture owns the inherited four-actor world, original
// registration transport and physical Cell receipts. This adapter adds the
// independently observed Mirage and limbo Infantry constructors only. The
// two calls below visit MGTK alone; this is not a whole-Logic-frame replay.
fn native_rng_values(bytes: &serde_json::Value) -> serde_json::Value {
    let mut value = serde_json::json!({});
    for stream in ["scenario", "main", "mapgen"] {
        value[stream] =
            serde_json::to_value(crate::sim::rng::SimRng::from_native_state_hex_for_test(
                bytes[stream].as_str().unwrap(),
            ))
            .unwrap();
    }
    value
}

fn whole_unit_fixture(
    native: &serde_json::Value,
    first: &serde_json::Value,
    rules: &RuleSet,
) -> super::mission_handlers::foot_mission_oracle_tests::SuppliedFootFixture {
    use super::mission_handlers::foot_mission_oracle_tests::{
        SuppliedFootFixture, install_recorded_cell_coordinates, oracle, signed, xyz,
    };
    use crate::sim::combat::Health;
    use crate::sim::infantry::InfantryRuntime;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionTimer};
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::occupancy::CellListInsertion;
    use crate::sim::world::display_layers::DisplayLayer;
    use crate::util::fixed_math::SimFixed;
    use serde_json::json;
    use std::collections::BTreeMap;

    let inherited = oracle();
    let initial = &native["initialization"];
    let actors = &initial["actors"];
    let roles = &initial["actor_roles"];
    let mut supplied = inherited["rows"][0].clone();
    supplied["input"]["name"] = first["name"].clone();
    supplied["before"] = actors["source"]["foot"].clone();
    // The original harness Unlimbo'd all four inherited actors, then called
    // Unit Limbo for the enemy candidate before the first MGTK visit.
    supplied["input"]["candidate_live"] = json!(true);
    supplied["rng_before"] = native_rng_values(&first["rng_before"]);
    let mut fixture = SuppliedFootFixture::new(&supplied, rules);
    install_recorded_cell_coordinates(&mut fixture);

    let mut pointers = BTreeMap::new();
    let friendly = fixture
        .sim
        .substrate
        .entities
        .get(fixture.actor)
        .unwrap()
        .owner();
    let enemy_id = fixture.id(&inherited["setup"]["candidate"]).unwrap();
    let enemy = fixture
        .sim
        .substrate
        .entities
        .get(enemy_id)
        .unwrap()
        .owner();
    for role in ["source", "e1", "victim", "candidate"] {
        let id = fixture.id(&inherited["setup"][role]).unwrap();
        assert_eq!(actors[role]["pointer"], roles[role]);
        pointers.insert(roles[role].as_str().unwrap().to_owned(), id);
        let (entity, entity_core) = fixture.sim.substrate.entities.get_with_core(id).unwrap();
        assert_eq!(
            fixture.sim.interner.resolve(entity.type_ref()),
            actors[role]["type_name"]
        );
        let position = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        assert_eq!(
            json!([position.x, position.y, position.z]),
            actors[role]["xyz"]
        );
        assert_eq!(
            json!(entity_core.health().current()),
            actors[role]["health"]
        );
        if actors[role]["limbo"] != 0 {
            assert_eq!(
                role, "candidate",
                "only the inherited enemy was put in Limbo"
            );
            fixture.sim.techno_limbo(id);
        }
    }

    // The shared Foot corpus does not query this additional Cell. Transport
    // its independent pre-history readback; do not infer its level from the
    // actor's resulting Z or substitute a synthetic flat-map height.
    let cell = &initial["mirage_cell"];
    let [rx, ry] = std::array::from_fn(|i| u16::try_from(signed(&cell["cell"][i])).unwrap());
    assert_eq!(
        cell["slope"], 0,
        "represented original standing Cell is flat"
    );
    let level = u8::try_from(signed(&cell["level"])).unwrap();
    let mut terrain = fixture.sim.map.resolved_terrain.take().unwrap();
    let mut represented =
        crate::sim::world::lifecycle_tests::common_raw_terrain_cell(rx, ry, level, false);
    represented.final_tile_index = signed(&cell["tile_index"]);
    represented.land_type = u8::try_from(signed(&cell["land"])).unwrap();
    *terrain.cell_mut_for_test(rx, ry).unwrap() = represented;
    let identity = terrain.native_cell_identity((rx as i16, ry as i16));
    terrain.write_native_cell_flags(identity, cell["flags"].as_u64().unwrap() as u32);
    install_resolved_terrain_for_new_map(
        &mut fixture.sim.terrain_objects,
        &mut fixture.sim.houses,
        &mut fixture.sim.movement_pass_cache,
        &mut fixture.sim.map.resolved_terrain,
        &mut fixture.sim.map.shared_cell_dummy,
        &mut fixture.sim.map.real_cell_bridge_flags_0x1180,
        &mut fixture.sim.map.dynamic_terrain_cells,
        &mut fixture.sim.map.ice_cracks,
        terrain,
    );

    let frame = initial["constructor_prior"]["frame"].as_u64().unwrap() as u32;
    for (role, category) in [
        ("mirage", EntityCategory::Unit),
        ("enemy_e1", EntityCategory::Infantry),
    ] {
        let before = &actors[role];
        assert_eq!(before["pointer"], roles[role]);
        let id = fixture.sim.substrate.allocate_stable_id();
        pointers.insert(roles[role].as_str().unwrap().to_owned(), id);
        let object = rules.object(before["type_name"].as_str().unwrap()).unwrap();
        let [x, y, z] = xyz(&before["xyz"]);
        let owner = if before["house"] == actors["source"]["house"] {
            friendly
        } else {
            assert_eq!(before["house"], actors["candidate"]["house"]);
            enemy
        };
        let type_ref = fixture.sim.interner.intern(&object.id);
        let (mut entity, mut hot) = GameEntity::new_at_frame_for_test(
            id,
            (x / 256) as u16,
            (y / 256) as u16,
            if role == "mirage" { level } else { 0 },
            if role == "mirage" {
                (signed(&first["foot_before"]["body_facing_words"][0]) >> 8) as u8
            } else {
                0
            },
            owner,
            Health::new(signed(&before["health"])),
            type_ref,
            category,
            0,
            object.sight as u16,
            category.is_unit(),
            frame,
        );
        entity
            .position
            .set_sub_x_for_test(SimFixed::from_num(x % 256));
        entity
            .position
            .set_sub_y_for_test(SimFixed::from_num(y % 256));
        entity.position.set_exact_z_leptons_for_test(Some(z));
        hot.configure_body_facing_rot(entity.category(), object.turret_rot);
        let status = hot.status_mut_for_test();
        status
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(before["limbo"] != 0);
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(before["alive"] != 0);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(before["limbo"] == 0);
        status.set_in_playfield_for_test(before["limbo"] == 0);
        entity.locomotor = Some(LocomotorState::from_object_type(object, frame));
        if role == "mirage" {
            fixture.actor = id;
            let foot = &first["foot_before"];
            hot.mission_mut_for_test()
                .apply_test_fixture(MissionTestFixture {
                    current: MissionId::from_raw(signed(&foot["mission"])),
                    suspended: MissionId::NONE,
                    queued: MissionId::from_raw(signed(&foot["queued"])),
                    movement_bypass_latch: 0,
                    handler_state: signed(&foot["status"]) as u32,
                    mission_start_frame: frame,
                    ai_counter: signed(&foot["visit"]) as u32,
                    dispatch_timer: MissionDispatchTimer::from_raw(
                        signed(&foot["dispatch"][0]),
                        signed(&foot["dispatch"][1]),
                    ),
                });
            hot.status_mut_for_test()
                .set_on_bridge_for_test(foot["on_bridge"] != 0);
            hot.body_facing_mut().snap(
                signed(&foot["body_facing_words"][0]) as u16,
                signed(&foot["body_facing_words"][2]) as u32,
            );
            *entity.disguise_mut_for_test() =
                crate::sim::cloak_disguise::mirage_tests::state_from_native(
                    &mut fixture.sim,
                    &first["before"],
                );
            for key in ["archive", "target", "nav", "aux"] {
                assert_eq!(
                    foot[key], "0x0",
                    "the supplied standing Mirage has no {key}"
                );
            }
            assert_eq!(foot["nav_queue"]["count"], 0);
        } else {
            assert_eq!(before["limbo"], 1);
            entity.infantry = Some(InfantryRuntime::new());
        }
        fixture
            .sim
            .substrate
            .entities
            .insert_with_hot_for_test(entity, hot);
        if before["limbo"] == 0 {
            let foot = &first["foot_before"];
            fixture
                .sim
                .substrate
                .entities
                .passive_scan_mut_for_test(id)
                .unwrap()
                .set_passive_scan_timer_for_test(MissionTimer::armed(
                    signed(&foot["targeting_timer"][0]) as u32,
                    signed(&foot["targeting_timer"][2]) as u32,
                ));
            fixture.sim.substrate.occupancy.add(
                rx,
                ry,
                id,
                MovementLayer::Ground,
                None,
                CellListInsertion::PrependNonBuilding,
            );
            Simulation::submit_object_display(&mut fixture.sim.substrate, id, DisplayLayer::GROUND);
        }
    }
    let native_order = |name: &str| {
        initial["registration"][name]["actors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|pointer| pointers[pointer.as_str().unwrap()])
            .collect::<Vec<_>>()
    };
    assert_eq!(
        fixture
            .sim
            .substrate
            .entities
            .values()
            .map(GameEntity::stable_id)
            .collect::<Vec<_>>(),
        native_order("techno"),
        "constructor ordinal transport"
    );
    // VERA keeps Ground as an unordered set (`DisplayLayers::submit`).
    let sorted = |mut ids: Vec<u64>| {
        ids.sort_unstable();
        ids
    };
    assert_eq!(
        sorted(
            fixture
                .sim
                .display_layers()
                .members(DisplayLayer::GROUND)
                .to_vec()
        ),
        sorted(native_order("ground_display")),
        "independent Display membership"
    );
    fixture.sim.set_logic_order_for_test(native_order("logic"));
    for (role, before) in actors.as_object().unwrap() {
        let id = pointers[roles[role].as_str().unwrap()];
        let (entity, status) = fixture.sim.substrate.entities.get_with_status(id).unwrap();
        assert_eq!(
            status.is_object_alive(),
            before["alive"] != 0,
            "{role}: alive"
        );
        assert_eq!(status.in_limbo(), before["limbo"] != 0, "{role}: Limbo");
        assert_eq!(
            fixture.sim.in_logic_vector(entity.stable_id()),
            before["logic_registered"] != 0,
            "{role}: Logic registration"
        );
    }
    fixture
        .sim
        .session
        .set_binary_frame_for_test(first["frame"].as_u64().unwrap() as u32);
    // Setup is a supplied-state boundary. Restore the recorded complete streams
    // after constructor/registration transport; none of their draws is modeled.
    fixture.sim.scenario_rng = crate::sim::rng::SimRng::from_native_state_hex_for_test(
        first["rng_before"]["scenario"].as_str().unwrap(),
    );
    fixture.sim.main_rng = crate::sim::rng::SimRng::from_native_state_hex_for_test(
        first["rng_before"]["main"].as_str().unwrap(),
    );
    fixture.sim.mapgen_rng = crate::sim::rng::SimRng::from_native_state_hex_for_test(
        first["rng_before"]["mapgen"].as_str().unwrap(),
    );
    fixture
}

fn assert_whole_unit_state(
    fixture: &super::mission_handlers::foot_mission_oracle_tests::SuppliedFootFixture,
    row: &serde_json::Value,
    boundary: &str,
) {
    use super::mission_handlers::foot_mission_oracle_tests::{assert_foot_projection, signed};
    use serde_json::json;
    let name = row["name"].as_str().unwrap();
    let foot = &row[format!("foot_{boundary}")];
    assert_foot_projection(
        fixture,
        &json!({
            "input": {"name": name},
            "after": foot,
            "rng_after": native_rng_values(&row[format!("rng_{boundary}")]),
        }),
    );
    crate::sim::cloak_disguise::mirage_tests::assert_entity_state(
        &fixture.sim,
        fixture.actor,
        &row[boundary],
        name,
    );
    let (actor, actor_core) = fixture
        .sim
        .substrate
        .entities
        .get_with_core(fixture.actor)
        .unwrap();
    let timer = fixture
        .sim
        .substrate
        .entities
        .passive_scan(fixture.actor)
        .unwrap()
        .timer();
    assert_eq!(
        [timer.start_frame() as i32, timer.duration() as i32],
        [
            signed(&foot["targeting_timer"][0]),
            signed(&foot["targeting_timer"][2])
        ],
        "{name}: passive targeting timer"
    );
    let status = actor_core.status();
    assert_eq!(
        json!(actor_core.health().current()),
        row[boundary]["health"],
        "{name}: HP"
    );
    assert_eq!(
        status.is_object_alive(),
        row[boundary]["alive"] != 0,
        "{name}: alive"
    );
    assert_eq!(
        status.in_limbo(),
        row[boundary]["limbo"] != 0,
        "{name}: Limbo"
    );
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(actor),
        Some(foot["locomotor"]["is_moving_al"] != 0),
        "{name}: Drive IsMoving"
    );
    let loco = actor.locomotor.as_ref().unwrap();
    for (actual, field) in [
        (
            loco.track_destination(crate::sim::movement::track_process::TrackFamily::Drive),
            "destination",
        ),
        (
            loco.track_head(crate::sim::movement::track_process::TrackFamily::Drive),
            "head",
        ),
    ] {
        assert_eq!(
            json!(actual.map_or([0, 0, 0], |coord| [coord.x, coord.y, coord.z])),
            foot["locomotor"][field],
            "{name}: retained Drive {field}"
        );
    }
    let body_facing = fixture
        .sim
        .substrate
        .entities
        .body_facing(fixture.actor)
        .unwrap();
    assert_eq!(
        body_facing.current(fixture.sim.session.binary_frame()),
        signed(&foot["body_facing_words"][0]) as u16,
        "{name}: standing facing"
    );
    assert_eq!(
        json!([
            body_facing.destination(),
            body_facing.start_word(),
            body_facing.timer_duration(),
            body_facing.rot_per_frame(),
        ]),
        json!([
            foot["body_facing_words"][0],
            foot["body_facing_words"][1],
            foot["body_facing_words"][4],
            foot["body_facing_words"][5],
        ]),
        "{name}: represented FacingClass words"
    );
}

/// Original Unit7360C0 -> Foot4DA530 spends the Guard cadence draw at
/// 4D5334 before UpdateDisguise7468C0 chooses its tree at746A50. Compare the
/// native mission timer, selected identity and all three complete RNG streams
/// through the real object-turn host; never pre-consume a jitter in the test.
#[test]
#[ignore = "slow; CI runs it"]
fn native_whole_unit_ai_preserves_foot_then_mirage_rng_order_and_retention() {
    use super::mission_handlers::foot_mission_oracle_tests::{oracle, retail_rules};
    use serde_json::{Value, json};
    let Some(rules) = retail_rules() else {
        return;
    };
    let native: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/mirage_disguise.json",
    ))
    .unwrap();
    assert_eq!(
        native["initialization"]["inherited_inputs"],
        oracle()["inputs"]
    );
    let histories = native["histories"].as_array().unwrap();
    let find = |name| histories.iter().find(|row| row["name"] == name).unwrap();
    let first = find("first_whole_unit_ai");
    let retained = find("retained_whole_unit_ai");
    let range_calls = first["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|call| call["name"] == "rng_range")
        .collect::<Vec<_>>();
    assert_eq!(
        range_calls
            .iter()
            .map(|call| call["caller"].clone())
            .collect::<Vec<_>>(),
        vec![json!("0x4d5334"), json!("0x746a50")]
    );
    for call in range_calls {
        assert_eq!(
            call["ecx"],
            native["initialization"]["rng_pointers"]["scenario"]
        );
    }
    assert!(retained["raw_draws"].as_array().unwrap().is_empty());
    assert_eq!(first["after"], retained["before"]);
    assert_eq!(first["foot_after"], retained["foot_before"]);
    let mut fixture = whole_unit_fixture(&native, first, &rules);
    for row in [first, retained] {
        fixture
            .sim
            .session
            .set_binary_frame_for_test(row["frame"].as_u64().unwrap() as u32);
        assert_whole_unit_state(&fixture, row, "before");
        fixture
            .sim
            .advance_live_object_turn(fixture.actor, &rules, &mut ObjectAiCtx::default())
            .unwrap();
        assert_whole_unit_state(&fixture, row, "after");
    }
}

/// A Mirage Tank that radiation kills, or that starts its turn inside a
/// building, still picks a tree in a recording once its delay is over.
#[test]
fn a_recorded_tank_checks_its_disguise_in_its_last_turn() {
    use crate::sim::radiation::RadDetonation;

    for (recorded, irradiated, can_disguise, delay, picks) in [
        (true, true, true, 12, true),
        (true, true, true, 13, false),
        (true, true, false, 12, false),
        (false, true, true, 12, false),
        (true, false, true, 12, true),
        (false, false, true, 12, false),
    ] {
        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=MGTK\n[MGTK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nDisguiseWhenStill=yes\n\
             [RadSite]\nVerses=100%,100%,100%,100%,100%,100%,0%,0%,0%,100%,100%\nRadiation=yes\n\
             [Radiation]\nRadDurationMultiple=1\nRadApplicationDelay=16\nRadLevelMax=500\n\
             RadLevelDelay=90\nRadLevelFactor=.2\nRadSiteWarhead=RadSite\n",
        );
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.object_mut_for_test("MGTK").unwrap().can_disguise = can_disguise;
        rules.general.default_mirage_disguises = vec!["TREE01".into(), "TREE02".into()];
        rules.set_recording_for_test(recorded.then(|| {
            crate::rules::recording_rules::RecordingRules::new(
                crate::rules::cncnet_client::CncnetClient::V9_5_3,
            )
        }));
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let id = sim
            .spawn_object("MGTK", "Americans", 5, 5, 0, &rules)
            .unwrap();
        let entities = &mut sim.substrate.entities;
        entities.health_mut_for_test(id).unwrap().set_for_test(3);
        entities
            .get_mut(id)
            .unwrap()
            .disguise_mut_for_test()
            .block_reacquisition(4, delay);
        if irradiated {
            sim.radiation.apply_detonation(
                RadDetonation {
                    rx: 5,
                    ry: 5,
                    rad_level: 500,
                    spread: 2,
                    rad_type: None,
                    firing_house: None,
                    invoker: None,
                },
                0,
                sim.session.theater(),
                &rules,
                sim.map.resolved_terrain.as_ref(),
                &mut Vec::new(),
            );
        } else {
            let status = entities.status_mut_for_test(id).unwrap();
            status
                .lifecycle_mut_for_test()
                .set_object_alive_for_test(false);
        }
        sim.session.set_binary_frame_for_test(16);
        sim.advance_live_object_turn(id, &rules, &mut ObjectAiCtx::default())
            .unwrap();
        assert!(!sim.substrate.entities.is_active(id));
        let tank = sim.substrate.entities.get(id).unwrap();
        assert_eq!(
            tank.disguise_state()
                .is_some_and(|state| state.is_disguised()),
            picks,
            "{recorded} {irradiated} {can_disguise} {delay}"
        );
    }
}

/// One that drives into a Grinder picks one too, now that it no longer moves.
#[test]
fn a_recorded_tank_picks_a_tree_as_it_is_ground_up() {
    use crate::sim::mission::{MissionId, MissionType};

    for recorded in [true, false] {
        let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[VehicleTypes]\n0=MGTK\n[BuildingTypes]\n0=GRINDER\n\
             [MGTK]\nStrength=300\nSpeed=6\nROT=5\nSpeedType=Track\nSize=3\n\
             CanDisguise=yes\nDisguiseWhenStill=yes\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [GRINDER]\nStrength=1000\nGrinding=yes\n",
        ))
        .unwrap();
        rules.general.default_mirage_disguises = vec!["TREE01".into(), "TREE02".into()];
        rules.set_recording_for_test(recorded.then(|| {
            crate::rules::recording_rules::RecordingRules::new(
                crate::rules::cncnet_client::CncnetClient::V9_5_3,
            )
        }));
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 5);
        let grinder = sim
            .spawn_object("GRINDER", "Russians", 13, 10, 0, &rules)
            .unwrap();
        let id = sim
            .spawn_object("MGTK", "Russians", 10, 10, 0x40, &rules)
            .unwrap();
        assert!(crate::sim::building_entry::foot_enter_grinder(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            id,
            &rules,
        ));
        sim.apply_call_follow_ups_for_test(&rules);
        sim.substrate
            .entities
            .mission_mut_for_test(id)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Eaten), 0);
        for frame in 1..400 {
            sim.session.set_binary_frame_for_test(frame);
            sim.advance_live_object_turn(id, &rules, &mut ObjectAiCtx::default())
                .unwrap();
            if !sim.substrate.entities.is_active(id) {
                break;
            }
        }
        assert!(sim.object_is_pending_delete(id), "the Grinder took it");
        assert!(sim.substrate.entities.is_object_alive(grinder));
        let tank = sim.substrate.entities.get(id).unwrap();
        let picked = tank.disguise_state().is_some_and(|it| it.is_disguised());
        assert_eq!(picked, recorded);
    }
}
