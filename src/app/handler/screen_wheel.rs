//! Screen-specific wheel routing extracted from the winit handler.
//!
//! The routing table stays in the Entry layer (`app/handler`) and delegates
//! each branch to the screen module that owns its state.

use super::*;

impl App {
    /// The wheel on the screen's page. ComboDropWin consumes no mouse-wheel
    /// selection or scroll; VERA's open drop-down lists take it on every
    /// shell page (a closed combo takes none). The pages left out have no
    /// wheel route.
    pub(super) fn screen_wheel(state: &mut AppState, screen: ScreenPage, wheel: WheelScroll) {
        let lines = wheel.ui_lines;
        // Nothing under VERA's enlarged map preview takes it.
        if matches!(screen, ScreenPage::NetworkSetup | ScreenPage::Skirmish)
            && crate::app::frontend::preview_zoom::wheel(
                &state.platform.window,
                &mut state.frontend.skirmish_aux,
                &mut state.dialogs,
            )
        {
            return;
        }
        let chooser_open = state
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .is_some();
        if Self::screen_wheel_dialogs(state, screen, lines, chooser_open) {
            return;
        }
        match screen {
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            ScreenPage::MainMenu => Self::screen_wheel_main_menu(state, lines),
            ScreenPage::NetworkSetup if !chooser_open => {
                setup::route(state, SetupInput::Wheel(lines));
            }
            // The room's Choose Map: its lists take the wheel too.
            ScreenPage::NetworkSetup => Self::screen_wheel_choose_map(state, lines),
            // A mission catalog's list. gamemd's list has no wheel case
            // (`0x00618D40`), so Ares's list does not scroll.
            ScreenPage::Campaign if state.process_assets.client_campaigns().is_some() => {
                crate::app::shell_campaign::campaign_catalog_wheel(&mut state.dialogs, lines)
            }
            ScreenPage::Mods => crate::app::shell_mods::handle_mods_wheel(
                &state.renderer.gpu,
                &state.frontend.mods,
                &mut state.dialogs,
                &state.shell_layout,
                lines,
            ),
            ScreenPage::MixMods => crate::app::shell_mix_mods::handle_mix_mods_wheel(
                &state.renderer.gpu,
                &state.frontend.mods,
                &mut state.dialogs,
                &state.shell_layout,
                lines,
            ),
            ScreenPage::GetMods => crate::app::shell_get_mods::handle_get_mods_wheel(
                &state.renderer.gpu,
                &state.frontend.mods,
                &mut state.dialogs,
                &state.shell_layout,
                lines,
            ),
            ScreenPage::PlayProfiles => {
                crate::app::shell_play_profiles::handle_play_profiles_wheel(
                    &state.renderer.gpu,
                    &state.frontend.play_profiles,
                    &mut state.dialogs,
                    &state.shell_layout,
                    lines,
                )
            }
            // The saved-game list on the main menu's Load Saved Game page.
            ScreenPage::LoadSavedGame => {
                state.saved_games.wheel(lines);
            }
            // The in-game Save / Load / Delete browser's list.
            ScreenPage::InGameShell(InGameMenuState::SavedGame(_)) => {
                if let Some(browser) = state.match_state.menus.saved_game_browser_mut() {
                    crate::ui::shell::saved_file_input::wheel(browser, lines);
                }
            }
            // The LAN lobby's lists under the pointer.
            ScreenPage::LanLobby => {
                let now = state.dialogs.now();
                crate::ui::shell::page::wheel_hovered_list(state.dialogs.gui_mut(), lines, now);
            }
            ScreenPage::MovieList => crate::app::shell_movies_credits::handle_movie_list_wheel(
                &state.renderer.gpu,
                &state.movies,
                &mut state.dialogs,
                state.settings.wide_main_menu(),
                lines,
            ),
            ScreenPage::Replays => crate::app::shell_movies_credits::handle_replays_wheel(
                &state.renderer,
                &state.shell_layout,
                &state.frontend.replays,
                &mut state.dialogs,
                lines,
            ),
            ScreenPage::LauncherOptions => Self::screen_wheel_launcher_options(state, lines),
            ScreenPage::Skirmish => Self::screen_wheel_skirmish(state, lines),
            ScreenPage::InGameShell(_)
                if state
                    .match_state
                    .menus
                    .options_page()
                    .is_some_and(|page| page.dialog.shell_list_open()) =>
            {
                Self::screen_wheel_in_game_options(state, lines);
            }
            ScreenPage::InGameShell(InGameMenuState::DropshipLoadout) => {
                // PR 2270: the wheel scrolls the unit list.
                let size = [
                    state.renderer.render_width(state.frontend.chrome.screen()) as i32,
                    state.renderer.render_height(state.frontend.chrome.screen()) as i32,
                ];
                if let Some(screen) = state.match_state.dropship_screen.as_mut() {
                    screen.wheel(lines, size);
                }
            }
            ScreenPage::InGameShell(_) | ScreenPage::Battlefield
                if !state.match_state.paused() && !state.match_state.is_input_locked() =>
            {
                Self::screen_wheel_gameplay(state, lines, wheel.zoom_lines);
            }
            _ => {}
        }
    }

