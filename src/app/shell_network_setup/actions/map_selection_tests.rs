//! Exercise Use Map through the host's outgoing request queue.
use super::*;
use crate::app::frontend::skirmish_session::skirmish_global_defaults;
use crate::app::match_runtime::session::{NetworkReturnContext, SeatPick};
use crate::app::scenario_catalog::ScenarioCatalog;
use crate::app::shell_skirmish::{ask_about_map_seats, resolve_choose_map_record};
use crate::assets::asset_manager::{
    AssetManager, MediaArchiveMode,
    test_support::{TestDirectory, audio_test_install},
};
use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
use crate::rules::ini_parser::IniFile;
use crate::skirmish_launch::{SkirmishLaunchMode, battle_session};
use crate::ui::game_screen::GameScreen;
use crate::ui::skirmish_shell::{
    ChooseMapContext, ChooseMapModalState, ChooseMapPromptAnswer, ChooseMapPromptKind,
    ChooseMapSelection, compute_choose_map_modal_layout,
};

fn choice(mode: i32, index: usize) -> ChooseMapSelection {
    ChooseMapSelection {
        mode: mode.into(),
        record_index: Some(index),
    }
}

struct Room {
    install: TestDirectory,
    maps: Maps,
    shell: SkirmishShellState,
    session: MatchSession,
    protocol: Option<NetworkSetupProtocol>,
}

impl Room {
    fn open(modern: bool, players: u8, observer: Option<u8>) -> Self {
        let install = audio_test_install("choose-lan-map");
        let mut records = Vec::new();
        for (file, filter, capacity) in [
            ("OLD.MAP", "standard", 4),
            ("COOP.MAP", "cooperative", 4),
            ("SMALL.MAP", "standard", 2),
        ] {
            let mut text = format!("[Basic]\nName={file}\nGameMode={filter}\n[Waypoints]\n");
            for row in 0..capacity {
                text.push_str(&format!("{row}={}\n", 20020 + row));
            }
            std::fs::write(install.path().join(file), &text).unwrap();
            records.push(SkirmishScenarioRecord::concrete_from_ini(
                records.len(),
                SkirmishScenarioSource::LooseMap(file.into()),
                file,
                &IniFile::from_str(&text),
            ));
        }
        let maps = Maps::new(
            ScenarioCatalog::from_records(records),
            crate::skirmish_modes::stock_skirmish_modes(),
        );
        let mut shell = SkirmishShellState::default();
        shell.set_choose_map_modal(Some(ChooseMapModalState::open(
            ChooseMapContext::Network {
                observer: observer == Some(0),
                tournament_room: false,
                clan_room: false,
            },
            1,
            Some(0),
            maps.modes(),
            maps.catalog().records(),
            &compute_choose_map_modal_layout(800, 600),
        )));
        let mut launch = battle_session("OLD.MAP", &[]);
        for row in 1..players {
            let mut peer = launch.local_player().clone();
            peer.raw_slot_index = Some(row);
            peer.name = format!("Guest{row}");
            peer.slot.color_index = row.into();
            launch.humans.push(peer);
        }
        if let Some(row) = observer {
            launch.humans[usize::from(row)].set_observer(true);
        }
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::LanLobby);
        session
            .accept_network_setup(launch, true, observer.or(Some(7)), modern)
            .unwrap();
        session
            .select_network_map(SkirmishLaunchMode::stock(1).unwrap(), "OLD.MAP".into(), 4)
            .unwrap();
        for row in 0..players {
            if Some(row) != observer {
                session
                    .set_network_seat_picks(&[(
                        row,
                        SeatPick::Start(LaunchStartPosition::Position(row)),
                    )])
                    .unwrap();
            }
            session.set_network_player_ready(row.into(), true).unwrap();
            session.set_network_map_status(row.into(), 2).unwrap();
        }
        let mut protocol = NetworkSetupProtocol::new(
            SetupDialog {
                flavor: SetupFlavor::Lan,
                host: true,
                modern,
            },
            false,
        );
        assert_eq!(
            protocol.take_service_requests(),
            vec![NetworkSetupRequest::PublishOptions]
        );
        Self {
            install,
            maps,
            shell,
            session,
            protocol: Some(protocol),
        }
    }

    fn modal(&mut self) -> &mut ChooseMapModalState {
        self.shell.choose_map_modal_mut().unwrap()
    }

    fn asks(&mut self, selection: ChooseMapSelection) -> bool {
        let before = self.session.clone();
        let chrome = ShellChromeOwner::new(GameScreen::MainMenu, ShellRoute::NetworkSetup);
        let asks = ask_about_map_seats(
            &chrome,
            &mut self.shell,
            &self.maps,
            &self.session,
            selection,
        );
        assert_eq!(before, self.session);
        assert_eq!(asks, self.modal().message_box.is_some());
        asks
    }

    fn commit(&mut self, selection: ChooseMapSelection) -> bool {
        let dir = self.install.path();
        let config = GameConfig::load_in(&dir.join("settings"), dir).unwrap();
        let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        let mut runtime = MultiplayerShellRuntime::initialize(
            7,
            &mut process,
            None,
            None,
            None,
            skirmish_global_defaults(&self.shell),
        );
        process
            .return_from_loading(AssetManager::new(dir, MediaArchiveMode::STOCK_DIGITAL).unwrap());
        let (index, _) = resolve_choose_map_record(&self.maps, selection).unwrap();
        commit_map_selection(
            Some(&config),
            &mut ShellArt::default(),
            None,
            &mut self.shell,
            &mut SkirmishAuxOwner::default(),
            &mut runtime,
            &mut self.protocol,
            &ShellLayout::default(),
            &self.maps,
            &mut self.session,
            SessionMode::Lan,
            &process,
            selection.mode.id,
            index,
            None,
        )
        .unwrap()
    }

    fn requests(&mut self) -> Vec<NetworkSetupRequest> {
        self.protocol.as_mut().unwrap().take_service_requests()
    }
}

