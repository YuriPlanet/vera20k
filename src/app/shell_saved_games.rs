//! Saved-game browser state machine, layout, and prompt handling (`Layer::Menus`).
//!
//! Operates on disjoint lower-layer owners (`SavedGamesPage`, `MatchMenusState`,
//! `SaveRepository`, `Strings`) and emits plain [`SavedGameEffect`] values for
//! the host shell to execute save/load persistence and menu transitions.

use crate::app::PlatformState;
use crate::app::frontend::shell_layout::{
    ShellLayout, load_saved_game_layout_for_mode, saved_browser_prompt, saved_browser_rows,
};
use crate::app::input::in_game_shell_layout::{self, InGameShellGeometry, InGameShellSurface};
use crate::app::input::menus_state::MatchMenusState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::state::PreparedLoadError;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::strings::Strings;
use crate::map::rmg::SeedDescription;
use crate::render::gpu::GpuContext;
use crate::rules::campaign_loading::CampaignScenarioNames;
use crate::rules::error::RulesError;
use crate::rules::ruleset::RuleSet;
use crate::sim::snapshot::SnapshotError;
use crate::sim::snapshot::repository::{SaveEntry, SaveRepository};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::page::PageCue;
use crate::ui::shell::saved_file_input::{self, BrowserInputResult};
use crate::ui::skirmish_shell::{
    SavedSeedBrowserRow, SavedSeedBrowserState, SavedSeedLayout, SavedSeedMode, SavedSeedOutcome,
    SavedSeedPrompt, SavedSeedPromptPurpose,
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
    /// Save the running game; [`report_save_game_result`] takes the answer.
    WriteSaveGame {
        path: Option<PathBuf>,
        description: SeedDescription,
    },
    /// Work on the save folder, which [`run_file_work`] does.
    Files(SaveFileWork),
    RequestLoad(PathBuf),
}

/// Work on the save folder that the browser asks for. It is an effect so
/// that the cues before it play first.
#[derive(Debug)]
pub enum SaveFileWork {
    /// Show the saves again, with this one selected.
    ListSaves {
        select: PathBuf,
    },
    /// Show the slots a copy of this older save can go to.
    ListConversionSlots {
        source: PathBuf,
    },
    /// Copy an older save into a slot in the current format.
    Convert {
        source: PathBuf,
        description: SeedDescription,
        target_path: Option<PathBuf>,
    },
    Delete {
        file_name: PathBuf,
    },
}

/// One input of the open browser.
pub enum SavedGameInput<'a> {
    Key {
        code: Option<KeyCode>,
        text: Option<&'a str>,
    },
    /// A pointer message on the dialog over a running game (`None` moves).
    /// The main menu's page takes its own pointer and passes `Results`.
    InGamePointer(Option<bool>),
    /// What the browser's widgets already asked for.
    Results(Vec<BrowserInputResult<PathBuf>>),
    /// Android's BACK: leave, or go back to the list from a conversion's
    /// slots.
    Close,
}

