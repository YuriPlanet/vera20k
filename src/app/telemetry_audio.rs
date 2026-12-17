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

/// Sink seam for the pump: production publishes to a dashboard server, while
/// tests capture fixed blocks without a server or an audio device.
trait AudioPublisher {
    fn wanted(&self) -> bool;
    fn publish(&self, payload: &[u8]);
}

impl AudioPublisher for AudioSink {
    fn wanted(&self) -> bool {
        AudioSink::wanted(self)
    }

    fn publish(&self, payload: &[u8]) {
        AudioSink::publish(self, payload);
    }
}

/// Wait until a player has opened the shared output, then follow it forever.
fn wait_for_mixer(sink: AudioSink, stop: &AtomicBool) {
    pump(
        &sink,
        &|| crate::audio::tap_output::AudioTap::tap_if_open(),
        stop,
    );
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

struct ActiveTap {
    ring: Arc<PcmRing>,
    sample_rate: u32,
    block_frames: usize,
    backlog_limit: usize,
    samples: Vec<i16>,
}

impl ActiveTap {
    fn new(ring: Arc<PcmRing>, sample_rate: u32) -> Option<Self> {
        let block_frames = (sample_rate as u64 * u64::from(BLOCK_MS) / 1000) as usize;
        if block_frames == 0 {
            return None;
        }
        Some(Self {
            ring,
            sample_rate,
            block_frames,
            backlog_limit: block_frames * MAX_BACKLOG_BLOCKS,
            samples: vec![0_i16; block_frames * CHANNELS as usize],
        })
    }
}

fn pump<P, F>(sink: &P, tap: &F, stop: &AtomicBool)
where
    P: AudioPublisher,
    F: Fn() -> Option<(Arc<PcmRing>, u32)>,
{
    let mut active: Option<ActiveTap> = None;
    let mut sequence = 0_u32;
    let mut next = Instant::now();
    let mut listening = false;
    while !stop.load(Ordering::Acquire) {
        let now = Instant::now();
        if next > now {
            thread::sleep(next - now);
        } else if now.duration_since(next) > WAKE {
            // Fell behind (a slow subscribe, a busy machine): restart the
            // cadence instead of bursting to catch up.
            next = now;
        }
        let wanted = sink.wanted();
        if wanted != listening {
            listening = wanted;
            // While a dashboard plays this mix, the speaker stops: hearing the
            // match twice, once live and once from the browser a moment later,
            // sounds like a fault.
            crate::audio::speaker_gate::set_browser_listening(wanted);
            log::info!(
                "Dashboard audio {}",
                if wanted {
                    "subscribed: the local speaker is muted until it stops"
                } else {
                    "ended: the local speaker follows the window again"
                }
            );
        }
        // A lost device or a changed output replaces the shared stream with a
        // new ring and possibly a new sample rate; follow the replacement.
        match tap() {
            Some((ring, sample_rate)) => {
                let changed = active.as_ref().is_none_or(|current| {
                    !Arc::ptr_eq(&current.ring, &ring) || current.sample_rate != sample_rate
                });
                if changed {
                    active = ActiveTap::new(ring, sample_rate);
                    if let Some(current) = active.as_ref() {
                        log::info!(
                            "Live audio pump following the shared mixer at {} Hz",
                            current.sample_rate
                        );
                        next = Instant::now();
                    }
                }
            }
            None => active = None,
        }
        let Some(current) = active.as_mut() else {
            next = Instant::now() + Duration::from_millis(u64::from(BLOCK_MS));
            continue;
        };
        if !wanted {
            // Nothing is listening. Drop what accumulated rather than replay
            // it to the next subscriber as a burst of stale sound.
            current.ring.clear();
            next = Instant::now() + Duration::from_millis(u64::from(BLOCK_MS));
            continue;
        }
        // Keep the stream current: skip ahead when the listener fell behind.
        let mut queued = current.ring.queued();
        while queued > current.backlog_limit {
            if current.ring.pop().is_none() {
                break;
            }
            queued -= 1;
        }
        let take = queued.min(current.block_frames);
        if take == 0 {
            next += Duration::from_millis(u64::from(BLOCK_MS));
            continue;
        }
        let mut written = 0;
        for _ in 0..take {
            let Some((left, right)) = current.ring.pop() else {
                break;
            };
            current.samples[written] = left;
            current.samples[written + 1] = right;
            written += 2;
        }
        if written == 0 {
            next += Duration::from_millis(u64::from(BLOCK_MS));
            continue;
        }
        sink.publish(&encode_block(
            current.sample_rate,
            (written / 2) as u16,
            sequence,
            &current.samples[..written],
        ));
        sequence = sequence.wrapping_add(1);
        next += Duration::from_millis(u64::from(BLOCK_MS));
    }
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
    use std::sync::Mutex;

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

    struct FakeSink {
        wanted: AtomicBool,
        blocks: Mutex<Vec<Vec<u8>>>,
    }

    impl FakeSink {
        fn new() -> Self {
            Self {
                wanted: AtomicBool::new(true),
                blocks: Mutex::new(Vec::new()),
            }
        }
    }

    impl AudioPublisher for FakeSink {
        fn wanted(&self) -> bool {
            self.wanted.load(Ordering::Acquire)
        }

        fn publish(&self, payload: &[u8]) {
            self.blocks.lock().unwrap().push(payload.to_vec());
        }
    }

    fn block_rate(block: &[u8]) -> u32 {
        u32::from_le_bytes(block[4..8].try_into().expect("audio block has a header"))
    }

    fn wait_for_blocks(sink: &FakeSink, count: usize) -> Vec<Vec<u8>> {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let blocks = sink.blocks.lock().unwrap().clone();
            if blocks.len() >= count || Instant::now() >= deadline {
                return blocks;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_audio_pump_follows_a_replaced_shared_ring_and_sample_rate() {
        let first_ring = Arc::new(PcmRing::new_for_test());
        first_ring.push_for_test(0.5, -0.5);
        let source = Arc::new(Mutex::new(Some((Arc::clone(&first_ring), 44_100))));
        let sink = Arc::new(FakeSink::new());
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let sink = Arc::clone(&sink);
            let source = Arc::clone(&source);
            let stop = Arc::clone(&stop);
            thread::spawn(move || {
                pump(&*sink, &|| source.lock().unwrap().clone(), &stop);
            })
        };

        let blocks = wait_for_blocks(&sink, 1);
        assert_eq!(blocks.len(), 1);
        assert_eq!(block_rate(&blocks[0]), 44_100);

        let second_ring = Arc::new(PcmRing::new_for_test());
        second_ring.push_for_test(0.25, 0.25);
        *source.lock().unwrap() = Some((Arc::clone(&second_ring), 48_000));
        let blocks = wait_for_blocks(&sink, 2);
        assert!(blocks.len() >= 2);
        assert_eq!(block_rate(&blocks[1]), 48_000);

        stop.store(true, Ordering::Release);
        thread.join().expect("pump stops");
    }
}
