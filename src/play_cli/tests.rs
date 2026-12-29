//! Regression tests for the JSON Lines control module.
//!
//! The session under test runs on an empty simulation: the protocol and the
//! order gate are what these cover, and neither needs retail files.

use std::io::Cursor;

use crate::sim::runtime::SimRuntime;
use crate::sim::world::Simulation;

use super::command::{Order, Request};
use super::observe::Event;
use super::protocol::{self, Outcome};
use super::session::{ComputeMode, DEFAULT_SPATIAL_TILE_SIDE, Session};

/// A session over an empty match with one local house.
fn session() -> Session {
    let mut sim = Simulation::new();
    let house = sim.interner_mut_for_test().intern("Player");
    Session::from_runtime(SimRuntime::from_simulation(sim), house, None)
}

/// The events the protocol writes for `input`, read back as JSON objects.
fn events(input: &str) -> (Vec<serde_json::Value>, Outcome) {
    let mut session = session();
    let mut output: Vec<u8> = Vec::new();
    let outcome = protocol::run(&mut session, Cursor::new(input.as_bytes()), &mut output)
        .expect("the protocol loop runs");
    let text = String::from_utf8(output).expect("the protocol writes UTF-8");
    let events = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("every line is a JSON object"))
        .collect();
    (events, outcome)
}

#[test]
fn every_request_line_answers_one_event() {
    let (events, outcome) = events("{\"cmd\":\"state\"}\n{\"cmd\":\"quit\"}\n");
    assert_eq!(events.len(), 2, "one event per request line");
    assert_eq!(events[0]["event"], "state");
    assert_eq!(events[1]["event"], "finished");
    assert_eq!(events[1]["reason"], "quit");
    assert_eq!(outcome, Outcome::Finished);
}

#[test]
fn poisoned_session_refuses_advance_and_views_until_quit() {
    let mut session = session();
    session.poison_for_test();
    for request in [Request::State, Request::Tick { ticks: 1 }] {
        match session.handle(request) {
            Event::Error { fatal, message } => {
                assert!(fatal);
                assert!(message.contains("poisoned"), "unexpected message: {message}");
            }
            other => panic!("poisoned session answered {other:?}"),
        }
    }
    assert_eq!(session.sim().session().tick(), 0,
        "poisoned Tick advanced the native clock");
    assert!(matches!(
        session.handle(Request::Quit),
        Event::Finished { reason: super::observe::FinishReason::Quit, .. }
    ));
}

#[test]
fn request_limit_counts_the_newline() {
    let quit = r#"{"cmd":"quit"}"#;
    let padding = " ".repeat(protocol::MAX_LINE_BYTES - quit.len() - 1);
    let (accepted, outcome) = events(&format!("{quit}{padding}\n"));
    assert_eq!(outcome, Outcome::Finished);
    assert_eq!(accepted[0]["reason"], "quit");

    let (refused, outcome) = events(&format!("{quit}{padding} \n{quit}\n"));
    assert!(matches!(outcome, Outcome::Failed(_)));
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0]["fatal"], true);
}

#[test]
fn a_blank_line_is_not_a_request() {
    let (events, _) = events("\n   \n{\"cmd\":\"quit\"}\n");
    assert_eq!(events.len(), 1, "blank lines carry no request");
    assert_eq!(events[0]["event"], "finished");
}

#[test]
fn a_malformed_line_answers_an_error_and_the_match_goes_on() {
    let (events, outcome) = events("{\"cmd\":\"nope\"\n{\"cmd\":\"quit\"}\n");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "error");
    assert_eq!(events[0]["fatal"], false, "a bad request is not fatal");
    assert_eq!(events[1]["event"], "finished");
    assert_eq!(outcome, Outcome::Finished);
}

#[test]
fn the_end_of_the_input_finishes_the_match() {
    let (events, outcome) = events("");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "finished");
    assert_eq!(events[0]["reason"], "eof");
    assert_eq!(outcome, Outcome::Finished);
}

#[test]
fn a_quit_ends_the_loop_before_the_next_request() {
    let (events, _) = events("{\"cmd\":\"quit\"}\n{\"cmd\":\"state\"}\n");
    assert_eq!(events.len(), 1, "the loop stops at the finished match");
    assert_eq!(events[0]["event"], "finished");
}

#[test]
fn an_order_for_an_unknown_object_is_refused() {
    let mut session = session();
    let event = session.handle(Request::Order {
        order: Order::Move {
            unit: 4242,
            x: 0,
            y: 0,
        },
    });
    match event {
        Event::Error { message, fatal } => {
            assert!(!fatal);
            assert!(
                message.contains("4242"),
                "the refusal names the object: {message}"
            );
        }
        other => panic!("a move for an absent unit must not be queued: {other:?}"),
    }
}

#[test]
fn a_rally_order_needs_a_producer() {
    let mut session = session();
    let event = session.handle(Request::Order {
        order: Order::Rally {
            x: 0,
            y: 0,
            producers: Vec::new(),
        },
    });
    match event {
        Event::Error { message, .. } => {
            assert!(
                message.contains("producer"),
                "the refusal explains why: {message}"
            );
        }
        other => panic!("a rally order without a producer must not be queued: {other:?}"),
    }
}

#[test]
fn a_step_beyond_the_limit_is_refused() {
    let mut session = session();
    let event = session.handle(Request::Tick { ticks: 0 });
    match event {
        Event::Error { message, .. } => {
            assert!(
                message.contains("ticks"),
                "the refusal explains why: {message}"
            );
        }
        other => panic!("a step of no ticks must not be taken: {other:?}"),
    }
}

#[test]
fn place_mobile_rejects_building_and_defense_categories() {
    use crate::sim::production::ProductionCategory;

    let mut session = session();
    for category in [ProductionCategory::Building, ProductionCategory::Defense] {
        let event = session.handle(Request::Order {
            order: Order::PlaceMobile { category },
        });
        match event {
            Event::Error { message, fatal } => {
                assert!(!fatal);
                assert!(
                    message.contains("place_mobile"),
                    "the refusal explains place_mobile category limits: {message}"
                );
            }
            other => panic!("place_mobile must reject {category:?}: {other:?}"),
        }
    }
}

#[test]
fn attack_rejects_limbo_and_shrouded_targets() {
    use crate::sim::game_entity::GameEntity;

    let mut sim = Simulation::new();
    let player = sim.interner_mut_for_test().intern("Player");
    let enemy = sim.interner_mut_for_test().intern("Enemy");
    let tank_type = sim.interner_mut_for_test().intern("MTNK");

    let mut actor = GameEntity::test_default(1, "MTNK", "Player", 4, 4);
    actor.set_owner_for_test(player);
    actor.set_type_ref_for_test(tank_type);
    sim.entities_mut_for_test().insert(actor);
    let actor_status = sim.entities_mut_for_test().status_mut_for_test(1).unwrap();
    actor_status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    actor_status
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);

    let mut limbo_target = GameEntity::test_default(2, "MTNK", "Enemy", 5, 5);
    limbo_target.set_owner_for_test(enemy);
    limbo_target.set_type_ref_for_test(tank_type);
    sim.entities_mut_for_test().insert(limbo_target);
    sim.entities_mut_for_test()
        .status_mut_for_test(2)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);

    let mut shrouded_target = GameEntity::test_default(3, "MTNK", "Enemy", 6, 6);
    shrouded_target.set_owner_for_test(enemy);
    shrouded_target.set_type_ref_for_test(tank_type);
    sim.entities_mut_for_test().insert(shrouded_target);
    sim.entities_mut_for_test()
        .status_mut_for_test(3)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);

    let mut session = Session::from_runtime(SimRuntime::from_simulation(sim), player, None);
    for target in [2, 3] {
        let event = session.handle(Request::Order {
            order: Order::Attack { unit: 1, target },
        });
        match event {
            Event::Error { message, fatal } => {
                assert!(!fatal);
                assert!(
                    message.contains(&target.to_string()),
                    "refusal names non-visible/limbo target {target}: {message}"
                );
            }
            other => panic!("attack must refuse target {target}: {other:?}"),
        }
    }
}

/// The CLI reports the hash its observation computes; a session leaves the
/// launch's per-frame hash off, which only replay logs and sync checks read.
#[test]
fn a_session_does_not_hash_every_frame() {
    let mut sim = Simulation::new();
    let house = sim.interner_mut_for_test().intern("Player");
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    assert!(sim.next_frame_hashes_state(), "a launch hashes every frame");
    let session = Session::from_runtime(SimRuntime::from_simulation(sim), house, None);
    assert!(!session.sim().next_frame_hashes_state());
}

