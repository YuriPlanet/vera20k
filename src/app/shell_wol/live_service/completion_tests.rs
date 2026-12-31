use serde_json::json;

use super::match_start::followed_user;
use super::requests::{check_map_capacity, create_payload};
use super::*;

/// A watcher stands in the first player's seat, and where only AI play and
/// everyone watches, in the first observer's.
#[test]
fn a_watcher_follows_the_first_player_or_where_only_ai_play_an_observer() {
    let fixture: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let launch: crate::skirmish_launch::SkirmishLaunchSession =
        serde_json::from_value(fixture["launch"].clone()).unwrap();
    let human = |name: &str, observer| {
        let mut human = launch.humans[0].clone();
        human.name = name.into();
        human.set_observer(observer);
        human
    };
    let users = ["Host", "Guest"].map(|name| wire::WatchedUser {
        name: name.into(),
        flags: 0,
        source_index: 0,
    });
    let followed = |host_plays: bool, guest_plays: bool| {
        followed_user(
            &users,
            &[human("Host", !host_plays), human("Guest", !guest_plays)],
        )
    };
    assert_eq!(followed(false, true), Some("Guest"));
    assert_eq!(followed(false, false), Some("Host"));
}

pub(super) fn control_service(
    match_id: Option<&str>,
) -> (LiveService, Receiver<http::Request>, Sender<http::Response>) {
    let (requests, input) = mpsc::channel();
    let (output, responses) = mpsc::channel();
    let mut service = LiveService::with_worker(
        "https://lobby.test".into(),
        "test-build".into(),
        Arc::new(AtomicBool::new(false)),
        requests,
        responses,
    );
    service.next_request = 5;
    service.match_id = match_id.map(str::to_owned);
    (service, input, output)
}

#[test]
fn a_stale_or_repeated_watch_grant_preserves_the_current_watch() {
    let (mut service, input, _output) = control_service(None);
    let current = "11111111-1111-1111-1111-111111111111";
    let old = "22222222-2222-2222-2222-222222222222";
    service.watching = Some(Watching {
        match_id: current.into(),
        start: None,
    });
    service
        .receive_watch_start(old, false, || panic!("stale grant"))
        .unwrap();
    assert!(
        matches!(input.try_recv(), Ok(http::Request::Command { operation: "unwatch", payload, .. })
        if payload == json!({"match_id": old}))
    );
    service
        .receive_watch_start(current, false, || panic!("duplicate"))
        .unwrap();
    assert!(input.try_recv().is_err());
    assert_eq!(service.watching.as_ref().unwrap().match_id, current);
}

/// A lobby from before the Ranked game choice refuses the field, so a
/// ticked box sends none.
#[test]
fn only_an_unranked_room_sends_ranked() {
    let channel = crate::ui::wol_lobby::WolChannel::default();
    assert_eq!(
        create_payload(channel.clone(), "k".into(), true).get("ranked"),
        None
    );
    assert_eq!(
        create_payload(channel, "k".into(), false)["ranked"],
        json!(false)
    );
}

fn start_waiting_until(deadline: Instant, relay_acknowledged: bool) -> PendingStart {
    PendingStart {
        match_id: "m".into(),
        host_name: "Host".into(),
        transport: None,
        deadline,
        relay_acknowledged,
        relay_reported: false,
        probes_started: false,
        latencies_reported: false,
        began: false,
        resume_pings: None,
        report: None,
    }
}

#[test]
fn relay_connection_and_peer_timing_have_separate_deadlines() {
    use crate::net::reliable::{LanConnections, RetryTiming};
    use crate::net::udp::UdpBindConfig;

    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    for spawned in [false, true] {
        let (mut service, _input, _output) = control_service(None);
        if spawned {
            service.configure_spawned(
                false,
                Duration::from_secs(60),
                "Player".into(),
                false,
                false,
                "m",
            );
        }
        let local = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
        let transport = LanUdpTransport::bind(
            UdpBindConfig {
                primary: local,
                alternate: local,
            },
            LanConnections::new(Default::default(), RetryTiming::LAN_GUEST_COMPLETED_GLOBAL),
        )
        .unwrap();
        service.begin_pending_start("m".into(), "Host".into(), transport, None, start);
        assert_eq!(service.expired_admission(at(30)), None);
        assert_eq!(service.expired_admission(at(59)), None);
        assert_eq!(
            service.expired_admission(at(60)),
            Some("VERA:StartRelayNotReached")
        );

        service.acknowledge_pending_relay();
        assert!(service.start_confirmed_needs_probes("m").unwrap());
        service.mark_pending_probes_started(at(59));
        assert!(!service.start_confirmed_needs_probes("m").unwrap());
        assert_eq!(service.expired_admission(at(88)), None);
        assert_eq!(
            service.expired_admission(at(89)),
            Some("VERA:StartLatencyCheckFailed")
        );
    }
}

