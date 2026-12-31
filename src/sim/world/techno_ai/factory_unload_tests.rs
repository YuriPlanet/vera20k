//! Bounded original Building44D880/Techno6FA5BE and Unit739EC0 comparisons.
//! The saved UnitUnlimboControls continuation executes nine producer Unload
//! leaves, two shared Door completion callers and two miner primary controls.
//! UnitAI, AStar setup and subsequent harvesting are separate boundaries.
//! The stock transport-order regression below also joins paid production,
//! local Strip publication, UnitAI, movement, clearance and real boarding.

use super::{ObjectAiCtx, RuleSet, Simulation, mission_unload};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::foundation::FOUNDATION_TABLE;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::retail_ini_fixture::retail_rules_and_art;
use crate::rules::terrain_rules::TerrainRules;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::components::{DriveCoord, NavTargetRef, TrackProgress};
use crate::sim::door::DoorPhase;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId};
use crate::sim::movement::DriveLocomotionRuntime;
use crate::sim::movement::{factory_exit_track_coordinate, ground_pose};
use crate::sim::occupancy::OccupancyGridFixtures;
use crate::sim::radio::{self, RadioMessage, RadioPayload};
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::world_spawn::construct_object_limbo_at_height;
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

fn corpus() -> &'static Value {
    let corpus = crate::test_fixture::json("tools/spatial_oracle/anytown_damage/unit_unlimbo.json");
    assert_eq!(corpus["schema_version"], 1);
    assert_eq!(corpus["factory_unload_rows"].as_array().unwrap().len(), 1);
    assert_eq!(
        corpus["factory_miner_per_cell_rows"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    corpus
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().expect("native signed scalar")).unwrap()
}

fn coord(value: &Value) -> DriveCoord {
    DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    }
}

fn xyz(value: DriveCoord) -> Value {
    json!([value.x, value.y, value.z])
}

fn bytes(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0);
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn dword(raw: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(raw[offset..offset + 4].try_into().unwrap())
}

fn bits(hex: &Value) -> u64 {
    u64::from_le_bytes(bytes(hex.as_str().unwrap()).try_into().unwrap())
}

fn f64_hex(value: f64) -> String {
    value
        .to_bits()
        .to_le_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Import the receipt through the RNG owner's complete native-state seam;
/// no Rust seed/search supplies a replacement Random2 decision.
fn import_rng(sim: &mut Simulation, native: &Value) {
    sim.main_rng =
        SimRng::from_native_state_hex_for_test(native["main"]["before_hex"].as_str().unwrap());
    sim.scenario_rng =
        SimRng::from_native_state_hex_for_test(native["scenario"]["before_hex"].as_str().unwrap());
    sim.mapgen_rng =
        SimRng::from_native_state_hex_for_test(native["mapgen"]["before_hex"].as_str().unwrap());
}

fn assert_rng(sim: &Simulation, native: &Value, boundary: &str, name: &str) {
    for (stream, rng) in [
        ("main", sim.main_rng.native_state_hex()),
        ("scenario", sim.scenario_rng.native_state_hex()),
        ("mapgen", sim.mapgen_rng.native_state_hex()),
    ] {
        assert!(
            rng == native[stream][boundary].as_str().unwrap(),
            "{name}: complete {stream} {boundary} native RNG"
        );
    }
}

fn parsed_rules(ini: &IniFile, art: &IniFile, patch: Option<&str>) -> RuleSet {
    let mut layers = RulesLayerStack::new(ini.clone());
    if let Some(patch) = patch {
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(patch));
    }
    let mut rules =
        RuleSet::from_processed_rules(&layers.process_with_fixed_art(art).unwrap()).unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(art));
    rules
}

fn assert_door(phase: DoorPhase, fields: (i32, i32, i32), hex: &Value, name: &str) {
    let raw = bytes(hex.as_str().unwrap());
    assert_eq!(raw.len(), 0x1c);
    assert_eq!(
        fields,
        (dword(&raw, 8), dword(&raw, 16), dword(&raw, 20)),
        "{name}: shared Door anchor/duration/total"
    );
    let flags = match phase {
        DoorPhase::ClosedStable => (0, 0),
        DoorPhase::Opening => (1, 1),
        DoorPhase::OpenStable => (0, 1),
        DoorPhase::Closing => (1, 0),
    };
    assert_eq!(flags, (raw[24], raw[25]), "{name}: Door active/direction");
    // Constructor4A50F0 does not initialize the first double or timer aux+C.
    // Drawing progress4A52F0 and those undefined bytes are not gameplay state.
}

#[test]
fn original_foundation_startup_rows_feed_the_factory_track_head() {
    let corpus = corpus();
    let native = &corpus["factory_unload_rows"][0];
    let rows = native["foundation_prerequisite"]["original_startup_rows"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), FOUNDATION_TABLE.len());
    assert_eq!(rows.len(), 22);
    let ini = IniFile::from_str("[BuildingTypes]\n0=GAWEAP\n[GAWEAP]\nWeaponsFactory=yes\n");
    for (def, row) in FOUNDATION_TABLE.iter().zip(rows) {
        assert_eq!(json!(def.id), row["id"]);
        let art = IniFile::from_str(&format!("[GAWEAP]\nFoundation={}\n", def.name));
        let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let object = rules.object("GAWEAP").expect("fixture GAWEAP");
        assert_eq!(object.foundation, def.name, "real ART foundation reader");
        let pairs = row["all_pairs"].as_array().unwrap();
        assert_eq!(pairs.len(), 30);
        for (index, expected) in pairs.iter().enumerate() {
            let actual =
                crate::sim::docking::building_dock::foundation_exit_pair(&object.foundation, index)
                    .unwrap();
            assert_eq!(
                json!([actual.0, actual.1]),
                *expected,
                "{} slot{index}",
                def.name
            );
        }
        assert_eq!(
            json!(
                crate::sim::docking::building_dock::foundation_exit_list(&object.foundation)
                    .collect::<Vec<_>>()
            ),
            row["list_before_terminator"],
            "{} original sentinel list",
            def.name
        );
        let terminator = row["terminator_index"].as_u64().unwrap() as usize;
        assert_eq!(pairs[terminator], json!([0x7fff, 0x7fff]));
        assert_eq!(pairs[10], row["element10"]);
        assert_eq!(
            crate::sim::docking::building_dock::foundation_exit_pair(&object.foundation, 30),
            None
        );
    }

    // All22 rows above compare original CRT startup bytes including padding.
    // Only physical GAWEAP5x3 has an executed ForceTrack head in this packet;
    // no hand-derived heads for the other foundations are treated as goldens.
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules = parsed_rules(&ini, &art, None);
    let head = factory_exit_track_coordinate(
        coord(&native["input"]["producer_xyz"]),
        rules.object("GAWEAP").unwrap(),
    );
    let force = native["journal"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| {
            row["operation"] == "original_mission_unload" && row["after"]["drive"]["selector"] == 66
        })
        .unwrap();
    assert_eq!(xyz(head), force["after"]["drive"]["head"]);
}

struct Fixture {
    sim: Simulation,
    product: u64,
    producer: u64,
}

fn fixture(rules: &RuleSet, ini: &IniFile) -> Fixture {
    let mut sim = Simulation::with_seed(0);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    let terrain_rules = TerrainRules::from_ini(ini);
    let road = terrain_rules.semantics_for_land_type(1).unwrap();
    let cells = (0..128)
        .flat_map(|ry| {
            (0..128).map(move |rx| {
                let mut cell =
                    crate::sim::world::lifecycle_tests::common_raw_terrain_cell(rx, ry, 4, false);
                cell.land_type = 1;
                cell.speed_costs = road.speed_costs;
                cell.base_speed_costs = road.speed_costs;
                cell
            })
        })
        .collect();
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        ResolvedTerrainGrid::from_cells(128, 128, cells),
    );
    sim.playfield_bounds = Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -128,
        off_100: -128,
        off_104: 256,
        off_108: 256,
    });
    sim.session.set_map_width_for_test(128);
    sim.session.set_map_height_for_test(128);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 50_000, 10));
    let product = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            0,
            0,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let producer = sim
        .construct_object_limbo_at_height(
            "GAWEAP",
            "Americans",
            0,
            0,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    Fixture {
        sim,
        product,
        producer,
    }
}

