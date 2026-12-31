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
pub use profile::{
    FILENAME, change_mod_mixes, ini_value, needs_import, profile_for_game, profile_path,
    read_mod_mixes, read_mod_order, replace_folder, settle_mod_order, write_mod_order,
};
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

/// Only an explicit -SPAWN launch can opt into a launcher-owned profile.
/// An environment override alone must never select the ordinary game profile.
#[cfg(windows)]
pub fn isolated_spawn_dir() -> Option<&'static Path> {
    requested_settings_dir()
        .filter(|_| std::env::var("VERA20K_ISOLATED_SPAWN").is_ok_and(|value| value == "1"))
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
    /// How finished diagnostic replay segments are retained on disk.
    pub replay: ReplayConfig,
}

/// How the files of finished matches under `replays/` are retained.
///
/// A match leaves one `.vrep` file or, where it cannot be played back, a
/// diagnostic segment of plain JSON. This setting only controls what happens
/// to *older* files afterwards: delete the oldest of each kind, and gzip the
/// segments before that. It is app-owned bookkeeping, never simulation input.
///
/// `[VERA] CompressReplays=` is explicit so a player can keep every finished
/// match. When it is off nothing the game wrote to `replays/` is archived or
/// deleted, so the newest file is always identifiable by its name and
/// modification time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayConfig {
    /// Gzip older segments and prune beyond `keep_segments`, or keep every
    /// segment as plain JSON. Defaults to `true` for compatibility.
    pub compress: bool,
    /// `.vrep` files, and apart from them segments (gzip included), kept when
    /// `compress` is on.
    pub keep_segments: usize,
    /// Newest segments left as plain JSON when `compress` is on.
    pub keep_plain_segments: usize,
    /// `[VERA] ShareReplays=`: send the lobby the replay of an online match
    /// anyone could join, for vera20k.org to show.
    pub share: bool,
}

impl Default for ReplayConfig {
    fn default() -> Self {
        Self {
            compress: true,
            keep_segments: 20,
            keep_plain_segments: 5,
            share: true,
        }
    }
}

impl ReplayConfig {
    /// Clamp counts to a safe range: at least one segment is kept, and the
    /// plain count never exceeds the total. Applied at load time so a bad
    /// hand-edited value cannot delete the segment just written.
    pub fn normalized(mut self) -> Self {
        self.keep_segments = self.keep_segments.max(1);
        // Keep at least the newest segment plain: the replay-history archive
        // reads that exact .json path right after the flush, so gzipping it
        // here would make the archive step fail.
        self.keep_plain_segments = self.keep_plain_segments.clamp(1, self.keep_segments);
        self
    }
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
    /// The mods to play with in load order, at most 32: [`Self::mod_name`]'s,
    /// or the `[MultiMod]` list that starts with it.
    mod_order: Vec<String>,
    /// The mixes the Mods page lists, from `[ModMix1]` and so on.
    mod_mixes: Vec<ModMix>,
    saved_game_dir: bool,
    migration: Option<legacy::Migration>,
}

/// Two or more mods played together, which the player keeps under one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModMix {
    /// The player's name for it. Empty: it is called after its mods.
    pub name: String,
    /// The mods' folders in load order.
    pub folders: Vec<String>,
}

impl ModMix {
    /// Whether it is the mix that plays `folders` in this order.
    pub fn plays(&self, folders: &[String]) -> bool {
        self.folders.len() == folders.len()
            && self.folders.iter().zip(folders).all(|(a, b)| a.eq_ignore_ascii_case(b))
    }
}

/// A change to the player's mixes ([`change_mod_mixes`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MixChange {
    /// Keep this mix, or give the one with its mods its name.
    Keep(ModMix),
    /// Replace the saved mix of `from` folders and order with `to`, keeping
    /// its place in the list; a mix that is gone falls back to [`Self::Keep`].
    Edit { from: Vec<String>, to: ModMix },
    /// Forget the mix of these mods.
    Drop(Vec<String>),
    /// A mod's folder has the name `to` now, or is gone. A mix that has one mod
    /// left, or is the same as another then, goes with it.
    Replace { folder: String, to: Option<String> },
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

    /// The launcher must still pass the original root while an import
    /// is pending, even when maps and profiles already live elsewhere.
    pub fn migration_source(&self) -> Option<&Path> {
        self.migration.as_ref().map(|old| old.source.as_path())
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

    /// The mod folders this launch asks for, in load order; none is the
    /// original game.
    pub fn mod_order(&self) -> &[String] {
        &self.mod_order
    }

    /// The player's mixes of mods, whichever this launch asks for.
    pub fn mod_mixes(&self) -> &[ModMix] {
        &self.mod_mixes
    }

    /// Play with `folder` alone, or the original game, whatever the settings
    /// say: a browser page names its mod itself.
    #[cfg(any(
        test,
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    fn select(&mut self, folder: Option<String>) {
        self.mod_order = folder.iter().cloned().collect();
        self.mod_name = folder;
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

    /// Player-installed co-pilot client modules (`ui.wasm`, RFC 0001 6i / 10).
    pub fn copilots_dir(&self) -> PathBuf {
        if cfg!(all(
            feature = "wasm",
            target_arch = "wasm32",
            target_os = "unknown"
        )) {
            return PathBuf::from(WEB_COPILOTS_DIR);
        }
        self.settings_dir.join("Copilots")
    }

    /// Co-pilot module search folders in priority order: the player's writable
    /// [`Self::copilots_dir`] first, then any read-only bundled `Copilots/`
    /// resource folder shipped beside the packaged application.
    pub fn copilots_dirs(&self) -> Vec<PathBuf> {
        let user = self.copilots_dir();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let bundled = bundled_copilots_dir()
            .filter(|dir| resolved_directory(dir) != resolved_directory(&user));
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let bundled: Option<PathBuf> = None;
        std::iter::once(user).chain(bundled).collect()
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
        self.separate_settings_from_assets_in(default_settings_dir().ok().as_deref())
    }

    fn separate_settings_from_assets_in(&mut self, platform: Option<&Path>) -> Result<()> {
        if resolved_directory(&self.settings_dir).starts_with(resolved_directory(&self.ra2_dir)) {
            self.settings_dir = platform
                .context("no writable profile outside the game folder")?
                .to_owned();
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

/// The browser build's Copilots folder (`PathsConfig::copilots_dir`).
pub const WEB_COPILOTS_DIR: &str = "/copilots";

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn bundled_copilots_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let program = exe.parent()?;
    crate::util::platform_dir::packaged_resource_dir(program, "Copilots")
}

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

#[cfg(target_os = "horizon")]
pub fn default_settings_dir() -> Result<PathBuf> {
    // Horizon has no HOME; the Switch shell sets platform_dir to the selected
    // SD profile folder before the engine starts.
    Ok(crate::util::platform_dir::get()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("sdmc:/switch/vera20k")))
}

#[cfg(not(any(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    target_os = "android",
    target_os = "horizon"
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

/// Whether `path` names a place of its own rather than one under another.
///
/// Horizon spells the SD card's root `sdmc:/`, which `Path::is_absolute` does
/// not recognise: it only knows a leading `/`. Keeping `sdmc:` rooted stops
/// `join_folder` from doubling it into `sdmc:/switch/vera20k/sdmc:/game`.
fn is_rooted(path: &Path) -> bool {
    path.is_absolute()
        || path.to_str().is_some_and(|text| {
            text.as_bytes()
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"sdmc:/"))
        })
}

