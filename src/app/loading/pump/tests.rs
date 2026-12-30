//! Loading request, phase, lease, failure and progress regressions.

use super::*;
use crate::skirmish_launch::{
    AiDifficulty, LaunchCountry, LaunchStartPosition, LaunchTeam, SkirmishAiSlot,
    SkirmishLaunchMode, SkirmishLaunchOptions, SkirmishLocalSlot,
};

pub(super) fn test_launch_session(country: LaunchCountry) -> SkirmishLaunchSession {
    SkirmishLaunchSession::from_rows(
        SkirmishLaunchMode {
            class: crate::skirmish_modes::MpModeClass::Battle,
            id: 1,
            ui_name_key: "GUI:Battle".to_string(),
            tooltip_key: "STT:ModeBattle".to_string(),
            override_file: "MPBattleMD.ini".to_string(),
            map_filter: "standard".to_string(),
            random_maps_allowed: true,
            allies_allowed: true,
            must_ally: false,
        },
        Some("mp01t4.map".to_string()),
        vec![crate::skirmish_launch::SkirmishHumanSlot {
            raw_slot_index: Some(0),
            name: "Player".to_string(),
            slot: SkirmishLocalSlot {
                country,
                country_random: false,
                color_index: 0,
                color_random: false,
                start_position: LaunchStartPosition::Position(0),
                team: LaunchTeam::None,
            },
            role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
        }],
        0,
        vec![SkirmishAiSlot {
            raw_slot_index: 1,
            country: LaunchCountry::Russia,
            country_random: false,
            color_index: 1,
            color_random: false,
            start_position: LaunchStartPosition::Position(1),
            team: LaunchTeam::None,
            difficulty: AiDifficulty::Easy,
        }],
        SkirmishLaunchOptions::default(),
    )
}

#[test]
fn replay_install_uses_recorded_rules_and_keeps_skirmish_map_construction() {
    use crate::rules::rule_policy::{BootstrapRuleProfile, RulePolicy};
    use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
    use crate::sim::scenario_session::{ExecutionTopology, ScenarioDescriptor, ScenarioGameMode};
    use crate::sim::world::Simulation;
    use crate::skirmish_modes::MpModeClass;

    let session = test_launch_session(LaunchCountry::America);
    let skirmish_rules = RulePolicy::stock_multiplayer();
    let install = |raw_mode, recorded_policy: Option<RulePolicy>, expected_construction| {
        let game_mode = ScenarioGameMode::from_game_mode(raw_mode);
        let mut launch = MatchLaunchDescriptor::from_resolved(session.clone()).unwrap();
        if let Some(policy) = recorded_policy {
            launch = launch.with_rule_policy(policy);
        }
        let startup = LoadingStartup::Replay {
            launch: Box::new(launch),
            local_map: "test.map".into(),
            saved_loads: 0,
            seed: crate::app::match_bootstrap::MatchSeed {
                value: 73,
                source: crate::app::match_bootstrap::MatchSeedSource::SavedScenario,
                seed_authority_certifying: false,
            },
            game_mode,
            native_id_prefix: Some(0),
            smudge_placement: crate::sim::smudge_grid::MapSmudgePlacement::LegacyReplay,
        };
        assert_eq!(
            startup.smudge_placement(),
            crate::sim::smudge_grid::MapSmudgePlacement::LegacyReplay
        );
        let construction_rules = startup
            .match_spec_for_construction(BootstrapRuleProfile::Multiplayer)
            .rules();
        assert_eq!(construction_rules, expected_construction);
        let mut sim = Simulation::from_descriptor(&ScenarioDescriptor {
            rule_policy: construction_rules,
            ..Default::default()
        });
        crate::app::loading::init::install_startup_session_mode(&mut sim, &startup);
        assert_eq!(sim.session().game_mode(), game_mode);
        assert_eq!(
            sim.session().execution_topology(),
            ExecutionTopology::LocalOffline
        );
        assert_eq!(
            sim.session().multiplayer_mode_class(),
            Some(MpModeClass::Battle)
        );
        sim.session().rule_policy()
    };
    assert_eq!(
        install(0, None, skirmish_rules),
        RulePolicy::stock_campaign()
    );
    assert_eq!(install(5, None, skirmish_rules), skirmish_rules);
    let custom_construction = skirmish_rules.with_uses_room_options(false);
    let custom_live = custom_construction.with_bootstrap(BootstrapRuleProfile::Campaign);
    assert_eq!(
        install(5, Some(custom_live), custom_construction),
        custom_live
    );
}

#[test]
fn authored_campaign_replay_uses_campaign_prefix_and_no_stock_seats() {
    use crate::app::loading::fresh_scenario::{FreshScenarioFamily, FreshStartupProvenance};
    use crate::app::match_bootstrap::{MatchSeed, MatchSeedSource};
    use crate::map::campaign_manifest::CampaignManifest;
    use crate::sim::scenario_bootstrap::AuthoredCampaignStart;
    use crate::sim::scenario_session::ScenarioGameMode;

    let dir =
        crate::map::source::test_support::TestDirectory::new("authored-campaign-replay-summary");
    let manifest_path = dir.path().join("campaign.ini");
    std::fs::write(
        &manifest_path,
        b"[Stage Opening]\nMap=open.map\n[Roles Opening]\nLead=Americans\nWing=Americans\n[Grants Opening]\nWing.Russians=UnitsOnly",
    ).unwrap();
    let manifest = CampaignManifest::load(&manifest_path).unwrap();
    let start =
        AuthoredCampaignStart::from_stage(&manifest.stages[0], 0, 2, Default::default()).unwrap();
    let policy = start.rule_policy();
    let logical_map = "campaigns/test/open.map";
    let local_map = dir
        .path()
        .join("relocated.map")
        .to_string_lossy()
        .into_owned();
    let startup = LoadingStartup::AuthoredCampaignReplay {
        start: Box::new(start),
        logical_map: logical_map.into(),
        local_map: local_map.clone(),
        map_sha256: crate::util::sha256::sha256_hex(b"campaign scenario fixture"),
        seed: MatchSeed {
            value: 31,
            source: MatchSeedSource::SavedScenario,
            seed_authority_certifying: false,
        },
        native_id_prefix: 15,
        smudge_placement: crate::sim::smudge_grid::MapSmudgePlacement::LegacyReplay,
        game_mode: ScenarioGameMode::Wol,
        game_speed: 4,
    };
    assert_eq!(
        startup.smudge_placement(),
        crate::sim::smudge_grid::MapSmudgePlacement::LegacyReplay
    );
    let source = crate::map::source::LoadedMapSource::Loose {
        cache_lease: Default::default(),
        path: local_map.clone().into(),
        payload_len: 32,
        source_sha256: crate::util::sha256::sha256_hex(b"campaign scenario fixture"),
    };
    let initial = MapLoadInitial::from_test_map_source(prefix_test_map(&[]), source);
    let context = FreshScenarioLoadContextDescriptor::admit(
        &startup,
        initial.map_data(),
        initial.map_source(),
        &mut None,
    )
    .unwrap();
    assert_eq!(context.family(), FreshScenarioFamily::Campaign);
    assert_eq!(context.startup_provenance(), FreshStartupProvenance::Replay);
    assert_eq!(context.match_seed(), 31);
    assert!(startup.launch_session().is_none());
    assert_eq!(startup.match_spec().rules(), policy);
    assert_eq!(startup.authored_campaign_speed(), Some(4));
    assert_eq!(startup.selected_map_file(), logical_map);
    assert_eq!(startup.physical_map_file(), local_map);
}