fn actor_input(entities: &mut crate::sim::entity_store::EntityStore, id: u64, native: &Value) {
    let (actor, mut hot) = entities.hot_slot_mut_for_test(id).unwrap();
    actor.position.put_location(coord(&native["position"]));
    actor
        .position
        .set_z_for_test((int(&native["position"][2]) / 104) as u8);
    {
        let status = hot.status_mut();
        status
            .lifecycle_mut_for_test()
            .set_object_alive_for_test(native["alive"] == 1);
        status
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(native["limbo"] == 1);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(native["marked"] == 1);
        status.set_in_playfield_for_test(native["in_playfield"] == 1);
        status.set_on_bridge_for_test(native["on_bridge"] == 1);
    }
    hot.health_mut().set_for_test(int(&native["health"]));
    if let Some(barrel) = actor.barrel_facing.as_mut() {
        barrel.snap(
            native["turret_facing"][0].as_u64().unwrap() as u16,
            int(&native["frame"]) as u32,
        );
    }
    assert_eq!(native["target"], "0x0");
    hot.mission_mut().apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(int(&native["mission"])),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(int(&native["queued"])),
        movement_bypass_latch: 0,
        handler_state: native["status"].as_u64().unwrap() as u32,
        mission_start_frame: 0,
        ai_counter: native["mission_visit_count"].as_u64().unwrap() as u32,
        dispatch_timer: MissionDispatchTimer::from_raw(
            int(&native["dispatch"][0]),
            int(&native["dispatch"][1]),
        ),
    });
    entities.body_facing_mut_for_test(id).unwrap().snap(
        native["primary_facing"][0].as_u64().unwrap() as u16,
        int(&native["frame"]) as u32,
    );
    entities
        .attack_target_mut_for_test(id)
        .unwrap()
        .set_for_test(None);
}

fn native_nav(native: &Value) -> Option<NavTargetRef> {
    match native["navcom"].as_str().unwrap() {
        "0x0" => None,
        // Original73AADB Scatter publishes this fixture Cell89,51 before
        // the bounded AStar42A5B0 stop. This is an explicit native seam input,
        // not an address-to-cell decoder or a Rust route-selection answer.
        "0x40006e00" => Some(NavTargetRef::cell(89, 51)),
        other => panic!("unmeasured continuation NavCom {other}"),
    }
}

fn fixture_input(fixture: &mut Fixture, rules: &RuleSet, native: &Value) {
    let Fixture {
        sim,
        product,
        producer,
    } = fixture;
    sim.session
        .set_binary_frame_for_test(native["product"]["frame"].as_u64().unwrap() as u32);
    for (id, actor) in [
        (*product, &native["product"]),
        (*producer, &native["producer"]),
    ] {
        actor_input(&mut sim.substrate.entities, id, actor);
        if actor["logic_registered"] == 1 {
            assert!(sim.register_live_object(id));
        } else {
            sim.substrate.logic.remove_first(id);
        }
    }
    let drive = &native["drive"];
    let runtime = DriveLocomotionRuntime::default()
        .with_destination_for_test(
            (drive["destination"] != json!([0, 0, 0])).then(|| coord(&drive["destination"])),
        )
        .with_head_to_for_test((drive["head"] != json!([0, 0, 0])).then(|| coord(&drive["head"])))
        .with_track_for_test(TrackProgress::for_test(
            int(&drive["selector"]),
            int(&drive["cursor"]),
            drive["reversed"] == 1,
            int(&drive["residual"]),
        ))
        .with_track_valid_for_test(drive["valid"] == 1)
        .with_target_speed_fraction_for_test(SimFixed::from_num(f64::from_bits(bits(
            &drive["target_fraction_bits"],
        ))));
    let unit = sim.substrate.entities.get_mut(*product).unwrap();
    assert!(
        unit.locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(runtime))
    );
    unit.foot_speed
        .set_speed_fraction_native_bits(bits(&drive["applied_fraction_bits"]));
    unit.navigation.set_nav_com_for_test(native_nav(native));
    assert_eq!(native["producer_archive"], "0x0");
    sim.substrate.occupancy =
        crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);

    let linked = native["radio_pair"]["unit"]["contacts"][0] != "0x0";
    assert_eq!(
        linked,
        native["radio_pair"]["producer"]["contacts"][0] != "0x0"
    );
    if linked
        && sim
            .substrate
            .entities
            .get(*product)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0)
            .is_none()
    {
        for message in [RadioMessage::Hello, RadioMessage::Tether] {
            assert_eq!(
                radio::transmit(
                    sim,
                    *producer,
                    *product,
                    message,
                    RadioPayload::default(),
                    rules,
                    &mut crate::sim::world::FrameEffects::default()
                )
                .code(),
                1
            );
        }
    } else if !linked
        && sim
            .substrate
            .entities
            .get(*product)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0)
            .is_some()
    {
        // Import the declared post-UnitAI radio seam using the existing
        // reciprocal cleanup owner; no raw tether mutation is introduced.
        assert_eq!(
            radio::transmit_to_contact(
                sim,
                *product,
                RadioMessage::RequestClearance,
                rules,
                &mut crate::sim::world::FrameEffects::default()
            )
            .code(),
            23
        );
    }
    let _ = radio::take_transmit_log();
}

fn assert_actor(
    sim: &Simulation,
    actor: &GameEntity,
    hot: crate::sim::entity_store::HotRow,
    native: &Value,
    name: &str,
) {
    let status = hot.status();
    let body_facing = hot.body_facing();
    let mission = hot.mission();
    assert_eq!(
        xyz(ground_pose::position_world_coord(&actor.position)),
        native["position"],
        "{name}: Location"
    );
    for (key, actual) in [
        ("alive", status.is_object_alive()),
        ("limbo", status.in_limbo()),
        ("marked", status.cell_marked()),
        ("logic_registered", sim.in_logic_vector(actor.stable_id())),
        ("in_playfield", status.in_playfield()),
        ("on_bridge", status.on_bridge()),
    ] {
        assert_eq!(json!(u8::from(actual)), native[key], "{name}: {key}");
    }
    for (key, actual) in [
        ("mission", mission.current().raw()),
        ("queued", mission.queued().raw()),
        ("health", hot.health().current()),
    ] {
        assert_eq!(json!(actual), native[key], "{name}: {key}");
    }
    assert_eq!(
        json!(mission.handler_state()),
        native["status"],
        "{name}: handler state"
    );
    let dispatch = mission.dispatch_timer();
    assert_eq!(
        json!([dispatch.start_frame(), dispatch.delay()]),
        native["dispatch"],
        "{name}: dispatch timer"
    );
    assert_eq!(
        json!(actor.techno_ctor_random_word()),
        native["random_phase_raw_u16"],
        "{name}: retained original constructor phase"
    );
    assert_eq!(
        json!([body_facing.destination(), body_facing.start_word()]),
        native["primary_facing"],
        "{name}: body facing"
    );
    let turret = actor
        .barrel_facing
        .as_ref()
        .map_or(json!([0, 0]), |facing| {
            json!([facing.destination(), facing.start_word()])
        });
    assert_eq!(turret, native["turret_facing"], "{name}: turret facing");
}

fn assert_snapshot(fixture: &Fixture, native: &Value, name: &str) {
    let sim = &fixture.sim;
    let (product, product_hot) = sim
        .substrate
        .entities
        .get_with_hot(fixture.product)
        .unwrap();
    let (producer, producer_hot) = sim
        .substrate
        .entities
        .get_with_hot(fixture.producer)
        .unwrap();
    assert_actor(sim, product, product_hot, &native["product"], name);
    assert_actor(sim, producer, producer_hot, &native["producer"], name);
    assert_door(
        producer.door_phase(),
        producer.door_timer_fields(),
        &native["door"],
        name,
    );
    for (role, actor, other) in [
        ("unit", product, fixture.producer),
        ("producer", producer, fixture.product),
    ] {
        let expected = &native["radio_pair"][role];
        assert_eq!(
            json!(actor.seldom.radio_contacts.capacity()),
            expected["contact_capacity"]
        );
        let contact = (expected["contacts"][0] != "0x0").then_some(other);
        assert_eq!(
            actor.seldom.radio_contacts.slot(0),
            contact,
            "{name}: {role} Contact0"
        );
        assert_eq!(
            actor.seldom.tether.partner(),
            (expected["tether"] == 1).then_some(other),
            "{name}: {role} tether"
        );
    }
    assert_eq!(
        product.navigation.nav_com(),
        native_nav(native),
        "{name}: Unit NavCom"
    );
    let actual = product
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .unwrap();
    let drive = &native["drive"];
    for (key, value) in [
        ("selector", actual.track().turn_index()),
        ("cursor", actual.track().cursor()),
        ("residual", actual.track().residual()),
    ] {
        assert_eq!(json!(value), drive[key], "{name}: Drive {key}");
    }
    assert_eq!(
        json!(u8::from(actual.track().reversed())),
        drive["reversed"]
    );
    assert_eq!(json!(u8::from(actual.track_valid())), drive["valid"]);
    let zero = DriveCoord { x: 0, y: 0, z: 0 };
    assert_eq!(
        xyz(actual.head_to().unwrap_or(zero)),
        drive["head"],
        "{name}: Drive head"
    );
    assert_eq!(
        xyz(actual.destination().unwrap_or(zero)),
        drive["destination"],
        "{name}: Drive destination"
    );
    assert_eq!(
        f64_hex(actual.target_speed_fraction().to_num::<f64>()),
        drive["target_fraction_bits"].as_str().unwrap(),
        "{name}: Drive target fraction"
    );
    assert_eq!(
        f64_hex(product.foot_speed.applied_fraction().to_num::<f64>()),
        drive["applied_fraction_bits"].as_str().unwrap(),
        "{name}: Foot applied fraction"
    );
}

