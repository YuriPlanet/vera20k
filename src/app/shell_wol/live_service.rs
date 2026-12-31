//! Production VERA lobby adapter state and protocol owners (`Layer::Services`).
//! HTTPS results enter the WOL reducers through `crate::app::shell_wol_driver`
//! (`Layer::Entry`); `MatchSession` remains the sole authority for accepted
//! participants and options. The custom protocol is documented in
//! `docs/en/lobby-protocol.md`.

pub mod events;
pub mod http;
pub mod launcher_sign_in;
pub mod maps;
pub mod match_start;
mod operations;
pub mod requests;
pub mod responses;
pub mod sign_in;
pub mod wire;

use crate::app::external_launch::ExternalLaunch;
use crate::app::match_runtime::session::{MatchSession, WolStartTerms};
use crate::app::services_protocol::TranslatedLine;
use crate::app::shell_route::ShellRoute;
use crate::net::udp::LanUdpTransport;
use crate::ui::chat_translation::{ChatLanguage, ChatReply, only_repeats, without_note};
use crate::ui::wol_account::{AccountRequest, AccountSuccess};
use crate::util::match_exit;
use crate::util::time::{Duration, Instant};
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub use crate::app::lobby_http::lobby_get;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
use crate::app::lobby_http::DEFAULT_LOBBY_URL;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use crate::app::lobby_http::lobby_base_url;
pub use events::{decode_external_watch_grant, relay_ticket_is_watch};
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
pub use http::browser_stats;
pub use launcher_sign_in::{
    LauncherSignIn, Offer as LauncherOffer, VISIT_WAIT as LAUNCHER_VISIT_WAIT,
    failed_note as launcher_failed_note,
};
pub use operations::{
    WATCH_CHAT_BURST_MAX, WATCH_CHAT_BURST_WINDOW, WATCH_CHAT_MAX_CHARS, WATCH_CHAT_MAX_NAME_CHARS,
    WatchChatSend, sanitize_watch_chat_text,
};
pub use requests::{accepted_choices_match, canonical_options};
pub use responses::{
    DecodedRelayGrant, decode, decode_external_relay_grant, relay_uuid, validate_online_identity,
};
pub use sign_in::{
    expire_launcher_exchange, launcher_offer, launcher_pending, remembered_name,
};

pub const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// The lobby starts this window when it issues the match. A launched game
/// may still need to open its map and initialize the engine before connecting.
pub(crate) const RELAY_ADMISSION_TIMEOUT: Duration = Duration::from_secs(60);
/// Peer measurements and ordinary command timeouts keep their shorter window.
pub const RELAY_TIMEOUT: Duration = Duration::from_secs(30);
pub const EXIT_CLEANUP_TIMEOUT: Duration = Duration::from_secs(90);
/// How long a launcher's game stays open for its replay's upload: the launcher
/// starts no other match meanwhile, and another player's game sends one too.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(super) const REPLAY_EXIT_WAIT: Duration = Duration::from_secs(10);
/// The most `ended_ago` VERA20K Online's lobby accepts in a `finish`, a day.
const ENDED_AGO_LIMIT: u64 = 24 * 60 * 60;
/// Gameplay grants (timing confirmation, `relay_renewed`, match resume) are
/// issued for 300 seconds (docs/en/lobby-protocol.md). Their
/// `expires` is lobby wall time; a local clock running slow would renew after
/// the relay already rejects the ticket, so renewal and lapse are timed from
/// receipt.
/// It uses frame_pacer::wall_clock_ms, which keeps counting through sleep;
/// an `Instant` deadline would wait out the slept time with a dead ticket.
const RELAY_GRANT_LIFETIME: Duration = Duration::from_secs(300);
/// docs/en/lobby-protocol.md: renew at half-life. The relay refuses an expired ticket, so a
/// lobby outage longer than this margin freezes the match. Retrying every 10 s
/// spends 6 of renew_relay's 12 a minute (docs/en/lobby-protocol.md).
const RELAY_RENEWAL_MARGIN: Duration = Duration::from_secs(150);
const RELAY_RENEWAL_RETRY_MS: u32 = 10_000;
/// How long a launcher's watcher waits for its relay to let it in: the
/// relay's loading limit (`LOADING_LIMIT_MS`) and some more.
pub const WATCH_ADMISSION_TIMEOUT: Duration = Duration::from_secs(240);
/// The lobby's chat limit in UTF-8 bytes (docs/en/lobby-protocol.md): the
/// longest text `/v1/translate` takes, and the longest a lobby phrase fills
/// to before its line's own text stands ([`crate::app::shell_wol::lobby_phrases`]).
pub const CHAT_LIMIT_BYTES: usize = 2048;

