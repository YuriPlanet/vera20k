//! Unit tests for the skirmish shell state modules.

use super::combos::apply_combo_selection as apply_combo_selection_for_test;
use super::*;
use crate::map::preview::PreviewSection;
use crate::map::scenario_menu::MapMenuEntry;
use crate::map::skirmish_scenarios::{SkirmishScenarioRecord, SkirmishScenarioSource};
use crate::map::waypoints::Waypoint;
use crate::rules::ini_parser::IniFile;
use crate::skirmish_launch::{LaunchCountry, LaunchStartPosition};
use crate::skirmish_modes::stock_skirmish_modes;
use crate::ui::shell::page::PageCue;
use crate::ui::skirmish_shell::layout::compute_choose_map_modal_layout;

// The page's widgets driven as the app drives them ([`page::pointer`]): one
// shell controller per test thread, with the layout and maps of the last
// call for the reads that take neither.
thread_local! {
    static PAGE: std::cell::RefCell<(
        crate::ui::shell::controller::DialogController,
        Option<(super::super::SkirmishShellLayout, Vec<MapMenuEntry>)>,
        (i32, i32),
    )> = Default::default();
    static SOUNDS: std::cell::RefCell<Vec<PageCue>> = Default::default();
}

fn test_map_entry_with_starts(name: &str, start_count: usize) -> MapMenuEntry {
    MapMenuEntry {
        file_name: name.to_string(),
        display_name: name.to_string(),
        author: None,
        preview: PreviewSection::default(),
        multiplayer_start_waypoints: (0..start_count)
            .map(|idx| Waypoint {
                index: idx as u32,
                rx: idx as u16,
                ry: idx as u16,
            })
            .collect(),
        player_capacity: i32::try_from(start_count).expect("test capacity fits i32"),
        preview_source_bounds: None,
    }
}

fn test_scenario_record(
    source_ordinal: usize,
    name: &str,
    game_modes: &str,
) -> SkirmishScenarioRecord {
    // Loose-map headers spell the mode-filter key `GameMode`, singular.
    let ini = IniFile::from_str(&format!("[Basic]\nName={name}\nGameMode={game_modes}\n"));
    SkirmishScenarioRecord::concrete_from_ini(
        source_ordinal,
        SkirmishScenarioSource::LooseMap(format!("{name}.yrm")),
        &format!("{name}.yrm"),
        &ini,
    )
}

fn controlled_country_shell() -> SkirmishShellState {
    let ids = [
        "Americans",
        "Alliance",
        "French",
        "Germans",
        "British",
        "Africans",
        "Arabs",
        "Confederation",
        "Russians",
        "YuriCountry",
    ];
    let mut ini = String::from("[Countries]\n");
    for (index, id) in ids.iter().enumerate() {
        ini.push_str(&format!("{index}={id}\n"));
    }
    for id in ids {
        ini.push_str(&format!("[{id}]\nMultiplay=yes\nUIName=NAME:{id}\n"));
    }
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
    let mut shell = SkirmishShellState::default();
    shell.refresh_country_catalog(&rules);
    shell
}

#[test]
fn country_catalog_uses_registered_identity_and_shared_native_eligibility() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Hidden\n1=Allocated\n2=Passive\n3=NoCaption\n[Hidden]\nMultiplay=no\nUIName=NAME:Hidden\n[Allocated]\nMultiplay=yes\nUIName=NAME:Allocated\n[Passive]\nMultiplay=yes\nMultiplayPassive=yes\nUIName=NAME:Passive\n[NoCaption]\nMultiplay=yes\n"
    )).unwrap();
    let expected = vec![
        SkirmishComboItem::Country(SkirmishCountryChoice::Random),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(1),
        )),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(2),
        )),
    ];
    assert_eq!(country_choices(&rules), expected);
    let mut shell = SkirmishShellState::default();
    shell.refresh_country_catalog(&rules);
    assert_eq!(combo_items(&shell, &[], SkirmishComboId::Side(1)), expected);
    // VERA: the player's own list ends with Observer.
    let mut player = expected;
    player.push(SkirmishComboItem::Country(SkirmishCountryChoice::Observer));
    assert_eq!(combo_items(&shell, &[], SkirmishComboId::Side(0)), player);
}

#[test]
fn choose_map_modal_cancel_restores_saved_selection_accept_uses_highlight() {
    let modes = stock_skirmish_modes();
    let records = vec![
        test_scenario_record(0, "first", "standard"),
        test_scenario_record(1, "second", "standard"),
    ];
    let layout = compute_choose_map_modal_layout(800, 600);
    let mut modal = ChooseMapModalState::open(
        crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
        1,
        Some(0),
        &modes,
        &records,
        &layout,
    );

    modal.highlighted_filtered_index = Some(1);

    assert_eq!(
        modal.accept_selection(),
        Some(ChooseMapSelection {
            mode: 1.into(),
            record_index: Some(1),
        })
    );
    assert_eq!(
        modal.cancel_selection(),
        ChooseMapSelection {
            mode: 1.into(),
            record_index: Some(0),
        }
    );
}

