//! B5's saved-game children. Original558DD0 owns the shared modal transaction;
//! the VERA repository and PreparedLoad remain the save/restore authorities.

use super::shell_saved_seeds::saved_browser_rows;
use super::{App, AppState};
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, play_ui_sounds};
use crate::map::rmg::SeedDescription;
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::saved_file_input::{self, BrowserInputResult};
use crate::ui::skirmish_shell::{
    SavedSeedBrowserState, SavedSeedLayout, SavedSeedMode, SavedSeedOutcome, SavedSeedPromptPurpose,
};
use std::path::PathBuf;
use winit::keyboard::KeyCode;

impl App {
    pub(super) fn saved_game_layout(
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
        mode: SavedSeedMode,
    ) -> Option<SavedSeedLayout> {
        let shell = crate::app::frontend::skirmish_shell_render::current_in_game_shell_layout(
            platform,
            renderer,
            frontend,
            match_state,
            rules,
            settings,
        )?;
        Some(crate::ui::shell::saved_games::saved_game_layout(
            mode,
            shell.width,
            shell.height,
            shell.layout,
            shell.button_size,
        ))
    }

    pub(crate) fn open_saved_game_browser(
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
        mode: SavedSeedMode,
    ) {
        let Some(layout) = Self::saved_game_layout(
            platform,
            renderer,
            frontend,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                &match_state.sim_runtime,
            ),
            settings,
            mode,
        ) else {
            return;
        };
        let mut browser = Self::open_saved_game_rows(
            match_state,
            strings,
            &persistence.repository,
            mode,
            saved_browser_rows(&layout),
            None,
        );
        // The active-game browser shows its heading and prompt.
        browser.statics = true;
        // The child replaces its hidden parent and owns all subsequent input.
        match_state.match_presentation.saved_game_browser = Some(browser);
        Self::enter_in_game_menu_state(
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
            InGameMenuState::SavedGame(mode),
        );
    }

    /// The browser the saved-game loop drives: Load Saved Game's on the
    /// menu, the in-game dialog's otherwise. Each write below picks its
    /// browser the same way.
    fn saved_game_browser<'a>(
        screen: &GameScreen,
        saved_games: &'a SavedGamesPage,
        presentation: &'a MatchPresentationState,
    ) -> Option<&'a SavedSeedBrowserState<PathBuf>> {
        if *screen == GameScreen::MainMenu {
            saved_games.browser()
        } else {
            presentation.saved_game_browser.as_ref()
        }
    }

    fn saved_game_browser_rows(
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        shell_layout: &ShellLayout,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
        mode: SavedSeedMode,
    ) -> usize {
        if frontend.screen == GameScreen::MainMenu {
            let layout = crate::app::frontend::shell_layout::load_saved_game_layout_for_mode(
                &renderer.gpu,
                shell_layout,
                mode,
            );
            saved_browser_rows(&layout.browser)
        } else {
            Self::saved_game_layout(
                platform,
                renderer,
                frontend,
                match_state,
                rules,
                settings,
                mode,
            )
            .as_ref()
            .map_or(1, saved_browser_rows)
        }
    }

    fn replace_saved_game_browser(state: &mut AppState, browser: SavedSeedBrowserState<PathBuf>) {
        if state.frontend.screen == GameScreen::MainMenu {
            let title = state.strings.text(browser.game_title_label().0);
            state
                .frontend
                .shell_page_title
                .set_text(&title, crate::util::time::Instant::now());
            state.saved_games.show_rows(browser);
            let results = Self::handle_load_saved_game_mouse_move(
                &state.renderer.gpu,
                &mut state.frontend,
                &state.shell_layout,
                &state.match_state.input,
                &mut state.saved_games,
            );
            Self::apply_saved_game_input(state, results);
        } else {
            state.match_state.match_presentation.saved_game_browser = Some(browser);
        }
    }

    fn return_to_saved_game_list(state: &mut AppState, selection: PathBuf) {
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        );
        let rows = Self::saved_game_browser_rows(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.shell_layout,
            &state.match_state,
            rules,
            &state.settings,
            SavedSeedMode::Load,
        );
        let mut browser = Self::open_saved_game_rows(
            &state.match_state,
            &state.strings,
            &state.persistence.repository,
            SavedSeedMode::Load,
            rows,
            None,
        );
        browser.select_file(&selection, rows);
        Self::replace_saved_game_browser(state, browser);
    }

    pub(super) fn close_saved_game_browser(state: &mut AppState) {
        if let Some(source) = Self::saved_game_browser(
            &state.frontend.screen,
            &state.saved_games,
            &state.match_state.match_presentation,
        )
        .and_then(|b| b.conversion_source())
        .cloned()
        {
            Self::return_to_saved_game_list(state, source);
        } else if state.frontend.screen == GameScreen::MainMenu {
            let slide = crate::app::frontend::shell_transition::ShellSlideKind::LoadSavedGame;
            Self::leave_shell_dialog(state, slide, |state| {
                App::commit_load_saved_game_back(
                    &mut state.saved_games,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.persistence.repository,
                )
            });
        } else {
            state.match_state.match_presentation.saved_game_browser = None;
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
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
                InGameMenuState::Menu,
            );
        }
    }

    pub(super) fn show_saved_game_prompt(
        screen: &GameScreen,
        saved_games: &mut SavedGamesPage,
        presentation: &mut MatchPresentationState,
        strings: &Strings,
        purpose: SavedSeedPromptPurpose<PathBuf>,
        body: String,
        confirm: bool,
    ) {
        let prompt = Self::saved_browser_prompt(strings, purpose, body, confirm);
        if *screen == GameScreen::MainMenu {
            saved_games.show_prompt(prompt);
        } else if let Some(browser) = presentation.saved_game_browser.as_mut() {
            browser.show_prompt(prompt);
        }
    }

    fn finish_saved_game_write(
        state: &mut AppState,
        path: Option<PathBuf>,
        description: SeedDescription,
    ) {
        if let Some(source) = Self::saved_game_browser(
            &state.frontend.screen,
            &state.saved_games,
            &state.match_state.match_presentation,
        )
        .and_then(|b| b.conversion_source())
        .cloned()
        {
            match state.persistence.repository.migrate_to_slot(
                &source,
                &description.display_text(),
                path.as_deref(),
            ) {
                Ok(output) => {
                    // A conversion's output can sit next to its source with the
                    // same description, and the naming screen gives no other
                    // signal: the box names the result and offers to retire
                    // the original, which the list would keep showing as
                    // another-versioned otherwise.
                    Self::show_saved_game_prompt(
                        &state.frontend.screen,
                        &mut state.saved_games,
                        &mut state.match_state.match_presentation,
                        &state.strings,
                        SavedSeedPromptPurpose::Converted {
                            file_name: output,
                            source: source.clone(),
                        },
                        crate::i18n::tr("VERA:SaveConverted"),
                        true,
                    );
                }
                Err(error) => {
                    log::warn!("Convert save {}: {error}", source.display());
                    Self::show_saved_game_prompt(
                        &state.frontend.screen,
                        &mut state.saved_games,
                        &mut state.match_state.match_presentation,
                        &state.strings,
                        SavedSeedPromptPurpose::Error,
                        crate::i18n::tr(error.message_key()),
                        false,
                    );
                }
            }
            return;
        }
        match crate::app::persistence::commands::save_game(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &mut state.match_state,
            &state.persistence,
            &state.settings,
            &state.audio,
            &state.diag,
            &state.process_assets,
            &description.display_text(),
            path.as_deref(),
        ) {
            Ok(saved_path) => {
                let rows = Self::saved_game_browser_rows(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.shell_layout,
                    &state.match_state,
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.shell_route,
                            &state.frontend.screen,
                        ),
                        &state.shell_rules,
                        &state.match_state.sim_runtime,
                    ),
                    &state.settings,
                    SavedSeedMode::Save,
                );
                let mut browser = Self::open_saved_game_rows(
                    &state.match_state,
                    &state.strings,
                    &state.persistence.repository,
                    SavedSeedMode::Save,
                    rows,
                    None,
                );
                browser.statics = state.frontend.screen != GameScreen::MainMenu;
                let _ = browser.select_file(&saved_path, rows);
                Self::replace_saved_game_browser(state, browser);
                let body = state
                    .strings
                    .label("TXT_GAME_WAS_SAVED", "The game was saved.");
                Self::show_saved_game_prompt(
                    &state.frontend.screen,
                    &mut state.saved_games,
                    &mut state.match_state.match_presentation,
                    &state.strings,
                    SavedSeedPromptPurpose::Saved,
                    body,
                    false,
                );
            }
            Err(error) => {
                log::warn!("Save browser: {error}");
                let body = state
                    .strings
                    .label("TXT_ERROR_SAVING_GAME", "Error saving game.");
                Self::show_saved_game_prompt(
                    &state.frontend.screen,
                    &mut state.saved_games,
                    &mut state.match_state.match_presentation,
                    &state.strings,
                    SavedSeedPromptPurpose::Error,
                    body,
                    false,
                );
            }
        }
    }

    fn resolve_saved_game_prompt(state: &mut AppState, affirmative: bool) {
        let prompt = if state.frontend.screen == GameScreen::MainMenu {
            state.saved_games.take_prompt()
        } else {
            state
                .match_state
                .match_presentation
                .saved_game_browser
                .as_mut()
                .and_then(|browser| browser.take_prompt())
        };
        let Some(prompt) = prompt else {
            return;
        };
        match prompt.purpose {
            SavedSeedPromptPurpose::EmptyDescription => {
                if state.frontend.screen == GameScreen::MainMenu {
                    state.saved_games.focus_name();
                } else if let Some(browser) = state
                    .match_state
                    .match_presentation
                    .saved_game_browser
                    .as_mut()
                {
                    browser.focus_edit();
                }
            }
            SavedSeedPromptPurpose::Saved => Self::close_saved_game_browser(state),
            SavedSeedPromptPurpose::Converted { file_name, source } => {
                // The load list rebuilds from the repository below, so both the
                // converted save and the removal appear there; selecting the
                // converted save shows what the box named. Deleting the source
                // is best-effort: a failure keeps it listed, loadable or not.
                if affirmative {
                    if let Err(error) = state.persistence.repository.delete(&source) {
                        log::warn!("Convert save: could not retire {}: {error}", source.display());
                    }
                }
                Self::return_to_saved_game_list(state, file_name);
            }
            SavedSeedPromptPurpose::Overwrite {
                file_name,
                description,
            } if affirmative => Self::finish_saved_game_write(state, Some(file_name), description),
            SavedSeedPromptPurpose::Delete { file_name } if affirmative => {
                if let Err(error) = state.persistence.repository.delete(&file_name) {
                    log::warn!("Delete browser: {}: {error}", file_name.display());
                    // The new menu command keeps a failed deletion visible.
                    // Original559140's in-game dialog removes the row anyway.
                    if state.frontend.screen == GameScreen::MainMenu
                        && error.kind() != std::io::ErrorKind::NotFound
                    {
                        let label = state.strings.label("GUI:Delete", "Delete");
                        Self::show_saved_game_prompt(
                            &state.frontend.screen,
                            &mut state.saved_games,
                            &mut state.match_state.match_presentation,
                            &state.strings,
                            SavedSeedPromptPurpose::Error,
                            format!("{label}\n\n{error}"),
                            false,
                        );
                        return;
                    }
                }
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    &state.match_state.sim_runtime,
                );
                // The box may be the main-menu page's, so the rows follow that
                // browser's own mode rather than the in-game layout's.
                let mode = Self::saved_game_browser(
                    &state.frontend.screen,
                    &state.saved_games,
                    &state.match_state.match_presentation,
                )
                .map_or(SavedSeedMode::Delete, |browser| browser.mode);
                let rows = Self::saved_game_browser_rows(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.shell_layout,
                    &state.match_state,
                    rules,
                    &state.settings,
                    mode,
                );
                if state.frontend.screen == GameScreen::MainMenu {
                    state.saved_games.remove_save(&file_name, rows);
                } else if let Some(browser) = state
                    .match_state
                    .match_presentation
                    .saved_game_browser
                    .as_mut()
                {
                    browser.remove_entry(&file_name, rows);
                }
                let empty = Self::saved_game_browser(
                    &state.frontend.screen,
                    &state.saved_games,
                    &state.match_state.match_presentation,
                )
                .is_some_and(|browser| browser.entries.is_empty());
                if empty {
                    Self::close_saved_game_browser(state);
                }
            }
            _ => {}
        }
    }

    fn apply_saved_game_outcome(state: &mut AppState, outcome: SavedSeedOutcome<PathBuf>) {
        match outcome {
            SavedSeedOutcome::Close => Self::close_saved_game_browser(state),
            SavedSeedOutcome::Save {
                file_name,
                description,
            } => {
                if description.is_empty() {
                    let body = state
                        .strings
                        .label("TXT_MUSTENTER_DESCRIPTION", "You must enter a description!");
                    Self::show_saved_game_prompt(
                        &state.frontend.screen,
                        &mut state.saved_games,
                        &mut state.match_state.match_presentation,
                        &state.strings,
                        SavedSeedPromptPurpose::EmptyDescription,
                        body,
                        false,
                    );
                } else if let Some(file_name) = file_name.filter(|path| {
                    Self::saved_game_browser(
                        &state.frontend.screen,
                        &state.saved_games,
                        &state.match_state.match_presentation,
                    )
                    .is_some_and(|b| b.is_naming_conversion())
                        || state.persistence.repository.exists(path)
                }) {
                    let body = state
                        .strings
                        .label("TXT_CONFIRM_SAVE", "Overwrite existing save game?");
                    Self::show_saved_game_prompt(
                        &state.frontend.screen,
                        &mut state.saved_games,
                        &mut state.match_state.match_presentation,
                        &state.strings,
                        SavedSeedPromptPurpose::Overwrite {
                            file_name,
                            description,
                        },
                        body,
                        true,
                    );
                } else {
                    Self::finish_saved_game_write(state, None, description);
                }
            }
            SavedSeedOutcome::Load(path) => {
                let loadable = Self::saved_game_browser(
                    &state.frontend.screen,
                    &state.saved_games,
                    &state.match_state.match_presentation,
                )
                .and_then(|browser| browser.selected_entry())
                .is_none_or(|row| row.loadable);
                if loadable {
                    crate::app::persistence::commands::request_saved_game_load(
                        &state.platform,
                        &mut state.persistence,
                        path,
                    );
                } else {
                    Self::show_saved_game_prompt(
                        &state.frontend.screen,
                        &mut state.saved_games,
                        &mut state.match_state.match_presentation,
                        &state.strings,
                        SavedSeedPromptPurpose::Error,
                        crate::i18n::tr("VERA:SaveFromOtherVersionText"),
                        false,
                    );
                }
            }
            SavedSeedOutcome::BeginConvert(source) => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    &state.match_state.sim_runtime,
                );
                let rows = Self::saved_game_browser_rows(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.shell_layout,
                    &state.match_state,
                    rules,
                    &state.settings,
                    SavedSeedMode::Save,
                );
                let browser = Self::open_saved_game_rows(
                    &state.match_state,
                    &state.strings,
                    &state.persistence.repository,
                    SavedSeedMode::Save,
                    rows,
                    Some(source),
                );
                Self::replace_saved_game_browser(state, browser);
            }
            SavedSeedOutcome::Delete(file_name) => {
                let prefix = state
                    .strings
                    .label("TXT_DELETE_FILE_QUERY", "Delete this file?");
                let Some(entry) = Self::saved_game_browser(
                    &state.frontend.screen,
                    &state.saved_games,
                    &state.match_state.match_presentation,
                )
                .and_then(|browser| {
                    browser
                        .entries
                        .iter()
                        .find(|row| row.file_name.as_ref() == Some(&file_name))
                }) else {
                    return;
                };
                let mut description = entry.description.display_text();
                if description.is_empty()
                    && let Some(name) = file_name.file_name()
                {
                    description = name.to_string_lossy().into_owned();
                }
                Self::show_saved_game_prompt(
                    &state.frontend.screen,
                    &mut state.saved_games,
                    &mut state.match_state.match_presentation,
                    &state.strings,
                    SavedSeedPromptPurpose::Delete { file_name },
                    format!("{prefix}\n\n{description}"),
                    true,
                );
            }
        }
    }

    pub(crate) fn finish_saved_game_load(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        saved_games: &mut SavedGamesPage,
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
        path: &std::path::Path,
        result: Result<(), crate::app::persistence::PreparedLoadError>,
    ) {
        match result {
            Ok(()) => {
                match_state.match_presentation.saved_game_browser = None;
                Self::enter_in_game_menu_state(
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
                    InGameMenuState::Closed,
                );
            }
            Err(error) => Self::report_saved_game_load_error(
                &frontend.screen,
                saved_games,
                &mut match_state.match_presentation,
                strings,
                path,
                &error,
            ),
        }
    }

    pub(super) fn report_saved_game_load_error(
        screen: &GameScreen,
        saved_games: &mut SavedGamesPage,
        presentation: &mut MatchPresentationState,
        strings: &Strings,
        path: &std::path::Path,
        error: &crate::app::persistence::PreparedLoadError,
    ) {
        log::warn!("Load Saved Game: {}: {error}", path.display());
        let mut body = strings.label("TXT_ERROR_LOADING_GAME", "Error loading game.");
        if let crate::app::persistence::PreparedLoadError::Resources(detail) = error {
            body.push_str("\n\n");
            body.push_str(detail);
        }
        Self::show_saved_game_prompt(
            screen,
            saved_games,
            presentation,
            strings,
            SavedSeedPromptPurpose::Error,
            body,
            false,
        );
    }

    pub(super) fn apply_saved_game_input(
        state: &mut AppState,
        results: Vec<BrowserInputResult<PathBuf>>,
    ) {
        for result in results {
            match result {
                BrowserInputResult::Outcome(outcome) => {
                    Self::apply_saved_game_outcome(state, outcome)
                }
                BrowserInputResult::PromptAnswer(answer) => {
                    Self::resolve_saved_game_prompt(state, answer);
                    if state.frontend.screen == GameScreen::MainMenu {
                        let results = Self::handle_load_saved_game_mouse_move(
                            &state.renderer.gpu,
                            &mut state.frontend,
                            &state.shell_layout,
                            &state.match_state.input,
                            &mut state.saved_games,
                        );
                        Self::apply_saved_game_input(state, results);
                    }
                }
                // B7/2B4/2B5's action and Back are owner-draw (0x0061376B).
                BrowserInputResult::Cue(cue) => play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.shell_route,
                            &state.frontend.screen,
                        ),
                        &state.shell_rules,
                        &state.match_state.sim_runtime,
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    UiSound::from(cue).into(),
                ),
            }
        }
    }

    pub(crate) fn saved_game_key(state: &mut AppState, code: Option<KeyCode>, text: Option<&str>) {
        let results = if state.frontend.screen == GameScreen::MainMenu {
            state.saved_games.key(code, text)
        } else if let Some(browser) = state
            .match_state
            .match_presentation
            .saved_game_browser
            .as_mut()
        {
            saved_file_input::key(browser, code, text)
        } else {
            return;
        };
        Self::apply_saved_game_input(state, results);
    }

    /// One pointer message on the browser (`down`: `None` moves).
    fn saved_game_pointer(state: &mut AppState, down: Option<bool>) {
        let Some(mode) = state
            .match_state
            .match_presentation
            .saved_game_browser
            .as_ref()
            .map(|b| b.mode)
        else {
            return;
        };
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        );
        let Some(layout) = Self::saved_game_layout(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            rules,
            &state.settings,
            mode,
        ) else {
            return;
        };
        let extent = (layout.screen.w as u32, layout.screen.h as u32);
        let pointer = crate::app::frontend::skirmish_shell_render::in_game_shell_cursor(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &state.match_state,
            &state.settings,
        );
        let results = if state.frontend.screen == GameScreen::MainMenu {
            state.saved_games.pointer(&layout, extent, pointer, down)
        } else if let Some(browser) = state
            .match_state
            .match_presentation
            .saved_game_browser
            .as_mut()
        {
            saved_file_input::pointer(browser, &layout, extent, pointer, down)
        } else {
            return;
        };
        Self::apply_saved_game_input(state, results);
    }

    pub(crate) fn saved_game_mouse(state: &mut AppState, pressed: bool) {
        Self::saved_game_pointer(state, Some(pressed));
    }

    /// Each frame, and on a pointer move: the scroll repeat, a held thumb
    /// and the edit's scroll.
    pub(crate) fn update_saved_game_browser(state: &mut AppState, pointer_moved: bool) {
        if pointer_moved {
            Self::saved_game_pointer(state, None);
        }
        let Some(mode) = state
            .match_state
            .match_presentation
            .saved_game_browser
            .as_ref()
            .map(|b| b.mode)
        else {
            return;
        };
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            ),
            &state.shell_rules,
            &state.match_state.sim_runtime,
        );
        let Some(layout) = Self::saved_game_layout(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            rules,
            &state.settings,
            mode,
        ) else {
            return;
        };
        let extent = (layout.screen.w as u32, layout.screen.h as u32);
        let font = &state.renderer.bit_font;
        if let Some(browser) = state
            .match_state
            .match_presentation
            .saved_game_browser
            .as_mut()
        {
            saved_file_input::update(browser, &layout, extent, |text| font.text_width(text));
        }
    }
}