/// A retail spectated skirmish reports the same observations, state hash
/// included, as one that also hashes every frame, and its frames still do
/// not hash after the match has run.
#[test]
fn skipping_frame_hashes_leaves_the_observations_unchanged() {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};

    let Some((retail_dir, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let start = || {
        Session::start(super::session::SessionOptions {
            retail_dir: retail_dir.clone(),
            map: "XMP03T4.MAP".into(),
            seed: 0x5eed,
            opponents: vec![
                (LaunchCountry::Russia, AiDifficulty::Hard),
                (LaunchCountry::America, AiDifficulty::Hard),
            ],
            max_ticks: None,
            spectate: true,
            bots: Vec::new(),
            expanded_roster: None,
            spatial_mode: ComputeMode::Ordinary,
            spatial_tile: DEFAULT_SPATIAL_TILE_SIDE,
        })
        .expect("the retail skirmish starts")
        .0
    };
    let mut quiet = start();
    let mut hashing = start();
    hashing
        .sim_mut_for_test()
        .hash_state_every(std::num::NonZeroU64::MIN);
    for _ in 0..3 {
        let request = || Request::Tick { ticks: 100 };
        let (left, right) = (quiet.handle(request()), hashing.handle(request()));
        assert!(matches!(left, Event::State { .. }), "{left:?}");
        assert_eq!(
            serde_json::to_value(&left).unwrap(),
            serde_json::to_value(&right).unwrap()
        );
    }
    assert!(hashing.sim().next_frame_hashes_state());
    assert!(!quiet.sim().next_frame_hashes_state());
}

#[test]
fn spatial_order_ids_preserve_full_width_and_legacy_numbers() {
    for value in ["18446744073709551615", "\"18446744073709551615\""] {
        let request = serde_json::from_str::<Request>(&format!(
            r#"{{"cmd":"order","order":{{"action":"deploy","unit":{value}}}}}"#
        )).unwrap();
        assert!(matches!(request, Request::Order { order: Order::Deploy { unit: u64::MAX } }));
    }
    for value in ["\"18446744073709551616\"", "\"01\"", "\"-1\""] {
        assert!(serde_json::from_str::<Request>(&format!(
            r#"{{"cmd":"order","order":{{"action":"deploy","unit":{value}}}}}"#
        )).is_err());
    }
}

#[test]
fn spatial_view_rect_checks_bounds_without_wraparound() {
    use super::view::ViewRect;
    assert!(ViewRect { x: 448, y: 448, width: 64, height: 64 }.valid(512, 512));
    assert!(!ViewRect { x: 449, y: 448, width: 64, height: 64 }.valid(512, 512));
    assert!(!ViewRect { x: 0, y: 0, width: 65, height: 64 }.valid(512, 512));
    assert!(!ViewRect { x: 65535, y: 0, width: 1, height: 1 }.valid(65535, 512));
    assert!(!ViewRect { x: 0, y: 0, width: 0, height: 1 }.valid(512, 512));
}

#[test]
fn spatial_view_rect_rejection_distinguishes_bounds_from_area_limit() {
    use super::view::ViewRect;
    // The 2026-12-25 first-view rect was legal on the 490x490 Arctic map but
    // was sent to a 160x160 match.map host. Its 64x64 area is exactly the limit.
    let mismatch = ViewRect { x: 264, y: 131, width: 64, height: 64 };
    assert!(mismatch.valid(490, 490));
    let message = mismatch.rejection(160, 160).expect("outside the 160x160 map");
    assert!(message.contains("outside native map 160x160"), "{message}");
    assert!(!message.contains("maximum 4096 cells"), "{message}");
    let too_large = ViewRect { x: 0, y: 0, width: 65, height: 64 };
    assert!(too_large.rejection(512, 512).unwrap().contains("maximum 4096 cells"));
    assert!(ViewRect { x: 0, y: 0, width: 0, height: 1 }
        .rejection(512, 512).unwrap().contains("zero width or height"));
}

#[test]
fn spatial_view_without_terrain_fails_without_advancing() {
    let mut session = session();
    let tick = session.sim().session().tick();
    let result = session.handle(Request::View { rect: super::view::ViewRect {
        x: 0, y: 0, width: 1, height: 1,
    }});
    assert!(matches!(result, Event::Error { fatal: false, .. }));
    assert_eq!(session.sim().session().tick(), tick);
}

#[test]
fn traced_deploy_for_unknown_actor_is_not_admitted() {
    let (events, _) = events(
        "{\"cmd\":\"traced_deploy\",\"unit\":\"18446744073709551615\"}\n{\"cmd\":\"quit\"}\n"
    );
    assert_eq!(events[0]["event"], "error");
    assert_eq!(events[0]["fatal"], false);
    assert!(events[0].get("native_ticket").is_none());
}

/// Requires real retail assets; an ordinary and traced order must execute the
/// same native simulation, not merely produce matching diagnostics.
#[test]
#[ignore = "requires retail assets and a deployable starting MCV"]
fn traced_native_deploy_preserves_frame_hash_and_links_real_conversion() {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
    let (retail_dir, _) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("retail assets are required for this explicit native probe");
    // Default reproduces the original failed fixture. Overrides permit the
    // previously successful real host map and its actual admission tick.
    let map = std::env::var("VERA20K_F1D_TEST_MAP").unwrap_or_else(|_| "XMP03T4.MAP".into());
    let warmup: u32 = std::env::var("VERA20K_F1D_TEST_WARMUP_TICKS")
        .unwrap_or_else(|_| "0".into()).parse().expect("valid warmup tick count");
    assert!(warmup <= 4096, "bounded native test warmup");
    eprintln!("f1d_fixture map={map:?} seed=24301 warmup={warmup} opponents=1 difficulty=Hard");
    let start = || Session::start(super::session::SessionOptions {
        retail_dir: retail_dir.clone(), map: map.clone(), seed: 24301,
        opponents: vec![(LaunchCountry::Russia, AiDifficulty::Hard)],
        max_ticks: None, spectate: false, bots: Vec::new(),
        expanded_roster: None, spatial_mode: ComputeMode::Ordinary,
        spatial_tile: DEFAULT_SPATIAL_TILE_SIDE,
    }).expect("retail skirmish starts").0;
    let mut plain = start();
    let mut traced = start();
    for _ in 0..warmup {
        let (Event::State { observation: a }, Event::State { observation: b }) =
            (plain.handle(Request::Tick { ticks: 1 }), traced.handle(Request::Tick { ticks: 1 }))
        else { panic!("match ended during fixture warmup"); };
        assert_eq!(a.tick, b.tick);
        assert_eq!(a.state_hash, b.state_hash, "warmup hash diverged at {}", a.tick);
    }
    let Event::State { observation } = plain.handle(Request::State) else {
        panic!("initial state absent");
    };
    let actor = observation.units.iter().find(|u|
        matches!(u.type_name.as_str(), "AMCV" | "SMCV" | "PCV"))
        .expect("starting owned MCV").id;
    let Event::State { observation: initial_traced } = traced.handle(Request::State) else {
        panic!("initial traced state absent");
    };
    assert_eq!(observation.tick, initial_traced.tick);
    assert_eq!(observation.state_hash, initial_traced.state_hash);
    let owned_summary = |ob: &super::observe::Observation| {
        ob.units.iter().filter(|u| u.id == actor ||
            u.category == crate::map::entities::EntityCategory::Structure)
            .map(|u| (u.id, u.type_name.clone(), u.x, u.y, u.health))
            .collect::<Vec<_>>()
    };
    eprintln!("f1d_before tick={} actor={actor} owned_mcv_and_structures={:?} mission={:?}",
        observation.tick, owned_summary(&observation), traced.sim().entities().mission(actor));
    let admission = plain.handle(Request::Order { order: Order::Deploy { unit: actor } });
    assert!(matches!(admission, Event::Queued { .. }), "{admission:?}");
    let admission = traced.handle(Request::TracedDeploy { unit: actor });
    assert!(matches!(admission, Event::TracedQueued { .. }), "{admission:?}");
    eprintln!("f1d_admission {admission:?}");
    let mut saw_conversion = false;
    let mut last_transition = None;
    let mut transition_logs = 0;
    let mut compared = 0;
    for step in 1..=600 {
        let a = plain.handle(Request::Tick { ticks: 1 });
        let b = traced.handle(Request::Tick { ticks: 1 });
        let (Event::State { observation: a }, Event::State { observation: b }) = (a, b) else {
            panic!("match ended before probe completed");
        };
        assert_eq!(a.tick, b.tick);
        assert_eq!(a.state_hash, b.state_hash, "trace changed native state at tick {}", a.tick);
        compared += 1;
        let mission = traced.sim().entities().mission(actor);
        let pending = traced.trace_pending_for_test(1);
        let objects = owned_summary(&b);
        let transition = (mission.map(|m| (
            m.current().raw(), m.queued().raw(), m.handler_state(),
            m.current_deploy_trace_ticket(), m.pending_deploy_trace_ticket()
        )), pending, b.units.iter().any(|u| u.id == actor),
            b.units.iter().filter(|u| u.category == crate::map::entities::EntityCategory::Structure)
                .map(|u| u.id).collect::<Vec<_>>());
        let changed = last_transition.as_ref() != Some(&transition);
        let checkpoint = matches!(step, 1 | 2 | 3 | 4 | 8 | 16 | 32 | 64 | 128 | 256 | 512 | 600);
        if checkpoint || (changed && transition_logs < 64) {
            eprintln!("f1d_checkpoint step={step} tick={} pending={pending:?} mission={mission:?} owned_mcv_and_structures={objects:?} results={:?} hash={}",
                b.tick, b.trace_results, b.state_hash);
            if changed { transition_logs += 1; }
        }
        last_transition = Some(transition);
        assert!(a.trace_results.is_empty(), "ordinary Deploy must not emit traced results");
        assert!(b.trace_results.len() <= 1, "a single ticket must not commit twice");
        if !saw_conversion {
            if let Some(result) = b.trace_results.iter().find(|r| r.native_ticket == "n1") {
                assert_eq!(result.actor_id, actor.to_string());
                assert_ne!(result.result_actor_id, result.actor_id);
                assert_eq!(result.commit_tick, b.tick.to_string());
                assert!(!b.units.iter().any(|u| u.id == actor));
                assert!(b.units.iter().any(|u| u.id.to_string() == result.result_actor_id
                    && u.category == crate::map::entities::EntityCategory::Structure));
                assert!(pending.is_none(), "committed ticket must leave pending correlation");
                eprintln!("f1d_conversion_covered tick={} result={result:?}", b.tick);
                saw_conversion = true;
            }
        }
        if saw_conversion {
            assert_eq!(b.trace_results.len(), 1, "committed result must remain in bounded history");
            assert!(pending.is_none());
        }
        // Keep comparing all 600 frames, including those after conversion.
    }
    eprintln!("f1d_summary hash_equal_frames={compared} traced_conversion={saw_conversion}");
    assert_eq!(compared, 600);
    assert!(saw_conversion, "NOT_COVERED: no directly witnessed traced Unload/pending conversion; see f1d_* checkpoints and native events");
}

/// A real stock-house production slice, without a local GUI simulation.
#[test]
#[ignore = "requires retail assets and a deployable Allied starting MCV"]
fn spatial_native_sidebar_powerplant_production_reaches_ready() {
    let _ = native_powerplant_ready_fixture();
}

fn native_powerplant_ready_fixture() -> (Session, super::observe::Observation) {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
    use crate::sim::production::{BuildQueueState, ProductionCategory};
    let (retail_dir, _) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("retail assets required for explicit production probe");
    let map = std::env::var("VERA20K_F1D_TEST_MAP").unwrap_or_else(|_| "XMP03T4.MAP".into());
    let mut session = Session::start(super::session::SessionOptions {
        retail_dir, map, seed: 24301,
        opponents: vec![(LaunchCountry::Russia, AiDifficulty::Hard)],
        max_ticks: None, spectate: false, bots: Vec::new(),
        expanded_roster: None, spatial_mode: ComputeMode::Ordinary,
        spatial_tile: DEFAULT_SPATIAL_TILE_SIDE,
    }).expect("retail skirmish starts").0;
    let state = |session: &mut Session, request| {
        let Event::State { observation } = session.handle(request) else {
            panic!("expected committed running native state");
        };
        observation
    };
    let start = state(&mut session, Request::State);
    let actor = start.units.iter().find(|u| u.type_name == "AMCV")
        .expect("Allied starting MCV").id;
    let admission = session.handle(Request::Order { order: Order::Deploy { unit: actor } });
    assert!(matches!(admission, Event::Queued { .. }), "{admission:?}");
    let mut deployed = false;
    for _ in 0..120 {
        let ob = state(&mut session, Request::Tick { ticks: 1 });
        if !ob.units.iter().any(|u| u.id == actor)
            && ob.units.iter().any(|u| u.type_name == "GACNST")
        { deployed = true; break; }
    }
    assert!(deployed, "NOT_COVERED: initial MCV did not deploy");
    let Event::BuildOptions { options } = session.handle(Request::BuildOptions) else {
        panic!("expected authoritative build options");
    };
    let power = options.iter().find(|o| o.type_name == "GAPOWR"
        && o.category == ProductionCategory::Building).expect("server offers Allied power plant");
    let before = state(&mut session, Request::State);
    eprintln!("f1e_before tick={} credits={} cost={}", before.tick, before.house.credits, power.cost);
    let receipt = session.handle(Request::Order { order: Order::Build { type_name: "GAPOWR".into() } });
    assert!(matches!(receipt, Event::Queued { .. }), "{receipt:?}");
    let mut progressed = false;
    for _ in 0..2400 {
        let ob = state(&mut session, Request::Tick { ticks: 1 });
        if let Some(factory) = ob.factories.iter().find(|f|
            f.category == ProductionCategory::Building && f.type_name == "GAPOWR")
        {
            if factory.progress > 0 && factory.progress < 54 { progressed = true; }
            if factory.state == BuildQueueState::Done {
                assert!(progressed, "NOT_COVERED: no intermediate factory progress");
                assert!(ob.house.spent_credits > before.house.spent_credits);
                assert!(!ob.units.iter().any(|u| u.type_name == "GAPOWR"),
                    "ready held product must not appear as placed actor");
                eprintln!("f1e_native_ready tick={} progress={} credits={} spent={}",
                    ob.tick, factory.progress, ob.house.credits, ob.house.spent_credits);
                return (session, ob);
            }
        }
    }
    panic!("NOT_COVERED: native power plant did not reach ready within 2400 ticks");
}

/// Native placement positive coverage. No desktop input or client-side
/// placement prediction is manufactured by this test.
#[test]
#[ignore = "requires retail assets and a deployable Allied starting MCV"]
fn spatial_native_ready_powerplant_query_and_place_same_product() {
    native_ready_powerplant_query_and_place(false);
}

#[test]
#[ignore = "requires retail assets and a deployable Allied starting MCV"]
fn spatial_native_guarded_powerplant_query_and_place_same_product() {
    native_ready_powerplant_query_and_place(true);
}

fn native_ready_powerplant_query_and_place(guarded: bool) {
    use crate::sim::production::{BuildQueueState, ProductionCategory};
    use super::view::ViewRect;
    let (mut session, ready) = native_powerplant_ready_fixture();
    let held = ready.factories.iter()
        .find(|f| f.category == ProductionCategory::Building && f.type_name == "GAPOWR"
            && f.state == BuildQueueState::Done)
        .and_then(|f| f.ready_product_id.as_deref())
        .expect("actual ready held product identity").parse::<u64>().unwrap();
    let yard = ready.units.iter().find(|u| u.type_name == "GACNST").expect("placed yard");
    assert!(!ready.units.iter().any(|u| u.id == held));
    let mut site = None;
    let mut queries = 0;
    // Read-only native queries, bounded 25 x 25 around the actual yard.
    'search: for radius in 1i32..=12 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) != radius { continue; }
                let (x, y) = (i32::from(yard.x)+dx, i32::from(yard.y)+dy);
                if x < 0 || y < 0 || x >= i32::from(ready.map_width)
                    || y >= i32::from(ready.map_height) || (x, y) == (0, 0) { continue; }
                let (x, y) = (x as u16, y as u16);
                queries += 1;
                if matches!(session.handle(Request::Placement { type_name: "GAPOWR".into(), x, y }),
                    Event::Placement { valid: true, in_build_area: true, foundation_visible: true, .. })
                {
                    site = Some((x,y)); break 'search;
                }
            }
        }
    }
    let (x,y) = site.expect("NOT_COVERED: no valid native placement origin near yard");
    assert!(matches!(session.handle(Request::Placement {
        type_name: "GAPOWR".into(), x: u16::MAX, y: u16::MAX,
    }), Event::Error { fatal: false, .. }));
    let held_text = held.to_string();
    let Event::State { observation: queried } = session.handle(Request::State) else {
        panic!("query must leave match running");
    };
    assert_eq!(queried.tick, ready.tick);
    assert_eq!(queried.state_hash, ready.state_hash, "placement query changed native state");
    assert_eq!(queried.house.credits, ready.house.credits);
    assert_eq!(queried.factories.iter().find(|f| f.category == ProductionCategory::Building)
        .and_then(|f| f.ready_product_id.as_deref()), Some(held_text.as_str()));
    let rect = ViewRect { x, y, width: 1, height: 1 };
    let Event::View { view } = session.handle(Request::View { rect }) else {
        panic!("native view query failed");
    };
    assert!(view.factories.iter().any(|f| f.ready_product_id.as_deref() == Some(held_text.as_str())));
    assert!(!view.actors.iter().any(|a| a.id == held_text), "held product leaked into map actors");
    eprintln!("f1e_placement_query tick={} product={held} origin=({x},{y}) queries={queries} hash_unchanged=true", ready.tick);

    if guarded {
        let stale = session.handle(Request::Order { order: Order::PlaceHeld {
            type_name: "GAPOWR".into(), product: held ^ 1, x, y,
        } });
        assert!(matches!(stale, Event::Error { fatal: false, .. }), "{stale:?}");
        let wrong_type = session.handle(Request::Order { order: Order::PlaceHeld {
            type_name: "GACNST".into(), product: held, x, y,
        } });
        assert!(matches!(wrong_type, Event::Error { fatal: false, .. }), "{wrong_type:?}");
        let Event::State { observation: unchanged } = session.handle(Request::State) else {
            panic!("stale guarded admission changed match state");
        };
        assert_eq!(unchanged.state_hash, ready.state_hash);
        assert_eq!(unchanged.tick, ready.tick);
        eprintln!("f1e_guarded_refused_stale_admission product={held}");
    }
    let order = if guarded {
        Order::PlaceHeld { type_name: "GAPOWR".into(), product: held, x, y }
    } else {
        Order::Place { type_name: "GAPOWR".into(), x, y }
    };
    let receipt = session.handle(Request::Order { order });
    assert!(matches!(receipt, Event::Queued { .. }), "{receipt:?}");
    let mut placed = false;
    for _ in 0..240 {
        let Event::State { observation: ob } = session.handle(Request::Tick { ticks: 1 }) else {
            panic!("native match ended during placement");
        };
        if let Some(actor) = ob.units.iter().find(|u| u.id == held) {
            assert_eq!(actor.type_name, "GAPOWR");
            assert_eq!(actor.category, crate::map::entities::EntityCategory::Structure);
            assert_eq!((actor.x, actor.y), (x,y));
            assert!(!ob.factories.iter().any(|f| f.ready_product_id.as_deref() == Some(held_text.as_str())));
            assert_eq!(ob.house.spent_credits, ready.house.spent_credits,
                "placement must not charge the completed product a second time");
            placed = true;
            if ob.house.power_output > ready.house.power_output {
                let Event::View { view } = session.handle(Request::View { rect }) else {
                    panic!("committed placement view missing");
                };
                assert!(view.actors.iter().any(|a| a.id == held_text && a.owned
                    && a.type_name == "GAPOWR" && a.x == x && a.y == y));
                if guarded {
                    let stale = session.handle(Request::Order { order: Order::PlaceHeld {
                        type_name: "GAPOWR".into(), product: held, x, y,
                    } });
                    assert!(matches!(stale, Event::Error { fatal: false, .. }));
                    eprintln!("f1e_guarded_consumed_product_refused product={held}");
                }
                eprintln!("f1e_native_placed tick={} product={held} origin=({x},{y}) credits={} spent={} power_before={} power_after={}",
                    ob.tick, ob.house.credits, ob.house.spent_credits,
                    ready.house.power_output, ob.house.power_output);
                return;
            }
        }
    }
    panic!("NOT_COVERED: placement or power publication missing; placed={placed}");
}