#[test]
fn cooperative_limit_warns_before_kicking_only_the_displaced_guest() {
    use crate::ui::shell::modal::control::CANCEL;
    let coop = choice(3, 1);
    for modern in [false, true] {
        let mut room = Room::open(modern, 3, None);
        let original = room.session.clone();
        assert_eq!(room.maps.catalog().records()[1].player_capacity, 4);
        assert!(room.asks(coop));
        let prompt = room.modal().message_box.unwrap();
        assert_eq!(prompt.kind, ChooseMapPromptKind::EjectPlayers);
        assert_eq!(prompt.default_button(), CANCEL);
        let notice = room.modal().seat_change_notice().unwrap();
        assert!(notice.contains("Guest2") && !notice.contains("Guest1"));
        assert_eq!(prompt.answer(false), ChooseMapPromptAnswer::Close);
        room.modal().hide();
        assert!(room.modal().close_prompt());
        assert!(!room.modal().is_hidden());
        assert!(room.modal().seat_change_notice().is_none());
        assert_eq!(room.session, original);
        assert!(room.requests().is_empty());

        assert!(room.asks(coop));
        assert_eq!(prompt.answer(true), ChooseMapPromptAnswer::UseMap);
        room.modal().accept_map_prompt();
        assert!(room.commit(coop));
        assert_eq!(room.session.network_setup_capacity(), Some(2));
        let launch = room.session.network_setup().unwrap();
        assert_eq!(launch.selected_map_file.as_deref(), Some("COOP.MAP"));
        assert_eq!(
            launch
                .humans
                .iter()
                .map(|h| h.raw_slot_index)
                .collect::<Vec<_>>(),
            [Some(0), Some(1), None]
        );
        let requests = room.requests();
        assert!(requests.contains(&NetworkSetupRequest::PublishOptions));
        assert_eq!(
            requests.contains(&NetworkSetupRequest::PublishRoster),
            modern
        );
        let kicks: Vec<_> = requests
            .into_iter()
            .filter(|r| matches!(r, NetworkSetupRequest::Kick { .. }))
            .collect();
        assert_eq!(
            kicks,
            [NetworkSetupRequest::Kick {
                name: "Guest2".into(),
                keep_out: false
            }]
        );
    }
}