/// The label of the login box's text for a lobby that did not answer,
/// instead of retail TXT_CANT_CONNECT's "Westwood Online".
pub const CANT_CONNECT_TEXT: &str = "VERA:OnlineCantConnect";

/// The label of the box's text when the lobby stops answering while the
/// player is in it.
pub const LOBBY_LOST_TEXT: &str = "VERA:OnlineConnectionLost";

/// The lobby's own 426 reason when it gave a plain one, then where to get a
/// newer build; without one, VERA's own sentence with the link.
pub fn update_required_text(message: Option<&str>) -> String {
    use crate::app::web_link::DOWNLOAD_PAGE;
    match message {
        Some(reason) => format!("{reason} {DOWNLOAD_PAGE}"),
        None => crate::i18n::tr_fill("VERA:OnlineUpdateRequired", &[("url", &DOWNLOAD_PAGE)]),
    }
}

/// The chat a returning player lands in: the kept room once the lobby gives
/// it back, the chat lobby or the Quick Match page. Anywhere else, such as a
/// sign-in after a lost connection, the line keeps waiting.
pub fn problem_chat_open(
    route: ShellRoute,
    setup_open: bool,
    quick_match_open: bool,
    lobby_open: bool,
    awaiting_room: bool,
) -> bool {
    match route {
        ShellRoute::NetworkSetup => setup_open,
        ShellRoute::Wol => quick_match_open,
        ShellRoute::WolLobby => lobby_open && !awaiting_room,
        _ => false,
    }
}

/// The lobby's `start_rejected` `phrases` in the language in use: who held
/// the start up. Phrases this game cannot read are left out.
pub fn lobby_names(payload: &Value) -> Option<String> {
    let phrases: Vec<super::lobby_phrases::Phrase> =
        serde_json::from_value(payload.get("phrases")?.clone()).ok()?;
    super::lobby_phrases::localized(&phrases).filter(|names| !names.is_empty())
}

/// Whose game failed relay admission: once the lobby took this game's
/// `relay_ready`, another player's game is the one the start waited on.
pub fn relay_failure_line(pending: &PendingStart) -> &'static str {
    if pending.relay_reported {
        "VERA:StartRelayNotReachedByOther"
    } else {
        "VERA:StartRelayNotReached"
    }
}

