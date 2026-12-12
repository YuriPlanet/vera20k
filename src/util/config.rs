//! Startup settings from the same VERA.INI the game edits. The utility crate
//! has no game dependencies, so startup reads its own keys as raw lines.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

mod legacy;
mod profile;
pub use profile::{FILENAME, ini_value, needs_import, profile_for_game, profile_path};
use profile::{StartupIni, read_optional};
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub use profile::{publish_profile, select_game_folder};

static SETTINGS_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Resolve the switch before a packaged build changes working directory.
pub fn set_settings_dir(path: PathBuf) -> Result<()> {
    ensure!(
        !path.as_os_str().is_empty(),
        "--settings-dir requires a folder"
    );
    SETTINGS_DIR
        .set(std::path::absolute(path)?)
        .map_err(|_| anyhow::anyhow!("supply --settings-dir only once"))
}

pub fn requested_settings_dir() -> Option<&'static Path> {
    SETTINGS_DIR.get().map(PathBuf::as_path)
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
thread_local! {
    static WEB_MOD: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn set_web_mod(folder: Option<String>) {
    WEB_MOD.with(|choice| choice.replace(folder));
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn web_mod() -> Option<String> {
    WEB_MOD.with(|choice| choice.borrow().clone())
}

/// One launch's resolved settings.
#[derive(Debug)]
pub struct GameConfig {
    /// Root INI selection only; does not change archive or gameplay compatibility.
    pub ini: crate::util::ini_roots::IniRootConfig,
    /// File system paths (RA2 install directory).
    pub paths: PathsConfig,
    /// Graphics/window settings (all optional — sensible defaults provided).
    pub graphics: GraphicsConfig,
    /// Deterministic simulation settings.
    pub gameplay: GameplayConfig,
    /// Local player profile (name pre-filled into skirmish/multiplayer setup).
    pub profile: ProfileConfig,
}

/// Local player profile settings.
///
/// `[VERA] PlayerName` is the persistent player handle
/// the setup screen pre-fills into the name field; when unset the setup UI
/// falls back to its own default. This mirrors the original reading the player
/// name from a persistent profile source rather than a baked-in string.
#[derive(Debug, Default)]
pub struct ProfileConfig {
    /// Player name shown/edited in skirmish setup. `None` (or empty) means use
    /// the setup screen's built-in default.
    pub name: Option<String>,
}

impl ProfileConfig {
    /// The configured player name, trimmed; `None` when unset or blank so the
    /// caller can apply its own default.
    pub fn player_name(&self) -> Option<&str> {
        self.name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }
}

/// Paths to external resources (the player's RA2 installation).
#[derive(Debug)]
pub struct PathsConfig {
    /// Path to the user's RA2 installation directory.
    /// MIX files (ra2.mix, language.mix, theme.mix) are loaded from here.
    /// Example: "C:/Program Files/EA Games/Command and Conquer Red Alert II"
    pub ra2_dir: PathBuf,
    /// Writable VERA profile root, always outside the retail asset folder.
    settings_dir: PathBuf,
    /// Previous profile location, read only during the first VERA.INI import.
    legacy_settings_dir: PathBuf,
    /// VERA: the folder in [`PathsConfig::mods_dir`] of the mod to play with,
    /// from `[Paths] Mod`. The text as written: `app::mods` decides whether
    /// it names a usable folder, so a wrong name never stops the config load.
    mod_name: Option<String>,
    saved_game_dir: bool,
    migration: Option<legacy::Migration>,
}

impl PathsConfig {
    /// An options-only profile has no game selection to preserve.
    pub fn has_saved_game_dir(&self) -> bool {
        self.saved_game_dir
    }

    /// VERA.INI and ancillary profile files belong to this writable root.
    pub fn settings_dir(&self) -> &Path {
        &self.settings_dir
    }

    pub fn legacy_settings_dir(&self) -> &Path {
        &self.legacy_settings_dir
    }

    /// VERA's own folder for maps it downloads or receives and for the
    /// random-map dialog's files, so nothing is written into the retail
    /// installation (`map::source::keep_received_map`, `random_map_dir`).
    pub fn downloaded_maps_dir(&self) -> PathBuf {
        self.settings_dir.join("Maps")
    }

    /// VERA's folder of mods, one subfolder each (docs/en/modding.md).
    pub fn mods_dir(&self) -> PathBuf {
        // The browser build keeps mods apart from the saved profile: its page
        // imports the one a launch plays (web.rs `import_mod_file`) and
        // never stores it back.
        if cfg!(all(
            feature = "wasm",
            target_arch = "wasm32",
            target_os = "unknown"
        )) {
            return PathBuf::from(WEB_MODS_DIR);
        }
        self.settings_dir.join("Mods")
    }

    /// The mod folder's name this launch asks for; `None` is the original game.
    pub fn mod_name(&self) -> Option<&str> {
        self.mod_name.as_deref().filter(|name| !name.is_empty())
    }

    /// Client extension modules' local key-value stores, one folder per mod
    /// or map (RFC 0001 section 10, "Storage"; `app::ui_modules::storage`).
    pub fn wasm_storage_dir(&self) -> PathBuf {
        self.settings_dir.join("wasm-storage")
    }

    /// Bot modules players seat on computer seats (RFC 0001 6j,
    /// `bot_files`).
    pub fn bots_dir(&self) -> PathBuf {
        // As the mods: the browser page imports the bots it has (web.rs
        // `import_bot_file`) and never stores them back.
        if cfg!(all(
            feature = "wasm",
            target_arch = "wasm32",
            target_os = "unknown"
        )) {
            return PathBuf::from(WEB_BOTS_DIR);
        }
        self.settings_dir.join("Bots")
    }

    /// VERA's own pictures of maps for the setup screens' previews, by each
    /// map's SHA-256 (`app::map_picture`).
    pub fn map_pictures_dir(&self) -> PathBuf {
        self.settings_dir.join("MapPreviews")
    }

    /// VERA's folder of player-supplied background music. Files here are
    /// auto-indexed for in-match theme playback when `musics/music.ini`
    /// enables it (`audio::custom_music`). Kept beside VERA.INI, never in the
    /// retail installation, like [`Self::downloaded_maps_dir`].
    pub fn musics_dir(&self) -> PathBuf {
        self.settings_dir.join("musics")
    }

    fn separate_settings_from_assets(&mut self) -> Result<()> {
        if resolved_directory(&self.settings_dir).starts_with(resolved_directory(&self.ra2_dir)) {
            self.settings_dir = default_settings_dir()?;
            self.migration = None;
        }
        if self.migration.as_ref().is_some_and(|old| {
            resolved_directory(&old.source).starts_with(resolved_directory(&self.ra2_dir))
        }) {
            self.migration = None;
        }
        ensure!(
            !resolved_directory(&self.settings_dir).starts_with(resolved_directory(&self.ra2_dir)),
            "VERA settings must be outside the game folder; use --settings-dir"
        );
        Ok(())
    }
}

/// The browser build's Mods folder in its in-memory file system.
pub const WEB_MODS_DIR: &str = "/mods";

/// The browser build's Bots folder (`PathsConfig::bots_dir`).
pub const WEB_BOTS_DIR: &str = "/bots";

/// Shared by packaged and direct launches. No writable setting defaults to
/// the retail installation, even when VERA's executable is installed there.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn default_settings_dir() -> Result<PathBuf> {
    // Browser VFS: keep the profile outside imported retail assets, within the
    // launcher's existing persisted user-data namespace.
    Ok(PathBuf::from("/saves/profile"))
}

#[cfg(target_os = "android")]
pub fn default_settings_dir() -> Result<PathBuf> {
    // Android has neither HOME nor a writable working directory at start-up;
    // the cdylib hands its `internal_data_path` over before anything reads a
    // setting, and that folder is also where VERA.INI, saves and
    // logs live once app_bundle has entered it.
    crate::util::platform_dir::get()
        .map(Path::to_path_buf)
        .context("no Android data directory: android_main must call entry::adopt_android_data_dir")
}

#[cfg(not(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "android"
)))]
pub fn default_settings_dir() -> Result<PathBuf> {
    if cfg!(target_os = "windows") {
        if let Some(path) = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
        {
            return Ok(path.join("VERA20k"));
        }
        let home =
            std::env::var_os("USERPROFILE").context("Cannot locate VERA's user settings folder")?;
        return Ok(PathBuf::from(home).join("AppData/Local/VERA20k"));
    }
    let home = PathBuf::from(
        std::env::var_os("HOME").context("Cannot locate VERA's user settings folder")?,
    );
    if cfg!(target_os = "macos") {
        Ok(home.join("Library/Application Support/VERA20k"))
    } else {
        Ok(linux_data_home(std::env::var_os("XDG_DATA_HOME"), &home).join("VERA20k"))
    }
}

