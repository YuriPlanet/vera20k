//! Telemetry snapshot capture for the browser dashboard.
//!
//! Assembles the whole wire payload from live app state: the simulation-side
//! capture (`Simulation::telemetry_snapshot`) plus the app-only facts —
//! frame timing, cursor cell, walkability, selected movers' paths and miner
//! state. Per-entity event history is available only with `debug-tools`.
//!
//! The app owns diagnostic samples and log delivery; gameplay state is read-only.

use crate::app::BUILD_STAMP;
use crate::app::diagnostics::state::{
    DebugOverlay, DebugOverlays, TelemetryBackfill, TelemetryPublisher,
};
use crate::app::match_runtime::sim_host::SimWrite;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::SpeedType;
use crate::sim::movement::motion_query;
use crate::sim::telemetry::{
    DebugPanel, EntityDesc, LandRow, MinerDebug, PathStep, ProcessStats, SelectedDebug,
    SessionContext, TELEMETRY_MAX_NAME_BYTES, TelemetrySnapshot,
};
use crate::sim::world::Simulation;
use crate::util::time::Instant;

// Per-snapshot work and payload limits for the app-only detail pane.
const MAX_SELECTED: usize = 32;
const MAX_AT_CURSOR: usize = 32;
const MAX_PATH_PREVIEW: usize = 8;
const MAX_DETAIL_BYTES: usize = 256;

/// World replacement starts a new observation window without touching the world.
pub(crate) fn reset_observation(
    diag: &mut crate::app::diagnostics::state::DiagnosticsState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
) {
    #[cfg(feature = "debug-tools")]
    crate::app::debug_tools::reset_session(diag, &mut match_state.sim_runtime);
    reset_live_window(&mut diag.telemetry_publisher, match_state);
    match_state.telemetry_history.clear();
    match_state.report_history.clear();
    diag.telemetry_publisher.start_new_world();
}

/// The attach/detach boundary: the live window restarts, but the whole-match
/// history must survive it — that is exactly the time a late client needs.
fn reset_live_window(
    publisher: &mut TelemetryPublisher,
    match_state: &mut crate::app::match_runtime::state::MatchState,
) {
    match_state.telemetry_timing.clear();
    match_state.telemetry_tick_rate.clear();
    publisher.restart_live_window();
}

pub(crate) fn synchronize_observer(
    diag: &mut crate::app::diagnostics::state::DiagnosticsState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
) {
    // The observer writes the live world. A tick still on the simulation
    // thread leaves it to the pass that finds the tick back, so the draw
    // never waits for it (docs/en/sim-thread.md).
    if match_state.sim_runtime.is_lent() {
        return;
    }
    let active = diag.telemetry_active();
    let simulation = match_state
        .sim_runtime
        .write_sim(SimWrite::Debug)
        .map(|rt| &mut rt.simulation);
    if diag.telemetry_observer.synchronize(simulation, active) {
        reset_live_window(&mut diag.telemetry_publisher, match_state);
    }
}

fn session_local_owner(sim: &Simulation) -> Option<String> {
    sim.session()
        .current_house()
        .map(|owner| bounded_text(sim.house_display_name(owner), TELEMETRY_MAX_NAME_BYTES))
}

fn bounded_text(value: &str, maximum: usize) -> String {
    let mut end = value.len().min(maximum);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value[..end].to_owned()
}

