//! Process diagnostics owner (F12 `DiagnosticsState`): debug overlay toggles,
//! the frame stepper, the frame timer and the parity digest sink.
//!
//! Match-lifetime diagnostic replay lives in `app::match_diagnostics`; this
//! owner is process-scoped tooling state.

use crate::rules::locomotor_type::SpeedType;
use crate::util::time::{Duration, Instant};
use std::collections::VecDeque;

/// A renderer-native diagnostic overlay that the Ctrl+Shift dev chord or the
/// dashboard's debug tools switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugOverlay {
    /// PathGrid walkability as the terrain-cost wash, with the selected
    /// movers' paths (P / F9).
    TerrainCosts,
    /// Terrain (blue) and overlay (yellow) cell outlines (L).
    CellGrid,
    /// Elevation, brighter = higher, bridge decks in blue (K).
    Heightmap,
    /// The selected units' remaining route as a numbered line, so the shape
    /// and the step order both read at a glance (O). Independent of the
    /// terrain-cost wash: the two answer different questions, and the route is
    /// useful with the cost grid off.
    FootPath,
}

/// Which debug overlays draw, and the SpeedType the terrain-cost wash reads.
#[derive(Default)]
pub struct DebugOverlays {
    terrain_costs: bool,
    cell_grid: bool,
    heightmap: bool,
    foot_path: bool,
    /// The SpeedType cycled to with `[` / `]`; `None` derives it from the
    /// selected unit.
    terrain_cost_speed_type: Option<SpeedType>,
}

impl DebugOverlays {
    /// Whether `overlay` draws.
    pub fn shows(&self, overlay: DebugOverlay) -> bool {
        match overlay {
            DebugOverlay::TerrainCosts => self.terrain_costs,
            DebugOverlay::CellGrid => self.cell_grid,
            DebugOverlay::Heightmap => self.heightmap,
            DebugOverlay::FootPath => self.foot_path,
        }
    }

    /// Flip `overlay` and say whether it now draws; the others keep theirs.
    /// Turning the terrain-cost wash off forgets its cycled SpeedType, so
    /// reopening it defaults back to "auto from selected unit".
    #[cfg(feature = "dev-overlays")]
    pub fn toggle(&mut self, overlay: DebugOverlay) -> bool {
        let switch = match overlay {
            DebugOverlay::TerrainCosts => &mut self.terrain_costs,
            DebugOverlay::CellGrid => &mut self.cell_grid,
            DebugOverlay::Heightmap => &mut self.heightmap,
            DebugOverlay::FootPath => &mut self.foot_path,
        };
        *switch = !*switch;
        let shown = *switch;
        if overlay == DebugOverlay::TerrainCosts && !shown {
            self.terrain_cost_speed_type = None;
        }
        shown
    }

    /// The SpeedType the terrain-cost wash shows: the one cycled to, else the
    /// selected unit's, which `selected` reads only when needed.
    pub fn terrain_cost_speed_type(
        &self,
        selected: impl FnOnce() -> SpeedType,
    ) -> SpeedType {
        self.terrain_cost_speed_type.unwrap_or_else(selected)
    }

    /// Step the terrain-cost wash's SpeedType forward or back from the one it
    /// shows and keep it until the wash turns off. Nothing while it is off.
    #[cfg(feature = "dev-overlays")]
    pub fn cycle_terrain_cost_speed_type(
        &mut self,
        forward: bool,
        selected: impl FnOnce() -> SpeedType,
    ) -> Option<SpeedType> {
        if !self.terrain_costs {
            return None;
        }
        let current = self.terrain_cost_speed_type(selected);
        let next = if forward {
            current.cycle_next()
        } else {
            current.cycle_prev()
        };
        self.terrain_cost_speed_type = Some(next);
        Some(next)
    }
}

