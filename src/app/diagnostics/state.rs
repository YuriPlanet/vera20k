//! Process diagnostics owner (F12 `DiagnosticsState`): debug overlay toggles,
//! the frame stepper, the frame timer and the parity digest sink.
//!
//! Match-lifetime diagnostic replay lives in `app::match_diagnostics`; this
//! owner is process-scoped tooling state.

use crate::app::diagnostics::debug_overlays::DebugOverlays;
use crate::app::presentation::render::RenderPhases;
use crate::util::time::{Duration, Instant};
use std::collections::VecDeque;

const FRAME_TIMER_WINDOW: usize = 60;

/// In-game render phase spans during one observation window: their means for
/// the dashboard's report, their totals for the performance panel's Most CPU row.
///
/// The spans are wall time from `presentation::render::render_game`; this meter
/// only sums them, so a single slow frame cannot mislead the report.
#[derive(Clone, Copy, Default)]
pub(crate) struct RenderTimingMeter {
    frames: u32,
    sums: [Duration; RenderPhases::COUNT],
}

impl RenderTimingMeter {
    /// Fold one finished render into the totals.
    pub(crate) fn record(&mut self, phases: RenderPhases) {
        self.frames = self.frames.saturating_add(1);
        for (sum, span) in self.sums.iter_mut().zip(phases.spans()) {
            *sum += span;
        }
    }

    /// Each phase's summed span, in `RenderPhases::spans` order.
    pub(crate) fn totals(&self) -> [Duration; RenderPhases::COUNT] {
        self.sums
    }

    /// Mean span of each phase in milliseconds, or `None` before the first
    /// render. Order matches `RenderPhases::spans`.
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) fn mean_ms(&self) -> Option<[f32; RenderPhases::COUNT]> {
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
    pub(crate) fn report(&self) -> Option<crate::sim::telemetry::RenderTimingReport> {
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
pub(crate) struct FrameTimer {
    samples: VecDeque<Duration>,
    last_tick: Option<Instant>,
}

impl FrameTimer {
    pub(crate) fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(FRAME_TIMER_WINDOW),
            last_tick: None,
        }
    }

    /// Record one frame boundary. Call from the top of `render_frame`.
    pub(crate) fn sample(&mut self, now: Instant) {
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
    pub(crate) fn fps(&self) -> f32 {
        let ms = self.frame_ms_mean();
        if ms > 0.0 { 1000.0 / ms } else { 0.0 }
    }

    /// Mean frame time in milliseconds over the current window, or 0
    /// if no samples have been recorded yet.
    pub(crate) fn frame_ms_mean(&self) -> f32 {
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
pub(crate) struct DebugFrameStep {
    requested: bool,
}

impl DebugFrameStep {
    /// Ask for one tick; the caller asks only while the game is paused.
    #[cfg(feature = "dev-overlays")]
    pub(crate) fn request(&mut self) {
        self.requested = true;
    }

    /// Whether a step waits for its wall-clock pass. Online pacing and the
    /// render continuation stand aside while one does.
    pub(crate) fn requested(&self) -> bool {
        self.requested
    }

    /// The wall-clock pass that runs the step spends the request.
    pub(crate) fn consume(&mut self) {
        self.requested = false;
    }
}

pub(crate) struct DiagnosticsState {
    presentation_clock: PresentationClock,
    /// The debug overlay switches the dev chord and the dashboard flip.
    pub(crate) overlays: DebugOverlays,
    pub(crate) frame_step: DebugFrameStep,
    /// Optional per-tick parity digest capture (diagnostics; never perturbs
    /// the run being measured).
    parity_digest_sink: Option<crate::sim::parity_digest::ParityDigestSink>,
    /// Rolling frame-time statistics for map observation metadata.
    pub(crate) frame_timer: FrameTimer,
    /// The perf build's per-frame CSV recorder. Compiled only with `perf`.
    #[cfg(feature = "perf")]
    pub(crate) perf_recorder: crate::app::diagnostics::perf_recorder::PerfRecorder,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) process_stats: crate::app::process_stats::ProcessStatsSampler,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_server: Option<crate::app::telemetry_server::TelemetryServer>,
    /// Drains the shared audio mixer into subscribed dashboards. Lives as long
    /// as the app so a dashboard tab only has to ask once.
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) audio_pump: Option<crate::app::telemetry_audio::AudioPump>,
    /// Whole-map spectator stream. Presentation-only: it owns the tactical
    /// camera while a dashboard viewer is subscribed, and restores the
    /// player's view when that viewer leaves.
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) map_view: crate::app::telemetry_map_view::MapViewSession,
    /// The dashboard feed's cadence, render window and backfill caches.
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_publisher: crate::app::telemetry_capture::TelemetryPublisher,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_observer: crate::app::match_runtime::telemetry::ObserverSession,
    #[cfg(feature = "debug-tools")]
    pub(crate) debug_session: crate::app::debug_tools::DebugSession,
}

/// A diagnostic input policy, never a second simulation clock. The map route
/// is one-shot and exits with its capture session; normal sessions retain their
/// existing, distinct tooltip and radar wall-clock epochs.
enum PresentationClock {
    Wall,
    MapExactStep,
}

pub(crate) const MAP_PRESENTATION_CLOCK_POLICY: &str = "map-exact-step-presentation-v1";
pub(crate) const MAP_PRESENTATION_INTERVAL_MS: u64 = 22;

impl DiagnosticsState {
    pub(crate) fn new(
        parity_digest_sink: Option<crate::sim::parity_digest::ParityDigestSink>,
    ) -> Self {
        Self {
            presentation_clock: PresentationClock::Wall,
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

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) fn telemetry_active(&self) -> bool {
        self.telemetry_server
            .as_ref()
            .is_some_and(|server| server.has_clients())
    }

    /// Parity capture, if requested: write one committed frame's digest.
    /// `digest` runs only while a sink is open. A failing diagnostic must never
    /// take the game down with it, so a failed write closes the capture.
    pub(crate) fn capture_parity_digest(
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

    pub(crate) fn use_map_presentation_clock(&mut self) -> anyhow::Result<()> {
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
pub(crate) fn diagnostic_presentation_ms(
    diag: &DiagnosticsState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<u64> {
    let tick = match_state
        .sim_runtime
        .runtime()
        .map_or(0, |runtime| runtime.simulation.session().tick());
    diag.presentation_ms(tick)
}

pub(crate) fn radar_presentation_ms(
    diag: &DiagnosticsState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> u64 {
    diagnostic_presentation_ms(diag, match_state)
        .unwrap_or_else(crate::app::match_runtime::frame_pacer::wall_clock_ms)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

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
