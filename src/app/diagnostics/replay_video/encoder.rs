//! Raw-frame sink for replay video. It owns one ffmpeg child process and
//! nothing else: the app hands it already-composed BGRA8 frames after the
//! production renderer's GPU readback.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

use anyhow::{Context, Result, ensure};

use crate::app::diagnostics::replay_video::watermark::ReplayWatermark;

/// One ffmpeg process consuming tight BGRA frames on stdin.
pub(crate) struct ReplayVideoEncoder {
    child: Child,
    stdin: ChildStdin,
    pub(crate) width: u32,
    pub(crate) height: u32,
    frames: u64,
    program: String,
    /// Pictures go to a sibling temporary file first: the audio track only
    /// exists once the last frame has been rendered, so ffmpeg muxes it in a
    /// second, video-copy pass rather than trying to read a growing file.
    final_output: PathBuf,
    silent_output: PathBuf,
    /// ffmpeg reads the font and text files while it encodes; they must live
    /// until the child exits.
    _watermark: ReplayWatermark,
}

impl ReplayVideoEncoder {
    pub(crate) fn start(
        output: &Path,
        program: &str,
        width: u32,
        height: u32,
        fps: u32,
        watermark: ReplayWatermark,
    ) -> Result<Self> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let stem = output
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("replay-video");
        let silent_output =
            output.with_file_name(format!(".{stem}.{}.{stamp}.silent.mp4", std::process::id()));
        ensure!(
            !silent_output.exists(),
            "temporary video path already exists: {}",
            silent_output.display()
        );
        let args = encode_args(&silent_output, width, height, fps, Some(watermark.filter()))?;
        let mut command = Command::new(program);
        command
            .args(&args)
            .stdin(Stdio::piped())
            // ffmpeg's progress goes to stderr; inherit it so a stalled run
            // leaves its own diagnostics in the caller's log.
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        let mut child = command
            .spawn()
            .with_context(|| format!("start video encoder {program:?}"))?;
        let stdin = child
            .stdin
            .take()
            .context("video encoder stdin was not piped")?;
        Ok(Self {
            child,
            stdin,
            width,
            height,
            frames: 0,
            program: program.to_owned(),
            final_output: output.to_path_buf(),
            silent_output,
            _watermark: watermark,
        })
    }

    pub(crate) fn push_frame(&mut self, pixels: &[u8]) -> Result<()> {
        let expected = u64::from(self.width) * u64::from(self.height) * 4;
        ensure!(
            u64::try_from(pixels.len()) == Ok(expected),
            "video frame is {} bytes, expected {expected}",
            pixels.len()
        );
        self.stdin
            .write_all(pixels)
            .context("write a replay frame to the video encoder")?;
        self.frames += 1;
        Ok(())
    }

    /// Close the pipe, wait for the muxer, then attach the captured audio.
    /// Video streams are copied in the second pass, so no picture is encoded
    /// twice and no frame timing is recalculated.
    pub(crate) fn finish(mut self, audio_pcm: Option<&Path>) -> Result<()> {
        self.stdin
            .flush()
            .context("flush replay frames to the video encoder")?;
        drop(self.stdin);
        let status = self
            .child
            .wait()
            .context("wait for the video encoder to finish")?;
        ensure!(
            status.success(),
            "video encoder exited with {status} after {} frames",
            self.frames
        );
        match audio_pcm {
            Some(pcm) if pcm.exists() => {
                let rate = crate::app::diagnostics::replay_video::audio::SAMPLE_RATE.to_string();
                let channels = crate::app::diagnostics::replay_video::audio::CHANNELS.to_string();
                let status = Command::new(&self.program)
                    .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
                    .arg(&self.silent_output)
                    .args(["-f", "f32le", "-ar", &rate, "-ac", &channels, "-i"])
                    .arg(pcm)
                    .args([
                        "-map", "0:v:0", "-map", "1:a:0", "-c:v", "copy", "-c:a", "aac", "-b:a",
                        "160k",
                    ])
                    .arg(&self.final_output)
                    .stdout(Stdio::null())
                    .stderr(Stdio::inherit())
                    .status()
                    .context("mux captured audio into the replay video");
                let muxed = status.as_ref().is_ok_and(|status| status.success());
                if !muxed {
                    // Both intermediates live beside the user's output; a
                    // failed mux must not leave them behind.
                    let _ = std::fs::remove_file(&self.final_output);
                }
                let status = status?;
                ensure!(status.success(), "audio mux exited with {status}");
                let _ = std::fs::remove_file(&self.silent_output);
                let _ = std::fs::remove_file(pcm);
            }
            _ => {
                std::fs::rename(&self.silent_output, &self.final_output).with_context(|| {
                    format!("move silent video to {}", self.final_output.display())
                })?;
            }
        }
        Ok(())
    }

    /// Stop a child whose run failed before it received every frame.
    pub(crate) fn abort(mut self) {
        drop(self.stdin);
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.silent_output);
    }
}

