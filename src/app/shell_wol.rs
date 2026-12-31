//! Main Menu -> Internet: one Westwood Online visit, `WOL_Main`
//! (`0x0077B2A0`) from the welcome `0x10E` until WOL is left. Custom Match
//! runs the login flow `WOL__RunLoginFlow` (`0x00787010`): the WOLAPI
//! object, the server list behind the wait box `0xC4`, the login `0x10F`,
//! the connect and then the custom lobby runner (`0x00787770`, [`open_lobby`]);
//! Quick Match runs the same login and then its own runner
//! (`0x0079FC40`, [`quick_match`]).
//!
//! The normal online visit has no welcome: Custom Match is its mode, so
//! Internet and every return to mode 0 go straight to its sign-in `0x10F`,
//! whose Back leaves WOL. Its lobby's Quick Match runs the Quick Match runner
//! and comes back to the lobby. Native diagnostics keep the retail welcome.
//!
//! The WOLAPI COM object, its servers and its credential store are outside
//! the shell: they meet it only through [`WolServiceRequest`] /
//! [`WolServiceEvent`]. Production uses VERA's authenticated HTTPS lobby and
//! UDP relay through [`WolProvider::Online`]. The unavailable and controlled
//! providers preserve the original missing-component path and test boundaries.

pub mod buddies;
pub mod buddy;
pub mod leaf;
pub use vera20k_app_services::app::shell_wol::live_service;
pub use live_service::LauncherSignIn;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::ui_sound::UiSounds;
pub use live_service::lobby_get;
pub mod lobby;
pub use vera20k_app_services::app::shell_wol::lobby_phrases;
pub mod login;
pub mod login_info;
pub mod my_info;
pub mod options;
pub mod page;
pub mod persona;
pub mod player_card;
pub mod quick_match;
pub mod service;
pub mod translation;

pub use live_service::OnlineCleanup;
pub use live_service::{
    DecodedRelayGrant, decode_external_relay_grant, decode_external_watch_grant,
    relay_ticket_is_watch,
};
pub use login::{account_form_layout, login_layout, status_key as login_status_key};
pub use service::{
    NET_STATUS_LOST, SERVER_STATUS_READY, WolApiStatus, WolHighScoreRecord, WolLadderRecord,
    WolLoginAccepted, WolMatch, WolProvider, WolServer, WolServerList, WolServiceEvent,
    WolServiceRequest,
};

/// A shell-dialog teardown slide requested by a WOL page, together with what
/// commits when the slide ends.
#[derive(Debug, Clone)]
pub enum WolSlide {
    WelcomeToMainMenu,
    WelcomeMode(WolMode),
    LoginClose(u16),
    MyInfoClose(u16),
    OptionsClose(
        Option<(
            crate::ui::wol_options::WolPreferences,
            crate::ui::chat_translation::ChatTranslation,
        )>,
    ),
    OptionsOpenSound,
    SoundBack,
    AutoLogin(crate::ui::wol_persona::AutoLoginAnswer),
    AddBuddy { yes: bool, ask_again: bool },
    Locale(i32),
    BuddyClose(u16),
    LobbyBack,
    LobbyOptions,
    LobbyRunnerSwitch(WolMode),
    LobbyHide,
    LobbyCreate { observe: bool },
}

/// Entry-layer side effects accumulated by WOL page and service handlers for
/// `online_driver::wol` to apply at the Entry boundary.
#[derive(Default)]
pub struct WolEffects {
    pub sounds: UiSounds,
    pub in_match_rows: Vec<String>,
    /// Pages received in a match, `(pager, text)`: VERA's chat box takes
    /// them as PMs; without it each is a Grey row `(pager) text`.
    pub in_match_pages: Vec<(String, String)>,
    pub in_match_connection_lost: bool,
    pub return_from_wol: bool,
    slide: Option<WolSlide>,
    pub leave_setup: Option<crate::ui::multiplayer_setup::SetupDialog>,
}

impl WolEffects {
    /// Queue a dialog slide transition, keeping the first accepted transition
    /// in a batch (matching `ShellTransitionOutcome::AlreadyLeaving`).
    pub fn request_slide(&mut self, slide: WolSlide) {
        self.slide.get_or_insert(slide);
    }

    pub fn take_slide(&mut self) -> Option<WolSlide> {
        self.slide.take()
    }

    #[cfg(test)]
    pub(crate) fn slide(&self) -> Option<&WolSlide> {
        self.slide.as_ref()
    }
}

/// Disjoint mutable borrows of the WOL/online shell sub-owners used by
/// multi-page WOL session flows.
pub struct WolShellOwners<'a> {
    pub chrome: &'a mut crate::app::frontend::shell_chrome::ShellChromeOwner,
    pub main_menu: &'a mut crate::app::frontend::frontend_owners::MainMenuOwner,
    pub skirmish_shell_state: &'a mut crate::ui::skirmish_shell::SkirmishShellState,
    pub skirmish_aux: &'a mut crate::app::frontend::frontend_owners::SkirmishAuxOwner,
    pub multiplayer_shell_runtime:
        &'a mut crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    pub wol: &'a mut Option<WolVisit>,
    pub launcher_sign_in: &'a LauncherSignIn,
    pub wol_account: &'a mut crate::app::frontend::online_owners::WolAccountOwner,
    pub lan: &'a mut Option<crate::app::shell_lan::LanShellRuntime>,
    pub network_setup_protocol: &'a mut Option<NetworkSetupProtocol>,
    pub multiplayer_setup: &'a mut crate::app::frontend::online_owners::MultiplayerSetupOwner,
    pub room_prefs: &'a mut crate::app::frontend::online_owners::OnlineRoomPrefsOwner,
    pub wol_art: &'a mut crate::app::frontend::online_owners::WolArtOwner,
    pub wol_buddies: &'a mut buddies::WolBuddies,
    pub wol_lobby_globals: &'a mut lobby::WolLobbyGlobals,
    pub wol_preferences: &'a mut crate::app::frontend::online_owners::WolPreferencesOwner,
    pub login_info: &'a mut login_info::LoginInfo,
    pub mods: &'a crate::app::mods::Mods,
}

impl WolShellOwners<'_> {
    pub fn chat_targets(&mut self) -> crate::app::shell_lan::ChatTargets<'_> {
        crate::app::shell_lan::ChatTargets {
            route: self.chrome.shell_route(),
            lan: Some(self.lan),
            multiplayer_setup: self.multiplayer_setup,
            wol: self.wol,
        }
    }
}

/// Process and match-setup runtime owners lent to WOL session flows.
pub struct WolRuntime<'a> {
    pub platform: &'a mut crate::app::state::PlatformState,
    pub config: &'a crate::app::config::Config,
    pub renderer: &'a RendererState,
    pub shell_art: &'a mut ShellArt,
    pub dialogs: &'a mut DialogController,
    pub shell_layout: &'a ShellLayout,
    pub maps: &'a crate::app::maps::Maps,
    pub session: &'a mut crate::app::match_runtime::session::MatchSession,
    pub session_mode: crate::app::match_runtime::session::SessionMode,
    pub sim_runtime: &'a mut crate::app::match_runtime::sim_host::SimHost,
    pub lan_service: &'a mut Option<crate::app::lan_service::LanService>,
    pub shell_rules: &'a mut crate::app::shell_rules::ShellRules,
    pub process_assets: &'a mut ProcessAssets,
    pub strings: &'a Strings,
    pub settings: &'a mut RetailOptionsProfile,
    pub audio: &'a mut AppAudioRuntime,
    pub random: &'a mut crate::app::process_random::ProcessRandom,
    pub cursor_px: (i32, i32),
}

