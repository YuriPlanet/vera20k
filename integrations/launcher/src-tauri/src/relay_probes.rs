//! Live UDP relay latency and packet-loss probing for the desktop launcher.
//!
//! Uses the relay's stateless envelope v3 HELLO -> CHALLENGE handshake with
//! short-lived zero-room watch tickets returned by `GET /v1/relay/probes`,
//! then submits results via `relay_probes` so the lobby routes matches and
//! room-list pings using real network measurements (the game's
//! docs/en/lobby-protocol.md "Relay probes"). It times relays as the game's
//! own probe does, and its envelopes match the relay's bytes (the golden
//! vectors below, which the game's tests seal with the relay's own code).

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use ring::hmac;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const ENVELOPE_VERSION: u8 = 3;
const KIND_HELLO: u8 = 0;
const KIND_CHALLENGE: u8 = 0;
const HEADER_LEN: usize = 9;
const HOP_TAG_LEN: usize = 4;
const TICKET_LEN: usize = 98;
const CHALLENGE_COOKIE_LEN: usize = 40;
const MAX_DATAGRAM: usize = HEADER_LEN + 720 + HOP_TAG_LEN;
const CLIENT_DOMAIN: &[u8] = b"VERA20k relay client v3\0";
const SERVER_DOMAIN: &[u8] = b"VERA20k relay server v3\0";

/// HELLOs sent to each relay in one pass. At [`PROBE_INTERVAL`] apart at
/// most seven fall in any second, within the relay's eight handshakes a
/// second for one watcher, which a probe ticket is.
const PROBE_ATTEMPTS: u8 = 10;
/// The least time between two HELLOs to one relay. A late round is not made
/// up for: the next still waits this long after it.
const PROBE_INTERVAL: Duration = Duration::from_millis(150);
const TAIL_WAIT: Duration = Duration::from_millis(600);
const MAX_READ_SLICE: Duration = Duration::from_millis(25);
/// The most relays one pass times, as many as the lobby takes in one report.
pub const MAX_PROBED_RELAYS: usize = 16;
const MAX_REPORTED_RTT_MS: u32 = 2000;

/// Idle refresh cadence (half the lobby's 30-minute probe expiry).
const RELAY_PROBE_INTERVAL: Duration = Duration::from_secs(15 * 60);
/// The least time from one pass's start to the next; a failed pass is tried
/// again after it.
const RELAY_PROBE_MIN_GAP: Duration = Duration::from_secs(60);
/// The most a re-probe after a reconnect or cleared reports waits at random,
/// so the launchers a lobby restart reconnects together do not all ask for
/// tickets in the same second.
const RELAY_PROBE_MAX_SPREAD: Duration = Duration::from_secs(60);
/// The lobby dropped the session's probe reports: time the relays again.
const PROBES_CLEARED: &str = "relay_probes_cleared";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbeResult {
    pub address: String,
    pub rtt_ms: Option<u32>,
    pub jitter_ms: Option<u32>,
    pub sent: u8,
    pub received: u8,
}

#[derive(Deserialize)]
pub struct ProbeListResponse {
    pub relays: Vec<RawProbeGrant>,
}

#[derive(Deserialize)]
pub struct RawProbeGrant {
    pub address: String,
    pub ticket: String,
    pub packet_key: String,
}

pub struct ProbeTarget {
    address: SocketAddrV4,
    ticket: [u8; TICKET_LEN],
    key: hmac::Key,
}

impl ProbeTarget {
    pub fn address(&self) -> SocketAddrV4 {
        self.address
    }

    pub fn decode(raw: RawProbeGrant) -> Option<Self> {
        let address: SocketAddrV4 = raw.address.parse().ok()?;
        let ticket_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(raw.ticket)
            .ok()?;
        let ticket: [u8; TICKET_LEN] = ticket_bytes.try_into().ok()?;
        let key_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(raw.packet_key)
            .ok()?;
        let key: [u8; 32] = key_bytes.try_into().ok()?;
        Some(Self {
            address,
            ticket,
            key: hmac::Key::new(hmac::HMAC_SHA256, &key),
        })
    }
}