/// Phase spans of one in-game render.
///
/// Sampled by the frame owner into the dashboard's meter and the performance panel's;
/// readers only ever see a window's totals or means, never one frame's spans.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderPhases {
    /// Capturing the presentation frame of the home world before the draw
    /// (`SimHost::ensure_frame`); zero while a lent tick keeps its own.
    pub snapshot: Duration,
    /// Phase 1's visible terrain tiles.
    pub terrain: Duration,
    /// Phase 1's Display object walk: units, infantry, buildings, debris and
    /// bullets, voxel image renders included.
    pub objects: Duration,
    /// The rest of phase 1: overlays, bridges, smudges, anims, particles,
    /// selection brackets and health bars.
    pub world: Duration,
    /// Phase 2 — pathgrid / cell grid / heightmap overlays.
    pub debug: Duration,
    /// Phase 3 — shroud ABuffer rebuild (CPU blit + upload).
    pub shroud: Duration,
    /// Phase 4 — minimap update + UI instances.
    pub ui: Duration,
    /// Phase 5 — sidebar instances.
    pub sidebar: Duration,
    /// Phase 6 — instance upload to the GPU buffer pool.
    pub upload: Duration,
    /// Combat lights and spotlights: their draw records and instance upload.
    pub lights: Duration,
    /// Effect lines and rings (lasers, bolts, trails, beams, range circles,
    /// target and airstrike lines) and ion blasts: the composites' Main
    /// draws, line rasters and their uploads.
    pub effects: Duration,
    /// Phase 7 — recording the frame's render passes, without the
    /// submissions made on the way (those are `handoff`).
    pub draw_calls: Duration,
    /// What handing frames to the driver cost this thread: the bounded
    /// mid-frame submissions, the send of the frame to the hand-off thread,
    /// and any wait for the frame before it.
    pub handoff: Duration,
    /// Prep before phase 1 and between the lights and the effects (sidebar
    /// surfaces, terrain targets) — the part no named span owns.
    pub other: Duration,
}

impl RenderPhases {
    pub const COUNT: usize = 14;

    /// The spans in declaration order, for the meter and the wire.
    pub fn spans(&self) -> [Duration; Self::COUNT] {
        [
            self.snapshot,
            self.terrain,
            self.objects,
            self.world,
            self.debug,
            self.shroud,
            self.ui,
            self.sidebar,
            self.upload,
            self.lights,
            self.effects,
            self.draw_calls,
            self.handoff,
            self.other,
        ]
    }
}

/// Names of the render phases, in the same order as [`RenderPhases::spans`].
/// The perf recorder uses these as CSV column names.
#[cfg(feature = "perf")]
pub const RENDER_PHASE_KEYS: [&str; RenderPhases::COUNT] = [
    "snapshot",
    "terrain",
    "objects",
    "world",
    "debug",
    "shroud",
    "ui",
    "sidebar",
    "upload",
    "lights",
    "effects",
    "draw_calls",
    "handoff",
    "other",
];

#[cfg(feature = "telemetry-dashboard")]
const TELEMETRY_PUBLISH_INTERVAL: Duration = Duration::from_millis(100);

/// The one-shot backfill a dashboard publish owes its clients.
#[cfg(feature = "telemetry-dashboard")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TelemetryBackfill {
    /// A client attached since the last publish: the whole-match timeline and
    /// the elevation grid.
    HistoryAndTerrain,
    /// The world was replaced under an attached client: the elevation grid.
    Terrain,
}

/// What the dashboard feed keeps between publishes: the publish cadence, the
/// open observation window's render phases and the last report with samples,
/// and the one-shot backfill's attach generation and elevation grid.
#[cfg(feature = "telemetry-dashboard")]
pub struct TelemetryPublisher {
    render_window: RenderTimingMeter,
    last_render_report: Option<crate::sim::telemetry::RenderTimingReport>,
    last_publish: Option<Instant>,
    history_generation: u64,
    terrain: Option<crate::sim::telemetry::TerrainGrid>,
    terrain_dirty: bool,
}

#[cfg(feature = "telemetry-dashboard")]
impl Default for TelemetryPublisher {
    fn default() -> Self {
        Self {
            render_window: RenderTimingMeter::default(),
            last_render_report: None,
            last_publish: None,
            history_generation: 0,
            terrain: None,
            terrain_dirty: true,
        }
    }
}

