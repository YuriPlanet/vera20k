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

fn lock_output<S>(cell: &Mutex<SharedSlot<S>>) -> std::sync::MutexGuard<'_, SharedSlot<S>> {
    cell.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Whether the process output is this module's tapped stream. When it is, the
/// players keep their volume and
/// [`set_window_active`](super::speaker_gate::set_window_active) owns the silence;
/// otherwise the players' own focus gate is the only thing that can silence
/// them, so the caller must keep using it.
pub fn device_output_live() -> bool {
    OUTPUT.get().is_some_and(|cell| lock_output(cell).is_live())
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
    retired_generation: Arc<AtomicU64>,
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
        let mut slot = lock_output(cell);
        let live_generation = slot.live_generation();
        slot.open_with(choice, target_id, |choice, generation| {
            Shared::start(choice, generation, live_generation)
        })
    }

    /// Try installing the shared output on a fallback candidate device when
    /// the target/default device failed, or join a live shared stream if
    /// another player installed one first.
    #[cfg(not(test))]
    fn open_fallback_on_device(
        choice: Option<cpal::DeviceId>,
        device: &cpal::Device,
        opened_on: Option<cpal::DeviceId>,
    ) -> Result<Self, String> {
        let cell = OUTPUT.get_or_init(|| Mutex::new(SharedSlot::new()));
        let mut slot = lock_output(cell);
        let live_generation = slot.live_generation();
        slot.open_fallback_with(|generation| {
            Shared::start_on_device(device, choice, opened_on, generation, live_generation)
        })
    }

    /// A newer shared-output generation token when another player has installed
    /// a newer live shared stream or voluntarily retired this shared stream to
    /// move onto a standalone target sink, or `None` when this handle is
    /// current. Hardware loss clears `live_generation` without advancing
    /// `retired_generation`, so failed streams keep normal retry backoff.
    pub fn newer_generation(&self) -> Option<u64> {
        let live = self.live_generation.load(Ordering::Acquire);
        if live != 0 && live != self.generation {
            return Some(live);
        }
        let retired = self.retired_generation.load(Ordering::Acquire);
        (retired > self.generation).then_some(retired)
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
        lock_output(cell).tap_if_open()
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
    /// Armed only while this stream is the active slot occupant, so a late
    /// async error callback from a failed or replaced attempt cannot clear a
    /// newer stream's `live_generation`.
    armed: Arc<AtomicBool>,
    /// Held while this stream is live. Dropped first in [`Drop`] so the audio
    /// callback stops and drops its [`MixerSource`] (triggering any music
    /// handback) before consumers observe the ring closed or stream lost.
    stream: Option<S>,
}

impl<S> Drop for Shared<S> {
    fn drop(&mut self) {
        self.armed.store(false, Ordering::SeqCst);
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
    /// Monotonic token from the same sequence as `next_generation`, updated
    /// only when [`Self::retire_if_stale`] voluntarily retires a stale shared
    /// stream (or notifies siblings after a lost stream was dropped and
    /// replaced by a standalone sink) so sibling tap holders wake once
    /// immediately.
    retired_generation: Arc<AtomicU64>,
    /// Highest generation dropped via [`Self::take_active`], so a standalone
    /// fallback opened right after a lost shared stream was dropped can still
    /// publish a retirement token once without spamming on later moves.
    last_dropped_generation: u64,
    active: Option<Shared<S>>,
}

impl<S> SharedSlot<S> {
    fn new() -> Self {
        Self {
            next_generation: 1,
            live_generation: Arc::new(AtomicU64::new(0)),
            retired_generation: Arc::new(AtomicU64::new(0)),
            last_dropped_generation: 0,
            active: None,
        }
    }

    fn allocate_generation(&mut self) -> u64 {
        let generation = self.next_generation;
        self.next_generation = generation.checked_add(1).unwrap_or(1);
        generation
    }

