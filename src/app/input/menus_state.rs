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
use crate::ui::shell::abort::AbortSecondary;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::paging::RowPage;
use crate::ui::shell::pause_menu::PauseMenuTemplate;
use crate::ui::shell::sound::SoundState;
use crate::ui::skirmish_shell::SavedSeedBrowserState;

pub(crate) struct MatchMenusState {
    /// In-scenario modal state — the port of gamemd's in-scenario state
    /// variable. Owns the in-game menu, the abort-mission confirmation and the
    /// menu's child dialogs (Sound, Keyboard, Surrender, Diplomacy).
    in_game_menu: InGameMenuState,
    /// `[0x822CFC]`, State_Machine's admission latch: `Main_Game` sets it at
    /// each scenario start (`0x0048CE7E`) and a confirmed Abort clears it
    /// (`0x0048CAA1`); see `App::state_machine_admission`.
    modal_latch: bool,
    pause_menu_has_saves: bool,
    /// Phobos `uimd.ini [Sidebar] CenterPauseMenuBackground` (default no),
    /// applied to the active-game shell's background rectangle.
    center_pause_menu_background: bool,
    /// The connection dialog 0xEA's controls, over whatever modal is open.
    connection_ui: DialogController,
    /// The template 4F10E0 chose when state 1 last opened; it stays for that
    /// dialog's lifetime.
    pause_menu_template: PauseMenuTemplate,
    /// FF's trackbars (WOL in-game menu), recreated on every state-1 entry.
    internet_pause: InternetPauseControls,
    /// VERA's Options pages on the in-game menu, while it is open.
    options_page: Option<InGameOptionsPage>,
    /// The page the menu showed when it left for one of its dialogs, which it
    /// returns to. `None` from play: Escape opens on Game Controls.
    options_page_category: Option<Category>,
    /// What B6 init (4F1840) made of control712 when the dialog last opened;
    /// its stored results stay for that dialog's lifetime.
    abort_secondary: AbortSecondary,
    sound_dialog: Option<SoundState>,
    /// The page 0x73 shows of VERA's paged rows.
    diplomacy_page: RowPage,
    /// `[0xB04CA0]`: the briefing text 0x10C shows, resolved once at open.
    restate_text: String,
    saved_game_browser: Option<SavedSeedBrowserState<PathBuf>>,
}

impl Default for MatchMenusState {
    fn default() -> Self {
        Self {
            in_game_menu: InGameMenuState::default(),
            modal_latch: true,
            pause_menu_has_saves: false,
            center_pause_menu_background: false,
            connection_ui: DialogController::default(),
            pause_menu_template: PauseMenuTemplate::default(),
            internet_pause: InternetPauseControls::default(),
            options_page: None,
            options_page_category: None,
            abort_secondary: AbortSecondary::default(),
            sound_dialog: None,
            diplomacy_page: RowPage::default(),
            restate_text: String::new(),
            saved_game_browser: None,
        }
    }
}

impl MatchMenusState {
    pub(crate) fn in_game_menu(&self) -> InGameMenuState {
        self.in_game_menu
    }

    pub(crate) fn is_open(&self) -> bool {
        self.in_game_menu.is_open()
    }

    /// Sole transition setter for `in_game_menu` (called only from
    /// `app::in_game`; guarded by
    /// `only_the_transition_owner_writes_the_in_game_menu_state`).
    pub(crate) fn set_in_game_menu(&mut self, next: InGameMenuState) {
        self.in_game_menu = next;
    }

    pub(crate) fn modal_latch(&self) -> bool {
        self.modal_latch
    }

    pub(crate) fn set_modal_latch(&mut self, latch: bool) {
        self.modal_latch = latch;
    }

    pub(crate) fn pause_menu_has_saves(&self) -> bool {
        self.pause_menu_has_saves
    }

    pub(crate) fn set_pause_menu_has_saves(&mut self, has_saves: bool) {
        self.pause_menu_has_saves = has_saves;
    }

