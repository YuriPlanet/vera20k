use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

const MAX_IPC_FRAME_BYTES: usize = 64 * 1024;
const RECONNECT_BACKOFF: Duration = Duration::from_secs(10);
#[cfg(unix)]
const IO_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscordPresencePayload {
    pub details: String,
    pub state: String,
    #[serde(default)]
    pub start_timestamp: Option<u64>,
    #[serde(default)]
    pub party_id: Option<String>,
    #[serde(default)]
    pub party_size: Option<u32>,
    #[serde(default)]
    pub party_max: Option<u32>,
    #[serde(default)]
    pub large_image: Option<String>,
    #[serde(default)]
    pub large_text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscordRpcStatus {
    pub enabled: bool,
    pub connected: bool,
    pub has_app_id: bool,
    pub app_id_source: String,
    pub last_error: Option<String>,
}

enum RpcCommand {
    Configure {
        enabled: bool,
        app_id: Option<String>,
        reply: Option<tokio::sync::oneshot::Sender<DiscordRpcStatus>>,
    },
    SetPresence(Option<DiscordPresencePayload>),
    Shutdown(Option<mpsc::Sender<()>>),
}

/// Validates a Discord Application ID (Snowflake: 17..=22 ASCII digits).
pub fn validate_discord_app_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if (17..=22).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn resolve_app_id(configured: Option<&str>) -> (Option<String>, &'static str) {
    if let Some(id) = configured.and_then(validate_discord_app_id) {
        return (Some(id), "config");
    }
    if let Ok(env_id) = std::env::var("VERA20K_DISCORD_APP_ID") {
        if let Some(id) = validate_discord_app_id(&env_id) {
            return (Some(id), "env");
        }
    }
    if let Some(compile_id) = option_env!("VERA20K_DISCORD_APP_ID") {
        if let Some(id) = validate_discord_app_id(compile_id) {
            return (Some(id), "env");
        }
    }
    (None, "none")
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect();
    cleaned.trim().to_string()
}

/// Builds the JSON payload for Discord IPC `SET_ACTIVITY` (or clear activity when `None`).
pub fn build_set_activity_payload(
    pid: u32,
    presence: Option<&DiscordPresencePayload>,
    nonce: &str,
) -> Value {
    let activity = match presence {
        None => Value::Null,
        Some(p) => {
            let mut obj = serde_json::Map::new();
            let details = truncate_str(&p.details, 128);
            if !details.is_empty() {
                obj.insert("details".to_string(), Value::String(details));
            }
            let state = truncate_str(&p.state, 128);
            if !state.is_empty() {
                obj.insert("state".to_string(), Value::String(state));
            }
            if let Some(start) = p.start_timestamp.filter(|&ts| ts > 0) {
                obj.insert("timestamps".to_string(), json!({ "start": start }));
            }
            if let (Some(sz), Some(mx)) = (p.party_size, p.party_max) {
                if sz >= 1 && mx >= sz {
                    let mut party = serde_json::Map::new();
                    if let Some(ref pid_str) = p.party_id {
                        let clean_pid = truncate_str(pid_str, 64);
                        if !clean_pid.is_empty() {
                            party.insert("id".to_string(), Value::String(clean_pid));
                        }
                    }
                    party.insert("size".to_string(), json!([sz, mx]));
                    obj.insert("party".to_string(), Value::Object(party));
                }
            }
            let large_img = p
                .large_image
                .as_deref()
                .map(|s| truncate_str(s, 64))
                .filter(|s| !s.is_empty());
            let large_txt = p
                .large_text
                .as_deref()
                .map(|s| truncate_str(s, 128))
                .filter(|s| !s.is_empty());
            if large_img.is_some() || large_txt.is_some() {
                let mut assets = serde_json::Map::new();
                if let Some(img) = large_img {
                    assets.insert("large_image".to_string(), Value::String(img));
                }
                if let Some(txt) = large_txt {
                    assets.insert("large_text".to_string(), Value::String(txt));
                }
                obj.insert("assets".to_string(), Value::Object(assets));
            }
            Value::Object(obj)
        }
    };

    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": activity
        },
        "nonce": nonce
    })
}

