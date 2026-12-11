//! Entry-layer shell/UI driver for online map & official-rules transfers
//! (`Layer::Entry`), delegating state transitions to
//! `crate::app::shell_wol::live_service::maps::Transfers` (`Layer::Services`).

use super::notice;
use crate::app::PlatformState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::maps as shared_maps;
use crate::app::shell_network_setup::{accept_network_map_source, set_network_map_progress};
use crate::app::shell_wol::live_service::maps::{
    BeginMapOutcome, FailureNotice, MapPollPrepared, MapResponseOutcome, Transfers,
};
use crate::app::shell_wol::live_service::{LiveService, http};
use crate::app::shell_wol::lobby;
use crate::app::strings::Strings;
use crate::map::source::TransferResource;
use crate::ui::shell::controller::DialogController;
use anyhow::{Result, anyhow};

pub(super) fn cancel(
    frontend: &mut FrontendState,
    window: &crate::app::state::PlatformWindow,
    session: &MatchSession,
    service: &mut LiveService,
) {
    service.maps_mut().cancel_state();
    crate::app::shell_network_setup::close_missing_map_offer(
        window,
        &mut frontend.multiplayer_setup,
    );
    set_network_map_progress(&mut frontend.network_setup_protocol, session, None);
}

pub(super) fn poll(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    platform: &PlatformState,
    config: &crate::app::config::Config,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    service: &mut LiveService,
) {
    let mut transfers = service.take_maps();
    if let Err(error) = poll_inner(
        &mut transfers,
        frontend,
        dialogs,
        shell_layout,
        maps,
        platform,
        config,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        renderer,
        service,
    ) {
        log::warn!("Online room file transfer failed: {error:#}");
        fail_transfers(
            &mut transfers,
            frontend,
            dialogs,
            shell_layout,
            maps,
            &platform.window,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets,
            strings,
            renderer,
        );
    }
    service.put_maps(transfers);
}