/// Output rate of a replay sampled every `every` recorded ticks. The replay's
/// own tick rate is the source; the video never invents a frame rate.
pub(crate) fn output_fps(tick_hz: u32, every: u32) -> Result<u32> {
    ensure!(
        tick_hz > 0 && tick_hz <= 1000,
        "replay record has no usable tick rate"
    );
    ensure!(every > 0, "--every must be positive");
    // The encoder's timestamps and the recorded audio share the replay's tick
    // rate. A truncated fps would stretch the pictures against a full-length
    // audio track, so require an exact division instead of silently rounding.
    ensure!(
        tick_hz % every == 0,
        "--every {every} does not divide the replay's {tick_hz} Hz tick rate"
    );
    Ok(tick_hz / every)
}

/// Build ffmpeg's argument vector separately so the exact frame contract can
/// be tested without spawning a process.
fn encode_args(
    output: &Path,
    width: u32,
    height: u32,
    fps: u32,
    watermark: Option<&str>,
) -> Result<Vec<OsString>> {
    ensure!(width > 0 && height > 0, "video dimensions must be positive");
    ensure!(
        width % 2 == 0 && height % 2 == 0,
        "yuv420p video needs even dimensions, got {width}x{height}"
    );
    ensure!(
        fps > 0 && fps <= 240,
        "video frame rate {fps} is out of range"
    );
    let size = format!("{width}x{height}");
    let fps = fps.to_string();
    let mut args = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "bgra".into(),
        "-s".into(),
        size.into(),
        "-r".into(),
        fps.into(),
        "-i".into(),
        "pipe:0".into(),
        "-an".into(),
    ];
    if let Some(filter) = watermark {
        args.push("-vf".into());
        args.push(filter.into());
    }
    args.extend([
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-crf".into(),
        "18".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
    ]);
    args.push(output.as_os_str().to_os_string());
    Ok(args)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn ffmpeg_contract_declares_bgra_input_and_the_output_last() {
        let args = encode_args(Path::new("out.mp4"), 640, 480, 15, None).unwrap();
        assert_eq!(args[args.len() - 1], OsString::from("out.mp4"));
        let has = |left: &str, right: &str| {
            args.windows(2)
                .any(|pair| pair[0] == left && pair[1] == right)
        };
        assert!(has("-pix_fmt", "bgra"));
        assert!(has("-r", "15"));
        assert!(has("-s", "640x480"));
        assert!(!args.iter().any(|arg| arg == "-vf"));
    }

    #[test]
    fn watermark_filter_reaches_ffmpeg_before_the_output() {
        let filter = "drawtext=fontfile='C\\:/font.ttf':textfile='C\\:/text.txt'";
        let args = encode_args(Path::new("out.mp4"), 640, 480, 15, Some(filter)).unwrap();
        let at = args
            .iter()
            .position(|arg| arg == "-vf")
            .expect("missing -vf");
        assert_eq!(args[at + 1], OsString::from(filter));
        assert!(at + 2 < args.len() - 1);
    }

    #[test]
    fn sampling_uses_the_recorded_tick_rate_and_refuses_a_slower_than_one_fps() {
        assert_eq!(output_fps(45, 3).unwrap(), 15);
        assert_eq!(output_fps(45, 1).unwrap(), 45);
        assert_eq!(output_fps(45, 45).unwrap(), 1);
        assert!(output_fps(45, 46).is_err());
        assert!(output_fps(0, 1).is_err());
        // A truncated fps would desync the full-length audio track.
        assert!(output_fps(45, 4).is_err());
    }

    #[test]
    fn odd_dimensions_are_refused_before_spawning_ffmpeg() {
        assert!(encode_args(Path::new("out.mp4"), 641, 480, 15, None).is_err());
        assert!(encode_args(Path::new("out.mp4"), 640, 0, 15, None).is_err());
    }
}
