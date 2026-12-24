//! Window-input routing extracted from the winit handler.

use super::*;

impl App {
    /// Routes one window input to the layer `input::precedence` names, then
    /// asks for one draw: the pages' input handlers ask for none of their
    /// own. Pointer motion over a match waits for the redraw gate's limit.
    pub(super) fn route_input(state: &mut AppState, input: Input) {
        Self::route_to_layer(state, input);
        if !matches!(input, Input::Move) || *state.frontend.chrome.screen() != GameScreen::InGame {
            state.platform.window.request_redraw();
        }
    }

    fn route_to_layer(state: &mut AppState, input: Input) {
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let layer = crate::app::input::precedence::input_layer(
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
        );
        // The blocking layers take every input first.
        if Self::route_blocking_layer(state, layer, input) {
            return;
        }
        let zoom_page = matches!(
            layer,
            InputLayer::Screen(ScreenPage::NetworkSetup | ScreenPage::Skirmish)
        );
        // Resolved here for the guard below: nothing writes the route or
        // screen before it runs.
        let rules_source = state.frontend.chrome.rules_source();
        if Self::route_common_input(state, input, rules_source, zoom_page) {
            return;
        }
        let screen = match layer {
            InputLayer::Screen(screen) => screen,
            // The wait loop pumps 0xEA without IsDialogMessage and polls no
            // game keys while it is open (0x006497EC); its mouse route
            // belongs to the in-game dispatch.
            InputLayer::Page(ModalPage::NetworkWait) => {
                Self::route_network_wait_input(state, input, rules_source);
                return;
            }
            InputLayer::Page(ModalPage::Keyboard) => {
                Self::route_keyboard_input(state, input);
                return;
            }
            // The open box takes the input; the update offer's change list
            // follows the pointer and the wheel.
            InputLayer::Page(ModalPage::ShellMessageBox) => {
                Self::route_shell_message_box_input(state, input);
                return;
            }
            // A slide or the quit cascade takes no input; the status card
            // took the shell error's.
            InputLayer::ShellTransition
            | InputLayer::HouseOutcomeWait
            | InputLayer::Page(ModalPage::NetworkFailure | ModalPage::ShellError) => return,
        };
        Self::route_screen_input(state, screen, input, zoom_page);
    }

    /// Blocking layers that take every input before any other route.
    #[must_use]
    fn route_blocking_layer(state: &mut AppState, layer: InputLayer, input: Input) -> bool {
        match (layer, input) {
            (InputLayer::HouseOutcomeWait, Input::Key(event)) => {
                release_held_key(&mut state.match_state.input, event);
                true
            }
            (InputLayer::HouseOutcomeWait, Input::Button(_, edge)) => {
                if !edge.is_pressed() {
                    Self::release_in_game_pointer_state(&mut state.match_state);
                }
                true
            }
            (InputLayer::HouseOutcomeWait, _) => true,
            (InputLayer::Page(ModalPage::NetworkFailure), input) => {
                Self::route_network_failure_input(state, input);
                true
            }
            _ => false,
        }
    }

    fn route_network_failure_input(state: &mut AppState, input: Input) {
        use crate::app::match_runtime::network_failure;
        let mut sounds = UiSounds::default();
        match input {
            Input::Key(event) => network_failure::key(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.dialogs,
                &state.match_state.sim_runtime,
                &mut state.match_state.input,
                &mut state.match_state.match_presentation,
                &mut state.match_state.network_failure,
                &mut sounds,
                event,
            ),
            Input::Move => network_failure::cursor_moved(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.dialogs,
                &state.match_state.sim_runtime,
                &mut state.match_state.input,
                &mut state.match_state.match_presentation,
                &mut state.match_state.network_failure,
                &mut sounds,
            ),
            Input::Button(button, edge) => network_failure::mouse(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.dialogs,
                &state.match_state.sim_runtime,
                &mut state.match_state.input,
                &mut state.match_state.match_presentation,
                &mut state.match_state.network_failure,
                &mut sounds,
                button,
                edge.is_pressed(),
            ),
            Input::Wheel(_) => {}
        }
        crate::app::shell_driver::play_shell_sounds(
            &state.frontend.chrome,
            &state.shell_rules,
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio.sfx_player,
            sounds,
        );
    }

    /// Inputs every screen can see: window chords, the enlarged preview modal
    /// and the shared tooltip service. Returns true when the event is consumed.
    #[must_use]
    fn route_common_input(
        state: &mut AppState,
        input: Input,
        rules_source: crate::app::shell_rules::RulesSource,
        zoom_page: bool,
    ) -> bool {
        use crate::app::frontend::preview_zoom;
        use crate::app::input::tooltips;
        match input {
            Input::Key(event)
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
                ) =>
            {
                true
            }
            // VERA's enlarged map preview is a modal over the page: nothing
            // under it follows the pointer; only the cursor over it moves.
            Input::Move
                if zoom_page
                    && preview_zoom::pointer(
                        &state.platform.window,
                        &mut state.frontend.skirmish_aux,
                        &mut state.dialogs,
                        &state.match_state.input,
                        None,
                    ) =>
            {
                true
            }
            // A held panel owns this move. Leave the terrain tooltip timer off.
            Input::Move if crate::app::ui_modules::holds_pointer(&state.match_state.ui_modules) => {
                false
            }
            // Shared tooltip service: every move restarts the show delay and
            // hides a visible tip, and any button edge (middle too) kills a
            // visible tip and its timer (study S1).
            Input::Move => {
                let rules_source = state.frontend.chrome.rules_source();
                let frontend_view = state
                    .frontend
                    .presentation_view(state.match_state.session_mode());
                tooltips::on_mouse_move(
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
                false
            }
            Input::Button(..) => {
                tooltips::on_button_event(&state.diag, &mut state.match_state.presentation_mut());
                false
            }
            Input::Key(_) | Input::Wheel(_) => false,
        }
    }

