//! The in-match side of a LAN/WOL connection: a peer's departure
//! (`Execute_DoList`'s remote EXIT branch `0x0064C91B`) and
//! `Network__DestroyConnection 0x005DA750`, which the loading timeout and
//! the departure share.
//!
//! It also owns the in-match stall state machine: `Wait_For_Players 0x00648710`
//! (the `0x00648067` call) and its connection dialog 0xEA model (`0x0064AE50`).
//! The live command session decides when a wait begins and which peer is
//! behind; this module owns the wait state, timers, kick votes, list-line
//! wrapping and connection removal. A network match without a live session
//! (a replay) never waits.

use std::collections::{BTreeMap, VecDeque};

use crate::app::match_runtime::frame_pacer::LocalFramePacer;
use crate::app::match_runtime::session::{MatchSession, WallBucketTimer};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::strings::Strings;
use crate::net::live_commands::{
    LiveCommandSession, LiveWaitInfo, LiveWaitKind, NetworkRecoveryStatus,
};
use crate::render::bit_font::BitFont;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;
use crate::ui::lan_shell::LanChatLine;
use crate::ui::shell::connection::{ConnectionPage, ConnectionRow};
use crate::ui::shell::geom::RectPx;

/// The network FPS whose 1000/FPS ms interval Main_Tick arms
/// (`MainTick55D4FB`): the relay's rate in sequenced online play, else the
/// simulation's. Presentation, telemetry and the frame pacer read this one
/// value.
///
/// Residual: in WOL with MaxAhead above 30, MainTick55D5A4..55D7C2 adds 10 ms
/// for each quarter of MaxAhead the furthest-behind peer lags
/// (UpdatePeerFrameLag652187), up to 30 ms. VERA's multi-human online
/// matches use the relay clock. A locally paced solo match has no peer to
/// measure, and LAN never adds this delay.
pub fn frame_budget(
    live_network: Option<&LiveCommandSession>,
    sim_runtime: &SimHost,
) -> Option<u16> {
    if let Some(fps) = live_network.and_then(|live| live.relay_frames_per_second()) {
        return Some(fps);
    }
    let runtime = sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    if let Some(timing) = sim.session().network_command_timing() {
        return Some(timing.frames_per_second());
    }
    // A CnCNet client's recording has no network. Its fastest speed still was
    // the online frame rate, not an unlimited one.
    if runtime.resources.rules.recording().is_some() {
        let speed = sim.session().game_options().game_speed;
        return Some(crate::sim::game_options::frame_rate_for_game_speed(speed));
    }
    // VERA: an offline loadout phase runs at the rate its countdowns are
    // counted in, so they last real seconds at any game speed.
    sim.dropship_phase_active()
        .then(|| u16::try_from(sim.dropship_frames_per_second()).unwrap_or(u16::MAX))
}

/// One game frame's length in milliseconds, as the pacer admits frames;
/// `None` with no match or at unlimited speed.
pub fn game_frame_ms(
    frame_pacer: &LocalFramePacer,
    live_network: Option<&LiveCommandSession>,
    sim_runtime: &SimHost,
) -> Option<f32> {
    let speed = crate::sim::game_options::clamp_game_speed(
        sim_runtime
            .runtime()?
            .simulation
            .session()
            .game_options()
            .game_speed,
    );
    frame_pacer.budget_ms(speed, frame_budget(live_network, sim_runtime))
}

/// DestroyConnection's error argument (`EDX`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionError {
    /// 0: the peer left (global Departure or executed EXIT).
    /// `TXT_LEFT_GAME`, nothing queued by DestroyConnection itself.
    Left,
    /// 1: the connection was lost. `TXT_CONNECTION_LOST`; Flag_To_Die at
    /// frame 0, REMOVEPLAYER otherwise. Installed VERA timing also needs
    /// synchronized source retirement when a live frame-zero vote removes it.
    Lost,
}

impl ConnectionError {
    pub fn code(self) -> i32 {
        match self {
            Self::Left => 0,
            Self::Lost => 1,
        }
    }

    fn csf_key(self) -> &'static str {
        match self {
            Self::Left => "TXT_LEFT_GAME",
            Self::Lost => "TXT_CONNECTION_LOST",
        }
    }
}

/// The line DestroyConnection posts for a destroyed connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionDestroyed {
    pub owner: InternedId,
    pub key: &'static str,
    /// VERA shared control: the player who left a House others share,
    /// named in place of the House.
    pub player: Option<String>,
}

