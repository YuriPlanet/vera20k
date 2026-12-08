//! Telemetry-only split of `Simulation::fold_state`, for `sim-bench`.
//!
//! Compiled only under `unit-ai-split`. Eight clock reads per in-frame hash
//! split the two `parallel::alongside` stages of `fold_state`; active only
//! while a profiled frame (`FrameClock`) is advancing.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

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
