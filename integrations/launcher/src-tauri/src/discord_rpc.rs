use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vera20k_util::util::discord_ipc::{IpcSocket, APPLICATION_ID};

const RECONNECT_BACKOFF: Duration = Duration::from_secs(10);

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
    (Some(APPLICATION_ID.to_owned()), "default")
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect();
    cleaned.trim().to_string()
}

fn launcher_activity(presence: Option<&DiscordPresencePayload>) -> Value {
    match presence {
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
                                     err: Option<String>|
                 -> DiscordRpcStatus {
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

                loop {
                    let cmd = if enabled && desired_presence.is_some() && sock.is_none() {
                        match rx.recv_timeout(RECONNECT_BACKOFF) {
                            Ok(cmd) => cmd,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                RpcCommand::SetPresence(desired_presence.clone())
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                    } else if let Ok(cmd) = rx.recv() {
                        cmd
                    } else {
                        break;
                    };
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
                                desired_presence = None;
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
                                        existing.set_activity(launcher_activity(Some(p)))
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
                                            s.set_activity(launcher_activity(Some(p)))?;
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
                                    Some(
                                        "Configure a Discord Application ID to connect."
                                            .to_string(),
                                    ),
                                )
                            };

                            if let Some(tx_reply) = reply {
                                let _ = tx_reply.send(final_status);
                            }
                        }
                        RpcCommand::SetPresence(next_presence) => {
                            if !enabled {
                                continue;
                            }
                            desired_presence = next_presence;
                            if desired_presence.is_none() && sock.is_none() {
                                continue;
                            }
                            let Some(ref active_id) = app_id else {
                                update_status(
                                    &worker_status,
                                    true,
                                    false,
                                    false,
                                    None,
                                    Some(
                                        "Configure a Discord Application ID to connect."
                                            .to_string(),
                                    ),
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
                                match s.set_activity(launcher_activity(desired_presence.as_ref())) {
                                    Ok(()) => {
                                        update_status(&worker_status, true, true, true, None, None);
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

    #[test]
    fn launcher_uses_the_game_application_unless_overridden() {
        let (id, source) = resolve_app_id(None);
        if source == "default" {
            assert_eq!(id.as_deref(), Some(APPLICATION_ID));
        } else {
            assert_eq!(source, "env");
            assert!(id.is_some());
        }
        assert_eq!(
            resolve_app_id(Some("123456789012345678")),
            (Some("123456789012345678".into()), "config")
        );
    }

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
        let doc = launcher_activity(Some(&p));
        assert_eq!(doc["details"], "In Lobby — Heck Freezes Over");
        assert_eq!(doc["party"]["size"], json!([6, 8]));
        assert_eq!(doc["timestamps"]["start"], 1_700_000_000);
        assert_eq!(doc["assets"]["large_image"], "vera20k");

        let mut long = p;
        long.details = format!("\n{}", "北".repeat(140));
        assert_eq!(launcher_activity(Some(&long))["details"], "北".repeat(128));

        assert!(launcher_activity(None).is_null());
    }

    #[test]
    fn configure_async_returns_post_worker_status_and_shutdown_completes() {
        let mgr = DiscordRpcManager::new(false, None);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let st = rt.block_on(mgr.configure_async(false, Some("123456789012345678".into())));
        assert!(!st.enabled);
        assert!(!st.connected);
        assert!(st.has_app_id);
        assert_eq!(st.app_id_source, "config");
        assert!(st.last_error.is_none());

        let st_off = rt.block_on(mgr.configure_async(false, None));
        assert!(!st_off.enabled);
        assert!(st_off.has_app_id);
        assert!(matches!(st_off.app_id_source.as_str(), "default" | "env"));
        assert!(st_off.last_error.is_none());

        mgr.shutdown();
    }
}
