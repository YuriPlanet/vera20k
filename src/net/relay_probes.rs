//! Stateless UDP latency and loss probing against gameplay relays.
//!
//! Uses envelope v3 HELLO -> CHALLENGE datagrams with short-lived zero-room
//! watch tickets issued by the lobby, measuring real per-relay RTT and loss
//! without allocating rooms, sessions or admissions on the relay
//! (docs/en/lobby-protocol.md "Relay probes").

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use serde::Serialize;
use vera20k_relay_protocol::{MAX_DATAGRAM, SecretKey, TICKET_LEN, envelope};

/// HELLOs sent to each relay in one pass. At [`PROBE_INTERVAL`] apart at
/// most seven fall in any second, within the relay's eight handshakes a
/// second for one watcher, which a probe ticket is.
pub const PROBE_ATTEMPTS: u8 = 10;
/// The least time between two HELLOs to one relay. A late round is not made
/// up for: the next still waits this long after it.
const PROBE_INTERVAL: Duration = Duration::from_millis(150);
/// Wait after the final send for in-flight CHALLENGE replies.
const TAIL_WAIT: Duration = Duration::from_millis(600);
/// Upper bound on socket read timeout so shutdown checks stay responsive.
const MAX_READ_SLICE: Duration = Duration::from_millis(25);
/// Length of the relay's stateless CHALLENGE cookie payload.
const CHALLENGE_COOKIE_LEN: usize = 40;
/// Maximum RTT reported to the lobby.
const MAX_REPORTED_RTT_MS: u32 = 2000;

/// Length in bytes of a signed relay ticket (`vera20k_relay_protocol::TICKET_LEN`).
pub const PROBE_TICKET_LEN: usize = TICKET_LEN;

/// One relay's line of the `relay_probes` command. The lobby checks it
/// (`rtt_ms` and `jitter_ms` null without a reply, `jitter_ms` 0 with one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbeResult {
    pub address: String,
    pub rtt_ms: Option<u32>,
    pub jitter_ms: Option<u32>,
    pub sent: u8,
    pub received: u8,
}

pub struct ProbeTarget {
    address: SocketAddrV4,
    ticket: [u8; TICKET_LEN],
    key: SecretKey,
}

impl ProbeTarget {
    pub fn new(address: SocketAddrV4, ticket: [u8; TICKET_LEN], packet_key: [u8; 32]) -> Self {
        Self {
            address,
            ticket,
            key: SecretKey::new(packet_key),
        }
    }

    pub fn address(&self) -> SocketAddrV4 {
        self.address
    }
}

struct TargetState {
    sent_at: [Option<Instant>; PROBE_ATTEMPTS as usize],
    rtts_ms: [Option<u32>; PROBE_ATTEMPTS as usize],
    sent: u8,
    received: u8,
}

impl Default for TargetState {
    fn default() -> Self {
        Self {
            sent_at: [None; PROBE_ATTEMPTS as usize],
            rtts_ms: [None; PROBE_ATTEMPTS as usize],
            sent: 0,
            received: 0,
        }
    }
}

impl TargetState {
    /// Count the first valid reply to a sent HELLO and retain its round trip.
    fn record_challenge(&mut self, key: &SecretKey, packet: &[u8], arrived: Instant) -> bool {
        let Ok((header, payload)) = envelope::open(envelope::Direction::Down, key, packet) else {
            return false;
        };
        if header.kind != envelope::CHALLENGE
            || header.session != 0
            || payload.len() != CHALLENGE_COOKIE_LEN
            || !(1..=u32::from(PROBE_ATTEMPTS)).contains(&header.sequence)
        {
            return false;
        }
        let slot = (header.sequence - 1) as usize;
        let Some(sent_at) = self.sent_at[slot] else {
            return false;
        };
        if self.rtts_ms[slot].is_some() {
            return false;
        }
        let rtt = arrived
            .saturating_duration_since(sent_at)
            .as_millis()
            .min(u128::from(MAX_REPORTED_RTT_MS)) as u32;
        self.rtts_ms[slot] = Some(rtt);
        self.received = self.received.saturating_add(1);
        true
    }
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
    if matches!(
        error.kind(),
        ErrorKind::WouldBlock
            | ErrorKind::TimedOut
            | ErrorKind::Interrupted
            | ErrorKind::ConnectionReset
    ) {
        return true;
    }
    #[cfg(windows)]
    {
        // Winsock datagram notices: oversized datagram (WSAEMSGSIZE) or ICMP
        // reset (WSAENETRESET / WSAECONNRESET). None close the UDP socket.
        const WSAEMSGSIZE: i32 = 10040;
        const WSAENETRESET: i32 = 10052;
        const WSAECONNRESET: i32 = 10054;
        if matches!(
            error.raw_os_error(),
            Some(WSAEMSGSIZE | WSAENETRESET | WSAECONNRESET)
        ) {
            return true;
        }
    }
    false
}

