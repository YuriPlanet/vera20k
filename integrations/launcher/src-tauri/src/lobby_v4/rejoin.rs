//! Resume an interrupted launcher game. Startup only sees the offer. Clicking
//! Reconnect asks the original lobby for a new grant on the same session.
//! Credentials stay in the native launcher and its child game.

use super::{normalize_lobby_url, ActiveSession, LobbyManager};
use crate::config::{app_data_dir, load_config};
use crate::vera_cli::RunningEngine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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

    /// Whether the computer plays the base of a player who is away, who can
    /// then come back.
    fn keeps_place(&self) -> bool {
        self.options["launch"]["options"]["computer_takeover"] == true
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

/// Whether this session gets its player back into the match saved in `dir`.
pub(super) fn offered(dir: &Path, session: &ActiveSession) -> bool {
    load(dir, &session.lobby_url, Some(session)).is_some()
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
        let game = self
            .return_player(
                app,
                running,
                vera_bin,
                ra2_dir,
                &mut launch,
                match_id,
                &record.pings,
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

    /// The game closed on a match it had not finished: it crashed, was stopped
    /// or lost its connection. If it told the lobby so itself, the lobby
    /// refuses this. `fresh` is the first game of the match. A start that never
    /// became a match is the page's to give back.
    pub(crate) fn game_lost(&self, launch: PlayerLaunch, fresh: bool) {
        if fresh && !offered(&directory(), &launch.session) {
            return;
        }
        let lobby = self.clone();
        // From before the page hears of it and offers the way back.
        let report = self.away_report.clone().blocking_lock_owned();
        tauri::async_runtime::spawn(async move {
            lobby.away(&launch).await;
            drop(report);
        });
    }

    /// The lobby counts a player as there until their game says otherwise,
    /// from the moment it lets them into a match, and nobody's room comes back
    /// before that. With Computer Takeover this says it for a game that can't.
    /// The player can still come back.
    pub(super) async fn away(&self, launch: &PlayerLaunch) {
        if !launch.keeps_place() {
            return;
        }
        let session = &launch.session;
        let guard = self.session.lock().await;
        let read = guard
            .as_ref()
            .filter(|active| active.token == session.token)
            .map_or(session.cursor, |active| active.cursor);
        drop(guard);
        let _ = self
            .fresh_http
            .post(format!("{}/v1/commands", session.lobby_url))
            .bearer_auth(&session.token)
            .json(&json!({
                "request_id": Uuid::new_v4().to_string(),
                "after": read,
                "operation": "finish",
                "payload": {
                    "match_id": launch.start["match_id"],
                    "back_to_room": launch.back_to_room,
                    "result": "disconnected",
                    "can_return": true
                }
            }))
            .send()
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lobby_v4::{
        build_player_relay_spawn_ini_with_resume, RelayResumeConfig, RelayRoomKeys,
    };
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
                requests: Default::default(),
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

    /// What the launcher tells a lobby, for which Windows lacks the mock app.
    #[cfg(not(windows))]
    mod told_lobby {
        use super::*;
        use crate::lobby_v4::ws_tests::{lobby_reading, read_request};
        use futures_util::future::join;
        use std::io::Write;
        use std::net::TcpListener;
        use std::sync::mpsc;
        use std::time::Duration;
        use tauri::async_runtime::block_on;
        use tauri::test::mock_app;

        /// The launcher `player` is signed in with, and what their lobby is asked.
        fn signed_in(player: &mut PlayerLaunch) -> (LobbyManager, mpsc::Receiver<(String, Value)>) {
            let (asked, requests) = mpsc::channel();
            player.session.lobby_url = lobby_reading(
                move |request| {
                    asked.send(request).unwrap();
                    Some((200, json!({ "events": [], "cursor": 40 })))
                },
                Value::Null,
            );
            let launcher = LobbyManager::default();
            *block_on(launcher.session.lock()) = Some(player.session.clone());
            (launcher, requests)
        }

        #[test]
        fn closing_the_launcher_keeps_the_session_that_gets_a_player_back() {
            for (left_for_now, playing, signs_out) in [
                (false, false, true),
                (true, false, false),
                (false, true, false),
            ] {
                let dir = std::env::temp_dir().join(format!("rejoin-{}", Uuid::new_v4()));
                let mut player = launch(false);
                let (launcher, requests) = signed_in(&mut player);
                player.save(&dir).unwrap();
                drop(match_rejoin::LiveMatch::confirm(dir.clone(), ID, &[19, 42]).unwrap());
                if !left_for_now {
                    match_rejoin::forget(&dir, ID);
                }
                let app = mock_app();
                block_on(launcher.close(app.handle(), &dir, playing));
                let asked: Vec<_> = requests.try_iter().map(|(request, _)| request).collect();
                assert_eq!(asked, if signs_out { vec!["logout"] } else { vec![] });
                assert_eq!(block_on(launcher.session.lock()).is_none(), signs_out);
                // Whoever signs in again signs out first, whatever they left behind.
                block_on(launcher.sign_out(app.handle()));
                assert_eq!(requests.try_iter().count(), usize::from(!signs_out));
                std::fs::remove_dir_all(dir).unwrap();
            }
        }

        #[test]
        fn the_lobby_hears_of_a_game_that_could_not_tell_it() {
            for takeover in [true, false] {
                let mut player = launch(false);
                player.back_to_room = true;
                player.options["launch"]["options"] = json!({ "computer_takeover": takeover });
                let (launcher, requests) = signed_in(&mut player);
                // The launcher has read on since the lobby let them back in.
                block_on(launcher.session.lock()).as_mut().unwrap().cursor = 52;
                block_on(launcher.away(&player));
                let asked: Vec<_> = requests
                    .try_iter()
                    .map(|(_, body)| (body["after"].clone(), body["payload"].clone()))
                    .collect();
                // Without Computer Takeover this would give up their place.
                let away = json!({
                    "match_id": ID, "back_to_room": true, "result": "disconnected", "can_return": true
                });
                assert_eq!(
                    asked,
                    if takeover {
                        vec![(json!(52), away)]
                    } else {
                        vec![]
                    }
                );
            }
        }

        /// A lobby that hears nothing more on a connection once it has answered there, as when the
        /// player's network has changed since.
        fn lobby_after_a_network_change(asked: mpsc::Sender<String>) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                let mut dead = Vec::new();
                for mut socket in listener.incoming().map(Result::unwrap) {
                    let (request, _) = read_request(&socket);
                    let answer = match request.as_str() {
                        "chat" | "finish" => json!({ "events": [], "cursor": 40 }),
                        _ => grant(1),
                    }
                    .to_string();
                    asked.send(request).unwrap();
                    let head = format!("HTTP/1.1 200 -\r\nContent-Length: {}", answer.len());
                    write!(socket, "{head}\r\n\r\n{answer}").unwrap();
                    dead.push(socket);
                }
            });
            url
        }

        #[test]
        fn a_player_gets_back_only_once_the_lobby_knows_they_were_away() {
            let (asked, requests) = mpsc::channel();
            let mut player = launch(false);
            player.session.lobby_url = lobby_after_a_network_change(asked);
            player.options["launch"]["options"] = json!({ "computer_takeover": true });
            let launcher = LobbyManager::default();
            *block_on(launcher.session.lock()) = Some(player.session.clone());
            let app = mock_app();
            block_on(launcher.send_command(app.handle(), "chat", json!({}))).unwrap();

            // Something holds the report up.
            let session = block_on(launcher.session.clone().lock_owned());
            launcher.game_lost(player.clone(), false);
            let report = async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                drop(session);
            };
            let (back, ()) = block_on(async {
                let back = launcher.refresh_player_grant(app.handle(), &mut player, ID);
                join(tokio::time::timeout(Duration::from_secs(5), back), report).await
            });
            back.expect("no answer").unwrap();
            let resume = format!("get /v1/match/resume?match_id={ID} http/1.1");
            let asked: Vec<_> = requests.try_iter().collect();
            assert_eq!(asked, ["chat", "finish", &resume]);
        }

        /// The lobby may have let the player in, but no game of theirs starts.
        #[test]
        fn the_lobby_hears_that_a_way_back_got_no_answer() {
            for cut in ["", "HTTP/1.1 200 -\r\nContent-Length: 99\r\n\r\n{"] {
                let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                let mut player = launch(false);
                player.session.lobby_url = format!("http://{}", listener.local_addr().unwrap());
                player.options["launch"]["options"] = json!({ "computer_takeover": true });
                let (asked, requests) = mpsc::channel();
                std::thread::spawn(move || {
                    for mut socket in listener.incoming().map(Result::unwrap) {
                        asked.send(read_request(&socket).0).unwrap();
                        socket.write_all(cut.as_bytes()).unwrap();
                    }
                });
                let (launcher, app) = (LobbyManager::default(), mock_app());
                block_on(launcher.refresh_player_grant(app.handle(), &mut player, ID)).unwrap_err();
                let resume = format!("get /v1/match/resume?match_id={ID} http/1.1");
                let asked: Vec<_> = requests.try_iter().collect();
                assert_eq!(asked, [&resume, "finish"]);
            }
        }
    }
}
