use super::*;
use crate::net::global::GlobalDestination;
use crate::net::reliable::{Delivery, LanConnectionConfig, RetryTiming};
use std::net::Ipv6Addr;
use std::time::{Duration, Instant};

fn loopback_config() -> UdpBindConfig {
    UdpBindConfig {
        primary: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        alternate: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
    }
}

fn connections() -> LanConnections {
    LanConnections::new(
        LanConnectionConfig::default(),
        RetryTiming {
            retry_delta: 0,
            max_retries: u32::MAX,
            timeout: u32::MAX,
        },
    )
}

fn transport() -> LanUdpTransport {
    LanUdpTransport::bind(loopback_config(), connections()).unwrap()
}

fn raw_peer() -> UdpSocket {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    socket
}

fn connection_frame(kind: u8, sequence: u32, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0x04, 0xaa, kind, 0];
    bytes.extend(sequence.to_le_bytes());
    bytes.extend([0; 6]);
    bytes.extend(payload);
    bytes
}

fn datagram(frame: &[u8]) -> Vec<u8> {
    let mut bytes = udp_checksum(frame).to_le_bytes().to_vec();
    bytes.extend(frame);
    bytes
}

/// A valid unreliable global frame (discriminator 0x1236, LAN product 0xaa04).
fn global_frame(payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x36, 0x12, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0xaa];
    frame.extend_from_slice(payload);
    frame
}

fn collect_global(transport: &mut LanUdpTransport, expected: usize) -> Vec<GlobalMessage> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut messages = Vec::new();
    while messages.len() < expected && Instant::now() < deadline {
        let report = transport.service(1);
        assert!(report.first_io_error.is_none(), "{report:?}");
        while let Some(message) = transport.pop_global_received() {
            messages.push(message);
        }
        std::thread::yield_now();
    }
    messages
}

#[test]
fn wildcard_bind_listens_for_ipv4_and_ipv6_on_the_same_ports() {
    if UdpSocket::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, 0))).is_err() {
        eprintln!("skipping IPv6 wildcard bind test: IPv6 is unavailable");
        return;
    }
    let wildcard = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    let mut receiver = LanUdpTransport::bind(
        UdpBindConfig {
            primary: wildcard,
            alternate: wildcard,
        },
        connections(),
    )
    .unwrap();
    let primary = receiver.primary_addr().unwrap();
    let alternate = receiver.alternate_addr().unwrap();
    assert!(primary.is_ipv4());
    assert!(alternate.is_ipv4());
    assert_ne!(primary.port(), 0);
    assert_ne!(alternate.port(), 0);

    let v4 = raw_peer();
    let v6 = UdpSocket::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, 0))).unwrap();
    v4.send_to(
        &datagram(&global_frame(b"from v4 primary")),
        SocketAddr::from((Ipv4Addr::LOCALHOST, primary.port())),
    )
    .unwrap();
    v6.send_to(
        &datagram(&global_frame(b"from v6 primary")),
        SocketAddr::from((Ipv6Addr::LOCALHOST, primary.port())),
    )
    .unwrap();
    v6.send_to(
        &datagram(&global_frame(b"from v6 alternate")),
        SocketAddr::from((Ipv6Addr::LOCALHOST, alternate.port())),
    )
    .unwrap();

    let messages = collect_global(&mut receiver, 3);
    assert_eq!(
        messages.len(),
        3,
        "wildcard binds must receive IPv4 and IPv6 on both logical channels"
    );
    let received: Vec<(Vec<u8>, SocketAddr)> = messages
        .into_iter()
        .map(|message| (message.payload, message.source))
        .collect();
    assert!(received.iter().any(|(payload, source)| {
        payload == b"from v4 primary" && source.is_ipv4() && source.port() != 0
    }));
    assert!(received.iter().any(|(payload, source)| {
        payload == b"from v6 primary" && source.is_ipv6() && source.port() != 0
    }));
    assert!(received.iter().any(|(payload, source)| {
        payload == b"from v6 alternate" && source.is_ipv6() && source.port() != 0
    }));
}

