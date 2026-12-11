//! Relay probing for a game's own lobby session (docs/en/lobby-protocol.md
//! "Relay probes").
//!
//! Fetches short-lived probe tickets from `/v1/relay/probes`, times the relays
//! with `crate::net::relay_probes` on a worker thread and reports with the
//! `relay_probes` command: at sign-in, every 15 minutes while idle in the
//! lobby, a minute after a pass that failed, and after a stream reconnect, a
//! recovered poll or the lobby clearing the session's reports, each of those
//! up to a minute later at random. A match cancels a pass. A launcher's session
//! the game adopts for a match is the launcher's to probe.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::HashSet;
use std::net::SocketAddrV4;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender, TryRecvError},
};

use base64::Engine;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Client, Response};
use crate::net::relay_probes::{PROBE_TICKET_LEN, ProbeResult, ProbeTarget, probe_relays};
use crate::util::time::{Duration, Instant};

/// The most relays one pass times, as many as the lobby takes in one report.
const MAX_PROBED_RELAYS: usize = 16;
/// Idle refresh cadence (half the lobby's 30-minute probe expiry).
const RELAY_PROBE_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// The least time from one pass's start to the next; a failed pass is tried
/// again after it.
const RELAY_PROBE_MIN_GAP: Duration = Duration::from_secs(60);
/// The most a re-probe after a reconnect, a recovered poll or cleared reports
/// waits at random, so the clients a lobby restart reconnects together do not
/// all ask for tickets in the same second.
const RELAY_PROBE_MAX_SPREAD: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
struct ProbeList {
    relays: Vec<RawProbeGrant>,
}

#[derive(Deserialize)]
struct RawProbeGrant {
    address: String,
    ticket: String,
    packet_key: String,
}

fn decode_target(raw: RawProbeGrant) -> Option<ProbeTarget> {
    let address: SocketAddrV4 = raw.address.parse().ok()?;
    let ticket_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(raw.ticket)
        .ok()?;
    let ticket: [u8; PROBE_TICKET_LEN] = ticket_bytes.try_into().ok()?;
    let key_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(raw.packet_key)
        .ok()?;
    let key: [u8; 32] = key_bytes.try_into().ok()?;
    Some(ProbeTarget::new(address, ticket, key))
}

/// What one pass came to.
#[derive(Debug, PartialEq, Eq)]
enum PassOutcome {
    /// A line for each relay, to report.
    Measured(Vec<ProbeResult>),
    /// The lobby listed no relay to time: nothing to report until the refresh.
    NoRelays,
    /// The lobby offers no probes (404): none for the rest of the session.
    Unoffered,
    /// The list request or the timing failed: try again after
    /// [`RELAY_PROBE_MIN_GAP`].
    Failed,
}

/// Fetches the probe tickets and times the relays they name.
fn run_pass(client: &Client, cancelled: &dyn Fn() -> bool) -> PassOutcome {
    let value = match client.request("/v1/relay/probes", None) {
        Ok(value) => value,
        Err(error) if error.status() == 404 => return PassOutcome::Unoffered,
        Err(error) => {
            log::debug!("Relay probe list request failed: status={}", error.status());
            return PassOutcome::Failed;
        }
    };
    let Ok(list) = serde_json::from_value::<ProbeList>(value) else {
        log::debug!("Relay probe list was malformed");
        return PassOutcome::Failed;
    };
    let mut seen = HashSet::new();
    let targets: Vec<ProbeTarget> = list
        .relays
        .into_iter()
        .filter_map(decode_target)
        .filter(|target| seen.insert(target.address()))
        .take(MAX_PROBED_RELAYS)
        .collect();
    if targets.is_empty() {
        return PassOutcome::NoRelays;
    }
    let measured = probe_relays(&targets, cancelled);
    if measured.is_empty() {
        PassOutcome::Failed
    } else {
        PassOutcome::Measured(measured)
    }
}

/// The `relay_probes` command that reports a pass.
fn report_body(request_id: String, after: u64, results: &[ProbeResult]) -> Value {
    json!({
        "request_id": request_id,
        "after": after,
        "operation": "relay_probes",
        "payload": { "relays": results },
    })
}

/// A random wait up to [`RELAY_PROBE_MAX_SPREAD`]; none without system
/// randomness.
fn spread() -> Duration {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        return Duration::ZERO;
    }
    let max = RELAY_PROBE_MAX_SPREAD.as_millis() as u64;
    Duration::from_millis(u64::from_le_bytes(bytes) % max)
}