/// The open browser: Load Saved Game's on the main menu, or the dialog's
/// over a running game.
pub enum ActiveBrowser<'a> {
    MainMenu(&'a mut SavedGamesPage),
    InGame(&'a mut MatchMenusState),
}

impl<'a> ActiveBrowser<'a> {
    pub fn on(
        screen: &GameScreen,
        saved_games: &'a mut SavedGamesPage,
        menus: &'a mut MatchMenusState,
    ) -> Self {
        if *screen == GameScreen::MainMenu {
            Self::MainMenu(saved_games)
        } else {
            Self::InGame(menus)
        }
    }

    fn state(&self) -> Option<&SavedSeedBrowserState<PathBuf>> {
        match self {
            Self::MainMenu(page) => page.browser(),
            Self::InGame(menus) => menus.saved_game_browser(),
        }
    }

    fn on_main_menu(&self) -> bool {
        matches!(self, Self::MainMenu(_))
    }

    fn show_prompt(
        &mut self,
        strings: &Strings,
        purpose: SavedSeedPromptPurpose<PathBuf>,
        body: String,
        confirm: bool,
    ) {
        let prompt = saved_browser_prompt(strings, purpose, body, confirm);
        match self {
            Self::MainMenu(page) => page.show_prompt(prompt),
            Self::InGame(menus) => {
                if let Some(browser) = menus.saved_game_browser_mut() {
                    browser.show_prompt(prompt);
                }
            }
        }
    }

    fn take_prompt(&mut self) -> Option<SavedSeedPrompt<PathBuf>> {
        match self {
            Self::MainMenu(page) => page.take_prompt(),
            Self::InGame(menus) => menus.saved_game_browser_mut()?.take_prompt(),
        }
    }

    fn focus_name(&mut self) {
        match self {
            Self::MainMenu(page) => page.focus_name(),
            Self::InGame(menus) => {
                if let Some(browser) = menus.saved_game_browser_mut() {
                    browser.focus_edit();
                }
            }
        }
    }

    fn remove_save(&mut self, file_name: &PathBuf, visible_rows: usize) {
        match self {
            Self::MainMenu(page) => page.remove_save(file_name, visible_rows),
            Self::InGame(menus) => {
                if let Some(browser) = menus.saved_game_browser_mut() {
                    browser.remove_entry(file_name, visible_rows);
                }
            }
        }
    }

    /// Show `browser`'s rows in place of the open ones.
    fn show_rows(
        &mut self,
        strings: &Strings,
        browser: SavedSeedBrowserState<PathBuf>,
        effects: &mut Vec<SavedGameEffect>,
    ) {
        match self {
            Self::MainMenu(page) => {
                let title = strings.text(browser.game_title_label().0);
                page.show_rows(browser);
                effects.push(SavedGameEffect::SetMainMenuTitle(title));
                effects.push(SavedGameEffect::RefreshMainMenuHover);
            }
            Self::InGame(menus) => menus.set_saved_game_browser(Some(browser)),
        }
    }

    /// Close the browser, or go back to the saves from a conversion's slots.
    fn close(&mut self, effects: &mut Vec<SavedGameEffect>) {
        let source = self
            .state()
            .and_then(|browser| browser.conversion_source())
            .cloned();
        effects.push(match (source, self) {
            (Some(select), _) => SavedGameEffect::Files(SaveFileWork::ListSaves { select }),
            (None, Self::MainMenu(_)) => SavedGameEffect::LeaveMainMenuLoadPage,
            (None, Self::InGame(menus)) => {
                menus.set_saved_game_browser(None);
                SavedGameEffect::CloseInGameToMenu
            }
        });
    }

    /// The effect that writes `description`'s save: a copy of the older save
    /// a conversion names, or the running game.
    fn write(&self, path: Option<PathBuf>, description: SeedDescription) -> SavedGameEffect {
        match self.state().and_then(|browser| browser.conversion_source()) {
            Some(source) => SavedGameEffect::Files(SaveFileWork::Convert {
                source: source.clone(),
                description,
                target_path: path,
            }),
            None => SavedGameEffect::WriteSaveGame { path, description },
        }
    }
}

/// Where the open browser draws, measured before its state is borrowed.
#[derive(Clone, Copy)]
pub enum BrowserPlace<'a> {
    MainMenu {
        gpu: &'a GpuContext,
        shell_layout: &'a ShellLayout,
    },
    /// The active-game shell and the pointer on it; nothing without its art.
    InGame(Option<InGameShellSurface>),
}

impl BrowserPlace<'_> {
    /// The rows a list in `mode` shows here.
    fn visible_rows(&self, mode: SavedSeedMode) -> usize {
        match *self {
            Self::MainMenu { gpu, shell_layout } => {
                let layout = load_saved_game_layout_for_mode(gpu, shell_layout, mode);
                saved_browser_rows(&layout.browser)
            }
            Self::InGame(surface) => surface.map_or(1, |surface| {
                saved_browser_rows(&in_game_layout(surface.shell, mode))
            }),
        }
    }
}