#[test]
fn retail_factory_unload_leaves_match_original_door_track_and_cadence() {
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules = parsed_rules(&ini, &art, None);
    let corpus = corpus();
    let row = &corpus["factory_unload_rows"][0];
    let mut fixture = fixture(&rules, &ini);
    let mut leaves = 0;
    let mut door_calls = 0;
    let mut commence = 0;
    let mut unit_ai_boundaries = 0;
    for call in row["journal"].as_array().unwrap() {
        let operation = call["operation"].as_str().unwrap();
        if operation == "original_unit_ai" {
            unit_ai_boundaries += 1;
            continue;
        }
        let name = format!("{operation}@{}", call["frame"]);
        // The saved native producer remains constructor-only, in limbo,
        // unmarked and Strength0. These are raw leaf inputs; neither the
        // production activation prefix nor the object dispatcher is claimed.
        fixture_input(&mut fixture, &rules, &call["before"]);
        assert_snapshot(&fixture, &call["before"], &name);
        import_rng(&mut fixture.sim, &call["rng"]);
        assert_rng(&fixture.sim, &call["rng"], "before_hex", &name);
        match operation {
            "producer_commence_queued_unload" => {
                commence += 1;
                let now = fixture.sim.session.binary_frame();
                let result = fixture
                    .sim
                    .substrate
                    .mission_commence_exact(fixture.producer, now)
                    .unwrap();
                assert_eq!(json!(u8::from(result)), call["returned_eax"]);
            }
            "original_mission_unload" => {
                leaves += 1;
                let result = mission_unload(
                    &mut fixture.sim,
                    fixture.producer,
                    &rules,
                    &mut ObjectAiCtx::default(),
                )
                .unwrap();
                assert_eq!(
                    json!(result),
                    call["returned_eax"],
                    "{name}: native handler delay"
                );
            }
            "original_techno_door_caller" => {
                door_calls += 1;
                let now = fixture.sim.session.binary_frame();
                fixture
                    .sim
                    .substrate
                    .entities
                    .get_mut(fixture.producer)
                    .unwrap()
                    .advance_door(now);
            }
            other => panic!("unmeasured factory operation {other}"),
        }
        assert_snapshot(&fixture, &call["after"], &name);
        assert_rng(&fixture.sim, &call["rng"], "after_hex", &name);
    }
    assert_eq!(
        (leaves, door_calls, commence, unit_ai_boundaries),
        (9, 2, 1, 75)
    );
    assert_eq!(row["consumer_route_boundary"]["stop_before"], "0x42a5b0");
    // Carrying Door across the real producer calls pins completion ordering.
    // Per-leaf full RNG imports measure each cadence draw without attributing
    // the 75 unexecuted UnitAI turns to this Rust comparison.
}

