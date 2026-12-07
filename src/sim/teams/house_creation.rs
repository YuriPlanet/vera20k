//! A house's own team creation state: the timer between its passes and its
//! AI trigger ratio. The computer's team creation reads and restarts it.

use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::sim::timer::CdTimer;

/// A house's team creation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HouseTeamCreation {
    /// `HouseClass+0x5798`/`+0x57A0`: the constructor starts it at the
    /// construction frame, 0, for one frame (`0x004F5CCA..0x004F5CDB`);
    /// `HouseState::set_difficulty` restarts it.
    timer: CdTimer,
    /// `HouseClass+0x565C`, the percent chance a pass picks an AI trigger:
    /// constructor 100 (`0x004F5BDD`), followed by the map's exact-key read.
    ratio: i32,
}

impl Default for HouseTeamCreation {
    fn default() -> Self {
        Self {
            timer: CdTimer::started(0, 1),
            ratio: 100,
        }
    }
}

impl HouseTeamCreation {
    /// Active Execute76 at 0x006DF364 stores the signed +0x90 dword unchanged.
    /// The selector 0x006F0AB0 consumes it on its next due pass; no timer reset.
    pub fn set_trigger_ratio(&mut self, value: i32) {
        self.ratio = value;
    }

    /// [`Self::set_trigger_ratio`] for a fixture's house.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_trigger_ratio_for_test(&mut self, value: i32) {
        self.set_trigger_ratio(value)
    }

    /// House ReadScenarioINI500D0D..500D25 uses the existing ratio as default;
    /// its temporary team timer is then overwritten by outer SetDifficulty.
    pub fn read_scenario_ratio(&mut self, section: &crate::rules::ini_parser::IniSection) {
        self.ratio = section.read_int("RatioAITriggerTeam", self.ratio);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn restart_for_test(&mut self, frame: i32, delay: i32) {
        self.restart(frame, delay)
    }

    /// Restart the team timer at `frame` for `delay` frames.
    pub fn restart(&mut self, frame: i32, delay: i32) {
        self.timer.start(frame, delay);
    }

    pub(crate) fn delay_timer(&mut self, frames: i32) {
        self.timer.delay(frames);
    }

    /// Fold the timer and the ratio, each tagged and only off its
    /// constructor value, so a house that never ran team creation hashes as
    /// earlier schemas.
    pub fn hash_state(&self, hasher: &mut impl Hasher) {
        let constructed = Self::default();
        if self.timer != constructed.timer {
            b"house-team-timer-v1".hash(hasher);
            self.timer.hash(hasher);
        }
        if self.ratio != constructed.ratio {
            b"house-ai-trigger-ratio-v1".hash(hasher);
            self.ratio.hash(hasher);
        }
    }

    /// Store the team timer, for a test's fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_timer_for_test(&mut self, timer: CdTimer) {
        self.timer = timer;
    }

    pub const fn timer(&self) -> CdTimer {
        self.timer
    }

    pub const fn ratio(&self) -> i32 {
        self.ratio
    }
}
