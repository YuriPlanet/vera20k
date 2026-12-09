//! Network setup lifetime and service handoff: LAN BC005DE520 /
//! BD005E1CA0 and WOL C20078F7F0 / C900791B10. MatchSession owns accepted
//! setup/participants/seed. This adapter owns outstanding shell requests and
//! the dialog's temporary input/prompt state. WOL-only behaviour lives in
//! `wol`; every shared helper branches on GameMode like the native ones.

mod actions;
pub(crate) mod agreement;
pub(crate) mod bans;
pub(crate) mod campaign_room;
mod cooperative;
pub(crate) use cooperative::{
    chooser_rows as cooperative_chooser_rows, resume as resume_cooperative,
};
pub(crate) mod maps;
#[cfg(all(test, tests_app))]
mod network_build;
mod service;
pub(crate) use service::{
    HostOptions, NetworkSetupEvent, accept_network_map_source, accept_network_random_map_preview,
    fail_go_delivery, fail_go_handoff, invalidate_network_agreement, poll,
    prepare_lan_guest_handoff, refuse_local_acceptance, service_event, set_network_map_progress,
};
mod team_menus;
mod teams;
pub(crate) use teams::{lobby_refused_newest_option, lobby_refused_option, starts_needed};
pub(crate) mod view;
mod wol;
pub(crate) use actions::{
    apply_action, begin_external_lan_go, commit_map_selection, commit_start, open_choose_map,
};
pub(crate) use view::view;
pub(crate) use wol::{
    WolStartUser, balance_teams, guest_users_listed, kicked_key, local_left, map_status,
    player_choices, player_ready, resident_seed, send_first_choices, user_joined, user_kicked,
    user_left, verify, verify_layout, verify_mismatch_parts, verify_pointer, verify_poll_scroll,
    verify_sync,
};

use super::{App, AppState};
use crate::app::PlatformState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::shell_transition;
use crate::app::frontend::skirmish_session::SetupProfile;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::session::{MatchSession, NetworkVacancy};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::scenario_catalog::ScenarioCatalog;
use crate::app::strings::Strings;
use crate::skirmish_launch::{SkirmishHumanSlot, SkirmishLaunchSession};
use crate::ui::multiplayer_setup::{MultiplayerSetupState, SetupDialog, SetupFlavor};
use crate::ui::shell::controller::DialogController;
use crate::ui::wol_chat::WolChatLine;
use crate::ui::wol_lobby::RoomWatching;
use crate::util::config::GameConfig;
use crate::util::time::Instant;

/// How long a VERA room keeps quiet about joins: see
/// `NetworkSetupProtocol::quiet_joins_until`.
const QUIET_JOINS: std::time::Duration = std::time::Duration::from_secs(3);

/// Requests are service-boundary observations. They never create a peer,
/// acknowledge readiness or complete GO without an admitted response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NetworkSetupRequest {
    PublishOptions,
    PublishRoster,
    /// Cooperative's campaign record, the `C0` text type `0x17` carries to
    /// every guest (`0x0049D680` through `0x005E3720`).
    PublishCooperativeCampaign(String),
    MapStatus(u8),
    PrepareMapForHandoff {
        received_budget: i32,
    },
    PlayerChoices {
        row: u8,
        slot: crate::skirmish_launch::SkirmishLocalSlot,
        observer: bool,
    },
    Ready(bool),
    RequestAcceptance,
    Kick {
        name: String,
        /// VERA's rooms: the host's own kick, which keeps the player out of
        /// the room for five minutes. Joins the host turns away do not.
        keep_out: bool,
    },
    Leave,
    Chat(Vec<u16>),
    Go {
        agreed_seed: u32,
        max_ahead_frames: i32,
    },
    /// WOL chat through API+0x3C/+0xE8/+0xF8/+0x60 (`0077E1D0`, `0077E300`,
    /// `0078A6B0`, `0078A8F0`, `0078A470`). Locally echoed lines are not
    /// requests. Reply targets are resolved by the service from `00B77E30`.
    WolChat(WolChatLine),
    WolEmote(Vec<u16>),
    /// C2 commit `0x790BB9`: API+0x48 StartGame with every channel user.
    StartGame {
        users: Vec<String>,
    },
    /// `0078F000`: channel mode/topic/limit advertisement of this game.
    Advertise,
    /// VERA's room: the host's Balance sends `/balance` as typed.
    Balance,
    /// Host join sink `007A6E7D`: tell a new user which row is the observer
    /// row (`"O<digit>"`, 8 when there is none).
    ObserverSlot {
        name: String,
        row: u8,
    },
}

/// The setup's start as its inputs see it. The online live service owns the
/// outstanding request (`StartPreparation`) and sets this phase with it; the
/// classic WOL service goes from Idle straight to Submitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartPhase {
    Idle,
    /// VERA's online host: the final settings are published and the guests
    /// accept that revision; the lobby's `start` is not sent yet.
    Preparing,
    /// WOL `00B77DEC`/`00B77E28` after the host's StartGame request, until
    /// the server's OnGameStart rejects it; a matching OnGameStart holds it
    /// (`[0xB77E28] = 2`) until the abort or the match. A guest enters it
    /// only there.
    Submitted,
}

impl StartPhase {
    /// Native's drops while StartGame is pending: the parse's option texts,
    /// `A` and `K` (`0x5E3E73..0x5E3E90`) and a guest's `R` (`0x7A8260`).
    /// Preparing takes them:
    /// its guests' `A` and `K` on the final revision complete it, and an `R`
    /// cancels it.
    pub(crate) fn submitted(self) -> bool {
        self == Self::Submitted
    }

    /// The host's room holds still from its Start until the abort or the
    /// match: its edits, the join queue and a newcomer's seat wait, as C2's
    /// do while StartGame is pending. While the guests accept, only a guest's
    /// own change, the host's kick or a departure changes the settings, and
    /// each cancels the start.
    pub(crate) fn in_progress(self) -> bool {
        self != Self::Idle
    }
}

pub(crate) struct NetworkSetupProtocol {
    campaign_catalog: Vec<campaign_room::CampaignSeries>,
    locked: bool,
    /// WOL Quick Match (`[0xA8B244]` 1): the game channel's nodes and start
    /// run without C2/C9 (`0x007A6208..0x007A6229`, `0x0078A36C..0x0078A386`)
    /// under the runner's `0x117`.
    quick_match: bool,
    /// A launcher or a watch supplied the setup: it has no dialog.
    /// Negotiated(0) starts loading directly; a direct LAN launch takes GO.
    external: bool,
    /// Written only through [`Self::set_start_phase`].
    start_phase: StartPhase,
    /// WOL guest `[0xA8D610]`: the first other user the user-list sink
    /// added (`0x7A7627..0x7A763D`); its row shows `wolhost.pcx`.
    wol_host: Option<String>,
    /// WOL Start Game Now's connection verify `0x130` over C2/C9, from
    /// OnGameStart until the negotiation ends.
    wol_verify: Option<crate::ui::wol_verify::WolVerifyDialog>,
    start_requested: bool,
    accept_eligible: bool,
    /// LAN5DD5E5/5DD690/5DD950: send admission, drain and reply phases.
    lan_go: Option<LanGoWait>,
    transfer_progress: Option<(u32, u32)>,
    return_after_notice: bool,
    /// The guest verified the host's map locally at its last change
    /// (`0x006951F0`).
    local_map_verified: bool,
    /// WOL C9: the verified map is a loose file on disk (`RawFileClass`
    /// exists, `0x005E7604..0x005E76E8`), so no local preview loads.
    local_map_loose: bool,
    /// The guest's `[0xAC1154]` from the host's preview, numbered so the
    /// renderer rebuilds its texture once per arrival.
    received_preview: Option<(u32, crate::map::preview::DecodedPreview)>,
    /// Derived from the same admitted source as the received image.
    received_preview_bounds: Option<crate::map::preview::PreviewSourceBounds>,
    received_preview_count: u32,
    /// VERA's rooms: where the host's options last put the local player
    /// (its team, and whether it watches), and where the player last asked
    /// to be, so that a move the host made is told in chat
    /// (`service::tell_moved`).
    seat_place: Option<SeatPlace>,
    asked_place: Option<SeatPlace>,
    /// VERA's rooms: the local player's place in the join queue in the
    /// host's last options (`service::tell_moved`).
    queue_place: Option<usize>,
    /// VERA's rooms tell no join until then (`service::tell_joined`): a LAN
    /// guest first hears from everyone already there, and an online host's
    /// room seats the players back from a match again as joiners.
    quiet_joins_until: Option<Instant>,
    /// VERA's online room: its host's Watching from Create Game, which its
    /// options carry until the online lobby refuses it. Off in every other
    /// setup, whose options leave it out.
    watching: RoomWatching,
    requests: Vec<NetworkSetupRequest>,
}

