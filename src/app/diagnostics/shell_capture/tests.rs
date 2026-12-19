use super::*;

fn args(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

fn new_output_path(tag: &str) -> PathBuf {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "vera20k-shell-capture-{}-{tag}-{unique}",
        std::process::id()
    ))
}

fn valid_args(output: &Path) -> Vec<OsString> {
    args(&[
        "--shell-capture",
        "main-menu-0xe2-steady",
        "--width",
        "800",
        "--height",
        "600",
        "--cursor-x",
        "400",
        "--cursor-y",
        "300",
        "--output",
        output.to_str().expect("UTF-8 temp path"),
    ])
}

#[test]
fn lan_desync_pair_writes_real_prefixes_without_online_credentials() {
    let output = new_output_path("lan-desync-prefix");
    let mut values = valid_args(&output);
    values[1] = "lan-live-desync-host".into();
    values.extend(args(&[
        "--lan-bind",
        "127.0.0.1:31000",
        "--lan-peer",
        "127.0.0.1:31050",
    ]));
    let AppLaunchMode::ShellCapture(request) = parse_launch_args(values.clone()).unwrap() else {
        panic!("capture");
    };
    assert_eq!(
        request.live_lan.unwrap().failure_prefix_output.unwrap(),
        PathBuf::from(format!("{}.prefix.json", output.display()))
    );
    values[1] = "lan-live-desync-guest".into();
    assert!(parse_launch_args(values).is_ok());
}

#[test]
fn random_map_tabs_keep_their_identity_in_wide_captures() {
    let mut values = valid_args(&new_output_path("random-map-tabs"));
    for (i, n) in [(3, "1600"), (5, "900"), (7, "800"), (9, "450")] {
        values[i] = n.into();
    }
    values.push("--wide-main-menu".into());
    for tab in 0..RandomMapSetupLayout::TABS.len() {
        let name = format!("skirmish-0x105-tab-{tab}");
        values[1] = name.clone().into();
        let AppLaunchMode::ShellCapture(request) = parse_launch_args(values.clone()).unwrap()
        else {
            panic!("expected a capture");
        };
        assert_eq!(
            request.checkpoint(),
            ShellCaptureCheckpoint::Skirmish0x105Tab(tab)
        );
        assert_eq!(request.checkpoint().as_str(), name);
    }
    assert!(ShellCaptureCheckpoint::parse("skirmish-0x105-tab-6").is_err());
}

#[test]
fn skirmish_in_game_menu_checkpoints_round_trip_with_the_game_budget() {
    for (name, target) in SKIRMISH_IN_GAME_MENU_CHECKPOINTS {
        let checkpoint = ShellCaptureCheckpoint::parse(name).expect("in-game menu checkpoint");
        assert_eq!(
            checkpoint,
            ShellCaptureCheckpoint::SkirmishInGameMenu(target)
        );
        assert_eq!(checkpoint.as_str(), name);
    }
    let output = new_output_path("skirmish-pause-menu");
    let mut values = valid_args(&output);
    values[1] = OsString::from("skirmish-pause-sound");
    let AppLaunchMode::ShellCapture(request) = parse_launch_args(values).expect("parse") else {
        panic!("expected capture");
    };
    let session = ShellCaptureSession::new(*request);
    assert!(session.skirmish.is_some());
    assert_eq!(session.timeout(), Duration::from_secs(180));
}

#[test]
fn menu_capture_defaults_to_basic_and_accepts_one_advanced_profile_flag() {
    for name in [
        "options-0xd5-steady",
        "skirmish-0x102-steady",
        "play-profiles-steady",
        "play-profiles-picker",
    ] {
        assert_eq!(ShellCaptureCheckpoint::parse(name).unwrap().as_str(), name);
        let mut values = valid_args(&new_output_path("play-profile"));
        values[1] = name.into();
        for (i, n) in [(3, "1024"), (5, "768"), (7, "512"), (9, "384")] {
            values[i] = n.into();
        }
        for advanced in [false, true] {
            let AppLaunchMode::ShellCapture(request) = parse_launch_args(values.clone()).unwrap()
            else {
                panic!("expected capture");
            };
            assert_eq!(request.advanced_profile, advanced);
            values.push("--advanced-profile".into());
        }
        assert!(parse_launch_args(values).is_err());
    }
}

