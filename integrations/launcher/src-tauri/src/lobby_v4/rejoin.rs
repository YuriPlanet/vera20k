//! Resume an interrupted launcher game. Startup only sees the offer. Clicking
//! Reconnect asks the original lobby for a new grant on the same session.
//! Credentials stay in the native launcher and its child game.

use super::{normalize_lobby_url, ActiveSession, LobbyManager};
use crate::config::{app_data_dir, load_config};
use crate::vera_cli::RunningEngine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::AppHandle;
use uuid::Uuid;
use vera20k_util::util::match_rejoin::{self, Record};

pub(crate) fn directory() -> PathBuf {
    app_data_dir().join("rejoin")
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RejoinOffer {
    match_id: String,
    map_name: String,
    expires_epoch_ms: u64,
}

/// Only after a successful rejoin, return the public room settings the
/// launcher needs to handle Quick Match completion or a custom rematch.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RejoinedGame {
    pid: u32,
    back_to_room: bool,
    host_options: Value,
    official_ruleset: Option<Value>,
    map_path: Option<String>,
}

/// Private to the native launcher. In particular this stores no password,
/// remembered sign-in, chat history, watch credentials or old relay keys.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct PlayerLaunch {
    pub(super) session: ActiveSession,
    pub start: Value,
    pub options: Value,
    pub map: Option<String>,
    pub mod_folder: Option<String>,
    pub back_to_room: bool,
}

impl PlayerLaunch {
    pub(super) fn map_name(&self) -> &str {
        self.options["map_metadata"]["display_name"]
            .as_str()
            .unwrap_or("Online Match")
    }

    pub(crate) fn save(&self, dir: &Path) -> std::io::Result<()> {
        let mut local = self.clone();
        local
            .start
            .as_object_mut()
            .ok_or(std::io::ErrorKind::InvalidData)?
            .remove("relay");
        let id = self.start["match_id"]
            .as_str()
            .ok_or(std::io::ErrorKind::InvalidData)?;
        match_rejoin::prepare(dir, id, local)
    }

    pub(super) fn apply_grant(&mut self, value: &Value, id: &str) -> Result<(), String> {
        let (grant, _) = super::parse_match_resume_response(value, id, self.session.cursor)?;
        if grant.relay.source_index.is_none() || grant.relay.source_index != self.source() {
            return Err("The lobby returned a different player seat.".into());
        }
        self.session.cursor = grant.cursor;
        self.start["relay"] = value["relay"].clone();
        Ok(())
    }

    pub(super) fn source(&self) -> Option<u64> {
        self.start["users"].as_array()?.iter().find(|user| {
            user["player_id"].as_str() == Some(&self.session.player_id)
                && user["name"].as_str() == Some(&self.session.nickname)
        })?["source_index"]
            .as_u64()
    }
}

fn load(
    dir: &Path,
    base: &str,
    current: Option<&ActiveSession>,
) -> Option<(Record<PlayerLaunch>, SystemTime)> {
    let (record, expires) = match_rejoin::candidate::<PlayerLaunch>(dir, SystemTime::now())?;
    let launch = &record.launch;
    let session = &launch.session;
    let id = record.match_id.as_str();
    if session.lobby_url != base
        || current.is_some_and(|s| {
            s.token != session.token || s.player_id != session.player_id || s.lobby_url != base
        })
    {
        return None;
    }
    if Uuid::parse_str(id).is_err()
        || session.active_match_id.as_deref() != Some(id)
        || launch.start["match_id"].as_str() != Some(id)
        || launch.source().is_none()
        || record.pings.len() != launch.start["users"].as_array()?.len()
        || record.pings.iter().any(|&ping| ping > 30_000)
        || session.token.is_empty()
    {
        match_rejoin::forget(dir, id);
        return None;
    }
    Some((record, expires))
}

pub(super) fn still_available(id: &str, session: &ActiveSession) -> bool {
    load(&directory(), &configured_lobby(), Some(session))
        .is_some_and(|(record, _)| record.match_id == id)
}

fn configured_lobby() -> String {
    normalize_lobby_url(Some(&load_config().lobby_url))
}

impl LobbyManager {
    pub async fn rejoin_offer(&self) -> Option<RejoinOffer> {
        let guard = self.session.lock().await;
        let (record, expires) = load(&directory(), &configured_lobby(), guard.as_ref())?;
        Some(RejoinOffer {
            match_id: record.match_id,
            map_name: record.launch.map_name().to_owned(),
            expires_epoch_ms: expires.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64,
        })
    }