/// `Network__DestroyConnection 0x005DA750` for participant `source_index`.
/// Returns early, with no line, when the House is not human (`0x005DA78F`);
/// a participant already disconnected has no connection record, so its
/// caller never reaches here twice. The line itself is posted by
/// `network_match_driver::post_connection_line` once the simulation is installed.
pub fn destroy_connection(
    session: &mut MatchSession,
    sim: &mut Simulation,
    source_index: usize,
    error: ConnectionError,
    live: Option<&mut LiveCommandSession>,
) -> Option<ConnectionDestroyed> {
    let owner = sim
        .interner()
        .get(&session.network_source_owner(source_index)?)?;
    if !sim
        .houses()
        .get(&owner)
        .is_some_and(|house| house.is_human())
    {
        return None;
    }
    let live = match live {
        Some(live) => Some((
            live,
            i8::try_from(source_house(session, sim, source_index)?).ok()?,
        )),
        None => None,
    };
    // VERA startup agreement: native649148 tallies a mutable node count,
    // and5DA86A..875 flags frame-zero loss locally. An installed match cannot
    // change its certified set/world before release. Abort that startup and
    // retain the same shared state; before-install loading stays native.
    let startup_pending = live
        .as_ref()
        .is_some_and(|(live, _)| live.startup_pending());
    // In relay-ordered play the committed departure already carried the shared
    // EVENT_REMOVEPLAYER; only this client's connection and line remain.
    let sequenced = live
        .as_ref()
        .is_some_and(|(live, _)| live.uses_sequenced_lockstep());
    if !session.disconnect_network_participant(source_index) {
        return None;
    }
    log::warn!(
        "Network connection destroyed: source={source_index}, house={:?}, reason={}, native_frame={}, startup_pending={startup_pending}",
        sim.houses().index_of(owner),
        error.code(),
        sim.session().binary_frame(),
    );
    if let Some((live, house)) = live {
        log_live_progress(session, sim, live, "destroy_connection");
        //5DA85D removes the private connection after the Human guard, before
        //the reason-specific effects. Progress shares that connection's life.
        live.remove_peer(house);
    }
    // VERA shared control: a House a connected teammate still controls stays.
    let teammate = session.network_teammate_connected(source_index);
    if error == ConnectionError::Lost && !startup_pending && !sequenced {
        let frame = sim.session().binary_frame();
        if frame == 0 && sim.session().network_command_timing().is_none() && !teammate {
            sim.flag_house_to_die(owner);
        }
        // VERA UDP/relay adaptation: native5DA86A..5DA87A only flags at zero.
        // A vote can remove a source after live timing was installed but
        // before the initial frame commits. Reuse the existing shared event
        // so its timing row retires through DoList, never a local peer list.
        if frame != 0 || sim.session().network_command_timing().is_some() {
            // EVENT_REMOVEPLAYER from PlayerPtr with the House's index
            // (0x005DA898..0x005DA8F0); it kills the House on every peer.
            // VERA shared control: the lost participant's sender, which is
            // that index unless players share Houses.
            let local = sim.control_projection().local_command_house();
            let sender = source_house(session, sim, source_index);
            if let (Some(local), Some(sender)) = (local, sender)
                && let Some(record) = sim.encode_remove_player_record(local, sender)
            {
                let envelope = crate::sim::command::CommandEnvelope::synchronized(
                    record,
                    sim.session().tick(),
                );
                let _ = sim.issue_local_command(envelope);
            }
        }
    }
    // 0x005DA8F7..0x005DA90F: a WOL tournament game kills the House of a
    // player who left (error 0). An executed EXIT ran this in the sim's EXIT
    // block. RESIDUAL: mode 4's ladder-stats call (0x005DA921..) is backend.
    if !startup_pending
        && error == ConnectionError::Left
        && !teammate
        && sim.session().wol_tournament_game()
        && !sim
            .houses()
            .get(&owner)
            .is_some_and(|house| house.left_game())
    {
        sim.flag_house_to_die(owner);
    }
    Some(ConnectionDestroyed {
        owner,
        key: error.csf_key(),
        player: shared_house_player_name(session, source_index),
    })
}

/// ProcessGlobalPackets48D81A identifies a type10 Departure by the active
/// private connection's exact endpoint (540FA0/541000/53EE70), not its name.
pub fn receive_departure(
    session: &mut MatchSession,
    sim: &mut Simulation,
    live: &mut LiveCommandSession,
    endpoint: std::net::SocketAddr,
) -> Option<ConnectionDestroyed> {
    // In sequenced play only the relay's committed departure can mutate
    // gameplay membership. Global shell traffic has no simulation authority.
    if live.uses_sequenced_lockstep() {
        return None;
    }
    let house = live.connections().peer_id(endpoint)?;
    let source = house_source(session, sim, house)?;
    destroy_connection(session, sim, source, ConnectionError::Left, Some(live))
}

/// Formatted connection/catch-up status notice for `NoticeSlot::Network`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryNotice {
    pub text: String,
    pub cadence: crate::ui::messages::NoticeCadence,
}

