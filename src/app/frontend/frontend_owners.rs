//! Closed offline frontend sub-owners composed by `FrontendState`.
//!
//! Each owner keeps all fields private and exposes narrow borrows and state
//! transitions so offline `Layer::Pages` renderers and handlers borrow only the
//! state they own instead of `&FrontendState` (`Layer::Entry`).

use crate::app::frontend::main_menu_shell_render::{MenuMovieClock, Ra2tsMovieSessionIdentity};
use crate::app::frontend::preview_zoom::PreviewZoom;
use crate::app::shell_random_map::{RandomMapGenerationJob, RandomMapGenerationRetention};
use crate::render::bink_movie::BinkMovieSurface;
use crate::render::main_menu_shell_chrome::{CampaignScoreArt, CampaignShellArt, ScoreArt};
use crate::ui::campaign_score_shell::CampaignScorePage;
use crate::ui::campaign_shell::CampaignShellState;
use crate::ui::coop_score_shell::CoopScorePage;
use crate::ui::main_menu_dialogs::OptionsDialogState;
use crate::ui::main_menu_dialogs::options::Category;
use crate::ui::main_menu_shell::MainMenuShellState;
use crate::ui::score_shell::ScorePage;
use crate::ui::shell::keyboard::KeyboardState;
use crate::ui::single_player_shell::SinglePlayerShellState;

/// Closed owner for main-menu / single-player shell state, the menu movie,
/// terminal shell errors, and top-level shell modals (message box, options,
/// keyboard).
#[derive(Default)]
pub struct MainMenuOwner {
    main_menu_shell_state: MainMenuShellState,
    single_player_shell_state: SinglePlayerShellState,
    movie: Option<BinkMovieSurface>,
    movie_identity: Option<Ra2tsMovieSessionIdentity>,
    movie_clock: MenuMovieClock,
    shell_error: Option<String>,
    shell_message_box: Option<ShellMessageBox>,
    options_dialog: Option<OptionsDialogState>,
    options_reopen_at: Option<Category>,
    keyboard_dialog: Option<KeyboardState>,
    #[cfg(target_os = "horizon")]
    controller_dialog: Option<crate::app::input::controller::ControllerPage>,
}

impl MainMenuOwner {
    pub fn new(shell_error: Option<String>) -> Self {
        Self {
            shell_error,
            ..Self::default()
        }
    }

    pub fn main_menu_shell_state(&self) -> &MainMenuShellState {
        &self.main_menu_shell_state
    }

    pub fn main_menu_shell_state_mut(&mut self) -> &mut MainMenuShellState {
        &mut self.main_menu_shell_state
    }

    pub fn single_player_shell_state(&self) -> &SinglePlayerShellState {
        &self.single_player_shell_state
    }

    pub fn single_player_shell_state_mut(&mut self) -> &mut SinglePlayerShellState {
        &mut self.single_player_shell_state
    }

    pub fn movie(&self) -> Option<&BinkMovieSurface> {
        self.movie.as_ref()
    }

    pub fn movie_mut(&mut self) -> Option<&mut BinkMovieSurface> {
        self.movie.as_mut()
    }

    pub fn set_movie(&mut self, movie: Option<BinkMovieSurface>) {
        self.movie = movie;
    }

    pub fn movie_identity(&self) -> Option<&Ra2tsMovieSessionIdentity> {
        self.movie_identity.as_ref()
    }

    pub fn set_movie_identity(&mut self, identity: Option<Ra2tsMovieSessionIdentity>) {
        self.movie_identity = identity;
    }

    pub fn movie_clock(&self) -> &MenuMovieClock {
        &self.movie_clock
    }

    pub fn movie_clock_mut(&mut self) -> &mut MenuMovieClock {
        &mut self.movie_clock
    }

    pub fn movie_parts_mut(
        &mut self,
    ) -> (
        &mut Option<BinkMovieSurface>,
        &mut Option<Ra2tsMovieSessionIdentity>,
        &mut MenuMovieClock,
    ) {
        (&mut self.movie, &mut self.movie_identity, &mut self.movie_clock)
    }

    pub fn shell_error(&self) -> Option<&str> {
        self.shell_error.as_deref()
    }

    pub fn ensure_shell_error(&mut self, message: impl FnOnce() -> String) -> &str {
        self.shell_error.get_or_insert_with(message).as_str()
    }

