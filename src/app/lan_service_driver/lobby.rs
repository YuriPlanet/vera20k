//! Lobby UI/AppState driver for [`crate::app::lan_service::lobby`] (`Layer::Entry`).

use std::net::SocketAddrV4;

use crate::app::AppState;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::lan_service::{
    self, DepartureReason, active_game_name, chat_packet, closed_visit, compatibility, direct,
    fresh_nonce,
};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::lan_join::{self, LanJoinOutcome, LanPeerThen};
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::net::global::GlobalDestination;
use crate::net::lan_messages::{LanMessage, LanParticipantDetails, LanSessionProof, SessionScope};
use crate::ui::shell::controller::DialogController;

use super::{local_name, options, setup_room};

pub(super) fn project_games(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sounds: &mut UiSounds,
) {
    let Some(service) = match_state.lan_service.as_ref() else {
        return;
    };
    let games = service.game_rows();
    let session_mode = match_state.session_mode();
    let route = frontend.chrome.shell_route();
    let screen = frontend.chrome.screen().clone();
    let mut targets = crate::app::shell_lan::ChatTargets {
        route,
        lan: Some(&mut frontend.lan),
        multiplayer_setup: &mut frontend.multiplayer_setup,
        wol: &mut frontend.wol,
    };
    crate::app::shell_lan::service_event(
        renderer,
        &screen,
        &mut targets,
        &frontend.multiplayer_shell_runtime,
        &frontend.mods,
        dialogs,
        shell_layout,
        &mut match_state.session,
        session_mode,
        process_assets,
        strings,
        sounds,
        crate::app::shell_lan::LanServiceEvent::Games(games),
    );
}

pub(super) fn drain_requests(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sounds: &mut UiSounds,
    now: u32,
) {
    let requests = frontend
        .lan
        .as_mut()
        .map(|lobby| lobby.take_service_requests())
        .unwrap_or_default();
    for request in requests {
        if let Err(error) = lobby_request(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            process_assets,
            strings,
            sounds,
            request,
        ) {
            log::warn!("LAN request failed: {error:#}");
        }
    }
    let Some(service) = match_state.lan_service.as_mut() else {
        return;
    };
    let (changed, players_changed) = service.expire_discovery(now);
    if changed {
        project_games(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            process_assets,
            strings,
            sounds,
        );
    }
    if players_changed {
        setup_room::project_players(
            renderer,
            frontend,
            dialogs,
            shell_layout,
            match_state,
            process_assets,
            strings,
            sounds,
        );
    }
}

fn lobby_request(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sounds: &mut UiSounds,
    request: crate::app::shell_lan::LanServiceRequest,
) -> anyhow::Result<()> {
    use crate::app::shell_lan::LanServiceRequest;
    let name = local_name(frontend, &match_state.session);
    match request {
        LanServiceRequest::Refresh => {
            match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?
                .reset_discovery_timer();
        }
        LanServiceRequest::SelectGame { game_id, change } => {
            let service = match_state.lan_service.as_mut().ok_or_else(closed_visit)?;
            service.select_game(game_id, change);
            setup_room::project_players(
                renderer,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                process_assets,
                strings,
                sounds,
            );
        }
        LanServiceRequest::Join { game_id, observe } => {
            let peer = match_state
                .lan_service
                .as_ref()
                .ok_or_else(closed_visit)?
                .game_endpoint(game_id)
                .ok_or_else(|| anyhow::anyhow!("LAN game is no longer advertised"))?;
            send_join_request(match_state, frontend, process_assets, &name, peer, observe)?;
        }
        LanServiceRequest::DirectJoin { endpoint, observe } => {
            send_join_request(match_state, frontend, process_assets, &name, endpoint, observe)?;
        }
        LanServiceRequest::CancelJoin { game_id } => {
            let now = crate::app::match_runtime::frame_pacer::frame_bucket(
                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
            );
            let service = match_state.lan_service.as_mut().ok_or_else(closed_visit)?;
            if service.pending_host().is_some() {
                service.begin_departure(
                    &match_state.session,
                    DepartureReason::CancelJoin { game_id },
                    now,
                )?;
            } else {
                let session_mode = match_state.session_mode();
                let route = frontend.chrome.shell_route();
                let screen = frontend.chrome.screen().clone();
                let mut targets = crate::app::shell_lan::ChatTargets {
                    route,
                    lan: Some(&mut frontend.lan),
                    multiplayer_setup: &mut frontend.multiplayer_setup,
                    wol: &mut frontend.wol,
                };
                crate::app::shell_lan::service_event(
                    renderer,
                    &screen,
                    &mut targets,
                    &frontend.multiplayer_shell_runtime,
                    &frontend.mods,
                    dialogs,
                    shell_layout,
                    &mut match_state.session,
                    session_mode,
                    process_assets,
                    strings,
                    sounds,
                    crate::app::shell_lan::LanServiceEvent::JoinCanceled { game_id },
                );
            }
        }
        LanServiceRequest::NameChanged => {
            if let Some(service) = match_state.lan_service.as_mut() {
                service.set_force_presence();
            }
        }
        LanServiceRequest::Chat { text } => {
            let game = active_game_name(match_state.lan_service.as_ref(), &match_state.session)
                .unwrap_or_default();
            let message = chat_packet(&name, &game, &text)?;
            lan_service::send(
                match_state.lan_service.as_mut(),
                match_state.live_network.as_mut(),
                &message,
                GlobalDestination::Broadcast { port_override: 0 },
                false,
            );
        }
    }
    Ok(())
}

