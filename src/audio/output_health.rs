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

/// The host every output asks for its device first.
fn host() -> rodio::cpal::Host {
    #[cfg(all(windows, any(test, feature = "test-support")))]
    keep_enumerator_alive();
    rodio::cpal::default_host()
}

/// cpal makes WASAPI's device enumerator once for the process, but only the
/// thread that asked first keeps COM loaded for it. In the game that is no
/// matter: the main thread holds COM until it exits. A test's thread ends with
/// its test, and the next test to ask would call into an enumerator that is
/// gone. So in tests the first to ask is a thread that never ends.
/// <https://github.com/RustAudio/cpal/issues/1302>
#[cfg(all(windows, any(test, feature = "test-support")))]
fn keep_enumerator_alive() {
    static KEPT: std::sync::Once = std::sync::Once::new();
    KEPT.call_once(|| {
        let (asked, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(rodio::cpal::default_host().default_output_device());
            let _ = asked.send(());
            loop {
                std::thread::park();
            }
        });
        // An error means that thread panicked; the caller then asks for itself.
        let _ = wait.recv();
    });
}

/// The device an output on `choice` should play on: the picked one while the
/// host has it, else the system default.
fn target_device(choice: Option<&DeviceId>) -> Option<Device> {
    let host = host();
    choice
        .and_then(|id| host.device_by_id(id))
        .or_else(|| host.default_output_device())
}

