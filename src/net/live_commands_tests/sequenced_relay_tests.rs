//! Sequenced relay tests: the loopback relay fixture and its paired games, push
//! and repair of lost ranges, pause, lease renewal, slow-client pacing and how
//! relay failures end or keep a match.

use super::*;
use crate::net::live_commands::NarrativeHold;

/// The relay protocol server in these tests speaks IPv4; the transport around
/// it is address-family neutral.
fn relay_v4(address: std::net::SocketAddr) -> std::net::SocketAddrV4 {
    match address {
        std::net::SocketAddr::V4(address) => address,
        std::net::SocketAddr::V6(_) => panic!("test relay route must be IPv4"),
    }
}

#[test]
fn sequenced_unsent_batch_retries_when_the_relay_route_recovers() {
    use vera20k_relay_protocol::OrderEvent;

    let (_, _, _, boundaries, mut relay) = sequenced_pair();
    // The relay orders only matches of two or more sources. Both games
    // start, and from then on the second stays silent.
    let mut now = 16_000;
    for _ in 0..60 {
        for boundary in &boundaries {
            boundary.live.borrow_mut().service_transport(now >> 4);
        }
        relay.pass(u64::from(now), |_| true);
        if boundaries[0]
            .live
            .borrow()
            .sequenced
            .as_ref()
            .unwrap()
            .started()
        {
            break;
        }
        now += 16;
    }
    let mut live = boundaries[0].live.borrow_mut();
    let live = &mut *live;
    let (session, wire) = (live.sequenced.as_mut().unwrap(), &mut live.transport);
    assert!(session.started(), "authenticated ordering startup");
    let pump = |wire: &mut LanUdpTransport, relay: &mut LoopbackRelay, now: u32| {
        wire.service(now >> 4);
        relay.pass(u64::from(now), |_| true);
        wire.service(now >> 4);
    };
    let mut sim = Simulation::new();
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Wol);
    assert_eq!(
        session
            .poll(
                wire,
                &mut sim.network_command_queues(),
                NetworkQueueContext {
                    frame: 0,
                    checksum: 0
                },
                now
            )
            .unwrap(),
        NetworkQueuePass::SkipDispatch
    );

    // The production silence timer withdraws readiness. Retain the same
    // ordering session and source; its next first-send attempt cannot go out.
    now += 10_016;
    wire.service(now >> 4);
    assert!(!wire.relay_ready());
    let mut stop = CommandRecord::encode(crate::sim::command::IDLE_OPCODE, 0, 0, &[]).unwrap();
    crate::sim::command::StopRecord {
        house_id: 0,
        frame: 0,
        entity_id: 7,
    }
    .write_into(&mut stop);
    assert!(sim.issue_local_command(CommandEnvelope::synchronized(stop.clone(), 0)));
    session
        .poll(
            wire,
            &mut sim.network_command_queues(),
            NetworkQueueContext {
                frame: 1,
                checksum: 0,
            },
            now,
        )
        .unwrap();

    let recovered_at = now + 16;
    let deadline = Instant::now() + STALL_LIMIT;
    while !wire.relay_ready() && Instant::now() < deadline {
        pump(wire, &mut relay, recovered_at);
        std::thread::yield_now();
    }
    assert!(
        wire.relay_ready(),
        "same route completed its real challenge"
    );
    session.service(wire, recovered_at);
    pump(wire, &mut relay, recovered_at);
    let drain_ack = |wire: &mut LanUdpTransport| {
        let mut acknowledged = false;
        while let Some(event) = wire.pop_ordering_received() {
            match event {
                OrderEvent::Ack { batch_id: 1, .. } => acknowledged = true,
                OrderEvent::Error { code, .. } => {
                    panic!("relay rejected immutable batch: {code:?}")
                }
                _ => {}
            }
        }
        acknowledged
    };
    let mut acknowledged = drain_ack(wire);
    let deadline = Instant::now() + STALL_LIMIT;
    while !acknowledged && Instant::now() < deadline {
        pump(wire, &mut relay, recovered_at);
        acknowledged = drain_ack(wire);
        std::thread::yield_now();
    }
    assert!(
        acknowledged,
        "an unsent batch must not wait for the 100ms retransmission deadline"
    );

    // The relay session owns the acceptance: it resends nothing more
    // (spec §6.4), and the batch leaves OutList although this game never
    // read the ACK, as when its full inbox drops one.
    session.service(wire, recovered_at + 112);
    pump(wire, &mut relay, recovered_at + 112);
    assert!(!drain_ack(wire), "no retry of an acknowledged batch");
    assert_eq!(
        sim.network_command_queues().local_records().unwrap(),
        vec![&stop]
    );
    session.service_pending_commands(wire, &mut sim.network_command_queues(), recovered_at + 112);
    assert_eq!(session.sent_commands(), 1);
    assert!(
        sim.network_command_queues()
            .local_records()
            .unwrap()
            .is_empty()
    );
}

type SequencedPair = ([Simulation; 2], RuleSet, u64, Vec<Boundary>, LoopbackRelay);

/// The relay both games of a sequenced test reach, on one loopback socket. Its
/// Unix clock reads 100 s at the tests' 16 000 ms start.
struct LoopbackRelay {
    server: crate::net::udp::test_support::RelayServer,
    socket: UdpSocket,
}

impl LoopbackRelay {
    /// What the games have sent the relay since it last read, with each sender.
    fn received(&self) -> Vec<(SocketAddr, Vec<u8>)> {
        settle_loopback();
        let mut bytes = [0; crate::net::udp::test_support::MAX_DATAGRAM + 1];
        std::iter::from_fn(|| {
            loop {
                match self.socket.recv_from(&mut bytes) {
                    Ok((length, from)) => return Some((from, bytes[..length].to_vec())),
                    Err(error) => match error.kind() {
                        std::io::ErrorKind::WouldBlock => return None,
                        // Winsock tells the sender here that an earlier reply
                        // went to a game that has closed.
                        std::io::ErrorKind::ConnectionReset if cfg!(windows) => {}
                        _ => panic!("{error}"),
                    },
                }
            }
        })
        .collect()
    }

    /// Moves the relay's clock to `relay_ms`, has it read `datagrams`, and
    /// delivers each of its replies and pushes that `keep` lets through.
    fn answer(
        &mut self,
        relay_ms: u64,
        datagrams: Vec<(SocketAddr, Vec<u8>)>,
        mut keep: impl FnMut(&vera20k_relay_protocol::ForwardDatagram) -> bool,
    ) {
        let unix = 100 + (relay_ms - 16_000) / 1000;
        self.server.advance_clock(relay_ms, unix);
        let mut replies = Vec::new();
        for (from, bytes) in datagrams {
            replies.extend(
                self.server
                    .process_at(relay_v4(from), &bytes, unix, relay_ms)
                    .unwrap_or_default(),
            );
        }
        replies.extend(self.server.drain_ordering_push(relay_ms, unix));
        for reply in replies {
            if keep(&reply) {
                self.socket.send_to(&reply.bytes, reply.endpoint).unwrap();
            }
        }
        settle_loopback();
    }

    /// `answer` for everything the games have sent.
    fn pass(
        &mut self,
        relay_ms: u64,
        keep: impl FnMut(&vera20k_relay_protocol::ForwardDatagram) -> bool,
    ) {
        let datagrams = self.received();
        self.answer(relay_ms, datagrams, keep);
    }

    /// `pass` while the game at `cut_off` and the relay cannot hear each other.
    fn pass_without(&mut self, relay_ms: u64, cut_off: SocketAddr) {
        let mut datagrams = self.received();
        datagrams.retain(|(from, _)| *from != cut_off);
        self.answer(relay_ms, datagrams, |reply| {
            SocketAddr::V4(reply.endpoint) != cut_off
        });
    }
}

/// Services both games' transports and pending commands at `now_ms`.
fn service_pair(worlds: &mut [Simulation; 2], boundaries: &[Boundary], now_ms: u64) {
    for (world, boundary) in worlds.iter_mut().zip(boundaries) {
        boundary.now.set((now_ms >> 4) as u32);
        boundary
            .live
            .borrow_mut()
            .service_pending_commands(&mut world.network_command_queues(), (now_ms >> 4) as u32);
    }
}

fn sequenced_pair() -> SequencedPair {
    sequenced_pair_with(0, None)
}

/// `offset` makes the second game's start agreement differ from the first's;
/// `journal` is the directory the relay keeps its journal in.
fn sequenced_pair_with(offset: u64, journal: Option<&std::path::Path>) -> SequencedPair {
    sequenced_pair_paced(offset, journal, Default::default())
}

/// [`sequenced_pair_with`] under a certificate with `pacing`.
fn sequenced_pair_paced(
    offset: u64,
    journal: Option<&std::path::Path>,
    pacing: crate::net::udp::CertificatePacing,
) -> SequencedPair {
    use crate::net::udp::test_support::{RelayServer, SecretKey};
    let key = SecretKey::new([21; 32]);
    let socket = relay_socket();
    let address = socket.local_addr().unwrap();
    let server = match journal {
        Some(directory) => RelayServer::with_journal(key.clone(), 2, directory).unwrap(),
        None => RelayServer::new(key.clone(), 2),
    };
    let (worlds, rules, actor, boundaries) =
        sequenced_games([(&key, address); 2], None, offset, pacing);
    (
        worlds,
        rules,
        actor,
        boundaries,
        LoopbackRelay { server, socket },
    )
}

fn relay_socket() -> UdpSocket {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    socket
}

/// Two games of one match, each on its relay of `relays`: its key and address.
/// `roster` links the relays when they are two.
fn sequenced_games(
    relays: [(&crate::net::udp::test_support::SecretKey, SocketAddr); 2],
    roster: Option<&[u8]>,
    offset: u64,
    pacing: crate::net::udp::CertificatePacing,
) -> ([Simulation; 2], RuleSet, u64, Vec<Boundary>) {
    use std::num::NonZeroU8;
    let (first, rules, actor) = stop_scene();
    let (second, _, _) = stop_scene();
    let mut worlds = [first, second];
    for sim in &mut worlds {
        sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Wol);
        sim.network_command_queues()
            .install_timing(0, NonZeroU8::new(1).unwrap(), [0, 1]);
        sim.network_command_queues().configure_sequenced_clock(30);
    }
    let world_hash = worlds[0].state_hash();
    let boundaries: Vec<_> = (0..2u8)
        .zip(relays)
        .map(|(source, relay)| {
            let world_hash = world_hash.wrapping_add(u64::from(source) * offset);
            relay_game([source, 2], relay, roster, pacing, world_hash)
        })
        .collect();
    (worlds, rules, actor, boundaries)
}

/// The game of `source` in a match of `players`, on its relay: that relay's
/// key and address, and the `roster` that links it to others.
fn relay_game(
    seat: [u8; 2],
    relay: (&crate::net::udp::test_support::SecretKey, SocketAddr),
    roster: Option<&[u8]>,
    pacing: crate::net::udp::CertificatePacing,
    world_hash: u64,
) -> Boundary {
    relay_game_started(0, seat, relay, roster, pacing, world_hash)
}