#[test]
fn a_change_of_guest_while_the_chooser_closes_needs_a_new_answer() {
    let mut room = Room::open(true, 3, None);
    let coop = choice(3, 1);
    assert!(room.asks(coop));
    room.modal().accept_map_prompt();
    let mut guest = room.session.network_setup().unwrap().humans[2].clone();
    room.session.remove_network_participant(2).unwrap();
    guest.name = "Newcomer".into();
    room.session.add_network_participant(guest).unwrap();
    let before = room.session.clone();
    assert!(!room.commit(coop));
    assert_eq!(room.session, before);
    assert!(room.requests().is_empty());
    assert!(
        room.modal()
            .seat_change_notice()
            .unwrap()
            .contains("Newcomer")
    );
    room.modal().accept_map_prompt();
    assert!(room.commit(coop));
    assert!(room.requests().contains(&NetworkSetupRequest::Kick {
        name: "Newcomer".into(),
        keep_out: false
    }));
}

#[test]
fn warn_on_losing_a_playing_seat_but_respect_existing_spectators_and_shared_starts() {
    let small = choice(1, 2);
    let mut room = Room::open(true, 3, None);
    assert!(room.asks(small));
    assert!(
        room.modal()
            .seat_change_notice()
            .unwrap()
            .contains(&crate::i18n::tr("VERA:MoveToSpectators"))
    );
    room.modal().accept_map_prompt();
    assert!(room.commit(small));
    assert!(room.session.network_setup().unwrap().humans[2].is_observer());
    assert!(
        !room
            .requests()
            .iter()
            .any(|r| matches!(r, NetworkSetupRequest::Kick { .. }))
    );

    for observer in [0, 2] {
        let mut room = Room::open(true, 3, Some(observer));
        assert!(!room.asks(small));
        if observer == 2 {
            assert!(room.asks(choice(3, 1)));
            assert!(
                room.modal()
                    .seat_change_notice()
                    .unwrap()
                    .contains("Guest2")
            );
        }
    }
    let mut room = Room::open(true, 3, None);
    room.session
        .set_network_seat_picks(&[(1, SeatPick::Start(LaunchStartPosition::Position(0)))])
        .unwrap();
    assert!(!room.asks(small));
    assert!(room.commit(small));
    let launch = room.session.network_setup().unwrap();
    assert_eq!(launch.human_start_owners().count(), 2);
    assert!(
        launch
            .humans
            .iter()
            .all(|p| !p.is_observer() && p.raw_slot_index.is_some())
    );
}

#[test]
fn leaving_a_campaign_asks_before_moving_the_third_player_to_spectators() {
    use crate::app::match_protocol::campaign_room::{CampaignRoom, stage_player_limit};
    use crate::map::campaign_manifest::CampaignManifest;

    let mut room = Room::open(true, 3, None);
    room.session.set_network_spectators(true).unwrap();
    let manifest =
        CampaignManifest::read("campaign.ini", b"[Stage First]\nMap=first.map\n".as_slice())
            .unwrap();
    let stage = &manifest.stages[0];
    let mission = CampaignRoom::new(
        "match".into(),
        stage.id.clone(),
        manifest.digest.clone(),
        "a".repeat(64),
        "b".repeat(64),
        1,
        stage_player_limit(stage),
        1,
        Vec::new(),
        Default::default(),
    )
    .with_roster(room.session.campaign_launch_humans(), stage);
    room.session.accept_campaign_room(Some(mission), 3).unwrap();

    let small = choice(1, 2);
    let original = room.session.clone();
    assert!(room.asks(small));
    assert!(
        room.modal()
            .seat_change_notice()
            .unwrap()
            .contains("Guest2")
    );
    assert!(room.modal().close_prompt());
    assert_eq!(room.session, original);
    assert!(room.requests().is_empty());

    assert!(room.asks(small));
    room.modal().accept_map_prompt();
    assert!(room.commit(small));
    assert!(room.session.campaign_room().is_none());
    assert_eq!(room.session.network_player_row_limit(), 2);
    assert!(room.session.network_setup().unwrap().humans[2].is_observer());
    assert!(!room.session.network_over_capacity());
    assert_eq!(room.session.network_free_row(true), Some(3));
    assert!(
        !room
            .requests()
            .iter()
            .any(|r| matches!(r, NetworkSetupRequest::Kick { .. }))
    );
}

#[test]
fn a_computer_alone_keeps_the_computer_question() {
    let small = choice(1, 2);
    let mut room = Room::open(false, 2, None);
    room.session
        .set_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Normal))
        .unwrap();
    assert!(room.asks(small));
    assert_eq!(
        room.modal().message_box.unwrap().kind,
        ChooseMapPromptKind::EjectAi
    );
    room.modal().accept_map_prompt();
    assert!(room.commit(small));
    assert!(room.session.network_setup().unwrap().opponents.is_empty());
}

