//! A family dialog's teardown: its slide-out, and what the slide leads to once
//! it has run (`Layer::Entry`).

use crate::app::frontend::credits_roll::CreditsReturn;
use crate::app::frontend::shell_chrome::ShellSlideKind;
use crate::app::frontend::shell_transition::{ShellExitStart, advance_shell_exit, begin_shell_exit};
use crate::app::input::keyboard::KeyboardExit;
use crate::app::input::precedence::ScreenPage;
use crate::app::loading::pump::ReplayLaunch;
use crate::app::online_driver::setup::SetupLeave;
use crate::app::online_driver::wol::WolCall;
use crate::app::shell_campaign::CampaignSelection;
use crate::app::shell_lan::LanLobbyStep;
use crate::app::shell_movies_credits::{MoviesCreditsEffect, SNEAK_PEEK_MOVIE};
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolSlide;
use crate::app::ui_sound::{UiSound, play_ui_sounds};
use crate::app::{App, AppState};
use crate::map::rmg::saved_seeds::SavedSeedFile;
use crate::skirmish_launch::SkirmishLaunchSession;
use crate::ui::main_menu_dialogs::options::{Category, LauncherParentResult};
use crate::ui::main_menu_shell::MainMenuShellAction;
use crate::ui::movies_credits_shell::MoviesCreditsAction;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::keyboard::KeyboardParent;
use crate::ui::single_player_shell::SinglePlayerShellAction;
use crate::util::time::Instant;

use super::MovieReturn;

/// What a family dialog's teardown leads to once its slide-out has run. It is
/// a value the exit keeps until then, and [`ShellExitThen::run`] is the one
/// place that acts on it.
pub(crate) enum ShellExitThen {
    /// Keyboard Options closes and the page it was opened from comes back.
    CloseKeyboard(KeyboardExit),
    /// The in-game menu shows this page (or closes) over the running match.
    InGameMenu(InGameMenuState),
    /// Load Saved Game's Replays button: the replay list.
    OpenReplays,
    /// Load Saved Game's Back: Single Player.
    CloseLoadSavedGame,
    /// The room's agreed game starts loading.
    StartNetworkGame { agreed_seed: u32 },
    /// A result page's Continue: the finished match closes.
    LeaveMissionResult,
    /// The campaign's last result page: back to the shell.
    CampaignEndReturn,
    /// A network room's Back.
    NetworkSetupBack,
    /// A Main Menu button.
    MainMenuAction(MainMenuShellAction),
    /// A Single Player button.
    SinglePlayerAction(SinglePlayerShellAction),
    /// A Movies & Credits button.
    MoviesCreditsAction(MoviesCreditsAction),
    /// Movies & Credits opens again.
    OpenMoviesCredits,
    /// The movie list's Play: the selected movie starts.
    PlaySelectedMovie,
    /// Options opens.
    OpenLauncherOptions,
    /// The game quits: settings are saved and the quit cascade starts.
    ConfirmQuit,
    /// Options closes with this result.
    CommitLauncherOptions(LauncherParentResult),
    /// Options closes and the update check opens.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    CheckForUpdates,
    /// Options slides in on another category's column.
    SelectOptionsCategory(Category),
    /// Android Back on an Options category: its main column again.
    #[cfg(target_os = "android")]
    ReturnToLauncherMain {
        plan: crate::util::play_profiles::MenuPlan,
        has_mods: bool,
    },
    /// The update offer opens over the main menu.
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    OpenUpdateOffer,
    /// Mods' Back: Options again.
    CloseMods,
    /// Mods' Mix Mods.
    OpenMixMods,
    /// Mix Mods' Back: Mods again.
    CloseMixMods,
    /// Mods' Get Mods.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    OpenGetMods,
    /// Get Mods' Back: Mods again.
    CloseGetMods,
    /// The replay list's Back.
    CloseReplays,
    /// A replay starts loading.
    WatchReplay(Box<ReplayLaunch>),
    /// The campaign page's Back: Single Player.
    CampaignBack,
    /// A chosen campaign starts.
    StartCampaign(CampaignSelection),
    /// Random Map's Cancel.
    CancelRandomMap,
    /// Random Map's Accept.
    AcceptRandomMap,
    /// Choose Map's saved seed: Random Map opens on it.
    ChooseMapSavedSeed(SavedSeedFile),
    /// Choose Map's Use: the selection it holds.
    ChooseMapSelection,
    ChooseMission(crate::ui::skirmish_shell::map_browser::MissionPick),
    /// Choose Map's Cancel.
    CloseChooseMap,
    /// Choose Map's Create Random Map.
    ChooseMapRandomMap,
    /// Skirmish's Start.
    StartSkirmish(Box<SkirmishLaunchSession>),
    /// Skirmish's Back.
    SkirmishBack,
    /// Skirmish's Choose Map.
    SkirmishChooseMap,
    /// The LAN lobby's step: back to the main menu, or into a room.
    Lan(LanLobbyStep),
    /// Where a network room's slide-out leads.
    Setup(SetupLeave),
    /// What an online page's slide-out leads to.
    Wol(WolSlide),
}

