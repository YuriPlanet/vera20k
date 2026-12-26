//! Live audio for the dashboard.
//!
//! The shared mixer copies every frame it plays into a lock-free ring (see
//! [`crate::audio::tap_output`]). This pump drains that ring on its own
//! thread and publishes fixed 40 ms blocks, so audio never depends on the
//! render loop and never waits behind a multi-megabyte picture frame.
//!
//! The block format is deliberately trivial — no codec, no container:
//!
//! ```text
//! "AMAG" | sample_rate u32 | channels u16 | frames u16 | sequence u32 | PCM16LE
//! ```
//!
//! A dashboard that falls behind loses blocks rather than slides out of sync:
//! the pump skips ahead to the newest audio whenever the backlog grows past a
//! few blocks, which keeps the stream live instead of late.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::app::telemetry_server::AudioSink;
use crate::audio::tap_output::PcmRing;

const MAGIC: &[u8; 4] = b"AMAG";
const HEADER_BYTES: usize = 16;
const CHANNELS: u16 = 2;
/// One block of audio. 40 ms is long enough that a 25 Hz cadence is cheap and
/// short enough that a lost block is a blip, not a gap.
const BLOCK_MS: u32 = 40;
/// How often the pump checks for work. Well under the block period, so a
/// block is published as soon as the mixer has produced it.
const WAKE: Duration = Duration::from_millis(10);
/// Blocks the pump lets accumulate before skipping to the newest audio.
/// Four blocks is 160 ms: enough to ride out a stalled socket write, little
/// enough that the listener never hears sound from the past.
const MAX_BACKLOG_BLOCKS: usize = 4;
/// Keep the speakers on even while a dashboard plays the same mix. Two copies
/// of the match a fraction of a second apart is worse than either alone, so
/// the speaker is muted by default; this is the way out for a machine whose
/// browser is muted, or that captures the game's own output instead.
const ENV_LOCAL_AUDIO: &str = "VERA_SPECTATE_LOCAL_AUDIO";

/// Truthiness of [`ENV_LOCAL_AUDIO`], read once per process.
fn local_audio_forced() -> bool {
    std::env::var(ENV_LOCAL_AUDIO).is_ok_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "on" | "true" | "yes"
        )
    })
}

/// A running pump. Dropping it stops the thread.
pub struct AudioPump {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl AudioPump {
    /// Start publishing the shared mixer's audio to `sink`. Call once per
    /// process: a second pump would publish every block twice.
    ///
    /// The mixer may not exist yet — audio players open lazily — so the thread
    /// waits for it instead of failing, which makes the start order irrelevant.
    pub fn spawn(sink: AudioSink) -> Self {
        crate::audio::speaker_gate::set_local_audio_forced(local_audio_forced());
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let handle = thread::Builder::new()
            .name("vera-audio-pump".to_owned())
            .spawn(move || wait_for_mixer(sink, &flag))
            .ok();
        Self { stop, handle }
    }
}

trait PumpSink {
    fn wanted(&self) -> bool;
    fn publish(&self, payload: &[u8]);
}

impl PumpSink for AudioSink {
    fn wanted(&self) -> bool {
        AudioSink::wanted(self)
    }

    fn publish(&self, payload: &[u8]) {
        AudioSink::publish(self, payload);
    }
}

/// Wait until a player has opened the shared output, then pump each live ring
/// until stop. If the shared output moves to another device (closing the old
/// ring and opening a new one, possibly at a different sample rate), this loop
/// reattaches automatically.
fn wait_for_mixer(sink: AudioSink, stop: &AtomicBool) {
    pump_loop(
        &sink,
        stop,
        crate::audio::tap_output::AudioTap::tap_if_open,
        crate::audio::speaker_gate::set_browser_listening,
        thread::sleep,
    );
}

struct PumpState {
    sequence: u32,
    listening: bool,
}

fn pump_loop(
    sink: &impl PumpSink,
    stop: &AtomicBool,
    mut next_tap: impl FnMut() -> Option<(Arc<PcmRing>, u32)>,
    mut set_browser_listening: impl FnMut(bool),
    mut wait: impl FnMut(Duration),
) {
    let mut state = PumpState {
        sequence: 0,
        listening: false,
    };
    while !stop.load(Ordering::Acquire) {
        match next_tap() {
            Some((ring, sample_rate)) => {
                log::info!("Live audio pump following the shared mixer at {sample_rate} Hz");
                pump(
                    &ring,
                    sample_rate,
                    sink,
                    stop,
                    &mut state,
                    &mut set_browser_listening,
                    &mut wait,
                );
                if !ring.is_closed() && !stop.load(Ordering::Acquire) {
                    wait(Duration::from_millis(200));
                }
            }
            None => {
                // Never claim a dashboard is listening while no live tap is
                // open (for example while the output is lost or players fell
                // back to an untapped sink), so local speakers and score gating
                // do not stay muted for a dead stream.
                sync_listening(false, &mut state.listening, &mut set_browser_listening);
                wait(Duration::from_millis(200));
            }
        }
    }
}

fn sync_listening(
    wanted: bool,
    listening: &mut bool,
    set_browser_listening: &mut impl FnMut(bool),
) {
    if wanted != *listening {
        *listening = wanted;
        // While a dashboard plays this mix, the speaker stops: hearing the
        // match twice, once live and once from the browser a moment later,
        // sounds like a fault.
        set_browser_listening(wanted);
        log::info!(
            "Dashboard audio {}",
            if wanted {
                "subscribed: the local speaker is muted until it stops"
            } else {
                "ended: the local speaker follows the window again"
            }
        );
    }
}

impl Drop for AudioPump {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        // Nobody is carrying the mix any more: the speaker follows the window
        // again.
        crate::audio::speaker_gate::set_browser_listening(false);
    }
}

