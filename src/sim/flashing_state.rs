//! Per-entity flash countdown component state (`Flashing`).

/// Signed per-entity flash countdown. Each writer's value is kept with all its
/// bits; presentation reads its phase bit directly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Flashing {
    frames: i32,
}

impl Flashing {
    /// The countdown's remaining frames.
    pub fn frames(&self) -> i32 {
        self.frames
    }

    /// Bit 1 of the countdown: the phase in which the object draws flashed.
    pub fn flashed(&self) -> bool {
        self.frames & 2 != 0
    }

    /// Seed the countdown.
    pub fn start(&mut self, frames: i32) {
        self.frames = frames;
    }

    /// Whether [`Self::tick`] counts: any nonzero countdown.
    pub fn counting(&self) -> bool {
        self.frames != 0
    }

    /// Decrement any nonzero signed countdown by one, wrapping. Returns
    /// whether it counted.
    pub fn tick(&mut self) -> bool {
        if !self.counting() {
            return false;
        }
        self.frames = self.frames.wrapping_sub(1);
        true
    }

    /// [`Self::tick`] for a fixture that steps the counter by hand.
    #[cfg(any(test, feature = "test-support"))]
    pub fn tick_for_test(&mut self) -> bool {
        self.tick()
    }
}