#[test]
fn options_hover_checkpoints_round_trip_their_names() {
    for (name, ..) in OPTIONS_0XD5_HOVER_CHECKPOINTS {
        let checkpoint = ShellCaptureCheckpoint::parse(name).expect("hover checkpoint");
        assert_eq!(checkpoint.as_str(), name);
    }
    for (name, _) in SKIRMISH_0X102_HOVER_CHECKPOINTS
        .into_iter()
        .chain(SKIRMISH_0X105_HOVER_CHECKPOINTS)
    {
        let checkpoint = ShellCaptureCheckpoint::parse(name).expect("hover checkpoint");
        assert_eq!(checkpoint.as_str(), name);
    }
    assert!(ShellCaptureCheckpoint::parse("options-0xd5-hover-nothing").is_err());
    // Each point rests on the control its name gives.
    use crate::ui::main_menu_dialogs::options::shell::LauncherOptionsLayout;
    use crate::ui::main_menu_dialogs::options::{LauncherCheckboxId, LauncherTrackbarId};
    let [scroll, tooltips, music] = OPTIONS_0XD5_HOVER_CHECKPOINTS
        .map(|(_, category, (x, y))| (LauncherOptionsLayout::new(800, 600, category), x, y));
    let slider = |(layout, x, y): &(LauncherOptionsLayout, i32, i32), id| {
        layout
            .trackbar_rect(id)
            .is_some_and(|rect| rect.contains(*x, *y))
    };
    assert!(slider(&scroll, LauncherTrackbarId::Scroll));
    assert!(slider(&music, LauncherTrackbarId::Score));
    let (layout, x, y) = &tooltips;
    assert!(
        layout
            .checkbox_rect(LauncherCheckboxId::Tooltips)
            .is_some_and(|rect| rect.contains(*x, *y))
    );
    for (name, category) in OPTIONS_SETTINGS_CHECKPOINTS {
        let checkpoint = ShellCaptureCheckpoint::parse(name).expect("settings checkpoint");
        assert_eq!(
            checkpoint,
            ShellCaptureCheckpoint::OptionsSettings(category)
        );
        assert_eq!(checkpoint.as_str(), name);
    }
}

#[test]
fn lan_checkpoints_route_through_production_network() {
    for &(name, target) in movies::LAN_CHECKPOINTS {
        let checkpoint = ShellCaptureCheckpoint::parse(name).expect("LAN checkpoint");
        assert_eq!(checkpoint.as_str(), name);
        assert_eq!(
            checkpoint.movies_target(),
            Some(movies::MoviesTarget::Lan(target))
        );
    }
    assert!(ShellCaptureCheckpoint::parse("lan-0xbd-offline-shortcut").is_err());
}

#[test]
fn wol_checkpoints_route_through_production_wol() {
    for &(name, target) in movies::WOL_CHECKPOINTS {
        let checkpoint = ShellCaptureCheckpoint::parse(name).expect("WOL checkpoint");
        assert_eq!(checkpoint.as_str(), name);
        assert_eq!(
            checkpoint.movies_target(),
            Some(movies::MoviesTarget::Wol(target))
        );
    }
}

#[test]
fn wol_checkpoints_round_trip() {
    let AppLaunchMode::ShellCapture(mut request) =
        parse_launch_args(valid_args(&new_output_path("legacy-wol"))).unwrap()
    else {
        panic!("capture");
    };
    for name in [
        CHECKPOINT_WOL_0X10E_STEADY,
        CHECKPOINT_WOL_0X10E_HOVER_QUICK_MATCH,
        CHECKPOINT_WOL_0X10E_API_MISSING,
        CHECKPOINT_WOL_0X10E_BACK,
        "wol-0x10e-entry-tick-0",
    ] {
        let checkpoint = ShellCaptureCheckpoint::parse(name).expect("WOL checkpoint");
        request.checkpoint = checkpoint;
        assert!(request.native_shell_ui());
        assert_eq!(
            request.wol_welcome_provider(),
            Some(crate::app::shell_wol::WolProvider::Unavailable)
        );
        if !name.contains("entry-tick") {
            assert_eq!(checkpoint.as_str(), name);
        }
    }
    for (name, provider) in [
        (
            "wol-0x113-login-accepted",
            crate::app::shell_wol::WolProvider::Controlled,
        ),
        (
            "wol-0x10e-profile",
            crate::app::shell_wol::WolProvider::Controlled,
        ),
        (
            "wol-test-service-lobby",
            crate::app::shell_wol::WolProvider::TestService,
        ),
    ] {
        request.checkpoint = ShellCaptureCheckpoint::parse(name).unwrap();
        assert!(request.native_shell_ui());
        assert_eq!(request.wol_welcome_provider(), Some(provider));
    }
    assert_eq!(
        ShellCaptureCheckpoint::parse("wol-0x10e-entry-tick-17").expect("last tick"),
        ShellCaptureCheckpoint::Wol0x10EEntry(17)
    );
    assert!(ShellCaptureCheckpoint::parse("wol-0x10e-entry-tick-18").is_err());
}

