//! Entry-layer driver for [`super::network_match`]: posts HUD lines, chat
//! notices, shell problem lines and connection-wait dialog passes onto the
//! live client owners.

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::beacons::BeaconEffects;
use crate::app::match_runtime::network_match::{
    self, ConnectionDestroyed, ConnectionError, WaitPass, WaitTimeout,
};
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::net::live_commands::{LiveCommandSession, MatchSpeedChange, SpeedRefusal};
use crate::sim::command::Command;
use crate::sim::stand_in::PlayedBy;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::geom::RectPx;

/// Applies the client-side HUD, radar, and sound follow-ups emitted by one
/// received LAN packet (`lan_service::receive`), keeping `lan_service` free of
/// higher-layer message and presentation calls.
pub(crate) fn apply_lan_receive_effects(
    state: &mut crate::app::state::AppState,
    beacon: Option<BeaconEffects>,
    destroyed: Option<ConnectionDestroyed>,
) {
    if beacon.is_none() && destroyed.is_none() {
        return;
    }
    let mut sounds = UiSounds::default();
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    if let Some(effects) = beacon {
        state.match_state.apply_beacon_effects(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            rules_source,
            &state.shell_rules,
            &state.strings,
            &mut sounds,
            &state.settings,
            effects,
        );
    }
    if let Some(destroyed) = destroyed {
        post_connection_line(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.strings,
            &mut sounds,
            &state.settings,
            destroyed,
        );
    }
    crate::app::ui_sound::play_ui_sounds(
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

/// DestroyConnection's line (`0x005DA7A9..0x005DA83E`): the template with the
/// House's UI name, in its HouseType's `Color=` scheme (`[[House+0x34]+0xC0]`).
/// VERA: the computer may already play the House, which then shows as its own,
/// so the line names the player.
#[allow(clippy::too_many_arguments)]
pub(crate) fn post_connection_line(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    destroyed: ConnectionDestroyed,
) {
    let color = crate::app::input::messages::HouseLineColor::Country;
    let mut ctx = match_state.message_ctx(
        platform,
        renderer,
        diag,
        frontend,
        rules_source,
        shell_rules,
        settings,
    );
    let Some(player) = destroyed.player.or_else(|| {
        crate::app::match_protocol::house_ui::player_ui_name(
            ctx.sim_runtime,
            ctx.rules,
            strings,
            destroyed.owner,
        )
    }) else {
        return;
    };
    crate::app::input::messages::post_player_house_line(
        &mut ctx,
        strings,
        sounds,
        destroyed.key,
        destroyed.owner,
        &player,
        color,
    );
}

/// The executed EXIT events of remote senders this frame: each runs
/// DestroyConnection(house, 0) (`0x0064C9B1`). Remote sources the relay ended
/// for silence run DestroyConnection(house, 1) after their EVENT_REMOVEPLAYER.
#[allow(clippy::too_many_arguments)]
pub(crate) fn drain_departures(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    // A tick on the simulation thread stops a network frame at Queue_AI,
    // before the dispatch that executes departures, so it has none; taking
    // the world here would only wait for it.
    if match_state.sim_runtime.is_lent() {
        return;
    }
    if match_state.sim_runtime.runtime().is_none() {
        return;
    }
    let departed = match_state.sim_runtime.take_departed_senders();
    for sender in departed {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let Some(source) = network_match::house_source(
            &match_state.session,
            &runtime.simulation,
            i32::from(sender),
        ) else {
            continue;
        };
        kick(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            source,
            ConnectionError::Left,
        );
    }
    let lost = match_state
        .live_network
        .as_mut()
        .map(|live| live.take_lost_houses())
        .unwrap_or_default();
    for house in lost {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let Some(source) = network_match::house_source(
            &match_state.session,
            &runtime.simulation,
            i32::from(house),
        ) else {
            continue;
        };
        kick(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            source,
            ConnectionError::Lost,
        );
    }
}

/// The relay's rate changes in frames dispatched so far, one line each.
/// The relay slows a match whose player's PC cannot keep up; native lockstep
/// slows to its slowest player without a line. A game speed this player set
/// that the relay refused gets a line saying why. A speed someone set is the
/// GAMESPEED event's own line (`HudMessage::PlayerChangedSpeed`).
pub(crate) fn post_speed_changes(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    _strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let changes = match_state
        .live_network
        .as_mut()
        .map(|live| live.take_speed_changes())
        .unwrap_or_default();
    for change in changes {
        let text = match change {
            MatchSpeedChange::SlowedBy(house) => {
                match_state.network_quality.record_slowdown(house);
                match network_match::house_player_name(
                    &match_state.session,
                    &match_state.sim_runtime,
                    house,
                ) {
                    Some(name) => {
                        crate::i18n::tr_fill("VERA:PlayerSlowingGame", &[("name", &name)])
                    }
                    None => crate::i18n::tr("VERA:SomeoneSlowingGame"),
                }
            }
            MatchSpeedChange::Normal => crate::i18n::tr("VERA:GameSpeedNormal"),
            MatchSpeedChange::Refused(refused) => crate::i18n::tr(match refused {
                SpeedRefusal::Cooldown => "VERA:GameSpeedWait",
                SpeedRefusal::Paused => "VERA:GameSpeedPaused",
                SpeedRefusal::Unavailable => "VERA:GameSpeedUnavailable",
            }),
        };
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        crate::app::input::messages::post_relay_notice(&mut ctx, sounds, &text);
    }
}

/// VERA: other players' shared pauses and resumes in frames dispatched so
/// far, one line each naming who asked. A line without a name would say no
/// more than the pause's own notice (`messages::show_status_notices`), so
/// there is none.
pub(crate) fn post_pause_changes(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    _strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let changes = match_state
        .live_network
        .as_mut()
        .map(|live| live.take_pause_changes())
        .unwrap_or_default();
    for change in changes {
        let Some(name) = network_match::house_player_name(
            &match_state.session,
            &match_state.sim_runtime,
            change.house,
        ) else {
            continue;
        };
        let key = if change.paused {
            "VERA:PlayerPausedGame"
        } else {
            "VERA:PlayerResumedGame"
        };
        let text = crate::i18n::tr_fill(key, &[("name", &name)]);
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        crate::app::input::messages::post_relay_notice(&mut ctx, sounds, &text);
    }
}

/// VERA: other players the relay stopped hearing for 10 seconds, or hears
/// again, then players it names as unable to keep up, this game's own among
/// them, or caught up again (relay README "Behind"), one line each. gamemd
/// holds the match and names a silent player in its Wait_For_Players dialog
/// (called from ProcessNetwork `0x0064800E`); the relay plays on without
/// them, so the others read it.
pub(crate) fn post_connection_changes(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    _strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let (connections, lags) = match_state
        .live_network
        .as_mut()
        .map(|live| (live.take_connection_changes(), live.take_lag_changes()))
        .unwrap_or_default();
    let named = |house: i8, key: &str| {
        network_match::house_player_name(&match_state.session, &match_state.sim_runtime, house)
            .map(|name| crate::i18n::tr_fill(key, &[("name", &name)]))
    };
    // While the computer plays a base for its player, `post_hand_over` says
    // when they are away and when they are back.
    let with_computer = |house: i8| {
        match_state.sim_runtime.runtime().is_some_and(|runtime| {
            let sim = &runtime.simulation;
            sim.session()
                .network_source_house(house)
                .and_then(|index| sim.houses().order().get(index))
                .and_then(|owner| sim.houses().get(owner))
                .is_some_and(|house| house.stand_in().is_some())
        })
    };
    let lines: Vec<String> = connections
        .into_iter()
        .filter(|change| !with_computer(change.house))
        .filter_map(|change| {
            let key = if change.responding {
                "VERA:PlayerResponding"
            } else {
                "VERA:PlayerNotResponding"
            };
            named(change.house, key)
        })
        .chain(
            lags.into_iter()
                .filter_map(|change| match (change.own, change.behind) {
                    (true, true) => Some(crate::i18n::tr("VERA:YouCannotKeepUp")),
                    (true, false) => Some(crate::i18n::tr("VERA:YouCaughtUp")),
                    (false, true) => named(change.house, "VERA:PlayerCannotKeepUp"),
                    (false, false) => named(change.house, "VERA:PlayerCaughtUp"),
                }),
        )
        .collect();
    for text in lines {
        let mut ctx = match_state.message_ctx(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            settings,
        );
        crate::app::input::messages::post_relay_notice(&mut ctx, sounds, &text);
    }
}

/// VERA: in an online match with Computer Takeover this game says every few
/// seconds that its player is here, busy or idle: the computer plays on for a
/// player the match stops hearing ([`crate::sim::stand_in`]).
pub(crate) fn say_player_is_here(match_state: &mut MatchState) {
    let (Some(live), Some(runtime)) = (
        match_state.live_network.as_ref(),
        match_state.sim_runtime.runtime(),
    ) else {
        return;
    };
    let sim = &runtime.simulation;
    let Some(house) = sim.signing_house() else {
        return;
    };
    let frame = sim.session().binary_frame();
    if !live.sign_due(frame, sim.sign_frames()) {
        return;
    }
    let owner = sim.interner().resolve(house).to_owned();
    let sign = Command::Presence {
        here: true,
        reached: frame,
    };
    if match_state.try_schedule_command(&owner, sign).is_some()
        && let Some(live) = match_state.live_network.as_mut()
    {
        live.note_signed(frame);
    }
}

/// VERA: `now` plays `owner`'s base from here on ([`crate::sim::stand_in`]).
/// A game that only runs through what it missed says nothing about it, nor
/// one that is about to close.
pub(crate) fn post_hand_over(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    owner: crate::sim::intern::InternedId,
    now: PlayedBy,
) {
    let Some(sim) = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| &runtime.simulation)
    else {
        return;
    };
    log::info!(
        "House {:?} changes hands at frame {}: {now:?}",
        sim.houses().index_of(owner),
        sim.session().binary_frame()
    );
    if match_state
        .live_network
        .as_ref()
        .is_some_and(|live| live.restoring_match() || live.exit_requested())
    {
        return;
    }
    // Whoever watches follows a player, and has no base of their own.
    let session = sim.session();
    let own =
        session.current_house() == Some(owner) && !session.watcher() && !session.replay_observer();
    let text = match (own, now) {
        (true, PlayedBy::Player) => crate::i18n::tr("VERA:YouPlayYourBase"),
        (true, PlayedBy::Computer | PlayedBy::ComputerUntilBack) => {
            crate::i18n::tr("VERA:ComputerPlaysYourBase")
        }
        (false, now) => {
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            );
            let Some(name) = crate::app::match_protocol::house_ui::player_ui_name(
                &match_state.sim_runtime,
                rules,
                strings,
                owner,
            ) else {
                return;
            };
            let key = match now {
                PlayedBy::Player => "VERA:PlayerIsBack",
                PlayedBy::Computer => "VERA:ComputerPlaysBase",
                PlayedBy::ComputerUntilBack => "VERA:ComputerPlaysUntilBack",
            };
            crate::i18n::tr_fill(key, &[("name", &name)])
        }
    };
    let mut ctx = match_state.message_ctx(
        platform,
        renderer,
        diag,
        frontend,
        rules_source,
        shell_rules,
        settings,
    );
    crate::app::input::messages::post_relay_notice(&mut ctx, sounds, &text);
}