/// [`relay_game`], which the player has closed and started again this many
/// times: each time with a newer ticket for the same place.
fn relay_game_started(
    again: u8,
    [source, players]: [u8; 2],
    (key, address): (&crate::net::udp::test_support::SecretKey, SocketAddr),
    roster: Option<&[u8]>,
    pacing: crate::net::udp::CertificatePacing,
    world_hash: u64,
) -> Boundary {
    use crate::net::udp::{
        OrderingCertificate, RelayTicket, relay_peer_endpoint, test_support::derive_packet_key,
    };
    let agreement = StartupAgreement::new(
        (0..players).map(|player| (player, player as i8)),
        0..players,
        73,
        10,
        30,
        NonZeroU32::new(1).unwrap(),
        world_hash,
        0,
        "",
        "",
    )
    .unwrap();
    let certificate = OrderingCertificate {
        room: [17; 16],
        sources_mask: (1 << players) - 1,
        tick_hz: 30,
        expires: 86_500,
        pacing,
        ordered_alone: false,
    }
    .sign(key)
    .unwrap();
    let ticket = RelayTicket {
        room: [17; 16],
        player: [source + 1; 16],
        source,
        generation: 1,
        expires: 300 + u64::from(again),
        nonce: [source + 3 + 16 * again; 16],
    }
    .sign(key)
    .unwrap();
    let mut wire = transport();
    wire.enable_relay(
        address,
        &ticket,
        *derive_packet_key(key, &ticket).expose_for_https(),
        [19; 32],
    )
    .unwrap();
    if let Some(roster) = roster {
        wire.set_federation_roster(roster).unwrap();
    }
    wire.set_ordering_certificate(certificate.to_vec()).unwrap();
    for peer in (0..players).filter(|&peer| peer != source) {
        wire.connections_mut()
            .add_peer(i32::from(peer), relay_peer_endpoint(peer).unwrap())
            .unwrap();
    }
    let clock = relay_clock(LiveCommandMode::Wol, &wire, usize::from(players)).unwrap();
    Boundary::new(
        LiveCommandSession::new(
            agreement,
            wire,
            source as i8,
            73,
            NonZeroU32::new(1).unwrap(),
            LiveCommandMode::Wol,
            clock,
        )
        .unwrap(),
    )
}

/// Two linked relays with one game each. The first decides for the match.
struct LinkedRelays {
    relays: [LoopbackRelay; 2],
    // What the relays sent each other: when it arrives, at which, and what.
    link: Vec<(u64, usize, Vec<u8>)>,
}

impl LinkedRelays {
    const DELAY_MS: u64 = 80;

    /// Moves both relays' clocks to `now_ms` and has each read what its game
    /// and the other relay sent it.
    fn pass(&mut self, now_ms: u64) {
        let unix = 100 + (now_ms - 16_000) / 1000;
        let addresses = self
            .relays
            .each_ref()
            .map(|relay| relay_v4(relay.socket.local_addr().unwrap()));
        for (index, relay) in self.relays.iter_mut().enumerate() {
            let other = addresses[1 - index];
            let received = relay.received();
            relay.server.advance_clock(now_ms, unix);
            let mut read = |from, bytes: &[u8]| {
                relay
                    .server
                    .process_at(from, bytes, unix, now_ms)
                    .unwrap_or_default()
            };
            let mut sent = Vec::new();
            for (from, bytes) in received {
                sent.extend(read(relay_v4(from), &bytes));
            }
            self.link.retain(|(at, to, bytes)| {
                let arrives = *at <= now_ms && *to == index;
                if arrives {
                    sent.extend(read(other, bytes));
                }
                !arrives
            });
            sent.extend(relay.server.drain_ordering_push(now_ms, unix));
            sent.extend(relay.server.drain_federation(now_ms, unix));
            for datagram in sent {
                if datagram.endpoint == other {
                    self.link
                        .push((now_ms + Self::DELAY_MS, 1 - index, datagram.bytes));
                } else {
                    relay
                        .socket
                        .send_to(&datagram.bytes, datagram.endpoint)
                        .unwrap();
                }
            }
        }
        settle_loopback();
    }
}

/// Two games of one match, each on a relay of its own.
fn linked_pair() -> ([Simulation; 2], RuleSet, u64, Vec<Boundary>, LinkedRelays) {
    use crate::net::udp::test_support::{RelayServer, SecretKey};
    let keys = [21, 22].map(|byte| SecretKey::new([byte; 32]));
    let relays = keys.each_ref().map(|key| LoopbackRelay {
        server: RelayServer::new(key.clone(), 2),
        socket: relay_socket(),
    });
    let homes = [0, 1].map(|index| (&keys[index], relays[index].socket.local_addr().unwrap()));
    let roster = vera20k_relay_protocol::sign_federation_roster(
        [17; 16],
        &[
            (relay_v4(homes[0].1), 1, homes[0].0),
            (relay_v4(homes[1].1), 2, homes[1].0),
        ],
        &SecretKey::new([23; 32]),
    )
    .unwrap();
    let (worlds, rules, actor, boundaries) =
        sequenced_games(homes, Some(&roster), 0, Default::default());
    let link = Vec::new();
    (
        worlds,
        rules,
        actor,
        boundaries,
        LinkedRelays { relays, link },
    )
}

/// Complete the same hop handshake the lobby needs before loading. No game
/// has sent its ordering Ready yet.
fn admitted_before_loading(boundaries: &[Boundary], relay: &mut LoopbackRelay) {
    for now in (16_000..17_000u32).step_by(16) {
        for boundary in boundaries {
            boundary.live.borrow_mut().transport.service(now >> 4);
        }
        relay.pass(u64::from(now), |_| true);
        if boundaries
            .iter()
            .all(|b| b.live.borrow().transport.relay_ready())
        {
            return;
        }
    }
    panic!("relay did not admit both loading players");
}

#[test]
fn peer_timing_recovers_after_the_first_reliable_request_expired() {
    let (_, _, _, boundaries, mut relay) = sequenced_pair();
    admitted_before_loading(&boundaries, &mut relay);
    let mut first = boundaries[0].live.borrow_mut();
    let mut second = boundaries[1].live.borrow_mut();
    let sender = &mut first.transport;
    let peer = &mut second.transport;
    sender.set_retry_timing(
        RetryTiming {
            retry_delta: 15,
            max_retries: u32::MAX,
            timeout: 600,
        },
        true,
    );
    let initial = sender.global().next_send_sequence();
    sender.begin_relay_peer_probes(&[1]).unwrap();
    // Lose all replies for eleven seconds. This outlasts one reliable
    // measurement but leaves time inside the lobby's 30-second deadline.
    for now in (17_008..35_008u32).step_by(32) {
        let report = sender.service(now >> 4);
        peer.service(now >> 4);
        relay.pass(u64::from(now), |_| now >= 28_008);
        assert!(!report.delivery_failed(), "probe lost at {now}");
        if sender.relay_peer_round_trips().is_some() {
            assert!(now >= 28_008);
            break;
        }
    }
    let measurements = sender.relay_peer_round_trips().expect("missing timing");
    assert_eq!(measurements.len(), 1);
    assert_eq!(measurements[0].0, 1);
    assert!(measurements[0].1 < 5000, "measure from the new request");
    assert_eq!(sender.global().next_send_sequence(), initial + 2);
}

#[test]
fn peer_timing_replaces_only_the_missing_request_and_has_a_retry_limit() {
    use crate::net::udp::relay_peer_endpoint;

    let (_, _, _, boundaries, mut relay) = sequenced_pair();
    admitted_before_loading(&boundaries, &mut relay);
    let mut first = boundaries[0].live.borrow_mut();
    let mut second = boundaries[1].live.borrow_mut();
    let sender = &mut first.transport;
    sender.set_retry_timing(
        RetryTiming {
            retry_delta: 1,
            max_retries: u32::MAX,
            timeout: 20,
        },
        true,
    );
    let initial = sender.global().next_send_sequence();
    // Only player 1 answers. An unrelated send to 2 must still fail.
    sender.begin_relay_peer_probes(&[1, 2]).unwrap();
    sender
        .global_mut()
        .send_reliable_batch(b"ordinary", &[relay_peer_endpoint(2).unwrap()])
        .unwrap();
    let mut discarded = 0;
    for now in (17_008..19_008u32).step_by(16) {
        discarded += sender.service(now >> 4).discarded_global_sends;
        second.transport.service(now >> 4);
        relay.pass(u64::from(now), |_| true);
    }
    assert_eq!(discarded, 2, "ordinary send and exhausted probe");
    assert_eq!(sender.global().next_send_sequence(), initial + 3 + 2);
    assert_eq!(sender.global().queued_send_count(), 0);
    assert_eq!(sender.relay_peer_round_trips(), None);
}

#[test]
fn a_short_break_during_loading_rechecks_the_hop_and_starts_both_players() {
    let (_, _, _, boundaries, mut relay) = sequenced_pair();
    admitted_before_loading(&boundaries, &mut relay);
    // Lose the first game's requests between admission and ordering. The
    // second game reaches Ready and keeps receiving a waiting status.
    let mut retried = false;
    for now in (17_008..25_008u32).step_by(32) {
        {
            let mut first = boundaries[0].live.borrow_mut();
            first.service_transport(now >> 4);
            if now < 20_508 {
                retried |= !first.transport.relay_ready();
                relay.received();
            }
        }
        boundaries[1].live.borrow_mut().service_transport(now >> 4);
        relay.pass(u64::from(now), |_| true);
        if boundaries
            .iter()
            .all(|b| b.live.borrow().delivery_counters().unwrap().started)
        {
            break;
        }
    }
    assert!(
        retried,
        "recheck the hop before its usual ten-second timeout"
    );
    for boundary in &boundaries {
        let counts = boundary.live.borrow().delivery_counters().unwrap();
        assert!(counts.started);
        assert_eq!(counts.failure, None);
    }
}

#[test]
fn an_unanswered_start_ends_and_names_which_step_failed() {
    for (admitted, replied, expected) in [
        (false, false, "start_send_failed"),
        (true, false, "start_no_reply"),
        (true, true, "start_reply_lost"),
    ] {
        let (_, _, _, boundaries, mut relay) = sequenced_pair();
        if admitted {
            admitted_before_loading(&boundaries, &mut relay);
        }
        let mut game = boundaries[0].live.borrow_mut();
        for now in (17_008..82_000u32).step_by(160) {
            game.service_transport(now >> 4);
            if replied && now < 18_000 {
                relay.pass(u64::from(now), |_| true);
            }
            if now < 77_008 {
                assert!(!game.has_terminal_network_error());
            }
        }
        assert!(game.has_terminal_network_error());
        let counts = game.delivery_counters().unwrap();
        assert!(!counts.started);
        assert_eq!(counts.failure, Some(expected));
    }
}

/// Three games on one relay, which has admitted them all.
fn admitted_trio() -> (Vec<Boundary>, LoopbackRelay) {
    admitted_games(3, 7)
}

/// The games of `players` on one relay, which has admitted them all. Their
/// worlds start with `world_hash`.
fn admitted_games(players: u8, world_hash: u64) -> (Vec<Boundary>, LoopbackRelay) {
    use crate::net::udp::test_support::{RelayServer, SecretKey};
    let key = SecretKey::new([21; 32]);
    let socket = relay_socket();
    let address = socket.local_addr().unwrap();
    let games: Vec<_> = (0..players)
        .map(|source| {
            relay_game(
                [source, players],
                (&key, address),
                None,
                Default::default(),
                world_hash,
            )
        })
        .collect();
    let mut relay = LoopbackRelay {
        server: RelayServer::new(key, usize::from(players)),
        socket,
    };
    admitted_before_loading(&games, &mut relay);
    (games, relay)
}