#[test]
fn spatial_held_place_requires_canonical_positive_decimal_product() {
    for bad in [serde_json::json!(1), serde_json::json!("01"), serde_json::json!("0")] {
        let request = serde_json::json!({"cmd":"order","order":{
            "action":"place_held","type_name":"GAPOWR","product":bad,"x":85,"y":28,
        }});
        assert!(serde_json::from_value::<Request>(request).is_err());
    }
    let request = serde_json::json!({"cmd":"order","order":{
        "action":"place_held","type_name":"GAPOWR",
        "product":"9007199254740995","x":85,"y":28,
    }});
    assert!(matches!(serde_json::from_value::<Request>(request).unwrap(),
        Request::Order { order: Order::PlaceHeld { product: 9007199254740995, .. } }));
}

#[test]
#[ignore = "requires retail assets and a deployable Allied starting MCV"]
fn spatial_native_held_foundation_preview_is_read_only() {
    use crate::sim::production::{BuildQueueState, ProductionCategory};
    let (mut session, ready) = native_powerplant_ready_fixture();
    let product = ready.factories.iter().find(|f|
        f.category == ProductionCategory::Building && f.type_name == "GAPOWR"
            && f.state == BuildQueueState::Done)
        .and_then(|f| f.ready_product_id.as_deref()).unwrap().parse::<u64>().unwrap();
    let yard = ready.units.iter().find(|u| u.type_name == "GACNST").unwrap();
    let mut site = None;
    'search: for radius in 1i32..=12 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) != radius { continue; }
                let (x,y) = (i32::from(yard.x)+dx, i32::from(yard.y)+dy);
                if x < 0 || y < 0 || x >= i32::from(ready.map_width)
                    || y >= i32::from(ready.map_height) { continue; }
                let (x,y) = (x as u16,y as u16);
                let response = session.handle(Request::PlacementHeld {
                    type_name: "GAPOWR".into(), product, x, y,
                });
                if let Event::PlacementHeld { tick, product: echoed, x: xx, y: yy,
                    preview: Some(preview), .. } = response
                {
                    assert_eq!((tick, echoed.as_str(), xx, yy),
                        (ready.tick, product.to_string().as_str(), x,y));
                    assert!(!preview.cells.is_empty());
                    assert!(preview.cells.iter().all(|cell| session.sim().fog()
                        .is_cell_visible(session.player_house_for_preview_test(), cell.x, cell.y)));
                    if preview.valid && preview.in_build_area && preview.foundation_visible {
                        site = Some((x,y,preview.cells.len())); break 'search;
                    }
                }
            }
        }
    }
    let (x,y,cells) = site.expect("NOT_COVERED: no visible valid native foundation");
    let hidden = (0..ready.map_height).flat_map(|hy|
        (0..ready.map_width).map(move |hx| (hx,hy)))
        .find(|&(hx,hy)| session.sim().resolved_terrain()
            .and_then(|terrain| terrain.cell(hx,hy)).is_some()
            && !session.sim().fog().is_cell_visible(session.player_house_for_preview_test(),hx,hy))
        .expect("NOT_COVERED: no hidden native origin");
    assert!(matches!(session.handle(Request::PlacementHeld {
        type_name:"GAPOWR".into(), product, x:hidden.0,y:hidden.1,
    }), Event::PlacementHeld { preview:None, .. }));
    eprintln!("f1e_held_preview_hidden origin={hidden:?} withheld=true");
    assert!(matches!(session.handle(Request::PlacementHeld {
        type_name:"GAPOWR".into(), product: product ^ 1, x,y,
    }), Event::Error { fatal:false, .. }));
    assert!(matches!(session.handle(Request::PlacementHeld {
        type_name:"GAPOWR".into(), product, x:u16::MAX,y:u16::MAX,
    }), Event::Error { fatal:false, .. }));
    let Event::State { observation: after } = session.handle(Request::State) else {
        panic!("native preview changed match state");
    };
    assert_eq!(ready.tick, after.tick);
    assert_eq!(ready.state_hash, after.state_hash);
    assert_eq!(ready.house.credits, after.house.credits);
    assert_eq!(ready.house.spent_credits, after.house.spent_credits);
    eprintln!("f1e_held_preview tick={} product={product} origin=({x},{y}) cells={cells} hash_unchanged=true",
        ready.tick);
}


// F1e.5: reuse the proven real-asset Ready power plant; do not create a
// replacement economy, grant credits, reveal map cells or spawn units.
fn f1e_chain_state(session: &mut Session, request: Request) -> super::observe::Observation {
    match session.handle(request) {
        Event::State { observation } => observation,
        event => panic!("NOT_COVERED: native economy chain stopped: {event:?}"),
    }
}

