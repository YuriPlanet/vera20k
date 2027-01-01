//! The LAN room's join steps: each reads a join packet against the service,
//! the session and the setup owner, and returns what the client does next.

use std::net::SocketAddr;

use anyhow::{Result, anyhow, ensure};

use super::NetworkSetupProtocol;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::lan_service::{
    self, LanService, PeerAdmission, active_game_name, admits_participant, closed_visit,
    confirmed_join_message, direct, join_denial, send_join_denial,
};
use crate::app::match_runtime::session::MatchSession;
use crate::app::process_assets::ProcessAssets;
use crate::net::lan_messages::{
    LanMessage, LanNamedMessage, LanParticipantDetails, LanSessionProof,
};
use crate::skirmish_launch::{LaunchHumanRole, NETWORK_PLAYER_SLOT_COUNT, SkirmishHumanSlot};

/// What a LAN join packet asks of the room once its step has run.
#[must_use = "a join happens only when the client applies its outcome"]
pub enum LanJoinOutcome {
    /// Nothing more.
    Done,
    /// A participant joins: the setup takes `human`, then [`admit_lan_peer`]
    /// admits the peer.
    Joins {
        human: SkirmishHumanSlot,
        peer: LanPeer,
    },
    /// A guest who cancelled leaves: the setup drops its row, if it has one,
    /// and the room publishes again.
    Leaves { index: Option<usize> },
}

/// A peer's admission, kept until the setup has taken the participant.
pub struct LanPeer {
    endpoint: SocketAddr,
    name: String,
    proof: LanSessionProof,
    then: LanPeerThen,
}

/// What follows a peer's admission.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LanPeerThen {
    /// The host's confirmed reply goes back to the peer.
    Confirm,
    /// The host's options apply again: a snapshot can precede the details,
    /// and its country, start and team must not stay the defaults.
    ReapplyOptions,
}

/// Another participant's details on a guest: a participant to seat, unless
/// it is outside the host's admission, this client, already bound, in
/// another game or already in the room.
pub fn participant_details(
    lan_service: Option<&LanService>,
    session: &MatchSession,
    runtime: &MultiplayerShellRuntime,
    endpoint: SocketAddr,
    message: &LanMessage,
    fields: LanParticipantDetails,
) -> Result<LanJoinOutcome> {
    let proof = message
        .session_proof()?
        .ok_or_else(|| anyhow!("participant has no VERA admission"))?;
    let name = message.name();
    ensure!(
        lan_service.ok_or_else(closed_visit)?.accepts_participant(
            session.host(),
            endpoint,
            &name,
            &proof
        ),
        "participant is outside the host's confirmed LAN admission"
    );
    let local = lan_service::local_name_or(session, &runtime.local_participant().name);
    ensure!(
        !name.eq_ignore_ascii_case(&local),
        "local participant reflection"
    );
    // An endpoint the room already holds is refused before a row is made.
    if session.network_endpoint_source(endpoint).is_some() {
        return Ok(LanJoinOutcome::Done);
    }
    if let Some(game) = active_game_name(lan_service, session) {
        ensure!(
            fields.game_name_hash == crate::net::lan_messages::game_name_hash(&game),
            "different LAN game"
        );
    }
    if !admits_participant(session, &name) {
        return Ok(LanJoinOutcome::Done);
    }
    let initial = runtime.local_participant().slot;
    let human = SkirmishHumanSlot {
        name: name.clone(),
        slot: lan_service::picks::decoded_participant(fields.country, fields.color, &initial)?,
        // The row the details name, once the participant is appended.
        raw_slot_index: Some(
            u8::try_from(fields.field_0x53)
                .ok()
                .filter(|row| usize::from(*row) < NETWORK_PLAYER_SLOT_COUNT)
                .ok_or_else(|| anyhow!("participant row is outside native slots"))?,
        ),
        role: LaunchHumanRole::from_observer(fields.field_0x57 != 0),
    };
    let then = LanPeerThen::ReapplyOptions;
    let peer = LanPeer {
        endpoint,
        name,
        proof,
        then,
    };
    Ok(LanJoinOutcome::Joins { human, peer })
}