/// A lobby match's `finish` result and `winners`, as
/// `App::record_match_result` decided them, and when it did.
pub type MatchReport = (Option<&'static str>, Option<Vec<String>>, Option<Instant>);

pub fn match_report(external_launch: &ExternalLaunch) -> MatchReport {
    (
        external_launch
            .result()
            .map(crate::app::external_launch::ExternalMatchResult::as_str),
        external_launch.winners().map(<[String]>::to_vec),
        external_launch.result_at(),
    )
}

/// The departing visit's same HTTP/cleanup owner survives the menu teardown.
/// Native WOL_Main77B532 releases WOLAPI786080 after logout785EA0. VERA's
/// HTTPS retries are asynchronous: no retired callback may enter a new visit,
/// and a new worker waits for this single bounded owner to finish or expire.
#[derive(Default)]
pub struct OnlineCleanup {
    retired: Option<RetiredService>,
    /// Deletions completed while a visit was closing. The main thread still
    /// clears local sign-ins, without forwarding an old reply to a new form.
    deleted_accounts: Vec<(String, String)>,
    // Reset per retirement and set by that owner's exact logout
    // acknowledgement, unlike a deadline stop. It never controls retries.
    logout_acknowledged: bool,
}

struct RetiredService {
    service: LiveService,
    deadline: Instant,
}

impl OnlineCleanup {
    pub fn pending(&self) -> bool {
        self.retired.is_some()
    }

    /// The seat of a closed visit whose match still awaits its `finish`.
    pub fn seat(&self) -> Option<match_exit::Seat<'_>> {
        self.retired.as_ref()?.service.seat()
    }

    pub fn logout_acknowledged(&self) -> bool {
        self.logout_acknowledged
    }

    pub fn take_deleted_accounts(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.deleted_accounts)
    }

    pub fn retire(&mut self, mut service: LiveService, now: Instant) {
        // New online workers are deferred while one retiring visit exists.
        assert!(self.retired.is_none(), "one online exit owner at a time");
        self.logout_acknowledged = false;
        service.auth_attempt = service.auth_attempt.wrapping_add(1);
        if service.spawned_watch.is_some() || service.was_spawned_watch {
            // A launcher's watcher has nothing to finish, leave or log out
            // (docs/en/spawn.md "Watching"): its worker just stops.
            service.stopping.store(true, Ordering::Release);
        } else if let Some(pending) = service.pending.take()
            && service.match_id.is_none()
        {
            service.hold_match(Some(pending.match_id));
        }
        self.retired = Some(RetiredService {
            service,
            deadline: now + EXIT_CLEANUP_TIMEOUT,
        });
        let _ = self.poll(now);
    }

    pub fn poll(&mut self, now: Instant) -> Option<Instant> {
        let retired = self.retired.as_mut()?;
        // The worker already decoded/bounded its FIFO. Drain old responses only
        // into that owner's critical command state; never call a UI reducer.
        for _ in 0..256 {
            let response = match retired.service.responses.try_recv() {
                Ok(response) => response,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    if retired.service.match_id.is_some() {
                        match_exit::signed_out();
                    }
                    self.retired = None;
                    return None;
                }
            };
            if let http::Response::AccountAnswered {
                answer: Ok(AccountSuccess::Deleted(name)),
                ..
            } = response
            {
                self.deleted_accounts
                    .push((retired.service.lobby.clone(), name));
                continue;
            }
            if retired.service.stopping.load(Ordering::Acquire) {
                continue;
            }
            match response {
                http::Response::CommandCompleted { id, operation } => match operation {
                    "finish" => retired.service.finish_completed(id),
                    "leave" => retired.service.leave_completed(id),
                    "logout" => {
                        let matched = retired
                            .service
                            .logging_out
                            .as_ref()
                            .is_some_and(|logout| logout.request_id == id);
                        retired.service.logout_completed(id);
                        if matched {
                            self.logout_acknowledged = true;
                            retired.service.stopping.store(true, Ordering::Release);
                        }
                    }
                    _ => {}
                },
                http::Response::CommandFailed {
                    id,
                    operation,
                    failure,
                } => match operation {
                    "finish" => {
                        retired.service.finish_failed(id, failure, now);
                    }
                    "leave" => retired.service.leave_failed(id, now),
                    "logout" => retired.service.logout_failed(id, now),
                    _ => {}
                },
                http::Response::Event(event) if event.kind == "game_started" => {
                    // A start can commit just before Back, while its callback is
                    // still in this FIFO. Finish that actual identity first; the
                    // worker also resumes it by URL, so only a match UUID is held.
                    if retired.service.match_id.is_none()
                        && let Some(id) = event.payload["match_id"].as_str()
                        && relay_uuid(id).is_ok()
                    {
                        retired.service.hold_match(Some(id.to_owned()));
                    }
                }
                http::Response::Offline => {
                    retired.service.clear_cleanup();
                    retired.service.stopping.store(true, Ordering::Release);
                }
                _ => {}
            }
        }
        if retired.service.stopping.load(Ordering::Acquire) {
            return Some(now + POLL_INTERVAL);
        }
        if now >= retired.deadline {
            // Stop before another HTTP request. Retain this owner until its
            // response channel closes, so a subsequent visit cannot race an
            // old worker's in-flight cleanup. Each HTTP call is bounded to 12 s.
            retired.service.stopping.store(true, Ordering::Release);
            return Some(now + POLL_INTERVAL);
        }
        if retired.service.logging_out.is_none()
            && retired.service.match_id.is_none()
            && retired.service.cleanup_settled()
        {
            // A launcher lent us its session for one match. Once finish or
            // leave settles, stop the worker and keep the launcher signed in.
            if retired.service.spawned() {
                retired.service.stopping.store(true, Ordering::Release);
                return Some(now + POLL_INTERVAL);
            }
            retired.service.begin_logout(now);
        }
        retired.service.begin_finish(now);
        retired.service.poll_cleanup(now);
        Some(now + POLL_INTERVAL)
    }
}

