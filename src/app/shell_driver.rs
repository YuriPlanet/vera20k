//! Entry-layer shell orchestration: route transitions, deferred shell exits,
//! movie continuations, campaign/replay launches, language reloads, and
//! launcher options / message-box dispatch.

use super::*;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::credits_roll::CreditsReturn;
use crate::app::frontend::frontend_owners::{ShellMessageBox, ShellMessageBoxPurpose as Purpose};
use crate::app::frontend::fullscreen_movie::{FullscreenMovie, MoviePlayer, movie_stem};
use crate::app::frontend::menu_page_render::FamilyPage;
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellSlideKind;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::frontend::shell_transition;

/// What a family dialog's teardown leads to once its slide-out has run.
pub(crate) type ShellExitThen = Box<dyn FnOnce(&mut AppState)>;
use crate::app::frontend::state::FrontendState;
use crate::app::input::precedence::ScreenPage;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::movie_playback::MovieActivity;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_campaign::{CampaignAction, CampaignSelection};
use crate::app::shell_main_menu::{CampaignScoreAction, ScoreShellAction};
use crate::app::shell_mods::ModsAction;
use crate::app::shell_movies_credits::{
    CreditsReturnAction, MovieListAction, MoviesCreditsEffect, ReplaysAction, SNEAK_PEEK_MOVIE,
};
use crate::app::shell_random_map::RandomMapLeave;
use crate::app::shell_route::ShellRoute;
use crate::app::shell_skirmish::{ChooseMapLeave, SkirmishLeave};
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::ui::main_menu_dialogs::options::LauncherParentResult;
use crate::ui::movies_credits_shell::MovieCatalog;
use crate::ui::shell::controller::{DialogController, gui_input};
use crate::ui::shell::keyboard::KeyboardParent;
use crate::ui::shell::page::PageCue;
use crate::util::time::{Duration, Instant};
use winit::event::KeyEvent;
use winit::keyboard::{KeyCode, PhysicalKey};

/// The continuation owned by fullscreen movie playback: what the movie player
/// hands back when the clip ends.
pub(crate) enum MovieReturn {
    /// Startup presents the splash screen next.
    StartupLogo,
    /// Startup draws the empty shell backdrop next; the main menu follows.
    StartupIntro,
    /// Sneak Peeks returns to Movies & Credits.
    MoviesAndCredits,
    /// Movie list playback reopens the movie list.
    MovieList,
    /// Campaign startup continues into map loading after the Intro/Brief clip.
    CampaignStart(Box<crate::app::loading::pump::LoadingRequest>),
    /// Post-load campaign action movie transitions into tactical play.
    CampaignLoaded(Box<crate::app::loading::init::MapLoadResult>),
    /// Triggered in-game fullscreen movie returns to the active tactical world.
    RunningScenario,
    /// Campaign victory movie resumes the staged scenario exit destination.
    CampaignResult(Box<crate::app::match_runtime::scenario_exit::ScenarioExitDestination>),
    /// Post-score / pre-map-select / final victory movie continues the victory chain.
    CampaignVictory(Box<crate::app::campaign_victory::CampaignVictory>),
    /// Defeat movie returns to the empty backdrop and replay prompt.
    CampaignDefeat(Box<crate::app::campaign_defeat::CampaignDefeat>),
}

impl MovieReturn {
    /// How the clip responds to window focus changes: shell clips behave like
    /// out-of-match movies, while campaign and trigger clips follow the match
    /// session mode.
    pub(crate) fn activity(&self, platform: &PlatformState, session: SessionMode) -> MovieActivity {
        match self {
            Self::StartupLogo | Self::StartupIntro | Self::MoviesAndCredits | Self::MovieList => {
                platform.focus.movie_activity(None)
            }
            _ => platform.focus.movie_activity(Some(session)),
        }
    }
}

/// Switch interface language and refresh all live labels across shell, match,
/// loading, and online screens.
pub(crate) fn use_language(
    frontend: &mut FrontendState,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &mut Strings,
    tag: &str,
) -> bool {
    if !crate::i18n::select(tag) {
        return false;
    }
    refresh_string_key_labels(
        frontend,
        maps,
        match_state,
        rules_source,
        shell_rules,
        strings,
    );
    true
}

/// Re-resolve the loaded string table, map titles, open option/keyboard/WOL
/// labels, and loading status texts after a language or string-keys toggle.
pub(crate) fn refresh_string_key_labels(
    frontend: &mut FrontendState,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &mut Strings,
) {
    if let Some(csf) = strings.apply_language() {
        maps.relabel(csf);
    }
    let choices = crate::i18n::choices();
    let selected = crate::i18n::selected_language();
    let option_labels =
        super::shell_main_menu::launcher_options_labels(frontend.chrome.shell_route(), strings);
    if let Some(dialog) = frontend.main_menu.options_dialog_mut() {
        dialog.set_labels(option_labels.clone());
        dialog.set_languages(choices.clone(), selected.clone());
    }
    if let Some(message_box) = frontend.main_menu.shell_message_box_mut()
        && message_box.menu_settings_mut().is_some()
    {
        let csf = |key: &str, fallback: &str| strings.label(key, fallback);
        message_box.shell_box = crate::ui::main_menu_dialogs::shell_menu(&csf);
        if let Some(dialog) = message_box.menu_settings_mut() {
            dialog.set_labels(option_labels.clone());
            dialog.set_languages(choices.clone(), selected.clone());
        }
    }
    if let Some(page) = match_state.menus.options_page_mut() {
        page.dialog.set_labels(option_labels);
        page.dialog.set_languages(choices, selected);
        crate::app::input::pause_menu::refresh_in_game_options_labels(
            match_state.match_presentation.in_game_options(),
            &mut page.dialog,
            strings,
        );
    }
    crate::app::loading::transitions::resolve_status_texts(
        match_state,
        rules_source,
        shell_rules,
        strings,
    );
    crate::app::input::keyboard::refresh_title(
        frontend.main_menu.keyboard_dialog_slot_mut(),
        strings,
    );
    crate::app::persistence::play_profiles::relocalize_skirmish_profile_choices(
        &mut frontend.skirmish_shell_state,
    );
    if let Some(visit) = frontend.wol.as_mut()
        && let crate::app::shell_wol::WolPage::Login(login) = visit.page_mut()
    {
        for form in login.form.iter_mut().chain(login.account.iter_mut()) {
            form.refresh_text();
        }
    }
}

/// Toggle the developer string-keys display hotkey.
pub(crate) fn toggle_string_keys_view(
    window: &crate::app::state::PlatformWindow,
    frontend: &mut FrontendState,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &mut Strings,
) {
    if !crate::i18n::string_keys_enabled() {
        return;
    }
    let keys = crate::i18n::toggle_string_keys();
    refresh_string_key_labels(
        frontend,
        maps,
        match_state,
        rules_source,
        shell_rules,
        strings,
    );
    log::info!(target: "vera20k::app::shell_main_menu", "String keys: {}", if keys { "keys" } else { "values" });
    window.request_redraw();
}

impl App {
    pub(super) fn handle_score_shell_mouse(state: &mut AppState, down: Option<bool>) {
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        match super::shell_main_menu::handle_score_shell_mouse(
            &state.renderer.gpu,
            &state.shell_layout,
            &mut state.frontend.chrome,
            &mut state.frontend.scores,
            &state.frontend.replays,
            &mut state.dialogs,
            &state.match_state.input,
            rules,
            &state.process_assets,
            &mut state.audio.sfx_player,
            down,
        ) {
            Some(ScoreShellAction::WatchReplay) => {
                Self::watch_replay(state, ShellSlideKind::Score)
            }
            Some(ScoreShellAction::Continue) => Self::leave_shell_dialog(
                state,
                ShellSlideKind::Score,
                App::leave_mission_result_screen,
            ),
            None => {}
        }
    }

    pub(super) fn handle_campaign_score_mouse(state: &mut AppState, down: Option<bool>) {
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        match super::shell_main_menu::handle_campaign_score_mouse(
            &state.renderer.gpu,
            &state.shell_layout,
            &state.frontend.scores,
            &mut state.dialogs,
            &state.match_state.input,
            rules,
            &state.process_assets,
            &mut state.audio.sfx_player,
            down,
        ) {
            Some(CampaignScoreAction::VictoryContinue) => Self::leave_shell_dialog(
                state,
                ShellSlideKind::CampaignScore,
                App::leave_mission_result_screen,
            ),
            Some(CampaignScoreAction::CampaignEndContinue) => Self::leave_shell_dialog(
                state,
                ShellSlideKind::CampaignEnd,
                crate::app::online_driver::coop_campaign_end_continue,
            ),
            None => {}
        }
    }

    /// Shared teardown for result-screen exit: flush replay log, retire the
    /// scenario, and either advance a campaign victory or return to the shell.
    pub(super) fn leave_mission_result_screen(state: &mut AppState) {
        super::shell_main_menu::stop_campaign_score_anim_sound(&mut state.audio.sfx_player);
        let campaign_victory = Self::take_campaign_victory(
            &mut state.match_state,
            &state.process_assets,
            &state.settings,
        );
        Self::close_finished_scenario(state);
        match campaign_victory {
            Some(victory) => Self::advance_campaign_victory(state, victory),
            None => Self::resume_shell_after_match(state),
        }
    }

    pub(super) fn close_finished_scenario(state: &mut AppState) {
        Self::retire_finished_scenario(state);
        Self::persist_returned_session_toggles(&mut state.frontend, &state.match_state);
        state.frontend.scores.set_score_page(None);
        state.frontend.replays.record_result(None);
        state.frontend.scores.set_campaign_score_page(None);
        state.frontend.scores.set_score_art(None);
        state.frontend.scores.set_campaign_score_art(None);
        state.frontend.chrome.set_screen(GameScreen::MainMenu);
    }

    pub(crate) fn retire_finished_scenario(state: &mut AppState) {
        crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
        if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {
            runtime.simulation.retire_scenario_started();
        }
        if let Some(report) = crate::app::lan_service::return_transport(
            &state.match_state.sim_runtime,
            &mut state.match_state.live_network,
            &mut state.match_state.network_quality,
            &mut state.match_state.session,
            &mut state.match_state.lan_service,
        ) {
            crate::app::shell_wol::keep_network_report(state.frontend.wol.as_mut(), &report);
        }
        let _ = crate::app::match_runtime::sim_tick_driver::flush_replay_log(state);
        Self::capture_returned_multiplayer_scenario(
            &mut state.frontend,
            &state.match_state.sim_runtime,
        );
        state.match_state.startup.clear();
        state.match_state.scenario_elapsed_clock.reset();
        state.match_state.input.set_zoom_immediate(1.0);
        state.shell_art.release_in_game_pictures();
    }

    pub(crate) fn resume_shell_after_match(state: &mut AppState) {
        if state.external_launch.is_external() {
            if !crate::app::shell_wol::end_spawned_match(state.frontend.wol.as_mut()) {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::start_quit_cascade(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.settings,
                );
            }
            return;
        }
        if state.match_state.session.network_return_context().is_some() {
            crate::app::online_driver::setup::return_after_match(state);
            return;
        }
        if state.frontend.chrome.shell_route() == ShellRoute::Skirmish {
            super::shell_main_menu::enter_native_skirmish_from_single_player(
                &state.platform.window,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.dialogs,
                &state.maps,
                &mut state.match_state.session,
                &mut state.match_state.sim_runtime,
                &mut state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                &state.settings,
                &state.random,
            );
        }
    }

