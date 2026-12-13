//! Setup-room UI/AppState driver for [`crate::app::lan_service::setup_room`] (`Layer::Entry`).

use std::net::SocketAddrV4;

use crate::app::App;
use crate::app::AppState;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::lan_service::{
    self, LanService, active_game_name, chat_packet, closed_visit, direct, remote_sources,
    setup_liveness_active, short_options,
};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::net::lan_messages::LanMessage;
use crate::ui::shell::controller::DialogController;

use super::{local_control_proof, local_name, options, verify_setup_agreement};

pub(super) fn poll_setup_leases(state: &mut AppState, now: u32) {
    if !setup_liveness_active(
        state.match_state.lan_service.as_ref(),
        state.match_state.live_network.as_ref(),
        state.match_state.session_mode(),
        state.frontend.shell_exit.is_some(),
        state.frontend.network_setup_protocol.is_some(),
    ) || !state
        .frontend
        .network_setup_protocol
        .as_ref()
        .is_some_and(|protocol| protocol.editable())
    {
        return;
    }
    // GO/loading keep their own timeout. Continue sending probes while GO's
    // final-options ACK barrier is draining, so still-editable guests do not
    // mistake a busy host for a crash before GO itself can be admitted.
    loop {
        // A HostLeft or ParticipantLeft event below can close the visit.
        let Some(service) = state.match_state.lan_service.as_mut() else {
            break;
        };
        let Some((index, endpoint)) = service.expired_setup_peer(&state.match_state.session, now)
        else {
            break;
        };
        let host_left = service.retire_setup_peer(endpoint);
        let event = if host_left {
            crate::app::shell_network_setup::lock_lan_departure(
                &mut state.frontend.network_setup_protocol,
            );
            crate::app::shell_network_setup::NetworkSetupEvent::HostLeft
        } else {
            crate::app::shell_network_setup::NetworkSetupEvent::ParticipantLeft { index }
        };
        // Native5E10F2/5E1114 and HostLeft share their ordinary teardown/UI
        // effects. Only the authenticated elapsed-lease trigger is VERA-only.
        if let Err(error) = crate::app::online_driver::setup::service_event(state, event) {
            log::error!("LAN setup timeout cleanup failed: {error:#}");
            break;
        }
        if host_left {
            break;
        }
        if let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
            protocol.republish_setup();
        }
    }
}

pub(super) fn drain_setup_requests(state: &mut AppState, now: u32) {
    let incoming = state
        .frontend
        .network_setup_protocol
        .as_mut()
        .map(|protocol| protocol.take_service_requests())
        .unwrap_or_default();
    let Some(service) = state.match_state.lan_service.as_mut() else {
        return;
    };
    service.extend_deferred_setup(incoming);
    let mut requests = service.take_deferred_setup();
    let mut deferred = std::collections::VecDeque::new();
    while let Some(request) = requests.pop_front() {
        if state
            .match_state
            .lan_service
            .as_ref()
            .is_some_and(LanService::is_departing)
        {
            break;
        }
        // A guest reads C0 only under the scope the options before it bring.
        if !deferred.is_empty()
            && matches!(
                request,
                crate::app::shell_network_setup::NetworkSetupRequest::PublishCooperativeCampaign(_)
            )
        {
            deferred.push_back(request);
            continue;
        }
        match setup_request(state, &request, now) {
            Ok(true) => {}
            Ok(false) => deferred.push_back(request),
            Err(error) => {
                log::warn!("LAN setup request failed: {error:#}");
                // A direct spawn has no dialog to retry from.
                if crate::app::shell_network_setup::external(
                    state.frontend.network_setup_protocol.as_ref(),
                ) {
                    App::fail_external_launch(state, &crate::i18n::tr("VERA:StartRefusedSetup"));
                    return;
                }
            }
        }
    }
    if let Some(service) = state.match_state.lan_service.as_mut()
        && !service.is_departing()
    {
        service.extend_deferred_setup(deferred);
    }
}