    pub fn set_shell_error(&mut self, error: Option<String>) {
        self.shell_error = error;
    }

    pub fn take_shell_error(&mut self) -> Option<String> {
        self.shell_error.take()
    }

    pub fn shell_message_box(&self) -> Option<&ShellMessageBox> {
        self.shell_message_box.as_ref()
    }

    pub fn shell_message_box_mut(&mut self) -> Option<&mut ShellMessageBox> {
        self.shell_message_box.as_mut()
    }

    pub fn set_shell_message_box(&mut self, message_box: Option<ShellMessageBox>) {
        self.shell_message_box = message_box;
    }

    pub fn take_shell_message_box(&mut self) -> Option<ShellMessageBox> {
        self.shell_message_box.take()
    }

    pub fn options_dialog(&self) -> Option<&OptionsDialogState> {
        self.options_dialog.as_ref()
    }

    pub fn options_dialog_mut(&mut self) -> Option<&mut OptionsDialogState> {
        self.options_dialog.as_mut()
    }

    pub fn set_options_dialog(&mut self, dialog: Option<OptionsDialogState>) {
        self.options_dialog = dialog;
    }

    pub fn take_options_dialog(&mut self) -> Option<OptionsDialogState> {
        self.options_dialog.take()
    }

    pub fn options_reopen_at(&self) -> Option<Category> {
        self.options_reopen_at
    }

    pub fn set_options_reopen_at(&mut self, category: Option<Category>) {
        self.options_reopen_at = category;
    }

    pub fn take_options_reopen_at(&mut self) -> Option<Category> {
        self.options_reopen_at.take()
    }

    pub fn keyboard_dialog(&self) -> Option<&KeyboardState> {
        self.keyboard_dialog.as_ref()
    }

    pub fn keyboard_dialog_mut(&mut self) -> Option<&mut KeyboardState> {
        self.keyboard_dialog.as_mut()
    }

    pub fn keyboard_dialog_slot_mut(&mut self) -> &mut Option<KeyboardState> {
        &mut self.keyboard_dialog
    }

    pub fn set_keyboard_dialog(&mut self, dialog: Option<KeyboardState>) {
        self.keyboard_dialog = dialog;
    }

    pub fn take_keyboard_dialog(&mut self) -> Option<KeyboardState> {
        self.keyboard_dialog.take()
    }

    #[cfg(target_os = "horizon")]
    pub fn controller_dialog(&self) -> Option<&crate::app::input::controller::ControllerPage> {
        self.controller_dialog.as_ref()
    }

    #[cfg(target_os = "horizon")]
    pub fn controller_dialog_mut(
        &mut self,
    ) -> Option<&mut crate::app::input::controller::ControllerPage> {
        self.controller_dialog.as_mut()
    }

    #[cfg(target_os = "horizon")]
    pub fn controller_dialog_slot_mut(
        &mut self,
    ) -> &mut Option<crate::app::input::controller::ControllerPage> {
        &mut self.controller_dialog
    }

    #[cfg(target_os = "horizon")]
    pub fn take_controller_dialog(&mut self) -> Option<crate::app::input::controller::ControllerPage> {
        self.controller_dialog.take()
    }

    #[cfg(target_os = "horizon")]
    pub fn keyboard_and_controller_slots_mut(
        &mut self,
    ) -> (
        &mut Option<KeyboardState>,
        &mut Option<crate::app::input::controller::ControllerPage>,
    ) {
        (&mut self.keyboard_dialog, &mut self.controller_dialog)
    }

    /// Whether any main-menu modal dialog (message box, options, keyboard) is open.
    pub fn dialog_open(&self) -> bool {
        self.shell_message_box.is_some()
            || self.options_dialog.is_some()
            || self.keyboard_dialog.is_some()
    }
}

/// Closed owner for the campaign selection page and its loaded art.
#[derive(Default)]
pub struct CampaignShellOwner {
    state: Option<CampaignShellState>,
    art: Option<CampaignShellArt>,
}

impl CampaignShellOwner {
    pub fn state(&self) -> Option<&CampaignShellState> {
        self.state.as_ref()
    }

    pub fn state_mut(&mut self) -> Option<&mut CampaignShellState> {
        self.state.as_mut()
    }

