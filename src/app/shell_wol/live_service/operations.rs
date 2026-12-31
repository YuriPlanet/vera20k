//! `LiveService`'s own operations: opening the lobby worker, sending and
//! retrying commands, and the finish, leave, logout, relay-renewal and report
//! bookkeeping the service keeps for its visit.

#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
use super::DEFAULT_LOBBY_URL;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use super::lobby_base_url;
use super::{
    CHAT_LIMIT_BYTES, ENDED_AGO_LIMIT, LiveService, MatchReport, PendingStart, RELAY_GRANT_LIFETIME,
    RELAY_RENEWAL_MARGIN, RELAY_RENEWAL_RETRY_MS, RELAY_TIMEOUT, RetryingCommand, RoomAgreement,
    StartPreparation, Translations, WATCH_ADMISSION_TIMEOUT, WatchStart, Watching, decode, http,
    maps, relay_failure_line, relay_uuid, update_required_text, wire,
};
use crate::app::match_runtime::session::MatchSession;
use crate::app::services_protocol::TranslatedLine;
use crate::ui::chat_translation::{ChatLanguage, ChatReply};
use crate::util::match_exit;
use crate::util::time::{Duration, Instant};
use anyhow::{Context, Result, anyhow, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};

/// Maximum UTF-16 unit length for a live watcher chat message, matching the
/// local in-game chat line limit (`MessageList::MESSAGE_LINE_FIT_CHARS`).
pub const WATCH_CHAT_MAX_CHARS: usize = crate::ui::messages::MESSAGE_LINE_FIT_CHARS;
/// Maximum UTF-16 unit length for a sanitized watcher sender handle, matching
/// the lobby protocol's 24-byte name rule.
pub const WATCH_CHAT_MAX_NAME_CHARS: usize = 24;
/// Maximum outgoing watcher chat messages allowed within [`WATCH_CHAT_BURST_WINDOW`].
pub const WATCH_CHAT_BURST_MAX: usize = 3;
/// Sliding window over which [`WATCH_CHAT_BURST_MAX`] watcher chat messages are permitted.
pub const WATCH_CHAT_BURST_WINDOW: Duration = Duration::from_secs(4);

/// Outcome of a local [`LiveService::send_watch_chat`] attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchChatSend {
    Sent,
    NotWatching,
    Empty,
    RateLimited,
}

fn is_bidi_or_separator_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Strip control characters and bidirectional override/separator characters,
/// trim surrounding whitespace, and cap length to `max_utf16_units` UTF-16
/// units (and within [`CHAT_LIMIT_BYTES`] UTF-8 bytes).
pub fn sanitize_watch_chat_text(text: &str, max_utf16_units: usize) -> String {
    let cleaned: String = text
        .chars()
        .filter(|ch| !ch.is_control() && !is_bidi_or_separator_char(*ch))
        .collect();
    let trimmed = cleaned.trim();
    let mut out = String::new();
    let mut utf16_units = 0usize;
    for ch in trimmed.chars() {
        let next_units = utf16_units + ch.len_utf16();
        let next_bytes = out.len() + ch.len_utf8();
        if next_units > max_utf16_units || next_bytes > CHAT_LIMIT_BYTES {
            break;
        }
        out.push(ch);
        utf16_units = next_units;
    }
    let end = out.trim_end().len();
    out.truncate(end);
    out
}

impl LiveService {
    pub fn new(build_version: String) -> Result<Self> {
        Self::open(None, build_version)
    }

    #[cfg(all(
        feature = "wasm",
        not(feature = "wasm-net"),
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    pub fn open(_service_url: Option<&str>, _build_version: String) -> Result<Self> {
        anyhow::bail!("Online play is unavailable in the single-player browser build")
    }