fn f1e_native_build_site(
    session: &mut Session, ready: &super::observe::Observation, name: &str,
) -> (u16,u16) {
    let anchors: Vec<_> = ready.units.iter()
        .filter(|u| u.category == crate::map::entities::EntityCategory::Structure)
        .map(|u| (u.x,u.y)).collect();
    let mut seen = std::collections::BTreeSet::new();
    let mut origin = None;
    'search: for radius in 1i32..=16 {
        for &(ax,ay) in &anchors {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs().max(dy.abs()) != radius { continue; }
                    let (x,y) = (i32::from(ax)+dx,i32::from(ay)+dy);
                    if x < 0 || y < 0 || x >= i32::from(ready.map_width)
                        || y >= i32::from(ready.map_height) || (x,y) == (0,0) { continue; }
                    let (x,y) = (x as u16,y as u16);
                    if !seen.insert((x,y)) { continue; }
                    if matches!(session.handle(Request::Placement { type_name:name.into(),x,y }),
                        Event::Placement { valid:true,in_build_area:true,foundation_visible:true,.. })
                    {
                        origin=Some((x,y)); break 'search;
                    }
                }
            }
        }
    }
    origin.unwrap_or_else(|| panic!("NOT_COVERED: no legal native site for {name}"))
}

fn f1e_chain_place(
    session: &mut Session, ready: &super::observe::Observation, name: &str,
) -> (super::observe::Observation, u64) {
    use crate::sim::production::{BuildQueueState, ProductionCategory};
    let factory = ready.factories.iter().find(|f|
        f.category == ProductionCategory::Building && f.type_name == name
            && f.state == BuildQueueState::Done).expect("real Ready stock building");
    let product = factory.ready_product_id.as_deref().expect("held identity").parse::<u64>().unwrap();
    assert!(!ready.units.iter().any(|u| u.id == product));
    let (x,y) = f1e_native_build_site(session,ready,name);
    let receipt = session.handle(Request::Order { order: Order::PlaceHeld {
        type_name:name.into(),product,x,y,
    }});
    assert!(matches!(receipt,Event::Queued{..}),"{receipt:?}");
    for _ in 0..240 {
        let ob = f1e_chain_state(session,Request::Tick{ticks:1});
        if let Some(u)=ob.units.iter().find(|u|u.id==product) {
            assert_eq!((u.type_name.as_str(),u.x,u.y),(name,x,y));
            assert_eq!(u.category,crate::map::entities::EntityCategory::Structure);
            assert!(!ob.factories.iter().any(|f| f.ready_product_id.as_deref()==Some(product.to_string().as_str())));
            assert_eq!(ob.house.spent_credits,ready.house.spent_credits);
            eprintln!("f1e_chain_placed type={name} id={product} tick={} origin=({x},{y}) credits={} spent={}",
                ob.tick,ob.house.credits,ob.house.spent_credits);
            return (ob,product);
        }
    }
    panic!("NOT_COVERED: native PLACE did not release {name} {product}");
}

fn f1e_chain_build(
    session: &mut Session, name: &str, category: crate::sim::production::ProductionCategory,
) -> (super::observe::Observation, i32) {
    // Wait for the previous building's actual construction / tech-tree gate.
    for _ in 0..=120 {
        let Event::BuildOptions { options } = session.handle(Request::BuildOptions) else {
            panic!("native build options missing");
        };
        if let Some(option) = options.iter().find(|o| o.type_name==name && o.category==category) {
            let cost=option.cost;
            let before=f1e_chain_state(session,Request::State);
            assert!(before.house.credits>=cost,"NOT_COVERED: insufficient native funds for {name}");
            assert!(!before.factories.iter().any(|f|f.category==category),
                "unexpected active stock factory before {name}");
            let receipt=session.handle(Request::Order{order:Order::Build{type_name:name.into()}});
            assert!(matches!(receipt,Event::Queued{..}),"{receipt:?}");
            eprintln!("f1e_chain_build type={name} tick={} cost={cost}",before.tick);
            return (before,cost);
        }
        let _=f1e_chain_state(session,Request::Tick{ticks:1});
    }
    panic!("NOT_COVERED: native build option never became available: {name}");
}

fn f1e_chain_build_structure(
    session: &mut Session, name: &str,
) -> (super::observe::Observation,u64) {
    use crate::sim::production::{BuildQueueState,ProductionCategory};
    let (before,cost)=f1e_chain_build(session,name,ProductionCategory::Building);
    let mut progressed=false;
    for _ in 0..4800 {
        let ob=f1e_chain_state(session,Request::Tick{ticks:1});
        if let Some(f)=ob.factories.iter().find(|f|
            f.category==ProductionCategory::Building && f.type_name==name)
        {
            progressed |= f.progress>0 && f.progress<54;
            if f.state==BuildQueueState::Done {
                assert!(progressed,"NOT_COVERED: no intermediate production of {name}");
                assert_eq!(ob.house.spent_credits-before.house.spent_credits,cost);
                return f1e_chain_place(session,&ob,name);
            }
        }
    }
    panic!("NOT_COVERED: {name} did not reach Ready");
}

#[test]
#[ignore = "requires retail assets and real Allied production/exit"]
fn spatial_native_economy_infantry_automatic_exit_chain() {
    use crate::sim::production::ProductionCategory;
    use crate::map::entities::EntityCategory;
    let (mut session,ready)=native_powerplant_ready_fixture();
    let (power,_)=f1e_chain_place(&mut session,&ready,"GAPOWR");
    let (refinery,refinery_id)=f1e_chain_build_structure(&mut session,"GAREFN");
    assert!(refinery.units.iter().any(|u|u.id==refinery_id));
    let (barracks,barracks_id)=f1e_chain_build_structure(&mut session,"GAPILE");
    assert!(barracks.units.iter().any(|u|u.id==barracks_id));
    let (before,cost)=f1e_chain_build(&mut session,"E1",ProductionCategory::Infantry);
    let old: std::collections::BTreeSet<_>=before.units.iter().map(|u|u.id).collect();
    let mut progressed=false;
    let mut seen_held=None;
    // No explicit PlaceMobile: the original native strip publisher must
    // admit its own raw PLACE and the original native ExitObject must run.
    for _ in 0..4800 {
        let ob=f1e_chain_state(&mut session,Request::Tick{ticks:1});
        if let Some(factory)=ob.factories.iter().find(|f|
            f.category==ProductionCategory::Infantry && f.type_name=="E1")
        {
            progressed |= factory.progress>0 && factory.progress<54;
            let sim=session.sim();
            if let Some(view)=sim.production().factories().view(
                session.player_house_for_preview_test(),ProductionCategory::Infantry)
                && let Some(id)=view.object.and_then(|product|product.entity_id)
            {
                if let Some(previous)=seen_held { assert_eq!(previous,id); }
                seen_held=Some(id);
            }
        }
        if let Some(u)=ob.units.iter().find(|u|
            u.type_name=="E1" && u.category==EntityCategory::Infantry && !old.contains(&u.id))
        {
            assert!(progressed,"NOT_COVERED: no intermediate E1 progress");
            assert_eq!(seen_held,Some(u.id),"native held product identity must survive exit");
            assert!(!ob.factories.iter().any(|f|f.category==ProductionCategory::Infantry && f.type_name=="E1"));
            assert_eq!(ob.house.spent_credits-before.house.spent_credits,cost);
            let id=u.id;
            let rect=super::view::ViewRect{x:u.x,y:u.y,width:1,height:1};
            let Event::View{view}=session.handle(Request::View{rect}) else {
                panic!("native infantry view missing");
            };
            assert!(view.actors.iter().any(|a|a.id==id.to_string() && a.owned && a.type_name=="E1"));
            eprintln!("f1e_chain_mobile_exit type=E1 product={id} tick={} origin=({},{}) auto=true cost={cost} spent_delta={}",
                ob.tick,u.x,u.y,ob.house.spent_credits-before.house.spent_credits);
            // Economy observation is not a proof of an ore delivery. Leave
            // the actual miner/dock/income witness to the dedicated gate.
            eprintln!("f1e_chain_economy power_tick={} refinery_tick={} barracks_tick={} credits={} spent={}",
                power.tick,refinery.tick,barracks.tick,ob.house.credits,ob.house.spent_credits);
            return;
        }
    }
    panic!("NOT_COVERED: native E1 automatic exit missing; held={seen_held:?}");
}


/// Real native observation only. No mission assignment, cargo fixture, ore
/// overlay edit, credit grant, or direct unload call is used by this probe.
#[derive(Debug, Clone)]
struct SpatialMiningSample {
    tick: u64,
    cell: (u16,u16),
    cargo: usize,
    ore: usize,
    value: i32,
    harvesting: bool,
    returning: bool,
    unloading: bool,
    contact: Option<u64>,
    tether: Option<u64>,
    reciprocal: bool,
    credits: i32,
    spent: i32,
}

fn spatial_mining_sample(
    session: &Session, ob: &super::observe::Observation, id: u64, refinery: u64,
) -> Option<SpatialMiningSample> {
    use crate::sim::miner::{MinerState,ResourceType};
    use crate::sim::mission::{MissionId,MissionType};
    let sim=session.sim();
    let (actor,hot)=sim.entities().get_with_hot(id)?;
    if actor.owner()!=session.player_house_for_preview_test() || !hot.is_alive()
        || hot.status().in_limbo() || !hot.status().is_active()
    { return None; }
    let miner=sim.miner(id)?;
    let mission=hot.mission();
    let current=mission.current();
    let cargo=miner.cargo();
    let dock=sim.entities().get(refinery)?;
    Some(SpatialMiningSample {
        tick:ob.tick, cell:(actor.position.rx(),actor.position.ry()),
        cargo:cargo.len(),
        ore:cargo.iter().filter(|b| b.resource_type==ResourceType::Ore).count(),
        value:cargo.iter().map(|b| i32::from(b.value)).sum(),
        harvesting:miner.harvesting(),
        returning:current==MissionId::from_known(MissionType::Harvest)
            && actor.miner_state(Some(miner),mission)==Some(MinerState::ReturnToRefinery)
            || (current==MissionId::from_known(MissionType::Enter) && !cargo.is_empty()),
        unloading:miner.unload_active() || current==MissionId::from_known(MissionType::Unload),
        contact:actor.seldom.radio_contacts.slot(0),
        tether:actor.seldom.tether.partner(),
        reciprocal:dock.seldom.radio_contacts.slot(0)==Some(id),
        credits:ob.house.credits,spent:ob.house.spent_credits,
    })
}