/// The wait box's reveal timer and the login drop list's scroll repeats;
/// the caller schedules the earliest deadline with the other shell timers.
pub fn poll_ui(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    wol_page_takes_input: bool,
) -> Option<crate::util::time::Instant> {
    login::poll_saved_credentials(
        owners.wol.as_mut(),
        owners.wol_account,
        rt.dialogs,
        rt.renderer,
        &rt.platform.window,
    );
    login::sync_autofill(owners.wol.as_ref(), rt.dialogs, rt.renderer);
    login::poll_autofill(
        owners.wol.as_mut(),
        owners.wol_account,
        rt.dialogs,
        rt.renderer,
        &rt.platform.window,
    );
    let wait_at = service::poll_wait(owners, rt, effects, wol_page_takes_input);
    if effects.return_from_wol {
        return None;
    }
    let leaf_at = {
        let open = leaf_lists_open(owners.wol.as_ref(), rt.dialogs);
        leaf::poll(rt.dialogs, &rt.platform.window, open)
    };
    let buddy_at = buddy::poll(
        owners.wol.as_mut(),
        owners.wol_buddies,
        rt.dialogs,
        &rt.platform.window,
        rt.strings,
        rt.renderer,
    );
    let scroll_at = page::poll_scroll_repeat(owners.wol.as_ref(), rt.dialogs, &rt.platform.window);
    let lobby_at = lobby::poll(owners, rt, effects, wol_page_takes_input);
    if effects.return_from_wol {
        return None;
    }
    let qm_at = quick_match::poll(owners, rt, effects);
    [wait_at, leaf_at, buddy_at, scroll_at, lobby_at, qm_at]
        .into_iter()
        .flatten()
        .min()
}

/// The login, persona and My Information pages' scrollbar repeats run.
fn leaf_lists_open(wol: Option<&WolVisit>, dialogs: &DialogController) -> bool {
    matches!(
        wol.map(|visit| &visit.page),
        Some(
            WolPage::Login(_)
                | WolPage::AutoLoginQuery
                | WolPage::Locale(_)
                | WolPage::AddBuddyQuery(_)
                | WolPage::MyInformation(_)
        )
    ) || options::translate_popup(wol, dialogs).is_some()
}

/// `0x0077DED0`, called only at `WOL_Main` entry (`0x0077B307`): the
/// nine `[WOnline]` values from VERA.INI, then `[MultiPlayer] ObserverMode`
/// (`0x005EE190`). The profile holds what VERA.INI says, so the chat
/// filter toggles of the last visit revert here.
pub fn read_wol_settings(
    wol_preferences: &mut crate::app::frontend::online_owners::WolPreferencesOwner,
    multiplayer_shell_runtime: &mut crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    options_profile: &RetailOptionsProfile,
) {
    wol_preferences.set(options_profile.wol_preferences());
    multiplayer_shell_runtime.reload_observer_mode();
}

/// `0x0077E110`: at `WOL_Main` entry (`0x0077B31D`, whose music half runs
/// inside `enter_wol_lobby_music`), at every mode-loop pass (`0x0077B402`)
/// and after WOL Options closes. `0x005EE350(0)` re-applies the observer
/// toggle to the open `0x116`/`0x113`/`0xBB`; at these points none is open
/// (a returning `0x113` is rebuilt from the toggle), so it is not run.
pub fn apply_wol_preferences(
    wol: Option<&mut WolVisit>,
    wol_preferences: &crate::app::frontend::online_owners::WolPreferencesOwner,
    audio: &mut AppAudioRuntime,
) {
    send_wol_preferences(wol, wol_preferences);
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    let lobby_music = wol_preferences.get().lobby_music != 0;
    audio.apply_wol_lobby_music_rule(lobby_music, now_ms);
}

/// `0x0077E110`'s first half: with the WOLAPI object it sends the language
/// filter (API+0x7C) and then find/page (API+0x68), whose results are
/// ignored.
fn send_wol_preferences(
    mut wol: Option<&mut WolVisit>,
    wol_preferences: &crate::app::frontend::online_owners::WolPreferencesOwner,
) {
    let live = wol_preferences.get();
    if wol.as_deref().is_some_and(|visit| visit.api) {
        service::request(
            wol.as_deref_mut(),
            WolServiceRequest::SetLangFilter(live.lang_filter),
        );
        service::request(
            wol,
            WolServiceRequest::SetFindPage {
                find: live.allow_find,
                page: live.allow_page,
            },
        );
    }
}

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::NetworkSetupProtocol;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::page::PageEvent;
use crate::ui::wol_login::{WolCredential, WolLoginState};
use crate::ui::wol_shell::{
    WOL_WELCOME_DIALOG, WolMode, WolWaitBox, WolWelcomeAction, action_for_control,
};

/// The custom lobby `0x113`'s controller identity.
pub const WOL_LOBBY_DIALOG: DialogResourceId = DialogResourceId(0x0113);

/// What one WOL page is showing.
#[derive(Debug, Clone)]
pub enum WolPage {
    /// The welcome `0x10E`.
    Welcome,
    /// A dialog has closed and the flow runs over the empty shell backdrop
    /// (`Shell__DrawEmptyBackdrop`), with the wait box `0xC4` while a
    /// service request is outstanding.
    Backdrop { wait: Option<WolWaitBox> },
    /// The login `0x10F`.
    Login(Box<WolLoginState>),
    /// A message box over the backdrop and what its close leads to.
    Message {
        message: crate::ui::shell::modal::ShellBox,
        then: WolBoxThen,
    },
    /// The custom lobby `0x113` (its runner belongs to the lobby chain).
    Lobby,
    /// WOL Options `0x2BC` (and its Sound Options `0xD6`) over the hidden
    /// lobby.
    Options(Box<options::WolOptionsPage>),
    /// The auto-login query `0x112` after a dialog login.
    AutoLoginQuery,
    /// The locale page `0xFE` during the connect.
    Locale(Box<crate::ui::wol_persona::WolLocalePage>),
    /// My Information `0x114` (welcome mode 6).
    MyInformation(Box<crate::ui::wol_my_info::WolMyInfoPage>),
    /// The Buddy List `0x116` (mode 5); its runner's records stay in the
    /// visit's [`lobby::WolLobby`].
    Buddy(Box<buddy::BuddyDialog>),
    /// Quick Match's `0x117` (mode 1); its runner's records stay in the
    /// visit's [`lobby::WolLobby`].
    QuickMatch(Box<quick_match::QuickMatchDialog>),
    /// Quick Match's postmatch add-buddy query `0x122`.
    AddBuddyQuery(Box<persona::AddBuddyQuery>),
}

/// What follows a WOL message box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WolBoxThen {
    /// `WOL_Main` returns this result (-2 or -1) and leaves WOL.
    Leave(i32),
    /// The login flow returned 0: the welcome runs again.
    Welcome,
    /// The silent auto-login connect failed without a Yes/No result: the
    /// flow goes on to `0x10F`.
    Login,
}

