//! Pure match-start protocol helpers for the online live service
//! (`Layer::Services`). Client-level start/watch orchestration lives in
//! `crate::app::shell_wol_driver::live_service::match_start` (`Layer::Entry`).

use super::{DecodedRelayGrant, LiveService, wire};
use crate::app::external_launch::ExternalMatchResult;
use crate::app::frontend::spawn_ini::SpawnExpectations;
use crate::app::match_runtime::session::MatchSession;
use crate::app::process_assets::ProcessAssets;
use crate::app::spawn_room::{self, SpawnRoom};
use crate::net::reliable::{LanConnectionConfig, LanConnections, RetryTiming};
use crate::net::udp::{LanUdpTransport, UdpBindConfig};
use crate::util::config::GameConfig;
use crate::util::time::Instant;
use anyhow::{Result, ensure};
use std::net::{Ipv4Addr, SocketAddr};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct StartDataMismatch(pub &'static str);

/// The user whose seat a watcher takes: the first in source order who plays
/// rather than observes, or, where only AI play and everyone observes, the
/// first one, whose seat shows the observer's sidebar and the whole map.
pub fn followed_user<'a>(
    users: &'a [wire::WatchedUser],
    humans: &[crate::skirmish_launch::SkirmishHumanSlot],
) -> Option<&'a str> {
    let plays = |user: &&wire::WatchedUser| {
        humans
            .iter()
            .any(|human| human.name.eq_ignore_ascii_case(&user.name) && !human.is_observer())
    };
    users
        .iter()
        .find(plays)
        .or_else(|| {
            users
                .first()
                .filter(|_| humans.iter().all(|human| human.is_observer()))
        })
        .map(|user| user.name.as_str())
}

/// Bind and configure the authenticated UDP relay socket for an admitted start.
pub fn build_relay_transport(
    address: SocketAddr,
    gateway: Option<String>,
    grant: DecodedRelayGrant,
    user_count: usize,
) -> Result<LanUdpTransport> {
    let connections = LanConnections::new(
        LanConnectionConfig {
            max_peers: crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT - 1,
            ..Default::default()
        },
        RetryTiming::RELAY,
    );
    let any = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
    let mut transport = LanUdpTransport::bind(
        UdpBindConfig {
            primary: any,
            alternate: any,
        },
        connections,
    )?;
    transport.set_relay_gateway(gateway);
    transport.enable_relay(address, &grant.ticket, grant.key, grant.payload_key)?;
    if let Some(roster) = &grant.federation {
        transport.set_federation_roster(roster)?;
    }
    let certificate = crate::net::udp::OrderingCertificate::parse(&grant.ordering_certificate)?;
    ensure!(
        certificate.sources_mask == (1u32 << user_count) - 1,
        "gameplay clock roster differs"
    );
    transport.set_ordering_certificate(grant.ordering_certificate)?;
    transport.start_io_pump(crate::app::match_runtime::frame_pacer::wall_clock_bucket)?;
    Ok(transport)
}

/// Every canonical source's relay peer identity and the agreed seed.
pub fn bind_relay_roster(
    session: &mut MatchSession,
    names: &[String],
    seed: u32,
) -> Result<()> {
    for (source, name) in names.iter().enumerate() {
        session.bind_network_endpoint(
            name,
            crate::net::udp::relay_peer_endpoint(u8::try_from(source)?)?,
        )?;
    }
    session.set_network_start_seed(seed)
}

/// docs/en/spawn.md "Online rooms": the official rules the room pinned, from
/// this installation or the files the launcher's probe fetched, then this
/// game's agreement under them, which the room's other players report too.
pub fn play_room_rules(
    build_version: &str,
    config: Option<&GameConfig>,
    session: &mut MatchSession,
    process_assets: &mut ProcessAssets,
    room: &SpawnRoom,
    expected: &SpawnExpectations,
) -> Result<()> {
    let cache = spawn_room::official_rules_cache(config);
    let pin = &room.official_ruleset;
    ensure!(
        spawn_room::take_official_rules(session, process_assets, cache.as_deref(), pin.clone())?,
        "this computer lacks the room's official rules {}: the probe fetches them (--room with --service-url)",
        pin.version
    );
    let agreement = crate::app::shell_network_setup::agreement::local(
        build_version,
        config,
        session,
        process_assets,
    )?;
    log::info!(
        "Room rules: official {} {}, rules digest {}",
        pin.version,
        pin.source_sha256,
        agreement.rules_digest
    );
    expected.rules_mismatch(|| Ok(agreement.rules_digest))
}

pub fn begin_spawned_exit_cleanup(
    service: &mut LiveService,
    result: ExternalMatchResult,
    opponents_left: bool,
    now: Instant,
) {
    if service.spawned_watch.is_some() || service.was_spawned_watch {
        // A watch is no match of this player's: it finishes and leaves
        // nothing (docs/en/spawn.md "Watching").
        return;
    }
    let pending = service.pending.take();
    if service.match_id.is_some() {
        if service.finishing.is_none() {
            service.finish_result = Some(result.as_str());
            service.finish_opponents_left = opponents_left;
            service.begin_finish(now);
        }
    } else if let Some(pending) =
        pending.filter(|pending| pending.resume_pings.is_none() || service.finish_can_return)
    {
        if service.back_to_room {
            // Abort a fresh pending match on the lobby without leaving the
            // custom room. One the player was coming back to counts them as
            // there already, so it hears that they are away again.
            service.hold_match(Some(pending.match_id));
            service.begin_finish(now);
        } else {
            service.begin_leave(now);
        }
    } else if !service.back_to_room {
        service.begin_leave(now);
    }
}