#[test]
fn changing_to_unholy_alliance_on_the_same_map_asks_before_clearing_computers() {
    let unholy = choice(4, 0);
    for modern in [false, true] {
        let mut room = Room::open(modern, 2, None);
        room.session
            .choose_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Normal))
            .unwrap();
        let mut slot = room.session.network_row_choices(2).unwrap();
        slot.country_random = false;
        slot.country = LaunchCountry::Russia;
        slot.color_random = false;
        slot.color_index = 3;
        slot.start_position = LaunchStartPosition::Position(2);
        room.session.set_network_row_choices(2, slot).unwrap();
        let original = room.session.clone();
        assert!(room.asks(unholy));
        assert_eq!(
            room.modal().message_box.unwrap().kind,
            ChooseMapPromptKind::EjectAi
        );
        assert!(room.modal().close_prompt());
        assert_eq!(room.session, original);
        assert!(room.requests().is_empty());

        assert!(room.asks(unholy));
        room.modal().accept_map_prompt();
        assert!(room.commit(unholy));
        let setup = room.session.network_setup().unwrap();
        assert_eq!(setup.mode.id, 4);
        assert_eq!(setup.selected_map_file.as_deref(), Some("OLD.MAP"));
        assert_eq!(room.session.network_setup_capacity(), Some(4));
        assert_eq!(setup.humans.len(), 2);
        assert_eq!(setup.ai_player_count, 0);
        assert!(setup.opponents.is_empty());
        assert_eq!(room.session.network_display_ai(2), None);
        assert_eq!(room.session.network_vacancy(2), Some(NetworkVacancy::Open));
        let choices = room.session.network_row_choices(2).unwrap();
        assert!(choices.country_random && choices.color_random);
        assert_eq!(choices.start_position, LaunchStartPosition::Auto);
        assert_eq!(choices.team, LaunchTeam::None);
        let words = room.session.network_ai_options(2).unwrap();
        assert_eq!((words.difficulty, words.country, words.color), (-1, -1, -1));
        assert!(!room.session.network_color_in_use(3));
        assert_eq!(
            room.requests(),
            [
                NetworkSetupRequest::PublishOptions,
                NetworkSetupRequest::PublishRoster
            ]
        );
        assert!(!room.asks(unholy));
    }
}

#[test]
fn restored_and_extended_computer_seats_follow_the_selected_mode() {
    use crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT;
    let last = NETWORK_PLAYER_SLOT_COUNT as u8 - 1;
    let mut room = Room::open(true, 2, None);
    let choose = |session: &mut MatchSession, id| {
        session
            .select_network_map(
                SkirmishLaunchMode::stock(id).unwrap(),
                "FULL.MAP".into(),
                NETWORK_PLAYER_SLOT_COUNT as i32,
            )
            .unwrap()
    };
    assert!(choose(&mut room.session, 1).is_empty());
    for (row, difficulty) in [(2, AiDifficulty::Easy), (last, AiDifficulty::Vera)] {
        room.session
            .choose_network_row_kind(row, NetworkRowKind::Ai(difficulty))
            .unwrap();
    }
    assert!(choose(&mut room.session, 2).is_empty());
    assert_eq!(room.session.network_setup().unwrap().ai_player_count, 2);
    assert_eq!(
        room.session.network_display_ai(last),
        Some(AiDifficulty::Vera)
    );
    let mut restored = room.session.network_setup().unwrap().clone();
    restored.mode = SkirmishLaunchMode::stock(4).unwrap();
    assert!(choose(&mut room.session, 4).is_empty());
    assert_eq!(room.session.network_display_ai(last), None);
    assert!(room.session.network_setup().unwrap().opponents.is_empty());

    room.session
        .accept_network_setup(restored, true, Some(last), true)
        .unwrap();
    assert!(choose(&mut room.session, 4).is_empty());
    assert_eq!(room.session.network_setup().unwrap().ai_player_count, 0);
    for row in [2, last] {
        assert_eq!(room.session.network_display_ai(row), None);
        assert_eq!(
            room.session.network_vacancy(row),
            Some(NetworkVacancy::Open)
        );
    }
}

