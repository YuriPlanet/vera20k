//! Starting a lobby match: the timed and restored starts, watching another
//! player's match, relay admission, spawned match processes and the relay poll
//! (`Layer::Entry`).

use super::{Effect, end_room, put_service, run};
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::external_launch::ExternalLaunch;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::{MatchSession, WolStartTerms};
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_network_setup::NetworkSetupEvent;
use crate::app::shell_network_setup::campaign_room;
use crate::app::shell_wol::live_service::match_start::{
    StartDataMismatch, begin_spawned_exit_cleanup, bind_relay_roster, build_relay_transport,
    followed_user, play_room_rules,
};
use crate::app::shell_wol::live_service::requests::{local_agreement, local_map_status};
use crate::app::shell_wol::live_service::responses::{decode_relay_grant, decode_watch_grant};
use crate::app::shell_wol::live_service::{
    DecodedRelayGrant, EXIT_CLEANUP_TIMEOUT, LiveService, PendingRelayAck, SpawnedVisit,
    WatchStart, http, wire,
};
use crate::app::shell_wol::{WolVisit, lobby};
use crate::app::strings::Strings;
use crate::app::{AppState, PlatformState};
use crate::net::udp::LanUdpTransport;
use crate::ui::shell::controller::DialogController;
use crate::util::config::GameConfig;
use crate::util::time::Instant;
use anyhow::{Result, anyhow, ensure};
use serde_json::json;
use std::net::SocketAddr;
use std::time::Duration;

/// The steps of a match start that read what the setup events before them
/// changed.
pub(super) enum Step {
    /// The agreed timing is known ([`timed_start`]).
    Timed { match_id: String, pings: Vec<i32> },
    /// A returning player's or a spectator's start, with the match's timing.
    Restored { match_id: String, pings: Vec<i32> },
    /// The timed start's setup events were admitted ([`held`]).
    Held(String),
    /// The start handshake's verify is open: the relay admission waits.
    Pending {
        match_id: String,
        host_name: String,
        transport: LanUdpTransport,
        resume_pings: Option<Vec<i32>>,
    },
    /// The match's own terms, once its relay start is admitted.
    WolStart(WolStartTerms),
}

/// The route: a match start's steps, applied with the owners they read.
pub(super) fn route(
    state: &mut AppState,
    service: &mut LiveService,
    step: Step,
) -> Result<Vec<Effect>> {
    Ok(match step {
        Step::Timed { match_id, pings } => timed_start(
            &mut state.external_launch,
            &mut state.match_state,
            service,
            match_id,
            &pings,
        )?,
        // A spectator stays in the watch wait until its local start really
        // succeeded.
        Step::Restored { match_id, pings } => {
            let start = timed_start(
                &mut state.external_launch,
                &mut state.match_state,
                service,
                match_id,
                &pings,
            )
            .and_then(|effects| run(state, service, effects));
            if service.watching().is_none() {
                start?;
                return Ok(Vec::new());
            }
            match start {
                Ok(()) => {
                    lobby::watch_admitted(
                        state.frontend.wol.as_mut(),
                        &mut state.dialogs,
                        &mut state.match_state.session,
                    );
                    Vec::new()
                }
                Err(error) => {
                    log::warn!("Could not start the watched match: {error:#}");
                    vec![Effect::FailWatch("VERA:WatchCouldNotStart")]
                }
            }
        }
        Step::Held(match_id) => {
            held(state.frontend.wol.as_mut(), service, match_id);
            Vec::new()
        }
        Step::Pending {
            match_id,
            host_name,
            transport,
            resume_pings,
        } => {
            service.begin_pending_start(
                match_id,
                host_name,
                transport,
                resume_pings,
                Instant::now(),
            );
            Vec::new()
        }
        Step::WolStart(terms) => {
            state.match_state.session.set_wol_start(terms);
            Vec::new()
        }
    })
}

