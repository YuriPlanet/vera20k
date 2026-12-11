//! Options/roster UI/AppState driver for [`crate::app::lan_service::options`] (`Layer::Entry`).

use std::net::SocketAddrV4;

use anyhow::{Result, anyhow, ensure};

use crate::app::App;
use crate::app::AppState;
use crate::app::lan_service::options::{
    ExtendedOptions, ReceivedOptions, TaggedOptionsBody, accepts_guest_setup, admit_host_room,
    build_extended_admissions, host_options, parsed_roster, projected_room, queue_payload,
    validate_host_endpoint,
};
use crate::app::lan_service::{LanService, active_game_name, closed_visit};
use crate::app::match_protocol::network_setup::NetworkSetupRequest;
use crate::app::shell_network_setup::campaign_room;
use crate::app::shell_network_setup::{HostOptions, NetworkSetupEvent};
use crate::net::lan_messages::{SessionScope, game_name_hash};

pub(super) fn publish_options(state: &mut AppState) -> Result<bool> {
    // Generated dependency preparation can exceed a discovery-query interval.
    // A backpressured retry must yield before that work, allowing the existing
    // transport owner to drain. queue_payload retains its final ACK recheck.
    let build_version = {
        let service = state
            .match_state
            .lan_service
            .as_ref()
            .ok_or_else(|| anyhow!("no LAN service"))?;
        if service.queued_setup_count() != 0 {
            return Ok(false);
        }
        service.build_version().to_owned()
    };
    let campaign =
        campaign_room::publication(state.config.game_config(), &state.match_state.session)?;
    if let Some(room) = &campaign {
        campaign_room::verify_current(state.config.game_config(), &state.process_assets, room)?;
    }
    let pack = if campaign.is_none() {
        Some(
            state
                .process_assets
                .local_room_pack(state.match_state.session.room_ini_inputs())?,
        )
    } else {
        None
    };
    let host_inis = pack.as_ref().map(|p| p.manifest.clone());
    state
        .match_state
        .session
        .select_lan_inis(host_inis.clone())?;
    if let Some(pack) = pack {
        state.match_state.session.accept_room_inis(pack)?;
    }
    let agreement = crate::app::shell_network_setup::agreement::local(
        &build_version,
        state.config.game_config(),
        &state.match_state.session,
        &mut state.process_assets,
    )?;
    // The room carries the applied speed, the world's while one is installed:
    // another player's speed event in the last match changed only the world.
    // Build_Options_String reads that global, [0xA8EB60], at 0x005DBC68.
    crate::app::loading::transitions::sync_in_game_options_speed_from_sim(&mut state.match_state);
    let session = &state.match_state.session;
    ensure!(session.host(), "only the host publishes full LAN options");
    let current_speed = state
        .match_state
        .match_presentation
        .in_game_options()
        .game_speed;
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
            random_map: crate::app::shell_network_setup::maps::host_generated_manifest(
                state.config.game_config(),
                &state.frontend.multiplayer_shell_runtime,
                &state.match_state.session,
            )?,
            room: projected_room(
                session,
                state
                    .frontend
                    .multiplayer_shell_runtime
                    .cooperative_difficulty(),
            )?,
        },
    };
    let service = state.match_state.lan_service.as_ref().expect("LAN visit");
    let admissions = build_extended_admissions(service, session);
    let payload = serde_json::to_vec(&ExtendedOptions {
        host_inis,
        agreement: agreement.clone(),
        current_speed,
        game_speed,
        admissions,
        body: body.clone(),
    })?;
    let admitted = queue_payload(
        state.match_state.lan_service.as_mut(),
        &state.match_state.session,
        crate::net::lan_messages::extended_setup::SetupKind::Options,
        payload,
    )?;
    if admitted {
        crate::app::shell_network_setup::invalidate_network_agreement(
            &mut state.frontend.network_setup_protocol,
            &mut state.match_state.session,
        )?;
        let service = state
            .match_state
            .lan_service
            .as_mut()
            .ok_or_else(closed_visit)?;
        service.retain_deferred_setup(|request| {
            !matches!(
                request,
                NetworkSetupRequest::Ready(_) | NetworkSetupRequest::MapStatus(_)
            )
        });
        service.set_setup_agreement(Some(agreement));
        let scope = service.setup_scope().expect("admitted options scope");
        match body {
            TaggedOptionsBody::Stock { random_map, .. } => {
                super::maps::received_options(state, scope, random_map)?
            }
            TaggedOptionsBody::Campaign { room, .. } => {
                state
                    .match_state
                    .session
                    .accept_campaign_room(Some(room), game_speed)?;
                super::maps::clear_campaign_transfer(&mut state.frontend, &mut state.match_state);
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                campaign_room::report_local_files(
                    &state.renderer,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    true,
                )?;
            }
        }
    }
    Ok(admitted)
}

pub(super) fn reapply_received_options(state: &mut AppState) -> Result<()> {
    let Some(envelope) = state
        .match_state
        .lan_service
        .as_ref()
        .and_then(|service| service.received_options_for_current_scope().cloned())
    else {
        return Ok(());
    };
    match &envelope.body {
        TaggedOptionsBody::Stock { room, .. } => {
            let setup = host_options(
                &state.match_state.session,
                state.maps.modes(),
                room,
                envelope.game_speed,
            )?;
            apply_host_room(state, &envelope, Some(setup))
        }
        TaggedOptionsBody::Campaign { .. } => apply_host_room(state, &envelope, None),
    }
}