/// Capture one full dashboard snapshot, or `None` when no match is running.
pub fn capture_snapshot(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &mut crate::app::diagnostics::state::DiagnosticsState,
    match_state: &crate::app::match_runtime::state::MatchState,
    screen: &crate::ui::game_screen::GameScreen,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Option<TelemetrySnapshot> {
    let runtime = match_state.sim_runtime.runtime()?;
    let mut snapshot = runtime.simulation.telemetry_snapshot();
    #[cfg(feature = "debug-tools")]
    {
        snapshot.debug_tools.session = snapshot
            .debug_tools
            .enabled
            .then_some(diag.debug_session.epoch())
            .filter(|epoch| *epoch != 0);
    }
    // House colours: the same `[Colors]` scheme map the renderer tints units
    // with, so the dashboard shows each player's real team colour instead of a
    // dashboard-invented palette.
    let schemes = &runtime.resources.rules.color_schemes;
    let house_colors = match_state.match_presentation.house_color_map();
    for house in &mut snapshot.houses {
        house.color = house_colors
            .get(&house.name)
            .map(|index| crate::rules::house_colors::house_text_rgb(schemes, *index));
        // The side's own `[Sides]` key — the index is just its position there.
        house.side_name = u8::try_from(house.side_index)
            .ok()
            .and_then(|index| {
                runtime
                    .resources
                    .rules
                    .side_name(crate::rules::ruleset::SideIdx(index))
            })
            .map(|name| bounded_text(name, TELEMETRY_MAX_NAME_BYTES));
    }
    let mut timing = match_state.telemetry_timing.summarize(
        crate::app::match_runtime::network_match::game_frame_ms(
            &platform.frame_pacer,
            match_state.live_network.as_ref(),
            &match_state.sim_runtime,
        ),
    );
    // Each rate keeps its own owner: FPS is the render loop's, tick_hz is the
    // committed-tick meter's.
    timing.fps = diag.frame_timer.fps();
    timing.tick_hz = match_state
        .telemetry_tick_rate
        .rate(crate::util::time::Instant::now());
    snapshot.timing = Some(timing);
    snapshot.network =
        match_state
            .network_quality
            .live()
            .map(|live| crate::sim::telemetry::NetworkSample {
                backlog_frames: live.backlog_frames,
                catching_up: live.catching_up,
                skipped_draws: live.skipped_draws,
                relay_slowed: live.relay_slowed,
            });
    let sim = &runtime.simulation;
    snapshot.session = Some(SessionContext {
        map_name: bounded_text(sim.session().map_name(), TELEMETRY_MAX_NAME_BYTES),
        // The app's GameMode holder, not the world's copy read a second way.
        game_mode: match_state.session_mode().as_str().to_owned(),
        game_speed: crate::sim::game_options::clamp_game_speed(
            sim.session().game_options().game_speed,
        ),
        local_owner: session_local_owner(sim),
        local_outcome: sim
            .session()
            .current_house()
            .and_then(|owner| sim.ready_outcome_for_owner(owner))
            .map(|outcome| outcome.kind),
        build_stamp: BUILD_STAMP.to_owned(),
        held: match_state.control.spectate_hold(),
        paused: match_state.control.spectate_pause(),
        world_paused: match_state.paused(),
        // InGame is the match on screen. `started` alone outlives the match:
        // the runtime is retained past the score page, so the screen is what
        // answers whether the match is still here.
        live: matches!(screen, crate::ui::game_screen::GameScreen::InGame),
    });
    snapshot.debug = Some(capture_debug(
        &diag.overlays,
        match_state,
        rules,
        &runtime.simulation,
    ));
    snapshot.process = Some(capture_process(
        renderer,
        &mut diag.process_stats,
        &match_state.match_presentation,
    ));
    // Mean per observed frame, accumulated only while a client is watching.
    // A report point closes the window, so the brief span between that reset
    // and the next frame has nothing to report; fall back to the window the
    // point just closed rather than flashing an empty report.
    let closed = match_state.report_history.latest();
    let mut profile = runtime.simulation.frame_profile().report();
    if profile.as_ref().is_none_or(|report| report.frames == 0) {
        profile = closed.as_ref().and_then(|point| point.profile);
    }
    snapshot.profile = profile;
    // Render phases are process wall time, so they come from the app's meter
    // rather than the simulation's profile.
    snapshot.render = diag
        .telemetry_publisher
        .render_report(closed.as_ref().and_then(|point| point.render));
    // The newest report-grade sample rides every publish; the whole ring goes
    // out once, with the history backfill.
    snapshot.report_point = match_state.report_history.latest();
    // Log records since the previous snapshot. Pending entries stay in the
    // bounded ring; actual evictions are reported as dropped.
    let subscribed = diag
        .telemetry_server
        .as_ref()
        .is_none_or(|server| server.has_clients());
    if subscribed && let Some(ring) = crate::util::logging::ring() {
        const MAX_PER_SNAPSHOT: usize = 64;
        let (lines, evicted) = ring.take_since_last(MAX_PER_SNAPSHOT);
        snapshot.logs = Some(crate::sim::telemetry::LogBatch {
            dropped: evicted,
            lines: lines
                .into_iter()
                .map(|line| crate::sim::telemetry::LogRecord {
                    seq: line.seq,
                    level: line.level,
                    target: line.target,
                    message: line.message,
                    t_ms: line.t_ms,
                })
                .collect(),
        });
    }
    Some(snapshot)
}

/// Process-level resources for the dashboard: the OS counters, plus the
/// adapter identity and the palette-index texture pages this process keeps
/// resident. Pure observation — nothing here touches simulation state.
fn capture_process(
    renderer: &crate::app::renderer_state::RendererState,
    process_stats: &mut crate::app::process_stats::ProcessStatsSampler,
    presentation: &crate::app::presentation::state::MatchPresentationState,
) -> ProcessStats {
    let mut stats = process_stats.sample();
    stats.gpu_adapter = Some(bounded_text(
        &renderer.gpu.capture_adapter_observation().name,
        MAX_DETAIL_BYTES,
    ));
    stats.gpu_texture_mb = resident_texture_mib(presentation);
    stats
}

/// The dashboard counts one byte per atlas pixel, including free space
/// on each page. This is the indexed texture budget in MiB, excluding
/// auxiliary textures, driver overhead and extra channels on RGBA pages.
fn resident_texture_mib(
    presentation: &crate::app::presentation::state::MatchPresentationState,
) -> f64 {
    let atlases = presentation.atlases();
    let sprites = atlases
        .sprite_atlas()
        .map(|atlas| atlas.pages())
        .unwrap_or_default();
    let units = atlases
        .unit_atlas()
        .map(|atlas| atlas.pages())
        .unwrap_or_default();
    let pixels: u64 = sprites
        .iter()
        .chain(units)
        .map(|page| u64::from(page.width) * u64::from(page.height))
        .sum();
    pixels as f64 / (1024.0 * 1024.0)
}

/// Release a pre-match hold when the dashboard presses "start".
///
/// The request is a latch on the server, so this is the only place it is
/// consumed. A start that arrives with no hold (the usual auto-starting
/// match) is dropped rather than acted on: the dashboard's button must never
/// change a match that is already running.
pub(crate) fn service_match_start(state: &mut crate::app::state::AppState) {
    let requested = state
        .diag
        .telemetry_server
        .as_ref()
        .is_some_and(crate::app::telemetry_server::TelemetryServer::take_match_start);
    if !requested {
        return;
    }
    if !state.match_state.control.spectate_hold() {
        log::info!("Dashboard start ignored: the match is not held");
        return;
    }
    state.match_state.control.set_spectate_hold(false);
    // The held span must not buy a catch-up frame or a burst of ticks.
    state.platform.frame_pacer.reset_for_immediate_frame();
    state.platform.window.request_redraw();
    log::info!("Spectator start: the held match is running from tick zero");
}

/// Apply a dashboard's pause or resume request.
///
/// This is the same pause the game's own menu takes: the simulation, the
/// credit clock and the audio pump all read [`MatchState::local_paused`], and
/// the picture keeps being streamed so the dashboard shows the frozen frame
/// instead of a stalled canvas. A request against a match that never got
/// started is dropped — pausing a held match cannot tell "waiting for start"
/// from "paused", and the console's start button is the control there.
pub(crate) fn service_match_pause(state: &mut crate::app::state::AppState) {
    let Some(pause) = state
        .diag
        .telemetry_server
        .as_ref()
        .and_then(crate::app::telemetry_server::TelemetryServer::take_match_pause)
    else {
        return;
    };
    if state.match_state.control.spectate_hold() {
        log::info!("Dashboard pause ignored: the match is still waiting to start");
        return;
    }
    if state.match_state.control.spectate_pause() == pause {
        return;
    }
    state.match_state.control.set_spectate_pause(pause);
    // Neither edge may buy a catch-up frame or a burst of ticks on resume.
    state.platform.frame_pacer.reset_for_immediate_frame();
    state.platform.window.request_redraw();
    log::info!(
        "Dashboard {}: the match {}",
        if pause { "pause" } else { "resume" },
        if state.match_state.paused() {
            "is paused"
        } else {
            "is running"
        }
    );
}

/// End the match a dashboard asked to end.
///
/// This is the outcome the game's own Abort box resolves to when its Leave
/// button is confirmed ([`crate::ui::pause_menu::ModalOutcome::LeaveMatch`]):
/// the result is staged, the score page follows, and the shell is where the
/// operator lands. The console confirms before it sends, so the box is not
/// opened again here.
pub(crate) fn service_match_end(state: &mut crate::app::state::AppState) {
    let requested = state
        .diag
        .telemetry_server
        .as_ref()
        .is_some_and(crate::app::telemetry_server::TelemetryServer::take_match_end);
    if !requested {
        return;
    }
    if state.match_state.sim_runtime.runtime().is_none() {
        log::info!("Dashboard end ignored: no match is loaded");
        return;
    }
    log::info!("Dashboard end: leaving the match through the Abort outcome");
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    crate::app::App::apply_in_game_modal_outcome(
        &mut state.platform,
        &state.config,
        &state.renderer,
        &state.diag,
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
        crate::ui::pause_menu::ModalOutcome::LeaveMatch { destruct: false },
    );
}

/// Render-loop cadence also publishes paused worlds. No snapshot work or
/// process queries occur without an authenticated subscriber.
pub fn publish_if_due(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &mut crate::app::diagnostics::state::DiagnosticsState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    screen: &crate::ui::game_screen::GameScreen,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
) {
    synchronize_observer(diag, match_state);
    if !diag.telemetry_observer.active() {
        return;
    }
    if !diag.telemetry_publisher.publish_due(Instant::now()) {
        return;
    }
    let Some(mut snapshot) = capture_snapshot(
        platform,
        renderer,
        diag,
        match_state,
        screen,
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
    ) else {
        return;
    };
    let attached = diag
        .telemetry_server
        .as_ref()
        .map(crate::app::telemetry_server::TelemetryServer::attach_generation);
    if let Some(backfill) = diag.telemetry_publisher.take_backfill(attached) {
        if backfill == TelemetryBackfill::HistoryAndTerrain {
            snapshot.history = Some(match_state.telemetry_history.samples());
            snapshot.report_points = Some(match_state.report_history.points());
        }
        snapshot.terrain = diag.telemetry_publisher.terrain_grid(|| {
            match_state
                .sim_runtime
                .runtime()
                .and_then(|runtime| build_terrain_grid(&runtime.simulation))
        });
    }
    match serde_json::to_string(&snapshot) {
        Ok(json) => {
            if let Some(server) = diag.telemetry_server.as_ref() {
                server.publish(json);
            }
        }
        Err(error) => log::warn!("telemetry publish failed: {error}"),
    }
}

/// Encode the app's elevation grid for the dashboard, or `None` when no map is
/// loaded. Row-major, two lowercase hex digits per cell, for each of the four
/// per-cell grids `TerrainGrid` carries: ground levels, land types, ramp slope
/// types and bridge deck rises. The dashboard samples the resolved ground and
/// the span's shared deck. The caller treats the result as static for a
/// loaded map, so the caller caches the result; it is rebuilt only after a
/// world replacement.
fn build_terrain_grid(sim: &Simulation) -> Option<crate::sim::telemetry::TerrainGrid> {
    encode_terrain_grid(
        sim.session().map_width(),
        sim.session().map_height(),
        sim.resolved_terrain(),
    )
}

fn encode_terrain_grid(
    width: u16,
    height: u16,
    cells: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<crate::sim::telemetry::TerrainGrid> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    if width == 0 || height == 0 {
        return None;
    }
    let stride = usize::from(width) * usize::from(height);
    let mut levels = String::with_capacity(stride * 2);
    let mut land_types = String::with_capacity(stride * 2);
    let mut slope_types = String::with_capacity(stride * 2);
    let mut deck_rises = String::with_capacity(stride * 2);
    let hex = |out: &mut String, value: u8| {
        out.push(HEX[usize::from(value >> 4)] as char);
        out.push(HEX[usize::from(value & 0x0f)] as char);
    };
    for ry in 0..height {
        for rx in 0..width {
            let cell = cells.and_then(|grid| grid.cell(rx, ry));
            // Without a resolved cell (no terrain yet) the level stays flat.
            let level = cell.map_or(0, |cell| cell.level);
            let deck = cells
                .and_then(|grid| grid.corrected_high_bridge_deck_level((rx, ry)))
                .or_else(|| {
                    cell.and_then(|cell| cell.high_bridge_deck_level())
                        .map(|deck| i16::from(deck as i8))
                });
            let deck_rise = deck.map_or(0, |deck| {
                (deck - i16::from(level as i8)).clamp(0, i16::from(u8::MAX)) as u8
            });
            hex(&mut levels, level);
            hex(&mut land_types, cell.map_or(0, |cell| cell.land_type));
            hex(&mut slope_types, cell.map_or(0, |cell| cell.slope_type));
            hex(&mut deck_rises, deck_rise);
        }
    }
    Some(crate::sim::telemetry::TerrainGrid {
        width,
        height,
        levels,
        land_types,
        slope_types,
        deck_rises,
    })
}

/// The egui Terrain Debug panel's data, read from live cursor and selection.
fn capture_debug(
    overlays: &DebugOverlays,
    match_state: &crate::app::match_runtime::state::MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    sim: &Simulation,
) -> DebugPanel {
    let (cursor_rx, cursor_ry) = crate::app::input::camera::screen_point_to_world_cell(
        &match_state.input,
        &match_state.sim_runtime,
        match_state.input.cursor_x(),
        match_state.input.cursor_y(),
    );
    let path_grid = sim.path_grid();
    let active_speed_type = crate::app::diagnostics::debug_overlays::resolve_debug_speed_type(
        overlays,
        &match_state.sim_runtime,
    );

    let cursor_elevation = match_state
        .resolved_terrain()
        .and_then(|terrain| terrain.cell(cursor_rx, cursor_ry))
        .map_or(0, |cell| cell.level);
    let cursor_walkable = path_grid.map(|grid| grid.is_walkable(cursor_rx, cursor_ry));

    let land_rows = sim
        .resolved_terrain()
        .and_then(|terrain| terrain.cell(cursor_rx, cursor_ry))
        .map(|cell| {
            [
                (SpeedType::Foot, "Foot"),
                (SpeedType::Track, "Track"),
                (SpeedType::Wheel, "Wheel"),
                (SpeedType::Float, "Float"),
                (SpeedType::Amphibious, "Amphibious"),
            ]
            .into_iter()
            .map(|(speed_type, name)| LandRow {
                speed_type: name.to_string(),
                cost: crate::app::diagnostics::debug_overlays::land_row(cell, speed_type),
            })
            .collect()
        })
        .unwrap_or_default();

    let mut entities_at_cursor: Vec<EntityDesc> = Vec::new();
    let mut footprint: Option<String> = None;
    for (_, entity, core) in sim.entities().iter_with_core() {
        if entity.position.rx() != cursor_rx || entity.position.ry() != cursor_ry {
            continue;
        }
        if entities_at_cursor.len() == MAX_AT_CURSOR {
            break;
        }
        entities_at_cursor.push(EntityDesc {
            type_name: bounded_text(
                sim.interner().resolve(entity.type_ref()),
                TELEMETRY_MAX_NAME_BYTES,
            ),
            category: category_label(entity.category()).to_string(),
            owner: bounded_text(
                sim.house_display_name(entity.owner()),
                TELEMETRY_MAX_NAME_BYTES,
            ),
            hp: core.health().current(),
            max_hp: entity_max_hp(rules, sim, entity),
        });
    }
    if let Some(rules) = rules {
        for entity in sim.entities().values() {
            if !entity.category().is_structure() {
                continue;
            }
            let foundation = sim
                .interner()
                .object_type(entity.type_ref(), rules)
                .map(|obj| obj.foundation.clone())
                .unwrap_or_default();
            let (fw, fh) = foundation.dimensions();
            let (ex, ey) = (entity.position.rx(), entity.position.ry());
            if cursor_rx >= ex
                && u32::from(cursor_rx) < u32::from(ex) + u32::from(fw)
                && cursor_ry >= ey
                && u32::from(cursor_ry) < u32::from(ey) + u32::from(fh)
            {
                footprint = Some(format!(
                    "{} ({}) @ ({},{}) {}",
                    bounded_text(
                        sim.interner().resolve(entity.type_ref()),
                        TELEMETRY_MAX_NAME_BYTES
                    ),
                    // The typed Foundation owner carries its name through
                    // Display; the capture keeps the name it always showed.
                    bounded_text(&foundation.to_string(), TELEMETRY_MAX_NAME_BYTES),
                    ex,
                    ey,
                    bounded_text(
                        sim.house_display_name(entity.owner()),
                        TELEMETRY_MAX_NAME_BYTES
                    )
                ));
                break;
            }
        }
    }

    DebugPanel {
        cursor_cell: Some((cursor_rx, cursor_ry)),
        cursor_elevation,
        grid: path_grid.map(|grid| (grid.width(), grid.height())),
        cursor_walkable,
        land_rows,
        active_speed_type: active_speed_type.name().to_string(),
        vxl_sprites: match_state
            .match_presentation
            .atlases()
            .unit_atlas()
            .map(|atlas| u32::try_from(atlas.sprite_count()).unwrap_or(u32::MAX)),
        entities_at_cursor,
        footprint,
        selected: capture_selection(sim),
        overlays: crate::sim::telemetry::OverlayFlags {
            terrain_costs: overlays.shows(DebugOverlay::TerrainCosts),
            heightmap: overlays.shows(DebugOverlay::Heightmap),
            cell_grid: overlays.shows(DebugOverlay::CellGrid),
            fog: !match_state.control.sandbox_full_visibility(),
            foot_path: overlays.shows(DebugOverlay::FootPath),
            paused: match_state.paused(),
            #[cfg(feature = "debug-tools")]
            unit_inspector: sim.debug_event_logging(),
        },
    }
}

fn capture_selection(sim: &Simulation) -> Vec<SelectedDebug> {
    sim.entities()
        .selected_ids()
        .take(MAX_SELECTED)
        .filter_map(|id| sim.entities().get(id))
        .map(|entity| capture_selected(sim, entity, sim.path_grid()))
        .collect()
}

/// The egui panel's short category labels.
fn category_label(category: EntityCategory) -> &'static str {
    match category {
        EntityCategory::Unit => "Unit",
        EntityCategory::Infantry => "Inf",
        EntityCategory::Structure => "Bld",
        EntityCategory::Aircraft => "Air",
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::sim::combat::Health;

    #[test]
    fn terrain_capture_reports_the_fixed_deck_rise_over_a_dip() {
        use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};

        let mut terrain = test_grid(16, 16, |rx, ry| {
            let mut cell = test_flat_cell(rx, ry);
            if (rx, ry) == (8, 8) {
                cell.level = 4;
            }
            cell
        });
        terrain.apply_runtime_bridge_mark_stamp(
            BridgeFlagStamp::new((8, 8), 0, true),
            BridgeStampFamily::Nesw,
        );

        let captured = encode_terrain_grid(16, 16, Some(&terrain)).unwrap();
        let at = (9 * 16 + 8) * 2;
        assert_eq!(&captured.levels[at..at + 2], "00");
        assert_eq!(&captured.deck_rises[at..at + 2], "08");
    }

    #[test]
    fn duplicate_session_house_is_named_by_its_stored_scenario_name() {
        use crate::sim::house_state::HouseState;

        let mut sim = Simulation::with_seed(37);
        let first = sim.intern("GDI");
        let duplicate = sim.intern("\0HOUSE:1:GDI");
        sim.houses_mut_for_test()
            .register(HouseState::new(first, 0, None, true, 1000, 10));
        let mut second = HouseState::new(duplicate, 0, None, false, 1000, 10);
        second.initialize_scenario_name("GDI");
        sim.houses_mut_for_test().register(second);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(duplicate));

        assert_eq!(sim.interner().resolve(duplicate), "\0HOUSE:1:GDI");
        assert_eq!(session_local_owner(&sim).as_deref(), Some("GDI"));
    }

    #[test]
    fn selection_capture_is_bounded_and_does_not_change_the_world() {
        let mut sim = Simulation::with_seed(44);
        let owner = sim.intern("Americans");
        let kind = sim.intern(&"é<&\"".repeat(300));
        for _ in 0..MAX_SELECTED + 4 {
            let id = sim.insert_synthetic_techno_for_diagnostics(
                5,
                6,
                0,
                0,
                owner,
                Health::new(100),
                kind,
                EntityCategory::Unit,
                0,
                1,
                true,
            );
            sim.entities_mut_for_test().set_selected_for_test(id, true);
        }
        let before = crate::util::save_codec::serialize(&sim).unwrap();
        let selected = capture_selection(&sim);
        assert_eq!(selected.len(), MAX_SELECTED);
        assert!(
            selected
                .iter()
                .all(|row| row.type_name.len() <= TELEMETRY_MAX_NAME_BYTES)
        );
        assert_eq!(before, crate::util::save_codec::serialize(&sim).unwrap());
        let json = serde_json::to_value(&selected).unwrap();
        #[cfg(not(feature = "debug-tools"))]
        {
            assert!(json[0].get("events").is_none());
            assert!(json[0].get("inspector_active").is_none());
        }
        #[cfg(feature = "debug-tools")]
        {
            assert_eq!(json[0]["inspector_active"], false);
            assert_eq!(json[0]["events"], serde_json::json!([]));
        }
    }
}

