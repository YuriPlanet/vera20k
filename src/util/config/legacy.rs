//! One-time import of the former machine-local config. There is no TOML
//! writer. Once a game directory is recorded in VERA.INI this file is ignored.
use super::profile::{StartupIni, new_profile, read_optional};
use super::*;
use crate::util::ini_writer::set_ini_values;

pub(super) const OLD_FILE: &str = "config.toml";
pub(super) const ORIGINAL: &str = "config.toml.launcher-bak";

#[derive(Debug)]
pub(super) struct Migration {
    pub(super) directory: PathBuf,
    pub(super) source: PathBuf,
    explicit_directory: bool,
    values: Vec<(&'static str, &'static str, String)>,
}

impl Migration {
    /// Only called when the selected INI has neither a game nor a locator.
    pub(super) fn find(directory: &Path, portable: &[PathBuf]) -> Result<Option<Self>> {
        for source in portable {
            if let Some(mut old) = Self::read(source)? {
                if !old.explicit_directory {
                    old.directory = directory.to_owned();
                }
                return Ok(Some(old));
            }
        }
        Self::read(directory)
    }

    fn read(source: &Path) -> Result<Option<Self>> {
        // Old launchers temporarily replaced the user's file for one game.
        // A crash left the original under a different name. Never import the
        // temporary match settings in its place.
        let mut path = source.join(ORIGINAL);
        let bytes = match read_optional(&path)? {
            Some(original) => original,
            None => {
                path = source.join(OLD_FILE);
                let Some(bytes) = read_optional(&path)? else {
                    return Ok(None);
                };
                bytes
            }
        };
        let migration = std::str::from_utf8(&bytes)
            .context("legacy file must be UTF-8")
            .and_then(|text| Self::parse(source, text))
            .context(ConfigFileError { path, parse: true })?;
        Ok(Some(migration))
    }

    fn parse(source: &Path, text: &str) -> Result<Self> {
        let mut directory = source.to_owned();
        let mut section = "";
        let mut values = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') {
                section = section_name(line).context("unterminated legacy section")?;
                continue;
            }
            let (key, raw) = line
                .split_once('=')
                .with_context(|| format!("line {}: expected a key", index + 1))?;
            let key = key.trim();
            let raw = raw.trim();
            ensure!(
                seen.insert((section, key)),
                "duplicate legacy [{section}] {key}"
            );
            let (group, name) = match (section, key) {
                ("paths", "settings_dir") => {
                    directory = source.join(parse_string(raw)?);
                    continue;
                }
                ("paths", "ra2_dir") => ("Paths", "GameDir"),
                ("paths", "mod") => ("Paths", "Mod"),
                ("profile", "name") => ("VERA", "PlayerName"),
                ("graphics", "extra_animations") => ("VERA", "ExtraAnimations"),
                ("graphics", "translucent_fog") => ("VERA", "TranslucentFog"),
                ("graphics", "high_terrain_building_lift") => ("VERA", "HighTerrainBuildingLift"),
                ("gameplay", "input_delay_ticks") => ("VERA", "InputDelayTicks"),
                ("gameplay", "pause_on_focus_loss") => ("VERA", "PauseOnFocusLoss"),
                ("ini", "profile") => ("INI", "Profile"),
                ("ini", "rules") => ("INI", "Rules"),
                ("ini", "art") => ("INI", "Art"),
                ("ini", "ai") => ("INI", "AI"),
                ("ini", "sound") => ("INI", "Sound"),
                ("ini", "eva") => ("INI", "EVA"),
                ("ini", "theme") => ("INI", "Theme"),
                ("ini", "theater_suffix") => ("INI", "TheaterSuffix"),
                ("ini", "battle") => ("INI", "Battle"),
                ("ini", "mission") => ("INI", "Mission"),
                ("ini", "mapsel") => ("INI", "MapSel"),
                ("ini", "modes") => ("INI", "Modes"),
                ("ini", "map_catalog") => ("INI", "MapCatalog"),
                _ => continue,
            };
            let value = match (section, key) {
                ("paths", "ra2_dir") => {
                    let path = parse_string(raw)?;
                    ensure!(!path.is_empty(), "missing legacy game folder");
                    ini_value(
                        source
                            .join(path)
                            .to_str()
                            .context("game folder is not UTF-8")?,
                    )?
                }
                ("gameplay", "input_delay_ticks") => parse_u32(raw)?.to_string(),
                ("graphics" | "gameplay", _) => {
                    if parse_bool(raw)? { "yes" } else { "no" }.to_owned()
                }
                _ => ini_value(&parse_string(raw)?)?,
            };
            values.push((group, name, value));
        }
        ensure!(
            seen.contains(&("paths", "ra2_dir")),
            "missing legacy [paths] ra2_dir"
        );
        Ok(Self {
            source: source.to_owned(),
            directory,
            explicit_directory: seen.contains(&("paths", "settings_dir")),
            values,
        })
    }

    pub(super) fn merge(&self, previous: Option<Vec<u8>>) -> Result<Vec<u8>> {
        let mut bytes = previous.unwrap_or_else(new_profile);
        let profile = StartupIni::new(&bytes);
        if profile.get("Paths", "GameDir")?.is_some() {
            return Ok(bytes);
        }
        let mut missing = Vec::new();
        for (section, key, value) in &self.values {
            if profile.get(section, key)?.is_none() {
                missing.push((*section, *key, value.as_str()));
            }
        }
        for (section, key, value) in missing {
            bytes = set_ini_values(&bytes, section, &[(key, value)]);
        }
        Ok(bytes)
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(super) fn commit(&self, directory: &Path) -> std::io::Result<()> {
        let path = profile_path(directory);
        let previous = read_optional(&path).map_err(std::io::Error::other)?;
        if previous.as_deref().is_none_or(|b| {
            StartupIni::new(b)
                .get("Paths", "GameDir")
                .ok()
                .flatten()
                .is_none()
        }) {
            let contents = self.merge(previous).map_err(std::io::Error::other)?;
            publish_profile(&path, &contents)?;
        }
        // Only old portable setups with an explicit external profile need a
        // locator. The settings themselves always live in that profile.
        if self.explicit_directory
            && resolved_directory(&self.source) != resolved_directory(directory)
        {
            let pointer = profile_path(&self.source);
            let old = read_optional(&pointer)
                .map_err(std::io::Error::other)?
                .unwrap_or_default();
            let folder = ini_value(
                directory
                    .to_str()
                    .ok_or_else(|| std::io::Error::other("settings path is not UTF-8"))?,
            )?;
            publish_profile(
                &pointer,
                &set_ini_values(&old, "Paths", &[("SettingsDir", &folder)]),
            )?;
        }
        Ok(())
    }
}