#[cfg(feature = "telemetry-dashboard")]
impl TelemetryPublisher {
    /// Fold one finished in-game render into the open window.
    pub fn record_render(&mut self, phases: RenderPhases) {
        self.render_window.record(phases);
    }

    /// A report point closes the window: its render breakdown, kept as the
    /// last measured one when it has samples.
    pub fn close_report_window(
        &mut self,
    ) -> Option<crate::sim::telemetry::RenderTimingReport> {
        let report = self.render_window.report();
        if let Some(report) = report {
            self.last_render_report = Some(report);
        }
        self.render_window = RenderTimingMeter::default();
        report
    }

    pub fn render_report(
        &self,
        closed: Option<crate::sim::telemetry::RenderTimingReport>,
    ) -> Option<crate::sim::telemetry::RenderTimingReport> {
        let mut render = self.render_window.report();
        if render.as_ref().is_none_or(|report| report.frames == 0) {
            render = closed;
        }
        if render.is_none() {
            render = self.last_render_report;
        }
        render
    }

    pub fn restart_live_window(&mut self) {
        self.render_window = RenderTimingMeter::default();
        self.last_publish = None;
    }

    pub fn start_new_world(&mut self) {
        self.last_render_report = None;
        self.history_generation = 0;
        self.terrain = None;
        self.terrain_dirty = true;
    }

    pub fn publish_due(&mut self, now: Instant) -> bool {
        if self
            .last_publish
            .is_some_and(|last| now.duration_since(last) < TELEMETRY_PUBLISH_INTERVAL)
        {
            return false;
        }
        self.last_publish = Some(now);
        true
    }

    pub fn take_backfill(&mut self, attached: Option<u64>) -> Option<TelemetryBackfill> {
        let attached = attached?;
        let backfill = if attached != self.history_generation {
            self.history_generation = attached;
            TelemetryBackfill::HistoryAndTerrain
        } else if self.terrain_dirty {
            TelemetryBackfill::Terrain
        } else {
            return None;
        };
        self.terrain_dirty = false;
        Some(backfill)
    }

    pub fn terrain_grid(
        &mut self,
        build: impl FnOnce() -> Option<crate::sim::telemetry::TerrainGrid>,
    ) -> Option<crate::sim::telemetry::TerrainGrid> {
        if self.terrain.is_none() {
            self.terrain = build();
        }
        self.terrain.clone()
    }
}

/// The debug session the dashboard's requests must name. Its epoch is 0 once
/// the ids ran out, and then no session is offered.
#[cfg(feature = "debug-tools")]
pub struct DebugSession {
    epoch: u64,
}

#[cfg(feature = "debug-tools")]
impl Default for DebugSession {
    fn default() -> Self {
        Self { epoch: 1 }
    }
}

#[cfg(feature = "debug-tools")]
impl DebugSession {
    /// The current session's epoch.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Start the next session, so requests queued for the last one never
    /// apply. Epochs stay within the dashboard's safe integers.
    pub fn renew(&mut self) {
        self.epoch = self
            .epoch
            .checked_add(1)
            .filter(|epoch| *epoch <= 9_007_199_254_740_991)
            .unwrap_or(0);
    }
}

const FRAME_TIMER_WINDOW: usize = 60;

/// In-game render phase spans during one observation window: their means for
/// the dashboard's report, their totals for the performance panel's Most CPU row.
///
/// The spans are wall time from `presentation::render::render_game`; this meter
/// only sums them, so a single slow frame cannot mislead the report.
#[derive(Clone, Copy, Default)]
pub struct RenderTimingMeter {
    frames: u32,
    sums: [Duration; RenderPhases::COUNT],
}

impl RenderTimingMeter {
    /// Fold one finished render into the totals.
    pub fn record(&mut self, phases: RenderPhases) {
        self.frames = self.frames.saturating_add(1);
        for (sum, span) in self.sums.iter_mut().zip(phases.spans()) {
            *sum += span;
        }
    }

    /// Each phase's summed span, in `RenderPhases::spans` order.
    pub fn totals(&self) -> [Duration; RenderPhases::COUNT] {
        self.sums
    }