/// The external launch's online visit: once its match ends or admission
/// fails, the result/leave cleanup runs and then the process quits.
#[derive(Debug, Default)]
pub struct SpawnedVisit {
    exit_deadline: Option<Instant>,
    cleanup_begun: bool,
    quit: bool,
}

impl SpawnedVisit {
    pub fn exiting(&self) -> bool {
        self.exit_deadline.is_some() && !self.quit
    }

    pub fn has_exit_deadline(&self) -> bool {
        self.exit_deadline.is_some()
    }

    pub fn active_exit_deadline(&self) -> Option<Instant> {
        self.exit_deadline.filter(|_| !self.quit)
    }

    pub fn begin_exit(&mut self, now: Instant) {
        self.exit_deadline
            .get_or_insert_with(|| now + EXIT_CLEANUP_TIMEOUT);
    }

    pub fn mark_cleanup_begun(&mut self) -> bool {
        std::mem::replace(&mut self.cleanup_begun, true)
    }

    pub fn mark_quit(&mut self) {
        self.quit = true;
    }
}

pub struct LiveService {
    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    _browser_requests: http::RequestOwner,
    stopping: Arc<AtomicBool>,
    requests: Sender<http::Request>,
    responses: Receiver<http::Response>,
    build_version: String,
    next_request: u64,
    auth_attempt: u64,
    revision: u64,
    room: RoomAgreement,
    start_preparation: Option<StartPreparation>,
    /// The start this game refused or failed for itself and asked the lobby to
    /// end. The local reason was already shown. Unless its match had begun by
    /// then, the ordered lobby stream will echo the cancellation before
    /// announcing another match.
    given_up_start: Option<String>,
    player_id: String,
    /// What the lobby knows this session by ([`http::session_id`]).
    session_id: String,
    member_ids: BTreeMap<String, String>,
    pending: Option<PendingStart>,
    /// The started match this player is in, until its `finish` is
    /// acknowledged or the session ends; only [`Self::hold_match`] writes it.
    match_id: Option<String>,
    // A visitor's join. The server validates the destination before leaving
    // the original room. Resend the same ID when the outcome is uncertain.
    switching_room: Option<RetryingCommand>,
    finishing: Option<RetryingCommand>,
    /// The match whose replay the lobby asked for (`timing_confirmed`'s `replay`).
    /// A browser game records none.
    #[cfg_attr(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        allow(dead_code)
    )]
    replay_wanted: Option<String>,
    /// Alive while a match's replay is on its way to the lobby, and until when
    /// a closing game waits for it.
    sharing: Option<(std::sync::Weak<()>, Instant)>,
    leaving: Option<RetryingCommand>,
    logging_out: Option<RetryingCommand>,
    /// Renewal deadlines on the low 32 bits of frame_pacer::wall_clock_ms.
    next_renewal_attempt: Option<u32>,
    /// Renewal deadline of the newest gameplay grant received.
    relay_renewal_due: Option<u32>,
    /// When the newest gameplay grant lapses: its receipt plus
    /// [`RELAY_GRANT_LIFETIME`]. A lobby session that ends mid-match
    /// (`clear_cleanup`) keeps it: the match plays on until the pass lapses.
    relay_lapses_at: Option<u32>,
    maps: maps::Transfers,
    translations: Translations,
    /// A match an external launcher formed (docs/en/spawn.md): adopted bearer,
    /// no lobby pages, and `finish` carries the local result.
    spawned: bool,
    /// VERA: the finish asks the lobby to give this player's game room back
    /// (`back_to_room`), projected from MatchSession when building finish.
    back_to_room: bool,
    /// The match's `finish` result (`ExternalMatchResult`): a spawned
    /// match's for its launcher, a lobby match's for the ranked ladder.
    finish_result: Option<&'static str>,
    /// A lobby match's `winners`: the players still in it whose Houses won.
    finish_winners: Option<Vec<String>>,
    /// VERA: when a lobby match's result was decided, which `finish` sends
    /// as `ended_ago`.
    finish_decided: Option<Instant>,
    /// docs/en/spawn.md: every opponent left before the local player did.
    finish_opponents_left: bool,
    /// docs/en/spawn.md: the player left for now, and the lobby lets them
    /// back into the match.
    finish_can_return: bool,
    /// The match's network report (`network_quality`), kept as its transport
    /// returned, for its `finish`.
    network_quality: Option<Value>,
    /// Whether the match's service is VERA's lobby, as it is for a launcher's
    /// match in one of its rooms too. The lobby takes that report and
    /// `match_exit` and refuses `opponents_left`, which is for a launcher's
    /// own game service (docs/en/spawn.md).
    vera_lobby: bool,
    /// How earlier matches ended here, for the lobby to hear after the one of
    /// `telling_exit`.
    untold_exits: VecDeque<match_exit::Exit>,
    /// The `match_exit` that awaits the lobby's answer, and its match.
    telling_exit: Option<(u64, String)>,
    /// Time to connect to the relay. A spawned match can override it with
    /// `[Relay] AdmissionTimeout`. Peer timing has its own deadline.
    relay_timeout: Duration,
    /// The sign-in (`auth_attempt`) that already showed its lobby-upgrade notice.
    outdated_notice: Option<u64>,
    /// This client left its room for its started match: Quick Match leaves
    /// it as the match starts (API+0x24 at `0x007955F1`). The `channel_left`
    /// that answers is not the room closing under the loading map.
    left_for_match: bool,
    /// The names of the last ladder lookup, which the high-score request
    /// for the same names shares (one `ladder` event answers both tables).
    ladder_lookup: Option<Vec<String>>,
    /// The lobby's origin, whose remembered sign-in this service sends and
    /// keeps.
    lobby: String,
    /// The current sign-in sends this computer's remembered sign-in.
    signing_in_remembered: bool,
    /// The current sign-in sends the launcher's sign-in
    /// ([`launcher_sign_in`]).
    signing_in_launcher: bool,
    /// VERA: the match this game watches, from its `watch_started` until it
    /// leaves with `unwatch`.
    watching: Option<Watching>,
    /// The match a launcher's watcher follows (docs/en/spawn.md "Watching"):
    /// its bearer only polls for `watch_renewed` and `watch_kicked`, and this
    /// service sends no command, report, finish or leave.
    spawned_watch: Option<String>,
    /// True once this service was configured as a launcher-spawned watcher,
    /// kept even after `clear_watching()` so exit cleanup never sends `leave`.
    was_spawned_watch: bool,
    /// Deferred `(notice_key, chat_line)` set when `watch_kicked` arrives while
    /// watching in-game so `live_service::poll` exits back to the lobby after
    /// restoring `LiveService` into `WolVisit`.
    watch_kicked_notice: Option<(&'static str, String)>,
    /// Timestamps of recent outgoing `watch_chat` commands within the local
    /// sliding burst window (`WATCH_CHAT_BURST_MAX` per `WATCH_CHAT_BURST_WINDOW`).
    watch_chat_times: VecDeque<Instant>,
}

