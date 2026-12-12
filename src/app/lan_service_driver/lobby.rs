//! Lobby UI/AppState driver for [`crate::app::lan_service::lobby`] (`Layer::Entry`).

use std::net::SocketAddrV4;

use crate::app::AppState;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::lan_service::{
    self, DepartureReason, PeerAdmission, active_game_name, admits_participant, chat_packet,
    closed_visit, compatibility, confirmed_join_message, direct, fresh_nonce, join_denial,
    send_join_denial,
};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::net::global::GlobalDestination;
use crate::net::lan_messages::{
    LanMessage, LanNamedMessage, LanParticipantDetails, LanSessionProof, SessionScope,
};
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
            let (peer, build_version) = {
                let service = match_state
                    .lan_service
                    .as_ref()
                    .ok_or_else(closed_visit)?;
                let peer = service
                    .game_endpoint(game_id)
                    .ok_or_else(|| anyhow::anyhow!("LAN game is no longer advertised"))?;
                (peer, service.build_version().to_owned())
            };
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
            let join = LanMessage::join_request(&name, &[], request)?.with_session_proof(&proof)?;
            let service = match_state.lan_service.as_mut().ok_or_else(closed_visit)?;
            if service.queue_setup(std::iter::once((join.as_bytes().to_vec(), direct(peer))))? {
                service.begin_join_attempt(peer, nonce);
            }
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

pub(super) fn accept_participant(
    state: &mut AppState,
    endpoint: SocketAddrV4,
    message: &LanMessage,
    fields: LanParticipantDetails,
) -> anyhow::Result<()> {
    let proof = message
        .session_proof()?
        .ok_or_else(|| anyhow::anyhow!("participant has no VERA admission"))?;
    let name = message.name();
    anyhow::ensure!(
        state
            .match_state
            .lan_service
            .as_ref()
            .ok_or_else(closed_visit)?
            .accepts_participant(state.match_state.session.host(), endpoint, &name, &proof),
        "participant is outside the host's confirmed LAN admission"
    );
    anyhow::ensure!(
        !name.eq_ignore_ascii_case(&local_name(&state.frontend, &state.match_state.session)),
        "local participant reflection"
    );
    //5E050A rejects an existing endpoint before allocating/appending a node.
    if state
        .match_state
        .session
        .network_endpoint_source(endpoint)
        .is_some()
    {
        return Ok(());
    }
    if let Some(game) = active_game_name(
        state.match_state.lan_service.as_ref(),
        &state.match_state.session,
    ) {
        anyhow::ensure!(
            fields.game_name_hash == crate::net::lan_messages::game_name_hash(&game),
            "different LAN game"
        );
    }
    if !admits_participant(&state.match_state.session, &name) {
        return Ok(());
    }
    let initial = state
        .frontend
        .multiplayer_shell_runtime
        .local_participant()
        .slot;
    let human = crate::skirmish_launch::SkirmishHumanSlot {
        name: name.clone(),
        slot: lan_service::picks::decoded_participant(fields.country, fields.color, &initial)?,
        //5E0685 passes this slot to5E8D90 after appending the node.
        raw_slot_index: Some(
            u8::try_from(fields.field_0x53)
                .ok()
                .filter(|row| usize::from(*row) < crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT)
                .ok_or_else(|| anyhow::anyhow!("participant row is outside native slots"))?,
        ),
        role: crate::skirmish_launch::LaunchHumanRole::from_observer(fields.field_0x57 != 0),
    };
    crate::app::online_driver::setup::service_event(
        state,
        crate::app::shell_network_setup::NetworkSetupEvent::ParticipantJoined(human),
    )?;
    state
        .match_state
        .session
        .bind_network_endpoint(&name, endpoint)?;
    state
        .match_state
        .lan_service
        .as_mut()
        .ok_or_else(closed_visit)?
        .commit_peer_admission(endpoint, &name, &proof);
    // The host snapshot can precede Type3. Apply it through HostSetup again
    // after this binding so country/start/team cannot remain Type3 defaults.
    options::reapply_received_options(state)?;
    Ok(())
}