#[test]
fn shared_campaign_waits_for_both_players_without_constructing_skirmish_houses() {
    use crate::app::match_bootstrap::{PreparedCampaignStart, PreparedNetworkStartup};
    use crate::app::match_runtime::session::SessionMode;
    use crate::map::campaign_manifest::CampaignManifest;
    use crate::sim::scenario_bootstrap::AuthoredCampaignStart;

    let fixture =
        &crate::test_fixture::json("tests/fixtures/lobby/options.json")["rooms"]["shared_campaign"];
    let manifest =
        CampaignManifest::read("campaign.ini", &b"[Stage M0]\nMap=Mission.map\n"[..]).unwrap();
    for (mode, local) in [
        (SessionMode::Lan, 0),
        (SessionMode::Lan, 1),
        (SessionMode::Wol, 1),
    ] {
        let mut launch: SkirmishLaunchSession =
            serde_json::from_value(fixture["launch"].clone()).unwrap();
        launch.local_player_index = local;
        let name = launch.local_player().name.clone();
        let start = PreparedCampaignStart {
            authored: AuthoredCampaignStart::for_players(
                &manifest.stages[0],
                0,
                1,
                Default::default(),
                2,
            )
            .unwrap(),
            primary_houses: vec!["Blue".into(), "Blue".into()],
            map_name: "Mission.map".into(),
            map_source: crate::map::source::LoadedMapSource::LegacyFallback {
                label: "Mission.map".into(),
            },
            map_effective_digest: "a".repeat(64),
            local_source: Some(local as i8),
            game_speed: 3,
        };
        let network =
            PreparedNetworkStartup::new(launch, 19, mode, local == 0, 3, Default::default())
                .with_campaign(start);
        let startup = LoadingStartup::Network(std::sync::Arc::new(network));
        assert!(startup.launch_session().is_none());
        let loading = LoadingSession::from_request(LoadingRequest::network(startup));
        let mut screen = loading.native.expect("campaign needs network progress");
        let rows = &mut screen.progress_row;
        assert_eq!(rows.participants.len(), 2);
        assert_eq!(rows.local_player_index, local);
        assert_eq!(rows.participants[local].label, name);
        screen.progress.advance_progress(100);
        assert_eq!(rows.incomplete_remote_indices(), [1 - local]);
        assert_eq!(rows.total_fraction(&screen.progress), 0.5);
        assert!(rows.update_remote_progress(1 - local, 100));
        assert_eq!(rows.total_fraction(&screen.progress), 1.0);
    }
}

/// The load of a LAN match on `mp01t4.map`, as its host admits it.
fn network_load(session: &mut crate::app::match_runtime::session::MatchSession) -> LoadingSession {
    session.enter_network(crate::app::match_runtime::session::NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(
            test_launch_session(LaunchCountry::America),
            true,
            Some(7),
            false,
        )
        .unwrap();
    session.set_network_start_seed(77).unwrap();
    session.prepare_network_timing(2, || 0).unwrap();
    let startup = session.freeze_network_start(77, None).unwrap();
    LoadingSession::from_request(LoadingRequest::network(startup))
}

#[test]
fn failed_network_load_retries_its_shell_without_installing_an_offline_fallback() {
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext, SessionMode};
    let mut session = MatchSession::default();
    let loading = network_load(&mut session);
    assert_eq!(
        loading.failure_policy(),
        LoadingFailurePolicy::RetryNetworkShell
    );
    assert_eq!(
        session.return_to_network_lobby(),
        Some(NetworkReturnContext::LanLobby)
    );
    assert_eq!(session.shell_mode(), Some(SessionMode::Lan));
    assert!(session.network_setup().is_none());
}

/// `outcome.failure` of the report on a load that failed, if it has one.
fn reported(report: Option<NetworkQualityReport>) -> Option<serde_json::Value> {
    let report = serde_json::to_value(report?).unwrap();
    Some(report["outcome"]["failure"].clone())
}

/// The lobby hears which part of a match failed to load.
#[test]
fn a_failed_network_load_names_its_part() {
    let load = |files: &[(&str, &[u8])]| {
        let folder = crate::map::source::test_support::TestDirectory::new("failed-network-load");
        for (name, bytes) in files {
            folder.write(name, bytes);
        }
        let mut assets = crate::app::process_assets::ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        );
        assets.return_from_loading(AssetManager::from_loose_root_for_test(folder.path()));
        let session = network_load(&mut Default::default());
        let policy = session.failure_policy();
        let error = prepare_loading_session(
            &mut assets,
            &mut test_audio(),
            &mut Default::default(),
            None,
            session,
            true,
            Some(folder.path().to_owned()),
            None,
        )
        .err()
        .expect("this match cannot load");
        assert!(assets.is_available() && !assets.is_leased());
        reported(failed_load_report(policy, &error, true, false)).expect("the lobby hears of it")
    };
    let rules: (&str, &[u8]) = ("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
    let art: (&str, &[u8]) = ("artmd.ini", b"[Movies]\n");
    assert_eq!(load(&[]), "load_rules");
    assert_eq!(load(&[rules, art]), "load_map");
    assert_eq!(load(&[rules, art, ("mp01t4.map", b"no map")]), "load_map");
}

/// Nothing failed here when the lobby ended the start, which it knows. That
/// another player gave it up is news to it. A match without a lobby has
/// nobody to tell.
#[test]
fn only_a_match_that_failed_here_is_reported() {
    use LoadingFailurePolicy::*;
    let error = || anyhow::anyhow!("anything");
    let heard = |policy, error: anyhow::Error, notify| {
        reported(failed_load_report(policy, &error, notify, false))
    };
    assert_eq!(heard(RetryNetworkShell, error(), false), None);
    assert_eq!(
        heard(RetryNetworkShell, error(), true),
        Some("load_other".into())
    );
    // These have a line of their own that tells the player.
    for (part, word) in [
        (LoadPart::Network, "load_network"),
        (LoadPart::Players, "start_cancelled"),
    ] {
        assert_eq!(
            heard(RetryNetworkShell, part.failed(error()), false),
            Some(word.into())
        );
    }
    for policy in [
        ReportNativeFailure,
        RetryCampaignShell,
        InstallGenericFallback,
    ] {
        assert_eq!(heard(policy, LoadPart::Map.failed(error()), true), None);
    }
}

/// The others may have played on for long: this game could not come back.
#[test]
fn a_match_this_game_came_back_to_had_started() {
    let started = |returning| {
        let policy = LoadingFailurePolicy::RetryNetworkShell;
        let error = LoadPart::Network.failed(anyhow::anyhow!("anything"));
        let report = failed_load_report(policy, &error, true, returning).unwrap();
        serde_json::to_value(report).unwrap()["outcome"]["started"].clone()
    };
    assert_eq!((started(false), started(true)), (false.into(), true.into()));
}

/// A launcher takes a failed launch for a fault of this game. A start that
/// another player ended is none: it ends as one that the relay calls off.
#[test]
fn a_start_another_player_ended_is_no_failed_launch() {
    use crate::app::external_launch::{
        ExternalLaunch, ExternalLaunchProgress, ExternalMatchResult,
    };
    let error = |part: LoadPart| part.failed(anyhow::anyhow!("anything"));
    let launched = |part| {
        let mut launch = ExternalLaunch::default();
        launch.begin(ExternalLaunchProgress::default());
        record_failed_load(&mut launch, &error(part), || "it did not load".into());
        let report = crate::app::App::external_launch_report(Some(&launch), None, None, None);
        (report.result, report.exit_code, report.reason)
    };
    assert_eq!(launched(LoadPart::Players), ("disconnected", 13, None));
    assert_eq!(
        launched(LoadPart::Sidebar),
        ("failed", 1, Some("it did not load".into()))
    );

    // A match from the game's own menus tells only the lobby its result.
    let mut own = ExternalLaunch::default();
    record_failed_load(&mut own, &error(LoadPart::Sidebar), || unreachable!());
    assert_eq!((own.result(), own.error()), (None, None));
    record_failed_load(&mut own, &error(LoadPart::Players), || unreachable!());
    assert_eq!(own.result(), Some(ExternalMatchResult::Disconnected));
    assert_eq!(own.error(), None);
}

