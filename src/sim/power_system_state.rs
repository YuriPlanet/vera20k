//! State that `power_system` owns.

/// Building `+0x544`, the actual health `BuildingClass::AI` last sampled
/// for its House's power. The constructor (`0x0043B78F`) and a successful
/// ordinary Unlimbo (`0x00440D2D`) reset it to zero ([`Self::reset`]). The
/// sample (`0x00440042..0x00440074`, [`Self::sample`]) stores a changed
/// health and has the owning House reassess its power. A repair changes
/// actual health without invalidating the House; the next sample does, and
/// any other native dirty writer can expose that live health through an
/// earlier House assessment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct PowerHealthSample(i32);

impl PowerHealthSample {
    /// The sampled health.
    pub const fn get(self) -> i32 {
        self.0
    }

    /// Whether [`Self::sample`] of `current` changes the sample.
    pub const fn differs(self, current: i32) -> bool {
        self.0 != current
    }

    /// Sample `current`: answers whether it changed, which invalidates the
    /// owning House's power.
    pub fn sample(&mut self, current: i32) -> bool {
        if !self.differs(current) {
            return false;
        }
        self.0 = current;
        true
    }

    /// The constructor's and Unlimbo's reset to zero.
    pub fn reset(&mut self) {
        self.0 = 0;
    }
}