    pub(super) fn render_shell_error(
        game_config: Option<&GameConfig>,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        input: &MatchInputState,
        process_assets: &ProcessAssets,
        strings: &Strings,
        startup: &mut crate::app::startup::Startup,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) -> Result<()> {
        crate::app::frontend::status_screen::apply_import_events(startup.asset_import_mut());
        let error = frontend
            .main_menu
            .ensure_shell_error(|| crate::i18n::tr("VERA:MenuResourcesMissing"))
            .to_owned();
        let game_files = game_config.map(|config| config.paths.ra2_dir.clone());
        let (title, text) =
            if crate::ui::asset_import::AVAILABLE && startup.asset_import().is_open() {
                let game_files_text =
                    super::shell_main_menu::game_installation_label(game_files.as_deref());
                (
                    startup.asset_import().title(),
                    startup.asset_import().body(&game_files_text, ""),
                )
            } else {
                let (title, mut text) = super::shell_main_menu::shell_error_card(
                    cfg!(target_os = "windows"),
                    startup.files(),
                    process_assets.manager().is_some(),
                    game_files.as_deref(),
                    crate::util::logging::log_file(),
                    &error,
                );
                if let Some(active) = frontend.mods.active() {
                    text.push_str("\n\n");
                    text.push_str(&crate::app::mods::start_failed_text(&active.title));
                }
                if let Some(folder) = startup.unopened_folder() {
                    text.push_str("\n\n");
                    text.push_str(&crate::i18n::tr_fill(
                        "VERA:ModsFolderIsHere",
                        &[("folder", &folder.display())],
                    ));
                }
                (title, text)
            };
        let buttons =
            crate::app::frontend::status_screen::shell_error_buttons(startup, process_assets);
        crate::app::frontend::status_screen::render(
            renderer,
            frontend.chrome.screen(),
            input,
            strings,
            startup,
            crate::app::BUILD_STAMP,
            encoder,
            view,
            &title,
            &text,
            buttons,
        );
        Ok(())
    }

    pub(super) fn handle_status_screen_event(
        state: &mut AppState,
        event: &winit::event::WindowEvent,
        event_loop: &winit::event_loop::ActiveEventLoop,
    ) -> bool {
        use crate::app::frontend::status_screen::{Buttons, CardEvent};
        use crate::app::input::precedence::{InputLayer, ModalPage, ScreenPage, input_layer};
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let buttons = match input_layer(
            &state.platform,
            &state.renderer,
            &state.shell_art,
            &state.frontend,
            &state.movie_player,
            &state.movies,
            &state.match_state,
            rules,
            &state.settings,
            &state.saved_games,
            &state.exit,
        ) {
            InputLayer::Page(ModalPage::ShellError) => {
                Some(Buttons::for_shell_error(&state.startup, &state.process_assets))
            }
            InputLayer::Screen(ScreenPage::ResultCard) => {
                Some(Buttons::for_result(state.frontend.replays.result().is_some()))
            }
            InputLayer::Screen(ScreenPage::InGameCard) => Some(
                if state.match_state.menus.in_game_menu()
                    == crate::ui::pause_menu::InGameMenuState::AbortConfirm
                {
                    Buttons::ABORT_CONFIRM
                } else {
                    Buttons::MISSING_MENU
                },
            ),
            _ => None,
        };
        let Some(buttons) = buttons else {
            return false;
        };
        match crate::app::frontend::status_screen::handle_event(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.input,
            &mut state.startup,
            buttons,
            event,
        ) {
            CardEvent::Passed => false,
            CardEvent::Taken => true,
            CardEvent::Pressed(actions) => {
                for action in actions {
                    Self::commit_status_card_action(action, state, event_loop);
                }
                state.platform.window.request_redraw();
                true
            }
        }
    }

