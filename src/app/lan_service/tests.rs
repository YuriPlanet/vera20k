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

#[test]
fn virtual_net_guest_queries_missing_host_and_uses_unicast_loading_progress() {
    let host_vip = SocketAddr::from((Ipv4Addr::new(10, 200, 0, 1), DEFAULT_LAN_PORT));
    let mut guest = LanService::open_on(
        UdpBindConfig {
            primary: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            alternate: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        },
        &[],
        "test-build".into(),
    )
    .unwrap();
    let (out_tx, out_rx) = std::sync::mpsc::sync_channel(64);
    let (_in_tx, in_rx) = std::sync::mpsc::sync_channel(64);
    guest
        .transport
        .as_mut()
        .unwrap()
        .attach_virtual_bridge(std::sync::Arc::new(
            crate::net::udp::VirtualTransportBridge {
                outbound: out_tx,
                inbound: std::sync::Mutex::new(in_rx),
            },
        ));

    // Fresh guest session right after JoinAccepted: only local guest is seated;
    // host is admitted in `peer_admissions` (`10.200.0.1:1234`) but not yet in `session.humans`.
    let mut guest_session = MatchSession::default();
    guest_session.enter_network(NetworkReturnContext::LanLobby);
    let mut local_only = launch();
    local_only.humans.retain(|h| h.name == "Guest");
    local_only.local_player_index = 0;
    guest_session
        .accept_network_setup(local_only, false, None, false)
        .unwrap();

    let scope = SessionScope {
        epoch: [9; 16],
        revision: 1,
    };
    guest.accept_join_confirmed(scope, host_vip, "Host".into());
    assert!(
        !guest.setup_roster_complete(&guest_session),
        "roster is incomplete until host ParticipantDetails arrives"
    );

    // Trigger setup_room::announce with empty broadcast targets: must unicast GameQuery to 10.200.0.1:1234!
    announce(
        Some(&mut guest),
        None,
        &guest_session,
        || unreachable!(),
        true,
        true,
        1,
    );
    let now = guest.transport.as_ref().unwrap().global().retry_delta() + 1;
    let _ = guest.transport.as_mut().unwrap().service(now);

    let mut saw_game_query = false;
    while let Ok(pkt) = out_rx.try_recv() {
        if pkt.peer == Ipv4Addr::new(10, 200, 0, 1) && pkt.dst_port == DEFAULT_LAN_PORT {
            // Strip 4-byte checksum + 16-byte global header if present, or scan for GameQuery kind (0x17) / "Host"
            if pkt.payload.windows(4).any(|w| w == b"Host") {
                saw_game_query = true;
            }
        }
    }
    assert!(
        saw_game_query,
        "virtual-net guest must unicast GameQuery to 10.200.0.1:1234"
    );

    // Verify interim loading progress (50%) uses unicast direct(10.200.0.1:1234), NOT BROADCAST.
    let mut full_session = session(false, host_vip);
    full_session.prepare_network_timing(2, || 0).unwrap();
    full_session.freeze_network_start(19, None).unwrap();
    let reports = |service: &LanService, percent| {
        let packets = loading::progress_packets(
            &full_session, Some(scope), percent, service.has_virtual_bridge(),
        ).unwrap();
        assert_eq!(packets.len(), 1);
        packets[0].1
    };
    assert_eq!(reports(&guest, 50), direct(host_vip));
    guest.transport.as_mut().unwrap().detach_virtual_bridge();
    assert_eq!(reports(&guest, 50), GlobalDestination::BROADCAST);
    assert_eq!(reports(&guest, 100), direct(host_vip));
}

#[test]
fn a_private_lan_subnet_is_ordinary_ipv4_without_a_network_mod() {
    let lan = SocketAddr::from((Ipv4Addr::new(192, 168, 1, 10), DEFAULT_LAN_PORT));
    let private = SocketAddr::from((Ipv4Addr::new(10, 200, 0, 1), DEFAULT_LAN_PORT));
    let service = service();
    assert!(service.same_lan_route(lan, private));
    assert!(service.same_lan_route(private, lan));
}

