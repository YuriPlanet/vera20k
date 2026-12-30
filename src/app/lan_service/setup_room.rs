//! Pure setup-room transport helpers (`Layer::Services`): liveness checks,
//! presence announcements, host timing, and short-options encoding.

use std::net::SocketAddr;

use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::net::global::GlobalDestination;
use crate::net::lan_messages::{LanMessage, LanNamedMessage};
use crate::net::live_commands::LiveCommandSession;
use crate::skirmish_launch::SkirmishHumanSlot;

use super::{DueBroadcasts, LanService, active_game_name, endpoint_id, local_name_or, send};

pub fn setup_liveness_active(
    lan_service: Option<&LanService>,
    live_network: Option<&LiveCommandSession>,
    session_mode: SessionMode,
    shell_exiting: bool,
    in_setup: bool,
) -> bool {
    session_mode == SessionMode::Lan
        && live_network.is_none()
        && !shell_exiting
        && in_setup
        && lan_service.is_some_and(|service| service.departure.is_none())
}

pub fn announce(
    mut lan_service: Option<&mut LanService>,
    mut live_network: Option<&mut LiveCommandSession>,
    session: &MatchSession,
    local_participant: impl FnOnce() -> SkirmishHumanSlot,
    in_setup: bool,
    lease_active: bool,
    now: u32,
) {
    if live_network.is_some() {
        return;
    }
    let host_setup = session.host() && in_setup;
    let Some(service) = lan_service.as_deref_mut() else {
        return;
    };
    let DueBroadcasts {
        discovery,
        query,
        presence,
    } = service.due_broadcasts(now, host_setup);
    let send_lobby_presence = presence && !lease_active && !in_setup;
    let local = (discovery || send_lobby_presence).then(|| {
        session
            .network_setup()
            .map(|launch| launch.local_player().clone())
            .unwrap_or_else(local_participant)
    });
    let broadcast = GlobalDestination::Broadcast { port_override: 0 };
    if discovery
        && let Some(local) = local.as_ref()
        && let Ok(message) = LanMessage::named(LanNamedMessage::Discovery, &local.name)
    {
        send(
            lan_service.as_deref_mut(),
            live_network.as_deref_mut(),
            &message,
            broadcast,
            false,
        );
    }
    if query {
        let game_name = active_game_name(lan_service.as_deref(), session).or_else(|| {
            let service = lan_service.as_deref()?;
            service
                .selected_game
                .and_then(|id| service.game(id))
                .map(|game| game.name.clone())
        });
        if let Some(game_name) = game_name
            && let Ok(message) = LanMessage::named(LanNamedMessage::GameQuery, &game_name)
        {
            send(
                lan_service.as_deref_mut(),
                live_network.as_deref_mut(),
                &message,
                broadcast,
                false,
            );
            // The IPv4 broadcast cannot fetch details for IPv6 or virtual
            // `[NetTransport]` (`10.200.0.0/16`) players. Unicast-query every
            // missing admitted peer (including the admitted host) directly.
            let bridged = lan_service.as_deref().is_some_and(LanService::has_virtual_bridge);
            let non_broadcast = |endpoint: SocketAddr| {
                endpoint.is_ipv6() || (bridged && crate::net::udp::is_virtual_net_addr(endpoint))
            };
            if lease_active
                && !session.host()
                && let Some(service) = lan_service.as_deref_mut()
                && service
                    .admitted_host()
                    .is_some_and(|(_, host)| non_broadcast(host))
                && let Some(launch) = session.network_setup()
            {
                let missing: Vec<_> = service
                    .peer_admissions
                    .iter()
                    .filter_map(|(&endpoint, peer)| {
                        (non_broadcast(endpoint)
                            && !peer.name.eq_ignore_ascii_case(&launch.local_player().name)
                            && session.network_endpoint_source(endpoint).is_none())
                        .then_some(endpoint)
                    })
                    .collect();
                for endpoint in missing {
                    service.send(message.as_bytes(), super::direct(endpoint), false);
                }
            }
        }
    }
    if presence && lease_active {
        if let Some(service) = lan_service.as_deref_mut()
            && let Err(error) = service.send_setup_keepalives(session)
        {
            log::debug!("LAN setup keepalive unavailable: {error:#}");
        }
    } else if send_lobby_presence && let Some(human) = local.as_ref() {
        if let Ok(message) = LanMessage::presence(
            &human.name,
            human.slot.country_shell_value(human.is_observer()),
            human.slot.color_shell_value(),
        ) {
            send(lan_service, live_network, &message, broadcast, false);
        }
    }
}

pub fn remote_sources(session: &MatchSession) -> Vec<usize> {
    session.network_setup().map_or_else(Vec::new, |launch| {
        (0..launch.humans.len())
            .filter(|source| *source != launch.local_player_index)
            .collect()
    })
}

/// The name and discovery ID of the LAN host that admitted this guest.
pub fn admitted_host_room(lan_service: Option<&LanService>) -> Option<(String, u64)> {
    let service = lan_service?;
    let (name, endpoint) = service.admitted_host.as_ref()?;
    Some((name.clone(), endpoint_id(*endpoint)))
}

pub fn force_presence(lan_service: Option<&mut LanService>) {
    if let Some(service) = lan_service {
        service.force_presence = true;
    }
}

pub fn ensure_host_source(
    lan_service: Option<&LanService>,
    session: &MatchSession,
    endpoint: SocketAddr,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        !session.host(),
        "host cannot accept guest-authored host packet"
    );
    anyhow::ensure!(
        lan_service
            .and_then(|service| service.admitted_host.as_ref())
            .is_some_and(|(_, host)| *host == endpoint),
        "packet is not from admitted host"
    );
    Ok(())
}

pub fn short_options(
    lan_service: Option<&LanService>,
    session: &MatchSession,
    fallback_local_name: &str,
    text: &str,
) -> anyhow::Result<LanMessage> {
    let name = local_name_or(session, fallback_local_name);
    let color = session
        .network_setup()
        .map_or(-2, |launch| launch.local_player().slot.color_shell_value());
    let game = active_game_name(lan_service, session)
        .ok_or_else(|| anyhow::anyhow!("options without an admitted game"))?;
    Ok(LanMessage::options(
        &name,
        text.as_bytes(),
        color as u32,
        crate::net::lan_messages::game_name_hash(&game),
    )?)
}

pub fn prepare_host_timing(
    mut lan_service: Option<&mut LanService>,
    session: &mut MatchSession,
) -> anyhow::Result<()> {
    if let Some(transport) = lan_service
        .as_deref()
        .and_then(|service| service.transport.as_ref())
    {
        let response = transport.global().mean_response_time();
        session.prepare_network_timing(2, || response)?;
    }
    if let Some(service) = lan_service.as_deref_mut() {
        service.apply_start_timing(true, false);
    }
    Ok(())
}