pub(super) fn confirm_join(
    state: &mut AppState,
    endpoint: SocketAddrV4,
    message: &LanMessage,
    now: u32,
) -> anyhow::Result<()> {
    let proof = message
        .session_proof()?
        .ok_or_else(|| anyhow::anyhow!("LAN confirmation has no proof"))?;
    if !state
        .match_state
        .lan_service
        .as_ref()
        .is_some_and(|service| service.in_room(&proof))
    {
        return Ok(());
    }
    let duplicate = state
        .match_state
        .lan_service
        .as_ref()
        .ok_or_else(closed_visit)?
        .peer_admission_matches(endpoint, &proof);
    let request = state
        .match_state
        .lan_service
        .as_mut()
        .ok_or_else(closed_visit)?
        .confirmed_request(endpoint, &proof, now);
    if let Some((name, request)) = request {
        let editable = state
            .frontend
            .network_setup_protocol
            .as_ref()
            .is_some_and(|protocol| protocol.editable());
        if let Some(reason) = join_denial(
            editable,
            state.match_state.lan_service.as_ref(),
            &state.match_state.session,
            &state.process_assets,
            endpoint,
            &name,
            &request,
            &proof,
            now,
        ) {
            return send_join_denial(
                state.match_state.lan_service.as_mut(),
                endpoint,
                reason,
                &proof,
            );
        }
        // Reserve the final reply before changing Session membership. UI-side
        // join effects append semantic requests, not transport packets.
        anyhow::ensure!(
            state
                .match_state
                .lan_service
                .as_ref()
                .ok_or_else(closed_visit)?
                .pending_setup_len()
                < 4096,
            "LAN final admission is backpressured"
        );
        let same_peer = state
            .match_state
            .session
            .network_endpoint_source(endpoint)
            .is_some();
        if !same_peer {
            let initial = state
                .frontend
                .multiplayer_shell_runtime
                .local_participant()
                .slot;
            let slot =
                lan_service::picks::decoded_participant(request.country, request.color, &initial)?;
            // With every seat taken, VERA's room seats the newcomer on the
            // last AI's, which it frees.
            let freed = state.match_state.session.free_network_seat_for_newcomer()?;
            let (row, observer) = match freed {
                Some(row) => (row, false),
                None => state
                    .match_state
                    .session
                    .network_join_row(request.observer_request == 1)
                    .expect("validated row"),
            };
            let mut human = crate::skirmish_launch::SkirmishHumanSlot {
                name: name.clone(),
                raw_slot_index: Some(row),
                slot,
                role: crate::skirmish_launch::LaunchHumanRole::from_observer(observer),
            };
            if !human.slot.color_random
                && state
                    .match_state
                    .session
                    .network_color_in_use(human.slot.color_index)
            {
                human.slot.color_random = true;
            }
            // Host's production admission owns mode-specific country validation.
            if observer {
                human.slot.country_random = true;
                human.slot.color_random = true;
            }
            crate::app::online_driver::setup::service_event(
                state,
                crate::app::shell_network_setup::NetworkSetupEvent::ParticipantJoined(human),
            )?;
            state
                .match_state
                .session
                .bind_network_endpoint(&name, endpoint)?;
        } else {
            let protocol = state
                .frontend
                .network_setup_protocol
                .as_mut()
                .expect("editable admission");
            protocol.republish_setup();
        }
        state
            .match_state
            .lan_service
            .as_mut()
            .ok_or_else(closed_visit)?
            .commit_peer_admission(endpoint, &name, &proof);
    } else if !duplicate {
        return Ok(());
    }
    let identity = PeerAdmission {
        join_nonce: proof.join_nonce,
        admission_nonce: proof.admission_nonce,
    };
    let confirmed = confirmed_join_message(
        state.match_state.lan_service.as_ref(),
        &state.match_state.session,
        endpoint,
        identity,
    )?;
    anyhow::ensure!(
        state
            .match_state
            .lan_service
            .as_mut()
            .ok_or_else(closed_visit)?
            .queue_setup(std::iter::once((
                confirmed.as_bytes().to_vec(),
                direct(endpoint)
            )))?,
        "reserved LAN acceptance must fit"
    );
    Ok(())
}

pub(super) fn cancel_join(
    state: &mut AppState,
    endpoint: SocketAddrV4,
    message: &LanMessage,
) -> anyhow::Result<()> {
    let proof = message
        .session_proof()?
        .ok_or_else(|| anyhow::anyhow!("cancel has no proof"))?;
    if !state.match_state.session.host()
        || state.frontend.network_setup_protocol.is_none()
        || state
            .match_state
            .lan_service
            .as_ref()
            .is_none_or(|service| proof.version != service.build_version())
    {
        return Ok(());
    }
    let editable = state
        .frontend
        .network_setup_protocol
        .as_ref()
        .is_some_and(|protocol| protocol.editable());
    let service = state
        .match_state
        .lan_service
        .as_mut()
        .ok_or_else(closed_visit)?;
    service.ensure_host_scope()?;
    let mut reply_proof = service.control_proof()?;
    reply_proof.join_nonce = proof.join_nonce;
    reply_proof.admission_nonce = proof.admission_nonce;
    let reply =
        LanMessage::named(LanNamedMessage::JoinCanceled, "")?.with_session_proof(&reply_proof)?;
    if !service.queue_setup(std::iter::once((
        reply.as_bytes().to_vec(),
        direct(endpoint),
    )))? {
        return Ok(());
    }
    let remove = editable && service.cancel_peer_admission(endpoint, &proof);
    if remove {
        if let Some(index) = state.match_state.session.network_endpoint_source(endpoint) {
            crate::app::online_driver::setup::service_event(
                state,
                crate::app::shell_network_setup::NetworkSetupEvent::ParticipantLeft { index },
            )?;
        }
        if let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
            protocol.republish_setup();
        }
    }
    Ok(())
}
