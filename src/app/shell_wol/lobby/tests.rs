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
fn shared_start_republishes_the_limit_when_an_opponent_seat_opens_or_closes() {
    use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
    use crate::app::match_runtime::session::{NetworkReturnContext, SeatPick};
    use crate::app::scenario_catalog::ScenarioCatalog;
    use crate::assets::asset_manager::MediaArchiveMode;
    use crate::skirmish_launch::LaunchStartPosition::{Auto, Position};

    let mut visit = WolVisit::open(false);
    let mut runner = new_runner(Runner::Lobby, false, false, Instant::now(), true);
    runner.current = Some(created_channel(
        "Host",
        false,
        false,
        1024,
        0,
        String::new(),
    ));
    visit.lobby = Some(runner);
    let runtime = MultiplayerShellRuntime::new_for_test_with_lan_ini(b"");
    let maps = Maps::new(ScenarioCatalog::from_records(Vec::new()), Vec::new());
    let assets = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
    let setup =
        &crate::test_fixture::json("tests/fixtures/lobby/options.json")["rooms"]["shared_campaign"];
    let launch: crate::skirmish_launch::SkirmishLaunchSession =
        serde_json::from_value(setup["launch"].clone()).unwrap();
    let mode = launch.mode.clone();
    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::Wol);
    session
        .accept_network_setup(launch, true, Some(7), true)
        .unwrap();
    session
        .select_network_map(mode, "Two.map".into(), 2)
        .unwrap();
    session.set_network_people_limit(4).unwrap();
    session.set_network_spectators(false).unwrap();
    for (pick, limit) in [(Auto, 2), (Position(0), 3), (Auto, 2)] {
        session
            .set_network_seat_picks(&[0, 1].map(|row| (row, SeatPick::Start(pick))))
            .unwrap();
        assert!(people_limit_changed(Some(&visit), &session));
        let updated =
            republish_channel(Some(&mut visit), &runtime, &maps, &session, &assets).unwrap();
        assert_eq!(updated.max_users, limit);
        assert!(!people_limit_changed(Some(&visit), &session));
    }
    session.set_network_spectators(true).unwrap();
    assert_eq!(session.network_people_capacity(), Some(4));
    let campaign = serde_json::from_value(setup["campaign"].clone()).unwrap();
    session.accept_campaign_room(Some(campaign), 2).unwrap();
    assert_eq!(session.network_people_capacity(), Some(2));
    session.accept_campaign_room(None, 2).unwrap();
    assert!(people_limit_changed(Some(&visit), &session));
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

#[test]
fn send_join_uses_only_visit_dialogs_and_strings() {
    let mut visit = WolVisit::open(false);
    let mut runner = new_runner(Runner::Lobby, false, false, Instant::now(), true);
    runner.shown = true;
    visit.lobby = Some(runner);
    let mut dialogs = DialogController::default();
    let strings = Strings::new(None);
    let game = created_channel("Host", false, false, 1024, 0, String::new());

    let slide = send_join(
        Some(&mut visit),
        &mut dialogs,
        &strings,
        game.clone(),
        "secret".into(),
        true,
        false,
    );
    assert!(matches!(slide, Some(WolSlide::LobbyHide)));
    let lobby = visit.lobby.as_ref().expect("lobby runner present");
    assert!(matches!(lobby.step, Step::JoiningGame { .. }));
    assert_eq!(
        lobby.pending.as_ref().map(|c| c.name.as_str()),
        Some("Host's_game")
    );
    assert!(matches!(
        visit.requests.as_slice(),
        [WolServiceRequest::JoinChannel { channel, key }]
            if channel.name == game.name && key == "secret"
    ));

    // Joining a chat lobby never hides the lobby dialog.
    visit.requests.clear();
    let chat = WolChannel {
        name: PUBLIC_LOBBY_NAME.into(),
        kind: 0,
        ..WolChannel::default()
    };
    let slide = send_join(
        Some(&mut visit),
        &mut dialogs,
        &strings,
        chat,
        String::new(),
        false,
        true,
    );
    assert!(slide.is_none());
    assert!(matches!(
        visit.lobby.as_ref().expect("lobby").step,
        Step::JoiningLobby { entry: true, .. }
    ));
}