#[test]
#[ignore = "requires retail assets, naturally produced miner and reachable native ore"]
fn spatial_native_refinery_miner_harvest_return_deposit_chain() {
    let (mut session,ready)=native_powerplant_ready_fixture();
    let (power,_)=f1e_chain_place(&mut session,&ready,"GAPOWR");
    // The chosen stock map starts without any local miner. Otherwise a
    // deposit by an older miner cannot be attributed to this new refinery.
    assert!(!power.units.iter().any(|u|session.sim().miner(u.id).is_some()),
        "NOT_COVERED: preexisting local miner");
    let (mut ob,refinery)=f1e_chain_build_structure(&mut session,"GAREFN");
    let baseline=(ob.house.credits,ob.house.spent_credits);
    let mut tracked=None;
    let mut last=None::<SpatialMiningSample>;
    let mut saw_empty=false;
    let mut harvest=None::<(u64,(u16,u16))>;
    let mut returned=false;
    let mut docked=false;
    let mut unloaded=false;
    // Bounded one-tick observation: do not skip an actual cargo/credit edge.
    // After refinery placement, issue no orders or additional purchases.
    for _ in 0..=12000 {
        assert_eq!(ob.house.spent_credits,baseline.1,"unexpected spending during mining probe");
        assert!(ob.units.iter().any(|u|u.id==refinery),
            "NOT_COVERED: refinery lost during natural mining");
        let miners:Vec<_>=ob.units.iter().filter(|u|session.sim().miner(u.id).is_some()).collect();
        assert!(miners.len()<=1,"NOT_COVERED: multiple possible sources of deposit");
        if let Some(unit)=miners.first() {
            let id=unit.id;
            if let Some(previous)=tracked { assert_eq!(previous,id,"NOT_COVERED: miner replaced"); }
            else {
                tracked=Some(id);
                eprintln!("f1e_miner_created tick={} miner={id} type={} refinery={refinery} cell=({},{})",
                    ob.tick,unit.type_name,unit.x,unit.y);
            }
            let sample=spatial_mining_sample(&session,&ob,id,refinery)
                .expect("NOT_COVERED: native miner not active");
            saw_empty |= sample.cargo==0;
            if let Some(before)=&last {
                if saw_empty && sample.ore>before.ore && (sample.harvesting || before.harvesting)
                    && sample.value>before.value && harvest.is_none()
                {
                    harvest=Some((sample.tick,sample.cell));
                    eprintln!("f1e_miner_harvest tick={} miner={id} cell={:?} ore_before={} ore_after={} value_after={}",
                        sample.tick,sample.cell,before.ore,sample.ore,sample.value);
                }
                if harvest.is_some() && sample.cargo>0 && sample.returning && !returned {
                    returned=true;
                    eprintln!("f1e_miner_return tick={} miner={id} cell={:?} cargo={} value={}",
                        sample.tick,sample.cell,sample.cargo,sample.value);
                }
                let at_refinery=|s:&SpatialMiningSample| {
                    (s.contact==Some(refinery) || s.tether==Some(refinery)) && s.reciprocal
                };
                if returned && at_refinery(&sample) && sample.cell!=harvest.unwrap().1 && !docked {
                    docked=true;
                    eprintln!("f1e_miner_dock tick={} miner={id} refinery={refinery} cell={:?}",
                        sample.tick,sample.cell);
                }
                unloaded |= docked && (sample.unloading || before.unloading);
                if docked && unloaded && sample.cargo<before.cargo && sample.ore<before.ore
                    && (at_refinery(before) || at_refinery(&sample))
                    && (sample.unloading || before.unloading)
                {
                    let removed=before.value-sample.value;
                    let paid=sample.credits-before.credits;
                    eprintln!("f1e_miner_deposit_candidate tick={} miner={id} cargo_before={} cargo_after={} removed_value={removed} credit_delta={paid}",
                        sample.tick,before.cargo,sample.cargo);
                    assert!(removed>0 && paid>0,"NOT_COVERED: cargo removal without same-frame positive income");
                    assert_eq!(paid,removed,"native stock payout differs from removed cargo value");
                    assert!(sample.credits>baseline.0);
                    assert_eq!(sample.spent,baseline.1);
                    eprintln!("f1e_miner_deposit tick={} miner={id} refinery={refinery} harvest_tick={} cargo_before={} cargo_after={} paid={paid} credits_before={} credits_after={} spent_unchanged=true",
                        sample.tick,harvest.unwrap().0,before.cargo,sample.cargo,before.credits,sample.credits);
                    return;
                }
            }
            if sample.tick%600==0 {
                eprintln!("f1e_miner_progress miner={id} {sample:?}");
            }
            last=Some(sample);
        } else if tracked.is_some() {
            panic!("NOT_COVERED: tracked miner disappeared from native observation");
        }
        ob=f1e_chain_state(&mut session,Request::Tick{ticks:1});
    }
    panic!("NOT_COVERED: natural mining cycle missing: miner={tracked:?} empty={saw_empty} harvest={harvest:?} returned={returned} docked={docked} unloaded={unloaded} last={last:?}");
}


#[test]
#[ignore = "requires retail assets and real Allied war factory exit"]
fn spatial_native_vehicle_automatic_exit_chain() {
    use crate::sim::production::ProductionCategory;
    use crate::map::entities::EntityCategory;
    let (mut session,ready)=native_powerplant_ready_fixture();
    let _=f1e_chain_place(&mut session,&ready,"GAPOWR");
    let _=f1e_chain_build_structure(&mut session,"GAREFN");
    let _=f1e_chain_build_structure(&mut session,"GAPILE");
    let (factory,war_factory)=f1e_chain_build_structure(&mut session,"GAWEAP");
    assert!(factory.units.iter().any(|u|u.id==war_factory && u.type_name=="GAWEAP"));
    let (before,cost)=f1e_chain_build(&mut session,"MTNK",ProductionCategory::Vehicle);
    let old:std::collections::BTreeSet<_>=before.units.iter().map(|u|u.id).collect();
    let mut progressed=false;
    let mut held=None;
    for _ in 0..4800 {
        let ob=f1e_chain_state(&mut session,Request::Tick{ticks:1});
        if let Some(f)=ob.factories.iter().find(|f|
            f.category==ProductionCategory::Vehicle && f.type_name=="MTNK")
        {
            progressed|=f.progress>0 && f.progress<54;
            let sim=session.sim();
            if let Some(view)=sim.production().factories().view(
                session.player_house_for_preview_test(),ProductionCategory::Vehicle)
                && let Some(id)=view.object.and_then(|product|product.entity_id)
            {
                if let Some(previous)=held { assert_eq!(previous,id); }
                held=Some(id);
            }
        }
        if let Some(unit)=ob.units.iter().find(|u|
            u.type_name=="MTNK" && u.category==EntityCategory::Unit && !old.contains(&u.id))
        {
            assert!(progressed,"NOT_COVERED: no native intermediate vehicle progress");
            assert_eq!(held,Some(unit.id),"native vehicle identity changed during exit");
            assert!(!ob.factories.iter().any(|f|f.category==ProductionCategory::Vehicle && f.type_name=="MTNK"));
            assert_eq!(ob.house.spent_credits-before.house.spent_credits,cost);
            let id=unit.id;
            let rect=super::view::ViewRect{x:unit.x,y:unit.y,width:1,height:1};
            let Event::View{view}=session.handle(Request::View{rect}) else {
                panic!("native vehicle view missing");
            };
            assert!(view.actors.iter().any(|a|a.id==id.to_string() && a.owned && a.type_name=="MTNK"));
            eprintln!("f1e_vehicle_exit type=MTNK product={id} factory={war_factory} tick={} origin=({},{}) auto=true cost={cost} spent_delta={}",
                ob.tick,unit.x,unit.y,ob.house.spent_credits-before.house.spent_credits);
            return;
        }
    }
    panic!("NOT_COVERED: native MTNK automatic exit missing; held={held:?}");
}


/// Real retail match, three independent ordinary native sessions. The
/// spatial modes only change how native movement/fire decisions are planned.
/// Check every committed frame, not only matching terminal snapshots.
#[test]
#[ignore = "requires retail assets; three actual skirmishes through production and movement"]
fn spatial_live_compute_retail_three_way_gameplay_chain() {
    spatial_retail_three_way(false,false,false);
}

#[test]
#[ignore = "requires retail assets; persistent physical stores in actual native frames"]
fn spatial_persistent_retail_three_way_gameplay_chain() {
    spatial_retail_three_way(true,false,false);
}

#[test]
#[ignore = "requires retail assets; actual human-issued cross-tile movement and persistent relocation"]
fn spatial_transfer_retail_three_way_gameplay_chain() {
    spatial_retail_three_way(true,true,false);
}

#[test]
#[ignore = "requires retail assets; actual regional cell and Bullet stores"]
fn spatial_world_retail_three_way_gameplay_chain() {
    spatial_retail_three_way(true,true,true);
}

fn spatial_retail_three_way(regional:bool,migrate:bool,world:bool) {
    // Three complete native sessions and their debug-profile load/tick
    // frames must use the same fixed stack budget as the game, not the
    // smaller libtest stack. Do not change RUST_MIN_STACK or native code.
    eprintln!("spatial_retail_stack game_stack_bytes={} regional={regional} migrate={migrate} world={world}",
        crate::util::GAME_STACK_BYTES);
    crate::util::test_fixture::on_game_stack(move || {
        spatial_retail_three_way_on_game_stack(regional,migrate,world);
    });
}

