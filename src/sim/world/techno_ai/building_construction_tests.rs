//! Construction comparisons through the existing per-object mission owner.
//! The saved original routes supply controls and per-frame state. Full stock
//! Grand/Anim/RNG joins are covered separately; these inherited routes substitute
//! Grand_Opening and do not certify its downstream effects.

use super::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::sim::components::BuildingUp;
use crate::sim::game_entity::EntityStoreFixtures;
use crate::sim::world::PlacementEvidence;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::world_spawn::spawn_object_limbo_at_height;
use serde_json::Value;

fn corpus() -> &'static Value {
    crate::test_fixture::json("tools/spatial_oracle/building_construction.json")
}

fn constructed(control: [i32; 3], origin: i32) -> (Simulation, RuleSet, u64) {
    constructed_with("", control, origin)
}

fn constructed_with(
    extra_general: &str,
    control: [i32; 3],
    origin: i32,
) -> (Simulation, RuleSet, u64) {
    constructed_with_keys(extra_general, "", "", control, origin)
}

fn constructed_with_keys(
    extra_general: &str,
    type_sections: &str,
    building_extra: &str,
    control: [i32; 3],
    origin: i32,
) -> (Simulation, RuleSet, u64) {
    let mut rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "{extra_general}[BuildingTypes]\n0=B\n{type_sections}[B]\nStrength=100\n{building_extra}"
    )))
    .unwrap();
    rules.set_buildup_control_for_test("B", control);
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(origin as u32);
    sim.session.game_options_mut_for_test().game_speed = 0;
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.map.resolved_terrain,
        &mut sim.map.shared_cell_dummy,
        &mut sim.map.real_cell_bridge_flags_0x1180,
        &mut sim.map.dynamic_terrain_cells,
        &mut sim.map.ice_cracks,
        test_flat_ground_grid(16),
    );
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let id = spawn_object_limbo_at_height(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &sim.object_placement_scope,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.houses,
        &mut sim.planning,
        "B",
        "Americans",
        5,
        5,
        0,
        0,
        &rules,
    )
    .unwrap();
    assert!(
        sim.reveal_constructed_object_at_height(
            id,
            5,
            5,
            0,
            0,
            PlacementEvidence::EvaluateMark,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .is_some()
    );
    (sim, rules, id)
}

/// This failed before migration: computer frame0 still had mission-1 because
/// the old construction owner ran at the frame tail, after every object's visit.
#[test]
fn construction_completes_within_its_native_object_visit() {
    let corpus = corpus();
    let mut compared = 0;
    for row in corpus["route"].as_array().unwrap() {
        let input = &row["input"];
        let route = input["route"].as_str().unwrap();
        if route == "sale" {
            continue;
        }
        let control = serde_json::from_value(input["control"].clone()).unwrap();
        let (mut sim, rules, id) = constructed(control, 0);
        let entry = match route {
            "player" => BuildingUp::placed_by_player(control, 0),
            "computer" => BuildingUp::placed_by_computer(control, 0),
            "deploy" => BuildingUp::deployed(control, 0),
            other => panic!("unknown native route {other}"),
        };
        sim.substrate
            .entities
            .install_building_up_for_test(id, entry, 0);
        if route == "player" {
            // Original4FB4A6 ->43CD01. This inherited primitive row supplies
            // the already selected yard; the production PLACE test exercises
            // its actual selection, HELLO, C and first-contact teardown.
            sim.substrate.entities.begin_building_body(
                id,
                crate::sim::building_construction::BuildingBodyMode::Idle,
                0,
            );
        }
        let mut completed_at = None;
        for frame in row["frames"].as_array().unwrap() {
            let now = frame["frame"].as_u64().unwrap() as u32;
            sim.session.set_binary_frame_for_test(now);
            sim.object_ai_visit_one(id, Some(&rules), &mut ObjectAiCtx::default());
            let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
            let stage_value = sim.substrate.entities.construction_stage_value(id).unwrap();
            let context = format!("{} frame{now}", input["name"]);
            if crate::sim::building_construction_tests::native_route::assert_frame(
                entity,
                hot.mission(),
                stage_value,
                frame,
                &context,
            ) {
                completed_at = Some(now as i32);
                break;
            }
        }
        if route == "player" {
            assert_eq!(
                crate::sim::building_construction::player_placement_frames_to_complete(
                    control,
                    &sim.session.game_options(),
                ),
                completed_at,
                "{}: presentation estimate",
                input["name"]
            );
        }
        compared += 1;
    }
    assert_eq!(compared, 18);
}

