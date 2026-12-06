//! Stateless UDP latency and loss probing against gameplay relays.
//!
//! Uses envelope v3 HELLO -> CHALLENGE datagrams with short-lived zero-room
//! watch tickets issued by the lobby, measuring real per-relay RTT and loss
//! without allocating rooms, sessions or admissions on the relay.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use serde::Serialize;
use vera20k_relay_protocol::{MAX_DATAGRAM, SecretKey, TICKET_LEN, envelope};

/// Number of spaced HELLO datagrams sent to each relay (well below the relay's
/// 8 handshakes/second per-principal limit).
pub const PROBE_ATTEMPTS: u8 = 4;
/// Delay between consecutive HELLO datagrams to each relay.
const SEND_INTERVAL: Duration = Duration::from_millis(150);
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

/// Returns `(median_rtt_ms, jitter_ms)` for a burst of RTT samples, where
/// `jitter_ms` is peak-to-peak spread (`max - min`, `0` for a single sample).
fn summarize_rtts(samples: &mut [u32]) -> (Option<u32>, Option<u32>) {
    if samples.is_empty() {
        return (None, None);
    }
    samples.sort_unstable();
    let mid = samples.len() / 2;
    let median = if samples.len() % 2 == 1 {
        samples[mid]
    } else {
        (samples[mid - 1].saturating_add(samples[mid])) / 2
    };
    let jitter = samples[samples.len() - 1].saturating_sub(samples[0]);
    (Some(median), Some(jitter))
}