    pub fn set_state(&mut self, state: Option<CampaignShellState>) {
        self.state = state;
    }

    pub fn take_state(&mut self) -> Option<CampaignShellState> {
        self.state.take()
    }

    pub fn art(&self) -> Option<&CampaignShellArt> {
        self.art.as_ref()
    }

    pub fn set_art(&mut self, art: Option<CampaignShellArt>) {
        self.art = art;
    }

    pub fn clear(&mut self) {
        self.state = None;
        self.art = None;
    }
}

/// Closed owner for post-match score pages and their loaded art.
#[derive(Default)]
pub struct ScorePagesOwner {
    score_page: Option<ScorePage>,
    score_art: Option<ScoreArt>,
    campaign_score_page: Option<CampaignScorePage>,
    campaign_score_art: Option<CampaignScoreArt>,
    coop_score_page: Option<CoopScorePage>,
}

impl ScorePagesOwner {
    pub fn score_page(&self) -> Option<&ScorePage> {
        self.score_page.as_ref()
    }

    pub fn score_page_mut(&mut self) -> Option<&mut ScorePage> {
        self.score_page.as_mut()
    }

    pub fn set_score_page(&mut self, page: Option<ScorePage>) {
        self.score_page = page;
    }

    pub fn take_score_page(&mut self) -> Option<ScorePage> {
        self.score_page.take()
    }

    pub fn score_art(&self) -> Option<&ScoreArt> {
        self.score_art.as_ref()
    }

    pub fn set_score_art(&mut self, art: Option<ScoreArt>) {
        self.score_art = art;
    }

    pub fn campaign_score_page(&self) -> Option<&CampaignScorePage> {
        self.campaign_score_page.as_ref()
    }

    pub fn campaign_score_page_mut(&mut self) -> Option<&mut CampaignScorePage> {
        self.campaign_score_page.as_mut()
    }

    pub fn set_campaign_score_page(&mut self, page: Option<CampaignScorePage>) {
        self.campaign_score_page = page;
    }

    pub fn take_campaign_score_page(&mut self) -> Option<CampaignScorePage> {
        self.campaign_score_page.take()
    }

    pub fn campaign_score_art(&self) -> Option<&CampaignScoreArt> {
        self.campaign_score_art.as_ref()
    }

    pub fn set_campaign_score_art(&mut self, art: Option<CampaignScoreArt>) {
        self.campaign_score_art = art;
    }

    pub fn coop_score_page(&self) -> Option<&CoopScorePage> {
        self.coop_score_page.as_ref()
    }

    pub fn coop_score_page_mut(&mut self) -> Option<&mut CoopScorePage> {
        self.coop_score_page.as_mut()
    }

    pub fn set_coop_score_page(&mut self, page: Option<CoopScorePage>) {
        self.coop_score_page = page;
    }

    pub fn take_coop_score_page(&mut self) -> Option<CoopScorePage> {
        self.coop_score_page.take()
    }
}

/// Closed owner for auxiliary skirmish / map-chooser state (last clicked mode
/// row, background random-map worker/retention, enlarged preview overlay).
#[derive(Default)]
pub struct SkirmishAuxOwner {
    choose_map_last_mode_row: Option<usize>,
    random_map_generation: Option<RandomMapGenerationJob>,
    random_map_retention: RandomMapGenerationRetention,
    preview_zoom: Option<PreviewZoom>,
}

impl SkirmishAuxOwner {
    pub fn choose_map_last_mode_row(&self) -> Option<usize> {
        self.choose_map_last_mode_row
    }

    pub fn set_choose_map_last_mode_row(&mut self, row: Option<usize>) {
        self.choose_map_last_mode_row = row;
    }

    pub fn random_map_generation(&self) -> Option<&RandomMapGenerationJob> {
        self.random_map_generation.as_ref()
    }

    pub fn random_map_generation_mut(&mut self) -> Option<&mut RandomMapGenerationJob> {
        self.random_map_generation.as_mut()
    }

    pub fn set_random_map_generation(&mut self, job: Option<RandomMapGenerationJob>) {
        self.random_map_generation = job;
    }

    pub fn take_random_map_generation(&mut self) -> Option<RandomMapGenerationJob> {
        self.random_map_generation.take()
    }