/// Two original44D880 leaves, not a replay of the intervening BuildingAI,
/// UnitAI or AnimAI visits. Each prior (including all three RNG objects) is
/// imported from that actual call's entry, independently of the Rust result.
#[test]
fn stock_naval_unload_leaves_match_original_mission_door_slots_and_rng() {
    let native = crate::test_fixture::json("tools/sidebar_oracle/factory_naval_output.json");
    assert_eq!(native["schema"], 1);
    let control = native["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["name"] == "stock_dest_no_rally")
        .expect("original stock GAYARD/DEST control");
    let calls: Vec<_> = control["calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|call| call["name"] == "mission_unload")
        .collect();
    assert_eq!(
        calls
            .iter()
            .map(|call| int(&call["frame"]))
            .collect::<Vec<_>>(),
        [0, 15]
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("Hills.mmx")
    else {
        return;
    };
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut rules = retail.rules;
    crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    rules.bind_scheduler_anim_assets(
        &["GAYARD_A".into(), "GAYARD_C".into(), "GAYARD_D".into()],
        &assets,
        "tem",
        "TEMPERATE",
    );

    let assert_boundary = |sim: &Simulation, yard: u64, expected: &Value| {
        let (entity, hot) = sim.substrate.entities.get_with_hot(yard).unwrap();
        let mission = hot.mission();
        let producer = &expected["producer"];
        assert_eq!(
            json!([
                mission.current().raw(),
                mission.queued().raw(),
                mission.handler_state(),
                mission.mission_start_frame(),
                sim.substrate.entities.mission_ai_counter(yard).unwrap(),
            ]),
            json!([
                producer["current"],
                producer["queued"],
                producer["status"],
                producer["mission_start"],
                producer["ai_counter"],
            ]),
            "original current/queued mission and retained dispatch state"
        );
        let dispatch = mission.dispatch_timer();
        assert_eq!(
            json!([dispatch.start_frame(), dispatch.delay()]),
            producer["dispatch_timer"],
            "the leaf returns a delay; the enclosing Mission AI owns its timer write"
        );
        assert_eq!(
            json!([
                entity.building_body_state().unwrap(),
                entity.queued_building_body_state().unwrap(),
                entity.building_ready_latch(),
            ]),
            json!([
                expected["bstate"],
                expected["queued_bstate"],
                expected["ready"]
            ]),
            "body mode and its sole ready byte are independent of mission status"
        );
        let flags = match entity.door_phase() {
            DoorPhase::ClosedStable => (0, 0),
            DoorPhase::Opening => (1, 1),
            DoorPhase::OpenStable => (0, 1),
            DoorPhase::Closing => (1, 0),
        };
        let (anchor, duration, total) = entity.door_timer_fields();
        assert_eq!(
            json!([flags.0, flags.1, anchor, duration, total]),
            json!([
                expected["door"]["active"],
                expected["door"]["opening"],
                expected["door"]["timer"][0],
                expected["door"]["timer"][1],
                expected["door"]["retained_duration"],
            ]),
            "original Door transition and meaningful retained timer fields"
        );
        for slot in expected["slots"].as_array().unwrap() {
            let index = int(&slot["slot"]) as usize;
            let actual = entity.building_art.anim_slots()[index]
                .map(|id| sim.interner.resolve(sim.anim(id).unwrap().type_id()));
            assert_eq!(json!(actual), slot["type"], "native slot{index}");
            if let Some(id) = entity.building_art.anim_slots()[index] {
                let anim = sim.anim(id).unwrap();
                let native_anim = expected["selected_anims"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|anim| anim["pointer"] == slot["pointer"])
                    .unwrap();
                let mut runtime = serde_json::to_value(&anim.runtime()).unwrap();
                for flag in [
                    "first_ai_guard",
                    "constructor_reverse",
                    "inactive",
                    "paused",
                ] {
                    runtime[flag] = json!(u8::from(runtime[flag].as_bool().unwrap()));
                }
                runtime["frame_timer"] = json!([
                    anim.runtime().frame_timer.start_frame(),
                    anim.runtime().frame_timer.duration(),
                ]);
                // The capture predates Anim+11A; no Temporal erase is live.
                assert_eq!(
                    runtime["temporal_paused"],
                    json!(false),
                    "native slot{index}"
                );
                runtime.as_object_mut().unwrap().remove("temporal_paused");
                // The capture predates the veinhole IsVeins animation flag;
                // none of these factory animations are veins.
                assert_eq!(runtime["is_veins"], json!(false), "native slot{index}");
                runtime.as_object_mut().unwrap().remove("is_veins");
                assert_eq!(runtime, native_anim["runtime"], "native slot{index} clock");
            }
        }
    };

    for call in calls {
        assert_eq!(call["entry"], "0x44d880");
        let before = &call["entry_state"];
        let after = &call["return_state"];
        let now = int(&call["frame"]) as u32;
        let mut sim = Simulation::with_seed(0);
        // The joined original fixture supplies its stored speed separately
        // from retail lobby defaults. Normalized Anim constructor clocks
        // consume the value actually read at this native boundary.
        assert!(
            sim.session
                .game_options_mut_for_test()
                .apply_in_game_speed(int(&before["game_speed"]) as u8)
        );
        intern_rule_type_ids(&mut sim.interner, &rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 50_000, 10));
        // Both receivers come from their real retail constructors. The DEST
        // starts held in Limbo; this leaf imports its measured post-Exit prior
        // rather than substituting a land tank or claiming to replay Exit.
        let yard = sim
            .construct_object_limbo_at_height(
                "GAYARD",
                "Americans",
                0,
                0,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let product = sim
            .construct_object_limbo_at_height(
                "DEST",
                "Americans",
                0,
                0,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        for (id, actor) in [(yard, &before["producer"]), (product, &before["product"])] {
            if actor["logic"] == 1 {
                assert!(sim.register_live_object(id));
            }
            let (entity, mut hot) = sim.substrate.entities.hot_slot_mut_for_test(id).unwrap();
            entity.position.put_location(coord(&actor["location"]));
            hot.health_mut().set_for_test(int(&actor["health"]));
            {
                let status = hot.status_mut();
                status
                    .lifecycle_mut_for_test()
                    .set_object_alive_for_test(actor["alive"] == 1);
                status
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(actor["limbo"] == 1);
                status
                    .lifecycle_mut_for_test()
                    .set_cell_marked_for_test(actor["marked"] == 1);
                status.set_in_playfield_for_test(actor["in_playfield"] == 1);
            }
            assert_eq!(actor["contacts"], json!([0]));
            assert!(entity.seldom.radio_contacts.is_empty());
            assert_eq!(
                json!(entity.seldom.radio_contacts.capacity()),
                actor["radio_capacity"]
            );
            assert_eq!(actor["tether"], 0);
            assert_eq!(entity.seldom.tether.partner(), None);
            hot.mission_mut().apply_test_fixture(MissionTestFixture {
                current: MissionId::from_raw(int(&actor["current"])),
                suspended: MissionId::NONE,
                queued: MissionId::from_raw(int(&actor["queued"])),
                movement_bypass_latch: 0,
                handler_state: int(&actor["status"]) as u32,
                mission_start_frame: int(&actor["mission_start"]) as u32,
                ai_counter: int(&actor["ai_counter"]) as u32,
                dispatch_timer: MissionDispatchTimer::from_raw(
                    int(&actor["dispatch_timer"][0]),
                    int(&actor["dispatch_timer"][1]),
                ),
            });
        }
        {
            let (entity, stage) = sim.substrate.entities.get_mut_with_stage(yard).unwrap();
            assert_eq!(before["bstate"], 1);
            assert_eq!(before["queued_bstate"], -1);
            entity.initialize_building_idle_body(stage, 0);
            entity
                .mission_leaf
                .set_building_ready_latch(int(&before["ready"]) as u8);
            entity
                .building_art
                .set_actually_placed_for_test(before["lifecycle_bytes"]["6E4"] == 1);
            assert_eq!(
                json!(u8::from(entity.building_art.damage_state_active())),
                before["lifecycle_bytes"]["6E6"]
            );
            assert_eq!(
                json!(u8::from(entity.building_art.stuff_enabled())),
                before["lifecycle_bytes"]["6EA"]
            );
            if before["door"]["opening"] == 1 {
                entity.open_door(
                    int(&before["door"]["retained_duration"]) as u32,
                    int(&before["door"]["timer"][0]) as u32,
                );
                entity.advance_door(now);
            }
        }
        sim.substrate.occupancy =
            crate::sim::occupancy::OccupancyGrid::rebuild(&sim.substrate.entities);
        for slot in before["slots"].as_array().unwrap() {
            let Some(name) = slot["type"].as_str() else {
                continue;
            };
            let id = set_building_anim_slot(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.building_upgrade_art_names,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.expiry_listeners,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                yard,
                int(&slot["slot"]) as u8,
                false,
                false,
                0,
                &rules,
            )
            .unwrap();
            assert_eq!(sim.interner.resolve(sim.anim(id).unwrap().type_id()), name);
            let prior = before["selected_anims"]
                .as_array()
                .unwrap()
                .iter()
                .find(|anim| anim["pointer"] == slot["pointer"])
                .unwrap();
            let runtime = &prior["runtime"];
            let anim = sim.substrate.anims.get_mut(id).unwrap();
            anim.runtime_mut_for_test().current_frame = int(&runtime["current_frame"]);
            anim.runtime_mut_for_test().frame_step = int(&runtime["frame_step"]);
            anim.runtime_mut_for_test().delay_remaining = int(&runtime["delay_remaining"]);
            anim.runtime_mut_for_test().rate_reload = int(&runtime["rate_reload"]) as u16;
            anim.runtime_mut_for_test().frame_timer = CdTimer::from_raw(
                int(&runtime["frame_timer"][0]),
                int(&runtime["frame_timer"][1]),
            );
            anim.runtime_mut_for_test().loop_remaining = int(&runtime["loop_remaining"]) as u8;
            anim.runtime_mut_for_test().first_ai_guard = runtime["first_ai_guard"] == 1;
            anim.runtime_mut_for_test().constructor_reverse = runtime["constructor_reverse"] == 1;
            anim.runtime_mut_for_test().inactive = runtime["inactive"] == 1;
            anim.runtime_mut_for_test().paused = runtime["paused"] == 1;
        }
        sim.session.set_binary_frame_for_test(now);
        sim.main_rng =
            SimRng::from_native_state_hex_for_test(before["rng"]["main"].as_str().unwrap());
        sim.scenario_rng =
            SimRng::from_native_state_hex_for_test(before["rng"]["scenario"].as_str().unwrap());
        sim.mapgen_rng =
            SimRng::from_native_state_hex_for_test(before["rng"]["mapgen"].as_str().unwrap());
        assert_boundary(&sim, yard, before);
        let slots_before = *sim
            .substrate
            .entities
            .get(yard)
            .unwrap()
            .building_art
            .anim_slots();
        let production_before =
            slots_before[8].map(|id| (id, sim.anim(id).unwrap().runtime().clone()));
        let delay = mission_unload(&mut sim, yard, &rules, &mut ObjectAiCtx::default()).unwrap();
        assert_eq!(
            json!(delay),
            call["return_eax"],
            "frame{now}: original handler delay"
        );
        assert_eq!(call["return_eax"], 15);
        assert_boundary(&sim, yard, after);
        for (name, actual) in [
            ("main", sim.main_rng.native_state_hex()),
            ("scenario", sim.scenario_rng.native_state_hex()),
            ("mapgen", sim.mapgen_rng.native_state_hex()),
        ] {
            assert!(
                actual == after["rng"][name].as_str().unwrap(),
                "frame{now}: exact original {name} RNG output"
            );
        }
        if let Some(idle) = slots_before[18] {
            assert!(
                sim.anim(idle).is_none(),
                "the displaced Idle18 is scalar-deleted"
            );
        }
        if let Some((id, runtime)) = production_before {
            assert_eq!(
                sim.substrate
                    .entities
                    .get(yard)
                    .unwrap()
                    .building_art
                    .anim_slots()[8],
                Some(id)
            );
            assert_eq!(
                *sim.anim(id).unwrap().runtime(),
                runtime,
                "state4 retains the actual running Production8"
            );
        }
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn original_unit_move_deployment_guards_match_mission_dispatch() {
    let data = corpus();
    let rows = data["unit_move_guard_rows"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    let Some((ini, art)) = retail_rules_and_art() else {
        return;
    };
    let rules = parsed_rules(&ini, &art, None);
    for row in rows {
        let name = row["input"]["name"].as_str().unwrap();
        let before = &row["before"];
        let after = &row["after"];
        let actor = &before["actor"];
        let now = row["input"]["frame"].as_u64().unwrap() as u32;
        let mut sim = Simulation::with_seed(0);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 64, &rules)
            .unwrap();
        sim.session.set_binary_frame_for_test(now);
        let nav = |value: &Value| {
            value.as_array().map(|pair| {
                NavTargetRef::cell(
                    pair[0].as_u64().unwrap() as u16,
                    pair[1].as_u64().unwrap() as u16,
                )
            })
        };
        let (entity, mission) = sim.substrate.entities.get_mut_with_mission(id).unwrap();
        mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_raw(int(&actor["mission"])),
            suspended: MissionId::NONE,
            queued: MissionId::from_raw(int(&actor["queued"])),
            movement_bypass_latch: 0,
            handler_state: int(&actor["status"]) as u32,
            mission_start_frame: 0,
            ai_counter: int(&actor["mission_visit_count"]) as u32,
            dispatch_timer: MissionDispatchTimer::from_raw(
                int(&actor["dispatch"][0]),
                int(&actor["dispatch"][1]),
            ),
        });
        let flags = &row["input"]["flags"];
        entity.set_unit_simple_deploy_for_test(flags[0] != 0, flags[1] != 0, flags[2] != 0);
        entity
            .navigation
            .set_nav_com_for_test(nav(&before["navcell"]));
        let door = bytes(before["door"].as_str().unwrap());
        // The original reader/4A51F0 setup supplies these inputs. This pins
        // the dispatch decision; the separate19 controls compare Door math.
        assert_eq!(door[24..26], [1, 1]);
        assert_eq!(dword(&door, 16), dword(&door, 20));
        entity.open_door(dword(&door, 16) as u32, dword(&door, 8) as u32);
        assert_door(
            entity.door_phase(),
            entity.door_timer_fields(),
            &before["door"],
            name,
        );
        import_rng(&mut sim, &row["rng_pair"]);

        // The arena's pose differs from the native crop. Only dispatch inputs
        // and effects are compared: this guard never resolves coordinates.
        super::super::dispatch_foot_mission(&mut sim, id, &rules, &mut ObjectAiCtx::default())
            .unwrap();

        let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
        let mission = hot.mission();
        let expected = &after["actor"];
        assert_eq!(mission.current().raw(), int(&expected["mission"]), "{name}");
        assert_eq!(mission.queued().raw(), int(&expected["queued"]), "{name}");
        assert_eq!(
            mission.handler_state(),
            int(&expected["status"]) as u32,
            "{name}"
        );
        let timer = mission.dispatch_timer();
        assert_eq!(
            json!([timer.start_frame(), timer.delay()]),
            expected["dispatch"],
            "{name}"
        );
        assert_eq!(
            timer.delay(),
            int(&row["handler_return_eax"]),
            "{name}: original handler return"
        );
        assert_eq!(
            entity.navigation.nav_com(),
            nav(&after["navcell"]),
            "{name}"
        );
        let leaf = entity.mission_leaf.as_unit().unwrap();
        for (key, value) in [
            ("0x6e0", leaf.deployed()),
            ("0x6e1", leaf.deploy_begin_active()),
            ("0x6e2", leaf.deploy_reverse_active()),
        ] {
            assert_eq!(json!(value), after["unit_bytes"][key], "{name}: {key}");
        }
        assert_eq!(
            before["door"], after["door"],
            "{name}: original skipped Door"
        );
        assert_door(
            entity.door_phase(),
            entity.door_timer_fields(),
            &after["door"],
            name,
        );
        assert_rng(&sim, &row["rng_pair"], "after_hex", name);
    }
}

/// ClearBib449540 with a busy exit: the head's occupant takes the null
/// Scatter, then each object beside the head scatters away from the head
/// Cell's centre (`0x004495AD..0x0044968F`). The track sits in the head's
/// north-east corner, where the octants to the neighbours would turn, so for
/// every jitter draw a computer tank east of the head heads further east and
/// one north of it further north, each with a queued Move.
#[test]
fn a_busy_factory_exit_pushes_its_neighbours_away_from_the_head() {
    use crate::sim::mission::MissionType;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=200\nSpeed=6\nSpeedType=Track\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .unwrap();
    for seed in 0..16 {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, seed);
        let spawn = |sim: &mut Simulation, x, y| {
            let id = sim
                .spawn_object("MTNK", "Russians", x, y, 0, &rules)
                .unwrap();
            sim.substrate
                .entities
                .mission_mut_for_test(id)
                .unwrap()
                .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
            id
        };
        spawn(&mut sim, 15, 15);
        let east = spawn(&mut sim, 16, 15);
        let north = spawn(&mut sim, 15, 14);
        let producer = sim.next_stable_object_id();
        let track = DriveCoord {
            x: 15 * 256 + 255,
            y: 15 * 256 + 1,
            z: 0,
        };
        assert!(super::clear_factory_exit_bib(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            &sim.houses,
            producer,
            track,
            &rules,
        ));
        // The world caller's drain: the head's Scatters, then the
        // neighbours' pass.
        sim.apply_call_follow_ups_for_test(&rules);
        let cell = |id: u64| match sim.substrate.entities.get(id).unwrap().navigation.nav_com() {
            Some(NavTargetRef::Cell { rx, ry }) => (rx, ry),
            other => panic!("seed {seed}: tank {id} took no cell: {other:?}"),
        };
        assert_eq!(
            cell(east).0,
            17,
            "seed {seed}: east of the head, further east"
        );
        assert_eq!(
            cell(north).1,
            13,
            "seed {seed}: north of the head, further north"
        );
        for id in [east, north] {
            assert_eq!(
                sim.substrate.entities.mission(id).unwrap().queued(),
                MissionId::from_known(MissionType::Move)
            );
        }
    }
}

/// Mission_Guard (`0x004496B0`) clears a weapons factory's busy bib
/// (`0x00449929..0x00449940`) before its Rate tail draws on the Scenario
/// stream (`0x004499BB..0x00449A36`), so the bib's Scatters draw first.
/// Every retail war factory keeps HasStupidGuardMode's default, yes, and
/// returns before the bib (`0x004497F4`); a mod's may not.
#[test]
fn a_guarding_war_factory_draws_its_rate_after_clearing_its_bib() {
    use crate::sim::mission::MissionType;
    let Some((mut ini, art)) = retail_rules_and_art() else {
        return;
    };
    ini.merge(&IniFile::from_str("[GAWEAP]\nHasStupidGuardMode=no\n"));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0);
    let factory = sim
        .spawn_object("GAWEAP", "Russians", 12, 12, 0, &rules)
        .unwrap();
    let now = sim.session.binary_frame();
    let (entity, mission) = sim
        .substrate
        .entities
        .get_mut_with_mission(factory)
        .unwrap();
    mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Guard),
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 1,
        mission_start_frame: now,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(now),
    });
    let track = factory_exit_track_coordinate(
        ground_pose::position_world_coord(&entity.position),
        rules.object("GAWEAP").unwrap(),
    );
    let head = ((track.x / 256) as u16, (track.y / 256) as u16);
    for (x, y) in [head, (head.0 + 1, head.1)] {
        let tank = sim
            .spawn_object("MTNK", "Russians", x, y, 0, &rules)
            .unwrap();
        sim.substrate
            .entities
            .mission_mut_for_test(tank)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    }
    let (_, draws) = crate::sim::rng::trace_draws(|| {
        super::dispatch(
            &mut sim,
            factory,
            &rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        )
    });
    let from = |draw: &Value, caller: &str| draw["callers"].as_str().unwrap().contains(caller);
    let rate = draws
        .iter()
        .position(|draw| from(draw, "rate_delay"))
        .expect("the Rate tail draws");
    assert!(
        draws
            .iter()
            .any(|draw| from(draw, "apply_left_call_follow_ups")),
        "the busy exit's Scatters draw"
    );
    assert!(
        draws[rate..]
            .iter()
            .all(|draw| !from(draw, "apply_left_call_follow_ups")),
        "the Scatters draw before the Rate"
    );
}

