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
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::state::MatchState;
use crate::app::online_driver::setup;
use crate::app::online_driver::wol::{self, WolCall};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::{
    NetworkSetupEvent, NetworkSetupProtocol, NetworkSetupRequest,
};
use crate::app::shell_wol::live_service::{
    self as svc, LiveService, POLL_INTERVAL, match_report, problem_chat_open,
    sign_in::forget_deleted_account_storage,
};
use crate::app::shell_wol::{
    WolApiStatus, WolPage, WolProvider, WolServer, WolServerList, WolServiceEvent,
    WolServiceRequest, WolVisit, lobby, quick_match,
};
use crate::app::strings::Strings;
use crate::i18n::tr;
use crate::ui::shell::controller::DialogController;
use crate::util::time::{Duration, Instant};
use anyhow::anyhow;
use serde_json::Value;
use std::collections::VecDeque;

use match_start::{cancel_watch_start, fail_watch, poll_relay, poll_spawned_exit, poll_watch};
use requests::{pair_for_start, request_service, request_setup, restore_accepted_options};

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

/// Keep the note on this player's online match ([`crate::util::match_exit`])
/// at what the visit's service says of it, or the one that still settles a
/// closed visit.
pub(super) fn note_match(frontend: &FrontendState) {
    let service = frontend.wol.as_ref().and_then(WolVisit::live_service);
    let seat = service.and_then(LiveService::seat);
    crate::util::match_exit::follow(seat.or_else(|| frontend.online_cleanup.seat()));
}

