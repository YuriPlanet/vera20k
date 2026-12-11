//! Developer diagnostics: the black-cell report, the `dev-overlays` overlay
//! toggles, debug pause and frame step, and the Ctrl+Shift dev hotkey chord.

#[cfg(feature = "dev-overlays")]
use crate::app::AppState;
#[cfg(feature = "dev-overlays")]
use crate::app::diagnostics::state::{DebugOverlay, DebugOverlays};
#[cfg(feature = "dev-overlays")]
use crate::app::diagnostics::state::DebugFrameStep;
#[cfg(feature = "dev-overlays")]
use crate::app::match_runtime::frame_pacer::LocalFramePacer;
#[cfg(feature = "dev-overlays")]
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
#[cfg(feature = "dev-overlays")]
use crate::app::types::OrderMode;
// Only the dev chord matches on bare `KeyCode`; the retail path below keeps
// fully-qualified `winit::keyboard::KeyCode`.
#[cfg(feature = "dev-overlays")]
use winit::keyboard::KeyCode;

/// Explain every terrain cell that draws as black, and say which cause is responsible.
///
/// A cell renders black for exactly two reasons, and they need completely different
/// fixes: the vision system never revealed it, or it was revealed but its tile key is
/// missing from the atlas. Both look identical on screen, so this counts them separately
/// instead of leaving the diagnosis to guesswork.
pub(crate) fn report_black_cell_causes(match_state: &MatchState) {
    let Some(grid) = match_state.match_presentation.terrain_grid.as_ref() else {
        log::info!("Black-cell report: no terrain grid loaded");
        return;
    };

    let owner =
        crate::app::input::commands::preferred_local_owner_name(&match_state.sim_runtime).and_then(|name| {
            match_state
                .sim_runtime
                .runtime()
                .map(|rt| &rt.simulation)?
                .interner()
                .get(&name)
        });
    let fog = match (
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        owner,
    ) {
        _ if match_state.sandbox_full_visibility => None,
        (Some(sim), Some(id)) => Some((id, sim.fog())),
        _ => None,
    };

    let mut unrevealed: u32 = 0;
    let mut missing_tile: u32 = 0;
    // Checked for every cell regardless of shroud. The fog-gated count above only sees
    // cells the player has explored, so on an unexplored map it can report zero while the
    // rest of the map is full of unresolvable tiles. This one cannot be fooled that way.
    let mut missing_tile_anywhere: u32 = 0;
    let mut missing_samples: Vec<(u16, u16, u16, u8)> = Vec::new();
    let mut unrevealed_samples: Vec<(u16, u16)> = Vec::new();

    for cell in &grid.cells {
        if let Some(atlas) = match_state.match_presentation.tile_atlas.as_ref() {
            let key = crate::map::theater::TileKey {
                tile_id: cell.tile_id,
                sub_tile: cell.sub_tile,
                variant: 0,
            };
            if atlas.get_uv(key).is_none() {
                missing_tile_anywhere += 1;
            }
        }
        if let Some((id, fog_state)) = fog
            && !fog_state.is_cell_revealed(id, cell.rx, cell.ry)
        {
            unrevealed += 1;
            if unrevealed_samples.len() < 12 {
                unrevealed_samples.push((cell.rx, cell.ry));
            }
            // An unrevealed cell is never drawn, so its tile is irrelevant.
            continue;
        }
        if let Some(atlas) = match_state.match_presentation.tile_atlas.as_ref() {
            let key = crate::map::theater::TileKey {
                tile_id: cell.tile_id,
                sub_tile: cell.sub_tile,
                variant: 0,
            };
            if atlas.get_uv(key).is_none() {
                missing_tile += 1;
                if missing_samples.len() < 12 {
                    missing_samples.push((cell.rx, cell.ry, cell.tile_id, cell.sub_tile));
                }
            }
        }
    }

    log::info!(
        "Black-cell report: {} cells total | fog {} | unrevealed={} | revealed-but-no-tile={}          | no-tile-anywhere={}",
        grid.cells.len(),
        if fog.is_some() { "ON" } else { "OFF" },
        unrevealed,
        missing_tile,
        missing_tile_anywhere,
    );
    if !unrevealed_samples.is_empty() {
        log::info!("  unrevealed sample (rx,ry): {unrevealed_samples:?}");
    }
    if !missing_samples.is_empty() {
        log::info!("  no-tile sample (rx,ry,tile_id,sub_tile): {missing_samples:?}");
    }
    if unrevealed == 0 && missing_tile == 0 {
        log::info!("  no cell is black for either reason — the black must come from elsewhere");
    }
}

