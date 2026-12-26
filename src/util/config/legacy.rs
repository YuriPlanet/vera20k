//! One-time import of the former machine-local config. There is no TOML
//! writer. A migrated installation always starts from its INI.
use super::profile::{StartupIni, new_profile, read_optional};
use super::*;
use crate::util::ini_writer::set_ini_values;

pub(super) const OLD_FILE: &str = "config.toml";
pub(super) const ORIGINAL: &str = "config.toml.launcher-bak";

/// A second portable install, or a link that cannot live in the program
/// directory, has a deterministic location under the user's data directory.
pub(super) fn private_directory(platform: &Path, source: &Path) -> PathBuf {
    let id = installation_id(source).unwrap_or_else(|| {
        crate::util::sha256::sha256_hex(resolved_directory(source).as_os_str().as_encoded_bytes())
    });
    platform.join("Profiles").join(id)
}

fn path_value(path: &Path) -> Result<String> {
    Ok(ini_value(
        path.to_str().context("profile path is not UTF-8")?,
    )?)
}

/// Preserve the reference relative to the folder that now owns it. Do not
/// canonicalize the game itself: it may be offline or reached through a link.
fn rebase(source: &Path, directory: &Path, game: &Path) -> PathBuf {
    if game.is_absolute() || source == directory {
        return game.to_owned();
    }
    let from = resolved_directory(directory);
    let to = resolved_directory(source);
    for parent in from.ancestors() {
        if let Ok(tail) = to.strip_prefix(parent) {
            let up: PathBuf = from
                .ancestors()
                .take_while(|p| *p != parent)
                .map(|_| "..")
                .collect();
            return up.join(tail).join(game);
        }
    }
    // A profile on a different volume has no relative route to the game.
    source.join(game)
}

/// A new mount point or drive letter can change the program path. Two
/// installations with identical game files still have different directories.
/// A filesystem without a usable identity cannot prove that a directory moved.
#[cfg(any(unix, windows))]
fn installation_id(directory: &Path) -> Option<String> {
    #[cfg(unix)]
    let (volume, index) = {
        use std::os::unix::fs::MetadataExt;
        let info = directory.metadata().ok()?;
        (info.dev(), info.ino())
    };
    #[cfg(windows)]
    let (volume, index) = {
        let handle = winapi_util::Handle::from_path_any(directory).ok()?;
        let info = winapi_util::file::information(&handle).ok()?;
        (info.volume_serial_number(), info.file_index())
    };
    (index != 0).then(|| crate::util::sha256::sha256_hex(format!("{volume}:{index}").as_bytes()))
}

#[cfg(not(any(unix, windows)))]
fn installation_id(_: &Path) -> Option<String> {
    None
}

/// A different removable drive can reuse the same letter. A path is
/// evidence only on filesystems where we cannot compare directory IDs.
pub(super) fn same_installation(owner: &Path, id: Option<&str>, candidate: &Path) -> bool {
    if let Some(id) = id
        && let Some(actual) = installation_id(candidate)
    {
        return id == actual;
    }
    resolved_directory(owner) == resolved_directory(candidate)
}

/// Check permission without testing a write during a read-only preview.
fn read_only(directory: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_ADD_FILE: u32 = 2;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        std::fs::OpenOptions::new()
            .access_mode(FILE_ADD_FILE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(directory)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
    }
    #[cfg(all(unix, not(target_os = "horizon")))]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(directory.as_os_str().as_bytes()) else {
            return true;
        };
        // Mode bits alone do not say whether this player can create files.
        // SAFETY: path is a NUL-terminated string valid for this call.
        let denied = unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) } != 0;
        denied
            || directory
                .metadata()
                .is_ok_and(|m| m.permissions().readonly())
    }
    #[cfg(any(target_os = "horizon", not(any(unix, windows))))]
    {
        let _ = directory;
        false
    }
}

#[derive(Debug)]
pub(super) struct Migration {
    directory: PathBuf,
    pub(super) source: PathBuf,
    game: PathBuf,
    settings: Option<PathBuf>,
    platform: Option<PathBuf>,
    previous_install: Option<PathBuf>,
    initial_profile: Option<Vec<u8>>,
    values: Vec<(&'static str, &'static str, String)>,
}

