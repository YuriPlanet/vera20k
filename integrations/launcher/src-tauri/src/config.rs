use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

fn default_backdrop_mode() -> String {
    "full".to_string()
}

fn default_true() -> bool {
    true
}

fn default_ui_scale() -> u16 {
    100
}

fn default_input_delay_ticks() -> u32 {
    15
}

fn default_two_i32() -> i32 {
    2
}

fn default_one_i32() -> i32 {
    1
}

fn default_credits() -> u32 {
    10000
}

fn default_units() -> u32 {
    10
}

fn default_tech() -> u32 {
    10
}

fn default_avatar_id() -> String {
    "vanguard".to_string()
}

pub fn normalize_avatar_id(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty()
        || trimmed.len() > 32
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return default_avatar_id();
    }
    trimmed
}

fn default_audio_cues_volume() -> u8 {
    70
}

pub fn clamp_audio_cues_volume(raw: u8) -> u8 {
    raw.min(100)
}

fn default_menu_music_volume() -> u8 {
    35
}

pub fn clamp_menu_music_volume(raw: u8) -> u8 {
    raw.min(100)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AudioCueEvents {
    #[serde(default = "default_true")]
    pub match_found: bool,
    #[serde(default = "default_true")]
    pub match_starting: bool,
    #[serde(default = "default_true")]
    pub player_joined: bool,
    #[serde(default = "default_true")]
    pub all_ready: bool,
    #[serde(default = "default_true")]
    pub whisper: bool,
    #[serde(default = "default_true")]
    pub room_alert: bool,
}

impl Default for AudioCueEvents {
    fn default() -> Self {
        Self {
            match_found: true,
            match_starting: true,
            player_joined: true,
            all_ready: true,
            whisper: true,
            room_alert: true,
        }
    }
}

pub fn normalize_backdrop_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "low-power" | "low_power" | "lowpower" => "low-power".to_string(),
        "static" | "off" => "static".to_string(),
        _ => "full".to_string(),
    }
}

pub fn clamp_ui_scale(raw: u16) -> u16 {
    const ALLOWED: [u16; 4] = [90, 100, 110, 120];
    *ALLOWED
        .iter()
        .min_by_key(|&&cand| cand.abs_diff(raw))
        .unwrap_or(&100)
}