#[test]
fn a_random_map_that_could_not_be_saved_says_so_over_the_hidden_chooser() {
    let layout = compute_choose_map_modal_layout(800, 600);
    let mut chooser = ChooseMapModalState::open(
        crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
        1,
        None,
        &[],
        &[],
        &layout,
    );
    chooser.hide(); // The random-map run hid it.
    chooser.show_random_map_failure();
    // VERA: OK never goes on with Use Map, as no random map is selected.
    let prompt = chooser.message_box.expect("the failure box");
    assert_eq!(prompt.answer(true), ChooseMapPromptAnswer::Close);
    assert!(chooser.is_hidden());
    assert!(chooser.close_prompt());
    assert!(!chooser.is_hidden());
}

#[test]
fn status_help_keys_use_verified_stt_mappings() {
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::OwnerDrawButton(
            OwnerDrawButton::StartGame0x617
        )),
        Some("STT:SkirmishButtonStartGame")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::PlayerName0x6a0),
        Some("STT:SkirmishEditPlayer")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::StatusHelp0x695),
        None
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::Checkbox(
            SkirmishCheckboxId::ShortGame0x54e
        )),
        Some("STT:SkirmishCBoxShortGame")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::Trackbar(
            SkirmishTrackbarId::Credits0x511
        )),
        Some("STT:SkirmishSliderCredits")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::MapPreview0x468),
        Some("STT:SkirmishMapThumbnail")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboFace(SkirmishComboId::Side(0))),
        Some("STT:SkirmishComboCountry")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboFace(SkirmishComboId::Start(0))),
        Some("STT:HostComboStart")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboFace(SkirmishComboId::Team(0))),
        Some("STT:HostComboTeam")
    );
}

#[test]
fn status_help_color_row_uses_item_specific_stt_with_generic_miss_fallback() {
    for (item, key) in [
        (
            SkirmishComboItem::ColorSentinel(-2),
            "STT:PlayerColorRandom",
        ),
        (SkirmishComboItem::Color(0), "STT:PlayerColorGold"),
        (SkirmishComboItem::Color(5), "STT:PlayerColorSkyBlue"),
        (SkirmishComboItem::Color(7), "STT:PlayerColorPink"),
        (SkirmishComboItem::Color(8), "STT:PlayerColorObserver"),
    ] {
        assert_eq!(
            status_help_key_for_hover(SkirmishHoverTarget::ComboItem {
                id: SkirmishComboId::Color(0),
                item,
            }),
            Some(key)
        );
    }

    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboItem {
            id: SkirmishComboId::Color(0),
            item: SkirmishComboItem::Color(9),
        }),
        Some("STT:SkirmishComboColor")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboFace(SkirmishComboId::Color(0))),
        Some("STT:SkirmishComboColor")
    );
}

/// The help table lookup `0x006040B0` executed for `dialog`'s `control`
/// (`tools/storage_oracle/shell_help_keys.py`).
fn native_help_key(dialog: u64, control: u64) -> Option<String> {
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/shell_help_keys.json",
    ))
    .unwrap();
    let case = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["dialog_id"] == dialog && case["control_id"] == control)
        .unwrap_or_else(|| panic!("no help case for {dialog:#x}/{control:#x}"));
    case["help"].as_str().map(str::to_owned)
}

#[test]
fn choose_map_help_keys_match_the_native_table() {
    for (target, id) in [
        (ChooseMapHoverTarget::ModeList0x6eb, 0x6EB),
        (ChooseMapHoverTarget::MapList0x553, 0x553),
        (ChooseMapHoverTarget::Preview0x468, 0x468),
        (ChooseMapHoverTarget::StatusHelp0x695, 0x695),
        (
            ChooseMapHoverTarget::Button(ChooseMapModalButton::UseMap0x6c5),
            0x6C5,
        ),
        (
            ChooseMapHoverTarget::Button(ChooseMapModalButton::CreateRandomMap0x583),
            0x583,
        ),
        (
            ChooseMapHoverTarget::Button(ChooseMapModalButton::Cancel0x5c0),
            0x5C0,
        ),
    ] {
        assert_eq!(
            status_help_key_for_choose_map_hover(target).map(str::to_owned),
            native_help_key(0x6B, id),
            "{id:#x}"
        );
    }
}