fn spatial_retail_three_way_on_game_stack(regional:bool,migrate:bool,world:bool) {
    use crate::sim::production::{BuildQueueState,ProductionCategory};
    use crate::sim::world::spatial_compute::{
        ComputeConfig,ComputeMode,ComputeEvidence,with_config_for_test,with_regional_config_for_test,with_migrating_config_for_test,with_regional_world_config_for_test,
    };
    use crate::skirmish_launch::{AiDifficulty,LaunchCountry};
    let (retail_dir,_) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("retail assets required");
    let map=std::env::var("VERA20K_F1D_TEST_MAP").unwrap_or_else(|_|"XMP03T4.MAP".into());
    let new_session=|| Session::start(super::session::SessionOptions {
        retail_dir:retail_dir.clone(),map:map.clone(),seed:24301,
        opponents:vec![(LaunchCountry::Russia,AiDifficulty::Hard)],
        max_ticks:None,spectate:false,bots:Vec::new(),
        expanded_roster:None,spatial_mode:ComputeMode::Ordinary,
        spatial_tile:DEFAULT_SPATIAL_TILE_SIDE,
    }).expect("actual skirmish starts").0;
    let mut index=0usize;
    let mut start_session=|| {
        eprintln!("spatial_retail_startup stage=session_start index={index}");
        let session=new_session();
        eprintln!("spatial_retail_startup stage=session_ready index={index}");
        index+=1;
        session
    };
    let mut sessions=[start_session(),start_session(),start_session()];
    eprintln!("spatial_retail_startup stage=all_sessions_ready");
    // The desktop fresh-match install enables separate turn streams.
    // Headless fixtures may use shared streams by default. Use the SAME
    // production phase/RNG mode for all three controls, before any tick.
    for session in &mut sessions {
        session.sim_mut_for_test().separate_turn_streams(true);
    }
    // The two verified Wave1/Wave2 retail runs on XMP03T4 / seed24301
    // issued (87,29) -> (86,28), with the same produced E1 actually
    // entering (86,29) at tick2163. Put the migration seam on that
    // original native path (87 = 3 * 29); do not substitute a different
    // destination simply because its tile differs.
    let tile=if migrate {29} else {16};
    let configs=[
        ComputeConfig::ORDINARY,
        ComputeConfig{mode:ComputeMode::Serial,tile_side:tile},
        ComputeConfig{mode:ComputeMode::Parallel,tile_side:tile},
    ];
    if world {
        // Exercise the production per-session opt-in path rather than the
        // test-only scoped planner switch: no environment variable and no
        // TEST_SCOPE participates in the three-way retail run below.
        for i in 1..=2 {
            sessions[i]
                .set_spatial_compute_mode(configs[i].mode, tile)
                .expect("install per-session spatial mode");
        }
    }
    let mut evidence=[ComputeEvidence::default();3];
    eprintln!("spatial_retail_startup stage=initial_state_begin");
    let mut states=sessions.each_mut().map(|session|f1e_chain_state(session,Request::State));
    eprintln!("spatial_retail_startup stage=initial_state_ready");
    let compare=|states:&[super::observe::Observation;3]| {
        for peer in &states[1..] {
            assert_eq!((states[0].tick,states[0].binary_frame,&states[0].state_hash),
                (peer.tick,peer.binary_frame,&peer.state_hash),
                "first native committed-frame divergence at tick {}",states[0].tick);
        }
    };
    compare(&states);
    let actor=states[0].units.iter().find(|u|u.type_name=="AMCV").expect("actual MCV").id;
    let admit_all=|sessions:&mut [Session;3], order:&dyn Fn()->Order| {
        let mut admission=None;
        for session in sessions {
            let result=session.handle(Request::Order{order:order()});
            let Event::Queued{tick}=result else {panic!("native order refused: {result:?}")};
            if let Some(previous)=admission {assert_eq!(previous,tick);}
            admission=Some(tick);
        }
    };
    admit_all(&mut sessions,&||Order::Deploy{unit:actor});
    eprintln!("spatial_retail_startup stage=deploy_admitted");
    let start_tick=states[0].tick;
    let buildings=["GAPOWR","GAREFN","GAPILE"];
    let mut building_index=0;
    let mut ordered_build=false;
    let mut placed=None::<(u64,u16,u16)>;
    let mut infantry_ordered=false;
    let mut old_infantry=std::collections::BTreeSet::new();
    let mut infantry_start=None::<(u64,u16,u16,u16,u16)>;
    let mut move_issued_tick=0;
    let mut observed_cell_move=false;
    let mut last_move_cell=None;
    let mut issued_addresses=None;
    let mut moved=false;
    let mut progress_seen=false;
    let mut frames=0;
    for _ in 0..3600 {
        for i in 0..3 {
            if frames==0 {
                eprintln!("spatial_retail_startup stage=first_tick_begin index={i} mode={:?}",configs[i].mode);
            }
            let mut advance=|| f1e_chain_state(&mut sessions[i],Request::Tick{ticks:1});
            let ob = if world {
                advance()
            } else {
                let (ob,report)=if migrate {
                    with_migrating_config_for_test(configs[i],advance)
                } else if regional {
                    with_regional_config_for_test(configs[i],advance)
                } else {
                    with_config_for_test(configs[i],advance)
                };
                evidence[i].add(report);
                ob
            };
            if world {
                evidence[i]=sessions[i].sim().spatial_compute_evidence();
            }
            if frames==0 {
                eprintln!("spatial_retail_startup stage=first_tick_ready index={i} tick={}",ob.tick);
            }
            states[i]=ob;
            let entities=sessions[i].sim().entities();
            assert_eq!(entities.regional_storage_enabled(),regional && i!=0);
            if regional && i!=0 {
                assert_eq!(entities.regional_storage_summary().unwrap().1,entities.len());
                if migrate {
                    let terrain=sessions[i].sim().resolved_terrain().unwrap();
                    for (id,actor,hot) in entities.iter_with_hot() {
                        let status=hot.status();
                        let (x,y)=(actor.position.rx(),actor.position.ry());
                        if hot.is_alive() && status.is_active() && !status.in_limbo()
                            && !status.is_warped_out() && status.in_playfield()
                            && x<terrain.width() && y<terrain.height() {
                            assert_eq!(entities.regional_owner(id),Some((x/tile,y/tile)));
                        }
                    }
                }
            }
        }
        compare(&states);
        if world {
            let sim=sessions[0].sim();
            let cells=crate::util::save_codec::serialize(sim.occupancy()).unwrap();
            let raw=crate::util::save_codec::serialize(sim.raw_cell_occupation()).unwrap();
            let air=crate::util::save_codec::serialize(sim.air_slots()).unwrap();
            let bullets=crate::util::save_codec::serialize(sim.projectiles()).unwrap();
            assert!(sim.regional_world_columns_summary().iter().all(Option::is_none));
            assert!(sim.projectiles().regional_summary().is_none());
            assert!(sim.regional_manager_summary().iter().all(Option::is_none));
            assert!(sim.regional_reservation_summary().is_none());
            let side_bytes=sim.native_side_records_bytes_for_test();
            for peer in &sessions[1..] {
                let sim=peer.sim();
                assert!(sim.regional_world_columns_summary().iter().all(Option::is_some));
                assert!(sim.projectiles().regional_summary().is_some());
                assert!(sim.regional_manager_summary().iter().all(Option::is_some));
                assert!(sim.regional_reservation_summary().is_some());
                assert!(sim.regional_manager_owners_current());
                assert_eq!(sim.native_side_records_bytes_for_test(),side_bytes);
                assert_eq!(crate::util::save_codec::serialize(sim.occupancy()).unwrap(),cells);
                assert_eq!(crate::util::save_codec::serialize(sim.raw_cell_occupation()).unwrap(),raw);
                assert_eq!(crate::util::save_codec::serialize(sim.air_slots()).unwrap(),air);
                assert_eq!(crate::util::save_codec::serialize(sim.projectiles()).unwrap(),bullets);
            }
        }
        if migrate {
            let canonical=crate::util::save_codec::serialize(sessions[0].sim().entities()).unwrap();
            for peer in &sessions[1..] {
                assert_eq!(crate::util::save_codec::serialize(peer.sim().entities()).unwrap(),canonical,
                    "canonical continuation diverged at {}",states[0].tick);
            }
        }
        frames+=1;
        let ob=&states[0];
        assert_eq!(ob.tick,start_tick+frames);
        if ob.tick%300==0 {
            eprintln!("spatial_live_retail tick={} hash={} building_index={building_index} serial_regions={} parallel_regions={} parallel_threads={}",
                ob.tick,ob.state_hash,evidence[1].max_regions,evidence[2].max_regions,evidence[2].max_threads);
        }
        if !ob.units.iter().any(|u|u.type_name=="GACNST") {continue;}
        if building_index<buildings.len() {
            let name=buildings[building_index];
            if let Some((id,x,y))=placed {
                if let Some(unit)=ob.units.iter().find(|u|u.id==id) {
                    assert_eq!((unit.type_name.as_str(),unit.x,unit.y),(name,x,y));
                    assert!(progress_seen,"missing intermediate building progress: {name}");
                    eprintln!("spatial_live_retail_placed tick={} type={name} id={id}",ob.tick);
                    building_index+=1;
                    placed=None;
                    ordered_build=false;
                    progress_seen=false;
                }
                continue;
            }
            if !ordered_build {
                let Event::BuildOptions{options}=sessions[0].handle(Request::BuildOptions)
                    else {panic!("native options missing")};
                if options.iter().any(|option|option.type_name==name && option.category==ProductionCategory::Building) {
                    admit_all(&mut sessions,&||Order::Build{type_name:name.into()});
                    ordered_build=true;
                }
            } else if let Some(factory)=ob.factories.iter().find(|f|
                f.type_name==name && f.category==ProductionCategory::Building)
            {
                progress_seen|=factory.progress>0 && factory.progress<54;
                if factory.state==BuildQueueState::Done {
                    let id=factory.ready_product_id.as_deref().unwrap().parse::<u64>().unwrap();
                    let (x,y)=f1e_native_build_site(&mut sessions[0],ob,name);
                    admit_all(&mut sessions,&||Order::PlaceHeld{type_name:name.into(),product:id,x,y});
                    placed=Some((id,x,y));
                }
            }
            continue;
        }
        if !infantry_ordered {
            let Event::BuildOptions{options}=sessions[0].handle(Request::BuildOptions)
                else {panic!("native options missing")};
            if options.iter().any(|option|option.type_name=="E1" && option.category==ProductionCategory::Infantry) {
                old_infantry.extend(ob.units.iter().map(|u|u.id));
                admit_all(&mut sessions,&||Order::Build{type_name:"E1".into()});
                infantry_ordered=true;
            }
            continue;
        }
        if infantry_start.is_none() {
            if let Some(f)=ob.factories.iter().find(|f|f.type_name=="E1" && f.category==ProductionCategory::Infantry) {
                progress_seen|=f.progress>0 && f.progress<54;
            }
            if let Some(unit)=ob.units.iter().find(|u|u.type_name=="E1" && !old_infantry.contains(&u.id)) {
                assert!(progress_seen,"missing intermediate E1 production");
                let sim=sessions[0].sim();
                let owner=sessions[0].player_house_for_preview_test();
                let (x,y)=(unit.x,unit.y);
                // Preserve the already verified native Move input in
                // all three retail variants. Only physical partitioning
                // differs; the fixture must not choose an unproven path.
                let target=(1i32..=5).flat_map(|r|(-r..=r).flat_map(move |dy|
                    (-r..=r).filter_map(move |dx| {
                        if dx.abs().max(dy.abs())!=r {return None;}
                        Some((i32::from(x)+dx,i32::from(y)+dy))
                    }))).filter_map(|(x,y)|
                        Some((u16::try_from(x).ok()?,u16::try_from(y).ok()?)))
                    .find(|&(cx,cy)|sim.resolved_terrain().and_then(|t|t.cell(cx,cy))
                        .is_some_and(|cell|!cell.ground_walk_blocked)
                        && sim.fog().is_cell_visible(owner,cx,cy)
                        && !ob.units.iter().any(|u|u.x==cx && u.y==cy))
                    .expect("NOT_COVERED: no nearby visible native movement cell");
                let id=unit.id;
                if migrate {
                    let source_region=(x/tile,y/tile);
                    let requested_region=(target.0/tile,target.1/tile);
                    assert_ne!(source_region,requested_region,
                        "NOT_COVERED: verified movement fixture does not straddle the selected seam");
                    let addresses=[1usize,2].map(|i| {
                        let address=sessions[i].sim().entities().regional_address(id)
                            .expect("produced infantry has a physical owner");
                        assert_eq!(address.actor(),id);
                        assert_eq!(address.region(),source_region);
                        address
                    });
                    issued_addresses=Some(addresses);
                    eprintln!("spatial_transfer_retail_move_fixture tick={} actor={id} tile={tile} source_region={source_region:?} requested_region={requested_region:?} from=({x},{y}) to={target:?}",
                        ob.tick);
                }
                admit_all(&mut sessions,&||Order::Move{unit:id,x:target.0,y:target.1});
                infantry_start=Some((id,x,y,target.0,target.1));
                move_issued_tick=ob.tick;
                last_move_cell=Some((x,y));
                eprintln!("spatial_live_retail_move tick={} id={id} from=({x},{y}) to={target:?}",ob.tick);
            }
        } else if let Some((id,x,y,tx,ty))=infantry_start {
            let unit=ob.units.iter().find(|u|u.id==id).expect("native infantry survives move");
            let current_cell=(unit.x,unit.y);
            observed_cell_move|=current_cell!=(x,y);
            if migrate {
                let elapsed=ob.tick-move_issued_tick;
                if last_move_cell!=Some(current_cell) || elapsed<=20 || elapsed%60==0 {
                    let entities=sessions[0].sim().entities();
                    eprintln!("spatial_transfer_retail_move_progress tick={} elapsed={elapsed} actor={id} cell={current_cell:?} region={:?} requested=({tx},{ty}) any_cell_move={observed_cell_move} mission={:?} attack_target={:?}",
                        ob.tick,(unit.x/tile,unit.y/tile),entities.mission(id),entities.attack_target_of(id));
                }
            }
            last_move_cell=Some(current_cell);
            if current_cell!=(x,y) && (!migrate || (unit.x/tile,unit.y/tile)!=(x/tile,y/tile)) {
                if migrate {
                    let old_addresses=issued_addresses.expect("migration order owner evidence");
                    for (i,(peer,old_address)) in sessions[1..].iter().zip(old_addresses).enumerate() {
                        let store=peer.sim().entities();
                        let current=store.regional_address(id).expect("same native infantry has a new owner");
                        assert_eq!(current.actor(),id);
                        assert_eq!(current.region(),(unit.x/tile,unit.y/tile));
                        assert_eq!(store.regional_owner(id),Some(current.region()));
                        assert_eq!(old_address.region(),(x/tile,y/tile));
                        assert_ne!(old_address.region(),current.region());
                        assert!(!store.regional_address_current(old_address));
                        assert!(store.regional_transfer_evidence().moved>0);
                        eprintln!("spatial_transfer_retail mode={} actor={id} initial=({},{}) current=({},{}) transfers={:?} receiver={:?} stale_owner_refused=true",
                            configs[i+1].mode.label(),x/tile,y/tile,unit.x/tile,unit.y/tile,
                            store.regional_transfer_evidence(),store.regional_receiver_evidence());
                    }
                }
                moved=true;
                eprintln!("spatial_live_retail_moved tick={} id={id} actual=({},{}) requested=({tx},{ty})",
                    ob.tick,unit.x,unit.y);
                break;
            }
        }
    }
    assert_eq!(building_index,3,"NOT_COVERED: missing building chain");
    if migrate {
        assert!(infantry_start.is_some(),"NOT_COVERED: produced infantry or Move admission missing");
        assert!(observed_cell_move,
            "NOT_COVERED: produced infantry never changed cell; order={infantry_start:?} last={last_move_cell:?}");
        assert!(moved,
            "NOT_COVERED: produced infantry moved but never crossed the seam; tile={tile} order={infantry_start:?} last={last_move_cell:?}");
    } else {
        assert!(moved,"NOT_COVERED: produced infantry did not actually move");
    }
    assert_eq!(evidence[0].candidates,0);
    for report in &evidence[1..] {
        assert!(report.movement_phases>0 && report.combat_phases>0);
        assert!(report.multi_region_phases>0 && report.max_regions>=2);
    }
    assert_eq!(evidence[1].max_threads,1);
    assert_eq!(evidence[1].cross_region_overlap_phases,0);
    eprintln!("spatial_live_retail_equal frames={frames} final_tick={} hash={} serial={:?} parallel={:?}",
        states[0].tick,states[0].state_hash,evidence[1],evidence[2]);
    if world {
        for i in 1..=2 {
            let sim=sessions[i].sim();
            let columns=sim.regional_world_columns_summary();
            let deps=sim.regional_dependency_snapshot(tile);
            assert!(columns[0].unwrap().0>=2 && columns[1].unwrap().0>=2);
            assert!(deps.cell_links>0);
            let managers=sim.regional_manager_summary();
            assert!(managers[0].unwrap().1>0,"native refinery miner side record not covered");
            let eligibility=deps.full_frame_eligibility();
            assert!(!eligibility.independent_frame_eligible);
            let closed=sim.entities().regional_closed_walk_evidence();
            eprintln!("spatial_closed_walk_retail mode={} evidence={closed:?} actual_rows=true full_frame_eligible=false",
                configs[i].mode.label());
            let track=sim.entities().regional_closed_track_evidence();
            eprintln!("spatial_closed_track_retail mode={} evidence={track:?} actual_rows=true full_frame_eligible=false",
                configs[i].mode.label());
            eprintln!("spatial_closed_ready_route_retail mode={} consumed={} tails={} list_reorders={} mixed_cell_batches={} actual_rows=true",
                configs[i].mode.label(),sim.entities().regional_closed_ready_routes(),
                sim.entities().regional_closed_ready_route_tails(),sim.entities().regional_closed_ready_route_reorders(),
                sim.entities().regional_closed_ready_mixed_cell_batches());
            let air=sim.entities().regional_air_slot_evidence();
            eprintln!("spatial_air_slot_retail mode={} evidence={air:?} ordered=true full_frame_eligible=false",
                configs[i].mode.label());
            let tracker=sim.entities().regional_air_tracker_evidence();
            eprintln!("spatial_air_tracker_retail mode={} evidence={tracker:?} ordered=true full_frame_eligible=false",configs[i].mode.label());
            let turn = sim.entities().regional_turn_write_evidence();
            eprintln!("spatial_pure_turn_retail mode={} evidence={turn:?} actual_rows=true full_frame_eligible=false", configs[i].mode.label());
            let cargo=sim.entities().regional_passenger_evidence();
            eprintln!("spatial_cargo_retail mode={} evidence={cargo:?} actual_rows=true full_frame_eligible=false",configs[i].mode.label());
            let unified=sim.entities().regional_unified_movement_evidence();
            eprintln!("spatial_unified_movement_retail mode={} evidence={unified:?} actual_rows=true full_frame_eligible=false",
                configs[i].mode.label());
            eprintln!("spatial_scope_retail mode={} managers={managers:?} reservations={:?} eligibility={eligibility:?} actual_side_bytes_equal=true",
                configs[i].mode.label(),sim.regional_reservation_summary());
            eprintln!("spatial_world_retail mode={} cells={columns:?} bullets={:?} deps={deps:?} exact_cell_and_bullet_bytes=true all_frame_hashes_equal=true",
                configs[i].mode.label(),sim.projectiles().regional_summary());
        }
    }
    if regional {
        for i in 1..=2 {
            let store=sessions[i].sim().entities();
            let pose=store.regional_write_evidence();
            let motion=store.regional_motion_write_evidence();
            let (regions,actors)=store.regional_storage_summary().unwrap();
            assert!(regions>=2);
            assert!(pose.writes>0 || motion.writes>0,"no real owned native writes");
            assert!(pose.multi_region_phases>0 || motion.multi_region_phases>0,
                "no actual multiple-owner local publication");
            if i==1 {
                assert!(pose.max_threads<=1 && motion.max_threads<=1);
                assert_eq!(pose.overlap_phases+motion.overlap_phases,0);
            }
            // Record real parallel owner threads/overlap; do not infer them
            // from the read-only planner's separate compute evidence.
            eprintln!("spatial_persistent_retail mode={} frames={frames} regions={regions} actors={actors} pose={pose:?} motion={motion:?} all_frame_hashes_equal=true",
                configs[i].mode.label());
        }
    }
}