/// One in-flight relay probe pass bound to a single sign-in bearer.
struct Prober {
    token: String,
    stop: Arc<AtomicBool>,
    outcome: Receiver<PassOutcome>,
}

impl Drop for Prober {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Prober {
    fn start(control: &Client) -> Option<Self> {
        let token = control.token.as_ref()?;
        let mut sibling = control.sibling();
        sibling.token = Some(token.clone());
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let stopping = Arc::clone(&control.stopping);
        let (sender, outcome) = mpsc::channel();
        std::thread::Builder::new()
            .name("vera-relay-probe".into())
            .spawn(move || {
                let cancelled =
                    || worker_stop.load(Ordering::Acquire) || stopping.load(Ordering::Acquire);
                if cancelled() {
                    return;
                }
                let outcome = run_pass(&sibling, &cancelled);
                if !cancelled() {
                    let _ = sender.send(outcome);
                }
            })
            .ok()?;
        Some(Self {
            token: token.clone(),
            stop,
            outcome,
        })
    }

    fn belongs_to(&self, client: &Client) -> bool {
        !client.abandoned && !client.watching && client.token.as_ref() == Some(&self.token)
    }

    /// The pass's outcome once it has ended; a worker that ended without one
    /// failed.
    fn finished(&self) -> Option<PassOutcome> {
        match self.outcome.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(PassOutcome::Failed),
        }
    }
}

/// When passes are due. Pure: every call is given the time.
#[derive(Default)]
struct ProbeSchedule {
    enabled: bool,
    /// When the next pass may start: the refresh, or sooner for a retry or a
    /// re-probe.
    due_at: Option<Instant>,
    last_started_at: Option<Instant>,
    stream_live: bool,
    stream_dropped: bool,
}

impl ProbeSchedule {
    fn reset(&mut self) {
        *self = Self::default();
    }

    /// Probing for a new session, its first pass due at once.
    fn enable(&mut self, now: Instant) {
        self.reset();
        self.enabled = true;
        self.due_at = Some(now);
    }

    /// A pass `spread` from now, though not within [`RELAY_PROBE_MIN_GAP`] of
    /// the last start. One already due sooner stays.
    fn request_reprobe(&mut self, now: Instant, spread: Duration) {
        if !self.enabled {
            return;
        }
        let mut at = now + spread;
        if let Some(last) = self.last_started_at {
            at = at.max(last + RELAY_PROBE_MIN_GAP);
        }
        self.due_at = Some(self.due_at.map_or(at, |due| due.min(at)));
    }

    /// Notes the event stream's state; true when it came back after it had
    /// been up and dropped since the last pass started.
    fn stream_returned(&mut self, streaming: bool) -> bool {
        if !self.enabled {
            return false;
        }
        let returned = streaming && self.stream_dropped;
        if streaming {
            self.stream_dropped = false;
        } else if self.stream_live {
            self.stream_dropped = true;
        }
        self.stream_live = streaming;
        returned
    }

    fn should_start(&self, now: Instant, in_flight: bool, can_probe: bool) -> bool {
        self.enabled && !in_flight && can_probe && self.due_at.is_some_and(|due| now >= due)
    }

    /// A pass started: the next is the refresh unless this one fails.
    fn mark_started(&mut self, now: Instant) {
        self.stream_dropped = false;
        self.last_started_at = Some(now);
        self.due_at = Some(now + RELAY_PROBE_INTERVAL);
    }

    /// The pass failed: the next starts [`RELAY_PROBE_MIN_GAP`] after it did.
    fn failed(&mut self, now: Instant) {
        self.request_reprobe(now, Duration::ZERO);
    }
}

/// Coordinates background UDP relay probing across a desktop lobby session.
pub(super) struct ProbeScheduler {
    schedule: ProbeSchedule,
    active: Option<Prober>,
    seq: u64,
}

impl ProbeScheduler {
    pub(super) fn new() -> Self {
        Self {
            schedule: ProbeSchedule::default(),
            active: None,
            seq: 0,
        }
    }

    fn session_alive(client: &Client) -> bool {
        client.token.is_some() && !client.abandoned && !client.watching
    }

    fn can_probe(client: &Client, failed_polls: u8) -> bool {
        Self::session_alive(client) && failed_polls == 0 && client.active_match.is_none()
    }

    fn start_probe(&mut self, client: &Client, now: Instant) {
        self.schedule.mark_started(now);
        self.active = Prober::start(client);
        if self.active.is_none() {
            self.schedule.failed(now);
        }
    }