#[test]
fn explicit_ipv6_loopback_pair_exchanges_reliable_messages() {
    if UdpSocket::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, 0))).is_err() {
        eprintln!("skipping IPv6 loopback exchange test: IPv6 is unavailable");
        return;
    }
    let bind = SocketAddr::from((Ipv6Addr::LOCALHOST, 0));
    let config = UdpBindConfig {
        primary: bind,
        alternate: bind,
    };
    let mut left = LanUdpTransport::bind(config, connections()).unwrap();
    let mut right = LanUdpTransport::bind(config, connections()).unwrap();
    let left_addr = left.primary_addr().unwrap();
    let right_addr = right.primary_addr().unwrap();
    assert!(left_addr.is_ipv6());
    assert!(right_addr.is_ipv6());
    left.connections_mut().add_peer(1, right_addr).unwrap();
    right.connections_mut().add_peer(0, left_addr).unwrap();
    assert!(left.connections_mut().send_to(1, b"hello ipv6", Delivery::Reliable));

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut received = None;
    let mut acknowledged = false;
    while Instant::now() < deadline && (received.is_none() || !acknowledged) {
        left.service(1);
        let report = right.service(1);
        assert!(report.first_io_error.is_none(), "{report:?}");
        if received.is_none() {
            received = right.pop_received();
        }
        acknowledged = left.connections().queued_send_count(1) == Some(0);
        std::thread::yield_now();
    }
    let message = received.expect("IPv6 loopback datagram reaches the admitted peer");
    assert_eq!(message.peer_id, 0);
    assert_eq!(message.payload, b"hello ipv6");
    assert!(acknowledged, "the reliable IPv6 ACK returns to the sender");
}

#[test]
fn wildcard_pair_exchanges_reliable_messages_over_ipv6_loopback() {
    if UdpSocket::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, 0))).is_err() {
        eprintln!("skipping IPv6 loopback exchange: IPv6 is unavailable");
        return;
    }
    let wildcard = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    let config = UdpBindConfig {
        primary: wildcard,
        alternate: wildcard,
    };
    let mut left = LanUdpTransport::bind(config, connections()).unwrap();
    let mut right = LanUdpTransport::bind(config, connections()).unwrap();
    let left_v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, left.primary_addr().unwrap().port()));
    let right_v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, right.primary_addr().unwrap().port()));
    left.connections_mut().add_peer(1, right_v6).unwrap();
    right.connections_mut().add_peer(0, left_v6).unwrap();
    assert!(
        left.connections_mut()
            .send_to(1, b"wildcard ipv6", Delivery::Reliable)
    );

    let deadline = Instant::now() + Duration::from_secs(2);
    let mut received = None;
    while Instant::now() < deadline && received.is_none() {
        left.service(1);
        let report = right.service(1);
        assert!(report.first_io_error.is_none(), "{report:?}");
        received = right.pop_received();
        std::thread::yield_now();
    }
    let message = received.expect("wildcard IPv6 loopback datagram reaches the admitted peer");
    assert_eq!(message.peer_id, 0);
    assert_eq!(message.payload, b"wildcard ipv6");
}

#[test]
fn wildcard_bind_configures_ipv4_broadcast_targets() {
    let wildcard = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    let mut receiver = LanUdpTransport::bind(
        UdpBindConfig {
            primary: wildcard,
            alternate: wildcard,
        },
        connections(),
    )
    .unwrap();
    let target = SocketAddr::from((Ipv4Addr::BROADCAST, DEFAULT_LAN_PORT));
    receiver.set_broadcast_targets(&[target]).unwrap();
    receiver.set_broadcast_targets(&[]).unwrap();
}