fn poll_inner(
    transfers: &mut Transfers,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    platform: &PlatformState,
    config: &crate::app::config::Config,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    service: &mut LiveService,
) -> Result<()> {
    let current_room = lobby::current_channel(frontend.wol.as_ref()).map(|channel| channel.name);
    let download_agreed = crate::app::shell_network_setup::missing_map_download_agreed(
        frontend.multiplayer_setup.as_ref(),
    );
    let prepared = transfers.prepare_poll(
        &match_state.session,
        process_assets,
        current_room.as_deref(),
        download_agreed,
    )?;
    let total = match prepared {
        MapPollPrepared::Done {
            dismiss_offer,
            clear_progress,
        } => {
            if dismiss_offer {
                crate::app::shell_network_setup::close_missing_map_offer(
                    &platform.window,
                    &mut frontend.multiplayer_setup,
                );
            }
            if clear_progress {
                set_network_map_progress(
                    &mut frontend.network_setup_protocol,
                    &match_state.session,
                    None,
                );
            }
            return Ok(());
        }
        MapPollPrepared::CampaignRulesReady {
            dismiss_offer,
            watching,
        } => {
            if dismiss_offer {
                crate::app::shell_network_setup::close_missing_map_offer(
                    &platform.window,
                    &mut frontend.multiplayer_setup,
                );
            }
            if let Some(protocol) = &mut frontend.network_setup_protocol {
                let verified =
                    crate::app::match_protocol::campaign_room::local_map_verified(&match_state.session)
                        == Some(true);
                protocol.finish_campaign_rules(verified, watching);
            }
            return Ok(());
        }
        MapPollPrepared::BeginResource {
            dismiss_offer,
            resource,
            host,
            total,
        } => {
            if dismiss_offer {
                crate::app::shell_network_setup::close_missing_map_offer(
                    &platform.window,
                    &mut frontend.multiplayer_setup,
                );
            }
            if resource == TransferResource::Rules {
                transfers.begin_rules_resource(
                    service,
                    &mut match_state.session,
                    config.game_config(),
                    process_assets,
                )?;
            } else {
                let game_config = config
                    .game_config()
                    .ok_or_else(|| anyhow!("no asset directory"))?;
                let local = if resource == TransferResource::Map
                    && host
                    && match_state.session.official_ruleset().is_some()
                {
                    let session = &mut match_state.session;
                    let file = session
                        .network_setup()
                        .and_then(|setup| setup.selected_map_file.as_deref())
                        .ok_or_else(|| anyhow!("no selected online map"))?;
                    let metadata = session
                        .network_map_metadata()
                        .ok_or_else(|| anyhow!("no selected map metadata"))?;
                    let assets = process_assets
                        .manager()
                        .ok_or_else(|| anyhow!("assets missing"))?;
                    let ares = process_assets.reads_ares_way();
                    let loaded = maps.catalog().recheck_host_map(
                        file,
                        metadata,
                        &game_config.paths.ra2_dir,
                        assets,
                        ares,
                        session.network_local_map_source(),
                    );
                    if let Some(loaded) = loaded {
                        let effective = crate::map::source::effective_network_map_digest(
                            &loaded.ini,
                            false,
                            ares,
                        );
                        if shared_maps::republish_changed_map(
                            effective.clone(),
                            session,
                            &mut frontend.network_setup_protocol,
                        )? {
                            session.accept_external_network_map_source(loaded.source, effective)?;
                            transfers.deactivate();
                            return Ok(());
                        }
                        shared_maps::install_authored_preview(
                            &mut frontend.network_setup_protocol,
                            &loaded,
                        )?;
                        Some(loaded.source)
                    } else {
                        None
                    }
                } else {
                    shared_maps::local_transfer_source(
                        config.game_config(),
                        frontend,
                        maps,
                        &match_state.session,
                        process_assets,
                        resource,
                    )?
                };
                match transfers.begin_map_resource(
                    service,
                    &mut match_state.session,
                    config.game_config(),
                    process_assets,
                    resource,
                    local,
                )? {
                    BeginMapOutcome::Finished(finished) => {
                        finish_resource(
                            transfers,
                            frontend,
                            dialogs,
                            shell_layout,
                            maps,
                            &platform.window,
                            match_state,
                            rules_source,
                            shell_rules,
                            process_assets,
                            strings,
                            renderer,
                            finished,
                        )?;
                    }
                    BeginMapOutcome::Started { total } => {
                        set_network_map_progress(
                            &mut frontend.network_setup_protocol,
                            &match_state.session,
                            Some((0, total)),
                        );
                    }
                }
            }
            total
        }
        MapPollPrepared::Continue {
            dismiss_offer,
            total,
        } => {
            if dismiss_offer {
                crate::app::shell_network_setup::close_missing_map_offer(
                    &platform.window,
                    &mut frontend.multiplayer_setup,
                );
            }
            total
        }
    };
    let download_agreed = crate::app::shell_network_setup::missing_map_download_agreed(
        frontend.multiplayer_setup.as_ref(),
    );
    if let Some(progress) =
        transfers.poll_transfer(service, &match_state.session, total, download_agreed)?
    {
        set_network_map_progress(
            &mut frontend.network_setup_protocol,
            &match_state.session,
            Some(progress),
        );
    }
    Ok(())
}

fn fail_transfers(
    transfers: &mut Transfers,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
) {
    let current_room = lobby::current_channel(frontend.wol.as_ref()).map(|channel| channel.name);
    let can_retry = !match_state.session.host()
        && frontend
            .network_setup_protocol
            .as_ref()
            .is_none_or(|setup| setup.offers_map_retry())
        && transfers.matches_selection(&match_state.session, current_room.as_deref());
    let map = match_state
        .session
        .network_map_metadata()
        .filter(|_| can_retry)
        .map(|map| map.display_name.as_str());
    match transfers.stop_failed(map) {
        Some(FailureNotice::Retry(name)) => {
            let name = name.to_owned();
            let message = crate::i18n::tr_fill("VERA:RoomMapRetryPrompt", &[("map", &name)]);
            crate::app::shell_network_setup::offer_missing_map(
                window,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                name,
                message,
                "VERA:RoomMapRetry",
            );
        }
        Some(FailureNotice::Notice(key)) => {
            crate::app::shell_network_setup::close_missing_map_offer(
                window,
                &mut frontend.multiplayer_setup,
            );
            notice(
                frontend,
                dialogs,
                shell_layout,
                maps,
                window,
                match_state,
                rules,
                process_assets,
                strings,
                renderer,
                &crate::i18n::tr(key),
            );
        }
        None => {}
    }
    set_network_map_progress(
        &mut frontend.network_setup_protocol,
        &match_state.session,
        None,
    );
}

fn finish_resource(
    transfers: &mut Transfers,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    resource: TransferResource,
) -> Result<()> {
    if !transfers.advance_after_resource(resource) {
        return Ok(());
    }
    let source = match_state
        .session
        .network_local_map_source()
        .cloned()
        .ok_or_else(|| anyhow!("verified source missing"))?;
    let effective = match_state
        .session
        .network_local_map_effective_digest()
        .ok_or_else(|| anyhow!("effective map missing"))?
        .to_owned();
    accept_network_map_source(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        strings,
        source,
        effective,
    )?;
    transfers.mark_complete();
    // The map arrived: the offer showing its download closes.
    crate::app::shell_network_setup::close_missing_map_offer(
        window,
        &mut frontend.multiplayer_setup,
    );
    Ok(())
}

