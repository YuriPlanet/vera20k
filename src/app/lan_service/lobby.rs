//! LAN lobby wire helpers (`Layer::Services`): chat packets,
//! game-name resolution, and join denial/offer/confirmation message builders.

use std::net::SocketAddr;

use crate::app::match_runtime::session::MatchSession;
use crate::app::process_assets::ProcessAssets;
use crate::net::lan_messages::{
    LanAcceptance, LanJoinRequest, LanMessage, LanNamedMessage, LanSessionProof, SessionScope,
};

use super::{LanService, PeerAdmission, compatibility, direct, local_name_or};

/// The destination must identify one host and match the source of its reply.
/// Only a link-local IPv6 address needs an interface number.
pub fn direct_target(mut address: SocketAddr) -> Option<SocketAddr> {
    if let SocketAddr::V6(v6) = address {
        if v6.ip().is_unicast_link_local() != (v6.scope_id() != 0) {
            return None;
        }
        if let Some(ip) = v6.ip().to_ipv4_mapped() {
            address = SocketAddr::from((ip, v6.port()));
        }
    }
    let ip = address.ip();
    (address.port() != 0
        && !ip.is_unspecified()
        && !ip.is_multicast()
        && !matches!(ip, std::net::IpAddr::V4(ip) if ip.is_broadcast()))
    .then_some(address)
}

impl LanService {
    pub(super) fn has_virtual_bridge(&self) -> bool {
        self.transport.as_ref().is_some_and(|udp| udp.has_virtual_bridge())
    }

    pub(super) fn same_lan_route(&self, a: SocketAddr, b: SocketAddr) -> bool {
        use crate::net::udp::is_virtual_net_addr;
        match (a, b) {
            (SocketAddr::V4(_), SocketAddr::V4(_)) => {
                is_virtual_net_addr(a) == is_virtual_net_addr(b)
                    || !self.has_virtual_bridge()
            }
            (SocketAddr::V6(a), SocketAddr::V6(b)) => a.scope_id() == b.scope_id(),
            _ => false,
        }
    }

    /// Direct and discovered games use the same request and reply correlation.
    pub fn queue_join_request(
        &mut self,
        name: &str,
        peer: SocketAddr,
        request: LanJoinRequest,
    ) -> anyhow::Result<()> {
        let nonce = super::fresh_nonce()?;
        let proof = LanSessionProof {
            scope: SessionScope {
                epoch: [0; 16],
                revision: 0,
            },
            join_nonce: nonce,
            admission_nonce: [0; 16],
            version: self.build_version().to_owned(),
            rules_digest: String::new(),
        };
        let join = LanMessage::join_request(name, &[], request)?.with_session_proof(&proof)?;
        if self.queue_setup(std::iter::once((join.as_bytes().to_vec(), direct(peer))))? {
            self.begin_join_attempt(peer, nonce);
        }
        Ok(())
    }

    /// Only answer a challenge from the host of the current join attempt.
    pub fn answer_join_challenge(
        &mut self,
        peer: SocketAddr,
        name: &str,
        proof: &LanSessionProof,
    ) -> anyhow::Result<()> {
        if !self.accepts_join_reply(peer, proof) {
            return Ok(());
        }
        anyhow::ensure!(
            proof.version == self.build_version() && proof.admission_nonce != [0; 16],
            "invalid LAN admission challenge"
        );
        let confirmation =
            LanMessage::named(LanNamedMessage::JoinConfirm, name)?.with_session_proof(proof)?;
        anyhow::ensure!(
            self.queue_setup(std::iter::once((
                confirmation.as_bytes().to_vec(),
                direct(peer)
            )))?,
            "LAN confirmation queue is full"
        );
        self.record_join_challenge(proof.scope, proof.admission_nonce);
        Ok(())
    }

    /// Manually service the sockets of a test client without starting an I/O thread.
    #[cfg(feature = "test-support")]
    pub fn test_transport(&mut self) -> &mut super::LanUdpTransport {
        self.transport.as_mut().expect("test LAN transport")
    }
}

/// The chat packet `0x005DE360` sends to every other node. The lobby
/// (`0x005DDEB9`) and both setup rooms (host `0x005DE800`, guest `0x005E1FD5`)
/// pass it `[0x7EEF2C]`, the fixed `0x0000F0F0`, never the player's colour.
/// The caller shows the sender's own echo.
pub fn chat_packet(
    name: &str,
    game_name: &str,
    text: &[u16],
) -> Result<LanMessage, crate::net::lan_messages::ingame::InGameMessageError> {
    LanMessage::in_game_chat(
        name,
        crate::ui::wol_chat::PUBLIC_COLOR,
        game_name,
        &String::from_utf16_lossy(text),
    )
}