/// A start right after a failed one waits for that one's departure, with its
/// own connection to the relay kept up meanwhile.
#[test]
fn the_next_start_waits_for_the_last_ones_departure() {
    use crate::net::reliable::{LanConnections, RetryTiming};
    use crate::net::udp::{UdpBindConfig, test_support::ServedRelay};

    let mut relay = ServedRelay::new();
    let local = SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
    let mut transport = LanUdpTransport::bind(
        UdpBindConfig {
            primary: local,
            alternate: local,
        },
        LanConnections::new(Default::default(), RetryTiming::LAN_GUEST_COMPLETED_GLOBAL),
    )
    .unwrap();
    relay.invite(&mut transport, 0);
    let (mut service, _input, _output) = control_service(None);
    service.begin_pending_start("m".into(), "Host".into(), transport, None, Instant::now());
    for tick in 0..100 {
        assert!(service.take_ready_pending_relay(tick, true).is_none());
        relay.serve();
    }
    let (transport, host) = service
        .take_ready_pending_relay(100, false)
        .expect("the relay let it in long ago");
    assert!(transport.relay_ready());
    assert_eq!(host, "Host");
}

/// A start that runs out says whose game it waited on: one whose own
/// relay answered used to read that it could not connect.
#[test]
fn an_expired_start_says_whose_game_could_not_reach_the_relay() {
    let (mut service, input, _output) = control_service(None);
    let now = Instant::now();
    let expired = now + service.relay_timeout();
    service.pending = Some(start_waiting_until(expired, false));
    assert_eq!(service.expired_admission(now), None);
    assert_eq!(
        service.expired_admission(expired),
        Some("VERA:StartRelayNotReached")
    );
    service.pending = Some(start_waiting_until(expired, true));
    service.send_report("relay_ready", json!({"match_id":"m"}), now);
    assert_eq!(
        service.expired_admission(expired),
        Some("VERA:StartLobbyBusy"),
        "the lobby never took its relay_ready"
    );
    let Ok(http::Request::Command { id, .. }) = input.try_recv() else {
        panic!("relay_ready");
    };
    service.report_completed(id);
    assert_eq!(
        service.expired_admission(expired),
        Some("VERA:StartRelayNotReachedByOther")
    );
    service.pending.as_mut().unwrap().probes_started = true;
    assert_eq!(
        service.expired_admission(expired),
        Some("VERA:StartLatencyCheckFailed")
    );
}

/// The lobby's reasons for refusing a start show as their own lines; one
/// this game does not know keeps the general line. The fixture lists the
/// reasons the lobby sends.
#[test]
fn a_refused_start_shows_the_lobbys_reason() {
    let (mut service, _input, _output) = control_service(None);
    let relay = "A player could not connect to the gameplay relay.";
    assert_eq!(
        service.start_rejected_line("A player left before the game started."),
        "VERA:StartPlayerLeft"
    );
    assert_eq!(
        service.start_rejected_line(relay),
        "VERA:StartRefusedConnection",
        "no start pending here"
    );
    service.pending = Some(start_waiting_until(Instant::now(), true));
    let messages =
        &crate::test_fixture::json("tests/fixtures/lobby/start_rejected.json")["messages"];
    for message in messages.as_array().unwrap() {
        let message = message.as_str().unwrap();
        assert_ne!(
            service.start_rejected_line(message),
            "VERA:StartRefusedConnection",
            "{message}"
        );
    }
    assert_eq!(
        service.start_rejected_line("A player cancelled the game start."),
        "VERA:StartPlayerCancelled"
    );
    assert_eq!(
        service.start_rejected_line("A player could not complete the peer latency check."),
        "VERA:StartLatencyCheckFailed"
    );
    assert_eq!(
        service.start_rejected_line(relay),
        "VERA:StartRelayNotReached",
        "the lobby never took its relay_ready"
    );
    service.pending.as_mut().unwrap().relay_reported = true;
    assert_eq!(
        service.start_rejected_line(relay),
        "VERA:StartRelayNotReachedByOther"
    );
    assert_eq!(
        service.start_rejected_line("A newer reason."),
        "VERA:StartRefusedConnection"
    );
    // The names a timed-out start's `start_rejected` carries, as
    // `service.js` sends them; a released lobby sends none.
    let names = serde_json::json!({"message": relay, "phrases": [{"key": "StartNotConnected",
        "values": {"names": {"and": ["Alex", "Sam"]}, "count": 2}}]});
    assert_eq!(
        lobby_names(&names).as_deref(),
        Some("Alex and Sam did not connect to the game server in time, so the game did not start.")
    );
    assert_eq!(lobby_names(&serde_json::json!({"message": relay})), None);
    for key in [
        "VERA:StartRelayNotReached",
        "VERA:StartRelayNotReachedByOther",
        "VERA:StartLatencyCheckFailed",
        "VERA:StartPlayerLeft",
        "VERA:StartPlayerCancelled",
    ] {
        assert!(crate::i18n::find(key).is_some(), "{key}");
    }
}