    /// Open drop-down lists on pages that present `state.dialogs` take the
    /// wheel before the page's own list.
    #[must_use]
    fn screen_wheel_dialogs(
        state: &mut AppState,
        screen: ScreenPage,
        lines: f32,
        chooser_open: bool,
    ) -> bool {
        let saved_browser_open = matches!(screen, ScreenPage::NetworkSetup | ScreenPage::Skirmish)
            && (state
                .frontend
                .skirmish_shell_state
                .saved_seed_browser()
                .is_some()
                || state
                    .frontend
                    .skirmish_shell_state
                    .setups_browser()
                    .is_some());
        // Only pages presenting `state.dialogs` (and not covered by a separate
        // overlay or NetworkSetup's own room handler) route open drop-downs here.
        let dialogs_page = !saved_browser_open
            && matches!(
                screen,
                ScreenPage::MainMenu
                    | ScreenPage::SinglePlayer
                    | ScreenPage::MoviesAndCredits
                    | ScreenPage::MovieList
                    | ScreenPage::Replays
                    | ScreenPage::Mods
                    | ScreenPage::MixMods
                    | ScreenPage::GetMods
                    | ScreenPage::PlayProfiles
                    | ScreenPage::Campaign
                    | ScreenPage::LanLobby
                    | ScreenPage::Wol
                    | ScreenPage::Skirmish
            )
            || (matches!(screen, ScreenPage::NetworkSetup) && chooser_open && !saved_browser_open);
        if !dialogs_page {
            return false;
        }
        let (x, y) = state.match_state.input.cursor_px();
        let now = state.dialogs.now();
        if !crate::ui::shell::page::wheel_popup(state.dialogs.gui_mut(), lines, x, y, now) {
            return false;
        }
        state.dialogs.gui_mut().drain_events();
        if matches!(screen, ScreenPage::Wol) {
            state.frontend.chrome.status_line_mut().repaint();
        }
        true
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    fn screen_wheel_main_menu(state: &mut AppState, lines: f32) {
        crate::app::updater::notes::wheel(
            &state.renderer.gpu,
            &state.frontend.main_menu,
            &mut state.dialogs,
            lines,
        );
    }

    fn screen_wheel_choose_map(state: &mut AppState, lines: f32) {
        crate::app::shell_skirmish::handle_choose_map_wheel(
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            state.match_state.input.cursor_px(),
            lines,
        );
    }

    fn screen_wheel_launcher_options(state: &mut AppState, lines: f32) {
        if let Some(mut dialog) = state.frontend.main_menu.take_options_dialog() {
            let (x, y) = (
                state.match_state.input.cursor_x() as i32,
                state.match_state.input.cursor_y() as i32,
            );
            let layout = crate::app::frontend::shell_layout::launcher_options_layout(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &state.settings,
                dialog.category(),
                dialog.menu_plan(),
                dialog.has_installed_mods(),
            );
            dialog.shell_mouse_wheel(lines, x, y, &layout);
            Self::dispatch_launcher_options_output(state, dialog);
        }
    }

    fn screen_wheel_skirmish(state: &mut AppState, lines: f32) {
        let rules = crate::app::shell_rules::active_rules(
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        if crate::app::shell_skirmish::handle_skirmish_shell_mouse_wheel(
            &state.renderer,
            &state.frontend.chrome,
            &mut state.frontend.skirmish_shell_state,
            &mut state.dialogs,
            &state.maps,
            rules,
            &state.strings,
            state.match_state.input.cursor_px(),
            lines,
        ) {
            state.platform.window.request_redraw();
        }
    }

    fn screen_wheel_in_game_options(state: &mut AppState, lines: f32) {
        let rules_source = state.frontend.chrome.rules_source();
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        if let Some(layout) = crate::app::input::pause_menu::options_page_layout(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.match_state.sim_runtime,
            &state.match_state.match_presentation,
            state.match_state.live_network.as_ref(),
            &state.match_state.menus,
            rules,
            &state.settings,
        ) {
            let (x, y) = crate::app::frontend::skirmish_shell_render::in_game_shell_cursor(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &state.match_state.input,
                &state.match_state.match_presentation,
                &state.settings,
            );
            if let Some(page) = state.match_state.menus.options_page_mut() {
                page.dialog.shell_mouse_wheel(lines, x, y, &layout);
            }
        }
    }

    fn screen_wheel_gameplay(state: &mut AppState, lines: f32, zoom_lines: f32) {
        let menu_open = state.match_state.menus.is_open();
        let (input, panel) = state.match_state.input_and_cheat_panel_mut();
        if crate::app::cheat_panel_runtime::mouse_wheel(
            &state.renderer,
            state.frontend.chrome.screen(),
            input,
            panel,
            menu_open,
            lines,
        ) {
            return;
        }
        if !menu_open
            && crate::app::input_driver::handle_chat_box_wheel(&mut state.match_state, lines)
        {
            return;
        }
        if crate::app::presentation::super_timers::wheel(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.presentation_mut(),
            &state.settings,
            lines,
        ) {
            return;
        }
        // Alt is already the force-move key. Only a real choice between
        // bridge surfaces takes its wheel away from the camera or sidebar.
        let bridge_chord = !menu_open && state.match_state.input.bridge_chord();
        let battlefield = (bridge_chord || state.settings.mouse_wheel_zoom())
            && crate::app::input::camera::cursor_over_battlefield(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &state.match_state.input,
                state.match_state.match_presentation.sidebar_layout_spec(),
                &state.settings,
            );
        if battlefield
            && bridge_chord
            && let Some(rt) = state.match_state.sim_runtime.runtime()
            && rt
                .simulation
                .resolved_terrain()
                .and_then(|t| t.bridge_spans())
                .is_some()
            && !state.match_state.cursor_over_minimap_or_sidebar(
                &state.platform,
                &state.renderer,
                &state.frontend,
                state.frontend.chrome.rules_source(),
                &state.shell_rules,
                &state.settings,
            )
        {
            let gadgets = state.match_state.match_presentation.sidebar().gadgets();
            let targets = state
                .match_state
                .cursor_targets(&state.config, Some(&rt.resources.rules));
            let full = state.match_state.control.sandbox_full_visibility();
            if !gadgets.repair_mode_on
                && !gadgets.sell_mode_on
                && !gadgets.power_mode_on
                && !crate::app::input::beacon::mode_active(gadgets)
                && state
                    .match_state
                    .input
                    .cycle_bridge(&rt.simulation, full, &targets, zoom_lines)
            {
                return;
            }
        }
        // Optional player setting: over the battlefield the wheel
        // zooms the camera continuously (in toward the cursor, out
        // around the viewport centre). Over the sidebar and the bottom
        // strip it keeps gamemd's native SidebarUp/SidebarDown routing.
        if state.settings.mouse_wheel_zoom() && battlefield {
            crate::app::input::camera::wheel_zoom(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                state.match_state.camera_mut(),
                &state.settings,
                zoom_lines,
            );
        } else if let Some(action) = crate::app::presentation::sidebar_actions::wheel_notch(lines) {
            Self::screen_wheel_sidebar(state, action);
        }
    }

    fn screen_wheel_sidebar(
        state: &mut AppState,
        action: crate::app::presentation::sidebar_actions::WheelAction,
    ) {
        let frontend_view = state
            .frontend
            .presentation_view(state.match_state.session_mode());
        if !crate::app::presentation::sidebar_actions::sidebar_cameo_wheel(
            &state.platform,
            &state.renderer,
            &state.diag,
            frontend_view,
            &mut state.match_state.presentation_mut(),
            state.frontend.chrome.rules_source(),
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.settings,
            action,
        ) {
            // Every wheel notch scrolls the active build strip by
            // one row. gamemd routes the wheel message straight to
            // the SidebarUp / SidebarDown commands and has no world
            // zoom.
            crate::app::presentation::sidebar_actions::sidebar_scroll_command(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.match_state.presentation_mut(),
                &state.settings,
                action,
            );
        }
    }
}
