//! Entry-layer driver for [`super::narrative_sync::NarrativeSync`]: coordinates
//! fullscreen/radar movies, scenario pause ingress and campaign control packets.

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::state::FrontendState;
use crate::app::lan_service::CampaignControlSend;
use crate::app::match_runtime::narrative_sync::{Clip, HoldNow, HoldStep, Point, enabled};
use crate::app::match_runtime::session::CampaignQuorum;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_driver::MovieReturn;
use crate::app::strings::Strings;
use crate::app::{App, AppState, GameScreen, PlatformState};
use crate::net::lan_messages::extended_setup::campaign::Signal;
use crate::net::live_commands::NarrativeHold;
use crate::sim::replay::ScenarioPauseInput;

pub(crate) fn owns_fullscreen(
    movie_player: &MoviePlayer<MovieReturn>,
    presentation: &crate::app::presentation::state::MatchPresentationState,
) -> bool {
    presentation
        .effects().narrative_sync()
        .owns_fullscreen(matches!(movie_player.return_to(), Some(MovieReturn::RunningScenario)))
}

pub(super) fn queue(match_state: &mut MatchState, clip: Clip) -> bool {
    if !enabled(
        &match_state.session,
        match_state.live_network.is_some(),
        match_state.match_diagnostics.is_replay_playback(),
    ) {
        return false;
    }
    match_state.match_presentation.effects_mut().narrative_sync_mut().push_clip(clip);
    true
}

/// Run while the game, a fullscreen clip, or a local modal owns the window.
/// No world frame is admitted between acquiring and releasing this hold.
pub(crate) fn service(state: &mut AppState, wall_ms: u64) {
    if !enabled(
        &state.match_state.session,
        state.match_state.live_network.is_some(),
        state.match_state.match_diagnostics.is_replay_playback(),
    ) || state.match_state.scenario_exit.is_some()
        || (*state.frontend.chrome.screen() != GameScreen::InGame
            && !owns_fullscreen(&state.movie_player, &state.match_state.match_presentation))
    {
        return;
    }
    let quorum = crate::app::lan_service::campaign_quorum(
        state.match_state.lan_service.as_ref(),
        state.match_state.live_network.as_ref(),
        &state.match_state.session,
    );
    if let Some(quorum) = &quorum {
        tell_returned_players(&mut state.match_state, quorum, wall_ms);
    }
    let Some(runtime) = state.match_state.sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    if sim.pending_network_wait() || sim.pending_outcome_wait().is_some() {
        return;
    }
    let tick = sim.session().tick();
    let timed = sim.session().scenario_pause_timed();
    let chrono = sim.session().scenario_paused() && sim.session().chrono_screen_active();
    if *state.frontend.chrome.screen() == GameScreen::InGame {
        state
            .match_state
            .match_presentation
            .effects_mut().narrative_sync_mut()
            .queue_opening_clips(state.match_state.map_meta.basic(), state.process_assets.native_rules());
    }
    let sync = state.match_state.match_presentation.effects_mut().narrative_sync_mut();
    if sync.barrier().is_none() && (timed || chrono || sync.has_clips()) {
        let movie_pause = sync.start_barrier(tick, timed);
        // A hold the others have left must not stop the clock again.
        if !sync.at_released_hold()
            && let Some(quorum) = &quorum
            && let Some(live) = state.match_state.live_network.as_mut()
        {
            live.set_narrative_hold(Some(if quorum.leads() {
                NarrativeHold::Lead
            } else {
                NarrativeHold::Player
            }));
        }
        state.match_state.scenario_elapsed_clock.pause(wall_ms);
        super::sim_tick::prepare_replay_recording(
            &mut state.match_state.sim_runtime,
            &state.match_state.session,
            &state.match_state.startup,
            &mut state.match_state.match_diagnostics,
            state.match_state.map_meta.source(),
            state.match_state.map_meta.hash(),
            state
                .match_state
                .live_network
                .as_ref()
                .is_some_and(|live| live.dispatches_every_frame()),
            &state.process_assets,
        );
        if movie_pause {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            state.match_state.apply_pause_service(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
                ScenarioPauseInput::Pause,
            );
        }
    }
    if !state
        .match_state
        .match_presentation
        .effects().narrative_sync()
        .pending()
    {
        return;
    }
    if chrono {
        let bucket = super::frame_pacer::frame_bucket(wall_ms);
        if state
            .match_state
            .match_presentation
            .effects_mut()
            .narrative_sync_mut()
            .should_step_chrono(bucket)
        {
            super::sim_tick_driver::apply_chrono_screen_step(state);
        }
    }
    let over = if let Some(quorum) = &quorum {
        if !state
            .match_state
            .match_presentation
            .effects()
            .narrative_sync()
            .at_released_hold()
        {
            play_next_clip(state);
        }
        let playing = state.movie_player.is_playing();
        finish_or_wait(&mut state.match_state, quorum, playing, chrono, wall_ms)
    } else {
        // A viewer projects the same services at this boundary, while the
        // ordered stream supplies the live relay hold and resume markers.
        !chrono
    };
    if !over {
        return;
    }
    // The others may have gone on while a clip still plays here.
    App::fullscreen_movie(state, crate::app::shell_driver::MovieStep::Finish);
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    release(
        &mut state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.settings,
        wall_ms,
    );
}

