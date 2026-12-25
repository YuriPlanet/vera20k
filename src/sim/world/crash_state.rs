//! The crash latch an aircraft or jumpjet carries while it falls, which
//! `world::crash` advances.

/// `FootClass+0x425`, the crash latch, and `+0x426`, the latch as the
/// previous `FootClass::AI` saw it (whose rising edge plays the crash voice
/// and sound, `0x004DACDD..0x004DADC2`). The constructor clears both
/// (`0x006F2FF9`). A crashing object is alive (Object+90) with Health 0 (a
/// dropped one keeps its Health) and falls under its locomotor until the
/// impact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CrashLatch {
    crashing: bool,
    seen: bool,
}

impl CrashLatch {
    /// `FootClass::AI` copies the latch into `+0x426` after the crash edge
    /// (`0x004DACDD..0x004DADC2`), in `world::crash`.
    pub fn observe(&mut self) {
        self.seen = self.crashing;
    }

    /// `FootClass+0x425`: the object is crashing.
    pub const fn is_crashing(self) -> bool {
        self.crashing
    }

    /// `FootClass+0x426`: the latch as the previous `FootClass::AI` saw it.
    pub const fn seen(self) -> bool {
        self.seen
    }

    /// Whether `Simulation::crash_edge_sounds` has an unobserved transition
    /// to emit or latch this frame.
    pub const fn sound_edge_pending(self) -> bool {
        self.crashing != self.seen
    }

    /// Raise the latch: `FootClass::Crash @ 0x004DEBB0` (`0x004DEC7F`,
    /// `Simulation::foot_crash`) and a Magnetron dropping an airborne
    /// object (`0x0070FF25`, `sim::locomotor_lift`).
    pub fn raise(&mut self) {
        self.crashing = true;
    }

    /// Lower the latch: a Jumpjet Descend touchdown (`0x0054CA12`).
    pub fn lower(&mut self) {
        self.crashing = false;
    }

    /// Install a fixture's latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_crashing_for_test(&mut self, crashing: bool) {
        self.crashing = crashing;
    }
}