/// Toggle one dev-chord overlay and log its new state.
#[cfg(feature = "dev-overlays")]
pub(crate) fn toggle_debug_overlay(overlays: &mut DebugOverlays, overlay: DebugOverlay) {
    let shown = overlays.toggle(overlay);
    let (name, on) = match overlay {
        DebugOverlay::TerrainCosts => ("Debug terrain cost overlay", "ON"),
        DebugOverlay::FootPath => (
            "Debug foot-path step overlay",
            "ON (blue=route, magenta=next step, yellow=arrival)",
        ),
        DebugOverlay::CellGrid => (
            "Debug cell grid overlay",
            "ON (blue=terrain, yellow=overlay)",
        ),
        DebugOverlay::Heightmap => (
            "Debug height map overlay",
            "ON (brighter = higher elevation, blue = bridge deck)",
        ),
    };
    log::info!("{name}: {}", if shown { on } else { "OFF" });
}

#[cfg(feature = "dev-overlays")]
pub(crate) fn cycle_terrain_cost_speed_type(
    overlays: &mut DebugOverlays,
    sim_runtime: &SimHost,
    forward: bool,
) {
    if let Some(next) = overlays.cycle_terrain_cost_speed_type(forward, || {
        crate::app::diagnostics::debug_overlays::selected_speed_type(sim_runtime)
    }) {
        log::info!("Terrain cost overlay: {}", next.name());
    }
}

#[cfg(feature = "dev-overlays")]
pub(crate) fn request_debug_frame_step_if_paused(frame_step: &mut DebugFrameStep, paused: bool) {
    if paused {
        frame_step.request();
    }
}

#[cfg(feature = "dev-overlays")]
pub(crate) fn request_debug_frame_step(frame_step: &mut DebugFrameStep, match_state: &MatchState) {
    request_debug_frame_step_if_paused(frame_step, match_state.paused());
}

/// Toggle debug pause (J hotkey).
///
/// On resume, local frame admission is re-anchored so elapsed modal time
/// cannot cause a catch-up frame.
#[cfg(feature = "dev-overlays")]
pub(crate) fn toggle_debug_pause_flags(
    frame_pacer: &mut LocalFramePacer,
    debug_pause: &mut bool,
    other_paused: bool,
) {
    let was_paused = *debug_pause || other_paused;
    *debug_pause = !was_paused;
    let now_paused = *debug_pause || other_paused;
    if !now_paused {
        frame_pacer.reset_for_immediate_frame();
    }
    log::info!("Debug pause: {}", if now_paused { "ON" } else { "OFF" });
}

#[cfg(feature = "dev-overlays")]
pub(crate) fn toggle_debug_pause(frame_pacer: &mut LocalFramePacer, match_state: &mut MatchState) {
    let other_paused = match_state.paused() && !match_state.debug_pause;
    toggle_debug_pause_flags(frame_pacer, &mut match_state.debug_pause, other_paused);
}