#[test]
fn temporary_room_publication_failures_retry_the_same_seats_until_acknowledged() {
    let (mut service, input, _) = control_service(None);
    let options: wire::Options = serde_json::from_value(
        crate::test_fixture::json("tests/fixtures/lobby/options.json")["rooms"]["cooperative"]
            .clone(),
    )
    .unwrap();
    let receive = || {
        let http::Request::Command {
            id,
            operation: "options",
            payload,
        } = input.try_recv().unwrap()
        else {
            panic!("expected room options")
        };
        (id, payload)
    };
    let now = Instant::now();
    service.publish_room_options(options.clone());
    let original = receive();
    assert!(service.note_room_options_failure(original.0, http::CommandFailure::Retryable, now));
    service.poll_room_options(now + Duration::from_secs(1));
    assert!(input.try_recv().is_err());
    service.poll_room_options(now + Duration::from_secs(2));
    assert_eq!(receive(), original);
    assert!(service.note_room_options_failure(
        original.0,
        http::CommandFailure::Retryable,
        now + Duration::from_secs(2)
    ));
    service.poll_room_options(now + Duration::from_secs(5));
    assert!(input.try_recv().is_err());
    service.poll_room_options(now + Duration::from_secs(6));
    assert_eq!(receive(), original);
    assert!(
        service
            .complete_room_publication(original.0, &MatchSession::default())
            .is_none()
    );
    service.poll_room_options(now + Duration::from_secs(90));
    assert!(input.try_recv().is_err());

    service.publish_room_options(options.clone());
    let superseded = receive();
    assert!(service.note_room_options_failure(superseded.0, http::CommandFailure::Retryable, now));
    let mut changed = options.clone();
    changed.launch.options.short_game = !changed.launch.options.short_game;
    service.publish_room_options(changed);
    let latest = receive();
    assert_ne!(superseded, latest);
    assert!(
        service
            .complete_room_publication(superseded.0, &MatchSession::default())
            .is_none()
    );
    assert!(service.is_room_publication(latest.0));
    service.poll_room_options(now + Duration::from_secs(90));
    assert!(input.try_recv().is_err());
    assert!(service.note_room_options_failure(latest.0, http::CommandFailure::Retryable, now));
    assert!(!service.note_room_options_failure(
        latest.0,
        http::CommandFailure::InvalidOptions,
        now
    ));
    service.poll_room_options(now + Duration::from_secs(90));
    assert!(input.try_recv().is_err());
    service.publish_room_options(options);
    let leaving = receive();
    assert!(service.note_room_options_failure(leaving.0, http::CommandFailure::Retryable, now));
    service.room.stop_waiting();
    service.poll_room_options(now + Duration::from_secs(90));
    assert!(input.try_recv().is_err());
}

#[test]
fn a_legacy_reply_can_only_retry_its_unchanged_publication_once() {
    let (mut service, input, _) = control_service(None);
    let options: wire::Options = serde_json::from_value(
        crate::test_fixture::json("tests/fixtures/lobby/options.json")["rooms"]["cooperative"]
            .clone(),
    )
    .unwrap();
    let publish = |service: &mut LiveService| {
        service.publish_room_options(options.clone());
        let http::Request::Command { id, payload, .. } = input.try_recv().unwrap() else {
            panic!("expected the room options");
        };
        (id, payload["options"].clone())
    };
    let (old, _) = publish(&mut service);
    let (latest, sent) = publish(&mut service);
    assert!(!service.take_legacy_refusal(old, false, || Some(sent.clone())));
    assert!(!service.take_legacy_refusal(latest, true, || Some(sent.clone())));
    let (edited, mut other) = publish(&mut service);
    other["launch"]["options"]["short_game"] = json!(!options.launch.options.short_game);
    assert!(!service.take_legacy_refusal(edited, false, || Some(other)));
    let (unchanged, sent) = publish(&mut service);
    assert!(service.take_legacy_refusal(unchanged, false, || Some(sent.clone())));
    assert!(!service.take_legacy_refusal(unchanged, false, || Some(sent)));
}

