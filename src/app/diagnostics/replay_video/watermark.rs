//! Lower-left watermark on every replay-video frame. The text is handed to
//! ffmpeg through a temporary file, so a replay name with quotes, colons or
//! non-ASCII characters cannot turn into a filter-graph injection. The face
//! comes from the fonts the engine already embeds; no system font lookup is
//! needed on any platform.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};

/// VERA's public source, printed on every encoded frame.
const REPOSITORY: &str = "https://github.com/YuriPlanet/vera20k";

/// Owns the temporary font/text files for the life of one ffmpeg process.
pub(crate) struct ReplayWatermark {
    folder: PathBuf,
    filter: String,
}

impl ReplayWatermark {
    pub(crate) fn new(replay_name: &str, height: u32) -> Result<Self> {
        let fonts = crate::render::text_engine::fonts::bundled();
        // Noto Sans covers the labels; the CJK face also covers a replay file
        // named with Chinese, Japanese or Korean characters.
        let face = if replay_name.is_ascii() {
            fonts.first()
        } else {
            fonts.get(1)
        }
        .and_then(|font| font.data)
        .context("replay video has no bundled watermark font")?;
        ensure!(!face.is_empty(), "bundled watermark font is empty");

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("system clock predates the Unix epoch")?
            .as_nanos();
        let folder = std::env::temp_dir().join(format!(
            "vera20k-replay-video-watermark-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir(&folder)
            .with_context(|| format!("create watermark folder {}", folder.display()))?;
        match Self::write_files(&folder, face, replay_name, height) {
            Ok(filter) => Ok(Self { folder, filter }),
            Err(error) => {
                let _ = fs::remove_dir_all(&folder);
                Err(error)
            }
        }
    }

    fn write_files(folder: &Path, face: &[u8], replay_name: &str, height: u32) -> Result<String> {
        let font = folder.join("watermark.ttf");
        let text = folder.join("watermark.txt");
        fs::write(&font, face).context("write watermark font")?;
        // drawtext's default expansion interprets % and { in a text file;
        // a replay file name is data, never a filter directive.
        let body = format!(
            "VERA20K v{} | {REPOSITORY}\nreplay: {replay_name}",
            env!("CARGO_PKG_VERSION")
        );
        fs::write(&text, body).context("write watermark text")?;
        Ok(filter(&font, &text, height))
    }

    pub(crate) fn filter(&self) -> &str {
        &self.filter
    }
}

impl Drop for ReplayWatermark {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Escape a path for use inside a ffmpeg filter graph. Rust passes argv
/// directly, so only ffmpeg's own escaping applies: the Windows drive colon
/// and backslashes must be quoted here, not for a shell.
fn filter_path(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut escaped = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            ':' | '\'' | '\\' | ',' | ';' | '[' | ']' => escaped.push('\\'),
            _ => {}
        }
        escaped.push(ch);
    }
    escaped
}

/// Two lines above the game's bottom bar with a translucent plate behind
/// them. The face scales with the picture so a 640px preview and a 1080p
/// export keep the same relative size; the bottom gap clears the sidebar
/// commands drawn along the frame's lower edge.
fn filter(font: &Path, text: &Path, height: u32) -> String {
    let size = (height / 36).clamp(14, 36);
    let border = (size / 3).clamp(6, 12);
    let left = size + 6;
    let bottom = ((height as f32 * 0.09) as u32)
        .clamp(48, 120)
        .max(size + 16);
    let font = filter_path(font);
    let text = filter_path(text);
    format!(
        "drawtext=fontfile='{font}':textfile='{text}':expansion=none:\
         fontsize={size}:fontcolor=white:box=1:boxcolor=black@0.55:boxborderw={border}:\
         x={left}:y=h-th-{bottom}:line_spacing=6"
    )
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_are_escaped_for_the_filter_graph() {
        let escaped = filter_path(Path::new(r"C:\Users\haojun\Temp\a,b'c.ttf"));
        assert_eq!(escaped, r"C\:/Users/haojun/Temp/a\,b\'c.ttf");
    }

    #[test]
    fn watermark_text_carries_version_repository_and_replay_name() {
        let folder = std::env::temp_dir().join(format!(
            "vera20k-watermark-unit-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&folder).unwrap();
        let graph =
            ReplayWatermark::write_files(&folder, b"not a real font", "replay's 1:2.json", 640)
                .unwrap();
        assert_eq!(
            fs::read(folder.join("watermark.ttf")).unwrap(),
            b"not a real font"
        );
        let text = fs::read_to_string(folder.join("watermark.txt")).unwrap();
        assert_eq!(
            text,
            format!(
                "VERA20K v{} | {REPOSITORY}\nreplay: replay's 1:2.json",
                env!("CARGO_PKG_VERSION")
            )
        );
        assert!(!graph.contains("github.com"));
        assert!(graph.contains("drawtext=fontfile="));
        assert!(graph.contains("fontsize=17"));
        assert!(graph.contains("y=h-th-57"));
        assert!(
            filter(
                &folder.join("watermark.ttf"),
                &folder.join("watermark.txt"),
                1080
            )
            .contains("y=h-th-97")
        );
        fs::remove_dir_all(&folder).unwrap();
    }
}