/// VERA: once this game reaches a pause that found it catching up, it tells
/// everyone in chat, so whoever resumes knows the match can go on. A player
/// leaving or already defeated keeps quiet.
pub(crate) fn post_caught_up(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let reached = match_state.multiplayer_paused();
    let Some((frame, defeated)) = match_state.sim_runtime.runtime().map(|runtime| {
        (
            runtime.simulation.session().binary_frame(),
            runtime.simulation.local_player_defeated(),
        )
    }) else {
        return;
    };
    let caught_up = match_state
        .live_network
        .as_mut()
        .is_some_and(|live| live.take_caught_up_in_pause(reached, frame) && !live.exit_requested());
    if caught_up && !defeated {
        let text = crate::i18n::tr("VERA:CaughtUp");
        let session_mode = match_state.session_mode();
        let scroll_text = frontend.multiplayer_shell_runtime.scroll_text(session_mode);
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
            platform,
            renderer,
            diag,
            frontend.chrome.screen(),
            scroll_text,
            match_state.match_presentation.sidebar_layout_spec(),
            &match_state.match_diagnostics,
            &match_state.sim_runtime,
            match_state.match_presentation.house_color_map(),
            rules,
            &mut match_state.messages,
            settings,
        );
        crate::app::input::chat::send_to_all(
            &mut ctx,
            &mut match_state.session,
            session_mode,
            strings,
            sounds,
            &text,
        );
    }
}

