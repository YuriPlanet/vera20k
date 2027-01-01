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
fn network_fog_starts_explored_for_host_and_guest_only_when_enabled() {
    use super::NetworkReturnContext::{LanLobby, Wol};

    for context in [LanLobby, Wol] {
        for local in [0, 1] {
            for (fog, shroud) in [(true, true), (true, false), (false, true), (false, false)] {
                let mut session = MatchSession::default();
                session.enter_network(context);
                let mut launch = network_fixture();
                launch.local_player_index = local;
                launch.options.fog_of_war = fog;
                launch.options.shroud = shroud;
                let mut expected = launch.clone();
                expected.options.shroud = shroud && !fog;
                session
                    .accept_network_setup(launch, local == 0, None, false)
                    .unwrap();
                session.prepare_network_timing(2, || 0).unwrap();
                let startup = session.freeze_network_start(73, None).unwrap();
                assert_eq!(startup.launch_session(), Some(&expected));
            }
        }
    }
}

#[test]
fn network_freeze_keeps_guest_identity_seed_and_return_context_through_loading() {
    use super::NetworkReturnContext;
    for (mode, context) in [
        (SessionMode::Lan, NetworkReturnContext::LanLobby),
        (SessionMode::Wol, NetworkReturnContext::Wol),
    ] {
        let mut session = MatchSession::default();
        assert_eq!(
            session.staged_tiberium(),
            crate::sim::scenario_session::TiberiumFlags::COLD
        );
        session.enter_network(context);
        session
            .accept_network_setup(network_fixture(), false, Some(7), false)
            .unwrap();
        session.set_network_player_ready(0, true).unwrap();
        session.set_network_map_status(0, 2).unwrap();
        assert!(session.network_player_ready(0));
        session.set_network_start_seed(0x1234abcd).unwrap();
        session.prepare_network_timing(2, || 0).unwrap();
        assert!(session.freeze_network_start(123, None).is_err());
        assert_eq!(session.network_start_seed(), Some(0x1234abcd));
        let startup = session.freeze_network_start(0x1234abcd, None).unwrap();
        assert_eq!(startup.session_mode(), mode);
        let crate::app::match_bootstrap::LoadingStartup::Network(prepared) = &startup else {
            panic!("network variant");
        };
        session.assert_network_start(prepared);
        assert_eq!(session.network_connected_source_indices(), &[0, 1]);
        session.report_network_loading_progress(100);
        assert!(
            !session.disconnect_network_participant(1),
            "local cannot time out itself"
        );
        assert!(session.disconnect_network_participant(0));
        assert!(
            !session.disconnect_network_participant(0),
            "disconnect is one-shot"
        );
        assert_eq!(session.network_connected_source_indices(), &[1]);
        assert_eq!(
            prepared.launch_session().humans.len(),
            2,
            "historical launch stays immutable"
        );
        assert_eq!(session.take_network_loading_progress_reports(), [100]);
        session.assert_network_start(prepared);
        assert_eq!(prepared.seed.value, 0x1234abcd);
        assert_eq!(prepared.launch_session().local_player_index, 1);
        assert_eq!(session.local_player_name(), Some("Guest"));
        assert!(!session.host());
        assert!(session.set_network_player_ready(0, false).is_err());
        assert!(
            session
                .accept_network_setup(network_fixture(), true, Some(7), false)
                .is_err()
        );
        assert_eq!(session.return_to_network_lobby(), Some(context));
        assert!(session.network_setup().is_none());
        assert_eq!(session.shell_mode(), Some(mode));
        session.leave_network();
        assert_eq!(session.shell_mode(), Some(SessionMode::Campaign));
        assert!(session.network_return_context().is_none());
        session.begin_offline(SessionMode::Skirmish, None);
        assert_eq!(
            session.staged_tiberium(),
            crate::sim::scenario_session::TiberiumFlags::NETWORK_PREGAME
        );
    }
}