pub fn clamp_input_delay_ticks(raw: u32) -> u32 {
    raw.min(30)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EngineSettings {
    #[serde(default = "default_true")]
    pub extra_animations: bool,
    #[serde(default)]
    pub translucent_fog: bool,
    #[serde(default)]
    pub high_terrain_building_lift: bool,
    #[serde(default)]
    pub pause_on_focus_loss: bool,
    #[serde(default = "default_input_delay_ticks")]
    pub input_delay_ticks: u32,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self {
            extra_animations: true,
            translucent_fog: false,
            high_terrain_building_lift: false,
            pause_on_focus_loss: false,
            input_delay_ticks: default_input_delay_ticks(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WindowBounds {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SkirmishPreset {
    pub id: String,
    pub name: String,
    pub game_mode: i32,
    pub game_speed: u32,
    pub credits: u32,
    pub unit_count: u32,
    pub tech_level: u32,
    pub short_game: bool,
    pub superweapons: bool,
    pub mcv_repacks: bool,
    pub bases: bool,
    pub crates: bool,
    pub bridge_destroy: bool,
    pub build_off_ally: bool,
    pub fog_of_war: bool,
    pub multi_engineer: bool,
    pub harvester_truce: bool,
    pub allies_allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedMapSeed {
    pub code: String,
    pub label: String,
    pub players: u32,
    pub seed: u32,
    #[serde(default)]
    pub map_path: Option<String>,
    #[serde(default)]
    pub created_epoch_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSkirmishSeat {
    pub id: String,
    pub name: String,
    pub is_ai: bool,
    pub side_index: i32,
    pub color_index: u32,
    pub team: i32,
    pub start: u32,
    pub ai_difficulty: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSkirmishSetup {
    #[serde(default)]
    pub map_path: String,
    #[serde(default = "default_two_i32")]
    pub teams_count: i32,
    #[serde(default = "default_one_i32")]
    pub game_mode: i32,
    // Saving another setting before discovery finishes must not turn a missing
    // choice into the explicit Unlimited speed (zero). Older launchers accept
    // an omitted field and still read numeric codes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_speed: Option<u32>,
    #[serde(default = "default_credits")]
    pub credits: u32,
    #[serde(default = "default_units")]
    pub unit_count: u32,
    #[serde(default = "default_tech")]
    pub tech_level: u32,
    #[serde(default = "default_true")]
    pub short_game: bool,
    #[serde(default)]
    pub superweapons: bool,
    #[serde(default = "default_true")]
    pub mcv_repacks: bool,
    #[serde(default = "default_true")]
    pub bases: bool,
    #[serde(default)]
    pub crates: bool,
    #[serde(default = "default_true")]
    pub bridge_destroy: bool,
    #[serde(default)]
    pub build_off_ally: bool,
    #[serde(default)]
    pub fog_of_war: bool,
    #[serde(default)]
    pub multi_engineer: bool,
    #[serde(default)]
    pub harvester_truce: bool,
    #[serde(default = "default_true")]
    pub allies_allowed: bool,
    #[serde(default)]
    pub seats: Vec<SavedSkirmishSeat>,
}

/// Remember choices for the next game independently of the engine profile.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlayPreferences {
    pub campaign_speed: Option<u32>,
    pub campaign_difficulty: Option<u32>,
    pub campaign_cheats: Option<bool>,
    pub campaign_scenario: Option<String>,
    pub skirmish_cheats: Option<bool>,
    pub quick_match_country: Option<String>,
    pub quick_match_color: Option<u32>,
    // The launcher validates individual rules against the room editor.
    // Never persist a lobby snapshot, players, map, or session details here.
    pub host_rules: Option<serde_json::Value>,
    pub last_page: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherConfig {
    pub vera_bin: Option<String>,
    pub ra2_dir: Option<String>,
    pub player_name: String,
    #[serde(default = "default_avatar_id")]
    pub avatar_id: String,
    #[serde(default)]
    pub ui_lang: Option<String>,
    pub translate_lang: String,
    pub active_mod: Option<String>,
    /// An explicit Original YR choice must survive a restart, even if the
    /// game has a different mod saved in its own profile.
    #[serde(default)]
    pub original_game: bool,
    #[serde(default)]
    pub custom_maps_dir: Option<String>,
    #[serde(default)]
    pub hide_on_launch: bool,
    #[serde(default = "default_lobby_url")]
    pub lobby_url: String,
    #[serde(default = "default_backdrop_mode")]
    pub backdrop_mode: String,
    #[serde(default = "default_true")]
    pub pause_backdrop_in_game: bool,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: u16,
    #[serde(default)]
    pub engine_settings: EngineSettings,
    #[serde(default)]
    pub window_bounds: Option<WindowBounds>,
    #[serde(default)]
    pub skirmish_presets: Vec<SkirmishPreset>,
    #[serde(default)]
    pub skirmish_setup: Option<SavedSkirmishSetup>,
    #[serde(default)]
    pub play_preferences: PlayPreferences,
    #[serde(default)]
    pub favorite_maps: Vec<String>,
    #[serde(default)]
    pub recent_maps: Vec<String>,
    #[serde(default)]
    pub favorite_replays: Vec<String>,
    #[serde(default)]
    pub saved_map_seeds: Vec<SavedMapSeed>,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    #[serde(default)]
    pub share_launcher_counts: bool,
    #[serde(default)]
    pub skipped_engine_version: Option<String>,
    #[serde(default)]
    pub skipped_launcher_version: Option<String>,
    #[serde(default = "default_true")]
    pub discord_rpc_enabled: bool,
    #[serde(default)]
    pub discord_app_id: Option<String>,
    #[serde(default = "default_true")]
    pub audio_cues_enabled: bool,
    #[serde(default = "default_audio_cues_volume")]
    pub audio_cues_volume: u8,
    #[serde(default)]
    pub audio_cues_only_when_unfocused: bool,
    #[serde(default = "default_true")]
    pub desktop_alerts_enabled: bool,
    #[serde(default = "default_true")]
    pub ui_click_sounds_enabled: bool,
    #[serde(default)]
    pub audio_cue_events: AudioCueEvents,
    #[serde(default = "default_true")]
    pub menu_music_enabled: bool,
    #[serde(default = "default_menu_music_volume")]
    pub menu_music_volume: u8,
    #[serde(default)]
    pub menu_music_extra_tracks: bool,
}

pub fn normalize_ui_lang_opt(raw: &str) -> Option<String> {
    let base = raw.trim().split(['.', '@']).next().unwrap_or("");
    let s = base.to_ascii_lowercase().replace('_', "-");
    if s.is_empty() {
        return None;
    }
    if s == "en" || s.starts_with("en-") {
        Some("en".to_string())
    } else if s == "zh-tw"
        || s == "zh-hk"
        || s == "zh-mo"
        || s == "zh-hant"
        || s.starts_with("zh-hant-")
        || s.starts_with("zh-tw-")
        || s.starts_with("zh-hk-")
        || s.starts_with("zh-mo-")
    {
        Some("zh-TW".to_string())
    } else if s == "zh" || s == "zh-cn" || s.starts_with("zh-") {
        Some("zh-CN".to_string())
    } else if s == "de" || s.starts_with("de-") {
        Some("de".to_string())
    } else if s == "es" || s.starts_with("es-") {
        Some("es".to_string())
    } else if s == "pt" || s == "pt-br" || s.starts_with("pt-") {
        Some("pt-BR".to_string())
    } else if s == "ru" || s.starts_with("ru-") {
        Some("ru".to_string())
    } else if s == "ko" || s.starts_with("ko-") {
        Some("ko".to_string())
    } else if s == "ar" || s.starts_with("ar-") {
        Some("ar".to_string())
    } else if s == "th" || s.starts_with("th-") {
        Some("th".to_string())
    } else if s == "vi" || s.starts_with("vi-") {
        Some("vi".to_string())
    } else if s == "tr" || s.starts_with("tr-") {
        Some("tr".to_string())
    } else if s == "sv" || s.starts_with("sv-") {
        Some("sv".to_string())
    } else {
        None
    }
}

pub fn default_lobby_url() -> String {
    "https://lobby.vera20k.org".to_string()
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            vera_bin: None,
            ra2_dir: None,
            player_name: "Commander".to_string(),
            avatar_id: default_avatar_id(),
            ui_lang: None,
            translate_lang: "EN".to_string(),
            active_mod: None,
            original_game: false,
            custom_maps_dir: None,
            hide_on_launch: false,
            lobby_url: default_lobby_url(),
            backdrop_mode: default_backdrop_mode(),
            pause_backdrop_in_game: true,
            ui_scale: default_ui_scale(),
            engine_settings: EngineSettings::default(),
            window_bounds: None,
            skirmish_presets: Vec::new(),
            skirmish_setup: None,
            play_preferences: PlayPreferences::default(),
            favorite_maps: Vec::new(),
            recent_maps: Vec::new(),
            favorite_replays: Vec::new(),
            saved_map_seeds: Vec::new(),
            auto_check_updates: true,
            share_launcher_counts: false,
            skipped_engine_version: None,
            skipped_launcher_version: None,
            discord_rpc_enabled: true,
            discord_app_id: None,
            audio_cues_enabled: true,
            audio_cues_volume: default_audio_cues_volume(),
            audio_cues_only_when_unfocused: false,
            desktop_alerts_enabled: true,
            ui_click_sounds_enabled: true,
            audio_cue_events: AudioCueEvents::default(),
            menu_music_enabled: true,
            menu_music_volume: default_menu_music_volume(),
            menu_music_extra_tracks: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RetailArchiveStatus {
    pub filename: String,
    pub required: bool,
    pub present: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedInstall {
    pub vera_bin: Option<String>,
    pub ra2_dir: Option<String>,
    pub ra2_valid: bool,
    pub platform: String,
    pub is_app_bundle: bool,
    pub vera_data_dir: String,
    pub retail_archives: Vec<RetailArchiveStatus>,
}

const RETAIL_ARCHIVES: [(&str, bool); 6] = [
    ("ra2.mix", true),
    ("ra2md.mix", true),
    ("language.mix", true),
    ("langmd.mix", true),
    ("theme.mix", false),
    ("thememd.mix", false),
];

/// Inspects a candidate Yuri's Revenge folder for required and optional retail `.mix` archives.
pub fn inspect_retail_archives(dir: Option<&Path>) -> Vec<RetailArchiveStatus> {
    let entries_lower: Vec<String> = dir
        .filter(|d| d.is_dir())
        .and_then(|d| fs::read_dir(d).ok())
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.file_name().to_str().map(|s| s.to_ascii_lowercase()))
                .collect()
        })
        .unwrap_or_default();

    RETAIL_ARCHIVES
        .iter()
        .map(|(filename, required)| {
            let needle = filename.to_ascii_lowercase();
            let present = entries_lower.iter().any(|name| name == &needle);
            RetailArchiveStatus {
                filename: (*filename).to_string(),
                required: *required,
                present,
            }
        })
        .collect()
}

pub fn app_config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("vera20k-desktop-launcher")
}

pub fn app_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(app_config_dir)
        .join("vera20k-desktop-launcher")
}

/// Checks whether a path resides inside a macOS `.app/Contents/MacOS/` executable directory.
pub fn is_app_bundle_path(exe: &Path) -> bool {
    let names: Vec<&OsStr> = exe
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s),
            _ => None,
        })
        .collect();
    if names.len() < 4 {
        return false;
    }
    let tail = &names[names.len() - 4..];
    let bundle_ok = Path::new(tail[0]).extension().is_some_and(|e| e == "app");
    bundle_ok && tail[1] == "Contents" && tail[2] == "MacOS"
}

/// True only on macOS when `exe` lives inside an `.app` bundle's `Contents/MacOS/` folder.
pub fn is_macos_app_bundle_exe(exe: &Path) -> bool {
    cfg!(target_os = "macos") && is_app_bundle_path(exe)
}

/// Returns the VERA20k engine's own data directory (where `Maps/`, `Mods/`, `replays/`,
/// and `VERA.INI` live).
pub fn vera_data_dir(vera_bin: Option<&str>) -> PathBuf {
    if cfg!(target_os = "macos") {
        if let Some(home) = dirs::home_dir() {
            return home.join("Library/Application Support/VERA20k");
        }
        return dirs::data_local_dir()
            .unwrap_or_else(app_data_dir)
            .join("VERA20k");
    }
    if cfg!(windows) {
        if let Some(bin) = vera_bin.filter(|s| !s.trim().is_empty()) {
            if let Some(parent) = Path::new(bin).parent() {
                if parent.is_dir() {
                    return parent.to_path_buf();
                }
            }
        }
        return dirs::data_local_dir()
            .unwrap_or_else(app_data_dir)
            .join("VERA20k");
    }
    dirs::data_local_dir()
        .unwrap_or_else(app_data_dir)
        .join("VERA20k")
}

fn config_file_path() -> PathBuf {
    app_config_dir().join("config.json")
}

// Native window and updater changes must read the latest saved settings
// inside the same critical section as their write. Otherwise a stale copy
// can undo a reporting opt-out made in the settings window.
static CONFIG_IO: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn load_config() -> LauncherConfig {
    let _guard = CONFIG_IO.lock().unwrap_or_else(|e| e.into_inner());
    read_settings(&config_file_path())
}

fn read_settings(path: &Path) -> LauncherConfig {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(mut cfg) = serde_json::from_str::<LauncherConfig>(&raw) {
            // Auto-heal missing or invalid paths on startup if a local install exists.
            let needs_bin = cfg
                .vera_bin
                .as_deref()
                .map(|p| p.trim().is_empty() || !Path::new(p).is_file())
                .unwrap_or(true);
            let needs_ra2 = cfg
                .ra2_dir
                .as_deref()
                .map(|p| !is_valid_ra2_dir(Path::new(p)))
                .unwrap_or(true);
            if needs_bin || needs_ra2 {
                let detected = detect_install(cfg.vera_bin.as_deref(), cfg.ra2_dir.as_deref());
                if needs_bin && detected.vera_bin.is_some() {
                    cfg.vera_bin = detected.vera_bin;
                }
                if needs_ra2 && detected.ra2_valid {
                    cfg.ra2_dir = detected.ra2_dir;
                }
            }
            cfg.avatar_id = normalize_avatar_id(&cfg.avatar_id);
            cfg.ui_lang = cfg.ui_lang.as_deref().and_then(normalize_ui_lang_opt);
            if let Some(setup) = cfg.skirmish_setup.as_mut() {
                setup.seats.truncate(120);
            }
            cfg.backdrop_mode = normalize_backdrop_mode(&cfg.backdrop_mode);
            cfg.ui_scale = clamp_ui_scale(cfg.ui_scale);
            cfg.engine_settings.input_delay_ticks =
                clamp_input_delay_ticks(cfg.engine_settings.input_delay_ticks);
            cfg.audio_cues_volume = clamp_audio_cues_volume(cfg.audio_cues_volume);
            cfg.menu_music_volume = clamp_menu_music_volume(cfg.menu_music_volume);
            return cfg;
        }
    }
    let mut cfg = LauncherConfig::default();
    let detected = detect_install(None, None);
    cfg.vera_bin = detected.vera_bin;
    cfg.ra2_dir = detected.ra2_dir;
    cfg
}

pub fn save_config(cfg: &LauncherConfig) -> Result<(), String> {
    let _guard = CONFIG_IO.lock().map_err(|_| "Settings unavailable")?;
    write_settings(&config_file_path(), cfg)
}

pub fn update_config(edit: impl FnOnce(&mut LauncherConfig)) -> Result<(), String> {
    update_settings(&config_file_path(), edit)
}

fn update_settings(path: &Path, edit: impl FnOnce(&mut LauncherConfig)) -> Result<(), String> {
    let _guard = CONFIG_IO.lock().map_err(|_| "Settings unavailable")?;
    let mut cfg = read_settings(path);
    edit(&mut cfg);
    write_settings(path, &cfg)
}

fn write_settings(path: &Path, cfg: &LauncherConfig) -> Result<(), String> {
    let dir = path.parent().ok_or("Missing config directory")?;
    fs::create_dir_all(dir).map_err(|e| format!("Failed to create config dir: {e}"))?;
    let mut normalized = cfg.clone();
    // Preserve persisted window_bounds when frontend saveConfig() omits them.
    if normalized.window_bounds.is_none() {
        if let Ok(raw) = fs::read_to_string(path) {
            if let Ok(existing) = serde_json::from_str::<LauncherConfig>(&raw) {
                normalized.window_bounds = existing.window_bounds;
            }
        }
    }
    normalized.avatar_id = normalize_avatar_id(&normalized.avatar_id);
    normalized.ui_lang = normalized.ui_lang.as_deref().and_then(normalize_ui_lang_opt);
    if let Some(setup) = normalized.skirmish_setup.as_mut() {
        setup.seats.truncate(120);
    }
    normalized.backdrop_mode = normalize_backdrop_mode(&normalized.backdrop_mode);
    normalized.ui_scale = clamp_ui_scale(normalized.ui_scale);
    normalized.engine_settings.input_delay_ticks =
        clamp_input_delay_ticks(normalized.engine_settings.input_delay_ticks);
    normalized.audio_cues_volume = clamp_audio_cues_volume(normalized.audio_cues_volume);
    normalized.menu_music_volume = clamp_menu_music_volume(normalized.menu_music_volume);
    let json = serde_json::to_string_pretty(&normalized)
        .map_err(|e| format!("Failed to serialize config: {e}"))?;
    fs::write(path, json).map_err(|e| format!("Failed to write config: {e}"))
}

/// Validates a Yuri's Revenge retail folder by checking for `ra2md.mix` (case-insensitive).
pub fn is_valid_ra2_dir(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.eq_ignore_ascii_case("ra2md.mix"))
    })
}