/// The agreed timing is known and the current grant is fresh: leave the online
/// barriers for the loading that follows `Negotiated`.
fn timed_start(
    external_launch: &mut ExternalLaunch,
    match_state: &mut MatchState,
    service: &mut LiveService,
    match_id: String,
    pings: &[i32],
) -> Result<Vec<Effect>> {
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32;
    service.relay_granted(now_ms);
    if service.spawned_watch().is_some() {
        // A launcher's watch ticket may have spent most of its life waiting
        // for the relay to let it in: renew it at once.
        service.set_relay_renewal_due(Some(now_ms));
    }
    // A new match: no earlier one's result may stand for it.
    external_launch.clear_result();
    crate::app::lan_service::apply_online_timing(
        match_state.lan_service.as_mut(),
        &mut match_state.session,
        pings,
    )?;
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    if external_launch.confirm_rejoin(&match_id, pings)
        && match_state
            .session
            .network_setup()
            .is_some_and(|launch| launch.options.computer_takeover)
    {
        match_state
            .session
            .set_way_back(crate::app::match_runtime::session::WayBack::Offered);
    }
    let count = match_state
        .session
        .network_setup()
        .ok_or_else(|| anyhow!("missing setup"))?
        .humans
        .len();
    let mut effects: Vec<_> = (1..count)
        .map(|node| Effect::Setup(NetworkSetupEvent::PeerConnected { node }))
        .collect();
    effects.push(Effect::Setup(NetworkSetupEvent::Negotiated { result: 0 }));
    effects.push(Effect::Start(Step::Held(match_id)));
    Ok(effects)
}

/// The timed start's barriers are left: a watched match is no match of this
/// player's, so nothing finishes it.
fn held(wol: Option<&mut WolVisit>, service: &mut LiveService, match_id: String) {
    if service.watching().is_none()
        && service.spawned_watch().is_none()
        && !service.was_spawned_watch()
    {
        service.hold_match(Some(match_id));
        // Its loading may have failed already.
        if let Some(report) = wol.and_then(WolVisit::take_start_report) {
            service.keep_network_report(report);
        }
        // A launched game never signs in itself, which is when any other
        // tells of these.
        if service.spawned() {
            service.tell_exits(crate::util::match_exit::left_behind(service.lobby()));
        }
    }
    let _ = service.take_pending();
}

pub(super) fn begin_start(
    frontend: &FrontendState,
    game_config: Option<&GameConfig>,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    service: &mut LiveService,
    start: wire::Start,
) -> Result<Vec<Effect>> {
    ensure!(
        !match_state.session.host()
            || service
                .start_preparation()
                .is_some_and(|request| request.submitted_request.is_some()),
        "host start was not submitted for this preparation"
    );
    ensure!(
        start.official_ruleset.is_some()
            && start.official_ruleset.as_ref() == match_state.session.official_ruleset()
            && match_state.session.verified_room_inis().is_some(),
        StartDataMismatch("official online rules differ")
    );
    let agreement = local_agreement(
        &frontend.multiplayer_shell_runtime,
        game_config,
        &match_state.session,
        process_assets,
        service.build_version(),
        service.revision(),
    )?;
    ensure!(
        agreement["version"].as_str() == Some(&start.version),
        StartDataMismatch("client version differs")
    );
    ensure!(
        agreement["rules_digest"].as_str() == Some(&start.rules_digest),
        StartDataMismatch("rules differ")
    );
    let current_room = lobby::current_channel(frontend.wol.as_ref()).map(|channel| channel.name);
    ensure!(
        local_map_status(&match_state.session, current_room.as_deref(), service) == 1,
        StartDataMismatch("local map differs")
    );
    let names = start
        .users
        .iter()
        .map(|user| user.name.clone())
        .collect::<Vec<_>>();
    match_state.session.canonicalize_online_roster(&names)?;
    let launch = match_state
        .session
        .network_setup()
        .ok_or_else(|| anyhow!("no setup"))?;
    ensure!(
        start.users.len() == launch.humans.len(),
        "membership differs"
    );
    for (index, user) in start.users.iter().enumerate() {
        ensure!(
            usize::from(user.source_index) == index,
            "noncanonical source index"
        );
        ensure!(
            service.member_id(&user.name.to_ascii_lowercase()) == Some(&user.player_id),
            "unknown player identity"
        );
    }
    let hosts: Vec<_> = start
        .users
        .iter()
        .filter(|user| user.flags & 1 != 0)
        .collect();
    ensure!(hosts.len() == 1, "start requires one admitted host");
    let host_name = hosts[0].name.clone();
    let local = start
        .users
        .iter()
        .find(|user| user.player_id == service.player_id())
        .ok_or_else(|| anyhow!("local user absent"))?;
    ensure!(
        local.source_index == start.relay.source_index,
        "relay grant belongs to another player"
    );
    ensure!(
        launch.local_player_index == usize::from(local.source_index),
        "setup source order differs"
    );
    ensure!(
        (local.flags & 1 != 0) == match_state.session.host(),
        "host identity differs"
    );
    for (index, user) in start.users.iter().enumerate() {
        ensure!(
            launch.humans[index].name.eq_ignore_ascii_case(&user.name),
            "setup source order differs"
        );
    }
    let grant = decode_relay_grant(&start.relay, &start.match_id, service.player_id())?;
    admit_relay(
        &mut match_state.session,
        RelayStart {
            match_id: start.match_id,
            host_name,
            users: start
                .users
                .into_iter()
                .map(|user| (user.name, user.flags))
                .collect(),
            seed: start.seed,
            address: start.relay.address,
            gateway: None,
            grant,
            resume_pings: None,
        },
    )
}

