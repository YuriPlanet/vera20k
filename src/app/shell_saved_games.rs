//! Saved-game browser state machine, layout, and prompt handling (`Layer::Menus`).
//!
//! Operates on disjoint lower-layer owners (`SavedGamesPage`, `MatchMenusState`,
//! `SaveRepository`, `Strings`) and emits plain [`SavedGameEffect`] values for
//! the host shell to execute save/load persistence and menu transitions.

use crate::app::PlatformState;
use crate::app::frontend::shell_layout::{
    ShellLayout, load_saved_game_layout_for_mode, saved_browser_prompt, saved_browser_rows,
};
use crate::app::input::in_game_shell_layout;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::state::PreparedLoadError;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::strings::Strings;
use crate::map::rmg::SeedDescription;
use crate::rules::campaign_loading::CampaignScenarioNames;
use crate::rules::ruleset::RuleSet;
use crate::sim::snapshot::repository::{SaveEntry, SaveRepository};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::page::PageCue;
use crate::ui::shell::saved_file_input::{self, BrowserInputResult};
use crate::ui::skirmish_shell::{
    SavedSeedBrowserRow, SavedSeedBrowserState, SavedSeedLayout, SavedSeedMode, SavedSeedOutcome,
    SavedSeedPromptPurpose,
};
use std::path::{Path, PathBuf};
use winit::keyboard::KeyCode;

/// Host side effects emitted by saved-game browser input and transactions.
#[derive(Debug)]
pub enum SavedGameEffect {
    PlayCue(PageCue),
    SetMainMenuTitle(String),
    RefreshMainMenuHover,
    LeaveMainMenuLoadPage,
    OpenReplays,
    CloseInGameToMenu,
    WriteSaveGame {
        path: Option<PathBuf>,
        description: SeedDescription,
    },
    ConvertSaveGame {
        source: PathBuf,
        description: SeedDescription,
        target_path: Option<PathBuf>,
    },
    DeleteSaveGame {
        file_name: PathBuf,
    },
    RequestLoad(PathBuf),
}

/// Active-game saved-game browser layout over the in-game shell.
pub fn saved_game_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
    mode: SavedSeedMode,
) -> Option<SavedSeedLayout> {
    let shell = in_game_shell_layout::current_in_game_shell_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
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

/// Default save description for the current session (campaign mission title or
/// localized "Skirmish Game").
pub fn current_save_description(
    mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    strings: &Strings,
) -> String {
    if mode == SessionMode::Campaign {
        campaign_names.save_title()
    } else {
        strings.label("GUI:SkirmishGame", "Skirmish Game")
    }
}

/// Build the saved-game browser state from every readable save in `repository`,
/// newest first.
pub fn open_saved_game_rows(
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    strings: &Strings,
    repository: &SaveRepository,
    mode: SavedSeedMode,
    visible_rows: usize,
    conversion_source: Option<PathBuf>,
) -> SavedSeedBrowserState<PathBuf> {
    let other_version = crate::i18n::tr("VERA:SaveFromOtherVersion");
    let mut description = if conversion_source.is_some() {
        String::new()
    } else {
        current_save_description(session_mode, campaign_names, strings)
    };
    let entries = repository
        .browser_entries()
        .into_iter()
        .map(|(entry, last_write_time)| {
            if conversion_source.as_ref() == Some(&entry.path) {
                description = entry.header.description.clone();
            }
            let mut row = saved_game_row(entry, last_write_time, mode, &other_version);
            // The conversion chooser lists older saves as read-only alongside writable slots.
            row.visible |= conversion_source.is_some();
            row
        })
        .collect();
    let empty = strings.label("TXT_EMPTY_SLOT", "[EMPTY SLOT]");
    let mut browser = SavedSeedBrowserState::open_rows(
        mode,
        entries,
        description.into(),
        empty.into(),
        crate::map::rmg::saved_seeds::new_slot_file_time(crate::util::time::SystemTime::now()),
        visible_rows,
    );
    if let Some(source) = conversion_source {
        browser.set_conversion_source(source, visible_rows);
    }
    browser
}

pub fn saved_game_row(
    entry: SaveEntry,
    last_write_time: u64,
    mode: SavedSeedMode,
    other_version: &str,
) -> SavedSeedBrowserRow<PathBuf> {
    let loadable = entry.header.is_compatible();
    let migratable = mode == SavedSeedMode::Load && SaveRepository::can_migrate(&entry.header);
    let description = if loadable {
        entry.header.description
    } else {
        format!("{} {other_version}", entry.header.description)
    };
    SavedSeedBrowserRow {
        visible: loadable || mode != SavedSeedMode::Save,
        loadable,
        migratable,
        file_name: Some(entry.path),
        description: description.into(),
        last_write_time,
    }
}

/// Prepare and install the in-game saved-game browser on `menus`. Returns
/// `true` when the browser was opened and the host should enter
/// `InGameMenuState::SavedGame(mode)`.
pub fn open_in_game_browser(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    strings: &Strings,
    repository: &SaveRepository,
    settings: &RetailOptionsProfile,
    mode: SavedSeedMode,
) -> bool {
    let Some(layout) = saved_game_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        mode,
    ) else {
        return false;
    };
    let mut browser = open_saved_game_rows(
        session_mode,
        campaign_names,
        strings,
        repository,
        mode,
        saved_browser_rows(&layout),
        None,
    );
    browser.statics = true;
    menus.set_saved_game_browser(Some(browser));
    true
}

