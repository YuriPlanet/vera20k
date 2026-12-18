//! Root `Layer::Entry` host adapter for `shell_capture` (`Layer::Capture`).
//!
//! Bridges `AppState`, `FrontendState`, `MatchState`, `LoadingScreen`, and
//! `MoviePlayer<MovieReturn>` onto the narrow [`ShellCaptureHost`] seam so
//! `shell_capture` lives outside root `vera20k` with zero upward dependencies.

use anyhow::Result;

use crate::app::diagnostics::shell_capture::host::{
    CaptureLoadingFrame, CaptureNetworkLoadingParticipant, CaptureNetworkLoadingPresentation,
    LeaveShellThen, ShellCaptureCommand, ShellCaptureHost, ShellCaptureOwners,
    ShellCaptureOwnersMut, ShellCaptureReply, ShellControlView, ShellExitView, ShellFrontendMut,
    ShellFrontendView, ShellLoadingView, ShellMapMetaView, ShellMatchMut, ShellMatchView,
    ShellMoviePlayerView,
};
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::shell_transition::{hold_shell_exit_for_capture, shell_exit_kind_wave};
use crate::app::frontend::state::FrontendState;
use crate::app::input::keyboard::KeyboardInput;
use crate::app::input::multiplayer_setup::SetupInput;
use crate::app::loading::pump::{
    LoadingScreen, NextLoadingFrame, loading_campaign_startup, loading_map_source,
    network_loading_presentation, next_native_loading_frame,
};
use crate::app::match_runtime::state::MatchState;
use crate::app::online_driver::setup::{WolRoomEvent, wol_room_event};
use crate::app::online_driver::wol::WolCall;
use crate::app::online_driver::{lan, setup, wol};
use crate::app::shell_driver::MovieReturn;
use crate::app::shell_lan::LanInput;
use crate::app::shell_rules::{RulesSource, active_rules};
use crate::app::shell_wol::leaf::Pointer;
use crate::app::{App, AppState};

pub(crate) fn shell_frontend_view(frontend: &FrontendState) -> ShellFrontendView<'_> {
    ShellFrontendView {
        chrome: &frontend.chrome,
        main_menu: &frontend.main_menu,
        campaign_shell: &frontend.campaign_shell,
        scores: &frontend.scores,
        skirmish_aux: &frontend.skirmish_aux,
        skirmish_shell_state: &frontend.skirmish_shell_state,
        multiplayer_shell_runtime: &frontend.multiplayer_shell_runtime,
        shell_exit: ShellExitView {
            kind_wave: shell_exit_kind_wave(&frontend.shell_exit),
        },
        quit_cascade: frontend.quit_cascade.as_ref(),
        wol: frontend.wol.as_ref(),
        online_cleanup: &frontend.online_cleanup,
        wol_account: &frontend.wol_account,
        wol_test_buddies: frontend.wol_test.buddies(),
        lan: frontend.lan.as_ref(),
        network_setup_protocol: frontend.network_setup_protocol.as_ref(),
        multiplayer_setup: &frontend.multiplayer_setup,
        room_prefs: &frontend.room_prefs,
        wol_buddies: &frontend.wol_buddies,
        wol_lobby_globals: &frontend.wol_lobby_globals,
        wol_preferences: &frontend.wol_preferences,
        replays: &frontend.replays,
        login_info: &frontend.login_info,
        mods: &frontend.mods,
        updater_holds_main_menu: frontend.updater_holds_main_menu(),
    }
}

