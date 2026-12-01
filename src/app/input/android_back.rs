//! The Android activity's BACK key.
//!
//! The activity asks [`press`] before it finishes the task. A screen that takes
//! BACK answers true and one request waits for the next event-loop turn, which
//! routes it (`App::android_back`): the Escape key in a match, the page's own
//! Back elsewhere. A screen with no Back leaves the press to the system, and a
//! request that is still waiting when the screen changes is dropped, never
//! carried into another page.

use std::sync::atomic::{AtomicBool, Ordering};

/// One activity's back requests. A value of its own so tests never share the
/// process-wide one.
#[derive(Default)]
struct Requests {
    /// Whether the screen the last pump saw takes BACK at all.
    consumed: AtomicBool,
    requested: AtomicBool,
}

impl Requests {
    const fn new() -> Self {
        Self {
            consumed: AtomicBool::new(false),
            requested: AtomicBool::new(false),
        }
    }

    /// The activity's back press: true when the screen takes it (one press is
    /// queued for the next event-loop turn), false when the system keeps it and
    /// the activity finishes.
    fn press(&self) -> bool {
        if !self.consumed.load(Ordering::Acquire) {
            return false;
        }
        self.requested.store(true, Ordering::Release);
        true
    }

    /// Record whether the current screen takes BACK; leaving such a screen
    /// drops a press it never took.
    fn set_consumed(&self, consumed: bool) {
        self.consumed.store(consumed, Ordering::Release);
        if !consumed {
            self.requested.store(false, Ordering::Release);
        }
    }

    /// Whether a press waits, clearing it: BACK moves once.
    fn take(&self) -> bool {
        self.requested.swap(false, Ordering::AcqRel)
    }

    /// Whether the screen takes BACK, as of the last pump.
    fn consumed(&self) -> bool {
        self.consumed.load(Ordering::Acquire)
    }
}

static BACK: Requests = Requests::new();

/// The activity's BACK press: true when the current screen takes it, false when
/// the system keeps it and the activity finishes.
pub fn press() -> bool {
    BACK.press()
}

/// Record whether the current screen takes BACK; the next press is taken only
/// while one does.
pub fn set_consumed(consumed: bool) {
    BACK.set_consumed(consumed);
}

/// Whether a queued press waits, without clearing it: the activity reads this
/// to keep the system's edge gestures off the game surface only while the
/// current screen takes BACK.
pub fn consumed() -> bool {
    BACK.consumed()
}

/// One queued press, clearing it.
pub fn take() -> bool {
    BACK.take()
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn a_press_on_a_screen_with_no_back_stays_with_the_system() {
        let back = Requests::default();
        assert!(!back.press(), "the activity finishes as it always did");
        assert!(!back.take());
    }

    #[test]
    fn a_press_on_a_screen_with_back_is_one_move() {
        let back = Requests::default();
        back.set_consumed(true);
        assert!(back.press());
        assert!(back.take());
        assert!(!back.take(), "one press is one move");
    }

    #[test]
    fn a_press_left_over_when_the_screen_changes_is_dropped() {
        let back = Requests::default();
        back.set_consumed(true);
        assert!(back.press());
        back.set_consumed(false);
        assert!(!back.take(), "never carried into another screen");
    }
}