fn active_browser<'a>(
    screen: &GameScreen,
    saved_games: &'a SavedGamesPage,
    menus: &'a MatchMenusState,
) -> Option<&'a SavedSeedBrowserState<PathBuf>> {
    if *screen == GameScreen::MainMenu {
        saved_games.browser()
    } else {
        menus.saved_game_browser()
    }
}

fn browser_rows(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    menus: &MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
    mode: SavedSeedMode,
) -> usize {
    if *screen == GameScreen::MainMenu {
        let layout = load_saved_game_layout_for_mode(&renderer.gpu, shell_layout, mode);
        saved_browser_rows(&layout.browser)
    } else {
        saved_game_layout(
            platform,
            renderer,
            screen,
            sim_runtime,
            presentation,
            menus,
            rules,
            settings,
            mode,
        )
        .as_ref()
        .map_or(1, saved_browser_rows)
    }
}

fn replace_browser(
    screen: &GameScreen,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    strings: &Strings,
    browser: SavedSeedBrowserState<PathBuf>,
    effects: &mut Vec<SavedGameEffect>,
) {
    if *screen == GameScreen::MainMenu {
        let title = strings.text(browser.game_title_label().0);
        saved_games.show_rows(browser);
        effects.push(SavedGameEffect::SetMainMenuTitle(title));
        effects.push(SavedGameEffect::RefreshMainMenuHover);
    } else {
        menus.set_saved_game_browser(Some(browser));
    }
}

fn return_to_saved_game_list(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    selection: PathBuf,
    effects: &mut Vec<SavedGameEffect>,
) {
    let rows = browser_rows(
        platform,
        renderer,
        screen,
        shell_layout,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        SavedSeedMode::Load,
    );
    let mut browser = open_saved_game_rows(
        session_mode,
        campaign_names,
        strings,
        repository,
        SavedSeedMode::Load,
        rows,
        None,
    );
    browser.select_file(&selection, rows);
    replace_browser(screen, saved_games, menus, strings, browser, effects);
}

/// Close the active saved-game browser (or exit conversion naming back to the
/// load list), emitting host navigation effects.
pub fn close_saved_game_browser(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) -> Vec<SavedGameEffect> {
    let mut effects = Vec::new();
    close_saved_game_browser_into(
        platform,
        renderer,
        screen,
        shell_layout,
        session_mode,
        campaign_names,
        sim_runtime,
        presentation,
        saved_games,
        menus,
        repository,
        rules,
        strings,
        settings,
        &mut effects,
    );
    effects
}