/// One visit to Westwood Online, from Internet until `WOL_Main` returns.
#[derive(Debug)]
pub struct WolVisit {
    /// The shuffle flag `WOL_Main` saved on entry (`0x0077B30C`); restored
    /// only when the visit ends.
    saved_shuffle: bool,
    /// `[0xA8B244]`; `None` is mode 0.
    mode: Option<WolMode>,
    /// `[0xA8B248]`: the mode the Buddy List runner returns to (0, 4 or 6).
    /// VERA: also 4 for a Quick Match runner the online lobby started.
    return_mode: Option<WolMode>,
    /// Login category `[0xB73678]`: set once the login flow returned 1.
    authenticated: bool,
    /// `[0xAC116C]`: the WOLAPI object exists. Created by `0x00786390`
    /// and released only when the visit ends (`0x0077B532` -> `0x00786080`).
    api: bool,
    page: WolPage,
    /// Server records of the last list (`0xB778D8` count, `0xF8` records)
    /// and the selected record `[0xB76468]` (-1 for none).
    servers: Vec<WolServer>,
    selected_server: i32,
    awaiting: service::Awaiting,
    /// The login flow between its connect and its return.
    flow: Option<service::LoginFlow>,
    provider: WolProvider,
    /// Full retail controls belong to explicit native UI captures only.
    legacy_ui: bool,
    /// [`ShellLayout::wide`], for the layouts that see the visit alone.
    wide_menus: bool,
    live_service: Option<live_service::LiveService>,
    /// VERA: the report of a match that failed while the poll starting it had
    /// the service out ([`keep_network_report`]).
    start_report: Option<serde_json::Value>,
    requests: Vec<WolServiceRequest>,
    /// Latest account form submission, including one still queued for the next poll.
    account_attempt: u64,
    /// The WOLAPI credential store as the service last reported it.
    credentials: Vec<WolCredential>,
    /// `[0xB77AD0]`: the text the login sinks leave for `0x00786EF0`.
    last_error: Option<&'static str>,
    /// `[0xB77DF8]`: the login result code.
    last_login_result: Option<u32>,
    /// `[0xB73AE0]`: the message of the day from a successful login.
    motd: Option<String>,
    /// `[0xB77E30]`: the last user who paged us, the `/reply` target.
    last_pager: Option<String>,
    /// `[0xB77DC1]`: a WOL match runs. Set when the runner hands over to
    /// the match and cleared on runner entry (`0x00787973`); the chat sinks
    /// show nothing while it is set.
    in_game: bool,
    /// VERA: why the last online match ended, until the chat the player
    /// lands in exists.
    problem_line: Option<String>,
    /// VERA: whether the online lobby lets players watch matches, as its
    /// list of them last answered (docs/en/lobby-protocol.md "Watching"); `None`
    /// before the first answer.
    lobby_watches: Option<bool>,
    /// VERA: the lobby lets a room's players visit the public lobby, as
    /// its sign-in answered (docs/en/lobby-protocol.md "Visiting the lobby").
    lobby_visits: bool,
    /// VERA: the lobby takes Multiplayer Campaign rooms: its sign-in offered
    /// `campaign_rooms` and it has refused no campaign room's options since.
    lobby_campaign_rooms: bool,
    lobby_official_rulesets: bool,
    /// VERA: the lobby takes the host's Auto-ready in a room's options, as
    /// its sign-in answered (docs/en/lobby-protocol.md "Auto-ready").
    lobby_auto_ready_option: bool,
    /// VERA: the lobby takes Computer Takeover in a room's options, as its
    /// sign-in answered (docs/en/lobby-protocol.md "Computer Takeover").
    lobby_computer_takeover: bool,
    /// VERA: the lobby turns the in-match chat box on in its matches, as
    /// its sign-in answered (docs/en/lobby-protocol.md "Chat box").
    lobby_chat_box: bool,
    /// VERA: the lobby carries the host's call for Accept, as its sign-in
    /// answered (docs/en/lobby-protocol.md "Start prompt").
    lobby_start_prompt: bool,
    /// `![0xB77DC0]`: connected to a server. A WOLAPI creation
    /// (`0x00786485`) and a failed login clear it, a connect sets it, and a
    /// lost connection outside a match clears it.
    connected: bool,
    /// `[0xB77DC2]`: the connection was lost. The next runner entry logs in
    /// again (`0x007879B6`); a successful login clears it (`0x007A559D`).
    disconnected: bool,
    /// A re-login on runner entry is running; it continues that runner,
    /// post-match or not. A failed login ends the runner instead.
    relogin: Option<bool>,
    /// `[0xB76E28]`: the name the last locate (`0x0078A470`) asked for; the
    /// find sink formats its answer with it and clears it.
    locate_name: Option<String>,
    /// The locale table `0xB76530`, keyed by the ASCII-lowered name the
    /// tooltip `0x00780A90` looks up with (`0x007B5B30`); `0x00780110`
    /// clears it.
    locales: std::collections::HashMap<String, i32>,
    /// The lobby's locale queue `0xB765F8` (filled at `0x007A73C8` and
    /// `0x007A6495`) and FIFO in-flight batches (ASCII-lowered names) so a
    /// partial server reply still releases every name in its batch.
    locale_queue: std::collections::VecDeque<String>,
    locale_in_flight_batches: std::collections::VecDeque<(Option<u64>, Vec<String>)>,
    /// The custom lobby runner; kept hidden while C2/C9 run over it.
    lobby: Option<Box<lobby::WolLobby>>,
    /// A chat lobby was joined earlier in this visit: the picker passes
    /// over crowded lobbies (`0x00788180`).
    lobby_joined_before: bool,
    /// `[0xB77DE4]`: the user's squad id, written by the squad sink while
    /// its own request is out (`[0xB77DE0]`). `[0xB77DDC]` counts the
    /// requests out. The tag `[0xB77A94]` has no reader.
    squad_id: i32,
    squad_own_pending: bool,
    squad_requests: u32,
    /// The page dialog `0xCF` over `0x113`, C2 or C9.
    page_dialog: Option<Box<crate::ui::wol_page::WolPageDialog>>,
    /// The modeless page-received dialog `0x11E`.
    page_received: Option<Box<crate::ui::wol_page::WolPageReceived>>,
    /// The Quick Match runner's globals; the opponent outlives the runner.
    quick_match: quick_match::QuickMatchGlobals,
    /// An external launch's relay match (docs/en/spawn.md) instead of a visit
    /// the Internet button opened.
    spawned: Option<live_service::SpawnedVisit>,
}

/// [`WolVisit::wide_pages`] of the visit, if there is one.
pub fn wide_pages(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(WolVisit::wide_pages)
}

impl WolVisit {
    /// In a match with a WOLAPI object: VERA's chat box can add a player to
    /// the service's buddy list.
    pub fn buddies_in_match(&self) -> bool {
        self.api && self.in_game
    }

    /// In a match of a lobby that offers `chat_box`: the in-match chat box
    /// is on whatever the player's own setting.
    pub fn chat_box_in_match(&self) -> bool {
        self.lobby_chat_box && self.in_game
    }

    fn open(saved_shuffle: bool) -> Self {
        Self {
            saved_shuffle,
            mode: None,
            return_mode: None,
            authenticated: false,
            api: false,
            page: WolPage::Welcome,
            servers: Vec::new(),
            selected_server: 0,
            awaiting: service::Awaiting::Nothing,
            flow: None,
            provider: WolProvider::Unavailable,
            legacy_ui: false,
            wide_menus: false,
            live_service: None,
            start_report: None,
            requests: Vec::new(),
            account_attempt: 0,
            credentials: Vec::new(),
            last_error: None,
            last_login_result: None,
            motd: None,
            last_pager: None,
            in_game: false,
            problem_line: None,
            lobby_watches: None,
            lobby_visits: false,
            lobby_campaign_rooms: false,
            lobby_official_rulesets: false,
            lobby_auto_ready_option: false,
            lobby_computer_takeover: false,
            lobby_chat_box: false,
            lobby_start_prompt: false,
            connected: false,
            disconnected: false,
            relogin: None,
            locate_name: None,
            locales: Default::default(),
            locale_queue: Default::default(),
            locale_in_flight_batches: Default::default(),
            lobby: None,
            lobby_joined_before: false,
            squad_id: 0,
            squad_own_pending: false,
            squad_requests: 0,
            page_dialog: None,
            page_received: None,
            quick_match: Default::default(),
            spawned: None,
        }
    }

    /// Whether the visit's pages go wide: the normal online visit's.
    pub fn wide_pages(&self) -> bool {
        self.wide_menus && self.modern_ui()
    }

    /// Enqueues `name` in the lobby's locale queue (`0xB765F8`) when the
    /// WOLAPI object is live and its locale is neither known nor already
    /// pending.
    pub(super) fn queue_locale(&mut self, name: &str) {
        if !self.api || name.is_empty() {
            return;
        }
        let key = name.to_ascii_lowercase();
        if self.locales.contains_key(&key)
            || self
                .locale_in_flight_batches
                .iter()
                .any(|(_, batch)| batch.iter().any(|pending| pending == &key))
            || self
                .locale_queue
                .iter()
                .any(|queued| queued.eq_ignore_ascii_case(name))
        {
            return;
        }
        self.locale_queue.push_back(name.to_owned());
    }

    /// Drains the lobby's locale queue (`0xB765F8`) into bounded
    /// `RequestLocales` batches.
    pub(super) fn flush_locale_queue(&mut self) {
        const LOCALE_BATCH_LIMIT: usize = 20;
        while !self.locale_queue.is_empty() {
            let count = self.locale_queue.len().min(LOCALE_BATCH_LIMIT);
            let names: Vec<String> = self.locale_queue.drain(..count).collect();
            self.request_locales(names);
        }
    }

    /// Login, profile refresh and lobby requests share one response stream.
    /// Track every request, including forced refreshes of already known names.
    fn request_locales(&mut self, names: Vec<String>) {
        self.locale_in_flight_batches
            .push_back((None, names.iter().map(|name| name.to_ascii_lowercase()).collect()));
        self.requests.push(WolServiceRequest::RequestLocales { names });
    }

    /// Successful replies arrive as ordered events. An HTTP failure can
    /// overtake events, so associate it with the exact outgoing batch.
    pub fn bind_locale_request(&mut self, names: &[String], id: u64) {
        if let Some((pending, _)) = self.locale_in_flight_batches.iter_mut().find(|(id, batch)| {
            id.is_none() && batch.len() == names.len()
                && batch.iter().zip(names).all(|(a, b)| a.eq_ignore_ascii_case(b))
        }) {
            *pending = Some(id);
        }
    }