#[test]
fn ares_country_catalog_sorts_hides_and_exposes_flag_and_status() {
    use crate::rules::ini_parser::IniFile;
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[Countries]\n0=Low\n1=High\n2=Hidden\n3=Custom\n\
         [Low]\nMultiplay=yes\nUIName=NAME:Low\nListIndex=10\n\
         [High]\nMultiplay=yes\nUIName=NAME:High\nListIndex=1\n\
         [Hidden]\nMultiplay=yes\nUIName=NAME:Hidden\nListIndex=-1\n\
         [Custom]\nMultiplay=yes\nUIName=NAME:Custom\nListIndex=5\n\
         File.Flag=CustomFlag.PCX\nMenuText.Status=STT:Custom\n",
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
        .process()
        .expect("country catalog rules");
    let rules =
        crate::rules::ruleset::RuleSet::from_processed_rules(&processed).expect("country catalog");
    let expected = vec![
        SkirmishComboItem::Country(SkirmishCountryChoice::Random),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(1),
        )),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(3),
        )),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(0),
        )),
    ];
    assert_eq!(country_choices(&rules), expected);
    let mut shell = SkirmishShellState::default();
    shell.refresh_country_catalog(&rules);
    assert_eq!(
        shell
            .country_catalog
            .flag_for_choice(false, LaunchCountry::from_country_index(3)),
        Some("customflag.pcx")
    );
    assert_eq!(
        shell
            .country_catalog
            .status_key_for_choice(SkirmishCountryChoice::Country(
                LaunchCountry::from_country_index(3)
            )),
        Some("STT:Custom")
    );
    assert_eq!(
        status_help_key_for_hover_with_catalog(
            SkirmishHoverTarget::ComboItem {
                id: SkirmishComboId::Side(0),
                item: SkirmishComboItem::Country(SkirmishCountryChoice::Country(
                    LaunchCountry::from_country_index(3)
                )),
            },
            Some(&shell.country_catalog),
        ),
        Some("STT:Custom")
    );
    assert_eq!(
        status_help_key_for_hover_with_catalog(
            SkirmishHoverTarget::ComboItem {
                id: SkirmishComboId::Side(0),
                item: SkirmishComboItem::Country(SkirmishCountryChoice::Random),
            },
            Some(&shell.country_catalog),
        ),
        Some("STT:PlayerSideRandom")
    );
}

#[test]
fn quick_teams_and_seat_choices_share_the_map_limit() {
    use crate::ui::team_tools::TeamPreset;

    for (starts, has_team_e) in [(8, false), (9, true)] {
        let maps = [test_map_entry_with_starts("teams.map", starts)];
        let mut shell = controlled_country_shell();
        initialize_rows_for_selected_map(&mut shell, &maps);
        for row in 0..5 {
            apply_combo_selection_for_test(
                &mut shell,
                SkirmishComboId::AiType(row),
                SkirmishComboItem::AiType(SkirmishAiRowType::Easy),
            );
        }
        assert_eq!(
            team_items(&shell, &maps).contains(&SkirmishComboItem::Team(4)),
            has_team_e
        );
        assert_eq!(
            apply_team_preset(&mut shell, &maps, TeamPreset::AiTeams(5)),
            has_team_e
        );
        if has_team_e {
            assert_eq!(shell.opponents()[4].team, 4);
        }
    }
}

/// Quick Team Setup's Skirmish-only start action fills the working computer
/// rows in their own order, around the player's pick, and leaves the player
/// row itself alone.
#[test]
fn ordered_computer_starts_skip_the_players_start() {
    let maps = [test_map_entry_with_starts("ordered.map", 5)];
    let mut shell = controlled_country_shell();
    initialize_rows_for_selected_map(&mut shell, &maps);
    for row in 0..4 {
        apply_combo_selection_for_test(
            &mut shell,
            SkirmishComboId::AiType(row),
            SkirmishComboItem::AiType(SkirmishAiRowType::Hard),
        );
    }
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Start(0),
        SkirmishComboItem::Start(LaunchStartPosition::Position(0)),
    );

    assert!(fill_computer_starts(&mut shell, &maps));
    assert_eq!(
        shell.player_start_position(),
        LaunchStartPosition::Position(0)
    );
    assert_eq!(
        shell
            .opponents()
            .iter()
            .take(4)
            .map(|opponent| opponent.start_position)
            .collect::<Vec<_>>(),
        (1u8..=4)
            .map(LaunchStartPosition::Position)
            .collect::<Vec<_>>()
    );

    // The player's new pick is still the one left alone; the computers take
    // the free starts in order, around it.
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Start(0),
        SkirmishComboItem::Start(LaunchStartPosition::Position(2)),
    );
    assert!(fill_computer_starts(&mut shell, &maps));
    assert_eq!(
        shell.player_start_position(),
        LaunchStartPosition::Position(2)
    );
    assert_eq!(
        shell
            .opponents()
            .iter()
            .take(4)
            .map(|opponent| opponent.start_position)
            .collect::<Vec<_>>(),
        vec![
            LaunchStartPosition::Position(0),
            LaunchStartPosition::Position(1),
            LaunchStartPosition::Position(3),
            LaunchStartPosition::Position(4),
        ]
    );
}

