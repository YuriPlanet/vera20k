//! Explicitly enabled offline debug controls, adapted from @1372704087's
//! trainer in PR #2083. This module is absent without `debug-tools`.
//!
//! The network thread only queues a bounded request. The game thread checks
//! the current world/session again before reaching the simulation's owner.

use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::telemetry_server::{DebugCommand, DebugSwitch};

use crate::sim::cheats::CheatFlags;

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

/// Runs outside tick admission so a paused game can answer a telemetry control
/// request. `DebugSessionContext` and steady-frame `sandbox_full_visibility`
/// are owned solely by `app::cheat_panel_runtime::service` (which runs right
/// before this). Steady idle frames perform zero `write_sim` calls.
pub(crate) fn service(state: &mut crate::app::AppState) {
    if state.match_state.sim_runtime.is_lent()
        || state.match_state.sim_runtime.has_pending_job_result()
    {
        return;
    }
    let (trainer_ready, event_logging) = state.match_state.sim_runtime.runtime().map_or(
        (false, false),
        |runtime| {
            (
                runtime.simulation.trainer_available(),
                runtime.simulation.debug_event_logging(),
            )
        },
    );
    if event_logging && let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Debug)
    {
        runtime.simulation.set_debug_event_logging(true);
    }
    // Expose HTTP telemetry debug controls only when telemetry itself is active
    // (never merely because `SkirmishCheats` is ticked for the in-game panel).
    let telemetry_allowed = state.diag.telemetry_active() && trainer_ready;
    let epoch = state.diag.debug_session.epoch();
    let commands = if let Some(server) = state.diag.telemetry_server.as_ref() {
        server.set_debug_session((telemetry_allowed && epoch != 0).then_some(epoch));
        if telemetry_allowed {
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
    if state.match_state.match_diagnostics.take_toggle_reveal() {
        toggle_reveal(state);
    }
}

fn close_unmodified_recording(state: &mut crate::app::AppState) {
    if state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| !runtime.simulation.trainer_modified())
    {
        crate::app::match_runtime::sim_tick::close_home_replay_segment_for_new_timeline(
            &state.match_state.sim_runtime,
            &mut state.match_state.match_diagnostics,
            state.match_state.frame_stopped,
        );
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
    #[cfg(feature = "telemetry-dashboard")]
    let spectator = state.diag.map_view.is_active();
    #[cfg(not(feature = "telemetry-dashboard"))]
    let spectator = false;
    if !spectator {
        state.match_state.sandbox_full_visibility =
            reveal || crate::app::match_runtime::watching::whole_map(&state.match_state);
    }
}

pub(crate) fn toggle_reveal(state: &mut crate::app::AppState) {
    if state.match_state.sim_runtime.is_lent()
        || state.match_state.sim_runtime.has_pending_job_result()
    {
        state.match_state.match_diagnostics.request_toggle_reveal();
        return;
    }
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
    use crate::app::diagnostics::state::DebugOverlay;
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
    #[test]
    fn only_known_offline_modes_admit_tools() {
        use crate::app::cheat_panel_runtime::{AdmissionFacts, session_context};
        use crate::app::match_runtime::session::SessionMode;
        use crate::sim::cheats::DebugSessionContext;
        use crate::ui::game_screen::GameScreen;
        let base = AdmissionFacts {
            session_mode: SessionMode::Skirmish,
            live_network_active: false,
            replay_playback: false,
            watching_active: false,
            frame_stopped: false,
            scenario_exiting: false,
        };
        for mode in [SessionMode::Campaign, SessionMode::Skirmish] {
            let facts = AdmissionFacts {
                session_mode: mode,
                ..base
            };
            assert_eq!(
                session_context(&GameScreen::InGame, facts, false, true),
                DebugSessionContext::Offline
            );
            assert_eq!(
                session_context(&GameScreen::InGame, facts, false, false),
                DebugSessionContext::Disabled
            );
        }
        for mode in [SessionMode::Lan, SessionMode::Wol, SessionMode::Other] {
            let facts = AdmissionFacts {
                session_mode: mode,
                ..base
            };
            assert_eq!(
                session_context(&GameScreen::InGame, facts, false, true),
                DebugSessionContext::Network
            );
        }
    }
}