/// One relay starts three or more players without one it cannot hear and keeps
/// that place, so a loaded game there waits out a lost connection as it does
/// during play.
#[test]
fn a_loaded_game_of_three_waits_out_a_lost_connection_and_joins_late() {
    const BACK: u32 = 170_000;
    let (games, mut relay) = admitted_trio();
    let started = |game: usize| {
        let live = games[game].live.borrow();
        live.delivery_counters().unwrap().started
    };
    let cut_off = games[0].live.borrow().primary_addr().unwrap();
    for now in (17_008..BACK + 3_000).step_by(160) {
        for game in &games {
            game.live.borrow_mut().service_transport(now >> 4);
        }
        if now < BACK {
            relay.pass_without(u64::from(now), cut_off);
            assert!(!started(0));
        } else {
            relay.pass(u64::from(now), |_| true);
            assert!(started(1) && started(2));
        }
        assert!(
            !games[0].live.borrow().has_terminal_network_error(),
            "gave up at {now}"
        );
    }
    assert!(started(0));
}

/// Runs three games for `ms` more, `cut_off` out of the relay's reach.
fn run_trio(
    games: &[Boundary],
    relay: &mut LoopbackRelay,
    now: &mut u32,
    ms: u32,
    cut_off: Option<SocketAddr>,
) {
    let end = *now + ms;
    while *now < end {
        *now += 160;
        for game in games {
            game.live.borrow_mut().service_transport(*now >> 4);
        }
        match cut_off {
            Some(address) => relay.pass_without(u64::from(*now), address),
            None => relay.pass(u64::from(*now), |_| true),
        }
    }
}

/// Two of three games stop waiting for the third at the same time, half a
/// minute after its last word, and wait for it again once it is back. The
/// game that was cut off never stops waiting for the others.
#[test]
fn a_player_cut_off_from_the_relay_is_waited_for_half_a_minute() {
    let (games, mut relay) = admitted_trio();
    let mut now = 17_008;
    run_trio(&games, &mut relay, &mut now, 6_000, None);
    let gone = games[0].live.borrow().primary_addr().unwrap();
    let absent = || {
        [0, 1, 2].map(|game: usize| {
            let live = games[game].live.borrow();
            assert!(live.delivery_counters().unwrap().started);
            (live.absent_sources(), live.ever_silent_sources())
        })
    };
    assert_eq!(absent(), [(0, 0); 3]);
    run_trio(&games, &mut relay, &mut now, 28_000, Some(gone));
    assert_eq!(absent(), [(0, 0), (0, 0b001), (0, 0b001)]);
    run_trio(&games, &mut relay, &mut now, 4_000, Some(gone));
    assert_eq!(absent(), [(0, 0), (0b001, 0b001), (0b001, 0b001)]);
    run_trio(&games, &mut relay, &mut now, 4_000, None);
    assert_eq!(absent(), [(0, 0), (0, 0b001), (0, 0b001)]);
}

/// Three games whose worlds play on unless they stand at a hold.
struct PlayingTrio {
    worlds: [Simulation; 3],
    rules: RuleSet,
    games: Vec<Boundary>,
    relay: LoopbackRelay,
    now: u32,
    holding: [bool; 3],
    cut_off: Option<SocketAddr>,
}

impl PlayingTrio {
    const PASS_MS: u32 = 64;

    fn new() -> Self {
        Self::of([(); 3].map(|()| {
            let (mut world, _, _) = stop_scene();
            Self::join(&mut world);
            world
        }))
    }

    fn join(world: &mut Simulation) {
        use std::num::NonZeroU8;
        world
            .session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Wol);
        let mut queues = world.network_command_queues();
        queues.install_timing(0, NonZeroU8::new(1).unwrap(), [0, 1, 2]);
        queues.configure_sequenced_clock(30);
    }

    fn of(worlds: [Simulation; 3]) -> Self {
        let (_, rules, _) = stop_scene();
        let (games, relay) = admitted_games(3, worlds[0].state_hash());
        Self {
            worlds,
            rules,
            games,
            relay,
            now: 17_024,
            holding: [false; 3],
            cut_off: None,
        }
    }

    fn run(&mut self, ms: u32) {
        let end = self.now + ms;
        while self.now < end {
            self.now += Self::PASS_MS;
            for (world, game) in self.worlds.iter_mut().zip(&self.games) {
                game.now.set(self.now >> 4);
                game.live
                    .borrow_mut()
                    .service_pending_commands(&mut world.network_command_queues(), self.now >> 4);
            }
            match self.cut_off {
                Some(address) => self.relay.pass_without(u64::from(self.now), address),
                None => self.relay.pass(u64::from(self.now), |_| true),
            }
            for (player, game) in self.games.iter().enumerate() {
                let world = &mut self.worlds[player];
                game.live.borrow_mut().service_transport(self.now >> 4);
                for _ in 0..8 {
                    // The app's own rule for when a frame may run.
                    let frame = world.session().binary_frame();
                    let ready = world.pending_network_wait()
                        || frame == 0
                        || frame <= game.live.borrow().committed_frontier();
                    if self.holding[player]
                        || !ready
                        || !production_frame(world, &self.rules, game)
                            .tick
                            .frame_committed
                    {
                        break;
                    }
                    say_player_is_here(world, &mut game.live.borrow_mut());
                }
            }
        }
    }

    fn hold(&mut self, hold: Option<NarrativeHold>, players: &[usize]) {
        for &player in players {
            self.holding[player] = hold.is_some();
            let mut live = self.games[player].live.borrow_mut();
            live.set_narrative_hold(hold);
        }
    }

    /// Which games know that the match is paused.
    fn paused(&self) -> [bool; 3] {
        [0, 1, 2].map(|player: usize| {
            let pause = self.games[player].live.borrow().multiplayer_pause();
            assert!(pause.unwrap().available);
            pause.unwrap().paused
        })
    }

    fn frame(&self, player: usize) -> u32 {
        self.worlds[player].session().binary_frame()
    }

    /// The relay's newest frame, as the third player's game knows it.
    fn relay_frame(&self) -> u32 {
        let live = self.games[2].live.borrow();
        live.sequenced.as_ref().unwrap().head_frame()
    }
}

/// A player's game says that they are here, as the app has it do.
fn say_player_is_here(world: &mut Simulation, live: &mut LiveCommandSession) {
    let frame = world.session().binary_frame();
    let Some(house) = world.signing_house() else {
        return;
    };
    if live.sign_due(frame, world.sign_frames()) {
        let sign = world.encode_presence_record(house, true, frame).unwrap();
        assert!(world.issue_local_command(CommandEnvelope::synchronized(sign, 0)));
        live.note_signed(frame);
    }
}

/// The world of the player at `seat` in a match of three that plays on without
/// a player who drops out ([`crate::sim::stand_in`]).
fn takeover_world(seat: usize) -> Simulation {
    let (mut world, rules, _) = stop_scene();
    // The commander and the team scripts are crates above this one.
    world.run_commanders_idle_for_test();
    world.run_teams_without_scripts_for_test();
    let third = world.interner_mut_for_test().intern("Gamma");
    world
        .houses_mut_for_test()
        .register(HouseState::new(third, 2, None, true, 0, 10));
    world.spawn_object("AMCV", "Gamma", 30, 30, 0, &rules);
    for (index, house) in world.houses_mut_for_test().values_mut().enumerate() {
        house.set_player_control_for_test(index == seat);
    }
    let house = world.houses().order()[seat];
    let session = world.session_mut_for_test();
    session.install_current_house(Some(house));
    session.game_options_mut_for_test().computer_takeover = true;
    PlayingTrio::join(&mut world);
    world
}

impl PlayingTrio {
    fn with_computer_takeover() -> Self {
        Self::of([0, 1, 2].map(takeover_world))
    }

    /// In whose games the computer plays the first player's base until they
    /// are back.
    fn computer_plays_first(&self) -> [bool; 3] {
        self.worlds.each_ref().map(|world| {
            let house = world.houses().order()[0];
            world.houses()[&house].player_may_return()
        })
    }

    /// Plays on, a pass at a time, until every game says the first player has
    /// their base; how far that player's own game was behind as the others
    /// came to say so.
    fn run_until_first_is_back(&mut self, ms: u32) -> u32 {
        let end = self.now + ms;
        let mut behind = None;
        while self.computer_plays_first() != [false; 3] || behind.is_none() {
            assert!(self.now < end, "the player never got their base back");
            self.run(Self::PASS_MS);
            if !self.computer_plays_first()[1] && behind.is_none() {
                behind = Some(self.frame(1).saturating_sub(self.frame(0)));
            }
        }
        behind.unwrap()
    }

    /// Every game stands at the same frame, in the same state.
    fn assert_alike(&mut self) {
        while self.frame(0) != self.frame(1) || self.frame(1) != self.frame(2) {
            self.run(Self::PASS_MS);
        }
        let states = self.worlds.each_ref().map(Simulation::state_hash);
        assert_eq!(states, [states[0]; 3]);
    }
}

/// A match with Computer Takeover hears a player's game no more. Half a minute
/// later the computer plays their base in the games of the others. Once the
/// connection is back that player's game first sees what it missed, and as it
/// comes up to the match they get their base back, in every game alike.
#[test]
fn the_computer_plays_for_a_lost_player_until_their_game_has_caught_up() {
    let mut game = PlayingTrio::with_computer_takeover();
    let gone = game.games[0].live.borrow().primary_addr().unwrap();
    game.run(10_000);
    game.cut_off = Some(gone);
    game.run(25_000);
    assert_eq!(game.computer_plays_first(), [false; 3]);
    game.run(10_000);
    assert_eq!(game.computer_plays_first(), [false, true, true]);
    let missed = game.frame(1) - game.frame(0);
    assert!(missed > 900, "it stands where it lost the match");

    game.cut_off = None;
    let behind = game.run_until_first_is_back(60_000);
    assert!(behind < 100, "{behind} of {missed} frames behind");
    game.run(5_000);
    assert_eq!(game.computer_plays_first(), [false; 3]);
    game.assert_alike();
}

/// A player leaves for now and closes the game: the computer plays on at once,
/// and the relay hears nothing that would give up the player's place. The game
/// they start later reads the match from its start, says nothing until it has
/// caught up, and then gets the base back.
#[test]
fn a_player_who_closed_the_game_gets_their_base_back_in_a_new_one() {
    use crate::net::udp::test_support::SecretKey;
    let mut game = PlayingTrio::with_computer_takeover();
    game.run(10_000);
    let world = &mut game.worlds[0];
    let house = world.houses().order()[0];
    let frame = world.session().binary_frame();
    let leaves = world.encode_presence_record(house, false, frame).unwrap();
    assert!(world.issue_local_command(CommandEnvelope::synchronized(leaves, 0)));
    // The game may close once the relay has that, not before.
    let live = |game: &PlayingTrio| game.games[0].live.borrow().exit_delivered();
    game.games[0].live.borrow_mut().keep_running_for_exit();
    game.cut_off = Some(game.games[0].live.borrow().primary_addr().unwrap());
    game.run(1_000);
    assert!(!live(&game));
    game.cut_off = None;
    game.run(2_000);
    assert!(live(&game));
    assert_eq!(game.computer_plays_first(), [true; 3]);

    let relay = game.relay.socket.local_addr().unwrap();
    let world = takeover_world(0);
    let again = relay_game_started(
        1,
        [0, 3],
        (&SecretKey::new([21; 32]), relay),
        None,
        Default::default(),
        world.state_hash(),
    );
    again.live.borrow_mut().begin_match_restore();
    game.worlds[0] = world;
    game.cut_off = Some(again.live.borrow().primary_addr().unwrap());
    let closed = std::mem::replace(&mut game.games[0], again);
    let mut closed = closed.live.into_inner().into_transport_keeping_place();
    closed.retire_relay();
    assert!(!closed.relay_retirement_pending());
    for tick in 0..64 {
        closed.service((game.now >> 4) + tick);
    }
    drop(closed);
    game.run(20_000);
    let status = game
        .relay
        .server
        .local_match_status([17; 16], u64::from(game.now));
    assert_eq!(status.unwrap().active_sources, 0b111);

    game.cut_off = None;
    game.run(1_000);
    assert_eq!(game.computer_plays_first()[1..], [true; 2]);
    let behind = game.run_until_first_is_back(60_000);
    assert!(behind < 100, "{behind} frames behind");
    assert!(!game.games[0].live.borrow().restoring_match());
    game.run(5_000);
    assert_eq!(game.computer_plays_first(), [false; 3]);
    game.assert_alike();
}

