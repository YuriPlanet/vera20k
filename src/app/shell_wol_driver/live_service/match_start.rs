//! Starting a lobby match: the timed and restored starts, watching another
//! player's match, relay admission, spawned match processes and the relay poll
//! (`Layer::Entry`).

use super::{end_room, put_service};
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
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
    DecodedRelayGrant, LiveService, PendingStart, WatchStart, http, wire,
};
use crate::app::shell_wol::{WolVisit, lobby};
use crate::app::strings::Strings;
use crate::app::{AppState, PlatformState};
use crate::ui::shell::controller::DialogController;
use crate::util::config::GameConfig;
use crate::util::time::Instant;
use anyhow::{Result, anyhow, ensure};
use serde_json::json;
use std::net::SocketAddrV4;

/// The agreed timing is known and the current grant is fresh: leave the online
/// barriers for the loading that follows `Negotiated`.
pub(super) fn enter_timed_start(
    state: &mut AppState,
    service: &mut LiveService,
    match_id: String,
    pings: &[i32],
) -> Result<()> {
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32;
    service.relay_granted(now_ms);
    if service.spawned_watch().is_some() {
        // A launcher's watch ticket may have spent most of its life waiting
        // for the relay to let it in: renew it at once.
        service.set_relay_renewal_due(Some(now_ms));
    }
    // A new match: no earlier one's result may stand for it.
    state.external_launch.clear_result();
    crate::app::lan_service::apply_online_timing(
        state.match_state.lan_service.as_mut(),
        &mut state.match_state.session,
        pings,
    )?;
    let count = state
        .match_state
        .session
        .network_setup()
        .ok_or_else(|| anyhow!("missing setup"))?
        .humans
        .len();
    for node in 1..count {
        crate::app::shell_network_setup::service_event(
            state,
            NetworkSetupEvent::PeerConnected { node },
        )?;
    }
    crate::app::shell_network_setup::service_event(
        state,
        NetworkSetupEvent::Negotiated { result: 0 },
    )?;
    // A watched match is no match of this player's: nothing finishes it.
    if service.watching().is_none() && service.spawned_watch().is_none() {
        service.hold_match(Some(match_id));
    }
    service.set_pending(None);
    Ok(())
}

