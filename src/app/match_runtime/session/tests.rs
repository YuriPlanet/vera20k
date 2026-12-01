use super::{MatchSession, SessionMode};

pub(super) fn network_fixture() -> crate::skirmish_launch::SkirmishLaunchSession {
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
    guest.slot.color_index = 2;
    launch.humans.push(guest);
    launch.local_player_index = 1;
    launch
}

#[test]
fn multiplayer_settings_initialization_matches_native_rng_and_survives_session_changes() {
    use crate::sim::rng::{MainRng, SimRng};
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/network_options.json",
    ))
    .unwrap();
    for case in corpus["initialization_cases"]
        .as_array()
        .expect("native initialization cases")
    {
        let main: MainRng =
            SimRng::from_native_state_hex_for_test(case["initial_rng_hex"].as_str().unwrap())
                .into();
        let mut session = MatchSession::default();
        let calls = case["calls"].as_array().unwrap();
        assert!(calls.len() >= 2, "native first/re-entry comparison");
        for (index, call) in calls.iter().enumerate() {
            session.prepare_multiplayer_settings(&main.draws());
            assert_eq!(
                main.native_state_hex(),
                call["rng_hex"].as_str().unwrap(),
                "{} call {index}",
                case["name"]
            );
            session.begin_offline(SessionMode::Skirmish, Some("Commander".into()));
        }
        // Loading another scenario does not reset the process's B07788.
        session.restore_from_save(SessionMode::Campaign, None);
        session.prepare_multiplayer_settings(&main.draws());
        assert_eq!(
            main.native_state_hex(),
            calls.last().unwrap()["rng_hex"].as_str().unwrap()
        );
    }
}

#[test]
fn process_start_is_campaign_with_no_participants() {
    let session = MatchSession::default();
    assert_eq!(session.shell_mode(), Some(SessionMode::Campaign));
    assert_eq!(session.participant_count(), 0);
    assert_eq!(session.local_player_name(), None);
    assert!(!session.host());
}

#[test]
fn offline_skirmish_launch_seats_the_local_player_as_host() {
    let mut session = MatchSession::default();
    session.begin_offline(SessionMode::Skirmish, Some("Commander".to_owned()));
    assert_eq!(session.shell_mode(), Some(SessionMode::Skirmish));
    assert_eq!(session.participant_count(), 1);
    assert_eq!(session.local_player_name(), Some("Commander"));
    assert!(session.host());
}

#[test]
fn saved_game_restore_hands_the_mode_to_the_restored_world() {
    let mut session = MatchSession::default();
    session.restore_from_save(SessionMode::Skirmish, Some("Saved"));
    assert_eq!(session.shell_mode(), None, "the restored world holds it");
    assert_eq!(session.local_player_name(), Some("Saved"));
    session.restore_from_save(SessionMode::Campaign, None);
    assert_eq!(session.shell_mode(), None);
    assert_eq!(session.local_player_name(), None);
}

#[test]
fn restoring_a_save_keeps_only_a_visit_of_its_own_mode() {
    use super::NetworkReturnContext;
    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::LanLobby);
    session.restore_from_save(SessionMode::Lan, None);
    assert_eq!(
        session.network_return_context(),
        Some(NetworkReturnContext::LanLobby)
    );
    session.restore_from_save(SessionMode::Wol, None);
    assert_eq!(session.network_return_context(), None);
}

#[test]
fn network_modes_route_queue_ai_to_the_multiplayer_body() {
    use crate::sim::world::CommandQueueRoute;
    for (mode, route) in [
        (SessionMode::Campaign, CommandQueueRoute::SinglePlayer),
        (SessionMode::Skirmish, CommandQueueRoute::SinglePlayer),
        (SessionMode::Lan, CommandQueueRoute::Multiplayer),
        (SessionMode::Wol, CommandQueueRoute::Multiplayer),
        (SessionMode::Other, CommandQueueRoute::SinglePlayer),
    ] {
        assert_eq!(
            mode.execution_topology().command_queue_route(),
            route,
            "{mode:?}"
        );
    }
}

#[test]
fn raw_game_mode_mapping_is_writer_proofed() {
    assert_eq!(SessionMode::from_game_mode(0), SessionMode::Campaign);
    assert_eq!(SessionMode::from_game_mode(3), SessionMode::Lan);
    assert_eq!(SessionMode::from_game_mode(4), SessionMode::Wol);
    assert_eq!(SessionMode::from_game_mode(5), SessionMode::Skirmish);
    for raw in [1, 2, -1, 99] {
        assert_eq!(SessionMode::from_game_mode(raw), SessionMode::Other);
    }
    assert!(SessionMode::Lan.is_network());
    assert!(SessionMode::Wol.is_network());
    assert!(!SessionMode::Campaign.is_network());
    assert!(!SessionMode::Skirmish.is_network());
    assert!(!SessionMode::Other.is_network());
}

/// Cooperative's +0x20 (`0x005C1A10`) clears the observer reservation
/// whenever the mode becomes current, so a host whose restored setup is
/// already Cooperative keeps no observer row from its first map pick.
#[test]
fn a_restored_cooperative_setup_keeps_no_observer_row() {
    let mut launch = network_fixture();
    launch.local_player_index = 0;
    launch.mode.class = crate::skirmish_modes::MpModeClass::Cooperative;
    let mode = launch.mode.clone();
    let mut session = MatchSession::default();
    session.enter_network(super::NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(launch, true, Some(7), true)
        .unwrap();
    session
        .select_network_map(mode, "COOP.MAP".into(), 2)
        .unwrap();
    assert_eq!(session.network_observer_row(), None);
}
