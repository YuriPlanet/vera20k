//! The `about_to_wait` steps extracted from the winit handler.
//!
//! Each step keeps its original order: startup admission and preparation,
//! tick-back servicing, per-frame shell services and wake calculation,
//! Android surface-less servicing, capture waits/rendering and the normal
//! render dispatch.

use super::*;

enum ServiceWake {
    Return,
    Wake(Option<Instant>),
}

impl App {
    pub(super) fn run_about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.about_to_wait_startup(event_loop) {
            return;
        }
        if self.about_to_wait_service_tick(event_loop) {
            return;
        }
        // A desktop startup error is shown in its own modal window; while it
        // is open the hidden game window must not render or service itself.
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        if self.shell_capture.is_none()
            && self.hidden_run.is_none()
            && let Some(state) = self.state.as_mut()
            && crate::app::startup_popup::drive(state, event_loop)
        {
            return;
        }
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        if self.shell_capture.is_none()
            && self.hidden_run.is_none()
            && let Some(state) = self.state.as_mut()
            && (state.platform.dashboard_is_open() || state.match_state.cheat_panel().gifts_enabled())
        {
            let in_game = matches!(state.frontend.chrome.screen(), GameScreen::InGame)
                && !state.exit.saying_goodbye();
            state.platform.drive_dashboard(
                event_loop,
                state.match_state.cheat_panel_mut(),
                &state.renderer,
                &mut state.audio,
                state.settings.color_vision_matrix(),
                in_game,
            );
        }
        let shell_scroll_wake = match self.about_to_wait_services(event_loop) {
            ServiceWake::Return => return,
            ServiceWake::Wake(wake) => wake,
        };
        #[cfg(target_os = "android")]
        if self.about_to_wait_android_without_surface(event_loop, shell_scroll_wake) {
            return;
        }
        if self.about_to_wait_capture_wait(event_loop, shell_scroll_wake) {
            return;
        }
        if self.about_to_wait_capture_render(event_loop, shell_scroll_wake) {
            return;
        }
        self.about_to_wait_render(event_loop, shell_scroll_wake);
        // A hidden spawn window with a test screen (`spawn_screen`) goes a
        // visible window's way, but no RedrawRequested comes to it: the draw
        // asked for above runs here.
        if let Some(state) = self.state.as_mut()
            && state.external_launch.screen().is_some()
            && (state.platform.frame_pacer.render_deferred()
                || state.platform.redraw_gate.next_pass(Instant::now())
                    == crate::app::match_runtime::redraw_gate::NextPass::Draw)
        {
            event_loop.set_control_flow(ControlFlow::Poll);
            self.window_event_redraw(event_loop);
        }
    }

    /// Returns true when the event-loop pass must stop here.
    fn about_to_wait_startup(&mut self, event_loop: &ActiveEventLoop) -> bool {
        // `resumed` and `about_to_wait` may share the first event-loop turn.
        // A newly created continuation must wait for new_events, otherwise
        // its work is joined to the preceding slice without servicing input.
        if self
            .pending_initialization
            .as_ref()
            .is_some_and(|job| !job.may_resume())
        {
            event_loop.set_control_flow(ControlFlow::Poll);
            return true;
        }
        if let Some(job) = self.pending_initialization.take() {
            self.accept_initialization_step(event_loop, job.advance());
            // One completed startup slice per event-loop pass, including the
            // final admission. Ordinary input starts only with the full state.
            return true;
        }
        if self.startup_preparation.is_some() {
            // Run the deferred shell work once the startup logo has ended and
            // any splash is on screen with its hold counting. The splash is
            // static, and native runs its rules initialization inside the same
            // hold.
            let startup_ready = match self.state.as_ref() {
                Some(state) => state
                    .startup
                    .deferred_shell_ready(state.movie_player.is_playing()),
                None => false,
            };
            if startup_ready
                && let Some(startup_preparation) = self.startup_preparation.take()
                && let Some(state) = self.state.as_mut()
            {
                startup_preparation.finish(state);
                state.platform.window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Poll);
            }
        }
        // For the performance panel's Ticks row.
        if let Some(state) = self.state.as_mut() {
            state.platform.frame_pacer.count_loop_turn();
            // macOS Cmd+Q during a match is the Escape key's press instead of
            // a process exit (see `quit_guard`). The monitor only records it
            // while a match is running; serving it here keeps the request out
            // of the render path and clears it when the menus are up.
            #[cfg(target_os = "macos")]
            {
                let in_match = *state.frontend.chrome.screen() == GameScreen::InGame
                    && !(state.match_state.match_diagnostics.is_replay_playback()
                        && !state.frontend.replays.playing());
                state.platform.quit_guard.set_in_match(in_match);
                if state.platform.quit_guard.take_quit_request() && in_match {
                    Self::escape_press_in_game(state);
                    state.platform.window.request_redraw();
                }
            }
        }
        false
    }

    /// Finishes a lent simulation tick, releases held window events and
    /// services the match at once. Returns true when a quit was requested.
    fn about_to_wait_service_tick(&mut self, event_loop: &ActiveEventLoop) -> bool {
        // A tick on the simulation thread has ended (its wake brought this
        // call): finish it, replay the window events it held, then service
        // the match at once, so the next tick leaves without waiting for a
        // redraw. Captures and hidden runs service only with their pictures.
        self.install_sim_wake();
        let tick_back = self.shell_capture.is_none()
            && self.hidden_run.is_none()
            && self.state.as_mut().is_some_and(|state| {
                state.match_state.sim_runtime.is_lent()
                    && state.match_state.sim_runtime.pass_may_run(false)
            });
        self.release_held_events(event_loop);
        // Commands bound to Switch controller buttons run as the key events
        // above do, once the tick is finished. Each may open a menu or stop
        // the match for the next, so each is admitted on its own.
        #[cfg(target_os = "horizon")]
        if let Some(state) = self.state.as_mut()
            && state.persistence.pending_load.is_none()
            && state.match_state.sim_runtime.pass_may_run(false)
        {
            let actions = state.platform.window.horizon_take_pad_actions();
            if !actions.is_empty() {
                crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
            }
            for id in actions {
                let layer = crate::app::input::precedence::input_layer(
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
                    &state.exit,
                );
                if !crate::app::input_driver::pad_command_admitted(&state.match_state, layer) {
                    break;
                }
                let Some(metadata) = crate::app::input::hotkeys::catalog::registered_commands()
                    .iter()
                    .find(|metadata| metadata.ini_name == id)
                else {
                    continue;
                };
                // As for a key: off-map lookups stay off the simulation's cell.
                let _input = state.process_assets.shared_cell_dummy.detach();
                crate::app::in_game_dispatch::hotkeys::handle_hotkey_pressed(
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
                    crate::app::input::hotkeys::HotkeyResolution::Command(metadata.command),
                    // The key only reaches developer chords, which pad rows
                    // never target; match the HUD's placeholder.
                    KeyCode::F24,
                );
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(state) = self.state.as_mut()
            && state.platform.focus.take_due_x11_focus_recheck()
        {
            // Use the normal focus handler, including deferral behind a tick.
            let window = state.platform.window.id();
            self.dispatch_window_event(event_loop, window, WindowEvent::Focused(false));
        }
        if tick_back
            && let Some(state) = self.state.as_mut()
            && !state.platform.focus.window_hidden()
        {
            let pass = Self::service_match_runtime(state, event_loop, true, true, false, false);
            if pass.quit_requested {
                return true;
            }
            // Its frames count toward the online picture's limit, as the
            // render pass's own do (`defer_online_render`).
            state
                .platform
                .frame_pacer
                .count_frames_without_present(pass.completed_frames);
        }
        false
    }

    /// Shell/background polls and the earliest service wake. `Return` means an
    /// owner asked the event loop to stop this pass.
    fn about_to_wait_services(&mut self, event_loop: &ActiveEventLoop) -> ServiceWake {
        let Some(state) = self.state.as_mut() else {
            return ServiceWake::Wake(None);
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if Self::poll_browser_exit(state, event_loop) {
            return ServiceWake::Return;
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        Self::recover_graphics(state, event_loop);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if Self::poll_network_goodbye(state, event_loop)
            || Self::close_after_graphics_loss(state, event_loop)
        {
            return ServiceWake::Return;
        }
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        if self.shell_capture.is_none()
            && self.hidden_run.is_none()
            && !state.platform.capture.running()
            && !Self::invisible_spawn_window(&state.platform, &state.external_launch)
        {
            self.discord_presence.update(
                state.settings.discord_presence(),
                &state.frontend,
                &state.match_state,
                &state.maps,
                &state.strings,
            );
        }
        Self::follow_window_full_screen(
            &mut state.platform,
            &state.config,
            &mut state.frontend,
            &mut state.match_state.menus,
            &mut state.settings,
        );
        #[cfg(target_os = "horizon")]
        {
            Self::apply_horizon_touch_pan(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &mut state.match_state,
                &state.settings,
                &state.exit,
            );
            let close = {
                let (keyboard_dialog, controller_dialog) =
                    state.frontend.main_menu.keyboard_and_controller_slots_mut();
                crate::app::input::controller::poll(
                    &state.platform,
                    &state.config,
                    keyboard_dialog.as_ref(),
                    controller_dialog,
                    state.frontend.shell_exit.is_some(),
                    &state.strings,
                )
            };
            if let Some(close) = close {
                crate::app::menus_driver::keyboard_input(
                    state,
                    crate::app::input::keyboard::KeyboardInput::ControllerClose(close),
                );
            }
        }
        // cursor lock: the OS drops the clip on focus loss /
        // Windows key, so re-assert the player's choice every frame while
        // the window is focused. Presentation-only, never part of the sim.
        // The cursor lock holds only during play: in a match with the
        // in-game menu closed (`OsPointer::in_match`).
        let in_play = *state.frontend.chrome.screen() == GameScreen::InGame
            && !state.match_state.menus.is_open();
        state.platform.follow_match_screen(in_play);
        state.platform.reassert_cursor_confinement();
        // Captures keep their sealed input; they never ask for an IME.
        // The browser's composed text waits with the window events a
        // tick on the simulation worker holds, so it cannot overtake a
        // key pressed before it ([`Self::release_held_events`]). Desktop
        // composition arrives as window events, which wait already.
        if self.shell_capture.is_none()
            && self.hidden_run.is_none()
            && !(cfg!(all(
                feature = "wasm-threads",
                target_arch = "wasm32",
                target_os = "unknown"
            )) && state.match_state.sim_runtime.is_lent())
        {
            crate::app::input::ime::sync(state);
        }
        let mut sounds = UiSounds::default();
        crate::app::shell_saved_seeds::update_saved_seed_browser_scroll(
            state.config.game_config(),
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            &state.maps,
            &state.match_state.input,
            &state.match_state.session,
            &mut state.match_state.sim_runtime,
            &mut state.process_assets,
            &state.strings,
            &mut state.random,
            &mut sounds,
            false,
        );
        crate::app::shell_skirmish_setups::update_skirmish_setups_scroll(
            &state.platform.window,
            &state.renderer,
            &mut state.shell_art,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.skirmish_aux,
            &mut state.frontend.multiplayer_shell_runtime,
            &state.maps,
            &state.match_state.input,
            &state.strings,
            &mut sounds,
            false,
        );
        crate::app::shell_driver::play_shell_sounds(
            &state.frontend.chrome,
            &state.shell_rules,
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio.sfx_player,
            sounds,
        );
        let live = self.shell_capture.is_none() && self.hidden_run.is_none();
        ServiceWake::Wake(Self::poll_service_deadlines(state, live))
    }

    /// Run in dispatch order. Keep the deadlines, so a single-owner poll
    /// only needs the fields its own interface asks for.
    fn poll_service_deadlines(state: &mut AppState, live: bool) -> Option<Instant> {
        use crate::app::input::coop_score;
        let deadlines = [
            #[cfg(target_os = "linux")]
            state.platform.focus.x11_focus_recheck(),
            crate::app::input::keyboard::poll_scroll_repeat(
                &state.platform.window,
                state.frontend.main_menu.keyboard_dialog_slot_mut(),
            ),
            {
                crate::app::persistence::commands::poll_autosave(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &mut state.match_state,
                    &mut state.persistence,
                    &state.settings,
                    &state.audio,
                    &state.diag,
                    &state.process_assets,
                );
                None
            },
            crate::app::online_driver::lan::poll(state),
            crate::app::shell_wol_driver::poll(state),
            Self::about_to_wait_poll_network_setup(state),
            crate::app::online_driver::setup::poll(state),
            if coop_score::active(&state.frontend.chrome, &state.frontend.scores) {
                coop_score::poll(&state.platform.window, &mut state.dialogs)
            } else {
                None
            },
            crate::app::input::sound::poll_scroll_repeat(
                &state.platform.window,
                &mut state.match_state.menus,
            ),
            Self::poll_route_page(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.movies,
                &mut state.dialogs,
                &state.shell_layout,
                &state.process_assets,
                &mut state.saved_games,
                &mut state.audio.sfx_player,
            ),
            #[cfg(any(
                windows,
                target_os = "macos",
                target_os = "linux",
                target_os = "android"
            ))]
            Self::about_to_wait_poll_mod_import(state),
            crate::app::shell_skirmish::poll_choose_map_scroll(
                &state.platform.window,
                &state.renderer,
                &state.frontend.chrome,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
            ),
            Self::about_to_wait_poll_skirmish_opponent_scroll(state),
            {
                let rules_source = state.frontend.chrome.rules_source();
                Self::poll_language_files(
                    &state.platform,
                    &state.config,
                    &mut state.frontend,
                    &mut state.maps,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &mut state.strings,
                )
            },
            Self::campaign_score_animation_deadline(&state.shell_art, &state.frontend),
        ];
        // Captures and hidden runs replay sealed input: they never read
        // the libraries, the login page's counts or the map pictures, no
        // box tells them of a mod, and they never check for an update.
        let live_deadline = if live {
            [
                Self::about_to_wait_poll_maps(state),
                crate::app::shell_wol::login_info::poll(
                    state.frontend.wol.as_ref(),
                    &mut state.frontend.login_info,
                ),
                crate::app::shell_maps::poll_pictures(
                    &state.platform,
                    &mut state.shell_art,
                    state.frontend.chrome.screen(),
                    &mut state.maps,
                    &state.settings,
                ),
                Self::about_to_wait_poll_mods(state),
                crate::app::shell_get_mods::poll_get_mods(
                    &state.platform.window,
                    state.config.game_config(),
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                ),
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                Self::poll_updater(state),
            ]
            .into_iter()
            .flatten()
            .min()
        } else {
            None
        };
        deadlines.into_iter().flatten().chain(live_deadline).min()
    }

    #[cfg(target_os = "android")]
    fn about_to_wait_android_without_surface(
        &mut self,
        event_loop: &ActiveEventLoop,
        shell_scroll_wake: Option<Instant>,
    ) -> bool {
        if self
            .state
            .as_ref()
            .is_some_and(|state| !state.renderer.gpu.has_surface())
        {
            let state = self.state.as_mut().expect("checked initialized app");
            let match_running = Self::match_runs_while_hidden(
                &state.platform,
                &state.frontend,
                &state.movie_player,
                &state.match_state,
            );
            let wake = if match_running {
                if Self::service_match_runtime(state, event_loop, true, true, false, false)
                    .quit_requested
                {
                    return true;
                }
                let service = Instant::now() + crate::app::match_runtime::frame_pacer::SERVICE_WAKE;
                Some(shell_scroll_wake.map_or(service, |wake| wake.min(service)))
            } else {
                shell_scroll_wake
            };
            // Android's input method commits text without waking winit
            // (winit#4673), so keep polling while its keyboard is up.
            let flow = if crate::app::input::ime::keyboard_active(state) {
                ControlFlow::Poll
            } else {
                // No surface and no running match: the loop is sleeping even
                // when a bounded service deadline wakes it later.
                if !match_running {
                    crate::util::observability::set_background_phase(
                        crate::util::observability::Phase::Sleeping,
                    );
                }
                wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
            };
            event_loop.set_control_flow(flow);
            return true;
        }
        false
    }

    /// Finished capture exit and one-shot render pacing.
    fn about_to_wait_capture_wait(
        &mut self,
        event_loop: &ActiveEventLoop,
        shell_scroll_wake: Option<Instant>,
    ) -> bool {
        if self.shell_capture.is_some() || self.hidden_run.is_some() {
            // A callback already queued by the platform can arrive after the
            // completed one-shot capture requested exit. Never render it again.
            if self
                .shell_capture
                .as_ref()
                .is_some_and(|session| session.is_finished())
                || self
                    .hidden_run
                    .as_ref()
                    .is_some_and(|session| session.is_finished())
            {
                event_loop.exit();
                return true;
            }
            if let Some(deadline) =
                self.capture_render_wait_until(Instant::now(), shell_scroll_wake)
            {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                return true;
            }
        }
        false
    }

    /// Hidden-run and shell-capture frames. Returns true when one rendered.
    fn about_to_wait_capture_render(
        &mut self,
        event_loop: &ActiveEventLoop,
        shell_scroll_wake: Option<Instant>,
    ) -> bool {
        if let (Some(state), Some(session)) = (self.state.as_mut(), self.hidden_run.as_mut()) {
            let outcome = match Self::render_frame(
                state,
                event_loop,
                None,
                Some(&mut *session),
                FramePass::Draw,
            ) {
                Ok(outcome) => outcome,
                Err(err) => {
                    log::error!("The {} could not render: {err:#}", session.name());
                    session.fail(format!("{} render failed: {err:#}", session.name()));
                    event_loop.exit();
                    return true;
                }
            };
            if capture_render_continues(&mut self.capture_render_not_before, outcome) {
                event_loop.set_control_flow(ControlFlow::Poll);
                return true;
            }
            if !session.is_finished() {
                let deadline = session.next_wake_deadline();
                self.capture_render_not_before = Some(deadline);
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    shell_scroll_wake.map_or(deadline, |service| deadline.min(service)),
                ));
            }
            return true;
        } else if let (Some(state), Some(session)) =
            (self.state.as_mut(), self.shell_capture.as_mut())
        {
            let outcome = match Self::render_frame(
                state,
                event_loop,
                Some(&mut *session),
                None,
                FramePass::Draw,
            ) {
                Ok(outcome) => outcome,
                Err(err) => {
                    log::error!("Shell capture render: {err:#}");
                    session.fail(format!("shell capture render failed: {err:#}"));
                    event_loop.exit();
                    return true;
                }
            };
            if capture_render_continues(&mut self.capture_render_not_before, outcome) {
                event_loop.set_control_flow(ControlFlow::Poll);
                return true;
            }
            if !session.is_finished() {
                let mut deadline = session.next_wake_deadline();
                self.capture_render_not_before = Some(deadline);
                if let Some(animation_deadline) =
                    Self::campaign_score_animation_deadline(&state.shell_art, &state.frontend)
                {
                    deadline = deadline.min(animation_deadline);
                }
                if let Some(service) = shell_scroll_wake {
                    deadline = deadline.min(service);
                }
                event_loop.set_control_flow(if deadline <= Instant::now() {
                    ControlFlow::Poll
                } else {
                    ControlFlow::WaitUntil(deadline)
                });
            }
            return true;
        }
        false
    }

    fn about_to_wait_render(
        &mut self,
        event_loop: &ActiveEventLoop,
        shell_scroll_wake: Option<Instant>,
    ) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        if Self::next_online_render_frame(
            &state.platform,
            &state.diag.frame_step,
            &state.frontend,
            &state.match_state,
        )
        .is_none()
        {
            state.platform.frame_pacer.clear_render_continuation();
        }
        if state.external_launch.screen().is_none()
            && Self::invisible_spawn_window(&state.platform, &state.external_launch)
        {
            // An invisible window receives no RedrawRequested; drive the
            // same frame directly, as the hidden capture drivers do. It
            // stands for a visible window, so a still picture is probed.
            let pass = match state.platform.redraw_gate.next_pass(Instant::now()) {
                crate::app::match_runtime::redraw_gate::NextPass::Probe => FramePass::Probe,
                crate::app::match_runtime::redraw_gate::NextPass::Draw => FramePass::Draw,
            };
            let deferred = matches!(
                Self::render_frame(state, event_loop, None, None, pass),
                Ok(FrameRenderOutcome::Deferred)
            );
            let watcher_has_backlog = Self::watcher_has_catch_up_frame(
                &state.platform,
                &state.diag.frame_step,
                &state.frontend,
                &state.match_state,
                &state.persistence,
                crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32,
            );
            event_loop.set_control_flow(if deferred || watcher_has_backlog {
                ControlFlow::Poll
            } else {
                ControlFlow::WaitUntil(Self::match_service_wake(
                    &state.platform.frame_pacer,
                    state.frontend.chrome.screen(),
                    &state.match_state,
                    Instant::now(),
                ))
            });
            return;
        }
        if Self::online_start_runs_while_hidden(&state.platform, &state.match_state) {
            // The relay is installed before its RTT barrier. Its IO
            // worker cannot advance the lobby, map or Ready on our behalf.
            crate::app::lan_service_driver::poll(
                state,
                crate::app::match_runtime::frame_pacer::wall_clock_ms(),
            );
            Self::drive_shell_exit(state);
            crate::app::loading::pump::advance_hidden_network_loading(state);
            event_loop.set_control_flow(ControlFlow::WaitUntil(Self::match_service_wake(
                &state.platform.frame_pacer,
                state.frontend.chrome.screen(),
                &state.match_state,
                Instant::now(),
            )));
            return;
        }
        if state.platform.frame_pacer.render_deferred() {
            event_loop.set_control_flow(ControlFlow::Poll);
            state.platform.window.request_redraw();
            return;
        }
        if state.platform.focus.window_hidden() {
            Self::about_to_wait_render_while_hidden(state, event_loop, shell_scroll_wake);
            return;
        }
        if state.platform.redraw_gate.next_pass(Instant::now())
            == crate::app::match_runtime::redraw_gate::NextPass::Probe
        {
            // The presented picture still stands, or the draw limits hold
            // the next one. Service the match as the hidden loop does; the
            // pass draws only once the picture changed and the limits let
            // it. Window events draw at once, and a moving picture or an
            // asked-for redraw draws as soon as the limits pass.
            Self::about_to_wait_render_probe(state, event_loop, shell_scroll_wake);
        } else {
            // A probe's wake must not outlive it: a past deadline would
            // spin this loop between refreshes.
            event_loop.set_control_flow(
                shell_scroll_wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
            );
            state.platform.window.request_redraw();
        }
    }

    fn about_to_wait_render_while_hidden(
        state: &mut AppState,
        event_loop: &ActiveEventLoop,
        shell_scroll_wake: Option<Instant>,
    ) {
        // A subscribed whole-map viewer reads its picture from the
        // frame this loop draws, not from the window. Draw it although
        // nobody sees the window, so a minimised match keeps
        // streaming; the GPU context renders that frame offscreen
        // because a minimised window has no surface to acquire.
        #[cfg(feature = "telemetry-dashboard")]
        let spectator_draws = {
            crate::app::telemetry_map_view::sync(
                &mut state.diag,
                &mut state.renderer,
                state.frontend.chrome.screen(),
                &mut state.match_state,
            );
            crate::app::telemetry_map_view::wants_frames_while_hidden(
                &state.diag,
                &state.renderer,
                state.frontend.chrome.screen(),
            )
        };
        #[cfg(not(feature = "telemetry-dashboard"))]
        let spectator_draws = false;
        if spectator_draws {
            match Self::render_frame(state, event_loop, None, None, FramePass::Draw) {
                Ok(FrameRenderOutcome::Deferred) => {
                    event_loop.set_control_flow(ControlFlow::Poll);
                    state.platform.window.request_redraw();
                }
                outcome => {
                    if let Err(err) = outcome {
                        log::error!("Spectator render: {err:#}");
                    }
                    event_loop.set_control_flow(ControlFlow::WaitUntil(
                        Instant::now() + std::time::Duration::from_millis(8),
                    ));
                }
            }
        } else if Self::match_runs_while_hidden(
            &state.platform,
            &state.frontend,
            &state.movie_player,
            &state.match_state,
        ) {
            // Minimised or fully covered, but the match is not frozen:
            // keep the world and the audio service advancing without
            // drawing frames no one can see. The service is not the
            // output gate: the `WM_ACTIVATEAPP` silence comes from
            // `set_window_active`, which the minimise's deactivation
            // edge reaches first. macOS stops presenting to an occluded
            // layer, so this loop cannot ride on redraws; it wakes at
            // half the pacer bucket to hold the cadence.
            if Self::service_match_runtime(state, event_loop, true, true, false, false)
                .quit_requested
            {
                return;
            }
            let watcher_has_backlog = Self::watcher_has_catch_up_frame(
                &state.platform,
                &state.diag.frame_step,
                &state.frontend,
                &state.match_state,
                &state.persistence,
                crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32,
            );
            event_loop.set_control_flow(if watcher_has_backlog {
                ControlFlow::Poll
            } else {
                ControlFlow::WaitUntil(Self::match_service_wake(
                    &state.platform.frame_pacer,
                    state.frontend.chrome.screen(),
                    &state.match_state,
                    Instant::now(),
                ))
            });
        } else {
            // Nothing on screen to keep fresh: draw no frames until a
            // window event (including the un-occlude edge). The shell's
            // services still wake it, so a lobby, a LAN room or a Quick
            // Match search keeps answering while the player is in
            // another window. A bounded service deadline is still a sleep,
            // not a stalled frame loop.
            crate::util::observability::set_background_phase(
                crate::util::observability::Phase::Sleeping,
            );
            event_loop.set_control_flow(
                shell_scroll_wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
            );
        }
    }

    fn about_to_wait_render_probe(
        state: &mut AppState,
        event_loop: &ActiveEventLoop,
        shell_scroll_wake: Option<Instant>,
    ) {
        // The presented picture still stands, or the draw limits hold
        // the next one. Service the match as the hidden loop does; the
        // pass draws only once the picture changed and the limits let
        // it. Window events draw at once, and a moving picture or an
        // asked-for redraw draws as soon as the limits pass.
        let watcher_has_backlog = Self::watcher_has_catch_up_frame(
            &state.platform,
            &state.diag.frame_step,
            &state.frontend,
            &state.match_state,
            &state.persistence,
            crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32,
        );
        let pass = (watcher_has_backlog || state.platform.redraw_gate.probe_due(Instant::now()))
            .then(|| Self::render_frame(state, event_loop, None, None, FramePass::Probe));
        match pass {
            Some(Ok(FrameRenderOutcome::Deferred)) => {
                event_loop.set_control_flow(ControlFlow::Poll);
                state.platform.window.request_redraw();
            }
            outcome => {
                if let Some(Err(err)) = outcome {
                    log::error!("Render: {err:#}");
                }
                let now = Instant::now();
                let watcher_still_has_backlog = Self::watcher_has_catch_up_frame(
                    &state.platform,
                    &state.diag.frame_step,
                    &state.frontend,
                    &state.match_state,
                    &state.persistence,
                    crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32,
                );
                if watcher_still_has_backlog {
                    event_loop.set_control_flow(ControlFlow::Poll);
                } else if state.platform.redraw_gate.next_pass(now)
                    == crate::app::match_runtime::redraw_gate::NextPass::Draw
                {
                    event_loop.set_control_flow(
                        shell_scroll_wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
                    );
                    state.platform.window.request_redraw();
                } else {
                    // The next frame's due time wakes the loop too,
                    // so its tick and picture come on time.
                    let frame_due = Self::next_local_frame_due(
                        &state.platform.frame_pacer,
                        state.frontend.chrome.screen(),
                        &state.match_state,
                        now,
                    );
                    let wake = state.platform.redraw_gate.probe_wake(now, frame_due);
                    event_loop.set_control_flow(ControlFlow::WaitUntil(
                        shell_scroll_wake.map_or(wake, |service| service.min(wake)),
                    ));
                }
            }
        }
    }

    fn about_to_wait_poll_network_setup(state: &mut AppState) -> Option<Instant> {
        let route = state.frontend.chrome.shell_route();
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(route, state.frontend.chrome.screen()),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let session_mode = state.match_state.session_mode();
        crate::app::shell_network_setup::poll(
            &mut state.platform,
            &state.config,
            &state.renderer,
            route,
            &mut state.frontend.wol,
            &state.frontend.wol_lobby_globals,
            &mut state.frontend.network_setup_protocol,
            &mut state.frontend.multiplayer_setup,
            &state.frontend.multiplayer_shell_runtime,
            &state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            &state.shell_layout,
            &state.maps,
            &mut state.match_state.session,
            session_mode,
            rules,
            &state.process_assets,
            &state.strings,
        )
    }

    #[cfg(any(
        windows,
        target_os = "macos",
        target_os = "linux",
        target_os = "android"
    ))]
    fn about_to_wait_poll_mod_import(state: &mut AppState) -> Option<Instant> {
        let on_mods_page = crate::app::input::precedence::route_page(
            &state.frontend,
            &state.saved_games,
            &state.movies,
        ) == ScreenPage::Mods;
        let (next, should_quit) = crate::app::shell_mod_import::poll_mod_import(
            &state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut state.frontend.mods,
            &mut state.dialogs,
            &state.process_assets,
            &state.strings,
            &state.settings,
            on_mods_page,
            &mut state.exit,
        );
        if should_quit {
            let rules_source = state.frontend.chrome.rules_source();
            Self::confirm_quit(
                &state.platform,
                &state.config,
                &state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.dialogs,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
            );
        }
        next
    }

    fn about_to_wait_poll_skirmish_opponent_scroll(state: &mut AppState) -> Option<Instant> {
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let on_skirmish_screen =
            crate::app::input::precedence::input_layer(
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
                &state.exit,
            ) == crate::app::input::precedence::InputLayer::Screen(ScreenPage::Skirmish);
        crate::app::shell_skirmish::poll_skirmish_opponent_scroll(
            &state.platform.window,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            on_skirmish_screen,
        )
    }

    fn about_to_wait_poll_maps(state: &mut AppState) -> Option<Instant> {
        let online = crate::app::shell_maps::library_requested(
            state.frontend.chrome.shell_route(),
            &state.frontend.skirmish_shell_state,
            state.frontend.wol.is_some(),
            state.external_launch.is_external(),
        );
        crate::app::shell_maps::poll(
            &state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.frontend.multiplayer_shell_runtime,
            state.frontend.scores.coop_score_page_mut(),
            &mut state.maps,
            &state.process_assets,
            online,
        )
    }

    fn about_to_wait_poll_mods(state: &mut AppState) -> Option<Instant> {
        if !state.frontend.mods.has_pending_poll() {
            return None;
        }
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let at_rest = crate::app::state::main_menu_at_rest(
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
            &state.startup,
            &state.exit,
        );
        match state.frontend.mods.poll(at_rest) {
            crate::app::mods::ModPoll::Idle => None,
            crate::app::mods::ModPoll::RetryAt(due) => Some(due),
            crate::app::mods::ModPoll::OpenNotice(text) => {
                crate::app::shell_main_menu::open_shell_notice(
                    &state.platform.window,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    text,
                );
                None
            }
        }
    }
}
