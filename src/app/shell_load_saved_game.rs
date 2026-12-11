//! Single Player's Load Saved Game: dialog `0xB7` in Load mode, opened by
//! `Main__PrepareSession` state 9 (`0x0052E0BE`) after `0x100`'s teardown.
//! The shared saved-game loop `0x00558DD0` owns it; outside a suspended game
//! it is a family page (right panel, heading, status line, slides). Back
//! (result 2) tears it down and state 1 recreates Single Player.

use std::path::{Path, PathBuf};

use super::App;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_layout::load_saved_game_layout;
use crate::app::frontend::state::FrontendState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::SaveRepository;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::render::gpu::GpuContext;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::saved_file_input::BrowserInputResult;
use crate::ui::shell::saved_games::LOAD_SAVED_GAME_PAGE;
use crate::ui::skirmish_shell::{SavedSeedBrowserState, SavedSeedMode};

impl App {
    /// State 9: creates the Load Saved Game page with scanned rows and enables
    /// Load from the row count. Returns the UI cues emitted by the opening hover
    /// pass for the caller to play.
    #[must_use]
    pub(super) fn open_load_saved_game_page(
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        strings: &Strings,
        settings: &RetailOptionsProfile,
        repository: &SaveRepository,
        saved_games: &mut SavedGamesPage,
    ) -> UiSounds {
        Self::destroy_current_shell_dialog(frontend, dialogs);
        // The error message box paints from the skirmish chrome atlas.
        let _ = Self::ensure_skirmish_shell_chrome(renderer, shell_art, process_assets, settings);
        let rows = super::shell_saved_seeds::saved_browser_rows(
            &load_saved_game_layout(&renderer.gpu, saved_games, shell_layout).browser,
        );
        let browser = Self::open_saved_game_rows(
            match_state,
            strings,
            repository,
            SavedSeedMode::Load,
            rows,
            None,
        );
        saved_games.show_rows(browser);
        // The status help is the cursor's from the first frame; hover over a
        // fresh browser emits cues only.
        let results = Self::load_saved_game_pointer(
            &renderer.gpu,
            shell_layout,
            &match_state.input,
            saved_games,
            None,
        );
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
        Self::show_shell_page(frontend, dialogs, ShellRoute::LoadSavedGame, dialog);
        sounds
    }

    /// Back's teardown has run: state 9 returns false and state 1 recreates
    /// Single Player (`0x0052E0F9`).
    pub(super) fn commit_load_saved_game_back(
        saved_games: &mut SavedGamesPage,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        repository: &SaveRepository,
    ) {
        saved_games.close();
        Self::open_single_player_shell(frontend, dialogs, repository);
    }

    /// One pointer message on the page (`down`: `None` moves), and what it
    /// asks of the saved-game loop.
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

    /// A press or release on the page, and what it asks of the saved-game
    /// loop, for the caller to apply.
    #[must_use]
    pub(super) fn handle_load_saved_game_mouse(
        gpu: &GpuContext,
        shell_layout: &ShellLayout,
        input: &MatchInputState,
        saved_games: &mut SavedGamesPage,
        pressed: bool,
    ) -> Vec<BrowserInputResult<PathBuf>> {
        Self::load_saved_game_pointer(gpu, shell_layout, input, saved_games, Some(pressed))
    }

    /// A pointer move on the page, and what it asks of the saved-game loop,
    /// for the caller to apply.
    #[must_use]
    pub(super) fn handle_load_saved_game_mouse_move(
        gpu: &GpuContext,
        frontend: &mut FrontendState,
        shell_layout: &ShellLayout,
        input: &MatchInputState,
        saved_games: &mut SavedGamesPage,
    ) -> Vec<BrowserInputResult<PathBuf>> {
        let results = Self::load_saved_game_pointer(gpu, shell_layout, input, saved_games, None);
        // Every hover message repaints the status line (0x00615EF7).
        frontend.chrome.status_line_mut().repaint();
        results
    }

    /// The name edit and its error box get Escape before the shell menu.
    pub(super) fn load_saved_game_leaves_escape(
        load_saved_game: Option<&SavedSeedBrowserState<PathBuf>>,
    ) -> bool {
        load_saved_game
            .is_some_and(|browser| browser.prompt.is_none() && !browser.is_naming_conversion())
    }

    /// Scrollbar arrow repeat (`0x0061C690`), each frame the page shows.
    pub(super) fn update_load_saved_game_scroll(
        renderer: &RendererState,
        saved_games: &mut SavedGamesPage,
        shell_layout: &ShellLayout,
    ) {
        let layout = load_saved_game_layout(&renderer.gpu, saved_games, shell_layout);
        let extent = (renderer.gpu.config().width, renderer.gpu.config().height);
        let font = &renderer.bit_font;
        saved_games.scroll(&layout.browser, extent, |text| font.text_width(text));
    }

    /// 559D60 shares Load67E440 with the in-game browser. Failure keeps the
    /// current browser rows and selection.
    pub(crate) fn finish_load_saved_game_from_menu(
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

    /// Status help of the control under the cursor (`0x006040B0`): the list,
    /// Load or Back, enabled or not.
    pub(crate) fn load_saved_game_status_key(
        load_saved_game: Option<&SavedSeedBrowserState<PathBuf>>,
    ) -> Option<String> {
        (load_saved_game?.hovered_help()).map(str::to_owned)
    }

    /// The description a new save of the running match gets by default.
    /// Pause Save selects retained campaign title in campaign mode.
    pub(super) fn current_save_description(match_state: &MatchState, strings: &Strings) -> String {
        crate::app::shell_saved_games::current_save_description(
            match_state.session_mode(),
            &match_state.campaign_names,
            strings,
        )
    }

    /// Rows for a saved-game browser: every readable save with its header
    /// description, newest first.
    pub(super) fn open_saved_game_rows(
        match_state: &MatchState,
        strings: &Strings,
        repository: &SaveRepository,
        mode: SavedSeedMode,
        visible_rows: usize,
        conversion_source: Option<PathBuf>,
    ) -> SavedSeedBrowserState<PathBuf> {
        crate::app::shell_saved_games::open_saved_game_rows(
            match_state.session_mode(),
            &match_state.campaign_names,
            strings,
            repository,
            mode,
            visible_rows,
            conversion_source,
        )
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::sim::snapshot::GameSnapshot;
    use crate::ui::skirmish_shell::SavedSeedBrowserState;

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
        }
        assert!(
            open(SavedSeedMode::Save)
                .entries
                .iter()
                .all(|row| row.file_name.is_none()),
            "Save offers only the new slot"
        );
    }
}