/// A guest's join confirmation on the host: deny it, admit the same peer
/// again, or seat a new participant. The confirmed reply follows the
/// admission.
#[allow(clippy::too_many_arguments)]
pub fn confirm_join(
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    protocol: &mut Option<NetworkSetupProtocol>,
    runtime: &MultiplayerShellRuntime,
    process_assets: &ProcessAssets,
    endpoint: SocketAddr,
    message: &LanMessage,
    now: u32,
) -> Result<LanJoinOutcome> {
    let proof = message
        .session_proof()?
        .ok_or_else(|| anyhow!("LAN confirmation has no proof"))?;
    if !lan_service
        .as_ref()
        .is_some_and(|service| service.in_room(&proof))
    {
        return Ok(LanJoinOutcome::Done);
    }
    let service = lan_service.as_mut().ok_or_else(closed_visit)?;
    let duplicate = service.peer_admission_matches(endpoint, &proof);
    let Some((name, request)) = service.confirmed_request(endpoint, &proof, now) else {
        if duplicate {
            queue_confirmed(lan_service, session, endpoint, &proof)?;
        }
        return Ok(LanJoinOutcome::Done);
    };
    let editable = protocol
        .as_ref()
        .is_some_and(|protocol| protocol.editable());
    if let Some(reason) = join_denial(
        editable,
        lan_service.as_ref(),
        session,
        process_assets,
        endpoint,
        &name,
        &request,
        &proof,
        now,
    ) {
        send_join_denial(lan_service.as_mut(), endpoint, reason, &proof)?;
        return Ok(LanJoinOutcome::Done);
    }
    // Reserve the final reply before changing Session membership. UI-side
    // join effects append semantic requests, not transport packets.
    ensure!(
        lan_service
            .as_ref()
            .ok_or_else(closed_visit)?
            .pending_setup_len()
            < 4096,
        "LAN final admission is backpressured"
    );
    let peer = LanPeer {
        endpoint,
        name: name.clone(),
        proof,
        then: LanPeerThen::Confirm,
    };
    if session.network_endpoint_source(endpoint).is_some() {
        protocol
            .as_mut()
            .expect("editable admission")
            .republish_setup();
        admit(lan_service, session, peer, false)?;
        return Ok(LanJoinOutcome::Done);
    }
    let initial = runtime.local_participant().slot;
    let slot = lan_service::picks::decoded_participant(request.country, request.color, &initial)?;
    // With every seat taken, VERA's room seats the newcomer on the last AI's,
    // which it frees.
    let (row, observer) = match session.free_network_seat_for_newcomer()? {
        Some(row) => (row, false),
        None => session
            .network_join_row(request.observer_request == 1)
            .expect("validated row"),
    };
    let mut human = SkirmishHumanSlot {
        name,
        raw_slot_index: Some(row),
        slot,
        role: LaunchHumanRole::from_observer(observer),
    };
    if !human.slot.color_random && session.network_color_in_use(human.slot.color_index) {
        human.slot.color_random = true;
    }
    // Host's production admission owns mode-specific country validation.
    if observer {
        human.slot.country_random = true;
        human.slot.color_random = true;
    }
    Ok(LanJoinOutcome::Joins { human, peer })
}