    pub fn random_map_retention(&self) -> &RandomMapGenerationRetention {
        &self.random_map_retention
    }

    pub fn random_map_retention_mut(&mut self) -> &mut RandomMapGenerationRetention {
        &mut self.random_map_retention
    }

    pub fn preview_zoom(&self) -> Option<&PreviewZoom> {
        self.preview_zoom.as_ref()
    }

    pub fn preview_zoom_mut(&mut self) -> Option<&mut PreviewZoom> {
        self.preview_zoom.as_mut()
    }

    pub fn set_preview_zoom(&mut self, zoom: Option<PreviewZoom>) {
        self.preview_zoom = zoom;
    }

    pub fn take_preview_zoom(&mut self) -> Option<PreviewZoom> {
        self.preview_zoom.take()
    }
}

/// One open shell message box and the caller its result returns to.
#[derive(Debug)]
pub struct ShellMessageBox {
    pub shell_box: crate::ui::shell::modal::ShellBox,
    pub purpose: ShellMessageBoxPurpose,
}

impl ShellMessageBox {
    /// Whether this box overlays the showing page rather than replacing it over
    /// the empty backdrop.
    pub fn keeps_page(&self) -> bool {
        matches!(
            self.purpose,
            ShellMessageBoxPurpose::ShellMenu(_)
                | ShellMessageBoxPurpose::ModRestart(_)
                | ShellMessageBoxPurpose::ModMade(_)
        ) || self.is_mod_import()
            || self.is_copilot_offer()
            || self.is_mods_box()
    }

    fn is_copilot_offer(&self) -> bool {
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        return matches!(self.purpose, ShellMessageBoxPurpose::UseCopilot(_));
        #[cfg(not(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        )))]
        return false;
    }

    fn is_mods_box(&self) -> bool {
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        return matches!(
            self.purpose,
            ShellMessageBoxPurpose::ModNotice | ShellMessageBoxPurpose::ModDelete(_)
        );
        #[cfg(not(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        )))]
        false
    }

    pub fn is_mod_import(&self) -> bool {
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        return matches!(
            self.purpose,
            ShellMessageBoxPurpose::ModImport(_) | ShellMessageBoxPurpose::ModAddChoice(_)
        );
        #[cfg(not(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        )))]
        false
    }

    /// A mod of the library on its way here: how many of its bytes have
    /// arrived, and of how many.
    pub fn mod_download(&self) -> Option<(u64, u64)> {
        #[cfg(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "android"
        ))]
        if let ShellMessageBoxPurpose::ModImport(import) = &self.purpose {
            return import.download_progress();
        }
        None
    }

    pub fn menu_settings(
        &self,
    ) -> Option<&crate::ui::main_menu_dialogs::OptionsDialogState> {
        match &self.purpose {
            ShellMessageBoxPurpose::ShellMenu(settings) => Some(settings),
            _ => None,
        }
    }

    pub fn menu_settings_mut(
        &mut self,
    ) -> Option<&mut crate::ui::main_menu_dialogs::OptionsDialogState> {
        match &mut self.purpose {
            ShellMessageBoxPurpose::ShellMenu(settings) => Some(settings),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum ShellMessageBoxPurpose {
    ShellMenu(Box<crate::ui::main_menu_dialogs::OptionsDialogState>),
    ExitGame,
    SwitchEdition { ra2: bool },
    CampaignReplay(Option<Box<crate::app::match_bootstrap::PreparedCampaignStartup>>),
    CampaignVictory(Box<crate::app::campaign_victory_plan::CampaignVictory>),
    AuthoredCampaignResult(Option<usize>),
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    UpdateOffer(crate::app::updater::notes::ReleaseNotes),
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    UpdateProgress,
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    UpdateCheck,
    Notice,
    ModRestart(Vec<String>),
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    ModImport(Box<crate::app::shell_mod_import::Dialog>),
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    ModAddChoice(String),
    /// Asks whether to use the co-pilot file Get Mods just installed.
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    UseCopilot(String),
    #[cfg(target_os = "android")]
    ModExportChoice(String),
    #[cfg_attr(target_os = "android", allow(dead_code))]
    ModMade(std::path::PathBuf),
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    ModNotice,
    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    ModDelete(crate::app::mod_library::Removal),
}
