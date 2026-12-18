//! The LAN service's setup steps: each reads the service and the few owners
//! it needs and returns what the client does next as data.

use anyhow::{Result, anyhow, ensure};

use super::campaign_room;
use super::observe_lan_go_transport;
use super::{LanGoReceiveMode, NetworkSetupProtocol, agreement, lan_go_receive_mode};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::lan_service::options::{
    ExtendedOptions, TaggedOptionsBody, build_extended_admissions, projected_room, queue_payload,
};
use crate::app::lan_service::{LanService, closed_visit};
use crate::app::match_protocol::network_setup::NetworkSetupRequest;
use crate::app::match_runtime::session::MatchSession;
use crate::app::mods::Mods;
use crate::app::process_assets::ProcessAssets;
use crate::net::lan_messages::SessionScope;
use crate::sim::world::Simulation;
use crate::ui::shell::in_game_options_state::InGameOptionsState;
use crate::util::config::GameConfig;

/// Why a LAN guest's agreement recheck failed.
pub enum LanRecheckError {
    /// The host's agreement is not admitted.
    NotAdmitted,
    /// The room refuses the game: the line its chat shows, and the error.
    Refused {
        message: String,
        error: anyhow::Error,
    },
}

/// Recheck after a received map/seed closure is installed, before status1,
/// Ready or GO. The selected host mode is already admitted by HostSetup.
pub fn recheck_lan(
    lan_service: Option<&LanService>,
    game_config: Option<&GameConfig>,
    session: &MatchSession,
    process_assets: &mut ProcessAssets,
    mods: &Mods,
) -> std::result::Result<(), LanRecheckError> {
    let service = lan_service.ok_or(LanRecheckError::NotAdmitted)?;
    let expected = service
        .setup_agreement()
        .cloned()
        .ok_or(LanRecheckError::NotAdmitted)?;
    let actual = agreement::local(
        service.build_version(),
        game_config,
        session,
        process_assets,
    )
    .map_err(|error| LanRecheckError::Refused {
        message: crate::i18n::tr("VERA:LanRulesUnavailable"),
        error,
    })?;
    if expected != actual {
        // VERA: say what this game changes. The build is the same: the join
        // refuses another, and so does `options::admit_host_room`.
        return Err(LanRecheckError::Refused {
            message: agreement::rules_differ_text(mods, process_assets),
            error: anyhow!("LAN selected-mode agreement mismatch"),
        });
    }
    Ok(())
}

/// What one pass over the LAN GO transport leads to.
pub enum LanGoStep {
    /// Nothing yet.
    Wait,
    /// A retired failed send is not proof that its final fragment or GO
    /// arrived: the handoff fails through the setup owner instead of loading.
    DeliveryFailed,
    /// The GO drain is complete and the service has its start timing: a
    /// guest records `guest_timing` as its response time, then GO completes.
    Completed { guest_timing: Option<u32> },
}

/// One pass over the LAN GO transport: the service observes its queue, and
/// the setup owner decides whether the handoff fails, waits or completes.
pub fn lan_go_step(
    lan_service: &mut Option<LanService>,
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &MatchSession,
    now: u32,
    service_ok: bool,
) -> LanGoStep {
    let Some(observation) = lan_service
        .as_ref()
        .and_then(|service| service.go_transport_observation(service_ok))
    else {
        return LanGoStep::Wait;
    };
    if !observation.service_ok && lan_go_receive_mode(protocol.as_ref()) != LanGoReceiveMode::Normal
    {
        return LanGoStep::DeliveryFailed;
    }
    // VERA's larger setup can remain outside the native160-slot owner. Do
    // not enter or complete the native GO drain until both are empty.
    let queued = observation.queued;
    if queued != 0 || !observe_lan_go_transport(protocol, now, queued, observation.service_ok) {
        return LanGoStep::Wait;
    }
    let Some(service) = lan_service.as_mut() else {
        return LanGoStep::Wait;
    };
    let host = session.host();
    service.apply_start_timing(host, true);
    LanGoStep::Completed {
        guest_timing: (!host).then_some(observation.response_time),
    }
}