/// The host's room applied through HostSetup, then the AI rows' inactive
/// words and the applied speed, which HostSetup does not own.
fn apply_host_room(
    state: &mut AppState,
    envelope: &ExtendedOptions,
    host_setup: Option<HostOptions>,
) -> Result<()> {
    match (&envelope.body, host_setup) {
        (TaggedOptionsBody::Stock { room, .. }, Some(options)) => {
            state
                .match_state
                .session
                .accept_campaign_room(None, envelope.game_speed)?;
            crate::app::shell_network_setup::service_event(
                state,
                NetworkSetupEvent::HostSetup(options),
            )?;
            state
                .match_state
                .session
                .accept_network_inactive_ai_options(room.ai)?;
        }
        (TaggedOptionsBody::Campaign { room, seed }, None) => {
            state
                .match_state
                .session
                .accept_campaign_room(Some(room.clone()), envelope.game_speed)?;
            state.match_state.session.set_network_start_seed(*seed)?;
            let verified = campaign_room::verify_current(
                state.config.game_config(),
                &state.process_assets,
                room,
            );
            if let Err(error) = &verified {
                log::info!("Campaign room files refused: {error:#}");
            }
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            campaign_room::report_local_files(
                &state.renderer,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                verified.is_ok(),
            )?;
        }
        _ => anyhow::bail!("LAN host setup projection does not match its options body"),
    }
    envelope.apply_current_speed(state.match_state.match_presentation.in_game_options_mut());
    Ok(())
}

pub(super) fn receive_extended(
    state: &mut AppState,
    source: SocketAddrV4,
    bytes: &[u8],
    now: u32,
) -> Result<()> {
    if !accepts_guest_setup(
        &state.match_state.session,
        state.frontend.multiplayer_setup.is_some()
            && state.frontend.network_setup_protocol.is_some(),
    ) {
        return Ok(());
    }
    let host = state
        .match_state
        .lan_service
        .as_ref()
        .and_then(LanService::admitted_host)
        .map(|(name, endpoint)| (name.to_owned(), endpoint))
        .ok_or_else(|| anyhow!("no admitted LAN host"))?;
    validate_host_endpoint(&state.match_state.session, &host, source, &host.0)?;
    let scope = crate::net::lan_messages::extended_setup::fragment_scope(bytes)?;
    ensure!(
        state
            .match_state
            .lan_service
            .as_ref()
            .and_then(LanService::setup_scope)
            .is_some_and(|expected| expected.epoch == scope.epoch),
        "extended setup belongs to an old LAN admission"
    );
    let complete = state
        .match_state
        .lan_service
        .as_mut()
        .expect("admitted LAN service")
        .receive_extended_fragment(bytes, now)?;
    let Some((kind, bytes)) = complete else {
        return Ok(());
    };
    let game = active_game_name(
        state.match_state.lan_service.as_ref(),
        &state.match_state.session,
    )
    .ok_or_else(|| anyhow!("no active LAN game"))?;
    ensure!(
        bytes.len() >= 4 && bytes[..4] == game_name_hash(&game).to_le_bytes(),
        "different LAN game"
    );
    let bytes = &bytes[4..];
    match kind {
        crate::net::lan_messages::extended_setup::SetupKind::Options => {
            if state
                .match_state
                .lan_service
                .as_ref()
                .and_then(LanService::setup_scope)
                .is_some_and(|current| scope.revision < current.revision)
            {
                return Ok(());
            }
            let result = ExtendedOptions::decode(bytes)
                .map_err(anyhow::Error::from)
                .and_then(|options| receive_host_options(state, scope, options, host));
            if result.is_err() {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let step = super::reject_setup_compatibility(
                    &state.renderer,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &crate::i18n::tr("VERA:LanOptionsInvalid"),
                );
                App::apply_step(state, step);
            }
            result
        }
        crate::net::lan_messages::extended_setup::SetupKind::Roster => {
            let names: Vec<String> = serde_json::from_slice(bytes)?;
            let rows = parsed_roster(&state.match_state.session, &names)?;
            state.match_state.session.accept_network_roster(rows)?;
            state.platform.window.request_redraw();
            Ok(())
        }
    }
}

fn receive_host_options(
    state: &mut AppState,
    scope: SessionScope,
    options: ExtendedOptions,
    host: (String, SocketAddrV4),
) -> Result<()> {
    let (host_setup, departed) = admit_host_room(
        state
            .match_state
            .lan_service
            .as_mut()
            .ok_or_else(closed_visit)?,
        &state.match_state.session,
        state.maps.modes(),
        scope,
        &options,
        &host,
    )?;
    // A snapshot retires old endpoints through the same owner as Type10.
    // This covers a lost departure followed by a new proof for that endpoint.
    for endpoint in departed {
        if let Some(index) = state.match_state.session.network_endpoint_source(endpoint) {
            crate::app::shell_network_setup::service_event(
                state,
                NetworkSetupEvent::ParticipantLeft { index },
            )?;
        }
    }
    crate::app::shell_network_setup::invalidate_network_agreement(
        &mut state.frontend.network_setup_protocol,
        &mut state.match_state.session,
    )?;
    apply_host_room(state, &options, host_setup)?;
    state
        .match_state
        .session
        .select_lan_inis(options.host_inis.clone())?;
    match &options.body {
        TaggedOptionsBody::Stock { random_map, .. } => {
            super::maps::received_options(state, scope, random_map.clone())?
        }
        TaggedOptionsBody::Campaign { .. } => {
            super::maps::clear_campaign_transfer(&mut state.frontend, &mut state.match_state)
        }
    }
    state
        .match_state
        .lan_service
        .as_mut()
        .ok_or_else(closed_visit)?
        .set_received_options(ReceivedOptions {
            scope,
            envelope: options,
        });
    Ok(())
}