/// VERA: a match this game watches (docs/en/lobby-protocol.md "Watching"). It
/// plays no part in it: it renews its grant with `renew_watch`, sends no
/// `finish`, and leaves with `unwatch`.
pub struct Watching {
    pub match_id: String,
    /// The start `watch_started` described, until the match's map is here
    /// and the relay is asked to let this game in.
    pub start: Option<WatchStart>,
}

pub struct WatchStart {
    pub version: String,
    pub rules_digest: String,
    pub host_name: String,
    pub users: Vec<(String, u32)>,
    pub seed: u32,
    pub address: SocketAddr,
    pub grant: DecodedRelayGrant,
    /// The timing every player's game agreed (`timing_confirmed`).
    pub pings: Vec<i32>,
    pub terms: WolStartTerms,
}

impl Drop for LiveService {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
    }
}

impl std::fmt::Debug for LiveService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveService")
            .field("revision", &self.revision)
            .field("pending_start", &self.pending.is_some())
            .finish_non_exhaustive()
    }
}

/// One idempotent command, sent again under its request ID until it is
/// acknowledged. Every retry carries the payload first sent: the lobby
/// replays a committed request ID and refuses one reused with another payload
/// (docs/en/lobby-protocol.md `POST /v1/commands`).
pub struct RetryingCommand {
    pub request_id: u64,
    pub operation: &'static str,
    pub payload: Value,
    pub next_attempt: Instant,
    pub failures: u8,
}