/// This game as a player of an online match that a local relay has let in.
fn online_player() -> (MatchSession, Option<LanService>) {
    use crate::app::match_runtime::session::NetworkReturnContext;
    use crate::net::reliable::{LanConnectionConfig, LanConnections, RetryTiming};
    use crate::net::udp::test_support::ServedRelay;
    use crate::net::udp::{LanUdpTransport, UdpBindConfig, relay_peer_endpoint};

    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::Wol);
    let launch = test_launch_session(LaunchCountry::America);
    session
        .accept_network_setup(launch, true, None, false)
        .unwrap();
    session
        .bind_network_endpoint("Player", relay_peer_endpoint(0).unwrap())
        .unwrap();

    let bind = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0));
    let mut transport = LanUdpTransport::bind(
        UdpBindConfig {
            primary: bind,
            alternate: bind,
        },
        LanConnections::new(
            LanConnectionConfig::default(),
            RetryTiming::LAN_GUEST_COMPLETED_GLOBAL,
        ),
    )
    .unwrap();
    let mut relay = ServedRelay::new();
    relay.invite(&mut transport, 0);
    let mut tick = 0;
    while !transport.relay_ready() {
        assert!(tick < 100, "the relay did not let the player in");
        transport.service(tick);
        relay.serve();
        tick += 1;
    }
    let mut service = None;
    crate::app::lan_service::install_online_transport(
        &mut service,
        None,
        &mut session,
        transport,
        "Player",
        "test".into(),
    )
    .unwrap();
    (session, service)
}

/// An online match that this game cannot start or install
/// ([`give_up_start`]) or load ([`give_up_load`]) leaves its relay, so nobody
/// waits for it. A player who can still come back keeps the seat.
#[test]
fn a_match_that_fails_here_leaves_its_relay_unless_the_player_can_come_back() {
    use crate::app::lan_service::{mark_online_restore, online_retirement_pending};
    use LoadingFailurePolicy::*;

    let error = || anyhow::anyhow!("anything");
    let leaves = |returning: bool, fail: &dyn Fn(Option<&mut LanService>, &MatchSession)| {
        let (session, mut service) = online_player();
        if returning {
            mark_online_restore(service.as_mut()).unwrap();
        }
        assert!(!online_retirement_pending(service.as_ref()));
        fail(service.as_mut(), &session);
        online_retirement_pending(service.as_ref())
    };
    for (gpu_lost, returning) in [(false, false), (true, false), (false, true)] {
        let gone = !gpu_lost && !returning;
        let start = leaves(returning, &|service, session| {
            give_up_start(gpu_lost, service, session, None, &error());
        });
        assert_eq!(start, gone, "start: {gpu_lost} {returning}");
        // A cancelled load, which shows no box of its own, leaves as well.
        for notify in [true, false] {
            let load = leaves(returning, &|service, session| {
                let policy = RetryNetworkShell;
                give_up_load(gpu_lost, service, session, None, policy, &error(), notify);
            });
            assert_eq!(load, gone, "load: {gpu_lost} {returning} {notify}");
        }
    }
    for policy in [
        ReportNativeFailure,
        RetryCampaignShell,
        InstallGenericFallback,
    ] {
        assert!(!leaves(false, &|service, session| {
            give_up_load(false, service, session, None, policy, &error(), true);
        }));
    }
}

/// The lobby's tests read this file: it takes and names every one of these.
#[test]
fn the_lobby_knows_every_word_for_what_failed_here() {
    use crate::app::shell_wol::live_service::http::session_id;
    use crate::util::match_exit::{Ended, Stage};
    // No session's: a bearer is 32 random bytes.
    let token = &"A".repeat(43);
    let of = |error: &anyhow::Error| {
        failed_load_report(LoadingFailurePolicy::RetryNetworkShell, error, true, false).unwrap()
    };
    let error = || anyhow::anyhow!("anything");
    let mut report = serde_json::to_value(of(&LoadPart::Map.failed(error()))).unwrap();
    report["platform"] = "linux-x64".into();
    let mut failures: Vec<_> = LoadPart::ALL
        .into_iter()
        .map(|part| reported(Some(of(&part.failed(error())))).unwrap())
        .collect();
    failures.push(reported(Some(of(&error()))).unwrap());
    failures.push(GRAPHICS_LOST.into());
    crate::test_fixture::assert_sent_json(
        "tests/fixtures/lobby/why_games_fail.json",
        &serde_json::json!({
            "about": "How a game tells of an online match that failed on its side \
                (docs/en/lobby-protocol.md): `report` is the `network_quality` of one \
                that did not load, `failures` is every `outcome.failure` such reports \
                give, and `match_exit` has the words of that command and the `session_id` \
                it gives for a session's `token`. The game's test in \
                src/app/loading/pump/tests.rs writes this file; a lobby takes all of it.",
            "report": report,
            "failures": failures,
            "match_exit": {
                "ended": Ended::ALL.map(Ended::word),
                "during": Stage::ALL.map(Stage::word),
                "session": { "token": token, "session_id": session_id(token) },
            },
        }),
    );
}

struct TestClock(u32);

impl crate::app::match_bootstrap::MatchSeedClock for TestClock {
    fn low_u32(&mut self) -> u32 {
        self.0
    }

    fn source(&self) -> crate::app::match_bootstrap::MatchSeedSource {
        crate::app::match_bootstrap::MatchSeedSource::Controlled
    }

    fn seed_authority_certifying(&self) -> bool {
        true
    }
}

fn prepared_startup(
    next: &mut u64,
    seed: u32,
) -> crate::app::match_bootstrap::PreparedMatchStartup {
    let launch = test_launch_session(LaunchCountry::America);
    let accepted = match crate::app::match_bootstrap::classify_startup_session(&launch) {
        crate::app::match_bootstrap::StartupSessionClassification::AcceptedExplicitFixedBattle(
            accepted,
        ) => *accepted,
        other => panic!("fixture was not accepted: {other:?}"),
    };
    let correlation = crate::app::match_bootstrap::allocate_match_correlation(next).unwrap();
    crate::app::match_bootstrap::prepare_match_startup(correlation, accepted, &mut TestClock(seed))
}

pub(super) fn prepared_campaign() -> crate::app::match_bootstrap::PreparedCampaignStartup {
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[Battles]\n0=ALL1\n[ALL1]\nCD=2\nScenario=ALL01UMD.MAP\n",
    );
    let mut campaigns = crate::rules::campaigns::CampaignRegistry::default();
    campaigns.apply_ini(&ini, &crate::rules::movies::MovieRegistry::default());
    crate::app::match_bootstrap::prepare_campaign_startup(
        &campaigns,
        "ALL1",
        1,
        None,
        None,
        &mut TestClock(31),
    )
    .expect("synthetic campaign catalog admits a selected campaign")
}

#[test]
fn admitted_network_start_preserves_canonical_humans_and_host_seed_in_fresh_loading() {
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext, SessionMode};
    let mut launch = test_launch_session(LaunchCountry::America);
    launch.opponents.clear();
    launch.humans[0].slot.color_index = 6;
    let mut guest = launch.humans[0].clone();
    guest.name = "Guest".into();
    guest.raw_slot_index = Some(1);
    guest.slot.color_index = 1;
    guest.slot.start_position = LaunchStartPosition::Position(1);
    launch.humans.push(guest);
    launch.local_player_index = 1;
    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(launch, false, Some(7), false)
        .unwrap();
    session.prepare_network_timing(2, || 0).unwrap();
    let startup = session.freeze_network_start(0xabc123, None).unwrap();
    let request = LoadingRequest::network(startup);
    let initial = crate::app::loading::init::MapLoadInitial::from_test_map_source(
        prefix_test_map(&[(0, 20, 24), (1, 42, 46)]),
        crate::map::source::LoadedMapSource::Loose {
            cache_lease: Default::default(),
            path: std::path::PathBuf::from("mp01t4.map"),
            payload_len: 23,
            source_sha256: crate::util::sha256::sha256_hex(b"synthetic network map"),
        },
    );
    let prepared = request.prepare_initial(initial).unwrap();
    assert_eq!(prepared.context.match_seed(), 0xabc123);
    assert_eq!(
        prepared.context.startup_provenance(),
        crate::app::loading::fresh_scenario::FreshStartupProvenance::NetworkAccepted
    );
    let launch = prepared.context.stock_offline_launch().session();
    assert_eq!(launch.humans.len(), 2);
    assert_eq!(launch.local_player_index, 1);
    assert_eq!(launch.local_player().name, "Guest");
    let markers =
        selected_map_start_assignments(launch, Some(prepared.context.stock_offline_projection()));
    assert_eq!(
        markers
            .iter()
            .map(|marker| marker.participant)
            .collect::<Vec<_>>(),
        vec![LoadingParticipantId::Human(0), LoadingParticipantId::Local]
    );
    assert_eq!(session.shell_mode(), Some(SessionMode::Lan));
    assert!(!session.host());
}