/// Build a version-1 expanded-roster JSON document for tests.
fn expanded_roster_json(ai_count: usize) -> String {
    let difficulties = ["easy", "normal", "hard", "vera"];
    let mut ai = Vec::new();
    for index in 0..ai_count {
        ai.push(serde_json::json!({
            "seat": format!("ai-{}", index + 1),
            "controller": "ai",
            "difficulty": difficulties[index % difficulties.len()],
            "country": (index % 10) as u16,
            "start": index + 1,
        }));
    }
    serde_json::json!({
        "version": 1,
        "human": {
            "seat": "human",
            "controller": "human",
            "country": "America",
            "start": 0,
        },
        "ai": ai,
    })
    .to_string()
}

fn temp_roster_path(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "vera20k-play-roster-{label}-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn expanded_roster_json_builds_checked_native_launch_for_120_seats() {
    use crate::rules::vera_ai::AiProfile;
    use crate::skirmish_launch::{
        AiDifficulty, LaunchStartPosition, LaunchTeam, SKIRMISH_AI_SLOT_COUNT,
        SKIRMISH_HOUSE_SLOT_COUNT, SKIRMISH_MAX_SLOT_COUNT,
    };
    assert_eq!(SKIRMISH_MAX_SLOT_COUNT, 120);
    assert_eq!(SKIRMISH_AI_SLOT_COUNT, 7);
    assert_eq!(SKIRMISH_HOUSE_SLOT_COUNT, 128);

    let roster = super::parse_expanded_roster_json(&expanded_roster_json(119))
        .expect("120-seat roster checks");
    assert_eq!(roster.len(), 120);
    assert_eq!(roster.ai().count(), 119);
    assert_eq!(roster.human().unwrap().seat_key, "human");
    assert_eq!(roster.human().unwrap().raw_slot_index, 0);
    assert_eq!(roster.human().unwrap().native_house_key, "Player");
    let last = roster.seats.last().unwrap();
    assert_eq!(last.seat_key, "ai-119");
    assert_eq!(last.raw_slot_index, 119);
    assert_eq!(last.native_house_index, 119);
    assert_eq!(last.native_house_key, "Computer119");
    assert_eq!(last.start_position, 119);
    assert_eq!(last.country_index, 8);
    assert_eq!(last.difficulty, Some(AiDifficulty::Hard));

    // High-index seats 8/31/32/63/64/119 keep their distinct native identities.
    for (seat_index, expected_key) in [
        (8usize, "Computer8"),
        (31, "Computer31"),
        (32, "Computer32"),
        (63, "Computer63"),
        (64, "Computer64"),
        (119, "Computer119"),
    ] {
        let seat = &roster.seats[seat_index];
        assert_eq!(seat.raw_slot_index as usize, seat_index);
        assert_eq!(seat.native_house_index as usize, seat_index);
        assert_eq!(seat.native_house_key, expected_key);
        assert_eq!(seat.start_position as usize, seat_index);
        assert_eq!(seat.seat_key, format!("ai-{seat_index}"));
        assert_eq!(seat.controller, super::SeatController::Ai);
        assert_eq!(seat.difficulty, Some([
            AiDifficulty::Easy,
            AiDifficulty::Normal,
            AiDifficulty::Hard,
            AiDifficulty::Vera,
        ][(seat_index - 1) % 4]));
    }

    let launch = roster.to_launch_session("wide.map").expect("real native launch");
    assert_eq!(launch.humans.len(), 1);
    assert_eq!(launch.humans[0].raw_slot_index, Some(0));
    assert_eq!(launch.humans[0].slot.start_position, LaunchStartPosition::Position(0));
    assert_eq!(launch.humans[0].slot.team, LaunchTeam::None);
    assert_eq!(launch.local_player_index, 0);
    assert_eq!(launch.opponents.len(), 119);
    assert_eq!(launch.ai_player_count, 119);
    for (index, opponent) in launch.opponents.iter().enumerate() {
        assert_eq!(opponent.raw_slot_index, (index + 1) as u8);
        assert_eq!(opponent.start_position, LaunchStartPosition::Position((index + 1) as u8));
        assert_eq!(opponent.country.raw_index(), (index % 10) as u16);
        assert_eq!(opponent.country_random, false);
        assert_eq!(opponent.color_random, false);
        assert_eq!(opponent.color_index, (index % 7) as u8 + 1);
        assert_eq!(opponent.team, LaunchTeam::None);
    }
    assert_eq!(launch.computer_profile(&launch.opponents[0]), AiProfile::Original);
    assert_eq!(launch.computer_profile(&launch.opponents[2]), AiProfile::Original);
    assert_eq!(launch.computer_profile(&launch.opponents[3]), AiProfile::Adaptive);
    let houses = launch.pre_fill_house_roster();
    assert_eq!(houses.created_house_count(), 1 + 119 + 2);
    assert_eq!(houses.nonobserver_human_count(), 1);
    assert_eq!(houses.required_start_count(launch.ai_player_count), 120);
    assert!(launch.house_roster_is_consistent());
    assert_eq!(120 + 2 + 6, SKIRMISH_HOUSE_SLOT_COUNT);

    for total in [1usize, 2, 8, 16, 32, 64, 120] {
        let roster = super::parse_expanded_roster_json(&expanded_roster_json(total - 1)).unwrap();
        let launch = roster.to_launch_session("ladder.map").unwrap();
        assert_eq!(roster.len(), total);
        assert_eq!(launch.opponents.len(), total - 1);
        assert_eq!(launch.ai_player_count, (total - 1) as i32);
        assert_eq!(launch.pre_fill_house_roster().created_house_count(), total + 2);
        assert_eq!(launch.required_start_count(), total);
    }
}