    pub fn refuse_locale_request(&mut self, id: u64) {
        self.locale_in_flight_batches.retain(|(pending, _)| *pending != Some(id));
    }

    /// Clears queued and in-flight locale requests on reset, disconnect, or logout.
    pub(super) fn clear_locale_queue(&mut self) {
        self.locale_queue.clear();
        self.locale_in_flight_batches.clear();
    }

    /// Releases the oldest in-flight locale batch when a `UserLocales` reply
    /// arrives (even if the server omitted offline users from the reply).
    pub(super) fn finish_locale_batch(&mut self) {
        let _ = self.locale_in_flight_batches.pop_front();
    }

    pub fn set_wide_menus(&mut self, wide: bool) {
        self.wide_menus = wide;
    }

    pub fn page(&self) -> &WolPage {
        &self.page
    }

    pub fn page_mut(&mut self) -> &mut WolPage {
        &mut self.page
    }

    pub fn modern_ui(&self) -> bool {
        !self.legacy_ui
    }

    /// Diagnostics select their presentation independently of the service.
    pub fn set_legacy_ui(&mut self, legacy: bool) -> bool {
        let changed = self.legacy_ui != legacy;
        self.legacy_ui = legacy;
        changed
    }

    pub fn take_service_requests(&mut self) -> Vec<WolServiceRequest> {
        std::mem::take(&mut self.requests)
    }

    /// Pending shell requests only; diagnostics never inspect credentials or payloads.
    pub fn pending_service_request_count(&self) -> usize {
        self.requests.len()
    }

    pub fn mode(&self) -> Option<WolMode> {
        self.mode
    }

    pub fn authenticated(&self) -> bool {
        self.authenticated
    }

    pub fn motd(&self) -> Option<&str> {
        self.motd.as_deref()
    }

    pub fn return_mode(&self) -> Option<WolMode> {
        self.return_mode
    }

    pub fn wait_box(&self) -> Option<&WolWaitBox> {
        match &self.page {
            WolPage::Backdrop { wait } => wait.as_ref(),
            WolPage::Lobby | WolPage::QuickMatch(_) => self.lobby.as_ref()?.wait.as_ref(),
            _ => None,
        }
    }

    pub fn message(&self) -> Option<&crate::ui::shell::modal::ShellBox> {
        match &self.page {
            WolPage::Message { message, .. } => Some(message),
            WolPage::Lobby | WolPage::QuickMatch(_) => self.lobby.as_ref()?.message(),
            _ => None,
        }
    }

    /// The custom lobby runner while the visit has one.
    pub fn lobby(&self) -> Option<&lobby::WolLobby> {
        self.lobby.as_deref()
    }

    pub fn lobby_mut(&mut self) -> Option<&mut lobby::WolLobby> {
        self.lobby.as_deref_mut()
    }

    /// A wait box owns input (shown or still hidden): the pages under it
    /// take none.
    fn waiting(&self) -> bool {
        match &self.page {
            WolPage::Backdrop { .. } => true,
            WolPage::Lobby | WolPage::QuickMatch(_) => self.wait_box().is_some(),
            _ => false,
        }
    }

    pub fn login(&self) -> Option<&WolLoginState> {
        match &self.page {
            WolPage::Login(login) => Some(login),
            _ => None,
        }
    }

    pub fn open_spawned_online() -> Self {
        let mut visit = Self::open(false);
        visit.provider = WolProvider::Online;
        visit.page = WolPage::Backdrop { wait: None };
        visit.spawned = Some(live_service::SpawnedVisit::default());
        visit
    }

    pub fn provider(&self) -> WolProvider {
        self.provider
    }

    pub fn live_service(&self) -> Option<&live_service::LiveService> {
        self.live_service.as_ref()
    }

    pub fn send_watch_chat(&mut self, text: &str) -> live_service::WatchChatSend {
        self.live_service
            .as_mut()
            .map_or(live_service::WatchChatSend::NotWatching, |service| {
                service.send_watch_chat(text)
            })
    }

    pub fn take_live_service(&mut self) -> Option<live_service::LiveService> {
        self.start_report = None;
        self.live_service.take()
    }

    /// The report of a start that failed since the service was taken.
    pub fn take_start_report(&mut self) -> Option<serde_json::Value> {
        self.start_report.take()
    }

    pub fn set_live_service(&mut self, service: live_service::LiveService) {
        self.live_service = Some(service);
    }

    pub fn spawned(&self) -> Option<&live_service::SpawnedVisit> {
        self.spawned.as_ref()
    }

    pub fn spawned_mut(&mut self) -> Option<&mut live_service::SpawnedVisit> {
        self.spawned.as_mut()
    }

    pub fn awaiting(&self) -> &service::Awaiting {
        &self.awaiting
    }

    pub fn account_attempt(&self) -> u64 {
        self.account_attempt
    }

    pub fn connected(&self) -> bool {
        self.connected
    }

    pub fn set_authenticated(&mut self, value: bool) {
        self.authenticated = value;
    }

    pub fn set_connected(&mut self, value: bool) {
        self.connected = value;
    }

    pub fn requests_mut(&mut self) -> &mut Vec<WolServiceRequest> {
        &mut self.requests
    }

    pub fn locales(&self) -> &std::collections::HashMap<String, i32> {
        &self.locales
    }

    pub fn replace_lobby_watches(&mut self, watches: bool) -> Option<bool> {
        self.lobby_watches.replace(watches)
    }

    pub fn set_lobby_campaign_rooms(&mut self, value: bool) {
        self.lobby_campaign_rooms = value;
    }

    pub fn take_problem_line(&mut self) -> Option<String> {
        self.problem_line.take()
    }

    pub fn saved_shuffle(&self) -> bool {
        self.saved_shuffle
    }

    pub fn match_returned(
        &mut self,
        report: live_service::MatchReport,
        now: crate::util::time::Instant,
        back_to_room: bool,
    ) {
        if self.provider != WolProvider::Online {
            return;
        }
        if let Some(service) = self.live_service.as_mut() {
            service.set_back_to_room(back_to_room);
            service.match_returned(report, now);
        } else if !self.requests.contains(&WolServiceRequest::MatchReturned) {
            // poll holds the SAME service across HTTP callbacks. Loading abort
            // can reenter the lobby there; retain its semantic intent before
            // new join/create requests, without copying the match or retry ID.
            self.requests.insert(0, WolServiceRequest::MatchReturned);
        }
    }

    /// The game closes before the shell return finished this visit's lobby
    /// match: the match finishes with `report`, the result the game recorded
    /// for the player who left, and asks for no room back.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn match_left_for_exit(
        &mut self,
        report: live_service::MatchReport,
        now: crate::util::time::Instant,
    ) {
        self.match_returned(report, now, false);
    }
}

/// The authenticated match identity retained by the existing live service.
pub fn online_match_id(wol: Option<&WolVisit>) -> Option<&str> {
    wol?.live_service.as_ref()?.match_id()
}

/// The online match's replay is written: the lobby may show it (`[VERA] ShareReplays`).
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn share_replay(wol: Option<&mut WolVisit>, path: &std::path::Path) {
    if let Some(service) = wol.and_then(|visit| visit.live_service.as_mut()) {
        service.share_replay(path);
    }
}

/// This game's relay pass lapsed by `now_ms` (frame_pacer::wall_clock_ms).
pub fn relay_pass_lapsed(wol: Option<&WolVisit>, now_ms: u32) -> bool {
    wol.and_then(|visit| visit.live_service.as_ref())
        .is_some_and(|service| service.relay_pass_lapsed(now_ms))
}

/// The report of the online match whose transport just returned, for that
/// match's `finish` (docs/en/lobby-protocol.md). The poll that starts a match
/// has the service out and holds the match only afterwards: a start that
/// fails there leaves its report to [`WolVisit::take_start_report`].
pub fn keep_network_report(
    wol: Option<&mut WolVisit>,
    report: &crate::app::match_runtime::network_quality::NetworkQualityReport,
) {
    if let Some(visit) = wol
        && let Ok(report) = serde_json::to_value(report)
    {
        match visit.live_service.as_mut() {
            Some(service) => service.keep_network_report(report),
            None => visit.start_report = Some(report),
        }
    }
}