#[test]
fn campaign_preparation_failure_retires_the_lease_with_shell_retry_policy() {
    let mut assets = crate::app::process_assets::ProcessAssets::new(
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        false,
    );
    assets.return_from_loading(AssetManager::from_loose_root_for_test(&std::env::temp_dir()));
    let mut audio = test_audio();
    let mut loading = LoadingScreen::default();
    let mut startup = crate::app::match_runtime::startup::MatchStartup::default();
    for consume_during_preparation in [false, true] {
        loading.begin(
            &mut startup,
            &mut assets,
            &mut audio,
            LoadingSession::from_request(LoadingRequest::campaign(prepared_campaign())),
            10,
        );
        // Capture disposition while the immutable campaign request is still
        // present: preparation can consume the slot before reporting failure.
        let policy = loading.attempt().unwrap().failure_policy();
        assert_eq!(policy, LoadingFailurePolicy::RetryCampaignShell);
        if consume_during_preparation {
            let err = prepare_loading_session(
                &mut assets,
                &mut test_audio(),
                &mut Default::default(),
                None,
                loading.take_attempt().unwrap(),
                true,
                None,
                None,
            )
            .err()
            .expect("missing config fails before a scenario can install");
            assert!(err.to_string().contains("missing game config"));
            assert_eq!(failure_code(&err), Some("load_assets"));
        }
        assert_eq!(
            loading.retire_failed(&mut startup, &mut assets, policy),
            LoadingFailurePolicy::RetryCampaignShell,
        );
        assert!(!loading.is_loading() && assets.is_available() && !assets.is_leased());
        assert!(startup.accepted().is_none());
    }
}

pub(super) fn unverified_seed(value: u32) -> crate::app::match_bootstrap::MatchSeed {
    crate::app::match_bootstrap::MatchSeed {
        value,
        source: crate::app::match_bootstrap::MatchSeedSource::Controlled,
        seed_authority_certifying: false,
    }
}

fn prefix_test_map(starts: &[(u8, u16, u16)]) -> crate::map::map_file::MapFile {
    let mut map =
        crate::map::rmg::emit::empty_map_file(&crate::map::rmg::RmgOptions::default(), 32, 32);
    map.waypoints.extend(starts.iter().map(|&(slot, rx, ry)| {
        (
            u32::from(slot),
            crate::map::waypoints::Waypoint {
                index: u32::from(slot),
                rx,
                ry,
            },
        )
    }));
    map
}

fn accepted_random_map_with_starts(
    selected_map_file: &str,
    preview_waypoints: &[(u8, u16, u16)],
    staged_starts: &[(u8, u16, u16)],
) -> crate::app::shell_random_map::AcceptedRandomMapLaunch {
    let mut retention = crate::app::shell_random_map::RandomMapGenerationRetention::default();
    retention.finish_generation(crate::map::rmg::GeneratedMap {
        map_file: prefix_test_map(preview_waypoints),
        construction_trace: crate::map::rmg::RmgConstructionTrace::default(),
        start_waypoints: staged_starts.to_vec(),
        stages_run: Vec::new(),
        unfilled_start_slots: 0,
        fairness: None,
    });
    retention.accept_setup(selected_map_file);
    retention
        .take_acceptance_for_loading(Some(selected_map_file))
        .expect("matching accepted random-map fixture")
}

pub(super) fn test_audio() -> crate::app::audio_runtime::AppAudioRuntime {
    crate::app::audio_runtime::AppAudioRuntime::without_outputs_for_test(
        crate::audio::theme::ThemeRuntime::default(),
        crate::audio::theme::ThemeGates {
            launcher_audio_available: true,
            startup_suppressed: false,
        },
    )
}

#[test]
fn loading_rows_draw_their_own_country_insignia_file() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules =
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[Countries]\n0=Americans\n1=Custom\n[Custom]\nFile.Flag=MyFlag.PCX\n",
        ))
        .expect("insignia country rules parse");
    assert_eq!(
        super::loading_row_insignia(Some(&rules), None, 1).as_deref(),
        Some("myflag.pcx")
    );
    assert_eq!(
        super::loading_row_insignia(Some(&rules), Some(LoadingArtVariant::Americans), 0).as_deref(),
        Some("usai.pcx")
    );
    // An observer row carries no Country selection, so the stock `-3` chain
    // (obsi.pcx) still decides.
    assert_eq!(
        super::loading_row_insignia(Some(&rules), Some(LoadingArtVariant::Observer), 0),
        None
    );
}

#[test]
fn extended_country_identity_survives_without_stock_loading_art() {
    // Human/AI creation indexes the full HouseType registry, while native
    // stock loading art/insignia stop at9 (5534CE/4E3671).
    for index in [10, 13, 14] {
        let country = LaunchCountry::from_country_index(index);
        let request = LoadingRequest::unverified_legacy_skirmish(
            test_launch_session(country),
            unverified_seed(1),
        );
        let session = LoadingSession::from_request(request);
        assert_eq!(
            session
                .stage
                .startup()
                .launch_session()
                .unwrap()
                .local_slot()
                .country,
            country
        );
        let native = session.native.as_ref().unwrap();
        assert_eq!(native.variant, NativeLoadingArt::StockOffline(None));
        assert!(native.progress_row.participants[0].variant.is_none());
        assert_eq!(native.local_side_index, -1);
    }
}

#[test]
fn ctor_only_country_side_uses_nonzero_loading_text_scheme() {
    let schemes = [
        ColorSchemeEntry {
            name: "AlliedLoad".into(),
            hsv: [1, 255, 255],
        },
        ColorSchemeEntry {
            name: "SovietLoad".into(),
            hsv: [127, 255, 255],
        },
    ];
    let ramps = HouseColorRamps::from_schemes(&schemes);
    let mut native = NativeLoadingScreenState::standard_skirmish(
        None,
        -1,
        HouseColorIndex(0),
        LoadingProgressRowSnapshot::default(),
        NativeLoadingProgressCadence::SelectedMap,
    );
    native.resolve_player_colors(&schemes, &ramps);
    assert_eq!(native.text_rgb, normalize_rgb(hsv_to_rgb(schemes[1].hsv)));
}