fn shell_frontend_mut(frontend: &mut FrontendState) -> ShellFrontendMut<'_> {
    let updater_holds_main_menu = frontend.updater_holds_main_menu();
    ShellFrontendMut {
        chrome: &mut frontend.chrome,
        main_menu: &mut frontend.main_menu,
        campaign_shell: &mut frontend.campaign_shell,
        scores: &mut frontend.scores,
        skirmish_aux: &mut frontend.skirmish_aux,
        skirmish_shell_state: &mut frontend.skirmish_shell_state,
        multiplayer_shell_runtime: &mut frontend.multiplayer_shell_runtime,
        shell_exit: ShellExitView {
            kind_wave: shell_exit_kind_wave(&frontend.shell_exit),
        },
        quit_cascade: frontend.quit_cascade.as_ref(),
        wol: &mut frontend.wol,
        online_cleanup: &frontend.online_cleanup,
        wol_account: &mut frontend.wol_account,
        wol_test_buddies: frontend.wol_test.buddies(),
        lan: &mut frontend.lan,
        network_setup_protocol: &mut frontend.network_setup_protocol,
        multiplayer_setup: &mut frontend.multiplayer_setup,
        room_prefs: &mut frontend.room_prefs,
        wol_buddies: &frontend.wol_buddies,
        wol_lobby_globals: &frontend.wol_lobby_globals,
        wol_preferences: &mut frontend.wol_preferences,
        replays: &mut frontend.replays,
        login_info: &mut frontend.login_info,
        mods: &mut frontend.mods,
        updater_holds_main_menu,
    }
}

pub(crate) fn shell_match_view(match_state: &MatchState) -> ShellMatchView<'_> {
    ShellMatchView {
        startup: &match_state.startup,
        session: &match_state.session,
        network_wait: &match_state.network_wait,
        network_failure: match_state.network_failure.as_ref(),
        live_network: match_state.live_network.as_ref(),
        lan_service: match_state.lan_service.as_ref(),
        sim_runtime: &match_state.sim_runtime,
        input: &match_state.input,
        messages: &match_state.messages,
        match_presentation: &match_state.match_presentation,
        menus: &match_state.menus,
        match_audio: &match_state.match_audio,
        match_diagnostics: &match_state.match_diagnostics,
        map_meta: ShellMapMetaView {
            basic: match_state.map_meta.basic(),
            source: match_state.map_meta.source(),
        },
        control: ShellControlView {
            sandbox_full_visibility: match_state.control.sandbox_full_visibility(),
            scenario_restart_requested: match_state.control.scenario_restart_requested(),
            debug_pause: match_state.control.debug_pause(),
            spectate_hold: match_state.control.spectate_hold(),
            spectate_pause: match_state.control.spectate_pause(),
        },
        scenario_outcome: match_state.scenario_outcome.as_ref(),
        scenario_exit: match_state.scenario_exit.as_ref(),
        campaign_names: &match_state.campaign_names,
        ui_modules: match_state.ui_modules.as_ref(),
        cheat_panel: &match_state.cheat_panel,
    }
}

fn shell_match_mut(match_state: &mut MatchState) -> ShellMatchMut<'_> {
    let control = ShellControlView {
        sandbox_full_visibility: match_state.control.sandbox_full_visibility(),
        scenario_restart_requested: match_state.control.scenario_restart_requested(),
        debug_pause: match_state.control.debug_pause(),
        spectate_hold: match_state.control.spectate_hold(),
        spectate_pause: match_state.control.spectate_pause(),
    };
    ShellMatchMut {
        startup: &match_state.startup,
        session: &mut match_state.session,
        network_wait: &match_state.network_wait,
        network_failure: &mut match_state.network_failure,
        live_network: match_state.live_network.as_ref(),
        lan_service: &mut match_state.lan_service,
        sim_runtime: &mut match_state.sim_runtime,
        input: &mut match_state.input,
        messages: &mut match_state.messages,
        match_presentation: &mut match_state.match_presentation,
        menus: &mut match_state.menus,
        match_audio: &mut match_state.match_audio,
        match_diagnostics: &mut match_state.match_diagnostics,
        map_meta: ShellMapMetaView {
            basic: match_state.map_meta.basic(),
            source: match_state.map_meta.source(),
        },
        control,
        scenario_outcome: match_state.scenario_outcome.as_ref(),
        scenario_exit: match_state.scenario_exit.as_ref(),
        scenario_elapsed_clock: &mut match_state.scenario_elapsed_clock,
        campaign_names: &match_state.campaign_names,
        ui_modules: &mut match_state.ui_modules,
        cheat_panel: &match_state.cheat_panel,
    }
}

