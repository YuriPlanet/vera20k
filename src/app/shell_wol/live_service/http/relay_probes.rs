//! Background relay latency probe scheduler and worker for desktop lobby sessions.
//!
//! Fetches short-lived probe tickets from `/v1/relay/probes`, runs the UDP
//! `HELLO -> CHALLENGE` probe in `crate::net::relay_probes`, submits summaries
//! via `relay_probes`, and schedules periodic idle refreshes plus reconnect
//! re-probes without disturbing active matches.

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
use serde_json::json;

use super::{Client, Response};
use crate::net::relay_probes::{PROBE_TICKET_LEN, ProbeResult, ProbeTarget, probe_relays};
use crate::util::time::{Duration, Instant};

/// Maximum relays accepted from `/v1/relay/probes`.
const MAX_PROBED_RELAYS: usize = 16;
/// Idle refresh cadence (half the lobby's 30-minute probe expiry).
const RELAY_PROBE_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// Minimum gap between reconnect-triggered probes to avoid burst storms.
const RELAY_PROBE_MIN_GAP: Duration = Duration::from_secs(60);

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

enum PollOutcome {
    Pending,
    Finished(Vec<ProbeResult>),
    Done,
}

/// One in-flight relay probe pass bound to a single sign-in bearer.
struct Prober {
    token: String,
    stop: Arc<AtomicBool>,
    results: Receiver<Vec<ProbeResult>>,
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
        let (sender, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("vera-relay-probe".into())
            .spawn(move || {
                let cancelled =
                    || worker_stop.load(Ordering::Acquire) || stopping.load(Ordering::Acquire);
                if cancelled() {
                    return;
                }
                let Ok(value) = sibling.request("/v1/relay/probes", None) else {
                    log::debug!("Relay probe list request did not succeed");
                    return;
                };
                if cancelled() {
                    return;
                }
                let Ok(list) = serde_json::from_value::<ProbeList>(value) else {
                    log::debug!("Relay probe list was malformed");
                    return;
                };
                let mut seen = HashSet::new();
                let targets: Vec<ProbeTarget> = list
                    .relays
                    .into_iter()
                    .filter(|raw| seen.insert(raw.address.clone()))
                    .take(MAX_PROBED_RELAYS)
                    .filter_map(decode_target)
                    .collect();
                if targets.is_empty() {
                    return;
                }
                let measured = probe_relays(&targets, &cancelled);
                if !cancelled() && !measured.is_empty() {
                    let _ = sender.send(measured);
                }
            })
            .ok()?;
        Some(Self {
            token: token.clone(),
            stop,
            results,
        })
    }

    fn belongs_to(&self, client: &Client) -> bool {
        !client.abandoned && !client.watching && client.token.as_ref() == Some(&self.token)
    }

    fn poll(&self) -> PollOutcome {
        match self.results.try_recv() {
            Ok(results) => PollOutcome::Finished(results),
            Err(TryRecvError::Empty) => PollOutcome::Pending,
            Err(TryRecvError::Disconnected) => PollOutcome::Done,
        }
    }
}

/// Pure, deterministic timing and reconnect state for relay probing.
#[derive(Default)]
struct ProbeSchedule {
    enabled: bool,
    next_periodic_at: Option<Instant>,
    last_started_at: Option<Instant>,
    stream_live: bool,
    stream_dropped: bool,
    needs_reprobe: bool,
}

impl ProbeSchedule {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn enable(&mut self, enabled: bool) {
        self.reset();
        self.enabled = enabled;
        self.needs_reprobe = enabled;
    }

    fn request_reprobe(&mut self) {
        if self.enabled {
            self.needs_reprobe = true;
        }
    }

    fn observe_stream(&mut self, streaming: bool) {
        if !self.enabled {
            return;
        }
        if streaming {
            if self.stream_dropped {
                self.needs_reprobe = true;
                self.stream_dropped = false;
            }
        } else if self.stream_live {
            self.stream_dropped = true;
        }
        self.stream_live = streaming;
    }

    fn should_start(&self, now: Instant, in_flight: bool, can_probe: bool) -> bool {
        if !self.enabled || in_flight || !can_probe {
            return false;
        }
        let periodic_due = self.next_periodic_at.is_some_and(|due| now >= due);
        let reconnect_due = self.needs_reprobe
            && self
                .last_started_at
                .is_none_or(|last| now.saturating_duration_since(last) >= RELAY_PROBE_MIN_GAP);
        periodic_due || reconnect_due
    }

    fn mark_started(&mut self, now: Instant) {
        self.needs_reprobe = false;
        self.stream_dropped = false;
        self.last_started_at = Some(now);
        self.next_periodic_at = Some(now + RELAY_PROBE_INTERVAL);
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
    }

    /// Cancels any in-flight probe and clears all session scheduling state.
    pub(super) fn reset(&mut self) {
        self.active = None;
        self.schedule.reset();
    }

    /// Initializes probing after sign-in, launching the initial pass immediately
    /// when the lobby advertises `relay_probes` and the session is idle.
    pub(super) fn on_sign_in(&mut self, client: &Client, features: &[String]) {
        self.active = None;
        let enabled = features.iter().any(|feature| feature == "relay_probes");
        self.schedule.enable(enabled);
        if enabled && Self::can_probe(client, 0) {
            self.start_probe(client, Instant::now());
        }
    }

    /// Cancels an in-flight probe when entering a match, re-arming a post-match
    /// retry if an unfinished pass was interrupted while keeping any already
    /// pending refresh triggers intact.
    pub(super) fn on_hold_match(&mut self, in_match: bool) {
        if in_match && self.active.take().is_some() {
            self.schedule.request_reprobe();
        }
    }