#[test]
fn gsi_04_12_generated_prefix_uses_accepted_staging_once() {
    use crate::map::map_file::MapCell;

    let selected = "RandMap.Sed";
    let staged = [(0, 70, 70)];
    let preview_waypoints = [(0, 110, 110), (1, 130, 110)];
    let regenerated = [(0, 70, 90), (1, 90, 90)];
    let mut launch = test_launch_session(LaunchCountry::America);
    launch.selected_map_file = Some(selected.to_string());
    let accepted = accepted_random_map_with_starts(selected, &preview_waypoints, &staged);
    let mut regenerated_map =
        crate::map::rmg::emit::empty_map_file(&crate::map::rmg::RmgOptions::default(), 100, 100);
    regenerated_map
        .waypoints
        .extend(regenerated.iter().map(|&(slot, rx, ry)| {
            (
                u32::from(slot),
                crate::map::waypoints::Waypoint {
                    index: u32::from(slot),
                    rx,
                    ry,
                },
            )
        }));
    regenerated_map.cells = [(60, 60), (60, 140), (140, 60), (140, 140)]
        .into_iter()
        .map(|(rx, ry)| MapCell {
            legacy_ice_byte: 0,
            rx,
            ry,
            tile_index: 0,
            sub_tile: 0,
            z: 0,
        })
        .collect();
    let initial = crate::app::loading::init::MapLoadInitial::from_test_map_source(
        regenerated_map,
        crate::map::source::LoadedMapSource::Generated {
            seed_name: selected.to_ascii_lowercase(),
            seed_source: None,
        },
    );
    let request =
        LoadingRequest::unverified_legacy_skirmish(launch.clone(), unverified_seed(0x1212))
            .with_accepted_random_map(Some(accepted));

    let prepared = request.prepare_initial(initial).unwrap();
    let context = &prepared.context;
    let initial = &prepared.initial;
    let request = &prepared.request;
    let projection = context.stock_offline_projection();
    let final_starts = projection
        .final_gathered_starts()
        .iter()
        .map(|waypoint| (waypoint.index as u8, waypoint.rx, waypoint.ry))
        .collect::<Vec<_>>();
    assert_eq!(final_starts.len(), 2);
    assert_eq!(final_starts[0], staged[0]);
    let gathered_fallback = final_starts[1];
    assert!(
        !staged.contains(&gathered_fallback)
            && !preview_waypoints.contains(&gathered_fallback)
            && !regenerated.contains(&gathered_fallback),
        "deficient Gather must add a distinct temporary start"
    );
    assert_ne!(final_starts, preview_waypoints);
    assert_ne!(final_starts, regenerated);
    let active_starts =
        crate::map::waypoints::multiplayer_start_waypoints(projection.active_scenario_waypoints())
            .into_iter()
            .map(|waypoint| (waypoint.index as u8, waypoint.rx, waypoint.ry))
            .collect::<Vec<_>>();
    assert_eq!(active_starts, staged);

    let assignments = selected_map_start_assignments(&launch, Some(projection));
    let composition = build_random_map_loading_composition(
        &launch,
        None,
        [800, 600],
        crate::ui::shell::geom::RETAIL_SCALE,
        Some(DecodedPreview {
            width: 300,
            height: 100,
            rgba: vec![255; 300 * 100 * 4],
        }),
        initial.map_data(),
        projection.active_scenario_waypoints(),
        &assignments,
    );
    assert_eq!(
        composition
            .markers
            .iter()
            .map(|marker| {
                (
                    marker.waypoint.index as u8,
                    marker.waypoint.rx,
                    marker.waypoint.ry,
                )
            })
            .collect::<Vec<_>>(),
        staged,
        "random loading markers read the active Scenario staging copy"
    );

    let staged_session = crate::app::loading::init::scenario_start_waypoints_for_load(
        initial.map_data(),
        Some(projection),
    );
    let regenerated_session =
        crate::app::loading::init::scenario_start_waypoints_for_load(initial.map_data(), None);
    assert_eq!(
        staged_session
            .iter()
            .map(|(&index, &(rx, ry))| (index as u8, rx, ry))
            .collect::<Vec<_>>(),
        staged
    );
    assert_ne!(staged_session, regenerated_session);
    let gathered_session = final_starts
        .iter()
        .map(|&(index, rx, ry)| (u32::from(index), (rx, ry)))
        .collect();
    assert_ne!(
        staged_session, gathered_session,
        "the active Scenario table excludes Gather-only fallback starts"
    );
    let staged_sim = crate::sim::world::Simulation::from_descriptor(
        &crate::sim::scenario_session::ScenarioDescriptor {
            seed: 0x1212,
            map_width: 256,
            map_height: 256,
            mp_start_waypoints: staged_session,
            ..Default::default()
        },
    );
    let regenerated_sim = crate::sim::world::Simulation::from_descriptor(
        &crate::sim::scenario_session::ScenarioDescriptor {
            seed: 0x1212,
            map_width: 256,
            map_height: 256,
            mp_start_waypoints: regenerated_session,
            ..Default::default()
        },
    );
    let gathered_sim = crate::sim::world::Simulation::from_descriptor(
        &crate::sim::scenario_session::ScenarioDescriptor {
            seed: 0x1212,
            map_width: 256,
            map_height: 256,
            mp_start_waypoints: gathered_session,
            ..Default::default()
        },
    );
    assert_eq!(
        staged_sim
            .session()
            .mp_start_waypoints()
            .iter()
            .map(|(&index, &(rx, ry))| (index as u8, rx, ry))
            .collect::<Vec<_>>(),
        staged
    );
    assert_ne!(staged_sim.state_hash(), gathered_sim.state_hash());
    assert_ne!(staged_sim.state_hash(), regenerated_sim.state_hash());
    assert!(
        request.accepted_rmg_start_staging.is_none(),
        "accepted setup staging transfers exactly once"
    );
    assert!(
        request.random_map_preview().is_some(),
        "presentation preview remains available to loading composition"
    );
}

#[test]
fn gsi_04_12_stock_ffa_preview_can_only_supply_loading_fallback_pixels() {
    use crate::map::map_file::MapCell;
    use crate::map::waypoints::Waypoint;

    let mut launch = test_launch_session(LaunchCountry::America);
    launch.mode = SkirmishLaunchMode {
        class: crate::skirmish_modes::MpModeClass::FreeForAll,
        id: 2,
        ui_name_key: "GUI:FreeForAll".to_string(),
        tooltip_key: "STT:ModeFreeForAll".to_string(),
        override_file: "MPFreeForAllMD.ini".to_string(),
        map_filter: "standard".to_string(),
        random_maps_allowed: true,
        allies_allowed: false,
        must_ally: false,
    };
    launch.selected_map_file = Some("RandMap.Sed".to_string());

    let mut map =
        crate::map::rmg::emit::empty_map_file(&crate::map::rmg::RmgOptions::default(), 100, 100);
    map.cells = vec![
        MapCell {
            legacy_ice_byte: 0,
            rx: 60,
            ry: 60,
            tile_index: 0,
            sub_tile: 0,
            z: 0,
        },
        MapCell {
            legacy_ice_byte: 0,
            rx: 60,
            ry: 140,
            tile_index: 0,
            sub_tile: 0,
            z: 0,
        },
        MapCell {
            legacy_ice_byte: 0,
            rx: 140,
            ry: 60,
            tile_index: 0,
            sub_tile: 0,
            z: 0,
        },
    ];
    map.waypoints.insert(
        0,
        Waypoint {
            index: 0,
            rx: 70,
            ry: 70,
        },
    );
    map.waypoints.insert(
        1,
        Waypoint {
            index: 1,
            rx: 90,
            ry: 70,
        },
    );
    map.waypoints.insert(
        2,
        Waypoint {
            index: 2,
            rx: 70,
            ry: 90,
        },
    );
    let mut launch_map =
        crate::map::rmg::emit::empty_map_file(&crate::map::rmg::RmgOptions::default(), 100, 100);
    launch_map.cells = map.cells.clone();
    let active_scenario_waypoints = map.waypoints.clone();
    let generated = crate::map::rmg::GeneratedMap {
        map_file: map,
        construction_trace: crate::map::rmg::RmgConstructionTrace::default(),
        start_waypoints: vec![(0, 70, 70), (1, 90, 70), (2, 70, 90)],
        stages_run: Vec::new(),
        unfilled_start_slots: 0,
        fairness: None,
    };
    let _request =
        LoadingRequest::unverified_legacy_skirmish(launch.clone(), unverified_seed(0x4567))
            .with_random_map_preview(Some(generated));
    let assignments = selected_map_start_assignments(&launch, None);
    assert!(
        assignments.is_empty(),
        "only the launch-time `.SED` regeneration may resolve participants"
    );
    let preview = DecodedPreview {
        width: 300,
        height: 100,
        rgba: vec![255; 300 * 100 * 4],
    };
    let composition = build_random_map_loading_composition(
        &launch,
        None,
        [800, 600],
        crate::ui::shell::geom::RETAIL_SCALE,
        Some(preview),
        &launch_map,
        &active_scenario_waypoints,
        &assignments,
    );
    let prepared = composition.preview.expect("FFA retained preview");
    assert_eq!(
        prepared
            .image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| **pixel == [0, 0, 0, 255])
            .count(),
        3 * 4 * 4,
        "all three valid FFA starts are burned black"
    );
    assert!(composition.markers.is_empty());
}

#[test]
fn saved_load_retires_fresh_receipt_and_admits_restored_exact_steps() {
    use crate::app::match_runtime::startup::MatchStartup;
    let mut next = 1;
    let prior = prepared_startup(&mut next, 0x1111_2222);
    let mut warm = MatchStartup::default();
    warm.begin(Some(prior.correlation));
    let simulation = crate::sim::world::Simulation::with_seed(u64::from(prior.seed.value));
    warm.acknowledge(prior.clone(), Some(&simulation), true)
        .unwrap();

    // A cold menu and an outgoing accepted match reach the same successful
    // saved-world commit. Neither may expose the prior map's L0 afterward.
    for mut authority in [MatchStartup::default(), warm] {
        authority.acknowledge_saved_load(None);
        assert!(authority.startup().is_none());
        assert!(authority.receipt().is_none());
        assert!(authority.admits_ordinary_tick());
        assert!(authority.admits_exact_step());

        let restored = authority.clone();
        assert!(
            authority
                .acknowledge(prior.clone(), Some(&simulation), true)
                .is_err()
        );
        assert_eq!(
            authority, restored,
            "stale fresh-load completion cannot replace saved admission"
        );
        authority.clear();
        assert!(!authority.admits_exact_step());
        authority.acknowledge_saved_load(None);
        authority.begin(Some(prior.correlation));
        assert!(
            !authority.admits_exact_step(),
            "a new loading attempt retires saved admission"
        );
    }
}

