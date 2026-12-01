//! The Android activity's BACK key.
//!
//! The activity hands every BACK press here and never finishes the task on one:
//! [`press`] always takes it and one request waits for the next event-loop turn,
//! which routes it (`App::android_back`): the Escape key in a match, the page's
//! own Back elsewhere, and nothing on a screen with no Back (the press is
//! dropped, not carried anywhere). Only the game's own Exit flow leaves the
//! task. [`in_match`] tells the activity when the system's edge gestures and a
//! pointer's BACK must stay off the game surface.

use std::sync::atomic::{AtomicBool, Ordering};

/// One activity's back requests. A value of its own so tests never share the
/// process-wide one.
#[derive(Default)]
struct Requests {
    /// Whether a match is up: the activity keeps the edge gestures off then.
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

    /// The activity's back press: one press is queued for the next event-loop
    /// turn. Always true — the game answers BACK everywhere, so the activity
    /// never finishes on its own.
    fn press(&self) -> bool {
        self.requested.store(true, Ordering::Release);
        true
    }

    /// Record whether a match is up; the match's End drops a press it never
    /// took. A shell pump calls this every turn, so only the true → false
    /// change may clear the press, or every shell press would be dropped.
    fn set_in_match(&self, in_match: bool) {
        let was = self.in_match.swap(in_match, Ordering::AcqRel);
        if was && !in_match {
            self.requested.store(false, Ordering::Release);
        }
    }

    /// Whether a press waits, clearing it: BACK moves once.
    fn take(&self) -> bool {
        self.requested.swap(false, Ordering::AcqRel)
    }

    /// Whether a match is up, as of the last pump.
    fn in_match(&self) -> bool {
        self.in_match.load(Ordering::Acquire)
    }
}

static BACK: Requests = Requests::new();

/// The activity's BACK press: one press is queued, always taken.
pub fn press() -> bool {
    BACK.press()
}

/// Record whether a match is up; its End drops a press never taken.
pub fn set_in_match(in_match: bool) {
    BACK.set_in_match(in_match);
}

/// One queued press, clearing it.
pub fn take() -> bool {
    BACK.take()
}

/// Whether a match is up: the activity keeps the system's edge gestures off the
/// game surface only then.
pub fn in_match() -> bool {
    BACK.in_match()
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn every_press_is_taken_once() {
        let back = Requests::default();
        assert!(back.press(), "the game answers BACK everywhere");
        assert!(back.take());
        assert!(!back.take(), "one press is one move");
    }

    #[test]
    fn a_press_left_over_when_the_match_ends_is_dropped() {
        let back = Requests::default();
        back.set_in_match(true);
        assert!(back.press());
        back.set_in_match(false);
        assert!(!back.take(), "never carried into the shell");
    }

    #[test]
    fn a_shell_pump_keeps_a_waiting_press() {
        let back = Requests::default();
        assert!(back.press());
        back.set_in_match(false);
        assert!(
            back.take(),
            "the pump's own shell turn must not drop the press"
        );
    }

    #[test]
    fn in_match_follows_the_pump() {
        let back = Requests::default();
        assert!(!back.in_match());
        back.set_in_match(true);
        assert!(back.in_match());
    }
}
