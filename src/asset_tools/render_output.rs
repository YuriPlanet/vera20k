//! Output paths, PNG names and stale-file cleanup shared by the asset
//! render/compare verbs.
//!
//! Every renderer writes numbered frames and a contact sheet under
//! `<out>/render/<sanitised>/`; `asset compare` writes its sheet and variants
//! under `<out>/compare/<sanitised>/`. Keeping the name shapes and cleanup rule
//! here stops one verb writing a file another verb no longer recognises as its
//! own.
//!
//! ## Dependency rules
//! - Part of `asset_tools/`: uses `std` only; no parser, render or archive types.

use std::path::{Path, PathBuf};

/// Subdirectory under the output root shared by every `asset render` format.
pub const RENDER_SUBDIR: &str = "render";

/// Filename stem of a renderer's contact sheet.
pub const SHEET_STEM: &str = "sheet";

/// `<out>/<subdir>/<sanitised>/`, absolutised so the reported paths do not
/// depend on the reader's working directory.
pub fn output_dir(out: &Path, subdir: &str, sanitised: &str) -> PathBuf {
    let root = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    root.join(subdir).join(sanitised)
}

/// `<out>/render/<sanitised>/`, absolutised so the reported paths do not depend
/// on the reader's working directory.
pub fn render_dir(out: &Path, sanitised: &str) -> PathBuf {
    output_dir(out, RENDER_SUBDIR, sanitised)
}

/// `<sanitised>.<index:03>.png`, matching the SHP path's naming so one listing
/// convention covers every renderable format.
pub fn numbered_png_name(sanitised: &str, index: usize) -> String {
    format!("{sanitised}.{index:03}.png")
}

/// `<sanitised>.sheet.png`.
pub fn sheet_png_name(sanitised: &str) -> String {
    stem_png_name(sanitised, SHEET_STEM)
}

/// `<sanitised>.<stem>.png`, for a verb whose sheet has a verb-specific stem.
pub fn stem_png_name(sanitised: &str, stem: &str) -> String {
    format!("{sanitised}.{stem}.png")
}

/// The stem between `<sanitised>.` and `.png`, or `""` for `<sanitised>.png`,
/// when the filename is a PNG this asset's output family could own.
pub fn png_stem<'a>(file_name: &'a str, sanitised: &str) -> Option<&'a str> {
    let rest = file_name.strip_prefix(sanitised)?.strip_prefix('.')?;
    if rest == "png" {
        return Some("");
    }
    rest.strip_suffix(".png").filter(|stem| !stem.is_empty())
}

/// True for `<sanitised>.<digits>.png` and `<sanitised>.sheet.png`, the files
/// written by the SHP, TMP and VXL renderers.
pub fn is_frame_or_sheet_png(file_name: &str, sanitised: &str) -> bool {
    let Some(stem) = png_stem(file_name, sanitised) else {
        return false;
    };
    stem == SHEET_STEM || (!stem.is_empty() && stem.chars().all(|c| c.is_ascii_digit()))
}

/// Remove the previous run's PNGs accepted by `is_generated_output`. Failures
/// are ignored: a stale file is a nuisance, a hard error here would block an
/// otherwise good render.
pub fn clear_stale_outputs(
    dir: &Path,
    sanitised: &str,
    is_generated_output: fn(&str, &str) -> bool,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if is_generated_output(file_name, sanitised) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(all(test, tests_asset_tools))]
mod tests {
    use super::*;

    #[test]
    fn shared_names_cover_every_renderer_and_compare_family() {
        assert_eq!(numbered_png_name("gi.shp", 7), "gi.shp.007.png");
        assert_eq!(sheet_png_name("gi.shp"), "gi.shp.sheet.png");
        assert_eq!(stem_png_name("gi.shp", "compare"), "gi.shp.compare.png");
        assert!(is_frame_or_sheet_png("gi.shp.007.png", "gi.shp"));
        assert!(is_frame_or_sheet_png("gi.shp.sheet.png", "gi.shp"));
        assert!(!is_frame_or_sheet_png("gi.shp.compare.png", "gi.shp"));
        assert_eq!(png_stem("gi.shp.007.png", "gi.shp"), Some("007"));
        assert_eq!(png_stem("gi.shp.png", "gi.shp"), Some(""));
        assert_eq!(png_stem("gi.shp..png", "gi.shp"), None);
        assert!(render_dir(Path::new("target/asset"), "gi.shp").ends_with("render/gi.shp"));
    }
}
