//! Hover arithmetic against original execution:
//! `tools/spatial_oracle/hover_speed_altitude.{py,json,meta.json}` runs
//! SpeedUpdate (0x00515ED0) and the altitude controller (0x00513D20), and
//! `tools/robot_offline_oracle.{py,json,meta.json}` runs Power_Off
//! (0x00516BF0).

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;

/// Original5171C0/514D10/744210 over the oracle's supplied scene. Native
/// execution records full32-bit raw words; the Rust raw-occupation owner
/// represents their low byte. Constructor, head production and outer Foot
/// Limbo are outside these rows; the lifecycle regression covers that join.
#[test]
fn mark_all_occupation_bits_matches_original_head_and_raw_plane_controls() {
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::map::resolved_terrain::{test_clear_cell, test_grid};
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::world::Simulation;

    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/locomotor_force_track.hover_mark_all.json",
    ))
    .expect("original Hover Mark_All controls");
    let null = DriveCoord { x: 0, y: 0, z: 0 };
    let slot = |value: &serde_json::Value| Some(coord(value)).filter(|coord| *coord != null);
    let unslot = |value: Option<DriveCoord>| {
        let value = value.unwrap_or(null);
        serde_json::json!([value.x, value.y, value.z])
    };
    let mut rows = 0;
    for row in corpus["cases"].as_array().unwrap() {
        let input = &row["input"];
        let structural = input["structural"].as_bool().unwrap();
        let mut sim = Simulation::new();
        sim.install_resolved_terrain_for_new_map(test_grid(32, 32, |rx, ry| {
            let mut cell = test_clear_cell(rx, ry);
            cell.level = 2;
            cell.template_height = 2;
            if structural {
                cell.bridge_facts.raw_flags |= BRIDGE_FLAG_STRUCTURAL;
                cell.has_bridge_deck = true;
                cell.bridge_walkable = true;
                cell.bridge_deck_level = 6;
            }
            cell
        }));
        let mut entity = GameEntity::test_default(1, "YHVR", "Confederation", 9, 10);
        entity
            .position
            .set_exact_z_leptons_for_test(Some(int(&input["location"][2])));
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.set_foot_occupation_enabled(false);
        entity.set_on_bridge(input["on_bridge"].as_bool().unwrap());
        let mut loco =
            LocomotorState::for_test_kind(crate::rules::locomotor_type::LocomotorKind::Hover);
        loco.set_runtime_payload_for_test(
            super::super::locomotion::piggyback::LocomotorRuntimePayload::Hover(HoverRuntime {
                destination: slot(&input["destination"]),
                head: slot(&input["head"]),
                ..HoverRuntime::default()
            }),
        );
        entity.locomotor = Some(loco);
        entity
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![2]);
        if input["stop_first"].as_bool().unwrap() {
            assert!(super::process::hover_stop_moving(&mut entity));
        }
        let retained = entity
            .locomotor
            .as_ref()
            .unwrap()
            .hover_runtime()
            .unwrap()
            .clone();
        sim.substrate.entities.insert(entity);
        for cell in row["before_mark"]["raw_cells"].as_array().unwrap() {
            let rx = int(&cell["cell"][0]) as u16;
            let ry = int(&cell["cell"][1]) as u16;
            sim.substrate
                .raw_cell_occupation
                .mark_ground(rx, ry, int(&cell["ground"]) as u8);
            sim.substrate
                .raw_cell_occupation
                .mark_deck(rx, ry, int(&cell["deck"]) as u8);
        }
        let streams = (
            sim.scenario_rng.state(),
            sim.main_rng.state(),
            sim.mapgen_rng.state(),
        );

        locomotor_mark_all_occupation_bits(
            &mut sim.substrate,
            &mut sim.lifecycle_test_events,
            &sim.map.path_grid,
            &sim.map.resolved_terrain,
            1,
            int(&input["mode"]) != 0,
            crate::rules::ruleset::RuleSet::empty_for_test().ares_form(),
        );

        let entity = sim.substrate.entities.get(1).unwrap();
        let hover = entity.locomotor.as_ref().unwrap().hover_runtime().unwrap();
        assert_eq!(
            *hover, retained,
            "Mark_All preserves the active Hover: {input}"
        );
        let raw_cells: Vec<_> = row["output"]["raw_cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|cell| {
                let rx = int(&cell["cell"][0]) as u16;
                let ry = int(&cell["cell"][1]) as u16;
                serde_json::json!({"cell": [rx, ry],
                "ground": sim.substrate.raw_cell_occupation.ground_bits(rx, ry),
                "deck": sim.substrate.raw_cell_occupation.deck_bits(rx, ry)})
            })
            .collect();
        let location = super::super::foot_coordinate::current_coordinate(entity);
        let actual = serde_json::json!({
            "head": unslot(hover.head), "destination": unslot(hover.destination),
            "location": [location.x, location.y, location.z],
            "occupation_enabled": entity.foot_occupation_enabled(),
            "path_head": entity.navigation.path_replay().remaining_directions().first().map_or(-1, |&word| i32::from(word)),
            "raw_cells": raw_cells,
        });
        let mut expected = row["output"].clone();
        for cell in expected["raw_cells"].as_array_mut().unwrap() {
            for plane in ["ground", "deck"] {
                cell[plane] = serde_json::json!(int(&cell[plane]) as u8);
            }
        }
        assert_eq!(actual, expected, "{input}");
        assert_eq!(
            (
                sim.scenario_rng.state(),
                sim.main_rng.state(),
                sim.mapgen_rng.state()
            ),
            streams
        );
        rows += 1;
    }
    assert_eq!(rows, 16);
}