pub(crate) fn shell_loading_view(loading: &LoadingScreen) -> ShellLoadingView<'_> {
    ShellLoadingView {
        is_loading: loading.is_loading(),
        campaign_startup: loading_campaign_startup(loading),
        map_source: loading_map_source(loading),
        next_native_frame: next_native_loading_frame(loading).map(|frame| match frame {
            NextLoadingFrame::Blank => CaptureLoadingFrame::Blank,
            NextLoadingFrame::First => CaptureLoadingFrame::First,
            NextLoadingFrame::Later => CaptureLoadingFrame::Later,
        }),
        network_presentation: None,
    }
}

pub(crate) fn shell_loading_view_for_receipt(loading: &LoadingScreen) -> ShellLoadingView<'_> {
    let mut view = shell_loading_view(loading);
    view.network_presentation = network_loading_presentation(loading).map(|presentation| {
        CaptureNetworkLoadingPresentation {
            local_player_index: presentation.local_player_index,
            art: presentation.art,
            participants: presentation
                .participants
                .into_iter()
                .map(|row| CaptureNetworkLoadingParticipant {
                    label: row.label,
                    art: row.art,
                })
                .collect(),
            atlas_ready: presentation.atlas_ready,
        }
    });
    view
}

pub(crate) fn shell_movie_player_view(
    movie_player: &MoviePlayer<MovieReturn>,
) -> ShellMoviePlayerView {
    ShellMoviePlayerView {
        playing: movie_player.is_playing(),
        displayed_frame: movie_player.movie().map(|movie| movie.displayed_frame()),
    }
}

pub(crate) struct EntryShellCaptureHost<'a>(pub(crate) &'a mut AppState);