/// A guest's cancelled join on the host: the reply goes back, and while the
/// room is editable the peer's admission ends and its row leaves.
pub fn cancel_join(
    lan_service: &mut Option<LanService>,
    session: &MatchSession,
    protocol: Option<&NetworkSetupProtocol>,
    endpoint: SocketAddr,
    message: &LanMessage,
) -> Result<LanJoinOutcome> {
    let proof = message
        .session_proof()?
        .ok_or_else(|| anyhow!("cancel has no proof"))?;
    if !session.host()
        || protocol.is_none()
        || lan_service
            .as_ref()
            .is_none_or(|service| proof.version != service.build_version())
    {
        return Ok(LanJoinOutcome::Done);
    }
    let editable = protocol.is_some_and(|protocol| protocol.editable());
    let service = lan_service.as_mut().ok_or_else(closed_visit)?;
    service.ensure_host_scope()?;
    let mut reply_proof = service.control_proof()?;
    reply_proof.join_nonce = proof.join_nonce;
    reply_proof.admission_nonce = proof.admission_nonce;
    let reply =
        LanMessage::named(LanNamedMessage::JoinCanceled, "")?.with_session_proof(&reply_proof)?;
    if !service.queue_setup(std::iter::once((
        reply.as_bytes().to_vec(),
        direct(endpoint),
    )))? || !(editable && service.cancel_peer_admission(endpoint, &proof))
    {
        return Ok(LanJoinOutcome::Done);
    }
    Ok(LanJoinOutcome::Leaves {
        index: session.network_endpoint_source(endpoint),
    })
}

/// Admit `peer` once the setup has taken it: bind its endpoint and record
/// the admission; after a confirmation the confirmed reply is queued. Returns
/// what follows the admission.
pub fn admit_lan_peer(
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    peer: LanPeer,
) -> Result<LanPeerThen> {
    admit(lan_service, session, peer, true)
}

fn admit(
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    peer: LanPeer,
    bind: bool,
) -> Result<LanPeerThen> {
    if bind {
        session.bind_network_endpoint(&peer.name, peer.endpoint)?;
    }
    lan_service
        .as_mut()
        .ok_or_else(closed_visit)?
        .commit_peer_admission(peer.endpoint, &peer.name, &peer.proof);
    if peer.then == LanPeerThen::Confirm {
        queue_confirmed(lan_service, session, peer.endpoint, &peer.proof)?;
    }
    Ok(peer.then)
}

/// The host's confirmed reply to an admitted peer.
fn queue_confirmed(
    lan_service: &mut Option<LanService>,
    session: &MatchSession,
    endpoint: SocketAddr,
    proof: &LanSessionProof,
) -> Result<()> {
    let identity = PeerAdmission {
        join_nonce: proof.join_nonce,
        admission_nonce: proof.admission_nonce,
    };
    let confirmed = confirmed_join_message(lan_service.as_ref(), session, endpoint, identity)?;
    ensure!(
        lan_service
            .as_mut()
            .ok_or_else(closed_visit)?
            .queue_setup(std::iter::once((
                confirmed.as_bytes().to_vec(),
                direct(endpoint)
            )))?,
        "reserved LAN acceptance must fit"
    );
    Ok(())
}

#[cfg(all(test, tests_app_online, not(target_arch = "wasm32")))]
mod direct_connect_tests {
    use super::*;
    use crate::app::match_runtime::session::NetworkReturnContext;
    use crate::app::shell_lan::resolve_direct_target;
    use crate::assets::asset_manager::MediaArchiveMode;
    use crate::net::lan_messages::{
        LanCompatibility, LanJoinRequest, LanPayload, LanVersionInterval,
    };
    use crate::net::udp::UdpBindConfig;
    use crate::ui::multiplayer_setup::{SetupDialog, SetupFlavor};
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn client_at(local: SocketAddr) -> LanService {
        LanService::open_on(
            UdpBindConfig {
                primary: local,
                alternate: local,
            },
            &[],
            "test-build".into(),
        )
        .unwrap()
    }