#[test]
fn same_lan_route_rejects_mixed_lan_and_virtual_ipv4() {
    let lan_a = SocketAddr::from((Ipv4Addr::new(192, 168, 1, 10), DEFAULT_LAN_PORT));
    let lan_b = SocketAddr::from((Ipv4Addr::new(192, 168, 1, 20), DEFAULT_LAN_PORT));
    let vip_a = SocketAddr::from((Ipv4Addr::new(10, 200, 0, 1), DEFAULT_LAN_PORT));
    let vip_b = SocketAddr::from((Ipv4Addr::new(10, 200, 0, 2), DEFAULT_LAN_PORT));
    let mut service = service();
    let (outbound, _out) = std::sync::mpsc::sync_channel(1);
    let (_in, inbound) = std::sync::mpsc::sync_channel(1);
    service.transport.as_mut().unwrap().attach_virtual_bridge(std::sync::Arc::new(
        crate::net::udp::VirtualTransportBridge {
            outbound,
            inbound: std::sync::Mutex::new(inbound),
        },
    ));
    assert!(service.same_lan_route(lan_a, lan_b));
    assert!(service.same_lan_route(vip_a, vip_b));
    assert!(!service.same_lan_route(lan_a, vip_a));
    assert!(!service.same_lan_route(vip_b, lan_b));
    service.transport.as_mut().unwrap().detach_virtual_bridge();
    assert!(service.same_lan_route(lan_a, vip_a));
}

#[test]
fn failed_transport_load_never_falls_back_to_local_lan_ip() {
    let mut service = service();
    let decl = crate::assets::mod_definition::NetTransportDecl {
        module: "net.wasm".into(),
        name: "OverlayNet".into(),
        address_prefix: Some("ov".into()),
    };
    service.note_transport_load_error(decl, "corrupt module\x07\nline2".into());
    assert!(service.has_net_transport());
    assert_eq!(
        service.lan_share_address(),
        None,
        "must never fall back to local LAN IP when a NetTransport is declared"
    );
    let status = service.transport_status_message().unwrap();
    assert!(status.contains("OverlayNet error: corrupt module"));
    assert!(!status.chars().any(char::is_control));
}