#[test]
fn host_changes_preserve_peer_ready_until_service_update_and_removal_reindexes_local() {
    let mut session = MatchSession::default();
    session.enter_network(super::NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(network_fixture(), true, Some(7), false)
        .unwrap();
    session.set_network_player_ready(0, true).unwrap();
    session.set_network_map_status(0, 2).unwrap();
    let mut options = session.network_setup().unwrap().options.clone();
    options.short_game = !options.short_game;
    session.set_network_options(options).unwrap();
    assert!(session.network_player_ready(0));
    assert_eq!(session.network_map_status(0), Some(2));
    session.set_network_player_ready(0, false).unwrap();
    assert_eq!(session.network_map_status(0), Some(2));
    session.remove_network_participant(0).unwrap();
    assert_eq!(session.network_setup().unwrap().local_player_index, 0);
    assert_eq!(session.local_player_name(), Some("Guest"));
    assert!(
        session
            .network_setup()
            .unwrap()
            .house_roster_is_consistent()
    );
}

/// In a VERA room the host drags an AI to another team, then changes its
/// difficulty: it stays on that team. The row change used to reset the
/// team, so the AI jumped back to the first team box.
#[test]
fn a_vera_room_ai_keeps_its_team_when_its_difficulty_changes() {
    use crate::skirmish_launch::{AiDifficulty, LaunchTeam};
    let mut session = MatchSession::default();
    session.enter_network(super::NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(network_fixture(), true, Some(7), true)
        .unwrap();
    session
        .choose_network_row_kind(0, super::NetworkRowKind::Ai(AiDifficulty::Easy))
        .unwrap();
    let mut slot = session.network_row_choices(0).unwrap();
    slot.team = LaunchTeam::Team(1);
    session.set_network_row_choices(0, slot).unwrap();
    session
        .choose_network_row_kind(0, super::NetworkRowKind::Ai(AiDifficulty::Hard))
        .unwrap();
    assert_eq!(session.network_display_ai(0), Some(AiDifficulty::Hard));
    assert_eq!(session.network_row_choices(0).unwrap().team, LaunchTeam::Team(1));
}

#[test]
fn kick_unbinds_row_but_departure_owns_source_roster_compaction() {
    let mut session = MatchSession::default();
    session.enter_network(super::NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(network_fixture(), true, Some(7), false)
        .unwrap();
    session.set_network_player_ready(0, true).unwrap();
    session.set_network_map_status(0, 2).unwrap();
    let kicked = session
        .set_network_row_kind(
            0,
            super::NetworkRowKind::Ai(crate::skirmish_launch::AiDifficulty::Easy),
        )
        .unwrap()
        .unwrap();
    assert_eq!(kicked.raw_slot_index, Some(0));
    let setup = session.network_setup().unwrap();
    assert_eq!(setup.humans.len(), 2);
    assert_eq!(setup.humans[0].raw_slot_index, None);
    assert_eq!(setup.local_player_index, 1);
    assert_eq!(setup.required_start_count(), 3);
    assert!(setup.house_roster_is_consistent());
    assert!(session.network_player_ready(0));
    assert_eq!(session.network_map_status(0), Some(2));
    let mut rng = crate::sim::rng::SimRng::new(11);
    let resolved = setup.resolve_shell_random_assignments(&mut rng);
    assert_eq!(resolved.humans[0].name, kicked.name);
    session.accept_network_assignments(resolved).unwrap();
    session.remove_network_participant(0).unwrap();
    let setup = session.network_setup().unwrap();
    assert_eq!(setup.humans.len(), 1);
    assert_eq!(setup.local_player_index, 0);
    assert_eq!(setup.required_start_count(), 2);
    assert!(setup.house_roster_is_consistent());
}

#[test]
fn shared_start_rows_leave_a_second_start_for_an_opponent() {
    use super::SeatPick;
    use crate::app::match_protocol::network_setup::starts_needed;
    use crate::skirmish_launch::LaunchStartPosition::{Auto, Position};
    use crate::ui::multiplayer_setup::SetupFlavor;

    let mut launch = network_fixture();
    launch.local_player_index = 0;
    let mode = launch.mode.clone();
    let mut session = MatchSession::default();
    session.enter_network(super::NetworkReturnContext::Wol);
    session
        .accept_network_setup(launch, true, Some(7), true)
        .unwrap();
    session
        .select_network_map(mode, "TWO.MAP".into(), 2)
        .unwrap();
    session.set_network_teams(None).unwrap();
    session.set_network_people_limit(4).unwrap();
    session.set_network_spectators(false).unwrap();
    session
        .set_network_seat_picks(&[0, 1].map(|row| (row, SeatPick::Start(Auto))))
        .unwrap();
    assert_eq!(session.network_join_row(false), None);
    session
        .set_network_seat_picks(&[0, 1].map(|row| (row, SeatPick::Start(Position(1)))))
        .unwrap();
    assert_eq!(session.network_join_row(false), Some((2, false)));
    assert_eq!(session.network_ai_seat(), Some(2));
    let mut third = session.network_setup().unwrap().humans[0].clone();
    third.raw_slot_index = Some(2);
    third.slot.start_position = Auto;
    third.name = "Third".into();
    session.add_network_participant(third).unwrap();
    assert_eq!(session.network_join_row(false), None);
    assert!(!session.network_over_capacity());
    assert_eq!(session.network_people_capacity(), Some(3));
    // The opponent stays in row 2. Losing one controller does not free
    // either map start, even though row 1 is now open in the roster.
    let mut departed = session.clone();
    departed.remove_network_participant(1).unwrap();
    assert_eq!(departed.network_people_capacity(), Some(2));
    assert_eq!(departed.network_join_row(false), None);
    assert_eq!(departed.network_ai_seat(), None);
    departed.remove_network_participant(1).unwrap();
    assert_eq!(departed.network_join_row(false), Some((1, false)));
    for flavor in [SetupFlavor::Lan, SetupFlavor::Wol] {
        assert_eq!(
            starts_needed(session.network_setup().unwrap(), false, flavor),
            2
        );
    }

    session
        .set_network_seat_picks(&[(1, SeatPick::Start(Auto))])
        .unwrap();
    for flavor in [SetupFlavor::Lan, SetupFlavor::Wol] {
        assert_eq!(
            starts_needed(session.network_setup().unwrap(), false, flavor),
            3
        );
    }
}

#[test]
fn shared_start_rows_survive_team_changes_and_smaller_maps_with_a_human_or_ai_opponent() {
    use super::{NetworkRowKind, SeatPick};
    use crate::skirmish_launch::{
        AiDifficulty,
        LaunchStartPosition::{Auto, Position},
    };

    for ai in [false, true] {
        let mut launch = network_fixture();
        launch.local_player_index = 0;
        let mode = launch.mode.clone();
        let mut session = MatchSession::default();
        session.enter_network(super::NetworkReturnContext::Wol);
        session
            .accept_network_setup(launch, true, Some(7), true)
            .unwrap();
        session
            .select_network_map(mode.clone(), "Three.map".into(), 3)
            .unwrap();
        session
            .set_network_seat_picks(&[0, 1].map(|row| (row, SeatPick::Start(Position(1)))))
            .unwrap();
        if ai {
            session
                .set_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Normal))
                .unwrap();
        } else {
            let mut third = session.network_setup().unwrap().humans[0].clone();
            third.raw_slot_index = Some(2);
            third.slot.start_position = Auto;
            third.name = "Opponent".into();
            session.add_network_participant(third).unwrap();
        }
        session
            .select_network_map(mode.clone(), "Two.map".into(), 2)
            .unwrap();
        session.set_network_teams(Some(2)).unwrap();
        session.set_network_teams(None).unwrap();
        session
            .select_network_map(mode, "Two.map".into(), 2)
            .unwrap();
        let launch = session.network_setup().unwrap();
        assert!(launch.humans.iter().all(|human| !human.is_observer()));
        assert_eq!(launch.humans.len() + launch.opponents.len(), 3);
        assert_eq!(
            launch.human_start_owners().count() + launch.opponents.len(),
            2
        );
        assert_eq!(session.network_free_row(false), None);
        assert_eq!(session.network_people_capacity(), Some(3));
        if ai {
            assert_eq!(session.free_network_seat_for_newcomer().unwrap(), Some(2));
            assert_eq!(session.network_join_row(false), Some((2, false)));
        }
    }
}

#[test]
fn open_rows_and_over_capacity_follow_the_wol_slot_tests() {
    // 0x5E9510 and 0x5E95E0 scan min(8, the options' raw capacity).
    let mut session = MatchSession::default();
    session.enter_network(super::NetworkReturnContext::Wol);
    let launch = network_fixture();
    session
        .accept_network_setup(launch.clone(), false, Some(7), false)
        .unwrap();
    // Before any options the raw capacity is 8: rows 2..7 are Open.
    assert!(!session.network_no_open_player_row());
    let options =
        |session: &mut MatchSession, vacancies: [super::NetworkVacancy; 8], capacity: i32| {
            session
                .accept_network_host_setup(launch.clone(), vacancies, capacity, None, false)
                .unwrap();
            let metadata = super::NetworkMapMetadata {
                display_name: "Map".into(),
                player_capacity: capacity,
                official: true,
                byte_length: 1,
                digest: "D".into(),
                source_sha256: String::new(),
                effective_digest: String::new(),
            };
            session
                .accept_network_map_metadata(metadata, None, true)
                .unwrap();
        };
    let open = [super::NetworkVacancy::Open; 8];
    options(&mut session, open, 4);
    assert!(!session.network_no_open_player_row());
    assert!(!session.network_over_capacity());
    // Two humans fill a two-row map: no Open row, not over-full.
    options(&mut session, open, 2);
    assert!(session.network_no_open_player_row());
    assert!(!session.network_over_capacity());
    // Closed rows are not Open.
    let mut closed = open;
    closed[2] = super::NetworkVacancy::Closed;
    closed[3] = super::NetworkVacancy::Closed;
    options(&mut session, closed, 4);
    assert!(session.network_no_open_player_row());
    // A third node on a two-row map is over-full.
    options(&mut session, open, 2);
    let mut third = session.network_setup().unwrap().humans[0].clone();
    third.name = "Third".into();
    third.raw_slot_index = Some(2);
    session.add_network_participant(third).unwrap();
    assert!(session.network_over_capacity());
}

#[test]
fn map_metadata_has_independent_verification_gate_and_transferred_filename_authority() {
    let mut session = MatchSession::default();
    session.enter_network(super::NetworkReturnContext::LanLobby);
    let launch = network_fixture();
    session
        .accept_network_setup(launch.clone(), false, Some(7), false)
        .unwrap();
    let mut metadata = super::NetworkMapMetadata {
        display_name: "Advertised title".into(),
        player_capacity: 8,
        official: false,
        byte_length: 83573,
        digest: "CaseSensitive".into(),
        source_sha256: String::new(),
        effective_digest: String::new(),
    };
    assert!(
        session
            .network_map_requires_verification(&launch, &metadata)
            .unwrap()
    );
    session
        .accept_network_map_metadata(metadata.clone(), Some("Local title"), true)
        .unwrap();
    let mut changed_options = launch.clone();
    changed_options.options.short_game = !changed_options.options.short_game;
    assert!(
        !session
            .network_map_requires_verification(&changed_options, &metadata)
            .unwrap(),
        "general options do not repeat file probing/K publication"
    );
    let mut case_only = launch.clone();
    let file = case_only.selected_map_file.as_mut().unwrap();
    *file = if file.to_ascii_lowercase() == *file {
        file.to_ascii_uppercase()
    } else {
        file.to_ascii_lowercase()
    };
    assert_ne!(case_only.selected_map_file, launch.selected_map_file);
    assert!(
        !session
            .network_map_requires_verification(&case_only, &metadata)
            .unwrap(),
        "native filename comparison ignores case"
    );
    metadata.display_name = "Title-only packet".into();
    assert!(
        !session
            .network_map_requires_verification(&launch, &metadata)
            .unwrap()
    );
    session
        .accept_network_map_metadata(metadata.clone(), None, false)
        .unwrap();
    assert_eq!(
        session.network_map_metadata().unwrap().display_name,
        "Local title"
    );
    metadata.player_capacity = 2;
    assert!(
        session
            .network_map_requires_verification(&launch, &metadata)
            .unwrap()
    );
    session
        .accept_network_host_setup(
            launch.clone(),
            [super::NetworkVacancy::Open; 8],
            2,
            Some(7),
            false,
        )
        .unwrap();
    session
        .accept_network_map_metadata(metadata.clone(), None, true)
        .unwrap();
    assert_eq!(
        session.network_map_metadata().unwrap().display_name,
        "Title-only packet"
    );
    assert!(
        !session
            .network_map_requires_verification(&launch, &metadata)
            .unwrap()
    );
    assert_eq!(metadata.admission("CONTROLLED.MAP", false).status(), 2);
    assert!(
        metadata
            .admission("CONTROLLED.MAP", false)
            .accept_eligible()
    );
    metadata.official = true;
    assert_eq!(metadata.admission("CONTROLLED.MAP", false).status(), 0);
    assert!(
        !metadata
            .admission("CONTROLLED.MAP", false)
            .accept_eligible()
    );
    assert_eq!(metadata.admission("RandMap.Sed", false).status(), 1);
    assert_eq!(metadata.admission("CONTROLLED.MAP", true).status(), 1);
    session
        .accept_prepared_network_map_filename("CONTROLLED.MAP".into())
        .unwrap();
    session.prepare_network_timing(2, || 0).unwrap();
    let startup = session.freeze_network_start(13, None).unwrap();
    let crate::app::match_bootstrap::LoadingStartup::Network(prepared) = startup else {
        panic!("network");
    };
    assert_eq!(
        prepared.launch_session().selected_map_file.as_deref(),
        Some("CONTROLLED.MAP")
    );
    assert!(
        session
            .accept_prepared_network_map_filename("OTHER.MAP".into())
            .is_err()
    );
    session.return_to_network_lobby();
    assert!(session.network_map_metadata().is_none());
}

/// Dropships opens off in every new room; the room its host gets back after
/// the match keeps it, and nobody else's does.
#[test]
fn a_room_back_after_a_match_keeps_its_hosts_dropships() {
    use super::NetworkReturnContext::{LanLobby, Wol};
    use super::NetworkRoomReturn;

    for context in [LanLobby, Wol] {
        for (host, ticked) in [(true, true), (true, false), (false, true)] {
            let mut launch = network_fixture();
            launch.local_player_index = usize::from(!host);
            let new_room = launch.clone();
            launch.options.host_rules.dropship_loadout = ticked;
            let mut session = MatchSession::default();
            session.enter_network(context);
            session
                .accept_network_setup(launch, host, None, true)
                .unwrap();
            let dropships = session.hosts_network_dropships();
            assert_eq!(dropships, host && ticked);
            session.prepare_network_timing(2, || 0).unwrap();
            session.freeze_network_start(73, None).unwrap();
            session.set_network_room_return(match context {
                LanLobby => NetworkRoomReturn::LanHost {
                    dropships,
                    campaign: None,
                },
                Wol => NetworkRoomReturn::Wol {
                    dropships,
                    cooperative: None,
                    campaign: None,
                },
            });
            session.return_to_network_lobby();
            let room_return = session.take_network_room_return();
            assert_eq!(room_return.dropships(), host && ticked);

            // A room that could not open has no setup to change.
            session.keep_network_dropships();
            assert!(session.network_setup().is_none());

            session
                .accept_network_setup(new_room, host, None, true)
                .unwrap();
            assert!(!session.hosts_network_dropships());
            if room_return.dropships() {
                session.keep_network_dropships();
            }
            assert_eq!(session.hosts_network_dropships(), host && ticked);
        }
    }

    // A guest's options stay the host's to change.
    let mut guest = MatchSession::default();
    guest.enter_network(LanLobby);
    guest
        .accept_network_setup(network_fixture(), false, None, true)
        .unwrap();
    guest.keep_network_dropships();
    let options = &guest.network_setup().unwrap().options;
    assert!(!options.host_rules.dropship_loadout);
}

#[test]
fn host_packet_preserves_admission_and_rejects_source_identity_changes_atomically() {
    let mut session = MatchSession::default();
    session.enter_network(super::NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(network_fixture(), false, Some(7), false)
        .unwrap();
    session.set_network_player_ready(0, true).unwrap();
    session.set_network_player_ready(1, true).unwrap();
    session.set_network_map_status(0, 2).unwrap();
    let mut incoming = session.network_setup().unwrap().clone();
    incoming.options.short_game = !incoming.options.short_game;
    incoming.humans[0].role = crate::skirmish_launch::LaunchHumanRole::Player { group: 2 };
    let vacancies = [super::NetworkVacancy::Closed; 8];
    session
        .accept_network_host_setup(incoming, vacancies, 4, Some(7), false)
        .unwrap();
    assert!(session.network_player_ready(0));
    assert!(session.network_player_ready(1));
    assert_eq!(session.network_map_status(0), Some(2));
    assert_eq!(session.network_setup_capacity(), Some(4));
    assert_eq!(session.network_observer_row(), Some(7));
    assert_eq!(
        session.network_vacancy(7),
        Some(super::NetworkVacancy::Closed)
    );
    let accepted = session.clone();
    let mut reordered = session.network_setup().unwrap().clone();
    reordered.humans.swap(0, 1);
    assert!(
        session
            .accept_network_host_setup(reordered, vacancies, 4, Some(7), false)
            .is_err()
    );
    assert_eq!(session, accepted);
    session.set_network_player_ready(1, false).unwrap();
    assert!(session.network_player_ready(0));
    assert!(!session.network_player_ready(1));
}

#[test]
fn mode_role_is_distinct_from_team_and_assignment_cannot_change_selected_start() {
    use crate::skirmish_launch::{LaunchHumanRole, LaunchStartPosition};
    let mut session = MatchSession::default();
    session.enter_network(super::NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(network_fixture(), true, Some(7), false)
        .unwrap();
    let team = session.network_setup().unwrap().humans[0].slot.team;
    session
        .accept_network_human_role(0, LaunchHumanRole::Player { group: 2 })
        .unwrap();
    assert_eq!(session.network_setup().unwrap().humans[0].slot.team, team);
    let mut resolved = session.network_setup().unwrap().clone();
    resolved.humans[0].slot.start_position = LaunchStartPosition::Position(3);
    assert!(session.accept_network_assignments(resolved).is_err());
    session
        .accept_network_human_role(0, LaunchHumanRole::Observer)
        .unwrap();
    assert!(
        session
            .network_setup()
            .unwrap()
            .house_roster_is_consistent()
    );
    assert!(session.network_setup().unwrap().humans[0].is_observer());
    assert!(
        session
            .accept_network_human_role(0, LaunchHumanRole::Player { group: -1 })
            .is_err()
    );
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
fn process_start_counts_no_games_and_hands_out_correlation_one_first() {
    let mut session = MatchSession::default();
    assert_eq!(session.finished_games(), 0);
    let first = session
        .next_match_correlation()
        .expect("zero stays reserved");
    let second = session.next_match_correlation().expect("the next identity");
    assert_eq!((first.get(), second.get()), (1, 2));
    session.finish_game();
    session.finish_game();
    assert_eq!(session.finished_games(), 2, "the score screen's `Game: n`");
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

fn two_player_room(context: super::NetworkReturnContext, teams: Option<u8>) -> MatchSession {
    use crate::skirmish_launch::LaunchStartPosition::Position;
    let mut launch = network_fixture();
    launch.local_player_index = 0;
    let mode = launch.mode.clone();
    let mut room = MatchSession::default();
    room.enter_network(context);
    room.accept_network_setup(launch, true, Some(7), true)
        .unwrap();
    room.select_network_map(mode, "TWO.MAP".into(), 2).unwrap();
    room.set_network_teams(teams).unwrap();
    room.set_network_people_limit(4).unwrap();
    room.set_network_spectators(true).unwrap();
    room.set_network_seat_picks(&[0, 1].map(|row| (row, super::SeatPick::Start(Position(row)))))
        .unwrap();
    room
}

/// What a start draws for the Random picks goes with it when it fails, for
/// each seat still in the room. A pick made since the draw stays.
#[test]
fn a_failed_start_gives_the_random_picks_back() {
    use super::{NetworkReturnContext, NetworkRowKind, SeatPick};
    use crate::skirmish_launch::LaunchStartPosition::{Auto, Position};
    use crate::skirmish_launch::{AiDifficulty, LaunchCountry, SkirmishLaunchMode};

    let mut room = two_player_room(NetworkReturnContext::Wol, None);
    let mode = room.network_setup().unwrap().mode.clone();
    room.select_network_map(mode, "FOUR.MAP".into(), 4).unwrap();
    room.choose_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Normal))
        .unwrap();
    let mut watcher = room.network_setup().unwrap().humans[1].clone();
    watcher.name = "Watcher".into();
    watcher.raw_slot_index = Some(29);
    watcher.set_observer(true);
    room.add_network_participant(watcher).unwrap();
    for human in &mut room.editable_network_setup().unwrap().humans {
        human.slot.country_random = true;
        human.slot.color_random = true;
        human.slot.start_position = Auto;
    }
    let picked = room.network_setup().unwrap().clone();
    assert!(picked.opponents[0].country_random && picked.opponents[0].color_random);
    assert!(!room.undo_wol_start(), "no start drew anything");

    // As the host's Start does: starts by team first, then the draw.
    let start = |room: &mut MatchSession| {
        room.set_network_seat_picks(&[1, 2].map(|row| (row, SeatPick::Start(Position(row)))))
            .unwrap();
        let mut rng = crate::sim::rng::SimRng::new(11);
        let setup = room.network_setup().unwrap();
        let drawn = setup.resolve_shell_random_assignments(&mut rng);
        room.accept_network_assignments(drawn).unwrap();
        room.keep_start_draw(picked.clone());
        let launch = room.network_setup().unwrap();
        let mut slots = launch.humans.iter().map(|human| human.slot.clone());
        assert!(!slots.any(|slot| slot.country_random || slot.color_random));
        assert!(!launch.opponents[0].country_random && !launch.opponents[0].color_random);
    };
    start(&mut room);
    assert!(room.undo_wol_start());
    assert_eq!(room.network_setup(), Some(&picked));
    assert!(!room.undo_wol_start(), "it is undone once");

    // While the countdown ran the guest picked a country and the watcher left.
    start(&mut room);
    let mut choices = room.network_row_choices(1).unwrap();
    choices.country = if choices.country == LaunchCountry::France {
        LaunchCountry::Korea
    } else {
        LaunchCountry::France
    };
    let country = choices.country;
    room.accept_network_peer_choices(1, choices, false, None)
        .unwrap();
    room.remove_network_participant(2).unwrap();
    assert!(room.undo_wol_start());
    let launch = room.network_setup().unwrap();
    let guest = &launch.humans[1].slot;
    assert_eq!((guest.country, guest.country_random), (country, false));
    assert!(guest.color_random);
    assert_eq!(guest.start_position, Auto);
    assert_eq!(launch.humans[0], picked.humans[0]);
    assert_eq!(launch.opponents, picked.opponents);

    // A start of another mode is not the one that drew.
    start(&mut room);
    room.editable_network_setup().unwrap().mode = SkirmishLaunchMode::stock(2).unwrap();
    let launch = room.network_setup().cloned();
    assert!(!room.undo_wol_start());
    assert_eq!(room.network_setup(), launch.as_ref());
}

#[test]
fn rotating_spectators_keep_one_vacancy_without_moving_the_survivor() {
    use super::NetworkReturnContext;
    for context in [NetworkReturnContext::LanLobby, NetworkReturnContext::Wol] {
        for teams in [None, Some(2)] {
            let mut room = two_player_room(context, teams);
            let players = room.network_setup().unwrap().humans.clone();
            let mut previous = None;
            for n in 0..60 {
                let (row, observer) = room.network_join_row(false).expect("space for a spectator");
                assert!(observer);
                assert_eq!(room.network_join_row(true), Some((row, true)));
                if n < 28 {
                    assert_eq!(row, n + 2);
                }
                if n == 28 {
                    assert_eq!(row, 2);
                }
                let mut human = players[1].clone();
                human.set_observer(true);
                human.name = format!("Spectator{n}");
                human.raw_slot_index = Some(row);
                human.slot.start_position = crate::skirmish_launch::LaunchStartPosition::Auto;
                let index = room.add_network_participant(human).unwrap();
                room.set_network_player_ready(index, true).unwrap();
                if let Some(old) = previous {
                    assert_eq!(room.network_join_row(false), None);
                    assert_eq!(
                        room.network_setup().unwrap().humans[2].raw_slot_index,
                        Some(old)
                    );
                    if n == 28 {
                        // The kicked spectator still counts until the leave arrives.
                        assert!(
                            room.choose_network_row_kind(old, super::NetworkRowKind::Closed)
                                .unwrap()
                                .is_some()
                        );
                        assert_eq!(room.network_join_row(true), None);
                    }
                    room.remove_network_participant(2).unwrap();
                }
                let people = &room.network_setup().unwrap().humans;
                assert_eq!(&people[..2], players);
                assert_eq!(people[2].raw_slot_index, Some(row));
                assert!(room.network_player_ready(2));
                assert_eq!(room.network_people_capacity(), Some(4));
                previous = Some(row);
            }
        }
    }
}

#[test]
fn a_spectator_gap_respects_waiting_rows_player_closures_and_a_final_ai() {
    use super::{NetworkPhase, NetworkReturnContext, NetworkRowKind, NetworkVacancy};
    use crate::skirmish_launch::AiDifficulty;
    let mut room = two_player_room(NetworkReturnContext::Wol, Some(2));
    room.remove_network_participant(1).unwrap();
    room.choose_network_row_kind(1, NetworkRowKind::Closed)
        .unwrap();
    let NetworkPhase::Setup { vacancies, .. } = &mut room.network.as_mut().unwrap().phase else {
        panic!("editable room")
    };
    vacancies[2] = NetworkVacancy::Waiting;
    room.choose_network_row_kind(29, NetworkRowKind::Ai(AiDifficulty::Normal))
        .unwrap();
    assert_eq!(room.network_free_row(true), Some(3));
    assert_eq!(room.network_join_row(false), Some((3, true)));
    assert_eq!(room.free_network_seat_for_newcomer().unwrap(), None);
    assert_eq!(room.network_display_ai(29), Some(AiDifficulty::Normal));
    room.set_network_spectators(false).unwrap();
    assert_eq!(room.network_free_row(true), None);
    room.set_network_spectators(true).unwrap();
    assert_eq!(room.network_free_row(true), Some(3));
    room.choose_network_row_kind(29, NetworkRowKind::Closed)
        .unwrap();
    assert_eq!(room.network_free_row(true), Some(3));
    assert_eq!(room.network_vacancy(1), Some(NetworkVacancy::Closed));
    assert_eq!(room.network_vacancy(2), Some(NetworkVacancy::Waiting));
}

#[test]
fn a_pending_departure_cannot_spend_an_ai_seat_before_admission_is_possible() {
    use super::{NetworkReturnContext, NetworkRowKind};
    use crate::skirmish_launch::AiDifficulty;
    for context in [NetworkReturnContext::LanLobby, NetworkReturnContext::Wol] {
        let mut room = two_player_room(context, None);
        let mode = room.network_setup().unwrap().mode.clone();
        room.select_network_map(mode, "FULL.MAP".into(), 30)
            .unwrap();
        room.set_network_spectators(false).unwrap();
        assert!(
            room.choose_network_row_kind(1, NetworkRowKind::Open)
                .unwrap()
                .is_some()
        );
        for row in 1..30 {
            room.choose_network_row_kind(row, NetworkRowKind::Ai(AiDifficulty::Normal))
                .unwrap();
        }
        let before = room.clone();
        assert_eq!(room.network_join_row(false), None);
        assert_eq!(room.free_network_seat_for_newcomer().unwrap(), None);
        assert_eq!(room, before);
        room.remove_network_participant(1).unwrap();
        assert_eq!(room.free_network_seat_for_newcomer().unwrap(), Some(29));
        assert_eq!(room.network_join_row(false), Some((29, false)));
    }
}

#[test]
fn a_closed_player_seat_is_not_advertised_as_a_spectator_vacancy() {
    use super::{NetworkReturnContext, NetworkRowKind};
    use crate::skirmish_launch::AiDifficulty;
    for teams in [None, Some(2)] {
        let mut room = two_player_room(NetworkReturnContext::Wol, teams);
        let mode = room.network_setup().unwrap().mode.clone();
        room.select_network_map(mode, "WIDE.MAP".into(), 29)
            .unwrap();
        for row in 2..29 {
            room.choose_network_row_kind(row, NetworkRowKind::Closed)
                .unwrap();
        }
        assert_eq!(room.network_people_limit(), Some(4));
        assert_eq!(room.network_people_capacity(), Some(3));
        assert_eq!(room.network_join_row(true), Some((29, true)));
        let mut watcher = room.network_setup().unwrap().humans[1].clone();
        watcher.name = "Watcher".into();
        watcher.raw_slot_index = Some(29);
        watcher.set_observer(true);
        room.add_network_participant(watcher).unwrap();
        assert_eq!(room.network_people_capacity(), Some(3));
        assert_eq!(room.network_join_row(false), None);
        assert_eq!(room.network_newcomer_ai_seat(), None);

        // A computer is replaceable and an opened player seat is usable.
        room.choose_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Normal))
            .unwrap();
        assert_eq!(room.network_people_capacity(), Some(4));
        assert_eq!(room.network_newcomer_ai_seat(), Some(2));
        room.choose_network_row_kind(3, NetworkRowKind::Open)
            .unwrap();
        assert_eq!(room.network_people_capacity(), Some(4));
        room.set_network_people_limit(30).unwrap();
        assert_eq!(room.network_people_capacity(), Some(5));
        assert_eq!(room.network_join_row(false), Some((3, false)));
    }
}

#[test]
fn leaving_a_former_extra_row_releases_a_player_seat_on_the_larger_map() {
    use super::{NetworkReturnContext, NetworkRowKind, NetworkVacancy};
    use crate::skirmish_launch::{LaunchStartPosition, LaunchTeam};
    for context in [NetworkReturnContext::LanLobby, NetworkReturnContext::Wol] {
        let mut room = two_player_room(context, Some(2));
        room.set_network_people_limit(5).unwrap();
        let mut watcher = room.network_setup().unwrap().humans[1].clone();
        watcher.set_observer(true);
        watcher.slot.start_position = LaunchStartPosition::Auto;
        for row in [2, 3, 4] {
            watcher.name = format!("Watcher{row}");
            watcher.raw_slot_index = Some(row);
            room.add_network_participant(watcher.clone()).unwrap();
        }
        room.remove_network_participant(2).unwrap();
        assert_eq!(room.network_vacancy(2), Some(NetworkVacancy::Closed));
        // The last spectator moves from row 4 to row 2 and keeps
        // participant index 3. The new map makes row 2 a player seat.
        let mut slot = watcher.slot.clone();
        slot.team = LaunchTeam::Team(0);
        slot.color_random = true;
        if context == NetworkReturnContext::Wol {
            room.accept_network_peer_choices(3, slot, false, None)
                .unwrap();
        } else {
            room.accept_lan_peer_choices(3, slot, false).unwrap();
        }
        let launch = room.network_setup().unwrap();
        assert_eq!(launch.humans[3].raw_slot_index, Some(2));
        assert!(!launch.humans[3].is_observer());
        room.select_network_map(launch.mode.clone(), "THREE.MAP".into(), 3)
            .unwrap();
        room.set_network_teams(None).unwrap();

        let mut closed = room.clone();
        closed
            .choose_network_row_kind(2, NetworkRowKind::Closed)
            .unwrap();
        closed.remove_network_participant(3).unwrap();
        assert_eq!(closed.network_vacancy(2), Some(NetworkVacancy::Closed));
        room.remove_network_participant(3).unwrap();
        assert_eq!(
            room.network_setup().unwrap().humans[2].raw_slot_index,
            Some(3)
        );
        assert_eq!(room.network_vacancy(2), Some(NetworkVacancy::Open));
        assert_eq!(room.network_join_row(false), Some((2, false)));
    }
}

#[test]
fn the_spectator_on_the_last_playable_seat_can_join_in_place() {
    use super::{NetworkReturnContext, NetworkRowKind};
    use crate::skirmish_launch::{AiDifficulty, LaunchStartPosition, LaunchTeam};
    for context in [NetworkReturnContext::LanLobby, NetworkReturnContext::Wol] {
        let mut room = two_player_room(context, None);
        let mut watcher = room.network_setup().unwrap().humans[1].clone();
        watcher.name = "Watcher".into();
        watcher.raw_slot_index = Some(2);
        watcher.set_observer(true);
        watcher.slot.start_position = LaunchStartPosition::Auto;
        watcher.slot.color_random = true;
        let choices = watcher.slot.clone();
        room.add_network_participant(watcher).unwrap();
        let join = |room: &mut MatchSession| {
            if context == NetworkReturnContext::Wol {
                room.accept_network_peer_choices(2, choices.clone(), false, None)
                    .unwrap()
            } else {
                room.accept_lan_peer_choices(2, choices.clone(), false)
                    .unwrap()
            }
        };
        // Two occupied starts on the small map. Keep the request queued.
        join(&mut room);
        assert_eq!(room.network_queue_place(2), Some(1));
        assert_eq!(room.network_queue_next(), None);
        let mode = room.network_setup().unwrap().mode.clone();
        room.select_network_map(mode, "THIRTY.MAP".into(), 30)
            .unwrap();
        for row in 3..30 {
            room.choose_network_row_kind(row, NetworkRowKind::Ai(AiDifficulty::Normal))
                .unwrap();
        }
        assert!(room.network_no_open_player_row());
        assert_eq!(room.network_join_row(false), None);
        assert_eq!(room.network_queue_next(), Some(2));
        let change = join(&mut room);
        assert!(change.roster && change.options);
        assert!(room.network_queue().is_empty());
        let launch = room.network_setup().unwrap();
        assert!(!launch.humans[2].is_observer());
        assert_eq!(launch.humans[2].raw_slot_index, Some(2));
        assert_eq!(launch.humans[2].slot.team, LaunchTeam::None);
        assert_eq!(
            launch.human_start_owners().count() + launch.opponents.len(),
            30
        );
        super::validate_network_rows(launch).unwrap();
    }
}

#[test]
fn watching_from_a_dedicated_host_row_does_not_supply_a_start() {
    use super::{NetworkReturnContext, NetworkRowKind};
    use crate::skirmish_launch::AiDifficulty;
    let mut launch = network_fixture();
    launch.local_player_index = 0;
    launch.humans[0].set_observer(true);
    let mode = launch.mode.clone();
    let mut room = MatchSession::default();
    room.enter_network(NetworkReturnContext::LanLobby);
    room.accept_network_setup(launch, true, Some(0), true)
        .unwrap();
    room.select_network_map(mode, "TWO.MAP".into(), 2).unwrap();
    room.set_network_teams(None).unwrap();
    assert_eq!(room.network_player_row_limit(), 3);
    room.choose_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Normal))
        .unwrap();
    let slot = room.network_setup().unwrap().local_player().slot.clone();
    room.move_network_host(slot, false).unwrap();
    assert!(room.network_setup().unwrap().local_player().is_observer());
    assert_eq!(room.network_queue_place(0), Some(1));
    assert_eq!(room.network_queue_next(), None);
    room.choose_network_row_kind(2, NetworkRowKind::Open)
        .unwrap();
    assert_eq!(room.network_queue_next(), Some(0));
    let slot = room.network_setup().unwrap().local_player().slot.clone();
    let mut small = room.clone();
    small.move_network_host(slot.clone(), false).unwrap();
    assert!(!small.network_setup().unwrap().local_player().is_observer());
    assert_eq!(small.network_free_row(false), None);
    let mode = room.network_setup().unwrap().mode.clone();
    room.set_network_spectators(true).unwrap();
    let mut watcher = room.network_setup().unwrap().humans[1].clone();
    watcher.name = "Watcher".into();
    watcher.raw_slot_index = Some(3);
    watcher.set_observer(true);
    room.add_network_participant(watcher.clone()).unwrap();
    room.select_network_map(mode, "LARGE.MAP".into(), 29)
        .unwrap();
    room.move_network_host(slot, false).unwrap();
    for row in 0..30 {
        if room.network_vacancy(row) == Some(super::NetworkVacancy::Open) {
            room.choose_network_row_kind(row, NetworkRowKind::Ai(AiDifficulty::Normal))
                .unwrap();
        }
    }
    let launch = room.network_setup().unwrap();
    assert_eq!(
        launch.human_start_owners().count() + launch.opponents.len(),
        29
    );
    room.accept_lan_peer_choices(2, watcher.slot, false)
        .unwrap();
    assert_eq!(room.network_queue_place(2), Some(1));
    assert_eq!(room.network_queue_next(), None);
}

