//! Telemetry-only split of `Simulation::fold_state`, for sim-bench.
//!
//! Compiled only under `unit-ai-split`. Ten clock reads per hash are nothing
//! next to the hash itself, and the split names which part pays.

use std::sync::atomic::{AtomicU64, Ordering};
use crate::util::time::Instant;

pub const SLOTS: usize = 4;
pub const BEFORE_FOG: usize = 0;
pub const FOG_THROUGH_PROJECTILES: usize = 1;
pub const FOG_DIGESTS: usize = 2;
pub const ENTITY_DIGESTS: usize = 3;

pub const NAMES: [&str; SLOTS] = [
    "before_fog",
    "fog_through_projectiles",
    "fog_digests",
    "entity_digests",
];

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