/// Whoever leads at a hold stops the relay's clock at once. When nobody does,
/// as the lead has just dropped out, another player does so a little later.
/// Whoever is left lets it run on when the one who stopped it is gone. No
/// player at a hold reads that somebody paused the match.
#[test]
fn a_holds_clock_stops_and_runs_on_without_a_host_who_dropped_out() {
    // After a resume the relay takes no other pause for half a minute.
    const PAUSABLE_MS: u32 = 31_000;
    let mut game = PlayingTrio::new();
    let host = game.games[0].live.borrow().primary_addr().unwrap();
    game.run(6_000);
    assert_eq!(game.paused(), [false; 3]);

    // The host leads, stops the clock and drops out before the hold is over.
    game.hold(Some(NarrativeHold::Lead), &[0]);
    game.hold(Some(NarrativeHold::Player), &[1, 2]);
    game.run(1_000);
    assert_eq!(game.paused(), [true; 3]);
    game.cut_off = Some(host);
    game.run(25_000);
    game.hold(None, &[1, 2]);
    game.run(2_000);
    assert_eq!(game.paused(), [true; 3], "the host is still waited for");
    let stopped = game.relay_frame();
    game.run(6_000);
    assert_eq!(game.paused(), [true, false, false]);
    assert!(game.frame(1) > stopped && game.frame(2) > stopped);

    // The next hold opens without the host, so the second player leads.
    game.run(PAUSABLE_MS);
    game.hold(Some(NarrativeHold::Lead), &[1]);
    game.hold(Some(NarrativeHold::Player), &[2]);
    game.run(1_000);
    assert_eq!(game.paused(), [true; 3]);
    game.hold(None, &[1, 2]);
    game.run(1_000);
    assert_eq!(game.paused(), [true, false, false]);

    // Nobody leads this one. The clock stops later than the waiting games
    // can read, so they learn of it only as they go on.
    game.run(PAUSABLE_MS);
    let opened = game.frame(2);
    game.hold(Some(NarrativeHold::Player), &[1, 2]);
    game.run(6_000);
    let stopped = game.relay_frame();
    assert!(stopped > opened + 100, "it ran on for a while");
    game.run(3_000);
    assert_eq!(game.relay_frame(), stopped);
    assert_eq!(game.paused(), [true, false, false]);
    game.hold(None, &[1, 2]);
    game.run(4_000);
    assert_eq!(game.paused(), [true, false, false]);
    assert!(game.frame(1) > stopped && game.frame(2) > stopped);
    for player in [1, 2] {
        let mut live = game.games[player].live.borrow_mut();
        assert_eq!(live.take_pause_changes(), [], "nobody paused the match");
    }
}

/// The relay takes no pause for half a minute after a resume, and the lead
/// asks until it does. A lead who waits for the receipts of its word to go on
/// would then stop the others while they play on.
#[test]
fn a_lead_who_told_the_others_to_go_on_does_not_stop_them() {
    let mut game = PlayingTrio::new();
    game.run(6_000);
    game.hold(Some(NarrativeHold::Lead), &[0]);
    game.run(1_000);
    assert_eq!(game.paused(), [true; 3]);
    game.hold(None, &[0]);
    game.run(20_000);
    game.hold(Some(NarrativeHold::Lead), &[0]);
    game.run(2_000);
    assert_eq!(game.paused(), [false; 3], "the relay takes none yet");
    game.hold(Some(NarrativeHold::Over), &[0]);
    game.run(15_000);
    assert_eq!(game.paused(), [false; 3]);
}

/// A slow PC gets the time a hold gives it to catch up, however far behind it
/// is when it comes there.
#[test]
fn a_lead_who_is_only_slow_stops_the_clock_at_once() {
    let mut game = PlayingTrio::new();
    game.run(6_000);
    game.holding[0] = true;
    game.run(10_000);
    assert!(game.frame(0) + 200 < game.relay_frame(), "it is far behind");
    game.hold(Some(NarrativeHold::Lead), &[0]);
    game.run(1_000);
    assert_eq!(game.paused()[1..], [true; 2]);
}

/// A lead who lost the connection, or for whom the others did not wait at the
/// start, comes to holds they may have left long ago. While it still catches
/// up it stops the clock no sooner than any other player would.
#[test]
fn a_lead_who_still_catches_up_does_not_stop_the_others_at_once() {
    for (played_ms, away_ms) in [(6_000, 20_000), (0, 80_000)] {
        let mut game = PlayingTrio::new();
        let host = game.games[0].live.borrow().primary_addr().unwrap();
        game.run(played_ms);
        game.cut_off = Some(host);
        game.run(away_ms);
        game.cut_off = None;
        // Its world stands still, or it would soon have caught up.
        game.holding[0] = true;
        game.run(6_000);
        let running = game.relay_frame();
        assert!(game.frame(0) + 300 < running, "away for {away_ms} ms");
        game.hold(Some(NarrativeHold::Lead), &[0]);
        game.run(4_000);
        assert!(game.relay_frame() > running + 60, "the others play on");
        game.run(3_000);
        assert_eq!(game.paused()[1..], [true; 2], "it stops them as before");
    }
}

/// A lead who was cut off for a moment is at once at a hold the others may
/// have left meanwhile. It stops the clock only when it has been back for a
/// while and nobody has told it to go on.
#[test]
fn a_lead_who_only_just_came_back_does_not_stop_the_others() {
    let mut game = PlayingTrio::new();
    let host = game.games[0].live.borrow().primary_addr().unwrap();
    game.run(6_000);
    game.cut_off = Some(host);
    game.run(6_000);
    game.cut_off = None;
    game.run(1_500);
    let running = game.relay_frame();
    assert!(game.frame(0) + 100 > running, "it is not far behind");
    game.hold(Some(NarrativeHold::Lead), &[0]);
    game.run(2_000);
    assert!(game.relay_frame() > running + 45, "the others play on");
    game.run(4_000);
    assert_eq!(game.paused()[1..], [true; 2], "it stops them as before");
}

/// A player who quits that wait leaves as during play, although the relay never
/// had a Ready from them: the Leave is repeated, so the others are rid of the
/// idle base once the connection is back.
#[test]
fn a_player_who_quits_that_wait_leaves_when_the_connection_is_back() {
    const LOADED: u32 = 30_000;
    const QUIT: u32 = 100_000;
    const BACK: u32 = 130_000;
    let (mut games, mut relay) = admitted_trio();
    let mut quitter = games.remove(0).live.into_inner();
    let cut_off = quitter.primary_addr().unwrap();
    let place = |relay: &LoopbackRelay, now: u32| {
        let status = relay.server.local_match_status([17; 16], u64::from(now));
        status.map(|status| (status.phase, status.active_sources))
    };
    for now in (17_008..LOADED).step_by(160) {
        quitter.transport.service(now >> 4);
        for game in &games {
            game.live.borrow_mut().transport.service(now >> 4);
        }
        relay.pass_without(u64::from(now), cut_off);
    }
    assert!(!quitter.transport.relay_ready());
    for now in (LOADED..QUIT).step_by(160) {
        quitter.service_transport(now >> 4);
        for game in &games {
            game.live.borrow_mut().service_transport(now >> 4);
        }
        relay.pass_without(u64::from(now), cut_off);
    }
    assert_eq!(place(&relay, QUIT), Some(("running", 0b111)));

    let mut quitter = quitter.into_transport();
    for now in (QUIT..BACK).step_by(160) {
        quitter.service(now >> 4);
        relay.pass_without(u64::from(now), cut_off);
    }
    assert_eq!(place(&relay, BACK), Some(("running", 0b111)));
    for now in (BACK..BACK + 1_000).step_by(160) {
        quitter.service(now >> 4);
        relay.pass(u64::from(now), |_| true);
    }
    assert_eq!(place(&relay, BACK + 1_000), Some(("running", 0b110)));
    assert!(!quitter.relay_retirement_pending());
}

/// When a player closes the game in the two tests below: while the others wait
/// at the start, and once they have begun, which they do three minutes after
/// they were ready.
const BEFORE: u32 = 60_000;
const AFTER: u32 = 210_000;

/// Run the relay and its games from `from` until `until`, of which game 0
/// still loads. Returns what the relay says of the match: its phase and who is
/// in it.
fn run_loading(
    games: &[Boundary],
    relay: &mut LoopbackRelay,
    (from, until, step): (u32, u32, usize),
) -> (&'static str, u32) {
    let mut status = None;
    for now in (from..until).step_by(step) {
        // The loading game's worker answers the relay meanwhile.
        games[0].live.borrow_mut().transport.service(now >> 4);
        for game in &games[1..] {
            game.live.borrow_mut().service_transport(now >> 4);
        }
        relay.pass(u64::from(now), |_| true);
        status = relay.server.local_match_status([17; 16], u64::from(now));
    }
    let status = status.unwrap();
    (status.phase, status.active_sources)
}

/// A player closes the game while it still loads, for the first time or on the
/// way back to the match. Those who wait at the start are out of it within a
/// second. If they have begun without that player, only that player's place
/// ends and they play on.
#[test]
fn a_game_closed_while_it_loads_ends_the_start_or_only_its_own_place() {
    for (players, closed, returning) in [
        (2, BEFORE, false),
        (3, BEFORE, false),
        (3, BEFORE, true),
        (3, AFTER, false),
        (3, AFTER, true),
    ] {
        let case = format!("{players} players, closed at {closed}, returning {returning}");
        let (games, mut relay) = admitted_games(players, 7);
        let counters = |game: &Boundary| game.live.borrow().delivery_counters().unwrap();
        run_loading(&games, &mut relay, (17_008, closed, 160));
        for game in &games[1..] {
            assert_eq!(counters(game).started, closed == AFTER, "{case}");
            assert_eq!(counters(game).failure, None, "{case}");
        }

        if returning {
            games[0].live.borrow_mut().transport.leave_relay();
        } else {
            games[0].live.borrow_mut().transport.abandon_start(b"gone");
        }
        let (place, failure) = if closed == BEFORE {
            (("cancelled", 0), Some("start_cancelled"))
        } else {
            (("running", 0b110), None)
        };
        let now_is = run_loading(&games, &mut relay, (closed, closed + 1_000, 16));
        assert_eq!(now_is, place, "{case}");
        for game in &games[1..] {
            assert_eq!(counters(game).failure, failure, "{case}");
        }
        let closed = games[0].live.borrow();
        assert!(!closed.transport.relay_retirement_pending(), "{case}");
    }
}