    fn route_network_wait_input(
        state: &mut AppState,
        input: Input,
        rules_source: crate::app::shell_rules::RulesSource,
    ) {
        match input {
            Input::Key(event) => release_held_key(&mut state.match_state.input, event),
            Input::Move => {
                let mut sounds = UiSounds::default();
                let rules = crate::app::shell_rules::active_rules(
                    rules_source,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                crate::app::input::connection::cursor_moved(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.match_state.sim_runtime,
                    &state.match_state.input,
                    &state.match_state.match_presentation,
                    &mut state.match_state.session,
                    &mut state.match_state.network_wait,
                    &mut state.match_state.menus,
                    rules,
                    &state.strings,
                    &mut sounds,
                    &state.settings,
                );
                play_ui_sounds(
                    rules,
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
            Input::Button(button, edge) => {
                crate::app::input_driver::handle_mouse_input(state, button, edge)
            }
            Input::Wheel(_) => {}
        }
    }

    fn route_keyboard_input(state: &mut AppState, input: Input) {
        use crate::app::input::keyboard::KeyboardInput;
        let input = match input {
            Input::Key(event) => KeyboardInput::Key(event),
            Input::Move => KeyboardInput::Move,
            Input::Button(button, edge) => KeyboardInput::Button(button, edge.is_pressed()),
            Input::Wheel(wheel) => KeyboardInput::Wheel(wheel.ui_lines),
        };
        crate::app::menus_driver::keyboard_input(state, input);
    }

    fn route_shell_message_box_input(state: &mut AppState, input: Input) {
        match input {
            Input::Key(event) => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    crate::app::shell_main_menu::raise_shell_message_box(
                        &state.frontend.main_menu,
                        &mut state.dialogs,
                    );
                    Self::handle_main_menu_dialog_key(
                        state,
                        code,
                        event.state.is_pressed(),
                        event.repeat,
                    );
                }
            }
            Input::Move => Self::route_shell_message_box_pointer(state),
            Input::Button(MouseButton::Left, edge) => {
                crate::app::shell_main_menu::raise_shell_message_box(
                    &state.frontend.main_menu,
                    &mut state.dialogs,
                );
                // Add Mod's parts list takes its own presses.
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                if crate::app::shell_mod_import::pointer_button(
                    &state.renderer,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    edge.is_pressed(),
                ) {
                    return;
                }
                Self::handle_shell_message_box_mouse(state, edge.is_pressed());
            }
            Input::Button(..) => {}
            Input::Wheel(wheel) => Self::route_shell_message_box_wheel(state, wheel.ui_lines),
        }
    }

    fn route_shell_message_box_pointer(state: &mut AppState) {
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        crate::app::updater::notes::cursor_moved(
            &state.renderer.gpu,
            &state.frontend.main_menu,
            &mut state.dialogs,
            &state.match_state.input,
        );
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        crate::app::shell_mod_import::cursor_moved(
            &state.renderer,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
            &state.match_state.input,
        );
        let rules_source = state.frontend.chrome.rules_source();
        Self::shell_menu_pointer(
            &mut state.platform,
            &state.config,
            &mut state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.maps,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &mut state.process_assets,
            &mut state.strings,
            &mut state.audio,
            &mut state.settings,
            None,
        );
    }

    fn route_shell_message_box_wheel(state: &mut AppState, lines: f32) {
        if crate::app::shell_menu::shell_menu_wheel(
            &state.renderer.gpu,
            &state.renderer.bit_font,
            &mut state.frontend.main_menu,
            &state.match_state.input,
            lines,
        ) {
            return;
        }
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        crate::app::updater::notes::wheel(
            &state.renderer.gpu,
            &state.frontend.main_menu,
            &mut state.dialogs,
            lines,
        );
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        crate::app::shell_mod_import::wheel(
            &state.platform.window,
            &state.renderer,
            &mut state.frontend.main_menu,
            &mut state.dialogs,
            lines,
        );
    }

    fn route_screen_input(state: &mut AppState, screen: ScreenPage, input: Input, zoom_page: bool) {
        use crate::app::frontend::preview_zoom;
        match input {
            Input::Key(event) => Self::screen_key(state, screen, event),
            Input::Move => Self::screen_pointer(state, screen, None),
            Input::Button(_, edge)
                if zoom_page
                    && preview_zoom::pointer(
                        &state.platform.window,
                        &mut state.frontend.skirmish_aux,
                        &mut state.dialogs,
                        &state.match_state.input,
                        Some(edge.is_pressed()),
                    ) => {}
            Input::Button(button, edge) => {
                Self::screen_pointer(state, screen, Some((button, edge)))
            }
            Input::Wheel(wheel) => Self::screen_wheel(state, screen, wheel),
        }
    }
}