/// A player this game had stopped waiting for is heard again: tell them which
/// hold was over last, so that they need not sit through it and those before.
fn tell_returned_players(match_state: &mut MatchState, quorum: &CampaignQuorum, wall_ms: u64) {
    let live = match_state.live_network.as_ref();
    let sync = match_state
        .match_presentation
        .effects_mut()
        .narrative_sync_mut();
    let returned = sync.returned(
        match_state.session.network_connected_source_indices(),
        &quorum.awaited,
        |batch| live.is_some_and(|live| live.global().batch_delivered(batch)),
        wall_ms,
    );
    let Some(signal) = sync.go_on() else {
        return;
    };
    for source in returned {
        if let Some(CampaignControlSend::Queued(batch)) =
            crate::app::lan_service::send_campaign_control(
                match_state.lan_service.as_mut(),
                match_state.live_network.as_mut(),
                &match_state.session,
                &[source],
                signal,
            )
        {
            sync.confirm_told(source, batch, wall_ms);
        }
    }
}

fn play_next_clip(state: &mut AppState) {
    if state.movie_player.is_playing() {
        return;
    }
    let radar_pending = crate::app::radar_movie::has_pending(&state.match_state.match_presentation);
    let sync = state.match_state.match_presentation.effects_mut().narrative_sync_mut();
    if sync.radar_playing() && radar_pending {
        return;
    }
    sync.set_radar_playing(false);
    match sync.pop_clip() {
        Some(Clip::Fullscreen(index)) => {
            let name = state
                .process_assets
                .native_rules()
                .and_then(|rules| rules.movies().name(index))
                .map(str::to_owned);
            if let Some(name) = name {
                App::fullscreen_movie(
                    state,
                    crate::app::shell_driver::MovieStep::Start(&name, MovieReturn::RunningScenario),
                );
            }
        }
        Some(Clip::Radar(index)) => {
            // The FIFO presents the clip; its usual local pause credit is
            // supplied by the synchronized scenario services instead.
            crate::app::radar_movie::enqueue(
                &mut state.match_state.presentation_mut(),
                &mut state.settings,
                &state.process_assets,
                &state.renderer,
                index,
                false,
            );
            let playing =
                crate::app::radar_movie::has_pending(&state.match_state.match_presentation);
            state
                .match_state
                .match_presentation
                .effects_mut().narrative_sync_mut()
                .set_radar_playing(playing);
        }
        None => {}
    }
}

/// Tells the others what this game has to say about its hold, and returns
/// whether the hold is over here.
fn finish_or_wait(
    match_state: &mut MatchState,
    quorum: &CampaignQuorum,
    movie_playing: bool,
    chrono: bool,
    wall_ms: u64,
) -> bool {
    let live = match_state.live_network.as_ref();
    let (sync, scenario_pause) = match_state
        .match_presentation
        .effects_mut()
        .narrative_and_pause_mut();
    let Some(barrier) = sync.barrier() else {
        return false;
    };
    let ready = !movie_playing
        && !sync.has_clips()
        && !sync.radar_playing()
        && !chrono
        && (!barrier.timed || scenario_pause.elapsed(wall_ms));
    // The word to go on should reach the others before the ordered relay
    // starts sealing again. Direct play has no such clock.
    let ordered = live.is_some_and(|live| live.uses_sequenced_lockstep());
    let delivered = !ordered
        || sync
            .release_batch()
            .is_some_and(|batch| live.is_some_and(|live| live.global().batch_delivered(batch)));
    let step = sync.step(&HoldNow {
        local: quorum.local,
        awaited: &quorum.awaited,
        leads: quorum.leads(),
        ready,
        chrono,
        delivered,
        wall_ms,
    });
    let signal = match step {
        HoldStep::Wait => return false,
        HoldStep::Pass => return true,
        HoldStep::TellReady(Point { boundary, tick }) => Signal::NarrativeReady { boundary, tick },
        HoldStep::TellRelease(Point { boundary, tick }) => {
            Signal::NarrativeRelease { boundary, tick }
        }
    };
    if let Some(CampaignControlSend::Queued(batch)) = crate::app::lan_service::send_campaign_control(
        match_state.lan_service.as_mut(),
        match_state.live_network.as_mut(),
        &match_state.session,
        &quorum.peers(),
        signal,
    ) {
        match_state
            .match_presentation
            .effects_mut()
            .narrative_sync_mut()
            .confirm_sent(step, batch, wall_ms);
        if matches!(step, HoldStep::TellRelease(_))
            && let Some(live) = match_state.live_network.as_mut()
        {
            live.set_narrative_hold(Some(NarrativeHold::Over));
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn release(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    wall_ms: u64,
) {
    let Some(barrier) = match_state
        .match_presentation
        .effects_mut().narrative_sync_mut()
        .take_barrier_for_release()
    else {
        return;
    };
    if barrier.movie_pause {
        match_state.apply_pause_service(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
            ScenarioPauseInput::Resume,
        );
    }
    if barrier.timed {
        match_state.apply_pause_service(
            platform,
            renderer,
            diag,
            frontend,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
            ScenarioPauseInput::ExpireTimedPause,
        );
    }
    if let Some(live) = match_state.live_network.as_mut() {
        live.set_narrative_hold(None);
    }
    match_state.resume_pause(frontend.chrome.screen(), audio, wall_ms);
    platform.frame_pacer.reanchor(wall_ms);
    platform.window.request_redraw();
}