/// The name in a `[section]` header line, or None when it is unterminated.
fn section_name(line: &str) -> Option<&str> {
    let header = line.split('#').next().unwrap_or_default().trim_end();
    Some(header.strip_prefix('[')?.strip_suffix(']')?.trim())
}

/// A TOML basic string (`"…"`, with backslash escapes) or literal string
/// (`'…'`, taken as written). Windows paths need `'C:\RA2'` or `"C:\\RA2"`.
fn parse_string(value: &str) -> Result<String> {
    if let Some(body) = value.strip_prefix('\'') {
        let (text, rest) = body.split_once('\'').context("unterminated string")?;
        expect_value_end(rest)?;
        return Ok(text.to_owned());
    }
    let body = value
        .strip_prefix('"')
        .context("expected a quoted string")?;
    let mut text = String::new();
    let mut chars = body.char_indices();
    while let Some((index, c)) = chars.next() {
        match c {
            '"' => {
                expect_value_end(&body[index + 1..])?;
                return Ok(text);
            }
            '\\' => {
                let escaped = match chars.next().map(|(_, c)| c) {
                    Some('"') => '"',
                    Some('\\') => '\\',
                    Some('n') => '\n',
                    Some('t') => '\t',
                    Some('r') => '\r',
                    Some('b') => '\u{8}',
                    Some('f') => '\u{c}',
                    Some(kind @ ('u' | 'U')) => {
                        let digits = if kind == 'u' { 4 } else { 8 };
                        let hex: String = chars.by_ref().take(digits).map(|(_, c)| c).collect();
                        u32::from_str_radix(&hex, 16)
                            .ok()
                            .filter(|_| hex.len() == digits)
                            .and_then(char::from_u32)
                            .with_context(|| format!("invalid escape `\\{kind}{hex}`"))?
                    }
                    Some(other) => bail!("invalid escape `\\{other}`"),
                    None => bail!("unterminated string"),
                };
                text.push(escaped);
            }
            c => text.push(c),
        }
    }
    bail!("unterminated string")
}

fn parse_bool(value: &str) -> Result<bool> {
    match bare_value(value) {
        "true" => Ok(true),
        "false" => Ok(false),
        other => bail!("expected true or false, found `{other}`"),
    }
}

fn parse_u32(value: &str) -> Result<u32> {
    let number = bare_value(value);
    // TOML allows `_` between digits.
    number.replace('_', "").parse().with_context(|| {
        format!(
            "expected a whole number from 0 to {}, found `{number}`",
            u32::MAX
        )
    })
}

/// An unquoted value: everything before a `#` comment.
fn bare_value(value: &str) -> &str {
    value.split('#').next().unwrap_or_default().trim_end()
}

/// Only whitespace and a `#` comment may follow a quoted value.
fn expect_value_end(rest: &str) -> Result<()> {
    let rest = rest.trim_start();
    ensure!(
        rest.is_empty() || rest.starts_with('#'),
        "unexpected `{rest}` after the value"
    );
    Ok(())
}