pub(super) fn response(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &mut Maps,
    platform: &PlatformState,
    config: &crate::app::config::Config,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    service: &mut LiveService,
    response: http::Response,
) {
    let mut transfers = service.take_maps();
    let current_room = lobby::current_channel(frontend.wol.as_ref()).map(|channel| channel.name);
    let offers_map_retry = frontend
        .network_setup_protocol
        .as_ref()
        .is_none_or(|setup| setup.offers_map_retry());
    let download_agreed = crate::app::shell_network_setup::missing_map_download_agreed(
        frontend.multiplayer_setup.as_ref(),
    );
    let outcome = transfers.step_response(
        service,
        &mut match_state.session,
        config.game_config(),
        current_room.as_deref(),
        offers_map_retry,
        download_agreed,
        response,
    );
    let result = outcome.and_then(|outcome| match outcome {
        MapResponseOutcome::None => Ok(()),
        MapResponseOutcome::Progress(progress) => {
            set_network_map_progress(
                &mut frontend.network_setup_protocol,
                &match_state.session,
                progress,
            );
            Ok(())
        }
        MapResponseOutcome::OfferMissingMap => {
            set_network_map_progress(
                &mut frontend.network_setup_protocol,
                &match_state.session,
                None,
            );
            let metadata = match_state
                .session
                .network_map_metadata()
                .expect("transfer metadata");
            // Only custom maps are kept (`keep_for_choose_map`).
            let offer = if metadata.official {
                "VERA:MissingMapOffer"
            } else {
                "VERA:MissingMapOfferKept"
            };
            let message = crate::i18n::tr_count(
                offer,
                metadata.player_capacity,
                &[
                    ("size", &(metadata.byte_length.max(0) as u32).div_ceil(1024)),
                    ("map", &metadata.display_name),
                ],
            );
            let name = metadata.display_name.clone();
            crate::app::shell_network_setup::offer_missing_map(
                &platform.window,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                name,
                message,
                "VERA:Download",
            );
            Ok(())
        }
        MapResponseOutcome::FinishResource { resource, progress } => {
            if let Some(progress) = progress {
                set_network_map_progress(
                    &mut frontend.network_setup_protocol,
                    &match_state.session,
                    Some(progress),
                );
            }
            finish_resource(
                &mut transfers,
                frontend,
                dialogs,
                shell_layout,
                maps,
                &platform.window,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                renderer,
                resource,
            )
        }
        MapResponseOutcome::AcceptDownload {
            loaded,
            resource,
            generated,
        } => {
            shared_maps::accept_transfer_asset(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                maps,
                &mut match_state.session,
                process_assets,
                loaded,
                resource,
                generated.as_ref(),
            )?;
            finish_resource(
                &mut transfers,
                frontend,
                dialogs,
                shell_layout,
                maps,
                &platform.window,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                renderer,
                resource,
            )
        }
    });
    if let Err(error) = result {
        log::warn!("Online room file transfer failed: {error:#}");
        fail_transfers(
            &mut transfers,
            frontend,
            dialogs,
            shell_layout,
            maps,
            &platform.window,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets,
            strings,
            renderer,
        );
    }
    service.put_maps(transfers);
}

pub(super) fn available(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    service: &mut LiveService,
    digest: &str,
    total: usize,
) {
    let room = lobby::current_channel(frontend.wol.as_ref()).map(|channel| channel.name);
    let mut transfers = service.take_maps();
    let result = match transfers.heard_available(room, digest, total) {
        Some((resource, total)) => {
            set_network_map_progress(
                &mut frontend.network_setup_protocol,
                &match_state.session,
                Some((total as u32, total as u32)),
            );
            finish_resource(
                &mut transfers,
                frontend,
                dialogs,
                shell_layout,
                maps,
                window,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                renderer,
                resource,
            )
        }
        None => Ok(()),
    };
    if result.is_err() {
        fail_transfers(
            &mut transfers,
            frontend,
            dialogs,
            shell_layout,
            maps,
            window,
            match_state,
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            process_assets,
            strings,
            renderer,
        );
    }
    transfers.note_available_retry(match_state.session.host(), digest, total);
    service.put_maps(transfers);
}
