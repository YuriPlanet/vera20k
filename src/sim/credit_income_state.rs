//! The oil derrick's ProduceCash timer, which `credit_income` arms.

use crate::sim::timer::CdTimer;

/// `BuildingClass+0x6D0`/`+0x6D8` ProduceCash timer (oil derricks).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProduceCash {
    /// Seeded to the constructor's dead state (`start = construction frame`,
    /// `duration = 0`, `BuildingClass::Constructor @ 0x0043B92B..0x0043B937`);
    /// only a capture from a `MultiplayPassive` house (`BuildingClass::
    /// ChangeOwner @ 0x004482DB..0x004482F9`), Grand_Opening
    /// (`0x00445FA5..0x00445FC8`) and the re-arm in `BuildingClass::Update @
    /// 0x0043FD5B..0x0043FD86` give it a duration. `+0x6D4`, the middle dword,
    /// is scratch the fire test never reads. Zero-duration on every
    /// non-derrick object. Hashed (v135) and persisted.
    timer: CdTimer,
}

impl ProduceCash {
    /// The constructor's dead timer, started at `construction_frame`.
    pub fn new(construction_frame: u32) -> Self {
        Self {
            timer: CdTimer::started(construction_frame as i32, 0),
        }
    }

    /// The ProduceCash timer.
    pub fn timer(&self) -> CdTimer {
        self.timer
    }

    /// The timer, for `credit_income`'s walk over a building's cash timers.
    pub fn timer_mut(&mut self) -> &mut CdTimer {
        &mut self.timer
    }

    /// Start the timer at `frame` with `delay` (`ProduceCashDelay`).
    pub fn arm(&mut self, frame: u32, delay: i32) {
        self.timer = CdTimer::started(frame as i32, delay);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn arm_for_test(&mut self, frame: u32, delay: i32) {
        self.arm(frame, delay);
    }
}
