//! The passive target scan's state on an object, which
//! `world::techno_ai::target_scan` advances.

use crate::sim::mission::MissionTimer;

/// What `Retaliate_And_Scan` asks of its object, in the order it asks.
/// Frames the passive target-scan timer is armed for at object construction:
/// the Techno constructor anchors it at the current frame (`0x006F2C33`) and
/// writes 45 as its duration (`0x006F2C39`), so a freshly built object waits
/// that long before its first passive scan.
pub const PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES: u32 = 45;

/// The passive target scan's state on the object.
/// - The targeting timer (`TechnoClass+0x180` start, `+0x188` duration):
///   expiry opens the passive scan gate. The constructor arms it for 45
///   frames ([`Self::new`]); the scanner re-arms it to the `[General]`
///   targeting delay plus a 0..=2 jitter, and a live target's pointer expiry
///   re-arms it short (`RandomRanged(4, 8)`, `0x00707A0D`), both through
///   [`Self::arm_timer`].
/// - The last scan frame (`+0x4FC`): the constructor stamps the frame
///   (`0x006F3106`) and the scanner stamps it on entry
///   ([`Self::stamp_scan`]). Only the hash reads it.
/// - The acquisition mark (`+0x50C`): the passive block's scan changed the
///   target (`0x006FA6EE`, [`Self::mark_acquired`]; the teleport clone
///   `0x007094C8` is unported). Every Assign_Target clears it first
///   (`0x006FCDC4`) and the off-mission clear drops it with the target
///   (`0x006FA5F0`), both through [`Self::clear_acquired`]. Read by the
///   scan's drop step (`0x007098C3`), the off-mission clear and the Unit
///   approach's OmniCrusher arm (`0x0074162D`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PassiveScan {
    timer: MissionTimer,
    last_scan_frame: u32,
    acquired: bool,
}

impl Default for PassiveScan {
    fn default() -> Self {
        Self::new(0)
    }
}

impl PassiveScan {
    /// The constructor's state at `frame`.
    pub fn new(frame: u32) -> Self {
        Self {
            timer: MissionTimer::armed(frame, PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES),
            last_scan_frame: frame,
            acquired: false,
        }
    }

    /// The targeting timer (`+0x180` start, `+0x188` duration). Its `due` is
    /// TechnoClass::TargetingTimerFinished (`0x0070F7E0`): an unarmed timer
    /// is due only with a zero duration.
    pub const fn timer(self) -> MissionTimer {
        self.timer
    }

    /// The frame of the last scan.
    pub const fn last_scan_frame(self) -> u32 {
        self.last_scan_frame
    }

    /// The current target came from the passive scan.
    pub const fn acquired(self) -> bool {
        self.acquired
    }

    /// Arm the targeting timer: the scanner's re-arm and the pointer
    /// expiry's short re-arm.
    pub fn arm_timer(&mut self, start: u32, duration: u32) {
        self.timer.arm(start, duration);
    }

    /// Publish an answered scan after its turn has drawn the timer jitter.
    pub fn complete(&mut self, frame: u32, duration: u32) {
        self.stamp_scan(frame);
        self.arm_timer(frame, duration);
    }

    /// The scanner's entry stamp.
    pub fn stamp_scan(&mut self, frame: u32) {
        self.last_scan_frame = frame;
    }

    /// The passive block changed the target (`0x006FA6EE`), or VERA's
    /// target-only Slave Miner return fire acquired an in-range target that
    /// should drop on `FireError::Range` and off-mission clears.
    pub fn mark_acquired(&mut self) {
        self.acquired = true;
    }

    /// Ares TechnoClass_Fire_FSW (`10024C00`) stores the same byte (YRpp's
    /// ShouldLoseTargetNow) when a firestorm wall took the firer's bullet,
    /// so its next passive scan may drop the target.
    pub fn ares_lose_target_now(&mut self) {
        self.acquired = true;
    }

    /// Assign_Target's first statement (`0x006FCDC4`) and the off-mission
    /// clear (`0x006FA5F0`).
    pub fn clear_acquired(&mut self) {
        self.acquired = false;
    }

    /// Install a fixture's timer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_passive_scan_timer_for_test(&mut self, timer: MissionTimer) {
        self.timer = timer;
    }

    /// A fixture's handle on the timer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn timer_mut_for_test(&mut self) -> &mut MissionTimer {
        &mut self.timer
    }

    /// Install a fixture's last scan frame.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_last_target_scan_frame_for_test(&mut self, frame: u32) {
        self.last_scan_frame = frame;
    }

    /// Install a fixture's acquisition mark.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_passively_acquired_target_for_test(&mut self, acquired: bool) {
        self.acquired = acquired;
    }
}
