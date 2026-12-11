use super::*;

/// `0x0078F000` counts Open rows only within the setup's rows (one more
/// with the observer preference) but open observer rows anywhere.
#[test]
fn republished_limit_counts_open_rows_within_the_setup() {
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext, NetworkVacancy};
    let profile: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
        serde_json::from_value(profile["launch"].clone()).unwrap();
    launch.opponents.clear();
    launch.ai_player_count = 0;
    let mut guest = launch.local_player().clone();
    guest.name = "Guest".into();
    guest.raw_slot_index = Some(1);
    launch.humans.push(guest);
    launch.local_player_index = 1;
    let mut vacancies = [NetworkVacancy::Closed; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT];
    vacancies[2] = NetworkVacancy::Open;
    vacancies[3] = NetworkVacancy::Open;
    vacancies[5] = NetworkVacancy::OpenObserver;
    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::Wol);
    session
        .accept_network_setup(launch.clone(), false, None, false)
        .unwrap();
    session
        .accept_network_host_setup(launch, vacancies, 3, None, false)
        .unwrap();
    assert_eq!(session.network_setup_capacity(), Some(3));
    // Host, guest, row 2 and the observer row; row 3 is past the rows.
    assert_eq!(republished_limit(&session, false), Some(4));
    assert_eq!(republished_limit(&session, true), Some(5));
    assert_eq!(slot_ex_info(&session), (0, 0, 1));
}

#[test]
fn online_admission_matches_only_its_current_request_and_bounds_the_wait() {
    let now = Instant::now();
    let mut step = Step::JoiningGame { request: None };
    assert!(step.bind_online_request(7, now));
    assert!(step.accepts_online_result(7));
    assert_eq!(
        step.online_request().unwrap().deadline,
        now + Duration::from_secs(30)
    );
    assert!(step.bind_online_request(8, now));
    assert!(!step.accepts_online_result(7));
    assert!(step.accepts_online_result(8));
    assert!(step.take_leave_continuation().is_none());
    assert!(
        step.accepts_online_result(8),
        "late ChannelLeft must preserve a newer join"
    );
    *step.online_request_mut().unwrap() = None;
    assert!(!step.accepts_online_result(8));
    step = Step::Ready;
    assert!(!step.bind_online_request(9, now));
    // A watch's refusal or silence reaches its step the same way.
    step = Step::Watching {
        match_id: "match".into(),
        request: None,
    };
    assert!(step.bind_online_request(10, now));
    assert!(step.accepts_online_result(10));
}

/// VERA: a waited room missing from both lists, as while its next match
/// starts, is given up only once it has been missing for `NEXT_ROOM_GONE`.
#[test]
fn a_waited_room_is_given_up_only_after_missing_for_its_grace() {
    let waited = || NextRoom {
        id: "r1".into(),
        name: "Ann's game".into(),
        unseen_since: None,
    };
    let running = service::WolMatch {
        room_id: "r1".into(),
        ..Default::default()
    };
    let ms = Duration::from_millis;
    let start = Instant::now();
    let mut next = waited();
    assert!(next.still_there(&[], &[], start));
    assert!(next.still_there(&[], &[], start + NEXT_ROOM_GONE - ms(1)));
    assert!(!next.still_there(&[], &[], start + NEXT_ROOM_GONE));
    // Seen again, the room's grace starts over.
    let mut next = waited();
    assert!(next.still_there(&[], &[], start));
    let seen = start + NEXT_ROOM_GONE;
    assert!(next.still_there(&[], std::slice::from_ref(&running), seen));
    assert!(next.still_there(&[], &[], seen + ms(1)));
    assert!(next.still_there(&[], &[], seen + NEXT_ROOM_GONE));
    assert!(!next.still_there(&[], &[], seen + ms(1) + NEXT_ROOM_GONE));
}