/// Mission_Unload state 2 for a Teleport product (`0x0044DFAD..0x0044E163`):
/// the retail Chrono Miner takes a Drive piggyback over its Teleport and
/// leaves the bay on track 0x42, as a Drive product does
/// (`0x0044DF72..0x0044DFA4`); once it stops past the bay the Drive ends and
/// its Teleport is back.
#[test]
fn a_chrono_miner_leaves_the_war_factory_on_the_bay_track() {
    use crate::rules::locomotor_type::LocomotorKind;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x0044_DFAD, 48);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session
        .set_current_house_for_test(sim.interner.get("Americans"));
    let grid = path_grid_snapshot(&sim.map.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
        .unwrap();
    // A rival building keeps the skirmish from ending in victory.
    sim.spawn_object("NAPOWR", "Russians", 14, 30, 0, &rules)
        .unwrap();
    // ExitObject's War Factory arm (`0x00444492`) places the product in the
    // bay, makes the factory its contact and queues the factory's Unload.
    let miner = sim
        .construct_object_limbo_at_height(
            "CMIN",
            "Americans",
            0,
            0,
            0,
            0,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    assert!(matches!(
        crate::sim::production::exit_produced_object(
            &mut sim,
            &rules,
            factory,
            miner,
            (0, 0),
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ),
        crate::sim::ai_base_building::BuildingExit::Placed
    ));
    let active = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(miner)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .active_kind()
    };
    let bay_track = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(miner)
            .unwrap()
            .locomotor
            .as_ref()
            .and_then(|loco| loco.selected_drive_runtime())
            .and_then(|drive| drive.retained())
            .is_some_and(|drive| drive.track().turn_index() == 0x42)
    };
    assert_eq!(active(&sim), LocomotorKind::Teleport);

    let mut on_track = false;
    for _ in 0..600 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if active(&sim) == LocomotorKind::Drive && bay_track(&sim) {
            on_track = true;
            break;
        }
    }
    assert!(on_track, "the Chrono Miner runs the bay track on a Drive");

    // Past the bay the Drive stops and ends back onto the Teleport.
    let mut teleport_again = false;
    for _ in 0..600 {
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if active(&sim) == LocomotorKind::Teleport {
            teleport_again = true;
            break;
        }
    }
    assert!(teleport_again, "the Drive piggyback ends past the bay");
    let unit = sim.substrate.entities.get(miner).unwrap();
    let (rx, ry) = (unit.position.rx(), unit.position.ry());
    assert!(
        sim.substrate.occupancy.first_building_on_layer(
            rx,
            ry,
            crate::sim::movement::locomotor::MovementLayer::Ground
        ) != Some(factory),
        "out of the bay at ({rx}, {ry})"
    );
}

