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
use super::session::Session;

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
