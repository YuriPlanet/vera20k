use super::*;
use crate::app::match_runtime::session::{MatchSession, NetworkReturnContext};
use crate::sim::{house_state::HouseState, world::Simulation};

pub(super) fn service() -> LanService {
    let mut service = LanService::open_on(
        UdpBindConfig {
            primary: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            alternate: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        },
        &[],
        "test-build".into(),
    )
    .unwrap();
    service.setup_scope = Some(SessionScope {
        epoch: [7; 16],
        revision: 7,
    });
    service
}

fn launch() -> crate::skirmish_launch::SkirmishLaunchSession {
    let profile: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
        serde_json::from_value(profile["launch"].clone()).unwrap();
    launch.opponents.clear();
    launch.ai_player_count = 0;
    launch.humans[0].name = "Host".into();
    let mut guest = launch.local_player().clone();
    guest.name = "Guest".into();
    guest.raw_slot_index = Some(1);
    guest.slot.color_index = 2;
    guest.slot.start_position = crate::skirmish_launch::LaunchStartPosition::Position(2);
    launch.humans.push(guest);
    launch
}

pub(super) fn session(host: bool, remote: SocketAddr) -> MatchSession {
    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::LanLobby);
    let mut launch = launch();
    launch.local_player_index = usize::from(!host);
    session
        .accept_network_setup(launch, host, None, false)
        .unwrap();
    session
        .bind_network_endpoint(if host { "Guest" } else { "Host" }, remote)
        .unwrap();
    session
}

fn global_capacity(service: &mut LanService, slots: usize) {
    *service.transport.as_mut().unwrap().global_mut() = crate::net::global::GlobalChannel::new(
        crate::net::global::GlobalConfig {
            send_capacity: slots,
            ..Default::default()
        },
        LOBBY_RETRY_TIMING,
    );
}

/// Another player sees a room's line as gamemd draws it, `[name] text` in
/// the fixed `0x0000F0F0` whatever colour its sender plays, and the
/// sender's own broadcast copy shows nothing, a name the wire narrows too.
#[test]
fn chat_reaches_others_in_the_fixed_colour_and_skips_its_own_copy() {
    let text: Vec<u16> = "hi".encode_utf16().collect();
    let message = chat_packet("Guest", "Host's game", &text).unwrap();
    let chat = message.in_game_chat_fields().unwrap();
    assert_eq!(
        chat_line("Host", &message, &chat),
        Some(crate::ui::lan_shell::LanChatLine {
            text: "[Guest] hi".encode_utf16().collect(),
            color: 0x0000_F0F0,
        })
    );
    assert_eq!(chat_line("guest", &message, &chat), None);
    let own = chat_packet("玩家", "", &text).unwrap();
    assert_eq!(
        chat_line("玩家", &own, &own.in_game_chat_fields().unwrap()),
        None
    );
}

#[test]
fn an_ipv6_guest_queries_missing_players_without_broadcast_discovery() {
    let local = SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, 0));
    if std::net::UdpSocket::bind(local).is_err() {
        eprintln!("skipping guest query test because IPv6 loopback is unavailable");
        return;
    }
    let open = || {
        LanService::open_on(
            UdpBindConfig {
                primary: local,
                alternate: local,
            },
            &[],
            "test-build".into(),
        )
        .unwrap()
    };
    let mut guest = open();
    let mut other = open();
    let host = open();
    let address =
        |service: &LanService| service.transport.as_ref().unwrap().primary_addr().unwrap();
    let mut session = session(false, address(&host));
    let scope = SessionScope {
        epoch: [1; 16],
        revision: 1,
    };
    guest.accept_join_confirmed(scope, address(&host), "Host".into());
    let proof = PeerAdmission {
        join_nonce: [2; 16],
        admission_nonce: [3; 16],
    };
    guest.replace_peer_admissions([
        (address(&host), "Host".into(), proof),
        (address(&guest), "Guest".into(), proof),
        (address(&other), "Other".into(), proof),
    ]);
    announce(
        Some(&mut guest),
        None,
        &session,
        || unreachable!(),
        true,
        true,
        1,
    );
    let transport = guest.transport.as_mut().unwrap();
    let now = transport.global().retry_delta() + 1;
    let sent = transport.service(now);
    // One host keepalive and one query to the missing guest.
    assert_eq!(sent.sent_datagrams, 2, "{sent:?}");
    crate::net::udp::test_support::settle_loopback();
    other.transport.as_mut().unwrap().service(now);
    let packet = other
        .pop_global_received()
        .expect("guest received the query");
    assert_eq!(packet.source, address(&guest));
    let query = LanMessage::decode(&packet.payload).unwrap();
    assert_eq!(query.kind(), LanMessageKind::GameQuery);
    assert_eq!(query.name(), "Host");

    let mut player = session.network_setup().unwrap().humans[0].clone();
    player.name = "Other".into();
    player.raw_slot_index = Some(2);
    session.add_network_participant(player).unwrap();
    session
        .bind_network_endpoint("Other", address(&other))
        .unwrap();
    announce(
        Some(&mut guest),
        None,
        &session,
        || unreachable!(),
        true,
        true,
        40,
    );
    let sent = guest.transport.as_mut().unwrap().service(now + 40);
    assert_eq!(
        sent.sent_datagrams, 0,
        "already seated players need no query"
    );
}