fn linux_data_home(xdg_data_home: Option<std::ffi::OsString>, home: &Path) -> PathBuf {
    xdg_data_home
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local/share"))
}

/// Resolve existing ancestors too, so a new subdirectory under a symlinked
/// retail folder cannot become a writable profile root by accident.
fn resolved_directory(path: &Path) -> PathBuf {
    if let Ok(path) = path.canonicalize() {
        return path;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => resolved_directory(parent).join(name),
        _ => path.to_owned(),
    }
}

/// Graphics settings.
///
/// Startup-only choices under `[VERA]`. The options page manages its own keys.
#[derive(Debug)]
pub struct GraphicsConfig {
    /// Retained for sealed capture checks. Interactive sparkles follow the
    /// Options page's DetailLevel.
    pub extra_animations: bool,
    /// VERA presentation option: show terrain through translucent fog while
    /// concealing unseen enemy objects. Off by default for the retail look.
    pub translucent_fog: bool,
    /// VERA presentation option: draw buildings on terrain level 15 and up at
    /// their tile row (`locomotor_visual::building_terrain_correction`). Off
    /// by default: the original game draws them 1-2 px lower.
    pub high_terrain_building_lift: bool,
}

impl Default for GraphicsConfig {
    fn default() -> Self {
        Self {
            extra_animations: true,
            translucent_fog: false,
            high_terrain_building_lift: false,
        }
    }
}