/// A computer row that is not playing neither takes a start nor moves its
/// own.
#[test]
fn ordered_computer_starts_leave_closed_rows_alone() {
    let maps = [test_map_entry_with_starts("ordered-gap.map", 5)];
    let mut shell = controlled_country_shell();
    initialize_rows_for_selected_map(&mut shell, &maps);
    for row in 0..4 {
        apply_combo_selection_for_test(
            &mut shell,
            SkirmishComboId::AiType(row),
            SkirmishComboItem::AiType(SkirmishAiRowType::None),
        );
    }
    for row in [0, 2] {
        apply_combo_selection_for_test(
            &mut shell,
            SkirmishComboId::AiType(row),
            SkirmishComboItem::AiType(SkirmishAiRowType::Hard),
        );
    }
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Start(0),
        SkirmishComboItem::Start(LaunchStartPosition::Position(0)),
    );

    assert!(fill_computer_starts(&mut shell, &maps));
    let opponents = shell.opponents();
    assert_eq!(
        opponents[0].start_position,
        LaunchStartPosition::Position(1)
    );
    assert_eq!(opponents[1].start_position, LaunchStartPosition::Auto);
    assert_eq!(
        opponents[2].start_position,
        LaunchStartPosition::Position(2)
    );
}

#[test]
fn ordered_computer_starts_use_the_start_list_even_without_waypoint_zero() {
    use LaunchStartPosition::{Auto, Position};

    let map = SkirmishScenarioRecord::concrete_from_ini(
        0,
        SkirmishScenarioSource::Synthetic,
        "sparse.map",
        &IniFile::from_str("[Waypoints]\n1=100100\n2=120120\n"),
    );
    let maps = [map.to_map_menu_entry()];
    let mut shell = controlled_country_shell();
    initialize_rows_for_selected_map(&mut shell, &maps);
    let choices = combo_items(&shell, &maps, SkirmishComboId::Start(1));
    assert!(choices.contains(&SkirmishComboItem::Start(Position(0))));
    assert!(fill_computer_starts(&mut shell, &maps));
    assert_eq!(shell.player_start_position(), Auto);
    assert_eq!(shell.opponents()[0].start_position, Position(0));
}

#[test]
fn ordered_computer_starts_release_the_observers_saved_pick() {
    use LaunchStartPosition::{Auto, Position};

    let maps = [test_map_entry_with_starts("watch.map", 2)];
    let mut shell = controlled_country_shell();
    initialize_rows_for_selected_map(&mut shell, &maps);
    shell.set_player_start_position(Position(0));
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Side(0),
        SkirmishComboItem::Country(SkirmishCountryChoice::Observer),
    );
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(1),
        SkirmishComboItem::AiType(SkirmishAiRowType::Hard),
    );
    assert!(fill_computer_starts(&mut shell, &maps));
    assert_eq!(shell.player_start_position(), Position(0));
    let session = launch_session(&shell, &maps, &stock_skirmish_modes(), false).unwrap();
    assert_eq!(session.local_slot().start_position, Auto);
    assert_eq!(session.opponents[0].start_position, Position(0));
    assert_eq!(session.opponents[1].start_position, Position(1));
}

#[test]
fn ordered_computer_starts_reach_all_119_opponents_at_launch() {
    use crate::skirmish_launch::{AiDifficulty, LaunchStartPosition::Position};
    use crate::ui::team_tools::{SeatAction, TeamPreset};

    let maps = [test_map_entry_with_starts("wide.map", 120)];
    let mut shell = controlled_country_shell();
    initialize_rows_for_selected_map(&mut shell, &maps);
    shell.set_player_start_position(Position(0));
    apply_seat_action(&mut shell, &maps, SeatAction::FillAi(None), || {
        AiDifficulty::Hard
    });
    assert!(apply_team_preset(&mut shell, &maps, TeamPreset::AiTeams(3)));
    let modes = stock_skirmish_modes();
    let before = launch_session(&shell, &maps, &modes, false).unwrap();
    assert!(fill_computer_starts(&mut shell, &maps));
    let after = launch_session(&shell, &maps, &modes, false).unwrap();
    assert_eq!(after.local_slot().start_position, Position(0));
    assert_eq!(after.opponents.len(), 119);
    for (index, ai) in after.opponents.iter().enumerate() {
        assert_eq!(ai.start_position, Position((index + 1) as u8));
        assert_eq!(ai.team, before.opponents[index].team);
    }
}

/// The new action sits next to Team Starts, and says why it cannot run when
/// there is no computer to fill.
#[test]
fn quick_team_setup_offers_ordered_computer_starts_next_to_team_starts() {
    use crate::ui::team_tools::{TeamTool, ToolRefusal};

    let maps = [test_map_entry_with_starts("ordered-menu.map", 4)];
    let mut shell = controlled_country_shell();
    initialize_rows_for_selected_map(&mut shell, &maps);
    let items = combo_items(&shell, &maps, SkirmishComboId::TeamMenu);
    let starts = items
        .iter()
        .position(|item| {
            *item
                == SkirmishComboItem::TeamTool {
                    tool: TeamTool::Starts,
                    refusal: None,
                }
        })
        .expect("Team Starts is offered");
    let ordered = items
        .iter()
        .position(|item| {
            *item
                == SkirmishComboItem::TeamTool {
                    tool: TeamTool::AiStartsInOrder,
                    refusal: None,
                }
        })
        .expect("Assign AI starts in order is offered beside Team Starts");
    assert_eq!(ordered, starts + 1);

    for row in 0..3 {
        apply_combo_selection_for_test(
            &mut shell,
            SkirmishComboId::AiType(row),
            SkirmishComboItem::AiType(SkirmishAiRowType::None),
        );
    }
    let items = combo_items(&shell, &maps, SkirmishComboId::TeamMenu);
    assert!(items.contains(&SkirmishComboItem::TeamTool {
        tool: TeamTool::AiStartsInOrder,
        refusal: Some(ToolRefusal::NoAi),
    }));
    assert!(!fill_computer_starts(&mut shell, &maps));
}