fn pump(
    ring: &PcmRing,
    sample_rate: u32,
    sink: &impl PumpSink,
    stop: &AtomicBool,
    state: &mut PumpState,
    set_browser_listening: &mut impl FnMut(bool),
    wait: &mut impl FnMut(Duration),
) {
    let block_frames = (sample_rate as u64 * u64::from(BLOCK_MS) / 1000) as usize;
    if block_frames == 0 {
        return;
    }
    let backlog_limit = block_frames * MAX_BACKLOG_BLOCKS;
    let mut samples = vec![0_i16; block_frames * CHANNELS as usize];
    let mut next = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let now = Instant::now();
        if next > now {
            wait(next - now);
        } else if now.duration_since(next) > WAKE {
            // Fell behind (a slow subscribe, a busy machine): restart the
            // cadence instead of bursting to catch up.
            next = now;
        }
        let wanted = sink.wanted();
        sync_listening(wanted, &mut state.listening, set_browser_listening);
        if !wanted {
            // Nothing is listening. Drop what accumulated rather than replay
            // it to the next subscriber as a burst of stale sound.
            ring.clear();
            if ring.is_closed() {
                return;
            }
            next = Instant::now() + Duration::from_millis(u64::from(BLOCK_MS));
            continue;
        }
        match drain_ring_block(
            ring,
            sample_rate,
            block_frames,
            backlog_limit,
            &mut samples,
            &mut state.sequence,
        ) {
            DrainResult::Block(block) => {
                sink.publish(&block);
                if ring.is_closed() && ring.queued() == 0 {
                    return;
                }
            }
            DrainResult::Empty => {
                if ring.is_closed() {
                    return;
                }
            }
        }
        next += Duration::from_millis(u64::from(BLOCK_MS));
    }
}

enum DrainResult {
    Block(Vec<u8>),
    Empty,
}

fn drain_ring_block(
    ring: &PcmRing,
    sample_rate: u32,
    block_frames: usize,
    backlog_limit: usize,
    samples: &mut [i16],
    sequence: &mut u32,
) -> DrainResult {
    // Keep the stream current: skip ahead when the listener fell behind.
    let mut queued = ring.queued();
    while queued > backlog_limit {
        if ring.pop().is_none() {
            break;
        }
        queued -= 1;
    }
    let take = queued.min(block_frames);
    if take == 0 {
        return DrainResult::Empty;
    }
    let mut written = 0;
    for _ in 0..take {
        let Some((left, right)) = ring.pop() else {
            break;
        };
        samples[written] = left;
        samples[written + 1] = right;
        written += 2;
    }
    if written == 0 {
        return DrainResult::Empty;
    }
    let block = encode_block(
        sample_rate,
        (written / 2) as u16,
        *sequence,
        &samples[..written],
    );
    *sequence = sequence.wrapping_add(1);
    DrainResult::Block(block)
}

