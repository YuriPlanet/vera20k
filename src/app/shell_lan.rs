//! LAN BB app boundary: original lobby owner005DC350, proc005DDBD0,
//! join validation005DF410 and receive005E00B0. Transport supplies discovery
//! and replies here; only MatchSession owns admitted participants/setup.

use std::collections::VecDeque;
use std::net::{Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::MainMenuOwner;
use crate::app::frontend::online_owners::{MultiplayerSetupOwner, OnlineRoomPrefsOwner};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::lan_service::LanService;
use crate::app::lan_service::lobby::direct_target;
use crate::net::live_commands::LiveCommandSession;
use crate::app::match_runtime::session::{
    LanRoomRejoin, MatchSession, NetworkReturnContext, SessionMode,
};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::mods::Mods;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolVisit;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::audio::sfx::SfxPlayer;
use crate::net::lan_messages::setup;
use crate::render::gpu::GpuContext;
use crate::ui::game_screen::GameScreen;
use crate::ui::lan_shell::*;
use crate::ui::room_limits::RoomLimits;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::page;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::util::time::{Duration, Instant};
use vera20k_gui::shell::list::{ListMetrics, ShellListGeometry};
use vera20k_gui::{NodeKind, NodeSpec, Prop, Value};
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

/// Narrow mutable targets for appending a lobby, room, or Quick Match chat line.
pub struct ChatTargets<'a> {
    pub route: ShellRoute,
    pub lan: Option<&'a mut Option<LanShellRuntime>>,
    pub multiplayer_setup: &'a mut MultiplayerSetupOwner,
    pub wol: &'a mut Option<WolVisit>,
}

/// Plain-data transition requested by the LAN lobby (`Layer::Pages`) for
/// `online_driver::lan` (`Layer::Entry`) to apply.
#[must_use = "a LAN lobby step runs only when online_driver::lan applies it"]
pub enum LanLobbyStep {
    Back,
    Create { observe: bool },
    JoinAccepted(LanJoinAcceptance),
}

pub const MODAL: DialogResourceId = DialogResourceId(0xCE);
pub const OK: u16 = 1;
pub const CANCEL: u16 = 2;
/// VERA's Create Game box's Max players trackbar (its own control, no
/// resource's).
pub const ROOM_PLAYERS: u16 = 0x7F20;
/// The Max players caption beside it.
pub const ROOM_PLAYERS_CAPTION: u16 = 0x7F22;
/// VERA's Direct Connect box's address edit, its caption, clipboard paste button,
/// and optional `[NetTransport]` toggle checkbox.
pub const DIRECT_CONNECT_ADDRESS: u16 = 0x7F24;
pub const DIRECT_CONNECT_ADDRESS_CAPTION: u16 = 0x7F25;
pub const DIRECT_CONNECT_FROM_CLIPBOARD: u16 = 0x7F26;
pub const DIRECT_CONNECT_USE_TRANSPORT: u16 = 0x7F27;
/// Helper determining whether a pasted address should auto-check the active
/// `[NetTransport]` checkbox based on its optional `AddressPrefix`.
#[cfg_attr(not(test), allow(dead_code))]
fn should_auto_select_transport(pasted: &str, prefix: Option<&str>) -> bool {
    prefix.is_some_and(|p| !p.is_empty() && pasted.starts_with(p))
}
/// Whether OS clipboard import/export is available on this target.
const CLIPBOARD_SUPPORTED: bool =
    cfg!(any(target_os = "windows", target_os = "macos", target_os = "linux"));
// Native CDTimerClass uses timeGetTime()/16, including the 600-bucket join
// timer AC0230/AC0238 armed by005DF410. It is independent of simulation ticks.
const JOIN_TIMEOUT: Duration = Duration::from_millis(600 * 16);
/// Upper bound on the off-thread OS name resolution for Direct Connect.
const DIRECT_RESOLVE_TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound on `[NetTransport]` cold-start compile + connect bootstrap.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
const TRANSPORT_CONNECT_TIMEOUT: Duration = Duration::from_secs(45);
/// Maximum UTF-8 bytes accepted from clipboard paste into Direct Connect.
const MAX_CLIPBOARD_ADDRESS_BYTES: usize = 2048;
const RESERVED_LABELS: [&str; 8] = [
    "GUI:Open",
    "GUI:Closed",
    "GUI:AIEasy",
    "GUI:AINormal",
    "GUI:AIHard",
    "VERA:DifficultyVera",
    "GUI:Waiting",
    "GUI:OpenObserver",
];
// A player name must not impersonate a roster sentinel.
const RESERVED_LITERALS: [&str; 8] = [
    setup::OPEN,
    setup::CLOSED,
    setup::WAITING,
    setup::EASY_AI,
    setup::MEDIUM_AI,
    setup::HARD_AI,
    setup::VERA_AI,
    setup::OPEN_OBSERVER,
];

/// Why a returning guest's wait for its host's room ended without a join.
#[derive(Debug, PartialEq, Eq)]
enum RejoinEnd {
    /// The room was not listed open within the wait.
    HostDidNotReturn(String),
    /// The room is back, but Join's name checks refuse the name: their key.
    NameRefused(&'static str),
}

pub use crate::app::match_protocol::lan::{LanServiceEvent, LanServiceRequest};

pub use crate::app::services_protocol::LanJoinAcceptance;

#[derive(Debug, Clone)]
struct PendingJoin {
    game_id: u64,
    observe: bool,
    expires: Instant,
    canceling: bool,
}

pub struct LanShellRuntime {
    lobby: LanLobbyState,
    /// The single-OK box's label, a CSF or `VERA:` one ([`crate::i18n::label`]).
    modal: Option<&'static str>,
    /// VERA: the box's text when it says more than its label: why the host
    /// refused a join whose rules differ ([`agreement::rules_differ_text`]).
    ///
    /// [`agreement::rules_differ_text`]: crate::app::shell_network_setup::agreement::rules_differ_text
    modal_body: Option<String>,
    /// VERA's Create Game box is up; its widgets hold the room's limits.
    creating: bool,
    /// VERA's Direct Connect box is up; its edit holds the target address.
    direct_connect: bool,
    /// Active `[NetTransport]` declaration for the current mod, if any.
    transport_decl: Option<(crate::assets::mod_definition::NetTransportDecl, std::path::PathBuf)>,
    /// Whether the Direct Connect transport checkbox is currently checked.
    use_transport: bool,
    /// Off-thread OS name resolution for a confirmed Direct Connect address.
    direct_resolve: Option<Receiver<Result<SocketAddr, &'static str>>>,
    /// Hard deadline for the OS resolver so slow DNS cannot lock the lobby.
    direct_resolve_expires: Option<Instant>,
    pending_join: Option<PendingJoin>,
    requests: Vec<LanServiceRequest>,
}

impl LanShellRuntime {
    pub fn lobby(&self) -> &LanLobbyState {
        &self.lobby
    }

    pub fn modal(&self) -> Option<&'static str> {
        self.modal
    }

    pub fn modal_body(&self) -> Option<&str> {
        self.modal_body.as_deref()
    }

    pub fn creating(&self) -> bool {
        self.creating
    }

    pub fn direct_connect(&self) -> bool {
        self.direct_connect
    }

    pub fn resolving(&self) -> bool {
        self.direct_resolve.is_some()
    }

    // On a network change the new sockets have no bridge. A pending
    // virtual endpoint from the old worker must never become a LAN join.
    fn forget_transport_join(&mut self) {
        if !self.use_transport {
            return;
        }
        if self.resolving() {
            self.cancel_direct_resolve();
        }
        if self.pending_join.is_some() {
            self.requests.retain(|request| !matches!(
                request, LanServiceRequest::DirectJoin { .. } | LanServiceRequest::CancelJoin { .. }
            ));
            self.release_request();
        }
        self.use_transport = false;
    }

    fn paste_transport_choice(&mut self, text: &str) {
        if let Some((decl, _)) = self.transport_decl.as_ref()
            && let Some(prefix) = decl.address_prefix.as_deref()
        {
            self.use_transport = should_auto_select_transport(text, Some(prefix));
        }
    }

    /// Drop an in-flight resolution (Esc or timeout) and re-enable the lobby.
    fn cancel_direct_resolve(&mut self) {
        self.use_transport = false;
        self.direct_resolve = None;
        self.direct_resolve_expires = None;
        self.lobby.set_enabled(true);
    }

    fn new(name: &str) -> Self {
        Self {
            lobby: LanLobbyState::new(name),
            modal: None,
            modal_body: None,
            creating: false,
            direct_connect: false,
            transport_decl: None,
            use_transport: false,
            direct_resolve: None,
            direct_resolve_expires: None,
            pending_join: None,
            requests: vec![LanServiceRequest::Refresh],
        }
    }

    fn queue_direct_join(&mut self, endpoint: SocketAddr, observe: bool) {
        self.pending_join = Some(PendingJoin {
            game_id: crate::app::lan_service::endpoint_id(endpoint),
            observe,
            expires: Instant::now() + JOIN_TIMEOUT,
            canceling: false,
        });
        self.lobby.selection_enabled = false;
        self.lobby.set_enabled(false);
        self.requests.push(LanServiceRequest::DirectJoin { endpoint, observe });
    }

    pub fn take_service_requests(&mut self) -> Vec<LanServiceRequest> {
        std::mem::take(&mut self.requests)
    }

    /// Join the returning guest's host room the way Join would, once it is
    /// listed open, unless Join's name checks refuse the name (`name_error`).
    /// Returns why the wait ended without a join.
    fn rejoin_host(
        &mut self,
        session: &mut MatchSession,
        observe: bool,
        name_error: Option<&'static str>,
        now: Instant,
    ) -> Option<RejoinEnd> {
        let available = self.pending_join.is_none()
            && !self.creating
            && !self.direct_connect
            && self.direct_resolve.is_none()
            && self.modal.is_none();
        let game_id = match session.poll_lan_room_rejoin(now, |id| {
            available
                && self
                    .lobby
                    .games
                    .iter()
                    .any(|game| game.open && game.id == id)
        })? {
            LanRoomRejoin::Join(game_id) => game_id,
            LanRoomRejoin::Expired(host) => return Some(RejoinEnd::HostDidNotReturn(host)),
        };
        if let Some(key) = name_error {
            return Some(RejoinEnd::NameRefused(key));
        }
        self.pending_join = Some(PendingJoin {
            game_id,
            observe,
            expires: now + JOIN_TIMEOUT,
            canceling: false,
        });
        self.lobby.selection_enabled = false;
        self.requests
            .push(LanServiceRequest::Join { game_id, observe });
        None
    }

    pub fn pending_game(&self) -> Option<u64> {
        self.pending_join.as_ref().map(|request| request.game_id)
    }

    fn release_request(&mut self) {
        self.use_transport = false;
        self.pending_join = None;
        self.lobby.selection_enabled = true;
        self.lobby.set_enabled(true);
        self.requests.push(LanServiceRequest::Refresh);
    }

    /// The games list's selection for the player named `local`: the Lobby
    /// sentinel shows only the local row; the service projects a game's.
    fn select_game(&mut self, local: &str, game_id: Option<u64>, change: LanSelectionChange) {
        if game_id.is_none() {
            self.lobby.replace_players(vec![local_lobby_row(local)]);
        }
        self.requests
            .push(LanServiceRequest::SelectGame { game_id, change });
    }
}

/// BB for painting and for the pointer alike. `wide` is
/// [`ShellLayout::wide`].
pub fn layout(gpu: &GpuContext, wide: bool) -> LanLobbyLayout {
    shell_layout::on(gpu, |width, height, scale| {
        wide.then(|| LanLobbyLayout::wide(width, height))
            .flatten()
            .unwrap_or_else(|| LanLobbyLayout::new(width, height, scale))
    })
}

pub fn create_box_layout(gpu: &GpuContext) -> crate::ui::shell::modal::LanCreateGameLayout {
    shell_layout::on(gpu, crate::ui::shell::modal::lan_create_game_layout_on)
}

pub fn direct_connect_box_layout(
    gpu: &GpuContext,
) -> crate::ui::shell::modal::LanDirectConnectLayout {
    shell_layout::on(gpu, crate::ui::shell::modal::lan_direct_connect_layout_on)
}

const DIRECT_CONNECT_INVALID: &str = "VERA:DirectConnectInvalid";

/// Keep the IPv4 preference for a hostname with both record families, while
/// an AAAA-only answer still resolves to its IPv6 address.
fn select_host_target(candidates: impl IntoIterator<Item = SocketAddr>) -> Option<SocketAddr> {
    let mut ipv6 = None;
    for address in candidates {
        let Some(address) = direct_target(address) else {
            continue;
        };
        match address {
            SocketAddr::V4(_) => return Some(address),
            SocketAddr::V6(_) => {
                ipv6.get_or_insert(address);
            }
        }
    }
    ipv6
}