/// The lobby's `watch_started` (docs/en/lobby-protocol.md "Watching"): this
/// game sets up the start every player's game set up, standing in the seat
/// [`followed_user`] picks. The match's map then arrives as a guest's would,
/// and [`poll_watch`] asks the relay to let this game in.
pub(super) fn prepare_watch(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    game_config: Option<&GameConfig>,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    started: wire::WatchStarted,
) -> Result<WatchStart> {
    let grant = decode_watch_grant(&started.relay, &started.match_id)?;
    for (index, user) in started.users.iter().enumerate() {
        ensure!(
            usize::from(user.source_index) == index,
            "noncanonical source index"
        );
    }
    let hosts: Vec<_> = started
        .users
        .iter()
        .filter(|user| user.flags & 1 != 0)
        .collect();
    ensure!(hosts.len() == 1, "start requires one admitted host");
    let host_name = hosts[0].name.clone();
    let followed = followed_user(&started.users, &started.options.launch.humans)
        .ok_or_else(|| anyhow!("the match has no player to follow"))?
        .to_owned();
    let names: Vec<_> = started.users.iter().map(|user| user.name.clone()).collect();
    let room = started.options.campaign.clone();
    if let Some(room) = &room {
        campaign_room::verify_current(game_config, process_assets, room)?;
    }
    let options = started.options.into_options(&followed)?;
    let speed = options.launch.options.game_speed;
    crate::app::shell_network_setup::install_watch_setup(
        frontend.wol.as_ref(),
        &mut frontend.network_setup_protocol,
        shell_layout,
        &mut match_state.session,
        options,
        crate::app::match_runtime::session::NetworkRoom {
            tournament: started.tournament != 0,
            clan: false,
        },
    )?;
    match_state
        .session
        .select_official_ruleset(started.official_ruleset)?;
    match_state.session.canonicalize_online_roster(&names)?;
    if let Some(room) = room {
        match_state
            .session
            .accept_campaign_room(Some(room), speed)?;
        let route = frontend.chrome.shell_route();
        let session_mode = match_state.session_mode();
        campaign_room::report_local_files(
            renderer,
            route,
            &mut frontend.multiplayer_setup,
            &mut frontend.network_setup_protocol,
            &mut frontend.wol,
            dialogs,
            shell_layout,
            &mut match_state.session,
            session_mode,
            strings,
            true,
        )?;
    }
    Ok(WatchStart {
        version: started.version,
        rules_digest: started.rules_digest,
        host_name,
        users: started
            .users
            .into_iter()
            .map(|user| (user.name, user.flags))
            .collect(),
        seed: started.seed,
        address: started.relay.address,
        grant,
        pings: started.pings,
        // The lobby lists no clan room, whose start splits its
        // players by squad.
        terms: crate::app::match_runtime::session::WolStartTerms {
            tournament: started.tournament,
            squad_lists: Default::default(),
            quick_coop: started.quick_coop,
        },
    })
}

