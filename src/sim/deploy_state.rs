//! State that `deploy` owns.

/// Techno `+0x2A4`, a deployed infantryman's crush immunity, which the crush
/// test reads (`movement::bump_crush`). Construction clears it. The
/// deployment completion of an infantryman whose type is not
/// `DeployedCrushable=` grants it after the Deployed request ([`Self::grant`],
/// `0x00520B4E`) and revokes it after the Ready request ([`Self::revoke`],
/// `0x00520BAD`), even when the requested sequence refuses. It is retained
/// independently of Doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct CrushImmunity(u8);

impl CrushImmunity {
    /// A fixture's raw byte.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn from_raw(raw: u8) -> Self {
        Self(raw)
    }

    /// The raw byte.
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The Deployed completion's store of 1 (`0x00520B4E`).
    pub fn grant(&mut self) {
        self.0 = 1;
    }

    /// The Ready completion's store of 0 (`0x00520BAD`).
    pub fn revoke(&mut self) {
        self.0 = 0;
    }
}