/// A received chat packet as `0x005E00B0` shows it (`0x005E14BB..0x005E1564`):
/// `0x005E2700` draws `"[%s] %s"` (`0x0081B460`) in the packet's colour.
/// `0x005DE360` never sends to its own node, but VERA broadcasts the lobby's
/// chat and its own copy comes back; like the other reflections, it shows
/// nothing. Residual: gamemd tells lobby entries apart by address, so two
/// lobby players with the same name there still see each other's lines; here
/// they do not. A setup room refuses a second player with the same name.
pub fn chat_line(
    local_name: &str,
    message: &LanMessage,
    chat: &crate::net::lan_messages::ingame::InGameChat<'_>,
) -> Option<crate::ui::lan_shell::LanChatLine> {
    if crate::net::lan_messages::wire_name_matches(local_name, message.name_bytes()) {
        return None;
    }
    let mut text: Vec<u16> = format!("[{}] ", message.name()).encode_utf16().collect();
    text.extend(chat.text_units());
    Some(crate::ui::lan_shell::LanChatLine {
        text,
        color: chat.color,
    })
}

pub fn active_game_name(
    lan_service: Option<&LanService>,
    session: &MatchSession,
) -> Option<String> {
    if session.host() {
        Some(session.network_setup()?.local_player().name.clone())
    } else {
        lan_service?
            .admitted_host
            .as_ref()
            .map(|(name, _)| name.clone())
    }
}

/// The room admits a participant whose name no seated player already
/// carries: a name that differs only in case names the same player, as
/// the guest's admission projection compares it.
pub fn admits_participant(session: &MatchSession, name: &str) -> bool {
    !session.network_setup().is_some_and(|launch| {
        launch
            .humans
            .iter()
            .any(|human| human.name.eq_ignore_ascii_case(name))
    })
}

#[allow(clippy::too_many_arguments)]
pub fn join_denial(
    editable: bool,
    lan_service: Option<&LanService>,
    session: &MatchSession,
    process_assets: &ProcessAssets,
    endpoint: SocketAddr,
    name: &str,
    request: &LanJoinRequest,
    proof: &LanSessionProof,
    now: u32,
) -> Option<u32> {
    let same_peer = session.network_setup().is_some_and(|launch| {
        launch.humans.iter().enumerate().any(|(index, human)| {
            index != launch.local_player_index
                && human.name.eq_ignore_ascii_case(name)
                && session.network_endpoint(index) == Some(endpoint)
        })
    });
    if lan_service.is_none_or(|service| proof.version != service.build_version()) {
        Some(8)
    } else if !session.host() || !editable {
        Some(5)
    } else if !same_peer && session.network_endpoint_source(endpoint).is_some() {
        Some(0)
    } else if !same_peer
        && session.network_setup().is_some_and(|launch| {
            launch
                .humans
                .iter()
                .any(|human| human.name.eq_ignore_ascii_case(name))
        })
    {
        Some(0)
    } else if !same_peer
        && lan_service.is_some_and(|service| service.keeps_out(endpoint, name, now))
    {
        // VERA-only: the host kicked this player within five minutes.
        Some(9)
    } else if !same_peer
        && session
            .network_join_row(request.observer_request == 1)
            .is_none()
        // VERA's room gives a newcomer the last AI's seat.
        && session.network_newcomer_ai_seat().is_none()
    {
        Some(1)
    } else if !same_peer
        && super::remote_sources(session)
            .into_iter()
            .filter_map(|source| session.network_endpoint(source))
            .any(|peer| lan_service.is_some_and(|service| !service.same_lan_route(peer, endpoint)))
    {
        // Peers exchange packets directly. A guest sending over a different
        // family or link would reply from outside its admitted address.
        Some(6)
    } else if request.compatibility.field_0x4f != crate::ui::wol_lobby::EX_INFO_VERSION as u32
        || (session.campaign_room().is_some()
            && Some(request.compatibility) != compatibility(process_assets))
    {
        Some(6)
    } else if request.version.maximum < crate::net::lan_messages::LanVersionInterval::RETAIL.minimum
    {
        Some(2)
    } else if request.version.minimum > crate::net::lan_messages::LanVersionInterval::RETAIL.maximum
    {
        Some(3)
    } else {
        None
    }
}