/// A player's place in VERA's room: its team, and whether it watches.
type SeatPlace = (crate::skirmish_launch::LaunchTeam, bool);

/// A move of the local player that the host made, told in its chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostMove {
    Team(u8),
    OffTeam,
    Spectators,
    Seat,
}

/// The native blocking GO loops decide which global packets are consumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LanGoReceiveMode {
    Normal,
    Defer,
    RepliesOnly,
}

#[derive(Debug)]
enum LanGoWait {
    HostSending {
        pending: Vec<usize>,
    },
    HostDrain {
        pending: Vec<usize>,
        timer: crate::app::match_runtime::session::WallBucketTimer,
    },
    HostReplies {
        pending: Vec<usize>,
        timer: crate::app::match_runtime::session::WallBucketTimer,
    },
    GuestPreparing,
    GuestSending,
    GuestDrain,
    Complete,
    HandingOff,
    Failed,
}

impl LanGoWait {
    fn receive_mode(&self) -> LanGoReceiveMode {
        match self {
            Self::HostReplies { .. } => LanGoReceiveMode::RepliesOnly,
            _ => LanGoReceiveMode::Defer,
        }
    }

    fn packets_queued(self, now: u32) -> anyhow::Result<Self> {
        use crate::app::match_runtime::session::WallBucketTimer;
        match self {
            Self::HostSending { pending } => Ok(Self::HostDrain {
                pending,
                timer: WallBucketTimer::start(now, 1200),
            }),
            Self::GuestSending => Ok(Self::GuestDrain),
            _ => anyhow::bail!("GO packets were queued outside their send phase"),
        }
    }

    fn observe(self, now: u32, queued: usize, service_ok: bool) -> Self {
        use crate::app::match_runtime::session::WallBucketTimer;
        match self {
            Self::HostDrain { pending, timer } => {
                // Original5DD629 JNZ exits while time remains. A fresh timer
                // therefore skips this drain; an expired one keeps servicing
                // until the queue empties. Do not turn it into a timeout.
                if queued == 0 || timer.remaining(now) != 0 {
                    if pending.is_empty() {
                        Self::Complete
                    } else {
                        Self::HostReplies {
                            pending,
                            timer: WallBucketTimer::start(now, 600),
                        }
                    }
                } else {
                    Self::HostDrain { pending, timer }
                }
            }
            Self::HostReplies { pending, timer } => {
                if pending.is_empty() || timer.remaining(now) == 0 {
                    Self::Complete
                } else {
                    Self::HostReplies { pending, timer }
                }
            }
            // 5DD950..97D exits on queue empty or a false541820 result.
            Self::GuestDrain if queued == 0 || !service_ok => Self::Complete,
            phase => phase,
        }
    }

    fn acknowledge(&mut self, source: usize) {
        if let Self::HostReplies { pending, .. } = self {
            pending.retain(|candidate| *candidate != source);
            if pending.is_empty() {
                *self = Self::Complete;
            }
        }
    }
}

/// Called before every global dequeue, including after a GO reply changed phase.
pub(crate) fn lan_go_receive_mode(protocol: Option<&NetworkSetupProtocol>) -> LanGoReceiveMode {
    protocol
        .and_then(|protocol| protocol.lan_go.as_ref())
        .map_or(LanGoReceiveMode::Normal, LanGoWait::receive_mode)
}

/// Call only after the complete GO broadcast or the guest's Type13 was admitted.
pub(crate) fn mark_lan_go_packets_queued(
    protocol: &mut Option<NetworkSetupProtocol>,
    now: u32,
) -> anyhow::Result<()> {
    let protocol = protocol
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("GO send has no setup owner"))?;
    anyhow::ensure!(
        matches!(
            protocol.lan_go,
            Some(LanGoWait::HostSending { .. } | LanGoWait::GuestSending)
        ),
        "GO packets were queued outside their send phase"
    );
    let phase = protocol
        .lan_go
        .take()
        .ok_or_else(|| anyhow::anyhow!("no GO send is pending"))?;
    protocol.lan_go = Some(phase.packets_queued(now)?);
    Ok(())
}

/// The transport supplies observations, while this owner decides progression.
/// A true result requires current guest timing followed by GoCompleted.
pub(crate) fn observe_lan_go_transport(
    protocol: &mut Option<NetworkSetupProtocol>,
    now: u32,
    queued: usize,
    service_ok: bool,
) -> bool {
    let Some(protocol) = protocol.as_mut() else {
        return false;
    };
    if let Some(phase) = protocol.lan_go.take() {
        protocol.lan_go = Some(phase.observe(now, queued, service_ok));
    }
    matches!(protocol.lan_go, Some(LanGoWait::Complete))
}

impl NetworkSetupProtocol {
    /// The host's options put the local player at `place`: the move to tell
    /// it, if any. The first options are none, and neither is the place the
    /// player last asked for; options the host sent before an ask arrived
    /// leave the ask waiting, and any move ends it.
    fn host_placed(&mut self, place: SeatPlace) -> Option<HostMove> {
        let before = self.seat_place.replace(place)?;
        if before == place || self.asked_place.take() == Some(place) {
            return None;
        }
        match (before.1, place) {
            (false, (_, true)) => Some(HostMove::Spectators),
            (true, (_, false)) => Some(HostMove::Seat),
            (false, (crate::skirmish_launch::LaunchTeam::Team(team), false)) => {
                Some(HostMove::Team(team))
            }
            (false, (crate::skirmish_launch::LaunchTeam::None, false)) => Some(HostMove::OffTeam),
            // A spectator's team plays no part.
            (true, (_, true)) => None,
        }
    }

