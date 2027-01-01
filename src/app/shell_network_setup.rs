//! Network setup lifetime and service handoff: LAN BC005DE520 /
//! BD005E1CA0 and WOL C20078F7F0 / C900791B10. MatchSession owns accepted
//! setup/participants/seed. This adapter owns outstanding shell requests and
//! the dialog's temporary input/prompt state. WOL-only behaviour lives in
//! `wol`; every shared helper branches on GameMode like the native ones.

mod actions;
pub use vera20k_app_match::app::shell_network_setup::agreement;
pub mod bans;
pub mod campaign_room;
mod cooperative;
pub use cooperative::resume as resume_cooperative;
pub mod maps;
#[cfg(all(test, tests_app_online))]
mod network_build;
mod ready_policy;
mod seat_credits;
pub(crate) use seat_credits::COMMAND as SEAT_CREDITS_COMMAND;
pub use ready_policy::{hand_ready_room, published_auto_ready};
pub(crate) use ready_policy::room_policy;
pub mod lan_join;
mod lan_steps;
pub use lan_steps::{
    AgreedRequest, LanAgreementMismatchNotice, LanGoStep, LanOptionsPublished, LanRecheckError,
    SetupRequestStep, lan_go_step, lan_setup_request, mod_order_mismatch_message,
    publish_lan_options, recheck_lan, send_agreed_request,
};
mod service;
pub use service::{
    GoFailure, HOST_LEFT_LABEL, HostOptions, NetworkSetupEvent, SetupServiceOutcome,
    accept_network_map_source, accept_network_random_map_preview, fail_go_handoff_with_message,
    fail_go_handoff_with_notice, invalidate_network_agreement, poll, prepare_lan_guest_handoff,
    refuse_local_acceptance, service_event, set_network_map_progress,
};
mod team_menus;
mod teams;
pub use teams::{lobby_refused_newest_option, lobby_refused_option};
pub mod view;
mod wol;
pub use actions::{
    SetupActionOutcome, apply_action, begin_external_lan_go, commit_map_selection, open_choose_map,
    prepare_commit_start,
};
pub use view::{SetupViewContext, view};
pub use wol::{
    RoomMemberEvent, WolStartUser, balance_teams, guest_users_listed, kicked_key, local_left,
    map_status, open_wol_joined_setup, player_choices, player_ready, resident_seed,
    room_member_event, send_first_choices, undo_start, user_joined, user_kicked, user_left, verify,
    verify_layout, verify_mismatch_parts, verify_pointer, verify_poll_scroll, verify_sync,
};

