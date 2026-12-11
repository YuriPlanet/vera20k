//! System-clock620 for the shared ScenarioPause684060/684180 owner.
//! Simulation's ScenarioSession owns62C/630 and the input-lock transitions.
//! This leaf supplies no gameplay clock, RNG or competing pause counter.

use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::sim::replay::{ReplayLog, ScenarioPauseInput, ScenarioServiceInput};
use crate::sim::scenario_session::ScenarioPauseChange;
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;

#[derive(Debug, Default)]
pub struct ScenarioPauseClock {
    timer: CdTimer,
}

impl ScenarioPauseClock {
    /// PostRead683571 records the current bucket, even for duration0;
    /// preserve signed elapsed behavior across the low32 millisecond wrap.
    pub fn after_load(wall_ms: u64) -> Self {
        Self {
            timer: CdTimer::started(bucket(wall_ms), 0),
        }
    }

    pub fn rearm(&mut self, duration: i32, wall_ms: u64) {
        if duration != 0 {
            self.timer.start(bucket(wall_ms), duration.wrapping_mul(60));
        }
    }

    pub fn elapsed(&self, wall_ms: u64) -> bool {
        self.timer.remaining(bucket(wall_ms)) <= 0
    }
}

const fn bucket(wall_ms: u64) -> i32 {
    ((wall_ms as u32) >> 4) as i32
}

/// Main_Tick55D7C2..55D877 checks Scenario62C only in offline modes0/5.
/// Share its admission with message Manage55DDA5; a radar flag alone misses
/// timed Action110 and other consumers of the same Scenario pause owner.
/// Source: original gamemd.exe instructions.
pub fn blocks_main_tick(mode: super::session::SessionMode, paused: bool) -> bool {
    paused
        && matches!(
            mode,
            super::session::SessionMode::Campaign | super::session::SessionMode::Skirmish
        )
}

/// Main_Tick55D7C2..55D82E: whether a timed pause in offline modes0/5 has
/// elapsed and should dispatch `ScenarioPauseInput::ExpireTimedPause`.
pub fn timed_pause_due(
    mode: super::session::SessionMode,
    clock: &ScenarioPauseClock,
    sim_runtime: &SimHost,
    wall_ms: u64,
) -> bool {
    matches!(
        mode,
        super::session::SessionMode::Campaign | super::session::SessionMode::Skirmish
    ) && clock.elapsed(wall_ms)
        && sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.session().scenario_pause_timed())
}

/// ScenarioPause684060's physical effects also run at an in-frame Action110
/// boundary, before a following outcome cue can reach Vox. The same clocks
/// and SFX owner serve both callers. Source: original gamemd.exe instructions.
pub fn enter_with_owners(
    clock: &mut ScenarioPauseClock,
    elapsed: &mut super::frame_pacer::ScenarioElapsedClock,
    mode: super::session::SessionMode,
    sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
    duration: i32,
    outermost: bool,
    wall_ms: u64,
) {
    clock.rearm(duration, wall_ms);
    if !outermost {
        return;
    }
    if matches!(
        mode,
        super::session::SessionMode::Campaign | super::session::SessionMode::Skirmish
    ) {
        elapsed.pause(wall_ms);
    }
    if let Some(sfx) = sfx {
        sfx.set_paused(true, wall_ms);
    }
}

/// ScenarioResume684180 releases this hold through the existing elapsed and
/// SFX owners; another local pause remains effective at either caller.
pub fn resume_with_owners(
    elapsed: &mut super::frame_pacer::ScenarioElapsedClock,
    sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
    elapsed_paused: bool,
    audio_paused: bool,
    wall_ms: u64,
) {
    if !elapsed_paused {
        elapsed.resume(wall_ms);
    }
    if let Some(sfx) = sfx {
        sfx.set_paused(audio_paused, wall_ms);
    }
}