/// Simulation pacing and command scheduling settings.
#[derive(Debug)]
pub struct GameplayConfig {
    /// Session MaxAhead, used by network scheduling and the local production
    /// prediction clock. Offline commands retain their issue-frame stamp.
    pub input_delay_ticks: u32,
    /// Freeze a running match while the window is not the foreground, as
    /// gamemd does when `WM_ACTIVATEAPP` clears. Off by default: the match
    /// keeps simulating behind other windows, and only input stops. Audio is
    /// silenced on a deactivated window either way, because gamemd stops its
    /// primary output on that same edge with nothing configured behind it.
    /// Local pacing policy; never read by the simulation.
    pub pause_on_focus_loss: bool,
}

impl Default for GameplayConfig {
    fn default() -> Self {
        Self {
            input_delay_ticks: default_input_delay_ticks(),
            pause_on_focus_loss: false,
        }
    }
}

/// Session constructor6975C0 stores15 through the CRT initializer
/// 8132F0 ->4E8035 ->6970A0 (active retail gamemd.exe). This is an initial
/// value, not a permanent offline invariant: configuration and negotiated
/// session updates retain authority over the current window.
pub const fn default_input_delay_ticks() -> u32 {
    15
}

impl GameConfig {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn load() -> Result<Self> {
        // The browser mounts one imported game and keeps the selected mod
        // in memory. Desktop paths in an imported profile have no meaning here.
        let directory = default_settings_dir()?;
        let path = profile_path(&directory);
        let bytes = read_optional(&path)?.unwrap_or_default();
        let mut ini = StartupIni::new(&bytes);
        ini.ignore_paths();
        let mut config = ini
            .config(&directory, Path::new("/retail"))
            .context(ConfigFileError { path, parse: true })?;
        config.paths.mod_name = web_mod();
        Ok(config)
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn load() -> Result<Self> {
        let working = std::env::current_dir()?;
        let exe = std::env::current_exe()?;
        let mut config = Self::load_from(&working, &exe)?;
        // The launcher sets these only in the game child's environment.
        // Never patch the player's saved profile for one match.
        if let Some(game) = std::env::var_os("VERA20K_GAME_DIR").filter(|p| !p.is_empty()) {
            config = config.with_retail_directory(working.join(game))?;
        }
        if let Ok(name) = std::env::var("VERA20K_PLAYER_NAME") {
            config.profile.name = Some(name);
        }
        if let Ok(ticks) = std::env::var("VERA20K_INPUT_DELAY_TICKS") {
            config.gameplay.input_delay_ticks = ticks.parse().context("invalid input delay")?;
        }
        for (key, setting) in [
            (
                "VERA20K_EXTRA_ANIMATIONS",
                &mut config.graphics.extra_animations,
            ),
            (
                "VERA20K_TRANSLUCENT_FOG",
                &mut config.graphics.translucent_fog,
            ),
            (
                "VERA20K_HIGH_TERRAIN_BUILDING_LIFT",
                &mut config.graphics.high_terrain_building_lift,
            ),
            (
                "VERA20K_PAUSE_ON_FOCUS_LOSS",
                &mut config.gameplay.pause_on_focus_loss,
            ),
        ] {
            if let Ok(value) = std::env::var(key) {
                *setting = value.parse().with_context(|| format!("invalid {key}"))?;
            }
        }
        Ok(config)
    }

    /// Explicit launch-local assets override; writable settings retain their
    /// existing owner and must still remain outside the selected retail root.
    pub fn with_retail_directory(mut self, directory: PathBuf) -> Result<Self> {
        // The implicit legacy import source follows the installation. Keep
        // an independently configured profile directory as the first source.
        if self.paths.legacy_settings_dir == self.paths.ra2_dir {
            self.paths.legacy_settings_dir = directory.clone();
        }
        self.paths.ra2_dir = directory;
        self.paths.separate_settings_from_assets()?;
        Ok(self)
    }

    pub fn path() -> Option<PathBuf> {
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        return Some(profile_path(&default_settings_dir().ok()?));
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        Self::path_for(
            &std::env::current_dir().ok()?,
            &std::env::current_exe().ok()?,
        )
        .ok()
    }