#[test]
fn explicit_ipv6_bind_accepts_unicast_discovery_targets() {
    if UdpSocket::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, 0))).is_err() {
        eprintln!("skipping IPv6 discovery target test: IPv6 is unavailable");
        return;
    }
    let bind = SocketAddr::from((Ipv6Addr::LOCALHOST, 0));
    let mut transport = LanUdpTransport::bind(
        UdpBindConfig {
            primary: bind,
            alternate: bind,
        },
        connections(),
    )
    .unwrap();
    let target = SocketAddr::from((Ipv6Addr::LOCALHOST, DEFAULT_LAN_PORT));
    let broadcast = SocketAddr::from((Ipv4Addr::BROADCAST, DEFAULT_LAN_PORT));
    transport.set_broadcast_targets(&[broadcast, target]).unwrap();
    assert_eq!(transport.lock().broadcast_targets, [target]);
    transport.set_broadcast_targets(&[]).unwrap();
}

#[test]
fn only_an_ephemeral_pair_retries_a_companion_port_collision() {
    let wildcard = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    let mut collisions = 0;
    let pair = SocketSet::bind_with(wildcard, "test", |address| {
        if address.is_ipv6() {
            collisions += 1;
            if collisions == 1 {
                return Err(io::ErrorKind::AddrInUse.into());
            }
        }
        bind_udp_socket(address)
    })
    .unwrap();
    assert!(collisions >= 2);
    assert_ne!(pair.local_addr().unwrap().port(), 0);

    for (port, limit) in [(1234, 1), (0, 8)] {
        let mut attempts = 0;
        let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, port));
        let error = SocketSet::bind_with(address, "test", |candidate| {
            if candidate.is_ipv4() {
                // Reserve a local port for the first socket without claiming
                // the game's real LAN port from another process.
                return Ok(raw_peer());
            }
            attempts += 1;
            assert!(attempts <= limit);
            Err(io::ErrorKind::AddrInUse.into())
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
        assert_eq!(attempts, limit);
    }
}

#[test]
fn unavailable_requested_family_falls_back_only_for_wildcards() {
    let unavailable = |address: SocketAddr| {
        if address.is_ipv6() {
            Err(io::ErrorKind::AddrNotAvailable.into())
        } else {
            bind_udp_socket(address)
        }
    };
    let wildcard = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0));
    let sockets = SocketSet::bind_with(wildcard, "test", unavailable).unwrap();
    assert!(sockets.local_addr().unwrap().is_ipv4());
    let explicit = SocketAddr::from((Ipv6Addr::LOCALHOST, 0));
    assert_eq!(
        SocketSet::bind_with(explicit, "test", unavailable)
            .unwrap_err()
            .kind(),
        io::ErrorKind::AddrNotAvailable
    );
}

#[test]
fn an_idle_companion_leaves_the_whole_receive_budget_to_ipv4() {
    let wildcard = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    let wire = LanUdpTransport::bind(
        UdpBindConfig {
            primary: wildcard,
            alternate: wildcard,
        },
        connections(),
    )
    .unwrap();
    let sender = raw_peer();
    let target = (Ipv4Addr::LOCALHOST, wire.primary_addr().unwrap().port());
    for i in 0..5 {
        sender
            .send_to(&datagram(&global_frame(&[i])), target)
            .unwrap();
    }
    test_support::settle_loopback();
    assert_eq!(wire.lock().service(1, 4).received_datagrams, 4);
    assert_eq!(wire.lock().service(2, 4).received_datagrams, 1);
}

#[test]
fn companion_bind_only_ignores_unavailable_family_errors() {
    assert!(family_unavailable(&io::Error::from(
        io::ErrorKind::AddrNotAvailable
    )));
    assert!(family_unavailable(&io::Error::from(
        io::ErrorKind::Unsupported
    )));
    assert!(!family_unavailable(&io::Error::from(
        io::ErrorKind::AddrInUse
    )));
    assert!(!family_unavailable(&io::Error::from(
        io::ErrorKind::PermissionDenied
    )));
}