#[test]
fn host_options_need_one_map_start_per_playing_team() {
    let cases = crate::test_fixture::json("tests/fixtures/lobby/options.json");
    let mut room: wire::Options =
        serde_json::from_value(cases["rooms"]["fifteen_teams_of_thirty"].clone()).unwrap();
    assert!(check_map_capacity(&room).is_ok());
    room.map_metadata.player_capacity = 14;
    assert_eq!(check_map_capacity(&room).unwrap_err().0, 14);
}

/// A launcher's own game service hears with the result whether every opponent
/// left (docs/en/spawn.md). If it refuses that field, the finish goes again
/// without it, under the same request ID, and keeps the rest.
#[test]
fn a_launchers_game_finishes_again_without_what_its_service_refuses() {
    let (mut service, _input, _output) = control_service(Some("m"));
    service.spawned = true;
    service.vera_lobby = false;
    service.finish_result = Some("won");
    service.finish_opponents_left = true;
    service.network_quality = Some(json!({"frames": 1}));
    let now = Instant::now();
    service.begin_finish(now);
    let sent = |service: &LiveService| {
        let finish = service.finishing.as_ref().expect("a finish");
        (finish.request_id, finish.payload.clone())
    };
    let (id, payload) = sent(&service);
    assert_eq!(
        payload,
        json!({"match_id": "m", "network_quality": {"frames": 1}, "result": "won",
               "opponents_left": true})
    );
    assert!(!service.finish_failed(id, http::CommandFailure::Rejected(0x8000_4005), now));
    assert_eq!(
        sent(&service),
        (
            id,
            json!({"match_id": "m", "network_quality": {"frames": 1}, "result": "won"})
        )
    );
}

/// A launcher's game in a room of VERA's lobby sends its network report with
/// its `finish`. A launcher's own game service never asked for that and takes
/// `opponents_left`, which the lobby refuses. A start cancelled before the map
/// loads has no report to send, and a watched match no `finish`.
#[test]
fn a_launchers_game_sends_the_lobby_its_network_report() {
    use super::match_start::begin_spawned_exit_cleanup;
    use crate::app::external_launch::ExternalMatchResult;

    let now = Instant::now();
    let report = json!({"played_seconds": 60.0});
    let ended = |room: bool, watch: bool, played: bool| {
        let (mut service, _input, _output) = control_service(None);
        service.configure_spawned(true, RELAY_TIMEOUT, "Player".into(), watch, room, "m");
        if played && !watch {
            service.hold_match(Some("m".into()));
        } else if !watch {
            service.pending = Some(start_waiting_until(now, false));
        }
        service.keep_network_report(report.clone());
        begin_spawned_exit_cleanup(&mut service, ExternalMatchResult::Won, true, now);
        service
    };
    let sent = |service: &LiveService| {
        service
            .finishing
            .as_ref()
            .map(|finish| finish.payload.clone())
    };

    // It holds nothing the lobby refuses, so it need not go twice.
    let mut service = ended(true, false, true);
    assert_eq!(
        sent(&service),
        Some(
            json!({"match_id": "m", "back_to_room": true, "result": "won", "network_quality": report})
        )
    );
    // One report belongs to one match, also when its session ends first.
    let id = service.finishing.as_ref().expect("a finish").request_id;
    service.finish_completed(id);
    service.hold_match(Some("next".into()));
    service.begin_finish(now);
    assert_eq!(sent(&service).expect("a finish")["network_quality"], Value::Null);
    service.clear_cleanup();
    service.hold_match(Some("lost".into()));
    service.keep_network_report(report.clone());
    service.clear_cleanup();
    service.hold_match(Some("later".into()));
    service.begin_finish(now);
    assert_eq!(sent(&service).expect("a finish")["network_quality"], Value::Null);

    let other_service = sent(&ended(false, false, true)).expect("a finish");
    assert_eq!(other_service["network_quality"], Value::Null);
    assert_eq!(other_service["opponents_left"], json!(true));
    let cancelled = sent(&ended(true, false, false)).expect("a finish");
    assert_eq!(cancelled["network_quality"], Value::Null);
    assert_eq!(sent(&ended(true, true, true)), None);
}

