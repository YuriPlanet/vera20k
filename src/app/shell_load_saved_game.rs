//! Single Player's Load Saved Game page: opened from Single Player; Back tears
//! it down and recreates Single Player.

use std::path::{Path, PathBuf};

use crate::app::frontend::frontend_owners::MainMenuOwner;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{ShellLayout, load_saved_game_layout};
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::persistence::SaveRepository;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::render::gpu::GpuContext;
use crate::rules::campaign_loading::CampaignScenarioNames;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::saved_file_input::BrowserInputResult;
use crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE;
use crate::ui::skirmish_shell::{SavedSeedBrowserState, SavedSeedMode};

/// Create the Load Saved Game page with scanned rows and return any UI cues
/// emitted by the opening hover pass.
#[must_use]
pub fn open_load_saved_game_page(
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    process_assets: &ProcessAssets,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    repository: &SaveRepository,
    saved_games: &mut SavedGamesPage,
) -> UiSounds {
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    let _ = super::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        settings,
    );
    let rows = crate::app::frontend::shell_layout::saved_browser_rows(
        &load_saved_game_layout(&renderer.gpu, saved_games, shell_layout).browser,
    );
    let browser = open_saved_game_rows(
        session_mode,
        campaign_names,
        strings,
        repository,
        SavedSeedMode::Load,
        rows,
        None,
    );
    saved_games.show_rows(browser);
    let results = load_saved_game_pointer(&renderer.gpu, shell_layout, input, saved_games, None);
    let mut sounds = UiSounds::default();
    for result in results {
        match result {
            BrowserInputResult::Cue(cue) => sounds.push(UiSound::from(cue)),
            _ => debug_assert!(
                false,
                "opening hover over Load Saved Game emitted non-cue result"
            ),
        }
    }
    let dialog = LOAD_SAVED_GAME_PAGE.dialog;
    super::shell_movies_credits::show_shell_page(
        chrome,
        dialogs,
        ShellRoute::LoadSavedGame,
        dialog,
    );
    sounds
}

/// Close Load Saved Game after Back's teardown and reopen Single Player.
pub fn commit_load_saved_game_back(
    saved_games: &mut SavedGamesPage,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    dialogs: &mut DialogController,
    repository: &SaveRepository,
) {
    saved_games.close();
    super::shell_main_menu::open_single_player_shell(chrome, main_menu, dialogs, repository);
}

fn load_saved_game_pointer(
    gpu: &GpuContext,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    saved_games: &mut SavedGamesPage,
    down: Option<bool>,
) -> Vec<BrowserInputResult<PathBuf>> {
    let layout = load_saved_game_layout(gpu, saved_games, shell_layout);
    let extent = (gpu.config().width, gpu.config().height);
    let pointer = input.cursor_px();
    saved_games.pointer(&layout.browser, extent, pointer, down)
}

#[must_use]
pub fn handle_load_saved_game_mouse(
    gpu: &GpuContext,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    saved_games: &mut SavedGamesPage,
    pressed: bool,
) -> Vec<BrowserInputResult<PathBuf>> {
    load_saved_game_pointer(gpu, shell_layout, input, saved_games, Some(pressed))
}

#[must_use]
pub fn handle_load_saved_game_mouse_move(
    gpu: &GpuContext,
    chrome: &mut ShellChromeOwner,
    shell_layout: &ShellLayout,
    input: &MatchInputState,
    saved_games: &mut SavedGamesPage,
) -> Vec<BrowserInputResult<PathBuf>> {
    let results = load_saved_game_pointer(gpu, shell_layout, input, saved_games, None);
    chrome.status_line_mut().repaint();
    results
}

/// The name edit and its error box get Escape before the shell menu.
pub fn load_saved_game_leaves_escape(
    load_saved_game: Option<&SavedSeedBrowserState<PathBuf>>,
) -> bool {
    load_saved_game
        .is_some_and(|browser| browser.prompt.is_none() && !browser.is_naming_conversion())
}

/// Scrollbar arrow repeat, each frame the page shows.
pub fn update_load_saved_game_scroll(
    renderer: &RendererState,
    saved_games: &mut SavedGamesPage,
    shell_layout: &ShellLayout,
) {
    let layout = load_saved_game_layout(&renderer.gpu, saved_games, shell_layout);
    let extent = (renderer.gpu.config().width, renderer.gpu.config().height);
    let font = &renderer.bit_font;
    saved_games.scroll(&layout.browser, extent, |text| font.text_width(text));
}

/// Finish a load initiated from the menu browser; failure reports an error and
/// keeps the current rows and selection.
pub fn finish_load_saved_game_from_menu(
    screen: &GameScreen,
    saved_games: &mut SavedGamesPage,
    menus: &mut crate::app::input::menus_state::MatchMenusState,
    strings: &Strings,
    path: &Path,
    result: Result<(), crate::app::persistence::PreparedLoadError>,
) {
    let Err(error) = result else {
        saved_games.close();
        return;
    };
    crate::app::shell_saved_games::report_saved_game_load_error(
        screen,
        saved_games,
        menus,
        strings,
        path,
        &error,
    );
}

/// Status help key of the control under the cursor.
pub fn load_saved_game_status_key(
    load_saved_game: Option<&SavedSeedBrowserState<PathBuf>>,
) -> Option<String> {
    (load_saved_game?.hovered_help()).map(str::to_owned)
}

/// Default description for a new save of the running match.
pub fn current_save_description(
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    strings: &Strings,
) -> String {
    crate::app::shell_saved_games::current_save_description(session_mode, campaign_names, strings)
}

