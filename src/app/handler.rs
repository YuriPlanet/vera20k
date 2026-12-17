//! Winit lifecycle and window-event routing for the app orchestrator.
//!
//! Event priority and consumption order are player-visible contracts; this
//! module keeps the original handler body intact.

#[cfg(target_os = "android")]
mod classic_touch;

use super::audio_runtime::AppAudioRuntime;
use super::diagnostics::state::DiagnosticsState;
use super::frame::{FramePass, FrameRenderOutcome};
use super::frontend::menu_page_render::FamilyPage;
use super::frontend::state::FrontendState;
use super::input::hotkeys::HotkeyCommand;
use super::input::precedence::{InputLayer, ModalPage, ScreenPage};
use super::input::state::MatchInputState;
use super::match_runtime::state::MatchState;
use super::persistence::options_profile::RetailOptionsProfile;
use super::process_assets::ProcessAssets;
use super::renderer_state::RendererState;
use super::saved_games_page::SavedGamesPage;
use super::strings::Strings;
use super::{
    ActiveEventLoop, App, AppState, ApplicationHandler, ControlFlow, GameScreen, GpuContext,
    Instant, KeyCode, KeyEventExtModifierSupplement, MouseButton, MouseScrollDelta, PhysicalKey,
    PhysicalSize, PlatformState, SfxPlayer, WindowEvent, WindowId,
};
use crate::app::frontend::movies_page::MoviesPage;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::maps::Maps;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::controller::DialogController;
use winit::event::{ElementState, KeyEvent};

/// Normalized mouse-wheel input from one winit `MouseWheel` event.
#[derive(Clone, Copy, Debug, PartialEq)]
struct WheelScroll {
    /// Scroll lines for lists, menus, and the sidebar.
    ui_lines: f32,
    /// Scroll notches for battlefield camera zoom.
    zoom_lines: f32,
}

impl WheelScroll {
    /// Logical pixels per UI scroll line (`PixelDelta` arrives in physical
    /// pixels scaled by the window's scale factor).
    const UI_LOGICAL_PIXELS_PER_LINE: f32 = 30.0;
    /// Logical pixels per battlefield zoom notch: matches a standard browser
    /// `DOM_DELTA_PIXEL` wheel tick (~100 CSS px) and keeps trackpad / Magic
    /// Mouse gestures gentle.
    const ZOOM_LOGICAL_PIXELS_PER_NOTCH: f32 = 100.0;
    /// Cap one OS wheel event so scroll-acceleration bursts cannot jump far at once.
    const MAX_LINES_PER_EVENT: f32 = 3.0;

    fn from_delta(delta: MouseScrollDelta, scale_factor: f64) -> Self {
        match delta {
            MouseScrollDelta::LineDelta(_, y) => {
                let y = if y.is_finite() { y } else { 0.0 };
                Self {
                    ui_lines: y,
                    zoom_lines: y.clamp(-Self::MAX_LINES_PER_EVENT, Self::MAX_LINES_PER_EVENT),
                }
            }
            MouseScrollDelta::PixelDelta(pos) => {
                let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
                    scale_factor
                } else {
                    1.0
                };
                let logical_y = (pos.y / scale) as f32;
                if !logical_y.is_finite() {
                    return Self {
                        ui_lines: 0.0,
                        zoom_lines: 0.0,
                    };
                }
                Self {
                    ui_lines: (logical_y / Self::UI_LOGICAL_PIXELS_PER_LINE)
                        .clamp(-Self::MAX_LINES_PER_EVENT, Self::MAX_LINES_PER_EVENT),
                    zoom_lines: (logical_y / Self::ZOOM_LOGICAL_PIXELS_PER_NOTCH)
                        .clamp(-Self::MAX_LINES_PER_EVENT, Self::MAX_LINES_PER_EVENT),
                }
            }
        }
    }
}

/// One window input, routed to the layer that takes it.
#[derive(Clone, Copy)]
enum Input<'a> {
    Key(&'a KeyEvent),
    /// Pointer motion.
    Move,
    Button(MouseButton, ElementState),
    /// Normalized wheel scroll.
    Wheel(WheelScroll),
}

/// A key's release drops it from the held keys.
fn release_held_key(input: &mut MatchInputState, event: &KeyEvent) {
    if !event.state.is_pressed()
        && let PhysicalKey::Code(code) = event.physical_key
    {
        input.release_held_key(code);
    }
}

/// Report a failed frame, at most once a second.
///
/// A surface that lost its configuration fails every redraw, so an unthrottled
/// error line buries the one failure that explains the rest and everything
/// logged before it. The first failure of a run always gets through.
fn log_render_error(err: &anyhow::Error) {
    const REPEAT_WINDOW: std::time::Duration = std::time::Duration::from_secs(1);
    static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = Instant::now();
    if last.is_some_and(|previous| now.duration_since(previous) < REPEAT_WINDOW) {
        return;
    }
    *last = Some(now);
    log::error!("Render: {err:#}");
}

fn capture_render_continues(deadline: &mut Option<Instant>, outcome: FrameRenderOutcome) -> bool {
    if outcome == FrameRenderOutcome::Deferred {
        *deadline = None;
        true
    } else {
        false
    }
}

impl App {
    #[cfg(target_os = "horizon")]
    fn apply_horizon_touch_pan(
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        frontend: &crate::app::frontend::state::FrontendState,
        match_state: &mut crate::app::match_runtime::state::MatchState,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        exit: &crate::app::process_exit::ProcessExit,
    ) {
        if *frontend.chrome.screen() != GameScreen::InGame
            || match_state.network_wait.dialog_open()
            || crate::app::frontend::shell_transition::blocks_shell_input(
                &frontend.slide_context(),
                exit,
            )
        {
            return;
        }
        let pan = platform.window.horizon_touch_pan();
        if !pan.active || pan.delta == (0.0, 0.0) {
            return;
        }
        let blocked = match_state.paused() || match_state.menus.is_open();
        let sidebar_layout_spec = match_state
            .match_presentation
            .sidebar_layout_spec()
            .clone();
        let (input, world) = match_state.camera_mut();
        if crate::app::input::camera::apply_horizon_touch_pan(
            platform,
            renderer,
            frontend.chrome.screen(),
            input,
            world,
            &sidebar_layout_spec,
            settings,
            blocked,
            pan.origin,
            pan.delta,
        ) {
            platform.window.request_redraw();
        }
    }

    /// An event can interrupt WaitUntil before a capture's render cadence.
    /// Keep that render deadline while still waking for independently due
    /// lobby/network services. Offscreen frames have no swapchain pacing.
    fn capture_render_wait_until(
        &self,
        now: Instant,
        service_wake: Option<Instant>,
    ) -> Option<Instant> {
        self.capture_render_not_before
            .filter(|deadline| now < *deadline)
            .map(|deadline| service_wake.map_or(deadline, |service| deadline.min(service)))
    }

    /// Route the physical keyboard edge before any underlying shell input.
    /// This owns main-menu modal admission; the existing message-box owner
    /// owns its result and teardown.
    /// Native source: gamemd.exe's modal pump5D4D50 and MessageBoxProc5D36A0;
    /// [Win32 dialog key dispatch](https://learn.microsoft.com/en-us/windows/win32/dlgbox/dlgbox-programming-considerations#dialog-box-keyboard-interface).
    pub(crate) fn handle_main_menu_dialog_key(
        state: &mut AppState,
        code: KeyCode,
        pressed: bool,
        repeat: bool,
    ) -> bool {
        if !state.frontend.main_menu_dialog_open() {
            return false;
        }
        let is_escape = code == KeyCode::Escape && pressed && !repeat;
        // VERA's Esc menu: the held key that opened it must not close it, and
        // Esc closes its open list first.
        if repeat
            && state
                .frontend
                .main_menu.shell_message_box()
                .is_some_and(|message_box| message_box.keeps_page())
        {
            return true;
        }
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        if is_escape
            && Self::close_shell_menu_list(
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
            )
        {
            return true;
        }
        if state.frontend.main_menu.shell_message_box().is_some() {
            // IsDialogMessage in the native modal pump5D4D50 admits Enter
            // as IDOK1 and Escape as IDCANCEL2, which the box's hidden IDOK
            // answers; GameExitDefeat6860EA returns to the shell.
            // Keep retained launcher dialogs on their separate Escape path.
            // The native message pump forwards repeated WM_KEYDOWN too;
            // its IsDialogMessage path has no previous-key-state filter.
            if pressed
                && let Some(key) = crate::ui::shell::controller::gui_key(code, false)
                // Alt+Enter is WM_SYSKEYDOWN, not the IDOK-producing
                // WM_KEYDOWN path. Winit combines them; retain the native
                // distinction using the existing modifier owner.
                && (key != vera20k_gui::Key::Enter || !state.platform.modifiers.live().alt_key())
            {
                Self::route_shell_message_box_key(state, key);
            }
        }
        // Otherwise the launcher Options `0xD5` is up (A3 takes its own keys):
        // close an open dropdown first, while keeping `0xD5` itself open since
        // its proc ignores IDCANCEL=2 and emits no Apply, write or event.
        if is_escape && let Some(mut dialog) = state.frontend.main_menu.take_options_dialog() {
            if dialog.shell_list_open() {
                dialog.shell_close_list();
                Self::dispatch_launcher_options_output(state, dialog);
                return true;
            }
            state.frontend.main_menu.set_options_dialog(Some(dialog));
        }
        true
    }

    /// Drop every sticky in-game pointer byte.
    ///
    /// gamemd's capture-changed case drops the button-held byte and tears the
    /// band rectangle down; without this the right-drag pan keeps applying its
    /// anchor-relative step every frame and edge scroll stays inhibited until
    /// the player right-clicks again. The match's chrome keeps its own
    /// sticky capture and must die on the same edge, or the next click is still
    /// routed to the region that captured it (the release that would free it
    /// was lost).
    pub(crate) fn release_in_game_pointer_state(match_state: &mut MatchState) {
        match_state.input.tactical_mouse_mut().reset_on_focus_loss();
        match_state.input.selection_state_mut().cancel_drag();
        // VERA right-click orders: a double-click cannot span a focus change.
        match_state.input.clear_selection_click_chain();
        // VERA formation line: a line being drawn goes with the band box.
        match_state.input.formation_line_mut().cancel();
        match_state.input.cancel_minimap_press();
        // A touch stream can end without an `Ended` when the window loses
        // focus with fingers down, and the live gesture owns the edge-scroll
        // inhibit, so it dies on the same edge as the rest of the pointer
        // state.
        match_state.input.touch_mapper_mut().reset();
        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        crate::app::mobile_hud::cancel_aim_radar_touch();
        crate::app::input::chrome_input::cancel(&mut match_state.match_presentation);
        match_state.cheat_panel_mut().cancel_gesture();
        match_state.match_presentation.dialog_ui_mut().gui_mut().cancel_pointer();
        match_state.menus.reset_diplomacy_page();
        if let Some(page) = match_state.menus.options_page_mut() {
            page.dialog.shell_cancel_pointer_gesture();
        }
        if let Some(dialog) = match_state.menus.sound_dialog_mut() {
            dialog.ui.gui_mut().cancel_pointer();
        }
        if let Some(browser) = match_state.menus.saved_game_browser_mut() {
            browser.reset_interaction();
        }
    }