fn seal_hello(key: &hmac::Key, sequence: u32, ticket: &[u8; TICKET_LEN], out: &mut Vec<u8>) {
    out.clear();
    out.push((ENVELOPE_VERSION << 5) | KIND_HELLO);
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&sequence.to_le_bytes());
    out.extend_from_slice(ticket);
    let mut ctx = hmac::Context::with_key(key);
    ctx.update(CLIENT_DOMAIN);
    ctx.update(out);
    let tag = ctx.sign();
    out.extend_from_slice(&tag.as_ref()[..HOP_TAG_LEN]);
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .fold(0u8, |diff, (&x, &y)| diff | (x ^ y))
            == 0
}

/// Validates a CHALLENGE datagram and returns its echoed sequence number.
fn verify_challenge(key: &hmac::Key, datagram: &[u8]) -> Option<u32> {
    if datagram.len() != HEADER_LEN + CHALLENGE_COOKIE_LEN + HOP_TAG_LEN {
        return None;
    }
    let body_end = datagram.len() - HOP_TAG_LEN;
    let body = &datagram[..body_end];
    let tag = &datagram[body_end..];
    if body[0] != ((ENVELOPE_VERSION << 5) | KIND_CHALLENGE) {
        return None;
    }
    let session = u32::from_le_bytes([body[1], body[2], body[3], body[4]]);
    if session != 0 {
        return None;
    }
    let sequence = u32::from_le_bytes([body[5], body[6], body[7], body[8]]);
    let mut ctx = hmac::Context::with_key(key);
    ctx.update(SERVER_DOMAIN);
    ctx.update(body);
    let expected = ctx.sign();
    if !ct_eq(&expected.as_ref()[..HOP_TAG_LEN], tag) {
        return None;
    }
    Some(sequence)
}

#[derive(Default)]
struct TargetState {
    sent_at: [Option<Instant>; PROBE_ATTEMPTS as usize],
    rtts_ms: [Option<u32>; PROBE_ATTEMPTS as usize],
    sent: u8,
    received: u8,
}

/// Waits up to the socket's read timeout for a datagram, then takes it. On
/// Windows a receive whose timeout runs out as a datagram arrives can drop it,
/// and the relay's reply would count as lost. A peek leaves it queued.
fn recv_waiting(socket: &UdpSocket, buf: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
    match socket.peek_from(buf) {
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            Err(error)
        }
        // After any other error too: a peek can leave it queued, and only a
        // receive clears it.
        _ => socket.recv_from(buf),
    }
}

fn is_transient_recv_error(error: &std::io::Error) -> bool {
    let kind_transient = matches!(
        error.kind(),
        ErrorKind::WouldBlock
            | ErrorKind::TimedOut
            | ErrorKind::Interrupted
            | ErrorKind::ConnectionReset
    );
    #[cfg(windows)]
    {
        const WSAEMSGSIZE: i32 = 10040;
        const WSAENETRESET: i32 = 10052;
        const WSAECONNRESET: i32 = 10054;
        kind_transient
            || matches!(
                error.raw_os_error(),
                Some(WSAEMSGSIZE | WSAENETRESET | WSAECONNRESET)
            )
    }
    #[cfg(not(windows))]
    {
        kind_transient
    }
}

