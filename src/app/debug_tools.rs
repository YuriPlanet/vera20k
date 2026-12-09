//! Explicitly enabled offline debug controls, adapted from @1372704087's
//! trainer in PR #2083. This module is absent without `debug-tools`.
//!
//! The network thread only queues a bounded request. The game thread checks
//! the current world/session again before reaching the simulation's owner.

use crate::app::match_runtime::sim_host::SimWrite;
use std::collections::VecDeque;

use crate::sim::cheats::{CheatFlags, TrainerAction};

const MAX_PENDING: usize = 32;
pub(crate) const MAX_REQUEST_BYTES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum DebugCommand {
    Toggle { switch: DebugSwitch },
    CycleSpeedType { forward: bool },
    FrameStep {},
    SetCheats { flags: CheatFlags },
    CheatAction { action: TrainerAction },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DebugSwitch {
    TerrainCosts,
    Heightmap,
    CellGrid,
    FootPath,
    UnitInspector,
    DebugPause,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    session: u64,
    command: DebugCommand,
}

#[derive(Default)]
pub(crate) struct CommandInbox {
    session: Option<u64>,
    pending: VecDeque<DebugCommand>,
}

impl CommandInbox {
    pub(crate) fn set_session(&mut self, session: Option<u64>) {
        if session != self.session {
            self.pending.clear();
            self.session = session;
        }
    }

    pub(crate) fn enabled(&self) -> bool {
        self.session.is_some()
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<(), ()> {
        if bytes.len() > MAX_REQUEST_BYTES || self.pending.len() == MAX_PENDING {
            return Err(());
        }
        let request: Request = serde_json::from_slice(bytes).map_err(|_| ())?;
        if self.session != Some(request.session) || request.session == 0 {
            return Err(());
        }
        if let DebugCommand::SetCheats { flags } = request.command
            && (!(0..=1_000_000_000).contains(&flags.money_target) || flags.damage_scale > 100)
        {
            return Err(());
        }
        self.pending.push_back(request.command);
        Ok(())
    }

    pub(crate) fn drain(&mut self, session: u64) -> Vec<DebugCommand> {
        if self.session != Some(session) {
            self.pending.clear();
            return Vec::new();
        }
        self.pending.drain(..).collect()
    }
}

/// The debug session the dashboard's requests must name. Its epoch is 0 once
/// the ids ran out, and then no session is offered.
pub(crate) struct DebugSession {
    epoch: u64,
}

impl Default for DebugSession {
    fn default() -> Self {
        Self { epoch: 1 }
    }
}

impl DebugSession {
    /// The current session's epoch.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Start the next session, so requests queued for the last one never
    /// apply. Epochs stay within the dashboard's safe integers.
    fn renew(&mut self) {
        self.epoch = self
            .epoch
            .checked_add(1)
            .filter(|epoch| *epoch <= 9_007_199_254_740_991)
            .unwrap_or(0);
    }
}

/// A replaced world or a lost viewer invalidates every outstanding request.
pub(crate) fn reset_session(
    diag: &mut crate::app::diagnostics::state::DiagnosticsState,
    sim_runtime: &mut crate::app::match_runtime::sim_host::SimHost,
) {
    diag.debug_session.renew();
    if let Some(server) = diag.telemetry_server.as_ref() {
        server.set_debug_session(None);
    }
    if let Some(runtime) = sim_runtime.write_sim(SimWrite::Debug) {
        runtime.simulation.clear_debug_tools();
    }
}

fn context(
    mode: crate::app::match_runtime::session::SessionMode,
    active: bool,
) -> crate::sim::cheats::DebugSessionContext {
    use crate::app::match_runtime::session::SessionMode;
    use crate::sim::cheats::DebugSessionContext;
    if !active {
        return DebugSessionContext::Disabled;
    }
    match mode {
        SessionMode::Campaign | SessionMode::Skirmish => DebugSessionContext::Offline,
        SessionMode::Lan | SessionMode::Wol | SessionMode::Other => DebugSessionContext::Network,
    }
}

/// Runs outside tick admission so a paused game can answer a control request.
pub(crate) fn service(state: &mut crate::app::AppState) {
    let active = state.diag.telemetry_active()
        && state.frontend.screen == crate::ui::game_screen::GameScreen::InGame
        && state.match_state.scenario_exit.is_none()
        && state.match_state.scenario_outcome.is_none();
    let context = context(state.match_state.session_mode(), active);
    let allowed = if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Debug) {
        runtime.simulation.set_debug_session_context(context);
        let logging = runtime.simulation.debug_event_logging();
        runtime.simulation.set_debug_event_logging(logging);
        runtime.simulation.trainer_available()
    } else {
        false
    };
    let epoch = state.diag.debug_session.epoch();
    let commands = if let Some(server) = state.diag.telemetry_server.as_ref() {
        server.set_debug_session((allowed && epoch != 0).then_some(epoch));
        if allowed {
            server.drain_debug_commands(epoch)
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    for command in commands {
        apply(state, command);
    }
    if let Some(reveal) = state
        .match_state
        .sim_runtime
        .runtime()
        .map(|runtime| runtime.simulation.debug_reveal_map())
    {
        // A watcher on the observer's sidebar keeps the whole map whatever
        // the trainer says. A subscribed whole-map viewer lifts the shroud for
        // its own picture (`telemetry_map_view::start`), and this frame runs
        // after that setup: writing the trainer value here would put the
        // shroud back and publish a black picture. Leave the flag alone while
        // the viewer is active.
        #[cfg(feature = "telemetry-dashboard")]
        let spectator = state.diag.map_view.active;
        #[cfg(not(feature = "telemetry-dashboard"))]
        let spectator = false;
        if !spectator {
            state.match_state.sandbox_full_visibility =
                reveal || crate::app::match_runtime::watching::whole_map(&state.match_state);
        }
    }
}

fn close_unmodified_recording(state: &mut crate::app::AppState) {
    if state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| !runtime.simulation.trainer_modified())
    {
        crate::app::match_runtime::sim_tick::close_replay_segment_for_new_timeline(state);
    }
}

fn set_flags(state: &mut crate::app::AppState, flags: CheatFlags) {
    if !state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.simulation.trainer_available())
    {
        return;
    }
    close_unmodified_recording(state);
    let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Debug) else {
        return;
    };
    if let Err(error) = runtime.simulation.set_cheat_flags(flags) {
        log::warn!("Debug trainer request rejected: {error}");
        return;
    }
    runtime
        .simulation
        .apply_debug_tools(&runtime.resources.rules);
    let reveal = runtime.simulation.debug_reveal_map();
    state.match_state.sandbox_full_visibility =
        reveal || crate::app::match_runtime::watching::whole_map(&state.match_state);
}

