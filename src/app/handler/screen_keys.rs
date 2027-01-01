//! Screen-specific key routing extracted from the winit handler.
//!
//! The routing table stays in the Entry layer (`app/handler`) and delegates
//! each branch to the screen module that owns its state.

use super::*;
use winit::keyboard::ModifiersState;

impl App {
    /// A key on the screen's page, in the order the pages take keys.
    pub(super) fn screen_key(state: &mut AppState, screen: ScreenPage, event: &KeyEvent) {
        let pressed = event.state.is_pressed();
        let fresh_press = pressed && !event.repeat;
        let zoom_page = matches!(screen, ScreenPage::NetworkSetup | ScreenPage::Skirmish);
        let chooser_open = state
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .is_some();
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        if (zoom_page
            && crate::app::frontend::preview_zoom::key(
                &state.platform.window,
                &mut state.frontend.skirmish_aux,
                &mut state.dialogs,
                event,
            ))
            || Self::shell_menu_key(
                &state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend,
                &mut state.dialogs,
                &state.shell_layout,
                &state.maps,
                &state.movie_player,
                &state.movies,
                &state.match_state,
                rules,
                &state.process_assets,
                &state.strings,
                state.audio.launcher_audio_available(),
                &state.settings,
                &state.saved_games,
                event,
                screen,
            )
        {
            return;
        }
        if matches!(screen, ScreenPage::Mods | ScreenPage::MixMods)
            && state.frontend.mods.name_dialog().is_some()
        {
            let made = crate::app::shell_mods::name_dialog_key(
                &state.platform,
                &state.config,
                &state.renderer,
                &mut state.shell_art,
                &mut state.frontend.main_menu,
                &mut state.frontend.mods,
                &mut state.dialogs,
                &state.process_assets,
                &state.strings,
                &state.settings,
                screen == ScreenPage::Mods,
                event,
            );
            if made {
                Self::leave_shell_dialog_then(
                    state,
                    crate::app::frontend::shell_transition::ShellSlideKind::MixMods,
                    crate::app::shell_driver::ShellExitThen::CloseMixMods,
                );
            }
            return;
        }
        // For Choose Map's search guard below; the guards before it only read.
        let rules_source = state.frontend.chrome.rules_source();
        if Self::screen_key_page(
            state,
            screen,
            event,
            pressed,
            fresh_press,
            zoom_page,
            chooser_open,
            rules_source,
        ) {
            return;
        }
        if screen == ScreenPage::Skirmish
            && Self::screen_key_skirmish_overlays(state, event, pressed, fresh_press)
        {
            return;
        }
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        // ESC always reaches the handler when in-game (even when paused)
        // so the player can toggle pause regardless of diagnostic GUI focus.
        let is_escape = code == KeyCode::Escape && fresh_press;
        let enter_or_escape = matches!(
            code,
            KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter
        );
        let in_game = *state.frontend.chrome.screen() == GameScreen::InGame;
        let paused_at_event = in_game && state.match_state.paused();
        let locally_paused_at_event = in_game && state.match_state.local_paused();
        let modifiers = state.platform.modifiers.live();
        if Self::screen_key_multiplayer_pause(state, code, fresh_press, in_game, modifiers) {
            return;
        }
        if Self::screen_key_movie_or_credits(state, screen, code, pressed, modifiers) {
            return;
        }
        if Self::handle_main_menu_dialog_key(state, code, pressed, event.repeat) {
            return;
        }
        if Self::screen_key_typed_or_skirmish_validation(
            state,
            screen,
            event,
            code,
            fresh_press,
            enter_or_escape,
        ) {
            return;
        }
        if Self::screen_key_modal_screens(
            state,
            screen,
            event,
            code,
            pressed,
            fresh_press,
            enter_or_escape,
            in_game,
        ) {
            return;
        }
        let _ = Self::screen_key_gameplay(
            state,
            screen,
            event,
            code,
            pressed,
            is_escape,
            locally_paused_at_event,
            paused_at_event,
            in_game,
        );
    }