#[test]
fn vera_seat_can_share_a_team_with_brutal_and_load_back_into_skirmish() {
    use crate::skirmish_launch::AiDifficulty;
    let maps = [test_map_entry_with_starts("four.map", 4)];
    let modes = stock_skirmish_modes();
    let mut shell = controlled_country_shell();
    repair_teams_for_selected_mode(&mut shell, &modes);
    initialize_rows_for_selected_map(&mut shell, &maps);
    let kinds = [
        SkirmishAiRowType::None,
        SkirmishAiRowType::Easy,
        SkirmishAiRowType::Normal,
        SkirmishAiRowType::Hard,
        SkirmishAiRowType::Vera,
    ];
    let choices = combo_items(&shell, &maps, SkirmishComboId::AiType(0));
    assert!(choices.starts_with(&kinds.map(SkirmishComboItem::AiType)));
    assert_eq!(SkirmishAiRowType::Vera.label().1, "VERA AI");
    for (row, kind) in [SkirmishAiRowType::Hard, SkirmishAiRowType::Vera]
        .into_iter()
        .enumerate()
    {
        apply_combo_selection_for_test(
            &mut shell,
            SkirmishComboId::AiType(row),
            SkirmishComboItem::AiType(kind),
        );
        apply_combo_selection_for_test(
            &mut shell,
            SkirmishComboId::Team(row + 1),
            SkirmishComboItem::Team(1),
        );
    }
    let saved = SkirmishSavedSetup::capture(&shell, &maps);
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(1),
        SkirmishComboItem::AiType(SkirmishAiRowType::Easy),
    );
    saved.apply(&mut shell, &maps);
    let session = launch_session(&shell, &maps, &modes, false).unwrap();
    assert_eq!(session.opponents[0].difficulty, AiDifficulty::Hard);
    assert_eq!(session.opponents[1].difficulty, AiDifficulty::Vera);
    assert_eq!(
        session.opponents[1].team,
        crate::skirmish_launch::LaunchTeam::Team(1)
    );
    assert_eq!(session.opponents[0].team, session.opponents[1].team);
}

/// VERA's last setup goes back on the page as it was kept, clearing the
/// page's own claims first; a saved choice the page does not offer leaves
/// Random.
#[test]
fn saved_setup_loads_back_through_the_combo_rules() {
    use SkirmishComboId as Id;
    use SkirmishComboItem as Item;
    let maps = [test_map_entry_with_starts("four.map", 4)];
    let country = |index| {
        Item::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(index),
        ))
    };
    let page = || {
        let mut shell = controlled_country_shell();
        initialize_rows_for_selected_map(&mut shell, &maps);
        shell
    };
    let mut shell = page();
    for (id, item) in [
        (Id::Side(0), country(6)),
        (Id::Color(0), Item::Color(2)),
        (Id::Start(0), Item::Start(LaunchStartPosition::Position(3))),
        (Id::Team(0), Item::Team(1)),
        (Id::AiType(0), Item::AiType(SkirmishAiRowType::Hard)),
        (Id::Side(1), country(2)),
        (Id::Color(1), Item::Color(5)),
        (Id::Start(1), Item::Start(LaunchStartPosition::Position(0))),
        (Id::Team(1), Item::Team(0)),
        (Id::AiType(1), Item::AiType(SkirmishAiRowType::Normal)),
        (Id::Side(2), country(8)),
        (Id::Team(2), Item::Team(1)),
    ] {
        apply_combo_selection_for_test(&mut shell, id, item);
    }
    shell.game_speed = 2;
    shell.starting_credits = 7500;
    shell.short_game = false;
    shell.crates = false;
    let saved = SkirmishSavedSetup::capture(&shell, &maps);
    assert_eq!(saved.computers.len(), 3, "a four-start map shows three");

    // The page to load on gives the player's saved colour and start to a
    // third computer row.
    let mut loaded = page();
    for (id, item) in [
        (Id::AiType(2), Item::AiType(SkirmishAiRowType::Easy)),
        (Id::Color(3), Item::Color(2)),
        (Id::Start(3), Item::Start(LaunchStartPosition::Position(3))),
    ] {
        apply_combo_selection_for_test(&mut loaded, id, item);
    }
    loaded.game_speed = 5;
    saved.apply(&mut loaded, &maps);
    assert_eq!(SkirmishSavedSetup::capture(&loaded, &maps), saved);

    // Row 2's list lacks the colour row 1 took and any start past the map's
    // four.
    let mut clash = saved.clone();
    clash.computers[1].seat.color = Some(5);
    clash.computers[1].seat.start = LaunchStartPosition::Position(4);
    clash.apply(&mut loaded, &maps);
    let shown = SkirmishSavedSetup::capture(&loaded, &maps);
    assert_eq!(shown.computers[0].seat.color, Some(5));
    assert_eq!(shown.computers[1].seat.color, None);
    assert_eq!(shown.computers[1].seat.start, LaunchStartPosition::Auto);
}