/// The host's LAN options as the transport admitted them: the scope they
/// went out in, their body and the room's game speed.
pub struct LanOptionsPublished {
    pub scope: SessionScope,
    pub body: TaggedOptionsBody,
    pub game_speed: i32,
}

/// Build the host's full LAN options and queue them. `None` while earlier
/// setup traffic still waits or when the transport did not admit them; once
/// admitted, the room's agreement restarts and the service keeps the new one.
pub fn publish_lan_options(
    game_config: Option<&GameConfig>,
    process_assets: &mut ProcessAssets,
    lan_service: &mut Option<LanService>,
    session: &mut MatchSession,
    in_game_options: &mut InGameOptionsState,
    world: Option<&Simulation>,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    protocol: &mut Option<NetworkSetupProtocol>,
) -> Result<Option<LanOptionsPublished>> {
    // Generated dependency preparation can exceed a discovery-query interval.
    // A backpressured retry must yield before that work, allowing the existing
    // transport owner to drain. queue_payload retains its final ACK recheck.
    let build_version = {
        let service = lan_service
            .as_ref()
            .ok_or_else(|| anyhow!("no LAN service"))?;
        if service.queued_setup_count() != 0 {
            return Ok(None);
        }
        service.build_version().to_owned()
    };
    let campaign = campaign_room::publication(game_config, process_assets, session)?;
    if let Some(room) = &campaign {
        campaign_room::verify_current(game_config, process_assets, room)?;
    }
    let pack = if campaign.is_none() {
        Some(process_assets.local_room_pack(session.room_ini_inputs())?)
    } else {
        None
    };
    let host_inis = pack.as_ref().map(|p| p.manifest.clone());
    session.select_lan_inis(host_inis.clone())?;
    if let Some(pack) = pack {
        session.accept_room_inis(pack)?;
    }
    let agreement = agreement::local(&build_version, game_config, session, process_assets)?;
    // The room carries the applied speed, the world's while one is installed:
    // another player's speed event in the last match changed only the world.
    crate::app::input::in_game_options::mirror_world_speed(in_game_options, world);
    ensure!(session.host(), "only the host publishes full LAN options");
    let current_speed = in_game_options.game_speed;
    let game_speed = session
        .network_setup()
        .ok_or_else(|| anyhow!("no setup"))?
        .options
        .game_speed;
    let body = match &campaign {
        Some(room) => TaggedOptionsBody::Campaign {
            room: room.clone(),
            seed: session
                .network_start_seed()
                .ok_or_else(|| anyhow!("host seed is not initialized"))?,
        },
        None => TaggedOptionsBody::Stock {
            random_map: super::maps::host_generated_manifest(
                game_config,
                multiplayer_shell_runtime,
                session,
            )?,
            room: projected_room(session, multiplayer_shell_runtime.cooperative_difficulty())?,
        },
    };
    let service = lan_service.as_ref().expect("LAN visit");
    let admissions = build_extended_admissions(service, session);
    let payload = serde_json::to_vec(&ExtendedOptions {
        host_inis,
        agreement: agreement.clone(),
        current_speed,
        game_speed,
        admissions,
        body: body.clone(),
        auto_ready: protocol
            .as_ref()
            .filter(|protocol| !protocol.auto_ready())
            .map(|_| false),
    })?;
    let admitted = queue_payload(
        lan_service.as_mut(),
        session,
        crate::net::lan_messages::extended_setup::SetupKind::Options,
        payload,
    )?;
    if admitted {
        super::invalidate_network_agreement(protocol, session)?;
        let service = lan_service.as_mut().ok_or_else(closed_visit)?;
        service.retain_deferred_setup(|request| {
            !matches!(
                request,
                NetworkSetupRequest::Ready(_) | NetworkSetupRequest::MapStatus(_)
            )
        });
        service.set_setup_agreement(Some(agreement));
        let scope = service.setup_scope().expect("admitted options scope");
        return Ok(Some(LanOptionsPublished {
            scope,
            body,
            game_speed,
        }));
    }
    Ok(None)
}