    fn new(dialog: SetupDialog, quick_match: bool) -> Self {
        let host = dialog.host;
        // C2's 0x497 (the advertisement) never runs without C2.
        let wol_host = dialog.wol() && host && !quick_match;
        Self {
            campaign_catalog: Vec::new(),
            locked: false,
            quick_match,
            external: false,
            start_phase: StartPhase::Idle,
            wol_host: None,
            wol_verify: None,
            start_requested: false,
            accept_eligible: false,
            lan_go: None,
            transfer_progress: None,
            return_after_notice: false,
            local_map_verified: false,
            local_map_loose: false,
            received_preview: None,
            received_preview_bounds: None,
            received_preview_count: 0,
            seat_place: None,
            asked_place: None,
            queue_place: None,
            quiet_joins_until: (!dialog.wol() && !host).then(|| Instant::now() + QUIET_JOINS),
            watching: RoomWatching::Off,
            requests: if wol_host {
                // C2 0x497: the advertisement 78F000.
                vec![
                    NetworkSetupRequest::PublishOptions,
                    NetworkSetupRequest::Advertise,
                ]
            } else if host && !quick_match {
                vec![NetworkSetupRequest::PublishOptions]
            } else {
                Vec::new()
            },
        }
    }

    /// A launcher's or a watch's setup (`external`): with no dialog it
    /// publishes no options or advertisement, since a launcher or the lobby
    /// agreed the room.
    fn dialogless(dialog: SetupDialog) -> Self {
        Self {
            external: true,
            requests: Vec::new(),
            ..Self::new(dialog, false)
        }
    }

    /// No join is told for a moment: see `quiet_joins_until`.
    pub(crate) fn quiet_joins(&mut self) {
        self.quiet_joins_until = Some(Instant::now() + QUIET_JOINS);
    }

    pub(crate) fn set_start_phase(&mut self, phase: StartPhase) {
        self.start_phase = phase;
    }

    /// The host's StartGame with every channel user (C2's `0x790BB9`, Quick
    /// Match's `0x0077EA53..0x0077EB72`), then `[0xB77DEC]` until
    /// OnGameStart answers. A start already under way takes no second one.
    fn submit_start(&mut self, users: Vec<String>) -> bool {
        if self.start_phase.in_progress() {
            return false;
        }
        self.set_start_phase(StartPhase::Submitted);
        self.requests.push(NetworkSetupRequest::StartGame { users });
        true
    }

    pub(crate) fn lan_go_send_pending(&self) -> bool {
        matches!(
            self.lan_go,
            Some(
                LanGoWait::HostSending { .. } | LanGoWait::GuestPreparing | LanGoWait::GuestSending
            )
        )
    }

    pub(crate) fn finish_campaign_rules(&mut self, map_verified: bool, watching: bool) {
        self.transfer_progress = None;
        self.accept_eligible = map_verified;
        if !watching { self.report_map_status(u8::from(map_verified)); }
    }

    pub(crate) fn report_map_status(&mut self, status: u8) {
        self.requests.retain(|request| !matches!(request, NetworkSetupRequest::MapStatus(_)));
        self.requests.push(NetworkSetupRequest::MapStatus(status));
    }

    pub(crate) fn take_service_requests(&mut self) -> Vec<NetworkSetupRequest> {
        std::mem::take(&mut self.requests)
    }

    fn record_remote_user_left(&mut self, host: bool, operator: bool) {
        if host {
            self.requests.push(NetworkSetupRequest::PublishOptions);
        } else if operator {
            self.requests.push(NetworkSetupRequest::Leave);
        }
    }

    pub(crate) fn editable(&self) -> bool {
        !self.locked
    }

    /// Publish the current accepted choices followed by their display rows.
    pub(crate) fn republish_setup(&mut self) {
        self.requests.extend([
            NetworkSetupRequest::PublishOptions,
            NetworkSetupRequest::PublishRoster,
        ]);
    }

    /// The room's Watching as its options carry it (docs/en/lobby-protocol.md
    /// "Watching"): `delayed` or `live`, and nothing while it is off, which
    /// the lobby reads as off. `lobby_watches` is what the online lobby's
    /// list of matches to watch answered: a lobby from before watching
    /// (`Some(false)`) is never sent it.
    pub(crate) fn published_watching(&self, lobby_watches: Option<bool>) -> Option<&'static str> {
        if lobby_watches == Some(false) {
            return None;
        }
        match self.watching {
            RoomWatching::Delayed => Some("delayed"),
            RoomWatching::Live => Some("live"),
            RoomWatching::Off => None,
        }
    }

    /// A lobby confirmed to lack the match list cannot share Watching.
    pub(crate) fn stop_legacy_watching(&mut self) -> bool {
        if self.watching == RoomWatching::Off {
            return false;
        }
        self.watching = RoomWatching::Off;
        self.requests.push(NetworkSetupRequest::PublishOptions);
        true
    }

    /// Presentation of the active service operation, never map ownership or
    /// transfer transport. Completion is a separate admitted service result.
    pub(crate) fn transfer_progress(&self) -> Option<(u32, u32)> {
        self.transfer_progress
    }

    /// The guest's preview when its map did not verify: the host's, with its
    /// arrival number.
    pub(crate) fn received_preview(&self) -> Option<(u32, &crate::map::preview::DecodedPreview)> {
        self.received_preview
            .as_ref()
            .map(|(count, preview)| (*count, preview))
    }

    /// The guest's `[0xAC1154]` comes from its own copy of the map
    /// (`0x005E74E0`).
    pub(crate) fn local_preview(&self) -> bool {
        self.local_map_verified && !self.local_map_loose
    }

    /// Physical resources were verified by the shared map/source owners.
    /// Keep any earlier qualified local preview; a received source without
    /// a chooser record instead uses the already-decoded received surface.
    fn accept_verified_map_source(&mut self) {
        self.transfer_progress = None;
        if !self.local_map_verified {
            self.local_map_loose = true;
        }
        self.local_map_verified = true;
    }

    pub(crate) fn received_preview_bounds(
        &self,
    ) -> Option<&crate::map::preview::PreviewSourceBounds> {
        self.received_preview_bounds.as_ref()
    }

    fn accept_preview_bounds(&mut self, bounds: Option<crate::map::preview::PreviewSourceBounds>) {
        self.received_preview_bounds = bounds;
    }

    /// Only an admitted map-identity change invalidates the derived image and
    /// marker bounds (5E74E0..5E7513). Reusing the same source after an upload
    /// completed must not depend on another physical transfer to restore them.
    fn invalidate_received_preview(&mut self, map_changed: bool) {
        if !map_changed {
            return;
        }
        self.received_preview = None;
        self.received_preview_bounds = None;
    }
}

impl NetworkSetupProtocol {
    /// A player can retry a map transfer from a visible setup dialog.
    pub(crate) fn offers_map_retry(&self) -> bool {
        !self.quick_match && !self.external
    }
}

/// The admitted setup is a WOL Quick Match game channel's, with no dialog.
pub(crate) fn quick_match(protocol: Option<&NetworkSetupProtocol>) -> bool {
    protocol.is_some_and(|protocol| protocol.quick_match)
}

/// Android: Start Game's verify dialog `0x130` is up.
#[cfg(target_os = "android")]
pub(crate) fn verify_up(protocol: Option<&NetworkSetupProtocol>) -> bool {
    wol::verify(protocol).is_some()
}

/// The admitted setup's start; Idle without a setup.
pub(crate) fn start_phase(protocol: Option<&NetworkSetupProtocol>) -> StartPhase {
    protocol.map_or(StartPhase::Idle, |protocol| protocol.start_phase)
}

/// A launcher or watch supplied the admitted setup, with no dialog.
pub(crate) fn external(protocol: Option<&NetworkSetupProtocol>) -> bool {
    protocol.is_some_and(|protocol| protocol.external)
}