/// The route keeps only a certificate its session admits: one for the
/// ticket's room that names its source.
#[test]
fn a_relay_route_refuses_an_ordering_certificate_for_another_room() {
    use vera20k_relay_protocol::{SecretKey, Ticket, derive_packet_key};

    let key = SecretKey::new([31; 32]);
    let ticket = Ticket {
        room: [27; 16],
        player: [1; 16],
        source: 0,
        generation: 1,
        expires: 300,
        nonce: [3; 16],
    }
    .sign(&key)
    .unwrap();
    let mut wire = transport();
    wire.enable_relay(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 9)),
        &ticket,
        *derive_packet_key(&key, &ticket).expose_for_https(),
        [29; 32],
    )
    .unwrap();
    let certificate = |room| {
        OrderingCertificate {
            room,
            sources_mask: 0b11,
            tick_hz: 30,
            expires: 2000,
            pacing: Default::default(),
            ordered_alone: false,
        }
        .sign(&key)
        .unwrap()
    };
    assert!(
        wire.set_ordering_certificate(certificate([28; 16]))
            .is_err()
    );
    assert_eq!(wire.ordering_certificate(), None);
    wire.set_ordering_certificate(certificate([27; 16]))
        .unwrap();
}

/// Two players' transports on one relay, admitted by the returned tick.
fn players_on_a_relay() -> (test_support::ServedRelay, [LanUdpTransport; 2], u32) {
    let mut relay = test_support::ServedRelay::new();
    let mut players = [transport(), transport()];
    for (source, player) in (0..).zip(&mut players) {
        relay.invite(player, source);
    }
    let mut tick = 0;
    while !players.iter().all(LanUdpTransport::relay_ready) {
        assert!(tick < 100, "the relay did not let the players in");
        for player in &mut players {
            player.service(tick);
        }
        relay.serve();
        tick += 1;
    }
    for player in &mut players {
        player.service(tick);
    }
    relay.serve();
    (relay, players, tick)
}

/// The other player hears it at once and every copy after it. The last comes
/// with the Leave, after which the relay forwards nothing from this player.
#[test]
fn a_start_given_up_reaches_the_other_player_then_the_relay() {
    let (mut relay, [mut leaver, mut other], start) = players_on_a_relay();
    leaver.abandon_start(b"gone");
    assert!(leaver.relay_retirement_pending() && !leaver.relay_ready());
    // The last of these rounds is the first one with a Leave.
    for copy in 0..=u32::from(RELAY_FAREWELL_COPIES) {
        let tick = start + copy * RELAY_FAREWELL_TICKS;
        leaver.service(tick);
        relay.serve();
        other.service(tick);
        let heard = other.pop_global_received().expect("a copy each round");
        assert_eq!(heard.payload, b"gone");
        assert_eq!(heard.source, relay_peer_endpoint(0).unwrap());
        assert!(other.pop_global_received().is_none());
        assert!(leaver.relay_retirement_pending());
    }
    leaver.service(start + RELAY_LEAVE_TICKS + 1);
    assert!(!leaver.relay_retirement_pending(), "the relay let it go");
}

/// A player who still loads hears of a failed start from this farewell alone,
/// and the relay forwards none once it has the Leave. So any one copy must be
/// enough, also the one that is sent together with the Leave.
#[test]
fn one_copy_of_a_farewell_is_enough() {
    for kept in 0..=u32::from(RELAY_FAREWELL_COPIES) {
        let (mut relay, [mut leaver, mut other], start) = players_on_a_relay();
        leaver.abandon_start(b"gone");
        let mut heard = Vec::new();
        for copy in 0..=u32::from(RELAY_FAREWELL_COPIES) {
            let tick = start + copy * RELAY_FAREWELL_TICKS;
            leaver.service(tick);
            if copy == kept {
                relay.serve();
            } else {
                assert_ne!(relay.hear().len(), 0, "lost on the way");
            }
            other.service(tick);
            heard.extend(other.pop_global_received().map(|message| message.payload));
        }
        assert_eq!(heard, [b"gone"], "only copy {kept} got through");
    }
}