    /// Mean span of each phase in milliseconds, or `None` before the first
    /// render. Order matches `RenderPhases::spans`.
    #[cfg(feature = "telemetry-dashboard")]
    pub fn mean_ms(&self) -> Option<[f32; RenderPhases::COUNT]> {
        if self.frames == 0 {
            return None;
        }
        let frames = self.frames as f32;
        let mut means = [0.0f32; RenderPhases::COUNT];
        for (mean, sum) in means.iter_mut().zip(self.sums) {
            *mean = sum.as_secs_f32() * 1000.0 / frames;
        }
        Some(means)
    }

    /// The wire form: per-render means, or `None` before the first render.
    #[cfg(feature = "telemetry-dashboard")]
    pub fn report(&self) -> Option<crate::sim::telemetry::RenderTimingReport> {
        let means = self.mean_ms()?;
        // The wire keeps schema v31's spans: phase 1's parts sum to
        // `world_ms`, and the frame snapshot stays in `other_ms`.
        let [
            snapshot,
            terrain,
            objects,
            world,
            debug,
            shroud,
            ui,
            sidebar,
            upload,
            lights,
            effects,
            draw_calls,
            handoff,
            other,
        ] = means;
        Some(crate::sim::telemetry::RenderTimingReport {
            frames: self.frames,
            world_ms: terrain + objects + world,
            debug_ms: debug,
            shroud_ms: shroud,
            ui_ms: ui,
            sidebar_ms: sidebar,
            upload_ms: upload,
            lights_ms: lights,
            effects_ms: effects,
            draw_calls_ms: draw_calls,
            handoff_ms: handoff,
            other_ms: snapshot + other,
        })
    }
}

/// Rolling frame-time tracker. Sampled once per `render_frame`.
pub struct FrameTimer {
    samples: VecDeque<Duration>,
    last_tick: Option<Instant>,
}

impl FrameTimer {
    pub fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(FRAME_TIMER_WINDOW),
            last_tick: None,
        }
    }

    /// Record one frame boundary. Call from the top of `render_frame`.
    pub fn sample(&mut self, now: Instant) {
        if let Some(prev) = self.last_tick {
            let dt = now - prev;
            if self.samples.len() == FRAME_TIMER_WINDOW {
                self.samples.pop_front();
            }
            self.samples.push_back(dt);
        }
        self.last_tick = Some(now);
    }

    #[cfg(feature = "telemetry-dashboard")]
    pub fn fps(&self) -> f32 {
        let ms = self.frame_ms_mean();
        if ms > 0.0 { 1000.0 / ms } else { 0.0 }
    }

    /// Mean frame time in milliseconds over the current window, or 0
    /// if no samples have been recorded yet.
    pub fn frame_ms_mean(&self) -> f32 {
        if self.samples.is_empty() {
            return 0.0;
        }
        let total_ns: u128 = self.samples.iter().map(|d| d.as_nanos()).sum();
        let mean_ns: u128 = total_ns / self.samples.len() as u128;
        (mean_ns as f64 / 1_000_000.0) as f32
    }
}

impl Default for FrameTimer {
    fn default() -> Self {
        Self::new()
    }
}

/// The frame stepper: a one-shot request (Period while paused, or the
/// dashboard's frame step) to advance a single sim tick while the game is
/// paused.
#[derive(Default)]
pub struct DebugFrameStep {
    requested: bool,
}

impl DebugFrameStep {
    /// Ask for one tick; the caller asks only while the game is paused.
    #[cfg(feature = "dev-overlays")]
    pub fn request(&mut self) {
        self.requested = true;
    }

    /// Whether a step waits for its wall-clock pass. Online pacing and the
    /// render continuation stand aside while one does.
    pub fn requested(&self) -> bool {
        self.requested
    }

    /// The wall-clock pass that runs the step spends the request.
    pub fn consume(&mut self) {
        self.requested = false;
    }
}