/// The engine owns both profile selection and the read-only migration
/// preview. Send the original source to a child that still needs to import,
/// but use the destination for user content, even before the first save.
fn installation(directory: &Path, platform: &Path) -> (PathBuf, Option<PathBuf>) {
    match vera20k_util::util::config::GameConfig::for_installation(directory, platform) {
        Ok(config) => (
            config.paths.settings_dir().to_owned(),
            config.paths.has_saved_game_dir().then_some(config.paths.ra2_dir),
        ),
        Err(_) => (directory.to_owned(), None),
    }
}

fn platform_profile() -> PathBuf {
    vera20k_util::util::config::default_settings_dir().unwrap_or_else(|_| vera_data_dir(None))
}

fn program_folder(vera_bin: Option<&str>) -> Option<&Path> {
    vera_bin
        .map(Path::new)
        .filter(|p| p.is_absolute() && !is_macos_app_bundle_exe(p))
        .and_then(Path::parent)
}

pub fn vera_config_root(vera_bin: Option<&str>) -> PathBuf {
    let platform = platform_profile();
    program_folder(vera_bin)
        .map(|bin| portable_config_root(bin, &platform).to_owned())
        .unwrap_or(platform)
}

fn portable_config_root<'a>(bin: &'a Path, platform: &'a Path) -> &'a Path {
    use vera20k_util::util::config::{profile_path, GameConfig};
    if bin == platform || profile_path(bin).exists() {
        return bin;
    }
    match GameConfig::for_installation(bin, platform) {
        Ok(cfg) if cfg.paths.settings_dir() == platform && cfg.paths.migration_source().is_none() => platform,
        _ => bin,
    }
}

