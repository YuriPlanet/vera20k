use crate::config::{app_data_dir, is_macos_app_bundle_exe, vera_data_dir, vera_profile_dir};
use crate::map_preview::{
    decode_map_preview_pack_png, ensure_cached_thumbnail, find_vera_engine_cached_preview,
};
use crate::vera_cli::{
    game_directory, launch_settings, now_unix_ms, prune_old_runs,
    require_game_program, restore_main_window, snapshot_engine_log, start_handoff_watcher, EngineExitEvent,
    EngineRunningState, LaunchResponse, RunningEngine,
};
use base64::Engine as _;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static MAP_PIC_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapPreviewMarker {
    pub n: u32,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HdMapPreview {
    pub sha256: String,
    pub data_url: String,
    pub thumb_data_url: Option<String>,
    pub markers: Vec<MapPreviewMarker>,
    pub cached: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MapCardPreview {
    pub path: String,
    pub sha256: String,
    /// "hd" | "preview-pack" | "none"
    pub kind: String,
    pub data_url: Option<String>,
    pub markers: Vec<MapPreviewMarker>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalMapEntry {
    pub dimensions: Option<[u16; 2]>,
    pub author: Option<String>,
    pub name: String,
    pub filename: String,
    pub path: String,
    pub theater: String,
    pub max_players: u32,
    pub size_bytes: u64,
    pub modified_epoch_ms: u64,
    pub source: String,
    pub quick_match_eligible: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalMapCatalog {
    pub maps: Vec<LocalMapEntry>,
    pub dirs_scanned: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModEntry {
    pub folder: String,
    pub title: String,
    pub version: String,
    pub description: String,
    pub requires_ares: bool,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModCatalog {
    pub mods_dir: String,
    pub available: bool,
    pub mods: Vec<LocalModEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalReplayEntry {
    pub filename: String,
    pub path: String,
    pub map_name: String,
    pub tick_hz: u32,
    pub version: u32,
    pub ticks_hint: Option<u64>,
    pub playable: bool,
    pub compressed: bool,
    pub size_bytes: u64,
    pub modified_epoch_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalReplayCatalog {
    pub replays_dir: String,
    pub replays: Vec<LocalReplayEntry>,
}

fn is_map_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("map")
                || ext.eq_ignore_ascii_case("mpr")
                || ext.eq_ignore_ascii_case("yrm")
        })
}

fn normalize_theater(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "snow" => "Snow".to_string(),
        "urban" => "Urban".to_string(),
        "newurban" => "NewUrban".to_string(),
        "desert" => "Desert".to_string(),
        "lunar" => "Lunar".to_string(),
        "temperate" => "Temperate".to_string(),
        "" => "Temperate".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "Temperate".to_string(),
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MapMetaSection {
    Other,
    Basic,
    Map,
    Waypoints,
    RandomMap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMapIniMeta {
    pub dimensions: Option<[u16; 2]>,
    pub author: Option<String>,
    pub name: String,
    pub theater: String,
    pub max_players: u32,
    pub quick_match_eligible: bool,
}

const MAX_MAP_META_LINES: usize = 500_000;
const MAX_MAP_META_BYTES: u64 = 16 * 1024 * 1024;
const DEFAULT_UNKNOWN_PLAYER_CAPACITY: u32 = 8;

fn parse_ini_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "yes" | "true" | "1" => Some(true),
        "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

fn is_battle_quick_match_mode(game_modes: &[String]) -> bool {
    if game_modes.is_empty() {
        return true;
    }
    game_modes.iter().any(|mode| {
        matches!(
            mode.as_str(),
            "standard"
                | "battle"
                | "ra2 ladder"
                | "ra2 ladder maps"
                | "yr ladder"
                | "yr ladder maps"
                | "tournament"
                | "duel"
                | "freeforall"
                | "free for all"
        )
    })
}

/// Fast INI metadata parser for RA2/YR `.map`/`.mpr`/`.yrm` files.
///
/// Scans the full file up to bounded byte/line limits (skipping bulky
/// non-metadata sections like `[IsoMapPack5]` and `[PreviewPack]` at the byte
/// level) so maps whose `[Basic]`, `[Map]`, `[Waypoints]`, or `[RandomMap]`
/// sections appear thousands of lines into the file — or repeat — still report
/// their true name, theater, player capacity, and 1v1 Quick Match eligibility.
pub fn parse_map_ini_meta_full<R: Read>(reader: R, fallback_name: &str) -> ParsedMapIniMeta {
    let mut buf_reader = BufReader::new(reader.take(MAX_MAP_META_BYTES));
    let mut section = MapMetaSection::Other;
    let mut name: Option<String> = None;
    let mut dimensions = None;
    let mut author = None;
    let mut theater = String::new();
    let mut max_player: Option<u32> = None;
    let mut max_players_ext: Option<u32> = None;
    let mut max_players_fallback: Option<u32> = None;
    let mut random_map_players: Option<u32> = None;
    let mut start_wp_mask: u8 = 0;
    let mut multiplayer_only: Option<bool> = None;
    let mut has_singleplayer_owner = false;
    let mut game_modes: Vec<String> = Vec::new();

    let mut line_buf = Vec::new();
    for _ in 0..MAX_MAP_META_LINES {
        line_buf.clear();
        let Ok(n) = buf_reader.read_until(b'\n', &mut line_buf) else {
            break;
        };
        if n == 0 {
            break;
        }
        // Fast-skip non-metadata sections (e.g. [IsoMapPack5], [OverlayPack], [PreviewPack])
        // without UTF-8 decoding or key/value splitting unless the line starts a new `[Section]`.
        if section == MapMetaSection::Other {
            let mut slice = line_buf.as_slice();
            if let Some(stripped) = slice.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
                slice = stripped;
            }
            let first_non_ws = slice.iter().copied().find(|b| !b.is_ascii_whitespace());
            if first_non_ws != Some(b'[') {
                continue;
            }
        }
        let line = String::from_utf8_lossy(&line_buf);
        let trimmed = line.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            let header = trimmed.split(';').next().unwrap_or("").trim();
            if header.ends_with(']') && header.len() >= 2 {
                let sec = header[1..header.len() - 1].trim();
                section = if sec.eq_ignore_ascii_case("basic") {
                    MapMetaSection::Basic
                } else if sec.eq_ignore_ascii_case("map") {
                    MapMetaSection::Map
                } else if sec.eq_ignore_ascii_case("waypoints") {
                    MapMetaSection::Waypoints
                } else if sec.eq_ignore_ascii_case("randommap") {
                    MapMetaSection::RandomMap
                } else {
                    MapMetaSection::Other
                };
                continue;
            }
        }
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.split(';').next().unwrap_or("").trim();
        match section {
            MapMetaSection::Basic => {
                if key.eq_ignore_ascii_case("Name") && !val.is_empty() {
                    name = Some(val.to_string());
                } else if key.eq_ignore_ascii_case("Author") && !val.is_empty() {
                    author = Some(val.to_owned());
                } else if key.eq_ignore_ascii_case("MaxPlayer") {
                    if let Ok(p) = val.parse::<u32>() {
                        if p >= 1 {
                            max_player = Some(p.min(120));
                        }
                    }
                } else if key.eq_ignore_ascii_case("MaxPlayers") {
                    // In RA2/YR loose maps, `[Basic] MaxPlayers <= 8` is a mode player-range
                    // bound (e.g. MinPlayers=2, MaxPlayers=8 on a 2-waypoint map), whereas
                    // VERA's extended-capacity rule (`src/map/waypoints.rs`) only overrides
                    // capacity for `9..=120`.
                    if let Ok(p) = val.parse::<u32>() {
                        if p >= 9 {
                            max_players_ext = Some(p.min(120));
                        } else if p >= 1 {
                            max_players_fallback = Some(p);
                        }
                    }
                } else if key.eq_ignore_ascii_case("MultiplayerOnly") {
                    if let Some(b) = parse_ini_bool(val) {
                        multiplayer_only = Some(b);
                    }
                } else if key.eq_ignore_ascii_case("Player") {
                    has_singleplayer_owner = !val.is_empty();
                } else if key.eq_ignore_ascii_case("GameMode") {
                    game_modes = val
                        .split(',')
                        .map(|tok| tok.trim().to_ascii_lowercase())
                        .filter(|tok| !tok.is_empty())
                        .collect();
                }
            }
            MapMetaSection::Map => {
                if key.eq_ignore_ascii_case("Theater") && !val.is_empty() {
                    theater = normalize_theater(val);
                } else if key.eq_ignore_ascii_case("Size") {
                    let mut parts = val.split(',').skip(2).map(|p| p.trim().parse::<u16>());
                    dimensions = match (parts.next(), parts.next(), parts.next()) {
                        (Some(Ok(w)), Some(Ok(h)), None) if w > 0 && h > 0 => Some([w, h]),
                        _ => None,
                    };
                }
            }
            MapMetaSection::Waypoints => {
                if key.len() == 1 && matches!(key.as_bytes()[0], b'0'..=b'7') {
                    if let Ok(cell) = val.parse::<i32>() {
                        if cell != 0 && cell != -1 {
                            let wp_idx = key.as_bytes()[0] - b'0';
                            start_wp_mask |= 1u8 << wp_idx;
                        }
                    }
                }
            }
            MapMetaSection::RandomMap => {
                if key.eq_ignore_ascii_case("NumPlayers") {
                    if let Ok(p) = val.parse::<u32>() {
                        if p >= 1 {
                            random_map_players = Some(p.min(120));
                        }
                    }
                }
            }
            MapMetaSection::Other => {}
        }
    }

    let final_name = name.unwrap_or_else(|| fallback_name.to_string());
    let final_theater = if theater.is_empty() {
        "Temperate".to_string()
    } else {
        theater
    };
    let declared_players = max_players_ext.into_iter().chain(max_player).max();
    let waypoint_starts = start_wp_mask.count_ones();
    let final_players = match (declared_players, waypoint_starts) {
        (Some(declared), wp) if wp >= 2 => declared.max(wp),
        (Some(declared), _) => declared,
        (None, wp) if wp >= 1 => wp,
        (None, 0) => max_players_fallback
            .or(random_map_players)
            .unwrap_or(DEFAULT_UNKNOWN_PLAYER_CAPACITY),
        _ => DEFAULT_UNKNOWN_PLAYER_CAPACITY,
    };

    let is_singleplayer = (has_singleplayer_owner && multiplayer_only != Some(true))
        || (multiplayer_only == Some(false) && game_modes.is_empty());
    let quick_match_eligible = final_players == 2
        && waypoint_starts == 2
        && !is_singleplayer
        && is_battle_quick_match_mode(&game_modes);

    ParsedMapIniMeta {
        dimensions,
        author,
        name: final_name,
        theater: final_theater,
        max_players: final_players,
        quick_match_eligible,
    }
}

#[cfg(test)]
pub fn parse_map_ini_meta<R: Read>(reader: R, fallback_name: &str) -> (String, String, u32) {
    let parsed = parse_map_ini_meta_full(reader, fallback_name);
    (parsed.name, parsed.theater, parsed.max_players)
}

fn clean_fallback_name(filename: &str) -> String {
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    stem.replace('_', " ")
}

fn modified_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn scan_local_maps(
    vera_bin: Option<&str>,
    ra2_dir: Option<&str>,
    custom_maps_dir: Option<&str>,
) -> LocalMapCatalog {
    let data_dir = vera_profile_dir(vera_bin);
    let mut scan_targets: Vec<(PathBuf, &'static str)> = vec![
        (app_data_dir().join("generated-maps"), "generated"),
        (data_dir.join("Maps"), "vera-maps"),
        (data_dir.join("NetworkMaps"), "network-maps"),
    ];
    if let Some(dir) = ra2_dir.filter(|s| !s.trim().is_empty()) {
        scan_targets.push((PathBuf::from(dir), "retail-loose"));
    }
    if let Some(dir) = custom_maps_dir.filter(|s| !s.trim().is_empty()) {
        scan_targets.push((PathBuf::from(dir), "custom"));
    }
    scan_local_maps_in_targets(scan_targets)
}

pub fn scan_local_maps_in_targets(scan_targets: Vec<(PathBuf, &'static str)>) -> LocalMapCatalog {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut maps: Vec<LocalMapEntry> = Vec::new();
    let mut dirs_scanned: Vec<String> = Vec::new();

    for (root, source) in scan_targets {
        let recursive = matches!(source, "vera-maps" | "custom");
        let mut pending = vec![root.clone()];
        while let Some(dir) = pending.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            if dir == root {
                dirs_scanned.push(dir.to_string_lossy().to_string());
            }
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(filename) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if filename.starts_with('.') {
                    continue;
                }
                // DirEntry::metadata does not follow symlinks. Junctions also
                // carry the reparse-point attribute on Windows.
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if meta.file_attributes() & 0x400 != 0 {
                        continue;
                    }
                }
                if recursive && meta.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !meta.is_file() || !is_map_ext(&path) {
                    continue;
                }
                let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if !seen.insert(canon) {
                    continue;
                }
                let fallback = clean_fallback_name(filename);
                let parsed = match File::open(&path) {
                    Ok(f) => parse_map_ini_meta_full(f, &fallback),
                    Err(_) => ParsedMapIniMeta {
                        dimensions: None,
                        author: None,
                        name: fallback,
                        theater: "Temperate".to_string(),
                        max_players: DEFAULT_UNKNOWN_PLAYER_CAPACITY,
                        quick_match_eligible: false,
                    },
                };
                let source_allows_qm = source != "generated" && source != "network-maps";
                maps.push(LocalMapEntry {
                    dimensions: parsed.dimensions,
                    author: parsed.author,
                    name: parsed.name,
                    filename: filename.to_string(),
                    path: path.to_string_lossy().to_string(),
                    theater: parsed.theater,
                    max_players: parsed.max_players,
                    size_bytes: meta.len(),
                    modified_epoch_ms: modified_ms(&meta),
                    source: source.to_string(),
                    quick_match_eligible: source_allows_qm && parsed.quick_match_eligible,
                });
            }
        }
    }

    // Sort generated maps first (newest first), then alphabetically by name.
    maps.sort_by(|a, b| {
        let a_gen = a.source == "generated";
        let b_gen = b.source == "generated";
        match (a_gen, b_gen) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => b.modified_epoch_ms.cmp(&a.modified_epoch_ms),
            (false, false) => a
                .name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.path.cmp(&b.path)),
        }
    });

    LocalMapCatalog { maps, dirs_scanned }
}

fn parse_mod_ini(mod_dir: &Path, folder_name: &str) -> LocalModEntry {
    let mut title = folder_name.to_string();
    let mut version = String::new();
    let mut description = String::new();
    let mut requires_ares = false;

    let ini_path = vera20k_util::util::case_insensitive_path::find(mod_dir, "mod.ini");
    if let Some(text) = ini_path.and_then(|path| fs::read_to_string(path).ok()) {
        let mut metadata = true;
        let mut extensions = false;
        for line in text.lines() {
            let trimmed = line.trim_start_matches('\u{feff}').trim();
            if let Some(header) = trimmed.strip_prefix('[') {
                let section = header.split(']').next().unwrap_or("").trim();
                metadata = section.eq_ignore_ascii_case("Mod");
                extensions = section.eq_ignore_ascii_case("Extensions");
                continue;
            }
            if trimmed.is_empty() || trimmed.starts_with([';', '#']) {
                continue;
            }
            let Some((k, v)) = trimmed.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim();
            if !(metadata || extensions && key.eq_ignore_ascii_case("Ares")) {
                continue;
            }
            if key.eq_ignore_ascii_case("Title") || key.eq_ignore_ascii_case("Name") {
                if !val.is_empty() {
                    title = val.to_string();
                }
            } else if key.eq_ignore_ascii_case("Version") {
                version = val.to_string();
            } else if key.eq_ignore_ascii_case("Description") || key.eq_ignore_ascii_case("About") {
                description = val.to_string();
            } else if key.eq_ignore_ascii_case("RequiresAres") || key.eq_ignore_ascii_case("Ares") {
                requires_ares = val.eq_ignore_ascii_case("yes")
                    || val.eq_ignore_ascii_case("true")
                    || val == "1";
            }
        }
    }

    LocalModEntry {
        folder: folder_name.to_string(),
        title,
        version,
        description,
        requires_ares,
        path: mod_dir.to_string_lossy().to_string(),
    }
}

pub fn scan_local_mods(vera_bin: Option<&str>) -> LocalModCatalog {
    let mut catalog = scan_local_mods_in_dir(&vera_profile_dir(vera_bin).join("Mods"));
    let stack = crate::config::game_mods(vera_bin);
    if stack.len() > 1 {
        catalog.mods.insert(
            0,
            LocalModEntry {
                folder: crate::config::PROFILE_MODS.into(),
                title: stack.join(" + "),
                version: String::new(),
                description: String::new(),
                requires_ares: false,
                path: String::new(),
            },
        );
    }
    catalog
}

pub fn install_mod(mods: &Path, source: &Path) -> Result<String, String> {
    use std::sync::atomic::AtomicBool;
    use vera20k_util::util::mod_package::ModImport;

    let plan = ModImport::plan(&[source.to_owned()]).map_err(|err| err.to_string())?;
    fs::create_dir_all(mods).map_err(|err| err.to_string())?;
    let destination = mods.canonicalize().map_err(|err| err.to_string())?;
    let input = source.canonicalize().map_err(|err| err.to_string())?;
    if destination.starts_with(&input) {
        return Err("Choose the folder containing a single mod.".into());
    }
    if input.is_dir() && input.parent() == Some(destination.as_path()) {
        return input
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.starts_with('.'))
            .map(str::to_owned)
            .ok_or_else(|| "Choose a visible mod folder.".into());
    }
    plan.prepare(mods, &AtomicBool::new(false))
        .and_then(|prepared| prepared.install())
        .map_err(|err| err.to_string())
}