    pub async fn rejoin_saved(
        &self,
        app: &AppHandle,
        running: &RunningEngine,
        vera_bin: &str,
        ra2_dir: &str,
        match_id: &str,
    ) -> Result<RejoinedGame, String> {
        if running.busy() {
            return Err("VERA20k is already running.".into());
        }
        let base = configured_lobby();
        let (record, _) = load(&directory(), &base, self.session.lock().await.as_ref())
            .filter(|(record, _)| record.match_id == match_id)
            .ok_or("This match is no longer available to reconnect.")?;
        let mut launch = record.launch;
        self.refresh_player_grant(app, &mut launch, match_id)
            .await?;
        let game = self
            .spawn_player(
                app,
                running,
                vera_bin,
                ra2_dir,
                &mut launch,
                Some(&record.pings),
                true,
            )
            .await?;
        Ok(RejoinedGame {
            pid: game.pid,
            back_to_room: launch.back_to_room,
            host_options: launch.options,
            official_ruleset: launch.start.get("official_ruleset").cloned(),
            map_path: launch.map,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lobby_v4::{
        build_player_relay_spawn_ini_with_resume, RelayResumeConfig, RelayRoomKeys,
    };
    use serde_json::json;
    use std::collections::HashMap;

    const ID: &str = "44444444-5555-6666-7777-888888888888";
    const BASE: &str = "https://example.invalid";

    fn launch(account: bool) -> PlayerLaunch {
        PlayerLaunch {
            session: ActiveSession {
                lobby_url: BASE.into(),
                player_id: "p1".into(),
                nickname: "Blue".into(),
                token: "fixture".into(),
                account,
                features: vec!["relay_probes".into()],
                motd: None,
                cursor: 40,
                stream_mode: "ws".into(),
                active_match_id: Some(ID.into()),
                room_tournament: 0,
                room_quick_coop: true,
                watch_started: HashMap::from([("other".into(), json!({"watch": true}))]),
                newest_requests: HashMap::new(),
            },
            start: json!({
                "match_id": ID, "seed": 42, "rules_digest": "f".repeat(64),
                "users": [
                    {"name": "Red", "source_index": 0, "player_id": "p0"},
                    {"name": "Blue", "source_index": 1, "player_id": "p1"}
                ],
                "relay": {"source_index": 1, "ticket": "obsolete"}
            }),
            options: json!({"map_metadata": {"display_name": "Ice Lake"}, "launch": {
                "humans": [{"name": "Red"}, {"name": "Blue"}], "mode": {"id": 1}
            }}),
            map: Some("ice.map".into()),
            mod_folder: Some("test-mod".into()),
            back_to_room: false,
        }
    }

    fn grant(source: u64) -> Value {
        json!({"match_id": ID, "cursor": 88, "relay": {
            "address": "198.51.100.1:5000", "ticket": "fresh", "source_index": source,
            "packet_key": "pk", "payload_key": "pl", "ordering_certificate": "oc"
        }})
    }

    #[test]
    fn restart_rebuilds_the_same_seat_and_room_with_fresh_credentials() {
        for account in [false, true] {
            let dir = std::env::temp_dir().join(format!("rejoin-{}", Uuid::new_v4()));
            launch(account).save(&dir).unwrap();
            assert!(load(&dir, BASE, None).is_none());
            let game = match_rejoin::LiveMatch::confirm(dir.clone(), ID, &[19, 42]).unwrap();
            assert!(load(&dir, BASE, None).is_none());
            drop(game);
            assert!(load(&dir, "https://other.invalid", None).is_none());
            let mut other = launch(account).session;
            other.token = "different".into();
            assert!(load(&dir, BASE, Some(&other)).is_none());

            let (record, _) = load(&dir, BASE, None).unwrap();
            let mut restored = record.launch;
            assert!(restored.start.get("relay").is_none());
            assert!(restored.session.watch_started.is_empty());
            assert_eq!(restored.session.account, account);
            assert!(restored.session.room_quick_coop);
            assert_eq!(restored.map_name(), "Ice Lake");
            assert_eq!(restored.mod_folder.as_deref(), Some("test-mod"));
            assert_eq!(restored.map.as_deref(), Some("ice.map"));
            assert!(restored.apply_grant(&grant(0), ID).is_err());
            assert!(restored.apply_grant(&grant(1), "other").is_err());
            restored.apply_grant(&grant(1), ID).unwrap();
            let player = &restored.session;
            let ini = build_player_relay_spawn_ini_with_resume(
                &restored.start,
                &restored.options,
                &player.player_id,
                &player.nickname,
                &player.lobby_url,
                &player.token,
                Some(&RelayResumeConfig {
                    pings: record.pings,
                    cursor: player.cursor,
                }),
                RelayRoomKeys::default(),
            )
            .unwrap();
            assert!(ini.contains("Name=Blue\n"));
            assert!(ini.contains("SourceIndex=1\n"));
            assert!(ini.contains("ResumePings=19,42\nResumeCursor=88"));
            assert!(ini.contains("Ticket=fresh\n"));
            assert!(!ini.contains("obsolete"));
            match_rejoin::forget(&dir, ID);
            // The recovery lock file remains so every launcher uses the same lock.
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
}