/// One `AMAG` block. The dashboard reads the header, then the PCM as
/// little-endian 16-bit stereo.
fn encode_block(sample_rate: u32, frames: u16, sequence: u32, samples: &[i16]) -> Vec<u8> {
    let mut block = Vec::with_capacity(HEADER_BYTES + samples.len() * 2);
    block.extend_from_slice(MAGIC);
    block.extend_from_slice(&sample_rate.to_le_bytes());
    block.extend_from_slice(&CHANNELS.to_le_bytes());
    block.extend_from_slice(&frames.to_le_bytes());
    block.extend_from_slice(&sequence.to_le_bytes());
    for sample in samples {
        block.extend_from_slice(&sample.to_le_bytes());
    }
    block
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn block_header_announces_the_pcm_that_follows() {
        let samples = [1_i16, -1, 32767, -32767];
        let block = encode_block(44_100, 2, 7, &samples);
        assert_eq!(&block[..4], MAGIC);
        assert_eq!(&block[4..8], &44_100_u32.to_le_bytes());
        assert_eq!(&block[8..10], &2_u16.to_le_bytes());
        assert_eq!(&block[10..12], &2_u16.to_le_bytes());
        assert_eq!(&block[12..16], &7_u32.to_le_bytes());
        assert_eq!(block.len(), HEADER_BYTES + 8);
        assert_eq!(&block[16..18], &1_i16.to_le_bytes());
        assert_eq!(&block[18..20], &(-1_i16).to_le_bytes());
    }

    #[test]
    fn pump_loop_reattaches_to_replacement_ring_and_sample_rate_preserving_sequence() {
        use std::cell::RefCell;

        struct FakeSink {
            wanted: AtomicBool,
            published: RefCell<Vec<Vec<u8>>>,
            stop_after: usize,
            stop: Arc<AtomicBool>,
        }

        impl PumpSink for FakeSink {
            fn wanted(&self) -> bool {
                self.wanted.load(Ordering::Acquire)
            }

            fn publish(&self, payload: &[u8]) {
                let mut published = self.published.borrow_mut();
                published.push(payload.to_vec());
                if published.len() >= self.stop_after {
                    self.stop.store(true, Ordering::Release);
                }
            }
        }

        let old_ring = Arc::new(PcmRing::new_for_test());
        old_ring.push_for_test(0.5, -0.5);
        old_ring.close_for_test();

        let new_ring = Arc::new(PcmRing::new_for_test());
        new_ring.push_for_test(-0.25, 0.25);
        new_ring.close_for_test();

        let stop = Arc::new(AtomicBool::new(false));
        let sink = FakeSink {
            wanted: AtomicBool::new(true),
            published: RefCell::new(Vec::new()),
            stop_after: 2,
            stop: Arc::clone(&stop),
        };
        let mut taps = vec![
            Some((Arc::clone(&old_ring), 48_000)),
            None,
            Some((Arc::clone(&new_ring), 44_100)),
        ]
        .into_iter();
        let mut listening_edges = Vec::new();
        pump_loop(
            &sink,
            &stop,
            || taps.next().flatten(),
            |listening| listening_edges.push(listening),
            |_| {},
        );

        let published = sink.published.borrow();
        assert_eq!(published.len(), 2);
        assert_eq!(&published[0][4..8], &48_000_u32.to_le_bytes());
        assert_eq!(&published[0][10..12], &1_u16.to_le_bytes());
        assert_eq!(&published[0][12..16], &0_u32.to_le_bytes());
        assert_eq!(&published[1][4..8], &44_100_u32.to_le_bytes());
        assert_eq!(&published[1][10..12], &1_u16.to_le_bytes());
        assert_eq!(&published[1][12..16], &1_u32.to_le_bytes());
        // A `None` gap clears `browser_listening` while no live tap exists,
        // then re-enables it once the replacement ring attaches.
        assert_eq!(listening_edges, vec![true, false, true]);
    }

    #[test]
    fn pump_loop_keeps_browser_listening_steady_across_seamless_tap_replacement() {
        use std::cell::RefCell;

        struct FakeSink {
            published: RefCell<Vec<Vec<u8>>>,
            stop_after: usize,
            stop: Arc<AtomicBool>,
        }

        impl PumpSink for FakeSink {
            fn wanted(&self) -> bool {
                true
            }

            fn publish(&self, payload: &[u8]) {
                let mut published = self.published.borrow_mut();
                published.push(payload.to_vec());
                if published.len() >= self.stop_after {
                    self.stop.store(true, Ordering::Release);
                }
            }
        }

        let old_ring = Arc::new(PcmRing::new_for_test());
        old_ring.push_for_test(0.5, -0.5);
        old_ring.close_for_test();

        let new_ring = Arc::new(PcmRing::new_for_test());
        new_ring.push_for_test(-0.25, 0.25);
        new_ring.close_for_test();

        let stop = Arc::new(AtomicBool::new(false));
        let sink = FakeSink {
            published: RefCell::new(Vec::new()),
            stop_after: 2,
            stop: Arc::clone(&stop),
        };
        let mut taps = vec![
            Some((Arc::clone(&old_ring), 48_000)),
            Some((Arc::clone(&new_ring), 44_100)),
        ]
        .into_iter();
        let mut listening_edges = Vec::new();
        pump_loop(
            &sink,
            &stop,
            || taps.next().flatten(),
            |listening| listening_edges.push(listening),
            |_| {},
        );

        assert_eq!(sink.published.borrow().len(), 2);
        assert_eq!(
            listening_edges,
            vec![true],
            "direct tap-to-tap swap must not flicker browser_listening"
        );
    }

    #[test]
    fn pump_loop_drains_multiple_blocks_handles_unsubscribe_during_gap_and_closed_unwanted_ring() {
        use std::cell::RefCell;

        struct ScriptedSink {
            wanted: AtomicBool,
            published: RefCell<Vec<Vec<u8>>>,
        }

        impl PumpSink for ScriptedSink {
            fn wanted(&self) -> bool {
                self.wanted.load(Ordering::Acquire)
            }

            fn publish(&self, payload: &[u8]) {
                self.published.borrow_mut().push(payload.to_vec());
            }
        }

        // 1. Closed ring with >1 block (at 1000 Hz, 40 ms block = 40 frames; push 60 frames)
        // must drain both blocks before reattaching.
        let ring1 = Arc::new(PcmRing::new_for_test());
        for _ in 0..60 {
            ring1.push_for_test(0.25, -0.25);
        }
        ring1.close_for_test();

        // 2. Closed ring while unwanted must clear and exit promptly without hanging.
        let ring2 = Arc::new(PcmRing::new_for_test());
        ring2.push_for_test(0.5, 0.5);
        ring2.close_for_test();

        // 3. Zero sample-rate tap must exit cleanly and sleep instead of spinning.
        let zero_ring = Arc::new(PcmRing::new_for_test());

        let stop = Arc::new(AtomicBool::new(false));
        let sink = ScriptedSink {
            wanted: AtomicBool::new(true),
            published: RefCell::new(Vec::new()),
        };
        let mut step = 0usize;
        let mut listening_edges = Vec::new();
        let mut waits = Vec::new();
        pump_loop(
            &sink,
            &stop,
            || {
                step += 1;
                match step {
                    1 => Some((Arc::clone(&ring1), 1_000)),
                    2 => {
                        // Browser unsubscribes while no audio output is open.
                        sink.wanted.store(false, Ordering::Release);
                        None
                    }
                    3 => Some((Arc::clone(&ring2), 1_000)),
                    4 => Some((Arc::clone(&zero_ring), 0)),
                    _ => {
                        stop.store(true, Ordering::Release);
                        None
                    }
                }
            },
            |listening| listening_edges.push(listening),
            |duration| waits.push(duration),
        );

        let published = sink.published.borrow();
        assert_eq!(
            published.len(),
            2,
            "60 frames at 40 frames/block = 2 blocks"
        );
        assert_eq!(&published[0][10..12], &40_u16.to_le_bytes());
        assert_eq!(&published[0][12..16], &0_u32.to_le_bytes());
        assert_eq!(&published[1][10..12], &20_u16.to_le_bytes());
        assert_eq!(&published[1][12..16], &1_u32.to_le_bytes());
        assert_eq!(ring2.queued(), 0, "unwanted closed ring must be cleared");
        assert_eq!(
            listening_edges,
            vec![true, false],
            "unsubscribing while no tap is open must clear browser_listening"
        );
        assert!(
            waits
                .iter()
                .filter(|d| **d == Duration::from_millis(200))
                .count()
                >= 2,
            "None gap and zero-rate tap must both back off cleanly"
        );
    }

    #[test]
    fn pump_loop_does_not_enable_browser_listening_without_a_tap() {
        use std::cell::Cell;

        struct AlwaysWantedSink;

        impl PumpSink for AlwaysWantedSink {
            fn wanted(&self) -> bool {
                true
            }

            fn publish(&self, _payload: &[u8]) {}
        }

        let ring = Arc::new(PcmRing::new_for_test());
        ring.push_for_test(0.25, -0.25);
        ring.close_for_test();

        let stop = Arc::new(AtomicBool::new(false));
        let sink = AlwaysWantedSink;
        let step = Cell::new(0usize);
        let mut listening_edges = Vec::new();
        pump_loop(
            &sink,
            &stop,
            || {
                let current = step.get() + 1;
                step.set(current);
                match current {
                    1 | 2 => None,
                    3 => Some((Arc::clone(&ring), 1_000)),
                    _ => {
                        stop.store(true, Ordering::Release);
                        None
                    }
                }
            },
            |listening| listening_edges.push((step.get(), listening)),
            |_| {},
        );

        assert_eq!(
            listening_edges,
            vec![(3, true), (4, false)],
            "browser_listening must stay false during initial None steps, turn on when a live tap opens, and clear when the tap disappears"
        );
    }
}
