//! Setup-room UI/AppState driver for [`crate::app::lan_service::setup_room`] (`Layer::Entry`).

use std::net::SocketAddrV4;

use crate::app::App;
use crate::app::AppState;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::lan_service::{LanService, setup_liveness_active};
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::net::lan_messages::LanMessage;
use crate::ui::shell::controller::DialogController;

use super::{local_name, options, verify_setup_agreement};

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

/// Decide one setup request in its page step and apply what that asks: the
/// host's options publication, or the agreement recheck (and a guest's map
/// preparation) before what waits on it goes out.
fn setup_request(
    state: &mut AppState,
    request: &crate::app::shell_network_setup::NetworkSetupRequest,
    now: u32,
) -> anyhow::Result<bool> {
    use crate::app::shell_network_setup::{self as setup, SetupRequestStep};
    let step = setup::lan_setup_request(
        &mut state.match_state.lan_service,
        &state.match_state.session,
        state.frontend.network_setup_protocol.as_ref(),
        &state.frontend.multiplayer_shell_runtime,
        request,
        now,
    )?;
    let agreed = match step {
        SetupRequestStep::Done(done) => return Ok(done),
        SetupRequestStep::PublishOptions => return options::publish_options(state),
        SetupRequestStep::Agreed(agreed) => agreed,
    };
    verify_setup_agreement(state)?;
    if agreed.hands_off() {
        crate::app::online_driver::setup::prepare_lan_guest_handoff(state)?;
    }
    setup::send_agreed_request(
        &mut state.match_state.lan_service,
        &state.match_state.session,
        &mut state.frontend.network_setup_protocol,
        agreed,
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