/// A player who loads gets a new key for the relay. While its first packet
/// under that key is on its way, or lost, the relay still sends under the old
/// one, and a farewell that comes then is heard as well.
#[test]
fn a_farewell_under_a_key_just_replaced_is_heard() {
    let (mut relay, [mut leaver, mut other], mut tick) = players_on_a_relay();
    let old = other.relay_hop_session();
    relay.renew(&mut other, 1);
    loop {
        tick += 1;
        other.service(tick);
        if other.relay_hop_session() != old {
            break;
        }
        assert!(tick < 200, "the relay did not take the new key");
        relay.serve();
    }
    assert_ne!(relay.hear().len(), 0, "lost on the way");

    leaver.abandon_start(b"gone");
    leaver.service(tick);
    relay.serve();
    other.service(tick);
    let heard = other.pop_global_received().expect("the farewell");
    assert_eq!(heard.payload, b"gone");
    assert_eq!(heard.source, relay_peer_endpoint(0).unwrap());
}

/// A relay that no longer answers must not hold up the next match for long.
/// The game that closes meanwhile keeps to the departure under way.
#[test]
fn a_start_given_up_waits_five_seconds_for_the_relay() {
    let (mut relay, [mut leaver, mut other], start) = players_on_a_relay();
    leaver.abandon_start(b"gone");
    leaver.retire_relay();
    let mut rounds = Vec::new();
    let mut tick = 0;
    while leaver.relay_retirement_pending() {
        leaver.service(start + tick);
        let sent = relay.hear().len();
        if sent != 0 {
            rounds.push((tick, sent));
        }
        tick += 1;
    }
    let alone = (0..u32::from(RELAY_FAREWELL_COPIES)).map(|copy| (copy * RELAY_FAREWELL_TICKS, 1));
    let leaves = (1..=u32::from(RELAY_FAREWELL_LEAVES)).map(|leave| (leave * RELAY_LEAVE_TICKS, 2));
    assert_eq!(rounds, alone.chain(leaves).collect::<Vec<_>>());
    assert_eq!((tick - 1) * 16, 5120, "milliseconds until it gives up");

    // The place of a player who never reported ready is given up unsaid.
    other.retire_relay();
    assert!(!other.relay_retirement_pending());
    other.service(start + tick);
    assert!(relay.hear().is_empty());
}

#[test]
fn raw_send_errors_preserve_owned_bytes_destination_and_fifo_order() {
    let mut queue = UdpSendQueue::default();
    let mut report = UdpServiceReport::default();
    let first = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let second = SocketAddr::from((Ipv4Addr::LOCALHOST, 4321));
    let mut frame = connection_frame(1, 4, b"unreliable");
    let original = datagram(&frame);
    let ack = connection_frame(2, 8, &[]);
    let mut attempts = Vec::new();
    queue.send(
        first,
        &frame,
        None,
        UdpChannel::Primary,
        &mut report,
        &mut |bytes, endpoint| {
            attempts.push((endpoint, bytes.to_vec()));
            Err(io::ErrorKind::PermissionDenied.into())
        },
    );
    frame.fill(0xff);
    queue.send(
        second,
        &ack,
        None,
        UdpChannel::Primary,
        &mut report,
        &mut |bytes, endpoint| {
            attempts.push((endpoint, bytes.to_vec()));
            Err(io::ErrorKind::Interrupted.into())
        },
    );
    assert_eq!(queue.pending.len(), 2);
    assert_eq!(report.sent_datagrams, 0);
    assert_eq!(report.send_would_block, 0);
    assert_eq!(
        report.first_io_error.as_ref().unwrap().error.kind(),
        io::ErrorKind::PermissionDenied
    );
    queue.service(UdpChannel::Primary, &mut report, &mut |bytes, endpoint| {
        attempts.push((endpoint, bytes.to_vec()));
        Ok(0) // Native retires every non--1 return, including a short result.
    });
    assert_eq!(queue.pending.len(), 1);
    queue.service(UdpChannel::Primary, &mut report, &mut |bytes, endpoint| {
        attempts.push((endpoint, bytes.to_vec()));
        Ok(bytes.len())
    });
    assert_eq!(report.sent_datagrams, 2);
    assert!(queue.pending.is_empty());
    let normalized = SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_LAN_PORT));
    assert_eq!(attempts[..3], vec![(normalized, original); 3]);
    assert_eq!(attempts[3], (second, datagram(&ack)));
}

