//! Button capture for the controller mapping page. Input comes from the
//! window backend as held buttons and edges since the previous sample.

use crate::util::time::{Duration, Instant};

pub(super) const LONG_PRESS: Duration = Duration::from_millis(650);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Binding {
    Button(u8, Option<u8>),
    Clear,
}

#[derive(Clone, Copy)]
pub(super) struct Capture {
    pub(super) action: usize,
    ready: bool,
    first: Option<(u8, Instant)>,
}

impl Capture {
    pub(super) fn new(action: usize) -> Self {
        Self { action, ready: false, first: None }
    }

    pub(super) fn sample(&mut self, held: u64, pressed: u64, now: Instant) -> Option<Binding> {
        // Wait for the button that started recording to be released.
        if !self.ready {
            self.ready = held == 0;
            return None;
        }
        if self.first.is_none() && pressed != 0 {
            // With simultaneous presses, prefer a shoulder as the modifier.
            let shoulders = pressed & 0x3c0;
            let prefix = if shoulders != 0 { shoulders } else { pressed };
            self.first = Some((prefix.trailing_zeros() as u8, now));
        }
        let (first, started) = self.first?;
        let other = pressed & held & !(1 << first);
        if held & (1 << first) != 0 && other != 0 {
            return Some(Binding::Button(other.trailing_zeros() as u8, Some(first)));
        }
        if first == 1 && now.duration_since(started) >= LONG_PRESS {
            return Some(Binding::Clear);
        }
        (held & (1 << first) == 0).then_some(Binding::Button(first, None))
    }
}

#[cfg(all(test, tests_app_menus))]
mod tests {
    use super::*;

    #[test]
    fn recording_waits_for_release_then_accepts_a_tap_between_samples() {
        let mut capture = Capture::new(2);
        let now = Instant::now();
        assert_eq!(capture.sample(1, 1, now), None);
        assert_eq!(capture.sample(0, 0, now), None);
        assert_eq!(capture.sample(0, 4, now), Some(Binding::Button(2, None)));
    }

    #[test]
    fn shoulder_chords_work_in_one_sample_or_two() {
        let now = Instant::now();
        for together in [true, false] {
            let mut capture = Capture::new(0);
            let shoulder = 1 << 6;
            assert_eq!(capture.sample(0, 0, now), None);
            if !together {
                assert_eq!(capture.sample(shoulder, shoulder, now), None);
            }
            let pressed = if together { shoulder | 1 } else { 1 };
            assert_eq!(
                capture.sample(shoulder | 1, pressed, now),
                Some(Binding::Button(0, Some(6)))
            );
        }
    }

    #[test]
    fn a_short_b_press_binds_and_holding_it_clears() {
        let now = Instant::now();
        let mut capture = Capture::new(1);
        assert_eq!(capture.sample(0, 0, now), None);
        assert_eq!(capture.sample(2, 2, now), None);
        let mut tap = capture;
        let early = now + Duration::from_millis(649);
        assert_eq!(tap.sample(0, 0, early), Some(Binding::Button(1, None)));
        assert_eq!(capture.sample(2, 0, early), None);
        assert_eq!(capture.sample(2, 0, now + LONG_PRESS), Some(Binding::Clear));
    }
}