fn installed_profile(vera_bin: Option<&str>) -> (PathBuf, Option<PathBuf>) {
    let platform = platform_profile();
    installation(program_folder(vera_bin).unwrap_or(&platform), &platform)
}

/// A custom profile moves Mods, Maps and previews. Staged launch files,
/// logs and replays still belong to the normal working directory.
pub fn vera_profile_dir(vera_bin: Option<&str>) -> PathBuf {
    installed_profile(vera_bin).0
}

// Slash cannot be a mod folder. A saved stack must be resolved as a unit
// by the engine, never as only its first layer.
pub const PROFILE_MODS: &str = "/profile";

pub fn game_mods(vera_bin: Option<&str>) -> Vec<String> {
    let platform = platform_profile();
    let root = program_folder(vera_bin).unwrap_or(&platform);
    vera20k_util::util::config::GameConfig::for_installation(root, &platform)
        .map(|cfg| cfg.paths.mod_order().to_vec())
        .unwrap_or_default()
}

impl LauncherConfig {
    pub fn restore_mod_choice(&mut self) {
        if self.original_game {
            self.active_mod = None;
        } else if self.active_mod.is_none() || self.active_mod.as_deref() == Some(PROFILE_MODS) {
            self.active_mod = match game_mods(self.vera_bin.as_deref()).as_slice() {
                [] => None,
                [folder] => Some(folder.clone()),
                _ => Some(PROFILE_MODS.into()),
            };
        }
    }
}

