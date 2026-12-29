//! Opt-in checked expanded roster loading for the JSON Lines CLI.
//!
//! The roster file is a separate versioned JSON document; it never replaces
//! or extends the legacy `--opponents 0..7` flag or its wire behavior.

use std::path::Path;

use crate::skirmish_launch::expanded_roster::{
    CheckedExpandedRoster, ExpandedRosterV1, MAX_EXPANDED_ROSTER_FILE_BYTES,
};

/// Parse and check one version 1 expanded roster JSON document.
pub fn parse_expanded_roster_json(text: &str) -> Result<CheckedExpandedRoster, String> {
    let document: ExpandedRosterV1 =
        serde_json::from_str(text).map_err(|error| format!("expanded roster JSON: {error}"))?;
    document.check()
}

/// Read and check one expanded roster file, bounded to 256 KiB.
pub fn load_expanded_roster_file(path: &Path) -> Result<CheckedExpandedRoster, String> {
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !metadata.is_file() {
        return Err(format!("{}: not a regular file", path.display()));
    }
    if metadata.len() > MAX_EXPANDED_ROSTER_FILE_BYTES as u64 {
        return Err(format!(
            "{}: roster file exceeds {MAX_EXPANDED_ROSTER_FILE_BYTES} bytes",
            path.display()
        ));
    }
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if text.len() > MAX_EXPANDED_ROSTER_FILE_BYTES {
        return Err(format!(
            "{}: roster file exceeds {MAX_EXPANDED_ROSTER_FILE_BYTES} bytes",
            path.display()
        ));
    }
    parse_expanded_roster_json(&text).map_err(|error| format!("{}: {error}", path.display()))
}