/// Startup absence and a lost loading lease both rebuild from the retained
/// launch policy, never the harness argv. Distinct MAPSMD entries make a policy
/// reset observable through production archive loading and lookup.
#[test]
fn absent_and_lost_loading_managers_preserve_media_policy() {
    use crate::assets::asset_manager::MediaArchiveMode;
    use crate::map::source::test_support::{TestDirectory, make_new_format_mix_bytes};

    let dir = TestDirectory::new("media-recovery-Cd-path");
    let empty = make_new_format_mix_bytes(&[]);
    for name in [
        "ra2md.mix",
        "ra2.mix",
        "cachemd.mix",
        "cache.mix",
        "localmd.mix",
        "local.mix",
        "conqmd.mix",
        "conquer.mix",
        "cameomd.mix",
        "cameo.mix",
        "multimd.mix",
        "movmd03.mix",
    ] {
        dir.write(name, &empty);
    }
    dir.write(
        "mapsmd03.mix",
        &make_new_format_mix_bytes(&[("stock.bin", b"stock")]),
    );
    dir.write(
        "mapsmd01.mix",
        &make_new_format_mix_bytes(&[("wildcard.bin", b"wildcard")]),
    );
    dir.write("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
    dir.write("artmd.ini", b"[Test]\n");
    dir.write(
        "soundmd.ini",
        b"[SoundList]\n0=StartupCue\n[StartupCue]\nSounds=cue\n",
    );
    dir.write(
        "evamd.ini",
        b"[DialogList]\n0=EVA_Test\n[EVA_Test]\nAllied=cue\n",
    );
    // Valid empty v1 index is enough to distinguish disabled from selected.
    dir.write("audio.idx", &[0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    dir.write("audio.bag", b"retained bag");
    for (mode, audio_enabled) in [
        (MediaArchiveMode::STOCK_DIGITAL, false),
        (MediaArchiveMode::CdWildcard, true),
    ] {
        let mut owner = crate::app::process_assets::ProcessAssets::new(mode, audio_enabled);
        let mut original_sounds = None;
        let mut session = LoadingSession::from_request(LoadingRequest::unverified_legacy_skirmish(
            test_launch_session(LaunchCountry::America),
            unverified_seed(1),
        ));
        for lost_lease in [false, true] {
            if lost_lease {
                session.job.retire(&mut owner);
                // Exercise the actual leased-but-lost recovery branch.
                drop(owner.lease_for_loading().unwrap());
                assert!(owner.is_leased());
                session = LoadingSession::from_request(LoadingRequest::unverified_legacy_skirmish(
                    test_launch_session(LaunchCountry::America),
                    unverified_seed(1),
                ));
            }
            ensure_session_job_asset_manager(&mut owner, &mut session, Some(dir.path().to_owned()))
                .expect("production archive reconstruction");
            let sounds = owner
                .native_rules()
                .expect("recovery creates Rules before preparation")
                .fixed_sounds();
            if let Some(original) = &original_sounds {
                assert!(
                    std::sync::Arc::ptr_eq(original, sounds),
                    "lost manager must not replace catalog or Rules"
                );
            } else {
                original_sounds = Some(std::sync::Arc::clone(sounds));
            }
            let catalog = owner.audio_catalog().unwrap();
            assert!(
                std::ptr::eq(catalog.sounds(), sounds.as_ref()),
                "playback and Rules share the allocation"
            );
            assert!(catalog.sounds().get("StartupCue").is_some());
            assert_eq!(catalog.index().is_some(), audio_enabled);
            assert_eq!(
                catalog
                    .eva()
                    .get("EVA_Test", crate::rules::sound_ini::EvaSide::Allied),
                Some("cue")
            );
            let manager = session.job.asset_manager.as_ref().unwrap();
            assert_eq!(manager.get_ref("stock.bin"), Some(b"stock".as_slice()));
            assert_eq!(
                manager.contains("wildcard.bin"),
                mode == MediaArchiveMode::CdWildcard
            );
            assert_eq!(owner.media_archive_mode(), mode);
            assert!(!owner.is_leased());
        }
        session.job.retire(&mut owner);
        assert!(owner.is_available());
    }
}

#[test]
fn native_loading_percentage_controls_and_completion_match_original() {
    let corpus: serde_json::Value =
        crate::test_fixture::json("tools/storage_oracle/lan_lobby.json").clone();
    for row in corpus["loading_wait_progress"].as_array().unwrap() {
        let mut launch = test_launch_session(LaunchCountry::America);
        let template = launch.humans[0].clone();
        launch.humans = (0..row["count"].as_u64().unwrap() as usize)
            .map(|index| {
                let mut human = template.clone();
                human.name = format!("Player{index}");
                human.raw_slot_index = Some(index as u8);
                human
            })
            .collect();
        let mut rows = LoadingProgressRowSnapshot::from_launch_session(
            &launch,
            crate::rules::skirmish_colors::SkirmishColorMode::VANILLA,
        );
        let mut local = LoadingProgressState::standard_skirmish();
        for update in row["updates"].as_array().unwrap() {
            let index = update[0].as_u64().unwrap() as usize;
            let percent = update[1].as_i64().unwrap() as i32;
            if index == 0 {
                local.advance_progress(percent as u32);
            } else {
                // This corpus exercises native SetPercent643C94..643CC9 and
                // the original average/wait controls, including signed values
                // after100. The network row's VERA terminal latch is a separate
                // transport policy, covered by the real-UDP loading test.
                rows.participants[index]
                    .remote_progress
                    .as_mut()
                    .unwrap()
                    .set_percent(f64::from(percent));
            }
        }
        for (index, expected) in row["values"].as_array().unwrap().iter().enumerate() {
            let actual = rows.participants[index]
                .remote_progress
                .as_ref()
                .unwrap_or(&local)
                .current_value();
            assert_eq!(actual, expected.as_f64().unwrap());
        }
        let fraction = rows.total_fraction(&local);
        let expected = row["fraction"].as_f64().unwrap();
        // Native x87 averages retain intermediate precision; integer packet
        // values cannot reach that sub-ULP gap at the0.9995 admission boundary.
        assert!((fraction - expected).abs() <= expected.abs().max(1.0) * f64::EPSILON * 2.0);
        let mut wait = NetworkLoadWait::new(10, fraction);
        assert_eq!(
            wait.poll(10, fraction) == NetworkLoadPoll::Complete,
            row["complete"].as_bool().unwrap()
        );
    }
}

#[test]
fn network_loading_wait_resends_rearms_on_regression_and_expires_before_completion() {
    let mut wait = NetworkLoadWait::new(0, 0.5);
    assert_eq!(wait.poll(299, 0.5), NetworkLoadPoll::Pending);
    assert_eq!(wait.poll(300, 0.5), NetworkLoadPoll::ReportProgress);
    assert_eq!(wait.poll(359, 0.5), NetworkLoadPoll::Pending);
    assert_eq!(wait.poll(360, 0.5), NetworkLoadPoll::ReportProgress);
    assert_eq!(wait.poll(1000, 0.75), NetworkLoadPoll::ReportProgress);
    assert_eq!(wait.poll(1001, 0.5), NetworkLoadPoll::Pending);
    assert_eq!(wait.poll(8200, 0.5), NetworkLoadPoll::ReportProgress);
    assert_eq!(wait.poll(8201, 1.0), NetworkLoadPoll::TimedOut);
    let mut unchanged = NetworkLoadWait::new(0, 0.5);
    assert_eq!(unchanged.poll(3600, 0.5), NetworkLoadPoll::TimedOut);
}

#[inline(never)]
fn boxed_fallback_map_load_result() -> Box<MapLoadResult> {
    Box::new(super::super::transitions::fallback_map_load_result())
}

#[inline(never)]
fn initialize_remote_peer_houses(
    sim: &mut crate::sim::world::Simulation,
    launch: &SkirmishLaunchSession,
) {
    let rules = crate::rules::ruleset::RuleSet::from_ini(
        &crate::rules::ini_parser::IniFile::from_str("[Countries]\n0=Americans\n"),
    )
    .unwrap();
    let descriptor =
        crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(launch.clone())
            .unwrap();
    crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
        sim,
        &Default::default(),
        &rules,
        &descriptor,
    );
}

#[inline(never)]
fn attach_remote_peer_simulation(
    result: &mut MapLoadResult,
    launch: &SkirmishLaunchSession,
) -> (
    crate::sim::intern::InternedId,
    crate::sim::intern::InternedId,
) {
    // Keep `Simulation::new()` and `RuleSet::from_ini()` in separate frames
    // from `fallback_map_load_result()` so debug test threads stay well below
    // Linux's 2 MiB default stack limit.
    let sim = result
        .scenario
        .simulation
        .insert(crate::sim::world::Simulation::new());
    initialize_remote_peer_houses(sim, launch);
    let local = sim.interner().get("Player").unwrap();
    let peer = sim.interner().get("Remote").unwrap();
    (local, peer)
}

/// A two-human network start whose remote player is still loading; returns the
/// local and remote House ids.
fn network_load_with_remote_peer(
    context: crate::app::match_runtime::session::NetworkReturnContext,
) -> (
    crate::app::match_runtime::session::MatchSession,
    Box<MapLoadResult>,
    crate::sim::intern::InternedId,
    crate::sim::intern::InternedId,
) {
    let mut launch = test_launch_session(LaunchCountry::America);
    launch.opponents.clear();
    launch.ai_player_count = 0;
    let mut remote = launch.humans[0].clone();
    remote.name = "Remote".into();
    remote.raw_slot_index = Some(1);
    remote.slot.color_index = 1;
    remote.slot.start_position = LaunchStartPosition::Position(1);
    launch.humans.push(remote);
    let mut result = boxed_fallback_map_load_result();
    let (local, peer) = attach_remote_peer_simulation(&mut result, &launch);
    let mut session = crate::app::match_runtime::session::MatchSession::default();
    session.enter_network(context);
    session
        .accept_network_setup(launch, true, Some(7), false)
        .unwrap();
    session.prepare_network_timing(2, || 0).unwrap();
    result.scenario.startup = session.freeze_network_start(1, None).unwrap();
    (session, result, local, peer)
}

#[test]
fn loading_timeout_retires_only_live_peer_and_flags_existing_house_before_install() {
    let (mut session, mut result, local, peer) = network_load_with_remote_peer(
        crate::app::match_runtime::session::NetworkReturnContext::LanLobby,
    );
    assert!(!session.retire_cooperative_start_on_timeout(&[1]));
    let notices = apply_network_loading_disconnects(&mut session, &mut result, &[1]);
    assert_eq!(
        notices,
        vec![
            crate::app::match_runtime::network_match::ConnectionDestroyed {
                owner: peer,
                key: "TXT_CONNECTION_LOST",
                player: None,
            }
        ]
    );
    assert_eq!(session.network_connected_source_indices(), &[0]);
    assert_eq!(
        result
            .scenario
            .startup
            .launch_session()
            .unwrap()
            .humans
            .len(),
        2
    );
    let sim = result.scenario.simulation.as_ref().unwrap();
    assert!(sim.houses()[&peer].is_to_die());
    // DestroyConnection's line names the House by its own +0x1602A.
    assert_eq!(
        sim.houses()[&peer].ui_name(),
        &crate::sim::house_state::HouseUiName::Handle("Remote".into())
    );
    assert!(!sim.houses()[&local].is_to_die());
    assert_eq!(sim.session().current_house(), Some(local));
    assert!(apply_network_loading_disconnects(&mut session, &mut result, &[1]).is_empty());
}

#[test]
fn accept_network_loading_progress_row_latches_terminal_percent_against_delayed_lower_report() {
    use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};

    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::LanLobby);
    let base = test_launch_session(LaunchCountry::America);
    let launch = SkirmishLaunchSession::from_rows(
        base.mode,
        base.selected_map_file,
        vec![
            base.humans[0].clone(),
            crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(1),
                name: "Guest".to_string(),
                slot: SkirmishLocalSlot {
                    country: LaunchCountry::Russia,
                    country_random: false,
                    color_index: 1,
                    color_random: false,
                    start_position: LaunchStartPosition::Position(1),
                    team: LaunchTeam::None,
                },
                role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
            },
        ],
        1,
        vec![],
        SkirmishLaunchOptions::default(),
    );
    session
        .accept_network_setup(launch, false, Some(7), false)
        .unwrap();
    session.set_network_start_seed(77).unwrap();
    session.prepare_network_timing(2, || 0).unwrap();
    session.freeze_network_start(77, None).unwrap();
    let mut rows = LoadingProgressRowSnapshot::from_launch_session(
        session.network_setup().unwrap(),
        crate::rules::skirmish_colors::SkirmishColorMode::VANILLA,
    );
    assert!(accept_network_loading_progress_row(&session, &mut rows, 0, 100));
    assert_eq!(
        rows.participants[0]
            .remote_progress
            .as_ref()
            .unwrap()
            .current_percent(),
        100.0
    );
    assert!(!accept_network_loading_progress_row(&session, &mut rows, 0, 98));
    assert_eq!(
        rows.participants[0]
            .remote_progress
            .as_ref()
            .unwrap()
            .current_percent(),
        100.0
    );
    let mut fresh = LoadingProgressRowSnapshot::from_launch_session(
        session.network_setup().unwrap(),
        crate::rules::skirmish_colors::SkirmishColorMode::VANILLA,
    );
    assert!(
        accept_network_loading_progress_row(&session, &mut fresh, 0, 98),
        "new attempt resets terminal state"
    );
}