#[test]
fn identical_host_snapshots_do_not_renew_the_lease_and_host_loss_retires_setup() {
    let mut guest = service();
    let host_address = SocketAddr::from((Ipv4Addr::LOCALHOST, 30123));
    let remote_address = SocketAddr::from((Ipv4Addr::LOCALHOST, 30124));
    let mut session = session(false, host_address);
    let mut other = session.network_setup().unwrap().humans[0].clone();
    other.name = "Other".into();
    other.raw_slot_index = Some(2);
    session.add_network_participant(other).unwrap();
    session
        .bind_network_endpoint("Other", remote_address)
        .unwrap();
    guest.admitted_host = Some(("Host".into(), host_address));
    guest.join_nonce = Some([11; 16]);
    guest.admission_nonce = Some([12; 16]);
    let identity = PeerAdmission {
        join_nonce: [0; 16],
        admission_nonce: [0; 16],
    };
    guest.replace_peer_admissions([
        (host_address, "Host".into(), identity),
        (remote_address, "Other".into(), identity),
    ]);
    let now = u32::MAX - 20;
    assert_eq!(guest.expired_setup_peer(&session, now), None);
    // A full current options snapshot may repeat during map download; it
    // cannot pretend the host sent a fresh authenticated presence probe.
    guest.replace_peer_admissions([
        (host_address, "Host".into(), identity),
        (remote_address, "Other".into(), identity),
    ]);
    assert_eq!(
        guest.expired_setup_peer(&session, now.wrapping_add(SETUP_PEER_LEASE - 1)),
        None
    );
    assert_eq!(
        guest.expired_setup_peer(&session, now.wrapping_add(SETUP_PEER_LEASE)),
        Some((0, host_address))
    );
    guest
        .pending_setup
        .push_back((b"old map request".to_vec(), direct(host_address)));
    assert!(guest.send(b"old options", direct(host_address), true));
    assert!(guest.retire_setup_peer(host_address));
    assert_eq!(guest.setup_scope(), None);
    assert!(guest.received_options.is_none());
    assert!(guest.admitted_host.is_none());
    assert!(guest.peer_admissions.is_empty());
    assert_eq!(guest.queued_setup_count(), 0);
    assert!(guest.queue_go(&LanMessage::go(2), &[]).is_err());
    assert_eq!(
        session.return_to_network_lobby(),
        Some(NetworkReturnContext::LanLobby)
    );
    assert!(session.network_setup().is_none());
    // A normal retry starts with no prior deadline/sequence ownership.
    guest.setup_scope = Some(SessionScope {
        epoch: [8; 16],
        revision: 1,
    });
    guest.admitted_host = Some(("Host".into(), host_address));
    guest.replace_peer_admissions([(host_address, "Host".into(), identity)]);
    let session = self::session(false, host_address);
    assert_eq!(
        guest.expired_setup_peer(&session, now.wrapping_add(SETUP_PEER_LEASE)),
        None
    );
}

#[test]
fn go_recipient_admission_is_atomic_when_global_capacity_is_insufficient() {
    let mut host = service();
    host.setup_scope = Some(SessionScope {
        epoch: [7; 16],
        revision: 7,
    });
    global_capacity(&mut host, 1);
    let destinations = [
        direct(SocketAddr::from((Ipv4Addr::LOCALHOST, 30123))),
        direct(SocketAddr::from((Ipv4Addr::LOCALHOST, 30125))),
    ];
    assert!(!host.queue_go(&LanMessage::go(10), &destinations).unwrap());
    assert_eq!(host.queued_setup_count(), 0);
    assert_eq!(
        host.transport
            .as_ref()
            .unwrap()
            .global()
            .next_send_sequence(),
        0
    );
    global_capacity(&mut host, 2);
    assert!(host.queue_go(&LanMessage::go(10), &destinations).unwrap());
    assert!(host.pending_setup.is_empty());
    assert_eq!(host.queued_setup_count(), 2);
}