/// The external launch's match returned or failed: report it, then quit.
/// False when this launch has no spawned online visit.
pub fn end_spawned_match(wol: Option<&mut WolVisit>) -> bool {
    let Some(spawned) = wol.and_then(|visit| visit.spawned.as_mut()) else {
        return false;
    };
    spawned.begin_exit(crate::util::time::Instant::now());
    true
}

/// The live guest can accept once the room inputs are verified and the host's
/// published options echo its local choices.
pub fn local_options_ready(
    wol: Option<&WolVisit>,
    session: &crate::app::match_runtime::session::MatchSession,
) -> bool {
    let Some(visit) = wol.filter(|visit| visit.provider == WolProvider::Online) else {
        return true;
    };
    let current_room = lobby::current_channel(Some(visit)).map(|channel| channel.name);
    visit
        .live_service
        .as_ref()
        .is_some_and(|service| service.local_options_ready(session, current_room.as_deref()))
}

pub fn match_returned(
    wol: Option<&mut WolVisit>,
    external_launch: &crate::app::external_launch::ExternalLaunch,
    session: &crate::app::match_runtime::session::MatchSession,
) {
    let report = live_service::match_report(external_launch);
    let back_to_room = session.awaiting_wol_room_return();
    if let Some(visit) = wol {
        visit.match_returned(report, crate::util::time::Instant::now(), back_to_room);
    }
}

/// `[0xB77E30]`, the `/reply` target of every WOL chat edit.
pub fn last_pager(wol: Option<&WolVisit>) -> Option<&str> {
    wol?.last_pager.as_deref()
}

/// A WOL chat edit sent `line`: a locate (`0x0078A470`) keeps its name in
/// `[0xB76E28]` for the find sink.
pub fn chat_sent(wol: Option<&mut WolVisit>, line: &crate::ui::wol_chat::WolChatLine) {
    if let crate::ui::wol_chat::WolChatLine::Locate { name } = line
        && let Some(visit) = wol
    {
        visit.locate_name = Some(String::from_utf16_lossy(name));
    }
}

/// The online visit is an external launch's relay match: its shell takes no
/// input, and its end reports the result instead of re-entering the lobby.
pub fn spawned_visit(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.spawned.is_some())
}

pub fn host_start_rules_ready(
    wol: Option<&WolVisit>,
    session: &crate::app::match_runtime::session::MatchSession,
    assets: &crate::app::process_assets::ProcessAssets,
) -> bool {
    let official = session.network_return_context()
        == Some(crate::app::match_runtime::session::NetworkReturnContext::Wol)
        && wol
            .is_some_and(|visit| visit.provider == WolProvider::Online && visit.spawned.is_none());
    !official || assets.official_start_inputs_active(session.room_ini_inputs())
}

/// `[0xB77DC1]`: a WOL match runs.
pub fn in_match(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.in_game)
}

/// VERA: whether the online lobby lets players watch matches, as its list of
/// them last answered (docs/en/lobby-protocol.md "Watching"); `None` before the
/// first answer.
impl WolVisit {
    pub fn lobby_watches(&self) -> Option<bool> {
        self.lobby_watches
    }
}

/// VERA: whether the online lobby takes the host's Auto-ready in a room's
/// options (`auto_ready_option`).
pub fn lobby_auto_ready_option(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.lobby_auto_ready_option)
}

/// VERA: whether the online lobby takes Computer Takeover in a room's options
/// (`computer_takeover`).
pub fn lobby_computer_takeover(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.lobby_computer_takeover)
}

/// VERA: whether the online lobby carries the host's call for Accept to the
/// guests who have not accepted (`start_prompt`).
pub fn lobby_start_prompt(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.lobby_start_prompt)
}

/// VERA: whether the online lobby takes Multiplayer Campaign rooms.
pub fn lobby_campaign_rooms(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.lobby_campaign_rooms)
}

/// VERA: whether the online lobby lets a room's players visit the public
/// lobby, as its sign-in answered; a lobby from before it does not.
pub fn lobby_visits(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.lobby_visits)
}

/// A WOL box (`0x005E2CD0` style 0) with a CSF body.
pub fn message_box(strings: &Strings, key: &str) -> crate::ui::shell::modal::ShellBox {
    service::message_box(strings, strings.text(key), false)
}

/// Start Game Now's abort (`0x00794D13..0x00794E64`): `0x130` closes,
/// `[0xB77DC1]` is set and the game channel is left (API+0x24 at
/// `0x00794E00`); event 6 then ends the runner (`0x00787F49..0x00787F95`,
/// one more leave), every dialog closes and `WOL_Main` runs mode 0, whose
/// category change logs out before the welcome.
/// RESIDUAL: the Buddy List runner's handling of event 6 is not traced; it
/// ends the same way here.
pub fn start_aborted(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    crate::app::shell_network_setup::abandon_for_wol_runner(
        rt.shell_art,
        owners.wol.as_ref(),
        owners.multiplayer_shell_runtime,
        owners.multiplayer_setup,
        owners.network_setup_protocol,
        owners.skirmish_shell_state,
        rt.shell_layout,
        rt.maps,
        rt.lan_service,
        rt.session,
        rt.session_mode,
    );
    if let Some(visit) = owners.wol.as_mut() {
        visit.in_game = true;
    }
    lobby::start_aborted(owners, rt, effects);
}

/// `0x00785EA0`: `[0xB77DC0]` set (not connected), the WOLAPI logout
/// (API+0x34), `0x11E` and the wait box close. The caller clears the
/// login category `[0xB73678]`.
/// RESIDUAL: the logout's wait (`TXT_WOL_LOGGING_OUT` behind the hidden
/// `0xC4`, up to five events for event 0 or 9) is not modelled; it shows
/// only after 7 s.
fn logout(visit: &mut WolVisit) {
    visit.connected = false;
    visit.clear_locale_queue();
    visit.requests.push(service::WolServiceRequest::Logout);
    visit.page_received = None;
}

/// VERA: show `text` in the chat this online visit next lands in.
pub fn hold_problem_line(wol: Option<&mut WolVisit>, text: String) {
    if let Some(visit) = wol
        && visit.provider == WolProvider::Online
    {
        visit.problem_line = Some(text);
    }
}

/// VERA: add `text` to the line waiting for the chat this online visit next
/// lands in, or let it wait alone.
pub fn add_problem_line(wol: Option<&mut WolVisit>, text: String) {
    if let Some(visit) = wol
        && visit.provider == WolProvider::Online
    {
        visit.problem_line = Some(match visit.problem_line.take() {
            Some(held) => format!("{held} {text}"),
            None => text,
        });
    }
}

/// The runner handed over to a WOL match (`[0xB77DC1]` set).
pub fn match_started(
    wol: Option<&mut WolVisit>,
    wol_art: &mut crate::app::frontend::online_owners::WolArtOwner,
) {
    let Some(visit) = wol else {
        return;
    };
    quick_match::match_starts(Some(visit), wol_art);
    visit.in_game = true;
}

/// The runner of the visit's mode after a successful login or setup Back
/// (`postmatch` false) or after a match (`postmatch` true, the state 0x11
/// flag `WOL_Main` passes on): the custom lobby runner `0x00787770`, or for
/// mode 5 the Buddy List runner `0x0079F140`, for mode 1 the Quick Match
/// runner `0x0079FC40`, or after its match `0x007A2970` (`0x0077B439`).
/// Setup Back under the Buddy List runner is its stop path back to `0x116`.
pub fn open_lobby(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    postmatch: bool,
) {
    let Some(visit) = owners.wol.as_ref() else {
        return;
    };
    if matches!(visit.mode, Some(WolMode::QuickMatch | WolMode::QuickCoop)) {
        if postmatch {
            quick_match::postmatch(owners, rt, effects);
        } else {
            quick_match::run(owners, rt);
        }
        return;
    }
    let buddy_mode = visit.mode == Some(WolMode::PlayBuddy);
    let buddy_runner = visit
        .lobby()
        .is_some_and(|lobby| lobby.runner == lobby::Runner::Buddy);
    match (buddy_mode, postmatch, buddy_runner) {
        (true, false, true) => buddy::stopped(owners, rt),
        (true, _, _) => lobby::open_runner(owners, rt, lobby::Runner::Buddy),
        (false, _, _) => lobby::open(owners, rt, effects, postmatch),
    }
}

