//! Entry-layer driver for `shell_wol::live_service` (`Layer::Entry`).

pub(crate) mod events;
pub(crate) mod maps;
pub(crate) mod match_start;
pub(crate) mod requests;
pub(crate) mod responses;

use crate::app::AppState;
use crate::app::PlatformState;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use crate::app::external_launch::ExternalLaunch;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::{NetworkSetupEvent, NetworkSetupRequest};
use crate::app::shell_wol::live_service::{
    self as svc, LiveService, POLL_INTERVAL, match_report, problem_chat_open,
    sign_in::forget_deleted_account_storage,
};
use crate::app::shell_wol::{
    WolApiStatus, WolPage, WolProvider, WolServer, WolServerList, WolServiceEvent,
    WolServiceRequest, WolVisit, lobby, quick_match, service_event,
};
use crate::app::strings::Strings;
use crate::i18n::tr;
use crate::ui::shell::controller::DialogController;
use crate::util::time::{Duration, Instant};
use anyhow::anyhow;

use match_start::{cancel_watch_start, fail_watch, poll_relay, poll_spawned_exit, poll_watch};
use requests::{poll_start_preparation, request_service, request_setup, restore_accepted_options};
use responses::apply_response;

/// The lobby has deleted this account. Forget only credentials and profile
/// entries that still name it, even if the original form has closed.
pub(super) fn forget_deleted_account(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    game_config: Option<&crate::util::config::GameConfig>,
    settings: &mut crate::app::persistence::options_profile::RetailOptionsProfile,
    lobby_url: &str,
    name: &str,
) {
    forget_deleted_account_storage(
        &mut frontend.launcher_sign_in,
        game_config,
        settings,
        lobby_url,
        name,
    );
    let globals = frontend.wol_account.globals_mut();
    if globals.nickname.eq_ignore_ascii_case(name) {
        globals.nickname.clear();
        globals.password.clear();
        globals.remember = false;
    }
    if let Some(WolPage::Login(login)) = frontend.wol.as_mut().map(|visit| visit.page_mut()) {
        login.account_deleted(dialogs, name);
    }
}

/// The lobby says this version is behind: the desktop updater checks again
/// ([`crate::app::updater::lobby_outdated`]), unless this process runs an
/// external launch (`external_launch`).
pub(super) fn lobby_says_outdated(frontend: &mut FrontendState, external_launch: bool) {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    crate::app::updater::lobby_outdated(&mut frontend.updater, external_launch);
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let _ = (frontend, external_launch);
}

pub(super) fn take_service(wol: Option<&mut WolVisit>) -> Option<LiveService> {
    wol?.take_live_service()
}

pub(super) fn put_service(frontend: &mut FrontendState, service: LiveService) {
    if let Some(visit) = frontend.wol.as_mut() {
        visit.set_live_service(service);
    } else {
        // A service callback can end its visit while this same owner is
        // temporarily borrowed by the reducer. Preserve its cleanup too.
        frontend.online_cleanup.retire(service, Instant::now());
    }
}