impl Migration {
    pub(super) fn find(
        directory: &Path,
        portable: &[PathBuf],
        platform: Option<&Path>,
        ini: &StartupIni<'_>,
    ) -> Result<(PathBuf, Option<Self>)> {
        let current = || (directory.to_owned(), None);
        let parse_error = || ConfigFileError {
            path: profile_path(directory),
            parse: true,
        };
        let redirect = ini
            .get("Paths", "SettingsDir")
            .with_context(parse_error)?
            .filter(|s| !s.is_empty());
        if let Some(folder) = redirect {
            // A private locator stands in for a file beside the program.
            // Its relative path follows that program when the drive moves.
            if let [source] = portable
                && platform != Some(directory)
            {
                return Ok((join_folder(source, Path::new(folder)), None));
            }
            if portable.is_empty() {
                return Ok((join_folder(directory, Path::new(folder)), None));
            }
        }
        let game_dir = ini.get("Paths", "GameDir").with_context(parse_error)?;
        let configured = game_dir.is_some() || redirect.is_some();
        let owner = if redirect.is_some() {
            // A locator in the shared folder belongs to the packaged app.
            Some(directory.to_owned())
        } else {
            ini.installation(directory).with_context(parse_error)?
        };
        if configured && portable.is_empty() {
            return Ok(current());
        }
        let id = ini.get("Paths", "InstallId").with_context(parse_error)?;
        if let Some(previous) = &owner
            && let Some(source) = portable
                .iter()
                .find(|dir| same_installation(previous, id, dir))
        {
            if resolved_directory(previous) == resolved_directory(source) {
                return Ok(current());
            }
            return Ok((
                directory.to_owned(),
                Some(Self {
                    directory: directory.to_owned(),
                    source: source.clone(),
                    game: game_dir.unwrap_or_default().into(),
                    settings: None,
                    platform: None,
                    previous_install: Some(previous.clone()),
                    initial_profile: None,
                    values: Vec::new(),
                }),
            ));
        }

        for source in portable {
            // An unmarked profile predates installation ownership. Leave it
            // alone unless a separate, unconverted custom profile is present.
            let unmarked = configured && owner.is_none();
            let mut old = match Self::read(source) {
                Ok(Some(old)) => old,
                Ok(None) => continue,
                Err(_) if unmarked => continue,
                Err(error) => return Err(error),
            };
            if unmarked && !old.has_separate_profile(directory).unwrap_or(false) {
                continue;
            }
            // The first player keeps the old shared folder. Give a second
            // portable copy a local INI so it can move with the program.
            old.prepare(if configured { source } else { directory }, platform)?;
            return Ok((old.directory.clone(), Some(old)));
        }
        if configured {
            // An installation with no old settings of its own must not
            // acquire write access to another portable game's profile.
            if owner.is_some()
                && let Some(program) = portable.last()
            {
                return Ok((private_directory(directory, program), None));
            }
            return Ok(current());
        }
        let Some(mut old) = Self::read(directory)? else {
            return Ok(current());
        };
        old.prepare(directory, platform)?;
        Ok((old.directory.clone(), Some(old)))
    }

    fn has_separate_profile(&self, platform: &Path) -> Result<bool> {
        if self.settings.is_none()
            || resolved_directory(&self.directory) == resolved_directory(platform)
        {
            return Ok(false);
        }
        let Some(bytes) = read_optional(&profile_path(&self.directory))? else {
            return Ok(false);
        };
        let ini = StartupIni::new(&bytes);
        Ok(ini.get("Paths", "GameDir")?.is_none() && ini.get("Paths", "SettingsDir")?.is_none())
    }

    fn prepare(&mut self, default: &Path, platform: Option<&Path>) -> Result<()> {
        self.platform = platform.map(Path::to_owned);
        if self.settings.is_none() {
            self.directory = default.to_owned();
        }
        let game = resolved_directory(&self.source.join(&self.game));
        if resolved_directory(&self.directory) == resolved_directory(&self.source)
            && read_only(&self.source)
        {
            let platform = platform.context("no writable folder for the player profile")?;
            self.initial_profile = read_optional(&profile_path(&self.source))?;
            self.directory = private_directory(platform, &self.source);
            self.settings = None;
        }
        if resolved_directory(&self.directory).starts_with(&game) {
            // The old engine used the per-user folder even if settings_dir
            // explicitly named a directory inside the retail installation.
            let platform = platform.context("no writable profile outside the game folder")?;
            self.directory = if resolved_directory(default).starts_with(&game) {
                // A local, options-only INI inside the game must stay untouched.
                // Its private replacement takes priority on subsequent starts.
                self.initial_profile = read_optional(&profile_path(&self.source))?;
                private_directory(platform, &self.source)
            } else {
                default.to_owned()
            };
            self.settings = None;
        }
        ensure!(
            !resolved_directory(&self.directory).starts_with(&game),
            "VERA settings must be outside the game folder"
        );
        let game_value = if self.settings.is_none() && self.source != self.directory {
            // A portable install owns a per-user INI. Relative game paths
            // still start at the portable program, which can move as a unit.
            self.values
                .push(("Paths", "InstallDir", path_value(&self.source)?));
            if let Some(id) = installation_id(&self.source) {
                self.values.push(("Paths", "InstallId", id));
            }
            self.game.clone()
        } else {
            if platform == Some(&self.directory) {
                self.values.push(("Paths", "InstallDir", ".".into()));
            }
            rebase(&self.source, &self.directory, &self.game)
        };
        self.values
            .push(("Paths", "GameDir", path_value(&game_value)?));
        Ok(())
    }

