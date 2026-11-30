//! Notices when an output should move to another device, so its player can
//! open the default device again: the device it plays on went away
//! (headphones unplugged, a Bluetooth headset or HDMI display gone), or the
//! system's default output is now another device (the player picked other
//! speakers in Windows' sound settings).
//!
//! VERA-only: gamemd's DirectSound buffers are not ported, rodio is the output.
//! cpal reports a lost device only through the stream's error callback, on its
//! own thread; the players read the flag from the main thread's audio service.
//! A stream stays on the device it opened on when the default changes, so the
//! default is compared by id once per [`DEFAULT_CHECK_MS`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::cpal::{DeviceId, StreamError};

/// Wait between tries to open a device, so a machine with no output left does
/// not enumerate devices every frame.
const RETRY_MS: u64 = 2_000;

/// How often the system's default output is compared with the stream's device.
/// One default-endpoint query (WASAPI `GetDefaultAudioEndpoint`), so a second
/// is quick enough to feel immediate and cheap enough to run in every frame.
const DEFAULT_CHECK_MS: u64 = 1_000;

/// The system's default output device right now, `None` when there is none or
/// the host cannot name it.
fn default_output_id() -> Option<DeviceId> {
    rodio::cpal::default_host()
        .default_output_device()
        .and_then(|device| device.id().ok())
}

/// One opened output's health. Each reopened sink gets a new one, so a late
/// error from the stream being dropped cannot mark the new stream lost.
#[derive(Debug, Default)]
pub(crate) struct OutputHealth {
    lost: Arc<AtomicBool>,
    next_try_ms: u64,
    /// The default device when this output was opened, the one its stream is
    /// on. `None` (no default, or unnamed) never asks to follow the default.
    opened_on: Option<DeviceId>,
    next_default_check_ms: u64,
}

impl OutputHealth {
    /// Health for an output about to be opened on the system default. The
    /// default is read before the open, so a change racing it is seen by the
    /// next check and moves the stream once more.
    pub(crate) fn for_default_device() -> Self {
        Self {
            opened_on: default_output_id(),
            ..Self::default()
        }
    }

    /// The error callback for this output's stream. Only a device that is
    /// gone or a stream that must be rebuilt counts: cpal also reports
    /// underruns and backend errors (ALSA poll and short writes) and plays on.
    pub(crate) fn callback(
        &self,
        output: &'static str,
    ) -> impl FnMut(StreamError) + Send + Clone + 'static {
        let lost = Arc::clone(&self.lost);
        move |error| {
            if !matches!(
                error,
                StreamError::DeviceNotAvailable | StreamError::StreamInvalidated
            ) {
                return;
            }
            if !lost.swap(true, Ordering::Relaxed) {
                log::error!("{output} output lost: {error}");
            }
        }
    }

    /// True when another try to open the default device is due: the output
    /// is lost, or the system default has become another device.
    pub(crate) fn reopen_due(&mut self, now_ms: u64) -> bool {
        self.reopen_due_with(now_ms, default_output_id)
    }

    fn reopen_due_with(
        &mut self,
        now_ms: u64,
        current_default: impl FnOnce() -> Option<DeviceId>,
    ) -> bool {
        if now_ms < self.next_try_ms {
            return false;
        }
        if self.lost.load(Ordering::Relaxed) {
            self.next_try_ms = now_ms.saturating_add(RETRY_MS);
            return true;
        }
        if self.opened_on.is_none() || now_ms < self.next_default_check_ms {
            return false;
        }
        self.next_default_check_ms = now_ms.saturating_add(DEFAULT_CHECK_MS);
        let moved = current_default().is_some_and(|id| Some(&id) != self.opened_on.as_ref());
        if moved {
            // A default that will not open is tried again after the retry
            // period, not on every check.
            self.next_try_ms = now_ms.saturating_add(RETRY_MS);
        }
        moved
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;

    #[test]
    fn a_lost_device_asks_for_a_reopen_once_per_retry_period() {
        let mut health = OutputHealth::default();
        let mut report = health.callback("Test");
        report(StreamError::BufferUnderrun);
        assert!(!health.reopen_due(10), "an underrun is not a lost device");
        report(StreamError::DeviceNotAvailable);
        assert!(health.reopen_due(10));
        assert!(!health.reopen_due(10 + RETRY_MS - 1));
        assert!(health.reopen_due(10 + RETRY_MS));
    }

    /// Picking other speakers as the Windows default leaves the stream where
    /// it opened, alive; only comparing the default's id moves it.
    #[test]
    fn a_changed_system_default_asks_for_a_reopen() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());
        let mut health = OutputHealth {
            opened_on: Some(id("speakers")),
            ..OutputHealth::default()
        };
        assert!(!health.reopen_due_with(0, || Some(id("speakers"))));
        // Checked once per period, not every frame.
        assert!(!health.reopen_due_with(DEFAULT_CHECK_MS - 1, || Some(id("headset"))));
        assert!(health.reopen_due_with(DEFAULT_CHECK_MS, || Some(id("headset"))));
        // No default at all is nothing to move to.
        assert!(!health.reopen_due_with(DEFAULT_CHECK_MS + RETRY_MS, || None));
    }
}
