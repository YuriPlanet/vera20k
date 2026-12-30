//! Process-startup milestone timing.
//!
//! One line per milestone in `logs/ra2.log`, with elapsed milliseconds since
//! [`begin`] and since the previous mark. Startup slowness reports use these
//! to identify the phase that took the time without a profiler.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::util::time::{Duration, Instant};

struct TimingState {
    started: Option<Instant>,
    last: Option<Instant>,
    once: Vec<&'static str>,
}

impl TimingState {
    const fn new() -> Self {
        Self {
            started: None,
            last: None,
            once: Vec::new(),
        }
    }

    fn advance(&mut self, now: Instant) -> (Duration, Duration) {
        let Some(started) = self.started else {
            self.started = Some(now);
            self.last = Some(now);
            return (Duration::ZERO, Duration::ZERO);
        };
        let total = now.saturating_duration_since(started);
        let step = self
            .last
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
        self.last = Some(now);
        (total, step)
    }
}

static TIMING: Mutex<TimingState> = Mutex::new(TimingState::new());
static FIRST_FRAME_SUBMITTED: AtomicBool = AtomicBool::new(false);

fn lock() -> std::sync::MutexGuard<'static, TimingState> {
    TIMING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn emit(phase: &str, total: Duration, step: Duration) {
    log::info!(
        "Startup timing: {phase} (total {:.1} ms, step {:.1} ms)",
        total.as_secs_f64() * 1000.0,
        step.as_secs_f64() * 1000.0
    );
}

/// Start a fresh timeline at the process's desktop/Android entry point.
pub fn begin() {
    let now = Instant::now();
    FIRST_FRAME_SUBMITTED.store(false, Ordering::Relaxed);
    let (total, step) = {
        let mut state = lock();
        state.started = Some(now);
        state.last = Some(now);
        state.once.clear();
        (Duration::ZERO, Duration::ZERO)
    };
    crate::util::crash::breadcrumb_stage("startup", "begin", 0);
    emit("process entry", total, step);
}

/// Record a startup milestone since [`begin`].
pub fn mark(phase: &str) {
    let now = Instant::now();
    let (total, step) = lock().advance(now);
    crate::util::crash::breadcrumb_stage("startup", phase, 0);
    emit(phase, total, step);
}

/// Record the first frame handed to the presenter from the ordinary frame loop.
///
/// Called on every presented frame; the atomic keeps the per-frame path free of
/// the timing mutex.
pub fn first_frame_submitted() {
    if FIRST_FRAME_SUBMITTED.load(Ordering::Relaxed) {
        return;
    }
    if FIRST_FRAME_SUBMITTED.swap(true, Ordering::Relaxed) {
        return;
    }
    mark("first frame submitted");
}

/// Record a startup milestone only the first time this run reaches it.
pub fn mark_once(phase: &'static str) {
    let mut state = lock();
    if state.once.contains(&phase) {
        return;
    }
    state.once.push(phase);
    let (total, step) = state.advance(Instant::now());
    drop(state);
    crate::util::crash::breadcrumb_stage("startup", phase, 0);
    emit(phase, total, step);
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn marks_measure_total_and_step_time() {
        let start = Instant::now();
        let mut state = TimingState::new();
        assert_eq!(
            state.advance(start),
            (Duration::ZERO, Duration::ZERO),
            "the first mark anchors the timeline"
        );
        assert_eq!(
            state.advance(start + Duration::from_millis(25)),
            (Duration::from_millis(25), Duration::from_millis(25))
        );
        assert_eq!(
            state.advance(start + Duration::from_millis(60)),
            (Duration::from_millis(60), Duration::from_millis(35))
        );
    }
}