fn connection_list_rect(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> RectPx {
    let (width, height) = crate::app::frontend::skirmish_shell_render::in_game_shell_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        settings,
    );
    crate::ui::shell::connection::list_rect(width, height)
}

/// Kick_Player_Now `0x0064B240`: drop the record and run DestroyConnection.
/// RESIDUAL: its stats-only House+0x208/+0x247 writes and the WOL
/// statistics block are not ported.
#[allow(clippy::too_many_arguments)]
fn kick(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    source_index: usize,
    error: ConnectionError,
) {
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Network) else {
        return;
    };
    if let Some(destroyed) = network_match::destroy_connection(
        &mut match_state.session,
        &mut runtime.simulation,
        source_index,
        error,
        match_state.live_network.as_mut(),
    ) {
        post_connection_line(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            destroyed,
        );
    }
}

/// The kick tally (`0x006491A0..0x00649226`): a node with
/// `votes >= nodeCount − 1` is kicked with error 1; when it is the local
/// node, every other node is dropped with error 0 instead.
#[allow(clippy::too_many_arguments)]
fn tally_votes(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
) {
    let kicks = match_state.network_wait.tally_kicks(&match_state.session);
    for (source, error) in kicks {
        kick(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
            source,
            error,
        );
    }
}

/// One pass of `Wait_For_Players` for the in-match stall, before the
/// runtime decides whether a frame may run.
/// VERA Online uses relay recovery. The native WOL tournament ping timeout
/// (`0x0064AFDD..0x0064B0AA`) belonged to dialog 0xEA; see `open_dialog`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn service_wait(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    now_ms: u64,
) -> WaitPass {
    let now = super::frame_pacer::frame_bucket(now_ms);
    // Without a live session (a replay of a network match) nothing can stall.
    if !match_state.sim_runtime.is_installed()
        || !match_state.session_mode().is_network()
        || match_state.live_network.is_none()
        || super::network_failure::pending(
            frontend.chrome.screen(),
            match_state.control.frame_stopped(),
            &match_state.sim_runtime,
        )
    {
        match_state.network_wait.clear_wait();
        return WaitPass::Running;
    }
    let frame = match_state
        .sim_runtime
        .runtime()
        .map_or(0, |rt| rt.simulation.session().binary_frame());
    if match_state
        .live_network
        .as_ref()
        .is_some_and(|live| network_match::exit_awaits_unreachable_relay(live, now_ms as u32, frame))
    {
        log::warn!("The relay is unreachable; leaving without the queued EXIT");
        match_state.network_wait.clear_wait();
        return WaitPass::Leave;
    }
    // VERA watching: every player left a match nobody won, and every
    // frame before that ran here. A decided match ends in its score.
    if match_state.scenario_exit.is_none()
        && match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.watch_over())
    {
        log::info!("The watched match is over");
        crate::app::shell_wol::hold_problem_line(
            frontend.wol.as_mut(),
            crate::i18n::tr("VERA:WatchedMatchOver"),
        );
        match_state.network_wait.clear_wait();
        return WaitPass::Leave;
    }
    let info = match_state
        .live_network
        .as_ref()
        .and_then(|live| live.wait_info());
    let Some(info) = info else {
        match_state.network_wait.clear_wait();
        return WaitPass::Running;
    };
    match_state.network_wait.observe_live_wait(info);
    if let Some((elapsed, opening)) = match_state.network_wait.dialog_due(now) {
        let list_rect =
            connection_list_rect(platform, renderer, frontend.chrome.screen(), match_state, settings);
        if opening {
            network_match::open_dialog(
                &renderer.bit_font,
                list_rect,
                &match_state.session,
                &match_state.sim_runtime,
                match_state.live_network.as_ref(),
                &mut match_state.network_wait,
                strings,
                u64::from(elapsed),
            );
        }
        if match_state.network_wait.wants_leave() {
            match_state.network_wait.clear_wait();
            return WaitPass::Leave;
        }
        let repaint = match_state
            .network_wait
            .update_countdown(now, elapsed, opening, strings);
        if repaint {
            // 648C06..648C36 snapshots peer timing and wait age for 64A7B0.
            network_match::capture_live_bars(
                &match_state.session,
                &match_state.sim_runtime,
                match_state.live_network.as_ref(),
                &mut match_state.network_wait,
                elapsed,
                now_ms as u32,
            );
        }
        if let Some((voter, target)) = match_state.network_wait.pop_received_vote() {
            network_match::add_vote(
                &renderer.bit_font,
                list_rect,
                &match_state.session,
                &mut match_state.network_wait,
                strings,
                voter,
                target,
            );
        }
        tally_votes(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
        );
    }
    if let Some(timeout) = match_state.network_wait.timeout_action(now) {
        if timeout == WaitTimeout::InitialFailure {
            // 649237/649931..649A16: initial expiry returns 7; it never kicks.
            let interrupted =
                if let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Network) {
                    match_state
                        .network_wait
                        .interrupt_initial_wait(&mut runtime.simulation)
                } else {
                    false
                };
            if interrupted {
                super::network_failure::show(
                    platform,
                    dialogs,
                    &match_state.sim_runtime,
                    &mut match_state.input,
                    &mut match_state.match_presentation,
                    &mut match_state.network_failure,
                );
            }
            return WaitPass::Running;
        }
        // 64B410 chooses the first minimum signed peer frame. Recovery restarts
        // all three countdowns but retains entry, page, votes and peer+14.
        let source = network_match::lowest_record(
            &match_state.session,
            &match_state.sim_runtime,
            match_state.live_network.as_ref(),
        );
        let runtime = match_state.sim_runtime.runtime();
        let house = source.and_then(|source| {
            network_match::source_house(&match_state.session, &runtime?.simulation, source)
        });
        match_state.network_wait.log_ordinary_wait_expired(
            now,
            runtime.map(|runtime| runtime.simulation.session().binary_frame()),
            source,
            house,
        );
        if let (Some(runtime), Some(live)) = (runtime, match_state.live_network.as_ref()) {
            network_match::log_live_progress(
                &match_state.session,
                &runtime.simulation,
                live,
                "ordinary_wait_expired",
            );
        }
        if let Some(source) = source {
            kick(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                strings,
                sounds,
                settings,
                source,
                ConnectionError::Lost,
            );
        }
        match_state.network_wait.restart_timers(now);
        if let Some(live) = match_state.live_network.as_mut() {
            live.restart_wait_probe(now);
        }
    }
    let present = match_state.live_network.as_ref().is_none_or(|live| {
        live.peers().is_empty()
            || live.wait_info().is_none()
            || live.frame_wait().is_some_and(|wait| wait.ready())
    });
    if present {
        match_state.network_wait.clear_wait();
        return WaitPass::Running;
    }
    WaitPass::Waiting
}