/// #3593, under Fix Original Gameplay Bugs: a factory captured while its door
/// is still opening keeps Unload, so the product drives out for the new owner,
/// where natively it stays in the bay forever.
#[test]
fn a_factory_captured_while_its_door_opens_lets_the_product_out_only_under_the_fix() {
    use crate::sim::mission::MissionType;
    use crate::sim::world::FrameEffects;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    for (fix, capture_after) in [(false, 1usize), (false, 20), (true, 1), (true, 20)] {
        let mut rules = retail.rules.clone();
        rules.general.fix_original_bugs = fix;
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x0044_8260, 48);
        intern_rule_type_ids(&mut sim.interner, &rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session
            .set_current_house_for_test(sim.interner.get("Americans"));
        sim.session.game_options_mut_for_test().short_game = false;
        let grid = path_grid_snapshot(&sim.map.path_grid)
            .map(|grid| (*grid).clone())
            .unwrap();
        let factory = sim
            .spawn_object("GAWEAP", "Russians", 20, 20, 0, &rules)
            .unwrap();
        // A plant each keeps both houses in the game.
        sim.spawn_object("NAPOWR", "Russians", 14, 30, 0, &rules)
            .unwrap();
        sim.spawn_object("GAPOWR", "Americans", 34, 30, 0, &rules)
            .unwrap();
        let tank = construct_object_limbo_at_height(
            &mut sim.substrate,
            &mut sim.interner,
            &sim.session,
            &sim.object_placement_scope,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.houses,
            &mut sim.planning,
            "HTNK",
            "Russians",
            0,
            0,
            0,
            0,
            &rules,
            &mut FrameEffects::default(),
        )
        .unwrap();
        assert!(matches!(
            crate::sim::production::exit_produced_object(
                &mut sim,
                &rules,
                factory,
                tank,
                (0, 0),
                None,
                &mut FrameEffects::default(),
            ),
            crate::sim::ai_base_building::BuildingExit::Placed
        ));
        let tick = |sim: &mut Simulation| {
            let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
            sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        };
        for _ in 0..capture_after {
            tick(&mut sim);
        }
        let producer_mission = sim.substrate.entities.mission(factory).unwrap();
        assert_eq!(
            producer_mission.current().known(),
            Some(MissionType::Unload)
        );
        assert!(
            producer_mission.handler_state() <= 2,
            "the capture lands before the product starts driving"
        );
        let americans = sim.interner.get("Americans").unwrap();
        sim.change_owner_with_rules(
            factory,
            americans,
            &rules,
            None,
            &mut FrameEffects::default(),
        );
        let left = (0..600).any(|_| {
            tick(&mut sim);
            let unit = sim.substrate.entities.get(tank).unwrap();
            sim.substrate.occupancy.first_building_on_layer(
                unit.position.rx(),
                unit.position.ry(),
                crate::sim::movement::locomotor::MovementLayer::Ground,
            ) != Some(factory)
        });
        assert_eq!(
            left, fix,
            "captured after {capture_after} frames (fix {fix}): only the fix lets the tank out"
        );
        if !fix {
            continue;
        }
        let finished = (0..300).any(|_| {
            tick(&mut sim);
            sim.substrate
                .entities
                .mission(factory)
                .unwrap()
                .current()
                .known()
                != Some(MissionType::Unload)
        });
        assert!(finished, "the captured factory never finished unloading");
        assert_eq!(sim.substrate.entities.get(tank).unwrap().owner(), americans);
    }
}

/// Rules with a War Factory whose exit Cell is (+2, +1), as the retail ones,
/// and one product per way out. TANK drives.
fn war_factory_rules(phobos: bool) -> RuleSet {
    const DRIVE: &str = "{4A582741-9839-11d1-B709-00A024DDAFD1}";
    const JUMPJET: &str = "{92612C46-F71F-11d1-AC9F-006008055BB5}";
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=TANK\n1=HELI\n2=BLIMP\n3=ROCKETEER\n\
         [BuildingTypes]\n0=WEAP\n\
         [E1]\nStrength=100\nSpeed=4\nLocomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
         [TANK]\nStrength=300\nSpeed=6\nSpeedType=Track\nLocomotor={DRIVE}\n\
         [HELI]\nStrength=300\nSpeed=6\nLocomotor={JUMPJET}\nJumpJet=yes\n\
         [BLIMP]\nStrength=300\nSpeed=6\nLocomotor={JUMPJET}\nBalloonHover=yes\n\
         [ROCKETEER]\nStrength=300\nSpeed=6\nLocomotor={JUMPJET}\nJumpJet=yes\nBalloonHover=yes\n\
         [WEAP]\nStrength=1000\nFactory=UnitType\nWeaponsFactory=yes\n\
         HasStupidGuardMode=no\nExitCoord=512,256,0\n[Clear]\nBuildable=yes\n"
    )))
    .unwrap();
    let weap = rules.object_mut_for_test("WEAP").unwrap();
    // Unread, the exit would fall back to the foundation's centre.
    assert_eq!(weap.exit_coord, Some((512, 256, 0)));
    weap.foundation = "5x3".into();
    rules.set_phobos_for_test(phobos);
    rules
}

/// A War Factory of the Americans at (8, 8) in Unload at `state`: the exit
/// Cell is (10, 9), the door's (11, 9) and the bib's (12, 9).
fn unloading_factory(rules: &RuleSet, state: u32) -> (Simulation, u64) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 7);
    let factory = sim
        .spawn_object("WEAP", "Americans", 8, 8, 0, rules)
        .unwrap();
    let entity = sim.substrate.entities.get_mut(factory).unwrap();
    entity.seldom.radio_contacts.set_capacity(1);
    let mission = sim
        .substrate
        .entities
        .mission_mut_for_test(factory)
        .unwrap();
    mission.set_current_for_test(
        MissionId::from_known(crate::sim::mission::MissionType::Unload),
        state,
    );
    mission.write_queue_and_clear_b8(MissionId::NONE);
    (sim, factory)
}