impl ShellCaptureHost for EntryShellCaptureHost<'_> {
    fn owners(&self) -> ShellCaptureOwners<'_> {
        let state = &*self.0;
        ShellCaptureOwners {
            platform: &state.platform,
            config: &state.config,
            renderer: &state.renderer,
            diag: &state.diag,
            shell_art: &state.shell_art,
            frontend: shell_frontend_view(&state.frontend),
            dialogs: &state.dialogs,
            shell_layout: &state.shell_layout,
            loading: shell_loading_view(&state.loading),
            maps: &state.maps,
            movie_player: shell_movie_player_view(&state.movie_player),
            movies: &state.movies,
            saved_games: &state.saved_games,
            shell_rules: &state.shell_rules,
            process_assets: &state.process_assets,
            strings: &state.strings,
            persistence: &state.persistence,
            settings: &state.settings,
            audio: &state.audio,
            exit: &state.exit,
            random: &state.random,
            match_state: shell_match_view(&state.match_state),
        }
    }

    fn owners_mut(&mut self) -> ShellCaptureOwnersMut<'_> {
        let state = &mut *self.0;
        ShellCaptureOwnersMut {
            platform: &mut state.platform,
            config: &state.config,
            renderer: &state.renderer,
            diag: &state.diag,
            shell_art: &mut state.shell_art,
            frontend: shell_frontend_mut(&mut state.frontend),
            dialogs: &mut state.dialogs,
            shell_layout: &mut state.shell_layout,
            loading: shell_loading_view(&state.loading),
            maps: &mut state.maps,
            movie_player: shell_movie_player_view(&state.movie_player),
            movies: &mut state.movies,
            saved_games: &mut state.saved_games,
            shell_rules: &state.shell_rules,
            process_assets: &mut state.process_assets,
            strings: &state.strings,
            persistence: &mut state.persistence,
            settings: &mut state.settings,
            audio: &mut state.audio,
            exit: &state.exit,
            random: &mut state.random,
            match_state: shell_match_mut(&mut state.match_state),
        }
    }

    fn dispatch(&mut self, command: ShellCaptureCommand) -> Result<ShellCaptureReply> {
        let state = &mut *self.0;
        match command {
            ShellCaptureCommand::SetWolCaptureProvider(provider) => {
                state.frontend.wol_test.set_capture_provider(provider);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetWolTestCredentials(credentials) => {
                state.frontend.wol_test.set_credentials(credentials);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::TestServiceMatchbotOptions { host, guest } => {
                let rules_source = RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let rules = active_rules(
                    rules_source,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let options = crate::app::shell_wol_driver::test_service_matchbot_options(
                    &state.frontend,
                    &state.maps,
                    state.config.game_config(),
                    rules,
                    &state.process_assets,
                    &host,
                    &guest,
                )?;
                Ok(ShellCaptureReply::HostOptions(Box::new(options)))
            }
            ShellCaptureCommand::UseLanguage(tag) => {
                let rules_source = RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let applied = crate::app::shell_driver::use_language(
                    &mut state.frontend,
                    &mut state.maps,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &mut state.strings,
                    &tag,
                );
                Ok(ShellCaptureReply::Bool(applied))
            }
            ShellCaptureCommand::HoldShellExitForCapture => {
                hold_shell_exit_for_capture(&mut state.frontend.shell_exit);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HoldFullscreenMovieAtFrame(frame) => {
                state
                    .movie_player
                    .hold_at_frame_for_capture(&state.renderer.gpu, frame)?;
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::FullscreenMovieKey { code, pressed } => {
                crate::app::shell_movies_credits::fullscreen_movie_key(
                    state.platform.modifiers.live(),
                    &mut state.movie_player,
                    code,
                    pressed,
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::AcceptLoadingProgress { peer, percent } => {
                let accepted =
                    state
                        .loading
                        .accept_progress(&mut state.match_state.session, peer, percent);
                Ok(ShellCaptureReply::Bool(accepted))
            }
            ShellCaptureCommand::ApplyChooseMapLeave(leave) => {
                App::apply_choose_map_leave(state, leave);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::ApplyRandomMapLeave(leave) => {
                App::apply_random_map_leave(state, leave);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::ApplySavedGameInput(results) => {
                App::saved_game_input(
                    state,
                    crate::app::shell_saved_games::SavedGameInput::Results(results),
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::ApplySkirmishLeave(leave) => {
                App::apply_skirmish_leave(state, *leave);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::CloseReplays => {
                App::close_replays(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::EnterInGameMenuState(next) => {
                let rules_source = RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                App::enter_in_game_menu_state(
                    &mut state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &mut state.strings,
                    &mut state.audio,
                    &mut state.persistence,
                    &mut state.settings,
                    next,
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleCampaignMouseUp => {
                App::handle_campaign_mouse_up(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleCampaignScoreMouse(down) => {
                App::handle_campaign_score_mouse(state, down);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleChooseMapPromptMouseDown => Ok(ShellCaptureReply::Bool(
                App::handle_choose_map_prompt_mouse_down(state),
            )),
            ShellCaptureCommand::HandleChooseMapPromptMouseUp => Ok(ShellCaptureReply::Bool(
                App::handle_choose_map_prompt_mouse_up(state),
            )),
            ShellCaptureCommand::HandleLauncherOptionsMouse(down) => {
                App::handle_launcher_options_mouse(state, down);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleMainMenuDialogKey {
                code,
                pressed,
                repeat,
            } => Ok(ShellCaptureReply::Bool(App::handle_main_menu_dialog_key(
                state, code, pressed, repeat,
            ))),
            ShellCaptureCommand::HandleMainMenuShellAction(action) => {
                App::handle_main_menu_shell_action(state, action);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleMainMenuShellMouse(down) => {
                App::handle_main_menu_shell_mouse(state, down);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleModsMouse(down) => {
                App::handle_mods_mouse(state, down);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleMovieListMouse(down) => {
                App::handle_movie_list_mouse(state, down);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleReplaysMouse(down) => {
                App::handle_replays_mouse(state, down);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleScoreShellMouse(down) => {
                App::handle_score_shell_mouse(state, down);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleShellMessageBoxMouse(down) => {
                App::handle_shell_message_box_mouse(state, down);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleSinglePlayerShellAction(action) => {
                App::handle_single_player_shell_action(state, action);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleSkirmishBack => {
                App::handle_skirmish_back(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleSkirmishShellMouseDown => {
                App::handle_skirmish_shell_mouse_down(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleSkirmishShellMouseMove => {
                App::handle_skirmish_shell_mouse_move(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleSkirmishShellMouseUp => {
                App::handle_skirmish_shell_mouse_up(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleWolKey {
                code,
                pressed,
                text,
            } => {
                let text = text.as_deref();
                wol::route(
                    state,
                    WolCall::Key {
                        code,
                        pressed,
                        text,
                    },
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleWolMouseDown => {
                wol::route(state, WolCall::Pointer(Pointer::Down));
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleWolMouseMove => {
                wol::route(state, WolCall::Pointer(Pointer::Move));
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleWolMouseUp => {
                wol::route(state, WolCall::Pointer(Pointer::Up));
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::LeaveShellDialog { kind, then } => {
                match then {
                    LeaveShellThen::MainMenuAction(action) => {
                        App::leave_shell_dialog(state, kind, move |state| {
                            App::handle_main_menu_shell_action(state, action);
                        });
                    }
                    LeaveShellThen::SinglePlayerAction(action) => {
                        App::leave_shell_dialog(state, kind, move |state| {
                            App::handle_single_player_shell_action(state, action);
                        });
                    }
                    LeaveShellThen::OpenMoviesCreditsPage => {
                        App::leave_shell_dialog(state, kind, |state| {
                            crate::app::shell_movies_credits::open_movies_credits_page(
                                &mut state.frontend.chrome,
                                &mut state.frontend.main_menu,
                                &mut state.movies,
                                &mut state.dialogs,
                            );
                        });
                    }
                }
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::ReturnToMainMenu => {
                App::return_to_main_menu(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::ReturnToReplays => {
                App::return_to_replays(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::StartCreditsRoll(return_to) => {
                App::start_credits_roll(state, return_to);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::StartFullscreenMovie { name } => {
                App::start_fullscreen_movie(state, &name, MovieReturn::MoviesAndCredits);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::StartSpawnSession(request) => {
                App::start_spawn_session(state, *request)?;
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::ApplySidebarAction(action) => {
                let rules_source = RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                crate::app::in_game_dispatch::apply_sidebar_action(
                    &mut state.platform,
                    &state.config,
                    &state.renderer,
                    &state.diag,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &mut state.strings,
                    &mut state.audio,
                    &mut state.persistence,
                    &mut state.settings,
                    action,
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::ChromeMouseButton { button, pressed } => {
                let route = crate::app::in_game_dispatch::chrome_mouse_button(
                    &mut state.platform,
                    &state.config,
                    &mut state.renderer,
                    &mut state.diag,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.maps,
                    &mut state.match_state,
                    &state.shell_rules,
                    &state.process_assets,
                    &mut state.strings,
                    &mut state.audio,
                    &mut state.persistence,
                    &mut state.settings,
                    button,
                    pressed,
                );
                Ok(ShellCaptureReply::ChromeRoute(route))
            }
            ShellCaptureCommand::ChatReceivePacket { name, color, text } => {
                let rules_source = RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let mut sounds = crate::app::ui_sound::UiSounds::default();
                crate::app::input_driver::chat_receive_packet(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &mut sounds,
                    &state.settings,
                    &name,
                    color,
                    &text,
                );
                let rules = active_rules(
                    rules_source,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                crate::app::ui_sound::play_ui_sounds(
                    rules,
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::CursorMovedInGame => {
                crate::app::input_driver::handle_cursor_moved_in_game(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::HandleMouseInput { button, state: btn } => {
                crate::app::input_driver::handle_mouse_input(state, button, btn);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::InGameKeyEdge {
                physical,
                logical,
                unmodified,
                location,
                state: edge_state,
                repeat,
                text,
                paused_at_event,
            } => {
                crate::app::input_driver::in_game_key_edge(
                    state,
                    crate::app::types::InGameKeyEdge {
                        physical,
                        logical: &logical,
                        unmodified: &unmodified,
                        location,
                        state: edge_state,
                        repeat,
                        text: text.as_deref(),
                    },
                    paused_at_event,
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::WatchingKey {
                code,
                pressed,
                repeat,
            } => {
                let rules_source = RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let handled = crate::app::input_driver::watching_key(
                    &state.platform,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &mut state.audio.sfx_player,
                    code,
                    pressed,
                    repeat,
                );
                Ok(ShellCaptureReply::Bool(handled))
            }
            ShellCaptureCommand::WatchingMouse { button, pressed } => {
                let rules_source = RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                crate::app::input_driver::watching_mouse(
                    &state.platform,
                    &mut state.renderer,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                    button,
                    pressed,
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::AdvanceExactStep => {
                let receipt =
                    crate::app::match_runtime::sim_tick_driver::advance_in_game_runtime_exact_step(
                        state,
                    )?;
                Ok(ShellCaptureReply::ExactStep(Box::new(receipt)))
            }
            ShellCaptureCommand::FinishThreadedFrame => {
                crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::ActivateAbort(button) => {
                let rules_source = RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                crate::app::menus_driver::activate_abort(
                    &mut state.platform,
                    &state.config,
                    &state.renderer,
                    &state.diag,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &mut state.strings,
                    &mut state.audio,
                    &mut state.persistence,
                    &mut state.settings,
                    button,
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::KeyboardCursorMoved => {
                crate::app::menus_driver::keyboard_input(state, KeyboardInput::Move);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::KeyboardMouse { button, pressed } => {
                crate::app::menus_driver::keyboard_input(
                    state,
                    KeyboardInput::Button(button, pressed),
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SaveGame {
                description,
                overwrite,
            } => {
                let path = crate::app::persistence::commands::save_game(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &mut state.match_state,
                    &state.persistence,
                    &state.settings,
                    &state.audio,
                    &state.diag,
                    &state.process_assets,
                    &description,
                    overwrite.as_deref(),
                )?;
                Ok(ShellCaptureReply::Path(path))
            }
            ShellCaptureCommand::TryLoadSaveFile(path) => {
                crate::app::persistence::commands::try_load_save_file(state, &path)?;
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::CoopScoreMouse { button, pressed } => {
                crate::app::online_driver::coop_score_input(
                    state,
                    crate::app::input::coop_score::CoopScoreInput::Button(button, pressed),
                );
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::CoopServiceEvent(event) => {
                let difficulty = state
                    .frontend
                    .multiplayer_shell_runtime
                    .cooperative_difficulty();
                let step = state
                    .match_state
                    .session
                    .cooperative_round_event(*event, difficulty)?;
                crate::app::online_driver::coop_round_step(state, step);
                state.platform.window.request_redraw();
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::LanApplyStep(step) => {
                lan::apply_step(state, *step);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::LanCursorMoved => {
                lan::route(state, LanInput::Move);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::LanKeyPress { code, text } => {
                lan::route(state, LanInput::Press(code, text.as_deref()));
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::LanMouse { button, pressed } => {
                lan::route(state, LanInput::Button(button, pressed));
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupApplyAction(action) => {
                setup::apply_action(state, *action);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupCursorMoved => {
                setup::route(state, SetupInput::Move);
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupKeyPress { code, text } => {
                setup::route(state, SetupInput::Press(code, text.as_deref()));
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupMouse { button, pressed } => {
                setup::route(state, SetupInput::Button(button, pressed));
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupPrepareLanGuestHandoff => {
                setup::prepare_lan_guest_handoff(state)?;
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupServiceEvent(event) => {
                setup::service_event(state, *event)?;
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupWheel(lines) => Ok(ShellCaptureReply::Bool(
                setup::route(state, SetupInput::Wheel(lines)).taken,
            )),
            ShellCaptureCommand::SetupWolMapStatus { name, status } => {
                let name = &name;
                wol_room_event(state, WolRoomEvent::MapStatus { name, status })?;
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupWolPlayerReady { name, value } => {
                let name = &name;
                wol_room_event(state, WolRoomEvent::Ready { name, value })?;
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupWolUserJoined(name) => {
                wol_room_event(state, WolRoomEvent::Joined(name))?;
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::SetupWolUserLeft { name, operator } => {
                let name = &name;
                wol_room_event(state, WolRoomEvent::Left { name, operator })?;
                Ok(ShellCaptureReply::Done)
            }
            ShellCaptureCommand::WolServiceEvent(event) => {
                wol::service_event(state, *event);
                Ok(ShellCaptureReply::Done)
            }
        }
    }
}