    fn read(source: &Path) -> Result<Option<Self>> {
        // Old launchers temporarily replaced the user's file for one game.
        // A crash left the original under a different name. Never import the
        // temporary match settings in its place.
        let mut path = source.join(ORIGINAL);
        if !path
            .try_exists()
            .with_context(|| ConfigFileError::read(&path))?
        {
            path = source.join(OLD_FILE);
        }
        // Never block startup on a pipe or another special file, or
        // substitute a temporary match config for an unreadable backup.
        if !path.is_file() {
            return Ok(None);
        }
        let Some(bytes) = read_optional(&path)? else {
            return Ok(None);
        };
        let migration = std::str::from_utf8(&bytes)
            .context("legacy file must be UTF-8")
            .and_then(|text| Self::parse(source, text))
            .context(ConfigFileError { path, parse: true })?;
        Ok(Some(migration))
    }

    fn parse(source: &Path, text: &str) -> Result<Self> {
        let mut settings = None;
        let mut game = None;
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
                    settings = Some(PathBuf::from(parse_string(raw)?));
                    continue;
                }
                ("paths", "ra2_dir") => {
                    let path = parse_string(raw)?;
                    ensure!(!path.is_empty(), "missing legacy game folder");
                    game = Some(PathBuf::from(path));
                    continue;
                }
                ("paths", "mod") => ("Paths", "Mod"),
                ("profile", "name") => ("VERA", "PlayerName"),
                ("graphics", "extra_animations") => ("VERA", "ExtraAnimations"),
                ("graphics", "translucent_fog") => ("VERA", "TranslucentFog"),
                ("graphics", "fog_hides_objects") => ("VERA", "FogHidesObjects"),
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
                ("gameplay", "input_delay_ticks") => parse_u32(raw)?.to_string(),
                ("graphics" | "gameplay", _) => {
                    if parse_bool(raw)? { "yes" } else { "no" }.to_owned()
                }
                _ => ini_value(&parse_string(raw)?)?,
            };
            values.push((group, name, value));
        }
        Ok(Self {
            source: source.to_owned(),
            directory: settings
                .as_ref()
                .map_or_else(|| source.to_owned(), |path| join_folder(source, path)),
            game: game.context("missing legacy [paths] ra2_dir")?,
            settings,
            platform: None,
            previous_install: None,
            initial_profile: None,
            values,
        })
    }

    pub(super) fn merge(&self, previous: Option<Vec<u8>>) -> Result<Vec<u8>> {
        let mut bytes = previous
            .or_else(|| self.initial_profile.clone())
            .unwrap_or_else(new_profile);
        let profile = StartupIni::new(&bytes);
        if let Some(previous) = &self.previous_install {
            ensure!(
                profile.installation(&self.directory)?.as_ref() == Some(previous),
                "profile changed during relocation"
            );
            let root = path_value(&self.source)?;
            return Ok(set_ini_values(&bytes, "Paths", &[("InstallDir", &root)]));
        }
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
    pub(super) fn commit(&self, directory: &Path, active_game: &Path) -> std::io::Result<()> {
        let path = profile_path(directory);
        let previous = read_optional(&path).map_err(std::io::Error::other)?;
        let contents = self
            .merge(previous.clone())
            .map_err(std::io::Error::other)?;
        if previous.as_deref() != Some(&contents) {
            publish_profile(&path, &contents)?;
        }
        if let Some(settings) = &self.settings
            && resolved_directory(&self.source) != resolved_directory(directory)
        {
            // Never place even a locator among the original assets. If an
            // install is read-only, save just the link under the user's data.
            let source = resolved_directory(&self.source);
            let safe = |dir: &Path| {
                !dir.starts_with(resolved_directory(&self.source.join(&self.game)))
                    && !dir.starts_with(resolved_directory(active_game))
            };
            if safe(&source) {
                match write_locator(&self.source, settings) {
                    Ok(()) => return Ok(()),
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::PermissionDenied
                                | std::io::ErrorKind::ReadOnlyFilesystem
                        ) =>
                    {
                        ()
                    }
                    Err(e) => return Err(e),
                }
            }
            let platform = self
                .platform
                .as_deref()
                .ok_or_else(|| std::io::Error::other("no writable folder for the profile link"))?;
            let private = private_directory(platform, &self.source);
            if !safe(&resolved_directory(&private)) {
                return Err(std::io::Error::other(
                    "cannot write a profile link in the game folder",
                ));
            }
            write_locator(&private, settings)?;
        }
        Ok(())
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn write_locator(source: &Path, settings: &Path) -> std::io::Result<()> {
    let pointer = profile_path(source);
    let old = read_optional(&pointer)
        .map_err(std::io::Error::other)?
        .unwrap_or_default();
    let folder = path_value(settings).map_err(std::io::Error::other)?;
    publish_profile(
        &pointer,
        &set_ini_values(&old, "Paths", &[("SettingsDir", &folder)]),
    )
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
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                expect_value_end(chars.as_str())?;
                return Ok(text);
            }
            '\\' => {
                let escaped = match chars.next() {
                    Some('"') => '"',
                    Some('\\') => '\\',
                    Some('n') => '\n',
                    Some('t') => '\t',
                    Some('r') => '\r',
                    Some('b') => '\u{8}',
                    Some('f') => '\u{c}',
                    Some(kind @ ('u' | 'U')) => {
                        let digits = if kind == 'u' { 4 } else { 8 };
                        let hex: String = chars.by_ref().take(digits).collect();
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
