//! Setup-dialog driver for [`crate::app::lan_service::maps::Transfers`] (`Layer::Entry`).

use std::net::SocketAddr;

use anyhow::{Result, anyhow};

use crate::app::App;
use crate::app::AppState;
use crate::app::lan_service::LanService;
use crate::app::lan_service::maps::{MapPumpAction, Transfers};
use crate::app::match_protocol::maps::GeneratedMapManifest;
use crate::app::shell_network_setup as setup;
use crate::app::shell_network_setup::maps as shared;
use crate::app::shell_network_setup::maps::TransferEffect;
use crate::net::lan_messages::SessionScope;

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
            shared::fail_transfer(
                &mut maps,
                &mut state.frontend.network_setup_protocol,
                &state.match_state.session,
            );
            crate::app::online_driver::setup::fail_go(state, setup::GoFailure::Handoff);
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

/// Run the transfer's actions from `action` on and apply what they ask of
/// the client, in order.
fn apply_action(maps: &mut Transfers, state: &mut AppState, action: MapPumpAction) -> Result<()> {
    let mut pending = Some(action);
    while let Some(effect) = shared::transfer_actions(
        maps,
        state.config.game_config(),
        &mut state.frontend.network_setup_protocol,
        &state.maps,
        &mut state.match_state.session,
        &state.process_assets,
        pending.take(),
    )? {
        match effect {
            TransferEffect::RoomNotice(key) => App::show_network_room_notice(state, key),
            TransferEffect::AcceptAsset {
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
            TransferEffect::Finalize { effective } => {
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
        if !shared::align_transfers(
            &mut maps,
            scope,
            state.config.game_config(),
            &mut state.frontend.network_setup_protocol,
            &mut state.frontend.multiplayer_shell_runtime,
            &mut state.match_state.session,
        )? {
            return Ok(());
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
        let custom_message = lan_transfer_failure_message(
            &error,
            maps.current_resource_is_rules(),
            &state.frontend.mods,
            &state.process_assets,
        );
        shared::fail_transfer(
            &mut maps,
            &mut state.frontend.network_setup_protocol,
            &state.match_state.session,
        );
        match custom_message {
            Some(message) => {
                let external = setup::fail_go_handoff_with_message(
                    &mut state.frontend.multiplayer_setup,
                    &mut state.frontend.network_setup_protocol,
                    &mut state.dialogs,
                    &state.strings,
                    message.clone(),
                );
                if external {
                    crate::app::App::fail_external_launch(state, &message);
                }
            }
            None => crate::app::online_driver::setup::fail_go(state, setup::GoFailure::Handoff),
        }
    }
    if let Some(service) = state.match_state.lan_service.as_mut() {
        service.put_maps(maps);
    }
}

pub(super) fn receive(
    game_config: Option<&crate::util::config::GameConfig>,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    source: SocketAddr,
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

/// Notice text for a failed LAN room file transfer, overriding the generic
/// scenario-not-found (`TXT_UNABLE_PLAY_WAAUGH`) handoff failure when the
/// failure came from mismatched gameplay INI roots (such as RA2 mode vs
/// Yuri's Revenge) or unavailable room INIs.
fn lan_transfer_failure_message(
    error: &anyhow::Error,
    current_resource_is_rules: bool,
    mods: &crate::app::mods::Mods,
    process_assets: &crate::app::process_assets::ProcessAssets,
) -> Option<String> {
    if let Some(notice) = error.chain().find_map(|cause| {
        cause.downcast_ref::<crate::app::shell_network_setup::LanAgreementMismatchNotice>()
    }) {
        return Some(notice.0.clone());
    }
    if error
        .chain()
        .any(|cause| cause.is::<crate::rules::room_inis::GameplayIniRootsMismatch>())
    {
        return Some(crate::app::shell_network_setup::agreement::rules_differ_text(
            mods,
            process_assets,
        ));
    }
    current_resource_is_rules.then(|| crate::i18n::tr("VERA:RoomInisUnavailable"))
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::lan_transfer_failure_message;
    use crate::app::mods::Mods;
    use crate::app::process_assets::ProcessAssets;
    use crate::rules::room_inis::GameplayIniRootsMismatch;

    #[test]
    fn gameplay_ini_roots_mismatch_reports_rules_differ_instead_of_missing_scenario() {
        let mods = Mods::default();
        let assets = ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::Numbered { media_index: 2 },
            false,
        );
        let err: anyhow::Error = GameplayIniRootsMismatch.into();
        let wrapped = err.context("installing host room INIs");

        let expected =
            crate::app::shell_network_setup::agreement::rules_differ_text(&mods, &assets);
        assert_eq!(
            lan_transfer_failure_message(&wrapped, true, &mods, &assets),
            Some(expected.clone())
        );
        // Even if the transfer state already moved past the rules asset, the
        // typed mismatch error still produces the rules-differ notice.
        assert_eq!(
            lan_transfer_failure_message(&wrapped, false, &mods, &assets),
            Some(expected)
        );
    }

    #[test]
    fn other_rules_transfer_failure_reports_room_inis_unavailable_while_map_failure_keeps_handoff() {
        let mods = Mods::default();
        let assets = ProcessAssets::new(
            crate::assets::asset_manager::MediaArchiveMode::Numbered { media_index: 2 },
            false,
        );
        let err = anyhow::anyhow!("transfer timed out");

        assert_eq!(
            lan_transfer_failure_message(&err, true, &mods, &assets),
            Some(crate::i18n::tr("VERA:RoomInisUnavailable"))
        );
        assert_eq!(
            lan_transfer_failure_message(&err, false, &mods, &assets),
            None
        );
    }
}