#[test]
fn a_human_keeps_the_start_freed_by_a_forbidden_computer() {
    // The two controllers free a start for an army past the map's rows.
    // A computer that must leave cannot take it ahead of the last guest.
    let mut room = Room::open(true, 3, None);
    room.session
        .set_network_seat_picks(&[(1, SeatPick::Start(LaunchStartPosition::Position(0)))])
        .unwrap();
    let mut guest = room.session.network_setup().unwrap().humans[2].clone();
    room.session.remove_network_participant(2).unwrap();
    room.session
        .choose_network_row_kind(2, NetworkRowKind::Ai(AiDifficulty::Hard))
        .unwrap();
    guest.raw_slot_index = Some(3);
    room.session.add_network_participant(guest).unwrap();
    let unholy = choice(4, 2);
    assert!(room.asks(unholy));
    assert_eq!(
        room.modal().message_box.unwrap().kind,
        ChooseMapPromptKind::EjectAi
    );
    room.modal().accept_map_prompt();
    assert!(room.commit(unholy));
    let setup = room.session.network_setup().unwrap();
    assert!(setup.opponents.is_empty());
    assert!(
        setup
            .humans
            .iter()
            .all(|person| person.raw_slot_index.is_some() && !person.is_observer())
    );
    assert_eq!(setup.human_start_owners().count(), 2);
}

fn mission_opponents() -> Vec<crate::skirmish_launch::SkirmishAiSlot> {
    let mut stage = battle_session(
        "COOP.MAP",
        &[(LaunchCountry::Russia, AiDifficulty::Normal); 2],
    )
    .opponents;
    for ai in &mut stage {
        ai.raw_slot_index += 1;
        ai.color_index += 2;
    }
    stage
}

#[test]
fn leaving_coop_after_an_aborted_start_discards_only_the_mission_opponents() {
    let stage = mission_opponents();
    for modern in [false, true] {
        for mode in [1, 4] {
            for prepared in [None, Some(stage.clone())] {
                let mut room = Room::open(modern, 2, None);
                assert!(room.commit(choice(3, 1)));
                room.requests();
                // A cancelled start can leave just the count or the
                // assigned opponents, neither of which is a lobby pick.
                room.session
                    .apply_network_ai_preparation(Some(2), prepared.clone())
                    .unwrap();
                let before = room.session.clone();
                let current = before.network_setup().unwrap();
                assert_eq!(current.ai_player_count, 2);
                assert_eq!(
                    current.opponents.as_slice(),
                    prepared.as_deref().unwrap_or_default()
                );
                let target = choice(mode, 0);
                assert!(!room.asks(target));
                assert_eq!(room.session, before);
                assert!(room.commit(target));
                let launch = room.session.network_setup().unwrap();
                assert_eq!(launch.ai_player_count, 0);
                assert!(launch.opponents.is_empty());
                assert_eq!(launch.required_start_count(), 2);
                for row in [2, 3] {
                    assert_eq!(room.session.network_display_ai(row), None);
                    assert_eq!(
                        room.session.network_vacancy(row),
                        Some(NetworkVacancy::Open)
                    );
                    assert_eq!(room.session.network_ai_options(row).unwrap().country, -1);
                }
            }
        }
    }
}