    /// Cancels any in-flight probe and clears all session scheduling state.
    pub(super) fn reset(&mut self) {
        self.active = None;
        self.schedule.reset();
    }

    /// Starts probing for the game's own session when the lobby offers
    /// `relay_probes`, its first pass at once while idle.
    pub(super) fn on_sign_in(&mut self, client: &Client, features: &[String]) {
        self.active = None;
        let now = Instant::now();
        if features.iter().any(|feature| feature == "relay_probes") {
            self.schedule.enable(now);
        } else {
            self.schedule.reset();
        }
        if self
            .schedule
            .should_start(now, false, Self::can_probe(client, 0))
        {
            self.start_probe(client, now);
        }
    }

    /// Cancels an in-flight pass when a match starts; another follows the
    /// match.
    pub(super) fn on_hold_match(&mut self, in_match: bool) {
        if in_match && self.active.take().is_some() {
            self.schedule
                .request_reprobe(Instant::now(), Duration::ZERO);
        }
    }

    /// Lobby connectivity recovered after poll failures.
    pub(super) fn on_poll_recovered(&mut self) {
        self.schedule.request_reprobe(Instant::now(), spread());
    }

    /// Takes a finished pass's outcome and reports what it measured.
    pub(super) fn poll(&mut self, client: &mut Client, output: &Sender<Response>) {
        if self
            .active
            .as_ref()
            .is_some_and(|worker| !worker.belongs_to(client))
        {
            self.active = None;
        }
        let Some(outcome) = self.active.as_ref().and_then(Prober::finished) else {
            return;
        };
        self.active = None;
        let now = Instant::now();
        match outcome {
            PassOutcome::Measured(results) => self.report(client, output, &results, now),
            PassOutcome::NoRelays => {}
            PassOutcome::Unoffered => {
                log::info!("The lobby offers no relay probes; probing stops for this session");
                self.schedule.reset();
            }
            PassOutcome::Failed => self.schedule.failed(now),
        }
    }

    fn report(
        &mut self,
        client: &mut Client,
        output: &Sender<Response>,
        results: &[ProbeResult],
        now: Instant,
    ) {
        if !Self::session_alive(client) || client.active_match.is_some() {
            self.schedule.request_reprobe(now, Duration::ZERO);
            return;
        }
        self.seq = self.seq.wrapping_add(1);
        let request_id = format!("{}probe-{}", client.request_prefix, self.seq);
        let body = report_body(request_id, client.cursor, results);
        match client.request("/v1/commands", Some(&body)) {
            Ok(value) => {
                let _ = client.batch(value, output);
            }
            // The lobby refused the report itself: another would fare no better.
            Err(error) if error.status() == 400 => {
                log::warn!(
                    "The lobby refused a relay probe report; probing stops for this session"
                );
                self.schedule.reset();
            }
            Err(error) => {
                log::debug!("Relay probe report failed: status={}", error.status());
                self.schedule.failed(now);
            }
        }
    }

    /// Observes session/stream state and launches a pass when due and idle
    /// in the lobby.
    pub(super) fn advance(&mut self, client: &mut Client, streaming: bool, failed_polls: u8) {
        let cleared = std::mem::take(&mut client.probes_cleared);
        if !Self::session_alive(client) {
            self.reset();
            return;
        }
        let now = Instant::now();
        let returned = self.schedule.stream_returned(streaming);
        if cleared || returned {
            self.schedule.request_reprobe(now, spread());
        }
        if self.schedule.should_start(
            now,
            self.active.is_some(),
            Self::can_probe(client, failed_polls),
        ) {
            self.start_probe(client, now);
        }
    }
}

#[cfg(all(test, tests_app_services))]
mod tests {
    use super::*;

    fn enabled(now: Instant) -> ProbeSchedule {
        let mut schedule = ProbeSchedule::default();
        schedule.enable(now);
        schedule
    }

    #[test]
    fn disabled_schedule_never_starts_on_reconnect_or_elapsed_time() {
        let t0 = Instant::now();
        let mut schedule = ProbeSchedule::default();
        assert!(!schedule.should_start(t0, false, true));
        assert!(!schedule.stream_returned(true));
        assert!(!schedule.stream_returned(false));
        assert!(!schedule.stream_returned(true));
        schedule.request_reprobe(t0, Duration::ZERO);
        schedule.failed(t0);
        assert!(!schedule.should_start(t0 + Duration::from_secs(3600), false, true));
    }