pub fn scan_local_mods_in_dir(mods_dir: &Path) -> LocalModCatalog {
    let mods_dir_str = mods_dir.to_string_lossy().to_string();

    // Gracefully handle missing directories or dangling symlinks (e.g., unmounted external drives).
    let Ok(entries) = fs::read_dir(mods_dir) else {
        return LocalModCatalog {
            mods_dir: mods_dir_str,
            available: false,
            mods: Vec::new(),
        };
    };

    let mut mods: Vec<LocalModEntry> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(folder) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        if folder.starts_with('.') {
            continue;
        }
        mods.push(parse_mod_ini(&path, &folder));
    }

    mods.sort_by_key(|a| a.title.to_lowercase());
    LocalModCatalog {
        mods_dir: mods_dir_str,
        available: true,
        mods,
    }
}

/// Inspects the opening bytes of a `.json` or `.json.gz` replay to extract metadata and playability.
pub fn parse_replay_header_bytes(head: &str) -> (String, u32, u32, bool) {
    let mut map_name = String::new();
    let mut tick_hz = 15u32;
    let mut version = 0u32;

    if let Some(h_idx) = head.find("\"header\"") {
        let after_header = &head[h_idx..];
        if let Some(brace_start) = after_header.find('{') {
            let slice = &after_header[brace_start..];
            let mut depth = 0i32;
            let mut in_str = false;
            let mut escape = false;
            let mut end_idx = None;
            for (i, ch) in slice.char_indices() {
                if in_str {
                    if escape {
                        escape = false;
                    } else if ch == '\\' {
                        escape = true;
                    } else if ch == '"' {
                        in_str = false;
                    }
                    continue;
                }
                match ch {
                    '"' => in_str = true,
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end_idx = Some(i + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if let Some(end) = end_idx {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&slice[..end]) {
                    if let Some(m) = val.get("map_name").and_then(|v| v.as_str()) {
                        map_name = m.to_string();
                    }
                    if let Some(hz) = val.get("tick_hz").and_then(|v| v.as_u64()) {
                        tick_hz = hz as u32;
                    }
                    if let Some(ver) = val.get("version").and_then(|v| v.as_u64()) {
                        version = ver as u32;
                    }
                }
            }
        }
    }

    let playable = head.contains("\"startup\"");
    (map_name, tick_hz, version, playable)
}

/// What the launcher shows and checks of a replay.
#[derive(Debug, Default, PartialEq)]
struct ReplayFacts {
    map_name: String,
    tick_hz: u32,
    version: u32,
    /// Frames of the match, where the file says so.
    ticks: Option<u64>,
    playable: bool,
}

fn is_packed_replay(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vrep"))
}

fn is_gzip_replay(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gz"))
}

fn read_replay_facts(path: &Path) -> Result<ReplayFacts, String> {
    if is_packed_replay(path) {
        let file = File::open(path).map_err(|e| format!("Failed to open replay: {e}"))?;
        return read_packed_facts(file);
    }
    let head = read_replay_head(path, is_gzip_replay(path))?;
    let (map_name, tick_hz, version, playable) = parse_replay_header_bytes(&head);
    Ok(ReplayFacts {
        map_name,
        tick_hz,
        version,
        ticks: None,
        playable,
    })
}

/// The directory at the start of a `.vrep` file (the game's
/// `sim::replay::archive`): the signature, the directory's length and SHA-256,
/// then the directory as JSON. The game checks the rest when it opens it.
fn read_packed_facts(mut file: impl Read) -> Result<ReplayFacts, String> {
    #[derive(serde::Deserialize)]
    struct Directory {
        map_name: String,
        version: u32,
        records: u64,
        interval: u32,
    }
    const MAX_DIRECTORY: usize = 1 << 20;
    let mut prefix = [0u8; 8 + 4 + 32];
    let damaged = |_| "This is not a complete .vrep replay.".to_string();
    file.read_exact(&mut prefix).map_err(damaged)?;
    if &prefix[..8] != b"VERAREP\x01" {
        return Err("This .vrep replay needs a newer launcher.".to_string());
    }
    let len = u32::from_le_bytes([prefix[8], prefix[9], prefix[10], prefix[11]]) as usize;
    if !(1..=MAX_DIRECTORY).contains(&len) {
        return Err("This .vrep replay is damaged.".to_string());
    }
    let mut data = vec![0u8; len];
    file.read_exact(&mut data).map_err(damaged)?;
    let directory: Directory =
        serde_json::from_slice(&data).map_err(|e| format!("This .vrep replay is damaged: {e}"))?;
    Ok(ReplayFacts {
        map_name: directory.map_name,
        // One interval is a minute.
        tick_hz: directory.interval / 60,
        version: directory.version,
        ticks: Some(directory.records),
        playable: true,
    })
}

fn read_replay_head(path: &Path, compressed: bool) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("Failed to open replay: {e}"))?;
    let mut buf = vec![0u8; 16 * 1024];
    let n = if compressed {
        let mut gz = GzDecoder::new(file);
        read_up_to(&mut gz, &mut buf)?
    } else {
        let mut f = file;
        read_up_to(&mut f, &mut buf)?
    };
    buf.truncate(n);
    Ok(String::from_utf8_lossy(&buf).to_string())
}