fn format_match_clock(total_seconds: u32) -> String {
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

fn format_catch_up_notice(label: &str, frame: u32, remaining_frames: u32, fps: u16) -> String {
    let fps = u32::from(fps.max(1));
    let target_frame = frame.saturating_add(remaining_frames);
    let pct = if target_frame == 0 {
        0
    } else {
        (u64::from(frame) * 100 / u64::from(target_frame)).min(99)
    };
    let current = format_match_clock(frame / fps);
    let target = format_match_clock(target_frame / fps);
    format!("{label} - {pct}% ({current} / {target})")
}

/// VERA: the label of what this game's connection to the game server is
/// going through, if anything: reconnecting, or catching up with the
/// relay's frames, which a returning game or live watcher does as it joins.
/// `messages::show_status_notices` shows it as a message row.
pub fn recovery_notice(
    live_network: Option<&LiveCommandSession>,
    sim_runtime: &SimHost,
    now_ms: u32,
    relay_pass_lapsed: bool,
) -> Option<RecoveryNotice> {
    let live = live_network?;
    let frame = sim_runtime
        .runtime()?
        .simulation
        .session()
        .binary_frame();
    Some(match live.recovery_status(now_ms, frame)? {
        // The relay drops a lapsed pass, which only the lobby can renew: then
        // waiting cannot help. The ticket's expiry is lobby time, so the pass's
        // life is timed from its receipt, as its renewal is.
        NetworkRecoveryStatus::Reconnecting if relay_pass_lapsed => RecoveryNotice {
            text: crate::i18n::tr("VERA:ReconnectPassLapsed"),
            cadence: crate::ui::messages::NoticeCadence::Settled,
        },
        NetworkRecoveryStatus::Reconnecting => RecoveryNotice {
            text: crate::i18n::tr("VERA:Reconnecting"),
            cadence: crate::ui::messages::NoticeCadence::Settled,
        },
        NetworkRecoveryStatus::CatchingUp { frames } => {
            let restoring = live.restoring_match();
            let key = if restoring {
                "VERA:Rejoining"
            } else {
                "VERA:CatchingUp"
            };
            let fps = frame_budget(Some(live), sim_runtime).unwrap_or(15).max(1);
            let immediate =
                restoring || (live.watching() && frames > u32::from(fps).saturating_mul(3));
            RecoveryNotice {
                text: format_catch_up_notice(&crate::i18n::tr(key), frame, frames, fps),
                cadence: crate::ui::messages::NoticeCadence::LiveProgress { immediate },
            }
        }
    })
}

/// The name of the player whose House is `house`, when it has one.
pub fn house_player_name(
    session: &MatchSession,
    sim_runtime: &SimHost,
    house: i8,
) -> Option<String> {
    let runtime = sim_runtime.runtime()?;
    house_source(session, &runtime.simulation, i32::from(house))
        .map(|source| participant_name(session, source))
        .filter(|name| !name.is_empty())
}

/// The dialog delay and timeout ProcessNetwork passes this wait from its
/// GameMode's 837340 row (`LiveCommandMode::wait_timing`).
pub fn live_wait_periods(info: LiveWaitInfo) -> (u32, u32) {
    let row = info.mode.wait_timing();
    let dialog = match info.kind {
        LiveWaitKind::Initial => row.initial_dialog,
        LiveWaitKind::Ordinary => {
            (info.response_time_at_entry.wrapping_mul(3) as i32).max(row.dialog_floor)
        }
    };
    (dialog as u32, row.timeout as u32)
}

/// One `Wait_For_Players` call.
#[derive(Debug, Clone)]
struct ConnectionWait {
    /// `local_6c0`: the entry bucket; `[0x00AFA418]` is the time since.
    entry: u32,
    kind: LiveWaitKind,
    periods: (u32, u32),
    /// `local_6f4`: opens 0xEA the first time it expires.
    dialog_timer: WallBucketTimer,
    /// `local_700`: kicks the lowest record when it expires.
    timeout_timer: WallBucketTimer,
    /// `[0x00B04898]`: the last countdown second written.
    seconds: u32,
    /// `[0x00A8BB40]`/`[0x00A8BB60]`: voters by target participant.
    votes: BTreeMap<usize, Vec<usize>>,
    /// The result cell `[0x00B04468] == 2` (Quit Game).
    leave: bool,
    /// The open dialog (`bVar2`).
    page: Option<ConnectionPage>,
    /// Derived paint snapshot only. Peer timing and frame authority stay in
    /// CommandExchange; this cache refreshes with the dialog's repaint.
    bars: BTreeMap<usize, (u32, u32)>,
}

impl ConnectionWait {
    fn new(info: LiveWaitInfo) -> Self {
        let periods = live_wait_periods(info);
        Self {
            entry: info.entered_at,
            kind: info.kind,
            periods,
            dialog_timer: WallBucketTimer::start(info.entered_at, periods.0),
            timeout_timer: WallBucketTimer::start(info.entered_at, periods.1),
            seconds: 0,
            votes: BTreeMap::new(),
            leave: false,
            page: None,
            bars: BTreeMap::new(),
        }
    }

    fn restart_timers(&mut self, now: u32) {
        self.dialog_timer = WallBucketTimer::start(now, self.periods.0);
        self.timeout_timer = WallBucketTimer::start(now, self.periods.1);
    }
}

/// The match's connection-wait owner: received kick proposals and the
/// current wait.
#[derive(Debug, Clone, Default)]
pub struct NetworkMatchWait {
    /// `[0x00A8BB28]`: one is handled per dialog pass; opening clears them.
    received_votes: VecDeque<(usize, usize)>,
    wait: Option<ConnectionWait>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitTimeout {
    InitialFailure,
    DropPeer,
}

impl NetworkMatchWait {
    /// Kick proposal `0x1C` from `voter` against `target`, both participant
    /// indices. One dialog pass consumes one queued vote, so a repeated
    /// proposal is queued once: a peer resending its vote cannot push
    /// others' back.
    pub fn queue_vote(&mut self, voter: usize, target: usize) {
        if !self.received_votes.contains(&(voter, target)) {
            self.received_votes.push_back((voter, target));
        }
    }

    pub fn clear_wait(&mut self) {
        self.wait = None;
    }

    pub fn observe_live_wait(&mut self, info: LiveWaitInfo) {
        if self
            .wait
            .as_ref()
            .is_none_or(|wait| wait.kind != info.kind || wait.entry != info.entered_at)
        {
            self.wait = Some(ConnectionWait::new(info));
        }
    }

    /// Returns `(elapsed_buckets, opening)` once the dialog delay has expired.
    pub fn dialog_due(&self, now: u32) -> Option<(u32, bool)> {
        let wait = self.wait.as_ref()?;
        (wait.dialog_timer.remaining(now) == 0)
            .then_some((now.wrapping_sub(wait.entry), wait.page.is_none()))
    }

    pub fn wants_leave(&self) -> bool {
        self.wait.as_ref().is_some_and(|wait| wait.leave)
    }

    /// Updates the countdown text when the remaining second changes; returns
    /// whether the painted peer bars should refresh this pass.
    pub fn update_countdown(
        &mut self,
        now: u32,
        elapsed: u32,
        opening: bool,
        strings: &Strings,
    ) -> bool {
        let Some(wait) = self.wait.as_mut() else {
            return false;
        };
        let seconds = wait.timeout_timer.remaining(now) / 60;
        let changed = opening || seconds != wait.seconds;
        let repaint = opening || (changed && seconds % 2 == 0);
        if changed {
            wait.seconds = seconds;
            let text = crate::assets::csf_file::format_csf(
                &strings.text("TXT_TIME_ALLOWED"),
                &[crate::assets::csf_file::CsfArg::Int(i64::from(seconds))],
            );
            if let Some(page) = wait.page.as_mut() {
                if repaint {
                    page.painted_elapsed = u64::from(elapsed);
                }
                page.countdown = Some(text);
            }
        }
        repaint
    }

    pub fn pop_received_vote(&mut self) -> Option<(usize, usize)> {
        self.received_votes.pop_front()
    }

    pub fn tally_kicks(&self, session: &MatchSession) -> Vec<(usize, ConnectionError)> {
        let Some(wait) = self.wait.as_ref() else {
            return Vec::new();
        };
        tally_kicks(nodes(session), &wait.votes)
    }

    pub fn timeout_action(&self, now: u32) -> Option<WaitTimeout> {
        let wait = self.wait.as_ref()?;
        (wait.timeout_timer.remaining(now) == 0).then_some(match wait.kind {
            LiveWaitKind::Initial => WaitTimeout::InitialFailure,
            LiveWaitKind::Ordinary => WaitTimeout::DropPeer,
        })
    }

    pub fn interrupt_initial_wait(&mut self, sim: &mut Simulation) -> bool {
        self.wait = None;
        sim.interrupt_network_wait(crate::sim::world::NetworkInterruption::ConnectionFailed)
    }

    pub fn log_ordinary_wait_expired(
        &self,
        now: u32,
        native_frame: Option<u32>,
        source: Option<usize>,
        house: Option<i32>,
    ) {
        let Some(wait) = self.wait.as_ref() else {
            return;
        };
        log::warn!(
            "Network ordinary wait expired: now_bucket={now}, entered_bucket={}, deadline_bucket={:?}, period_buckets={}, remaining_buckets={}, native_frame={native_frame:?}, source={source:?}, house={house:?}, reason={}",
            wait.entry,
            wait.timeout_timer.deadline_bucket(),
            wait.periods.1,
            wait.timeout_timer.remaining(now),
            ConnectionError::Lost.code(),
        );
    }

    pub fn restart_timers(&mut self, now: u32) {
        if let Some(wait) = self.wait.as_mut() {
            wait.restart_timers(now);
        }
    }

    /// A wait is running: no simulation frame may commit.
    pub fn waiting(&self) -> bool {
        self.wait.is_some()
    }

    /// 0xEA is open: the tactical view takes no input and is not drawn.
    pub fn dialog_open(&self) -> bool {
        self.page().is_some()
    }

    pub fn page(&self) -> Option<&ConnectionPage> {
        self.wait.as_ref().and_then(|wait| wait.page.as_ref())
    }

    pub fn page_mut(&mut self) -> Option<&mut ConnectionPage> {
        self.wait.as_mut().and_then(|wait| wait.page.as_mut())
    }

    /// The lag and age 64A7B0 draws for `source_index` at the last repaint.
    pub fn bar_timing(&self, source_index: usize) -> (u32, u32) {
        self.wait
            .as_ref()
            .and_then(|wait| wait.bars.get(&source_index))
            .copied()
            .unwrap_or((0, 0))
    }
}

/// What one runtime pass of the wait decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitPass {
    /// No wait, or it ended this pass: frames run.
    Running,
    /// Frames wait for a peer.
    Waiting,
    /// Quit Game: result 8, GameActive cleared without an EXIT event
    /// (`0x0064806C..0x006482A6`).
    Leave,
}

pub fn local_source(session: &MatchSession) -> Option<usize> {
    if session.local_connection_watches() {
        return None;
    }
    session
        .network_setup()
        .map(|launch| launch.local_player_index)
}

/// The connection nodes `[0x00A8DA78]` (count `[0x00A8DA84]`): the local
/// player first, then the connected peers in participant order. A relay
/// viewer has no local lockstep node.
pub fn nodes(session: &MatchSession) -> Vec<usize> {
    let Some(local) = local_source(session) else {
        return Vec::new();
    };
    std::iter::once(local)
        .chain(
            session
                .network_connected_source_indices()
                .iter()
                .copied()
                .filter(|index| *index != local),
        )
        .collect()
}

/// VERA shared control: participant `source_index`'s own name when it
/// shares its House, which names a House's only player.
pub fn shared_house_player_name(
    session: &MatchSession,
    source_index: usize,
) -> Option<String> {
    let owner = session.network_source_owner(source_index)?;
    (session.network_owner_sources(&owner).len() > 1)
        .then(|| participant_name(session, source_index))
}

pub fn participant_name(session: &MatchSession, source_index: usize) -> String {
    session
        .network_setup()
        .and_then(|launch| launch.humans.get(source_index))
        .map(|human| human.name.clone())
        .unwrap_or_default()
}

/// The colour participant `source_index`'s chat and taunt packets carry, as
/// shell item data; -2 without one.
pub fn participant_color(session: &MatchSession, source_index: usize) -> i32 {
    session
        .network_setup()
        .and_then(|launch| launch.humans.get(source_index))
        .map_or(-2, |human| human.slot.color_shell_value())
}

/// The name and colour a received in-match chat packet `0x0C` shows. Native
/// `0x0048D8DD` shows the packet's own. VERA shows the admitted participant
/// at the sending endpoint under its roster name and colour, so an online
/// name longer than the packet's 19 bytes arrives whole. Any other sender
/// keeps the packet's. A relay match authenticates every source, so there no
/// player speaks as another; on LAN or a direct spawn a sender at an unbound
/// endpoint still can.
pub fn chat_sender(
    session: &MatchSession,
    endpoint: std::net::SocketAddr,
    packet_name: String,
    packet_color: i32,
) -> (String, i32) {
    session
        .network_endpoint_source(endpoint)
        .map_or((packet_name, packet_color), |source| {
            (
                participant_name(session, source),
                participant_color(session, source),
            )
        })
}

/// Participant `source`'s network "house" id: its constructed House's
/// index. VERA shared control: while players share Houses, each sends as its
/// own source instead.
pub fn source_house(session: &MatchSession, sim: &Simulation, source: usize) -> Option<i32> {
    if session.campaign_room().is_some() {
        let sender = session.network_source_sender(source)?;
        sim.session().network_source_house(sender)?;
        return Some(i32::from(sender));
    }
    let owner = sim.interner().get(&session.network_source_owner(source)?)?;
    let index = sim.houses().index_of(owner)?;
    if !sim.session().shares_houses() {
        return i32::try_from(index).ok();
    }
    let sender = session.network_source_sender(source)?;
    (sim.session().network_source_house(sender) == Some(index)).then_some(i32::from(sender))
}

/// The participant whose network "house" id is `house`.
pub fn house_source(session: &MatchSession, sim: &Simulation, house: i32) -> Option<usize> {
    if !sim.session().shares_houses() {
        let owner = sim.houses().order().get(usize::try_from(house).ok()?)?;
        return session
            .network_owner_sources(sim.interner().resolve(*owner))
            .first()
            .copied();
    }
    let sender = i8::try_from(house).ok()?;
    sim.session().network_source_house(sender)?;
    session.network_sender_source(sender)
}

/// Numeric projections only: never format transports, endpoints, errors or
/// packet bodies. The peer vector is bounded by the admitted match roster.
/// UDP counters cover the retained aggregate since the last live poll, not
/// lifetime traffic; the existing report consumer/reset semantics are unchanged.
pub fn log_live_progress(
    session: &MatchSession,
    sim: &Simulation,
    live: &LiveCommandSession,
    point: &'static str,
) {
    if !log::log_enabled!(log::Level::Info) {
        return;
    }
    let peers: Vec<_> = live
        .peers()
        .iter()
        .map(|peer| {
            let house = peer.house_id();
            (
                house_source(session, sim, i32::from(house)),
                house,
                peer.frame(),
                peer.advertised_commands(),
                peer.received_commands(),
                live.queued_send_count(house),
                live.peer_response_time(house),
            )
        })
        .collect();
    let report = live.service_report();
    let udp_counts = report.map(|report| {
        (
            report.received_datagrams,
            report.sent_datagrams,
            report.malformed_datagrams,
            report.rejected_connections,
            report.rejected_global,
            report.discarded_global_sends,
            report.send_would_block,
            report.failed_peer,
        )
    });
    let io_failure = report.and_then(|report| report.first_io_error.as_ref());
    log::info!(
        "Network progress: point={point}, local_source={:?}, native_frame={}, phase={:?}, wait={:?}, sent_commands={}, retained_send={:?}, frame_wait={:?}, local_commands={}, synchronized_commands={}, mirror_allowance={}, udp_poll_received_sent_malformed_private_rejected_global_rejected_discarded_sends_would_block_failed_peer={udp_counts:?}, udp_poll_io_failure={}, udp_poll_os_error={:?}, peers_source_house_frame_advertised_received_send_queued_rtt_buckets={peers:?}",
        local_source(session),
        sim.session().binary_frame(),
        live.phase(),
        live.wait_info(),
        live.sent_commands(),
        live.retained_send(),
        live.frame_wait(),
        sim.pending_local_command_count(),
        sim.synchronized_network_command_count(),
        sim.network_mirror_allowance(),
        io_failure.is_some(),
        io_failure.and_then(|failure| failure.error.raw_os_error()),
    );
}

/// Global NET_KICK proposal 64AAE0: a fixed 455-byte packet, independent of
/// EventClass FRAMEINFO (which happens to share opcode 0x1C).
pub fn encode_kick_proposal(
    session: &MatchSession,
    sim: &Simulation,
    target_source: usize,
) -> Option<[u8; 455]> {
    let local = local_source(session)?;
    let voter = source_house(session, sim, local)?;
    let target = source_house(session, sim, target_source)?;
    let name = crate::util::native_string::narrow_utf16_c_string(
        participant_name(session, local).encode_utf16(),
    );
    let mut packet = [0; 455];
    packet[..4].copy_from_slice(&0x1c_u32.to_le_bytes());
    // 64ABE7..64ABF6: 7350C0 followed by strncpy(...,20). Unread padding
    // is initialized here; only the two House fields feed 64AD10.
    let length = name.len().min(20);
    packet[4..4 + length].copy_from_slice(&name[..length]);
    packet[0x2f..0x33].copy_from_slice(&target.to_le_bytes());
    packet[0x33..0x37].copy_from_slice(&voter.to_le_bytes());
    Some(packet)
}

/// 48D58A/64AC90 queue a global proposal; 649120 later reads target+2F and
/// voter+33. The shared global demux owns product/source filtering and queues
/// the returned (voter, target) participants with
/// [`NetworkMatchWait::queue_vote`]; this function never drains global traffic.
pub fn decode_kick_proposal(
    session: &MatchSession,
    sim: &Simulation,
    sender: std::net::SocketAddr,
    packet: &[u8],
) -> Option<(usize, usize)> {
    if packet.len() != 455 || packet[..4] != 0x1c_u32.to_le_bytes() {
        return None;
    }
    let target = i32::from_le_bytes(packet[0x2f..0x33].try_into().ok()?);
    let voter = house_source(
        session,
        sim,
        i32::from_le_bytes(packet[0x33..0x37].try_into().ok()?),
    )?;
    // VERA transport security: 649120 trusts the voter field, so one peer
    // could vote as every other node and reach the nodeCount - 1 kick
    // tally alone. Only the sender's own authenticated endpoint votes.
    if session.network_endpoint_source(sender) != Some(voter) {
        return None;
    }
    Some((voter, house_source(session, sim, target)?))
}

pub fn capture_live_bars(
    session: &MatchSession,
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
    network_wait: &mut NetworkMatchWait,
    elapsed: u32,
    now_millis: u32,
) {
    let (Some(live), Some(runtime)) = (live_network, sim_runtime.runtime()) else {
        return;
    };
    let bars = live
        .peers()
        .iter()
        .filter_map(|peer| {
            let source = house_source(session, &runtime.simulation, i32::from(peer.house_id()))?;
            Some((source, peer.bar_timing(elapsed, now_millis)))
        })
        .collect();
    if let Some(wait) = &mut network_wait.wait {
        wait.bars = bars;
    }
}

/// The list's wrap width and visible rows at the given list rectangle.
fn list_metrics(rect: RectPx, page: Option<&ConnectionPage>) -> (i32, usize) {
    let (count, top) = page.map_or((0, 0), |page| (page.lines.len(), page.top));
    let geometry = vera20k_gui::shell::list::ShellListGeometry::new(
        rect,
        count,
        top,
        vera20k_gui::shell::list::ListMetrics::RETAIL,
    );
    (rect.w, geometry.visible_rows)
}

/// `0x005E2820` into list 0x651 with colour −1.
fn append_line(
    bit_font: &BitFont,
    list_rect: RectPx,
    network_wait: &mut NetworkMatchWait,
    text: &str,
) {
    let (width, visible) = list_metrics(list_rect, network_wait.page());
    if let Some(page) = network_wait.page_mut() {
        crate::ui::lan_shell::append_list_message(
            &mut page.lines,
            &mut page.top,
            LanChatLine {
                text: text.encode_utf16().collect(),
                color: u32::MAX,
            },
            width,
            visible,
            |units| bit_font.text_width(&String::from_utf16_lossy(units)) as i32,
        );
    }
}

/// The line tail of 0x0064AAE0 and 0x0064AD10.
fn append_line_and_show_last(
    bit_font: &BitFont,
    list_rect: RectPx,
    network_wait: &mut NetworkMatchWait,
    text: &str,
) {
    append_line(bit_font, list_rect, network_wait, text);
    let (_, visible) = list_metrics(list_rect, network_wait.page());
    if let Some(page) = network_wait.page_mut() {
        page.trim_and_show_last(visible);
    }
}

/// The record with the lowest last frame (`0x00648E3C`, `0x0064B410`), from
/// the live progress rows (`LiveCommandSession::lowest_frame_peer`).
pub fn lowest_record(
    session: &MatchSession,
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
) -> Option<usize> {
    let house = live_network?.lowest_frame_peer()?.house_id();
    house_source(session, &sim_runtime.runtime()?.simulation, i32::from(house))
}

/// The first dialog pass (`0x00648C40..0x006490D4`): create 0xEA with the
/// node names, clear the vote tables and the received proposals, and fill
/// list 0x651. `0x005E2820` adds nothing for the empty strings between.
/// VERA relay adaptation: a WOL match never opens 0xEA (a relay-sequenced
/// session has no Wait_For_Players phase and a solo one has no peer), so the
/// pass's WOL lines (TXT_RECONNECT_HELP3/3B/3C, HELP2B) are not ported.
#[allow(clippy::too_many_arguments)]
pub fn open_dialog(
    bit_font: &BitFont,
    list_rect: RectPx,
    session: &MatchSession,
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
    network_wait: &mut NetworkMatchWait,
    strings: &Strings,
    elapsed: u64,
) {
    let rows = nodes(session)
        .into_iter()
        .map(|source_index| ConnectionRow {
            source_index,
            name: participant_name(session, source_index),
        })
        .collect();
    let reconnecting = lowest_record(session, sim_runtime, live_network)
        .map(|source| participant_name(session, source))
        .unwrap_or_default();
    network_wait.received_votes.clear();
    if let Some(wait) = network_wait.wait.as_mut() {
        wait.votes.clear();
        wait.page = Some(ConnectionPage {
            rows,
            painted_elapsed: elapsed,
            ..Default::default()
        });
    }
    if network_wait
        .wait
        .as_ref()
        .is_some_and(|wait| wait.kind == LiveWaitKind::Initial)
    {
        append_line(
            bit_font,
            list_rect,
            network_wait,
            &strings.text("TXT_WAITING_FOR_CONNECTIONS"),
        );
        return;
    }
    let lines = [
        crate::assets::csf_file::format_csf(
            &strings.text("TXT_RECONNECTING_TO"),
            &[crate::assets::csf_file::CsfArg::Str(&reconnecting)],
        ),
        format!(
            "{} {}",
            strings.text("TXT_RECONNECT_HELP2"),
            strings.text("TXT_RECONNECT_HELP4")
        ),
        strings.text("TXT_RECONNECT_HELP5"),
        strings.text("TXT_RECONNECT_HELP1"),
    ];
    for line in lines {
        append_line(bit_font, list_rect, network_wait, &line);
    }
}

/// `0x0064AD10(voter, target)`: count one vote per voter and list it.
pub fn add_vote(
    bit_font: &BitFont,
    list_rect: RectPx,
    session: &MatchSession,
    network_wait: &mut NetworkMatchWait,
    strings: &Strings,
    voter: usize,
    target: usize,
) {
    let Some(wait) = network_wait.wait.as_mut() else {
        return;
    };
    let voters = wait.votes.entry(target).or_default();
    if voters.contains(&voter) {
        return;
    }
    voters.push(voter);
    let line = crate::assets::csf_file::format_csf(
        &strings.text("TXT_RECONNECT_KICK_RECEIVED"),
        &[
            crate::assets::csf_file::CsfArg::Str(&participant_name(session, voter)),
            crate::assets::csf_file::CsfArg::Str(&participant_name(session, target)),
        ],
    );
    append_line_and_show_last(bit_font, list_rect, network_wait, &line);
}

/// The kicks of one tally pass over the live node list. Each kick removes
/// its node from the list while the index walks on, so the node that moves
/// into its place waits for the next pass, as native does.
fn tally_kicks(
    mut nodes: Vec<usize>,
    votes: &BTreeMap<usize, Vec<usize>>,
) -> Vec<(usize, ConnectionError)> {
    let mut kicks = Vec::new();
    let mut index = 0;
    while index < nodes.len() {
        let source = nodes[index];
        if votes.get(&source).map_or(0, Vec::len) + 1 >= nodes.len() {
            if index == 0 {
                // "Outvoted player is me".
                let mut other = 1;
                while other < nodes.len() {
                    kicks.push((nodes.remove(other), ConnectionError::Left));
                    other += 1;
                }
                return kicks;
            }
            kicks.push((nodes.remove(index), ConnectionError::Lost));
        }
        index += 1;
    }
    kicks
}

/// VERA relay adaptation: Abort's EXIT reaches the other players only once
/// the relay sequences it, none is submitted before the relay starts the
/// match, and silence never fails a relay match. While a confirmed EXIT waits
/// on an unreachable relay, the player leaves by Quit Game's route instead;
/// the returned transport's relay Leave departs this source in the others'
/// timeline. Dialog 0xEA stays off relay waits: its timeout and votes remove
/// peers locally (`0x0064B410`), which only the relay may do in a relay match.
/// A watcher sends nothing at all, so its Escape leaves this way at once.
pub fn exit_awaits_unreachable_relay(
    live: &LiveCommandSession,
    now_millis: u32,
    frame: u32,
) -> bool {
    // A rejoining process submits nothing until it has caught up.
    live.exit_requested()
        && (live.watching()
            || live.restoring_match()
            || live.recovery_status(now_millis, frame)
                == Some(NetworkRecoveryStatus::Reconnecting))
}

/// Quit Game 2 (`0x0064AE50` WM_COMMAND 2): the result cell becomes 2 and
/// the next dialog pass leaves.
pub fn request_leave(network_wait: &mut NetworkMatchWait) {
    if let Some(wait) = network_wait.wait.as_mut() {
        wait.leave = true;
    }
}

/// A row button (`0x0064AAE0`): the local row explains itself; another row
/// sends the proposal to every other node and counts the local vote. Its WOL
/// tournament refusal (`TXT_CANT_KICK`, `0x0064AB6A..0x0064AB98`) is not
/// ported: a WOL match never opens 0xEA (see `open_dialog`).
pub fn propose_kick(
    bit_font: &BitFont,
    list_rect: RectPx,
    session: &mut MatchSession,
    network_wait: &mut NetworkMatchWait,
    strings: &Strings,
    row: usize,
) {
    let Some(target) = network_wait.page().and_then(|page| page.row_source(row)) else {
        return;
    };
    let Some(local) = local_source(session) else {
        return;
    };
    if target == local {
        let line = strings.text("TXT_RECONNECT_KICK_SELF");
        append_line_and_show_last(bit_font, list_rect, network_wait, &line);
        return;
    }
    // The initial names stay fixed while nodes can disappear during a wait.
    // A disconnected row is inert; it can never nominate its former successor.
    if !session.network_connected_source_indices().contains(&target) {
        return;
    }
    session.request_kick_proposal(target);
    add_vote(bit_font, list_rect, session, network_wait, strings, local, target);
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::net::live_commands::LiveCommandMode;

    /// Speed 0 has no limit in a match of one's own.
    #[test]
    fn a_recorded_match_plays_at_the_online_rate() {
        use crate::rules::cncnet_client::CncnetClient;
        use crate::rules::recording_rules::RecordingRules;
        use crate::sim::runtime::{SimResources, SimRuntime};

        let mut host = SimHost::without_drivers_for_test();
        let mut rate = |speed, client: Option<CncnetClient>| {
            let ini = crate::rules::ini_parser::IniFile::from_str("");
            let mut rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let mut simulation = Simulation::new();
            simulation
                .session_mut_for_test()
                .game_options_mut_for_test()
                .game_speed = speed;
            host.install(Some(SimRuntime {
                simulation,
                resources: std::sync::Arc::new(SimResources::new(rules)),
            }));
            frame_budget(None, &host)
        };
        assert_eq!(rate(0, None), None);
        assert_eq!(rate(0, Some(CncnetClient::V9_5_4)), Some(60));
        assert_eq!(rate(2, Some(CncnetClient::V9_5_4)), Some(30));
    }

    /// The countdown is the timeout's remaining buckets /60: 33 when 0xEA
    /// opens on a LAN stall, 0 once the timeout fires.
    #[test]
    fn countdown_seconds_count_sixty_bucket_steps_of_the_timeout() {
        let (dialog_after, timeout) = live_wait_periods(LiveWaitInfo {
            mode: LiveCommandMode::Lan,
            kind: LiveWaitKind::Ordinary,
            entered_at: 0,
            response_time_at_entry: 0,
        });
        let entry = 1_000;
        let dialog = WallBucketTimer::start(entry, dialog_after);
        let timer = WallBucketTimer::start(entry, timeout);
        assert_ne!(dialog.remaining(entry + dialog_after - 1), 0);
        assert_eq!(dialog.remaining(entry + dialog_after), 0);
        assert_eq!(timer.remaining(entry + dialog_after) / 60, 33);
        assert_eq!(timer.remaining(entry + timeout - 1) / 60, 0);
        assert_ne!(timer.remaining(entry + timeout - 1), 0);
        assert_eq!(timer.remaining(entry + timeout), 0);
    }

    #[test]
    fn online_wait_uses_online_initial_and_ordinary_deadlines() {
        let info = LiveWaitInfo {
            mode: LiveCommandMode::Wol,
            kind: LiveWaitKind::Initial,
            entered_at: 100,
            response_time_at_entry: 0,
        };
        let mut wait = NetworkMatchWait::default();
        wait.observe_live_wait(info);
        assert_eq!(wait.wait.as_ref().unwrap().dialog_timer.remaining(1899), 1);
        assert_eq!(wait.timeout_action(7299), None);
        assert_eq!(wait.timeout_action(7300), Some(WaitTimeout::InitialFailure));
        let ordinary = LiveWaitInfo {
            kind: LiveWaitKind::Ordinary,
            ..info
        };
        assert_eq!(live_wait_periods(ordinary), (720, 7200));
        assert_eq!(
            live_wait_periods(LiveWaitInfo {
                response_time_at_entry: 241,
                ..ordinary
            }),
            (723, 7200)
        );
    }

    #[test]
    fn live_wait_uses_reached_entry_and_signed_wrapping_response_delay() {
        let info = LiveWaitInfo {
            mode: LiveCommandMode::Lan,
            kind: LiveWaitKind::Initial,
            entered_at: 100,
            response_time_at_entry: u32::MAX,
        };
        assert_eq!(live_wait_periods(info), (900, 2400));
        let mut wait = NetworkMatchWait::default();
        wait.observe_live_wait(info);
        // First UI service may be late; deadlines remain anchored to the
        // already reached live wait, not the first UI observation.
        assert_eq!(wait.wait.as_ref().unwrap().dialog_timer.remaining(999), 1);
        assert_eq!(wait.wait.as_ref().unwrap().dialog_timer.remaining(1000), 0);
        assert_eq!(wait.timeout_action(2499), None);
        assert_eq!(wait.timeout_action(2500), Some(WaitTimeout::InitialFailure));
        let ordinary = LiveWaitInfo {
            mode: LiveCommandMode::Lan,
            kind: LiveWaitKind::Ordinary,
            ..info
        };
        assert_eq!(live_wait_periods(ordinary), (420, 2400));
        assert_eq!(
            live_wait_periods(LiveWaitInfo {
                response_time_at_entry: 141,
                ..ordinary
            }),
            (423, 2400)
        );
        wait.observe_live_wait(ordinary);
        assert_eq!(wait.timeout_action(2500), Some(WaitTimeout::DropPeer));
    }

    #[test]
    fn ordinary_recovery_retains_entry_page_votes_and_original_arguments() {
        let info = LiveWaitInfo {
            mode: LiveCommandMode::Lan,
            kind: LiveWaitKind::Ordinary,
            entered_at: 100,
            response_time_at_entry: 141,
        };
        let mut owner = NetworkMatchWait::default();
        owner.observe_live_wait(info);
        let wait = owner.wait.as_mut().unwrap();
        wait.votes.insert(1, vec![0]);
        wait.page = Some(ConnectionPage::default());
        assert_eq!(wait.timeout_timer.deadline_bucket(), Some(2500));
        wait.restart_timers(2500);
        owner.observe_live_wait(LiveWaitInfo {
            response_time_at_entry: 500,
            ..info
        });
        let wait = owner.wait.as_ref().unwrap();
        assert_eq!(wait.entry, 100);
        assert_eq!(wait.periods, (423, 2400));
        assert_eq!(wait.timeout_timer.deadline_bucket(), Some(4900));
        assert!(wait.page.is_some());
        assert_eq!(wait.votes.get(&1), Some(&vec![0]));
        assert_eq!(wait.dialog_timer.remaining(2922), 1);
        assert_eq!(wait.dialog_timer.remaining(2923), 0);
        assert_eq!(owner.timeout_action(4899), None);
        assert_eq!(owner.timeout_action(4900), Some(WaitTimeout::DropPeer));
    }

    #[test]
    fn a_repeated_kick_proposal_is_queued_once() {
        let mut wait = NetworkMatchWait::default();
        for _ in 0..3 {
            wait.queue_vote(1, 0);
        }
        wait.queue_vote(2, 0);
        assert_eq!(wait.received_votes, [(1, 0), (2, 0)]);
    }

    fn votes(entries: &[(usize, &[usize])]) -> BTreeMap<usize, Vec<usize>> {
        entries
            .iter()
            .map(|(target, voters)| (*target, voters.to_vec()))
            .collect()
    }

    /// Two nodes: one local vote reaches nodeCount − 1.
    #[test]
    fn a_single_vote_kicks_the_only_peer_with_error_one() {
        assert_eq!(
            tally_kicks(vec![0, 1], &votes(&[(1, &[0])])),
            [(1, ConnectionError::Lost)]
        );
        assert!(tally_kicks(vec![0, 1, 2], &votes(&[(1, &[0])])).is_empty());
    }

    /// A kick shifts the live list under the walking index: the node that
    /// takes the kicked one's place is skipped until the next pass.
    #[test]
    fn a_kick_skips_the_node_that_moves_into_its_place() {
        let votes = votes(&[(1, &[0, 2, 3]), (2, &[0, 1, 3])]);
        assert_eq!(
            tally_kicks(vec![0, 1, 2, 3], &votes),
            [(1, ConnectionError::Lost)]
        );
        assert_eq!(
            tally_kicks(vec![0, 2, 3], &votes),
            [(2, ConnectionError::Lost)]
        );
    }

    /// The outvoted local node drops the others with error 0, with the same
    /// skip, and stops the pass.
    #[test]
    fn an_outvoted_local_node_drops_every_other_with_error_zero() {
        let votes = votes(&[(0, &[1, 2]), (2, &[0, 1])]);
        assert_eq!(
            tally_kicks(vec![0, 1, 2], &votes),
            [(1, ConnectionError::Left)]
        );
        assert_eq!(
            tally_kicks(vec![0, 2], &votes),
            [(2, ConnectionError::Left)]
        );
    }

    #[test]
    fn catch_up_notice_formats_percentage_and_match_clock() {
        assert_eq!(
            format_catch_up_notice("Catching up with the match", 0, 9_000, 30),
            "Catching up with the match - 0% (00:00 / 05:00)"
        );
        assert_eq!(
            format_catch_up_notice("Catching up with the match", 3_780, 5_220, 15),
            "Catching up with the match - 42% (04:12 / 10:00)"
        );
        // Never displays 100% while frames are still remaining.
        assert_eq!(
            format_catch_up_notice("Catching up with the match", 9_999, 1, 15),
            "Catching up with the match - 99% (11:06 / 11:06)"
        );
        // Matches past one hour include hours.
        assert_eq!(
            format_catch_up_notice("Rejoining", 54_900, 900, 15),
            "Rejoining - 98% (1:01:00 / 1:02:00)"
        );
    }
}
