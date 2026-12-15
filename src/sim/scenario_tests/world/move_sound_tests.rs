//! Foot4DA806..4DAB3C comparisons from original SQD execution.
//! Native Process is a declared no-movement boundary. Component tests compose
//! the existing counter and sound owners; the retail test below runs the real
//! production frame and Ship Process, without claiming native movement parity.

use super::{SimSoundEvent, Simulation, TickLane};
use crate::sim::world::move_sound::MoveSoundState;
use crate::map::entities::EntityCategory;
use crate::rules::move_sound_tests::{assert_binding, fixture_rules, native};
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::rng::SimRng;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::util::fixed_math::SimFixed;
use serde_json::{Value, json};

fn actor_state(sim: &Simulation, id: u64) -> Value {
    let hot = sim.test_parts().substrate.entities.hot_of(id).unwrap();
    json!({
        "body_counter": hot.body_frame_counter().get(),
        "active_raw": u8::from(hot.move_sound().is_active()),
        "countdown": hot.move_sound().countdown(),
    })
}

fn expected_state(value: &Value) -> Value {
    json!({"body_counter": value["body_counter"],
        "active_raw": value["active_raw"], "countdown": value["countdown"]})
}

fn assert_rng(sim: &Simulation, expected: &Value, context: &str) {
    for (name, rng) in [
        ("main", sim.test_parts().main_rng.native_state_hex()),
        ("scenario", sim.test_parts().scenario_rng.native_state_hex()),
        ("mapgen", sim.test_parts().mapgen_rng.native_state_hex()),
    ] {
        assert_eq!(
            rng,
            expected["rng"][name].as_str().unwrap(),
            "{context}: complete {name} continuation"
        );
    }
}