/// The note on a player's match follows it from its start to the lobby's
/// answer to its `finish`, also once the visit is closed.
#[test]
fn a_players_seat_lasts_from_the_start_to_the_answered_finish() {
    use match_exit::Stage;
    let now = Instant::now();
    let stage = |service: &LiveService| service.seat().map(|seat| seat.stage);
    let (mut service, _input, _output) = control_service(None);
    service.set_session_id("session".into());
    assert_eq!(stage(&service), None);
    service.pending = Some(start_waiting_until(now, false));
    let seat = service.seat().expect("a start");
    assert_eq!((seat.match_id, seat.session_id), ("m", "session"));
    assert_eq!(seat.lobby, service.lobby());
    assert_eq!(seat.stage, Stage::Start);
    service.hold_match(Some("m".into()));
    service.take_pending();
    assert_eq!(stage(&service), Some(Stage::Load));
    service.begin_finish(now);
    assert_eq!(stage(&service), Some(Stage::Over));
    let id = service.finishing().expect("a finish").request_id;
    service.finish_completed(id);
    assert_eq!(stage(&service), None);

    let (service, input, output) = control_service(Some("m"));
    let mut cleanup = OnlineCleanup::default();
    assert!(cleanup.seat().is_none());
    cleanup.retire(service, now);
    let seat = cleanup.seat().expect("a finish is owed");
    assert_eq!((seat.match_id, seat.stage), ("m", Stage::Over));
    let Ok(http::Request::Command {
        id,
        operation: "finish",
        ..
    }) = input.try_recv()
    else {
        panic!("a finish");
    };
    let operation = "finish";
    output
        .send(http::Response::CommandCompleted { id, operation })
        .unwrap();
    cleanup.poll(now);
    assert!(cleanup.seat().is_none());
}

/// A watched match is none of this player's, and one of a launcher's own game
/// service none of VERA's lobby.
#[test]
fn only_a_players_match_in_veras_lobby_has_a_seat() {
    let start = || Some(start_waiting_until(Instant::now(), false));
    for (watch, room) in [(true, true), (false, false)] {
        let (mut service, _input, _output) = control_service(None);
        service.configure_spawned(true, RELAY_TIMEOUT, "Player".into(), watch, room, "m");
        service.pending = start();
        assert!(service.seat().is_none());
        if !watch {
            service.hold_match(Some("m".into()));
            assert!(service.seat().is_none());
        }
    }
    let (mut service, _input, _output) = control_service(None);
    service.watching = Some(Watching {
        match_id: "m".into(),
        start: None,
    });
    service.pending = start();
    assert!(service.seat().is_none());
}

#[test]
fn the_lobby_hears_how_earlier_matches_ended() {
    use match_exit::{Ended, Exit, Stage};
    let exits = || {
        let exit = |match_id: &str, session_id: &str, ended, during| Exit {
            lobby: "https://lobby.test".into(),
            match_id: match_id.into(),
            session_id: session_id.into(),
            ended,
            during,
        };
        vec![
            exit("last", "Last", Ended::Crashed, Stage::Play),
            exit("first", "First", Ended::Stopped, Stage::Load),
        ]
    };
    let (mut service, input, _output) = control_service(None);
    service.tell_exits(exits());
    let sent = || match input.try_recv() {
        Ok(http::Request::Command {
            id,
            operation: "match_exit",
            payload,
        }) => (id, payload),
        _ => panic!("a match_exit"),
    };
    let (last, payload) = sent();
    assert_eq!(
        payload,
        json!({"match_id": "last", "session_id": "Last", "ended": "crashed", "during": "play"})
    );
    // One at a time.
    assert!(input.try_recv().is_err());
    assert_eq!(service.exit_told(last).as_deref(), Some("last"));
    assert_eq!(service.exit_told(last), None);
    let (first, payload) = sent();
    assert_eq!(
        payload,
        json!({"match_id": "first", "session_id": "First", "ended": "stopped", "during": "load"})
    );
    service.exit_refused(last);
    assert_eq!(service.exit_told(first).as_deref(), Some("first"));
    assert!(input.try_recv().is_err());

    // A lobby from before the command refuses it, and hears no more.
    service.tell_exits(exits());
    let (last, _) = sent();
    service.exit_refused(last);
    assert_eq!(service.exit_told(last), None);
    assert!(input.try_recv().is_err());

    // A launcher's own game service has no such command.
    let (mut service, input, _output) = control_service(None);
    service.configure_spawned(true, RELAY_TIMEOUT, "Player".into(), false, false, "m");
    service.tell_exits(exits());
    assert!(input.try_recv().is_err());
}

