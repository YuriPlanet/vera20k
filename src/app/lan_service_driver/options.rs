//! Options/roster UI/AppState driver for [`crate::app::lan_service::options`] (`Layer::Entry`).

use std::net::SocketAddr;

use anyhow::{Result, anyhow, ensure};

use crate::app::AppState;
use crate::app::lan_service::options::{
    ExtendedOptions, ReceivedOptions, TaggedOptionsBody, accepts_guest_setup, admit_host_room,
    host_options, parsed_roster, validate_host_endpoint,
};
use crate::app::lan_service::{LanService, active_game_name, closed_visit};
use crate::app::shell_network_setup::campaign_room;
use crate::app::shell_network_setup::{HostOptions, NetworkSetupEvent};
use crate::net::lan_messages::{SessionScope, game_name_hash};

pub(super) fn publish_options(state: &mut AppState) -> Result<bool> {
    if let Some(service) = state.match_state.lan_service.as_mut() {
        service.set_local_mod_order(state.frontend.mods.active_multi().to_vec());
    }
    let Some(published) = crate::app::shell_network_setup::publish_lan_options(
        state.config.game_config(),
        &mut state.process_assets,
        &mut state.match_state.lan_service,
        &mut state.match_state.session,
        state.match_state.match_presentation.in_game_options_mut(),
        state.match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        &state.frontend.multiplayer_shell_runtime,
        &mut state.frontend.network_setup_protocol,
    )?
    else {
        return Ok(false);
    };
    match published.body {
        TaggedOptionsBody::Stock { random_map, .. } => {
            super::maps::received_options(state, published.scope, random_map)?
        }
        TaggedOptionsBody::Campaign { room, .. } => {
            state
                .match_state
                .session
                .accept_campaign_room(Some(room), published.game_speed)?;
            super::maps::clear_campaign_transfer(&mut state.frontend, &mut state.match_state);
            let route = state.frontend.chrome.shell_route();
            let session_mode = state.match_state.session_mode();
            campaign_room::report_local_files(
                &state.renderer,
                route,
                &mut state.frontend.multiplayer_setup,
                &mut state.frontend.network_setup_protocol,
                &mut state.frontend.wol,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.match_state.session,
                session_mode,
                &state.strings,
                true,
            )?;
        }
    }
    Ok(true)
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
    // The host's Auto-ready first, so these options' own Accept follows it.
    if let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
        protocol.set_auto_ready(envelope.auto_ready.unwrap_or(true));
    }
    match (&envelope.body, host_setup) {
        (TaggedOptionsBody::Stock { room, .. }, Some(options)) => {
            state
                .match_state
                .session
                .accept_campaign_room(None, envelope.game_speed)?;
            crate::app::online_driver::setup::service_event(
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
            let route = state.frontend.chrome.shell_route();
            let session_mode = state.match_state.session_mode();
            campaign_room::report_local_files(
                &state.renderer,
                route,
                &mut state.frontend.multiplayer_setup,
                &mut state.frontend.network_setup_protocol,
                &mut state.frontend.wol,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.match_state.session,
                session_mode,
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
    source: SocketAddr,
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
                super::reject_setup_compatibility(state, &crate::i18n::tr("VERA:LanOptionsInvalid"));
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
    host: (String, SocketAddr),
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
            crate::app::online_driver::setup::service_event(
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
    state.match_state.lan_service.as_mut().ok_or_else(closed_visit)?
        .invalidate_guest_automation_scope(scope);
    let mod_mismatch = crate::app::shell_network_setup::mod_order_mismatch_message(
        options.host_mod_order.as_deref(),
        state.frontend.mods.active_multi(),
    );
    state
        .match_state
        .lan_service
        .as_mut()
        .ok_or_else(closed_visit)?
        .set_received_options(ReceivedOptions {
            scope,
            envelope: options,
        });
    if let Some(notice) = mod_mismatch
        && state
            .match_state
            .lan_service
            .as_mut()
            .is_some_and(|service| service.remember_mod_mismatch_notice(&notice))
    {
        let session_mode = state.match_state.session_mode();
        let mut targets = state.frontend.chat_targets();
        crate::app::shell_lan::append_room_chat(
            &state.renderer,
            &mut targets,
            &mut state.dialogs,
            &state.shell_layout,
            &state.match_state.session,
            session_mode,
            crate::ui::lan_shell::LanChatLine {
                text: notice.encode_utf16().collect(),
                color: u32::MAX,
            },
        );
    }
    Ok(())
}