pub struct DiagnosticsState {
    presentation_clock: PresentationClock,
    main_menu_logged: bool,
    /// The debug overlay switches the dev chord and the dashboard flip.
    pub overlays: DebugOverlays,
    pub frame_step: DebugFrameStep,
    /// Optional per-tick parity digest capture (diagnostics; never perturbs
    /// the run being measured).
    parity_digest_sink: Option<crate::sim::parity_digest::ParityDigestSink>,
    /// Rolling frame-time statistics for map observation metadata.
    pub frame_timer: FrameTimer,
    /// The perf build's per-frame CSV recorder. Compiled only with `perf`.
    #[cfg(feature = "perf")]
    pub perf_recorder: crate::app::diagnostics::perf_recorder::PerfRecorder,
    #[cfg(feature = "telemetry-dashboard")]
    pub process_stats: crate::app::process_stats::ProcessStatsSampler,
    #[cfg(feature = "telemetry-dashboard")]
    pub telemetry_server: Option<crate::app::telemetry_server::TelemetryServer>,
    /// Drains the shared audio mixer into subscribed dashboards. Lives as long
    /// as the app so a dashboard tab only has to ask once.
    #[cfg(feature = "telemetry-dashboard")]
    pub audio_pump: Option<crate::app::telemetry_audio::AudioPump>,
    /// Whole-map spectator stream. Presentation-only: it owns the tactical
    /// camera while a dashboard viewer is subscribed, and restores the
    /// player's view when that viewer leaves.
    #[cfg(feature = "telemetry-dashboard")]
    pub map_view: super::map_view::MapViewSession,
    /// The dashboard feed's cadence, render window and backfill caches.
    #[cfg(feature = "telemetry-dashboard")]
    pub telemetry_publisher: TelemetryPublisher,
    #[cfg(feature = "telemetry-dashboard")]
    pub telemetry_observer: crate::app::match_runtime::telemetry::ObserverSession,
    #[cfg(feature = "debug-tools")]
    pub debug_session: DebugSession,
}

/// A diagnostic input policy, never a second simulation clock. The map route
/// is one-shot and exits with its capture session; normal sessions retain their
/// existing, distinct tooltip and radar wall-clock epochs.
enum PresentationClock {
    Wall,
    MapExactStep,
}

pub const MAP_PRESENTATION_CLOCK_POLICY: &str = "map-exact-step-presentation-v1";
pub const MAP_PRESENTATION_INTERVAL_MS: u64 = 22;

impl DiagnosticsState {
    pub fn new(
        parity_digest_sink: Option<crate::sim::parity_digest::ParityDigestSink>,
    ) -> Self {
        Self {
            presentation_clock: PresentationClock::Wall,
            main_menu_logged: false,
            overlays: DebugOverlays::default(),
            frame_step: DebugFrameStep::default(),
            parity_digest_sink,
            frame_timer: FrameTimer::new(),
            #[cfg(feature = "perf")]
            perf_recorder: crate::app::diagnostics::perf_recorder::PerfRecorder::new(),
            #[cfg(feature = "telemetry-dashboard")]
            process_stats: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_server: None,
            #[cfg(feature = "telemetry-dashboard")]
            audio_pump: None,
            #[cfg(feature = "telemetry-dashboard")]
            map_view: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_publisher: Default::default(),
            #[cfg(feature = "telemetry-dashboard")]
            telemetry_observer: Default::default(),
            #[cfg(feature = "debug-tools")]
            debug_session: Default::default(),
        }
    }

    /// Only the first usable menu needs to wait for frame presentation.
    pub fn log_main_menu_ready(&mut self, version: &str, ready: impl FnOnce() -> bool) {
        if !self.main_menu_logged && ready() {
            self.main_menu_logged = true;
            log::info!("VERA20k {version} main menu ready");
            crate::app::startup_timing::mark("main menu ready");
        }
    }

    #[cfg(feature = "telemetry-dashboard")]
    pub fn telemetry_active(&self) -> bool {
        self.telemetry_server
            .as_ref()
            .is_some_and(|server| server.has_clients())
    }

    /// Parity capture, if requested: write one committed frame's digest.
    /// `digest` runs only while a sink is open. A failing diagnostic must never
    /// take the game down with it, so a failed write closes the capture.
    pub fn capture_parity_digest(
        &mut self,
        digest: impl FnOnce() -> crate::sim::parity_digest::ParityDigest,
    ) {
        let Some(sink) = self.parity_digest_sink.as_mut() else {
            return;
        };
        if let Err(error) = sink.write(&digest()) {
            log::error!("parity digest write failed, disabling capture: {error}");
            self.parity_digest_sink = None;
        }
    }