/// Join a rebased path even before a first-run profile directory exists.
/// A parent component after a real symlink must retain its filesystem meaning.
fn join_folder(base: &Path, path: &Path) -> PathBuf {
    if is_rooted(path) {
        return path.to_owned();
    }
    let mut result = base.to_owned();
    for component in path.components() {
        if component == std::path::Component::ParentDir
            && result.file_name().is_some()
            && !result.is_symlink()
        {
            result.pop();
        } else {
            result.push(component);
        }
    }
    result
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
    /// Opt in to translucent rendering outside matches that already use
    /// mist. Fog of War enables mist in skirmish, LAN and online play.
    pub translucent_fog: bool,
    /// Keep original shroud shading while concealing objects under Fog of War.
    pub fog_hides_objects: bool,
    /// Local skirmish radar. An unset preference follows the active mod.
    pub radar_coverage: Option<bool>,
    /// Selection drawer. An unset preference follows the active mod.
    pub unit_command_panel: Option<bool>,
    /// VERA presentation option: draw buildings on terrain level 15 and up at
    /// their tile row (`locomotor_visual::building_terrain_correction`). Off
    /// by default: the original game draws them 1-2 px lower.
    pub high_terrain_building_lift: bool,
}

impl GraphicsConfig {
    /// An explicit translucent preference wins when both settings are on.
    pub fn translucent_shroud(&self, match_fog: bool) -> bool {
        self.translucent_fog || (match_fog && !self.fog_hides_objects)
    }

    pub fn conceals_objects(&self, match_fog: bool, fog_of_war: bool) -> bool {
        match_fog || self.translucent_fog || (self.fog_hides_objects && fog_of_war)
    }
}