fn close_saved_game_browser_into(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    effects: &mut Vec<SavedGameEffect>,
) {
    if let Some(source) = active_browser(screen, saved_games, menus)
        .and_then(|b| b.conversion_source())
        .cloned()
    {
        return_to_saved_game_list(
            platform,
            renderer,
            screen,
            shell_layout,
            session_mode,
            campaign_names,
            sim_runtime,
            presentation,
            saved_games,
            menus,
            repository,
            rules,
            strings,
            settings,
            source,
            effects,
        );
    } else if *screen == GameScreen::MainMenu {
        effects.push(SavedGameEffect::LeaveMainMenuLoadPage);
    } else {
        menus.set_saved_game_browser(None);
        effects.push(SavedGameEffect::CloseInGameToMenu);
    }
}

pub fn show_saved_game_prompt(
    screen: &GameScreen,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    strings: &Strings,
    purpose: SavedSeedPromptPurpose<PathBuf>,
    body: String,
    confirm: bool,
) {
    let prompt = saved_browser_prompt(strings, purpose, body, confirm);
    if *screen == GameScreen::MainMenu {
        saved_games.show_prompt(prompt);
    } else if let Some(browser) = menus.saved_game_browser_mut() {
        browser.show_prompt(prompt);
    }
}

/// Show the Saved confirmation or Save Error prompt after a host `save_game`
/// call finishes.
pub fn report_save_game_result(
    screen: &GameScreen,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    strings: &Strings,
    result: Result<(), &str>,
) {
    match result {
        Ok(()) => {
            let body = strings.label("TXT_GAME_WAS_SAVED", "The game was saved.");
            show_saved_game_prompt(
                screen,
                saved_games,
                menus,
                strings,
                SavedSeedPromptPurpose::Saved,
                body,
                false,
            );
        }
        Err(error) => {
            log::warn!("Save browser: {error}");
            let body = strings.label("TXT_ERROR_SAVING_GAME", "Error saving game.");
            show_saved_game_prompt(
                screen,
                saved_games,
                menus,
                strings,
                SavedSeedPromptPurpose::Error,
                body,
                false,
            );
        }
    }
}

/// Apply the result of a host save conversion (`SaveRepository::migrate_to_slot`),
/// returning to the Load list with the migrated file selected or showing an error prompt.
pub fn report_convert_save_result(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    source: &Path,
    result: Result<PathBuf, crate::sim::snapshot::repository::SaveMigrationError>,
) -> Vec<SavedGameEffect> {
    let mut effects = Vec::new();
    match result {
        Ok(output) => return_to_saved_game_list(
            platform,
            renderer,
            screen,
            shell_layout,
            session_mode,
            campaign_names,
            sim_runtime,
            presentation,
            saved_games,
            menus,
            repository,
            rules,
            strings,
            settings,
            output,
            &mut effects,
        ),
        Err(error) => {
            log::warn!("Convert save {}: {error}", source.display());
            show_saved_game_prompt(
                screen,
                saved_games,
                menus,
                strings,
                SavedSeedPromptPurpose::Error,
                crate::i18n::tr(error.message_key()),
                false,
            );
        }
    }
    effects
}