#[test]
fn a_launchers_game_with_back_to_room_keeps_back_to_room_across_retry() {
    let (mut service, _input, _output) = control_service(Some("m"));
    service.spawned = true;
    service.vera_lobby = false;
    service.back_to_room = true;
    service.finish_result = Some("won");
    service.finish_opponents_left = false;
    let now = Instant::now();
    service.begin_finish(now);
    let finish = service.finishing.as_ref().expect("a finish");
    let id = finish.request_id;
    assert_eq!(
        finish.payload,
        json!({"match_id": "m", "back_to_room": true, "result": "won", "opponents_left": false})
    );
    assert!(!service.finish_failed(id, http::CommandFailure::Rejected(0x8000_4005), now));
    let first_retry = service.finishing.as_ref().expect("retried finish");
    assert_eq!(
        first_retry.payload,
        json!({"match_id": "m", "back_to_room": true, "result": "won"})
    );
    assert_eq!(
        first_retry.next_attempt, now,
        "schema-adaptation retry after stripping opponents_left must run immediately without 2s backoff"
    );
    assert!(
        service.back_to_room,
        "spawned service keeps back_to_room so poll_spawned_exit never sends leave after finish"
    );
    // An older lobby that also refuses `back_to_room` strips it cleanly on the next retry
    // and returns true to signal that the room will not be kept.
    assert!(service.finish_failed(id, http::CommandFailure::Rejected(0x8000_4005), now));
    let second_retry = service.finishing.as_ref().expect("second retried finish");
    assert_eq!(
        second_retry.payload,
        json!({"match_id": "m", "result": "won"})
    );
    assert_eq!(second_retry.next_attempt, now);
}

#[test]
fn a_reopened_room_ends_the_match_without_the_reply_to_its_finish() {
    let now = Instant::now();
    let next = "11111111-1111-1111-1111-111111111111";
    let (mut service, _input, _output) = control_service(Some("last"));
    service.room_came_back();
    assert_eq!(service.match_id(), Some("last"), "no finish was sent");
    service.begin_finish(now);
    let id = service.finishing.as_ref().expect("a finish").request_id;
    service.room_came_back();
    assert_eq!(service.match_id(), None);
    // The room's next start is taken up, here to refuse it, not dropped.
    let start = json!({"match_id": next});
    assert!(service.receive_lobby_start(start, |_, _| Ok(())).is_err());
    assert_eq!(service.match_id(), Some(next));
    // The late answer to the old finish leaves the next match alone.
    service.finish_completed(id);
    assert!(!service.finish_failed(id, http::CommandFailure::AlreadyFinished, now));
    assert_eq!(service.match_id(), Some(next));

    // A launcher's game still waits for its answer.
    let (mut service, _input, _output) = control_service(Some("last"));
    service.spawned = true;
    service.begin_finish(now);
    service.room_came_back();
    assert_eq!(service.match_id(), Some("last"));
}

/// A start this game gives up ends for everyone by its `finish`. The lobby's
/// echo settles that `finish` without its reply, but only for the same start.
#[test]
fn a_start_this_game_gave_up_is_over_with_the_lobbys_echo() {
    let now = Instant::now();
    let (mut service, input, _output) = control_service(None);
    service.pending = Some(start_waiting_until(now, false));
    assert_eq!(
        service.pending_abort_match_id(false),
        None,
        "a Quick Match leaves instead"
    );
    let id = service.pending_abort_match_id(true).expect("the start");
    service.take_pending();
    service.give_up_start(id, now);
    assert!(matches!(input.try_recv(), Ok(http::Request::HoldMatch(Some(id))) if id == "m"));
    let Ok(http::Request::Command {
        id,
        operation: "finish",
        payload,
    }) = input.try_recv()
    else {
        panic!("a finish");
    };
    assert_eq!(payload, json!({"match_id": "m"}));
    assert_eq!(service.given_up_start(), Some("m"));
    assert!(service.giving_up_start());

    assert!(service.given_up_start_ended());
    assert!(!service.giving_up_start());
    assert_eq!(service.match_id(), None);
    assert!(!service.admission_blocked());
    assert!(!service.given_up_start_ended(), "it ends once");
    // The answers still on their way change nothing and need no line.
    service.hold_match(Some("next".into()));
    service.finish_completed(id);
    assert!(!service.finish_failed(id, http::CommandFailure::AlreadyFinished, now));
    assert_eq!(service.match_id(), Some("next"));

    // The lobby's answer to the `finish` is as good as its echo.
    let (mut service, _input, _output) = control_service(None);
    service.give_up_start("m".into(), now);
    let id = service.finishing().expect("a finish").request_id;
    assert!(!service.finish_failed(id, http::CommandFailure::Retryable, now));
    assert!(service.giving_up_start(), "a lost one goes again");
    service.finish_completed(id);
    assert!(!service.giving_up_start());

    // A launcher's game reports its failed start itself.
    let (mut service, _input, _output) = control_service(None);
    service.spawned = true;
    service.back_to_room = true;
    service.pending = Some(start_waiting_until(now, false));
    let id = service.pending_abort_match_id(false).expect("the start");
    service.give_up_start(id, now);
    assert!(service.finishing.is_some());
    assert!(!service.given_up_start_ended());
}