#[test]
fn would_block_retires_raw_attempt_while_reliable_owner_can_retry() {
    let mut connections = connections();
    let endpoint = SocketAddr::from((Ipv4Addr::LOCALHOST, 4321));
    connections.add_peer(1, endpoint).unwrap();
    assert!(connections.send_to(1, b"retry", Delivery::Reliable));
    let mut queue = UdpSendQueue::default();
    let mut report = UdpServiceReport::default();
    let mut attempted = Vec::new();
    connections.service(1, &mut |endpoint, frame| {
        queue.send(
            endpoint,
            frame,
            None,
            UdpChannel::Primary,
            &mut report,
            &mut |bytes, _| {
                attempted.push(bytes.to_vec());
                Err(io::ErrorKind::WouldBlock.into())
            },
        );
    });
    assert_eq!(report.send_would_block, 1);
    assert!(report.first_io_error.is_none());
    assert!(queue.pending.is_empty());
    assert_eq!(connections.queued_send_count(1), Some(1));
    queue.service(UdpChannel::Primary, &mut report, &mut |_, _| {
        panic!("a retired raw attempt cannot be serviced again")
    });
    connections.service(2, &mut |endpoint, frame| {
        queue.send(
            endpoint,
            frame,
            None,
            UdpChannel::Primary,
            &mut report,
            &mut |bytes, _| {
                attempted.push(bytes.to_vec());
                Ok(bytes.len())
            },
        );
    });
    assert_eq!(attempted.len(), 2);
    assert_eq!(attempted[0], attempted[1]);
    assert!(queue.pending.is_empty());
    assert_eq!(connections.queued_send_count(1), Some(1));
}

#[test]
fn response_time_matches_native_private_maximum_excluding_primary_global() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/storage_oracle/lan_manager_timing.json",
    ))
    .unwrap();
    for case in corpus["response_maximum"].as_array().unwrap() {
        let mut wire = transport();
        for (index, mean) in case["private"].as_array().unwrap().iter().enumerate() {
            let id = index as i32;
            let peer = SocketAddr::from((Ipv4Addr::LOCALHOST, 10000 + index as u16));
            let mean = mean.as_u64().unwrap() as u32;
            wire.connections_mut().add_peer(id, peer).unwrap();
            assert!(
                wire.connections_mut()
                    .send_to(id, b"sample", Delivery::Reliable)
            );
            wire.connections_mut().service(1, &mut |_, _| {});
            wire.connections_mut()
                .receive(peer, &connection_frame(2, 0, &[]), &mut |_, _| {})
                .unwrap();
            wire.connections_mut()
                .service(1_u32.wrapping_add(mean), &mut |_, _| {});
            assert_eq!(wire.connections().mean_response_time(id), Some(mean));
        }
        let primary = case["primary"].as_u64().unwrap() as u32;
        let endpoint = SocketAddr::from((Ipv4Addr::LOCALHOST, 20000));
        assert!(wire.global_mut().send(
            b"primary sample",
            GlobalDestination::direct(endpoint),
            Delivery::Reliable,
            0
        ));
        let mut ack = Vec::new();
        wire.global_mut()
            .service(1, &mut |_, frame| ack = frame.to_vec());
        ack[2] = 2;
        wire.global_mut()
            .receive(endpoint, 0, &ack, &mut |_, _| {})
            .unwrap();
        wire.global_mut()
            .service(1_u32.wrapping_add(primary), &mut |_, _| {});
        assert_eq!(wire.global().mean_response_time(), primary);
        assert_eq!(
            u64::from(wire.response_time()),
            case["result"].as_u64().unwrap(),
            "{}",
            case["name"]
        );
    }
}

