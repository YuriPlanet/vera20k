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
    pub(crate) fn new(client_version: &str, replay_name: &str, height: u32) -> Result<Self> {
        let fonts = crate::render::text_engine::fonts::bundled();
        // Noto Sans covers the labels; the CJK face also covers a replay file
        // named with Chinese, Japanese or Korean characters.
        let face = if replay_name.is_ascii() {
            fonts.first()
        } else {
            fonts.get(1)
        }
        .and_then(|font| font.embedded_bytes())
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
        match Self::write_files(&folder, &face, client_version, replay_name, height) {
            Ok(filter) => Ok(Self { folder, filter }),
            Err(error) => {
                let _ = fs::remove_dir_all(&folder);
                Err(error)
            }
        }
    }

    fn write_files(
        folder: &Path,
        face: &[u8],
        client_version: &str,
        replay_name: &str,
        height: u32,
    ) -> Result<String> {
        let font = folder.join("watermark.ttf");
        let text = folder.join("watermark.txt");
        fs::write(&font, face).context("write watermark font")?;
        // drawtext's default expansion interprets % and { in a text file;
        // a replay file name is data, never a filter directive.
        let body = format!("VERA20K v{client_version} | {REPOSITORY}\nreplay: {replay_name}");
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

#[cfg(all(test, any(tests_app_replay_video, tests_app_tactical_capture)))]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_are_escaped_for_the_filter_graph() {
        let escaped = filter_path(Path::new(r"C:\Fonts\Temp\a,b'c.ttf"));
        assert_eq!(escaped, r"C\:/Fonts/Temp/a\,b\'c.ttf");
    }

    #[test]
    fn watermark_first_line_uses_passed_client_version() {
        let watermark = ReplayWatermark::new("0.4.9", "match.json", 1080).unwrap();
        let text = fs::read_to_string(watermark.folder.join("watermark.txt")).unwrap();
        let first_line = text.lines().next().unwrap();
        assert_eq!(first_line, format!("VERA20K v0.4.9 | {REPOSITORY}"));
        assert_eq!(text.lines().nth(1), Some("replay: match.json"));
    }

    #[test]
    fn watermark_writes_the_cjk_face_for_a_chinese_replay_name() {
        // Installer builds keep optional fonts outside the executable.
        if option_env!("VERA20K_LANGUAGE_FOLDER").is_some() {
            return;
        }
        let watermark = ReplayWatermark::new("0.5.2", "战役.json", 1080).unwrap();
        let face = fs::read(watermark.folder.join("watermark.ttf")).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../render/fonts/NotoSansCJKsc-Regular.otf");
        assert!(face == fs::read(source).unwrap());
        let text = fs::read_to_string(watermark.folder.join("watermark.txt")).unwrap();
        assert_eq!(text.lines().nth(1), Some("replay: 战役.json"));
    }
}