    /// The pages that route their own keys ahead of the generic `ScreenPage`
    /// dispatch. Returns true when the key was handled.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    fn screen_key_page(
        state: &mut AppState,
        screen: ScreenPage,
        event: &KeyEvent,
        pressed: bool,
        fresh_press: bool,
        zoom_page: bool,
        chooser_open: bool,
        rules_source: crate::app::shell_rules::RulesSource,
    ) -> bool {
        match screen {
            ScreenPage::PlayProfiles => {
                if pressed
                    && let PhysicalKey::Code(code) = event.physical_key
                    && (fresh_press || code != KeyCode::Escape)
                    && let Some(action) = crate::app::shell_play_profiles::handle_play_profiles_key(
                        &mut state.platform,
                        &state.config,
                        &mut state.renderer,
                        &mut state.shell_art,
                        &mut state.shell_layout,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &mut state.match_state.match_presentation,
                        &mut state.frontend.play_profiles,
                        &mut state.dialogs,
                        &mut state.process_assets,
                        &state.strings,
                        &mut state.settings,
                        Some(code),
                        event.text.as_deref(),
                    )
                {
                    crate::app::shell_play_profiles::finish_play_profiles_action(
                        &state.platform,
                        &state.config,
                        &state.renderer,
                        &mut state.shell_art,
                        &mut state.frontend.chrome,
                        &mut state.frontend.main_menu,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.play_profiles,
                        &mut state.dialogs,
                        &state.process_assets,
                        &state.strings,
                        &state.audio,
                        &state.settings,
                        action,
                    );
                }
                true
            }
            ScreenPage::CoopScore => {
                crate::app::online_driver::coop_score_input(state, CoopScoreInput::Key(event));
                true
            }
            ScreenPage::Campaign if state.process_assets.client_campaigns().is_some() => {
                if pressed
                    && let PhysicalKey::Code(code) = event.physical_key
                    && let Some(key) = crate::ui::shell::controller::gui_key(code, false)
                    && (key != vera20k_gui::Key::Enter || fresh_press)
                {
                    Self::campaign_page(state, CampaignPageInput::Key(key));
                    state.platform.window.request_redraw();
                }
                true
            }
            ScreenPage::LanLobby => {
                lan::route(state, LanInput::Key(event));
                true
            }
            // VERA: typing in Choose Map fills its search line.
            _ if zoom_page && Self::screen_key_choose_map_search(state, event, rules_source) => {
                true
            }
            ScreenPage::NetworkSetup if !chooser_open => {
                setup::route(state, SetupInput::Key(event));
                true
            }
            // ChooseMap's loop has no IsDialogMessage. Only the existing
            // eject prompt consumes its default keys.
            ScreenPage::NetworkSetup => {
                if fresh_press && let PhysicalKey::Code(code) = event.physical_key {
                    let mut sounds = UiSounds::default();
                    let taken = crate::app::shell_skirmish::route_validation_modal_key(
                        &state.platform.window,
                        &state.renderer,
                        &state.frontend.chrome,
                        &state.frontend.main_menu,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.dialogs,
                        &mut sounds,
                        code,
                    );
                    crate::app::shell_driver::play_shell_sounds(
                        &state.frontend.chrome,
                        &state.shell_rules,
                        &state.match_state.sim_runtime,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                    if !taken
                        && matches!(
                            code,
                            KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter
                        )
                    {
                        Self::choose_map(
                            state,
                            crate::app::shell_driver::ChooseMapInput::Key {
                                enter: code != KeyCode::Escape,
                            },
                        );
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn screen_key_choose_map_search(
        state: &mut AppState,
        event: &KeyEvent,
        rules_source: crate::app::shell_rules::RulesSource,
    ) -> bool {
        let on_choose_map_screen = matches!(
            crate::app::input::precedence::input_layer(
                &state.platform,
                &state.renderer,
                &state.shell_art,
                &state.frontend,
                &state.movie_player,
                &state.movies,
                &state.match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                &state.settings,
                &state.saved_games,
                &state.exit,
            ),
            crate::app::input::precedence::InputLayer::Screen(
                ScreenPage::NetworkSetup | ScreenPage::Skirmish
            )
        );
        crate::app::shell_skirmish::choose_map_search_key(
            &mut state.platform,
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            &state.maps,
            on_choose_map_screen,
            event,
        )
    }

    /// The seed browser, Setups page and Game Options box over Skirmish.
    /// Returns true when one of them took the key.
    #[must_use]
    fn screen_key_skirmish_overlays(
        state: &mut AppState,
        event: &KeyEvent,
        pressed: bool,
        fresh_press: bool,
    ) -> bool {
        // The seed browser, then VERA's Setups page, takes the keys
        // over the page.
        let shell = &state.frontend.skirmish_shell_state;
        let game_options = shell.game_options().is_some();
        let browser_key: Option<fn(&mut AppState, Option<KeyCode>, Option<&str>)> =
            if shell.saved_seed_browser().is_some() {
                Some(|state, code, text| {
                    let mut sounds = UiSounds::default();
                    crate::app::shell_saved_seeds::handle_saved_seed_browser_key(
                        state.config.game_config(),
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.frontend.skirmish_aux,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.maps,
                        &state.match_state.session,
                        &mut state.match_state.sim_runtime,
                        &mut state.process_assets,
                        &state.strings,
                        &mut state.random,
                        &mut sounds,
                        code,
                        text,
                    );
                    crate::app::shell_driver::play_shell_sounds(
                        &state.frontend.chrome,
                        &state.shell_rules,
                        &state.match_state.sim_runtime,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                })
            } else if shell.setups_browser().is_some() {
                Some(|state, code, text| {
                    let mut sounds = UiSounds::default();
                    crate::app::shell_skirmish_setups::handle_skirmish_setups_key(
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
                        code,
                        text,
                    );
                    if state
                        .frontend
                        .skirmish_shell_state
                        .setups_browser()
                        .is_none()
                    {
                        crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
                            state
                                .config
                                .game_config()
                                .map(|cfg| cfg.paths.settings_dir()),
                            state.config.active_mod_profile(),
                            &mut state.frontend.skirmish_shell_state,
                            &state.settings,
                        );
                    }
                    crate::app::shell_driver::play_shell_sounds(
                        &state.frontend.chrome,
                        &state.shell_rules,
                        &state.match_state.sim_runtime,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                })
            } else {
                None
            };
        if let Some(browser_key) = browser_key {
            if pressed {
                let code = match event.physical_key {
                    PhysicalKey::Code(code) => Some(code),
                    _ => None,
                };
                browser_key(state, code, event.text.as_deref());
            }
            return true;
        }
        // VERA's Game Options box takes Escape/Enter (save & close) and
        // Left/Right/PageUp/PageDown (turn pages when paginated).
        if game_options {
            let key = match event.physical_key {
                PhysicalKey::Code(KeyCode::Escape) => Some(vera20k_gui::Key::Escape),
                PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => {
                    Some(vera20k_gui::Key::Enter)
                }
                PhysicalKey::Code(KeyCode::ArrowLeft) => Some(vera20k_gui::Key::Left),
                PhysicalKey::Code(KeyCode::ArrowRight) => Some(vera20k_gui::Key::Right),
                PhysicalKey::Code(KeyCode::PageUp) => Some(vera20k_gui::Key::PageUp),
                PhysicalKey::Code(KeyCode::PageDown) => Some(vera20k_gui::Key::PageDown),
                _ => None,
            };
            if let Some(key) = key.filter(|_| fresh_press) {
                crate::app::shell_skirmish::skirmish_game_options_key(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.dialogs,
                    &state.maps,
                    &mut state.process_assets,
                    &mut state.settings,
                    key,
                );
            }
            return true;
        }
        false
    }

    /// Shared multiplayer pause (`Pause` key) before any screen owns the key.
    #[must_use]
    fn screen_key_multiplayer_pause(
        state: &mut AppState,
        code: KeyCode,
        fresh_press: bool,
        in_game: bool,
        modifiers: ModifiersState,
    ) -> bool {
        // A shared pause must be resumable without a simulation tick,
        // including while the local Options dialog is open. On Switch, Pause
        // is the controller's Deploy button; the menu pauses there.
        if in_game
            && !cfg!(target_os = "horizon")
            && code == KeyCode::Pause
            && !(modifiers.shift_key()
                || modifiers.control_key()
                || modifiers.alt_key()
                || modifiers.super_key())
            && crate::app::input::pause_menu::multiplayer_control(
                &state.match_state.sim_runtime,
                state.match_state.live_network.as_ref(),
            )
            .is_some()
        {
            if fresh_press {
                let match_ending = state.match_state.scenario_exit.is_some()
                    || state.match_state.scenario_outcome.is_some();
                crate::app::input::pause_menu::toggle_multiplayer_pause(
                    &state.platform.window,
                    &state.match_state.sim_runtime,
                    &mut state.match_state.live_network,
                    match_ending,
                );
            }
            return true;
        }
        false
    }

    /// Fullscreen movie and credits-roll screens consume every key.
    #[must_use]
    fn screen_key_movie_or_credits(
        state: &mut AppState,
        screen: ScreenPage,
        code: KeyCode,
        pressed: bool,
        modifiers: ModifiersState,
    ) -> bool {
        match screen {
            ScreenPage::FullscreenMovie => {
                crate::app::shell_movies_credits::fullscreen_movie_key(
                    state.platform.modifiers.live(),
                    &mut state.movie_player,
                    code,
                    pressed,
                );
                true
            }
            ScreenPage::CreditsRoll => {
                use crate::app::frontend::credits_roll::CreditsInput;
                // Keyboard::Get() == 0x1B: a bare Escape press. Releases
                // (0x800) and every other key are queued and ignored.
                let bare =
                    !(modifiers.shift_key() || modifiers.control_key() || modifiers.alt_key());
                let input = if code == KeyCode::Escape && pressed && bare {
                    CreditsInput::Escape
                } else {
                    CreditsInput::Other
                };
                state.movies.credits_input(input);
                true
            }
            _ => false,
        }
    }

    /// The main menu's typed cheat code and Skirmish's validation modal.
    #[must_use]
    fn screen_key_typed_or_skirmish_validation(
        state: &mut AppState,
        screen: ScreenPage,
        event: &KeyEvent,
        code: KeyCode,
        fresh_press: bool,
        enter_or_escape: bool,
    ) -> bool {
        let mut sounds = UiSounds::default();
        let typed_code = crate::app::shell_main_menu::handle_main_menu_typed_code_key(
            &state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut sounds,
            &mut state.settings,
            event,
        );
        crate::app::shell_driver::play_shell_sounds(
            &state.frontend.chrome,
            &state.shell_rules,
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio.sfx_player,
            sounds,
        );
        if typed_code {
            return true;
        }
        if screen == ScreenPage::Skirmish && fresh_press {
            let mut sounds = UiSounds::default();
            let taken = crate::app::shell_skirmish::route_validation_modal_key(
                &state.platform.window,
                &state.renderer,
                &state.frontend.chrome,
                &state.frontend.main_menu,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                &mut sounds,
                code,
            );
            crate::app::shell_driver::play_shell_sounds(
                &state.frontend.chrome,
                &state.shell_rules,
                &state.match_state.sim_runtime,
                &state.process_assets,
                &mut state.audio.sfx_player,
                sounds,
            );
            if taken
                || (enter_or_escape
                    && Self::choose_map(
                        state,
                        crate::app::shell_driver::ChooseMapInput::Key {
                            enter: code != KeyCode::Escape,
                        },
                    ))
            {
                return true;
            }
        }
        false
    }

    /// Screens whose key loop owns the whole key (WOL, replays, saved games
    /// and in-game modals). Returns true when the key was handled.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    fn screen_key_modal_screens(
        state: &mut AppState,
        screen: ScreenPage,
        event: &KeyEvent,
        code: KeyCode,
        pressed: bool,
        fresh_press: bool,
        enter_or_escape: bool,
        in_game: bool,
    ) -> bool {
        let menu = state.match_state.menus.in_game_menu();
        match screen {
            ScreenPage::InGameShell(InGameMenuState::DropshipLoadout) => {
                // This page consumes keys before the normal match dispatcher.
                // Resolve the same player binding that dispatches LayoutEdit
                // in a match, including remapped keys.
                if fresh_press {
                    let unmodified = event.key_without_modifiers();
                    let key = crate::app::input::hotkeys::binding_logical_key(
                        &event.logical_key,
                        &unmodified,
                        event.location,
                    );
                    let resolution = state.match_state.input.hotkey_bindings().resolve_event(
                        key,
                        event.location,
                        state.platform.modifiers.live(),
                    );
                    if resolution
                        == crate::app::input::hotkeys::HotkeyResolution::Command(
                            HotkeyCommand::LayoutEdit,
                        )
                    {
                        if let Some(screen) = state.match_state.dropship_screen.as_mut() {
                            screen.toggle_layout_edit();
                        }
                        return true;
                    }
                }
                if let Some(screen) = state.match_state.dropship_screen.as_mut()
                    && screen.editing_layout()
                {
                    if fresh_press && code == KeyCode::Escape {
                        screen.toggle_layout_edit();
                    }
                    return true;
                }
                // Esc opens the in-game menu over the screen (PR 2270 sells
                // everything); closing the menu returns here.
                if fresh_press && code == KeyCode::Escape {
                    let rules_source = state.frontend.chrome.rules_source();
                    Self::enter_in_game_menu_state(
                        &mut state.platform,
                        &state.config,
                        &state.renderer,
                        &mut state.shell_art,
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &mut state.audio,
                        &state.persistence,
                        &mut state.settings,
                        InGameMenuState::Menu,
                    );
                    return true;
                }
                // PR 2270: the arrow keys scroll.
                if fresh_press && matches!(code, KeyCode::ArrowUp | KeyCode::ArrowDown) {
                    let size = [
                        state.renderer.render_width(state.frontend.chrome.screen()) as i32,
                        state.renderer.render_height(state.frontend.chrome.screen()) as i32,
                    ];
                    crate::app::dropship_driver::with_screen(
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        |screen, _, _| screen.arrow(code == KeyCode::ArrowUp, size),
                    );
                    return true;
                }
                if fresh_press
                    && matches!(code, KeyCode::Space | KeyCode::Enter | KeyCode::NumpadEnter)
                {
                    crate::app::dropship_driver::commit(&mut state.match_state);
                }
                return true;
            }
            ScreenPage::Wol => {
                let key = WolCall::Key {
                    code: Some(code),
                    pressed,
                    text: event.text.as_deref(),
                };
                wol::route(state, key);
                true
            }
            ScreenPage::Replays => {
                if fresh_press {
                    match code {
                        KeyCode::Escape => {
                            Self::replays(state, crate::app::shell_driver::ReplaysStep::Close)
                        }
                        KeyCode::Enter | KeyCode::NumpadEnter => Self::replays(
                            state,
                            crate::app::shell_driver::ReplaysStep::Watch(
                                crate::app::frontend::shell_transition::ShellSlideKind::Replays,
                            ),
                        ),
                        _ => {}
                    }
                }
                true
            }
            // The saved-game loop takes the key on the menu's page and in
            // the in-game dialog alike.
            ScreenPage::LoadSavedGame | ScreenPage::InGameShell(InGameMenuState::SavedGame(_)) => {
                if pressed {
                    Self::saved_game_input(
                        state,
                        SavedGameInput::Key {
                            code: Some(code),
                            text: event.text.as_deref(),
                        },
                    );
                }
                true
            }
            // 0x005D36A0: IDOK and IDCANCEL both answer result 1.
            _ if in_game && menu == InGameMenuState::Surrender => {
                if fresh_press && enter_or_escape {
                    let rules_source = state.frontend.chrome.rules_source();
                    Self::apply_in_game_modal_outcome(
                        &mut state.platform,
                        &state.config,
                        &state.renderer,
                        &state.diag,
                        &mut state.shell_art,
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &mut state.audio,
                        &state.persistence,
                        &mut state.settings,
                        crate::app::input::surrender::key(),
                    );
                }
                true
            }
            // B8 has no IDOK/IDCANCEL close command. Neither has 0x73: its
            // proc keys commands by GetDlgCtrlID(lParam) (0x006581A7), and
            // Return 0x423 is owner-drawn, so Enter and Escape name no child
            // it handles.
            ScreenPage::InGameShell(
                InGameMenuState::Sound
                | InGameMenuState::Diplomacy
                | InGameMenuState::MissionBriefing,
            ) => true,
            // B6 accepts default IDOK1 as Resume (4F1A59..4F1A65). Owner
            // buttons reject focus through610CA0:6118BF..DE; their resource
            // has no WS_TABSTOP. Do not invent a focused-button Return/Space
            // route. IDCANCEL is ignored.
            ScreenPage::InGameShell(InGameMenuState::AbortConfirm) => {
                if fresh_press && matches!(code, KeyCode::Enter | KeyCode::NumpadEnter) {
                    let rules_source = state.frontend.chrome.rules_source();
                    crate::app::menus_driver::activate_abort(
                        &mut state.platform,
                        &state.config,
                        &state.renderer,
                        &state.diag,
                        &mut state.shell_art,
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &mut state.audio,
                        &state.persistence,
                        &mut state.settings,
                        crate::ui::shell::abort::AbortButton::Resume,
                    );
                }
                true
            }
            _ => false,
        }
    }

    /// Pause/chat admission, the in-game menu's Escape route and tactical
    /// key edges.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    fn screen_key_gameplay(
        state: &mut AppState,
        screen: ScreenPage,
        event: &KeyEvent,
        code: KeyCode,
        pressed: bool,
        is_escape: bool,
        locally_paused_at_event: bool,
        paused_at_event: bool,
        in_game: bool,
    ) -> bool {
        // Shared pause still admits chat. The keyboard owner consumes chat
        // first, then blocks gameplay hotkeys.
        if !crate::app::input::hotkeys::input_admitted_while_paused(
            locally_paused_at_event,
            &event.logical_key,
        ) || (screen == ScreenPage::Skirmish
            && pressed
            && !is_escape
            && crate::app::shell_skirmish::handle_skirmish_shell_key_input(
                &state.platform,
                &state.renderer.bit_font,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                code,
                event.text.as_deref(),
            ))
            || !in_game
        {
            return true;
        }
        // An existing modal handles Escape before tactical input. World
        // Escape goes through the bindings below; Options opens B5 only if
        // selected, or as the native fallback.
        if is_escape && Self::in_game_menu_owns_escape(&state.match_state.menus) {
            let rules_source = state.frontend.chrome.rules_source();
            Self::route_in_game_menu_escape(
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
                &mut state.process_assets,
                &mut state.strings,
                &mut state.audio,
                &state.persistence,
                &mut state.settings,
            );
            return true;
        }
        let unmodified = event.key_without_modifiers();
        crate::app::input_driver::in_game_key_edge(
            state,
            crate::app::types::InGameKeyEdge {
                physical: code,
                logical: &event.logical_key,
                unmodified: &unmodified,
                location: event.location,
                state: event.state,
                repeat: event.repeat,
                text: event.text.as_deref(),
            },
            paused_at_event,
        );
        true
    }
}
