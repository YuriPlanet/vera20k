//! Records the audio a replay actually plays while its video is rendered.
//!
//! A replay log carries no sound track: the match's simulation emits sound
//! events and the ordinary audio runtime turns them into PCM. Replay video
//! advances one recorded tick per render step and passes that same virtual
//! clock to the audio service, so events are admitted on the *video's*
//! timeline, not the wall clock. Pulling exactly the frames that timeline
//! consumes therefore keeps the recorded track aligned with the pictures,
//! even when rendering runs slower or faster than real time.

use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use rodio::mixer::MixerSource;

/// Both mixers and the raw PCM handed to ffmpeg use these values.
pub(crate) const SAMPLE_RATE: u32 = 44_100;
pub(crate) const CHANNELS: u16 = 2;

/// The two live mixers the game played into during a capture.
pub(crate) struct ReplayAudioCapture {
    sfx: Option<MixerSource>,
    music: Option<MixerSource>,
    channels: u16,
    rate: u32,
    /// Recorded ticks consumed so far. The exact tick count, not a
    /// millisecond-truncated tick period, is the time base shared with the
    /// encoder's frame timestamps.
    ticks: u64,
    /// Audio frames pulled so far.
    pulled: u64,
    /// Interleaved little-endian f32 samples.
    pcm: Vec<u8>,
}

impl ReplayAudioCapture {
    pub(crate) fn new(
        sfx: Option<MixerSource>,
        music: Option<MixerSource>,
        channels: u16,
        rate: u32,
    ) -> Self {
        Self {
            sfx,
            music,
            channels,
            rate,
            ticks: 0,
            pulled: 0,
            pcm: Vec::new(),
        }
    }

    /// Pull one recorded tick's worth of mixed PCM. Both mixers share the
    /// game's playback clock; summing them here preserves the same layering
    /// the physical device would have produced.
    ///
    /// The number of frames is derived from the *exact* tick count and rate,
    /// not from `1000 / tick_hz` truncated to whole milliseconds. At 45 Hz
    /// that truncation loses 1.12 seconds over a 4952-tick replay, which is
    /// heard as audio running ahead of the pictures. Computing the cumulative
    /// target each time also avoids accumulating per-tick rounding error.
    pub(crate) fn pump(&mut self, tick_hz: u32) {
        debug_assert!(tick_hz > 0, "a replay tick rate must be positive");
        self.ticks += 1;
        let target = u128::from(self.ticks) * u128::from(self.rate) / u128::from(tick_hz);
        let frames = target.saturating_sub(u128::from(self.pulled)) as u64;
        self.pcm
            .reserve(frames as usize * usize::from(self.channels) * 4);
        for _ in 0..frames {
            // The capture always uses two channels; guard the fixed buffer
            // so a future mixed-format change cannot silently drop one.
            let mut mixed = [0.0_f32; 2];
            if let Some(source) = self.sfx.as_mut() {
                for sample in mixed.iter_mut() {
                    if let Some(value) = source.next() {
                        *sample += value;
                    }
                }
            }
            if let Some(source) = self.music.as_mut() {
                for sample in mixed.iter_mut() {
                    if let Some(value) = source.next() {
                        *sample += value;
                    }
                }
            }
            for sample in mixed.iter().take(usize::from(self.channels)) {
                self.pcm
                    .extend_from_slice(&sample.clamp(-1.0, 1.0).to_le_bytes());
            }
            self.pulled += 1;
        }
    }

    /// Number of audio frames captured, used in logs and sanity checks.
    pub(crate) fn frames(&self) -> u64 {
        self.pulled
    }

    /// Write raw f32le PCM for ffmpeg to mux onto the silent video. Returns
    /// false when no samples were pulled, in which case the video stays
    /// silent rather than gaining an empty track.
    pub(crate) fn finish(self, path: &Path) -> Result<bool> {
        if self.pcm.is_empty() {
            return Ok(false);
        }
        let mut file = std::fs::File::create(path)
            .with_context(|| format!("create audio capture {}", path.display()))?;
        file.write_all(&self.pcm)
            .with_context(|| format!("write audio capture {}", path.display()))?;
        Ok(true)
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn silent_capture(rate: u32) -> ReplayAudioCapture {
        ReplayAudioCapture::new(None, None, CHANNELS, rate)
    }

    /// The regression that motivated exact tick counting: 45 Hz × 44100 is
    /// 980 frames per tick, while `1000 / 45 == 22` ms would only yield 970.
    /// Over a 4952-tick match the truncated clock lost 48,530 frames (~1.1 s),
    /// which was heard as sound running ahead of the pictures.
    #[test]
    fn a_full_replay_pulls_exactly_one_second_per_second_of_audio() {
        let mut capture = silent_capture(SAMPLE_RATE);
        let ticks = 4952_u64;
        for _ in 0..ticks {
            capture.pump(45);
        }
        let expected = u128::from(ticks) * u128::from(SAMPLE_RATE) / 45;
        assert_eq!(u128::from(capture.frames()), expected);
        assert_eq!(expected, 4_852_960);
        assert_eq!(
            capture.pcm.len(),
            expected as usize * usize::from(CHANNELS) * 4
        );
    }

    /// Crossing a tick boundary where the sample count is not integral must
    /// carry the remainder, not drop it.
    #[test]
    fn a_non_divisible_rate_carries_the_fractional_frame() {
        let mut capture = silent_capture(1000);
        // 1000 Hz / 30 Hz is not an integer: 33, 33, 34, ... per tick.
        for _ in 0..3 {
            capture.pump(30);
        }
        assert_eq!(capture.frames(), 100);
        for _ in 0..27 {
            capture.pump(30);
        }
        assert_eq!(capture.frames(), 1000);
    }

    #[test]
    fn an_empty_capture_leaves_no_pcm_file() {
        let folder = std::env::temp_dir().join(format!(
            "vera20k-audio-unit-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("empty.f32le");
        assert!(!silent_capture(SAMPLE_RATE).finish(&path).unwrap());
        assert!(!path.exists());
        let mut capture = silent_capture(SAMPLE_RATE);
        capture.pump(45);
        assert!(capture.finish(&path).unwrap());
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            980 * u64::from(CHANNELS) * 4
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