/// Keeping a setup and putting it back reach every computer row the map
/// seats, not only the rows VERA's scrollbar shows.
#[test]
fn saved_setup_keeps_computer_rows_scrolled_out_of_view() {
    let maps = [test_map_entry_with_starts("thirty.mmx", 30)];
    let page = || {
        let mut shell = controlled_country_shell();
        initialize_rows_for_selected_map(&mut shell, &maps);
        shell
    };
    // Player thirty takes the last start while the page shows rows 1-7.
    let mut shell = page();
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(28),
        SkirmishComboItem::AiType(SkirmishAiRowType::Hard),
    );
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Start(29),
        SkirmishComboItem::Start(LaunchStartPosition::Position(29)),
    );
    assert!(!player_row_visible(&shell, &maps, 29));
    let saved = SkirmishSavedSetup::capture(&shell, &maps);
    assert_eq!(saved.computers.len(), 29);

    let mut loaded = page();
    saved.apply(&mut loaded, &maps);
    assert_eq!(loaded.opponents[28].row_type, SkirmishAiRowType::Hard);
    assert_eq!(SkirmishSavedSetup::capture(&loaded, &maps), saved);
}

/// RA2 Mode's lobby seats its computers on no team (game.exe's lobby has no
/// Team lists, VERA's adds them), where Yuri's Revenge's Battle puts them on
/// Team D (`0x005D5DD0`).
#[test]
fn ra2_mode_computers_start_on_no_team() {
    let modes = stock_skirmish_modes();
    for (ra2, team) in [(false, 3), (true, -2)] {
        crate::util::ra2_launch::set_override(ra2);
        let mut state = SkirmishShellState::default();
        let fresh = state.opponents.iter().all(|opponent| opponent.team == team);
        repair_teams_for_selected_mode(&mut state, &modes);
        crate::util::ra2_launch::clear_override();
        assert!(state.selected_mode_allies_allowed);
        assert!(fresh, "fresh rows, RA2 Mode {ra2}");
        assert!(
            state.opponents.iter().all(|opponent| opponent.team == team),
            "RA2 Mode {ra2}"
        );
    }
}

/// VERA's Observer, the last item of the player's own Side list: the player
/// watches, so a two-start map seats two computers, which leave the team the
/// mode gives them against the player. Start asks for two computer players
/// or more, not all on one team, whatever `SoloSkirmish` admits, and packs
/// the player as an observer with no start; playing again closes the
/// computer row the map has no start for.
#[test]
fn observer_watches_two_computers_on_a_two_start_map() {
    use crate::skirmish_launch::{LaunchTeam, LaunchValidationError};
    use SkirmishComboId as Id;
    use SkirmishComboItem as Item;
    let maps = [test_map_entry_with_starts("duel.map", 2)];
    let modes = stock_skirmish_modes();
    let mut shell = controlled_country_shell();
    repair_teams_for_selected_mode(&mut shell, &modes);
    initialize_rows_for_selected_map(&mut shell, &maps);
    let observer = Item::Country(SkirmishCountryChoice::Observer);
    assert!(combo_items(&shell, &maps, Id::Side(0)).contains(&observer));
    assert!(!combo_items(&shell, &maps, Id::Side(1)).contains(&observer));
    assert_eq!(selected_player_rows(&shell, &maps), 2);
    assert_eq!(
        shell.opponents[0].team, 3,
        "Battle's computers start on Team D"
    );

    apply_combo_selection_for_test(&mut shell, Id::Side(0), observer);
    assert_eq!(selected_combo_item(&shell, Id::Side(0)), Some(observer));
    assert_eq!(selected_player_rows(&shell, &maps), 3);
    assert!(player_row_visible(&shell, &maps, 2));
    assert!(!combo_open(&shell, Id::Color(0)));
    assert!(!combo_open(&shell, Id::Start(0)));
    assert!(!combo_open(&shell, Id::Team(0)));
    assert_eq!(shell.opponents[0].team, -2);
    assert!(matches!(
        launch_session(&shell, &maps, &modes, true),
        Err(LaunchValidationError::NoEnabledOpponent)
    ));

    apply_combo_selection_for_test(
        &mut shell,
        Id::AiType(1),
        Item::AiType(SkirmishAiRowType::Hard),
    );
    assert_eq!(shell.opponents[1].team, -2, "a row added while watching");
    let session = launch_session(&shell, &maps, &modes, false).expect("two computers");
    assert!(session.local_player().is_observer());
    assert_eq!(
        session.local_slot().start_position,
        LaunchStartPosition::Auto
    );
    assert_eq!(session.opponents.len(), 2);

    for row in [1, 2] {
        apply_combo_selection_for_test(&mut shell, Id::Team(row), Item::Team(0));
    }
    assert!(matches!(
        launch_session(&shell, &maps, &modes, true),
        Err(LaunchValidationError::SameExplicitTeam { team: 0 })
    ));
    assert_eq!(session.local_slot().team, LaunchTeam::None);

    // Playing again: the second computer row has no start on this map.
    apply_combo_selection_for_test(
        &mut shell,
        Id::Side(0),
        Item::Country(SkirmishCountryChoice::Random),
    );
    fit_rows_to_selected_map(&mut shell, &maps);
    assert!(!shell.player_observer);
    assert_eq!(selected_player_rows(&shell, &maps), 2);
    assert!(!shell.opponents[1].is_active());
    assert!(combo_open(&shell, Id::Color(0)));
}