    pub fn path_for(working: &Path, executable: &Path) -> Result<PathBuf> {
        let source = ProfileSource::locate(working, executable)?;
        Ok(profile_path(&source.directory))
    }

    pub fn load_from(working: &Path, executable: &Path) -> Result<Self> {
        let source = ProfileSource::locate(working, executable)?;
        #[cfg(target_os = "android")]
        let fallback = android_unconfigured_asset_root()?;
        #[cfg(not(target_os = "android"))]
        let fallback = retail_asset_root_from_executable(executable)?;
        let mut config = Self::read_profile(&source.directory, &fallback, &source.portable)?;
        config.paths.separate_settings_from_assets()?;
        Ok(config)
    }

    pub fn load_in(directory: &Path, fallback: &Path) -> Result<Self> {
        let mut config = Self::read_profile(directory, fallback, &[])?;
        config.paths.separate_settings_from_assets()?;
        Ok(config)
    }

    fn read_profile(directory: &Path, fallback: &Path, portable: &[PathBuf]) -> Result<Self> {
        let mut directory = directory.to_owned();
        let mut path = profile_path(&directory);
        let mut bytes = read_optional(&path)?;
        let ini = StartupIni::new(bytes.as_deref().unwrap_or_default());
        let mut migration = None;
        let parse_error = || ConfigFileError {
            path: path.clone(),
            parse: true,
        };
        if let Some(folder) = ini
            .get("Paths", "SettingsDir")
            .with_context(parse_error)?
            .filter(|s| !s.is_empty())
        {
            directory = directory.join(folder);
            path = profile_path(&directory);
            bytes = read_optional(&path)?;
        } else if ini
            .get("Paths", "GameDir")
            .with_context(parse_error)?
            .is_none()
            && let Some(old) = legacy::Migration::find(&directory, portable)?
        {
            let previous = if old.directory == directory {
                bytes
            } else {
                directory = old.directory.clone();
                path = profile_path(&directory);
                read_optional(&path)?
            };
            bytes = Some(old.merge(previous).context(ConfigFileError {
                path: path.clone(),
                parse: true,
            })?);
            migration = Some(old);
        }
        let mut config = StartupIni::new(bytes.as_deref().unwrap_or_default())
            .config(&directory, fallback)
            .context(ConfigFileError { path, parse: true })?;
        config.paths.migration = migration;
        config.apply_ra2_launch();
        Ok(config)
    }

    /// Capture manifests hash exactly cwd/VERA.INI. Reject another source
    /// before a capture can claim that identity for different inputs.
    pub fn validate_capture_profile() -> Result<()> {
        for name in [
            "VERA20K_SETTINGS_DIR",
            "VERA20K_GAME_DIR",
            "VERA20K_PLAYER_NAME",
            "VERA20K_INPUT_DELAY_TICKS",
            "VERA20K_EXTRA_ANIMATIONS",
            "VERA20K_TRANSLUCENT_FOG",
            "VERA20K_HIGH_TERRAIN_BUILDING_LIFT",
            "VERA20K_PAUSE_ON_FOCUS_LOSS",
        ] {
            ensure!(
                std::env::var_os(name).is_none(),
                "{name} cannot override a sealed capture"
            );
        }
        ensure!(
            requested_settings_dir().is_none(),
            "--settings-dir cannot override a sealed capture"
        );
        let cwd = std::env::current_dir()?;
        ensure!(
            profile_path(&cwd) == cwd.join(FILENAME),
            "a capture requires VERA.INI in the working folder"
        );
        let bytes = crate::util::file_system::read(cwd.join(FILENAME))?;
        let ini = StartupIni::new(&bytes);
        ensure!(
            ini.get("Paths", "SettingsDir")?.is_none_or(str::is_empty)
                && ini.get("Paths", "GameDir")?.is_some_and(|s| !s.is_empty()),
            "a capture requires [Paths] GameDir in its own VERA.INI"
        );
        Ok(())
    }

    /// VERA: RA2 mode for this launch, once VERA.INI has been read: the
    /// `-ra2` switch already recorded, or the player's saved edition
    /// (`[VERA] RA2Mode=`, `saved_choice`). Either turns it on for the whole
    /// process (`util::ra2_launch`) and selects its INI roots.
    pub fn use_ra2_mode(&mut self, saved_choice: bool) {
        if saved_choice {
            crate::util::ra2_launch::set(true);
        }
        self.apply_ra2_launch();
    }

    /// VERA: select original Red Alert 2 (`true`) or Yuri's Revenge (`false`)
    /// for an online room launch (`--probe --room` or `-SPAWN` with `[Relay]
    /// Room`), overriding both `-ra2` and VERA.INI's saved `[VERA] RA2Mode=`.
    pub fn force_ra2_mode(&mut self, ra2: bool) {
        crate::util::ra2_launch::set(ra2);
        if ra2 {
            self.apply_ra2_launch();
        } else if self.ini.profile == crate::util::ini_roots::IniProfile::Ra2 {
            self.ini = crate::util::ini_roots::IniRootConfig::default();
        }
    }

