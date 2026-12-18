//! The Foot move-sound latch and countdown (`+0x53C`, `+0x540`) that
//! `world::move_sound` advances.

/// Foot+0x53C and signed dword+0x540. The sound may have finished (or playback
/// may have been rejected) while the latch remains set. Device state must
/// never rewrite this state or decide whether simulation spends a Main draw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MoveSoundState {
    active: bool,
    countdown: i32,
}

impl MoveSoundState {
    /// A sound just started: active, its countdown at 3.
    pub const fn started() -> Self {
        Self {
            active: true,
            countdown: 3,
        }
    }

    pub fn is_active(self) -> bool {
        self.active
    }

    pub fn countdown(self) -> i32 {
        self.countdown
    }

    /// Update only the move-sound countdown when the sound remains active (or
    /// refreshes to 3 without starting a new sound).
    pub fn update_countdown(&mut self, countdown: i32) {
        self.countdown = countdown;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_raw_for_test(active: bool, countdown: i32) -> Self {
        Self { active, countdown }
    }
}