pub fn encode_ipc_frame(opcode: u32, payload: &Value) -> Result<Vec<u8>, String> {
    let body = serde_json::to_vec(payload)
        .map_err(|e| format!("Failed to serialize Discord IPC payload: {e}"))?;
    let len = u32::try_from(body.len()).map_err(|_| "Discord IPC payload too large".to_string())?;
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&opcode.to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

pub fn read_ipc_frame<R: Read>(reader: &mut R) -> Result<(u32, Value), String> {
    let mut header = [0u8; 8];
    reader
        .read_exact(&mut header)
        .map_err(|e| format!("Failed reading Discord IPC header: {e}"))?;
    let op = u32::from_le_bytes(header[0..4].try_into().unwrap());
    let len = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
    if len > MAX_IPC_FRAME_BYTES {
        return Err(format!("Discord IPC frame exceeds {MAX_IPC_FRAME_BYTES} bytes"));
    }
    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .map_err(|e| format!("Failed reading Discord IPC body: {e}"))?;
    let val: Value = serde_json::from_slice(&body)
        .map_err(|e| format!("Invalid Discord IPC JSON response: {e}"))?;
    Ok((op, val))
}

#[cfg(unix)]
struct IpcSocket(std::os::unix::net::UnixStream);

#[cfg(windows)]
struct IpcSocket(std::fs::File);

#[cfg(unix)]
fn candidate_unix_ipc_paths() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for key in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                let base = PathBuf::from(trimmed);
                if !dirs.contains(&base) {
                    dirs.push(base.clone());
                }
                // Flatpak & Snap Discord sandbox socket paths on Linux
                for sub in ["app/com.discordapp.Discord", "snap.discord"] {
                    let extra = base.join(sub);
                    if !dirs.contains(&extra) {
                        dirs.push(extra);
                    }
                }
            }
        }
    }
    let tmp = PathBuf::from("/tmp");
    if !dirs.contains(&tmp) {
        dirs.push(tmp);
    }

    let mut paths = Vec::new();
    for dir in dirs {
        for i in 0..10 {
            paths.push(dir.join(format!("discord-ipc-{i}")));
        }
    }
    paths
}

impl IpcSocket {
    #[cfg(unix)]
    fn connect_any() -> Result<Self, String> {
        for path in candidate_unix_ipc_paths() {
            if let Ok(stream) = std::os::unix::net::UnixStream::connect(&path) {
                let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
                return Ok(Self(stream));
            }
        }
        Err("Discord client is not running locally.".to_string())
    }

    #[cfg(windows)]
    fn connect_any() -> Result<Self, String> {
        for i in 0..10 {
            let pipe = format!(r"\\.\pipe\discord-ipc-{i}");
            if let Ok(file) = std::fs::OpenOptions::new().read(true).write(true).open(&pipe) {
                return Ok(Self(file));
            }
        }
        Err("Discord client is not running locally.".to_string())
    }

    fn send_and_read(&mut self, opcode: u32, payload: &Value) -> Result<(u32, Value), String> {
        let frame = encode_ipc_frame(opcode, payload)?;
        self.0
            .write_all(&frame)
            .map_err(|e| format!("Failed writing to Discord IPC: {e}"))?;
        let _ = self.0.flush();
        for _ in 0..4 {
            let (op, val) = read_ipc_frame(&mut self.0)?;
            if op == OP_PING {
                let pong = encode_ipc_frame(OP_PONG, &val)?;
                let _ = self.0.write_all(&pong);
                let _ = self.0.flush();
                continue;
            }
            return Ok((op, val));
        }
        Err("Too many interleaved Discord IPC ping frames.".to_string())
    }

    fn handshake(&mut self, app_id: &str) -> Result<(), String> {
        let payload = json!({ "v": 1, "client_id": app_id });
        let (op, val) = self.send_and_read(OP_HANDSHAKE, &payload)?;
        if op == OP_CLOSE {
            let msg = val
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("Discord rejected handshake (check Application ID).");
            return Err(msg.to_string());
        }
        if op == OP_FRAME && val.get("evt").and_then(|e| e.as_str()) == Some("READY") {
            return Ok(());
        }
        Err("Unexpected Discord IPC handshake response.".to_string())
    }

