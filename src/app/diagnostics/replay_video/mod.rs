//! Hidden replay-to-video run: replay a recorded match through the ordinary
//! playback cursor, read the composed game frames back off the GPU and stream
//! them into ffmpeg. Nothing here changes simulation or replay ownership.

use std::path::PathBuf;

pub(crate) mod encoder;
pub mod session;
pub(crate) mod watermark;

/// Sealed options of `--replay-video`. The replay bytes and the map are the
/// same ones the visible replay launch resolves; only the output differs.
#[derive(Debug, Clone)]
pub struct ReplayVideoRequest {
    pub replay: std::sync::Arc<crate::sim::replay::ReplayLog>,
    /// The `--replay` file's name, printed in the watermark. The log itself
    /// has no path.
    pub replay_name: String,
    pub retail_dir: PathBuf,
    pub map_beside: Option<String>,
    pub replay_sha256: String,
    pub output: PathBuf,
    pub ffmpeg: String,
    pub width: u32,
    pub height: u32,
    /// Recorded ticks between retained frames. The output rate is the
    /// replay's own tick rate divided by this number.
    pub every: u32,
    pub max_ticks: Option<u64>,
    /// Frame the whole playable map instead of following the recorded camera.
    pub full_map: bool,
    /// Omit the sidebar, command bar and other screen-fixed HUD from frames.
    pub hide_ui: bool,
    /// Omit the in-game software cursor from frames.
    pub hide_cursor: bool,
}