    /// `service_url` replaces the configured lobby with an external launch's
    /// already validated match API origin (HTTPS, or loopback HTTP).
    #[cfg(any(
        not(all(target_arch = "wasm32", target_os = "unknown")),
        feature = "wasm-net"
    ))]
    pub fn open(service_url: Option<&str>, build_version: String) -> Result<Self> {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let lobby = match service_url {
            Some(url) => url.to_owned(),
            None => lobby_base_url()?,
        }
        .trim_end_matches('/')
        .to_owned();
        #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
        let lobby = service_url
            .unwrap_or(DEFAULT_LOBBY_URL)
            .trim_end_matches('/')
            .to_owned();
        let (requests, input) = mpsc::channel();
        let (output, responses) = mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_stopping = Arc::clone(&stopping);
        let worker_build = build_version.clone();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let base = lobby.clone();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        std::thread::Builder::new()
            .name("vera-lobby".into())
            .spawn(move || http::run(base, worker_build, input, output, worker_stopping))
            .context("could not start online lobby worker")?;
        #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
        let browser_requests =
            http::start_browser(worker_build, input, output, worker_stopping, service_url)?;
        Ok(Self::with_worker(
            lobby,
            build_version,
            stopping,
            requests,
            responses,
            #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
            browser_requests,
        ))
    }

    /// The service over its lobby worker's channels, before any request.
    #[cfg(any(
        not(all(target_arch = "wasm32", target_os = "unknown")),
        feature = "wasm-net"
    ))]
    pub(super) fn with_worker(
        lobby: String,
        build_version: String,
        stopping: Arc<AtomicBool>,
        requests: Sender<http::Request>,
        responses: Receiver<http::Response>,
        #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
        browser_requests: http::RequestOwner,
    ) -> Self {
        Self {
            #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
            _browser_requests: browser_requests,
            stopping,
            requests,
            responses,
            build_version,
            next_request: 1,
            auth_attempt: 0,
            revision: 0,
            room: RoomAgreement::default(),
            start_preparation: None,
            given_up_start: None,
            player_id: String::new(),
            session_id: String::new(),
            member_ids: BTreeMap::new(),
            pending: None,
            match_id: None,
            switching_room: None,
            finishing: None,
            replay_wanted: None,
            sharing: None,
            leaving: None,
            logging_out: None,
            next_renewal_attempt: None,
            relay_renewal_due: None,
            relay_lapses_at: None,
            maps: Default::default(),
            translations: Translations::default(),
            spawned: false,
            back_to_room: false,
            finish_result: None,
            finish_winners: None,
            finish_decided: None,
            finish_opponents_left: false,
            finish_can_return: false,
            network_quality: None,
            vera_lobby: true,
            untold_exits: Default::default(),
            telling_exit: None,
            relay_timeout: super::RELAY_ADMISSION_TIMEOUT,
            outdated_notice: None,
            left_for_match: false,
            ladder_lookup: None,
            lobby,
            signing_in_remembered: false,
            signing_in_launcher: false,
            watching: None,
            spawned_watch: None,
            was_spawned_watch: false,
            watch_kicked_notice: None,
            watch_chat_times: VecDeque::new(),
        }
    }

    /// Detached test service backed by in-memory channels without spawning a
    /// background HTTP thread.
    #[cfg(all(
        any(test, feature = "test-support"),
        not(all(target_arch = "wasm32", target_os = "unknown"))
    ))]
    pub fn test_detached() -> (Self, Receiver<http::Request>, Sender<http::Response>) {
        let (requests, input) = mpsc::channel();
        let (output, responses) = mpsc::channel();
        let service = Self::with_worker(
            "https://lobby.test".into(),
            "test-build".into(),
            Arc::new(AtomicBool::new(false)),
            requests,
            responses,
        );
        (service, input, output)
    }

    pub fn build_version(&self) -> &str {
        &self.build_version
    }

    pub fn lobby(&self) -> &str {
        &self.lobby
    }

    pub fn match_id(&self) -> Option<&str> {
        self.match_id.as_deref()
    }

    pub fn next_request_id(&self) -> u64 {
        self.next_request
    }

    pub fn auth_attempt(&self) -> u64 {
        self.auth_attempt
    }

    pub fn bump_auth_attempt(&mut self) -> u64 {
        self.auth_attempt = self.auth_attempt.wrapping_add(1);
        self.auth_attempt
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn set_revision(&mut self, revision: u64) {
        self.revision = revision;
    }

    pub fn player_id(&self) -> &str {
        &self.player_id
    }

    pub fn set_player_id(&mut self, player_id: String) {
        self.player_id = player_id;
    }

    pub fn set_session_id(&mut self, session_id: String) {
        self.session_id = session_id;
    }

    pub fn member_id(&self, lowercase_name: &str) -> Option<&String> {
        self.member_ids.get(lowercase_name)
    }

    pub fn set_member_ids(&mut self, ids: BTreeMap<String, String>) {
        self.member_ids = ids;
    }

    pub fn insert_member_id(&mut self, lowercase_name: String, player_id: String) {
        self.member_ids.insert(lowercase_name, player_id);
    }

    pub fn remove_member_id(&mut self, lowercase_name: &str) {
        self.member_ids.remove(lowercase_name);
    }

    pub fn try_recv_response(&self) -> Option<http::Response> {
        self.responses.try_recv().ok()
    }

    pub fn send_request(&self, request: http::Request) -> Result<()> {
        self.requests
            .send(request)
            .map_err(|_| anyhow!("the match service worker stopped"))
    }

    pub fn room(&self) -> &RoomAgreement {
        &self.room
    }

    pub fn room_mut(&mut self) -> &mut RoomAgreement {
        &mut self.room
    }

    pub fn reset_room(&mut self) {
        self.room = RoomAgreement::default();
    }

    pub fn start_preparation(&self) -> Option<&StartPreparation> {
        self.start_preparation.as_ref()
    }

    pub fn start_preparation_mut(&mut self) -> Option<&mut StartPreparation> {
        self.start_preparation.as_mut()
    }

    pub fn take_start_preparation(&mut self) -> Option<StartPreparation> {
        self.start_preparation.take()
    }

    pub fn set_start_preparation(&mut self, preparation: Option<StartPreparation>) {
        self.start_preparation = preparation;
    }

    /// The start this game gave up ([`Self::give_up_start`]), until the lobby
    /// says it ended.
    pub fn given_up_start(&self) -> Option<&str> {
        self.given_up_start.as_deref()
    }

    /// Whether the lobby may still be preparing the start this game gave up:
    /// neither its answer to the `finish` nor its echo is here yet.
    pub fn giving_up_start(&self) -> bool {
        self.given_up_start.is_some() && self.finishing.is_some()
    }

    /// Give up a start: the existing authenticated `finish` cancels it for
    /// everyone while the lobby still prepares it. Once its match has begun,
    /// only this game is out of it.
    pub fn give_up_start(&mut self, match_id: String, now: Instant) {
        if !self.spawned {
            self.given_up_start = Some(match_id.clone());
        }
        self.hold_match(Some(match_id));
        self.begin_finish(now);
    }

    /// The lobby ended a start. True when it is the one this game gave up:
    /// the `finish` for it is then done, though its reply is still being read
    /// or was lost, and the room's map check and next start need not wait.
    pub fn given_up_start_ended(&mut self) -> bool {
        let Some(match_id) = self.given_up_start.take() else {
            return false;
        };
        if self.match_id.as_ref() == Some(&match_id) {
            self.room_came_back();
        }
        true
    }

    pub fn pending(&self) -> Option<&PendingStart> {
        self.pending.as_ref()
    }

    pub fn take_pending(&mut self) -> Option<PendingStart> {
        self.pending.take()
    }

    pub fn begin_pending_start(
        &mut self,
        match_id: String,
        host_name: String,
        transport: crate::net::udp::LanUdpTransport,
        resume_pings: Option<Vec<i32>>,
        now: Instant,
    ) {
        let deadline = now + self.relay_timeout;
        self.pending = Some(PendingStart {
            match_id,
            host_name,
            transport: Some(transport),
            deadline,
            relay_acknowledged: false,
            relay_reported: false,
            probes_started: false,
            latencies_reported: false,
            began: false,
            resume_pings,
            report: None,
        });
    }

    /// Validate `start_confirmed` against the pending admission and return
    /// whether latency probes still need to be started.
    pub fn start_confirmed_needs_probes(&self, match_id: &str) -> anyhow::Result<bool> {
        let pending = self
            .pending
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("no pending match"))?;
        anyhow::ensure!(
            pending.match_id == match_id && pending.relay_acknowledged,
            "unadmitted start"
        );
        Ok(!pending.probes_started)
    }

    /// Record that online latency probes have started for the pending match
    /// and advance its admission deadline.
    pub fn mark_pending_probes_started(&mut self, now: Instant) {
        if let Some(pending) = self.pending.as_mut() {
            pending.probes_started = true;
            // Once all players connect, the lobby allows three ten-second
            // probe attempts, independent of the initial admission window.
            pending.deadline = now + RELAY_TIMEOUT;
        }
    }

    /// Validate `timing_confirmed` against the pending admission, whose match
    /// the lobby has then begun.
    pub fn validate_timing_confirmed(&mut self, match_id: &str) -> anyhow::Result<()> {
        let pending = self
            .pending
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("no pending match"))?;
        anyhow::ensure!(
            pending.match_id == match_id && pending.latencies_reported,
            "timing was not measured for this start"
        );
        pending.began = true;
        Ok(())
    }

    /// Whether the lobby has begun the pending start's match.
    pub fn pending_began(&self) -> bool {
        self.pending.as_ref().is_some_and(|pending| pending.began)
    }

    /// Service the pending relay handshake transport and take it once ready.
    /// While this game is still `departing` from its previous match, that
    /// one's transport has the place this one is to take.
    pub fn take_ready_pending_relay(
        &mut self,
        now_bucket: u32,
        departing: bool,
    ) -> Option<(crate::net::udp::LanUdpTransport, String)> {
        let pending = self.pending.as_mut()?;
        let transport = pending.transport.as_mut()?;
        // Only the deadline fails admission. A receive error such as Windows'
        // 10054 (ICMP port unreachable while the relay restarts) or a passing
        // ENOBUFS/ENETUNREACH clears while the handshake keeps retrying.
        transport.service(now_bucket);
        if departing || !transport.relay_ready() {
            return None;
        }
        let transport = pending.transport.take().expect("ready pending relay");
        Some((transport, pending.host_name.clone()))
    }

    /// Commit that the ready pending relay transport has been installed in LAN
    /// service, returning whether this client resumes immediately or reports
    /// `relay_ready`.
    pub fn acknowledge_pending_relay(&mut self) -> Option<super::PendingRelayAck> {
        let pending = self.pending.as_mut()?;
        pending.relay_acknowledged = true;
        let match_id = pending.match_id.clone();
        if let Some(pings) = pending.resume_pings.take() {
            Some(super::PendingRelayAck::Resume { match_id, pings })
        } else {
            Some(super::PendingRelayAck::Ready { match_id })
        }
    }

    pub fn pending_awaiting_latencies(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.probes_started && !pending.latencies_reported)
    }

    pub fn mark_pending_latencies_reported(&mut self) -> Option<String> {
        let pending = self.pending.as_mut()?;
        pending.latencies_reported = true;
        Some(pending.match_id.clone())
    }

    /// A fresh custom-room start (without `resume_pings`) that fails
    /// admission locally cancels the lobby's pending match via `finish`
    /// (`abortPending`) without leaving the room: a launcher's `back_to_room`
    /// match, or one from this game's own room (`keeps_room`). Resumed matches
    /// are already playing on the lobby and must not be forfeited by a failed
    /// reconnect.
    pub fn pending_abort_match_id(&self, keeps_room: bool) -> Option<String> {
        let keeps_room = if self.spawned {
            self.back_to_room
        } else {
            keeps_room
        };
        self.pending
            .as_ref()
            .filter(|pending| keeps_room && pending.resume_pings.is_none())
            .map(|pending| pending.match_id.clone())
    }

    pub fn switching_room_mut(&mut self) -> Option<&mut RetryingCommand> {
        self.switching_room.as_mut()
    }

    pub fn set_switching_room(&mut self, command: Option<RetryingCommand>) {
        self.switching_room = command;
    }

    pub fn finishing(&self) -> Option<&RetryingCommand> {
        self.finishing.as_ref()
    }

    pub fn cleanup_settled(&self) -> bool {
        self.finishing.is_none() && self.leaving.is_none()
    }

    pub fn maps(&self) -> &maps::Transfers {
        &self.maps
    }

    pub fn maps_mut(&mut self) -> &mut maps::Transfers {
        &mut self.maps
    }

    pub fn take_maps(&mut self) -> maps::Transfers {
        std::mem::take(&mut self.maps)
    }

    pub fn put_maps(&mut self, transfers: maps::Transfers) {
        self.maps = transfers;
    }

    pub fn request_translation(
        &mut self,
        text: &[u16],
        target: ChatLanguage,
        line: TranslatedLine,
        now: Instant,
    ) {
        self.translations
            .request(&self.requests, text, target, line, now);
    }

    pub fn translation_reply(
        &mut self,
        id: u64,
        outcome: Result<ChatReply, http::TranslateFailure>,
        now: Instant,
    ) -> Option<(TranslatedLine, ChatLanguage, ChatReply)> {
        self.translations.reply(id, outcome, now)
    }

    pub fn spawned(&self) -> bool {
        self.spawned
    }

    pub fn set_back_to_room(&mut self, back_to_room: bool) {
        if !self.spawned {
            self.back_to_room = back_to_room;
        }
    }

    pub fn relay_timeout(&self) -> Duration {
        self.relay_timeout
    }

    pub fn set_left_for_match(&mut self, value: bool) {
        self.left_for_match = value;
    }

    pub fn signing_in_remembered(&self) -> bool {
        self.signing_in_remembered
    }

    pub fn set_signing_in_remembered(&mut self, value: bool) {
        self.signing_in_remembered = value;
    }

    pub fn signing_in_launcher(&self) -> bool {
        self.signing_in_launcher
    }

    pub fn set_signing_in_launcher(&mut self, value: bool) {
        self.signing_in_launcher = value;
    }

    pub fn take_signing_in_launcher(&mut self) -> bool {
        std::mem::take(&mut self.signing_in_launcher)
    }

    pub fn watching(&self) -> Option<&Watching> {
        self.watching.as_ref()
    }

    pub fn watching_mut(&mut self) -> Option<&mut Watching> {
        self.watching.as_mut()
    }

    pub fn spawned_watch(&self) -> Option<&str> {
        self.spawned_watch.as_deref()
    }

    pub fn was_spawned_watch(&self) -> bool {
        self.was_spawned_watch
    }

    pub fn set_relay_renewal_due(&mut self, due: Option<u32>) {
        self.relay_renewal_due = due;
    }

    /// Configure an external launch's worker state before adopting its bearer.
    /// `room` tells a match in a room of VERA's lobby (`[Relay] Room`).
    pub fn configure_spawned(
        &mut self,
        back_to_room: bool,
        admission_timeout: Duration,
        player_id: String,
        watch: bool,
        room: bool,
        match_id: &str,
    ) {
        self.spawned = true;
        self.vera_lobby = room;
        self.back_to_room = back_to_room;
        self.relay_timeout = admission_timeout;
        self.player_id = player_id;
        if watch {
            // docs/en/spawn.md "Watching": the match is under way, so the relay's
            // admission is the start, as a lobby watcher's (`poll_watch`). The
            // timing vector only sets retry timing, which a watcher's sends
            // never use; no ping is measured or reported.
            self.spawned_watch = Some(match_id.to_owned());
            self.was_spawned_watch = true;
            // The lobby grants a watch once the match plays, which can be
            // before its players loaded and the relay journals it: until then
            // the relay leaves a watcher's CONFIRM unanswered and the handshake
            // tries again, for as long as players may load.
            self.relay_timeout = self.relay_timeout.max(WATCH_ADMISSION_TIMEOUT);
        }
    }

    /// The first lobby-upgrade refusal of this sign-in, as one notice; the
    /// sign-in's later refused requests add none.
    pub fn outdated_notice(&mut self, message: Option<&str>) -> Option<String> {
        (self.outdated_notice != Some(self.auth_attempt)).then(|| {
            self.outdated_notice = Some(self.auth_attempt);
            update_required_text(message)
        })
    }

    pub fn publish_room_options(&mut self, options: wire::Options) {
        self.room.published_options =
            Some(self.retrying_command("options", json!({"options": options}), Instant::now()));
    }

    pub fn is_room_publication(&self, id: u64) -> bool {
        self.room
            .published_options
            .as_ref()
            .is_some_and(|sent| sent.request_id == id)
    }

    /// A successful publication of the lobby's existing settings gets no new
    /// options event. Reapply the confirmed snapshot if the host retired its pin.
    pub fn complete_room_publication(
        &mut self,
        id: u64,
        session: &MatchSession,
    ) -> Option<Value> {
        let mut sent = self
            .room
            .published_options
            .take_if(|sent| sent.request_id == id)?;
        if !session.host() || session.official_ruleset().is_some() {
            return None;
        }
        let event = self.room.accepted_event.as_ref()?;
        let snapshot = event.get("options")?;
        let mut proposed: wire::Options = decode(sent.payload["options"].take()).ok()?;
        if !proposed.matches_host_selection(session) {
            return None;
        }
        let confirmed_mode = decode(snapshot["launch"]["mode"].clone()).ok()?;
        proposed
            .launch
            .mode
            .apply_official_settings(&confirmed_mode);
        (super::canonical_options(&proposed).ok().as_ref() == Some(snapshot)).then(|| event.clone())
    }

    /// Only the latest room snapshot can retry. A delayed transient refusal
    /// of an older publication needs no notice or new request.
    pub fn note_room_options_failure(
        &mut self,
        id: u64,
        failure: http::CommandFailure,
        now: Instant,
    ) -> bool {
        let retry = failure == http::CommandFailure::Retryable;
        if let Some(sent) = self
            .room
            .published_options
            .as_mut()
            .filter(|sent| sent.request_id == id)
        {
            if retry {
                sent.failed(now);
            } else {
                sent.failures = 0;
            }
        }
        retry
    }

    pub fn poll_room_options(&mut self, now: Instant) {
        if self.leaving.is_some() || self.logging_out.is_some() {
            return;
        }
        if let Some((id, operation, payload)) = self
            .room
            .published_options
            .as_mut()
            .filter(|sent| sent.failures > 0)
            .and_then(|sent| sent.take_due(now))
        {
            self.send_command(id, operation, payload);
        }
    }

    pub fn take_legacy_refusal(
        &mut self,
        id: u64,
        watches: bool,
        current: impl FnOnce() -> Option<Value>,
    ) -> bool {
        if !self.is_room_publication(id) {
            return false;
        }
        self.room
            .published_options
            .take()
            .is_some_and(|sent| !watches && current().as_ref() == sent.payload.get("options"))
    }

    pub fn command(&mut self, operation: &'static str, payload: Value) {
        self.command_with_id(operation, payload);
    }

    pub fn publish_options_agreement(
        &mut self,
        mut agreement: Value,
        status: u8,
        host: bool,
    ) {
        // Protocol v4 shares the agreement fields, but ready rejects status.
        let mut map_status = agreement.clone();
        map_status["status"] = json!(status);
        self.command("map_status", map_status);
        if host {
            agreement["ready"] = json!(true);
            self.command("ready", agreement);
        }
    }

    pub fn command_with_id(&mut self, operation: &'static str, payload: Value) -> u64 {
        let id = self.next_request;
        self.next_request = self.next_request.wrapping_add(1);
        self.send_command(id, operation, payload);
        id
    }

    pub fn send_command(&self, id: u64, operation: &'static str, payload: Value) {
        // A launcher's watcher's bearer acts as no player (docs/en/spawn.md
        // "Watching"); only live spectator chat is sent, and the worker refuses
        // other commands too. Keep guarding even after `clear_watching()` clears
        // `spawned_watch`.
        if (self.spawned_watch.is_some() || self.was_spawned_watch) && operation != "watch_chat" {
            return;
        }
        let _ = self.requests.send(http::Request::Command {
            id,
            operation,
            payload,
        });
    }

    /// Send a command its owner retries until it is acknowledged.
    pub fn retrying_command(
        &mut self,
        operation: &'static str,
        payload: Value,
        now: Instant,
    ) -> RetryingCommand {
        RetryingCommand {
            request_id: self.command_with_id(operation, payload.clone()),
            operation,
            payload,
            next_attempt: now + RELAY_TIMEOUT,
            failures: 0,
        }
    }

    /// The `ladder` command for the ladder (`0x007A3100`) or high-score
    /// (`0x007A3B30`) table. Its one event answers both, so the shell's
    /// high-score request for the names it just asked the ladder about
    /// shares that command.
    pub fn look_up_ladder(&mut self, names: Vec<String>, high_scores: bool) {
        if high_scores && self.ladder_lookup.take().as_ref() == Some(&names) {
            return;
        }
        self.command("ladder", json!({"names":names}));
        self.ladder_lookup = (!high_scores).then_some(names);
    }

    /// The match returned to the shell: finish it, a lobby match with its
    /// result and winners. A spawned match reports when the process exits,
    /// and a watched one is only left.
    pub fn match_returned(&mut self, (result, winners, decided): MatchReport, now: Instant) {
        if self.stop_watching() {
            return;
        }
        if !self.spawned && self.finishing.is_none() {
            self.finish_result = result;
            self.finish_winners = winners;
            self.finish_decided = decided;
        }
        self.begin_finish(now);
    }

    /// Send the match's `finish`, its payload built once from what the match
    /// reported: every retry sends it as it was.
    pub fn begin_finish(&mut self, now: Instant) {
        let Some(match_id) = self.match_id.clone() else {
            return;
        };
        if self.finishing.is_some() {
            return;
        }
        self.next_renewal_attempt = None;
        self.relay_renewal_due = None;
        self.relay_lapses_at = None;
        let payload = self.finish_payload(&match_id, now);
        if !self.spawned {
            self.back_to_room = false;
        }
        self.network_quality = None;
        self.finish_result = None;
        self.finish_winners = None;
        self.finish_decided = None;
        self.finishing = Some(self.retrying_command("finish", payload, now));
    }

    /// The lobby takes the replay of this match, which it does only for one to
    /// show (docs/en/lobby-protocol.md "Match replays").
    pub fn want_replay(&mut self, match_id: &str) {
        self.replay_wanted = Some(match_id.to_owned());
    }

    /// Send the lobby the replay of the match this game just played, if the
    /// lobby asked for it. A launcher's own game service gets none.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn share_replay(&mut self, path: &std::path::Path) {
        let watched = self.watching.is_some() || self.was_spawned_watch;
        let Some(match_id) = self
            .match_id
            .clone()
            .filter(|_| self.vera_lobby && !watched)
            .filter(|id| self.replay_wanted.as_ref() == Some(id))
        else {
            return;
        };
        let sending = Arc::new(());
        self.sharing = Some((
            Arc::downgrade(&sending),
            Instant::now() + super::REPLAY_EXIT_WAIT,
        ));
        let _ = self.requests.send(http::Request::ShareReplay {
            match_id,
            path: path.to_owned(),
            sending,
        });
    }

    /// Whether a closing game still waits for its replay's upload.
    pub fn sharing_replay(&self, now: Instant) -> bool {
        self.sharing
            .as_ref()
            .is_some_and(|(sending, until)| sending.strong_count() != 0 && now < *until)
    }

    /// A lobby match this game plays, loads or shows the score of, whose
    /// `finish` has not begun. A launcher's match reports in its own result
    /// (`spawn_result.json`).
    pub fn match_unfinished(&self) -> bool {
        !self.spawned && self.match_id.is_some() && self.finishing.is_none()
    }

    /// This player's seat in an online match, for the note on how that ends
    /// ([`match_exit`]). A match this game watches is no match of its player's.
    pub fn seat(&self) -> Option<match_exit::Seat<'_>> {
        use match_exit::Stage;
        let watches = self.watching.is_some() || self.was_spawned_watch;
        let (match_id, stage) = match (&self.match_id, &self.pending) {
            (Some(match_id), _) if self.finishing.is_some() => (match_id, Stage::Over),
            (Some(match_id), _) => (match_id, Stage::Load),
            (None, Some(pending)) if !watches => (&pending.match_id, Stage::Start),
            _ => return None,
        };
        self.vera_lobby.then_some(match_exit::Seat {
            lobby: &self.lobby,
            match_id,
            session_id: &self.session_id,
            stage,
        })
    }

    /// Tell the lobby how matches ended that games here went away from, one
    /// after the other: a lobby that does not take the first hears no more.
    /// What is not told now is told by a later session.
    pub fn tell_exits(&mut self, exits: Vec<match_exit::Exit>) {
        if self.vera_lobby {
            self.untold_exits = exits.into();
            self.tell_next_exit();
        }
    }

    fn tell_next_exit(&mut self) {
        self.telling_exit = self.untold_exits.pop_front().map(|exit| {
            let payload = json!({
                "match_id": exit.match_id,
                "session_id": exit.session_id,
                "ended": exit.ended.word(),
                "during": exit.during.word(),
            });
            (self.command_with_id("match_exit", payload), exit.match_id)
        });
    }

    /// The match of this `match_exit`, which the lobby took. The next goes out.
    pub fn exit_told(&mut self, id: u64) -> Option<String> {
        let (_, match_id) = self.telling_exit.take_if(|(telling, _)| *telling == id)?;
        self.tell_next_exit();
        Some(match_id)
    }

    /// The lobby did not take this `match_exit`.
    pub fn exit_refused(&mut self, id: u64) {
        let refused = self.telling_exit.take_if(|(telling, _)| *telling == id);
        if refused.is_some() {
            self.untold_exits.clear();
        }
    }

    /// A lobby `game_started` is already committed for every member. If this
    /// game cannot adopt it, the existing authenticated `finish` cancels that
    /// exact pending match for everyone. Leave targets a room, not a match.
    pub fn receive_lobby_start(
        &mut self,
        payload: Value,
        admit: impl FnOnce(&mut Self, wire::Start) -> Result<()>,
    ) -> Result<()> {
        if self.pending.is_some()
            || self.match_id.is_some()
            || self.watching.is_some()
            || self.spawned
            || self.admission_blocked()
        {
            return Ok(());
        }
        self.given_up_start = None;
        let match_id = payload["match_id"]
            .as_str()
            .context("missing start match")?;
        relay_uuid(match_id)?;
        let match_id = match_id.to_owned();
        let result = decode(payload).and_then(|start: wire::Start| {
            ensure!(start.revision == self.revision, "stale options revision");
            admit(self, start)
        });
        self.start_preparation = None;
        if result.is_err() {
            self.give_up_start(match_id, Instant::now());
        }
        result
    }

    /// The player leaves a launcher's match for now: its `finish` says that
    /// they can return.
    pub fn leave_for_now(&mut self) {
        self.finish_can_return = true;
    }

    /// Keep the network report of the match whose transport just returned, for
    /// its `finish`; a finish already sent stays as it was. Neither a watched
    /// match nor a start cancelled before the map loads holds a match here.
    pub fn keep_network_report(&mut self, report: Value) {
        if self.vera_lobby && self.match_id.is_some() && self.finishing.is_none() {
            self.network_quality = Some(report);
        }
    }

    /// The lobby's `finish` is `{match_id}`, with `back_to_room` when the
    /// player returns to the room it kept and `network_quality` when the match
    /// played; a spawned match adds its local result, `can_return` when its
    /// player left for now and, for a launcher's own game service,
    /// `opponents_left` (docs/en/spawn.md), and a lobby match that ended its
    /// local result, `winners` and `ended_ago`, the whole
    /// seconds since its result was decided at `now`, for the ranked ladder
    /// (docs/en/lobby-protocol.md).
    pub(super) fn finish_payload(&self, match_id: &str, now: Instant) -> Value {
        let mut payload = json!({"match_id":match_id});
        if self.back_to_room {
            payload["back_to_room"] = json!(true);
        }
        if let Some(report) = &self.network_quality {
            payload["network_quality"] = report.clone();
        }
        if self.spawned {
            payload["result"] = json!(self.finish_result.unwrap_or("quit"));
            if !self.vera_lobby {
                payload["opponents_left"] = json!(self.finish_opponents_left);
            } else if self.finish_can_return {
                payload["can_return"] = json!(true);
            }
        } else if let Some(result) = self.finish_result {
            payload["result"] = json!(result);
            if let Some(winners) = &self.finish_winners {
                payload["winners"] = json!(winners);
            }
            if let Some(decided) = self.finish_decided {
                let ago = now.saturating_duration_since(decided).as_secs();
                payload["ended_ago"] = json!(ago.min(ENDED_AGO_LIMIT));
            }
        }
        payload
    }

    pub fn finish_completed(&mut self, id: u64) {
        if self
            .finishing
            .as_ref()
            .is_some_and(|finish| finish.request_id == id)
        {
            self.finishing = None;
            self.hold_match(None);
            self.left_for_match = false;
        }
    }

    /// The room came back, which the lobby allows only once it has every
    /// player's `finish`. So this game's is done, though its reply is still
    /// being read or was lost, and the room's map check and next start need
    /// not wait for it.
    pub fn room_came_back(&mut self) {
        if !self.spawned
            && let Some(id) = self.finishing.as_ref().map(|finish| finish.request_id)
        {
            self.finish_completed(id);
        }
    }

    /// True when the lobby refused `back_to_room` (a lobby from before rooms
    /// came back): the finish retries without it and the room is not kept.
    pub fn finish_failed(
        &mut self,
        id: u64,
        failure: http::CommandFailure,
        now: Instant,
    ) -> bool {
        if failure == http::CommandFailure::AlreadyFinished {
            self.finish_completed(id);
            return false;
        }
        let Some(finish) = self
            .finishing
            .as_mut()
            .filter(|finish| finish.request_id == id)
        else {
            return false;
        };
        finish.failed(now);
        if !matches!(failure, http::CommandFailure::Rejected(_)) {
            return false;
        }
        // A service that a launcher names without a room may not take
        // `opponents_left`, and VERA's lobby does not. A lobby from before
        // Computer Takeover refuses `can_return`, one from before leaving was
        // timed by the game `ended_ago`, one from before team ladders
        // `winners`, one from before match reports `network_quality` and one
        // from before rooms came back `back_to_room`: the finish goes again
        // without the first of these, and then as before. A refused finish
        // committed nothing, so its request ID can carry the smaller payload.
        let Some(payload) = finish.payload.as_object_mut() else {
            return false;
        };
        for field in [
            "opponents_left",
            "can_return",
            "ended_ago",
            "winners",
            "network_quality",
        ] {
            if payload.remove(field).is_some() {
                // Schema adaptation against a lobby that rejects an optional field
                // should retry immediately rather than backing off 2s/4s (especially
                // within `GOODBYE_WAIT` on window close).
                finish.next_attempt = now;
                return false;
            }
        }
        if payload.remove("back_to_room").is_some() {
            finish.next_attempt = now;
            return true;
        }
        false
    }

    /// A room leave the shell asked for; one during a started match is noted
    /// for its `channel_left` ([`Self::room_closed`]).
    pub fn leave_room(&mut self, now: Instant) {
        self.left_for_match |= self.match_id.is_some();
        self.begin_leave(now);
    }

    /// A `channel_left` closed the room under this client, rather than
    /// answering its own leave for its started match.
    pub fn room_closed(&mut self) -> bool {
        !std::mem::take(&mut self.left_for_match)
    }

    /// Whether this game's leave of its room waits for the lobby's answer.
    pub fn leaving(&self) -> bool {
        self.leaving.is_some()
    }

    pub fn begin_leave(&mut self, now: Instant) {
        if self.leaving.is_none() {
            self.leaving = Some(self.retrying_command("leave", json!({}), now));
        }
    }

    pub fn leave_completed(&mut self, id: u64) {
        if self
            .leaving
            .as_ref()
            .is_some_and(|leave| leave.request_id == id)
        {
            self.leaving = None;
        }
    }

    pub fn leave_failed(&mut self, id: u64, now: Instant) {
        if let Some(leave) = self.leaving.as_mut().filter(|leave| leave.request_id == id) {
            leave.failed(now);
        }
    }

    pub fn begin_logout(&mut self, now: Instant) {
        if self.logging_out.is_none() {
            self.logging_out = Some(self.retrying_command("logout", json!({}), now));
        }
    }

    pub fn logout_completed(&mut self, id: u64) {
        if self
            .logging_out
            .as_ref()
            .is_some_and(|logout| logout.request_id == id)
        {
            self.clear_cleanup();
        }
    }

    pub fn logout_failed(&mut self, id: u64, now: Instant) {
        if let Some(logout) = self
            .logging_out
            .as_mut()
            .filter(|logout| logout.request_id == id)
        {
            logout.failed(now);
        }
    }

    pub fn clear_cleanup(&mut self) {
        if self.match_id.is_some() {
            match_exit::signed_out();
        }
        self.room.published_options = None;
        self.given_up_start = None;
        self.network_quality = None;
        self.finishing = None;
        self.leaving = None;
        self.left_for_match = false;
        self.logging_out = None;
        self.hold_match(None);
        self.watching = None;
        self.next_renewal_attempt = None;
        self.relay_renewal_due = None;
        self.watch_chat_times.clear();
    }

    /// The one writer of the match this player is in. The worker holds the
    /// same match: it resumes it when the lobby has lost this session's
    /// event history, and finishes it before logging out a bearer it still
    /// holds. A room left for the match, as Quick Match leaves it, keeps it.
    pub fn hold_match(&mut self, match_id: Option<String>) {
        if self.match_id != match_id {
            let _ = self
                .requests
                .send(http::Request::HoldMatch(match_id.clone()));
            self.match_id = match_id;
        }
    }

    /// A new sign-in under `auth_attempt`. The worker first logs out a bearer
    /// it still holds, after one attempt to finish this service's match with
    /// it; then that match, and any cleanup still owed for the old session,
    /// is dropped, whether or not the lobby answered.
    pub fn sign_in(
        &mut self,
        nickname: String,
        credential: http::Credential,
        changes: String,
    ) {
        let _ = self.requests.send(http::Request::OpenSession {
            attempt: self.auth_attempt,
            nickname,
            credential,
            changes,
        });
        self.clear_cleanup();
    }

    /// A gameplay grant reached its UDP owner at `now_ms`.
    pub fn relay_granted(&mut self, now_ms: u32) {
        let renew_after = (RELAY_GRANT_LIFETIME - RELAY_RENEWAL_MARGIN).as_millis() as u32;
        self.relay_renewal_due = Some(now_ms.wrapping_add(renew_after));
        self.relay_lapses_at = Some(now_ms.wrapping_add(RELAY_GRANT_LIFETIME.as_millis() as u32));
        self.next_renewal_attempt = None;
    }

    /// The newest gameplay grant lapsed by `now_ms`; false with none.
    pub fn relay_pass_lapsed(&self, now_ms: u32) -> bool {
        self.relay_lapses_at
            .is_some_and(|lapses_at| deadline_reached(now_ms, lapses_at))
    }

    /// The lobby already reserved this match's place. Release it if its start
    /// cannot be decoded or installed, including before a relay route exists.
    pub fn receive_watch_start(
        &mut self,
        match_id: &str,
        awaited: bool,
        prepare: impl FnOnce() -> Result<WatchStart>,
    ) -> Result<()> {
        if self
            .watching
            .as_ref()
            .is_some_and(|watch| watch.match_id == match_id)
        {
            return Ok(());
        }
        if !awaited || self.watching.is_some() || self.pending.is_some() || self.match_id.is_some()
        {
            self.command("unwatch", json!({"match_id": match_id}));
            return Ok(());
        }
        let start = prepare().inspect_err(|_| {
            self.command("unwatch", json!({"match_id": match_id}));
        })?;
        self.watching = Some(Watching {
            match_id: match_id.to_owned(),
            start: Some(start),
        });
        maps::watch(self, match_id.to_owned());
        Ok(())
    }

    /// This game stops watching: `unwatch` frees its place at once, which
    /// the lobby frees anyway once its grant runs out. False when it
    /// watches nothing.
    pub fn stop_watching(&mut self) -> bool {
        let Some(watching) = self.watching.take() else {
            return false;
        };
        self.next_renewal_attempt = None;
        self.relay_renewal_due = None;
        self.relay_lapses_at = None;
        self.watch_chat_times.clear();
        self.command("unwatch", json!({"match_id":watching.match_id}));
        true
    }

    /// Clear local watch state after the host removed this watcher (the lobby
    /// has already released the watch slot, so no `unwatch` is sent). For a
    /// launcher-spawned watcher, also instructs the HTTP worker to stop further
    /// `/v1/events` watch polling.
    pub fn clear_watching(&mut self) {
        let was_spawned = self.spawned_watch.take().is_some() || self.was_spawned_watch;
        self.watching = None;
        self.next_renewal_attempt = None;
        self.relay_renewal_due = None;
        self.relay_lapses_at = None;
        self.watch_chat_times.clear();
        if was_spawned {
            let _ = self.requests.send(http::Request::StopWatch);
        }
    }

    /// Send an open chat line while watching a live online match.
    pub fn send_watch_chat(&mut self, text: &str) -> WatchChatSend {
        self.send_watch_chat_at(text, Instant::now())
    }

    /// Send an open chat line at an explicit timestamp, enforcing client-side
    /// sanitization, max message length, and a sliding burst rate limit
    /// ([`WATCH_CHAT_BURST_MAX`] messages per [`WATCH_CHAT_BURST_WINDOW`]).
    pub fn send_watch_chat_at(&mut self, text: &str, now: Instant) -> WatchChatSend {
        let Some(match_id) = self
            .watching
            .as_ref()
            .map(|watching| watching.match_id.clone())
            .or_else(|| self.spawned_watch.clone())
        else {
            return WatchChatSend::NotWatching;
        };
        let sanitized = sanitize_watch_chat_text(text, WATCH_CHAT_MAX_CHARS);
        if sanitized.is_empty() {
            return WatchChatSend::Empty;
        }
        while self
            .watch_chat_times
            .front()
            .is_some_and(|&ts| now.saturating_duration_since(ts) >= WATCH_CHAT_BURST_WINDOW)
        {
            self.watch_chat_times.pop_front();
        }
        if self.watch_chat_times.len() >= WATCH_CHAT_BURST_MAX {
            return WatchChatSend::RateLimited;
        }
        self.watch_chat_times.push_back(now);
        self.command(
            "watch_chat",
            json!({ "match_id": match_id, "text": sanitized }),
        );
        WatchChatSend::Sent
    }

    pub fn set_watch_kicked_notice(&mut self, key: &'static str, line: String) {
        self.watch_kicked_notice = Some((key, line));
    }

    pub fn take_watch_kicked_notice(&mut self) -> Option<(&'static str, String)> {
        self.watch_kicked_notice.take()
    }

    pub fn poll_renewal(&mut self, now_ms: u32) {
        if self.finishing.is_some() {
            return;
        }
        // A watcher renews its watch, a player its place in the match. A
        // launcher's watcher polls its events, which answer `watch_renewed`.
        let (operation, match_id) = match (&self.watching, &self.match_id, &self.spawned_watch) {
            (Some(watching), _, _) => ("renew_watch", &watching.match_id),
            (None, Some(match_id), _) => ("renew_relay", match_id),
            (None, None, Some(match_id)) => ("", match_id),
            (None, None, None) => return,
        };
        let Some(due) = self.relay_renewal_due else {
            return;
        };
        // Short-lived grants renew before expiry. Retry a missing reply without
        // replacing the live route or resetting the event cursor.
        if !deadline_reached(now_ms, due)
            || self
                .next_renewal_attempt
                .is_some_and(|next| !deadline_reached(now_ms, next))
        {
            return;
        }
        let match_id = match_id.clone();
        self.next_renewal_attempt = Some(now_ms.wrapping_add(RELAY_RENEWAL_RETRY_MS));
        if self.spawned_watch.is_some() {
            let _ = self.requests.send(http::Request::PollEvents);
        } else {
            self.command(operation, json!({"match_id":match_id}));
        }
    }

    pub fn send_report(&mut self, operation: &'static str, payload: Value, now: Instant) {
        let report = self.retrying_command(operation, payload, now);
        if let Some(pending) = self.pending.as_mut() {
            pending.report = Some(report);
        }
    }

    pub fn report_completed(&mut self, id: u64) {
        if let Some(pending) = self.pending.as_mut()
            && let Some(report) = pending.report.take_if(|report| report.request_id == id)
        {
            pending.relay_reported |= report.operation == "relay_ready";
        }
    }

    /// Whether the refused report will be resent: only a busy or unreachable
    /// lobby is asked again, any other refusal stands.
    pub fn report_failed(
        &mut self,
        id: u64,
        failure: http::CommandFailure,
        now: Instant,
    ) -> bool {
        let Some(pending) = self.pending.as_mut() else {
            return false;
        };
        let Some(report) = pending
            .report
            .as_mut()
            .filter(|report| report.request_id == id)
        else {
            return false;
        };
        if failure == http::CommandFailure::Retryable {
            report.failed(now);
            return true;
        }
        pending.report = None;
        false
    }

    pub fn poll_report(&mut self, now: Instant) {
        if let Some((id, operation, payload)) = self
            .pending
            .as_mut()
            .and_then(|pending| pending.report.as_mut())
            .and_then(|report| report.take_due(now))
        {
            self.send_command(id, operation, payload);
        }
    }

    pub fn admission_blocked(&self) -> bool {
        self.finishing.is_some() || self.leaving.is_some() || self.logging_out.is_some()
    }

    /// The line for a pending start whose barrier ran out by `now`. Until
    /// `start_confirmed` the barrier is relay admission; after it, the peer
    /// latency check. A game whose own relay answered while the lobby never
    /// took its `relay_ready` waited on the lobby.
    pub fn expired_admission(&self, now: Instant) -> Option<&'static str> {
        let pending = self
            .pending
            .as_ref()
            .filter(|pending| now >= pending.deadline)?;
        Some(if pending.probes_started {
            "VERA:StartLatencyCheckFailed"
        } else if pending.relay_acknowledged && !pending.relay_reported {
            "VERA:StartLobbyBusy"
        } else {
            relay_failure_line(pending)
        })
    }

    /// The line for a `start_rejected` reason. The lobby sends its reasons in
    /// English only (vera20k-services `lobby/service.js`: `leave`, `finish`
    /// and the `reap` sweep, through `abortPending`); one this game does not
    /// know, or a relay failure with no start of this game's pending, keeps
    /// the general line.
    pub fn start_rejected_line(&self, reason: &str) -> &'static str {
        match reason {
            "A player left before the game started." => "VERA:StartPlayerLeft",
            "A player cancelled the game start." => "VERA:StartPlayerCancelled",
            "A player could not complete the peer latency check." => "VERA:StartLatencyCheckFailed",
            "A player could not connect to the gameplay relay." => self
                .pending
                .as_ref()
                .map_or("VERA:StartRefusedConnection", relay_failure_line),
            _ => "VERA:StartRefusedConnection",
        }
    }

    pub fn poll_cleanup(&mut self, now: Instant) {
        let finish = self
            .finishing
            .as_mut()
            .and_then(|finish| finish.take_due(now));
        let leave = self.leaving.as_mut().and_then(|leave| leave.take_due(now));
        // The logout waits for the finish and the leave.
        let logout = if self.finishing.is_none() && self.leaving.is_none() {
            self.logging_out
                .as_mut()
                .and_then(|logout| logout.take_due(now))
        } else {
            None
        };
        for (id, operation, payload) in [finish, leave, logout].into_iter().flatten() {
            self.send_command(id, operation, payload);
        }
    }
}

