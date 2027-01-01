//! Blocking HTTPS is confined to this worker. Session bearer tokens never
//! enter Debug output, file storage, error strings, or the gameplay client state
//! ([`session_id`] does).

use crate::util::time::{Duration, Instant};
use base64::Engine;
use std::collections::VecDeque;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use std::io::Read;
use std::path::PathBuf;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::wire::EventBatch;
use super::wire::{ChannelList, Envelope, MatchList, Session};
use crate::ui::chat_translation::{ChatLanguage, ChatReply};
use serde_json::Value;
use serde_json::json;

pub enum MapIo {
    OfficialRulesPack {
        pin: Box<crate::rules::room_inis::OfficialRuleset>,
        mode: String,
        directory: Option<PathBuf>,
        /// None looks up the cache. Some verifies a completed Cloudflare download.
        downloaded: Option<Vec<u8>>,
    },
    ReadMapUpload {
        source: crate::map::source::TransferMapSource,
        digest: String,
        total: usize,
    },
    OfficialRulesChunk {
        version: String,
        digest: String,
        offset: usize,
    },
    MapChunk {
        resource: crate::map::source::TransferResource,
        seed_digest: String,
        digest: String,
        offset: usize,
        /// A watcher's download names the match it watches
        /// (docs/en/lobby-protocol.md "Watching").
        match_id: Option<String>,
    },
    UploadMapChunk {
        resource: crate::map::source::TransferResource,
        id: u64,
        digest: String,
        total: usize,
        offset: usize,
        bytes: Vec<u8>,
    },
    CachedMap {
        resource: crate::map::source::TransferResource,
        directory: PathBuf,
        digest: String,
        total: usize,
    },
    InstallMap {
        resource: crate::map::source::TransferResource,
        directory: PathBuf,
        digest: String,
        total: usize,
        bytes: Vec<u8>,
    },
}

pub enum Request {
    Map {
        transfer: u64,
        active: std::sync::Weak<()>,
        io: MapIo,
        completed: Sender<Request>,
    },
    MapFinished(map_io::Finished),
    OpenSession {
        attempt: u64,
        nickname: String,
        credential: Credential,
        /// What this game changes from the original game, the `Vera-Changes`
        /// sign-in header (`agreement::changes_header`).
        changes: String,
    },
    /// An `/v1/accounts/` request, answered by [`Response::AccountAnswered`]
    /// with the same `attempt`.
    Account {
        attempt: u64,
        request: crate::ui::wol_account::AccountRequest,
    },
    /// `/v1/accounts/forget`: the lobby drops this computer's remembered
    /// sign-in. Nothing answers.
    ForgetSignIn {
        name: String,
        sign_in_token: String,
    },
    /// The shell gave up on an unanswering lobby outside a match: stop
    /// polling and log this bearer out at the next sign-in.
    Abandon,
    /// The match the live service now holds (`LiveService::hold_match`), or
    /// none.
    HoldMatch(Option<String>),
    /// An external launch's bearer for its match API (docs/en/spawn.md), in
    /// place of `/v1/sessions`. Polling starts with the first event.
    AdoptSession {
        token: String,
        /// `[Relay] Cursor` (docs/en/spawn.md "Online rooms"): where the
        /// launcher's reading of the session's events ended. A new launch
        /// reads the events after it, so history the lobby dropped before the
        /// launch never fails its reads.
        cursor: u64,
        /// A returning player's match and the end of its event history; the
        /// `timing_confirmed` before it belongs to the process that left.
        resume: Option<(String, u64)>,
        /// A watcher's bearer (docs/en/spawn.md "Watching"): the watched match ID
        /// when watching (`Some(match_id)`), polling for renewals/removals/chat
        /// and sending only `watch_chat`.
        watch: Option<String>,
    },
    /// Stop further `/v1/events` watch polling after the watcher was removed
    /// (`watch_kicked`).
    StopWatch,
    /// One `/v1/events` poll under a watcher's adopted bearer, which the
    /// game service answers with `watch_renewed`.
    PollEvents,
    Channels(u32),
    /// `GET /v1/matches`, answered by [`Response::Matches`].
    Matches {
        refused_options: Option<u64>,
    },
    Command {
        id: u64,
        operation: &'static str,
        payload: Value,
    },
    /// `POST /v1/translate`, answered by [`Response::Translated`].
    Translate {
        id: u64,
        text: String,
        target: &'static str,
    },
}

/// How a sign-in proves its name (docs/en/lobby-protocol.md "Accounts"). It
/// holds a password or a remembered sign-in, so it has no Debug.
pub enum Credential {
    /// No password: a guest, or `name_claimed` for an account's name.
    Guest,
    /// A name assigned by Play as Guest, which may be replaced on a collision.
    GeneratedGuest,
    /// The typed password; `remember` asks for a `sign_in_token`.
    Password { password: String, remember: bool },
    /// The `sign_in_token` this computer remembers for the name.
    Remembered(String),
}

/// The `/v1/sessions` body: a password or a remembered sign-in, never both.
fn session_body(nickname: &str, credential: &Credential) -> Value {
    let mut body = json!({"nickname": nickname, "protocol": 4});
    match credential {
        Credential::Guest | Credential::GeneratedGuest => {}
        Credential::Password { password, remember } => {
            body["password"] = json!(password);
            body["remember"] = json!(remember);
        }
        Credential::Remembered(token) => body["sign_in_token"] = json!(token),
    }
    body
}

/// An account request's path and body.
fn account_call(request: &crate::ui::wol_account::AccountRequest) -> (&'static str, Value) {
    use crate::ui::wol_account::AccountRequest;
    match request {
        AccountRequest::Register {
            name,
            email,
            password,
        } => (
            "/v1/accounts/register",
            json!({"name": name, "email": email, "password": password}),
        ),
        AccountRequest::Verify { name, code } => {
            ("/v1/accounts/verify", json!({"name": name, "code": code}))
        }
        AccountRequest::Forgot { name } => ("/v1/accounts/forgot", json!({"name": name})),
        AccountRequest::Reset {
            name,
            code,
            password,
        } => (
            "/v1/accounts/reset",
            json!({"name": name, "code": code, "password": password}),
        ),
        AccountRequest::Delete {
            identifier,
            password,
        } => {
            let key = if identifier.contains('@') {
                "email"
            } else {
                "name"
            };
            (
                "/v1/accounts/delete",
                json!({(key): identifier, "password": password}),
            )
        }
    }
}

fn account_result(
    request: &super::AccountRequest,
    response: Result<Value, RequestFailure>,
) -> Result<super::AccountSuccess, String> {
    use crate::ui::wol_account::valid_name;
    let super::AccountRequest::Delete { identifier, .. } = request else {
        return response
            .map(|_| super::AccountSuccess::Accepted)
            .map_err(sign_in_refusal);
    };
    let by_name = valid_name(identifier);
    let reply = response.map_err(|failure| match failure {
        RequestFailure::Account {
            status: 400,
            invalid_request: true,
            ..
        } if !by_name => crate::i18n::tr("VERA:DeleteUseUsername"),
        other => sign_in_refusal(other),
    })?;
    // Older lobbies accept only usernames and return {}. Never infer a username
    // from an email, or clear another sign-in on a malformed reply.
    let canonical = reply["name"]
        .as_str()
        .filter(|name| valid_name(name) && (!by_name || name.eq_ignore_ascii_case(identifier)))
        .or_else(|| {
            (by_name && reply.as_object().is_some_and(|o| o.is_empty())).then_some(identifier)
        });
    canonical
        .map(|name| super::AccountSuccess::Deleted(name.to_owned()))
        .ok_or_else(|| crate::i18n::tr("VERA:DeleteNameUnavailable"))
}

impl Request {
    /// The periodic requests a waiting copy already covers: the 10 s retry
    /// of a player's `renew_relay` and a watcher's `renew_watch`, and the
    /// lobby's lists, asked for every few seconds.
    fn repeats(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Channels(kind), Self::Channels(other)) => kind == other,
            (
                Self::Matches {
                    refused_options: None,
                },
                Self::Matches {
                    refused_options: None,
                },
            ) => true,
            (
                Self::Command {
                    operation, payload, ..
                },
                Self::Command {
                    operation: other_operation,
                    payload: other_payload,
                    ..
                },
            ) => {
                matches!(*operation, "renew_relay" | "renew_watch")
                    && operation == other_operation
                    && payload == other_payload
            }
            _ => false,
        }
    }

    /// The room's settings and the answers to them, each whole: a newer one
    /// makes a copy still waiting stale.
    fn supersedes(&self, waiting: &Self) -> bool {
        match (self, waiting) {
            (
                Self::Command { operation, .. },
                Self::Command {
                    operation: waiting_operation,
                    ..
                },
            ) => {
                matches!(*operation, "options" | "map_status" | "ready")
                    && operation == waiting_operation
            }
            _ => false,
        }
    }
}

/// Queues what arrived during the last request behind `queued`, without a
/// periodic request that `current` or a queued one repeats. A failing command
/// takes about 24 s, so copies would otherwise pile up ahead of Ready, Start
/// and chat for as long as the lobby is unreachable. The room's settings and
/// the answers to them go out newest only: a host dragging a slider would
/// otherwise queue a send, and every player two answers, for each step.
fn queue_arrivals(
    input: &Receiver<Request>,
    current: Option<&Request>,
    queued: &mut VecDeque<Request>,
) {
    while let Ok(request) = input.try_recv() {
        if !current
            .into_iter()
            .chain(queued.iter())
            .any(|waiting| waiting.repeats(&request))
        {
            queued.retain(|waiting| !request.supersedes(waiting));
            queued.push_back(request);
        }
    }
}