use crate::app::PlatformState;
use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
use crate::app::frontend::online_owners::{MultiplayerSetupOwner, OnlineRoomPrefsOwner};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::skirmish_session::{MultiplayerShellRuntime, SetupProfile};
use crate::app::lan_service::LanService;
use crate::app::maps::Maps;
use crate::net::live_commands::LiveCommandSession;
use crate::app::match_runtime::session::{MatchSession, NetworkVacancy, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::scenario_catalog::ScenarioCatalog;
use crate::app::shell_lan::{ChatTargets, LanShellRuntime};
use crate::app::shell_route::ShellRoute;
use crate::app::shell_wol::WolVisit;
use crate::app::shell_wol::lobby::WolLobbyGlobals;
use crate::app::strings::Strings;
use crate::skirmish_launch::{SkirmishHumanSlot, SkirmishLaunchSession};
use crate::ui::multiplayer_setup::{MultiplayerSetupState, SetupDialog, SetupFlavor};
use crate::ui::shell::controller::DialogController;
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::ui::wol_chat::WolChatLine;
use crate::util::config::GameConfig;
use crate::util::time::Instant;

/// How long a VERA room keeps quiet about joins: see
/// `NetworkSetupProtocol::quiet_joins_until`.
const QUIET_JOINS: std::time::Duration = std::time::Duration::from_secs(3);

pub use crate::app::match_protocol::network_setup::{
    LanGoReceiveMode, NetworkSetupRequest, StartPhase,
};

pub struct NetworkSetupProtocol {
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
    /// VERA's online host: its final settings are published and the guests
    /// accept them while the start countdown runs, but the lobby's `start`
    /// waits until the countdown is over ([`Self::hold_start`]).
    start_held: bool,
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
    /// VERA's online room: live watching is always enabled (`Some(true)` ->
    /// `"live"`), `None` in Quick Match, LAN, guest rooms, or once a legacy
    /// lobby without `/v1/matches` refuses it.
    watching: Option<bool>,
    /// VERA's rooms: what the room policy keeps for the local player
    /// (`ready_policy`).
    ready: ready_policy::ReadyState,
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

#[derive(Debug)]
enum LanGoWait {
    HostSending {
        pending: Vec<usize>,
        reviewed: bool,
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
            // A reviewed launch can still be withdrawn while GO is waiting
            // for capacity. The drain begins only after transport admission.
            Self::HostSending { reviewed: true, .. } => LanGoReceiveMode::Normal,
            Self::HostReplies { .. } => LanGoReceiveMode::RepliesOnly,
            _ => LanGoReceiveMode::Defer,
        }
    }

    fn packets_queued(self, now: u32) -> anyhow::Result<Self> {
        use crate::app::match_runtime::session::WallBucketTimer;
        match self {
            Self::HostSending { pending, .. } => Ok(Self::HostDrain {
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
pub fn lan_go_receive_mode(protocol: Option<&NetworkSetupProtocol>) -> LanGoReceiveMode {
    protocol
        .and_then(|protocol| protocol.lan_go.as_ref())
        .map_or(LanGoReceiveMode::Normal, LanGoWait::receive_mode)
}

/// Call only after the complete GO broadcast or the guest's Type13 was admitted.
pub fn mark_lan_go_packets_queued(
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
pub fn observe_lan_go_transport(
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
            start_held: false,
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
            watching: None,
            ready: ready_policy::ReadyState::default(),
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

    /// A hosted online room whose start is checking its players' connections.
    #[cfg(any(test, feature = "test-support"))]
    pub fn verifying_for_test(quick_match: bool, names: Vec<String>) -> Self {
        let dialog = SetupDialog {
            host: true,
            flavor: SetupFlavor::Wol,
            modern: true,
        };
        Self {
            locked: true,
            start_phase: StartPhase::Submitted,
            wol_verify: Some(crate::ui::wol_verify::WolVerifyDialog::open(names)),
            requests: Vec::new(),
            ..Self::new(dialog, quick_match)
        }
    }

    /// No join is told for a moment: see `quiet_joins_until`.
    pub fn quiet_joins(&mut self) {
        self.quiet_joins_until = Some(Instant::now() + QUIET_JOINS);
    }

    pub fn set_start_phase(&mut self, phase: StartPhase) {
        self.start_phase = phase;
    }

    /// The host aborts its countdown: any unpolled StartGame request is pruned,
    /// start preparation ends, and the lobby's `start` is never sent.
    pub fn abort_start(&mut self) {
        self.start_held = false;
        self.set_start_phase(StartPhase::Idle);
        self.requests
            .retain(|request| !matches!(request, NetworkSetupRequest::StartGame { .. }));
        self.requests.push(NetworkSetupRequest::CancelStart);
    }

    /// Called by the live service after it drops `StartPreparation` for a
    /// `CancelStart` request. Resets any stale `Preparing` phase back to `Idle`
    /// without clobbering a newer countdown (`start_held == true` or
    /// `StartPhase::Submitted`) armed between `abort_start` and poll drain.
    pub fn on_cancel_start_processed(&mut self) {
        if !self.start_held && !matches!(self.start_phase, StartPhase::Submitted) {
            self.set_start_phase(StartPhase::Idle);
        }
    }

    /// Holds the lobby's `start` while the host's countdown runs, or lets it go.
    pub fn hold_start(&mut self, held: bool) {
        self.start_held = held;
    }

    /// Whether the lobby's `start` waits for the countdown.
    pub fn start_held(&self) -> bool {
        self.start_held
    }

    /// The room's Auto-ready: the host's switch, which its options carry to
    /// the guests ([`Self::set_auto_ready`]).
    pub fn auto_ready(&self) -> bool {
        self.ready.auto_ready
    }

    /// A guest takes its host's Auto-ready from each options revision
    /// (missing is on).
    pub fn set_auto_ready(&mut self, on: bool) {
        self.ready.auto_ready = on;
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

    fn reviewed_go_pending(&self) -> bool {
        matches!(self.lan_go, Some(LanGoWait::HostSending { reviewed: true, .. }))
    }

    fn cancel_reviewed_go(&mut self) {
        if self.reviewed_go_pending() {
            self.lan_go = None;
            self.locked = false;
            self.requests.retain(|request| !matches!(request, NetworkSetupRequest::Go { .. }));
        }
    }

    pub fn lan_go_send_pending(&self) -> bool {
        matches!(
            self.lan_go,
            Some(
                LanGoWait::HostSending { .. } | LanGoWait::GuestPreparing | LanGoWait::GuestSending
            )
        )
    }

    pub fn finish_campaign_rules(&mut self, map_verified: bool, watching: bool) {
        self.transfer_progress = None;
        self.accept_eligible = map_verified;
        if !watching { self.report_map_status(u8::from(map_verified)); }
    }

    pub fn report_map_status(&mut self, status: u8) {
        self.requests.retain(|request| !matches!(request, NetworkSetupRequest::MapStatus(_)));
        self.requests.push(NetworkSetupRequest::MapStatus(status));
    }

    pub fn take_service_requests(&mut self) -> Vec<NetworkSetupRequest> {
        std::mem::take(&mut self.requests)
    }

    /// The requests a lobby takes for a room whose start it still prepares:
    /// only the leave, which makes the others moot. Without one they wait.
    pub fn take_leave_request(&mut self) -> Vec<NetworkSetupRequest> {
        if !self.requests.contains(&NetworkSetupRequest::Leave) {
            return Vec::new();
        }
        self.requests.clear();
        vec![NetworkSetupRequest::Leave]
    }

    fn record_remote_user_left(&mut self, host: bool, operator: bool) {
        if host {
            self.requests.push(NetworkSetupRequest::PublishOptions);
        } else if operator {
            self.requests.push(NetworkSetupRequest::Leave);
        }
    }

    pub fn editable(&self) -> bool {
        !self.locked
    }

    /// Publish the current accepted choices followed by their display rows.
    pub fn republish_setup(&mut self) {
        self.requests.extend([
            NetworkSetupRequest::PublishOptions,
            NetworkSetupRequest::PublishRoster,
        ]);
    }

    /// The room's spectators watching mode as its options carry it
    /// (docs/en/lobby-protocol.md "Watching"): `live` when spectators are on,
    /// `off` when turned off, and omitted for Quick Match, LAN, guests, or a
    /// legacy lobby that does not support `/v1/matches` (`Some(false)`).
    pub fn published_watching(&self, lobby_watches: Option<bool>) -> Option<&'static str> {
        if lobby_watches == Some(false) {
            return None;
        }
        self.watching.map(|allow| if allow { "live" } else { "off" })
    }

    /// A lobby confirmed to lack the match list cannot share Watching.
    pub fn stop_legacy_watching(&mut self) -> bool {
        if self.watching.take().is_none() {
            return false;
        }
        self.requests.push(NetworkSetupRequest::PublishOptions);
        true
    }

    /// Presentation of the active service operation, never map ownership or
    /// transfer transport. Completion is a separate admitted service result.
    pub fn transfer_progress(&self) -> Option<(u32, u32)> {
        self.transfer_progress
    }

    /// The guest's preview when its map did not verify: the host's, with its
    /// arrival number.
    pub fn received_preview(&self) -> Option<(u32, &crate::map::preview::DecodedPreview)> {
        self.received_preview
            .as_ref()
            .map(|(count, preview)| (*count, preview))
    }

    /// The guest's `[0xAC1154]` comes from its own copy of the map
    /// (`0x005E74E0`).
    pub fn local_preview(&self) -> bool {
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

    pub fn received_preview_bounds(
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
    pub fn offers_map_retry(&self) -> bool {
        !self.quick_match && !self.external
    }
}

/// The admitted setup is a WOL Quick Match game channel's, with no dialog.
pub fn quick_match(protocol: Option<&NetworkSetupProtocol>) -> bool {
    protocol.is_some_and(|protocol| protocol.quick_match)
}

/// A network setup dialog is open (Quick Match setups have no dialog).
pub fn setup_dialog_open(protocol: Option<&NetworkSetupProtocol>) -> bool {
    protocol.is_some_and(|protocol| !protocol.quick_match)
}

/// Android: Start Game's verify dialog `0x130` is up.
#[cfg(target_os = "android")]
pub fn verify_up(protocol: Option<&NetworkSetupProtocol>) -> bool {
    wol::verify(protocol).is_some()
}

/// The admitted setup's start; Idle without a setup.
pub fn start_phase(protocol: Option<&NetworkSetupProtocol>) -> StartPhase {
    protocol.map_or(StartPhase::Idle, |protocol| protocol.start_phase)
}

/// VERA: a start that fails in this room leaves it open, so its players stay
/// signed in, read why in its chat and can start again; the original game
/// leaves the room and signs out. A Quick Match pairing ends with its start,
/// and a launcher's match has no room here.
pub fn start_keeps_room(protocol: Option<&NetworkSetupProtocol>) -> bool {
    protocol.is_some_and(|protocol| !protocol.quick_match && !protocol.external)
}

/// A launcher or watch supplied the admitted setup, with no dialog.
pub fn external(protocol: Option<&NetworkSetupProtocol>) -> bool {
    protocol.is_some_and(|protocol| protocol.external)
}

pub use crate::app::match_protocol::network_setup::accept_external_session;

/// Install an external launch's setup without a dialog
/// (`NetworkSetupProtocol::dialogless`): the launcher already agreed the
/// room. `room_map` is the map's name in an online room (`[Relay] Room`).
pub fn install_external_setup(
    game_config: Option<&GameConfig>,
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
    process_assets: &ProcessAssets,
    launch: SkirmishLaunchSession,
    context: crate::app::match_runtime::session::NetworkReturnContext,
    room_map: Option<&str>,
) -> anyhow::Result<()> {
    accept_external_launch(
        game_config,
        session,
        process_assets,
        launch,
        context,
        room_map,
    )?;
    *protocol = Some(dialogless_for_context(
        wol,
        shell_layout,
        session.host(),
        context,
    ));
    Ok(())
}

/// The session an external launch plays, with its map as this client's
/// source ([`install_external_setup`] without the dialog): a launcher's start
/// probe (`app::start_probe`) reads the launch the same way.
pub fn accept_external_launch(
    game_config: Option<&GameConfig>,
    session: &mut MatchSession,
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
    accept_external_session(session, launch, context)?;
    session.accept_external_network_map_source(loaded.source, effective)?;
    Ok(())
}

fn dialogless_for_context(
    wol: Option<&WolVisit>,
    shell_layout: &ShellLayout,
    host: bool,
    context: crate::app::match_runtime::session::NetworkReturnContext,
) -> NetworkSetupProtocol {
    let flavor = match context {
        crate::app::match_runtime::session::NetworkReturnContext::Wol => SetupFlavor::Wol,
        crate::app::match_runtime::session::NetworkReturnContext::LanLobby => SetupFlavor::Lan,
    };
    NetworkSetupProtocol::dialogless(setup_dialog(wol, shell_layout, host, flavor))
}

/// A watcher's setup (docs/en/lobby-protocol.md "Watching"): the options every
/// player's game accepted, as a guest accepts them, standing in the seat of
/// the player `options.launch.local_player_index` names. It has no dialog,
/// changes none of this player's own preferences, and its map arrives as a
/// guest's does ([`accept_network_map_source`]).
pub fn install_watch_setup(
    wol: Option<&WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    shell_layout: &ShellLayout,
    session: &mut MatchSession,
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
    session.enter_network(crate::app::match_runtime::session::NetworkReturnContext::Wol);
    session.accept_network_setup(launch.clone(), false, observer_row, true)?;
    session.set_network_room(room);
    let capacity = map_metadata.player_capacity;
    session.accept_network_host_setup(launch, vacancies, capacity, observer_row, false)?;
    session.accept_network_map_metadata(map_metadata, None, true)?;
    *protocol = Some(dialogless_for_context(
        wol,
        shell_layout,
        false,
        crate::app::match_runtime::session::NetworkReturnContext::Wol,
    ));
    Ok(())
}

/// A white (0xFFFFFFFF) CSF line in the setup chat log: Start refusals and
/// WOL chat notices.
fn chat_notice(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    strings: &Strings,
    key: &str,
    args: &[crate::assets::csf_file::CsfArg],
) {
    let text = crate::assets::csf_file::format_csf(&strings.label(key, key), args);
    room_notice(
        renderer,
        route,
        multiplayer_setup,
        wol,
        dialogs,
        shell_layout,
        session,
        session_mode,
        &text,
    );
}

pub fn room_notice(
    renderer: &RendererState,
    route: ShellRoute,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    wol: &mut Option<WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    text: &str,
) {
    let mut targets = ChatTargets {
        route,
        lan: None,
        multiplayer_setup,
        wol,
    };
    crate::app::shell_lan::append_room_chat(
        renderer,
        &mut targets,
        dialogs,
        shell_layout,
        session,
        session_mode,
        crate::ui::lan_shell::LanChatLine {
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
}

/// The setup dialog the admitted session shows: GameMode4 is WOL C2/C9.
pub fn dialog(
    wol: Option<&WolVisit>,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
) -> SetupDialog {
    let flavor = if session_mode == SessionMode::Wol {
        SetupFlavor::Wol
    } else {
        SetupFlavor::Lan
    };
    setup_dialog(wol, shell_layout, session.host(), flavor)
}

/// The setup dialog this process presents. Only native diagnostics keep the
/// WOL Page buttons; VERA's guest Accept stands in the host's Start place (`SetupDialog::modern`).
pub fn setup_dialog(
    wol: Option<&WolVisit>,
    shell_layout: &ShellLayout,
    host: bool,
    flavor: SetupFlavor,
) -> SetupDialog {
    let modern = match flavor {
        SetupFlavor::Wol => wol.is_some_and(|visit| visit.modern_ui()),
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

/// BC/C2 creation: restore the service's own setup profile. LAN BC then
/// consumes Main -> CRT seed initialization at005DEC3B..5C; C2 draws no
/// RNG (no 65C7E0/7CB49D/7CB4AA callee in 0078F7F0). Assignment still
/// uses the retained Scenario cursor; gameplay reseeds both streams later
/// at0052E619.
///
/// Returns `Ok(())` when the setup opened, or `Err(dialog)` when the caller
/// must leave any newly created WOL game channel and reopen the service lobby.
/// VERA: map archives are optional, so a catalog can have no eligible map; the
/// caller owns leaving the channel before reopening the lobby.
pub fn open_host_setup(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &OnlineRoomPrefsOwner,
    lan: &mut Option<LanShellRuntime>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: Option<&WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    session_mode: SessionMode,
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
    random: &mut crate::app::process_random::ProcessRandom,
    observe: bool,
) -> Result<(), SetupDialog> {
    let dialog = SetupDialog {
        host: true,
        ..dialog(wol, shell_layout, session, session_mode)
    };
    // VERA's compact online flow opens a mode that offers AI opponents.
    // Native diagnostic visits retain their saved mode selection.
    let prefer_computer_mode =
        dialog.wol() && !observe && wol.is_some_and(|visit| visit.modern_ui());
    let result = multiplayer_shell_runtime.new_network_setup(
        profile(dialog),
        prefer_computer_mode,
        maps.catalog(),
        maps.modes(),
        skirmish_shell_state.launch_options_base().clone(),
        skirmish_shell_state.trackbar_bounds(),
        observe,
        if dialog.wol() {
            crate::app::shell_wol::lobby::room(wol)
        } else {
            Default::default()
        },
    );
    let (mut launch, vacancies) = match result {
        Ok(value) => value,
        Err(error) => {
            log::error!("Could not restore network setup: {error:#}");
            return Err(dialog);
        }
    };
    // VERA: the room shares its host's rules, the Terrain Deformation and
    // Superweapon Limit of the host's skirmish Game Options and the
    // Building Production Queue of the Options page, which the host can
    // change in the room's Game Options. Each room starts on VERA20K
    // pathfinding. Quick Match skips all personal overrides.
    if !(dialog.wol() && crate::app::shell_wol::lobby::quick_match_runner(wol)) {
        let mut host_rules =
            crate::skirmish_launch::HostRules::from_own(process_assets.personal_rules());
        // Offline Skirmish automation never carries silently into hosted rooms;
        // a host opts in explicitly through the room's Game Options.
        host_rules.automation_allowed = false;
        launch.options.host_rules = host_rules;
    }
    if let Err(error) = install_setup(
        platform,
        config,
        shell_art,
        chrome,
        skirmish_shell_state,
        multiplayer_shell_runtime,
        room_prefs,
        lan,
        multiplayer_setup,
        protocol,
        wol,
        dialogs,
        maps,
        session,
        process_assets,
        launch,
        dialog,
        vacancies,
        Some(if observe { 0 } else { 7 }),
    ) {
        log::error!("Could not admit local network setup: {error:#}");
        return Err(dialog);
    }
    // The WOL C2's own +20/+18 calls (0x791293, 0x7912A3) belong to a
    // later chain; LAN BC runs them here.
    if !dialog.wol()
        && let Err(error) = cooperative::host_opened(
            config.game_config(),
            skirmish_shell_state,
            skirmish_aux,
            multiplayer_shell_runtime,
            protocol.as_ref(),
            maps,
            session,
            process_assets,
        )
    {
        log::error!("Could not open the Cooperative campaign: {error:#}");
    }
    let agreed_seed = if dialog.wol() {
        wol::resident_seed(random.startup_seed(), sim_runtime)
    } else {
        let main = crate::app::process_random::process_main_draws(random.main());
        initialize_host_seed(&main, random.crt_mut())
    };
    session
        .set_network_start_seed(agreed_seed)
        .expect("BC owns an editable admitted setup");
    session
        .set_network_player_ready(0, true)
        .expect("BC owns the local host node");
    Ok(())
}

/// A guest's setup before the host's full options arrive: retained
/// options supply the initial controls, with the first mode, no map and
/// the local node alone in rows that are all Open. LAN BD opens when
/// Packet7 closes BB; the packet7 peer's identity belongs to the service
/// envelope until the type3 roster admission, and Accept stays disabled
/// until a map-availability response. WOL C9 adds its own steps
/// ([`open_wol_joined_setup`]).
///
/// Returns `Ok(())` when opened, `Err(Some(dialog))` when admission failed
/// and the caller must reopen the service lobby, or `Err(None)` when no
/// game modes exist.
pub fn open_joined_setup(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &OnlineRoomPrefsOwner,
    lan: &mut Option<LanShellRuntime>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    wol: Option<&WolVisit>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &mut MatchSession,
    process_assets: &ProcessAssets,
    local: SkirmishHumanSlot,
    observer_row: Option<u8>,
    flavor: SetupFlavor,
) -> Result<(), Option<SetupDialog>> {
    let Some(mode) = maps.modes().first().cloned() else {
        return Err(None);
    };
    let launch = SkirmishLaunchSession::from_rows(
        crate::skirmish_launch::SkirmishLaunchMode::from_game_mode(&mode),
        None,
        vec![local],
        0,
        Vec::new(),
        skirmish_shell_state.launch_options_base().clone(),
    );
    let dialog = setup_dialog(wol, shell_layout, false, flavor);
    if let Err(error) = install_setup(
        platform,
        config,
        shell_art,
        chrome,
        skirmish_shell_state,
        multiplayer_shell_runtime,
        room_prefs,
        lan,
        multiplayer_setup,
        protocol,
        wol,
        dialogs,
        maps,
        session,
        process_assets,
        launch,
        dialog,
        [NetworkVacancy::Open; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
        observer_row,
    ) {
        log::error!("Could not admit the {flavor:?} join: {error:#}");
        return Err(Some(dialog));
    }
    Ok(())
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
    chrome: &mut ShellChromeOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    room_prefs: &OnlineRoomPrefsOwner,
    lan: &mut Option<LanShellRuntime>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol_slot: &mut Option<NetworkSetupProtocol>,
    wol: Option<&WolVisit>,
    dialogs: &mut DialogController,
    maps: &Maps,
    session: &mut MatchSession,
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
        multiplayer_shell_runtime.update_local_preferences(launch.local_player(), launch.mode.id);
    }
    session.accept_network_setup(launch, host, observer_row, dialog.modern)?;
    let quick_match = dialog.wol() && crate::app::shell_wol::quick_match::mode_active(wol);
    if dialog.wol() {
        let room = crate::app::shell_wol::lobby::room(wol);
        session.set_network_room(room);
        // C2's lockout in a tournament or clan room, after the profile
        // restore (0x79132A..0x7913D1): Short Game and Bases on; the AI
        // count is already 0 on WOL.
        if host && room.tournament_or_clan() && !quick_match {
            let mut options = session
                .network_setup()
                .expect("admitted setup")
                .options
                .clone();
            options.short_game = true;
            options.bases = true;
            session.set_network_options(options)?;
        }
    }
    if host {
        for (row, vacancy) in vacancies.iter().copied().enumerate().take(8) {
            if session.network_vacancy(row as u8).is_some() {
                session.set_network_vacancy(row as u8, vacancy)?;
            }
        }
    }
    if host {
        let launch = session.network_setup().expect("admitted host");
        if let Some(map) = maps.catalog().shell_maps().iter().find(|map| {
            launch
                .selected_map_file
                .as_deref()
                .is_some_and(|file| file.eq_ignore_ascii_case(&map.file_name))
        }) {
            let removed = session.select_network_map(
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
            if vacancy == NetworkVacancy::Closed && session.network_vacancy(row as u8).is_some() {
                session.set_network_vacancy(row as u8, vacancy)?;
            }
        }
        // A VERA room holds the people its host chose at Create Game and always
        // opens its spectator row, except for Quick Match's matchbot game.
        if dialog.modern && !quick_match {
            let limits = room_prefs.room_limits();
            session.set_network_people_limit(limits.players)?;
            session.set_network_spectators(true)?;
        }
        if let Some(file) = session
            .network_setup()
            .and_then(|launch| launch.selected_map_file.clone())
        {
            let metadata =
                local_map_metadata(config.game_config(), maps.catalog(), process_assets, &file)?;
            session.accept_network_map_metadata(metadata, None, true)?;
        }
    }
    *lan = None;
    let mut setup_ui = MultiplayerSetupState::default();
    // VERA's rooms list their players first, from the first page.
    if !dialog.modern
        && let Some(row) = session
            .network_setup()
            .and_then(|launch| launch.local_player().raw_slot_index)
    {
        setup_ui.show_row(usize::from(row), dialog.rows_per_page());
    }
    multiplayer_setup.set(Some(setup_ui));
    let mut protocol = NetworkSetupProtocol::new(dialog, quick_match);
    if dialog.modern
        && !quick_match
        && (!dialog.wol() || crate::app::shell_wol::lobby_campaign_rooms(wol))
    {
        protocol.campaign_catalog = campaign_room::discover(config.game_config(), process_assets);
    }
    // VERA's online room always publishes live watching; Quick Match leaves
    // watching omitted so the lobby makes it live-watchable (passworded rooms
    // require the room password to watch).
    if dialog.host && dialog.wol() && !quick_match {
        protocol.watching = Some(true);
    }
    // A host's room starts with its host's last Auto-ready.
    if dialog.host && dialog.modern && !quick_match {
        protocol.ready.auto_ready = room_prefs.auto_ready().unwrap_or(true);
    }
    *protocol_slot = Some(protocol);
    if !quick_match && session.host() {
        note_scenario(multiplayer_shell_runtime, maps, session);
    }
    if quick_match {
        // 0x117 stays up and takes the lines; no dialog opens.
        platform.window.request_redraw();
        return Ok(());
    }
    show_dialog(
        &platform.window,
        shell_art,
        chrome,
        skirmish_shell_state,
        dialogs,
        dialog,
    );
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
pub(super) fn note_scenario(
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
) {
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
    multiplayer_shell_runtime.set_scenario_index(index);
}

pub fn show_statics(
    renderer: &RendererState,
    wol: Option<&WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: Option<&NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    skirmish_shell_state: &SkirmishShellState,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &MatchSession,
    session_mode: SessionMode,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) {
    let Some(view) = ({
        let ctx = SetupViewContext {
            wol,
            wol_lobby_globals,
            protocol,
            multiplayer_setup: multiplayer_setup.as_ref(),
            multiplayer_shell_runtime,
            skirmish_shell_state,
            session,
            session_mode,
        };
        view(
            renderer,
            &ctx,
            dialogs,
            shell_layout,
            maps,
            rules,
            process_assets,
            strings,
        )
    }) else {
        return;
    };
    let heading = strings.label(view.page().title_key, view.page().title_key);
    if let Some(ui) = multiplayer_setup.as_mut() {
        ui.statics
            .show(&heading, &view.mode_label, &view.map_label, Instant::now());
        ui.shown = true;
    }
}

pub fn remember_setup(
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &MatchSession,
    session_mode: SessionMode,
) {
    let profile = profile(dialog(wol, shell_layout, session, session_mode));
    if session.host()
        && let Some(launch) = session.network_lobby_setup()
    {
        let vacancies = session.network_remembered_vacancies();
        let choices = std::array::from_fn(|row| session.network_row_choices(row as u8));
        multiplayer_shell_runtime.remember_network_setup(
            profile,
            &launch,
            vacancies,
            choices,
            maps.catalog(),
        );
    }
    persist_setup_preferences(
        wol,
        multiplayer_shell_runtime,
        shell_layout,
        session,
        session_mode,
    );
}

fn persist_setup_preferences(
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
) {
    if session.host() {
        let profile = profile(dialog(wol, shell_layout, session, session_mode));
        multiplayer_shell_runtime.persist_network_setup(profile);
    } else {
        multiplayer_shell_runtime.persist_local_preferences();
    }
}

/// The network setup's scenario description, preferring host metadata over the local catalog.
pub use crate::app::match_runtime::session::map_display_name;

pub fn local_map_metadata(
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

/// Finish the old network visit before loading an offline replay from its
/// result page. The lobby still receives the match result and relay departure.
pub fn leave_match_for_replay(
    shell_art: &mut ShellArt,
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    skirmish_shell_state: &mut SkirmishShellState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    lan_service: &mut Option<LanService>,
    live_network: Option<&mut LiveCommandSession>,
    session: &mut MatchSession,
    session_mode: SessionMode,
) -> bool {
    if session.network_return_context().is_none() {
        return false;
    }
    let dialog = leave_setup(
        shell_art,
        wol,
        multiplayer_shell_runtime,
        multiplayer_setup,
        protocol,
        skirmish_shell_state,
        shell_layout,
        maps,
        lan_service,
        session,
        session_mode,
    );
    if !dialog.wol() {
        let fallback_name = multiplayer_shell_runtime.local_participant().name;
        crate::app::lan_service::close(lan_service, live_network, session, &fallback_name);
    }
    dialog.wol()
}

/// VERA: the room goes on unshown while its player looks round the public
/// lobby (docs/en/lobby-protocol.md "Visiting the lobby"); [`show_room`] shows
/// it again and [`abandon_for_wol_runner`] ends it.
pub fn hide_room(
    chrome: &mut ShellChromeOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    wol: Option<&WolVisit>,
    dialogs: &DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
) {
    let dialog = dialog(wol, shell_layout, session, session_mode);
    crate::app::input::multiplayer_setup::park_chat(dialog, multiplayer_setup, dialogs);
    skirmish_shell_state.set_choose_map_modal(None);
    if let Some(ui) = multiplayer_setup.as_mut() {
        ui.show_game_options(None);
    }
    chrome.set_shell_route(crate::app::shell_route::ShellRoute::WolLobby);
}

/// The hidden room is back on screen as it is now.
pub fn show_room(
    window: &crate::app::state::PlatformWindow,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    wol: Option<&WolVisit>,
    wol_lobby_globals: &WolLobbyGlobals,
    protocol: Option<&NetworkSetupProtocol>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    session: &MatchSession,
    session_mode: SessionMode,
    shell_rules: &crate::app::shell_rules::ShellRules,
    sim_runtime_rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
) {
    let dialog = dialog(wol, shell_layout, session, session_mode);
    show_dialog(
        window,
        shell_art,
        chrome,
        skirmish_shell_state,
        dialogs,
        dialog,
    );
    // Read on the page just shown.
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(chrome.shell_route(), chrome.screen()),
        shell_rules,
        sim_runtime_rules,
    );
    crate::app::input::multiplayer_setup::unpark_chat(
        renderer,
        shell_art,
        wol,
        wol_lobby_globals,
        protocol,
        multiplayer_setup,
        multiplayer_shell_runtime,
        skirmish_shell_state,
        dialogs,
        shell_layout,
        maps,
        session,
        session_mode,
        rules,
        process_assets,
        strings,
    );
}

/// The setup's dialog on screen, newly installed or shown again.
fn show_dialog(
    window: &crate::app::state::PlatformWindow,
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    skirmish_shell_state: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    dialog: SetupDialog,
) {
    let route = crate::app::shell_route::ShellRoute::NetworkSetup;
    crate::app::shell_movies_credits::show_shell_page(chrome, dialogs, route, dialog.page().dialog);
    skirmish_shell_state.set_choose_map_modal(None);
    shell_art.clear_map_preview();
    crate::app::frontend::shell_chrome::invalidate_main_menu_dialog_instance(chrome, dialogs);
    window.request_redraw();
}

/// Type8's synchronous native departure drain blocks further setup input.
/// The LAN service resumes the existing Kicked transition when it finishes.
pub fn lock_lan_departure(protocol: &mut Option<NetworkSetupProtocol>) {
    if let Some(protocol) = protocol.as_mut() {
        protocol.locked = true;
    }
}

/// The WOL runner closes every dialog (`LAB_00787F98`) while C2/C9 runs:
/// the setup is dropped through its owner without reopening a lobby.
pub fn abandon_for_wol_runner(
    shell_art: &mut ShellArt,
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    skirmish_shell_state: &mut SkirmishShellState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
) {
    leave_setup(
        shell_art,
        wol,
        multiplayer_shell_runtime,
        multiplayer_setup,
        protocol,
        skirmish_shell_state,
        shell_layout,
        maps,
        lan_service,
        session,
        session_mode,
    );
}

pub fn leave_setup(
    shell_art: &mut ShellArt,
    wol: Option<&WolVisit>,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: &mut Option<NetworkSetupProtocol>,
    skirmish_shell_state: &mut SkirmishShellState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    session_mode: SessionMode,
) -> SetupDialog {
    let dialog = dialog(wol, shell_layout, session, session_mode);
    let unlocked = protocol.as_ref().is_some_and(|p| !p.locked);
    if dialog.wol() && crate::app::shell_wol::quick_match::mode_active(wol) {
        // C2/C9's teardowns write the settings (0x6990A0, 0x5ED400); the
        // Quick Match path has neither and writes none.
    } else if unlocked && dialog.wol() && !dialog.host {
        // C9 (0x791B10) and the local-leave tail 0x785740 write no
        // settings: no 0x6990A0 or 0x5ED400 on Back, a kick or the host
        // leaving.
    } else if unlocked {
        remember_setup(
            wol,
            multiplayer_shell_runtime,
            shell_layout,
            maps,
            session,
            session_mode,
        );
    } else {
        // A completed/failed handoff already snapshotted raw choices before
        // assignment. Never replace Random markers with resolved launch data.
        persist_setup_preferences(
            wol,
            multiplayer_shell_runtime,
            shell_layout,
            session,
            session_mode,
        );
    }
    multiplayer_setup.set(None);
    *protocol = None;
    shell_art.clear_map_preview();
    skirmish_shell_state.set_choose_map_modal(None);
    if !dialog.wol() {
        crate::app::lan_service::leave_setup(lan_service.as_mut());
    }
    session.return_to_network_lobby();
    dialog
}

/// VERA asks first: a guest's online room offers its map before the
/// transfer downloads it (`shell_wol::live_service::maps`).
pub fn offer_missing_map(
    window: &crate::app::state::PlatformWindow,
    wol: Option<&WolVisit>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
    name: String,
    message: String,
    button_key: &'static str,
) {
    // The offer takes the pointer from a row's open list too.
    let dialog = dialog(wol, shell_layout, session, session_mode);
    crate::app::input::multiplayer_setup::drop_pointer(dialog, dialogs, true);
    if let Some(ui) = multiplayer_setup.as_mut() {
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
pub fn close_missing_map_offer(
    window: &crate::app::state::PlatformWindow,
    multiplayer_setup: &mut crate::app::frontend::online_owners::MultiplayerSetupOwner,
) {
    if let Some(ui) = multiplayer_setup.as_mut()
        && ui.map_offer.take().is_some()
    {
        window.request_redraw();
    }
}

/// Whether the player pressed Download; the offer then shows the download.
pub fn missing_map_download_agreed(
    multiplayer_setup: Option<&MultiplayerSetupState>,
) -> bool {
    multiplayer_setup
        .and_then(|ui| ui.map_offer.as_ref())
        .is_some_and(|offer| offer.downloading)
}

/// The shared CE owner admitted its OK/default key. Returns `Some(dialog)`
/// when the caller must leave the setup dialog back to its service lobby.
pub fn acknowledge_notice(
    window: &crate::app::state::PlatformWindow,
    wol: Option<&WolVisit>,
    multiplayer_setup: &mut MultiplayerSetupOwner,
    protocol: Option<&NetworkSetupProtocol>,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    session: &MatchSession,
    session_mode: SessionMode,
) -> Option<SetupDialog> {
    if let Some(ui) = multiplayer_setup.as_mut() {
        ui.notice = None;
    }
    let notice = crate::ui::multiplayer_setup::NOTICE_BOX;
    dialogs.close(notice);
    let leave = protocol
        .is_some_and(|protocol| protocol.return_after_notice)
        .then(|| dialog(wol, shell_layout, session, session_mode));
    window.request_redraw();
    leave
}

#[cfg(all(test, tests_app_online))]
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

    /// While the lobby still prepares a start this game gave up, the room's
    /// requests wait. A leave goes at once, and takes the others with it.
    #[test]
    fn only_a_leave_goes_before_a_given_up_start_has_ended() {
        let mut room = NetworkSetupProtocol::verifying_for_test(false, Vec::new());
        room.requests.push(NetworkSetupRequest::PublishOptions);
        assert!(room.take_leave_request().is_empty());
        room.requests.push(NetworkSetupRequest::Leave);
        assert_eq!(room.take_leave_request(), vec![NetworkSetupRequest::Leave]);
        assert!(room.take_service_requests().is_empty());

        room.requests.push(NetworkSetupRequest::PublishOptions);
        assert!(room.take_leave_request().is_empty());
        assert_eq!(
            room.take_service_requests(),
            vec![NetworkSetupRequest::PublishOptions]
        );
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

    /// A VERA room's options carry its host's spectators setting (`live` or
    /// `off`). A lobby from before watching drops it once: the room publishes
    /// again without it, and a later refusal moves on.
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
        room.watching = Some(false);
        assert_eq!(room.published_watching(None), Some("off"));
        room.watching = Some(true);
        assert_eq!(room.published_watching(None), Some("live"));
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
        room.watching = Some(true);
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
            let phase = LanGoWait::HostSending { pending: vec![1], reviewed: false }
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
    fn reviewed_go_accepts_withdrawals_until_transport_admits_the_packets() {
        let setup = || {
            let mut room = NetworkSetupProtocol::new(
                SetupDialog { host: true, flavor: SetupFlavor::Lan, modern: true }, false,
            );
            room.locked = true;
            room.requests.push(NetworkSetupRequest::Go { agreed_seed: 7, max_ahead_frames: 2 });
            room.lan_go = Some(LanGoWait::HostSending { pending: vec![1], reviewed: true });
            room
        };
        let mut room = setup();
        assert_eq!(lan_go_receive_mode(Some(&room)), LanGoReceiveMode::Normal);
        assert!(room.lan_go_send_pending());
        room.cancel_reviewed_go();
        assert!(!room.locked);
        assert!(!room.lan_go_send_pending());
        assert!(!room.take_service_requests().iter().any(|r| matches!(r, NetworkSetupRequest::Go { .. })));

        let mut protocol = Some(setup());
        mark_lan_go_packets_queued(&mut protocol, 100).unwrap();
        assert_eq!(lan_go_receive_mode(protocol.as_ref()), LanGoReceiveMode::Defer);
        protocol.as_mut().unwrap().cancel_reviewed_go();
        assert!(protocol.as_ref().unwrap().locked);
        assert!(!observe_lan_go_transport(&mut protocol, 101, 0, true));
        assert_eq!(lan_go_receive_mode(protocol.as_ref()), LanGoReceiveMode::RepliesOnly);
    }

    #[test]
    fn lan_go_admission_reply_and_timeout_phases_remain_separate() {
        let mut phase = LanGoWait::HostSending {
            pending: vec![1, 2],
            reviewed: false,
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

    #[test]
    fn external_and_watch_setup_derive_wol_flavor_from_admitted_context() {
        use crate::app::match_runtime::session::{
            MatchSession, NetworkMapMetadata, NetworkReturnContext, NetworkRoom, NetworkVacancy,
        };
        let profile: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/map_observation.command-bar.example.json",
        ))
        .unwrap();
        let mut launch: SkirmishLaunchSession =
            serde_json::from_value(profile["launch"].clone()).unwrap();
        launch.selected_map_file = Some("tn04t2.map".into());

        let layout = ShellLayout::default();
        let wol_guest = dialogless_for_context(None, &layout, false, NetworkReturnContext::Wol);
        assert!(wol_guest.external);
        assert!(wol_guest.quiet_joins_until.is_none());

        let lan_guest =
            dialogless_for_context(None, &layout, false, NetworkReturnContext::LanLobby);
        assert!(lan_guest.external);
        assert!(lan_guest.quiet_joins_until.is_some());

        // Fresh process starts in Campaign mode before watch admission enters WOL.
        let mut session = MatchSession::default();
        assert!(session.network_return_context().is_none());
        let mut protocol = None;
        let options = HostOptions {
            launch,
            map_metadata: NetworkMapMetadata {
                display_name: "Test".into(),
                player_capacity: 2,
                official: true,
                byte_length: 128,
                digest: "11".repeat(16),
                source_sha256: "22".repeat(32),
                effective_digest: "33".repeat(32),
            },
            vacancies: [NetworkVacancy::Open; crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT],
            observer_row: None,
            cooperative_difficulty: 0,
            seed: None,
        };
        install_watch_setup(
            None,
            &mut protocol,
            &layout,
            &mut session,
            options,
            NetworkRoom::default(),
        )
        .unwrap();
        let installed = protocol.expect("watch setup installs dialogless protocol");
        assert!(installed.external);
        assert!(installed.quiet_joins_until.is_none());
        assert_eq!(
            session.network_return_context(),
            Some(NetworkReturnContext::Wol)
        );
    }

    #[test]
    fn abort_start_prunes_queued_start_game_and_allows_subsequent_start() {
        let dialog = SetupDialog {
            flavor: SetupFlavor::Wol,
            modern: true,
            host: true,
        };
        let mut protocol = NetworkSetupProtocol::new(dialog, false);
        protocol.set_auto_ready(false);
        let _ = protocol.take_service_requests();

        // Host clicks Start (submitting StartGame) and immediately cancels before
        // poll drains requests.
        protocol.hold_start(true);
        assert!(protocol.submit_start(vec!["Host".into(), "Guest".into()]));
        assert!(protocol.start_phase.in_progress());
        protocol.abort_start();

        assert_eq!(protocol.start_phase, StartPhase::Idle);
        assert!(!protocol.start_held());
        let drained = protocol.take_service_requests();
        assert!(
            !drained
                .iter()
                .any(|req| matches!(req, NetworkSetupRequest::StartGame { .. })),
            "abort_start must prune queued StartGame before poll drains requests: {drained:?}"
        );
        assert_eq!(drained, vec![NetworkSetupRequest::CancelStart]);

        // Even if StartGame had already published auto-ready on an earlier poll,
        // resetting phase to Idle lets take_ready_reask re-publish auto_ready: false
        // and lets a subsequent Start click succeed.
        protocol.set_start_phase(StartPhase::Preparing);
        protocol.start_sent_as_auto_ready();
        assert!(!protocol.take_ready_reask());
        protocol.hold_start(false);
        protocol.set_start_phase(StartPhase::Idle);
        assert!(protocol.take_ready_reask());
        assert!(
            protocol.submit_start(vec!["Host".into(), "Guest".into()]),
            "subsequent Start must succeed after cancel returns phase to Idle"
        );

        // Rapid Cancel -> Start before poll drains requests produces
        // `[CancelStart, StartGame]` with `start_held == true` and
        // `StartPhase::Submitted`. Processing `CancelStart` must NOT clear
        // `start_held` or reset the newly armed StartGame's phase.
        protocol.abort_start();
        protocol.hold_start(true);
        assert!(protocol.submit_start(vec!["Host".into(), "Guest".into()]));
        let rapid = protocol.take_service_requests();
        assert_eq!(rapid.len(), 2);
        assert!(matches!(rapid[0], NetworkSetupRequest::CancelStart));
        assert!(matches!(rapid[1], NetworkSetupRequest::StartGame { .. }));
        protocol.on_cancel_start_processed();
        assert!(
            protocol.start_held(),
            "CancelStart must preserve start_held for a newer StartGame queued behind it"
        );
        assert_eq!(
            protocol.start_phase,
            StartPhase::Submitted,
            "CancelStart must preserve Submitted phase for a newer StartGame queued behind it"
        );

        // Stale Preparing phase with no newer start armed is still reset to Idle.
        protocol.hold_start(false);
        protocol.set_start_phase(StartPhase::Preparing);
        protocol.on_cancel_start_processed();
        assert_eq!(protocol.start_phase, StartPhase::Idle);
    }
}
