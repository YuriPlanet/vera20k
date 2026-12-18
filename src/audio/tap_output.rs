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
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use rodio::cpal;
use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rodio::mixer::{Mixer, MixerSource};

use super::output_health::{OutputHealth, target_id};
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
        .is_some_and(|slot| slot.is_live())
}

/// Lock-free stereo frame ring: the real-time callback writes, the dashboard
/// pump reads. One `u32` per frame keeps the pub/sub free of a length counter.
pub struct PcmRing {
    frames: Box<[AtomicU32]>,
    /// Next frame to write; only the audio callback advances it.
    head: AtomicUsize,
    /// Next frame to read; only the dashboard pump advances it.
    tail: AtomicUsize,
    /// Set once the stream feeding this ring has stopped and will push no more
    /// frames, so consumers switch to the replacement output's ring.
    closed: AtomicBool,
}

impl PcmRing {
    fn new() -> Self {
        Self {
            frames: (0..RING_FRAMES).map(|_| AtomicU32::new(0)).collect(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
        }
    }

    /// Mark this ring permanently finished once its producer stream has stopped.
    fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    /// Whether the stream feeding this ring has stopped and been retired.
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new_for_test() -> Self {
        Self::new()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn push_for_test(&self, left: f32, right: f32) {
        self.push(left, right);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn close_for_test(&self) {
        self.close();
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

/// Handle to one generation of the shared output. Cheap to clone; the
/// underlying device stream lives in `OUTPUT` until the device is lost or
/// moves to another output.
#[derive(Clone)]
pub struct AudioTap {
    generation: u64,
    live_generation: Arc<AtomicU64>,
    mixer: Mixer,
    ring: Arc<PcmRing>,
    sample_rate: u32,
    opened_on: Option<cpal::DeviceId>,
    lost: Arc<AtomicBool>,
}

impl AudioTap {
    /// Open the shared output on `choice` (`[VERA] AudioOutput=`, blank for
    /// the system default), replacing a lost or stale stream, or join the
    /// live one already running on that target.
    pub fn open(choice: Option<cpal::DeviceId>) -> Result<Self, String> {
        let cell = OUTPUT.get_or_init(|| Mutex::new(SharedSlot::new()));
        let mut slot = cell.lock().map_err(|_| "audio output lock poisoned")?;
        slot.open_with(choice, target_id, Shared::start)
    }

    /// The active generation when another player has already installed a newer
    /// live shared stream, or `None` when this handle is current or no tap
    /// stream is running.
    pub fn newer_generation(&self) -> Option<u64> {
        let live = self.live_generation.load(Ordering::Acquire);
        (live != 0 && live != self.generation).then_some(live)
    }

    pub(crate) fn opened_on(&self) -> Option<&cpal::DeviceId> {
        self.opened_on.as_ref()
    }

    pub(crate) fn lost_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.lost)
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
    /// opened the output or while no live tap stream is running.
    pub fn tap_if_open() -> Option<(Arc<PcmRing>, u32)> {
        let cell = OUTPUT.get()?;
        let slot = cell.lock().ok()?;
        slot.tap_if_open()
    }
}

struct Shared<S> {
    generation: u64,
    mixer: Mixer,
    ring: Arc<PcmRing>,
    sample_rate: u32,
    /// The device this stream opened on and whether its error callback
    /// reported it gone or invalidated.
    health: OutputHealth,
    /// Held while this stream is live. Dropped first in [`Drop`] so the audio
    /// callback stops and drops its [`MixerSource`] (triggering any music
    /// handback) before consumers observe the ring closed or stream lost.
    stream: Option<S>,
}

impl<S> Drop for Shared<S> {
    fn drop(&mut self) {
        self.stream = None;
        self.ring.close();
        self.health.mark_lost();
    }
}

struct SharedSlot<S> {
    next_generation: u64,
    /// `0` when no shared tap stream is running; otherwise the active stream's
    /// nonzero generation.
    live_generation: Arc<AtomicU64>,
    active: Option<Shared<S>>,
}

impl<S> SharedSlot<S> {
    fn new() -> Self {
        Self {
            next_generation: 1,
            live_generation: Arc::new(AtomicU64::new(0)),
            active: None,
        }
    }

    fn is_live(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|shared| !shared.health.is_lost())
    }

    #[cfg(any(not(test), tests_audio))]
    fn live_generation(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.live_generation)
    }

    #[cfg(any(not(test), tests_audio))]
    fn join_live(&self) -> Option<AudioTap> {
        let shared = self
            .active
            .as_ref()
            .filter(|shared| !shared.health.is_lost())?;
        Some(self.handle(shared))
    }

    fn tap_if_open(&self) -> Option<(Arc<PcmRing>, u32)> {
        let shared = self.active.as_ref()?;
        Some((Arc::clone(&shared.ring), shared.sample_rate))
    }

    fn handle(&self, shared: &Shared<S>) -> AudioTap {
        AudioTap {
            generation: shared.generation,
            live_generation: Arc::clone(&self.live_generation),
            mixer: shared.mixer.clone(),
            ring: Arc::clone(&shared.ring),
            sample_rate: shared.sample_rate,
            opened_on: shared.health.opened_on().cloned(),
            lost: shared.health.lost_flag(),
        }
    }

    fn take_active(&mut self) -> Option<Shared<S>> {
        self.live_generation.store(0, Ordering::Release);
        self.active.take()
    }

    fn install_active(&mut self, shared: Shared<S>) -> AudioTap {
        let generation = shared.generation;
        let tap = self.handle(&shared);
        let old = self.active.replace(shared);
        self.live_generation.store(generation, Ordering::Release);
        // Drop the replaced stream synchronously before returning so its
        // MixerSource drops any active music stream and hands the remainder
        // back before the caller moves to the new mixer.
        drop(old);
        tap
    }

    fn open_with(
        &mut self,
        choice: Option<cpal::DeviceId>,
        resolve_target: impl FnOnce(Option<&cpal::DeviceId>) -> Option<cpal::DeviceId>,
        start: impl FnOnce(Option<cpal::DeviceId>, u64) -> Result<Shared<S>, String>,
    ) -> Result<AudioTap, String> {
        if let Some(shared) = self.active.as_ref() {
            if shared.health.is_lost() {
                // Release the dead stream first so reopening the same device
                // does not contend with a stale handle.
                log::info!("Shared audio output reopening after lost device");
                drop(self.take_active());
            } else if shared.health.stale_with(|| resolve_target(choice.as_ref())) {
                // Keep the live stream running if opening the new device fails;
                // only replace it once the new stream is playing.
                log::info!("Shared audio output moving to the current output device");
                let generation = self.next_generation;
                let started = start(choice, generation)?;
                self.next_generation = generation.checked_add(1).unwrap_or(1);
                return Ok(self.install_active(started));
            } else {
                return Ok(self.handle(shared));
            }
        }
        let generation = self.next_generation;
        let started = start(choice, generation)?;
        self.next_generation = generation.checked_add(1).unwrap_or(1);
        Ok(self.install_active(started))
    }

    #[cfg(any(not(test), tests_audio))]
    fn retire_if_stale(
        &mut self,
        choice: Option<&cpal::DeviceId>,
        resolve_target: impl FnOnce(Option<&cpal::DeviceId>) -> Option<cpal::DeviceId>,
    ) {
        if self
            .active
            .as_ref()
            .is_some_and(|shared| shared.health.stale_with(|| resolve_target(choice)))
        {
            drop(self.take_active());
        }
    }
}

/// The process-wide output. Both players mix into the same source so the
/// dashboard tap carries the real mix; [`AudioTap::open`] replaces the stream
/// when the device is lost or the target output moves.
static OUTPUT: OnceLock<Mutex<SharedSlot<cpal::Stream>>> = OnceLock::new();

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

struct StartedStream {
    mixer: Mixer,
    ring: Arc<PcmRing>,
    sample_rate: u32,
    health: OutputHealth,
    stream: cpal::Stream,
}

impl Shared<cpal::Stream> {
    fn start(choice: Option<cpal::DeviceId>, generation: u64) -> Result<Self, String> {
        // The Options pick or the system default (`[VERA] AudioOutput=`,
        // `audio::output_health`), so the tap lands on the device the players
        // would have opened.
        let (template, device) = OutputHealth::for_choice(choice);
        let device = device.ok_or_else(|| "no default output device".to_owned())?;
        let supported = device
            .default_output_config()
            .map_err(|error| format!("output config: {error}"))?;
        let resolved_choice = template.choice();
        let opened_on = template.opened_on().cloned();
        let open = |config: &cpal::SupportedStreamConfig| {
            // Give each open attempt (e.g. Linux 48 kHz -> 44.1 kHz retry) a
            // fresh `OutputHealth` so a failed attempt cannot poison the next
            // attempt's `lost` flag.
            let health = OutputHealth::for_opened(resolved_choice.clone(), opened_on.clone());
            Self::start_stream(&device, health, config)
        };
        let started = if cfg!(target_os = "linux") {
            open_linux_output(
                &supported,
                || device.supported_output_configs().into_iter().flatten(),
                open,
            )
        } else {
            open(&supported)
        }?;
        Ok(Self {
            generation,
            mixer: started.mixer,
            ring: started.ring,
            sample_rate: started.sample_rate,
            health: started.health,
            stream: Some(started.stream),
        })
    }

    fn start_stream(
        device: &cpal::Device,
        health: OutputHealth,
        supported: &cpal::SupportedStreamConfig,
    ) -> Result<StartedStream, String> {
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
        Ok(StartedStream {
            mixer,
            ring,
            sample_rate,
            health,
            stream,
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
    Device(rodio::MixerDeviceSink, Arc<AtomicU64>),
}

#[derive(Debug, PartialEq, Eq)]
enum ResolvedOutput<T, D> {
    Tap(T),
    Device(D),
}

fn device_newer_generation(live_generation: &AtomicU64) -> Option<u64> {
    let live = live_generation.load(Ordering::Acquire);
    (live != 0).then_some(live)
}

fn resolve_shared_output<T, D>(
    allow_other_device_fallback: bool,
    open_tap: impl FnOnce() -> Option<T>,
    open_target_fallback: impl FnOnce() -> Option<D>,
    join_live_tap: impl FnOnce() -> Option<T>,
    open_other_fallback: impl FnOnce() -> Option<D>,
    retire_stale_tap: impl FnOnce(),
) -> Option<ResolvedOutput<T, D>> {
    if let Some(tap) = open_tap() {
        return Some(ResolvedOutput::Tap(tap));
    }
    if let Some(device) = open_target_fallback() {
        retire_stale_tap();
        return Some(ResolvedOutput::Device(device));
    }
    if allow_other_device_fallback {
        // Prefer joining a preserved live shared tap (e.g. a sibling left
        // behind on a retired generation when the default raced to a broken
        // endpoint) over scanning an unrelated standalone fallback device.
        if let Some(tap) = join_live_tap() {
            return Some(ResolvedOutput::Tap(tap));
        }
        if let Some(device) = open_other_fallback() {
            return Some(ResolvedOutput::Device(device));
        }
    }
    None
}

impl SharedOutput {
    /// The shared tapped output, or rodio's own sink when the tap could not
    /// open. `health` is bound to the shared stream's error flag and device
    /// when tapped, or supplies the fallback sink's error callback and tracks
    /// whichever device actually opened.
    ///
    /// When `allow_other_device_fallback` is `false` (moving off an already
    /// live output to a new target device), failure to open `device` leaves
    /// the current output untouched instead of silently falling back to a
    /// different device.
    pub fn open(
        health: &mut OutputHealth,
        device: Option<cpal::Device>,
        label: &'static str,
        allow_other_device_fallback: bool,
    ) -> Option<Self> {
        let choice = health.choice();
        let target_health: &OutputHealth = health;
        match resolve_shared_output(
            allow_other_device_fallback,
            || open_tap(choice.clone()),
            || open_target_fallback_sink(target_health, device, label).map(|sink| (sink, None)),
            join_live_tap,
            || {
                open_other_fallback_sink(choice.clone(), label)
                    .map(|(sink, candidate_health)| (sink, Some(candidate_health)))
            },
            || retire_tap_if_stale(choice.as_ref()),
        )? {
            ResolvedOutput::Tap(tap) => {
                health.attach_shared(tap.opened_on().cloned(), tap.lost_flag());
                Some(Self::Tap(tap))
            }
            ResolvedOutput::Device((sink, replacement_health)) => {
                if let Some(replacement) = replacement_health {
                    *health = replacement;
                }
                Some(Self::Device(sink, live_generation_counter()))
            }
        }
    }

    /// Whether this player currently rides the shared tapped output (whose
    /// speaker callback enforces `speaker_gate`) rather than an untapped
    /// fallback sink.
    pub fn uses_tapped_output(&self) -> bool {
        matches!(self, Self::Tap(_))
    }

    pub fn newer_generation(&self) -> Option<u64> {
        match self {
            Self::Tap(tap) => tap.newer_generation(),
            Self::Device(_, live_generation) => device_newer_generation(live_generation),
        }
    }

    pub fn mixer(&self) -> &Mixer {
        match self {
            Self::Tap(tap) => tap.mixer(),
            Self::Device(device, _) => device.mixer(),
        }
    }
}

fn open_sink_on_device(
    device: cpal::Device,
    health: &OutputHealth,
    label: &'static str,
) -> Result<rodio::MixerDeviceSink, rodio::DeviceSinkError> {
    let mut sink = rodio::DeviceSinkBuilder::from_device(device)?
        .with_error_callback(health.callback(label))
        .open_sink_or_fallback()?;
    // Rodio's drop message can panic when stderr is a closed pipe.
    sink.log_on_drop(false);
    Ok(sink)
}

fn open_target_fallback_sink(
    health: &OutputHealth,
    device: Option<cpal::Device>,
    label: &'static str,
) -> Option<rodio::MixerDeviceSink> {
    let device = device?;
    open_sink_on_device(device, health, label)
        .map_err(|error| log::warn!("Target audio sink unavailable: {error}"))
        .ok()
}

/// Startup or lost-device recovery: scan non-null output devices ourselves so
/// every candidate carries `health`'s error callback and reports the device
/// that actually opened.
fn open_other_fallback_sink(
    choice: Option<cpal::DeviceId>,
    label: &'static str,
) -> Option<(rodio::MixerDeviceSink, OutputHealth)> {
    let devices = cpal::default_host()
        .output_devices()
        .map_err(|error| log::warn!("Could not enumerate fallback audio devices: {error}"))
        .ok()?;
    for candidate in devices {
        let is_null = candidate
            .description()
            .ok()
            .and_then(|desc| desc.driver().map(|driver| driver == "null"))
            .unwrap_or(false);
        if is_null {
            continue;
        }
        let candidate_id = candidate.id().ok();
        let candidate_health = OutputHealth::for_opened(choice.clone(), candidate_id);
        if let Ok(sink) = open_sink_on_device(candidate, &candidate_health, label) {
            return Some((sink, candidate_health));
        }
    }
    log::warn!("Default audio sink unavailable: no usable output device");
    None
}

#[cfg(not(test))]
fn open_tap(choice: Option<cpal::DeviceId>) -> Option<AudioTap> {
    match AudioTap::open(choice) {
        Ok(tap) => {
            log::info!("Audio output is shared and tapped for the dashboard");
            Some(tap)
        }
        Err(error) => {
            log::warn!("Shared audio output unavailable ({error}); using the default sink");
            None
        }
    }
}

#[cfg(not(test))]
fn join_live_tap() -> Option<AudioTap> {
    let cell = OUTPUT.get()?;
    let slot = cell.lock().ok()?;
    slot.join_live()
}

#[cfg(not(test))]
fn live_generation_counter() -> Arc<AtomicU64> {
    let cell = OUTPUT.get_or_init(|| Mutex::new(SharedSlot::new()));
    let slot = cell.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    slot.live_generation()
}

#[cfg(not(test))]
fn retire_tap_if_stale(choice: Option<&cpal::DeviceId>) {
    if let Some(cell) = OUTPUT.get()
        && let Ok(mut slot) = cell.lock()
    {
        slot.retire_if_stale(choice, target_id);
    }
}

/// Tests open and close devices on short-lived threads, where CPAL's cached
/// COM apartment can outlive them; they keep the plain sink.
#[cfg(test)]
fn open_tap(_choice: Option<cpal::DeviceId>) -> Option<AudioTap> {
    None
}

#[cfg(test)]
fn join_live_tap() -> Option<AudioTap> {
    None
}

#[cfg(test)]
fn live_generation_counter() -> Arc<AtomicU64> {
    Arc::new(AtomicU64::new(0))
}

#[cfg(test)]
fn retire_tap_if_stale(_choice: Option<&cpal::DeviceId>) {}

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

    struct FakeStream {
        on_drop: Option<Box<dyn FnOnce() + Send>>,
        _source: MixerSource,
    }

    impl Drop for FakeStream {
        fn drop(&mut self) {
            if let Some(on_drop) = self.on_drop.take() {
                on_drop();
            }
        }
    }

    fn device_id(name: &str) -> cpal::DeviceId {
        cpal::DeviceId(cpal::default_host().id(), name.into())
    }

    fn fake_shared(
        generation: u64,
        choice: Option<cpal::DeviceId>,
        opened_on: Option<cpal::DeviceId>,
        sample_rate: u32,
        on_drop: impl FnOnce() + Send + 'static,
    ) -> Shared<FakeStream> {
        let rate = NonZero::new(sample_rate).unwrap();
        let (mixer, source) =
            rodio::mixer::mixer(NonZero::new(MIX_CHANNELS).expect("two channels"), rate);
        Shared {
            generation,
            mixer,
            ring: Arc::new(PcmRing::new()),
            sample_rate,
            health: OutputHealth::for_opened(choice, opened_on),
            stream: Some(FakeStream {
                on_drop: Some(Box::new(on_drop)),
                _source: source,
            }),
        }
    }

    #[test]
    fn shared_slot_joins_live_stream_when_target_is_unchanged() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let mut starts = 0usize;
        let speakers = device_id("speakers");

        let tap1 = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |choice, generation| {
                    starts += 1;
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(speakers.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();
        let tap2 = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |_, _| panic!("second player must join the running stream"),
            )
            .unwrap();

        assert_eq!(starts, 1);
        assert!(slot.is_live());
        assert!(Arc::ptr_eq(&tap1.ring(), &tap2.ring()));
        assert_eq!(tap1.newer_generation(), None);
        assert_eq!(tap2.newer_generation(), None);
        let (tap_ring, tap_rate) = slot.tap_if_open().expect("tap live");
        assert!(Arc::ptr_eq(&tap1.ring(), &tap_ring));
        assert_eq!(tap_rate, 48_000);
    }

    #[test]
    fn shared_slot_moves_to_new_default_closes_old_ring_and_wakes_other_player() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let speakers = device_id("speakers");
        let headset = device_id("headset");
        let stream1_dropped = Arc::new(AtomicBool::new(false));
        let stream1_flag = Arc::clone(&stream1_dropped);

        let tap1 = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(speakers.clone()),
                        48_000,
                        move || stream1_flag.store(true, Ordering::Release),
                    ))
                },
            )
            .unwrap();
        let tap2_old = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |_, _| panic!("second player joins generation 1"),
            )
            .unwrap();

        // System default switches to headset (44.1 kHz). First player reopens.
        let tap1_moved = slot
            .open_with(
                None,
                |_| Some(headset.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(headset.clone()),
                        44_100,
                        || {},
                    ))
                },
            )
            .unwrap();

        assert!(
            stream1_dropped.load(Ordering::Acquire),
            "replaced stream must drop synchronously before open returns"
        );
        assert!(tap1.ring().is_closed(), "old tap ring must be closed");
        assert!(!tap1_moved.ring().is_closed());
        assert!(!Arc::ptr_eq(&tap1.ring(), &tap1_moved.ring()));
        assert_eq!(tap1_moved.sample_rate(), 44_100);
        assert_eq!(tap1_moved.opened_on(), Some(&headset));
        assert_eq!(
            tap2_old.newer_generation(),
            Some(2),
            "other player must be woken immediately to join the new generation"
        );
        assert_eq!(tap1_moved.newer_generation(), None);

        // Dashboard tap sees the replacement ring and sample rate.
        let (tap_ring, tap_rate) = slot.tap_if_open().expect("new tap live");
        assert!(Arc::ptr_eq(&tap_ring, &tap1_moved.ring()));
        assert_eq!(tap_rate, 44_100);

        // Second player joins generation 2 without reopening the device.
        let tap2_moved = slot
            .open_with(
                None,
                |_| Some(headset.clone()),
                |_, _| panic!("second player must join generation 2"),
            )
            .unwrap();
        assert!(Arc::ptr_eq(&tap1_moved.ring(), &tap2_moved.ring()));
        assert_eq!(tap2_moved.newer_generation(), None);
    }

    #[test]
    fn shared_slot_reopens_after_invalidation_on_the_same_device_dropping_dead_stream_first() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let speakers = device_id("speakers");
        let events = Arc::new(Mutex::new(Vec::<&'static str>::new()));
        let drop_events = Arc::clone(&events);

        let tap1 = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(speakers.clone()),
                        48_000,
                        move || drop_events.lock().unwrap().push("drop-1"),
                    ))
                },
            )
            .unwrap();
        let tap2_old = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |_, _| panic!("joins gen 1"),
            )
            .unwrap();

        // Simulate CPAL reporting StreamInvalidated on the same device id.
        let mut player1_health = OutputHealth::default();
        player1_health.attach_shared(tap1.opened_on().cloned(), tap1.lost_flag());
        let mut player2_health = OutputHealth::default();
        player2_health.attach_shared(tap2_old.opened_on().cloned(), tap2_old.lost_flag());
        slot.active.as_ref().unwrap().health.callback("Shared")(
            cpal::StreamError::StreamInvalidated,
        );
        assert!(player1_health.is_lost());
        assert!(player2_health.is_lost());

        let start_events = Arc::clone(&events);
        let tap1_reopened = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |choice, generation| {
                    start_events.lock().unwrap().push("start-2");
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(speakers.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();

        assert_eq!(
            *events.lock().unwrap(),
            vec!["drop-1", "start-2"],
            "a lost stream must be dropped before reopening the same device"
        );
        assert!(tap1.ring().is_closed());
        assert_eq!(tap2_old.newer_generation(), Some(2));
        assert!(!tap1_reopened.lost_flag().load(Ordering::Acquire));
    }

    #[test]
    fn shared_slot_clears_active_stream_when_no_device_remains_and_recovers_on_reconnect() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let headset = device_id("headset");

        let tap1 = slot
            .open_with(
                None,
                |_| Some(headset.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(headset.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();
        let tap2 = slot
            .open_with(
                None,
                |_| Some(headset.clone()),
                |_, _| panic!("joins gen 1"),
            )
            .unwrap();

        // Device unplugged and no other device exists.
        slot.active.as_ref().unwrap().health.callback("Shared")(
            cpal::StreamError::DeviceNotAvailable,
        );
        let err = slot.open_with(
            None,
            |_| None,
            |_, _| Err("no default output device".to_owned()),
        );
        assert!(err.is_err());
        assert!(!slot.is_live());
        assert!(slot.tap_if_open().is_none());
        assert!(tap1.ring().is_closed());
        assert_eq!(
            tap2.newer_generation(),
            None,
            "no newer stream exists yet, so the other player keeps normal retry backoff"
        );
        assert!(
            tap2.lost_flag().load(Ordering::Acquire),
            "other player's attached health still knows the stream is lost"
        );

        // Same headset plugged back in later: recovery succeeds and wakes the other player.
        let tap1_back = slot
            .open_with(
                None,
                |_| Some(headset.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(headset.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();
        assert!(slot.is_live());
        assert_eq!(tap2.newer_generation(), Some(2));
        assert_eq!(tap1_back.newer_generation(), None);
    }

    #[test]
    fn shared_slot_preserves_live_stream_on_failed_move_until_retired_for_fallback() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let speakers = device_id("speakers");
        let usb_dac = device_id("usb-dac");

        let tap1 = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(speakers.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();
        let tap2 = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |_, _| panic!("joins gen 1"),
            )
            .unwrap();

        // Moving to a device that refuses 512-frame fixed periods fails open_with
        // without killing the live stream if the fallback also fails.
        let err = slot.open_with(
            None,
            |_| Some(usb_dac.clone()),
            |_, _| Err("buffer size unsupported".to_owned()),
        );
        assert!(err.is_err());
        assert!(slot.is_live());
        assert!(!tap1.ring().is_closed());
        assert!(!tap2.lost_flag().load(Ordering::Acquire));

        // Once the fallback sink succeeds on `usb_dac`, retiring the stale tap
        // tears down the old stream and marks it lost for the other player.
        slot.retire_if_stale(None, |_| Some(usb_dac.clone()));
        assert!(!slot.is_live());
        assert!(slot.tap_if_open().is_none());
        assert!(tap1.ring().is_closed());
        assert!(tap2.lost_flag().load(Ordering::Acquire));
    }

    #[test]
    fn replacing_shared_stream_drops_old_mixer_source_for_music_handback_before_returning() {
        struct HandbackSource {
            tx: Option<std::sync::mpsc::SyncSender<u32>>,
        }
        impl Drop for HandbackSource {
            fn drop(&mut self) {
                if let Some(tx) = self.tx.take() {
                    let _ = tx.try_send(42);
                }
            }
        }
        impl Iterator for HandbackSource {
            type Item = f32;
            fn next(&mut self) -> Option<f32> {
                Some(0.0)
            }
        }
        impl rodio::Source for HandbackSource {
            fn current_span_len(&self) -> Option<usize> {
                None
            }
            fn channels(&self) -> NonZero<u16> {
                NonZero::new(2).unwrap()
            }
            fn sample_rate(&self) -> NonZero<u32> {
                NonZero::new(48_000).unwrap()
            }
            fn total_duration(&self) -> Option<std::time::Duration> {
                None
            }
        }

        let mut slot = SharedSlot::<FakeStream>::new();
        let speakers = device_id("speakers");
        let headset = device_id("headset");
        let tap1 = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(speakers.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();

        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        tap1.mixer().add(HandbackSource { tx: Some(tx) });
        // Pull one sample so MixerSource owns HandbackSource inside stream 1.
        let _ = slot
            .active
            .as_mut()
            .unwrap()
            .stream
            .as_mut()
            .unwrap()
            ._source
            .next();
        assert!(rx.try_recv().is_err());

        let _tap2 = slot
            .open_with(
                None,
                |_| Some(headset.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(headset.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();
        assert_eq!(
            rx.try_recv(),
            Ok(42),
            "MusicStream handback must already be queued before MusicPlayer::move_to runs"
        );
    }

    #[test]
    fn shared_output_fallback_policy_protects_live_tap_from_other_device_fallback() {
        // 1. Tap succeeds: never touches fallbacks or retirement.
        let mut retired = false;
        let out = resolve_shared_output(
            false,
            || Some("tap"),
            || -> Option<&'static str> { panic!("target fallback must not run") },
            || panic!("join_live_tap must not run"),
            || -> Option<&'static str> { panic!("other fallback must not run") },
            || retired = true,
        );
        assert_eq!(out, Some(ResolvedOutput::Tap("tap")));
        assert!(!retired);

        // 2. Tap fails on a new target, target fallback succeeds: retires the stale tap.
        let mut retired = false;
        let out = resolve_shared_output(
            false,
            || None::<&'static str>,
            || Some("usb-dac"),
            || panic!("join_live_tap must not run when target opened"),
            || panic!("other fallback must not run when target opened"),
            || retired = true,
        );
        assert_eq!(out, Some(ResolvedOutput::Device("usb-dac")));
        assert!(retired);

        // 3. Moving off a live output (`allow_other_device_fallback == false`) to a
        // transiently failing endpoint must NOT join/scan other devices or
        // retire the live tap.
        let mut retired = false;
        let out = resolve_shared_output(
            false,
            || None::<&'static str>,
            || None::<&'static str>,
            || panic!("must not join stale live tap when moving off a live output"),
            || panic!("must not scan other devices while moving off a live output"),
            || retired = true,
        );
        assert_eq!(out, None);
        assert!(!retired);

        // 4. Lost-stream recovery (`allow_other_device_fallback == true`) prefers
        // joining a preserved live shared tap over splitting onto an unrelated
        // fallback device.
        let mut retired = false;
        let out = resolve_shared_output(
            true,
            || None::<&'static str>,
            || None::<&'static str>,
            || Some("preserved-tap"),
            || panic!("must not open standalone fallback while a live tap exists"),
            || retired = true,
        );
        assert_eq!(out, Some(ResolvedOutput::Tap("preserved-tap")));
        assert!(!retired);

        // 5. Startup / lost-stream recovery with no live tap scans other devices
        // without retiring anything.
        let mut retired = false;
        let out = resolve_shared_output(
            true,
            || None::<&'static str>,
            || None::<&'static str>,
            || None::<&'static str>,
            || Some("speakers"),
            || retired = true,
        );
        assert_eq!(out, Some(ResolvedOutput::Device("speakers")));
        assert!(!retired);
    }

    #[test]
    fn device_fallback_wakes_when_live_tap_appears_and_join_live_skips_lost_streams() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let speakers = device_id("speakers");
        let counter = slot.live_generation();

        assert_eq!(device_newer_generation(&counter), None);
        assert!(slot.join_live().is_none());

        let tap = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(speakers.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();
        // A player still on a fallback Device sink sees generation 1 immediately.
        assert_eq!(device_newer_generation(&counter), Some(1));
        let joined = slot.join_live().expect("healthy live tap is joinable");
        assert!(Arc::ptr_eq(&tap.ring(), &joined.ring()));
        assert_eq!(joined.opened_on(), Some(&speakers));

        // Once the active stream is marked lost, join_live refuses to hand it out.
        slot.active.as_ref().unwrap().health.callback("Shared")(
            cpal::StreamError::DeviceNotAvailable,
        );
        assert!(!slot.is_live());
        assert!(slot.join_live().is_none());
    }
}