/// The network visit an external launch enters: GameMode 4 (relay) or 3
/// (direct LAN) with the launcher's canonical session admitted as this
/// client's setup. Source 0 is the room owner, as in the lobby's
/// `game_started` users, and the direct host.
pub(crate) fn accept_external_session(
    session: &mut crate::app::match_runtime::session::MatchSession,
    launch: SkirmishLaunchSession,
    context: crate::app::match_runtime::session::NetworkReturnContext,
) -> anyhow::Result<()> {
    let host = launch.local_player_index == 0;
    session.enter_network(context);
    session.accept_network_setup(launch, host, None, false)
}

/// Install an external launch's setup without a dialog
/// (`NetworkSetupProtocol::dialogless`): the launcher already agreed the
/// room. `room_map` is the map's name in an online room (`[Relay] Room`).
pub(crate) fn install_external_setup(
    game_config: Option<&GameConfig>,
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    launch: SkirmishLaunchSession,
    context: crate::app::match_runtime::session::NetworkReturnContext,
    room_map: Option<&str>,
) -> anyhow::Result<()> {
    // The parser resolved the launcher's map beside spawn.ini to a local
    // path. Participants keep it in different directories, and the world
    // hashes the map name, so load that file as this client's physical
    // source under its shared logical name, as a LAN guest's download: the
    // room's name, which its in-game players' worlds hash too, else the
    // file's.
    let mut launch = launch;
    let path = launch
        .selected_map_file
        .clone()
        .ok_or_else(|| anyhow::anyhow!("external launch has no map"))?;
    let logical = match room_map {
        Some(name) => name.to_owned(),
        None => std::path::Path::new(&path)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| anyhow::anyhow!("external map has no file name"))?
            .to_owned(),
    };
    crate::map::source::validate_network_map_name(&logical)?;
    let loaded = {
        let root = &game_config
            .ok_or_else(|| anyhow::anyhow!("no asset directory"))?
            .paths
            .ra2_dir;
        let assets = process_assets
            .manager()
            .ok_or_else(|| anyhow::anyhow!("retail assets are unavailable"))?;
        crate::map::source::load_network_map_ini(root, &path, assets)?
    };
    let effective = crate::map::source::effective_network_map_digest(&loaded.ini, false, false);
    launch.selected_map_file = Some(logical);
    accept_external_session(&mut match_state.session, launch, context)?;
    match_state
        .session
        .accept_external_network_map_source(loaded.source, effective)?;
    frontend.network_setup_protocol = Some(NetworkSetupProtocol::dialogless(dialog(
        frontend,
        shell_layout,
        match_state,
    )));
    Ok(())
}

/// A watcher's setup (docs/en/lobby-protocol.md "Watching"): the options every
/// player's game accepted, as a guest accepts them, standing in the seat of
/// the player `options.launch.local_player_index` names. It has no dialog,
/// changes none of this player's own preferences, and its map arrives as a
/// guest's does ([`accept_network_map_source`]).
pub(crate) fn install_watch_setup(
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    options: HostOptions,
    room: crate::app::match_runtime::session::NetworkRoom,
) -> anyhow::Result<()> {
    let HostOptions {
        launch,
        map_metadata,
        vacancies,
        observer_row,
        ..
    } = options;
    let file = launch
        .selected_map_file
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("the match has no map"))?;
    anyhow::ensure!(
        !crate::map::rmg::is_seed_selection(file),
        "watching a generated map is unavailable"
    );
    maps::validate_room_map_name(file)?;
    let session = &mut match_state.session;
    session.enter_network(crate::app::match_runtime::session::NetworkReturnContext::Wol);
    session.accept_network_setup(launch.clone(), false, observer_row, true)?;
    session.set_network_room(room);
    let capacity = map_metadata.player_capacity;
    session.accept_network_host_setup(launch, vacancies, capacity, observer_row, false)?;
    session.accept_network_map_metadata(map_metadata, None, true)?;
    frontend.network_setup_protocol = Some(NetworkSetupProtocol::dialogless(dialog(
        frontend,
        shell_layout,
        match_state,
    )));
    Ok(())
}

/// A white (0xFFFFFFFF) CSF line in the setup chat log: Start refusals and
/// WOL chat notices.
fn chat_notice(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    key: &str,
    args: &[crate::assets::csf_file::CsfArg],
) {
    let text = crate::assets::csf_file::format_csf(&strings.label(key, key), args);
    room_notice(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules,
        process_assets,
        strings,
        &text,
    );
}

pub(super) fn room_notice(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    text: &str,
) {
    crate::app::shell_lan::append_room_chat(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules,
        process_assets,
        strings,
        crate::ui::lan_shell::LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
}

/// The setup dialog the admitted session shows: GameMode4 is WOL C2/C9.
pub(crate) fn dialog(
    frontend: &FrontendState,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
) -> SetupDialog {
    let flavor = if match_state.session_mode() == SessionMode::Wol {
        SetupFlavor::Wol
    } else {
        SetupFlavor::Lan
    };
    setup_dialog(frontend, shell_layout, match_state.session.host(), flavor)
}

/// The setup dialog this process presents. Only native diagnostics keep the
/// guest's Accept and the WOL Page buttons (`SetupDialog::modern`).
pub(crate) fn setup_dialog(
    frontend: &FrontendState,
    shell_layout: &ShellLayout,
    host: bool,
    flavor: SetupFlavor,
) -> SetupDialog {
    let modern = match flavor {
        SetupFlavor::Wol => frontend.wol.as_ref().is_some_and(|visit| visit.modern_ui()),
        SetupFlavor::Lan => !shell_layout.native_controls(),
    };
    SetupDialog {
        host,
        flavor,
        modern,
    }
}

fn profile(dialog: SetupDialog) -> SetupProfile {
    if dialog.wol() {
        SetupProfile::Wol
    } else {
        SetupProfile::Lan
    }
}

/// Setup Back/failure returns to the service lobby that created it: a fresh
/// LAN BB, or the WOL lobby 0x113 with its channel list re-requested.
fn open_service_lobby(state: &mut AppState, dialog: SetupDialog) {
    if dialog.wol() {
        crate::app::shell_wol::open_lobby(state, false);
    } else {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        );
        App::open_lan_lobby(
            &state.platform,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &state.maps,
            &mut state.match_state,
            rules_source,
            &mut state.shell_rules,
            &mut state.process_assets,
            &state.strings,
            &mut state.audio.sfx_player,
            &mut state.settings,
            &state.random,
        );
    }
}

fn abandon_host_setup(state: &mut AppState, dialog: SetupDialog) {
    if dialog.wol() {
        crate::app::shell_wol::lobby::host_setup_left(state.frontend.wol.as_mut());
    }
    open_service_lobby(state, dialog);
}