#[test]
fn lan_start_timing_survives_setup_back_and_resets_on_fresh_visit() {
    let mut service = service();
    service.apply_start_timing(false, true);
    let timing = service.transport.as_ref().unwrap().retry_timing();
    assert_eq!((timing.retry_delta, timing.timeout), (20, 160));
    let destination = direct(SocketAddr::from((Ipv4Addr::LOCALHOST, 30123)));
    assert!(service.send(b"pending after GO", destination, true));
    // A fresh BB visit explicitly restores lobby settings for both
    // channels; returning through Setup Back does not reset them.
    service.clear_setup();
    assert_eq!(service.transport.as_ref().unwrap().retry_timing(), timing);
    let mut global = service.transport.as_mut().unwrap().global_mut();
    // Guest5DD9FD leaves primary-global at60/-1/600, separately from
    // the private20/-1/160 above. Back must preserve that timing too.
    global.service(21, &mut |_, _| panic!("private timing leaked into global"));
    let mut sends = 0;
    global.service(61, &mut |_, _| sends += 1);
    assert_eq!(sends, 1);
    drop(global);
    service.restart_visit();
    assert_eq!(
        service.transport.as_ref().unwrap().retry_timing(),
        LOBBY_RETRY_TIMING
    );
    assert!(service.send(b"fresh visit", destination, true));
    let mut sends = 0;
    service
        .transport
        .as_mut()
        .unwrap()
        .global_mut()
        .service(LOBBY_RETRY_TIMING.retry_delta + 1, &mut |_, _| sends += 1);
    assert_eq!(sends, 1);
}

#[test]
fn lan_start_timing_reads_primary_global_history_not_the_private_maximum() {
    use crate::net::reliable::Delivery;

    let mut service = service();
    let transport = service.transport.as_mut().unwrap();
    let local = transport.primary_addr().unwrap();
    let remote = SocketAddr::from((Ipv4Addr::LOCALHOST, 30123));
    let mut connections = transport.connections_mut();
    connections.add_peer(7, remote).unwrap();
    assert!(connections.send_to(7, b"prior private traffic", Delivery::Reliable));
    let mut sent = Vec::new();
    connections.service(31, &mut |_, bytes| sent.push(bytes.to_vec()));
    assert_eq!(sent.len(), 1);

    let mut peer = LanConnections::new(LanConnectionConfig::default(), LOBBY_RETRY_TIMING);
    peer.add_peer(0, local).unwrap();
    let mut acks = Vec::new();
    peer.receive(local, &sent[0], &mut |_, bytes| acks.push(bytes.to_vec()))
        .unwrap();
    connections
        .receive(remote, &acks[0], &mut |_, _| {})
        .unwrap();
    connections.service(131, &mut |_, _| {});
    assert_eq!(connections.mean_response_time(7), Some(100));
    drop(connections);
    assert_eq!(transport.global().mean_response_time(), 0);
    assert_eq!(transport.response_time(), 100);

    // The native GO callers use5424C0, not the aggregate542450 getter
    // used by Wait_For_Players. A slower private channel is irrelevant.
    service.apply_start_timing(true, false);
    assert_eq!(
        service.transport.as_ref().unwrap().retry_timing(),
        RetryTiming {
            retry_delta: 30,
            max_retries: u32::MAX,
            timeout: 600,
        }
    );
    service.apply_start_timing(false, true);
    assert_eq!(
        service.transport.as_ref().unwrap().retry_timing(),
        RetryTiming {
            retry_delta: 20,
            max_retries: u32::MAX,
            timeout: 160,
        }
    );
}