fn find_in_path(exe_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

const RETAIL_HINTS: [&str; 11] = [
    "red alert",
    "redalert",
    "ra2",
    "yuri",
    "westwood",
    "command",
    "conquer",
    "vera20k",
    "ea games",
    "红警",
    "红色警戒",
];

fn shallow_search_ra2_dir(roots: &[PathBuf]) -> Option<PathBuf> {
    const MAX_DEPTH: usize = 3;
    const MAX_DIRS: usize = 1500;

    let mut queue: VecDeque<(PathBuf, usize)> = roots
        .iter()
        .filter(|r| r.is_dir())
        .map(|r| (r.clone(), 0))
        .collect();
    let mut visited = 0usize;

    while let Some((dir, depth)) = queue.pop_front() {
        visited += 1;
        if visited > MAX_DIRS {
            return None;
        }
        if is_valid_ra2_dir(&dir) {
            return Some(dir);
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name.starts_with('.') {
                continue;
            }
            if RETAIL_HINTS.iter().any(|h| name.contains(h)) || name == "game" || name == "games" {
                queue.push_back((path, depth + 1));
            }
        }
    }
    None
}

#[cfg(windows)]
fn windows_registry_ra2_dirs() -> Vec<PathBuf> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let keys = [
        (r"HKLM\SOFTWARE\WOW6432Node\Westwood\Yuri's Revenge", "InstallPath"),
        (r"HKLM\SOFTWARE\WOW6432Node\Westwood\Red Alert 2", "InstallPath"),
        (r"HKLM\SOFTWARE\WOW6432Node\EA Games\Command and Conquer Red Alert II", "Install Dir"),
    ];
    let mut out = Vec::new();
    for (key, val) in keys {
        if let Ok(output) = Command::new("reg")
            .args(["query", key, "/v", val])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                for line in text.lines() {
                    if let Some(idx) = line.find("REG_SZ") {
                        let raw = line[idx + 6..].trim();
                        if !raw.is_empty() {
                            let p = PathBuf::from(raw);
                            if p.is_file() {
                                if let Some(parent) = p.parent() {
                                    out.push(parent.to_path_buf());
                                }
                            } else {
                                out.push(p);
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn detect_install(
    current_bin: Option<&str>,
    current_ra2_dir: Option<&str>,
) -> DetectedInstall {
    let platform = std::env::consts::OS.to_string();

    // 1. Resolve VERA20k executable
    let mut vera_bin: Option<String> = current_bin
        .filter(|p| !p.trim().is_empty() && Path::new(p).is_file())
        .map(String::from);

    if vera_bin.is_none() {
        let mut candidates: Vec<PathBuf> = Vec::new();

        if cfg!(windows) {
            if let Ok(cur) = std::env::current_exe() {
                if let Some(parent) = cur.parent() {
                    candidates.push(parent.join("vera20k.exe"));
                }
            }
            if let Some(p) = find_in_path("vera20k.exe") {
                candidates.push(p);
            }
            if let Some(local_app) = dirs::data_local_dir() {
                candidates.push(local_app.join("VERA20k").join("vera20k.exe"));
                candidates.push(local_app.join("Programs").join("VERA20k").join("vera20k.exe"));
            }
            candidates.push(PathBuf::from(r"C:\Program Files\VERA20k\vera20k.exe"));
            candidates.push(PathBuf::from(r"C:\VERA20k\vera20k.exe"));
        } else if cfg!(target_os = "macos") {
            candidates.push(PathBuf::from("/Applications/VERA20K.app/Contents/MacOS/VERA20K"));
            candidates.push(PathBuf::from("/Applications/VERA20k.app/Contents/MacOS/VERA20K"));
            candidates.push(PathBuf::from("/Applications/VERA20k.app/Contents/MacOS/vera20k"));
            if let Some(home) = dirs::home_dir() {
                candidates.push(home.join("Applications/VERA20K.app/Contents/MacOS/VERA20K"));
                candidates.push(home.join("Applications/VERA20k.app/Contents/MacOS/VERA20K"));
                candidates.push(home.join("Applications/VERA20k.app/Contents/MacOS/vera20k"));
            }
            if let Some(p) = find_in_path("vera20k") {
                candidates.push(p);
            }
            if let Some(p) = find_in_path("VERA20K") {
                candidates.push(p);
            }
        } else {
            if let Ok(cur) = std::env::current_exe() {
                if let Some(parent) = cur.parent() {
                    candidates.push(parent.join("vera20k"));
                    candidates.push(parent.join("VERA20K.AppImage"));
                }
            }
            if let Some(home) = dirs::home_dir() {
                candidates.push(home.join("Applications/VERA20K.AppImage"));
                candidates.push(home.join("Applications/VERA20k.AppImage"));
                candidates.push(home.join(".local/bin/VERA20K.AppImage"));
                candidates.push(home.join(".local/bin/vera20k"));
                for folder in [home.join("Applications"), home.join("Downloads")] {
                    if let Ok(entries) = fs::read_dir(&folder) {
                        let mut appimages: Vec<PathBuf> = entries
                            .flatten()
                            .map(|e| e.path())
                            .filter(|p| {
                                p.is_file()
                                    && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                                        let lower = n.to_ascii_lowercase();
                                        lower.starts_with("vera20k") && lower.ends_with(".appimage")
                                    })
                            })
                            .collect();
                        appimages.sort();
                        appimages.reverse();
                        candidates.extend(appimages);
                    }
                }
            }
            if let Some(p) = find_in_path("vera20k") {
                candidates.push(p);
            }
            candidates.push(PathBuf::from("/usr/local/bin/vera20k"));
        }

        for c in candidates {
            if c.is_file() {
                vera_bin = Some(c.to_string_lossy().to_string());
                break;
            }
        }
    }

    let data_dir = vera_data_dir(vera_bin.as_deref());

    // 2. Resolve retail Yuri's Revenge directory (`ra2md.mix`)
    let mut ra2_dir: Option<String> = current_ra2_dir
        .filter(|p| !p.trim().is_empty())
        .map(String::from);

    if ra2_dir
        .as_deref()
        .map(|p| !is_valid_ra2_dir(Path::new(p)))
        .unwrap_or(true)
    {
        let mut ra2_candidates: Vec<PathBuf> = Vec::new();

        // Check existing VERA20k VERA.INI first
        if let Some(p) = installed_profile(vera_bin.as_deref()).1 {
            ra2_candidates.push(p);
        }

        #[cfg(windows)]
        {
            ra2_candidates.extend(windows_registry_ra2_dirs());
            ra2_candidates.push(PathBuf::from(
                r"C:\Program Files (x86)\Steam\steamapps\common\Command & Conquer Red Alert II",
            ));
            ra2_candidates.push(PathBuf::from(
                r"C:\Program Files (x86)\Steam\steamapps\common\Command & Conquer Red Alert II and Yuri's Revenge",
            ));
            ra2_candidates.push(PathBuf::from(
                r"C:\Program Files (x86)\Steam\steamapps\common\Command and Conquer Red Alert II",
            ));
            ra2_candidates.push(PathBuf::from(
                r"C:\Program Files\EA Games\Command and Conquer Red Alert II",
            ));
            ra2_candidates.push(PathBuf::from(
                r"C:\Program Files\EA Games\Command & Conquer Red Alert II",
            ));
            ra2_candidates.push(PathBuf::from(
                r"C:\Program Files (x86)\EA Games\Command and Conquer Red Alert II",
            ));
            ra2_candidates.push(PathBuf::from(
                r"C:\Program Files (x86)\Origin Games\Command and Conquer Red Alert II",
            ));
            ra2_candidates.push(PathBuf::from(
                r"C:\GOG Games\Command and Conquer Red Alert II",
            ));
            ra2_candidates.push(PathBuf::from(r"C:\Westwood\RA2"));
        }
        #[cfg(not(windows))]
        if let Some(home) = dirs::home_dir() {
            ra2_candidates.push(home.join("Games/RA2"));
            ra2_candidates.push(home.join("GOG Games/Command and Conquer Red Alert II"));
            ra2_candidates.push(home.join(
                ".local/share/Steam/steamapps/common/Command & Conquer Red Alert II and Yuri's Revenge",
            ));
        }

        let mut found = None;
        for dir in ra2_candidates {
            if is_valid_ra2_dir(&dir) {
                found = Some(dir);
                break;
            }
        }

        if found.is_none() {
            let mut search_roots = Vec::new();
            #[cfg(windows)]
            {
                search_roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common"));
                search_roots.push(PathBuf::from(r"C:\Program Files\EA Games"));
                search_roots.push(PathBuf::from(r"C:\Program Files (x86)\EA Games"));
                search_roots.push(PathBuf::from(r"C:\GOG Games"));
                search_roots.push(PathBuf::from(r"C:\Games"));
            }
            if let Some(home) = dirs::home_dir() {
                search_roots.push(home.join("Documents"));
                search_roots.push(home.join("Games"));
            }
            found = shallow_search_ra2_dir(&search_roots);
        }

        if let Some(dir) = found {
            ra2_dir = Some(dir.to_string_lossy().to_string());
        }
    }

    let ra2_valid = ra2_dir
        .as_deref()
        .map(|p| is_valid_ra2_dir(Path::new(p)))
        .unwrap_or(false);
    let retail_archives = inspect_retail_archives(ra2_dir.as_deref().map(Path::new));
    let is_app_bundle = vera_bin
        .as_deref()
        .map(|p| is_macos_app_bundle_exe(Path::new(p)))
        .unwrap_or(false);

    DetectedInstall {
        vera_bin,
        ra2_dir,
        ra2_valid,
        platform,
        is_app_bundle,
        vera_data_dir: data_dir.to_string_lossy().to_string(),
        retail_archives,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_macos_app_bundle_path_shape() {
        assert!(is_app_bundle_path(Path::new(
            "/Applications/VERA20k.app/Contents/MacOS/VERA20K"
        )));
        assert!(is_app_bundle_path(Path::new(
            "/Users/Shared/Applications/VERA20k.app/Contents/MacOS/vera20k"
        )));
        assert!(!is_app_bundle_path(Path::new(
            "/opt/vera20k/target/fast/vera20k"
        )));
        assert!(!is_app_bundle_path(Path::new(r"C:\VERA20k\vera20k.exe")));
    }

    #[test]
    fn reads_relative_game_folder_from_mixed_encoding_profile() {
        let dir = std::env::temp_dir().join(format!("vera_launcher_cfg_test_{}",std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let profile = dir.join("VERA.INI");
        fs::write(&profile,b"[Other]\nGameDir=wrong\nHandle=Jos\xe9\n[PATHS]\ngamedir=Red Alert II ; old game\n").unwrap();
        assert_eq!(installation(&dir, &dir).1, Some(dir.join("Red Alert II")));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn launcher_follows_the_profile_before_and_after_migration() {
        let dir = std::env::temp_dir().join(format!("vera_launcher_redirect_{}", std::process::id()));
        let custom = dir.join("custom");
        fs::create_dir_all(&custom).unwrap();
        fs::write(dir.join("config.toml"), "[paths]\nra2_dir='temporary'\n").unwrap();
        fs::write(dir.join("config.toml.launcher-bak"),
            "[paths]\nra2_dir=\"original\" # old installation\nsettings_dir='custom'\n").unwrap();
        assert_eq!(installation(&dir, &dir), (custom.clone(), Some(dir.join("original"))));
        fs::write(dir.join("VERA.INI"), "[Paths]\nSettingsDir=custom\n").unwrap();
        fs::write(custom.join("vera.ini"), "[Paths]\nGameDir=\"game; edition\"\n").unwrap();
        assert_eq!(installation(&dir, &dir), (custom.clone(), Some(custom.join("game; edition"))));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn launcher_ignores_portable_files_after_migration() {
        let root = std::env::temp_dir().join(format!("launcher-portable-{}", uuid::Uuid::new_v4()));
        let bin = root.join("app");
        let platform = root.join("profile");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&platform).unwrap();
        let profile = platform.join("vera.ini");
        fs::write(&profile, "[Audio]\nScoreVolume=0.25\n").unwrap();
        let old = bin.join("config.toml");
        let backup = bin.join("config.toml.launcher-bak");
        fs::write(&old, "[paths]\nra2_dir='original'\n").unwrap();
        let selected = || installation(portable_config_root(&bin, &platform), &platform);
        assert_eq!(portable_config_root(&bin, &platform), bin);
        assert_eq!(selected(), (platform.clone(), Some(bin.join("original"))));

        fs::write(&profile, "[Paths]\nGameDir=game\n").unwrap();
        let expected = (platform.clone(), Some(platform.join("game")));
        assert_eq!(selected(), expected);
        fs::write(&old, "[paths]\nra2_dir='other'\nsettings_dir='elsewhere'\n").unwrap();
        for header in ["[Paths]", "[ Paths ]", "[pAtHs] # comment"] {
            fs::write(&profile, format!("{header}\nGameDir=game\n")).unwrap();
            assert_eq!(portable_config_root(&bin, &platform), platform);
            assert_eq!(selected(), expected);
        }
        fs::write(&profile, "[Paths]\nGameDir=\n").unwrap();
        assert_eq!(selected(), (platform.clone(), None));
        fs::write(&profile, b"[ Paths ] ; Jos\xe9\nGameDir=game\n").unwrap();
        fs::write(&backup, "broken").unwrap();
        fs::remove_file(&old).unwrap();
        assert_eq!(selected(), expected);
        fs::remove_file(backup).unwrap();
        assert_eq!(selected(), expected);

        fs::write(&old, "[paths]\nra2_dir='other'\nsettings_dir='elsewhere'\n").unwrap();
        fs::write(bin.join("Vera.Ini"), "[ Paths ] # local\nGameDir=local\n").unwrap();
        assert_eq!(selected(), (bin.clone(), Some(bin.join("local"))));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn upgrading_another_install_keeps_the_custom_profile_in_the_launcher() {
        let root = std::env::temp_dir().join(format!("launcher-pair-{}", uuid::Uuid::new_v4()));
        let first = root.join("first");
        let second = root.join("second");
        let platform = root.join("profile");
        let custom = second.join("player");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&custom).unwrap();
        fs::write(first.join("config.toml"), "[paths]\nra2_dir='one'\n").unwrap();
        fs::write(second.join("config.toml"), "[paths]\nra2_dir='two'\nsettings_dir='player'\n").unwrap();
        for bin in [&first, &second] {
            let config = vera20k_util::util::config::GameConfig::for_installation(bin, &platform).unwrap();
            config.paths.commit_migration().unwrap();
            fs::write(bin.join("config.toml"), "broken").unwrap();
        }
        assert_eq!(installation(&first, &platform), (platform.clone(), Some(first.join("one"))));
        assert_eq!(installation(&second, &platform), (custom, Some(second.join("two"))));
        let moved = root.join("renamed");
        fs::rename(&first, &moved).unwrap();
        assert_eq!(portable_config_root(&moved, &platform), moved);
        assert_eq!(installation(&moved, &platform), (platform.clone(), Some(moved.join("one"))));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn valid_ra2_dir_checks_ra2md_mix_case_insensitively() {
        let dir = std::env::temp_dir().join(format!(
            "vera_launcher_ra2_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        assert!(!is_valid_ra2_dir(&dir));
        fs::write(dir.join("RA2MD.MIX"), b"mix").unwrap();
        assert!(is_valid_ra2_dir(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn setup_saved_before_discovery_distinguishes_unset_speed_from_unlimited() {
        let unset: SavedSkirmishSetup = serde_json::from_str("{}").unwrap();
        assert_eq!(unset.game_speed, None);
        assert!(serde_json::to_value(unset)
            .unwrap()
            .get("gameSpeed")
            .is_none());
        let unlimited: SavedSkirmishSetup = serde_json::from_str(r#"{"gameSpeed":0}"#).unwrap();
        assert_eq!(unlimited.game_speed, Some(0));
        assert_eq!(serde_json::to_value(unlimited).unwrap()["gameSpeed"], 0);
    }

    #[test]
    fn play_preferences_keep_valid_zero_values_and_distinct_mode_choices() {
        let cfg = LauncherConfig {
            play_preferences: PlayPreferences {
                campaign_speed: Some(0),
                campaign_difficulty: Some(0),
                campaign_cheats: Some(false),
                skirmish_cheats: Some(true),
                quick_match_country: Some("France".into()),
                quick_match_color: Some(0),
                host_rules: Some(serde_json::json!({"speed":"12 FPS","shortGame":false})),
                ..Default::default()
            },
            ..Default::default()
        };
        let value = serde_json::to_value(&cfg).unwrap();
        assert_eq!(value["playPreferences"]["quickMatchColor"], 0);
        assert_eq!(value["playPreferences"]["hostRules"]["speed"], "12 FPS");
        let saved: LauncherConfig = serde_json::from_value(value).unwrap();
        assert_eq!(saved.play_preferences.campaign_speed, Some(0));
        assert_eq!(saved.play_preferences.campaign_difficulty, Some(0));
        assert_eq!(saved.play_preferences.campaign_cheats, Some(false));
        assert_eq!(saved.play_preferences.skirmish_cheats, Some(true));
    }

    #[test]
    fn native_settings_updates_keep_the_latest_opt_out_under_the_write_lock() {
        let dir = std::env::temp_dir().join(format!("launcher-settings-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("config.json");
        let binary = dir.join("game");
        fs::write(&binary, []).unwrap();
        fs::write(dir.join("ra2md.mix"), []).unwrap();
        let cfg = LauncherConfig {
            share_launcher_counts: true,
            vera_bin: Some(binary.to_string_lossy().into_owned()),
            ra2_dir: Some(dir.to_string_lossy().into_owned()),
            ..Default::default()
        };
        write_settings(&path, &cfg).unwrap();
        update_settings(&path, |c| c.share_launcher_counts = false).unwrap();
        update_settings(&path, |c| {
            assert!(CONFIG_IO.try_lock().is_err());
            assert!(!c.share_launcher_counts);
            c.window_bounds = Some(WindowBounds {
                width: 1200,
                height: 800,
                x: 10,
                y: 30,
                maximized: false,
            });
        })
        .unwrap();
        let saved = read_settings(&path);
        assert!(!saved.share_launcher_counts);
        assert_eq!(saved.window_bounds.unwrap().width, 1200);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn launcher_mod_choice_preserves_stock_and_saved_game_stacks() {
        let root = std::env::temp_dir().join(format!("vera-mod-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("VERA.INI"), "[Paths]\nMod=Winter Ops\n").unwrap();
        let mut cfg = LauncherConfig {
            vera_bin: Some(root.join("vera20k").to_string_lossy().into_owned()),
            ..LauncherConfig::default()
        };
        cfg.restore_mod_choice();
        assert_eq!(cfg.active_mod.as_deref(), Some("Winter Ops"));
        cfg.original_game = true;
        cfg.restore_mod_choice();
        assert!(cfg.active_mod.is_none());
        cfg.original_game = false;
        fs::write(
            root.join("VERA.INI"),
            "[Paths]\nMod=Winter Ops\n[MultiMod]\nFollowsMod=yes\n0=Winter Ops\n1=Extra\n",
        )
        .unwrap();
        cfg.restore_mod_choice();
        assert_eq!(cfg.active_mod.as_deref(), Some(PROFILE_MODS));
        cfg.active_mod = Some("Another".into());
        cfg.restore_mod_choice();
        assert_eq!(cfg.active_mod.as_deref(), Some("Another"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn discord_is_on_by_default_and_saved_off_stays_off() {
        let mut cfg = LauncherConfig::default();
        assert!(cfg.discord_rpc_enabled);
        cfg.discord_rpc_enabled = false;
        let saved = serde_json::to_vec(&cfg).unwrap();
        assert!(!serde_json::from_slice::<LauncherConfig>(&saved).unwrap().discord_rpc_enabled);
    }

    #[test]
    fn older_config_json_defaults_hide_on_launch_to_false() {
        let raw = r#"{"veraBin":null,"ra2Dir":null,"playerName":"Halvor","uiLang":"en","translateLang":"EN","activeMod":null}"#;
        let cfg: LauncherConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(cfg.avatar_id, "vanguard");
        assert!(!cfg.hide_on_launch);
        assert!(cfg.custom_maps_dir.is_none());
        assert_eq!(cfg.lobby_url, default_lobby_url());
        assert_eq!(cfg.backdrop_mode, "full");
        assert!(cfg.pause_backdrop_in_game);
        assert_eq!(cfg.ui_scale, 100);
        assert_eq!(cfg.engine_settings, EngineSettings::default());
        assert_eq!(clamp_input_delay_ticks(99), 30);
        assert!(cfg.window_bounds.is_none());
        assert!(cfg.skirmish_presets.is_empty());
        assert!(cfg.skirmish_setup.is_none());
        assert!(cfg.play_preferences.campaign_speed.is_none());
        assert!(cfg.favorite_maps.is_empty());
        assert!(cfg.recent_maps.is_empty());
        assert!(cfg.favorite_replays.is_empty());

        let mut with_recents = LauncherConfig::default();
        assert_eq!(with_recents.ui_lang, None);
        with_recents.recent_maps = vec!["/maps/heck.map".to_string(), "/maps/bay.yrm".to_string()];
        let serialized = serde_json::to_string(&with_recents).unwrap();
        assert!(serialized.contains("\"recentMaps\""));
        let round_trip: LauncherConfig = serde_json::from_str(&serialized).unwrap();
        assert_eq!(round_trip.recent_maps, with_recents.recent_maps);
        assert_eq!(round_trip.ui_lang, None);

        // Missing uiLang field in partial JSON stays None so frontend auto-detects OS locale, while explicit en is preserved
        assert_eq!(cfg.ui_lang.as_deref(), Some("en"));
        let no_lang_raw = r#"{"veraBin":null,"ra2Dir":null,"playerName":"Commander","translateLang":"EN","activeMod":null}"#;
        let no_lang_cfg: LauncherConfig = serde_json::from_str(no_lang_raw).unwrap();
        assert_eq!(no_lang_cfg.ui_lang, None);
        assert_eq!(normalize_ui_lang_opt(""), None);
        assert_eq!(normalize_ui_lang_opt("   "), None);
        assert_eq!(normalize_ui_lang_opt("fr"), None);
        assert_eq!(normalize_ui_lang_opt("zh").as_deref(), Some("zh-CN"));
        assert_eq!(normalize_ui_lang_opt("ZH_CN").as_deref(), Some("zh-CN"));
        assert_eq!(normalize_ui_lang_opt("  zh-TW  ").as_deref(), Some("zh-TW"));
        assert_eq!(normalize_ui_lang_opt("zh-Hant-HK").as_deref(), Some("zh-TW"));
        assert_eq!(normalize_ui_lang_opt("zh_TW.UTF-8").as_deref(), Some("zh-TW"));
        assert_eq!(normalize_ui_lang_opt("zh_HK.UTF-8").as_deref(), Some("zh-TW"));
        assert_eq!(normalize_ui_lang_opt("  en-US  ").as_deref(), Some("en"));
        assert_eq!(normalize_ui_lang_opt("DE_AT").as_deref(), Some("de"));
        assert_eq!(normalize_ui_lang_opt("de_DE.UTF-8@euro").as_deref(), Some("de"));
        assert_eq!(normalize_ui_lang_opt("de.UTF-8").as_deref(), Some("de"));
        assert_eq!(normalize_ui_lang_opt("es-MX").as_deref(), Some("es"));
        assert_eq!(normalize_ui_lang_opt("pt-PT").as_deref(), Some("pt-BR"));
        assert_eq!(normalize_ui_lang_opt("pt_BR").as_deref(), Some("pt-BR"));
        assert_eq!(normalize_ui_lang_opt("ru-RU").as_deref(), Some("ru"));
        assert_eq!(normalize_ui_lang_opt("ko_KR").as_deref(), Some("ko"));
        assert_eq!(normalize_ui_lang_opt("ar-EG").as_deref(), Some("ar"));
        assert_eq!(normalize_ui_lang_opt("th-TH").as_deref(), Some("th"));
        assert_eq!(normalize_ui_lang_opt("vi_VN").as_deref(), Some("vi"));
        assert_eq!(normalize_ui_lang_opt("tr-TR").as_deref(), Some("tr"));
        assert_eq!(normalize_ui_lang_opt("sv_SE").as_deref(), Some("sv"));
        assert!(cfg.saved_map_seeds.is_empty());
        assert!(cfg.auto_check_updates);
        assert!(!cfg.share_launcher_counts);
        assert!(cfg.skipped_engine_version.is_none());
        assert!(cfg.skipped_launcher_version.is_none());
        assert!(cfg.discord_rpc_enabled);
        assert!(cfg.discord_app_id.is_none());
        assert!(cfg.audio_cues_enabled);
        assert_eq!(cfg.audio_cues_volume, 70);
        assert!(!cfg.audio_cues_only_when_unfocused);
        assert!(cfg.desktop_alerts_enabled);
        assert!(cfg.ui_click_sounds_enabled);
        assert_eq!(cfg.audio_cue_events, AudioCueEvents::default());

        let click_off_raw = r#"{"veraBin":null,"ra2Dir":null,"playerName":"Halvor","uiLang":"en","translateLang":"EN","activeMod":null,"uiClickSoundsEnabled":false}"#;
        let click_off_cfg: LauncherConfig = serde_json::from_str(click_off_raw).unwrap();
        assert!(!click_off_cfg.ui_click_sounds_enabled);
        assert_eq!(clamp_audio_cues_volume(140), 100);
        assert_eq!(clamp_audio_cues_volume(0), 0);
        assert!(cfg.menu_music_enabled);
        assert_eq!(cfg.menu_music_volume, 35);
        assert!(!cfg.menu_music_extra_tracks);
        assert_eq!(clamp_menu_music_volume(150), 100);
        assert_eq!(clamp_menu_music_volume(0), 0);

        let extra_on_raw = r#"{"veraBin":null,"ra2Dir":null,"playerName":"Commander","uiLang":"en","translateLang":"EN","activeMod":null,"menuMusicExtraTracks":true}"#;
        let extra_on_cfg: LauncherConfig = serde_json::from_str(extra_on_raw).unwrap();
        assert!(extra_on_cfg.menu_music_extra_tracks);
        assert!(!click_off_cfg.menu_music_extra_tracks);
        let serialized = serde_json::to_string(&extra_on_cfg).unwrap();
        assert!(serialized.contains(r#""menuMusicExtraTracks":true"#));

        let partial_events: AudioCueEvents =
            serde_json::from_str(r#"{"whisper":false,"matchFound":false}"#).unwrap();
        assert!(!partial_events.whisper);
        assert!(!partial_events.match_found);
        assert!(partial_events.match_starting);
        assert!(partial_events.player_joined);
        assert!(partial_events.all_ready);
        assert!(partial_events.room_alert);
    }

    #[test]
    fn backdrop_mode_and_ui_scale_normalize_bounds() {
        assert_eq!(normalize_backdrop_mode("low-power"), "low-power");
        assert_eq!(normalize_backdrop_mode("STATIC"), "static");
        assert_eq!(normalize_backdrop_mode("weird"), "full");
        assert_eq!(clamp_ui_scale(50), 90);
        assert_eq!(clamp_ui_scale(96), 100);
        assert_eq!(clamp_ui_scale(108), 110);
        assert_eq!(clamp_ui_scale(150), 120);
        assert_eq!(normalize_avatar_id("War-Bear"), "war-bear");
        assert_eq!(normalize_avatar_id("  sonar-dolphin "), "sonar-dolphin");
        assert_eq!(normalize_avatar_id(""), "vanguard");
        assert_eq!(normalize_avatar_id("../etc/passwd"), "vanguard");
        assert_eq!(normalize_avatar_id(&"a".repeat(40)), "vanguard");
    }

    #[test]
    fn inspect_retail_archives_reports_missing_partial_and_case_insensitive_full() {
        let none_list = inspect_retail_archives(None);
        assert_eq!(none_list.len(), 6);
        assert!(none_list.iter().all(|a| !a.present));

        let dir = std::env::temp_dir().join(format!(
            "vera_launcher_mix_check_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("RA2MD.MIX"), b"x").unwrap();
        fs::write(dir.join("language.mix"), b"x").unwrap();

        let partial = inspect_retail_archives(Some(&dir));
        assert!(partial.iter().find(|a| a.filename == "ra2md.mix").unwrap().present);
        assert!(partial.iter().find(|a| a.filename == "language.mix").unwrap().present);
        assert!(!partial.iter().find(|a| a.filename == "ra2.mix").unwrap().present);
        assert!(!partial.iter().find(|a| a.filename == "langmd.mix").unwrap().present);

        fs::write(dir.join("Ra2.Mix"), b"x").unwrap();
        fs::write(dir.join("LANGMD.MIX"), b"x").unwrap();
        fs::write(dir.join("THEME.MIX"), b"x").unwrap();
        fs::write(dir.join("ThemeMD.mix"), b"x").unwrap();

        let full = inspect_retail_archives(Some(&dir));
        assert!(full.iter().all(|a| a.present));
        let _ = fs::remove_dir_all(&dir);
    }
}
