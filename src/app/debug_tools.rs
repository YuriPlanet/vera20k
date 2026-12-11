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

/// Narrow disjoint borrows needed to service or apply offline debug commands.
pub(crate) struct DebugToolsContext<'a> {
    pub(crate) frame_pacer: &'a mut crate::app::match_runtime::frame_pacer::LocalFramePacer,
    pub(crate) diag: &'a mut crate::app::diagnostics::state::DiagnosticsState,
    pub(crate) screen: &'a crate::ui::game_screen::GameScreen,
    pub(crate) session: &'a crate::app::match_runtime::session::MatchSession,
    pub(crate) live_network_present: bool,
    pub(crate) sim_runtime: &'a mut crate::app::match_runtime::sim_host::SimHost,
    pub(crate) match_diagnostics: &'a mut crate::app::match_diagnostics::MatchDiagnosticsState,
    pub(crate) scenario_exit_or_outcome: bool,
    pub(crate) frame_stopped: bool,
    pub(crate) sandbox_full_visibility: &'a mut bool,
    pub(crate) debug_pause: &'a mut bool,
    pub(crate) other_paused: bool,
}

/// Runs outside tick admission so a paused game can answer a control request.
pub(crate) fn service(ctx: &mut DebugToolsContext<'_>) {
    if ctx.sim_runtime.is_lent() || ctx.sim_runtime.has_pending_job_result() {
        return;
    }
    let active = ctx.diag.telemetry_active()
        && *ctx.screen == crate::ui::game_screen::GameScreen::InGame
        && !ctx.scenario_exit_or_outcome;
    let mode = ctx
        .session
        .active_mode(ctx.sim_runtime.runtime().map(|rt| rt.simulation.session()));
    let context = context(mode, active);
    let allowed = if let Some(runtime) = ctx.sim_runtime.write_sim(SimWrite::Debug) {
        runtime.simulation.set_debug_session_context(context);
        let logging = runtime.simulation.debug_event_logging();
        runtime.simulation.set_debug_event_logging(logging);
        runtime.simulation.trainer_available()
    } else {
        false
    };
    let epoch = ctx.diag.debug_session.epoch();
    let commands = if let Some(server) = ctx.diag.telemetry_server.as_ref() {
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
        apply(ctx, command);
    }
    if ctx.match_diagnostics.take_toggle_reveal() {
        toggle_reveal(
            ctx.session,
            ctx.live_network_present,
            ctx.sim_runtime,
            ctx.match_diagnostics,
            ctx.frame_stopped,
            ctx.sandbox_full_visibility,
        );
    }
    if let Some(reveal) = ctx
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
        let spectator = ctx.diag.map_view.is_active();
        #[cfg(not(feature = "telemetry-dashboard"))]
        let spectator = false;
        if !spectator {
            *ctx.sandbox_full_visibility = reveal
                || crate::app::match_runtime::watching::whole_map_parts(
                    ctx.sim_runtime,
                    ctx.session,
                    ctx.live_network_present,
                );
        }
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
    *sandbox_full_visibility = reveal
        || crate::app::match_runtime::watching::whole_map_parts(
            sim_runtime,
            session,
            live_network_present,
        );
}

pub(crate) fn toggle_reveal(
    session: &crate::app::match_runtime::session::MatchSession,
    live_network_present: bool,
    sim_runtime: &mut crate::app::match_runtime::sim_host::SimHost,
    match_diagnostics: &mut crate::app::match_diagnostics::MatchDiagnosticsState,
    frame_stopped: bool,
    sandbox_full_visibility: &mut bool,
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
        flags,
    );
}

pub(crate) fn toggle_inspector(sim_runtime: &mut crate::app::match_runtime::sim_host::SimHost) {
    if let Some(runtime) = sim_runtime.write_sim(SimWrite::Debug) {
        let enabled = !runtime.simulation.debug_event_logging();
        runtime.simulation.set_debug_event_logging(enabled);
    }
}

fn apply(ctx: &mut DebugToolsContext<'_>, command: DebugCommand) {
    use crate::app::diagnostics::state::DebugOverlay;
    use crate::app::input::dispatch;
    match command {
        DebugCommand::SetCheats { flags } => set_flags(
            ctx.session,
            ctx.live_network_present,
            ctx.sim_runtime,
            ctx.match_diagnostics,
            ctx.frame_stopped,
            ctx.sandbox_full_visibility,
            flags,
        ),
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

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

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