pub enum Response {
    OfficialRulesPack {
        transfer: u64,
        pin: Box<crate::rules::room_inis::OfficialRuleset>,
        mode: String,
        pack: anyhow::Result<Option<crate::rules::room_inis::RoomIniPack>>,
    },
    MapUploadPrepared {
        transfer: u64,
        bytes: Vec<u8>,
    },
    MapChunk {
        transfer: u64,
        digest: String,
        total: usize,
        offset: usize,
        bytes: Vec<u8>,
        complete: bool,
    },
    MapUploaded {
        transfer: u64,
        completed: usize,
    },
    CachedMap {
        transfer: u64,
        loaded: Option<crate::map::source::LoadedTransferAsset>,
    },
    MapInstalled {
        transfer: u64,
        loaded: crate::map::source::LoadedTransferAsset,
    },
    MapFailure {
        transfer: u64,
        retryable: bool,
    },
    MapPending {
        transfer: u64,
    },
    Authenticated {
        attempt: u64,
        generated_guest: bool,
        player_id: String,
        /// This session's [`session_id`].
        session_id: String,
        nickname: String,
        motd: Option<String>,
        /// A password sign-in with `remember`: what signs this computer in
        /// next time.
        sign_in_token: Option<String>,
        /// The lobby offers `visit_lobby`.
        lobby_visits: bool,
        /// The lobby offers `campaign_rooms`.
        campaign_rooms: bool,
        official_rulesets: bool,
        /// The lobby offers `auto_ready_option`.
        auto_ready_option: bool,
        /// The lobby offers `computer_takeover`.
        computer_takeover: bool,
        /// The lobby offers `chat_box`.
        chat_box: bool,
        /// The lobby offers `start_prompt`.
        start_prompt: bool,
        /// The lobby offers `match_exit`.
        match_exit: bool,
    },
    LoginFailed {
        attempt: u64,
        code: u32,
    },
    /// HTTP 426 to a sign-in: the lobby no longer admits this version.
    /// `message` is the lobby's own reason when it gave a plain one.
    UpgradeRequired {
        attempt: u64,
        message: Option<String>,
    },
    /// HTTP 426 to a signed-in request: the lobby was upgraded during this
    /// session. Only the refused request failed.
    Outdated {
        message: Option<String>,
    },
    Channels(ChannelList),
    /// The running matches, or `None` from a lobby from before watching,
    /// which answers 404.
    Matches {
        list: Option<MatchList>,
        refused_options: Option<u64>,
    },
    Event(Envelope),
    CommandCompleted {
        id: u64,
        operation: &'static str,
    },
    CommandFailed {
        id: u64,
        operation: &'static str,
        failure: CommandFailure,
    },
    /// A notice for the lobby's chat, by its `VERA:` label.
    Failure(&'static str),
    /// An ordinary watch-list refresh failed; the shell retains its last rows.
    WatchListFailed,
    Offline,
    /// The first event poll of an outage failed; polling keeps retrying.
    LobbyUnreachable,
    /// An event poll succeeded again after `LobbyUnreachable`.
    LobbyReachable,
    /// About a minute of failed polls outside a match: polling stopped.
    LobbyLost,
    /// The lobby refused a sign-in for a reason of its own (maintenance,
    /// full, busy, or the name's account): the text to show.
    SignInRefused {
        attempt: u64,
        message: String,
        /// 403 `wrong_password` or 404 `no_account`: the password or
        /// remembered sign-in signs in to no account.
        bad_credential: bool,
    },
    /// The answer to a [`Request::Account`], or the message to show.
    AccountAnswered {
        attempt: u64,
        answer: Result<super::AccountSuccess, String>,
    },
    StartRejected {
        id: u64,
        /// 429, 5xx or no answer: the lobby, not the setup, refused it.
        retryable: bool,
    },
    Translated {
        id: u64,
        outcome: Result<ChatReply, TranslateFailure>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslateFailure {
    /// No translator, model failure, budget or limit: try again later.
    Unavailable,
    /// The lobby refused this line or language (400).
    Unsupported,
}

const MAX_BODY_BYTES: u64 = 1024 * 1024;
pub(super) use crate::app::lobby_http::USER_AGENT;
// The server retains1024 events and returns at most256 at a time. Permit
// concurrent arrivals too, but never release cleanup on a partial history.
const MAX_CLEANUP_DRAIN_BATCHES: usize = 8;
// After `timing_confirmed` a spawned match polls at a short interval so host
// spectator offers and watcher kicks arrive promptly alongside relay renewals.
const SPAWNED_MATCH_POLL: Duration = Duration::from_secs(5);
// About three lines of the 0xD0 box body, which also holds the download link.
const MAX_UPGRADE_MESSAGE_CHARS: usize = 160;
// The failed polls, 2+4+8+16+30 s apart, after which a player outside a
// match is told the lobby connection was lost: about a minute.
const LOBBY_LOST_POLLS: u8 = 6;

/// What a game says about itself when it signs in, over either transport
/// (docs/en/lobby-protocol.md "Sign-in headers"). It names its version here
/// too, since a browser cannot set the User-Agent released games name it in.
/// The browser's gateway forwards only the headers it lists
/// (tools/wasm/gateway/server.mjs).
fn sign_in_headers(build_version: &str, changes: &str) -> [(&'static str, String); 10] {
    [
        (
            "Vera-Version",
            crate::app::lobby_http::CLIENT_VERSION.to_owned(),
        ),
        ("Vera-Build", build_version.to_owned()),
        // Both transports carry the signed roster in every relay CONFIRM.
        ("Vera-Relay-Federation", "1".to_owned()),
        ("Vera-Quick-Match", "1".to_owned()),
        ("Vera-Host-Handover", "1".to_owned()),
        ("Vera-Watch-AI", "1".to_owned()),
        ("Vera-All-Games", "1".to_owned()),
        ("Vera-Password-Watch", "1".to_owned()),
        ("Vera-Language", crate::i18n::selected_language()),
        ("Vera-Changes", changes.to_owned()),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum RequestFailure {
    Status(u16),
    /// A session nickname is in use (409), or belongs to an account
    /// (403, with its localized message). Neither error created a session.
    SessionNameInUse,
    SessionNameClaimed(String),
    LostCursor,
    ChannelRejected {
        status: u16,
        code: u32,
    },
    AlreadyFinished,
    /// 409 `match_active`: the lobby refuses a command this player's own
    /// running match blocks (docs/en/lobby-protocol.md "Watching").
    MatchActive,
    /// 400 `invalid_options` can also mean the selected mode is unavailable.
    InvalidOptions(Option<&'static str>),
    /// 409 `stale_revision` ([`CommandFailure::StaleRevision`]).
    StaleRevision,
    /// 426 `upgrade_required` (docs/en/lobby-protocol.md), with the lobby's
    /// message when it is one short line of plain text.
    UpgradeRequired(Option<String>),
    /// 503 `maintenance`: the operator closed sign-ins, with the same kind
    /// of message.
    Maintenance(Option<String>),
    /// 503 `service_full` or `network_full`: the lobby has no room for this
    /// sign-in, with the same kind of message.
    Full(Option<String>),
    /// A refusal about an account (docs/en/lobby-protocol.md "Accounts"): a
    /// sign-in's `name_claimed`, `wrong_password`, `no_account` or
    /// `account_locked`, or any refusal of an `/v1/accounts/` request, with
    /// the message to show.
    Account {
        status: u16,
        /// `wrong_password` or `no_account`: the credential signs in to no
        /// account.
        bad_credential: bool,
        invalid_request: bool,
        message: String,
    },
}

/// What the shell hears when a sign-in gets no session. A 409 is the name
/// in use (0x8004_0064, TXT_LOGIN_USED); code 0 is no usable answer,
/// including a 401 or 403 without the lobby's code.
fn sign_in_failure(attempt: u64, failure: RequestFailure) -> Response {
    match failure {
        RequestFailure::SessionNameInUse | RequestFailure::Status(409) => Response::LoginFailed {
            attempt,
            code: 0x8004_0064,
        },
        RequestFailure::UpgradeRequired(message) => Response::UpgradeRequired { attempt, message },
        error @ (RequestFailure::SessionNameClaimed(_)
        | RequestFailure::Maintenance(_)
        | RequestFailure::Full(_)
        | RequestFailure::Account { .. }
        | RequestFailure::Status(429)) => {
            let bad_credential = matches!(
                error,
                RequestFailure::Account {
                    bad_credential: true,
                    ..
                }
            );
            Response::SignInRefused {
                attempt,
                message: sign_in_refusal(error),
                bad_credential,
            }
        }
        _ => Response::LoginFailed { attempt, code: 0 },
    }
}

/// What a lobby refusal of a sign-in tells the player: its own plain
/// message when it gave one.
fn sign_in_refusal(failure: RequestFailure) -> String {
    match failure {
        RequestFailure::Maintenance(message) => {
            message.unwrap_or_else(|| crate::i18n::tr("VERA:OnlineMaintenance"))
        }
        RequestFailure::Full(message) => {
            message.unwrap_or_else(|| crate::i18n::tr("VERA:OnlineFull"))
        }
        RequestFailure::SessionNameClaimed(message) | RequestFailure::Account { message, .. } => {
            message
        }
        _ => crate::i18n::tr("VERA:OnlineBusy"),
    }
}

/// The lobby's `error.message` when it is one short line of plain text: in
/// the language in use when the lobby said it as phrases that VERA's language
/// files hold.
fn plain_message(value: Option<&Value>) -> Option<String> {
    let error = &value?["error"];
    let said = serde_json::from_value::<Vec<crate::app::shell_wol::lobby_phrases::Phrase>>(
        error["phrases"].clone(),
    )
    .ok()
    .and_then(|phrases| crate::app::shell_wol::lobby_phrases::localized(&phrases));
    said.as_deref()
        .or_else(|| error["message"].as_str())
        .map(str::trim)
        .filter(|message| {
            !message.is_empty()
                && message.chars().count() <= MAX_UPGRADE_MESSAGE_CHARS
                && !message.chars().any(char::is_control)
        })
        .map(str::to_owned)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandFailure {
    Retryable,
    /// 429 `rate_limited` on a user-triggered command that surfaces feedback
    /// directly instead of silently retrying (e.g., `watch_chat`).
    RateLimited,
    Rejected(u32),
    AlreadyFinished,
    /// 400 `invalid_options`: the lobby cannot take the room's options, as
    /// one from before a field they carry (`launch.options.teams`) does.
    InvalidOptions,
    /// A mode or matchmaking rule, independent of support for optional fields.
    RoomRestriction(&'static str),
    /// 409 `stale_revision`: the room has moved on from the settings a
    /// `ready`, `map_status` or `start` was for (they changed, or a player
    /// came or went), or has none yet.
    StaleRevision,
}

impl CommandFailure {
    pub fn wol_code(self) -> u32 {
        match self {
            Self::Rejected(code) => code,
            _ => 0x8000_4005,
        }
    }
}

impl RequestFailure {
    fn response(status: u16, bytes: &[u8]) -> Self {
        let value = serde_json::from_slice::<Value>(bytes).ok();
        let code = value
            .as_ref()
            .and_then(|value| value["error"]["code"].as_str());
        match code {
            Some("invalid_cursor" | "history_expired") if status == 409 => Self::LostCursor,
            Some("room_password") if status == 403 => Self::ChannelRejected {
                status,
                code: 0x8004_0071,
            },
            // The host kicked this player from the room within five minutes.
            Some("room_kept_out") if status == 403 => Self::ChannelRejected {
                status,
                code: crate::app::services_protocol::KEPT_OUT_JOIN_ERROR,
            },
            Some("room_full") if status == 409 => Self::ChannelRejected {
                status,
                code: 0x8004_006E,
            },
            Some("name_unavailable") if status == 409 => Self::ChannelRejected {
                status,
                code: crate::app::services_protocol::ROOM_NAME_TAKEN,
            },
            Some("room_unavailable") if status == 409 => Self::ChannelRejected {
                status,
                code: 0x8004_0070,
            },
            Some("unknown_match") if status == 409 => Self::AlreadyFinished,
            Some("match_active") if status == 409 => Self::MatchActive,
            // A `watch` of a match with all its watchers
            // (docs/en/lobby-protocol.md "Watching").
            Some("watchers_full") if status == 409 => Self::ChannelRejected {
                status,
                code: crate::app::services_protocol::WATCHERS_FULL,
            },
            Some("watch_kicked") if status == 403 => Self::ChannelRejected {
                status,
                code: crate::app::services_protocol::WATCH_KICKED,
            },
            Some("watch_banned") if status == 403 => Self::ChannelRejected {
                status,
                code: crate::app::services_protocol::WATCH_BANNED,
            },
            Some("invalid_options") if status == 400 => {
                // The lobby uses one code for schema and policy refusals. Only
                // the generic response calls for older-lobby compatibility.
                const RESTRICTIONS: [&str; 4] = [
                    "This game mode has no published online rules.",
                    "The selected game mode does not match the official rules.",
                    "Quick Match plays the original game.",
                    "The matchmaker selects the game mode.",
                ];
                match value.as_ref().and_then(|v| v["error"]["message"].as_str()) {
                    None | Some("Invalid game settings.") => Self::InvalidOptions(None),
                    Some(message) => match RESTRICTIONS.into_iter().find(|&text| text == message) {
                        Some(reason) => Self::InvalidOptions(Some(reason)),
                        // Keep the settings, but never echo arbitrary server text.
                        None => Self::Status(status),
                    },
                }
            }
            Some("stale_revision") if status == 409 => Self::StaleRevision,
            Some("maintenance") if status == 503 => {
                Self::Maintenance(plain_message(value.as_ref()))
            }
            Some("service_full" | "network_full") if status == 503 => {
                Self::Full(plain_message(value.as_ref()))
            }
            Some(code @ ("name_claimed" | "wrong_password")) if status == 403 => {
                Self::account(status, Some(code), value.as_ref())
            }
            Some(code @ "no_account") if status == 404 => {
                Self::account(status, Some(code), value.as_ref())
            }
            Some(code @ "account_locked") if status == 429 => {
                Self::account(status, Some(code), value.as_ref())
            }
            _ if status == 426 => Self::UpgradeRequired(plain_message(value.as_ref())),
            _ => Self::Status(status),
        }
    }

    /// An answer to `path`: an `/v1/accounts/` request's refusals all
    /// carry their message, since `name_unavailable` there names an account,
    /// and so do a sign-in's wrong passwords from one network and its
    /// accounts being unavailable. A sign-in's `name_unavailable` is a name
    /// already online or reserved, while `name_claimed` is an account's name.
    /// Only these two replies let the game draw another guest name. A 401 on any path is the
    /// bearer the lobby no longer knows (`session_failed`).
    fn answer(path: &str, status: u16, bytes: &[u8]) -> Self {
        if status == 401 {
            return Self::Status(401);
        }
        let value = serde_json::from_slice::<Value>(bytes).ok();
        let code = value
            .as_ref()
            .and_then(|value| value["error"]["code"].as_str());
        if path == "/v1/sessions" {
            match (status, code) {
                (409, Some("name_unavailable")) => return Self::SessionNameInUse,
                (403, Some("name_claimed")) => {
                    let message = plain_message(value.as_ref())
                        .unwrap_or_else(|| crate::i18n::tr("VERA:NameHasAccount"));
                    return Self::SessionNameClaimed(message);
                }
                _ => {}
            }
        }
        let sign_in = path == "/v1/sessions"
            && matches!(
                (status, code),
                (429, Some("rate_limited")) | (503, Some("accounts_unavailable"))
            );
        if !path.starts_with("/v1/accounts/") && !sign_in {
            return Self::response(status, bytes);
        }
        Self::account(status, code, value.as_ref())
    }

    /// An account refusal with the lobby's plain message, or VERA's for its
    /// code.
    fn account(status: u16, code: Option<&str>, value: Option<&Value>) -> Self {
        let message = plain_message(value).unwrap_or_else(|| {
            crate::i18n::tr(match code {
                Some("name_claimed") => "VERA:NameHasAccount",
                Some("wrong_password") => "VERA:WrongPassword",
                Some("no_account") => "VERA:NoSuchAccount",
                Some("account_locked") => "VERA:AccountLocked",
                _ if status == 429 => "VERA:TooManyTries",
                _ if status == 0 || status >= 500 => "VERA:OnlineBusy",
                _ => "VERA:OnlineRefusedEntry",
            })
        });
        Self::Account {
            status,
            bad_credential: matches!(code, Some("wrong_password" | "no_account")),
            invalid_request: code == Some("invalid_request"),
            message,
        }
    }

    fn command_failure(&self, operation: &str) -> CommandFailure {
        match self {
            Self::AlreadyFinished if operation == "finish" => CommandFailure::AlreadyFinished,
            // `watch` or `watch_chat` for a match that ended or cannot be watched.
            Self::AlreadyFinished if matches!(operation, "watch" | "watch_chat") => {
                CommandFailure::Rejected(crate::app::services_protocol::WATCH_UNKNOWN_MATCH)
            }
            // Only a refused `watch` says why; other commands get the plain
            // refusal below.
            Self::MatchActive if operation == "watch" => {
                CommandFailure::Rejected(crate::app::services_protocol::WATCH_MATCH_ACTIVE)
            }
            Self::ChannelRejected { code, .. } => CommandFailure::Rejected(*code),
            Self::InvalidOptions(Some(reason)) => CommandFailure::RoomRestriction(reason),
            Self::InvalidOptions(None) => CommandFailure::InvalidOptions,
            Self::StaleRevision => CommandFailure::StaleRevision,
            _ if operation == "watch_chat" && self.status() == 429 => CommandFailure::RateLimited,
            _ if matches!(self.status(), 0 | 429 | 500..=599) => CommandFailure::Retryable,
            _ => CommandFailure::Rejected(0x8000_4005),
        }
    }

    fn status(&self) -> u16 {
        match self {
            Self::Status(status) | Self::ChannelRejected { status, .. } => *status,
            Self::SessionNameClaimed(_) => 403,
            Self::SessionNameInUse
            | Self::LostCursor
            | Self::AlreadyFinished
            | Self::MatchActive
            | Self::StaleRevision => 409,
            Self::InvalidOptions(_) => 400,
            Self::UpgradeRequired(_) => 426,
            Self::Maintenance(_) | Self::Full(_) => 503,
            Self::Account { status, .. } => *status,
        }
    }
}

struct Client {
    stopping: Arc<AtomicBool>,
    build_version: String,
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    agent: ureq::Agent,
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    base: String,
    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    browser: u32,
    token: Option<String>,
    cursor: u64,
    /// The `Vera-Changes` header its sign-ins send, from the last
    /// `Request::OpenSession`.
    changes: String,
    /// The match `/v1/match/resume` recovers after a lost event history or
    /// late word of a leave, and a held bearer's logout finishes first: the
    /// live service's, as `Request::HoldMatch` last named it, or a returning
    /// launcher's from `AdoptSession` until the service holds it.
    active_match: Option<String>,
    /// The bearer came from an external launcher, not `/v1/sessions`.
    spawned: bool,
    /// What starts this worker's command request IDs: empty for its own
    /// session, else one this process drew ([`spawned_request_prefix`]).
    request_prefix: String,
    /// The adopted bearer is a watcher's: no polling of its own and no
    /// commands (except `watch_chat`), only watch event polling.
    watching: bool,
    /// The match ID an adopted watcher follows, used to stop polling when
    /// `watch_kicked` arrives for this match.
    watched_match: Option<String>,
    /// The match service refused a watcher's renewal or kicked this watcher
    /// for good: no more `/v1/events` polls.
    watch_refused: bool,
    /// The lobby stopped answering and the player was told the connection
    /// was lost: no more polls; the next sign-in logs this bearer out first.
    abandoned: bool,
    /// The lobby dropped this session's relay probes (`relay_probes_cleared`,
    /// docs/en/lobby-protocol.md "Relay probes"): its probe scheduler times
    /// the relays again.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    probes_cleared: bool,
}

/// A watcher's renewal poll the match service refused for good: its match
/// ended (409 `unknown_match`), or its bearer acts no more (401, 403). A
/// network failure (status 0), 408, 429 and 5xx are worth another try.
fn watch_renewal_refused(error: &RequestFailure) -> bool {
    let status = error.status();
    (400..500).contains(&status) && !matches!(status, 408 | 429)
}

/// A spawned game's request ID prefix (docs/en/spawn.md "Online rooms"). It
/// shares its launcher's session, whose lobby keeps the last 256 request IDs:
/// one used again for the same command is answered without acting, and for
/// another refused (409 `request_conflict`). Each game numbers its commands
/// from 1, so each process draws its own prefix.
fn spawned_request_prefix() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        // No system randomness: the clock still parts two games, which a
        // launcher starts seconds apart at least.
        use crate::util::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        bytes = (nanos as u64).to_le_bytes();
    }
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("g{hex}-")
}

/// What the lobby knows a session by: its bearer's SHA-256. It opens nothing,
/// and no other player can tell it.
pub fn session_id(token: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(crate::util::sha256::sha256_bytes(token.as_bytes()))
}

fn decode_session(value: Value, requested_nickname: &str) -> Result<Session, RequestFailure> {
    let session: Session = serde_json::from_value(value).map_err(|_| RequestFailure::Status(0))?;
    super::validate_online_identity(&session.player_id, &session.nickname)
        .map_err(|_| RequestFailure::Status(0))?;
    // A successful response may preserve the requested name's casing, but
    // cannot replace the name the player chose. Session credentials
    // remain private; validation errors never contain response field values.
    if !session.nickname.eq_ignore_ascii_case(requested_nickname)
        || session.token.len() != 43
        || !base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(&session.token)
            .is_ok_and(|token| token.len() == 32)
    {
        return Err(RequestFailure::Status(0));
    }
    Ok(session)
}

/// A translation job: its id, the bearer it runs under, the text and the
/// target language.
type TranslateJob = (u64, String, String, &'static str);

impl Client {
    /// A client on its transport before any sign-in.
    fn new(
        stopping: Arc<AtomicBool>,
        build_version: String,
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        agent: ureq::Agent,
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        base: String,
        #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
        browser: u32,
    ) -> Self {
        Self {
            stopping,
            build_version,
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            agent,
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            base,
            #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
            browser,
            token: None,
            cursor: 0,
            changes: String::new(),
            active_match: None,
            spawned: false,
            request_prefix: String::new(),
            watching: false,
            watched_match: None,
            watch_refused: false,
            abandoned: false,
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            probes_cleared: false,
        }
    }

    /// A client on the same transport with no session of its own: a derived
    /// `Clone` would copy the live bearer.
    fn sibling(&self) -> Self {
        Self::new(
            Arc::clone(&self.stopping),
            self.build_version.clone(),
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            self.agent.clone(),
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            self.base.clone(),
            #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
            self.browser,
        )
    }

    fn adopt_session(
        &mut self,
        token: String,
        cursor: u64,
        resume: Option<(String, u64)>,
        watch: Option<String>,
    ) {
        self.token = Some(token);
        let (active_match, cursor) =
            resume.map_or((None, cursor), |(id, cursor)| (Some(id), cursor));
        self.cursor = cursor;
        self.active_match = active_match;
        self.spawned = true;
        self.request_prefix = spawned_request_prefix();
        self.watching = watch.is_some();
        self.watched_match = watch;
    }

    fn accept_match_resume(
        &mut self,
        value: Value,
        output: &Sender<Response>,
    ) -> Result<(), RequestFailure> {
        let match_id = value["match_id"]
            .as_str()
            .ok_or(RequestFailure::Status(0))?;
        let cursor = value["cursor"].as_u64().ok_or(RequestFailure::Status(0))?;
        if self.active_match.as_deref() != Some(match_id) || cursor < self.cursor {
            return Err(RequestFailure::Status(0));
        }
        // The app validates the same grant's exact match/player/crypto binding
        // before it renews its UDP lease; never replace its gameplay session.
        serde_json::from_value::<super::wire::RelayGrant>(value["relay"].clone())
            .map_err(|_| RequestFailure::Status(0))?;
        output
            .send(Response::Event(Envelope {
                sequence: cursor,
                kind: "relay_renewed".to_owned(),
                payload: json!({"match_id":match_id,"relay":value["relay"]}),
            }))
            .map_err(|_| RequestFailure::Status(0))?;
        self.cursor = cursor;
        Ok(())
    }

    /// A stream frame or map upload reply can arrive after a newer batch.
    /// Discard an overtaken cursor and deliver overlapping events once.
    fn overlapping_batch(
        &mut self,
        frame: Value,
        output: &Sender<Response>,
    ) -> Result<(), RequestFailure> {
        if frame["cursor"]
            .as_u64()
            .is_some_and(|cursor| cursor < self.cursor)
        {
            return Ok(());
        }
        self.batch(frame, output)
    }

    fn batch(&mut self, value: Value, output: &Sender<Response>) -> Result<(), RequestFailure> {
        let mut batch: EventBatch =
            serde_json::from_value(value).map_err(|_| RequestFailure::Status(0))?;
        batch.events.retain(|event| event.sequence > self.cursor);
        if batch.cursor < self.cursor
            || batch
                .events
                .iter()
                .any(|event| event.sequence > batch.cursor)
        {
            return Err(RequestFailure::Status(0));
        }
        self.cursor = batch.cursor;
        // A callback can begin a shell slide halfway through a server batch.
        // Each event stays on the same FIFO until the UI may pump messages;
        // emitting one batch would force the consumer to duplicate its tail.
        for event in batch.events {
            // The probe scheduler's alone (relay_probes.rs); a launcher's
            // session the game adopted is the launcher's to probe again.
            if event.kind == "relay_probes_cleared" {
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                {
                    self.probes_cleared = true;
                }
                continue;
            }
            if self.watching
                && event.kind == "watch_kicked"
                && self
                    .watched_match
                    .as_deref()
                    .is_none_or(|watched| event.payload["match_id"].as_str() == Some(watched))
            {
                self.watch_refused = true;
            }
            output
                .send(Response::Event(event))
                .map_err(|_| RequestFailure::Status(0))?;
        }
        Ok(())
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
impl Client {
    /// The bearer a new stream opens with. A spawned match only needs events
    /// during its start barrier, which polls cover, so it opens none.
    fn stream_bearer(&self) -> Option<&str> {
        self.token
            .as_deref()
            .filter(|_| !self.spawned && !self.abandoned)
    }

    fn request(&self, path: &str, body: Option<&Value>) -> Result<Value, RequestFailure> {
        if self.stopping.load(Ordering::Acquire) {
            return Err(RequestFailure::Status(0));
        }
        let url = format!("{}{path}", self.base);
        let response = if let Some(body) = body {
            let mut request = self.agent.post(&url).header("User-Agent", USER_AGENT);
            if path == "/v1/sessions" {
                // The gateway already identifies browser sessions to the lobby.
                request = request.header("Vera-Platform", std::env::consts::OS);
                for (name, value) in sign_in_headers(&self.build_version, &self.changes) {
                    request = request.header(name, value);
                }
            }
            if let Some(token) = &self.token {
                request = request.header("Authorization", format!("Bearer {token}"));
            }
            request.send_json(body)
        } else {
            let mut request = self.agent.get(&url).header("User-Agent", USER_AGENT);
            if let Some(token) = &self.token {
                request = request.header("Authorization", format!("Bearer {token}"));
            }
            request.call()
        };
        let mut response = response.map_err(|_| RequestFailure::Status(0))?;
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(MAX_BODY_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| RequestFailure::Status(0))?;
        if bytes.len() as u64 > MAX_BODY_BYTES {
            return Err(RequestFailure::Status(0));
        }
        if !(200..300).contains(&status) {
            return Err(RequestFailure::answer(path, status, &bytes));
        }
        serde_json::from_slice(&bytes).map_err(|_| RequestFailure::Status(0))
    }
}

fn translation_result(
    result: Result<Value, RequestFailure>,
) -> Result<ChatReply, TranslateFailure> {
    match result {
        Ok(value) => value["text"]
            .as_str()
            .map(|text| ChatReply {
                text: text.to_owned(),
                source: value["source"].as_str().and_then(ChatLanguage::from_tag),
            })
            .ok_or(TranslateFailure::Unavailable),
        Err(RequestFailure::Status(400)) => Err(TranslateFailure::Unsupported),
        Err(_) => Err(TranslateFailure::Unavailable),
    }
}

/// The model takes about a second, so translation has its own thread and
/// polling and commands never wait for it.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn spawn_translator(client: &Client, output: &Sender<Response>) -> Option<Sender<TranslateJob>> {
    let (jobs, input) = std::sync::mpsc::channel::<TranslateJob>();
    let mut translator = client.sibling();
    let output = output.clone();
    std::thread::Builder::new()
        .name("vera-translate".into())
        .spawn(move || {
            for job in input {
                if output.send(translator.translate(job)).is_err() {
                    break;
                }
            }
        })
        .ok()
        .map(|_| jobs)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(super) fn run(
    base: String,
    build_version: String,
    input: Receiver<Request>,
    output: Sender<Response>,
    stopping: Arc<AtomicBool>,
) {
    // Only an external launch's validated loopback origin is plain HTTP.
    let config = ureq::Agent::config_builder()
        .https_only(base.starts_with("https://"))
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(12)))
        .build();
    let client = Client::new(stopping, build_version, config.into(), base);
    let translator = spawn_translator(&client, &output);
    run_loop(client, input, output, translator);
}

// One source for the serial HTTP decisions. Native expands to ordinary blocking
// functions; only the explicitly enabled browser target emits async functions.
// No native executor or second copy of the protocol state is introduced.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
macro_rules! platform_await {
    ($operation:expr) => {
        $operation
    };
}
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
macro_rules! platform_await {
    ($operation:expr) => {
        $operation.await
    };
}

pub mod map_io;

macro_rules! serial_driver {
    ($($asynchronous:tt)?) => {
        impl Client {
    /// Retry only explicit collisions for a name this game assigned. A network
    /// failure could already have created a session under the first name.
    $($asynchronous)? fn open_session(
        &self, attempt: u64, mut nickname: String, credential: &Credential,
        mut superseded: impl FnMut() -> bool,
    ) -> Result<Session, Response> {
        let mut retries_left = 3;
        loop {
            let body = session_body(&nickname, credential);
            let answer = platform_await!(self.request("/v1/sessions", Some(&body)));
            match answer {
                Err(RequestFailure::SessionNameInUse | RequestFailure::SessionNameClaimed(_))
                    if matches!(credential, Credential::GeneratedGuest) => {}
                other => return other.and_then(|value| decode_session(value, &nickname))
                    .map_err(|error| sign_in_failure(attempt, error)),
            }
            if retries_left == 0 || self.stopping.load(Ordering::Acquire) || superseded() {
                return Err(Response::SignInRefused {
                    attempt, message: crate::i18n::tr("VERA:GuestNameBusy"), bad_credential: false,
                });
            }
            retries_left -= 1;
            nickname = crate::ui::wol_account::guest_nickname();
        }
    }

    /// One translation job, under the bearer it carries.
    $($asynchronous)? fn translate(&mut self, (id, token, text, target): TranslateJob) -> Response {
        self.token = Some(token);
        let body = json!({"text":text,"target":target});
        let outcome = translation_result(platform_await!(self.request("/v1/translate", Some(&body))));
        Response::Translated { id, outcome }
    }

    /// Log out a bearer this worker still holds (given up in an outage, or
    /// whose logout the shell stopped retrying), which still holds its name.
    /// The lobby refuses to log out a session in a match, so the match the
    /// live service held with it is finished first. False while the lobby
    /// is away.
    $($asynchronous)? fn release_held_session(&mut self) -> bool {
        if self.token.is_none() {
            return true;
        }
        if let Some(match_id) = self.active_match.clone() {
            let body = json!({"request_id":"held-finish","after":self.cursor,"operation":"finish","payload":{"match_id":match_id}});
            let _ = platform_await!(self.request("/v1/commands", Some(&body)));
        }
        let body = json!({"request_id":"held-logout","after":self.cursor,"operation":"logout","payload":{}});
        match platform_await!(self.request("/v1/commands", Some(&body))) {
            Ok(_) | Err(RequestFailure::Status(401)) => {
                self.token = None;
                self.abandoned = false;
                true
            }
            Err(_) => false,
        }
    }

    /// Asks the lobby for this player's place in the match the live service holds.
    $($asynchronous)? fn resume_match(&mut self, output: &Sender<Response>) -> Result<(), RequestFailure> {
        let match_id = self.active_match.as_deref().ok_or(RequestFailure::AlreadyFinished)?;
        let value = platform_await!(self.request(&format!("/v1/match/resume?match_id={match_id}"), None))?;
        self.accept_match_resume(value, output)
    }

    $($asynchronous)? fn session_failed(&mut self, error: RequestFailure, output: &Sender<Response>) -> bool {
        if let RequestFailure::UpgradeRequired(message) = error {
            // A 426 refuses this request alone: the session stays, and its
            // player hears once per sign-in that an update is needed.
            let _ = output.send(Response::Outdated { message });
            return false;
        }
        if error == RequestFailure::LostCursor && self.active_match.is_some() {
            let recovered = platform_await!(self.resume_match(output));
            // Shell event history is separate from the committed gameplay
            // journal. Network failures keep the same bearer/identity/cursor
            // until a matching active-match recovery succeeds.
            if !matches!(
                recovered,
                Err(RequestFailure::Status(401) | RequestFailure::AlreadyFinished)
            ) {
                return true;
            }
        }
        if matches!(
            error,
            RequestFailure::Status(401) | RequestFailure::LostCursor
        ) {
            // A launcher's bearer is the launcher's to log out: its own reads
            // may still hold the session.
            if error == RequestFailure::LostCursor && self.token.is_some() && !self.spawned {
                // The bearer still owns this guest name, even though its
                // event history cannot be replayed. Ordinary logout accepts
                // an expired cursor and retires only this session. If the
                // request fails, normal stale-session reap remains the fallback.
                let _ = platform_await!(self.request(
                    "/v1/commands",
                    Some(&json!({
                        "request_id":"lost-cursor-logout","operation":"logout","payload":{}
                    })),
                ));
            }
            // A missing history cannot be replayed safely. Retire this login so
            // it stops refreshing the broken server session and use the WOL
            // disconnect/re-login path. Repeated queued failures emit once.
            if self.token.take().is_some() {
                let _ = output.send(Response::Offline);
            }
            true
        } else {
            false
        }
    }

    /// A lobby list's answer. A failure that keeps the session says so once
    /// until a list arrives again: the lobby asks every few seconds.
    $($asynchronous)? fn list_finished(
        &mut self,
        result: Result<ChannelList, RequestFailure>,
        refresh_failed: &mut bool,
        output: &Sender<Response>,
    ) {
        match result {
            Ok(channels) => {
                *refresh_failed = false;
                let _ = output.send(Response::Channels(channels));
            }
            Err(error) => {
                if !platform_await!(self.session_failed(error, output))
                    && !std::mem::replace(refresh_failed, true)
                {
                    let _ = output.send(Response::Failure("VERA:OnlineRefreshFailed"));
                }
            }
        }
    }

    $($asynchronous)? fn matches_finished(
        &mut self,
        result: Result<MatchList, RequestFailure>,
        refused_options: Option<u64>,
        output: &Sender<Response>,
    ) {
        let list = match result {
            Ok(list) => Some(list),
            // A lobby from before watching has no watch list.
            Err(RequestFailure::Status(404)) => None,
            Err(error) => {
                let outdated = matches!(error, RequestFailure::UpgradeRequired(_));
                if !platform_await!(self.session_failed(error, output))
                    && refused_options.is_none() && !outdated && self.token.is_some()
                {
                    let _ = output.send(Response::WatchListFailed);
                }
                return;
            }
        };
        let _ = output.send(Response::Matches { list, refused_options });
    }

    $($asynchronous)? fn poll_finished(
        &mut self,
        result: Result<(), RequestFailure>,
        failed_polls: &mut u8,
        output: &Sender<Response>,
    ) -> Duration {
        match result {
            Ok(()) => {
                if *failed_polls > 0 {
                    let _ = output.send(Response::LobbyReachable);
                }
                *failed_polls = 0;
                if self.spawned && self.active_match.is_some() {
                    SPAWNED_MATCH_POLL
                } else {
                    Duration::from_secs(1)
                }
            }
            Err(error) if platform_await!(self.session_failed(error.clone(), output)) => Duration::from_secs(30),
            Err(_) => {
                if *failed_polls == 0 {
                    let _ = output.send(Response::LobbyUnreachable);
                }
                *failed_polls = failed_polls.saturating_add(1);
                // From about a minute on, each failed poll asks the shell,
                // which gives up (`Request::Abandon`) unless a match is on.
                if *failed_polls >= LOBBY_LOST_POLLS && !self.spawned && !self.abandoned {
                    let _ = output.send(Response::LobbyLost);
                }
                Duration::from_secs((1u64 << (*failed_polls).min(5)).min(30))
            }
        }
    }

    $($asynchronous)? fn drain_events(&mut self, output: &Sender<Response>) -> Result<(), RequestFailure> {
        for _ in 0..MAX_CLEANUP_DRAIN_BATCHES {
            let value = platform_await!(self.request(&format!("/v1/events?after={}", self.cursor), None))?;
            let empty = value
                .get("events")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty);
            self.batch(value, output)?;
            if empty {
                return Ok(());
            }
        }
        // Keep the same cleanup request ID and retry; a busy event stream is
        // not proof that all old room callbacks have reached the UI owner.
        Err(RequestFailure::Status(0))
    }
        }
        $($asynchronous)? fn run_loop(
            mut client: Client,
            input: Receiver<Request>,
            output: Sender<Response>,
            translator: Option<Sender<TranslateJob>>,
        ) {
    let stopping = Arc::clone(&client.stopping);
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let mut streams = stream::Streams::new(&client.base);
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let mut probes = relay_probes::ProbeScheduler::new();
    let mut failed_polls = 0_u8;
    let mut refresh_failed = false;
    let mut maps: Option<map_io::Worker> = None;
    let mut next_poll = Instant::now();
    let mut queued = VecDeque::new();
    loop {
        if stopping.load(Ordering::Acquire) {
            break;
        }
        let request = match queued.pop_front() {
            Some(request) => Some(request),
            None => match platform_await!(next_request(&input)) {
                Ok(request) => request,
                Err(()) => break,
            },
        };
        queue_arrivals(&input, request.as_ref(), &mut queued);
        if stopping.load(Ordering::Acquire) {
            break;
        }
        if maps.as_ref().is_some_and(|worker| !worker.belongs_to(&client)) {
            maps = None;
        }
        if matches!(&request, Some(Request::Abandon | Request::OpenSession { .. } | Request::Command { operation: "logout", .. })) {
            maps = None;
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            probes.reset();
        }
        match request {
            Some(Request::Map { transfer, active, io, completed }) => {
                if active.strong_count() != 0 {
                    if maps.is_none() && client.token.is_some() && !client.abandoned {
                        maps = map_io::Worker::start(&client);
                    }
                    let job = map_io::Job { transfer, active, after: client.cursor, io, completed };
                    if !maps.as_ref().is_some_and(|worker| worker.send(job)) {
                        let _ = output.send(Response::MapFailure { transfer, retryable: false });
                    }
                }
            }
            Some(Request::MapFinished(reply)) => {
                if maps.as_ref().is_some_and(|worker| worker.owns(&reply)) {
                    platform_await!(client.finish_map(reply, &output));
                }
            }
            Some(Request::OpenSession {
                attempt,
                nickname,
                credential,
                changes,
            }) => {
                client.changes = changes;
                // A held bearer still holds its name: log it out first, and
                // while the lobby is away, report that instead of the name.
                if !platform_await!(client.release_held_session()) {
                    let _ = output.send(Response::LoginFailed { attempt, code: 0 });
                    continue;
                }
                client.cursor = 0;
                let result = platform_await!(client.open_session(attempt, nickname, &credential, || {
                    queue_arrivals(&input, None, &mut queued);
                    queued.iter().any(|request| matches!(request,
                        Request::Abandon | Request::OpenSession { .. } | Request::Command { operation: "logout", .. }))
                }));
                match result {
                    Ok(session) => {
                        let session_id = session_id(&session.token);
                        client.token = Some(session.token);
                        failed_polls = 0;
                        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                        probes.on_sign_in(&client, &session.features);
                        if output
                            .send(Response::Authenticated {
                                attempt,
                                generated_guest: matches!(credential, Credential::GeneratedGuest),
                                player_id: session.player_id,
                                session_id,
                                nickname: session.nickname,
                                motd: session.motd,
                                lobby_visits: session.features.iter().any(|feature| feature == "visit_lobby"),
                                official_rulesets: session.features.iter().any(|feature| feature == "official_rulesets"),
                                auto_ready_option: session.features.iter().any(|feature| feature == "auto_ready_option"),
                                computer_takeover: session.features.iter().any(|feature| feature == "computer_takeover"),
                                start_prompt: session.features.iter().any(|feature| feature == "start_prompt"),
                                match_exit: session.features.iter().any(|feature| feature == "match_exit"),
                                campaign_rooms: session.features.iter().any(|feature| feature == "campaign_rooms"),
                                chat_box: session.features.iter().any(|feature| feature == "chat_box"),
                                sign_in_token: session
                                    .sign_in_token
                                    .filter(|_| matches!(credential, Credential::Password { remember: true, .. })),
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(refusal) => {
                        let _ = output.send(refusal);
                    }
                }
            }
            Some(Request::Account { attempt, request }) => {
                let (path, body) = account_call(&request);
                let answer = account_result(&request, platform_await!(client.request(path, Some(&body))));
                let _ = output.send(Response::AccountAnswered { attempt, answer });
            }
            Some(Request::ForgetSignIn {
                name,
                sign_in_token,
            }) => {
                let body = json!({"name": name, "sign_in_token": sign_in_token});
                if let Err(error) = platform_await!(client.request("/v1/accounts/forget", Some(&body))) {
                    log::warn!("Could not forget the remembered sign-in: status={}", error.status());
                }
            }
            Some(Request::Abandon) => client.abandoned = client.token.is_some(),
            Some(Request::HoldMatch(match_id)) => {
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                probes.on_hold_match(match_id.is_some());
                client.active_match = match_id;
            }
            Some(Request::AdoptSession { token, cursor, resume, watch }) => {
                if client.token.is_none() {
                    // The launcher probes its own session (relay_probes.rs).
                    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                    probes.reset();
                    let is_watch = watch.is_some();
                    client.adopt_session(token, cursor, resume, watch);
                    failed_polls = 0;
                    if is_watch {
                        next_poll = Instant::now() + SPAWNED_MATCH_POLL;
                    }
                }
            }
            Some(Request::StopWatch) => {
                client.watch_refused = true;
            }
            Some(Request::PollEvents) => {
                if client.watching && !client.abandoned && !client.watch_refused {
                    let result = platform_await!(client
                        .request(&format!("/v1/events?after={}", client.cursor), None))
                        .and_then(|value| client.batch(value, &output));
                    // The live service asks again at its renewal retry,
                    // unless the service said no for good.
                    if let Err(error) = result {
                        client.watch_refused = watch_renewal_refused(&error);
                        if client.watch_refused {
                            log::info!(
                                "Watch renewal refused: status={}; renewal stops",
                                error.status()
                            );
                        } else {
                            log::warn!("Watch renewal poll failed: status={}", error.status());
                        }
                    }
                }
            }
            Some(Request::Channels(kind)) => {
                let list = platform_await!(client
                    .request(&format!("/v1/channels?kind={kind}"), None))
                    .and_then(|value| {
                        serde_json::from_value(value).map_err(|_| RequestFailure::Status(0))
                    });
                platform_await!(client.list_finished(list, &mut refresh_failed, &output));
            }
            Some(Request::Matches { refused_options }) => {
                let list = platform_await!(client.request("/v1/matches", None)).and_then(|value| {
                    serde_json::from_value::<MatchList>(value)
                        .map_err(|_| RequestFailure::Status(0))
                });
                platform_await!(client.matches_finished(list, refused_options, &output));
            }
            Some(Request::Command {
                id,
                operation,
                payload,
            }) => {
                if client.watching && (operation != "watch_chat" || client.watch_refused) {
                    // A watcher's bearer acts as no player (docs/en/spawn.md
                    // "Watching"): send only `watch_chat` while watching is active.
                    let _ = output.send(Response::CommandCompleted { id, operation });
                    continue;
                }
                if operation == "logout" && client.token.is_none() {
                    // This serial worker has either already acknowledged
                    // logout or never obtained a bearer. No old authority is
                    // left to clean up, including Back from the sign-in page.
                    let _ = output.send(Response::CommandCompleted { id, operation });
                    continue;
                }
                let body = json!({"request_id":format!("{}{id}", client.request_prefix),"after":client.cursor,"operation":operation,"payload":payload});
                let mut response = platform_await!(client.request("/v1/commands", Some(&body)));
                if response == Err(RequestFailure::Status(0)) {
                    response = platform_await!(client.request("/v1/commands", Some(&body)));
                }
                let result = response.and_then(|value| {
                        // Logout removes its event stream and returns cursor0.
                        // Its successful HTTP response is the completion receipt.
                        if operation == "logout" {
                            Ok(())
                        } else {
                            client.batch(value, &output)
                        }
                    });
                let result = if result.is_ok() && matches!(operation, "finish" | "leave") {
                    // The server may return events pending before the mutation.
                    // Drain its committed tail before releasing the next room.
                    platform_await!(client.drain_events(&output))
                } else {
                    result
                };
                let completed = result.is_ok();
                if let Err(error) = &result {
                    // Static operation names and numeric status only: request
                    // bodies, headers and transport errors can carry secrets.
                    log::warn!(
                        "Online command failed: operation={operation}, status={}",
                        error.status()
                    );
                }
                match result {
                    Ok(()) => {
                        let _ = output.send(Response::CommandCompleted { id, operation });
                    }
                    // The lobby counts this player as gone: word of an earlier
                    // leave reached it after they were back. It lets them in
                    // again, unless their match is over.
                    Err(RequestFailure::AlreadyFinished) if operation == "renew_relay" => {
                        let read = client.cursor;
                        if platform_await!(client.resume_match(&output)).is_ok() {
                            // No history is lost here: read on where it was.
                            client.cursor = read;
                            log::info!("The lobby had counted this player as gone and let them back in");
                        }
                    }
                    Err(error) if client.watching && operation == "watch_chat" => {
                        // A launcher's watcher shares the launcher's bearer: never tear
                        // down the session on `watch_chat` errors, but surface
                        // non-transient refusals (429/403/400/409) to the watcher.
                        let failure = error.command_failure(operation);
                        if failure != CommandFailure::Retryable {
                            let _ = output.send(Response::CommandFailed {
                                id,
                                operation,
                                failure,
                            });
                        }
                    }
                    Err(error)
                        if !platform_await!(client.session_failed(error.clone(), &output))
                            && operation != "renew_relay" =>
                    {
                        let _ = output.send(if operation == "start" {
                            Response::StartRejected {
                                id,
                                retryable: error.command_failure(operation)
                                    == CommandFailure::Retryable,
                            }
                        } else {
                            Response::CommandFailed {
                                id,
                                operation,
                                failure: error.command_failure(operation),
                            }
                        });
                    }
                    Err(_) => {}
                }
                if operation == "logout" && completed {
                    client.token = None;
                    client.abandoned = false;
                }
            }
            Some(Request::Translate { id, text, target }) => {
                let job = client.token.clone().map(|token| (id, token, text, target));
                if job
                    .and_then(|job| translator.as_ref()?.send(job).ok())
                    .is_none()
                {
                    let _ = output.send(Response::Translated {
                        id,
                        outcome: Err(TranslateFailure::Unavailable),
                    });
                }
            }
            None => {}
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        probes.poll(&mut client, &output);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let streaming = {
            while let Some(frame) = streams.next(client.stream_bearer()) {
                // A bad frame ends the stream; the next poll asks again.
                if client.overlapping_batch(frame, &output).is_err() {
                    streams.close();
                }
            }
            streams.open(client.stream_bearer(), client.cursor, &stopping);
            // A stream that is up is a lobby that answers.
            if streams.live() && failed_polls > 0 {
                probes.on_poll_recovered();
                client.poll_finished(Ok(()), &mut failed_polls, &output);
            }
            streams.live()
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let streaming = false;
        if client.token.is_some()
            && client.watching
            && !client.abandoned
            && !client.watch_refused
            && !streaming
            && Instant::now() >= next_poll
        {
            let result = platform_await!(client
                .request(&format!("/v1/events?after={}", client.cursor), None))
                .and_then(|value| client.batch(value, &output));
            if let Err(error) = result
                && watch_renewal_refused(&error)
            {
                client.watch_refused = true;
            }
            next_poll = Instant::now() + SPAWNED_MATCH_POLL;
        }
        if client.token.is_some()
            && !client.watching
            && !client.abandoned
            && !streaming
            && Instant::now() >= next_poll
        {
            let result = platform_await!(client
                .request(&format!("/v1/events?after={}", client.cursor), None))
                .and_then(|value| client.batch(value, &output));
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            let had_poll_failure = failed_polls > 0;
            next_poll = Instant::now() + platform_await!(client.poll_finished(result, &mut failed_polls, &output));
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            if had_poll_failure && failed_polls == 0 {
                probes.on_poll_recovered();
            }
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        probes.advance(&mut client, streaming, failed_polls);
    }
        }
    };
}
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
serial_driver!();
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
serial_driver!(async);

// Stream frames arrive on their own channel, so the worker looks for them
// every 50 ms, as the browser worker does for requests.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn next_request<T>(input: &Receiver<T>) -> Result<Option<T>, ()> {
    match input.recv_timeout(Duration::from_millis(50)) {
        Ok(request) => Ok(Some(request)),
        Err(RecvTimeoutError::Timeout) => Ok(None),
        Err(RecvTimeoutError::Disconnected) => Err(()),
    }
}
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
async fn next_request<T>(input: &Receiver<T>) -> Result<Option<T>, ()> {
    match input.try_recv() {
        Ok(request) => Ok(Some(request)),
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(()),
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            browser::delay(50).await;
            Ok(None)
        }
    }
}

#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
mod browser;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
mod relay_probes;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
mod stream;
#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
pub(super) use browser::{RequestOwner, start as start_browser};

#[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
pub use browser::browser_stats;

#[cfg(all(test, tests_app_services))]
mod tests {
    use super::*;

    /// docs/en/spawn.md "Watching": an ended match or a dead bearer stops a
    /// watcher's renewal; an outage or a busy service does not.
    #[test]
    fn a_watchers_renewal_stops_only_on_a_final_refusal() {
        for status in [401, 403, 409] {
            assert!(
                watch_renewal_refused(&RequestFailure::Status(status)),
                "{status}"
            );
        }
        assert!(watch_renewal_refused(&RequestFailure::LostCursor));
        for status in [0, 408, 429, 500, 503] {
            assert!(
                !watch_renewal_refused(&RequestFailure::Status(status)),
                "{status}"
            );
        }
    }

    fn test_client() -> Client {
        Client::new(
            Arc::new(AtomicBool::new(false)),
            "test-build".into(),
            ureq::Agent::new_with_defaults(),
            String::new(),
        )
    }

    /// A client holding a bearer, its events read up to `cursor`.
    fn signed_in_client(cursor: u64) -> Client {
        let mut client = test_client();
        client.token = Some("synthetic-test-session".to_owned());
        client.cursor = cursor;
        client
    }

    fn session_response() -> Value {
        json!({
            "player_id": "11111111-1111-1111-1111-111111111111",
            "nickname": "Player_01234567890123456",
            "token": base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0; 32]),
            "expires_at": u64::MAX,
        })
    }

    #[test]
    fn room_restrictions_do_not_suggest_dropping_optional_settings() {
        let refusal = |message: &str| {
            let body = json!({"error":{"code":"invalid_options","message":message}});
            RequestFailure::answer("/v1/commands", 400, &serde_json::to_vec(&body).unwrap())
                .command_failure("options")
        };
        for reason in [
            "This game mode has no published online rules.",
            "The selected game mode does not match the official rules.",
            "Quick Match plays the original game.",
            "The matchmaker selects the game mode.",
        ] {
            assert_eq!(refusal(reason), CommandFailure::RoomRestriction(reason));
        }
        assert_eq!(
            refusal("Invalid game settings."),
            CommandFailure::InvalidOptions
        );
        assert!(matches!(
            refusal("untrusted text"),
            CommandFailure::Rejected(_)
        ));
    }

    #[test]
    fn command_failures_keep_safe_room_codes_and_retryable_finish_semantics() {
        let wrong_key = RequestFailure::response(
            403,
            br#"{"error":{"code":"room_password","message":"untrusted text"}}"#,
        );
        assert_eq!(
            wrong_key.command_failure("join"),
            CommandFailure::Rejected(0x8004_0071)
        );
        assert_eq!(
            wrong_key.command_failure("watch"),
            CommandFailure::Rejected(0x8004_0071)
        );
        let kept_out = RequestFailure::response(403, br#"{"error":{"code":"room_kept_out"}}"#);
        assert_eq!(
            kept_out.command_failure("join"),
            CommandFailure::Rejected(crate::app::services_protocol::KEPT_OUT_JOIN_ERROR)
        );
        let taken = RequestFailure::response(409, br#"{"error":{"code":"name_unavailable"}}"#);
        assert_eq!(
            taken.command_failure("create"),
            CommandFailure::Rejected(crate::app::services_protocol::ROOM_NAME_TAKEN)
        );
        let full = RequestFailure::response(409, br#"{"error":{"code":"room_full"}}"#);
        assert_eq!(
            full.command_failure("join"),
            CommandFailure::Rejected(0x8004_006E)
        );
        let missing = RequestFailure::response(409, br#"{"error":{"code":"room_unavailable"}}"#);
        assert_eq!(
            missing.command_failure("join"),
            CommandFailure::Rejected(0x8004_0070)
        );
        assert_eq!(
            RequestFailure::Status(503).command_failure("finish"),
            CommandFailure::Retryable
        );
        let finished = RequestFailure::response(409, br#"{"error":{"code":"unknown_match"}}"#);
        assert_eq!(
            finished.command_failure("finish"),
            CommandFailure::AlreadyFinished
        );
        assert_eq!(
            finished.command_failure("create"),
            CommandFailure::Rejected(0x8000_4005)
        );
        // A command the player's own running match blocks; only `watch`
        // says why.
        let playing = RequestFailure::response(409, br#"{"error":{"code":"match_active"}}"#);
        assert_eq!(
            playing.command_failure("join"),
            CommandFailure::Rejected(0x8000_4005)
        );
        // Options a lobby cannot take, apart from a player who has left.
        let options = RequestFailure::response(400, br#"{"error":{"code":"invalid_options"}}"#);
        assert_eq!(
            options.command_failure("options"),
            CommandFailure::InvalidOptions
        );
        let left = RequestFailure::response(409, br#"{"error":{"code":"player_not_in_room"}}"#);
        assert_eq!(
            left.command_failure("options"),
            CommandFailure::Rejected(0x8000_4005)
        );
        // Settings that moved on while a status for the older ones was on
        // its way: the room says nothing and answers the newer ones.
        let stale = RequestFailure::response(409, br#"{"error":{"code":"stale_revision"}}"#);
        assert_eq!(
            stale.command_failure("map_status"),
            CommandFailure::StaleRevision
        );
        // Host spectator removal / ban on watch commands map to distinct codes.
        let watch_kicked = RequestFailure::response(403, br#"{"error":{"code":"watch_kicked"}}"#);
        assert_eq!(
            watch_kicked.command_failure("watch"),
            CommandFailure::Rejected(crate::app::services_protocol::WATCH_KICKED)
        );
        let watch_banned = RequestFailure::response(403, br#"{"error":{"code":"watch_banned"}}"#);
        assert_eq!(
            watch_banned.command_failure("watch"),
            CommandFailure::Rejected(crate::app::services_protocol::WATCH_BANNED)
        );
        // `watch_chat` surfaces 429/403/400/409 while keeping 0/5xx retryable.
        assert_eq!(
            RequestFailure::Status(429).command_failure("watch_chat"),
            CommandFailure::RateLimited
        );
        assert_eq!(
            RequestFailure::Status(429).command_failure("options"),
            CommandFailure::Retryable
        );
        assert_eq!(
            watch_kicked.command_failure("watch_chat"),
            CommandFailure::Rejected(crate::app::services_protocol::WATCH_KICKED)
        );
        assert_eq!(
            watch_banned.command_failure("watch_chat"),
            CommandFailure::Rejected(crate::app::services_protocol::WATCH_BANNED)
        );
        assert_eq!(
            RequestFailure::Status(400).command_failure("watch_chat"),
            CommandFailure::Rejected(0x8000_4005)
        );
        assert_eq!(
            finished.command_failure("watch_chat"),
            CommandFailure::Rejected(crate::app::services_protocol::WATCH_UNKNOWN_MATCH)
        );
        assert_eq!(
            RequestFailure::Status(503).command_failure("watch_chat"),
            CommandFailure::Retryable
        );
    }

    #[test]
    fn sign_in_headers_advertise_federation_and_watch_support_on_both_transports() {
        let headers = sign_in_headers("0.5.0:test", "en");
        for capability in [
            "Vera-Relay-Federation",
            "Vera-All-Games",
            "Vera-Password-Watch",
        ] {
            assert!(
                headers
                    .iter()
                    .any(|(name, value)| *name == capability && value == "1"),
                "missing {capability}"
            );
        }
    }

    type LobbyRequests = Vec<(String, Value)>;

    /// A lobby on a local port. It reads one request per connection (the
    /// head, then a `Content-Length` JSON body), answers with the status and
    /// body `answer` gives for them, and closes. A connection that sends
    /// nothing ends it ([`close_lobby`]).
    fn local_lobby(
        mut answer: impl FnMut(&str, &Value) -> (u16, Value) + Send + 'static,
    ) -> (std::net::SocketAddr, std::thread::JoinHandle<LobbyRequests>) {
        use std::io::{BufRead, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let lobby = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for stream in listener.incoming() {
                let mut reader = std::io::BufReader::new(stream.unwrap());
                let (mut head, mut length, mut line) = (String::new(), 0, String::new());
                while reader.read_line(&mut line).unwrap_or(0) > 2 {
                    let lower = line.to_ascii_lowercase();
                    if let Some(value) = lower.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                    line.clear();
                }
                if head.is_empty() {
                    break;
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap_or_default();
                let (status, reply) = answer(&head, &body);
                let reply = reply.to_string();
                let _ = write!(
                    reader.into_inner(),
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                seen.push((head, body));
            }
            seen
        });
        (address, lobby)
    }

    /// Ends a [`local_lobby`]; gives each request's head and body, in order.
    fn close_lobby(
        address: std::net::SocketAddr,
        lobby: std::thread::JoinHandle<LobbyRequests>,
    ) -> LobbyRequests {
        drop(std::net::TcpStream::connect(address).unwrap());
        lobby.join().unwrap()
    }

    /// The path a request's head asks for.
    fn request_path(head: &str) -> &str {
        head.split(' ').nth(1).unwrap_or_default()
    }

    /// Quick Match leaves its room as its match starts. The match the live
    /// service holds still recovers a lost event history afterwards, and a
    /// held bearer's logout still finishes it first.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_quick_match_leave_keeps_the_match_to_resume_and_to_finish() {
        const MATCH: &str = "11111111-1111-1111-1111-111111111111";
        let (mut left, mut reads_after_leave) = (false, 0);
        let (address, lobby) = local_lobby(move |head, body| {
            let batch = json!({"cursor":1,"events":[]});
            match request_path(head) {
                "/v1/sessions" => (200, session_response()),
                "/v1/events?after=0" => (
                    200,
                    json!({"cursor":1,"events":[{"sequence":1,"kind":"timing_confirmed",
                        "payload":{"match_id":MATCH}}]}),
                ),
                "/v1/commands" => {
                    left |= body["operation"] == "leave";
                    (200, batch)
                }
                // The leave's own drain, then a poll after the lobby
                // lost this session's history.
                "/v1/events?after=1" if left => {
                    reads_after_leave += 1;
                    if reads_after_leave > 1 {
                        (409, json!({"error":{"code":"history_expired"}}))
                    } else {
                        (200, batch)
                    }
                }
                "/v1/events?after=1" => (200, batch),
                path if path == format!("/v1/match/resume?match_id={MATCH}") => (
                    200,
                    json!({"match_id":MATCH,"cursor":30,"relay":{
                        "address":"127.0.0.1:5000","ticket":"test","packet_key":"test",
                        "payload_key":"test","source_index":1,"ordering_certificate":"test"}}),
                ),
                _ => (404, json!({})),
            }
        });
        let base = format!("http://{address}");
        let (requests, input) = std::sync::mpsc::channel();
        let (output, responses) = std::sync::mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let worker = {
            let stopping = Arc::clone(&stopping);
            std::thread::spawn(move || run(base, "test-build".into(), input, output, stopping))
        };
        let next = || responses.recv_timeout(Duration::from_secs(10)).unwrap();
        let sign_in = |attempt| Request::OpenSession {
            attempt,
            nickname: "Player_01234567890123456".into(),
            credential: Credential::Guest,
            changes: String::new(),
        };
        requests.send(sign_in(1)).unwrap();
        assert!(matches!(next(), Response::Authenticated { attempt: 1, .. }));
        assert!(matches!(next(), Response::Event(event) if event.kind == "timing_confirmed"));
        // The service holds the match; Negotiated 0 leaves the room.
        requests
            .send(Request::HoldMatch(Some(MATCH.into())))
            .unwrap();
        let leave = Request::Command {
            id: 5,
            operation: "leave",
            payload: json!({}),
        };
        requests.send(leave).unwrap();
        assert!(matches!(
            next(),
            Response::CommandCompleted {
                id: 5,
                operation: "leave"
            }
        ));
        let Response::Event(renewed) = next() else {
            panic!("the lost history ended the session instead of resuming its match");
        };
        assert_eq!(renewed.kind, "relay_renewed");
        assert_eq!(renewed.payload["match_id"], MATCH);
        // Given up in an outage, the bearer is logged out at the next sign-in.
        requests.send(Request::Abandon).unwrap();
        requests.send(sign_in(2)).unwrap();
        assert!(matches!(next(), Response::Authenticated { attempt: 2, .. }));
        stopping.store(true, Ordering::Release);
        drop(requests);
        worker.join().unwrap();
        let seen = close_lobby(address, lobby);
        let os = format!("vera-platform: {}", std::env::consts::OS);
        for (head, _) in &seen {
            assert_eq!(
                head.lines().any(|line| line.eq_ignore_ascii_case(&os)),
                request_path(head) == "/v1/sessions",
                "only sign-in advertises the platform"
            );
        }
        let held: Vec<_> = seen
            .iter()
            .filter_map(|(_, body)| body["request_id"].as_str().zip(Some(&body["payload"])))
            .filter(|(id, _)| id.starts_with("held-"))
            .collect();
        assert_eq!(
            held,
            [
                ("held-finish", &json!({"match_id":MATCH})),
                ("held-logout", &json!({}))
            ]
        );
    }

    #[test]
    fn transient_poll_failure_preserves_session_and_cursor_until_definitive_unauthorized() {
        let (output, input) = std::sync::mpsc::channel();
        let mut client = signed_in_client(19);
        let mut failures = 0;
        assert_eq!(
            client.poll_finished(Err(RequestFailure::Status(0)), &mut failures, &output),
            Duration::from_secs(2)
        );
        // One status line when the outage begins and one when it ends.
        assert!(matches!(input.try_recv(), Ok(Response::LobbyUnreachable)));
        assert_eq!(
            client.poll_finished(Err(RequestFailure::Status(503)), &mut failures, &output),
            Duration::from_secs(4)
        );
        failures = 20;
        assert_eq!(
            client.poll_finished(Err(RequestFailure::Status(429)), &mut failures, &output),
            Duration::from_secs(30)
        );
        assert!(client.token.is_some());
        assert_eq!(client.cursor, 19);
        assert!(matches!(input.try_recv(), Ok(Response::LobbyLost)));
        assert!(input.try_recv().is_err());
        assert_eq!(
            client.poll_finished(Ok(()), &mut failures, &output),
            Duration::from_secs(1)
        );
        assert_eq!(failures, 0);
        assert!(matches!(input.try_recv(), Ok(Response::LobbyReachable)));
        client.poll_finished(Ok(()), &mut failures, &output);
        assert!(input.try_recv().is_err());
        client.poll_finished(Err(RequestFailure::Status(401)), &mut failures, &output);
        assert!(client.token.is_none());
        assert!(matches!(input.try_recv(), Ok(Response::Offline)));
        assert!(client.session_failed(RequestFailure::Status(401), &output));
        assert!(input.try_recv().is_err());
    }

    #[test]
    fn watch_list_failure_keeps_the_rows_and_legacy_probes_keep_their_revision() {
        let (output, input) = std::sync::mpsc::channel();
        let mut client = signed_in_client(1);
        client.matches_finished(Err(RequestFailure::Status(503)), None, &output);
        assert!(matches!(input.try_recv(), Ok(Response::WatchListFailed)));
        // A failed option probe has no watch rows to refresh. A 404 still
        // reaches the capability owner with the matching options revision.
        client.matches_finished(Err(RequestFailure::Status(503)), Some(9), &output);
        client.matches_finished(Err(RequestFailure::Status(404)), Some(9), &output);
        assert!(matches!(
            input.try_recv(),
            Ok(Response::Matches {
                list: None,
                refused_options: Some(9)
            })
        ));
        client.matches_finished(Err(RequestFailure::Status(401)), None, &output);
        assert!(matches!(input.try_recv(), Ok(Response::Offline)));
        assert!(input.try_recv().is_err());
    }

    /// A sign-in refused without the lobby's code, as by something between
    /// the game and the lobby, is a failed connection.
    #[test]
    fn an_uncoded_sign_in_refusal_is_a_failed_connection() {
        for status in [401, 403] {
            assert!(matches!(
                sign_in_failure(7, RequestFailure::answer("/v1/sessions", status, b"")),
                Response::LoginFailed {
                    attempt: 7,
                    code: 0
                }
            ));
        }
    }

    #[test]
    fn active_match_resume_preserves_identity_and_rejects_another_match_or_old_cursor() {
        let (output, input) = std::sync::mpsc::channel();
        let id = "11111111-1111-1111-1111-111111111111";
        let mut client = signed_in_client(20);
        client.active_match = Some(id.to_owned());
        // Grant cryptographic binding is tested at the app's existing decoder;
        // this worker test bounds shell cursor recovery and identity lifetime.
        let response = json!({"match_id":id,"cursor":30,"relay":{
            "address":"127.0.0.1:5000","ticket":"test","packet_key":"test",
            "payload_key":"test","source_index":1,"ordering_certificate":"test"}});
        let mut other = response.clone();
        other["match_id"] = json!("22222222-2222-2222-2222-222222222222");
        assert!(client.accept_match_resume(other, &output).is_err());
        let mut old = response.clone();
        old["cursor"] = json!(18);
        assert!(client.accept_match_resume(old, &output).is_err());
        assert_eq!(client.cursor, 20);
        assert!(input.try_recv().is_err());
        client.accept_match_resume(response, &output).unwrap();
        assert_eq!(client.cursor, 30);
        assert!(client.token.is_some());
        let Response::Event(event) = input.recv().unwrap() else {
            panic!("missing renewal");
        };
        assert_eq!(event.kind, "relay_renewed");
        assert_eq!(event.payload["match_id"], id);
    }

    /// docs/en/lobby-protocol.md "Computer Takeover": the report that a player
    /// left for now can reach the lobby after they are back. Their next renewal
    /// gets them their place again, unless the match is over by then, and the
    /// lobby's events are read on from where they were. A finish the lobby
    /// refuses the same way leaves it at that.
    #[test]
    fn a_player_who_is_back_keeps_their_place_when_word_of_their_leave_comes_late() {
        const MATCH: &str = "11111111-1111-1111-1111-111111111111";
        for over in [false, true] {
            let (address, lobby) = local_lobby(move |head, _| match request_path(head) {
                path if path.starts_with("/v1/match/resume") && !over => (
                    200,
                    json!({"match_id":MATCH,"cursor":31,"relay":{
                        "address":"127.0.0.1:5000","ticket":"test","packet_key":"test",
                        "payload_key":"test","source_index":1,"ordering_certificate":"test"}}),
                ),
                path if path.starts_with("/v1/events") => (200, json!({"cursor":30,"events":[]})),
                _ => (409, json!({"error":{"code":"unknown_match"}})),
            });
            let (requests, input) = std::sync::mpsc::channel();
            let (output, responses) = std::sync::mpsc::channel();
            let stopping = Arc::new(AtomicBool::new(false));
            let worker = {
                let stopping = Arc::clone(&stopping);
                let base = format!("http://{address}");
                std::thread::spawn(move || run(base, "test-build".into(), input, output, stopping))
            };
            requests
                .send(Request::AdoptSession {
                    token: MATCH.into(),
                    cursor: 20,
                    resume: Some((MATCH.into(), 30)),
                    watch: None,
                })
                .unwrap();
            for (id, operation) in [(1, "renew_relay"), (2, "finish")] {
                requests
                    .send(Request::Command {
                        id,
                        operation,
                        payload: json!({"match_id":MATCH}),
                    })
                    .unwrap();
            }
            let mut renewed = 0;
            loop {
                match responses.recv_timeout(Duration::from_secs(10)).unwrap() {
                    Response::Event(event) => {
                        assert_eq!(event.kind, "relay_renewed");
                        assert_eq!(event.payload["match_id"], MATCH);
                        renewed += 1;
                    }
                    Response::CommandFailed {
                        operation: "finish",
                        failure,
                        ..
                    } => {
                        assert_eq!(failure, CommandFailure::AlreadyFinished);
                        break;
                    }
                    _ => panic!("the lobby's refusal ended more than the renewal"),
                }
            }
            assert_eq!(renewed, usize::from(!over));
            stopping.store(true, Ordering::Release);
            drop(requests);
            worker.join().unwrap();
            let asked: Vec<_> = close_lobby(address, lobby)
                .iter()
                .filter(|(head, _)| !request_path(head).starts_with("/v1/events"))
                .map(|(head, body)| match body["operation"].as_str() {
                    Some(operation) => format!("{operation} after {}", body["after"]),
                    None => request_path(head).to_owned(),
                })
                .collect();
            let resume = format!("/v1/match/resume?match_id={MATCH}");
            assert_eq!(asked, ["renew_relay after 30", &resume, "finish after 30"]);
        }
    }

    /// docs/en/spawn.md "Online rooms": a game reads its launcher's session
    /// on from the launcher's cursor, or from a resumed match's, and numbers
    /// its commands apart from the launcher's and from every other game's.
    #[test]
    fn an_adopted_session_reads_on_from_the_launchers_cursor_with_its_own_request_ids() {
        let mut client = test_client();
        client.adopt_session("synthetic-test-session".into(), 4096, None, None);
        assert_eq!(client.cursor, 4096);
        assert!(client.active_match.is_none());
        let prefix = client.request_prefix.clone();
        assert!(
            prefix.len() == 18
                && prefix.starts_with('g')
                && prefix.ends_with('-')
                && prefix[1..17].bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{prefix}"
        );
        let mut resumed = test_client();
        let resume = Some(("11111111-1111-1111-1111-111111111111".to_owned(), 30));
        resumed.adopt_session("synthetic-test-session".into(), 4096, resume, None);
        assert_eq!(resumed.cursor, 30);
        assert_ne!(resumed.request_prefix, prefix);
        // A session of its own keeps numbering its commands from 1.
        assert!(test_client().request_prefix.is_empty());

        let (address, lobby) = local_lobby(|head, _| match request_path(head) {
            "/v1/commands" | "/v1/events?after=4096" => (200, json!({"cursor":4096,"events":[]})),
            _ => (404, json!({})),
        });
        let (requests, input) = std::sync::mpsc::channel();
        let (output, responses) = std::sync::mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let worker = {
            let stopping = Arc::clone(&stopping);
            let base = format!("http://{address}");
            std::thread::spawn(move || run(base, "test-build".into(), input, output, stopping))
        };
        requests
            .send(Request::AdoptSession {
                token: "synthetic-test-session".into(),
                cursor: 4096,
                resume: None,
                watch: None,
            })
            .unwrap();
        requests
            .send(Request::Command {
                id: 1,
                operation: "ready",
                payload: json!({}),
            })
            .unwrap();
        assert!(matches!(
            responses.recv_timeout(Duration::from_secs(10)).unwrap(),
            Response::CommandCompleted {
                id: 1,
                operation: "ready"
            }
        ));
        stopping.store(true, Ordering::Release);
        drop(requests);
        worker.join().unwrap();
        let seen = close_lobby(address, lobby);
        let paths: Vec<_> = seen.iter().map(|(head, _)| request_path(head)).collect();
        assert!(
            paths
                .iter()
                .all(|path| matches!(*path, "/v1/commands" | "/v1/events?after=4096")),
            "{paths:?}"
        );
        let (_, command) = seen
            .iter()
            .find(|(head, _)| request_path(head) == "/v1/commands")
            .unwrap();
        assert_eq!(command["after"], 4096);
        let id = command["request_id"].as_str().unwrap();
        assert!(
            id.len() == 19 && id.starts_with('g') && id.ends_with("-1"),
            "{id}"
        );
    }

    /// A launcher's bearer whose event history the lobby lost is the
    /// launcher's to log out: the game only stops using it. A session of the
    /// game's own is logged out as before.
    #[test]
    fn a_lost_history_leaves_a_launchers_session_to_the_launcher() {
        let (address, lobby) = local_lobby(|_, _| (200, json!({})));
        let client = || {
            Client::new(
                Arc::new(AtomicBool::new(false)),
                "test-build".into(),
                ureq::Agent::new_with_defaults(),
                format!("http://{address}"),
            )
        };
        let (output, input) = std::sync::mpsc::channel();
        let mut spawned = client();
        spawned.adopt_session("synthetic-test-session".into(), 4096, None, None);
        assert!(spawned.session_failed(RequestFailure::LostCursor, &output));
        assert!(spawned.token.is_none());
        assert!(matches!(input.try_recv(), Ok(Response::Offline)));
        let mut own = client();
        own.token = Some("synthetic-test-session".to_owned());
        assert!(own.session_failed(RequestFailure::LostCursor, &output));
        assert!(matches!(input.try_recv(), Ok(Response::Offline)));
        let seen = close_lobby(address, lobby);
        let operations: Vec<_> = seen
            .iter()
            .map(|(head, body)| (request_path(head), body["operation"].as_str()))
            .collect();
        assert_eq!(operations, [("/v1/commands", Some("logout"))]);
    }

    /// docs/en/lobby-protocol.md "Relay probes": `relay_probes_cleared` is
    /// the probe scheduler's to act on; the live service never sees it.
    #[test]
    fn cleared_relay_probes_reach_the_probe_scheduler_alone() {
        let (output, input) = std::sync::mpsc::channel();
        let mut client = signed_in_client(1);
        let batch = json!({"cursor":3,"events":[
            {"sequence":2,"kind":"relay_probes_cleared","payload":{}},
            {"sequence":3,"kind":"buddies","payload":{"names":[]}},
        ]});
        client.batch(batch, &output).unwrap();
        assert!(client.probes_cleared);
        assert_eq!(client.cursor, 3);
        let Ok(Response::Event(event)) = input.try_recv() else {
            panic!("the other event was not delivered");
        };
        assert_eq!(event.kind, "buddies");
        assert!(input.try_recv().is_err());
    }

    /// docs/en/lobby-protocol.md "Relay probes": a game the lobby offers
    /// probes to times every relay it lists, one it cannot reach too, and
    /// reports them at sign-in; a match that starts during a pass drops it.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_signed_in_game_reports_its_relay_probes_and_a_match_drops_a_pass() {
        use crate::net::relay_probes::test_support::{LoopbackRelay, probe_ticket};
        // The relay's own code on loopback, on the live clock.
        let secret = [0x42; 32];
        let (ticket, packet_key) = probe_ticket(secret);
        let relay = LoopbackRelay::start(secret, ticket, 1);
        let relay_address = relay.address().to_string();
        // Keep the silent port bound so it cannot be reused or generate ICMP resets.
        let dead = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let dead_address = dead.local_addr().unwrap().to_string();
        let encode = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let grants = json!({"relays": [
            {"address": relay_address, "ticket": encode(&ticket), "packet_key": encode(&packet_key)},
            {"address": dead_address, "ticket": encode(&ticket), "packet_key": encode(&packet_key)},
        ]});
        let (reports, reported) = std::sync::mpsc::channel();
        let (address, lobby) = local_lobby(move |head, body| match request_path(head) {
            "/v1/sessions" => {
                let mut session = session_response();
                session["features"] = json!(["relay_probes"]);
                (200, session)
            }
            "/v1/relay/probes" => (200, grants.clone()),
            "/v1/commands" => {
                if body["operation"] == "relay_probes" {
                    let _ = reports.send(body.clone());
                }
                (200, json!({"cursor":0,"events":[]}))
            }
            "/v1/events?after=0" => (200, json!({"cursor":0,"events":[]})),
            _ => (404, json!({})),
        });
        let (requests, input) = std::sync::mpsc::channel();
        let (output, responses) = std::sync::mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let worker = {
            let stopping = Arc::clone(&stopping);
            let base = format!("http://{address}");
            std::thread::spawn(move || run(base, "test-build".into(), input, output, stopping))
        };
        let signed_in = |attempt| loop {
            match responses.recv_timeout(Duration::from_secs(10)).unwrap() {
                Response::Authenticated { attempt: got, .. } if got == attempt => break,
                Response::Authenticated { .. } => panic!("another sign-in answered"),
                _ => {}
            }
        };
        let sign_in = |attempt| Request::OpenSession {
            attempt,
            nickname: "Player_01234567890123456".into(),
            credential: Credential::Guest,
            changes: String::new(),
        };
        requests.send(sign_in(1)).unwrap();
        signed_in(1);
        let report = reported.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(report["request_id"], "probe-1");
        assert_eq!(report["after"], 0);
        let relays = report["payload"]["relays"].as_array().unwrap();
        assert_eq!(relays.len(), 2, "{relays:?}");
        assert_eq!(relays[0]["address"], relay_address);
        assert_eq!(relays[0]["sent"], 10);
        assert_eq!(relays[0]["received"], 10);
        assert!(relays[0]["rtt_ms"].is_u64() && relays[0]["jitter_ms"].is_u64());
        assert_eq!(
            relays[1],
            json!({"address":dead_address,"rtt_ms":null,"jitter_ms":null,"sent":10,"received":0})
        );

        // The next session's first pass meets a match that starts during it:
        // a pass takes about two seconds, the match's hold a moment.
        requests.send(sign_in(2)).unwrap();
        requests
            .send(Request::HoldMatch(Some(
                "11111111-1111-1111-1111-111111111111".into(),
            )))
            .unwrap();
        signed_in(2);
        assert!(reported.recv_timeout(Duration::from_secs(4)).is_err());
        stopping.store(true, Ordering::Release);
        drop(requests);
        worker.join().unwrap();
        assert_eq!(relay.stop().server.room_count(), 0);
        let seen = close_lobby(address, lobby);
        let lists = seen
            .iter()
            .filter(|(head, _)| request_path(head) == "/v1/relay/probes")
            .count();
        assert!((1..=2).contains(&lists), "{lists}");
    }

    #[test]
    fn watch_kicked_stops_spawned_watch_event_polling_only_for_the_watched_match() {
        let mut client = test_client();
        client.adopt_session(
            "synthetic-test-session".into(),
            10,
            None,
            Some("match-current".into()),
        );
        let (output, responses) = std::sync::mpsc::channel();

        // A stale watch_kicked for another match must not stop polling the current watch.
        client
            .batch(
                json!({
                    "cursor": 11,
                    "events": [{
                        "sequence": 11,
                        "kind": "watch_kicked",
                        "payload": {"match_id": "match-old", "banned": false, "by": "Other"}
                    }]
                }),
                &output,
            )
            .unwrap();
        assert!(!client.watch_refused);
        assert!(matches!(responses.try_recv(), Ok(Response::Event(_))));

        // Receiving watch_kicked for the watched match immediately halts watch polling
        // while still delivering the event to the main thread.
        client
            .batch(
                json!({
                    "cursor": 12,
                    "events": [{
                        "sequence": 12,
                        "kind": "watch_kicked",
                        "payload": {"match_id": "match-current", "banned": true, "by": "Host"}
                    }]
                }),
                &output,
            )
            .unwrap();
        assert!(client.watch_refused);
        assert!(matches!(
            responses.try_recv(),
            Ok(Response::Event(ev)) if ev.kind == "watch_kicked"
        ));
    }

    #[test]
    fn spawned_watch_surfaces_non_transient_watch_chat_errors_and_stops_polling_after_kick() {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let (address, lobby) = local_lobby(move |head, body| {
            let path = request_path(head);
            if path == "/v1/commands" && body["operation"] == "watch_chat" {
                let text = body["payload"]["text"].as_str().unwrap_or("");
                return match text {
                    "rate" => (429, json!({"error": {"code": "rate_limited"}})),
                    "bad" => (400, json!({"error": {"code": "invalid_request"}})),
                    "transient" => (503, json!({"error": {"code": "service_unavailable"}})),
                    "kicked" => (403, json!({"error": {"code": "watch_kicked"}})),
                    _ => (200, json!({"cursor": 10, "events": []})),
                };
            }
            if path.starts_with("/v1/events") {
                let n = calls_ref.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    return (
                        200,
                        json!({
                            "cursor": 11,
                            "events": [{
                                "sequence": 11,
                                "kind": "watch_kicked",
                                "payload": {"match_id": "m-watch", "banned": false, "by": "Host"}
                            }]
                        }),
                    );
                }
                return (200, json!({"cursor": 11, "events": []}));
            }
            (404, json!({}))
        });
        let (requests, input) = std::sync::mpsc::channel();
        let (output, responses) = std::sync::mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let worker = {
            let stopping = Arc::clone(&stopping);
            let base = format!("http://{address}");
            std::thread::spawn(move || run(base, "test-build".into(), input, output, stopping))
        };
        requests
            .send(Request::AdoptSession {
                token: "synthetic-test-session".into(),
                cursor: 10,
                resume: None,
                watch: Some("m-watch".into()),
            })
            .unwrap();

        // 1. 429 surfaces CommandFailure::RateLimited without tearing down the session.
        requests
            .send(Request::Command {
                id: 1,
                operation: "watch_chat",
                payload: json!({"match_id": "m-watch", "text": "rate"}),
            })
            .unwrap();
        assert!(matches!(
            responses.recv_timeout(Duration::from_secs(5)).unwrap(),
            Response::CommandFailed {
                id: 1,
                operation: "watch_chat",
                failure: CommandFailure::RateLimited
            }
        ));

        // 2. 400 surfaces CommandFailure::Rejected without Response::Offline.
        requests
            .send(Request::Command {
                id: 2,
                operation: "watch_chat",
                payload: json!({"match_id": "m-watch", "text": "bad"}),
            })
            .unwrap();
        assert!(matches!(
            responses.recv_timeout(Duration::from_secs(5)).unwrap(),
            Response::CommandFailed {
                id: 2,
                operation: "watch_chat",
                failure: CommandFailure::Rejected(0x8000_4005)
            }
        ));

        // 3. 403 watch_kicked surfaces WATCH_KICKED.
        requests
            .send(Request::Command {
                id: 3,
                operation: "watch_chat",
                payload: json!({"match_id": "m-watch", "text": "kicked"}),
            })
            .unwrap();
        assert!(matches!(
            responses.recv_timeout(Duration::from_secs(5)).unwrap(),
            Response::CommandFailed {
                id: 3,
                operation: "watch_chat",
                failure: CommandFailure::Rejected(crate::app::services_protocol::WATCH_KICKED)
            }
        ));

        // 4. Transient 503 is dropped silently; a following ok command answers next.
        requests
            .send(Request::Command {
                id: 4,
                operation: "watch_chat",
                payload: json!({"match_id": "m-watch", "text": "transient"}),
            })
            .unwrap();
        requests
            .send(Request::Command {
                id: 5,
                operation: "watch_chat",
                payload: json!({"match_id": "m-watch", "text": "ok"}),
            })
            .unwrap();
        assert!(matches!(
            responses.recv_timeout(Duration::from_secs(5)).unwrap(),
            Response::CommandCompleted {
                id: 5,
                operation: "watch_chat"
            }
        ));

        // 5. First PollEvents delivers watch_kicked; subsequent PollEvents make no HTTP calls.
        requests.send(Request::PollEvents).unwrap();
        assert!(matches!(
            responses.recv_timeout(Duration::from_secs(5)).unwrap(),
            Response::Event(ev) if ev.kind == "watch_kicked"
        ));
        requests.send(Request::PollEvents).unwrap();
        requests.send(Request::StopWatch).unwrap();
        requests.send(Request::PollEvents).unwrap();
        // Post a sentinel command (completed locally since watch_refused is set) to flush the queue.
        requests
            .send(Request::Command {
                id: 6,
                operation: "watch_chat",
                payload: json!({"match_id": "m-watch", "text": "after-kick"}),
            })
            .unwrap();
        assert!(matches!(
            responses.recv_timeout(Duration::from_secs(5)).unwrap(),
            Response::CommandCompleted {
                id: 6,
                operation: "watch_chat"
            }
        ));

        stopping.store(true, Ordering::Release);
        drop(requests);
        worker.join().unwrap();
        let seen = close_lobby(address, lobby);
        let event_polls = seen
            .iter()
            .filter(|(head, _)| request_path(head).starts_with("/v1/events"))
            .count();
        assert_eq!(event_polls, 1, "expected polling to stop after watch_kicked");
    }

    #[test]
    fn stop_watch_request_halts_poll_events_without_watch_kicked_event() {
        let (address, lobby) = local_lobby(|head, _| {
            if request_path(head).starts_with("/v1/events") {
                return (200, json!({"cursor": 10, "events": []}));
            }
            (200, json!({"cursor": 10, "events": []}))
        });
        let (requests, input) = std::sync::mpsc::channel();
        let (output, responses) = std::sync::mpsc::channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let worker = {
            let stopping = Arc::clone(&stopping);
            let base = format!("http://{address}");
            std::thread::spawn(move || run(base, "test-build".into(), input, output, stopping))
        };
        requests
            .send(Request::AdoptSession {
                token: "synthetic-test-session".into(),
                cursor: 10,
                resume: None,
                watch: Some("m-watch".into()),
            })
            .unwrap();
        // First PollEvents hits `/v1/events` (returns empty events, no watch_kicked).
        requests.send(Request::PollEvents).unwrap();
        // Explicit StopWatch must halt all subsequent PollEvents even without watch_kicked.
        requests.send(Request::StopWatch).unwrap();
        requests.send(Request::PollEvents).unwrap();
        requests.send(Request::PollEvents).unwrap();
        // Flush the worker queue via a command completed locally under watch_refused.
        requests
            .send(Request::Command {
                id: 1,
                operation: "watch_chat",
                payload: json!({"match_id": "m-watch", "text": "after-stop"}),
            })
            .unwrap();
        assert!(matches!(
            responses.recv_timeout(Duration::from_secs(5)).unwrap(),
            Response::CommandCompleted {
                id: 1,
                operation: "watch_chat"
            }
        ));

        stopping.store(true, Ordering::Release);
        drop(requests);
        worker.join().unwrap();
        let seen = close_lobby(address, lobby);
        let event_polls = seen
            .iter()
            .filter(|(head, _)| request_path(head).starts_with("/v1/events"))
            .count();
        assert_eq!(
            event_polls, 1,
            "expected Request::StopWatch to stop further /v1/events polls independently"
        );
    }
}