fn vectors() -> Vec<serde_json::Value> {
    serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/hover_speed_altitude.json",
    ))
    .expect("hover oracle vectors")
}

fn bits(value: &serde_json::Value) -> NativeF64Bits {
    NativeF64Bits::from_bits(value.as_u64().expect("f64 bits"))
}

fn int(value: &serde_json::Value) -> i32 {
    value.as_i64().expect("integer") as i32
}

/// The oracle's two rule sets (`RULE_SETS`), written at their Rules offsets.
fn oracle_rules(name: &str) -> RuleSet {
    let [bob, boost, accel, brake, dampen] = match name {
        "constructor" => [
            0x403e_0000_0000_0000,
            0x3ff4_cccc_cccc_cccd,
            0x3f9e_b851_eb85_1eb8,
            0x3f9e_b851_eb85_1eb8,
            0x3fe9_9999_9999_999a,
        ],
        "retail" => [
            0x3fa4_7ae1_4000_0000,
            0x3ff8_0000_0000_0000,
            0x3f94_7ae1_4000_0000,
            0x3f9e_b851_e000_0000,
            0x3fd9_9999_9999_9999,
        ],
        other => panic!("rule set {other}"),
    }
    .map(NativeF64Bits::from_bits);
    let mut rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let general = &mut rules.general;
    general.hover_height = 120;
    general.hover_bob = bob;
    general.hover_boost = boost;
    general.hover_acceleration = accel;
    general.hover_brake = brake;
    general.hover_dampen = dampen;
    general.gravity = 6;
    rules
}

/// The reader's defaults are the constructor's (0x00665E2B..0x00665E81), and
/// retail `rulesmd.ini` gives the oracle's retail set.
#[test]
fn hover_keys_read_the_constructor_defaults_and_retail_values() {
    let read = |rules: &RuleSet| {
        let general = &rules.general;
        (
            general.hover_height,
            general.hover_bob,
            general.hover_boost,
            general.hover_acceleration,
            general.hover_brake,
            general.hover_dampen,
        )
    };
    let expected = |name| read(&oracle_rules(name));
    assert_eq!(
        read(&RuleSet::from_ini(&IniFile::from_str("")).unwrap()),
        expected("constructor")
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
        return;
    };
    assert_eq!(read(&retail), expected("retail"));
    assert_eq!(retail.general.gravity, 6);
}

fn coord(value: &serde_json::Value) -> DriveCoord {
    DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    }
}