/// Five original Mission_Construction slices end before Update's post-ready
/// Commence and queued-body application. Execute those same production owners,
/// observing the intermediate state rather than maintaining another mission.
#[test]
fn construction_matches_the_original_mission_visits() {
    let corpus = corpus();
    let mut compared = 0;
    for row in corpus["mission"].as_array().unwrap() {
        let input = &row["input"];
        let frames = row["frames"].as_array().unwrap();
        let origin = frames[0]["timer"][0].as_i64().unwrap() as i32 - 1;
        let control = serde_json::from_value(input["control"].clone()).unwrap();
        let (mut sim, rules, id) = constructed(control, origin);
        sim.substrate.entities.install_building_up_for_test(
            id,
            BuildingUp::placed_by_computer(control, origin),
            origin,
        );
        for frame in frames {
            let now = origin + frame["frame"].as_i64().unwrap() as i32;
            sim.session.set_binary_frame_for_test(now as u32);
            update_animation_for_test(&mut sim, id, &rules);
            dispatch(
                &mut sim,
                id,
                &rules,
                &mut ObjectAiCtx::default(),
                &mut false,
            );
            let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
            let context = format!("{} frame{now}", input["name"]);
            assert_eq!(
                i64::from(hot.mission().current().raw()),
                frame["mission"].as_i64().unwrap(),
                "{context}: mission"
            );
            assert_eq!(
                i64::from(hot.mission().queued().raw()),
                frame["queued"].as_i64().unwrap(),
                "{context}: queue"
            );
            assert_eq!(
                u64::from(hot.mission().handler_state()),
                frame["status"].as_u64().unwrap(),
                "{context}: status"
            );
            assert_eq!(
                entity.building_body_state().map(i64::from),
                frame["bstate"].as_i64(),
                "{context}: BState"
            );
            assert_eq!(
                u64::from(entity.building_ready_latch()),
                frame["done"].as_u64().unwrap(),
                "{context}: ready"
            );
            let stage = sim.substrate.entities.stage(id).unwrap();
            assert_eq!(
                i64::from(stage.value()),
                frame["stage"].as_i64().unwrap(),
                "{context}: stage"
            );
            assert_eq!(
                i64::from(stage.rate()),
                frame["rate"].as_i64().unwrap(),
                "{context}: rate"
            );
            assert_eq!(
                [
                    i64::from(stage.timer().start_frame()),
                    i64::from(stage.timer().duration())
                ],
                [
                    frame["timer"][0].as_i64().unwrap(),
                    frame["timer"][1].as_i64().unwrap()
                ],
                "{context}: clock"
            );
            assert_eq!(
                i64::from(hot.mission().dispatch_timer().delay()),
                frame["delay"].as_i64().unwrap(),
                "{context}: dispatch"
            );
            let opening = frame["calls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|call| call[0] == "grand_opening");
            assert_eq!(
                entity.building_art.actually_placed(),
                opening,
                "{context}: opening"
            );
        }
        compared += 1;
    }
    assert_eq!(compared, 5);
}

/// Phobos `BuildingStartFacing` replaces the byte the construction site writes
/// at its ready step (`0x449AFE`); the port must keep the ruled direction after
/// the buildup, not snap back to the dormant north.
#[test]
fn a_ruled_start_facing_survives_the_construction_mission() {
    let corpus = corpus();
    let row = corpus["route"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["input"]["route"] == "computer")
        .expect("a computer construction route");
    let control = serde_json::from_value(row["input"]["control"].clone()).unwrap();
    for (extra_general, expected) in [("[General]\nBuildingStartFacing=64\n", 64u8), ("", 0)] {
        let (mut sim, rules, id) = constructed_with(extra_general, control, 0);
        sim.substrate.entities.install_building_up_for_test(
            id,
            BuildingUp::placed_by_computer(control, 0),
            0,
        );
        for frame in row["frames"].as_array().unwrap() {
            let now = frame["frame"].as_u64().unwrap() as u32;
            sim.session.set_binary_frame_for_test(now);
            sim.object_ai_visit_one(id, Some(&rules), &mut ObjectAiCtx::default());
        }
        let mission = sim.substrate.entities.mission(id).expect("built");
        assert_eq!(
            i64::from(mission.current().raw()),
            5,
            "{extra_general:?}: the ready step queued Guard"
        );
        assert_eq!(
            crate::util::direction_tables::round_facing16_to_8(
                sim.substrate
                    .entities
                    .body_facing_current(id, sim.session.binary_frame())
                    .unwrap()
            ),
            expected,
            "{extra_general:?}: the direction after the buildup"
        );
    }
}

fn update_animation_for_test(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    update_animation(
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
        &sim.houses,
        &mut sim.expiry_listeners,
        &mut sim.map,
        &mut sim.dirty_cells,
        &sim.power_states,
        &sim.super_weapons,
        &mut sim.alpha_shapes,
        id,
        rules,
    );
}

/// The sale path must carry `BuildingType::SellBuildupLength` from the rules
/// through `BuildingClass::AnimationAI`'s archive-less branch (`0x4511D6`),
/// not only through a direct `BuildingBody::update` call. This drives the real
/// sale mission and the production `update_animation` bridge; a regression that
/// passes `None` here leaves the staged body unready at the configured frame.
#[test]
fn production_sale_uses_the_configured_buildup_length() {
    let (mut sim, rules, id) = constructed_with_keys(
        "[General]\nPhobos=yes\n",
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nStrength=100\n",
        "Cost=100\nUndeploysInto=UNIT\nSellBuildupLength=10\n",
        [0, 30, 1],
        0,
    );
    assert_eq!(rules.object("B").unwrap().sell_buildup_length(&rules), 10);

    crate::sim::production::begin_selling(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.sound_events,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        0,
        &rules,
        id,
        crate::sim::building_construction::BuildingDown::commenced(0, false),
    );
    let (slot, entity) = sim
        .substrate
        .entities
        .get_in_hot_slot(id)
        .expect("the fixture building is alive");
    let mission = sim.substrate.entities.mission_at(slot);
    assert!(
        entity.building_down(mission),
        "the fixture entered Mission_Selling"
    );

    // Stage zero and stage one are mission visits; stage one begins the body at
    // stage 0. The body then advances one stage per frame from frame 3.
    for frame in 1..=11 {
        sim.session.set_binary_frame_for_test(frame);
        assert!(
            sim.object_ai_visit_one(id, Some(&rules), &mut ObjectAiCtx::default()),
            "frame {frame}: the sale building was visited"
        );
        let entity = sim.substrate.entities.get(id).expect("still building");
        assert_eq!(
            entity.building_ready_latch(),
            0,
            "frame {frame}: ready only at the configured stage"
        );
    }
    assert_eq!(
        sim.substrate.entities.construction_stage_value(id),
        Some(9),
        "frame 11: one stage before the configured length"
    );

    sim.session.set_binary_frame_for_test(12);
    update_animation_for_test(&mut sim, id, &rules);
    let entity = sim.substrate.entities.get(id).expect("still building");
    assert_eq!(
        entity.building_ready_latch(),
        1,
        "frame 12: the body became ready at stage 10"
    );
    assert_eq!(
        sim.substrate.entities.construction_stage_value(id),
        Some(10),
        "frame 12: the configured SellBuildupLength"
    );
}