/// Apply the result of a host save deletion (`SaveRepository::delete`),
/// removing the row (and closing the browser if empty) or showing an error prompt.
pub fn report_delete_save_result(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    file_name: &PathBuf,
    result: std::io::Result<()>,
) -> Vec<SavedGameEffect> {
    let mut effects = Vec::new();
    if let Err(error) = result {
        log::warn!("Delete browser: {}: {error}", file_name.display());
        if *screen == GameScreen::MainMenu && error.kind() != std::io::ErrorKind::NotFound {
            let label = strings.label("GUI:Delete", "Delete");
            show_saved_game_prompt(
                screen,
                saved_games,
                menus,
                strings,
                SavedSeedPromptPurpose::Error,
                format!("{label}\n\n{error}"),
                false,
            );
            return effects;
        }
    }
    let mode = active_browser(screen, saved_games, menus)
        .map_or(SavedSeedMode::Delete, |browser| browser.mode);
    let rows = browser_rows(
        platform,
        renderer,
        screen,
        shell_layout,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        mode,
    );
    if *screen == GameScreen::MainMenu {
        saved_games.remove_save(file_name, rows);
    } else if let Some(browser) = menus.saved_game_browser_mut() {
        browser.remove_entry(file_name, rows);
    }
    let empty = active_browser(screen, saved_games, menus)
        .is_some_and(|browser| browser.entries.is_empty());
    if empty {
        close_saved_game_browser_into(
            platform,
            renderer,
            screen,
            shell_layout,
            session_mode,
            campaign_names,
            sim_runtime,
            presentation,
            saved_games,
            menus,
            repository,
            rules,
            strings,
            settings,
            &mut effects,
        );
    }
    effects
}

fn finish_saved_game_write(
    screen: &GameScreen,
    saved_games: &SavedGamesPage,
    menus: &MatchMenusState,
    path: Option<PathBuf>,
    description: SeedDescription,
    effects: &mut Vec<SavedGameEffect>,
) {
    if let Some(source) = active_browser(screen, saved_games, menus)
        .and_then(|b| b.conversion_source())
        .cloned()
    {
        effects.push(SavedGameEffect::ConvertSaveGame {
            source,
            description,
            target_path: path,
        });
        return;
    }
    effects.push(SavedGameEffect::WriteSaveGame { path, description });
}

fn resolve_saved_game_prompt(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    affirmative: bool,
    effects: &mut Vec<SavedGameEffect>,
) {
    let prompt = if *screen == GameScreen::MainMenu {
        saved_games.take_prompt()
    } else {
        menus
            .saved_game_browser_mut()
            .and_then(|browser| browser.take_prompt())
    };
    let Some(prompt) = prompt else {
        return;
    };
    match prompt.purpose {
        SavedSeedPromptPurpose::EmptyDescription => {
            if *screen == GameScreen::MainMenu {
                saved_games.focus_name();
            } else if let Some(browser) = menus.saved_game_browser_mut() {
                browser.focus_edit();
            }
        }
        SavedSeedPromptPurpose::Saved => close_saved_game_browser_into(
            platform,
            renderer,
            screen,
            shell_layout,
            session_mode,
            campaign_names,
            sim_runtime,
            presentation,
            saved_games,
            menus,
            repository,
            rules,
            strings,
            settings,
            effects,
        ),
        SavedSeedPromptPurpose::Overwrite {
            file_name,
            description,
        } if affirmative => finish_saved_game_write(
            screen,
            saved_games,
            menus,
            Some(file_name),
            description,
            effects,
        ),
        SavedSeedPromptPurpose::Delete { file_name } if affirmative => {
            effects.push(SavedGameEffect::DeleteSaveGame { file_name });
        }
        _ => {}
    }
}

