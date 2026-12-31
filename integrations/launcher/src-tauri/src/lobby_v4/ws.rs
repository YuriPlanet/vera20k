use crate::relay_probes::{PassOutcome, ProbeSchedule};
use crate::vera_cli::RunningEngine;
use futures_util::{SinkExt, StreamExt};
use reqwest::header::{HeaderValue, AUTHORIZATION};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use super::{
    emit_lobby_status_alert, extract_api_error, normalize_lobby_url, status_from_session,
    ActiveSession, LobbyEventsPayload, LobbyManager, Request, GAME_QUICK_MATCH_FLAG,
};

/// The game's own lobby connection uses the same times.
const ACK_INTERVAL: Duration = Duration::from_secs(15);
const ACK_REPLY: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const ROOM_LIST_INTERVAL: Duration = Duration::from_secs(5);

/// The lobby answers every ACK. One left unanswered means the connection has
/// died, even while the socket still looks open.
#[derive(Default)]
pub(super) struct AckWatch {
    pub(super) due: Option<Instant>,
}

impl AckWatch {
    /// Later ACKs do not extend the wait for the first unanswered one.
    pub(super) fn sent(&mut self, now: Instant) {
        self.due.get_or_insert(now + ACK_REPLY);
    }

    pub(super) fn heard(&mut self) {
        self.due = None;
    }

    async fn overdue(&self) {
        match self.due {
            Some(due) => tokio::time::sleep_until(due.into()).await,
            None => std::future::pending().await,
        }
    }
}

/// Ends its task when the one that holds it ends.
struct AbortOnDrop(tauri::async_runtime::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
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

pub(super) fn find_watch_started_payload(events: &[Value], match_id: &str) -> Option<Value> {
    events
        .iter()
        .filter(|e| e.get("kind").and_then(|k| k.as_str()) == Some("watch_started"))
        .filter_map(|e| e.get("payload"))
        .rfind(|p| p.get("match_id").and_then(|v| v.as_str()) == Some(match_id))
        .cloned()
}

pub(super) fn record_watch_started_events(store: &mut HashMap<String, Value>, events: &[Value]) {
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
pub(super) fn update_session_from_events(sess: &mut ActiveSession, events: &[Value]) {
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
                // The answer to the request that led here may be lost.
                if let Some(name) = channel.and_then(|c| c.get("name")).and_then(Value::as_str) {
                    let led_here = |request: &Request| request.room.eq_ignore_ascii_case(name);
                    sess.requests.moved(led_here);
                }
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
            "start_rejected" => sess.active_match_id = None,
            "channel_left" | "kicked" => {
                sess.active_match_id = None;
                sess.room_tournament = 0;
                sess.room_quick_coop = false;
            }
            _ => {}
        }
    }
}