/// A resting unit in Guard with room for one contact, inside the factory or
/// not: an open placement scope admits it to the foundation.
fn park(sim: &mut Simulation, rules: &RuleSet, ty: &str, owner: &str, x: u16) -> u64 {
    let bracket = sim.object_placement_scope.open();
    let id = sim.spawn_object(ty, owner, x, 9, 0, rules).unwrap();
    sim.object_placement_scope.close(bracket);
    let entities = &mut sim.substrate.entities;
    entities
        .mission_mut_for_test(id)
        .unwrap()
        .set_current_for_test(
            MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
        );
    let unit = entities.get_mut(id).unwrap();
    unit.seldom.radio_contacts.set_capacity(1);
    id
}

fn unload_visit(sim: &mut Simulation, factory: u64, rules: &RuleSet) {
    mission_unload(sim, factory, rules, &mut ObjectAiCtx::default());
}

fn first_contact(sim: &Simulation, id: u64) -> Option<u64> {
    let entity = sim.substrate.entities.get(id).unwrap();
    entity.seldom.radio_contacts.slot(0)
}

/// Phobos `0x0044955D`: a War Factory clears its bib only for a first contact
/// that drives over it. gamemd clears it whatever the contact.
#[test]
fn phobos_clears_the_bib_only_for_a_product_that_drives_over_it() {
    use crate::sim::mission::MissionType::{Guard, Unload};
    let cases = [
        (true, Some("TANK"), true),
        (true, Some("HELI"), true),
        (true, Some("BLIMP"), true),
        (true, Some("ROCKETEER"), false),
        (true, None, false),
        (false, Some("ROCKETEER"), true),
        (false, None, true),
    ];
    // Mission_Guard clears the bib at state 1 too, if HasStupidGuardMode=no.
    for ((phobos, product, cleared), mission) in cases
        .into_iter()
        .flat_map(|case| [(case, Unload), (case, Guard)])
    {
        let context = format!("Phobos {phobos}, {product:?}, {mission:?}");
        let rules = war_factory_rules(phobos);
        let (mut sim, factory) = unloading_factory(&rules, 1);
        if let Some(product) = product {
            let id = park(&mut sim, &rules, product, "Americans", 10);
            let entity = sim.substrate.entities.get_mut(factory).unwrap();
            entity.seldom.radio_contacts.set_slot(0, id);
        }
        let parked = park(&mut sim, &rules, "TANK", "Americans", 12);
        sim.substrate
            .entities
            .mission_mut_for_test(factory)
            .unwrap()
            .set_current_for_test(MissionId::from_known(mission), 1);
        super::dispatch(
            &mut sim,
            factory,
            &rules,
            &mut ObjectAiCtx::default(),
            &mut false,
        );
        let parked = sim.substrate.entities.get(parked).unwrap();
        assert_eq!(parked.navigation.nav_com().is_some(), cleared, "{context}");
        // A busy bib keeps an Unload at state 1. Guard ignores the answer.
        assert_eq!(
            sim.substrate
                .entities
                .mission(factory)
                .unwrap()
                .handler_state(),
            if cleared || mission == Guard { 1 } else { 2 },
            "{context}"
        );
    }
}