/// A watch whose map is here asks its relay to let this game in, as a
/// returning player's game does, with the timing every player's game agreed.
pub(super) fn poll_watch(
    wol: Option<&WolVisit>,
    game_config: Option<&GameConfig>,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    service: &mut LiveService,
) -> Result<Vec<Effect>> {
    if service.pending().is_some()
        || service
            .watching()
            .is_none_or(|watching| watching.start.is_none())
    {
        return Ok(Vec::new());
    }
    ensure!(!service.maps().failed(), "the match's map did not arrive");
    let current_room = lobby::current_channel(wol).map(|channel| channel.name);
    if local_map_status(&match_state.session, current_room.as_deref(), service) != 1 {
        return Ok(Vec::new());
    }
    let watching = service.watching_mut().expect("checked watch");
    let start = watching.start.take().expect("checked start");
    let match_id = watching.match_id.clone();
    let agreement = crate::app::shell_network_setup::agreement::local(
        service.build_version(),
        game_config,
        &match_state.session,
        process_assets,
    )?;
    ensure!(
        agreement.version == start.version && agreement.rules_digest == start.rules_digest,
        "this game's version or rules differ from the match's"
    );
    let mut effects = admit_relay(
        &mut match_state.session,
        RelayStart {
            match_id,
            host_name: start.host_name,
            users: start.users,
            seed: start.seed,
            address: start.address,
            gateway: None,
            grant: start.grant,
            resume_pings: Some(start.pings),
        },
    )?;
    // The match's own terms, not those of the lobby this game is in.
    effects.push(Effect::Start(Step::WolStart(start.terms)));
    Ok(effects)
}

/// A watch that could not begin: the lobby frees its place, the setup and
/// any relay route close, and the lobby says why.
pub(super) fn fail_watch(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    strings: &Strings,
    service: &mut LiveService,
    key: &str,
) {
    cancel_watch_start(
        shell_art,
        frontend,
        shell_layout,
        maps,
        window,
        match_state,
        service,
    );
    lobby::watch_failed(frontend.wol.as_mut(), dialogs, strings, key);
}

pub(super) fn cancel_watch_start(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    service: &mut LiveService,
) {
    service.stop_watching();
    end_room(frontend, window, match_state, service);
    if match_state.session.network_setup().is_some() || frontend.network_setup_protocol.is_some() {
        let session_mode = match_state.session_mode();
        crate::app::shell_network_setup::abandon_for_wol_runner(
            shell_art,
            frontend.wol.as_ref(),
            &mut frontend.multiplayer_shell_runtime,
            &mut frontend.multiplayer_setup,
            &mut frontend.network_setup_protocol,
            &mut frontend.skirmish_shell_state,
            shell_layout,
            maps,
            &mut match_state.lan_service,
            &mut match_state.session,
            session_mode,
        );
    }
}

/// One admitted relay start, from the lobby's `game_started` or an external
/// launch's `[Relay]` section: identity checks are the caller's.
struct RelayStart {
    match_id: String,
    host_name: String,
    /// Canonical source order: name and lobby flags (bit 0 room owner).
    users: Vec<(String, u32)>,
    seed: u32,
    address: SocketAddr,
    /// A spawn launch's `[Relay] GatewayUrl`; the built-in lobby uses the compiled one.
    gateway: Option<String>,
    grant: DecodedRelayGrant,
    /// A spawn launch returning to a match under way: its agreed timing.
    resume_pings: Option<Vec<i32>>,
}