    /// RA2 mode replaces the whole `[ini]` policy with the fixed non-md roots.
    /// It wins over anything in VERA.INI so a single switch is sufficient.
    fn apply_ra2_launch(&mut self) {
        if crate::util::ra2_launch::enabled() {
            log::info!("-ra2 launch: selecting original RA2 non-md INI roots");
            self.ini = crate::util::ini_roots::IniRootConfig {
                profile: crate::util::ini_roots::IniProfile::Ra2,
                ..Default::default()
            };
        }
    }
}

/// VERA.INI could not be read or parsed. The context of those failures, so
/// a caller can tell them from the settings folder's and name the file.
#[derive(Debug)]
pub struct ConfigFileError {
    pub path: PathBuf,
    parse: bool,
}

impl ConfigFileError {
    fn read(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            parse: false,
        }
    }
}

impl std::fmt::Display for ConfigFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let verb = if self.parse { "parse" } else { "read" };
        write!(f, "Failed to {verb} config file: {}", self.path.display())
    }
}

/// Choose the INI first. On older portable installs the startup file was
/// beside the program, but the settings, maps and account lived in the
/// platform folder. Those old locations are only import candidates.
struct ProfileSource {
    directory: PathBuf,
    portable: Vec<PathBuf>,
}

impl ProfileSource {
    fn local(directory: PathBuf) -> Self {
        Self {
            directory,
            portable: Vec::new(),
        }
    }

    fn locate(working: &Path, executable: &Path) -> Result<Self> {
        if let Some(folder) = requested_settings_dir() {
            return Ok(Self::local(folder.to_owned()));
        }
        if let Some(dir) = std::env::var_os("VERA20K_SETTINGS_DIR").filter(|p| !p.is_empty()) {
            return Self::discover(vec![working.join(dir)], default_settings_dir());
        }
        #[cfg(target_os = "android")]
        let beside = {
            let _ = executable;
            default_settings_dir()?
        };
        #[cfg(not(target_os = "android"))]
        let beside = retail_asset_root_from_executable(executable)?;
        let mut folders = vec![working.to_owned(), beside];
        folders.dedup();
        Self::discover(folders, default_settings_dir())
    }

    fn discover(mut folders: Vec<PathBuf>, default: Result<PathBuf>) -> Result<Self> {
        use crate::util::file_system as fs;
        for directory in &folders {
            if !matches!(fs::try_exists(profile_path(directory)), Ok(false)) {
                return Ok(Self::local(directory.clone()));
            }
            // A development checkout imports into its own folder, as does
            // an installation without an available platform data directory.
            if (directory.join("Cargo.toml").is_file()
                || default.is_err()
                || cfg!(target_os = "android"))
                && (fs::exists(directory.join(legacy::ORIGINAL))
                    || fs::exists(directory.join(legacy::OLD_FILE)))
            {
                return Ok(Self::local(directory.clone()));
            }
        }
        let directory = default?;
        folders.retain(|p| p != &directory);
        Ok(Self {
            directory,
            portable: folders,
        })
    }
}

/// Fallback game folder Android names when no `VERA.INI` has been written
/// yet (`<data_dir>/ra2`, outside the settings files). Shared with the startup
/// card and import dialog so an unconfigured install still displays
/// `VERA:NoGameInstallation`.
pub fn android_unconfigured_asset_root() -> Result<PathBuf> {
    Ok(default_settings_dir()?.join("ra2"))
}