    fn client() -> LanService {
        client_at(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
    }

    fn client_ipv6() -> LanService {
        client_at(SocketAddr::from((Ipv6Addr::LOCALHOST, 0)))
    }

    #[track_caller]
    fn deliver(from: &mut LanService, to: &mut LanService, now: u32) -> LanMessage {
        let source = from.test_transport().primary_addr().unwrap();
        let sent = from.test_transport().service(now);
        assert!(sent.sent_datagrams > 0, "join send failed at {now}: {sent:?}");
        crate::net::udp::test_support::settle_loopback();
        let received = to.test_transport().service(now);
        let packet = to
            .pop_global_received()
            .unwrap_or_else(|| panic!("join receive failed at {now}: {received:?}"));
        assert_eq!(packet.source, source);
        LanMessage::decode(&packet.payload).unwrap()
    }

    fn direct_connect_round_trip(
        mut host: LanService,
        mut guest: LanService,
        input: impl Fn(u16) -> String,
    ) {
        let host_addr = host.test_transport().primary_addr().unwrap();
        let guest_addr = guest.test_transport().primary_addr().unwrap();
        let endpoint = resolve_direct_target(&input(host_addr.port())).unwrap();
        assert_eq!(endpoint, host_addr);
        assert_eq!(resolve_direct_target(&host_addr.to_string()), Ok(endpoint));
        assert!(guest.game_rows().is_empty());

        let fixture = crate::test_fixture::json("tools/map_observation.command-bar.example.json");
        let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
            serde_json::from_value(fixture["launch"].clone()).unwrap();
        launch.opponents.clear();
        launch.ai_player_count = 0;
        launch.humans[0].name = "Host".into();
        let mut room = MatchSession::default();
        room.enter_network(NetworkReturnContext::LanLobby);
        room.accept_network_setup(launch, true, None, false)
            .unwrap();
        let mut protocol = Some(NetworkSetupProtocol::new(
            SetupDialog {
                host: true,
                flavor: SetupFlavor::Lan,
                modern: false,
            },
            false,
        ));
        let runtime = MultiplayerShellRuntime::pending_startup(1);
        let assets = ProcessAssets::new(MediaArchiveMode::STOCK_DIGITAL, false);
        let request = LanJoinRequest {
            country: -2,
            color: -2,
            version: LanVersionInterval::RETAIL,
            compatibility: LanCompatibility {
                field_0x43: 1,
                field_0x47: 2,
                field_0x4b: 3,
                field_0x4f: crate::ui::wol_lobby::EX_INFO_VERSION as u32,
            },
            observer_request: 0,
        };
        guest
            .queue_join_request("Guest", endpoint, request)
            .unwrap();
        assert_eq!(guest.pending_host(), Some(host_addr));
        // A fresh reliable send is first eligible after one retry interval.
        let start = guest.test_transport().global().retry_delta() + 1;
        let join = deliver(&mut guest, &mut host, start);
        let LanPayload::JoinRequest(fields) = join.payload() else {
            panic!("expected join")
        };
        assert_eq!(fields, request);
        lan_service::offer_join(
            true,
            "Host",
            Some(&mut host),
            &room,
            &assets,
            guest_addr,
            &join,
            fields,
            start,
        )
        .unwrap();
        let offer = deliver(&mut host, &mut guest, start + 1);
        assert!(matches!(offer.payload(), LanPayload::JoinAccepted(_)));
        let proof = offer.session_proof().unwrap().unwrap();
        guest
            .answer_join_challenge(guest_addr, "Guest", &proof)
            .unwrap();
        assert_eq!(guest.admission_nonce(), None);
        guest
            .answer_join_challenge(host_addr, "Guest", &proof)
            .unwrap();
        let confirmation = deliver(&mut guest, &mut host, start + 2);
        assert!(matches!(confirmation.payload(), LanPayload::JoinConfirm));
        assert_eq!(room.network_endpoint_source(guest_addr), None);
        let mut host = Some(host);
        let LanJoinOutcome::Joins { human, peer } = confirm_join(
            &mut host,
            &mut room,
            &mut protocol,
            &runtime,
            &assets,
            guest_addr,
            &confirmation,
            start + 2,
        )
        .unwrap() else {
            panic!("expected host admission")
        };
        assert_eq!(human.name, "Guest");
        let row = human.raw_slot_index.unwrap();
        let index = room.add_network_participant(human).unwrap();
        assert!(matches!(
            admit_lan_peer(&mut host, &mut room, peer).unwrap(),
            LanPeerThen::Confirm
        ));
        assert_eq!(room.network_endpoint_source(guest_addr), Some(index));

        // A second guest must be able to reply from the family under
        // which the first guest will know it.
        let other = if guest_addr.is_ipv4() {
            SocketAddr::from((Ipv6Addr::LOCALHOST, 1234))
        } else {
            SocketAddr::from((Ipv4Addr::LOCALHOST, 1234))
        };
        assert_eq!(
            join_denial(
                true,
                host.as_ref(),
                &room,
                &assets,
                other,
                "Other",
                &request,
                &proof,
                start + 3,
            ),
            Some(6)
        );

        let accepted = deliver(host.as_mut().unwrap(), &mut guest, start + 3);
        let LanPayload::JoinConfirmed(fields) = accepted.payload() else {
            panic!("expected acceptance")
        };
        assert_eq!(fields.assigned_row, i32::from(row));
        let proof = accepted.session_proof().unwrap().unwrap();
        assert!(guest.accepts_join_reply(host_addr, &proof));
        assert_eq!(guest.admission_nonce(), Some(proof.admission_nonce));
        guest.accept_join_confirmed(proof.scope, host_addr, accepted.name());
        assert_eq!(guest.admitted_host(), Some(("Host", host_addr)));
        assert_eq!(guest.pending_host(), None);
        assert!(guest.game_rows().is_empty());
    }

    #[test]
    fn direct_connect_admits_a_guest_over_udp_without_discovery() {
        direct_connect_round_trip(client(), client(), |port| format!("localhost:{port}"));
    }

    #[test]
    fn direct_connect_admits_a_guest_over_ipv6_udp_without_discovery() {
        if std::net::UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).is_err() {
            eprintln!("skipping IPv6 LAN join test: IPv6 is unavailable");
            return;
        }
        direct_connect_round_trip(client_ipv6(), client_ipv6(), |port| format!("[::1]:{port}"));
    }

