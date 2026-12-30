//! Hidden replay-to-video run: replay a recorded match through the ordinary
//! playback cursor, read the composed game frames back off the GPU and stream
//! them into ffmpeg. Nothing here changes simulation or replay ownership.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};

pub(crate) mod encoder;
pub mod session;
pub(crate) mod watermark;

/// Hidden replay-to-video CLI flag; its values are sealed from the retail
/// switch table just like the capture harnesses'. Built only with
/// `--features video`.
pub const REPLAY_VIDEO_FLAG: &str = "--replay-video";

const REPLAY_VIDEO_USAGE: &str = "\
usage: vera20k --replay-video --replay <replay.json> --ra2-dir <retail-directory> \
--out <new.mp4> [--width <px>] [--height <px>] [--every <ticks>] \
[--max-ticks <n>] [--ffmpeg <program>] [--full-map] \
[--hide-ui] [--hide-cursor]";

/// Sealed options of `--replay-video`. The replay bytes and the map are the
/// same ones the visible replay launch resolves; only the output differs.
///
/// Fields stay crate-private so callers can only construct a request through
/// [`Self::parse_args`], which checks that the destination `.mp4` does not
/// already exist and sits outside a source checkout.
#[derive(Debug, Clone)]
pub struct ReplayVideoRequest {
    pub(crate) replay: Arc<crate::sim::replay::ReplayLog>,
    /// The `--replay` file's name, printed in the watermark. The log itself
    /// has no path.
    pub(crate) replay_name: String,
    pub(crate) retail_dir: PathBuf,
    pub(crate) map_beside: Option<String>,
    pub(crate) replay_sha256: String,
    pub(crate) output: PathBuf,
    pub(crate) ffmpeg: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Recorded ticks between retained frames. The output rate is the
    /// replay's own tick rate divided by this number.
    pub(crate) every: u32,
    pub(crate) max_ticks: Option<u64>,
    /// Frame the whole playable map instead of following the recorded camera.
    pub(crate) full_map: bool,
    /// Omit the sidebar, command bar and other screen-fixed HUD from frames.
    pub(crate) hide_ui: bool,
    /// Omit the in-game software cursor from frames.
    pub(crate) hide_cursor: bool,
}