fn read_up_to<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<usize, String> {
    let mut total = 0;
    while total < buf.len() {
        match reader.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("Read error: {e}")),
        }
    }
    Ok(total)
}

fn parse_ticks_from_filename(filename: &str) -> Option<u64> {
    let idx = filename.find("tick")?;
    let rest = &filename[idx + 4..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u64>().ok()
    }
}

pub fn scan_local_replays(vera_bin: Option<&str>) -> LocalReplayCatalog {
    let primary_dir = vera_data_dir(vera_bin).join("replays");
    let scan_dirs = vec![primary_dir.clone(), app_data_dir().join("replays")];

    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut replays: Vec<LocalReplayEntry> = Vec::new();

    for dir in scan_dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(filename) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if filename.starts_with('.') {
                continue;
            }
            let lower = filename.to_ascii_lowercase();
            let compressed = lower.ends_with(".json.gz");
            if !compressed && !lower.ends_with(".json") && !is_packed_replay(&path) {
                continue;
            }
            let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !seen.insert(canon) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let facts = read_replay_facts(&path).unwrap_or_default();
            replays.push(LocalReplayEntry {
                filename: filename.to_string(),
                path: path.to_string_lossy().to_string(),
                map_name: if facts.map_name.is_empty() {
                    filename.to_string()
                } else {
                    facts.map_name
                },
                tick_hz: facts.tick_hz,
                version: facts.version,
                ticks_hint: facts.ticks.or_else(|| parse_ticks_from_filename(filename)),
                playable: facts.playable,
                compressed,
                size_bytes: meta.len(),
                modified_epoch_ms: modified_ms(&meta),
            });
        }
    }

    replays.sort_by_key(|a| std::cmp::Reverse(a.modified_epoch_ms));

    LocalReplayCatalog {
        replays_dir: primary_dir.to_string_lossy().to_string(),
        replays,
    }
}

fn find_matching_map_file(vera_bin: &str, map_name: &str) -> Option<PathBuf> {
    if map_name.is_empty() || map_name.contains(['/', '\\']) {
        return None;
    }
    let data_dir = vera_profile_dir(Some(vera_bin));
    let search_dirs = [
        data_dir.join("Maps"),
        data_dir.join("Maps").join("Random Maps"),
        data_dir.join("NetworkMaps"),
        app_data_dir().join("generated-maps"),
    ];
    for dir in search_dirs {
        let direct = dir.join(map_name);
        if direct.is_file() {
            return Some(direct);
        }
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                if entry
                    .file_name()
                    .to_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(map_name))
                {
                    let p = entry.path();
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

fn check_replay_format(recorded: u32, supported: Option<u32>) -> Result<(), String> {
    if let Some(expected) = supported.filter(|&v| v != 0 && recorded != 0 && v != recorded) {
        return Err(format!("REPLAY_FORMAT:{recorded}:{expected}"));
    }
    Ok(())
}

/// Launches `vera20k --replay <replay> --ra2-dir <ra2_dir>` with exact positional arguments.
pub fn launch_replay_managed(
    app: &AppHandle,
    running: &RunningEngine,
    vera_bin: &str,
    ra2_dir: &str,
    replay_path: &str,
    replay_version: Option<u32>,
) -> Result<LaunchResponse, String> {
    require_game_program(vera_bin)?;
    if !Path::new(ra2_dir).is_dir() {
        return Err(format!("RA2/YR game folder not found: {ra2_dir}"));
    }
    let src_path = Path::new(replay_path);
    if !src_path.is_file() {
        return Err(format!("Replay file not found: {replay_path}"));
    }

    let is_gz = is_gzip_replay(src_path);
    let facts = read_replay_facts(src_path)?;
    let (map_name, recorded) = (facts.map_name, facts.version);
    if !facts.playable {
        return Err(
            "This recording is a diagnostic-only replay (missing startup state) and cannot be opened in playback mode."
                .to_string(),
        );
    }

    // Cover files picked or dropped from outside the replay library too.
    check_replay_format(recorded, replay_version)?;
    let label = if map_name.is_empty() {
        src_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Replay")
            .to_string()
    } else {
        format!("Replay: {map_name}")
    };

    // Reserve engine slot atomically before decompressing/staging replay files.
    running.try_reserve(&label)?;

    // A .vrep file brings its own map.
    let matching_map = (!is_packed_replay(src_path))
        .then(|| find_matching_map_file(vera_bin, &map_name))
        .flatten();
    let already_beside = src_path
        .parent()
        .is_some_and(|p| !map_name.is_empty() && p.join(&map_name).is_file());

    let launcher_cfg = crate::config::load_config();
    let stage_res: Result<(PathBuf, PathBuf), String> =
        if is_gz || (matching_map.is_some() && !already_beside) {
            (|| {
                let runs_root = app_data_dir().join("runs");
                let dir = runs_root.join(format!("replay-{}", now_unix_ms()));
                fs::create_dir_all(&dir)
                    .map_err(|e| format!("Failed to create replay run dir: {e}"))?;
                prune_old_runs(&runs_root, "replay-", 5);
                let dest_json = dir.join("replay.json");
                if is_gz {
                    let src_file = File::open(src_path)
                        .map_err(|e| format!("Failed to open gzipped replay: {e}"))?;
                    let mut gz = GzDecoder::new(src_file);
                    let mut out_file = File::create(&dest_json)
                        .map_err(|e| format!("Failed to create decompressed replay: {e}"))?;
                    std::io::copy(&mut gz, &mut out_file)
                        .map_err(|e| format!("Failed to decompress replay: {e}"))?;
                } else {
                    fs::copy(src_path, &dest_json)
                        .map_err(|e| format!("Failed to stage replay file: {e}"))?;
                }
                if let Some(map_src) = matching_map {
                    let _ = fs::copy(&map_src, dir.join(&map_name));
                }
                Ok((dest_json, dir))
            })()
        } else {
            let dir = src_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| app_data_dir().join("runs"));
            Ok((src_path.to_path_buf(), dir))
        };

    let (target_json, run_dir) = match stage_res {
        Ok(pair) => pair,
        Err(e) => {
            running.cancel_reservation();
            return Err(e);
        }
    };

    let use_bundle = is_macos_app_bundle_exe(Path::new(vera_bin));
    let log_work_dir = if use_bundle {
        vera_data_dir(Some(vera_bin))
    } else {
        run_dir.clone()
    };
    let prev_log_sig = snapshot_engine_log(&log_work_dir);
    let launch_time = SystemTime::now();
    let hide_on_launch = launcher_cfg.hide_on_launch;
    let exited_gate = Arc::new(Mutex::new(false));

    let target_json_str = target_json.to_string_lossy().to_string();
    let mut cmd = Command::new(vera_bin);
    game_directory(&mut cmd, vera_bin, ra2_dir);
    launch_settings(&mut cmd, &launcher_cfg.player_name, &launcher_cfg.engine_settings);
    if !use_bundle {
        cmd.current_dir(&run_dir);
    }
    let mut child = match cmd
        .args(["--replay", &target_json_str, "--ra2-dir", ra2_dir])
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            running.cancel_reservation();
            return Err(format!("Failed to launch vera20k --replay: {e}"));
        }
    };

    let pid = child.id();
    let run_dir_str = run_dir.to_string_lossy().to_string();
    let started_state = EngineRunningState {
        pid,
        mode: "replay".to_string(),
        label: label.clone(),
        run_dir: run_dir_str.clone(),
        started_epoch_ms: now_unix_ms(),
    };

    running.activate(started_state.clone());

    let _ = app.emit("engine-started", &started_state);
    start_handoff_watcher(
        app.clone(),
        running.clone(),
        exited_gate.clone(),
        pid,
        log_work_dir,
        launch_time,
        prev_log_sig,
        hide_on_launch,
    );

    let app_clone = app.clone();
    let running_clone = running.clone();
    let run_dir_clone = run_dir_str.clone();
    std::thread::spawn(move || {
        let exit_code = match child.wait() {
            Ok(status) => status.code().unwrap_or(1),
            Err(_) => 1,
        };
        let was_stopped = running_clone.release_and_take_stopped(pid);
        if let Ok(mut exited) = exited_gate.lock() {
            *exited = true;
            restore_main_window(&app_clone);
        }
        let event = EngineExitEvent {
            pid,
            mode: "replay".to_string(),
            label,
            exit_code,
            result: if was_stopped {
                "cancelled".to_string()
            } else if exit_code == 0 {
                "quit".to_string()
            } else {
                "failed".to_string()
            },
            reason: if was_stopped || exit_code == 0 {
                None
            } else {
                Some(format!("Replay playback exited with status {exit_code}"))
            },
            failure: None,
            rules_parts: None,
            duration_seconds: 0.0,
            frames: 0,
            watch: true,
            can_return: false,
            log_tail: None,
            run_dir: run_dir_clone,
        };
        let _ = app_clone.emit("engine-exited", &event);
    });

    Ok(LaunchResponse {
        pid,
        run_dir: run_dir_str,
        spawn_ini_path: String::new(),
        command_preview: format!("\"{vera_bin}\" --replay \"{target_json_str}\" --ra2-dir \"{ra2_dir}\""),
        used_bundle_dir: false,
    })
}