fn direct_port(text: &str) -> Option<u16> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse::<u16>().ok()
}

fn resolve_ipv6_literal(host: &str, port: u16) -> Result<SocketAddr, &'static str> {
    let query = format!("[{host}]:{port}");
    let candidates = query
        .to_socket_addrs()
        .map_err(|_| DIRECT_CONNECT_INVALID)?;
    candidates
        .into_iter()
        .filter(|address| address.is_ipv6())
        .find_map(direct_target)
        .ok_or(DIRECT_CONNECT_INVALID)
}

/// Resolve what the player typed without policing its format: hand the raw
/// text to the OS resolver, with the default LAN port when none was given.
/// IPv4, IPv6 (a link-local literal needs a scope/zone id) and hostnames are
/// accepted; a hostname with both A and AAAA records keeps the IPv4
/// preference, while an AAAA-only hostname resolves to its IPv6 address.
pub fn resolve_direct_target(input: &str) -> Result<SocketAddr, &'static str> {
    let text = input.trim();
    if text.is_empty() {
        return Err(DIRECT_CONNECT_INVALID);
    }
    let default_port = crate::net::udp::DEFAULT_LAN_PORT;

    // A bracketed IPv6 literal, optionally with a port and a scope/zone id
    // (`[fe80::1%3]:1234`; interface names depend on the OS resolver).
    if let Some(rest) = text.strip_prefix('[') {
        let (host, suffix) = rest.split_once(']').ok_or(DIRECT_CONNECT_INVALID)?;
        let port = if suffix.is_empty() {
            default_port
        } else {
            let digits = suffix.strip_prefix(':').ok_or(DIRECT_CONNECT_INVALID)?;
            direct_port(digits).ok_or(DIRECT_CONNECT_INVALID)?
        };
        return resolve_ipv6_literal(host, port);
    }

    // A bare IPv6 literal has no port syntax; only the scope/zone may follow
    // `%` (`fe80::1%3`), and the default LAN port is used.
    let bare_ipv6 = text
        .split('%')
        .next()
        .unwrap_or(text)
        .parse::<Ipv6Addr>()
        .is_ok();
    if bare_ipv6 {
        return resolve_ipv6_literal(text, default_port);
    }

    // Otherwise let the OS parse the input, adding the LAN port only when it
    // did not already supply one; no character or format filtering is applied.
    let has_port = text.rsplit_once(':').is_some_and(|(_, port)| {
        !port.is_empty() && port.bytes().all(|digit| digit.is_ascii_digit())
    });
    let query = if has_port {
        text.to_owned()
    } else {
        format!("{text}:{default_port}")
    };
    select_host_target(
        query
            .to_socket_addrs()
            .map_err(|_| DIRECT_CONNECT_INVALID)?,
    )
    .ok_or(DIRECT_CONNECT_INVALID)
}

/// MainMenu52E418 and setup-return5DC624/5DC964 construct a fresh BB.
/// The retained preference owner supplies the edit; admission stays empty.
pub fn open_lan_lobby(
    platform: &PlatformState,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    lan: &mut Option<LanShellRuntime>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    sim_runtime: &mut SimHost,
    shell_rules: &mut crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    sfx_player: &mut Option<SfxPlayer>,
    settings: &mut crate::app::persistence::options_profile::RetailOptionsProfile,
    random: &crate::app::process_random::ProcessRandom,
) {
    crate::app::shell_main_menu::clear_typed_codes_for_network_session(
        main_menu.main_menu_shell_state_mut(),
        settings,
    );
    if !super::shell_main_menu::prepare_multiplayer_settings(
        main_menu,
        skirmish_shell_state,
        multiplayer_shell_runtime,
        session,
        sim_runtime,
        shell_rules,
        process_assets,
        random,
        SessionMode::Lan,
    ) {
        return;
    }
    if !super::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        settings,
    ) {
        return;
    }
    session.enter_network(NetworkReturnContext::LanLobby);
    let local = multiplayer_shell_runtime.local_participant();
    // The name box shows the name as typed; the lobby row shows it as
    // every other player sees it.
    let name = multiplayer_shell_runtime.open_lan_name_box();
    let mut runtime = LanShellRuntime::new(&name);
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        runtime.transport_decl = process_assets.net_transport_module();
    }
    runtime
        .lobby
        .replace_players(vec![local_lobby_row(&local.name)]);
    *lan = Some(runtime);
    // Android routes a socket by the process's network when the socket is
    // made: bind the process to Wi-Fi before the visit opens its sockets,
    // and watch that network while the lobby is open.
    #[cfg(target_os = "android")]
    crate::util::lan_network::acquire();
    let rules_source = chrome.rules_source();
    let mut sounds = UiSounds::default();
    let mut targets = ChatTargets {
        route: chrome.shell_route(),
        lan: Some(lan),
        multiplayer_setup,
        wol,
    };
    open_lan_service(
        platform,
        renderer,
        &mut targets,
        dialogs,
        shell_layout,
        lan_service,
        session,
        session_mode,
        strings,
        &mut sounds,
    );
    play_ui_sounds(
        crate::app::shell_rules::active_rules(rules_source, shell_rules, sim_runtime.rules()),
        process_assets.audio_catalog(),
        sfx_player,
        sounds,
    );
    super::shell_movies_credits::destroy_current_shell_dialog(chrome, main_menu, dialogs);
    let route = ShellRoute::LanLobby;
    super::shell_movies_credits::show_shell_page(chrome, dialogs, route, PAGE.dialog);
    chrome.set_first_paint_slide(None);
}

/// Called only after BB's ordinary teardown slide finishes.
pub fn commit_lan_back(
    chrome: &mut ShellChromeOwner,
    main_menu: &mut MainMenuOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    lan: &mut Option<LanShellRuntime>,
    dialogs: &mut DialogController,
    lan_service: &mut Option<LanService>,
    live_network: Option<&mut LiveCommandSession>,
    session: &mut MatchSession,
) {
    multiplayer_shell_runtime.persist_lan_preferences();
    *lan = None;
    let fallback_name = multiplayer_shell_runtime.local_participant().name;
    crate::app::lan_service::close(lan_service, live_network, session, &fallback_name);
    #[cfg(target_os = "android")]
    crate::util::lan_network::release();
    session.leave_network();
    super::shell_main_menu::close_single_player_shell(chrome, main_menu, dialogs);
    dialogs.reset_to(DialogResourceId(0xE2));
    chrome.set_first_paint_slide(None);
}

/// Open the LAN visit's physical sockets and report any failure in the LAN lobby UI.
pub fn open_lan_service(
    platform: &PlatformState,
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
) {
    if let Some(runtime) = targets.lan.as_deref_mut().and_then(Option::as_mut)
        && !runtime.direct_connect
    {
        runtime.forget_transport_join();
    }
    match crate::app::lan_service::open_service(
        lan_service,
        platform.network_build_version().to_owned(),
        platform.capture.running(),
    ) {
        Ok(()) => {
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            if let Some(service) = lan_service.as_mut()
                && let Some(runtime) = targets.lan.as_deref().and_then(Option::as_ref)
            {
                service.register_network_mod(runtime.transport_decl.clone());
            }
        }
        Err(crate::app::lan_service::LanOpenError::WaitingForOnlineDeparture) => {
            report_error(
                renderer,
                targets,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                sounds,
                "VERA:WaitingForOnlineDeparture",
            );
        }
        Err(crate::app::lan_service::LanOpenError::Io(error)) => {
            log::error!("LAN socket initialization failed: {error}");
            let key = if shell_layout.native_controls() {
                "TXT_UNABLE_TO_CONNECT"
            } else {
                "VERA:LanPortsUnavailable"
            };
            report_error(
                renderer,
                targets,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                sounds,
                key,
            );
        }
    }
}

pub fn local_lobby_row(name: &str) -> LanPlayerRow {
    LanPlayerRow {
        name: name.to_owned(),
        color: None,
        side_icon: None,
        host: false,
        accepted: false,
    }
}

// Original5E87A0 populates AC117C..AC1194 in this order. The join caller
// compares low-byte narrow labels exactly; case-insensitive matching is only
// used for Create's duplicate game-name test.
fn reserved_names(strings: &Strings) -> Vec<String> {
    RESERVED_LABELS
        .iter()
        .map(|key| {
            strings
                .label(key, key)
                .encode_utf16()
                .map(|unit| unit as u8)
                .take_while(|byte| *byte != 0)
                .map(char::from)
                .collect()
        })
        .collect()
}

// Create never reaches 5EE100 (its one caller is 5DF410's join), so a host may
// take a sentinel name, as in gamemd. Guests then read the host's roster row
// as that kind (5EDFC0; options.rs parsed_roster, which leaves @Waiting@ to
// its name lookup and so keeps that host). Rare, since the host must type the
// sentinel; whether such a room's start still agrees is not traced.
fn create_error(lobby: &LanLobbyState, name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("TXT_NAME_BLANK")
    } else if lobby
        .games
        .iter()
        .any(|game| game.name.eq_ignore_ascii_case(name))
    {
        Some("TXT_GAMENAME_MUSTBE_UNIQUE")
    } else {
        None
    }
}

fn join_error(lobby: &LanLobbyState, name: &str, reserved: &[String]) -> Option<&'static str> {
    let selected = lobby.selected_game;
    if selected < 1 {
        Some("TXT_MUST_SELECT_GAME")
    } else if lobby.game_count() < 2 || selected >= lobby.game_count() {
        Some("TXT_NOTHING_TO_JOIN")
    } else if let Some(key) = join_name_error(name, reserved) {
        Some(key)
    } else if lobby.selected_game().is_some_and(|game| !game.open) {
        Some("TXT_GAME_IS_CLOSED")
    } else {
        None
    }
}

/// 5DF410's checks of the name alone, between the selection and closed-game
/// checks: blank, one of the labels or one of 5EE100's sentinels.
fn join_name_error(name: &str, reserved: &[String]) -> Option<&'static str> {
    if name.is_empty() {
        Some("TXT_NAME_ERROR")
    } else if RESERVED_LITERALS.contains(&name) || reserved.iter().any(|value| value == name) {
        Some("ERROR:NameIsReservedWord")
    } else {
        None
    }
}

///005E0Bxx: rejection always emits TXT_REQUEST_DENIED, then these reasons
/// additionally open the shared single-OK message box while servicing LAN.
fn denial_modal(reason: u32, observer: bool) -> Option<&'static str> {
    match reason {
        0 => Some("TXT_NAME_MUSTBE_UNIQUE"),
        1 => Some(if observer {
            "TXT_OBSERVER_FULL"
        } else {
            "TXT_GAME_FULL"
        }),
        2 => Some("TXT_YOURGAME_OUTDATED"),
        3 => Some("TXT_DESTGAME_OUTDATED"),
        5 => Some("TXT_GAME_CANCELLED"),
        6 => Some("TXT_MISMATCH"),
        7 => Some("TXT_SERIAL_DUP"),
        // VERA direct-client admission extends native version checks with the
        // actual source build and enabled gameplay feature identity.
        8 => Some("VERA:LanBuildDiffers"),
        // VERA's rooms: the host kicked this player within five minutes;
        // the online join ban's text (`0x7A5890`'s 0x80040072).
        9 => Some("TXT_JOINBAN"),
        _ => None,
    }
}

fn show_modal(
    renderer: &RendererState,
    screen: &GameScreen,
    observer: bool,
    lan: &mut Option<LanShellRuntime>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    key: &'static str,
) {
    let runtime = lan.as_mut().expect("active BB");
    runtime.modal = Some(key);
    runtime.modal_body = None;
    push_box(
        renderer,
        screen,
        observer,
        lan,
        dialogs,
        shell_layout,
        box_spec(&[OK]),
    );
}

/// A box's root with its buttons.
/// OK takes Enter, and Escape when the box has no Cancel.
fn box_spec(buttons: &[u16]) -> NodeSpec {
    let label = |id| if id == CANCEL { "GUI:Cancel" } else { "GUI:OK" };
    let cancel = if buttons.contains(&CANCEL) {
        CANCEL
    } else {
        OK
    };
    let button = |id: &u16| {
        NodeSpec::new(NodeKind::Button)
            .id((*id).into())
            .label(label(*id))
            .with(Prop::Default, Value::Bool(*id == OK))
            .with(Prop::Cancel, Value::Bool(*id == cancel))
    };
    NodeSpec::new(NodeKind::Dialog).children(buttons.iter().map(button))
}

