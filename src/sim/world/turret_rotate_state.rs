//! The turret rotation sound's loop latch (`TechnoClass+0x49C`), which
//! `world::turret_rotate_sound` alone writes.

/// The loop latch, `TechnoClass+0x49C`. It holds the inverse of the last
/// reached turret-control visit's sample (`+0x4A0`), except when
/// constructor/Unlimbo/Limbo initialization arms it. It is armed when the next
/// rotating visit must request a loop. It tracks the rotation edge even when
/// the cue is absent or inaudible, and Load retains it while reconstructing
/// the external handle. `TechnoClass::Unlimbo`'s type-derived initialization
/// arms it (the block that copies type fields to the instance), as do the
/// constructor (`0x006F30D6`, [`Self::default`]) and the `TechnoClass::Limbo`
/// sound cleanup (reference/Steam `0x006F6C5B`). Only `world::turret_rotate_sound` writes it,
/// for a `Turret=yes` building.
///
/// Folded into `world_hash` only while unarmed: the latch retains control
/// history that no other folded field reproduces. It does not indicate
/// successful playback. The armed default folds nothing so an object that
/// never turned keeps its prior hash stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TurretRotateLatch {
    armed: bool,
}

impl Default for TurretRotateLatch {
    /// The constructor arms it (`0x006F30D6`).
    fn default() -> Self {
        Self { armed: true }
    }
}

impl TurretRotateLatch {
    /// Armed: the next rotating visit requests the loop.
    pub const fn is_armed(self) -> bool {
        self.armed
    }

    /// A still visit's re-arm after its release, and Limbo's (`0x006F6C5B`).
    pub fn arm(&mut self) {
        self.armed = true;
    }

    /// A rotating visit that requested the loop.
    pub fn disarm(&mut self) {
        self.armed = false;
    }

    /// Install a fixture's latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, armed: bool) {
        self.armed = armed;
    }
}