    #[test]
    fn periodic_refresh_waits_for_interval_and_defers_while_busy_or_offline() {
        let t0 = Instant::now();
        let mut schedule = enabled(t0);
        assert!(schedule.should_start(t0, false, true));
        schedule.mark_started(t0);

        // Just before 15 minutes: not due yet.
        assert!(!schedule.should_start(
            t0 + RELAY_PROBE_INTERVAL - Duration::from_secs(1),
            false,
            true
        ));
        // At 15 minutes while offline or in-match: deferred without losing due state.
        assert!(!schedule.should_start(t0 + RELAY_PROBE_INTERVAL, false, false));
        assert!(!schedule.should_start(t0 + RELAY_PROBE_INTERVAL, true, true));
        // Once idle and online again: fires immediately and advances next deadline.
        let t1 = t0 + RELAY_PROBE_INTERVAL + Duration::from_secs(5);
        assert!(schedule.should_start(t1, false, true));
        schedule.mark_started(t1);
        assert!(!schedule.should_start(t1 + Duration::from_secs(60), false, true));
        assert!(schedule.should_start(t1 + RELAY_PROBE_INTERVAL, false, true));
    }

    /// A sign-in pass that failed (a 429, a dropped connection) is tried
    /// again a minute after it started, not at the 15-minute refresh.
    #[test]
    fn a_failed_pass_is_tried_again_after_the_minimum_gap() {
        let t0 = Instant::now();
        let mut schedule = enabled(t0);
        schedule.mark_started(t0);
        schedule.failed(t0 + Duration::from_secs(2));
        assert!(!schedule.should_start(
            t0 + RELAY_PROBE_MIN_GAP - Duration::from_secs(1),
            false,
            true
        ));
        assert!(schedule.should_start(t0 + RELAY_PROBE_MIN_GAP, false, true));
        let t1 = t0 + RELAY_PROBE_MIN_GAP;
        schedule.mark_started(t1);
        // A pass that succeeds goes back to the refresh.
        assert!(!schedule.should_start(t1 + RELAY_PROBE_MIN_GAP, false, true));
        assert!(schedule.should_start(t1 + RELAY_PROBE_INTERVAL, false, true));
    }

    #[test]
    fn stream_reconnect_waits_for_its_spread_and_the_minimum_gap() {
        let t0 = Instant::now();
        let mut schedule = enabled(t0);
        schedule.mark_started(t0);

        // First connect does not trigger a duplicate probe.
        assert!(!schedule.stream_returned(true));
        assert!(!schedule.should_start(t0 + Duration::from_secs(120), false, true));

        // A drop and a quick reconnect: the pass waits for its random spread,
        // and never comes within the minimum gap of the last one.
        assert!(!schedule.stream_returned(false));
        assert!(schedule.stream_returned(true));
        schedule.request_reprobe(t0 + Duration::from_secs(5), Duration::from_secs(10));
        assert!(!schedule.should_start(t0 + Duration::from_secs(59), false, true));
        assert!(schedule.should_start(t0 + RELAY_PROBE_MIN_GAP, false, true));

        let t1 = t0 + Duration::from_secs(600);
        schedule.mark_started(t1);
        assert!(!schedule.stream_returned(false));
        assert!(schedule.stream_returned(true));
        schedule.request_reprobe(t1 + Duration::from_secs(120), Duration::from_secs(30));
        assert!(!schedule.should_start(t1 + Duration::from_secs(149), false, true));
        assert!(schedule.should_start(t1 + Duration::from_secs(150), false, true));
        // The reconnect pass pushed the refresh out a full interval from its start.
        let t2 = t1 + Duration::from_secs(150);
        schedule.mark_started(t2);
        assert!(!schedule.should_start(t1 + RELAY_PROBE_INTERVAL, false, true));
        assert!(schedule.should_start(t2 + RELAY_PROBE_INTERVAL, false, true));
    }

    #[test]
    fn poll_recovery_then_ws_reconnect_does_not_double_probe() {
        let t0 = Instant::now();
        let mut schedule = enabled(t0);
        schedule.mark_started(t0);

        // Live stream drops; HTTP poll recovers before WS finishes reconnecting.
        assert!(!schedule.stream_returned(true));
        assert!(!schedule.stream_returned(false));
        let t1 = t0 + Duration::from_secs(90);
        schedule.request_reprobe(t1, Duration::ZERO);
        assert!(schedule.should_start(t1, false, true));
        schedule.mark_started(t1);

        // Intervening 50 ms ticks while WS is still reconnecting must not re-arm.
        assert!(!schedule.stream_returned(false));
        assert!(!schedule.stream_returned(false));

        // Seconds later WS comes back up; no duplicate probe should queue.
        assert!(!schedule.stream_returned(true));
        let t2 = t1 + RELAY_PROBE_MIN_GAP + Duration::from_secs(5);
        assert!(!schedule.should_start(t2, false, true));

        // A genuinely new drop after WS returned live still arms a reconnect probe.
        assert!(!schedule.stream_returned(false));
        assert!(schedule.stream_returned(true));
    }