/// The median round trip of a pass and the spread of the middle half of its
/// replies (`jitter_ms`, 0 for one reply), from `rtts[n]`, HELLO `n + 1`'s
/// round trip or `None` without a reply. The first HELLO may wait on the path
/// setting up (an address lookup, a new NAT mapping), so its round trip is left
/// out while three or more replies came. An even count's median is the mean of
/// its middle two, rounded down. As the game's `summarize_rtts`.
fn summarize_rtts(rtts: &[Option<u32>]) -> (Option<u32>, Option<u32>) {
    let replies = rtts.iter().flatten().count();
    let skip = usize::from(replies >= 3 && rtts.first().is_some_and(Option::is_some));
    let mut samples: Vec<u32> = rtts.iter().skip(skip).flatten().copied().collect();
    if samples.is_empty() {
        return (None, None);
    }
    samples.sort_unstable();
    let count = samples.len();
    let mid = count / 2;
    let median = if count % 2 == 1 {
        samples[mid]
    } else {
        samples[mid - 1].saturating_add(samples[mid]) / 2
    };
    let quarter = count / 4;
    let jitter = samples[count - 1 - quarter].saturating_sub(samples[quarter]);
    (Some(median), Some(jitter))
}

/// Times every target with [`PROBE_ATTEMPTS`] HELLOs, one round to all of
/// them at a time, and gives each target's result in order. A target whose
/// sends all failed here reports them as sent and unanswered, as a relay this
/// computer cannot reach. Empty when stopped or when no socket could be used.
pub fn probe_relays(targets: &[ProbeTarget], stop: &AtomicBool) -> Vec<ProbeResult> {
    if targets.is_empty() {
        return Vec::new();
    }
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
        return Vec::new();
    };
    let mut states: Vec<TargetState> = (0..targets.len()).map(|_| TargetState::default()).collect();
    let mut packet = Vec::with_capacity(HEADER_LEN + TICKET_LEN + HOP_TAG_LEN);
    let mut recv_buf = [0u8; MAX_DATAGRAM + 1];
    let total_expected = targets.len() * usize::from(PROBE_ATTEMPTS);
    let mut total_received = 0usize;

    let mut rounds: u8 = 0;
    let mut next_round = Instant::now();
    let mut final_deadline = None;
    let mut aborted = false;

    while !stop.load(Ordering::Acquire) {
        if rounds < PROBE_ATTEMPTS && Instant::now() >= next_round {
            let slot = usize::from(rounds);
            let sequence = u32::from(rounds) + 1;
            for (target, state) in targets.iter().zip(states.iter_mut()) {
                state.sent = state.sent.saturating_add(1);
                seal_hello(&target.key, sequence, &target.ticket, &mut packet);
                state.sent_at[slot] = Some(Instant::now());
                // A failed send stays sent and unanswered.
                let _ = socket.send_to(&packet, target.address);
            }
            rounds += 1;
            let finished = Instant::now();
            next_round = finished + PROBE_INTERVAL;
            if rounds == PROBE_ATTEMPTS {
                final_deadline = Some(finished + TAIL_WAIT);
            }
        }

        if total_received >= total_expected {
            break;
        }
        let now = Instant::now();
        let next_wakeup = match final_deadline {
            Some(deadline) if now >= deadline => break,
            Some(deadline) => deadline,
            None => next_round,
        };
        let wait = next_wakeup
            .saturating_duration_since(now)
            .clamp(Duration::from_millis(1), MAX_READ_SLICE);
        if socket.set_read_timeout(Some(wait)).is_err() {
            aborted = true;
            break;
        }

        match recv_waiting(&socket, &mut recv_buf) {
            Ok((len, SocketAddr::V4(from))) if len <= MAX_DATAGRAM => {
                let arrived = Instant::now();
                let Some((target, state)) = targets
                    .iter()
                    .zip(states.iter_mut())
                    .find(|(target, _)| target.address == from)
                else {
                    continue;
                };
                let Some(sequence) = verify_challenge(&target.key, &recv_buf[..len])
                    .filter(|sequence| (1..=u32::from(PROBE_ATTEMPTS)).contains(sequence))
                else {
                    continue;
                };
                let slot = (sequence - 1) as usize;
                if state.rtts_ms[slot].is_none() {
                    if let Some(sent_at) = state.sent_at[slot] {
                        let rtt = arrived
                            .saturating_duration_since(sent_at)
                            .as_millis()
                            .min(u128::from(MAX_REPORTED_RTT_MS))
                            as u32;
                        state.rtts_ms[slot] = Some(rtt);
                        state.received = state.received.saturating_add(1);
                        total_received += 1;
                    }
                }
            }
            Ok(_) => {}
            Err(error) if is_transient_recv_error(&error) => {}
            Err(_) => {
                aborted = true;
                break;
            }
        }
    }

    if aborted || stop.load(Ordering::Acquire) {
        return Vec::new();
    }

    targets
        .iter()
        .zip(states.iter())
        .map(|(target, state)| {
            let (rtt_ms, jitter_ms) = summarize_rtts(&state.rtts_ms);
            ProbeResult {
                address: target.address.to_string(),
                rtt_ms,
                jitter_ms,
                sent: state.sent,
                received: state.received.min(state.sent),
            }
        })
        .collect()
}

