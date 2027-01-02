//! Top-level frame orchestration, screen dispatch, presentation, and readback.
//!
//! Simulation admission, draw composition, submit/present, transition commits,
//! captures, and loading-after-present remain in their original source order.

use super::audio_runtime::AppAudioRuntime;
use super::diagnostics::state::{DebugFrameStep, DiagnosticsState};
use super::frontend::fullscreen_movie::MoviePlayer;
use super::frontend::movies_page::MoviesPage;
use super::frontend::state::FrontendState;
use super::input::precedence::{ModalPage, ScreenPage};
use super::loading::transitions;
use super::match_runtime::frame_pacer::{LocalFramePacer, MotionInterval};
use super::match_runtime::redraw_gate::ProbeVerdict;
use super::match_runtime::sim_tick_driver;
use super::match_runtime::state::MatchState;
use super::persistence::PersistenceState;
use super::persistence::options_profile::RetailOptionsProfile;
use super::presentation::state::MatchPresentationState;
use super::process_assets::ProcessAssets;
use super::renderer_state::RendererState;
use super::shell_driver::MovieReturn;
use super::strings::Strings;
use super::{
    ActiveEventLoop, App, AppState, GameScreen, Instant, PlatformState, Result,
    frontend::startup_splash, render, sim_tick,
};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::maps::Maps;
use crate::app::saved_games_page::SavedGamesPage;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::ui::shell::controller::DialogController;

fn match_screen_runs_while_hidden(
    screen: &GameScreen,
    campaign_result: bool,
    active_in_game: impl FnOnce() -> bool,
) -> bool {
    campaign_result || (*screen == GameScreen::InGame && active_in_game())
}

/// The runtime admission belongs to the pass before Logic mutates pause state.
#[derive(Default)]
pub(super) struct RuntimeServiceResult {
    pub(super) quit_requested: bool,
    pub(super) main_tick_admitted: bool,
    /// Offset selected for this service's draw: normal Input result, the
    /// paused render-before-Input snapshot, or the last presented freeze value.
    pub(super) screen_shake_offset: Option<[i32; 2]>,
    pub(super) completed_frames: u32,
    last_frame_completed: bool,
    /// A watcher catch-up slice flushed its presentation/camera burst, so the
    /// prepared picture should present instead of being deferred again.
    watcher_burst_finished: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameRenderOutcome {
    Presented,
    Unavailable,
    Deferred,
    /// A probe drew nothing: the presented picture still stands, or the draw
    /// limits hold the next one.
    Unchanged,
}

/// What one pass of `render_frame` may do once the match is serviced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FramePass {
    Draw,
    /// Service the match, then draw only if the presented picture no longer
    /// stands (`match_runtime::redraw_gate`).
    Probe,
}

/// The picture still visible while a worker owns the next tick uses its own
/// committed interval. Exact captures and frozen or partial worlds draw the
/// captured pose straight away.
fn unit_draw_clock(
    platform: &PlatformState,
    match_state: &MatchState,
    enabled: bool,
    exact: bool,
) -> (u32, Option<MotionInterval>) {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return (0, None);
    };
    let sim = &runtime.simulation;
    let frame = sim.session().binary_frame();
    let interval = if enabled
        && !exact
        && !match_state.paused()
        && !sim.session().scenario_paused()
        && !match_state.control.frame_stopped()
        && !sim.pending_network_wait()
        && sim.pending_network_failure().is_none()
        && match_state.scenario_exit.is_none()
        && match_state.scenario_outcome.is_none()
        && !match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.restoring_match())
        && !match_state
            .watcher_catching_up(crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32)
        && (!match_state.match_diagnostics.is_replay_playback()
            || match_state.match_diagnostics.playback_can_advance())
    {
        platform.frame_pacer.motion_interval(frame)
    } else {
        None
    };
    (frame, interval)
}

/// The composition's full-height battlefield/command-bar region. Native
/// UpdatePrimarySurface @0x004F4780 copies the composite into primary pixels
/// and keeps the sidebar surface fixed; it shifts the complete vertical span,
/// including the command bar beneath the tactical viewport.
fn shake_central_rect(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
    target: &wgpu::Texture,
) -> [u32; 4] {
    let source_height = renderer.render_height(screen);
    // The strip spans what the column leaves: left of it, right of a column
    // on the left, or the whole frame under a floating one.
    let sidebar_frame = crate::app::presentation::sidebar_surface::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        presentation.sidebar_layout_spec(),
    );
    let (_, _, tactical_width, _) = sidebar_frame.tactical_rect();
    let (central_source_x, central_source_width) = (
        sidebar_frame.tactical_rect().0,
        tactical_width.min(renderer.render_width(screen)),
    );

    if let Some(geometry) = renderer.upscale_pass.as_ref().map(|pass| pass.geometry()) {
        let (frame_width, frame_height) = geometry.frame_size();
        let scaled = |source: u32| source.saturating_mul(geometry.percent).saturating_div(100);
        let central_x = scaled(central_source_x).min(frame_width);
        let central_width = scaled(central_source_width);
        [
            geometry.origin.0 + central_x,
            geometry.origin.1,
            central_width.min(frame_width - central_x),
            frame_height.min(target.height().saturating_sub(geometry.origin.1)),
        ]
    } else {
        let central_x = central_source_x.min(target.width());
        [
            central_x,
            0,
            central_source_width.min(target.width() - central_x),
            source_height.min(target.height()),
        ]
    }
}

fn apply_screen_shake(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    settings: &RetailOptionsProfile,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::Texture,
    offset_px: [i32; 2],
) {
    let central_rect =
        shake_central_rect(platform, renderer, screen, presentation, settings, target);
    let device = renderer.gpu.device();
    renderer
        .screen_presentation
        .apply_offset_px(device, encoder, target, central_rect, offset_px);
}

impl App {
    /// Move the simulation's pending radar marks into the minimap's backlog
    /// before a draw. While a tick runs on the simulation thread the
    /// marks stay with it: that tick's tail hands them over
    /// ([`sim_tick::drain_radar_marks`]) with the frame they belong
    /// to, and taking them here would wait for the tick.
    fn drain_radar_marks(match_state: &mut MatchState) {
        if !match_state.sim_runtime.is_lent() {
            sim_tick_driver::drain_radar_marks(match_state);
        }
    }

