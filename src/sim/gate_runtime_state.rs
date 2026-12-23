//! State that `gate_runtime` owns.

use crate::sim::mission::MissionTimer;
use std::hash::{Hash, Hasher};

/// Stable-open hold timer (+604), distinct from Door+350 and dispatch+C8.
/// Every Gate seed writes duration+60C and nominal+610 to the same value;
/// subsequent reads leave both untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildingGateRuntime {
    hold_timer: MissionTimer,
}

impl Default for BuildingGateRuntime {
    fn default() -> Self {
        Self::at_frame(0)
    }
}

impl BuildingGateRuntime {
    /// `hold_timer`.
    pub fn hold_timer(&self) -> MissionTimer {
        self.hold_timer
    }

    /// Gate seeds arm the stable-open hold (`+0x604`) for `ticks`.
    pub fn hold(&mut self, now: u32, ticks: u32) {
        self.hold_timer.arm(now, ticks);
    }

    /// Building constructor43B7CB..43B7DD anchors +604 at construction.
    pub fn at_frame(frame: u32) -> Self {
        Self {
            hold_timer: MissionTimer::armed(frame, 0),
        }
    }

    pub fn hash_state(self, hasher: &mut impl Hasher) {
        self.hold_timer.duration().hash(hasher);
        self.hold_timer.start_frame().hash(hasher);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl BuildingGateRuntime {
    /// A fixture's hold, armed at `start` for `duration` frames.
    pub fn held_for_test(start: u32, duration: u32) -> Self {
        Self {
            hold_timer: MissionTimer::armed(start, duration),
        }
    }

    /// Move the hold's anchor `frames` on, as a fixture's write.
    pub fn shift_hold_start_for_test(&mut self, frames: u32) {
        let start = self.hold_timer.start_frame().wrapping_add(frames);
        self.hold_timer.set_start_frame_for_test(start);
    }
}
