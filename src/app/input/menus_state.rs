//! Closed owner for in-match menu and modal dialog state (`Layer::Menus`).
//!
//! Owns the active in-scenario modal state (`InGameMenuState`), the modal
//! admission latch, pause menu template/options state, abort secondary option,
//! sound/diplomacy/restate/saved-game modal state, and the connection dialog
//! controller. Separated from `MatchPresentationState` so `Layer::Presentation`
//! never depends upward on `Layer::Menus`.

use std::path::PathBuf;

use crate::app::input::pause_menu::{InGameOptionsPage, InternetPauseControls};
use crate::ui::main_menu_dialogs::options::Category;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::abort::{AbortSecondary, LeftTo};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::paging::RowPage;
use crate::ui::shell::pause_menu::PauseMenuTemplate;
use crate::ui::shell::sound::SoundState;
use crate::ui::skirmish_shell::SavedSeedBrowserState;

pub struct MatchMenusState {
    /// In-scenario modal state owning the in-game menu, abort-mission
    /// confirmation, and child dialogs (Sound, Keyboard, Surrender, Diplomacy).
    in_game_menu: InGameMenuState,
    /// In-scenario modal admission latch: set at each scenario start and
    /// cleared by a confirmed Abort; checked before opening any in-match modal.
    modal_latch: bool,
    pause_menu_has_saves: bool,
    /// Panel visibility at menu entry, absent when the match disallows cheats.
    pause_cheat_menu: Option<bool>,
    pause_menu_viewer_gifts: bool,
    /// Phobos `uimd.ini [Sidebar] CenterPauseMenuBackground` (default no),
    /// applied to the active-game shell's background rectangle.
    center_pause_menu_background: bool,
    /// Connection-loss dialog controls rendered over whatever modal is open.
    connection_ui: DialogController,
    /// Pause-menu template selected when the in-game menu last opened; retained
    /// for that dialog's lifetime.
    pause_menu_template: PauseMenuTemplate,
    /// Online in-game menu trackbar controls, recreated on each menu entry.
    internet_pause: InternetPauseControls,
    /// VERA's Options pages on the in-game menu, while it is open.
    options_page: Option<InGameOptionsPage>,
    /// The settings page to restore after closing Keyboard or Themes.
    options_page_category: Option<Category>,
    /// Secondary abort-dialog option resolved when the dialog last opened;
    /// retained for that dialog's lifetime.
    abort_secondary: AbortSecondary,
    /// VERA: who plays the base when Leave leaves the match only for now, as
    /// the abort dialog says; resolved and retained like its secondary option.
    abort_for_now: Option<LeftTo>,
    sound_dialog: Option<SoundState>,
    /// Active page for VERA's paged diplomacy rows.
    diplomacy_page: RowPage,
    /// The row the player picked on the Diplomacy page for who plays their
    /// own base. An offline match stands still while the page is open, so the
    /// order waits until it closes.
    base_pick: Option<usize>,
    /// Mission briefing text shown in the Restate Mission dialog, resolved once at open.
    restate_text: String,
    saved_game_browser: Option<SavedSeedBrowserState<PathBuf>>,
}

impl Default for MatchMenusState {
    fn default() -> Self {
        Self {
            in_game_menu: InGameMenuState::default(),
            modal_latch: true,
            pause_menu_has_saves: false,
            pause_cheat_menu: None,
            pause_menu_viewer_gifts: false,
            center_pause_menu_background: false,
            connection_ui: DialogController::default(),
            pause_menu_template: PauseMenuTemplate::default(),
            internet_pause: InternetPauseControls::default(),
            options_page: None,
            options_page_category: None,
            abort_secondary: AbortSecondary::default(),
            abort_for_now: None,
            sound_dialog: None,
            diplomacy_page: RowPage::default(),
            base_pick: None,
            restate_text: String::new(),
            saved_game_browser: None,
        }
    }
}

impl MatchMenusState {
    pub fn in_game_menu(&self) -> InGameMenuState {
        self.in_game_menu
    }

    pub fn is_open(&self) -> bool {
        self.in_game_menu.is_open()
    }

    /// Sole transition setter for `in_game_menu` (called only from
    /// `app::in_game`; guarded by
    /// `only_the_transition_owner_writes_the_in_game_menu_state`).
    pub fn set_in_game_menu(&mut self, next: InGameMenuState) {
        self.in_game_menu = next;
    }

    pub fn modal_latch(&self) -> bool {
        self.modal_latch
    }

    pub fn set_modal_latch(&mut self, latch: bool) {
        self.modal_latch = latch;
    }

    pub fn pause_cheat_menu(&self) -> Option<bool> {
        self.pause_cheat_menu
    }

    pub fn set_pause_cheat_menu(&mut self, open: Option<bool>) {
        self.pause_cheat_menu = open;
    }

    pub fn pause_menu_has_saves(&self) -> bool {
        self.pause_menu_has_saves
    }

    pub fn set_pause_menu_has_saves(&mut self, has_saves: bool) {
        self.pause_menu_has_saves = has_saves;
    }