pub(crate) fn target_id(choice: Option<&DeviceId>) -> Option<DeviceId> {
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
    let host = host();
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
    /// Last newer shared-output generation we already attempted to join. A
    /// brand-new generation wakes the sibling immediately once; a failed retry
    /// on the same generation waits for [`RETRY_MS`].
    tried_generation: u64,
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

    /// Fresh health for one stream-open attempt on a known `opened_on` device
    /// so retries (for example Linux 48 kHz -> 44.1 kHz or fallback scans) do
    /// not share a `lost` flag across failed attempts.
    pub(crate) fn for_opened(choice: Option<DeviceId>, opened_on: Option<DeviceId>) -> Self {
        Self {
            choice,
            opened_on,
            ..Self::default()
        }
    }

    /// The player's pick, for the next [`Self::for_choice`].
    pub fn choice(&self) -> Option<DeviceId> {
        self.choice.clone()
    }

    /// Whether the stream's error callback reported the device gone or
    /// invalidated.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// Mark this stream lost (for example, when a shared stream is retired
    /// without a live replacement so other players on it reopen).
    pub(crate) fn mark_lost(&self) {
        self.lost.store(true, Ordering::Release);
    }

    /// Shared handle to this stream's lost flag.
    pub(crate) fn lost_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.lost)
    }

    /// The device this health's stream was opened on, if known.
    pub(crate) fn opened_on(&self) -> Option<&DeviceId> {
        self.opened_on.as_ref()
    }

    /// Bind this player's health to the shared tapped stream's actual device
    /// and error flag so stream errors from the shared callback wake both
    /// players.
    pub(crate) fn attach_shared(&mut self, opened_on: Option<DeviceId>, lost: Arc<AtomicBool>) {
        self.opened_on = opened_on;
        self.lost = lost;
    }

    /// The player picked another device (or the default): compare at once.
    pub fn set_choice(&mut self, choice: Option<DeviceId>) {
        if self.choice != choice {
            self.choice = choice;
            self.next_target_check_ms = 0;
            self.next_try_ms = 0;
            self.tried_generation = 0;
        }
    }

    /// Carry retry and target-check backoff onto a freshly opened stream's
    /// health so a flaky device that opens `Ok` and immediately reports itself
    /// lost cannot reopen faster than [`RETRY_MS`], and a fallback open does
    /// not re-probe a failing target before [`TARGET_CHECK_MS`].
    pub(crate) fn carry_schedule_from(&mut self, previous: &Self, now_ms: u64) {
        self.next_try_ms = previous.next_try_ms.max(now_ms.saturating_add(RETRY_MS));
        self.next_target_check_ms = now_ms.saturating_add(TARGET_CHECK_MS);
        self.tried_generation = previous.tried_generation;
    }

    /// The error callback for this output's stream. Only a device that is
    /// gone or a stream that must be rebuilt counts: cpal also reports
    /// underruns and backend errors (ALSA poll and short writes) and plays on.
    pub fn callback(
        &self,
        output: &'static str,
    ) -> impl FnMut(StreamError) + Send + Clone + 'static + use<> {
        let lost = Arc::clone(&self.lost);
        move |error| {
            if !matches!(
                error,
                StreamError::DeviceNotAvailable | StreamError::StreamInvalidated
            ) {
                return;
            }
            if !lost.swap(true, Ordering::SeqCst) {
                log::error!("{output} output lost: {error}");
            }
        }
    }

    /// True when the stream this health watches should be replaced for an
    /// output on `choice`: its device reported itself gone, or `choice` now
    /// resolves to another device (the system default moved, or the picked
    /// device came back).
    pub fn stale_for(&self, choice: Option<&DeviceId>) -> bool {
        self.stale_with(|| target_id(choice))
    }

    pub(crate) fn stale_with(&self, target: impl FnOnce() -> Option<DeviceId>) -> bool {
        if self.lost.load(Ordering::Acquire) {
            return true;
        }
        let Some(opened_on) = self.opened_on.as_ref() else {
            return false;
        };
        target().is_some_and(|target| &target != opened_on)
    }

    /// True when another try to open the target device is due: another player
    /// installed a newer shared stream (`newer_generation`), the output is
    /// lost, or the device it should be on is another one now.
    pub fn reopen_due(&mut self, now_ms: u64, newer_generation: Option<u64>) -> bool {
        let choice = self.choice.clone();
        self.reopen_due_with(now_ms, newer_generation, || target_id(choice.as_ref()))
    }

    pub(crate) fn reopen_due_with(
        &mut self,
        now_ms: u64,
        newer_generation: Option<u64>,
        target: impl FnOnce() -> Option<DeviceId>,
    ) -> bool {
        if let Some(generation) = newer_generation
            && generation > self.tried_generation
        {
            self.tried_generation = generation;
            self.next_try_ms = now_ms.saturating_add(RETRY_MS);
            self.next_target_check_ms = self
                .next_target_check_ms
                .max(now_ms.saturating_add(RETRY_MS));
            return true;
        }
        if (newer_generation.is_some() || self.lost.load(Ordering::Acquire))
            && now_ms >= self.next_try_ms
        {
            self.next_try_ms = now_ms.saturating_add(RETRY_MS);
            let target_delay = if newer_generation.is_some() {
                RETRY_MS
            } else {
                TARGET_CHECK_MS
            };
            self.next_target_check_ms = self
                .next_target_check_ms
                .max(now_ms.saturating_add(target_delay));
            return true;
        }
        if self.opened_on.is_none() || now_ms < self.next_target_check_ms {
            return false;
        }
        let moved = target().is_some_and(|id| Some(&id) != self.opened_on.as_ref());
        self.next_target_check_ms =
            now_ms.saturating_add(if moved { RETRY_MS } else { TARGET_CHECK_MS });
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

    /// Each test asks from a thread of its own, and the first to ask may end
    /// before the next one does.
    #[cfg(windows)]
    #[test]
    fn devices_can_be_asked_for_after_the_first_thread_to_ask_ended() {
        for _ in 0..16 {
            let asked = std::thread::spawn(|| {
                target_id(None);
                list_outputs();
            });
            assert!(asked.join().is_ok());
        }
    }

    #[test]
    fn a_lost_device_asks_for_a_reopen_once_per_retry_period() {
        let mut health = OutputHealth::default();
        let mut report = health.callback("Test");
        report(StreamError::BufferUnderrun);
        assert!(
            !health.reopen_due(10, None),
            "an underrun is not a lost device"
        );
        report(StreamError::DeviceNotAvailable);
        assert!(health.reopen_due(10, None));
        assert!(!health.reopen_due(10 + RETRY_MS - 1, None));
        assert!(health.reopen_due(10 + RETRY_MS, None));
    }

    #[test]
    fn a_shared_stream_is_stale_once_its_device_is_lost_or_no_longer_the_target() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());
        let health = OutputHealth::for_opened(None, Some(id("speakers")));
        assert!(
            !health.stale_with(|| Some(id("speakers"))),
            "still the target"
        );
        assert!(
            health.stale_with(|| Some(id("headset"))),
            "the default moved"
        );
        assert!(!health.stale_with(|| None), "no target to move to");
        let mut report = health.callback("Shared");
        report(StreamError::DeviceNotAvailable);
        assert!(
            health.stale_with(|| Some(id("speakers"))),
            "its device went away"
        );
        assert!(
            health.stale_with(|| None),
            "a lost stream is stale even when no target is available"
        );

        let unnamed = OutputHealth::default();
        assert!(
            !unnamed.stale_with(|| Some(id("headset"))),
            "an unnamed live stream never moves on id mismatch"
        );
        let mut unnamed_report = unnamed.callback("Shared");
        unnamed_report(StreamError::StreamInvalidated);
        assert!(
            unnamed.stale_with(|| None),
            "an unnamed stream still reopens when invalidated"
        );
    }

    #[test]
    fn attaching_shared_health_propagates_stream_errors_even_on_the_same_device() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());
        let shared = OutputHealth::for_opened(None, Some(id("speakers")));
        let mut player = OutputHealth::for_opened(None, Some(id("stale-query")));
        player.attach_shared(shared.opened_on().cloned(), shared.lost_flag());
        assert_eq!(player.opened_on(), Some(&id("speakers")));
        assert!(!player.reopen_due_with(0, None, || Some(id("speakers"))));

        // Stream invalidation on the same device id must wake the player
        // immediately even though the target device id did not change.
        let mut report = shared.callback("Shared");
        report(StreamError::StreamInvalidated);
        assert!(player.reopen_due_with(10, None, || Some(id("speakers"))));
        assert!(!player.reopen_due_with(10 + RETRY_MS - 1, None, || Some(id("speakers"))));
        assert!(player.reopen_due_with(10 + RETRY_MS, None, || Some(id("speakers"))));
    }

    /// A newer shared generation wakes the sibling player immediately even
    /// while backoff is active, but backs off by `RETRY_MS` if that join fails.
    #[test]
    fn a_newer_shared_generation_wakes_immediately_once_then_backs_off_on_failure() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());
        let mut health = OutputHealth::for_opened(None, Some(id("speakers")));
        // Start with an active retry backoff (e.g. from a failed previous move).
        assert!(health.reopen_due_with(100, None, || Some(id("headset"))));
        assert!(!health.reopen_due_with(200, None, || Some(id("headset"))));

        // Sibling opened generation 2: wake immediately on the first try.
        assert!(health.reopen_due_with(200, Some(2), || Some(id("headset"))));
        // If joining generation 2 failed (e.g. racing default switch to a
        // broken device), do not spin every frame; wait for RETRY_MS.
        assert!(!health.reopen_due_with(216, Some(2), || Some(id("headset"))));
        assert!(!health.reopen_due_with(200 + RETRY_MS - 1, Some(2), || Some(id("headset"))));
        assert!(health.reopen_due_with(200 + RETRY_MS, Some(2), || Some(id("headset"))));

        // A brand-new generation 3 wakes immediately again.
        assert!(health.reopen_due_with(200 + RETRY_MS + 16, Some(3), || Some(id("headset"))));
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
        assert!(!health.reopen_due_with(0, None, || Some(id("speakers"))));
        // Checked once per period, not every frame.
        assert!(!health.reopen_due_with(TARGET_CHECK_MS - 1, None, || Some(id("headset"))));
        assert!(health.reopen_due_with(TARGET_CHECK_MS, None, || Some(id("headset"))));
        // No default at all is nothing to move to.
        assert!(!health.reopen_due_with(TARGET_CHECK_MS + RETRY_MS, None, || None));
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
        assert!(!health.reopen_due_with(0, None, || Some(id("speakers"))));
        health.set_choice(Some(id("headset")));
        assert!(health.reopen_due_with(1, None, || Some(id("headset"))));
        assert_eq!(parse_choice("  "), None);
        assert_eq!(parse_choice("not a device id"), None);
    }

    /// A flaky device that opens `Ok` and immediately fires `DeviceNotAvailable`
    /// must not reopen again until `RETRY_MS` elapses; picking another device
    /// in Options clears the backoff immediately.
    #[test]
    fn carry_schedule_from_throttles_flaky_immediate_lost_reopen_to_retry_ms() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());

        let mut old = OutputHealth::for_opened(None, Some(id("bt-headset")));
        old.callback("Music")(StreamError::DeviceNotAvailable);
        assert!(old.reopen_due_with(1_000, None, || Some(id("bt-headset"))));

        // Reopen succeeded at t = 1_000, then the flaky stream died right away.
        let mut reopened = OutputHealth::for_opened(None, Some(id("bt-headset")));
        reopened.carry_schedule_from(&old, 1_000);
        reopened.callback("Music")(StreamError::StreamInvalidated);
        assert!(reopened.is_lost());

        assert!(
            !reopened.reopen_due_with(1_001, None, || Some(id("bt-headset"))),
            "immediate post-open loss must not thrash on the next frame"
        );
        assert!(
            !reopened.reopen_due_with(1_000 + TARGET_CHECK_MS, None, || Some(id("bt-headset"))),
            "lost-device reopen must wait for RETRY_MS, not TARGET_CHECK_MS"
        );
        assert!(!reopened.reopen_due_with(1_000 + RETRY_MS - 1, None, || Some(id("bt-headset"))));
        assert!(reopened.reopen_due_with(1_000 + RETRY_MS, None, || Some(id("bt-headset"))));

        // Explicit Options pick clears backoff immediately.
        let mut chosen = OutputHealth::for_opened(None, Some(id("bt-headset")));
        chosen.carry_schedule_from(&reopened, 1_000 + RETRY_MS);
        chosen.callback("Music")(StreamError::DeviceNotAvailable);
        assert!(!chosen.reopen_due_with(1_000 + RETRY_MS + 16, None, || Some(id("bt-headset"))));
        chosen.set_choice(Some(id("speakers")));
        assert!(chosen.reopen_due_with(1_000 + RETRY_MS + 16, None, || Some(id("speakers"))));
    }

    /// When fallback scanning opens another healthy device while the default is
    /// still broken, target re-probing waits `TARGET_CHECK_MS` (not the next
    /// frame), failed target probes back off by `RETRY_MS`, and `set_choice`
    /// resets the schedule immediately.
    #[test]
    fn carry_schedule_from_throttles_fallback_target_reprobe_and_set_choice_resets() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());

        let mut old = OutputHealth::for_opened(None, Some(id("broken-default")));
        old.callback("SFX")(StreamError::DeviceNotAvailable);
        assert!(old.reopen_due_with(1_000, None, || Some(id("broken-default"))));

        // Fallback opened `speakers` while the system default is still `broken-default`.
        let mut fallback = OutputHealth::for_opened(None, Some(id("speakers")));
        fallback.carry_schedule_from(&old, 1_000);

        assert!(
            !fallback.reopen_due_with(1_016, None, || Some(id("broken-default"))),
            "fallback output must not re-probe broken default on the very next frame"
        );
        assert!(
            !fallback.reopen_due_with(1_000 + TARGET_CHECK_MS - 1, None, || Some(id(
                "broken-default"
            )))
        );
        // After TARGET_CHECK_MS, one re-probe is allowed; if it fails (health
        // stays in place), subsequent probes wait RETRY_MS.
        assert!(
            fallback.reopen_due_with(1_000 + TARGET_CHECK_MS, None, || Some(id("broken-default")))
        );
        assert!(
            !fallback.reopen_due_with(1_000 + TARGET_CHECK_MS + TARGET_CHECK_MS, None, || Some(
                id("broken-default")
            ))
        );
        assert!(
            !fallback.reopen_due_with(1_000 + TARGET_CHECK_MS + RETRY_MS - 1, None, || Some(id(
                "broken-default"
            )))
        );
        // Explicit user pick resets the schedule immediately.
        fallback.set_choice(Some(id("usb-dac")));
        assert!(
            fallback.reopen_due_with(1_000 + TARGET_CHECK_MS + 16, None, || Some(id("usb-dac")))
        );
    }

    /// A lost stream waiting out `RETRY_MS` on its old broken device still
    /// notices a system default change once `TARGET_CHECK_MS` elapses, rather
    /// than staying silent on the old device's retry timer.
    #[test]
    fn lost_stream_still_notices_target_change_at_target_check_ms() {
        let host = rodio::cpal::default_host().id();
        let id = |name: &str| DeviceId(host, name.into());

        let mut old = OutputHealth::for_opened(None, Some(id("bt-headset")));
        old.callback("Music")(StreamError::DeviceNotAvailable);
        assert!(old.reopen_due_with(1_000, None, || Some(id("bt-headset"))));

        let mut reopened = OutputHealth::for_opened(None, Some(id("bt-headset")));
        reopened.carry_schedule_from(&old, 1_000);
        reopened.callback("Music")(StreamError::DeviceNotAvailable);
        assert!(reopened.is_lost());

        // Before TARGET_CHECK_MS, target polling does not run.
        assert!(
            !reopened.reopen_due_with(1_000 + TARGET_CHECK_MS - 1, None, || Some(id("speakers")))
        );
        // At TARGET_CHECK_MS (well before RETRY_MS), switching default to a
        // different device wakes immediately.
        assert!(reopened.reopen_due_with(1_000 + TARGET_CHECK_MS, None, || Some(id("speakers"))));
        // If opening the new target fails, do not thrash; back off RETRY_MS.
        assert!(
            !reopened.reopen_due_with(1_000 + TARGET_CHECK_MS + TARGET_CHECK_MS, None, || Some(
                id("speakers")
            ))
        );
        assert!(
            !reopened.reopen_due_with(1_000 + TARGET_CHECK_MS + RETRY_MS - 1, None, || Some(id(
                "speakers"
            )))
        );
        assert!(
            reopened.reopen_due_with(1_000 + TARGET_CHECK_MS + RETRY_MS, None, || Some(id(
                "speakers"
            )))
        );
        // After a failed lost-device retry at next_try_ms, do not fall through
        // to target-check and retry a second time on the same tick or next frame.
        assert!(
            !reopened.reopen_due_with(1_000 + TARGET_CHECK_MS + RETRY_MS, None, || Some(id(
                "speakers"
            )))
        );
        assert!(
            !reopened.reopen_due_with(1_000 + TARGET_CHECK_MS + RETRY_MS + 16, None, || Some(id(
                "speakers"
            )))
        );
    }
}