pub(crate) fn poll(state: &mut AppState) -> Option<Instant> {
    crate::app::lan_service::poll_online_retirement(&mut state.match_state.lan_service);
    let relay_pending =
        crate::app::lan_service::online_retirement_pending(state.match_state.lan_service.as_ref());
    let cleanup_deadline = state.frontend.online_cleanup.poll(Instant::now());
    for (lobby_url, name) in state.frontend.online_cleanup.take_deleted_accounts() {
        forget_deleted_account(
            &mut state.frontend,
            &mut state.dialogs,
            state.config.game_config(),
            &mut state.settings,
            &lobby_url,
            &name,
        );
    }
    if state
        .frontend
        .wol
        .as_ref()
        .is_none_or(|visit| visit.provider() != WolProvider::Online)
    {
        return cleanup_deadline.or_else(|| relay_pending.then(|| Instant::now() + POLL_INTERVAL));
    }
    if cleanup_deadline.is_some() {
        // The old bearer's logout may retry for a while in an outage. Answer
        // the requests that need no lobby, so the player reaches the login
        // page and its connect wait rather than a blank screen; keep the rest
        // queued until that cleanup is retired.
        let requests = state
            .frontend
            .wol
            .as_mut()
            .map(|visit| visit.take_service_requests())
            .unwrap_or_default();
        let mut kept = Vec::new();
        for request in requests {
            if !answer_local_request(state, &request) {
                kept.push(request);
            }
        }
        if let Some(visit) = state.frontend.wol.as_mut() {
            visit.requests_mut().splice(0..0, kept);
        }
        return cleanup_deadline;
    }
    if state
        .frontend
        .wol
        .as_ref()
        .is_some_and(|visit| visit.live_service().is_none())
    {
        if relay_pending {
            return Some(Instant::now() + POLL_INTERVAL);
        }
        let build_version = state.platform.network_build_version().to_owned();
        match LiveService::new(build_version) {
            Ok(service) => {
                state
                    .frontend
                    .wol
                    .as_mut()
                    .expect("checked visit")
                    .set_live_service(service);
            }
            Err(error) => {
                // Only answer once the user enters the online flow.
                let requests = state
                    .frontend
                    .wol
                    .as_mut()
                    .expect("checked visit")
                    .take_service_requests();
                if requests
                    .iter()
                    .any(|request| matches!(request, WolServiceRequest::EnsureApi))
                {
                    log::warn!("Online play could not start its lobby service: {error:#}");
                    service_event(state, WolServiceEvent::Api(WolApiStatus::Missing));
                }
                return Some(Instant::now() + Duration::from_secs(1));
            }
        }
    }
    let mut service = take_service(state.frontend.wol.as_mut())?;
    if state.frontend.shell_exit.is_none() {
        // A timed-out watch may still be downloading or negotiating. Retire
        // only that admission before handling a later grant.
        if service.watching().is_some_and(|watch| {
            (watch.start.is_some() || service.pending().is_some())
                && !lobby::awaits_watch(state.frontend.wol.as_ref(), &watch.match_id)
        }) {
            cancel_watch_start(
                &mut state.shell_art,
                &mut state.frontend,
                &state.shell_layout,
                &state.maps,
                &state.platform.window,
                &mut state.match_state,
                &mut service,
            );
        }
        while state.frontend.shell_exit.is_none() && state.frontend.wol.is_some() {
            let Some(response) = service.try_recv_response() else {
                break;
            };
            apply_response(state, &mut service, response);
        }
        if state.frontend.shell_exit.is_some() || state.frontend.wol.is_none() {
            // Created/Joined may begin a slide during the drain. Native slides
            // pump no callbacks: leave the following FIFO messages untouched
            // until the transition has admitted the next setup owner.
            put_service(&mut state.frontend, service);
            return Some(Instant::now() + POLL_INTERVAL);
        }
        let requests = state
            .frontend
            .wol
            .as_mut()
            .map(|visit| visit.take_service_requests())
            .unwrap_or_default();
        for request in requests {
            if (service.admission_blocked() || relay_pending)
                && matches!(
                    request,
                    WolServiceRequest::JoinChannel { .. }
                        | WolServiceRequest::CreateChannel { .. }
                        | WolServiceRequest::Watch { .. }
                        | WolServiceRequest::Connect { .. }
                        | WolServiceRequest::VisitLobby
                )
            {
                // Keep the existing UI request queued until acknowledged
                // cleanup has drained old room events. Never bind a new attempt
                // while an old success could still arrive.
                if let Some(visit) = state.frontend.wol.as_mut() {
                    visit.requests_mut().push(request);
                }
            } else {
                request_service(state, &mut service, request);
            }
        }
        service.poll_cleanup(Instant::now());
        if let Some(switch) = service.switching_room_mut() {
            if lobby::online_request_pending(state.frontend.wol.as_ref(), switch.request_id) {
                if let Some((id, operation, payload)) = switch.take_due(Instant::now()) {
                    service.send_command(id, operation, payload);
                }
                // Keep A's queued setup and map traffic in its owner until
                // we know which room owns the session. On refusal it resumes;
                // on admission the old setup is discarded with channel_left.
                put_service(&mut state.frontend, service);
                return Some(Instant::now() + POLL_INTERVAL);
            }
            service.set_switching_room(None);
        }
        if service.watching().is_some() || service.spawned_watch().is_some() {
            // A watcher's setup is no room's: it tells the lobby nothing.
            if let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
                protocol.take_service_requests();
            }
        } else if state.match_state.session_mode()
            == crate::app::match_runtime::session::SessionMode::Wol
        {
            let requests = state
                .frontend
                .network_setup_protocol
                .as_mut()
                .map(|protocol| protocol.take_service_requests())
                .unwrap_or_default();
            let prepares_start = requests
                .iter()
                .any(|request| matches!(request, NetworkSetupRequest::StartGame { .. }));
            let publishes_options = requests.iter().any(|request| {
                matches!(
                    request,
                    NetworkSetupRequest::PublishOptions | NetworkSetupRequest::PublishRoster
                )
            });
            for request in requests {
                // Start publishes one immutable final snapshot. Sending both
                // native roster/options observations separately would create
                // an agreement revision between publication and StartGame.
                if prepares_start
                    && matches!(
                        request,
                        NetworkSetupRequest::PublishOptions | NetworkSetupRequest::PublishRoster
                    )
                {
                    continue;
                }
                // The options this batch publishes already carry the C0.
                if (prepares_start || publishes_options)
                    && matches!(request, NetworkSetupRequest::PublishCooperativeCampaign(_))
                {
                    continue;
                }
                let starts = matches!(request, NetworkSetupRequest::StartGame { .. });
                if let Err(error) = request_setup(state, &mut service, request) {
                    log::warn!("Online setup request failed: {error:#}");
                    let text = if let Some(svc::requests::MapTooSmall(capacity)) =
                        error.downcast_ref()
                    {
                        crate::assets::csf_file::format_csf(
                            &state
                                .strings
                                .label("TXT_SCENARIO_TOO_SMALL", "TXT_SCENARIO_TOO_SMALL"),
                            &[crate::assets::csf_file::CsfArg::Int(i64::from(*capacity))],
                        )
                    } else {
                        tr("VERA:OnlineRequestMismatch")
                    };
                    if starts {
                        service.set_start_preparation(None);
                        fail_start(state, &text);
                    } else {
                        let rules = crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        );
                        notice(
                            &mut state.frontend,
                            &mut state.dialogs,
                            &state.shell_layout,
                            &state.maps,
                            &state.platform.window,
                            &state.match_state,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.renderer,
                            &text,
                        );
                    }
                }
            }
        }
        if service.room_mut().choices_unanswered(Instant::now()) {
            restore_accepted_options(state, &service);
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            notice(
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.platform.window,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                &state.renderer,
                &tr("VERA:ChoicesNotAcknowledged"),
            );
        }
        service.poll_room_options(Instant::now());
        if let Err(error) = poll_start_preparation(state, &mut service) {
            log::warn!("Online start preparation failed: {error:#}");
            service.set_start_preparation(None);
            fail_start(state, &tr("VERA:SettingsNotAgreed"));
        }
        let spawned_exiting = state
            .frontend
            .wol
            .as_ref()
            .and_then(|visit| visit.spawned())
            .is_some_and(|spawned| spawned.has_exit_deadline());
        if !spawned_exiting {
            let admission = match service.expired_admission(Instant::now()) {
                Some(line) => Err((line, anyhow!("the start's admission barrier timed out"))),
                None => poll_relay(state, &mut service)
                    .map_err(|error| ("VERA:RelayConnectionFailed", error)),
            };
            if let Err((line, error)) = admission {
                if service.watching().is_some() {
                    log::warn!("Could not watch the match: {error:#}");
                    fail_watch(
                        &mut state.shell_art,
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.platform.window,
                        &mut state.match_state,
                        &state.strings,
                        &mut service,
                        "VERA:RelayConnectionFailed",
                    );
                } else {
                    log::warn!("Online relay admission failed ({line}): {error:#}");
                    let abort_match_id = service.pending_abort_match_id();
                    cancel_pending(&mut state.frontend, &mut state.match_state, &mut service);
                    if let Some(match_id) = abort_match_id {
                        service.hold_match(Some(match_id));
                        service.begin_finish(Instant::now());
                    }
                    fail_start(state, &tr(line));
                }
            }
        }
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        poll_maps(
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &state.maps,
            &state.platform,
            &state.config,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &mut state.process_assets,
            &state.strings,
            &state.renderer,
            &mut service,
        );
        if let Err(error) = poll_watch(state, &mut service) {
            log::warn!("Could not watch the match: {error:#}");
            fail_watch(
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.platform.window,
                &mut state.match_state,
                &state.strings,
                &mut service,
                "VERA:WatchCouldNotStart",
            );
        }
        if crate::app::lan_service::has_online_relay_route(
            state.match_state.lan_service.as_ref(),
            state.match_state.live_network.as_ref(),
        ) {
            service.poll_renewal(crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32);
        }
        if service.spawned() {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            poll_spawned_exit(
                &state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
                &state.external_launch,
                &mut service,
            );
        }
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        show_problem_line(
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &state.maps,
            &state.platform.window,
            &state.match_state,
            rules,
            &state.process_assets,
            &state.strings,
            &state.renderer,
        );
    }
    put_service(&mut state.frontend, service);
    Some(Instant::now() + POLL_INTERVAL)
}

