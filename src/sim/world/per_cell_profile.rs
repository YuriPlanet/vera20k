//! Telemetry-only split of `Simulation::per_cell_process`, for `sim-bench`.
//!
//! Compiled only under `unit-ai-split` and active only while a profiled frame
//! (`FrameClock`) is advancing. `foot_body` measures the `foot_per_cell_process`
//! arrival tail (inclusive inside the outer `unit`, `infantry`, or `foot` span);
//! `arrivals` counts `PerCellReason::Arrival` dispatches across categories, and
//! `crush_tests` counts per-occupant `crushes` checks in `unit_per_cell_process`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::util::time::Instant;

pub const SLOTS: usize = 4;
pub const UNIT: usize = 0;
pub const INFANTRY: usize = 1;
pub const FOOT: usize = 2;
pub const FOOT_BODY: usize = 3;

pub const NAMES: [&str; SLOTS] = ["unit", "infantry", "foot", "foot_body"];

static ACTIVE: AtomicBool = AtomicBool::new(false);
static NANOS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static ARRIVALS: AtomicU64 = AtomicU64::new(0);
static CRUSH_TESTS: AtomicU64 = AtomicU64::new(0);

pub struct Guard {
    slot: usize,
    started: Option<Instant>,
}

impl Guard {
    pub(crate) fn new(slot: usize) -> Self {
        debug_assert!(slot < SLOTS);
        let started = ACTIVE.load(Ordering::Relaxed).then(Instant::now);
        Self { slot, started }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let (Some(started), Some(counter)) = (self.started, NANOS.get(self.slot)) {
            counter.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        }
    }
}

pub(crate) fn set_active(active: bool) {
    ACTIVE.store(active, Ordering::Relaxed);
}

pub fn reset() {
    for counter in &NANOS {
        counter.store(0, Ordering::Relaxed);
    }
    ARRIVALS.store(0, Ordering::Relaxed);
    CRUSH_TESTS.store(0, Ordering::Relaxed);
}

pub(crate) fn count_arrival() {
    if ACTIVE.load(Ordering::Relaxed) {
        ARRIVALS.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn count_crush_test() {
    if ACTIVE.load(Ordering::Relaxed) {
        CRUSH_TESTS.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn counters() -> (u64, u64) {
    (
        ARRIVALS.load(Ordering::Relaxed),
        CRUSH_TESTS.load(Ordering::Relaxed),
    )
}

pub fn read() -> [u64; SLOTS] {
    std::array::from_fn(|slot| NANOS[slot].load(Ordering::Relaxed))
}