/// Strength from the entity's object type, or 0 when the rules are not bound.
fn entity_max_hp(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    sim: &Simulation,
    entity: &crate::sim::game_entity::GameEntity,
) -> i32 {
    rules
        .and_then(|rules| sim.interner().object_type(entity.type_ref(), rules))
        .map_or(0, |obj| obj.strength)
}

/// One selected entity's current identity, position, path and miner state.
fn capture_selected(
    sim: &Simulation,
    entity: &crate::sim::game_entity::GameEntity,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
) -> SelectedDebug {
    let blocks_landing = sim.entities().flight_attitude(entity.stable_id()).blocks_landing();
    let moving = motion_query::is_moving(entity, blocks_landing) == Some(true);
    let (path_steps_left, path_blocked, goal, path_preview) = if moving {
        let path = entity
            .navigation
            .path_replay()
            .remaining_cells_from((entity.position.rx() as i16, entity.position.ry() as i16));
        let preview = path
            .iter()
            .take(MAX_PATH_PREVIEW)
            .enumerate()
            .map(|(index, &(px, py))| PathStep {
                cell: (px as u16, py as u16),
                walkable: path_grid.is_none_or(|grid| grid.is_walkable(px as u16, py as u16)),
                first: index == 0,
            })
            .collect();
        (
            path.len() as u32,
            entity.navigation.path_runtime().path_blocked(),
            crate::sim::movement::movement_goal_cell(entity, blocks_landing),
            preview,
        )
    } else {
        (0, false, None, Vec::new())
    };

    let miner = sim.miner(entity.stable_id()).map(|miner| {
        let stage = sim.entities().stage(entity.stable_id()).unwrap_or_default();
        let mission = sim
            .entities()
            .mission(entity.stable_id())
            .unwrap_or_default();
        MinerDebug {
            kind: format!("{:?}", miner.kind()),
            state: format!(
                "{:?}",
                entity
                    .miner_state(Some(miner), mission)
                    .unwrap_or(crate::sim::miner::MinerState::SearchOre)
            ),
            cargo: miner.cargo().len() as u32,
            capacity: u32::from(miner.capacity_bales()),
            stage: stage.value(),
            rate: stage.rate(),
            harvesting: miner.harvesting(),
            archived_ore: match entity.archive_target() {
                Some(crate::sim::combat::TargetKind::Cell(x, y)) => Some((x, y)),
                _ => None,
            },
            teleport_active: entity.teleport_state().is_some(),
        }
    });

    SelectedDebug {
        stable_id: entity.stable_id(),
        type_name: bounded_text(
            sim.interner().resolve(entity.type_ref()),
            TELEMETRY_MAX_NAME_BYTES,
        ),
        cell: (entity.position.rx(), entity.position.ry()),
        sub: (
            entity.position.sub_x().to_num::<f32>().clamp(0.0, 255.0) as u16,
            entity.position.sub_y().to_num::<f32>().clamp(0.0, 255.0) as u16,
        ),
        moving,
        path_steps_left,
        path_blocked,
        goal,
        path_preview,
        miner,
        #[cfg(feature = "debug-tools")]
        inspector_active: entity.debug_log().is_some(),
        #[cfg(feature = "debug-tools")]
        events: entity
            .debug_log()
            .map(|log| {
                log.events()
                    .iter()
                    .rev()
                    .take(64)
                    .map(|event| crate::sim::telemetry::DebugEventReport {
                        tick: event.tick,
                        text: bounded_text(&event.kind.to_string(), 512),
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}