impl RetryingCommand {
    pub fn failed(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        self.next_attempt = now + Duration::from_secs((1u64 << self.failures.min(5)).min(30));
    }

    /// The command to send again, once its retry is due.
    pub fn take_due(&mut self, now: Instant) -> Option<(u64, &'static str, Value)> {
        if now < self.next_attempt {
            return None;
        }
        self.next_attempt = now + RELAY_TIMEOUT;
        Some((self.request_id, self.operation, self.payload.clone()))
    }
}

/// What this game agreed with its room's host, and its requests the host has
/// yet to answer. A new room, the room's `channel_left` and a host handover
/// each start it afresh.
#[derive(Default)]
pub struct RoomAgreement {
    /// Latest lobby options event, including its revision and official rules pin.
    pub accepted_event: Option<Value>,
    /// The latest ordinary host publication. A legacy refusal may only change
    /// the editable room while this exact snapshot is still current.
    pub published_options: Option<RetryingCommand>,
    /// The latest `ready` request and the options revision it answered.
    pub last_ready_request: Option<(u64, u64)>,
    pub pending_choices: Option<PendingChoices>,
}

impl RoomAgreement {
    pub fn accepted_options(&self) -> Option<&Value> {
        self.accepted_event.as_ref()?.get("options")
    }

    /// This game is done with the room before its `channel_left`: its
    /// publication and choices wait for no answer. The accepted options
    /// stay, so a late options echo still compares with them.
    pub fn stop_waiting(&mut self) {
        self.published_options = None;
        self.pending_choices = None;
    }

    /// The choices request the host did not answer in time, which then waits
    /// no longer.
    pub fn choices_unanswered(&mut self, now: Instant) -> bool {
        self.pending_choices
            .take_if(|choices| now >= choices.deadline)
            .is_some()
    }
}

/// The expected echo of one outgoing local choice, retained across earlier
/// full-options updates until the host accepts it, its request fails or this
/// game is done with the room.
pub struct PendingChoices {
    pub request_id: u64,
    pub expected_human: Value,
    /// The same row with a Random country: the host's answer when one of
    /// VERA's room bans takes the asked country.
    pub expected_random: Value,
    pub deadline: Instant,
}

impl PendingChoices {
    pub fn answered_by(&self, accepted: &Value) -> bool {
        accepted_choices_match(accepted, &self.expected_human)
            || accepted_choices_match(accepted, &self.expected_random)
    }
}

/// One outgoing Start transaction. Its frozen request is not editable setup
/// state: a changed publication cancels it, and every acknowledgement is tied
/// to its committed server revision before the request can leave this owner.
pub struct StartPreparation {
    pub users: Vec<String>,
    pub options: Value,
    pub revision: Option<u64>,
    pub publication_request: Option<u64>,
    pub submitted_request: Option<u64>,
    pub deadline: Instant,
}

impl StartPreparation {
    /// VERA: the lobby's `start` takes the room's humans in the options'
    /// order, while native API+0x48 sends its caller's order: Quick Match's
    /// is reverse channel order (`0x0077EA53..0x0077EB72`). The same names
    /// in another order go in the humans' order; any other list stays as it
    /// is and never becomes ready.
    pub fn users_in_human_order(session: &MatchSession, users: Vec<String>) -> Vec<String> {
        let Some(launch) = session.network_setup() else {
            return users;
        };
        let humans: Vec<String> = launch
            .humans
            .iter()
            .map(|human| human.name.clone())
            .collect();
        let mut requested = users.clone();
        let mut expected = humans.clone();
        requested.sort();
        expected.sort();
        if requested == expected { humans } else { users }
    }

