mod auth;
mod maps;
pub(crate) mod rejoin;
mod rooms;
mod spawn_ini;
#[cfg(test)]
mod tests;
mod ws;
#[cfg(all(test, not(windows)))]
mod ws_tests;

pub use auth::get_remembered_account;
#[cfg(test)]
pub use maps::is_safe_catalog_filename;
#[cfg(test)]
pub use rooms::{format_quick_match_request, room_file_json};
#[cfg(test)]
pub use spawn_ini::{
    build_player_relay_spawn_ini, build_player_relay_spawn_ini_with_resume,
    build_player_relay_spawn_ini_with_resume_and_scenario, build_watch_spawn_ini,
    build_watch_spawn_ini_with_scenario,
};
#[cfg(test)]
pub use ws::build_events_ws_url;

use crate::config::default_lobby_url;
use crate::relay_probes::ProbeSchedule;
use crate::vera_cli::RunningEngine;
use futures_util::stream::{FuturesUnordered, StreamExt};
use reqwest::header::AUTHORIZATION;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Runtime};
use tokio::sync::{watch, Mutex};
use uuid::Uuid;

use rooms::parse_match_resume_response;
use ws::update_session_from_events;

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
/// Seconds after which a command without an answer goes out again. With the last try's own 15
/// seconds, the launcher gives up after 45. The page holds newer settings back for three seconds,
/// so older ones do not go out again just before them.
const RESEND_WAITS: [u64; 4] = [4, 6, 8, 12];
/// As `RESEND_WAITS`, for the room of a Quick Match: a guest who plays from the game looks for it
/// 30 times, 100 ms apart, and then queues again.
const PAIRED_ROOM_RESEND_WAITS: [u64; 4] = [2, 8, 8, 12];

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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RelayGrant {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packet_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordering_certificate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub federation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_index: Option<u64>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchResumeResponse {
    pub match_id: String,
    pub cursor: u64,
    pub relay: RelayGrant,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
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

#[derive(Debug, Clone, Default, Serialize)]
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
    pub dimensions: Option<[u16; 2]>,
    pub author: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ActiveSession {
    lobby_url: String,
    player_id: String,
    nickname: String,
    token: String,
    account: bool,
    features: Vec<String>,
    #[serde(skip)]
    motd: Option<String>,
    cursor: u64,
    #[serde(skip)]
    stream_mode: String,
    active_match_id: Option<String>,
    room_tournament: i32,
    room_quick_coop: bool,
    #[serde(skip)]
    watch_started: HashMap<String, Value>,
    #[serde(skip)]
    requests: Requests,
}

/// The requests that are worth sending again, oldest first.
#[derive(Debug, Clone, Default)]
struct Requests(Vec<Request>);

#[derive(Debug, Clone)]
struct Request {
    id: Uuid,
    operation: String,
    /// Where a `create` or `join` takes the player.
    room: String,
}

/// The room that a request or an event is about.
fn room_of(payload: &Value) -> Option<&str> {
    let channel = &payload["channel"];
    channel["name"].as_str().or(channel.as_str())
}

impl Requests {
    /// Numbers a request, which outdates those of its kind.
    fn add(&mut self, operation: &str, payload: &Value) -> Uuid {
        let room = room_of(payload);
        match operation {
            "leave" => self.0.clear(),
            "join" if room == Some(PUBLIC_CHANNEL_NAME) => self.0.clear(),
            // The lobby may refuse the player that room, and then nothing has changed.
            "create" | "join" => {}
            _ => self.0.retain(|other| other.operation != operation),
        }
        let id = Uuid::new_v4();
        self.0.push(Request {
            id,
            operation: operation.to_string(),
            room: room.unwrap_or_default().to_string(),
        });
        id
    }

    /// A request brought the player to another room, so everything before it is outdated.
    fn moved(&mut self, by: impl Fn(&Request) -> bool) {
        if let Some(at) = self.0.iter().rposition(by) {
            self.0.drain(..at);
        }
    }

    fn remove(&mut self, id: Uuid) {
        self.0.retain(|request| request.id != id);
    }

    /// Whether the request still counts. `None` while the lobby has yet to let the player into a
    /// room that they have tried since.
    fn counts(&self, id: Uuid) -> Option<bool> {
        let Some(at) = self.0.iter().position(|request| request.id == id) else {
            return Some(false);
        };
        let mut since = self.0[at + 1..].iter();
        let moves = since.any(|other| matches!(other.operation.as_str(), "create" | "join"));
        (!moves).then_some(true)
    }
}

#[derive(Clone)]
pub struct LobbyManager {
    http: reqwest::Client,
    /// Opens a connection for each request: when the network has changed, those `http` keeps are
    /// all dead.
    fresh_http: reqwest::Client,
    session: Arc<Mutex<Option<ActiveSession>>>,
    /// Held while the lobby is told that a player's game is gone. It has to hear that before it is
    /// asked to let them back in, or it would count them as away again.
    away_report: Arc<Mutex<()>>,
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
        let http = || {
            reqwest::Client::builder()
                // Launchers up to 0.5.4 name themselves only when they sign in.
                .user_agent(crate::updater::LAUNCHER_USER_AGENT)
                .timeout(Duration::from_secs(15))
                .connect_timeout(Duration::from_secs(8))
        };
        Self {
            http: http().build().expect("reqwest client"),
            fresh_http: http()
                .pool_max_idle_per_host(0)
                .build()
                .expect("reqwest client"),
            session: Arc::new(Mutex::new(None)),
            away_report: Arc::default(),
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

/// Why a lobby command failed.
struct CommandError {
    message: String,
    /// The same command may work in a moment.
    temporary: bool,
    /// No answer came, or none that judged the command (`unjudged`).
    lost: bool,
}

impl CommandError {
    fn lasting(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            temporary: false,
            lost: false,
        }
    }

    fn lost(message: String) -> Self {
        Self {
            message,
            temporary: true,
            lost: true,
        }
    }
}

/// What the lobby said to a command, for the sign-in that sent it.
struct Answer {
    id: Uuid,
    status: reqwest::StatusCode,
    body: String,
    token: String,
    cursor: u64,
}

/// The lobby was busy or briefly unreachable, rather than refusing the request.
fn temporary_status(status: reqwest::StatusCode) -> bool {
    status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

/// The lobby had no room for the request or failed over it. When it gives another reason, or a time
/// to wait, sending the request again at once would not help.
fn unjudged(status: reqwest::StatusCode, body: &str) -> bool {
    let error = &serde_json::from_str::<Value>(body).unwrap_or_default()["error"];
    temporary_status(status)
        && error["retry_after"].is_null()
        && matches!(
            error["code"].as_str(),
            None | Some("busy" | "rate_limited" | "service_unavailable")
        )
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

fn emit_lobby_status_alert(
    app: &AppHandle<impl Runtime>,
    status: reqwest::StatusCode,
    body: &str,
    message: &str,
) {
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

    pub async fn send_command(
        &self,
        app: &AppHandle<impl Runtime>,
        operation: &str,
        payload: Value,
    ) -> Result<LobbyEventsPayload, String> {
        let needed = match operation {
            // The others in the room wait for these.
            "options" | "ready" | "start" => true,
            // `2` only says that a download has begun, and the report after it waits for the answer.
            "map_status" => payload["status"] != 2,
            // A player whose room is gone would be in no channel.
            "join" => payload["channel"] == PUBLIC_CHANNEL_NAME,
            _ => false,
        };
        if needed {
            return self.send_until_answered(app, operation, payload).await;
        }
        self.try_command(app, operation, payload)
            .await
            .map_err(|e| e.message)
    }

    /// Sends a command again while no answer comes. A Quick Match starts by itself, so after a
    /// lost request both players would only wait for each other. The lobby knows a repeated
    /// request by its ID and acts on it once. No try is cut short for the next one, so a slow
    /// answer still counts.
    async fn send_until_answered(
        &self,
        app: &AppHandle<impl Runtime>,
        operation: &str,
        payload: Value,
    ) -> Result<LobbyEventsPayload, String> {
        let id = self.new_request(operation, &payload).await?;
        self.repeat_request(app, id, operation, payload).await
    }

    async fn repeat_request(
        &self,
        app: &AppHandle<impl Runtime>,
        id: Uuid,
        operation: &str,
        payload: Value,
    ) -> Result<LobbyEventsPayload, String> {
        let payload = &payload;
        let mut tries = FuturesUnordered::new();
        let mut http = &self.http;
        let mut next = Some(tokio::time::Instant::now());
        let mut waits = match operation {
            "create" => PAIRED_ROOM_RESEND_WAITS,
            _ => RESEND_WAITS,
        }
        .into_iter();
        let mut failure = format!("Lobby command '{operation}' gave way to a newer one.");
        let answer = loop {
            tokio::select! {
                Some(answer) = tries.next() => match answer {
                    // Only a try still under way can be answered now.
                    None => next = None,
                    Some(Err(CommandError { message, lost: true, .. })) => failure = message,
                    Some(answer) => break answer,
                },
                Some(()) = async { tokio::time::sleep_until(next?).await; Some(()) } => {
                    tries.push(async move {
                        if !self.still_counts(id).await {
                            return None;
                        }
                        Some(self.request_once(http, id, operation, payload).await)
                    });
                    http = &self.fresh_http;
                    next = waits.next().map(|wait| tokio::time::Instant::now() + Duration::from_secs(wait));
                }
                else => return Err(failure),
            }
        };
        // A stopped try would keep its place in the line for the session, and the answer would
        // wait behind it for ever.
        drop(tries);
        let answer = answer.map_err(|e| e.message)?;
        self.handle_answer(app, operation, payload, answer)
            .await
            .map_err(|e| e.message)
    }

    async fn new_request(&self, operation: &str, payload: &Value) -> Result<Uuid, String> {
        let mut session = self.session.lock().await;
        session
            .as_mut()
            .map(|session| session.requests.add(operation, payload))
            .ok_or_else(|| "Not signed in to VERA 20000 Online.".to_string())
    }

    /// Whether nothing newer has taken the request's place. If the player has tried another room
    /// since, this waits for the lobby's word on it.
    async fn still_counts(&self, id: Uuid) -> bool {
        loop {
            let session = self.session.lock().await;
            let counts = session.as_ref().map(|session| session.requests.counts(id));
            drop(session);
            match counts.unwrap_or(Some(false)) {
                Some(counts) => return counts,
                None => tokio::time::sleep(Duration::from_millis(100)).await,
            }
        }
    }

    /// The request has failed for good. A room that the player could not enter outdates nothing.
    async fn drop_request(&self, id: Uuid) {
        if let Some(session) = self.session.lock().await.as_mut() {
            session.requests.remove(id);
        }
    }

    /// One command, whose failure says whether sending it again could work.
    async fn try_command(
        &self,
        app: &AppHandle<impl Runtime>,
        operation: &str,
        payload: Value,
    ) -> Result<LobbyEventsPayload, CommandError> {
        let id = match operation {
            // A chat line takes no other's place, such as the request to the matchbot's.
            "chat" => Uuid::new_v4(),
            _ => {
                let id = self.new_request(operation, &payload).await;
                id.map_err(CommandError::lasting)?
            }
        };
        let outcome = match self.request_once(&self.http, id, operation, &payload).await {
            Ok(answer) => self.handle_answer(app, operation, &payload, answer).await,
            Err(failure) => Err(failure),
        };
        if outcome.is_err() {
            self.drop_request(id).await;
        }
        outcome
    }

    /// Sends a request once. Stopping halfway loses nothing.
    async fn request_once(
        &self,
        http: &reqwest::Client,
        id: Uuid,
        operation: &str,
        payload: &Value,
    ) -> Result<Answer, CommandError> {
        let (base, token, cursor) = {
            let guard = self.session.lock().await;
            let sess = guard
                .as_ref()
                .ok_or_else(|| CommandError::lasting("Not signed in to VERA 20000 Online."))?;
            (sess.lobby_url.clone(), sess.token.clone(), sess.cursor)
        };
        let failed = |e: reqwest::Error| {
            CommandError::lost(format!("Lobby command '{operation}' failed: {e}"))
        };

        let res = http
            .post(format!("{base}/v1/commands"))
            .header(AUTHORIZATION, format!("Bearer {token}"))
            .json(&json!({
                "request_id": id.to_string(),
                "after": cursor,
                "operation": operation,
                "payload": payload
            }))
            .send()
            .await
            .map_err(failed)?;

        let status = res.status();
        let body = match res.text().await {
            Err(e) if status.is_success() => return Err(failed(e)),
            body => body.unwrap_or_default(),
        };
        if unjudged(status, &body) {
            return Err(CommandError::lost(extract_api_error(status, &body)));
        }
        Ok(Answer {
            id,
            status,
            body,
            token,
            cursor,
        })
    }

    async fn handle_answer(
        &self,
        app: &AppHandle<impl Runtime>,
        operation: &str,
        payload: &Value,
        answer: Answer,
    ) -> Result<LobbyEventsPayload, CommandError> {
        let Answer {
            id,
            status: st,
            body: txt,
            token,
            cursor,
        } = answer;
        if !self.signed_in_with(&token).await {
            return Err(CommandError::lasting("Not signed in to VERA 20000 Online."));
        }
        if !st.is_success() {
            let message = extract_api_error(st, &txt);
            emit_lobby_status_alert(app, st, &txt, &message);
            // The room is not as this launcher believes, and a refusal brings
            // no news. Until it has read what it missed, the lobby refuses its
            // every report, start and setting.
            if st == reqwest::StatusCode::CONFLICT {
                let _ = self.poll_events_once(app).await;
            }
            return Err(CommandError {
                temporary: temporary_status(st),
                ..CommandError::lasting(message)
            });
        }

        let parsed: Value = serde_json::from_str(&txt)
            .map_err(|e| CommandError::lasting(format!("Invalid command reply JSON: {e}")))?;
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
                if matches!(operation, "create" | "join") {
                    sess.requests.moved(|request| request.id == id);
                }
                update_session_from_events(sess, &events);
            }
        }

        let mut out = LobbyEventsPayload {
            events,
            cursor: new_cursor,
        };
        if !out.events.is_empty() {
            let _ = app.emit("lobby-events", &out);
        }
        // A reply with other news can leave the command's own for the next
        // answer. A host must not miss the match that its start opened, and
        // what a player chooses for a new room needs that room to be there, not
        // only an earlier visit to it. Nothing waits for the Quick Match queue.
        let room = room_of(payload);
        let left_out = match operation {
            "start" => out.events.iter().all(|ev| ev["kind"] != "game_started"),
            "create" | "join" if room != Some(QUICK_MATCH_CHANNEL_NAME) => {
                let opens = |ev: &&Value| matches!(ev["kind"].as_str(), Some("created" | "joined"));
                let last = out.events.iter().rfind(opens);
                !out.events.is_empty() && last.and_then(|ev| room_of(&ev["payload"])) != room
            }
            _ => false,
        };
        if left_out {
            let news = self.poll_events_once(app).await;
            // It fails only for a player who is signed out by now.
            let news =
                news.map_err(|_| CommandError::lasting("Not signed in to VERA 20000 Online."))?;
            out.events.extend(news.events);
            out.cursor = out.cursor.max(news.cursor);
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

    /// Whether the session that sent a request is still the one signed in. An
    /// answer can hang past a sign-out, and says nothing about the next sign-in.
    async fn signed_in_with(&self, token: &str) -> bool {
        let session = self.session.lock().await;
        session.as_ref().is_some_and(|sess| sess.token == token)
    }

    /// The last lobby event this launcher read on its session: a launched game reads on after it
    /// (`[Relay] Cursor`).
    async fn session_cursor(&self) -> Option<u64> {
        self.session.lock().await.as_ref().map(|sess| sess.cursor)
    }

    pub async fn resume_match(
        &self,
        app: &AppHandle<impl Runtime>,
        match_id: &str,
    ) -> Result<MatchResumeResponse, String> {
        self.try_resume_match(app, match_id)
            .await
            .map_err(|e| e.message)
    }

    async fn try_resume_match(
        &self,
        app: &AppHandle<impl Runtime>,
        match_id: &str,
    ) -> Result<MatchResumeResponse, CommandError> {
        let trimmed = match_id.trim();
        if trimmed.is_empty() {
            return Err(CommandError::lasting("Match ID is required to resume."));
        }
        let (base, token, cursor) = {
            let guard = self.session.lock().await;
            let Some(sess) = guard.as_ref() else {
                return Err(CommandError::lasting(
                    "Sign in to VERA 20000 Online before resuming a match.",
                ));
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
            .map_err(|e| CommandError::lost(format!("Failed to reach /v1/match/resume: {e}")))?;
        let status = res.status();
        let body = res.text().await.unwrap_or_default();
        if !self.signed_in_with(&token).await {
            return Err(CommandError::lasting("Not signed in to VERA 20000 Online."));
        }
        if !status.is_success() {
            return Err(CommandError {
                temporary: temporary_status(status),
                ..CommandError::lasting(extract_api_error(status, &body))
            });
        }
        let parsed: Value = serde_json::from_str(&body).map_err(|e| {
            CommandError::lasting(format!("Invalid /v1/match/resume JSON: {e}"))
        })?;
        let (resume, event) =
            parse_match_resume_response(&parsed, trimmed, cursor).map_err(CommandError::lasting)?;
        let new_cursor = resume.cursor;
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
        Ok(resume)
    }
}