/// Parses `vera20k --map-picture --markers <json>` into normalized percentage start-spot coordinates.
pub fn parse_markers_json(raw: &str) -> Vec<MapPreviewMarker> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let Some(area) = val.get("area").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    if area.len() < 4 {
        return Vec::new();
    }
    let ax = area[0].as_f64().unwrap_or(0.0);
    let ay = area[1].as_f64().unwrap_or(0.0);
    let aw = area[2].as_f64().unwrap_or(0.0);
    let ah = area[3].as_f64().unwrap_or(0.0);
    if aw <= 0.0 || ah <= 0.0 {
        return Vec::new();
    }

    let Some(list) = val.get("start_markers").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(list.len());
    for (idx, item) in list.iter().enumerate() {
        let Some(anchor) = item.get("anchor").and_then(|v| v.as_array()) else {
            continue;
        };
        if anchor.len() < 2 {
            continue;
        }
        let px = anchor[0].as_f64().unwrap_or(ax);
        let py = anchor[1].as_f64().unwrap_or(ay);
        let x = (((px - ax) / aw) * 100.0).clamp(2.0, 98.0);
        let y = (((py - ay) / ah) * 100.0).clamp(2.0, 98.0);
        let n = item
            .get("label")
            .and_then(|v| v.as_str())
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or((idx + 1) as u32);
        out.push(MapPreviewMarker { n, x, y });
    }
    out.sort_by_key(|m| m.n);
    out
}

fn load_cached_hd_preview(
    sha256: &str,
    png_path: &Path,
    thumb_path: &Path,
    markers_path: &Path,
    cached: bool,
    thumbnail_only: bool,
) -> Result<HdMapPreview, String> {
    let markers = fs::read_to_string(markers_path)
        .ok()
        .map(|s| parse_markers_json(&s))
        .unwrap_or_default();

    let thumb_url = ensure_cached_thumbnail(png_path, thumb_path)
        .ok()
        .map(|bytes| {
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            format!("data:image/png;base64,{b64}")
        });

    if thumbnail_only {
        if let Some(ref thumb) = thumb_url {
            return Ok(HdMapPreview {
                sha256: sha256.to_string(),
                data_url: thumb.clone(),
                thumb_data_url: Some(thumb.clone()),
                markers,
                cached,
            });
        }
    }

    let png_bytes =
        fs::read(png_path).map_err(|e| format!("Failed to read HD preview PNG: {e}"))?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
    let full_url = format!("data:image/png;base64,{b64}");
    Ok(HdMapPreview {
        sha256: sha256.to_string(),
        data_url: full_url,
        thumb_data_url: thumb_url,
        markers,
        cached,
    })
}

/// Renders (or loads from SHA-256 disk cache) an HD tactical map preview via `vera20k --map-picture`.
pub fn render_map_preview_blocking(
    vera_bin: &str,
    ra2_dir: &str,
    map_path: &str,
    max_width: u32,
    max_height: u32,
    thumbnail_only: bool,
) -> Result<HdMapPreview, String> {
    let cache_dir = app_data_dir().join("map-previews");
    let work_dir = app_data_dir().join("runs").join("map-pic");
    render_map_preview_in_dir(
        vera_bin,
        ra2_dir,
        map_path,
        max_width,
        max_height,
        thumbnail_only,
        &cache_dir,
        &work_dir,
    )
}

/// Inner testable implementation of `render_map_preview_blocking` using explicit cache and work directories.
#[allow(clippy::too_many_arguments)]
pub fn render_map_preview_in_dir(
    vera_bin: &str,
    ra2_dir: &str,
    map_path: &str,
    max_width: u32,
    max_height: u32,
    thumbnail_only: bool,
    cache_dir: &Path,
    work_dir: &Path,
) -> Result<HdMapPreview, String> {
    let exe_path = Path::new(vera_bin);
    require_game_program(vera_bin)?;
    if !Path::new(ra2_dir).is_dir() {
        return Err(format!("RA2/YR game folder not found: {ra2_dir}"));
    }
    let map_src = Path::new(map_path);
    if !map_src.is_file() {
        return Err(format!("Map file not found: {map_path}"));
    }

    let map_bytes = fs::read(map_src).map_err(|e| format!("Failed to read map file: {e}"))?;
    let sha256 = hex::encode(Sha256::digest(&map_bytes));

    let png_path = cache_dir.join(format!("{sha256}.png"));
    let thumb_path = cache_dir.join(format!("{sha256}.thumb.png"));
    let markers_path = cache_dir.join(format!("{sha256}.markers.json"));

    // Acquire MAP_PIC_LOCK before checking cache so a concurrent caller never reads a partial PNG/markers pair.
    let _guard = MAP_PIC_LOCK
        .lock()
        .map_err(|_| "Map preview lock poisoned".to_string())?;

    if png_path.is_file() {
        return load_cached_hd_preview(
            &sha256,
            &png_path,
            &thumb_path,
            &markers_path,
            true,
            thumbnail_only,
        );
    }

    fs::create_dir_all(cache_dir)
        .map_err(|e| format!("Failed to create map-previews cache dir: {e}"))?;

    let max_w = max_width.clamp(640, 2048);
    let max_h = max_height.clamp(480, 1536);
    let tmp_png = cache_dir.join(format!("{sha256}.png.tmp"));
    let tmp_markers = cache_dir.join(format!("{sha256}.markers.json.tmp"));
    let _ = fs::remove_file(&tmp_png);
    let _ = fs::remove_file(&tmp_markers);

    let tmp_png_str = tmp_png.to_string_lossy().to_string();
    let tmp_markers_str = tmp_markers.to_string_lossy().to_string();
    let max_size_arg = format!("{max_w}x{max_h}");

    let mut cmd = Command::new(vera_bin);
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    game_directory(&mut cmd, vera_bin, ra2_dir);
    if !is_macos_app_bundle_exe(exe_path) {
        fs::create_dir_all(work_dir)
            .map_err(|e| format!("Failed to create map-pic work dir: {e}"))?;
        cmd.current_dir(work_dir);
    }

    let out = cmd
        .args([
            "--no-mod",
            "--map-picture",
            map_path,
            "--sha256",
            &sha256,
            "--output",
            &tmp_png_str,
            "--area",
            "view",
            "--max-size",
            &max_size_arg,
            "--markers",
            &tmp_markers_str,
        ])
        .output()
        .map_err(|e| format!("Failed to run vera20k --map-picture: {e}"))?;

    if !out.status.success() || !tmp_png.is_file() {
        let _ = fs::remove_file(&tmp_png);
        let _ = fs::remove_file(&tmp_markers);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "vera20k --map-picture failed (exit {:?}): {}",
            out.status.code(),
            stderr.trim()
        ));
    }

    if tmp_markers.is_file() {
        let _ = fs::rename(&tmp_markers, &markers_path);
    }
    fs::rename(&tmp_png, &png_path)
        .map_err(|e| format!("Failed to finalize cached HD map preview: {e}"))?;

    load_cached_hd_preview(
        &sha256,
        &png_path,
        &thumb_path,
        &markers_path,
        false,
        thumbnail_only,
    )
}

/// Fast non-spawning batch preview lookup for Collection map cards:
/// 1. Cached launcher HD thumbnail (`map-previews/<sha256>.thumb.png` or `.png`)
/// 2. Existing VERA20k in-game HD cache (`MapPreviews/<gen>/<sha256>.png`)
/// 3. Built-in `[PreviewPack]` decoded directly from the map bytes (instant fallback)
pub fn inspect_map_card_previews_blocking(
    vera_bin: Option<&str>,
    map_paths: &[String],
) -> Vec<MapCardPreview> {
    let cache_dir = app_data_dir().join("map-previews");
    let vera_previews_dir = vera_profile_dir(vera_bin).join("MapPreviews");
    inspect_map_card_previews_in_dir(map_paths, &cache_dir, Some(&vera_previews_dir))
}

pub fn inspect_map_card_previews_in_dir(
    map_paths: &[String],
    cache_dir: &Path,
    vera_previews_dir: Option<&Path>,
) -> Vec<MapCardPreview> {
    let mut results = Vec::with_capacity(map_paths.len().min(32));
    for map_path in map_paths.iter().take(32) {
        let src = Path::new(map_path);
        let Ok(map_bytes) = fs::read(src) else {
            continue;
        };
        let sha256 = hex::encode(Sha256::digest(&map_bytes));
        let png_path = cache_dir.join(format!("{sha256}.png"));
        let thumb_path = cache_dir.join(format!("{sha256}.thumb.png"));
        let markers_path = cache_dir.join(format!("{sha256}.markers.json"));
        let markers = fs::read_to_string(&markers_path)
            .ok()
            .map(|s| parse_markers_json(&s))
            .unwrap_or_default();

        // 1. Launcher cached HD thumbnail or full HD PNG (atomic rename prevents partial reads)
        if thumb_path.is_file() {
            if let Ok(bytes) = fs::read(&thumb_path) {
                if !bytes.is_empty() {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    results.push(MapCardPreview {
                        path: map_path.clone(),
                        sha256,
                        kind: "hd".to_string(),
                        data_url: Some(format!("data:image/png;base64,{b64}")),
                        markers,
                    });
                    continue;
                }
            }
        }
        if png_path.is_file() {
            let bytes_res = ensure_cached_thumbnail(&png_path, &thumb_path)
                .or_else(|_| fs::read(&png_path).map_err(|e| e.to_string()));
            if let Ok(bytes) = bytes_res {
                if !bytes.is_empty() {
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    results.push(MapCardPreview {
                        path: map_path.clone(),
                        sha256,
                        kind: "hd".to_string(),
                        data_url: Some(format!("data:image/png;base64,{b64}")),
                        markers,
                    });
                    continue;
                }
            }
        }

        // 2. Existing VERA20k in-game HD MapPreviews cache (stored under separate .vera-thumb.png)
        if let Some(vp_dir) = vera_previews_dir {
            if let Some(vera_png) = find_vera_engine_cached_preview(vp_dir, &sha256) {
                let vera_thumb = cache_dir.join(format!("{sha256}.vera-thumb.png"));
                let bytes_res = ensure_cached_thumbnail(&vera_png, &vera_thumb)
                    .or_else(|_| fs::read(&vera_png).map_err(|e| e.to_string()));
                if let Ok(bytes) = bytes_res {
                    if !bytes.is_empty() {
                        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                        results.push(MapCardPreview {
                            path: map_path.clone(),
                            sha256,
                            kind: "hd".to_string(),
                            data_url: Some(format!("data:image/png;base64,{b64}")),
                            markers,
                        });
                        continue;
                    }
                }
            }
        }

        // 3. Instant fallback: decode map's built-in [PreviewPack]
        if let Some(pack_png) = decode_map_preview_pack_png(&map_bytes) {
            let b64 = base64::engine::general_purpose::STANDARD.encode(&pack_png);
            results.push(MapCardPreview {
                path: map_path.clone(),
                sha256,
                kind: "preview-pack".to_string(),
                data_url: Some(format!("data:image/png;base64,{b64}")),
                markers: Vec::new(),
            });
            continue;
        }

        results.push(MapCardPreview {
            path: map_path.clone(),
            sha256,
            kind: "none".to_string(),
            data_url: None,
            markers: Vec::new(),
        });
    }
    results
}

