//! A family dialog's teardown: its slide-out, and what the slide leads to once
//! it has run (`Layer::Entry`).

use crate::app::frontend::shell_chrome::ShellSlideKind;
use crate::app::frontend::shell_transition::{ShellExitStart, advance_shell_exit, begin_shell_exit};
use crate::app::input::keyboard::KeyboardExit;
use crate::app::ui_sound::{UiSound, play_ui_sounds};
use crate::app::{App, AppState};
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::keyboard::KeyboardParent;
use crate::util::time::Instant;

/// What a family dialog's teardown leads to once its slide-out has run. It is
/// a value the exit keeps until then, and [`ShellExitThen::run`] is the one
/// place that acts on it.
pub(crate) enum ShellExitThen {
    /// Keyboard Options closes and the page it was opened from comes back.
    CloseKeyboard(KeyboardExit),
    /// Load Saved Game's Replays button: the replay list.
    OpenReplays,
    /// Load Saved Game's Back: Single Player.
    CloseLoadSavedGame,
    /// The room's agreed game starts loading.
    StartNetworkGame { agreed_seed: u32 },
    /// A continuation still written as code. Give a new one a variant above.
    Run(Box<dyn FnOnce(&mut AppState)>),
}

impl ShellExitThen {
    pub(crate) fn run(self, state: &mut AppState) {
        match self {
            Self::CloseKeyboard(exit) => {
                let Some(parent) = crate::app::input::keyboard::commit_close(
                    &state.platform.window,
                    &state.config,
                    state.frontend.main_menu.keyboard_dialog_slot_mut(),
                    &mut state.match_state.input,
                    &mut state.match_state.ui_modules,
                    &state.process_assets,
                    exit,
                ) else {
                    return;
                };
                match parent {
                    KeyboardParent::Launcher => {
                        crate::app::shell_main_menu::open_launcher_options_dialog(
                            &state.platform,
                            &state.config,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            &mut state.frontend.main_menu,
                            &mut state.dialogs,
                            &state.process_assets,
                            &state.strings,
                            &state.audio,
                            &state.settings,
                        );
                    }
                    KeyboardParent::GameControls => {
                        let rules_source = state.frontend.chrome.rules_source();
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
                            &state.strings,
                            &mut state.audio,
                            &state.persistence,
                            &mut state.settings,
                            InGameMenuState::GameControls,
                        );
                    }
                }
            }
            Self::OpenReplays => {
                crate::app::shell_movies_credits::open_replays(
                    &state.renderer,
                    &state.shell_layout,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.replays,
                    &mut state.dialogs,
                );
            }
            Self::CloseLoadSavedGame => {
                crate::app::shell_load_saved_game::commit_load_saved_game_back(
                    &mut state.saved_games,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.persistence.repository,
                );
            }
            Self::StartNetworkGame { agreed_seed } => {
                crate::app::online_driver::setup::commit_start(state, agreed_seed);
            }
            Self::Run(then) => then(state),
        }
    }
}

impl App {
    pub(in crate::app) fn leave_shell_dialog(
        state: &mut AppState,
        kind: ShellSlideKind,
        then: impl FnOnce(&mut AppState) + 'static,
    ) {
        Self::leave_shell_dialog_then(state, kind, ShellExitThen::Run(Box::new(then)));
    }

    pub(in crate::app) fn leave_shell_dialog_for_network_start(
        state: &mut AppState,
        dialog: crate::ui::multiplayer_setup::SetupDialog,
        agreed_seed: u32,
    ) {
        Self::leave_shell_dialog_then(
            state,
            ShellSlideKind::NetworkSetup(dialog),
            ShellExitThen::StartNetworkGame { agreed_seed },
        );
    }

    /// Slide dialog `kind` out, then run `then`. A dialog that is not
    /// steadily showing runs it at once.
    pub(in crate::app) fn leave_shell_dialog_then(
        state: &mut AppState,
        kind: ShellSlideKind,
        then: ShellExitThen,
    ) {
        let network_start = matches!(then, ShellExitThen::StartNetworkGame { .. });
        let (shell_exit, ctx) = state.frontend.split_shell_exit();
        match begin_shell_exit(
            &state.renderer.gpu,
            &state.shell_art,
            &ctx,
            shell_exit,
            &state.movie_player,
            &state.movies,
            &state.shell_layout,
            &state.match_state.session,
            state.match_state.session_mode(),
            kind,
            network_start,
            then,
        ) {
            ShellExitStart::Sliding => {
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        state.frontend.chrome.rules_source(),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    UiSound::GuiMoveOut.into(),
                );
            }
            ShellExitStart::Immediate(then) => then.run(state),
            ShellExitStart::AlreadyLeaving => {}
        }
    }

    pub(in crate::app) fn drive_shell_exit(state: &mut AppState) {
        let hidden_online_start =
            Self::online_start_runs_while_hidden(&state.platform, &state.match_state);
        let (shell_exit, ctx) = state.frontend.split_shell_exit();
        if let Some(then) = advance_shell_exit(
            &state.shell_art,
            &ctx,
            shell_exit,
            &state.movie_player,
            &state.movies,
            &state.shell_layout,
            &state.match_state.session,
            state.match_state.session_mode(),
            &mut state.audio.sfx_player,
            hidden_online_start,
            Instant::now(),
        ) {
            then.run(state);
        }
    }
}