pub(crate) fn toggle_reveal(state: &mut crate::app::AppState) {
    let Some(runtime) = state.match_state.sim_runtime.runtime() else {
        return;
    };
    let mut flags = runtime.simulation.cheat_flags();
    flags.reveal_map = !flags.reveal_map;
    set_flags(state, flags);
}

pub(crate) fn toggle_inspector(sim_runtime: &mut crate::app::match_runtime::sim_host::SimHost) {
    if let Some(runtime) = sim_runtime.write_sim(SimWrite::Debug) {
        let enabled = !runtime.simulation.debug_event_logging();
        runtime.simulation.set_debug_event_logging(enabled);
    }
}

fn apply(state: &mut crate::app::AppState, command: DebugCommand) {
    use crate::app::diagnostics::debug_overlays::DebugOverlay;
    use crate::app::input::dispatch;
    match command {
        DebugCommand::SetCheats { flags } => set_flags(state, flags),
        DebugCommand::CheatAction { action } => {
            close_unmodified_recording(state);
            if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Debug) {
                match runtime.simulation.request_trainer_action(action) {
                    Ok(()) => runtime
                        .simulation
                        .apply_debug_tools(&runtime.resources.rules),
                    Err(error) => log::warn!("Debug trainer action rejected: {error}"),
                }
            }
        }
        DebugCommand::Toggle { switch } => match switch {
            DebugSwitch::TerrainCosts => {
                dispatch::toggle_debug_overlay(&mut state.diag.overlays, DebugOverlay::TerrainCosts)
            }
            DebugSwitch::Heightmap => {
                dispatch::toggle_debug_overlay(&mut state.diag.overlays, DebugOverlay::Heightmap)
            }
            DebugSwitch::CellGrid => {
                dispatch::toggle_debug_overlay(&mut state.diag.overlays, DebugOverlay::CellGrid)
            }
            DebugSwitch::FootPath => {
                dispatch::toggle_debug_overlay(&mut state.diag.overlays, DebugOverlay::FootPath)
            }
            DebugSwitch::DebugPause => dispatch::toggle_debug_pause(
                &mut state.platform.frame_pacer,
                &mut state.match_state,
            ),
            DebugSwitch::UnitInspector => toggle_inspector(&mut state.match_state.sim_runtime),
        },
        DebugCommand::CycleSpeedType { forward } => {
            dispatch::cycle_terrain_cost_speed_type(
                &mut state.diag.overlays,
                &state.match_state.sim_runtime,
                forward,
            );
        }
        DebugCommand::FrameStep {} => {
            dispatch::request_debug_frame_step(&mut state.diag.frame_step, &state.match_state)
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    const STEP: &[u8] = br#"{"session":7,"command":{"cmd":"frame_step"}}"#;

    #[test]
    fn only_current_enabled_world_can_queue_commands() {
        let mut inbox = CommandInbox::default();
        assert!(inbox.push(STEP).is_err());
        inbox.set_session(Some(7));
        inbox.push(STEP).unwrap();
        inbox.set_session(Some(8));
        assert!(
            inbox.drain(8).is_empty(),
            "old world commands were discarded"
        );
        assert!(inbox.push(STEP).is_err());
        inbox.set_session(Some(7));
        inbox.push(STEP).unwrap();
        inbox.set_session(None);
        assert!(inbox.drain(7).is_empty());
    }

    #[test]
    fn request_schema_and_queue_are_bounded() {
        let mut inbox = CommandInbox::default();
        inbox.set_session(Some(7));
        for bad in [
            br#"{"session":7,"command":{"cmd":"shell","command":"anything"}}"#.as_slice(),
            br#"{"session":7,"command":{"cmd":"frame_step","extra":true}}"#,
            br#"{"session":7,"command":{"cmd":"frame_step"},"extra":true}"#,
            br#"{"session":7,"command":{"cmd":"set_cheats","flags":{"damage_scale":101}}}"#,
            br#"{"session":7,"command":{"cmd":"set_cheats","flags":{"money_target":-1}}}"#,
        ] {
            assert!(
                inbox.push(bad).is_err(),
                "accepted {:?}",
                std::str::from_utf8(bad)
            );
        }
        assert!(inbox.push(&vec![b' '; MAX_REQUEST_BYTES + 1]).is_err());
        for _ in 0..MAX_PENDING {
            inbox.push(STEP).unwrap();
        }
        assert!(inbox.push(STEP).is_err());
        assert_eq!(inbox.drain(7).len(), MAX_PENDING);
        inbox.push(STEP).unwrap();
        assert_eq!(inbox.drain(7), vec![DebugCommand::FrameStep {}]);
    }

    #[test]
    fn only_known_offline_modes_admit_tools() {
        use crate::app::match_runtime::session::SessionMode;
        use crate::sim::cheats::DebugSessionContext;
        for mode in [SessionMode::Campaign, SessionMode::Skirmish] {
            assert_eq!(context(mode, true), DebugSessionContext::Offline);
            assert_eq!(context(mode, false), DebugSessionContext::Disabled);
        }
        for mode in [SessionMode::Lan, SessionMode::Wol, SessionMode::Other] {
            assert_eq!(context(mode, true), DebugSessionContext::Network);
        }
    }
}