fn scene(input: &Value, before: &Value, rules: &RuleSet) -> (Simulation, u64) {
    let seed = input["seed"].as_u64().unwrap_or(31);
    let mut sim = Simulation::with_seed(seed);
    *sim.test_parts_mut().main_rng = SimRng::new(seed);
    *sim.test_parts_mut().scenario_rng = SimRng::new(seed);
    *sim.test_parts_mut().mapgen_rng = SimRng::new(seed);
    intern_rule_type_ids(&mut sim.test_parts_mut().interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.test_parts_mut().interner.intern("Americans");
    sim.test_parts_mut().houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    let id = sim.substrate_mut_for_test().allocate_stable_id();
    let xyz: Vec<_> = before["xyz"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_i64().unwrap() as i32)
        .collect();
    let mut actor = GameEntity::test_default(
        id,
        "SQD",
        "Americans",
        (xyz[0] / 256) as u16,
        (xyz[1] / 256) as u16,
    );
    actor.set_owner_for_test(owner);
    actor.set_type_ref_for_test(sim.test_parts_mut().interner.intern("SQD"));
    actor.set_category_for_test(EntityCategory::Unit);
    actor
        .position
        .set_sub_x_for_test(SimFixed::from_num(xyz[0] % 256));
    actor
        .position
        .set_sub_y_for_test(SimFixed::from_num(xyz[1] % 256));
    actor.position.set_z_for_test((xyz[2] / 104) as u8);
    actor.position.set_exact_z_leptons_for_test(Some(xyz[2]));
    actor.locomotor = Some(LocomotorState::from_object_type(
        rules.object("SQD").unwrap(),
        0,
    ));
    actor.set_falling_down_for_test(input["falling"].as_u64().unwrap_or(0) != 0);
    actor
        .crash
        .set_crashing_for_test(input["crashing"].as_u64().unwrap_or(0) != 0);
    sim.test_parts_mut().substrate.entities.insert(actor);
    let status = sim
        .test_parts_mut()
        .substrate
        .entities
        .status_mut_for_test(id)
        .unwrap();
    status
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(input["limbo"].as_u64().unwrap_or(0) != 0);
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(input["alive"].as_u64().unwrap_or(1) != 0);
    status.lifecycle_mut_for_test().set_cell_marked_for_test(false);
    sim.test_parts_mut().substrate
        .entities
        .body_frame_counter_mut_for_test(id)
        .unwrap()
        .set_for_test(before["body_counter"].as_u64().unwrap() as u32);
    *sim.test_parts_mut().substrate.entities.move_sound_mut_for_test(id).unwrap() =
        MoveSoundState::from_raw_for_test(
            before["active_raw"].as_u64().unwrap() != 0,
            before["countdown"].as_i64().unwrap() as i32,
        );
    assert_eq!(actor_state(&sim, id), expected_state(before));
    assert_rng(&sim, before, "supplied seeded entry");
    (sim, id)
}

/// NPatch (NPExt bug-fix changelog item 19, issue #2956): a unit the
/// Magnetron lifts is not self-propelled — held locomotion plays no move
/// sounds. Stock started the victim's own move-sound tail.
fn npatch_a_magnetron_lifted_unit_plays_no_move_sounds_with(npatch: bool, fix: bool) {
    let corpus = native();
    let timeline = &corpus["timelines"][0];
    let rules = {
        let mut rules = fixture_rules(&corpus, &timeline["input"]);
        rules.set_npatch_for_test(npatch);
        rules.general.fix_original_bugs = fix;
        rules
    };
    let before = &timeline["steps"][0]["before"];
    let input = &timeline["input"];
    let (mut sim, id) = scene(input, before, &rules);
    sim.test_parts_mut().substrate
        .entities
        .get_mut(id)
        .unwrap()
        .lift_mut()
        .set_source_for_test(Some(99));
    let body_before = sim.test_parts_mut().substrate.entities.body_frame_counter(id).unwrap().get();
    // Force the changed arm: the visit reads the counter as advanced by the
    // (absent) Process step.
    sim.test_parts_mut().substrate
        .entities
        .body_frame_counter_mut_for_test(id)
        .unwrap()
        .set_for_test(body_before + 1);
    sim.test_parts_mut().session
        .set_binary_frame_for_test(timeline["steps"][0]["frame"].as_u64().unwrap() as u32);
    sim.test_parts_mut().sound_events.clear_for_test();
    { let __tp = sim.test_parts_owners_mut(); Simulation::tick_move_sound_after_process(
        &*__tp.interner,
        &*__tp.session,
        __tp.main_rng,
        __tp.substrate,
        __tp.sound_events,
        &*__tp.houses,
        id,
        body_before,
        &rules,
    ) };
    assert!(
        sim.test_parts().sound_events.iter().all(|event| {
            !matches!(
                event,
                SimSoundEvent::AnimationStarted { .. } | SimSoundEvent::AnimationStopped { .. }
            )
        }),
        "held locomotion plays no move sounds"
    );
}

#[test]
fn npatch_a_magnetron_lifted_unit_plays_no_move_sounds() {
    npatch_a_magnetron_lifted_unit_plays_no_move_sounds_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_a_magnetron_lifted_unit_plays_no_move_sounds() {
    npatch_a_magnetron_lifted_unit_plays_no_move_sounds_with(false, true);
}

fn native_effects(step: &Value, coordinates: bool) -> Vec<Value> {
    step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| match event["kind"].as_str().unwrap() {
            "hard_stop" | "release" | "decay_stop" => Some(json!([event["kind"]])),
            "playback" if coordinates => Some(json!(["playback", event["name"], event["xyz"]])),
            "playback" => Some(json!(["playback", event["name"]])),
            _ => None,
        })
        .collect()
}

fn effects(rules: &RuleSet, id: u64, events: &[SimSoundEvent], coordinates: bool) -> Vec<Value> {
    events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::AnimationStopped {
                anim_id,
                stop_sound_id,
                ..
            } if *anim_id == id => {
                assert!(stop_sound_id.is_none());
                Some(json!(["hard_stop"]))
            }
            SimSoundEvent::AnimationStarted {
                anim_id,
                sound_id,
                world,
            } if *anim_id == id => Some(if coordinates {
                json!([
                    "playback",
                    sound_id.name_in(rules),
                    [world.x, world.y, world.z]
                ])
            } else {
                json!(["playback", sound_id.name_in(rules)])
            }),
            SimSoundEvent::ObjectSoundReleased { owner } if *owner == id => {
                Some(json!(["release"]))
            }
            SimSoundEvent::ObjectSoundDetached { owner } if *owner == id => {
                Some(json!(["decay_stop"]))
            }
            _ => None,
        })
        .collect()
}