/// The state right after `game_started`: the authenticated relay socket,
/// the bound roster and seed, and the start handshake's verify. Relay
/// admission, the latency barrier and `timing_confirmed` follow in
/// [`poll_relay`] and `events::decide`.
fn admit_relay(session: &mut MatchSession, start: RelayStart) -> Result<Vec<Effect>> {
    let transport =
        build_relay_transport(start.address, start.gateway, start.grant, start.users.len())?;
    let names: Vec<_> = start.users.iter().map(|(name, _)| name.clone()).collect();
    bind_relay_roster(session, &names, start.seed)?;
    // Unknown startup latency uses the native sentinel while the verify dialog
    // is open. Real peer ACK measurements replace it before Negotiated.
    let pings = vec![-1; start.users.len()];
    Ok(vec![
        Effect::Setup(NetworkSetupEvent::GameStarted {
            users: start
                .users
                .into_iter()
                .map(|(name, flags)| crate::app::shell_network_setup::WolStartUser { name, flags })
                .collect(),
            pings,
        }),
        Effect::Setup(NetworkSetupEvent::VerifyStarted { pairs: true }),
        Effect::Start(Step::Pending {
            match_id: start.match_id,
            host_name: start.host_name,
            transport,
            resume_pings: start.resume_pings,
        }),
    ])
}

/// Enter the match an external launcher formed (docs/en/spawn.md): the online
/// visit and setup the lobby path holds right after `game_started`, with the
/// launcher's session, grant and seed. Everything after it is the lobby's.
/// A room's launch (`[Relay] Room`) plays its official rules first, and
/// `expected` holds its `ExpectedRulesDigest` to them.
pub(crate) fn begin_spawned_match(
    state: &mut AppState,
    launch: crate::skirmish_launch::SkirmishLaunchSession,
    relay: crate::app::frontend::spawn_ini::RelaySpawn,
    seed: u32,
    expected: &crate::app::frontend::spawn_ini::SpawnExpectations,
) -> Result<()> {
    let build_version = state.platform.network_build_version().to_owned();
    let (users, wol_terms) = install_spawned_setup(
        state.config.game_config(),
        &mut state.frontend,
        &state.shell_layout,
        &mut state.match_state,
        &mut state.process_assets,
        &build_version,
        launch,
        &relay,
        expected,
    )?;
    let (mut service, start) = open_spawned_service(build_version, relay, users, seed)?;
    state.frontend.wol = Some(WolVisit::open_spawned_online());
    let admitted = admit_relay(&mut state.match_state.session, start)
        .and_then(|effects| run(state, &mut service, effects));
    if admitted.is_ok()
        && let Some(terms) = wol_terms
    {
        // The room's own terms (e.g. Quick Match `tournament: 1`), not the
        // absent in-game lobby's default.
        state.match_state.session.set_wol_start(terms);
    }
    // Keep this visit's own worker even on failure: no lobby worker may
    // take its place while the process exits.
    put_service(&mut state.frontend, service);
    admitted
}

/// The launcher's setup, as the lobby path holds it right after
/// `game_started`: the humans in source order (the first hosts), and a
/// room's own terms.
fn install_spawned_setup(
    game_config: Option<&GameConfig>,
    frontend: &mut FrontendState,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    build_version: &str,
    launch: crate::skirmish_launch::SkirmishLaunchSession,
    relay: &crate::app::frontend::spawn_ini::RelaySpawn,
    expected: &crate::app::frontend::spawn_ini::SpawnExpectations,
) -> Result<(Vec<(String, u32)>, Option<WolStartTerms>)> {
    let users: Vec<_> = launch
        .humans
        .iter()
        .enumerate()
        .map(|(source, human)| (human.name.clone(), u32::from(source == 0)))
        .collect();
    crate::app::shell_network_setup::install_external_setup(
        game_config,
        frontend.wol.as_ref(),
        &mut frontend.network_setup_protocol,
        shell_layout,
        &mut match_state.session,
        process_assets,
        launch,
        crate::app::match_runtime::session::NetworkReturnContext::Wol,
        relay.room.as_ref().and_then(|room| room.map_name()),
    )?;
    // Refused before the lobby hears from this game, as a launch file is.
    let wol_terms = relay.room.as_ref().map(|room| room.wol_start.clone());
    if let Some(room) = &relay.room {
        match_state
            .session
            .set_network_room(crate::app::match_runtime::session::NetworkRoom {
                tournament: room.wol_start.tournament != 0,
                clan: false,
            });
        play_room_rules(
            build_version,
            game_config,
            &mut match_state.session,
            process_assets,
            room,
            expected,
        )?;
    }
    Ok((users, wol_terms))
}