#[test]
#[ignore = "live two-peer LanService E2E over Mods/tailcat/net.wasm"]
fn live_two_peer_lan_service_over_tailcat_e2e() {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    let wasm_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Mods/tailcat/net.wasm");
    let Ok(wasm_bytes) = std::fs::read(&wasm_path) else {
        eprintln!(
            "skipping live Tailcat E2E test: {} not present",
            wasm_path.display()
        );
        return;
    };
    let decl = crate::assets::mod_definition::NetTransportDecl {
        module: "net.wasm".into(),
        name: "Tailcat".into(),
        address_prefix: Some("tc".into()),
    };

    let open = || {
        LanService::open_on(
            UdpBindConfig {
                primary: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
                alternate: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            },
            &[],
            "test-build".into(),
        )
        .unwrap()
    };

    // 1. Host starts Tailcat and publishes share address + ready notice.
    let mut host = open();
    host.start_io_pump().unwrap();
    host.attach_net_transport(decl.clone(), wasm_bytes.clone())
        .unwrap();
    host.net_transport
        .as_ref()
        .unwrap()
        .handle
        .start_host(DEFAULT_LAN_PORT, crate::net::udp::DEFAULT_ALTERNATE_PORT)
        .unwrap();

    let t0 = Instant::now();
    let share_addr = loop {
        host.poll_transport_status();
        if let Some(addr) = host.lan_share_address() {
            break addr;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "host failed to publish share address; status={:?}",
            host.transport_status_message()
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    let ready_notice = host
        .take_transport_notice()
        .expect("host must queue stream-safe Tailcat ready notice");
    assert!(
        ready_notice.contains("Tailcat is ready") && !ready_notice.contains(&share_addr),
        "ready notice must be stream-safe: {ready_notice:?}"
    );
    eprintln!(
        "[e2e] 1. host ready in {:?} ({} bytes), notice={ready_notice:?}",
        t0.elapsed(),
        share_addr.len()
    );

    // 2. Client connects via Tailcat -> 10.200.0.1:1234.
    let mut client = open();
    client.start_io_pump().unwrap();
    client.attach_net_transport(decl, wasm_bytes).unwrap();
    let connect_rx = client.connect_transport(share_addr).unwrap();
    let host_vip = connect_rx
        .recv_timeout(Duration::from_secs(30))
        .unwrap()
        .unwrap();
    let host_endpoint = SocketAddr::from((host_vip, DEFAULT_LAN_PORT));
    assert_eq!(host_endpoint, SocketAddr::from((Ipv4Addr::new(10, 200, 0, 1), 1234)));
    eprintln!("[e2e] 2. client mapped host -> {host_endpoint}");

    let start = Instant::now();
    let tick = || -> u32 { (start.elapsed().as_millis() / 16).max(1) as u32 };
    let pump_both = |host: &mut LanService, client: &mut LanService, now: u32| {
        if let Some(t) = host.transport.as_mut() {
            let _ = t.service(now);
        }
        if let Some(t) = client.transport.as_mut() {
            let _ = t.service(now);
        }
    };

    // 3. Real JoinRequest -> JoinAccepted -> accept_join_confirmed.
    let scope = SessionScope {
        epoch: [42; 16],
        revision: 1,
    };
    host.setup_scope = Some(scope);
    let compat = crate::net::lan_messages::LanCompatibility {
        field_0x43: 1,
        field_0x47: 2,
        field_0x4b: 3,
        field_0x4f: 4,
    };
    client
        .queue_join_request(
            "Guest",
            host_endpoint,
            crate::net::lan_messages::LanJoinRequest {
                country: 0,
                color: 1,
                version: crate::net::lan_messages::LanVersionInterval::RETAIL,
                compatibility: compat,
                observer_request: 0,
            },
        )
        .unwrap();

    let wait_join = Instant::now();
    let (client_endpoint, join_nonce) = loop {
        let now = tick();
        pump_both(&mut host, &mut client, now);
        if let Some(msg) = host.pop_global_received() {
            let decoded = LanMessage::decode(&msg.payload).unwrap();
            if decoded.kind() == LanMessageKind::JoinRequest {
                let proof = decoded.session_proof().unwrap().unwrap();
                eprintln!(
                    "[e2e] 3. host got JoinRequest from {} in {:?}",
                    msg.source,
                    wait_join.elapsed()
                );
                break (msg.source, proof.join_nonce);
            }
        }
        assert!(
            wait_join.elapsed() < Duration::from_secs(30),
            "timed out waiting for JoinRequest at host"
        );
        std::thread::sleep(Duration::from_millis(5));
    };

    // Host builds its session & admits guest; client enters setup with ONLY local player seated.
    let mut host_session = session(true, client_endpoint);
    host_session.set_network_start_seed(19).unwrap();
    host_session
        .accept_network_map_metadata(
            crate::app::match_runtime::session::NetworkMapMetadata {
                display_name: "Bay of Pigs".into(),
                player_capacity: 8,
                official: true,
                byte_length: 12345,
                digest: "0123456789abcdef0123456789abcdef".into(),
                source_sha256: String::new(),
                effective_digest: String::new(),
            },
            None,
            true,
        )
        .unwrap();
    let guest_proof = PeerAdmission {
        join_nonce,
        admission_nonce: [7; 16],
    };
    host.replace_peer_admissions([(client_endpoint, "Guest".into(), guest_proof)]);

    let mut client_session = MatchSession::default();
    client_session.enter_network(NetworkReturnContext::LanLobby);
    let mut local_only = launch();
    local_only.humans.retain(|h| h.name == "Guest");
    local_only.local_player_index = 0;
    client_session
        .accept_network_setup(local_only, false, None, false)
        .unwrap();

    client.join_nonce = Some(join_nonce);
    client.admission_nonce = Some([7; 16]);
    client.accept_join_confirmed(scope, host_endpoint, "Host".into());
    client.replace_peer_admissions([
        (
            host_endpoint,
            "Host".into(),
            PeerAdmission {
                join_nonce: [0; 16],
                admission_nonce: [0; 16],
            },
        ),
        (client_endpoint, "Guest".into(), guest_proof),
    ]);
    client.set_received_options(options::ReceivedOptions {
        scope,
        envelope: options::ExtendedOptions {
            host_inis: None,
            agreement: crate::app::shell_network_setup::agreement::MultiplayerAgreement {
                version: "test-build".into(),
                rules_digest: "0".repeat(64),
            },
            current_speed: 3,
            game_speed: 3,
            admissions: Vec::new(),
            body: options::TaggedOptionsBody::Stock {
                random_map: None,
                room: options::projected_room(&host_session, 1).unwrap(),
            },
            auto_ready: None,
            host_mod_order: None,
        },
    });
    assert!(
        !client.setup_roster_complete(&client_session),
        "guest roster must start incomplete before GameQuery -> ParticipantDetails"
    );

    // 4. Client runs setup_room::announce() -> unicasts GameQuery to 10.200.0.1:1234!
    //    Host receives GameQuery and replies ParticipantDetails -> Client seats Host and completes roster!
    let wait_roster = Instant::now();
    let mut host_replied_details = false;
    while !client.setup_roster_complete(&client_session) {
        let now = tick();
        announce(
            Some(&mut client),
            None,
            &client_session,
            || unreachable!(),
            true,
            true,
            now,
        );
        pump_both(&mut host, &mut client, now);
        while let Some(msg) = host.pop_global_received() {
            if let Ok(decoded) = LanMessage::decode(&msg.payload)
                && matches!(decoded.payload(), LanPayload::GameQuery)
            {
                let fields = crate::net::lan_messages::LanParticipantDetails {
                    country: 0,
                    color: 0,
                    game_name_hash: crate::net::lan_messages::game_name_hash("Host"),
                    field_0x53: 0,
                    field_0x57: 0,
                };
                let proof = host.control_proof().unwrap();
                let reply = LanMessage::participant("Host", &[], fields)
                    .unwrap()
                    .with_session_proof(&proof)
                    .unwrap();
                assert!(host.send(reply.as_bytes(), direct(msg.source), true));
                host_replied_details = true;
            }
        }
        while let Some(msg) = client.pop_global_received() {
            if let Ok(decoded) = LanMessage::decode(&msg.payload)
                && matches!(decoded.payload(), LanPayload::ParticipantDetails(_))
            {
                let proof = decoded.session_proof().unwrap().unwrap();
                assert!(
                    client.accepts_participant(false, msg.source, &decoded.name(), &proof),
                    "client must accept Host ParticipantDetails from {}",
                    msg.source
                );
                let mut full = launch();
                full.local_player_index = 1;
                client_session
                    .accept_network_setup(full, false, None, false)
                    .unwrap();
                client_session
                    .bind_network_endpoint("Host", msg.source)
                    .unwrap();
            }
        }
        assert!(
            wait_roster.elapsed() < Duration::from_secs(15),
            "timed out completing guest roster via GameQuery (host_replied_details={host_replied_details})"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!(
        "[e2e] 4. guest discovered Host via unicast GameQuery -> ParticipantDetails in {:?}; setup_roster_complete=true",
        wait_roster.elapsed()
    );

    // 5. Bidirectional Chat using the EXACT remote_sources(session) destinations!
    let client_remotes: Vec<SocketAddr> = remote_sources(&client_session)
        .into_iter()
        .filter_map(|s| client_session.network_endpoint(s))
        .collect();
    let host_remotes: Vec<SocketAddr> = remote_sources(&host_session)
        .into_iter()
        .filter_map(|s| host_session.network_endpoint(s))
        .collect();
    assert_eq!(client_remotes, vec![host_endpoint]);
    assert_eq!(host_remotes, vec![client_endpoint]);

    let host_chat = chat_packet("Host", "Host", &"hello from host".encode_utf16().collect::<Vec<_>>()).unwrap();
    let client_chat = chat_packet("Guest", "Host", &"hello from client".encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(host.send(host_chat.as_bytes(), direct(host_remotes[0]), true));
    assert!(client.send(client_chat.as_bytes(), direct(client_remotes[0]), true));

    // Also send Guest K1 (MapStatus(1)) and A1 (Ready(true)) with session proof!
    let k1 = short_options(Some(&client), &client_session, "Guest", "K1")
        .unwrap()
        .with_session_proof(&client.control_proof().unwrap())
        .unwrap();
    let a1 = short_options(Some(&client), &client_session, "Guest", "A1")
        .unwrap()
        .with_session_proof(&client.control_proof().unwrap())
        .unwrap();
    assert!(client.send(k1.as_bytes(), direct(client_remotes[0]), true));
    assert!(client.send(a1.as_bytes(), direct(client_remotes[0]), true));

    let mut host_got_chat = false;
    let mut client_got_chat = false;
    let mut host_got_k1 = false;
    let mut host_got_a1 = false;
    let wait_chat = Instant::now();
    while !(host_got_chat && client_got_chat && host_got_k1 && host_got_a1) {
        let now = tick();
        pump_both(&mut host, &mut client, now);
        while let Some(msg) = host.pop_global_received() {
            if let Ok(decoded) = LanMessage::decode(&msg.payload) {
                if let Some(c) = decoded.in_game_chat_fields() {
                    eprintln!("[e2e] 5a. host received chat: {:?}", c.text());
                    host_got_chat = true;
                } else if let LanPayload::Options(opts) = decoded.payload() {
                    if opts.text == b"K1" {
                        eprintln!("[e2e] 5b. host received Guest MapStatus K1");
                        host_got_k1 = true;
                    } else if opts.text == b"A1" {
                        eprintln!("[e2e] 5c. host received Guest Ready A1");
                        host_got_a1 = true;
                    }
                }
            }
        }
        while let Some(msg) = client.pop_global_received() {
            if let Ok(decoded) = LanMessage::decode(&msg.payload)
                && let Some(c) = decoded.in_game_chat_fields()
            {
                eprintln!("[e2e] 5d. client received chat: {:?}", c.text());
                client_got_chat = true;
            }
        }
        assert!(
            wait_chat.elapsed() < Duration::from_secs(15),
            "setup chat/K1/A1 timed out: host_got_chat={host_got_chat} client_got_chat={client_got_chat} host_got_k1={host_got_k1} host_got_a1={host_got_a1}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    // 6. Loading progress 50% (lossy unicast) + 100% (reliable unicast) both ways!
    host_session.prepare_network_timing(2, || 0).unwrap();
    host_session.freeze_network_start(19, None).unwrap();
    client_session.prepare_network_timing(2, || 0).unwrap();
    client_session.freeze_network_start(19, None).unwrap();
    for &(pct, reliable) in &[(50, false), (100, true)] {
        for (bytes, dst) in loading::progress_packets(&host_session, Some(scope), pct, host.has_virtual_bridge()).unwrap() {
            assert_eq!(dst, direct(client_endpoint));
            assert!(host.send(&bytes, dst, reliable));
        }
        for (bytes, dst) in loading::progress_packets(&client_session, Some(scope), pct, client.has_virtual_bridge()).unwrap() {
            assert_eq!(dst, direct(host_endpoint));
            assert!(client.send(&bytes, dst, reliable));
        }
    }
    let mut host_saw_100 = false;
    let mut client_saw_100 = false;
    let wait_load = Instant::now();
    while !(host_saw_100 && client_saw_100) {
        let now = tick();
        pump_both(&mut host, &mut client, now);
        while let Some(msg) = host.pop_global_received() {
            if loading::is_progress(&msg.payload)
                && let Ok(Some((src, pct))) = loading::decode_progress(
                    &host_session,
                    Some(scope),
                    crate::net::global::GlobalMessageRef {
                        source: msg.source,
                        product_id: msg.product_id,
                        sequence: msg.sequence,
                        payload: &msg.payload,
                    },
                )
                && src == 1
                && pct == 100
            {
                host_saw_100 = true;
            }
        }
        while let Some(msg) = client.pop_global_received() {
            if loading::is_progress(&msg.payload)
                && let Ok(Some((src, pct))) = loading::decode_progress(
                    &client_session,
                    Some(scope),
                    crate::net::global::GlobalMessageRef {
                        source: msg.source,
                        product_id: msg.product_id,
                        sequence: msg.sequence,
                        payload: &msg.payload,
                    },
                )
                && src == 0
                && pct == 100
            {
                client_saw_100 = true;
            }
        }
        assert!(
            wait_load.elapsed() < Duration::from_secs(15),
            "loading progress timed out: host_saw_100={host_saw_100} client_saw_100={client_saw_100}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!(
        "[e2e] 6. bidirectional loading progress (50% + 100%) verified in {:?}",
        wait_load.elapsed()
    );

    // 7. 64-packet 450B reliable burst host -> client + 16 replies client -> host.
    let burst_start = Instant::now();
    for seq in 0u32..64 {
        let mut payload = vec![0x55u8; 450];
        payload[0..4].copy_from_slice(b"TST1");
        payload[4..8].copy_from_slice(&seq.to_le_bytes());
        assert!(host.send(&payload, direct(client_endpoint), true));
    }
    for seq in 0u32..16 {
        let mut payload = vec![0xAAu8; 200];
        payload[0..4].copy_from_slice(b"TST2");
        payload[4..8].copy_from_slice(&seq.to_le_bytes());
        assert!(client.send(&payload, direct(host_endpoint), true));
    }
    let mut client_chunks = 0u32;
    let mut host_chunks = 0u32;
    while client_chunks < 64 || host_chunks < 16 {
        let now = tick();
        pump_both(&mut host, &mut client, now);
        while let Some(msg) = client.pop_global_received() {
            if msg.payload.starts_with(b"TST1") {
                client_chunks += 1;
            }
        }
        while let Some(msg) = host.pop_global_received() {
            if msg.payload.starts_with(b"TST2") {
                host_chunks += 1;
            }
        }
        assert!(
            burst_start.elapsed() < Duration::from_secs(20),
            "burst timed out: client_chunks={client_chunks}/64 host_chunks={host_chunks}/16"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    eprintln!(
        "[e2e] 7. bidirectional reliable burst passed in {:?} (64 host->client + 16 client->host)",
        burst_start.elapsed()
    );

    // 8. Private LanConnections lockstep frame exchange (LiveCommandSession layer) over Tailcat!
    let mut host_transport = host.transport.take().unwrap();
    let mut client_transport = client.transport.take().unwrap();
    host_transport.set_lan_scope(scope).unwrap();
    client_transport.set_lan_scope(scope).unwrap();
    host_transport
        .connections_mut()
        .add_peer(1, client_endpoint)
        .unwrap();
    client_transport
        .connections_mut()
        .add_peer(0, host_endpoint)
        .unwrap();

    assert!(host_transport.connections_mut().send_to(1, b"LOCKSTEP_H_0", Delivery::Reliable));
    assert!(client_transport.connections_mut().send_to(0, b"LOCKSTEP_C_0", Delivery::Reliable));
    let wait_lockstep = Instant::now();
    let mut host_got_lockstep = false;
    let mut client_got_lockstep = false;
    while !(host_got_lockstep && client_got_lockstep) {
        let now = tick();
        let _ = host_transport.service(now);
        let _ = client_transport.service(now);
        while let Some(msg) = host_transport.connections_mut().pop_received() {
            if msg.peer_id == 1 && msg.payload == b"LOCKSTEP_C_0" {
                host_got_lockstep = true;
            }
        }
        while let Some(msg) = client_transport.connections_mut().pop_received() {
            if msg.peer_id == 0 && msg.payload == b"LOCKSTEP_H_0" {
                client_got_lockstep = true;
            }
        }
        assert!(
            wait_lockstep.elapsed() < Duration::from_secs(15),
            "lockstep private channel timed out: host={host_got_lockstep} client={client_got_lockstep}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!(
        "[e2e] 8. private LanConnections lockstep exchange verified in {:?}",
        wait_lockstep.elapsed()
    );
}