    /// Marks that lobby connectivity recovered after poll failures.
    pub(super) fn on_poll_recovered(&mut self) {
        self.schedule.request_reprobe();
    }

    /// Polls any in-flight probe worker and submits completed measurements.
    pub(super) fn poll(&mut self, client: &mut Client, output: &Sender<Response>) {
        if self
            .active
            .as_ref()
            .is_some_and(|worker| !worker.belongs_to(client))
        {
            self.active = None;
        }
        let Some(active) = self.active.as_ref() else {
            return;
        };
        match active.poll() {
            PollOutcome::Pending => {}
            PollOutcome::Done => self.active = None,
            PollOutcome::Finished(results) => {
                self.active = None;
                if Self::session_alive(client) && client.active_match.is_none() {
                    self.seq = self.seq.wrapping_add(1);
                    let body = json!({
                        "request_id": format!("probe-{}", self.seq),
                        "after": client.cursor,
                        "operation": "relay_probes",
                        "payload": { "relays": results }
                    });
                    match client.request("/v1/commands", Some(&body)) {
                        Ok(value) => {
                            let _ = client.batch(value, output);
                        }
                        Err(error) => {
                            log::debug!(
                                "Relay probe report skipped: status={}",
                                error.status()
                            );
                        }
                    }
                }
            }
        }
    }

    /// Observes session/stream state and launches a periodic or reconnect probe
    /// when due and idle in the lobby.
    pub(super) fn advance(&mut self, client: &Client, streaming: bool, failed_polls: u8) {
        if !Self::session_alive(client) {
            self.reset();
            return;
        }
        self.schedule.observe_stream(streaming);
        let now = Instant::now();
        if self
            .schedule
            .should_start(now, self.active.is_some(), Self::can_probe(client, failed_polls))
        {
            self.start_probe(client, now);
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn disabled_schedule_never_starts_on_reconnect_or_elapsed_time() {
        let t0 = Instant::now();
        let mut schedule = ProbeSchedule::default();
        schedule.enable(false);
        assert!(!schedule.should_start(t0, false, true));
        schedule.observe_stream(true);
        schedule.observe_stream(false);
        schedule.observe_stream(true);
        schedule.request_reprobe();
        assert!(!schedule.should_start(t0 + Duration::from_secs(3600), false, true));
    }

    #[test]
    fn periodic_refresh_waits_for_interval_and_defers_while_busy_or_offline() {
        let t0 = Instant::now();
        let mut schedule = ProbeSchedule::default();
        schedule.enable(true);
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

    #[test]
    fn stream_reconnect_respects_cooldown_and_resets_periodic_deadline() {
        let t0 = Instant::now();
        let mut schedule = ProbeSchedule::default();
        schedule.enable(true);
        schedule.mark_started(t0);

        // First connect does not trigger a duplicate probe.
        schedule.observe_stream(true);
        assert!(!schedule.should_start(t0 + Duration::from_secs(120), false, true));

        // Drop and quick reconnect within the 60 s cooldown defers until cooldown expires.
        schedule.observe_stream(false);
        schedule.observe_stream(true);
        assert!(!schedule.should_start(t0 + Duration::from_secs(20), false, true));
        assert!(!schedule.should_start(t0 + Duration::from_secs(59), false, true));

        let t1 = t0 + RELAY_PROBE_MIN_GAP;
        assert!(schedule.should_start(t1, false, true));
        schedule.mark_started(t1);

        // Reconnect probe pushed the periodic deadline out by a full interval from t1.
        assert!(!schedule.should_start(t0 + RELAY_PROBE_INTERVAL, false, true));
        assert!(schedule.should_start(t1 + RELAY_PROBE_INTERVAL, false, true));
    }

    #[test]
    fn poll_recovery_then_ws_reconnect_does_not_double_probe() {
        let t0 = Instant::now();
        let mut schedule = ProbeSchedule::default();
        schedule.enable(true);
        schedule.mark_started(t0);

        // Live stream drops; HTTP poll recovers before WS finishes reconnecting.
        schedule.observe_stream(true);
        schedule.observe_stream(false);
        schedule.request_reprobe();

        let t1 = t0 + Duration::from_secs(90);
        assert!(schedule.should_start(t1, false, true));
        schedule.mark_started(t1);

        // Intervening 50 ms ticks while WS is still reconnecting must not re-arm stream_dropped.
        schedule.observe_stream(false);
        schedule.observe_stream(false);

        // Seconds later WS comes back up; no duplicate probe should queue.
        schedule.observe_stream(true);
        let t2 = t1 + RELAY_PROBE_MIN_GAP + Duration::from_secs(5);
        assert!(!schedule.should_start(t2, false, true));

        // A genuinely new drop after WS returned live still arms a reconnect probe.
        schedule.observe_stream(false);
        schedule.observe_stream(true);
        assert!(schedule.should_start(t2, false, true));
    }

    #[test]
    fn reconnect_during_match_defers_until_match_ends_and_reset_clears_state() {
        let t0 = Instant::now();
        let mut schedule = ProbeSchedule::default();
        schedule.enable(true);
        schedule.mark_started(t0);

        schedule.observe_stream(true);
        schedule.observe_stream(false);
        schedule.observe_stream(true);

        // Blocked while in a match (`can_probe = false`).
        let t1 = t0 + Duration::from_secs(120);
        assert!(!schedule.should_start(t1, false, false));
        // Fires immediately once back in the lobby.
        assert!(schedule.should_start(t1, false, true));

        // Reset clears enabled and all pending triggers.
        schedule.reset();
        assert!(!schedule.should_start(t1 + RELAY_PROBE_INTERVAL, false, true));
    }

    #[test]
    fn decode_target_accepts_valid_grant_and_rejects_malformed_inputs() {
        let valid_ticket = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0x11u8; PROBE_TICKET_LEN]);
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
