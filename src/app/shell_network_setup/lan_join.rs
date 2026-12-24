//! The LAN room's join steps: each reads a join packet against the service,
//! the session and the setup owner, and returns what the client does next.

use std::net::SocketAddrV4;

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
    endpoint: SocketAddrV4,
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
    endpoint: SocketAddrV4,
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
    endpoint: SocketAddrV4,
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
    endpoint: SocketAddrV4,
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
    endpoint: SocketAddrV4,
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