#[test]
fn retrying_coop_counts_and_saves_only_the_room_seats() {
    use crate::app::input::multiplayer_setup::{StartPress, start_press};
    use crate::app::shell_network_setup::{remember_setup, teams::starts_needed};
    let mut room = Room::open(true, 2, None);
    room.session.set_network_people_limit(4).unwrap();
    assert!(room.commit(choice(3, 1)));
    room.requests();
    room.session
        .apply_network_ai_preparation(Some(2), Some(mission_opponents()))
        .unwrap();
    let before = room.session.clone();
    // The mission's two enemies cannot be replaced by a third guest.
    assert_eq!(room.session.network_people_capacity(), Some(2));
    assert_eq!(room.session.network_newcomer_ai_seat(), None);
    assert_eq!(room.session.free_network_seat_for_newcomer().unwrap(), None);
    assert_eq!(room.session.network_join_row(false), None);
    assert_eq!(room.session, before);
    let lobby = room.session.network_lobby_setup().unwrap();
    for flavor in [SetupFlavor::Wol, SetupFlavor::Lan] {
        assert_eq!(starts_needed(&lobby, false, flavor), 2);
        let full = room.session.network_setup().unwrap();
        assert_eq!(starts_needed(full, false, flavor), 4);
    }

    // The next modern online room can open on Battle, even after
    // remembering a co-op room on Back or another Start.
    let mut runtime = MultiplayerShellRuntime::initialize(
        17,
        &mut ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false),
        None,
        None,
        None,
        skirmish_global_defaults(&room.shell),
    );
    let layout = ShellLayout::default();
    remember_setup(
        None,
        &mut runtime,
        &layout,
        &room.maps,
        &room.session,
        SessionMode::Wol,
    );
    let (next, _) = runtime
        .new_network_setup(
            SetupProfile::Wol,
            true,
            room.maps.catalog(),
            room.maps.modes(),
            lobby.options.clone(),
            room.shell.trackbar_bounds(),
            false,
            Default::default(),
        )
        .unwrap();
    assert_eq!(next.mode.id, 1);
    assert!(next.opponents.is_empty());
    assert_eq!(room.session, before);

    // A mission opponent cannot stand in for a partner who left.
    room.session.remove_network_participant(1).unwrap();
    assert_eq!(room.session.network_people_capacity(), Some(2));
    assert_eq!(room.session.network_newcomer_ai_seat(), None);
    assert_eq!(room.session.network_join_row(false), Some((1, false)));
    assert_eq!(
        room.session.network_setup().unwrap().opponents,
        mission_opponents()
    );
    let mut ui = MultiplayerSetupOwner::default();
    ui.set(Some(MultiplayerSetupState::default()));
    assert!(matches!(
        start_press(
            None,
            &mut ui,
            &mut room.protocol,
            &layout,
            &room.session,
            SessionMode::Lan
        ),
        StartPress::TooFewArmies
    ));
    assert!(!ui.as_ref().unwrap().start_counting());
}

#[test]
fn a_scripted_map_choice_without_a_dialog_cannot_displace_a_guest() {
    let mut room = Room::open(false, 3, None);
    room.shell.set_choose_map_modal(None);
    let original = room.session.clone();
    assert!(!room.commit(choice(3, 1)));
    assert!(room.requests().is_empty());
    assert_eq!(room.session, original);
    assert!(room.commit(choice(1, 0)));
}

#[test]
fn consent_expires_when_a_guest_leaves_even_if_the_name_is_reused() {
    let coop = choice(3, 1);
    for left_during_slide in [false, true] {
        let mut room = Room::open(true, 3, None);
        assert!(room.asks(coop));
        if left_during_slide {
            room.modal().accept_map_prompt();
        }
        let guest = room.session.network_setup().unwrap().humans[2].clone();
        room.session.remove_network_participant(2).unwrap();
        room.modal().guest_left(&guest.name);
        room.session.add_network_participant(guest).unwrap();
        if !left_during_slide {
            room.modal().accept_map_prompt();
        }
        let before = room.session.clone();
        assert!(!room.commit(coop));
        assert_eq!(room.session, before);
        assert!(room.requests().is_empty());
        assert_eq!(
            room.modal().message_box.unwrap().kind,
            ChooseMapPromptKind::EjectPlayers
        );
        room.modal().accept_map_prompt();
        assert!(room.commit(coop));
    }
}

fn generate_for_room(room: &mut Room, aux: &mut SkirmishAuxOwner, players: u8) {
    use crate::map::rmg::{
        GeneratedMap, MapGeometry, RmgGrid, RmgOptions, emit, preview::PreviewImage,
    };
    use crate::ui::skirmish_shell::RandomMapSetupModalState;
    let options = RmgOptions {
        num_players: players.into(),
        seed: 100 + i32::from(players),
        ..Default::default()
    };
    let mut editor = RandomMapSetupModalState::open(options.clone(), None, false);
    editor.use_network_player_limit();
    editor.begin_generate();
    let retention = aux.random_map_retention_mut();
    retention.begin_generation();
    let geometry = MapGeometry::from_options(&options);
    let mut map_file = emit::empty_map_from_geometry(&options, geometry);
    emit::populate(
        &mut map_file,
        &RmgGrid::from_geometry(geometry),
        &[],
        &[],
        &[],
    );
    retention.finish_generation(GeneratedMap {
        map_file,
        construction_trace: Default::default(),
        start_waypoints: (0..players)
            .map(|i| (i, 30 + u16::from(i) * 4, 32))
            .collect(),
        stages_run: Vec::new(),
        unfilled_start_slots: 0,
        fairness: None,
    });
    editor.finish_generate(Some(PreviewImage {
        width: 4,
        height: 4,
        rgba: [players * 30, 10, 90, 255].repeat(16),
    }));
    room.modal().hide();
    room.shell.set_random_map_setup_modal(Some(editor));
}