pub(super) fn begin_start(
    state: &mut AppState,
    service: &mut LiveService,
    start: wire::Start,
) -> Result<()> {
    ensure!(
        !state.match_state.session.host()
            || service
                .start_preparation()
                .is_some_and(|request| request.submitted_request.is_some()),
        "host start was not submitted for this preparation"
    );
    ensure!(
        start.official_ruleset.is_some()
            && start.official_ruleset.as_ref() == state.match_state.session.official_ruleset()
            && state.match_state.session.verified_room_inis().is_some(),
        StartDataMismatch("official online rules differ")
    );
    let agreement = local_agreement(
        &state.frontend.multiplayer_shell_runtime,
        state.config.game_config(),
        &state.match_state.session,
        &mut state.process_assets,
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
    let current_room =
        lobby::current_channel(state.frontend.wol.as_ref()).map(|channel| channel.name);
    ensure!(
        local_map_status(
            &state.match_state.session,
            current_room.as_deref(),
            service,
        ) == 1,
        StartDataMismatch("local map differs")
    );
    let names = start
        .users
        .iter()
        .map(|user| user.name.clone())
        .collect::<Vec<_>>();
    state
        .match_state
        .session
        .canonicalize_online_roster(&names)?;
    let launch = state
        .match_state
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
        (local.flags & 1 != 0) == state.match_state.session.host(),
        "host identity differs"
    );
    for (index, user) in start.users.iter().enumerate() {
        ensure!(
            launch.humans[index].name.eq_ignore_ascii_case(&user.name),
            "setup source order differs"
        );
    }
    let grant = decode_relay_grant(&start.relay, &start.match_id, service.player_id())?;
    admit_relay_start(
        state,
        service,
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
    maps: &Maps,
    game_config: Option<&GameConfig>,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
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
        frontend,
        shell_layout,
        match_state,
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
        campaign_room::report_local_files(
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
pub(super) fn poll_watch(state: &mut AppState, service: &mut LiveService) -> Result<()> {
    if service.pending().is_some()
        || service
            .watching()
            .is_none_or(|watching| watching.start.is_none())
    {
        return Ok(());
    }
    ensure!(!service.maps().failed(), "the match's map did not arrive");
    let current_room =
        lobby::current_channel(state.frontend.wol.as_ref()).map(|channel| channel.name);
    if local_map_status(
        &state.match_state.session,
        current_room.as_deref(),
        service,
    ) != 1
    {
        return Ok(());
    }
    let watching = service.watching_mut().expect("checked watch");
    let start = watching.start.take().expect("checked start");
    let match_id = watching.match_id.clone();
    let agreement = crate::app::shell_network_setup::agreement::local(
        service.build_version(),
        state.config.game_config(),
        &state.match_state.session,
        &mut state.process_assets,
    )?;
    ensure!(
        agreement.version == start.version && agreement.rules_digest == start.rules_digest,
        "this game's version or rules differ from the match's"
    );
    admit_relay_start(
        state,
        service,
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
    state.match_state.session.set_wol_start(start.terms);
    Ok(())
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
    lobby::watch_failed(frontend, dialogs, strings, key);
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
        crate::app::shell_network_setup::abandon_for_wol_runner(
            shell_art,
            frontend,
            shell_layout,
            maps,
            match_state,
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
    address: SocketAddrV4,
    /// A spawn launch's `[Relay] GatewayUrl`; the built-in lobby uses the compiled one.
    gateway: Option<String>,
    grant: DecodedRelayGrant,
    /// A spawn launch returning to a match under way: its agreed timing.
    resume_pings: Option<Vec<i32>>,
}

/// The state right after `game_started`: the authenticated relay socket,
/// the bound roster and seed, and the start handshake's verify. Relay
/// admission, the latency barrier and `timing_confirmed` follow in
/// [`poll_relay`] and `events::apply_event`.
fn admit_relay_start(
    state: &mut AppState,
    service: &mut LiveService,
    start: RelayStart,
) -> Result<()> {
    let transport = build_relay_transport(
        start.address,
        start.gateway,
        start.grant,
        start.users.len(),
    )?;
    let names: Vec<_> = start.users.iter().map(|(name, _)| name.clone()).collect();
    bind_relay_roster(&mut state.match_state.session, &names, start.seed)?;
    // Unknown startup latency uses the native sentinel while the verify dialog
    // is open. Real peer ACK measurements replace it before Negotiated.
    let pings = vec![-1; start.users.len()];
    crate::app::shell_network_setup::service_event(
        state,
        NetworkSetupEvent::GameStarted {
            users: start
                .users
                .into_iter()
                .map(|(name, flags)| crate::app::shell_network_setup::WolStartUser { name, flags })
                .collect(),
            pings,
        },
    )?;
    crate::app::shell_network_setup::service_event(
        state,
        NetworkSetupEvent::VerifyStarted { pairs: true },
    )?;
    let relay_timeout = service.relay_timeout();
    service.set_pending(Some(PendingStart {
        match_id: start.match_id,
        host_name: start.host_name,
        transport: Some(transport),
        deadline: Instant::now() + relay_timeout,
        relay_acknowledged: false,
        relay_reported: false,
        probes_started: false,
        latencies_reported: false,
        resume_pings: start.resume_pings,
        report: None,
    }));
    Ok(())
}

/// Enter the match an external launcher formed (docs/en/spawn.md): the online
/// visit and setup the lobby path holds right after `game_started`, with the
/// launcher's session, grant and seed. Everything after it is the lobby's.
/// A room's launch (`[Relay] Room`) plays its official rules first, and
/// `expected` holds its `ExpectedRulesDigest` to them.
pub(crate) fn begin_spawned_match(
    state: &mut AppState,
    launch: crate::skirmish_launch::SkirmishLaunchSession,
    relay: crate::app::frontend::cncnet_spawn::RelaySpawn,
    seed: u32,
    expected: &crate::app::frontend::cncnet_spawn::SpawnExpectations,
) -> Result<()> {
    let users: Vec<_> = launch
        .humans
        .iter()
        .enumerate()
        .map(|(source, human)| (human.name.clone(), u32::from(source == 0)))
        .collect();
    let host_name = users[0].0.clone();
    crate::app::shell_network_setup::install_external_setup(
        state.config.game_config(),
        &mut state.frontend,
        &state.shell_layout,
        &mut state.match_state,
        &state.process_assets,
        launch,
        crate::app::match_runtime::session::NetworkReturnContext::Wol,
        relay.room.as_ref().and_then(|room| room.map_name()),
    )?;
    let build_version = state.platform.network_build_version().to_owned();
    // Refused before the lobby hears from this game, as a launch file is.
    let wol_terms = relay.room.as_ref().map(|room| room.wol_start.clone());
    if let Some(room) = &relay.room {
        state.match_state.session.set_network_room(
            crate::app::match_runtime::session::NetworkRoom {
                tournament: room.wol_start.tournament != 0,
                clan: false,
            },
        );
        play_room_rules(
            &build_version,
            state.config.game_config(),
            &mut state.match_state.session,
            &mut state.process_assets,
            room,
            expected,
        )?;
    }
    let mut service = LiveService::open(Some(&relay.service_url), build_version)?;
    service.configure_spawned(
        relay.back_to_room,
        relay.admission_timeout,
        relay.player_id,
        relay.watch,
        &relay.match_id,
    );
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
        watch: relay.watch,
    })?;
    state.frontend.wol = Some(WolVisit::open_spawned_online());
    let admitted = admit_relay_start(
        state,
        &mut service,
        RelayStart {
            match_id: relay.match_id,
            host_name,
            users,
            seed,
            address: relay.address,
            gateway: relay.gateway_url,
            grant: relay.grant,
            resume_pings,
        },
    );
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

/// `finish` with the result after a match, else `leave` for a failed
/// admission (or `finish` to abort a fresh pending custom-room start without
/// leaving); the process quits on its acknowledgement or the deadline.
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
    service: &mut LiveService,
) {
    let result = external_launch
        .result()
        .unwrap_or(crate::app::external_launch::ExternalMatchResult::Quit);
    let opponents_left = external_launch.progress().opponents_left;
    let Some(spawned) = frontend.wol.as_mut().and_then(|visit| visit.spawned_mut()) else {
        return;
    };
    let Some(deadline) = spawned.active_exit_deadline() else {
        return;
    };
    let now = Instant::now();
    if !spawned.mark_cleanup_begun() {
        begin_spawned_exit_cleanup(service, result, opponents_left, now);
    }
    if service.cleanup_settled() || now >= deadline {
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

/// A returning player and a spectator have the match's timing already. The
/// spectator stays in the watch wait until its local start really succeeded.
fn enter_restored_start(
    state: &mut AppState,
    service: &mut LiveService,
    match_id: String,
    pings: &[i32],
) -> Result<()> {
    crate::app::lan_service::mark_online_restore(state.match_state.lan_service.as_mut())?;
    let start = enter_timed_start(state, service, match_id, pings);
    if service.watching().is_none() {
        return start;
    }
    match start {
        Ok(()) => {
            lobby::watch_admitted(
                &mut state.frontend,
                &mut state.dialogs,
                &mut state.match_state.session,
            );
        }
        Err(error) => {
            log::warn!("Could not start the watched match: {error:#}");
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
                "VERA:WatchCouldNotStart",
            );
        }
    }
    Ok(())
}

pub(super) fn poll_relay(state: &mut AppState, service: &mut LiveService) -> Result<()> {
    let mut commands = Vec::new();
    // The caller fails the start first once its deadline passes
    // (`LiveService::expired_admission`).
    let Some(pending) = service.pending_mut() else {
        return Ok(());
    };
    if let Some(transport) = pending.transport.as_mut() {
        let now = crate::app::match_runtime::frame_pacer::frame_bucket(
            crate::app::match_runtime::frame_pacer::wall_clock_ms(),
        );
        // Only the deadline fails admission. A receive error such as Windows'
        // 10054 (ICMP port unreachable while the relay restarts) or a passing
        // ENOBUFS/ENETUNREACH clears while the handshake keeps retrying.
        transport.service(now);
        if transport.relay_ready() {
            let transport = pending.transport.take().expect("ready pending relay");
            crate::app::lan_service::install_online_transport(
                &mut state.match_state.lan_service,
                state.match_state.live_network.as_ref(),
                &mut state.match_state.session,
                transport,
                &pending.host_name,
                state.platform.network_build_version().to_owned(),
            )?;
            pending.relay_acknowledged = true;
            let match_id = pending.match_id.clone();
            // A returning player, or a watcher: the match is under way.
            if let Some(pings) = pending.resume_pings.take() {
                return enter_restored_start(state, service, match_id, &pings);
            }
            commands.push(("relay_ready", json!({"match_id":match_id})));
        }
    }
    if pending.probes_started && !pending.latencies_reported {
        if let Some(pings) = crate::app::lan_service::online_peer_round_trips(
            state.match_state.lan_service.as_ref(),
        ) {
            let pings: Vec<_> = pings
                .into_iter()
                .map(|(source_index, round_trip_ms)| {
                    json!({"source_index":source_index,"round_trip_ms":round_trip_ms})
                })
                .collect();
            let match_id = pending.match_id.clone();
            pending.latencies_reported = true;
            commands.push(("latency_ready", json!({"match_id":match_id,"pings":pings})));
        }
    }
    for (operation, payload) in commands {
        service.send_report(operation, payload, Instant::now());
    }
    service.poll_report(Instant::now());
    Ok(())
}