impl Default for GraphicsConfig {
    fn default() -> Self {
        Self {
            extra_animations: true,
            translucent_fog: false,
            fog_hides_objects: false,
            radar_coverage: None,
            unit_command_panel: None,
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
    pub fn load() -> Result<Self> {
        Self::load_with_game(None)
    }

    /// [`Self::load`] for a start that names its game folder (a replay's
    /// `--ra2-dir`).
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn load_with_game(game: Option<&Path>) -> Result<Self> {
        // The browser mounts one imported game and keeps the selected mod
        // in memory. Desktop paths in an imported profile have no meaning here.
        let directory = default_settings_dir()?;
        let path = profile_path(&directory);
        let bytes = read_optional(&path)?.unwrap_or_default();
        let mut ini = StartupIni::new(&bytes);
        ini.ignore_paths();
        let mut config = ini
            .config(&directory, game.unwrap_or(Path::new("/retail")))
            .context(ConfigFileError { path, parse: true })?;
        config.paths.select(web_mod());
        Ok(config)
    }

    /// [`Self::load`] for a start that names its game folder (a replay's
    /// `--ra2-dir`), which wins over `VERA20K_GAME_DIR`.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn load_with_game(game: Option<&Path>) -> Result<Self> {
        let working = std::env::current_dir()?;
        #[cfg(target_os = "horizon")]
        let exe = working.join("vera20k-client.nro");
        #[cfg(not(target_os = "horizon"))]
        let exe = std::env::current_exe()?;
        // The launcher sets these only in the game child's environment.
        // Never patch the player's saved profile for one match.
        let game = game.map(Path::to_path_buf).or_else(|| {
            std::env::var_os("VERA20K_GAME_DIR")
                .filter(|p| !p.is_empty())
                .map(|game| working.join(game))
        });
        let mut config = Self::load_from_with_game(&working, &exe, game)?;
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
                "VERA20K_FOG_HIDES_OBJECTS",
                &mut config.graphics.fog_hides_objects,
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

    pub fn path() -> Option<PathBuf> {
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        return Some(profile_path(&default_settings_dir().ok()?));
        #[cfg(target_os = "horizon")]
        {
            let working = std::env::current_dir().ok()?;
            return Self::path_for(&working, &working.join("vera20k-client.nro")).ok();
        }
        #[cfg(not(any(
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
            target_os = "horizon"
        )))]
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
        Self::load_from_with_game(working, executable, None)
    }

    /// A game folder the start names replaces the profile's or the fallback
    /// before the settings check, which then judges only the folder this
    /// launch plays. The Windows launcher installs the engine in its settings
    /// folder, so checking the program's folder first would fail the start.
    pub fn load_from_with_game(
        working: &Path,
        executable: &Path,
        game: Option<PathBuf>,
    ) -> Result<Self> {
        let source = ProfileSource::locate(working, executable)?;
        #[cfg(target_os = "android")]
        let fallback = android_unconfigured_asset_root()?;
        #[cfg(target_os = "horizon")]
        let fallback = PathBuf::from("sdmc:/game");
        #[cfg(not(any(target_os = "android", target_os = "horizon")))]
        let fallback = retail_asset_root_from_executable(executable)?;
        let mut config = Self::read_profile(
            &source.directory,
            &fallback,
            &source.portable,
            default_settings_dir().ok().as_deref(),
        )?;
        if let Some(game) = game {
            // The implicit legacy import source follows the installation. Keep
            // an independently configured profile directory as the first source.
            if config.paths.legacy_settings_dir == config.paths.ra2_dir {
                config.paths.legacy_settings_dir = game.clone();
            }
            config.paths.ra2_dir = game;
        }
        config.paths.separate_settings_from_assets()?;
        Ok(config)
    }

    pub fn load_in(directory: &Path, fallback: &Path) -> Result<Self> {
        let mut config =
            Self::read_explicit(directory, fallback, default_settings_dir().ok().as_deref())?;
        config.paths.separate_settings_from_assets()?;
        Ok(config)
    }

    /// The folder picker and installer must follow the same binding as
    /// an explicit startup, including a link kept in per-user storage.
    fn read_explicit(directory: &Path, fallback: &Path, platform: Option<&Path>) -> Result<Self> {
        let source = ProfileSource::explicit(directory, platform);
        Self::read_profile(&source.directory, fallback, &source.portable, platform)
    }

    /// Read-only discovery for a launcher inspecting a particular installation.
    /// Use the same search and import preview as a process started in that folder.
    pub fn for_installation(directory: &Path, platform: &Path) -> Result<Self> {
        let source = ProfileSource::discover(vec![directory.to_owned()], Ok(platform.to_owned()))?;
        let mut config = Self::read_profile(
            &source.directory,
            directory,
            &source.portable,
            Some(platform),
        )?;
        config
            .paths
            .separate_settings_from_assets_in(Some(platform))?;
        Ok(config)
    }

    fn read_profile(
        directory: &Path,
        fallback: &Path,
        portable: &[PathBuf],
        platform: Option<&Path>,
    ) -> Result<Self> {
        let mut directory = directory.to_owned();
        let mut path = profile_path(&directory);
        let mut bytes = read_optional(&path)?;
        let ini = StartupIni::new(bytes.as_deref().unwrap_or_default());
        let (target, migration) = legacy::Migration::find(&directory, portable, platform, &ini)?;
        if target != directory {
            directory = target;
            path = profile_path(&directory);
            bytes = read_optional(&path)?;
        }
        if let Some(old) = &migration {
            bytes = Some(old.merge(bytes).context(ConfigFileError {
                path: path.clone(),
                parse: true,
            })?);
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
            "VERA20K_FOG_HIDES_OBJECTS",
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

    fn bound(directory: PathBuf, program: &Path) -> Self {
        Self {
            directory,
            portable: vec![program.to_owned()],
        }
    }

    fn private(program: &Path, platform: &Path) -> Option<Self> {
        let directory = legacy::private_directory(platform, program);
        crate::util::file_system::exists(profile_path(&directory))
            .then(|| Self::bound(directory, program))
    }

    /// A named directory stays explicit. Follow only the binding belonging
    /// to that exact installation, never an unrelated platform profile.
    fn explicit(folder: &Path, platform: Option<&Path>) -> Self {
        if let Some(platform) = platform.filter(|p| *p != folder) {
            if let Some(private) = Self::private(folder, platform) {
                return private;
            }
            if !profile_path(folder).exists()
                && let Ok(Some(bytes)) = read_optional(&profile_path(platform))
                && let ini = StartupIni::new(&bytes)
                && let Ok(Some(owner)) = ini.installation(platform)
                && let Ok(id) = ini.get("Paths", "InstallId")
                && legacy::same_installation(&owner, id, folder)
            {
                return Self::bound(platform.to_owned(), folder);
            }
        }
        Self::local(folder.to_owned())
    }

    fn locate(working: &Path, executable: &Path) -> Result<Self> {
        if let Some(folder) = requested_settings_dir() {
            return Ok(Self::explicit(
                folder,
                default_settings_dir().ok().as_deref(),
            ));
        }
        if let Some(dir) = std::env::var_os("VERA20K_SETTINGS_DIR").filter(|p| !p.is_empty()) {
            return Self::discover(vec![working.join(dir)], default_settings_dir());
        }
        #[cfg(any(target_os = "android", target_os = "horizon"))]
        let beside = {
            let _ = executable;
            default_settings_dir()?
        };
        #[cfg(not(any(target_os = "android", target_os = "horizon")))]
        let beside = retail_asset_root_from_executable(executable)?;
        let mut folders = vec![working.to_owned(), beside];
        folders.dedup();
        Self::discover(folders, default_settings_dir())
    }

    fn discover(mut folders: Vec<PathBuf>, default: Result<PathBuf>) -> Result<Self> {
        use crate::util::file_system as fs;
        for directory in &folders {
            if let Ok(platform) = &default
                && directory != platform
                && let Some(private) = Self::private(directory, platform)
            {
                return Ok(private);
            }
            if !matches!(fs::try_exists(profile_path(directory)), Ok(false)) {
                return Ok(Self::local(directory.clone()));
            }
            // A development checkout imports into its own folder, as does
            // an installation without an available platform data directory.
            if (directory.join("Cargo.toml").is_file()
                || default.is_err()
                || cfg!(any(target_os = "android", target_os = "horizon")))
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
#[cfg(any(not(any(target_os = "android", target_os = "horizon")), test))]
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
            GameConfig::read_profile(
                &source.directory,
                &install,
                &source.portable,
                Some(&self.0.join("profile")),
            )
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
    fn fog_object_concealment_keeps_match_visibility_and_can_use_classic_shading() {
        let f = ConfigFixture::new();
        std::fs::write(f.0.join("launch/VERA.INI"), "").unwrap();
        let mut graphics = f.load().unwrap().graphics;
        assert!(!graphics.fog_hides_objects);
        assert!(graphics.translucent_shroud(true));
        assert!(graphics.conceals_objects(true, true));
        assert!(!graphics.conceals_objects(false, true));
        std::fs::write(f.0.join("launch/VERA.INI"), "[VERA]\nFogHidesObjects=yes\n").unwrap();
        graphics = f.load().unwrap().graphics;
        assert!(graphics.fog_hides_objects);
        assert!(!graphics.translucent_shroud(true));
        assert!(!graphics.translucent_shroud(false));
        assert!(graphics.conceals_objects(true, true));
        assert!(graphics.conceals_objects(false, true));
        assert!(!graphics.conceals_objects(false, false));
        graphics.translucent_fog = true;
        assert!(graphics.translucent_shroud(true));
        assert!(graphics.conceals_objects(false, false));
    }

    #[test]
    fn hud_preferences_distinguish_a_missing_value_from_a_player_opt_out() {
        let f = ConfigFixture::new();
        let defaults = f.load().unwrap().graphics;
        assert_eq!(defaults.unit_command_panel, None);
        assert_eq!(defaults.radar_coverage, None);
        let profile = f.0.join("launch/VERA.INI");
        std::fs::write(&profile, "[VERA]\nUnitCommandPanel=no\nRadarCoverage=yes\n").unwrap();
        let config = f.load().unwrap();
        assert_eq!(config.graphics.unit_command_panel, Some(false));
        assert_eq!(config.graphics.radar_coverage, Some(true));
        assert!(!config.graphics.translucent_fog);
        std::fs::write(&profile, "[VERA]\nUnitCommandPanel=\n").unwrap();
        assert_eq!(f.load().unwrap().graphics.unit_command_panel, None);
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
    fn upgrading_two_installations_keeps_both_profiles_independent_in_either_order() {
        for reverse in [false, true] {
            let f = ConfigFixture::new();
            let a = f.0.join("app");
            let b = f.0.join("second");
            let platform = f.0.join("profile");
            let player = b.join("player");
            std::fs::create_dir_all(&player).unwrap();
            std::fs::create_dir_all(&platform).unwrap();
            for (root, text) in [
                (&a, "[paths]\nra2_dir='one'\n"),
                (&b, "[paths]\nra2_dir='two'\nsettings_dir='player'\n"),
            ] {
                std::fs::write(root.join(legacy::OLD_FILE), text).unwrap();
            }
            for (dir, tick) in [(&platform, 8), (&player, 2)] {
                std::fs::write(
                    dir.join(FILENAME),
                    format!("[VERA]\nInputDelayTicks={tick}\n"),
                )
                .unwrap();
            }
            let load = |dir: &Path| GameConfig::for_installation(dir, &platform).unwrap();
            let mut cases = [(&a, &platform, 8), (&b, &player, 2)];
            if reverse {
                cases.reverse();
            }
            for (root, target, tick) in cases {
                let other = if target == &player {
                    &platform
                } else {
                    &player
                };
                let original = std::fs::read(other.join(FILENAME)).unwrap();
                let config = load(root);
                assert_eq!(config.paths.settings_dir(), target);
                assert_eq!(config.gameplay.input_delay_ticks, tick);
                config.paths.commit_migration().unwrap();
                assert_eq!(std::fs::read(other.join(FILENAME)).unwrap(), original);
                std::fs::write(
                    root.join(legacy::OLD_FILE),
                    "[paths]\nra2_dir='other'\nsettings_dir='other'\n",
                )
                .unwrap();
                std::fs::write(root.join(legacy::ORIGINAL), "corrupted backup").unwrap();
            }
            for (root, target, tick) in cases {
                let loaded = load(root);
                assert_eq!(loaded.paths.settings_dir(), target);
                assert_eq!(loaded.gameplay.input_delay_ticks, tick);
                assert!(loaded.paths.migration.is_none());
            }
        }
    }

    #[test]
    fn two_portable_games_with_implicit_settings_do_not_overwrite_each_other() {
        let f = ConfigFixture::new();
        let a = f.0.join("app");
        let b = f.0.join("launch");
        let platform = f.0.join("profile");
        for (root, name) in [(&a, "First"), (&b, "Second")] {
            std::fs::write(
                root.join(legacy::OLD_FILE),
                format!("[paths]\nra2_dir='game'\nmod='{name}'\n"),
            )
            .unwrap();
            let config = GameConfig::for_installation(root, &platform).unwrap();
            assert_eq!(config.paths.mod_name(), Some(name));
            config.paths.commit_migration().unwrap();
            std::fs::remove_file(root.join(legacy::OLD_FILE)).unwrap();
        }
        let first = GameConfig::for_installation(&a, &platform).unwrap();
        let second = GameConfig::for_installation(&b, &platform).unwrap();
        assert_ne!(first.paths.settings_dir(), second.paths.settings_dir());
        assert_eq!(first.paths.settings_dir(), platform);
        assert_eq!(first.paths.mod_name(), Some("First"));
        assert_eq!(second.paths.mod_name(), Some("Second"));
    }

    #[test]
    fn relative_games_and_locators_follow_a_moved_portable_tree() {
        for settings in [
            "settings_dir='.'",
            "settings_dir='../user'",
            "settings_dir='player'",
            "",
        ] {
            let f = ConfigFixture::new();
            let platform = f.0.join("profile");
            let parent = f.0.join("old");
            let install = parent.join("app");
            let game = parent.join("game; 游戏");
            std::fs::create_dir_all(&install).unwrap();
            std::fs::create_dir_all(&game).unwrap();
            for name in ["RA2.MIX", "ra2md.mix"] {
                std::fs::write(game.join(name), b"").unwrap();
            }
            let old = install.join(legacy::OLD_FILE);
            std::fs::write(&old,format!("[paths]\nra2_dir='../game; 游戏'\n{settings}\n[gameplay]\ninput_delay_ticks=2\n")).unwrap();
            let cfg = GameConfig::for_installation(&install, &platform).unwrap();
            cfg.paths.commit_migration().unwrap();
            let expected = cfg
                .paths
                .settings_dir()
                .strip_prefix(&parent)
                .ok()
                .map(Path::to_owned);
            let dest = f.0.join("new");
            std::fs::rename(&parent, &dest).unwrap();
            let install = dest.join("app");
            std::fs::remove_file(install.join(legacy::OLD_FILE)).unwrap();
            std::fs::create_dir(install.join(legacy::ORIGINAL)).unwrap();
            for _ in 0..2 {
                let moved = GameConfig::for_installation(&install, &platform).unwrap();
                let target = expected
                    .as_ref()
                    .map_or_else(|| platform.clone(), |rel| dest.join(rel));
                assert_eq!(
                    resolved_directory(moved.paths.settings_dir()),
                    resolved_directory(&target)
                );
                assert_eq!(
                    moved.paths.ra2_dir.canonicalize().unwrap(),
                    dest.join("game; 游戏").canonicalize().unwrap()
                );
                assert_eq!(moved.gameplay.input_delay_ticks, 2);
                moved.paths.commit_migration().unwrap();
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_program_directory_can_still_redirect_to_a_writable_profile() {
        use std::os::unix::fs::PermissionsExt;
        let f = ConfigFixture::new();
        let app = f.0.join("app");
        let user = f.0.join("user");
        let platform = f.0.join("profile");
        std::fs::create_dir(&user).unwrap();
        std::fs::write(user.join(FILENAME), b"[MultiPlayer]\nHandle=Jos\xe9\n").unwrap();
        let old = app.join(legacy::OLD_FILE);
        std::fs::write(
            &old,
            "[paths]\nra2_dir='game'\nsettings_dir='../user'\nmod='Winter'\n",
        )
        .unwrap();
        let cfg = GameConfig::for_installation(&app, &platform).unwrap();
        assert!(!platform.exists());
        let initial = std::fs::metadata(&app).unwrap().permissions();
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o555)).unwrap();
        let result = cfg.paths.commit_migration();
        std::fs::set_permissions(&app, initial).unwrap();
        result.unwrap();
        assert!(!app.join(FILENAME).exists());
        assert!(
            std::fs::read(user.join(FILENAME))
                .unwrap()
                .starts_with(b"[MultiPlayer]\nHandle=Jos\xe9\n")
        );
        std::fs::write(old, b"broken").unwrap();
        std::fs::create_dir(app.join(legacy::ORIGINAL)).unwrap();
        let loaded = GameConfig::for_installation(&app, &platform).unwrap();
        assert_eq!(
            resolved_directory(loaded.paths.settings_dir()),
            resolved_directory(&user)
        );
        assert_eq!(loaded.paths.mod_name(), Some("Winter"));
        assert!(loaded.paths.migration.is_none());

        let dest = f.0.join("new");
        std::fs::create_dir(&dest).unwrap();
        std::fs::rename(&app, dest.join("app")).unwrap();
        std::fs::rename(&user, dest.join("user")).unwrap();
        std::fs::create_dir(&app).unwrap();
        let replacement = GameConfig::for_installation(&app, &platform).unwrap();
        assert_ne!(replacement.paths.mod_name(), Some("Winter"));
        let moved = GameConfig::for_installation(&dest.join("app"), &platform).unwrap();
        assert_eq!(moved.paths.settings_dir(), dest.join("user"));
        assert_eq!(moved.paths.mod_name(), Some("Winter"));
    }

    #[test]
    fn a_config_beside_retail_archives_imports_outside_the_asset_tree() {
        for settings in ["", "settings_dir='.'", "settings_dir='../user'"] {
            let f = ConfigFixture::new();
            let game = f.0.join("app");
            let platform = f.0.join("profile");
            let old = game.join(legacy::OLD_FILE);
            let text =
                format!("[paths]\nra2_dir='.'\n{settings}\n[gameplay]\ninput_delay_ticks=2\n");
            std::fs::write(&old, &text).unwrap();
            let cfg = GameConfig::for_installation(&game, &platform).unwrap();
            assert!(
                !resolved_directory(cfg.paths.settings_dir())
                    .starts_with(resolved_directory(&game))
            );
            cfg.paths.commit_migration().unwrap();
            assert_eq!(std::fs::read_to_string(&old).unwrap(), text);
            assert_eq!(std::fs::read_dir(&game).unwrap().count(), 1);
            std::fs::write(&old, b"broken").unwrap();
            let loaded = GameConfig::for_installation(&game, &platform).unwrap();
            assert_eq!(loaded.paths.ra2_dir, game);
            assert_eq!(loaded.gameplay.input_delay_ticks, 2);
            assert!(loaded.paths.migration.is_none());
        }
    }
    #[test]
    fn reselecting_the_same_game_keeps_a_portable_profile_relative() {
        let f = ConfigFixture::new();
        let app = f.0.join("app");
        let game = f.0.join("launch");
        let original = b"[Paths]\nGameDir=../launch\n[MultiPlayer]\nHandle=Jos\xe9\n";
        std::fs::write(app.join(FILENAME), original).unwrap();
        select_game_folder(&app, &game).unwrap();
        assert_eq!(std::fs::read(app.join(FILENAME)).unwrap(), original);
    }

    #[test]
    fn a_second_install_beside_retail_cannot_take_over_the_first_profile() {
        let f = ConfigFixture::new();
        let first = f.0.join("launch");
        let second = f.0.join("app");
        let platform = f.0.join("profile");
        std::fs::write(first.join(legacy::OLD_FILE), "[paths]\nra2_dir='one'\n").unwrap();
        let load = |root: &Path| GameConfig::for_installation(root, &platform).unwrap();
        load(&first).paths.commit_migration().unwrap();
        let original = std::fs::read(platform.join(FILENAME)).unwrap();
        let old = second.join(legacy::OLD_FILE);
        std::fs::write(
            &old,
            "[paths]\nra2_dir='.'\nsettings_dir='.'\n[gameplay]\ninput_delay_ticks=6\n",
        )
        .unwrap();
        let other = load(&second);
        assert_ne!(other.paths.settings_dir(), platform);
        assert_eq!(other.gameplay.input_delay_ticks, 6);
        other.paths.commit_migration().unwrap();
        std::fs::write(old, "broken").unwrap();
        assert_eq!(load(&second).gameplay.input_delay_ticks, 6);
        assert_eq!(std::fs::read_dir(second).unwrap().count(), 1);
        assert_eq!(std::fs::read(platform.join(FILENAME)).unwrap(), original);
    }

    #[test]
    fn fresh_installation_does_not_borrow_another_portable_games_preferences() {
        let f = ConfigFixture::new();
        let first = f.0.join("launch");
        let second = f.0.join("app");
        let platform = f.0.join("profile");
        std::fs::write(
            first.join(legacy::OLD_FILE),
            "[paths]\nra2_dir='one'\nmod='winter'\n",
        )
        .unwrap();
        let load = |root: &Path| GameConfig::for_installation(root, &platform).unwrap();
        load(&first).paths.commit_migration().unwrap();
        let other = load(&second);
        assert_ne!(other.paths.settings_dir(), platform);
        assert!(!other.paths.has_saved_game_dir());
        assert_eq!(other.paths.mod_name(), None);
        assert_eq!(load(&first).paths.mod_name(), Some("winter"));
    }

    #[test]
    fn explicit_profile_selection_cannot_reopen_a_migrated_portable_config() {
        let f = ConfigFixture::new();
        let app = f.0.join("app");
        let platform = f.0.join("profile");
        let old = app.join(legacy::OLD_FILE);
        std::fs::write(&old, "[paths]\nra2_dir='game'\n").unwrap();
        let config = GameConfig::for_installation(&app, &platform).unwrap();
        config.paths.commit_migration().unwrap();
        std::fs::write(old, "broken").unwrap();
        let picker = GameConfig::read_explicit(&app, &app, Some(&platform)).unwrap();
        assert_eq!(picker.paths.settings_dir(), platform);
        assert_eq!(picker.paths.ra2_dir, app.join("game"));
    }

    #[test]
    fn a_platform_locator_cannot_hide_a_second_portable_profile() {
        let f = ConfigFixture::new();
        let app = f.0.join("app");
        let platform = f.0.join("profile");
        std::fs::create_dir_all(platform.join("user")).unwrap();
        std::fs::write(platform.join(FILENAME), "[Paths]\nSettingsDir=user\n").unwrap();
        let first = platform.join("user/VERA.INI");
        let original = "[Paths]\nGameDir=first\n[VERA]\nInputDelayTicks=8\n";
        std::fs::write(&first, original).unwrap();
        let old = app.join(legacy::OLD_FILE);
        std::fs::write(
            &old,
            "[paths]\nra2_dir='second'\nsettings_dir='mine'\n[gameplay]\ninput_delay_ticks=2\n",
        )
        .unwrap();
        let second = GameConfig::for_installation(&app, &platform).unwrap();
        assert_eq!(second.paths.settings_dir(), app.join("mine"));
        second.paths.commit_migration().unwrap();
        std::fs::write(old, "broken").unwrap();
        assert_eq!(
            GameConfig::for_installation(&app, &platform)
                .unwrap()
                .gameplay
                .input_delay_ticks,
            2
        );
        assert_eq!(
            GameConfig::for_installation(&platform, &platform)
                .unwrap()
                .gameplay
                .input_delay_ticks,
            8
        );
        assert_eq!(std::fs::read_to_string(first).unwrap(), original);
    }

    #[cfg(unix)]
    #[test]
    fn read_only_local_settings_seed_a_writable_profile_once() {
        use std::os::unix::fs::PermissionsExt;
        let f = ConfigFixture::new();
        let app = f.0.join("app");
        let platform = f.0.join("profile");
        let old = app.join(legacy::OLD_FILE);
        let profile = app.join(FILENAME);
        let bytes = b"[Hotkey]\nStopObject=78\n[MultiPlayer]\nHandle=Jos\xe9\n";
        std::fs::write(&profile, bytes).unwrap();
        std::fs::write(&old, "[paths]\nra2_dir='game'\nsettings_dir='.'\n").unwrap();
        let original = std::fs::metadata(&app).unwrap().permissions();
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o555)).unwrap();
        let config = GameConfig::for_installation(&app, &platform).unwrap();
        let result = config.paths.commit_migration();
        std::fs::set_permissions(&app, original).unwrap();
        result.unwrap();
        assert_eq!(std::fs::read(profile).unwrap(), bytes);
        std::fs::write(old, "broken").unwrap();
        let current = GameConfig::for_installation(&app, &platform).unwrap();
        assert!(current.paths.settings_dir().starts_with(&platform));
        assert_eq!(current.paths.ra2_dir, app.join("game"));
        assert!(
            std::fs::read(profile_path(current.paths.settings_dir()))
                .unwrap()
                .starts_with(bytes)
        );
    }

    #[test]
    fn an_unplugged_drive_does_not_give_its_profile_to_an_identical_game_layout() {
        let f = ConfigFixture::new();
        let platform = f.0.join("profile");
        let a = f.0.join("first/app");
        let b = f.0.join("second/app");
        let player = f.0.join("second/player");
        std::fs::create_dir_all(&player).unwrap();
        std::fs::write(player.join(FILENAME), "[VERA]\nInputDelayTicks=2\n").unwrap();
        for app in [&a, &b] {
            std::fs::create_dir_all(app).unwrap();
            let game = app.join("../Game");
            std::fs::create_dir_all(&game).unwrap();
            for name in ["ra2.mix", "ra2md.mix"] {
                std::fs::write(game.join(name), b"").unwrap();
            }
        }
        let load = |app: &Path| GameConfig::for_installation(app, &platform).unwrap();
        std::fs::write(
            a.join(legacy::OLD_FILE),
            "[paths]\nra2_dir='../Game'\n[gameplay]\ninput_delay_ticks=8\n",
        )
        .unwrap();
        load(&a).paths.commit_migration().unwrap();
        let original = std::fs::read(platform.join(FILENAME)).unwrap();
        std::fs::rename(f.0.join("first"), f.0.join("offline")).unwrap();
        // A new drive takes the first drive's old path. A is still
        // recognizable at its new mount, even on an explicit first launch.
        std::fs::rename(f.0.join("second"), f.0.join("first")).unwrap();
        let b = f.0.join("first/app");
        let player = f.0.join("first/player");
        let moved = f.0.join("offline/app");
        let old = moved.join(legacy::OLD_FILE);
        std::fs::write(&old, "broken").unwrap();
        let explicit = GameConfig::read_explicit(&moved, &moved, Some(&platform)).unwrap();
        assert_eq!(explicit.paths.settings_dir(), platform);
        assert_eq!(explicit.gameplay.input_delay_ticks, 8);
        assert_eq!(explicit.paths.ra2_dir, f.0.join("offline/Game"));
        assert_ne!(load(&b).paths.settings_dir(), platform);
        std::fs::write(
            b.join(legacy::OLD_FILE),
            "[paths]\nra2_dir='../Game'\nsettings_dir='../player'\n",
        )
        .unwrap();
        let other = load(&b);
        assert_eq!(other.paths.settings_dir(), player);
        assert_eq!(other.gameplay.input_delay_ticks, 2);
        other.paths.commit_migration().unwrap();
        assert_eq!(std::fs::read(platform.join(FILENAME)).unwrap(), original);
        load(&moved).paths.commit_migration().unwrap();
        assert_eq!(load(&moved).gameplay.input_delay_ticks, 8);
        assert_eq!(load(&b).gameplay.input_delay_ticks, 2);
    }

    #[test]
    fn moving_out_of_retail_keeps_the_existing_profile_bytes() {
        let f = ConfigFixture::new();
        let game = f.0.join("app");
        let platform = f.0.join("profile");
        let original = b"[Hotkey]\nStopObject=78\n[MultiPlayer]\nHandle=Jos\xe9\n";
        std::fs::write(game.join(FILENAME), original).unwrap();
        std::fs::write(
            game.join(legacy::OLD_FILE),
            "[paths]\nra2_dir='.'\nsettings_dir='.'\n",
        )
        .unwrap();
        let config = GameConfig::for_installation(&game, &platform).unwrap();
        assert!(config.paths.settings_dir().starts_with(&platform));
        config.paths.commit_migration().unwrap();
        let migrated = std::fs::read(profile_path(config.paths.settings_dir())).unwrap();
        assert!(migrated.starts_with(original));
        assert_eq!(std::fs::read(game.join(FILENAME)).unwrap(), original);
        assert_eq!(std::fs::read_dir(game).unwrap().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn another_users_write_permission_does_not_enable_a_local_import() {
        use std::os::unix::fs::PermissionsExt;
        let f = ConfigFixture::new();
        let app = f.0.join("app");
        let platform = f.0.join("profile");
        std::fs::write(
            app.join(legacy::OLD_FILE),
            "[paths]\nra2_dir='game'\nsettings_dir='.'\n",
        )
        .unwrap();
        let original = std::fs::metadata(&app).unwrap().permissions();
        // Only the group can write. The directory owner cannot, except as root.
        std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o575)).unwrap();
        let can_write = std::fs::File::create(app.join("probe")).is_ok();
        let config = GameConfig::for_installation(&app, &platform).unwrap();
        let result = config.paths.commit_migration();
        std::fs::set_permissions(&app, original).unwrap();
        result.unwrap();
        if !can_write {
            assert!(config.paths.settings_dir().starts_with(&platform));
            assert!(!app.join(FILENAME).exists());
        }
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
    fn a_named_game_folder_replaces_a_program_folder_that_holds_the_settings() {
        // The Windows launcher installs the engine in %LOCALAPPDATA%\VERA20K,
        // which is the settings folder VERA20k, and names the game folder.
        const CHILD: &str = "VERA20K_TEST_NAMED_GAME";
        if let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) {
            let app = root.join("app");
            let game = root.join("game");
            let load = |game: Option<&Path>| {
                GameConfig::load_from_with_game(
                    &root.join("launch"),
                    &app.join("vera20k"),
                    game.map(Path::to_path_buf),
                )
            };
            let refused = |config: Result<GameConfig>| {
                config.is_err_and(|error| error.to_string().contains("outside the game folder"))
            };
            assert!(refused(load(None)));
            let config = load(Some(game.as_path())).unwrap();
            assert_eq!(config.paths.ra2_dir, game);
            assert_eq!(config.paths.settings_dir(), app);
            assert_eq!(config.gameplay.input_delay_ticks, 2);
            // A named game folder still may not hold the settings.
            assert!(refused(load(Some(app.as_path()))));
            assert!(refused(load(Some(root.as_path()))));
            println!("{CHILD}=done");
            return;
        }
        let fixture = ConfigFixture::new();
        let app = fixture.0.join("app");
        std::fs::write(app.join(FILENAME), "[VERA]\nInputDelayTicks=2\n").unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child.args([
            "--exact",
            "util::config::tests::a_named_game_folder_replaces_a_program_folder_that_holds_the_settings",
            "--nocapture",
        ]);
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("VERA20K_") {
                child.env_remove(key);
            }
        }
        // The platform settings folder lies in the program folder too, so
        // the settings cannot move out of the fallback game folder.
        for key in ["HOME", "XDG_DATA_HOME", "LOCALAPPDATA"] {
            child.env(key, &app);
        }
        let output = child
            .env(CHILD, &fixture.0)
            .env("VERA20K_SETTINGS_DIR", &app)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(&format!("{CHILD}=done")),
            "{output:?}"
        );
    }

    #[test]
    fn invalid_bootstrap_settings_are_reported_without_rewriting() {
        let f = ConfigFixture::new();
        let path = f.0.join("launch/VERA.INI");
        for bad in [
            "[Paths]\nGameDir=\"unterminated",
            "[Paths]\nInstallDir=\"unterminated",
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

    #[test]
    fn sdmc_paths_are_treated_as_rooted_when_joining() {
        assert!(is_rooted(Path::new("sdmc:/game")));
        assert!(is_rooted(Path::new("SDMC:/switch/vera20k")));
        assert!(!is_rooted(Path::new("sdmc:relative")));
        assert!(!is_rooted(Path::new("saves/slot.bin")));
        assert_eq!(
            join_folder(Path::new("sdmc:/switch/vera20k"), Path::new("sdmc:/game")),
            Path::new("sdmc:/game")
        );
    }

    #[test]
    fn replay_retention_defaults_and_explicit_values() {
        // No key: compatibility defaults.
        let cfg = StartupIni::new(b"")
            .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
            .unwrap();
        assert_eq!(
            cfg.replay,
            ReplayConfig {
                compress: true,
                keep_segments: 20,
                keep_plain_segments: 5,
                share: true,
            }
        );

        // Explicit off plus custom counts.
        let cfg = StartupIni::new(
            b"[VERA]\nCompressReplays=no\nReplayKeepSegments=50\nReplayKeepPlain=40\nShareReplays=no\n",
        )
        .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
        .unwrap();
        assert_eq!(
            cfg.replay,
            ReplayConfig {
                compress: false,
                keep_segments: 50,
                keep_plain_segments: 40,
                share: false,
            }
        );

        // Counts are clamped so a bad value cannot delete the just-written
        // segment or leave more "plain" than "total".
        let cfg = StartupIni::new(b"[VERA]\nReplayKeepSegments=0\nReplayKeepPlain=9\n")
            .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
            .unwrap();
        assert_eq!(cfg.replay.keep_segments, 1);
        assert_eq!(cfg.replay.keep_plain_segments, 1);
        // keep_plain has a floor of 1 so the just-written segment stays plain
        // for the replay-history archive step.
        let cfg = StartupIni::new(b"[VERA]\nReplayKeepPlain=0\n")
            .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
            .unwrap();
        assert_eq!(cfg.replay.keep_plain_segments, 1);

        // A bad boolean is rejected, not silently defaulted.
        assert!(
            StartupIni::new(b"[VERA]\nCompressReplays=maybe\n")
                .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
                .is_err()
        );
    }

    #[test]
    fn the_mod_list_counts_while_it_starts_with_the_mod_in_paths() {
        let order = |ini: &str| {
            StartupIni::new(ini.as_bytes())
                .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
                .unwrap()
                .paths
                .mod_order()
                .to_vec()
        };
        assert!(order("").is_empty());
        assert_eq!(order("[Paths]\nMod=Solo\n"), ["Solo"]);
        assert_eq!(
            order(
                "[Paths]\nMod=firstmod\n[MultiMod]\n2=\"Mod; With Semicolon\"\n0=FirstMod\n\
                 bad=Ignored\n1=  Spaced  \n0=DuplicateIgnored\n"
            ),
            ["FirstMod", "Spaced", "Mod; With Semicolon"]
        );
        // Another mod, or none, written since the list was saved.
        assert_eq!(order("[Paths]\nMod=Solo\n[MultiMod]\n0=A\n1=B\n"), ["Solo"]);
        assert!(order("[Paths]\nMod=\n[MultiMod]\n0=A\n1=B\n").is_empty());

        // Capped at 32 entries in numeric order.
        let mut many = String::from("[Paths]\nMod=Mod00\n[MultiMod]\n");
        for i in (0..40).rev() {
            many.push_str(&format!("{i}=Mod{i:02}\n"));
        }
        let capped = order(&many);
        assert_eq!((capped.len(), capped[31].as_str()), (32, "Mod31"));
    }

    /// The game asks for the order, so a browser page's mod must be in it.
    #[test]
    fn a_mod_the_page_names_is_the_one_played() {
        let mut paths = StartupIni::new(b"[Paths]\nMod=A\n[MultiMod]\n0=A\n1=B\n")
            .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
            .unwrap()
            .paths;
        paths.select(Some("Web".into()));
        assert_eq!((paths.mod_name(), paths.mod_order()), (Some("Web"), &["Web".to_owned()][..]));
        paths.select(None);
        assert_eq!((paths.mod_name(), paths.mod_order()), (None, &[][..]));
    }

    /// Settings from when mixing mods was an experimental option, which kept
    /// its list apart from `[Paths] Mod`. The next save of the settings may
    /// change `ExperimentalMaster`, and must not change what is played.
    #[test]
    fn a_mix_from_the_experimental_option_is_kept_while_it_was_on() {
        let played = |ini: &[u8]| {
            StartupIni::new(ini)
                .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
                .unwrap()
                .paths
                .mod_order()
                .to_vec()
        };
        let order = |switches: &str, list: &str| {
            let old = format!("[Paths]\nMod=Solo\n[VERA]\n{switches}\n{list}");
            let order = played(old.as_bytes());
            let settled = settle_mod_order(old.as_bytes());
            assert_eq!(settle_mod_order(&settled), settled);
            for master in ["yes", "no"] {
                let saved = crate::util::ini_writer::set_ini_values(
                    &settled,
                    "VERA",
                    &[("ExperimentalMaster", master)],
                );
                assert_eq!(played(&saved), order, "{old} then {master}");
            }
            order
        };
        let on = "ExperimentalMaster=yes\nMultiModMode=yes";
        assert_eq!(order(on, "[MultiMod]\n0=A\n1=\"B; C\"\n"), ["A", "B; C"]);
        assert_eq!(order(on, ""), ["Solo"]);
        assert!(order(on, "[MultiMod]\n0=\n").is_empty());
        for off in [
            "ExperimentalMaster=no\nMultiModMode=yes",
            "ExperimentalMaster=yes\nMultiModMode=no",
            "ExperimentalMaster=maybe\nMultiModMode=yes",
        ] {
            assert_eq!(order(off, "[MultiMod]\n0=A\n1=B\n"), ["Solo"], "{off}");
            // Also where the list began with the mod played alone.
            assert_eq!(order(off, "[MultiMod]\n0=Solo\n1=B\n"), ["Solo"], "{off}");
        }
        // Settings without a mix gain nothing but lose the old switch.
        assert_eq!(settle_mod_order(b"[VERA]\nMultiModMode=no\nTooltips=yes\n"), b"[VERA]\nTooltips=yes\n");
    }

    /// An older version writes its switch with every save, and its own list
    /// only when the player orders mods there.
    #[test]
    fn a_mix_outlasts_an_older_version_saving_its_settings() {
        use crate::util::ini_writer::{replace_ini_section, set_ini_values};
        let played = |ini: &[u8]| {
            StartupIni::new(ini)
                .config(Path::new("/tmp"), Path::new("/tmp/ra2"))
                .unwrap()
                .paths
                .mod_order()
                .to_vec()
        };
        let mix = write_mod_order(b"", &["A".into(), "B".into()]);
        assert_eq!(played(&mix), ["A", "B"]);
        let switch = |ini: &[u8], on| {
            let values = [("ExperimentalMaster", "yes"), ("MultiModMode", on)];
            set_ini_values(ini, "VERA", &values)
        };
        for (on, after_another) in [("no", &["C"][..]), ("yes", &["A", "B"])] {
            let older = switch(&mix, on);
            assert_eq!(played(&older), ["A", "B"]);
            assert_eq!(played(&settle_mod_order(&older)), ["A", "B"]);
            // Another mod played there since; its own mixing ignores that.
            let other = set_ini_values(&older, "Paths", &[("Mod", "C")]);
            assert_eq!(played(&other), after_another);
            assert_eq!(played(&settle_mod_order(&other)), after_another);
        }
        let own = replace_ini_section(&switch(&mix, "yes"), "MultiMod", &[("0", "D"), ("1", "E")]);
        assert_eq!(played(&own), ["D", "E"]);
        assert_eq!(played(&settle_mod_order(&own)), ["D", "E"]);
    }

    fn mix(name: &str, folders: &[&str]) -> ModMix {
        ModMix {
            name: name.into(),
            folders: folders.iter().map(|folder| (*folder).to_owned()).collect(),
        }
    }

    fn changed(ini: &[u8], change: MixChange) -> Vec<u8> {
        change_mod_mixes(ini, Some(&change)).unwrap()
    }

    #[test]
    fn the_players_mixes_are_read_back_as_they_were_saved() {
        let start = b"[Paths]\nMod=A\n[VERA]\nTooltips=yes\n";
        // More than nine: they stay in the order they were made.
        let mut made: Vec<ModMix> = (0..11).map(|n| mix("", &["A", &format!("B{n}")])).collect();
        made[1].name = "Snow; and \"ice\" = 雪".into();
        made[2].folders.push("Mod; With Semicolon".into());
        let mut saved = start.to_vec();
        for mix in &made {
            saved = changed(&saved, MixChange::Keep(mix.clone()));
        }
        let read = |ini: &[u8]| {
            let config = StartupIni::new(ini).config(Path::new("/tmp"), Path::new("/tmp/ra2"));
            config.unwrap().paths.mod_mixes().to_vec()
        };
        assert_eq!(read(&saved), made);
        assert_eq!(read_mod_mixes(&saved), made);
        assert_eq!(change_mod_mixes(&saved, None).unwrap(), saved);
        // The same mods in the same order are the same mix, by its new name.
        made[4].name = "Ice".into();
        saved = changed(&saved, MixChange::Keep(mix("Ice", &["a", "b4"])));
        assert_eq!(read_mod_mixes(&saved), made);
        // Dropping them leaves the file as it was before them.
        for gone in &made {
            saved = changed(&saved, MixChange::Drop(gone.folders.clone()));
        }
        assert_eq!(saved, start);
        assert!(change_mod_mixes(start, Some(&MixChange::Keep(mix("a\nb", &["A", "B"])))).is_err());
    }

    #[test]
    fn a_mix_that_only_the_load_order_names_is_kept_as_one() {
        let ini = |text: &str| read_mod_mixes(text.as_bytes());
        let asked = "[Paths]\nMod=X\n[MultiMod]\nFollowsMod=yes\n0=X\n1=Y\n";
        let both = format!("{asked}[ModMix1]\nName=Both\n0=x\n1=y\n");
        assert_eq!(ini(asked), [mix("", &["X", "Y"])]);
        assert_eq!(ini(&both), [mix("Both", &["x", "y"])]);
        // Another program has named another mod since.
        let aside = asked.replace("Mod=X\n", "Mod=Solo\n");
        assert_eq!(ini(&aside), [mix("", &["X", "Y"])]);
        // It is a mix of its own before what is played changes.
        for text in [asked, &aside] {
            let kept = change_mod_mixes(text.as_bytes(), None).unwrap();
            let kept = write_mod_order(&kept, &["Z".into()]);
            assert_eq!(read_mod_mixes(&kept), [mix("", &["X", "Y"])]);
        }
        // Saving the settings keeps it too, which a version from the
        // experimental days had put its switch back into.
        let old = format!("{aside}[VERA]\nMultiModMode=no\n");
        let settled = settle_mod_order(old.as_bytes());
        assert_eq!(read_mod_mixes(&settled), [mix("", &["X", "Y"])]);
        assert_eq!(read_mod_order(&settled), ["Solo"]);
        assert_eq!(settle_mod_order(&settled), settled);
        // A list from when mixing was an option that was off was never played.
        assert!(ini("[Paths]\nMod=Solo\n[MultiMod]\n0=A\n1=B\n").is_empty());
    }

    #[test]
    fn a_change_to_one_mix_leaves_what_else_is_written_alone() {
        // By hand: one mod is no mix, and other sections are none either.
        let by_hand = "[ModMix7]\n1=B\n0=A\n[modmix2]\nName=First\n0=C\n1=D\n[ModMix3]\n0=A\n\
                       [ModMix]\n0=A\n1=B\n[ModMix07]\n0=E\n1=F\n[ModMix9]\nName=Twice\n0=c\n1=d\n";
        let ini = by_hand.as_bytes();
        assert_eq!(read_mod_mixes(ini), [mix("First", &["C", "D"]), mix("", &["A", "B"])]);
        let text = |ini: Vec<u8>| String::from_utf8(ini).unwrap().replace("\r\n", "\n");
        let more = changed(ini, MixChange::Keep(mix("New", &["E", "F"])));
        assert_eq!(text(more), format!("{by_hand}[ModMix10]\nName=New\n0=E\n1=F\n"));
        let named = changed(ini, MixChange::Keep(mix("Second", &["C", "D"])));
        assert_eq!(text(named), by_hand.replace("Name=First", "Name=Second"));
        // Both sections that hold it go.
        let fewer = text(changed(ini, MixChange::Drop(vec!["C".into(), "D".into()])));
        assert!(!fewer.contains("First") && !fewer.contains("Twice"), "{fewer}");
        assert_eq!(read_mod_mixes(fewer.as_bytes()), [mix("", &["A", "B"])]);
        for kept in ["[ModMix3]\n0=A\n", "[ModMix]\n0=A\n1=B\n", "[ModMix07]\n0=E\n1=F\n"] {
            assert!(fewer.contains(kept), "{fewer}");
        }
    }

    #[test]
    fn editing_a_mix_rewrites_it_in_place() {
        let start = b"[Paths]\nMod=A\n[VERA]\nTooltips=yes\n";
        let mixes = [
            mix("First", &["A", "B"]),
            mix("Second", &["C", "D"]),
            mix("Third", &["E", "F"]),
        ];
        let mut saved = start.to_vec();
        for saved_mix in &mixes {
            saved = changed(&saved, MixChange::Keep(saved_mix.clone()));
        }
        let order = |folders: &[&str]| -> Vec<String> {
            folders.iter().map(|folder| (*folder).to_owned()).collect()
        };
        let edit = |ini: Vec<u8>, from: &[&str], to: ModMix| {
            changed(
                &ini,
                MixChange::Edit {
                    from: order(from),
                    to,
                },
            )
        };
        let edited = edit(saved.clone(), &["A", "B"], mix("First", &["B", "A"]));
        assert_eq!(
            read_mod_mixes(&edited),
            [
                mix("First", &["B", "A"]),
                mixes[1].clone(),
                mixes[2].clone()
            ]
        );
        let text = String::from_utf8(edited.clone())
            .unwrap()
            .replace("\r\n", "\n");
        assert!(text.contains("[ModMix1]\nName=First\n0=B\n1=A"), "{text}");
        // Shrinking the first mix must discard the old last key without
        // disturbing its number or the other named mixes.
        let longer = edit(saved.clone(), &["A", "B"], mix("First", &["A", "B", "G"]));
        let shorter = edit(longer, &["A", "B", "G"], mixes[0].clone());
        assert_eq!(read_mod_mixes(&shorter), mixes);
        assert!(!String::from_utf8_lossy(&shorter).contains("2=G"));

        // Its own name may change without moving or adding a mix.
        let renamed = edit(edited.clone(), &["B", "A"], mix("Renamed", &["B", "A"]));
        assert_eq!(
            read_mod_mixes(&renamed),
            [
                mix("Renamed", &["B", "A"]),
                mixes[1].clone(),
                mixes[2].clone()
            ]
        );
        // Edited to the mods of another mix, the edited section goes and that
        // mix goes on with the new name.
        let merged = edit(edited, &["B", "A"], mix("Together", &["C", "D"]));
        assert_eq!(
            read_mod_mixes(&merged),
            [mix("Together", &["C", "D"]), mixes[2].clone()]
        );
        assert!(!String::from_utf8_lossy(&merged).contains("First"));
        // A mix that is gone falls back to keeping by the new mods: by name
        // for mods that are a mix already, else as a new one.
        let renamed_other = edit(saved.clone(), &["Gone", "One"], mix("New", &["C", "D"]));
        assert_eq!(
            read_mod_mixes(&renamed_other),
            [mixes[0].clone(), mix("New", &["C", "D"]), mixes[2].clone()]
        );
        let fresh = edit(saved, &["Gone", "One"], mix("New", &["X", "Y"]));
        assert_eq!(
            read_mod_mixes(&fresh),
            [
                mixes[0].clone(),
                mixes[1].clone(),
                mixes[2].clone(),
                mix("New", &["X", "Y"])
            ]
        );
        assert!(
            change_mod_mixes(
                start,
                Some(&MixChange::Edit {
                    from: order(&["A", "B"]),
                    to: mix("a\nb", &["A", "B"]),
                })
            )
            .is_err()
        );
    }

    #[test]
    fn a_mix_goes_on_without_a_deleted_mod_and_ends_with_one_left() {
        let mixes = [
            mix("Three", &["Alpha", "Beta", "Gamma"]),
            mix("Two", &["Alpha", "Gamma"]),
            mix("Pair", &["Beta", "Solo"]),
            mix("Four", &["Alpha", "Beta", "Gamma", "Delta"]),
        ];
        let saved = mixes.iter().fold(Vec::new(), |ini, mix| changed(&ini, MixChange::Keep(mix.clone())));
        let replaced = |ini: &[u8], folder: &str, to: Option<&str>| {
            changed(ini, MixChange::Replace { folder: folder.into(), to: to.map(str::to_owned) })
        };
        // A new name changes no more than that.
        let renamed = replaced(&saved, "solo", Some("One"));
        let mut expected = mixes.clone();
        expected[2] = mix("Pair", &["Beta", "One"]);
        assert_eq!(read_mod_mixes(&renamed), expected);
        // Three is what Two is then, and Two was not touched.
        let without = replaced(&renamed, "Beta", None);
        let left = [mixes[1].clone(), mix("Four", &["Alpha", "Gamma", "Delta"])];
        assert_eq!(read_mod_mixes(&without), left);
        assert_eq!(replaced(&without, "Other", None), without);
        let without = replaced(&without, "Gamma", None);
        assert_eq!(read_mod_mixes(&without), [mix("Four", &["Alpha", "Delta"])]);
    }
}
