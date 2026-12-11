//! Frame-loop and shell-page driver for [`crate::app::lan_service`] (`Layer::Entry`).
//!
//! All transport, admission, lease, map-transfer, and wire-codec state lives
//! in `crate::app::lan_service` (`Layer::Services`). This module bridges its
//! events and requests to `AppState`, `shell_lan`, `shell_network_setup`,
//! `loading::pump`, `input::chat`, `input::taunt`, `cooperative_round`, and
//! `match_runtime`.

use crate::app::App;
use crate::app::AppState;
use crate::app::lan_service::{
    self, DepartureReason, LanService, SetupKeepalive, accepts_online_application_packet,
    active_game_name, chat_line, closed_visit, decode_campaign_control, direct, endpoint_id,
    service_transport,
};
use crate::app::maps::Maps;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::online_steps::{ClientStep, ServiceStep};
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::net::global::GlobalMessage;
use crate::net::lan_messages::{
    LanMessage, LanMessageKind, LanNamedMessage, LanPayload, LanSessionProof,
};
use crate::net::reliable::LAN_PRODUCT_ID;

pub(crate) mod cooperative;
mod lobby;
mod maps;
pub(crate) mod online;
mod options;
mod setup_room;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) use online::begin_direct_spawn;

pub(super) fn local_name(
    frontend: &crate::app::frontend::state::FrontendState,
    session: &crate::app::match_runtime::session::MatchSession,
) -> String {
    lan_service::local_name_or(
        session,
        &frontend.multiplayer_shell_runtime.local_participant().name,
    )
}

/// Say why in the dialog's chat; the returned step fails the GO handoff.
#[allow(clippy::too_many_arguments)]
pub(super) fn reject_setup_compatibility(
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    maps: &Maps,
    match_state: &crate::app::match_runtime::state::MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    message: &str,
) -> ClientStep {
    crate::app::shell_lan::append_chat(
        renderer,
        frontend,
        dialogs,
        shell_layout,
        maps,
        match_state,
        rules,
        process_assets,
        strings,
        crate::ui::lan_shell::LanChatLine {
            text: message.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
    ClientStep::Now(Box::new(crate::app::shell_network_setup::fail_go_handoff))
}

/// Recheck after a received map/seed closure is installed, before status1,
/// Ready or GO. The selected host mode is already admitted by HostSetup.
pub(super) fn verify_setup_agreement(state: &mut AppState) -> anyhow::Result<()> {
    let (expected, build_version) = {
        let service = state
            .match_state
            .lan_service
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("LAN host agreement is not admitted"))?;
        let expected = service
            .setup_agreement()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("LAN host agreement is not admitted"))?;
        (expected, service.build_version().to_owned())
    };
    let actual = match crate::app::shell_network_setup::agreement::local(
        &build_version,
        state.config.game_config(),
        &state.match_state.session,
        &mut state.process_assets,
    ) {
        Ok(actual) => actual,
        Err(error) => {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            let step = reject_setup_compatibility(
                &state.renderer,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                &crate::i18n::tr("VERA:LanRulesUnavailable"),
            );
            App::apply_step(state, step);
            return Err(error);
        }
    };
    if expected != actual {
        // VERA: say what this game changes. The build is the same: the join
        // refuses another, and so does `options::admit_host_room`.
        let message = crate::app::shell_network_setup::agreement::rules_differ_text(
            &state.frontend.mods,
            &state.process_assets,
        );
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let step = reject_setup_compatibility(
            &state.renderer,
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &state.maps,
            &state.match_state,
            rules,
            &state.process_assets,
            &state.strings,
            &message,
        );
        App::apply_step(state, step);
        anyhow::bail!("LAN selected-mode agreement mismatch");
    }
    Ok(())
}

pub(super) fn local_control_proof(state: &mut AppState) -> anyhow::Result<LanSessionProof> {
    verify_setup_agreement(state)?;
    state
        .match_state
        .lan_service
        .as_ref()
        .ok_or_else(closed_visit)?
        .agreed_proof()
}

/// Android: close the lobby's sockets and open new ones on the network the
/// process is bound to now, then show the emptied game and player lists. A
/// failed open reports the ports as unavailable, as entering the lobby does.
#[cfg(target_os = "android")]
#[allow(clippy::too_many_arguments)]
fn reopen_lobby_on_new_network(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    maps: &Maps,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    sounds: &mut UiSounds,
) {
    let fallback_name = frontend.multiplayer_shell_runtime.local_participant().name;
    lan_service::close(
        &mut match_state.lan_service,
        match_state.live_network.as_mut(),
        &match_state.session,
        &fallback_name,
    );
    crate::app::shell_lan::open_lan_service(
        platform,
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
        sounds,
    );
    if match_state.lan_service.is_some() {
        lobby::project_games(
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
            sounds,
        );
        setup_room::project_players(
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
            sounds,
        );
    }
    log::info!("LAN network changed; announcing on the new Wi-Fi network");
}