#[test]
fn retirement_finishes_the_match_and_logs_out_only_the_games_own_session() {
    let now = Instant::now();
    for spawned in [true, false] {
        let (mut service, input, output) = control_service(Some("match"));
        service.spawned = spawned;
        let stopping = service.stopping.clone();
        let mut cleanup = OnlineCleanup::default();
        cleanup.retire(service, now);
        let acknowledge = |expected: &str| {
            let Ok(http::Request::Command { id, operation, .. }) = input.try_recv() else {
                panic!("expected {expected}");
            };
            assert_eq!(operation, expected);
            assert!(!stopping.load(Ordering::Acquire));
            assert!(input.try_recv().is_err());
            output
                .send(http::Response::CommandCompleted { id, operation })
                .unwrap();
        };
        acknowledge("finish");
        cleanup.poll(now);
        assert!(matches!(
            input.try_recv(),
            Ok(http::Request::HoldMatch(None))
        ));
        if !spawned {
            acknowledge("logout");
            cleanup.poll(now);
        }
        assert!(stopping.load(Ordering::Acquire));
        assert!(input.try_recv().is_err());
        assert_eq!(cleanup.logout_acknowledged(), !spawned);
        drop(output);
        cleanup.poll(now);
        assert!(!cleanup.pending());
    }
}

#[test]
fn spawned_exit_cleanup_handles_rematch_pending_abort_resume_and_quick_match() {
    use crate::app::external_launch::ExternalMatchResult;
    use super::match_start::begin_spawned_exit_cleanup;

    let now = Instant::now();
    let pending = |match_id: &str, resume_pings: Option<Vec<i32>>| PendingStart {
        match_id: match_id.into(),
        host_name: "Host".into(),
        transport: None,
        deadline: now + Duration::from_secs(30),
        relay_acknowledged: false,
        relay_reported: false,
        probes_started: false,
        latencies_reported: false,
        began: false,
        resume_pings,
        report: None,
    };

    // 1. Admitted custom room match (`back_to_room=true`) sends finish with back_to_room and result.
    let (mut service, _in, _out) = control_service(Some("m-admitted"));
    service.spawned = true;
    service.back_to_room = true;
    begin_spawned_exit_cleanup(&mut service, ExternalMatchResult::Won, true, now);
    assert_eq!(
        service.finishing.as_ref().expect("finish").payload,
        json!({"match_id": "m-admitted", "back_to_room": true, "result": "won"})
    );
    assert!(service.leaving.is_none());

    // 2. Fresh custom room start failing/closing during admission aborts pending via finish without leave.
    let (mut service, _in, _out) = control_service(None);
    service.spawned = true;
    service.back_to_room = true;
    service.pending = Some(pending("m-pending", None));
    begin_spawned_exit_cleanup(&mut service, ExternalMatchResult::Quit, false, now);
    assert!(service.pending.is_none());
    assert_eq!(
        service.finishing.as_ref().expect("pending abort finish").payload,
        json!({"match_id": "m-pending", "back_to_room": true, "result": "quit"})
    );
    assert!(service.leaving.is_none());

    // 3. Resumed custom room start failing/closing during admission must NOT forfeit via finish or leave.
    let (mut service, _in, _out) = control_service(None);
    service.spawned = true;
    service.back_to_room = true;
    service.pending = Some(pending("m-resumed", Some(vec![24, 32])));
    begin_spawned_exit_cleanup(&mut service, ExternalMatchResult::Quit, false, now);
    assert!(service.pending.is_none());
    assert!(service.finishing.is_none());
    assert!(service.leaving.is_none());

    // One the player closes, who left that match for now, tells the lobby that they are away again.
    let (mut service, _in, _out) = control_service(None);
    service.spawned = true;
    service.back_to_room = true;
    service.pending = Some(pending("m-resumed", Some(vec![24, 32])));
    service.leave_for_now();
    begin_spawned_exit_cleanup(&mut service, ExternalMatchResult::Quit, false, now);
    let finish = service.finishing.as_ref().expect("away again");
    assert_eq!(
        finish.payload,
        json!({"match_id": "m-resumed", "back_to_room": true, "result": "quit", "can_return": true})
    );
    // A lobby from before players could return takes the rest.
    let id = finish.request_id;
    assert!(!service.finish_failed(id, http::CommandFailure::Rejected(0x8000_4005), now));
    assert_eq!(
        service.finishing.as_ref().expect("the same finish").payload,
        json!({"match_id": "m-resumed", "back_to_room": true, "result": "quit"})
    );

    // 4. Custom room after start_rejected (no match_id, no pending) exits without leaving the room.
    let (mut service, _in, _out) = control_service(None);
    service.spawned = true;
    service.back_to_room = true;
    begin_spawned_exit_cleanup(&mut service, ExternalMatchResult::Quit, false, now);
    assert!(service.finishing.is_none());
    assert!(service.leaving.is_none());

    // 5. Quick Match (`back_to_room=false`) failed admission sends leave.
    let (mut service, _in, _out) = control_service(None);
    service.spawned = true;
    service.back_to_room = false;
    begin_spawned_exit_cleanup(&mut service, ExternalMatchResult::Quit, false, now);
    assert!(service.finishing.is_none());
    assert!(service.leaving.is_some());

    // 6. Spawned watch sends neither finish nor leave.
    let (mut service, _in, _out) = control_service(Some("m-watch"));
    service.spawned = true;
    service.spawned_watch = Some("m-watch".into());
    service.was_spawned_watch = true;
    begin_spawned_exit_cleanup(&mut service, ExternalMatchResult::Quit, false, now);
    assert!(service.finishing.is_none());
    assert!(service.leaving.is_none());
}