#[test]
fn an_active_generated_room_can_still_publish_while_the_host_decides() {
    use crate::app::match_protocol::maps::host_generated_manifest;
    use crate::app::shell_random_map::{accept_random_map_setup, cancel_random_map_setup};
    use crate::map::skirmish_scenarios::{RANDMAP_PREVIEW, RANDMAP_SED};
    let mut room = Room::open(true, 3, None);
    let dir = room.install.path().to_path_buf();
    assert_eq!(crate::map::source::random_map_dir(&dir), dir);
    let config = GameConfig::load_in(&dir.join("settings"), &dir).unwrap();
    let mut process = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
    let mut runtime = MultiplayerShellRuntime::initialize(
        7,
        &mut process,
        None,
        None,
        None,
        skirmish_global_defaults(&room.shell),
    );
    process.return_from_loading(AssetManager::new(&dir, MediaArchiveMode::STOCK_DIGITAL).unwrap());
    let mut aux = SkirmishAuxOwner::default();
    let layout = compute_choose_map_modal_layout(800, 600);

    let chrome = ShellChromeOwner::new(GameScreen::MainMenu, ShellRoute::NetworkSetup);
    let accept =
        |room: &mut Room, aux: &mut SkirmishAuxOwner, runtime: &mut MultiplayerShellRuntime| {
            accept_random_map_setup(
                Some(&config),
                &layout,
                &chrome,
                &mut room.shell,
                aux,
                runtime,
                &mut room.maps,
                &room.session,
                &process,
            )
        };
    let files = || [RANDMAP_SED, RANDMAP_PREVIEW].map(|f| std::fs::read(dir.join(f)).unwrap());
    let published = |room: &Room, runtime: &MultiplayerShellRuntime| {
        host_generated_manifest(Some(&config), runtime, &room.session)
            .unwrap()
            .unwrap()
    };
    generate_for_room(&mut room, &mut aux, 4);
    let original = accept(&mut room, &mut aux, &mut runtime).unwrap();
    let index = original.record_index.unwrap();
    assert!(room.commit(original));
    room.requests();
    let before = room.session.clone();
    let manifest = published(&room, &runtime);
    let bytes = files();

    // Declining a replacement must leave the original seed, preview,
    // catalog and start cells fit to send to a new guest.
    generate_for_room(&mut room, &mut aux, 2);
    assert!(accept(&mut room, &mut aux, &mut runtime).is_none());
    assert!(room.shell.random_map_setup_modal().is_none());
    assert_eq!(
        room.modal().message_box.unwrap().kind,
        ChooseMapPromptKind::EjectPlayers
    );
    assert_eq!(published(&room, &runtime), manifest);
    assert_eq!(files(), bytes);
    assert!(room.shell.answer_deferred_generator(false));
    cancel_random_map_setup(
        Some(&config),
        &room.session,
        &mut room.shell,
        &mut aux,
        &mut runtime,
    );
    assert_eq!(published(&room, &runtime), manifest);
    assert_eq!(files(), bytes);
    assert_eq!(room.maps.catalog().records()[index].player_capacity, 4);
    assert_eq!(
        aux.random_map_retention().generated_header(),
        runtime.start_staging()
    );
    assert!(aux.random_map_retention().candidate().is_none());
    assert_eq!(room.session, before);
    assert!(room.requests().is_empty());
    assert!(!room.modal().is_hidden());

    generate_for_room(&mut room, &mut aux, 2);
    assert!(accept(&mut room, &mut aux, &mut runtime).is_none());
    assert!(room.shell.answer_deferred_generator(true));
    let selected = accept(&mut room, &mut aux, &mut runtime).unwrap();
    assert_eq!(selected.record_index, Some(index));
    assert!(room.commit(selected));
    assert_eq!(room.session.network_setup_capacity(), Some(2));
    assert_eq!(room.maps.catalog().records()[index].player_capacity, 2);
    assert_ne!(published(&room, &runtime), manifest);
    assert!(files().iter().zip(&bytes).all(|(a, b)| a != b));
    assert!(room.session.network_setup().unwrap().humans[2].is_observer());
}