impl App {
    /// BC/C2 creation: restore the service's own setup profile. LAN BC then
    /// consumes Main -> CRT seed initialization at005DEC3B..5C; C2 draws no
    /// RNG (no 65C7E0/7CB49D/7CB4AA callee in 0078F7F0). Assignment still
    /// uses the retained Scenario cursor; gameplay reseeds both streams later
    /// at0052E619.
    ///
    /// Returns whether the setup opened. VERA: map archives are optional, so a
    /// catalog can have no eligible map; a WOL host then leaves the channel it
    /// just created.
    pub(crate) fn open_host_setup(state: &mut AppState, observe: bool) -> bool {
        let dialog = SetupDialog {
            host: true,
            ..dialog(&state.frontend, &state.shell_layout, &state.match_state)
        };
        // VERA's compact online flow opens a mode that offers AI opponents.
        // Native diagnostic visits retain their saved mode selection.
        let prefer_computer_mode = dialog.wol()
            && !observe
            && state
                .frontend
                .wol
                .as_ref()
                .is_some_and(|visit| visit.modern_ui());
        let result = state.frontend.multiplayer_shell_runtime.new_network_setup(
            profile(dialog),
            prefer_computer_mode,
            state.maps.catalog(),
            state.maps.modes(),
            state
                .frontend
                .skirmish_shell_state
                .launch_options_base
                .clone(),
            state.frontend.skirmish_shell_state.trackbar_bounds,
            observe,
            if dialog.wol() {
                crate::app::shell_wol::lobby::room(state.frontend.wol.as_ref())
            } else {
                Default::default()
            },
        );
        let (mut launch, vacancies) = match result {
            Ok(value) => value,
            Err(error) => {
                log::error!("Could not restore network setup: {error:#}");
                abandon_host_setup(state, dialog);
                return false;
            }
        };
        // VERA: the room shares its host's rules, the Terrain Deformation and
        // Superweapon Limit of the host's skirmish Game Options and the
        // Building Production Queue of the Options page, which the host can
        // change in the room's Game Options. Quick Match plays the original
        // game; `MatchSession::network_personal_rules` decides what a match
        // plays.
        if !(dialog.wol()
            && crate::app::shell_wol::lobby::quick_match_runner(state.frontend.wol.as_ref()))
        {
            launch.options.host_rules =
                crate::skirmish_launch::HostRules::from_own(state.process_assets.personal_rules());
        }
        if let Err(error) = install_setup(
            &state.platform,
            &state.config,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.dialogs,
            &state.maps,
            &mut state.match_state,
            &state.process_assets,
            launch,
            dialog,
            vacancies,
            Some(if observe { 0 } else { 7 }),
        ) {
            log::error!("Could not admit local network setup: {error:#}");
            abandon_host_setup(state, dialog);
            return false;
        }
        // The WOL C2's own +20/+18 calls (0x791293, 0x7912A3) belong to a
        // later chain; LAN BC runs them here.
        if !dialog.wol()
            && let Err(error) = cooperative::host_opened(
                state.config.game_config(),
                &mut state.frontend,
                &state.maps,
                &mut state.match_state.session,
                &state.process_assets,
            )
        {
            log::error!("Could not open the Cooperative campaign: {error:#}");
        }
        let agreed_seed = if dialog.wol() {
            wol::resident_seed(state.random.startup_seed(), &state.match_state.sim_runtime)
        } else {
            let main = crate::app::state::process_main_draws(state.random.main());
            initialize_host_seed(&main, state.random.crt_mut())
        };
        state
            .match_state
            .session
            .set_network_start_seed(agreed_seed)
            .expect("BC owns an editable admitted setup");
        state
            .match_state
            .session
            .set_network_player_ready(0, true)
            .expect("BC owns the local host node");
        true
    }