#[test]
fn kicked_spawned_watcher_stops_polling_and_retires_cleanly() {
    let (mut service, input, _output) = control_service(None);
    service.configure_spawned(
        false,
        RELAY_TIMEOUT,
        "11111111-1111-1111-1111-111111111111".into(),
        true,
        true,
        "m-watch",
    );
    assert_eq!(service.relay_timeout(), Duration::from_secs(240));
    assert_eq!(service.spawned_watch(), Some("m-watch"));
    assert!(service.was_spawned_watch());

    // Receiving `watch_kicked` clears `spawned_watch` while retaining `was_spawned_watch`
    // and instructing the worker to stop polling `/v1/events`.
    service.clear_watching();
    assert_eq!(service.spawned_watch(), None);
    assert!(service.was_spawned_watch());
    assert!(matches!(input.try_recv(), Ok(http::Request::StopWatch)));

    // Even after `clear_watching()`, a kicked spawned watcher must never send
    // player commands (e.g., `leave` or `finish`).
    service.command("leave", json!({}));
    assert!(input.try_recv().is_err());

    // Retiring the kicked spawned watcher stops the worker immediately without
    // sending `finish`, `leave`, or `logout`.
    let stopping = Arc::clone(&service.stopping);
    let mut cleanup = OnlineCleanup::default();
    cleanup.retire(service, Instant::now());
    assert!(stopping.load(Ordering::Acquire));
    assert!(input.try_recv().is_err());
}

/// Only a game that played a match whose replay VERA's lobby asked for sends
/// it: no watcher, no launcher's own service and no game without an online match.
#[test]
fn only_a_player_of_a_lobby_match_sends_its_replay() {
    let replay = std::path::Path::new("replays/match.vrep");
    let shared = |change: fn(&mut LiveService), held: Option<&str>| {
        let (mut service, input, _output) = control_service(held);
        service.want_replay("m");
        change(&mut service);
        let begun = Instant::now();
        service.share_replay(replay);
        let request = input.try_recv().ok();
        assert_eq!(service.sharing_replay(begun), request.is_some());
        // A launcher waits for its next match, so a slow upload is given up.
        assert!(!service.sharing_replay(Instant::now() + REPLAY_EXIT_WAIT));
        let sent = matches!(&request, Some(http::Request::ShareReplay { match_id, path, .. })
            if Some(match_id.as_str()) == held && path == replay);
        assert_eq!(sent, request.is_some());
        // The upload is over once its request is gone.
        drop(request);
        assert!(!service.sharing_replay(begun));
        sent
    };
    assert!(shared(|_| {}, Some("m")));
    assert!(!shared(|_| {}, None));
    assert!(!shared(|service| service.replay_wanted = None, Some("m")));
    assert!(!shared(|service| service.want_replay("before"), Some("m")));
    assert!(!shared(|service| service.vera_lobby = false, Some("m")));
    assert!(!shared(|service| service.was_spawned_watch = true, Some("m")));
    let watch = |service: &mut LiveService| {
        service.watching = Some(Watching {
            match_id: "m".into(),
            start: None,
        });
    };
    assert!(!shared(watch, Some("m")));
}