/// Return the directory that retail `WinMain` makes its file-search root.
#[cfg(any(not(target_os = "android"), test))]
fn retail_asset_root_from_executable(executable: &Path) -> Result<PathBuf> {
    executable
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .with_context(|| {
            format!(
                "Running executable has no containing directory: {}",
                executable.display()
            )
        })
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    struct ConfigFixture(PathBuf);

    impl ConfigFixture {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let root =
                std::env::temp_dir().join(format!("vera20k-config-{}-{id}", std::process::id()));
            std::fs::create_dir(&root).expect("unique config fixture");
            std::fs::create_dir(root.join("launch")).unwrap();
            std::fs::create_dir(root.join("app")).unwrap();
            Self(root)
        }

        fn load(&self) -> Result<GameConfig> {
            GameConfig::load_from(&self.0.join("launch"), &self.0.join("app/vera20k"))
        }

        fn portable(&self) -> Result<GameConfig> {
            let install = self.0.join("app");
            let source = ProfileSource::discover(
                vec![self.0.join("launch"), install.clone()],
                Ok(self.0.join("profile")),
            )?;
            GameConfig::read_profile(&source.directory, &install, &source.portable)
        }
    }

    impl Drop for ConfigFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_configs_keep_retail_executable_directory_discovery() {
        let fixture = ConfigFixture::new();
        let config =
            GameConfig::load_in(&fixture.0.join("launch"), &fixture.0.join("app")).unwrap();
        assert_eq!(config.paths.ra2_dir, fixture.0.join("app"));
        assert_eq!(config.paths.settings_dir(), fixture.0.join("launch"));
    }

    #[test]
    fn local_profile_wins_and_preserves_native_bytes_and_windows_paths() {
        let f = ConfigFixture::new();
        let launch = f.0.join("launch");
        let file = launch.join("vera.ini");
        std::fs::write(f.0.join("app/VERA.INI"), b"[Paths]\nGameDir=app-copy\n").unwrap();
        let original = b"[MultiPlayer]\nHandle=Jos\xe9\n[paths]\ngamEdir=game\nMod=Winter War\n[VERA]\nTranslucentFog=Yes ; test\nInputDelayTicks=2\n[INI]\nProfile=custom\nRules=test.ini\nArt=art.ini\nAI=AI.ini\n";
        std::fs::write(&file, original).unwrap();
        let config = f.load().unwrap();
        assert_eq!(config.paths.ra2_dir, launch.join("game"));
        assert_eq!(config.paths.mod_name(), Some("Winter War"));
        assert_eq!(config.gameplay.input_delay_ticks, 2);
        assert!(config.graphics.translucent_fog);
        assert_eq!(config.ini.rules.as_deref(), Some("test.ini"));
        let game = launch.join(r#"C:\Red Alert 2\尤里; Mod"#);
        select_game_folder(&launch, &game).unwrap();
        assert_eq!(f.load().unwrap().paths.ra2_dir, game);
        assert!(
            std::fs::read(file)
                .unwrap()
                .starts_with(b"[MultiPlayer]\nHandle=Jos\xe9\n")
        );
        assert!(!needs_import(
            &std::fs::read(profile_path(&launch)).unwrap()
        ));
    }

    #[test]
    fn migrates_once_preserving_ini_values_and_explicit_profile_directory() {
        let f = ConfigFixture::new();
        let root = f.0.join("launch");
        let old = root.join(legacy::OLD_FILE);
        let profile = root.join("player/VERA.INI");
        std::fs::create_dir(root.join("player")).unwrap();
        std::fs::write(
            &profile,
            b"[VERA]\nPauseOnFocusLoss=no\n[Audio]\nSoundVolume=0.1\n",
        )
        .unwrap();
        std::fs::write(&old,"[paths]\nra2_dir='retail'\nsettings_dir='player'\nmod='冬天'\n[profile]\nname=\"Commander\"\n[gameplay]\ninput_delay_ticks=1_0\npause_on_focus_loss=true\n[ini]\ntheater_suffix='xx'\n[graphics]\ntranslucent_fog=true\n").unwrap();
        let config = f.portable().unwrap();
        assert_eq!(config.paths.settings_dir(), root.join("player"));
        assert!(!config.gameplay.pause_on_focus_loss);
        assert!(config.graphics.translucent_fog);
        assert_eq!(config.gameplay.input_delay_ticks, 10);
        assert_eq!(config.ini.theater_suffix.as_deref(), Some("xx"));
        assert_eq!(config.profile.player_name(), Some("Commander"));
        assert_eq!(config.paths.mod_name(), Some("冬天"));
        assert!(!root.join(FILENAME).exists());
        config.paths.commit_migration().unwrap();
        let bytes = std::fs::read(&profile).unwrap();
        assert!(bytes.windows(15).any(|s| s == b"SoundVolume=0.1"));
        assert!(!needs_import(&bytes));
        std::fs::write(&old, "broken").unwrap();
        assert_eq!(f.portable().unwrap().paths.ra2_dir, root.join("retail"));
        assert_eq!(f.portable().unwrap().paths.mod_name(), Some("冬天"));
    }

    #[test]
    fn first_install_preserves_import_marker_and_rejects_line_injection() {
        let f = ConfigFixture::new();
        let root = f.0.join("launch");
        let game = f.0.join("game");
        select_game_folder(&root, &game).unwrap();
        assert!(needs_import(&std::fs::read(root.join(FILENAME)).unwrap()));
        assert!(profile_for_game(&root, &f.0.join("foo\nMod=bad")).is_err());
        assert!(profile_for_game(&root, &root).is_err());
        assert_eq!(f.load().unwrap().paths.ra2_dir, game);
    }

    #[test]
    fn legacy_install_without_a_profile_imports_on_first_play_only() {
        let f = ConfigFixture::new();
        let location = f.0.join("launch");
        let old = location.join(legacy::OLD_FILE);
        std::fs::write(location.join("Cargo.toml"), b"").unwrap();
        let original = "\u{feff}[paths]\nra2_dir=\"games/\\u5c24\\u91cc\"\nmod='Winter;War'\n[gameplay]\ninput_delay_ticks = 2 # local\n[graphics]\nvsync=ignored\n";
        std::fs::write(&old, original).unwrap();
        let config = f.load().unwrap();
        assert_eq!(config.paths.ra2_dir, location.join("games/尤里"));
        assert!(!location.join(FILENAME).exists());
        config.paths.commit_migration().unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), original);
        let profile = std::fs::read(location.join(FILENAME)).unwrap();
        assert!(needs_import(&profile));
        std::fs::write(old, "no longer a valid file").unwrap();
        let current = f.load().unwrap();
        assert_eq!(current.gameplay.input_delay_ticks, 2);
        assert_eq!(current.paths.mod_name(), Some("Winter;War"));
        assert!(current.paths.migration.is_none());
        assert_eq!(current.paths.settings_dir(), location);
    }

    #[test]
    fn selector_cannot_create_a_profile_in_the_game_directory() {
        let f = ConfigFixture::new();
        let game = f.0.join("app");
        assert!(select_game_folder(&game, &game).is_err());
        assert!(select_game_folder(&game.join("player"), &game).is_err());
        assert!(!game.join(FILENAME).exists());
        assert!(!game.join("player").exists());
    }

    #[test]
    fn old_portable_game_without_settings_dir_keeps_user_data_and_recovers_launcher_original() {
        let f = ConfigFixture::new();
        let default = f.0.join("profile");
        let install = f.0.join("app");
        std::fs::create_dir_all(default.join("Mods")).unwrap();
        std::fs::write(default.join(FILENAME), b"[Audio]\nSoundVolume=0.25\n").unwrap();
        std::fs::write(
            install.join(legacy::OLD_FILE),
            "[paths]\nra2_dir='temporary'\n",
        )
        .unwrap();
        std::fs::write(
            install.join(legacy::ORIGINAL),
            "[paths]\nra2_dir='original'\n",
        )
        .unwrap();
        let cfg = f.portable().unwrap();
        assert_eq!(cfg.paths.settings_dir(), default);
        assert_eq!(cfg.paths.ra2_dir, install.join("original"));
        assert!(cfg.paths.mods_dir().exists());
        let profile = default.join(FILENAME);
        assert_eq!(
            std::fs::read(&profile).unwrap(),
            b"[Audio]\nSoundVolume=0.25\n"
        );
        cfg.paths.commit_migration().unwrap();
        let saved = std::fs::read(&profile).unwrap();
        assert!(saved.starts_with(b"[Audio]\nSoundVolume=0.25"));

        let check = || {
            let loaded = f.portable().unwrap();
            assert_eq!(loaded.paths.settings_dir(), default);
            assert_eq!(loaded.paths.ra2_dir, install.join("original"));
            assert!(loaded.paths.migration.is_none());
            loaded.paths.commit_migration().unwrap();
            assert_eq!(std::fs::read(&profile).unwrap(), saved);
            assert!(!install.join(FILENAME).exists());
        };
        let backup = install.join(legacy::ORIGINAL);
        let old = install.join(legacy::OLD_FILE);
        check();
        std::fs::write(&backup, b"broken backup").unwrap();
        check();
        std::fs::remove_file(backup).unwrap();
        std::fs::write(&old, b"broken config").unwrap();
        check();
        std::fs::write(&old, "[paths]\nra2_dir='other'\nsettings_dir='elsewhere'\n").unwrap();
        check();
        std::fs::remove_file(&old).unwrap();
        check();
        std::fs::create_dir(old).unwrap();
        check();
    }

    #[test]
    fn portable_ini_and_checkout_keep_their_own_profiles() {
        let f = ConfigFixture::new();
        let launch = f.0.join("launch");
        let install = f.0.join("app");
        let default = f.0.join("profile");
        std::fs::create_dir(&default).unwrap();
        std::fs::write(default.join(FILENAME), "[Paths]\nGameDir=platform\n").unwrap();
        std::fs::write(launch.join(legacy::OLD_FILE), "[paths]\nra2_dir='dev'\n").unwrap();
        std::fs::write(install.join("vera.ini"), "[Paths]\nGameDir=local\n").unwrap();
        assert_eq!(f.portable().unwrap().paths.ra2_dir, install.join("local"));
        std::fs::write(launch.join("Cargo.toml"), "").unwrap();
        let checkout = f.portable().unwrap();
        assert_eq!(checkout.paths.settings_dir(), launch);
        assert_eq!(checkout.paths.ra2_dir, launch.join("dev"));
    }

    #[test]
    fn selecting_a_game_cannot_silently_change_a_redirected_profile() {
        let f = ConfigFixture::new();
        let game = f.0.join("launch/game");
        let source = f.0.join("launch");
        let folder = game.join("player");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(source.join(FILENAME), "[Paths]\nSettingsDir=game/player\n").unwrap();
        assert!(select_game_folder(&source, &game).is_err());
        assert!(!folder.join(FILENAME).exists());
        select_game_folder(&source, &f.0.join("app")).unwrap();
        assert_eq!(f.load().unwrap().paths.ra2_dir, f.0.join("app"));
        assert!(folder.join(FILENAME).is_file());
    }

    #[test]
    fn capture_is_bound_to_the_working_directory_profile() {
        const CHILD: &str = "VERA20K_TEST_CAPTURE_PROFILE";
        if let Ok(expected) = std::env::var(CHILD) {
            assert_eq!(
                GameConfig::validate_capture_profile().is_ok(),
                expected == "valid"
            );
            return;
        }
        let fixture = ConfigFixture::new();
        let launch = fixture.0.join("launch");
        let run = |valid: bool, override_game: bool| {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .current_dir(&launch)
                .args([
                    "--exact",
                    "util::config::tests::capture_is_bound_to_the_working_directory_profile",
                ])
                .env(CHILD, if valid { "valid" } else { "invalid" });
            for (key, _) in std::env::vars_os() {
                if key != CHILD && key.to_string_lossy().starts_with("VERA20K_") {
                    child.env_remove(key);
                }
            }
            if override_game {
                child.env("VERA20K_GAME_DIR", "elsewhere");
            }
            let output = child.output().unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        std::fs::write(launch.join(FILENAME), "[Paths]\nGameDir=game\n").unwrap();
        run(true, false);
        run(false, true);
        std::fs::write(launch.join(FILENAME), "[Paths]\nSettingsDir=elsewhere\n").unwrap();
        run(false, false);
    }

    #[test]
    fn invalid_bootstrap_settings_are_reported_without_rewriting() {
        let f = ConfigFixture::new();
        let path = f.0.join("launch/VERA.INI");
        for bad in [
            "[VERA]\nInputDelayTicks=-1",
            "[INI]\nProfile=custom",
            "[VERA]\nTranslucentFog=maybe",
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(
                f.load()
                    .unwrap_err()
                    .downcast_ref::<ConfigFileError>()
                    .is_some()
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bad);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_linux_data_folder_follows_xdg_data_home() {
        use std::ffi::OsString;
        let home = Path::new("/home/<you>");
        assert_eq!(
            linux_data_home(Some("/data/me".into()), home),
            Path::new("/data/me")
        );
        for unusable in [None, Some(OsString::new()), Some("relative/data".into())] {
            assert_eq!(
                linux_data_home(unusable, home),
                Path::new("/home/<you>/.local/share")
            );
        }
    }

    /// Host-native paths: `Path` only splits on the host's separators, so a
    /// Windows literal has no parent on Linux or macOS.
    fn host_path(windows: &str, unix: &str) -> PathBuf {
        PathBuf::from(if cfg!(windows) { windows } else { unix })
    }

    #[test]
    fn retail_asset_root_is_the_executable_directory() {
        let directory = host_path(r"C:\Westwood\RA2", "/opt/westwood/ra2");
        let executable = directory.join("gamemd.exe");
        assert_eq!(
            retail_asset_root_from_executable(&executable).expect("module directory"),
            directory
        );
    }

    #[test]
    fn retail_asset_root_preserves_a_volume_root_boundary() {
        let root = host_path(r"C:\", "/");
        let executable = root.join("gamemd.exe");
        assert_eq!(
            retail_asset_root_from_executable(&executable).expect("volume root"),
            root
        );
    }

    #[test]
    fn force_ra2_mode_switches_both_directions_and_preserves_custom_profile() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "util::config::tests::force_ra2_mode_child",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("VERA20K_FORCE_RA2_CHILD", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("VERA20K_FORCE_RA2_CHILD=done"),
            "{output:?}"
        );
    }

    #[test]
    fn force_ra2_mode_child() {
        if std::env::var_os("VERA20K_FORCE_RA2_CHILD").is_none() {
            return;
        }
        use crate::util::ini_roots::IniProfile;

        let mut cfg = StartupIni::new(b"")
            .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
            .unwrap();
        assert_eq!(cfg.ini.profile, IniProfile::Yr);

        cfg.force_ra2_mode(true);
        assert!(crate::util::ra2_launch::enabled());
        assert_eq!(cfg.ini.profile, IniProfile::Ra2);

        cfg.force_ra2_mode(false);
        assert!(!crate::util::ra2_launch::enabled());
        assert_eq!(cfg.ini.profile, IniProfile::Yr);

        cfg.ini.profile = IniProfile::Custom;
        cfg.force_ra2_mode(false);
        assert!(!crate::util::ra2_launch::enabled());
        assert_eq!(cfg.ini.profile, IniProfile::Custom);

        println!("VERA20K_FORCE_RA2_CHILD=done");
    }
}