#[test]
fn the_host_observer_row_cannot_keep_an_extra_army_on_a_smaller_map() {
    use super::{NetworkReturnContext, NetworkRowKind, SeatPick};
    use crate::skirmish_launch::{
        AiDifficulty,
        LaunchStartPosition::{Auto, Position},
    };
    let mut launch = network_fixture();
    launch.local_player_index = 0;
    launch.humans[0].set_observer(true);
    let mode = launch.mode.clone();
    let mut room = MatchSession::default();
    room.enter_network(NetworkReturnContext::Wol);
    room.accept_network_setup(launch, true, Some(0), true)
        .unwrap();
    room.select_network_map(mode.clone(), "TWO.MAP".into(), 2)
        .unwrap();
    room.set_network_teams(None).unwrap();
    room.set_network_spectators(true).unwrap();
    let slot = room.network_setup().unwrap().local_player().slot.clone();
    room.move_network_host(slot, false).unwrap();
    room.select_network_map(mode.clone(), "FOUR.MAP".into(), 4)
        .unwrap();
    assert_eq!(room.network_ai_seat(), Some(0));
    let ai = NetworkRowKind::Ai(AiDifficulty::Normal);
    let mut computers = room.clone();
    computers.choose_network_row_kind(0, ai).unwrap();
    computers
        .select_network_map(mode.clone(), "TWO.MAP".into(), 2)
        .unwrap();
    let setup = computers.network_setup().unwrap();
    assert_eq!(setup.human_start_owners().count(), 2);
    assert!(setup.opponents.is_empty());
    assert_eq!(setup.ai_player_count, 0);

    // The last guest can be on a lower row than the host. Keep the
    // existing pair together when a computer can give up its place.
    let mut guest = room.network_setup().unwrap().humans[1].clone();
    guest.name = "Extra".into();
    guest.raw_slot_index = Some(0);
    guest.slot.start_position = Auto;
    room.add_network_participant(guest).unwrap();
    let mut shared = room.clone();
    shared
        .set_network_seat_picks(&[1, 2].map(|row| (row, SeatPick::Start(Position(0)))))
        .unwrap();
    shared.choose_network_row_kind(3, ai).unwrap();
    shared
        .select_network_map(mode.clone(), "TWO.MAP".into(), 2)
        .unwrap();
    let setup = shared.network_setup().unwrap();
    assert!(setup.humans.iter().all(|person| !person.is_observer()));
    assert!(setup.opponents.is_empty());
    assert_eq!(setup.human_start_owners().count(), 2);

    room.set_network_teams(Some(2)).unwrap();
    room.select_network_map(mode, "TWO.MAP".into(), 2).unwrap();
    assert!(
        room.network_setup()
            .unwrap()
            .humans
            .iter()
            .all(|person| !person.is_observer())
    );
    room.set_network_teams(None).unwrap();
    let setup = room.network_setup().unwrap();
    assert_eq!(setup.human_start_owners().count(), 2);
    assert!(!setup.local_player().is_observer());
    assert!(setup.humans[2].is_observer());
    assert_eq!(setup.humans[2].raw_slot_index, Some(0));
}