/// Phobos `0x0044E202`: a tethered product whose locomotor has no destination
/// goes to the door Cell, and to the one beyond it once the door Cell is its
/// NavCom. Unit SetDestination (`0x00742D98`) lists the latter for a product
/// still linked to its factory. RA2 mode's (`0x00706683`) lists the former, so
/// the product does not start.
#[test]
fn phobos_sends_a_stopped_product_on_while_it_is_tethered() {
    let door = NavTargetRef::cell(12, 9);
    let beyond = NavTargetRef::cell(13, 9);
    for (case, phobos, nav_com, listed, state, scattered) in [
        ("stopped", true, Some(door), None, 3, true),
        ("at the door", true, Some(door), Some(beyond), 3, true),
        ("in RA2 mode", true, None, Some(door), 3, true),
        ("flying", true, Some(door), None, 3, false),
        ("moving", true, Some(beyond), None, 3, false),
        ("infantry", true, None, None, 3, false),
        ("no contact", true, None, None, 3, false),
        ("untethered", true, None, None, 4, false),
        ("stopped", false, None, None, 3, false),
        ("untethered", false, None, None, 4, false),
    ] {
        let context = format!("{case}, Phobos {phobos}");
        let mut rules = war_factory_rules(phobos);
        rules.set_ra2_for_test(case == "in RA2 mode");
        let (mut sim, factory) = unloading_factory(&rules, 3);
        let ty = match case {
            "infantry" => "E1",
            "flying" => "ROCKETEER",
            _ => "TANK",
        };
        let product = park(&mut sim, &rules, ty, "Americans", 11);
        let parked = park(&mut sim, &rules, "TANK", "Americans", 12);
        if case == "moving" {
            sim.set_unit_destination(
                product,
                beyond,
                &rules,
                true,
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
        let entities = &mut sim.substrate.entities;
        for (from, to) in [(factory, product), (product, factory)] {
            let entity = entities.get_mut(from).unwrap();
            if case != "no contact" {
                entity.seldom.radio_contacts.set_slot(0, to);
            }
            if case != "untethered" {
                entity.attach_tether(to);
            }
        }
        if case == "at the door" {
            let unit = entities.get_mut(product).unwrap();
            unit.navigation.set_nav_com_for_test(Some(door));
        }
        unload_visit(&mut sim, factory, &rules);
        let entities = &sim.substrate.entities;
        let navigation = &entities.get(product).unwrap().navigation;
        assert_eq!(navigation.nav_com(), nav_com, "{context}");
        assert_eq!(navigation.nav_list(), listed.as_slice(), "{context}");
        assert_eq!(
            entities.mission(factory).unwrap().handler_state(),
            state,
            "{context}"
        );
        let parked = entities.get(parked).unwrap();
        assert_eq!(
            parked.navigation.nav_com().is_some(),
            scattered,
            "{context}"
        );
    }
}

/// Phobos `0x0044E260`: at the end of an Unload the factory links the first
/// own vehicle at rest on the ground between its door and its exit Cell, from
/// the door inward, and queues another Unload.
#[test]
fn phobos_ends_an_unload_with_another_for_a_stuck_vehicle() {
    use crate::sim::mission::MissionType::{Guard, Unload};
    const DOOR: usize = 0;
    const EXIT: usize = 1;
    for (case, phobos, linked, queued) in [
        ("both", true, Some(DOOR), Some(Unload)),
        ("both", false, None, Some(Guard)),
        ("moving", true, Some(EXIT), Some(Unload)),
        ("enemy", true, Some(EXIT), Some(Unload)),
        ("infantry", true, Some(EXIT), Some(Unload)),
        ("one level up", true, Some(DOOR), Some(Unload)),
        ("higher", true, Some(EXIT), Some(Unload)),
        ("below ground", true, Some(EXIT), Some(Unload)),
        ("outside", true, None, Some(Guard)),
        ("exit past the door", true, Some(DOOR), Some(Unload)),
        ("link refused", true, None, Some(Unload)),
        ("door not closed", true, None, None),
        ("naval, door not closed", true, Some(DOOR), Some(Unload)),
    ] {
        let context = format!("{case}, Phobos {phobos}");
        let mut rules = war_factory_rules(phobos);
        let weap = rules.object_mut_for_test("WEAP").unwrap();
        match case {
            "exit past the door" => weap.exit_coord = Some((1024, 256, 0)),
            "naval, door not closed" => weap.naval = true,
            _ => {}
        }
        let (mut sim, factory) = unloading_factory(&rules, 4);
        let cells = if case == "outside" { [12, 9] } else { [11, 10] };
        let first = if case == "infantry" { "E1" } else { "TANK" };
        let owner = if case == "enemy" {
            "Russians"
        } else {
            "Americans"
        };
        let units = [(first, owner, cells[0]), ("TANK", "Americans", cells[1])]
            .map(|(ty, owner, x)| park(&mut sim, &rules, ty, owner, x));
        if case == "moving" {
            sim.set_unit_destination(
                units[DOOR],
                NavTargetRef::cell(14, 9),
                &rules,
                true,
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
        let now = sim.session.binary_frame();
        let entities = &mut sim.substrate.entities;
        let height = match case {
            "one level up" => Some(104),
            "higher" => Some(105),
            "below ground" => Some(-1),
            _ => None,
        };
        if height.is_some() {
            let unit = entities.get_mut(units[DOOR]).unwrap();
            unit.position.set_exact_z_leptons_for_test(height);
        }
        let factory_entity = entities.get_mut(factory).unwrap();
        if case.ends_with("door not closed") {
            factory_entity.open_door(20, now);
            assert_ne!(factory_entity.door_phase(), DoorPhase::ClosedStable);
        }
        if case == "link refused" {
            let unit = entities.get_mut(units[DOOR]).unwrap();
            unit.seldom.radio_contacts.set_slot(0, units[EXIT]);
        }
        unload_visit(&mut sim, factory, &rules);
        assert_eq!(
            first_contact(&sim, factory),
            linked.map(|unit| units[unit]),
            "{context}"
        );
        let entities = &sim.substrate.entities;
        assert_eq!(
            entities.mission(factory).unwrap().queued().known(),
            queued,
            "{context}"
        );
    }
}

/// A retail Allied War Factory at (20, 20), whose exit cell is (22, 21), in a
/// two-player match.
struct RetailFactory {
    sim: Simulation,
    rules: RuleSet,
    grid: crate::sim::pathfinding::PathGrid,
    factory: u64,
}

impl RetailFactory {
    fn new(retail: &RuleSet, phobos: bool) -> Self {
        let mut rules = retail.clone();
        rules.set_phobos_for_test(phobos);
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 0x0044_E260, 48);
        intern_rule_type_ids(&mut sim.interner, &rules);
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session
            .set_current_house_for_test(sim.interner.get("Americans"));
        sim.session.game_options_mut_for_test().short_game = false;
        let grid = path_grid_snapshot(&sim.map.path_grid)
            .map(|grid| (*grid).clone())
            .unwrap();
        let factory = sim
            .spawn_object("GAWEAP", "Americans", 20, 20, 0, &rules)
            .unwrap();
        // A plant each keeps both houses in the game.
        sim.spawn_object("NAPOWR", "Russians", 14, 30, 0, &rules)
            .unwrap();
        sim.spawn_object("GAPOWR", "Americans", 34, 30, 0, &rules)
            .unwrap();
        let mut world = Self {
            sim,
            rules,
            grid,
            factory,
        };
        world.run(5);
        world
    }

    fn run(&mut self, ticks: u32) {
        for _ in 0..ticks {
            let commands = take_due_commands(&self.sim.session, &mut self.sim.pending_commands);
            self.sim
                .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 33);
        }
    }

    /// Hand a finished vehicle to the factory; `None` if it is busy.
    fn deliver(&mut self, ty: &str) -> Option<u64> {
        use crate::sim::world::FrameEffects;
        let unit = self
            .sim
            .construct_object_limbo_at_height(
                ty,
                "Americans",
                0,
                0,
                0,
                0,
                &self.rules,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let exit = crate::sim::production::exit_produced_object(
            &mut self.sim,
            &self.rules,
            self.factory,
            unit,
            (0, 0),
            None,
            &mut FrameEffects::default(),
        );
        (exit == crate::sim::ai_base_building::BuildingExit::Placed).then_some(unit)
    }

    fn order(
        &mut self,
        unit: u64,
        mission: crate::sim::mission::MissionType,
        to: crate::sim::combat::TargetKind,
    ) {
        self.sim.apply_megamission_command(
            unit,
            mission,
            None,
            Some(to),
            crate::sim::command::MegaMissionTarget::Null,
            &self.rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }

    /// The player's move order out of the bay.
    fn order_away(&mut self, unit: u64) {
        self.order(
            unit,
            crate::sim::mission::MissionType::Move,
            crate::sim::combat::TargetKind::Cell(32, 36),
        );
    }

    fn cell(&self, unit: u64) -> (u16, u16) {
        let position = &self.sim.substrate.entities.get(unit).unwrap().position;
        (position.rx(), position.ry())
    }
}

/// The player orders a new vehicle away before the War Factory has opened its
/// door. The order drops the radio link, so the factory opens and closes the
/// door with nobody driving out, and the vehicle stays on the exit cell, deaf
/// to every later order. Phobos follows with another Unload (`0x0044E260`)
/// that brings it to the front of the bay. Orders from before it drives are
/// lost, and the next one takes it away.
///
/// The Chrono Miner stays stuck with Phobos too: a Teleport locomotor at rest
/// answers its own place as its destination (`0x007180CC`), never null.
#[test]
fn a_vehicle_ordered_away_before_the_door_opens_gets_out_only_with_phobos_on() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    // YHVR hovers; its link survives an order given later than this.
    for (phobos, ty, orders, freed) in [
        (true, "MTNK", [1, 1], true),
        (true, "MTNK", [25, 25], true),
        (true, "MTNK", [45, 45], true),
        (true, "MTNK", [25, 50], true),
        (true, "MTNK", [25, 80], true),
        (true, "MTNK", [25, 110], true),
        (true, "MTNK", [25, 130], true),
        (true, "YHVR", [1, 1], true),
        (true, "CMIN", [25, 25], false),
        (false, "MTNK", [25, 25], false),
        (false, "YHVR", [1, 1], false),
    ] {
        let context = format!("Phobos {phobos}, {ty} ordered after {orders:?} frames");
        let mut world = RetailFactory::new(&retail.rules, phobos);
        let unit = world.deliver(ty).unwrap();
        let mut frame = 0;
        for order in orders {
            world.run(order - frame);
            frame = order;
            assert_eq!(world.cell(unit), (22, 21), "{context}");
            world.order_away(unit);
        }
        world.run(300);
        let left_bay = world.cell(unit) != (22, 21);
        assert_eq!(left_bay, freed, "{context}");
        assert_ne!(world.cell(unit), (32, 36), "{context}");
        world.order_away(unit);
        world.run(600);
        let end = if freed { (32, 36) } else { (22, 21) };
        assert_eq!(world.cell(unit), end, "{context}");
    }
}

/// The factory looks once, as its Unload ends. A vehicle given an order in
/// that very frame has a destination then, so it waits for the next Unload.
#[test]
fn phobos_misses_a_vehicle_ordered_as_the_unload_ends_until_the_next_unload() {
    use crate::sim::mission::MissionType::Guard;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut world = RetailFactory::new(&retail.rules, true);
    let unit = world.deliver("MTNK").unwrap();
    world.run(25);
    // An order on every frame, so that one falls on the last of the Unload.
    let ended = (0..200).any(|_| {
        world.order_away(unit);
        world.run(1);
        let mission = world.sim.substrate.entities.mission(world.factory).unwrap();
        mission.effective().known() == Some(Guard)
    });
    assert!(ended, "the factory did not look away");
    world.run(300);
    assert_eq!(world.cell(unit), (22, 21));
    let next = world.deliver("MTNK").unwrap();
    world.run(600);
    assert_ne!(world.cell(next), (22, 21));
    assert_ne!(world.cell(unit), (22, 21));
    world.order_away(unit);
    world.run(600);
    assert_eq!(world.cell(unit), (32, 36));
}

/// A stuck vehicle sent to a depot or a refinery links to it, and refuses the
/// factory's HELLO. Phobos queues the Unload all the same, so the factory
/// opens and closes its door, delivering nothing, until another order ends
/// that link. Without Phobos the factory works on and the vehicle stays.
#[test]
fn a_stuck_vehicle_linked_elsewhere_holds_the_factory_until_it_is_reordered() {
    use crate::sim::combat::TargetKind;
    use crate::sim::mission::MissionType::Enter;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    for phobos in [true, false] {
        for (ty, dock) in [("MTNK", "GADEPT"), ("HARV", "GAREFN")] {
            let context = format!("Phobos {phobos}, {ty} to {dock}");
            let mut world = RetailFactory::new(&retail.rules, phobos);
            let dock = world
                .sim
                .spawn_object(dock, "Americans", 30, 24, 0, &world.rules)
                .unwrap();
            let unit = world.deliver(ty).unwrap();
            // A depot takes only a damaged vehicle.
            world
                .sim
                .substrate
                .entities
                .health_mut_for_test(unit)
                .unwrap()
                .set_for_test(100);
            world.run(25);
            world.order_away(unit);
            world.run(35);
            world.order(unit, Enter, TargetKind::Entity(dock));
            world.run(300);
            let delivered = (0..40).any(|_| {
                world.run(25);
                world.deliver("MTNK").is_some()
            });
            assert_eq!(delivered, !phobos, "{context}");
            assert_eq!(world.cell(unit), (22, 21), "{context}");
            assert_eq!(first_contact(&world.sim, unit), Some(dock), "{context}");
            world.order_away(unit);
            world.run(700);
            assert_eq!(world.cell(unit) != (22, 21), phobos, "{context}");
            assert!(world.deliver("MTNK").is_some(), "{context}");
        }
    }
}
