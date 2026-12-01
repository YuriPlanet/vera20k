//! The Android activity's BACK key.
//!
//! The activity asks [`press`] before it finishes the task. A match takes the
//! press, which the frame pump turns into the Escape key's press
//! (`App::android_back_in_game`); everywhere else the system keeps the back and
//! the activity does what it always did. A press that is still waiting when the
//! match ends is dropped, never carried into the next one.

use std::sync::atomic::{AtomicBool, Ordering};

/// One activity's back requests. A value of its own so tests never share the
/// process-wide one.
#[derive(Default)]
struct Requests {
    in_match: AtomicBool,
    requested: AtomicBool,
}

impl Requests {
    const fn new() -> Self {
        Self {
            in_match: AtomicBool::new(false),
            requested: AtomicBool::new(false),
        }
    }

    /// The activity's back press: true when a match takes it (one press is
    /// queued for the next event-loop turn), false when the system keeps it.
    fn press(&self) -> bool {
        if !self.in_match.load(Ordering::Acquire) {
            return false;
        }
        self.requested.store(true, Ordering::Release);
        true
    }

    /// Record whether a match is up; leaving one drops a press it never took.
    fn set_in_match(&self, in_match: bool) {
        self.in_match.store(in_match, Ordering::Release);
        if !in_match {
            self.requested.store(false, Ordering::Release);
        }
    }

    /// Whether a press waits, clearing it: BACK toggles the menu once.
    fn take(&self) -> bool {
        self.requested.swap(false, Ordering::AcqRel)
    }
}

static BACK: Requests = Requests::new();

/// The activity's BACK press: true when a match takes it, false when the system
/// keeps it and the activity finishes.
pub fn press() -> bool {
    BACK.press()
}

/// Record whether a match is up; the next press is taken only while one is.
pub fn set_in_match(in_match: bool) {
    BACK.set_in_match(in_match);
}

/// One queued press, clearing it.
pub fn take() -> bool {
    BACK.take()
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn a_press_outside_a_match_stays_with_the_system() {
        let back = Requests::default();
        assert!(!back.press(), "the activity finishes as it always did");
        assert!(!back.take());
    }

    #[test]
    fn a_press_in_a_match_is_one_escape() {
        let back = Requests::default();
        back.set_in_match(true);
        assert!(back.press());
        assert!(back.take());
        assert!(!back.take(), "one press is one toggle");
    }

    #[test]
    fn a_press_left_over_when_the_match_ends_is_dropped() {
        let back = Requests::default();
        back.set_in_match(true);
        assert!(back.press());
        back.set_in_match(false);
        assert!(!back.take(), "never carried into the next match");
    }
}