    pub fn use_map_presentation_clock(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(
            matches!(self.presentation_clock, PresentationClock::Wall),
            "map presentation clock already installed"
        );
        anyhow::ensure!(
            u64::from(crate::app::types::SIM_TICK_MS) == MAP_PRESENTATION_INTERVAL_MS,
            "compiled step differs from map presentation clock policy"
        );
        self.presentation_clock = PresentationClock::MapExactStep;
        Ok(())
    }

    fn presentation_ms(&self, committed_tick: u64) -> Option<u64> {
        match self.presentation_clock {
            PresentationClock::Wall => None,
            PresentationClock::MapExactStep => Some(
                committed_tick
                    .checked_mul(MAP_PRESENTATION_INTERVAL_MS)
                    .expect("bounded map observation tick overflows presentation time"),
            ),
        }
    }
}

/// Read committed simulation state on demand. Trigger announcements are
/// posted inside exact advancement, before its receipt returns to capture;
/// caching the previous draw's time would timestamp them one tick early.
pub fn diagnostic_presentation_ms(
    diag: &DiagnosticsState,
    committed_tick: u64,
) -> Option<u64> {
    diag.presentation_ms(committed_tick)
}

pub fn radar_presentation_ms(diag: &DiagnosticsState, committed_tick: u64) -> u64 {
    diagnostic_presentation_ms(diag, committed_tick)
        .unwrap_or_else(crate::app::match_runtime::frame_pacer::wall_clock_ms)
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn menu_diagnostic_waits_for_readiness_once_per_launch() {
        let mut diagnostics = DiagnosticsState::new(None);
        diagnostics.log_main_menu_ready("test", || false);
        assert!(!diagnostics.main_menu_logged);
        diagnostics.log_main_menu_ready("test", || true);
        assert!(diagnostics.main_menu_logged);
        diagnostics.log_main_menu_ready("test", || panic!("waited for another frame"));
        assert!(!DiagnosticsState::new(None).main_menu_logged);
    }

    #[test]
    fn only_explicit_map_policy_overrides_existing_clock_sources() {
        let mut diagnostics = DiagnosticsState::new(None);
        assert_eq!(diagnostics.presentation_ms(1), None);
        diagnostics.use_map_presentation_clock().unwrap();
        for (tick, expected) in [(0, 0), (1, 22), (3, 66), (100_000, 2_200_000)] {
            assert_eq!(diagnostics.presentation_ms(tick), Some(expected));
        }
        assert!(diagnostics.use_map_presentation_clock().is_err());
        assert_eq!(DiagnosticsState::new(None).presentation_ms(1), None);
    }

    #[test]
    fn committed_step_message_keeps_its_full_lifetime() {
        let mut diagnostics = DiagnosticsState::new(None);
        diagnostics.use_map_presentation_clock().unwrap();
        let mut messages = crate::ui::messages::MessageList::new(0, 0, 6, 600);
        let now = |tick| diagnostics.presentation_ms(tick).unwrap();
        messages.add_message(
            &crate::ui::messages::MessagePost {
                prefix: None,
                text: "Mission Accomplished",
                rgb: [1.0; 3],
                timeout_ms: Some(4_000),
                silent: true,
            },
            now(1),
            &|text| text.len() as i32,
        );
        assert_eq!(messages.messages()[0].deadline_ms, Some(4_022));
        // A cached pre-step timestamp would incorrectly expire at tick182.
        assert!(!messages.manage(now(182)));
        assert!(messages.manage(now(183)));
        assert!(messages.messages().is_empty());
    }

    #[test]
    fn frame_timer_two_samples_record_one_delta() {
        let mut t = FrameTimer::new();
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(16);
        t.sample(t0);
        t.sample(t1);
        let mean = t.frame_ms_mean();
        assert!((mean - 16.0).abs() < 0.5, "expected ~16ms, got {mean}");
    }
}