#[test]
fn failed_wol_host_setup_queues_single_leave_before_lobby_reentry() {
    use crate::app::config::Config;
    use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
    use crate::app::frontend::online_owners::{MultiplayerSetupOwner, OnlineRoomPrefsOwner};
    use crate::app::frontend::shell_art::ShellArt;
    use crate::app::frontend::shell_chrome::ShellChromeOwner;
    use crate::app::frontend::shell_layout::ShellLayout;
    use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
    use crate::app::frontend::startup_options::ScreenSize;
    use crate::app::maps::Maps;
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext, SessionMode};
    use crate::app::match_runtime::sim_host::SimHost;
    use crate::app::process_assets::ProcessAssets;
    use crate::app::process_random::ProcessRandom;
    use crate::app::scenario_catalog::ScenarioCatalog;
    use crate::app::shell_route::ShellRoute;
    use crate::app::state::{PlatformState, PlatformWindow};
    use crate::assets::asset_manager::MediaArchiveMode;
    use crate::ui::game_screen::GameScreen;
    use crate::ui::skirmish_shell::SkirmishShellState;
    use winit::dpi::PhysicalSize;

    let mut visit = WolVisit::open(false);
    let mut runner = new_runner(Runner::Lobby, false, false, Instant::now(), true);
    runner.current = Some(created_channel("Host", false, false, 1024, 0, String::new()));
    visit.lobby = Some(runner);

    let platform = PlatformState::new(
        PlatformWindow::headless(PhysicalSize::new(1024, 768)),
        false,
        None,
        ScreenSize {
            width: 1024,
            height: 768,
        },
        "test",
        "test".into(),
    );
    let config = Config::new(None);
    let mut shell_art = ShellArt::new(None);
    let mut chrome = ShellChromeOwner::new(GameScreen::MainMenu, ShellRoute::Wol);
    let mut skirmish_shell_state = SkirmishShellState::default();
    let mut skirmish_aux = SkirmishAuxOwner::default();
    let mut multiplayer_shell_runtime = MultiplayerShellRuntime::new_for_test_with_lan_ini(b"");
    let room_prefs = OnlineRoomPrefsOwner::default();
    let mut lan = None;
    let mut multiplayer_setup = MultiplayerSetupOwner::default();
    let mut protocol = None;
    let mut dialogs = DialogController::default();
    let shell_layout = ShellLayout::default();
    let maps = Maps::new(ScenarioCatalog::from_records(Vec::new()), Vec::new());
    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::Wol);
    let sim_runtime = SimHost::without_drivers_for_test();
    let process_assets = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
    let mut random = ProcessRandom::new(1);

    let err = setup::open_host_setup(
        &platform,
        &config,
        &mut shell_art,
        &mut chrome,
        &mut skirmish_shell_state,
        &mut skirmish_aux,
        &mut multiplayer_shell_runtime,
        &room_prefs,
        &mut lan,
        &mut multiplayer_setup,
        &mut protocol,
        Some(&visit),
        &mut dialogs,
        &shell_layout,
        &maps,
        &mut session,
        SessionMode::Wol,
        &sim_runtime,
        &process_assets,
        &mut random,
        false,
    )
    .expect_err("empty map catalog must fail WOL host setup");
    assert!(err.wol());
    assert!(
        visit.requests.is_empty(),
        "open_host_setup must not queue a duplicate leave; caller owns cleanup"
    );

    // Caller runs single failure leave before lobby re-entry.
    host_setup_left(Some(&mut visit));
    request(
        Some(&mut visit),
        WolServiceRequest::ListChannels { kind: 0, flags: 0 },
    );
    assert!(matches!(
        visit.requests.as_slice(),
        [
            WolServiceRequest::LeaveChannel,
            WolServiceRequest::ListChannels { kind: 0, flags: 0 }
        ]
    ));
}