    /// A guest's setup before the host's full options arrive: retained
    /// options supply the initial controls, with the first mode, no map and
    /// the local node alone in rows that are all Open. LAN BD opens when
    /// Packet7 closes BB; the packet7 peer's identity belongs to the service
    /// envelope until the type3 roster admission, and Accept stays disabled
    /// until a map-availability response. WOL C9 adds its own steps
    /// ([`App::open_wol_joined_setup`]).
    ///
    /// Returns whether the setup opened; a refused one reopens the service
    /// lobby.
    pub(crate) fn open_joined_setup(
        state: &mut AppState,
        local: SkirmishHumanSlot,
        observer_row: Option<u8>,
        flavor: SetupFlavor,
    ) -> bool {
        let Some(mode) = state.maps.modes().first().cloned() else {
            return false;
        };
        let launch = SkirmishLaunchSession::from_rows(
            crate::skirmish_launch::SkirmishLaunchMode::from_game_mode(&mode),
            None,
            vec![local],
            0,
            Vec::new(),
            state
                .frontend
                .skirmish_shell_state
                .launch_options_base
                .clone(),
        );
        let dialog = setup_dialog(&state.frontend, &state.shell_layout, false, flavor);
        if let Err(error) = install_setup(
            &state.platform,
            &state.config,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.dialogs,
            &state.maps,
            &mut state.match_state,
            &state.process_assets,
            launch,
            dialog,
            [NetworkVacancy::Open; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
            observer_row,
        ) {
            log::error!("Could not admit the {flavor:?} join: {error:#}");
            open_service_lobby(state, dialog);
            return false;
        }
        true
    }
}

/// BC005DEC3B..61, consuming the shared Main and thread-local CRT owners.
/// Source: executed host_seed controls in tools/storage_oracle/lan_lobby.json.
fn initialize_host_seed(
    main: &crate::sim::rng::MainRngDraws,
    crt: &mut crate::util::legacy_crt_rng::LegacyCrtRng,
) -> u32 {
    crt.reseed(main.ranged(1, 32767) as u32);
    u32::from(crt.draw15())
}

fn install_setup(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    maps: &Maps,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    launch: SkirmishLaunchSession,
    dialog: SetupDialog,
    vacancies: [NetworkVacancy; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
    observer_row: Option<u8>,
) -> anyhow::Result<()> {
    let host = dialog.host;
    if !host {
        // Type7 uses setters with drawflag0. BC New only reads the retained
        // preferences, including concrete values behind Random markers.
        frontend
            .multiplayer_shell_runtime
            .update_local_preferences(launch.local_player(), launch.mode.id);
    }
    match_state
        .session
        .accept_network_setup(launch, host, observer_row, dialog.modern)?;
    let quick_match =
        dialog.wol() && crate::app::shell_wol::quick_match::mode_active(frontend.wol.as_ref());
    if dialog.wol() {
        let room = crate::app::shell_wol::lobby::room(frontend.wol.as_ref());
        match_state.session.set_network_room(room);
        // C2's lockout in a tournament or clan room, after the profile
        // restore (0x79132A..0x7913D1): Short Game and Bases on; the AI
        // count is already 0 on WOL.
        if host && room.tournament_or_clan() && !quick_match {
            let mut options = match_state
                .session
                .network_setup()
                .expect("admitted setup")
                .options
                .clone();
            options.short_game = true;
            options.bases = true;
            match_state.session.set_network_options(options)?;
        }
    }
    if host {
        for (row, vacancy) in vacancies.iter().copied().enumerate().take(8) {
            if match_state.session.network_vacancy(row as u8).is_some() {
                match_state
                    .session
                    .set_network_vacancy(row as u8, vacancy)?;
            }
        }
    }
    if host {
        let launch = match_state.session.network_setup().expect("admitted host");
        if let Some(map) = maps.catalog().shell_maps().iter().find(|map| {
            launch
                .selected_map_file
                .as_deref()
                .is_some_and(|file| file.eq_ignore_ascii_case(&map.file_name))
        }) {
            let removed = match_state.session.select_network_map(
                launch.mode.clone(),
                map.file_name.clone(),
                map.player_capacity,
            )?;
            debug_assert!(removed.is_empty(), "new host has no remote peers");
        }
        // VERA profile rows8..29 follow capacity admission: expanding the
        // initial eight rows opens the new suffix. Restore saved Closed rows
        // through the same row-kind owner afterward; Open rows and any removed
        // out-of-capacity AI keep the map owner's result. Native rows above
        // were restored in their original order (FUN_005ED5A0).
        for (row, vacancy) in vacancies.into_iter().enumerate().skip(8) {
            if vacancy == NetworkVacancy::Closed
                && match_state.session.network_vacancy(row as u8).is_some()
            {
                match_state
                    .session
                    .set_network_vacancy(row as u8, vacancy)?;
            }
        }
        // A VERA room holds the people its host allowed at Create Game and
        // opens its spectator row if spectators may join, but for Quick
        // Match's matchbot game.
        if dialog.modern && !quick_match {
            let limits = frontend.room_limits;
            let session = &mut match_state.session;
            session.set_network_people_limit(limits.players)?;
            session.set_network_spectators(limits.spectators)?;
        }
        if let Some(file) = match_state
            .session
            .network_setup()
            .and_then(|launch| launch.selected_map_file.clone())
        {
            let metadata =
                local_map_metadata(config.game_config(), maps.catalog(), process_assets, &file)?;
            match_state
                .session
                .accept_network_map_metadata(metadata, None, true)?;
        }
    }
    frontend.lan = None;
    let mut setup_ui = MultiplayerSetupState::default();
    // VERA's rooms list their players first, from the first page.
    if !dialog.modern
        && let Some(row) = match_state
            .session
            .network_setup()
            .and_then(|launch| launch.local_player().raw_slot_index)
    {
        setup_ui.show_row(usize::from(row), dialog.rows_per_page());
    }
    frontend.multiplayer_setup = Some(setup_ui);
    let mut protocol = NetworkSetupProtocol::new(dialog, quick_match);
    if dialog.modern && !quick_match {
        protocol.campaign_catalog = campaign_room::discover(config.game_config());
    }
    // VERA's online room publishes its host's Watching from Create Game,
    // also when it comes back after a match; Quick Match's lobby decides.
    if dialog.host && dialog.modern && dialog.wol() && !quick_match {
        protocol.watching = frontend.wol_room_watching;
    }
    frontend.network_setup_protocol = Some(protocol);
    if !quick_match && match_state.session.host() {
        note_scenario(frontend, maps, &match_state.session);
    }
    if quick_match {
        // 0x117 stays up and takes the lines; no dialog opens.
        platform.window.request_redraw();
        return Ok(());
    }
    show_dialog(&platform.window, shell_art, frontend, dialogs, dialog);
    Ok(())
}

/// `[0xA8B254]` after the host's map choice (BC open `0x005ED668`, Use Map
/// `0x005E7370`, C2 `0x00790DFE`): the selected map's record, or 0 when it
/// has none (`0x005ED660`). Quick Match's setup has no dialog and never
/// writes it, nor does an options parse.
/// RESIDUAL: a guest's dialog init writes it too (C9 `0x00792978` with the
/// mode's `+0x44` default, the LAN lobby `0x005DCB3B`/`0x005DDA8C`); VERA's
/// guests keep the previous value. Only a guest's `+0x20` before the host's
/// C0 reads it.
pub(super) fn note_scenario(frontend: &mut FrontendState, maps: &Maps, session: &MatchSession) {
    let index = session
        .network_setup()
        .and_then(|launch| launch.selected_map_file.as_deref())
        .and_then(|file| {
            maps.catalog()
                .records()
                .iter()
                .position(|record| record.file_name.eq_ignore_ascii_case(file))
        })
        .unwrap_or(0);
    frontend.multiplayer_shell_runtime.set_scenario_index(index);
}

pub(crate) fn show_statics(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) {
    let Some(view) = view(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules,
        process_assets,
        strings,
    ) else {
        return;
    };
    let heading = strings.label(view.page().title_key, view.page().title_key);
    if let Some(ui) = frontend.multiplayer_setup.as_mut() {
        ui.statics
            .show(&heading, &view.mode_label, &view.map_label, Instant::now());
        ui.shown = true;
    }
}

pub(crate) fn remember_setup(
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
) {
    let profile = profile(dialog(frontend, shell_layout, match_state));
    let session = &match_state.session;
    if session.host()
        && let Some(launch) = session.network_setup()
    {
        let vacancies = session.network_remembered_vacancies();
        let choices = std::array::from_fn(|row| session.network_row_choices(row as u8));
        frontend.multiplayer_shell_runtime.remember_network_setup(
            profile,
            launch,
            vacancies,
            choices,
            maps.catalog(),
        );
    }
    persist_setup_preferences(frontend, shell_layout, match_state);
}

fn persist_setup_preferences(
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
) {
    if match_state.session.host() {
        let profile = profile(dialog(frontend, shell_layout, match_state));
        frontend
            .multiplayer_shell_runtime
            .persist_network_setup(profile);
    } else {
        frontend
            .multiplayer_shell_runtime
            .persist_local_preferences();
    }
}

/// The network setup's scenario description, Session+0xEA (`0x00A8B322`).
/// It can come from the host when no local scenario record qualifies. It
/// belongs to the accepted session, not a phantom entry in the discovery
/// catalog (ParsePacket5E51C4..5E5409).
pub(crate) fn map_display_name<'a>(
    scenario_catalog: &'a ScenarioCatalog,
    session: &'a MatchSession,
) -> Option<&'a str> {
    let file = session.network_setup()?.selected_map_file.as_deref()?;
    session
        .network_map_metadata()
        .map(|metadata| metadata.display_name.as_str())
        .or_else(|| {
            scenario_catalog
                .shell_maps()
                .iter()
                .find(|map| map.file_name.eq_ignore_ascii_case(file))
                .map(|map| map.display_name.as_str())
        })
}

pub(crate) fn local_map_metadata(
    game_config: Option<&GameConfig>,
    scenario_catalog: &ScenarioCatalog,
    process_assets: &ProcessAssets,
    file: &str,
) -> anyhow::Result<crate::app::match_runtime::session::NetworkMapMetadata> {
    let config = game_config
        .ok_or_else(|| anyhow::anyhow!("network map requires a configured retail root"))?;
    let assets = process_assets
        .manager()
        .ok_or_else(|| anyhow::anyhow!("network map requires the active retail sources"))?;
    let ares = process_assets.reads_ares_way();
    scenario_catalog.network_map_metadata(file, &config.paths.ra2_dir, assets, ares)
}

/// Setup Back returns to a newly constructed BB (LAN) or the WOL lobby
/// 0x113, leaving the process preference/RNG owners and the WOL login intact
/// and clearing the admitted setup through its owner.
pub(crate) fn commit_back(state: &mut AppState) {
    let dialog = leave_setup(
        &mut state.shell_art,
        &mut state.frontend,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state,
    );
    if dialog.wol() && dialog.host {
        crate::app::shell_wol::lobby::host_setup_left(state.frontend.wol.as_mut());
    }
    open_service_lobby(state, dialog);
}

/// PrepareSession after a network match. LAN builds a new BB; WOL enters
/// `WOL_Main` again, whose lobby runner runs with postmatch set
/// (`0x77B44B`) and rejoins the previous chat lobby.
pub(crate) fn return_after_match(state: &mut AppState) {
    let dialog = leave_setup(
        &mut state.shell_art,
        &mut state.frontend,
        &state.shell_layout,
        &state.maps,
        &mut state.match_state,
    );
    if dialog.wol() {
        crate::app::shell_wol::reenter_after_match(state);
    } else {
        // PrepareSession plays INTRO (gamemd.exe 0x0052DCB6..0x0052DCCB,
        // init.cpp:1023-1025) before the LAN lobby call at 0x0052E418.
        if let Some(assets) = state.process_assets.manager() {
            let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            state.audio.maintain_main_menu_theme(assets, now_ms);
        }
        crate::app::lan_service::restart_lobby_visit(&mut state.frontend, &mut state.match_state);
        App::reopen_lan_room(state);
    }
}