/// The median round trip of a pass and the spread of the middle half of its
/// replies (`jitter_ms`, 0 for one reply), from `rtts[n]`, HELLO `n + 1`'s
/// round trip or `None` without a reply. The first HELLO may wait on the path
/// setting up (an address lookup, a new NAT mapping), so its round trip is left
/// out while three or more replies came. An even count's median is the mean of
/// its middle two, rounded down.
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
/// computer cannot reach. Empty when cancelled or when no socket could be used.
pub fn probe_relays(targets: &[ProbeTarget], cancelled: &dyn Fn() -> bool) -> Vec<ProbeResult> {
    if targets.is_empty() {
        return Vec::new();
    }
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
        log::debug!("Could not bind UDP socket for relay probing");
        return Vec::new();
    };
    let mut states: Vec<TargetState> = (0..targets.len()).map(|_| TargetState::default()).collect();
    let mut packet = Vec::with_capacity(MAX_DATAGRAM);
    let mut recv_buf = [0u8; MAX_DATAGRAM + 1];
    let total_expected = targets.len() * usize::from(PROBE_ATTEMPTS);
    let mut total_received = 0usize;

    let mut rounds: u8 = 0;
    let mut next_round = Instant::now();
    let mut final_deadline = None;
    let mut aborted = false;

    while !cancelled() {
        if rounds < PROBE_ATTEMPTS && Instant::now() >= next_round {
            let slot = usize::from(rounds);
            let header = envelope::Header {
                kind: envelope::HELLO,
                session: 0,
                sequence: u32::from(rounds) + 1,
            };
            for (target, state) in targets.iter().zip(states.iter_mut()) {
                state.sent = state.sent.saturating_add(1);
                if envelope::seal(
                    envelope::Direction::Up,
                    &target.key,
                    header,
                    &target.ticket,
                    &mut packet,
                )
                .is_ok()
                {
                    state.sent_at[slot] = Some(Instant::now());
                    // A failed send stays sent and unanswered.
                    let _ = socket.send_to(&packet, target.address);
                }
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
                if let Some((target, state)) = targets
                    .iter()
                    .zip(states.iter_mut())
                    .find(|(target, _)| target.address == from)
                    && state.record_challenge(&target.key, &recv_buf[..len], arrived)
                {
                    total_received += 1;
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

    if aborted || cancelled() {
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

/// A relay on loopback for the probe tests here and in the client's request
/// loop.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    // Inside the module, so the source guards see the gate on `mod` itself.
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        reason = "a test fixture"
    )]

    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use vera20k_relay_protocol::{
        MAX_DATAGRAM, RelayServer, SecretKey, TICKET_LEN, WatchTicket, derive_packet_key, envelope,
    };

    pub fn unix_now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    /// A zero-room watch ticket valid for 120 seconds and its packet key, as
    /// `GET /v1/relay/probes` hands them out.
    pub fn probe_ticket(secret: [u8; 32]) -> ([u8; TICKET_LEN], [u8; 32]) {
        let watch = WatchTicket {
            room: [0; 16],
            expires: unix_now() + 120,
            nonce: [0x11; 16],
            watcher: [0x22; 16],
            delay_seconds: 0,
        };
        let ticket = watch.sign(&SecretKey::new(secret)).unwrap();
        let packet_key = *derive_packet_key(&SecretKey::new(secret), &ticket).expose_for_https();
        (ticket, packet_key)
    }

    /// What a [`LoopbackRelay`] saw: its server, the source and cookie of the
    /// last CHALLENGE it sent, and when each datagram arrived.
    pub struct LoopbackRun {
        pub server: RelayServer,
        pub last_cookie: Option<(SocketAddrV4, Vec<u8>)>,
        pub arrivals: Vec<Instant>,
    }

    /// A relay on a loopback port running the relay's own code on the live
    /// clock, whose per-second handshake budget for one watcher the HELLOs'
    /// spacing must keep within. It sends each reply `copies` times.
    pub struct LoopbackRelay {
        address: SocketAddrV4,
        stop: Arc<AtomicBool>,
        arrivals: Arc<Mutex<Vec<Instant>>>,
        thread: std::thread::JoinHandle<(RelayServer, Option<(SocketAddrV4, Vec<u8>)>)>,
    }

    impl LoopbackRelay {
        pub fn start(secret: [u8; 32], ticket: [u8; TICKET_LEN], copies: usize) -> Self {
            let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let SocketAddr::V4(address) = socket.local_addr().unwrap() else {
                unreachable!()
            };
            socket
                .set_read_timeout(Some(Duration::from_millis(20)))
                .unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let arrivals = Arc::new(Mutex::new(Vec::new()));
            let (stopped, noted) = (Arc::clone(&stop), Arc::clone(&arrivals));
            // A late receiver would drain queued probes together and hit the
            // relay's per-second limit despite the sender spacing them out.
            let (ready, started) = std::sync::mpsc::sync_channel(0);
            let thread = std::thread::spawn(move || {
                let mut server = RelayServer::new(SecretKey::new(secret), 4);
                let packet_key = derive_packet_key(&SecretKey::new(secret), &ticket);
                let mut buf = [0u8; MAX_DATAGRAM + 1];
                let mut last_cookie = None;
                ready.send(()).unwrap();
                while !stopped.load(Ordering::Acquire) {
                    let Ok((len, SocketAddr::V4(from))) = super::recv_waiting(&socket, &mut buf)
                    else {
                        continue;
                    };
                    noted.lock().unwrap().push(Instant::now());
                    let Ok(replies) = server.process(from, &buf[..len], unix_now()) else {
                        continue;
                    };
                    for reply in replies {
                        if let Ok((_, payload)) =
                            envelope::open(envelope::Direction::Down, &packet_key, &reply.bytes)
                        {
                            last_cookie = Some((from, payload.to_vec()));
                        }
                        for _ in 0..copies {
                            let _ = socket.send_to(&reply.bytes, reply.endpoint);
                        }
                    }
                }
                (server, last_cookie)
            });
            started
                .recv()
                .expect("loopback relay exited before startup");
            Self {
                address,
                stop,
                arrivals,
                thread,
            }
        }

        pub fn address(&self) -> SocketAddrV4 {
            self.address
        }

        pub fn stop(self) -> LoopbackRun {
            self.stop.store(true, Ordering::Release);
            let (server, last_cookie) = self.thread.join().unwrap();
            let arrivals = self.arrivals.lock().unwrap().clone();
            LoopbackRun {
                server,
                last_cookie,
                arrivals,
            }
        }
    }
}

#[cfg(all(test, tests_net))]
mod tests {
    use super::test_support::{LoopbackRelay, LoopbackRun, probe_ticket, unix_now};
    use super::*;
    use vera20k_relay_protocol::{RelayError, derive_packet_key};

    #[test]
    fn probes_live_relay_statelessly_and_rejects_confirm() {
        let secret = [0x42; 32];
        let (ticket, packet_key) = probe_ticket(secret);
        let relay = LoopbackRelay::start(secret, ticket, 1);
        let relay_addr = relay.address();

        // Keep the silent target bound throughout the pass. Closing it lets
        // another test claim the port and can inject ICMP resets into the
        // socket shared with the live relay on Windows.
        let blackhole = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let SocketAddr::V4(dead_addr) = blackhole.local_addr().unwrap() else {
            unreachable!()
        };

        let targets = vec![
            ProbeTarget::new(relay_addr, ticket, packet_key),
            ProbeTarget::new(dead_addr, ticket, packet_key),
        ];

        let started = Instant::now();
        let results = probe_relays(&targets, &|| false);
        let LoopbackRun {
            mut server,
            last_cookie,
            arrivals: hellos,
        } = relay.stop();

        assert_eq!(results.len(), 2);
        assert_eq!(results[0].address, relay_addr.to_string());
        assert_eq!(results[0].sent, PROBE_ATTEMPTS);
        assert_eq!(results[0].received, PROBE_ATTEMPTS);
        assert!(results[0].rtt_ms.is_some());
        assert!(results[0].jitter_ms.is_some());

        assert_eq!(results[1].address, dead_addr.to_string());
        assert_eq!(results[1].sent, PROBE_ATTEMPTS);
        assert_eq!(results[1].received, 0);
        assert_eq!(results[1].rtt_ms, None);
        assert_eq!(results[1].jitter_ms, None);
        // The silent endpoint actually received every probe and replied to none.
        blackhole.set_read_timeout(Some(TAIL_WAIT)).unwrap();
        let mut packet = [0u8; MAX_DATAGRAM];
        for _ in 0..PROBE_ATTEMPTS {
            blackhole.recv_from(&mut packet).unwrap();
        }

        // The HELLOs to one relay keep their spacing, so the relay's eight
        // handshakes a second for one watcher answered every one. Each counts
        // from the start of the pass: a busy machine can note an arrival late,
        // which would shorten the gap to the next.
        assert_eq!(hellos.len(), usize::from(PROBE_ATTEMPTS));
        for (before, arrived) in (0..).zip(&hellos) {
            let since = arrived.duration_since(started);
            assert!(
                since >= PROBE_INTERVAL * before,
                "{before} before: {since:?}"
            );
        }

        // Relay held zero rooms and rejects CONFIRM on the probe ticket as Unregistered.
        assert_eq!(server.room_count(), 0);
        let (probe_source, cookie) = last_cookie.expect("relay issued a challenge cookie");
        let mut confirm_payload = ticket.to_vec();
        confirm_payload.extend_from_slice(&cookie);
        let mut confirm = Vec::new();
        envelope::seal(
            envelope::Direction::Up,
            &derive_packet_key(&SecretKey::new(secret), &ticket),
            envelope::Header {
                kind: envelope::CONFIRM,
                session: 0,
                sequence: 99,
            },
            &confirm_payload,
            &mut confirm,
        )
        .unwrap();
        let err = server.process(probe_source, &confirm, unix_now()).err();
        assert_eq!(err, Some(RelayError::Unregistered));
        assert_eq!(server.room_count(), 0);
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
    fn duplicate_challenges_are_not_double_counted_and_cancellation_returns_empty() {
        let secret = [0x77; 32];
        let (ticket, packet_key) = probe_ticket(secret);
        // A live UDP pass can lose a reply even on loopback. Drive the real
        // relay and receiver directly so duplicate delivery and loss are known.
        let source = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 12345);
        let target = ProbeTarget::new(source, ticket, packet_key);
        let mut server = vera20k_relay_protocol::RelayServer::new(SecretKey::new(secret), 4);
        let start = Instant::now();
        let mut state = TargetState {
            sent_at: std::array::from_fn(|i| Some(start + PROBE_INTERVAL * i as u32)),
            sent: PROBE_ATTEMPTS,
            ..TargetState::default()
        };
        let now = unix_now();
        let mut hello = Vec::new();
        for round in 0..PROBE_ATTEMPTS {
            let slot = usize::from(round);
            let elapsed = PROBE_INTERVAL * u32::from(round);
            let sent = start + elapsed;
            envelope::seal(
                envelope::Direction::Up,
                &target.key,
                envelope::Header {
                    kind: envelope::HELLO,
                    session: 0,
                    sequence: u32::from(round) + 1,
                },
                &target.ticket,
                &mut hello,
            )
            .unwrap();
            let replies = server
                .process(source, &hello, now + elapsed.as_secs())
                .unwrap();
            assert_eq!(replies.len(), 1);
            let packet = &replies[0].bytes;
            // Until the last reply arrives its slot must still count as lost,
            // however many duplicates have arrived for the earlier slots.
            assert_eq!(state.received, round);
            assert_eq!(state.rtts_ms[slot], None);
            assert!(state.record_challenge(&target.key, packet, sent + Duration::from_millis(5)));
            assert!(!state.record_challenge(&target.key, packet, sent + Duration::from_millis(20)));
            assert_eq!(state.rtts_ms[slot], Some(5));
        }
        assert_eq!(state.received, state.sent);

        // Cancelled probe returns empty rather than partial fabricated loss.
        assert!(probe_relays(&[target], &|| true).is_empty());
    }

    /// Fixed envelopes the relay's own code seals: a probe's HELLO and the
    /// CHALLENGE that answers it, under packet key 00 01 .. 1f, session 0 and
    /// sequence 7. The desktop launcher's own probe code (its relay_probes.rs)
    /// checks itself against the same bytes.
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

    #[test]
    fn relay_probe_envelopes_match_their_golden_bytes() {
        let key = SecretKey::new(GOLDEN_KEY);
        let header = |kind| envelope::Header {
            kind,
            session: 0,
            sequence: 7,
        };
        let mut hello = Vec::new();
        envelope::seal(
            envelope::Direction::Up,
            &key,
            header(envelope::HELLO),
            &[0x5c; TICKET_LEN],
            &mut hello,
        )
        .unwrap();
        assert_eq!(
            hex(&hello),
            format!(
                "{GOLDEN_HEADER_HEX}{}{GOLDEN_HELLO_TAG_HEX}",
                "5c".repeat(TICKET_LEN)
            )
        );
        let mut challenge = Vec::new();
        envelope::seal(
            envelope::Direction::Down,
            &key,
            header(envelope::CHALLENGE),
            &[0x3c; CHALLENGE_COOKIE_LEN],
            &mut challenge,
        )
        .unwrap();
        assert_eq!(
            hex(&challenge),
            format!(
                "{GOLDEN_HEADER_HEX}{}{GOLDEN_CHALLENGE_TAG_HEX}",
                "3c".repeat(CHALLENGE_COOKIE_LEN)
            )
        );
        let (opened, cookie) = envelope::open(envelope::Direction::Down, &key, &challenge).unwrap();
        assert_eq!(opened, header(envelope::CHALLENGE));
        assert_eq!(cookie, [0x3c; CHALLENGE_COOKIE_LEN]);
    }
}
