//! Telemetry-only split of serial per-object AI dispatches, for `sim-bench`.
//!
//! Compiled only under `unit-ai-split` and active only while a profiled frame
//! (`FrameClock`) is advancing. `visit` measures serial
//! `Simulation::object_ai_visit_one_with_effects` calls (inclusive of `classify`
//! and sub-areas; parallel Phase 1/4a/4b batches run outside it).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::util::time::Instant;

pub const SLOTS: usize = 2;
pub const VISIT: usize = 0;
pub const CLASSIFY: usize = 1;

pub const NAMES: [&str; SLOTS] = ["visit", "classify"];

static ACTIVE: AtomicBool = AtomicBool::new(false);
static NANOS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];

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
}

pub fn read() -> [u64; SLOTS] {
    std::array::from_fn(|slot| NANOS[slot].load(Ordering::Relaxed))
}