/// Ordered external pause ingress against the installed world (recording the
/// transition when a replay is active). Returns the resulting pause change so
/// higher layers can apply clock/audio and input-lock effects.
pub fn apply_pause_transition(
    runtime: &mut SimHost,
    diagnostics: &mut MatchDiagnosticsState,
    input: ScenarioPauseInput,
) -> ScenarioPauseChange {
    apply_live_service(
        runtime,
        diagnostics,
        input,
        ScenarioPauseInput::apply,
        ReplayLog::apply_scenario_pause,
    )
}

/// Main_Tick55D83A's visit to53B560 while the scenario is paused, returning the
/// trigger effects emitted by the step.
pub fn step_chrono_screen_service(
    runtime: &mut SimHost,
    diagnostics: &mut MatchDiagnosticsState,
) -> Vec<crate::sim::trigger_runtime::TriggerEffect> {
    apply_live_service(
        runtime,
        diagnostics,
        ScenarioServiceInput::StepChronoScreen,
        ScenarioServiceInput::apply,
        ReplayLog::apply_scenario_service,
    )
}

/// Both paths' world write: `apply_recorded` when this match records a
/// replay, else `apply`. Record the transition itself, never a wall clock or
/// a second state owner.
fn apply_live_service<I, T: Default>(
    runtime: &mut SimHost,
    diagnostics: &mut MatchDiagnosticsState,
    input: I,
    apply: fn(I, &mut Simulation) -> T,
    apply_recorded: fn(&mut ReplayLog, &mut Simulation, I) -> T,
) -> T {
    // The radar movie FIFO still runs for presentation during playback.
    // Recorded services own the simulation's pause credits in that timeline.
    if diagnostics.is_replay_playback() {
        return T::default();
    }
    let Some(rt) = runtime.write_sim(SimWrite::Tick) else {
        return T::default();
    };
    match diagnostics.get_or_begin_replay(rt) {
        Some(log) => apply_recorded(log, &mut rt.simulation, input),
        None => apply(input, &mut rt.simulation),
    }
}

pub fn multiplayer_pause_reached(
    pause: crate::net::live_commands::MultiplayerPauseStatus,
    next_frame: u32,
    transaction_pending: bool,
) -> bool {
    pause.available && pause.paused && next_frame > pause.frame && !transaction_pending
}

/// `result_waits` is VERA's: a published result the exit router leaves
/// waiting for a commander clip. Native routes a result after the frame that
/// publishes it, so its score time ends on that frame; the clip's own pause
/// and resume must not restart the clock.
pub fn elapsed_clock_pause_for_screen(
    screen: &crate::ui::game_screen::GameScreen,
    mode: super::session::SessionMode,
    menu_open: bool,
    movie_paused: bool,
    scenario_paused: bool,
    result_waits: bool,
) -> bool {
    matches!(screen, crate::ui::game_screen::GameScreen::InGame)
        && (movie_paused
            || result_waits
            || (menu_open && !mode.is_network())
            || blocks_main_tick(mode, scenario_paused))
}

/// A retained runtime can outlive its tactical screen. This is a physical
/// audio/presentation query; it never retires saved simulation pause credits.
pub fn presentation_pause_for_screen(
    screen: &crate::ui::game_screen::GameScreen,
    local_pause: bool,
    scenario: Option<&crate::sim::scenario_session::ScenarioSession>,
) -> bool {
    matches!(screen, crate::ui::game_screen::GameScreen::InGame)
        && (local_pause || scenario.is_some_and(|session| session.scenario_paused()))
}

pub fn held_session_mode(
    session: &super::session::MatchSession,
    world: Option<&crate::sim::scenario_session::ScenarioSession>,
) -> super::session::SessionMode {
    session.shell_mode().unwrap_or_else(|| {
        world
            .expect("only an installed world holds GameMode")
            .game_mode()
    })
}

pub fn local_pause_excluding_debug_pause(
    menu_open: bool,
    narrative_sync: bool,
    spectate_hold: bool,
    spectate_pause: bool,
    radar_movie_pause: bool,
) -> bool {
    menu_open || narrative_sync || spectate_hold || spectate_pause || radar_movie_pause
}

#[cfg(all(test, tests_app_match))]
#[path = "scenario_pause_tests.rs"]
mod tests;