#[test]
fn selecting_a_large_map_again_keeps_the_same_players_after_the_host_joins() {
    use super::{NetworkReturnContext, NetworkRowKind};
    use crate::skirmish_launch::AiDifficulty;
    for teams in [None, Some(2)] {
        let mut launch = network_fixture();
        launch.local_player_index = 0;
        launch.humans[0].set_observer(true);
        let mode = launch.mode.clone();
        let mut room = MatchSession::default();
        room.enter_network(NetworkReturnContext::LanLobby);
        room.accept_network_setup(launch, true, Some(0), true)
            .unwrap();
        room.select_network_map(mode.clone(), "THIRTY.MAP".into(), 30)
            .unwrap();
        room.set_network_teams(None).unwrap();
        room.set_network_spectators(true).unwrap();
        let host = room.network_setup().unwrap().local_player().slot.clone();
        room.move_network_host(host, false).unwrap();
        let mut sparse = room.clone();
        sparse
            .select_network_map(mode.clone(), "SPARSE.MAP".into(), 29)
            .unwrap();
        assert_eq!(sparse.network_free_row(true), Some(29));
        assert_eq!(sparse.network_join_row(true), Some((29, true)));
        assert_eq!(sparse.network_people_capacity(), Some(30));
        assert_eq!(sparse.network_ai_seat(), Some(0));
        room.choose_network_row_kind(0, NetworkRowKind::Ai(AiDifficulty::Normal))
            .unwrap();
        let mut guest = room.network_setup().unwrap().humans[1].clone();
        for row in 3..30 {
            guest.name = format!("Guest{row}");
            guest.raw_slot_index = Some(row);
            guest.slot.color_random = true;
            room.add_network_participant(guest.clone()).unwrap();
        }
        room.set_network_teams(teams).unwrap();
        for file in ["LARGE.MAP", "ANOTHER.MAP"] {
            assert!(
                room.select_network_map(mode.clone(), file.into(), 29)
                    .unwrap()
                    .is_empty()
            );
            room.set_network_teams(None).unwrap();
            let setup = room.network_setup().unwrap();
            assert_eq!(setup.human_start_owners().count(), 29);
            assert!(setup.opponents.is_empty());
            assert_eq!(setup.humans.last().unwrap().raw_slot_index, Some(29));
            assert_eq!(room.network_people_capacity(), Some(30));
            assert_eq!(room.network_join_row(true), Some((0, true)));
            assert_eq!(room.network_free_row(false), None);
        }
    }
}

