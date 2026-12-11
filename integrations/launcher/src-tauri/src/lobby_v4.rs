use crate::config::{app_config_dir, app_data_dir, default_lobby_url, vera_data_dir};
use crate::relay_probes::{PassOutcome, ProbeSchedule};
use crate::vera_cli::{
    run_probe, run_probe_with_room, spawn_engine_managed_with_room, LaunchResponse, ProbeRoom,
    RunningEngine, ROOM_FILE,
};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, IF_NONE_MATCH, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{watch, Mutex};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

pub const PUBLIC_CHANNEL_NAME: &str = "Lob_41_2";
pub const QUICK_MATCH_CHANNEL_NAME: &str = "Lob_40_0";
const MAP_CHUNK_SIZE: usize = 32_768;
const MAX_ROOM_MAP_BYTES: usize = 8 * 1024 * 1024;
const OFFICIAL_LOBBY_URL: &str = "https://lobby.vera20k.org";
/// A room's `ex_info` as an in-game host advertises it
/// (`version,hash,ai,observer_taken,observer_open,scenario`). The game
/// refuses to join a room whose version is not 25 ("Game versions
/// incompatible"). In a lobby that pins official rulesets it skips the
/// rules hash, and in VERA's lobby the counts and scenario only describe the
/// room, so they stay empty here.
pub const ROOM_EX_INFO: &str = "25,0,0,0,0,";
/// `GAME_QUICK_MATCH` (`0x800`) from `wol_lobby::channels`: the bit a Quick
/// Match or Quick Co-op create sets (`runners.rs:273`). In-game Quick Match
/// guests require `game_flags & 0x1800 != 0` in `admit()`, while custom lobby
/// browsers (including custom tournament rooms) require `game_flags & 0x1800 == 0`.
pub const GAME_QUICK_MATCH_FLAG: u32 = 0x800;
const OFFICIAL_CATEGORIES_URL: &str = "https://vera20k.org/maps/categories.json";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LobbyStatsResponse {
    pub ok: bool,
    pub lobby_url: String,
    pub protocol: u32,
    pub worker_version: Option<String>,
    pub rtt_ms: u64,
    pub online: u64,
    pub in_game: u64,
    pub open_games: u64,
    pub games_24h: u64,
    pub games_total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedInfo {
    pub name: String,
    pub has_token: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RememberedAccount {
    name: String,
    sign_in_token: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInRequest {
    pub lobby_url: Option<String>,
    /// `"guest"` | `"password"` | `"remembered"`
    pub mode: String,
    pub nickname: Option<String>,
    pub password: Option<String>,
    #[serde(default)]
    pub remember: bool,
    pub vera_version: Option<String>,
    pub vera_build: Option<String>,
    pub ui_lang: Option<String>,
    /// Optional JSON object (or already percent-encoded JSON) for `Vera-Changes`.
    pub vera_changes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayResumeConfig {
    pub pings: Vec<u32>,
    pub cursor: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatusEvent {
    pub connected: bool,
    pub stream_mode: String, // "ws" | "poll" | "offline"
    pub lobby_url: String,
    pub player_id: Option<String>,
    pub nickname: Option<String>,
    pub account: bool,
    pub features: Vec<String>,
    pub motd: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LobbyEventsPayload {
    pub events: Vec<Value>,
    pub cursor: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LobbySnapshotEvent {
    pub channels: Vec<Value>,
    pub matches: Vec<Value>,
    pub running: Vec<Value>,
    pub stats: Option<LobbyStatsResponse>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineCatalogMap {
    pub sha256: String,
    pub name: String,
    pub file_name: String,
    pub players: u32,
    pub byte_length: u64,
    pub categories: Vec<String>,
    pub installed: bool,
    pub installed_path: Option<String>,
    pub preview_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineMapCatalogResponse {
    pub revision: u64,
    pub total: usize,
    pub maps: Vec<OnlineCatalogMap>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMapUploadResult {
    pub sha256: String,
    pub byte_length: u64,
    pub chunks_uploaded: usize,
    pub skipped_by_library: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMapDownloadResult {
    pub path: String,
    pub sha256: String,
    pub byte_length: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMapProbeResult {
    pub version: String,
    pub rules_digest: String,
    pub source_sha256: String,
    pub effective_digest: String,
    /// The room's `map_metadata.digest`: the map's `[Digest]` entry reported by
    /// `vera20k --probe` (`map.digest`), falling back to [`map_digest_entry`] for older builds.
    pub map_digest: String,
    pub byte_length: u64,
    pub max_start_waypoints: u32,
    pub display_name: String,
    pub map_file_name: String,
    /// The room's official ruleset when the probe was given the room (`room` in the probe's
    /// report), which `ready`, `map_status` and `start` carry; empty without a room.
    pub official_rules_version: String,
    pub official_rules_digest: String,
}

#[derive(Debug, Clone)]
struct ActiveSession {
    lobby_url: String,
    player_id: String,
    nickname: String,
    token: String,
    account: bool,
    features: Vec<String>,
    motd: Option<String>,
    cursor: u64,
    stream_mode: String,
    active_match_id: Option<String>,
    room_tournament: i32,
    room_quick_coop: bool,
    watch_started: HashMap<String, Value>,
}

#[derive(Clone)]
pub struct LobbyManager {
    http: reqwest::Client,
    session: Arc<Mutex<Option<ActiveSession>>>,
    stop_tx: Arc<Mutex<Option<watch::Sender<bool>>>>,
    /// When the session's relay probe passes are due (relay_probes.rs).
    probes: Arc<std::sync::Mutex<ProbeSchedule>>,
    /// Serializes live watch setup so double-clicks cannot overwrite or unwatch an active watch.
    watch_in_flight: Arc<AtomicBool>,
}

struct WatchInFlightGuard {
    flag: Arc<AtomicBool>,
}

impl Drop for WatchInFlightGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::Release);
    }
}

fn try_begin_watch_launch(
    running: &RunningEngine,
    in_flight: &Arc<AtomicBool>,
) -> Result<WatchInFlightGuard, String> {
    if running.busy() {
        return Err(
            "VERA20k is already running. Close the active game before watching another match."
                .to_string(),
        );
    }
    if in_flight
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err("A live watch launch is already in progress.".to_string());
    }
    Ok(WatchInFlightGuard {
        flag: Arc::clone(in_flight),
    })
}

impl Default for LobbyManager {
    fn default() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .expect("reqwest client");
        Self {
            http,
            session: Arc::new(Mutex::new(None)),
            stop_tx: Arc::new(Mutex::new(None)),
            probes: Arc::new(std::sync::Mutex::new(ProbeSchedule::default())),
            watch_in_flight: Arc::new(AtomicBool::new(false)),
        }
    }
}

pub fn normalize_lobby_url(raw: Option<&str>) -> String {
    let trimmed = raw.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        return default_lobby_url();
    }
    trimmed.trim_end_matches('/').to_string()
}

pub fn build_events_ws_url(lobby_url: &str, after: u64) -> Result<String, String> {
    let base = normalize_lobby_url(Some(lobby_url));
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        return Err(format!("Invalid lobby URL scheme: {base}"));
    };
    Ok(format!("{ws_base}/v1/events/stream?after={after}"))
}

fn account_store_path() -> PathBuf {
    app_config_dir().join("account.json")
}

fn load_account_store() -> HashMap<String, RememberedAccount> {
    fs::read_to_string(account_store_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_account_store(map: &HashMap<String, RememberedAccount>) -> Result<(), String> {
    let dir = app_config_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create config dir: {e}"))?;
    let path = account_store_path();
    let json = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("Failed to write account store: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn get_remembered_account(lobby_url: Option<&str>) -> Option<RememberedInfo> {
    let key = normalize_lobby_url(lobby_url);
    let store = load_account_store();
    store.get(&key).map(|entry| RememberedInfo {
        name: entry.name.clone(),
        has_token: !entry.sign_in_token.is_empty(),
    })
}

fn extract_error_code(body: &str) -> Option<String> {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .and_then(|e| e.get("code"))
                .and_then(|c| c.as_str())
                .map(String::from)
        })
        .filter(|s| !s.is_empty())
}

fn extract_api_error(status: reqwest::StatusCode, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        if let Some(err) = v.get("error") {
            let code = err.get("code").and_then(|c| c.as_str()).unwrap_or("");
            let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or("");
            if !msg.is_empty() && !code.is_empty() {
                return format!("{msg} ({code})");
            }
            if !msg.is_empty() {
                if status == reqwest::StatusCode::UPGRADE_REQUIRED {
                    return format!("{msg} (upgrade_required)");
                }
                return msg.to_string();
            }
            if !code.is_empty() {
                return format!("Lobby error: {code} (HTTP {})", status.as_u16());
            }
        }
    }
    if status == reqwest::StatusCode::UPGRADE_REQUIRED {
        return "A newer VERA20k release is required to play online. (upgrade_required)".to_string();
    }
    format!("Lobby request failed (HTTP {})", status.as_u16())
}

fn percent_decode_strict(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b);
            i += 1;
        } else {
            return None;
        }
    }
    String::from_utf8(out).ok()
}

/// Encodes a `Vera-Changes` JSON object into the exact RFC 3986 percent-encoded ASCII
/// header format accepted by VERA20k Protocol v4 (`docs/en/lobby-protocol.md`, max 8192 chars).
/// Accepts either a raw JSON object string or a strictly percent-encoded JSON object string.
pub fn encode_vera_changes_header(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let json_text = if trimmed.starts_with('{') {
        trimmed.to_string()
    } else if trimmed.starts_with("%7B") || trimmed.starts_with("%7b") {
        percent_decode_strict(trimmed)?
    } else {
        return None;
    };
    let val: Value = serde_json::from_str(&json_text).ok()?;
    if !val.is_object() {
        return None;
    }
    let encoded: String = val
        .to_string()
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    if encoded.len() > 8192 {
        return None;
    }
    Some(encoded)
}

fn emit_lobby_status_alert(app: &AppHandle, status: reqwest::StatusCode, body: &str, message: &str) {
    let code = extract_error_code(body);
    if status == reqwest::StatusCode::UPGRADE_REQUIRED
        || code.as_deref() == Some("upgrade_required")
    {
        let _ = app.emit("lobby-upgrade-required", json!({ "message": message }));
    } else if status == reqwest::StatusCode::SERVICE_UNAVAILABLE
        && code.as_deref() == Some("maintenance")
    {
        let _ = app.emit("lobby-maintenance", json!({ "message": message }));
    }
}

fn random_guest_name() -> String {
    let n = (Uuid::new_v4().as_u128() % 90000) as u32 + 10000;
    format!("Guest{n}")
}

/// Extracts `<MAJOR.MINOR.PATCH>` from a package version or full `"0.4.6:<build>"` string.
fn normalize_semver_header(raw: &str) -> Option<String> {
    let base = raw.trim().split(':').next()?.trim().trim_start_matches('v');
    let mut parts = base.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch_part = parts.next()?.split(['-', '+']).next()?;
    let patch = patch_part.parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(format!("{major}.{minor}.{patch}"))
}

fn build_signin_headers(req: &SignInRequest) -> HeaderMap {
    let mut headers = HeaderMap::new();
    // Without a known game version the lobby hears none, not an old one it would name in its
    // release notices and version mismatch lines.
    let pkg_ver = req
        .vera_version
        .as_deref()
        .and_then(normalize_semver_header)
        .or_else(|| req.vera_build.as_deref().and_then(normalize_semver_header));
    let user_agent = match &pkg_ver {
        Some(ver) => format!("VERA20k/{ver} multiplayer-client"),
        None => "VERA20k-desktop-launcher".to_string(),
    };
    if let Ok(ua) = HeaderValue::from_str(&user_agent) {
        headers.insert(USER_AGENT, ua);
    }
    if let Some(v) = pkg_ver
        .as_deref()
        .and_then(|ver| HeaderValue::from_str(ver).ok())
    {
        headers.insert(HeaderName::from_static("vera-version"), v);
    }
    if let Some(build) = req
        .vera_build
        .as_deref()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || matches!(b, b'.' | b':' | b'_' | b'+' | b'-')
                })
        })
    {
        if let Ok(v) = HeaderValue::from_str(build) {
            headers.insert(HeaderName::from_static("vera-build"), v);
        }
    }
    if let Some(lang) = req
        .ui_lang
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(v) = HeaderValue::from_str(lang) {
            headers.insert(HeaderName::from_static("vera-language"), v);
        }
    }
    headers.insert(
        HeaderName::from_static("vera-host-handover"),
        HeaderValue::from_static("1"),
    );
    headers.insert(
        HeaderName::from_static("vera-watch-ai"),
        HeaderValue::from_static("1"),
    );
    headers.insert(
        HeaderName::from_static("vera-relay-federation"),
        HeaderValue::from_static("1"),
    );
    headers.insert(
        HeaderName::from_static("vera-quick-match"),
        HeaderValue::from_static("1"),
    );
    if let Some(encoded) = req
        .vera_changes
        .as_deref()
        .and_then(encode_vera_changes_header)
    {
        if let Ok(v) = HeaderValue::from_str(&encoded) {
            headers.insert(HeaderName::from_static("vera-changes"), v);
        }
    }
    headers
}

fn status_from_session(s: &Option<ActiveSession>, lobby_url: &str, error: Option<String>) -> SessionStatusEvent {
    match s {
        Some(active) => SessionStatusEvent {
            connected: true,
            stream_mode: active.stream_mode.clone(),
            lobby_url: active.lobby_url.clone(),
            player_id: Some(active.player_id.clone()),
            nickname: Some(active.nickname.clone()),
            account: active.account,
            features: active.features.clone(),
            motd: active.motd.clone(),
            error,
        },
        None => SessionStatusEvent {
            connected: false,
            stream_mode: "offline".to_string(),
            lobby_url: lobby_url.to_string(),
            player_id: None,
            nickname: None,
            account: false,
            features: Vec::new(),
            motd: None,
            error,
        },
    }
}

impl LobbyManager {
    pub async fn status(&self, lobby_url: Option<&str>) -> SessionStatusEvent {
        let guard = self.session.lock().await;
        status_from_session(&guard, &normalize_lobby_url(lobby_url), None)
    }

    pub async fn fetch_health_and_stats(
        &self,
        lobby_url: Option<&str>,
    ) -> Result<LobbyStatsResponse, String> {
        let base = normalize_lobby_url(lobby_url);
        let t0 = Instant::now();
        let health_res = self
            .http
            .get(format!("{base}/health"))
            .send()
            .await
            .map_err(|e| format!("Could not reach {base}: {e}"))?;
        let rtt_ms = t0.elapsed().as_millis() as u64;
        if !health_res.status().is_success() {
            let st = health_res.status();
            let txt = health_res.text().await.unwrap_or_default();
            return Err(extract_api_error(st, &txt));
        }
        let health: Value = health_res
            .json()
            .await
            .map_err(|e| format!("Invalid /health JSON: {e}"))?;

        let stats_res = self
            .http
            .get(format!("{base}/v1/stats"))
            .send()
            .await
            .map_err(|e| format!("Failed to fetch /v1/stats: {e}"))?;
        let stats: Value = if stats_res.status().is_success() {
            stats_res.json().await.unwrap_or_else(|_| json!({}))
        } else {
            json!({})
        };

        Ok(LobbyStatsResponse {
            ok: health.get("status").and_then(|v| v.as_str()) == Some("ok"),
            lobby_url: base,
            protocol: health.get("protocol").and_then(|v| v.as_u64()).unwrap_or(4) as u32,
            worker_version: health
                .get("worker_version")
                .and_then(|v| v.as_str())
                .map(String::from),
            rtt_ms,
            online: stats.get("online").and_then(|v| v.as_u64()).unwrap_or(0),
            in_game: stats.get("in_game").and_then(|v| v.as_u64()).unwrap_or(0),
            open_games: stats.get("open_games").and_then(|v| v.as_u64()).unwrap_or(0),
            games_24h: stats.get("games_24h").and_then(|v| v.as_u64()).unwrap_or(0),
            games_total: stats
                .get("games_total")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
        })
    }