/// Finish the old network visit before loading an offline replay from its
/// result page. The lobby still receives the match result and relay departure.
pub(crate) fn leave_match_for_replay(
    shell_art: &mut crate::app::frontend::shell_art::ShellArt,
    frontend: &mut crate::app::frontend::state::FrontendState,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    maps: &crate::app::maps::Maps,
    match_state: &mut crate::app::match_runtime::state::MatchState,
) -> bool {
    if match_state.session.network_return_context().is_none() {
        return false;
    }
    let dialog = leave_setup(shell_art, frontend, shell_layout, maps, match_state);
    if !dialog.wol() {
        crate::app::lan_service::close(frontend, match_state);
    }
    dialog.wol()
}

/// VERA: the room goes on unshown while its player looks round the public
/// lobby (docs/en/lobby-protocol.md "Visiting the lobby"); [`show_room`] shows
/// it again and [`abandon_for_wol_runner`] ends it.
pub(crate) fn hide_room(
    frontend: &mut FrontendState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
) {
    crate::app::input::multiplayer_setup::park_chat(frontend, dialogs, shell_layout, match_state);
    frontend.skirmish_shell_state.choose_map_modal = None;
    if let Some(ui) = frontend.multiplayer_setup.as_mut() {
        ui.show_game_options(None);
    }
    frontend.shell_route = crate::app::shell_route::ShellRoute::WolLobby;
}

/// The hidden room is back on screen as it is now.
pub(crate) fn show_room(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
) {
    let dialog = dialog(frontend, shell_layout, match_state);
    show_dialog(window, shell_art, frontend, dialogs, dialog);
    // Read on the page just shown.
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(frontend.shell_route, &frontend.screen),
        shell_rules,
        &match_state.sim_runtime,
    );
    crate::app::input::multiplayer_setup::unpark_chat(
        renderer,
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules,
        process_assets,
        strings,
    );
}

/// The setup's dialog on screen, newly installed or shown again.
fn show_dialog(
    window: &crate::app::state::PlatformWindow,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    dialog: SetupDialog,
) {
    let route = crate::app::shell_route::ShellRoute::NetworkSetup;
    App::show_shell_page(frontend, dialogs, route, dialog.page().dialog);
    frontend.skirmish_shell_state.choose_map_modal = None;
    shell_art.clear_map_preview();
    shell_transition::invalidate_main_menu_dialog_instance(frontend, dialogs);
    window.request_redraw();
}

/// Type8's synchronous native departure drain blocks further setup input.
/// The LAN service resumes the existing Kicked transition when it finishes.
pub(crate) fn lock_lan_departure(protocol: &mut Option<NetworkSetupProtocol>) {
    if let Some(protocol) = protocol.as_mut() {
        protocol.locked = true;
    }
}

/// The WOL runner closes every dialog (`LAB_00787F98`) while C2/C9 runs:
/// the setup is dropped through its owner without reopening a lobby.
pub(crate) fn abandon_for_wol_runner(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
) {
    leave_setup(shell_art, frontend, shell_layout, maps, match_state);
}

fn leave_setup(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    match_state: &mut MatchState,
) -> SetupDialog {
    let dialog = dialog(frontend, shell_layout, match_state);
    let unlocked = frontend
        .network_setup_protocol
        .as_ref()
        .is_some_and(|p| !p.locked);
    if dialog.wol() && crate::app::shell_wol::quick_match::mode_active(frontend.wol.as_ref()) {
        // C2/C9's teardowns write the settings (0x6990A0, 0x5ED400); the
        // Quick Match path has neither and writes none.
    } else if unlocked && dialog.wol() && !dialog.host {
        // C9 (0x791B10) and the local-leave tail 0x785740 write no
        // settings: no 0x6990A0 or 0x5ED400 on Back, a kick or the host
        // leaving.
    } else if unlocked {
        remember_setup(frontend, shell_layout, maps, match_state);
    } else {
        // A completed/failed handoff already snapshotted raw choices before
        // assignment. Never replace Random markers with resolved launch data.
        persist_setup_preferences(frontend, shell_layout, match_state);
    }
    frontend.multiplayer_setup = None;
    frontend.network_setup_protocol = None;
    shell_art.clear_map_preview();
    frontend.skirmish_shell_state.choose_map_modal = None;
    if !dialog.wol() {
        crate::app::lan_service::leave_setup(match_state);
    }
    match_state.session.return_to_network_lobby();
    dialog
}

/// VERA asks first: a guest's online room offers its map before the
/// transfer downloads it (`shell_wol::live_service::maps`).
pub(crate) fn offer_missing_map(
    window: &crate::app::state::PlatformWindow,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &MatchState,
    name: String,
    message: String,
    button_key: &'static str,
) {
    // The offer takes the pointer from a row's open list too.
    crate::app::input::multiplayer_setup::drop_pointer(
        frontend,
        dialogs,
        shell_layout,
        match_state,
        true,
    );
    if let Some(ui) = frontend.multiplayer_setup.as_mut() {
        ui.map_offer = Some(crate::ui::multiplayer_setup::MapOffer {
            name,
            message,
            button_key,
            downloading: false,
            opened: Instant::now(),
        });
    }
    window.request_redraw();
}

/// The offer's map arrived, changed, or its transfer ended.
pub(crate) fn close_missing_map_offer(
    window: &crate::app::state::PlatformWindow,
    multiplayer_setup: &mut Option<MultiplayerSetupState>,
) {
    if let Some(ui) = multiplayer_setup.as_mut()
        && ui.map_offer.take().is_some()
    {
        window.request_redraw();
    }
}

/// Whether the player pressed Download; the offer then shows the download.
pub(crate) fn missing_map_download_agreed(
    multiplayer_setup: Option<&MultiplayerSetupState>,
) -> bool {
    multiplayer_setup
        .and_then(|ui| ui.map_offer.as_ref())
        .is_some_and(|offer| offer.downloading)
}