#[test]
fn setup_back_ends_admission_but_only_a_fresh_visit_resets_transport_history() {
    let mut service = LanService::open_on(
        UdpBindConfig {
            primary: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            alternate: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        },
        &[],
        "test-build".into(),
    )
    .unwrap();
    let host = SocketAddr::from((Ipv4Addr::LOCALHOST, 32100));
    let address = service.transport.as_ref().unwrap().primary_addr().unwrap();
    service.admitted_host = Some(("old host".into(), host));
    service.pending_host = Some(host);
    service.selected_game = Some(endpoint_id(host));
    service
        .deferred_setup
        .push_back(crate::app::match_protocol::network_setup::NetworkSetupRequest::RequestAcceptance);
    assert!(service.send(b"old options", direct(host), true));

    service.clear_setup();
    assert!(service.admitted_host.is_none());
    assert!(service.pending_host.is_none());
    assert!(service.selected_game.is_none());
    assert!(service.deferred_setup.is_empty());
    assert_eq!(
        service
            .transport
            .as_ref()
            .unwrap()
            .global()
            .queued_send_count(),
        1
    );

    service.restart_visit();
    let transport = service.transport.as_ref().unwrap();
    assert_eq!(transport.global().queued_send_count(), 0);
    assert_eq!(transport.primary_addr().unwrap(), address);
    assert!(transport.connections().peers().next().is_none());
}

#[test]
fn gameplay_binding_uses_source_order_and_constructed_house_ids() {
    let profile: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/map_observation.command-bar.example.json",
    ))
    .unwrap();
    let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
        serde_json::from_value(profile["launch"].clone()).unwrap();
    launch.opponents.clear();
    launch.ai_player_count = 0;
    let mut guest = launch.local_player().clone();
    guest.name = "Guest".to_owned();
    guest.raw_slot_index = Some(1);
    guest.slot.color_index = 2;
    guest.slot.start_position = crate::skirmish_launch::LaunchStartPosition::Auto;
    launch.humans.push(guest);
    launch.local_player_index = 1;
    let host_name = launch.humans[0].name.clone();
    let mut session = MatchSession::default();
    session.enter_network(NetworkReturnContext::LanLobby);
    session
        .accept_network_setup(launch, false, None, false)
        .unwrap();
    session.set_network_start_seed(19).unwrap();
    let mut sim = Simulation::new();
    for (house, source) in [1, 0].into_iter().enumerate() {
        let owner = sim.intern(&session.network_source_owner(source).unwrap());
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, house as u8, None, true, 0, 10));
    }
    // Gameplay requires a frozen start and admitted endpoints. Rejection
    // does not take or mutate any sockets.
    assert!(gameplay_connections(&session, &sim, LOBBY_RETRY_TIMING).is_err());
    let host = SocketAddr::from((Ipv4Addr::LOCALHOST, 30123));
    session.bind_network_endpoint(&host_name, host).unwrap();
    session.prepare_network_timing(2, || 0).unwrap();
    session.freeze_network_start(19, None).unwrap();
    let (local_house, seed, connections) =
        gameplay_connections(&session, &sim, LOBBY_RETRY_TIMING).unwrap();
    assert_eq!((local_house, seed), (0, 19));
    assert_eq!(connections.peers().collect::<Vec<_>>(), vec![(1, host)]);
    assert_eq!(session.network_endpoint(0), Some(host));
}

#[test]
fn horizon_subnet_broadcast_derives_directed_broadcast_from_c_buffers() {
    assert_eq!(
        subnet_broadcast_from_c_quads(b"192.168.1.42\0xxx", b"255.255.255.0\0"),
        Some(Ipv4Addr::new(192, 168, 1, 255))
    );
    assert_eq!(
        subnet_broadcast_from_c_quads(b"10.12.34.56\0", b"255.255.0.0\0"),
        Some(Ipv4Addr::new(10, 12, 255, 255))
    );
    assert_eq!(
        subnet_broadcast_from_c_quads(b"192.168.1.42\0", b"0.0.0.0\0"),
        None
    );
    assert_eq!(
        subnet_broadcast_from_c_quads(b"\0", b"255.255.255.0\0"),
        None
    );
}

#[test]
fn horizon_invalid_profile_falls_back_to_limited_broadcast() {
    for (ip, mask) in [
        ("0.0.0.0", "255.255.255.0"),
        ("10.1.2.3", "255.0.255.0"),
        ("10.1.2.3", "255.255.255.254"),
        ("10.1.2.3", "255.255.255.255"),
        ("10.1.2.0", "255.255.255.0"),
        ("10.1.2.255", "255.255.255.0"),
        ("127.0.0.1", "255.0.0.0"),
        ("224.1.2.3", "255.255.0.0"),
    ] {
        assert_eq!(subnet_broadcast_from_c_quads(ip.as_bytes(), mask.as_bytes()), None);
    }
    assert_eq!(
        subnet_broadcast_from_c_quads(b"10.1.2.1\0\xff", b"255.255.255.252\0"),
        Some(Ipv4Addr::new(10, 1, 2, 3))
    );
}