fn apply_saved_game_outcome(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    outcome: SavedSeedOutcome<PathBuf>,
    effects: &mut Vec<SavedGameEffect>,
) {
    match outcome {
        SavedSeedOutcome::Close => close_saved_game_browser_into(
            platform,
            renderer,
            screen,
            shell_layout,
            session_mode,
            campaign_names,
            sim_runtime,
            presentation,
            saved_games,
            menus,
            repository,
            rules,
            strings,
            settings,
            effects,
        ),
        SavedSeedOutcome::Save {
            file_name,
            description,
        } => {
            if description.is_empty() {
                let body =
                    strings.label("TXT_MUSTENTER_DESCRIPTION", "You must enter a description!");
                show_saved_game_prompt(
                    screen,
                    saved_games,
                    menus,
                    strings,
                    SavedSeedPromptPurpose::EmptyDescription,
                    body,
                    false,
                );
            } else if let Some(file_name) = file_name.filter(|path| {
                active_browser(screen, saved_games, menus)
                    .is_some_and(|b| b.is_naming_conversion())
                    || repository.exists(path)
            }) {
                let body = strings.label("TXT_CONFIRM_SAVE", "Overwrite existing save game?");
                show_saved_game_prompt(
                    screen,
                    saved_games,
                    menus,
                    strings,
                    SavedSeedPromptPurpose::Overwrite {
                        file_name,
                        description,
                    },
                    body,
                    true,
                );
            } else {
                finish_saved_game_write(
                    screen,
                    saved_games,
                    menus,
                    None,
                    description,
                    effects,
                );
            }
        }
        SavedSeedOutcome::Load(path) => {
            let loadable = active_browser(screen, saved_games, menus)
                .and_then(|browser| browser.selected_entry())
                .is_none_or(|row| row.loadable);
            if loadable {
                effects.push(SavedGameEffect::RequestLoad(path));
            } else {
                show_saved_game_prompt(
                    screen,
                    saved_games,
                    menus,
                    strings,
                    SavedSeedPromptPurpose::Error,
                    crate::i18n::tr("VERA:SaveFromOtherVersionText"),
                    false,
                );
            }
        }
        SavedSeedOutcome::OpenReplays => {
            if *screen == GameScreen::MainMenu {
                effects.push(SavedGameEffect::OpenReplays);
            }
        }
        SavedSeedOutcome::BeginConvert(source) => {
            let rows = browser_rows(
                platform,
                renderer,
                screen,
                shell_layout,
                sim_runtime,
                presentation,
                menus,
                rules,
                settings,
                SavedSeedMode::Save,
            );
            let browser = open_saved_game_rows(
                session_mode,
                campaign_names,
                strings,
                repository,
                SavedSeedMode::Save,
                rows,
                Some(source),
            );
            replace_browser(screen, saved_games, menus, strings, browser, effects);
        }
        SavedSeedOutcome::Delete(file_name) => {
            let prefix = strings.label("TXT_DELETE_FILE_QUERY", "Delete this file?");
            let Some(entry) = active_browser(screen, saved_games, menus).and_then(|browser| {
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
            show_saved_game_prompt(
                screen,
                saved_games,
                menus,
                strings,
                SavedSeedPromptPurpose::Delete { file_name },
                format!("{prefix}\n\n{description}"),
                true,
            );
        }
    }
}

/// Complete a saved-game load attempt: clear the browser on success (returning
/// `true` so the host closes the in-game menu) or show the error prompt.
pub fn finish_saved_game_load(
    screen: &GameScreen,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    strings: &Strings,
    path: &Path,
    result: Result<(), PreparedLoadError>,
) -> bool {
    match result {
        Ok(()) => {
            menus.set_saved_game_browser(None);
            true
        }
        Err(error) => {
            report_saved_game_load_error(screen, saved_games, menus, strings, path, &error);
            false
        }
    }
}

pub fn report_saved_game_load_error(
    screen: &GameScreen,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    strings: &Strings,
    path: &Path,
    error: &PreparedLoadError,
) {
    log::warn!("Load Saved Game: {}: {error}", path.display());
    let mut body = strings.label("TXT_ERROR_LOADING_GAME", "Error loading game.");
    if let PreparedLoadError::Resources(detail) = error {
        body.push_str("\n\n");
        body.push_str(detail);
    }
    show_saved_game_prompt(
        screen,
        saved_games,
        menus,
        strings,
        SavedSeedPromptPurpose::Error,
        body,
        false,
    );
}

/// Apply `results` from the saved-game browser widgets and return host effects.
pub fn apply_saved_game_input(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    results: Vec<BrowserInputResult<PathBuf>>,
) -> Vec<SavedGameEffect> {
    let mut effects = Vec::new();
    for result in results {
        match result {
            BrowserInputResult::Outcome(outcome) => apply_saved_game_outcome(
                platform,
                renderer,
                screen,
                shell_layout,
                session_mode,
                campaign_names,
                sim_runtime,
                presentation,
                saved_games,
                menus,
                repository,
                rules,
                strings,
                settings,
                outcome,
                &mut effects,
            ),
            BrowserInputResult::PromptAnswer(answer) => {
                resolve_saved_game_prompt(
                    platform,
                    renderer,
                    screen,
                    shell_layout,
                    session_mode,
                    campaign_names,
                    sim_runtime,
                    presentation,
                    saved_games,
                    menus,
                    repository,
                    rules,
                    strings,
                    settings,
                    answer,
                    &mut effects,
                );
                if *screen == GameScreen::MainMenu {
                    effects.push(SavedGameEffect::RefreshMainMenuHover);
                }
            }
            BrowserInputResult::Cue(cue) => effects.push(SavedGameEffect::PlayCue(cue)),
        }
    }
    effects
}

/// Route a keyboard event to the active saved-game browser and return host effects.
pub fn saved_game_key(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    code: Option<KeyCode>,
    text: Option<&str>,
) -> Vec<SavedGameEffect> {
    let results = if *screen == GameScreen::MainMenu {
        saved_games.key(code, text)
    } else if let Some(browser) = menus.saved_game_browser_mut() {
        saved_file_input::key(browser, code, text)
    } else {
        return Vec::new();
    };
    apply_saved_game_input(
        platform,
        renderer,
        screen,
        shell_layout,
        session_mode,
        campaign_names,
        sim_runtime,
        presentation,
        saved_games,
        menus,
        repository,
        rules,
        strings,
        settings,
        results,
    )
}

/// Route one pointer message (`down`: `None` for move) to the in-game saved-game
/// browser and return host effects.
pub fn saved_game_pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    shell_layout: &ShellLayout,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &MatchPresentationState,
    saved_games: &mut SavedGamesPage,
    menus: &mut MatchMenusState,
    repository: &SaveRepository,
    rules: Option<&RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    down: Option<bool>,
) -> Vec<SavedGameEffect> {
    let Some(mode) = menus.saved_game_browser().map(|b| b.mode) else {
        return Vec::new();
    };
    let Some(layout) = saved_game_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        mode,
    ) else {
        return Vec::new();
    };
    let extent = (layout.screen.w as u32, layout.screen.h as u32);
    let pointer = in_game_shell_layout::in_game_shell_cursor(
        platform,
        renderer,
        screen,
        input,
        presentation,
        settings,
    );
    let results = if *screen == GameScreen::MainMenu {
        saved_games.pointer(&layout, extent, pointer, down)
    } else if let Some(browser) = menus.saved_game_browser_mut() {
        saved_file_input::pointer(browser, &layout, extent, pointer, down)
    } else {
        return Vec::new();
    };
    apply_saved_game_input(
        platform,
        renderer,
        screen,
        shell_layout,
        session_mode,
        campaign_names,
        sim_runtime,
        presentation,
        saved_games,
        menus,
        repository,
        rules,
        strings,
        settings,
        results,
    )
}

/// Update in-game saved-game browser scroll repeat, thumb drag, and edit scroll.
pub fn update_in_game_browser(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &MatchPresentationState,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) {
    let Some(mode) = menus.saved_game_browser().map(|b| b.mode) else {
        return;
    };
    let Some(layout) = saved_game_layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        mode,
    ) else {
        return;
    };
    let extent = (layout.screen.w as u32, layout.screen.h as u32);
    let font = &renderer.bit_font;
    if let Some(browser) = menus.saved_game_browser_mut() {
        saved_file_input::update(browser, &layout, extent, |text| font.text_width(text));
    }
}