    pub fn pause_menu_viewer_gifts(&self) -> bool {
        self.pause_menu_viewer_gifts
    }

    pub fn set_pause_menu_viewer_gifts(&mut self, available: bool) {
        self.pause_menu_viewer_gifts = available;
    }

    pub fn center_pause_menu_background(&self) -> bool {
        self.center_pause_menu_background
    }

    pub fn set_center_pause_menu_background(&mut self, center: bool) {
        self.center_pause_menu_background = center;
    }

    pub fn connection_ui(&self) -> &DialogController {
        &self.connection_ui
    }

    pub fn connection_ui_mut(&mut self) -> &mut DialogController {
        &mut self.connection_ui
    }

    pub fn reset_connection_ui(&mut self) {
        self.connection_ui = DialogController::default();
    }

    pub fn pause_menu_template(&self) -> PauseMenuTemplate {
        self.pause_menu_template
    }

    pub fn set_pause_menu_template(&mut self, template: PauseMenuTemplate) {
        self.pause_menu_template = template;
    }

    pub fn internet_pause(&self) -> &InternetPauseControls {
        &self.internet_pause
    }

    pub fn internet_pause_mut(&mut self) -> &mut InternetPauseControls {
        &mut self.internet_pause
    }

    pub fn set_internet_pause(&mut self, controls: InternetPauseControls) {
        self.internet_pause = controls;
    }

    pub fn base_pick(&self) -> Option<usize> {
        self.base_pick
    }

    pub fn set_base_pick(&mut self, row: usize) {
        self.base_pick = Some(row);
    }

    pub fn take_base_pick(&mut self) -> Option<usize> {
        self.base_pick.take()
    }

    pub fn options_page(&self) -> Option<&InGameOptionsPage> {
        self.options_page.as_ref()
    }

    pub fn options_page_mut(&mut self) -> Option<&mut InGameOptionsPage> {
        self.options_page.as_mut()
    }

    pub fn set_options_page(&mut self, page: Option<InGameOptionsPage>) {
        self.options_page = page;
    }

    pub fn take_options_page(&mut self) -> Option<InGameOptionsPage> {
        self.options_page.take()
    }

    pub fn options_page_category(&self) -> Option<Category> {
        self.options_page_category
    }

    pub fn set_options_page_category(&mut self, category: Option<Category>) {
        self.options_page_category = category;
    }

    pub fn abort_secondary(&self) -> AbortSecondary {
        self.abort_secondary
    }

    pub fn set_abort_secondary(&mut self, secondary: AbortSecondary) {
        self.abort_secondary = secondary;
    }

    pub fn abort_for_now(&self) -> Option<LeftTo> {
        self.abort_for_now
    }

    pub fn set_abort_for_now(&mut self, for_now: Option<LeftTo>) {
        self.abort_for_now = for_now;
    }

    pub fn sound_dialog(&self) -> Option<&SoundState> {
        self.sound_dialog.as_ref()
    }

    pub fn sound_dialog_mut(&mut self) -> Option<&mut SoundState> {
        self.sound_dialog.as_mut()
    }

    pub fn set_sound_dialog(&mut self, dialog: Option<SoundState>) {
        self.sound_dialog = dialog;
    }

    pub fn take_sound_dialog(&mut self) -> Option<SoundState> {
        self.sound_dialog.take()
    }

    pub fn diplomacy_page(&self) -> RowPage {
        self.diplomacy_page
    }

    pub fn diplomacy_page_mut(&mut self) -> &mut RowPage {
        &mut self.diplomacy_page
    }

    pub fn reset_diplomacy_page(&mut self) {
        self.diplomacy_page = RowPage::default();
    }

    pub fn restate_text(&self) -> &str {
        &self.restate_text
    }

    pub fn set_restate_text(&mut self, text: String) {
        self.restate_text = text;
    }

    pub fn take_restate_text(&mut self) -> String {
        std::mem::take(&mut self.restate_text)
    }

    pub fn saved_game_browser(&self) -> Option<&SavedSeedBrowserState<PathBuf>> {
        self.saved_game_browser.as_ref()
    }

    pub fn saved_game_browser_mut(&mut self) -> Option<&mut SavedSeedBrowserState<PathBuf>> {
        self.saved_game_browser.as_mut()
    }

    pub fn set_saved_game_browser(
        &mut self,
        browser: Option<SavedSeedBrowserState<PathBuf>>,
    ) {
        self.saved_game_browser = browser;
    }
}

/// Outside campaign, refuse an in-match modal while the local house has won,
/// lost, or is flagged to die, or while the admission latch is clear unless the
/// house is already defeated (which re-arms the latch). Returns `None` to
/// refuse, or `Some(next_latch)` to admit.
pub fn state_machine_admission(
    uses_match_latch: bool,
    latch: bool,
    local: Option<&crate::sim::house_state::HouseState>,
) -> Option<bool> {
    let Some(house) = local.filter(|_| uses_match_latch) else {
        return Some(latch);
    };
    if house.has_won() || house.has_lost() || house.is_to_die() {
        return None;
    }
    (latch || house.is_defeated()).then_some(true)
}