/// Takes `relay_probes_cleared` out of a batch of lobby events, which the
/// interface has no use for; true when it was there, and the session's
/// [`ProbeSchedule`] should time the relays again.
pub fn take_probes_cleared(events: &mut Vec<Value>) -> bool {
    let before = events.len();
    events.retain(|event| event.get("kind").and_then(Value::as_str) != Some(PROBES_CLEARED));
    events.len() != before
}

/// A random wait up to [`RELAY_PROBE_MAX_SPREAD`].
pub fn spread() -> Duration {
    let max = RELAY_PROBE_MAX_SPREAD.as_millis();
    Duration::from_millis((uuid::Uuid::new_v4().as_u128() % max) as u64)
}

/// What one pass came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassOutcome {
    /// The lobby took the report, or listed no relay to time: the next pass
    /// is the refresh.
    Done,
    /// The lobby offers no probes (404) or refused the report (400): none
    /// for the rest of the session.
    Refused,
    /// A request or the timing failed, or a match began meanwhile: try again
    /// [`RELAY_PROBE_MIN_GAP`] after this pass started.
    Failed,
}

/// When one session's passes are due, as the game schedules its own: at
/// sign-in, every [`RELAY_PROBE_INTERVAL`] while no game runs, again
/// [`RELAY_PROBE_MIN_GAP`] after a pass that failed, and after a reconnect or
/// cleared reports, up to [`RELAY_PROBE_MAX_SPREAD`] later at random. A pass
/// due while a game runs waits for it to end. Pure: every call is given the
/// time.
#[derive(Default)]
pub struct ProbeSchedule {
    /// The bearer of the session that probes; none while probing is off.
    token: Option<String>,
    due_at: Option<Instant>,
    last_started_at: Option<Instant>,
    in_flight: bool,
}