/// What a lobby step leaves for the client once it has decided with the
/// owners it reads, in order: the client's reducers, and the later steps
/// that read what those changed.
enum Effect {
    /// The WOL pages' reducer.
    Wol(WolServiceEvent),
    /// The room setup's reducer; its refusal ends the step with its error.
    Setup(NetworkSetupEvent),
    /// As [`Effect::Setup`], logging this line on a refusal.
    SetupWarned(NetworkSetupEvent, &'static str),
    /// The room setup's reducer, whose refusal changes nothing here.
    SetupIgnored(NetworkSetupEvent),
    /// The host's accepted options again; a refusal says so in the chat.
    Restore(Vec<NetworkSetupEvent>),
    /// A line in the room's chat ([`notice`]).
    Notice(String),
    /// The start failed, and the player hears why ([`failed_start`]).
    FailStart(String),
    /// The match began without this game, which leaves its room
    /// ([`leave_start`]).
    LeaveStart(String),
    /// A network loading under way ends with this line.
    CancelLoading(String),
    /// A launcher's match ends with this reason.
    FailExternalLaunch(String),
    /// The setup's start is aborted.
    StartAborted,
    /// The Quick Match runner's start is aborted.
    QuickMatchAborted,
    /// The lobby refused a join, create, visit or watch.
    RequestFailed {
        id: u64,
        code: u32,
    },
    /// A watch that could not begin ([`fail_watch`]).
    FailWatch(&'static str),
    /// The room's map transfer ([`poll_maps`]).
    PollMaps,
    /// The step fails here with this error.
    Fail(anyhow::Error),
    /// A lobby event; a rejected one is logged and noted in the chat.
    Event {
        kind: String,
        payload: Value,
    },
    Events(events::Step),
    Responses(responses::Step),
    Requests(requests::Step),
    Start(match_start::Step),
}

/// The route: a lobby step's effects in order, each later step's own before
/// the rest. A refused setup event or a failed step ends them with its error.
fn run(
    state: &mut AppState,
    service: &mut LiveService,
    effects: Vec<Effect>,
) -> anyhow::Result<()> {
    let mut effects = VecDeque::from(effects);
    while let Some(effect) = effects.pop_front() {
        let next = match effect {
            Effect::Wol(event) => {
                wol::route(state, WolCall::Service(event));
                Vec::new()
            }
            Effect::Setup(event) => {
                setup::service_event(state, event)?;
                Vec::new()
            }
            Effect::SetupWarned(event, line) => {
                setup::service_event(state, event).inspect_err(|_| log::warn!("{line}"))?;
                Vec::new()
            }
            Effect::SetupIgnored(event) => {
                let _ = setup::service_event(state, event);
                Vec::new()
            }
            Effect::Restore(events) => events
                .into_iter()
                .try_for_each(|event| setup::service_event(state, event))
                .err()
                .map(|_| Effect::Notice(tr("VERA:HostSettingsUnavailable")))
                .into_iter()
                .collect(),
            Effect::Notice(text) => {
                notice(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.platform.window,
                    &state.match_state,
                    &state.renderer,
                    &text,
                );
                Vec::new()
            }
            Effect::FailStart(text) => {
                if crate::app::loading::pump::cancel_network_loading(state, &text, None) {
                    Vec::new()
                } else {
                    failed_start(
                        &mut state.frontend.wol,
                        &mut state.frontend.network_setup_protocol,
                        &mut state.match_state.session,
                        text,
                    )
                }
            }
            Effect::LeaveStart(text) => leave_start(
                &mut state.frontend.wol,
                state.frontend.network_setup_protocol.as_ref(),
                text,
            ),
            Effect::CancelLoading(text) => {
                crate::app::loading::pump::cancel_network_loading(state, &text, None);
                Vec::new()
            }
            Effect::FailExternalLaunch(text) => {
                crate::app::App::fail_external_launch(state, &text);
                Vec::new()
            }
            Effect::StartAborted => {
                wol::route(state, WolCall::StartAborted);
                Vec::new()
            }
            Effect::QuickMatchAborted => {
                wol::route(state, WolCall::QuickMatchStartAborted);
                Vec::new()
            }
            Effect::RequestFailed { id, code } => {
                wol::route(state, WolCall::RequestFailed { id, code });
                Vec::new()
            }
            Effect::FailWatch(key) => {
                fail_watch(
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform.window,
                    &mut state.match_state,
                    &state.strings,
                    service,
                    key,
                );
                Vec::new()
            }
            Effect::PollMaps => {
                poll_maps(
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.platform,
                    &state.config,
                    &mut state.match_state,
                    &mut state.process_assets,
                    &state.strings,
                    &state.renderer,
                    service,
                );
                Vec::new()
            }
            Effect::Fail(error) => return Err(error),
            // The reason goes in the log: a guest who sees too little of the
            // host's room can only tell from it which check refused it.
            Effect::Event { kind, payload } => match events::decide(
                &mut state.frontend,
                &mut state.match_state,
                &state.platform.window,
                service,
                &kind,
                payload,
            )
            .and_then(|effects| run(state, service, effects))
            {
                Ok(()) => Vec::new(),
                Err(error) => {
                    log::warn!("Online lobby update rejected: kind={kind}: {error:#}");
                    vec![Effect::Notice(tr("VERA:InvalidLobbyUpdate"))]
                }
            },
            Effect::Events(step) => events::route(state, service, step)?,
            Effect::Responses(step) => responses::route(state, service, step),
            Effect::Requests(step) => requests::step(
                &mut state.frontend,
                state.config.game_config(),
                &mut state.match_state,
                &mut state.process_assets,
                &state.random,
                &state.maps,
                &state.platform.window,
                service,
                step,
            )?,
            Effect::Start(step) => match_start::route(state, service, step)?,
        };
        for effect in next.into_iter().rev() {
            effects.push_front(effect);
        }
    }
    Ok(())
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
            match local_answer(&request) {
                Some(events) => events.into_iter().for_each(|event| {
                    wol::route(state, WolCall::Service(event));
                }),
                None => kept.push(request),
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
                    wol::route(
                        state,
                        WolCall::Service(WolServiceEvent::Api(WolApiStatus::Missing)),
                    );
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
            let effects = vec![Effect::Responses(responses::Step::Received(response))];
            applied(run(state, &mut service, effects));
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
            if (service.admission_blocked() || relay_pending) && admits_visit(&request) {
                // Keep the existing UI request queued until acknowledged
                // cleanup has drained old room events. Never bind a new attempt
                // while an old success could still arrive.
                if let Some(visit) = state.frontend.wol.as_mut() {
                    visit.requests_mut().push(request);
                }
            } else {
                let effects = request_service(
                    &mut state.frontend,
                    state.config.game_config(),
                    &mut state.match_state,
                    &state.process_assets,
                    &state.platform.window,
                    &state.external_launch,
                    &mut service,
                    request,
                );
                applied(run(state, &mut service, effects));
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
        let session_mode = state.match_state.session_mode();
        let protocol = state.frontend.network_setup_protocol.as_mut();
        for request in setup_requests(protocol, session_mode, &service) {
            let starts = matches!(request, NetworkSetupRequest::StartGame { .. });
            let sent = request_setup(
                &mut state.frontend,
                state.config.game_config(),
                &mut state.match_state,
                &mut state.process_assets,
                &state.random,
                &state.maps,
                &state.platform.window,
                &mut service,
                request,
            )
            .and_then(|effects| run(state, &mut service, effects));
            if let Err(error) = sent {
                log::warn!("Online setup request failed: {error:#}");
                let text = refused_setup_text(&state.strings, &error);
                let effect = if starts {
                    service.set_start_preparation(None);
                    Effect::FailStart(text)
                } else {
                    Effect::Notice(text)
                };
                applied(run(state, &mut service, vec![effect]));
            }
        }
        if service.room_mut().choices_unanswered(Instant::now()) {
            let mut effects =
                restore_accepted_options(&mut state.frontend, &state.match_state.session, &service);
            effects.push(Effect::Notice(tr("VERA:ChoicesNotAcknowledged")));
            applied(run(state, &mut service, effects));
        }
        service.poll_room_options(Instant::now());
        let effects = pair_for_start(
            &mut state.frontend,
            &state.match_state.session,
            &mut state.process_assets,
            &mut state.shell_rules,
        );
        if let Err(error) = run(state, &mut service, effects) {
            log::warn!("Online start preparation failed: {error:#}");
            service.set_start_preparation(None);
            let effects = vec![Effect::FailStart(tr("VERA:SettingsNotAgreed"))];
            applied(run(state, &mut service, effects));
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
                None => poll_relay(
                    &mut state.match_state,
                    state.platform.network_build_version(),
                    &mut service,
                )
                .and_then(|effects| run(state, &mut service, effects))
                .map_err(|error| ("VERA:RelayConnectionFailed", error)),
            };
            if let Err((line, error)) = admission {
                let effect = if service.watching().is_some() {
                    log::warn!("Could not watch the match: {error:#}");
                    Effect::FailWatch("VERA:RelayConnectionFailed")
                } else {
                    log::warn!("Online relay admission failed ({line}): {error:#}");
                    let effect = abandon_admission(
                        state.frontend.network_setup_protocol.as_ref(),
                        &mut service,
                        line,
                        Instant::now(),
                    );
                    // The lobby can have begun the match without this game
                    // hearing of it: then the others are loading it.
                    crate::app::lan_service::leave_failed_start(
                        state.match_state.lan_service.as_mut(),
                        &state.match_state.session,
                    );
                    cancel_pending(&mut state.frontend, &mut state.match_state, &mut service);
                    effect
                };
                applied(run(state, &mut service, vec![effect]));
            }
        }
        applied(run(state, &mut service, vec![Effect::PollMaps]));
        let watch = poll_watch(
            state.frontend.wol.as_ref(),
            state.config.game_config(),
            &mut state.match_state,
            &mut state.process_assets,
            &mut service,
        )
        .and_then(|effects| run(state, &mut service, effects));
        if let Err(error) = watch {
            log::warn!("Could not watch the match: {error:#}");
            applied(run(
                state,
                &mut service,
                vec![Effect::FailWatch("VERA:WatchCouldNotStart")],
            ));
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
            // Nobody answers a box in a closed or an invisible test window.
            let reading = state.frontend.main_menu.shell_message_box().is_some()
                && !state.exit.saying_goodbye()
                && !crate::app::App::invisible_spawn_window(
                    &state.platform,
                    &state.external_launch,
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
                reading,
                &mut service,
            );
        }
        show_problem_line(
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &state.platform.window,
            &state.match_state,
            &state.renderer,
        );
    }
    let kicked_notice = service.take_watch_kicked_notice();
    put_service(&mut state.frontend, service);
    if let Some((_key, line)) = kicked_notice {
        if !crate::app::loading::pump::cancel_network_loading(state, &line, None) {
            crate::app::shell_wol::hold_problem_line(state.frontend.wol.as_mut(), line);
            crate::app::App::return_disconnected_to_main_menu(state);
        }
    }
    Some(Instant::now() + POLL_INTERVAL)
}

/// Effects that refuse nothing: only a setup event or a failed step ends
/// them early, and these carry neither.
fn applied(result: anyhow::Result<()>) {
    if let Err(error) = result {
        log::warn!("Online lobby step stopped: {error:#}");
    }
}

/// A request that binds a new room, watch or sign-in attempt.
fn admits_visit(request: &WolServiceRequest) -> bool {
    matches!(
        request,
        WolServiceRequest::JoinChannel { .. }
            | WolServiceRequest::CreateChannel { .. }
            | WolServiceRequest::Watch { .. }
            | WolServiceRequest::Connect { .. }
            | WolServiceRequest::VisitLobby
    )
}

fn suppresses_setup_requests(service: &LiveService) -> bool {
    service.watching().is_some()
        || service.spawned_watch().is_some()
        || service.was_spawned_watch()
}

/// The room setup's requests this poll sends to the lobby.
fn setup_requests(
    protocol: Option<&mut NetworkSetupProtocol>,
    session_mode: SessionMode,
    service: &LiveService,
) -> Vec<NetworkSetupRequest> {
    let Some(protocol) = protocol else {
        return Vec::new();
    };
    if suppresses_setup_requests(service) {
        // A watcher's setup is no room's: it tells the lobby nothing.
        protocol.take_service_requests();
        return Vec::new();
    }
    if session_mode != SessionMode::Wol {
        return Vec::new();
    }
    let requests = if service.giving_up_start() {
        protocol.take_leave_request()
    } else {
        protocol.take_service_requests()
    };
    let prepares_start = requests
        .iter()
        .any(|request| matches!(request, NetworkSetupRequest::StartGame { .. }));
    let publishes_options = requests.iter().any(|request| {
        matches!(
            request,
            NetworkSetupRequest::PublishOptions | NetworkSetupRequest::PublishRoster
        )
    });
    requests
        .into_iter()
        .filter(|request| {
            // Start publishes one immutable final snapshot. Sending both
            // native roster/options observations separately would create
            // an agreement revision between publication and StartGame.
            let published_by_start = prepares_start
                && matches!(
                    request,
                    NetworkSetupRequest::PublishOptions | NetworkSetupRequest::PublishRoster
                );
            // The options this batch publishes already carry the C0.
            let carried = (prepares_start || publishes_options)
                && matches!(request, NetworkSetupRequest::PublishCooperativeCampaign(_));
            !published_by_start && !carried
        })
        .collect()
}

/// The chat line for a setup request the lobby could not be sent.
fn refused_setup_text(strings: &Strings, error: &anyhow::Error) -> String {
    if let Some(svc::requests::MapTooSmall(capacity)) = error.downcast_ref() {
        crate::assets::csf_file::format_csf(
            &strings.label("TXT_SCENARIO_TOO_SMALL", "TXT_SCENARIO_TOO_SMALL"),
            &[crate::assets::csf_file::CsfArg::Int(i64::from(*capacity))],
        )
    } else {
        tr("VERA:OnlineRequestMismatch")
    }
}

/// A start whose relay admission failed ends with `line`. Where the room
/// outlives it, this game finishes the lobby match already formed for it,
/// which ends the start for everyone. If the lobby has begun the match, the
/// others hear it from this game itself
/// ([`crate::app::lan_service::leave_failed_start`]), and it leaves the room,
/// which stays closed until each of them has finished.
fn abandon_admission(
    protocol: Option<&NetworkSetupProtocol>,
    service: &mut LiveService,
    line: &str,
    now: Instant,
) -> Effect {
    let keeps_room = crate::app::shell_network_setup::start_keeps_room(protocol);
    let began = service.pending_began();
    if let Some(match_id) = service.pending_abort_match_id(keeps_room) {
        service.give_up_start(match_id, now);
    }
    if keeps_room && began {
        Effect::LeaveStart(tr(line))
    } else {
        Effect::FailStart(tr(line))
    }
}

pub(super) fn notice(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    window: &crate::app::state::PlatformWindow,
    match_state: &MatchState,
    renderer: &RendererState,
    text: &str,
) {
    let session_mode = match_state.session_mode();
    let mut targets = frontend.chat_targets();
    crate::app::shell_lan::append_chat(
        renderer,
        &mut targets,
        dialogs,
        shell_layout,
        &match_state.session,
        session_mode,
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
    window: &crate::app::state::PlatformWindow,
    match_state: &MatchState,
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
            window,
            match_state,
            renderer,
            &text,
        );
    }
}

/// The start failed: a launch has nothing to return to; a setup keeps its
/// screen and hears why in its chat, a room even once its players' connections
/// were being checked; a Quick Match then leaves ([`leave_start`]).
fn failed_start(
    wol: &mut Option<WolVisit>,
    protocol: &mut Option<NetworkSetupProtocol>,
    session: &mut MatchSession,
    text: String,
) -> Vec<Effect> {
    use crate::app::shell_network_setup::{start_keeps_room, undo_start, verify};
    if crate::app::shell_wol::spawned_visit(wol.as_ref()) {
        // No room or setup to return to: the launch itself failed.
        return vec![Effect::FailExternalLaunch(text)];
    }
    let stays = start_keeps_room(protocol.as_ref()) || verify(protocol.as_ref()).is_none();
    if stays && let Some(protocol) = protocol.as_mut() {
        undo_start(protocol, session);
        return vec![Effect::Notice(text)];
    }
    leave_start(wol, protocol.as_ref(), text)
}

/// The original game's abort: it leaves the room, and the setup's chat with
/// it (`start_aborted`), so the reason waits for the chat the player lands in.
fn leave_start(
    wol: &mut Option<WolVisit>,
    protocol: Option<&NetworkSetupProtocol>,
    text: String,
) -> Vec<Effect> {
    let verifying = crate::app::shell_network_setup::verify(protocol).is_some();
    crate::app::shell_wol::hold_problem_line(wol.as_mut(), text);
    vec![if verifying {
        Effect::SetupIgnored(NetworkSetupEvent::Negotiated { result: 1 })
    } else {
        Effect::StartAborted
    }]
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

/// The answer to a request that needs no lobby; none for any other.
fn local_answer(request: &WolServiceRequest) -> Option<Vec<WolServiceEvent>> {
    match request {
        WolServiceRequest::EnsureApi => Some(vec![WolServiceEvent::Api(WolApiStatus::Available)]),
        WolServiceRequest::FetchServers { .. } => Some(vec![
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
            WolServiceEvent::NetStatus(crate::app::shell_wol::SERVER_STATUS_READY),
        ]),
        _ => None,
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn setup_requests_stay_suppressed_after_kicked_spawned_watcher_clears_watch() {
        let (mut service, _input, _output) = LiveService::test_detached();
        assert!(!suppresses_setup_requests(&service));

        service.configure_spawned(
            false,
            crate::app::shell_wol::live_service::RELAY_TIMEOUT,
            "11111111-1111-1111-1111-111111111111".into(),
            true,
            true,
            "m-watch",
        );
        assert!(suppresses_setup_requests(&service));

        service.clear_watching();
        assert_eq!(service.spawned_watch(), None);
        assert!(suppresses_setup_requests(&service));
    }
}