pub(super) fn notice(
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
    text: &str,
) {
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
            text: text.encode_utf16().collect(),
            color: u32::MAX,
        },
    );
    window.request_redraw();
}

/// The room's map transfer runs only between matches.
pub(super) fn poll_maps(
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
    if !service.spawned() && service.pending().is_none() && service.match_id().is_none() {
        maps::poll(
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
        );
    }
}

fn show_problem_line(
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
    let open = problem_chat_open(
        frontend.chrome.shell_route(),
        frontend.multiplayer_setup.is_some(),
        quick_match::page_open(frontend.wol.as_ref()),
        frontend
            .wol
            .as_ref()
            .is_some_and(|visit| visit.lobby().is_some()),
        lobby::awaiting_room(&match_state.session),
    );
    if !open {
        return;
    }
    if let Some(text) = frontend
        .wol
        .as_mut()
        .and_then(|visit| visit.take_problem_line())
    {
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
            &text,
        );
    }
}

pub(super) fn fail_start(state: &mut AppState, text: &str) {
    if crate::app::loading::pump::cancel_network_loading(state, text) {
        return;
    }
    if crate::app::shell_wol::spawned_visit(state.frontend.wol.as_ref()) {
        // No room or setup to return to: the launch itself failed.
        crate::app::App::fail_external_launch(state, text);
        return;
    }
    let verifying =
        crate::app::shell_network_setup::verify(state.frontend.network_setup_protocol.as_ref())
            .is_some();
    if !verifying && let Some(protocol) = state.frontend.network_setup_protocol.as_mut() {
        // A rejected HTTP Start has not handed the setup to the lobby runner.
        // Keep the ordinary host/join screen and release its pending input.
        protocol.set_start_phase(crate::app::shell_network_setup::StartPhase::Idle);
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        notice(
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &state.maps,
            &state.platform.window,
            &state.match_state,
            rules,
            &state.process_assets,
            &state.strings,
            &state.renderer,
            text,
        );
        return;
    }
    // VERA: the abort leaves the room, and the setup's chat with it
    // (`start_aborted`), so the reason waits for the chat the player lands in.
    crate::app::shell_wol::hold_problem_line(state.frontend.wol.as_mut(), text.to_owned());
    if verifying {
        let _ = crate::app::shell_network_setup::service_event(
            state,
            NetworkSetupEvent::Negotiated { result: 1 },
        );
    } else {
        crate::app::shell_wol::start_aborted(state);
    }
}