/// SpeedUpdate from its head arm: the request (distance, power and Push
/// arms), SpeedMult and the ramp toward `min(mult * request, 1)`. The
/// oracle's zeroed steering facing turns at once, so its turn gate always
/// passes; the gate and the look-ahead facing are not compared.
#[test]
fn request_and_ramp_match_original_speed_update() {
    let mut rows = 0;
    for row in vectors()
        .iter()
        .filter(|row| row["input"]["kind"] == "speed")
    {
        let input = &row["input"];
        let rules = oracle_rules(input["rules"].as_str().unwrap());
        let path = [int(&input["path"][0]), int(&input["path"][1])];
        let destination = coord(&input["destination"]);
        let mut hover = HoverRuntime {
            destination: (destination != DriveCoord { x: 0, y: 0, z: 0 }).then_some(destination),
            head: Some(coord(&input["head"])),
            speed_request: bits(&input["request"]),
            speed_current: bits(&input["current"]),
            speed_mult: bits(&input["mult"]),
            pushed: input["pushed"] == 1,
            ..HoverRuntime::default()
        };
        // Is_Powered 0x00516C70: the powered byte or a positive height.
        let airborne = input["powered"] == 1 || int(&input["height"]) > 0;
        hover.choose_request(
            coord(&input["location"]),
            coord(&input["head"]),
            airborne,
            int(&input["frame"]) as u32,
        );
        hover.ramp_speed(path[0] != -1 && path[0] == path[1], &rules);
        assert_eq!(
            (hover.speed_request, hover.speed_current, hover.speed_mult),
            (
                bits(&row["request"]),
                bits(&row["current"]),
                bits(&row["mult"])
            ),
            "{input}"
        );
        rows += 1;
    }
    assert_eq!(rows, 336);
}

/// `HoverAcceleration=0` and `HoverBrake=0` divide to infinity in gamemd
/// (0x0051617F, 0x005161B7), which its compares turn into the target speed
/// and a full stop.
#[test]
fn zero_hover_time_keys_reach_the_target_at_once() {
    let rows = vectors();
    let row = rows
        .iter()
        .find(|row| row["input"]["kind"] == "speed")
        .unwrap();
    let mut rules = oracle_rules(row["input"]["rules"].as_str().unwrap());
    rules.general.hover_acceleration = NativeF64Bits::from_bits(0);
    rules.general.hover_brake = NativeF64Bits::from_bits(0);
    let mut hover = HoverRuntime {
        speed_request: NativeF64Bits::ONE,
        speed_mult: NativeF64Bits::ONE,
        ..HoverRuntime::default()
    };
    hover.ramp_speed(true, &rules);
    assert_eq!(hover.speed_current, NativeF64Bits::ONE);
    hover.speed_request = NativeF64Bits::from_bits(0);
    hover.ramp_speed(true, &rules);
    assert_eq!(hover.speed_current, NativeF64Bits::from_bits(0));
}

/// `HoverBoost=1e999` reads as infinity, which the masked FPU carries: a zero
/// request then makes the target `inf * 0`, NaN, and the unordered compare
/// at 0x0051615E (`TEST AH,0x1`) makes that target 1, so the Foot keeps
/// ramping up exactly as it does toward a full request.
#[test]
fn infinite_hover_boost_ramps_toward_full_speed() {
    let infinite = RuleSet::from_ini(&IniFile::from_str("[General]\nHoverBoost=1e999\n")).unwrap();
    let ordinary = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut boosted = HoverRuntime::moving_for_test(None, NativeF64Bits::ONE);
    let mut plain = boosted.clone();
    boosted.ramp_speed(true, &infinite);
    boosted.speed_request = NativeF64Bits::POSITIVE_ZERO;
    boosted.ramp_speed(true, &infinite);
    plain.ramp_speed(false, &ordinary);
    plain.ramp_speed(false, &ordinary);
    assert_eq!(boosted.speed_mult, infinite.general.hover_boost);
    assert_eq!(boosted.speed_current, plain.speed_current);
}

/// `HoverDampen=1e999` reads as infinity: the spring offset becomes
/// `(offset - Gravity) * inf`, -inf, and the next step's height converts
/// that through ftol's integer indefinite instead of trapping.
#[test]
fn infinite_hover_dampen_drives_the_spring_to_negative_infinity() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nHoverDampen=1e999\n")).unwrap();
    let mut hover = HoverRuntime::default();
    let height = rules.general.hover_height;
    hover.altitude_step(height, false, 1, 0, true, &rules);
    hover.altitude_step(height, false, 1, 1, true, &rules);
    assert_eq!(hover.bob_offset.bits(), f64::NEG_INFINITY.to_bits());
}

/// `HoverBob=1e999` reads as infinity, so the bob period's ftol gives the
/// integer indefinite's low dword, 0, where gamemd's `IDIV` at 0x00513E35
/// faults. VERA takes a zero remainder instead: no bob, the Foot rests at its
/// height.
#[test]
fn infinite_hover_bob_leaves_the_foot_without_a_bob() {
    let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nHoverBob=1e999\n")).unwrap();
    let mut hover = HoverRuntime::default();
    let height = rules.general.hover_height;
    assert_eq!(
        hover.altitude_step(height, false, 1, 7, false, &rules),
        height
    );
}

