//! Spawn-only test switch `VERA20K_SPAWN_SCREEN_HZ=<refreshes a second>`
//! (tools/spawn/README.md): the screen a `-SPAWN` launch's hidden window
//! lacks, one with VSync. A hidden window's picture seldom changes and its
//! draws wait for nothing. With the switch its picture always changes, as a
//! battle's does, and once two drawn pictures wait for the screen the next
//! draw waits for it to show one, as `GpuContext::acquire_frame` does in a
//! visible window. The event loop takes a visible window's steps
//! (`App::run_about_to_wait`). Read only for `-SPAWN` launches; ordinary play
//! never consults it, and nothing here reaches the simulation.

use std::collections::VecDeque;

use crate::util::time::{Duration, Instant};

/// Drawn pictures that may wait for the screen
/// (`desired_maximum_frame_latency` with VSync).
const QUEUED_PICTURES: usize = 2;

#[derive(Debug)]
pub struct SpawnScreen {
    refresh: Duration,
    /// One refresh; the others are whole refreshes from it.
    from: Instant,
    /// When the screen shows each picture still waiting for it.
    waiting: VecDeque<Instant>,
}

impl SpawnScreen {
    /// The launch's screen, from `VERA20K_SPAWN_SCREEN_HZ`.
    pub fn requested() -> Option<Self> {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let hz = std::env::var("VERA20K_SPAWN_SCREEN_HZ").ok()?;
            let screen = Self::refreshing(hz.trim().parse().ok()?, Instant::now())?;
            log::info!("Spawn test switch: drawing for a {hz} Hz screen with VSync");
            Some(screen)
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        {
            None
        }
    }

    /// A screen that refreshes `hz` times a second, once at `from`.
    pub fn refreshing(hz: f64, from: Instant) -> Option<Self> {
        (1.0..=1000.0).contains(&hz).then(|| Self {
            refresh: Duration::from_secs_f64(1.0 / hz),
            from,
            waiting: VecDeque::new(),
        })
    }

    /// Refreshes in a thousand seconds, as winit gives a monitor's rate.
    pub fn millihertz(&self) -> u32 {
        (1000.0 / self.refresh.as_secs_f64()).round() as u32
    }

    /// When a draw that asks at `now` has a picture to draw into.
    pub fn picture_free(&mut self, now: Instant) -> Instant {
        self.waiting.retain(|shown| *shown > now);
        if self.waiting.len() < QUEUED_PICTURES {
            now
        } else {
            self.waiting.pop_front().unwrap_or(now)
        }
    }

    /// A picture handed over at `now` is shown at the first refresh after
    /// both that and the picture before it.
    pub fn present(&mut self, now: Instant) {
        let after = self.waiting.back().map_or(now, |last| now.max(*last));
        let refreshes =
            after.saturating_duration_since(self.from).as_nanos() / self.refresh.as_nanos() + 1;
        self.waiting
            .push_back(self.from + self.refresh * refreshes as u32);
    }

    /// Hold this thread until a draw has a picture to draw into.
    pub fn wait_for_picture(&mut self) {
        let free = self.picture_free(Instant::now());
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            // A sleep ends late by the scheduler's slack: spend the last of
            // the wait awake.
            const SLACK: Duration = Duration::from_millis(2);
            let sleep = free
                .saturating_duration_since(Instant::now())
                .saturating_sub(SLACK);
            if !sleep.is_zero() {
                std::thread::sleep(sleep);
            }
            while Instant::now() < free {
                std::hint::spin_loop();
            }
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        let _ = free;
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    /// Two pictures wait for the screen; a third draw waits until it shows
    /// one, so a steady drawer gets one picture a refresh.
    #[test]
    fn a_draw_waits_once_two_pictures_wait_for_the_screen() {
        let start = Instant::now();
        let ms = |ms| start + Duration::from_millis(ms);
        let mut screen = SpawnScreen::refreshing(50.0, start).unwrap();
        for (asks, drawn) in [(0, 0), (4, 4), (8, 20), (24, 40), (90, 90), (94, 94)] {
            assert_eq!(screen.picture_free(ms(asks)), ms(drawn), "asked at {asks}");
            screen.present(ms(drawn + 2));
        }
        assert_eq!(screen.waiting, [ms(100), ms(120)]);
        assert_eq!(screen.millihertz(), 50_000);
        for hz in [0.0, -60.0, f64::NAN, f64::INFINITY] {
            assert!(SpawnScreen::refreshing(hz, start).is_none());
        }
    }
}
