//! Telemetry-only split of one per-object AI visit, for sim-bench.
//!
//! Compiled only under `unit-ai-split`, and read only by `sim-bench`: a build
//! without the feature compiles none of these clocks.

use std::sync::atomic::{AtomicU64, Ordering};
use crate::util::time::Instant;

pub const SLOTS: usize = 2;
pub const VISIT: usize = 0;
pub const CLASSIFY: usize = 1;

pub const NAMES: [&str; SLOTS] = ["visit", "classify"];

static NANOS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];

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

pub fn read() -> [u64; SLOTS] {
    std::array::from_fn(|slot| NANOS[slot].load(Ordering::Relaxed))
}