/// A player whose game has loaded closes it while another one still loads. Who
/// waits at the start as well hears it from the relay, and the player who loads
/// from the closed game. Once the others play, or for a player who came back,
/// that game leaves the other load alone.
#[test]
fn a_loaded_player_who_closes_the_game_ends_the_load_of_a_slower_one() {
    for (players, closed, returning, phase) in [
        (2, BEFORE, false, "cancelled"),
        (3, BEFORE, false, "cancelled"),
        (3, BEFORE, true, "starting"),
        (3, AFTER, false, "running"),
    ] {
        let case = format!("{players} players, closed at {closed}, returning {returning}");
        let (games, mut relay) = admitted_games(players, 7);
        let (gone, others) = games[1..].split_last().unwrap();
        run_loading(&games, &mut relay, (17_008, closed, 160));
        if returning {
            gone.live.borrow_mut().begin_match_restore();
        }
        gone.live.borrow_mut().abandon_start(b"gone");
        let now_is = run_loading(&games, &mut relay, (closed, closed + 1_000, 16));
        assert_eq!(now_is.0, phase, "{case}");

        let ended = phase == "cancelled";
        let heard = games[0].live.borrow_mut().transport.pop_global_received();
        let heard = heard.map(|message| message.payload);
        assert_eq!(heard, ended.then(|| b"gone".to_vec()), "{case}");
        let failure = ended.then_some("start_cancelled");
        for game in others {
            let counters = game.live.borrow().delivery_counters().unwrap();
            assert_eq!(counters.failure, failure, "{case}");
        }
    }
}

/// An outage does not count against the start, but a relay in reach that never
/// answers it does, also in a match that would keep the place.
#[test]
fn a_relay_in_reach_has_a_minute_to_answer_a_start_of_three() {
    use vera20k_relay_protocol::envelope::{CONTROL, Direction, peek};
    let (games, mut relay) = admitted_trio();
    let mut game = games[0].live.borrow_mut();
    for now in (17_008..82_000u32).step_by(160) {
        game.service_transport(now >> 4);
        let mut sent = relay.received();
        sent.retain(|(_, bytes)| {
            peek(Direction::Up, bytes).is_ok_and(|header| header.kind != CONTROL)
        });
        relay.answer(u64::from(now), sent, |_| true);
        assert!(now >= 77_008 || !game.has_terminal_network_error());
    }
    assert_eq!(
        game.delivery_counters().unwrap().failure,
        Some("start_no_reply")
    );
}

/// Linked relays start everyone or nobody, so a game there gives up as soon as
/// its own relay does, however many play.
#[test]
fn a_loaded_game_on_linked_relays_gives_up_after_a_minute() {
    use crate::net::udp::test_support::SecretKey;
    let keys = [21, 22].map(|byte| SecretKey::new([byte; 32]));
    let sockets = [relay_socket(), relay_socket()];
    let homes = [0, 1].map(|index| (&keys[index], sockets[index].local_addr().unwrap()));
    let roster = vera20k_relay_protocol::sign_federation_roster(
        [17; 16],
        &[
            (relay_v4(homes[0].1), 0b011, homes[0].0),
            (relay_v4(homes[1].1), 0b100, homes[1].0),
        ],
        &SecretKey::new([23; 32]),
    )
    .unwrap();
    let game = relay_game([0, 3], homes[0], Some(&roster), Default::default(), 7);
    let mut live = game.live.borrow_mut();
    for now in (17_008..82_000u32).step_by(160) {
        live.service_transport(now >> 4);
        assert!(now >= 77_008 || !live.has_terminal_network_error());
    }
    assert_eq!(
        live.delivery_counters().unwrap().failure,
        Some("start_send_failed")
    );
}

/// The relay answers a second game with a different start agreement by an
/// error it counts nowhere, so that game's report has to name it.
#[test]
fn sequenced_agreement_mismatch_names_itself_in_the_match_report() {
    let (mut worlds, rules, _, boundaries, mut relay) = sequenced_pair_with(1, None);
    let counters = |boundary: &Boundary| boundary.live.borrow().delivery_counters().unwrap();
    let mut now_ms = 16_000;
    for _ in 0..200 {
        now_ms += 16;
        service_pair(&mut worlds, &boundaries, now_ms);
        relay.pass(now_ms, |_| true);
        for (world, boundary) in worlds.iter_mut().zip(&boundaries) {
            let mut network = boundary;
            let mut effects = FrameEffects::empty().with_network_commands(&mut network);
            // This match is meant to fail; its report is what is checked.
            if world.pending_network_wait() {
                let _ = world.resume_network_wait(&rules, &mut effects);
            } else {
                let _ = world.advance_app_frame(&[], &rules, 33, TickLane::Ordinary, &mut effects);
            }
        }
        if boundaries
            .iter()
            .any(|boundary| counters(boundary).failure.is_some())
        {
            break;
        }
    }
    let mut failures: Vec<_> = boundaries
        .iter()
        .map(|boundary| counters(boundary).failure)
        .collect();
    failures.sort_unstable();
    assert_eq!(failures, [None, Some("agreement_mismatch")]);
    assert!(
        boundaries
            .iter()
            .all(|boundary| !counters(boundary).started)
    );
}

fn pausable_sequenced_pair() -> (SequencedPair, u64) {
    let (mut worlds, rules, actor, boundaries, mut relay) = sequenced_pair();
    let mut now = 16_000;
    for _ in 0..250 {
        now += 16;
        service_pair(&mut worlds, &boundaries, now);
        relay.pass(now, |_| true);
        for (world, boundary) in worlds.iter_mut().zip(&boundaries) {
            production_frame(world, &rules, boundary);
        }
        if worlds
            .iter()
            .all(|world| world.session().binary_frame() >= 12)
            && boundaries.iter().all(|boundary| {
                boundary
                    .live
                    .borrow()
                    .multiplayer_pause()
                    .is_some_and(|pause| pause.available)
            })
        {
            return ((worlds, rules, actor, boundaries, relay), now);
        }
    }
    panic!("players could not reach a pausable relay timeline");
}