fn direct_connect_spec(
    transport: Option<&crate::assets::mod_definition::NetTransportDecl>,
    use_transport: bool,
) -> NodeSpec {
    let align = crate::ui::shell::geom::ShellAlign::H_RIGHT
        | crate::ui::shell::geom::ShellAlign::V_CENTER;
    let caption = crate::ui::wol_page::static_text(
        DIRECT_CONNECT_ADDRESS_CAPTION,
        Some("VERA:DirectConnectAddress"),
        align,
    );
    let edit = NodeSpec::new(NodeKind::Edit).id(DIRECT_CONNECT_ADDRESS.into());
    let mut spec = box_spec(&[OK, CANCEL]).child(edit).child(caption);
    if CLIPBOARD_SUPPORTED {
        spec = spec.child(
            NodeSpec::new(NodeKind::Button)
                .id(DIRECT_CONNECT_FROM_CLIPBOARD.into())
                .label("VERA:FromClipboard")
                .tooltip("VERA:FromClipboardTooltip"),
        );
    }
    if let Some(decl) = transport {
        let label = crate::i18n::tr("VERA:ConnectUsingTransport").replace("{name}", &decl.name);
        spec = spec.child(
            NodeSpec::new(NodeKind::Checkbox)
                .id(DIRECT_CONNECT_USE_TRANSPORT.into())
                .with(Prop::Text, Value::Text(label.into()))
                .tooltip("VERA:ConnectUsingTransportTooltip")
                .with(Prop::Checked, Value::Bool(use_transport)),
        );
    }
    spec
}

/// Extract the first non-empty line from clipboard text for the Direct Connect
/// address field, stripping control characters and bounding total byte length.
fn sanitize_clipboard_address(raw: &str) -> Option<String> {
    raw.lines()
        .map(|line| {
            let mut out = String::new();
            for ch in line.trim().chars().filter(|ch| !ch.is_control()) {
                if out.len() + ch.len_utf8() > MAX_CLIPBOARD_ADDRESS_BYTES {
                    break;
                }
                out.push(ch);
            }
            out
        })
        .find(|line| !line.is_empty())
}

fn paste_direct_connect_address(
    clipboard: &mut crate::app::os_clipboard::OsClipboard,
    dialogs: &mut DialogController,
    lan: &mut Option<LanShellRuntime>,
) {
    let Some(text) = clipboard
        .text()
        .as_deref()
        .and_then(sanitize_clipboard_address)
    else {
        return;
    };
    dialogs.set_text(MODAL, DIRECT_CONNECT_ADDRESS, &text);
    if let Some(runtime) = lan.as_mut()
        && runtime.transport_decl.is_some()
    {
        runtime.paste_transport_choice(&text);
        if let Some(root) = dialogs.root_in(MODAL) {
            page::set(
                dialogs.gui_mut(),
                root,
                DIRECT_CONNECT_USE_TRANSPORT,
                Prop::Checked,
                Value::Bool(runtime.use_transport),
            );
        }
    }
    if let Some(root) = dialogs.root_in(MODAL)
        && let Some(edit) = dialogs.gui().find_id(root, DIRECT_CONNECT_ADDRESS.into())
    {
        let mut state = dialogs.gui().edit_state(edit).unwrap_or_default();
        let len = state.units.len();
        state.caret = len;
        let _ = dialogs.gui_mut().set_edit_state(edit, &state);
    }
    dialogs.focus_control(MODAL, Some(DIRECT_CONNECT_ADDRESS));
}

/// Pushes the box `0xCE` with its widgets over BB, which lets go of the
/// pointer.
fn push_box(
    renderer: &RendererState,
    screen: &GameScreen,
    observer: bool,
    lan: &mut Option<LanShellRuntime>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    spec: NodeSpec,
) {
    let controller = &mut *dialogs;
    controller.gui_mut().cancel_pointer();
    controller.push_modal(MODAL);
    if let Some(root) = controller.root_in(MODAL) {
        page::ensure_built(controller.gui_mut(), root, || spec);
    }
    sync_gui(renderer, screen, observer, lan, dialogs, shell_layout);
}

/// Select the active LAN dialog's transcript; the shared chat owner retains
/// all wrapping, row retention and scroll behavior for BB, BC and BD.
pub fn append_chat(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    line: LanChatLine,
) {
    append_chat_sent_at(
        renderer,
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        line,
        None,
    );
}

/// [`append_chat`] for a line the WOL service sent at `sent_at` (Unix
/// seconds): VERA20K Online's chat lobby shows that time, not the current one.
pub fn append_chat_sent_at(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    line: LanChatLine,
    sent_at: Option<u64>,
) {
    let route = targets.route;
    // WOL Quick Match's 0x117 is the top dialog with a 0x53F.
    if route == ShellRoute::Wol
        && crate::app::shell_wol::quick_match::page_open(targets.wol.as_ref())
    {
        crate::app::shell_wol::quick_match::append_line(
            targets.wol.as_mut(),
            dialogs,
            renderer,
            line,
        );
        return;
    }
    let setup = route == ShellRoute::NetworkSetup;
    append_chat_to(
        renderer,
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        setup,
        !setup && route == ShellRoute::WolLobby,
        line,
        sent_at,
    );
}

/// [`append_chat`] for a line of the game room's: VERA keeps a lobby
/// visitor's room going hidden (docs/en/lobby-protocol.md "Visiting the lobby"),
/// and the line goes to its transcript, not to the lobby page on screen.
pub fn append_room_chat(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    line: LanChatLine,
) {
    append_room_chat_sent_at(
        renderer,
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        line,
        None,
    );
}

/// [`append_room_chat`] for a line the WOL service sent at `sent_at`.
pub fn append_room_chat_sent_at(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    line: LanChatLine,
    sent_at: Option<u64>,
) {
    if crate::app::shell_wol::lobby::visiting(targets.wol.as_ref()) {
        append_chat_to(
            renderer,
            targets,
            dialogs,
            shell_layout,
            session,
            session_mode,
            true,
            false,
            line,
            sent_at,
        );
    } else {
        append_chat_sent_at(
            renderer,
            targets,
            dialogs,
            shell_layout,
            session,
            session_mode,
            line,
            sent_at,
        );
    }
}