/// The altitude controller: SetHeight's argument and the spring offset. The
/// climbing test's answer is the original run's (0x00513DC8 compare); the
/// ground-ahead lookup that feeds it (`hover_altitude`) is not compared.
#[test]
fn altitude_step_matches_original_controller() {
    let mut rows = 0;
    for row in vectors()
        .iter()
        .filter(|row| row["input"]["kind"] == "altitude")
    {
        let input = &row["input"];
        let rules = oracle_rules(input["rules"].as_str().unwrap());
        let mut hover = HoverRuntime {
            bob_offset: bits(&input["bob"]),
            ..HoverRuntime::default()
        };
        let visible = hover.altitude_step(
            int(&input["height"]),
            row["climbing"].as_bool().unwrap(),
            int(&input["id"]),
            int(&input["frame"]),
            input["powered"] == 1,
            &rules,
        );
        assert_eq!(
            (visible, hover.bob_offset),
            (int(&row["visible"]), bits(&row["bob"])),
            "{input}"
        );
        rows += 1;
    }
    assert_eq!(rows, 800);
}

/// Power_Off (0x00516BF0) through [`Simulation::hover_power_off`]: the spin
/// of a powered Foot (byte or height) neither sleeping nor entering, with
/// its two Scenario draws, then Stop_Moving (0x00516320) and the base
/// Power_Off. With no terrain, GetHeight (0x005F5F40) is the Location's Z.
#[test]
fn power_off_matches_original_execution() {
    use crate::sim::world::Simulation;

    let vectors: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/robot_offline_oracle.json"))
            .expect("robot offline oracle vectors");
    let null = DriveCoord { x: 0, y: 0, z: 0 };
    let slot = |value: &serde_json::Value| Some(coord(value)).filter(|coord| *coord != null);
    let mut rows = 0;
    for row in vectors["hover_power_off"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        let mut entity =
            crate::sim::game_entity::GameEntity::test_default(1, "ROBO", "Americans", 10, 12);
        let mut locomotor = super::super::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Hover,
        );
        locomotor.set_powered_for_test(row["powered"].as_bool().unwrap());
        locomotor.set_runtime_payload_for_test(
            super::super::locomotion::piggyback::LocomotorRuntimePayload::Hover(HoverRuntime {
                destination: slot(&row["destination"]),
                head: slot(&row["head"]),
                shove_turning: row["shove"][0].as_bool().unwrap(),
                shove_steps: int(&row["shove"][1]),
                ..HoverRuntime::default()
            }),
        );
        entity.locomotor = Some(locomotor);
        entity
            .position
            .set_exact_z_leptons_for_test(Some(int(&row["height"])));
        entity.mission.set_current_for_test(
            crate::sim::mission::MissionId::from_raw(int(&row["mission"])),
            0,
        );
        entity
            .navigation
            .path_replay_mut()
            .set_directions_for_test(vec![int(&row["path_head"]) as u8]);
        let mut sim = Simulation::new();
        sim.substrate.entities.insert(entity);
        let seed = row["seed"].as_u64().unwrap();
        *sim.scenario_rng = crate::sim::rng::SimRng::new(seed);
        assert!(
            crate::sim::world::Simulation::hover_power_off(
                &mut sim.scenario_rng,
                &mut sim.substrate,
                &sim.map.resolved_terrain,
                1
            ),
            "{name}"
        );

        let mut expected = row["expected"].clone();
        let draws = expected.as_object_mut().unwrap().remove("draws").unwrap();
        let entity = sim.substrate.entities.get(1).unwrap();
        let locomotor = entity.locomotor.as_ref().unwrap();
        let hover = locomotor.hover_runtime().unwrap();
        let rng = sim.scenario_rng.logical_view();
        let unslot = |coord: Option<DriveCoord>| {
            let coord = coord.unwrap_or(null);
            serde_json::json!([coord.x, coord.y, coord.z])
        };
        let actual = serde_json::json!({
            "shove": [hover.shove_turning, hover.shove_steps],
            "powered": locomotor.is_powered(),
            "destination": unslot(hover.destination),
            "head": unslot(hover.head),
            "path_head": entity
                .navigation
                .path_replay()
                .remaining_directions()
                .first()
                .map_or(-1, |&word| i32::from(word)),
            "rng_indices": [rng.index_a, rng.index_b],
        });
        assert_eq!(actual, expected, "{name}");
        // The recorded draws, replayed from the same seed, end where the
        // port's did.
        let mut replay = crate::sim::rng::SimRng::new(seed);
        for draw in draws.as_array().unwrap() {
            assert_eq!(
                replay.next_range_i32_inclusive(int(&draw[0]), int(&draw[1])),
                int(&draw[2]),
                "{name}"
            );
        }
        assert_eq!(replay.state(), sim.scenario_rng.state(), "{name}");
        rows += 1;
    }
    assert_eq!(rows, 49);
}