/// The launcher's own lobby worker, which adopts its session, and the relay
/// start it formed.
fn open_spawned_service(
    build_version: String,
    relay: crate::app::frontend::spawn_ini::RelaySpawn,
    users: Vec<(String, u32)>,
    seed: u32,
) -> Result<(LiveService, RelayStart)> {
    let host_name = users[0].0.clone();
    let mut service = LiveService::open(Some(&relay.service_url), build_version)?;
    service.configure_spawned(
        relay.back_to_room,
        relay.admission_timeout,
        relay.player_id,
        relay.watch,
        relay.room.is_some(),
        &relay.match_id,
    );
    service.set_session_id(http::session_id(&relay.token));
    let (mut resume_pings, resume_cursor) = relay.resume.map_or((None, None), |resume| {
        (Some(resume.pings), Some(resume.cursor))
    });
    if relay.watch {
        resume_pings = Some(vec![0; users.len()]);
    }
    // The launcher's bearer replaces `/v1/sessions`; nothing else is opened.
    service.send_request(http::Request::AdoptSession {
        token: relay.token,
        cursor: relay.cursor,
        resume: resume_cursor.map(|cursor| (relay.match_id.clone(), cursor)),
        watch: relay.watch.then(|| relay.match_id.clone()),
    })?;
    let start = RelayStart {
        match_id: relay.match_id,
        host_name,
        users,
        seed,
        address: relay.address,
        gateway: relay.gateway_url,
        grant: relay.grant,
        resume_pings,
    };
    Ok((service, start))
}

/// Browser engine exit: retire the external launch's online visit through
/// the ordinary cleanup owner, so an unacknowledged `finish` still settles
/// before notifying the host and stopping the event loop.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(crate) fn discard_spawned_visit(frontend: &mut FrontendState) {
    if !crate::app::shell_wol::spawned_visit(frontend.wol.as_ref()) {
        return;
    }
    let Some(mut visit) = frontend.wol.take() else {
        return;
    };
    if let Some(service) = visit.take_live_service() {
        frontend.online_cleanup.retire(service, Instant::now());
    }
}