/// Network_ServiceLoop48D080 runs across shell, loading, modal and gameplay
/// waits. Its private receive queue is consumed only by the frame boundary.
pub(crate) fn poll(state: &mut AppState, now_ms: u64) {
    // All network shell routes pass here, including the first frame after leaving.
    state.process_assets.refresh_room_countries(
        state.match_state.session.network_setup().is_some()
            || state.match_state.match_diagnostics.is_replay_playback(),
        &mut state.shell_rules,
        &mut state.frontend.skirmish_shell_state,
        &mut state.frontend.multiplayer_shell_runtime,
    );
    let mode = state
        .match_state
        .session
        .network_return_context()
        .map(|context| context.session_mode());
    if !matches!(mode, Some(SessionMode::Lan | SessionMode::Wol)) {
        return;
    }
    // Android: a Wi-Fi network that appeared, left or changed leaves the
    // visit's sockets on a network that may be gone. Only the lobby list acts
    // on it: a room, loading or a match keeps its transport, and the change
    // waits until the player is back in the lobby.
    #[cfg(target_os = "android")]
    if mode == Some(SessionMode::Lan)
        && state.match_state.live_network.is_none()
        && state.frontend.chrome.shell_route() == crate::app::shell_route::ShellRoute::LanLobby
        && crate::util::lan_network::take_changed()
    {
        let mut sounds = UiSounds::default();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        reopen_lobby_on_new_network(
            &state.platform,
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
            &mut sounds,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        return;
    }
    let now = crate::app::match_runtime::frame_pacer::frame_bucket(now_ms);
    if state.match_state.live_network.is_none()
        && !state
            .match_state
            .lan_service
            .as_ref()
            .is_some_and(LanService::has_transport)
    {
        return;
    }
    let service_ok = service_transport(
        state.platform.focus.window_hidden(),
        state.match_state.lan_service.as_mut(),
        state.match_state.live_network.as_mut(),
        &mut state.match_state.sim_runtime,
        now,
    );
    if mode == Some(SessionMode::Lan) && cooperative::poll(state, now) {
        return;
    }
    if mode == Some(SessionMode::Wol) {
        // WOL room/configuration events stay with its HTTPS control plane.
        // Loading progress and in-match side channels share the same native
        // service/command owners as LAN, over authenticated relay datagrams.
        loop {
            let incoming = if let Some(live) = state.match_state.live_network.as_mut() {
                live.pop_global_received()
            } else {
                state
                    .match_state
                    .lan_service
                    .as_mut()
                    .and_then(LanService::pop_global_received)
            };
            let Some(incoming) = incoming else {
                break;
            };
            if accepts_online_application_packet(
                &incoming.payload,
                state.match_state.live_network.is_some(),
                crate::app::loading::pump::network_loading_active(
                    state.frontend.chrome.screen(),
                    &state.loading,
                ),
            ) {
                let mut effects = LanReceiveEffects::default();
                if let Err(error) = receive(state, incoming, now, &mut effects) {
                    log::debug!("Ignored online match packet: {error:#}");
                }
                crate::app::match_runtime::network_match_driver::apply_lan_receive_effects(
                    state,
                    effects.beacon,
                    effects.destroyed,
                );
            }
            service_transport(
                state.platform.focus.window_hidden(),
                state.match_state.lan_service.as_mut(),
                state.match_state.live_network.as_mut(),
                &mut state.match_state.sim_runtime,
                now,
            );
        }
        if state.match_state.lan_service.is_some() {
            drain_match_requests(state);
        }
        return;
    }
    // BB timeout may have queued CancelJoin before this service pass. Apply
    // that existing request FIFO before ingress can complete the same attempt;
    // the endpoint/challenge must survive until its cleanup receipt/drain.
    let mut sounds = UiSounds::default();
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    lobby::drain_requests(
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
        &mut sounds,
        now,
    );
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
    // A departure that holds the pass ends it once its steps have run where
    // it returned them; only a kick's cleanup can fail.
    let departed = move |state: &mut AppState, service_ok: bool| {
        let mut sounds = UiSounds::default();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let steps = advance_departure(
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
            &mut sounds,
            now,
            service_ok,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        let Some(steps) = steps else {
            return false;
        };
        if let Err(error) = App::apply_service_steps(state, steps) {
            log::error!("LAN kick cleanup failed: {error:#}");
        }
        true
    };
    if departed(state, service_ok) {
        return;
    }
    advance_go(state, now, service_ok);
    loop {
        if crate::app::shell_network_setup::lan_go_receive_mode(
            state.frontend.network_setup_protocol.as_ref(),
        ) == crate::app::shell_network_setup::LanGoReceiveMode::Defer
        {
            break;
        }
        let incoming = if let Some(live) = state.match_state.live_network.as_mut() {
            live.pop_global_received()
        } else {
            state
                .match_state
                .lan_service
                .as_mut()
                .and_then(|service| service.pop_lobby_received(&state.match_state.session))
        };
        let Some(incoming) = incoming else {
            break;
        };
        let mode = crate::app::shell_network_setup::lan_go_receive_mode(
            state.frontend.network_setup_protocol.as_ref(),
        );
        // gamemd's host reply wait (0x005DD6F8) also records a 0x10 map-file
        // request. VERA guests transfer the map before GO and reply only 0x13.
        let accepted_kind = mode != crate::app::shell_network_setup::LanGoReceiveMode::RepliesOnly
            || incoming
                .payload
                .get(..4)
                .is_some_and(|kind| kind == LanMessageKind::ReadyToGo.raw().to_le_bytes());
        if accepted_kind {
            let mut effects = LanReceiveEffects::default();
            if let Err(error) = receive(state, incoming, now, &mut effects) {
                log::debug!("Ignored LAN application packet: {error:#}");
            }
            crate::app::match_runtime::network_match_driver::apply_lan_receive_effects(
                state,
                effects.beacon,
                effects.destroyed,
            );
        }
        //53FF10 marks only the head consumed;541820/5400D0 retires it.
        let service_ok = service_transport(
            state.platform.focus.window_hidden(),
            state.match_state.lan_service.as_mut(),
            state.match_state.live_network.as_mut(),
            &mut state.match_state.sim_runtime,
            now,
        );
        if departed(state, service_ok) {
            return;
        }
        advance_go(state, now, service_ok);
    }
    setup_room::poll_setup_leases(state, now);
    // Lossy presence probes use the first available global slots before the
    // bulk map window refills them; they add no reliable admission/retry queue.
    let in_setup = state.frontend.network_setup_protocol.is_some();
    let lease_active = lan_service::setup_liveness_active(
        state.match_state.lan_service.as_ref(),
        state.match_state.live_network.as_ref(),
        state.match_state.session_mode(),
        state.frontend.shell_exit.is_some(),
        in_setup,
    );
    lan_service::announce(
        state.match_state.lan_service.as_mut(),
        state.match_state.live_network.as_mut(),
        &state.match_state.session,
        || {
            state
                .frontend
                .multiplayer_shell_runtime
                .local_participant()
        },
        in_setup,
        lease_active,
        now,
    );
    maps::poll(state);
    if let Some(service) = state.match_state.lan_service.as_mut() {
        service.flush_setup();
    }
    let step = online::poll_direct_start(
        &mut state.frontend,
        &state.shell_layout,
        state.external_launch.error().is_some(),
        &mut state.match_state,
    );
    if let Some(step) = step {
        App::apply_step(state, step);
    }
    setup_room::drain_setup_requests(state, now);
    drain_match_requests(state);
    advance_go(state, now, true);
}

fn advance_go(state: &mut AppState, now: u32, service_ok: bool) {
    let Some(observation) = state
        .match_state
        .lan_service
        .as_ref()
        .and_then(|service| service.go_transport_observation(service_ok))
    else {
        return;
    };
    if !observation.service_ok
        && crate::app::shell_network_setup::lan_go_receive_mode(
            state.frontend.network_setup_protocol.as_ref(),
        ) != crate::app::shell_network_setup::LanGoReceiveMode::Normal
    {
        // A retired failed send is not proof that its final fragment or GO
        // arrived. Fail through the existing setup owner instead of loading.
        App::apply_step(state, crate::app::shell_network_setup::fail_go_delivery());
        return;
    }
    let queued = observation.queued;
    if queued != 0 {
        // VERA's larger setup can remain outside the native160-slot owner.
        // Do not enter or complete the native GO drain until both are empty.
        return;
    }
    let response = observation.response_time;
    if !crate::app::shell_network_setup::observe_lan_go_transport(
        &mut state.frontend.network_setup_protocol,
        now,
        queued,
        observation.service_ok,
    ) {
        return;
    }
    let host = state.match_state.session.host();
    // `observe_lan_go_transport` can fail the setup, which closes the visit.
    let Some(service) = state.match_state.lan_service.as_mut() else {
        return;
    };
    service.apply_start_timing(host, true);
    let result = (|| -> anyhow::Result<()> {
        if !state.match_state.session.host() {
            crate::app::shell_network_setup::service_event(
                state,
                crate::app::shell_network_setup::NetworkSetupEvent::Timing {
                    protocol: 2,
                    response_times: [response, response],
                },
            )?;
        }
        crate::app::shell_network_setup::service_event(
            state,
            crate::app::shell_network_setup::NetworkSetupEvent::GoCompleted,
        )
    })();
    if let Err(error) = result {
        log::error!("LAN start handoff failed: {error:#}");
    }
}

/// `None` while no departure holds the pass. Otherwise the poll ends its pass
/// once it has applied the returned steps: Back's leave or a kick's cleanup;
/// a join's cancel takes none.
#[must_use]
#[allow(clippy::too_many_arguments)]
fn advance_departure(
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    dialogs: &mut crate::ui::shell::controller::DialogController,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    maps: &Maps,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &crate::app::strings::Strings,
    sounds: &mut UiSounds,
    now: u32,
    service_ok: bool,
) -> Option<Vec<ServiceStep>> {
    let service = match_state.lan_service.as_mut()?;
    let wait_reason = service.departure_reason()?;
    let canceling = matches!(wait_reason, DepartureReason::CancelJoin { .. });
    service.flush_setup();
    let Some(reason) = service.departure_ready(now, service_ok) else {
        // A Back or kick that still waits holds the pass; a join's cancel
        // does not.
        return if canceling { None } else { Some(Vec::new()) };
    };
    let step = match reason {
        DepartureReason::CancelJoin { game_id } => {
            service.clear_setup();
            crate::app::shell_lan::service_event(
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
                sounds,
                crate::app::shell_lan::LanServiceEvent::JoinCanceled { game_id },
            );
            None
        }
        DepartureReason::Back => {
            let dialog =
                crate::app::shell_network_setup::dialog(frontend, shell_layout, match_state);
            Some(ServiceStep::Client(ClientStep::Leave(
                crate::app::frontend::shell_transition::ShellSlideKind::NetworkSetup(dialog),
                Box::new(crate::app::shell_network_setup::commit_back),
            )))
        }
        DepartureReason::Kicked => Some(ServiceStep::Setup(
            crate::app::shell_network_setup::NetworkSetupEvent::Kicked,
        )),
    };
    Some(step.into_iter().collect())
}

#[derive(Default)]
struct LanReceiveEffects {
    beacon: Option<crate::app::match_runtime::beacons::BeaconEffects>,
    destroyed: Option<crate::app::match_runtime::network_match::ConnectionDestroyed>,
}

fn receive(
    state: &mut AppState,
    incoming: GlobalMessage,
    now: u32,
    out: &mut LanReceiveEffects,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        incoming.product_id == LAN_PRODUCT_ID,
        "different LAN product"
    );
    if crate::net::lan_messages::extended_setup::campaign::is_control(&incoming.payload) {
        return receive_campaign_control(&mut state.match_state, incoming);
    }
    if state
        .match_state
        .lan_service
        .as_ref()
        .and_then(LanService::departure_reason)
        .is_some_and(|reason| matches!(reason, DepartureReason::CancelJoin { .. }))
        && incoming
            .payload
            .get(..4)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_le_bytes)
            != Some(LanMessageKind::JoinCanceled.raw())
    {
        return Ok(());
    }
    if incoming.payload.starts_with(lan_service::maps::MAGIC) {
        anyhow::ensure!(
            state.match_state.session_mode() == SessionMode::Lan,
            "LAN map packet outside a LAN visit"
        );
        return maps::receive(
            state.config.game_config(),
            &mut state.frontend,
            &mut state.match_state,
            incoming.source,
            &incoming.payload,
        );
    }
    if incoming
        .payload
        .starts_with(crate::net::lan_messages::extended_setup::MAGIC)
    {
        return options::receive_extended(state, incoming.source, &incoming.payload, now);
    }
    if lan_service::loading::is_progress(&incoming.payload) {
        let scope = state
            .match_state
            .lan_service
            .as_ref()
            .and_then(LanService::setup_scope);
        if let Some((source, percent)) = lan_service::loading::decode_progress(
            &state.match_state.session,
            scope,
            crate::net::global::GlobalMessageRef {
                source: incoming.source,
                product_id: incoming.product_id,
                sequence: incoming.sequence,
                payload: &incoming.payload,
            },
        )? {
            state
                .loading
                .accept_progress(&state.match_state.session, source, percent);
        }
        return Ok(());
    }
    if incoming.payload.len() == crate::net::lan_messages::ingame::BEACON_LEN
        && matches!(incoming.payload.first(), Some(0x20 | 0x21))
    {
        //48D7AA..48D7EF: no source or session check precedes the manager.
        let message = crate::net::lan_messages::ingame::BeaconMessage::decode(&incoming.payload)?;
        if state.match_state.live_network.is_some() && state.match_state.sim_runtime.is_installed()
        {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let mode = state.match_state.session_mode();
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            out.beacon = Some(crate::app::match_runtime::beacons::receive(
                state.match_state.match_presentation.beacons_mut(),
                &state.match_state.sim_runtime,
                &mut state.match_state.session,
                &mut state.match_state.match_audio,
                mode,
                rules,
                message.record(),
            ));
        }
        return Ok(());
    }
    let message = LanMessage::decode(&incoming.payload)?;
    if crate::app::loading::pump::network_loading_active(state.frontend.chrome.screen(), &state.loading)
        && let Some(departed) = state.match_state.lan_service.as_ref().and_then(|service| {
            service
                .loading_departure_source(&state.match_state.session, incoming.source, &message)
                .ok()
                .flatten()
        })
        && state
            .match_state
            .session
            .retire_network_start_on_departure(departed)
    {
        //Native48D81A->5DA750 has already-bound private Houses. VERA builds
        //those after synchronous loading: cancel this attempt at its safe
        //boundary through the existing loading-failure owner, never install
        //a stale result or invent a partial House/roster mutation.
        crate::app::loading::pump::cancel_network_loading(
            state,
            &crate::i18n::tr("VERA:PlayerLeftWhileLoading"),
        );
        return Ok(());
    }
    if state.match_state.live_network.is_some() {
        if message.kind() == LanMessageKind::Departure {
            let session = &mut state.match_state.session;
            if session.campaign_result().is_some() {
                if let Some(source) = session.network_endpoint_source(incoming.source) {
                    session.disconnect_network_participant(source);
                } else {
                    session.disconnect_network_watcher(incoming.source);
                }
                return Ok(());
            }
            //ProcessGlobalPackets48D81A uses the active private endpoint;
            //the packet name is irrelevant. This is not a synchronized EXIT.
            let matched = &mut state.match_state;
            let destroyed = if let (Some(live), Some(runtime)) = (
                matched.live_network.as_mut(),
                matched.sim_runtime.write_sim(SimWrite::Network),
            ) {
                crate::app::match_runtime::network_match::receive_departure(
                    &mut matched.session,
                    &mut runtime.simulation,
                    live,
                    incoming.source,
                )
            } else {
                None
            };
            out.destroyed = destroyed;
            return Ok(());
        }
        if let Some(chat) = message.in_game_chat_fields() {
            let (name, color) = crate::app::match_runtime::network_match::chat_sender(
                &state.match_state.session,
                incoming.source,
                message.name(),
                chat.color as i32,
            );
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            crate::app::input_driver::chat_receive_packet(
                &state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &mut sounds,
                &state.settings,
                &name,
                color,
                &chat.text(),
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
            return Ok(());
        }
        if let Some(taunt) = message.in_game_taunt_fields() {
            crate::app::input::taunt::receive(
                &state.frontend.multiplayer_shell_runtime,
                state.match_state.session_mode(),
                &state.match_state.sim_runtime,
                &state.process_assets,
                &mut state.audio,
                taunt.byte,
            );
            return Ok(());
        }
        if let Some(text) = message.beacon_text_fields() {
            //48D7F4..48D810: like 0x20/0x21, no source or session check.
            if state.match_state.sim_runtime.is_installed() {
                let mode = state.match_state.session_mode();
                out.beacon = Some(crate::app::match_runtime::beacons::receive_text(
                    state.match_state.match_presentation.beacons_mut(),
                    &state.match_state.sim_runtime,
                    &mut state.match_state.session,
                    mode,
                    text.house,
                    text.slot,
                    &text.text_units(),
                ));
            }
            return Ok(());
        }
        if let Some(runtime) = state.match_state.sim_runtime.runtime()
            && let Some((voter, target)) =
                crate::app::match_runtime::network_match::decode_kick_proposal(
                    &state.match_state.session,
                    &runtime.simulation,
                    incoming.source,
                    &incoming.payload,
                )
        {
            state.match_state.network_wait.queue_vote(voter, target);
        }
        return Ok(());
    }
    if matches!(
        message.kind(),
        LanMessageKind::Options
            | LanMessageKind::PlayerChoices
            | LanMessageKind::ReadyToGo
            | LanMessageKind::StartPrompt
            | LanMessageKind::Go
            | LanMessageKind::Departure
    ) {
        let proof = message
            .session_proof()?
            .ok_or_else(|| anyhow::anyhow!("LAN control has no confirmed peer proof"))?;
        if !state
            .match_state
            .lan_service
            .as_ref()
            .is_some_and(|service| service.peer_admission_matches(incoming.source, &proof))
        {
            return Ok(());
        }
    }
    if let Some(chat) = message.in_game_chat_fields() {
        if let Some(game) = active_game_name(
            state.match_state.lan_service.as_ref(),
            &state.match_state.session,
        ) {
            anyhow::ensure!(
                chat.game_name_hash == crate::net::lan_messages::game_name_hash(&game),
                "chat belongs to a different game"
            );
        }
        if let Some(line) = chat_line(
            &local_name(&state.frontend, &state.match_state.session),
            &message,
            &chat,
        ) {
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            crate::app::shell_lan::append_chat(
                &state.renderer,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                line,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                UiSound::IncomingMessage.into(),
            );
        }
        return Ok(());
    }
    match message.payload() {
        LanPayload::Keepalive => {
            if lan_service::setup_liveness_active(
                state.match_state.lan_service.as_ref(),
                state.match_state.live_network.as_ref(),
                state.match_state.session_mode(),
                state.frontend.shell_exit.is_some(),
                state.frontend.network_setup_protocol.is_some(),
            ) {
                let keepalive = state
                    .match_state
                    .lan_service
                    .as_mut()
                    .ok_or_else(closed_visit)?
                    .accept_setup_keepalive(&state.match_state.session, &incoming, &message, now)?;
                let differs = match keepalive {
                    SetupKeepalive::OtherBuild(name) => Some(format!(
                        "direct participant {name} runs another VERA20k build"
                    )),
                    SetupKeepalive::OtherRules(name) => Some(format!(
                        "direct participant {name}: {}",
                        crate::app::shell_network_setup::agreement::rules_differ_text(
                            &state.frontend.mods,
                            &state.process_assets
                        )
                    )),
                    SetupKeepalive::Ignored | SetupKeepalive::Renewed => None,
                };
                if let Some(reason) = differs {
                    // As when its lease runs out, with the reason.
                    state
                        .match_state
                        .lan_service
                        .as_mut()
                        .ok_or_else(closed_visit)?
                        .retire_setup_peer(incoming.source);
                    App::fail_external_launch(state, &reason);
                }
            }
        }
        LanPayload::Options(options) => {
            if state.frontend.network_setup_protocol.is_some() {
                let text = options.text;
                if matches!(text.first(), Some(b'A' | b'K')) {
                    let source = state
                        .match_state
                        .session
                        .network_endpoint_source(incoming.source)
                        .ok_or_else(|| {
                            anyhow::anyhow!("options sender has no admitted endpoint")
                        })?;
                    let value = crate::rules::ini_value::crt_atoi(
                        &crate::util::native_string::widen_bytes(&text[1..]),
                    );
                    let proof = message
                        .session_proof()?
                        .ok_or_else(|| anyhow::anyhow!("LAN acknowledgement has no scope"))?;
                    if value != 0
                        && !state
                            .match_state
                            .lan_service
                            .as_ref()
                            .is_some_and(|service| service.validate_peer_agreement(&proof))
                    {
                        return Ok(());
                    }
                    if value == 0
                        && !state
                            .match_state
                            .lan_service
                            .as_ref()
                            .is_some_and(|service| service.validate_scope(&proof))
                    {
                        return Ok(());
                    }
                    let event = if text[0] == b'A' {
                        crate::app::shell_network_setup::NetworkSetupEvent::PlayerReady {
                            index: source,
                            accepted: value != 0,
                        }
                    } else {
                        crate::app::shell_network_setup::NetworkSetupEvent::MapStatus {
                            index: source,
                            status: u8::try_from(value)?,
                        }
                    };
                    crate::app::shell_network_setup::service_event(state, event)?;
                } else if text.starts_with(b"C0") {
                    // 0x005E43CE: the host's campaign text. Like player
                    // choices it names the session, not one options revision.
                    lan_service::ensure_host_source(
                        state.match_state.lan_service.as_ref(),
                        &state.match_state.session,
                        incoming.source,
                    )?;
                    let proof = message
                        .session_proof()?
                        .ok_or_else(|| anyhow::anyhow!("co-op campaign has no LAN scope"))?;
                    if !state
                        .match_state
                        .lan_service
                        .as_ref()
                        .is_some_and(|service| service.in_room(&proof))
                    {
                        return Ok(());
                    }
                    let text = crate::util::native_string::widen_bytes(text);
                    crate::app::shell_network_setup::service_event(
                        state,
                        crate::app::shell_network_setup::NetworkSetupEvent::CooperativeCampaign(
                            text,
                        ),
                    )?;
                } else {
                    // VERA sends the full options and roster as VS31 setup.
                    anyhow::bail!("unknown LAN options text");
                }
            }
        }
        LanPayload::PlayerChoices { text } => {
            if state.frontend.network_setup_protocol.is_some() {
                let proof = message
                    .session_proof()?
                    .ok_or_else(|| anyhow::anyhow!("player choices have no LAN scope"))?;
                if !state
                    .match_state
                    .lan_service
                    .as_ref()
                    .is_some_and(|service| service.in_room(&proof))
                {
                    return Ok(());
                }
                anyhow::ensure!(text.first() == Some(&b'R'), "unknown player choices text");
                let name = message.name();
                let launch = state
                    .match_state
                    .session
                    .network_setup()
                    .ok_or_else(|| anyhow::anyhow!("no setup"))?;
                // VERA binds the actor to the confirmed physical sender. The
                // packet's display name cannot select another guest's row.
                let source = state
                    .match_state
                    .session
                    .network_endpoint_source(incoming.source)
                    .filter(|&source| launch.humans[source].name.eq_ignore_ascii_case(&name))
                    .ok_or_else(|| anyhow::anyhow!("player choices sender is not admitted"))?;
                // The guest's pick is read by the same owner the room
                // publication uses, so a pick the host accepts is a pick the
                // room re-applies.
                let (choices, observer) = lan_service::picks::decoded_player_choices(
                    &text[1..],
                    &launch.humans[source].slot,
                )?;
                crate::app::shell_network_setup::service_event(
                    state,
                    crate::app::shell_network_setup::NetworkSetupEvent::PlayerChoices {
                        index: source,
                        choices,
                        observer,
                    },
                )?;
            }
        }
        LanPayload::ReadyToGo => {
            let proof = message
                .session_proof()?
                .ok_or_else(|| anyhow::anyhow!("GO reply has no LAN scope"))?;
            if !state
                .match_state
                .lan_service
                .as_ref()
                .is_some_and(|service| {
                    service.validate_peer_agreement(&proof)
                        && service.setup_maps_verified(
                            crate::app::match_protocol::campaign_room::local_map_verified(
                                &state.match_state.session,
                            ),
                        )
                        && service.setup_roster_complete(&state.match_state.session)
                })
            {
                return Ok(());
            }
            if let Some(source_index) = state
                .match_state
                .session
                .network_endpoint_source(incoming.source)
                && state.frontend.network_setup_protocol.is_some()
            {
                crate::app::shell_network_setup::service_event(
                    state,
                    crate::app::shell_network_setup::NetworkSetupEvent::GoAcknowledged {
                        source_index,
                    },
                )?;
            }
        }
        LanPayload::StartPrompt => {
            if state.frontend.network_setup_protocol.is_some() {
                lan_service::ensure_host_source(
                    state.match_state.lan_service.as_ref(),
                    &state.match_state.session,
                    incoming.source,
                )?;
                let proof = message
                    .session_proof()?
                    .ok_or_else(|| anyhow::anyhow!("start prompt has no LAN scope"))?;
                if !state
                    .match_state
                    .lan_service
                    .as_ref()
                    .is_some_and(|service| service.in_room(&proof))
                {
                    return Ok(());
                }
                crate::app::shell_network_setup::service_event(
                    state,
                    crate::app::shell_network_setup::NetworkSetupEvent::StartPrompt,
                )?;
            }
        }
        LanPayload::Go { max_ahead } => {
            if state.frontend.network_setup_protocol.is_some() {
                lan_service::ensure_host_source(
                    state.match_state.lan_service.as_ref(),
                    &state.match_state.session,
                    incoming.source,
                )?;
                let proof = message
                    .session_proof()?
                    .ok_or_else(|| anyhow::anyhow!("GO has no LAN scope"))?;
                if !state
                    .match_state
                    .lan_service
                    .as_ref()
                    .is_some_and(|service| {
                        service.validate_peer_agreement(&proof)
                            && service.setup_maps_verified(
                                crate::app::match_protocol::campaign_room::local_map_verified(
                                    &state.match_state.session,
                                ),
                            )
                            && service.setup_roster_complete(&state.match_state.session)
                    })
                {
                    return Ok(());
                }
                verify_setup_agreement(state)?;
                let seed = state
                    .match_state
                    .session
                    .network_start_seed()
                    .ok_or_else(|| anyhow::anyhow!("GO before host options"))?;
                crate::app::shell_network_setup::service_event(
                    state,
                    crate::app::shell_network_setup::NetworkSetupEvent::HostGo {
                        agreed_seed: seed,
                        max_ahead_frames: max_ahead,
                    },
                )?;
            }
        }
        LanPayload::Advertisement { flags } => {
            let local = local_name(&state.frontend, &state.match_state.session);
            let name = message.name();
            if name.eq_ignore_ascii_case(&local) {
                return Ok(());
            }
            let service = state
                .match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?;
            let open = flags & 1 != 0;
            service.record_advertised_game(incoming.source, name, open, now);
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            lobby::project_games(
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
                &mut sounds,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
        }
        LanPayload::Discovery => {
            if state.match_state.session.host()
                && let Some(launch) = state.match_state.session.network_setup()
            {
                let name = launch
                    .humans
                    .first()
                    .map(|human| human.name.clone())
                    .unwrap_or_default();
                let advertisement = LanMessage::advertisement(&name, true)?;
                lan_service::send(
                    state.match_state.lan_service.as_mut(),
                    state.match_state.live_network.as_mut(),
                    &advertisement,
                    direct(incoming.source),
                    true,
                );
            }
        }
        LanPayload::JoinRequest(request) => {
            let editable = state
                .frontend
                .network_setup_protocol
                .as_ref()
                .is_some_and(|protocol| protocol.editable());
            let fallback_name = state
                .frontend
                .multiplayer_shell_runtime
                .local_participant()
                .name;
            lan_service::offer_join(
                editable,
                &fallback_name,
                state.match_state.lan_service.as_mut(),
                &state.match_state.session,
                &state.process_assets,
                incoming.source,
                &message,
                request,
                now,
            )?;
        }
        LanPayload::JoinConfirm => lobby::confirm_join(state, incoming.source, &message, now)?,
        LanPayload::CancelJoin => lobby::cancel_join(state, incoming.source, &message)?,
        LanPayload::JoinCanceled => {
            let proof = message
                .session_proof()?
                .ok_or_else(|| anyhow::anyhow!("cancel receipt has no proof"))?;
            let service = state
                .match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?;
            service.accept_cancel_receipt(incoming.source, &proof);
        }
        LanPayload::JoinAccepted(_) => {
            let proof = message
                .session_proof()?
                .ok_or_else(|| anyhow::anyhow!("challenge has no proof"))?;
            let name = local_name(&state.frontend, &state.match_state.session);
            let service = state
                .match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?;
            if !service.accepts_join_reply(incoming.source, &proof) {
                return Ok(());
            }
            anyhow::ensure!(
                proof.version == service.build_version() && proof.admission_nonce != [0; 16],
                "invalid LAN admission challenge"
            );
            let confirmation = LanMessage::named(LanNamedMessage::JoinConfirm, &name)?
                .with_session_proof(&proof)?;
            anyhow::ensure!(
                service.queue_setup(std::iter::once((
                    confirmation.as_bytes().to_vec(),
                    direct(incoming.source)
                )))?,
                "LAN confirmation queue is full"
            );
            service.record_join_challenge(proof.scope, proof.admission_nonce);
        }
        LanPayload::JoinConfirmed(fields) => {
            // A VERA room's observer may sit on any row.
            let several_observers = crate::app::shell_network_setup::setup_dialog(
                &state.frontend,
                &state.shell_layout,
                false,
                crate::ui::multiplayer_setup::SetupFlavor::Lan,
            )
            .modern;
            let proof = message
                .session_proof()?
                .ok_or_else(|| anyhow::anyhow!("LAN acceptance has no session proof"))?;
            {
                let service = state
                    .match_state
                    .lan_service
                    .as_ref()
                    .ok_or_else(closed_visit)?;
                if !service.accepts_join_reply(incoming.source, &proof) {
                    return Ok(());
                }
                anyhow::ensure!(
                    proof.version == service.build_version(),
                    "LAN host build mismatch"
                );
                anyhow::ensure!(
                    service.admission_nonce() == Some(proof.admission_nonce),
                    "unconfirmed LAN admission"
                );
            }
            let host_name = message.name();
            let mut local = state.frontend.multiplayer_shell_runtime.local_participant();
            local.raw_slot_index = Some(u8::try_from(fields.assigned_row)?);
            local.slot =
                lan_service::picks::decoded_participant(fields.country, fields.color, &local.slot)?;
            local.role = crate::skirmish_launch::LaunchHumanRole::from_observer(
                (several_observers || fields.assigned_row == fields.observer_row)
                    && fields.country == -3,
            );
            let mut host = local.clone();
            host.name = host_name.clone();
            let service = state
                .match_state
                .lan_service
                .as_mut()
                .ok_or_else(closed_visit)?;
            service.accept_join_confirmed(proof.scope, incoming.source, host_name);
            let step = crate::app::shell_lan::join_accepted(
                &mut state.frontend,
                crate::app::shell_lan::LanJoinAcceptance {
                    game_id: endpoint_id(incoming.source),
                    local,
                    host,
                    observer_row: u8::try_from(fields.observer_row).ok().filter(|row| {
                        usize::from(*row) < crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT
                    }),
                },
            );
            if let Some(step) = step {
                App::apply_step(state, step);
            }
        }
        LanPayload::ParticipantDetails(fields) => {
            if state.frontend.network_setup_protocol.is_some() {
                lobby::accept_participant(state, incoming.source, &message, fields)?;
            } else {
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                setup_room::observe_participant(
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
                    &mut sounds,
                    incoming.source,
                    message,
                    now,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
        }
        LanPayload::Presence { .. } => {
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            setup_room::observe_participant(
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
                &mut sounds,
                incoming.source,
                message,
                now,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
        }
        LanPayload::GameQuery => {
            if state.match_state.session.network_setup().is_some() {
                let game_name = active_game_name(
                    state.match_state.lan_service.as_ref(),
                    &state.match_state.session,
                );
                if let Some(game_name) = game_name
                    .as_deref()
                    .filter(|&game_name| game_name == message.name())
                {
                    let local = state
                        .match_state
                        .session
                        .network_setup()
                        .expect("setup")
                        .local_player();
                    let fields = crate::net::lan_messages::LanParticipantDetails {
                        country: local.slot.country_shell_value(local.is_observer()),
                        color: local.slot.color_shell_value(),
                        game_name_hash: crate::net::lan_messages::game_name_hash(game_name),
                        field_0x53: u32::from(local.raw_slot_index.unwrap_or(0)),
                        field_0x57: u32::from(local.is_observer()),
                    };
                    //5DC170 leaves an empty serial when its registry read fails.
                    let name = local.name.clone();
                    let proof = state
                        .match_state
                        .lan_service
                        .as_ref()
                        .ok_or_else(closed_visit)?
                        .control_proof()?;
                    let response =
                        LanMessage::participant(&name, &[], fields)?.with_session_proof(&proof)?;
                    lan_service::send(
                        state.match_state.lan_service.as_mut(),
                        state.match_state.live_network.as_mut(),
                        &response,
                        direct(incoming.source),
                        true,
                    );
                }
            }
        }
        LanPayload::Departure => {
            let proof = message
                .session_proof()?
                .ok_or_else(|| anyhow::anyhow!("departure has no LAN scope"))?;
            if !state
                .match_state
                .lan_service
                .as_ref()
                .is_some_and(|service| service.in_room(&proof))
            {
                return Ok(());
            }
            if let Some(source) = state
                .match_state
                .session
                .network_endpoint_source(incoming.source)
                && state.frontend.network_setup_protocol.is_some()
            {
                let host_left = {
                    let service = state
                        .match_state
                        .lan_service
                        .as_mut()
                        .ok_or_else(closed_visit)?;
                    service.remove_peer_admission(incoming.source);
                    service
                        .admitted_host()
                        .is_some_and(|(_, endpoint)| endpoint == incoming.source)
                };
                if host_left {
                    crate::app::shell_network_setup::service_event(
                        state,
                        crate::app::shell_network_setup::NetworkSetupEvent::HostLeft,
                    )?;
                } else {
                    crate::app::shell_network_setup::service_event(
                        state,
                        crate::app::shell_network_setup::NetworkSetupEvent::ParticipantLeft {
                            index: source,
                        },
                    )?;
                    if state.match_state.session.host()
                        && let Some(protocol) = state.frontend.network_setup_protocol.as_mut()
                    {
                        protocol.republish_setup();
                    }
                }
            }
        }
        LanPayload::JoinDenied { reason } => {
            if let Some(service) = state.match_state.lan_service.as_ref()
                && service.pending_host() == Some(incoming.source)
            {
                let proof = message
                    .session_proof()?
                    .ok_or_else(|| anyhow::anyhow!("LAN denial has no request proof"))?;
                if service.join_nonce() != Some(proof.join_nonce) {
                    return Ok(());
                }
                let game_id = endpoint_id(incoming.source);
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                crate::app::shell_lan::service_event(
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
                    &mut sounds,
                    crate::app::shell_lan::LanServiceEvent::JoinDenied { game_id, reason },
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
                state
                    .match_state
                    .lan_service
                    .as_mut()
                    .ok_or_else(closed_visit)?
                    .clear_pending_host();
            } else if state.frontend.network_setup_protocol.is_some() {
                let proof = message
                    .session_proof()?
                    .ok_or_else(|| anyhow::anyhow!("kick has no LAN scope"))?;
                if !state
                    .match_state
                    .lan_service
                    .as_ref()
                    .is_some_and(|service| service.in_room(&proof))
                {
                    return Ok(());
                }
                let service = state
                    .match_state
                    .lan_service
                    .as_ref()
                    .ok_or_else(closed_visit)?;
                if proof.join_nonce != service.join_nonce().unwrap_or([0; 16])
                    || proof.admission_nonce != service.admission_nonce().unwrap_or([0; 16])
                {
                    return Ok(());
                }
                state
                    .match_state
                    .lan_service
                    .as_mut()
                    .ok_or_else(closed_visit)?
                    .begin_kicked_exit(&state.match_state.session, incoming.source, now)?;
                crate::app::shell_network_setup::lock_lan_departure(
                    &mut state.frontend.network_setup_protocol,
                );
            }
        }
        _ => {}
    }
    Ok(())
}

fn receive_campaign_control(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    incoming: GlobalMessage,
) -> anyhow::Result<()> {
    use crate::net::lan_messages::extended_setup::campaign::Signal;
    let Some((source, record)) = decode_campaign_control(
        match_state.lan_service.as_ref(),
        match_state.live_network.as_ref(),
        &match_state.session,
        &incoming,
    )?
    else {
        return Ok(());
    };
    match record.signal {
        Signal::NarrativeReady { .. }
        | Signal::NarrativeRelease { .. }
        | Signal::NarrativeAbort { .. } => {
            if crate::app::match_runtime::narrative_sync::enabled(
                &match_state.session,
                match_state.live_network.is_some(),
                match_state.match_diagnostics.is_replay_playback(),
            ) {
                let from_host = lan_service::campaign_host_source(
                    match_state.lan_service.as_ref(),
                    &match_state.session,
                ) == Some(source);
                let is_host = match_state.session.host();
                let playing = match_state.session.network_connected_source_indices();
                match_state
                    .match_presentation
                    .effects_mut().narrative_sync_mut()
                    .receive_signal(is_host, from_host, playing, source, record.signal);
            }
        }
        Signal::StageVote(_)
        | Signal::StagePrepare { .. }
        | Signal::StageAccepted(_)
        | Signal::StageBegin(_)
        | Signal::StageBegun(_)
        | Signal::StageAbort => {
            let receipt = (record.scope.is_some()
                && matches!(record.signal, Signal::StageBegun(_)))
            .then_some(incoming);
            crate::app::match_runtime::stage_result::receive(
                match_state.lan_service.as_ref(),
                match_state.live_network.as_ref(),
                &mut match_state.session,
                source,
                record.signal,
                receipt,
            );
        }
    }
    Ok(())
}

pub(super) fn drain_match_requests(state: &mut AppState) {
    if let Some(service) = state.match_state.lan_service.as_mut()
        && let Err(error) = service.drain_loading_reports(&mut state.match_state.session)
    {
        // The held loader fails its load on the same error; cancel before
        // draining match requests so a retiring attempt cannot send stale traffic.
        log::warn!("Loading report failed: {error:#}");
        crate::app::loading::pump::cancel_network_loading(
            state,
            &crate::i18n::tr("VERA:LoadingFailed"),
        );
    }
    lan_service::drain_match_requests(
        state.match_state.lan_service.as_mut(),
        state.match_state.live_network.as_mut(),
        &mut state.match_state.session,
        &state.match_state.sim_runtime,
        || {
            state
                .frontend
                .multiplayer_shell_runtime
                .local_participant()
                .name
        },
    );
}