/// The shared CE owner admitted its OK/default key.
pub(crate) fn acknowledge_notice(state: &mut AppState) {
    if let Some(ui) = state.frontend.multiplayer_setup.as_mut() {
        ui.notice = None;
    }
    let notice = crate::ui::multiplayer_setup::NOTICE_BOX;
    state.dialogs.close(notice);
    if state
        .frontend
        .network_setup_protocol
        .as_ref()
        .is_some_and(|protocol| protocol.return_after_notice)
    {
        App::leave_shell_dialog(
            state,
            shell_transition::ShellSlideKind::NetworkSetup(dialog(
                &state.frontend,
                &state.shell_layout,
                &state.match_state,
            )),
            crate::app::shell_network_setup::commit_back,
        );
    }
    state.platform.window.request_redraw();
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn remote_user_departure_queues_native_wol_requests_in_protocol_order() {
        let mut host = NetworkSetupProtocol::new(
            SetupDialog {
                host: true,
                flavor: SetupFlavor::Wol,
                modern: false,
            },
            false,
        );
        assert_eq!(
            host.take_service_requests(),
            vec![
                NetworkSetupRequest::PublishOptions,
                NetworkSetupRequest::Advertise,
            ]
        );
        host.record_remote_user_left(true, false);
        assert_eq!(
            host.take_service_requests(),
            vec![NetworkSetupRequest::PublishOptions]
        );

        let mut guest = NetworkSetupProtocol::new(
            SetupDialog {
                host: false,
                flavor: SetupFlavor::Wol,
                modern: false,
            },
            false,
        );
        guest.record_remote_user_left(false, true);
        assert_eq!(
            guest.take_service_requests(),
            vec![NetworkSetupRequest::Leave]
        );
        guest.record_remote_user_left(false, false);
        assert!(guest.take_service_requests().is_empty());
    }

    /// The online service prepares the host's StartGame before it submits
    /// it: a Quick Match guest's next `A` then sends no second one.
    #[test]
    fn a_prepared_start_takes_no_second_start_game() {
        let mut host = NetworkSetupProtocol::new(
            SetupDialog {
                host: true,
                flavor: SetupFlavor::Wol,
                modern: false,
            },
            true,
        );
        let users = vec!["Guest".to_owned(), "Host".to_owned()];
        assert!(host.submit_start(users.clone()));
        assert_eq!(
            host.take_service_requests(),
            vec![NetworkSetupRequest::StartGame {
                users: users.clone()
            }]
        );
        host.set_start_phase(StartPhase::Preparing);
        assert!(!host.submit_start(users));
        assert!(host.take_service_requests().is_empty());
        assert_eq!(host.start_phase, StartPhase::Preparing);
    }

    /// A VERA room's options carry its host's Watching, and leave it out
    /// while it is off. A lobby from before watching drops it once: the
    /// room publishes again without it, and a later refusal moves on.
    #[test]
    fn a_lobby_from_before_watching_drops_it_once() {
        let mut room = NetworkSetupProtocol::new(
            SetupDialog {
                host: true,
                flavor: SetupFlavor::Wol,
                modern: true,
            },
            false,
        );
        room.take_service_requests();
        assert_eq!(room.published_watching(None), None);
        room.watching = RoomWatching::Live;
        assert_eq!(room.published_watching(None), Some("live"));
        room.watching = RoomWatching::Delayed;
        assert_eq!(room.published_watching(None), Some("delayed"));
        assert!(room.stop_legacy_watching());
        assert_eq!(
            room.take_service_requests(),
            [NetworkSetupRequest::PublishOptions]
        );
        assert_eq!(room.published_watching(None), None);
        assert!(!room.stop_legacy_watching());
        assert!(room.take_service_requests().is_empty());
    }

    /// The lobby's list of matches to watch settles it: a lobby without one
    /// is never sent the room's Watching, and one with it refused something
    /// else, so the room keeps its Watching.
    #[test]
    fn the_lobbys_list_of_matches_decides_watching() {
        let mut room = NetworkSetupProtocol::new(
            SetupDialog {
                host: true,
                flavor: SetupFlavor::Wol,
                modern: true,
            },
            false,
        );
        room.take_service_requests();
        room.watching = RoomWatching::Live;
        assert_eq!(room.published_watching(Some(false)), None);
        assert_eq!(room.published_watching(Some(true)), Some("live"));
        assert!(room.take_service_requests().is_empty());
        assert_eq!(room.published_watching(Some(true)), Some("live"));
    }

    /// A guest is told the moves its host made, not the answers to its own
    /// asks: options the host sent before an ask arrived change nothing.
    #[test]
    fn a_guest_is_told_only_the_moves_its_host_made() {
        use crate::skirmish_launch::LaunchTeam::{None as NoTeam, Team};
        let mut guest = NetworkSetupProtocol::new(
            SetupDialog {
                host: false,
                flavor: SetupFlavor::Lan,
                modern: true,
            },
            false,
        );
        assert_eq!(guest.host_placed((NoTeam, false)), None);
        guest.asked_place = Some((Team(1), false));
        assert_eq!(guest.host_placed((NoTeam, false)), None);
        assert_eq!(guest.host_placed((Team(1), false)), None);
        assert_eq!(guest.host_placed((Team(2), false)), Some(HostMove::Team(2)));
        assert_eq!(
            guest.host_placed((Team(2), true)),
            Some(HostMove::Spectators)
        );
        assert_eq!(guest.host_placed((Team(0), true)), None);
        assert_eq!(guest.host_placed((Team(0), false)), Some(HostMove::Seat));
        assert_eq!(guest.host_placed((NoTeam, false)), Some(HostMove::OffTeam));
    }

    #[test]
    fn lan_go_drain_gates_match_executed_original_branches() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/lan_messages.json",
        ))
        .unwrap();
        for case in corpus["go_waits"]["host"].as_array().unwrap() {
            let start = case["start"].as_u64().unwrap() as u32;
            let now = case["now"].as_u64().unwrap() as u32;
            let queued = case["queued"].as_u64().unwrap() as usize;
            let phase = LanGoWait::HostSending { pending: vec![1] }
                .packets_queued(start)
                .unwrap()
                .observe(now, queued, true);
            let expected = if case["service_calls"].as_u64().unwrap() == 0 {
                LanGoReceiveMode::RepliesOnly
            } else {
                LanGoReceiveMode::Defer
            };
            assert_eq!(phase.receive_mode(), expected, "{case}");
        }
        for case in corpus["go_waits"]["guest"].as_array().unwrap() {
            let phase = LanGoWait::GuestSending
                .packets_queued(100)
                .unwrap()
                .observe(
                    100,
                    case["queued"].as_u64().unwrap() as usize,
                    case["service_ok"].as_bool().unwrap(),
                );
            assert_eq!(
                matches!(phase, LanGoWait::Complete),
                case["service_calls"].as_u64().unwrap() == 0,
                "{case}"
            );
        }
    }

    #[test]
    fn lan_go_admission_reply_and_timeout_phases_remain_separate() {
        let mut phase = LanGoWait::HostSending {
            pending: vec![1, 2],
        };
        phase.acknowledge(1);
        assert_eq!(phase.receive_mode(), LanGoReceiveMode::Defer);
        let mut phase = phase.packets_queued(100).unwrap().observe(100, 3, true);
        phase.acknowledge(9);
        phase.acknowledge(1);
        phase.acknowledge(1);
        assert_eq!(phase.receive_mode(), LanGoReceiveMode::RepliesOnly);
        let phase = phase.observe(699, 3, true);
        assert_eq!(phase.receive_mode(), LanGoReceiveMode::RepliesOnly);
        assert!(matches!(phase.observe(700, 3, true), LanGoWait::Complete));

        let unsent = LanGoWait::GuestSending.observe(100, 0, true);
        assert!(matches!(unsent, LanGoWait::GuestSending));
        let sent = unsent.packets_queued(100).unwrap();
        let waiting = sent.observe(101, 1, true);
        assert!(matches!(waiting, LanGoWait::GuestDrain));
        assert!(matches!(waiting.observe(102, 0, true), LanGoWait::Complete));
    }

    #[test]
    fn repeated_host_entries_match_native_main_to_crt_seed_history() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/storage_oracle/lan_lobby.json",
        ))
        .unwrap();
        for case in corpus["host_seed"].as_array().unwrap() {
            let main = crate::sim::rng::MainRng::new(case["main_seed"].as_u64().unwrap());
            let mut crt = crate::util::legacy_crt_rng::LegacyCrtRng::default();
            for entry in case["entries"].as_array().unwrap() {
                assert_eq!(
                    main.native_state_hex(),
                    entry["main_before"].as_str().unwrap()
                );
                let seed = initialize_host_seed(&main.draws(), &mut crt);
                assert_eq!(u64::from(seed), entry["transmitted_seed"].as_u64().unwrap());
                assert_eq!(
                    main.native_state_hex(),
                    entry["main_after"].as_str().unwrap()
                );
            }
        }
    }
}