pub fn send_join_denial(
    lan_service: Option<&mut LanService>,
    endpoint: SocketAddr,
    reason: u32,
    proof: &LanSessionProof,
) -> anyhow::Result<()> {
    let service = lan_service.ok_or_else(super::closed_visit)?;
    let denied_proof = LanSessionProof {
        scope: service.setup_scope().unwrap_or(SessionScope {
            epoch: [0; 16],
            revision: 0,
        }),
        join_nonce: proof.join_nonce,
        admission_nonce: proof.admission_nonce,
        version: service.build_version().to_owned(),
        rules_digest: String::new(),
    };
    let denied = LanMessage::join_denied(reason).with_session_proof(&denied_proof)?;
    anyhow::ensure!(
        service.queue_setup(std::iter::once((
            denied.as_bytes().to_vec(),
            direct(endpoint)
        )))?,
        "LAN denial queue is full"
    );
    Ok(())
}

/// Native Type6/7 admission is extended for VERA: an OS challenge does not
/// reserve a player slot. Only the correlated Confirm reaches the existing
/// ParticipantJoined owner. Delayed old requests can only create bounded
/// proposals; no replay history or second roster is retained.
#[allow(clippy::too_many_arguments)]
pub fn offer_join(
    editable: bool,
    fallback_local_name: &str,
    mut lan_service: Option<&mut LanService>,
    session: &MatchSession,
    process_assets: &ProcessAssets,
    endpoint: SocketAddr,
    message: &LanMessage,
    request: LanJoinRequest,
    now: u32,
) -> anyhow::Result<()> {
    let proof = message
        .session_proof()?
        .ok_or_else(|| anyhow::anyhow!("LAN join has no VERA build identity"))?;
    anyhow::ensure!(proof.join_nonce != [0; 16], "LAN join has no request nonce");
    if let Some(reason) = join_denial(
        editable,
        lan_service.as_deref(),
        session,
        process_assets,
        endpoint,
        &message.name(),
        &request,
        &proof,
        now,
    ) {
        return send_join_denial(lan_service, endpoint, reason, &proof);
    }
    let current = lan_service
        .as_deref()
        .ok_or_else(super::closed_visit)?
        .peer_admissions
        .get(&endpoint)
        .map(|record| record.identity)
        .filter(|identity| identity.join_nonce == proof.join_nonce);
    if let Some(identity) = current {
        let confirmed = confirmed_join_message(lan_service.as_deref(), session, endpoint, identity)?;
        anyhow::ensure!(
            lan_service
                .ok_or_else(super::closed_visit)?
                .queue_setup(std::iter::once((
                    confirmed.as_bytes().to_vec(),
                    direct(endpoint)
                )))?,
            "LAN final acceptance queue is full"
        );
        return Ok(());
    }
    let identity = {
        let service = lan_service.as_deref_mut().ok_or_else(super::closed_visit)?;
        service.ensure_host_scope()?;
        match service.join_offer(endpoint, message, now) {
            Ok(identity) => identity,
            Err(_) => return send_join_denial(lan_service, endpoint, 5, &proof),
        }
    };
    let host_name = local_name_or(session, fallback_local_name);
    let acceptance = LanAcceptance {
        country: request.country,
        color: request.color,
        assigned_row: 0,
        observer_row: -1,
    };
    let service = lan_service.ok_or_else(super::closed_visit)?;
    let mut offer_proof = service.control_proof()?;
    offer_proof.join_nonce = identity.join_nonce;
    offer_proof.admission_nonce = identity.admission_nonce;
    let offer =
        LanMessage::join_accepted(&host_name, acceptance)?.with_session_proof(&offer_proof)?;
    anyhow::ensure!(
        service.queue_setup(std::iter::once((
            offer.as_bytes().to_vec(),
            direct(endpoint)
        )))?,
        "LAN challenge queue is full"
    );
    Ok(())
}

pub fn confirmed_join_message(
    lan_service: Option<&LanService>,
    session: &MatchSession,
    endpoint: SocketAddr,
    identity: PeerAdmission,
) -> anyhow::Result<LanMessage> {
    let source = session
        .network_endpoint_source(endpoint)
        .ok_or_else(|| anyhow::anyhow!("confirmed admission has no Session source"))?;
    let launch = session.network_setup().expect("admitted setup");
    let human = &launch.humans[source];
    let acceptance = LanAcceptance {
        country: human.slot.country_shell_value(human.is_observer()),
        color: human.slot.color_shell_value(),
        assigned_row: i32::from(
            human
                .raw_slot_index
                .ok_or_else(|| anyhow::anyhow!("confirmed source has no row"))?,
        ),
        observer_row: session.network_observer_row().map_or(-1, i32::from),
    };
    let mut proof = lan_service.ok_or_else(super::closed_visit)?.control_proof()?;
    proof.join_nonce = identity.join_nonce;
    proof.admission_nonce = identity.admission_nonce;
    Ok(
        LanMessage::join_confirmed(&launch.local_player().name, acceptance)?
            .with_session_proof(&proof)?,
    )
}