    #[test]
    fn a_reprobe_due_during_a_match_waits_for_it_and_reset_clears_state() {
        let t0 = Instant::now();
        let mut schedule = enabled(t0);
        schedule.mark_started(t0);
        // A pass the match cancelled, or reports the lobby cleared.
        schedule.request_reprobe(t0 + Duration::from_secs(10), Duration::ZERO);

        // Blocked while in a match (`can_probe = false`).
        let t1 = t0 + Duration::from_secs(120);
        assert!(!schedule.should_start(t1, false, false));
        // Fires immediately once back in the lobby.
        assert!(schedule.should_start(t1, false, true));

        // A later re-probe never moves one already due sooner.
        schedule.request_reprobe(t1, Duration::from_secs(50));
        assert!(schedule.should_start(t1, false, true));

        // Reset clears enabled and all pending triggers.
        schedule.reset();
        assert!(!schedule.should_start(t1 + RELAY_PROBE_INTERVAL, false, true));
    }

    #[test]
    fn spread_stays_below_its_bound() {
        for _ in 0..64 {
            assert!(spread() < RELAY_PROBE_MAX_SPREAD);
        }
    }

    /// The lobby's tests (service.test.js `CLIENT_PROBE_PAYLOAD`) check this
    /// payload against its `relay_probes` validator.
    #[test]
    fn relay_probes_body_matches_the_lobby_golden() {
        const CLIENT_PROBE_PAYLOAD: &str = concat!(
            r#"{"relays":[{"address":"192.0.2.10:42000","rtt_ms":23,"jitter_ms":4,"sent":10,"received":9},"#,
            r#"{"address":"192.0.2.40:42000","rtt_ms":null,"jitter_ms":null,"sent":10,"received":0}]}"#,
        );
        let results = [
            ProbeResult {
                address: "192.0.2.10:42000".into(),
                rtt_ms: Some(23),
                jitter_ms: Some(4),
                sent: 10,
                received: 9,
            },
            ProbeResult {
                address: "192.0.2.40:42000".into(),
                rtt_ms: None,
                jitter_ms: None,
                sent: 10,
                received: 0,
            },
        ];
        let body = report_body("g0123456789abcdef-probe-3".into(), 41, &results);
        assert_eq!(
            body,
            json!({
                "request_id": "g0123456789abcdef-probe-3",
                "after": 41,
                "operation": "relay_probes",
                "payload": serde_json::from_str::<Value>(CLIENT_PROBE_PAYLOAD).unwrap(),
            })
        );
    }

    #[test]
    fn decode_target_accepts_valid_grant_and_rejects_malformed_inputs() {
        let valid_ticket =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0x11u8; PROBE_TICKET_LEN]);
        let valid_key = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0x22u8; 32]);
        assert!(
            decode_target(RawProbeGrant {
                address: "203.0.113.10:42000".into(),
                ticket: valid_ticket.clone(),
                packet_key: valid_key.clone(),
            })
            .is_some()
        );
        // Reject IPv6, truncated ticket, wrong key length, and invalid base64.
        assert!(
            decode_target(RawProbeGrant {
                address: "[::1]:42000".into(),
                ticket: valid_ticket.clone(),
                packet_key: valid_key.clone(),
            })
            .is_none()
        );
        assert!(
            decode_target(RawProbeGrant {
                address: "203.0.113.10:42000".into(),
                ticket: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0u8; 10]),
                packet_key: valid_key,
            })
            .is_none()
        );
        assert!(
            decode_target(RawProbeGrant {
                address: "203.0.113.10:42000".into(),
                ticket: valid_ticket.clone(),
                packet_key: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0x22u8; 16]),
            })
            .is_none()
        );
        assert!(
            decode_target(RawProbeGrant {
                address: "203.0.113.10:42000".into(),
                ticket: valid_ticket,
                packet_key: "not_valid_base64!!!".into(),
            })
            .is_none()
        );
    }
}