/// `WOL_Main` with return mode 4 after a runner returned 0
/// (`0x0077B491..0x0077B4A6`): the login is kept, the mode-loop pass applies
/// and the custom lobby runner opens.
pub(super) fn reopen_lobby(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    if let Some(visit) = owners.wol.as_mut() {
        visit.mode = Some(WolMode::CustomMatch);
    }
    apply_wol_preferences(owners.wol.as_mut(), owners.wol_preferences, rt.audio);
    lobby::open(owners, rt, effects, false);
}

/// PrepareSession state 0x11 runs `WOL_Main` again. Its game-start exit
/// (`0x0077B5B5`) kept the WOLAPI object and left the shuffle flag forced
/// on, so this entry saves the flag as it is now. The settings re-read,
/// the entry apply (`0x0077B31D`, which now has the WOLAPI object), the
/// mode-loop apply (`0x0077B402`) and the lobby runner with postmatch set
/// (`0x0077B44B`) follow. PrepareSession's INTRO (`0x0052D9BF`) comes
/// before that entry, so the lobby rule replaces INTRO, not the score theme.
pub fn reenter_after_match(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    external_launch: &crate::app::external_launch::ExternalLaunch,
) {
    if let Some(visit) = owners.wol.as_mut()
        && matches!(
            visit.mode,
            Some(WolMode::QuickMatch | WolMode::QuickCoop | WolMode::PlayBuddy)
        )
    {
        // VERA's kept game room returns only to the custom lobby runner.
        rt.session.take_network_room_return();
    }
    match_returned(owners.wol.as_mut(), external_launch, rt.session);
    if !crate::app::shell_main_menu::prepare_multiplayer_settings(
        owners.main_menu,
        owners.skirmish_shell_state,
        owners.multiplayer_shell_runtime,
        rt.session,
        rt.sim_runtime,
        rt.shell_rules,
        rt.process_assets,
        rt.random,
        crate::app::match_runtime::session::SessionMode::Wol,
    ) {
        return;
    }
    persona::enter_wol_main(
        owners.wol.as_ref(),
        owners.wol_account,
        rt.config.game_config(),
    );
    read_wol_settings(
        owners.wol_preferences,
        owners.multiplayer_shell_runtime,
        rt.settings,
    );
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    let lobby_music = owners.wol_preferences.get().lobby_music != 0;
    let saved_shuffle = rt.audio.reenter_wol_lobby_music(
        rt.process_assets.manager(),
        lobby_music,
        now_ms,
    );
    if let Some(visit) = owners.wol.as_mut() {
        visit.saved_shuffle = saved_shuffle;
    }
    send_wol_preferences(owners.wol.as_mut(), owners.wol_preferences);
    apply_wol_preferences(owners.wol.as_mut(), owners.wol_preferences, rt.audio);
    open_lobby(owners, rt, effects, true);
}

/// Builds `0x10E`'s widgets once (`filled`: the persona texts its init
/// writes, `0x007989AA`) and puts them on the layout; the root.
pub fn wol_welcome_sync(
    controller: &mut DialogController,
    renderer: &RendererState,
    filled: &[(u16, String)],
) -> Option<vera20k_gui::NodeId> {
    let layout = crate::app::frontend::shell_layout::wol_welcome_layout(&renderer.gpu);
    let spec = || crate::ui::wol_shell::spec(filled);
    leaf::sync(
        controller,
        &renderer.bit_font,
        WOL_WELCOME_DIALOG,
        layout.page.scale,
        spec,
        |id| layout.rect_of(id),
    )
}

/// `0x10E`'s persona texts as its statics show them, by control id.
pub fn wol_welcome_texts(controller: &DialogController) -> Vec<(u16, String)> {
    let ids = [0x06EF, 0x06F4, 0x06F5, 0x06F0, 0x06F1, 0x0701, 0x0797];
    ids.map(|id| (id, leaf::text(controller, WOL_WELCOME_DIALOG, id)))
        .into()
}

/// The control the top dialog's pointer holds (`SetCapture`), by id.
pub fn wol_held(controller: &DialogController) -> Option<u16> {
    let node = controller.pressed_node_in(controller.top_id()?)?;
    controller
        .gui()
        .id_of(node)
        .and_then(|id| u16::try_from(id).ok())
}

pub fn wol_page_is_lobby(wol: Option<&WolVisit>) -> bool {
    matches!(wol.map(|visit| &visit.page), Some(WolPage::Lobby))
}

/// A box or the wait box (shown or still hidden) owns the input.
pub fn wol_box_owns_input(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.message().is_some() || visit.waiting())
}

/// Start Game Now's `0x130` over Quick Match's backdrop takes the input.
pub fn wol_quick_match_verify(protocol: Option<&NetworkSetupProtocol>) -> bool {
    crate::app::shell_network_setup::quick_match(protocol)
        && crate::app::shell_network_setup::verify(protocol).is_some()
}

/// VERA's Esc menu (`app::shell_menu`): the boxes, popups and player card
/// over a page keep Esc.
pub fn wol_leaves_escape(
    wol: Option<&WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
) -> bool {
    if wol_quick_match_verify(protocol) || page::open(wol) {
        return false;
    }
    let Some(visit) = wol else {
        return false;
    };
    !visit.waiting()
        && match &visit.page {
            WolPage::Login(login) => {
                login.policy == crate::ui::wol_login::LoginPolicy::Legacy && login.account.is_none()
            }
            WolPage::Lobby => visit.lobby().is_some_and(|lobby| {
                lobby.interactive() && lobby.ui.popup.is_none() && lobby.ui.card.is_none()
            }),
            WolPage::Buddy(dialog) => dialog.ui.add.is_none(),
            _ => true,
        }
}

/// State 2 (`0x0052DD57`) then `WOL_Main`: the lobby music takes over
/// (`0x0077B2D7..0x0077B31D`) and `0x10E` is created after the empty
/// backdrop (`0x00798DE0`); the normal online visit signs in instead.
pub fn open_wol_welcome_page(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    capture_provider: Option<WolProvider>,
) {
    crate::app::shell_main_menu::clear_typed_codes_for_network_session(
        owners.main_menu.main_menu_shell_state_mut(),
        rt.settings,
    );
    crate::app::shell_movies_credits::destroy_current_shell_dialog(
        owners.chrome,
        owners.main_menu,
        rt.dialogs,
    );
    // The message boxes paint from the skirmish chrome atlas.
    let _ = crate::app::shell_skirmish::ensure_skirmish_shell_chrome(
        rt.renderer,
        rt.shell_art,
        rt.process_assets,
        rt.settings,
    );
    read_wol_settings(
        owners.wol_preferences,
        owners.multiplayer_shell_runtime,
        rt.settings,
    );
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    let lobby_music = owners.wol_preferences.get().lobby_music != 0;
    let saved_shuffle = rt.audio.enter_wol_lobby_music(lobby_music, now_ms);
    let mut visit = WolVisit::open(saved_shuffle);
    visit.provider = capture_provider.unwrap_or(WolProvider::Online);
    visit.set_legacy_ui(rt.shell_layout.native_controls());
    visit.wide_menus = rt.shell_layout.wide();
    *owners.wol = Some(visit);
    // Persona I/O is selected by the new visit's provider, never a
    // previous visit (or the absence of one).
    persona::enter_wol_main(
        owners.wol.as_ref(),
        owners.wol_account,
        rt.config.game_config(),
    );
    // The first mode-loop pass (0x0077B402) applies again.
    apply_wol_preferences(owners.wol.as_mut(), owners.wol_preferences, rt.audio);
    owners.chrome.set_shell_route(ShellRoute::Wol);
    open_wol_home(owners, rt, effects);
}

/// Mode 0's page: the welcome `0x10E` (`0x00798DE0`), or for the normal
/// online visit, which has no welcome, its Custom Match sign-in. The
/// flow starts over the empty backdrop, as after the welcome's button.
fn open_wol_home(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    let Some(visit) = owners.wol.as_mut() else {
        return;
    };
    if visit.modern_ui() {
        commit_wol_action(owners, rt, effects, WolMode::CustomMatch);
        return;
    }
    visit.page = WolPage::Welcome;
    leaf::open_art(
        owners.wol_art,
        rt.shell_layout,
        rt.process_assets,
        rt.renderer,
        WOL_WELCOME_DIALOG,
    );
    rt.dialogs.reset_to(WOL_WELCOME_DIALOG);
    let filled = persona::welcome_texts(
        owners.wol.as_ref(),
        owners.wol_account,
        rt.config.game_config(),
        rt.strings,
    );
    wol_welcome_sync(rt.dialogs, rt.renderer, &filled);
}

