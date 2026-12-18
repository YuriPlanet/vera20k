//! Native audio output that can also be observed.
//!
//! Music and SFX used to open two independent CPAL streams, so nothing outside
//! the device callback could see what the player actually heard. Here both
//! players feed one rodio mixer and the single [`MixerSource`] is pulled once
//! per device period: every sample goes to the speaker and into a lock-free
//! PCM ring that the telemetry dashboard streams to its browser.
//!
//! One mix, one tap. The ring is single-producer (this callback) and
//! single-consumer (the dashboard pump), so it needs no lock and never blocks
//! the real-time thread; when it is full the newest frames are dropped, which
//! costs a fraction of a millisecond of stream audio instead of a glitch.
//!
//! The device period matches the SFX low-latency value (512 frames, ~10.7 ms
//! at 48 kHz) so short `CreditTicks` cues still reach the device before the
//! arbiter stops them. A device that refuses that period, or whose format is
//! neither f32 nor i16, leaves the caller on rodio's own sink: the tap is an
//! addition, never a reason for silence.
//!
//! Silence is applied here rather than in the players: the speaker gate
//! ([`super::speaker_gate`]) covers the window-activation edge and the "a dashboard is already playing
//! this" case, and neither of them may touch the mix the ring carries.

use std::num::NonZero;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use rodio::cpal;
use rodio::cpal::traits::{DeviceTrait, StreamTrait};
use rodio::mixer::{Mixer, MixerSource};

use super::speaker_gate::speaker_gain;

/// Stereo frames the tap keeps queued, ~0.68 s at 48 kHz. Deep enough that a
/// stalled dashboard pump never truncates live audio, shallow enough that a
/// resumed pump does not replay stale sound.
const RING_FRAMES: usize = 1 << 15;
/// Device period, the SFX low-latency value (see `sfx_buffer_frames`).
const PERIOD_FRAMES: u32 = 512;
/// Channels in the mix. The device may have more or fewer; the callback folds
/// the stereo mix into whatever the device takes.
const MIX_CHANNELS: u16 = 2;

/// Whether the process output is this module's tapped stream. When it is, the
/// players keep their volume and
/// [`set_window_active`](super::speaker_gate::set_window_active) owns the silence;
/// otherwise the players' own focus gate is the only thing that can silence
/// them, so the caller must keep using it.
pub fn device_output_live() -> bool {
    OUTPUT
        .get()
        .and_then(|cell| cell.lock().ok())
        .is_some_and(|slot| slot.is_some())
}

/// Lock-free stereo frame ring: the real-time callback writes, the dashboard
/// pump reads. One `u32` per frame keeps the pub/sub free of a length counter.
pub struct PcmRing {
    frames: Box<[AtomicU32]>,
    /// Next frame to write; only the audio callback advances it.
    head: AtomicUsize,
    /// Next frame to read; only the dashboard pump advances it.
    tail: AtomicUsize,
}

