//! Signing in to the lobby with a launcher's ticket, so a
//! player the launcher signed in (an account, one with no game password too,
//! or a guest name) goes online without typing anything.
//!
//! At start-up [`start`] exchanges the launch ticket (`util::launch_ticket`,
//! 60 seconds, single use) in the background for a sign-in token at
//! `POST <lobby>/v1/sign-in-tokens`, only with the lobby the launcher pointed
//! the game at. The name and token are kept in memory for this run, never in
//! `Account.json`, never logged. The first online visit then signs in with
//! them straight to the lobby ([`offer`]); after the player leaves online the
//! sign-in form offers the launcher's name like a remembered sign-in, which
//! Play takes without a password ([`credential`]). A ticket that could not be
//! exchanged, or a sign-in the lobby refused, opens the normal sign-in form
//! with a note, and the launcher's sign-in is dropped for the rest of the run;
//! unticking Remember password drops it too.

use crate::util::time::{Duration, Instant};
use serde_json::{Value, json};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// What the exchange gave: the name to sign in as and the token that signs
/// in as it. Holds a secret, so it has no Debug.
pub(super) struct SignIn {
    lobby: String,
    name: String,
    token: String,
    account: bool,
}

enum State {
    /// No launcher sign-in, or none left.
    Idle,
    /// The exchange is under way.
    Pending { lobby: String },
    Ready(SignIn),
    /// The exchange failed: the next online visit says so once.
    Failed { lobby: String },
}

/// What the launcher's sign-in offers an online visit to `lobby`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Offer {
    /// Sign in as this name now, without the sign-in form.
    Auto(String),
    /// The launcher's sign-in did not work: the sign-in form, with a note.
    Failed,
    /// Nothing from the launcher: the sign-in form as usual.
    None,
}

struct Slot {
    state: State,
    /// The next visit signs in by itself; leaving online turns it off.
    auto: bool,
}

impl Slot {
    const fn new() -> Self {
        Self {
            state: State::Idle,
            auto: true,
        }
    }

    fn pending(&self) -> bool {
        matches!(self.state, State::Pending { .. })
    }

    fn finish(&mut self, result: Option<SignIn>) {
        let State::Pending { lobby } = &self.state else {
            return;
        };
        self.state = match result {
            Some(sign_in) => State::Ready(sign_in),
            None => State::Failed {
                lobby: lobby.clone(),
            },
        };
    }

    fn ready(&self, lobby: &str) -> Option<&SignIn> {
        match &self.state {
            State::Ready(sign_in) if same_lobby(&sign_in.lobby, lobby) => Some(sign_in),
            _ => None,
        }
    }

    fn offer(&mut self, lobby: &str) -> Offer {
        let offer = match &self.state {
            State::Ready(sign_in) if self.auto && same_lobby(&sign_in.lobby, lobby) => {
                Offer::Auto(sign_in.name.clone())
            }
            State::Failed { lobby: failed } if same_lobby(failed, lobby) => Offer::Failed,
            // Still exchanging after the wait: as good as failed for this visit.
            State::Pending { lobby: pending } if same_lobby(pending, lobby) => Offer::Failed,
            _ => Offer::None,
        };
        if offer == Offer::Failed {
            self.state = State::Idle;
        }
        offer
    }

    fn credential(&self, lobby: &str, nickname: &str) -> Option<String> {
        self.ready(lobby)
            .filter(|sign_in| sign_in.name.eq_ignore_ascii_case(nickname))
            .map(|sign_in| sign_in.token.clone())
    }
}