    fn commit_status_card_action(
        action: crate::app::frontend::status_screen::Action,
        state: &mut AppState,
        event_loop: &winit::event_loop::ActiveEventLoop,
    ) {
        use crate::app::frontend::status_screen::Action;
        use crate::ui::pause_menu::{InGameMenuState, ModalOutcome};
        use crate::util::folder_picker::Pick;
        match action {
            Action::Quit => event_loop.exit(),
            Action::BackToMenu => Self::leave_mission_result_screen(state),
            Action::WatchReplay => Self::watch_replay(state, ShellSlideKind::Score),
            Action::Resume => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::enter_in_game_menu_state(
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
                    InGameMenuState::Closed,
                )
            }
            Action::Abort => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::enter_in_game_menu_state(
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
                    InGameMenuState::AbortConfirm,
                )
            }
            Action::Leave => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::apply_in_game_modal_outcome(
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
                    &state.strings,
                    &mut state.audio,
                    &state.persistence,
                    &mut state.settings,
                    ModalOutcome::LeaveMatch { destruct: false },
                )
            }
            Action::ImportAssets => {
                state.startup.asset_import_mut().open();
                state.platform.window.request_redraw();
            }
            Action::Choose(pick) => {
                if !crate::ui::asset_import::choose(pick) {
                    let reason = match pick {
                        Pick::Folder => "VERA:NoFolderPicker",
                        Pick::Zip => "VERA:NoZipPicker",
                    };
                    state
                        .startup
                        .asset_import_mut()
                        .fail(crate::i18n::tr(reason));
                }
                state.platform.window.request_redraw();
            }
            Action::CancelImport => {
                state.startup.asset_import_mut().press_right();
                if crate::util::folder_picker::cancel_import() {
                    state.startup.asset_import_mut().cancel_copy();
                }
                state.platform.window.request_redraw();
            }
            Action::OpenGameFolder => {
                if let Some(folder) = state.startup.files().copy_game_to() {
                    let folder = folder.to_path_buf();
                    if let Err(error) = std::fs::create_dir_all(&folder) {
                        log::warn!(
                            target: "vera20k::app::frontend::status_screen",
                            "Cannot create {}: {error}",
                            folder.display()
                        );
                    }
                    if !crate::app::web_link::open_folder(&folder) {
                        state.startup.set_unopened_folder(folder);
                    }
                }
                state.platform.window.request_redraw();
            }
            Action::TryAgain => {
                state
                    .exit
                    .ask_restart(crate::app::restart::Restart::GameFolder);
                event_loop.exit();
            }
        }
    }

    pub(super) fn poll_language_files(
        platform: &PlatformState,
        config: &crate::app::config::Config,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        strings: &mut Strings,
    ) -> Option<Instant> {
        if !crate::i18n::string_keys_enabled() {
            return None;
        }
        let settings_dir = config
            .game_config()
            .map(|config| config.paths.settings_dir().to_path_buf());
        if strings.poll_language_files(settings_dir.as_deref()) {
            refresh_string_key_labels(
                frontend,
                maps,
                match_state,
                rules_source,
                shell_rules,
                strings,
            );
            platform.window.request_redraw();
        }
        Some(Instant::now() + Duration::from_secs(1))
    }

    pub(crate) fn run_launcher_options_events(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        strings: &mut Strings,
        audio: &mut AppAudioRuntime,
        settings: &mut RetailOptionsProfile,
        cues: Vec<PageCue>,
        events: Vec<crate::ui::main_menu_dialogs::options::LauncherOptionsEvent>,
    ) -> bool {
        use crate::ui::main_menu_dialogs::options::{LauncherCheckboxId, LauncherOptionsEvent};
        let mut sounds = UiSounds::default();
        sounds.extend(cues.into_iter().map(UiSound::from));
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets.audio_catalog(),
            &mut audio.sfx_player,
            sounds,
        );
        let language = events.iter().any(|event| {
            matches!(
                event,
                LauncherOptionsEvent::LanguageSelected(_)
                    | LauncherOptionsEvent::Toggled(LauncherCheckboxId::ShowStringKeys, _)
            )
        });
        for event in events {
            crate::app::persistence::launcher_apply::dispatch_launcher_preview_event(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                maps,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
                event,
            );
        }
        language
    }

    #[cfg(target_os = "android")]
    pub(crate) fn back_from_launcher_options(state: &mut AppState) {
        use crate::ui::main_menu_dialogs::options::Category;
        let Some(mut dialog) = state.frontend.main_menu.take_options_dialog() else {
            return;
        };
        if dialog.shell_close_list() {
            Self::dispatch_launcher_options_output(state, dialog);
            return;
        }
        if dialog.category() != Category::LauncherMain {
            let plan = dialog.menu_plan();
            let has_mods = dialog.has_installed_mods();
            Self::dispatch_launcher_options_output(state, dialog);
            Self::leave_shell_dialog(state, ShellSlideKind::Options, move |state| {
                let layout = crate::app::frontend::shell_layout::launcher_options_layout(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.settings,
                    Category::LauncherMain,
                    plan,
                    has_mods,
                );
                {
                    let Some(dialog) = state.frontend.main_menu.options_dialog_mut() else {
                        return;
                    };
                    dialog.select_category(Category::LauncherMain);
                    dialog.shell_mouse_move(-1, -1, &layout);
                }
                crate::app::frontend::shell_chrome::invalidate_main_menu_dialog_instance(
                    &mut state.frontend.chrome,
                    &mut state.dialogs,
                );
                state.frontend.chrome.status_line_mut().reset();
            });
            return;
        }
        dialog.request_result(LauncherParentResult::Back);
        Self::dispatch_launcher_options_output(state, dialog);
    }

    pub(crate) fn dispatch_launcher_options_output(
        state: &mut AppState,
        mut dialog: crate::ui::main_menu_dialogs::OptionsDialogState,
    ) {
        let output = dialog.drain_output();
        let profile_id = output.events.iter().find_map(|event| match event {
            crate::ui::main_menu_dialogs::options::LauncherOptionsEvent::ProfileSelected(id) => {
                Some(id.clone())
            }
            _ => None,
        });
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        if Self::run_launcher_options_events(
            &mut state.platform,
            &state.config,
            &mut state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.maps,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &mut state.process_assets,
            &mut state.strings,
            &mut state.audio,
            &mut state.settings,
            output.cues,
            output.events,
        ) {
            dialog.set_labels(super::shell_main_menu::launcher_options_labels(
                state.frontend.chrome.shell_route(),
                &state.strings,
            ));
            dialog.set_languages(crate::i18n::choices(), crate::i18n::selected_language());
            dialog.set_profile_choices(crate::app::persistence::play_profiles::profile_choices(
                state.config.game_config().map(|cfg| cfg.paths.settings_dir()),
                state.config.active_mod_profile(),
                &state.settings,
            ));
        }
        if let Some(id) = profile_id {
            crate::app::persistence::launcher_apply::switch_play_profile(
                &mut state.platform,
                &state.config,
                &mut state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &mut state.shell_layout,
                &mut state.match_state,
                &mut state.process_assets,
                &state.strings,
                &mut state.audio,
                &mut state.settings,
                dialog.pack(),
                &id,
            );
            return;
        }
        match output.result {
            Some(
                result @ (LauncherParentResult::Back
                | LauncherParentResult::Keyboard
                | LauncherParentResult::Mods
                | LauncherParentResult::Profiles),
            ) => {
                state.frontend.main_menu.set_options_dialog(Some(dialog));
                Self::leave_shell_dialog(state, ShellSlideKind::Options, move |state| {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    App::commit_launcher_options_result(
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
                        result,
                    )
                });
            }
            Some(result) => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                crate::app::persistence::launcher_apply::dispatch_launcher_parent_result(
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
                    dialog,
                    result,
                    None,
                );
            }
            None => {
                state.frontend.main_menu.set_options_dialog(Some(dialog));
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                if output.check_for_updates {
                    Self::leave_shell_dialog(state, ShellSlideKind::Options, |state| {
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
                        Self::commit_launcher_options_result(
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
                            LauncherParentResult::Back,
                        );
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
                    });
                }
            }
        }
    }

    pub(super) fn commit_launcher_options_result(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        settings: &mut RetailOptionsProfile,
        result: LauncherParentResult,
    ) {
        frontend.main_menu.set_options_reopen_at(match result {
            LauncherParentResult::Keyboard
            | LauncherParentResult::Mods
            | LauncherParentResult::Profiles => frontend
                .main_menu
                .options_dialog()
                .map(|dialog| dialog.category()),
            _ => None,
        });
        let Some(dialog) = frontend.main_menu.take_options_dialog() else {
            return;
        };
        crate::app::persistence::launcher_apply::dispatch_launcher_parent_result(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            dialog,
            result,
            None,
        );
    }

    pub(crate) fn commit_in_game_options_page(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        settings: &mut RetailOptionsProfile,
        dialog: crate::ui::main_menu_dialogs::OptionsDialogState,
        opened: crate::ui::main_menu_dialogs::options::LauncherOptionsPacked,
    ) {
        crate::app::persistence::launcher_apply::dispatch_launcher_parent_result(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            dialog,
            LauncherParentResult::Back,
            Some(opened),
        );
    }

    pub(crate) fn handle_launcher_options_mouse(state: &mut AppState, down: Option<bool>) {
        if down.is_none() {
            state.frontend.chrome.status_line_mut().repaint();
        }
        let Some(mut dialog) = state.frontend.main_menu.take_options_dialog() else {
            return;
        };
        let (x, y) = (
            state.match_state.input.cursor_x() as i32,
            state.match_state.input.cursor_y() as i32,
        );
        let layout = shell_layout::launcher_options_layout(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.settings,
            dialog.category(),
            dialog.menu_plan(),
            dialog.has_installed_mods(),
        );
        match down {
            Some(true) => dialog.shell_mouse_down(x, y, &layout),
            Some(false) => dialog.shell_mouse_up(x, y, &layout),
            None => dialog.shell_mouse_move(x, y, &layout),
        }
        let next = dialog.category();
        if next != layout.category
            && crate::ui::main_menu_dialogs::options::shell::launcher_slide_column(next).is_some()
        {
            dialog.select_category(layout.category);
            Self::dispatch_launcher_options_output(state, dialog);
            Self::leave_shell_dialog(state, ShellSlideKind::Options, move |state| {
                if let Some(dialog) = state.frontend.main_menu.options_dialog_mut() {
                    dialog.select_category(next);
                    crate::app::frontend::shell_chrome::invalidate_main_menu_dialog_instance(
                        &mut state.frontend.chrome,
                        &mut state.dialogs,
                    );
                }
            });
            return;
        }
        Self::dispatch_launcher_options_output(state, dialog);
    }

    pub(crate) fn close_launcher_options_terminal(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        persistence: &PersistenceState,
        settings: &mut RetailOptionsProfile,
    ) {
        let Some(dialog) = frontend.main_menu.take_options_dialog() else {
            return;
        };
        crate::app::persistence::launcher_apply::dispatch_launcher_parent_result(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            persistence,
            settings,
            dialog,
            LauncherParentResult::Terminal,
            None,
        );
    }

    pub(super) fn handle_family_page_mouse(
        state: &mut AppState,
        page: FamilyPage,
        down: Option<bool>,
    ) {
        let mut sounds = UiSounds::default();
        let pressed = super::shell_main_menu::family_page_pointer(
            &state.renderer.gpu,
            &mut state.frontend.chrome,
            &state.frontend.main_menu,
            &state.frontend.campaign_shell,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
            page,
            state.settings.wide_main_menu(),
            down,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        let Some(id) = pressed else {
            return;
        };
        match page {
            FamilyPage::MainMenu => {
                use crate::ui::main_menu_shell::{
                    MainMenuControlId, MainMenuShellAction as Action,
                };
                if let Some(action) = MainMenuControlId::from_resource_id(id)
                    .map(crate::ui::main_menu_shell::action_for_control)
                    && !matches!(action, Action::None)
                {
                    Self::leave_shell_dialog(state, ShellSlideKind::MainMenu, move |state| {
                        App::handle_main_menu_shell_action(state, action)
                    })
                }
            }
            FamilyPage::SinglePlayer => {
                if let Some(action) =
                    crate::ui::single_player_shell::SinglePlayerControlId::from_resource_id(id)
                        .map(crate::ui::single_player_shell::action_for_control)
                {
                    Self::leave_shell_dialog(state, ShellSlideKind::SinglePlayer, move |state| {
                        App::handle_single_player_shell_action(state, action)
                    });
                }
            }
            FamilyPage::MoviesAndCredits => {
                if let Some(action) = crate::ui::movies_credits_shell::action_for_control(id) {
                    Self::leave_shell_dialog(
                        state,
                        ShellSlideKind::MoviesAndCredits,
                        move |state| {
                            if let Some(effect) =
                                super::shell_movies_credits::handle_movies_credits_action(
                                    &state.renderer.gpu,
                                    &mut state.frontend.chrome,
                                    &mut state.frontend.main_menu,
                                    &mut state.movies,
                                    &mut state.dialogs,
                                    &state.settings,
                                    action,
                                )
                            {
                                match effect {
                                    MoviesCreditsEffect::SneakPeeks => {
                                        Self::start_fullscreen_movie(
                                            state,
                                            SNEAK_PEEK_MOVIE,
                                            MovieReturn::MoviesAndCredits,
                                        )
                                    }
                                    MoviesCreditsEffect::ViewCredits => {
                                        Self::start_credits_roll(
                                            state,
                                            CreditsReturn::MoviesAndCredits,
                                        )
                                    }
                                }
                            }
                        },
                    );
                }
            }
            FamilyPage::Campaign => {}
        }
    }

    pub(super) fn handle_main_menu_shell_mouse(state: &mut AppState, down: Option<bool>) {
        Self::handle_family_page_mouse(state, FamilyPage::MainMenu, down);
    }

    pub(super) fn handle_shell_message_box_mouse(state: &mut AppState, down: bool) {
        let Some(shell_box) = state
            .frontend
            .main_menu
            .shell_message_box()
            .map(|b| b.shell_box.clone())
        else {
            return;
        };
        if state.dialogs.top_id() != Some(shell_box.dialog) {
            return;
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        crate::app::updater::notes::sync(
            &state.renderer.gpu,
            &state.frontend.main_menu,
            &mut state.dialogs,
        );
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        if Self::shell_menu_pointer(
            &mut state.platform,
            &state.config,
            &mut state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.maps,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &mut state.process_assets,
            &mut state.strings,
            &mut state.audio,
            &mut state.settings,
            Some(down),
        ) && down
        {
            return;
        }
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        super::shell_mod_import::sync(
            &state.renderer,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
        );
        let parts = shell_layout::shell_box_parts(&state.renderer.gpu, &shell_box);
        let mut sounds = UiSounds::default();
        let id = super::shell_main_menu::shell_box_pointer(
            &state.frontend.main_menu,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
            &shell_box,
            &parts,
            Some(down),
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        if let Some(id) = id
            && super::shell_mod_import::is_preview_button(id)
        {
            super::shell_mod_import::activate_mod_import_button(
                &mut state.platform,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.settings,
                id,
            );
            return;
        }
        if let Some(answer) = id.and_then(|id| shell_box.answer(id)) {
            Self::resolve_shell_message_box(state, answer);
            return;
        }
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        super::shell_mod_import::follow_list(
            &state.renderer.gpu,
            &mut state.frontend.main_menu,
            &state.dialogs,
        );
    }

    pub(super) fn resolve_shell_message_box(state: &mut AppState, answer: usize) {
        let Some(message_box) = state.frontend.main_menu.take_shell_message_box() else {
            return;
        };
        super::shell_main_menu::close_shell_message_box_from_controller(
            &mut state.frontend.main_menu,
            &mut state.dialogs,
        );
        let yes = answer == 0;
        match message_box.purpose {
            Purpose::ShellMenu(_) => Self::answer_shell_menu(state, answer),
            Purpose::ExitGame if yes => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::confirm_quit(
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
            Purpose::SwitchEdition { ra2 } if yes => Self::confirm_edition_switch(state, ra2),
            Purpose::ExitGame | Purpose::SwitchEdition { .. } | Purpose::Notice => {
                state.platform.window.request_redraw();
            }
            Purpose::CampaignReplay(retry) => Self::answer_campaign_replay(state, retry, answer),
            Purpose::CampaignVictory(victory) => Self::advance_campaign_victory(state, *victory),
            Purpose::AuthoredCampaignResult(choice) => {
                crate::app::online_driver::stage_result_answer(state, choice, answer)
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateOffer(_) => crate::app::updater::answer_offer(
                &state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.frontend.updater,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &mut state.settings,
                answer,
            ),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateProgress => crate::app::updater::cancel_download(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &state.frontend.updater,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
            ),
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            Purpose::UpdateCheck => crate::app::updater::cancel_check(&mut state.frontend.updater),
            Purpose::ModRestart(folder) => {
                if super::shell_mods::answer_mod_restart(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &mut state.exit,
                    folder,
                    yes,
                ) {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    Self::confirm_quit(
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
                    );
                }
            }
            Purpose::ModFiles(which) => super::shell_mods::answer_mod_files(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.frontend.mods,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                which,
                yes,
            ),
            #[cfg(target_os = "android")]
            Purpose::ModNotice => state.platform.window.request_redraw(),
            #[cfg(target_os = "android")]
            Purpose::ModDelete(folder) => {
                let on_mods_page = crate::app::input::precedence::route_page(
                    &state.frontend,
                    &state.saved_games,
                    &state.movies,
                ) == ScreenPage::Mods;
                super::shell_mods::answer_mod_delete(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    on_mods_page,
                    &folder,
                    yes,
                );
            }
            Purpose::ModMade(dir) => super::shell_mods::answer_mod_made(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                &dir,
                yes,
            ),
            #[cfg(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ))]
            Purpose::ModImport(dialog) => super::shell_mod_import::answer_mod_import(
                &mut state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                *dialog,
                answer,
            ),
            #[cfg(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ))]
            Purpose::ModAddChoice(folder) => match answer {
                0 => super::shell_mod_import::open_add_mod(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.settings,
                ),
                2 => super::shell_mod_import::open_append_import(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.settings,
                    folder,
                ),
                _ => {}
            },
            #[cfg(target_os = "android")]
            Purpose::ModExportChoice(folder) => match answer {
                0 | 2 => super::shell_mods::answer_mod_export(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &folder,
                    answer == 0,
                ),
                _ => {}
            },
        }
    }

    pub(super) fn confirm_quit(
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        settings: &RetailOptionsProfile,
    ) {
        super::shell_main_menu::close_shell_message_box_from_controller(
            &mut frontend.main_menu,
            dialogs,
        );
        Self::persist_settings_on_quit(config, settings);
        Self::start_quit_cascade(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
    }

    pub(super) fn prepare_shell_terminal_exit(state: &mut AppState) {
        if crate::app::input::keyboard::commit_close(
            &state.platform.window,
            &state.config,
            state.frontend.main_menu.keyboard_dialog_slot_mut(),
            &mut state.match_state.input,
            &mut state.match_state.ui_modules,
            &state.process_assets,
            crate::app::input::keyboard::KeyboardExit::PumpTerminated,
        ) == Some(crate::ui::shell::keyboard::KeyboardParent::Launcher)
        {
            super::shell_main_menu::open_launcher_options_dialog(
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
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        Self::close_launcher_options_terminal(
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
        );
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        if let Some((dialog, opened)) = crate::app::input::pause_menu::on_match_end(
            &mut state.match_state.sim_runtime,
            &state.match_state.match_diagnostics,
            &mut state.match_state.live_network,
            &mut state.match_state.match_presentation,
            &mut state.match_state.menus,
            &mut state.settings,
        ) {
            Self::commit_in_game_options_page(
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
                dialog,
                opened,
            );
        }
        if crate::app::input::precedence::route_page(
            &state.frontend,
            &state.saved_games,
            &state.movies,
        ) == crate::app::input::precedence::ScreenPage::Skirmish
        {
            state.frontend.multiplayer_shell_runtime.pack_durable_state(
                &state.frontend.skirmish_shell_state,
                state.maps.catalog().shell_maps(),
                state.maps.modes(),
            );
            super::shell_skirmish::teardown_skirmish_shell(
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
            );
            state.frontend.multiplayer_shell_runtime.persist_snapshot();
        }
    }

    pub(super) fn leave_shell_dialog(
        state: &mut AppState,
        kind: ShellSlideKind,
        then: impl FnOnce(&mut AppState) + 'static,
    ) {
        Self::begin_leaving_shell_dialog(state, kind, false, Box::new(then));
    }

    pub(super) fn leave_network_setup_dialog(
        state: &mut AppState,
        dialog: crate::ui::multiplayer_setup::SetupDialog,
    ) {
        Self::leave_shell_dialog(
            state,
            ShellSlideKind::NetworkSetup(dialog),
            crate::app::online_driver::setup::commit_back,
        );
    }

    pub(super) fn show_network_room_notice(state: &mut AppState, key: &'static str) {
        let route = state.frontend.chrome.shell_route();
        let session_mode = state.match_state.session_mode();
        super::shell_network_setup::room_notice(
            &state.renderer,
            route,
            &mut state.frontend.multiplayer_setup,
            &mut state.frontend.wol,
            &mut state.dialogs,
            &state.shell_layout,
            &state.match_state.session,
            session_mode,
            &crate::i18n::tr(key),
        );
        state.platform.window.request_redraw();
    }

    pub(crate) fn return_to_replays(state: &mut AppState) {
        state.frontend.replays.end_watch();
        super::loading::pump::clear_loading_state(
            &mut state.renderer,
            &mut state.loading,
            &mut state.process_assets,
        );
        Self::return_to_main_menu(state);
        state.match_state.match_diagnostics.end_playback();
        if let Some(runtime) = state
            .match_state
            .sim_runtime
            .write_sim(super::match_runtime::sim_host::SimWrite::Presentation)
        {
            runtime.simulation.set_replay_observer(false);
        }
        state.match_state.control.set_sandbox_full_visibility(false);
        state
            .match_state
            .session
            .begin_offline(SessionMode::Campaign, None);
        state.process_assets.use_own_personal_rules();
        state.shell_art.release_in_game_pictures();
        super::shell_movies_credits::open_replays(
            &state.renderer,
            &state.shell_layout,
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.frontend.replays,
            &mut state.dialogs,
        );
    }

    pub(crate) fn close_replays(state: &mut AppState) {
        Self::leave_shell_dialog(state, ShellSlideKind::Replays, |state| {
            super::shell_movies_credits::commit_replays_back(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &mut state.frontend.replays,
                &state.saved_games,
            );
            if state.frontend.chrome.shell_route() == ShellRoute::LoadSavedGame {
                Self::screen_pointer(state, ScreenPage::LoadSavedGame, None);
            }
        });
    }

    pub(crate) fn watch_replay(state: &mut AppState, from: ShellSlideKind) {
        let path = match from {
            ShellSlideKind::Replays => crate::ui::movies_credits_shell::family_list_selected(
                &state.dialogs,
                crate::ui::replays_shell::DIALOG,
            )
            .and_then(|row| state.frontend.replays.entries().get(row))
            .map(|entry| entry.path.as_path()),
            ShellSlideKind::Score => state.frontend.replays.result(),
            _ => None,
        };
        let Some(path) = path else {
            return;
        };

        let launch = match crate::app::loading::pump::ReplayLaunch::load(path, from) {
            Ok(launch) => launch,
            Err(error) => {
                return super::shell_movies_credits::replay_error(
                    &state.platform,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &error,
                );
            }
        };
        Self::begin_leaving_shell_dialog(
            state,
            from,
            false,
            Box::new(move |state| {
                let crate::app::loading::pump::ReplayLaunch {
                    from,
                    replay,
                    sha256,
                    loading,
                } = launch;

                if from == ShellSlideKind::Score {
                    Self::close_finished_scenario(state);
                    let session_mode = state.match_state.session_mode();
                    if super::shell_network_setup::leave_match_for_replay(
                        &mut state.shell_art,
                        state.frontend.wol.as_ref(),
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.frontend.multiplayer_setup,
                        &mut state.frontend.network_setup_protocol,
                        &mut state.frontend.skirmish_shell_state,
                        &state.shell_layout,
                        &state.maps,
                        &mut state.match_state.lan_service,
                        state.match_state.live_network.as_mut(),
                        &mut state.match_state.session,
                        session_mode,
                    ) {
                        state.match_state.session.take_network_room_return();
                        super::shell_wol::match_returned(
                            state.frontend.wol.as_mut(),
                            &state.external_launch,
                            &state.match_state.session,
                        );
                        App::return_from_wol(state);
                    }
                }
                super::shell_movies_credits::destroy_current_shell_dialog(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                );
                state.frontend.chrome.set_shell_route(ShellRoute::Replays);
                state.frontend.replays.begin_watch();
                state
                    .match_state
                    .match_diagnostics
                    .begin_playback(replay, None, sha256);
                super::loading::pump::begin_loading(state, loading);
            }),
        );
    }

    pub(super) fn leave_shell_dialog_for_network_start(
        state: &mut AppState,
        dialog: crate::ui::multiplayer_setup::SetupDialog,
        agreed_seed: u32,
    ) {
        Self::begin_leaving_shell_dialog(
            state,
            ShellSlideKind::NetworkSetup(dialog),
            true,
            Box::new(move |state| crate::app::online_driver::setup::commit_start(state, agreed_seed)),
        );
    }

    fn begin_leaving_shell_dialog(
        state: &mut AppState,
        kind: ShellSlideKind,
        network_start: bool,
        then: ShellExitThen,
    ) {
        use crate::app::frontend::shell_transition::{ShellExitStart, begin_shell_exit};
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
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    UiSound::GuiMoveOut.into(),
                );
            }
            ShellExitStart::Immediate(then) => then(state),
            ShellExitStart::AlreadyLeaving => {}
        }
    }

    pub(super) fn drive_shell_exit(state: &mut AppState) {
        let hidden_online_start =
            Self::online_start_runs_while_hidden(&state.platform, &state.match_state);
        let (shell_exit, ctx) = state.frontend.split_shell_exit();
        if let Some(then) = crate::app::frontend::shell_transition::advance_shell_exit(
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
            then(state);
        }
    }

    pub(super) fn handle_single_player_shell_action(
        state: &mut AppState,
        action: crate::ui::single_player_shell::SinglePlayerShellAction,
    ) {
        use crate::ui::single_player_shell::SinglePlayerShellAction as Action;
        match action {
            Action::None => {}
            Action::Skirmish => super::shell_main_menu::enter_native_skirmish_from_single_player(
                &state.platform.window,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.dialogs,
                &state.maps,
                &mut state.match_state.session,
                &mut state.match_state.sim_runtime,
                &mut state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                &state.settings,
                &state.random,
            ),
            Action::MainMenu => super::shell_main_menu::close_single_player_shell(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
            ),
            Action::LoadSavedGame
                if state
                    .frontend
                    .main_menu
                    .single_player_shell_state()
                    .load_saved_game_enabled =>
            {
                let sounds = super::shell_load_saved_game::open_load_saved_game_page(
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state.input,
                    state.match_state.session_mode(),
                    &state.match_state.campaign_names,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    &state.persistence.repository,
                    &mut state.saved_games,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
            Action::LoadSavedGame => {}
            Action::NewCampaign => super::shell_campaign::open_campaign_page(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.campaign_shell,
                &mut state.dialogs,
                &state.shell_rules,
                &state.settings,
                &mut state.process_assets,
            ),
        }
    }

    pub(super) fn handle_main_menu_shell_action(
        state: &mut AppState,
        action: crate::ui::main_menu_shell::MainMenuShellAction,
    ) {
        use crate::ui::main_menu_shell::MainMenuShellAction as Action;
        match action {
            Action::None => {}
            Action::ExitGame => super::shell_main_menu::open_exit_confirm(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
            ),
            Action::SwitchEdition => {
                let ra2 = !crate::util::ra2_launch::enabled();
                super::shell_main_menu::open_terminal_confirm(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    Purpose::SwitchEdition { ra2 },
                );
            }
            Action::SinglePlayer => super::shell_main_menu::open_single_player_shell(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.persistence.repository,
            ),
            Action::Options => super::shell_main_menu::open_launcher_options_dialog(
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
            ),
            Action::MoviesAndCredits => super::shell_movies_credits::open_movies_credits_page(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
            ),
            Action::Network | Action::WwOnline if state.process_assets.uses_client_catalog() => {
                super::shell_main_menu::open_shell_notice(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    "This mod's client catalog is available in Skirmish. Choose No mod under Options, Mods to play online or on a network.".into(),
                );
            }
            Action::Network | Action::WwOnline => {
                state.process_assets.read_mod_files_ahead();
                match action {
                    Action::Network => {
                        crate::app::online_driver::lan::open_lan_lobby(state);
                    }
                    _ => {
                        let capture_provider = state.frontend.wol_test.capture_provider();
                        Self::open_wol_welcome_page(state, capture_provider);
                    }
                }
            }
        }
    }

    fn confirm_edition_switch(state: &mut AppState, ra2: bool) {
        let settings_dir = state
            .config
            .game_config()
            .map(|config| config.paths.settings_dir());
        if let Err(error) = state.settings.save_edition(ra2, settings_dir) {
            log::warn!(
                target: "vera20k::app::shell_main_menu",
                "Could not save the selected game edition: {error}"
            );
            super::shell_main_menu::open_shell_notice(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                crate::i18n::tr("VERA:SwitchEditionNotSaved"),
            );
            return;
        }

        state
            .exit
            .ask_restart(crate::app::restart::Restart::Edition);
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        Self::start_quit_cascade(
            &state.platform,
            &state.renderer,
            &state.diag,
            &mut state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.settings,
        );
    }

    pub(super) fn route_shell_message_box_key(state: &mut AppState, key: vera20k_gui::Key) {
        let Some(shell_box) = state
            .frontend
            .main_menu
            .shell_message_box()
            .map(|b| b.shell_box.clone())
        else {
            return;
        };
        super::shell_main_menu::raise_shell_message_box(
            &state.frontend.main_menu,
            &mut state.dialogs,
        );
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        if key == vera20k_gui::Key::Enter
            && let Some(activate) =
                super::shell_mod_import::enter(state.frontend.main_menu.shell_message_box())
        {
            if activate {
                Self::resolve_shell_message_box(state, 0);
            }
            return;
        }
        let parts = shell_layout::shell_box_parts(&state.renderer.gpu, &shell_box);
        let event = vera20k_gui::InputEvent::Key(key);
        let mut sounds = UiSounds::default();
        let pressed = super::shell_main_menu::shell_box_input(
            &state.frontend.main_menu,
            &mut state.dialogs,
            &mut sounds,
            &shell_box,
            &parts,
            event,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(answer) = pressed.and_then(|id| shell_box.answer(id)) {
            Self::resolve_shell_message_box(state, answer);
        }
    }

    // --- Campaign selection driver ---

    pub(super) fn handle_campaign_mouse_up(state: &mut AppState) {
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        match super::shell_campaign::handle_campaign_mouse_up(
            &state.renderer.gpu,
            &mut state.frontend.chrome,
            &mut state.frontend.campaign_shell,
            &mut state.dialogs,
            &state.shell_layout,
            &state.match_state.input,
            rules,
            &state.process_assets,
            &mut state.audio.sfx_player,
        ) {
            Some(CampaignAction::Back) => {
                Self::leave_shell_dialog(state, ShellSlideKind::Campaign, |state| {
                    super::shell_campaign::commit_campaign_back(
                        &mut state.frontend.chrome,
                        &mut state.frontend.main_menu,
                        &mut state.frontend.campaign_shell,
                        &mut state.dialogs,
                        &state.persistence.repository,
                    )
                });
            }
            Some(CampaignAction::Select(selection)) => Self::select_campaign(state, selection),
            None => {}
        }
    }

    pub(super) fn campaign_catalog_key(state: &mut AppState, key: vera20k_gui::Key) {
        if let Some(selection) = super::shell_campaign::campaign_catalog_key(
            &state.renderer.gpu,
            &state.shell_layout,
            &mut state.frontend.campaign_shell,
            &mut state.dialogs,
            &state.process_assets,
            key,
        ) {
            Self::select_campaign(state, selection);
        }
    }

    fn select_campaign(state: &mut AppState, selection: CampaignSelection) {
        if super::shell_campaign::prepare_campaign_selection(
            &mut state.frontend.campaign_shell,
            &mut state.persistence,
            &mut state.settings,
            &state.process_assets,
            &mut state.audio.sfx_player,
            selection,
        ) {
            Self::leave_shell_dialog(state, ShellSlideKind::Campaign, move |state| {
                App::commit_campaign_start(state, selection)
            });
        }
    }

    fn commit_campaign_start(state: &mut AppState, selection: CampaignSelection) {
        let Some(startup) = super::shell_campaign::prepare_campaign_startup(
            &state.frontend.campaign_shell,
            &state.process_assets,
            &state.settings,
            selection,
        ) else {
            log::warn!(
                target: "vera20k::app::shell_campaign",
                "The selected campaign is unavailable"
            );
            super::shell_campaign::commit_campaign_back(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.frontend.campaign_shell,
                &mut state.dialogs,
                &state.persistence.repository,
            );
            return;
        };
        state.frontend.campaign_shell.set_state(None);
        state.frontend.campaign_shell.set_art(None);
        super::shell_movies_credits::destroy_current_shell_dialog(
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
        );
        state.frontend.chrome.set_shell_route(ShellRoute::MainMenu);
        state.frontend.chrome.set_first_paint_slide(None);
        let request = crate::app::loading::pump::LoadingRequest::campaign(startup);
        Self::start_campaign_scenario(state, request);
    }

    pub(super) fn start_campaign_scenario(
        state: &mut AppState,
        request: crate::app::loading::pump::LoadingRequest,
    ) {
        let movie = (|| -> anyhow::Result<Option<String>> {
            let (Some(assets), Some(rules), Some(config)) = (
                state.process_assets.manager(),
                state.process_assets.native_rules(),
                state.config.game_config(),
            ) else {
                return Ok(None);
            };
            let loaded = crate::map::source::load_map_by_name_or_path_with_assets(
                &config.paths.ra2_dir,
                request.selected_map_file(),
                assets,
            )?;
            let Some(basic) = loaded.map.ini.section("Basic") else {
                return Ok(None);
            };
            let movies = rules.movies();
            let intro = basic.read_movie("Intro", -1, movies);
            let selected = if intro == -1 {
                basic.read_movie("Brief", -1, movies)
            } else {
                intro
            };
            Ok(movies.name(selected).map(str::to_owned))
        })()
        .unwrap_or_else(|error| {
            log::warn!(
                target: "vera20k::app::shell_campaign",
                "Campaign Intro/Brief lookup failed: {error:#}"
            );
            None
        });
        state.match_state.input.set_zoom_immediate(1.0);
        if let Some(movie) = movie {
            state.audio.stop_theme();
            Self::start_fullscreen_movie(state, &movie, MovieReturn::CampaignStart(Box::new(request)));
        } else {
            crate::app::loading::pump::begin_loading(state, request);
        }
    }

    // --- Fullscreen movie, movie list, credits roll, and replays driver ---

    pub(super) fn handle_movie_list_mouse(state: &mut AppState, down: Option<bool>) {
        let mut sounds = UiSounds::default();
        let action = super::shell_movies_credits::handle_movie_list_mouse(
            &state.renderer.gpu,
            &mut state.frontend.chrome,
            &mut state.movies,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
            state.settings.wide_main_menu(),
            down,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        match action {
            Some(MovieListAction::PlaySelected) => {
                Self::leave_shell_dialog(state, ShellSlideKind::MovieList, |state| {
                    if let Some(file) = super::shell_movies_credits::play_selected_movie(
                        &state.dialogs,
                        &mut state.movies,
                    ) {
                        Self::start_fullscreen_movie(state, file, MovieReturn::MovieList);
                    }
                });
            }
            Some(MovieListAction::BackToMoviesAndCredits) => {
                Self::leave_shell_dialog(state, ShellSlideKind::MovieList, |state| {
                    super::shell_movies_credits::open_movies_credits_page(
                        &mut state.frontend.chrome,
                        &mut state.frontend.main_menu,
                        &mut state.movies,
                        &mut state.dialogs,
                    )
                });
            }
            None => {}
        }
    }

    pub(super) fn start_fullscreen_movie(state: &mut AppState, name: &str, return_to: MovieReturn) {
        let running_scenario = matches!(&return_to, MovieReturn::RunningScenario);
        super::shell_movies_credits::destroy_current_shell_dialog(
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
        );
        state.movies.close_list();
        let stem = movie_stem(name);
        state
            .settings
            .note_movie_played(MovieCatalog::for_launch(), stem);
        if running_scenario && state.renderer.gpu.device_lost().is_some() {
            return;
        }
        if running_scenario
            && state
                .match_state
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| !runtime.simulation.session().uses_campaign_world())
        {
            return;
        }
        let file_name = format!("{stem}.BIK");
        let resolved = state
            .process_assets
            .manager()
            .and_then(|assets| crate::assets::movie_media::open_movie(assets, &file_name));
        let Some(media) = resolved else {
            log::info!(
                target: "vera20k::app::shell_movies_credits",
                "Play_Movie: {file_name} is not installed"
            );
            Self::return_from_fullscreen_movie(state, return_to);
            return;
        };
        let surface = match media.and_then(|(media, source)| {
            crate::render::bink_movie::BinkMovieSurface::from_media(
                &state.renderer.gpu,
                &state.renderer.batch_renderer,
                media,
                source,
                false,
                wgpu::FilterMode::Linear,
            )
        }) {
            Ok(surface) => surface,
            Err(err) => {
                log::warn!(
                    target: "vera20k::app::shell_movies_credits",
                    "Bink Error: {file_name}: {err:#}"
                );
                Self::return_from_fullscreen_movie(state, return_to);
                return;
            }
        };
        let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        state.audio.set_movie_audio_held(true, wall_ms);
        state.audio.set_movie_sounds_suspended(true, wall_ms);
        let voice_volume = (state.settings.voice_volume()).clamp(0.0, 1.0);
        let subtitles =
            crate::app::movie_subtitles::cues_for_movie(state.process_assets.manager(), stem)
                .and_then(|cues| {
                    crate::app::movie_subtitles::SubtitleTrack::new(
                        cues,
                        surface.fps_num(),
                        surface.fps_den(),
                    )
                });
        let activity = return_to.activity(&state.platform, state.match_state.session_mode());
        let movie = FullscreenMovie::new(
            surface,
            state.audio.movie_mixer(),
            voice_volume,
            subtitles,
            return_to,
            activity,
            state.settings.movie_subtitle_outline(),
        );
        state.movie_player.play(movie);
        if running_scenario {
            state
                .frontend
                .chrome
                .set_screen(GameScreen::MainMenu);
        }
    }

    pub(super) fn finish_fullscreen_movie(state: &mut AppState) {
        if let Some(return_to) = super::shell_movies_credits::finish_fullscreen_movie(
            &mut state.movie_player,
            &mut state.audio,
        ) {
            Self::return_from_fullscreen_movie(state, return_to);
        }
    }

    pub(super) fn advance_fullscreen_movie(state: &mut AppState) -> bool {
        if let Some(return_to) = super::shell_movies_credits::advance_fullscreen_movie(
            &state.renderer.gpu,
            &mut state.movie_player,
            &mut state.audio,
            &state.settings,
        ) {
            Self::return_from_fullscreen_movie(state, return_to);
            return true;
        }
        false
    }

    fn return_from_fullscreen_movie(state: &mut AppState, return_to: MovieReturn) {
        match return_to {
            MovieReturn::StartupLogo | MovieReturn::StartupIntro => {
                state.platform.window.request_redraw();
            }
            MovieReturn::MoviesAndCredits => {
                super::shell_movies_credits::open_movies_credits_page(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.movies,
                    &mut state.dialogs,
                )
            }
            MovieReturn::MovieList => super::shell_movies_credits::open_movie_list(
                &state.renderer.gpu,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
                &state.settings,
            ),
            MovieReturn::CampaignStart(request) => {
                crate::app::loading::pump::begin_loading(state, *request)
            }
            MovieReturn::CampaignLoaded(result) => {
                crate::app::loading::transitions::apply_map_load_result(state, *result)
            }
            MovieReturn::RunningScenario => {
                state.frontend.chrome.set_screen(GameScreen::InGame);
                state.platform.window.request_redraw();
            }
            MovieReturn::CampaignResult(destination) => {
                Self::complete_scenario_exit(state, *destination)
            }
            MovieReturn::CampaignVictory(victory) => {
                Self::advance_campaign_victory(state, *victory)
            }
            MovieReturn::CampaignDefeat(defeat) => Self::open_campaign_replay_prompt(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                *defeat,
            ),
        }
    }

    pub(super) fn start_credits_roll(state: &mut AppState, return_to: CreditsReturn) {
        if let Some(CreditsReturnAction::ResumeShellAfterMatch) =
            super::shell_movies_credits::start_credits_roll(
                &state.renderer,
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &mut state.settings,
                return_to,
            )
        {
            Self::resume_shell_after_match(state);
        }
    }

    pub(super) fn advance_credits_roll(state: &mut AppState) {
        if let Some(CreditsReturnAction::ResumeShellAfterMatch) =
            super::shell_movies_credits::advance_credits_roll(
                &mut state.frontend.chrome,
                &mut state.frontend.main_menu,
                &mut state.movies,
                &mut state.dialogs,
                &mut state.audio,
                &mut state.settings,
            )
        {
            Self::resume_shell_after_match(state);
        }
    }

    pub(super) fn handle_replays_mouse(state: &mut AppState, down: Option<bool>) {
        match super::shell_movies_credits::handle_replays_mouse(
            &state.renderer,
            &state.shell_layout,
            &mut state.frontend.chrome,
            &state.frontend.replays,
            &mut state.dialogs,
            &state.match_state.input,
            &state.shell_rules,
            &state.process_assets,
            &mut state.audio,
            down,
        ) {
            Some(ReplaysAction::WatchReplay) => {
                Self::watch_replay(state, ShellSlideKind::Replays)
            }
            Some(ReplaysAction::CloseReplays) => Self::close_replays(state),
            None => {}
        }
    }

    // --- Esc shell menu driver ---

    pub(super) fn shell_menu_key<R>(
        platform: &PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        movie_player: &MoviePlayer<R>,
        movies: &MoviesPage,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        launcher_audio_available: bool,
        options_profile: &RetailOptionsProfile,
        saved_games: &SavedGamesPage,
        event: &KeyEvent,
        screen: ScreenPage,
    ) -> bool {
        if event.physical_key != PhysicalKey::Code(KeyCode::Escape)
            || !event.state.is_pressed()
            || event.repeat
            || frontend.main_menu.shell_message_box().is_some()
            || shell_transition::current_shell_slide_target(
                shell_art,
                &frontend.slide_context(),
                movie_player.is_playing(),
                movies,
                shell_layout,
                &match_state.session,
                match_state.session_mode(),
            )
            .is_none()
            || !Self::page_leaves_escape(
                renderer,
                frontend,
                dialogs,
                shell_layout,
                maps,
                saved_games,
                match_state,
                rules,
                process_assets,
                strings,
                screen,
            )
        {
            return false;
        }
        let my_info = screen == ScreenPage::Wol
            && matches!(
                frontend.wol.as_ref().map(|visit| visit.page()),
                Some(super::shell_wol::WolPage::MyInformation(_))
            );
        let escape =
            gui_input(Some(KeyCode::Escape), false, event.text.as_deref()).filter(|_| !my_info);
        let controller = &mut *dialogs;
        if escape.is_some_and(|escape| controller.on_input(escape)) {
            return true;
        }
        controller.discard_cancelled();
        super::shell_menu::open_shell_menu(
            platform,
            config,
            renderer,
            shell_art,
            &frontend.chrome,
            &mut frontend.main_menu,
            dialogs,
            process_assets,
            strings,
            launcher_audio_available,
            options_profile,
        );
        true
    }

    fn page_leaves_escape(
        renderer: &RendererState,
        frontend: &FrontendState,
        dialogs: &DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        saved_games: &SavedGamesPage,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        process_assets: &ProcessAssets,
        strings: &Strings,
        screen: ScreenPage,
    ) -> bool {
        let chooser_open = frontend.skirmish_shell_state.choose_map_modal().is_some();
        match screen {
            ScreenPage::MainMenu
            | ScreenPage::SinglePlayer
            | ScreenPage::MoviesAndCredits
            | ScreenPage::MovieList
            | ScreenPage::Mods
            | ScreenPage::Campaign => true,
            ScreenPage::LoadSavedGame => {
                super::shell_load_saved_game::load_saved_game_leaves_escape(saved_games.browser())
            }
            ScreenPage::LanLobby => crate::app::shell_lan::leaves_escape(frontend.lan.as_ref()),
            ScreenPage::NetworkSetup if !chooser_open => {
                let ctx = frontend.setup_view_ctx(&match_state.session, match_state.session_mode());
                crate::app::input::multiplayer_setup::leaves_escape(
                    renderer,
                    &ctx,
                    dialogs,
                    shell_layout,
                    maps,
                    rules,
                    process_assets,
                    strings,
                )
            }
            ScreenPage::Skirmish | ScreenPage::NetworkSetup => {
                super::shell_skirmish::skirmish_leaves_escape(&frontend.skirmish_shell_state)
            }
            ScreenPage::Wol => crate::app::shell_wol::wol_leaves_escape(
                frontend.wol.as_ref(),
                frontend.network_setup_protocol.as_ref(),
            ),
            _ => false,
        }
    }

    pub(super) fn shell_menu_pointer(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        strings: &mut Strings,
        audio: &mut AppAudioRuntime,
        settings: &mut RetailOptionsProfile,
        pressed: Option<bool>,
    ) -> bool {
        let (took_open_list, output) = super::shell_menu::shell_menu_pointer_output(
            &renderer.gpu,
            &renderer.bit_font,
            &mut frontend.main_menu,
            &match_state.input,
            pressed,
        );
        if let Some(output) = output {
            Self::run_shell_menu_settings(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                maps,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
                output,
            );
        }
        took_open_list
    }

    pub(super) fn close_shell_menu_list(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        strings: &mut Strings,
        audio: &mut AppAudioRuntime,
        settings: &mut RetailOptionsProfile,
    ) -> bool {
        let Some(output) =
            super::shell_menu::close_shell_menu_list_output(&mut frontend.main_menu)
        else {
            return false;
        };
        Self::run_shell_menu_settings(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
            output,
        );
        true
    }

    fn run_shell_menu_settings(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &mut ProcessAssets,
        strings: &mut Strings,
        audio: &mut AppAudioRuntime,
        settings: &mut RetailOptionsProfile,
        output: crate::ui::main_menu_dialogs::options::LauncherOptionsFrameOutput,
    ) {
        if Self::run_launcher_options_events(
            platform,
            config,
            renderer,
            shell_art,
            frontend,
            maps,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
            output.cues,
            output.events,
        ) {
            super::shell_menu::refresh_shell_menu_labels(
                &frontend.chrome,
                &mut frontend.main_menu,
                strings,
            );
            crate::app::persistence::options::persist_options_profile_mut(config, settings);
        }
    }

    pub(super) fn answer_shell_menu(state: &mut AppState, answer: usize) {
        match answer {
            0 => match shell_transition::current_shell_slide_target(
                &state.shell_art,
                &state.frontend.slide_context(),
                state.movie_player.is_playing(),
                &state.movies,
                &state.shell_layout,
                &state.match_state.session,
                state.match_state.session_mode(),
            ) {
                Some(kind) => {
                    Self::leave_shell_dialog(state, kind, |state| {
                        super::shell_main_menu::open_launcher_options_dialog(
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
                    });
                }
                None => super::shell_main_menu::open_launcher_options_dialog(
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
                ),
            },
            2 => {
                Self::prepare_shell_terminal_exit(state);
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::confirm_quit(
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
                );
            }
            _ => {}
        }
    }

    pub(crate) fn close_shell_menu_at_launch(state: &mut AppState) {
        if state
            .frontend
            .main_menu
            .keyboard_dialog()
            .is_some_and(|dialog| dialog.parent == KeyboardParent::Launcher)
            && crate::app::input::keyboard::commit_close(
                &state.platform.window,
                &state.config,
                state.frontend.main_menu.keyboard_dialog_slot_mut(),
                &mut state.match_state.input,
                &mut state.match_state.ui_modules,
                &state.process_assets,
                crate::app::input::keyboard::KeyboardExit::PumpTerminated,
            ) == Some(KeyboardParent::Launcher)
        {
            super::shell_main_menu::open_launcher_options_dialog(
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
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        Self::close_launcher_options_terminal(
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
        );
        if state
            .frontend
            .main_menu
            .shell_message_box()
            .is_some_and(ShellMessageBox::keeps_page)
        {
            super::shell_main_menu::close_shell_message_box_from_controller(
                &mut state.frontend.main_menu,
                &mut state.dialogs,
            );
        }
    }

    // --- Desktop updater poll driver ---

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(super) fn poll_updater(state: &mut AppState) -> Option<Instant> {
        let main_menu_ready = state.frontend.updater.has_pending_offer() && {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            crate::app::state::main_menu_at_rest(
                &state.platform,
                &state.renderer,
                &state.shell_art,
                &state.frontend,
                &state.movie_player,
                &state.movies,
                &state.match_state,
                rules,
                &state.settings,
                &state.saved_games,
                &state.startup,
                &state.exit,
            ) || crate::app::state::main_menu_not_shown(&state.frontend)
        };
        let polled = crate::app::updater::poll(
            &state.platform,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.frontend.updater,
            &mut state.dialogs,
            &state.process_assets,
            &state.strings,
            &state.settings,
            main_menu_ready,
        );
        match polled.effect {
            Some(crate::app::updater::UpdateEffect::LeaveMainMenuForOffer) => {
                Self::leave_shell_dialog(state, ShellSlideKind::MainMenu, |state| {
                    crate::app::updater::open_offer(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.shell_art,
                        &mut state.frontend.chrome,
                        &mut state.frontend.main_menu,
                        &state.frontend.updater,
                        &mut state.dialogs,
                        &state.process_assets,
                        &state.settings,
                    )
                });
            }
            Some(crate::app::updater::UpdateEffect::ConfirmQuit) => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::confirm_quit(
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
                );
            }
            None => {}
        }
        polled.next
    }

    // --- Mods page mouse driver ---

    pub(super) fn handle_mods_mouse(state: &mut AppState, down: Option<bool>) {
        let on_mods_page = crate::app::input::precedence::route_page(
            &state.frontend,
            &state.saved_games,
            &state.movies,
        ) == ScreenPage::Mods;
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        if let Some(ModsAction::BackToOptions) = super::shell_mods::handle_mods_mouse(
            &state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.frontend.mods,
            &mut state.dialogs,
            &state.shell_layout,
            &state.match_state.input,
            rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio.sfx_player,
            &state.settings,
            on_mods_page,
            down,
        ) {
            Self::leave_shell_dialog(state, ShellSlideKind::Mods, |state| {
                super::shell_mods::close_mods_page(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                );
                super::shell_main_menu::open_launcher_options_dialog(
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
            });
        }
    }

    // --- Skirmish, Choose Map, and Random Map Entry drivers ---

    pub(super) fn apply_random_map_leave(state: &mut AppState, leave: RandomMapLeave) {
        match leave {
            RandomMapLeave::Accept => {
                Self::leave_shell_dialog(state, ShellSlideKind::RandomMap, Self::accept_random_map_setup);
            }
            RandomMapLeave::Cancel => {
                Self::leave_shell_dialog(state, ShellSlideKind::RandomMap, |state| {
                    super::shell_random_map::cancel_random_map_setup(
                        state.config.game_config(),
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                    )
                });
            }
        }
    }

    pub(super) fn poll_random_map_generation(state: &mut AppState) -> bool {
        let (changed, accept_ready) = super::shell_random_map::poll_random_map_generation(
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            &mut state.match_state.sim_runtime,
            &mut state.process_assets,
            &state.random,
        );
        if accept_ready {
            Self::apply_random_map_leave(state, RandomMapLeave::Accept);
        }
        changed
    }

    pub(super) fn accept_random_map_setup(state: &mut AppState) {
        let selection = super::shell_random_map::accept_random_map_setup(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            &mut state.maps,
            &state.match_state.session,
            &state.process_assets,
        );
        if let Some(selection) = selection {
            Self::commit_choose_map_use(state, selection);
        }
        super::shell_random_map::show_choose_map_after_random_map(
            &mut state.frontend.skirmish_shell_state,
        );
    }

    pub(super) fn commit_choose_map_use(
        state: &mut AppState,
        selection: crate::ui::skirmish_shell::ChooseMapSelection,
    ) {
        let committed = if state.frontend.chrome.shell_route() == ShellRoute::NetworkSetup {
            super::shell_skirmish::resolve_choose_map_record(&state.maps, selection).is_some_and(
                |(map_idx, _)| {
                    let row = state
                        .frontend
                        .skirmish_shell_state
                        .choose_map_modal()
                        .and_then(|modal| modal.highlighted_filtered_index);
                    let session_mode = state.match_state.session_mode();
                    crate::app::shell_network_setup::commit_map_selection(
                        state.config.game_config(),
                        &mut state.shell_art,
                        state.frontend.wol.as_ref(),
                        &state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.frontend.network_setup_protocol,
                        &state.shell_layout,
                        &state.maps,
                        &mut state.match_state.session,
                        session_mode,
                        &state.process_assets,
                        selection.mode.id,
                        map_idx,
                        row,
                    )
                    .inspect_err(|error| {
                        log::warn!(
                            target: "vera20k::app::shell_skirmish",
                            "Could not accept LAN map selection: {error:#}"
                        )
                    })
                    .is_ok()
                },
            )
        } else {
            super::shell_skirmish::commit_choose_map_skirmish_selection(
                &mut state.shell_art,
                &mut state.frontend.skirmish_shell_state,
                &mut state.frontend.skirmish_aux,
                &state.maps,
                selection,
            )
        };
        if committed {
            super::shell_skirmish::close_choose_map_modal(
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
            );
        } else if let Some(modal) = state.frontend.skirmish_shell_state.choose_map_modal_mut() {
            modal.show();
        }
    }

    pub(super) fn apply_choose_map_leave(state: &mut AppState, leave: ChooseMapLeave) {
        match leave {
            ChooseMapLeave::UseSavedSeed(file) => {
                Self::leave_shell_dialog(state, ShellSlideKind::ChooseMap, move |state| {
                    super::shell_skirmish::commit_choose_map_random_map(
                        state.config.game_config(),
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.process_assets,
                    );
                    super::shell_saved_seeds::load_random_map_seed(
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
                });
            }
            ChooseMapLeave::UseSelection => {
                Self::leave_shell_dialog(state, ShellSlideKind::ChooseMap, |state| {
                    if let Some(selection) = state
                        .frontend
                        .skirmish_shell_state
                        .choose_map_modal_mut()
                        .and_then(|modal| modal.use_selection.take())
                    {
                        Self::commit_choose_map_use(state, selection);
                    }
                });
            }
            ChooseMapLeave::Cancel => {
                Self::leave_shell_dialog(state, ShellSlideKind::ChooseMap, |state| {
                    super::shell_skirmish::close_choose_map_modal(
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.dialogs,
                    );
                });
            }
            ChooseMapLeave::CreateRandomMap => {
                Self::leave_shell_dialog(state, ShellSlideKind::ChooseMap, |state| {
                    super::shell_skirmish::commit_choose_map_random_map(
                        state.config.game_config(),
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.process_assets,
                    );
                });
            }
        }
    }

    pub(super) fn apply_skirmish_leave(state: &mut AppState, leave: SkirmishLeave) {
        match leave {
            SkirmishLeave::Start(session) => {
                Self::leave_shell_dialog(state, ShellSlideKind::Skirmish, move |state| {
                    Self::commit_skirmish_start(state, session);
                });
            }
            SkirmishLeave::Back => {
                Self::leave_shell_dialog(state, ShellSlideKind::Skirmish, |state| {
                    super::shell_skirmish::commit_skirmish_back(
                        &mut state.shell_art,
                        &mut state.frontend.chrome,
                        &mut state.frontend.main_menu,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.dialogs,
                        &state.persistence.repository,
                    );
                });
            }
            SkirmishLeave::ChooseMap => {
                Self::leave_shell_dialog(state, ShellSlideKind::Skirmish, |state| {
                    let setup_open = crate::app::shell_network_setup::setup_dialog_open(
                        state.frontend.network_setup_protocol.as_ref(),
                    );
                    super::shell_skirmish::open_choose_map_from_skirmish(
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
                });
            }
            SkirmishLeave::SwitchLayout => {
                super::shell_skirmish::switch_skirmish_layout(
                    &state.platform.window,
                    &state.config,
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &state.maps,
                    &mut state.settings,
                );
            }
            SkirmishLeave::SwitchProfile(target_id) => {
                let result = super::shell_play_profiles::switch_profile_by_id(
                    &mut state.platform,
                    &state.config,
                    &mut state.renderer,
                    &mut state.shell_art,
                    &mut state.shell_layout,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &mut state.match_state.match_presentation,
                    &state.frontend.play_profiles,
                    &mut state.dialogs,
                    &mut state.process_assets,
                    &mut state.settings,
                    &target_id,
                );
                if let Ok(Some(message)) | Err(message) = result {
                    state
                        .frontend
                        .skirmish_shell_state
                        .statics_mut()
                        .hover(&message, Instant::now());
                    state.platform.window.request_redraw();
                }
            }
            SkirmishLeave::OpenPlayProfiles => {
                super::shell_play_profiles::open_play_profiles_page(
                    &state.config,
                    &state.renderer.gpu,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.skirmish_shell_state,
                    &state.frontend.multiplayer_shell_runtime,
                    &mut state.frontend.play_profiles,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.settings,
                    crate::app::play_profiles::PlayProfilesReturn::Skirmish,
                );
            }
            SkirmishLeave::SelectCopilot(file) => {
                super::shell_skirmish::select_copilot_from_skirmish(
                    &state.platform.window,
                    &state.config,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.process_assets,
                    &mut state.settings,
                    file,
                );
            }
        }
    }

    pub(super) fn handle_skirmish_back(state: &mut AppState) {
        super::shell_skirmish::prepare_skirmish_back(
            &state.frontend.skirmish_shell_state,
            &mut state.frontend.multiplayer_shell_runtime,
            &state.maps,
        );
        Self::apply_skirmish_leave(state, SkirmishLeave::Back);
    }

    pub(super) fn commit_skirmish_start(
        state: &mut AppState,
        session: crate::skirmish_launch::SkirmishLaunchSession,
    ) {
        super::shell_skirmish::teardown_skirmish_shell(
            &mut state.shell_art,
            &mut state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
        );
        state.frontend.multiplayer_shell_runtime.persist_snapshot();
        if let Err(error) = Self::start_skirmish_session(
            state,
            session,
            &mut crate::app::match_bootstrap::OrdinaryMatchSeedClock,
        ) {
            log::error!(
                target: "vera20k::app::shell_skirmish",
                "Cannot start skirmish: {error:#}"
            );
        }
    }

    pub(super) fn start_skirmish_session(
        state: &mut AppState,
        session: crate::skirmish_launch::SkirmishLaunchSession,
        clock: &mut impl crate::app::match_bootstrap::MatchSeedClock,
    ) -> anyhow::Result<()> {
        let accepted_random_map = state
            .frontend
            .skirmish_aux
            .random_map_retention_mut()
            .take_acceptance_for_loading(session.selected_map_file.as_deref());
        let rematch_staging = accepted_random_map
            .is_none()
            .then(|| {
                crate::app::shell_random_map::AcceptedRmgStartStaging::from_retained_staging(
                    &state.frontend.multiplayer_shell_runtime.start_staging(),
                    session.selected_map_file.as_deref(),
                )
            })
            .flatten();
        let request = match crate::app::match_bootstrap::classify_startup_session(&session) {
            crate::app::match_bootstrap::StartupSessionClassification::AcceptedExplicitFixedBattle(
                accepted,
            ) => {
                let correlation = state.match_state.session.next_match_correlation()?;
                let startup = crate::app::match_bootstrap::prepare_match_startup(
                    correlation,
                    *accepted,
                    clock,
                );
                crate::app::loading::pump::LoadingRequest::accepted_skirmish(startup)
            }
            crate::app::match_bootstrap::StartupSessionClassification::UnverifiedLegacy(reason) => {
                log::warn!(
                    target: "vera20k::app::shell_skirmish",
                    "Skirmish startup uses unverified compatibility path: {reason:?}"
                );
                let seed = crate::app::match_bootstrap::read_match_seed(clock);
                crate::app::loading::pump::LoadingRequest::unverified_legacy_skirmish(session, seed)
            }
        }
        .with_accepted_random_map(accepted_random_map)
        .with_start_staging(rematch_staging);
        state.frontend.chrome.set_shell_route(ShellRoute::Skirmish);
        state.frontend.chrome.set_first_paint_slide(None);
        state.shell_art.clear_map_preview();
        crate::app::loading::pump::begin_loading(state, request);
        state.match_state.input.set_zoom_immediate(1.0);
        Ok(())
    }

    pub(super) fn choose_map_prompt_pointer(state: &mut AppState, down: Option<bool>) -> bool {
        use crate::ui::shell::modal::control::OK;
        let mut sounds = UiSounds::default();
        let Some((prompt, dialog, pressed)) = super::shell_skirmish::choose_map_prompt_pointer_hit(
            &state.renderer,
            &state.frontend.chrome,
            &state.frontend.main_menu,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
            down,
        ) else {
            return false;
        };
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(id) = pressed {
            let leave = super::shell_skirmish::answer_choose_map_prompt(
                &state.platform,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.maps,
                &state.match_state.session,
                prompt,
                id == OK,
            );
            if let Some(leave) = leave {
                Self::apply_choose_map_leave(state, leave);
            }
            super::shell_skirmish::drop_choose_map_prompt(
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                dialog,
            );
            Self::handle_skirmish_shell_mouse_move(state);
        }
        if down.is_some() {
            state.platform.window.request_redraw();
        }
        true
    }

    pub(super) fn handle_choose_map_prompt_mouse_down(state: &mut AppState) -> bool {
        Self::choose_map_prompt_pointer(state, Some(true))
    }

    pub(super) fn handle_choose_map_prompt_mouse_up(state: &mut AppState) -> bool {
        Self::choose_map_prompt_pointer(state, Some(false))
    }

    pub(super) fn answer_choose_map_prompt_key(state: &mut AppState, enter: bool) -> bool {
        use crate::ui::shell::modal::control::OK;
        let Some((prompt, dialog, answer)) = super::shell_skirmish::choose_map_prompt_key_hit(
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            enter,
        ) else {
            return false;
        };
        if let Some(id) = answer {
            let leave = super::shell_skirmish::answer_choose_map_prompt(
                &state.platform,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.maps,
                &state.match_state.session,
                prompt,
                id == OK,
            );
            if let Some(leave) = leave {
                Self::apply_choose_map_leave(state, leave);
            }
            super::shell_skirmish::drop_choose_map_prompt(
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                dialog,
            );
        }
        state.platform.window.request_redraw();
        true
    }

    #[cfg(any(target_os = "android", target_os = "horizon"))]
    pub(crate) fn choose_map_search_backspace(state: &mut AppState) -> bool {
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let on_choose_map_screen = matches!(
            crate::app::input::precedence::input_layer(
                &state.platform,
                &state.renderer,
                &state.shell_art,
                &state.frontend,
                &state.movie_player,
                &state.movies,
                &state.match_state,
                rules,
                &state.settings,
                &state.saved_games,
                &state.exit,
            ),
            crate::app::input::precedence::InputLayer::Screen(
                ScreenPage::NetworkSetup | ScreenPage::Skirmish
            )
        );
        super::shell_skirmish::choose_map_search_input(
            &state.platform,
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            &state.maps,
            on_choose_map_screen,
            vera20k_gui::InputEvent::Key(vera20k_gui::Key::Backspace),
        )
    }

    fn skirmish_page_covered(
        state: &mut AppState,
        at: crate::ui::skirmish_shell::page::Pointer,
    ) -> bool {
        use crate::ui::skirmish_shell::SkirmishShellDialog;
        use crate::ui::skirmish_shell::page::Pointer;
        let down = match at {
            Pointer::Move => None,
            at => Some(at == Pointer::Down),
        };
        let setup_open = crate::app::shell_network_setup::setup_dialog_open(
            state.frontend.network_setup_protocol.as_ref(),
        );
        match state.frontend.skirmish_shell_state.top_dialog() {
            Some(SkirmishShellDialog::Skirmish) => {
                let mut sounds = UiSounds::default();
                let handled = super::shell_skirmish::route_game_options_mouse(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &state.shell_art,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.dialogs,
                    &state.maps,
                    &state.match_state.input,
                    &mut state.process_assets,
                    &state.strings,
                    &mut sounds,
                    &mut state.settings,
                    at,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
                return handled;
            }
            Some(SkirmishShellDialog::SeedBrowser) => match down {
                Some(down) => {
                    let mut sounds = UiSounds::default();
                    let _ = super::shell_saved_seeds::saved_seed_browser_pointer(
                        state.config.game_config(),
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        &mut state.match_state.sim_runtime,
                        &mut state.process_assets,
                        &state.strings,
                        &mut state.random,
                        &mut sounds,
                        Some(down),
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                }
                None => {
                    let mut sounds = UiSounds::default();
                    super::shell_saved_seeds::update_saved_seed_browser_scroll(
                        state.config.game_config(),
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        &mut state.match_state.sim_runtime,
                        &mut state.process_assets,
                        &state.strings,
                        &mut state.random,
                        &mut sounds,
                        true,
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                }
            },
            Some(SkirmishShellDialog::Setups) => match down {
                Some(down) => {
                    let mut sounds = UiSounds::default();
                    super::shell_skirmish_setups::skirmish_setups_pointer(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.shell_art,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.maps,
                        &state.match_state.input,
                        &state.strings,
                        &mut sounds,
                        Some(down),
                    );
                    if state.frontend.skirmish_shell_state.setups_browser().is_none() {
                        crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
                            state.config.game_config().map(|cfg| cfg.paths.settings_dir()),
                            state.config.active_mod_profile(),
                            &mut state.frontend.skirmish_shell_state,
                            &state.settings,
                        );
                    }
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                    if down {
                        let mut sounds = UiSounds::default();
                        super::shell_skirmish_setups::update_skirmish_setups_scroll(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.shell_art,
                            &state.frontend.chrome,
                            &mut state.frontend.skirmish_shell_state,
                            &mut state.frontend.skirmish_aux,
                            &mut state.frontend.multiplayer_shell_runtime,
                            &state.maps,
                            &state.match_state.input,
                            &state.strings,
                            &mut sounds,
                            false,
                        );
                        play_ui_sounds(
                            crate::app::shell_rules::active_rules(
                                crate::app::shell_rules::RulesSource::of(
                                    state.frontend.chrome.shell_route(),
                                    state.frontend.chrome.screen(),
                                ),
                                &state.shell_rules,
                                state.match_state.sim_runtime.rules(),
                            ),
                            state.process_assets.audio_catalog(),
                            &mut state.audio.sfx_player,
                            sounds,
                        );
                    }
                }
                None => {
                    let mut sounds = UiSounds::default();
                    super::shell_skirmish_setups::update_skirmish_setups_scroll(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.shell_art,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.maps,
                        &state.match_state.input,
                        &state.strings,
                        &mut sounds,
                        true,
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                }
            },
            Some(SkirmishShellDialog::RandomMap) => match down {
                Some(true) => {
                    let mut sounds = UiSounds::default();
                    let _ = super::shell_random_map::handle_random_map_setup_mouse_down(
                        &state.platform.window,
                        &state.renderer,
                        &state.shell_art,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.dialogs,
                        &state.match_state.input,
                        &mut sounds,
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                }
                Some(false) => {
                    let mut sounds = UiSounds::default();
                    let leave = super::shell_random_map::handle_random_map_setup_mouse_up(
                        &mut state.platform,
                        &state.config,
                        &state.renderer,
                        &mut state.shell_art,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        state.frontend.scores.coop_score_page_mut(),
                        &mut state.dialogs,
                        &mut state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        &mut state.match_state.sim_runtime,
                        &mut state.process_assets,
                        &state.strings,
                        &state.random,
                        &mut sounds,
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                    if let Some(leave) = leave {
                        Self::apply_random_map_leave(state, leave);
                    }
                }
                None => {
                    let mut sounds = UiSounds::default();
                    super::shell_random_map::handle_random_map_setup_mouse_move(
                        &state.platform.window,
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.dialogs,
                        &state.match_state.input,
                        &state.strings,
                        &mut sounds,
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                }
            },
            Some(SkirmishShellDialog::ChooseMap) => match down {
                Some(true) => {
                    let mut sounds = UiSounds::default();
                    let (_, leave) = super::shell_skirmish::handle_choose_map_modal_mouse_down(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &state.shell_art,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.dialogs,
                        &mut state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        setup_open,
                        &state.strings,
                        &mut sounds,
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                    if let Some(leave) = leave {
                        Self::apply_choose_map_leave(state, leave);
                    }
                }
                Some(false) => {
                    let mut sounds = UiSounds::default();
                    let leave = super::shell_skirmish::handle_choose_map_modal_mouse_up(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.dialogs,
                        &mut state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        setup_open,
                        &state.strings,
                        &mut sounds,
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                    if let Some(leave) = leave {
                        Self::apply_choose_map_leave(state, leave);
                    }
                }
                None => {
                    let mut sounds = UiSounds::default();
                    let leave = super::shell_skirmish::choose_map_pointer(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.dialogs,
                        &mut state.maps,
                        &state.match_state.input,
                        &state.match_state.session,
                        setup_open,
                        &state.strings,
                        &mut sounds,
                        Pointer::Move,
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                    if let Some(leave) = leave {
                        Self::apply_choose_map_leave(state, leave);
                    }
                    super::shell_skirmish::update_choose_map_modal_status_help(
                        &state.platform.window,
                        &state.shell_art,
                        &mut state.frontend.skirmish_shell_state,
                        &state.dialogs,
                        &state.maps,
                        &state.match_state.input,
                        &state.strings,
                    );
                }
            },
            None => {}
        }
        true
    }

    pub(super) fn handle_skirmish_shell_mouse_down(state: &mut AppState) {
        use crate::ui::skirmish_shell::page::Pointer;
        let mut sounds = UiSounds::default();
        let taken = super::shell_skirmish::route_validation_modal_mouse(
            &state.platform.window,
            &state.renderer,
            &state.frontend.chrome,
            &state.frontend.main_menu,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
            true,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if taken
            || Self::handle_choose_map_prompt_mouse_down(state)
            || Self::skirmish_page_covered(state, Pointer::Down)
        {
            return;
        }
        let (x, y) = state.match_state.input.cursor_px();
        if crate::ui::skirmish_shell::page::over_name(&state.dialogs, x, y) {
            super::shell_skirmish::close_skirmish_list(&mut state.dialogs);
            let mut sounds = UiSounds::default();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            let leave = super::shell_skirmish::skirmish_page_pointer(
                &state.platform,
                &state.config,
                &state.renderer,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &state.frontend.skirmish_aux,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.dialogs,
                &state.maps,
                &state.match_state.input,
                rules,
                &state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                &mut sounds,
                &state.settings,
                Pointer::Down,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
            if let Some(leave) = leave {
                Self::apply_skirmish_leave(state, leave);
            }
            let font = &state.renderer.bit_font;
            crate::ui::skirmish_shell::page::scroll_player_name(&mut state.dialogs, |text| {
                font.text_width(text)
            });
            return;
        }
        let over = crate::app::frontend::preview_zoom::over_box(
            &state.dialogs,
            &state.match_state.input,
            crate::ui::skirmish_shell::page::DIALOG,
        );
        let zoom = over && !super::shell_skirmish::skirmish_list_open(&state.dialogs);
        let mut sounds = UiSounds::default();
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let leave = super::shell_skirmish::skirmish_page_pointer(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            &mut state.dialogs,
            &state.maps,
            &state.match_state.input,
            rules,
            &state.shell_rules,
            &mut state.process_assets,
            &state.strings,
            &mut sounds,
            &state.settings,
            Pointer::Down,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(leave) = leave {
            Self::apply_skirmish_leave(state, leave);
        }
        if zoom {
            crate::app::frontend::preview_zoom::press_on_box(
                &state.shell_art,
                &mut state.frontend.skirmish_aux,
                &mut state.dialogs,
                &state.match_state.input,
                true,
            );
        }
    }

    pub(super) fn handle_skirmish_shell_mouse_up(state: &mut AppState) {
        use crate::ui::skirmish_shell::page::Pointer;
        let mut sounds = UiSounds::default();
        let taken = super::shell_skirmish::route_validation_modal_mouse(
            &state.platform.window,
            &state.renderer,
            &state.frontend.chrome,
            &state.frontend.main_menu,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            &state.match_state.input,
            &mut sounds,
            false,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if taken
            || Self::handle_choose_map_prompt_mouse_up(state)
            || Self::skirmish_page_covered(state, Pointer::Up)
        {
            return;
        }
        let held = crate::ui::skirmish_shell::page::pointer_held(state.dialogs.gui());
        let mut sounds = UiSounds::default();
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let leave = super::shell_skirmish::skirmish_page_pointer(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            &mut state.dialogs,
            &state.maps,
            &state.match_state.input,
            rules,
            &state.shell_rules,
            &mut state.process_assets,
            &state.strings,
            &mut sounds,
            &state.settings,
            Pointer::Up,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        if let Some(leave) = leave {
            Self::apply_skirmish_leave(state, leave);
        }
        if held {
            let (x, y) = state.match_state.input.cursor_px();
            super::shell_skirmish::update_skirmish_shell_status_help(
                &state.platform.window,
                &state.shell_art,
                &mut state.frontend.skirmish_shell_state,
                &state.dialogs,
                &state.maps,
                &state.strings,
                x,
                y,
            );
        }
    }

    pub(super) fn handle_skirmish_shell_mouse_move(state: &mut AppState) {
        use crate::ui::skirmish_shell::page::Pointer;
        if Self::choose_map_prompt_pointer(state, None)
            || Self::skirmish_page_covered(state, Pointer::Move)
        {
            return;
        }
        if state
            .frontend
            .skirmish_shell_state
            .validation_modal()
            .is_none()
        {
            let mut sounds = UiSounds::default();
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            let leave = super::shell_skirmish::skirmish_page_pointer(
                &state.platform,
                &state.config,
                &state.renderer,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &state.frontend.skirmish_aux,
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.dialogs,
                &state.maps,
                &state.match_state.input,
                rules,
                &state.shell_rules,
                &mut state.process_assets,
                &state.strings,
                &mut sounds,
                &state.settings,
                Pointer::Move,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
            if let Some(leave) = leave {
                Self::apply_skirmish_leave(state, leave);
            }
        }
        let (x, y) = state.match_state.input.cursor_px();
        super::shell_skirmish::update_skirmish_shell_status_help(
            &state.platform.window,
            &state.shell_art,
            &mut state.frontend.skirmish_shell_state,
            &state.dialogs,
            &state.maps,
            &state.strings,
            x,
            y,
        );
    }
}