    fn is_live(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|shared| !shared.health.is_lost())
    }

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
        let shared = self
            .active
            .as_ref()
            .filter(|shared| !shared.health.is_lost())?;
        Some((Arc::clone(&shared.ring), shared.sample_rate))
    }

    fn handle(&self, shared: &Shared<S>) -> AudioTap {
        AudioTap {
            generation: shared.generation,
            live_generation: Arc::clone(&self.live_generation),
            retired_generation: Arc::clone(&self.retired_generation),
            mixer: shared.mixer.clone(),
            ring: Arc::clone(&shared.ring),
            sample_rate: shared.sample_rate,
            opened_on: shared.health.opened_on().cloned(),
            lost: shared.health.lost_flag(),
        }
    }

    fn take_active(&mut self) -> Option<Shared<S>> {
        self.live_generation.store(0, Ordering::SeqCst);
        let taken = self.active.take();
        if let Some(shared) = taken.as_ref() {
            self.last_dropped_generation = self.last_dropped_generation.max(shared.generation);
        }
        taken
    }

    fn install_active(&mut self, shared: Shared<S>) -> AudioTap {
        let generation = shared.generation;
        let tap = self.handle(&shared);
        let old = self.active.replace(shared);
        self.live_generation.store(generation, Ordering::SeqCst);
        // Arm `live_generation` clearing only once this stream is installed,
        // then re-check `lost` (SeqCst) in case the error callback already
        // fired before arming so a sibling does not wake for a dead generation.
        if let Some(active) = self.active.as_ref() {
            active.armed.store(true, Ordering::SeqCst);
            if active.health.lost_flag().load(Ordering::SeqCst) {
                let _ = self.live_generation.compare_exchange(
                    generation,
                    0,
                    Ordering::SeqCst,
                    Ordering::Acquire,
                );
            }
        }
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
                let generation = self.allocate_generation();
                let started = start(choice, generation)?;
                return Ok(self.install_active(started));
            } else {
                return Ok(self.handle(shared));
            }
        }
        let generation = self.allocate_generation();
        let started = start(choice, generation)?;
        Ok(self.install_active(started))
    }

    #[cfg(any(not(test), tests_audio))]
    fn open_fallback_with(
        &mut self,
        start: impl FnOnce(u64) -> Result<Shared<S>, String>,
    ) -> Result<AudioTap, String> {
        if let Some(shared) = self.active.as_ref() {
            if shared.health.is_lost() {
                log::info!("Shared audio output reopening on fallback device after lost device");
                drop(self.take_active());
            } else {
                // Another player already installed a live shared stream; join
                // it instead of replacing it with an unrelated fallback device.
                return Ok(self.handle(shared));
            }
        }
        let generation = self.allocate_generation();
        let started = start(generation)?;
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
            // Publish a unique retirement token before dropping the old stream
            // so sibling AudioTap holders wake once immediately instead of
            // waiting out RETRY_MS backoff on the retired stream's lost flag.
            let retired = self.allocate_generation();
            self.retired_generation.store(retired, Ordering::SeqCst);
            drop(self.take_active());
        } else if self.active.is_none()
            && self.last_dropped_generation > self.retired_generation.load(Ordering::Acquire)
        {
            // A lost shared stream was dropped during the failed tap open above
            // and this player recovered onto a standalone sink: wake any
            // sibling still holding that dropped AudioTap once immediately.
            let retired = self.allocate_generation();
            self.retired_generation.store(retired, Ordering::SeqCst);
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
    armed: Arc<AtomicBool>,
    stream: cpal::Stream,
}

fn shared_error_callback(
    health: &OutputHealth,
    ring: Arc<PcmRing>,
    live_generation: Arc<AtomicU64>,
    generation: u64,
    armed: Arc<AtomicBool>,
) -> impl FnMut(cpal::StreamError) + Send + 'static + use<> {
    let mut on_error = health.callback("Shared");
    let lost = health.lost_flag();
    move |error| {
        on_error(error);
        if lost.load(Ordering::SeqCst) {
            ring.close();
            if armed.load(Ordering::SeqCst) {
                let _ = live_generation.compare_exchange(
                    generation,
                    0,
                    Ordering::SeqCst,
                    Ordering::Acquire,
                );
            }
        }
    }
}

impl Shared<cpal::Stream> {
    fn start(
        choice: Option<cpal::DeviceId>,
        generation: u64,
        live_generation: Arc<AtomicU64>,
    ) -> Result<Self, String> {
        // The Options pick or the system default (`[VERA] AudioOutput=`,
        // `audio::output_health`), so the tap lands on the device the players
        // would have opened.
        let (template, device) = OutputHealth::for_choice(choice);
        let device = device.ok_or_else(|| "no default output device".to_owned())?;
        Self::start_on_device(
            &device,
            template.choice(),
            template.opened_on().cloned(),
            generation,
            live_generation,
        )
    }