fn visit(sim: &mut Simulation, rules: &RuleSet, id: u64, step: &Value, context: &str) {
    assert_eq!(
        actor_state(sim, id),
        expected_state(&step["before"]),
        "{context}: entry"
    );
    assert_rng(sim, &step["before"], context);
    sim.test_parts_mut().session
        .set_binary_frame_for_test(step["frame"].as_u64().unwrap() as u32);
    sim.test_parts_mut().sound_events.clear_for_test();
    let body_before = sim.test_parts_mut().substrate.entities.body_frame_counter(id).unwrap().get();
    let object = rules.object("SQD").unwrap();
    let (_, draws) = crate::sim::rng::trace_draws(|| {
        let entities = sim.entities();
        let (entity, status) = entities.get_with_status(id).unwrap();
        let due = crate::sim::animation::foot_body_frame_due(
            entity,
            status,
            entities.body_facing(id).unwrap(),
            entities.attack_target_of(id).is_some(),
            crate::sim::movement::SpeedRules::new(rules, &sim.test_parts().interner, &sim.test_parts().houses),
            crate::sim::animation::FootBodyCadence {
                walk_rate: object.walk_rate,
                idle_rate: object.idle_rate,
            },
            object.hover_attack,
            object.deploy_to_land,
            0,
            None,
            sim.test_parts().session.binary_frame(),
        );
        crate::sim::animation::tick_foot_body_frame_counter(
            sim.test_parts_mut().substrate.entities.body_frame_counter_mut(id).unwrap(),
            due,
        );
        { let __tp = sim.test_parts_owners_mut(); Simulation::tick_move_sound_after_process(
            &*__tp.interner,
            &*__tp.session,
            __tp.main_rng,
            __tp.substrate,
            __tp.sound_events,
            &*__tp.houses,
            id,
            body_before,
            rules,
        ) };
    });
    assert_eq!(
        actor_state(sim, id),
        expected_state(&step["after"]),
        "{context}: tail"
    );
    assert_rng(sim, &step["after"], context);
    let native_draws: Vec<_> = step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "random_return")
        .map(|event| {
            assert_eq!(event["stream"], "main");
            event["raw"].clone()
        })
        .collect();
    assert_eq!(
        draws
            .iter()
            .map(|draw| draw["value"].clone())
            .collect::<Vec<_>>(),
        native_draws,
        "{context}: raw draw count/order"
    );
    let actual = effects(&rules, id, &sim.test_parts().sound_events, true);
    assert_eq!(
        actual.len(),
        sim.test_parts().sound_events.len(),
        "{context}: all sound effects represented"
    );
    assert_eq!(
        actual,
        native_effects(step, true),
        "{context}: ordered handle effects and location"
    );
}