/// `deadline` on the low 32 bits of frame_pacer::wall_clock_ms has come by
/// `now_ms`. Windows' timeGetTime wraps this word every 49.7 days.
fn deadline_reached(now_ms: u32, deadline: u32) -> bool {
    now_ms.wrapping_sub(deadline) < (1u32 << 31)
}

#[cfg(all(test, tests_app_services))]
mod tests {
    use super::*;
    use crate::app::shell_wol::live_service::completion_tests::control_service;

    #[test]
    fn deadline_reached_matches_wrapping_signed_delta_at_boundaries() {
        assert!(deadline_reached(100, 100));
        assert!(deadline_reached(100u32.wrapping_add(0x7fff_ffff), 100));
        assert!(!deadline_reached(100u32.wrapping_add(0x8000_0000), 100));
        assert!(!deadline_reached(99, 100));
        assert!(deadline_reached(5, u32::MAX - 5));
    }

    #[test]
    fn sanitize_watch_chat_strips_controls_bidi_and_caps_length() {
        assert_eq!(
            sanitize_watch_chat_text("  hi\x07\n\r\t\u{202E}evil\u{2066}ok\u{2028}  ", 64),
            "hievilok"
        );
        assert_eq!(
            sanitize_watch_chat_text("\x00\u{202E}\u{200F}   ", 64),
            ""
        );
        let long = "a".repeat(WATCH_CHAT_MAX_CHARS + 50);
        let capped = sanitize_watch_chat_text(&long, WATCH_CHAT_MAX_CHARS);
        assert_eq!(capped.len(), WATCH_CHAT_MAX_CHARS);
        // UTF-16 surrogate pairs (2 units each) stay within the UTF-16 unit cap.
        let emoji = "😀".repeat(60);
        let capped_emoji = sanitize_watch_chat_text(&emoji, WATCH_CHAT_MAX_CHARS);
        assert!(capped_emoji.encode_utf16().count() <= WATCH_CHAT_MAX_CHARS);
        assert_eq!(capped_emoji.chars().count(), WATCH_CHAT_MAX_CHARS / 2);
    }

