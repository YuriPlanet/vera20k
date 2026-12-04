//! Horizon match scoring. Render and simulation timings are wall times; the
//! platform thread sampler reports CPU time separately.
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WARMUP: u32 = 1_000;
const SCORE_TICKS: u32 = 8_000;
const OVERFLOW_MS: usize = 250;

#[derive(Clone, Copy, Default)]
struct Span {
    count: u64,
    micros: u64,
}

impl Span {
    fn note(&mut self, elapsed: Duration) {
        self.count += 1;
        self.micros += elapsed.as_micros() as u64;
    }

    fn mean_ms(self) -> f64 {
        self.micros as f64 / self.count.max(1) as f64 / 1_000.0
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Phase {
    InlineTick,
    WorkerTick,
    Capture,
    WorldCopy,
    Objects,
    RenderPrepare,
    Encode,
    MidSubmit,
    HandoffWait,
    Acquire,
    FinalSubmit,
    Present,
}

const PHASES: &[&str] = &[
    "inline_tick",
    "worker_tick",
    "capture",
    "world_copy",
    "objects",
    "render_prepare",
    "encode",
    "mid_submit",
    "handoff_wait",
    "acquire",
    "final_submit",
    "present",
];

const RENDER_PHASES: &[&str] = &[
    "snapshot",
    "terrain",
    "world",
    "debug",
    "shroud",
    "ui",
    "sidebar",
    "upload",
    "lights",
    "effects",
    "other",
];

#[derive(Clone, Copy)]
pub(crate) enum RenderSubPhase {
    Snapshot,
    Terrain,
    World,
    Debug,
    Shroud,
    Ui,
    Sidebar,
    Upload,
    Lights,
    Effects,
    Other,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct BattlefieldPresent {
    pub(crate) pointer_only: bool,
    pub(crate) pointer_moved: bool,
}

struct Score {
    generation: u64,
    ticks: u32,
    start: Option<Instant>,
    end: Option<Instant>,
    next_report: Option<Instant>,
    final_reported: bool,
    stopped: bool,
    previous_present: Option<Instant>,
    presents: u64,
    pointer_only_presents: u64,
    previous_pointer_present: Option<Instant>,
    pointer_cadence: [u64; OVERFLOW_MS + 1],
    cadence: [u64; OVERFLOW_MS + 1],
    phases: [Span; PHASES.len()],
    render_subphases: [Span; RENDER_PHASES.len()],
}

impl Score {
    const fn new(generation: u64) -> Self {
        Self {
            generation,
            ticks: 0,
            start: None,
            end: None,
            next_report: None,
            final_reported: false,
            stopped: false,
            previous_present: None,
            presents: 0,
            pointer_only_presents: 0,
            previous_pointer_present: None,
            pointer_cadence: [0; OVERFLOW_MS + 1],
            cadence: [0; OVERFLOW_MS + 1],
            phases: [Span {
                count: 0,
                micros: 0,
            }; PHASES.len()],
            render_subphases: [Span {
                count: 0,
                micros: 0,
            }; RENDER_PHASES.len()],
        }
    }

    fn active(&self) -> bool {
        self.start.is_some() && self.end.is_none() && !self.stopped
    }

    fn tick(&mut self, now: Instant) {
        if self.generation == 0 || self.end.is_some() || self.stopped {
            return;
        }
        self.ticks += 1;
        if self.ticks == WARMUP {
            self.start = Some(now);
            self.next_report = Some(now);
        } else if self.ticks == WARMUP + SCORE_TICKS {
            self.end = Some(now);
        }
    }

    fn note_present(
        &mut self,
        generation: u64,
        now: Instant,
        submit: Duration,
        present: Duration,
        frame: BattlefieldPresent,
    ) {
        if self.generation != generation || !self.active() {
            return;
        }
        if frame.pointer_only {
            self.pointer_only_presents += 1;
        } else {
            self.presents += 1;
            if let Some(previous) = self.previous_present.replace(now) {
                self.cadence[cadence_bucket(now, previous)] += 1;
            }
            // Keep the battlefield score comparable to runs measured before
            // the cursor had its own presentation path.
            self.phases[Phase::FinalSubmit as usize].note(submit);
            self.phases[Phase::Present as usize].note(present);
        }
        if frame.pointer_moved
            && let Some(previous) = self.previous_pointer_present.replace(now)
        {
            let bucket = cadence_bucket(now, previous);
            // A quarter second without motion starts a fresh pointer stroke.
            if bucket < OVERFLOW_MS {
                self.pointer_cadence[bucket] += 1;
            }
        }
    }
}

fn cadence_bucket(now: Instant, previous: Instant) -> usize {
    now.saturating_duration_since(previous)
        .as_micros()
        .div_ceil(1_000)
        .min(OVERFLOW_MS as u128) as usize
}

fn percentile_ms(cadence: &[u64], percent: u64) -> Option<usize> {
    let total: u64 = cadence.iter().sum();
    let rank = (total * percent).div_ceil(100);
    if rank == 0 {
        return None;
    }
    let mut seen = 0;
    for (ms, count) in cadence.iter().enumerate() {
        seen += count;
        if seen >= rank {
            return Some(ms);
        }
    }
    None
}

static SCORE: Mutex<Score> = Mutex::new(Score::new(0));

fn score() -> std::sync::MutexGuard<'static, Score> {
    SCORE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(crate) fn match_installed() {
    poll();
    let mut score = score();
    *score = Score::new(score.generation + 1);
    log::info!(target: "switch::perf", "Match profile run={} warmup_ticks={WARMUP} score_ticks={SCORE_TICKS}", score.generation);
}

pub(crate) fn match_removed() {
    poll();
    score().stopped = true;
}

pub(crate) fn tick_committed() {
    score().tick(Instant::now());
}

pub(crate) fn note(phases: &[(Phase, Duration)]) {
    let mut score = score();
    if score.active() {
        for &(phase, elapsed) in phases {
            score.phases[phase as usize].note(elapsed);
        }
    }
}

pub(crate) fn note_render(subphases: &[(RenderSubPhase, Duration)]) {
    let mut score = score();
    if score.active() {
        for &(subphase, elapsed) in subphases {
            score.render_subphases[subphase as usize].note(elapsed);
        }
    }
}

pub(crate) fn present_generation() -> Option<u64> {
    let score = score();
    score.active().then_some(score.generation)
}

pub(crate) fn presented(
    generation: u64,
    submit: Duration,
    present: Duration,
    frame: BattlefieldPresent,
) {
    score().note_present(generation, Instant::now(), submit, present, frame);
}

pub(crate) fn name_thread(name: &std::ffi::CStr) {
    unsafe extern "C" {
        fn platform_perf_thread_name(name: *const std::ffi::c_char);
    }
    unsafe { platform_perf_thread_name(name.as_ptr()) };
}

/// Called by the existing memory monitor, with logging outside the lock.
pub(crate) fn poll() {
    let now = Instant::now();
    let (
        run,
        ticks,
        elapsed,
        final_sample,
        presents,
        pointer_only,
        percentiles,
        pointer_samples,
        pointer_percentiles,
        phases,
        render_subphases,
    ) = {
        let mut score = score();
        let Some(started) = score.start else { return };
        let final_sample = score.end.is_some();
        if score.stopped
            || score.final_reported
            || (!final_sample && score.next_report.is_some_and(|next| now < next))
        {
            return;
        }
        score.final_reported = final_sample;
        score.next_report = Some(now + Duration::from_secs(10));
        (
            score.generation,
            score.ticks - WARMUP,
            score.end.unwrap_or(now).saturating_duration_since(started),
            final_sample,
            score.presents,
            score.pointer_only_presents,
            [50, 95, 99].map(|p| percentile_ms(&score.cadence, p)),
            score.pointer_cadence.iter().sum::<u64>(),
            [50, 95, 99].map(|p| percentile_ms(&score.pointer_cadence, p)),
            score.phases,
            score.render_subphases,
        )
    };
    let percentile = |p| match p {
        None => "-".to_owned(),
        Some(OVERFLOW_MS) => ">249".to_owned(),
        Some(ms) => ms.to_string(),
    };
    let seconds = elapsed.as_secs_f64().max(0.001);
    let [p50, p95, p99] = percentiles.map(percentile);
    log::info!(target: "switch::perf",
        "Match score run={run} final={final_sample} ticks={ticks} wall_ms={:.3} presents={presents} fps={:.3} tps={:.3} p50_ms={p50} p95_ms={p95} p99_ms={p99}",
        seconds * 1_000.0, presents as f64 / seconds, ticks as f64 / seconds);
    let [pointer_p50, pointer_p95, pointer_p99] = pointer_percentiles.map(percentile);
    log::info!(target: "switch::perf",
        "Match cursor run={run} final={final_sample} battlefield_full={presents} pointer_only={pointer_only} pointer_intervals_under_250ms={pointer_samples} pointer_p50_ms={pointer_p50} pointer_p95_ms={pointer_p95} pointer_p99_ms={pointer_p99}");
    let timings = PHASES
        .iter()
        .zip(phases)
        .map(|(name, phase)| format!("{name}={}/{:.3}", phase.count, phase.mean_ms()))
        .collect::<Vec<_>>()
        .join(" ");
    log::info!(target: "switch::perf", "Match spans run={run} final={final_sample} count/mean_ms {timings}");
    let render_timings = RENDER_PHASES
        .iter()
        .zip(render_subphases)
        .map(|(name, phase)| format!("{name}={}/{:.3}", phase.count, phase.mean_ms()))
        .collect::<Vec<_>>()
        .join(" ");
    log::info!(target: "switch::perf", "Match render run={run} final={final_sample} count/mean_ms {render_timings}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_presentations_in_this_runs_scoring_interval() {
        let now = Instant::now();
        let mut score = Score::new(2);
        let full = BattlefieldPresent {
            pointer_moved: true,
            ..BattlefieldPresent::default()
        };
        let pointer = BattlefieldPresent {
            pointer_only: true,
            pointer_moved: true,
        };
        score.note_present(2, now, Duration::ZERO, Duration::ZERO, full);
        for _ in 0..WARMUP {
            score.tick(now);
        }
        score.note_present(1, now, Duration::ZERO, Duration::ZERO, pointer);
        score.note_present(2, now, Duration::ZERO, Duration::ZERO, full);
        score.note_present(
            2,
            now + Duration::from_micros(26_100),
            Duration::ZERO,
            Duration::ZERO,
            pointer,
        );
        score.note_present(
            2,
            now + Duration::from_millis(40),
            Duration::ZERO,
            Duration::ZERO,
            full,
        );
        for _ in 0..SCORE_TICKS {
            score.tick(now + Duration::from_secs(60));
        }
        score.note_present(
            2,
            now + Duration::from_secs(61),
            Duration::ZERO,
            Duration::ZERO,
            pointer,
        );
        assert_eq!(score.presents, 2);
        assert_eq!(score.pointer_only_presents, 1);
        assert_eq!(percentile_ms(&score.cadence, 95), Some(40));
        assert_eq!(percentile_ms(&score.pointer_cadence, 95), Some(27));
        assert_eq!(score.end, Some(now + Duration::from_secs(60)));
    }
}