    fn start_on_device(
        device: &cpal::Device,
        resolved_choice: Option<cpal::DeviceId>,
        opened_on: Option<cpal::DeviceId>,
        generation: u64,
        live_generation: Arc<AtomicU64>,
    ) -> Result<Self, String> {
        let supported = device
            .default_output_config()
            .map_err(|error| format!("output config: {error}"))?;
        let open = |config: &cpal::SupportedStreamConfig| {
            // Give each open attempt (e.g. Linux 48 kHz -> 44.1 kHz retry) a
            // fresh `OutputHealth` and disarmed `armed` flag so a failed
            // attempt cannot poison the next attempt's `lost` flag or clear a
            // newer live stream's `live_generation`.
            let health = OutputHealth::for_opened(resolved_choice.clone(), opened_on.clone());
            Self::start_stream(
                device,
                health,
                config,
                generation,
                Arc::clone(&live_generation),
            )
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
            armed: started.armed,
            stream: Some(started.stream),
        })
    }

    fn start_stream(
        device: &cpal::Device,
        health: OutputHealth,
        supported: &cpal::SupportedStreamConfig,
        generation: u64,
        live_generation: Arc<AtomicU64>,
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
        let armed = Arc::new(AtomicBool::new(false));
        let error_callback = shared_error_callback(
            &health,
            Arc::clone(&ring),
            live_generation,
            generation,
            Arc::clone(&armed),
        );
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
            armed,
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
    open_other_fallback: impl FnOnce() -> Option<ResolvedOutput<T, D>>,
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
        // endpoint) over scanning an unrelated fallback device.
        if let Some(tap) = join_live_tap() {
            return Some(ResolvedOutput::Tap(tap));
        }
        if let Some(fallback) = open_other_fallback() {
            return Some(fallback);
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
        let target_opened_on = health.opened_on().cloned();
        match resolve_shared_output(
            allow_other_device_fallback,
            || open_tap(choice.clone()),
            || open_target_fallback_sink(choice.clone(), target_opened_on.clone(), device, label),
            join_live_tap,
            || open_other_fallback(choice.clone(), target_opened_on.as_ref(), label),
            || retire_tap_if_stale(choice.as_ref()),
        )? {
            ResolvedOutput::Tap(tap) => {
                health.attach_shared(tap.opened_on().cloned(), tap.lost_flag());
                Some(Self::Tap(tap))
            }
            ResolvedOutput::Device((sink, opened_health)) => {
                health.attach_shared(
                    opened_health.opened_on().cloned(),
                    opened_health.lost_flag(),
                );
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

/// Try opening a device sink with its default config and, on failure, every
/// supported fallback config — giving each attempt a fresh [`OutputHealth`] so
/// an error callback fired by a failing config cannot taint a later attempt.
fn open_with_fresh_health<T, E, C, I>(
    choice: Option<cpal::DeviceId>,
    opened_on: Option<cpal::DeviceId>,
    mut open_default: impl FnMut(&OutputHealth) -> Result<T, E>,
    fallback_configs: impl FnOnce() -> Result<I, E>,
    mut open_fallback: impl FnMut(&C, &OutputHealth) -> Result<T, E>,
) -> Result<(T, OutputHealth), E>
where
    I: IntoIterator<Item = C>,
{
    let default_health = OutputHealth::for_opened(choice.clone(), opened_on.clone());
    let first_err = match open_default(&default_health) {
        Ok(output) => return Ok((output, default_health)),
        Err(err) => err,
    };
    for config in fallback_configs()? {
        let attempt_health = OutputHealth::for_opened(choice.clone(), opened_on.clone());
        if let Ok(output) = open_fallback(&config, &attempt_health) {
            return Ok((output, attempt_health));
        }
    }
    Err(first_err)
}

pub(crate) fn open_sink_on_device(
    device: cpal::Device,
    choice: Option<cpal::DeviceId>,
    opened_on: Option<cpal::DeviceId>,
    label: &'static str,
) -> Result<(rodio::MixerDeviceSink, OutputHealth), rodio::DeviceSinkError> {
    let (mut sink, health) = open_with_fresh_health(
        choice,
        opened_on,
        |health| {
            rodio::DeviceSinkBuilder::from_device(device.clone())?
                .with_error_callback(health.callback(label))
                .open_stream()
        },
        || rodio::stream::supported_output_configs(&device),
        |config, health| {
            rodio::DeviceSinkBuilder::default()
                .with_device(device.clone())
                .with_supported_config(config)
                .with_error_callback(health.callback(label))
                .open_stream()
        },
    )?;
    // Rodio's drop message can panic when stderr is a closed pipe.
    sink.log_on_drop(false);
    Ok((sink, health))
}

fn open_target_fallback_sink(
    choice: Option<cpal::DeviceId>,
    opened_on: Option<cpal::DeviceId>,
    device: Option<cpal::Device>,
    label: &'static str,
) -> Option<(rodio::MixerDeviceSink, OutputHealth)> {
    let device = device?;
    open_sink_on_device(device, choice, opened_on, label)
        .map_err(|error| log::warn!("Target audio sink unavailable: {error}"))
        .ok()
}

/// Classify an ALSA PCM identifier for blind fallback scanning.
///
/// ALSA's hint list includes virtual plugins (`null`, `lavrate`, `jack`, `oss`,
/// `alsaequal`, `dsnoop`, etc.) whose `snd_pcm_open` can hang, leak file
/// descriptors, or discard audio. Only probe known-safe playback targets,
/// preferring sound-server/default routes over direct hardware so fallback does
/// not grab exclusive `hw:` access when PipeWire or PulseAudio is healthy.
#[cfg(any(target_os = "linux", all(test, tests_audio)))]
fn alsa_fallback_priority(pcm_id: &str) -> Option<u8> {
    if pcm_id == "default" {
        return Some(0);
    }
    let base = pcm_id.split(':').next().unwrap_or(pcm_id);
    match base {
        "pipewire" => Some(1),
        "pulse" => Some(2),
        "default" | "sysdefault" => Some(3),
        "dmix" => Some(4),
        "front" => Some(5),
        "hdmi" => Some(6),
        "plughw" => Some(7),
        "hw" => Some(8),
        _ => None,
    }
}

/// Startup or lost-device recovery: scan safe non-null output devices and try
/// installing the shared tapped stream on each candidate first (keeping Music,
/// SFX, and the dashboard tap unified) before falling back to a standalone
/// `MixerDeviceSink`.
fn open_other_fallback(
    choice: Option<cpal::DeviceId>,
    failed_target: Option<&cpal::DeviceId>,
    label: &'static str,
) -> Option<ResolvedOutput<AudioTap, (rodio::MixerDeviceSink, OutputHealth)>> {
    let host = cpal::default_host();
    #[cfg(target_os = "linux")]
    let is_alsa_host = host.id() == cpal::HostId::Alsa;
    let devices = host
        .output_devices()
        .map_err(|error| log::warn!("Could not enumerate fallback audio devices: {error}"))
        .ok()?;
    let mut candidates = Vec::new();
    for candidate in devices {
        let driver = candidate
            .description()
            .ok()
            .and_then(|desc| desc.driver().map(str::to_owned));
        if driver.as_deref() == Some("null") {
            continue;
        }
        let candidate_id = candidate.id().ok();
        if failed_target.is_some() && candidate_id.as_ref() == failed_target {
            continue;
        }
        candidates.push((candidate, candidate_id, driver));
    }
    #[cfg(target_os = "linux")]
    if is_alsa_host {
        candidates.retain(|(_, candidate_id, driver)| {
            let pcm_id = driver
                .as_deref()
                .or_else(|| candidate_id.as_ref().map(|id| id.1.as_str()))
                .unwrap_or("");
            alsa_fallback_priority(pcm_id).is_some()
        });
        candidates.sort_by_key(|(_, candidate_id, driver)| {
            let pcm_id = driver
                .as_deref()
                .or_else(|| candidate_id.as_ref().map(|id| id.1.as_str()))
                .unwrap_or("");
            alsa_fallback_priority(pcm_id).unwrap_or(u8::MAX)
        });
    }

    for (candidate, candidate_id, _) in candidates {
        if let Some(tap) = open_tap_on_device(choice.clone(), &candidate, candidate_id.clone()) {
            return Some(ResolvedOutput::Tap(tap));
        }
        if let Ok((sink, candidate_health)) =
            open_sink_on_device(candidate, choice.clone(), candidate_id, label)
        {
            retire_tap_if_stale(choice.as_ref());
            return Some(ResolvedOutput::Device((sink, candidate_health)));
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
fn open_tap_on_device(
    choice: Option<cpal::DeviceId>,
    device: &cpal::Device,
    opened_on: Option<cpal::DeviceId>,
) -> Option<AudioTap> {
    match AudioTap::open_fallback_on_device(choice, device, opened_on) {
        Ok(tap) => {
            log::info!("Fallback audio output is shared and tapped for the dashboard");
            Some(tap)
        }
        Err(error) => {
            log::debug!("Shared fallback tap unavailable on candidate ({error})");
            None
        }
    }
}

#[cfg(not(test))]
fn join_live_tap() -> Option<AudioTap> {
    let cell = OUTPUT.get()?;
    lock_output(cell).join_live()
}

#[cfg(not(test))]
fn live_generation_counter() -> Arc<AtomicU64> {
    let cell = OUTPUT.get_or_init(|| Mutex::new(SharedSlot::new()));
    lock_output(cell).live_generation()
}

#[cfg(not(test))]
fn retire_tap_if_stale(choice: Option<&cpal::DeviceId>) {
    if let Some(cell) = OUTPUT.get() {
        lock_output(cell).retire_if_stale(choice, target_id);
    }
}

/// Tests open and close devices on short-lived threads, where CPAL's cached
/// COM apartment can outlive them; they keep the plain sink.
#[cfg(test)]
fn open_tap(_choice: Option<cpal::DeviceId>) -> Option<AudioTap> {
    None
}

#[cfg(test)]
fn open_tap_on_device(
    _choice: Option<cpal::DeviceId>,
    _device: &cpal::Device,
    _opened_on: Option<cpal::DeviceId>,
) -> Option<AudioTap> {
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
            armed: Arc::new(AtomicBool::new(false)),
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
        // Generation 2 was consumed by the failed attempt while no device existed,
        // so recovery installs generation 3 without reusing the failed generation.
        assert_eq!(tap2.newer_generation(), Some(3));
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
            || panic!("other fallback must not run"),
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
        // without retiring anything, accepting either a shared fallback tap or a
        // standalone fallback sink.
        let mut retired = false;
        let out = resolve_shared_output(
            true,
            || None::<&'static str>,
            || None::<&'static str>,
            || None::<&'static str>,
            || Some(ResolvedOutput::Tap("fallback-tap")),
            || retired = true,
        );
        assert_eq!(out, Some(ResolvedOutput::Tap("fallback-tap")));
        assert!(!retired);

        let mut retired = false;
        let out = resolve_shared_output(
            true,
            || None::<&'static str>,
            || None::<&'static str>,
            || None::<&'static str>,
            || Some(ResolvedOutput::Device("speakers")),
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

        // Once the active stream is marked lost, both join_live and tap_if_open
        // refuse to hand out the dead stream/ring.
        slot.active.as_ref().unwrap().health.callback("Shared")(
            cpal::StreamError::DeviceNotAvailable,
        );
        assert!(!slot.is_live());
        assert!(slot.join_live().is_none());
        assert!(slot.tap_if_open().is_none());
    }

    #[test]
    fn open_with_fresh_health_isolates_failed_attempt_lost_flag_from_winning_retry() {
        use std::cell::RefCell;

        let speakers = device_id("speakers");
        let seen_flags = RefCell::new(Vec::new());
        let (opened, health) = open_with_fresh_health(
            None,
            Some(speakers.clone()),
            |health| {
                seen_flags.borrow_mut().push(health.lost_flag());
                // Simulate attempt 1 firing DeviceNotAvailable before failing.
                health.callback("SFX")(cpal::StreamError::DeviceNotAvailable);
                assert!(health.is_lost());
                Err("default config failed")
            },
            || Ok(["cfg-1", "cfg-2"]),
            |config, health| {
                seen_flags.borrow_mut().push(health.lost_flag());
                if *config == "cfg-1" {
                    health.callback("SFX")(cpal::StreamError::StreamInvalidated);
                    assert!(health.is_lost());
                    Err("cfg-1 failed")
                } else {
                    Ok(*config)
                }
            },
        )
        .expect("second fallback config succeeds");

        let seen_flags = seen_flags.into_inner();
        assert_eq!(opened, "cfg-2");
        assert_eq!(seen_flags.len(), 3);
        assert!(seen_flags[0].load(Ordering::Acquire));
        assert!(seen_flags[1].load(Ordering::Acquire));
        assert!(
            !health.is_lost(),
            "winning retry must not inherit a lost flag tainted by earlier failed configs"
        );
        assert!(Arc::ptr_eq(&seen_flags[2], &health.lost_flag()));
        assert_eq!(health.opened_on(), Some(&speakers));
    }

    #[test]
    fn lock_output_recovers_shared_slot_after_mutex_poison() {
        let cell = Arc::new(Mutex::new(SharedSlot::<FakeStream>::new()));
        let speakers = device_id("speakers");

        // Install a live stream, then poison the mutex from another thread.
        let tap1 = lock_output(&cell)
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
        let poison_cell = Arc::clone(&cell);
        let _ = std::thread::spawn(move || {
            let _guard = poison_cell.lock().unwrap();
            panic!("simulated panic while holding audio output lock");
        })
        .join();
        assert!(cell.lock().is_err(), "mutex must be poisoned for this test");

        // Every SharedSlot operation through `lock_output` continues working.
        let mut slot = lock_output(&cell);
        assert!(slot.is_live());
        let (ring, rate) = slot.tap_if_open().expect("tap remains readable");
        assert!(Arc::ptr_eq(&ring, &tap1.ring()));
        assert_eq!(rate, 48_000);
        let joined = slot.join_live().expect("join_live recovers from poison");
        assert!(Arc::ptr_eq(&joined.ring(), &tap1.ring()));
        let headset = device_id("headset");
        slot.retire_if_stale(None, |_| Some(headset));
        assert!(!slot.is_live());
        assert!(slot.tap_if_open().is_none());
    }

    #[test]
    fn shared_slot_open_fallback_opens_shared_tap_and_preserves_existing_live_tap() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let broken = device_id("broken-default");
        let speakers = device_id("speakers");
        let hdmi = device_id("hdmi");

        // Starting from an empty or lost slot installs a shared fallback tap.
        let tap1 = slot
            .open_with(
                None,
                |_| Some(broken.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(broken.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();
        slot.active.as_ref().unwrap().health.callback("Shared")(
            cpal::StreamError::DeviceNotAvailable,
        );
        assert!(slot.tap_if_open().is_none());

        let fallback_tap = slot
            .open_fallback_with(|generation| {
                Ok(fake_shared(
                    generation,
                    None,
                    Some(speakers.clone()),
                    48_000,
                    || {},
                ))
            })
            .unwrap();
        assert!(tap1.ring().is_closed());
        assert!(slot.is_live());
        assert_eq!(fallback_tap.opened_on(), Some(&speakers));
        assert_eq!(tap1.newer_generation(), Some(2));
        let (tap_ring, tap_rate) = slot.tap_if_open().expect("fallback tap is live");
        assert!(Arc::ptr_eq(&tap_ring, &fallback_tap.ring()));
        assert_eq!(tap_rate, 48_000);

        // If another player already installed a live stream, open_fallback_with
        // joins it instead of clobbering it with another device.
        let joined = slot
            .open_fallback_with(|_| panic!("must join existing live stream instead of replacing"))
            .unwrap();
        assert!(Arc::ptr_eq(&joined.ring(), &fallback_tap.ring()));
        assert_ne!(joined.opened_on(), Some(&hdmi));
    }

    #[test]
    fn install_active_clears_live_generation_when_new_stream_is_already_lost() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let flaky = device_id("flaky-bt");
        let tap1 = slot
            .open_with(
                None,
                |_| Some(flaky.clone()),
                |choice, generation| {
                    Ok(fake_shared(
                        generation,
                        choice,
                        Some(flaky.clone()),
                        48_000,
                        || {},
                    ))
                },
            )
            .unwrap();
        slot.active.as_ref().unwrap().health.callback("Shared")(
            cpal::StreamError::DeviceNotAvailable,
        );

        let _tap2 = slot
            .open_with(
                None,
                |_| Some(flaky.clone()),
                |choice, generation| {
                    let shared =
                        fake_shared(generation, choice, Some(flaky.clone()), 48_000, || {});
                    // Stream failed immediately during start before install_active ran.
                    shared.health.callback("Shared")(cpal::StreamError::StreamInvalidated);
                    Ok(shared)
                },
            )
            .unwrap();
        assert_eq!(
            tap1.newer_generation(),
            None,
            "a dead replacement stream must not publish a live generation that wakes siblings"
        );
        assert!(slot.tap_if_open().is_none());
    }

    #[test]
    fn alsa_fallback_priority_accepts_safe_playback_pcms_and_rejects_hazardous_plugins() {
        // Safe playback routes accepted, with system default and sound servers
        // preferred over card-level defaults and direct hardware.
        let default = alsa_fallback_priority("default").expect("default allowed");
        let pipewire = alsa_fallback_priority("pipewire").expect("pipewire allowed");
        let pulse = alsa_fallback_priority("pulse").expect("pulse allowed");
        let card_default =
            alsa_fallback_priority("default:CARD=PCH").expect("card default allowed");
        let sysdefault = alsa_fallback_priority("sysdefault:CARD=PCH").expect("sysdefault allowed");
        let dmix = alsa_fallback_priority("dmix:CARD=PCH,DEV=0").expect("dmix allowed");
        let front = alsa_fallback_priority("front:CARD=PCH,DEV=0").expect("front allowed");
        let hdmi = alsa_fallback_priority("hdmi:CARD=NVidia,DEV=0").expect("hdmi allowed");
        let plughw = alsa_fallback_priority("plughw:CARD=0,DEV=0").expect("plughw allowed");
        let hw = alsa_fallback_priority("hw:CARD=0,DEV=0").expect("hw allowed");
        assert!(default < pipewire);
        assert!(pipewire < pulse);
        assert!(pulse < card_default);
        assert_eq!(card_default, sysdefault);
        assert!(sysdefault < dmix);
        assert!(dmix < front);
        assert!(front < hdmi);
        assert!(hdmi < plughw);
        assert!(plughw < hw);

        // Hazardous/virtual/non-playback ALSA plugins must never be blind-probed.
        for rejected in [
            "",
            "null",
            "alsaequal",
            "lavrate",
            "samplerate",
            "speexrate",
            "speex",
            "jack",
            "oss",
            "upmix",
            "vdownmix",
            "dsnoop",
            "dsnoop:CARD=PCH,DEV=0",
            "usbstream:CARD=PCH",
            "surround51:CARD=PCH,DEV=0",
            "iec958:CARD=PCH,DEV=0",
            "file:out.wav",
            "plug:alsaequal",
        ] {
            assert_eq!(
                alsa_fallback_priority(rejected),
                None,
                "ALSA PCM `{rejected}` must be skipped during fallback scan"
            );
        }
    }

    /// Retiring a stale shared tap when a sibling moves onto a standalone
    /// target sink must wake the sibling AudioTap holder once immediately even
    /// while backoff is active, back off by `RETRY_MS` if the sibling's reopen
    /// fails, and never wake standalone `Device` sinks.
    #[test]
    fn shared_slot_retire_if_stale_wakes_sibling_once_even_during_backoff() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let speakers = device_id("speakers");
        let usb_dac = device_id("usb-dac");
        let counter = slot.live_generation();

        let _tap1 = slot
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
                |_, _| panic!("second player joins gen 1"),
            )
            .unwrap();

        // Give sibling `tap2` an active retry backoff from a recent reopen at t = 1_000.
        let mut sibling_health = OutputHealth::for_opened(None, Some(speakers.clone()));
        sibling_health.attach_shared(tap2.opened_on().cloned(), tap2.lost_flag());
        let prior = OutputHealth::for_opened(None, Some(speakers.clone()));
        sibling_health.carry_schedule_from(&prior, 1_000);
        assert_eq!(tap2.newer_generation(), None);

        // Player 1 moved to a standalone target sink on `usb_dac` and retired gen 1.
        slot.retire_if_stale(None, |_| Some(usb_dac.clone()));
        assert_eq!(
            device_newer_generation(&counter),
            None,
            "standalone Device sinks must not wake when no live shared tap exists"
        );
        let token = tap2
            .newer_generation()
            .expect("retiring a stale tap must publish a wake token for sibling tap holders");
        assert!(token > 1);

        // Even well inside RETRY_MS backoff (t = 1_016), the sibling wakes once immediately.
        assert!(
            sibling_health
                .reopen_due_with(1_016, tap2.newer_generation(), || { Some(usb_dac.clone()) })
        );
        // If reopening fails, do not thrash; wait RETRY_MS.
        assert!(
            !sibling_health
                .reopen_due_with(1_032, tap2.newer_generation(), || { Some(usb_dac.clone()) })
        );
        assert!(
            !sibling_health.reopen_due_with(1_016 + 1_999, tap2.newer_generation(), || {
                Some(usb_dac.clone())
            })
        );
        assert!(
            sibling_health.reopen_due_with(1_016 + 2_000, tap2.newer_generation(), || {
                Some(usb_dac.clone())
            })
        );

        // A later shared tap allocates a strictly newer generation (> retirement
        // token), so it reads as current rather than retired.
        let tap3 = slot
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
        assert_eq!(tap3.newer_generation(), None);
        assert!(device_newer_generation(&counter).is_some());

        // If gen 3 is lost, dropped during a failed `open_with`, and player 1
        // recovers onto a standalone sink calling `retire_if_stale`, a sibling
        // holding `tap3` still receives a one-shot retirement token.
        slot.active.as_ref().unwrap().health.callback("Shared")(
            cpal::StreamError::DeviceNotAvailable,
        );
        assert!(
            slot.open_with(
                None,
                |_| Some(usb_dac.clone()),
                |_, _| Err("buffer size unsupported".to_owned()),
            )
            .is_err()
        );
        assert_eq!(
            tap3.newer_generation(),
            None,
            "failed open alone must not publish a retirement token"
        );
        slot.retire_if_stale(None, |_| Some(usb_dac.clone()));
        let lost_to_standalone_token = tap3
            .newer_generation()
            .expect("standalone recovery after dropped lost tap must wake sibling once");
        // Calling `retire_if_stale` again after both players are on standalone
        // sinks must not advance the token further.
        slot.retire_if_stale(None, |_| Some(usb_dac));
        assert_eq!(tap3.newer_generation(), Some(lost_to_standalone_token));
    }

    /// A late async error callback from a failed `start_stream` attempt (either
    /// from an earlier failed `open_with` or an earlier same-generation retry
    /// like Linux 48 kHz -> 44.1 kHz) must not clear a newer installed stream's
    /// `live_generation`.
    #[test]
    fn failed_attempt_late_error_callback_cannot_clear_newer_installed_live_generation() {
        let mut slot = SharedSlot::<FakeStream>::new();
        let speakers = device_id("speakers");
        let live_generation = slot.live_generation();

        // 1. Failed `open_with` attempt consumes generation 1 and leaves a late callback behind.
        let mut late_failed_open_cb = None;
        let err = slot.open_with(
            None,
            |_| Some(speakers.clone()),
            |choice, generation| {
                assert_eq!(generation, 1);
                let health = OutputHealth::for_opened(choice, Some(speakers.clone()));
                let ring = Arc::new(PcmRing::new());
                let armed = Arc::new(AtomicBool::new(false));
                late_failed_open_cb = Some(shared_error_callback(
                    &health,
                    ring,
                    Arc::clone(&live_generation),
                    generation,
                    armed,
                ));
                Err("attempt 1 failed".to_owned())
            },
        );
        assert!(err.is_err());

        // 2. Next `open_with` allocates generation 2, fails an inner config retry
        // (sharing generation 2, unarmed), then installs the winning retry.
        let mut late_same_gen_retry_cb = None;
        let mut winning_cb = None;
        let tap = slot
            .open_with(
                None,
                |_| Some(speakers.clone()),
                |choice, generation| {
                    assert_eq!(
                        generation, 2,
                        "failed open_with must advance next_generation rather than reuse 1"
                    );
                    let failed_retry_health =
                        OutputHealth::for_opened(choice.clone(), Some(speakers.clone()));
                    late_same_gen_retry_cb = Some(shared_error_callback(
                        &failed_retry_health,
                        Arc::new(PcmRing::new()),
                        Arc::clone(&live_generation),
                        generation,
                        Arc::new(AtomicBool::new(false)),
                    ));

                    let shared =
                        fake_shared(generation, choice, Some(speakers.clone()), 48_000, || {});
                    winning_cb = Some(shared_error_callback(
                        &shared.health,
                        Arc::clone(&shared.ring),
                        Arc::clone(&live_generation),
                        generation,
                        Arc::clone(&shared.armed),
                    ));
                    Ok(shared)
                },
            )
            .unwrap();
        assert_eq!(device_newer_generation(&live_generation), Some(2));
        assert!(slot.is_live());

        // Late async callbacks from BOTH failed attempts fire after gen 2 is live.
        (late_failed_open_cb.unwrap())(cpal::StreamError::DeviceNotAvailable);
        (late_same_gen_retry_cb.unwrap())(cpal::StreamError::StreamInvalidated);
        assert_eq!(
            device_newer_generation(&live_generation),
            Some(2),
            "late error callbacks from failed attempts must not clear the active live_generation"
        );
        assert!(slot.is_live());
        assert!(slot.tap_if_open().is_some());
        assert!(!tap.ring().is_closed());

        // Firing an error on the installed, armed stream DOES clear live_generation and close its ring.
        (winning_cb.unwrap())(cpal::StreamError::DeviceNotAvailable);
        assert_eq!(device_newer_generation(&live_generation), None);
        assert!(!slot.is_live());
        assert!(slot.tap_if_open().is_none());
        assert!(tap.ring().is_closed());
    }
}