    #[test]
    fn send_watch_chat_enforces_length_sanitization_and_sliding_burst_limit() {
        let (mut service, input, _output) = control_service(None);
        let now = Instant::now();
        // Not watching -> rejected.
        assert_eq!(
            service.send_watch_chat_at("hello", now),
            WatchChatSend::NotWatching
        );
        assert!(input.try_recv().is_err());

        service.spawned_watch = Some("match-1".into());
        service.was_spawned_watch = true;

        // Control/bidi-only input is treated as empty and does not consume burst quota.
        assert_eq!(
            service.send_watch_chat_at(" \u{202E}\x1B\n ", now),
            WatchChatSend::Empty
        );
        assert!(input.try_recv().is_err());

        // 1st message: overlong line is sanitized and truncated to WATCH_CHAT_MAX_CHARS.
        let overlong = format!("  \u{202E}{}\x07  ", "x".repeat(WATCH_CHAT_MAX_CHARS + 30));
        assert_eq!(service.send_watch_chat_at(&overlong, now), WatchChatSend::Sent);
        match input.try_recv() {
            Ok(http::Request::Command {
                operation: "watch_chat",
                payload,
                ..
            }) => {
                assert_eq!(payload["match_id"], "match-1");
                assert_eq!(
                    payload["text"].as_str().unwrap(),
                    "x".repeat(WATCH_CHAT_MAX_CHARS)
                );
            }
            _ => panic!("expected watch_chat command"),
        }

        // 2nd and 3rd quick messages in the burst succeed smoothly (e.g., "gg" + "wp").
        let t2 = now + Duration::from_millis(200);
        let t3 = now + Duration::from_millis(500);
        assert_eq!(service.send_watch_chat_at("gg", t2), WatchChatSend::Sent);
        assert!(matches!(
            input.try_recv(),
            Ok(http::Request::Command {
                operation: "watch_chat",
                ..
            })
        ));
        assert_eq!(service.send_watch_chat_at("wp", t3), WatchChatSend::Sent);
        assert!(matches!(
            input.try_recv(),
            Ok(http::Request::Command {
                operation: "watch_chat",
                ..
            })
        ));

        // 4th message within the 4s window is locally rate-limited.
        assert_eq!(
            service.send_watch_chat_at("fourth", now + Duration::from_millis(3_999)),
            WatchChatSend::RateLimited
        );
        assert!(input.try_recv().is_err());

        // Once the oldest timestamp expires at 4s, the next message succeeds.
        assert_eq!(
            service.send_watch_chat_at("fourth", now + WATCH_CHAT_BURST_WINDOW),
            WatchChatSend::Sent
        );
        assert!(matches!(
            input.try_recv(),
            Ok(http::Request::Command {
                operation: "watch_chat",
                ..
            })
        ));

        // Immediately sending a 5th message before t2 expires is still rate-limited.
        assert_eq!(
            service.send_watch_chat_at("fifth", now + Duration::from_millis(4_100)),
            WatchChatSend::RateLimited
        );
        assert!(input.try_recv().is_err());

        // Once t2 expires, sending succeeds again.
        assert_eq!(
            service.send_watch_chat_at("fifth", t2 + WATCH_CHAT_BURST_WINDOW),
            WatchChatSend::Sent
        );
        assert!(matches!(
            input.try_recv(),
            Ok(http::Request::Command {
                operation: "watch_chat",
                ..
            })
        ));
    }
}