fn same_lobby(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Process-lifetime owner of the launcher's one-shot sign-in ticket exchange
/// and in-memory sign-in token (`FrontendState::launcher_sign_in`).
pub(crate) struct LauncherSignIn {
    shared: Arc<(Mutex<Slot>, Condvar)>,
}

impl Default for LauncherSignIn {
    fn default() -> Self {
        Self {
            shared: Arc::new((Mutex::new(Slot::new()), Condvar::new())),
        }
    }
}

/// How long an online visit waits for an exchange still under way.
const VISIT_WAIT: Duration = Duration::from_secs(5);
/// The exchange's own limit, as the lobby worker's requests.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
const EXCHANGE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(12);

impl LauncherSignIn {
    fn slot(&self) -> MutexGuard<'_, Slot> {
        self.shared.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Exchange the launcher's ticket, if the game was started with one, in the
    /// background: only with the lobby the launcher pointed the game at (the one
    /// that minted it), and for the edition this run plays.
    pub(crate) fn start() -> Self {
        let owner = Self::default();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            let Some(ticket) = crate::util::launch_ticket::take() else {
                return owner;
            };
            let lobby = match super::lobby_base_url() {
                Ok(lobby) if same_lobby(&lobby, &ticket.lobby) => {
                    lobby.trim_end_matches('/').to_owned()
                }
                _ => {
                    log::warn!(
                        "The launcher's sign-in is for a lobby this game cannot use; it is ignored"
                    );
                    return owner;
                }
            };
            let edition = if crate::util::ra2_launch::enabled() {
                "ra2"
            } else {
                "yr"
            };
            owner.slot().state = State::Pending {
                lobby: lobby.clone(),
            };
            let shared = Arc::clone(&owner.shared);
            let spawned = std::thread::Builder::new()
                .name("vera-launcher-sign-in".into())
                .spawn(move || {
                    let result = exchange(&lobby, &ticket.ticket, edition);
                    match &result {
                        Some(sign_in) => log::info!(
                            "Launcher sign-in ready for {} ({})",
                            sign_in.name,
                            if sign_in.account { "account" } else { "guest" }
                        ),
                        None => log::warn!("The launcher's sign-in did not work"),
                    }
                    shared
                        .0
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .finish(result);
                    shared.1.notify_all();
                });
            if spawned.is_err() {
                log::warn!("Could not start the launcher's sign-in");
                owner.slot().finish(None);
            }
        }
        owner
    }

    /// What the launcher's sign-in offers an online visit to `lobby`, waiting a
    /// little for an exchange still under way.
    pub(super) fn offer(&self, lobby: &str) -> Offer {
        let mut slot = self.slot();
        let deadline = Instant::now() + VISIT_WAIT;
        while slot.pending() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            slot = self
                .shared
                .1
                .wait_timeout(slot, left.into())
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        slot.offer(lobby)
    }

    /// The launcher's name on `lobby`, which the sign-in form offers like a
    /// remembered sign-in.
    pub(super) fn name(&self, lobby: &str) -> Option<String> {
        self.slot().ready(lobby).map(|sign_in| sign_in.name.clone())
    }

    /// The launcher's token for `nickname` on `lobby`, which a sign-in with no
    /// password uses.
    pub(super) fn credential(&self, lobby: &str, nickname: &str) -> Option<String> {
        self.slot().credential(lobby, nickname)
    }

    /// The player left online: the next visit shows the sign-in form, which
    /// still offers the launcher's name.
    pub(super) fn signed_out(&self) {
        self.slot().auto = false;
    }

    /// The lobby refused the launcher's sign-in, or the player unticked Remember
    /// password for it: no launcher sign-in for the rest of this run.
    pub(super) fn forget(&self) {
        self.slot().state = State::Idle;
    }
}

/// `POST /v1/sign-in-tokens`; any failure is `None` (the lobby says nothing
/// more for a bad ticket, and the reason may not name the ticket).
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn exchange(lobby: &str, ticket: &str, edition: &str) -> Option<SignIn> {
    use std::io::Read;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        // A lobby that is not https passed `lobby_base_url` only in a local test build.
        .https_only(lobby.starts_with("https://"))
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(EXCHANGE_TIMEOUT))
        .build()
        .into();
    let mut response = agent
        .post(format!("{lobby}/v1/sign-in-tokens"))
        .header("User-Agent", super::http::USER_AGENT)
        .header("Vera-Version", env!("CARGO_PKG_VERSION"))
        .send_json(request_body(ticket, edition))
        .ok()?;
    if response.status().as_u16() != 200 {
        log::warn!(
            "The lobby refused the launcher's sign-in ({})",
            response.status().as_u16()
        );
        return None;
    }
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(64 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    parse(lobby, &serde_json::from_slice(&bytes).ok()?)
}

fn request_body(ticket: &str, edition: &str) -> Value {
    json!({ "launch_ticket": ticket, "edition": edition })
}

/// The lobby's answer, when it names a valid name and token.
fn parse(lobby: &str, body: &Value) -> Option<SignIn> {
    let name = body["nickname"].as_str()?;
    let token = body["sign_in_token"].as_str()?;
    let valid_name = (1..=24).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid_name || !crate::app::persistence::account::valid_token(token) {
        return None;
    }
    Some(SignIn {
        lobby: lobby.to_owned(),
        name: name.to_owned(),
        token: token.to_owned(),
        account: body["account"].as_bool().unwrap_or(false),
    })
}