/// The last setup keeps that the player watched, the extra computer row the
/// map gave them, and the colour, start and team the player plays with
/// again, though the page shows none of those three while they watch.
#[test]
fn saved_setup_brings_observer_back_with_the_players_own_picks() {
    use SkirmishComboId as Id;
    use SkirmishComboItem as Item;
    let maps = [test_map_entry_with_starts("duel.map", 2)];
    let modes = stock_skirmish_modes();
    let page = || {
        let mut shell = controlled_country_shell();
        repair_teams_for_selected_mode(&mut shell, &modes);
        initialize_rows_for_selected_map(&mut shell, &maps);
        shell
    };
    let observer = Item::Country(SkirmishCountryChoice::Observer);
    let mut shell = page();
    for (id, item) in [
        (Id::Color(0), Item::Color(2)),
        (Id::Side(0), observer),
        (Id::AiType(1), Item::AiType(SkirmishAiRowType::Hard)),
    ] {
        apply_combo_selection_for_test(&mut shell, id, item);
    }
    let saved = SkirmishSavedSetup::capture(&shell, &maps);
    assert_eq!(saved.player.country, SkirmishCountryChoice::Observer);
    assert_eq!(saved.player.color, Some(2));
    assert_eq!(saved.computers.len(), 2);

    let mut loaded = page();
    saved.apply(&mut loaded, &maps);
    assert!(loaded.player_observer);
    assert!(loaded.opponents[1].is_active());
    assert_eq!(SkirmishSavedSetup::capture(&loaded, &maps), saved);
    // Loading it again over the watching page changes nothing.
    saved.apply(&mut loaded, &maps);
    assert_eq!(SkirmishSavedSetup::capture(&loaded, &maps), saved);

    apply_combo_selection_for_test(
        &mut loaded,
        Id::Side(0),
        Item::Country(SkirmishCountryChoice::Random),
    );
    assert_eq!(
        selected_combo_item(&loaded, Id::Color(0)),
        Some(Item::Color(2))
    );
}

/// The user's colour list, through the page's own widgets: the face's
/// press opens it, and the shell wheel (`ui::shell::page::wheel_popup`,
/// which the app gives every page's open list first) moves its rows three
/// a notch within them. The computer rows under it stay, the pick stays,
/// and a closed list takes no wheel.
#[test]
fn the_wheel_scrolls_the_open_colour_list_and_leaves_a_closed_one_alone() {
    use crate::ui::shell::page::wheel_popup;
    use crate::ui::skirmish_shell::page::{self, Pointer, SkirmishLabels};
    let mut shell = SkirmishShellState::default();
    shell.lobby_colors = crate::rules::skirmish_colors::SkirmishColorMode::with_extra_entries(
        &(16..38).collect::<Vec<u8>>(),
    );
    let layout = super::super::layout::compute_layout(800, 600);
    let labels = SkirmishLabels::default();
    let mut controller = crate::ui::shell::controller::DialogController::default();
    let face = layout.color_combos[0];
    let (x, y) = (face.x + 5, face.y + 5);
    let picked = selected_combo_item(&shell, SkirmishComboId::Color(0));
    let first_opponent = shell.first_opponent();
    page::pointer(
        &mut controller,
        &mut shell,
        &layout,
        &[],
        &labels,
        Pointer::Move,
        x,
        y,
    );
    assert!(!wheel_popup(controller.gui_mut(), -1.0, x, y, 0), "closed");
    for at in [Pointer::Down, Pointer::Up] {
        page::pointer(&mut controller, &mut shell, &layout, &[], &labels, at, x, y);
    }
    let node = controller.gui().popup().expect("the colour list is open");
    let first = |controller: &crate::ui::shell::controller::DialogController| {
        controller.gui().combo_drop_down(node).expect("open").popup
    };
    let list = first(&controller);
    assert!(list.total > list.visible_rows, "the list scrolls");
    let (lx, ly) = (list.rect.x + 5, list.rect.y + 5);
    assert!(wheel_popup(controller.gui_mut(), -1.0, lx, ly, 0));
    assert_eq!(first(&controller).first, 3);
    assert!(wheel_popup(controller.gui_mut(), -100.0, lx, ly, 0));
    assert_eq!(first(&controller).first, list.total - list.visible_rows);
    assert!(!page::wheel(
        &mut controller,
        &mut shell,
        &layout,
        &[],
        &labels,
        -1.0
    ));
    assert_eq!(shell.first_opponent(), first_opponent);
    assert_eq!(controller.gui().popup(), Some(node), "still open");
    assert_eq!(
        selected_combo_item(&shell, SkirmishComboId::Color(0)),
        picked
    );
}