/// The pointer on the box over the page, else on the welcome. Owner-draw
/// buttons play GUIMainButtonSound on the press (`0x00613667..0x00613771`).
fn wol_box_or_welcome_pointer(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    input_state: &crate::app::input::state::MatchInputState,
    at: leaf::Pointer,
) {
    let open = owners.wol.as_ref().and_then(|visit| match visit.message() {
        Some(message) => Some(Some(message.clone())),
        // A hidden wait box takes no pointer.
        None if visit.waiting() => Some(
            visit
                .wait_box()
                .filter(|wait| wait.shown)
                .map(|wait| wait.shell_box.clone()),
        ),
        None => None,
    });
    if let Some(open) = open {
        let top = rt.dialogs.top_id();
        if let Some(shell_box) = open.filter(|open| top == Some(open.dialog)) {
            let parts = shell_layout::shell_box_parts(&rt.renderer.gpu, &shell_box);
            let down = match at {
                leaf::Pointer::Move => None,
                leaf::Pointer::Down => Some(true),
                leaf::Pointer::Up => Some(false),
            };
            let pressed = crate::app::shell_main_menu::shell_box_pointer(
                owners.main_menu,
                rt.dialogs,
                input_state,
                &mut effects.sounds,
                &shell_box,
                &parts,
                down,
            );
            if let Some(answer) = pressed.and_then(|id| shell_box.answer(id)) {
                service::box_command(owners, rt, effects, answer);
            }
        }
        return;
    }
    if wol_welcome_sync(rt.dialogs, rt.renderer, &[]).is_none() {
        return;
    }
    // The dialog's hit test writes the status help on a move
    // (`0x00622CCB`); a pressed button holds the mouse, so none arrives
    // until the next move after its release.
    let held = rt.dialogs.pressed_node_in(WOL_WELCOME_DIALOG);
    let events = match at {
        leaf::Pointer::Move if held.is_some() => {
            owners.chrome.status_line_mut().repaint();
            Vec::new()
        }
        leaf::Pointer::Move => leaf::pointer(
            owners.chrome.status_line_mut(),
            rt.dialogs,
            &rt.platform.window,
            rt.cursor_px,
            &mut effects.sounds,
            at,
        ),
        _ => leaf::pointer_quiet(
            rt.dialogs,
            &rt.platform.window,
            rt.cursor_px,
            &mut effects.sounds,
            at,
        ),
    };
    if let Some(slide) = welcome_slide_for_events(&events) {
        effects.request_slide(slide);
    }
}

/// First accepted slide transition in a batch of welcome-page events.
fn welcome_slide_for_events(events: &[PageEvent]) -> Option<WolSlide> {
    for event in events {
        let PageEvent::Activated(id) = *event else {
            continue;
        };
        match action_for_control(id) {
            Some(WolWelcomeAction::MainMenu) => return Some(WolSlide::WelcomeToMainMenu),
            Some(WolWelcomeAction::Mode(mode)) => return Some(WolSlide::WelcomeMode(mode)),
            // No `Community` URL in the registry: nothing happens.
            Some(WolWelcomeAction::Community) | None => {}
        }
    }
    None
}

/// The pointer on `0x130`, a page dialog, the page under it, or else on
/// a box or the welcome. Quick Match and the lobby take none under a box.
pub fn wol_pointer(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    input_state: &crate::app::input::state::MatchInputState,
    input_blocked: bool,
    at: leaf::Pointer,
) {
    if wol_quick_match_verify(owners.network_setup_protocol.as_ref()) {
        let down = match at {
            leaf::Pointer::Move => None,
            at => Some(at == leaf::Pointer::Down),
        };
        let abort = crate::app::shell_network_setup::verify_pointer(
            &rt.renderer.gpu,
            owners.wol.as_ref(),
            owners.network_setup_protocol,
            rt.shell_layout,
            rt.session,
            rt.session_mode,
            rt.cursor_px,
            &mut effects.sounds,
            down,
        );
        if abort {
            start_aborted(owners, rt, effects);
        }
        return;
    }
    let boxed = wol_box_owns_input(owners.wol.as_ref());
    let move_only = at == leaf::Pointer::Move;
    let pressed = at == leaf::Pointer::Down;
    if page::open(owners.wol.as_ref()) {
        if move_only {
            page::cursor_moved(
                owners.wol.as_mut(),
                rt.dialogs,
                &rt.platform.window,
                rt.cursor_px,
                rt.renderer,
                &mut effects.sounds,
            );
        } else {
            page::mouse(
                owners.wol.as_mut(),
                owners.wol_account,
                owners.wol_lobby_globals,
                rt.dialogs,
                &rt.platform.window,
                rt.cursor_px,
                rt.session,
                rt.sim_runtime,
                rt.strings,
                rt.renderer,
                &mut effects.sounds,
                pressed,
            );
        }
        return;
    }
    match owners.wol.as_ref().map(|visit| &visit.page) {
        Some(WolPage::Options(_)) => {
            if move_only {
                options::cursor_moved(
                    owners.wol.as_mut(),
                    owners.wol_preferences,
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    rt.config.game_config(),
                    rt.strings,
                    &rt.renderer.gpu,
                    rt.settings,
                    rt.audio,
                    rt.cursor_px,
                    effects,
                );
            } else {
                options::mouse(
                    owners.wol.as_mut(),
                    owners.wol_preferences,
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    rt.config.game_config(),
                    rt.strings,
                    &rt.renderer.gpu,
                    rt.settings,
                    rt.audio,
                    rt.cursor_px,
                    effects,
                    pressed,
                );
            }
        }
        Some(WolPage::AutoLoginQuery | WolPage::Locale(_) | WolPage::AddBuddyQuery(_)) => {
            if move_only {
                persona::cursor_moved(
                    owners.wol.as_ref(),
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.cursor_px,
                    rt.renderer,
                    &mut effects.sounds,
                );
            } else {
                persona::mouse(
                    owners.wol.as_ref(),
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.cursor_px,
                    rt.renderer,
                    effects,
                    pressed,
                );
            }
        }
        Some(WolPage::MyInformation(_)) => {
            if move_only {
                my_info::cursor_moved(
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.cursor_px,
                    rt.renderer,
                    &mut effects.sounds,
                );
            } else {
                my_info::mouse(
                    owners.wol.as_mut(),
                    owners.wol_account,
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.config.game_config(),
                    rt.cursor_px,
                    rt.strings,
                    rt.renderer,
                    effects,
                    pressed,
                );
            }
        }
        Some(WolPage::Buddy(_)) => {
            if move_only {
                buddy::cursor_moved(
                    owners.wol.as_ref(),
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.cursor_px,
                    rt.renderer,
                    &mut effects.sounds,
                );
            } else if !input_blocked {
                buddy::mouse(
                    owners.wol.as_mut(),
                    owners.wol_account,
                    owners.wol_buddies,
                    owners.wol_lobby_globals,
                    owners.multiplayer_shell_runtime,
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.cursor_px,
                    rt.strings,
                    rt.renderer,
                    effects,
                    pressed,
                );
            }
        }
        Some(WolPage::QuickMatch(_)) if !boxed => {
            if move_only {
                quick_match::cursor_moved(
                    owners.wol.as_mut(),
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.cursor_px,
                    rt.renderer,
                    &mut effects.sounds,
                );
            } else if !input_blocked {
                quick_match::mouse(owners, rt, effects, pressed);
            }
        }
        Some(WolPage::Lobby) if !boxed => {
            if move_only {
                lobby::cursor_moved(owners, rt, effects);
            } else if !input_blocked {
                lobby::mouse(owners, rt, effects, pressed);
            }
        }
        Some(WolPage::Login(_)) => {
            if move_only {
                login::cursor_moved(
                    owners.wol.as_ref(),
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.cursor_px,
                    rt.renderer,
                    &mut effects.sounds,
                );
            } else {
                login::mouse(
                    owners.wol.as_mut(),
                    owners.wol_account,
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.config.game_config(),
                    rt.cursor_px,
                    rt.renderer,
                    effects,
                    pressed,
                );
            }
        }
        _ => wol_box_or_welcome_pointer(owners, rt, effects, input_state, at),
    }
}