impl ReplayVideoRequest {
    /// Parse and validate `--replay-video` CLI arguments.
    pub fn parse_args<I, F>(args: I, resolve_map_beside: F) -> Result<Self>
    where
        I: IntoIterator<Item = OsString>,
        F: FnOnce(&Path, &str, &str) -> Result<Option<String>>,
    {
        let mut args = args.into_iter();
        ensure!(
            args.next().as_deref() == Some(OsStr::new(REPLAY_VIDEO_FLAG)),
            "--replay-video must be first; {REPLAY_VIDEO_USAGE}"
        );
        let mut replay = None;
        let mut retail_dir = None;
        let mut output = None;
        let mut ffmpeg = "ffmpeg".to_owned();
        let mut width = 1920_u32;
        let mut height = 1080_u32;
        let mut every = 3_u32;
        let mut max_ticks = None;
        let mut full_map = false;
        let mut hide_ui = false;
        let mut hide_cursor = false;
        let number = |flag: &str, value: OsString| -> Result<u64> {
            let text = value
                .to_str()
                .with_context(|| format!("{flag} must be UTF-8"))?;
            text.parse()
                .with_context(|| format!("{flag} must be a number"))
        };
        while let Some(flag) = args.next() {
            match flag.to_str() {
                Some("--replay") => {
                    let value = PathBuf::from(args.next().context("--replay needs a file")?);
                    ensure!(
                        replay.replace(value).is_none(),
                        "duplicate --replay; {REPLAY_VIDEO_USAGE}"
                    );
                }
                Some("--ra2-dir") => {
                    let value = PathBuf::from(args.next().context("--ra2-dir needs a directory")?);
                    ensure!(
                        retail_dir.replace(value).is_none(),
                        "duplicate --ra2-dir; {REPLAY_VIDEO_USAGE}"
                    );
                }
                Some("--out") => {
                    let value = PathBuf::from(args.next().context("--out needs a new .mp4 file")?);
                    ensure!(
                        output.replace(value).is_none(),
                        "duplicate --out; {REPLAY_VIDEO_USAGE}"
                    );
                }
                Some("--ffmpeg") => {
                    let value = args.next().context("--ffmpeg needs a program name")?;
                    ffmpeg = value.to_str().context("--ffmpeg must be UTF-8")?.to_owned();
                }
                Some("--width") => {
                    let value = number("--width", args.next().context("--width needs a number")?)?;
                    width = u32::try_from(value).context("--width is too large")?;
                }
                Some("--height") => {
                    let value =
                        number("--height", args.next().context("--height needs a number")?)?;
                    height = u32::try_from(value).context("--height is too large")?;
                }
                Some("--every") => {
                    let value = number("--every", args.next().context("--every needs a number")?)?;
                    every = u32::try_from(value).context("--every is too large")?;
                }
                Some("--max-ticks") => {
                    let value = number(
                        "--max-ticks",
                        args.next().context("--max-ticks needs a number")?,
                    )?;
                    ensure!(
                        max_ticks.replace(value).is_none(),
                        "duplicate --max-ticks; {REPLAY_VIDEO_USAGE}"
                    );
                }
                Some("--full-map") => {
                    ensure!(!full_map, "duplicate --full-map; {REPLAY_VIDEO_USAGE}");
                    full_map = true;
                }
                Some("--hide-ui") => {
                    ensure!(!hide_ui, "duplicate --hide-ui; {REPLAY_VIDEO_USAGE}");
                    hide_ui = true;
                }
                Some("--hide-cursor") => {
                    ensure!(
                        !hide_cursor,
                        "duplicate --hide-cursor; {REPLAY_VIDEO_USAGE}"
                    );
                    hide_cursor = true;
                }
                Some("--help") | Some("-h") => bail!("{REPLAY_VIDEO_USAGE}"),
                _ => bail!("unexpected replay-video argument {flag:?}; {REPLAY_VIDEO_USAGE}"),
            }
        }
        let path = replay.context(REPLAY_VIDEO_USAGE)?;
        let retail_dir = retail_dir
            .context(REPLAY_VIDEO_USAGE)?
            .canonicalize()
            .context("replay video retail directory")?;
        ensure!(
            retail_dir.is_dir(),
            "replay video retail path is not a directory"
        );
        let output = output.context(REPLAY_VIDEO_USAGE)?;
        ensure!(
            output.is_absolute() && output.extension() == Some(OsStr::new("mp4")),
            "--out must be an absolute .mp4 path; {REPLAY_VIDEO_USAGE}"
        );
        let parent = output
            .parent()
            .context("video output parent")?
            .canonicalize()
            .context("video output parent")?;
        ensure!(
            !parent.ancestors().any(|dir| dir.join(".git").exists()),
            "video output must be outside a source checkout"
        );
        ensure!(
            !output.exists(),
            "video output already exists: {}",
            output.display()
        );
        ensure!(!ffmpeg.is_empty(), "--ffmpeg needs a program name");
        ensure!(
            width > 0 && height > 0 && width <= 8192 && height <= 8192,
            "video dimensions must be within 1..8192"
        );
        ensure!(
            width.is_multiple_of(2) && height.is_multiple_of(2),
            "video dimensions must be even for yuv420p"
        );
        ensure!(
            every > 0 && every <= 1000,
            "--every must be between 1 and 1000"
        );
        ensure!(
            max_ticks.is_none_or(|n| n > 0),
            "--max-ticks must be positive"
        );
        ensure!(
            !crate::sim::replay::yrrp::is_recording(&path),
            "--replay-video does not work with a CnCNet recording"
        );
        let (replay_log, replay_sha256) = crate::sim::replay::ReplayLog::load_bound(&path)?;
        let tick_hz = replay_log.header.tick_hz;
        ensure!(
            tick_hz > 0 && tick_hz % every == 0,
            "--every {every} does not divide the replay's {tick_hz} Hz tick rate"
        );
        let map_sha256 = replay_log.standalone_startup()?.map_sha256();
        let map_beside = match replay_log.embedded_map() {
            Some(map) => Some(map.to_owned()),
            None => resolve_map_beside(&path, &replay_log.header.map_name, map_sha256)?,
        };
        let replay_name = path
            .file_name()
            .context("--replay must name a file")?
            .to_string_lossy()
            .into_owned();
        Ok(Self {
            replay: Arc::new(replay_log),
            replay_name,
            retail_dir,
            map_beside,
            replay_sha256,
            output: parent.join(output.file_name().context("video output filename")?),
            ffmpeg,
            width,
            height,
            every,
            max_ticks,
            full_map,
            hide_ui,
            hide_cursor,
        })
    }

    pub fn replay(&self) -> &Arc<crate::sim::replay::ReplayLog> {
        &self.replay
    }

    pub fn retail_dir(&self) -> &Path {
        &self.retail_dir
    }

    pub fn replay_sha256(&self) -> &str {
        &self.replay_sha256
    }

    pub fn map_beside(&self) -> Option<&str> {
        self.map_beside.as_deref()
    }
}