pub(super) fn cancel_pending(
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    service: &mut LiveService,
) {
    service.set_start_preparation(None);
    if let Some(protocol) = frontend.network_setup_protocol.as_mut() {
        protocol.set_start_phase(crate::app::shell_network_setup::StartPhase::Idle);
    }
    if service.take_pending().is_some() {
        // A Ready relay may already have moved into the shared transport owner.
        // Retire either ownership location when this start is canceled.
        let fallback_name = frontend.multiplayer_shell_runtime.local_participant().name;
        crate::app::lan_service::close(
            &mut match_state.lan_service,
            match_state.live_network.as_mut(),
            &match_state.session,
            &fallback_name,
        );
    }
}

/// This game is done with its room (it left, signed out or lost the lobby,
/// or the room closed) or with a watch's start: the map transfer and any
/// start stop, and nothing waits for the host's answer.
pub(super) fn end_room(
    frontend: &mut FrontendState,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    service: &mut LiveService,
) {
    maps::cancel(frontend, window, &match_state.session, service);
    cancel_pending(frontend, match_state, service);
    service.room_mut().stop_waiting();
}

pub(crate) fn leave_visit(
    frontend: &mut FrontendState,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
) {
    if let Some(mut service) = take_service(frontend.wol.as_mut()) {
        maps::cancel(frontend, window, &match_state.session, &mut service);
        put_service(frontend, service);
    }
    if let Some(service) = take_service(frontend.wol.as_mut()) {
        frontend.online_cleanup.retire(service, Instant::now());
    }
    let fallback_name = frontend.multiplayer_shell_runtime.local_participant().name;
    crate::app::lan_service::close(
        &mut match_state.lan_service,
        match_state.live_network.as_mut(),
        &match_state.session,
        &fallback_name,
    );
    frontend.wol_account.clear_password();
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
/// The game is closing: hand the online visit to the ordinary cleanup owner
/// (finish, leave, logout and the relay departure), as Back does, and end
/// the visit so nothing but that cleanup runs until exit. A lobby match the
/// shell return has not finished first finishes with the player's result:
/// `quit`, as Abort Mission records it, unless the game already decided one.
/// One still loading has no result and finishes without one, as a match
/// whose loading failed does.
pub(crate) fn retire_visit_for_exit(
    frontend: &mut FrontendState,
    external_launch: &mut ExternalLaunch,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
) {
    let Some(visit) = frontend
        .wol
        .as_ref()
        .filter(|visit| visit.provider() == WolProvider::Online)
    else {
        return;
    };
    match_state.session.take_network_room_return();
    if visit
        .live_service()
        .is_some_and(LiveService::match_unfinished)
    {
        crate::app::App::record_match_result(
            external_launch,
            match_state,
            crate::app::external_launch::ExternalMatchResult::Quit,
        );
        let report = match_report(external_launch);
        if let Some(visit) = frontend.wol.as_mut() {
            visit.match_left_for_exit(report, Instant::now());
        }
    }
    leave_visit(frontend, window, match_state);
    frontend.wol = None;
}

/// Answer a request that needs no lobby; false for any other.
pub(super) fn answer_local_request(state: &mut AppState, request: &WolServiceRequest) -> bool {
    match request {
        WolServiceRequest::EnsureApi => {
            service_event(state, WolServiceEvent::Api(WolApiStatus::Available))
        }
        WolServiceRequest::FetchServers { .. } => {
            service_event(
                state,
                WolServiceEvent::ServerList(Ok(WolServerList {
                    servers: vec![
                        WolServer {
                            name: "VERA:".into(),
                        },
                        WolServer {
                            name: "VERA:Online".into(),
                        },
                    ],
                    selected: 1,
                })),
            );
            service_event(
                state,
                WolServiceEvent::NetStatus(crate::app::shell_wol::SERVER_STATUS_READY),
            );
        }
        _ => return false,
    }
    true
}