/// Queue one Type3 join request for `peer`, discovered or directly addressed.
fn send_join_request(
    match_state: &mut MatchState,
    frontend: &FrontendState,
    process_assets: &ProcessAssets,
    name: &str,
    peer: SocketAddrV4,
    observe: bool,
) -> anyhow::Result<()> {
    let build_version = match_state
        .lan_service
        .as_ref()
        .ok_or_else(closed_visit)?
        .build_version()
        .to_owned();
    let local = frontend.multiplayer_shell_runtime.local_participant();
    let request = crate::net::lan_messages::LanJoinRequest {
        country: local.slot.country_shell_value(observe),
        color: local.slot.color_shell_value(),
        version: crate::net::lan_messages::LanVersionInterval::RETAIL,
        compatibility: compatibility(process_assets)
            .ok_or_else(|| anyhow::anyhow!("retail compatibility inputs unavailable"))?,
        observer_request: u32::from(observe),
    };
    let nonce = fresh_nonce()?;
    let proof = LanSessionProof {
        scope: SessionScope {
            epoch: [0; 16],
            revision: 0,
        },
        join_nonce: nonce,
        admission_nonce: [0; 16],
        version: build_version,
        rules_digest: String::new(),
    };
    let join = LanMessage::join_request(name, &[], request)?.with_session_proof(&proof)?;
    let service = match_state.lan_service.as_mut().ok_or_else(closed_visit)?;
    if service.queue_setup(std::iter::once((join.as_bytes().to_vec(), direct(peer))))? {
        service.begin_join_attempt(peer, nonce);
    }
    Ok(())
}

/// A join packet the host or a guest received.
pub(super) enum JoinPacket {
    /// Another participant's details, on a guest.
    Details(LanParticipantDetails),
    /// A guest's confirmation, on the host.
    Confirm { now: u32 },
    /// A guest's cancelled join, on the host.
    Cancel,
}

/// Run a join packet's step and apply what it asks, in order: the setup
/// takes a joining participant before its peer is admitted, and a cancelled
/// one's row leaves before the room publishes again.
pub(super) fn join(
    state: &mut AppState,
    endpoint: SocketAddrV4,
    message: &LanMessage,
    packet: JoinPacket,
) -> anyhow::Result<()> {
    use crate::app::shell_network_setup::NetworkSetupEvent;
    let match_state = &mut state.match_state;
    let outcome = match packet {
        JoinPacket::Details(fields) => lan_join::participant_details(
            match_state.lan_service.as_ref(),
            &match_state.session,
            &state.frontend.multiplayer_shell_runtime,
            endpoint,
            message,
            fields,
        )?,
        JoinPacket::Confirm { now } => lan_join::confirm_join(
            &mut match_state.lan_service,
            &mut match_state.session,
            &mut state.frontend.network_setup_protocol,
            &state.frontend.multiplayer_shell_runtime,
            &state.process_assets,
            endpoint,
            message,
            now,
        )?,
        JoinPacket::Cancel => lan_join::cancel_join(
            &mut match_state.lan_service,
            &match_state.session,
            state.frontend.network_setup_protocol.as_ref(),
            endpoint,
            message,
        )?,
    };
    match outcome {
        LanJoinOutcome::Done => {}
        LanJoinOutcome::Joins { human, peer } => {
            crate::app::online_driver::setup::service_event(
                state,
                NetworkSetupEvent::ParticipantJoined(human),
            )?;
            let then = lan_join::admit_lan_peer(
                &mut state.match_state.lan_service,
                &mut state.match_state.session,
                peer,
            )?;
            if then == LanPeerThen::ReapplyOptions {
                options::reapply_received_options(state)?;
            }
        }
        LanJoinOutcome::Leaves { index } => {
            if let Some(index) = index {
                crate::app::online_driver::setup::service_event(
                    state,
                    NetworkSetupEvent::ParticipantLeft { index },
                )?;
            }
            if let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
                protocol.republish_setup();
            }
        }
    }
    Ok(())
}
