//! Telemetry-only split of `Simulation::state_hash`, for `sim-bench`.
//!
//! Compiled only under `unit-ai-split`; active only while a profiled frame
//! (`FrameClock`) is advancing. `jobs` and `fog_planes` add up the time of
//! each leaf of the hash's digest tree on whichever thread ran it: the fog
//! grids apart, everything else but the entities together. `tree` is the
//! wall time of the call that runs the leaves and the entity digests, and
//! `compose` the wall time of folding the parts from them afterwards.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::util::time::Instant;

pub const SLOTS: usize = 4;
pub const JOBS: usize = 0;
pub const FOG_PLANES: usize = 1;
pub const TREE: usize = 2;
pub const COMPOSE: usize = 3;

pub const NAMES: [&str; SLOTS] = ["jobs", "fog_planes", "tree", "compose"];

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