    fn set_activity(&mut self, presence: Option<&DiscordPresencePayload>) -> Result<(), String> {
        let nonce = Uuid::new_v4().to_string();
        let payload = build_set_activity_payload(std::process::id(), presence, &nonce);
        let (op, val) = self.send_and_read(OP_FRAME, &payload)?;
        if op == OP_CLOSE {
            return Err("Discord closed IPC connection.".to_string());
        }
        if val.get("evt").and_then(|e| e.as_str()) == Some("ERROR") {
            let msg = val
                .get("data")
                .and_then(|d| d.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or("Discord returned an activity error.");
            return Err(msg.to_string());
        }
        Ok(())
    }

    fn close_gracefully(mut self) {
        let _ = self.set_activity(None);
        if let Ok(frame) = encode_ipc_frame(OP_CLOSE, &json!({})) {
            let _ = self.0.write_all(&frame);
        }
    }
}

pub struct DiscordRpcManager {
    tx: Mutex<Sender<RpcCommand>>,
    status: Arc<Mutex<DiscordRpcStatus>>,
}

impl DiscordRpcManager {
    pub fn new(initial_enabled: bool, initial_app_id: Option<String>) -> Self {
        let (resolved_id, source) = resolve_app_id(initial_app_id.as_deref());
        let status = Arc::new(Mutex::new(DiscordRpcStatus {
            enabled: initial_enabled,
            connected: false,
            has_app_id: resolved_id.is_some(),
            app_id_source: source.to_string(),
            last_error: None,
        }));
        let (tx, rx) = mpsc::channel::<RpcCommand>();
        let worker_status = Arc::clone(&status);

        std::thread::Builder::new()
            .name("discord-rpc-worker".to_string())
            .spawn(move || {
                let mut enabled = initial_enabled;
                let mut app_id = resolved_id;
                let mut sock: Option<IpcSocket> = None;
                let mut last_attempt: Option<Instant> = None;
                let mut desired_presence: Option<DiscordPresencePayload> = None;

                let update_status = |st: &Arc<Mutex<DiscordRpcStatus>>,
                                     en: bool,
                                     conn: bool,
                                     has_id: bool,
                                     src: Option<&str>,
                                     err: Option<String>| -> DiscordRpcStatus {
                    if let Ok(mut guard) = st.lock() {
                        guard.enabled = en;
                        guard.connected = conn;
                        guard.has_app_id = has_id;
                        if let Some(s) = src {
                            guard.app_id_source = s.to_string();
                        }
                        guard.last_error = err;
                        return guard.clone();
                    }
                    DiscordRpcStatus {
                        enabled: en,
                        connected: conn,
                        has_app_id: has_id,
                        app_id_source: src.unwrap_or("none").to_string(),
                        last_error: err,
                    }
                };

                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        RpcCommand::Shutdown(done) => {
                            if let Some(s) = sock.take() {
                                s.close_gracefully();
                            }
                            if let Some(tx_done) = done {
                                let _ = tx_done.send(());
                            }
                            break;
                        }
                        RpcCommand::Configure {
                            enabled: next_en,
                            app_id: next_raw_id,
                            reply,
                        } => {
                            let (next_id, next_src) = resolve_app_id(next_raw_id.as_deref());
                            let id_changed = next_id != app_id;
                            enabled = next_en;
                            app_id = next_id;
                            last_attempt = None;

                            if !enabled || id_changed {
                                if let Some(s) = sock.take() {
                                    s.close_gracefully();
                                }
                            }
                            let final_status = if !enabled {
                                update_status(
                                    &worker_status,
                                    false,
                                    false,
                                    app_id.is_some(),
                                    Some(next_src),
                                    None,
                                )
                            } else if let Some(ref active_id) = app_id {
                                if let Some(ref mut existing) = sock {
                                    // Reuse already-connected socket when App ID didn't change.
                                    let res = if let Some(ref p) = desired_presence {
                                        existing.set_activity(Some(p))
                                    } else {
                                        Ok(())
                                    };
                                    match res {
                                        Ok(()) => update_status(
                                            &worker_status,
                                            true,
                                            true,
                                            true,
                                            Some(next_src),
                                            None,
                                        ),
                                        Err(err) => {
                                            sock = None;
                                            last_attempt = Some(Instant::now());
                                            update_status(
                                                &worker_status,
                                                true,
                                                false,
                                                true,
                                                Some(next_src),
                                                Some(err),
                                            )
                                        }
                                    }
                                } else {
                                    match IpcSocket::connect_any().and_then(|mut s| {
                                        s.handshake(active_id)?;
                                        if let Some(ref p) = desired_presence {
                                            s.set_activity(Some(p))?;
                                        }
                                        Ok(s)
                                    }) {
                                        Ok(s) => {
                                            sock = Some(s);
                                            update_status(
                                                &worker_status,
                                                true,
                                                true,
                                                true,
                                                Some(next_src),
                                                None,
                                            )
                                        }
                                        Err(err) => {
                                            last_attempt = Some(Instant::now());
                                            update_status(
                                                &worker_status,
                                                true,
                                                false,
                                                true,
                                                Some(next_src),
                                                Some(err),
                                            )
                                        }
                                    }
                                }
                            } else {
                                update_status(
                                    &worker_status,
                                    true,
                                    false,
                                    false,
                                    Some(next_src),
                                    Some("Configure a Discord Application ID to connect.".to_string()),
                                )
                            };

                            if let Some(tx_reply) = reply {
                                let _ = tx_reply.send(final_status);
                            }
                        }
                        RpcCommand::SetPresence(next_presence) => {
                            desired_presence = next_presence.clone();
                            if !enabled {
                                continue;
                            }
                            let Some(ref active_id) = app_id else {
                                update_status(
                                    &worker_status,
                                    true,
                                    false,
                                    false,
                                    None,
                                    Some("Configure a Discord Application ID to connect.".to_string()),
                                );
                                continue;
                            };

                            if sock.is_none() {
                                let should_try = last_attempt
                                    .map(|t| t.elapsed() >= RECONNECT_BACKOFF)
                                    .unwrap_or(true);
                                if !should_try {
                                    continue;
                                }
                                last_attempt = Some(Instant::now());
                                match IpcSocket::connect_any().and_then(|mut s| {
                                    s.handshake(active_id)?;
                                    Ok(s)
                                }) {
                                    Ok(s) => {
                                        sock = Some(s);
                                    }
                                    Err(err) => {
                                        update_status(
                                            &worker_status,
                                            true,
                                            false,
                                            true,
                                            None,
                                            Some(err),
                                        );
                                        continue;
                                    }
                                }
                            }

                            if let Some(ref mut s) = sock {
                                match s.set_activity(desired_presence.as_ref()) {
                                    Ok(()) => {
                                        update_status(
                                            &worker_status,
                                            true,
                                            true,
                                            true,
                                            None,
                                            None,
                                        );
                                    }
                                    Err(err) => {
                                        sock = None;
                                        last_attempt = Some(Instant::now());
                                        update_status(
                                            &worker_status,
                                            true,
                                            false,
                                            true,
                                            None,
                                            Some(err),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            })
            .expect("spawn discord-rpc-worker");

        Self {
            tx: Mutex::new(tx),
            status,
        }
    }

    pub async fn configure_async(&self, enabled: bool, app_id: Option<String>) -> DiscordRpcStatus {
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(RpcCommand::Configure {
                enabled,
                app_id,
                reply: Some(reply_tx),
            });
        }
        match tokio::time::timeout(Duration::from_secs(3), reply_rx).await {
            Ok(Ok(st)) => st,
            _ => self.status(),
        }
    }

    pub fn set_presence(&self, presence: Option<DiscordPresencePayload>) -> DiscordRpcStatus {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(RpcCommand::SetPresence(presence));
        }
        self.status()
    }

    pub fn status(&self) -> DiscordRpcStatus {
        self.status
            .lock()
            .map(|g| g.clone())
            .unwrap_or(DiscordRpcStatus {
                enabled: false,
                connected: false,
                has_app_id: false,
                app_id_source: "none".to_string(),
                last_error: None,
            })
    }

    pub fn shutdown(&self) {
        let (done_tx, done_rx) = mpsc::channel();
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(RpcCommand::Shutdown(Some(done_tx)));
        }
        let _ = done_rx.recv_timeout(Duration::from_millis(400));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn validate_discord_app_id_enforces_snowflake_digits() {
        assert_eq!(
            validate_discord_app_id(" 123456789012345678 "),
            Some("123456789012345678".to_string())
        );
        assert_eq!(validate_discord_app_id("12345"), None);
        assert_eq!(validate_discord_app_id("123456789012345678a"), None);
        assert_eq!(validate_discord_app_id(""), None);
    }

    #[test]
    fn encode_and_decode_ipc_frame_roundtrips_and_rejects_oversized() {
        let payload = json!({ "v": 1, "client_id": "123456789012345678" });
        let bytes = encode_ipc_frame(OP_HANDSHAKE, &payload).unwrap();
        let mut cursor = Cursor::new(bytes);
        let (op, decoded) = read_ipc_frame(&mut cursor).unwrap();
        assert_eq!(op, OP_HANDSHAKE);
        assert_eq!(decoded, payload);

        // Oversized frame header (> 64 KiB) is rejected
        let mut huge = Vec::new();
        huge.extend_from_slice(&OP_FRAME.to_le_bytes());
        huge.extend_from_slice(&((MAX_IPC_FRAME_BYTES as u32) + 1).to_le_bytes());
        assert!(read_ipc_frame(&mut Cursor::new(huge)).is_err());
    }

    #[test]
    fn build_set_activity_payload_formats_party_timestamps_and_truncates_safely() {
        let p = DiscordPresencePayload {
            details: "In Lobby — Heck Freezes Over".to_string(),
            state: "Friday Night 4v4".to_string(),
            start_timestamp: Some(1_700_000_000),
            party_id: Some("room-42".to_string()),
            party_size: Some(6),
            party_max: Some(8),
            large_image: Some("vera20k".to_string()),
            large_text: Some("VERA20k".to_string()),
        };
        let doc = build_set_activity_payload(999, Some(&p), "nonce-1");
        assert_eq!(doc["cmd"], "SET_ACTIVITY");
        assert_eq!(doc["args"]["pid"], 999);
        assert_eq!(doc["args"]["activity"]["details"], "In Lobby — Heck Freezes Over");
        assert_eq!(doc["args"]["activity"]["party"]["size"], json!([6, 8]));
        assert_eq!(doc["args"]["activity"]["timestamps"]["start"], 1_700_000_000);

        let cleared = build_set_activity_payload(999, None, "nonce-2");
        assert!(cleared["args"]["activity"].is_null());
    }

    #[cfg(unix)]
    #[test]
    fn unix_ipc_handshake_and_set_activity_roundtrip_over_mock_socket() {
        use std::os::unix::net::{UnixListener, UnixStream};

        let sock_path = std::env::temp_dir().join(format!(
            "vera_discord_ipc_test_{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&sock_path);
        let listener = UnixListener::bind(&sock_path).unwrap();

        let server = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let (op0, v0) = read_ipc_frame(&mut conn).unwrap();
            assert_eq!(op0, OP_HANDSHAKE);
            assert_eq!(v0["client_id"], "123456789012345678");
            let ready = encode_ipc_frame(OP_FRAME, &json!({ "evt": "READY", "data": {} })).unwrap();
            conn.write_all(&ready).unwrap();

            let (op1, v1) = read_ipc_frame(&mut conn).unwrap();
            assert_eq!(op1, OP_FRAME);
            assert_eq!(v1["cmd"], "SET_ACTIVITY");
            assert_eq!(v1["args"]["activity"]["details"], "Queued · 1v1 Quick Match");
            let ack = encode_ipc_frame(OP_FRAME, &json!({ "cmd": "SET_ACTIVITY", "evt": null })).unwrap();
            conn.write_all(&ack).unwrap();
        });

        let stream = UnixStream::connect(&sock_path).unwrap();
        let mut client = IpcSocket(stream);
        client.handshake("123456789012345678").unwrap();
        client
            .set_activity(Some(&DiscordPresencePayload {
                details: "Queued · 1v1 Quick Match".to_string(),
                state: "Searching for opponent".to_string(),
                start_timestamp: Some(1_700_000_123),
                party_id: None,
                party_size: None,
                party_max: None,
                large_image: Some("vera20k".to_string()),
                large_text: Some("VERA20k".to_string()),
            }))
            .unwrap();

        server.join().unwrap();
        let _ = std::fs::remove_file(&sock_path);
    }

    #[test]
    fn configure_async_returns_post_worker_status_and_shutdown_completes() {
        let mgr = DiscordRpcManager::new(false, None);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let st = rt.block_on(mgr.configure_async(true, None));
        assert!(st.enabled);
        assert!(!st.connected);
        assert!(!st.has_app_id);
        assert!(st.last_error.is_some());

        let st_off = rt.block_on(mgr.configure_async(false, None));
        assert!(!st_off.enabled);
        assert!(st_off.last_error.is_none());

        mgr.shutdown();
    }
}