#[test]
fn join_errors_follow_the_on_join_sink() {
    assert_eq!(join_error_reply(0x8004_006C, true), JoinErrorReply::Ignore);
    assert_eq!(
        join_error_reply(0x8004_0070, true),
        JoinErrorReply::Box {
            key: "TXT_GAME_CLOSED",
            close: false,
            forget: true,
            next_lobby: false
        }
    );
    assert_eq!(
        join_error_reply(0x8004_0071, true),
        JoinErrorReply::Box {
            key: "TXT_BADPASS",
            close: false,
            forget: false,
            next_lobby: false
        }
    );
    // A full channel ends the runner only when nothing was pending.
    for (pending, close) in [(true, false), (false, true)] {
        assert_eq!(
            join_error_reply(0x8004_006E, pending),
            JoinErrorReply::Box {
                key: "TXT_CHANNEL_FULL",
                close,
                forget: false,
                next_lobby: false
            }
        );
    }
    assert_eq!(
        join_error_reply(0x8004_0072, true),
        JoinErrorReply::Box {
            key: "TXT_JOINBAN",
            close: true,
            forget: false,
            next_lobby: true
        }
    );
    assert_eq!(
        join_error_reply(crate::app::services_protocol::KEPT_OUT_JOIN_ERROR, true),
        JoinErrorReply::Box {
            key: "TXT_JOINBAN",
            close: false,
            forget: false,
            next_lobby: false
        }
    );
    assert_eq!(join_error_reply(0x8000_4005, true), JoinErrorReply::Chat);
    assert_eq!(join_error_reply(0x8004_006D, false), JoinErrorReply::Chat);
}

#[test]
fn start_game_now_splits_users_by_their_first_two_squads() {
    let member = |name: &str, squad| WolMember {
        name: name.to_string(),
        squad,
        ..WolMember::default()
    };
    let members = [
        member("a", 0),
        member("b", 7),
        member("c", 9),
        member("d", 7),
        member("e", 11),
        member("f", 9),
    ];
    let mut channel = created_channel("Tester", true, false, 1024, 0, String::new());
    let terms = start_terms_for(&channel, &members);
    assert_eq!(terms.tournament, 2);
    assert_eq!(
        terms.squad_lists,
        [
            vec!["a".to_string(), "b".into(), "d".into()],
            vec!["c".to_string(), "f".into()]
        ]
    );
    // Outside a clan room the lists stay empty and the value is raw.
    channel.game_flags = 0;
    channel.tournament = 3;
    let terms = start_terms_for(&channel, &members);
    assert_eq!(terms.tournament, 3);
    assert!(terms.squad_lists.iter().all(Vec::is_empty));
}

#[test]
fn clan_start_needs_two_equal_squads_without_the_observer() {
    let member = |name: &str, squad| WolMember {
        name: name.to_string(),
        squad,
        ..WolMember::default()
    };
    let two = [member("a", 7), member("b", 9)];
    assert!(clan_split_even(&two, None));
    // An observer outside any squad is skipped by name, without case.
    let watched = [member("a", 7), member("Obs", 0), member("b", 9)];
    assert!(clan_split_even(&watched, Some("obs")));
    assert!(!clan_split_even(&watched, None));
    // One squad, a third squad, or uneven sides refuse the start.
    assert!(!clan_split_even(&[member("a", 7), member("b", 7)], None));
    assert!(!clan_split_even(
        &[member("a", 7), member("b", 9), member("c", 11)],
        None
    ));
    assert!(!clan_split_even(
        &[member("a", 7), member("b", 7), member("c", 9)],
        None
    ));
}

#[test]
fn the_created_record_carries_name_users_and_flags() {
    let channel = created_channel("Tester", false, false, 1024, 3, "25,7,0,0,1,x".into());
    assert_eq!(channel.name, "Tester's_game");
    assert_eq!((channel.kind, channel.max_users), (GAME_CHANNEL, 30));
    assert_eq!((channel.game_flags, channel.flags), (3, 0));
    assert_eq!(channel.ex_info, "25,7,0,0,1,x");
    let limited = created_channel("Tester", true, true, 800, 0, String::new());
    assert_eq!(limited.game_flags, GAME_CLAN | GAME_LIMIT_800);
    let limited = created_channel("Tester", false, true, 640, 1, String::new());
    assert_eq!(limited.game_flags, GAME_LIMIT_640 + 1);
    // A limited game's screen admission matches its bit.
    assert_eq!(
        created_channel("a", false, true, 800, 0, String::new()).screen_limit(),
        800
    );
    assert_eq!(
        created_channel("a", false, true, 640, 0, String::new()).screen_limit(),
        640
    );
}
