//! Setup-dialog driver for [`crate::app::lan_service::maps::Transfers`] (`Layer::Entry`).

use std::net::SocketAddrV4;

use anyhow::{Result, anyhow};

use crate::app::App;
use crate::app::AppState;
use crate::app::lan_service::LanService;
use crate::app::lan_service::maps::{MapPumpAction, Transfers};
use crate::app::match_protocol::maps::GeneratedMapManifest;
use crate::app::online_steps::ClientStep;
use crate::app::shell_network_setup as setup;
use crate::app::shell_network_setup::maps as shared;
use crate::map::source::TransferResource;
use crate::net::lan_messages::SessionScope;

fn fail_transfer(
    maps: &mut Transfers,
    network_setup_protocol: &mut Option<setup::NetworkSetupProtocol>,
    session: &crate::app::match_runtime::session::MatchSession,
) -> ClientStep {
    maps.fail();
    setup::set_network_map_progress(network_setup_protocol, session, None);
    ClientStep::Now(Box::new(crate::app::online_driver::setup::fail_go_handoff))
}

pub(super) fn received_options(
    state: &mut AppState,
    scope: SessionScope,
    generated: Option<GeneratedMapManifest>,
) -> Result<()> {
    let mut maps = state
        .match_state
        .lan_service
        .as_mut()
        .ok_or_else(|| anyhow!("no LAN service"))?
        .take_maps();
    let result = maps.select(
        &mut state.frontend.multiplayer_shell_runtime,
        &mut state.match_state.session,
        scope,
        generated,
    );
    match &result {
        Ok(Some(total)) => {
            setup::set_network_map_progress(
                &mut state.frontend.network_setup_protocol,
                &state.match_state.session,
                Some((0, *total)),
            );
        }
        Ok(None) => {}
        Err(_) => {
            let step = fail_transfer(
                &mut maps,
                &mut state.frontend.network_setup_protocol,
                &state.match_state.session,
            );
            App::apply_step(state, step);
        }
    }
    // The step above runs with the whole app state and can close the visit;
    // the transfer state then ends with the service it belonged to.
    if let Some(service) = state.match_state.lan_service.as_mut() {
        service.put_maps(maps);
    }
    result.map(|_| ())
}

pub(super) fn clear_campaign_transfer(
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
) {
    if let Some(service) = &mut match_state.lan_service {
        service.cancel_maps();
    }
    setup::set_network_map_progress(
        &mut frontend.network_setup_protocol,
        &match_state.session,
        None,
    );
}

fn apply_action(maps: &mut Transfers, state: &mut AppState, action: MapPumpAction) -> Result<()> {
    let mut pending = Some(action);
    while let Some(current) = pending.take() {
        match current {
            MapPumpAction::RoomNotice(key) => {
                App::apply_step(state, ClientStep::RoomNotice(key));
            }
            MapPumpAction::Progress(progress) => {
                setup::set_network_map_progress(
                    &mut state.frontend.network_setup_protocol,
                    &state.match_state.session,
                    progress,
                );
            }
            MapPumpAction::NeedLocalSource { resource } => {
                let local = shared::local_transfer_source(
                    state.config.game_config(),
                    &mut state.frontend.network_setup_protocol,
                    &state.maps,
                    &state.match_state.session,
                    &state.process_assets,
                    resource,
                )?;
                let settings_dir = state
                    .config
                    .game_config()
                    .map(|config| config.paths.settings_dir());
                pending = maps.provide_local_source(
                    settings_dir,
                    &mut state.match_state.session,
                    &state.process_assets,
                    local,
                )?;
            }
            MapPumpAction::NeedHostPreview { bytes } => {
                let source = shared::local_transfer_source(
                    state.config.game_config(),
                    &mut state.frontend.network_setup_protocol,
                    &state.maps,
                    &state.match_state.session,
                    &state.process_assets,
                    TransferResource::Preview,
                )?;
                pending =
                    maps.provide_host_preview(&mut state.match_state.session, source, bytes)?;
            }
            MapPumpAction::AcceptTransferAsset {
                loaded,
                resource,
                generated,
            } => {
                shared::accept_transfer_asset(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.multiplayer_shell_runtime,
                    state.frontend.scores.coop_score_page_mut(),
                    &mut state.frontend.network_setup_protocol,
                    &mut state.maps,
                    &mut state.match_state.session,
                    &state.process_assets,
                    loaded,
                    resource,
                    generated.as_ref(),
                )?;
                pending = maps.advance_after_resource();
            }
            MapPumpAction::Finalize { effective } => {
                let source = state
                    .match_state
                    .session
                    .network_local_map_source()
                    .cloned()
                    .ok_or_else(|| anyhow!("verified LAN map source missing"))?;
                // A downloaded seed can change selected-mode/RMG rules. Recompute
                // through ProcessAssets before K1/Ready acknowledges the host identity.
                super::verify_setup_agreement(state)?;
                let route = state.frontend.chrome.shell_route();
                let session_mode = state.match_state.session_mode();
                setup::accept_network_map_source(
                    &state.renderer,
                    route,
                    &mut state.frontend.multiplayer_setup,
                    &mut state.frontend.network_setup_protocol,
                    &mut state.frontend.wol,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &mut state.match_state.session,
                    session_mode,
                    &state.strings,
                    source,
                    effective,
                )?;
                maps.mark_finalized();
            }
        }
    }
    Ok(())
}