pub fn probe_relays(targets: &[ProbeTarget], cancelled: &dyn Fn() -> bool) -> Vec<ProbeResult> {
    if targets.is_empty() {
        return Vec::new();
    }
    let Ok(socket) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
        log::debug!("Could not bind UDP socket for relay probing");
        return Vec::new();
    };
    let mut states: Vec<TargetState> = (0..targets.len())
        .map(|_| TargetState::default())
        .collect();
    let mut packet = Vec::with_capacity(MAX_DATAGRAM);
    let mut recv_buf = [0u8; MAX_DATAGRAM + 1];
    let total_expected = targets.len() * usize::from(PROBE_ATTEMPTS);
    let mut total_received = 0usize;

    let start = Instant::now();
    let mut next_round: u8 = 0;
    let mut final_deadline = start + SEND_INTERVAL * u32::from(PROBE_ATTEMPTS - 1) + TAIL_WAIT;
    let mut aborted = false;

    while !cancelled() {
        let now = Instant::now();
        if next_round < PROBE_ATTEMPTS {
            let round_due = start + SEND_INTERVAL * u32::from(next_round);
            if now >= round_due {
                let sequence = u32::from(next_round) + 1;
                for (target, state) in targets.iter().zip(states.iter_mut()) {
                    let header = envelope::Header {
                        kind: envelope::HELLO,
                        session: 0,
                        sequence,
                    };
                    if envelope::seal(
                        envelope::Direction::Up,
                        &target.key,
                        header,
                        &target.ticket,
                        &mut packet,
                    )
                    .is_ok()
                    {
                        state.sent_at[usize::from(next_round)] = Some(Instant::now());
                        if socket.send_to(&packet, target.address).is_ok() {
                            state.sent = state.sent.saturating_add(1);
                        }
                    }
                }
                next_round += 1;
                if next_round == PROBE_ATTEMPTS {
                    final_deadline = Instant::now() + TAIL_WAIT;
                }
            }
        }

        if total_received >= total_expected {
            break;
        }
        let now = Instant::now();
        let next_wakeup = if next_round < PROBE_ATTEMPTS {
            start + SEND_INTERVAL * u32::from(next_round)
        } else {
            final_deadline
        };
        if next_round >= PROBE_ATTEMPTS && now >= final_deadline {
            break;
        }
        let wait = next_wakeup
            .saturating_duration_since(now)
            .clamp(Duration::from_millis(1), MAX_READ_SLICE);
        if socket.set_read_timeout(Some(wait)).is_err() {
            aborted = true;
            break;
        }

        match socket.recv_from(&mut recv_buf) {
            Ok((len, SocketAddr::V4(from))) if len <= MAX_DATAGRAM => {
                let arrived = Instant::now();
                if let Some((target, state)) = targets
                    .iter()
                    .zip(states.iter_mut())
                    .find(|(target, _)| target.address == from)
                    && let Ok((header, payload)) =
                        envelope::open(envelope::Direction::Down, &target.key, &recv_buf[..len])
                    && header.kind == envelope::CHALLENGE
                    && header.session == 0
                    && payload.len() == CHALLENGE_COOKIE_LEN
                    && (1..=u32::from(PROBE_ATTEMPTS)).contains(&header.sequence)
                {
                    let slot = (header.sequence - 1) as usize;
                    if state.rtts_ms[slot].is_none()
                        && let Some(sent_at) = state.sent_at[slot]
                    {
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

    if aborted || cancelled() {
        return Vec::new();
    }

    targets
        .iter()
        .zip(states.iter())
        .filter(|(_, state)| state.sent > 0)
        .map(|(target, state)| {
            let mut samples: Vec<u32> = state.rtts_ms.into_iter().flatten().collect();
            let (rtt_ms, jitter_ms) = summarize_rtts(&mut samples);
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

#[cfg(all(test, tests_net))]
mod tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::{SystemTime, UNIX_EPOCH};
    use vera20k_relay_protocol::{RelayError, RelayServer, WatchTicket, derive_packet_key};

    #[test]
    fn probes_live_relay_statelessly_and_rejects_confirm() {
        let secret = SecretKey::new([0x42; 32]);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let watch = WatchTicket {
            room: [0; 16],
            expires: now + 60,
            nonce: [0x11; 16],
            watcher: [0x22; 16],
            delay_seconds: 0,
        };
        let ticket = watch.sign(&secret).unwrap();
        let packet_key = *derive_packet_key(&secret, &ticket).expose_for_https();

        let relay_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let relay_addr = match relay_sock.local_addr().unwrap() {
            SocketAddr::V4(v4) => v4,
            SocketAddr::V6(_) => unreachable!(),
        };
        relay_sock
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();

        let stop_relay = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_relay);
        let secret_copy = SecretKey::new([0x42; 32]);
        let relay_thread = std::thread::spawn(move || {
            let mut server = RelayServer::new(secret_copy, 4);
            let mut buf = [0u8; MAX_DATAGRAM + 1];
            let mut last_cookie: Option<(SocketAddrV4, Vec<u8>)> = None;
            while !stop_clone.load(Ordering::Acquire) {
                if let Ok((len, SocketAddr::V4(from))) = relay_sock.recv_from(&mut buf) {
                    if let Ok(replies) = server.process(from, &buf[..len], now) {
                        for reply in replies {
                            if let Ok((_, payload)) = envelope::open(
                                envelope::Direction::Down,
                                &derive_packet_key(&SecretKey::new([0x42; 32]), &ticket),
                                &reply.bytes,
                            ) {
                                last_cookie = Some((from, payload.to_vec()));
                            }
                            let _ = relay_sock.send_to(&reply.bytes, reply.endpoint);
                        }
                    }
                }
            }
            (server, last_cookie)
        });

        // Also include an unreachable port to verify mixed reachable + unreachable results.
        let blackhole = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let dead_addr = match blackhole.local_addr().unwrap() {
            SocketAddr::V4(v4) => v4,
            SocketAddr::V6(_) => unreachable!(),
        };
        drop(blackhole);

        let targets = vec![
            ProbeTarget::new(relay_addr, ticket, packet_key),
            ProbeTarget::new(dead_addr, ticket, packet_key),
        ];

        let results = probe_relays(&targets, &|| false);
        stop_relay.store(true, Ordering::Release);
        let (mut server, last_cookie) = relay_thread.join().unwrap();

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

        // Relay held zero rooms and rejects CONFIRM on the probe ticket as Unregistered.
        assert_eq!(server.room_count(), 0);
        let (probe_source, cookie) = last_cookie.expect("relay issued a challenge cookie");
        let mut confirm_payload = ticket.to_vec();
        confirm_payload.extend_from_slice(&cookie);
        let mut confirm = Vec::new();
        envelope::seal(
            envelope::Direction::Up,
            &derive_packet_key(&secret, &ticket),
            envelope::Header {
                kind: envelope::CONFIRM,
                session: 0,
                sequence: 99,
            },
            &confirm_payload,
            &mut confirm,
        )
        .unwrap();
        let err = server.process(probe_source, &confirm, now).err();
        assert_eq!(err, Some(RelayError::Unregistered));
        assert_eq!(server.room_count(), 0);
    }

    #[test]
    fn summarize_rtts_computes_median_and_peak_to_peak_jitter() {
        assert_eq!(summarize_rtts(&mut []), (None, None));
        assert_eq!(summarize_rtts(&mut [42]), (Some(42), Some(0)));
        assert_eq!(summarize_rtts(&mut [90, 20, 40]), (Some(40), Some(70)));
        assert_eq!(summarize_rtts(&mut [48, 49, 49, 50]), (Some(49), Some(2)));
        assert_eq!(
            summarize_rtts(&mut [40, 210, 46, 44]),
            (Some(45), Some(170))
        );
    }

    #[test]
    fn duplicate_challenges_are_not_double_counted_and_cancellation_returns_empty() {
        let secret = SecretKey::new([0x77; 32]);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let watch = WatchTicket {
            room: [0; 16],
            expires: now + 60,
            nonce: [0x33; 16],
            watcher: [0x44; 16],
            delay_seconds: 0,
        };
        let ticket = watch.sign(&secret).unwrap();
        let packet_key = *derive_packet_key(&secret, &ticket).expose_for_https();

        let relay_sock = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let relay_addr = match relay_sock.local_addr().unwrap() {
            SocketAddr::V4(v4) => v4,
            SocketAddr::V6(_) => unreachable!(),
        };
        relay_sock
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();

        let stop_relay = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_relay);
        let secret_copy = SecretKey::new([0x77; 32]);
        let relay_thread = std::thread::spawn(move || {
            let mut server = RelayServer::new(secret_copy, 4);
            let mut buf = [0u8; MAX_DATAGRAM + 1];
            while !stop_clone.load(Ordering::Acquire) {
                if let Ok((len, SocketAddr::V4(from))) = relay_sock.recv_from(&mut buf) {
                    if let Ok(replies) = server.process(from, &buf[..len], now) {
                        for reply in replies {
                            // Send each CHALLENGE twice to simulate duplicate UDP delivery.
                            let _ = relay_sock.send_to(&reply.bytes, reply.endpoint);
                            let _ = relay_sock.send_to(&reply.bytes, reply.endpoint);
                        }
                    }
                }
            }
        });

        let targets = vec![ProbeTarget::new(relay_addr, ticket, packet_key)];
        let results = probe_relays(&targets, &|| false);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].sent, PROBE_ATTEMPTS);
        assert_eq!(results[0].received, PROBE_ATTEMPTS);

        // Cancelled probe returns empty rather than partial fabricated loss.
        let cancelled = probe_relays(&targets, &|| true);
        assert!(cancelled.is_empty());

        stop_relay.store(true, Ordering::Release);
        relay_thread.join().unwrap();
    }
}