#[test]
fn campaign_start_checkpoints_select_only_the_normal_route_targets() {
    use crate::ui::campaign_shell::CampaignSide::{Allied, Soviet};
    for (name, target) in [
        (
            "campaign-all1-initial-save",
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::InitialSaved,
            },
        ),
        (
            "campaign-sov1-initial-save",
            movies::MoviesTarget::CampaignStart {
                side: Soviet,
                target: movies::CampaignStartTarget::InitialSaved,
            },
        ),
        (
            "campaign-all02-first-live-frame",
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::ExplicitFirstLive("ALL02UMD.MAP"),
            },
        ),
        (
            "campaign-sov05-first-live-frame",
            movies::MoviesTarget::CampaignStart {
                side: Soviet,
                target: movies::CampaignStartTarget::ExplicitFirstLive("SOV05UMD.MAP"),
            },
        ),
        (
            "campaign-sov07-first-live-frame",
            movies::MoviesTarget::CampaignStart {
                side: Soviet,
                target: movies::CampaignStartTarget::ExplicitFirstLive("SOV07TMD.MAP"),
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_LOADING_FIRST,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::LoadingFirst,
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_SOV1_LOADING_FIRST,
            movies::MoviesTarget::CampaignStart {
                side: Soviet,
                target: movies::CampaignStartTarget::LoadingFirst,
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_FIRST_LIVE,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::FirstLive,
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_SOV1_FIRST_LIVE,
            movies::MoviesTarget::CampaignStart {
                side: Soviet,
                target: movies::CampaignStartTarget::FirstLive,
            },
        ),
        (
            "campaign-sov02-objective-expiry",
            movies::MoviesTarget::CampaignStart {
                side: Soviet,
                target: movies::CampaignStartTarget::Restart(
                    movies::RestartTarget::ObjectiveExpiry,
                ),
            },
        ),
        (
            "campaign-sov6-alternate-home-victory",
            movies::MoviesTarget::CampaignStart {
                side: Soviet,
                target: movies::CampaignStartTarget::Restart(
                    movies::RestartTarget::AlternateHomeVictory,
                ),
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_ABORT_RETURN,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::AbortReturn,
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_SOV1_ABORT_RETURN,
            movies::MoviesTarget::CampaignStart {
                side: Soviet,
                target: movies::CampaignStartTarget::AbortReturn,
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_ABORT_RESTART_SHOWN,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(movies::RestartTarget::AbortShown),
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_ABORT_RESTART,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(movies::RestartTarget::AbortRestarted),
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_PROMPT,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(movies::RestartTarget::DefeatPrompt),
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_NO,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(movies::RestartTarget::DefeatReturned),
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_DEFEAT_REPLAY_YES,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(movies::RestartTarget::DefeatReplayed),
            },
        ),
        (
            "campaign-all1-defeat-replay-enter",
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(
                    movies::RestartTarget::DefeatReturnedEnter,
                ),
            },
        ),
        (
            "campaign-all1-defeat-replay-numpad-enter",
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(
                    movies::RestartTarget::DefeatReturnedNumpadEnter,
                ),
            },
        ),
        (
            "campaign-all1-defeat-replay-escape",
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(
                    movies::RestartTarget::DefeatReturnedEscape,
                ),
            },
        ),
        (
            "campaign-all1-defeat-replay-repeated-enter",
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(
                    movies::RestartTarget::DefeatReturnedRepeatedEnter,
                ),
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_CONTROLS,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(movies::RestartTarget::GameControls),
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_RESTATE,
            movies::MoviesTarget::CampaignStart {
                side: Allied,
                target: movies::CampaignStartTarget::Restart(movies::RestartTarget::Restate),
            },
        ),
        (
            CHECKPOINT_CAMPAIGN_BACK_RETURN,
            movies::MoviesTarget::CampaignBack,
        ),
    ] {
        let checkpoint = ShellCaptureCheckpoint::parse(name).expect("campaign checkpoint");
        assert_eq!(checkpoint.as_str(), name);
        assert_eq!(checkpoint.movies_target(), Some(target));
    }
    for (name, target, side) in [
        (
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_LOCKED,
            movies::OpeningTarget::Locked,
            Soviet,
        ),
        (
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_PAN,
            movies::OpeningTarget::CameraPan,
            Soviet,
        ),
        (
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_FLASH,
            movies::OpeningTarget::Flash,
            Soviet,
        ),
        (
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_ARROWS,
            movies::OpeningTarget::Arrows,
            Soviet,
        ),
        (
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_UNLOCKED,
            movies::OpeningTarget::Unlocked,
            Soviet,
        ),
        (
            "campaign-sov1-opening-timer-running",
            movies::OpeningTarget::TimerRunning,
            Soviet,
        ),
        (
            "campaign-sov1-opening-timer-expired",
            movies::OpeningTarget::TimerExpired,
            Soviet,
        ),
        (
            "campaign-sov2-radar-alert",
            movies::OpeningTarget::RadarAlert,
            Soviet,
        ),
        (
            "campaign-sov2-radar-restored",
            movies::OpeningTarget::RadarRestored,
            Soviet,
        ),
        (
            CHECKPOINT_CAMPAIGN_SOV1_OPENING_RESTORE_UNLOCKED,
            movies::OpeningTarget::RestoreUnlocked,
            Soviet,
        ),
        (
            CHECKPOINT_CAMPAIGN_ALL1_OPENING_LOAD_UNLOCKED,
            movies::OpeningTarget::LoadUnlockedWhileLocked,
            Allied,
        ),
    ] {
        let checkpoint = ShellCaptureCheckpoint::parse(name).expect("opening checkpoint");
        assert_eq!(checkpoint.as_str(), name);
        assert_eq!(
            checkpoint.movies_target(),
            Some(movies::MoviesTarget::CampaignStart {
                side,
                target: movies::CampaignStartTarget::Opening(target),
            })
        );
    }
    for name in [
        "campaign-tut1-first-live-frame",
        "campaign-all1-loading-later-frame",
    ] {
        assert!(ShellCaptureCheckpoint::parse(name).is_err());
    }
}