    /// docs/en/sim-thread.md: once a pass finds back the tick that held the
    /// window events, finish that tick and replay them in order, so they act
    /// on its world before the pass services the next frame.
    pub(super) fn release_held_events(&mut self, event_loop: &ActiveEventLoop) {
        if self.held_window_events.is_empty() {
            return;
        }
        let Some(state) = self.state.as_mut() else {
            return;
        };
        if !state.match_state.sim_runtime.pass_may_run(false) {
            return;
        }
        sim_tick_driver::finish_threaded_frame(state);
        state.platform.release_window_events();
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            self.replaying_cursor_moved = true;
        }
        for (window, event) in std::mem::take(&mut self.held_window_events) {
            winit::application::ApplicationHandler::window_event(self, event_loop, window, event);
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            self.replaying_cursor_moved = false;
        }
    }

    /// When the local timer has the match's next frame due, for the frame
    /// loop's wake (`LocalFramePacer::until_next_frame`): now or earlier once
    /// it is due. `None` off the battlefield, at GameSpeed 0, before the
    /// first frame, and in sequenced online play, whose frames the relay's
    /// clock admits.
    pub(super) fn next_local_frame_due(
        frame_pacer: &LocalFramePacer,
        screen: &GameScreen,
        match_state: &MatchState,
        now: Instant,
    ) -> Option<Instant> {
        if *screen != GameScreen::InGame
            || match_state
                .live_network
                .as_ref()
                .is_some_and(|live| live.uses_sequenced_lockstep())
        {
            return None;
        }
        let (game_speed, network_fps) = sim_tick::local_pacing_inputs(
            &match_state.sim_runtime,
            match_state.live_network.as_ref(),
            match_state.match_presentation.in_game_options().game_speed as i32,
        );
        frame_pacer
            .until_next_frame(
                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
                game_speed,
                network_fps,
            )
            .map(|left| now + left)
    }

    /// When a loop that services the match without drawing should wake:
    /// after [`SERVICE_WAKE`], or sooner for a frame the local timer has due
    /// before then ([`Self::next_local_frame_due`]). One already due moves
    /// nothing: the pass that just ran did not admit it, and waking for it
    /// again would spin.
    ///
    /// [`SERVICE_WAKE`]: crate::app::match_runtime::frame_pacer::SERVICE_WAKE
    pub(super) fn match_service_wake(
        frame_pacer: &LocalFramePacer,
        screen: &GameScreen,
        match_state: &MatchState,
        now: Instant,
    ) -> Instant {
        let service = now + crate::app::match_runtime::frame_pacer::SERVICE_WAKE;
        Self::next_local_frame_due(frame_pacer, screen, match_state, now)
            .filter(|due| *due > now)
            .map_or(service, |due| due.min(service))
    }

    /// Service the match runtime for one pass: the outcome voice wait, the
    /// scenario exit cascade, the quit cascade, the audio pump and, when
    /// admitted, each simulation advance due by now (only the first without
    /// `catch_up_allowed`). Shared by the render pass and the
    /// hidden-window service loop in `about_to_wait`, so the world keeps the
    /// same cadence whether or not a frame is drawn. Returns quit state and
    /// the pre-Logic Main_Tick admission for its later consumers.
    /// `wait_for_tick` makes a desktop pass wait for a tick still on the
    /// simulation thread instead of passing beside it, for captures whose
    /// pictures must each follow a finished tick.
    pub(super) fn service_match_runtime(
        state: &mut AppState,
        run: &dyn crate::app::RunHost,
        simulation_allowed: bool,
        catch_up_allowed: bool,
        wait_for_tick: bool,
        prefer_inline_lightweight: bool,
    ) -> RuntimeServiceResult {
        // A spawn test switch counts what the pass costs this thread.
        let cost = state.external_launch.cost_span();
        let result = Self::service_match_runtime_pass(
            state,
            run,
            simulation_allowed,
            catch_up_allowed,
            wait_for_tick,
            prefer_inline_lightweight,
        );
        state
            .external_launch
            .count_cost(crate::app::spawn_frame_cost::Sample::Service(cost));
        result
    }

    fn service_match_runtime_pass(
        state: &mut AppState,
        run: &dyn crate::app::RunHost,
        simulation_allowed: bool,
        catch_up_allowed: bool,
        wait_for_tick: bool,
        prefer_inline_lightweight: bool,
    ) -> RuntimeServiceResult {
        if state.persistence.pending_load.is_some() {
            return RuntimeServiceResult::default();
        }
        // No pass waits for a tick still on the simulation thread
        // (docs/en/sim-thread.md). This one admits no frame and takes nothing
        // from the world: the camera and the presentation services run as in
        // a pass the pacer does not admit, and it draws the frame published
        // for that tick. No Input, so the screen shake stands as last
        // presented. The tick's end wakes the pass that finishes it.
        if !state.match_state.sim_runtime.pass_may_run(wait_for_tick) {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            sim_tick_driver::service_beside_tick(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &state.movie_player,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                state.loading.leased_assets(),
                &state.strings,
                &mut state.audio,
                &state.settings,
                &state.random,
            );
            return RuntimeServiceResult {
                screen_shake_offset: (*state.frontend.chrome.screen() == GameScreen::InGame).then(|| {
                    state
                        .match_state
                        .match_presentation
                        .effects_mut().screen_shake_mut()
                        .service_offset_snapshot(None, false)
                }),
                ..RuntimeServiceResult::default()
            };
        }
        let started = Instant::now();
        if state
            .match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.uses_sequenced_lockstep())
        {
            let platform = &mut state.platform;
            platform
                .frame_pacer
                .follow_screen(started, state.settings.vsync(), || {
                    if let Some(screen) = state.external_launch.screen() {
                        return Some(screen.millihertz());
                    }
                    if platform.focus.window_hidden() {
                        return None;
                    }
                    platform.window.current_monitor()?.refresh_rate_millihertz()
                });
        }
        let mut result = RuntimeServiceResult::default();
        // A watcher catching up plays minutes of its match at once, muted,
        // with a longer budget a picture (`LocalFramePacer::permits_catch_up`).
        let mut watcher_catching_up = state
            .match_state
            .watcher_catching_up(crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32);
        let mut any_watcher_catch_up = watcher_catching_up;
        let restoring = state
            .match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.restoring_match())
            || watcher_catching_up;
        let profile = &state.settings;
        let (sound, voice) = (
            f64::from(profile.sound_volume()),
            f64::from(profile.voice_volume()),
        );
        state.audio.mute_for_restore(restoring, sound, voice);
        let mut attempts = 0;
        loop {
            if attempts > 0 {
                let now_catching_up = state.match_state.watcher_catching_up(
                    crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32,
                );
                if watcher_catching_up && !now_catching_up {
                    // Catch-up just reached live speed mid-slice: exit cleanly
                    // so `finish_watcher_catch_up_burst` refreshes fog,
                    // lighting, atlases, and camera and `mute_for_restore`
                    // unmutes audio before the first live tick runs.
                    break;
                }
                if !watcher_catching_up && now_catching_up {
                    state.audio.mute_for_restore(true, sound, voice);
                }
                watcher_catching_up = now_catching_up;
                any_watcher_catch_up |= watcher_catching_up;
            }
            if catch_up_allowed {
                // The pass decides from this whether its frame is the
                // service's last (`LocalFramePacer::another_pass_follows`).
                state.platform.frame_pacer.begin_service_pass(
                    started,
                    attempts,
                    watcher_catching_up,
                );
            }
            let before = state.match_state.sim_runtime.runtime().map(|runtime| {
                (
                    runtime.simulation.session().tick(),
                    runtime.simulation.session().binary_frame(),
                )
            });
            let fast_catch_up_pass = watcher_catching_up && attempts > 0;
            let pass = Self::service_match_runtime_once(
                state,
                run,
                simulation_allowed,
                fast_catch_up_pass,
                prefer_inline_lightweight,
            );
            result.main_tick_admitted |= pass.main_tick_admitted;
            result.screen_shake_offset = pass.screen_shake_offset;
            result.quit_requested |= pass.quit_requested;
            let after = state.match_state.sim_runtime.runtime().map(|runtime| {
                (
                    runtime.simulation.session().tick(),
                    runtime.simulation.session().binary_frame(),
                )
            });
            let completed = before
                .zip(after)
                .filter(|_| pass.main_tick_admitted)
                .map_or(0, |(before, after)| {
                    crate::app::match_runtime::sim_tick::frames_completed(before, after)
                });
            result.last_frame_completed = completed > 0;
            result.completed_frames += completed;
            attempts += 1;
            if result.quit_requested
                || !simulation_allowed
                || !catch_up_allowed
                || *state.frontend.chrome.screen() != GameScreen::InGame
                || state.match_state.scenario_exit.is_some()
                || state.match_state.scenario_outcome.is_some()
                || Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                || crate::app::match_runtime::network_failure::pending(
                    state.frontend.chrome.screen(),
                    state.match_state.control.frame_stopped(),
                    &state.match_state.sim_runtime,
                )
                || !crate::app::match_runtime::frame_pacer::LocalFramePacer::permits_catch_up(
                    attempts,
                    started.elapsed(),
                    watcher_catching_up,
                )
                // A tick is running beside this thread: draw. Another pass
                // would only find it running; its end wakes the next one.
                || state.match_state.sim_runtime.is_lent()
            {
                break;
            }
            let Some(runtime) = state.match_state.sim_runtime.runtime() else {
                break;
            };
            let session = runtime.simulation.session();
            if before == Some((session.tick(), session.binary_frame())) {
                break;
            }
            let Some(live) = state
                .match_state
                .live_network
                .as_ref()
                .filter(|live| live.uses_sequenced_lockstep())
            else {
                // Main__ThrottleFrame (0x0055E160) polls its timer without
                // waiting for a refresh: run every frame already due, so an
                // interval shorter than one refresh keeps its native rate.
                let (game_speed, network_fps) =
                    crate::app::match_runtime::sim_tick::local_pacing_inputs(
                        &state.match_state.sim_runtime,
                        state.match_state.live_network.as_ref(),
                        state.match_state.match_presentation.in_game_options().game_speed as i32,
                    );
                if state.platform.frame_pacer.should_admit(
                    crate::app::match_runtime::frame_pacer::wall_clock_ms(),
                    game_speed,
                    network_fps,
                    false,
                ) {
                    continue;
                }
                break;
            };
            if !live.has_terminal_network_error() {
                let frame = session.binary_frame();
                let inputs = crate::app::match_runtime::sim_tick_driver::online_pacing_inputs(
                    &state.platform,
                    &state.diag.frame_step,
                    &state.match_state,
                    frame,
                    crate::app::match_runtime::frame_pacer::wall_clock_ms(),
                );
                if !state.platform.frame_pacer.admits_online_frame(
                    Instant::now(),
                    frame,
                    live.committed_frontier(),
                    inputs,
                    runtime.simulation.pending_network_wait(),
                ) {
                    break;
                }
            }
        }
        let deferred_visual_tail = state.platform.frame_pacer.take_watcher_tail_deferred();
        state.platform.frame_pacer.end_service();
        if any_watcher_catch_up && deferred_visual_tail {
            sim_tick_driver::finish_watcher_catch_up_burst(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
                result.completed_frames > 0,
            );
            result.watcher_burst_finished = true;
        }
        if restoring || any_watcher_catch_up {
            let still_catching_up = state.match_state.watcher_catching_up(
                crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32,
            );
            let still_restoring = state
                .match_state
                .live_network
                .as_ref()
                .is_some_and(|live| live.restoring_match())
                || still_catching_up;
            let profile = &state.settings;
            state.audio.mute_for_restore(
                still_restoring,
                f64::from(profile.sound_volume()),
                f64::from(profile.voice_volume()),
            );
            if !still_restoring
                && *state.frontend.chrome.screen() == GameScreen::InGame
                && !state.match_state.sim_runtime.is_lent()
                && state.match_state.sim_runtime.is_installed()
            {
                // Restore/catch-up just reached live speed and audio is unmuted:
                // redrive surviving loop handles (ambients, bomb ticks) on the
                // final captured presentation frame and reap vanished owners.
                crate::app::presentation::building_anim::drain_sound_events(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &mut state.match_state.presentation_mut(),
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    &state.settings,
                );
            }
        }
        crate::app::match_runtime::network_quality::observe_pass(
            &state.platform,
            state.frontend.chrome.screen(),
            matches!(
                state.movie_player.return_to(),
                Some(MovieReturn::RunningScenario)
            ),
            &state.match_state.sim_runtime,
            state.match_state.live_network.as_ref(),
            state.match_state.paused(),
            state.settings.vsync(),
            started,
            &mut state.match_state.network_quality,
        );
        result
    }

    /// The client modules' frame (`ui_modules::render_frame`) and the map
    /// button commands it returns. The fallback cell stays detached so local
    /// UI-module queries, effects and button commands never stamp canonical
    /// simulation state.
    fn run_ui_modules(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        renderer: &mut RendererState,
        diag: &mut DiagnosticsState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        maps: &mut Maps,
        match_state: &mut MatchState,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &mut Strings,
        audio: &mut AppAudioRuntime,
        persistence: &mut PersistenceState,
        settings: &mut RetailOptionsProfile,
        call: crate::app::ui_modules::FrameCall,
    ) {
        let _ui_modules = process_assets.shared_cell_dummy.detach();
        let module_commands = {
            let frontend = frontend.presentation_view(match_state.session_mode());
            let mut ctx = crate::app::ui_modules::UiModuleCtx {
                platform,
                config,
                renderer,
                diag,
                frontend,
                match_state: match_state.presentation_mut(),
                shell_rules,
                process_assets,
                strings,
                sfx_player: &mut audio.sfx_player,
                settings,
            };
            crate::app::ui_modules::render_frame(&mut ctx, call)
        };
        for command in module_commands {
            crate::app::in_game_dispatch::run_button_command(
                platform,
                config,
                renderer,
                diag,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                maps,
                match_state,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                command,
                false,
            );
        }
    }

    /// One retained production transaction. Catch-up repeats this owner,
    /// including transport, output consumers and terminal routing; it never
    /// repeats Logic inside a suspended frame or draws intermediate worlds.
    fn service_match_runtime_once(
        state: &mut AppState,
        run: &dyn crate::app::RunHost,
        simulation_allowed: bool,
        fast_catch_up_pass: bool,
        prefer_inline_lightweight: bool,
    ) -> RuntimeServiceResult {
        // A tick the simulation thread ran since the last pass ends here,
        // before anything in this pass reads or routes its result.
        sim_tick_driver::finish_threaded_frame(state);
        let choosing = state
            .match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.dropship_phase_active());
        state.match_state.scenario_elapsed_clock.count_from_battle(
            choosing,
            crate::app::match_runtime::frame_pacer::wall_clock_ms(),
        );
        if crate::app::dropship_driver::service(&mut state.match_state) {
            if state.match_state.menus.in_game_menu()
                == crate::ui::pause_menu::InGameMenuState::DropshipLoadout
            {
                let source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::enter_in_game_menu_state(
                    &mut state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &mut state.match_state,
                    source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.persistence,
                    &mut state.settings,
                    crate::ui::pause_menu::InGameMenuState::Closed,
                );
            } else {
                // The battle began under the in-game menu, which stays open.
                Self::start_battle_theme(
                    &state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                );
            }
        }
        crate::app::match_runtime::network_match_driver::say_player_is_here(&mut state.match_state);
        // The world is home until this pass lends the next tick: the client
        // modules get the frame a picture drawn beside the last one left owed,
        // unless the match is already ending.
        if state.match_state.scenario_exit.is_none()
            && !Self::local_outcome_exit_ready(&state.match_state)
            && !Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
        {
            Self::run_ui_modules(
                &mut state.platform,
                &state.config,
                &mut state.renderer,
                &mut state.diag,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &mut state.maps,
                &mut state.match_state,
                &state.shell_rules,
                &state.process_assets,
                &mut state.strings,
                &mut state.audio,
                &mut state.persistence,
                &mut state.settings,
                crate::app::ui_modules::FrameCall::BeforeTick,
            );
        }
        let mut main_tick_admitted = false;
        // GScreen Input reads the current native frame parity but does not
        // advance it. Hidden background service still owns Input while the
        // match runs; the focus-freeze sleep path and shell do not.
        let network_wait_pending = state
            .match_state
            .sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.pending_network_wait());
        let in_game = *state.frontend.chrome.screen() == GameScreen::InGame;
        // An online lobby that offers `chat_box` turns the chat box on in its matches.
        let lobby_chat_box = state
            .frontend
            .wol
            .as_ref()
            .is_some_and(crate::app::shell_wol::WolVisit::chat_box_in_match);
        state.match_state.messages.set_lobby_chat_box(lobby_chat_box);
        // Wait_For_Players still enters GScreen Input at 0x006485B7 and
        // 0x00649827; repeated services read the same binary-frame parity.
        let input_is_active = in_game
            && (!crate::app::state::focus_freeze_active(&state.platform, &state.match_state)
                || Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                || network_wait_pending);
        let input_frame = input_is_active.then(|| {
            state
                .match_state
                .sim_runtime
                .runtime()
                .map(|rt| rt.simulation.session().binary_frame())
        });
        let screen_shake_offset = if in_game {
            let paused_render_path = state.match_state.menus.is_open();
            Some(
                state
                    .match_state
                    .match_presentation
                    .effects_mut().screen_shake_mut()
                    .service_offset_snapshot(input_frame.flatten(), paused_render_path),
            )
        } else {
            None
        };
        #[cfg(feature = "telemetry-dashboard")]
        if !fast_catch_up_pass {
            crate::app::telemetry_capture::synchronize_observer(
                &mut state.diag,
                &mut state.match_state,
            );
        }
        if !fast_catch_up_pass {
            let tactical_viewport = crate::app::input::camera::tactical_viewport_px(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                state.match_state.match_presentation.sidebar_layout_spec(),
                &state.settings,
            );
            let facts = state.match_state.cheat_admission_facts();
            let fresh_skirmish = state.match_state.startup.offline_launch().is_some();
            let streamer_paused = state.match_state.paused()
                || crate::app::state::focus_freeze_active(&state.platform, &state.match_state);
            let cheat_theme = match crate::app::presentation::sidebar_render::current_sidebar_theme(
                state.match_state.presentation_view(),
                state.match_state.sim_runtime.rules(),
            ) {
                crate::render::sidebar_chrome::SidebarTheme::Soviet => {
                    crate::app::cheat_panel::CheatPanelTheme::Soviet
                }
                crate::render::sidebar_chrome::SidebarTheme::Yuri => {
                    crate::app::cheat_panel::CheatPanelTheme::Yuri
                }
                crate::render::sidebar_chrome::SidebarTheme::Allied => {
                    crate::app::cheat_panel::CheatPanelTheme::Allied
                }
            };
            let watching_whole_map = state.match_state.watching_whole_map();
            #[cfg(feature = "debug-tools")]
            let extra_debug_active = state.diag.telemetry_active();
            #[cfg(not(feature = "debug-tools"))]
            let extra_debug_active = false;
            #[cfg(feature = "telemetry-dashboard")]
            let spectator_map_view = state.diag.map_view.is_active();
            #[cfg(not(feature = "telemetry-dashboard"))]
            let spectator_map_view = false;
            let (
                sim_runtime,
                match_diagnostics,
                input,
                house_colors,
                sidebar_gadgets,
                sandbox_full_visibility,
                panel,
                cheat_rpc,
            ) = state.match_state.cheat_service_parts_mut();
            // A series started from the pause menu opts in only for that series.
            // Prepare the new round before restoring its roster and connection.
            let rematch = if !matches!(state.frontend.chrome.screen(), GameScreen::Loading)
                && !sim_runtime.is_lent()
                && !sim_runtime.has_pending_job_result()
            {
                state.loading.take_audience_rematch().filter(|_| {
                    in_game
                        && fresh_skirmish
                        && !spectator_map_view
                        && crate::app::cheat_panel_runtime::viewer_gifts_available(
                            state.frontend.chrome.screen(),
                            facts,
                            sim_runtime,
                        )
                })
            } else {
                None
            };
            if rematch.is_some() && !state.settings.viewer_gifts() {
                panel.open_gifts_for_match();
            }
            crate::app::cheat_panel_runtime::service(
                &mut state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                tactical_viewport,
                facts,
                cheat_theme,
                sim_runtime,
                match_diagnostics,
                input,
                house_colors,
                sidebar_gadgets,
                sandbox_full_visibility,
                watching_whole_map,
                panel,
                &state.strings,
                &state.settings,
                extra_debug_active,
                spectator_map_view,
                cheat_rpc,
                state
                    .config
                    .game_config()
                    .map(|cfg| cfg.paths.settings_dir()),
                streamer_paused,
                fresh_skirmish,
            );
            if let Some(series) = rematch {
                panel.resume_audience(series);
            }
            if state.match_state.menus.in_game_menu()
                == crate::ui::pause_menu::InGameMenuState::GameControls
            {
                crate::app::menus_driver::refresh_panel_controls(
                    state.frontend.chrome.screen(),
                    &mut state.match_state,
                    &state.settings,
                );
            }
        }
        #[cfg(feature = "debug-tools")]
        if !fast_catch_up_pass {
            let scenario_exit_or_outcome = state.match_state.scenario_exit.is_some()
                || state.match_state.scenario_outcome.is_some();
            let live_network_present = state.match_state.live_network.is_some();
            let frame_stopped = state.match_state.control.frame_stopped();
            let other_paused = state.match_state.paused_excluding_debug_pause();
            let (sandbox_full_visibility, debug_pause) =
                state.match_state.control.debug_toggles_mut();
            let mut ctx = crate::app::debug_tools::DebugToolsContext {
                frame_pacer: &mut state.platform.frame_pacer,
                diag: &mut state.diag,
                screen: state.frontend.chrome.screen(),
                session: &state.match_state.session,
                live_network_present,
                sim_runtime: &mut state.match_state.sim_runtime,
                match_diagnostics: &mut state.match_state.match_diagnostics,
                scenario_exit_or_outcome,
                frame_stopped,
                sandbox_full_visibility,
                debug_pause,
                other_paused,
            };
            crate::app::debug_tools::service(&mut ctx);
        }
        // HouseClass keeps simulating for SavourDelay, then blocks on the
        // current outcome Vox before it raises the victory/defeat exit global.
        // Drive that gate before deciding whether another sim frame is legal.
        let scenario_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        if state.match_state.match_diagnostics.is_replay_playback() {
            // Playback never services lobby/relay or routes recorded EXIT and
            // outcomes into live teardown. Keep the final battlefield visible.
            #[cfg(target_os = "android")]
            {
                let _mobile_hud = state.process_assets.shared_cell_dummy.detach();
                loop {
                    let step = {
                        let frontend = state
                            .frontend
                            .presentation_view(state.match_state.session_mode());
                        let mut ctx = crate::app::mobile_hud::MobileHudCtx {
                            platform: &state.platform,
                            config: &state.config,
                            renderer: &mut state.renderer,
                            diag: &state.diag,
                            frontend,
                            match_state: state.match_state.presentation_mut(),
                            shell_rules: &state.shell_rules,
                            process_assets: &state.process_assets,
                            strings: &state.strings,
                            sfx_player: &mut state.audio.sfx_player,
                            settings: &state.settings,
                        };
                        crate::app::mobile_hud::step_next_command(&mut ctx)
                    };
                    let Some(step) = step else {
                        break;
                    };
                    match step {
                        crate::app::mobile_hud::HudStep::Chat(line) => {
                            crate::app::input_driver::chat_send_line(state, &line);
                        }
                        crate::app::mobile_hud::HudStep::Click(button) => {
                            use winit::event::ElementState;
                            crate::app::input_driver::handle_mouse_input(
                                state,
                                button,
                                ElementState::Pressed,
                            );
                            crate::app::input_driver::handle_mouse_input(
                                state,
                                button,
                                ElementState::Released,
                            );
                        }
                        crate::app::mobile_hud::HudStep::Action(dispatch) => {
                            if let Some(kind) =
                                crate::app::in_game_dispatch::apply_mobile_hud_dispatch(
                                    &mut state.platform,
                                    &state.config,
                                    &mut state.renderer,
                                    &state.diag,
                                    &mut state.shell_art,
                                    &mut state.frontend,
                                    &mut state.dialogs,
                                    &state.shell_layout,
                                    &mut state.maps,
                                    &mut state.match_state,
                                    &state.shell_rules,
                                    &state.process_assets,
                                    &mut state.strings,
                                    &mut state.audio,
                                    &state.persistence,
                                    &mut state.settings,
                                    dispatch,
                                )
                            {
                                let frontend = state
                                    .frontend
                                    .presentation_view(state.match_state.session_mode());
                                let mut ctx = crate::app::mobile_hud::MobileHudCtx {
                                    platform: &state.platform,
                                    config: &state.config,
                                    renderer: &mut state.renderer,
                                    diag: &state.diag,
                                    frontend,
                                    match_state: state.match_state.presentation_mut(),
                                    shell_rules: &state.shell_rules,
                                    process_assets: &state.process_assets,
                                    strings: &state.strings,
                                    sfx_player: &mut state.audio.sfx_player,
                                    settings: &state.settings,
                                };
                                crate::app::mobile_hud::keep_category(&mut ctx, &kind);
                            }
                        }
                    }
                }
                let begin_held_box_press = {
                    let frontend = state
                        .frontend
                        .presentation_view(state.match_state.session_mode());
                    let mut ctx = crate::app::mobile_hud::MobileHudCtx {
                        platform: &state.platform,
                        config: &state.config,
                        renderer: &mut state.renderer,
                        diag: &state.diag,
                        frontend,
                        match_state: state.match_state.presentation_mut(),
                        shell_rules: &state.shell_rules,
                        process_assets: &state.process_assets,
                        strings: &state.strings,
                        sfx_player: &mut state.audio.sfx_player,
                        settings: &state.settings,
                    };
                    crate::app::mobile_hud::finish_tick(&mut ctx)
                };
                if begin_held_box_press {
                    crate::app::input_driver::handle_mouse_input(
                        state,
                        winit::event::MouseButton::Left,
                        winit::event::ElementState::Pressed,
                    );
                }
            }
            #[cfg(target_os = "android")]
            if let Some(request) = crate::app::mobile_hud::take_leave_request() {
                match request {
                    crate::app::mobile_hud::LeaveRequest::Replay => {
                        if state.frontend.replays.playing() {
                            Self::replays(state, crate::app::shell_driver::ReplaysStep::Return);
                        } else {
                            run.exit();
                            return RuntimeServiceResult {
                                quit_requested: true,
                                main_tick_admitted,
                                screen_shake_offset,
                                ..Default::default()
                            };
                        }
                    }
                    crate::app::mobile_hud::LeaveRequest::Watching => {
                        if let Some(live) = state.match_state.live_network.as_mut() {
                            live.keep_running_for_exit();
                        }
                    }
                }
            }
            crate::app::match_runtime::sim_tick_driver::pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.movie_player,
                &state.match_state,
                &state.process_assets,
                state.loading.leased_assets(),
                &mut state.audio,
                &state.settings,
                &state.random,
                scenario_now_ms,
                None,
            );
            let still_in_game = *state.frontend.chrome.screen() == GameScreen::InGame;
            if still_in_game && simulation_allowed {
                crate::app::match_runtime::restore::pump_replay_seek(
                    &mut state.platform, &state.renderer, &state.diag, &state.frontend,
                    &mut state.match_state, &state.process_assets, &state.shell_rules,
                    &state.strings, &mut state.audio, &state.settings,
                );
                main_tick_admitted =
                    sim_tick_driver::advance_in_game_runtime(state, scenario_now_ms, false, false);
            }
            return RuntimeServiceResult {
                main_tick_admitted,
                screen_shake_offset: still_in_game.then_some(screen_shake_offset).flatten(),
                ..Default::default()
            };
        }
        // Before the service pass, which then sends it at once.
        crate::app::lan_service_driver::send_teammate_cursor(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.settings,
            &mut state.match_state,
        );
        crate::app::lan_service_driver::poll(state, scenario_now_ms);
        crate::app::match_runtime::narrative_driver::service(state, scenario_now_ms);
        crate::app::online_driver::stage_result_event(
            state,
            crate::app::match_runtime::stage_result::StageEvent::Poll {
                now_ms: scenario_now_ms,
            },
        );
        Self::poll_external_launch_progress(
            &mut state.external_launch,
            state.frontend.chrome.screen(),
            &state.match_state,
        );
        Self::poll_spawn_actions(state);
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        {
            let _mobile_hud = state.process_assets.shared_cell_dummy.detach();
            loop {
                let step = {
                    let frontend = state
                        .frontend
                        .presentation_view(state.match_state.session_mode());
                    let mut ctx = crate::app::mobile_hud::MobileHudCtx {
                        platform: &state.platform,
                        config: &state.config,
                        renderer: &mut state.renderer,
                        diag: &state.diag,
                        frontend,
                        match_state: state.match_state.presentation_mut(),
                        shell_rules: &state.shell_rules,
                        process_assets: &state.process_assets,
                        strings: &state.strings,
                        sfx_player: &mut state.audio.sfx_player,
                        settings: &state.settings,
                    };
                    crate::app::mobile_hud::step_next_command(&mut ctx)
                };
                let Some(step) = step else {
                    break;
                };
                match step {
                    crate::app::mobile_hud::HudStep::Chat(line) => {
                        crate::app::input_driver::chat_send_line(state, &line);
                    }
                    crate::app::mobile_hud::HudStep::Click(button) => {
                        use winit::event::ElementState;
                        crate::app::input_driver::handle_mouse_input(
                            state,
                            button,
                            ElementState::Pressed,
                        );
                        crate::app::input_driver::handle_mouse_input(
                            state,
                            button,
                            ElementState::Released,
                        );
                    }
                    crate::app::mobile_hud::HudStep::Action(dispatch) => {
                        if let Some(kind) =
                            crate::app::in_game_dispatch::apply_mobile_hud_dispatch(
                                &mut state.platform,
                                &state.config,
                                &mut state.renderer,
                                &state.diag,
                                &mut state.shell_art,
                                &mut state.frontend,
                                &mut state.dialogs,
                                &state.shell_layout,
                                &mut state.maps,
                                &mut state.match_state,
                                &state.shell_rules,
                                &state.process_assets,
                                &mut state.strings,
                                &mut state.audio,
                                &state.persistence,
                                &mut state.settings,
                                dispatch,
                            )
                        {
                            let frontend = state
                                .frontend
                                .presentation_view(state.match_state.session_mode());
                            let mut ctx = crate::app::mobile_hud::MobileHudCtx {
                                platform: &state.platform,
                                config: &state.config,
                                renderer: &mut state.renderer,
                                diag: &state.diag,
                                frontend,
                                match_state: state.match_state.presentation_mut(),
                                shell_rules: &state.shell_rules,
                                process_assets: &state.process_assets,
                                strings: &state.strings,
                                sfx_player: &mut state.audio.sfx_player,
                                settings: &state.settings,
                            };
                            crate::app::mobile_hud::keep_category(&mut ctx, &kind);
                        }
                    }
                }
            }
            let begin_held_box_press = {
                let frontend = state
                    .frontend
                    .presentation_view(state.match_state.session_mode());
                let mut ctx = crate::app::mobile_hud::MobileHudCtx {
                    platform: &state.platform,
                    config: &state.config,
                    renderer: &mut state.renderer,
                    diag: &state.diag,
                    frontend,
                    match_state: state.match_state.presentation_mut(),
                    shell_rules: &state.shell_rules,
                    process_assets: &state.process_assets,
                    strings: &state.strings,
                    sfx_player: &mut state.audio.sfx_player,
                    settings: &state.settings,
                };
                crate::app::mobile_hud::finish_tick(&mut ctx)
            };
            if begin_held_box_press {
                crate::app::input_driver::handle_mouse_input(
                    state,
                    winit::event::MouseButton::Left,
                    winit::event::ElementState::Pressed,
                );
            }
        }
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        if let Some(request) = crate::app::mobile_hud::take_leave_request() {
            match request {
                crate::app::mobile_hud::LeaveRequest::Replay => {
                    if state.frontend.replays.playing() {
                        Self::replays(state, crate::app::shell_driver::ReplaysStep::Return);
                    } else {
                        run.exit();
                        return RuntimeServiceResult {
                            quit_requested: true,
                            main_tick_admitted,
                            screen_shake_offset,
                            ..Default::default()
                        };
                    }
                }
                crate::app::mobile_hud::LeaveRequest::Watching => {
                    if let Some(live) = state.match_state.live_network.as_mut() {
                        live.keep_running_for_exit();
                    }
                }
            }
        }
        // Resume receipts must release only the relay clock hold even while
        // focus or a local modal prevents another simulation transaction.
        state
            .match_state
            .sync_multiplayer_pause_clock(scenario_now_ms);
        if crate::app::match_runtime::network_failure::pending(
            state.frontend.chrome.screen(),
            state.match_state.control.frame_stopped(),
            &state.match_state.sim_runtime,
        ) {
            // ExecuteDoList64CD0C blocks inside ShellMessageBox5D3490. Its
            // message pump still reaches Network_ServiceLoop48D080/audio,
            // while Main_Tick's terminal tests and frame tail wait for Stop.
            crate::app::match_runtime::network_failure::show(
                &state.platform,
                &mut state.dialogs,
                &state.match_state.sim_runtime,
                &mut state.match_state.input,
                &mut state.match_state.match_presentation,
                &mut state.match_state.network_failure,
            );
            crate::app::match_runtime::sim_tick_driver::pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.movie_player,
                &state.match_state,
                &state.process_assets,
                state.loading.leased_assets(),
                &mut state.audio,
                &state.settings,
                &state.random,
                scenario_now_ms,
                None,
            );
            let frame_stopped = state.match_state.control.frame_stopped();
            let session_mode = state.match_state.session_mode();
            if let Some(problem_line) =
                crate::app::match_runtime::network_failure::take_acknowledged(
                    &state.frontend.mods,
                    &mut state.dialogs,
                    &state.match_state.sim_runtime,
                    session_mode,
                    frame_stopped,
                    &mut state.match_state.network_failure,
                    &state.process_assets,
                    &state.strings,
                    state.external_launch.is_external(),
                )
            {
                if let Some(line) = problem_line {
                    crate::app::shell_wol::hold_problem_line(state.frontend.wol.as_mut(), line);
                }
                // A stopped frame has no suspended native frame to finish and
                // its world must not run again: Stop goes straight to the shell.
                if !frame_stopped {
                    main_tick_admitted = sim_tick_driver::resume_interrupted_frame(
                        state,
                        sim_tick::InterruptedFrame::ChecksumModal,
                    )
                    .unwrap_or(false);
                    // Main_Tick55DE4F..55DE71 and Main_Game55CFD0 retain their
                    // independent restart/EXIT/outcome priority after the modal.
                    Self::consume_scenario_restart_request(state);
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    Self::consume_executed_abort_exit(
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
                        &mut state.external_launch,
                        scenario_now_ms,
                    );
                    crate::app::match_runtime::sim_tick_driver::drive_local_player_outcome_exit(
                        state,
                        scenario_now_ms,
                    );
                    Self::drive_scenario_exit(state, scenario_now_ms);
                }
                // A stopped frame leaves no exit or outcome to drive: Stop
                // always returns to the shell, or the box would reopen.
                if matches!(state.frontend.chrome.screen(), GameScreen::InGame)
                    && (frame_stopped
                        || (state.match_state.scenario_exit.is_none()
                            && state.match_state.scenario_outcome.is_none()))
                {
                    // ProcessNetwork6475F0 clears GameActive at64826F;
                    // Main_Game55D347 returns directly to shell cleanup.
                    // This is the same route as WaitPass::Leave, without an
                    // EXIT command or BattleControlTerminated686570.
                    Self::return_disconnected_to_main_menu(state);
                }
            }
            return RuntimeServiceResult {
                main_tick_admitted,
                screen_shake_offset,
                ..Default::default()
            };
        }
        if Self::house_outcome_wait_pending(&state.match_state.sim_runtime) {
            // The native House wait services Network_ServiceLoop/audio before
            // continuing this same House. Keep that service live while later
            // House callbacks and MainTick's termination router remain held.
            crate::app::match_runtime::sim_tick_driver::pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.movie_player,
                &state.match_state,
                &state.process_assets,
                state.loading.leased_assets(),
                &mut state.audio,
                &state.settings,
                &state.random,
                scenario_now_ms,
                None,
            );
            main_tick_admitted =
                sim_tick_driver::advance_in_game_runtime(state, scenario_now_ms, false, false);
            if !Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                && !crate::app::match_runtime::network_failure::pending(
                    state.frontend.chrome.screen(),
                    state.match_state.control.frame_stopped(),
                    &state.match_state.sim_runtime,
                )
            {
                Self::consume_scenario_restart_request(state);
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::consume_executed_abort_exit(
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
                    &mut state.external_launch,
                    scenario_now_ms,
                );
                crate::app::match_runtime::sim_tick_driver::drive_local_player_outcome_exit(
                    state,
                    scenario_now_ms,
                );
                Self::drive_scenario_exit(state, scenario_now_ms);
            }
            return RuntimeServiceResult {
                main_tick_admitted,
                screen_shake_offset,
                ..Default::default()
            };
        }
        // Main_Tick55DE4F skips the frame while the restart byte is set and
        // Main_Game's router55CFD0 takes it before EXIT.
        Self::consume_scenario_restart_request(state);
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        Self::consume_executed_abort_exit(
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
            &mut state.external_launch,
            scenario_now_ms,
        );
        crate::app::match_runtime::sim_tick_driver::drive_local_player_outcome_exit(
            state,
            scenario_now_ms,
        );

        // The native victory/defeat handlers synchronously finish their audio
        // teardown before entering the score dialog. Drive the equivalent
        // sequence before either another sim frame or the destination screen.
        Self::drive_scenario_exit(state, scenario_now_ms);

        // Drive the graceful quit wait (started on Exit-confirm OK). It
        // (`0x0052E79C..0x0052E7E4`) holds while Theme `Still_Playing` and then
        // `VoxClass::PumpAndCheckActive @ 0x007529E0` both answer yes.
        if state.frontend.quit_cascade.is_some() {
            let now = Instant::now();
            let waiting = state.audio.theme_still_playing()
                && match (
                    &mut state.audio.sfx_player,
                    state.process_assets.manager(),
                    state.process_assets.audio_catalog(),
                ) {
                    (Some(sfx), Some(assets), Some(catalog)) => {
                        sfx.pump_and_check_voices(catalog.eva(), assets, catalog.index())
                    }
                    _ => false,
                };
            let finished = state
                .frontend
                .quit_cascade
                .as_ref()
                .expect("cascade present")
                .finished(now, waiting);
            if finished {
                // `Stop(0)` (`0x0052E7EC`) finds nothing active after the
                // `Stop(1)` that began the wait; the exit ends any fade tail.
                state.audio.stop_theme();
                state.frontend.quit_cascade = None;
                // Browser launchers receive the report after network cleanup,
                // immediately before their engine exits.
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                if state.external_launch.is_external() {
                    Self::finish_browser_external_launch(state, None);
                    // The browser's frames always come from winit's loop.
                    if let Some(event_loop) = run.event_loop() {
                        Self::poll_browser_exit(state, event_loop);
                    }
                    return RuntimeServiceResult {
                        quit_requested: true,
                        main_tick_admitted,
                        screen_shake_offset,
                        ..Default::default()
                    };
                }
                // A Back just before Quit can still be logging out.
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                if Self::begin_network_goodbye(state) {
                    return RuntimeServiceResult {
                        quit_requested: true,
                        main_tick_admitted,
                        screen_shake_offset,
                        ..Default::default()
                    };
                }
                run.exit();
                return RuntimeServiceResult {
                    quit_requested: true,
                    main_tick_admitted,
                    screen_shake_offset,
                    ..Default::default()
                };
            }
        }

        // The audio service pass. gamemd drives `AudioSystem::Pump @
        // 0x00406F70` from `Network_ServiceLoop @ 0x0048D080`, which the main
        // tick, the network modes' frame throttler (`Main::ThrottleFrame @
        // 0x0055E160` skips it in `g_GameMode` 0 and 5), the modal dialog
        // pump, the shell dialog loop and the loading screens all reach — so
        // the sound arbiter, the EVA queue and `ThemeClass::AI` keep being
        // serviced on the main menu, behind a pause or an open menu. It
        // therefore sits here, outside every screen and simulation gate, and
        // carries its own `> 33 ms` rate limit. Offline, the running match
        // pumps inside Main_Tick instead, and a parked window not at all;
        // this pass then keeps only the outputs.
        let main_tick_pumps_audio = crate::app::match_runtime::sim_tick_driver::main_tick_owns_audio_pump(
            state.frontend.chrome.screen(),
            &state.match_state,
            simulation_allowed,
        );
        if !fast_catch_up_pass {
            if main_tick_pumps_audio {
                crate::app::match_runtime::sim_tick_driver::service_audio_outputs(
                    state.frontend.chrome.screen(),
                    &state.match_state,
                    &mut state.audio,
                    scenario_now_ms,
                );
            } else {
                crate::app::match_runtime::sim_tick_driver::pump_audio_service(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &state.movie_player,
                    &state.match_state,
                    &state.process_assets,
                    state.loading.leased_assets(),
                    &mut state.audio,
                    &state.settings,
                    &state.random,
                    scenario_now_ms,
                    None,
                );
            }
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let frontend_view = state
                .frontend
                .presentation_view(state.match_state.session_mode());
            crate::app::radar_movie::service(
                &state.platform,
                &state.renderer,
                &state.diag,
                frontend_view,
                &mut state.match_state.presentation_mut(),
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
                scenario_now_ms,
            );
            crate::app::commander_feedback::service(
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.match_state.presentation_mut(),
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &mut state.audio,
                &state.settings,
                scenario_now_ms,
            );
        }

        // Deactivated windows do not simulate when `pause_on_focus_loss` is
        // configured. gamemd parks its main tick in a sleep-and-network-only
        // loop while the app is not the foreground, so the world is exactly
        // where the player left it on Alt+Tab return; the default keeps the
        // match running behind other windows instead. The gate sits at the
        // call site, not inside the runtime, so a focus edge never re-anchors
        // the frame pacer on its own.
        let network_frame_pending = state
            .match_state
            .sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.pending_network_wait());
        // Main_Game48CE8A..48CEA8 runs the router 55CFD0 after every
        // Main_Tick and leaves the loop once it routes, so no frame follows a
        // published result. One the router leaves waiting for a commander
        // clip keeps the world on that frame, as headless and replay runs do.
        if matches!(state.frontend.chrome.screen(), GameScreen::InGame)
            && (network_frame_pending
                || (simulation_allowed
                    && !crate::app::state::focus_freeze_active(
                        &state.platform,
                        &state.match_state,
                    )
                    && state.match_state.scenario_exit.is_none()
                    && state.match_state.scenario_outcome.is_none()
                    && !Self::local_outcome_exit_ready(&state.match_state)))
        {
            let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            // Wait_For_Players runs inside the frame's network service, ahead
            // of the frame it holds back.
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let pass = crate::app::match_runtime::network_match_driver::service_wait(
                &state.platform,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.dialogs,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.strings,
                &mut sounds,
                &state.settings,
                now_ms,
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
            if pass == crate::app::match_runtime::network_match::WaitPass::Leave {
                Self::leave_network_wait_to_main_menu(state);
                return RuntimeServiceResult {
                    main_tick_admitted,
                    screen_shake_offset,
                    ..Default::default()
                };
            }
            main_tick_admitted = sim_tick_driver::advance_in_game_runtime(
                state,
                now_ms,
                main_tick_pumps_audio,
                prefer_inline_lightweight,
            );
            if Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                || crate::app::match_runtime::network_failure::pending(
                    state.frontend.chrome.screen(),
                    state.match_state.control.frame_stopped(),
                    &state.match_state.sim_runtime,
                )
            {
                return RuntimeServiceResult {
                    main_tick_admitted,
                    screen_shake_offset,
                    ..Default::default()
                };
            }
            // EventClass EXIT is dispatched at the simulation tail. Consume
            // its terminal edge before any outcome route can claim teardown.
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            Self::consume_executed_abort_exit(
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
                &mut state.external_launch,
                now_ms,
            );
            // The House's own Vox wait has finished before its result request.
            // Route the retained request after all remaining frame callbacks.
            crate::app::match_runtime::sim_tick_driver::drive_local_player_outcome_exit(state, now_ms);
            Self::drive_scenario_exit(state, now_ms);
        }
        #[cfg(feature = "telemetry-dashboard")]
        if !fast_catch_up_pass {
            crate::app::telemetry_capture::publish_if_due(
                &state.platform,
                &state.renderer,
                &mut state.diag,
                &mut state.match_state,
                state.frontend.chrome.screen(),
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
            );
        }
        RuntimeServiceResult {
            quit_requested: false,
            main_tick_admitted,
            screen_shake_offset,
            ..Default::default()
        }
    }

    /// The next canonical frame and the committed frontier while that frame
    /// is due now, so the draw may wait for it (`defer_online_render`).
    /// The render continuation is allowed only outside every focus freeze,
    /// exact-step and terminal path and every modal that holds the match; an
    /// open in-game menu does not. The sequencer remains frame authority. A
    /// visible window without focus still catches up: it takes no player
    /// input, and skipping its draws changes no simulation state.
    pub(super) fn next_online_render_frame(
        platform: &PlatformState,
        frame_step: &DebugFrameStep,
        frontend: &FrontendState,
        match_state: &MatchState,
    ) -> Option<(u32, u32)> {
        if *frontend.chrome.screen() != GameScreen::InGame
            || platform.focus.window_hidden()
            || crate::app::state::focus_freeze_active(platform, match_state)
            || match_state.paused_besides_menus()
            || frame_step.requested()
            || frontend.main_menu.shell_message_box().is_some()
            || frontend.quit_cascade.is_some()
            || match_state.scenario_exit.is_some()
            || match_state.scenario_outcome.is_some()
            || Self::house_outcome_wait_pending(&match_state.sim_runtime)
            || crate::app::match_runtime::network_failure::pending(
                frontend.chrome.screen(),
                match_state.control.frame_stopped(),
                &match_state.sim_runtime,
            )
            || match_state.network_wait.dialog_open()
            || match_state.match_diagnostics.is_replay_playback()
        {
            return None;
        }
        let live = match_state
            .live_network
            .as_ref()
            .filter(|live| live.uses_sequenced_lockstep() && !live.has_terminal_network_error())?;
        let sim = &match_state.sim_runtime.runtime()?.simulation;
        if sim.session().scenario_paused()
            || sim.pending_network_wait()
            || sim.pending_network_interruption().is_some()
            || sim.pending_network_failure().is_some()
        {
            return None;
        }
        let frame = sim.session().binary_frame();
        let frontier = live.committed_frontier();
        if let Some(inputs) =
            crate::app::match_runtime::sim_tick_driver::online_pacing_inputs(
                platform,
                frame_step,
                match_state,
                frame,
                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
            )
            && !platform.frame_pacer.online_frame_due(
                Instant::now(),
                frame,
                frontier,
                inputs.timing,
                inputs.recovery.is_some(),
            )
        {
            return None;
        }
        (frame > 0).then_some((frame, frontier))
    }

    /// Whether a catching-up watcher has at least one committed online frame
    /// waiting to simulate, outside every modal, focus-freeze, exact-step and
    /// terminal path. Unlike [`Self::next_online_render_frame`], this stays
    /// true while hidden/minimised and across a pull's final turn frames whose
    /// steady-state playout deadline lies in the future, so the event loop
    /// keeps polling catch-up slices without sleeping between them.
    pub(super) fn watcher_has_catch_up_frame(
        platform: &PlatformState,
        frame_step: &DebugFrameStep,
        frontend: &FrontendState,
        match_state: &MatchState,
        persistence: &crate::app::persistence::state::PersistenceState,
        now_ms: u32,
    ) -> bool {
        if !match_state.watcher_catching_up(now_ms)
            || *frontend.chrome.screen() != GameScreen::InGame
            || persistence.pending_load.is_some()
            || !match_state.startup.admits_ordinary_tick()
            || match_state.control.frame_stopped()
            || crate::app::state::focus_freeze_active(platform, match_state)
            || match_state.paused()
            || frame_step.requested()
            || frontend.main_menu.keyboard_dialog().is_some()
            || frontend.main_menu.shell_message_box().is_some()
            || frontend.quit_cascade.is_some()
            || match_state.scenario_exit.is_some()
            || match_state.scenario_outcome.is_some()
            || Self::local_outcome_exit_ready(match_state)
            || Self::house_outcome_wait_pending(&match_state.sim_runtime)
            || crate::app::match_runtime::network_failure::pending(
                frontend.chrome.screen(),
                match_state.control.frame_stopped(),
                &match_state.sim_runtime,
            )
            || match_state.network_wait.dialog_open()
            || match_state.match_diagnostics.is_replay_playback()
        {
            return false;
        }
        let Some(live) = match_state
            .live_network
            .as_ref()
            .filter(|live| live.uses_sequenced_lockstep() && !live.has_terminal_network_error())
        else {
            return false;
        };
        let Some(sim) = match_state
            .sim_runtime
            .runtime()
            .map(|rt| &rt.simulation)
        else {
            return false;
        };
        if sim.session().scenario_paused()
            || sim.pending_network_wait()
            || sim.pending_network_interruption().is_some()
            || sim.pending_network_failure().is_some()
        {
            return false;
        }
        let frame = sim.session().binary_frame();
        frame > 0 && frame <= live.committed_frontier()
    }

    /// The installed online transport still needs its RTT, load and Ready
    /// serviced before the hidden in-game loop can take over.
    pub(super) fn online_start_runs_while_hidden(
        platform: &PlatformState,
        match_state: &MatchState,
    ) -> bool {
        platform.focus.window_hidden()
            && match_state.live_network.is_none()
            && crate::app::lan_service::has_online_relay_route(
                match_state.lan_service.as_ref(),
                match_state.live_network.as_ref(),
            )
    }

    /// Keep transport live during campaign stage voting and handoff as well
    /// as during an active match or a synchronized fullscreen cutscene.
    pub(super) fn match_runs_while_hidden(
        platform: &PlatformState,
        frontend: &FrontendState,
        movie_player: &MoviePlayer<MovieReturn>,
        match_state: &MatchState,
    ) -> bool {
        crate::app::match_runtime::narrative_driver::owns_fullscreen(
            movie_player,
            &match_state.match_presentation,
        ) || match_screen_runs_while_hidden(
            frontend.chrome.screen(),
            match_state.session.campaign_result().is_some(),
            || {
                Self::house_outcome_wait_pending(&match_state.sim_runtime)
                    || !crate::app::state::focus_freeze_active(platform, match_state)
            },
        )
    }

    /// Poll random-map generation and paint the Skirmish shell (or its
    /// Choose Map / Random Map / Setups overlay).
    fn render_skirmish_page(
        state: &mut AppState,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
    ) -> Result<()> {
        let changed = Self::random_map(state, crate::app::shell_driver::RandomMapStep::Poll);
        if changed || state.frontend.skirmish_aux.random_map_generation().is_some() {
            state.platform.window.request_redraw();
        }
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let cursor_ctx = crate::app::shell_cursor_context::cursor_context(
            &state.platform,
            &state.renderer,
            &state.shell_art,
            &state.frontend,
            &state.movie_player,
            &state.movies,
            &state.shell_layout,
            &state.match_state,
            rules,
            &state.settings,
            &state.saved_games,
        );
        let exit_wave = crate::app::frontend::shell_transition::skirmish_slide_target(
            &state.frontend.skirmish_shell_state,
        )
        .and_then(|kind| {
            crate::app::frontend::shell_transition::shell_exit_wave(
                &state.frontend.shell_exit,
                kind,
            )
        })
        .cloned();
        crate::app::frontend::skirmish_shell_render::render_skirmish_shell(
            &mut state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            &state.frontend.mods,
            exit_wave,
            &mut state.dialogs,
            &state.shell_layout,
            &mut state.maps,
            &mut state.match_state.input,
            &state.match_state.match_presentation,
            cursor_ctx,
            rules,
            &state.process_assets,
            &state.strings,
            &state.settings,
            encoder,
            destination,
        )?;
        Ok(())
    }

    /// The active-game shell `page` into `destination`.
    fn render_in_game_shell(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        shell_art: &ShellArt,
        frontend: &FrontendState,
        dialogs: &DialogController,
        shell_layout: &ShellLayout,
        maps: &Maps,
        movie_player: &MoviePlayer<MovieReturn>,
        movies: &MoviesPage,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        strings: &Strings,
        settings: &RetailOptionsProfile,
        saved_games: &SavedGamesPage,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        page: ScreenPage,
    ) -> Result<()> {
        use crate::app::frontend::skirmish_shell_render as shell;
        use crate::ui::pause_menu::InGameMenuState;
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        );
        let cursor_ctx = crate::app::shell_cursor_context::cursor_context(
            platform,
            renderer,
            shell_art,
            frontend,
            movie_player,
            movies,
            shell_layout,
            match_state,
            rules,
            settings,
            saved_games,
        );
        match page {
            ScreenPage::InGameShell(InGameMenuState::DropshipLoadout) => {
                // Drawn by the dedicated frame branch below.
                Ok(())
            }
            ScreenPage::InGameShell(InGameMenuState::Menu | InGameMenuState::GameControls) => {
                let buttons = crate::app::input::pause_menu::button_states(
                    platform,
                    &match_state.sim_runtime,
                    &match_state.match_presentation,
                    match_state.live_network.as_ref(),
                    &match_state.menus,
                );
                shell::render_pause_menu_shell(
                    platform,
                    renderer,
                    shell_art,
                    frontend.chrome.screen(),
                    dialogs,
                    shell_layout,
                    &match_state.sim_runtime,
                    &mut match_state.input,
                    &mut match_state.match_presentation,
                    match_state.live_network.as_ref(),
                    &mut match_state.menus,
                    rules,
                    strings,
                    settings,
                    cursor_ctx,
                    encoder,
                    destination,
                    buttons,
                )
            }
            ScreenPage::InGameShell(InGameMenuState::AbortConfirm) => shell::render_abort_shell(
                platform,
                renderer,
                shell_art,
                frontend.chrome.screen(),
                dialogs,
                shell_layout,
                &match_state.sim_runtime,
                &mut match_state.input,
                &mut match_state.match_presentation,
                &mut match_state.menus,
                rules,
                strings,
                settings,
                cursor_ctx,
                encoder,
                destination,
            ),
            ScreenPage::InGameShell(InGameMenuState::Sound) => shell::render_sound_shell(
                platform,
                renderer,
                shell_art,
                frontend.chrome.screen(),
                dialogs,
                shell_layout,
                &match_state.sim_runtime,
                &mut match_state.input,
                &mut match_state.match_presentation,
                &mut match_state.menus,
                rules,
                strings,
                settings,
                cursor_ctx,
                encoder,
                destination,
            ),
            ScreenPage::InGameShell(InGameMenuState::Diplomacy) => shell::render_diplomacy_shell(
                platform,
                renderer,
                shell_art,
                frontend.chrome.screen(),
                &frontend.multiplayer_shell_runtime,
                &frontend.skirmish_shell_state,
                dialogs,
                shell_layout,
                maps,
                &match_state.session,
                &match_state.sim_runtime,
                &mut match_state.input,
                &match_state.messages,
                &mut match_state.match_presentation,
                &mut match_state.menus,
                rules,
                strings,
                settings,
                cursor_ctx,
                encoder,
                destination,
            ),
            ScreenPage::InGameShell(InGameMenuState::MissionBriefing) => {
                shell::render_restate_shell(
                    platform,
                    renderer,
                    shell_art,
                    frontend.chrome.screen(),
                    dialogs,
                    shell_layout,
                    &match_state.sim_runtime,
                    &mut match_state.input,
                    &mut match_state.match_presentation,
                    &mut match_state.menus,
                    rules,
                    strings,
                    settings,
                    cursor_ctx,
                    encoder,
                    destination,
                )
            }
            ScreenPage::InGameShell(InGameMenuState::SavedGame(_)) => {
                shell::render_saved_game_shell(
                    platform,
                    renderer,
                    shell_art,
                    frontend.chrome.screen(),
                    dialogs,
                    shell_layout,
                    &match_state.sim_runtime,
                    &mut match_state.input,
                    &match_state.match_presentation,
                    &match_state.menus,
                    rules,
                    strings,
                    settings,
                    cursor_ctx,
                    encoder,
                    destination,
                )
            }
            // No other state draws the active-game shell.
            _ => Ok(()),
        }
    }

    /// The one owner of the window's own cursor after the startup splash, set
    /// after each frame's draw. gamemd's WWMouse constructor (`0x007B8730`)
    /// hides it with `ShowCursor(FALSE)` (`0x007B88BA`) and the game draws
    /// mouse.shp itself; VERA has the window system draw that shape
    /// (`input::hardware_cursor`). The system arrow shows only where VERA
    /// draws no cursor but the player points: over a status screen; over the
    /// battlefield where `use_software_cursor` turns mouse.shp off (the debug
    /// pause, whose developer overlay takes the pointer, or a missing mouse.sha) while
    /// WWMouse's depth is visible; wherever the pointer left the client area,
    /// because `DefWindowProc` answers a non-client `WM_SETCURSOR` with the
    /// system arrow and mouse.shp has no title-bar art, or the window is not
    /// active (see `PlatformState::owns_pointer`); and elsewhere only
    /// without mouse.sha, which the shell pages draw whenever it loaded.
    fn show_os_cursor_only_without_game_cursor(
        platform: &mut PlatformState,
        renderer: &RendererState,
        shell_art: &ShellArt,
        frontend: &FrontendState,
        movie_player: &MoviePlayer<MovieReturn>,
        movies: &MoviesPage,
        shell_layout: &ShellLayout,
        match_state: &MatchState,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        settings: &RetailOptionsProfile,
        saved_games: &SavedGamesPage,
        startup: &mut crate::app::startup::Startup,
        run: &dyn crate::app::RunHost,
        battlefield_drawn: bool,
    ) {
        let arrow = platform.hardware_cursor.wants_system_arrow(
            platform.owns_pointer(),
            startup.take_status_drawn(),
            || {
                if match_state.menus.in_game_menu()
                    == crate::ui::pause_menu::InGameMenuState::DropshipLoadout
                    && match_state
                        .match_presentation
                        .shell_cursor()
                        .and_then(|cursor| cursor.get(crate::app::types::CursorId::Default))
                        .is_none()
                {
                    return true;
                }
                let confined = platform.pointer.confined();
                if confined || battlefield_drawn {
                    // A confined debug pause still needs the system arrow even
                    // when the paused simulation has no battlefield draw.
                    !crate::app::state::use_software_cursor(
                        platform,
                        renderer,
                        shell_art,
                        frontend,
                        match_state,
                        rules,
                        settings,
                    ) && (confined || match_state.input.cursor_visibility().is_visible())
                } else {
                    match_state.match_presentation.shell_cursor().is_none()
                }
            },
        );
        let cursor_ctx = crate::app::shell_cursor_context::cursor_context(
            platform,
            renderer,
            shell_art,
            frontend,
            movie_player,
            movies,
            shell_layout,
            match_state,
            rules,
            settings,
            saved_games,
        );
        crate::app::input_driver::show_hardware_cursor(
            platform,
            renderer,
            frontend.chrome.screen(),
            match_state,
            cursor_ctx.scale,
            run,
            arrow,
        );
    }

    /// Dispatch rendering based on current GameScreen state.
    pub(super) fn render_frame(
        state: &mut AppState,
        run: &dyn crate::app::RunHost,
        mut shell_capture: Option<&mut crate::app::diagnostics::shell_capture::ShellCaptureSession>,
        mut hidden_run: Option<&mut crate::app::hidden_run::HiddenRun>,
        pass: FramePass,
    ) -> Result<FrameRenderOutcome> {
        // Interactive desktop launches show startup errors in their own modal
        // window; until that window opens (or when it cannot be presented),
        // the game window must not paint the old status card. Captures and
        // hidden runs keep rendering it into their own target.
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        let startup_dialog_owns_error = shell_capture.is_none()
            && hidden_run.is_none()
            && !state.startup_popup.is_fallback();
        // A lost device draws nothing more; the frame loop closes the game
        // (`App::close_after_graphics_loss`), or in the browser builds the
        // graphics again (`App::recover_graphics`).
        if state.renderer.gpu.device_lost().is_some() {
            return Ok(FrameRenderOutcome::Unavailable);
        }
        let frame_phase = if state.loading.is_loading() {
            crate::util::observability::Phase::Loading
        } else {
            crate::util::observability::Phase::Draw
        };
        let _frame_phase = (crate::util::observability::current_phase()
            != crate::util::observability::Phase::UserModal)
            .then(|| crate::util::observability::PhaseGuard::enter(frame_phase));
        // Publish the player's colour-vision matrix before any early-return
        // present and before synchronous loading repaints: all of them encode
        // through the shared filter on GpuContext, not just the frame's tail.
        state
            .renderer
            .gpu
            .set_color_vision_matrix(state.settings.color_vision_matrix());
        // An open Options page follows the system's playback devices.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        crate::app::shell_main_menu::follow_audio_outputs(
            &mut state.frontend.main_menu,
            &mut state.match_state.menus,
            crate::app::match_runtime::frame_pacer::wall_clock_ms(),
        );
        // VERA's HD art draws the interface too, from here to the frame's end.
        if crate::render::hd_switch::set_interface(
            crate::app::presentation::sidebar_surface::hd_art_on(&state.settings).0,
        ) {
            crate::app::loading::transitions::reload_interface_pictures(
                &state.renderer,
                &state.process_assets,
                &mut state.match_state,
            );
        }
        // A menu opens with its pictures; a match does not stop for them. A
        // capture's frame has all of it.
        let in_match = *state.frontend.chrome.screen() == GameScreen::InGame;
        let whole = !in_match || shell_capture.is_some() || hidden_run.is_some();
        state
            .renderer
            .batch_renderer
            .follow_hd_interface(&state.renderer.gpu, whole);
        // The glyph atlas empties or grows only between frames, while no
        // instance built from it is waiting to draw.
        state
            .renderer
            .bit_font
            .begin_frame(state.renderer.gpu.device(), &state.renderer.batch_renderer);
        state.platform.hardware_cursor.set_frames_read_back(
            shell_capture.is_some()
                || hidden_run.is_some()
                || state
                    .match_state
                    .match_diagnostics
                    .playback_capture_requested(),
        );
        if let Some(presented) = crate::app::persistence::commands::pump_saved_game_load(state) {
            crate::app::input::hardware_cursor::hide_game_cursor(&mut state.platform);
            return Ok(if presented {
                FrameRenderOutcome::Presented
            } else {
                FrameRenderOutcome::Deferred
            });
        }
        anyhow::ensure!(
            shell_capture.is_none() || hidden_run.is_none(),
            "a shell capture and a hidden run cannot share a render"
        );
        if state
            .match_state
            .match_diagnostics
            .actor_presentation_observer_active()
        {
            // wgpu dispatches completed submission callbacks at poll/submit.
            // Observe already-finished work before this pass's CPU rendering;
            // Poll never waits for GPU completion and the callback keeps now.
            let _ = state.renderer.gpu.device().poll(wgpu::PollType::Poll);
        }
        state.platform.frame_pacer.clear_render_continuation();
        // A slow PC's planned picture cost is paid every pass, drawn or not: a
        // hidden spawn window's passes seldom draw, and a slow GPU never
        // skips. The fixed switch's is paid by drawn pictures only (below).
        let slow = crate::app::spawn_launch::SpawnSlowPc::of(&state.external_launch);
        crate::app::spawn_launch::SpawnSlowPc::spend(slow.draw);
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_capture::synchronize_observer(
            &mut state.diag,
            &mut state.match_state,
        );
        // Checked on every screen, so a match ending or a world replacement
        // restores the player's camera even when no in-game frame follows.
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_map_view::sync(
            &mut state.diag,
            &mut state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state,
        );
        // A dashboard asked the held match to start (`app::match_hold`): drop
        // the hold and its catch-up frame before this pass decides how much
        // the world advances.
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_capture::service_match_start(state);
        // A dashboard's pause or resume rides the same pass, so the world
        // either advances this frame or it does not.
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_capture::service_match_pause(state);
        // A dashboard's "end match" leaves through the same Abort outcome the
        // game's own box confirms to.
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_capture::service_match_end(state);
        if let Some(session) = hidden_run.as_deref_mut() {
            session.drive_before_render(state)?;
        }
        state
            .match_state
            .match_diagnostics
            .begin_presentation_observation();
        observe_performance_simulation(
            &state.renderer.performance_overlay,
            &state.platform,
            state.frontend.chrome.screen(),
            &state.match_state,
            hidden_run.is_some(),
        );
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let frontend_view = state
            .frontend
            .presentation_view(state.match_state.session_mode());
        let tooltip_ms = crate::app::input::tooltips::update(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.diag,
            frontend_view,
            &mut state.match_state.presentation_mut(),
            rules_source,
            &state.shell_rules,
            &state.strings,
            &state.settings,
        );
        // `Init_Game` plays the startup logo (`0x0052C5E2`) before it presents
        // the splash (`0x0052C5F3`): the splash waits while a movie owns the
        // screen through the ordinary FullscreenMovie page below.
        let startup_movie_playing = state.movie_player.is_playing();
        if !startup_movie_playing && let Some(splash) = state.startup.active_splash(Instant::now())
        {
            state.diag.frame_timer.sample(Instant::now());
            let presented = startup_splash::render_and_present(
                &state.renderer.gpu,
                &state.renderer.batch_renderer,
                &state.renderer.shell_surface_presenter,
                state.renderer.depth_target.surface_view(),
                &state.renderer.performance_overlay,
                &state.renderer.bit_font,
                Some(splash),
                state.match_state.sim_runtime.simulation_thread_cpu(),
            )?;
            if presented {
                state.platform.frame_pacer.record_presented(
                    Instant::now(),
                    None,
                    crate::util::time::Duration::ZERO,
                );
                state.startup.mark_splash_presented(Instant::now());
                crate::app::startup_timing::mark_once("startup splash presented");
            } else {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                Self::follow_window_size(
                    &mut state.platform,
                    &mut state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.settings,
                );
            }
            return Ok(if presented {
                FrameRenderOutcome::Presented
            } else {
                FrameRenderOutcome::Unavailable
            });
        }
        if !startup_movie_playing {
            if state.startup.shows_splash() {
                crate::app::startup_timing::mark_once("startup splash hold ended");
            }
            state.startup.end_splash();
            // `0x0052CB50` (from `0x0052CA65`) plays the first-run intro after
            // the splash and before the shell's first paint.
            if state.startup.take_intro() {
                Self::fullscreen_movie(
                    state,
                    crate::app::shell_driver::MovieStep::Start(
                        crate::app::frontend::fullscreen_movie::STARTUP_INTRO_MOVIE,
                        crate::app::shell_driver::MovieReturn::StartupIntro,
                    ),
                );
            }
        }

        // Outcome gates, exit cascades, the audio pump and the simulation
        // advance, shared with the hidden-window service loop.
        let shell_capture_owns_simulation = shell_capture.as_deref().is_some_and(|capture| {
            capture.owns_simulation_steps(state.frontend.chrome.screen(), &state.match_state.sim_runtime)
        });
        // A capture that checks every committed frame needs one per render.
        let catch_up_allowed = !shell_capture
            .as_deref()
            .is_some_and(|capture| capture.observes_every_frame());
        let mut runtime_pass = Self::service_match_runtime(
            state,
            run,
            hidden_run.is_none() && !shell_capture_owns_simulation,
            catch_up_allowed,
            shell_capture.is_some() || hidden_run.is_some(),
            false,
        );
        if runtime_pass.quit_requested {
            return Ok(FrameRenderOutcome::Unavailable);
        }
        // The verdict's beat, the card over the stopped battlefield before the
        // teardown starts, is drawn by the ordinary game frame. The native
        // gates below stop drawing once the router has taken the result, so
        // the beat needs this exception.
        //
        // The losing commander's clip needs the same exception while the
        // result waits for it: `RadarClass::Draw 653100` advances the movie,
        // and a gate that answers `Unavailable` here never reaches it. The
        // clip then sits on its first frame until the wait times out, which is
        // the freeze this exception prevents. Nothing is drawn over the movie
        // in that window — see `outcome_banner::local_outcome`.
        let showing_verdict = state
            .match_state
            .scenario_exit
            .as_ref()
            .is_some_and(|exit| exit.holding_banner())
            || crate::app::commander_feedback::verdict_is_waiting_for_clip(
                &state.match_state.match_presentation,
            );
        if Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
            || (*state.frontend.chrome.screen() == GameScreen::InGame
                && state.match_state.scenario_exit.is_some()
                && Self::local_outcome_exit_ready(&state.match_state)
                && !showing_verdict)
        {
            // House4F860B/4F8732 and outcome exits685670/685DC0 service
            // audio/network without drawing Tactical again. Keep the surface
            // presented before Won was cleared or later House flags changed.
            return Ok(FrameRenderOutcome::Unavailable);
        }
        // Client extension modules (`ui.wasm`): their events and render call
        // follow the frame's service, so the picture judged below shows what
        // they changed and their console lines join this frame's messages.
        Self::run_ui_modules(
            &mut state.platform,
            &state.config,
            &mut state.renderer,
            &mut state.diag,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &mut state.maps,
            &mut state.match_state,
            &state.shell_rules,
            &state.process_assets,
            &mut state.strings,
            &mut state.audio,
            &mut state.persistence,
            &mut state.settings,
            crate::app::ui_modules::FrameCall::Picture,
        );
        // Native polls timed pause before Logic, then Manage55DDA5 afterwards.
        // Retain that admission: Action110 can enter a new hold during Logic.
        // Exact-step diagnostics already advanced their admitted frame above.
        let focus_frozen =
            crate::app::state::focus_freeze_active(&state.platform, &state.match_state);
        let message_ms = if focus_frozen {
            None
        } else {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let now_u32 = crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32;
            let pass_lapsed =
                crate::app::shell_wol::relay_pass_lapsed(state.frontend.wol.as_ref(), now_u32);
            let pause_status = crate::app::input::pause_menu::multiplayer_status_notice(
                &state.match_state.sim_runtime,
                state.match_state.live_network.as_ref(),
            );
            let main_tick_frozen = state.match_state.main_tick_frozen();
            let scroll_text = state
                .frontend
                .multiplayer_shell_runtime
                .scroll_text(state.match_state.session_mode());
            let match_state = &mut state.match_state;
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                &state.shell_rules,
                match_state.sim_runtime.rules(),
            );
            let mut ctx = crate::app::input::messages::MessageCtx::from_parts(
                &state.platform,
                &state.renderer,
                &state.diag,
                state.frontend.chrome.screen(),
                scroll_text,
                match_state.match_presentation.sidebar_layout_spec(),
                &match_state.match_diagnostics,
                &match_state.sim_runtime,
                match_state.match_presentation.house_color_map(),
                rules,
                &mut match_state.messages,
                &state.settings,
            );
            crate::app::input::messages::show_status_notices(
                &mut ctx,
                state.frontend.chrome.screen(),
                match_state.live_network.as_ref(),
                &match_state.match_diagnostics,
                pause_status,
                pass_lapsed,
            );
            crate::app::input::messages::update(
                &mut ctx,
                state.frontend.chrome.screen(),
                main_tick_frozen,
                runtime_pass.main_tick_admitted || hidden_run.is_some(),
            )
        };
        // Atlas growths publish before the picture is judged. Captures wait
        // for them, so their pictures never depend on worker timing.
        crate::app::presentation::entity_atlases::publish_entity_atlas_growth(
            &state.renderer,
            &state.match_state.sim_runtime,
            &mut state.match_state.match_presentation,
            &state.process_assets,
            shell_capture.is_some() || hidden_run.is_some(),
        );
        // A changed picture is drawn in this same pass, so each drawn frame
        // still follows exactly one match service. The picture is judged by
        // the clock before the draw (`redraw_gate::PictureClock`).
        let mut picture_clock = crate::app::match_runtime::redraw_gate::PictureClock::now();
        let (mut motion_frame, mut motion_clock) = unit_draw_clock(
            &state.platform,
            &state.match_state,
            state.settings.render_interpolation(),
            focus_frozen || shell_capture.is_some() || hidden_run.is_some(),
        );
        let mut verdict = (pass == FramePass::Probe).then(|| {
            let phase = motion_clock.map(|span| span.fraction(picture_clock.at));
            let repeat_fits = motion_clock.is_some_and(|span| {
                span.repeat_fits(
                    state.platform.redraw_gate.picture_interval(),
                    state.platform.frame_pacer.draw_work(),
                )
            });
            let rules = crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            );
            state.platform.redraw_gate.probe_verdict(
                crate::app::redraw_policy::still_frame(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.shell_art,
                    &state.frontend,
                    &state.movie_player,
                    &state.movies,
                    &state.match_state,
                    rules,
                    &state.persistence,
                    &state.settings,
                    &state.saved_games,
                    false,
                    runtime_pass.screen_shake_offset,
                    picture_clock,
                ),
                picture_clock.at,
                // If a tick stalls, land on its confirmed endpoint even
                // when intervening redraws exceeded the work budget.
                (repeat_fits || phase.unwrap_or(1.) == 1.)
                    && state
                        .match_state
                        .match_presentation
                        .effects_mut().unit_motion_mut()
                        .needs_redraw(motion_frame, phase),
            )
        });
        let unchanged = verdict == Some(ProbeVerdict::Stands);
        match verdict {
            // The gate's audit draws the pass anyway and checks its pixels.
            Some(ProbeVerdict::Stands) if state.platform.redraw_gate.auditing() => {}
            Some(ProbeVerdict::Stands | ProbeVerdict::PointerWaits) => {
                state.match_state.network_quality.picture_stood();
                return Ok(FrameRenderOutcome::Unchanged);
            }
            Some(ProbeVerdict::DrawWaits) => return Ok(FrameRenderOutcome::Unchanged),
            Some(ProbeVerdict::Draw | ProbeVerdict::DrawMotion) | None => {}
        }
        // Judged after the service: a frame that arrived or came due while
        // it ran may still go before this draw.
        let next_canonical = (hidden_run.is_none() && !shell_capture_owns_simulation)
            .then(|| {
                Self::next_online_render_frame(
                    &state.platform,
                    &state.diag.frame_step,
                    &state.frontend,
                    &state.match_state,
                )
            })
            .flatten();
        if !runtime_pass.watcher_burst_finished
            && state.platform.frame_pacer.defer_online_render(
                Instant::now(),
                runtime_pass.completed_frames,
                runtime_pass.last_frame_completed,
                next_canonical,
            )
        {
            return Ok(FrameRenderOutcome::Deferred);
        }
        #[cfg(feature = "perf")]
        let picture_cpu = crate::app::diagnostics::perf_recorder::CpuStart::now();
        let draw_started = Instant::now();
        state.diag.frame_timer.sample(draw_started);
        crate::app::spawn_launch::SpawnSlowPc::spend(slow.drawn);
        let picture_cost = state.external_launch.cost_span();

        // A finished teardown slide destroys its dialog and runs the result
        // (`0x00622720` returns into PrepareSession) before the next dialog is
        // armed, so the frame after the last slide-out tick is already the
        // next screen's first frame. Native queues/maintains [INTRO] before
        // arming the 0xE2 first-paint owner.
        Self::drive_shell_exit(state);
        super::shell_main_menu::maintain_main_menu_intro(
            state.frontend.chrome.screen(),
            state.frontend.quit_cascade.is_some(),
            state.frontend.wol.is_some(),
            &state.frontend.main_menu,
            &state.movie_player,
            &state.movies,
            &state.process_assets,
            &mut state.audio,
        );
        state.shell_layout.latch(&state.settings);
        if let Some(visit) = state.frontend.wol.as_mut() {
            visit.set_wide_menus(state.shell_layout.wide());
        }
        super::shell_main_menu::sync_campaign_score_art(
            &state.renderer,
            &mut state.frontend.scores,
            &state.shell_layout,
            &state.process_assets,
        );
        // The entry slide it may start has the wide Skirmish page's buttons.
        if crate::app::frontend::shell_layout::shows_skirmish_pages(state.frontend.chrome.shell_route()) {
            crate::app::frontend::shell_layout::sync_skirmish_wide(
                &state.renderer,
                state.frontend.chrome.screen(),
                state.frontend.chrome.shell_route(),
                &mut state.frontend.skirmish_shell_state,
                &state.maps,
                &state.settings,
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
        let updater_holds_main_menu = state.frontend.updater_holds_main_menu();
        let entry_completed = crate::app::frontend::shell_transition::drive_shell_entry(
            &state.renderer.gpu,
            &state.shell_art,
            &mut state.frontend.chrome,
            &state.frontend.main_menu,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.scores,
            &state.frontend.campaign_shell,
            &state.frontend.replays,
            updater_holds_main_menu,
            state.frontend.quit_cascade.as_ref(),
            state.frontend.wol.as_ref(),
            state.frontend.network_setup_protocol.as_ref(),
            state.frontend.shell_exit.is_some(),
            &state.shell_layout,
            &state.maps,
            &state.movie_player,
            &state.movies,
            &state.match_state.session,
            state.match_state.session_mode(),
            rules,
            &state.saved_games,
            &state.process_assets,
            &state.strings,
            &mut state.audio.sfx_player,
            Instant::now(),
        );
        if matches!(
            entry_completed,
            Some(crate::app::frontend::shell_transition::ShellSlideKind::NetworkSetup(_))
        ) {
            let session_mode = state.match_state.session_mode();
            crate::app::shell_network_setup::show_statics(
                &state.renderer,
                state.frontend.wol.as_ref(),
                &state.frontend.wol_lobby_globals,
                state.frontend.network_setup_protocol.as_ref(),
                &mut state.frontend.multiplayer_setup,
                &state.frontend.multiplayer_shell_runtime,
                &state.frontend.skirmish_shell_state,
                &state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.match_state.session,
                session_mode,
                rules,
                &state.process_assets,
                &state.strings,
            );
        }
        if entry_completed == Some(crate::app::frontend::shell_transition::ShellSlideKind::MainMenu)
            && let Some(session) = shell_capture.as_deref_mut()
            && session.is_entry_sequence()
        {
            session.complete_entry_sequence_after_wave(
                &state.renderer.gpu,
                state.frontend.chrome.first_paint_slide(),
            )?;
            run.exit();
            return Ok(FrameRenderOutcome::Unavailable);
        }

        // With VSync the acquire waits for a free picture, for most of a
        // refresh once two are queued: the draw's wait, not its work.
        let acquire_started = Instant::now();
        if let Some(screen) = state.external_launch.screen() {
            screen.wait_for_picture();
        }
        let Some(output) = state
            .renderer
            .gpu
            .acquire_frame()
            .map_err(|e| anyhow::anyhow!("Surface texture: {}", e))?
        else {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            Self::follow_window_size(
                &mut state.platform,
                &mut state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
            );
            return Ok(FrameRenderOutcome::Unavailable);
        };
        let acquire_done = Instant::now();
        let screen_wait = acquire_done.saturating_duration_since(acquire_started);
        // VSync (`acquire_frame`) can block for nearly a full display refresh.
        // If a simulation tick came due (or a lent worker tick finished) while
        // waiting for the surface, advance it now before drawing so unit motion
        // does not clamp at `fraction = 1.0`, hold still for a refresh, and
        // lurch forward on the next one.
        let post_acquire_due = !unchanged
            && !focus_frozen
            && !state.platform.window_events_held()
            && hidden_run.is_none()
            && shell_capture.is_none()
            && !shell_capture_owns_simulation
            && *state.frontend.chrome.screen() == GameScreen::InGame
            && state.settings.render_interpolation()
            && !state.match_state.paused()
            && !state.match_state.menus.is_open()
            && !state.match_state.control.frame_stopped()
            && state.match_state.scenario_exit.is_none()
            && state.match_state.scenario_outcome.is_none()
            && !Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
            && !state
                .match_state
                .sim_runtime
                .runtime()
                .is_some_and(|rt| rt.simulation.session().scenario_paused())
            && (!state.match_state.match_diagnostics.is_replay_playback()
                || state.match_state.match_diagnostics.playback_can_advance())
            && {
                let lent_ready = state.match_state.sim_runtime.is_lent()
                    && state.match_state.sim_runtime.pass_may_run(false);
                let local_due = !state.match_state.sim_runtime.is_lent()
                    && state
                        .match_state
                        .live_network
                        .as_ref()
                        .is_none_or(|live| !live.uses_sequenced_lockstep())
                    && {
                        let (game_speed, network_fps) =
                            crate::app::match_runtime::sim_tick::local_pacing_inputs(
                                &state.match_state.sim_runtime,
                                state.match_state.live_network.as_ref(),
                                state
                                    .match_state
                                    .match_presentation
                                    .in_game_options()
                                    .game_speed as i32,
                            );
                        (game_speed != 0 || network_fps.is_some())
                            && state.platform.frame_pacer.should_admit(
                                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
                                game_speed,
                                network_fps,
                                false,
                            )
                    };
                let online_due = !state.match_state.sim_runtime.is_lent()
                    && motion_clock.is_some_and(|span| span.fraction(Instant::now()) >= 1.0)
                    && state
                        .match_state
                        .live_network
                        .as_ref()
                        .filter(|live| {
                            live.uses_sequenced_lockstep() && !live.has_terminal_network_error()
                        })
                        .zip(state.match_state.sim_runtime.runtime())
                        .is_some_and(|(live, rt)| {
                            live.committed_frontier() >= rt.simulation.session().binary_frame()
                        });
                lent_ready || local_due || online_due
            };
        if post_acquire_due {
            let catchup = Self::service_match_runtime(
                state,
                run,
                true,
                catch_up_allowed,
                false,
                true,
            );
            if catchup.quit_requested {
                return Ok(FrameRenderOutcome::Unavailable);
            }
            runtime_pass.main_tick_admitted |= catchup.main_tick_admitted;
            if catchup.main_tick_admitted {
                runtime_pass.screen_shake_offset = catchup.screen_shake_offset;
                if verdict == Some(ProbeVerdict::DrawMotion) {
                    verdict = Some(ProbeVerdict::Draw);
                }
            }
            runtime_pass.completed_frames += catchup.completed_frames;
            runtime_pass.last_frame_completed |= catchup.last_frame_completed;
            runtime_pass.watcher_burst_finished |= catchup.watcher_burst_finished;
            let showing_verdict = state
                .match_state
                .scenario_exit
                .as_ref()
                .is_some_and(|exit| exit.holding_banner())
                || crate::app::commander_feedback::verdict_is_waiting_for_clip(
                    &state.match_state.match_presentation,
                );
            if Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
                || (*state.frontend.chrome.screen() == GameScreen::InGame
                    && state.match_state.scenario_exit.is_some()
                    && Self::local_outcome_exit_ready(&state.match_state)
                    && !showing_verdict)
            {
                return Ok(FrameRenderOutcome::Unavailable);
            }
            crate::app::presentation::entity_atlases::publish_entity_atlas_growth(
                &state.renderer,
                &state.match_state.sim_runtime,
                &mut state.match_state.match_presentation,
                &state.process_assets,
                false,
            );
            picture_clock = crate::app::match_runtime::redraw_gate::PictureClock::now();
            (motion_frame, motion_clock) = unit_draw_clock(
                &state.platform,
                &state.match_state,
                state.settings.render_interpolation(),
                false,
            );
        }
        let view: wgpu::TextureView = output.texture.create_view(&Default::default());
        let mut encoder: wgpu::CommandEncoder =
            state
                .renderer
                .gpu
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("Frame"),
                });
        // DirectX 12 can find the device gone while making the encoder, and
        // the browser can lose the WebGL context at any call.
        if state.renderer.gpu.device_lost().is_some() {
            return Ok(FrameRenderOutcome::Unavailable);
        }
        state.renderer.gpu.timer().begin_frame(&mut encoder);
        state.renderer.window_ui.begin_frame();
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if state.match_state.input.retail_screenshot_requested() {
            state
                .renderer
                .retail_screenshot_frame_cache
                .retain_presented(state.renderer.gpu.device(), &mut encoder);
        }
        use crate::app::diagnostics::shell_capture::PresentedShell;
        let mut presented_shell = PresentedShell::Other;
        let mut menu_waiting = false;

        let mut shell_capture_current_frame = match shell_capture.as_deref_mut() {
            Some(session) => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let frontend = crate::app::shell_capture_driver::shell_frontend_view(&state.frontend);
                let loading = crate::app::shell_capture_driver::shell_loading_view(&state.loading);
                let movie_player =
                    crate::app::shell_capture_driver::shell_movie_player_view(&state.movie_player);
                let match_state =
                    crate::app::shell_capture_driver::shell_match_view(&state.match_state);
                session.should_capture_current_frame(
                    &state.platform,
                    &state.renderer,
                    &state.shell_art,
                    &frontend,
                    &state.dialogs,
                    &state.shell_layout,
                    &loading,
                    &state.maps,
                    movie_player,
                    &state.movies,
                    &match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.persistence,
                    &state.settings,
                    &state.saved_games,
                )?
            }
            None => false,
        };
        let mut game_render_output: Option<crate::app::presentation::render::GameRenderOutput> =
            None;

        if state.match_state.menus.is_open()
            || state.match_state.network_wait.dialog_open()
            || crate::app::match_runtime::network_failure::pending(
                state.frontend.chrome.screen(),
                state.match_state.control.frame_stopped(),
                &state.match_state.sim_runtime,
            )
        {
            super::shell_skirmish::ensure_skirmish_shell_chrome(
                &state.renderer,
                &mut state.shell_art,
                &state.process_assets,
                &state.settings,
            );
        }
        // The main menu's chrome, dropped for the match: back before a shell
        // screen (the menu pages, the score page) draws or hit-tests with it.
        // While a fullscreen movie owns the screen, a deferred startup has not
        // built it yet and the movie does not draw it.
        if !state.movie_player.is_playing()
            && matches!(
                state.frontend.chrome.screen(),
                GameScreen::MainMenu | GameScreen::MissionResult { .. }
            )
        {
            super::shell_main_menu::ensure_main_menu_shell_chrome(
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &state.process_assets,
            );
        }
        // Input routes to these same pages (`input::precedence`).
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        crate::app::shell_saved_games::update_in_game_browser(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.match_state.sim_runtime,
            &state.match_state.match_presentation,
            &mut state.match_state.menus,
            rules,
            &state.settings,
        );
        let (page, screen_page) = crate::app::input::precedence::presented(
            &state.platform,
            &state.renderer,
            &state.shell_art,
            &state.frontend,
            &state.movie_player,
            &state.movies,
            &state.match_state,
            rules,
            &state.settings,
            &state.saved_games,
        );
        // VERA's enlarged map preview shows only over the pages that open it.
        if page.is_some() || !matches!(screen_page, ScreenPage::Skirmish | ScreenPage::NetworkSetup)
        {
            crate::app::frontend::preview_zoom::close(
                &state.platform.window,
                &mut state.frontend.skirmish_aux,
                &mut state.dialogs,
            );
        }
        match &state.frontend.chrome.screen() {
            _ if page == Some(ModalPage::ShellError) => {
                #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                if startup_dialog_owns_error {
                    transitions::clear_screen(&mut encoder, &view);
                } else {
                    Self::render_shell_error(
                        state.config.game_config(),
                        &state.renderer,
                        &mut state.frontend,
                        &state.match_state.input,
                        &state.process_assets,
                        &state.strings,
                        &mut state.startup,
                        &mut encoder,
                        &view,
                    )?;
                }
                #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
                Self::render_shell_error(
                    state.config.game_config(),
                    &state.renderer,
                    &mut state.frontend,
                    &state.match_state.input,
                    &state.process_assets,
                    &state.strings,
                    &mut state.startup,
                    &mut encoder,
                    &view,
                )?;
            }
            _ if page == Some(ModalPage::NetworkFailure) => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let rules = crate::app::shell_rules::active_rules(
                    rules_source,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let cursor_ctx = crate::app::shell_cursor_context::cursor_context(
                    &state.platform,
                    &state.renderer,
                    &state.shell_art,
                    &state.frontend,
                    &state.movie_player,
                    &state.movies,
                    &state.shell_layout,
                    &state.match_state,
                    rules,
                    &state.settings,
                    &state.saved_games,
                );
                let session_mode = state.match_state.session_mode();
                let frame_stopped = state.match_state.control.frame_stopped();
                crate::app::frontend::skirmish_shell_render::render_network_failure(
                    &mut state.platform,
                    &mut state.renderer,
                    &state.shell_art,
                    state.frontend.chrome.screen(),
                    &state.frontend.mods,
                    &mut state.dialogs,
                    &state.shell_layout,
                    &state.match_state.sim_runtime,
                    session_mode,
                    frame_stopped,
                    &mut state.match_state.input,
                    &state.match_state.match_presentation,
                    &state.match_state.menus,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    state.external_launch.is_external(),
                    cursor_ctx,
                    &mut encoder,
                    &output.texture,
                )?;
            }
            _ if page == Some(ModalPage::NetworkWait)
                && crate::app::frontend::skirmish_shell_render::connection_shell_drawable(
                    &state.platform,
                    &state.renderer,
                    &state.shell_art,
                    state.frontend.chrome.screen(),
                    &state.match_state.sim_runtime,
                    &state.match_state.match_presentation,
                    &state.match_state.network_wait,
                    &state.match_state.menus,
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    &state.settings,
                ) =>
            {
                // 0xEA is pushed over whatever the game shows, in-game A3 included.
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let rules = crate::app::shell_rules::active_rules(
                    rules_source,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let cursor_ctx = crate::app::shell_cursor_context::cursor_context(
                    &state.platform,
                    &state.renderer,
                    &state.shell_art,
                    &state.frontend,
                    &state.movie_player,
                    &state.movies,
                    &state.shell_layout,
                    &state.match_state,
                    rules,
                    &state.settings,
                    &state.saved_games,
                );
                crate::app::frontend::skirmish_shell_render::render_connection_shell(
                    &mut state.platform,
                    &mut state.renderer,
                    &state.shell_art,
                    state.frontend.chrome.screen(),
                    &state.dialogs,
                    &state.shell_layout,
                    &state.match_state.sim_runtime,
                    &mut state.match_state.input,
                    &state.match_state.match_presentation,
                    &mut state.match_state.network_wait,
                    &mut state.match_state.menus,
                    rules,
                    &state.strings,
                    &state.settings,
                    cursor_ctx,
                    &mut encoder,
                    &output.texture,
                )?;
            }
            _ if page == Some(ModalPage::Keyboard) => {
                // In-game Keyboard is dispatched separately from InGameShell.
                // Route its Noto glyphs, and HD art's smooth ones, to the same
                // window pass before painting it.
                let window_text =
                    state.renderer.bit_font.uses_noto() || crate::render::hd_switch::interface();
                let previous_raster = window_text
                    .then(|| {
                        crate::app::presentation::window_ui::shell_raster(
                            &state.platform,
                            &state.renderer,
                            state.frontend.chrome.screen(),
                            &state.match_state.match_presentation,
                            &state.settings,
                            true,
                        )
                    })
                    .flatten()
                    .map(|raster| state.renderer.bit_font.set_raster(raster));
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let rules = crate::app::shell_rules::active_rules(
                    rules_source,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let cursor_ctx = crate::app::shell_cursor_context::cursor_context(
                    &state.platform,
                    &state.renderer,
                    &state.shell_art,
                    &state.frontend,
                    &state.movie_player,
                    &state.movies,
                    &state.shell_layout,
                    &state.match_state,
                    rules,
                    &state.settings,
                    &state.saved_games,
                );
                let exit_wave = crate::app::frontend::shell_transition::shell_exit_wave(
                    &state.frontend.shell_exit,
                    crate::app::frontend::shell_chrome::ShellSlideKind::Keyboard,
                )
                .cloned();
                let painted = crate::app::frontend::skirmish_shell_render::render_keyboard_shell(
                    &mut state.platform,
                    &mut state.renderer,
                    &state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    exit_wave,
                    &state.dialogs,
                    &state.shell_layout,
                    &state.match_state.sim_runtime,
                    &mut state.match_state.input,
                    &state.match_state.match_presentation,
                    &state.match_state.menus,
                    rules,
                    &state.strings,
                    &state.settings,
                    cursor_ctx,
                    &mut encoder,
                    &output.texture,
                );
                if let Some(previous_raster) = previous_raster {
                    state.renderer.bit_font.set_raster(previous_raster);
                }
                painted?;
            }
            _ if screen_page == ScreenPage::FullscreenMovie => {
                if Self::fullscreen_movie(state, crate::app::shell_driver::MovieStep::Advance) {
                    let _ = sim_tick_driver::resume_interrupted_frame(
                        state,
                        sim_tick::InterruptedFrame::TriggerMovie,
                    );
                }
                if state.movie_player.is_playing() {
                    crate::app::frontend::movies_credits_render::render_fullscreen_movie(
                        &state.renderer,
                        &state.movie_player,
                        &mut encoder,
                        &output.texture,
                    )?;
                    presented_shell = PresentedShell::FullscreenMovie;
                } else {
                    // The movie ended this frame: recreate the caller's
                    // dialog on the next frame's normal dispatch.
                    crate::app::frontend::movies_credits_render::render_fullscreen_black(
                        &state.renderer,
                        &mut encoder,
                        &output.texture,
                    );
                }
            }
            _ if screen_page == ScreenPage::CreditsRoll => {
                Self::credits_roll(state, crate::app::shell_driver::CreditsStep::Advance);
                if state.movies.credits_rolling() {
                    crate::app::frontend::movies_credits_render::render_credits_roll(
                        state.platform.focus.window_active(),
                        &state.renderer,
                        &mut state.movies,
                        &mut encoder,
                        &output.texture,
                    )?;
                    presented_shell = PresentedShell::CreditsRoll;
                } else {
                    crate::app::frontend::movies_credits_render::render_fullscreen_black(
                        &state.renderer,
                        &mut encoder,
                        &output.texture,
                    );
                }
            }
            GameScreen::MainMenu => {
                use crate::app::frontend::{
                    campaign_shell_render, load_saved_game_render, main_menu_shell_render,
                    menu_page_render, mods_render, movies_credits_render, play_profiles_render,
                    shell_chrome::ShellSlideKind, shell_transition,
                    skirmish_shell_render as skirmish, wol_welcome_render,
                };
                let (encoder, texture) = (&mut encoder, &output.texture);
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let rules = crate::app::shell_rules::active_rules(
                    rules_source,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let cursor_ctx = crate::app::shell_cursor_context::cursor_context(
                    &state.platform,
                    &state.renderer,
                    &state.shell_art,
                    &state.frontend,
                    &state.movie_player,
                    &state.movies,
                    &state.shell_layout,
                    &state.match_state,
                    rules,
                    &state.settings,
                    &state.saved_games,
                );
                let smooth_online_box = state
                    .settings
                    .draws_smooth_online_menus(state.shell_layout.native_controls())
                    && matches!(screen_page, ScreenPage::Wol | ScreenPage::NetworkSetup);
                // The page that painted, or `None` for the error card.
                let shown = match screen_page {
                    ScreenPage::MovieList | ScreenPage::Replays => {
                        let slide_kind = if screen_page == ScreenPage::Replays {
                            ShellSlideKind::Replays
                        } else {
                            ShellSlideKind::MovieList
                        };
                        let exit_wave =
                            shell_transition::shell_exit_wave(&state.frontend.shell_exit, slide_kind)
                                .cloned();
                        movies_credits_render::render_playback_list(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            &state.frontend.replays,
                            exit_wave.as_ref(),
                            &state.movies,
                            &mut state.dialogs,
                            &state.shell_layout,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            cursor_ctx,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            encoder,
                            texture,
                        )?
                        .then_some(if screen_page == ScreenPage::Replays {
                            PresentedShell::Replays
                        } else {
                            PresentedShell::MovieList
                        })
                    }
                    ScreenPage::Mods | ScreenPage::MixMods | ScreenPage::GetMods => {
                        let (kind, presented) = match screen_page {
                            ScreenPage::MixMods => (ShellSlideKind::MixMods, PresentedShell::Other),
                            ScreenPage::GetMods => (ShellSlideKind::GetMods, PresentedShell::Other),
                            _ => (ShellSlideKind::Mods, PresentedShell::Mods),
                        };
                        let exit_wave =
                            shell_transition::shell_exit_wave(&state.frontend.shell_exit, kind)
                                .cloned();
                        mods_render::render_mods_page(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            &state.frontend.mods,
                            kind,
                            exit_wave.as_ref(),
                            &mut state.dialogs,
                            &state.shell_layout,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            cursor_ctx,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            encoder,
                            texture,
                        )?
                        .then_some(presented)
                    }
                    ScreenPage::PlayProfiles => {
                        let exit_wave = shell_transition::shell_exit_wave(
                            &state.frontend.shell_exit,
                            ShellSlideKind::PlayProfiles,
                        )
                        .cloned();
                        play_profiles_render::render_play_profiles_page(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            &state.frontend.play_profiles,
                            state.frontend.skirmish_shell_state.session(),
                            exit_wave.as_ref(),
                            &mut state.dialogs,
                            &state.shell_layout,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            cursor_ctx,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            encoder,
                            texture,
                        )?
                        .then_some(PresentedShell::Other)
                    }
                    ScreenPage::Campaign => {
                        let exit_wave = shell_transition::shell_exit_wave(
                            &state.frontend.shell_exit,
                            ShellSlideKind::Campaign,
                        )
                        .cloned();
                        campaign_shell_render::render_campaign_page(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            state.frontend.main_menu.single_player_shell_state(),
                            &mut state.frontend.campaign_shell,
                            exit_wave.as_ref(),
                            &mut state.dialogs,
                            &state.shell_layout,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            cursor_ctx,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            encoder,
                            texture,
                        )?
                        .then_some(PresentedShell::Campaign)
                    }
                    ScreenPage::LanLobby => {
                        let exit_wave = shell_transition::shell_exit_wave(
                            &state.frontend.shell_exit,
                            ShellSlideKind::LanLobby,
                        )
                        .cloned();
                        let rules = crate::app::shell_rules::active_rules(
                            rules_source,
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        );
                        crate::app::frontend::online_shell_render::render_lan_lobby(
                            &mut state.platform,
                            &mut state.renderer,
                            &state.shell_art,
                            &mut state.frontend.chrome,
                            &state.frontend.scores,
                            &mut state.frontend.lan,
                            &state.frontend.multiplayer_shell_runtime,
                            exit_wave.as_ref(),
                            &mut state.dialogs,
                            &state.shell_layout,
                            &state.match_state.sim_runtime,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            &state.match_state.menus,
                            rules,
                            &state.strings,
                            &state.settings,
                            cursor_ctx,
                            encoder,
                            texture,
                        )?;
                        Some(PresentedShell::LanLobby)
                    }
                    ScreenPage::NetworkSetup => {
                        if state
                            .frontend
                            .skirmish_shell_state
                            .choose_map_modal()
                            .is_some()
                        {
                            Self::render_skirmish_page(state, encoder, texture)?;
                        } else {
                            let session_mode = state.match_state.session_mode();
                            let dialog = crate::app::shell_network_setup::dialog(
                                state.frontend.wol.as_ref(),
                                &state.shell_layout,
                                &state.match_state.session,
                                session_mode,
                            );
                            let exit_wave = shell_transition::shell_exit_wave(
                                &state.frontend.shell_exit,
                                ShellSlideKind::NetworkSetup(dialog),
                            )
                            .cloned();
                            let rules = crate::app::shell_rules::active_rules(
                                rules_source,
                                &state.shell_rules,
                                state.match_state.sim_runtime.rules(),
                            );
                            crate::app::frontend::online_shell_render::render_multiplayer_setup(
                                &mut state.platform,
                                &state.config,
                                &mut state.renderer,
                                &mut state.shell_art,
                                &state.frontend.chrome,
                                &state.frontend.scores,
                                &mut state.frontend.skirmish_aux,
                                &state.frontend.skirmish_shell_state,
                                &mut state.frontend.multiplayer_shell_runtime,
                                &mut state.frontend.multiplayer_setup,
                                &mut state.frontend.network_setup_protocol,
                                state.frontend.wol.as_ref(),
                                &state.frontend.wol_lobby_globals,
                                &state.frontend.mods,
                                exit_wave.as_ref(),
                                &mut state.dialogs,
                                &state.shell_layout,
                                &mut state.maps,
                                &state.match_state.session,
                                session_mode,
                                &state.match_state.sim_runtime,
                                &mut state.match_state.input,
                                &state.match_state.match_presentation,
                                &state.match_state.menus,
                                rules,
                                &state.process_assets,
                                &state.strings,
                                &state.settings,
                                cursor_ctx,
                                encoder,
                                texture,
                            )?;
                        }
                        Some(PresentedShell::NetworkSetup)
                    }
                    ScreenPage::Wol => {
                        let slide_running = shell_transition::shell_slide_running(
                            &state.frontend.chrome,
                            &state.frontend.shell_exit,
                        );
                        let exiting_dialog =
                            shell_transition::shell_exit_dialog_wave(&state.frontend.shell_exit)
                                .map(|(dialog, wave)| (dialog, wave.clone()));
                        let session_mode = state.match_state.session_mode();
                        let rules = crate::app::shell_rules::active_rules(
                            rules_source,
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        );
                        wol_welcome_render::render_wol_page(
                            &mut state.platform,
                            &state.renderer,
                            &state.shell_art,
                            &mut state.frontend.chrome,
                            &mut state.frontend.wol,
                            &mut state.frontend.wol_art,
                            &state.frontend.wol_account,
                            &state.frontend.wol_buddies,
                            &state.frontend.wol_lobby_globals,
                            &state.frontend.login_info,
                            &state.frontend.multiplayer_shell_runtime,
                            &mut state.frontend.network_setup_protocol,
                            exiting_dialog
                                .as_ref()
                                .map(|(dialog, wave)| (*dialog, wave)),
                            &mut state.dialogs,
                            &state.shell_layout,
                            &state.maps,
                            &state.match_state.session,
                            session_mode,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            &state.audio,
                            cursor_ctx,
                            slide_running,
                            encoder,
                            texture,
                        )?
                        .then(|| {
                            use crate::app::shell_wol::WolPage;
                            match state.frontend.wol.as_ref().map(|visit| visit.page()) {
                                Some(WolPage::Login(_)) => PresentedShell::WolLogin,
                                Some(WolPage::Lobby) => PresentedShell::WolLobby,
                                Some(WolPage::Options(page)) if page.sound.is_some() => {
                                    PresentedShell::WolSoundOptions
                                }
                                Some(WolPage::Options(_)) => PresentedShell::WolOptions,
                                Some(WolPage::AutoLoginQuery) => PresentedShell::WolAutoLoginQuery,
                                Some(WolPage::Locale(_)) => PresentedShell::WolLocale,
                                Some(WolPage::MyInformation(_)) => PresentedShell::WolMyInformation,
                                Some(WolPage::Buddy(_)) => PresentedShell::WolBuddyList,
                                Some(WolPage::QuickMatch(_)) => PresentedShell::WolQuickMatch,
                                Some(WolPage::AddBuddyQuery(_)) => {
                                    PresentedShell::WolAddBuddyQuery
                                }
                                _ => PresentedShell::WolWelcome,
                            }
                        })
                    }
                    ScreenPage::LoadSavedGame => {
                        let exit_wave = shell_transition::shell_exit_wave(
                            &state.frontend.shell_exit,
                            ShellSlideKind::LoadSavedGame,
                        )
                        .cloned();
                        load_saved_game_render::render_load_saved_game_page(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            exit_wave.as_ref(),
                            &state.dialogs,
                            &state.shell_layout,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            cursor_ctx,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            &state.saved_games,
                            encoder,
                            texture,
                        )?
                        .then_some(PresentedShell::LoadSavedGame)
                    }
                    ScreenPage::LauncherOptions => {
                        let exit_wave = shell_transition::shell_exit_wave(
                            &state.frontend.shell_exit,
                            ShellSlideKind::Options,
                        )
                        .cloned();
                        skirmish::render_launcher_options(
                            &mut state.platform,
                            &mut state.renderer,
                            &state.shell_art,
                            &mut state.frontend.chrome,
                            &mut state.frontend.main_menu,
                            exit_wave,
                            &state.dialogs,
                            &state.shell_layout,
                            &state.match_state.sim_runtime,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            &state.match_state.menus,
                            rules,
                            &state.strings,
                            &state.settings,
                            cursor_ctx,
                            encoder,
                            texture,
                        )?;
                        Some(PresentedShell::Options)
                    }
                    ScreenPage::Skirmish => {
                        Self::render_skirmish_page(state, encoder, texture)?;
                        Some(if state.shell_art.skirmish_chrome().is_some() {
                            PresentedShell::Skirmish
                        } else {
                            presented_shell
                        })
                    }
                    ScreenPage::SinglePlayer | ScreenPage::MoviesAndCredits => {
                        let slide_kind = if screen_page == ScreenPage::SinglePlayer {
                            ShellSlideKind::SinglePlayer
                        } else {
                            ShellSlideKind::MoviesAndCredits
                        };
                        let exit_wave =
                            shell_transition::shell_exit_wave(&state.frontend.shell_exit, slide_kind)
                                .cloned();
                        match menu_page_render::render_active_menu_page(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            &mut state.frontend.main_menu,
                            &state.frontend.campaign_shell,
                            exit_wave.as_ref(),
                            state.movie_player.is_playing(),
                            state.movies.credits_rolling(),
                            &mut state.dialogs,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            cursor_ctx,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            encoder,
                            &output.texture,
                        )? {
                            menu_page_render::MenuPageRenderResult::Rendered => {
                                Some(if screen_page == ScreenPage::SinglePlayer {
                                    PresentedShell::SinglePlayer
                                } else {
                                    PresentedShell::MoviesAndCredits
                                })
                            }
                            menu_page_render::MenuPageRenderResult::Fallback => None,
                        }
                    }
                    _ => {
                        let exit_wave = shell_transition::shell_exit_wave(
                            &state.frontend.shell_exit,
                            ShellSlideKind::MainMenu,
                        )
                        .cloned();
                        let update_check_holds = shell_transition::update_check_holds_main_menu(
                            &state.frontend.chrome,
                            state.frontend.updater_holds_main_menu(),
                        );
                        let external_wait = shell_transition::external_menu_wait(
                            &state.frontend.chrome,
                            state.frontend.wol.as_ref(),
                            state.frontend.network_setup_protocol.as_ref(),
                            &state.external_launch,
                        );
                        menu_waiting = update_check_holds || external_wait.is_some();
                        match main_menu_shell_render::render_main_menu_shell(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            &mut state.frontend.main_menu,
                            &state.frontend.campaign_shell,
                            &state.frontend.mods,
                            state.frontend.quit_cascade.is_some(),
                            update_check_holds,
                            external_wait,
                            crate::app::BUILD_STAMP,
                            exit_wave.as_ref(),
                            &mut state.dialogs,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            cursor_ctx,
                            smooth_online_box,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            encoder,
                            texture,
                        )? {
                            main_menu_shell_render::MainMenuShellRenderResult::Rendered => {
                                Some(PresentedShell::MainMenu)
                            }
                            main_menu_shell_render::MainMenuShellRenderResult::Fallback => None,
                        }
                    }
                };
                match shown {
                    // A page's entry-slide frames are not its steady page.
                    Some(_) if state.frontend.chrome.first_paint_slide().is_some() => {}
                    Some(shell) => presented_shell = shell,
                    None => {
                        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
                        if startup_dialog_owns_error {
                            transitions::clear_screen(encoder, &view);
                        } else {
                            Self::render_shell_error(
                                state.config.game_config(),
                                &state.renderer,
                                &mut state.frontend,
                                &state.match_state.input,
                                &state.process_assets,
                                &state.strings,
                                &mut state.startup,
                                encoder,
                                &view,
                            )?;
                        }
                        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
                        Self::render_shell_error(
                            state.config.game_config(),
                            &state.renderer,
                            &mut state.frontend,
                            &state.match_state.input,
                            &state.process_assets,
                            &state.strings,
                            &mut state.startup,
                            encoder,
                            &view,
                        )?;
                    }
                }
                if page == Some(ModalPage::ShellMessageBox) {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    let cursor_ctx = crate::app::shell_cursor_context::cursor_context(
                        &state.platform,
                        &state.renderer,
                        &state.shell_art,
                        &state.frontend,
                        &state.movie_player,
                        &state.movies,
                        &state.shell_layout,
                        &state.match_state,
                        rules,
                        &state.settings,
                        &state.saved_games,
                    );
                    main_menu_shell_render::render_shell_message_box_over_page(
                        &mut state.platform,
                        &state.renderer,
                        &state.shell_art,
                        state.frontend.chrome.screen(),
                        &mut state.frontend.main_menu,
                        &mut state.dialogs,
                        &mut state.match_state.input,
                        &state.match_state.match_presentation,
                        cursor_ctx,
                        smooth_online_box,
                        rules,
                        &state.strings,
                        encoder,
                        texture,
                    );
                }
            }
            GameScreen::Loading => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                match crate::app::loading::pump::render_loading_screen(
                    &state.settings,
                    &state.config,
                    &state.renderer,
                    &mut state.loading,
                    &mut state.frontend,
                    &state.shell_layout,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &mut state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &mut encoder,
                    &output.texture,
                ) {
                    crate::app::loading::pump::LoadingRenderResult::NativeRendered => {}
                    crate::app::loading::pump::LoadingRenderResult::GenericFallback => {
                        let map_name_display =
                            crate::app::loading::pump::loading_map_name(&state.loading)
                                .unwrap_or("auto")
                                .to_string();
                        crate::app::frontend::status_screen::render(
                            &state.renderer,
                            state.frontend.chrome.screen(),
                            &state.match_state.input,
                            &state.strings,
                            &mut state.startup,
                            crate::app::BUILD_STAMP,
                            &mut encoder,
                            &view,
                            &crate::i18n::tr("VERA:Loading"),
                            &crate::i18n::tr_fill("VERA:LoadingMap", &[("map", &map_name_display)]),
                            crate::app::frontend::status_screen::Buttons::NONE,
                        );
                    }
                    crate::app::loading::pump::LoadingRenderResult::Failed(failure) => {
                        crate::app::loading::pump::fail_loading(state, failure);
                        transitions::clear_screen(&mut encoder, &view);
                    }
                }
            }
            _ if screen_page
                == ScreenPage::InGameShell(
                    crate::ui::pause_menu::InGameMenuState::DropshipLoadout,
                ) =>
            {
                crate::app::dropship_driver::render(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.strings,
                    &mut state.match_state,
                    &mut encoder,
                    &output.texture,
                );
            }
            _ if matches!(screen_page, ScreenPage::InGameShell(_)) => {
                // 621FCE -> 72F540 clears and paints a complete active-game shell.
                // No battlefield commands share this encoder/camera upload.
                // Its text is laid out at the Sidebar size and drawn in the
                // window (`window_ui::shell_raster`).
                let raster = crate::app::presentation::window_ui::shell_raster(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.match_state.match_presentation,
                    &state.settings,
                    true,
                )
                .unwrap_or(crate::render::bit_font::TextRaster::NATIVE);
                let frame_raster = state.renderer.bit_font.set_raster(raster);
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let painted = Self::render_in_game_shell(
                    &mut state.platform,
                    &mut state.renderer,
                    &state.shell_art,
                    &state.frontend,
                    &state.dialogs,
                    &state.shell_layout,
                    &state.maps,
                    &state.movie_player,
                    &state.movies,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.strings,
                    &state.settings,
                    &state.saved_games,
                    &mut encoder,
                    &output.texture,
                    screen_page,
                );
                state.renderer.bit_font.set_raster(frame_raster);
                painted?;
            }
            _ if screen_page == ScreenPage::InGameCard => {
                let abort = state.match_state.menus.in_game_menu() == crate::ui::pause_menu::InGameMenuState::AbortConfirm;
                crate::app::frontend::status_screen::render(
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.match_state.input,
                    &state.strings,
                    &mut state.startup,
                    crate::app::BUILD_STAMP,
                    &mut encoder,
                    &view,
                    &crate::i18n::tr(if abort {
                        "VERA:LeaveMissionQuestion"
                    } else {
                        "VERA:InGameMenuUnavailable"
                    }),
                    &crate::i18n::tr("VERA:InGameMenuArtworkMissing"),
                    if abort {
                        crate::app::frontend::status_screen::Buttons::ABORT_CONFIRM
                    } else {
                        crate::app::frontend::status_screen::Buttons::MISSING_MENU
                    },
                );
            }
            GameScreen::InGame => {
                // Sample after acquiring the surface: VSync may have waited
                // nearly a refresh since the probe judged the picture.
                let effective_zoom = state.match_state.input.zoom_level()
                    * state.renderer.frame_scale(state.frontend.chrome.screen());
                state.match_state.match_presentation.effects_mut().unit_motion_mut().begin_draw(
                    motion_frame,
                    motion_clock.map(|span| span.fraction(Instant::now())),
                    effective_zoom,
                );
                //53B460 copies the already-composed surface, before this
                //frame's world replaces it. The effect owns the retained copy.
                //The composition is at the window's pixels
                //(`docs/en/zoom-one-pass.md`), and so is the battlefield's rect.
                let chrono_tactical = state.renderer.frame_to_composition(
                    state.frontend.chrome.screen(),
                    crate::app::input::camera::tactical_viewport_px(
                        &state.platform,
                        &state.renderer,
                        state.frontend.chrome.screen(),
                        state.match_state.match_presentation.sidebar_layout_spec(),
                        &state.settings,
                    ),
                );
                state
                    .match_state
                    .match_presentation
                    .effects_mut().chrono_screen_mut()
                    .before_frame(
                        &state.renderer.gpu,
                        &mut encoder,
                        state.renderer.game_frame_texture(),
                        chrono_tactical,
                    );
                let times = render::GameRenderTimes {
                    radar_ms: crate::app::diagnostics::state::radar_presentation_ms(
                        &state.diag,
                        state.match_state.sim_runtime.committed_tick(),
                    ),
                    tooltip_ms,
                    message_ms,
                };
                // Offline, Main_Tick draws the tactical view once per tick;
                // online, ThrottleFrame also draws while it waits
                // (`tactical_composite`). Captures and the actor observer
                // record every draw's composite.
                let cadence = if verdict == Some(ProbeVerdict::DrawMotion) {
                    crate::app::presentation::tactical_composite::CompositeCadence::PerMainTick
                } else if shell_capture.is_some()
                    || hidden_run.is_some()
                    || state.match_state.live_network.is_some()
                    || state
                        .match_state
                        .match_diagnostics
                        .actor_presentation_observer_active()
                {
                    crate::app::presentation::tactical_composite::CompositeCadence::PerDraw
                } else {
                    crate::app::presentation::tactical_composite::CompositeCadence::PerMainTick
                };
                // Drawing reads the simulation and never writes it: the
                // minimap keeps its own radar backlogs, so the frame
                // moves the simulation's newly marked cells there first.
                Self::drain_radar_marks(&mut state.match_state);
                #[cfg(feature = "video")]
                let (hide_ui, hide_cursor) = (
                    state.renderer.video.hides_ui(),
                    state.renderer.video.hides_cursor(),
                );
                #[cfg(not(feature = "video"))]
                let (hide_ui, hide_cursor) = (false, false);
                // The Surrender box paints from its nodes, kept on its layout.
                crate::app::input::surrender::sync(
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.match_state.menus,
                    state.match_state.match_presentation.dialog_ui_mut(),
                );
                let game_output = if let Some(up) = state.renderer.upscale_pass.as_ref() {
                    // The frame's rect in the window: the game draws its
                    // composition at the window's pixels with that rect's
                    // depth (`docs/en/zoom-one-pass.md`), which the zoom pass
                    // then puts between the bars.
                    let game_depth = up.depth_view().clone();
                    state.renderer.depth_target.begin_zoomed_frame(game_depth);
                    let result = render_game_with_surrender(
                        &state.platform,
                        &state.config,
                        &mut state.renderer,
                        &state.diag,
                        &state.shell_art,
                        &state.frontend,
                        &state.dialogs,
                        &mut state.match_state,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &mut state.audio,
                        &state.settings,
                        &state.random,
                        &mut encoder,
                        times,
                        cadence,
                    );
                    state.renderer.depth_target.end_zoomed_frame();
                    let render_output = result?;
                    let renderer = &state.renderer;
                    renderer.upscale_pass.as_ref().unwrap().present(
                        &mut encoder,
                        renderer.game_frame_texture(),
                        &output.texture,
                    );
                    draw_loadout_overlay(
                        &state.platform,
                        &mut state.renderer,
                        state.frontend.chrome.screen(),
                        &state.match_state,
                        &state.strings,
                        &state.settings,
                        hide_ui,
                        &mut encoder,
                        &output.texture,
                    );
                    if !hide_ui {
                        let cheat_overlay = (!state.match_state.menus.is_open()
                            && state.match_state.cheat_panel().admitted()
                            && crate::app::cheat_panel::view::upload_panel(
                                state.match_state.cheat_panel_mut(),
                                &state.renderer.gpu,
                                &state.renderer.bit_font,
                                &mut state.renderer.instance_pool,
                            ))
                        .then_some((
                            crate::app::cheat_panel::view::SOLID_POOL_KEY,
                            crate::app::cheat_panel::view::TEXT_POOL_KEY,
                        ));
                        crate::app::presentation::window_ui::draw_battlefield(
                            &state.platform,
                            &mut state.renderer,
                            state.frontend.chrome.screen(),
                            state.match_state.presentation_view(),
                            &state.settings,
                            &mut encoder,
                            &view,
                            if hide_cursor {
                                None
                            } else {
                                render_output.software_cursor
                            },
                            cheat_overlay,
                        );
                    }
                    render_output
                } else {
                    let render_output = render_game_with_surrender(
                        &state.platform,
                        &state.config,
                        &mut state.renderer,
                        &state.diag,
                        &state.shell_art,
                        &state.frontend,
                        &state.dialogs,
                        &mut state.match_state,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &mut state.audio,
                        &state.settings,
                        &state.random,
                        &mut encoder,
                        times,
                        cadence,
                    )?;
                    // A subscribed whole-map viewer reads the composed frame
                    // back for the dashboard. That frame is the map's own
                    // resolution, not the window's, so the window cannot show
                    // it and stays on the console's dark field instead.
                    #[cfg(feature = "telemetry-dashboard")]
                    let spectator = crate::app::telemetry_map_view::capture(
                        &mut state.diag,
                        &state.renderer,
                        &mut encoder,
                    )?;
                    #[cfg(not(feature = "telemetry-dashboard"))]
                    let spectator = false;
                    if spectator {
                        #[cfg(feature = "telemetry-dashboard")]
                        crate::app::telemetry_map_view::clear_window(&mut encoder, &output.texture);
                    } else {
                        state
                            .renderer
                            .copy_game_frame_to(&mut encoder, &output.texture);
                        draw_loadout_overlay(
                            &state.platform,
                            &mut state.renderer,
                            state.frontend.chrome.screen(),
                            &state.match_state,
                            &state.strings,
                            &state.settings,
                            hide_ui,
                            &mut encoder,
                            &output.texture,
                        );
                        if !hide_ui
                            && !state.match_state.menus.is_open()
                            && state.match_state.cheat_panel().admitted()
                            && crate::app::cheat_panel::view::upload_panel(
                                state.match_state.cheat_panel_mut(),
                                &state.renderer.gpu,
                                &state.renderer.bit_font,
                                &mut state.renderer.instance_pool,
                            )
                        {
                            crate::app::presentation::window_ui::draw_pool_overlay_unzoomed(
                                &mut state.renderer,
                                &state.match_state.match_presentation,
                                crate::app::cheat_panel::view::SOLID_POOL_KEY,
                                crate::app::cheat_panel::view::TEXT_POOL_KEY,
                                &mut encoder,
                                &view,
                            );
                        }
                        if !hide_cursor {
                            render::draw_software_cursor(
                                &state.renderer,
                                state.frontend.chrome.screen(),
                                &state.match_state.match_presentation,
                                &mut encoder,
                                &view,
                                render_output.software_cursor,
                            );
                        }
                    }
                    render_output
                };
                game_render_output = Some(game_output);
            }
            GameScreen::MissionResult { title, detail } => {
                // The fallback card's strings are copied out before the score
                // render takes `state` mutably.
                let (title, detail) = (title.clone(), detail.clone());
                let score_cursor = || {
                    crate::app::shell_cursor_context::menu_cursor_context(
                        page,
                        &state.renderer,
                        &state.frontend,
                        &state.shell_layout,
                        &state.match_state,
                    )
                };
                // A finished match presents the native score screen. Result
                // screens with no native analogue (a load failure, a
                // trigger-driven campaign end) carry no model and keep the
                // non-art card.
                let score_rendered = match screen_page {
                    ScreenPage::CoopScore => {
                        let cursor_ctx = score_cursor();
                        crate::app::frontend::online_shell_render::render_coop_score(
                            &mut state.platform,
                            &state.config,
                            &mut state.renderer,
                            &mut state.shell_art,
                            &state.frontend.chrome,
                            &state.frontend.scores,
                            &mut state.frontend.multiplayer_shell_runtime,
                            &state.frontend.mods,
                            &mut state.dialogs,
                            &state.shell_layout,
                            &mut state.maps,
                            &state.match_state.session,
                            &state.match_state.sim_runtime,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            &state.match_state.menus,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            cursor_ctx,
                            &mut encoder,
                            &output.texture,
                        )?
                    }
                    ScreenPage::CampaignScore => {
                        let cursor_ctx = score_cursor();
                        let exit_wave = state
                            .frontend
                            .scores
                            .campaign_score_page()
                            .and_then(|page| {
                                crate::app::frontend::shell_transition::shell_exit_wave(
                                    &state.frontend.shell_exit,
                                    crate::app::frontend::shell_chrome::ShellSlideKind::campaign_score(
                                        page.dialog,
                                    ),
                                )
                            })
                            .cloned();
                        crate::app::frontend::campaign_score_shell_render::render_campaign_score_page(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            &mut state.frontend.scores,
                            exit_wave,
                            &mut state.dialogs,
                            &state.shell_layout,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            cursor_ctx,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            &mut encoder,
                            &output.texture,
                        )?
                    }
                    ScreenPage::Score => {
                        let cursor_ctx = score_cursor();
                        let exit_wave = crate::app::frontend::shell_transition::shell_exit_wave(
                            &state.frontend.shell_exit,
                            crate::app::frontend::shell_chrome::ShellSlideKind::Score,
                        )
                        .cloned();
                        let has_replay = state.frontend.replays.result().is_some();
                        crate::app::frontend::score_shell_render::render_score_page(
                            &mut state.platform,
                            &state.renderer,
                            &mut state.shell_art,
                            &mut state.frontend.chrome,
                            &mut state.frontend.scores,
                            has_replay,
                            exit_wave.as_ref(),
                            &mut state.dialogs,
                            &state.shell_layout,
                            &mut state.match_state.input,
                            &state.match_state.match_presentation,
                            cursor_ctx,
                            rules,
                            &state.process_assets,
                            &state.strings,
                            &state.settings,
                            &mut encoder,
                            &output.texture,
                        )?
                    }
                    _ => false,
                };
                if score_rendered {
                    presented_shell = PresentedShell::Score;
                } else {
                    crate::app::frontend::status_screen::render(
                        &state.renderer,
                        state.frontend.chrome.screen(),
                        &state.match_state.input,
                        &state.strings,
                        &mut state.startup,
                        crate::app::BUILD_STAMP,
                        &mut encoder,
                        &view,
                        &title,
                        &detail,
                        crate::app::frontend::status_screen::Buttons::for_result(
                            state.frontend.replays.result().is_some(),
                        ),
                    );
                }
            }
        }
        let overlay_now = crate::util::time::Instant::now();
        let (match_panel, sim_cpu) = if state.renderer.performance_overlay.is_visible() {
            let collect_sample = state.renderer.performance_overlay.sample_due(overlay_now);
            (
                performance_match_panel(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.match_state,
                    &state.settings,
                    collect_sample,
                ),
                if collect_sample {
                    state.match_state.sim_runtime.simulation_thread_cpu()
                } else {
                    std::time::Duration::ZERO
                },
            )
        } else {
            (None, std::time::Duration::ZERO)
        };
        state.renderer.performance_overlay.encode_at(
            &state.renderer.gpu,
            &state.renderer.batch_renderer,
            &mut encoder,
            &output.texture,
            &state.renderer.bit_font,
            match_panel,
            sim_cpu,
            overlay_now,
        );
        if *state.frontend.chrome.screen() == GameScreen::InGame
            && let Some(offset_px) = runtime_pass.screen_shake_offset
        {
            // Native RenderFrame_main finishes composing overlays and its
            // software cursor before Screen__UpdatePrimarySurface moves the
            // central primary-client rectangle.
            apply_screen_shake(
                &state.platform,
                &mut state.renderer,
                state.frontend.chrome.screen(),
                &state.match_state.match_presentation,
                &state.settings,
                &mut encoder,
                &output.texture,
                offset_px,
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
        Self::show_os_cursor_only_without_game_cursor(
            &mut state.platform,
            &state.renderer,
            &state.shell_art,
            &state.frontend,
            &state.movie_player,
            &state.movies,
            &state.shell_layout,
            &state.match_state,
            rules,
            &state.settings,
            &state.saved_games,
            &mut state.startup,
            run,
            game_render_output.is_some(),
        );

        let entry_sequence_identity = match shell_capture.as_deref_mut() {
            Some(session) => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let frontend = crate::app::shell_capture_driver::shell_frontend_view(&state.frontend);
                let match_state =
                    crate::app::shell_capture_driver::shell_match_view(&state.match_state);
                session.observe_entry_sequence_after_render(
                    &state.platform,
                    &state.renderer,
                    &state.shell_art,
                    &frontend,
                    &match_state,
                    rules,
                    &state.settings,
                )?
            }
            None => None,
        };
        let pending_entry_sequence = if entry_sequence_identity.is_some() {
            Some(
                crate::render::frame_readback::PendingTextureReadback::encode(
                    state.renderer.gpu.device(),
                    &mut encoder,
                    &output.texture,
                    state.renderer.gpu.config().format,
                    state.renderer.gpu.config().width,
                    state.renderer.gpu.config().height,
                )?,
            )
        } else {
            None
        };
        let hidden_run_current_frame =
            match (hidden_run.as_deref_mut(), game_render_output.as_ref()) {
                (Some(session), Some(render_output)) => {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    session.observe_after_render(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &state.diag,
                        &state.shell_art,
                        &state.frontend,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.settings,
                        render_output,
                    )?
                }
                (Some(_), None) | (None, _) => false,
            };
        if let Some(session) = shell_capture.as_deref_mut() {
            let frontend = crate::app::shell_capture_driver::shell_frontend_view(&state.frontend);
            shell_capture_current_frame |= session.should_capture_after_render(
                &state.renderer.gpu,
                &state.shell_art,
                &frontend,
                &state.dialogs,
                &state.shell_layout,
                presented_shell,
            )?;
        }
        let replay_capture_current_frame = game_render_output.is_some()
            && state.match_state.match_diagnostics.playback_capture_ready();
        let capture_current_frame =
            shell_capture_current_frame || hidden_run_current_frame || replay_capture_current_frame;
        let pending_capture = if capture_current_frame {
            Some(
                crate::render::frame_readback::PendingTextureReadback::encode(
                    state.renderer.gpu.device(),
                    &mut encoder,
                    &output.texture,
                    state.renderer.gpu.config().format,
                    state.renderer.gpu.config().width,
                    state.renderer.gpu.config().height,
                )?,
            )
        } else {
            None
        };
        let pending_gate_audit = if state.platform.redraw_gate.auditing() {
            Some(
                crate::render::frame_readback::PendingTextureReadback::encode(
                    state.renderer.gpu.device(),
                    &mut encoder,
                    &output.texture,
                    state.renderer.gpu.config().format,
                    state.renderer.gpu.config().width,
                    state.renderer.gpu.config().height,
                )?,
            )
        } else {
            None
        };
        let screenshot_requested = state.match_state.input.take_retail_screenshot_request();
        // Browser capture reads the visible canvas, not the native retained
        // PCX composition (which requires a synchronous GPU map and std::fs).
        let retail_screenshot_current_frame = screenshot_requested
            && !cfg!(all(
                feature = "wasm",
                target_arch = "wasm32",
                target_os = "unknown"
            ));
        let screenshot_central_rect = shake_central_rect(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.match_state.match_presentation,
            &state.settings,
            &output.texture,
        );
        // Text drawn in the window (`window_ui`) is not in the frame the
        // screenshot retains: this frame's goes over its copy. A zoomed frame
        // is always copied, being the frame's rect of the window.
        let window_text = state.renderer.window_ui.drew_text();
        let previous_composition = state
            .renderer
            .retail_screenshot_frame_cache
            .previous_composition(
                retail_screenshot_current_frame,
                window_text,
                state.renderer.gpu.device(),
                &mut encoder,
                state.renderer.gpu.surface_format(),
                state.renderer.gpu.config().width,
                state.renderer.gpu.config().height,
                state.renderer.upscale_pass.as_ref(),
            )?;
        if let Some(copy) = previous_composition
            .as_ref()
            .and_then(|previous| previous.copy())
        {
            if window_text {
                state
                    .renderer
                    .window_ui
                    .draw_screenshot_text(&state.renderer, &mut encoder, copy);
            }
        }
        let pending_retail_screenshot = previous_composition
            .map(|previous| {
                previous.read_back(
                    state.renderer.gpu.device(),
                    &mut encoder,
                    state.renderer.gpu.config().format,
                    &mut state.renderer.screen_presentation,
                    screenshot_central_rect,
                )
            })
            .transpose()?;
        let capture_timeout = if capture_current_frame {
            Some(if replay_capture_current_frame {
                crate::render::screenshot::READBACK_TIMEOUT
            } else if shell_capture_current_frame {
                shell_capture
                    .as_deref()
                    .expect("shell capture session exists when readback is requested")
                    .readback_timeout()?
            } else {
                hidden_run
                    .as_deref()
                    .expect("hidden run exists when readback is requested")
                    .readback_timeout()?
            })
        } else {
            None
        };
        let measured_phases = game_render_output
            .as_ref()
            .and_then(|output| output.phases)
            .map(|phases| (phases, Instant::now()));
        state.renderer.gpu.timer().end_frame(&mut encoder);
        // VERA's colour-vision filter is the last draw of every presented
        // frame, so the world, sidebar, menus, overlays and software cursor
        // are all covered. Every screenshot and capture readback above is
        // encoded earlier in this command buffer and stays uncorrected.
        // Synchronous loading repaints call the same GpuContext helper.
        state
            .renderer
            .gpu
            .encode_color_vision(&mut encoder, &output.texture);
        let submission = state.renderer.gpu.hand_off_frame(encoder, output);
        crate::util::observability::main_frame();
        crate::app::startup_timing::first_frame_submitted();
        let presented_at = Instant::now();
        if let Some(screen) = state.external_launch.screen() {
            screen.present(presented_at);
        }
        // Startup is logged before the window exists. For update diagnostics,
        // distinguish that from presenting the first usable main menu.
        if presented_shell == PresentedShell::MainMenu
            && cfg!(any(
                target_os = "macos",
                target_os = "windows",
                target_os = "linux"
            ))
            && !menu_waiting
            && hidden_run.is_none()
            && shell_capture.is_none()
            && !state.platform.focus.window_hidden()
        {
            state
                .diag
                .log_main_menu_ready(state.platform.client_version(), || {
                    let at_rest = crate::app::state::main_menu_at_rest(
                        &state.platform,
                        &state.renderer,
                        &state.shell_art,
                        &state.frontend,
                        &state.movie_player,
                        &state.movies,
                        &state.match_state,
                        crate::app::shell_rules::active_rules(
                            state.frontend.chrome.rules_source(),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        &state.settings,
                        &state.saved_games,
                        &state.startup,
                        &state.exit,
                    );
                    // The handoff thread must finish presenting this frame.
                    at_rest && submission.index().is_some()
                });
        }
        #[cfg(feature = "perf")]
        let picture_cpu = picture_cpu.elapsed();
        state
            .external_launch
            .count_cost(crate::app::spawn_frame_cost::Sample::Picture(picture_cost));
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if screenshot_requested {
            // Browser hand-off submits/presents inline. Ask for the snapshot
            // now, before the browser can recycle the canvas drawing buffer.
            crate::web::download_screenshot();
        }
        if let Some(render_output) = &game_render_output
            && screen_page == ScreenPage::Battlefield
        {
            state
                .match_state
                .match_presentation
                .effects_mut().unit_motion_mut()
                .commit_presented();
            if state.external_launch.progress().frame_cost.is_some() {
                let population = || {
                    let frame = state
                        .match_state
                        .match_presentation
                        .frame(&state.match_state.sim_runtime)?;
                    Some(
                        frame
                            .objects()
                            .filter(|object| {
                                !object.category().is_structure()
                                    && object.is_object_alive()
                                    && !object.in_limbo()
                            })
                            .count(),
                    )
                };
                let unit_motion = state.match_state.match_presentation.effects().unit_motion();
                let kinds = unit_motion.intermediate_kinds();
                state.external_launch.count_cost(
                    crate::app::spawn_frame_cost::Sample::Battlefield {
                        at: presented_at,
                        motion: crate::app::spawn_frame_cost::IntermediateMotion {
                            any: unit_motion.intermediate_units() > 0,
                            jumpjet: kinds.jumpjet,
                            fly: kinds.fly,
                            infantry: kinds.infantry,
                            shp_drive: kinds.shp_drive,
                            hover: kinds.hover,
                            ship: kinds.ship,
                        },
                        buffered: state.renderer.unit_frame.buffered_draws(),
                        population: &population,
                    },
                );
            }
            state
                .match_state
                .match_presentation
                .effects_mut().outcome_banner_presentation_mut()
                .record_presented(render_output.rendered_verdict);
        }
        let handoff_waited = state.renderer.gpu.take_handoff_wait();
        if let Some((mut phases, handoff_started)) = measured_phases {
            // What handing frames to the driver cost this thread: every
            // bounded submission this frame (render_game's and any after it),
            // the send to the hand-off thread, and any wait for the last one.
            phases.handoff = state.renderer.terrain_draw_renderer.frame_submit_time()
                + presented_at.duration_since(handoff_started)
                + handoff_waited;
            #[cfg(feature = "telemetry-dashboard")]
            state.diag.telemetry_publisher.record_render(phases);
            state
                .renderer
                .performance_overlay
                .record_render_phases(phases);
            #[cfg(feature = "perf")]
            {
                let wall_ms = presented_at.duration_since(draw_started).as_secs_f64() * 1000.0;
                // The GPU read is destructive and windowed (lags a few frames);
                // in a perf build it steals the panel's sample if both show.
                let gpu_ms = state.renderer.gpu.timer().take_frame_ms();
                let mut render_stats = game_render_output
                    .as_ref()
                    .map(|output| output.perf_stats)
                    .unwrap_or_default();
                render_stats.picture_cpu = picture_cpu;
                render_stats.acquire = screen_wait;
                render_stats.handoff_wait = handoff_waited;
                state
                    .diag
                    .perf_recorder
                    .record_frame(wall_ms, phases, render_stats, gpu_ms);
            }
        }
        let battlefield = *state.frontend.chrome.screen() == GameScreen::InGame;
        state.platform.frame_pacer.record_presented(
            presented_at,
            battlefield.then_some(draw_started),
            screen_wait,
        );
        if battlefield {
            let quality = &mut state.match_state.network_quality;
            quality.record_present(presented_at);
            let drawn_in = presented_at.saturating_duration_since(draw_started);
            quality.record_draw(drawn_in.saturating_sub(screen_wait), screen_wait);
        }
        if let Some(completed) = state
            .match_state
            .match_diagnostics
            .commit_presentation_observation()
        {
            // Diagnostic callback is an upper bound on this submitted frame's
            // GPU completion; reaching the queue waits for the frame's hand-off,
            // so it covers this frame. It never waits or enters simulation state.
            state.renderer.gpu.queue().on_submitted_work_done(move || {
                *completed.lock().unwrap_or_else(|error| error.into_inner()) =
                    Some(crate::app::match_diagnostics::ObservationTime::now());
            });
        }
        // wgpu 27 requires released surface references before reconfiguration;
        // the diagnostic action below may resize the window.
        // https://docs.rs/wgpu/27.0.1/wgpu/struct.Surface.html#method.configure
        drop(view);
        state
            .renderer
            .retail_screenshot_frame_cache
            .commit_presented(if *state.frontend.chrome.screen() == GameScreen::InGame {
                runtime_pass.screen_shake_offset.unwrap_or([0, 0])
            } else {
                [0, 0]
            });
        state
            .match_state
            .match_presentation
            .effects_mut().screen_shake_mut()
            .record_presented(if *state.frontend.chrome.screen() == GameScreen::InGame {
                runtime_pass.screen_shake_offset.unwrap_or([0, 0])
            } else {
                [0, 0]
            });
        // A family renderer that drew a timer-driven 0x71C frame this pass
        // advances it now that the frame reached the screen.
        state.frontend.chrome.monitor_mut().commit_presented();
        state.frontend.chrome.page_title_mut().commit_presented();
        let mut status_step = state.frontend.chrome.status_line_mut().commit_presented();
        if let Some(page) = state.frontend.scores.score_page_mut() {
            page.statics.commit_presented();
        }
        if let Some(page) = state.frontend.scores.campaign_score_page_mut() {
            page.statics.commit_presented();
        }
        if let Some(ui) = state.frontend.multiplayer_setup.as_mut() {
            status_step |= ui.statics.commit_presented();
        }
        let skirmish = &mut state.frontend.skirmish_shell_state;
        status_step |= skirmish.statics_mut().commit_presented();
        if let Some(modal) = skirmish.choose_map_modal_mut() {
            status_step |= modal.statics.commit_presented();
        }
        if let Some(setup) = skirmish.random_map_setup_modal_mut() {
            status_step |= setup.statics.commit_presented();
        }
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let still = crate::app::redraw_policy::still_frame(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.shell_art,
            &state.frontend,
            &state.movie_player,
            &state.movies,
            &state.match_state,
            rules,
            &state.persistence,
            &state.settings,
            &state.saved_games,
            shell_capture.is_some() || hidden_run.is_some(),
            runtime_pass.screen_shake_offset,
            picture_clock,
        )
        .filter(|_| state.external_launch.screen().is_none());
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let (limits, vsync_lead) = crate::app::redraw_policy::draw_limits(
            &state.platform,
            &state.renderer,
            &state.shell_art,
            &state.frontend,
            &state.movie_player,
            &state.movies,
            &state.match_state,
            rules,
            &state.settings,
            &state.saved_games,
            status_step,
        );
        let gate_started = if state.settings.vsync() && battlefield {
            acquire_done
        } else {
            draw_started
        };
        state
            .platform
            .redraw_gate
            .record_presented_with_lead(still, gate_started, limits, vsync_lead);
        if let Some(readback) = pending_gate_audit {
            let pixels = readback.finish(
                state.renderer.gpu.device(),
                submission.index(),
                crate::render::screenshot::READBACK_TIMEOUT,
            )?;
            state
                .platform
                .redraw_gate
                .audit_presented(pixels, unchanged);
        }
        if let (Some(identity), Some(readback)) = (entry_sequence_identity, pending_entry_sequence)
        {
            shell_capture
                .as_deref_mut()
                .expect("entry-sequence session exists for retained readback")
                .record_entry_sequence_submission(identity, readback, submission.index())?;
        }
        if let Some(dialog) = state.frontend.main_menu.keyboard_dialog_mut() {
            dialog.title.commit_presented();
        }
        if let Some(session) = shell_capture.as_deref_mut() {
            session.after_present(
                &mut crate::app::shell_capture_driver::EntryShellCaptureHost(state),
                presented_shell,
            )?;
        }
        if let Some(pending_capture) = pending_capture {
            let pixels = pending_capture.finish(
                state.renderer.gpu.device(),
                submission.index(),
                capture_timeout.expect("capture timeout exists with pending readback"),
            )?;
            let surface_format = state.renderer.gpu.config().format;
            let capture_terminal = if replay_capture_current_frame {
                let runtime = state
                    .match_state
                    .sim_runtime
                    .runtime()
                    .expect("rendered replay runtime");
                state
                    .match_state
                    .match_diagnostics
                    .complete_playback_capture(
                        runtime,
                        state.renderer.gpu.config().width,
                        state.renderer.gpu.config().height,
                        &pixels,
                    )?;
                true
            } else if shell_capture_current_frame {
                let session = shell_capture
                    .as_deref_mut()
                    .expect("shell capture session exists when readback completes");
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                let frontend =
                    crate::app::shell_capture_driver::shell_frontend_view(&state.frontend);
                let loading =
                    crate::app::shell_capture_driver::shell_loading_view_for_receipt(&state.loading);
                let movie_player =
                    crate::app::shell_capture_driver::shell_movie_player_view(&state.movie_player);
                let match_state =
                    crate::app::shell_capture_driver::shell_match_view(&state.match_state);
                session.complete(
                    &state.platform,
                    &state.config,
                    &mut state.renderer,
                    &state.shell_art,
                    &frontend,
                    &state.dialogs,
                    &state.shell_layout,
                    &loading,
                    &state.maps,
                    &state.movies,
                    movie_player,
                    &match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.audio.sfx_player,
                    &state.persistence,
                    &state.settings,
                    &state.saved_games,
                    surface_format,
                    &pixels,
                )?;
                session.is_terminal()
            } else {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                hidden_run
                    .expect("hidden run exists when readback completes")
                    .complete_after_readback(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &state.frontend,
                        &state.match_state,
                        rules,
                        crate::app::shell_rules::active_overlays(
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        &state.process_assets,
                        &state.settings,
                        surface_format,
                        &pixels,
                    )?
            };
            if capture_terminal {
                run.exit();
            }
        }
        if let Some(pending_screenshot) = pending_retail_screenshot {
            match pending_screenshot.finish(
                state.renderer.gpu.device(),
                submission.index(),
                crate::render::screenshot::READBACK_TIMEOUT,
            ) {
                Ok(pixels) => match crate::render::screenshot::write_retail_screenshot(
                    state.renderer.gpu.config().width,
                    state.renderer.gpu.config().height,
                    state.renderer.gpu.config().format,
                    &pixels,
                ) {
                    Ok(path) => log::info!("Saved screenshot {}", path.display()),
                    Err(error) => log::error!("Screenshot write failed: {error:#}"),
                },
                Err(error) => log::error!("Screenshot readback failed: {error}"),
            }
        }

        crate::app::loading::pump::after_loading_frame_presented(state)?;
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_capture::publish_if_due(
            &state.platform,
            &state.renderer,
            &mut state.diag,
            &mut state.match_state,
            state.frontend.chrome.screen(),
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
        );
        // Pump the spectator's completed GPU readback and publish its tile.
        // Poll never waits; a frame that is still in flight simply publishes
        // nothing this pass. `submission` is this frame's hand-off: mapping the
        // readback buffer before that thread submits rejects the submit.
        #[cfg(feature = "telemetry-dashboard")]
        crate::app::telemetry_map_view::poll_and_publish(
            &mut state.diag,
            &state.renderer,
            &submission,
        );

        Ok(FrameRenderOutcome::Presented)
    }
}

/// Once per presented frame: the Logic frames since the last one, for the
/// performance panel's Sim row. Exact captures, pauses and a frozen window read 0.
fn observe_performance_simulation(
    overlay: &crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    platform: &crate::app::PlatformState,
    screen: &GameScreen,
    match_state: &crate::app::match_runtime::state::MatchState,
    exact_capture: bool,
) {
    if *screen != GameScreen::InGame {
        overlay.clear_simulation_rate();
        return;
    }
    let held = exact_capture
        || match_state.presentation_paused(screen)
        || crate::app::state::focus_freeze_active(platform, match_state);
    if let Some(runtime) = match_state.sim_runtime.runtime() {
        overlay.observe_simulation_frame(
            runtime.simulation.session().binary_frame(),
            crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32,
            held,
        );
    }
}

fn performance_match_sample(
    host: &crate::app::match_runtime::sim_host::SimHost,
    frame_cache: &crate::app::presentation::frame_cache::PresentationFrameCache,
    loop_counts: crate::app::match_runtime::frame_pacer::LoopCounts,
) -> Option<crate::app::diagnostics::performance_overlay::MatchSample> {
    let frame = frame_cache.frame(host)?;
    Some(crate::app::diagnostics::performance_overlay::MatchSample {
        units: frame.objects().len() - frame.structures().len(),
        profile: host.runtime()?.simulation.frame_profile().totals_ns(),
        loop_counts,
    })
}

/// What the players pick while they choose their dropship loadouts, for an
/// observer, a live watcher or a replay: over the finished battlefield, under
/// the match's window text and software cursor.
#[allow(clippy::too_many_arguments)]
fn draw_loadout_overlay(
    platform: &crate::app::PlatformState,
    renderer: &mut crate::app::renderer_state::RendererState,
    screen: &GameScreen,
    match_state: &crate::app::match_runtime::state::MatchState,
    strings: &crate::app::strings::Strings,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    hidden: bool,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    let placement = battlefield_panel_placement(platform, renderer, screen, match_state, settings)
        .filter(|_| !hidden && !match_state.menus.is_open());
    let reach = placement.and_then(|placement| {
        crate::app::dropship_overlay::draw(
            renderer,
            crate::app::dropship_driver::choosing(match_state, strings)?,
            match_state.match_diagnostics.is_replay_playback(),
            placement,
            encoder,
            destination,
        )
    });
    renderer.loadout_overlay_reach.set(reach.unwrap_or(0));
}

#[cfg_attr(target_os = "android", allow(unused_variables))]
fn battlefield_panel_placement(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &GameScreen,
    match_state: &crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> Option<crate::app::diagnostics::performance_overlay::PanelPlacement> {
    use crate::app::diagnostics::performance_overlay::PanelPlacement;
    if *screen != GameScreen::InGame {
        return None;
    }
    let (x, y, width, _) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let (scale, origin) = renderer
        .tactical_zoom(screen)
        .map_or((1.0, (0, 0)), |zoom| {
            (zoom.percent as f32 / 100.0, zoom.origin)
        });
    #[cfg(target_os = "android")]
    let (left, top) = {
        let edge = crate::app::diagnostics::performance_overlay::EDGE;
        let window = platform.window.inner_size();
        let (_, dy) = crate::util::display_insets::frame_offset(
            renderer.render_size(screen),
            (window.width, window.height),
        );
        let lane = match_state.messages.x() as f32;
        (lane * scale - edge * scale, y as f32 * scale + dy as f32)
    };
    #[cfg(not(target_os = "android"))]
    let (left, top) = (
        origin.0 as f32 + x as f32 * scale,
        origin.1 as f32 + y as f32 * scale,
    );
    Some(PanelPlacement::top_left(
        left,
        top,
        width as f32 * scale,
        scale,
    ))
}

fn performance_match_panel(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    screen: &GameScreen,
    match_state: &crate::app::match_runtime::state::MatchState,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    collect_sample: bool,
) -> Option<crate::app::diagnostics::performance_overlay::MatchPanel> {
    let placement = battlefield_panel_placement(platform, renderer, screen, match_state, settings)?;
    Some(crate::app::diagnostics::performance_overlay::MatchPanel {
        placement,
        sample: collect_sample
            .then(|| {
                performance_match_sample(
                    &match_state.sim_runtime,
                    match_state.match_presentation.effects().frame_cache(),
                    platform.frame_pacer.loop_counts(),
                )
            })
            .flatten(),
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "entry bridge forwards disjoint owners into presentation::render::render_game"
)]
fn render_game_with_surrender(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    shell_art: &ShellArt,
    frontend: &FrontendState,
    dialogs: &DialogController,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &crate::app::process_assets::ProcessAssets,
    strings: &Strings,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    settings: &RetailOptionsProfile,
    random: &crate::app::process_random::ProcessRandom,
    encoder: &mut wgpu::CommandEncoder,
    times: render::GameRenderTimes,
    cadence: crate::app::presentation::tactical_composite::CompositeCadence,
) -> anyhow::Result<render::GameRenderOutput> {
    let rules_source =
        crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
    let software_cursor_active = crate::app::state::use_software_cursor(
        platform,
        renderer,
        shell_art,
        frontend,
        match_state,
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        settings,
    );
    let frontend_view = frontend.presentation_view(match_state.session_mode());
    let pres_match = match_state.presentation_mut_for_cursor(renderer, frontend.chrome.screen());
    let mut ctx = render::GameRenderCtx {
        platform,
        config,
        renderer,
        diag,
        shell_art,
        frontend: frontend_view,
        match_state: pres_match,
        software_cursor_active,
        shell_rules,
        process_assets,
        strings,
        audio,
        settings,
        random,
    };
    render::render_game(
        &mut ctx,
        encoder,
        times,
        cadence,
        |renderer, match_state| {
            let rules = crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            );
            let (draw, texts) = crate::app::frontend::online_shell_render::surrender_draw(
                &platform.ime,
                renderer,
                shell_art,
                frontend.chrome.screen(),
                dialogs,
                match_state,
                rules,
                strings,
            );
            renderer.window_ui.set_surrender_texts(texts);
            draw
        },
        |draw, pass, renderer, shell_art, screen| {
            if let Some(dialog) = draw.as_ref() {
                dialog.draw(pass, renderer, shell_art, screen);
            }
        },
    )
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    /// The panel counts every object but the buildings, also while a tick
    /// runs on the simulation thread: what the host lends for reading then
    /// is drawing's world copy, which holds no objects.
    #[test]
    fn the_unit_count_holds_while_a_tick_is_lent() {
        use crate::app::match_runtime::sim_host::SimHost;
        use crate::map::entities::EntityCategory;
        use crate::sim::{combat::Health, game_entity::GameEntity, runtime::SimRuntime};

        let mut sim = crate::sim::world::Simulation::new();
        let owner = sim.intern("Americans");
        let tank = sim.intern("GTNK");
        let yard = sim.intern("GACNST");
        for (id, kind, category) in [
            (1, tank, EntityCategory::Unit),
            (2, yard, EntityCategory::Structure),
            (3, tank, EntityCategory::Unit),
        ] {
            sim.entities_mut_for_test()
                .insert_pair(GameEntity::new_at_frame_zero_for_test(
                    id,
                    10 + id as u16,
                    10,
                    0,
                    0,
                    owner,
                    Health::new(100),
                    kind,
                    category,
                    0,
                    5,
                    false,
                ));
        }
        let mut host = SimHost::new(vera20k_core::sim_drivers());
        let mut frame_cache =
            crate::app::presentation::frame_cache::PresentationFrameCache::default();
        host.install(Some(SimRuntime::from_simulation(sim)));
        let units = |host: &SimHost,
                     cache: &crate::app::presentation::frame_cache::PresentationFrameCache| {
            performance_match_sample(host, cache, Default::default()).map(|sample| sample.units)
        };
        assert_eq!(units(&host, &frame_cache), Some(2));
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let prep = frame_cache.prepare_lend(&mut host);
        assert!(host.lend_prepared(
            Box::new(move |_| {
                wait.recv().unwrap();
                Box::new(())
            }),
            prep,
        ));
        assert_eq!(
            units(&host, &frame_cache),
            Some(2),
            "counted beside the lent tick"
        );
        go.send(()).unwrap();
        assert!(host.take_job_result().is_some());
    }

    #[test]
    fn hidden_campaign_result_polls_transport_during_stage_handoff() {
        let screen = GameScreen::MainMenu;
        assert!(match_screen_runs_while_hidden(&screen, true, || false));
        assert!(!match_screen_runs_while_hidden(&screen, false, || true));
        assert!(!match_screen_runs_while_hidden(
            &GameScreen::InGame,
            false,
            || false,
        ));
    }
}