/// The WOL lobby `0x113`'s transcript even while C2/C9 cover it: native
/// keeps it in the shell stack, hidden, and its sinks still write to it.
/// `sent_at` as for [`append_chat_sent_at`].
pub fn append_wol_lobby_chat(
    renderer: &RendererState,
    wol: &mut Option<WolVisit>,
    mut line: LanChatLine,
    sent_at: Option<u64>,
) {
    // Only the modern chat lobby's lines show a time (the native shell UI
    // stays as gamemd draws it).
    if wol.as_ref().is_some_and(|visit| visit.modern_ui()) {
        let now = crate::util::time::SystemTime::now()
            .duration_since(crate::util::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        line.text = crate::ui::wol_chat::timed_line(line.text, sent_at, now);
    }
    // The online page's chat may be hidden behind its games: wrap to
    // the log of its chat view.
    let layout = crate::app::shell_wol::lobby::chat_layout(wol.as_ref(), &renderer.gpu);
    let rect = layout
        .control_rect(crate::ui::wol_lobby::CHAT_LOG)
        .unwrap_or_default();
    let width = crate::ui::lan_shell::chat_wrap_width(rect, layout.page.scale, 1.0);
    let font = &renderer.bit_font;
    let measure = |units: &[u16]| font.text_width(&String::from_utf16_lossy(units)) as i32;
    if let Some(lobby) = wol.as_mut().and_then(|visit| visit.lobby_mut()) {
        lobby.ui.append_chat(line, width, measure);
        // The view button counts it while the games show.
        lobby.ui.chat_arrived();
    }
}

fn append_chat_to(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    setup: bool,
    wol_lobby: bool,
    line: LanChatLine,
    sent_at: Option<u64>,
) {
    if !setup && wol_lobby {
        append_wol_lobby_chat(renderer, targets.wol, line, sent_at);
        return;
    }
    let setup_dialog = setup.then(|| {
        crate::app::shell_network_setup::dialog(
            targets.wol.as_ref(),
            shell_layout,
            session,
            session_mode,
        )
    });
    let (rect, scale, text) = if let Some(dialog) = setup_dialog {
        let layout = crate::app::input::multiplayer_setup::page_layout(
            &renderer.gpu,
            dialog,
            false,
            session.campaign_room().is_some(),
        );
        (layout.chat_log, layout.page.scale, layout.chat_text_scale())
    } else {
        let layout = layout(&renderer.gpu, shell_layout.wide());
        (
            layout.rect(CHAT_LOG).unwrap_or_default(),
            layout.page.scale,
            1.0,
        )
    };
    let width = crate::ui::lan_shell::chat_wrap_width(rect, scale, text);
    let setup_page = setup_dialog.map(|dialog| dialog.page().dialog);
    let font = &renderer.bit_font;
    let measure = |units: &[u16]| font.text_width(&String::from_utf16_lossy(units)) as i32;
    let controller = dialogs;
    // The transcript and its log's list, which keeps the view.
    let (chat, gui, list) = if let Some(page) = setup_page {
        let list = controller.control(page, crate::ui::multiplayer_setup::CHAT_LOG);
        let Some(ui) = targets.multiplayer_setup.as_mut() else {
            return;
        };
        // A room hidden behind the lobby keeps its log's view parked.
        if list.is_none()
            && let Some(parked) = ui.parked_chat.as_mut()
        {
            let metrics = ListMetrics::for_text(scale, text);
            let visible = ShellListGeometry::new(rect, 0, 0, metrics).visible_rows;
            let log = |rows, dropped| parked.log(rows, dropped, visible);
            ui.chat.append_message(line, width, measure, log);
            return;
        }
        (&mut ui.chat, controller.gui_mut(), list)
    } else {
        let list = controller.control(PAGE.dialog, CHAT_LOG);
        let Some(runtime) = targets.lan.as_deref_mut().and_then(Option::as_mut) else {
            return;
        };
        (&mut runtime.lobby.chat, controller.gui_mut(), list)
    };
    chat.append_message(line, width, measure, log_to(gui, list));
}

/// Append the line `key` (a CSF or `VERA:` label, [`crate::i18n::label`]) to
/// the active lobby's or room's chat ([`append_chat`]), with the system error
/// sound.
pub fn report_error(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
    key: &str,
) {
    let text = strings.label(key, key).encode_utf16().collect();
    //5E2700 uses -1 for the ordinary yellow message color.
    append_chat(
        renderer,
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        LanChatLine {
            text,
            color: u32::MAX,
        },
    );
    sounds.push(UiSound::SystemError);
}

/// What the lobby does for `action`. Create (stock BB) and Back return their
/// leave as the step.
#[must_use]
pub fn dispatch(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    targets: &mut ChatTargets<'_>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &OnlineRoomPrefsOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
    action: LanLobbyAction,
) -> Option<LanLobbyStep> {
    let name = multiplayer_shell_runtime.local_participant().name;
    let observer = multiplayer_shell_runtime.lan_observer();
    if matches!(
        action,
        LanLobbyAction::Create { .. }
            | LanLobbyAction::Join { .. }
            | LanLobbyAction::DirectConnect
    ) && crate::app::lan_service::unavailable(platform.capture.running(), lan_service.as_ref())
    {
        // Without its sockets the room would be one nobody sees: try them
        // again, and say why when they are still taken.
        open_lan_service(
            platform,
            renderer,
            targets,
            dialogs,
            shell_layout,
            lan_service,
            session,
            session_mode,
            strings,
            sounds,
        );
        if crate::app::lan_service::unavailable(platform.capture.running(), lan_service.as_ref()) {
            if let Some(runtime) = targets.lan.as_deref_mut().and_then(Option::as_mut) {
                runtime.lobby.set_enabled(true);
            }
            return None;
        }
    }
    match action {
        // VERA's room limits are modal within BB (0x005DDBD0). Stock BB's
        // Create command goes straight to room setup.
        LanLobbyAction::Create { observe: _ } if !shell_layout.native_controls() => {
            let limits = room_prefs.room_limits();
            let lan = targets.lan.as_deref_mut().expect("active BB slot");
            lan.as_mut().expect("active BB").creating = true;
            let choices = crate::ui::room_limits::widgets(limits, ROOM_PLAYERS);
            let align = crate::ui::shell::geom::ShellAlign::H_RIGHT
                | crate::ui::shell::geom::ShellAlign::V_CENTER;
            let caption = crate::ui::wol_page::static_text(
                ROOM_PLAYERS_CAPTION,
                Some("VERA:MaxPlayers"),
                align,
            );
            push_box(
                renderer,
                screen,
                observer,
                lan,
                dialogs,
                shell_layout,
                box_spec(&[OK, CANCEL]).children(choices).child(caption),
            );
            None
        }
        LanLobbyAction::Create { observe: _ } => {
            let lan = targets.lan.as_deref_mut().expect("active BB slot");
            create(
                renderer,
                screen,
                multiplayer_shell_runtime,
                lan,
                dialogs,
                shell_layout,
                session,
                &name,
            )
        }
        LanLobbyAction::Join { game_id, observe } => {
            session.take_network_room_return();
            let reserved = reserved_names(strings);
            let error = {
                let runtime = targets
                    .lan
                    .as_deref()
                    .and_then(Option::as_ref)
                    .expect("active BB");
                join_error(&runtime.lobby, &name, &reserved)
            };
            if let Some(key) = error {
                targets
                    .lan
                    .as_deref_mut()
                    .and_then(Option::as_mut)
                    .expect("active BB")
                    .lobby
                    .set_enabled(true);
                report_error(
                    renderer,
                    targets,
                    dialogs,
                    shell_layout,
                    session,
                    session_mode,
                    strings,
                    sounds,
                    key,
                );
            } else if let Some(game_id) = game_id {
                let runtime = targets
                    .lan
                    .as_deref_mut()
                    .and_then(Option::as_mut)
                    .expect("active BB");
                runtime.pending_join = Some(PendingJoin {
                    game_id,
                    observe,
                    expires: Instant::now() + JOIN_TIMEOUT,
                    canceling: false,
                });
                runtime.lobby.selection_enabled = false;
                runtime
                    .requests
                    .push(LanServiceRequest::Join { game_id, observe });
            }
            None
        }
        LanLobbyAction::DirectConnect => {
            let lan = targets.lan.as_deref_mut().expect("active BB slot");
            let runtime = lan.as_mut().expect("active BB");
            runtime.direct_connect = true;
            runtime.use_transport = false;
            let spec = direct_connect_spec(runtime.transport_decl.as_ref().map(|(decl, _)| decl), false);
            push_box(
                renderer,
                screen,
                observer,
                lan,
                dialogs,
                shell_layout,
                spec,
            );
            dialogs.focus_control(MODAL, Some(DIRECT_CONNECT_ADDRESS));
            None
        }
        LanLobbyAction::Back => Some(LanLobbyStep::Back),
        LanLobbyAction::ObserverChanged(value) => {
            multiplayer_shell_runtime.set_lan_observer(value);
            None
        }
        LanLobbyAction::NameChanged(value) => {
            multiplayer_shell_runtime.set_lan_name(&value);
            // The row shows the name as sent, as the service's rebuild does.
            let name = multiplayer_shell_runtime.local_participant().name;
            let runtime = targets
                .lan
                .as_deref_mut()
                .and_then(Option::as_mut)
                .expect("active BB");
            runtime.requests.push(LanServiceRequest::NameChanged);
            // Local discovery row is a projection. It is always first only
            // when looking at the Lobby sentinel, never a selected game's roster.
            // 0x541's handler rebuilds the roster (0x005DAFE0), so a selected
            // own row loses its selection with its old name.
            if runtime.lobby.selected_game == 0 {
                let mut players = runtime.lobby.players.clone();
                match players.first_mut() {
                    Some(local) => local.name = name,
                    None => players.push(local_lobby_row(&name)),
                }
                runtime.lobby.replace_players(players);
            }
            None
        }
        LanLobbyAction::SendChat(message) => {
            let mut display: Vec<u16> = format!("[{name}] ").encode_utf16().collect();
            display.extend_from_slice(&message);
            append_chat(
                renderer,
                targets,
                dialogs,
                shell_layout,
                session,
                session_mode,
                LanChatLine {
                    text: display,
                    // `0x005DDEB9..0x005DDECA`: the echo uses `[0x7EEF44]`;
                    // the packet's `[0x7EEF2C]` is `lan_service::chat_packet`'s.
                    color: 0x0040_FFFF,
                },
            );
            targets
                .lan
                .as_deref_mut()
                .and_then(Option::as_mut)
                .expect("active BB")
                .requests
                .push(LanServiceRequest::Chat { text: message });
            None
        }
        LanLobbyAction::SelectGame { game_id, change } => {
            targets
                .lan
                .as_deref_mut()
                .and_then(Option::as_mut)
                .expect("active BB")
                .select_game(&name, game_id, change);
            None
        }
    }
}

/// Only declared service events mutate discovery/request state. None of them
/// leaves the lobby; an accepted join does ([`join_accepted`]).
pub fn service_event(
    renderer: &RendererState,
    screen: &GameScreen,
    targets: &mut ChatTargets<'_>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    mods: &Mods,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sounds: &mut UiSounds,
    event: LanServiceEvent,
) {
    if targets.route != ShellRoute::LanLobby {
        return;
    }
    if targets.lan.as_deref().and_then(Option::as_ref).is_none() {
        return;
    }
    match event {
        LanServiceEvent::Games(games) => {
            let (notices, selection) = {
                let runtime = targets
                    .lan
                    .as_deref_mut()
                    .and_then(Option::as_mut)
                    .expect("checked");
                let notices = discovery_notices(&runtime.lobby.games, &games);
                let selection = runtime.lobby.replace_games(games);
                (notices, selection)
            };
            for (name, open, new_record) in notices {
                discovery_notice(
                    renderer,
                    targets,
                    dialogs,
                    shell_layout,
                    session,
                    session_mode,
                    strings,
                    sounds,
                    &name,
                    open,
                    new_record,
                );
            }
            // A refresh only clamps the selection (`replace_games`), which
            // `dispatch` takes no step for: its arm runs here directly.
            if let Some(LanLobbyAction::SelectGame { game_id, change }) = selection {
                let name = multiplayer_shell_runtime.local_participant().name;
                targets
                    .lan
                    .as_deref_mut()
                    .and_then(Option::as_mut)
                    .expect("active BB")
                    .select_game(&name, game_id, change);
            }
            rejoin_host(
                renderer,
                targets,
                multiplayer_shell_runtime,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                sounds,
            );
        }
        LanServiceEvent::Players { game_id, players } => {
            let runtime = targets
                .lan
                .as_deref_mut()
                .and_then(Option::as_mut)
                .expect("checked");
            if runtime.lobby.selected_game().map(|game| game.id) == game_id {
                runtime.lobby.replace_players(players);
            }
        }
        LanServiceEvent::JoinDenied { game_id, reason } => {
            let message = {
                let runtime = targets
                    .lan
                    .as_deref_mut()
                    .and_then(Option::as_mut)
                    .expect("checked");
                let Some(pending) = runtime
                    .pending_join
                    .as_ref()
                    .filter(|pending| pending.game_id == game_id && !pending.canceling)
                else {
                    return;
                };
                let message = denial_modal(reason, pending.observe);
                runtime.release_request();
                message
            };
            report_error(
                renderer,
                targets,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                sounds,
                "TXT_REQUEST_DENIED",
            );
            if let Some(message) = message {
                let observer = multiplayer_shell_runtime.lan_observer();
                let lan = targets.lan.as_deref_mut().expect("active BB slot");
                show_modal(renderer, screen, observer, lan, dialogs, shell_layout, message);
            }
            // VERA: the host compared the rules hash, and retail's text for
            // it sends the player to Westwood. Say what this game changes.
            if reason == 6 {
                let body = crate::app::shell_network_setup::agreement::rules_differ_text(
                    mods,
                    process_assets,
                );
                if let Some(runtime) = targets.lan.as_deref_mut().and_then(Option::as_mut) {
                    runtime.modal_body = Some(body);
                }
            }
        }
        LanServiceEvent::JoinCanceled { game_id } => {
            let runtime = targets
                .lan
                .as_deref_mut()
                .and_then(Option::as_mut)
                .expect("checked");
            if runtime
                .pending_join
                .as_ref()
                .is_some_and(|pending| pending.game_id == game_id && pending.canceling)
            {
                runtime.release_request();
            }
        }
    }
}

/// The host accepted the pending join: the lobby's leave to the joined setup
/// is the returned step. Accepted data is moved into the transition and then
/// MatchSession, never cached as a second participant table. Stale replies
/// cannot accept a different pending game.
#[must_use]
pub fn join_accepted(
    route: ShellRoute,
    lan: &mut Option<LanShellRuntime>,
    accepted: LanJoinAcceptance,
) -> Option<LanLobbyStep> {
    if route != ShellRoute::LanLobby {
        return None;
    }
    let runtime = lan.as_mut()?;
    if !runtime
        .pending_join
        .as_ref()
        .is_some_and(|pending| pending.game_id == accepted.game_id && !pending.canceling)
    {
        return None;
    }
    runtime.pending_join = None;
    Some(LanLobbyStep::JoinAccepted(accepted))
}

/// VERA: a returning guest joins its host's room as soon as it is listed.
/// The name box stays live while it waits, so the name passes Join's checks
/// first.
fn rejoin_host(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
) {
    let observe = multiplayer_shell_runtime.lan_observer();
    let name = multiplayer_shell_runtime.local_participant().name;
    let name_error = join_name_error(&name, &reserved_names(strings));
    let Some(end) = targets
        .lan
        .as_deref_mut()
        .and_then(Option::as_mut)
        .and_then(|runtime| runtime.rejoin_host(session, observe, name_error, Instant::now()))
    else {
        return;
    };
    let host = match end {
        RejoinEnd::HostDidNotReturn(host) => host,
        RejoinEnd::NameRefused(key) => {
            return report_error(
                renderer,
                targets,
                dialogs,
                shell_layout,
                session,
                session_mode,
                strings,
                sounds,
                key,
            );
        }
    };
    let text = crate::i18n::tr_fill("VERA:LanHostDidNotReturn", &[("host", &host)]);
    append_chat(
        renderer,
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
}

/// Type1 discovery5E0218..5E04E0. The existing discovery projection owns the
/// previous open flag. Missing/unchanged/initially-closed rows are silent.
fn discovery_notices(old: &[LanGameRow], incoming: &[LanGameRow]) -> Vec<(String, bool, bool)> {
    incoming
        .iter()
        .filter_map(|game| match old.iter().find(|old| old.id == game.id) {
            Some(old) if old.open != game.open => Some((game.name.clone(), game.open, false)),
            None if game.open => Some((game.name.clone(), true, true)),
            _ => None,
        })
        .collect()
}

fn discovery_notice(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
    name: &str,
    open: bool,
    new_record: bool,
) {
    let key = if open {
        "TXT_S_FORMED_NEW_GAME"
    } else {
        "TXT_GAME_NOW_IN_PROGRESS"
    };
    let text = crate::assets::csf_file::format_csf(
        &strings.label(key, key),
        &[crate::assets::csf_file::CsfArg::Str(name)],
    );
    let sound = if open {
        UiSound::GameForming
    } else {
        UiSound::GameClosed
    };
    // Existing-row transitions play5E030A before chat5E031E; new open ads
    // append5E04C1 before playing5E04E0. Both run only in membership0/1 (BB).
    if !new_record {
        sounds.push(sound);
    }
    append_chat(
        renderer,
        targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
    if new_record {
        sounds.push(sound);
    }
}

/// Create the game named `name`: a name the lobby refuses opens its notice,
/// and any other returns the leave to the room as the step.
#[must_use]
fn create(
    renderer: &RendererState,
    screen: &GameScreen,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    lan: &mut Option<LanShellRuntime>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    name: &str,
) -> Option<LanLobbyStep> {
    // Opening the picker is reversible; retire an old room wait on confirmation.
    session.take_network_room_return();
    let observe = multiplayer_shell_runtime.lan_create_observer();
    let error = create_error(&lan.as_ref().expect("active BB").lobby, name);
    if let Some(key) = error {
        lan.as_mut().expect("active BB").lobby.set_enabled(true);
        let observer = multiplayer_shell_runtime.lan_observer();
        show_modal(renderer, screen, observer, lan, dialogs, shell_layout, key);
        None
    } else {
        Some(LanLobbyStep::Create { observe })
    }
}

/// The Create Game box's OK keeps its limits for the room and creates it,
/// returning [`create`]'s step; Cancel returns to the lobby.
#[must_use]
pub fn close_create_box(
    renderer: &RendererState,
    screen: &GameScreen,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    room_prefs: &mut OnlineRoomPrefsOwner,
    lan: &mut Option<LanShellRuntime>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    confirmed: bool,
) -> Option<LanLobbyStep> {
    let runtime = lan.as_mut().filter(|runtime| runtime.creating)?;
    runtime.creating = false;
    let limits = room_limits(room_prefs, dialogs);
    dialogs.pop();
    if confirmed {
        room_prefs.set_room_limits(limits);
        let name = multiplayer_shell_runtime.local_participant().name;
        return create(
            renderer,
            screen,
            multiplayer_shell_runtime,
            lan,
            dialogs,
            shell_layout,
            session,
            &name,
        );
    }
    if let Some(runtime) = lan.as_mut() {
        runtime.lobby.set_enabled(true);
    }
    None
}

/// Confirm or cancel VERA's Direct Connect box: run Join's name checks, then
/// resolve the address off the game thread so DNS cannot freeze the UI.
#[allow(clippy::too_many_arguments)]
pub fn close_direct_connect_box(
    renderer: &RendererState,
    screen: &GameScreen,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    lan: &mut Option<LanShellRuntime>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    strings: &Strings,
    confirmed: bool,
) {
    close_direct_connect_box_with_service(
        renderer,
        screen,
        multiplayer_shell_runtime,
        lan,
        &mut None,
        dialogs,
        shell_layout,
        session,
        strings,
        confirmed,
    );
}

#[allow(clippy::too_many_arguments)]
fn close_direct_connect_box_with_service(
    renderer: &RendererState,
    screen: &GameScreen,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    lan: &mut Option<LanShellRuntime>,
    lan_service: &mut Option<LanService>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    strings: &Strings,
    confirmed: bool,
) {
    let Some(runtime) = lan.as_mut().filter(|runtime| runtime.direct_connect) else {
        return;
    };
    let input = if confirmed {
        dialogs.text(MODAL, DIRECT_CONNECT_ADDRESS)
    } else {
        String::new()
    };
    let use_transport = std::mem::take(&mut runtime.use_transport) && runtime.transport_decl.is_some();
    runtime.direct_connect = false;
    dialogs.pop();
    let observe = multiplayer_shell_runtime.lan_observer();
    if !confirmed {
        runtime.lobby.set_enabled(true);
        return;
    }
    session.take_network_room_return();
    let name = multiplayer_shell_runtime.local_participant().name;
    let reserved = reserved_names(strings);
    if let Some(key) = join_name_error(&name, &reserved) {
        runtime.lobby.set_enabled(true);
        show_modal(renderer, screen, observe, lan, dialogs, shell_layout, key);
        return;
    }
    let (tx, rx) = mpsc::channel();
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    if use_transport {
        let trimmed = input.trim().to_owned();
        let Some(connect_rx) = lan_service
            .as_mut()
            .and_then(|s| s.connect_transport(trimmed))
        else {
            runtime.lobby.set_enabled(true);
            show_modal(
                renderer,
                screen,
                observe,
                lan,
                dialogs,
                shell_layout,
                "VERA:DirectConnectInvalid",
            );
            return;
        };
        if std::thread::Builder::new()
            .name("lan-transport-connect".into())
            .spawn(move || {
                let mapped = match connect_rx.recv_timeout(TRANSPORT_CONNECT_TIMEOUT) {
                    Ok(Ok(ip)) => Ok(SocketAddr::from((ip, crate::net::udp::DEFAULT_LAN_PORT))),
                    _ => Err("VERA:DirectConnectInvalid"),
                };
                let _ = tx.send(mapped);
            })
            .is_err()
        {
            if let Some(service) = lan_service.as_mut() {
                service.stop_network_mod();
            }
            runtime.lobby.set_enabled(true);
            show_modal(
                renderer,
                screen,
                observe,
                lan,
                dialogs,
                shell_layout,
                "VERA:DirectConnectInvalid",
            );
            return;
        }
        runtime.use_transport = true;
        runtime.direct_resolve = Some(rx);
        runtime.direct_resolve_expires = Some(Instant::now() + TRANSPORT_CONNECT_TIMEOUT);
        runtime.lobby.set_enabled(false);
        return;
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    if let Some(service) = lan_service.as_mut() {
        service.stop_network_mod();
    }
    let _ = (use_transport, lan_service);
    if std::thread::Builder::new()
        .name("lan-direct-resolve".into())
        .spawn(move || {
            let _ = tx.send(resolve_direct_target(&input));
        })
        .is_err()
    {
        runtime.lobby.set_enabled(true);
        show_modal(
            renderer,
            screen,
            observe,
            lan,
            dialogs,
            shell_layout,
            "VERA:DirectConnectInvalid",
        );
        return;
    }
    runtime.direct_resolve = Some(rx);
    runtime.direct_resolve_expires = Some(Instant::now() + DIRECT_RESOLVE_TIMEOUT);
    runtime.lobby.set_enabled(false);
}

/// Apply the worker's resolution result on the game thread: queue the direct
/// join request, or explain why the address could not be used.
fn apply_direct_target(
    renderer: &RendererState,
    screen: &GameScreen,
    observer: bool,
    lan: &mut Option<LanShellRuntime>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    result: Result<SocketAddr, &'static str>,
) {
    let Some(runtime) = lan.as_mut() else {
        return;
    };
    runtime.direct_resolve = None;
    runtime.direct_resolve_expires = None;
    match result {
        Ok(endpoint) => runtime.queue_direct_join(endpoint, observer),
        Err(key) => {
            runtime.use_transport = false;
            runtime.lobby.set_enabled(true);
            show_modal(renderer, screen, observer, lan, dialogs, shell_layout, key);
        }
    }
}

pub fn acknowledge(lan: &mut Option<LanShellRuntime>, dialogs: &mut DialogController) {
    if let Some(runtime) = lan.as_mut() {
        runtime.modal = None;
        runtime.modal_body = None;
    }
    dialogs.pop();
}

/// VERA's Esc menu (`app::shell_menu`): the create box and notices keep Esc.
pub fn leaves_escape(lan: Option<&LanShellRuntime>) -> bool {
    lan.is_some_and(|runtime| {
        !runtime.creating
            && !runtime.direct_connect
            && runtime.direct_resolve.is_none()
            && runtime.modal.is_none()
    })
}

/// Whether the Create Game box, the Direct Connect box or a LAN lobby notice
/// modal is currently up.
pub fn modal_or_creating(lan: Option<&LanShellRuntime>) -> bool {
    lan.is_some_and(|runtime| {
        runtime.creating || runtime.direct_connect || runtime.modal.is_some()
    })
}

/// Process a keyboard press inside BB's edit widgets and return the resulting
/// lobby actions.
pub fn key_actions(
    lan: &mut Option<LanShellRuntime>,
    dialogs: &mut DialogController,
    code: Option<KeyCode>,
    text: Option<&str>,
) -> Vec<LanLobbyAction> {
    let Some(runtime) = lan.as_mut() else {
        return Vec::new();
    };
    crate::ui::lan_shell::key(dialogs, &mut runtime.lobby, code, text)
}

/// Select a row in the games list (and optionally activate Join on double click).
pub fn select_games_row(
    lan: &mut Option<LanShellRuntime>,
    row: usize,
    double_click: bool,
    observer: bool,
) -> Vec<LanLobbyAction> {
    let Some(runtime) = lan.as_mut() else {
        return Vec::new();
    };
    let selection = runtime.lobby.select_game(row);
    let join = double_click
        .then(|| runtime.lobby.activate(JOIN, observer))
        .flatten();
    selection.into_iter().chain(join).collect()
}

/// Select a row in the players list; returns whether the selection changed.
pub fn select_players_row(lan: &mut Option<LanShellRuntime>, row: usize) -> bool {
    lan.as_mut()
        .is_some_and(|runtime| runtime.lobby.select_player(row))
}

/// The chat NewEdit while it takes keys, for the input method
/// (`app::input::ime`). The name edit takes byte text only, so it keeps
/// plain key text. Android routes every GUI edit through `ImeTarget::Gui`.
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
pub fn ime_chat_rect(
    gpu: &GpuContext,
    screen: &GameScreen,
    route: ShellRoute,
    lan: Option<&LanShellRuntime>,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    input_blocked: bool,
) -> Option<crate::ui::shell::geom::RectPx> {
    let routed = *screen == GameScreen::MainMenu && route == ShellRoute::LanLobby && !input_blocked;
    let chat = dialogs.focused_control(PAGE.dialog) == Some(CHAT);
    lan.filter(|runtime| {
        routed
            && runtime.modal.is_none()
            && !runtime.creating
            && !runtime.direct_connect
            && runtime.direct_resolve.is_none()
            && runtime.lobby.enabled
            && chat
    })
    .map(|_| {
        let layout = layout(gpu, shell_layout.wide());
        layout.chat_text().unwrap_or_default()
    })
}

/// Builds BB's widgets once (the name edit with the lobby's name, the chat
/// edit focused) and puts them on the layout and on the lobby: the lists'
/// rows, selections and tops (the chat log's follows new lines), the edits'
/// view of their caret, the observer box and whether the page takes input;
/// and the box over it, if any, on its layout.
pub fn sync_gui(
    renderer: &RendererState,
    screen: &GameScreen,
    observer: bool,
    lan: &mut Option<LanShellRuntime>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
) {
    let layout = layout(&renderer.gpu, shell_layout.wide());
    let create = create_box_layout(&renderer.gpu);
    let direct = direct_connect_box_layout(&renderer.gpu);
    let (width, height) = (
        renderer.render_width(screen) as i32,
        renderer.render_height(screen) as i32,
    );
    let font = &renderer.bit_font;
    let Some(runtime) = lan.as_mut() else {
        return;
    };
    let controller = dialogs;
    let (Some(root), boxed) = (controller.root_in(PAGE.dialog), controller.root_in(MODAL)) else {
        return;
    };
    controller.set_scale_in(PAGE.dialog, layout.page.scale);
    if page::ensure_built(controller.gui_mut(), root, spec) {
        let name = runtime.lobby.notified_name.clone();
        controller.set_text(PAGE.dialog, NAME, &name);
        controller.focus_control(PAGE.dialog, Some(CHAT));
    }
    let gui = controller.gui_mut();
    page::sync_rects(gui, root, |id| {
        // The chat edit takes the room's row beside a touch send key, or its
        // native place when the key is off (chat_text answers both).
        if id == CHAT
            && let Some(rect) = layout.chat_text()
        {
            return Some(rect);
        }
        layout.widget_rect(id)
    });
    let lobby = &mut runtime.lobby;
    let _ = gui.set(root, Prop::Enabled, Value::Bool(lobby.enabled));
    // The observer image `0x75F` toggles like its box, anywhere on it.
    for id in [OBSERVER_TOGGLE, OBSERVER_IMAGE] {
        page::set(gui, root, id, Prop::Checked, Value::Bool(observer));
    }
    let image = layout.rect(OBSERVER_IMAGE).unwrap_or_default();
    page::set(gui, root, OBSERVER_IMAGE, Prop::HitRect, Value::Rect(image));
    let metrics = ListMetrics::scaled(layout.page.scale);
    if let Some(log) = gui.find_id(root, CHAT_LOG.into()) {
        let _ = gui.log_rows(log, lobby.chat.lines.len(), 0);
        page::set(gui, root, CHAT_LOG, Prop::Selected, Value::Int(-1));
    }
    for (id, count, selected) in [
        (GAMES, lobby.game_count(), Some(lobby.selected_game)),
        (PLAYERS, lobby.players.len(), lobby.selected_player),
    ] {
        let rect = layout.rect(id).unwrap_or_default();
        let top = page::int(gui, root, id, Prop::Top).unwrap_or(0).max(0) as usize;
        // Discovery or a resized window may leave the top past the range.
        let top = top.min(ShellListGeometry::new(rect, count, 0, metrics).max_top);
        let selected = selected.map_or(-1, |row| row as i32);
        for (prop, value) in [
            (Prop::RowCount, count as i32),
            (Prop::Top, top as i32),
            (Prop::Selected, selected),
        ] {
            page::set(gui, root, id, prop, Value::Int(value));
        }
    }
    for id in [NAME, CHAT] {
        if let Some(edit) = gui.find_id(root, id.into()) {
            let _ = gui.keep_caret_in_view(edit, &|text| font.text_width(text));
        }
    }
    if let Some(boxed) = boxed {
        if runtime.creating {
            controller.set_scale_in(MODAL, create.scale);
        } else if runtime.direct_connect {
            controller.set_scale_in(MODAL, direct.scale);
        }
        let gui = controller.gui_mut();
        let ok = if runtime.creating {
            create.ok
        } else if runtime.direct_connect {
            direct.ok
        } else {
            crate::ui::shell::modal::menu_message_box(1, width, height).button(0)
        };
        page::sync_rects(gui, boxed, |id| match id {
            OK => Some(ok),
            CANCEL => Some(if runtime.direct_connect {
                direct.cancel
            } else {
                create.cancel
            }),
            ROOM_PLAYERS => Some(create.room.players),
            ROOM_PLAYERS_CAPTION => Some(create.room.players_label),
            DIRECT_CONNECT_ADDRESS => Some(direct.address),
            DIRECT_CONNECT_ADDRESS_CAPTION => Some(direct.address_label),
            DIRECT_CONNECT_FROM_CLIPBOARD => Some(direct.from_clipboard),
            DIRECT_CONNECT_USE_TRANSPORT => Some(direct.use_transport),
            _ => None,
        });
        if let Some(edit) = gui.find_id(boxed, DIRECT_CONNECT_ADDRESS.into()) {
            let _ = gui.keep_caret_in_view(edit, &|text| font.text_width(text));
        }
    }
}

/// The limits VERA's Create Game box shows.
pub fn room_limits(
    room_prefs: &OnlineRoomPrefsOwner,
    dialogs: &DialogController,
) -> RoomLimits {
    let controller = dialogs;
    let (gui, root) = (controller.gui(), controller.root_in(MODAL));
    root.map_or(room_prefs.room_limits(), |root| RoomLimits {
        players: page::int(gui, root, ROOM_PLAYERS, Prop::Pos).unwrap_or_default() as u8,
    })
}

/// List `id`'s top row as its widget holds it.
pub fn list_top(controller: &DialogController, id: u16) -> usize {
    let top = controller
        .root_in(PAGE.dialog)
        .and_then(|root| page::int(controller.gui(), root, id, Prop::Top));
    top.unwrap_or(0).max(0) as usize
}

/// Whether BB itself takes the pointer: no box covers it.
pub fn on_top(controller: &DialogController) -> bool {
    controller.top_id() == Some(PAGE.dialog)
}

/// The touch chat shortcut sends Enter outside the widget tree. It must
/// disappear with its hit target whenever a dialog covers the lobby.
pub fn touch_send_rect(
    layout: &LanLobbyLayout,
    dialogs: &DialogController,
) -> Option<crate::ui::shell::geom::RectPx> {
    layout.chat_send().filter(|_| on_top(dialogs))
}

/// What the lobby makes of control `id`'s activation; its step is returned.
#[must_use]
pub fn lobby_command(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    targets: &mut ChatTargets<'_>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &OnlineRoomPrefsOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
    id: u16,
) -> Option<LanLobbyStep> {
    let observer = multiplayer_shell_runtime.lan_observer();
    let action = targets
        .lan
        .as_deref_mut()
        .and_then(Option::as_mut)
        .and_then(|runtime| runtime.lobby.activate(id, observer))?;
    dispatch(
        platform,
        renderer,
        screen,
        targets,
        multiplayer_shell_runtime,
        room_prefs,
        dialogs,
        shell_layout,
        lan_service,
        session,
        session_mode,
        strings,
        sounds,
        action,
    )
}

/// Check the pending join timeout and return the next join expiry deadline, if any.
pub fn poll_pending_join(
    renderer: &RendererState,
    targets: &mut ChatTargets<'_>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    sounds: &mut UiSounds,
) -> Option<Instant> {
    let now = Instant::now();
    let expired = {
        let runtime = targets.lan.as_deref_mut().and_then(Option::as_mut)?;
        if let Some(request) = runtime
            .pending_join
            .as_mut()
            .filter(|request| !request.canceling && now >= request.expires)
        {
            // Native5DF410 bounds the request by600 wall buckets. VERA also
            // retires a possibly committed UDP admission before enabling retry;
            // an old reply may not enter setup after the timeout was reported.
            request.canceling = true;
            let game_id = request.game_id;
            runtime
                .requests
                .push(LanServiceRequest::CancelJoin { game_id });
            true
        } else {
            false
        }
    };
    if expired {
        // Native reports a timeout as a denial; VERA says nothing answered.
        let key = if shell_layout.native_controls() {
            "TXT_REQUEST_DENIED"
        } else {
            "VERA:LanJoinNoAnswer"
        };
        report_error(
            renderer,
            targets,
            dialogs,
            shell_layout,
            session,
            session_mode,
            strings,
            sounds,
            key,
        );
    }
    targets
        .lan
        .as_deref()
        .and_then(Option::as_ref)?
        .pending_join
        .as_ref()
        .filter(|request| !request.canceling)
        .map(|request| request.expires)
}

/// One input to BB: a key, the pointer, BACK or the clock.
pub enum LanInput<'a> {
    /// A key event. A release, or a press while the shell holds its input,
    /// does nothing.
    Key(&'a KeyEvent),
    /// A key pressed, by code and text (the input method's, a capture's).
    Press(Option<KeyCode>, Option<&'a str>),
    /// The pointer moved.
    Move,
    /// A mouse button went down (`true`) or up.
    Button(MouseButton, bool),
    /// BACK: the Create Game box and a notice take it as Escape, through
    /// their Cancel and OK; otherwise it is the lobby's Back.
    Back,
    /// The join timeout and the lists' scrollbar repeats.
    Poll,
}

/// What the host does after a [`LanInput`], in order.
pub enum LanEffect {
    /// Cues to play.
    Play(UiSounds),
    /// A leave to slide BB out for.
    Step(LanLobbyStep),
}

/// What the host measures for one [`LanInput`].
pub struct LanSurface {
    pub screen: GameScreen,
    pub session_mode: SessionMode,
    /// The pointer, in the shell's pixels.
    pub pointer: (i32, i32),
    /// Whether a slide or a wait holds the shell's input.
    pub blocked: bool,
}

/// [`input`]'s effects, and for [`LanInput::Poll`] the earliest deadline,
/// which the host schedules with its other shell timers.
#[derive(Default)]
#[must_use = "BB's effects happen only when the host applies them"]
pub struct LanOutput {
    pub effects: Vec<LanEffect>,
    pub deadline: Option<Instant>,
}

/// BB's work for one input. Each item's own work runs before the items
/// after it, as one event's work runs before the next event's.
enum Work<'a> {
    /// A key press, for the boxes or the edits.
    Press(Option<KeyCode>, Option<&'a str>),
    /// The widgets' events of the last input.
    Events,
    /// A control activated, or the observer box or image toggled.
    Command(u16),
    /// A lobby action from an edit or a list.
    Action(LanLobbyAction),
    /// The Create Game box's OK (`true`) or Cancel.
    CloseCreate(bool),
    /// The Direct Connect box's OK (`true`) or Cancel.
    CloseDirectConnect(bool),
    /// Paste clipboard text into the Direct Connect address field for review.
    PasteDirectConnect,
    /// The OS resolver's answer for a confirmed Direct Connect address.
    DirectResolve(Result<SocketAddr, &'static str>),
    /// A notice's OK.
    Acknowledge,
    /// A games-list row picked; a double-click's second press joins.
    Games { row: usize, double_click: bool },
    /// A players-list row picked.
    Players(usize),
    /// Cues, after the work before them.
    Play(UiSounds),
}

enum PlatformAccess<'a> {
    Shared(&'a PlatformState),
    Mutable(&'a mut PlatformState),
}

impl PlatformAccess<'_> {
    fn as_ref(&self) -> &PlatformState {
        match self {
            Self::Shared(p) => p,
            Self::Mutable(p) => p,
        }
    }

    fn clipboard_mut(&mut self) -> Option<&mut crate::app::os_clipboard::OsClipboard> {
        match self {
            Self::Shared(_) => None,
            Self::Mutable(p) => Some(&mut p.clipboard),
        }
    }
}

/// Run one input through BB and return what the host does, in order.
pub fn input(
    platform: &PlatformState,
    renderer: &RendererState,
    targets: ChatTargets<'_>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &mut OnlineRoomPrefsOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    strings: &Strings,
    surface: &LanSurface,
    input: LanInput<'_>,
) -> LanOutput {
    input_inner(
        PlatformAccess::Shared(platform),
        renderer,
        targets,
        multiplayer_shell_runtime,
        room_prefs,
        dialogs,
        shell_layout,
        lan_service,
        session,
        strings,
        surface,
        input,
    )
}

/// Same as [`input`], with OS clipboard access for Direct Connect paste.
#[allow(clippy::too_many_arguments)]
pub fn input_with_clipboard(
    platform: &mut PlatformState,
    renderer: &RendererState,
    targets: ChatTargets<'_>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &mut OnlineRoomPrefsOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    strings: &Strings,
    surface: &LanSurface,
    input: LanInput<'_>,
) -> LanOutput {
    input_inner(
        PlatformAccess::Mutable(platform),
        renderer,
        targets,
        multiplayer_shell_runtime,
        room_prefs,
        dialogs,
        shell_layout,
        lan_service,
        session,
        strings,
        surface,
        input,
    )
}

#[allow(clippy::too_many_arguments)]
fn input_inner(
    mut platform: PlatformAccess<'_>,
    renderer: &RendererState,
    targets: ChatTargets<'_>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &mut OnlineRoomPrefsOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    strings: &Strings,
    surface: &LanSurface,
    input: LanInput<'_>,
) -> LanOutput {
    let mut out = LanOutput::default();
    let ChatTargets {
        route,
        lan: Some(lan),
        multiplayer_setup,
        wol,
    } = targets
    else {
        return out;
    };
    let (x, y) = surface.pointer;
    let mut work = VecDeque::new();
    match input {
        LanInput::Key(event) => {
            if !event.state.is_pressed() || surface.blocked {
                return out;
            }
            let code = match event.physical_key {
                PhysicalKey::Code(code) => Some(code),
                _ => None,
            };
            work.push_back(Work::Press(code, event.text.as_deref()));
        }
        LanInput::Press(code, text) => work.push_back(Work::Press(code, text)),
        LanInput::Move => {
            let observer = multiplayer_shell_runtime.lan_observer();
            sync_gui(renderer, &surface.screen, observer, lan, dialogs, shell_layout);
            dialogs.on_pointer_move(x, y);
            work.push_back(Work::Events);
        }
        LanInput::Button(button, pressed) => {
            if button != MouseButton::Left || surface.blocked {
                return out;
            }
            let observer = multiplayer_shell_runtime.lan_observer();
            sync_gui(renderer, &surface.screen, observer, lan, dialogs, shell_layout);
            // VERA's send key: a platform without Enter sends from the chat box.
            if pressed
                && platform.as_ref().touch_send()
                && touch_send_rect(&layout(&renderer.gpu, shell_layout.wide()), dialogs)
                    .is_some_and(|rect| rect.contains(x, y))
            {
                work.push_back(Work::Press(Some(KeyCode::Enter), None));
            } else {
                if pressed {
                    // A press on an edit focuses it; one on the observer box
                    // or image toggles it.
                    dialogs.on_pointer_down(x, y);
                } else {
                    dialogs.on_pointer_up(x, y);
                }
                work.push_back(Work::Events);
            }
        }
        // The lobby's Create box and notice take BACK first, as their Cancel
        // and OK do.
        LanInput::Back
            if modal_or_creating(lan.as_ref())
                || lan.as_ref().is_some_and(LanShellRuntime::resolving) =>
        {
            work.push_back(Work::Press(Some(KeyCode::Escape), None));
        }
        LanInput::Back => work.push_back(Work::Action(LanLobbyAction::Back)),
        LanInput::Poll => {
            if lan.is_none() || surface.blocked {
                return out;
            }
            let mut sounds = UiSounds::default();
            let deadline = poll_pending_join(
                renderer,
                &mut ChatTargets {
                    route,
                    lan: Some(&mut *lan),
                    multiplayer_setup: &mut *multiplayer_setup,
                    wol: &mut *wol,
                },
                dialogs,
                shell_layout,
                session,
                surface.session_mode,
                strings,
                &mut sounds,
            );
            out.effects.push(LanEffect::Play(sounds));
            if lan.is_none() {
                return out;
            }
            if !on_top(dialogs) {
                out.deadline = deadline;
                return out;
            }
            let repeat = dialogs.poll();
            let mut resolve = lan
                .as_ref()
                .and_then(|runtime| runtime.direct_resolve.as_ref())
                .map(Receiver::try_recv);
            let resolve_deadline = matches!(resolve, Some(Err(TryRecvError::Empty)))
                .then(|| Instant::now() + Duration::from_millis(50));
            let expired = lan
                .as_ref()
                .and_then(|runtime| runtime.direct_resolve_expires)
                .is_some_and(|expires| Instant::now() >= expires);
            if expired {
                resolve = Some(Err(TryRecvError::Disconnected));
            }
            out.deadline = deadline
                .into_iter()
                .chain(repeat)
                .chain(resolve_deadline)
                .min();
            match resolve {
                Some(Ok(result)) => work.push_back(Work::DirectResolve(result)),
                Some(Err(TryRecvError::Disconnected)) => {
                    work.push_back(Work::DirectResolve(Err("VERA:DirectConnectInvalid")));
                }
                _ => {}
            }
            work.push_back(Work::Events);
        }
    }
    while let Some(next) = work.pop_front() {
        let mut then = Vec::new();
        match next {
            Work::Press(..) if lan.is_none() => {}
            // Esc cancels an in-flight Direct Connect resolution instead of
            // opening the main menu or letting the answer arrive later.
            Work::Press(Some(KeyCode::Escape), _)
                if lan.as_ref().is_some_and(LanShellRuntime::resolving) =>
            {
                lan.as_mut()
                    .expect("active BB")
                    .cancel_direct_resolve();
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                if let Some(service) = lan_service.as_mut() {
                    service.stop_network_mod();
                }
            }
            // The boxes take keys and typed text through their buttons/edits.
            Work::Press(code, text) if modal_or_creating(lan.as_ref()) => {
                let inputs = crate::ui::shell::controller::gui_inputs(code, false, text);
                if !inputs.is_empty() {
                    let observer = multiplayer_shell_runtime.lan_observer();
                    sync_gui(renderer, &surface.screen, observer, lan, dialogs, shell_layout);
                    for input in inputs {
                        dialogs.on_input(input);
                    }
                    then.push(Work::Events);
                }
            }
            // 614B30 consumes Escape in either NewEdit; BB command 2 is not sent.
            Work::Press(Some(KeyCode::Escape), _) => {}
            Work::Press(code, text) => {
                let observer = multiplayer_shell_runtime.lan_observer();
                sync_gui(renderer, &surface.screen, observer, lan, dialogs, shell_layout);
                let actions = key_actions(lan, dialogs, code, text);
                then.extend(actions.into_iter().map(Work::Action));
            }
            Work::Events => {
                // The games and players lists play their own GenericClick.
                let mut sounds = UiSounds::default();
                let events =
                    crate::app::shell_main_menu::shell_page_events(dialogs, &mut sounds, false);
                out.effects.push(LanEffect::Play(sounds));
                let creating = lan.as_ref().is_some_and(LanShellRuntime::creating);
                let direct_connect = lan.as_ref().is_some_and(LanShellRuntime::direct_connect);
                for event in events {
                    then.push(match event {
                        page::PageEvent::Activated(OK | CANCEL) if creating => {
                            Work::CloseCreate(event == page::PageEvent::Activated(OK))
                        }
                        page::PageEvent::Activated(OK | CANCEL) if direct_connect => {
                            Work::CloseDirectConnect(event == page::PageEvent::Activated(OK))
                        }
                        page::PageEvent::Activated(DIRECT_CONNECT_FROM_CLIPBOARD)
                            if direct_connect =>
                        {
                            Work::PasteDirectConnect
                        }
                        page::PageEvent::Toggled(DIRECT_CONNECT_USE_TRANSPORT, on)
                            if direct_connect =>
                        {
                            if let Some(runtime) = lan.as_mut() {
                                runtime.use_transport = on;
                            }
                            continue;
                        }
                        page::PageEvent::Activated(OK) => Work::Acknowledge,
                        page::PageEvent::Activated(id)
                        | page::PageEvent::Toggled(id @ (OBSERVER_TOGGLE | OBSERVER_IMAGE), _) => {
                            Work::Command(id)
                        }
                        // A second press in time joins the selected game.
                        page::PageEvent::Selected(GAMES, row)
                        | page::PageEvent::DoubleClicked(GAMES, row) => Work::Games {
                            row: row as usize,
                            double_click: matches!(event, page::PageEvent::DoubleClicked(..)),
                        },
                        // A double-click's second press only notifies LBN_DBLCLK
                        // (0x0061A904..0x0061A945), which this dialog ignores.
                        // RESIDUAL: native also focuses the list (SetFocus, 0x0061A9CB),
                        // which would stop chat typing; VERA keeps chat focus, as for the
                        // games list.
                        page::PageEvent::Selected(PLAYERS, row) => Work::Players(row as usize),
                        _ => continue,
                    });
                }
            }
            Work::Command(id) => {
                let mut sounds = UiSounds::default();
                let step = lobby_command(
                    platform.as_ref(),
                    renderer,
                    &surface.screen,
                    &mut ChatTargets {
                        route,
                        lan: Some(&mut *lan),
                        multiplayer_setup: &mut *multiplayer_setup,
                        wol: &mut *wol,
                    },
                    multiplayer_shell_runtime,
                    room_prefs,
                    dialogs,
                    shell_layout,
                    lan_service,
                    session,
                    surface.session_mode,
                    strings,
                    &mut sounds,
                    id,
                );
                out.effects.push(LanEffect::Play(sounds));
                out.effects.extend(step.map(LanEffect::Step));
            }
            Work::Action(action) => {
                let mut sounds = UiSounds::default();
                let step = dispatch(
                    platform.as_ref(),
                    renderer,
                    &surface.screen,
                    &mut ChatTargets {
                        route,
                        lan: Some(&mut *lan),
                        multiplayer_setup: &mut *multiplayer_setup,
                        wol: &mut *wol,
                    },
                    multiplayer_shell_runtime,
                    room_prefs,
                    dialogs,
                    shell_layout,
                    lan_service,
                    session,
                    surface.session_mode,
                    strings,
                    &mut sounds,
                    action,
                );
                out.effects.push(LanEffect::Play(sounds));
                out.effects.extend(step.map(LanEffect::Step));
            }
            Work::CloseCreate(confirmed) => {
                let step = close_create_box(
                    renderer,
                    &surface.screen,
                    multiplayer_shell_runtime,
                    room_prefs,
                    lan,
                    dialogs,
                    shell_layout,
                    session,
                    confirmed,
                );
                out.effects.extend(step.map(LanEffect::Step));
            }
            Work::CloseDirectConnect(confirmed) => close_direct_connect_box_with_service(
                renderer,
                &surface.screen,
                multiplayer_shell_runtime,
                lan,
                lan_service,
                dialogs,
                shell_layout,
                session,
                strings,
                confirmed,
            ),
            Work::PasteDirectConnect => {
                if let Some(cb) = platform.clipboard_mut() {
                    paste_direct_connect_address(cb, dialogs, lan);
                }
            }
            Work::DirectResolve(result) => {
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                if result.is_err() && let Some(service) = lan_service.as_mut() {
                    service.stop_network_mod();
                }
                apply_direct_target(
                    renderer,
                    &surface.screen,
                    multiplayer_shell_runtime.lan_observer(),
                    lan,
                    dialogs,
                    shell_layout,
                    result,
                );
            }
            Work::Acknowledge => acknowledge(lan, dialogs),
            Work::Games { row, double_click } => {
                let observer = multiplayer_shell_runtime.lan_observer();
                let actions = select_games_row(lan, row, double_click, observer);
                if lan.is_some() {
                    then.extend(actions.into_iter().map(Work::Action));
                    then.push(Work::Play(UiSound::GenericClick.into()));
                }
            }
            Work::Players(row) => {
                if select_players_row(lan, row) {
                    out.effects.push(LanEffect::Play(UiSound::GenericClick.into()));
                }
            }
            Work::Play(sounds) => out.effects.push(LanEffect::Play(sounds)),
        }
        for item in then.into_iter().rev() {
            work.push_front(item);
        }
    }
    out
}

#[cfg(all(test, tests_app_online))]
mod tests {
    use super::*;
    use crate::app::match_runtime::session::NetworkRoomReturn;

    #[test]
    fn discovery_notifies_formation_and_open_flag_changes_without_repeating_advertisements() {
        let mut lobby = LanLobbyState::new("Tester");
        let open = LanGameRow {
            id: 7,
            name: "Host".into(),
            open: true,
        };
        let closed = LanGameRow {
            id: 8,
            name: "Already playing".into(),
            open: false,
        };
        let advertised = vec![open.clone(), closed];
        assert_eq!(
            discovery_notices(&lobby.games, &advertised),
            vec![("Host".into(), true, true)]
        );
        lobby.replace_games(advertised.clone());
        assert!(discovery_notices(&lobby.games, &advertised).is_empty());

        let mut started = open.clone();
        started.open = false;
        assert_eq!(
            discovery_notices(&lobby.games, &[started.clone()]),
            vec![("Host".into(), false, false)]
        );
        lobby.replace_games(vec![started]);
        assert_eq!(
            discovery_notices(&lobby.games, &[open]),
            vec![("Host".into(), true, false)]
        );
        assert!(discovery_notices(&lobby.games, &[]).is_empty());
    }

    #[test]
    fn native_create_and_join_have_different_name_rules_and_error_surfaces() {
        let mut lobby = LanLobbyState::new("@Open@");
        assert_eq!(create_error(&lobby, ""), Some("TXT_NAME_BLANK"));
        assert_eq!(create_error(&lobby, "@Open@"), None);
        assert_eq!(join_error(&lobby, "", &[]), Some("TXT_MUST_SELECT_GAME"));
        lobby.replace_games(vec![LanGameRow {
            id: 7,
            name: "Alice".into(),
            open: false,
        }]);
        lobby.select_game(1);
        assert_eq!(
            create_error(&lobby, "aLiCe"),
            Some("TXT_GAMENAME_MUSTBE_UNIQUE")
        );
        assert_eq!(join_error(&lobby, "", &[]), Some("TXT_NAME_ERROR"));
        assert_eq!(
            join_error(&lobby, "@Open@", &[]),
            Some("ERROR:NameIsReservedWord")
        );
        assert_eq!(
            join_error(&lobby, "@open@", &[]),
            Some("TXT_GAME_IS_CLOSED")
        );
        lobby.games[0].open = true;
        assert_eq!(join_error(&lobby, "@open@", &[]), None);
        assert_eq!(join_error(&lobby, "<Open>", &[]), None);
    }
    #[test]
    fn a_returning_guest_joins_its_host_room_once_it_is_open() {
        let now = Instant::now();
        let mut runtime = LanShellRuntime::new("Guest");
        runtime.take_service_requests();
        let mut session = MatchSession::default();
        session.enter_network(NetworkReturnContext::LanLobby);
        session.wait_for_lan_room("Host".into(), 7, now);
        let game = |id, name: &str, open| LanGameRow {
            id,
            name: name.into(),
            open,
        };
        runtime
            .lobby
            .replace_games(vec![game(8, "Host", true), game(7, "host", false)]);
        assert_eq!(runtime.rejoin_host(&mut session, false, None, now), None);
        assert_eq!(runtime.pending_game(), None);
        runtime
            .lobby
            .replace_games(vec![game(8, "Host", true), game(7, "host", true)]);
        runtime.rejoin_host(&mut session, true, None, now);
        assert_eq!(runtime.pending_game(), Some(7));
        assert!(matches!(
            runtime.take_service_requests().as_slice(),
            [LanServiceRequest::Join {
                game_id: 7,
                observe: true
            }]
        ));
        assert_eq!(session.take_network_room_return(), NetworkRoomReturn::Lobby);

        let mut late = LanShellRuntime::new("Guest");
        session.wait_for_lan_room("Host".into(), 7, now);
        let now = now + Duration::from_secs(120);
        late.lobby.replace_games(vec![game(7, "Host", true)]);
        assert_eq!(
            late.rejoin_host(&mut session, false, None, now),
            Some(RejoinEnd::HostDidNotReturn("Host".into()))
        );
        assert_eq!(late.pending_game(), None);
        assert_eq!(session.take_network_room_return(), NetworkRoomReturn::Lobby);

        // Renamed to a sentinel while it waited: told, as Join would be.
        let mut renamed = LanShellRuntime::new("@Open@");
        renamed.take_service_requests();
        session.wait_for_lan_room("Host".into(), 7, now);
        renamed.lobby.replace_games(vec![game(7, "Host", true)]);
        let refused = join_name_error("@Open@", &[]);
        assert_eq!(
            renamed.rejoin_host(&mut session, false, refused, now),
            Some(RejoinEnd::NameRefused("ERROR:NameIsReservedWord"))
        );
        assert_eq!(renamed.pending_game(), None);
        assert!(renamed.take_service_requests().is_empty());
        assert_eq!(session.take_network_room_return(), NetworkRoomReturn::Lobby);
    }

    #[test]
    fn pending_join_disables_admission_until_a_service_result_releases_it() {
        let mut runtime = LanShellRuntime::new("Tester");
        runtime.lobby.replace_games(vec![LanGameRow {
            id: 7,
            name: "Host".into(),
            open: true,
        }]);
        runtime.lobby.select_game(1);
        assert_eq!(
            runtime.lobby.activate(JOIN, false),
            Some(LanLobbyAction::Join {
                game_id: Some(7),
                observe: false
            })
        );
        runtime.pending_join = Some(PendingJoin {
            game_id: 7,
            observe: false,
            expires: Instant::now() + JOIN_TIMEOUT,
            canceling: false,
        });
        assert!(!runtime.lobby.enabled);
        assert_eq!(runtime.lobby.activate(CREATE, false), None);
        assert_eq!(runtime.lobby.select_game(0), None);
        assert_eq!(runtime.pending_game(), Some(7));
        runtime.release_request();
        assert_eq!(runtime.pending_game(), None);
        assert!(runtime.lobby.enabled);
        assert_eq!(
            runtime.lobby.activate(CREATE, false),
            Some(LanLobbyAction::Create { observe: false })
        );
    }

    #[test]
    fn native_rejection_reason_one_uses_observer_request_and_unknown_reason_has_no_modal() {
        assert_eq!(denial_modal(1, false), Some("TXT_GAME_FULL"));
        assert_eq!(denial_modal(1, true), Some("TXT_OBSERVER_FULL"));
        assert_eq!(denial_modal(4, false), None);
        assert_eq!(denial_modal(7, false), Some("TXT_SERIAL_DUP"));
        assert_eq!(denial_modal(9, false), Some("TXT_JOINBAN"));
    }

    /// With the game's string table loaded, VERA's own refusal still shows
    /// its sentence, not the table's MISSING:'…', and the game's labels keep
    /// the table's text.
    #[test]
    fn vera_refusal_shows_its_sentence_beside_the_string_table() {
        let csf = crate::assets::csf_file::test_csf(&[("TXT_REQUEST_DENIED", "Request denied")]);
        assert_eq!(
            crate::i18n::label(Some(&csf), denial_modal(8, false).unwrap(), ""),
            "VERA20k build or enabled gameplay features differ."
        );
        assert_eq!(
            crate::i18n::label(Some(&csf), "TXT_REQUEST_DENIED", ""),
            "Request denied"
        );
    }
}

#[cfg(all(test, tests_app_online))]
mod direct_connect_tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV6};

    #[test]
    fn pasting_a_physical_address_replaces_a_previous_mod_choice() {
        let mut runtime = LanShellRuntime::new("Guest");
        let decl = crate::assets::mod_definition::NetTransportDecl {
            module: "net.wasm".into(),
            name: "Overlay".into(),
            address_prefix: Some("ov".into()),
        };
        runtime.transport_decl = Some((decl, Default::default()));
        runtime.paste_transport_choice("ovINVITE");
        assert!(runtime.use_transport);
        runtime.paste_transport_choice("192.168.1.42");
        assert!(!runtime.use_transport);
        runtime.transport_decl.as_mut().unwrap().0.address_prefix = None;
        runtime.use_transport = true;
        runtime.paste_transport_choice("custom");
        assert!(runtime.use_transport);
    }

    #[test]
    fn reopening_sockets_cancels_queued_and_resolving_mod_joins() {
        let mut runtime = LanShellRuntime::new("Guest");
        runtime.use_transport = true;
        let (tx, rx) = std::sync::mpsc::channel();
        runtime.direct_resolve = Some(rx);
        runtime.forget_transport_join();
        let peer = SocketAddr::from(([10, 200, 0, 1], 1234));
        assert!(tx.send(Ok(peer)).is_err());
        runtime.use_transport = true;
        runtime.queue_direct_join(peer, false);
        runtime.forget_transport_join();
        assert!(runtime.pending_join.is_none() && runtime.lobby.enabled);
        assert!(runtime.take_service_requests().iter().all(|r| matches!(r, LanServiceRequest::Refresh)));
    }

    #[test]
    fn direct_connect_modal_blocks_the_touch_chat_enter_shortcut() {
        let layout = LanLobbyLayout::new(800, 600, crate::ui::shell::geom::RETAIL_SCALE)
            .with_touch_send(true);
        let mut dialogs = DialogController::default();
        dialogs.push(PAGE.dialog);
        let send = touch_send_rect(&layout, &dialogs).unwrap();
        dialogs.push_modal(MODAL);
        assert_eq!(touch_send_rect(&layout, &dialogs), None);
        dialogs.pop();
        assert_eq!(touch_send_rect(&layout, &dialogs), Some(send));
    }

    #[test]
    fn direct_connect_edit_accepts_a_port_and_routes_enter_and_escape() {
        for (key, action) in [(KeyCode::Enter, OK), (KeyCode::Escape, CANCEL)] {
            let mut dialogs = DialogController::default();
            dialogs.push(PAGE.dialog);
            dialogs.push_modal(MODAL);
            let root = dialogs.root_in(MODAL).unwrap();
            page::ensure_built(dialogs.gui_mut(), root, || direct_connect_spec(None, false));
            dialogs.focus_control(MODAL, Some(DIRECT_CONNECT_ADDRESS));
            let address = "localhost:5000";
            for (code, text) in [(None, Some(address)), (Some(key), None)] {
                for input in crate::ui::shell::controller::gui_inputs(code, false, text) {
                    dialogs.on_input(input);
                }
            }
            assert_eq!(dialogs.text(MODAL, DIRECT_CONNECT_ADDRESS), address);
            let events = dialogs.drain_events();
            assert!(
                page::page_events(dialogs.gui(), events)
                    .contains(&page::PageEvent::Activated(action))
            );
        }
    }

    #[test]
    fn direct_connect_waits_for_the_typed_endpoint_and_preserves_observer_mode() {
        let mut runtime = LanShellRuntime::new("Guest");
        let endpoint = resolve_direct_target("127.0.0.1:5000").unwrap();
        runtime.queue_direct_join(endpoint, true);
        assert_eq!(
            runtime.take_service_requests(),
            vec![
                LanServiceRequest::Refresh,
                LanServiceRequest::DirectJoin {
                    endpoint,
                    observe: true
                },
            ]
        );
        assert!(!runtime.lobby.enabled);
        let mut lan = Some(runtime);
        let local = MultiplayerShellRuntime::pending_startup(1).local_participant();
        let acceptance = |port| LanJoinAcceptance {
            game_id: crate::app::lan_service::endpoint_id(SocketAddr::from((
                Ipv4Addr::LOCALHOST,
                port,
            ))),
            local: local.clone(),
            host: local.clone(),
            observer_row: None,
        };
        assert!(join_accepted(ShellRoute::LanLobby, &mut lan, acceptance(1234)).is_none());
        assert!(matches!(
            join_accepted(ShellRoute::LanLobby, &mut lan, acceptance(5000)),
            Some(LanLobbyStep::JoinAccepted(_))
        ));
        assert!(join_accepted(ShellRoute::LanLobby, &mut lan, acceptance(5000)).is_none());
    }

    #[test]
    fn direct_target_hands_raw_input_to_the_os_resolver() {
        assert_eq!(
            resolve_direct_target("192.168.1.5"),
            Ok(SocketAddr::from((Ipv4Addr::new(192, 168, 1, 5), 1234)))
        );
        assert_eq!(
            resolve_direct_target("10.0.0.1:5000"),
            Ok(SocketAddr::from((Ipv4Addr::new(10, 0, 0, 1), 5000)))
        );
        assert_eq!(
            resolve_direct_target(" 127.0.0.1 "),
            Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, 1234)))
        );
    }

    #[test]
    fn direct_target_refuses_addresses_that_cannot_identify_a_host() {
        for input in [
            "127.0.0.1:0",
            "0.0.0.0",
            "255.255.255.255:1234",
            "224.0.0.1",
            "::",
            "[::]",
            "[::]:1234",
            "[::1]:0",
            "[ff02::1]:1234",
            "ff02::1",
            "fe80::1",
            "[fe80::1]:1234",
            "[::1%2]:1234",
            "[::ffff:255.255.255.255%3]:1234",
        ] {
            assert_eq!(resolve_direct_target(input), Err("VERA:DirectConnectInvalid"));
        }
    }

    #[test]
    fn direct_target_accepts_ipv6_literals_with_default_and_explicit_ports() {
        assert_eq!(
            resolve_direct_target("::1"),
            Ok(SocketAddr::from((Ipv6Addr::LOCALHOST, 1234)))
        );
        assert_eq!(
            resolve_direct_target("  ::1  "),
            Ok(SocketAddr::from((Ipv6Addr::LOCALHOST, 1234)))
        );
        assert_eq!(
            resolve_direct_target("[::1]:5000"),
            Ok(SocketAddr::from((Ipv6Addr::LOCALHOST, 5000)))
        );
        assert_eq!(
            resolve_direct_target("[2001:db8::1]"),
            Ok(SocketAddr::from((
                "2001:db8::1".parse::<Ipv6Addr>().unwrap(),
                1234
            )))
        );
        assert_eq!(
            resolve_direct_target("2001:db8::1"),
            Ok(SocketAddr::from((
                "2001:db8::1".parse::<Ipv6Addr>().unwrap(),
                1234
            )))
        );
        assert_eq!(
            resolve_direct_target("[2001:db8::1]:5000"),
            Ok(SocketAddr::from((
                "2001:db8::1".parse::<Ipv6Addr>().unwrap(),
                5000
            )))
        );
    }

    #[test]
    fn direct_target_accepts_ipv6_scope_ids() {
        let link_local: Ipv6Addr = "fe80::1".parse().unwrap();
        assert_eq!(
            resolve_direct_target("[fe80::1%1]:1234"),
            Ok(SocketAddr::V6(SocketAddrV6::new(link_local, 1234, 0, 1)))
        );
        assert_eq!(
            resolve_direct_target("fe80::1%1"),
            Ok(SocketAddr::V6(SocketAddrV6::new(link_local, 1234, 0, 1)))
        );
    }

    #[test]
    fn direct_target_normalizes_ipv4_mapped_ipv6() {
        let mapped = SocketAddr::from(("::ffff:192.0.2.5".parse::<Ipv6Addr>().unwrap(), 5000));
        let ipv4 = SocketAddr::from(("192.0.2.5".parse::<Ipv4Addr>().unwrap(), 5000));
        assert_eq!(direct_target(mapped), Some(ipv4));
        assert_eq!(resolve_direct_target("[::ffff:192.0.2.5]:5000"), Ok(ipv4));
    }

    #[test]
    fn direct_host_selection_prefers_ipv4_and_uses_aaaa_only() {
        let v4 = SocketAddr::from((Ipv4Addr::new(192, 0, 2, 1), 1234));
        let v6 = SocketAddr::from(("2001:db8::1".parse::<Ipv6Addr>().unwrap(), 1234));
        let invalid = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 1234));
        assert_eq!(select_host_target([v6, v4]), Some(v4));
        assert_eq!(select_host_target([v6]), Some(v6));
        assert_eq!(select_host_target([invalid, v6]), Some(v6));
        assert_eq!(select_host_target([]), None);
    }

    #[test]
    fn direct_target_refuses_unresolvable_and_empty_input() {
        assert_eq!(
            resolve_direct_target("   "),
            Err("VERA:DirectConnectInvalid")
        );
        assert_eq!(
            resolve_direct_target("this-is-not-a-resolvable-host.invalid"),
            Err("VERA:DirectConnectInvalid")
        );
        for input in [
            "[::1",
            "[]:1234",
            "[::1]:abc",
            "[::1]:",
            "example.invalid:1234",
        ] {
            assert_eq!(
                resolve_direct_target(input),
                Err("VERA:DirectConnectInvalid"),
                "{input}"
            );
        }
    }

    #[test]
    fn direct_connect_box_gates_the_lobby() {
        let mut runtime = LanShellRuntime::new("Tester");
        assert!(!runtime.direct_connect());
        assert!(!runtime.resolving());
        assert!(leaves_escape(Some(&runtime)));
        assert!(!modal_or_creating(Some(&runtime)));
        runtime.direct_connect = true;
        assert!(runtime.direct_connect());
        assert!(!leaves_escape(Some(&runtime)));
        assert!(modal_or_creating(Some(&runtime)));
    }

    #[test]
    fn direct_resolve_keeps_escape_and_restores_the_lobby_when_canceled() {
        let mut runtime = LanShellRuntime::new("Tester");
        let (_tx, rx) = mpsc::channel();
        runtime.direct_resolve = Some(rx);
        runtime.direct_resolve_expires = Some(Instant::now() + DIRECT_RESOLVE_TIMEOUT);
        runtime.lobby.set_enabled(false);
        assert!(runtime.resolving());
        assert!(!leaves_escape(Some(&runtime)));
        runtime.cancel_direct_resolve();
        assert!(!runtime.resolving());
        assert!(runtime.direct_resolve_expires.is_none());
        assert!(runtime.lobby.enabled);
        assert!(leaves_escape(Some(&runtime)));
    }

    #[test]
    fn sanitize_clipboard_address_takes_first_non_empty_line() {
        assert_eq!(sanitize_clipboard_address(""), None);
        assert_eq!(sanitize_clipboard_address("  \r\n\t "), None);
        assert_eq!(
            sanitize_clipboard_address("  192.168.1.42  \nextra line"),
            Some("192.168.1.42".into())
        );
        assert_eq!(
            sanitize_clipboard_address("\n\r\t tcomFwABC123\x07\r\nsecond"),
            Some("tcomFwABC123".into())
        );
        assert!(should_auto_select_transport("tcomFwABC123", Some("tc")));
        assert!(!should_auto_select_transport("192.168.1.42", Some("tc")));
        assert!(!should_auto_select_transport("tcomFwABC123", None));
        let huge = "a".repeat(MAX_CLIPBOARD_ADDRESS_BYTES + 500);
        assert_eq!(
            sanitize_clipboard_address(&huge).unwrap().len(),
            MAX_CLIPBOARD_ADDRESS_BYTES
        );
    }
}
