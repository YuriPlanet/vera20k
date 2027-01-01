use crate::config::app_config_dir;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, USER_AGENT};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Runtime};
use uuid::Uuid;

use super::{
    emit_lobby_status_alert, encode_vera_changes_header, extract_api_error, normalize_lobby_url,
    status_from_session, ActiveSession, LobbyManager, RememberedAccount, RememberedInfo,
    SessionStatusEvent, SignInRequest, PUBLIC_CHANNEL_NAME,
};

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

fn random_guest_name() -> String {
    let n = (Uuid::new_v4().as_u128() % 90000) as u32 + 10000;
    format!("Guest{n}")
}

/// Extracts `<MAJOR.MINOR.PATCH>` from a package version or full `"0.4.6:<build>"` string.
pub(super) fn normalize_semver_header(raw: &str) -> Option<String> {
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

pub(super) fn build_signin_headers(req: &SignInRequest) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("vera-platform"),
        HeaderValue::from_static(std::env::consts::OS),
    );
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
        HeaderName::from_static("vera-all-games"),
        HeaderValue::from_static("1"),
    );
    headers.insert(
        HeaderName::from_static("vera-password-watch"),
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

pub(super) fn build_account_identifier_body(identifier: &str) -> Result<Value, String> {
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

pub(super) fn build_reset_password_body(identifier: &str, code: &str, password: &str) -> Result<Value, String> {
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

pub(super) fn build_delete_account_body(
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

impl LobbyManager {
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
            self.explicit_sign_out(app).await?;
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
            self.explicit_sign_out(app).await?;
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
            self.explicit_sign_out(app).await?;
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
            requests: Default::default(),
        };

        {
            let mut guard = self.session.lock().await;
            // A successful fresh sign-in replaces any prior recovery, even
            // if the old process is still playing after a launcher restart.
            vera20k_util::util::match_rejoin::sign_out(&super::rejoin::directory())
                .map_err(|_| "Could not clear the previous match recovery.")?;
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

        self.start_session_stream(app, &base).await;
        Ok(self.status(Some(&base)).await)
    }

    pub(super) async fn start_session_stream(&self, app: &AppHandle, base: &str) {
        let Some(active) = self.session.lock().await.clone() else {
            return;
        };
        {
            let mut probes = self.probes();
            if active.features.iter().any(|f| f == "relay_probes") {
                probes.enable(active.token.clone(), Instant::now());
            } else {
                probes.reset();
            }
        }

        // Launch background WebSocket + polling worker bound to this session.
        let stop_rx = self.spawn_stream_worker(app.clone(), base.to_owned()).await;

        // Time the gameplay relays in the background now, or once a running
        // game ends.
        self.maybe_probe(app, base, &stop_rx);
    }

    /// Closing the launcher and choosing Sign Out have different effects
    /// on a live game's ability to recover after a restart.
    pub async fn explicit_sign_out(&self, app: &AppHandle) -> Result<(), String> {
        self.end_session(app, true).await
    }

    pub async fn sign_out(&self, app: &AppHandle<impl Runtime>) {
        let _ = self.end_session(app, false).await;
    }

    /// The launcher closes, with a game still on or not (`playing`). A player who can go back to
    /// a match needs this session for it, so the lobby keeps it and drops it once it has been
    /// silent for long enough. A game that is only just closing may be leaving its match for now.
    pub async fn close(&self, app: &AppHandle<impl Runtime>, dir: &Path, playing: bool) {
        let keep = self.session.lock().await.as_ref().is_some_and(|session| {
            (playing && session.active_match_id.is_some()) || super::rejoin::offered(dir, session)
        });
        if !keep {
            self.sign_out(app).await;
        }
    }

    async fn end_session(
        &self,
        app: &AppHandle<impl Runtime>,
        explicit: bool,
    ) -> Result<(), String> {
        let prev = {
            let mut guard = self.session.lock().await;
            if explicit {
                vera20k_util::util::match_rejoin::sign_out(&super::rejoin::directory())
                    .map_err(|_| "Could not clear match recovery. Sign out again.")?;
            }
            guard.take()
        };
        if let Some(tx) = self.stop_tx.lock().await.take() {
            let _ = tx.send(true);
        }
        self.probes().reset();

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
        Ok(())
    }
}
