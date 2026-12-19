use crate::vera_cli::{
    run_probe, run_probe_with_room, spawn_engine_managed_with_room, LaunchResponse, ProbeMapInfo,
    ProbeReport, ProbeRoom, ProbeRoomAgreement, RunningEngine,
};
use reqwest::header::AUTHORIZATION;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tauri::AppHandle;
use uuid::Uuid;

use super::spawn_ini::{
    build_player_relay_spawn_ini_with_resume_and_scenario, build_watch_spawn_ini_with_scenario,
    is_bare_logical_map_name, official_scenario_override,
};
use super::{
    emit_lobby_status_alert, extract_api_error, try_begin_watch_launch, LobbyEventsPayload,
    LobbyManager, MatchResumeResponse, RelayResumeConfig, RelayRoomKeys, RoomMapProbeResult,
    GAME_QUICK_MATCH_FLAG, PUBLIC_CHANNEL_NAME, QUICK_MATCH_CHANNEL_NAME, ROOM_EX_INFO,
};

pub fn parse_match_resume_response(
    value: &Value,
    expected_match_id: &str,
    current_cursor: u64,
) -> Result<(MatchResumeResponse, Value), String> {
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
    let resume: MatchResumeResponse = serde_json::from_value(value.clone())
        .map_err(|e| format!("Invalid /v1/match/resume payload: {e}"))?;
    let event = json!({
        "sequence": cursor,
        "kind": "relay_renewed",
        "payload": {
            "match_id": match_id,
            "relay": relay,
        }
    });
    Ok((resume, event))
}

pub fn format_quick_match_request(country_idx: i32, color_idx: i32) -> String {
    format!(
        "Match COU={country_idx}, COL={color_idx}, MBR=1, RAT=0, RES=0, ADR=0, NAT=0, PRT=0"
    )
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
pub(super) fn launch_room_json(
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
pub(super) const GAME_WITHOUT_ROOMS: &str =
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
) -> Result<(ProbeReport, (String, String, String)), String> {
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
        .room
        .as_ref()
        .and_then(probed_room_agreement)
        .ok_or(GAME_WITHOUT_ROOMS)?;
    Ok((probe, agreement))
}

/// A failed room probe's message: [GAME_WITHOUT_ROOMS] for a build that refuses the room's
/// arguments (`unexpected probe argument "--room"`), else the game's own.
pub(super) fn room_probe_error(error: &str) -> String {
    if error.contains("unexpected probe argument") {
        GAME_WITHOUT_ROOMS.to_string()
    } else {
        error.to_string()
    }
}

/// What the game reads for a map without a `[Digest]` `1=` entry.
pub(super) const MAP_WITHOUT_DIGEST: &str = "No digest here mate. Nope.";

/// Normalizes a room password by replacing ASCII spaces with `_`, matching the
/// engine's room password normalization across `create`, `join`, and `watch`.
pub(super) fn normalize_room_password(password: &str) -> String {
    password.replace(' ', "_")
}

pub(super) fn create_room_payload(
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
    let normalized_key = normalize_room_password(password);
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
        "key": normalized_key,
    });
    // Spec: a ticked Ranked box sends nothing; unticking sends `ranked: false`.
    if !ranked {
        payload["ranked"] = json!(false);
    }
    payload
}

pub(super) fn join_room_payload(channel: &str, key: &str) -> Value {
    json!({
        "channel": channel,
        "key": normalize_room_password(key),
    })
}

pub(super) fn watch_match_payload(match_id: &str, password: Option<&str>) -> Value {
    match password
        .map(normalize_room_password)
        .filter(|p| !p.is_empty())
    {
        Some(key) => json!({ "match_id": match_id, "key": key }),
        None => json!({ "match_id": match_id }),
    }
}

/// Prefers `map.digest` reported directly by `vera20k --probe` (which covers both retail MIX/MMX/YRO
/// maps and loose files with exact INI-parser parity), falling back to the loose-file
/// [`map_digest_entry`] scan for older engine binaries that do not emit `map.digest`.
pub(super) fn resolve_probed_map_digest(
    map_obj: Option<&ProbeMapInfo>,
    file_digest: String,
) -> String {
    map_obj
        .and_then(|m| m.digest.as_deref())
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
pub(super) fn map_digest_entry(bytes: &[u8]) -> String {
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
pub(super) fn probed_max_start_waypoints(probe: &ProbeReport) -> u32 {
    probe
        .max_start_waypoints
        .or_else(|| probe.map.as_ref().and_then(|m| m.max_start_waypoints))
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(8)
}

/// `room` in the probe's report: the rules digest, official ruleset version and official ruleset
/// digest the game will tell the room, which `ready`, `map_status` and `start` send.
pub(super) fn probed_room_agreement(room: &ProbeRoomAgreement) -> Option<(String, String, String)> {
    let field = |val: &str| (!val.is_empty()).then(|| val.to_string());
    Some((
        field(&room.rules_digest)?,
        field(&room.official_rules_version)?,
        field(&room.official_rules_digest)?,
    ))
}

impl LobbyManager {
    #[allow(clippy::too_many_arguments)]
    pub async fn watch_match(
        &self,
        app: &AppHandle,
        running: &RunningEngine,
        vera_bin: &str,
        ra2_dir: &str,
        mod_folder: Option<&str>,
        match_id: &str,
        password: Option<&str>,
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

        let watch_payload = watch_match_payload(match_id, password);
        let reply = self
            .send_command(app, "watch", watch_payload)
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
                            if should_stop_watch_renewal(&e) {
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
        self.send_command(app, "join", join_room_payload(channel, key))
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
                                if ch.get("other_version").and_then(Value::as_bool) == Some(true) {
                                    continue;
                                }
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

        let version = probe.version.clone();
        let mut rules_digest = probe.rules_digest.clone();
        if let Some(target_mode) = game_mode_id {
            if let Some(modes) = probe.game_modes.as_deref() {
                if let Some(found) = modes.iter().find(|m| m.id == target_mode) {
                    if !found.rules_digest.is_empty() {
                        rules_digest = found.rules_digest.clone();
                    }
                }
            }
        }
        let map_obj = probe.map.as_ref();
        if byte_length == 0 {
            byte_length = map_obj.and_then(|m| m.byte_length).unwrap_or(0);
        }
        let source_sha256 = map_obj
            .and_then(|m| m.source_sha256.as_deref())
            .filter(|s| s.len() == 64)
            .unwrap_or(&file_sha256)
            .to_ascii_lowercase();
        if source_sha256.len() != 64 {
            return Err(format!("Map not found in retail archives: {map_path}"));
        }
        let effective_digest = map_obj
            .and_then(|m| m.effective_digest.as_deref())
            .filter(|s| s.len() == 64)
            .unwrap_or(&source_sha256)
            .to_ascii_lowercase();
        let map_digest = resolve_probed_map_digest(map_obj, map_digest);
        let max_start_waypoints = probed_max_start_waypoints(&probe);
        let display_name = map_obj
            .and_then(|m| m.name.as_deref())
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
}

pub(super) fn should_stop_watch_renewal(err: &str) -> bool {
    let low = err.to_ascii_lowercase();
    low.contains("unknown_match")
        || low.contains("unauthorized")
        || low.contains("watch_kicked")
        || low.contains("watch_banned")
        || low.contains("http 401")
        || low.contains("http 403")
}