    pub async fn fetch_leaderboard(
        &self,
        lobby_url: Option<&str>,
        season: Option<u32>,
    ) -> Result<Value, String> {
        let base = normalize_lobby_url(lobby_url);
        let url = match season {
            Some(n) => format!("{base}/v1/leaderboard?season={n}"),
            None => format!("{base}/v1/leaderboard"),
        };
        let res = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("Failed to load leaderboard: {e}"))?;
        let st = res.status();
        let text = res.text().await.unwrap_or_default();
        if !st.is_success() {
            return Err(extract_api_error(st, &text));
        }
        serde_json::from_str(&text).map_err(|e| format!("Invalid leaderboard JSON: {e}"))
    }

    pub async fn fetch_player_profile(
        &self,
        lobby_url: Option<&str>,
        name: &str,
    ) -> Result<Value, String> {
        let trimmed = name.trim();
        if trimmed.is_empty()
            || !trimmed
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err("Invalid player name".to_string());
        }
        let base = normalize_lobby_url(lobby_url);
        let res = self
            .http
            .get(format!("{base}/v1/players/{trimmed}"))
            .send()
            .await
            .map_err(|e| format!("Failed to fetch profile: {e}"))?;
        let st = res.status();
        let text = res.text().await.unwrap_or_default();
        if !st.is_success() {
            return Err(extract_api_error(st, &text));
        }
        serde_json::from_str(&text).map_err(|e| format!("Invalid player profile JSON: {e}"))
    }

    pub async fn fetch_map_catalog(
        &self,
        lobby_url: Option<&str>,
        vera_bin: Option<&str>,
    ) -> Result<OnlineMapCatalogResponse, String> {
        let base = normalize_lobby_url(lobby_url);
        let cache_dir = app_data_dir().join("online-cache");
        let _ = fs::create_dir_all(&cache_dir);
        let catalog_cache = cache_dir.join("catalog.json");
        let etag_cache = cache_dir.join("catalog.etag");

        let mut req_builder = self.http.get(format!("{base}/v1/library/catalog"));
        if let Ok(etag) = fs::read_to_string(&etag_cache) {
            let trimmed = etag.trim();
            if !trimmed.is_empty() && catalog_cache.is_file() {
                if let Ok(hv) = HeaderValue::from_str(trimmed) {
                    req_builder = req_builder.header(IF_NONE_MATCH, hv);
                }
            }
        }

        let res = req_builder
            .send()
            .await
            .map_err(|e| format!("Failed to load online map catalog: {e}"))?;
        let raw_json = if res.status() == reqwest::StatusCode::NOT_MODIFIED {
            fs::read_to_string(&catalog_cache)
                .map_err(|e| format!("Failed to read cached catalog: {e}"))?
        } else if res.status().is_success() {
            let new_etag = res
                .headers()
                .get("etag")
                .and_then(|v| v.to_str().ok())
                .map(String::from);
            let body = res
                .text()
                .await
                .map_err(|e| format!("Failed to read catalog body: {e}"))?;
            let _ = fs::write(&catalog_cache, &body);
            if let Some(et) = new_etag {
                let _ = fs::write(&etag_cache, et);
            }
            body
        } else {
            let st = res.status();
            let txt = res.text().await.unwrap_or_default();
            return Err(extract_api_error(st, &txt));
        };

        let parsed: Value = serde_json::from_str(&raw_json)
            .map_err(|e| format!("Invalid map catalog JSON: {e}"))?;
        let revision = parsed
            .get("revision")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);

        // Best-effort categories feed for official lobby
        let categories_map: HashMap<String, Vec<String>> = if base == OFFICIAL_LOBBY_URL {
            match self.http.get(OFFICIAL_CATEGORIES_URL).send().await {
                Ok(r) if r.status().is_success() => r
                    .json::<Value>()
                    .await
                    .ok()
                    .and_then(|v| v.get("categories").cloned())
                    .and_then(|c| serde_json::from_value(c).ok())
                    .unwrap_or_default(),
                _ => HashMap::new(),
            }
        } else {
            HashMap::new()
        };

        // Index installed files in VERA20k/Maps once (`lowercase_name -> (len, full_path)`)
        // so catalog entries get exact `installed` status + direct local paths (matching `.yrm`, `.map`, and `-<sha8>.map`).
        let maps_dir = vera_data_dir(vera_bin).join("Maps");
        let installed_files: HashMap<String, (u64, PathBuf)> = fs::read_dir(&maps_dir)
            .ok()
            .into_iter()
            .flat_map(|it| it.flatten())
            .filter_map(|e| {
                let meta = e.metadata().ok()?;
                if !meta.is_file() {
                    return None;
                }
                let fname = e.file_name().to_str()?.to_ascii_lowercase();
                Some((fname, (meta.len(), e.path())))
            })
            .collect();

        let empty = Vec::new();
        let raw_maps = parsed
            .get("maps")
            .and_then(|v| v.as_array())
            .unwrap_or(&empty);

        let mut maps = Vec::with_capacity(raw_maps.len());
        for entry in raw_maps {
            let Some(sha256) = entry.get("sha256").and_then(|v| v.as_str()) else {
                continue;
            };
            let file_name = entry
                .get("file_name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !is_safe_catalog_filename(file_name) {
                continue;
            }
            let name = entry
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(file_name);
            let players = entry
                .get("players")
                .and_then(|v| v.as_u64())
                .unwrap_or(2) as u32;
            let byte_length = entry
                .get("byte_length")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let installed_path = find_installed_catalog_map_path(
                &installed_files,
                file_name,
                sha256,
                byte_length,
            )
            .map(|p| p.to_string_lossy().to_string());
            let installed = installed_path.is_some();
            let preview_url = build_online_map_preview_url(&base, sha256);

            maps.push(OnlineCatalogMap {
                sha256: sha256.to_string(),
                name: name.to_string(),
                file_name: file_name.to_string(),
                players,
                byte_length,
                categories: categories_map.get(sha256).cloned().unwrap_or_default(),
                installed,
                installed_path,
                preview_url,
            });
        }

        let total = maps.len();
        Ok(OnlineMapCatalogResponse {
            revision,
            total,
            maps,
        })
    }

    pub async fn download_library_map(
        &self,
        lobby_url: Option<&str>,
        vera_bin: Option<&str>,
        sha256: &str,
        file_name: &str,
    ) -> Result<String, String> {
        let sha_lower = sha256.trim().to_ascii_lowercase();
        if sha_lower.len() != 64 || !sha_lower.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid map SHA-256".to_string());
        }
        if !is_safe_catalog_filename(file_name) {
            return Err("Invalid map filename".to_string());
        }
        let base = normalize_lobby_url(lobby_url);
        let res = self
            .http
            .get(format!("{base}/v1/library/maps/{sha_lower}"))
            .send()
            .await
            .map_err(|e| format!("Failed to download map: {e}"))?;
        if !res.status().is_success() {
            let st = res.status();
            let txt = res.text().await.unwrap_or_default();
            return Err(extract_api_error(st, &txt));
        }
        let bytes = res
            .bytes()
            .await
            .map_err(|e| format!("Failed to read map bytes: {e}"))?;
        let actual_sha = hex::encode(Sha256::digest(&bytes));
        if actual_sha != sha_lower {
            return Err("Downloaded map SHA-256 mismatch".to_string());
        }

        let maps_dir = vera_data_dir(vera_bin).join("Maps");
        fs::create_dir_all(&maps_dir).map_err(|e| format!("Failed to create Maps dir: {e}"))?;

        let dest = choose_map_save_path(&maps_dir, file_name, &sha_lower, &bytes);
        let tmp = dest.with_extension("part");
        fs::write(&tmp, &bytes).map_err(|e| format!("Failed to save map: {e}"))?;
        fs::rename(&tmp, &dest).map_err(|e| format!("Failed to finalize map: {e}"))?;

        Ok(dest.to_string_lossy().to_string())
    }

    pub async fn account_post(
        &self,
        app: Option<&AppHandle>,
        lobby_url: Option<&str>,
        path: &str,
        body: Value,
    ) -> Result<Value, String> {
        let base = normalize_lobby_url(lobby_url);
        let res = self
            .http
            .post(format!("{base}{path}"))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Account request failed: {e}"))?;
        let st = res.status();
        let txt = res.text().await.unwrap_or_default();
        if !st.is_success() {
            let err = extract_api_error(st, &txt);
            if let Some(handle) = app {
                emit_lobby_status_alert(handle, st, &txt, &err);
            }
            return Err(err);
        }
        if txt.trim().is_empty() {
            Ok(json!({ "ok": true }))
        } else {
            serde_json::from_str(&txt).or_else(|_| Ok(json!({ "ok": true })))
        }
    }

    pub async fn forget_remembered(&self, lobby_url: Option<&str>) -> Result<(), String> {
        let key = normalize_lobby_url(lobby_url);
        let mut store = load_account_store();
        if let Some(entry) = store.remove(&key) {
            let _ = save_account_store(&store);
            let _ = self
                .account_post(
                    None,
                    Some(&key),
                    "/v1/accounts/forget",
                    json!({ "name": entry.name, "sign_in_token": entry.sign_in_token }),
                )
                .await;
        }
        Ok(())
    }

    pub async fn forgot_password(
        &self,
        app: &AppHandle,
        lobby_url: Option<&str>,
        identifier: &str,
    ) -> Result<Value, String> {
        let body = build_account_identifier_body(identifier)?;
        self.account_post(Some(app), lobby_url, "/v1/accounts/forgot", body)
            .await
    }

    pub async fn reset_password(
        &self,
        app: &AppHandle,
        lobby_url: Option<&str>,
        identifier: &str,
        code: &str,
        password: &str,
    ) -> Result<Value, String> {
        let trimmed = identifier.trim();
        let body = build_reset_password_body(trimmed, code, password)?;
        let base = normalize_lobby_url(lobby_url);
        let resp = self
            .account_post(Some(app), Some(&base), "/v1/accounts/reset", body)
            .await?;
        let reset_name = resp
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(trimmed)
            .to_string();

        let mut store = load_account_store();
        if store
            .get(&base)
            .is_some_and(|e| e.name.eq_ignore_ascii_case(&reset_name))
        {
            store.remove(&base);
            let _ = save_account_store(&store);
        }

        let should_sign_out = {
            let guard = self.session.lock().await;
            guard.as_ref().is_some_and(|s| {
                s.lobby_url == base && s.nickname.eq_ignore_ascii_case(&reset_name)
            })
        };
        if should_sign_out {
            self.sign_out(app).await;
        }

        Ok(resp)
    }

    pub async fn request_delete_code(
        &self,
        app: &AppHandle,
        lobby_url: Option<&str>,
        identifier: &str,
    ) -> Result<Value, String> {
        let body = build_account_identifier_body(identifier)?;
        self.account_post(Some(app), lobby_url, "/v1/accounts/delete-code", body)
            .await
    }

    pub async fn delete_account(
        &self,
        app: &AppHandle,
        lobby_url: Option<&str>,
        identifier: &str,
        password: Option<&str>,
        code: Option<&str>,
    ) -> Result<Value, String> {
        let trimmed = identifier.trim();
        let body = build_delete_account_body(trimmed, password, code)?;
        let base = normalize_lobby_url(lobby_url);
        let resp = self
            .account_post(Some(app), Some(&base), "/v1/accounts/delete", body)
            .await?;
        let deleted_name = resp
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(trimmed)
            .to_string();

        let mut store = load_account_store();
        if store
            .get(&base)
            .is_some_and(|e| e.name.eq_ignore_ascii_case(&deleted_name))
        {
            store.remove(&base);
            let _ = save_account_store(&store);
        }

        let should_sign_out = {
            let guard = self.session.lock().await;
            guard.as_ref().is_some_and(|s| {
                s.lobby_url == base && s.nickname.eq_ignore_ascii_case(&deleted_name)
            })
        };
        if should_sign_out {
            self.sign_out(app).await;
        }

        Ok(resp)
    }

    pub async fn rename_account(
        &self,
        app: &AppHandle,
        lobby_url: Option<&str>,
        name: &str,
        password: &str,
        new_name: &str,
    ) -> Result<Value, String> {
        let old_trimmed = name.trim();
        let new_trimmed = new_name.trim();
        if old_trimmed.is_empty() {
            return Err("Enter your current account username.".to_string());
        }
        if new_trimmed.is_empty() {
            return Err("Enter your new account username.".to_string());
        }
        if password.is_empty() {
            return Err("Enter your current password.".to_string());
        }
        let base = normalize_lobby_url(lobby_url);
        let resp = self
            .account_post(
                Some(app),
                Some(&base),
                "/v1/accounts/rename",
                json!({
                    "name": old_trimmed,
                    "password": password,
                    "new_name": new_trimmed
                }),
            )
            .await?;

        // Protocol v4 drops all remembered sign-ins and signs out active sessions under old_name.
        let mut store = load_account_store();
        if store
            .get(&base)
            .is_some_and(|e| e.name.eq_ignore_ascii_case(old_trimmed))
        {
            store.remove(&base);
            let _ = save_account_store(&store);
        }

        let should_sign_out = {
            let guard = self.session.lock().await;
            guard.as_ref().is_some_and(|s| {
                s.lobby_url == base && s.nickname.eq_ignore_ascii_case(old_trimmed)
            })
        };
        if should_sign_out {
            self.sign_out(app).await;
        }

        Ok(resp)
    }

    pub async fn sign_in(
        &self,
        app: &AppHandle,
        req: SignInRequest,
    ) -> Result<SessionStatusEvent, String> {
        // Cleanly close any existing session first
        self.sign_out(app).await;

        let base = normalize_lobby_url(req.lobby_url.as_deref());
        let headers = build_signin_headers(&req);

        let mut attempts = if req.mode == "guest" && req.nickname.as_deref().unwrap_or("").trim().is_empty() {
            4
        } else {
            1
        };

        let mut last_err = String::new();
        let mut resp_json: Option<Value> = None;

        while attempts > 0 {
            attempts -= 1;
            let body = match req.mode.as_str() {
                "guest" => {
                    let nick = req
                        .nickname
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .unwrap_or_else(random_guest_name);
                    json!({ "nickname": nick, "protocol": 4 })
                }
                "remembered" => {
                    let store = load_account_store();
                    let entry = store
                        .get(&base)
                        .ok_or_else(|| "No remembered sign-in saved for this server.".to_string())?;
                    json!({
                        "nickname": entry.name,
                        "protocol": 4,
                        "sign_in_token": entry.sign_in_token
                    })
                }
                _ => {
                    let nick = req
                        .nickname
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| "Enter a username.".to_string())?;
                    let pass = req
                        .password
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| "Enter your password.".to_string())?;
                    let mut obj = json!({
                        "nickname": nick,
                        "protocol": 4,
                        "password": pass
                    });
                    if req.remember {
                        obj["remember"] = json!(true);
                    }
                    obj
                }
            };

            let res = self
                .http
                .post(format!("{base}/v1/sessions"))
                .headers(headers.clone())
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("Could not connect to {base}: {e}"))?;

            let st = res.status();
            let txt = res.text().await.unwrap_or_default();
            if st.is_success() {
                resp_json = Some(
                    serde_json::from_str(&txt)
                        .map_err(|e| format!("Invalid sign-in response JSON: {e}"))?,
                );
                break;
            }

            // If remembered token was invalidated, forget it locally
            if req.mode == "remembered"
                && (st == reqwest::StatusCode::FORBIDDEN || st == reqwest::StatusCode::NOT_FOUND)
            {
                let mut store = load_account_store();
                store.remove(&base);
                let _ = save_account_store(&store);
            }

            last_err = extract_api_error(st, &txt);
            emit_lobby_status_alert(app, st, &txt, &last_err);
            if st == reqwest::StatusCode::CONFLICT && req.mode == "guest" && attempts > 0 {
                continue;
            }
            return Err(last_err);
        }

        let data = resp_json.ok_or_else(|| {
            if last_err.is_empty() {
                "Sign-in failed".to_string()
            } else {
                last_err
            }
        })?;

        let player_id = data
            .get("player_id")
            .and_then(|v| v.as_str())
            .ok_or("Missing player_id in session response")?
            .to_string();
        let nickname = data
            .get("nickname")
            .and_then(|v| v.as_str())
            .ok_or("Missing nickname in session response")?
            .to_string();
        let token = data
            .get("token")
            .and_then(|v| v.as_str())
            .ok_or("Missing token in session response")?
            .to_string();
        let account = data
            .get("account")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let features: Vec<String> = data
            .get("features")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let motd = data.get("motd").and_then(|v| v.as_str()).map(String::from);

        if req.remember {
            if let Some(sit) = data.get("sign_in_token").and_then(|v| v.as_str()) {
                let mut store = load_account_store();
                store.insert(
                    base.clone(),
                    RememberedAccount {
                        name: nickname.clone(),
                        sign_in_token: sit.to_string(),
                    },
                );
                let _ = save_account_store(&store);
            }
        }

        let active = ActiveSession {
            lobby_url: base.clone(),
            player_id,
            nickname,
            token,
            account,
            features,
            motd,
            cursor: 0,
            stream_mode: "connecting".to_string(),
            active_match_id: None,
            room_tournament: 0,
            room_quick_coop: false,
            watch_started: HashMap::new(),
        };

        {
            let mut probes = self.probes();
            if active.features.iter().any(|f| f == "relay_probes") {
                probes.enable(active.token.clone(), Instant::now());
            } else {
                probes.reset();
            }
        }

        {
            let mut guard = self.session.lock().await;
            *guard = Some(active.clone());
        }

        let status = status_from_session(&Some(active), &base, None);
        let _ = app.emit("lobby-status", &status);

        // Immediately join public VERA20K Online channel (`Lob_41_2`) & request buddies
        let _ = self
            .send_command(
                app,
                "join",
                json!({ "channel": PUBLIC_CHANNEL_NAME, "key": "" }),
            )
            .await;
        let _ = self.send_command(app, "buddies", json!({})).await;

        // Fetch initial room & match snapshot
        if let Ok(snap) = self.fetch_snapshot_internal().await {
            let _ = app.emit("lobby-snapshot", &snap);
        }

        // Launch background WebSocket + polling worker bound to this session.
        let stop_rx = self.spawn_stream_worker(app.clone(), base.clone()).await;

        // Time the gameplay relays in the background now, or once a running
        // game ends.
        self.maybe_probe(app, &base, &stop_rx);

        Ok(self.status(Some(&base)).await)
    }

    pub async fn sign_out(&self, app: &AppHandle) {
        if let Some(tx) = self.stop_tx.lock().await.take() {
            let _ = tx.send(true);
        }
        self.probes().reset();

        let prev = self.session.lock().await.take();
        if let Some(sess) = prev {
            let base = sess.lobby_url.clone();
            let _ = self
                .http
                .post(format!("{base}/v1/commands"))
                .header(AUTHORIZATION, format!("Bearer {}", sess.token))
                .json(&json!({
                    "request_id": Uuid::new_v4().to_string(),
                    "after": sess.cursor,
                    "operation": "logout",
                    "payload": {}
                }))
                .send()
                .await;
            let st = status_from_session(&None, &base, None);
            let _ = app.emit("lobby-status", &st);
        }
    }

    pub async fn send_command(
        &self,
        app: &AppHandle,
        operation: &str,
        payload: Value,
    ) -> Result<LobbyEventsPayload, String> {
        let (base, token, cursor) = {
            let guard = self.session.lock().await;
            let sess = guard
                .as_ref()
                .ok_or_else(|| "Not signed in to VERA 20000 Online.".to_string())?;
            (sess.lobby_url.clone(), sess.token.clone(), sess.cursor)
        };

        let res = self
            .http
            .post(format!("{base}/v1/commands"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .json(&json!({
                "request_id": Uuid::new_v4().to_string(),
                "after": cursor,
                "operation": operation,
                "payload": payload
            }))
            .send()
            .await
            .map_err(|e| format!("Lobby command '{operation}' failed: {e}"))?;

        let st = res.status();
        let txt = res.text().await.unwrap_or_default();
        if !st.is_success() {
            let err = extract_api_error(st, &txt);
            emit_lobby_status_alert(app, st, &txt, &err);
            return Err(err);
        }

        let parsed: Value =
            serde_json::from_str(&txt).map_err(|e| format!("Invalid command reply JSON: {e}"))?;
        let mut events = parsed
            .get("events")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if crate::relay_probes::take_probes_cleared(&mut events) {
            self.probe_again();
        }
        let new_cursor = parsed
            .get("cursor")
            .and_then(|v| v.as_u64())
            .unwrap_or(cursor);

        {
            let mut guard = self.session.lock().await;
            if let Some(sess) = guard.as_mut() {
                if new_cursor > sess.cursor {
                    sess.cursor = new_cursor;
                }
                update_session_from_events(sess, &events);
            }
        }

        let out = LobbyEventsPayload {
            events,
            cursor: new_cursor,
        };
        if !out.events.is_empty() {
            let _ = app.emit("lobby-events", &out);
        }
        Ok(out)
    }

    pub async fn translate_text(&self, text: &str, target: &str) -> Result<Value, String> {
        let (base, token) = {
            let guard = self.session.lock().await;
            let sess = guard
                .as_ref()
                .ok_or_else(|| "Sign in to VERA 20000 Online to use translation.".to_string())?;
            (sess.lobby_url.clone(), sess.token.clone())
        };

        let res = self
            .http
            .post(format!("{base}/v1/translate"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .json(&json!({ "text": text, "target": target }))
            .send()
            .await
            .map_err(|e| format!("Translation request failed: {e}"))?;
        let st = res.status();
        let txt = res.text().await.unwrap_or_default();
        if !st.is_success() {
            return Err(extract_api_error(st, &txt));
        }
        serde_json::from_str(&txt).map_err(|e| format!("Invalid translate JSON: {e}"))
    }

    pub async fn fetch_snapshot_internal(&self) -> Result<LobbySnapshotEvent, String> {
        let (base, token) = {
            let guard = self.session.lock().await;
            let sess = guard
                .as_ref()
                .ok_or_else(|| "Not signed in to VERA 20000 Online.".to_string())?;
            (sess.lobby_url.clone(), sess.token.clone())
        };

        let ch_fut = self
            .http
            .get(format!("{base}/v1/channels?kind=41"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send();
        let m_fut = self
            .http
            .get(format!("{base}/v1/matches"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send();
        let stats_fut = self.fetch_health_and_stats(Some(&base));

        let (ch_res, m_res, stats_res) = tokio::join!(ch_fut, m_fut, stats_fut);

        let channels = match ch_res {
            Ok(r) if r.status().is_success() => r
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v.get("channels").and_then(|c| c.as_array()).cloned())
                .unwrap_or_default(),
            _ => Vec::new(),
        };

        let (matches, running) = match m_res {
            Ok(r) if r.status().is_success() => {
                let v = r.json::<Value>().await.unwrap_or_else(|_| json!({}));
                let ms = v
                    .get("matches")
                    .and_then(|x| x.as_array())
                    .cloned()
                    .unwrap_or_default();
                let rs = v
                    .get("running")
                    .and_then(|x| x.as_array())
                    .cloned()
                    .unwrap_or_default();
                (ms, rs)
            }
            _ => (Vec::new(), Vec::new()),
        };

        Ok(LobbySnapshotEvent {
            channels,
            matches,
            running,
            stats: stats_res.ok(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn watch_match(
        &self,
        app: &AppHandle,
        running: &RunningEngine,
        vera_bin: &str,
        ra2_dir: &str,
        mod_folder: Option<&str>,
        match_id: &str,
    ) -> Result<LaunchResponse, String> {
        let _watch_guard = try_begin_watch_launch(running, &self.watch_in_flight)?;

        let (base, player_id, token) = {
            let guard = self.session.lock().await;
            let sess = guard
                .as_ref()
                .ok_or_else(|| "Sign in to VERA 20000 Online to watch live matches.".to_string())?;
            (
                sess.lobby_url.clone(),
                sess.player_id.clone(),
                sess.token.clone(),
            )
        };

        {
            let mut guard = self.session.lock().await;
            if let Some(sess) = guard.as_mut() {
                sess.watch_started.remove(match_id);
            }
        }

        let reply = self
            .send_command(app, "watch", json!({ "match_id": match_id }))
            .await?;

        let launch_result: Result<LaunchResponse, String> = async {
            let watch_ev = self
                .await_watch_started(app, match_id, &reply.events)
                .await?;

            // Resolve or download custom map if non-official
            let map_meta = watch_ev
                .get("options")
                .and_then(|o| o.get("map_metadata"));
            let source_sha = map_meta
                .and_then(|m| m.get("source_sha256"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let is_official_map = map_meta
                .and_then(|m| m.get("official"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let display_name = map_meta
                .and_then(|m| m.get("display_name"))
                .and_then(|v| v.as_str())
                .unwrap_or("Live Match");

            let watch_opts = watch_ev.get("options").unwrap_or(&Value::Null);
            let staged_map_path = if official_scenario_override(watch_opts, &None).is_none()
                && source_sha.len() == 64
            {
                match self
                    .ensure_match_map_downloaded(
                        &base,
                        &token,
                        vera_bin,
                        Some(ra2_dir),
                        match_id,
                        source_sha,
                    )
                    .await
                {
                    Ok(p) => Some(p),
                    Err(_) if is_official_map => None,
                    Err(e) => return Err(format!("Failed to prepare match map: {e}")),
                }
            } else {
                None
            };

            let scenario_override = official_scenario_override(watch_opts, &staged_map_path);

            let room_json = launch_room_json(&watch_ev, &Value::Null, 0, false);
            if let Some(room_json) = &room_json {
                // A watcher's launcher may never have probed this room: its game would lack the
                // room's official ruleset, which the probe fetches.
                let (bin, ra2, mod_owned, room_owned, service_url) = (
                    vera_bin.to_string(),
                    ra2_dir.to_string(),
                    mod_folder.map(String::from),
                    room_json.clone(),
                    base.clone(),
                );
                tauri::async_runtime::spawn_blocking(move || {
                    run_room_probe(
                        &bin,
                        Some(&ra2),
                        mod_owned.as_deref(),
                        None,
                        &room_owned,
                        &service_url,
                    )
                })
                .await
                .map_err(|e| format!("Probe task failed: {e}"))??;
            }
            let room = RelayRoomKeys {
                room: room_json.is_some(),
                cursor: self.session_cursor().await,
                back_to_room: false,
            };
            let spawn_ini = build_watch_spawn_ini_with_scenario(
                &watch_ev,
                &player_id,
                &base,
                &token,
                scenario_override,
                room,
            )?;
            let label = format!("Watch: {display_name}");

            spawn_engine_managed_with_room(
                app,
                running,
                vera_bin,
                ra2_dir,
                mod_folder,
                Some(&spawn_ini),
                staged_map_path.as_deref(),
                room_json.as_deref(),
                "watch",
                &label,
            )
        }
        .await;

        let launch_res = match launch_result {
            Ok(res) => res,
            Err(err) => {
                // Release the lobby watch slot so failed watch setup never leaves `session.watching`
                // dangling, unless another watch process somehow became active concurrently.
                if running.current().is_none_or(|st| st.mode != "watch") {
                    let _ = self
                        .send_command(app, "unwatch", json!({ "match_id": match_id }))
                        .await;
                }
                return Err(err);
            }
        };

        // Spawn background watch-ticket renewal loop (`renew_watch` every 150s) + `unwatch` on exit
        // (docs/en/spawn.md: -SPAWN watchers poll `/v1/events` for `watch_renewed` and never call renew/unwatch).
        let mgr = self.clone();
        let app_clone = app.clone();
        let running_clone = running.clone();
        let watch_pid = launch_res.pid;
        let match_id_owned = match_id.to_string();
        tauri::async_runtime::spawn(async move {
            let mut last_renew = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_secs(10)).await;
                let still_watching = running_clone
                    .current()
                    .is_some_and(|st| st.pid == watch_pid && st.mode == "watch");
                if !still_watching {
                    let _ = mgr
                        .send_command(&app_clone, "unwatch", json!({ "match_id": match_id_owned }))
                        .await;
                    break;
                }
                if last_renew.elapsed() >= Duration::from_secs(150) {
                    match mgr
                        .send_command(
                            &app_clone,
                            "renew_watch",
                            json!({ "match_id": match_id_owned }),
                        )
                        .await
                    {
                        Ok(_) => last_renew = Instant::now(),
                        Err(e) => {
                            let low = e.to_ascii_lowercase();
                            if low.contains("unknown_match")
                                || low.contains("unauthorized")
                                || low.contains("http 401")
                            {
                                break;
                            }
                            // Transient network/5xx error: retry on next 10s tick
                        }
                    }
                }
            }
        });

        Ok(launch_res)
    }

    async fn await_watch_started(
        &self,
        app: &AppHandle,
        match_id: &str,
        initial_events: &[Value],
    ) -> Result<Value, String> {
        if let Some(payload) = find_watch_started_payload(initial_events, match_id) {
            let mut guard = self.session.lock().await;
            if let Some(sess) = guard.as_mut() {
                sess.watch_started.remove(match_id);
            }
            return Ok(payload);
        }
        // The lobby's `POST /v1/commands` returns already-pending unread events first
        // (`pendingResponse`), queuing `watch_started` at the next cursor, and the concurrent
        // WebSocket stream may consume it in parallel. Drain /v1/events and check recorded grants.
        for _ in 0..8 {
            if let Some(payload) = {
                let mut guard = self.session.lock().await;
                guard
                    .as_mut()
                    .and_then(|sess| sess.watch_started.remove(match_id))
            } {
                return Ok(payload);
            }
            if let Err(poll_err) = self.poll_events_once(app).await {
                if self.session.lock().await.is_none() {
                    return Err(poll_err);
                }
            }
            if let Some(payload) = {
                let mut guard = self.session.lock().await;
                guard
                    .as_mut()
                    .and_then(|sess| sess.watch_started.remove(match_id))
            } {
                return Ok(payload);
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        Err("Lobby did not return a watch_started grant for this match.".to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_room(
        &self,
        app: &AppHandle,
        name: &str,
        max_users: u32,
        password: &str,
        ranked: bool,
        tournament: u32,
        quick_match: bool,
    ) -> Result<LobbyEventsPayload, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Room name cannot be empty.".to_string());
        }
        let payload =
            create_room_payload(trimmed, max_users, password, ranked, tournament, quick_match);
        self.send_command(app, "create", payload).await
    }

    pub async fn join_room(
        &self,
        app: &AppHandle,
        channel: &str,
        key: &str,
    ) -> Result<LobbyEventsPayload, String> {
        self.send_command(
            app,
            "join",
            json!({
                "channel": channel,
                "key": key,
            }),
        )
        .await
    }

    pub async fn leave_room(&self, app: &AppHandle) -> Result<LobbyEventsPayload, String> {
        let _ = self.send_command(app, "leave", json!({})).await;
        self.send_command(
            app,
            "join",
            json!({ "channel": PUBLIC_CHANNEL_NAME, "key": "" }),
        )
        .await
    }

    pub async fn start_quick_match(
        &self,
        app: &AppHandle,
        country_idx: i32,
        color_idx: i32,
    ) -> Result<LobbyEventsPayload, String> {
        let mut all_events: Vec<Value> = Vec::new();
        let join_res = self
            .send_command(
                app,
                "join",
                json!({ "channel": QUICK_MATCH_CHANNEL_NAME, "key": "" }),
            )
            .await?;
        all_events.extend(join_res.events);

        let text = format_quick_match_request(country_idx, color_idx);
        let chat_res = self
            .send_command(
                app,
                "chat",
                json!({
                    "text": text,
                    "to": ["matchbot"],
                    "action": false,
                }),
            )
            .await?;
        all_events.extend(chat_res.events);
        Ok(LobbyEventsPayload {
            events: all_events,
            cursor: chat_res.cursor,
        })
    }

    pub async fn cancel_quick_match(&self, app: &AppHandle) -> Result<LobbyEventsPayload, String> {
        self.leave_room(app).await
    }

    pub async fn join_paired_quick_match(
        &self,
        app: &AppHandle,
        target_room: &str,
    ) -> Result<LobbyEventsPayload, String> {
        let (base, token) = {
            let guard = self.session.lock().await;
            let Some(sess) = guard.as_ref() else {
                return Err("Not signed in to VERA 20000 Online.".to_string());
            };
            (sess.lobby_url.clone(), sess.token.clone())
        };
        let needle = target_room.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return Err("Missing Quick Match room name.".to_string());
        }

        // Spec: poll `GET /v1/channels?kind=41` up to 30 times, 100 ms apart.
        for _ in 0..30 {
            if let Ok(res) = self
                .http
                .get(format!("{base}/v1/channels?kind=41"))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .send()
                .await
            {
                if res.status().is_success() {
                    if let Ok(body) = res.json::<Value>().await {
                        if let Some(chans) = body.get("channels").and_then(|v| v.as_array()) {
                            for ch in chans {
                                if let Some(cname) = ch.get("name").and_then(|v| v.as_str()) {
                                    if cname.to_ascii_lowercase() == needle {
                                        return self.join_room(app, cname, "").await;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(format!("Timed out waiting for Quick Match room '{target_room}'."))
    }

    pub async fn probe_room_map(
        &self,
        vera_bin: &str,
        ra2_dir: Option<&str>,
        mod_folder: Option<&str>,
        map_path: &str,
        game_mode_id: Option<i64>,
        room: Option<&Value>,
    ) -> Result<RoomMapProbeResult, String> {
        // With the room the probe reports what the game will tell it, fetching the room's
        // official rules from the lobby into the game's cache when it lacks them (VERA20k
        // `docs/en/spawn.md`, "Online rooms").
        let room_probe = match room {
            Some(room) => {
                let lobby_url = self
                    .session
                    .lock()
                    .await
                    .as_ref()
                    .map(|sess| sess.lobby_url.clone())
                    .ok_or("Sign in to VERA 20000 Online to probe a room.")?;
                Some((room_file_json(room)?, lobby_url))
            }
            None => None,
        };
        let path = Path::new(map_path);
        let (mut byte_length, file_sha256, map_digest, map_file_name) =
            if is_bare_logical_map_name(map_path) {
                // Retail MIX/MMX/YRO maps (e.g. `XMP03T4.MAP`, `BayOPigs.mmx`) are always passed
                // as bare logical names so `vera20k --probe --map <name>` resolves them from the
                // retail directory and MIX archives without colliding with CWD files or running
                // INI digest parsing on raw binary `.mmx`/`.yro` container bytes.
                (0u64, String::new(), String::new(), map_path.to_string())
            } else if path.is_file() {
                let bytes = fs::read(path).map_err(|e| format!("Failed to read map: {e}"))?;
                let byte_length = bytes.len() as u64;
                let file_sha256 = hex::encode(Sha256::digest(&bytes));
                let map_digest = map_digest_entry(&bytes);
                let map_file_name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("custom.map")
                    .to_string();
                (byte_length, file_sha256, map_digest, map_file_name)
            } else {
                return Err(format!("Map file not found: {map_path}"));
            };

        let bin_owned = vera_bin.to_string();
        let ra2_owned = ra2_dir.map(String::from);
        let mod_owned = mod_folder.map(String::from);
        let map_owned = map_path.to_string();
        let (probe, agreement) = tauri::async_runtime::spawn_blocking(move || match room_probe {
            Some((room_json, lobby_url)) => run_room_probe(
                &bin_owned,
                ra2_owned.as_deref(),
                mod_owned.as_deref(),
                Some(&map_owned),
                &room_json,
                &lobby_url,
            )
            .map(|(probe, agreement)| (probe, Some(agreement))),
            None => run_probe(
                &bin_owned,
                ra2_owned.as_deref(),
                mod_owned.as_deref(),
                Some(&map_owned),
            )
            .map(|probe| (probe, None)),
        })
        .await
        .map_err(|e| format!("Probe task failed: {e}"))??;

        let version = probe
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mut rules_digest = probe
            .get("rules_digest")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(target_mode) = game_mode_id {
            if let Some(modes) = probe.get("game_modes").and_then(|v| v.as_array()) {
                if let Some(found) = modes
                    .iter()
                    .find(|m| m.get("id").and_then(|v| v.as_i64()) == Some(target_mode))
                {
                    if let Some(d) = found.get("rules_digest").and_then(|v| v.as_str()) {
                        rules_digest = d.to_string();
                    }
                }
            }
        }
        let map_obj = probe.get("map");
        if byte_length == 0 {
            byte_length = map_obj
                .and_then(|m| m.get("byte_length"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
        }
        let source_sha256 = map_obj
            .and_then(|m| m.get("source_sha256"))
            .and_then(|v| v.as_str())
            .filter(|s| s.len() == 64)
            .unwrap_or(&file_sha256)
            .to_ascii_lowercase();
        if source_sha256.len() != 64 {
            return Err(format!("Map not found in retail archives: {map_path}"));
        }
        let effective_digest = map_obj
            .and_then(|m| m.get("effective_digest"))
            .and_then(|v| v.as_str())
            .filter(|s| s.len() == 64)
            .unwrap_or(&source_sha256)
            .to_ascii_lowercase();
        let map_digest = resolve_probed_map_digest(map_obj, map_digest);
        let max_start_waypoints = probed_max_start_waypoints(&probe);
        let display_name = map_obj
            .and_then(|m| m.get("name"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&map_file_name)
            .to_string();

        let (mut official_rules_version, mut official_rules_digest) =
            (String::new(), String::new());
        if let Some(agreement) = agreement {
            (rules_digest, official_rules_version, official_rules_digest) = agreement;
        }

        Ok(RoomMapProbeResult {
            version,
            rules_digest,
            source_sha256,
            effective_digest,
            map_digest,
            byte_length,
            max_start_waypoints,
            display_name,
            map_file_name,
            official_rules_version,
            official_rules_digest,
        })
    }

    pub async fn upload_room_map(
        &self,
        app: &AppHandle,
        map_path: &str,
    ) -> Result<RoomMapUploadResult, String> {
        let bytes = fs::read(map_path).map_err(|e| format!("Failed to read map: {e}"))?;
        if bytes.is_empty() {
            return Err("Map file is empty.".to_string());
        }
        if bytes.len() > MAX_ROOM_MAP_BYTES {
            return Err("Map exceeds the 8 MiB Protocol v4 upload limit.".to_string());
        }
        let sha256 = hex::encode(Sha256::digest(&bytes));
        let byte_length = bytes.len() as u64;

        let mut offset = 0usize;
        let mut chunks_uploaded = 0usize;
        let mut skipped_by_library = false;

        while offset < bytes.len() {
            let end = (offset + MAP_CHUNK_SIZE).min(bytes.len());
            let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(&bytes[offset..end]);
            let reply = self
                .send_command(
                    app,
                    "map_upload",
                    json!({
                        "digest": sha256,
                        "byte_length": byte_length,
                        "offset": offset as u64,
                        "data": encoded,
                    }),
                )
                .await?;
            chunks_uploaded += 1;
            offset = end;

            let got_available = reply.events.iter().any(|ev| {
                ev.get("kind").and_then(|k| k.as_str()) == Some("map_available")
                    && ev
                        .get("payload")
                        .and_then(|p| p.get("digest"))
                        .and_then(|d| d.as_str())
                        .map(|d| d.eq_ignore_ascii_case(&sha256))
                        .unwrap_or(false)
            });
            if got_available && offset < bytes.len() {
                skipped_by_library = true;
                break;
            }
        }

        Ok(RoomMapUploadResult {
            sha256,
            byte_length,
            chunks_uploaded,
            skipped_by_library,
        })
    }

    pub async fn download_room_map(
        &self,
        vera_bin: Option<&str>,
        sha256: &str,
        file_name: &str,
    ) -> Result<RoomMapDownloadResult, String> {
        let sha_lower = sha256.trim().to_ascii_lowercase();
        if sha_lower.len() != 64 || !sha_lower.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid room map SHA-256.".to_string());
        }
        let (base, token) = {
            let guard = self.session.lock().await;
            let Some(sess) = guard.as_ref() else {
                return Err("Not signed in to VERA 20000 Online.".to_string());
            };
            (sess.lobby_url.clone(), sess.token.clone())
        };

        // 1. Check user's existing VERA20k/Maps directory by SHA-256 first.
        let maps_dir = vera_data_dir(vera_bin).join("Maps");
        if let Ok(entries) = fs::read_dir(&maps_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    if let Ok(bytes) = fs::read(&p) {
                        if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                            return Ok(RoomMapDownloadResult {
                                path: p.to_string_lossy().to_string(),
                                sha256: sha_lower,
                                byte_length: bytes.len() as u64,
                            });
                        }
                    }
                }
            }
        }

        // 2. Try library single-GET first if available.
        let mut downloaded_bytes: Option<Vec<u8>> = None;
        if let Ok(r) = self
            .http
            .get(format!("{base}/v1/library/maps/{sha_lower}"))
            .send()
            .await
        {
            if r.status().is_success() {
                if let Ok(bytes) = r.bytes().await {
                    if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                        downloaded_bytes = Some(bytes.to_vec());
                    }
                }
            }
        }

        // 3. Fall back to authenticated room chunked download: `GET /v1/maps/<sha256>?offset=<n>`
        let full_bytes = if let Some(b) = downloaded_bytes {
            b
        } else {
            let mut buf: Vec<u8> = Vec::new();
            let mut offset: u64 = 0;
            for _ in 0..512 {
                let res = self
                    .http
                    .get(format!("{base}/v1/maps/{sha_lower}?offset={offset}"))
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .send()
                    .await
                    .map_err(|e| format!("Room map chunk request failed: {e}"))?;
                let st = res.status();
                let txt = res.text().await.unwrap_or_default();
                if !st.is_success() {
                    return Err(extract_api_error(st, &txt));
                }
                let chunk: Value =
                    serde_json::from_str(&txt).map_err(|e| format!("Invalid chunk JSON: {e}"))?;
                let data_b64 = chunk.get("data").and_then(|v| v.as_str()).unwrap_or("");
                let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(data_b64)
                    .map_err(|e| format!("Invalid room map base64url chunk: {e}"))?;
                offset += decoded.len() as u64;
                buf.extend_from_slice(&decoded);
                if chunk
                    .get("complete")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                    || decoded.is_empty()
                {
                    break;
                }
            }
            if hex::encode(Sha256::digest(&buf)) != sha_lower {
                return Err("Downloaded room map SHA-256 mismatch.".to_string());
            }
            buf
        };

        fs::create_dir_all(&maps_dir).map_err(|e| format!("Failed to create Maps dir: {e}"))?;
        let safe_name = if is_safe_catalog_filename(file_name) {
            file_name.to_string()
        } else {
            format!("room-{}.map", &sha_lower[..8])
        };
        let dest = choose_map_save_path(&maps_dir, &safe_name, &sha_lower, &full_bytes);
        let tmp = dest.with_extension("part");
        fs::write(&tmp, &full_bytes).map_err(|e| format!("Failed to save room map: {e}"))?;
        fs::rename(&tmp, &dest).map_err(|e| format!("Failed to finalize room map: {e}"))?;

        Ok(RoomMapDownloadResult {
            path: dest.to_string_lossy().to_string(),
            sha256: sha_lower,
            byte_length: full_bytes.len() as u64,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn launch_online_match(
        &self,
        app: &AppHandle,
        running: &RunningEngine,
        vera_bin: &str,
        ra2_dir: &str,
        mod_folder: Option<&str>,
        game_started: &Value,
        host_options: &Value,
        map_path: Option<&str>,
        back_to_room: Option<bool>,
        tournament: Option<i32>,
    ) -> Result<LaunchResponse, String> {
        let (base, player_id, nickname, token, session_tournament, session_quick_coop) = {
            let guard = self.session.lock().await;
            let Some(sess) = guard.as_ref() else {
                return Err("Sign in to VERA 20000 Online before launching a multiplayer match.".to_string());
            };
            (
                sess.lobby_url.clone(),
                sess.player_id.clone(),
                sess.nickname.clone(),
                sess.token.clone(),
                sess.room_tournament,
                sess.room_quick_coop,
            )
        };

        let match_id = game_started
            .get("match_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !match_id.is_empty() {
            let mut guard = self.session.lock().await;
            if let Some(sess) = guard.as_mut() {
                sess.active_match_id = Some(match_id.to_string());
            }
        }
        let map_meta = host_options.get("map_metadata");
        let expected_sha = map_meta
            .and_then(|m| m.get("source_sha256"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let display_name = map_meta
            .and_then(|m| m.get("display_name"))
            .and_then(|v| v.as_str())
            .unwrap_or("Online Match");

        let mut staged_map_path = map_path
            .filter(|p| !p.trim().is_empty() && Path::new(p).is_file())
            .map(String::from);

        if staged_map_path.is_none()
            && official_scenario_override(host_options, &staged_map_path).is_none()
            && expected_sha.len() == 64
            && !match_id.is_empty()
        {
            if let Ok(dl) = self
                .ensure_match_map_downloaded(
                    &base,
                    &token,
                    vera_bin,
                    Some(ra2_dir),
                    match_id,
                    expected_sha,
                )
                .await
            {
                staged_map_path = Some(dl);
            }
        }

        let scenario_override = official_scenario_override(host_options, &staged_map_path);
        let effective_tournament = tournament.unwrap_or(session_tournament);
        let effective_quick_coop = session_quick_coop && effective_tournament == 0;
        let room_json = launch_room_json(
            game_started,
            host_options,
            effective_tournament,
            effective_quick_coop,
        );
        let room = RelayRoomKeys {
            room: room_json.is_some(),
            cursor: self.session_cursor().await,
            back_to_room: back_to_room.unwrap_or(room_json.is_some()),
        };
        let spawn_ini = build_player_relay_spawn_ini_with_resume_and_scenario(
            game_started,
            host_options,
            &player_id,
            &nickname,
            &base,
            &token,
            None,
            scenario_override,
            room,
        )?;
        let label = format!("Online: {display_name}");

        spawn_engine_managed_with_room(
            app,
            running,
            vera_bin,
            ra2_dir,
            mod_folder,
            Some(&spawn_ini),
            staged_map_path.as_deref(),
            room_json.as_deref(),
            "online",
            &label,
        )
    }

    /// The last lobby event this launcher read on its session: a launched game reads on after it
    /// (`[Relay] Cursor`).
    async fn session_cursor(&self) -> Option<u64> {
        self.session.lock().await.as_ref().map(|sess| sess.cursor)
    }

    /// Recovers an active match via `GET /v1/match/resume?match_id=<UUID>` and relaunches
    /// VERA20k with `[Relay] ResumePings` & `ResumeCursor` (`docs/en/lobby-protocol.md`).
    #[allow(clippy::too_many_arguments)]
    pub async fn resume_online_match(
        &self,
        app: &AppHandle,
        running: &RunningEngine,
        vera_bin: &str,
        ra2_dir: &str,
        mod_folder: Option<&str>,
        match_id: &str,
        game_started: &Value,
        host_options: &Value,
        pings: &[u32],
        map_path: Option<&str>,
        back_to_room: Option<bool>,
        tournament: Option<i32>,
    ) -> Result<LaunchResponse, String> {
        let parsed_uuid = Uuid::parse_str(match_id.trim())
            .map_err(|_| "Invalid match_id UUID for resume.".to_string())?;
        let canonical_id = parsed_uuid.to_string();

        let (base, player_id, nickname, token, session_tournament, session_quick_coop) = {
            let guard = self.session.lock().await;
            let Some(sess) = guard.as_ref() else {
                return Err("Sign in to VERA 20000 Online before resuming a match.".to_string());
            };
            (
                sess.lobby_url.clone(),
                sess.player_id.clone(),
                sess.nickname.clone(),
                sess.token.clone(),
                sess.room_tournament,
                sess.room_quick_coop,
            )
        };

        let res = self
            .http
            .get(format!("{base}/v1/match/resume?match_id={canonical_id}"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .await
            .map_err(|e| format!("Match resume request failed: {e}"))?;
        let st = res.status();
        let txt = res.text().await.unwrap_or_default();
        if !st.is_success() {
            let err = extract_api_error(st, &txt);
            emit_lobby_status_alert(app, st, &txt, &err);
            return Err(err);
        }

        let resumed: Value =
            serde_json::from_str(&txt).map_err(|e| format!("Invalid resume JSON: {e}"))?;
        let resume_cursor = resumed
            .get("cursor")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let new_relay = resumed
            .get("relay")
            .cloned()
            .ok_or_else(|| "Resume response missing fresh relay grant.".to_string())?;

        {
            let mut guard = self.session.lock().await;
            if let Some(sess) = guard.as_mut() {
                if resume_cursor > sess.cursor {
                    sess.cursor = resume_cursor;
                }
            }
        }

        let mut patched_start = game_started.clone();
        if let Some(obj) = patched_start.as_object_mut() {
            obj.insert("match_id".to_string(), Value::String(canonical_id.clone()));
            obj.insert("relay".to_string(), new_relay);
        }

        let map_meta = host_options.get("map_metadata");
        let expected_sha = map_meta
            .and_then(|m| m.get("source_sha256"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let display_name = map_meta
            .and_then(|m| m.get("display_name"))
            .and_then(|v| v.as_str())
            .unwrap_or("Online Match");

        let mut staged_map_path = map_path
            .filter(|p| !p.trim().is_empty() && Path::new(p).is_file())
            .map(String::from);
        if staged_map_path.is_none()
            && official_scenario_override(host_options, &staged_map_path).is_none()
            && expected_sha.len() == 64
        {
            if let Ok(dl) = self
                .ensure_match_map_downloaded(
                    &base,
                    &token,
                    vera_bin,
                    Some(ra2_dir),
                    &canonical_id,
                    expected_sha,
                )
                .await
            {
                staged_map_path = Some(dl);
            }
        }

        let scenario_override = official_scenario_override(host_options, &staged_map_path);
        let resume_cfg = RelayResumeConfig {
            pings: pings.to_vec(),
            cursor: resume_cursor,
        };
        // A returning game plays the room as before it left; it reads after `ResumeCursor`.
        let effective_tournament = tournament.unwrap_or(session_tournament);
        let effective_quick_coop = session_quick_coop && effective_tournament == 0;
        let room_json = launch_room_json(
            game_started,
            host_options,
            effective_tournament,
            effective_quick_coop,
        );
        let room = RelayRoomKeys {
            room: room_json.is_some(),
            cursor: None,
            back_to_room: back_to_room.unwrap_or(room_json.is_some()),
        };
        let spawn_ini = build_player_relay_spawn_ini_with_resume_and_scenario(
            &patched_start,
            host_options,
            &player_id,
            &nickname,
            &base,
            &token,
            Some(&resume_cfg),
            scenario_override,
            room,
        )?;
        let label = format!("Reconnect: {display_name}");

        spawn_engine_managed_with_room(
            app,
            running,
            vera_bin,
            ra2_dir,
            mod_folder,
            Some(&spawn_ini),
            staged_map_path.as_deref(),
            room_json.as_deref(),
            "online",
            &label,
        )
    }

    async fn ensure_match_map_downloaded(
        &self,
        base: &str,
        token: &str,
        vera_bin: &str,
        ra2_dir: Option<&str>,
        match_id: &str,
        sha256: &str,
    ) -> Result<String, String> {
        let sha_lower = sha256.to_ascii_lowercase();
        let cache_dir = app_data_dir().join("online-cache").join("maps");
        fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
        let cached = cache_dir.join(format!("{sha_lower}.map"));
        if cached.is_file() {
            if let Ok(bytes) = fs::read(&cached) {
                if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                    return Ok(cached.to_string_lossy().to_string());
                }
            }
        }

        // Check user's existing VERA20k/Maps and loose files in ra2_dir by SHA-256 first
        let mut local_dirs = vec![vera_data_dir(Some(vera_bin)).join("Maps")];
        if let Some(rd) = ra2_dir.filter(|s| !s.trim().is_empty()) {
            local_dirs.push(PathBuf::from(rd));
        }
        for dir in local_dirs {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_file() {
                        continue;
                    }
                    let is_map_ext = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| {
                            e.eq_ignore_ascii_case("map")
                                || e.eq_ignore_ascii_case("yrm")
                                || e.eq_ignore_ascii_case("mpr")
                        });
                    if !is_map_ext {
                        continue;
                    }
                    if let Ok(bytes) = fs::read(&p) {
                        if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                            return Ok(p.to_string_lossy().to_string());
                        }
                    }
                }
            }
        }

        // Try downloading from library first (single GET), else chunked `/v1/maps/<sha256>?offset=&match_id=`
        if let Ok(r) = self
            .http
            .get(format!("{base}/v1/library/maps/{sha_lower}"))
            .send()
            .await
        {
            if r.status().is_success() {
                if let Ok(bytes) = r.bytes().await {
                    if hex::encode(Sha256::digest(&bytes)) == sha_lower {
                        fs::write(&cached, &bytes).map_err(|e| e.to_string())?;
                        return Ok(cached.to_string_lossy().to_string());
                    }
                }
            }
        }

        // Chunked room/watch download (32,768-byte base64url chunks)
        let mut full_bytes: Vec<u8> = Vec::new();
        let mut offset: u64 = 0;
        for _ in 0..512 {
            let res = self
                .http
                .get(format!(
                    "{base}/v1/maps/{sha_lower}?offset={offset}&match_id={match_id}"
                ))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .send()
                .await
                .map_err(|e| format!("Map chunk request failed: {e}"))?;
            let st = res.status();
            let txt = res.text().await.unwrap_or_default();
            if !st.is_success() {
                return Err(extract_api_error(st, &txt));
            }
            let chunk: Value =
                serde_json::from_str(&txt).map_err(|e| format!("Invalid chunk JSON: {e}"))?;
            let data_b64 = chunk
                .get("data")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(data_b64)
                .map_err(|e| format!("Invalid map chunk base64url: {e}"))?;
            offset += decoded.len() as u64;
            full_bytes.extend_from_slice(&decoded);
            if chunk
                .get("complete")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
            {
                break;
            }
            if decoded.is_empty() {
                break;
            }
        }

        if hex::encode(Sha256::digest(&full_bytes)) != sha_lower {
            return Err("Watch map SHA-256 verification failed".to_string());
        }
        fs::write(&cached, &full_bytes).map_err(|e| e.to_string())?;
        Ok(cached.to_string_lossy().to_string())
    }

    /// The session's relay probe schedule (relay_probes.rs).
    fn probes(&self) -> std::sync::MutexGuard<'_, ProbeSchedule> {
        self.probes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Another relay probe pass up to a minute from now, as after a reconnect
    /// or the lobby clearing the session's reports.
    fn probe_again(&self) {
        self.probes()
            .request_reprobe(Instant::now(), crate::relay_probes::spread());
    }

    /// Starts a relay probe pass when one is due, never while a game starts
    /// or runs.
    fn maybe_probe(&self, app: &AppHandle, base: &str, stop_rx: &watch::Receiver<bool>) {
        if *stop_rx.borrow() {
            return;
        }
        let engine_busy = app.try_state::<RunningEngine>().is_some_and(|r| r.busy());
        let token = self.probes().start_due(Instant::now(), !engine_busy);
        if let Some(token) = token {
            self.spawn_relay_probe_task(app.clone(), base.to_string(), token, stop_rx.clone());
        }
    }

    /// One relay probe pass: fetch the tickets, time the relays, report. It
    /// ends in the schedule however it ends, as a failure unless it says
    /// otherwise.
    fn spawn_relay_probe_task(
        &self,
        app: AppHandle,
        base: String,
        token: String,
        mut stop_rx: watch::Receiver<bool>,
    ) {
        struct PassEnd {
            probes: Arc<std::sync::Mutex<ProbeSchedule>>,
            token: String,
            outcome: PassOutcome,
        }
        impl Drop for PassEnd {
            fn drop(&mut self) {
                self.probes
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .finish(&self.token, self.outcome, Instant::now());
            }
        }
        let probes = Arc::clone(&self.probes);
        let mgr = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut end = PassEnd {
                probes,
                token: token.clone(),
                outcome: PassOutcome::Failed,
            };
            let engine_running = || app.try_state::<RunningEngine>().is_some_and(|r| r.busy());
            if *stop_rx.borrow() || engine_running() {
                return;
            }
            let stop = Arc::new(AtomicBool::new(false));
            let stop_watch = Arc::clone(&stop);
            let watcher_handle = tauri::async_runtime::spawn(async move {
                if !*stop_rx.borrow() {
                    while stop_rx.changed().await.is_ok() {
                        if *stop_rx.borrow() {
                            break;
                        }
                    }
                }
                stop_watch.store(true, Ordering::Release);
            });
            struct AbortOnDrop(Option<tauri::async_runtime::JoinHandle<()>>);
            impl Drop for AbortOnDrop {
                fn drop(&mut self) {
                    if let Some(handle) = self.0.take() {
                        handle.abort();
                    }
                }
            }
            let _watcher_guard = AbortOnDrop(Some(watcher_handle));

            let res = match mgr
                .http
                .get(format!("{base}/v1/relay/probes"))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .timeout(Duration::from_secs(10))
                .send()
                .await
            {
                Ok(r) => r,
                Err(_) => return,
            };
            // A lobby with probes off: none for the rest of the session.
            if res.status() == reqwest::StatusCode::NOT_FOUND {
                end.outcome = PassOutcome::Refused;
                return;
            }
            if !res.status().is_success() || stop.load(Ordering::Acquire) {
                return;
            }
            let txt = res.text().await.unwrap_or_default();
            let Ok(list) = serde_json::from_str::<crate::relay_probes::ProbeListResponse>(&txt)
            else {
                return;
            };
            let mut seen = HashSet::new();
            let targets: Vec<crate::relay_probes::ProbeTarget> = list
                .relays
                .into_iter()
                .filter_map(crate::relay_probes::ProbeTarget::decode)
                .filter(|target| seen.insert(target.address()))
                .take(crate::relay_probes::MAX_PROBED_RELAYS)
                .collect();
            if targets.is_empty() {
                end.outcome = PassOutcome::Done;
                return;
            }
            if stop.load(Ordering::Acquire) || engine_running() {
                return;
            }
            let stop_probe = Arc::clone(&stop);
            let measured = match tokio::task::spawn_blocking(move || {
                crate::relay_probes::probe_relays(&targets, &stop_probe)
            })
            .await
            {
                Ok(results) if !results.is_empty() => results,
                _ => return,
            };
            // A game that began meanwhile: measure again after it.
            if stop.load(Ordering::Acquire) || engine_running() {
                return;
            }

            let cursor = {
                let guard = mgr.session.lock().await;
                match guard.as_ref() {
                    Some(sess) if sess.token == token => sess.cursor,
                    _ => return,
                }
            };

            let body =
                crate::relay_probes::report_body(Uuid::new_v4().to_string(), cursor, &measured);
            let cmd_res = match mgr
                .http
                .post(format!("{base}/v1/commands"))
                .header(AUTHORIZATION, format!("Bearer {token}"))
                .json(&body)
                .timeout(Duration::from_secs(10))
                .send()
                .await
            {
                Ok(r) => r,
                Err(_) => return,
            };
            // The lobby refused the report itself: another would fare no better.
            if cmd_res.status() == reqwest::StatusCode::BAD_REQUEST {
                end.outcome = PassOutcome::Refused;
                return;
            }
            if !cmd_res.status().is_success() {
                return;
            }
            end.outcome = PassOutcome::Done;
            let Ok(parsed) = cmd_res.json::<Value>().await else {
                return;
            };
            let mut raw_events = parsed
                .get("events")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            if crate::relay_probes::take_probes_cleared(&mut raw_events) {
                mgr.probe_again();
            }
            let new_cursor = parsed
                .get("cursor")
                .and_then(|v| v.as_u64())
                .unwrap_or(cursor);
            let (still_same_session, fresh_events, effective_cursor) = {
                let mut guard = mgr.session.lock().await;
                if let Some(sess) = guard.as_mut() {
                    if sess.token == token {
                        let prev = sess.cursor;
                        if new_cursor > sess.cursor {
                            sess.cursor = new_cursor;
                        }
                        let fresh: Vec<Value> = raw_events
                            .into_iter()
                            .filter(|ev| {
                                ev.get("sequence")
                                    .and_then(|s| s.as_u64())
                                    .is_none_or(|seq| seq > prev)
                            })
                            .collect();
                        update_session_from_events(sess, &fresh);
                        (true, fresh, sess.cursor)
                    } else {
                        (false, Vec::new(), 0)
                    }
                } else {
                    (false, Vec::new(), 0)
                }
            };
            if !still_same_session {
                return;
            }
            if !fresh_events.is_empty() {
                let _ = app.emit(
                    "lobby-events",
                    &LobbyEventsPayload {
                        events: fresh_events,
                        cursor: effective_cursor,
                    },
                );
            }
            // Refresh room list snapshot so room pings immediately reflect measured RTTs.
            if let Ok(snap) = mgr.fetch_snapshot_internal().await {
                let _ = app.emit("lobby-snapshot", &snap);
            }
        });
    }

    async fn spawn_stream_worker(
        &self,
        app: AppHandle,
        session_base: String,
    ) -> watch::Receiver<bool> {
        if let Some(old) = self.stop_tx.lock().await.take() {
            let _ = old.send(true);
        }
        let (tx, mut rx) = watch::channel(false);
        let initial_stop_rx = tx.subscribe();
        *self.stop_tx.lock().await = Some(tx);

        let mgr = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut backoff_secs = 5u64;
            // The snapshot refresh also starts relay probe passes as they come
            // due (`maybe_probe`), while the lobby answers.
            let mut snapshot_tick = tokio::time::interval(Duration::from_secs(5));
            // A stream that was up has dropped: probe again once it is back.
            // A first connect that fails is not one; sign-in already probed.
            let mut ws_disconnected = false;

            loop {
                if *rx.borrow() {
                    break;
                }
                let sess_opt = mgr.session.lock().await.clone();
                let Some(sess) = sess_opt else {
                    break;
                };

                let ws_url = match build_events_ws_url(&sess.lobby_url, sess.cursor) {
                    Ok(u) => u,
                    Err(_) => break,
                };

                let mut req_ok = ws_url.into_client_request();
                if let Ok(ref mut r) = req_ok {
                    if let Ok(hv) = HeaderValue::from_str(&format!("Bearer {}", sess.token)) {
                        r.headers_mut().insert("Authorization", hv);
                    }
                }

                let ws_connect = match req_ok {
                    Ok(r) => tokio_tungstenite::connect_async(r).await,
                    Err(e) => Err(e),
                };

                match ws_connect {
                    Ok((ws_stream, _)) => {
                        backoff_secs = 5;
                        mgr.set_stream_mode(&app, "ws").await;
                        if ws_disconnected {
                            mgr.probe_again();
                        }
                        let (mut ws_tx, mut ws_rx) = ws_stream.split();
                        let mut ack_tick = tokio::time::interval(Duration::from_secs(15));
                        ack_tick.tick().await; // skip immediate tick

                        loop {
                            tokio::select! {
                                _ = rx.changed() => {
                                    if *rx.borrow() {
                                        let _ = ws_tx.close().await;
                                        return;
                                    }
                                }
                                _ = ack_tick.tick() => {
                                    let cur = mgr.session.lock().await.as_ref().map(|s| s.cursor).unwrap_or(0);
                                    let ack_msg = json!({ "ack": cur }).to_string();
                                    if ws_tx.send(Message::Text(ack_msg.into())).await.is_err() {
                                        break;
                                    }
                                }
                                _ = snapshot_tick.tick() => {
                                    if let Ok(snap) = mgr.fetch_snapshot_internal().await {
                                        let _ = app.emit("lobby-snapshot", &snap);
                                        mgr.maybe_probe(&app, &session_base, &rx);
                                    }
                                }
                                maybe_msg = ws_rx.next() => {
                                    match maybe_msg {
                                        Some(Ok(Message::Text(txt))) => {
                                            if let Ok(parsed) = serde_json::from_str::<Value>(&txt) {
                                                mgr.deliver_polled_frame(&app, parsed).await;
                                            }
                                        }
                                        Some(Ok(Message::Ping(p))) => {
                                            let _ = ws_tx.send(Message::Pong(p)).await;
                                        }
                                        Some(Ok(Message::Close(frame))) => {
                                            let code = frame.as_ref().map(|f| u16::from(f.code)).unwrap_or(1000);
                                            if code == 4401 || code == 4000 {
                                                // Unauthorized or replaced by another login
                                                let base = sess.lobby_url.clone();
                                                let reason = frame.as_ref().map(|f| f.reason.to_string());
                                                *mgr.session.lock().await = None;
                                                let st = status_from_session(&None, &base, reason);
                                                let _ = app.emit("lobby-status", &st);
                                                return;
                                            }
                                            break;
                                        }
                                        Some(Err(_)) | None => break,
                                        _ => {}
                                    }
                                }
                            }
                        }
                        ws_disconnected = true;
                    }
                    Err(_) => {
                        // Fall back to HTTP polling during reconnect window
                        mgr.set_stream_mode(&app, "poll").await;
                        let deadline = tokio::time::Instant::now() + Duration::from_secs(backoff_secs);
                        let mut poll_tick = tokio::time::interval(Duration::from_secs(2));
                        while tokio::time::Instant::now() < deadline {
                            tokio::select! {
                                _ = rx.changed() => {
                                    if *rx.borrow() { return; }
                                }
                                _ = poll_tick.tick() => {
                                    if mgr.poll_events_once(&app).await.is_err() {
                                        return;
                                    }
                                }
                                _ = snapshot_tick.tick() => {
                                    if let Ok(snap) = mgr.fetch_snapshot_internal().await {
                                        let _ = app.emit("lobby-snapshot", &snap);
                                        mgr.maybe_probe(&app, &session_base, &rx);
                                    }
                                }
                            }
                        }
                        backoff_secs = (backoff_secs * 2).min(60);
                    }
                }
            }
        });
        initial_stop_rx
    }

    async fn set_stream_mode(&self, app: &AppHandle, mode: &str) {
        let guard = {
            let mut g = self.session.lock().await;
            if let Some(s) = g.as_mut() {
                s.stream_mode = mode.to_string();
            }
            g.clone()
        };
        if let Some(ref s) = guard {
            let st = status_from_session(&guard, &s.lobby_url, None);
            let _ = app.emit("lobby-status", &st);
        }
    }

    async fn deliver_polled_frame(&self, app: &AppHandle, parsed: Value) {
        let mut events = parsed
            .get("events")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        if crate::relay_probes::take_probes_cleared(&mut events) {
            self.probe_again();
        }
        let new_cursor = parsed.get("cursor").and_then(|v| v.as_u64()).unwrap_or(0);
        {
            let mut guard = self.session.lock().await;
            if let Some(sess) = guard.as_mut() {
                if new_cursor > sess.cursor {
                    sess.cursor = new_cursor;
                }
                update_session_from_events(sess, &events);
            }
        }
        if !events.is_empty() {
            let _ = app.emit(
                "lobby-events",
                &LobbyEventsPayload {
                    events,
                    cursor: new_cursor,
                },
            );
        }
    }

    pub async fn resume_match(&self, app: &AppHandle, match_id: &str) -> Result<Value, String> {
        let trimmed = match_id.trim();
        if trimmed.is_empty() {
            return Err("Match ID is required to resume.".to_string());
        }
        let (base, token, cursor) = {
            let guard = self.session.lock().await;
            let Some(sess) = guard.as_ref() else {
                return Err("Sign in to VERA 20000 Online before resuming a match.".to_string());
            };
            (sess.lobby_url.clone(), sess.token.clone(), sess.cursor)
        };
        let res = self
            .http
            .get(format!("{base}/v1/match/resume"))
            .query(&[("match_id", trimmed)])
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .await
            .map_err(|e| format!("Failed to reach /v1/match/resume: {e}"))?;
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(extract_api_error(status, &body));
        }
        let parsed: Value = serde_json::from_str(&body)
            .map_err(|e| format!("Invalid /v1/match/resume JSON: {e}"))?;
        let (new_cursor, event) = parse_match_resume_response(&parsed, trimmed, cursor)?;
        {
            let mut guard = self.session.lock().await;
            if let Some(sess) = guard.as_mut() {
                if new_cursor > sess.cursor {
                    sess.cursor = new_cursor;
                }
                sess.active_match_id = Some(trimmed.to_string());
            }
        }
        let _ = app.emit(
            "lobby-events",
            &LobbyEventsPayload {
                events: vec![event],
                cursor: new_cursor,
            },
        );
        Ok(parsed)
    }

    async fn poll_events_once(&self, app: &AppHandle) -> Result<(), String> {
        let (base, token, cursor, active_match_id) = {
            let guard = self.session.lock().await;
            let Some(sess) = guard.as_ref() else {
                return Err("signed_out".to_string());
            };
            (
                sess.lobby_url.clone(),
                sess.token.clone(),
                sess.cursor,
                sess.active_match_id.clone(),
            )
        };

        let res = self
            .http
            .get(format!("{base}/v1/events?after={cursor}"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .send()
            .await;
        if let Ok(r) = res {
            let st = r.status();
            if st == reqwest::StatusCode::UNAUTHORIZED {
                *self.session.lock().await = None;
                let status_ev = status_from_session(&None, &base, Some("Session expired".to_string()));
                let _ = app.emit("lobby-status", &status_ev);
                return Err("unauthorized".to_string());
            }
            if st == reqwest::StatusCode::GONE {
                if let Some(mid) = active_match_id {
                    if self.resume_match(app, &mid).await.is_ok() {
                        return Ok(());
                    }
                }
                // Cursor evicted outside an active match, or match resume failed:
                // terminate the stale session cleanly instead of looping on 410 GONE.
                *self.session.lock().await = None;
                let status_ev = status_from_session(
                    &None,
                    &base,
                    Some("Session cursor expired — please reconnect".to_string()),
                );
                let _ = app.emit("lobby-status", &status_ev);
                return Err("cursor_expired".to_string());
            }
            if st == reqwest::StatusCode::UPGRADE_REQUIRED {
                let txt = r.text().await.unwrap_or_default();
                let err = extract_api_error(st, &txt);
                emit_lobby_status_alert(app, st, &txt, &err);
                return Ok(());
            }
            if st.is_success() {
                if let Ok(parsed) = r.json::<Value>().await {
                    self.deliver_polled_frame(app, parsed).await;
                }
            }
        }
        Ok(())
    }
}

pub fn parse_match_resume_response(
    value: &Value,
    expected_match_id: &str,
    current_cursor: u64,
) -> Result<(u64, Value), String> {
    let match_id = value
        .get("match_id")
        .and_then(|v| v.as_str())
        .ok_or("match resume response missing match_id")?;
    if match_id != expected_match_id {
        return Err("match resume returned a different match_id".to_string());
    }
    let cursor = value
        .get("cursor")
        .and_then(|v| v.as_u64())
        .ok_or("match resume response missing cursor")?;
    if cursor < current_cursor {
        return Err("match resume cursor regressed".to_string());
    }
    let relay = value
        .get("relay")
        .filter(|v| v.is_object())
        .ok_or("match resume response missing relay grant")?;
    let event = json!({
        "sequence": cursor,
        "kind": "relay_renewed",
        "payload": {
            "match_id": match_id,
            "relay": relay,
        }
    });
    Ok((cursor, event))
}

pub fn is_safe_catalog_filename(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') || name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(|c| c.is_control())
    {
        return false;
    }
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("map")
                || ext.eq_ignore_ascii_case("yrm")
                || ext.eq_ignore_ascii_case("mpr")
        })
}

fn build_online_map_preview_url(base_url: &str, sha256: &str) -> Option<String> {
    let sha_lower = sha256.trim().to_ascii_lowercase();
    if sha_lower.len() != 64 || !sha_lower.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let base = base_url.trim().trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("http://")) {
        return None;
    }
    Some(format!("{base}/v1/library/previews/{sha_lower}.png"))
}

fn find_installed_catalog_map_path(
    installed_files: &HashMap<String, (u64, PathBuf)>,
    file_name: &str,
    sha256: &str,
    byte_length: u64,
) -> Option<PathBuf> {
    let exact_key = file_name.to_ascii_lowercase();
    let stem_lower = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name)
        .to_ascii_lowercase();
    let stem_map_key = format!("{stem_lower}.map");
    let sha_lower = sha256.trim().to_ascii_lowercase();
    let sha_suffix_key =
        (sha_lower.len() == 64 && sha_lower.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| format!("{stem_lower}-{}.map", &sha_lower[..8]));

    // Prefer content-disambiguated `<stem>-<sha8>.map` ahead of exact/stem names so colliding maps match accurately.
    let candidates = [sha_suffix_key, Some(exact_key), Some(stem_map_key)];
    for key in candidates.into_iter().flatten() {
        if let Some((len, path)) = installed_files.get(&key) {
            if byte_length == 0 || *len == byte_length {
                return Some(path.clone());
            }
        }
    }
    None
}

fn choose_map_save_path(maps_dir: &Path, file_name: &str, sha256: &str, bytes: &[u8]) -> PathBuf {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("map");
    let primary = maps_dir.join(format!("{stem}.map"));
    if primary.is_file() {
        if let Ok(existing) = fs::read(&primary) {
            if existing == bytes {
                return primary;
            }
        }
        return maps_dir.join(format!("{stem}-{}.map", &sha256[..8]));
    }
    primary
}

fn bool_yes_no(v: bool) -> &'static str {
    if v {
        "Yes"
    } else {
        "No"
    }
}

/// Builds a `spawn.ini` for watching a live Cloudflare relay match from a `watch_started` payload.
///
/// Per `docs/en/spawn.md` ("Watching"), the watcher's `spawn.ini` matches source 0's exact
/// `[Settings]`, `[OtherK]`, `[IsSpectator]`, AI rows, `[SpawnLocations]`, and `[HouseTeams]`,
/// differing only in `[Relay]` (`PlayerId` is the watcher's UUID, `Ticket` is the v3 watch
/// ticket, and `Federation`/`Resume*` are omitted).
#[cfg(test)]
pub fn build_watch_spawn_ini(
    watch_payload: &Value,
    watcher_player_id: &str,
    service_url: &str,
    token: &str,
) -> Result<String, String> {
    build_watch_spawn_ini_with_scenario(
        watch_payload,
        watcher_player_id,
        service_url,
        token,
        None,
        RelayRoomKeys::default(),
    )
}

pub fn build_watch_spawn_ini_with_scenario(
    watch_payload: &Value,
    watcher_player_id: &str,
    service_url: &str,
    token: &str,
    scenario_override: Option<&str>,
    room: RelayRoomKeys,
) -> Result<String, String> {
    let host_options = watch_payload
        .get("options")
        .ok_or("watch_started missing options")?;
    if host_options.get("launch").is_none() {
        return Err("watch_started missing options.launch".to_string());
    }
    build_relay_spawn_ini_inner(
        watch_payload,
        host_options,
        watcher_player_id,
        None,
        service_url,
        token,
        true,
        None,
        scenario_override,
        room,
    )
}

pub fn format_quick_match_request(country_idx: i32, color_idx: i32) -> String {
    format!(
        "Match COU={country_idx}, COL={color_idx}, MBR=1, RAT=0, RES=0, ADR=0, NAT=0, PRT=0"
    )
}

/// What a relay launch's `[Relay]` adds for its online room (VERA20k `docs/en/spawn.md`,
/// "Online rooms"): `Room`, naming the room file staged beside `spawn.ini` ([`ROOM_FILE`]), and
/// `Cursor`, the last lobby event the launcher read on the session, so the game reads on after
/// it. A resumed game reads after its `ResumeCursor` instead.
#[derive(Debug, Default, Clone, Copy)]
pub struct RelayRoomKeys {
    pub room: bool,
    pub cursor: Option<u64>,
    pub back_to_room: bool,
}

fn find_watch_started_payload(events: &[Value], match_id: &str) -> Option<Value> {
    events
        .iter()
        .filter(|e| e.get("kind").and_then(|k| k.as_str()) == Some("watch_started"))
        .filter_map(|e| e.get("payload"))
        .rfind(|p| p.get("match_id").and_then(|v| v.as_str()) == Some(match_id))
        .cloned()
}

fn record_watch_started_events(store: &mut HashMap<String, Value>, events: &[Value]) {
    for ev in events {
        if ev.get("kind").and_then(|k| k.as_str()) != Some("watch_started") {
            continue;
        }
        let Some(payload) = ev.get("payload") else {
            continue;
        };
        let Some(mid) = payload
            .get("match_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if store.len() >= 16 && !store.contains_key(mid) {
            store.clear();
        }
        store.insert(mid.to_string(), payload.clone());
    }
}

/// Update session-tracked match and room start-term state (`room_tournament`,
/// `room_quick_coop`, `active_match_id`, `watch_started`) from lobby events.
fn update_session_from_events(sess: &mut ActiveSession, events: &[Value]) {
    record_watch_started_events(&mut sess.watch_started, events);
    for ev in events {
        let kind = ev.get("kind").and_then(|k| k.as_str()).unwrap_or("");
        let payload = ev.get("payload");
        match kind {
            "created" | "joined" | "room_reopened" => {
                if kind == "room_reopened" {
                    sess.active_match_id = None;
                }
                if payload
                    .and_then(|p| p.get("visit"))
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    continue;
                }
                let channel = payload.and_then(|p| p.get("channel"));
                let ch_kind = channel.and_then(|c| c.get("kind")).and_then(Value::as_u64);
                if ch_kind == Some(41) {
                    let tournament = channel
                        .and_then(|c| c.get("tournament"))
                        .and_then(Value::as_i64)
                        .and_then(|v| i32::try_from(v).ok())
                        .unwrap_or(0);
                    let game_flags = channel
                        .and_then(|c| c.get("game_flags"))
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    sess.room_tournament = tournament;
                    // Quick Co-op rooms set GAME_QUICK_MATCH (`0x800`) with `tournament == 0`
                    // (`docs/en/lobby-protocol.md`, `shell_wol::lobby::runners`).
                    sess.room_quick_coop =
                        (game_flags & u64::from(GAME_QUICK_MATCH_FLAG)) != 0 && tournament == 0;
                } else if ch_kind.is_some() {
                    sess.room_tournament = 0;
                    sess.room_quick_coop = false;
                }
            }
            "game_started" => {
                if let Some(mid) = payload
                    .and_then(|p| p.get("match_id"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                {
                    sess.active_match_id = Some(mid.to_string());
                }
            }
            "channel_left" | "kicked" => {
                sess.active_match_id = None;
                sess.room_tournament = 0;
                sess.room_quick_coop = false;
            }
            _ => {}
        }
    }
}

/// The room file the game reads (VERA20k `docs/en/spawn.md`, "Online rooms"): the room's
/// `official_ruleset`, `options`, and optional WOL start terms (`tournament`, `quick_coop`)
/// as the lobby sent them, from an `options`, `game_started` or `watch_started` payload.
pub fn room_file_json(room: &Value) -> Result<String, String> {
    let ruleset = room
        .get("official_ruleset")
        .filter(|v| v.is_object())
        .ok_or("The lobby sent this room no official ruleset.")?;
    let options = room
        .get("options")
        .filter(|v| v.get("launch").is_some_and(Value::is_object))
        .ok_or("The lobby sent this room no game options.")?;
    let mut doc = json!({ "official_ruleset": ruleset, "options": options });
    if let Some(tournament) = room
        .get("tournament")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .filter(|&v| v != 0)
    {
        doc["tournament"] = json!(tournament);
    }
    if room.get("quick_coop").and_then(Value::as_bool) == Some(true) {
        doc["quick_coop"] = json!(true);
    }
    Ok(doc.to_string())
}

/// The room file for a launch. A watcher's `watch_started` payload carries the room's options,
/// official ruleset, `tournament`, and `quick_coop` as the match froze them; a player's
/// `game_started` carries only the ruleset, so `host_options` and the room's channel terms
/// stand in. `None` from a lobby that pins no official ruleset: the game then plays as before.
fn launch_room_json(
    event: &Value,
    host_options: &Value,
    fallback_tournament: i32,
    fallback_quick_coop: bool,
) -> Option<String> {
    let official_ruleset = event.get("official_ruleset")?;
    let options = event.get("options").unwrap_or(host_options);
    let mut doc = json!({ "official_ruleset": official_ruleset, "options": options });
    let tournament = event
        .get("tournament")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(fallback_tournament);
    if tournament != 0 {
        doc["tournament"] = json!(tournament);
    }
    let quick_coop = event
        .get("quick_coop")
        .and_then(Value::as_bool)
        .unwrap_or(fallback_quick_coop);
    if quick_coop {
        doc["quick_coop"] = json!(true);
    }
    room_file_json(&doc).ok()
}

/// Why a room probe failed when the player's game is too old for rooms: it refuses the probe's
/// room arguments, or reports no `room`.
const GAME_WITHOUT_ROOMS: &str =
    "This VERA20k build cannot play VERA 20000 Online rooms: update the game.";

/// `vera20k --probe` with the room file the game reads ([room_file_json]), written to a scratch
/// file. Besides reporting what the game will tell the room, the probe fetches the room's
/// official ruleset from the lobby into the game's cache when it lacks it, which a launched game
/// needs: it downloads nothing itself (VERA20k `docs/en/spawn.md`, "Online rooms"). Returns the
/// report and its `room` ([probed_room_agreement]).
fn run_room_probe(
    vera_bin: &str,
    ra2_dir: Option<&str>,
    mod_folder: Option<&str>,
    map_path: Option<&str>,
    room_json: &str,
    service_url: &str,
) -> Result<(Value, (String, String, String)), String> {
    let dir = crate::config::app_data_dir().join("probe-rooms");
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create {}: {e}", dir.display()))?;
    let file = dir.join(format!("{}.json", Uuid::new_v4()));
    fs::write(&file, room_json).map_err(|e| format!("Failed to write room file: {e}"))?;
    let probed = run_probe_with_room(
        vera_bin,
        ra2_dir,
        mod_folder,
        map_path,
        Some(&ProbeRoom {
            file: &file,
            service_url,
        }),
    );
    let _ = fs::remove_file(&file);
    let probe = probed.map_err(|e| room_probe_error(&e))?;
    let agreement = probe
        .get("room")
        .and_then(probed_room_agreement)
        .ok_or(GAME_WITHOUT_ROOMS)?;
    Ok((probe, agreement))
}

/// A failed room probe's message: [GAME_WITHOUT_ROOMS] for a build that refuses the room's
/// arguments (`unexpected probe argument "--room"`), else the game's own.
fn room_probe_error(error: &str) -> String {
    if error.contains("unexpected probe argument") {
        GAME_WITHOUT_ROOMS.to_string()
    } else {
        error.to_string()
    }
}

/// What the game reads for a map without a `[Digest]` `1=` entry.
const MAP_WITHOUT_DIGEST: &str = "No digest here mate. Nope.";

fn create_room_payload(
    trimmed_name: &str,
    max_users: u32,
    password: &str,
    ranked: bool,
    tournament: u32,
    quick_match: bool,
) -> Value {
    let game_flags = if quick_match {
        GAME_QUICK_MATCH_FLAG
    } else {
        0
    };
    let mut payload = json!({
        "channel": {
            "kind": 41,
            "max_users": max_users.clamp(1, 30),
            "users": 1,
            "tournament": tournament,
            "flags": 0,
            "game_flags": game_flags,
            "ping": 0,
            "name": trimmed_name,
            "ex_info": ROOM_EX_INFO,
        },
        "key": password,
    });
    // Spec: a ticked Ranked box sends nothing; unticking sends `ranked: false`.
    if !ranked {
        payload["ranked"] = json!(false);
    }
    payload
}

/// Prefers `map.digest` reported directly by `vera20k --probe` (which covers both retail MIX/MMX/YRO
/// maps and loose files with exact INI-parser parity), falling back to the loose-file
/// [`map_digest_entry`] scan for older engine binaries that do not emit `map.digest`.
fn resolve_probed_map_digest(map_obj: Option<&Value>, file_digest: String) -> String {
    map_obj
        .and_then(|m| m.get("digest"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or(file_digest)
}

/// The map's `[Digest]` `1=` entry, read as the game reads it for a room's map: an in-game player
/// refuses the room's map, local or downloaded, when the room's `map_metadata.digest` differs.
/// Used as a fallback for loose files when an older engine build's probe does not report
/// `map.digest`. Like the game's INI reader: the text ends at the file's last LF
/// and each byte is one character. A line loses its CR bytes, keeps at most 511 characters and
/// ends at a NUL. A section name is matched exactly. An entry ends at its first `;` and its first
/// `=` splits it, each side trimmed ([native_trim]); an empty side makes no entry. The value
/// keeps at most 31 characters, then is trimmed again. Where a map repeats the section or the
/// entry, this reads the first, and the game's index may pick another.
fn map_digest_entry(bytes: &[u8]) -> String {
    let complete = bytes
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(&[][..], |end| &bytes[..=end]);
    let text: String = complete.iter().map(|&byte| char::from(byte)).collect();
    let mut in_digest = false;
    for physical in text.split('\n') {
        let line: String = physical.chars().filter(|&c| c != '\r').take(511).collect();
        let line = line.split('\0').next().unwrap_or_default();
        let trimmed = native_trim(line);
        if trimmed.starts_with('[') {
            if let Some(end) = trimmed.find(']') {
                in_digest = &trimmed[1..end] == "Digest";
                continue;
            }
        }
        if !in_digest {
            continue;
        }
        let entry = line
            .split_once(';')
            .map_or(line, |(head, _)| native_trim(head));
        let Some((key, value)) = entry.split_once('=') else {
            continue;
        };
        let value = native_trim(value);
        if native_trim(key) == "1" && !value.is_empty() {
            let cut: String = value.chars().take(31).collect();
            return native_trim(&cut).to_string();
        }
    }
    MAP_WITHOUT_DIGEST.to_string()
}

/// The game's INI trim: drop the leading characters up to space, then clear trailing ones until
/// one is kept or the character at the old start offset has been cleared, so `"  x  "` keeps
/// `"x "` and `"  1 "` stays `"1 "`.
fn native_trim(s: &str) -> &str {
    let leading = s.chars().take_while(|&c| c <= ' ').count();
    let text = &s[leading..];
    let trimmed = text.trim_end_matches(|c: char| c <= ' ');
    if leading == 0 {
        return trimmed;
    }
    let chars = text.chars().count();
    let kept = trimmed.chars().count();
    let end = match leading.cmp(&chars) {
        std::cmp::Ordering::Less => kept.max(leading),
        std::cmp::Ordering::Equal => chars,
        std::cmp::Ordering::Greater => kept,
    };
    text.char_indices()
        .nth(end)
        .map_or(text, |(at, _)| &text[..at])
}

/// The map's start count from the probe's report, which gives it beside `map`, not in it.
fn probed_max_start_waypoints(probe: &Value) -> u32 {
    probe
        .get("max_start_waypoints")
        .or_else(|| probe.get("map").and_then(|m| m.get("max_start_waypoints")))
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(8)
}

/// `room` in the probe's report: the rules digest, official ruleset version and official ruleset
/// digest the game will tell the room, which `ready`, `map_status` and `start` send.
fn probed_room_agreement(room: &Value) -> Option<(String, String, String)> {
    let field = |key: &str| {
        room.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from)
    };
    Some((
        field("rules_digest")?,
        field("official_rules_version")?,
        field("official_rules_digest")?,
    ))
}

fn parse_start_pos(val: Option<&Value>) -> i64 {
    let Some(v) = val else { return -2 };
    if let Some(n) = v.as_i64() {
        return n;
    }
    if let Some(obj) = v.as_object() {
        if let Some(pos) = obj.get("Position").and_then(|x| x.as_i64()) {
            return pos;
        }
    }
    -2
}

fn parse_team_idx(val: Option<&Value>) -> Option<i64> {
    let v = val?;
    if let Some(n) = v.as_i64() {
        return (n >= 0).then_some(n);
    }
    if let Some(obj) = v.as_object() {
        if let Some(t) = obj.get("Team").and_then(|x| x.as_i64()) {
            return (t >= 0).then_some(t);
        }
    }
    None
}

fn parse_ai_difficulty(val: Option<&Value>) -> i64 {
    match val.and_then(|v| v.as_str()) {
        Some("Hard") | Some("Brutal") => 0,
        Some("Medium") | Some("Normal") => 1,
        Some("Easy") => 2,
        _ => val.and_then(|v| v.as_i64()).unwrap_or(1),
    }
}

#[cfg(test)]
pub fn build_player_relay_spawn_ini(
    game_started: &Value,
    host_options: &Value,
    local_player_id: &str,
    local_nickname: &str,
    service_url: &str,
    token: &str,
) -> Result<String, String> {
    build_player_relay_spawn_ini_with_resume(
        game_started,
        host_options,
        local_player_id,
        local_nickname,
        service_url,
        token,
        None,
        RelayRoomKeys::default(),
    )
}

fn is_windows_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "CONIN$" | "CONOUT$" | "PRN" | "AUX" | "NUL"
    ) {
        return true;
    }
    let bytes = upper.as_bytes();
    bytes.len() == 4
        && (bytes.starts_with(b"COM") || bytes.starts_with(b"LPT"))
        && bytes[3].is_ascii_digit()
}

fn is_bare_logical_map_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed == name
        && !trimmed.chars().any(|c| c.is_control())
        && !trimmed.contains(['/', '\\', ':'])
        && trimmed != "."
        && trimmed != ".."
        && !trimmed.eq_ignore_ascii_case("spawnmap.ini")
        && !is_windows_reserved_device_name(trimmed)
}

fn official_scenario_override<'a>(
    host_options: &'a Value,
    staged_map_path: &Option<String>,
) -> Option<&'a str> {
    if staged_map_path.is_some() {
        return None;
    }
    let is_official_map = host_options
        .get("map_metadata")
        .and_then(|m| m.get("official"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if !is_official_map {
        return None;
    }
    host_options
        .get("launch")
        .and_then(|l| l.get("selected_map_file"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| is_bare_logical_map_name(s))
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn build_player_relay_spawn_ini_with_resume(
    game_started: &Value,
    host_options: &Value,
    local_player_id: &str,
    local_nickname: &str,
    service_url: &str,
    token: &str,
    resume: Option<&RelayResumeConfig>,
    room: RelayRoomKeys,
) -> Result<String, String> {
    build_player_relay_spawn_ini_with_resume_and_scenario(
        game_started,
        host_options,
        local_player_id,
        local_nickname,
        service_url,
        token,
        resume,
        None,
        room,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_player_relay_spawn_ini_with_resume_and_scenario(
    game_started: &Value,
    host_options: &Value,
    local_player_id: &str,
    local_nickname: &str,
    service_url: &str,
    token: &str,
    resume: Option<&RelayResumeConfig>,
    scenario_override: Option<&str>,
    room: RelayRoomKeys,
) -> Result<String, String> {
    build_relay_spawn_ini_inner(
        game_started,
        host_options,
        local_player_id,
        Some(local_nickname),
        service_url,
        token,
        false,
        resume,
        scenario_override,
        room,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_relay_spawn_ini_inner(
    event_payload: &Value,
    host_options: &Value,
    relay_player_id: &str,
    local_nickname: Option<&str>,
    service_url: &str,
    token: &str,
    is_watch: bool,
    resume: Option<&RelayResumeConfig>,
    scenario_override: Option<&str>,
    room: RelayRoomKeys,
) -> Result<String, String> {
    let kind_label = if is_watch { "watch_started" } else { "game_started" };
    let match_id = event_payload
        .get("match_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("{kind_label} missing match_id"))?;
    // The lobby draws an unsigned 32-bit seed, while spawn.ini's `Seed` is a signed 32-bit
    // integer: written as one, the game reads back the same bits. Above 2^31-1 it refuses
    // the launch.
    let seed = event_payload
        .get("seed")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32 as i32;
    let version = event_payload
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let rules_digest = event_payload
        .get("rules_digest")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let relay = event_payload
        .get("relay")
        .ok_or_else(|| format!("{kind_label} missing relay grant"))?;
    let address = relay
        .get("address")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing address")?;
    let ticket = relay
        .get("ticket")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing ticket")?;
    let packet_key = relay
        .get("packet_key")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing packet_key")?;
    let payload_key = relay
        .get("payload_key")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing payload_key")?;
    let cert = relay
        .get("ordering_certificate")
        .and_then(|v| v.as_str())
        .ok_or("relay grant missing ordering_certificate")?;
    let federation = if is_watch {
        None
    } else {
        relay.get("federation").and_then(|v| v.as_str())
    };

    let users = event_payload
        .get("users")
        .and_then(|v| v.as_array())
        .ok_or_else(|| format!("{kind_label} missing users"))?;
    if users.is_empty() {
        return Err(format!("{kind_label} has no users"));
    }

    let launch = host_options.get("launch").unwrap_or(host_options);
    let opts = launch.get("options").unwrap_or(launch);
    let mode_id = launch
        .get("mode")
        .and_then(|m| m.get("id"))
        .and_then(|v| v.as_i64())
        .or_else(|| opts.get("game_mode").and_then(|v| v.as_i64()))
        .unwrap_or(1);
    let humans = launch
        .get("humans")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let opponents = launch
        .get("opponents")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let expected_map_digest = host_options
        .get("map_metadata")
        .and_then(|m| m.get("source_sha256"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    // Map human slot metadata by canonical name (case-insensitive), falling back to index.
    let find_human = |name: &str, idx: usize| -> Option<&Value> {
        humans
            .iter()
            .find(|h| {
                h.get("name")
                    .and_then(|n| n.as_str())
                    .map(|n| n.eq_ignore_ascii_case(name))
                    .unwrap_or(false)
            })
            .or_else(|| humans.get(idx))
    };

    // Sort users by ascending source_index
    let mut sorted_users: Vec<(u64, String, Option<String>)> = users
        .iter()
        .enumerate()
        .map(|(i, u)| {
            let src = u
                .get("source_index")
                .and_then(|v| v.as_u64())
                .unwrap_or(i as u64);
            let name = u
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Player")
                .to_string();
            let pid = u.get("player_id").and_then(|v| v.as_str()).map(String::from);
            (src, name, pid)
        })
        .collect();
    sorted_users.sort_by_key(|(src, _, _)| *src);

    let local_pos = if is_watch {
        // Watchers always stand in source 0's seat (docs/en/spawn.md).
        0
    } else {
        let local_source_from_grant = relay.get("source_index").and_then(|v| v.as_u64());
        sorted_users
            .iter()
            .position(|(src, name, pid)| {
                local_source_from_grant == Some(*src)
                    || pid.as_deref() == Some(relay_player_id)
                    || local_nickname.is_some_and(|n| name.eq_ignore_ascii_case(n))
            })
            .unwrap_or(0)
    };

    let (local_src, ref local_name, _) = sorted_users[local_pos];
    let local_h = find_human(local_name, local_pos);
    let extract_slot = |h: Option<&Value>, fallback_color: u64| -> (u64, u64, bool, i64, Option<i64>) {
        let slot = h.and_then(|x| x.get("slot")).or(h);
        let side = slot
            .and_then(|s| s.get("country").or_else(|| s.get("side")))
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let color = slot
            .and_then(|s| s.get("color_index").or_else(|| s.get("color")))
            .and_then(|v| v.as_u64())
            .unwrap_or(fallback_color);
        let is_observer = h
            .and_then(|x| x.get("role"))
            .map(|r| r.as_str() == Some("Observer"))
            .unwrap_or(false);
        // Spectators must never carry a start location or team (`cncnet_spawn.rs:691,780`).
        let start = if is_observer {
            -2
        } else {
            parse_start_pos(slot.and_then(|s| s.get("start_position")))
        };
        let team = if is_observer {
            None
        } else {
            parse_team_idx(slot.and_then(|s| s.get("team")))
        };
        (side, color, is_observer, start, team)
    };

    let (my_side, my_color, my_obs, my_start, my_team) = extract_slot(local_h, local_src % 8);
    let scenario_name = scenario_override
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains(['\r', '\n']))
        .unwrap_or("spawnmap.ini");

    let mut lines: Vec<String> = Vec::new();
    lines.push("[Settings]".to_string());
    lines.push(format!("Scenario={scenario_name}"));
    lines.push("SpecialHouseIsAlly=No".to_string());
    lines.push(format!("Name={local_name}"));
    lines.push(format!("Side={my_side}"));
    lines.push(format!("Color={my_color}"));
    lines.push(format!("SourceIndex={local_src}"));
    lines.push(format!("PlayerCount={}", sorted_users.len()));
    lines.push(format!("Seed={seed}"));
    lines.push(format!("GameMode={mode_id}"));
    lines.push(format!(
        "GameSpeed={}",
        opts.get("game_speed").and_then(|v| v.as_i64()).unwrap_or(0)
    ));
    lines.push(format!(
        "Credits={}",
        opts.get("starting_credits")
            .or_else(|| opts.get("credits"))
            .and_then(|v| v.as_u64())
            .unwrap_or(10000)
    ));
    lines.push(format!(
        "UnitCount={}",
        opts.get("unit_count").and_then(|v| v.as_u64()).unwrap_or(10)
    ));
    lines.push(format!(
        "TechLevel={}",
        opts.get("tech_level").and_then(|v| v.as_u64()).unwrap_or(10)
    ));
    lines.push(format!(
        "ShortGame={}",
        bool_yes_no(opts.get("short_game").and_then(|v| v.as_bool()).unwrap_or(true))
    ));
    lines.push(format!(
        "Superweapons={}",
        bool_yes_no(
            opts.get("super_weapons")
                .or_else(|| opts.get("superweapons"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        )
    ));
    lines.push(format!(
        "MCVRedeploy={}",
        bool_yes_no(
            opts.get("mcv_redeploy")
                .or_else(|| opts.get("mcv_repacks"))
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        )
    ));
    lines.push(format!(
        "Bases={}",
        bool_yes_no(opts.get("bases").and_then(|v| v.as_bool()).unwrap_or(true))
    ));
    lines.push(format!(
        "Crates={}",
        bool_yes_no(opts.get("crates").and_then(|v| v.as_bool()).unwrap_or(false))
    ));
    lines.push(format!(
        "BridgeDestroy={}",
        bool_yes_no(
            opts.get("bridges_destroyable")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        )
    ));
    lines.push(format!(
        "BuildOffAlly={}",
        bool_yes_no(
            opts.get("build_off_ally")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        )
    ));
    lines.push(format!(
        "FogOfWar={}",
        bool_yes_no(opts.get("fog_of_war").and_then(|v| v.as_bool()).unwrap_or(false))
    ));
    lines.push(format!(
        "MultiEngineer={}",
        bool_yes_no(
            opts.get("multi_engineer")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        )
    ));
    lines.push(format!(
        "HarvesterTruce={}",
        bool_yes_no(
            opts.get("harvester_truce")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        )
    ));
    lines.push(format!(
        "AlliesAllowed={}",
        bool_yes_no(
            opts.get("ally_change_allowed")
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        )
    ));
    if let Some(limit) = opts
        .get("upgrade_crate_limit")
        .and_then(|v| v.as_u64())
        .filter(|&v| (2..=1024).contains(&v))
    {
        lines.push(format!("UpgradeCrateLimit={limit}"));
    }
    if opts
        .get("extra_upgrade_crates")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        lines.push("ExtraUpgradeCrates=Yes".to_string());
    }
    if !opponents.is_empty() {
        lines.push(format!("AIPlayers={}", opponents.len()));
    }
    if !version.is_empty() {
        lines.push(format!("ExpectedVersion={version}"));
    }
    if rules_digest.len() == 64 {
        lines.push(format!("ExpectedRulesDigest={rules_digest}"));
    }
    if expected_map_digest.len() == 64 {
        lines.push(format!("ExpectedMapDigest={expected_map_digest}"));
    }
    lines.push(String::new());

    // House numbering in spawn.ini: local is Multi1, then [Other1..K] = Multi2..Multi{K+1}
    let mut spectators: Vec<String> = Vec::new();
    let mut spawns: Vec<(String, i64)> = Vec::new();
    let mut teams: Vec<(String, i64)> = Vec::new();

    if my_obs {
        spectators.push("Multi1=yes".to_string());
    }
    spawns.push(("Multi1".to_string(), my_start));
    if let Some(t) = my_team {
        teams.push(("Multi1".to_string(), t));
    }

    let mut other_idx = 0usize;
    for (idx, (src, name, _)) in sorted_users.iter().enumerate() {
        if idx == local_pos {
            continue;
        }
        other_idx += 1;
        let house_key = format!("Multi{}", other_idx + 1);
        let h = find_human(name, idx);
        let (side, color, is_obs, start, team) = extract_slot(h, *src % 8);

        lines.push(format!("[Other{other_idx}]"));
        lines.push(format!("Name={name}"));
        lines.push(format!("Side={side}"));
        lines.push(format!("Color={color}"));
        lines.push(format!("SourceIndex={src}"));
        lines.push(String::new());

        if is_obs {
            spectators.push(format!("{house_key}=yes"));
        }
        spawns.push((house_key.clone(), start));
        if let Some(t) = team {
            teams.push((house_key, t));
        }
    }

    if !spectators.is_empty() {
        lines.push("[IsSpectator]".to_string());
        lines.extend(spectators);
        lines.push(String::new());
    }

    // AI houses follow humans: Multi{PlayerCount+1}..
    // Humans may share an explicit start position (`#1+` co-control), whereas AIs in `spawn.ini`
    // must not collide with any claimed explicit start (fallback to `-2` Auto).
    let mut claimed_explicit_spawns: std::collections::HashSet<i64> = spawns
        .iter()
        .filter_map(|(_, pos)| (*pos >= 0).then_some(*pos))
        .collect();
    if !opponents.is_empty() {
        let mut handicaps = Vec::new();
        let mut countries = Vec::new();
        let mut colors = Vec::new();
        for (i, ai) in opponents.iter().enumerate() {
            let house_key = format!("Multi{}", sorted_users.len() + i + 1);
            let diff = parse_ai_difficulty(ai.get("difficulty"));
            let side = ai.get("country").and_then(|v| v.as_u64()).unwrap_or(0);
            let color = ai
                .get("color_index")
                .and_then(|v| v.as_u64())
                .unwrap_or(((sorted_users.len() + i) % 8) as u64);
            let raw_start = parse_start_pos(ai.get("start_position"));
            let start = if raw_start >= 0 && claimed_explicit_spawns.insert(raw_start) {
                raw_start
            } else {
                -2
            };
            let team = parse_team_idx(ai.get("team"));
            handicaps.push(format!("{house_key}={diff}"));
            countries.push(format!("{house_key}={side}"));
            colors.push(format!("{house_key}={color}"));
            spawns.push((house_key.clone(), start));
            if let Some(t) = team {
                teams.push((house_key, t));
            }
        }
        lines.push("[HouseHandicaps]".to_string());
        lines.extend(handicaps);
        lines.push(String::new());
        lines.push("[HouseCountries]".to_string());
        lines.extend(countries);
        lines.push(String::new());
        lines.push("[HouseColors]".to_string());
        lines.extend(colors);
        lines.push(String::new());
    }

    if spawns.iter().any(|(_, pos)| *pos >= 0) {
        lines.push("[SpawnLocations]".to_string());
        for (k, pos) in spawns {
            lines.push(format!("{k}={pos}"));
        }
        lines.push(String::new());
    }

    if !teams.is_empty() {
        lines.push("[HouseTeams]".to_string());
        for (k, t) in teams {
            lines.push(format!("{k}={t}"));
        }
        lines.push(String::new());
    }

    lines.push("[Relay]".to_string());
    lines.push(format!("Address={address}"));
    lines.push(format!("MatchId={match_id}"));
    lines.push(format!("PlayerId={relay_player_id}"));
    lines.push(format!("Ticket={ticket}"));
    lines.push(format!("PacketKey={packet_key}"));
    lines.push(format!("PayloadKey={payload_key}"));
    lines.push(format!("OrderingCertificate={cert}"));
    lines.push(format!("ServiceUrl={service_url}"));
    lines.push(format!("Token={token}"));
    lines.push("AdmissionTimeout=60".to_string());
    if let Some(fed) = federation.filter(|s| !s.is_empty()) {
        lines.push(format!("Federation={fed}"));
    }
    if room.room {
        lines.push(format!("Room={ROOM_FILE}"));
    }
    if !is_watch && room.back_to_room {
        lines.push("BackToRoom=Yes".to_string());
    }
    if let Some(cursor) = room.cursor.filter(|_| resume.is_none()) {
        lines.push(format!("Cursor={cursor}"));
    }
    if !is_watch {
        if let Some(res) = resume {
            if res.pings.len() != sorted_users.len() {
                return Err(format!(
                    "Cannot resume match: ResumePings count ({}) does not match PlayerCount ({}).",
                    res.pings.len(),
                    sorted_users.len()
                ));
            }
            let csv = res
                .pings
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join(",");
            lines.push(format!("ResumePings={csv}"));
            lines.push(format!("ResumeCursor={}", res.cursor));
        }
    }
    lines.push(String::new());

    Ok(lines.join("\n"))
}

fn build_account_identifier_body(identifier: &str) -> Result<Value, String> {
    let trimmed = identifier.trim();
    if trimmed.is_empty() {
        return Err("Enter your username or registered email.".to_string());
    }
    if trimmed.contains('@') {
        Ok(json!({ "email": trimmed }))
    } else {
        Ok(json!({ "name": trimmed }))
    }
}

fn build_reset_password_body(identifier: &str, code: &str, password: &str) -> Result<Value, String> {
    let trimmed = identifier.trim();
    if trimmed.is_empty() {
        return Err("Enter your username or registered email.".to_string());
    }
    let clean_code = code.trim();
    if clean_code.is_empty() {
        return Err("Enter the 6-digit recovery code from your email.".to_string());
    }
    if password.is_empty() {
        return Err("Enter a new password.".to_string());
    }
    if trimmed.contains('@') {
        Ok(json!({ "email": trimmed, "code": clean_code, "password": password }))
    } else {
        Ok(json!({ "name": trimmed, "code": clean_code, "password": password }))
    }
}

fn build_delete_account_body(
    identifier: &str,
    password: Option<&str>,
    code: Option<&str>,
) -> Result<Value, String> {
    let trimmed = identifier.trim();
    if trimmed.is_empty() {
        return Err("Enter your username or registered email.".to_string());
    }
    let clean_pass = password.filter(|p| !p.is_empty());
    let clean_code = code.map(str::trim).filter(|c| !c.is_empty());
    match (clean_pass, clean_code) {
        (Some(_), Some(_)) => Err("Provide either your password or your email code, not both.".to_string()),
        (None, None) => Err("Enter your current password or your 6-digit email deletion code.".to_string()),
        (Some(p), None) => {
            if trimmed.contains('@') {
                Ok(json!({ "email": trimmed, "password": p }))
            } else {
                Ok(json!({ "name": trimmed, "password": p }))
            }
        }
        (None, Some(c)) => {
            if trimmed.contains('@') {
                Ok(json!({ "email": trimmed, "code": c }))
            } else {
                Ok(json!({ "name": trimmed, "code": c }))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_lobby_url_and_builds_ws_url() {
        assert_eq!(
            normalize_lobby_url(Some(" https://lobby.vera20k.org/ ")),
            "https://lobby.vera20k.org"
        );
        assert_eq!(
            build_events_ws_url("https://lobby.vera20k.org/", 42).unwrap(),
            "wss://lobby.vera20k.org/v1/events/stream?after=42"
        );
        assert_eq!(
            build_events_ws_url("http://127.0.0.1:8787", 0).unwrap(),
            "ws://127.0.0.1:8787/v1/events/stream?after=0"
        );
    }

    /// The game reads `ex_info` as comma tokens through `atol`, the first
    /// its version; a room it reads as another version cannot be joined.
    #[test]
    fn a_room_advertises_the_games_ex_info_version() {
        let fields: Vec<&str> = ROOM_EX_INFO.split(',').collect();
        assert_eq!(fields.len(), 6);
        assert_eq!(fields[0], "25");
        assert!(
            ROOM_EX_INFO.len() <= 40,
            "the game cuts ex_info at 40 bytes"
        );
    }

    #[test]
    fn quick_match_create_sets_game_quick_match_flag_so_in_game_wol_guests_admit_it() {
        let custom = create_room_payload("My Custom Room", 4, "", true, 0, false);
        assert_eq!(custom["channel"]["tournament"], 0);
        assert_eq!(custom["channel"]["game_flags"], 0);
        assert_eq!(custom["channel"]["ex_info"], ROOM_EX_INFO);
        assert!(custom.get("ranked").is_none());

        let unranked = create_room_payload("Fun Room", 4, "pw", false, 0, false);
        assert_eq!(unranked["ranked"], false);
        assert_eq!(unranked["channel"]["game_flags"], 0);

        // Custom tournament rooms keep game_flags=0 so WOL lobby browsers list and admit them.
        let custom_tourney = create_room_payload("Tourney Room", 2, "", true, 1, false);
        assert_eq!(custom_tourney["channel"]["tournament"], 1);
        assert_eq!(custom_tourney["channel"]["game_flags"], 0);

        let qm = create_room_payload("Host's_game", 2, "", true, 1, true);
        assert_eq!(qm["channel"]["tournament"], 1);
        assert_eq!(qm["channel"]["game_flags"], GAME_QUICK_MATCH_FLAG);
        assert_eq!(qm["channel"]["game_flags"], 0x800);
        assert_eq!(qm["channel"]["ex_info"], ROOM_EX_INFO);
        assert!(qm.get("ranked").is_none());
    }

    #[test]
    fn a_room_map_digest_is_the_maps_digest_entry_as_the_game_reads_it() {
        let digest = |text: &str| map_digest_entry(text.as_bytes());
        let map = "[Basic]\r\nName=Dustbowl\r\n\r\n[Digest]\r\n1=yDjtobloP1upAYgA7EqWXX1yiVE=\r\n";
        assert_eq!(digest(map), "yDjtobloP1upAYgA7EqWXX1yiVE=");
        // A comment and padding drop, an empty value is no entry, and another section's `1=` is
        // not it.
        assert_eq!(
            digest("[Other]\n1=no\n[Digest]\n1=\n 1 =  abc ; note\n"),
            "abc"
        );
        // The game's trim can keep a trailing space: "  1 " reads "1 ", which is not `1`.
        assert_eq!(digest("[Digest]\n  1 =padded\n1=plain\n"), "plain");
        // The game keeps at most 31 characters of the value, and a line ends at a NUL.
        let long = "x".repeat(40);
        assert_eq!(digest(&format!("[Digest]\n1={long}\n")), "x".repeat(31));
        assert_eq!(digest("[Digest]\n1=ab\0cd\n"), "ab");
        // Each byte is one character: a Latin-1 value reads as the game reads it.
        assert_eq!(
            map_digest_entry(b"[Digest]\n1=\xe9t\xe9\n"),
            "\u{e9}t\u{e9}"
        );
        // The game drops a last line without its LF.
        assert_eq!(digest("[Digest]\n1=abc"), MAP_WITHOUT_DIGEST);
        assert_eq!(digest("[Digest]\n1=abc\n[Basic]"), "abc");
        // The section name is matched exactly, and a map without the entry reads the game's text.
        assert_eq!(digest("[digest]\n1=abc\n"), MAP_WITHOUT_DIGEST);
        assert_eq!(digest("[Digest]\n2=abc\n"), MAP_WITHOUT_DIGEST);
        assert_eq!(digest(""), MAP_WITHOUT_DIGEST);
    }

    #[test]
    fn resolve_probed_map_digest_prefers_probe_digest_for_retail_mix_and_loose_maps() {
        // Retail MIX map: no loose file on disk (file_digest is empty), probe supplies exact `[Digest]`.
        let mix_map = json!({
            "file": "XMP03T4.MAP",
            "byte_length": 156269,
            "digest": "oq62Q/p53TRlELkqP5Vwc/W87kk=",
            "source_sha256": "a".repeat(64),
            "effective_digest": "b".repeat(64)
        });
        assert_eq!(
            resolve_probed_map_digest(Some(&mix_map), String::new()),
            "oq62Q/p53TRlELkqP5Vwc/W87kk="
        );
        // Loose map with duplicate/edge-case `[Digest]`: engine probe takes precedence over scan.
        assert_eq!(
            resolve_probed_map_digest(Some(&mix_map), "fallback-digest".to_string()),
            "oq62Q/p53TRlELkqP5Vwc/W87kk="
        );
        // Older engine binary without `map.digest`: falls back cleanly to loose-file scan.
        let legacy_probe = json!({
            "file": "custom.map",
            "byte_length": 1234,
            "source_sha256": "a".repeat(64),
            "effective_digest": "b".repeat(64)
        });
        assert_eq!(
            resolve_probed_map_digest(Some(&legacy_probe), "fallback-digest".to_string()),
            "fallback-digest"
        );
        assert_eq!(
            resolve_probed_map_digest(None, "fallback-digest".to_string()),
            "fallback-digest"
        );
    }

    #[test]
    fn a_room_probe_on_a_game_without_rooms_says_to_update_it() {
        let refused =
            "vera20k --probe failed: Error: unexpected probe argument \"--room\"; usage: …";
        assert_eq!(room_probe_error(refused), GAME_WITHOUT_ROOMS);
        let other = "vera20k --probe failed: official ruleset download failed";
        assert_eq!(room_probe_error(other), other);
    }

    #[test]
    fn validates_catalog_filenames_safely() {
        assert!(is_safe_catalog_filename("2_Arctic_Circle.yrm"));
        assert!(is_safe_catalog_filename("Heck.MAP"));
        assert!(!is_safe_catalog_filename("../evil.map"));
        assert!(!is_safe_catalog_filename(".hidden.map"));
        assert!(!is_safe_catalog_filename("script.exe"));
    }

    #[test]
    fn extracts_protocol_error_messages_cleanly() {
        let msg = extract_api_error(
            reqwest::StatusCode::CONFLICT,
            r#"{"error":{"code":"name_unavailable","message":"That name is already in use."}}"#,
        );
        assert_eq!(msg, "That name is already in use. (name_unavailable)");
    }

    #[test]
    fn builds_watch_spawn_ini_from_watch_started_payload() {
        let payload = json!({
            "match_id": "11111111-2222-3333-4444-555555555555",
            "seed": 9999,
            "version": "0.4.6:abc",
            "rules_digest": "a".repeat(64),
            "users": [
                { "name": "Alpha", "source_index": 0 },
                { "name": "Bravo", "source_index": 1 }
            ],
            "options": {
                "launch": {
                    "humans": [
                        { "country": 0, "color_index": 2 },
                        { "country": 8, "color_index": 1 }
                    ],
                    "opponents": [],
                    "options": { "game_mode": 1, "game_speed": 0, "credits": 10000 }
                }
            },
            "relay": {
                "address": "203.0.113.5:5000",
                "ticket": "watch_ticket_val",
                "packet_key": "pkt_key",
                "payload_key": "pay_key",
                "ordering_certificate": "cert_val"
            }
        });
        let ini = build_watch_spawn_ini(
            &payload,
            "99999999-aaaa-bbbb-cccc-dddddddddddd",
            "https://lobby.vera20k.org",
            "bearer_tok",
        )
        .unwrap();
        assert!(ini.contains("Scenario=spawnmap.ini"));
        assert!(ini.contains("SpecialHouseIsAlly=No"));
        assert!(ini.contains("PlayerCount=2"));
        assert!(ini.contains("[Other1]\nName=Bravo"));
        assert!(ini.contains("[Relay]\nAddress=203.0.113.5:5000"));
        assert!(ini.contains("ServiceUrl=https://lobby.vera20k.org"));
    }

    #[test]
    fn formats_quick_match_matchbot_request_correctly() {
        assert_eq!(
            format_quick_match_request(-2, -2),
            "Match COU=-2, COL=-2, MBR=1, RAT=0, RES=0, ADR=0, NAT=0, PRT=0"
        );
        assert_eq!(
            format_quick_match_request(0, 2),
            "Match COU=0, COL=2, MBR=1, RAT=0, RES=0, ADR=0, NAT=0, PRT=0"
        );
    }

    #[test]
    fn builds_player_relay_spawn_ini_with_teams_spawns_spectators_ai_and_federation() {
        let game_started = json!({
            "match_id": "22222222-3333-4444-5555-666666666666",
            "seed": 12345,
            "version": "0.4.6:deadbeef",
            "rules_digest": "b".repeat(64),
            "users": [
                { "player_id": "pid-host", "name": "HostPlayer", "source_index": 0 },
                { "player_id": "pid-me", "name": "Halvor", "source_index": 1 },
                { "player_id": "pid-spec", "name": "ObserverKai", "source_index": 2 }
            ],
            "relay": {
                "address": "198.51.100.9:5000",
                "ticket": "player_ticket_v2",
                "packet_key": "pkt_key_2",
                "payload_key": "pay_key_2",
                "source_index": 1,
                "ordering_certificate": "cert_v2",
                "federation": "VO1F_test_roster"
            }
        });
        let host_options = json!({
            "launch": {
                "mode": { "id": 1 },
                "humans": [
                    {
                        "name": "HostPlayer",
                        "role": { "Player": { "group": 0 } },
                        "slot": { "country": 0, "color_index": 0, "start_position": { "Position": 1 }, "team": { "Team": 0 } }
                    },
                    {
                        "name": "Halvor",
                        "role": { "Player": { "group": 0 } },
                        "slot": { "country": 8, "color_index": 2, "start_position": { "Position": 2 }, "team": { "Team": 1 } }
                    },
                    {
                        "name": "ObserverKai",
                        "role": "Observer",
                        "slot": { "country": 0, "color_index": 8, "start_position": "Auto", "team": "None" }
                    }
                ],
                "opponents": [
                    { "country": 9, "color_index": 3, "difficulty": "Hard", "start_position": "Auto", "team": { "Team": 1 } }
                ],
                "options": {
                    "game_speed": 0,
                    "starting_credits": 10000,
                    "unit_count": 10,
                    "tech_level": 10,
                    "short_game": true,
                    "super_weapons": false,
                    "mcv_redeploy": true,
                    "bases": true
                }
            },
            "map_metadata": {
                "display_name": "Heck Freezes Over",
                "source_sha256": "c".repeat(64)
            }
        });
        let ini = build_player_relay_spawn_ini(
            &game_started,
            &host_options,
            "pid-me",
            "Halvor",
            "https://lobby.vera20k.org",
            "tok_secret",
        )
        .unwrap();
        assert!(ini.contains("Name=Halvor\nSide=8\nColor=2\nSourceIndex=1\nPlayerCount=3"));
        assert!(ini.contains("AIPlayers=1"));
        assert!(ini.contains("[Other1]\nName=HostPlayer\nSide=0\nColor=0\nSourceIndex=0"));
        assert!(ini.contains("[Other2]\nName=ObserverKai\nSide=0\nColor=8\nSourceIndex=2"));
        assert!(ini.contains("[IsSpectator]\nMulti3=yes"));
        assert!(ini.contains("[HouseHandicaps]\nMulti4=0"));
        assert!(ini.contains("[SpawnLocations]\nMulti1=2\nMulti2=1\nMulti3=-2\nMulti4=-2"));
        assert!(ini.contains("[HouseTeams]\nMulti1=1\nMulti2=0\nMulti4=1"));
        assert!(ini.contains("Federation=VO1F_test_roster"));
        assert!(ini.contains("AdmissionTimeout=60"));
    }

    #[test]
    fn player_relay_spawn_ini_allows_human_shared_starts_while_deduping_ai_starts() {
        let game_started = json!({
            "match_id": "m-shared",
            "seed": 77,
            "users": [
                { "player_id": "p1", "name": "Host", "source_index": 0 },
                { "player_id": "p2", "name": "CoopMate", "source_index": 1 }
            ],
            "relay": {
                "address": "198.51.100.9:5000",
                "ticket": "t",
                "packet_key": "pk",
                "payload_key": "pl",
                "source_index": 0,
                "ordering_certificate": "c"
            }
        });
        let host_options = json!({
            "launch": {
                "mode": { "id": 1 },
                "humans": [
                    { "name": "Host", "role": { "Player": { "group": 0 } }, "slot": { "country": 0, "color_index": 0, "start_position": { "Position": 0 }, "team": { "Team": 0 } } },
                    { "name": "CoopMate", "role": { "Player": { "group": 0 } }, "slot": { "country": 1, "color_index": 1, "start_position": { "Position": 0 }, "team": { "Team": 0 } } }
                ],
                "opponents": [
                    { "country": 2, "color_index": 2, "difficulty": "Normal", "start_position": { "Position": 0 }, "team": { "Team": 1 } },
                    { "country": 3, "color_index": 3, "difficulty": "Hard", "start_position": { "Position": 1 }, "team": { "Team": 1 } }
                ],
                "options": { "game_speed": 8, "starting_credits": 100000 }
            }
        });
        let ini = build_player_relay_spawn_ini(
            &game_started,
            &host_options,
            "p1",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
        )
        .unwrap();
        // Both humans keep Position 0 (shared House); colliding AI falls back to -2 Auto while non-colliding AI keeps Position 1.
        assert!(ini.contains("[SpawnLocations]\nMulti1=0\nMulti2=0\nMulti3=-2\nMulti4=1\n"));
        assert!(ini.contains("GameSpeed=8"));
        assert!(ini.contains("Credits=100000"));
    }

    #[test]
    fn parse_match_resume_response_validates_match_id_and_advances_cursor() {
        let resp = json!({
            "match_id": "m-42",
            "cursor": 150,
            "relay": {
                "address": "198.51.100.9:5000",
                "ticket": "new-ticket"
            }
        });
        let (cursor, ev) = parse_match_resume_response(&resp, "m-42", 120).unwrap();
        assert_eq!(cursor, 150);
        assert_eq!(ev["kind"], "relay_renewed");
        assert_eq!(ev["payload"]["match_id"], "m-42");
        assert_eq!(ev["payload"]["relay"]["ticket"], "new-ticket");

        // Rejects mismatched match_id or regressed cursor
        assert!(parse_match_resume_response(&resp, "m-other", 120).is_err());
        assert!(parse_match_resume_response(&resp, "m-42", 200).is_err());
    }

    #[test]
    fn builds_watch_spawn_ini_with_nested_protocol_v4_slots_teams_ai_spectators_and_no_federation() {
        let watch_started = json!({
            "match_id": "33333333-4444-5555-6666-777777777777",
            "seed": 7777,
            "version": "0.4.7:cafe",
            "rules_digest": "d".repeat(64),
            // Deliberately out-of-order users to confirm ascending source_index sorting
            "users": [
                { "name": "SpecOne", "source_index": 2 },
                { "name": "Bravo", "source_index": 1 },
                { "name": "Alpha", "source_index": 0 }
            ],
            "options": {
                "launch": {
                    "mode": { "id": 1, "class": "Battle" },
                    "humans": [
                        {
                            "name": "Alpha",
                            "role": { "Player": { "group": 0 } },
                            "slot": { "country": 4, "color_index": 11, "start_position": { "Position": 0 }, "team": { "Team": 0 } }
                        },
                        {
                            "name": "Bravo",
                            "role": { "Player": { "group": 0 } },
                            "slot": { "country": 9, "color_index": 15, "start_position": { "Position": 3 }, "team": { "Team": 1 } }
                        },
                        {
                            "name": "SpecOne",
                            "role": "Observer",
                            // Deliberately malformed start/team on observer to confirm guard strips both
                            "slot": { "country": 0, "color_index": 8, "start_position": { "Position": 2 }, "team": { "Team": 0 } }
                        }
                    ],
                    "opponents": [
                        { "country": 2, "color_index": 5, "difficulty": "Easy", "start_position": "Auto", "team": { "Team": 1 } }
                    ],
                    "options": {
                        "game_speed": 1,
                        "starting_credits": 25000,
                        "unit_count": 5,
                        "tech_level": 10,
                        "short_game": false,
                        "super_weapons": true,
                        "mcv_redeploy": false,
                        "bases": true,
                        "crates": true,
                        "bridges_destroyable": false,
                        "build_off_ally": false,
                        "fog_of_war": true,
                        "multi_engineer": true,
                        "harvester_truce": true,
                        "ally_change_allowed": false
                    }
                },
                "map_metadata": {
                    "display_name": "Bay of Pigs",
                    "source_sha256": "e".repeat(64)
                }
            },
            "relay": {
                "address": "203.0.113.8:5000",
                "ticket": "v3_watch_ticket",
                "packet_key": "wpkt",
                "payload_key": "wpay",
                "ordering_certificate": "wcert",
                "federation": "MUST_NOT_APPEAR"
            }
        });
        let ini = build_watch_spawn_ini(
            &watch_started,
            "watcher-uuid-1",
            "https://lobby.vera20k.org",
            "watch_tok",
        )
        .unwrap();
        assert!(ini.contains("Name=Alpha\nSide=4\nColor=11\nSourceIndex=0\nPlayerCount=3"));
        assert!(ini.contains("GameMode=1\nGameSpeed=1\nCredits=25000\nUnitCount=5"));
        assert!(ini.contains("ShortGame=No\nSuperweapons=Yes\nMCVRedeploy=No"));
        assert!(ini.contains("Crates=Yes\nBridgeDestroy=No\nBuildOffAlly=No\nFogOfWar=Yes\nMultiEngineer=Yes\nHarvesterTruce=Yes\nAlliesAllowed=No"));
        assert!(ini.contains("AIPlayers=1"));
        assert!(ini.contains(&format!("ExpectedMapDigest={}", "e".repeat(64))));
        assert!(ini.contains("[Other1]\nName=Bravo\nSide=9\nColor=15\nSourceIndex=1"));
        assert!(ini.contains("[Other2]\nName=SpecOne\nSide=0\nColor=8\nSourceIndex=2"));
        assert!(ini.contains("[IsSpectator]\nMulti3=yes"));
        assert!(ini.contains("[HouseHandicaps]\nMulti4=2"));
        assert!(ini.contains("[SpawnLocations]\nMulti1=0\nMulti2=3\nMulti3=-2\nMulti4=-2"));
        assert!(ini.contains("[HouseTeams]\nMulti1=0\nMulti2=1\nMulti4=1"));
        assert!(!ini.contains("Multi3=0\n"));
        assert!(ini.contains("PlayerId=watcher-uuid-1"));
        assert!(!ini.contains("Federation="));
        assert!(!ini.contains("ResumePings="));

        // Official retail map fallback uses selected_map_file when staged_map_path is absent
        let official_ini = build_watch_spawn_ini_with_scenario(
            &watch_started,
            "watcher-uuid-1",
            "https://lobby.vera20k.org",
            "watch_tok",
            Some("BAYOPIGS.MAP"),
            RelayRoomKeys::default(),
        )
        .unwrap();
        assert!(official_ini.contains("Scenario=BAYOPIGS.MAP"));
    }

    #[test]
    fn player_relay_spawn_ini_emits_resume_pings_and_cursor_and_rejects_mismatched_ping_count() {
        let gs = json!({
            "match_id": "44444444-5555-6666-7777-888888888888",
            "seed": 42,
            "version": "0.4.7:abc",
            "rules_digest": "f".repeat(64),
            "users": [
                { "player_id": "p0", "name": "Host", "source_index": 0 },
                { "player_id": "p1", "name": "Guest", "source_index": 1 }
            ],
            "relay": {
                "address": "198.51.100.1:5000",
                "ticket": "t",
                "packet_key": "pk",
                "payload_key": "pl",
                "source_index": 0,
                "ordering_certificate": "oc"
            }
        });
        let opts = json!({
            "launch": {
                "mode": { "id": 1 },
                "humans": [
                    { "name": "Host", "slot": { "country": 0, "color_index": 0 } },
                    { "name": "Guest", "slot": { "country": 1, "color_index": 1 } }
                ],
                "opponents": [],
                "options": { "game_speed": 0, "starting_credits": 10000 }
            }
        });
        let resume = RelayResumeConfig {
            pings: vec![18, 42],
            cursor: 99,
        };
        let ini = build_player_relay_spawn_ini_with_resume(
            &gs,
            &opts,
            "p0",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
            Some(&resume),
            RelayRoomKeys::default(),
        )
        .unwrap();
        assert!(ini.contains("ResumePings=18,42\nResumeCursor=99"));

        let bad_resume = RelayResumeConfig {
            pings: vec![18],
            cursor: 99,
        };
        assert!(build_player_relay_spawn_ini_with_resume(
            &gs,
            &opts,
            "p0",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
            Some(&bad_resume),
            RelayRoomKeys::default(),
        )
        .is_err());
    }

    #[test]
    fn encodes_vera_changes_header_strictly_and_normalizes_signin_version_headers() {
        let encoded = encode_vera_changes_header(r#"{"mod":"Mental Omega","phobos":true}"#).unwrap();
        assert!(encoded.starts_with("%7B"));
        assert!(encoded.ends_with("%7D"));
        assert!(encoded.contains("Mental%20Omega"));
        assert_eq!(encode_vera_changes_header("%7B%7D").as_deref(), Some("%7B%7D"));
        assert!(encode_vera_changes_header("foo").is_none());
        assert!(encode_vera_changes_header("%ZZ").is_none());
        assert!(encode_vera_changes_header("[1,2,3]").is_none());
        assert!(encode_vera_changes_header(&format!(r#"{{"a":"{}"}}"#, "x".repeat(9000))).is_none());

        let hdrs = build_signin_headers(&SignInRequest {
            lobby_url: None,
            mode: "guest".to_string(),
            nickname: Some("Halvor".to_string()),
            password: None,
            remember: false,
            vera_version: Some("0.4.6:deadbeef1234".to_string()),
            vera_build: Some("0.4.6:deadbeef1234".to_string()),
            ui_lang: Some("en".to_string()),
            vera_changes: Some("{}".to_string()),
        });
        assert_eq!(hdrs.get("vera-version").unwrap(), "0.4.6");
        assert_eq!(hdrs.get(USER_AGENT).unwrap(), "VERA20k/0.4.6 multiplayer-client");
        assert_eq!(hdrs.get("vera-build").unwrap(), "0.4.6:deadbeef1234");
        assert_eq!(hdrs.get("vera-changes").unwrap(), "%7B%7D");
    }

    #[test]
    fn signin_names_no_game_version_it_does_not_know() {
        let hdrs = build_signin_headers(&SignInRequest {
            lobby_url: None,
            mode: "guest".to_string(),
            nickname: Some("Halvor".to_string()),
            password: None,
            remember: false,
            vera_version: None,
            vera_build: None,
            ui_lang: None,
            vera_changes: None,
        });
        assert!(hdrs.get("vera-version").is_none());
        assert_eq!(hdrs.get(USER_AGENT).unwrap(), "VERA20k-desktop-launcher");
    }

    fn two_player_match(seed: u64) -> (Value, Value) {
        let game_started = json!({
            "match_id": "44444444-5555-6666-7777-888888888888",
            "seed": seed,
            "version": "0.4.7:abc",
            "rules_digest": "f".repeat(64),
            "users": [
                { "player_id": "p0", "name": "Host", "source_index": 0 },
                { "player_id": "p1", "name": "Guest", "source_index": 1 }
            ],
            "relay": {
                "address": "198.51.100.1:5000",
                "ticket": "t",
                "packet_key": "pk",
                "payload_key": "pl",
                "source_index": 0,
                "ordering_certificate": "oc"
            }
        });
        let host_options = json!({
            "launch": {
                "mode": { "id": 1 },
                "humans": [
                    { "name": "Host", "slot": { "country": 0, "color_index": 0 } },
                    { "name": "Guest", "slot": { "country": 1, "color_index": 1 } }
                ],
                "opponents": [],
                "options": { "game_speed": 0, "starting_credits": 10000 }
            }
        });
        (game_started, host_options)
    }

    #[test]
    fn relay_spawn_ini_names_the_room_file_and_where_the_launcher_stopped_reading() {
        let (gs, opts) = two_player_match(42);
        let room = RelayRoomKeys {
            room: true,
            cursor: Some(4096),
            back_to_room: false,
        };
        let ini = build_player_relay_spawn_ini_with_resume(
            &gs,
            &opts,
            "p0",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
            None,
            room,
        )
        .unwrap();
        assert!(ini.contains("AdmissionTimeout=60\nRoom=room.json\nCursor=4096\n"));

        // A returning game reads after its ResumeCursor, which Cursor cannot go with.
        let resume = RelayResumeConfig {
            pings: vec![18, 42],
            cursor: 99,
        };
        let resumed = build_player_relay_spawn_ini_with_resume(
            &gs,
            &opts,
            "p0",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
            Some(&resume),
            room,
        )
        .unwrap();
        assert!(resumed.contains("Room=room.json\nResumePings=18,42\nResumeCursor=99\n"));
        assert!(!resumed.contains("\nCursor="));

        let plain = build_player_relay_spawn_ini(
            &gs,
            &opts,
            "p0",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
        )
        .unwrap();
        assert!(!plain.contains("Room=") && !plain.contains("Cursor="));
    }

    #[test]
    fn relay_spawn_ini_writes_the_lobbys_unsigned_seed_as_spawn_inis_signed_one() {
        for (seed, written) in [
            (42, "Seed=42\n"),
            (4_294_967_295, "Seed=-1\n"),
            (2_147_483_648, "Seed=-2147483648\n"),
        ] {
            let (gs, opts) = two_player_match(seed);
            let ini = build_player_relay_spawn_ini(
                &gs,
                &opts,
                "p0",
                "Host",
                "https://lobby.vera20k.org",
                "tok",
            )
            .unwrap();
            assert!(ini.contains(written), "seed {seed}");
        }
    }

    #[test]
    fn room_file_holds_the_rooms_official_ruleset_and_options() {
        let ruleset = json!({
            "version": "2026.12.1",
            "source_sha256": "a".repeat(64),
            "byte_length": 5,
            "files": []
        });
        let options = json!({
            "launch": { "mode": { "id": 1 } },
            "map_metadata": { "display_name": "Heck Freezes Over" }
        });
        let parse = |text: String| serde_json::from_str::<Value>(&text).unwrap();
        let expected = json!({ "official_ruleset": ruleset, "options": options });

        // An `options` event's payload, revision and all.
        let event = json!({ "revision": 3, "official_ruleset": ruleset, "options": options });
        assert_eq!(parse(room_file_json(&event).unwrap()), expected);
        assert!(room_file_json(&json!({ "options": options })).is_err());
        assert!(room_file_json(&json!({ "official_ruleset": ruleset, "options": {} })).is_err());

        // A launch plays the options its match froze, or the room's last ones when the
        // payload has none; a lobby that pins no ruleset gets no room file.
        let other = json!({ "launch": { "mode": { "id": 2 } } });
        let started = json!({ "official_ruleset": ruleset, "options": options });
        assert_eq!(parse(launch_room_json(&started, &other, 0, false).unwrap()), expected);
        let bare = json!({ "official_ruleset": ruleset });
        assert_eq!(
            parse(launch_room_json(&bare, &other, 0, false).unwrap())["options"],
            other
        );
        assert_eq!(
            launch_room_json(&json!({ "options": options }), &other, 0, false),
            None
        );

        // Quick Match / tournament and watch_started terms are preserved so spawned clients
        // hash the same `wol_tournament` and `quick_coop` state as in-game WOL players.
        let qm_started = parse(launch_room_json(&bare, &options, 1, false).unwrap());
        assert_eq!(qm_started["tournament"], 1);
        assert!(qm_started.get("quick_coop").is_none());

        let watch_qm = json!({
            "official_ruleset": ruleset,
            "options": options,
            "tournament": 1,
            "quick_coop": false
        });
        let watch_qm_doc = parse(launch_room_json(&watch_qm, &Value::Null, 0, false).unwrap());
        assert_eq!(watch_qm_doc["tournament"], 1);
        assert!(watch_qm_doc.get("quick_coop").is_none());

        let watch_coop = json!({
            "official_ruleset": ruleset,
            "options": options,
            "tournament": 0,
            "quick_coop": true
        });
        let watch_coop_doc = parse(launch_room_json(&watch_coop, &Value::Null, 0, false).unwrap());
        assert!(watch_coop_doc.get("tournament").is_none());
        assert_eq!(watch_coop_doc["quick_coop"], true);
    }

    #[test]
    fn update_session_from_events_tracks_room_tournament_across_join_visit_and_leave() {
        let mut sess = ActiveSession {
            lobby_url: "https://lobby.vera20k.org".to_string(),
            player_id: "p1".to_string(),
            nickname: "Host".to_string(),
            token: "tok".to_string(),
            account: false,
            features: vec![],
            motd: None,
            cursor: 0,
            stream_mode: "ws".to_string(),
            active_match_id: None,
            room_tournament: 0,
            room_quick_coop: false,
            watch_started: HashMap::new(),
        };

        // Joining a Quick Match room captures tournament=1.
        update_session_from_events(
            &mut sess,
            &[json!({
                "kind": "created",
                "payload": {
                    "channel": { "kind": 41, "name": "Host's_game", "tournament": 1, "game_flags": 0x800 }
                }
            })],
        );
        assert_eq!(sess.room_tournament, 1);
        assert!(!sess.room_quick_coop);

        // Visiting Lob_41_2 (visit=true) must not clear the active room's tournament flag.
        update_session_from_events(
            &mut sess,
            &[json!({
                "kind": "joined",
                "payload": {
                    "visit": true,
                    "channel": { "kind": 0, "name": "Lob_41_2", "tournament": 0, "game_flags": 0 }
                }
            })],
        );
        assert_eq!(sess.room_tournament, 1);
        assert!(!sess.room_quick_coop);

        // Quick Co-op rooms use GAME_QUICK_MATCH (0x800) with tournament=0.
        update_session_from_events(
            &mut sess,
            &[json!({
                "kind": "joined",
                "payload": {
                    "channel": { "kind": 41, "name": "CoopHost's_game", "tournament": 0, "game_flags": 0x800 }
                }
            })],
        );
        assert_eq!(sess.room_tournament, 0);
        assert!(sess.room_quick_coop);

        // Returning to a chat channel (visit absent) clears room_tournament and room_quick_coop.
        update_session_from_events(
            &mut sess,
            &[json!({
                "kind": "joined",
                "payload": {
                    "channel": { "kind": 0, "name": "Lob_41_2", "tournament": 0, "game_flags": 0 }
                }
            })],
        );
        assert_eq!(sess.room_tournament, 0);
        assert!(!sess.room_quick_coop);
    }

    #[test]
    fn reads_the_probes_room_agreement_and_start_count() {
        let probe = json!({
            "version": "0.4.7:abc",
            "max_start_waypoints": 6,
            "map": { "source_sha256": "b".repeat(64) },
            "room": {
                "rules_digest": "c".repeat(64),
                "official_rules_version": "2026.12.1",
                "official_rules_digest": "d".repeat(64)
            }
        });
        assert_eq!(probed_max_start_waypoints(&probe), 6);
        assert_eq!(
            probed_max_start_waypoints(&json!({ "map": { "max_start_waypoints": 4 } })),
            4
        );
        assert_eq!(probed_max_start_waypoints(&json!({ "map": {} })), 8);
        assert_eq!(
            probed_room_agreement(&probe["room"]),
            Some(("c".repeat(64), "2026.12.1".to_string(), "d".repeat(64)))
        );
        assert_eq!(probed_room_agreement(&json!({ "rules_digest": "c" })), None);
    }

    #[test]
    fn catalog_preview_url_and_installed_path_matching() {
        let sha = "26b8a3734c0c32ce14797168cac892f0b450493bfbbff48a5398b1bedacff1ac";
        assert_eq!(
            build_online_map_preview_url("https://lobby.vera20k.org/", sha).as_deref(),
            Some("https://lobby.vera20k.org/v1/library/previews/26b8a3734c0c32ce14797168cac892f0b450493bfbbff48a5398b1bedacff1ac.png")
        );
        assert_eq!(build_online_map_preview_url("https://lobby.vera20k.org", "not-a-sha"), None);
        assert_eq!(build_online_map_preview_url("ftp://evil.example", sha), None);

        let mut files = HashMap::new();
        files.insert(
            "ww5_alpaca.map".to_string(),
            (331_000u64, PathBuf::from("/Maps/WW5_Alpaca.map")),
        );
        files.insert(
            "collision.map".to_string(),
            (500_000u64, PathBuf::from("/Maps/collision.map")),
        );
        files.insert(
            "collision-26b8a373.map".to_string(),
            (500_000u64, PathBuf::from("/Maps/collision-26b8a373.map")),
        );
        files.insert(
            "other_size.yrm".to_string(),
            (999u64, PathBuf::from("/Maps/other_size.yrm")),
        );

        // Matches `.yrm` catalog filename to saved `.map` by exact byte length
        assert_eq!(
            find_installed_catalog_map_path(&files, "WW5_Alpaca.yrm", sha, 331_000),
            Some(PathBuf::from("/Maps/WW5_Alpaca.map"))
        );
        // Prioritizes collision-disambiguated `-<sha8>.map` ahead of same-size `<stem>.map`
        assert_eq!(
            find_installed_catalog_map_path(&files, "collision.yrm", sha, 500_000),
            Some(PathBuf::from("/Maps/collision-26b8a373.map"))
        );
        // Non-ASCII multi-byte `sha256` never panics on UTF-8 boundary slicing
        assert_eq!(
            find_installed_catalog_map_path(&files, "WW5_Alpaca.yrm", "中中中中", 331_000),
            Some(PathBuf::from("/Maps/WW5_Alpaca.map"))
        );
        // `byte_length == 0` matches by filename without enforcing size
        assert_eq!(
            find_installed_catalog_map_path(&files, "other_size.yrm", sha, 0),
            Some(PathBuf::from("/Maps/other_size.yrm"))
        );
        // Rejects mismatched file size (no cross-file size collision false positive)
        assert_eq!(
            find_installed_catalog_map_path(&files, "other_size.yrm", sha, 331_000),
            None
        );

        // Verify camelCase serialization of new OnlineCatalogMap fields
        let serialized = serde_json::to_value(OnlineCatalogMap {
            sha256: sha.to_string(),
            name: "Collision".to_string(),
            file_name: "collision.yrm".to_string(),
            players: 8,
            byte_length: 500_000,
            categories: vec!["large".to_string()],
            installed: true,
            installed_path: Some("/Maps/collision-26b8a373.map".to_string()),
            preview_url: build_online_map_preview_url("https://lobby.vera20k.org", sha),
        })
        .unwrap();
        assert_eq!(
            serialized["installedPath"],
            json!("/Maps/collision-26b8a373.map")
        );
        assert_eq!(
            serialized["previewUrl"],
            json!(format!("https://lobby.vera20k.org/v1/library/previews/{sha}.png"))
        );
    }

    #[test]
    fn account_recovery_and_delete_bodies_support_username_email_and_code() {
        assert_eq!(
            build_account_identifier_body(" Halvor ").unwrap(),
            json!({ "name": "Halvor" })
        );
        assert_eq!(
            build_account_identifier_body("halvor@example.com").unwrap(),
            json!({ "email": "halvor@example.com" })
        );
        assert!(build_account_identifier_body("   ").is_err());

        assert_eq!(
            build_reset_password_body("halvor@example.com", " 123456 ", "NewPass123").unwrap(),
            json!({ "email": "halvor@example.com", "code": "123456", "password": "NewPass123" })
        );
        assert_eq!(
            build_reset_password_body("Halvor", "654321", " NewPass 123 ").unwrap(),
            json!({ "name": "Halvor", "code": "654321", "password": " NewPass 123 " })
        );
        assert!(build_reset_password_body("Halvor", "", "NewPass123").is_err());
        assert!(build_reset_password_body("Halvor", "654321", "").is_err());

        assert_eq!(
            build_delete_account_body("halvor@example.com", Some(" secret "), None).unwrap(),
            json!({ "email": "halvor@example.com", "password": " secret " })
        );
        assert_eq!(
            build_delete_account_body("Halvor", Some(""), Some(" 998877 ")).unwrap(),
            json!({ "name": "Halvor", "code": "998877" })
        );
        assert_eq!(
            build_delete_account_body("halvor@example.com", None, Some("998877")).unwrap(),
            json!({ "email": "halvor@example.com", "code": "998877" })
        );
        assert!(build_delete_account_body("Halvor", Some("p"), Some("123456")).is_err());
        assert!(build_delete_account_body("Halvor", None, Some("   ")).is_err());
        assert!(build_delete_account_body("Halvor", None, None).is_err());
    }

    #[test]
    fn official_retail_map_scenario_and_crate_options_write_to_relay_spawn_ini() {
        assert!(is_bare_logical_map_name("HECK.MAP"));
        assert!(is_bare_logical_map_name("BAYOFPG.MAP"));
        assert!(is_bare_logical_map_name("BayOPigs.mmx"));
        for bad in [
            "",
            " ",
            "../HECK.MAP",
            "dir/HECK.MAP",
            "dir\\HECK.MAP",
            "\\\\attacker\\share\\HECK.MAP",
            "C:HECK.MAP",
            "..",
            ".",
            "spawnmap.ini",
            "SPAWNMAP.INI",
            "CON",
            "nul.map",
            "COM1",
            "LPT9.map",
            "bad\x07name.map",
        ] {
            assert!(!is_bare_logical_map_name(bad), "expected false for {bad:?}");
        }

        let (gs, mut opts) = two_player_match(77);
        opts["map_metadata"] = json!({ "official": true, "display_name": "Heck Freezes Over" });
        opts["launch"]["selected_map_file"] = json!("HECK.MAP");
        opts["launch"]["options"]["upgrade_crate_limit"] = json!(16);
        opts["launch"]["options"]["extra_upgrade_crates"] = json!(true);

        assert_eq!(official_scenario_override(&opts, &None), Some("HECK.MAP"));
        assert_eq!(
            official_scenario_override(&opts, &Some("/tmp/HECK.MAP".to_string())),
            None
        );

        let mut unofficial = opts.clone();
        unofficial["map_metadata"]["official"] = json!(false);
        assert_eq!(official_scenario_override(&unofficial, &None), None);

        let ini = build_player_relay_spawn_ini_with_resume_and_scenario(
            &gs,
            &opts,
            "p0",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
            None,
            official_scenario_override(&opts, &None),
            RelayRoomKeys {
                room: true,
                cursor: Some(12),
                back_to_room: true,
            },
        )
        .unwrap();
        assert!(ini.contains("Scenario=HECK.MAP\n"));
        assert!(ini.contains("UpgradeCrateLimit=16\n"));
        assert!(ini.contains("ExtraUpgradeCrates=Yes\n"));
        assert!(ini.contains("Room=room.json\nBackToRoom=Yes\nCursor=12\n"));

        let watch_ini = build_watch_spawn_ini_with_scenario(
            &json!({
                "match_id": gs["match_id"],
                "seed": gs["seed"],
                "version": gs["version"],
                "rules_digest": gs["rules_digest"],
                "relay": gs["relay"],
                "users": gs["users"],
                "options": opts,
            }),
            "watcher-1",
            "https://lobby.vera20k.org",
            "tok",
            official_scenario_override(&opts, &None),
            RelayRoomKeys {
                room: true,
                cursor: Some(12),
                back_to_room: true,
            },
        )
        .unwrap();
        assert!(watch_ini.contains("Scenario=HECK.MAP\n"));
        assert!(!watch_ini.contains("BackToRoom="));

        // Watch event extraction matches the requested match_id and records delayed batches cleanly.
        let pending_only = vec![json!({
            "sequence": 10,
            "kind": "member_joined",
            "payload": { "member": { "name": "Other" } }
        })];
        assert!(find_watch_started_payload(&pending_only, "m-target").is_none());
        let delayed_batch = vec![
            json!({
                "sequence": 11,
                "kind": "watch_started",
                "payload": { "match_id": "m-other", "seed": 1 }
            }),
            json!({
                "sequence": 12,
                "kind": "watch_started",
                "payload": { "match_id": "m-target", "seed": 2 }
            }),
            json!({
                "sequence": 13,
                "kind": "watch_started",
                "payload": { "match_id": "m-target", "seed": 3 }
            }),
        ];
        assert_eq!(
            find_watch_started_payload(&delayed_batch, "m-target")
                .and_then(|v| v.get("seed").and_then(|s| s.as_i64())),
            Some(3),
            "newest watch_started for match_id wins when multiple exist in one batch"
        );
        let mut recorded = HashMap::new();
        record_watch_started_events(&mut recorded, &delayed_batch);
        assert_eq!(recorded.len(), 2);
        assert_eq!(
            recorded.remove("m-target").and_then(|v| v.get("seed").and_then(|s| s.as_i64())),
            Some(3)
        );

        // Watch launch guard rejects busy engines and concurrent double-clicks before touching lobby.
        let running = RunningEngine::default();
        let in_flight = Arc::new(AtomicBool::new(false));
        {
            let _guard = try_begin_watch_launch(&running, &in_flight).unwrap();
            assert!(try_begin_watch_launch(&running, &in_flight).is_err());
        }
        assert!(try_begin_watch_launch(&running, &in_flight).is_ok());
        running.try_reserve("Watch: Live").unwrap();
        assert!(try_begin_watch_launch(&running, &in_flight).is_err());
        running.cancel_reservation();
        assert!(try_begin_watch_launch(&running, &in_flight).is_ok());

        // Resumed matches emit BackToRoom=Yes only when back_to_room is true (custom rooms, not QM).
        let resume = RelayResumeConfig {
            pings: vec![24, 38],
            cursor: 90,
        };
        let resumed_custom = build_player_relay_spawn_ini_with_resume_and_scenario(
            &gs,
            &opts,
            "pid-host",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
            Some(&resume),
            None,
            RelayRoomKeys {
                room: true,
                cursor: Some(12),
                back_to_room: true,
            },
        )
        .unwrap();
        assert!(resumed_custom.contains("BackToRoom=Yes\n"));
        assert!(resumed_custom.contains("ResumePings=24,38\nResumeCursor=90\n"));
        assert!(!resumed_custom.contains("Cursor=12\n"));
        let resumed_qm = build_player_relay_spawn_ini_with_resume_and_scenario(
            &gs,
            &opts,
            "pid-host",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
            Some(&resume),
            None,
            RelayRoomKeys {
                room: true,
                cursor: Some(12),
                back_to_room: false,
            },
        )
        .unwrap();
        assert!(!resumed_qm.contains("BackToRoom="));

        let (gs2, opts2) = two_player_match(88);
        let default_ini = build_player_relay_spawn_ini_with_resume(
            &gs2,
            &opts2,
            "p0",
            "Host",
            "https://lobby.vera20k.org",
            "tok",
            None,
            RelayRoomKeys::default(),
        )
        .unwrap();
        assert!(default_ini.contains("Scenario=spawnmap.ini\n"));
        assert!(!default_ini.contains("UpgradeCrateLimit="));
        assert!(!default_ini.contains("ExtraUpgradeCrates="));
    }
}