#[cfg(target_os = "linux")]
#[path = "campaign_miner_tests.rs"]
mod campaign_miner;

#[test]
fn campaign_modernization_wait_holds_the_uninstalled_world() {
    let (_, mut result, _, _) = network_load_with_remote_peer(
        crate::app::match_runtime::session::NetworkReturnContext::LanLobby,
    );
    assert!(CampaignGate::new(true, &result.scenario.startup, true, 0).is_none());
    result.scenario.startup = LoadingStartup::Campaign(prepared_campaign());
    let startup = &result.scenario.startup;
    assert!(CampaignGate::new(false, startup, true, 0).is_none());
    assert!(CampaignGate::new(true, startup, false, 0).is_none());
    let gate = CampaignGate::new(true, startup, true, 0).unwrap();
    let snapshot = |r: &MapLoadResult| {
        let sim = r.scenario.simulation.as_ref().unwrap();
        (sim.session().tick(), format!("{:?}", sim.rng_views()))
    };
    let initial = snapshot(&result);
    let mut screen = LoadingScreen::default();
    let mut session = LoadingSession::from_request(LoadingRequest::campaign(prepared_campaign()));
    session.stage = LoadingStage::AwaitingCampaignInput { result, gate };
    screen.park(session);
    use winit::event::{DeviceId, Touch, TouchPhase};
    let contact = |id, phase| Touch {
        device_id: DeviceId::dummy(),
        id,
        phase,
        location: winit::dpi::PhysicalPosition::new(50., 50.),
        force: None,
    };
    assert!(screen.campaign_touch(&contact(1, TouchPhase::Started)));
    let key = CampaignButton::Key(winit::keyboard::KeyCode::Enter.into());
    let mouse = CampaignButton::Mouse(winit::event::MouseButton::Left);
    assert!(screen.campaign_input(key, true, false, false, None)); // too early
    assert!(screen.campaign_input(key, false, false, false, None));
    for _ in 0..2 {
        let attempt = screen.take_attempt().unwrap();
        assert!(matches!(
            poll_campaign_input(&mut screen, attempt, true),
            LoadingPump::Pending
        ));
        assert!(screen.campaign_input(mouse, true, true, false, None));
        assert!(!screen.campaign_input(mouse, false, false, false, None));
        assert!(screen.campaign_input(key, true, false, true, None));
    }
    assert!(screen.campaign_touch(&contact(1, TouchPhase::Ended)));
    assert!(!screen.campaign_touch(&contact(9, TouchPhase::Moved)));
    assert!(!screen.campaign_touch(&contact(9, TouchPhase::Ended)));
    assert!(!screen.campaign_touch(&contact(9, TouchPhase::Cancelled)));
    let attempt = screen.take_attempt().unwrap();
    assert!(matches!(
        poll_campaign_input(&mut screen, attempt, true),
        LoadingPump::Pending
    ));
    assert!(screen.campaign_touch(&contact(2, TouchPhase::Started)));
    assert!(matches!(
        &screen.attempt().unwrap().stage,
        LoadingStage::AwaitingCampaignInput { gate, .. } if gate.released
    ));
    // Additional presses before installation must not leak releases either.
    assert!(screen.campaign_input(mouse, true, false, false, None));
    assert!(screen.campaign_input(key, true, false, false, None));
    assert!(screen.campaign_touch(&contact(3, TouchPhase::Started)));
    let attempt = screen.take_attempt().unwrap();
    let LoadingPump::Finished { result, .. } = poll_campaign_input(&mut screen, attempt, true)
    else {
        panic!("still waiting")
    };
    assert_eq!(snapshot(&result), initial);
    assert!(!screen.is_loading());
    assert!(screen.campaign_input(key, true, false, true, None));
    for button in [key, mouse] {
        assert!(screen.campaign_input(button, false, false, false, None));
        assert!(!screen.campaign_input(button, true, false, false, None));
    }
    for (id, end) in [(2, TouchPhase::Ended), (3, TouchPhase::Cancelled)] {
        assert!(screen.campaign_touch(&contact(id, TouchPhase::Moved)));
        assert!(screen.campaign_touch(&contact(id, end)));
        assert!(!screen.campaign_touch(&contact(id, TouchPhase::Started)));
    }
    let mut session = LoadingSession::from_request(LoadingRequest::campaign(prepared_campaign()));
    session.stage = LoadingStage::AwaitingCampaignInput {
        result,
        gate: CampaignGate::new(
            true,
            &LoadingStartup::Campaign(prepared_campaign()),
            true,
            0,
        )
        .unwrap(),
    };
    screen.park(session);
    let attempt = screen.take_attempt().unwrap();
    assert!(matches!(
        poll_campaign_input(&mut screen, attempt, true),
        LoadingPump::Pending
    ));
    let alt = CampaignButton::Key(winit::keyboard::KeyCode::AltLeft.into());
    assert!(!screen.campaign_input(alt, true, false, false, None));
    assert!(!screen.campaign_input(alt, false, false, false, None));
    let remapped = CampaignButton::Key(winit::keyboard::KeyCode::CapsLock.into());
    let control = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Control);
    assert!(!screen.campaign_input(remapped, true, false, false, Some(&control)));
    assert!(!screen.campaign_input(mouse, false, false, false, None));
    assert!(matches!(
        &screen.attempt().unwrap().stage,
        LoadingStage::AwaitingCampaignInput { gate, .. } if !gate.released
    ));
    let attempt = screen.take_attempt().unwrap();
    assert!(matches!(
        poll_campaign_input(&mut screen, attempt, true),
        LoadingPump::Pending
    ));
    assert!(screen.campaign_input(key, true, false, false, None));
    assert!(matches!(
        &screen.attempt().unwrap().stage,
        LoadingStage::AwaitingCampaignInput { gate, .. } if gate.released
    ));
    assert!(screen.campaign_input(mouse, true, false, false, None));
    assert!(screen.campaign_touch(&contact(4, TouchPhase::Started)));
    // Focus loss drops pending keyboard/mouse releases (synthetic releases do not clear them)
    // while keeping active touch contacts until Cancelled/Ended.
    assert!(screen.campaign_input(key, false, true, false, None));
    screen.clear_campaign_focus_buttons();
    let attempt = screen.take_attempt().unwrap();
    assert!(matches!(
        poll_campaign_input(&mut screen, attempt, true),
        LoadingPump::Finished { .. }
    ));
    assert!(!screen.campaign_input(key, true, false, false, None));
    assert!(!screen.campaign_input(mouse, true, false, false, None));
    assert!(screen.campaign_touch(&contact(4, TouchPhase::Cancelled)));
    assert!(!screen.campaign_touch(&contact(4, TouchPhase::Started)));
}