/// What a failed sign-in says: the launcher's note first when the sign-in
/// was the launcher's, then the lobby's reason.
pub(super) fn note(launcher: bool, message: &str) -> String {
    if !launcher {
        return message.to_owned();
    }
    let note = crate::i18n::tr("VERA:LauncherSignInFailed");
    if message.trim().is_empty() {
        note
    } else {
        format!("{note}\n{message}")
    }
}

/// The note alone, for a ticket that could not be exchanged.
pub(crate) fn failed_note() -> String {
    note(true, "")
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    const LOBBY: &str = "https://lobby.example";
    const TOKEN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJ0123-_9";

    fn ready(name: &str) -> Slot {
        let mut slot = Slot::new();
        slot.state = State::Pending {
            lobby: LOBBY.into(),
        };
        slot.finish(parse(
            LOBBY,
            &json!({"nickname": name, "sign_in_token": TOKEN, "account": true}),
        ));
        slot
    }

    #[test]
    fn the_exchange_sends_the_ticket_and_this_runs_edition() {
        assert_eq!(
            request_body("ticket", "ra2"),
            json!({"launch_ticket": "ticket", "edition": "ra2"})
        );
    }

    #[test]
    fn only_a_valid_name_and_token_are_kept() {
        let good = parse(
            LOBBY,
            &json!({"nickname": "Commander", "sign_in_token": TOKEN, "account": true}),
        )
        .unwrap();
        assert_eq!(good.name, "Commander");
        assert!(good.account);
        let guest = parse(LOBBY, &json!({"nickname": "Rookie", "sign_in_token": TOKEN})).unwrap();
        assert!(!guest.account);
        for bad in [
            json!({"nickname": "Commander", "sign_in_token": "short"}),
            json!({"nickname": "bad name", "sign_in_token": TOKEN}),
            json!({"nickname": "", "sign_in_token": TOKEN}),
            json!({"nickname": "a".repeat(25), "sign_in_token": TOKEN}),
            json!({"sign_in_token": TOKEN}),
            json!({"error": {"code": "invalid_ticket"}}),
        ] {
            assert!(parse(LOBBY, &bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_first_visit_signs_in_by_itself_and_later_ones_offer_the_name() {
        let mut slot = ready("Commander");
        assert_eq!(slot.offer(LOBBY), Offer::Auto("Commander".into()));
        assert_eq!(slot.offer("https://lobby.example/"), Offer::Auto("Commander".into()));
        // Another lobby knows nothing of it.
        assert_eq!(slot.offer("https://lobby.vera20k.org"), Offer::None);
        assert_eq!(slot.credential("https://lobby.vera20k.org", "Commander"), None);
        // Left online: the form, with the launcher's name and token still on offer.
        slot.auto = false;
        assert_eq!(slot.offer(LOBBY), Offer::None);
        assert_eq!(slot.credential(LOBBY, "commander").as_deref(), Some(TOKEN));
        assert_eq!(slot.credential(LOBBY, "alice"), None);
    }

    #[test]
    fn a_failed_exchange_shows_its_note_once() {
        let mut slot = Slot::new();
        slot.state = State::Pending {
            lobby: LOBBY.into(),
        };
        slot.finish(None);
        assert_eq!(slot.offer("https://lobby.vera20k.org"), Offer::None);
        assert_eq!(slot.offer(LOBBY), Offer::Failed);
        assert_eq!(slot.offer(LOBBY), Offer::None);
    }

    #[test]
    fn an_exchange_that_outlives_the_wait_counts_as_failed() {
        let mut slot = Slot::new();
        slot.state = State::Pending {
            lobby: LOBBY.into(),
        };
        assert_eq!(slot.offer(LOBBY), Offer::Failed);
        // Its late answer finds nothing waiting.
        slot.finish(parse(
            LOBBY,
            &json!({"nickname": "Commander", "sign_in_token": TOKEN}),
        ));
        assert_eq!(slot.offer(LOBBY), Offer::None);
        assert_eq!(slot.credential(LOBBY, "Commander"), None);
    }

    #[test]
    fn a_failure_says_it_was_the_launchers_sign_in() {
        assert_eq!(note(false, "That name is taken."), "That name is taken.");
        let launcher = note(true, "That name is taken.");
        assert!(launcher.ends_with("\nThat name is taken."), "{launcher}");
        assert!(!launcher.starts_with("That name"), "{launcher}");
        assert!(!failed_note().contains('\n'));
    }

    #[test]
    fn without_a_ticket_nothing_is_offered() {
        let mut slot = Slot::new();
        assert_eq!(slot.offer(LOBBY), Offer::None);
        assert_eq!(slot.credential(LOBBY, "Commander"), None);
    }
}
