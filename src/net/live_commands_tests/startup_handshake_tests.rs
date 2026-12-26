//! Start admission tests: start identity and agreement checks, the startup READY
//! barrier and its retries, initial response histories and the initial probe cadence.

use super::*;

/// Games that load the same world but would play it differently, another
/// build, other rules or picture and model files the simulation reads
/// differently, never certify one start; the start report names the part
/// that differs.
#[test]
fn start_identity_differs_by_build_and_by_rules() {
    let agreement = |version: &str, rules: &str, file_inputs: u64| {
        let rate = NonZeroU32::new(1).unwrap();
        StartupAgreement::new(
            [(0, 0), (1, 1)],
            [0, 1],
            73,
            10,
            30,
            rate,
            0,
            file_inputs,
            version,
            rules,
        )
        .unwrap()
    };
    let base = agreement("1.0:a:0000", "rules", 0);
    for (other, part) in [
        (agreement("1.0:b:0000", "rules", 0), "build"),
        (agreement("1.0:a:0000", "other", 0), "rules"),
        (agreement("1.0:a:0000", "rules", 7), "asset_files"),
    ] {
        assert_ne!(
            other.sequencing_identity().unwrap().0,
            base.sequencing_identity().unwrap().0
        );
        let differs: Vec<_> = base
            .report_parts()
            .into_iter()
            .zip(other.report_parts())
            .filter(|(ours, theirs)| ours != theirs)
            .map(|(ours, _)| ours.0)
            .collect();
        assert_eq!(differs, [part]);
    }
}

