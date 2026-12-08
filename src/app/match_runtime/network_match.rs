//! The in-match side of a LAN/WOL connection: a peer's departure
//! (`Execute_DoList`'s remote EXIT branch `0x0064C91B`) and
//! `Network__DestroyConnection 0x005DA750`, which the loading timeout and
//! the departure share.
//!
//! It also owns the in-match stall: `Wait_For_Players 0x00648710` (the
//! `0x00648067` call) and its connection dialog 0xEA (proc `0x0064AE50`).
//! The live command session decides when a wait begins and which peer is
//! behind; this module owns the dialog, its timers, the kick votes and the
//! connection removal. A network match without a live session (a replay)
//! never waits.

use crate::app::match_runtime::sim_host::SimWrite;
use std::collections::{BTreeMap, VecDeque};

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::session::{MatchSession, WallBucketTimer};
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::net::live_commands::{LiveWaitInfo, LiveWaitKind, MatchSpeedChange, SpeedRefusal};
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;
use crate::ui::lan_shell::LanChatLine;
use crate::ui::shell::connection::{ConnectionPage, ConnectionRow};
use crate::ui::shell::controller::DialogController;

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
pub(crate) fn frame_budget(
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<u16> {
    if let Some(fps) = match_state
        .live_network
        .as_ref()
        .and_then(|live| live.relay_frames_per_second())
    {
        return Some(fps);
    }
    let timing = match_state
        .sim_runtime
        .runtime()?
        .simulation
        .session()
        .network_command_timing()?;
    Some(timing.frames_per_second())
}

/// One game frame's length in milliseconds, as the pacer admits frames;
/// `None` with no match or at unlimited speed.
pub(crate) fn game_frame_ms(
    platform: &crate::app::PlatformState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<f32> {
    let speed = crate::sim::game_options::clamp_game_speed(
        match_state
            .sim_runtime
            .runtime()?
            .simulation
            .session()
            .game_options()
            .game_speed,
    );
    platform
        .frame_pacer
        .budget_ms(speed, frame_budget(match_state))
}

/// DestroyConnection's error argument (`EDX`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConnectionError {
    /// 0: the peer left (global Departure or executed EXIT).
    /// `TXT_LEFT_GAME`, nothing queued by DestroyConnection itself.
    Left,
    /// 1: the connection was lost. `TXT_CONNECTION_LOST`; Flag_To_Die at
    /// frame 0, REMOVEPLAYER otherwise. Installed VERA timing also needs
    /// synchronized source retirement when a live frame-zero vote removes it.
    Lost,
}

impl ConnectionError {
    fn code(self) -> i32 {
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
pub(crate) struct ConnectionDestroyed {
    pub(crate) owner: InternedId,
    pub(crate) key: &'static str,
    /// VERA shared control: the player who left a House others share,
    /// named in place of the House.
    pub(crate) player: Option<String>,
}

/// `Network__DestroyConnection 0x005DA750` for participant `source_index`.
/// Returns early, with no line, when the House is not human (`0x005DA78F`);
/// a participant already disconnected has no connection record, so its
/// caller never reaches here twice. The line itself is posted by
/// [`post_connection_line`] once the simulation is installed.
pub(crate) fn destroy_connection(
    session: &mut MatchSession,
    sim: &mut Simulation,
    source_index: usize,
    error: ConnectionError,
    live: Option<&mut crate::net::live_commands::LiveCommandSession>,
) -> Option<ConnectionDestroyed> {
    let owner = sim
        .interner()
        .get(&session.network_source_owner(source_index)?)?;
    // VERA house control (`sim::house_control`): a participant whose sender
    // no longer commands its launch House (handed to the computer or nobody,
    // or moved to another House) still holds its connection and its timing
    // row, and its launch House is no longer its to lose.
    let handed_away = source_house(session, sim, source_index)
        .and_then(|sender| i8::try_from(sender).ok())
        .is_some_and(|sender| {
            sim.session().sender_muted(sender)
                || sim.session().network_source_house(sender) != sim.houses().index_of(owner)
        });
    if !handed_away
        && !sim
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
        if frame == 0
            && sim.session().network_command_timing().is_none()
            && !teammate
            && !handed_away
        {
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
            if let (Some(local), Some(sender)) = (local, sender) {
                let local = sim.interner().resolve(local).to_string();
                crate::app::input::commands::schedule_command_in_sim(
                    sim,
                    &local,
                    crate::sim::command::Command::RemovePlayer { source: sender },
                );
            }
        }
    }
    // 0x005DA8F7..0x005DA90F: a WOL tournament game kills the House of a
    // player who left (error 0). An executed EXIT ran this in the sim's EXIT
    // block. RESIDUAL: mode 4's ladder-stats call (0x005DA921..) is backend.
    if !startup_pending
        && error == ConnectionError::Left
        && !teammate
        && !handed_away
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
pub(crate) fn receive_departure(
    session: &mut MatchSession,
    sim: &mut Simulation,
    live: &mut crate::net::live_commands::LiveCommandSession,
    endpoint: std::net::SocketAddrV4,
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

/// DestroyConnection's line (`0x005DA7A9..0x005DA83E`): the template with the
/// House's UI name, in its HouseType's `Color=` scheme (`[[House+0x34]+0xC0]`).
pub(crate) fn post_connection_line(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    destroyed: ConnectionDestroyed,
) {
    let color = crate::app::input::messages::HouseLineColor::Country;
    match destroyed.player {
        Some(player) => crate::app::input::messages::post_player_house_line(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            destroyed.key,
            destroyed.owner,
            &player,
            color,
        ),
        None => crate::app::input::messages::post_house_line(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            destroyed.key,
            destroyed.owner,
            color,
        ),
    }
}

/// The executed EXIT events of remote senders this frame: each runs
/// DestroyConnection(house, 0) (`0x0064C9B1`). Remote sources the relay ended
/// for silence run DestroyConnection(house, 1) after their EVENT_REMOVEPLAYER.
pub(crate) fn drain_departures(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    // A tick on the simulation thread stops a network frame at Queue_AI,
    // before the dispatch that executes departures, so it has none; taking
    // the world here would only wait for it.
    if match_state.sim_runtime.is_lent() {
        return;
    }
    if match_state.sim_runtime.runtime().is_none() {
        return;
    }
    let departed = match_state.sim_runtime.take_departed_senders();
    for sender in departed {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let Some(source) =
            house_source(&match_state.session, &runtime.simulation, i32::from(sender))
        else {
            continue;
        };
        kick(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            source,
            ConnectionError::Left,
        );
    }
    let lost = match_state
        .live_network
        .as_mut()
        .map(|live| live.take_lost_houses())
        .unwrap_or_default();
    for house in lost {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let Some(source) =
            house_source(&match_state.session, &runtime.simulation, i32::from(house))
        else {
            continue;
        };
        kick(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            source,
            ConnectionError::Lost,
        );
    }
}

/// The relay's rate changes in frames dispatched so far, one line each.
/// The relay slows a match whose player's PC cannot keep up; native lockstep
/// slows to its slowest player without a line. A game speed this player set
/// that the relay refused gets a line saying why. A speed someone set is the
/// GAMESPEED event's own line (`HudMessage::PlayerChangedSpeed`).
pub(crate) fn post_speed_changes(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let changes = match_state
        .live_network
        .as_mut()
        .map(|live| live.take_speed_changes())
        .unwrap_or_default();
    for change in changes {
        let text = match change {
            MatchSpeedChange::SlowedBy(house) => {
                match_state.network_quality.record_slowdown(house);
                match house_player_name(match_state, house) {
                    Some(name) => {
                        crate::i18n::tr_fill("VERA:PlayerSlowingGame", &[("name", &name)])
                    }
                    None => crate::i18n::tr("VERA:SomeoneSlowingGame"),
                }
            }
            MatchSpeedChange::Normal => crate::i18n::tr("VERA:GameSpeedNormal"),
            MatchSpeedChange::Refused(refused) => crate::i18n::tr(match refused {
                SpeedRefusal::Cooldown => "VERA:GameSpeedWait",
                SpeedRefusal::Paused => "VERA:GameSpeedPaused",
                SpeedRefusal::Unavailable => "VERA:GameSpeedUnavailable",
            }),
        };
        crate::app::input::messages::post_relay_notice(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            &text,
        );
    }
}

/// VERA: other players' shared pauses and resumes in frames dispatched so
/// far, one line each naming who asked. A line without a name would say no
/// more than the pause's own notice (`messages::show_status_notices`), so
/// there is none.
pub(crate) fn post_pause_changes(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let changes = match_state
        .live_network
        .as_mut()
        .map(|live| live.take_pause_changes())
        .unwrap_or_default();
    for change in changes {
        let Some(name) = house_player_name(match_state, change.house) else {
            continue;
        };
        let key = if change.paused {
            "VERA:PlayerPausedGame"
        } else {
            "VERA:PlayerResumedGame"
        };
        let text = crate::i18n::tr_fill(key, &[("name", &name)]);
        crate::app::input::messages::post_relay_notice(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            &text,
        );
    }
}

/// VERA: other players the relay stopped hearing for 10 seconds, or hears
/// again, then players it names as unable to keep up, this game's own among
/// them, or caught up again (relay README "Behind"), one line each. gamemd
/// holds the match and names a silent player in its Wait_For_Players dialog
/// (called from ProcessNetwork `0x0064800E`); the relay plays on without
/// them, so the others read it.
pub(crate) fn post_connection_changes(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let (connections, lags) = match_state
        .live_network
        .as_mut()
        .map(|live| (live.take_connection_changes(), live.take_lag_changes()))
        .unwrap_or_default();
    let named = |house: i8, key: &str| {
        house_player_name(match_state, house)
            .map(|name| crate::i18n::tr_fill(key, &[("name", &name)]))
    };
    let lines: Vec<String> = connections
        .into_iter()
        .filter_map(|change| {
            let key = if change.responding {
                "VERA:PlayerResponding"
            } else {
                "VERA:PlayerNotResponding"
            };
            named(change.house, key)
        })
        .chain(
            lags.into_iter()
                .filter_map(|change| match (change.own, change.behind) {
                    (true, true) => Some(crate::i18n::tr("VERA:YouCannotKeepUp")),
                    (true, false) => Some(crate::i18n::tr("VERA:YouCaughtUp")),
                    (false, true) => named(change.house, "VERA:PlayerCannotKeepUp"),
                    (false, false) => named(change.house, "VERA:PlayerCaughtUp"),
                }),
        )
        .collect();
    for text in lines {
        crate::app::input::messages::post_relay_notice(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            &text,
        );
    }
}

/// VERA: the label of what this game's connection to the game server is
/// going through, if anything: reconnecting, or catching up with the
/// relay's frames, which a returning game does as it rejoins.
/// `messages::show_status_notices` shows it as a message row.
pub(crate) fn recovery_notice(
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<&'static str> {
    use crate::app::shell_wol::relay_pass_lapsed;
    use crate::net::live_commands::NetworkRecoveryStatus;
    let live = match_state.live_network.as_ref()?;
    let frame = match_state
        .sim_runtime
        .runtime()?
        .simulation
        .session()
        .binary_frame();
    let now = super::frame_pacer::wall_clock_ms() as u32;
    Some(match live.recovery_status(now, frame)? {
        // The relay drops a lapsed pass, which only the lobby can renew: then
        // waiting cannot help. The ticket's expiry is lobby time, so the pass's
        // life is timed from its receipt, as its renewal is.
        NetworkRecoveryStatus::Reconnecting if relay_pass_lapsed(frontend.wol.as_ref(), now) => {
            "VERA:ReconnectPassLapsed"
        }
        NetworkRecoveryStatus::Reconnecting => "VERA:Reconnecting",
        NetworkRecoveryStatus::CatchingUp { .. } if live.restoring_match() => "VERA:Rejoining",
        NetworkRecoveryStatus::CatchingUp { .. } => "VERA:CatchingUp",
    })
}

/// The name of the player whose House is `house`, when it has one.
fn house_player_name(
    match_state: &crate::app::match_runtime::state::MatchState,
    house: i8,
) -> Option<String> {
    let runtime = match_state.sim_runtime.runtime()?;
    house_source(&match_state.session, &runtime.simulation, i32::from(house))
        .map(|source| participant_name(&match_state.session, source))
        .filter(|name| !name.is_empty())
}

/// VERA: once this game reaches a pause that found it catching up, it tells
/// everyone in chat, so whoever resumes knows the match can go on. A player
/// leaving or already defeated keeps quiet.
pub(crate) fn post_caught_up(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let reached = match_state.multiplayer_paused();
    let Some((frame, defeated)) = match_state.sim_runtime.runtime().map(|runtime| {
        (
            runtime.simulation.session().binary_frame(),
            runtime.simulation.local_player_defeated(),
        )
    }) else {
        return;
    };
    let caught_up = match_state
        .live_network
        .as_mut()
        .is_some_and(|live| live.take_caught_up_in_pause(reached, frame) && !live.exit_requested());
    if caught_up && !defeated {
        let text = crate::i18n::tr("VERA:CaughtUp");
        crate::app::input::chat::send_to_all(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            &text,
        );
    }
}

/// The dialog delay and timeout ProcessNetwork passes this wait from its
/// GameMode's 837340 row (`LiveCommandMode::wait_timing`).
pub(crate) fn live_wait_periods(info: LiveWaitInfo) -> (u32, u32) {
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
    ///Derived paint snapshot only. Peer timing and frame authority stay in
    ///CommandExchange; this cache refreshes with the dialog's repaint.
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
pub(crate) struct NetworkMatchWait {
    /// `[0x00A8BB28]`: one is handled per dialog pass; opening clears them.
    received_votes: VecDeque<(usize, usize)>,
    wait: Option<ConnectionWait>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitTimeout {
    InitialFailure,
    DropPeer,
}

impl NetworkMatchWait {
    /// Kick proposal `0x1C` from `voter` against `target`, both participant
    /// indices. One dialog pass consumes one queued vote, so a repeated
    /// proposal is queued once: a peer resending its vote cannot push
    /// others' back.
    pub(crate) fn queue_vote(&mut self, voter: usize, target: usize) {
        if !self.received_votes.contains(&(voter, target)) {
            self.received_votes.push_back((voter, target));
        }
    }

    fn observe_live_wait(&mut self, info: LiveWaitInfo) {
        if self
            .wait
            .as_ref()
            .is_none_or(|wait| wait.kind != info.kind || wait.entry != info.entered_at)
        {
            self.wait = Some(ConnectionWait::new(info));
        }
    }

    fn timeout_action(&self, now: u32) -> Option<WaitTimeout> {
        let wait = self.wait.as_ref()?;
        (wait.timeout_timer.remaining(now) == 0).then_some(match wait.kind {
            LiveWaitKind::Initial => WaitTimeout::InitialFailure,
            LiveWaitKind::Ordinary => WaitTimeout::DropPeer,
        })
    }

    fn interrupt_initial_wait(&mut self, sim: &mut Simulation) -> bool {
        self.wait = None;
        sim.interrupt_network_wait(crate::sim::world::NetworkInterruption::ConnectionFailed)
    }

    /// A wait is running: no simulation frame may commit.
    pub(crate) fn waiting(&self) -> bool {
        self.wait.is_some()
    }

    /// 0xEA is open: the tactical view takes no input and is not drawn.
    pub(crate) fn dialog_open(&self) -> bool {
        self.page().is_some()
    }

    pub(crate) fn page(&self) -> Option<&ConnectionPage> {
        self.wait.as_ref().and_then(|wait| wait.page.as_ref())
    }

    pub(crate) fn page_mut(&mut self) -> Option<&mut ConnectionPage> {
        self.wait.as_mut().and_then(|wait| wait.page.as_mut())
    }

    /// The lag and age 64A7B0 draws for `source_index` at the last repaint.
    pub(crate) fn bar_timing(&self, source_index: usize) -> (u32, u32) {
        self.wait
            .as_ref()
            .and_then(|wait| wait.bars.get(&source_index))
            .copied()
            .unwrap_or((0, 0))
    }
}

/// What one runtime pass of the wait decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WaitPass {
    /// No wait, or it ended this pass: frames run.
    Running,
    /// Frames wait for a peer.
    Waiting,
    /// Quit Game: result 8, GameActive cleared without an EXIT event
    /// (`0x0064806C..0x006482A6`).
    Leave,
}

pub(crate) fn local_source(session: &MatchSession) -> Option<usize> {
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
pub(crate) fn nodes(session: &MatchSession) -> Vec<usize> {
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
pub(crate) fn shared_house_player_name(
    session: &MatchSession,
    source_index: usize,
) -> Option<String> {
    let owner = session.network_source_owner(source_index)?;
    (session.network_owner_sources(&owner).len() > 1)
        .then(|| participant_name(session, source_index))
}

pub(crate) fn participant_name(session: &MatchSession, source_index: usize) -> String {
    session
        .network_setup()
        .and_then(|launch| launch.humans.get(source_index))
        .map(|human| human.name.clone())
        .unwrap_or_default()
}

/// The colour participant `source_index`'s chat and taunt packets carry, as
/// shell item data; -2 without one.
pub(crate) fn participant_color(session: &MatchSession, source_index: usize) -> i32 {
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
pub(crate) fn chat_sender(
    session: &MatchSession,
    endpoint: std::net::SocketAddrV4,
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
/// own source instead, which VERA house control may since have handed to
/// another House or muted.
pub(crate) fn source_house(session: &MatchSession, sim: &Simulation, source: usize) -> Option<i32> {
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
    sim.session().network_source_house(sender)?;
    Some(i32::from(sender))
}

/// The participant whose network "house" id is `house`.
pub(crate) fn house_source(session: &MatchSession, sim: &Simulation, house: i32) -> Option<usize> {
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
pub(crate) fn log_live_progress(
    session: &MatchSession,
    sim: &Simulation,
    live: &crate::net::live_commands::LiveCommandSession,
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

///Global NET_KICK proposal64AAE0: a fixed455-byte packet, independent of
///EventClass FRAMEINFO (which happens to share opcode0x1C).
pub(crate) fn encode_kick_proposal(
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
    //64ABE7..64ABF6:7350C0 followed by strncpy(...,20). Unread padding
    //is initialized here; only the two House fields feed64AD10.
    let length = name.len().min(20);
    packet[4..4 + length].copy_from_slice(&name[..length]);
    packet[0x2f..0x33].copy_from_slice(&target.to_le_bytes());
    packet[0x33..0x37].copy_from_slice(&voter.to_le_bytes());
    Some(packet)
}

///48D58A/64AC90 queue a global proposal;649120 later reads target+2F and
///voter+33. The shared global demux owns product/source filtering and queues
///the returned (voter, target) participants with
///[`NetworkMatchWait::queue_vote`]; this function never drains global traffic.
pub(crate) fn decode_kick_proposal(
    session: &MatchSession,
    sim: &Simulation,
    sender: std::net::SocketAddrV4,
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

fn capture_live_bars(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    elapsed: u32,
    now_millis: u32,
) {
    let (Some(live), Some(runtime)) = (
        match_state.live_network.as_ref(),
        match_state.sim_runtime.runtime(),
    ) else {
        return;
    };
    let bars = live
        .peers()
        .iter()
        .filter_map(|peer| {
            let source = house_source(
                &match_state.session,
                &runtime.simulation,
                i32::from(peer.house_id()),
            )?;
            Some((source, peer.bar_timing(elapsed, now_millis)))
        })
        .collect();
    if let Some(wait) = &mut match_state.network_wait.wait {
        wait.bars = bars;
    }
}

/// Kick_Player_Now `0x0064B240`: drop the record and run DestroyConnection.
/// RESIDUAL: its stats-only House+0x208/+0x247 writes and the WOL
/// statistics block are not ported.
fn kick(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    source_index: usize,
    error: ConnectionError,
) {
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Network) else {
        return;
    };
    if let Some(destroyed) = destroy_connection(
        &mut match_state.session,
        &mut runtime.simulation,
        source_index,
        error,
        match_state.live_network.as_mut(),
    ) {
        post_connection_line(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            destroyed,
        );
    }
}

/// The list's wrap width and visible rows at the current shell size.
fn list_metrics(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> (i32, usize) {
    let (width, height) = crate::app::frontend::skirmish_shell_render::in_game_shell_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    let rect = crate::ui::shell::connection::list_rect(width, height);
    let page = match_state.network_wait.page();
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
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    text: &str,
) {
    let (width, visible) = list_metrics(platform, renderer, screen, match_state, settings);
    let font = &renderer.bit_font;
    if let Some(page) = match_state.network_wait.page_mut() {
        crate::ui::lan_shell::append_list_message(
            &mut page.lines,
            &mut page.top,
            LanChatLine {
                text: text.encode_utf16().collect(),
                color: u32::MAX,
            },
            width,
            visible,
            |units| font.text_width(&String::from_utf16_lossy(units)) as i32,
        );
    }
}

/// The line tail of 0x0064AAE0 and 0x0064AD10.
fn append_line_and_show_last(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    text: &str,
) {
    append_line(platform, renderer, screen, match_state, settings, text);
    let (_, visible) = list_metrics(platform, renderer, screen, match_state, settings);
    if let Some(page) = match_state.network_wait.page_mut() {
        page.trim_and_show_last(visible);
    }
}

/// The record with the lowest last frame (`0x00648E3C`, `0x0064B410`), from
/// the live progress rows (`LiveCommandSession::lowest_frame_peer`).
fn lowest_record(match_state: &crate::app::match_runtime::state::MatchState) -> Option<usize> {
    let house = match_state
        .live_network
        .as_ref()?
        .lowest_frame_peer()?
        .house_id();
    house_source(
        &match_state.session,
        &match_state.sim_runtime.runtime()?.simulation,
        i32::from(house),
    )
}

/// The first dialog pass (`0x00648C40..0x006490D4`): create 0xEA with the
/// node names, clear the vote tables and the received proposals, and fill
/// list 0x651. `0x005E2820` adds nothing for the empty strings between.
/// VERA relay adaptation: a WOL match never opens 0xEA (a relay-sequenced
/// session has no Wait_For_Players phase and a solo one has no peer), so the
/// pass's WOL lines (TXT_RECONNECT_HELP3/3B/3C, HELP2B) are not ported.
fn open_dialog(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    strings: &crate::app::strings::Strings,
    elapsed: u64,
) {
    let session = &match_state.session;
    let rows = nodes(session)
        .into_iter()
        .map(|source_index| ConnectionRow {
            source_index,
            name: participant_name(session, source_index),
        })
        .collect();
    let reconnecting = lowest_record(match_state)
        .map(|source| participant_name(&match_state.session, source))
        .unwrap_or_default();
    let network_wait = &mut match_state.network_wait;
    network_wait.received_votes.clear();
    if let Some(wait) = network_wait.wait.as_mut() {
        wait.votes.clear();
        wait.page = Some(ConnectionPage {
            rows,
            painted_elapsed: elapsed,
            ..Default::default()
        });
    }
    if match_state
        .network_wait
        .wait
        .as_ref()
        .is_some_and(|wait| wait.kind == LiveWaitKind::Initial)
    {
        append_line(
            platform,
            renderer,
            screen,
            match_state,
            settings,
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
        append_line(platform, renderer, screen, match_state, settings, &line);
    }
}

/// `0x0064AD10(voter, target)`: count one vote per voter and list it.
fn add_vote(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    strings: &crate::app::strings::Strings,
    voter: usize,
    target: usize,
) {
    let Some(wait) = match_state.network_wait.wait.as_mut() else {
        return;
    };
    let voters = wait.votes.entry(target).or_default();
    if voters.contains(&voter) {
        return;
    }
    voters.push(voter);
    let session = &match_state.session;
    let line = crate::assets::csf_file::format_csf(
        &strings.text("TXT_RECONNECT_KICK_RECEIVED"),
        &[
            crate::assets::csf_file::CsfArg::Str(&participant_name(session, voter)),
            crate::assets::csf_file::CsfArg::Str(&participant_name(session, target)),
        ],
    );
    append_line_and_show_last(platform, renderer, screen, match_state, settings, &line);
}

/// The kick tally (`0x006491A0..0x00649226`): a node with
/// `votes >= nodeCount − 1` is kicked with error 1; when it is the local
/// node, every other node is dropped with error 0 instead.
fn tally_votes(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let votes = match match_state.network_wait.wait.as_ref() {
        Some(wait) => wait.votes.clone(),
        None => return,
    };
    for (source, error) in tally_kicks(nodes(&match_state.session), &votes) {
        kick(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            source,
            error,
        );
    }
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

/// One pass of `Wait_For_Players` for the in-match stall, before the
/// runtime decides whether a frame may run.
/// VERA Online uses relay recovery. The native WOL tournament ping timeout
/// (`0x0064AFDD..0x0064B0AA`) belonged to dialog 0xEA; see `open_dialog`.
pub(crate) fn service_wait(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    now_ms: u64,
) -> WaitPass {
    let now = super::frame_pacer::frame_bucket(now_ms);
    // Without a live session (a replay of a network match) nothing can stall.
    if !match_state.sim_runtime.is_installed()
        || !match_state.session_mode().is_network()
        || match_state.live_network.is_none()
        || super::network_failure::pending(&frontend.screen, match_state)
    {
        match_state.network_wait.wait = None;
        return WaitPass::Running;
    }
    let frame = match_state
        .sim_runtime
        .runtime()
        .map_or(0, |rt| rt.simulation.session().binary_frame());
    if match_state
        .live_network
        .as_ref()
        .is_some_and(|live| exit_awaits_unreachable_relay(live, now_ms as u32, frame))
    {
        log::warn!("The relay is unreachable; leaving without the queued EXIT");
        match_state.network_wait.wait = None;
        return WaitPass::Leave;
    }
    // VERA watching: every player left a match nobody won, and every
    // frame before that ran here. A decided match ends in its score.
    if match_state.scenario_exit.is_none()
        && match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.watch_over())
    {
        log::info!("The watched match is over");
        crate::app::shell_wol::hold_problem_line(
            frontend.wol.as_mut(),
            crate::i18n::tr("VERA:WatchedMatchOver"),
        );
        match_state.network_wait.wait = None;
        return WaitPass::Leave;
    }
    let info = match_state
        .live_network
        .as_ref()
        .and_then(|live| live.wait_info());
    let Some(info) = info else {
        match_state.network_wait.wait = None;
        return WaitPass::Running;
    };
    match_state.network_wait.observe_live_wait(info);
    let wait = match_state
        .network_wait
        .wait
        .as_ref()
        .expect("wait started");
    if wait.dialog_timer.remaining(now) == 0 {
        let elapsed = now.wrapping_sub(wait.entry);
        let opening = wait.page.is_none();
        if opening {
            open_dialog(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                settings,
                strings,
                u64::from(elapsed),
            );
        }
        let wait = match_state
            .network_wait
            .wait
            .as_mut()
            .expect("wait remains");
        if wait.leave {
            match_state.network_wait.wait = None;
            return WaitPass::Leave;
        }
        let seconds = wait.timeout_timer.remaining(now) / 60;
        let changed = opening || seconds != wait.seconds;
        let repaint = opening || (changed && seconds % 2 == 0);
        if changed {
            wait.seconds = seconds;
            if let Some(page) = wait.page.as_mut() {
                if repaint {
                    page.painted_elapsed = u64::from(elapsed);
                }
            }
            let text = crate::assets::csf_file::format_csf(
                &strings.text("TXT_TIME_ALLOWED"),
                &[crate::assets::csf_file::CsfArg::Int(i64::from(seconds))],
            );
            if let Some(page) = match_state.network_wait.page_mut() {
                page.countdown = Some(text);
            }
        }
        if repaint {
            //648C06..648C36 snapshots peer timing and wait age for64A7B0.
            capture_live_bars(match_state, elapsed, now_ms as u32);
        }
        if let Some((voter, target)) = match_state.network_wait.received_votes.pop_front() {
            add_vote(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                settings,
                strings,
                voter,
                target,
            );
        }
        tally_votes(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
        );
    }
    if let Some(timeout) = match_state.network_wait.timeout_action(now) {
        if timeout == WaitTimeout::InitialFailure {
            //649237/649931..649A16: initial expiry returns7; it never kicks.
            let interrupted =
                if let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Network) {
                    match_state
                        .network_wait
                        .interrupt_initial_wait(&mut runtime.simulation)
                } else {
                    false
                };
            if interrupted {
                super::network_failure::show(platform, dialogs, match_state);
            }
            return WaitPass::Running;
        }
        //64B410 chooses the first minimum signed peer frame. Recovery restarts
        //all three countdowns but retains entry, page, votes and peer+14.
        let source = lowest_record(match_state);
        let runtime = match_state.sim_runtime.runtime();
        let house = source
            .and_then(|source| source_house(&match_state.session, &runtime?.simulation, source));
        let wait = match_state
            .network_wait
            .wait
            .as_ref()
            .expect("expired wait");
        log::warn!(
            "Network ordinary wait expired: now_bucket={now}, entered_bucket={}, deadline_bucket={:?}, period_buckets={}, remaining_buckets={}, native_frame={:?}, source={source:?}, house={house:?}, reason={}",
            wait.entry,
            wait.timeout_timer.deadline_bucket(),
            wait.periods.1,
            wait.timeout_timer.remaining(now),
            runtime.map(|runtime| runtime.simulation.session().binary_frame()),
            ConnectionError::Lost.code(),
        );
        if let (Some(runtime), Some(live)) = (runtime, match_state.live_network.as_ref()) {
            log_live_progress(
                &match_state.session,
                &runtime.simulation,
                live,
                "ordinary_wait_expired",
            );
        }
        if let Some(source) = source {
            kick(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                sounds,
                settings,
                source,
                ConnectionError::Lost,
            );
        }
        if let Some(wait) = match_state.network_wait.wait.as_mut() {
            wait.restart_timers(now);
        }
        if let Some(live) = match_state.live_network.as_mut() {
            live.restart_wait_probe(now);
        }
    }
    let present = match_state.live_network.as_ref().is_none_or(|live| {
        live.peers().is_empty()
            || live.wait_info().is_none()
            || live.frame_wait().is_some_and(|wait| wait.ready())
    });
    if present {
        match_state.network_wait.wait = None;
        return WaitPass::Running;
    }
    WaitPass::Waiting
}

/// VERA relay adaptation: Abort's EXIT reaches the other players only once
/// the relay sequences it, none is submitted before the relay starts the
/// match, and silence never fails a relay match. While a confirmed EXIT waits
/// on an unreachable relay, the player leaves by Quit Game's route instead;
/// the returned transport's relay Leave departs this source in the others'
/// timeline. Dialog 0xEA stays off relay waits: its timeout and votes remove
/// peers locally (`0x0064B410`), which only the relay may do in a relay match.
/// A watcher sends nothing at all, so its Escape leaves this way at once.
fn exit_awaits_unreachable_relay(
    live: &crate::net::live_commands::LiveCommandSession,
    now_millis: u32,
    frame: u32,
) -> bool {
    // A rejoining process submits nothing until it has caught up.
    live.exit_requested()
        && (live.watching()
            || live.restoring_match()
            || live.recovery_status(now_millis, frame)
                == Some(crate::net::live_commands::NetworkRecoveryStatus::Reconnecting))
}

/// Quit Game 2 (`0x0064AE50` WM_COMMAND 2): the result cell becomes 2 and
/// the next dialog pass leaves.
pub(crate) fn request_leave(network_wait: &mut NetworkMatchWait) {
    if let Some(wait) = network_wait.wait.as_mut() {
        wait.leave = true;
    }
}

/// A row button (`0x0064AAE0`): the local row explains itself; another row
/// sends the proposal to every other node and counts the local vote. Its WOL
/// tournament refusal (`TXT_CANT_KICK`, `0x0064AB6A..0x0064AB98`) is not
/// ported: a WOL match never opens 0xEA (see `open_dialog`).
pub(crate) fn propose_kick(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    strings: &crate::app::strings::Strings,
    row: usize,
) {
    let Some(target) = match_state
        .network_wait
        .page()
        .and_then(|page| page.row_source(row))
    else {
        return;
    };
    let Some(local) = local_source(&match_state.session) else {
        return;
    };
    if target == local {
        let line = strings.text("TXT_RECONNECT_KICK_SELF");
        append_line_and_show_last(platform, renderer, screen, match_state, settings, &line);
        return;
    }
    // The initial names stay fixed while nodes can disappear during a wait.
    // A disconnected row is inert; it can never nominate its former successor.
    if !match_state
        .session
        .network_connected_source_indices()
        .contains(&target)
    {
        return;
    }
    match_state.session.request_kick_proposal(target);
    add_vote(
        platform,
        renderer,
        screen,
        match_state,
        settings,
        strings,
        local,
        target,
    );
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::net::live_commands::LiveCommandMode;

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
}
