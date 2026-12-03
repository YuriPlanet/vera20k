//! Browser audio output: one `AudioContext` fed from one rodio mixer that the
//! music and SFX players share.
//!
//! This replaces CPAL 0.17's WebAudio host (`host/webaudio/mod.rs`), which
//! glitches on a busy main thread. That host keeps only two buffers in
//! flight and refills each one from the previous buffer's `ended` event. With
//! the SFX player's ~10 ms period, any main-thread task longer than about one
//! period starves the device. Its schedule cursor also never resyncs after a
//! stall, so the late buffers start together and play on top of each other.
//!
//! Here blocks stay short, so the mixer still admits a new Player every
//! [`BLOCK_FRAMES`] and the `Limit=1` cues that `sfx_buffer_frames` protects
//! still render before the next pump stops them. Several blocks are queued
//! ahead to ride out long frames. A ring the main thread could not refill in
//! time plays silence until it catches up: a stall leaves a gap, never an
//! overlap.
//!
//! The blocks go into a ring in the Wasm memory that one AudioWorklet node
//! plays (`web_output.js`), which asks for a refill as it goes. Nothing is
//! made per block: a source node per block is garbage that WebKit keeps for
//! gigabytes while the page holds the game's memory (`web::loop_wake`).

use std::cell::RefCell;
use std::num::NonZero;
use std::sync::atomic::{AtomicU32, Ordering};

use rodio::mixer::{Mixer, MixerSource};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::AudioContext;

#[wasm_bindgen(module = "/src/audio/web_output.js")]
extern "C" {
    #[wasm_bindgen(js_name = startAudioOutput)]
    fn start_audio_output(
        context: &AudioContext,
        memory: &JsValue,
        ring: u32,
        frames: u32,
        cursor: u32,
        refill: &js_sys::Function,
    ) -> JsValue;
    #[wasm_bindgen(js_name = publishAudio)]
    fn publish_audio(output: &JsValue, written: u32);
}

/// Frames per mixed block, about 11 ms at 44.1/48 kHz.
const BLOCK_FRAMES: usize = 512;
/// Blocks queued ahead of the worklet, about 64 ms of main-thread stall the
/// output survives without a gap.
const BLOCKS_AHEAD: usize = 6;
/// Frames the ring holds: a power of two above [`BLOCKS_AHEAD`] blocks.
const RING_FRAMES: usize = (BLOCKS_AHEAD * BLOCK_FRAMES).next_power_of_two();
const CHANNELS: usize = 2;

// A thread-local because the output is Web Audio nodes, `!Send` JS handles
// that live on the browser's main thread, and the page keeps it across
// launches (see [`pause`]) while each launch's audio owner comes and goes.
thread_local! {
    static OUTPUT: RefCell<Option<WebOutput>> = const { RefCell::new(None) };
}

/// Silence the page-owned output when the application exits, keeping it for
/// the next launch: a closed context cannot run again, and a later one could
/// start without a user gesture only because this page already had one.
pub(crate) fn pause() {
    OUTPUT.with(|slot| {
        if let Some(output) = slot.borrow_mut().as_mut() {
            output.stopped = true;
            let _ = output.ctx.suspend();
        }
    });
}

/// Stop the page-owned output for good, including queued blocks.
/// Reached from the panic hook, which may interrupt a borrow of the output.
pub(crate) fn shutdown() {
    OUTPUT.with(|slot| {
        if let Some(output) = slot
            .try_borrow_mut()
            .ok()
            .as_deref_mut()
            .and_then(Option::as_mut)
        {
            output.stopped = true;
            let _ = output.ctx.close();
        }
    });
}

/// Handle to the shared browser output. The output lives for the page, so
/// dropping a handle does not stop playback.
pub struct WebAudioSink {
    mixer: Mixer,
}

impl WebAudioSink {
    /// Open the shared output on first use. Call from a user gesture so the
    /// browser lets the context run.
    pub fn open() -> Result<Self, JsValue> {
        OUTPUT.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                let mut output = WebOutput::new()?;
                output.top_up();
                *slot = Some(output);
            }
            let output = slot.as_mut().expect("output opened above");
            if output.stopped {
                output.stopped = false;
                let _ = output.ctx.resume();
                output.top_up();
            }
            let mixer = output.mixer.clone();
            Ok(Self { mixer })
        })
    }

    pub fn mixer(&self) -> &Mixer {
        &self.mixer
    }
}

struct WebOutput {
    ctx: AudioContext,
    stopped: bool,
    mixer: Mixer,
    source: MixerSource,
    /// Interleaved frames, [`RING_FRAMES`] of them; the worklet plays frame
    /// `n` from `(n % RING_FRAMES) * CHANNELS`.
    ring: Box<[f32]>,
    /// Frames played (the worklet's) and written (ours), counting up and
    /// wrapping; the worklet reads both in place in a shared memory.
    cursor: Box<[AtomicU32; 2]>,
    written: u32,
    /// The worklet side (`web_output.js`).
    output: JsValue,
    _refill: Closure<dyn FnMut()>,
}

impl WebOutput {
    fn new() -> Result<Self, JsValue> {
        let ctx = AudioContext::new()?;
        let sample_rate = ctx.sample_rate();
        let rate = NonZero::new(sample_rate as u32)
            .ok_or_else(|| JsValue::from_str("AudioContext reports a zero sample rate"))?;
        let (mixer, source) = rodio::mixer::mixer(NonZero::new(CHANNELS as u16).unwrap(), rate);
        let ring = vec![0.0; RING_FRAMES * CHANNELS].into_boxed_slice();
        let cursor = Box::new([AtomicU32::new(0), AtomicU32::new(0)]);
        let refill = Closure::<dyn FnMut()>::new(|| {
            OUTPUT.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(output) = slot.as_mut()
                {
                    output.top_up();
                }
            });
        });
        let output = start_audio_output(
            &ctx,
            &wasm_bindgen::memory(),
            ring.as_ptr() as u32,
            RING_FRAMES as u32,
            cursor.as_ptr() as u32,
            refill.as_ref().unchecked_ref(),
        );
        // The gesture that creates the context also lets it start; resume in
        // case the browser created it suspended anyway.
        let _ = ctx.resume();
        log::info!(
            "Browser audio output: {BLOCK_FRAMES}-frame blocks, {BLOCKS_AHEAD} ahead at {sample_rate} Hz"
        );
        Ok(Self {
            ctx,
            stopped: false,
            mixer,
            source,
            ring,
            cursor,
            written: 0,
            output,
            _refill: refill,
        })
    }

    /// Mix blocks until [`BLOCKS_AHEAD`] are queued past what the worklet
    /// has played.
    fn top_up(&mut self) {
        if self.stopped {
            return;
        }
        let played = self.cursor[0].load(Ordering::Acquire);
        let ahead = (BLOCKS_AHEAD * BLOCK_FRAMES) as u32;
        while self.written.wrapping_sub(played) + BLOCK_FRAMES as u32 <= ahead {
            for frame in 0..BLOCK_FRAMES {
                let at = (self.written as usize + frame) % RING_FRAMES * CHANNELS;
                for sample in &mut self.ring[at..at + CHANNELS] {
                    *sample = self.source.next().unwrap_or(0.0);
                }
            }
            self.written = self.written.wrapping_add(BLOCK_FRAMES as u32);
        }
        self.cursor[1].store(self.written, Ordering::Release);
        publish_audio(&self.output, self.written);
    }
}