#[test]
fn a_campaign_plays_without_the_skirmish_boxes_and_keeps_the_players_own() {
    let mut own = crate::rules::personal_rules::PersonalRules::default();
    own.set_dropship_loadout(true);
    own.set_unit_rebalance(true);
    let played = campaign_personal_rules(&own);
    assert!(!played.dropship_loadout() && !played.unit_rebalance());
    assert!(own.dropship_loadout());
}

/// The match has to start as the command line starts it: object IDs counted by
/// the load itself, and neither the player's rules nor another map.
#[test]
fn a_recording_loads_as_the_command_line_loads_it() {
    use crate::sim::headless_scenario::recording::{RecordedMatch, test_support};
    use crate::sim::scenario_session::{ScenarioGameMode, TiberiumFlags};
    use crate::util::phobos_launch::PhobosSetting;

    let mut recording = test_support::recording();
    recording.map = b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n\
        [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n"
        .to_vec();
    let seed = recording.seed as u32;
    let recorded = std::sync::Arc::new(RecordedMatch::for_test(recording));
    let request = LoadingRequest::recording(recorded).unwrap();
    let startup = request.startup();
    assert_eq!(startup.native_id_prefix(), None);
    assert_eq!(startup.physical_map_file(), "spawnmap.ini");
    let LoadingStartup::Replay {
        seed: started,
        game_mode,
        saved_loads,
        ..
    } = startup
    else {
        panic!("a recording is a replay");
    };
    assert_eq!((started.value, *saved_loads), (seed, 0));
    assert_eq!(*game_mode, ScenarioGameMode::Lan);
    assert_eq!(request.supplied_tiberium, Some(TiberiumFlags::COLD));
    assert_eq!(request.recorded_phobos_setting, Some(PhobosSetting::On));
    assert!(request.replay_map_hash.is_none() && request.recorded.is_some());
}

/// The message about a recording that did not start gets its own keys and
/// clicks, and closing it ends the copy that was to play it.
#[test]
fn a_recording_that_fails_to_load_leads_back_to_the_list() {
    use crate::app::frontend::shell_chrome::ShellChromeOwner;
    use crate::app::process_exit::ProcessExit;
    use crate::app::recent_replays::ReplayPage;
    use crate::app::restart::Restart;
    use crate::app::shell_driver::leave_own_copy;
    use crate::sim::headless_scenario::recording::test_support;

    let mut chrome = ShellChromeOwner::new(GameScreen::Loading, Default::default());
    let mut diagnostics = crate::app::match_diagnostics::MatchDiagnosticsState::default();
    diagnostics.begin_recording(std::sync::Arc::new(test_support::recording()));
    assert!(diagnostics.is_replay_playback());
    let error = anyhow::anyhow!("no such tile").context("load the map");
    show_recording_failure(&mut chrome, &mut diagnostics, &error);
    assert!(!diagnostics.is_replay_playback());
    let GameScreen::MissionResult { title, detail } = chrome.screen() else {
        panic!("a message")
    };
    assert!(!title.is_empty());
    assert_eq!(detail, "load the map: no such tile");

    let (mut page, mut exit) = (ReplayPage::default(), ProcessExit::default());
    page.begin_watch();
    assert!(!leave_own_copy(&page, &mut exit, None));
    assert!(!exit.leaving() && exit.take_restart().is_none());
    page.begin_watch_in_own_copy();
    let problem = Some("no such tile".to_owned());
    assert!(leave_own_copy(&page, &mut exit, problem.clone()));
    assert!(exit.leaving());
    assert!(matches!(
        exit.take_restart(),
        Some(Restart::ReplayList { problem: given }) if given == problem
    ));
}