pub(super) fn poll(state: &mut AppState) {
    if state.match_state.session.campaign_room().is_some() {
        return;
    }
    // A direct spawn's map is the launcher's file; nothing is transferred.
    if state
        .match_state
        .lan_service
        .as_ref()
        .is_some_and(LanService::is_preadmitted)
    {
        return;
    }
    let scope = state
        .match_state
        .lan_service
        .as_ref()
        .and_then(LanService::setup_scope);
    let mut maps = match state.match_state.lan_service.as_mut() {
        Some(service) => service.take_maps(),
        None => return,
    };
    let result = (|| -> Result<()> {
        let Some(scope) = scope.filter(|scope| scope.revision > 0) else {
            if maps.has_active_work() {
                maps.cancel();
                setup::set_network_map_progress(
                    &mut state.frontend.network_setup_protocol,
                    &state.match_state.session,
                    None,
                );
            }
            return Ok(());
        };
        if state.frontend.network_setup_protocol.is_none()
            || state.match_state.session.network_setup().is_none()
        {
            if maps.has_active_work() {
                maps.cancel();
                setup::set_network_map_progress(
                    &mut state.frontend.network_setup_protocol,
                    &state.match_state.session,
                    None,
                );
            }
            return Ok(());
        }
        if state.match_state.session.host() && maps.scope() != Some(scope) {
            let generated = shared::host_generated_manifest(
                state.config.game_config(),
                &state.frontend.multiplayer_shell_runtime,
                &state.match_state.session,
            )?;
            if let Some(total) = maps.select(
                &mut state.frontend.multiplayer_shell_runtime,
                &mut state.match_state.session,
                scope,
                generated,
            )? {
                setup::set_network_map_progress(
                    &mut state.frontend.network_setup_protocol,
                    &state.match_state.session,
                    Some((0, total)),
                );
            }
        }
        if maps.scope().is_some_and(|current| current != scope) {
            maps.cancel();
            setup::set_network_map_progress(
                &mut state.frontend.network_setup_protocol,
                &state.match_state.session,
                None,
            );
        }
        while let Some(action) =
            maps.step_state(&mut state.match_state.session, &mut state.process_assets)?
        {
            apply_action(&mut maps, state, action)?;
        }
        maps.flush_worker_job()?;
        let service = state
            .match_state
            .lan_service
            .as_mut()
            .ok_or_else(|| anyhow!("no LAN service"))?;
        maps.poll_network(service, &state.match_state.session)
    })();
    if let Err(error) = result {
        log::warn!("LAN room file transfer failed: {error:#}");
        if maps.current_resource_is_rules() {
            App::apply_step(state, ClientStep::RoomNotice("VERA:RoomInisUnavailable"));
        }
        let step = fail_transfer(
            &mut maps,
            &mut state.frontend.network_setup_protocol,
            &state.match_state.session,
        );
        App::apply_step(state, step);
    }
    if let Some(service) = state.match_state.lan_service.as_mut() {
        service.put_maps(maps);
    }
}

pub(super) fn receive(
    game_config: Option<&crate::util::config::GameConfig>,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    source: SocketAddrV4,
    bytes: &[u8],
) -> Result<()> {
    let (scope, admitted_host, mut maps) = {
        let service = match_state
            .lan_service
            .as_mut()
            .ok_or_else(|| anyhow!("no LAN service"))?;
        (
            service.setup_scope(),
            service.admitted_host().map(|(_, endpoint)| endpoint),
            service.take_maps(),
        )
    };
    let settings_dir = game_config.map(|config| config.paths.settings_dir());
    let result = maps.receive_packet(
        settings_dir,
        scope,
        admitted_host,
        &match_state.session,
        source,
        bytes,
    );
    if let Ok(Some(progress)) = result {
        setup::set_network_map_progress(
            &mut frontend.network_setup_protocol,
            &match_state.session,
            Some(progress),
        );
    }
    // As in `received_options`: a closed visit takes its transfer state along.
    if let Some(service) = match_state.lan_service.as_mut() {
        service.put_maps(maps);
    }
    result.map(|_| ())
}