    pub(crate) fn center_pause_menu_background(&self) -> bool {
        self.center_pause_menu_background
    }

    pub(crate) fn set_center_pause_menu_background(&mut self, center: bool) {
        self.center_pause_menu_background = center;
    }

    pub(crate) fn connection_ui(&self) -> &DialogController {
        &self.connection_ui
    }

    pub(crate) fn connection_ui_mut(&mut self) -> &mut DialogController {
        &mut self.connection_ui
    }

    pub(crate) fn reset_connection_ui(&mut self) {
        self.connection_ui = DialogController::default();
    }

    pub(crate) fn pause_menu_template(&self) -> PauseMenuTemplate {
        self.pause_menu_template
    }

    pub(crate) fn set_pause_menu_template(&mut self, template: PauseMenuTemplate) {
        self.pause_menu_template = template;
    }

    pub(crate) fn internet_pause(&self) -> &InternetPauseControls {
        &self.internet_pause
    }

    pub(crate) fn internet_pause_mut(&mut self) -> &mut InternetPauseControls {
        &mut self.internet_pause
    }

    pub(crate) fn set_internet_pause(&mut self, controls: InternetPauseControls) {
        self.internet_pause = controls;
    }

    pub(crate) fn options_page(&self) -> Option<&InGameOptionsPage> {
        self.options_page.as_ref()
    }

    pub(crate) fn options_page_mut(&mut self) -> Option<&mut InGameOptionsPage> {
        self.options_page.as_mut()
    }

    pub(crate) fn set_options_page(&mut self, page: Option<InGameOptionsPage>) {
        self.options_page = page;
    }

    pub(crate) fn take_options_page(&mut self) -> Option<InGameOptionsPage> {
        self.options_page.take()
    }

    pub(crate) fn options_page_category(&self) -> Option<Category> {
        self.options_page_category
    }

    pub(crate) fn set_options_page_category(&mut self, category: Option<Category>) {
        self.options_page_category = category;
    }

    pub(crate) fn abort_secondary(&self) -> AbortSecondary {
        self.abort_secondary
    }

    pub(crate) fn set_abort_secondary(&mut self, secondary: AbortSecondary) {
        self.abort_secondary = secondary;
    }

    pub(crate) fn sound_dialog(&self) -> Option<&SoundState> {
        self.sound_dialog.as_ref()
    }

    pub(crate) fn sound_dialog_mut(&mut self) -> Option<&mut SoundState> {
        self.sound_dialog.as_mut()
    }

    pub(crate) fn set_sound_dialog(&mut self, dialog: Option<SoundState>) {
        self.sound_dialog = dialog;
    }

    pub(crate) fn take_sound_dialog(&mut self) -> Option<SoundState> {
        self.sound_dialog.take()
    }

    pub(crate) fn diplomacy_page(&self) -> RowPage {
        self.diplomacy_page
    }

    pub(crate) fn diplomacy_page_mut(&mut self) -> &mut RowPage {
        &mut self.diplomacy_page
    }

    pub(crate) fn reset_diplomacy_page(&mut self) {
        self.diplomacy_page = RowPage::default();
    }

    pub(crate) fn restate_text(&self) -> &str {
        &self.restate_text
    }

    pub(crate) fn set_restate_text(&mut self, text: String) {
        self.restate_text = text;
    }

    pub(crate) fn take_restate_text(&mut self) -> String {
        std::mem::take(&mut self.restate_text)
    }

    pub(crate) fn saved_game_browser(&self) -> Option<&SavedSeedBrowserState<PathBuf>> {
        self.saved_game_browser.as_ref()
    }

    pub(crate) fn saved_game_browser_mut(&mut self) -> Option<&mut SavedSeedBrowserState<PathBuf>> {
        self.saved_game_browser.as_mut()
    }

    pub(crate) fn set_saved_game_browser(
        &mut self,
        browser: Option<SavedSeedBrowserState<PathBuf>>,
    ) {
        self.saved_game_browser = browser;
    }
}