fn collect_cached_png_shas(dir: &Path, out: &mut HashSet<String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(|s| s.to_string()) else {
            continue;
        };
        // Exact "<64-hex>.png" (excludes ".thumb.png" / ".tmp")
        if let Some(stem) = name.strip_suffix(".png") {
            if stem.len() == 64 && stem.bytes().all(|b| b.is_ascii_hexdigit()) {
                out.insert(stem.to_ascii_lowercase());
            }
        }
    }
}

/// Returns the subset of `map_paths` that already have an HD preview PNG cached on disk.
pub fn get_cached_map_preview_paths_blocking(
    vera_bin: Option<&str>,
    map_paths: &[String],
) -> Vec<String> {
    let cache_dir = app_data_dir().join("map-previews");
    let vera_previews_dir = vera_profile_dir(vera_bin).join("MapPreviews");
    get_cached_map_preview_paths_in_dir(map_paths, &cache_dir, Some(&vera_previews_dir))
}

pub fn get_cached_map_preview_paths_in_dir(
    map_paths: &[String],
    cache_dir: &Path,
    vera_previews_dir: Option<&Path>,
) -> Vec<String> {
    let mut cached_shas = HashSet::new();
    collect_cached_png_shas(cache_dir, &mut cached_shas);
    if let Some(vp_dir) = vera_previews_dir {
        collect_cached_png_shas(vp_dir, &mut cached_shas);
        if let Ok(entries) = fs::read_dir(vp_dir) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    collect_cached_png_shas(&entry.path(), &mut cached_shas);
                }
            }
        }
    }
    if cached_shas.is_empty() {
        return Vec::new();
    }

    let mut matched = Vec::new();
    for map_path in map_paths {
        let Ok(bytes) = fs::read(map_path) else {
            continue;
        };
        let sha = hex::encode(Sha256::digest(&bytes));
        if cached_shas.contains(&sha) {
            matched.push(map_path.clone());
        }
    }
    matched
}

fn sanitize_single_filename_stem(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Filename cannot be empty.".to_string());
    }
    if trimmed.len() > 100 {
        return Err("Filename is too long (max 100 characters).".to_string());
    }
    if trimmed.starts_with('.') {
        return Err("Filename cannot start with a dot.".to_string());
    }
    if trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.chars().any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err("Filename contains invalid path or special characters.".to_string());
    }
    Ok(trimmed.to_string())
}

fn replay_allowed_dirs(vera_bin: Option<&str>) -> Vec<PathBuf> {
    vec![
        vera_data_dir(vera_bin).join("replays"),
        app_data_dir().join("replays"),
    ]
}

fn validate_replay_path_in_dirs(
    replay_path: &Path,
    allowed_dirs: &[PathBuf],
) -> Result<(PathBuf, &'static str), String> {
    if !replay_path.is_file() {
        return Err(format!("Replay file not found: {}", replay_path.display()));
    }
    let canon_file = fs::canonicalize(replay_path)
        .map_err(|e| format!("Failed to resolve replay path: {e}"))?;
    let fname = canon_file
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "Invalid replay filename.".to_string())?;
    let lower = fname.to_ascii_lowercase();
    let suffix: &'static str = if lower.ends_with(".json.gz") {
        ".json.gz"
    } else if lower.ends_with(".json") {
        ".json"
    } else if lower.ends_with(".vrep") {
        ".vrep"
    } else {
        return Err("Only .vrep, .json and .json.gz replay files may be modified.".to_string());
    };

    let inside = allowed_dirs.iter().any(|dir| {
        fs::canonicalize(dir)
            .ok()
            .is_some_and(|canon_dir| canon_file.starts_with(&canon_dir))
    });
    if !inside {
        return Err("Refusing to modify replay outside VERA20k replay directories.".to_string());
    }
    Ok((canon_file, suffix))
}

fn import_map_files_into_dir(
    src_paths: &[String],
    dest_dir: &Path,
) -> Result<Vec<LocalMapEntry>, String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed to create Maps directory: {e}"))?;
    let mut imported: Vec<LocalMapEntry> = Vec::new();
    for raw in src_paths {
        let src = Path::new(raw.trim());
        if !src.is_file() || !is_map_ext(src) {
            continue;
        }
        let Some(orig_name) = src.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let ext = src.extension().and_then(|s| s.to_str()).unwrap_or("map");
        let stem = src
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("imported");
        let safe_stem = stem
            .chars()
            .map(|c| {
                if c.is_control()
                    || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                {
                    '_'
                } else {
                    c
                }
            })
            .collect::<String>();
        let cleaned_stem = safe_stem.trim().trim_start_matches('.').trim();
        let safe_stem = if cleaned_stem.is_empty() {
            "imported".to_string()
        } else {
            cleaned_stem.to_string()
        };

        let mut dest = dest_dir.join(format!("{safe_stem}.{ext}"));
        let src_canon = fs::canonicalize(src).ok();
        let mut idx = 2u32;
        while dest.exists() {
            if let (Some(sc), Ok(dc)) = (&src_canon, fs::canonicalize(&dest)) {
                if sc == &dc {
                    break;
                }
            }
            dest = dest_dir.join(format!("{safe_stem}-{idx}.{ext}"));
            idx += 1;
        }

        if src_canon.as_deref() != fs::canonicalize(&dest).ok().as_deref() {
            fs::copy(src, &dest)
                .map_err(|e| format!("Failed to import map {orig_name}: {e}"))?;
        }
        let meta =
            fs::metadata(&dest).map_err(|e| format!("Failed to inspect imported map: {e}"))?;
        let fname = dest
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(orig_name)
            .to_string();
        let parsed = File::open(&dest)
            .map(|f| parse_map_ini_meta_full(f, &fname))
            .unwrap_or_else(|_| ParsedMapIniMeta {
                dimensions: None,
                author: None,
                name: clean_fallback_name(&fname),
                theater: "Temperate".to_string(),
                max_players: DEFAULT_UNKNOWN_PLAYER_CAPACITY,
                quick_match_eligible: false,
            });
        imported.push(LocalMapEntry {
            dimensions: parsed.dimensions,
            author: parsed.author,
            name: parsed.name,
            filename: fname,
            path: dest.to_string_lossy().to_string(),
            theater: parsed.theater,
            max_players: parsed.max_players,
            size_bytes: meta.len(),
            modified_epoch_ms: modified_ms(&meta),
            source: "vera-maps".to_string(),
            quick_match_eligible: parsed.quick_match_eligible,
        });
    }
    if imported.is_empty() {
        return Err("No valid .map, .mpr, or .yrm files were found to import.".to_string());
    }
    Ok(imported)
}

pub fn import_map_files(
    vera_bin: Option<&str>,
    src_paths: &[String],
) -> Result<Vec<LocalMapEntry>, String> {
    let dest_dir = vera_profile_dir(vera_bin).join("Maps");
    import_map_files_into_dir(src_paths, &dest_dir)
}

fn rename_replay_in_dirs(
    replay_path: &Path,
    new_name: &str,
    allowed_dirs: &[PathBuf],
) -> Result<String, String> {
    let (canon_file, suffix) = validate_replay_path_in_dirs(replay_path, allowed_dirs)?;
    let trimmed = new_name.trim();
    let stripped = if trimmed.to_ascii_lowercase().ends_with(suffix) {
        &trimmed[..trimmed.len() - suffix.len()]
    } else {
        trimmed
    };
    let clean_stem = sanitize_single_filename_stem(stripped)?;
    let parent = canon_file
        .parent()
        .ok_or_else(|| "Replay path has no parent folder.".to_string())?;
    let target = parent.join(format!("{clean_stem}{suffix}"));
    if target == canon_file {
        return Ok(canon_file.to_string_lossy().to_string());
    }
    if target.exists() {
        return Err(format!("A replay named {clean_stem}{suffix} already exists."));
    }
    fs::rename(&canon_file, &target).map_err(|e| format!("Failed to rename replay: {e}"))?;
    Ok(target.to_string_lossy().to_string())
}

pub fn rename_replay_file(
    vera_bin: Option<&str>,
    replay_path: &str,
    new_name: &str,
) -> Result<String, String> {
    let allowed = replay_allowed_dirs(vera_bin);
    rename_replay_in_dirs(Path::new(replay_path), new_name, &allowed)
}

fn delete_replay_in_dirs(replay_path: &Path, allowed_dirs: &[PathBuf]) -> Result<(), String> {
    let (canon_file, _suffix) = validate_replay_path_in_dirs(replay_path, allowed_dirs)?;
    fs::remove_file(&canon_file).map_err(|e| format!("Failed to delete replay: {e}"))
}