/// Dev/debug hotkeys require Ctrl+Shift, a chord stock binds to no command.
///
/// Gated on `dev-overlays`: every arm here is a diagnostic, a sandbox cheat or
/// a developer shortcut, and none of them is reachable from the retail UI path.
#[cfg(feature = "dev-overlays")]
pub(super) fn handle_dev_hotkey_pressed(state: &mut AppState, code: winit::keyboard::KeyCode) {
    match code {
        KeyCode::KeyM => {
            crate::app::persistence::commands::quicksave(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.persistence,
                &state.settings,
                &state.audio,
                &state.diag,
                &state.process_assets,
            );
        }
        KeyCode::KeyN => {
            crate::app::persistence::commands::quickload(&state.platform, &mut state.persistence);
        }
        KeyCode::F5 => {
            // Diagnostic shortcut shares the retail browser and modal owner.
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            crate::app::App::open_saved_game_browser(
                &mut state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.persistence,
                &mut state.settings,
                crate::ui::skirmish_shell::SavedSeedMode::Load,
            );
        }
        // Interim order-mode arms until the stock click modifiers
        // (Ctrl+Shift+click attack move, beacon key) are implemented.
        KeyCode::KeyA => {
            state.match_state.input.queued_order_mode = OrderMode::AttackMove;
            log::info!("Order mode armed: AttackMove");
        }
        KeyCode::KeyB => {
            state.match_state.input.queued_order_mode = OrderMode::Move;
        }
        KeyCode::KeyL => {
            toggle_debug_overlay(&mut state.diag.overlays, DebugOverlay::CellGrid);
        }
        KeyCode::KeyK => {
            toggle_debug_overlay(&mut state.diag.overlays, DebugOverlay::Heightmap);
        }
        KeyCode::F9 | KeyCode::KeyP => {
            toggle_debug_overlay(&mut state.diag.overlays, DebugOverlay::TerrainCosts);
        }
        KeyCode::KeyO => {
            toggle_debug_overlay(&mut state.diag.overlays, DebugOverlay::FootPath);
        }
        KeyCode::BracketRight => {
            cycle_terrain_cost_speed_type(
                &mut state.diag.overlays,
                &state.match_state.sim_runtime,
                true,
            );
        }
        KeyCode::BracketLeft => {
            cycle_terrain_cost_speed_type(
                &mut state.diag.overlays,
                &state.match_state.sim_runtime,
                false,
            );
        }
        KeyCode::F10 | KeyCode::KeyV => {
            #[cfg(feature = "debug-tools")]
            {
                let live_network_present = state.match_state.live_network.is_some();
                let frame_stopped = state.match_state.frame_stopped;
                crate::app::debug_tools::toggle_reveal(
                    &state.match_state.session,
                    live_network_present,
                    &mut state.match_state.sim_runtime,
                    &mut state.match_state.match_diagnostics,
                    frame_stopped,
                    &mut state.match_state.sandbox_full_visibility,
                );
            }
            #[cfg(not(feature = "debug-tools"))]
            {
                state.match_state.sandbox_full_visibility =
                    !state.match_state.sandbox_full_visibility;
                log::info!(
                    "Fog of war: {}",
                    if state.match_state.sandbox_full_visibility {
                        "OFF (full visibility)"
                    } else {
                        "ON"
                    }
                );
            }
        }
        #[cfg(feature = "debug-tools")]
        KeyCode::KeyX => {
            crate::app::debug_tools::toggle_inspector(&mut state.match_state.sim_runtime)
        }
        KeyCode::F8 => {
            report_black_cell_causes(&state.match_state);
        }
        KeyCode::KeyJ => {
            toggle_debug_pause(&mut state.platform.frame_pacer, &mut state.match_state);
        }
        KeyCode::Period if state.match_state.paused() => {
            request_debug_frame_step(&mut state.diag.frame_step, &state.match_state);
        }
        KeyCode::Equal | KeyCode::NumpadAdd | KeyCode::Minus | KeyCode::NumpadSubtract
            if crate::app::match_runtime::sim_tick::debug_speed_allowed(
                state.match_state.session_mode(),
                state.match_state.live_network.is_some(),
            ) =>
        {
            let faster = matches!(code, KeyCode::Equal | KeyCode::NumpadAdd);
            let speed = state.platform.frame_pacer.change_debug_speed(faster);
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            let mut ctx = state.match_state.message_ctx(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                rules_source,
                &state.shell_rules,
                &state.settings,
            );
            crate::app::input::messages::post_selection_navigation_text(
                &mut ctx,
                &format!("Debug speed {speed}x"),
            );
        }
        _ => {}
    }
}
