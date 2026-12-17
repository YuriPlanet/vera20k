//! Which device an output plays on, and noticing when it should move: the
//! device it plays on went away (headphones unplugged, a Bluetooth headset or
//! HDMI display gone), the system's default output is now another device (the
//! player picked other speakers in Windows' sound settings), or the device the
//! player picked in Options (`[VERA] AudioOutput=`) came back or was picked.
//!
//! VERA-only: gamemd's DirectSound buffers are not ported, rodio is the output.
//! cpal reports a lost device only through the stream's error callback, on its
//! own thread; the players read the flag from the main thread's audio service.
//! A stream stays on the device it opened on when the default changes, so the
//! device the output should be on is compared by id once per
//! [`TARGET_CHECK_MS`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::cpal::{Device, DeviceId, StreamError};

/// Wait between tries to open a device, so a machine with no output left does
/// not enumerate devices every frame.
const RETRY_MS: u64 = 2_000;

/// How often the device the output should be on is compared with the stream's.
/// Following the default is one default-endpoint query (WASAPI
/// `GetDefaultAudioEndpoint`); a picked device is one device enumeration. A
/// second is quick enough to feel immediate and cheap enough for every frame.
const TARGET_CHECK_MS: u64 = 1_000;

/// The `[VERA] AudioOutput=` value: a device id cpal printed (`wasapi:{…}`), or
/// blank for the system default. A value cpal cannot read follows the default.
pub fn parse_choice(saved: &str) -> Option<DeviceId> {
    let saved = saved.trim();
    if saved.is_empty() {
        return None;
    }
    saved.parse().ok()
}

/// The device an output on `choice` should play on: the picked one while the
/// host has it, else the system default.
fn target_device(choice: Option<&DeviceId>) -> Option<Device> {
    let host = rodio::cpal::default_host();
    choice
        .and_then(|id| host.device_by_id(id))
        .or_else(|| host.default_output_device())
}

fn target_id(choice: Option<&DeviceId>) -> Option<DeviceId> {
    target_device(choice).and_then(|device| device.id().ok())
}

/// One playback device the Options list offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDevice {
    /// What `[VERA] AudioOutput=` saves.
    pub id: String,
    /// The name the system shows, `Headphones (2- G333)`.
    pub name: String,
    /// Its short form, `Headphones`, for a narrow place.
    pub short: String,
}

/// The device's name as the system's sound settings show it. On Windows cpal
/// names an endpoint by its description (`Headphones`) and keeps the friendly
/// name the sound settings show (`Headphones (2- G333)`) as the first extra
/// line, which is what tells two headsets apart.
fn output_device(device: &Device) -> Option<OutputDevice> {
    let id = device.id().ok()?.to_string();
    let (name, short) = device.description().map_or_else(
        |_| (id.clone(), id.clone()),
        |description| {
            let short = description.name();
            let name = description
                .extended()
                .first()
                .filter(|full| full.starts_with(short))
                .map_or(short, String::as_str);
            (name.to_string(), short.to_string())
        },
    );
    Some(OutputDevice { id, name, short })
}

/// The playback devices the host has now, in its order, and which of them is
/// the system default. Read when Options opens and once a second while it is
/// open.
pub fn list_outputs() -> (Vec<OutputDevice>, Option<OutputDevice>) {
    let host = rodio::cpal::default_host();
    let devices = host
        .output_devices()
        .map(|devices| {
            devices
                .filter_map(|device| output_device(&device))
                .collect()
        })
        .unwrap_or_default();
    let default = host
        .default_output_device()
        .and_then(|device| output_device(&device));
    (devices, default)
}

/// One opened output's health. Each reopened sink gets a new one, so a late
/// error from the stream being dropped cannot mark the new stream lost.
#[derive(Debug, Default)]
pub struct OutputHealth {
    lost: Arc<AtomicBool>,
    next_try_ms: u64,
    /// The device the player picked; `None` follows the system default.
    choice: Option<DeviceId>,
    /// The device this output was opened on. `None` (no device, or unnamed)
    /// never asks to move.
    opened_on: Option<DeviceId>,
    next_target_check_ms: u64,
}

impl OutputHealth {
    /// Health for an output about to open on `choice`, and the device to open
    /// it on (`None`: the host has none to name, so the caller's fallback
    /// opener picks). The target is read before the open, so a change racing
    /// it is seen by the next check and moves the stream once more.
    pub fn for_choice(choice: Option<DeviceId>) -> (Self, Option<Device>) {
        let device = target_device(choice.as_ref());
        let health = Self {
            opened_on: device.as_ref().and_then(|device| device.id().ok()),
            choice,
            ..Self::default()
        };
        (health, device)
    }

    /// The player's pick, for the next [`Self::for_choice`].
    pub fn choice(&self) -> Option<DeviceId> {
        self.choice.clone()
    }

    /// The player picked another device (or the default): compare at once.
    pub fn set_choice(&mut self, choice: Option<DeviceId>) {
        if self.choice != choice {
            self.choice = choice;
            self.next_target_check_ms = 0;
            self.next_try_ms = 0;
        }
    }