#[test]
fn accepted_smaller_map_resets_start_positions_past_capacity() {
    let maps = [
        test_map_entry_with_starts("eight.mmx", 8),
        test_map_entry_with_starts("four.mmx", 4),
    ];
    let mut shell = SkirmishShellState {
        selected_map_idx: 0,
        player_start_position: LaunchStartPosition::Position(7),
        ..Default::default()
    };
    shell.opponents[0].row_type = SkirmishAiRowType::Hard;
    shell.opponents[0].enabled = true;
    shell.opponents[0].start_position = LaunchStartPosition::Position(5);
    shell.opponents[1].row_type = SkirmishAiRowType::Normal;
    shell.opponents[1].enabled = true;
    shell.opponents[1].start_position = LaunchStartPosition::Position(3);

    assert!(accept_selected_map(&mut shell, &maps, 1));

    assert_eq!(shell.player_start_position, LaunchStartPosition::Auto);
    assert_eq!(shell.opponents[0].start_position, LaunchStartPosition::Auto);
    assert_eq!(
        shell.opponents[1].start_position,
        LaunchStartPosition::Position(3)
    );
}

#[test]
fn initialized_smaller_map_resets_start_positions_past_capacity() {
    let maps = [test_map_entry_with_starts("four.mmx", 4)];
    let mut shell = SkirmishShellState {
        selected_map_idx: 0,
        player_start_position: LaunchStartPosition::Position(7),
        ..Default::default()
    };
    shell.opponents[0].row_type = SkirmishAiRowType::Hard;
    shell.opponents[0].enabled = true;
    shell.opponents[0].start_position = LaunchStartPosition::Position(5);
    shell.opponents[1].row_type = SkirmishAiRowType::Normal;
    shell.opponents[1].enabled = true;
    shell.opponents[1].start_position = LaunchStartPosition::Position(3);

    initialize_rows_for_selected_map(&mut shell, &maps);

    assert_eq!(shell.player_start_position, LaunchStartPosition::Auto);
    assert_eq!(shell.opponents[0].start_position, LaunchStartPosition::Auto);
    assert_eq!(
        shell.opponents[1].start_position,
        LaunchStartPosition::Position(3)
    );
}

#[test]
fn client_free_for_all_resets_teams_and_locks_only_the_selected_mode() {
    use crate::skirmish_launch::LaunchTeam;

    let maps = [test_map_entry_with_starts("duel.map", 2)];
    let mut modes = stock_skirmish_modes();
    let ffa = modes.iter_mut().find(|m| m.id == 2).unwrap();
    ffa.client_teams.force_no_teams = true;
    ffa.client_teams.disable_build_off_ally = true;
    ffa.client_teams.disable_ingame_allying = true;
    let mut shell = controlled_country_shell();
    shell.set_build_off_ally(true);
    shell.launch_options_base.ally_change_allowed = true;
    repair_teams_for_selected_mode(&mut shell, &modes);
    initialize_rows_for_selected_map(&mut shell, &maps);
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(0),
        SkirmishComboItem::AiType(SkirmishAiRowType::Hard),
    );
    assert_eq!(shell.opponents[0].team, 3);
    let saved = SkirmishSavedSetup::capture(&shell, &maps);
    shell.set_selected_mode(2.into());
    repair_teams_for_selected_mode(&mut shell, &modes);
    saved.apply(&mut shell, &maps);
    for id in [
        SkirmishComboId::Team(0),
        SkirmishComboId::Team(1),
        SkirmishComboId::TeamMenu,
    ] {
        assert!(!combo_open(&shell, id));
    }
    let build = SkirmishCheckboxId::BuildOffAlly0x69d;
    shell.set_checkbox(build, true);
    assert!(!shell.checkbox(build));
    let session = launch_session(&shell, &maps, &modes, false).unwrap();
    assert_eq!(session.local_slot().team, LaunchTeam::None);
    assert_eq!(session.opponents[0].team, LaunchTeam::None);
    assert!(!session.options.build_off_ally && !session.options.ally_change_allowed);
    shell.set_selected_mode(1.into());
    repair_teams_for_selected_mode(&mut shell, &modes);
    assert!(combo_open(&shell, SkirmishComboId::Team(1)));
    assert!(shell.checkbox(build));
    assert_eq!(shell.opponents[0].team, 3);
}