    #[test]
    fn wildcard_host_accepts_an_ipv6_direct_connect_join() {
        if std::net::UdpSocket::bind((Ipv6Addr::LOCALHOST, 0)).is_err() {
            eprintln!("skipping IPv6 wildcard host test: IPv6 is unavailable");
            return;
        }
        let wildcard = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
        let mut host = client_at(wildcard);
        let mut guest = client_ipv6();
        let host_addr = host.test_transport().primary_addr().unwrap();
        let endpoint = resolve_direct_target(&format!("[::1]:{}", host_addr.port())).unwrap();
        assert_eq!(
            endpoint,
            SocketAddr::from((Ipv6Addr::LOCALHOST, host_addr.port()))
        );
        let request = LanJoinRequest {
            country: -2,
            color: -2,
            version: LanVersionInterval::RETAIL,
            compatibility: LanCompatibility {
                field_0x43: 1,
                field_0x47: 2,
                field_0x4b: 3,
                field_0x4f: crate::ui::wol_lobby::EX_INFO_VERSION as u32,
            },
            observer_request: 0,
        };
        guest
            .queue_join_request("Guest", endpoint, request)
            .unwrap();
        let start = guest.test_transport().global().retry_delta() + 1;
        assert!(
            guest.test_transport().service(start).sent_datagrams > 0,
            "IPv6 join request was not sent"
        );
        crate::net::udp::test_support::settle_loopback();
        let received = host.test_transport().service(start);
        assert!(received.received_datagrams > 0, "{received:?}");
        let packet = host
            .pop_global_received()
            .expect("wildcard host receives the IPv6 join request");
        assert_eq!(
            packet.source,
            guest.test_transport().primary_addr().unwrap()
        );
        let message = LanMessage::decode(&packet.payload).unwrap();
        assert!(matches!(message.payload(), LanPayload::JoinRequest(_)));
    }
}