/// Run_AStar `0x004CBBA0` starts at Foot vt+0x4C (`0x004DBDF0`): a Hover whose
/// route ran out short of its live head searches from the head's cell, so the
/// new route holds no step back onto the head.
#[test]
fn a_route_search_starts_at_the_cell_of_the_live_head() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::{DriveCoord, NavTargetRef};
    use crate::sim::movement::FindPathResult;
    use crate::sim::movement::movement_tick::FootPathRequest;
    use crate::sim::world::{FrameEffects, Simulation};

    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HOVR\n[HOVR]\nStrength=300\nArmor=heavy\nSpeed=8\n\
         MovementZone=Amphibious\nSpeedType=Hover\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .expect("hover rules");
    let mut sim = Simulation::with_seed(7);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let id = sim
        .spawn_object("HOVR", "Americans", 10, 10, 64, &rules)
        .expect("spawn hover");
    assert!(sim.set_unit_destination(
        id,
        NavTargetRef::cell(14, 10),
        &rules,
        true,
        &mut FrameEffects::default(),
    ));
    sim.process_hover_locomotor(id, &rules, None, &mut FrameEffects::default())
        .expect("first step");
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .navigation
        .path_replay_mut()
        .set_directions_for_test(Vec::new());

    let request = FootPathRequest::track(
        &sim.substrate.entities,
        id,
        DriveCoord::cell(14, 10, 0),
        0,
        sim.playfield_bounds(),
    )
    .expect("live hover");
    let found = sim
        .foot_find_path(&request, &rules, None, &mut FrameEffects::default())
        .expect("searches");

    assert_ne!(found, FindPathResult::Failed);
    let directions = sim
        .substrate
        .entities
        .get(id)
        .unwrap()
        .navigation
        .path_replay()
        .remaining_directions()
        .to_vec();
    assert_eq!(directions.len(), 3, "from the head at (11,10) to (14,10)");
}

/// The Foot setter restarts an expired movement timer ahead of a Hover
/// Move_To (0x004D95B3..0x004D9601), so Path_And_Arrival's gate
/// (0x00516621..0x00516645) refuses the search inside the order. Its tail
/// zeroes the timer (0x004D96F0..0x004D9707) and the next Process searches.
#[test]
fn an_order_leaves_the_first_search_to_the_next_process() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::NavTargetRef;
    use crate::sim::world::{FrameEffects, Simulation};

    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HOVR\n[HOVR]\nStrength=300\nArmor=heavy\nSpeed=8\n\
         MovementZone=Amphibious\nSpeedType=Hover\n\
         Locomotor={4A582742-9839-11d1-B709-00A024DDAFD1}\n",
    ))
    .expect("hover rules");
    let mut sim = Simulation::with_seed(7);
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let id = sim
        .spawn_object("HOVR", "Americans", 10, 10, 64, &rules)
        .expect("spawn hover");

    assert!(sim.set_unit_destination(
        id,
        NavTargetRef::cell(14, 10),
        &rules,
        true,
        &mut FrameEffects::default(),
    ));

    let entity = sim.substrate.entities.get(id).unwrap();
    let hover = entity.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    assert_eq!(hover.head, None, "the order alone takes no step");
    assert!(
        entity
            .navigation
            .path_replay()
            .remaining_directions()
            .is_empty(),
        "and finds no route"
    );
    let frame = sim.session.binary_frame() as i32;
    assert!(
        entity
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(frame),
        "the setter's tail leaves the next Process free to search"
    );

    sim.process_hover_locomotor(id, &rules, None, &mut FrameEffects::default())
        .expect("hover process");

    let entity = sim.substrate.entities.get(id).unwrap();
    let hover = entity.locomotor.as_ref().unwrap().hover_runtime().unwrap();
    let head = hover.head.expect("Process admitted the first cell");
    assert_eq!((head.x / 256, head.y / 256), (11, 10));
    assert_eq!(
        entity.navigation.path_replay().remaining_directions().len(),
        3,
        "ProcessMovement consumed the first of the four steps"
    );
}