    fn resize_surface_for_window_size(
        platform: &PlatformState,
        renderer: &mut RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        settings: &RetailOptionsProfile,
        size: PhysicalSize<u32>,
    ) {
        renderer.resize_surface(size.width, size.height);
        // The frame-index wave is driven by wall-clock ticks and repaints every
        // frame, so a mid-flight resize simply lets it finish; no snap/cancel.
        super::shell_main_menu::invalidate_main_menu_movie_if_base_changed(
            &renderer.gpu,
            &mut frontend.main_menu,
        );
        Self::sync_zoom_pass(platform, renderer, settings);
        let frontend_view = frontend.presentation_view(match_state.session_mode());
        crate::app::presentation::sidebar_render::refresh_sidebar_projection(
            platform,
            renderer,
            diag,
            frontend_view,
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
    }

    /// Keep the zoom pass matching the window and the Options choices: a
    /// source target of the window size over the zoom, in the window's
    /// shape or the original 4:3, or none when that is the whole window. The
    /// match reads its size through `render_width`/`render_height`, so a
    /// resize mid-match re-projects the battlefield and sidebar the same way.
    /// A sealed capture never zooms or takes bars.
    pub(crate) fn sync_zoom_pass(
        platform: &PlatformState,
        renderer: &mut RendererState,
        profile: &RetailOptionsProfile,
    ) {
        crate::app::renderer_state::sync_zoom_pass(platform, renderer, profile);
    }

    /// Present by the Options page's VSync box (`[VERA] VSync=`). A sealed
    /// capture keeps presenting in step with the display, as its profile
    /// records.
    pub(crate) fn sync_present_mode(
        platform: &PlatformState,
        gpu: &mut GpuContext,
        profile: &RetailOptionsProfile,
    ) {
        crate::app::renderer_state::sync_present_mode(platform, gpu, profile);
    }

    /// The Options page's Full Screen box: switch the window now. On macOS this
    /// is the system's own full screen with its menu bar and Dock hidden (see
    /// `initialize`). The resize that follows re-fits the menus and the zoom.
    /// The window's new state reaches the profile through
    /// `follow_window_full_screen`.
    ///
    /// Full screen covers the Display list's screen, not whichever one the
    /// window happens to touch, so entering full screen never changes screens.
    /// The window is centred on that screen first: `winit` saves the placement
    /// it restores on leaving full screen while it enters, so the windowed
    /// window then comes back on the same screen the choice names
    /// ([`crate::app::display_target`]).
    pub(crate) fn set_full_screen(
        platform: &mut PlatformState,
        profile: &RetailOptionsProfile,
        full_screen: bool,
    ) {
        if !full_screen {
            // VERA: the game's own switch (the Options and Esc menu boxes, the
            // Full Screen key) leaves full screen to the launch window, not to
            // the placement winit saved on entry. The title-bar button and the
            // system shortcut stay the window system's.
            platform.restore_launch_window();
            return;
        }
        let window = platform.window.clone();
        let displays = crate::app::display_target::current_displays(&window);
        let target = profile.display().clone();
        crate::app::display_target::center_windowed(&window, &displays, &target);
        window.set_fullscreen(Some(crate::app::display_target::fullscreen_for(
            &displays, &target,
        )));
    }

    /// The window owns full screen while the game runs, and can change it by
    /// itself (its title-bar button, the system shortcut). Each event-loop pass
    /// copies its state into the profile and the Options box, so they and the
    /// next launch agree with what the player sees. A resize alone would miss
    /// leaving full screen on macOS: winit clears the state only after the
    /// exit animation's last resize.
    ///
    /// Leaving full screen also re-asserts the Display choice's screen, and
    /// a launch window still owed follows
    /// (`PlatformState::follow_window_placement`).
    fn follow_window_full_screen(
        platform: &mut PlatformState,
        config: &crate::app::config::Config,
        frontend: &mut FrontendState,
        menus: &mut crate::app::input::menus_state::MatchMenusState,
        settings: &mut RetailOptionsProfile,
    ) {
        if platform.capture.running() {
            return;
        }
        let full_screen = platform.window.fullscreen().is_some();
        #[cfg(target_os = "macos")]
        if !full_screen {
            show_menu_bar_and_dock_after_full_screen();
        }
        platform.follow_window_placement(full_screen, settings.full_screen(), settings.display());
        let changed = settings.follow_full_screen(full_screen);
        if let Some(dialog) = frontend.main_menu.options_dialog_mut() {
            dialog.sync_full_screen(full_screen);
        }
        if let Some(page) = menus.options_page_mut() {
            page.dialog.sync_full_screen(full_screen);
        }
        super::shell_menu::shell_menu_follow_full_screen(
            config,
            frontend.main_menu.shell_message_box_mut(),
            settings,
            full_screen,
            changed,
        );
    }

    /// After a frame could not be taken, fit the surface to the window's size
    /// as it is now. Resize events normally keep the two in step, but a
    /// swapchain still stale after its reconfigure can be sized for a window
    /// size no event reported, and only the window's own size frees it. winit
    /// 0.30.12's Windows `set_fullscreen` notes such a race: marking the window
    /// full screen sends resize messages with the old size. A sealed capture
    /// keeps its fixed surface, and a minimised window has no size to fit.
    pub(super) fn follow_window_size(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        process_assets: &ProcessAssets,
        strings: &Strings,
        audio: &mut AppAudioRuntime,
        settings: &RetailOptionsProfile,
    ) {
        if platform.capture.running() {
            return;
        }
        let size = platform.window.inner_size();
        let config = renderer.gpu.config();
        if size.width == 0
            || size.height == 0
            || (size.width, size.height) == (config.width, config.height)
        {
            return;
        }
        log::warn!(
            "Window is {}x{} but its surface is {}x{}; fitting the surface to the window",
            size.width,
            size.height,
            config.width,
            config.height
        );
        Self::resize_surface_for_window_size(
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
            size,
        );
        platform.apply_cursor_confinement();
    }

    /// The screen page's pointer route: a move (`edge` `None`) or a button
    /// edge. A page reading only the left button takes its moves as `None`
    /// and its left edges as `Some(pressed)`.
    pub(super) fn screen_pointer(
        state: &mut AppState,
        screen: ScreenPage,
        edge: Option<(MouseButton, winit::event::ElementState)>,
    ) {
        let down = edge.map(|(_, edge)| edge.is_pressed());
        let left = edge.is_none_or(|(button, _)| button == MouseButton::Left);
        let choose_map = state
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .is_some();
        let skirmish = |state: &mut AppState| match down {
            None => Self::handle_skirmish_shell_mouse_move(state),
            Some(true) => Self::handle_skirmish_shell_mouse_down(state),
            Some(false) => Self::handle_skirmish_shell_mouse_up(state),
        };
        match screen {
            // Play_Movie reads and ignores mouse buttons; Show_Credits
            // queues them as ordinary Keyboard entries.
            ScreenPage::CreditsRoll if down.is_some() => state
                .movies
                .credits_input(crate::app::frontend::credits_roll::CreditsInput::Other),
            ScreenPage::LanLobby => match edge {
                None => crate::app::online_driver::lan::cursor_moved(state),
                Some((button, edge)) => {
                    crate::app::online_driver::lan::mouse(state, button, edge.is_pressed())
                }
            },
            ScreenPage::NetworkSetup if choose_map => {
                if left {
                    skirmish(state);
                }
            }
            ScreenPage::NetworkSetup => match edge {
                None => crate::app::online_driver::setup::cursor_moved(state),
                Some((button, edge)) => {
                    crate::app::online_driver::setup::mouse(state, button, edge.is_pressed())
                }
            },
            ScreenPage::MovieList if left => Self::handle_movie_list_mouse(state, down),
            ScreenPage::Mods if left => Self::handle_mods_mouse(state, down),
            ScreenPage::PlayProfiles if left => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                if let Some(action) = super::shell_play_profiles::handle_play_profiles_mouse(
                    &mut state.platform,
                    &state.config,
                    &mut state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &mut state.match_state.match_presentation,
                    &mut state.frontend.play_profiles,
                    &mut state.dialogs,
                    &mut state.shell_layout,
                    &state.match_state.input,
                    rules,
                    &mut state.process_assets,
                    &state.strings,
                    &mut state.audio.sfx_player,
                    &mut state.settings,
                    down,
                ) {
                    super::shell_play_profiles::finish_play_profiles_action(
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
            }
            ScreenPage::PlayProfiles
                if matches!(edge, Some((MouseButton::Right, ElementState::Pressed))) =>
            {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                super::shell_play_profiles::handle_play_profiles_right_click(
                    &mut state.platform,
                    &state.config,
                    &mut state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.frontend.multiplayer_shell_runtime,
                    &mut state.match_state.match_presentation,
                    &mut state.frontend.play_profiles,
                    &mut state.dialogs,
                    &mut state.shell_layout,
                    &state.match_state.input,
                    rules,
                    &mut state.process_assets,
                    &state.strings,
                    &mut state.audio.sfx_player,
                    &mut state.settings,
                );
            }
            ScreenPage::Replays if left => Self::handle_replays_mouse(state, down),
            ScreenPage::Campaign if left => match down {
                None => {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    super::shell_campaign::handle_campaign_mouse_move(
                        &state.renderer.gpu,
                        &mut state.frontend.chrome,
                        &mut state.frontend.campaign_shell,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.match_state.input,
                        rules,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                    )
                }
                Some(true) => {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    super::shell_campaign::handle_campaign_mouse_down(
                        &state.renderer.gpu,
                        &mut state.frontend.chrome,
                        &mut state.frontend.campaign_shell,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.match_state.input,
                        rules,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                    )
                }
                Some(false) => Self::handle_campaign_mouse_up(state),
            },
            ScreenPage::LoadSavedGame if left => {
                let results = match down {
                    None => super::shell_load_saved_game::handle_load_saved_game_mouse_move(
                        &state.renderer.gpu,
                        &mut state.frontend.chrome,
                        &state.shell_layout,
                        &state.match_state.input,
                        &mut state.saved_games,
                    ),
                    Some(pressed) => super::shell_load_saved_game::handle_load_saved_game_mouse(
                        &state.renderer.gpu,
                        &state.shell_layout,
                        &state.match_state.input,
                        &mut state.saved_games,
                        pressed,
                    ),
                };
                Self::apply_saved_game_input(state, results);
            }
            ScreenPage::Wol if left => match down {
                None => Self::handle_wol_mouse_move(state),
                Some(true) => Self::handle_wol_mouse_down(state),
                Some(false) => Self::handle_wol_mouse_up(state),
            },
            ScreenPage::LauncherOptions if left => Self::handle_launcher_options_mouse(state, down),
            // A retained main-menu dialog takes the click: the SHP
            // quit-confirm modal hit-tests its OK/Cancel here.
            _ if down.is_some() && state.frontend.main_menu_dialog_open() => {
                if screen == ScreenPage::MainMenu
                    && state.frontend.main_menu.shell_message_box().is_some()
                    && left
                {
                    Self::handle_shell_message_box_mouse(state, down == Some(true));
                }
            }
            ScreenPage::CoopScore => match edge {
                None => {
                    let mut sounds = UiSounds::default();
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    crate::app::input::coop_score::cursor_moved(
                        &state.renderer,
                        &state.frontend.scores,
                        &state.frontend.multiplayer_shell_runtime,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.match_state.session,
                        &state.match_state.sim_runtime,
                        &state.match_state.input,
                        rules,
                        &state.strings,
                        &mut sounds,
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
                }
                Some((button, edge)) => {
                    crate::app::online_driver::coop_score_mouse(state, button, edge.is_pressed())
                }
            },
            ScreenPage::CampaignScore if left => Self::handle_campaign_score_mouse(state, down),
            ScreenPage::Score if left => Self::handle_score_shell_mouse(state, down),
            ScreenPage::Skirmish if left => skirmish(state),
            ScreenPage::SinglePlayer if left => {
                Self::handle_family_page_mouse(state, FamilyPage::SinglePlayer, down);
            }
            ScreenPage::MoviesAndCredits if left => {
                Self::handle_family_page_mouse(state, FamilyPage::MoviesAndCredits, down);
            }
            // While the SHP quit-confirm modal owns the controller, the menu
            // move handler must not re-activate 0xE2 and reset the gesture:
            // the open box takes the move, and the update offer's change list
            // follows it.
            ScreenPage::MainMenu
                if down.is_none() && state.frontend.main_menu.shell_message_box().is_some() =>
            {
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                crate::app::updater::notes::cursor_moved(
                    &state.renderer.gpu,
                    &state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.match_state.input,
                );
            }
            ScreenPage::MainMenu if left => Self::handle_main_menu_shell_mouse(state, down),
            ScreenPage::InGameShell(_) | ScreenPage::Battlefield => match edge {
                None => crate::app::input_driver::handle_cursor_moved_in_game(state),
                Some((button, edge)) => {
                    crate::app::input_driver::handle_mouse_input(state, button, edge)
                }
            },
            _ => {}
        }
    }

    /// Routes one window input to the layer `input::precedence` names, then
    /// asks for one draw: the pages' input handlers ask for none of their
    /// own. Pointer motion over a match waits for the redraw gate's limit.
    fn route_input(state: &mut AppState, input: Input) {
        Self::route_to_layer(state, input);
        if !matches!(input, Input::Move) || *state.frontend.chrome.screen() != GameScreen::InGame {
            state.platform.window.request_redraw();
        }
    }

    fn route_to_layer(state: &mut AppState, input: Input) {
        use crate::app::frontend::preview_zoom;
        use crate::app::input::tooltips;
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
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
        match (layer, input) {
            (InputLayer::HouseOutcomeWait, Input::Key(event)) => {
                return release_held_key(&mut state.match_state.input, event);
            }
            (InputLayer::HouseOutcomeWait, Input::Button(_, edge)) => {
                if !edge.is_pressed() {
                    Self::release_in_game_pointer_state(&mut state.match_state);
                }
                return;
            }
            (InputLayer::HouseOutcomeWait, _) => return,
            (InputLayer::Page(ModalPage::NetworkFailure), input) => {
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
                return;
            }
            _ => {}
        }
        let zoom_page = matches!(
            layer,
            InputLayer::Screen(ScreenPage::NetworkSetup | ScreenPage::Skirmish)
        );
        // Resolved here for the guard below: nothing writes the route or
        // screen before it runs.
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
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
                return;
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
                return;
            }
            // Shared tooltip service: every move restarts the show delay and
            // hides a visible tip, and any button edge (middle too) kills a
            // visible tip and its timer (study S1).
            Input::Move => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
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
                )
            }
            Input::Button(..) => {
                tooltips::on_button_event(&state.diag, &mut state.match_state.presentation_mut())
            }
            Input::Key(_) | Input::Wheel(_) => {}
        }
        let screen = match layer {
            InputLayer::Screen(screen) => screen,
            // The wait loop pumps 0xEA without IsDialogMessage and polls no
            // game keys while it is open (0x006497EC); its mouse route
            // belongs to the in-game dispatch.
            InputLayer::Page(ModalPage::NetworkWait) => {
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
                return;
            }
            InputLayer::Page(ModalPage::Keyboard) => {
                use crate::app::menus_driver;
                match input {
                    Input::Key(event) => menus_driver::keyboard_key(state, event),
                    Input::Move => menus_driver::keyboard_cursor_moved(state),
                    Input::Button(button, edge) => {
                        menus_driver::keyboard_mouse(state, button, edge.is_pressed())
                    }
                    Input::Wheel(wheel) => menus_driver::keyboard_wheel(state, wheel.ui_lines),
                }
                return;
            }
            // The open box takes the input; the update offer's change list
            // follows the pointer and the wheel.
            InputLayer::Page(ModalPage::ShellMessageBox) => {
                match input {
                    Input::Key(event) => {
                        if let PhysicalKey::Code(code) = event.physical_key {
                            super::shell_main_menu::raise_shell_message_box(&state.frontend.main_menu, &mut state.dialogs);
                            Self::handle_main_menu_dialog_key(
                                state,
                                code,
                                event.state.is_pressed(),
                                event.repeat,
                            );
                        }
                    }
                    Input::Move => {
                        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                        crate::app::updater::notes::cursor_moved(
                            &state.renderer.gpu,
                            &state.frontend.main_menu,
                            &mut state.dialogs,
                            &state.match_state.input,
                        );
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        super::shell_mod_import::cursor_moved(
                            &state.renderer,
                            &mut state.frontend.main_menu,
                            &mut state.dialogs,
                            &state.match_state.input,
                        );
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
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
                    Input::Button(MouseButton::Left, edge) => {
                        super::shell_main_menu::raise_shell_message_box(&state.frontend.main_menu, &mut state.dialogs);
                        // Add Mod's parts list takes its own presses.
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        if super::shell_mod_import::pointer_button(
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
                    Input::Wheel(wheel) => {
                        let lines = wheel.ui_lines;
                        if super::shell_menu::shell_menu_wheel(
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
                        super::shell_mod_import::wheel(
                            &state.platform.window,
                            &state.renderer,
                            &mut state.frontend.main_menu,
                            &mut state.dialogs,
                            lines,
                        );
                    }
                }
                return;
            }
            // A slide or the quit cascade takes no input; the status card
            // took the shell error's.
            InputLayer::ShellTransition
            | InputLayer::HouseOutcomeWait
            | InputLayer::Page(ModalPage::NetworkFailure | ModalPage::ShellError) => return,
        };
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

    /// The keys taken ahead of every page: the release that ends an
    /// admitted planning gesture, and VERA's every-screen window keys. True
    /// when the key was used.
    fn window_key(
        platform: &mut PlatformState,
        renderer: &mut RendererState,
        diag: &DiagnosticsState,
        frontend: &mut FrontendState,
        maps: &mut Maps,
        match_state: &mut MatchState,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &crate::app::shell_rules::ShellRules,
        strings: &mut Strings,
        settings: &RetailOptionsProfile,
        event: &KeyEvent,
    ) -> bool {
        // Host delivery adaptation: dialogs may consume ordinary keys,
        // but a release for an admitted planning gesture must still
        // end that gesture. Opening a menu itself never commits it.
        if !event.state.is_pressed()
            && *frontend.chrome.screen() == GameScreen::InGame
            && let PhysicalKey::Code(code) = event.physical_key
            && match_state.input.planning().owns_key(code)
        {
            let (input, mut bus, match_audio, _) = match_state.planning_ctx(
                platform,
                renderer,
                diag,
                frontend,
                rules_source,
                shell_rules,
                settings,
            );
            crate::app::input::planning_mode::key_edge(
                input,
                &mut bus,
                match_audio,
                strings,
                crate::app::input::hotkeys::HotkeyResolution::Unhandled,
                code,
                event.state,
                event.repeat,
            );
            match_state.input.release_held_key(code);
            return true;
        }
        // VERA's every-screen keys, as the Keyboard page's VERA section
        // binds them: Lock Cursor to Window (Ctrl+Alt+L), Full Screen
        // (Alt+Enter) and Performance Stats (Ctrl+Alt+F) by default. Scroll
        // Lock and, on macOS, the system's Ctrl+Cmd+F stay fixed
        // extras ahead of the bindings. All are consumed before retail
        // key dispatch, but a key the Keyboard page is capturing goes
        // to the page.
        let modifiers = platform.modifiers.live();
        let fixed = match event.physical_key {
            PhysicalKey::Code(KeyCode::ScrollLock) => Some(HotkeyCommand::LockCursor),
            PhysicalKey::Code(KeyCode::KeyF)
                if cfg!(target_os = "macos")
                    && modifiers.control_key()
                    && modifiers.super_key()
                    && !modifiers.alt_key() =>
            {
                Some(HotkeyCommand::FullScreen)
            }
            _ => None,
        };
        let capturing = frontend
            .main_menu.keyboard_dialog()
            .is_some_and(|dialog| dialog.capture_focused());
        let window_command = fixed.or_else(|| {
            if capturing {
                return None;
            }
            let unmodified = event.key_without_modifiers();
            let logical = crate::app::input::hotkeys::binding_logical_key(
                &event.logical_key,
                &unmodified,
                event.location,
            );
            match_state
                .input
                .hotkey_bindings()
                .window_command(logical, event.location, modifiers)
        });
        // A capture keeps its fixed surface, and its Full Screen key
        // goes on to the screen.
        let Some(command) = window_command
            .filter(|command| *command != HotkeyCommand::FullScreen || !platform.capture.running())
        else {
            return false;
        };
        if event.state.is_pressed() && !event.repeat {
            crate::app::in_game_dispatch::hotkeys::run_window_command(
                platform,
                &mut renderer.performance_overlay,
                frontend,
                maps,
                match_state,
                rules_source,
                shell_rules,
                strings,
                settings,
                command,
            );
        }
        true
    }

    /// Android: the dialog the current page has open, if any. A page whose
    /// dialog ignored the press would otherwise run the page's Back and leave
    /// the page with the dialog still in its state.
    #[cfg(target_os = "android")]
    fn android_back_cancel_dialog(state: &mut AppState, event_loop: &ActiveEventLoop) -> bool {
        // The startup-failure card has no close: its only action besides the
        // import is Quit, which is what BACK does there.
        if state.frontend.main_menu.shell_error().is_some() {
            event_loop.exit();
            return true;
        }
        // The network cards: the failure box has one button, which finishes it,
        // and the connection wait's only lower button is Quit.
        if state.match_state.network_failure.is_some() {
            crate::app::match_runtime::network_failure::acknowledge(
                &mut state.match_state.network_failure,
            );
            return true;
        }
        if state.match_state.network_wait.page().is_some() {
            crate::app::match_runtime::network_match::request_leave(
                &mut state.match_state.network_wait,
            );
            return true;
        }
        // The launcher Options page answers BACK as its Back button.
        if state.frontend.main_menu.options_dialog().is_some() {
            Self::back_from_launcher_options(state);
            return true;
        }
        // The skirmish page's own box and pages answer BACK before the page's
        // Back, each as its own button does.
        if state.frontend.skirmish_shell_state.setups_browser().is_some() {
            // A prompt takes BACK first: it is dismissed and the page stays.
            let prompt_open = state
                .frontend
                .skirmish_shell_state
                .setups_browser()
                .is_some_and(|browser| browser.prompt.is_some());
            if prompt_open {
                super::shell_skirmish_setups::dismiss_skirmish_setups_prompt(
                    &state.platform.window,
                    &mut state.frontend.skirmish_shell_state,
                );
                return true;
            }
            // The saved setups page leaves on Escape (its Back).
            let mut sounds = UiSounds::default();
            super::shell_skirmish_setups::handle_skirmish_setups_key(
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
                Some(KeyCode::Escape),
                None,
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
            return true;
        }
        if state.frontend.skirmish_shell_state.game_options().is_some() {
            super::shell_skirmish::close_skirmish_game_options(
                &state.platform,
                &state.config,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                &mut state.process_assets,
                &mut state.settings,
            );
            return true;
        }
        // A network room's Game Options box answers BACK as its Cancel; its
        // second page returns to the first, as 主要選項 does.
        if state
            .frontend
            .multiplayer_setup
            .as_ref()
            .is_some_and(|ui| ui.game_options)
        {
            use crate::ui::multiplayer_setup::{RoomBox, SetupAction};
            let page = state
                .frontend
                .multiplayer_setup
                .as_ref()
                .map(|ui| ui.game_options_page)
                .unwrap_or_default();
            crate::app::online_driver::setup::apply_action(
                state,
                match page {
                    RoomBox::MoreOptions => SetupAction::GameOptions(Some(RoomBox::GameOptions)),
                    RoomBox::GameOptions => SetupAction::GameOptions(None),
                },
            );
            return true;
        }
        if state
            .frontend
            .skirmish_shell_state
            .validation_modal()
            .is_some()
        {
            super::shell_skirmish::close_validation_modal_from_controller(
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
            );
            return true;
        }
        // The random-map dialog sits over a hidden chooser when it was opened
        // from Create Random Map, so it answers first.
        if state
            .frontend
            .skirmish_shell_state
            .random_map_setup_modal()
            .is_some()
        {
            Self::apply_random_map_leave(state, super::shell_random_map::RandomMapLeave::Cancel);
            return true;
        }
        if state
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .is_some()
        {
            Self::apply_choose_map_leave(state, super::shell_skirmish::ChooseMapLeave::Cancel);
            return true;
        }
        if state.frontend.main_menu.keyboard_dialog().is_some() {
            crate::app::menus_driver::keyboard_cancel(state);
            return true;
        }
        if state.frontend.mods.name_dialog().is_some() {
            let on_mods_page = crate::app::input::precedence::route_page(
                &state.frontend,
                &state.saved_games,
                &state.movies,
            ) == ScreenPage::Mods;
            super::shell_mods::answer_name_dialog(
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
                on_mods_page,
                false,
            );
            return true;
        }
        false
    }

    /// Android: whether the screen takes BACK at all. A screen without a Back
    /// (the loading screen, for one) drops the press: the activity never
    /// finishes the task on BACK (`input::android_back`).
    #[cfg(target_os = "android")]
    fn android_back_consumes(state: &AppState) -> bool {
        if state.frontend.replays.playing()
            || state.frontend.main_menu.shell_message_box().is_some()
            || *state.frontend.chrome.screen() == GameScreen::InGame
        {
            return true;
        }
        let layer = crate::app::input::precedence::input_layer(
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
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            &state.settings,
            &state.saved_games,
            &state.exit,
        );
        let crate::app::input::precedence::InputLayer::Screen(page) = layer else {
            return false;
        };
        matches!(
            page,
            ScreenPage::MainMenu
                | ScreenPage::SinglePlayer
                | ScreenPage::MoviesAndCredits
                | ScreenPage::MovieList
                | ScreenPage::Replays
                | ScreenPage::Mods
                | ScreenPage::PlayProfiles
                | ScreenPage::Campaign
                | ScreenPage::LoadSavedGame
                | ScreenPage::Skirmish
                | ScreenPage::NetworkSetup
                | ScreenPage::LanLobby
                | ScreenPage::Wol
                | ScreenPage::FullscreenMovie
                | ScreenPage::CreditsRoll
                | ScreenPage::Score
                | ScreenPage::CampaignScore
                | ScreenPage::CoopScore
                | ScreenPage::ResultCard
        )
    }

    /// Android: one BACK press. A match takes it as Escape; a shell page takes
    /// it as the page's own Back (the sidebar's last row); the main menu asks
    /// Exit's confirmation; a movie or the credits roll take their Escape. The
    /// press is this frame's, so it can never carry into another page.
    #[cfg(target_os = "android")]
    fn android_back(state: &mut AppState, event_loop: &ActiveEventLoop) {
        // A dialog the page has open answers BACK as its Cancel before the
        // page's own Back runs, or the page would leave with the dialog open.
        if Self::android_back_cancel_dialog(state, event_loop) {
            return;
        }
        // Start Game's verify dialog (0x130) answers BACK as its cancel: the
        // start aborts and the room or lobby comes back.
        if crate::app::shell_network_setup::verify_up(
            state.frontend.network_setup_protocol.as_ref(),
        ) {
            crate::app::online_driver::wol::start_aborted(state);
            return;
        }
        if !Self::android_back_consumes(state) {
            return;
        }
        // The shell's own box answers Back as its Cancel before any page.
        if state.frontend.main_menu.shell_message_box().is_some() {
            Self::resolve_shell_message_box(state, 1);
            return;
        }
        if state.frontend.replays.playing() {
            Self::return_to_replays(state);
            return;
        }
        if *state.frontend.chrome.screen() == GameScreen::InGame {
            Self::escape_press_in_game(state);
            return;
        }
        let layer = crate::app::input::precedence::input_layer(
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
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            &state.settings,
            &state.saved_games,
            &state.exit,
        );
        let screen = match layer {
            crate::app::input::precedence::InputLayer::Screen(page) => page,
            _ => return,
        };
        Self::android_back_page(state, screen);
    }

    /// Android: the page Back a shell page's own last sidebar row runs.
    #[cfg(target_os = "android")]
    fn android_back_page(state: &mut AppState, screen: ScreenPage) {
        use crate::app::frontend::shell_transition::ShellSlideKind;
        match screen {
            // The root keeps Exit's confirmation, as its button does.
            ScreenPage::MainMenu => {
                Self::leave_shell_dialog(state, ShellSlideKind::MainMenu, |state| {
                    Self::handle_main_menu_shell_action(
                        state,
                        crate::ui::main_menu_shell::MainMenuShellAction::ExitGame,
                    )
                })
            }
            ScreenPage::SinglePlayer => {
                Self::leave_shell_dialog(state, ShellSlideKind::SinglePlayer, |state| {
                    Self::handle_single_player_shell_action(
                        state,
                        crate::ui::single_player_shell::SinglePlayerShellAction::MainMenu,
                    )
                })
            }
            ScreenPage::MoviesAndCredits => {
                Self::leave_shell_dialog(state, ShellSlideKind::MoviesAndCredits, |state| {
                    let _ = super::shell_movies_credits::handle_movies_credits_action(
                        &state.renderer.gpu,
                        &mut state.frontend.chrome,
                        &mut state.frontend.main_menu,
                        &mut state.movies,
                        &mut state.dialogs,
                        &state.settings,
                        crate::ui::movies_credits_shell::MoviesCreditsAction::MainMenu,
                    );
                })
            }
            // The movie list's Back reopens Movies & Credits.
            ScreenPage::MovieList => {
                Self::leave_shell_dialog(state, ShellSlideKind::MovieList, |state| {
                    super::shell_movies_credits::open_movies_credits_page(
                        &mut state.frontend.chrome,
                        &mut state.frontend.main_menu,
                        &mut state.movies,
                        &mut state.dialogs,
                    )
                })
            }
            ScreenPage::Replays => Self::close_replays(state),
            ScreenPage::Mods => Self::leave_shell_dialog(state, ShellSlideKind::Mods, |state| {
                super::shell_mods::close_mods_page(
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.frontend.mods,
                    &mut state.dialogs,
                );
                super::shell_main_menu::open_launcher_options_dialog(
                    &state.platform,
                    &state.config,
                    &state.renderer,
                    &mut state.shell_art,
                    &mut state.frontend.chrome,
                    &mut state.frontend.main_menu,
                    &mut state.dialogs,
                    &state.process_assets,
                    &state.strings,
                    &state.audio,
                    &state.settings,
                );
            }),
            ScreenPage::PlayProfiles => {
                if let Some(action) = super::shell_play_profiles::handle_play_profiles_key(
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
                    Some(KeyCode::Escape),
                    None,
                ) {
                    super::shell_play_profiles::finish_play_profiles_action(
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
            }
            // VERA's campaign catalog closes on Escape; the retail campaign
            // page returns to Single Player.
            ScreenPage::Campaign if state.process_assets.client_campaigns().is_some() => {
                Self::campaign_catalog_key(state, vera20k_gui::Key::Escape)
            }
            ScreenPage::Campaign => {
                Self::leave_shell_dialog(state, ShellSlideKind::Campaign, |state| {
                    super::shell_campaign::commit_campaign_back(
                        &mut state.frontend.chrome,
                        &mut state.frontend.main_menu,
                        &mut state.frontend.campaign_shell,
                        &mut state.dialogs,
                        &state.persistence.repository,
                    )
                })
            }
            ScreenPage::LoadSavedGame => {
                // The box takes BACK as its negative answer. A conversion's
                // name edit takes Escape; otherwise Back leaves the page.
                match state.saved_games.browser() {
                    Some(browser) if browser.prompt.is_some() => {
                        use crate::ui::shell::saved_file_input::BrowserInputResult;
                        Self::apply_saved_game_input(
                            state,
                            vec![BrowserInputResult::PromptAnswer(false)],
                        );
                        state.platform.window.request_redraw();
                    }
                    Some(browser) if browser.is_naming_conversion() => {
                        Self::saved_game_key(state, Some(KeyCode::Escape), None);
                    }
                    _ => Self::close_saved_game_browser(state),
                }
            }
            ScreenPage::Skirmish => Self::handle_skirmish_back(state),
            ScreenPage::NetworkSetup => crate::app::online_driver::setup::apply_action(
                state,
                crate::ui::multiplayer_setup::SetupAction::Back,
            ),
            ScreenPage::LanLobby => {
                // The lobby's Create box and notice take BACK first, as their
                // Cancel and OK do.
                let boxed = crate::app::shell_lan::modal_or_creating(state.frontend.lan.as_ref());
                if boxed {
                    crate::app::online_driver::lan::key_press(state, Some(KeyCode::Escape), None);
                    return;
                }
                let mut sounds = UiSounds::default();
                let session_mode = state.match_state.session_mode();
                let route = state.frontend.chrome.shell_route();
                let screen = state.frontend.chrome.screen().clone();
                let step = {
                    let mut targets = crate::app::shell_lan::ChatTargets {
                        route,
                        lan: Some(&mut state.frontend.lan),
                        multiplayer_setup: &mut state.frontend.multiplayer_setup,
                        wol: &mut state.frontend.wol,
                    };
                    crate::app::shell_lan::dispatch(
                        &state.platform,
                        &state.renderer,
                        &screen,
                        &mut targets,
                        &mut state.frontend.multiplayer_shell_runtime,
                        &state.frontend.room_prefs,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &mut state.match_state.lan_service,
                        &mut state.match_state.session,
                        session_mode,
                        &state.strings,
                        &mut sounds,
                        crate::ui::lan_shell::LanLobbyAction::Back,
                    )
                };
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
                if let Some(step) = step {
                    crate::app::online_driver::lan::apply_step(state, step);
                }
            }
            ScreenPage::Wol => {
                // The lobby and its pages answer BACK as their own Back:
                // popups cancel, Options and Quick Match close, the chat view
                // returns to the games, the games leave to the welcome page.
                if Self::back_pressed(state) {
                    return;
                }
                Self::handle_wol_key(state, Some(KeyCode::Escape), true, None)
            }
            // The two screens whose Back is their Escape: a movie skips and the
            // credits roll ends.
            ScreenPage::FullscreenMovie => {
                let modifiers = winit::keyboard::ModifiersState::empty();
                super::shell_movies_credits::fullscreen_movie_key(
                    modifiers,
                    &mut state.movie_player,
                    KeyCode::Escape,
                    true,
                );
                super::shell_movies_credits::fullscreen_movie_key(
                    modifiers,
                    &mut state.movie_player,
                    KeyCode::Escape,
                    false,
                );
            }
            ScreenPage::CreditsRoll => state
                .movies
                .credits_input(crate::app::frontend::credits_roll::CreditsInput::Escape),
            // The score pages leave on their Continue button, which is what
            // BACK means there too.
            ScreenPage::Score | ScreenPage::CampaignScore => Self::leave_shell_dialog(
                state,
                ShellSlideKind::Score,
                Self::leave_mission_result_screen,
            ),
            // The co-op result page's sidebar-bottom Quit is what BACK means
            // there: Continue readies the next round, which is a forward
            // action, not a back.
            ScreenPage::CoopScore => crate::app::online_driver::coop_apply_action(
                state,
                crate::ui::coop_score_shell::CoopScoreAction::Quit,
            ),
            // A result with no native score page leaves as its menu does.
            ScreenPage::ResultCard => Self::leave_mission_result_screen(state),
            // `android_back_consumes` admits only the pages above.
            _ => {}
        }
    }

    /// Android's BACK press and macOS's Cmd+Q (`app::quit_guard`) in a match
    /// are the Escape key's press. An open menu closes on it first; otherwise
    /// the Escape edge runs, whose binding opens the pause menu. A BACK press
    /// left over when the match ends is dropped (`input::android_back`).
    #[cfg(any(target_os = "android", target_os = "macos"))]
    fn escape_press_in_game(state: &mut AppState) {
        if state.frontend.replays.playing() {
            Self::return_to_replays(state);
            return;
        }
        if Self::in_game_menu_owns_escape(&state.match_state.menus) {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            return Self::route_in_game_menu_escape(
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
        }
        let escape = winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape);
        crate::app::input_driver::in_game_key_edge(
            state,
            crate::app::types::InGameKeyEdge {
                physical: KeyCode::Escape,
                logical: &escape,
                unmodified: &escape,
                location: winit::keyboard::KeyLocation::Standard,
                state: ElementState::Pressed,
                repeat: false,
                text: None,
            },
            state.match_state.paused(),
        );
    }

    /// A key on the screen's page, in the order the pages take keys.
    fn screen_key(state: &mut AppState, screen: ScreenPage, event: &KeyEvent) {
        let pressed = event.state.is_pressed();
        let fresh_press = pressed && !event.repeat;
        let zoom_page = matches!(screen, ScreenPage::NetworkSetup | ScreenPage::Skirmish);
        let chooser_open = state
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .is_some();
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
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
        #[cfg(target_os = "android")]
        if screen == ScreenPage::Mods && state.frontend.mods.name_dialog().is_some() {
            super::shell_mods::name_dialog_key(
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
                true,
                event,
            );
            return;
        }
        // For Choose Map's search guard below; the guards before it only read.
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        match screen {
            ScreenPage::PlayProfiles => {
                if pressed
                    && let PhysicalKey::Code(code) = event.physical_key
                    && (fresh_press || code != KeyCode::Escape)
                    && let Some(action) = super::shell_play_profiles::handle_play_profiles_key(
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
                    super::shell_play_profiles::finish_play_profiles_action(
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
                return;
            }
            ScreenPage::CoopScore => return crate::app::online_driver::coop_score_key(state, event),
            ScreenPage::Campaign if state.process_assets.client_campaigns().is_some() => {
                if pressed
                    && let PhysicalKey::Code(code) = event.physical_key
                    && let Some(key) = crate::ui::shell::controller::gui_key(code, false)
                    && (key != vera20k_gui::Key::Enter || fresh_press)
                {
                    Self::campaign_catalog_key(state, key);
                    state.platform.window.request_redraw();
                }
                return;
            }
            ScreenPage::LanLobby => return crate::app::online_driver::lan::key(state, event),
            // VERA: typing in Choose Map fills its search line.
            _ if zoom_page && {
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
                super::shell_skirmish::choose_map_search_key(
                    &mut state.platform,
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.dialogs,
                    &state.maps,
                    on_choose_map_screen,
                    event,
                )
            } =>
            {
                return;
            }
            ScreenPage::NetworkSetup if !chooser_open => {
                return crate::app::online_driver::setup::key(state, event);
            }
            // ChooseMap's loop has no IsDialogMessage. Only the existing
            // eject prompt consumes its default keys.
            ScreenPage::NetworkSetup => {
                if fresh_press && let PhysicalKey::Code(code) = event.physical_key {
                    let mut sounds = UiSounds::default();
                    let taken = super::shell_skirmish::route_validation_modal_key(
                        &state.platform.window,
                        &state.renderer,
                        &state.frontend.chrome,
                        &state.frontend.main_menu,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.dialogs,
                        &mut sounds,
                        code,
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
                    if !taken
                        && matches!(
                            code,
                            KeyCode::Escape | KeyCode::Enter | KeyCode::NumpadEnter
                        )
                    {
                        Self::answer_choose_map_prompt_key(state, code != KeyCode::Escape);
                    }
                }
                return;
            }
            _ => {}
        }
        if screen == ScreenPage::Skirmish {
            // The seed browser, then VERA's Setups page, takes the keys
            // over the page.
            let shell = &state.frontend.skirmish_shell_state;
            let game_options = shell.game_options().is_some();
            let browser_key: Option<fn(&mut AppState, Option<KeyCode>, Option<&str>)> =
                if shell.saved_seed_browser().is_some() {
                    Some(|state, code, text| {
                        let mut sounds = UiSounds::default();
                        super::shell_saved_seeds::handle_saved_seed_browser_key(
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
                    })
                } else if shell.setups_browser().is_some() {
                    Some(|state, code, text| {
                        let mut sounds = UiSounds::default();
                        super::shell_skirmish_setups::handle_skirmish_setups_key(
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
                        if state.frontend.skirmish_shell_state.setups_browser().is_none() {
                            crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
                                state.config.game_config().map(|cfg| cfg.paths.settings_dir()),
                                state.config.active_mod_profile(),
                                &mut state.frontend.skirmish_shell_state,
                                &state.settings,
                            );
                        }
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
                return;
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
                    super::shell_skirmish::skirmish_game_options_key(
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
                return;
            }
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
        // A shared pause must be resumable without a simulation tick,
        // including while the local Options dialog is open.
        if in_game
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
            return;
        }
        match screen {
            ScreenPage::FullscreenMovie => {
                return super::shell_movies_credits::fullscreen_movie_key(
                    state.platform.modifiers.live(),
                    &mut state.movie_player,
                    code,
                    pressed,
                );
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
                return state.movies.credits_input(input);
            }
            _ => {}
        }
        if Self::handle_main_menu_dialog_key(state, code, pressed, event.repeat) {
            return;
        }
        let mut sounds = UiSounds::default();
        let typed_code = super::shell_main_menu::handle_main_menu_typed_code_key(
            &state.frontend.chrome,
            &mut state.frontend.main_menu,
            &mut sounds,
            &mut state.settings,
            event,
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
        if typed_code {
            return;
        }
        if screen == ScreenPage::Skirmish && fresh_press {
            let mut sounds = UiSounds::default();
            let taken = super::shell_skirmish::route_validation_modal_key(
                &state.platform.window,
                &state.renderer,
                &state.frontend.chrome,
                &state.frontend.main_menu,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                &mut sounds,
                code,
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
            if taken
                || (enter_or_escape
                    && Self::answer_choose_map_prompt_key(state, code != KeyCode::Escape))
            {
                return;
            }
        }
        let menu = state.match_state.menus.in_game_menu();
        match screen {
            ScreenPage::Wol => {
                return Self::handle_wol_key(state, Some(code), pressed, event.text.as_deref());
            }
            ScreenPage::Replays => {
                if fresh_press {
                    match code {
                        KeyCode::Escape => Self::close_replays(state),
                        KeyCode::Enter | KeyCode::NumpadEnter => Self::watch_replay(
                            state,
                            crate::app::frontend::shell_transition::ShellSlideKind::Replays,
                        ),
                        _ => {}
                    }
                }
                return;
            }
            // The saved-game loop takes the key on the menu's page and in
            // the in-game dialog alike.
            ScreenPage::LoadSavedGame | ScreenPage::InGameShell(InGameMenuState::SavedGame(_)) => {
                if pressed {
                    Self::saved_game_key(state, Some(code), event.text.as_deref());
                }
                return;
            }
            // 0x005D36A0: IDOK and IDCANCEL both answer result 1.
            _ if in_game && menu == InGameMenuState::Surrender => {
                if fresh_press && enter_or_escape {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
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
                return;
            }
            // B8 has no IDOK/IDCANCEL close command. Neither has 0x73: its
            // proc keys commands by GetDlgCtrlID(lParam) (0x006581A7), and
            // Return 0x423 is owner-drawn, so Enter and Escape name no child
            // it handles.
            ScreenPage::InGameShell(
                InGameMenuState::Sound
                | InGameMenuState::Diplomacy
                | InGameMenuState::MissionBriefing,
            ) => return,
            // B6 accepts default IDOK1 as Resume (4F1A59..4F1A65). Owner
            // buttons reject focus through610CA0:6118BF..DE; their resource
            // has no WS_TABSTOP. Do not invent a focused-button Return/Space
            // route. IDCANCEL is ignored.
            ScreenPage::InGameShell(InGameMenuState::AbortConfirm) => {
                if fresh_press && matches!(code, KeyCode::Enter | KeyCode::NumpadEnter) {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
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
                return;
            }
            _ => {}
        }
        // Shared pause still admits chat. The keyboard owner consumes chat
        // first, then blocks gameplay hotkeys.
        if !crate::app::input::hotkeys::input_admitted_while_paused(
            locally_paused_at_event,
            &event.logical_key,
        ) || (screen == ScreenPage::Skirmish
            && pressed
            && !is_escape
            && super::shell_skirmish::handle_skirmish_shell_key_input(
                &state.platform,
                &state.renderer.bit_font,
                &mut state.frontend.skirmish_shell_state,
                &mut state.dialogs,
                code,
                event.text.as_deref(),
            ))
            || !in_game
        {
            return;
        }
        // An existing modal handles Escape before tactical input. World
        // Escape goes through the bindings below; Options opens B5 only if
        // selected, or as the native fallback.
        if is_escape && Self::in_game_menu_owns_escape(&state.match_state.menus) {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            return Self::route_in_game_menu_escape(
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
    }

    /// The wheel on the screen's page. ComboDropWin consumes no mouse-wheel
    /// selection or scroll; VERA's open drop-down lists take it on every
    /// shell page (a closed combo takes none). The pages left out have no
    /// wheel route.
    fn screen_wheel(state: &mut AppState, screen: ScreenPage, wheel: WheelScroll) {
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
                    | ScreenPage::PlayProfiles
                    | ScreenPage::Campaign
                    | ScreenPage::LanLobby
                    | ScreenPage::Wol
                    | ScreenPage::Skirmish
            )
            || (matches!(screen, ScreenPage::NetworkSetup) && chooser_open && !saved_browser_open);
        if dialogs_page {
            let (x, y) = state.match_state.input.cursor_px();
            let now = state.dialogs.now();
            if crate::ui::shell::page::wheel_popup(state.dialogs.gui_mut(), lines, x, y, now) {
                state.dialogs.gui_mut().drain_events();
                if matches!(screen, ScreenPage::Wol) {
                    state.frontend.chrome.status_line_mut().repaint();
                }
                return;
            }
        }
        match screen {
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            ScreenPage::MainMenu => {
                crate::app::updater::notes::wheel(
                    &state.renderer.gpu,
                    &state.frontend.main_menu,
                    &mut state.dialogs,
                    lines,
                );
            }
            ScreenPage::NetworkSetup if !chooser_open => {
                crate::app::online_driver::setup::wheel(state, lines);
            }
            // The room's Choose Map: its lists take the wheel too.
            ScreenPage::NetworkSetup => {
                crate::app::shell_skirmish::handle_choose_map_wheel(
                    &state.renderer,
                    &state.frontend.chrome,
                    &mut state.frontend.skirmish_shell_state,
                    &mut state.dialogs,
                    state.match_state.input.cursor_px(),
                    lines,
                );
            }
            // A mission catalog's list. gamemd's list has no wheel case
            // (`0x00618D40`), so Ares's list does not scroll.
            ScreenPage::Campaign if state.process_assets.client_campaigns().is_some() => {
                super::shell_campaign::campaign_catalog_wheel(&mut state.dialogs, lines)
            }
            ScreenPage::Mods => super::shell_mods::handle_mods_wheel(
                &state.renderer.gpu,
                &state.frontend.mods,
                &mut state.dialogs,
                &state.shell_layout,
                lines,
            ),
            ScreenPage::PlayProfiles => super::shell_play_profiles::handle_play_profiles_wheel(
                &state.renderer.gpu,
                &state.frontend.play_profiles,
                &mut state.dialogs,
                &state.shell_layout,
                lines,
            ),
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
            ScreenPage::MovieList => super::shell_movies_credits::handle_movie_list_wheel(
                &state.renderer.gpu,
                &state.movies,
                &mut state.dialogs,
                state.settings.wide_main_menu(),
                lines,
            ),
            ScreenPage::Replays => super::shell_movies_credits::handle_replays_wheel(
                &state.renderer,
                &state.shell_layout,
                &state.frontend.replays,
                &mut state.dialogs,
                lines,
            ),
            ScreenPage::LauncherOptions => {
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
            ScreenPage::Skirmish => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                if super::shell_skirmish::handle_skirmish_shell_mouse_wheel(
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
            ScreenPage::InGameShell(_)
                if state
                    .match_state.menus.options_page()
                    .is_some_and(|page| page.dialog.shell_list_open()) =>
            {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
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
            ScreenPage::InGameShell(_) | ScreenPage::Battlefield
                if !state.match_state.paused()
                    && !state.match_state.is_input_locked() =>
            {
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
                // Optional player setting: over the battlefield the wheel
                // zooms the camera continuously (in toward the cursor, out
                // around the viewport centre). Over the sidebar and the bottom
                // strip it keeps gamemd's native SidebarUp/SidebarDown routing.
                if state.settings.mouse_wheel_zoom()
                    && crate::app::input::camera::cursor_over_battlefield(
                        &state.platform,
                        &state.renderer,
                        state.frontend.chrome.screen(),
                        &state.match_state.input,
                        state.match_state.match_presentation.sidebar_layout_spec(),
                        &state.settings,
                    )
                {
                    crate::app::input::camera::wheel_zoom(
                        &state.platform,
                        &state.renderer,
                        state.frontend.chrome.screen(),
                        state.match_state.camera_mut(),
                        &state.settings,
                        wheel.zoom_lines,
                    );
                } else if let Some(action) =
                    crate::app::presentation::sidebar_actions::wheel_notch(lines)
                {
                    let frontend_view = state
                        .frontend
                        .presentation_view(state.match_state.session_mode());
                    if !crate::app::presentation::sidebar_actions::sidebar_cameo_wheel(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        frontend_view,
                        &mut state.match_state.presentation_mut(),
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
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
            _ => {}
        }
    }

    /// The timers of the page the shell route shows; the next wake.
    fn poll_route_page(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        frontend: &mut FrontendState,
        movies: &MoviesPage,
        dialogs: &mut DialogController,
        shell_layout: &ShellLayout,
        process_assets: &ProcessAssets,
        saved_games: &mut SavedGamesPage,
        sfx_player: &mut Option<SfxPlayer>,
    ) -> Option<Instant> {
        match crate::app::input::precedence::route_page(frontend, saved_games, movies) {
            ScreenPage::MovieList
            | ScreenPage::Mods
            | ScreenPage::PlayProfiles
            | ScreenPage::Replays => {
                super::shell_movies_credits::poll_family_list(window, dialogs)
            }
            // A mission catalog's or Ares's list, which shows no emblem.
            ScreenPage::Campaign
                if process_assets.client_campaigns().is_some()
                    || (frontend.campaign_shell.state()).is_some_and(|c| c.menu().list().is_some()) =>
            {
                super::shell_movies_credits::poll_family_list(window, dialogs)
            }
            ScreenPage::Campaign => {
                let slide_running =
                    crate::app::frontend::shell_transition::shell_slide_running(
                        &frontend.chrome,
                        &frontend.shell_exit,
                    );
                super::shell_campaign::poll_campaign(
                    &mut frontend.campaign_shell,
                    slide_running,
                    process_assets,
                    sfx_player,
                )
            }
            ScreenPage::LoadSavedGame => {
                super::shell_load_saved_game::update_load_saved_game_scroll(
                    renderer,
                    saved_games,
                    shell_layout,
                );
                None
            }
            _ => None,
        }
    }

    fn campaign_score_animation_deadline(
        shell_art: &ShellArt,
        frontend: &FrontendState,
    ) -> Option<Instant> {
        if super::shell_main_menu::campaign_score_shell_active(
            shell_art,
            &frontend.chrome,
            &frontend.scores,
        ) {
            frontend
                .scores.campaign_score_page()
                .and_then(|page| page.next_emblem_animation_tick())
        } else {
            None
        }
    }
}

/// winit 0.30 hides the menu bar and Dock just before a borderless game enters
/// full screen and does not undo it on leaving, so a windowed game would keep
/// them hidden while it is in front. Restore them once the window is out; the
/// FullScreen option is still set while the exit animation runs.
#[cfg(target_os = "macos")]
fn show_menu_bar_and_dock_after_full_screen() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationPresentationOptions as Options};

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let options = app.presentationOptions();
    if options.intersects(Options::HideDock | Options::HideMenuBar)
        && !options.contains(Options::FullScreen)
    {
        app.setPresentationOptions(Options::Default);
    }
}

impl App {
    fn accept_initialization_step(
        &mut self,
        event_loop: &ActiveEventLoop,
        result: anyhow::Result<super::initialize::InitializationStep>,
    ) {
        match result {
            Ok(super::initialize::InitializationStep::Pending(job)) => {
                self.pending_initialization = Some(job);
                event_loop.set_control_flow(ControlFlow::Poll);
            }
            Ok(super::initialize::InitializationStep::Ready(state, events)) => {
                let mut state = *state;
                self.canonical_dummy_guard = Some(
                    state
                        .process_assets
                        .shared_cell_dummy
                        .guard_canonical_writes(),
                );
                // Startup built every renderer and its shaders on this device:
                // its API works here, and a loss from now on is play's
                // (`persistence::startup_backend`).
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                crate::app::persistence::startup_backend::start_finished();
                // Resizes may have arrived while startup owned the renderer.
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
                // A hidden replay-video run begins the same loading request
                // from its session: the visible handoff must not install a
                // second playback cursor or a screenshot capture.
                #[cfg(feature = "video")]
                let video_handled = self
                    .replay_request
                    .as_ref()
                    .is_some_and(|request| request.video.is_some());
                #[cfg(not(feature = "video"))]
                let video_handled = false;
                if let Some(request) = self.replay_request.take()
                    && !video_handled
                {
                    let loading = request.replay.standalone_startup().and_then(|startup| {
                        crate::app::loading::pump::LoadingRequest::replay(
                            startup,
                            request.map_beside.as_deref(),
                        )
                    });
                    match loading {
                        Ok(loading) => {
                            state.match_state.match_diagnostics.begin_playback(
                                request.replay,
                                request.capture_output,
                                request.replay_sha256,
                            );
                            crate::app::loading::pump::begin_loading(&mut state, loading);
                        }
                        Err(error) => log::error!("The diagnostic replay cannot start: {error:#}"),
                    }
                }
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                let mut browser_spawn_failure = None;
                if let Some(request) = self.spawn_request.take()
                    && let Err(error) = Self::start_spawn_session(&mut state, request)
                {
                    let rules_mismatch = error
                        .downcast_ref::<crate::app::frontend::spawn_ini::RulesMismatch>()
                        .and_then(|mismatch| mismatch.parts.clone());
                    let error = format!("Spawn startup failed: {error:#}");
                    log::error!("{error}");
                    // docs/en/spawn.md: the page keeps its engine and may start
                    // another launch; the report follows the Ready status.
                    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                    {
                        crate::web::status(&error);
                        if let Some(parts) = rules_mismatch {
                            state.external_launch.refuse_rules(parts);
                        }
                        browser_spawn_failure = Some(error);
                    }
                    #[cfg(not(all(
                        feature = "wasm",
                        target_arch = "wasm32",
                        target_os = "unknown"
                    )))]
                    {
                        self.startup_failure = Some(error);
                        self.spawn_rules_mismatch = rules_mismatch;
                        event_loop.exit();
                        return;
                    }
                }
                if let Some(session) = self.shell_capture.as_mut() {
                    session.prepare_state(
                        &mut crate::app::shell_capture_driver::EntryShellCaptureHost(&mut state),
                    );
                }
                if let Some(session) = self.hidden_run.as_mut()
                    && let Err(err) = session.prepare_state(&mut state)
                {
                    log::error!("The {} could not start: {err:#}", session.name());
                    session.fail(format!("{} preparation failed: {err:#}", session.name()));
                    event_loop.exit();
                    return;
                }
                // A player's run checks for updates from here, before the
                // shell's first frame, so the main menu waits for the check
                // (`updater::launch`); captures and hidden runs never check.
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                if self.shell_capture.is_none() && self.hidden_run.is_none() {
                    crate::app::updater::launch(
                        &mut state.frontend.updater,
                        state.external_launch.is_external(),
                    );
                }
                // Clip the cursor to the window on first launch (
                // default). A focus regain re-applies it if the OS dropped it.
                let window_id = state.platform.window.id();
                self.state = Some(state);
                for event in events {
                    self.window_event(event_loop, window_id, event);
                }
                if let Some(state) = self.state.as_mut() {
                    state.platform.apply_cursor_confinement();
                }
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                crate::web::status(
                    &self
                        .state
                        .as_ref()
                        .and_then(|state| state.frontend.main_menu.shell_error().map(str::to_owned))
                        .unwrap_or_else(|| crate::i18n::tr("VERA:EngineReady")),
                );
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                if let (Some(error), Some(state)) = (browser_spawn_failure, self.state.as_mut()) {
                    Self::finish_browser_external_launch(state, Some(&error));
                }
                log::info!("Initialization complete");
            }
            Err(err) => {
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                {
                    // The lifecycle event keeps its English for the host; the
                    // page's status line is the player's.
                    crate::web::request_exit(Some(&format!("Startup failed: {err:#}")));
                    crate::web::status(&crate::i18n::tr_fill(
                        "VERA:StartupFailed",
                        &[("error", &format!("{err:#}"))],
                    ));
                }
                log::error!("Failed to initialize: {:#}", err);
                if self.spawn_request.is_some() || self.replay_request.is_some() {
                    self.startup_failure = Some(format!("Spawn initialization failed: {err:#}"));
                } else if cfg!(not(all(target_arch = "wasm32", target_os = "unknown")))
                    && self.shell_capture.is_none()
                    && self.hidden_run.is_none()
                {
                    // A player's launch: say why before the process exits with
                    // a failure status (`finish_run`). The browser page
                    // reports it above.
                    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                    crate::app::system_dialog::report_startup_failure(&err);
                    self.startup_failure = Some(format!("Startup failed: {err:#}"));
                }
                if let Some(session) = self.shell_capture.as_mut() {
                    session.fail(format!("shell capture initialization failed: {err:#}"));
                }
                if let Some(session) = self.hidden_run.as_mut() {
                    session.fail(format!("{} initialization failed: {err:#}", session.name()));
                }
                event_loop.exit();
            }
        }
    }

    /// Close the game as a closed window does: finish what the shell has
    /// open, then exit, or first leave the network (`begin_network_goodbye`).
    pub(super) fn close_game(state: &mut AppState, event_loop: &ActiveEventLoop) {
        Self::prepare_shell_terminal_exit(state);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if Self::begin_network_goodbye(state) {
            return;
        }
        event_loop.exit();
    }
}

/// Android: turns the activity's queued pointing-device events into window events.
#[cfg(target_os = "android")]
fn pump_android_pointer(app: &mut App, event_loop: &ActiveEventLoop) {
    let window_id = app
        .state
        .as_ref()
        .map(|state| state.platform.window.id())
        .or_else(|| {
            app.pending_initialization
                .as_ref()
                .map(|job| job.window_id())
        });
    let Some(window_id) = window_id else { return };
    // The activity hands every BACK press here (`VeraActivity.nativeBackPressed`)
    // and this pump routes it (`App::android_back`). The in-match flag tells the
    // activity when to keep the edge gestures and a pointer's BACK off the
    // match; a press left over when the match ends is dropped.
    crate::app::input::android_back::set_in_match(
        app.state
            .as_ref()
            .is_some_and(|state| *state.frontend.chrome.screen() == GameScreen::InGame),
    );
    if crate::app::input::android_back::take()
        && let Some(state) = app.state.as_mut()
    {
        App::android_back(state, event_loop);
        state.platform.window.request_redraw();
    }
    let mut translated = Vec::new();
    for event in crate::app::input::android_mouse::take() {
        let in_game = app.state.as_ref().is_some_and(|state| {
            *state.frontend.chrome.screen() == GameScreen::InGame && !state.match_state.paused()
        });
        app.android_pointer
            .translate(event, in_game, &mut translated);
        for event in translated.drain(..) {
            app.window_event(event_loop, window_id, event);
        }
    }
}

impl ApplicationHandler for App {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, _cause: winit::event::StartCause) {
        if let Some(job) = self.pending_initialization.as_mut() {
            job.admit_event_loop_turn();
        }
        // Android: the activity consumes hardware mouse and touchpad events,
        // which winit's Android backend would otherwise drop or read as touches.
        // They arrive before this loop turn's redraw, so the engine's pointer is
        // not a frame behind the system one.
        #[cfg(target_os = "android")]
        pump_android_pointer(self, _event_loop);
    }

    /// The activity's pointer and BACK wakes. `new_events` does not run for a
    /// user event, and an idle shell draws no frame of its own, so the pump must
    /// run here or a BACK press waits for unrelated input.
    #[cfg(target_os = "android")]
    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        pump_android_pointer(self, event_loop);
        if let Some(state) = self.state.as_ref() {
            state.platform.window.request_redraw();
        }
    }

    #[cfg(not(target_os = "android"))]
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, (): ()) {}

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.pending_initialization.is_some() {
            return;
        }
        if self.state.is_some() {
            #[cfg(target_os = "android")]
            {
                let state = self.state.as_mut().expect("checked initialized app");
                if let Err(error) = state.renderer.gpu.restore_surface() {
                    log::error!("Could not rebuild the surface: {error:#}");
                    event_loop.exit();
                    return;
                }
                // This owner resizes depth and offscreen targets as well, even
                // when Android changed dimensions without a resize event.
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
                state.platform.window.request_redraw();
            }
            return;
        }
        // Asked once AppKit has launched and activated the app; macOS keeps a
        // chooser from any other process behind the app the player was using.
        let game_folder_setup = std::mem::take(&mut self.ask_for_game_folder);
        if game_folder_setup && !super::app_bundle::ensure_game_folder() {
            log::info!("No game folder chosen; exiting");
            event_loop.exit();
            return;
        }
        log::info!("Application resumed — creating window and GPU context");
        let capture_dimensions = match (self.shell_capture.as_ref(), self.hidden_run.as_ref()) {
            (Some(session), None) => Some((session.request().width(), session.request().height())),
            (None, Some(session)) => Some(session.size()),
            (None, None) => None,
            (Some(_), Some(_)) => {
                log::error!("Shell capture and hidden runs are mutually exclusive");
                event_loop.exit();
                return;
            }
        };
        let result = Self::initialize(
            super::initialize::WindowHost::Loop(event_loop),
            capture_dimensions,
            self.startup_options,
            self.spawn_request.is_some() || self.replay_request.is_some(),
            self.replay_request
                .as_ref()
                .map(|request| request.retail_dir.as_path()),
            self.spawn_request.is_some() && Self::spawn_hidden_window_requested(),
            self.mod_switch.as_ref(),
            self.spawn_request
                .as_ref()
                .and_then(|request| request.ares_setting)
                .or_else(|| {
                    self.hidden_run
                        .as_ref()
                        .and_then(super::hidden_run::HiddenRun::ares_setting)
                }),
            self.spawn_request
                .as_ref()
                .and_then(|request| request.phobos_setting)
                .or_else(|| {
                    self.hidden_run
                        .as_ref()
                        .and_then(super::hidden_run::HiddenRun::phobos_setting)
                }),
            self.spawn_request
                .as_ref()
                .and_then(crate::app::frontend::spawn_ini::SpawnRequest::room_ra2_mode),
            game_folder_setup
                .then(super::app_bundle::own_game_folder)
                .flatten(),
        );
        let result = if capture_dimensions.is_some() {
            result.and_then(super::initialize::InitializationStep::finish_synchronously)
        } else {
            result
        };
        self.accept_initialization_step(event_loop, result);
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "android")]
        {
            // winit requires every native render surface to be dropped before
            // this callback returns. A startup continuation owns its GPU in a
            // closure, so drop it too and restart initialization on resume.
            // https://docs.rs/winit/0.30.13/winit/application/trait.ApplicationHandler.html#method.suspended
            self.android_pointer = Default::default();
            let _ = crate::app::input::android_mouse::take();
            self.pending_initialization = None;
            if let Some(state) = self.state.as_mut() {
                state.renderer.gpu.suspend_surface();
            }
            _event_loop.set_control_flow(ControlFlow::Wait);
        }
        log::info!("Application suspended");
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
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
                (WindowEvent::CursorMoved { device_id, position }, Some(state))
                    if rewrite_browser_cursor =>
                {
                    WindowEvent::CursorMoved {
                        device_id,
                        position: state.platform.browser_cursor_position(position),
                    }
                }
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
                classic_touch::route(&mut state.match_state, battlefield)
            });
        #[cfg(target_os = "android")]
        if route_classic
            && matches!(event, WindowEvent::RedrawRequested)
            && let Some(state) = self.state.as_mut()
            && let Some(cursor) = (classic_touch::Surface {
                platform: &state.platform,
                renderer: &state.renderer,
                settings: &state.settings,
            })
            .poll_aim(&mut state.match_state)
        {
            self.dispatching_touch = true;
            self.window_event(event_loop, _id, cursor);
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
            return;
        }

        // Touchscreens have no OS cursor, so each contact is re-issued as the
        // mouse events its gesture means; `input::touch` owns that mapping and
        // carries the per-platform gate. Capture sessions stay input-sealed:
        // a raw touch falls through and counts as a violation below.
        #[cfg(not(any(target_os = "linux", target_os = "horizon")))]
        {
            if !shell_capture_active
                && !hidden_run_active
                && let WindowEvent::Touch(touch) = &event
            {
                let Some(state) = self.state.as_mut() else {
                    return;
                };
                if state.persistence.pending_load.is_some() {
                    return;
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
                    return;
                }
                let in_game = *state.frontend.chrome.screen() == GameScreen::InGame;
                let scale = state.platform.window.scale_factor();
                #[cfg(target_os = "android")]
                if route_classic {
                    let now = Instant::now();
                    let mut pending = None;
                    while let Some(state) = self.state.as_mut() {
                        let surface = classic_touch::Surface {
                            platform: &state.platform,
                            renderer: &state.renderer,
                            settings: &state.settings,
                        };
                        let classic_touch::Delivery::Mouse {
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
                            self.window_event(event_loop, _id, event);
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
                    return;
                }
                #[cfg(any(
                    target_os = "android",
                    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
                ))]
                if matches!(touch.phase, winit::event::TouchPhase::Started) {
                    let hud = crate::app::mobile_hud::gestures(
                        state.frontend.chrome.screen(),
                        state.match_state.menus.is_open(),
                    );
                    state.match_state.input.touch_mapper_mut().set_touch_hud(hud);
                }
                let output = state.match_state.input.touch_mapper_mut().translate(
                    touch,
                    Instant::now(),
                    in_game,
                    scale,
                );
                // The pointer is the finger's until a real mouse moves again.
                state.match_state.input.set_cursor_from_touch(true);
                #[cfg(target_os = "android")]
                {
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
                    if in_game && right && inside {
                        crate::app::input_driver::chat_open_touch_edit(state);
                        return;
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
                        return;
                    }
                }
                // The browser touch HUD aims a building or a superweapon
                // with taps and fires from its own button.
                #[cfg(any(
                    target_os = "android",
                    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
                ))]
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
                #[cfg(any(
                    target_os = "android",
                    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
                ))]
                let (held, tapped) = (output.held, output.tapped);
                self.dispatching_touch = true;
                for event in output.events.into_iter().flatten() {
                    self.window_event(event_loop, _id, event);
                }
                // The touch HUD's long press shows what is under the finger
                // or draws the select box; its taps pair into double taps.
                #[cfg(any(
                    target_os = "android",
                    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
                ))]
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
                                self.window_event(event_loop, _id, event);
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
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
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
                self.dispatching_touch = false;
                return;
            }
        }

        let Some(state) = &mut self.state else { return };
        use crate::app::loading::pump::CampaignButton;
        let consumed = match &event {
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
                button, state: edge, ..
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
            return;
        }
        crate::app::state::sync_cursor_space(
            &state.renderer,
            state.frontend.chrome.screen(),
            &mut state.match_state.input,
        );
        // Playback has presentation-only input. Exit is local and never
        // schedules EventClass EXIT or changes the recorded simulation. A
        // watcher's is presentation-only too: it gives no orders, Tab follows
        // the next player, Escape leaves the match and its mouse moves the
        // view. Any open modal or in-game menu bypasses this branch so
        // `route_input` handles dialogs and pause/options menus normally.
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
        let modal_or_menu_open = state.match_state.menus.is_open()
            || state.match_state.network_wait.dialog_open()
            || crate::app::match_runtime::network_failure::pending(
                state.frontend.chrome.screen(),
                state.match_state.control.frame_stopped(),
                &state.match_state.sim_runtime,
            )
            || Self::house_outcome_wait_pending(&state.match_state.sim_runtime)
            || state.frontend.main_menu.keyboard_dialog().is_some();
        if (replay || watching) && !modal_or_menu_open {
            match &event {
                WindowEvent::CloseRequested if replay && !state.frontend.replays.playing() => {
                    event_loop.exit();
                    return;
                }
                WindowEvent::KeyboardInput { event, .. } => {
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
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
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
                        if in_game && pressed && !event.repeat {
                            let unmodified = event.key_without_modifiers();
                            let logical = crate::app::input::hotkeys::binding_logical_key(
                                &event.logical_key,
                                &unmodified,
                                event.location,
                            );
                            let resolution = state
                                .match_state
                                .input
                                .hotkey_bindings()
                                .resolve_event(
                                    logical,
                                    event.location,
                                    state.platform.modifiers.live(),
                                );
                            if let Some(command) =
                                crate::app::in_game_dispatch::hotkeys::viewer_presentation_command(
                                    resolution,
                                )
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
                        let plain_key = !pressed || state.platform.modifiers.live().is_empty();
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
                                Self::return_to_replays(state);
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
                            KeyCode::ArrowLeft
                                | KeyCode::ArrowRight
                                | KeyCode::ArrowUp
                                | KeyCode::ArrowDown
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
                    return;
                }
                WindowEvent::CursorMoved { position, .. } => {
                    crate::app::state::set_cursor_from_window(
                        &state.platform,
                        &state.renderer,
                        state.frontend.chrome.screen(),
                        &mut state.match_state.input,
                        position.x as f32,
                        position.y as f32,
                    );
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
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
                    return;
                }
                // Client module nodes take a viewer's buttons first, then the
                // observer's sidebar scroll arrows, camera and minimap controls.
                WindowEvent::MouseInput {
                    state: button_state,
                    button,
                    ..
                } => {
                    crate::app::input::tooltips::on_button_event(
                        &state.diag,
                        &mut state.match_state.presentation_mut(),
                    );
                    if observer_mouse && button_state.is_pressed() {
                        state
                            .platform
                            .relock_cursor_on_click(state.settings.lock_cursor());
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
                        *button,
                        button_state.is_pressed(),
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
                            *button,
                            button_state.is_pressed(),
                        ) == crate::app::input::chrome_input::ChromeRoute::Consumed
                        {
                            return;
                        }
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
                        crate::app::input_driver::watching_mouse(
                            &state.platform,
                            &mut state.renderer,
                            &state.frontend,
                            &mut state.match_state,
                            rules_source,
                            &state.shell_rules,
                            &state.settings,
                            *button,
                            button_state.is_pressed(),
                        );
                    }
                    return;
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    let wheel =
                        WheelScroll::from_delta(*delta, state.platform.window.scale_factor());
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
                _ => return,
            }
        }

        // winit 0.30.12's X11 Ime::create_context(window, false) sends an
        // Ime::Disabled lifecycle notification even for an unmapped window.
        // It carries no input. Recognize it at the shared capture entry;
        // the guards below still own every keyboard/pointer/IME input event.
        // https://github.com/rust-windowing/winit/blob/v0.30.12/src/platform_impl/linux/x11/ime/mod.rs
        #[cfg(target_os = "linux")]
        if (shell_capture_active || hidden_run_active)
            && state.platform.window.is_visible() == Some(false)
            && !state.platform.window.has_focus()
            && matches!(&event, WindowEvent::Ime(winit::event::Ime::Disabled))
        {
            return;
        }

        // A hidden run is driven entirely from `about_to_wait`. Input would
        // contaminate a capture's no-input production oracle or move a map
        // picture's camera, so none is ever dispatched.
        if hidden_run_active {
            let session = self.hidden_run.as_mut().expect("hidden run exists");
            match event {
                WindowEvent::CloseRequested => {
                    session.close_requested();
                    event_loop.exit();
                }
                WindowEvent::Resized(size) => {
                    if session.accepts_size(size) {
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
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
                    } else {
                        event_loop.exit();
                    }
                }
                WindowEvent::Focused(true) => {
                    if session.reject_focus() {
                        event_loop.exit();
                    }
                }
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
                | WindowEvent::DroppedFile(_)
                | WindowEvent::HoveredFile(_)
                | WindowEvent::HoveredFileCancelled => {
                    if session.reject_input("window") {
                        event_loop.exit();
                    }
                }
                _ => {}
            }
            return;
        }

        // A hidden Windows HWND is not guaranteed to receive WM_PAINT, so
        // capture frames are pumped from `about_to_wait`, never window input.
        if shell_capture_active {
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
                    if size != expected {
                        session.fail(format!(
                            "shell-capture surface resized to {}x{}, expected {}x{}",
                            size.width, size.height, expected.width, expected.height
                        ));
                        event_loop.exit();
                    } else {
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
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
                }
                WindowEvent::Focused(true) => {
                    session.fail("shell-capture window unexpectedly received focus");
                    event_loop.exit();
                }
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
                | WindowEvent::DroppedFile(_)
                | WindowEvent::HoveredFile(_)
                | WindowEvent::HoveredFileCancelled => {
                    session.fail("shell-capture received unexpected window input");
                    event_loop.exit();
                }
                _ => {}
            }
            return;
        }

        // Physical input survives consumed shell, movie and tactical messages.
        // Native54F5C0->53EC90 polls the current buttons after such gates lift.
        if let WindowEvent::MouseInput {
            state: edge,
            button,
            ..
        } = &event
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
            && matches!(
                &event,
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
        {
            return;
        }

        // A pause's end resyncs the held keys and gameplay modifiers; every
        // event passes here, so the frame after the pause sees it.
        let paused = state.match_state.paused();
        let key_edge = match &event {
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
        if let WindowEvent::KeyboardInput { event, .. } = &event {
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
            match &event {
                WindowEvent::CloseRequested => state.persistence.pending_load = None,
                WindowEvent::KeyboardInput { event, .. } if !event.state.is_pressed() => {}
                WindowEvent::RedrawRequested
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(_)
                | WindowEvent::Occluded(_)
                | WindowEvent::CursorEntered { .. }
                | WindowEvent::CursorLeft { .. } => {}
                _ => return,
            }
        }
        if Self::handle_status_screen_event(state, &event, event_loop) {
            return;
        }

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
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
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
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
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
            WindowEvent::Focused(active) => {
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
                    super::shell_mods::refresh_mods_page(
                        state.config.game_config(),
                        route_page == ScreenPage::Mods,
                        &mut state.frontend.mods,
                        &mut state.dialogs,
                    );
                    super::shell_play_profiles::refresh_play_profiles_page(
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
                    super::shell_mod_import::pointer_button(
                        &state.renderer,
                        &mut state.frontend.main_menu,
                        &mut state.dialogs,
                        false,
                    );
                    if let Some(browser) = state
                        .frontend
                        .skirmish_shell_state
                        .saved_seed_browser_mut()
                    {
                        browser.reset_interaction();
                    }
                    if let Some(browser) =
                        state.frontend.skirmish_shell_state.setups_browser_mut()
                    {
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
                    super::shell_campaign::release_campaign_slider(&mut state.dialogs);
                }
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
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
            WindowEvent::CursorEntered { .. } => {
                state.match_state.input.reset_window_cursor_motion();
                // The pointer is back over the drawable region: mouse.shp owns it
                // again and the OS arrow goes. Redraw so the cursor decision and the
                // clip both follow the edge.
                state.platform.pointer.enter_client();
                state.platform.window.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {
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
            WindowEvent::ModifiersChanged(_) => {
                // Deliberately not a modifier source: winit re-derives this
                // event from each mouse event's flags, which drop a held
                // Control on macOS (see `HeldModifierKeys`). The key edges
                // recorded before screen-specific dispatch own this state.
            }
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
                        &mut state.platform,
                        &state.renderer,
                        &state.shell_art,
                        &state.frontend,
                        &state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.movie_player,
                        &state.movies,
                        &state.match_state,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.settings,
                        &state.saved_games,
                        &state.strings,
                        &state.exit,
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
            WindowEvent::DroppedFile(path) => super::shell_mod_import::mod_import_drop(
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
            #[cfg(target_os = "horizon")]
            WindowEvent::Touch(touch) if touch.phase == winit::event::TouchPhase::Ended => {
                // The Horizon backend promotes a two-finger midpoint drag to
                // the window's camera channel. Do not leave a synthetic
                // single-touch left drag latched when the gesture ends.
                state.match_state.input.cancel_tactical_drag();
            }
            WindowEvent::RedrawRequested => {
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
            _ => {}
        }
    }

    /// The mouse's motion while the page holds the pointer (the Lock Cursor
    /// option in the browser) moves the game's cursor as a pointer move would.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn device_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        device_id: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        let winit::event::DeviceEvent::MouseMotion { delta } = event else {
            return;
        };
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let Some(position) = state.platform.move_locked_cursor(delta) else {
            return;
        };
        let window_id = state.platform.window.id();
        self.replaying_cursor_moved = true;
        self.window_event(
            event_loop,
            window_id,
            WindowEvent::CursorMoved {
                device_id,
                position,
            },
        );
        self.replaying_cursor_moved = false;
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        // `resumed` and `about_to_wait` may share the first event-loop turn.
        // A newly created continuation must wait for new_events, otherwise
        // its work is joined to the preceding slice without servicing input.
        if self
            .pending_initialization
            .as_ref()
            .is_some_and(|job| !job.may_resume())
        {
            event_loop.set_control_flow(ControlFlow::Poll);
            return;
        }
        if let Some(job) = self.pending_initialization.take() {
            self.accept_initialization_step(event_loop, job.advance());
            // One completed startup slice per event-loop pass, including the
            // final admission. Ordinary input starts only with the full state.
            return;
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
        #[cfg(target_os = "linux")]
        if let Some(state) = self.state.as_mut()
            && state.platform.focus.take_due_x11_focus_recheck()
        {
            // Use the normal focus handler, including deferral behind a tick.
            let window = state.platform.window.id();
            self.window_event(event_loop, window, WindowEvent::Focused(false));
        }
        if tick_back
            && let Some(state) = self.state.as_mut()
            && !state.platform.focus.window_hidden()
        {
            let pass = Self::service_match_runtime(state, event_loop, true, true, false);
            if pass.quit_requested {
                return;
            }
            // Its frames count toward the online picture's limit, as the
            // render pass's own do (`defer_online_render`).
            state
                .platform
                .frame_pacer
                .count_frames_without_present(pass.completed_frames);
        }
        let shell_scroll_wake = if let Some(state) = self.state.as_mut() {
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            if Self::poll_browser_exit(state, event_loop) {
                return;
            }
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            Self::recover_graphics(state, event_loop);
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            if Self::poll_network_goodbye(state, event_loop)
                || Self::close_after_graphics_loss(state, event_loop)
            {
                return;
            }
            Self::follow_window_full_screen(
                &mut state.platform,
                &state.config,
                &mut state.frontend,
                &mut state.match_state.menus,
                &mut state.settings,
            );
            #[cfg(target_os = "horizon")]
            Self::apply_horizon_touch_pan(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &mut state.match_state,
                &state.settings,
                &state.exit,
            );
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
            super::shell_saved_seeds::update_saved_seed_browser_scroll(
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
            super::shell_skirmish_setups::update_skirmish_setups_scroll(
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
            type Poll = fn(&mut AppState) -> Option<Instant>;
            let polls: &[Poll] = &[
                #[cfg(target_os = "linux")]
                |state| state.platform.focus.x11_focus_recheck(),
                |state| {
                    crate::app::input::keyboard::poll_scroll_repeat(
                        &state.platform.window,
                        state.frontend.main_menu.keyboard_dialog_slot_mut(),
                    )
                },
                |state| {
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
                crate::app::online_driver::lan::poll,
                crate::app::shell_wol_driver::poll,
                |state| {
                    let route = state.frontend.chrome.shell_route();
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            route,
                            state.frontend.chrome.screen(),
                        ),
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
                },
                crate::app::online_driver::setup::poll,
                |state| {
                    use crate::app::input::coop_score;
                    coop_score::active(&state.frontend.chrome, &state.frontend.scores)
                        .then(|| coop_score::poll(&state.platform.window, &mut state.dialogs))
                        .flatten()
                },
                |state| {
                    crate::app::input::sound::poll_scroll_repeat(
                        &state.platform.window,
                        &mut state.match_state.menus,
                    )
                },
                |state| {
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
                    )
                },
                |state| {
                    super::shell_mods::poll_mod_files(
                        &state.platform.window,
                        &state.renderer,
                        &mut state.shell_art,
                        &mut state.frontend.main_menu,
                        &mut state.frontend.mods,
                        &mut state.dialogs,
                        &state.process_assets,
                        &state.strings,
                        &state.settings,
                    )
                },
                #[cfg(any(
                    windows,
                    target_os = "macos",
                    target_os = "linux",
                    target_os = "android"
                ))]
                |state| {
                    let on_mods_page = crate::app::input::precedence::route_page(
                        &state.frontend,
                        &state.saved_games,
                        &state.movies,
                    ) == ScreenPage::Mods;
                    let (next, should_quit) = super::shell_mod_import::poll_mod_import(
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
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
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
                },
                |state| {
                    super::shell_skirmish::poll_choose_map_scroll(
                        &state.platform.window,
                        &state.renderer,
                        &state.frontend.chrome,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.dialogs,
                    )
                },
                |state| {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    let on_skirmish_screen = crate::app::input::precedence::input_layer(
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
                    ) == crate::app::input::precedence::InputLayer::Screen(
                        ScreenPage::Skirmish,
                    );
                    super::shell_skirmish::poll_skirmish_opponent_scroll(
                        &state.platform.window,
                        &mut state.frontend.skirmish_shell_state,
                        &mut state.dialogs,
                        on_skirmish_screen,
                    )
                },
                |state| {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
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
                |state| Self::campaign_score_animation_deadline(&state.shell_art, &state.frontend),
            ];
            // Captures and hidden runs replay sealed input: they never read
            // the library, the login page's counts or the map pictures, no
            // box tells them of a mod, and they never check for an update.
            let live_polls: &[Poll] = &[
                |state| {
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
                },
                |state| {
                    crate::app::shell_wol::login_info::poll(
                        state.frontend.wol.as_ref(),
                        &mut state.frontend.login_info,
                    )
                },
                |state| {
                    crate::app::shell_maps::poll_pictures(
                        &state.platform,
                        &mut state.shell_art,
                        state.frontend.chrome.screen(),
                        &mut state.maps,
                        &state.settings,
                    )
                },
                |state| {
                    if !state.frontend.mods.has_pending_poll() {
                        return None;
                    }
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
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
                },
                #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
                Self::poll_updater,
            ];
            let live = self.shell_capture.is_none() && self.hidden_run.is_none();
            polls
                .iter()
                .chain(if live { live_polls } else { &[] })
                .filter_map(|poll| poll(state))
                .min()
        } else {
            None
        };
        // Keep background services on their existing owners while Android has
        // no surface, without scheduling a render or an acquire-retry loop.
        #[cfg(target_os = "android")]
        if self
            .state
            .as_ref()
            .is_some_and(|state| !state.renderer.gpu.has_surface())
        {
            let state = self.state.as_mut().expect("checked initialized app");
            let wake = if Self::match_runs_while_hidden(
                &state.platform,
                &state.frontend,
                &state.movie_player,
                &state.match_state,
            ) {
                if Self::service_match_runtime(state, event_loop, true, true, false).quit_requested
                {
                    return;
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
                wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil)
            };
            event_loop.set_control_flow(flow);
            return;
        }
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
                return;
            }
            if let Some(deadline) =
                self.capture_render_wait_until(Instant::now(), shell_scroll_wake)
            {
                event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                return;
            }
        }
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
                    return;
                }
            };
            if capture_render_continues(&mut self.capture_render_not_before, outcome) {
                event_loop.set_control_flow(ControlFlow::Poll);
                return;
            }
            if !session.is_finished() {
                let deadline = session.next_wake_deadline();
                self.capture_render_not_before = Some(deadline);
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    shell_scroll_wake.map_or(deadline, |service| deadline.min(service)),
                ));
            }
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
                    return;
                }
            };
            if capture_render_continues(&mut self.capture_render_not_before, outcome) {
                event_loop.set_control_flow(ControlFlow::Poll);
                return;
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
        } else if let Some(state) = self.state.as_mut() {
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
            if Self::invisible_spawn_window(&state.platform, &state.external_launch) {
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
            } else if Self::online_start_runs_while_hidden(&state.platform, &state.match_state) {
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
            } else if state.platform.frame_pacer.render_deferred() {
                event_loop.set_control_flow(ControlFlow::Poll);
                state.platform.window.request_redraw();
            } else if state.platform.focus.window_hidden() {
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
                    if Self::service_match_runtime(state, event_loop, true, true, false)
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
                    // another window.
                    event_loop.set_control_flow(
                        shell_scroll_wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
                    );
                }
            } else if state.platform.redraw_gate.next_pass(Instant::now())
                == crate::app::match_runtime::redraw_gate::NextPass::Probe
            {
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
                let pass = (watcher_has_backlog
                    || state.platform.redraw_gate.probe_due(Instant::now()))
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
            } else {
                // A probe's wake must not outlive it: a past deadline would
                // spin this loop between refreshes.
                event_loop.set_control_flow(
                    shell_scroll_wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil),
                );
                state.platform.window.request_redraw();
            }
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(state) = self.state.as_mut() {
            let _ = crate::app::match_runtime::sim_tick_driver::flush_replay_log(state);
            state.maps.stop_pictures_for_exit();
            state
                .frontend
                .mods
                .left(state.frontend.main_menu.shell_error().is_some());
        }
        log::logger().flush();
        // A lost graphics device closed the game: say so once the replay is
        // written and the network left.
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if let Some(state) = self.state.as_mut()
            && let Some(lost) = state.device_loss.take_report()
        {
            Self::leave_screen(&mut state.platform, &mut state.audio);
            crate::app::system_dialog::report_graphics_lost(&lost);
        }
        // A confirmed quit (its cascade's Theme Stop(0), 0x0052E7EC, has run)
        // or a page unload tears down a running game.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        self.browser_exiting();
    }
}

#[cfg(all(test, tests_app))]
mod tests;