#[test]
fn splitting_a_shared_start_leaves_one_of_two_watching_players_a_seat() {
    use super::{NetworkReturnContext, NetworkRowKind, SeatPick};
    use crate::skirmish_launch::{
        AiDifficulty,
        LaunchStartPosition::{Auto, Position},
    };
    let mut room = two_player_room(NetworkReturnContext::Wol, Some(2));
    room.set_network_seat_picks(&[(1, SeatPick::Start(Position(0)))])
        .unwrap();
    let mut watcher = room.network_setup().unwrap().humans[1].clone();
    watcher.set_observer(true);
    watcher.slot.start_position = Auto;
    for row in 2..4 {
        watcher.name = format!("Watcher{row}");
        watcher.raw_slot_index = Some(row);
        room.add_network_participant(watcher.clone()).unwrap();
    }
    for row in 4..30 {
        room.choose_network_row_kind(row, NetworkRowKind::Ai(AiDifficulty::Normal))
            .unwrap();
    }
    let mode = room.network_setup().unwrap().mode.clone();
    room.select_network_map(mode, "FOUR.MAP".into(), 4).unwrap();
    room.set_network_teams(None).unwrap();
    assert_eq!(room.network_setup().unwrap().opponents.len(), 1);
    room.set_network_seat_picks(&[(1, SeatPick::Start(Auto))])
        .unwrap();
    for index in [3, 2] {
        room.accept_network_peer_choices(index, watcher.slot.clone(), false, None)
            .unwrap();
    }
    let launch = room.network_setup().unwrap();
    assert!(!launch.humans[3].is_observer());
    assert_eq!(launch.humans[3].raw_slot_index, Some(3));
    assert_eq!(room.network_queue_place(2), Some(1));
    assert_eq!(room.network_queue_next(), None);
    assert_eq!(
        launch.human_start_owners().count() + launch.opponents.len(),
        4
    );
}

