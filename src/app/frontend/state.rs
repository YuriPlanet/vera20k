//! Frontend owner (F12 `FrontendState`): shell/menu/score/dialog presentation
//! and flow state outside a running match.
//!
//! Everything here is app-side and never read by the deterministic simulation.
//! Match-lifetime state lives in the match owners; process-lifetime GPU and
//! audio objects live in `RendererState` / `AppAudioRuntime`.

pub(crate) use super::frontend_owners::{
    CampaignShellOwner, MainMenuOwner, ScorePagesOwner, ShellMessageBoxPurpose, SkirmishAuxOwner,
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
    pub(crate) shell_exit: Option<
        crate::app::frontend::shell_transition::ShellExit<crate::app::shell_driver::ShellExitThen>,
    >,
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
    pub(crate) wol_account: crate::app::frontend::online_owners::WolAccountOwner,
    /// Offline capture and WOL test-service harness state.
    pub(crate) wol_test: crate::app::shell_wol_driver::WolTestHarnessOwner,
    /// LAN lobby interaction/discovery; admitted participants belong to MatchSession.
    pub(crate) lan: Option<crate::app::shell_lan::LanShellRuntime>,
    pub(crate) network_setup_protocol:
        Option<crate::app::shell_network_setup::NetworkSetupProtocol>,
    /// Network setup control interaction; values are projected from MatchSession.
    pub(crate) multiplayer_setup: crate::app::frontend::online_owners::MultiplayerSetupOwner,
    /// Host's remembered Create Game choices across LAN and online rooms.
    pub(crate) room_prefs: crate::app::frontend::online_owners::OnlineRoomPrefsOwner,
    /// The WOL pages' loaded art by dialog, each freed with its page.
    pub(crate) wol_art: crate::app::frontend::online_owners::WolArtOwner,
    /// The buddy mirror and its queues.
    pub(crate) wol_buddies: crate::app::shell_wol::buddies::WolBuddies,
    /// The custom lobby's process globals (sorts, lobby number, filters).
    pub(crate) wol_lobby_globals: crate::app::shell_wol::lobby::WolLobbyGlobals,
    /// Live `[WOnline]` preferences.
    pub(crate) wol_preferences: crate::app::frontend::online_owners::WolPreferencesOwner,
    pub(crate) replays: crate::app::recent_replays::ReplayPage,
    /// The online login page's lobby counts.
    pub(crate) login_info: crate::app::shell_wol::login_info::LoginInfo,
    /// The mod this run reads on top of the game folder (`app::mods`).
    pub(crate) mods: crate::app::mods::Mods,
    /// In-game Play Profiles & Customize page state (`app::play_profiles`).
    pub(crate) play_profiles: crate::app::play_profiles::PlayProfiles,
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

    pub(crate) fn updater_holds_main_menu(&self) -> bool {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            self.updater.holds_main_menu()
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            false
        }
    }

    pub(crate) fn slide_context(&self) -> crate::app::frontend::shell_transition::ShellSlideContext<'_> {
        crate::app::frontend::shell_transition::ShellSlideContext {
            chrome: &self.chrome,
            main_menu: &self.main_menu,
            skirmish_shell_state: &self.skirmish_shell_state,
            scores: &self.scores,
            campaign_shell: &self.campaign_shell,
            replays: &self.replays,
            updater_holds_main_menu: self.updater_holds_main_menu(),
            quit_cascade: self.quit_cascade.as_ref(),
            wol: self.wol.as_ref(),
            network_setup_protocol: self.network_setup_protocol.as_ref(),
            shell_exit_active: self.shell_exit.is_some(),
        }
    }

    pub(crate) fn split_shell_exit(
        &mut self,
    ) -> (
        &mut Option<
            crate::app::frontend::shell_transition::ShellExit<
                crate::app::shell_driver::ShellExitThen,
            >,
        >,
        crate::app::frontend::shell_transition::ShellSlideContext<'_>,
    ) {
        let updater_holds_main_menu = self.updater_holds_main_menu();
        let shell_exit_active = self.shell_exit.is_some();
        let ctx = crate::app::frontend::shell_transition::ShellSlideContext {
            chrome: &self.chrome,
            main_menu: &self.main_menu,
            skirmish_shell_state: &self.skirmish_shell_state,
            scores: &self.scores,
            campaign_shell: &self.campaign_shell,
            replays: &self.replays,
            updater_holds_main_menu,
            quit_cascade: self.quit_cascade.as_ref(),
            wol: self.wol.as_ref(),
            network_setup_protocol: self.network_setup_protocol.as_ref(),
            shell_exit_active,
        };
        (&mut self.shell_exit, ctx)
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
            online_buddies: self
                .wol
                .as_ref()
                .is_some_and(crate::app::shell_wol::WolVisit::buddies_in_match),
        }
    }

    /// Narrow mutable chat targets for `shell_lan::append_chat*` and
    /// `shell_lan::report_error`.
    pub(crate) fn chat_targets(&mut self) -> crate::app::shell_lan::ChatTargets<'_> {
        crate::app::shell_lan::ChatTargets {
            route: self.chrome.shell_route(),
            lan: Some(&mut self.lan),
            multiplayer_setup: &mut self.multiplayer_setup,
            wol: &mut self.wol,
        }
    }

    /// Narrow read-only sub-owner projection for `shell_network_setup::view`
    /// and `input::multiplayer_setup`.
    pub(crate) fn setup_view_ctx<'a>(
        &'a self,
        session: &'a crate::app::match_runtime::session::MatchSession,
        session_mode: crate::app::match_runtime::session::SessionMode,
    ) -> crate::app::shell_network_setup::SetupViewContext<'a> {
        crate::app::shell_network_setup::SetupViewContext {
            wol: self.wol.as_ref(),
            wol_lobby_globals: &self.wol_lobby_globals,
            protocol: self.network_setup_protocol.as_ref(),
            multiplayer_setup: self.multiplayer_setup.as_ref(),
            multiplayer_shell_runtime: &self.multiplayer_shell_runtime,
            skirmish_shell_state: &self.skirmish_shell_state,
            session,
            session_mode,
        }
    }
}