impl ShellExitThen {
    pub(crate) fn run(self, state: &mut AppState) {
        match self {
            Self::CloseKeyboard(exit) => {
                #[cfg(target_os = "horizon")]
                if state.frontend.main_menu.take_controller_dialog().is_some() {
                    state.platform.window.horizon_set_pad_diagnostic(false);
                }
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
                    KeyboardParent::Launcher => Self::OpenLauncherOptions.run(state),
                    KeyboardParent::GameControls => {
                        Self::InGameMenu(InGameMenuState::GameControls).run(state)
                    }
                }
            }
            Self::InGameMenu(menu) => {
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
                    menu,
                );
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
            Self::LeaveMissionResult => App::leave_mission_result_screen(state),
            Self::CampaignEndReturn => crate::app::online_driver::coop_return_to_shell(state),
            Self::NetworkSetupBack => crate::app::online_driver::setup::commit_back(state),
            Self::MainMenuAction(action) => App::handle_main_menu_shell_action(state, action),
            Self::SinglePlayerAction(action) => {
                App::handle_single_player_shell_action(state, action)
            }
            Self::MoviesCreditsAction(action) => {
                match crate::app::shell_movies_credits::handle_movies_credits_action(
                    &state.renderer.gpu,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.movies,
                    &mut state.dialogs,
                    &state.settings,
                    action,
                ) {
                    Some(MoviesCreditsEffect::SneakPeeks) => {
                        App::fullscreen_movie(
                            state,
                            crate::app::shell_driver::MovieStep::Start(
                                SNEAK_PEEK_MOVIE,
                                MovieReturn::MoviesAndCredits,
                            ),
                        );
                    }
                    Some(MoviesCreditsEffect::ViewCredits) => App::credits_roll(
                        state,
                        crate::app::shell_driver::CreditsStep::Start(
                            CreditsReturn::MoviesAndCredits,
                        ),
                    ),
                    None => {}
                }
            }
            Self::OpenMoviesCredits => crate::app::shell_movies_credits::open_movies_credits_page(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
            ),
            Self::PlaySelectedMovie => {
                if let Some(file) = crate::app::shell_movies_credits::play_selected_movie(
                    &state.dialogs,
                    &mut state.movies,
                ) {
                    App::fullscreen_movie(
                        state,
                        crate::app::shell_driver::MovieStep::Start(file, MovieReturn::MovieList),
                    );
                }
            }
            Self::OpenLauncherOptions => {
                let has_map_module = crate::app::ui_modules::allows_map_ui(&state.process_assets)
                    && state.maps.catalog().records().iter()
                        .any(|map| !map.is_online() && map.has_ui_module);
                state.frontend.main_menu.set_options_have_map_module(has_map_module);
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
                )
            }
            Self::ConfirmQuit => {
                let rules_source = state.frontend.chrome.rules_source();
                App::confirm_quit(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.settings,
                )
            }
            Self::CommitLauncherOptions(result) => App::commit_launcher_options_result(
                &mut state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.match_state,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.persistence,
                &mut state.settings,
                result,
            ),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Self::CheckForUpdates => {
                Self::CommitLauncherOptions(LauncherParentResult::Back).run(state);
                crate::app::updater::open_check(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.updater,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                );
            }
            Self::SelectOptionsCategory(category) => {
                crate::app::shell_main_menu::select_options_category(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    category,
                )
            }
            #[cfg(target_os = "android")]
            Self::ReturnToLauncherMain { plan, has_mods } => {
                crate::app::shell_main_menu::return_to_launcher_main(
                    &state.platform,
                    &state.renderer,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.settings,
                    plan,
                    has_mods,
                )
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Self::OpenUpdateOffer => crate::app::updater::open_offer(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &state.frontend.updater,
                &mut state.dialogs,
                &state.process_assets,
                &state.settings,
            ),
            Self::CloseMods => {
                crate::app::shell_mods::close_mods_page(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                );
                Self::OpenLauncherOptions.run(state);
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            Self::OpenGetMods => crate::app::shell_get_mods::open_get_mods_page(
                state.config.game_config(),
                &state.renderer.gpu,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.mods,
                &mut state.dialogs,
                &state.shell_layout,
            ),
            Self::OpenMixMods => crate::app::shell_mix_mods::open_mix_mods_page(
                state.config.game_config(),
                &state.renderer.gpu,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.mods,
                &mut state.dialogs,
                &state.shell_layout,
            ),
            Self::CloseMixMods | Self::CloseGetMods => {
                state.frontend.mods.library_mut().close();
                crate::app::shell_mods::open_mods_page(
                    state.config.game_config(),
                    &state.renderer.gpu,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                    &state.shell_layout,
                );
            }
            Self::CloseReplays => {
                crate::app::shell_movies_credits::commit_replays_back(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &mut state.frontend.replays,
                    &state.saved_games,
                );
                if state.frontend.chrome.shell_route() == ShellRoute::LoadSavedGame {
                    App::screen_pointer(state, ScreenPage::LoadSavedGame, None);
                }
            }
            Self::WatchReplay(launch) => {
                App::replays(state, crate::app::shell_driver::ReplaysStep::Load(*launch))
            }
            Self::CampaignBack => crate::app::shell_campaign::commit_campaign_back(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.campaign_shell,
                &mut state.dialogs,
                &state.persistence.repository,
            ),
            Self::StartCampaign(selection) => App::commit_campaign_start(state, selection),
            Self::CancelRandomMap => crate::app::shell_random_map::cancel_random_map_setup(
                state.config.game_config(),
                &state.match_state.session,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.skirmish_aux,
                &mut state.frontend.multiplayer_shell_runtime,
            ),
            Self::AcceptRandomMap => {
                App::random_map(state, crate::app::shell_driver::RandomMapStep::Accept);
            }
            Self::ChooseMapSavedSeed(file) => {
                Self::ChooseMapRandomMap.run(state);
                crate::app::shell_saved_seeds::load_random_map_seed(
                    state.config.game_config(),
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.skirmish_aux,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &state.maps,
                    &state.match_state.session,
                    &mut state.match_state.sim_runtime,
                    &mut state.process_assets,
                    &state.strings,
                    &state.random,
                    &file,
                    true,
                );
            }
            Self::ChooseMission(pick) => {
                Self::CloseChooseMap.run(state);
                crate::app::online_driver::setup::apply_action(
                    state,
                    crate::ui::multiplayer_setup::SetupAction::UseMission(pick),
                );
            }
            Self::ChooseMapSelection => {
                if let Some(selection) = state
                    .frontend
                    .skirmish_shell_state
                    .choose_map_modal_mut()
                    .and_then(|modal| modal.use_selection.take())
                {
                    App::choose_map(
                        state,
                        crate::app::shell_driver::ChooseMapInput::Use(selection),
                    );
                }
            }
            Self::CloseChooseMap => crate::app::shell_skirmish::close_choose_map_modal(
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
            ),
            Self::ChooseMapRandomMap => crate::app::shell_skirmish::commit_choose_map_random_map(
                state.config.game_config(),
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.multiplayer_shell_runtime,
                &state.process_assets,
            ),
            Self::StartSkirmish(session) => App::commit_skirmish_start(state, *session),
            Self::SkirmishBack => crate::app::shell_skirmish::commit_skirmish_back(
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.dialogs,
                &state.persistence.repository,
            ),
            Self::SkirmishChooseMap => {
                let setup_open = crate::app::shell_network_setup::setup_dialog_open(
                    state.frontend.network_setup_protocol.as_ref(),
                );
                crate::app::shell_skirmish::open_choose_map_from_skirmish(
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &mut state.dialogs,
                    &mut state.maps,
                    &state.match_state.session,
                    state.match_state.session_mode(),
                    setup_open,
                    &mut state.process_assets,
                    &state.strings,
                );
            }
            Self::Lan(step) => crate::app::online_driver::lan::leave(state, step),
            Self::Setup(then) => crate::app::online_driver::setup::after_leave(state, then),
            Self::Wol(slide) => {
                crate::app::online_driver::wol::route(state, WolCall::Commit(slide));
            }
        }
    }
}

impl App {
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