#[test]
fn moving_a_spectator_past_new_starts_skips_ai_and_pending_joins() {
    use super::{NetworkPhase, NetworkReturnContext, NetworkRowKind, NetworkVacancy};
    use crate::skirmish_launch::AiDifficulty;

    for context in [NetworkReturnContext::LanLobby, NetworkReturnContext::Wol] {
        let mut room = two_player_room(context, Some(2));
        let mut watcher = room.network_setup().unwrap().humans[1].clone();
        watcher.set_observer(true);
        for (row, name) in [(29, "Earlier"), (2, "Next")] {
            watcher.raw_slot_index = Some(row);
            watcher.name = name.into();
            room.add_network_participant(watcher.clone()).unwrap();
        }
        assert_eq!(room.network_ai_seat(), Some(3));
        room.choose_network_row_kind(3, NetworkRowKind::Ai(AiDifficulty::Normal))
            .unwrap();
        let NetworkPhase::Setup { vacancies, .. } = &mut room.network.as_mut().unwrap().phase
        else {
            panic!("editable room")
        };
        vacancies[4] = NetworkVacancy::Waiting;
        let mode = room.network_setup().unwrap().mode.clone();
        let removed = room
            .select_network_map(mode, "THREE.MAP".into(), 3)
            .unwrap();
        assert!(removed.is_empty());
        let setup = room.network_setup().unwrap();
        super::validate_network_rows(setup).unwrap();
        assert_eq!(setup.humans[2].raw_slot_index, Some(29));
        assert!(setup.humans[3].is_observer());
        assert_eq!(setup.humans[3].raw_slot_index, Some(5));
        assert_eq!(room.network_vacancy(2), Some(NetworkVacancy::Open));
        assert_eq!(room.network_display_ai(3), Some(AiDifficulty::Normal));
        assert_eq!(room.network_vacancy(4), Some(NetworkVacancy::Waiting));
    }
}
