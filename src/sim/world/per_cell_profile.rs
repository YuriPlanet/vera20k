//! Telemetry-only split of the per-cell arrival process, for sim-bench.
//!
//! Compiled only under `unit-ai-split`. The counters say how often the hot
//! calls ran, so a split reading can be turned into a cost per call.

use std::sync::atomic::{AtomicU64, Ordering};
use crate::util::time::Instant;

pub const SLOTS: usize = 4;
pub const UNIT: usize = 0;
pub const INFANTRY: usize = 1;
pub const FOOT: usize = 2;
pub const FOOT_BODY: usize = 3;

pub const NAMES: [&str; SLOTS] = [
    "unit",
    "infantry",
    "foot",
    "foot_body",
];

static NANOS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static ARRIVALS: AtomicU64 = AtomicU64::new(0);
static CRUSH_TESTS: AtomicU64 = AtomicU64::new(0);

pub struct Guard {
    slot: usize,
    started: Instant,
}

impl Guard {
    pub fn new(slot: usize) -> Self {
        Self {
            slot,
            started: Instant::now(),
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        NANOS[self.slot].fetch_add(self.started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
}

pub fn count_arrival() {
    ARRIVALS.fetch_add(1, Ordering::Relaxed);
}

pub fn count_crush_test() {
    CRUSH_TESTS.fetch_add(1, Ordering::Relaxed);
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