#[test]
fn network_bounce_checkpoint_round_trips() {
    let checkpoint = ShellCaptureCheckpoint::parse(CHECKPOINT_MAIN_MENU_0XE2_NETWORK_BOUNCE)
        .expect("network bounce checkpoint");
    assert_eq!(
        checkpoint,
        ShellCaptureCheckpoint::MainMenu0xE2NetworkBounce
    );
    assert_eq!(
        checkpoint.as_str(),
        CHECKPOINT_MAIN_MENU_0XE2_NETWORK_BOUNCE
    );
}

fn ready_snapshot() -> MainMenuCaptureSnapshot {
    MainMenuCaptureSnapshot {
        width: 800,
        height: 600,
        main_menu_screen: true,
        shell_failed: false,
        single_player_active: false,
        skirmish_active: false,
        legacy_skirmish_setup_active: false,
        modal_open: false,
        quit_active: false,
        first_paint_slide_active: false,
        active_slide_is_main_menu: true,
        title_terminal_persistent: true,
        movie_loaded: true,
        movie_owner_is_main_menu: true,
        movie_base_is_large: true,
        movie_base_matches_layout: true,
        chrome_loaded: true,
        software_cursor_active: true,
        cursor_x: 400.0,
        cursor_y: 300.0,
    }
}

#[test]
fn first_ordinary_steady_frame_is_capture_ready() {
    assert!(steady_main_menu_capture_ready(ready_snapshot()).expect("ready"));
}

#[test]
fn latency_main_menu_entry_and_return_accept_the_640_shell_movie() {
    let mut snapshot = ready_snapshot();
    snapshot.width = 640;
    snapshot.height = 480;
    snapshot.movie_base_is_large = false;
    assert!(steady_main_menu_capture_ready_for(snapshot, true).unwrap());
    assert!(
        steady_main_menu_capture_ready(snapshot).is_err(),
        "ordinary reference captures remain fixed"
    );
    snapshot.movie_base_matches_layout = false;
    assert!(
        steady_main_menu_capture_ready_for(snapshot, true).is_err(),
        "the actual 640 shell movie identity is still required"
    );
}

#[test]
fn running_title_waits_for_the_retained_terminal_frame() {
    let mut snapshot = ready_snapshot();
    snapshot.title_terminal_persistent = false;
    assert!(!steady_main_menu_capture_ready(snapshot).expect("wait"));
}

#[test]
fn extracted_crate_resolves_workspace_native_corpus() {
    let corpus = movies::native_corpus("tools/storage_oracle/lan_lobby.json")
        .expect("native corpus should resolve relative to the workspace root");
    assert!(corpus.is_object(), "expected JSON object corpus");
}

#[test]
fn host_view_projections_preserve_flags_and_frames() {
    let control = host::ShellControlView {
        sandbox_full_visibility: true,
        scenario_restart_requested: true,
        debug_pause: false,
        spectate_hold: false,
        spectate_pause: false,
    };
    assert!(control.sandbox_full_visibility());
    assert!(control.scenario_restart_requested());

    let empty_exit = host::ShellExitView::default();
    assert!(empty_exit.is_none());
    assert!(!empty_exit.is_some());
    assert!(empty_exit.wave(ShellSlideKind::MainMenu).is_none());

    let movie = host::ShellMoviePlayerView {
        playing: true,
        displayed_frame: Some(42),
    };
    assert!(movie.is_playing());
    assert_eq!(movie.displayed_frame(), Some(42));
}