pub fn delete_replay_file(vera_bin: Option<&str>, replay_path: &str) -> Result<(), String> {
    let allowed = replay_allowed_dirs(vera_bin);
    delete_replay_in_dirs(Path::new(replay_path), &allowed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn parses_map_ini_header_name_theater_and_players() {
        let sample = "\
[Basic]
Name=Arctic Circle 8P
MaxPlayer=8

[Map]
Theater=SNOW

[Waypoints]
0=1001
1=2002
";
        let (name, theater, players) = parse_map_ini_meta(sample.as_bytes(), "fallback");
        assert_eq!(name, "Arctic Circle 8P");
        assert_eq!(theater, "Snow");
        assert_eq!(players, 8);
    }

    #[test]
    fn parses_map_ini_falls_back_to_waypoints_when_maxplayer_absent() {
        let sample = "\
[Basic]
Name=Four Corners

[Map]
Theater=URBAN

[Waypoints]
0=1001
1=2002
2=3003
3=4004
90=9999
";
        let (name, theater, players) = parse_map_ini_meta(sample.as_bytes(), "fallback");
        assert_eq!(name, "Four Corners");
        assert_eq!(theater, "Urban");
        assert_eq!(players, 4);
    }

    #[test]
    fn parses_large_map_ini_when_basic_and_waypoints_appear_past_line_3000() {
        let mut sample = String::from("[PreviewPack]\n");
        for i in 1..=12_000 {
            sample.push_str(&format!("{i}=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n"));
        }
        sample.push_str(
            "\
[Basic]
Name=(Kecodon)(Evilneon)(rm0)(MCP) shitpostXL
MaxPlayer=5
Official=no

[Map]
Theater=TEMPERATE

[Waypoints]
0=195048
1=78241
2=207068
3=247100
4=229088
9=235072
",
        );
        let (name, theater, players) = parse_map_ini_meta(sample.as_bytes(), "fallback");
        assert_eq!(name, "(Kecodon)(Evilneon)(rm0)(MCP) shitpostXL");
        assert_eq!(theater, "Temperate");
        assert_eq!(players, 5);
    }

    #[test]
    fn parses_map_ini_uses_higher_of_declared_maxplayer_and_authored_start_waypoints() {
        let sample = "\
[Basic]
Name=Five Spawns Lying As 2P
MaxPlayer=2

[Map]
Theater=DESERT

[Waypoints]
0=1001
1=2002
2=3003
3=4004
4=5005
5=-1
";
        let (name, theater, players) = parse_map_ini_meta(sample.as_bytes(), "fallback");
        assert_eq!(name, "Five Spawns Lying As 2P");
        assert_eq!(theater, "Desert");
        assert_eq!(players, 5);
    }

    #[test]
    fn excludes_singleplayer_coop_and_empty_corrupt_maps_from_quick_match() {
        // 1. Campaign/single-player fixture with 2 low waypoints (like zdepth.map / SOV01UMD.MAP)
        let campaign = "\
[Basic]
Name=ZDepth Occlusion Fixture
Player=Americans
MultiplayerOnly=no

[Map]
Theater=TEMPERATE

[Waypoints]
0=1001
1=2002
";
        let c_meta = parse_map_ini_meta_full(campaign.as_bytes(), "zdepth");
        assert_eq!(c_meta.max_players, 2);
        assert!(!c_meta.quick_match_eligible);

        // 2. Single-player MaxPlayer=1 / 1 waypoint
        let sp = "[Basic]\nName=Solo\nMaxPlayer=1\n[Waypoints]\n0=1001\n";
        let sp_meta = parse_map_ini_meta_full(sp.as_bytes(), "solo");
        assert_eq!(sp_meta.max_players, 1);
        assert!(!sp_meta.quick_match_eligible);

        // 3. 2P Co-op-only map
        let coop = "[Basic]\nName=Co-op Mission\nMaxPlayer=2\nGameMode=cooperative\n[Waypoints]\n0=1001\n1=2002\n";
        let coop_meta = parse_map_ini_meta_full(coop.as_bytes(), "coop");
        assert_eq!(coop_meta.max_players, 2);
        assert!(!coop_meta.quick_match_eligible);

        // 4. Empty / corrupt map falls back to 8 (not 2) and is not QM-eligible
        let empty_meta = parse_map_ini_meta_full(&b""[..], "broken");
        assert_eq!(empty_meta.max_players, 8);
        assert!(!empty_meta.quick_match_eligible);

        // 5. Genuine 2P Battle/Ladder map IS QM-eligible
        let duel = "\u{feff}[Basic] ; header comment\nName=[2] Ancient Dune\nMaxPlayer=2\nGameMode=Battle,RA2 Ladder Maps\n[Map]\nTheater=DESERT\n[Waypoints] ; starts\n0=1001 ; p1\n1=2002\n00=9999\n2=0\n3=abc\n";
        let duel_meta = parse_map_ini_meta_full(duel.as_bytes(), "fallback");
        assert_eq!(duel_meta.name, "[2] Ancient Dune");
        assert_eq!(duel_meta.theater, "Desert");
        assert_eq!(duel_meta.max_players, 2);
        assert!(duel_meta.quick_match_eligible);

        // 6. FinalAlert2 2P ladder maps that emit MultiplayerOnly=no alongside explicit Battle GameMode (and no Player=) remain QM-eligible,
        // while MultiplayerOnly=no with no GameMode is still excluded.
        let fa2_duel = "[Basic]\nName=[2] Morningtide\nMaxPlayer=2\nGameMode=Battle,RA2 Ladder Maps\nMultiplayerOnly=no\n[Waypoints]\n0=1001\n1=2002\n";
        let fa2_meta = parse_map_ini_meta_full(fa2_duel.as_bytes(), "morningtide");
        assert_eq!(fa2_meta.max_players, 2);
        assert!(fa2_meta.quick_match_eligible);

        let no_mode_sp = "[Basic]\nName=Mission Stub\nMaxPlayer=2\nMultiplayerOnly=no\n[Waypoints]\n0=1001\n1=2002\n";
        let no_mode_meta = parse_map_ini_meta_full(no_mode_sp.as_bytes(), "stub");
        assert_eq!(no_mode_meta.max_players, 2);
        assert!(!no_mode_meta.quick_match_eligible);

        // 7. MaxPlayer=2 with 0 or 1 start waypoints, or [RandomMap] NumPlayers=2 stub without waypoints,
        // cannot enter Quick Match (engine requires 2 authored start waypoints).
        let zero_wp = "[Basic]\nName=No Spawns\nMaxPlayer=2\nGameMode=standard\n";
        let zero_wp_meta = parse_map_ini_meta_full(zero_wp.as_bytes(), "zero_wp");
        assert_eq!(zero_wp_meta.max_players, 2);
        assert!(!zero_wp_meta.quick_match_eligible);

        let one_wp = "[Basic]\nName=One Spawn\nMaxPlayer=2\nGameMode=standard\n[Waypoints]\n0=1001\n";
        let one_wp_meta = parse_map_ini_meta_full(one_wp.as_bytes(), "one_wp");
        assert_eq!(one_wp_meta.max_players, 2);
        assert!(!one_wp_meta.quick_match_eligible);

        let rmg_2p = "[Basic]\nName=RMG 2P Stub\nGameMode=standard\n[RandomMap]\nNumPlayers=2\n";
        let rmg_2p_meta = parse_map_ini_meta_full(rmg_2p.as_bytes(), "rmg2p");
        assert_eq!(rmg_2p_meta.max_players, 2);
        assert!(!rmg_2p_meta.quick_match_eligible);

        // 8. Loose 2-waypoint map with mode player-range bound MinPlayers=2 / MaxPlayers=8
        // keeps 2P capacity and remains Quick Match eligible.
        let range_bound = "[Basic]\nName=Loose Duel\nMinPlayers=2\nMaxPlayers=8\nGameMode=YR Ladder Maps\n[Waypoints]\n0=1001\n1=2002\n";
        let range_meta = parse_map_ini_meta_full(range_bound.as_bytes(), "loose_duel");
        assert_eq!(range_meta.max_players, 2);
        assert!(range_meta.quick_match_eligible);

        // 9. YR Ladder and spaced Free for All modes remain Quick Match eligible.
        for mode in ["YR Ladder", "YR Ladder Maps", "Free for All"] {
            let sample = format!("[Basic]\nName=Mode Check\nMaxPlayer=2\nGameMode={mode}\n[Waypoints]\n0=1001\n1=2002\n");
            let parsed = parse_map_ini_meta_full(sample.as_bytes(), "mode_check");
            assert!(parsed.quick_match_eligible, "expected mode {mode} to be QM-eligible");
        }
    }

    #[test]
    fn handles_randommap_after_empty_waypoints_duplicate_sections_and_maxplayers_order() {
        // [RandomMap] after empty [Waypoints] must not be skipped
        let rmg = "[Basic]\nName=Generated 6P\n[Map]\nTheater=SNOW\n[Waypoints]\n98=1234\n[RandomMap]\nNumPlayers=6\n";
        assert_eq!(parse_map_ini_meta(rmg.as_bytes(), "rmg").2, 6);

        // MaxPlayers=21 before MaxPlayer=8 must NOT downgrade to 8
        let ext_first = "[Basic]\nName=High Ice\nMaxPlayers=21\nMaxPlayer=8\n[Map]\nTheater=SNOW\n";
        let ext_second = "[Basic]\nName=High Ice\nMaxPlayer=8\nMaxPlayers=21\n[Map]\nTheater=SNOW\n";
        assert_eq!(parse_map_ini_meta(ext_first.as_bytes(), "hi").2, 21);
        assert_eq!(parse_map_ini_meta(ext_second.as_bytes(), "hi").2, 21);

        // Duplicate [Basic] override section still gets read
        let dup = "[Basic]\nName=First\n[Map]\nTheater=URBAN\n[Waypoints]\n0=1001\n1=2002\n[Basic]\nMaxPlayer=4\n";
        assert_eq!(parse_map_ini_meta(dup.as_bytes(), "dup").2, 4);
    }

    #[test]
    fn replay_format_is_checked_only_when_both_versions_are_known() {
        assert_eq!(check_replay_format(6, None), Ok(()));
        assert_eq!(check_replay_format(0, Some(7)), Ok(()));
        assert_eq!(check_replay_format(7, Some(7)), Ok(()));
        assert_eq!(
            check_replay_format(6, Some(7)),
            Err("REPLAY_FORMAT:6:7".into())
        );
    }

    #[test]
    fn distinguishes_playable_and_diagnostic_replays_including_gzip() {
        let dir = std::env::temp_dir().join(format!(
            "vera_launcher_replay_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);

        let playable_path = dir.join("replay_tick7412_1796468641.json");
        fs::write(
            &playable_path,
            r#"{"header":{"version":6,"tick_hz":45,"map_name":"2_Arabian_Oasis.map"},"startup":{"mode":"skirmish"},"ticks":[]}"#,
        )
        .unwrap();
        let head = read_replay_head(&playable_path, false).unwrap();
        let (map, hz, ver, playable) = parse_replay_header_bytes(&head);
        assert_eq!(map, "2_Arabian_Oasis.map");
        assert_eq!(hz, 45);
        assert_eq!(ver, 6);
        assert!(playable);
        assert_eq!(parse_ticks_from_filename("replay_tick7412_1796468641.json"), Some(7412));

        let diag_gz_path = dir.join("replay_tick737_1796293151.json.gz");
        {
            let f = File::create(&diag_gz_path).unwrap();
            let mut enc = GzEncoder::new(f, Compression::default());
            enc.write_all(
                br#"{"header":{"version":6,"tick_hz":45,"map_name":"SOV01UMD.MAP"},"ticks":[]}"#,
            )
            .unwrap();
            enc.finish().unwrap();
        }
        let gz_head = read_replay_head(&diag_gz_path, true).unwrap();
        let (gmap, ghz, gver, gplayable) = parse_replay_header_bytes(&gz_head);
        assert_eq!(gmap, "SOV01UMD.MAP");
        assert_eq!(ghz, 45);
        assert_eq!(gver, 6);
        assert!(!gplayable);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_the_directory_of_a_packed_replay() {
        let directory = br#"{"map_name":"Maps\\Custom\\delta.map","version":9,"mode":"Skirmish","layout":1,"records":2700,"interval":900,"journal":{},"map":{},"minutes":[]}"#;
        let pack = |signature: &[u8; 8], length: u32| {
            let mut bytes = signature.to_vec();
            bytes.extend_from_slice(&length.to_le_bytes());
            bytes.extend_from_slice(&[0; 32]);
            bytes.extend_from_slice(directory);
            bytes.extend_from_slice(b"compressed blocks");
            bytes
        };
        let length = directory.len() as u32;
        let file = pack(b"VERAREP\x01", length);
        assert_eq!(
            read_packed_facts(file.as_slice()),
            Ok(ReplayFacts {
                map_name: r"Maps\Custom\delta.map".into(),
                tick_hz: 15,
                version: 9,
                ticks: Some(2700),
                playable: true,
            })
        );
        assert!(read_packed_facts(&file[..60]).is_err());
        assert!(read_packed_facts(pack(b"VERAREP\x02", length).as_slice()).is_err());
        assert!(read_packed_facts(pack(b"VERAREP\x01", u32::MAX).as_slice()).is_err());
        assert!(read_packed_facts(pack(b"VERAREP\x01", length - 1).as_slice()).is_err());
    }

    #[test]
    fn parses_vera_map_picture_markers_into_percent_coords() {
        let sample = r#"{
            "area": [-4530, 2475, 9060, 2235],
            "factor": 6,
            "start_markers": [
                {"anchor": [0, 3592.5], "label": "2"},
                {"anchor": [-3990, 2970], "label": "1"}
            ]
        }"#;
        let markers = parse_markers_json(sample);
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].n, 1);
        assert!((markers[0].x - 5.96).abs() < 0.1);
        assert!((markers[0].y - 22.15).abs() < 0.1);
        assert_eq!(markers[1].n, 2);
        assert!((markers[1].x - 50.0).abs() < 0.05);
        assert!((markers[1].y - 50.0).abs() < 0.05);
    }

    struct TempDirGuard(PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    impl std::ops::Deref for TempDirGuard {
        type Target = Path;
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
    impl AsRef<Path> for TempDirGuard {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    fn make_catalog_temp_dir(name: &str) -> TempDirGuard {
        let dir = std::env::temp_dir().join(format!(
            "vera20k_catalog_test_{}_{}",
            std::process::id(),
            name
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        TempDirGuard(dir)
    }

    #[test]
    fn scan_local_maps_reads_battlefield_dimensions_and_author() {
        let map = b"[Basic]\nAuthor=River\n[Preview]\nSize=0,0,50,50\n[Map]\nSize=0, 0, 446, 437 ; cells\n";
        let parsed = parse_map_ini_meta_full(&map[..], "Island");
        assert_eq!(parsed.dimensions, Some([446, 437]));
        assert_eq!(parsed.author.as_deref(), Some("River"));
        for size in ["0,0,0,4", "0,0,9", "0,0,-1,88", "0,0,1,70000"] {
            let text = format!("[Map]\nSize={size}");
            assert_eq!(
                parse_map_ini_meta_full(text.as_bytes(), "test").dimensions,
                None
            );
        }
    }

    #[test]
    fn scan_local_maps_in_targets_dedupes_ignores_hidden_and_sorts_generated_first() {
        let root = make_catalog_temp_dir("scan_maps");
        let gen_dir = root.join("gen");
        let maps_dir = root.join("maps");
        fs::create_dir_all(&gen_dir).unwrap();
        fs::create_dir_all(&maps_dir).unwrap();

        fs::write(
            gen_dir.join("z_random.map"),
            "[Basic]\nName=Zebra Random\nMaxPlayer=4\n[Map]\nTheater=SNOW\n",
        )
        .unwrap();
        fs::write(
            maps_dir.join("a_map.map"),
            "[Basic]\nName=Alpha Map\nMaxPlayer=2\n[Map]\nTheater=URBAN\n",
        )
        .unwrap();
        fs::write(
            maps_dir.join(".hidden.map"),
            "[Basic]\nName=Hidden\nMaxPlayer=2\n",
        )
        .unwrap();
        fs::write(maps_dir.join("notes.txt"), "ignore me").unwrap();

        let catalog = scan_local_maps_in_targets(vec![
            (gen_dir.clone(), "generated"),
            (maps_dir.clone(), "vera-maps"),
            (maps_dir.clone(), "custom"), // duplicate dir should be deduped
        ]);

        assert_eq!(catalog.maps.len(), 2);
        assert_eq!(catalog.maps[0].name, "Zebra Random");
        assert_eq!(catalog.maps[0].source, "generated");
        assert!(!catalog.maps[0].quick_match_eligible);
        assert_eq!(catalog.maps[1].name, "Alpha Map");
        assert_eq!(catalog.maps[1].source, "vera-maps");
        assert!(!catalog.maps[1].quick_match_eligible); // missing start waypoints

        // Verify source-level Quick Match eligibility across generated, network-maps, vera-maps, and retail-loose
        let net_dir = root.join("net");
        let retail_dir = root.join("retail");
        fs::create_dir_all(&net_dir).unwrap();
        fs::create_dir_all(&retail_dir).unwrap();
        let valid_2p = "[Basic]\nName=Duel Check\nMaxPlayer=2\nGameMode=standard\n[Map]\nTheater=DESERT\n[Waypoints]\n0=1001\n1=2002\n";
        fs::write(gen_dir.join("gen_2p.map"), valid_2p).unwrap();
        fs::write(net_dir.join("net_2p.map"), valid_2p).unwrap();
        fs::write(maps_dir.join("vera_2p.map"), valid_2p).unwrap();
        fs::write(retail_dir.join("retail_2p.map"), valid_2p).unwrap();

        let multi = scan_local_maps_in_targets(vec![
            (gen_dir.clone(), "generated"),
            (net_dir.clone(), "network-maps"),
            (maps_dir.clone(), "vera-maps"),
            (retail_dir.clone(), "retail-loose"),
        ]);
        let qm_by_file = |fname: &str| {
            multi
                .maps
                .iter()
                .find(|m| m.filename == fname)
                .expect("expected map entry")
                .quick_match_eligible
        };
        assert!(!qm_by_file("gen_2p.map"));
        assert!(!qm_by_file("net_2p.map"));
        assert!(qm_by_file("vera_2p.map"));
        assert!(qm_by_file("retail_2p.map"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_local_maps_walks_packs_only_in_map_roots_and_keeps_each_path() {
        let root = make_catalog_temp_dir("map_packs");
        for name in [
            "Maps/Arena.map",
            "Maps/Pack A/Arena.map",
            "Maps/Pack B/Two/arena.MPR",
            "Maps/Random Maps/random.map",
            "Maps/.hidden/hidden.map",
            "Maps/Pack B/notes.txt",
            "Other/中文/ice.YRM",
            "Retail/Campaign/mission.map",
        ] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "[Basic]\nName=Arena\n[Map]\nTheater=SNOW\n").unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(root.join("Maps"), root.join("Maps/Pack A/loop")).unwrap();
            symlink(root.join("Retail"), root.join("Maps/escape")).unwrap();
        }
        let catalog = scan_local_maps_in_targets(vec![
            (root.join("Maps"), "vera-maps"),
            (root.join("Maps/Pack A"), "custom"),
            (root.join("Other"), "custom"),
            (root.join("Retail"), "retail-loose"),
        ]);
        assert_eq!(catalog.maps.len(), 5);
        for (i, name) in [
            "Maps/Arena.map",
            "Maps/Pack A/Arena.map",
            "Maps/Pack B/Two/arena.MPR",
            "Maps/Random Maps/random.map",
            "Other/中文/ice.YRM",
        ]
        .iter()
        .enumerate()
        {
            let map = &catalog.maps[i];
            assert_eq!(Path::new(&map.path), root.join(name));
            assert_eq!(map.source, if i == 4 { "custom" } else { "vera-maps" });
        }
    }

    #[test]
    fn install_mod_uses_the_game_importer_and_preserves_existing_content() {
        let root = make_catalog_temp_dir("import_mod");
        let mods = root.join("Mods");
        let source = root.join("Winter Ops");
        fs::create_dir_all(&source).unwrap();
        let manifest = "[Mod]\nName=Winter\nVersion=2\nAbout=Snow\n[Extensions]\nAres=yes\n[Files]\nName=other\n";
        fs::write(source.join("mod.ini"), manifest).unwrap();
        fs::write(source.join("rulesmd.ini"), "[General]\n").unwrap();
        let first = install_mod(&mods, &source).unwrap();
        assert_eq!(install_mod(&mods, &mods.join(&first)).unwrap(), first);
        assert!(install_mod(&mods, &root).is_err());
        let second = install_mod(&mods, &source).unwrap();
        assert_ne!(first, second);
        let catalog = scan_local_mods_in_dir(&mods);
        assert_eq!(catalog.mods.len(), 2);
        assert!(catalog.mods.iter().all(|m| m.title == "Winter"
            && m.version == "2" && m.description == "Snow" && m.requires_ares));
        assert!(source.join("mod.ini").exists());
        assert_eq!(fs::read_to_string(mods.join(first).join("mod.ini")).unwrap(), manifest);
    }

    #[test]
    fn scan_local_mods_in_dir_parses_mod_ini_and_handles_missing_dir() {
        let root = make_catalog_temp_dir("scan_mods");
        let missing = root.join("does_not_exist");
        let empty_cat = scan_local_mods_in_dir(&missing);
        assert!(!empty_cat.available);
        assert!(empty_cat.mods.is_empty());

        let mods_dir = root.join("Mods");
        fs::create_dir_all(mods_dir.join("mo336")).unwrap();
        fs::create_dir_all(mods_dir.join("plain_mod")).unwrap();
        fs::create_dir_all(mods_dir.join(".hidden_mod")).unwrap();
        fs::write(
            mods_dir.join("mo336").join("mod.ini"),
            "[Mod]\nTitle=Mental Omega\nVersion=3.3.6\nDescription=Tactical mod\nRequiresAres=yes\n",
        )
        .unwrap();

        let cat = scan_local_mods_in_dir(&mods_dir);
        assert!(cat.available);
        assert_eq!(cat.mods.len(), 2);
        assert_eq!(cat.mods[0].folder, "mo336");
        assert_eq!(cat.mods[0].title, "Mental Omega");
        assert_eq!(cat.mods[0].version, "3.3.6");
        assert_eq!(cat.mods[0].description, "Tactical mod");
        assert!(cat.mods[0].requires_ares);
        assert_eq!(cat.mods[1].folder, "plain_mod");
        assert_eq!(cat.mods[1].title, "plain_mod");
        assert!(!cat.mods[1].requires_ares);

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn render_map_preview_caches_atomically_passes_no_mod_and_cleans_tmp_on_failure() {
        use std::os::unix::fs::PermissionsExt;

        let root = make_catalog_temp_dir("map_preview_atomic");
        let ra2_dir = root.join("ra2");
        let cache_dir = root.join("cache");
        let work_dir = root.join("work");
        fs::create_dir_all(&ra2_dir).unwrap();
        let map_file = root.join("sample.map");
        fs::write(&map_file, "[Basic]\nName=Sample\nMaxPlayer=2\n").unwrap();

        // 1) Failing binary writes partial .tmp files then exits 1 -> must leave zero cached or .tmp files.
        let fail_bin = root.join("fake_fail_mappic.sh");
        fs::write(
            &fail_bin,
            r#"#!/bin/sh
out=""
markers=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --output) out="$2"; shift 2 ;;
    --markers) markers="$2"; shift 2 ;;
    *) shift ;;
  esac
done
printf 'PARTIAL' > "$out"
printf '{bad' > "$markers"
echo "simulated failure" >&2
exit 1
"#,
        )
        .unwrap();
        fs::set_permissions(&fail_bin, fs::Permissions::from_mode(0o755)).unwrap();

        let err = render_map_preview_in_dir(
            fail_bin.to_str().unwrap(),
            ra2_dir.to_str().unwrap(),
            map_file.to_str().unwrap(),
            1600,
            1200,
            false,
            &cache_dir,
            &work_dir,
        )
        .unwrap_err();
        assert!(err.contains("simulated failure"));
        let remaining: Vec<_> = fs::read_dir(&cache_dir).unwrap().flatten().collect();
        assert!(
            remaining.is_empty(),
            "cache dir should have zero leftover .tmp or .png files on failure"
        );

        // 2) Succeeding binary verifies --no-mod precedes --map-picture, increments counter, writes PNG + markers.
        let counter_file = root.join("calls.txt");
        let ok_bin = root.join("fake_ok_mappic.sh");
        fs::write(
            &ok_bin,
            format!(
                r#"#!/bin/sh
if [ "$1" != "--no-mod" ] || [ "$2" != "--map-picture" ]; then
  echo "bad arg order: $*" >&2
  exit 2
fi
echo "1" >> "{}"
out=""
markers=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --output) out="$2"; shift 2 ;;
    --markers) markers="$2"; shift 2 ;;
    *) shift ;;
  esac
done
printf '\211PNG\r\n\032\nFAKEPNG' > "$out"
cat > "$markers" <<'JSON'
{{"area":[0,0,1000,1000],"factor":4,"start_markers":[{{"anchor":[200,300],"label":"1"}},{{"anchor":[800,700],"label":"2"}}]}}
JSON
"#,
                counter_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&ok_bin, fs::Permissions::from_mode(0o755)).unwrap();

        let first = render_map_preview_in_dir(
            ok_bin.to_str().unwrap(),
            ra2_dir.to_str().unwrap(),
            map_file.to_str().unwrap(),
            1600,
            1200,
            false,
            &cache_dir,
            &work_dir,
        )
        .unwrap();
        assert!(!first.cached);
        assert!(first.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(first.markers.len(), 2);
        assert_eq!(first.markers[0].n, 1);
        assert!((first.markers[0].x - 20.0).abs() < 0.1);
        assert!((first.markers[0].y - 30.0).abs() < 0.1);
        assert_eq!(fs::read_to_string(&counter_file).unwrap().lines().count(), 1);
        let tmp_left: Vec<_> = fs::read_dir(&cache_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(tmp_left.is_empty());

        // Second call must hit cache without spawning binary again.
        let second = render_map_preview_in_dir(
            ok_bin.to_str().unwrap(),
            ra2_dir.to_str().unwrap(),
            map_file.to_str().unwrap(),
            1600,
            1200,
            false,
            &cache_dir,
            &work_dir,
        )
        .unwrap();
        assert!(second.cached);
        assert_eq!(second.sha256, first.sha256);
        assert_eq!(second.markers.len(), 2);
        assert_eq!(fs::read_to_string(&counter_file).unwrap().lines().count(), 1);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replay_rename_and_delete_enforce_directory_boundary_and_preserve_gz_suffix() {
        let base = std::env::temp_dir().join(format!(
            "vera_launcher_replay_guard_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let allowed = base.join("replays");
        let outside = base.join("outside");
        fs::create_dir_all(&allowed).unwrap();
        fs::create_dir_all(&outside).unwrap();

        let outside_file = outside.join("secret.json");
        fs::write(&outside_file, b"{}").unwrap();
        let allowed_list = vec![allowed.clone()];

        assert!(rename_replay_in_dirs(&outside_file, "hacked", &allowed_list).is_err());
        assert!(delete_replay_in_dirs(&outside_file, &allowed_list).is_err());
        let traversal = allowed.join("../outside/secret.json");
        assert!(delete_replay_in_dirs(&traversal, &allowed_list).is_err());

        let valid_gz = allowed.join("match1.json.gz");
        fs::write(&valid_gz, b"gz").unwrap();
        assert!(rename_replay_in_dirs(&valid_gz, "../escape", &allowed_list).is_err());
        let renamed = rename_replay_in_dirs(&valid_gz, "finals_game1", &allowed_list).unwrap();
        assert!(renamed.ends_with("finals_game1.json.gz"));
        assert!(Path::new(&renamed).is_file());
        assert!(!valid_gz.exists());

        delete_replay_in_dirs(Path::new(&renamed), &allowed_list).unwrap();
        assert!(!Path::new(&renamed).exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn import_map_files_filters_extensions_and_disambiguates_collisions() {
        let base = std::env::temp_dir().join(format!(
            "vera_launcher_map_import_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dest_dir = base.join("Maps");
        fs::create_dir_all(&src_dir).unwrap();
        let map_a = src_dir.join("duel.map");
        let txt_bad = src_dir.join("notes.txt");
        fs::write(&map_a, "[Basic]\nName=Custom Duel\nMaxPlayer=2\n[Map]\nTheater=SNOW\n[Waypoints]\n0=1001\n1=2002\n").unwrap();
        fs::write(&txt_bad, "ignore me").unwrap();

        let first = import_map_files_into_dir(
            &[
                map_a.to_string_lossy().to_string(),
                txt_bad.to_string_lossy().to_string(),
            ],
            &dest_dir,
        )
        .unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].name, "Custom Duel");
        assert_eq!(first[0].theater, "Snow");
        assert_eq!(first[0].filename, "duel.map");
        assert!(first[0].quick_match_eligible);

        let second =
            import_map_files_into_dir(&[map_a.to_string_lossy().to_string()], &dest_dir).unwrap();
        assert_eq!(second[0].filename, "duel-2.map");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn inspect_map_card_previews_handles_hd_cache_vera_cache_preview_pack_and_none() {
        let root = make_catalog_temp_dir("card_previews");
        let cache_dir = root.join("launcher-cache");
        let vera_previews_dir = root.join("vera-previews").join("gen1234");
        fs::create_dir_all(&cache_dir).unwrap();
        fs::create_dir_all(&vera_previews_dir).unwrap();

        // 1) Map cached in launcher cache (1200x800 PNG -> should auto-generate .thumb.png!)
        let map_hd = root.join("cached_hd.map");
        let map_hd_bytes = b"[Basic]\nName=HD Cached\n";
        fs::write(&map_hd, map_hd_bytes).unwrap();
        let hd_sha = hex::encode(Sha256::digest(map_hd_bytes));
        let full_png =
            crate::map_preview::encode_rgb_png(800, 600, &vec![40u8; 800 * 600 * 3]).unwrap();
        fs::write(cache_dir.join(format!("{hd_sha}.png")), &full_png).unwrap();

        // 2) Map cached in VERA20k's own MapPreviews/<gen>/<sha>.png
        let map_vera = root.join("vera_cached.map");
        let map_vera_bytes = b"[Basic]\nName=VERA Cached\n";
        fs::write(&map_vera, map_vera_bytes).unwrap();
        let vera_sha = hex::encode(Sha256::digest(map_vera_bytes));
        let vera_png =
            crate::map_preview::encode_rgb_png(640, 480, &vec![80u8; 640 * 480 * 3]).unwrap();
        fs::write(vera_previews_dir.join(format!("{vera_sha}.png")), &vera_png).unwrap();

        // 3) Uncached map with built-in [PreviewPack]
        let map_pack = root.join("with_pack.map");
        let rgb = [10u8, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120];
        let mut lzo = vec![17 + 12];
        lzo.extend_from_slice(&rgb);
        lzo.extend_from_slice(&[0x11, 0x00, 0x00]);
        let mut framed = Vec::new();
        framed.extend_from_slice(&(lzo.len() as u16).to_le_bytes());
        framed.extend_from_slice(&(rgb.len() as u16).to_le_bytes());
        framed.extend_from_slice(&lzo);
        let pack_b64 = base64::engine::general_purpose::STANDARD.encode(&framed);
        fs::write(
            &map_pack,
            format!("[Basic]\nName=Pack\n[Preview]\nSize=0,0,2,2\n[PreviewPack]\n1={pack_b64}\n"),
        )
        .unwrap();

        // 4) Uncached map with neither HD nor PreviewPack
        let map_none = root.join("plain.map");
        fs::write(&map_none, "[Basic]\nName=Plain\n").unwrap();

        let paths = vec![
            map_hd.to_string_lossy().to_string(),
            map_vera.to_string_lossy().to_string(),
            map_pack.to_string_lossy().to_string(),
            map_none.to_string_lossy().to_string(),
        ];

        let cards = inspect_map_card_previews_in_dir(
            &paths,
            &cache_dir,
            Some(&root.join("vera-previews")),
        );
        assert_eq!(cards.len(), 4);
        assert_eq!(cards[0].kind, "hd");
        assert!(cards[0].data_url.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(cache_dir.join(format!("{hd_sha}.thumb.png")).is_file());

        assert_eq!(cards[1].kind, "hd");
        assert!(cards[1].data_url.as_deref().unwrap().starts_with("data:image/png;base64,"));
        assert!(cache_dir.join(format!("{vera_sha}.vera-thumb.png")).is_file());

        assert_eq!(cards[2].kind, "preview-pack");
        assert!(cards[2].data_url.as_deref().unwrap().starts_with("data:image/png;base64,"));

        assert_eq!(cards[3].kind, "none");
        assert!(cards[3].data_url.is_none());

        let cached_paths = get_cached_map_preview_paths_in_dir(
            &paths,
            &cache_dir,
            Some(&root.join("vera-previews")),
        );
        assert_eq!(cached_paths.len(), 2);
        assert!(cached_paths.contains(&paths[0]));
        assert!(cached_paths.contains(&paths[1]));

        let _ = fs::remove_dir_all(&root);
    }
}
