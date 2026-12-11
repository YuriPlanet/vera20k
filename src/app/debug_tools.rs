//! Explicitly enabled offline debug controls, adapted from @1372704087's
//! trainer in PR #2083. This module is absent without `debug-tools`.
//!
//! The network thread only queues a bounded request. The game thread checks
//! the current world/session again before reaching the simulation's owner.

use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::telemetry_server::{DebugCommand, DebugSwitch};

use crate::sim::cheats::CheatFlags;

/// A replaced world or a lost viewer invalidates every outstanding request.
pub fn reset_session(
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

/// Narrow disjoint borrows needed to service or apply offline debug commands.
pub struct DebugToolsContext<'a> {
    pub frame_pacer: &'a mut crate::app::match_runtime::frame_pacer::LocalFramePacer,
    pub diag: &'a mut crate::app::diagnostics::state::DiagnosticsState,
    pub screen: &'a crate::ui::game_screen::GameScreen,
    pub session: &'a crate::app::match_runtime::session::MatchSession,
    pub live_network_present: bool,
    pub sim_runtime: &'a mut crate::app::match_runtime::sim_host::SimHost,
    pub match_diagnostics: &'a mut crate::app::match_diagnostics::MatchDiagnosticsState,
    pub scenario_exit_or_outcome: bool,
    pub frame_stopped: bool,
    pub sandbox_full_visibility: &'a mut bool,
    pub debug_pause: &'a mut bool,
    pub other_paused: bool,
}

/// Runs outside tick admission so a paused game can answer a telemetry control
/// request. `DebugSessionContext` and steady-frame `sandbox_full_visibility`
/// are owned solely by `app::cheat_panel_runtime::service` (which runs right
/// before this). Steady idle frames perform zero `write_sim` calls.
pub fn service(ctx: &mut DebugToolsContext<'_>) {
    if ctx.sim_runtime.is_lent() || ctx.sim_runtime.has_pending_job_result() {
        return;
    }
    let _ = (ctx.screen, ctx.scenario_exit_or_outcome);
    let (trainer_ready, event_logging) =
        ctx.sim_runtime
            .runtime()
            .map_or((false, false), |runtime| {
                (
                    runtime.simulation.trainer_available(),
                    runtime.simulation.debug_event_logging(),
                )
            });
    if event_logging && let Some(runtime) = ctx.sim_runtime.write_sim(SimWrite::Debug) {
        runtime.simulation.set_debug_event_logging(true);
    }
    // Expose HTTP telemetry debug controls only when telemetry itself is active
    // (never merely because `SkirmishCheats` is ticked for the in-game panel).
    let telemetry_allowed = ctx.diag.telemetry_active() && trainer_ready;
    let epoch = ctx.diag.debug_session.epoch();
    let commands = if let Some(server) = ctx.diag.telemetry_server.as_ref() {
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
        apply(ctx, command);
    }
    if ctx.match_diagnostics.take_toggle_reveal() {
        #[cfg(feature = "telemetry-dashboard")]
        let spectator = ctx.diag.map_view.is_active();
        #[cfg(not(feature = "telemetry-dashboard"))]
        let spectator = false;
        toggle_reveal_with_spectator(
            ctx.session,
            ctx.live_network_present,
            ctx.sim_runtime,
            ctx.match_diagnostics,
            ctx.frame_stopped,
            ctx.sandbox_full_visibility,
            spectator,
        );
    }
}

fn close_unmodified_recording(
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    match_diagnostics: &mut crate::app::match_diagnostics::MatchDiagnosticsState,
    frame_stopped: bool,
) {
    if sim_runtime
        .runtime()
        .is_some_and(|runtime| !runtime.simulation.trainer_modified())
    {
        crate::app::match_runtime::sim_tick::close_home_replay_segment_for_new_timeline(
            sim_runtime,
            match_diagnostics,
            frame_stopped,
        );
    }
}

fn set_flags(
    session: &crate::app::match_runtime::session::MatchSession,
    live_network_present: bool,
    sim_runtime: &mut crate::app::match_runtime::sim_host::SimHost,
    match_diagnostics: &mut crate::app::match_diagnostics::MatchDiagnosticsState,
    frame_stopped: bool,
    sandbox_full_visibility: &mut bool,
    spectator_map_view: bool,
    flags: CheatFlags,
) {
    if !sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.simulation.trainer_available())
    {
        return;
    }
    close_unmodified_recording(sim_runtime, match_diagnostics, frame_stopped);
    let Some(runtime) = sim_runtime.write_sim(SimWrite::Debug) else {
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
    if !spectator_map_view {
        *sandbox_full_visibility = reveal
            || crate::app::match_runtime::watching::whole_map_parts(
                sim_runtime,
                session,
                live_network_present,
            );
    }
}