#[test]
fn ended_narrative_hold_stops_pause_retries_but_resumes_a_late_pause() {
    use vera20k_relay_protocol::envelope::{CONTROL, Direction, HEADER_LEN, HOP_TAG_LEN, peek};

    let ((mut worlds, rules, _, boundaries, mut relay), mut now) = pausable_sequenced_pair();
    let mut host = boundaries[0].live.borrow_mut();
    let host_endpoint = host.primary_addr().unwrap();
    host.set_narrative_hold(Some(NarrativeHold::Lead));
    drop(host);

    now += 16;
    service_pair(&mut worlds, &boundaries, now);
    let is_host_pause = |(from, bytes): &(SocketAddr, Vec<u8>)| {
        *from == host_endpoint
            && peek(Direction::Up, bytes).is_ok_and(|header| header.kind == CONTROL)
            // PAUSE_REQUEST payload ends in the requested pause bit.
            && bytes.get(HEADER_LEN) == Some(&5)
            && bytes.get(bytes.len() - HOP_TAG_LEN - 1) == Some(&1)
    };
    let (delayed, other): (Vec<_>, Vec<_>) = relay.received().into_iter().partition(is_host_pause);
    assert_eq!(delayed.len(), 1);
    relay.answer(now, other, |_| true);
    boundaries[0].live.borrow_mut().set_narrative_hold(None);

    // More than two retry intervals pass before the original request reaches
    // the relay. Ending the hold leaves no pending request in the retry slot.
    for _ in 0..16 {
        now += 16;
        service_pair(&mut worlds, &boundaries, now);
        let datagrams = relay.received();
        assert!(!datagrams.iter().any(is_host_pause), "late pause retry");
        relay.answer(now, datagrams, |_| true);
        for (world, boundary) in worlds.iter_mut().zip(&boundaries) {
            production_frame(world, &rules, boundary);
        }
    }
    let pause = boundaries[0].live.borrow().multiplayer_pause().unwrap();
    assert_eq!(pause.epoch, 0);
    assert!(!pause.pending);

    relay.answer(now, delayed, |_| true);
    for _ in 0..30 {
        now += 16;
        service_pair(&mut worlds, &boundaries, now);
        relay.pass(now, |_| true);
    }
    for boundary in &boundaries {
        let pause = boundary.live.borrow().multiplayer_pause().unwrap();
        assert_eq!(
            pause.epoch, 2,
            "the sent pause and automatic resume both land"
        );
        assert!(!pause.paused && !pause.pending);
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn sequenced_pause_stops_at_one_boundary_and_recovers_a_lost_resume() {
    use crate::net::live_commands::MatchPauseChange;
    use crate::sim::command::{Command, MEGAMISSION_OPCODE};
    use vera20k_relay_protocol::envelope::{CONTROL, Direction, HEADER_LEN, peek};

    let (mut worlds, rules, actor, boundaries, mut relay) = sequenced_pair();
    let second_address = boundaries[1].live.borrow().primary_addr().unwrap();
    let mut committed = [
        std::collections::BTreeMap::new(),
        std::collections::BTreeMap::new(),
    ];
    let step = |worlds: &mut [Simulation; 2],
                relay: &mut LoopbackRelay,
                committed: &mut [std::collections::BTreeMap<u32, u64>; 2],
                now_ms: u64,
                lose_second: bool,
                lose_pause_status: bool| {
        service_pair(worlds, &boundaries, now_ms);
        relay.pass(now_ms, |reply| {
            // A PauseStatus reply: a CONTROL payload led by relay-protocol's
            // `PAUSE_STATUS_EVENT`. Lose those but keep canonical history.
            let pause_status = peek(Direction::Down, &reply.bytes)
                .is_ok_and(|header| header.kind == CONTROL)
                && reply.bytes.get(HEADER_LEN) == Some(&8);
            std::net::SocketAddr::from(reply.endpoint) != second_address
                || (!lose_second && !(lose_pause_status && pause_status))
        });
        for (side, (world, boundary)) in worlds.iter_mut().zip(&boundaries).enumerate() {
            boundary
                .live
                .borrow_mut()
                .service_transport((now_ms >> 4) as u32);
            for _ in 0..4 {
                // Use the production app's canonical admission rule. A
                // retained post-Logic transaction must finish, not be replayed.
                // Local EXIT4C7917 skips MainTick55DE7E's frame commit; like
                // the app, never run an exited world's Logic on that frame again.
                let frame = world.session().binary_frame();
                if world.quit_requested()
                    || (!world.pending_network_wait()
                        && frame != 0
                        && frame > boundary.live.borrow().committed_frontier())
                {
                    break;
                }
                if production_frame(world, &rules, boundary)
                    .tick
                    .frame_committed
                {
                    committed[side].insert(world.session().binary_frame(), world.state_hash());
                } else {
                    break;
                }
            }
            assert!(world.pending_network_interruption().is_none());
        }
    };
    let mut now_ms = 16_000;
    for _ in 0..250 {
        now_ms += 16;
        step(&mut worlds, &mut relay, &mut committed, now_ms, false, true);
        if boundaries[0]
            .live
            .borrow()
            .multiplayer_pause()
            .unwrap()
            .available
            && now_ms >= 18_000
            && worlds
                .iter()
                .all(|world| world.session().binary_frame() >= 12)
        {
            break;
        }
    }
    assert!(
        boundaries[0]
            .live
            .borrow_mut()
            .request_multiplayer_pause(true)
    );
    assert!(
        !boundaries[1]
            .live
            .borrow()
            .multiplayer_pause()
            .unwrap()
            .available,
        "all capability replies for the second client were intentionally lost"
    );
    // The second player misses the pause announcement and part of its final
    // frame range. Recovery must still bring it to exactly the same boundary.
    for index in 0..160 {
        now_ms += 16;
        step(
            &mut worlds,
            &mut relay,
            &mut committed,
            now_ms,
            index < 20,
            true,
        );
    }
    let pause = boundaries[0].live.borrow().multiplayer_pause().unwrap();
    assert!(pause.paused && !pause.pending);
    assert_eq!(pause.epoch, 1);
    for (world, boundary) in worlds.iter().zip(&boundaries) {
        let state = boundary.live.borrow().multiplayer_pause().unwrap();
        assert!(state.paused && !state.pending);
        assert_eq!(state.frame, pause.frame);
        assert_eq!(world.session().binary_frame(), pause.frame + 1);
        assert!(!world.pending_network_wait());
    }
    assert_eq!(worlds[0].state_hash(), worlds[1].state_hash());
    // Only the other player is told who paused, once, though it lost the
    // marker's first delivery.
    let named: Vec<_> = boundaries
        .iter()
        .map(|boundary| boundary.live.borrow_mut().take_pause_changes())
        .collect();
    assert_eq!(
        named,
        [
            vec![],
            vec![MatchPauseChange {
                house: 0,
                paused: true
            }]
        ]
    );

    let owner = worlds[0].interner().get("Alpha").unwrap();
    let record = worlds[0]
        .encode_megamission_record(
            owner,
            &Command::Move {
                entity_id: actor,
                target_rx: 42,
                target_ry: 42,
            },
        )
        .unwrap();
    let tick = worlds[0].session().tick();
    assert!(worlds[0].issue_local_command(CommandEnvelope::synchronized(record, tick)));
    for _ in 0..20 {
        now_ms += 16;
        step(&mut worlds, &mut relay, &mut committed, now_ms, false, true);
    }
    assert!(boundaries.iter().all(|boundary| {
        !boundary
            .applied
            .borrow()
            .iter()
            .any(|(_, record, _)| record.opcode() == MEGAMISSION_OPCODE)
    }));
    assert!(
        worlds
            .iter()
            .all(|world| world.session().binary_frame() == pause.frame + 1)
    );

    // A different player resumes; its receipt and pushed resume are lost.
    // Retrying the same control cannot create another pause or clock jump.
    assert!(
        boundaries[1]
            .live
            .borrow_mut()
            .request_multiplayer_pause(false)
    );
    for index in 0..250 {
        now_ms += 16;
        step(
            &mut worlds,
            &mut relay,
            &mut committed,
            now_ms,
            index < 20,
            false,
        );
        if index > 20
            && worlds
                .iter()
                .all(|world| world.session().binary_frame() > pause.frame + 12)
        {
            break;
        }
    }
    for (world, boundary) in worlds.iter().zip(&boundaries) {
        let state = boundary.live.borrow().multiplayer_pause().unwrap();
        assert!(!state.paused && !state.pending);
        assert_eq!(state.epoch, 2);
        assert!(world.session().binary_frame() > pause.frame + 12);
        assert_eq!(
            boundary
                .applied
                .borrow()
                .iter()
                .filter(|(_, record, ok)| { record.opcode() == MEGAMISSION_OPCODE && *ok })
                .count(),
            1
        );
    }
    let named: Vec<_> = boundaries
        .iter()
        .map(|boundary| boundary.live.borrow_mut().take_pause_changes())
        .collect();
    assert_eq!(
        named,
        [
            vec![MatchPauseChange {
                house: 1,
                paused: false
            }],
            vec![]
        ]
    );
    let mut compared_after_resume = 0;
    for (frame, hash) in &committed[0] {
        if let Some(other) = committed[1].get(frame) {
            assert_eq!(hash, other, "committed frame {frame}");
            compared_after_resume += usize::from(*frame > pause.frame + 1);
        }
    }
    assert!(compared_after_resume >= 10);

    // Confirming Leave while a Pause request is still pending must preserve
    // the native EXIT and keep resuming until that event can be dispatched.
    assert!(
        boundaries[0]
            .live
            .borrow_mut()
            .request_multiplayer_pause(true)
    );
    let exit = crate::sim::command::ExitRecord {
        house_id: 0,
        frame: 0,
    }
    .encode()
    .unwrap();
    let tick = worlds[0].session().tick();
    assert!(worlds[0].issue_local_command(CommandEnvelope::synchronized(exit, tick)));
    boundaries[0].live.borrow_mut().keep_running_for_exit();
    for _ in 0..200 {
        now_ms += 16;
        step(
            &mut worlds,
            &mut relay,
            &mut committed,
            now_ms,
            false,
            false,
        );
        if boundaries.iter().all(|boundary| {
            boundary
                .applied
                .borrow()
                .iter()
                .any(|(_, record, ok)| record.opcode() == crate::sim::command::EXIT_OPCODE && *ok)
        }) {
            break;
        }
    }
    for boundary in &boundaries {
        assert_eq!(
            boundary
                .applied
                .borrow()
                .iter()
                .filter(|(_, record, ok)| {
                    record.opcode() == crate::sim::command::EXIT_OPCODE && *ok
                })
                .count(),
            1,
            "queued EXIT must dispatch exactly once after automatic resume"
        );
        assert!(!boundary.live.borrow().multiplayer_pause().unwrap().paused);
    }
    // Neither world has a local House, so each runs Alpha's EXIT as its own,
    // possibly a step apart. Later relay frames must leave both on their
    // uncommitted EXIT frame.
    let ended = worlds
        .each_ref()
        .map(|world| world.session().binary_frame());
    for _ in 0..5 {
        now_ms += 16;
        step(
            &mut worlds,
            &mut relay,
            &mut committed,
            now_ms,
            false,
            false,
        );
    }
    assert_eq!(
        worlds
            .each_ref()
            .map(|world| world.session().binary_frame()),
        ended
    );
}

/// A browser page too busy to run a frame for 20 s right after its player
/// confirmed Abort, then running a pass only every 2.4 s: its socket thread
/// queues what the relay sends, and the game reads it at its next pass. The
/// relay pushes nothing to a reader it stopped hearing, and the page's route
/// lapsed, so it handshakes again first. None of that silence is an
/// unreachable relay: no pass may leave without the queued EXIT (the app's
/// `exit_awaits_unreachable_relay`, a `disconnected` result). The EXIT reaches
/// both games, so the page leaves by it (`quit`).
#[test]
fn a_starved_game_still_delivers_its_queued_exit() {
    use crate::sim::command::{EXIT_OPCODE, ExitRecord};

    let (mut worlds, rules, _, boundaries, mut relay) = sequenced_pair();
    let page = boundaries[1].live.borrow().primary_addr().unwrap();
    let [other_world, page_world] = &mut worlds;
    let (other, starved) = (&boundaries[0], &boundaries[1]);
    // Frames as the app admits them (the pause test's `step`).
    let play = |world: &mut Simulation, boundary: &Boundary, most: usize| {
        for _ in 0..most {
            let frame = world.session().binary_frame();
            if world.quit_requested()
                || (!world.pending_network_wait()
                    && frame != 0
                    && frame > boundary.live.borrow().committed_frontier())
                || !production_frame(world, &rules, boundary)
                    .tick
                    .frame_committed
            {
                break;
            }
        }
        assert!(world.pending_network_interruption().is_none());
    };
    // The frame-start service (`lan_service`'s poll).
    let serve = |world: &mut Simulation, boundary: &Boundary, now_ms: u64| {
        boundary.now.set((now_ms >> 4) as u32);
        boundary
            .live
            .borrow_mut()
            .service_pending_commands(&mut world.network_command_queues(), (now_ms >> 4) as u32);
    };
    let exits = |boundary: &Boundary| {
        boundary
            .applied
            .borrow()
            .iter()
            .filter(|(_, record, ok)| record.opcode() == EXIT_OPCODE && *ok)
            .count()
    };
    let reconnecting = |world: &Simulation, now_ms: u64| {
        starved
            .live
            .borrow()
            .recovery_status(now_ms as u32, world.session().binary_frame())
            == Some(NetworkRecoveryStatus::Reconnecting)
    };
    let mut now_ms = 16_000;
    while [&*other_world, &*page_world]
        .iter()
        .any(|world| world.session().binary_frame() < 30)
    {
        assert!(now_ms < 40_000, "both games play");
        now_ms += 16;
        serve(other_world, other, now_ms);
        serve(page_world, starved, now_ms);
        relay.pass(now_ms, |_| true);
        play(other_world, other, 4);
        play(page_world, starved, 4);
    }

    let exit = ExitRecord {
        house_id: 1,
        frame: 0,
    }
    .encode()
    .unwrap();
    let tick = page_world.session().tick();
    assert!(page_world.issue_local_command(CommandEnvelope::synchronized(exit, tick)));
    starved.live.borrow_mut().keep_running_for_exit();
    let frozen_until = now_ms + 20_000;
    let held = RefCell::new(Vec::<Vec<u8>>::new());
    let mut next_pass = frozen_until;
    let mut passes = 0;
    while exits(starved) == 0 || exits(other) == 0 {
        assert!(now_ms < frozen_until + 120_000, "the queued EXIT reaches both games");
        now_ms += 16;
        serve(other_world, other, now_ms);
        if now_ms >= next_pass {
            next_pass = now_ms + 2_400;
            passes += 1;
            for bytes in held.take() {
                relay.socket.send_to(&bytes, page).unwrap();
            }
            settle_loopback();
            serve(page_world, starved, now_ms);
            assert!(starved.live.borrow().exit_requested());
            assert!(
                !reconnecting(page_world, now_ms),
                "pass {passes} at {now_ms} ms: the page's own silence is no unreachable relay"
            );
            play(page_world, starved, 300);
        }
        // Frozen, the page reads nothing; after, it reads at its next pass.
        let frozen = now_ms < frozen_until;
        relay.pass(now_ms, |reply| {
            if std::net::SocketAddr::from(reply.endpoint) == page && !frozen {
                held.borrow_mut().push(reply.bytes.clone());
            }
            std::net::SocketAddr::from(reply.endpoint) != page
        });
        play(other_world, other, 4);
    }
    assert_eq!([exits(other), exits(starved)], [1, 1]);
    assert!(passes > 3, "the page handshakes and catches up over several passes");
    assert!(page_world.quit_requested(), "the page leaves by its EXIT");
}

#[test]
fn sequenced_player_input_passes_an_unacknowledged_checksum_batch() {
    use crate::sim::command::{Command, MEGAMISSION_OPCODE};
    let (mut worlds, rules, actor, boundaries, mut relay) = sequenced_pair();
    let first_address = boundaries[0].live.borrow().primary_addr().unwrap();
    let mut hold_receipts = false;
    let mut issued = false;
    let mut observed = false;
    for step in 0..250 {
        let now_ms = 16_000 + step * 16;
        // Frame15 emits the normal checksum-only batch. Withhold every
        // response to this sender, including its canonical acceptance entry.
        let checksum_already_held = hold_receipts;
        hold_receipts |= worlds[0].session().binary_frame() >= 15;
        if checksum_already_held && !issued {
            let owner = worlds[0].interner().get("Alpha").unwrap();
            let record = worlds[0]
                .encode_megamission_record(
                    owner,
                    &Command::Move {
                        entity_id: actor,
                        target_rx: 42,
                        target_ry: 42,
                    },
                )
                .unwrap();
            let tick = worlds[0].session().tick();
            assert!(worlds[0].issue_local_command(CommandEnvelope::synchronized(record, tick)));
            issued = true;
        }
        for boundary in &boundaries {
            boundary.now.set((now_ms >> 4) as u32);
            boundary
                .live
                .borrow_mut()
                .service_transport((now_ms >> 4) as u32);
        }
        relay.pass(now_ms, |reply| {
            !hold_receipts || std::net::SocketAddr::from(reply.endpoint) != first_address
        });
        for side in 0..2 {
            production_frame(&mut worlds[side], &rules, &boundaries[side]);
        }
        observed = boundaries[1]
            .applied
            .borrow()
            .iter()
            .any(|(_, record, applied)| {
                record.opcode() == MEGAMISSION_OPCODE && record.house_id() == 0 && *applied
            });
        if observed {
            break;
        }
    }
    assert!(
        hold_receipts && issued,
        "setup did not reach the held checksum: frames={:?}",
        worlds
            .iter()
            .map(|sim| sim.session().binary_frame())
            .collect::<Vec<_>>()
    );
    assert!(
        observed,
        "another client must execute the Move while its sender's checksum ACK is withheld"
    );
    assert_eq!(
        boundaries[0].live.borrow().sent_commands(),
        0,
        "the sender received no acceptance receipt for either batch"
    );
    assert_eq!(
        worlds[0].network_command_queues().local_len(),
        1,
        "unacknowledged input stays in the authoritative OutList"
    );
    assert_eq!(
        boundaries[1]
            .applied
            .borrow()
            .iter()
            .filter(|(_, record, applied)| record.opcode() == MEGAMISSION_OPCODE
                && record.house_id() == 0
                && *applied)
            .count(),
        1
    );
}

/// VERA: a player whose connection this game removed, as when it ran their
/// EXIT, is not named when the relay, which may never have heard them leave,
/// stops hearing them.
#[test]
fn a_removed_player_the_relay_stops_hearing_is_not_named() {
    let (_, _, _, boundaries, _) = sequenced_pair();
    let mut live = boundaries[0].live.borrow_mut();
    let silent = |live: &mut LiveCommandSession, sources| {
        live.sequenced.as_mut().unwrap().note_silent(sources);
        live.take_connection_changes()
    };
    let named = |responding| {
        [MatchConnectionChange {
            house: 1,
            responding,
        }]
    };
    assert_eq!(silent(&mut live, 0b10), named(false));
    assert_eq!(silent(&mut live, 0), named(true));
    assert!(live.remove_peer(1));
    assert!(silent(&mut live, 0b10).is_empty());
}

/// The session that ends a match keeps it ended: poll reports the error once,
/// and the match still reads as failed after it.
#[test]
fn a_reported_relay_failure_stays_with_its_session() {
    use vera20k_relay_protocol::{OrderError, OrderEvent};

    let (mut worlds, _, _, boundaries, _) = sequenced_pair();
    let mut live = boundaries[0].live.borrow_mut();
    live.transport
        .push_ordering_received_for_test(OrderEvent::Error {
            code: OrderError::HistoryGap,
            expected: 0,
        });
    let mut queues = worlds[0].network_command_queues();
    let context = NetworkQueueContext {
        frame: 0,
        checksum: 0,
    };
    let reported = live.poll(&mut queues, context, 10, 1, 16, 0);
    assert!(matches!(
        reported,
        Err(LiveCommandError::Sequenced(SequencedError::HistoryExpired))
    ));
    assert!(live.has_terminal_network_error());
    let again = live.poll(&mut queues, context, 10, 2, 32, 0);
    assert!(matches!(again, Err(LiveCommandError::Failed)));
    assert_eq!(
        live.delivery_counters().unwrap().failure,
        Some("history_expired")
    );
}

#[test]
fn dropped_renewal_ready_retries_confirm_fast_without_stalling_active_hop() {
    use crate::net::udp::{
        RelayTicket,
        test_support::{SecretKey, derive_packet_key},
    };
    use vera20k_relay_protocol::envelope::{CONFIRM, Direction, HELLO, READY, peek};

    let (mut worlds, rules, _, boundaries, mut relay) = sequenced_pair();
    let relay_address = relay.socket.local_addr().unwrap();
    let client0 = boundaries[0].live.borrow().primary_addr().unwrap();
    let mut old_session = 0u32;
    let mut now_ms = 16_000u64;
    for _ in 0..200 {
        now_ms += 16;
        service_pair(&mut worlds, &boundaries, now_ms);
        let datagrams = relay.received();
        for (from, bytes) in &datagrams {
            if *from == client0
                && let Ok(header) = peek(Direction::Up, bytes)
                && header.session != 0
            {
                old_session = header.session;
            }
        }
        relay.answer(now_ms, datagrams, |_| true);
        for (world, boundary) in worlds.iter_mut().zip(&boundaries) {
            production_frame(world, &rules, boundary);
        }
        if worlds.iter().all(|w| w.session().binary_frame() >= 6) {
            break;
        }
    }
    assert!(
        old_session != 0 && worlds.iter().all(|w| w.session().binary_frame() >= 6),
        "pair should reach active frames before renewal"
    );

    let key = SecretKey::new([21; 32]);
    let renewed = RelayTicket {
        room: [17; 16],
        player: [1; 16],
        source: 0,
        generation: 1,
        expires: 400,
        nonce: [99; 16],
    }
    .sign(&key)
    .unwrap();
    boundaries[0]
        .live
        .borrow_mut()
        .renew_relay(
            relay_address,
            &renewed,
            *derive_packet_key(&key, &renewed).expose_for_https(),
            [19; 32],
        )
        .unwrap();

    let frame_at_renewal = worlds[0].session().binary_frame();
    let mut hellos = 0u32;
    let mut confirm_times = Vec::new();
    let mut dropped_first_ready = false;
    let mut renewed_session = None;
    let mut promoted_on_wire = false;
    let mut frame_during_dropped_ready = frame_at_renewal;

    for _ in 0..80 {
        now_ms += 16;
        service_pair(&mut worlds, &boundaries, now_ms);
        let datagrams = relay.received();
        let unix = 100 + (now_ms - 16_000) / 1000;
        relay.server.advance_clock(now_ms, unix);
        let mut replies = Vec::new();
        for (from, bytes) in datagrams {
            if from == client0
                && let Ok(header) = peek(Direction::Up, &bytes)
            {
                if header.kind == HELLO {
                    hellos += 1;
                } else if header.kind == CONFIRM {
                    confirm_times.push(now_ms);
                } else if renewed_session == Some(header.session) {
                    promoted_on_wire = true;
                }
            }
            let out = relay
                .server
                .process_at(relay_v4(from), &bytes, unix, now_ms)
                .unwrap_or_else(|err| {
                    panic!("relay rejected packet during make-before-break renewal: {err:?}")
                });
            replies.extend(out);
        }
        replies.extend(relay.server.drain_ordering_push(now_ms, unix));
        for reply in replies {
            let is_c0_ready = std::net::SocketAddr::from(reply.endpoint) == client0
                && peek(Direction::Down, &reply.bytes).is_ok_and(|header| {
                    if header.kind == READY && header.session != old_session {
                        if let Some(prev) = renewed_session {
                            assert_eq!(
                                prev, header.session,
                                "retried CONFIRM must reuse the pending renewal session"
                            );
                        } else {
                            renewed_session = Some(header.session);
                        }
                        true
                    } else {
                        false
                    }
                });
            if is_c0_ready && !dropped_first_ready {
                dropped_first_ready = true;
                continue;
            }
            relay.socket.send_to(&reply.bytes, reply.endpoint).unwrap();
        }
        settle_loopback();
        for (world, boundary) in worlds.iter_mut().zip(&boundaries) {
            production_frame(world, &rules, boundary);
        }
        if dropped_first_ready && !promoted_on_wire {
            frame_during_dropped_ready =
                frame_during_dropped_ready.max(worlds[0].session().binary_frame());
        }
        if promoted_on_wire && worlds[0].session().binary_frame() >= frame_at_renewal + 8 {
            break;
        }
    }

    assert!(dropped_first_ready, "first renewal READY must be exercised");
    assert_eq!(
        hellos, 1,
        "retried renewal must reuse its cached cookie without resending HELLO"
    );
    assert_eq!(
        confirm_times.len(),
        2,
        "expected initial CONFIRM plus one fast retry after dropped READY"
    );
    let retry_delay_ms = confirm_times[1] - confirm_times[0];
    // CONFIRM #1 may be sent during `production_frame` at the end of the prior
    // 16 ms step and observed on the next pass, so the observed delta is 192..208 ms.
    assert!(
        (180..300).contains(&retry_delay_ms),
        "expected ~200 ms CONFIRM retry (got {retry_delay_ms} ms)"
    );
    assert!(
        frame_during_dropped_ready > frame_at_renewal,
        "old hop must keep advancing frames while renewal READY is lost"
    );
    assert!(
        promoted_on_wire,
        "client 0 must promote to the renewed session once retried READY arrives"
    );
}

/// A watcher joining a multi-minute match whose early frames spilled to the
/// relay's disk archive pulls reply-driven across >32 archive pages (exceeding
/// one second of the relay's 32/s archive-pull limit) without triggering a
/// single `RateLimited` error, and finishes markedly faster than fixed 100 ms
/// polling while matching the players' world checksums.
#[test]
fn watcher_catches_up_archive_fast_without_rate_limit_or_desync() {
    use crate::net::udp::{
        RelayWatchTicket, relay_peer_endpoint,
        test_support::{SecretKey, derive_packet_key},
    };
    use vera20k_relay_protocol::RelayError;
    use std::num::NonZeroU8;

    struct RemoveDir(std::path::PathBuf);
    impl Drop for RemoveDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let journal_dir = std::env::temp_dir().join(format!(
        "vera20k-watch-catchup-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&journal_dir);
    let _cleanup = RemoveDir(journal_dir.clone());

    let (mut worlds, rules, _actor, boundaries, mut relay) =
        sequenced_pair_with(0, Some(&journal_dir));
    let relay_address = relay.socket.local_addr().unwrap();

    // Start the 2-player match and advance a few frames so start agreement,
    // canonical frames, and real checksum samples are established on the relay.
    let mut now_ms = 16_000u64;
    for _ in 0..80 {
        now_ms += 16;
        service_pair(&mut worlds, &boundaries, now_ms);
        relay.pass(now_ms, |_| true);
        for (world, boundary) in worlds.iter_mut().zip(&boundaries) {
            production_frame(world, &rules, boundary);
        }
        if worlds.iter().all(|w| w.session().binary_frame() >= 18) {
            break;
        }
    }
    assert!(
        worlds.iter().all(|w| w.session().binary_frame() >= 18),
        "players should establish active frames before advancing archive"
    );
    let players_frame = worlds[0].session().binary_frame();
    let players_hash = worlds[0].state_hash();
    assert_eq!(worlds[1].session().binary_frame(), players_frame);
    assert_eq!(worlds[1].state_hash(), players_hash);

    // Advance the match by 1,200 seconds at 30 Hz (~36,000 canonical frames ->
    // ~36 full 4-PACK archive pages, exceeding both the 4,096-record hot ring
    // and the relay's 32/s archive-pull limit). Step in 4-second increments so
    // player 0 keeps the room alive and renews its ticket before expiry.
    let key = SecretKey::new([21; 32]);
    let mut renewal_count = 0u8;
    let mut renew_at_unix = 250u64;
    let target_end_ms = now_ms + 1_200_000;
    while now_ms < target_end_ms {
        now_ms += 4_000;
        let unix = 100 + (now_ms - 16_000) / 1000;
        if unix >= renew_at_unix {
            renewal_count = renewal_count.wrapping_add(1);
            let renewed = crate::net::udp::RelayTicket {
                room: [17; 16],
                player: [1; 16],
                source: 0,
                generation: 1,
                expires: unix + 250,
                nonce: [100u8.wrapping_add(renewal_count); 16],
            }
            .sign(&key)
            .unwrap();
            boundaries[0]
                .live
                .borrow_mut()
                .renew_relay(
                    relay_address,
                    &renewed,
                    *derive_packet_key(&key, &renewed).expose_for_https(),
                    [19; 32],
                )
                .unwrap();
            renew_at_unix = unix + 180;
            for _ in 0..10 {
                now_ms += 16;
                service_pair(&mut worlds, &boundaries, now_ms);
                relay.pass(now_ms, |_| true);
            }
        } else {
            service_pair(&mut worlds, &boundaries, now_ms);
            relay.pass(now_ms, |_| true);
        }
    }
    let join_ms = now_ms;
    let join_unix = 100 + (join_ms - 16_000) / 1000;

    // Build a watcher client on the same match using a real signed WatchTicket.
    let certificate = crate::net::udp::OrderingCertificate {
        room: [17; 16],
        sources_mask: 3,
        tick_hz: 30,
        expires: 86_500,
        pacing: Default::default(),
        ordered_alone: false,
    }
    .sign(&key)
    .unwrap();
    let watch_ticket = RelayWatchTicket {
        room: [17; 16],
        expires: join_unix + 250,
        nonce: [77; 16],
        watcher: [88; 16],
        delay_seconds: 0,
    }
    .sign(&key)
    .unwrap();
    let mut watch_wire = transport();
    watch_wire
        .enable_relay(
            relay_address,
            &watch_ticket,
            *derive_packet_key(&key, &watch_ticket).expose_for_https(),
            [19; 32],
        )
        .unwrap();
    watch_wire
        .set_ordering_certificate(certificate.to_vec())
        .unwrap();
    watch_wire
        .connections_mut()
        .add_peer(1, relay_peer_endpoint(1).unwrap())
        .unwrap();
    let (mut watcher_world, _, _) = stop_scene();
    watcher_world
        .session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Wol);
    watcher_world
        .network_command_queues()
        .install_timing(0, NonZeroU8::new(1).unwrap(), [0, 1]);
    watcher_world
        .network_command_queues()
        .configure_sequenced_clock(30);
    let world_hash = watcher_world.state_hash();
    let watch_agreement = StartupAgreement::new(
        [(0, 0), (1, 1)],
        [0, 1],
        73,
        10,
        30,
        NonZeroU32::new(1).unwrap(),
        world_hash,
        0,
        "",
        "",
    )
    .unwrap();
    let watch_clock = relay_clock(LiveCommandMode::Wol, &watch_wire, 2).unwrap();
    let mut watcher_live = LiveCommandSession::new(
        watch_agreement,
        watch_wire,
        0,
        73,
        NonZeroU32::new(1).unwrap(),
        LiveCommandMode::Wol,
        watch_clock,
    )
    .unwrap();
    assert!(watcher_live.watching(), "watch ticket must open watch session");

    // Step watcher handshake + archive catch-up in 16 ms ticks (same cadence
    // as real 16 ms wall buckets) and verify zero RelayError::RateLimited.
    let mut sim_ms = join_ms;
    let mut started_at_ms = None;
    let mut caught_up_at_ms = None;
    let mut rate_limited = 0u32;
    let mut target_seq = 0u64;

    for _ in 0..250 {
        sim_ms += 16;
        let unix = 100 + (sim_ms - 16_000) / 1000;
        watcher_live.service_transport((sim_ms >> 4) as u32);
        let datagrams = relay.received();
        relay.server.advance_clock(sim_ms, unix);
        let mut replies = Vec::new();
        for (from, bytes) in datagrams {
            match relay.server.process_at(relay_v4(from), &bytes, unix, sim_ms) {
                Ok(out) => replies.extend(out),
                Err(RelayError::RateLimited) => rate_limited += 1,
                Err(err) => panic!("unexpected relay error during watch catch-up: {err:?}"),
            }
        }
        for reply in replies {
            relay.socket.send_to(&reply.bytes, reply.endpoint).unwrap();
        }
        settle_loopback();
        watcher_live.service_transport((sim_ms >> 4) as u32);

        let session = watcher_live.sequenced.as_ref().unwrap();
        if session.started() && started_at_ms.is_none() {
            started_at_ms = Some(sim_ms);
            target_seq = session.remote_next_sequence_for_test();
        }
        if let Some(start) = started_at_ms
            && target_seq > 30_000
            && session.next_sequence_for_test() >= target_seq
        {
            caught_up_at_ms = Some(sim_ms - start);
            break;
        }
    }

    assert_eq!(
        rate_limited, 0,
        "reply-driven watch catch-up must never trigger relay RateLimited"
    );
    let session = watcher_live.sequenced.as_ref().unwrap();
    let elapsed_ms = caught_up_at_ms.unwrap_or_else(|| {
        panic!(
            "watcher did not pull full archive: started={started_at_ms:?} target_seq={target_seq} next_seq={} remote_seq={} ready={}",
            session.next_sequence_for_test(),
            session.remote_next_sequence_for_test(),
            watcher_live.transport.relay_ready(),
        )
    });
    assert!(
        target_seq >= 35_000,
        "archive should exceed 32 full 4-PACK pages (got {target_seq} records)"
    );
    // Fixed 100 ms (112 ms bucketed) polling across >= 35 pages needs >= 3,900 ms.
    // Reply-driven pulling capped at 24 pulls / 1,050 ms finishes in ~1,400 ms.
    assert!(
        elapsed_ms <= 2_000,
        "expected fast reply-driven archive pull <= 2,000 ms for {target_seq} records, took {elapsed_ms} ms"
    );

    // Actually simulate the watcher's world through the players' frames from
    // the pulled archive and verify exact state-hash parity (no desync).
    let watcher_boundary = Boundary::new(watcher_live);
    watcher_boundary.advance_clock((sim_ms >> 4) as u32);
    for _ in 0..=players_frame + 4 {
        production_frame(&mut watcher_world, &rules, &watcher_boundary);
        if watcher_world.session().binary_frame() >= players_frame {
            break;
        }
    }
    assert_eq!(
        watcher_world.session().binary_frame(),
        players_frame,
        "watcher should simulate through the pulled archive frames"
    );
    assert_eq!(
        watcher_world.state_hash(),
        players_hash,
        "watcher world state hash must match the players' world after archive catch-up"
    );
}

/// Two games whose players are on different relays: either player's speed and
/// pause reach both at one frame, whichever relay decides, and the two worlds
/// stay the same.
#[test]
fn games_on_two_linked_relays_change_speed_and_pause_together() {
    use crate::net::live_commands::MatchPauseChange;

    let (mut worlds, rules, _, boundaries, mut relays) = linked_pair();
    let mut committed = [const { std::collections::BTreeMap::new() }; 2];
    let mut now_ms = 16_000;
    let mut run = |worlds: &mut [Simulation; 2], limit: u32, done: &dyn Fn(&[u32; 2]) -> bool| {
        for _ in 0..limit {
            now_ms += 16;
            service_pair(worlds, &boundaries, now_ms);
            relays.pass(now_ms);
            for (side, (world, boundary)) in worlds.iter_mut().zip(&boundaries).enumerate() {
                boundary
                    .live
                    .borrow_mut()
                    .service_transport((now_ms >> 4) as u32);
                for _ in 0..4 {
                    // The app's own rule for when a frame may run.
                    let frame = world.session().binary_frame();
                    if !world.pending_network_wait()
                        && frame != 0
                        && frame > boundary.live.borrow().committed_frontier()
                        || !production_frame(world, &rules, boundary)
                            .tick
                            .frame_committed
                    {
                        break;
                    }
                    committed[side].insert(world.session().binary_frame(), world.state_hash());
                }
                assert!(world.pending_network_interruption().is_none());
            }
            if done(
                &worlds
                    .each_ref()
                    .map(|world| world.session().binary_frame()),
            ) {
                return true;
            }
        }
        false
    };
    let speeds = || {
        let speed = |boundary: &Boundary| boundary.live.borrow().match_speed().unwrap();
        [speed(&boundaries[0]), speed(&boundaries[1])]
    };
    let pauses = || {
        let pause = |boundary: &Boundary| boundary.live.borrow().multiplayer_pause().unwrap();
        [pause(&boundaries[0]), pause(&boundaries[1])]
    };
    assert!(
        run(&mut worlds, 400, &|frames| frames
            .iter()
            .all(|&frame| frame >= 12)
            && speeds().iter().all(|speed| speed.available)
            && pauses().iter().all(|pause| pause.available)),
        "both games are offered the speed and the pause"
    );

    // Each player in turn: the second is on the relay that only asks.
    for (player, rate) in [(1, 20), (0, 15)] {
        let mut live = boundaries[player].live.borrow_mut();
        assert!(live.request_match_speed(rate));
        drop(live);
        assert!(
            run(&mut worlds, 100, &|_| speeds()
                .iter()
                .all(|speed| speed.frames_per_second == rate)),
            "both games run at player {player}'s speed"
        );
    }

    // The second player pauses and the first resumes.
    let mut live = boundaries[1].live.borrow_mut();
    assert!(live.request_multiplayer_pause(true));
    drop(live);
    assert!(
        run(&mut worlds, 200, &|_| pauses()
            .iter()
            .all(|pause| pause.paused && !pause.pending)),
        "both games pause"
    );
    run(&mut worlds, 60, &|_| false);
    let stopped = pauses();
    assert_eq!(stopped[0], stopped[1]);
    assert_eq!(stopped[0].epoch, 1);
    for world in &worlds {
        assert_eq!(world.session().binary_frame(), stopped[0].frame + 1);
    }
    assert_eq!(worlds[0].state_hash(), worlds[1].state_hash());

    let mut live = boundaries[0].live.borrow_mut();
    assert!(live.request_multiplayer_pause(false));
    drop(live);
    let after = stopped[0].frame + 20;
    assert!(
        run(&mut worlds, 300, &|frames| frames
            .iter()
            .all(|&frame| frame > after)),
        "both games go on"
    );
    for pause in pauses() {
        assert!(!pause.paused && !pause.pending);
        assert_eq!(pause.epoch, 2);
    }
    // Each player is told what the other did.
    for (player, paused) in [(0, true), (1, false)] {
        assert_eq!(
            boundaries[player].live.borrow_mut().take_pause_changes(),
            [MatchPauseChange {
                house: 1 - player as i8,
                paused
            }]
        );
    }
    let compared = committed[0]
        .iter()
        .filter(|(frame, hash)| {
            let other = committed[1].get(frame);
            assert!(other.is_none_or(|other| other == *hash), "frame {frame}");
            other.is_some()
        })
        .count();
    assert!(compared > 40, "{compared} frames compared");
}