/// Winsock reports the ICMP port-unreachable an earlier send drew as
/// WSAECONNRESET on a later read; the datagram behind it arrives in the same
/// pass. Other platforms report nothing on an unconnected socket.
#[cfg(windows)]
#[test]
fn port_unreachable_from_an_earlier_send_does_not_end_the_receive_pass() {
    let mut receiver = transport();
    let closed = raw_peer().local_addr().unwrap();
    receiver.lock().primary.send_to(b"gone", closed).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let mut frame = vec![0x36, 0x12, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0xaa];
    frame.extend(b"after reset");
    raw_peer()
        .send_to(&datagram(&frame), receiver.primary_addr().unwrap())
        .unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let report = receiver.service(1);
    let failure = report.first_io_error.as_ref().expect("WSAECONNRESET");
    assert_eq!(failure.error.raw_os_error(), Some(10054));
    assert_eq!(
        receiver.pop_global_received().unwrap().payload,
        b"after reset"
    );
}

#[test]
fn malformed_checksum_unknown_source_and_oversize_never_enter_reliable_delivery() {
    let mut receiver = transport();
    let sender = raw_peer();
    receiver
        .connections_mut()
        .add_peer(3, sender.local_addr().unwrap())
        .unwrap();
    let destination = receiver.primary_addr().unwrap();
    sender.send_to(&[1, 2, 3], destination).unwrap();
    let mut corrupt = datagram(&connection_frame(0, 0, b"corrupted"));
    *corrupt.last_mut().unwrap() ^= 1;
    sender.send_to(&corrupt, destination).unwrap();
    sender
        .send_to(&vec![0; UDP_DATAGRAM_CAPACITY + 5], destination)
        .unwrap();
    sender.send_to(&datagram(&[0xaa]), destination).unwrap();
    let stranger = raw_peer();
    stranger
        .send_to(&datagram(&connection_frame(0, 0, b"unknown")), destination)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut count = 0;
    let mut malformed = 0;
    let mut rejected = 0;
    while count < 5 {
        let report = receiver.service(1);
        assert!(report.first_io_error.is_none(), "{report:?}");
        count += report.received_datagrams;
        malformed += report.malformed_datagrams;
        rejected += report.rejected_connections;
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(malformed, 3);
    assert_eq!(rejected, 2);
    assert!(receiver.pop_received().is_none());
}

#[test]
fn dropping_transport_closes_both_bound_sockets_and_all_connection_state() {
    let mut first = transport();
    let config = UdpBindConfig {
        primary: first.primary_addr().unwrap(),
        alternate: first.alternate_addr().unwrap(),
    };
    first
        .connections_mut()
        .add_peer(10, SocketAddr::from((Ipv4Addr::LOCALHOST, 1234)))
        .unwrap();
    assert!(
        first
            .connections_mut()
            .send_to(10, b"queued", Delivery::Reliable)
    );
    let mut report = UdpServiceReport::default();
    let mut io = first.lock();
    let UdpIo {
        primary_send,
        alternate_send,
        ..
    } = &mut *io;
    for (queue, channel) in [
        (primary_send, UdpChannel::Primary),
        (alternate_send, UdpChannel::Alternate),
    ] {
        queue.send(
            SocketAddr::from((Ipv4Addr::LOCALHOST, 1234)),
            b"old raw attempt",
            None,
            channel,
            &mut report,
            &mut |_, _| Err(io::ErrorKind::PermissionDenied.into()),
        );
        assert_eq!(queue.pending.len(), 1);
    }
    drop(io);
    drop(first);
    let fresh = LanUdpTransport::bind(config, connections()).unwrap();
    assert_eq!(fresh.connections().peers().len(), 0);
    assert!(fresh.lock().primary_send.pending.is_empty());
    assert!(fresh.lock().alternate_send.pending.is_empty());
    assert_eq!(fresh.primary_addr().unwrap(), config.primary);
    assert_eq!(fresh.alternate_addr().unwrap(), config.alternate);
}