    /// The error callback for this output's stream. Only a device that is
    /// gone or a stream that must be rebuilt counts: cpal also reports
    /// underruns and backend errors (ALSA poll and short writes) and plays on.
    pub fn callback(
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

    /// Whether a shared stream opened under this health should be replaced
    /// for an output on `choice`: its device reported itself gone, or the
    /// device it opened on is no longer the target.
    pub(crate) fn stale_for(&self, choice: Option<&DeviceId>) -> bool {
        self.stale_with(|| target_id(choice))
    }

    fn stale_with(&self, target: impl FnOnce() -> Option<DeviceId>) -> bool {
        if self.lost.load(Ordering::Relaxed) {
            return true;
        }
        let Some(opened_on) = self.opened_on.as_ref() else {
            return false;
        };
        target().is_some_and(|target| &target != opened_on)
    }

    /// The lost flag this health's stream error callback writes. A player
    /// sharing another health's stream watches the same flag.
    pub(crate) fn lost_handle(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.lost)
    }

    /// Make this health watch another stream's lost flag, so a device loss
    /// reported on the shared stream makes this player's reopen due even when
    /// the target device id did not change.
    pub(crate) fn watch_lost(&mut self, lost: Arc<AtomicBool>) {
        self.lost = lost;
    }

    /// True when another try to open the target device is due: the output
    /// is lost, or the device it should be on is another one now.
    pub fn reopen_due(&mut self, now_ms: u64) -> bool {
        let choice = self.choice.clone();
        self.reopen_due_with(now_ms, || target_id(choice.as_ref()))
    }

    fn reopen_due_with(&mut self, now_ms: u64, target: impl FnOnce() -> Option<DeviceId>) -> bool {
        if now_ms < self.next_try_ms {
            return false;
        }
        if self.lost.load(Ordering::Relaxed) {
            self.next_try_ms = now_ms.saturating_add(RETRY_MS);
            return true;
        }
        if self.opened_on.is_none() || now_ms < self.next_target_check_ms {
            return false;
        }
        self.next_target_check_ms = now_ms.saturating_add(TARGET_CHECK_MS);
        let moved = target().is_some_and(|id| Some(&id) != self.opened_on.as_ref());
        if moved {
            // A target that will not open is tried again after the retry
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
        assert!(!health.reopen_due_with(TARGET_CHECK_MS - 1, || Some(id("headset"))));
        assert!(health.reopen_due_with(TARGET_CHECK_MS, || Some(id("headset"))));
        // No default at all is nothing to move to.
        assert!(!health.reopen_due_with(TARGET_CHECK_MS + RETRY_MS, || None));
    }

    /// A device picked in Options moves the output at the next service pass,
    /// not a second later; picking the one it is on changes nothing.
    #[test]
    fn a_picked_device_is_compared_at_once() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());
        let mut health = OutputHealth {
            opened_on: Some(id("speakers")),
            ..OutputHealth::default()
        };
        assert!(!health.reopen_due_with(0, || Some(id("speakers"))));
        health.set_choice(Some(id("headset")));
        assert!(health.reopen_due_with(1, || Some(id("headset"))));
        assert_eq!(parse_choice("  "), None);
        assert_eq!(parse_choice("not a device id"), None);
    }

    /// A shared stream moves when its device is gone or when the target is no
    /// longer the device it opened on.
    #[test]
    fn a_shared_stream_is_stale_once_its_device_is_lost_or_no_longer_the_target() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());
        let mut shared = OutputHealth {
            opened_on: Some(id("speakers")),
            ..OutputHealth::default()
        };
        assert!(!shared.stale_with(|| Some(id("speakers"))));
        assert!(shared.stale_with(|| Some(id("headset"))));
        assert!(!shared.stale_with(|| None));
        shared.opened_on = None;
        assert!(!shared.stale_with(|| Some(id("headset"))));
        shared.opened_on = Some(id("speakers"));
        let mut report = shared.callback("Shared");
        report(StreamError::StreamInvalidated);
        assert!(shared.stale_with(|| Some(id("speakers"))));
    }

    /// A player watching the shared stream sees the same device loss on the
    /// same target device, so it reopens instead of staying silent.
    #[test]
    fn a_player_watching_the_shared_stream_reopens_when_it_is_lost_on_the_same_device() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());
        let shared = OutputHealth {
            opened_on: Some(id("speakers")),
            ..OutputHealth::default()
        };
        let mut player = OutputHealth {
            opened_on: Some(id("speakers")),
            ..OutputHealth::default()
        };
        player.watch_lost(shared.lost_handle());
        assert!(!player.reopen_due_with(0, || Some(id("speakers"))));
        let mut report = shared.callback("Shared");
        report(StreamError::DeviceNotAvailable);
        assert!(player.reopen_due_with(1, || Some(id("speakers"))));
        assert!(!player.reopen_due_with(2, || Some(id("speakers"))));
        assert!(player.reopen_due_with(1 + RETRY_MS, || Some(id("speakers"))));
    }
}