#[test]
fn native_idle_timelines_keep_latch_countdown_and_main_draw_history() {
    let corpus = native();
    let rows = corpus["timelines"].as_array().unwrap();
    for row in rows {
        let rules = fixture_rules(&corpus, &row["input"]);
        let name = row["name"].as_str().unwrap();
        assert_binding(&rules, &row["binding"], name);
        let steps = row["steps"].as_array().unwrap();
        let (mut sim, id) = scene(&row["input"], &steps[0]["before"], &rules);
        for step in steps {
            visit(
                &mut sim,
                &rules,
                id,
                step,
                &format!("{name}: frame {}", step["frame"]),
            );
        }
    }
    assert_eq!(
        rows.iter()
            .map(|row| row["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "stock_idle_disabled",
            "stock_idle_accepted_boundary",
            "authored_idle_rate5_lapse",
            "ordered_two_sounds",
            "ordered_duplicate_sounds",
            "stock_idle_frame_zero",
        ],
        "all original timelines and the frame-zero addition consumed"
    );
}

#[test]
fn native_sound_tail_controls_preserve_signed_timer_and_counter_wrap() {
    let corpus = native();
    let mut excluded = Vec::new();
    let mut compared = 0;
    for row in corpus["controls"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        if matches!(
            name,
            "moving_without_counter_delta"
                | "fresh_moving_now_only"
                | "pair_marker_type692_false"
                | "pair_marker_type692_true"
        ) {
            // The first two supply callback responses rather than original
            // retained Ship state. The others supply an unrepresented reciprocal
            // link. Neither is silently replaced by an ordinary idle fixture.
            excluded.push(name);
            continue;
        }
        if let Some(answers) = row["input"]["moving_answers"].as_array() {
            assert!(answers.iter().all(|answer| answer == 0), "{name}");
        }
        let rules = fixture_rules(&corpus, &row["input"]);
        assert_binding(&rules, &row["binding"], name);
        let (mut sim, id) = scene(&row["input"], &row["before"], &rules);
        visit(&mut sim, &rules, id, row, name);
        compared += 1;
    }
    assert_eq!(compared, 14);
    assert_eq!(
        excluded,
        [
            "moving_without_counter_delta",
            "fresh_moving_now_only",
            "pair_marker_type692_false",
            "pair_marker_type692_true"
        ]
    );
}

#[test]
fn native_foot_load_reset_runs_through_snapshot_restore_then_the_next_visit() {
    let corpus = native();
    let rules = fixture_rules(&corpus, &json!({}));
    let rows = corpus["load"].as_array().unwrap();
    for row in rows {
        let name = row["name"].as_str().unwrap();
        let (mut sim, id) = scene(&json!({"seed":31}), &row["before"], &rules);
        sim.test_parts_mut().session
            .set_map_name_for_test("MOVE_SOUND_TEST.MAP".to_owned());
        let bytes = GameSnapshot::save_validated(&sim, 17, 18, name, 0);
        let mut loaded = GameSnapshot::load_validated(&bytes, 17, 18, "MOVE_SOUND_TEST.MAP")
            .unwrap()
            .sim;
        assert_eq!(
            actor_state(&loaded, id),
            expected_state(&row["before"]),
            "{name}: raw snapshot fields reach the restore owner"
        );
        { let __tp = loaded.test_parts_mut(); retain_process_state_for_load(
            __tp.substrate.raw_cell_occupation,
            __tp.session,
            __tp.main_rng,
            __tp.mapgen_rng,
            __tp.map.resolved_terrain,
            __tp.map.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&sim),
        ) };
        loaded.restore_after_snapshot_load().unwrap();
        loaded.resolve_type_handles(&rules);
        assert_eq!(
            actor_state(&loaded, id),
            expected_state(&row["after"]),
            "{name}: FootLoad resets"
        );
        assert!(
            loaded.test_parts().sound_events.is_empty(),
            "load does not synthesize MoveSound playback"
        );
        // Native Scenario reload reseeds separately. This bounded raw-object
        // load fixture does not execute that operation; restore the explicitly
        // supplied Scenario boundary before comparing its next Foot visit.
        *loaded.test_parts_mut().scenario_rng = SimRng::from_native_state_hex_for_test(
            row["next_visit"]["before"]["rng"]["scenario"]
                .as_str()
                .unwrap(),
        );
        visit(&mut loaded, &rules, id, &row["next_visit"], name);
    }
    assert_eq!(rows.len(), 2);
}