/// A byte-preserving two-socket test relay. It only loses one current READY
/// and replays three retired datagrams; all controls, checksums and ACKs come
/// from the production transport and reliability owners.
#[test]
fn startup_ready_retries_after_release_and_old_scope_cannot_certify_rematch() {
    use crate::net::lan_messages::SessionScope;

    struct Proxy {
        sockets: [UdpSocket; 2],
        endpoints: [SocketAddrV4; 2],
        hold_ready: bool,
        ready_attempts: usize,
        held: Option<Vec<u8>>,
        old_hello: Option<Vec<u8>>,
        old_ready: Option<Vec<u8>>,
        old_ack: Option<Vec<u8>>,
    }
    impl Proxy {
        fn pump(&mut self) {
            // The LAN scope header, the UDP checksum, then ConnectionClass.
            use crate::net::udp::{CHECKSUM_LEN, LAN_SCOPE_HEADER_LEN, LAN_SCOPE_MAGIC};
            const CONNECTION_OFFSET: usize = LAN_SCOPE_HEADER_LEN + CHECKSUM_LEN;
            for side in 0..2 {
                loop {
                    let mut packet = [0; crate::net::udp::UDP_DATAGRAM_CAPACITY];
                    let (len, source) = match self.sockets[side].recv_from(&mut packet) {
                        Ok(received) => received,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(error) => panic!("proxy receive: {error}"),
                    };
                    assert_eq!(source, std::net::SocketAddr::V4(self.endpoints[side]));
                    let packet = &packet[..len];
                    assert!(packet.starts_with(LAN_SCOPE_MAGIC));
                    let frame = &packet[CONNECTION_OFFSET..];
                    let control = frame
                        .get(crate::net::reliable::CONNECTION_HEADER_LEN..)
                        .filter(|payload| payload.starts_with(b"VSA1"));
                    if side == 0
                        && let Some(control) = control
                    {
                        if control[4] == 1 {
                            self.old_hello.get_or_insert_with(|| packet.to_vec());
                        }
                        if control[4] == 2 {
                            self.old_ready.get_or_insert_with(|| packet.to_vec());
                            if self.hold_ready {
                                self.ready_attempts += 1;
                                self.held = Some(packet.to_vec());
                                continue;
                            }
                        }
                    }
                    if side == 1 && frame[2] == 2 && crate::net::reliable::sequence(frame) == 0 {
                        self.old_ack.get_or_insert_with(|| packet.to_vec());
                    }
                    self.sockets[1 - side]
                        .send_to(packet, self.endpoints[1 - side])
                        .unwrap();
                }
            }
        }
    }
    let mut wires = [transport(), transport()];
    let mut proxy = Proxy {
        sockets: std::array::from_fn(|_| {
            let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            socket.set_nonblocking(true).unwrap();
            socket
        }),
        endpoints: wires.each_ref().map(|wire| wire.primary_addr().unwrap()),
        hold_ready: true,
        ready_attempts: 0,
        held: None,
        old_hello: None,
        old_ready: None,
        old_ack: None,
    };
    let proxy_addresses =
        proxy
            .sockets
            .each_ref()
            .map(|socket| match socket.local_addr().unwrap() {
                std::net::SocketAddr::V4(address) => address,
                _ => unreachable!(),
            });
    let scope = |epoch| SessionScope {
        epoch: [epoch; 16],
        revision: 1,
    };
    let rate = NonZeroU32::new(5).unwrap();
    for (side, wire) in wires.iter_mut().enumerate() {
        wire.set_lan_scope(scope(1)).unwrap();
        wire.connections_mut()
            .add_peer((1 - side) as i32, proxy_addresses[side])
            .unwrap();
        wire.connections_mut().set_timing(RetryTiming {
            retry_delta: 3,
            max_retries: u32::MAX,
            timeout: 600,
        });
    }
    let agreement = StartupAgreement::new(
        [(0, 0), (1, 1)],
        [0, 1],
        73,
        10,
        30,
        rate,
        Simulation::with_seed(73).state_hash(),
        0,
        "",
        "",
    )
    .unwrap();
    let mut clients = wires
        .into_iter()
        .enumerate()
        .map(|(side, wire)| {
            LiveCommandSession::new(
                agreement.clone(),
                wire,
                side as i8,
                73,
                rate,
                LiveCommandMode::Lan,
                None,
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let mut worlds = [Simulation::with_seed(73), Simulation::with_seed(73)];
    let context = NetworkQueueContext {
        frame: 0,
        checksum: 7,
    };
    let mut passes = [NetworkQueuePass::Waiting; 2];
    let mut now = 100;
    let started = Instant::now();
    while passes[0] == NetworkQueuePass::Waiting {
        for side in 0..2 {
            passes[side] = clients[side]
                .poll(
                    &mut worlds[side].network_command_queues(),
                    context,
                    10,
                    now,
                    now * 16,
                    0,
                )
                .unwrap();
        }
        proxy.pump();
        now += 1;
        assert!(started.elapsed() < STALL_LIMIT);
        std::thread::yield_now();
    }
    assert_eq!(
        passes,
        [NetworkQueuePass::SkipDispatch, NetworkQueuePass::Waiting]
    );
    assert!(!clients[0].startup_pending());
    assert!(clients[1].startup_pending());
    while clients[0].connections().queued_send_count(1) != Some(1) {
        clients[0].service_transport(now);
        passes[1] = clients[1]
            .poll(
                &mut worlds[1].network_command_queues(),
                context,
                10,
                now,
                now * 16,
                0,
            )
            .unwrap();
        proxy.pump();
        now += 1;
        assert!(started.elapsed() < STALL_LIMIT);
        std::thread::yield_now();
    }
    // The private reliable owner reports timeout but keeps the SAME entry and
    // retry cadence. No new startup retry owner or timer extends native waits.
    now += 700;
    clients[0].service_transport(now);
    proxy.pump();
    assert_eq!(
        clients[0].take_service_report().unwrap().failed_peer,
        Some(1)
    );
    while proxy.ready_attempts < 2 {
        proxy.pump();
        assert!(started.elapsed() < STALL_LIMIT);
        std::thread::yield_now();
    }
    proxy.hold_ready = false;
    proxy.sockets[1]
        .send_to(proxy.held.take().unwrap().as_slice(), proxy.endpoints[1])
        .unwrap();
    while passes[1] == NetworkQueuePass::Waiting
        || clients.iter().enumerate().any(|(side, client)| {
            client.connections().queued_send_count((1 - side) as i32) != Some(0)
        })
    {
        for side in 0..2 {
            passes[side] = clients[side]
                .poll(
                    &mut worlds[side].network_command_queues(),
                    context,
                    10,
                    now,
                    now * 16,
                    0,
                )
                .unwrap();
            clients[side].service_transport(now);
        }
        proxy.pump();
        now += 1;
        assert!(started.elapsed() < STALL_LIMIT);
        std::thread::yield_now();
    }
    assert_eq!(passes, [NetworkQueuePass::SkipDispatch; 2]);
    // Keep both physical sockets and endpoints; retire only the match scope.
    worlds = [Simulation::with_seed(73), Simulation::with_seed(73)];
    let mut clients = clients
        .into_iter()
        .enumerate()
        .map(|(side, client)| {
            let mut wire = client.into_transport();
            wire.clear_lan_scope();
            wire.set_lan_scope(scope(2)).unwrap();
            wire.connections_mut()
                .add_peer((1 - side) as i32, proxy_addresses[side])
                .unwrap();
            LiveCommandSession::new(
                agreement.clone(),
                wire,
                side as i8,
                73,
                rate,
                LiveCommandMode::Lan,
                None,
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        clients[0]
            .poll(
                &mut worlds[0].network_command_queues(),
                context,
                10,
                now,
                now * 16,
                0
            )
            .unwrap(),
        NetworkQueuePass::Waiting
    );
    // Sequence zero is reused by the real reliability owner. An old ACK must
    // not retire the fresh HELLO, even with identical seed/world/endpoints.
    clients[0].take_service_report();
    proxy.sockets[0]
        .send_to(proxy.old_ack.as_ref().unwrap(), proxy.endpoints[0])
        .unwrap();
    let deadline = Instant::now() + STALL_LIMIT;
    loop {
        clients[0].service_transport(now);
        if clients[0]
            .take_service_report()
            .is_some_and(|report| report.malformed_datagrams != 0)
        {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(clients[0].connections().queued_send_count(1), Some(1));
    for old in [&proxy.old_hello, &proxy.old_ready] {
        proxy.sockets[1]
            .send_to(old.as_ref().unwrap(), proxy.endpoints[1])
            .unwrap();
    }
    let mut rejected = 0;
    let deadline = Instant::now() + STALL_LIMIT;
    while rejected < 2 {
        clients[1].service_transport(now);
        rejected += clients[1]
            .take_service_report()
            .unwrap()
            .malformed_datagrams;
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(
        clients[1]
            .poll(
                &mut worlds[1].network_command_queues(),
                context,
                10,
                now,
                now * 16,
                0
            )
            .unwrap(),
        NetworkQueuePass::Waiting
    );
    assert!(clients[1].startup_pending());
    assert_eq!(clients[1].sent_commands(), 0);
    assert!(clients[1].peers().iter().all(|peer| peer.frame() == -1));
    passes = [NetworkQueuePass::Waiting; 2];
    while passes.contains(&NetworkQueuePass::Waiting) {
        for side in 0..2 {
            passes[side] = clients[side]
                .poll(
                    &mut worlds[side].network_command_queues(),
                    context,
                    10,
                    now,
                    now * 16,
                    0,
                )
                .unwrap();
        }
        proxy.pump();
        now += 1;
        assert!(started.elapsed() < STALL_LIMIT);
        std::thread::yield_now();
    }
    assert_eq!(passes, [NetworkQueuePass::SkipDispatch; 2]);
}

#[test]
fn initial_barrier_off_cadence_and_positive_frame_use_one_native_queue() {
    let (mut left, mut right) = pair(73);
    let mut a = Simulation::new();
    let mut b = Simulation::new();
    assert_eq!(
        poll_pair(&mut left, &mut right, &mut a, &mut b, 0),
        (
            NetworkQueuePass::SkipDispatch,
            NetworkQueuePass::SkipDispatch
        )
    );
    let command = CommandRecord::encode(6, 0, 1, &[42, 0, 0, 0, 0x34]).unwrap();
    assert!(a.issue_local_command(CommandEnvelope::synchronized(command, 1)));
    for frame in 1..5 {
        assert_eq!(
            poll_pair(&mut left, &mut right, &mut a, &mut b, frame),
            (
                NetworkQueuePass::SkipDispatch,
                NetworkQueuePass::SkipDispatch
            )
        );
        assert_eq!(a.network_command_queues().local_len(), 1);
    }
    assert_eq!(
        poll_pair(&mut left, &mut right, &mut a, &mut b, 5),
        (NetworkQueuePass::Dispatch, NetworkQueuePass::Dispatch)
    );
    assert_eq!(left.sent_commands(), 1);
    assert_eq!(right.sent_commands(), 0);
    assert_eq!(a.network_command_queues().local_len(), 0);
    assert_eq!(b.network_command_queues().local_len(), 0);
    // The same frame result is idempotent and cannot create another send.
    assert_eq!(
        left.poll(
            &mut a.network_command_queues(),
            NetworkQueueContext {
                frame: 5,
                checksum: 0x12345678
            },
            10,
            1001,
            (1001_u32).wrapping_mul(16),
            0
        )
        .unwrap(),
        NetworkQueuePass::Dispatch
    );
    assert_eq!(left.sent_commands(), 1);
    // Frame5 still has credit from the frame0 packet, so it may dispatch
    // before the other socket's frame5 packet arrives. At frame10 the strict
    // minimum-frame gate6495F9 requires newer progress; its command count
    // must also be satisfied before the delayed event can execute at15.
    for frame in 6..=10 {
        poll_pair(&mut left, &mut right, &mut a, &mut b, frame);
    }
    for world in [&a, &b] {
        let records = world.pending_command_snapshot();
        assert_eq!(
            records
                .iter()
                .filter(|event| matches!(&event.payload,
            crate::sim::command::Command::SynchronizedRecord { record }
            if record.opcode() == 6 && record.frame_stamp() == 15 && record.house_id() == 0))
                .count(),
            1
        );
    }
}

#[test]
fn initial_response_histories_clear_only_on_successful_barrier_once() {
    use crate::net::global::GlobalDestination;
    use crate::net::reliable::connection_prefix;

    fn seed_history(
        live: &mut LiveCommandSession,
        endpoint: SocketAddrV4,
        sequence: u32,
        now: u32,
    ) {
        assert!(live.transport.connections_mut().send_to(
            1,
            b"private history",
            Delivery::Reliable
        ));
        live.transport
            .connections_mut()
            .service(now, &mut |_, _| {});
        live.transport
            .connections_mut()
            .receive(
                endpoint,
                &connection_prefix(0xaa04, 2, sequence + 2, 0),
                &mut |_, _| {},
            )
            .unwrap();
        live.transport
            .connections_mut()
            .service(now + 11, &mut |_, _| {});
        assert!(live.global_mut().send(
            b"global history",
            GlobalDestination::direct(endpoint),
            Delivery::Reliable,
            0
        ));
        live.global_mut().service(now, &mut |_, _| {});
        live.global_mut()
            .receive(
                endpoint,
                0,
                &connection_prefix(0x1236, 2, sequence, 2),
                &mut |_, _| {},
            )
            .unwrap();
        live.global_mut().service(now + 22, &mut |_, _| {});
    }

    let mut wire = transport();
    let peer_socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let std::net::SocketAddr::V4(peer) = peer_socket.local_addr().unwrap() else {
        unreachable!()
    };
    wire.connections_mut().add_peer(1, peer).unwrap();
    let mut live = LiveCommandSession::new(
        fixture_agreement(&wire, 0, 73, NonZeroU32::new(5).unwrap()),
        wire,
        0,
        73,
        NonZeroU32::new(5).unwrap(),
        LiveCommandMode::Lan,
        None,
    )
    .unwrap();
    certify_native_probe_fixture(&mut live);
    seed_history(&mut live, peer, 0, 100);
    let mut sim = Simulation::new();
    let context = NetworkQueueContext {
        frame: 0,
        checksum: 0x12345678,
    };
    for now in [1000, 1001] {
        assert_eq!(
            live.poll(
                &mut sim.network_command_queues(),
                context,
                10,
                now,
                now * 16,
                0
            )
            .unwrap(),
            NetworkQueuePass::Waiting
        );
        assert_eq!(live.connections().mean_response_time(1), Some(11));
        assert_eq!(live.global().mean_response_time(), 22);
    }
    let probe = live
        .exchange
        .frame_probe(1, 0, 10, 73, live.policy)
        .unwrap();
    live.exchange
        .receive(1, &probe, 73, &mut sim.network_command_queues(), 1)
        .unwrap();
    assert_eq!(
        live.poll(
            &mut sim.network_command_queues(),
            context,
            10,
            1002,
            16032,
            0
        )
        .unwrap(),
        NetworkQueuePass::SkipDispatch
    );
    assert_eq!(live.connections().mean_response_time(1), Some(0));
    assert_eq!(live.global().mean_response_time(), 0);
    assert_eq!(live.peers()[0].frame(), 0);

    seed_history(&mut live, peer, 1, 1100);
    for next in [
        context,
        NetworkQueueContext {
            frame: 1,
            ..context
        },
    ] {
        assert_eq!(
            live.poll(&mut sim.network_command_queues(), next, 10, 1200, 19200, 0)
                .unwrap(),
            NetworkQueuePass::SkipDispatch
        );
        assert_eq!(live.connections().mean_response_time(1), Some(11));
        assert_eq!(live.global().mean_response_time(), 22);
    }
}

#[test]
fn ordinary_wait_uses_private_response_history_with_larger_primary_global_mean() {
    use crate::net::global::GlobalDestination;
    use crate::net::reliable::connection_prefix;

    let mut wire = transport();
    let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let std::net::SocketAddr::V4(peer) = receiver.local_addr().unwrap() else {
        unreachable!()
    };
    wire.connections_mut().add_peer(1, peer).unwrap();
    let mut live = LiveCommandSession::new(
        fixture_agreement(&wire, 0, 73, NonZeroU32::new(5).unwrap()),
        wire,
        0,
        73,
        NonZeroU32::new(5).unwrap(),
        LiveCommandMode::Lan,
        None,
    )
    .unwrap();
    certify_native_probe_fixture(&mut live);
    let mut sim = Simulation::new();
    let context = NetworkQueueContext {
        frame: 0,
        checksum: 0x12345678,
    };
    assert_eq!(
        live.poll(
            &mut sim.network_command_queues(),
            context,
            5,
            1000,
            16000,
            0
        )
        .unwrap(),
        NetworkQueuePass::Waiting
    );
    let probe = live.exchange.frame_probe(1, 0, 5, 73, live.policy).unwrap();
    live.exchange
        .receive(1, &probe, 73, &mut sim.network_command_queues(), 1)
        .unwrap();
    assert_eq!(
        live.poll(
            &mut sim.network_command_queues(),
            context,
            5,
            1001,
            16016,
            0
        )
        .unwrap(),
        NetworkQueuePass::SkipDispatch
    );

    assert!(
        live.transport
            .connections_mut()
            .send_to(1, b"private sample", Delivery::Reliable)
    );
    live.transport
        .connections_mut()
        .service(1100, &mut |_, _| {});
    live.transport
        .connections_mut()
        .receive(peer, &connection_prefix(0xaa04, 2, 2, 0), &mut |_, _| {})
        .unwrap();
    live.transport
        .connections_mut()
        .service(1110, &mut |_, _| {});
    assert!(live.global_mut().send(
        b"global sample",
        GlobalDestination::direct(peer),
        Delivery::Reliable,
        0
    ));
    live.global_mut().service(1100, &mut |_, _| {});
    live.global_mut()
        .receive(peer, 0, &connection_prefix(0x1236, 2, 0, 2), &mut |_, _| {})
        .unwrap();
    live.global_mut().service(1300, &mut |_, _| {});
    assert_eq!(live.connections().mean_response_time(1), Some(10));
    assert_eq!(live.global().mean_response_time(), 200);
    for frame in 1..5 {
        assert_eq!(
            live.poll(
                &mut sim.network_command_queues(),
                NetworkQueueContext { frame, ..context },
                5,
                1300 + frame,
                (1300 + frame) * 16,
                0
            )
            .unwrap(),
            NetworkQueuePass::SkipDispatch
        );
    }
    assert_eq!(
        live.poll(
            &mut sim.network_command_queues(),
            NetworkQueueContext {
                frame: 5,
                ..context
            },
            5,
            1305,
            20880,
            0
        )
        .unwrap(),
        NetworkQueuePass::Waiting
    );
    assert_eq!(
        live.wait_info(),
        Some(LiveWaitInfo {
            mode: LiveCommandMode::Lan,
            kind: LiveWaitKind::Ordinary,
            entered_at: 1305,
            response_time_at_entry: 10,
        })
    );
}

#[test]
fn online_initial_probe_waits_for_the_online_table_boundary() {
    let mut wire = transport();
    let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let std::net::SocketAddr::V4(peer) = receiver.local_addr().unwrap() else {
        unreachable!()
    };
    wire.connections_mut().add_peer(1, peer).unwrap();
    let mut live = LiveCommandSession::new(
        fixture_agreement(&wire, 0, 73, NonZeroU32::new(5).unwrap()),
        wire,
        0,
        73,
        NonZeroU32::new(5).unwrap(),
        LiveCommandMode::Wol,
        None,
    )
    .unwrap();
    certify_native_probe_fixture(&mut live);
    let mut sim = Simulation::new();
    let context = NetworkQueueContext {
        frame: 0,
        checksum: 1,
    };
    live.poll(
        &mut sim.network_command_queues(),
        context,
        10,
        1000,
        16000,
        0,
    )
    .unwrap();
    live.take_service_report();
    live.poll(
        &mut sim.network_command_queues(),
        context,
        10,
        1119,
        17904,
        0,
    )
    .unwrap();
    assert_eq!(live.take_service_report().unwrap().sent_datagrams, 0);
    live.poll(
        &mut sim.network_command_queues(),
        context,
        10,
        1120,
        17920,
        0,
    )
    .unwrap();
    assert_eq!(live.take_service_report().unwrap().sent_datagrams, 1);
    assert_eq!(live.wait_info().unwrap().mode, LiveCommandMode::Wol);
}

#[test]
fn initial_probe_repeats_only_at_the_native_wall_clock_boundary() {
    let mut wire = transport();
    let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    receiver.set_read_timeout(Some(STALL_LIMIT)).unwrap();
    let address = match receiver.local_addr().unwrap() {
        std::net::SocketAddr::V4(a) => a,
        _ => unreachable!(),
    };
    wire.connections_mut().add_peer(1, address).unwrap();
    let mut live = LiveCommandSession::new(
        fixture_agreement(&wire, 0, 91, NonZeroU32::new(5).unwrap()),
        wire,
        0,
        91,
        NonZeroU32::new(5).unwrap(),
        LiveCommandMode::Lan,
        None,
    )
    .unwrap();
    certify_native_probe_fixture(&mut live);
    let mut sim = Simulation::new();
    let context = NetworkQueueContext {
        frame: 0,
        checksum: 10,
    };
    assert_eq!(
        live.poll(
            &mut sim.network_command_queues(),
            context,
            10,
            1000,
            (1000_u32).wrapping_mul(16),
            0
        )
        .unwrap(),
        NetworkQueuePass::Waiting
    );
    assert_eq!(
        live.wait_info(),
        Some(LiveWaitInfo {
            mode: LiveCommandMode::Lan,
            kind: LiveWaitKind::Initial,
            entered_at: 1000,
            response_time_at_entry: 0,
        })
    );
    let mut bytes = [0; 640];
    let (length, _) = receiver.recv_from(&mut bytes).unwrap();
    assert_eq!(
        crate::net::event_packet::decode_frame_sync(&bytes[18..length])
            .unwrap()
            .checksum,
        91
    );
    assert_eq!(
        live.poll(
            &mut sim.network_command_queues(),
            context,
            10,
            1059,
            (1059_u32).wrapping_mul(16),
            0
        )
        .unwrap(),
        NetworkQueuePass::Waiting
    );
    assert_eq!(live.take_service_report().unwrap().sent_datagrams, 0);
    assert_eq!(
        live.poll(
            &mut sim.network_command_queues(),
            context,
            10,
            1060,
            (1060_u32).wrapping_mul(16),
            0
        )
        .unwrap(),
        NetworkQueuePass::Waiting
    );
    assert_eq!(live.take_service_report().unwrap().sent_datagrams, 1);
    let (length, _) = receiver.recv_from(&mut bytes).unwrap();
    assert!(crate::net::event_packet::decode_frame_sync(&bytes[18..length]).is_some());
    assert!(live.restart_wait_probe(1100));
    assert_eq!(live.wait_info().unwrap().entered_at, 1000);
    live.poll(
        &mut sim.network_command_queues(),
        context,
        10,
        1159,
        (1159_u32).wrapping_mul(16),
        0,
    )
    .unwrap();
    assert_eq!(live.take_service_report().unwrap().sent_datagrams, 0);
    live.poll(
        &mut sim.network_command_queues(),
        context,
        10,
        1160,
        (1160_u32).wrapping_mul(16),
        0,
    )
    .unwrap();
    assert_eq!(live.take_service_report().unwrap().sent_datagrams, 1);
}


mod automation_i3 {
    use super::*;
    use crate::net::lan_messages::SessionScope;
    use crate::net::live_commands::automation::{
        AutomationPolicy, AutomationError, CommittedLedger, Execution, Provenance, Receipt, Ticket,
    };
    use crate::sim::command::{MegaMissionOrder, MegaMissionRecord, MegaMissionTarget};

    const GUEST: &[u8] = b"\0asm\x01\0\0\0";

    fn policy() -> AutomationPolicy {
        AutomationPolicy {
            room_nonce: [23; 16], room_revision: 7, authority_row: 0, sender: 0,
            guest_sha256: crate::util::sha256::sha256_bytes(GUEST),
        }
    }

    fn agreement() -> StartupAgreement {
        StartupAgreement::new([(0,0), (1,1)], [0,1], 73, 10, 30,
            NonZeroU32::new(5).unwrap(), 0, 0, "", "").unwrap()
    }

    fn record(frame: u32, actor: i32) -> CommandRecord {
        let mut record = CommandRecord::encode(crate::sim::command::MEGAMISSION_OPCODE,
            0, frame as i32, &[]).unwrap();
        MegaMissionRecord { house_id: 0, frame: frame as i32, source_id: actor,
            order: MegaMissionOrder::Move { target_x: 12, target_y: 10 },
            auxiliary: MegaMissionTarget::Null }.write_into(&mut record).unwrap();
        record
    }

    fn item(sequence: u64, frame: u32, index: u32) -> Provenance {
        Provenance { identity: [42; 32], sender: 0, ticket: Ticket { epoch: 1, sequence },
            frame, index, record: record(frame, 17) }
    }

    #[test]
    fn automation_i3_policy_default_and_full_roster() {
        let base = agreement();
        assert!(base.automation().is_none());
        let enabled = base.clone().with_automation(policy()).unwrap();
        assert_ne!(base.automation_identity(), enabled.automation_identity());
        assert!(base.clone().with_automation(AutomationPolicy { authority_row: 1, ..policy() }).is_err());
        assert!(base.with_automation(AutomationPolicy { guest_sha256: [0;32], ..policy() }).is_err());
        let narrowed = StartupAgreement::new([(0,0),(1,1),(2,2)], [0,1], 73, 10, 30,
            NonZeroU32::new(5).unwrap(), 0, 0, "", "").unwrap();
        assert!(narrowed.with_automation(policy()).is_err());
    }

    #[test]
    fn automation_i3_handshake_refuses_policy_and_guest_mismatch() {
        let enabled = agreement().with_automation(policy()).unwrap();
        let rate = NonZeroU32::new(5).unwrap();
        for other in [
            agreement(),
            agreement().with_automation(AutomationPolicy { guest_sha256: [91;32], ..policy() }).unwrap(),
            agreement().with_automation(AutomationPolicy { room_revision: 8, ..policy() }).unwrap(),
        ] {
            let mut ours = startup::StartupHandshake::new(enabled.clone(), 0, [1], 73, rate).unwrap();
            let theirs = startup::StartupHandshake::new(other, 1, [0], 73, rate).unwrap();
            assert_eq!(ours.receive(1, &theirs.control(1), Delivery::Reliable), Err(StartupError::Mismatch));
            assert!(ours.failed());
            assert!(!ours.complete());
        }
        let mut ours = startup::StartupHandshake::new(enabled.clone(), 0, [1], 73, rate).unwrap();
        let theirs = startup::StartupHandshake::new(enabled, 1, [0], 73, rate).unwrap();
        assert_eq!(ours.receive(0, &theirs.control(1), Delivery::Reliable), Err(StartupError::Mismatch));
    }

    #[test]
    fn automation_i3_real_lan_agreement_and_disconnect_retires_lease() {
        let mut wires = [transport(), transport()];
        let endpoints = wires.each_ref().map(|wire| wire.primary_addr().unwrap());
        for (side, wire) in wires.iter_mut().enumerate() {
            wire.set_lan_scope(SessionScope { epoch: policy().room_nonce, revision: policy().room_revision }).unwrap();
            wire.connections_mut().add_peer((1-side) as i32, endpoints[1-side]).unwrap();
        }
        let agreed = agreement().with_automation(policy()).unwrap();
        let mut clients = wires.into_iter().enumerate().map(|(side, wire)|
            LiveCommandSession::new(agreed.clone(), wire, side as i8, 73,
                NonZeroU32::new(5).unwrap(), LiveCommandMode::Lan, None).unwrap()
        ).collect::<Vec<_>>();
        assert!(matches!(clients[0].claim_automation_authority(GUEST), Err(AutomationError::Unreleased)));
        assert!(clients[0].automation_ledger_mut().is_none());
        assert_eq!(clients[1].install_local_automation_guest(GUEST.to_vec()),Err(AutomationError::Authority));
        assert_eq!(clients[0].install_local_automation_guest(b"wrong guest".to_vec()),Err(AutomationError::GuestMismatch));
        clients[0].install_local_automation_guest(GUEST.to_vec()).unwrap();
        assert_eq!(clients[0].local_automation_guest(),Some(GUEST));
        assert!(clients[1].local_automation_guest().is_none());
        let mut worlds = [Simulation::with_seed(73), Simulation::with_seed(73)];
        let context = NetworkQueueContext { frame: 0, checksum: 7 };
        let mut passes = [NetworkQueuePass::Waiting; 2];
        let start = Instant::now();
        let mut now = 100;
        while passes.contains(&NetworkQueuePass::Waiting) {
            for side in 0..2 {
                if passes[side] == NetworkQueuePass::Waiting {
                    passes[side] = clients[side].poll(&mut worlds[side].network_command_queues(),
                        context, 10, now, now * 16, 0).unwrap();
                } else { clients[side].service_transport(now); }
            }
            now += 1;
            assert!(start.elapsed() < STALL_LIMIT, "automation agreement stalled");
            std::thread::yield_now();
        }
        assert_eq!(passes, [NetworkQueuePass::SkipDispatch;2]);
        assert!(clients.iter().all(|client| !client.startup_pending()));
        assert!(clients[0].automation_ledger_mut().is_some());
        assert!(clients[1].automation_ledger_mut().is_some());
        assert!(matches!(clients[1].claim_automation_authority(GUEST), Err(AutomationError::Authority)));
        assert!(matches!(clients[0].claim_automation_authority(b"wrong guest"), Err(AutomationError::GuestMismatch)));
        let lease = clients[0].claim_automation_authority(GUEST).unwrap();
        assert!(lease.valid());
        assert_eq!(lease.sender(), 0);
        assert_eq!(lease.identity(), agreed.automation_identity());
        assert!(matches!(clients[0].claim_automation_authority(GUEST), Err(AutomationError::Revoked)));
        assert!(clients[0].remove_peer(1));
        assert!(!lease.valid());
        assert!(matches!(clients[0].claim_automation_authority(GUEST), Err(AutomationError::Revoked)));
        eprintln!("automation_i3 LAN: both READY, sender=0, nonauthority refused, disconnect lease retired");
    }

    #[test]
    fn automation_i3_scope_and_lease_drop_fail_closed() {
        let agreed = agreement().with_automation(policy()).unwrap();
        assert!(LiveCommandSession::new(agreed.clone(), transport(), 0, 73,
            NonZeroU32::new(5).unwrap(), LiveCommandMode::Lan, None).is_err());
        assert!(LiveCommandSession::new(agreed, transport(), 0, 73,
            NonZeroU32::new(5).unwrap(), LiveCommandMode::Wol, None).is_err());
        let lease = {
            let mut owner = crate::net::live_commands::automation::LeaseOwner::default();
            let lease = owner.issue([42;32], policy(), 0, GUEST).unwrap();
            assert!(lease.valid());
            lease
        };
        assert!(!lease.valid());
    }

    #[test]
    fn automation_i3_provenance_codec_and_source_epoch_checks() {
        let mut ledger = CommittedLedger::new([42;32], policy());
        let p = item(1,10,0);
        let encoded = p.encode();
        assert_eq!(Provenance::decode(&encoded).unwrap(), p);
        assert!(Provenance::decode(&encoded[..encoded.len()-1]).is_err());
        assert_eq!(ledger.register(1,10,0,&p.record,p.clone()), Err(AutomationError::Authority));
        let mut forged = p.clone();
        forged.identity[0] ^= 1;
        assert_eq!(ledger.register(0,10,0,&p.record,forged), Err(AutomationError::WrongMatch));
        let mut stale = p.clone();
        stale.ticket.epoch = 0;
        assert_eq!(ledger.register(0,10,0,&p.record,stale), Err(AutomationError::StaleEpoch));
        let mut gap = p.clone();
        gap.ticket.sequence = 2;
        assert_eq!(ledger.register(0,10,0,&p.record,gap), Err(AutomationError::Sequence));
        assert_eq!(ledger.register(0,10,0,&record(10,18),p.clone()), Err(AutomationError::InvalidRecord));
        ledger.register(0,10,0,&p.record,p.clone()).unwrap();
        assert_eq!(ledger.register(0,10,0,&p.record,p.clone()), Err(AutomationError::Sequence));
        let next = item(2,10,0);
        assert_eq!(ledger.register(0,10,0,&next.record,next.clone()), Err(AutomationError::CommitOrder));
        assert_eq!(ledger.pending(),1);
    }

    #[test]
    fn automation_i3_receipts_distinguish_identical_records_by_commit_index() {
        let mut a = CommittedLedger::new([42;32], policy());
        let mut b = CommittedLedger::new([42;32], policy());
        let first = item(1,10,0);
        let second = item(2,10,1);
        let third = item(3,10,2);
        assert_eq!(first.record.as_bytes(), second.record.as_bytes());
        for ledger in [&mut a,&mut b] {
            for p in [&first,&second,&third] {
                ledger.register(0,10,p.index,&p.record,(*p).clone()).unwrap();
            }
            assert_eq!(ledger.acknowledge(first.ticket), Err(AutomationError::NotExecuted));
            assert_eq!(ledger.executed(first.ticket,10,1,&first.record,true), Err(AutomationError::InvalidRecord));
            ledger.executed(first.ticket,10,0,&first.record,true).unwrap();
            ledger.executed(second.ticket,10,1,&second.record,false).unwrap();
            assert_eq!(ledger.executed(first.ticket,10,0,&first.record,true), Err(AutomationError::DuplicateReceipt));
            ledger.finish_frame(10);
        }
        for (p, expected) in [(&first,Execution::Applied),(&second,Execution::Refused),(&third,Execution::Indeterminate)] {
            assert_eq!(a.receipt(p.ticket),Some(Receipt::Executed(expected)));
            assert_eq!(a.receipt(p.ticket),b.receipt(p.ticket));
            assert_eq!(a.acknowledge(p.ticket),Ok(expected));
            assert_eq!(b.acknowledge(p.ticket),Ok(expected));
        }
        eprintln!("automation_i3 ledger: identical bytes at separate committed indices -> Applied/Refused/Indeterminate");
    }

    #[test]
    fn automation_i3_ledger_capacity_and_ordered_revocation() {
        let mut ledger = CommittedLedger::new([42;32], policy());
        for i in 0..64 {
            let p = item(i+1,10,i as u32);
            ledger.register(0,10,p.index,&p.record,p.clone()).unwrap();
        }
        let p = item(65,11,0);
        assert_eq!(ledger.register(0,11,0,&p.record,p.clone()), Err(AutomationError::Capacity));
        ledger.finish_frame(10);
        assert_eq!(ledger.acknowledge(Ticket { epoch:1,sequence:1 }),Ok(Execution::Indeterminate));
        ledger.register(0,11,0,&p.record,p.clone()).unwrap();
        ledger.revoke();
        let next = item(66,12,0);
        assert_eq!(ledger.register(0,12,0,&next.record,next.clone()), Err(AutomationError::Revoked));
        // The already committed native event may still settle exactly once.
        ledger.executed(p.ticket,11,0,&p.record,true).unwrap();
        assert_eq!(ledger.acknowledge(p.ticket),Ok(Execution::Applied));
    }
}


mod tagged_lan {
    use super::*;
    use crate::net::event_packet::{EventPacketCodec,EventPacketHeader,NATIVE_EVENT_PACKET_CAPACITY};
    use crate::net::live_commands::automation::{AutomationPolicy,AutomationError,LeaseOwner,Execution};
    use crate::net::live_commands::automation_transport::TaggedStream;
    use crate::sim::command::{MegaMissionRecord,MegaMissionOrder,MegaMissionTarget,MEGAMISSION_OPCODE};

    const ID:[u8;32]=[77;32];
    const GUEST:&[u8]=b"test guest";
    fn policy()->AutomationPolicy {
        AutomationPolicy {room_nonce:[1;16],room_revision:2,authority_row:0,sender:0,
            guest_sha256:crate::util::sha256::sha256_bytes(GUEST)}
    }
    fn movement(frame:i32)->CommandRecord {
        let mut record=CommandRecord::encode(MEGAMISSION_OPCODE,0,frame,&[]).unwrap();
        MegaMissionRecord {house_id:0,frame,source_id:17,order:MegaMissionOrder::Move {target_x:12,target_y:10},
            auxiliary:MegaMissionTarget::Null}.write_into(&mut record).unwrap();
        record
    }
    fn packet(record:&CommandRecord,frame:i32)->crate::net::event_packet::EncodedEventPacket {
        EventPacketCodec::default().encode_packet(&[record],EventPacketHeader::Vera {
            frame_info:FrameInfo {house_id:0,event_frame:frame,checksum:7,timing_word:1,delay:10},
            command_frontier:1,
        },frame-10,NATIVE_EVENT_PACKET_CAPACITY).unwrap()
    }

    #[test]
    fn tagged_lan_envelope_authenticates_source_ordinal_and_retimed_bytes() {
        let mut owner=LeaseOwner::default();
        let lease=owner.issue(ID,policy(),0,GUEST).unwrap();
        let mut sender=TaggedStream::new(ID,policy(),0);
        let mut peer=TaggedStream::new(ID,policy(),1);
        let original=movement(5);
        let ticket=sender.arm(&lease,&original).unwrap();
        sender.validate_head(Some(&original)).unwrap();
        let encoded=packet(&original,20);
        let (wire,p)=sender.prepare(3,&encoded.bytes,&encoded.mirrors[0]).unwrap();
        assert_eq!(p.ticket,ticket);
        assert_eq!(p.frame,20);
        assert_eq!(p.index,3);
        assert_eq!(p.record.frame_stamp(),20);
        // No sequence advance when the reliable owner hasn't accepted.
        let (retry,again)=sender.prepare(3,&encoded.bytes,&encoded.mirrors[0]).unwrap();
        assert_eq!(retry,wire);assert_eq!(again,p);
        assert!(peer.decode(1,3,&wire).is_err());
        assert!(peer.decode(0,2,&wire).is_err());
        assert!(peer.decode(0,3,&wire[..wire.len()-1]).is_err());
        let mut corrupt=wire.clone();
        corrupt[4+4]^=1;
        assert!(peer.decode(0,3,&corrupt).is_err());
        let (body,received)=peer.decode(0,3,&wire).unwrap();
        assert_eq!(body,encoded.bytes.as_slice());
        assert_eq!(received,p);
        sender.commit(p.clone()).unwrap();peer.commit(received).unwrap();
        assert!(peer.decode(0,3,&wire).is_err());
        assert!(sender.finish(19).unwrap().is_none());
        assert!(peer.finish(19).unwrap().is_none());
        // Unit test of exact receiver evidence contract, not a native run.
        for stream in [&mut sender,&mut peer] { stream.observe(20,&p.record,true); }
        let local=sender.finish(20).unwrap().unwrap();
        assert_eq!(peer.finish(20).unwrap(),Some(local));
        assert_eq!(local.result,Execution::Applied);
        assert_eq!(sender.take_receipt(),Some(local));assert!(peer.take_receipt().is_none());
    }

    #[test]
    fn tagged_lan_armed_head_still_goes_out_tagged_after_its_lease_retires() {
        let mut owner=LeaseOwner::default();
        let lease=owner.issue(ID,policy(),0,GUEST).unwrap();
        let mut stream=TaggedStream::new(ID,policy(),0);
        let record=movement(1);
        let ticket=stream.arm(&lease,&record).unwrap();
        assert!(stream.validate_head(None).is_err());
        assert!(stream.validate_head(Some(&movement(2))).is_err());
        stream.cancel_unqueued(ticket).unwrap();
        assert!(!stream.armed());
        assert_eq!(stream.arm(&lease,&record).unwrap(),ticket);
        assert_eq!(stream.revoke_wire(&lease),Err(AutomationError::Capacity));
        assert!(lease.valid(),"a deferred revoke must retain armed authority until send");
        owner.revoke();
        // Another player left. The event queued before that is sent with its
        // tag, never as an ordinary one, and settles on every machine.
        assert!(!lease.valid());
        stream.validate_head(Some(&record)).unwrap();
        assert!(stream.armed());
        let mut peer=TaggedStream::new(ID,policy(),1);
        let encoded=packet(&record,20);
        let (wire,p)=stream.prepare(0,&encoded.bytes,&encoded.mirrors[0]).unwrap();
        let (_,remote)=peer.decode(0,0,&wire).unwrap();
        stream.commit(p.clone()).unwrap();peer.commit(remote).unwrap();
        for side in [&mut stream,&mut peer] { side.observe(20,&p.record,true); }
        let local=stream.finish(20).unwrap().unwrap();
        assert_eq!(local.result,Execution::Applied);
        assert_eq!(peer.finish(20).unwrap(),Some(local));
        assert_eq!(stream.take_receipt(),Some(local));
        assert_eq!(stream.arm(&lease,&record),Err(AutomationError::Revoked));
    }

    #[test]
    fn tagged_lan_collision_and_revoke_preserve_already_committed_receipt() {
        let mut owner=LeaseOwner::default();
        let lease=owner.issue(ID,policy(),0,GUEST).unwrap();
        let mut sender=TaggedStream::new(ID,policy(),0);
        let mut peer=TaggedStream::new(ID,policy(),1);
        let record=movement(5);
        sender.arm(&lease,&record).unwrap();
        let encoded=packet(&record,20);
        let (wire,p)=sender.prepare(0,&encoded.bytes,&encoded.mirrors[0]).unwrap();
        let (_,remote)=peer.decode(0,0,&wire).unwrap();
        sender.commit(p.clone()).unwrap();peer.commit(remote).unwrap();
        let revoke=sender.revoke_wire(&lease).unwrap();
        assert!(peer.receive_revoke(1,&revoke).is_err());
        sender.receive_revoke(0,&revoke).unwrap();peer.receive_revoke(0,&revoke).unwrap();
        assert!(peer.revoked());
        assert_eq!(peer.decode(0,0,&wire),Err(AutomationError::Revoked));
        // Existing commands still settle, but an identical manual event
        // must not turn a missing proxy callback into a false success.
        for stream in [&mut sender,&mut peer] {
            stream.ordinary(&p.record);
            stream.observe(20,&p.record,true);
        }
        let local=sender.finish(20).unwrap().unwrap();
        assert_eq!(local.result,Execution::Indeterminate);
        assert_eq!(peer.finish(20).unwrap(),Some(local));
        assert_eq!(sender.arm(&lease,&record),Err(AutomationError::Revoked));
    }
}