fn setup_request(
    state: &mut AppState,
    request: &crate::app::shell_network_setup::NetworkSetupRequest,
    now: u32,
) -> anyhow::Result<bool> {
    use crate::app::shell_network_setup::NetworkSetupRequest;
    let fallback_name = state
        .frontend
        .multiplayer_shell_runtime
        .local_participant()
        .name;
    let message = match request {
        NetworkSetupRequest::Kick { name, keep_out } => {
            return state
                .match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?
                .kick_peer(&state.match_state.session, name, *keep_out, now);
        }
        NetworkSetupRequest::PublishOptions => return options::publish_options(state),
        NetworkSetupRequest::PublishRoster => {
            return lan_service::options::publish_roster(
                state.match_state.lan_service.as_mut(),
                &state.match_state.session,
            );
        }
        NetworkSetupRequest::Go {
            agreed_seed,
            max_ahead_frames,
        } => {
            if !state
                .frontend
                .network_setup_protocol
                .as_ref()
                .is_some_and(|protocol| protocol.lan_go_send_pending())
            {
                return Ok(true);
            }
            let recipients = remote_sources(&state.match_state.session).len();
            if !state
                .match_state
                .lan_service
                .as_ref()
                .is_some_and(|service| {
                    service.setup_agreement().is_some()
                        && service.setup_maps_verified(
                            crate::app::match_protocol::campaign_room::local_map_verified(
                                &state.match_state.session,
                            ),
                        )
                        && service.setup_roster_complete(&state.match_state.session)
                        && service.can_queue_go(recipients)
                })
            {
                return Ok(false);
            }
            verify_setup_agreement(state)?;
            anyhow::ensure!(
                state.match_state.session.network_start_seed() == Some(*agreed_seed),
                "GO seed differs from admitted options"
            );
            let destinations = remote_sources(&state.match_state.session)
                .into_iter()
                .map(|source| {
                    state
                        .match_state
                        .session
                        .network_endpoint(source)
                        .map(direct)
                        .ok_or_else(|| anyhow::anyhow!("GO recipient has no admitted endpoint"))
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            if !state
                .match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?
                .queue_go(&LanMessage::go(*max_ahead_frames), &destinations)?
            {
                return Ok(false);
            }
            let now = crate::app::match_runtime::frame_pacer::frame_bucket(
                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
            );
            crate::app::shell_network_setup::mark_lan_go_packets_queued(
                &mut state.frontend.network_setup_protocol,
                now,
            )?;
            return Ok(true);
        }
        NetworkSetupRequest::RequestAcceptance => {
            LanMessage::start_prompt(&local_name(&state.frontend, &state.match_state.session))?
        }
        NetworkSetupRequest::Chat(text) => chat_packet(
            &local_name(&state.frontend, &state.match_state.session),
            &active_game_name(
                state.match_state.lan_service.as_ref(),
                &state.match_state.session,
            )
            .unwrap_or_default(),
            text,
        )?,
        NetworkSetupRequest::PlayerChoices { slot, observer, .. } => {
            let message = LanMessage::player_choices(
                &local_name(&state.frontend, &state.match_state.session),
                format!(
                    "R{},{},{},{}",
                    slot.country_shell_value(*observer),
                    slot.color_shell_value(),
                    slot.start_position.shell_value(),
                    slot.team.shell_value()
                )
                .as_bytes(),
            )?
            .with_session_proof(
                &state
                    .match_state
                    .lan_service
                    .as_ref()
                    .ok_or_else(closed_visit)?
                    .control_proof()?,
            )?;
            let endpoint = state
                .match_state
                .lan_service
                .as_ref()
                .and_then(LanService::admitted_host)
                .map(|(_, endpoint)| endpoint)
                .ok_or_else(|| anyhow::anyhow!("player choices have no admitted host"))?;
            return state
                .match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?
                .queue_setup(std::iter::once((
                    message.as_bytes().to_vec(),
                    direct(endpoint),
                )));
        }
        NetworkSetupRequest::Ready(ready) => {
            let accepted = state
                .match_state
                .session
                .network_setup()
                .is_some_and(|launch| {
                    state
                        .match_state
                        .session
                        .network_player_ready(launch.local_player_index)
                });
            if *ready && !accepted {
                // A late peer's retained full-options application can retract
                // local acceptance while an older A1 waits in this FIFO.
                return Ok(true);
            }
            short_options(
                state.match_state.lan_service.as_ref(),
                &state.match_state.session,
                &fallback_name,
                if *ready { "A1" } else { "A0" },
            )?
        }
        NetworkSetupRequest::MapStatus(status) => short_options(
            state.match_state.lan_service.as_ref(),
            &state.match_state.session,
            &fallback_name,
            &format!("K{status}"),
        )?,
        // +0x60's C0 (0x0049D680 through 0x005E3720) to every guest.
        NetworkSetupRequest::PublishCooperativeCampaign(text) => {
            if remote_sources(&state.match_state.session).is_empty() {
                return Ok(true);
            }
            short_options(
                state.match_state.lan_service.as_ref(),
                &state.match_state.session,
                &fallback_name,
                text,
            )?
        }
        NetworkSetupRequest::PrepareMapForHandoff { .. } => {
            if !state
                .frontend
                .network_setup_protocol
                .as_ref()
                .is_some_and(|protocol| protocol.lan_go_send_pending())
            {
                return Ok(true);
            }
            if !state
                .match_state
                .lan_service
                .as_ref()
                .is_some_and(|service| {
                    service.setup_maps_verified(
                        crate::app::match_protocol::campaign_room::local_map_verified(
                            &state.match_state.session,
                        ),
                    ) && service.setup_roster_complete(&state.match_state.session)
                        && service.can_queue_go(1)
                })
            {
                return Ok(false);
            }
            let endpoint = state
                .match_state
                .lan_service
                .as_ref()
                .and_then(LanService::admitted_host)
                .map(|(_, endpoint)| endpoint)
                .ok_or_else(|| anyhow::anyhow!("map preparation has no admitted host"))?;
            state
                .match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?
                .apply_start_timing(false, false);
            verify_setup_agreement(state)?;
            crate::app::online_driver::setup::prepare_lan_guest_handoff(state)?;
            let admitted = state
                .match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?
                .queue_go(&LanMessage::ready_to_go(), &[direct(endpoint)])?;
            assert!(admitted, "guest GO preflight must retain its reserved slot");
            let now = crate::app::match_runtime::frame_pacer::frame_bucket(
                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
            );
            crate::app::shell_network_setup::mark_lan_go_packets_queued(
                &mut state.frontend.network_setup_protocol,
                now,
            )?;
            return Ok(true);
        }
        // None of these reaches a LAN service. The rest are WOL's requests, and
        // LAN Back departs through `lan_service::begin_setup_back`.
        NetworkSetupRequest::Leave
        | NetworkSetupRequest::WolChat(_)
        | NetworkSetupRequest::WolEmote(_)
        | NetworkSetupRequest::StartGame { .. }
        | NetworkSetupRequest::CancelStart
        | NetworkSetupRequest::Advertise
        | NetworkSetupRequest::Balance
        | NetworkSetupRequest::ObserverSlot { .. } => return Ok(false),
    };
    let require_rules = matches!(
        request,
        NetworkSetupRequest::Ready(true) | NetworkSetupRequest::MapStatus(1)
    );
    if require_rules
        && state
            .match_state
            .lan_service
            .as_ref()
            .is_none_or(|service| {
                service.setup_agreement().is_none()
                    || !service.setup_maps_verified(
                        crate::app::match_protocol::campaign_room::local_map_verified(
                            &state.match_state.session,
                        ),
                    )
                    || !service.setup_roster_complete(&state.match_state.session)
            })
    {
        return Ok(false);
    }
    let proof = if require_rules {
        local_control_proof(state)?
    } else {
        state
            .match_state
            .lan_service
            .as_ref()
            .ok_or_else(closed_visit)?
            .control_proof()?
    };
    let message = if matches!(request, NetworkSetupRequest::Chat(_)) {
        message
    } else {
        message.with_session_proof(&proof)?
    };
    let destinations = remote_sources(&state.match_state.session)
        .into_iter()
        .filter_map(|source| state.match_state.session.network_endpoint(source))
        .map(direct)
        .collect::<Vec<_>>();
    state
        .match_state
        .lan_service
        .as_mut()
        .ok_or_else(closed_visit)?
        .queue_setup(
            destinations
                .into_iter()
                .map(|destination| (message.as_bytes().to_vec(), destination)),
        )
}

pub(super) fn observe_participant(
    renderer: &RendererState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    strings: &Strings,
    sounds: &mut UiSounds,
    endpoint: SocketAddrV4,
    message: LanMessage,
    now: u32,
) {
    if message
        .name()
        .eq_ignore_ascii_case(&local_name(frontend, &match_state.session))
    {
        return;
    }
    let Some(service) = match_state.lan_service.as_mut() else {
        return;
    };
    service.record_observed_participant(endpoint, message, now);
    project_players(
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

pub(super) fn project_players(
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
    let local_row =
        crate::app::shell_lan::local_lobby_row(&local_name(frontend, &match_state.session));
    let (selected, players) = service.project_player_rows(local_row);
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
        crate::app::shell_lan::LanServiceEvent::Players {
            game_id: selected,
            players,
        },
    );
}