    pub fn accept_options(&mut self, revision: u64, options: &Value) -> bool {
        if &self.options != options {
            return false;
        }
        self.revision = Some(revision);
        true
    }

    /// Every guest accepted this revision and every player holds its map.
    /// The host's own acceptance is its `ready` with each options revision
    /// (`publish_options_agreement`), not its local flag: a Quick Match
    /// host's flag falls with the matchbot's options (the material change
    /// `0x005E3AB0` consumes), and its start (`0x0077EA53`) never reads it.
    pub fn ready(&self, session: &MatchSession, revision: u64) -> bool {
        self.revision == Some(revision)
            && session.network_setup().is_some_and(|launch| {
                launch
                    .humans
                    .iter()
                    .map(|human| &human.name)
                    .eq(self.users.iter())
                    && (0..launch.humans.len()).all(|index| {
                        (index == launch.local_player_index || session.network_player_ready(index))
                            && session.network_map_status(index) == Some(1)
                    })
            })
    }
}

// A busy room cannot queue minutes of model calls: a line that finds this
// many waiting stays untranslated. An unavailable translator pauses them.
const MAX_PENDING_TRANSLATIONS: usize = 4;
const TRANSLATION_PAUSE: Duration = Duration::from_secs(60);

/// Received chat lines waiting for `POST /v1/translate`, by request id: where
/// each one shows, its text and the language it was asked for.
#[derive(Default)]
pub struct Translations {
    next: u64,
    pending: BTreeMap<u64, (TranslatedLine, String, ChatLanguage)>,
    paused_until: Option<Instant>,
}

impl Translations {
    pub fn request(
        &mut self,
        requests: &Sender<http::Request>,
        text: &[u16],
        target: ChatLanguage,
        line: TranslatedLine,
        now: Instant,
    ) {
        let text = String::from_utf16_lossy(text);
        if self.pending.len() >= MAX_PENDING_TRANSLATIONS
            || self.paused_until.is_some_and(|until| now < until)
            || text.len() > CHAT_LIMIT_BYTES
        {
            return;
        }
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        let request = http::Request::Translate {
            id,
            text: text.clone(),
            target: target.tag(),
        };
        if requests.send(request).is_ok() {
            self.pending.insert(id, (line, text, target));
        }
    }

    pub fn reply(
        &mut self,
        id: u64,
        outcome: Result<ChatReply, http::TranslateFailure>,
        now: Instant,
    ) -> Option<(TranslatedLine, ChatLanguage, ChatReply)> {
        let (line, original, target) = self.pending.remove(&id)?;
        match outcome {
            Ok(reply) if only_repeats(&original, without_note(&reply.text)) => None,
            Ok(reply) => Some((line, target, reply)),
            Err(failure) => {
                if failure == http::TranslateFailure::Unavailable {
                    self.paused_until = Some(now + TRANSLATION_PAUSE);
                }
                None
            }
        }
    }
}

pub enum PendingRelayAck {
    Ready { match_id: String },
    Resume { match_id: String, pings: Vec<i32> },
}

pub struct PendingStart {
    pub(crate) match_id: String,
    pub(crate) host_name: String,
    pub(crate) transport: Option<LanUdpTransport>,
    pub(crate) deadline: Instant,
    pub(crate) relay_acknowledged: bool,
    /// The lobby took this game's `relay_ready`: from then on the start
    /// waits on the other players' games.
    pub(crate) relay_reported: bool,
    pub(crate) probes_started: bool,
    pub(crate) latencies_reported: bool,
    /// The lobby confirmed the timing, so for it the match has begun.
    pub(crate) began: bool,
    /// A returning player: the match started without this process, so its
    /// barriers are over and these are the timing it agreed.
    pub(crate) resume_pings: Option<Vec<i32>>,
    /// The unanswered `relay_ready` or `latency_ready`, resent within the
    /// start window when the lobby answers 429, 5xx or nothing.
    pub(crate) report: Option<RetryingCommand>,
}

#[cfg(all(test, tests_app_services))]
mod completion_tests;
