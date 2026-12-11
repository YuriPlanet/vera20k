//! Frontend owner (F12 `FrontendState`): shell/menu/score/dialog presentation
//! and flow state outside a running match.
//!
//! Everything here is app-side and never read by the deterministic simulation.
//! Match-lifetime state lives in the match owners; process-lifetime GPU and
//! audio objects live in `RendererState` / `AppAudioRuntime`.

pub(crate) use super::frontend_owners::{
    CampaignShellOwner, MainMenuOwner, ModFilesBox, ScorePagesOwner, ShellMessageBox,
    ShellMessageBoxPurpose, SkirmishAuxOwner,
};
pub(crate) use super::shell_chrome::ShellChromeOwner;

pub(crate) struct FrontendState {
    /// Active screen, shell route, slide wave, monitor, heading, status line,
    /// and right-panel statics widget tree.
    pub(crate) chrome: ShellChromeOwner,
    /// Main-menu / single-player shell state, menu movie, shell error, and
    /// top-level modals (message box, options, keyboard).
    pub(crate) main_menu: MainMenuOwner,
    /// Campaign selection page and its loaded art.
    pub(crate) campaign_shell: CampaignShellOwner,
    /// Post-match score pages and their loaded art.
    pub(crate) scores: ScorePagesOwner,
    /// Auxiliary skirmish / chooser state (last mode row, random-map worker &
    /// retention, preview zoom).
    pub(crate) skirmish_aux: SkirmishAuxOwner,
    /// The Skirmish setup dialog's state.
    pub(crate) skirmish_shell_state: crate::ui::skirmish_shell::SkirmishShellState,
    /// Process-lifetime offline shell snapshot, Scenario cursor, and
    /// Cooperative progress authority.
    pub(crate) multiplayer_shell_runtime:
        crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    /// The showing family dialog's teardown slide-out while it runs; its
    /// continuation commits the route change when the slide ends.
    pub(crate) shell_exit: Option<crate::app::frontend::shell_transition::ShellExit>,
    /// Active graceful quit cascade (music fade → trailing-voice wait → hard stop
    /// → exit). Some only between Exit-confirm OK and window close; freezes shell
    /// input while it runs.
    pub(crate) quit_cascade: Option<crate::app::frontend::quit_cascade::QuitCascade>,
    /// One Westwood Online visit: welcome, login, waits, boxes and lobby entry.
    pub(crate) wol: Option<crate::app::shell_wol::WolVisit>,
    /// Retains only the departing online visit's bounded HTTP cleanup owner.
    pub(crate) online_cleanup: crate::app::shell_wol::OnlineCleanup,
    /// The launcher's one-shot sign-in ticket exchange and in-memory token for
    /// this run.
    pub(crate) launcher_sign_in: crate::app::shell_wol::LauncherSignIn,
    /// The login chain's process globals (nickname, password, Remember,
    /// changed byte); they outlive every WOL visit.
    pub(crate) wol_account: crate::ui::wol_login::WolAccountGlobals,
    /// The offline WOL test service's credential store.
    pub(crate) wol_test_credentials: Vec<crate::ui::wol_login::WolCredential>,
    /// A shell capture's WOL provider, which its Internet visit opens with.
    pub(crate) wol_capture_provider: Option<crate::app::shell_wol::WolProvider>,
    /// LAN lobby interaction/discovery; admitted participants belong to MatchSession.
    pub(crate) lan: Option<crate::app::shell_lan::LanShellRuntime>,
    pub(crate) network_setup_protocol:
        Option<crate::app::shell_network_setup::NetworkSetupProtocol>,
    /// Network setup control interaction; values are projected from MatchSession.
    pub(crate) multiplayer_setup: Option<crate::ui::multiplayer_setup::MultiplayerSetupState>,
    /// The host's last Create Game choices, which its next VERA room takes.
    pub(crate) room_limits: crate::ui::room_limits::RoomLimits,
    /// The host's last Room name in VERA's online lobby.
    pub(crate) wol_room_name: Option<String>,
    /// The host unticked Ranked game at its last Create Game in VERA's online lobby.
    pub(crate) wol_room_unranked: bool,
    /// The host's Watching at its last Create Game in VERA's online lobby.
    pub(crate) wol_room_watching: crate::ui::wol_lobby::RoomWatching,
    /// The WOL pages' loaded art by dialog, each freed with its page.
    pub(crate) wol_art: Vec<(
        crate::ui::shell::descriptor::DialogResourceId,
        crate::render::main_menu_shell_chrome::WolPageArt,
    )>,
    /// The buddy mirror and its queues.
    pub(crate) wol_buddies: crate::app::shell_wol::buddies::WolBuddies,
    /// The offline WOL test service's buddy list.
    pub(crate) wol_test_buddies: Vec<String>,
    /// The offline WOL test service's stand-in guest of a created game.
    pub(crate) wol_test_guest: crate::app::shell_wol_driver::WolTestGuest,
    /// The custom lobby's process globals (sorts, lobby number, filters).
    pub(crate) wol_lobby_globals: crate::app::shell_wol::lobby::WolLobbyGlobals,
    /// Live `[WOnline]` preferences.
    pub(crate) wol_preferences: crate::ui::wol_options::WolPreferences,
    pub(crate) replays: crate::app::recent_replays::ReplayPage,
    /// The online login page's lobby counts.
    pub(crate) login_info: crate::app::shell_wol::login_info::LoginInfo,
    /// The mod this run reads on top of the game folder (`app::mods`).
    pub(crate) mods: crate::app::mods::Mods,
    /// The release check, its main-menu offer and the download (desktop only).
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) updater: crate::app::updater::Updater,
}

impl FrontendState {
    /// Whether any main-menu modal dialog (exit confirm, options, keyboard)
    /// is currently open.
    pub(crate) fn main_menu_dialog_open(&self) -> bool {
        self.main_menu.dialog_open()
    }

    /// Narrow read-only shell/frontend facts for `Layer::Presentation`.
    pub(crate) fn presentation_view(
        &self,
        mode: crate::app::match_runtime::session::SessionMode,
    ) -> crate::app::presentation::world::PresentationFrontend<'_> {
        crate::app::presentation::world::PresentationFrontend {
            screen: self.chrome.screen(),
            rules_source: self.chrome.rules_source(),
            scroll_text: self.multiplayer_shell_runtime.scroll_text(mode),
            replays_playing: self.replays.playing(),
            keyboard_dialog_open: self.main_menu.keyboard_dialog().is_some(),
        }
    }
}