#[test]
fn ordinary_uninit_then_physical_destruction_detaches_without_a_foot_hard_stop() {
    let corpus = native();
    let rules = fixture_rules(&corpus, &json!({}));
    let handles = corpus["handles"].as_array().unwrap();
    let original_limbo = handles
        .iter()
        .find(|row| row["name"] == "stock_playing_foot_limbo_tail")
        .unwrap();
    let original_destructor = handles
        .iter()
        .find(|row| row["name"] == "stock_playing_foot_destructor_tail")
        .unwrap();
    for active in [false, true] {
        let (mut sim, id) = scene(&json!({"seed":31}), &original_limbo["before"], &rules);
        *sim.test_parts_mut().substrate.entities.move_sound_mut(id).unwrap() =
            MoveSoundState::from_raw_for_test(active, 3);
        sim.uninit_with_rules(id, &rules);
        assert_eq!(
            effects(&rules, id, &sim.test_parts().sound_events, true),
            native_effects(original_limbo, true)
        );
        assert!(sim.test_parts_mut().substrate.pending_delete.contains_object(&id));
        let mut expected = native_effects(original_limbo, true);
        expected.extend(native_effects(original_destructor, true));
        sim.process_pending_delete_with(
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
            1,
            false,
        );
        assert_eq!(
            effects(&rules, id, &sim.test_parts().sound_events, true),
            expected,
            "latch {active}: original Limbo then physical Foot release; Object+3C/+50 are different handles"
        );
        assert!(sim.test_parts().substrate.entities.get(id).is_none());
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_idle_squid_production_frames_match_native_counter_and_sound_cadence() {
    let Some((retail_dir, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let corpus = native();
    for name in ["stock_idle_disabled", "stock_idle_frame_zero"] {
        let row = corpus["timelines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap();
        assert_retail_idle_timeline(&retail_dir, row);
    }
}

/// Foot4DAA01 precedes idle Scatter4DAE59, whose Infantry receiver51D478
/// can synchronously produce a Walk head. The next Foot visit hears it; the
/// same turn's Movement_Actions, after FootAI, already walks.
#[test]
fn retail_yuri_idle_scatter_does_not_start_move_sound_until_the_next_foot_visit() {
    use std::cell::{Cell, RefCell};
    #[derive(Default)]
    struct LoopPhase {
        delivered: Cell<usize>,
        visits: RefCell<Vec<(u64, u32, crate::sim::anim_class::AnimWorldCoord, bool)>>,
    }
    impl super::SoundBoundary for LoopPhase {
        fn consume(&mut self, _: super::ClientWorld<'_>, _: &RuleSet, events: &[SimSoundEvent]) {
            self.delivered.set(events.len());
        }
        fn delivered(&self) -> usize {
            self.delivered.get()
        }
        fn update_looping_sound(
            &mut self,
            sim: super::ClientWorld<'_>,
            owner: u64,
            world: crate::sim::anim_class::AnimWorldCoord,
        ) {
            self.visits.borrow_mut().push((
                owner,
                sim.session().binary_frame(),
                world,
                sim.entities()
                    .get(owner)
                    .unwrap()
                    .navigation
                    .nav_com()
                    .is_some(),
            ));
        }
    }
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("Hills.mmx")
    else {
        return;
    };
    let rules = retail.rules;
    let kind = rules.object("YURIPR").unwrap();
    assert_eq!((kind.walk_rate, kind.idle_rate), (1, 0));
    assert_eq!(kind.move_sound.len(), 1);
    assert!(kind.move_sound[0].eq_ignore_ascii_case("YuriPrimeMoveLoop"));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    let owner = sim.test_parts_mut().interner.get("Americans").unwrap();
    sim.test_parts_mut().session.set_current_house_for_test(Some(owner));
    let actor = sim
        .spawn_object("YURIPR", "Americans", 10, 10, 0, &rules)
        .unwrap();
    // Supplied authored cliff, as in the original joined Foot/Scatter/Walk
    // comparison; movement, NavCom, head and sound state are not supplied.
    sim.test_parts_mut().map
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(11, 11)
        .unwrap()
        .level = 4;
    sim.test_parts_mut().session.set_binary_frame_for_test(63);
    let main = sim.test_parts().main_rng.native_state_hex();
    let scenario = sim.test_parts().scenario_rng.native_state_hex();
    let before = Simulation::movement_sound_world(sim.test_parts().substrate.entities.get(actor).unwrap());
    let mut phase = LoopPhase::default();
    let output = sim
        .advance_app_frame(
            &[],
            &rules,
            33,
            TickLane::Ordinary,
            &mut super::FrameEffects::for_sound(&mut phase),
        )
        .unwrap();
    let entity = sim.test_parts().substrate.entities.get(actor).unwrap();
    assert!(
        entity.navigation.nav_com().is_some(),
        "idle Scatter admitted"
    );
    assert!(
        crate::sim::movement::motion_query::is_moving_now(
            entity,
            sim.test_parts().substrate.entities.body_facing(actor).unwrap(),
            crate::sim::movement::SpeedRules::new(&rules, &sim.test_parts().interner, &sim.test_parts().houses),
            63,
        ),
        "the real synchronous Walk Process produced motion"
    );
    assert_ne!(sim.test_parts().scenario_rng.native_state_hex(), scenario);
    assert_eq!(
        entity.mission_leaf.as_infantry().map(|leaf| leaf.doing()),
        Some(crate::sim::movement::infantry_action::DO_WALK),
        "the Scatter came before the same turn's Movement_Actions"
    );
    assert!(
        !sim.test_parts().substrate
            .entities
            .move_sound(actor)
            .unwrap()
            .is_active()
    );
    assert_eq!(sim.test_parts().main_rng.native_state_hex(), main);
    assert_eq!(
        phase.visits.borrow().as_slice(),
        [(actor, 63, before, false)],
        "750D40 runs before Scatter creates NavCom, not at the final frame position"
    );
    assert!(!output.sound_events.iter().any(|event| matches!(event,
        SimSoundEvent::AnimationStarted { anim_id, .. } if *anim_id == actor)));
    phase.delivered.set(0);
    let output = sim
        .advance_app_frame(
            &[],
            &rules,
            33,
            TickLane::Ordinary,
            &mut super::FrameEffects::for_sound(&mut phase),
        )
        .unwrap();
    assert!(
        sim.test_parts().substrate
            .entities
            .move_sound(actor)
            .unwrap()
            .is_active()
    );
    assert_ne!(sim.test_parts().main_rng.native_state_hex(), main);
    assert_eq!(phase.visits.borrow().len(), 2);
    assert!(output.sound_events.iter().any(|event| matches!(event,
        SimSoundEvent::AnimationStarted { anim_id, sound_id, .. }
            if *anim_id == actor && sound_id.name_in(&rules).eq_ignore_ascii_case("YuriPrimeMoveLoop"))));
}

fn assert_retail_idle_timeline(retail_dir: &std::path::Path, row: &Value) {
    let name = row["name"].as_str().unwrap();
    let steps = row["steps"].as_array().unwrap();
    let mut scene = crate::headless_scenario::load(retail_dir, "Hills.mmx", 31)
        .expect("production retail Hills/Battle load");
    assert_binding(
        &scene.runtime.resources.rules,
        &row["binding"],
        "paid Hills/Battle",
    );
    let runtime = &mut scene.runtime;
    let owner = runtime.simulation.test_parts().session.current_house().unwrap();
    let owner_name = runtime.simulation.resolve(owner).to_owned();
    let water: Vec<_> = runtime
        .simulation
        .test_parts().map
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cells()
        .iter()
        .filter(|cell| cell.land_type == 2)
        .map(|cell| (cell.rx, cell.ry))
        .collect();
    let id = water
        .into_iter()
        .find_map(|(rx, ry)| {
            runtime.simulation.spawn_object_with_overlay_registry(
                "SQD",
                &owner_name,
                rx,
                ry,
                0,
                &runtime.resources.rules,
                runtime.resources.rules.overlay_registry(),
            )
        })
        .expect("ordinary SQD placement on physical retail water");
    let sim = &mut runtime.simulation;
    let actor = sim.test_parts().substrate.entities.get(id).unwrap();
    assert_eq!(actor_state(sim, id), expected_state(&steps[0]["before"]));
    assert!(actor.navigation.nav_com().is_none());
    let position = actor.position;
    // The oracle starts from an already-live actor after setup. Align only
    // its declared frame/Main boundary; leave production movement and frame
    // dispatch intact. This is not a whole-map startup RNG comparison.
    sim.test_parts_mut().session
        .set_binary_frame_for_test(steps[0]["frame"].as_u64().unwrap() as u32);
    *sim.test_parts_mut().main_rng =
        SimRng::from_native_state_hex_for_test(steps[0]["before"]["rng"]["main"].as_str().unwrap());
    for step in steps {
        let native_frame = step["frame"].as_u64().unwrap() as u32;
        assert_eq!(
            runtime.simulation.test_parts().session.binary_frame(),
            native_frame,
            "{name}: original entry frame"
        );
        let output = runtime
            .advance_frame(
                &[],
                crate::headless_scenario::SIM_TICK_MS,
                TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("paid ordinary production frame");
        assert!(output.tick.frame_committed);
        let sim = &runtime.simulation;
        // SimRuntime's ordinary frame commits binary_frame after object AI.
        // Native slice frame 0 therefore supplies completed boundary 1; the
        // event/state assertions below compare the same pre-commit visit.
        assert_eq!(
            sim.test_parts().session.binary_frame(),
            native_frame.wrapping_add(1),
            "{name}: completed boundary after original frame {native_frame}"
        );
        assert_eq!(
            actor_state(sim, id),
            expected_state(&step["after"]),
            "{name}: paid original frame {native_frame}"
        );
        assert_eq!(
            effects(&runtime.resources.rules, id, &output.sound_events, false),
            native_effects(step, false),
            "{name}: paid original frame {native_frame}: captured-before-Process counter reaches sound owner"
        );
        assert_eq!(
            sim.test_parts().main_rng.native_state_hex(),
            step["after"]["rng"]["main"].as_str().unwrap()
        );
        let actor = sim.test_parts().substrate.entities.get(id).unwrap();
        assert_eq!(actor.position.rx(), position.rx());
        assert_eq!(actor.position.ry(), position.ry());
        assert_eq!(actor.position.sub_x(), position.sub_x());
        assert_eq!(actor.position.sub_y(), position.sub_y());
        assert!(actor.navigation.nav_com().is_none());
    }
}