#[test]
fn failed_wol_guest_admission_returns_none_and_rejects_roster_without_setup() {
    use crate::app::config::Config;
    use crate::app::frontend::online_owners::{MultiplayerSetupOwner, OnlineRoomPrefsOwner};
    use crate::app::frontend::shell_art::ShellArt;
    use crate::app::frontend::shell_chrome::ShellChromeOwner;
    use crate::app::frontend::shell_layout::ShellLayout;
    use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
    use crate::app::frontend::startup_options::ScreenSize;
    use crate::app::maps::Maps;
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
    use crate::app::process_assets::ProcessAssets;
    use crate::app::scenario_catalog::ScenarioCatalog;
    use crate::app::shell_route::ShellRoute;
    use crate::app::state::{PlatformState, PlatformWindow};
    use crate::assets::asset_manager::MediaArchiveMode;
    use crate::ui::game_screen::GameScreen;
    use crate::ui::skirmish_shell::SkirmishShellState;
    use winit::dpi::PhysicalSize;

    let mut visit = WolVisit::open(false);
    let mut runner = new_runner(Runner::Lobby, false, false, Instant::now(), true);
    runner.current = Some(created_channel("Host", false, false, 1024, 0, String::new()));
    visit.lobby = Some(runner);

    let platform = PlatformState::new(
        PlatformWindow::headless(PhysicalSize::new(1024, 768)),
        false,
        None,
        ScreenSize {
            width: 1024,
            height: 768,
        },
        "test",
        "test".into(),
    );
    let config = Config::new(None);
    let mut shell_art = ShellArt::new(None);
    let mut chrome = ShellChromeOwner::new(GameScreen::MainMenu, ShellRoute::Wol);
    let mut skirmish_shell_state = SkirmishShellState::default();
    let mut multiplayer_shell_runtime = MultiplayerShellRuntime::new_for_test_with_lan_ini(b"");
    let room_prefs = OnlineRoomPrefsOwner::default();
    let mut lan = None;
    let mut multiplayer_setup = MultiplayerSetupOwner::default();
    let mut protocol = None;
    let mut dialogs = DialogController::default();
    let shell_layout = ShellLayout::default();
    let maps = Maps::new(ScenarioCatalog::from_records(Vec::new()), Vec::new());
    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::Wol);
    let process_assets = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
    let local = multiplayer_shell_runtime.local_participant();

    let result = setup::open_wol_joined_setup(
        &platform,
        &config,
        &mut shell_art,
        &mut chrome,
        &mut skirmish_shell_state,
        &mut multiplayer_shell_runtime,
        &room_prefs,
        &mut lan,
        &mut multiplayer_setup,
        &mut protocol,
        Some(&visit),
        &mut dialogs,
        &shell_layout,
        &maps,
        &mut session,
        &process_assets,
        local,
        Some(7),
    );
    assert_eq!(result, Err(None));
    assert!(protocol.is_none());
    // Even if a roster with an operator arrives without an admitted setup,
    // guest_users_listed must reject it rather than reporting join success.
    assert!(!setup::guest_users_listed(
        &mut protocol,
        &mut session,
        &[("Host".to_string(), true)],
    ));
}

#[test]
fn a_refused_locale_command_can_retry_before_an_older_reply_arrives() {
    let mut visit = WolVisit::open(false);
    visit.api = true;
    for (id, name) in [(40, "First"), (41, "Second")] {
        visit.queue_locale(name);
        visit.flush_locale_queue();
        visit.bind_locale_request(&[name.into()], id);
    }
    visit.requests.clear();
    visit.refuse_locale_request(41);
    visit.queue_locale("FIRST");
    visit.queue_locale("SECOND");
    visit.flush_locale_queue();
    assert_eq!(
        visit.requests,
        vec![WolServiceRequest::RequestLocales { names: vec!["SECOND".into()] }]
    );
    visit.bind_locale_request(&["SECOND".into()], 42);
    visit.finish_locale_batch();
    visit.refuse_locale_request(41);
    assert_eq!(visit.locale_in_flight_batches.front().unwrap().0, Some(42));
}