/// The end of a launched game: the lobby hears of it, then the process quits
/// ([`spawned_exit_due`]).
pub(super) fn poll_spawned_exit(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    external_launch: &crate::app::external_launch::ExternalLaunch,
    reading: bool,
    service: &mut LiveService,
) {
    let result = external_launch
        .result()
        .unwrap_or(crate::app::external_launch::ExternalMatchResult::Quit);
    let opponents_left = external_launch.progress().opponents_left;
    let Some(spawned) = frontend.wol.as_mut().and_then(|visit| visit.spawned_mut()) else {
        return;
    };
    if external_launch.place_kept() {
        service.leave_for_now();
    }
    let now = Instant::now();
    if spawned_exit_due(spawned, service, result, opponents_left, reading, now) {
        spawned.mark_quit();
        crate::app::App::start_quit_cascade(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
    }
}

/// How long a launched game waits for its player to answer the box that says
/// why it stopped loading.
const READING_TIME: Duration = Duration::from_secs(15);

/// `finish` with the result after a match, else `leave` for a failed
/// admission (or `finish` to abort a fresh pending custom-room start without
/// leaving). True on its acknowledgement or the deadline.
///
/// Both wait while the player is `reading` that box. A room opens again once
/// every player's game has finished, and a launcher cannot start its next
/// match while this game is open, so the game finishes only when it is about
/// to close. A player who looked away holds up the others for no longer than
/// [`READING_TIME`]. One who already waited at the start comes here after the
/// OK of the match's own box, which has no limit.
fn spawned_exit_due(
    spawned: &mut SpawnedVisit,
    service: &mut LiveService,
    result: crate::app::external_launch::ExternalMatchResult,
    opponents_left: bool,
    reading: bool,
    now: Instant,
) -> bool {
    let Some(deadline) = spawned.active_exit_deadline() else {
        return false;
    };
    // The deadline is the exit's beginning plus EXIT_CLEANUP_TIMEOUT.
    if reading && now + EXIT_CLEANUP_TIMEOUT < deadline + READING_TIME {
        return false;
    }
    if !spawned.mark_cleanup_begun() {
        begin_spawned_exit_cleanup(service, result, opponents_left, now);
    }
    service.cleanup_settled() && !service.sharing_replay(now) || now >= deadline
}

/// The relay admission's progress: the relay socket once it is ready, a
/// returning player's or a spectator's start (the match is under way), and the
/// reports the lobby waits for.
pub(super) fn poll_relay(
    match_state: &mut MatchState,
    build_version: &str,
    service: &mut LiveService,
) -> Result<Vec<Effect>> {
    let mut commands = Vec::new();
    // The caller fails the start first once its deadline passes
    // (`LiveService::expired_admission`).
    if service.pending().is_none() {
        return Ok(Vec::new());
    }
    let now_bucket = crate::app::match_runtime::frame_pacer::frame_bucket(
        crate::app::match_runtime::frame_pacer::wall_clock_ms(),
    );
    let departing =
        crate::app::lan_service::online_retirement_pending(match_state.lan_service.as_ref());
    if let Some((transport, host_name)) = service.take_ready_pending_relay(now_bucket, departing) {
        crate::app::lan_service::install_online_transport(
            &mut match_state.lan_service,
            match_state.live_network.as_ref(),
            &mut match_state.session,
            transport,
            &host_name,
            build_version.to_owned(),
        )?;
        // A returning player, or a watcher: the match is under way, and they
        // have its timing already.
        match service.acknowledge_pending_relay() {
            Some(PendingRelayAck::Resume { match_id, pings }) => {
                crate::app::lan_service::mark_online_restore(match_state.lan_service.as_mut())?;
                return Ok(vec![Effect::Start(Step::Restored { match_id, pings })]);
            }
            Some(PendingRelayAck::Ready { match_id }) => {
                commands.push(("relay_ready", json!({"match_id": match_id})));
            }
            None => {}
        }
    }
    if service.pending_awaiting_latencies()
        && let Some(pings) =
            crate::app::lan_service::online_peer_round_trips(match_state.lan_service.as_ref())
        && let Some(match_id) = service.mark_pending_latencies_reported()
    {
        let pings: Vec<_> = pings
            .into_iter()
            .map(|(source_index, round_trip_ms)| {
                json!({"source_index":source_index,"round_trip_ms":round_trip_ms})
            })
            .collect();
        commands.push(("latency_ready", json!({"match_id":match_id,"pings":pings})));
    }
    for (operation, payload) in commands {
        service.send_report(operation, payload, Instant::now());
    }
    service.poll_report(Instant::now());
    Ok(Vec::new())
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn held_never_claims_match_id_for_kicked_spawned_watcher() {
        let (mut service, _input, _output) = LiveService::test_detached();
        service.configure_spawned(
            false,
            crate::app::shell_wol::live_service::RELAY_TIMEOUT,
            "11111111-1111-1111-1111-111111111111".into(),
            true,
            true,
            "m-watch",
        );
        // Simulate same-tick `watch_kicked` clearing `spawned_watch` during admission.
        service.clear_watching();
        assert_eq!(service.spawned_watch(), None);
        assert!(service.was_spawned_watch());

        held(None, &mut service, "m-watch".into());
        assert_eq!(service.match_id(), None);
    }

    /// The room must not open again while this game is still open, or its
    /// launcher could not start the next match. So the lobby hears of a
    /// launched game's end once its player has read why it stopped loading,
    /// and the game closes then. A player who looked away holds up neither
    /// for long.
    #[test]
    fn a_launched_game_closes_once_its_player_has_read_why() {
        use crate::app::external_launch::ExternalMatchResult;
        use crate::app::shell_wol::live_service::RELAY_TIMEOUT;

        let start = Instant::now();
        let moment = Duration::from_millis(1);
        for (answered, acknowledged) in [(true, true), (false, true), (true, false)] {
            let end = start + if answered { moment } else { READING_TIME };
            let (mut service, input, _output) = LiveService::test_detached();
            let player = "11111111-1111-1111-1111-111111111111".into();
            service.configure_spawned(false, RELAY_TIMEOUT, player, false, true, "m");
            held(None, &mut service, "m".into());
            let mut spawned = SpawnedVisit::default();
            let due = |service: &mut LiveService, spawned: &mut SpawnedVisit, reading, now| {
                let result = ExternalMatchResult::Disconnected;
                let due = spawned_exit_due(spawned, service, result, false, reading, now);
                service.poll_cleanup(now);
                let told = input.try_iter().find_map(|request| match request {
                    http::Request::Command {
                        operation: "finish",
                        payload,
                        ..
                    } => Some(payload["result"].clone()),
                    _ => None,
                });
                (due, told)
            };
            let playing = due(&mut service, &mut spawned, false, start);
            assert_eq!(playing, (false, None));
            spawned.begin_exit(start);
            let reads = due(&mut service, &mut spawned, true, end - moment);
            assert_eq!(reads, (false, None));

            let told = due(&mut service, &mut spawned, !answered, end);
            assert_eq!(told, (false, Some(json!("disconnected"))));
            let closes = if acknowledged {
                let finish = service.finishing().expect("a finish").request_id;
                service.finish_completed(finish);
                end
            } else {
                start + EXIT_CLEANUP_TIMEOUT
            };
            assert!(due(&mut service, &mut spawned, !answered, closes).0);
        }
    }

    /// A launched game and Quick Match load inside the poll that has the
    /// service, before it holds the match. What fails there still goes with
    /// that match's `finish`, and with no other's.
    #[test]
    fn a_start_that_fails_in_the_poll_is_told_with_its_finish() {
        use crate::app::external_launch::ExternalMatchResult;
        use crate::app::match_runtime::network_quality::NetworkQualityReport;
        use crate::app::shell_wol::keep_network_report;

        let now = Instant::now();
        let failure = |launched: bool, watch: bool, polls: u32| {
            let mut visit = WolVisit::open_spawned_online();
            let (mut service, input, _output) = LiveService::test_detached();
            if launched {
                service.configure_spawned(
                    false,
                    crate::app::shell_wol::live_service::RELAY_TIMEOUT,
                    "11111111-1111-1111-1111-111111111111".into(),
                    watch,
                    true,
                    "m",
                );
            }
            visit.take_live_service();
            let report = NetworkQualityReport::of_failed_load("load_rules", false);
            keep_network_report(Some(&mut visit), &report);
            for _ in 1..polls {
                visit.set_live_service(service);
                service = visit.take_live_service().unwrap();
            }
            held(Some(&mut visit), &mut service, "m".into());
            if launched {
                begin_spawned_exit_cleanup(&mut service, ExternalMatchResult::Quit, false, now);
            } else {
                service.match_returned((None, None, None), now);
            }
            service.poll_cleanup(now);
            input.try_iter().find_map(|request| match request {
                http::Request::Command {
                    operation: "finish",
                    payload,
                    ..
                } => Some(payload["network_quality"]["outcome"]["failure"].clone()),
                _ => None,
            })
        };
        for launched in [true, false] {
            assert_eq!(failure(launched, false, 1), Some(json!("load_rules")));
            assert_eq!(failure(launched, false, 2), Some(json!(null)));
        }
        assert_eq!(failure(true, true, 1), None);
    }
}