impl ProbeSchedule {
    /// Probing for the session `token`, its first pass due at once.
    pub fn enable(&mut self, token: String, now: Instant) {
        *self = Self {
            token: Some(token),
            due_at: Some(now),
            ..Self::default()
        };
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// A pass `spread` from now, though not within [`RELAY_PROBE_MIN_GAP`] of
    /// the last start. One already due sooner stays.
    pub fn request_reprobe(&mut self, now: Instant, spread: Duration) {
        if self.token.is_none() {
            return;
        }
        let mut at = now + spread;
        if let Some(last) = self.last_started_at {
            at = at.max(last + RELAY_PROBE_MIN_GAP);
        }
        self.due_at = Some(self.due_at.map_or(at, |due| due.min(at)));
    }

    /// The session's bearer when a pass is due and may start now, the pass
    /// then counted as started; `can_probe` is false while a game runs.
    pub fn start_due(&mut self, now: Instant, can_probe: bool) -> Option<String> {
        if self.in_flight || !can_probe || !self.due_at.is_some_and(|due| now >= due) {
            return None;
        }
        let token = self.token.clone()?;
        self.in_flight = true;
        self.last_started_at = Some(now);
        self.due_at = Some(now + RELAY_PROBE_INTERVAL);
        Some(token)
    }

    /// A pass of the session `token` ended; one of an earlier session
    /// changes nothing.
    pub fn finish(&mut self, token: &str, outcome: PassOutcome, now: Instant) {
        if self.token.as_deref() != Some(token) {
            return;
        }
        self.in_flight = false;
        match outcome {
            PassOutcome::Done => {}
            PassOutcome::Refused => self.reset(),
            PassOutcome::Failed => self.request_reprobe(now, Duration::ZERO),
        }
    }
}

/// The `relay_probes` command that reports a pass.
pub fn report_body(request_id: String, after: u64, results: &[ProbeResult]) -> Value {
    serde_json::json!({
        "request_id": request_id,
        "after": after,
        "operation": "relay_probes",
        "payload": { "relays": results },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    /// Fixed envelopes the relay's own code seals (the game's
    /// `relay_probe_envelopes_match_their_golden_bytes`): a probe's HELLO and
    /// the CHALLENGE that answers it, under packet key 00 01 .. 1f, session 0
    /// and sequence 7.
    const GOLDEN_KEY: [u8; 32] = {
        let mut key = [0; 32];
        let mut index = 0;
        while index < 32 {
            key[index] = index as u8;
            index += 1;
        }
        key
    };
    const GOLDEN_HEADER_HEX: &str = "600000000007000000";
    const GOLDEN_HELLO_TAG_HEX: &str = "8fad9871";
    const GOLDEN_CHALLENGE_TAG_HEX: &str = "09ca2f33";

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn unhex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
            .collect()
    }

    fn golden_challenge() -> Vec<u8> {
        unhex(&format!(
            "{GOLDEN_HEADER_HEX}{}{GOLDEN_CHALLENGE_TAG_HEX}",
            "3c".repeat(CHALLENGE_COOKIE_LEN)
        ))
    }

    #[test]
    fn envelopes_match_the_relays_golden_bytes() {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &GOLDEN_KEY);
        let mut hello = Vec::new();
        seal_hello(&key, 7, &[0x5c; TICKET_LEN], &mut hello);
        assert_eq!(
            hex(&hello),
            format!(
                "{GOLDEN_HEADER_HEX}{}{GOLDEN_HELLO_TAG_HEX}",
                "5c".repeat(TICKET_LEN)
            )
        );
        let challenge = golden_challenge();
        assert_eq!(verify_challenge(&key, &challenge), Some(7));
        // Any other byte, another key or a truncation is refused.
        for at in [0, 1, 5, HEADER_LEN, challenge.len() - 1] {
            let mut bent = challenge.clone();
            bent[at] ^= 0x01;
            assert_eq!(verify_challenge(&key, &bent), None, "byte {at}");
        }
        let other = hmac::Key::new(hmac::HMAC_SHA256, &[0x11; 32]);
        assert_eq!(verify_challenge(&other, &challenge), None);
        assert_eq!(
            verify_challenge(&key, &challenge[..challenge.len() - 1]),
            None
        );
    }

    /// A loopback stand-in for a relay that answers each HELLO it can
    /// authenticate with its CHALLENGE and notes when each arrived. It checks
    /// the probe loop (timing, spacing, loss, an unreachable relay); the wire
    /// format itself is pinned by the golden bytes above.
    #[test]
    fn probe_loop_times_a_responder_and_reports_an_unreachable_relay() {
        let key_bytes = [0x5Au8; 32];
        let ticket = [0x33u8; TICKET_LEN];
        let sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let SocketAddr::V4(addr) = sock.local_addr().unwrap() else {
            unreachable!()
        };
        sock.set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();

        let stop_server = Arc::new(AtomicBool::new(false));
        let arrivals = Arc::new(Mutex::new(Vec::new()));
        let responder = {
            let (stop, noted) = (Arc::clone(&stop_server), Arc::clone(&arrivals));
            std::thread::spawn(move || {
                let key = hmac::Key::new(hmac::HMAC_SHA256, &key_bytes);
                let mut buf = [0u8; MAX_DATAGRAM + 1];
                while !stop.load(Ordering::Acquire) {
                    let Ok((len, from)) = recv_waiting(&sock, &mut buf) else {
                        continue;
                    };
                    noted.lock().unwrap().push(Instant::now());
                    if len != HEADER_LEN + TICKET_LEN + HOP_TAG_LEN {
                        continue;
                    }
                    let body = &buf[..len - HOP_TAG_LEN];
                    let mut ctx = hmac::Context::with_key(&key);
                    ctx.update(CLIENT_DOMAIN);
                    ctx.update(body);
                    if ct_eq(
                        &ctx.sign().as_ref()[..HOP_TAG_LEN],
                        &buf[len - HOP_TAG_LEN..len],
                    ) {
                        let mut reply = body[..HEADER_LEN].to_vec();
                        reply.extend_from_slice(&[0xAB; CHALLENGE_COOKIE_LEN]);
                        let mut ctx = hmac::Context::with_key(&key);
                        ctx.update(SERVER_DOMAIN);
                        ctx.update(&reply);
                        let tag = ctx.sign();
                        reply.extend_from_slice(&tag.as_ref()[..HOP_TAG_LEN]);
                        let _ = sock.send_to(&reply, from);
                    }
                }
            })
        };

        let dead = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let SocketAddr::V4(dead_addr) = dead.local_addr().unwrap() else {
            unreachable!()
        };
        drop(dead);

        let target = |address| ProbeTarget {
            address,
            ticket,
            key: hmac::Key::new(hmac::HMAC_SHA256, &key_bytes),
        };
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let results = probe_relays(&[target(addr), target(dead_addr)], &stop);
        stop_server.store(true, Ordering::Release);
        responder.join().unwrap();

        assert_eq!(results.len(), 2);
        assert_eq!(results[0].address, addr.to_string());
        assert_eq!(results[0].sent, PROBE_ATTEMPTS);
        assert_eq!(results[0].received, PROBE_ATTEMPTS);
        assert!(results[0].rtt_ms.is_some());
        assert!(results[0].jitter_ms.is_some());
        assert_eq!(results[1].address, dead_addr.to_string());
        assert_eq!(results[1].sent, PROBE_ATTEMPTS);
        assert_eq!(results[1].received, 0);
        assert_eq!(results[1].rtt_ms, None);
        assert_eq!(results[1].jitter_ms, None);
        // The HELLOs to one relay keep their spacing. Each counts from the
        // start of the pass: a busy machine can note an arrival late, which
        // would shorten the gap to the next.
        let arrivals = arrivals.lock().unwrap().clone();
        assert_eq!(arrivals.len(), usize::from(PROBE_ATTEMPTS));
        for (before, arrived) in (0..).zip(&arrivals) {
            let since = arrived.duration_since(started);
            assert!(
                since >= PROBE_INTERVAL * before,
                "{before} before: {since:?}"
            );
        }
    }

    #[test]
    fn a_wait_takes_every_datagram_once_an_oversized_one_too() {
        let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        receiver
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let address = receiver.local_addr().unwrap();
        let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        for length in [MAX_DATAGRAM + 100, 3, 5] {
            sender.send_to(&vec![7; length], address).unwrap();
        }
        let mut buf = [0u8; MAX_DATAGRAM + 1];
        // Windows reports the one longer than the buffer as an error; other
        // systems cut it off.
        match recv_waiting(&receiver, &mut buf) {
            Ok((len, _)) => assert_eq!(len, buf.len()),
            Err(error) => assert!(is_transient_recv_error(&error), "{error}"),
        }
        assert_eq!(recv_waiting(&receiver, &mut buf).unwrap().0, 3);
        assert_eq!(recv_waiting(&receiver, &mut buf).unwrap().0, 5);
        receiver
            .set_read_timeout(Some(Duration::from_millis(1)))
            .unwrap();
        let error = recv_waiting(&receiver, &mut buf).unwrap_err();
        assert!(is_transient_recv_error(&error), "{error}");
    }

    #[test]
    fn summarize_rtts_takes_the_median_and_the_middle_halfs_spread() {
        assert_eq!(summarize_rtts(&[]), (None, None));
        assert_eq!(summarize_rtts(&[None; 10]), (None, None));
        // One reply: no spread, as the lobby requires.
        assert_eq!(summarize_rtts(&[Some(42)]), (Some(42), Some(0)));
        assert_eq!(summarize_rtts(&[None, Some(42), None]), (Some(42), Some(0)));
        // Two replies keep the first HELLO's.
        assert_eq!(summarize_rtts(&[Some(10), Some(30)]), (Some(20), Some(20)));
        // Three or more leave it out.
        assert_eq!(
            summarize_rtts(&[Some(90), Some(20), Some(40)]),
            (Some(30), Some(20))
        );
        assert_eq!(
            summarize_rtts(&[None, Some(90), Some(20), Some(40)]),
            (Some(40), Some(70))
        );
        assert_eq!(
            summarize_rtts(&[Some(300), Some(48), Some(49), Some(49), Some(50)]),
            (Some(49), Some(0))
        );
        // One late reply and one lost in ten move neither figure far.
        let noisy = [
            Some(25),
            Some(18),
            Some(19),
            Some(220),
            Some(19),
            None,
            Some(20),
            Some(20),
            Some(20),
            Some(21),
        ];
        assert_eq!(summarize_rtts(&noisy), (Some(20), Some(1)));
    }

    #[test]
    fn cancelled_probe_returns_empty() {
        let dead = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let SocketAddr::V4(addr) = dead.local_addr().unwrap() else {
            unreachable!()
        };
        drop(dead);
        let targets = vec![ProbeTarget {
            address: addr,
            ticket: [0x11; TICKET_LEN],
            key: hmac::Key::new(hmac::HMAC_SHA256, &[0x22; 32]),
        }];
        let stop = AtomicBool::new(true);
        assert!(probe_relays(&targets, &stop).is_empty());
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
        assert_eq!(
            report_body("request".into(), 41, &results),
            json!({
                "request_id": "request",
                "after": 41,
                "operation": "relay_probes",
                "payload": serde_json::from_str::<Value>(CLIENT_PROBE_PAYLOAD).unwrap(),
            })
        );
    }

    #[test]
    fn cleared_reports_are_taken_out_of_a_batch() {
        let mut events = vec![
            json!({"sequence":2,"kind":"relay_probes_cleared","payload":{}}),
            json!({"sequence":3,"kind":"buddies","payload":{"names":[]}}),
        ];
        assert!(take_probes_cleared(&mut events));
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["kind"], "buddies");
        assert!(!take_probes_cleared(&mut events));
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn spread_stays_below_its_bound() {
        for _ in 0..64 {
            assert!(spread() < RELAY_PROBE_MAX_SPREAD);
        }
    }

    fn enabled(now: Instant) -> ProbeSchedule {
        let mut schedule = ProbeSchedule::default();
        schedule.enable("bearer".into(), now);
        schedule
    }

    #[test]
    fn a_schedule_that_is_off_never_starts() {
        let t0 = Instant::now();
        let mut schedule = ProbeSchedule::default();
        assert_eq!(schedule.start_due(t0, true), None);
        schedule.request_reprobe(t0, Duration::ZERO);
        assert_eq!(
            schedule.start_due(t0 + Duration::from_secs(3600), true),
            None
        );
    }

    #[test]
    fn the_sign_in_pass_and_the_refresh_wait_while_a_game_runs() {
        let t0 = Instant::now();
        let mut schedule = enabled(t0);
        // A game running at sign-in defers the first pass until it ends.
        assert_eq!(schedule.start_due(t0, false), None);
        let t1 = t0 + Duration::from_secs(300);
        assert_eq!(schedule.start_due(t1, true).as_deref(), Some("bearer"));
        // One pass at a time.
        assert_eq!(schedule.start_due(t1, true), None);
        schedule.finish("bearer", PassOutcome::Done, t1 + Duration::from_secs(2));
        assert_eq!(schedule.start_due(t1 + Duration::from_secs(60), true), None);
        // The refresh comes due while a game runs, and starts once it ends.
        let t2 = t1 + RELAY_PROBE_INTERVAL;
        assert_eq!(schedule.start_due(t2, false), None);
        let t3 = t2 + Duration::from_secs(1200);
        assert!(schedule.start_due(t3, true).is_some());
    }

    /// A pass that failed (a 429, a dropped connection, a match that began)
    /// is tried again a minute after it started, not at the refresh.
    #[test]
    fn a_failed_pass_is_tried_again_after_the_minimum_gap() {
        let t0 = Instant::now();
        let mut schedule = enabled(t0);
        assert!(schedule.start_due(t0, true).is_some());
        schedule.finish("bearer", PassOutcome::Failed, t0 + Duration::from_secs(2));
        assert_eq!(
            schedule.start_due(t0 + RELAY_PROBE_MIN_GAP - Duration::from_secs(1), true),
            None
        );
        let t1 = t0 + RELAY_PROBE_MIN_GAP;
        assert!(schedule.start_due(t1, true).is_some());
        schedule.finish("bearer", PassOutcome::Done, t1);
        assert_eq!(schedule.start_due(t1 + RELAY_PROBE_MIN_GAP, true), None);
        assert!(schedule
            .start_due(t1 + RELAY_PROBE_INTERVAL, true)
            .is_some());
    }

    #[test]
    fn a_refusal_stops_the_session_and_a_stale_pass_changes_nothing() {
        let t0 = Instant::now();
        let mut schedule = enabled(t0);
        assert!(schedule.start_due(t0, true).is_some());
        // A pass of an earlier session ends while this one's runs.
        schedule.finish("earlier", PassOutcome::Refused, t0);
        assert_eq!(schedule.start_due(t0, true), None, "still in flight");
        schedule.finish("bearer", PassOutcome::Refused, t0);
        schedule.request_reprobe(t0, Duration::ZERO);
        assert_eq!(
            schedule.start_due(t0 + Duration::from_secs(3600), true),
            None
        );
        // A new sign-in probes again.
        schedule.enable("next".into(), t0);
        assert_eq!(schedule.start_due(t0, true).as_deref(), Some("next"));
    }

    #[test]
    fn a_reprobe_waits_for_its_spread_and_the_minimum_gap() {
        let t0 = Instant::now();
        let mut schedule = enabled(t0);
        assert!(schedule.start_due(t0, true).is_some());
        schedule.finish("bearer", PassOutcome::Done, t0);
        // A reconnect seconds later: never within the minimum gap.
        schedule.request_reprobe(t0 + Duration::from_secs(5), Duration::from_secs(10));
        assert_eq!(schedule.start_due(t0 + Duration::from_secs(59), true), None);
        assert!(schedule.start_due(t0 + RELAY_PROBE_MIN_GAP, true).is_some());
        let t1 = t0 + RELAY_PROBE_MIN_GAP;
        schedule.finish("bearer", PassOutcome::Done, t1);
        // Cleared reports later on wait for their spread alone, and a later
        // request never moves one due sooner.
        schedule.request_reprobe(t1 + Duration::from_secs(300), Duration::from_secs(30));
        schedule.request_reprobe(t1 + Duration::from_secs(310), Duration::from_secs(50));
        assert_eq!(
            schedule.start_due(t1 + Duration::from_secs(329), true),
            None
        );
        assert!(schedule
            .start_due(t1 + Duration::from_secs(330), true)
            .is_some());
    }
}