#[test]
fn a_profile_reply_does_not_release_an_unrelated_lobby_locale_request() {
    let mut visit = WolVisit::open(false);
    visit.api = true;
    visit.locales.insert("local".into(), 2);
    crate::app::shell_wol::service::send_locale(Some(&mut visit), "Local", 3);
    visit.queue_locale("Other");
    visit.flush_locale_queue();
    assert_eq!(visit.locale_in_flight_batches.len(), 2);
    visit.requests.clear();

    let strings = crate::app::strings::Strings::new(None);
    let account = crate::app::frontend::online_owners::WolAccountOwner::default();
    let _ = crate::app::shell_wol::persona::user_locales(
        Some(&mut visit), &account, None, &strings, Ok(vec![("Local".into(), 3)]),
    );
    visit.queue_locale("OTHER");
    visit.flush_locale_queue();
    assert!(visit.requests.is_empty());
    let _ = crate::app::shell_wol::persona::user_locales(
        Some(&mut visit), &account, None, &strings, Ok(Vec::new()),
    );
    visit.queue_locale("Other");
    visit.flush_locale_queue();
    assert_eq!(
        visit.requests,
        vec![WolServiceRequest::RequestLocales { names: vec!["Other".into()] }]
    );
}

#[test]
fn lobby_locale_queue_requests_listed_and_joined_users_in_batches_and_deduplicates() {
    let mut visit = WolVisit::open(false);
    visit.api = true;
    visit.locales.insert("knownuser".into(), 3);
    let globals = WolLobbyGlobals::default();

    // Build 22 listed users: 1 already known (different case), 1 duplicate,
    // and 21 distinct unknown users -> should emit 2 batches (20 + 1).
    let mut listed = vec![
        WolMember {
            name: "KnownUser".into(),
            ..WolMember::default()
        },
        WolMember {
            name: "Alpha".into(),
            ..WolMember::default()
        },
        WolMember {
            name: "alpha".into(),
            ..WolMember::default()
        },
    ];
    for i in 1..=20 {
        listed.push(WolMember {
            name: format!("Player{i}"),
            ..WolMember::default()
        });
    }

    request_listed(Some(&mut visit), &globals, &listed);
    let locale_batches: Vec<Vec<String>> = visit
        .requests
        .iter()
        .filter_map(|req| match req {
            WolServiceRequest::RequestLocales { names } => Some(names.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(locale_batches.len(), 2, "21 unknown users split into 20 + 1");
    assert_eq!(locale_batches[0].len(), 20);
    assert_eq!(locale_batches[0][0], "Alpha");
    assert_eq!(locale_batches[1], vec!["Player20".to_string()]);
    assert!(
        !locale_batches
            .iter()
            .flatten()
            .any(|n| n.eq_ignore_ascii_case("KnownUser")),
        "already-known locale must not be re-requested"
    );

    // Re-listing while in flight must not emit duplicate RequestLocales.
    visit.requests.clear();
    request_listed(Some(&mut visit), &globals, &listed);
    assert!(
        !visit
            .requests
            .iter()
            .any(|req| matches!(req, WolServiceRequest::RequestLocales { .. })),
        "in-flight users must not be re-requested"
    );

    // Receiving a partial UserLocales reply populates visit.locales for the
    // returned user and releases the entire front batch (including omitted
    // offline users) so they do not leak in flight.
    let strings = crate::app::strings::Strings::new(None);
    let account = crate::app::frontend::online_owners::WolAccountOwner::default();
    let _ = crate::app::shell_wol::persona::user_locales(
        Some(&mut visit),
        &account,
        None,
        &strings,
        Ok(vec![("Alpha".into(), 5)]),
    );
    assert!(locale_name(Some(&visit), &strings, "ALPHA").is_some());
    assert_eq!(visit.locale_in_flight_batches.len(), 1);
    // Player1 was omitted from batch 0, so it can now be re-queued; Alpha is known.
    visit.requests.clear();
    visit.queue_locale("Player1");
    visit.queue_locale("Alpha");
    visit.flush_locale_queue();
    assert_eq!(
        visit.requests,
        vec![WolServiceRequest::RequestLocales {
            names: vec!["Player1".into()]
        }]
    );

    // Failed UserLocales pops its batch, and clear_locale_queue resets all pending batches.
    let _ = crate::app::shell_wol::persona::user_locales(
        Some(&mut visit),
        &account,
        None,
        &strings,
        Err(0x8000_4005),
    );
    assert_eq!(visit.locale_in_flight_batches.len(), 1);
    visit.clear_locale_queue();
    assert!(visit.locale_in_flight_batches.is_empty());

    // Without a live WOLAPI object, queueing is a no-op.
    visit.api = false;
    visit.requests.clear();
    visit.queue_locale("Player20");
    visit.flush_locale_queue();
    assert!(visit.requests.is_empty());
}