#[test]
fn expanded_roster_rejects_invalid_documents_and_corrupt_plans() {
    use crate::skirmish_launch::LaunchTeam;
    let check = |json: &str| super::parse_expanded_roster_json(json);

    // Duplicate seat key and duplicate start position.
    let duplicate_key = expanded_roster_json(2).replace("\"ai-2\"", "\"ai-1\"");
    assert!(check(&duplicate_key).unwrap_err().contains("duplicate seat key"));
    let duplicate_start = expanded_roster_json(2).replace("\"start\":2", "\"start\":1");
    assert!(check(&duplicate_start).unwrap_err().contains("duplicate start position"));

    // Over 120 total seats / more than 119 AI (House tail would collide).
    assert!(check(&expanded_roster_json(120))
        .unwrap_err()
        .contains("at most 119 AI seats"));

    // Bad countries, starts, controllers and difficulties.
    for bad_country in ["\"Atlantis\"", "10", "65535", "-1"] {
        let json = expanded_roster_json(1).replace("\"country\":0", &format!("\"country\":{bad_country}"));
        assert!(check(&json).is_err(), "{json}");
    }
    let start_120 = expanded_roster_json(1).replace("\"start\":1", "\"start\":120");
    assert!(check(&start_120).unwrap_err().contains("start"));
    let start_oob = expanded_roster_json(1).replace("\"start\":1", "\"start\":5");
    assert!(check(&start_oob).unwrap_err().contains("start"));
    let observer = expanded_roster_json(1).replace("\"controller\":\"ai\"", "\"controller\":\"observer\"");
    assert!(check(&observer).is_err());
    let human_ai_controller = expanded_roster_json(1).replace("\"controller\":\"human\"", "\"controller\":\"ai\"");
    assert!(check(&human_ai_controller).unwrap_err().contains("human seat"));
    let missing_difficulty = expanded_roster_json(1).replace("\"difficulty\":\"easy\",", "");
    assert!(check(&missing_difficulty).unwrap_err().contains("requires a difficulty"));
    let bad_difficulty = expanded_roster_json(1).replace("\"easy\"", "\"brutal\"");
    assert!(check(&bad_difficulty).is_err());
    let bad_version = expanded_roster_json(1).replace("\"version\":1", "\"version\":2");
    assert!(check(&bad_version).unwrap_err().contains("unsupported expanded roster version"));
    let unknown_field = expanded_roster_json(1).replace("\"version\":1", "\"version\":1,\"extra\":true");
    assert!(check(&unknown_field).is_err());
    let bad_color = expanded_roster_json(1).replace("\"start\":0", "\"color\":8,\"start\":0");
    assert!(check(&bad_color).unwrap_err().contains("color"));
    let bad_team = expanded_roster_json(1).replace("\"start\":0", "\"team\":15,\"start\":0");
    assert!(check(&bad_team).unwrap_err().contains("team"));

    // A forged checked plan with duplicate native House identity is refused.
    let mut tampered = super::parse_expanded_roster_json(&expanded_roster_json(2)).unwrap();
    tampered.seats[1].native_house_index = 0;
    assert!(tampered.validate().unwrap_err().contains("duplicate native House index"));
    assert!(tampered.to_launch_session("x.map").is_err());
    let mut tampered = super::parse_expanded_roster_json(&expanded_roster_json(2)).unwrap();
    tampered.seats[1].native_house_key = "Player".into();
    assert!(tampered.validate().unwrap_err().contains("duplicate native House key"));

    // File loader: valid, malformed, huge and missing files fail closed.
    let path = temp_roster_path("valid");
    std::fs::write(&path, expanded_roster_json(119)).unwrap();
    let loaded = super::load_expanded_roster_file(&path).unwrap();
    assert_eq!(loaded.len(), 120);
    std::fs::write(&path, "{not json").unwrap();
    assert!(super::load_expanded_roster_file(&path).is_err());
    std::fs::write(&path, " ".repeat(256 * 1024 + 1)).unwrap();
    assert!(super::load_expanded_roster_file(&path).unwrap_err().contains("exceeds"));
    let _ = std::fs::remove_file(&path);
    assert!(super::load_expanded_roster_file(&path).is_err());

    // Advertised explicit fields survive to the launch.
    let mut document: serde_json::Value = serde_json::from_str(&expanded_roster_json(2)).unwrap();
    document["human"]["color"] = serde_json::json!(3);
    document["human"]["team"] = serde_json::json!(2);
    document["ai"][0]["color"] = serde_json::json!(4);
    document["ai"][0]["team"] = serde_json::json!(2);
    let roster = super::parse_expanded_roster_json(&document.to_string()).unwrap();
    let launch = roster.to_launch_session("teams.map").unwrap();
    assert_eq!(launch.humans[0].slot.color_index, 3);
    assert_eq!(launch.humans[0].slot.team, LaunchTeam::Team(2));
    assert_eq!(launch.opponents[0].color_index, 4);
    assert_eq!(launch.opponents[0].team, LaunchTeam::Team(2));
}

#[test]
fn expanded_roster_session_start_refuses_legacy_conflicts_before_map_loading() {
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry};
    let roster = super::parse_expanded_roster_json(&expanded_roster_json(1)).unwrap();
    let base = |roster: Option<super::CheckedExpandedRoster>| super::session::SessionOptions {
        retail_dir: std::path::PathBuf::from("missing-retail"),
        map: "missing.map".into(),
        seed: 0,
        opponents: Vec::new(),
        max_ticks: None,
        spectate: false,
        bots: Vec::new(),
        expanded_roster: roster,
        spatial_mode: ComputeMode::Ordinary,
        spatial_tile: DEFAULT_SPATIAL_TILE_SIDE,
    };

    let mut options = base(Some(roster.clone()));
    options.opponents = vec![(LaunchCountry::Russia, AiDifficulty::Normal)];
    let error = Session::start(options).err().expect("legacy conflict is refused");
    assert!(error.contains("cannot be combined with --opponents"), "{error}");

    let mut options = base(Some(roster.clone()));
    options.spectate = true;
    let error = Session::start(options).err().expect("spectate conflict is refused");
    assert!(error.contains("cannot be combined with --spectate"), "{error}");

    let mut options = base(Some(roster));
    options.bots.push((0, "bot.wasm".into()));
    let error = Session::start(options).err().expect("bot conflict is refused");
    assert!(error.contains("cannot be combined with --bot"), "{error}");

    let mut options = base(None);
    options.opponents = (0..8)
        .map(|index| (LaunchCountry::ALL[index % 10], AiDifficulty::Normal))
        .collect();
    let error = Session::start(options).err().expect("over-seven legacy path is refused");
    assert!(
        error.contains("more than 7 opponents requires an expanded roster file"),
        "{error}"
    );
}

#[test]
fn legacy_battle_session_keeps_its_seven_opponent_shape() {
    use crate::skirmish_launch::{
        AiDifficulty, LaunchCountry, LaunchStartPosition, battle_session,
    };
    for count in 0..=7 {
        let pairs: Vec<_> = (0..count)
            .map(|index| (LaunchCountry::ALL[index], AiDifficulty::Normal))
            .collect();
        let launch = battle_session("legacy.map", &pairs);
        assert_eq!(launch.humans.len(), 1);
        assert_eq!(launch.humans[0].slot.start_position, LaunchStartPosition::Auto);
        assert_eq!(launch.opponents.len(), count);
        assert_eq!(launch.ai_player_count, count as i32);
        for (index, opponent) in launch.opponents.iter().enumerate() {
            assert_eq!(opponent.raw_slot_index, (index + 1) as u8);
            assert_eq!(opponent.color_index, (index + 1) as u8);
            assert_eq!(opponent.start_position, LaunchStartPosition::Auto);
        }
        // The historical eight-row constructor floor stays for <=8 seats.
        assert_eq!(launch.pre_fill_house_roster().ai_slots().len(), 8);
    }
}

#[test]
fn spatial_mode_and_tile_are_checked_and_configured_before_any_tick() {
    let mut session = session();
    assert_eq!(session.spatial_compute_mode(), ComputeMode::Ordinary);
    session.set_spatial_compute_mode(ComputeMode::Serial, 16).unwrap();
    assert_eq!(session.spatial_compute_mode(), ComputeMode::Serial);
    session.set_spatial_compute_mode(ComputeMode::Parallel, 8).unwrap();
    assert_eq!(session.spatial_compute_mode(), ComputeMode::Parallel);
    assert!(session
        .set_spatial_compute_mode(ComputeMode::Parallel, 7)
        .unwrap_err()
        .contains("spatial tile side"));
    assert_eq!(session.spatial_compute_mode(), ComputeMode::Parallel);
    session.set_spatial_compute_mode(ComputeMode::Parallel, 512).unwrap();
    session.set_spatial_compute_mode(ComputeMode::Serial, 513).unwrap_err();
    session.set_spatial_compute_mode(ComputeMode::Ordinary, 64).unwrap();
    assert_eq!(session.spatial_compute_mode(), ComputeMode::Ordinary);

    assert_eq!(super::parse_spatial_mode("classic").unwrap(), ComputeMode::Ordinary);
    assert_eq!(super::parse_spatial_mode("ordinary").unwrap(), ComputeMode::Ordinary);
    assert_eq!(super::parse_spatial_mode("serial").unwrap(), ComputeMode::Serial);
    assert_eq!(super::parse_spatial_mode("parallel").unwrap(), ComputeMode::Parallel);
    assert!(super::parse_spatial_mode("bogus").is_err());
    assert_eq!(super::parse_spatial_tile("8").unwrap(), 8);
    assert_eq!(super::parse_spatial_tile("512").unwrap(), 512);
    for bad in ["7", "513", "65536", "x"] {
        assert!(super::parse_spatial_tile(bad).is_err(), "{bad}");
    }
    assert!(super::resolve_spatial_options(ComputeMode::Ordinary, Some(16)).is_err());
    assert_eq!(
        super::resolve_spatial_options(ComputeMode::Serial, None).unwrap(),
        (ComputeMode::Serial, DEFAULT_SPATIAL_TILE_SIDE)
    );
    assert_eq!(
        super::resolve_spatial_options(ComputeMode::Parallel, Some(32)).unwrap(),
        (ComputeMode::Parallel, 32)
    );
}