impl LobbyManager {
    pub(super) async fn await_watch_started(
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
        // The grant can also come behind the reply, or on the WebSocket stream, which records it.
        // Drain /v1/events and check recorded grants.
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

    /// The session's relay probe schedule (relay_probes.rs).
    pub(super) fn probes(&self) -> std::sync::MutexGuard<'_, ProbeSchedule> {
        self.probes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Another relay probe pass up to a minute from now, as after a reconnect
    /// or the lobby clearing the session's reports.
    pub(super) fn probe_again(&self) {
        self.probes()
            .request_reprobe(Instant::now(), crate::relay_probes::spread());
    }

    /// Starts a relay probe pass when one is due, never while a game starts
    /// or runs.
    pub(super) fn maybe_probe(
        &self,
        app: &AppHandle<impl Runtime>,
        base: &str,
        stop_rx: &watch::Receiver<bool>,
    ) {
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
        app: AppHandle<impl Runtime>,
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
            let _watcher_guard = AbortOnDrop(watcher_handle);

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

    /// Refreshes the room list, and starts relay probe passes as they come
    /// due (`maybe_probe`). The lobby can take many seconds to answer, and
    /// its news must not wait for that.
    fn spawn_room_list_refresh(
        &self,
        app: AppHandle<impl Runtime>,
        base: String,
        stop_rx: watch::Receiver<bool>,
    ) -> AbortOnDrop {
        let mgr = self.clone();
        AbortOnDrop(tauri::async_runtime::spawn(async move {
            let mut tick = tokio::time::interval(ROOM_LIST_INTERVAL);
            tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                if let Ok(snap) = mgr.fetch_snapshot_internal().await {
                    let _ = app.emit("lobby-snapshot", &snap);
                    mgr.maybe_probe(&app, &base, &stop_rx);
                }
            }
        }))
    }

    pub(super) async fn spawn_stream_worker(
        &self,
        app: AppHandle<impl Runtime>,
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
            let _room_list = mgr.spawn_room_list_refresh(app.clone(), session_base, rx.clone());
            let mut backoff_secs = 5u64;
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
                    Ok(r) => tokio::select! {
                        _ = rx.changed() => continue,
                        connected = tokio::time::timeout(
                            CONNECT_TIMEOUT,
                            tokio_tungstenite::connect_async(r),
                        ) => connected.ok().and_then(Result::ok),
                    },
                    Err(_) => None,
                };

                match ws_connect {
                    Some((ws_stream, _)) => {
                        backoff_secs = 5;
                        mgr.set_stream_mode(&app, "ws").await;
                        if ws_disconnected {
                            mgr.probe_again();
                        }
                        let (mut ws_tx, mut ws_rx) = ws_stream.split();
                        let mut ack_tick = tokio::time::interval(ACK_INTERVAL);
                        ack_tick.tick().await; // skip immediate tick
                        let mut ack = AckWatch::default();

                        loop {
                            // In this order, frames that arrived while this loop was held
                            // up count before the silence is judged.
                            tokio::select! {
                                biased;
                                _ = rx.changed() => {
                                    if *rx.borrow() {
                                        let _ = ws_tx.close().await;
                                        return;
                                    }
                                }
                                maybe_msg = ws_rx.next() => {
                                    ack.heard();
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
                                _ = ack.overdue() => break,
                                _ = ack_tick.tick() => {
                                    let cur = mgr.session.lock().await.as_ref().map(|s| s.cursor).unwrap_or(0);
                                    let ack_msg = json!({ "ack": cur }).to_string();
                                    if ws_tx.send(Message::Text(ack_msg.into())).await.is_err() {
                                        break;
                                    }
                                    ack.sent(Instant::now());
                                }
                            }
                        }
                        ws_disconnected = true;
                    }
                    None => {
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
                            }
                        }
                        backoff_secs = (backoff_secs * 2).min(60);
                    }
                }
            }
        });
        initial_stop_rx
    }

    async fn set_stream_mode(&self, app: &AppHandle<impl Runtime>, mode: &str) {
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

    async fn deliver_polled_frame(
        &self,
        app: &AppHandle<impl Runtime>,
        parsed: Value,
    ) -> LobbyEventsPayload {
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
        let news = LobbyEventsPayload {
            events,
            cursor: new_cursor,
        };
        if !news.events.is_empty() {
            let _ = app.emit("lobby-events", &news);
        }
        news
    }

    pub(super) async fn poll_events_once(
        &self,
        app: &AppHandle<impl Runtime>,
    ) -> Result<LobbyEventsPayload, String> {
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
            let body = r.text().await;
            if !self.signed_in_with(&token).await {
                return Err("signed_out".to_string());
            }
            if st == reqwest::StatusCode::UNAUTHORIZED {
                *self.session.lock().await = None;
                let status_ev = status_from_session(&None, &base, Some("Session expired".to_string()));
                let _ = app.emit("lobby-status", &status_ev);
                return Err("unauthorized".to_string());
            }
            // The lobby no longer has the news after this cursor.
            if st == reqwest::StatusCode::CONFLICT {
                if let Some(mid) = active_match_id {
                    match self.try_resume_match(app, &mid).await {
                        Err(e) if !e.temporary => {}
                        // Resumed, or the lobby is busy and the next poll asks again. It
                        // takes no logout during a match.
                        _ => return Ok(LobbyEventsPayload::default()),
                    }
                }
                // Outside an active match, or match resume failed: sign out, so that
                // the room does not keep this player, instead of looping on the refusal.
                self.sign_out(app).await;
                let status_ev = status_from_session(
                    &None,
                    &base,
                    Some("Session cursor expired — please reconnect".to_string()),
                );
                let _ = app.emit("lobby-status", &status_ev);
                return Err("cursor_expired".to_string());
            }
            if st == reqwest::StatusCode::UPGRADE_REQUIRED {
                let txt = body.unwrap_or_default();
                let err = extract_api_error(st, &txt);
                emit_lobby_status_alert(app, st, &txt, &err);
                return Ok(LobbyEventsPayload::default());
            }
            if st.is_success() {
                if let Some(parsed) = body.ok().and_then(|txt| serde_json::from_str(&txt).ok()) {
                    return Ok(self.deliver_polled_frame(app, parsed).await);
                }
            }
        }
        Ok(LobbyEventsPayload::default())
    }
}