/// Android: BACK on the WOL lobby and its pages, which is the page's own
/// Back: a popup cancels first, the Options and Quick Match pages close as
/// their backs do, the chat view returns to the games, and the games leave
/// to the welcome page.
#[cfg(target_os = "android")]
pub fn back_pressed(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) -> bool {
    if lobby::cancel_popup(owners, rt, effects) {
        clear_back_help(owners.wol.as_mut(), owners.chrome, &rt.platform.window);
        return true;
    }
    let page = match owners.wol.as_ref().map(|visit| &visit.page) {
        Some(WolPage::Options(_)) => 1,
        Some(WolPage::QuickMatch(_)) => 2,
        Some(WolPage::Message { .. }) => 4,
        Some(WolPage::Lobby) => 3,
        _ => return false,
    };
    match page {
        // The Options page's Cancel: it slides out and the lobby comes back.
        1 => {
            effects.request_slide(WolSlide::OptionsClose(None));
        }
        // Quick Match's Cancel: its runner leaves the search.
        2 => {
            quick_match::cancel(owners, rt, effects);
        }
        // A message box (a failed connect, a lost connection) answers its
        // OK: its `then` decides where the flow lands.
        4 => {
            service::box_command(owners, rt, effects, 0);
        }
        // The lobby's Back button: the chat view returns to the games, and
        // the games leave to the welcome page.
        _ => {
            let Some(action) = owners
                .wol
                .as_mut()
                .and_then(|visit| visit.lobby_mut())
                .and_then(|lobby| lobby.ui.activate(crate::ui::wol_lobby::BACK))
            else {
                return false;
            };
            lobby::dispatch(owners, rt, effects, action);
        }
    }
    // BACK is not a hover: the opener's help must not stay on the status line.
    clear_back_help(owners.wol.as_mut(), owners.chrome, &rt.platform.window);
    true
}

/// The pointer still reads as over the control BACK came from; move it off
/// so the status line's next paint is empty.
#[cfg(target_os = "android")]
fn clear_back_help(
    wol: Option<&mut WolVisit>,
    chrome: &mut crate::app::frontend::shell_chrome::ShellChromeOwner,
    window: &crate::app::state::PlatformWindow,
) {
    if let Some(visit) = wol
        && let Some(lobby) = visit.lobby_mut()
    {
        let _ = lobby.ui.pointer(-1, -1, None);
    }
    chrome.status_line_mut().reset();
    window.request_redraw();
}

/// Keys while a WOL page shows. `0x10E` ignores IDOK/IDCANCEL
/// (`0x007988C0`); the boxes' loop (`0x007759E0`) and the hidden or shown
/// `0xC4` take none. `0x10F`'s and `0x113`'s NewEdits read keys.
pub fn wol_key(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    input_blocked: bool,
    code: Option<winit::keyboard::KeyCode>,
    pressed: bool,
    text: Option<&str>,
) {
    // 0x130 has no key handling.
    if !pressed || wol_quick_match_verify(owners.network_setup_protocol.as_ref()) {
        return;
    }
    if page::open(owners.wol.as_ref()) {
        page::key_press(
            owners.wol.as_mut(),
            owners.wol_account,
            owners.wol_lobby_globals,
            rt.dialogs,
            rt.platform,
            rt.session,
            rt.sim_runtime,
            rt.strings,
            rt.renderer,
            code,
            text,
        );
        return;
    }
    match owners.wol.as_ref().map(|visit| &visit.page) {
        Some(WolPage::Login(_)) => {
            login::key_press(
                owners.wol.as_mut(),
                owners.wol_account,
                rt.dialogs,
                rt.renderer,
                rt.config.game_config(),
                rt.platform.modifiers.live(),
                code,
                text,
                effects,
            );
        }
        Some(WolPage::Lobby) => {
            if !input_blocked {
                lobby::key_press(owners, rt, effects, code, text);
            }
        }
        Some(WolPage::Buddy(_)) => {
            if !input_blocked {
                buddy::key_press(
                    owners.wol.as_mut(),
                    owners.wol_account,
                    owners.wol_buddies,
                    owners.wol_lobby_globals,
                    owners.multiplayer_shell_runtime,
                    owners.chrome.status_line_mut(),
                    rt.dialogs,
                    &rt.platform.window,
                    rt.platform.modifiers.live().shift_key(),
                    rt.strings,
                    rt.renderer,
                    effects,
                    code,
                    text,
                );
            }
        }
        Some(WolPage::Options(_)) => {
            options::key_press(
                owners.wol.as_mut(),
                owners.wol_preferences,
                owners.chrome.status_line_mut(),
                rt.dialogs,
                &rt.platform.window,
                rt.config.game_config(),
                rt.settings,
                rt.audio,
                effects,
                code,
            );
        }
        _ => {}
    }
}

/// `0x10E`'s teardown has run for a WOL action: the mode is written
/// (`0x007988C0`) and the flow continues over the empty backdrop.
pub fn commit_wol_action(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    mode: WolMode,
) {
    let Some(visit) = owners.wol.as_mut() else {
        return;
    };
    visit.mode = Some(mode);
    // 0x00798DB5: the welcome's Buddy List returns to mode 0.
    visit.return_mode = None;
    visit.page = WolPage::Backdrop { wait: None };
    // Mode 6 needs no login (0x0077B3AA): its driver 0x00799D30 only
    // ensures the WOLAPI object and waits for the server list.
    if mode == WolMode::MyInformation {
        service::begin_my_information(owners, rt, effects);
    } else {
        service::begin_flow(owners, rt, effects);
    }
}

/// The login flow returned 0 (Back, or a failed connect after its box):
/// mode 0 (`0x0077B3F6`), and the loop runs a fresh `0x10E` with its
/// entry slide, or the online sign-in again.
pub fn reopen_wol_welcome(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    let Some(visit) = owners.wol.as_mut() else {
        return;
    };
    visit.mode = None;
    visit.return_mode = None;
    visit.relogin = None;
    visit.flow = None;
    // 0x0077B4D3..0x0077B519: mode 0 needs no login category, so a
    // held one logs out and clears.
    if visit.authenticated {
        logout(visit);
        visit.authenticated = false;
    }
    page::close_stale(owners.wol.as_ref(), rt.dialogs);
    // The mode-loop pass (0x0077B402) before the welcome runs.
    apply_wol_preferences(owners.wol.as_mut(), owners.wol_preferences, rt.audio);
    leaf::free_art(owners.wol_art, crate::ui::wol_login::DIALOG);
    owners.chrome.set_shell_route(ShellRoute::Wol);
    open_wol_home(owners, rt, effects);
}

pub fn commit_wol_login_close(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    result: u16,
) {
    login::commit_close(owners, rt, effects, result);
}

#[cfg(all(test, tests_app_online_wol))]
mod tests {
    use super::*;
    use crate::ui::wol_shell::{
        COMMUNITY, CUSTOM_MATCH, MAIN_MENU, QUICK_MATCH, WolMode,
    };

    #[test]
    fn batched_welcome_activations_keep_first_accepted_slide() {
        let slide = welcome_slide_for_events(&[
            PageEvent::Activated(COMMUNITY),
            PageEvent::Activated(MAIN_MENU),
            PageEvent::Activated(CUSTOM_MATCH),
        ]);
        assert!(matches!(slide, Some(WolSlide::WelcomeToMainMenu)));

        let mode_first = welcome_slide_for_events(&[
            PageEvent::Activated(QUICK_MATCH),
            PageEvent::Activated(MAIN_MENU),
        ]);
        assert!(matches!(
            mode_first,
            Some(WolSlide::WelcomeMode(WolMode::QuickMatch))
        ));

        let mut effects = WolEffects::default();
        effects.request_slide(WolSlide::WelcomeToMainMenu);
        effects.request_slide(WolSlide::WelcomeMode(WolMode::CustomMatch));
        assert!(matches!(
            effects.slide(),
            Some(WolSlide::WelcomeToMainMenu)
        ));
        assert!(matches!(
            effects.take_slide(),
            Some(WolSlide::WelcomeToMainMenu)
        ));
        assert!(effects.take_slide().is_none());
    }
}