pub fn toggle_reveal(
    session: &crate::app::match_runtime::session::MatchSession,
    live_network_present: bool,
    sim_runtime: &mut crate::app::match_runtime::sim_host::SimHost,
    match_diagnostics: &mut crate::app::match_diagnostics::MatchDiagnosticsState,
    frame_stopped: bool,
    sandbox_full_visibility: &mut bool,
) {
    toggle_reveal_with_spectator(
        session,
        live_network_present,
        sim_runtime,
        match_diagnostics,
        frame_stopped,
        sandbox_full_visibility,
        false,
    );
}

fn toggle_reveal_with_spectator(
    session: &crate::app::match_runtime::session::MatchSession,
    live_network_present: bool,
    sim_runtime: &mut crate::app::match_runtime::sim_host::SimHost,
    match_diagnostics: &mut crate::app::match_diagnostics::MatchDiagnosticsState,
    frame_stopped: bool,
    sandbox_full_visibility: &mut bool,
    spectator_map_view: bool,
) {
    if sim_runtime.is_lent() || sim_runtime.has_pending_job_result() {
        match_diagnostics.request_toggle_reveal();
        return;
    }
    let Some(runtime) = sim_runtime.runtime() else {
        return;
    };
    let mut flags = runtime.simulation.cheat_flags();
    flags.reveal_map = !flags.reveal_map;
    set_flags(
        session,
        live_network_present,
        sim_runtime,
        match_diagnostics,
        frame_stopped,
        sandbox_full_visibility,
        spectator_map_view,
        flags,
    );
}

pub fn toggle_inspector(sim_runtime: &mut crate::app::match_runtime::sim_host::SimHost) {
    if let Some(runtime) = sim_runtime.write_sim(SimWrite::Debug) {
        let enabled = !runtime.simulation.debug_event_logging();
        runtime.simulation.set_debug_event_logging(enabled);
    }
}

fn apply(ctx: &mut DebugToolsContext<'_>, command: DebugCommand) {
    use crate::app::diagnostics::state::DebugOverlay;
    use crate::app::input::dispatch;
    match command {
        DebugCommand::SetCheats { flags } => {
            #[cfg(feature = "telemetry-dashboard")]
            let spectator = ctx.diag.map_view.is_active();
            #[cfg(not(feature = "telemetry-dashboard"))]
            let spectator = false;
            set_flags(
                ctx.session,
                ctx.live_network_present,
                ctx.sim_runtime,
                ctx.match_diagnostics,
                ctx.frame_stopped,
                ctx.sandbox_full_visibility,
                spectator,
                flags,
            )
        }
        DebugCommand::CheatAction { action } => {
            close_unmodified_recording(ctx.sim_runtime, ctx.match_diagnostics, ctx.frame_stopped);
            if let Some(runtime) = ctx.sim_runtime.write_sim(SimWrite::Debug) {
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
                dispatch::toggle_debug_overlay(&mut ctx.diag.overlays, DebugOverlay::TerrainCosts)
            }
            DebugSwitch::Heightmap => {
                dispatch::toggle_debug_overlay(&mut ctx.diag.overlays, DebugOverlay::Heightmap)
            }
            DebugSwitch::CellGrid => {
                dispatch::toggle_debug_overlay(&mut ctx.diag.overlays, DebugOverlay::CellGrid)
            }
            DebugSwitch::FootPath => {
                dispatch::toggle_debug_overlay(&mut ctx.diag.overlays, DebugOverlay::FootPath)
            }
            DebugSwitch::DebugPause => dispatch::toggle_debug_pause_flags(
                ctx.frame_pacer,
                ctx.debug_pause,
                ctx.other_paused,
            ),
            DebugSwitch::UnitInspector => toggle_inspector(ctx.sim_runtime),
        },
        DebugCommand::CycleSpeedType { forward } => {
            dispatch::cycle_terrain_cost_speed_type(
                &mut ctx.diag.overlays,
                ctx.sim_runtime,
                forward,
            );
        }
        DebugCommand::FrameStep {} => dispatch::request_debug_frame_step_if_paused(
            &mut ctx.diag.frame_step,
            *ctx.debug_pause || ctx.other_paused,
        ),
    }
}

#[cfg(all(test, tests_app_input_d_z))]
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