/// Build rows for a saved-game browser, newest first.
pub fn open_saved_game_rows(
    session_mode: SessionMode,
    campaign_names: &CampaignScenarioNames,
    strings: &Strings,
    repository: &SaveRepository,
    mode: SavedSeedMode,
    visible_rows: usize,
    conversion_source: Option<PathBuf>,
) -> SavedSeedBrowserState<PathBuf> {
    crate::app::shell_saved_games::open_saved_game_rows(
        session_mode,
        campaign_names,
        strings,
        repository,
        mode,
        visible_rows,
        conversion_source,
    )
}

#[cfg(all(test, tests_app_frontend_pages))]
mod tests {
    use super::*;
    use crate::sim::snapshot::GameSnapshot;
    use crate::ui::skirmish_shell::SavedSeedBrowserState;

    #[test]
    fn an_older_supported_layout_is_loadable_and_remains_convertible() {
        let bytes = GameSnapshot::save_validated(
            &crate::sim::world::Simulation::new(),
            0,
            0,
            "Old campaign",
            0,
        );
        let mut header = GameSnapshot::read_header(&bytes).unwrap();
        header.layout = 0x8FD1_415D;
        header.build_version.clear();
        let path = PathBuf::from("older.bin");
        let open = |mode| {
            let entry = crate::app::persistence::SaveEntry {
                path: path.clone(),
                header: header.clone(),
            };
            SavedSeedBrowserState::open_rows(
                mode,
                vec![crate::app::shell_saved_games::saved_game_row(
                    entry,
                    5,
                    mode,
                    "(other version)",
                )],
                "Current".into(),
                "[EMPTY SLOT]".into(),
                9,
                4,
            )
        };
        let browser = open(SavedSeedMode::Load);
        let row = browser.selected_entry().expect("the old save is listed");
        assert_eq!(row.file_name.as_ref(), Some(&path));
        assert!(
            row.loadable,
            "Load upgrades a supported old layout directly"
        );
        assert!(
            row.migratable,
            "Convert stays available for an explicit copy"
        );
        assert_eq!(row.description.display_text(), "Old campaign");
        assert_eq!(row.list_description(), "Old campaign (v0.5.3)");
        assert!(browser.convert_enabled());
        let delete = open(SavedSeedMode::Delete);
        let row = delete.selected_entry().expect("the old save is listed");
        assert!(!row.loadable);
        assert_eq!(row.description.display_text(), "Old campaign");
        assert_eq!(row.list_description(), "Old campaign (v0.5.3)");
        assert!(
            open(SavedSeedMode::Save)
                .entries
                .iter()
                .all(|row| row.file_name.is_none()),
            "Save offers only the new slot"
        );
        let current = crate::app::persistence::SaveEntry {
            path: PathBuf::from("current.bin"),
            header: GameSnapshot::read_header(&bytes).unwrap(),
        };
        let current_row = crate::app::shell_saved_games::saved_game_row(
            current,
            5,
            SavedSeedMode::Save,
            "(other version)",
        );
        assert_eq!(current_row.description.display_text(), "Old campaign");
        assert_eq!(
            current_row.list_description(),
            format!("Old campaign (v{})", crate::util::version::GAME_VERSION)
        );
    }

    #[test]
    fn a_save_from_another_build_stays_listed_for_load_and_delete_but_not_loadable() {
        let bytes = GameSnapshot::save_validated(
            &crate::sim::world::Simulation::new(),
            0,
            0,
            "Old campaign",
            0,
        );
        let mut header = GameSnapshot::read_header(&bytes).unwrap();
        header.layout = 0;
        header.build_version.clear();
        let path = PathBuf::from("old.bin");
        let open = |mode| {
            let entry = crate::app::persistence::SaveEntry {
                path: path.clone(),
                header: header.clone(),
            };
            SavedSeedBrowserState::open_rows(
                mode,
                vec![crate::app::shell_saved_games::saved_game_row(
                    entry,
                    5,
                    mode,
                    "(other version)",
                )],
                "Current".into(),
                "[EMPTY SLOT]".into(),
                9,
                4,
            )
        };
        for mode in [SavedSeedMode::Load, SavedSeedMode::Delete] {
            let browser = open(mode);
            let row = browser.selected_entry().expect("the old save is listed");
            assert_eq!(row.file_name.as_ref(), Some(&path));
            assert!(!row.loadable);
            assert!(!row.migratable);
            assert_eq!(
                row.description.display_text(),
                "Old campaign (other version)"
            );
            assert_eq!(row.list_description(), "Old campaign (other version)");
        }
        assert!(
            open(SavedSeedMode::Save)
                .entries
                .iter()
                .all(|row| row.file_name.is_none()),
            "Save offers only the new slot"
        );
    }

    #[test]
    fn a_recorded_build_version_labels_a_save_even_for_an_unknown_layout() {
        let bytes = GameSnapshot::save_validated(
            &crate::sim::world::Simulation::new(),
            0,
            0,
            "Old campaign",
            0,
        );
        let mut header = GameSnapshot::read_header(&bytes).unwrap();
        header.layout = 0;
        header.build_version = "0.6.0-alpha".into();
        let row = crate::app::shell_saved_games::saved_game_row(
            crate::app::persistence::SaveEntry {
                path: PathBuf::from("future.bin"),
                header,
            },
            5,
            SavedSeedMode::Load,
            "(other version)",
        );
        assert!(!row.loadable);
        assert_eq!(
            row.list_description(),
            "Old campaign (other version) (v0.6.0-alpha)"
        );
    }
}