impl PcmRing {
    fn new() -> Self {
        Self {
            frames: (0..RING_FRAMES).map(|_| AtomicU32::new(0)).collect(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Write one frame, dropping it when the ring is full.
    fn push(&self, left: f32, right: f32) {
        let head = self.head.load(Ordering::Relaxed);
        if head.wrapping_sub(self.tail.load(Ordering::Acquire)) >= RING_FRAMES {
            return;
        }
        let packed = u32::from(quantize(left) as u16) << 16 | u32::from(quantize(right) as u16);
        self.frames[head & (RING_FRAMES - 1)].store(packed, Ordering::Relaxed);
        self.head.store(head.wrapping_add(1), Ordering::Release);
    }

    /// Take one frame, or `None` when the reader has caught up.
    pub fn pop(&self) -> Option<(i16, i16)> {
        let tail = self.tail.load(Ordering::Relaxed);
        if tail == self.head.load(Ordering::Acquire) {
            return None;
        }
        let packed = self.frames[tail & (RING_FRAMES - 1)].load(Ordering::Relaxed);
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        Some(((packed >> 16) as u16 as i16, packed as u16 as i16))
    }

    /// Frames waiting to be read.
    pub fn queued(&self) -> usize {
        self.head
            .load(Ordering::Acquire)
            .wrapping_sub(self.tail.load(Ordering::Acquire))
    }

    /// Drop everything queued. Used when no dashboard is listening, so audio
    /// never accumulates into a backlog that plays late.
    pub fn clear(&self) {
        let head = self.head.load(Ordering::Acquire);
        self.tail.store(head, Ordering::Release);
    }
}

/// `f32` mix sample to the 16-bit PCM the dashboard streams.
fn quantize(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
}

/// Handle to the shared output. Cheap to clone; the device stream itself lives
/// for the whole process.
#[derive(Clone)]
pub struct AudioTap {
    mixer: Mixer,
    ring: Arc<PcmRing>,
    sample_rate: u32,
}

impl AudioTap {
    /// Open the shared output on `choice` (`[VERA] AudioOutput=`, blank for
    /// the system default), or join the one already running.
    pub fn open(choice: Option<cpal::DeviceId>) -> Result<Self, String> {
        let cell = OUTPUT.get_or_init(|| Mutex::new(None));
        let mut slot = cell.lock().map_err(|_| "audio output lock poisoned")?;
        if slot.is_none() {
            *slot = Some(Shared::start(choice)?);
        }
        let shared = slot.as_ref().expect("opened above");
        Ok(Self {
            mixer: shared.mixer.clone(),
            ring: Arc::clone(&shared.ring),
            sample_rate: shared.sample_rate,
        })
    }

    /// The mix every player connects to.
    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }

    /// Frames the dashboard pump reads from.
    pub fn ring(&self) -> Arc<PcmRing> {
        Arc::clone(&self.ring)
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// The running output's ring and rate, for a consumer that is not one of
    /// the players (the dashboard audio pump). `None` before any player has
    /// opened the output.
    pub fn tap_if_open() -> Option<(Arc<PcmRing>, u32)> {
        let cell = OUTPUT.get()?;
        let slot = cell.lock().ok()?;
        let shared = slot.as_ref()?;
        Some((Arc::clone(&shared.ring), shared.sample_rate))
    }
}

struct Shared {
    mixer: Mixer,
    ring: Arc<PcmRing>,
    sample_rate: u32,
    /// Held for the process. Dropping it stops all audio.
    _stream: cpal::Stream,
}

/// The process-wide output. A closed device cannot be reopened in place, and
/// both players must mix into the same source for the tap to be the real mix.
static OUTPUT: OnceLock<Mutex<Option<Shared>>> = OnceLock::new();

/// ALSA can default to 44.1 kHz on a 48 kHz PipeWire graph. Resampling
/// our 512-frame periods there can leave the output in repeated underruns
/// (RustAudio/cpal#1250). Keep the selected device, channels and format.
fn open_linux_output<T, R>(
    default: &cpal::SupportedStreamConfig,
    ranges: impl FnOnce() -> R,
    mut open: impl FnMut(&cpal::SupportedStreamConfig) -> Result<T, String>,
) -> Result<T, String>
where
    R: IntoIterator<Item = cpal::SupportedStreamConfigRange>,
{
    if default.sample_rate() == 44_100
        && let Some(preferred) = ranges().into_iter().find_map(|range| {
            if range.channels() != default.channels()
                || range.sample_format() != default.sample_format()
            {
                return None;
            }
            if let cpal::SupportedBufferSize::Range { min, max } = *range.buffer_size()
                && !(min..=max).contains(&PERIOD_FRAMES)
            {
                return None;
            }
            range.try_with_sample_rate(48_000)
        })
    {
        match open(&preferred) {
            Ok(output) => return Ok(output),
            Err(error) => log::warn!("Could not open 48 kHz audio ({error}), retrying at 44.1 kHz"),
        }
    }
    open(default)
}

impl Shared {
    fn start(choice: Option<cpal::DeviceId>) -> Result<Self, String> {
        // The Options pick or the system default (`[VERA] AudioOutput=`,
        // `audio::output_health`), so the tap lands on the device the players
        // would have opened.
        let (health, device) = crate::audio::output_health::OutputHealth::for_choice(choice);
        let device = device.ok_or_else(|| "no default output device".to_owned())?;
        let supported = device
            .default_output_config()
            .map_err(|error| format!("output config: {error}"))?;
        let open =
            |config: &cpal::SupportedStreamConfig| Self::start_stream(&device, &health, config);
        if cfg!(target_os = "linux") {
            open_linux_output(
                &supported,
                || device.supported_output_configs().into_iter().flatten(),
                open,
            )
        } else {
            open(&supported)
        }
    }

    fn start_stream(
        device: &cpal::Device,
        health: &crate::audio::output_health::OutputHealth,
        supported: &cpal::SupportedStreamConfig,
    ) -> Result<Self, String> {
        let sample_rate = supported.sample_rate();
        let channels = supported.channels();
        let format = supported.sample_format();
        let rate = NonZero::new(sample_rate).ok_or_else(|| "zero sample rate".to_owned())?;
        let (mixer, mut source) =
            rodio::mixer::mixer(NonZero::new(MIX_CHANNELS).expect("two channels"), rate);
        let ring = Arc::new(PcmRing::new());
        let config = cpal::StreamConfig {
            channels,
            sample_rate,
            buffer_size: cpal::BufferSize::Fixed(PERIOD_FRAMES),
        };
        let error_callback = health.callback("Shared");
        let writer = Arc::clone(&ring);
        let stream = match format {
            cpal::SampleFormat::F32 => device.build_output_stream(
                &config,
                move |data: &mut [f32], _| fill_f32(data, channels, &mut source, &writer),
                error_callback,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                &config,
                move |data: &mut [i16], _| fill_i16(data, channels, &mut source, &writer),
                error_callback,
                None,
            ),
            other => {
                return Err(format!("unsupported sample format {other:?}"));
            }
        }
        .map_err(|error| format!("build output stream: {error}"))?;
        stream
            .play()
            .map_err(|error| format!("start output stream: {error}"))?;
        log::info!(
            "Shared audio output: {PERIOD_FRAMES}-frame periods, {channels} ch {sample_rate} Hz {format:?}, tap ring {} frames",
            RING_FRAMES
        );
        Ok(Self {
            mixer,
            ring,
            sample_rate,
            _stream: stream,
        })
    }
}

/// Pull one device period from the mix, write it to the device, and copy it
/// into the ring. Runs on the real-time thread: no allocation, no lock, no
/// logging.
///
/// The ring takes the mix *before* the speaker gate, so a deactivated window
/// or a listening dashboard never changes what the stream carries — the
/// dashboard has its own volume control.
fn fill_f32(
    data: &mut [f32],
    channels: cpal::ChannelCount,
    source: &mut MixerSource,
    ring: &PcmRing,
) {
    let gain = speaker_gain();
    for frame in data.chunks_mut(channels as usize) {
        let (left, right) = next_stereo(source);
        match frame {
            [mono] => *mono = (left + right) * 0.5 * gain,
            [l, r, rest @ ..] => {
                *l = left * gain;
                *r = right * gain;
                rest.fill(0.0);
            }
            [] => {}
        }
        ring.push(left, right);
    }
}

/// Same as [`fill_f32`] for devices that take 16-bit output.
fn fill_i16(
    data: &mut [i16],
    channels: cpal::ChannelCount,
    source: &mut MixerSource,
    ring: &PcmRing,
) {
    let gain = speaker_gain();
    for frame in data.chunks_mut(channels as usize) {
        let (left, right) = next_stereo(source);
        match frame {
            [mono] => *mono = quantize((left + right) * 0.5 * gain),
            [l, r, rest @ ..] => {
                *l = quantize(left * gain);
                *r = quantize(right * gain);
                rest.fill(0);
            }
            [] => {}
        }
        ring.push(left, right);
    }
}

/// One stereo frame from the mix. A finished mix reads as silence.
fn next_stereo(source: &mut MixerSource) -> (f32, f32) {
    (source.next().unwrap_or(0.0), source.next().unwrap_or(0.0))
}

/// The output a player holds: the shared tapped mixer, or rodio's own sink
/// when the tap could not open. Every player that can reach the tap must use
/// it, or the stream carries only part of the mix.
pub enum SharedOutput {
    Tap(AudioTap),
    Device(rodio::MixerDeviceSink),
}

impl SharedOutput {
    /// The shared tapped output, or rodio's own sink when the tap could not
    /// open. `choice` is the Options device pick.
    pub fn open(choice: Option<rodio::cpal::DeviceId>) -> Option<Self> {
        open_tap(choice).or_else(|| {
            rodio::DeviceSinkBuilder::open_default_sink()
                .map_err(|error| log::warn!("Default audio sink unavailable: {error}"))
                .ok()
                .map(Self::Device)
        })
    }

    pub fn mixer(&self) -> &Mixer {
        match self {
            Self::Tap(tap) => tap.mixer(),
            Self::Device(device) => device.mixer(),
        }
    }
}

#[cfg(not(test))]
fn open_tap(choice: Option<cpal::DeviceId>) -> Option<SharedOutput> {
    match AudioTap::open(choice) {
        Ok(tap) => {
            log::info!("Audio output is shared and tapped for the dashboard");
            Some(SharedOutput::Tap(tap))
        }
        Err(error) => {
            log::warn!("Shared audio output unavailable ({error}); using the default sink");
            None
        }
    }
}

/// Tests open and close devices on short-lived threads, where CPAL's cached
/// COM apartment can outlive them; they keep the plain sink.
#[cfg(test)]
fn open_tap(_choice: Option<cpal::DeviceId>) -> Option<SharedOutput> {
    None
}

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;
    use cpal::{SampleFormat, SupportedBufferSize, SupportedStreamConfigRange};

    fn stereo(min: u32, max: u32) -> SupportedStreamConfigRange {
        SupportedStreamConfigRange::new(
            2,
            min,
            max,
            SupportedBufferSize::Unknown,
            SampleFormat::F32,
        )
    }

    #[test]
    fn linux_prefers_48khz_for_a_matching_output_even_in_a_separate_range() {
        let default = stereo(44_100, 44_100).with_sample_rate(44_100);
        for ranges in [
            vec![stereo(8_000, 192_000)],
            vec![stereo(44_100, 44_100), stereo(48_000, 48_000)],
        ] {
            let config =
                open_linux_output(&default, || ranges, |config| Ok(config.clone())).unwrap();
            assert_eq!(config.sample_rate(), 48_000);
            assert_eq!(config.channels(), default.channels());
            assert_eq!(config.sample_format(), default.sample_format());
        }
    }

    #[test]
    fn linux_keeps_the_default_if_no_compatible_48khz_period_is_available() {
        let default = stereo(44_100, 44_100).with_sample_rate(44_100);
        let only = |channels, format, size| {
            SupportedStreamConfigRange::new(channels, 48_000, 48_000, size, format)
        };
        for ranges in [
            vec![],
            vec![stereo(44_100, 44_100)],
            vec![only(1, SampleFormat::F32, SupportedBufferSize::Unknown)],
            vec![only(2, SampleFormat::I16, SupportedBufferSize::Unknown)],
            vec![only(
                2,
                SampleFormat::F32,
                SupportedBufferSize::Range {
                    min: 1024,
                    max: 4096,
                },
            )],
        ] {
            let result = open_linux_output(&default, || ranges, |c| Ok(c.sample_rate()));
            assert_eq!(result, Ok(44_100));
        }
    }

    #[test]
    fn linux_retries_the_original_rate_when_an_advertised_rate_fails_to_open() {
        let range = stereo(44_100, 48_000);
        let default = range.with_sample_rate(44_100);
        let mut attempts = Vec::new();
        let result = open_linux_output(
            &default,
            || [range],
            |config| {
                attempts.push(config.sample_rate());
                if config == &default {
                    Ok(())
                } else {
                    Err("busy".to_owned())
                }
            },
        );
        assert_eq!(result, Ok(()));
        assert_eq!(attempts, [48_000, 44_100]);
    }

    #[test]
    fn linux_uses_a_matching_i16_output_and_propagates_the_last_failure() {
        let range = SupportedStreamConfigRange::new(
            2,
            44_100,
            48_000,
            SupportedBufferSize::Range { min: 128, max: 512 },
            SampleFormat::I16,
        );
        let default = range.with_sample_rate(44_100);
        let mut attempts = Vec::new();
        let result = open_linux_output(
            &default,
            || [range],
            |config| {
                attempts.push(config.sample_rate());
                Err::<(), _>(format!("refused {}", config.sample_rate()))
            },
        );
        assert_eq!(attempts, [48_000, 44_100]);
        assert_eq!(result, Err("refused 44100".to_owned()));
    }

    #[test]
    fn linux_leaves_other_device_defaults_alone() {
        for rate in [48_000, 96_000] {
            let default = stereo(8_000, 192_000).with_sample_rate(rate);
            let result = open_linux_output(
                &default,
                || -> Vec<SupportedStreamConfigRange> { panic!("unexpected device query") },
                |config| Ok(config.sample_rate()),
            );
            assert_eq!(result, Ok(rate));
        }
    }

    #[test]
    fn ring_returns_frames_in_order_and_drops_when_full() {
        let ring = PcmRing::new();
        ring.push(0.5, -0.5);
        ring.push(-0.25, 0.25);
        assert_eq!(ring.queued(), 2);
        assert_eq!(ring.pop(), Some((16383, -16383)));
        assert_eq!(ring.pop(), Some((-8191, 8191)));
        assert_eq!(ring.pop(), None);
    }

    #[test]
    fn ring_keeps_the_frames_it_already_accepted_when_it_overflows() {
        let ring = PcmRing::new();
        for _ in 0..RING_FRAMES + 8 {
            ring.push(1.0, 1.0);
        }
        // A full ring rejects new frames rather than overwriting unread ones.
        assert_eq!(ring.queued(), RING_FRAMES);
        ring.clear();
        assert_eq!(ring.queued(), 0);
    }

    #[test]
    fn quantize_clamps_out_of_range_samples() {
        assert_eq!(quantize(2.0), i16::MAX);
        assert_eq!(quantize(-2.0), -i16::MAX);
        assert_eq!(quantize(0.0), 0);
    }
}
