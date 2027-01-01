//! Window-event families extracted from the winit handler.
//!
//! The winit entry point routes each event through the same ordered gates as
//! before: startup ownership, input lending, Android classic touch, raw
//! touch mapping, replay/watcher input, capture-mode sealing, shared input
//! tracking and finally the event-family handlers below.

use super::*;

impl App {
    pub(super) fn dispatch_window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        event: WindowEvent,
    ) {
        // The startup recovery dialog is modal over the hidden game window:
        // its own events go to its handler, and the hidden window's events are
        // ignored meanwhile.
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        if let Some(state) = self.state.as_mut()
            && state.startup_popup.active()
        {
            if state.startup_popup.owns(_id) {
                crate::app::startup_popup::handle_window_event(state, event_loop, event);
            }
            return;
        }
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        if let Some(state) = self.state.as_mut()
            && _id != state.platform.window.id()
        {
            state.platform.handle_dashboard_event(
                _id,
                event,
                state.match_state.cheat_panel_mut(),
                &mut state.audio,
            );
            state.match_state.cheat_panel_mut().persist_gift_mode(
                &mut state.settings,
                state
                    .config
                    .game_config()
                    .map(|cfg| cfg.paths.settings_dir()),
            );
            return;
        }
        // Android may deliver a queued redraw after suspension. Keep focus and
        // input-release events flowing, but never render on a destroyed surface.
        #[cfg(target_os = "android")]
        if matches!(event, WindowEvent::RedrawRequested)
            && self
                .state
                .as_ref()
                .is_some_and(|state| !state.renderer.gpu.has_surface())
        {
            return;
        }
        if let Some(job) = &mut self.pending_initialization {
            if job.window_id() == _id {
                if matches!(event, WindowEvent::CloseRequested) {
                    self.pending_initialization = None;
                    event_loop.exit();
                } else if matches!(
                    &event,
                    WindowEvent::Focused(_)
                        | WindowEvent::Occluded(_)
                        | WindowEvent::Resized(_)
                        | WindowEvent::CursorEntered { .. }
                        | WindowEvent::CursorLeft { .. }
                        | WindowEvent::CursorMoved { .. }
                ) {
                    // The normal platform/input owners receive these edges
                    // once the state exists. No startup-only focus authority.
                    job.defer_window_event(event);
                }
            }
            return;
        }
        // The hidden window only waits for its network goodbyes to finish.
        if self
            .state
            .as_ref()
            .is_some_and(|state| state.exit.saying_goodbye())
        {
            return;
        }
        // The Lock Cursor option in the browser: while the page holds the
        // pointer, the game's cursor is where the mouse's motion took it
        // (`PlatformState::browser_cursor_position`). Skip synthetic touch
        // events and already-recorded locked/replayed cursor moves.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let event = {
            let rewrite_browser_cursor = !self.dispatching_touch && !self.replaying_cursor_moved;
            match (event, self.state.as_mut()) {
                (
                    WindowEvent::CursorMoved {
                        device_id,
                        position,
                    },
                    Some(state),
                ) if rewrite_browser_cursor => WindowEvent::CursorMoved {
                    device_id,
                    position: state.platform.browser_cursor_position(position),
                },
                (event, _) => event,
            }
        };
        // Any event but a redraw may change the next picture; pointer motion
        // alone has a limit of its own.
        if let Some(state) = self.state.as_mut() {
            match event {
                WindowEvent::RedrawRequested => {}
                WindowEvent::CursorMoved { .. } | WindowEvent::AxisMotion { .. } => {
                    state.platform.redraw_gate.note_pointer_motion();
                }
                _ => state.platform.redraw_gate.note_input(),
            }
        }
        // docs/en/sim-thread.md: an event may write the world, which takes it
        // back from a tick still on the simulation thread. The browser's main
        // thread cannot wait for that, and on desktop the wait would hold the
        // picture. Every event but a redraw waits, in order, for the pass that
        // finds the tick back ([`Self::release_held_events`]). On desktop,
        // pointer motion with nothing held ahead of it goes on, so the cursor
        // keeps following the hand; a motion that writes the world waits there
        // for the tick instead.
        let pointer_motion = !cfg!(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        )) && matches!(event, WindowEvent::CursorMoved { .. })
            && self.held_window_events.is_empty();
        if !matches!(event, WindowEvent::RedrawRequested)
            && !pointer_motion
            && self
                .state
                .as_ref()
                .is_some_and(|state| state.match_state.sim_runtime.is_lent())
        {
            self.held_window_events.push((_id, event));
            if let Some(state) = self.state.as_mut() {
                state.platform.hold_window_events();
            }
            return;
        }
        let shell_capture_active = self.shell_capture.is_some();
        let hidden_run_active = self.hidden_run.is_some();
        // Take the raw contact before either Android classic controls or the
        // touch mapper can turn its release into a battlefield click.
        if !shell_capture_active
            && !hidden_run_active
            && let WindowEvent::Touch(touch) = &event
            && let Some(state) = self.state.as_mut()
            && state.loading.campaign_touch(touch)
        {
            state.platform.window.request_redraw();
            return;
        }
        // Set while this call re-dispatches a touch's mouse events: those carry
        // the parked touch cursor, not the hardware pointer.
        let from_touch = self.dispatching_touch;

        #[cfg(target_os = "android")]
        let route_classic = match self.window_event_android_prelude(
            event_loop,
            _id,
            &event,
            shell_capture_active,
            hidden_run_active,
        ) {
            Some(route_classic) => route_classic,
            None => return,
        };
        #[cfg(not(any(target_os = "linux", target_os = "horizon")))]
        if self.window_event_touch(
            event_loop,
            _id,
            &event,
            shell_capture_active,
            hidden_run_active,
            #[cfg(target_os = "android")]
            route_classic,
        ) {
            return;
        }
        if self.window_event_loading_input(&event, from_touch) {
            return;
        }
        if self.window_event_replay_observer(event_loop, &event) {
            return;
        }
        if self.window_event_capture_modes(
            event_loop,
            &event,
            shell_capture_active,
            hidden_run_active,
        ) {
            return;
        }
        if self.window_event_pre_dispatch(event_loop, &event) {
            return;
        }
        self.window_event_final(event_loop, event, from_touch);
    }

    #[cfg(target_os = "android")]
    fn window_event_android_prelude(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        event: &WindowEvent,
        shell_capture_active: bool,
        hidden_run_active: bool,
    ) -> Option<bool> {
        #[cfg(target_os = "android")]
        let route_classic = matches!(event, WindowEvent::Touch(_) | WindowEvent::RedrawRequested)
            && self.state.as_mut().is_some_and(|state| {
                let screen = state.frontend.chrome.screen();
                let battlefield = !shell_capture_active
                    && !hidden_run_active
                    && *screen == GameScreen::InGame
                    && state.persistence.pending_load.is_none()
                    && state.settings.classic_touch()
                    && !crate::touch_hud::active()
                    && !state.movie_player.is_playing()
                    && crate::app::input::precedence::input_layer(
                        &state.platform,
                        &state.renderer,
                        &state.shell_art,
                        &state.frontend,
                        &state.movie_player,
                        &state.movies,
                        &state.match_state,
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                screen,
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        &state.settings,
                        &state.saved_games,
                        &state.exit,
                    ) == InputLayer::Screen(ScreenPage::Battlefield);
                super::classic_touch::route(&mut state.match_state, battlefield)
            });
        #[cfg(target_os = "android")]
        if route_classic
            && matches!(event, WindowEvent::RedrawRequested)
            && let Some(state) = self.state.as_mut()
            && let Some(cursor) = (super::classic_touch::Surface {
                platform: &state.platform,
                renderer: &state.renderer,
                settings: &state.settings,
            })
            .poll_aim(&mut state.match_state)
        {
            self.dispatching_touch = true;
            self.dispatch_window_event(event_loop, _id, cursor);
            self.dispatching_touch = false;
        }

        #[cfg(target_os = "android")]
        if let WindowEvent::PanGesture { delta, .. } = &event {
            if !shell_capture_active
                && !hidden_run_active
                && let Some(state) = self.state.as_mut()
                && *state.frontend.chrome.screen() == GameScreen::InGame
                && !state.match_state.paused()
                && state.persistence.pending_load.is_none()
            {
                crate::app::input::camera::pan_window_pixels(
                    &mut state.match_state.input,
                    state.renderer.frame_scale(state.frontend.chrome.screen()),
                    -delta.x,
                    -delta.y,
                );
                state.platform.window.request_redraw();
            }
            return None;
        }
        Some(route_classic)
    }

    #[cfg(not(any(target_os = "linux", target_os = "horizon")))]
    fn window_event_touch(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        event: &WindowEvent,
        shell_capture_active: bool,
        hidden_run_active: bool,
        #[cfg(target_os = "android")] route_classic: bool,
    ) -> bool {
        if shell_capture_active || hidden_run_active {
            return false;
        }
        let WindowEvent::Touch(touch) = event else {
            return false;
        };
        {
            let Some(state) = self.state.as_mut() else {
                return true;
            };
            if state.persistence.pending_load.is_some() {
                return true;
            }
            // Android has no Escape key to offer, so a touch skips a playing
            // movie the way Escape does on desktop. An external mouse or
            // trackpad still does not: its clicks stay consumed and ignored
            // while a movie plays, exactly as on every other platform.
            #[cfg(target_os = "android")]
            if matches!(touch.phase, winit::event::TouchPhase::Started)
                && state.movie_player.is_playing()
            {
                log::info!("Touch skipped the movie");
                state.movie_player.skip();
                state.platform.window.request_redraw();
                return true;
            }
        }
        #[cfg(target_os = "android")]
        if route_classic {
            self.window_event_touch_classic(event_loop, _id, touch);
            return true;
        }
        let Some(state) = self.state.as_mut() else {
            return true;
        };
        let in_game = *state.frontend.chrome.screen() == GameScreen::InGame;
        let scale = state.platform.window.scale_factor();
        self.window_event_touch_translate(event_loop, _id, touch, in_game, scale);
        true
    }

    #[cfg(target_os = "android")]
    fn window_event_touch_classic(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        touch: &winit::event::Touch,
    ) {
        let now = Instant::now();
        let mut pending = None;
        while let Some(state) = self.state.as_mut() {
            let surface = super::classic_touch::Surface {
                platform: &state.platform,
                renderer: &state.renderer,
                settings: &state.settings,
            };
            let super::classic_touch::Delivery::Mouse {
                events,
                fire,
                placement,
            } = surface.translate(&mut state.match_state, touch, now, pending)
            else {
                if state.match_state.messages.editing() {
                    crate::app::input_driver::chat_send_touch(state);
                } else {
                    crate::app::input_driver::chat_open_touch_edit(state);
                }
                break;
            };
            if fire {
                state.match_state.input.set_touch_force_fire(true);
            }
            self.dispatching_touch = true;
            for event in events.into_iter().flatten() {
                self.dispatch_window_event(event_loop, _id, event);
            }
            self.dispatching_touch = false;
            if fire && let Some(state) = self.state.as_mut() {
                state.match_state.input.set_touch_force_fire(false);
            }
            pending = placement;
            if pending.is_none() {
                break;
            }
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "horizon")))]
    fn window_event_touch_translate(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        touch: &winit::event::Touch,
        in_game: bool,
        scale: f64,
    ) {
        let output = {
            let Some(state) = self.state.as_mut() else {
                return;
            };
            #[cfg(any(
                target_os = "android",
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            ))]
            if matches!(touch.phase, winit::event::TouchPhase::Started) {
                let hud = crate::app::mobile_hud::gestures(
                    state.frontend.chrome.screen(),
                    state.match_state.menus.is_open(),
                );
                state
                    .match_state
                    .input
                    .touch_mapper_mut()
                    .set_touch_hud(hud);
            }
            #[cfg(target_os = "android")]
            {
                // Camera Stick off ⇒ one-finger pan. Stay on left-button
                // Drag for the radar, placement/superweapon aim, and
                // whatever covers the match (dialogs, cheat panel, layout edit).
                let mut one_finger = in_game && state.settings.touch_one_finger_pan();
                if one_finger {
                    if state.match_state.input.targeting_mode().is_some()
                        || Self::modal_or_menu_open(&state.match_state, &state.frontend)
                        || state.match_state.cheat_panel().is_open()
                        || crate::app::input::layout_edit::active(
                            &state.match_state.match_presentation,
                        )
                    {
                        one_finger = false;
                    } else {
                        let rules = crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.chrome.shell_route(),
                                state.frontend.chrome.screen(),
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        );
                        let over_radar =
                            crate::app::presentation::sidebar_render::is_cursor_over_radar_gadget(
                                &state.platform,
                                &state.renderer,
                                state.frontend.chrome.screen(),
                                &state.match_state.sim_runtime,
                                &state.match_state.input,
                                &state.match_state.match_presentation,
                                rules,
                                &state.settings,
                            );
                        if over_radar {
                            one_finger = false;
                        }
                    }
                }
                state
                    .match_state
                    .input
                    .touch_mapper_mut()
                    .set_one_finger_pan(one_finger);
            }
            let output = state.match_state.input.touch_mapper_mut().translate(
                touch,
                Instant::now(),
                in_game,
                scale,
            );
            // The pointer is the finger's until a real mouse moves again.
            state.match_state.input.set_cursor_from_touch(true);
            output
        };
        #[cfg(target_os = "android")]
        if self.window_event_touch_chat(touch, in_game, &output) {
            return;
        }
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        let output = self.window_event_touch_aim(touch, output, in_game);
        {
            let Some(state) = self.state.as_mut() else {
                return;
            };
            if let Some(pinch) = output.pinch
                && in_game
            {
                // The map follows the fingers and, where the player
                // zooms on Android, their spread zooms it; the camera
                // clamp keeps the view on the playable area.
                let blocked = state.match_state.paused()
                    || state.match_state.is_input_locked()
                    || state.match_state.menus.is_open();
                let (input, world) = state.match_state.camera_mut();
                crate::app::input::camera::apply_touch_pinch(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    input,
                    world,
                    &state.settings,
                    blocked,
                    pinch,
                );
            }
        }
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        let (held, tapped) = (output.held, output.tapped);
        self.dispatching_touch = true;
        for event in output.events.into_iter().flatten() {
            self.dispatch_window_event(event_loop, _id, event);
        }
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        self.window_event_touch_after_events(event_loop, _id, touch, held, tapped);
        self.dispatching_touch = false;
    }

    #[cfg(target_os = "android")]
    fn window_event_touch_chat(
        &mut self,
        touch: &winit::event::Touch,
        in_game: bool,
        output: &crate::app::input::touch::TouchOutput,
    ) -> bool {
        let Some(state) = self.state.as_mut() else {
            return true;
        };
        let right = output.events.iter().flatten().any(|event| {
            matches!(
                event,
                WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    button: MouseButton::Right,
                    ..
                }
            )
        });
        let inside = crate::app::input::messages::lane_contains_window_px(
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.match_state.messages,
            touch.location.x as i32,
            touch.location.y as i32,
        );
        // A long press on the lane opens the chat edit; a
        // two-finger tap stays a right click there too.
        if in_game && right && !output.two_finger_tap && inside {
            crate::app::input_driver::chat_open_touch_edit(state);
            return true;
        }
        // Android: once the chat edit is open, a fresh tap on the
        // lane sends it, standing in for the keyboard's Enter. The
        // finger that opened the edit must not: its lift would
        // send an empty line and close the edit at once.
        if in_game
            && inside
            && matches!(touch.phase, winit::event::TouchPhase::Started)
            && crate::app::input_driver::chat_send_touch(state)
        {
            return true;
        }
        false
    }

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    fn window_event_touch_aim(
        &mut self,
        touch: &winit::event::Touch,
        output: crate::app::input::touch::TouchOutput,
        _in_game: bool,
    ) -> crate::app::input::touch::TouchOutput {
        let Some(state) = self.state.as_mut() else {
            return output;
        };
        let output = {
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
            crate::app::mobile_hud::aim_touch(&mut ctx, touch, output)
        };
        output
    }

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    fn window_event_touch_after_events(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        touch: &winit::event::Touch,
        held: bool,
        tapped: bool,
    ) {
        if (held || tapped)
            && let Some(state) = self.state.as_mut()
        {
            if held {
                let handled = {
                    let frontend = state
                        .frontend
                        .presentation_view(state.match_state.session_mode());
                    let ctx = crate::app::mobile_hud::MobileHudCtx {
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
                    crate::app::mobile_hud::long_press(&ctx)
                };
                if handled {
                    state.match_state.input.touch_mapper_mut().end_held();
                } else {
                    let events = state
                        .match_state
                        .input
                        .touch_mapper_mut()
                        .begin_held_box(touch.device_id);
                    for event in events.into_iter().flatten() {
                        self.dispatch_window_event(event_loop, _id, event);
                    }
                }
            } else if {
                let frontend = state
                    .frontend
                    .presentation_view(state.match_state.session_mode());
                let ctx = crate::app::mobile_hud::MobileHudCtx {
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
                crate::app::mobile_hud::tapped(&ctx)
            } {
                let mut sounds = crate::app::ui_sound::UiSounds::default();
                let rules_source = state.frontend.chrome.rules_source();
                crate::app::in_game_dispatch::hotkeys::execute_type_select_tap(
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
                );
                crate::app::ui_sound::play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        rules_source,
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
        }
    }

    fn window_event_loading_input(&mut self, event: &WindowEvent, from_touch: bool) -> bool {
        let Some(state) = self.state.as_mut() else {
            return true;
        };
        use crate::app::loading::pump::CampaignButton;
        let consumed = match event {
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => state.loading.campaign_input(
                CampaignButton::Key(event.physical_key),
                event.state.is_pressed(),
                *is_synthetic || from_touch,
                event.repeat,
                Some(&event.logical_key),
            ),
            WindowEvent::MouseInput {
                button,
                state: edge,
                ..
            } => state.loading.campaign_input(
                CampaignButton::Mouse(*button),
                edge.is_pressed(),
                from_touch,
                false,
                None,
            ),
            _ => false,
        };
        if consumed {
            state.platform.window.request_redraw();
            return true;
        }
        crate::app::state::sync_cursor_space(
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.input,
        );
        false
    }

    fn window_event_replay_observer(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: &WindowEvent,
    ) -> bool {
        let Some(state) = self.state.as_mut() else {
            return true;
        };
        let replay = state.match_state.match_diagnostics.is_replay_playback();
        let in_game = *state.frontend.chrome.screen() == GameScreen::InGame;
        let watching = !replay && in_game && state.match_state.is_watching();
        let replay_observer = replay
            && in_game
            && (state.frontend.replays.playing()
                || state
                    .match_state
                    .sim_runtime
                    .runtime()
                    .is_some_and(|rt| rt.simulation.session().replay_observer()));
        let observer_mouse = watching || replay_observer;
        let modal_or_menu_open = Self::modal_or_menu_open(&state.match_state, &state.frontend);
        if replay && (modal_or_menu_open || matches!(event, WindowEvent::Focused(false))) {
            state.match_state.match_diagnostics.cancel_replay_drag();
        }
        if (replay || watching) && !modal_or_menu_open {
            match event {
                WindowEvent::CloseRequested if replay && !state.frontend.replays.playing() => {
                    event_loop.exit();
                    return true;
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    Self::window_event_replay_key(
                        event_loop, state, event, watching, in_game, replay,
                    );
                    return true;
                }
                WindowEvent::CursorMoved { position, .. } => {
                    Self::window_event_replay_cursor_moved(state, position);
                    return true;
                }
                WindowEvent::MouseInput {
                    state: button_state,
                    button,
                    ..
                } => {
                    Self::window_event_replay_mouse(
                        state,
                        *button,
                        button_state.is_pressed(),
                        observer_mouse,
                    );
                    return true;
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    Self::window_event_replay_wheel(state, *delta, observer_mouse);
                    return true;
                }
                WindowEvent::Ime(_) if watching => {}
                // A watcher or a replay opened from the shell uses the normal
                // close path, including any pending online match cleanup.
                WindowEvent::CloseRequested
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(_)
                | WindowEvent::Occluded(_)
                | WindowEvent::RedrawRequested
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::CursorLeft { .. } => {}
                _ => return true,
            }
        }
        false
    }

    fn window_event_replay_key(
        event_loop: &ActiveEventLoop,
        state: &mut AppState,
        event: &KeyEvent,
        watching: bool,
        in_game: bool,
        replay: bool,
    ) {
        if let PhysicalKey::Code(code) = event.physical_key {
            let pressed = event.state.is_pressed();
            // The modules' hotkeys read Shift/Ctrl/Alt from the
            // key edges, as a player's keys do below.
            state.match_state.input.record_modifier_key_event(
                &mut state.platform.modifiers,
                event.physical_key,
                &event.logical_key,
                event.state,
                false,
            );
            let rules_source = state.frontend.chrome.rules_source();
            // Global window chords (Alt+Enter fullscreen,
            // Ctrl+Alt+F performance overlay, Ctrl+Alt+G thread
            // stats, Ctrl+Alt+L / ScrollLock cursor lock) run ahead
            // of viewer keys, just as in `route_input`.
            if Self::window_key(
                &mut state.platform,
                &mut state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.maps,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &mut state.strings,
                &state.settings,
                event,
            ) {
                return;
            }
            if watching {
                // An open IME composition owns pressed keys (`app::input::ime`).
                if pressed && state.platform.ime.composing() {
                    return;
                }
                let unmodified = event.key_without_modifiers();
                let edge = crate::app::types::InGameKeyEdge {
                    physical: code,
                    logical: &event.logical_key,
                    unmodified: &unmodified,
                    location: event.location,
                    state: event.state,
                    repeat: event.repeat,
                    text: event.text.as_deref(),
                };
                if crate::app::input_driver::watcher_chat_key_edge(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    &state.shell_rules,
                    &state.strings,
                    &state.settings,
                    &edge,
                ) {
                    release_held_key(&mut state.match_state.input, event);
                    return;
                }
            }
            // On the replay screen these keys operate the timeline
            // before observer hotkeys such as Page Up for HD art.
            let plain_key = !pressed || state.platform.modifiers.live().is_empty();
            if replay && in_game && plain_key && pressed && !event.repeat {
                use crate::app::match_diagnostics::ReplayButton;
                let action = match code {
                    KeyCode::Space => Some(ReplayButton::PlayPause),
                    KeyCode::PageUp => Some(ReplayButton::Back),
                    KeyCode::PageDown => Some(ReplayButton::Forward),
                    KeyCode::Home => Some(ReplayButton::Start),
                    KeyCode::End => Some(ReplayButton::End),
                    KeyCode::Comma => Some(ReplayButton::Previous),
                    KeyCode::Period => Some(ReplayButton::Next),
                    _ => None,
                };
                if let Some(button) = action
                    && state.match_state.match_diagnostics.replay_button(button)
                {
                    state.platform.window.request_redraw();
                    return;
                }
            }
            if in_game && pressed && !event.repeat {
                let unmodified = event.key_without_modifiers();
                let logical = crate::app::input::hotkeys::binding_logical_key(
                    &event.logical_key,
                    &unmodified,
                    event.location,
                );
                let resolution = state.match_state.input.hotkey_bindings().resolve_event(
                    logical,
                    event.location,
                    state.platform.modifiers.live(),
                );
                if let Some(command) =
                    crate::app::in_game_dispatch::hotkeys::viewer_presentation_command(resolution)
                {
                    crate::app::in_game_dispatch::hotkeys::dispatch_retail_hotkey(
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
                        rules_source,
                        &state.shell_rules,
                        &state.process_assets,
                        &mut state.strings,
                        &mut state.audio,
                        &state.persistence,
                        &mut state.settings,
                        command,
                    );
                    state.platform.window.request_redraw();
                    return;
                }
            }
            if code == KeyCode::Escape
                && pressed
                && !event.repeat
                && state.platform.modifiers.live().is_empty()
                && in_game
                && crate::app::ui_modules::key_escape(
                    &mut state.match_state.ui_modules,
                    &state.match_state.match_presentation,
                )
            {
                // Esc dismissed a client module's node before
                // the viewer's own Esc (RFC 0001 section 10).
            } else if replay && code == KeyCode::Escape && plain_key {
                if pressed && !event.repeat && state.frontend.replays.playing() {
                    Self::replays(state, crate::app::shell_driver::ReplaysStep::Return);
                } else if pressed && !state.frontend.replays.playing() {
                    event_loop.exit();
                }
            } else if watching
                && plain_key
                && crate::app::input_driver::watching_key(
                    &state.platform,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &mut state.audio.sfx_player,
                    code,
                    pressed,
                    event.repeat,
                )
            {
                // Unmodified Escape and Tab are the watcher's own.
            } else if matches!(
                code,
                KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::ArrowUp | KeyCode::ArrowDown
            ) {
                if pressed {
                    state.match_state.input.press_held_key(code);
                } else {
                    state.match_state.input.release_held_key(code);
                }
            } else if pressed && !event.repeat && in_game {
                // A key the viewer does not use goes to the
                // client modules' hotkeys, as a player's unused
                // key does (`input::keyboard`).
                let unmodified = event.key_without_modifiers();
                let key = crate::app::input::hotkeys::binding_logical_key(
                    &event.logical_key,
                    &unmodified,
                    event.location,
                );
                let modifiers = state.match_state.input.hotkey_modifiers();
                crate::app::ui_modules::key_unused(
                    &mut state.match_state.ui_modules,
                    key,
                    event.location,
                    modifiers,
                );
            }
        }
    }

    fn window_event_replay_cursor_moved(
        state: &mut AppState,
        position: &winit::dpi::PhysicalPosition<f64>,
    ) {
        crate::app::state::set_cursor_from_window(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.input,
            position.x as f32,
            position.y as f32,
        );
        if Self::replay_bar_pointer(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state,
            &state.settings,
            None,
        ) {
            return;
        }
        if !crate::app::ui_modules::holds_pointer(&state.match_state.ui_modules) {
            let rules_source = state.frontend.chrome.rules_source();
            let frontend_view = state
                .frontend
                .presentation_view(state.match_state.session_mode());
            crate::app::input::tooltips::on_mouse_move(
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
        }
        // Client module nodes take a viewer's pointer too.
        if *state.frontend.chrome.screen() == GameScreen::InGame {
            crate::app::ui_modules::pointer_moved(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.match_state.ui_modules,
                &state.match_state.input,
                &state.match_state.sim_runtime,
                &state.match_state.match_presentation,
                &state.settings,
            );
        }
    }

    /// Offer the pointer to the replay timeline; true when it took the event.
    /// `press` is the left button's edge, or `None` for a move.
    fn replay_bar_pointer(
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        screen: &GameScreen,
        match_state: &mut crate::app::match_runtime::state::MatchState,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        press: Option<bool>,
    ) -> bool {
        if !match_state.match_diagnostics.is_replay_playback() || *screen != GameScreen::InGame {
            return false;
        }
        let Some(bar) = match_state.match_diagnostics.replay_bar(
            crate::app::input::camera::tactical_viewport_px(
                platform,
                renderer,
                screen,
                match_state.match_presentation.sidebar_layout_spec(),
                settings,
            ),
            renderer.bit_font.cell_height() as i32,
        ) else {
            return false;
        };
        let position = match_state.input.cursor_position();
        let taken = match_state
            .match_diagnostics
            .replay_pointer(bar, position, press);
        if taken {
            platform.window.request_redraw();
        }
        taken
    }

    fn window_event_replay_mouse(
        state: &mut AppState,
        button: MouseButton,
        pressed: bool,
        observer_mouse: bool,
    ) {
        crate::app::input::tooltips::on_button_event(
            &state.diag,
            &mut state.match_state.presentation_mut(),
        );
        if button == MouseButton::Left
            && Self::replay_bar_pointer(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.match_state,
                &state.settings,
                Some(pressed),
            )
        {
            return;
        }
        if observer_mouse && pressed {
            state
                .platform
                .relock_cursor_on_click(state.settings.lock_cursor());
        }
        if button == MouseButton::Left {
            state
                .match_state
                .input
                .tactical_mouse_mut()
                .record_physical_button(button, pressed);
        }
        if !crate::app::ui_modules::pointer_button(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.ui_modules,
            &state.match_state.input,
            &state.match_state.sim_runtime,
            &mut state.match_state.match_presentation,
            &state.settings,
            button,
            pressed,
        ) && observer_mouse
        {
            if crate::app::in_game_dispatch::chrome_mouse_button(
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
                button,
                pressed,
            ) == crate::app::input::chrome_input::ChromeRoute::Consumed
            {
                return;
            }
            let rules_source = state.frontend.chrome.rules_source();
            crate::app::input_driver::watching_mouse(
                &state.platform,
                &mut state.renderer,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.settings,
                button,
                pressed,
            );
        }
        return;
    }

    fn window_event_replay_wheel(
        state: &mut AppState,
        delta: winit::event::MouseScrollDelta,
        observer_mouse: bool,
    ) {
        let wheel = WheelScroll::from_delta(delta, state.platform.window.scale_factor());
        if observer_mouse {
            let frontend_view = state
                .frontend
                .presentation_view(state.match_state.session_mode());
            crate::app::input::chrome_input::scroll_sidebar(
                &state.platform,
                &state.renderer,
                &state.diag,
                frontend_view,
                &mut state.match_state.presentation_mut(),
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
                crate::app::input::chrome_input::SidebarScroll::ObserverWheel {
                    ui_lines: wheel.ui_lines,
                    zoom_lines: wheel.zoom_lines,
                },
            );
        } else {
            crate::app::input::camera::wheel_zoom(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                state.match_state.camera_mut(),
                &state.settings,
                wheel.zoom_lines,
            );
        }
        return;
    }

    fn window_event_capture_modes(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: &WindowEvent,
        shell_capture_active: bool,
        hidden_run_active: bool,
    ) -> bool {
        let Some(state) = self.state.as_mut() else {
            return true;
        };
        // winit 0.30.12's X11 Ime::create_context(window, false) sends an
        // Ime::Disabled lifecycle notification even for an unmapped window.
        // It carries no input. Recognize it at the shared capture entry;
        // the guards below still own every keyboard/pointer/IME input event.
        // https://github.com/rust-windowing/winit/blob/v0.30.12/src/platform_impl/linux/x11/ime/mod.rs
        #[cfg(target_os = "linux")]
        if (shell_capture_active || hidden_run_active)
            && state.platform.window.is_visible() == Some(false)
            && !state.platform.window.has_focus()
            && matches!(event, WindowEvent::Ime(winit::event::Ime::Disabled))
        {
            return true;
        }

        // A hidden run or shell capture is driven entirely from `about_to_wait`.
        // Input would contaminate a capture's no-input production oracle or move
        // a map picture's camera, so none is ever dispatched.
        let mut accepted_resize = None;
        if hidden_run_active {
            let session = self.hidden_run.as_mut().expect("hidden run exists");
            match event {
                WindowEvent::CloseRequested => {
                    session.close_requested();
                    event_loop.exit();
                }
                WindowEvent::Resized(size) => {
                    if session.accepts_size(*size) {
                        accepted_resize = Some(*size);
                    } else {
                        event_loop.exit();
                    }
                }
                WindowEvent::Focused(true) => {
                    if session.reject_focus() {
                        event_loop.exit();
                    }
                }
                event if is_sealed_capture_input(event) => {
                    if session.reject_input("window") {
                        event_loop.exit();
                    }
                }
                _ => {}
            }
        } else if shell_capture_active {
            let session = self.shell_capture.as_mut().expect("capture session exists");
            match event {
                WindowEvent::CloseRequested => {
                    log::info!("Shell-capture window close requested");
                    session.fail("shell-capture window closed before bundle completion");
                    event_loop.exit();
                }
                WindowEvent::Resized(size) => {
                    let expected =
                        PhysicalSize::new(session.request().width(), session.request().height());
                    if *size != expected {
                        session.fail(format!(
                            "shell-capture surface resized to {}x{}, expected {}x{}",
                            size.width, size.height, expected.width, expected.height
                        ));
                        event_loop.exit();
                    } else {
                        accepted_resize = Some(*size);
                    }
                }
                WindowEvent::Focused(true) => {
                    session.fail("shell-capture window unexpectedly received focus");
                    event_loop.exit();
                }
                event if is_sealed_capture_input(event) => {
                    session.fail("shell-capture received unexpected window input");
                    event_loop.exit();
                }
                _ => {}
            }
        } else {
            return false;
        }
        if let Some(size) = accepted_resize {
            let rules_source = state.frontend.chrome.rules_source();
            Self::resize_surface_for_window_size(
                &state.platform,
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
                size,
            );
        }
        true
    }

    fn window_event_pre_dispatch(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: &WindowEvent,
    ) -> bool {
        let Some(state) = self.state.as_mut() else {
            return true;
        };
        // Physical input survives consumed shell, movie and tactical messages.
        // Native54F5C0->53EC90 polls the current buttons after such gates lift.
        if let WindowEvent::MouseInput {
            state: edge,
            button,
            ..
        } = event
        {
            state
                .match_state
                .input
                .tactical_mouse_mut()
                .record_physical_button(*button, edge.is_pressed());
        }

        // Native does not expose menu/game input while its process-start splash
        // owns the display. Keep close/resize/redraw operational, but discard
        // player input until the post-present deadline has elapsed. The startup
        // logo plays before the splash and takes Play_Movie's own input.
        if !state.movie_player.is_playing()
            && state.startup.active_splash(Instant::now()).is_some()
            && is_splash_suppressed_input(event)
        {
            return true;
        }

        // A pause's end resyncs the held keys and gameplay modifiers; every
        // event passes here, so the frame after the pause sees it.
        let paused = state.match_state.paused();
        let key_edge = match event {
            WindowEvent::KeyboardInput { event, .. } => match event.physical_key {
                PhysicalKey::Code(code) => Some((code, event.state.is_pressed())),
                _ => None,
            },
            _ => None,
        };
        state
            .match_state
            .input
            .track_pause(paused, state.platform.modifiers.live(), key_edge);
        // Key edges own the modifier views on every screen, including utility
        // cards that consume command input. A release there must not stay held
        // after returning to the shell or entering another match.
        if let WindowEvent::KeyboardInput { event, .. } = event {
            state.match_state.input.record_modifier_key_event(
                &mut state.platform.modifiers,
                event.physical_key,
                &event.logical_key,
                event.state,
                paused,
            );
        }
        // Keep physical button/modifier releases above alive while the modal
        // load owns input, so a key released here cannot stick after restore.
        if state.persistence.pending_load.is_some() {
            match event {
                WindowEvent::CloseRequested => state.persistence.pending_load = None,
                WindowEvent::KeyboardInput { event, .. } if !event.state.is_pressed() => {}
                WindowEvent::RedrawRequested
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(_)
                | WindowEvent::Occluded(_)
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::CursorLeft { .. } => {}
                _ => return true,
            }
        }
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        if let WindowEvent::KeyboardInput {
            event,
            is_synthetic: false,
            ..
        } = event
            && event.state.is_pressed()
            && state.platform.modifiers.live().control_key()
            && state.platform.modifiers.live().alt_key()
            && crate::app::cheat_panel_runtime::viewer_gifts_available(
                state.frontend.chrome.screen(),
                state.match_state.cheat_admission_facts(),
                &state.match_state.sim_runtime,
            )
            && state.match_state.cheat_panel_mut().dashboard_shortcut(
                state.platform.modifiers.live(),
                event.physical_key,
                event.repeat,
            )
        {
            state.platform.window.request_redraw();
            return true;
        }
        if Self::handle_status_screen_event(state, event, event_loop) {
            return true;
        }
        false
    }

    fn window_event_final(
        &mut self,
        event_loop: &ActiveEventLoop,
        event: WindowEvent,
        from_touch: bool,
    ) {
        match event {
            event @ (WindowEvent::CloseRequested
            | WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::Occluded(_)) => self.window_event_lifecycle(event_loop, event),
            WindowEvent::Focused(active) => self.window_event_focus(active),
            WindowEvent::CursorEntered { .. } => self.window_event_cursor_entered(),
            WindowEvent::CursorLeft { .. } => self.window_event_cursor_left(),
            WindowEvent::ModifiersChanged(_) => {}
            event @ (WindowEvent::KeyboardInput { .. }
            | WindowEvent::CursorMoved { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::DroppedFile(_)
            | WindowEvent::Ime(_)) => self.window_event_input(event, from_touch),
            #[cfg(target_os = "horizon")]
            WindowEvent::Touch(touch) if touch.phase == winit::event::TouchPhase::Ended => {
                // The Horizon backend promotes a two-finger midpoint drag to
                // the window's camera channel. Do not leave a synthetic
                // single-touch left drag latched when the gesture ends.
                if let Some(state) = self.state.as_mut() {
                    state.match_state.input.cancel_tactical_drag();
                }
            }
            WindowEvent::RedrawRequested => self.window_event_redraw(event_loop),
            _ => {}
        }
    }

    fn window_event_lifecycle(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => {
                log::info!("Close requested");
                Self::close_game(state, event_loop);
            }
            WindowEvent::Resized(size) => {
                // A zero dimension is how Windows reports a minimise — that
                // backend never sends `Occluded` — so the hidden flag is
                // derived here as well as from the occlusion event below.
                let hidden = size.width == 0
                    || size.height == 0
                    || state.platform.window.is_minimized().unwrap_or(false);
                Self::set_window_hidden(
                    &mut state.platform,
                    &mut state.frontend,
                    &mut state.movie_player,
                    state.match_state.session_mode(),
                    state.match_state.menus.is_open(),
                    &mut state.match_state.match_presentation,
                    hidden,
                );
                // A minimise carries no usable client size: the surface cannot
                // be configured to 0x0 and the UI-scale heuristic would read a
                // zero viewport. The restore edge delivers the real size.
                if !hidden {
                    let rules_source = state.frontend.chrome.rules_source();
                    Self::resize_surface_for_window_size(
                        &state.platform,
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
                        size,
                    );
                    // A resized window changes the rectangle the cursor is
                    // clipped to, so re-apply the lock (no-op if it is off).
                    state.platform.apply_cursor_confinement();
                }
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                // A monitor DPI change starts a new physical coordinate frame.
                // The first subsequent cursor event must establish its anchor.
                state.match_state.input.reset_window_cursor_motion();
                if !state.platform.capture.running() && !state.platform.focus.window_hidden() {
                    let rules_source = state.frontend.chrome.rules_source();
                    Self::sync_zoom_pass(&state.platform, &mut state.renderer, &state.settings);
                    let frontend_view = state
                        .frontend
                        .presentation_view(state.match_state.session_mode());
                    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
                        &state.platform,
                        &mut state.renderer,
                        &state.diag,
                        frontend_view,
                        &mut state.match_state.presentation_mut(),
                        rules_source,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &mut state.audio,
                        &state.settings,
                    );
                }
            }
            WindowEvent::Occluded(occluded) => {
                // Fully covered on the backends that report it. Windows does
                // not; see the `Resized` arm above. A spawn test run's
                // deliberately invisible window keeps running as if shown.
                let invisible_spawn =
                    Self::invisible_spawn_window(&state.platform, &state.external_launch);
                Self::set_window_hidden(
                    &mut state.platform,
                    &mut state.frontend,
                    &mut state.movie_player,
                    state.match_state.session_mode(),
                    state.match_state.menus.is_open(),
                    &mut state.match_state.match_presentation,
                    occluded && !invisible_spawn,
                );
            }
            _ => {}
        }
    }

    fn window_event_focus(&mut self, active: bool) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        if !active {
            state.loading.clear_campaign_focus_buttons();
        }
        #[cfg(target_os = "horizon")]
        if !active {
            crate::app::input::ime::cancel_pointer(&mut state.platform.ime);
        }
        #[cfg(target_os = "linux")]
        if state.platform.defer_x11_focus_loss(active) {
            return;
        }
        #[cfg(target_os = "android")]
        if !active {
            self.android_pointer = Default::default();
        }
        state.match_state.input.reset_window_cursor_motion();
        // The OS drops the cursor clip on alt-tab, so re-apply the
        // player's confinement choice whenever the window returns.
        if active {
            state.platform.refresh_pointer_in_client();
            state.platform.apply_cursor_confinement();
            // Back from the folder, perhaps with a new mod or Play Profile in it.
            let route_page = crate::app::input::precedence::route_page(
                &state.frontend,
                &state.saved_games,
                &state.movies,
            );
            crate::app::shell_mods::refresh_mods_page(
                state.config.game_config(),
                route_page == ScreenPage::Mods,
                &mut state.frontend.mods,
                &mut state.dialogs,
            );
            crate::app::shell_mix_mods::refresh_mix_mods_page(
                state.config.game_config(),
                route_page == ScreenPage::MixMods,
                &mut state.frontend.mods,
                &mut state.dialogs,
            );
            crate::app::shell_get_mods::refresh_get_mods_page(
                state.config.game_config(),
                &mut state.frontend.mods,
            );
            crate::app::shell_play_profiles::refresh_play_profiles_page(
                &state.config,
                route_page == ScreenPage::PlayProfiles,
                &mut state.frontend.play_profiles,
                &mut state.dialogs,
                &state.settings,
            );
        }
        if !active {
            // Give the arrow back at once: a backgrounded window may
            // draw no frame that would.
            crate::app::input::hardware_cursor::give_back_arrow(&mut state.platform);
            // `release_in_game_pointer_state` also drops a touch stream
            // that ended without an `Ended`, so no phantom finger turns
            // the next tap into a two-finger pan.
            state.platform.release_cursor_confinement();
            Self::release_in_game_pointer_state(&mut state.match_state);
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            crate::app::shell_mod_import::pointer_button(
                &state.renderer,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                false,
            );
            if let Some(browser) = state.frontend.skirmish_shell_state.saved_seed_browser_mut() {
                browser.reset_interaction();
            }
            if let Some(browser) = state.frontend.skirmish_shell_state.setups_browser_mut() {
                browser.reset_interaction();
            }
            if let Some(dialog) = state.frontend.main_menu.keyboard_dialog_mut() {
                dialog.reset_interaction();
            }
            if state.frontend.lan.is_some() {
                state.dialogs.gui_mut().cancel_pointer();
            }
            // The login page's own buttons let go; an account
            // popup over it keeps its press.
            if let Some(crate::app::shell_wol::WolPage::Login(_)) =
                state.frontend.wol.as_ref().map(|visit| visit.page())
            {
                let dialog = crate::ui::wol_login::DIALOG;
                state.dialogs.drop_pointer_in(dialog);
            }
            if let Some(lobby) = state
                .frontend
                .wol
                .as_mut()
                .and_then(|visit| visit.lobby_mut())
            {
                lobby.ui.release_buttons();
            }
            if state.frontend.multiplayer_setup.is_some() {
                let dialog = crate::app::shell_network_setup::dialog(
                    state.frontend.wol.as_ref(),
                    &state.shell_layout,
                    &state.match_state.session,
                    state.match_state.session_mode(),
                );
                crate::app::input::multiplayer_setup::drop_pointer(
                    dialog,
                    &mut state.dialogs,
                    false,
                );
            }
            if let Some(dialog) = state.frontend.main_menu.options_dialog_mut() {
                dialog.shell_cancel_pointer_gesture();
            }
            // A shell slider holding the mouse loses it with the
            // focus. Native keeps its hold bytes until the next move
            // without the button releases them (`0x0061E3AF`).
            if [
                crate::ui::skirmish_shell::page::DIALOG,
                crate::ui::skirmish_shell::random_map_page::DIALOG,
            ]
            .map(Some)
            .contains(&state.dialogs.top_id())
            {
                state.dialogs.gui_mut().cancel_pointer();
            }
            crate::app::shell_campaign::release_campaign_slider(&mut state.dialogs);
        }
        let rules_source = state.frontend.chrome.rules_source();
        Self::set_window_active(
            &mut state.platform,
            &state.renderer,
            &state.diag,
            &mut state.frontend,
            &mut state.movie_player,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.strings,
            &state.settings,
            &mut state.audio,
            active,
        );
    }

    fn window_event_cursor_entered(&mut self) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        state.match_state.input.reset_window_cursor_motion();
        // The pointer is back over the drawable region: mouse.shp owns it
        // again and the OS arrow goes. Redraw so the cursor decision and the
        // clip both follow the edge.
        state.platform.pointer.enter_client();
        state.platform.window.request_redraw();
    }

    fn window_event_cursor_left(&mut self) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        // macOS's cursor lock, or the strip beside a camera housing:
        // the pointer goes straight back in.
        if crate::app::input::cursor::hold_pointer_in_window(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.input,
        ) {
            state.platform.window.request_redraw();
            return;
        }
        state.match_state.input.reset_window_cursor_motion();
        // winit raises this from `WM_MOUSELEAVE`, which it arms on the
        // matching enter and which fires when the pointer crosses onto the
        // title bar or resize border, not only off the window. There the
        // system owns the arrow (`DefWindowProc` answers the non-client
        // `WM_SETCURSOR` with it), so VERA stops drawing mouse.shp rather
        // than fighting it for the same pixel.
        state.platform.pointer.leave_client();
        crate::app::input::tooltips::on_button_event(
            &state.diag,
            &mut state.match_state.presentation_mut(),
        );
        state.platform.window.request_redraw();
    }

    fn window_event_input(&mut self, event: WindowEvent, from_touch: bool) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                // An open composition owns the keys (`app::input::ime`).
                if !(event.state.is_pressed() && state.platform.ime.composing()) {
                    Self::route_input(state, Input::Key(&event));
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                // The hardware pointer is back: edge auto-scroll may read the
                // band again. A touch's synthetic move carries the parked
                // cursor instead and keeps the inhibit up.
                if !from_touch {
                    state.match_state.input.set_cursor_from_touch(false);
                }
                crate::app::state::set_cursor_from_window(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &mut state.match_state.input,
                    position.x as f32,
                    position.y as f32,
                );
                Self::route_input(state, Input::Move);
            }
            WindowEvent::MouseInput {
                state: edge,
                button,
                ..
            } => {
                // A click in the game locks the cursor again after Ctrl+Alt+L
                // freed it, when the Options box keeps it locked. The click
                // still reaches the game.
                if edge.is_pressed() {
                    state
                        .platform
                        .relock_cursor_on_click(state.settings.lock_cursor());
                }
                Self::route_input(state, Input::Button(button, edge));
                #[cfg(target_os = "horizon")]
                if button == MouseButton::Left
                    && crate::app::input::ime::pointer_button_opens_keyboard(
                        state,
                        edge.is_pressed(),
                    )
                {
                    crate::app::input::ime::sync(state);
                    state.platform.window.request_ime_open();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let wheel = WheelScroll::from_delta(delta, state.platform.window.scale_factor());
                Self::route_input(state, Input::Wheel(wheel));
            }
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            WindowEvent::DroppedFile(path) => crate::app::shell_mod_import::mod_import_drop(
                &state.platform.window,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.dialogs,
                &state.process_assets,
                &state.settings,
                path,
            ),
            WindowEvent::Ime(ime) => crate::app::input::ime::event(state, ime),
            _ => {}
        }
    }

    pub(super) fn window_event_redraw(&mut self, event_loop: &ActiveEventLoop) {
        let state = {
            self.release_held_events(event_loop);
            let Some(state) = self.state.as_mut() else {
                return;
            };
            state
        };
        // Inside the draw limits the draw waits for `about_to_wait`.
        if state
            .platform
            .redraw_gate
            .hold_requested_draw(Instant::now())
        {
            return;
        }
        match Self::render_frame(state, event_loop, None, None, FramePass::Draw) {
            Ok(FrameRenderOutcome::Deferred) => {
                event_loop.set_control_flow(ControlFlow::Poll);
                state.platform.window.request_redraw();
            }
            Ok(_) => {}
            Err(err) => {
                log_render_error(&err);
                if state
                    .match_state
                    .match_diagnostics
                    .playback_capture_requested()
                {
                    state
                        .external_launch
                        .replace_failure(format!("Replay capture failed: {err:#}"));
                    event_loop.exit();
                }
            }
        }
    }
}

/// Player keyboard/pointer/gesture/IME/touch window events suppressed while
/// the process-start splash owns the display (keeping close/resize/redraw
/// operational).
pub(super) fn is_splash_suppressed_input(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::KeyboardInput { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Ime(_)
            | WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorEntered { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::PinchGesture { .. }
            | WindowEvent::PanGesture { .. }
            | WindowEvent::DoubleTapGesture { .. }
            | WindowEvent::RotationGesture { .. }
            | WindowEvent::TouchpadPressure { .. }
            | WindowEvent::AxisMotion { .. }
            | WindowEvent::Touch(_)
    )
}

/// Window events rejected by sealed hidden capture modes (both tactical
/// hidden runs and shell captures): every player input event plus OS file
/// drop/hover notifications.
pub(super) fn is_sealed_capture_input(event: &WindowEvent) -> bool {
    is_splash_suppressed_input(event)
        || matches!(
            event,
            WindowEvent::DroppedFile(_)
                | WindowEvent::HoveredFile(_)
                | WindowEvent::HoveredFileCancelled
        )
}