fn in_game_layout(shell: InGameShellGeometry, mode: SavedSeedMode) -> SavedSeedLayout {
    shell.place(|width, height, layout, button_size| {
        crate::ui::shell::saved_games::saved_game_layout(mode, width, height, layout, button_size)
    })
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
    Some(in_game_layout(shell, mode))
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
    let compatible = entry.header.is_compatible();
    let can_upgrade = SaveRepository::can_load_older(&entry.header);
    let loadable = compatible || (mode == SavedSeedMode::Load && can_upgrade);
    let migratable = mode == SavedSeedMode::Load && SaveRepository::can_migrate(&entry.header);
    let version_label = crate::sim::snapshot::migration::save_version_label(
        &entry.header,
        crate::util::version::GAME_VERSION,
    );
    let description = if compatible || can_upgrade {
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
        version_label,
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

/// Run one input on the open browser and return what the host does about
/// it, in order.
pub fn input(
    mut browser: ActiveBrowser<'_>,
    place: &BrowserPlace<'_>,
    repository: &SaveRepository,
    strings: &Strings,
    input: SavedGameInput<'_>,
) -> Vec<SavedGameEffect> {
    let mut effects = Vec::new();
    let results = match input {
        SavedGameInput::Key { code, text } => match &mut browser {
            ActiveBrowser::MainMenu(page) => page.key(code, text),
            ActiveBrowser::InGame(menus) => menus
                .saved_game_browser_mut()
                .map_or_else(Vec::new, |browser| {
                    saved_file_input::key(browser, code, text)
                }),
        },
        SavedGameInput::InGamePointer(down) => in_game_pointer(&mut browser, place, down),
        SavedGameInput::Results(results) => results,
        SavedGameInput::Close => {
            browser.close(&mut effects);
            return effects;
        }
    };
    for result in results {
        match result {
            BrowserInputResult::Outcome(outcome) => {
                apply_outcome(&mut browser, repository, strings, outcome, &mut effects);
            }
            BrowserInputResult::PromptAnswer(affirmative) => {
                answer_prompt(&mut browser, affirmative, &mut effects);
                if browser.on_main_menu() {
                    effects.push(SavedGameEffect::RefreshMainMenuHover);
                }
            }
            BrowserInputResult::Cue(cue) => effects.push(SavedGameEffect::PlayCue(cue)),
        }
    }
    effects
}

fn in_game_pointer(
    browser: &mut ActiveBrowser<'_>,
    place: &BrowserPlace<'_>,
    down: Option<bool>,
) -> Vec<BrowserInputResult<PathBuf>> {
    let (ActiveBrowser::InGame(menus), BrowserPlace::InGame(Some(surface))) = (browser, place)
    else {
        return Vec::new();
    };
    let Some(browser) = menus.saved_game_browser_mut() else {
        return Vec::new();
    };
    let layout = in_game_layout(surface.shell, browser.mode);
    let extent = (layout.screen.w as u32, layout.screen.h as u32);
    saved_file_input::pointer(browser, &layout, extent, surface.pointer, down)
}

fn apply_outcome(
    browser: &mut ActiveBrowser<'_>,
    repository: &SaveRepository,
    strings: &Strings,
    outcome: SavedSeedOutcome<PathBuf>,
    effects: &mut Vec<SavedGameEffect>,
) {
    match outcome {
        SavedSeedOutcome::Close => browser.close(effects),
        SavedSeedOutcome::Save {
            file_name,
            description,
        } => {
            if description.is_empty() {
                let body =
                    strings.label("TXT_MUSTENTER_DESCRIPTION", "You must enter a description!");
                let purpose = SavedSeedPromptPurpose::EmptyDescription;
                browser.show_prompt(strings, purpose, body, false);
            } else if let Some(file_name) = file_name.filter(|path| {
                browser
                    .state()
                    .is_some_and(|browser| browser.is_naming_conversion())
                    || repository.exists(path)
            }) {
                let body = strings.label("TXT_CONFIRM_SAVE", "Overwrite existing save game?");
                let purpose = SavedSeedPromptPurpose::Overwrite {
                    file_name,
                    description,
                };
                browser.show_prompt(strings, purpose, body, true);
            } else {
                effects.push(browser.write(None, description));
            }
        }
        SavedSeedOutcome::Load(path) => {
            let loadable = browser
                .state()
                .and_then(|browser| browser.selected_entry())
                .is_none_or(|row| row.loadable);
            if loadable {
                effects.push(SavedGameEffect::RequestLoad(path));
            } else {
                let body = crate::i18n::tr("VERA:SaveFromOtherVersionText");
                browser.show_prompt(strings, SavedSeedPromptPurpose::Error, body, false);
            }
        }
        SavedSeedOutcome::OpenReplays => {
            if browser.on_main_menu() {
                effects.push(SavedGameEffect::OpenReplays);
            }
        }
        SavedSeedOutcome::BeginConvert(source) => {
            effects.push(SavedGameEffect::Files(SaveFileWork::ListConversionSlots {
                source,
            }))
        }
        SavedSeedOutcome::Delete(file_name) => {
            let prefix = strings.label("TXT_DELETE_FILE_QUERY", "Delete this file?");
            let Some(entry) = browser.state().and_then(|browser| {
                browser
                    .entries
                    .iter()
                    .find(|row| row.file_name.as_ref() == Some(&file_name))
            }) else {
                return;
            };
            let mut description = entry.list_description();
            if description.is_empty()
                && let Some(name) = file_name.file_name()
            {
                description = name.to_string_lossy().into_owned();
            }
            browser.show_prompt(
                strings,
                SavedSeedPromptPurpose::Delete { file_name },
                format!("{prefix}\n\n{description}"),
                true,
            );
        }
    }
}

fn answer_prompt(
    browser: &mut ActiveBrowser<'_>,
    affirmative: bool,
    effects: &mut Vec<SavedGameEffect>,
) {
    let Some(prompt) = browser.take_prompt() else {
        return;
    };
    match prompt.purpose {
        SavedSeedPromptPurpose::EmptyDescription => browser.focus_name(),
        SavedSeedPromptPurpose::Saved => browser.close(effects),
        SavedSeedPromptPurpose::Overwrite {
            file_name,
            description,
        } if affirmative => effects.push(browser.write(Some(file_name), description)),
        SavedSeedPromptPurpose::Delete { file_name } if affirmative => {
            effects.push(SavedGameEffect::Files(SaveFileWork::Delete { file_name }));
        }
        _ => {}
    }
}

/// Do `work` on the save folder for the open browser and return what
/// follows, in order.
pub fn run_file_work(
    mut browser: ActiveBrowser<'_>,
    place: &BrowserPlace<'_>,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    repository: &SaveRepository,
    strings: &Strings,
    work: SaveFileWork,
) -> Vec<SavedGameEffect> {
    let mut effects = Vec::new();
    let list = |mode, conversion_source| {
        open_saved_game_rows(
            session_mode,
            campaign_names,
            strings,
            repository,
            mode,
            place.visible_rows(mode),
            conversion_source,
        )
    };
    match work {
        SaveFileWork::ListSaves { select } => {
            let mut listed = list(SavedSeedMode::Load, None);
            listed.select_file(&select, place.visible_rows(SavedSeedMode::Load));
            browser.show_rows(strings, listed, &mut effects);
        }
        SaveFileWork::ListConversionSlots { source } => {
            let listed = list(SavedSeedMode::Save, Some(source));
            browser.show_rows(strings, listed, &mut effects);
        }
        SaveFileWork::Convert {
            source,
            description,
            target_path,
        } => match repository.migrate_to_slot(
            &source,
            &description.display_text(),
            target_path.as_deref(),
        ) {
            Ok(select) => effects.push(SavedGameEffect::Files(SaveFileWork::ListSaves { select })),
            Err(error) => {
                log::warn!("Convert save {}: {error}", source.display());
                let body = crate::i18n::tr(error.message_key());
                browser.show_prompt(strings, SavedSeedPromptPurpose::Error, body, false);
            }
        },
        SaveFileWork::Delete { file_name } => {
            if let Err(error) = repository.delete(&file_name) {
                log::warn!("Delete browser: {}: {error}", file_name.display());
                if browser.on_main_menu() && error.kind() != std::io::ErrorKind::NotFound {
                    let label = strings.label("GUI:Delete", "Delete");
                    let body = format!("{label}\n\n{error}");
                    browser.show_prompt(strings, SavedSeedPromptPurpose::Error, body, false);
                    return effects;
                }
            }
            let mode = browser
                .state()
                .map_or(SavedSeedMode::Delete, |browser| browser.mode);
            browser.remove_save(&file_name, place.visible_rows(mode));
            if browser
                .state()
                .is_some_and(|browser| browser.entries.is_empty())
            {
                browser.close(&mut effects);
            }
        }
    }
    effects
}

/// Show the Saved confirmation or Save Error prompt after the host's
/// `save_game` call finishes.
pub fn report_save_game_result(
    mut browser: ActiveBrowser<'_>,
    strings: &Strings,
    result: Result<(), &str>,
) {
    let (purpose, body) = match result {
        Ok(()) => (
            SavedSeedPromptPurpose::Saved,
            strings.label("TXT_GAME_WAS_SAVED", "The game was saved."),
        ),
        Err(error) => {
            log::warn!("Save browser: {error}");
            (
                SavedSeedPromptPurpose::Error,
                strings.label("TXT_ERROR_SAVING_GAME", "Error saving game."),
            )
        }
    };
    browser.show_prompt(strings, purpose, body, false);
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
    let title = strings.label("TXT_ERROR_LOADING_GAME", "Error loading game.");
    let body = format!("{title}\n\n{}", load_error_reason(error));
    ActiveBrowser::on(screen, saved_games, menus).show_prompt(
        strings,
        SavedSeedPromptPurpose::Error,
        body,
        false,
    );
}

/// Why a saved game did not load, for the box: what the player can change
/// back where that is known, else the error the log has. gamemd's box gives
/// no reason.
fn load_error_reason(error: &PreparedLoadError) -> String {
    let key = match error {
        PreparedLoadError::Rules(RulesError::SavedAresMismatch { saved_with_ares }) => {
            if *saved_with_ares {
                "VERA:SaveUsedAres"
            } else {
                "VERA:SaveUsedNoAres"
            }
        }
        PreparedLoadError::Snapshot(
            SnapshotError::RulesMismatch { .. } | SnapshotError::ArtMismatch,
        ) => "VERA:SaveUsedOtherRules",
        PreparedLoadError::Snapshot(
            SnapshotError::EnvelopeVersionMismatch { .. } | SnapshotError::LayoutMismatch { .. },
        ) => "VERA:SaveFromOtherVersionText",
        PreparedLoadError::Resources(detail) => return detail.clone(),
        other => return other.to_string(),
    };
    crate::i18n::tr(key)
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

#[cfg(all(test, tests_app_menus))]
mod tests {
    use super::*;

    /// A save refused for something the player changed says what to change
    /// back; any other failure shows the error the log has.
    #[test]
    fn a_refused_save_says_why() {
        let ares = |saved_with_ares| {
            PreparedLoadError::Rules(RulesError::SavedAresMismatch { saved_with_ares })
        };
        let rules = SnapshotError::RulesMismatch {
            expected: 1,
            found: 2,
        };
        for (error, key) in [
            (ares(true), "VERA:SaveUsedAres"),
            (ares(false), "VERA:SaveUsedNoAres"),
            (rules.into(), "VERA:SaveUsedOtherRules"),
            (SnapshotError::ArtMismatch.into(), "VERA:SaveUsedOtherRules"),
        ] {
            assert_eq!(load_error_reason(&error), crate::i18n::tr(key), "{error}");
        }
        let resources = PreparedLoadError::Resources("cannot load theater SNOW".into());
        assert_eq!(load_error_reason(&resources), "cannot load theater SNOW");
        let view = PreparedLoadError::TacticalView("no cell".into());
        assert_eq!(load_error_reason(&view), view.to_string());
    }
}
