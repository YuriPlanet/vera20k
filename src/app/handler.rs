//! Winit lifecycle and window-event routing for the app orchestrator.
//!
//! Event priority and consumption order are player-visible contracts; the
//! handler entry points are thin dispatchers over the event-family, screen
//! routing and `about_to_wait` step modules beside this file.

mod about_to_wait;
#[cfg(target_os = "android")]
mod classic_touch;
mod routing;
mod screen_keys;
mod screen_wheel;
mod window_events;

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
use crate::app::input::coop_score::CoopScoreInput;
use crate::app::input::multiplayer_setup::SetupInput;
use crate::app::maps::Maps;
use crate::app::online_driver::wol::WolCall;
use crate::app::online_driver::{lan, setup, wol};
use crate::app::shell_driver::CampaignPageInput;
use crate::app::shell_lan::LanInput;
use crate::app::shell_saved_games::SavedGameInput;
use crate::app::shell_wol::leaf::Pointer;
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
        let sidebar_layout_spec = match_state.match_presentation.sidebar_layout_spec().clone();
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
                .main_menu
                .shell_message_box()
                .is_some_and(|message_box| message_box.keeps_page())
        {
            return true;
        }
        let rules_source = state.frontend.chrome.rules_source();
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
        crate::app::dropship_screen::release_pointer(
            match_state.dropship_screen.as_mut(),
            match_state.sim_runtime.runtime(),
        );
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
        match_state
            .match_presentation
            .dialog_ui_mut()
            .gui_mut()
            .cancel_pointer();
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
        match screen {
            // Play_Movie reads and ignores mouse buttons; Show_Credits
            // queues them as ordinary Keyboard entries.
            ScreenPage::CreditsRoll if down.is_some() => state
                .movies
                .credits_input(crate::app::frontend::credits_roll::CreditsInput::Other),
            ScreenPage::LanLobby => {
                let input = match edge {
                    None => LanInput::Move,
                    Some((button, edge)) => LanInput::Button(button, edge.is_pressed()),
                };
                lan::route(state, input);
            }
            ScreenPage::NetworkSetup if choose_map => {
                if left {
                    Self::skirmish_pointer(state, down);
                }
            }
            ScreenPage::NetworkSetup => {
                let input = match edge {
                    None => SetupInput::Move,
                    Some((button, edge)) => SetupInput::Button(button, edge.is_pressed()),
                };
                setup::route(state, input);
            }
            ScreenPage::MovieList if left => Self::handle_movie_list_mouse(state, down),
            ScreenPage::Mods | ScreenPage::GetMods if left => Self::handle_mods_mouse(state, down),
            ScreenPage::PlayProfiles if left => {
                let rules = crate::app::shell_rules::active_rules(
                    state.frontend.chrome.rules_source(),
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
                    state.frontend.chrome.rules_source(),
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
            ScreenPage::Replays if left => {
                Self::replays(state, crate::app::shell_driver::ReplaysStep::Pointer(down))
            }
            ScreenPage::Campaign if left => {
                Self::campaign_page(state, CampaignPageInput::Pointer(down))
            }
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
                Self::saved_game_input(state, SavedGameInput::Results(results));
            }
            ScreenPage::Wol if left => {
                let pointer = match down {
                    None => Pointer::Move,
                    Some(true) => Pointer::Down,
                    Some(false) => Pointer::Up,
                };
                wol::route(state, WolCall::Pointer(pointer));
            }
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
            ScreenPage::CoopScore => crate::app::online_driver::coop_score_input(
                state,
                match edge {
                    None => CoopScoreInput::Move,
                    Some((button, edge)) => CoopScoreInput::Button(button, edge.is_pressed()),
                },
            ),
            ScreenPage::CampaignScore if left => Self::handle_campaign_score_mouse(state, down),
            ScreenPage::Score if left => Self::handle_score_shell_mouse(state, down),
            ScreenPage::Skirmish if left => Self::skirmish_pointer(state, down),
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
            ScreenPage::MainMenu if left => {
                Self::handle_family_page_mouse(state, FamilyPage::MainMenu, down)
            }
            ScreenPage::InGameShell(_) | ScreenPage::Battlefield => match edge {
                None => crate::app::input_driver::handle_cursor_moved_in_game(state),
                Some((button, edge)) => {
                    crate::app::input_driver::handle_mouse_input(state, button, edge)
                }
            },
            _ => {}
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
            .main_menu
            .keyboard_dialog()
            .is_some_and(|dialog| dialog.capture_focused());
        #[cfg(target_os = "horizon")]
        if frontend.main_menu.controller_dialog().is_some() {
            return false;
        }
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
        if state
            .frontend
            .skirmish_shell_state
            .setups_browser()
            .is_some()
        {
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
            super::shell_driver::play_shell_sounds(
                &state.frontend.chrome,
                &state.shell_rules,
                &state.match_state.sim_runtime,
                &state.process_assets,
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
            Self::random_map(
                state,
                crate::app::shell_driver::RandomMapStep::Leave(
                    super::shell_random_map::RandomMapLeave::Cancel,
                ),
            );
            return true;
        }
        if state
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .is_some()
        {
            Self::choose_map(
                state,
                crate::app::shell_driver::ChooseMapInput::Leave(
                    super::shell_skirmish::ChooseMapLeave::Cancel,
                ),
            );
            return true;
        }
        if state.frontend.main_menu.keyboard_dialog().is_some() {
            crate::app::menus_driver::keyboard_input(
                state,
                crate::app::input::keyboard::KeyboardInput::Cancel,
            );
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
                state.frontend.chrome.rules_source(),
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
                | ScreenPage::GetMods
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
            crate::app::online_driver::wol::route(
                state,
                crate::app::online_driver::wol::WolCall::StartAborted,
            );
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
            Self::replays(state, crate::app::shell_driver::ReplaysStep::Return);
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
                state.frontend.chrome.rules_source(),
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
        use crate::app::shell_driver::ShellExitThen;
        match screen {
            // The root keeps Exit's confirmation, as its button does.
            ScreenPage::MainMenu => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::MainMenu,
                ShellExitThen::MainMenuAction(
                    crate::ui::main_menu_shell::MainMenuShellAction::ExitGame,
                ),
            ),
            ScreenPage::SinglePlayer => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::SinglePlayer,
                ShellExitThen::SinglePlayerAction(
                    crate::ui::single_player_shell::SinglePlayerShellAction::MainMenu,
                ),
            ),
            ScreenPage::MoviesAndCredits => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::MoviesAndCredits,
                ShellExitThen::MoviesCreditsAction(
                    crate::ui::movies_credits_shell::MoviesCreditsAction::MainMenu,
                ),
            ),
            // The movie list's Back reopens Movies & Credits.
            ScreenPage::MovieList => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::MovieList,
                ShellExitThen::OpenMoviesCredits,
            ),
            ScreenPage::Replays => {
                Self::replays(state, crate::app::shell_driver::ReplaysStep::Close)
            }
            ScreenPage::Mods => {
                Self::leave_shell_dialog_then(state, ShellSlideKind::Mods, ShellExitThen::CloseMods)
            }
            ScreenPage::GetMods => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::GetMods,
                ShellExitThen::CloseGetMods,
            ),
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
                Self::campaign_page(state, CampaignPageInput::Key(vera20k_gui::Key::Escape))
            }
            ScreenPage::Campaign => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::Campaign,
                ShellExitThen::CampaignBack,
            ),
            ScreenPage::LoadSavedGame => {
                // The box takes BACK as its negative answer. A conversion's
                // name edit takes Escape; otherwise Back leaves the page.
                match state.saved_games.browser() {
                    Some(browser) if browser.prompt.is_some() => {
                        use crate::ui::shell::saved_file_input::BrowserInputResult;
                        Self::saved_game_input(
                            state,
                            SavedGameInput::Results(vec![BrowserInputResult::PromptAnswer(false)]),
                        );
                        state.platform.window.request_redraw();
                    }
                    Some(browser) if browser.is_naming_conversion() => {
                        Self::saved_game_input(
                            state,
                            SavedGameInput::Key {
                                code: Some(KeyCode::Escape),
                                text: None,
                            },
                        );
                    }
                    _ => Self::saved_game_input(state, SavedGameInput::Close),
                }
            }
            ScreenPage::Skirmish => Self::handle_skirmish_back(state),
            ScreenPage::NetworkSetup => crate::app::online_driver::setup::apply_action(
                state,
                crate::ui::multiplayer_setup::SetupAction::Back,
            ),
            // The lobby's Create box and notice take BACK first, as their
            // Cancel and OK do; otherwise it is the lobby's Back.
            ScreenPage::LanLobby => {
                lan::route(state, LanInput::Back);
            }
            ScreenPage::Wol => {
                // The lobby and its pages answer BACK as their own Back:
                // popups cancel, Options and Quick Match close, the chat view
                // returns to the games, the games leave to the welcome page.
                if !wol::route(state, WolCall::Back).taken {
                    let escape = WolCall::Key {
                        code: Some(KeyCode::Escape),
                        pressed: true,
                        text: None,
                    };
                    wol::route(state, escape);
                }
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
            ScreenPage::Score | ScreenPage::CampaignScore => Self::leave_shell_dialog_then(
                state,
                ShellSlideKind::Score,
                ShellExitThen::LeaveMissionResult,
            ),
            // The co-op result page's sidebar-bottom Quit is what BACK means
            // there: Continue readies the next round, which is a forward
            // action, not a back.
            ScreenPage::CoopScore => {
                crate::app::online_driver::coop_score_input(state, CoopScoreInput::Back)
            }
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
            Self::replays(state, crate::app::shell_driver::ReplaysStep::Return);
            return;
        }
        if Self::in_game_menu_owns_escape(&state.match_state.menus) {
            let rules_source = state.frontend.chrome.rules_source();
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
            | ScreenPage::GetMods
            | ScreenPage::PlayProfiles
            | ScreenPage::Replays => super::shell_movies_credits::poll_family_list(window, dialogs),
            // A mission catalog's or Ares's list, which shows no emblem.
            ScreenPage::Campaign
                if process_assets.client_campaigns().is_some()
                    || (frontend.campaign_shell.state())
                        .is_some_and(|c| c.menu().list().is_some()) =>
            {
                super::shell_movies_credits::poll_family_list(window, dialogs)
            }
            ScreenPage::Campaign => {
                let slide_running = crate::app::frontend::shell_transition::shell_slide_running(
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
                .scores
                .campaign_score_page()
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
    /// Whether a menu or dialog covers the match and takes its input.
    fn modal_or_menu_open(match_state: &MatchState, frontend: &FrontendState) -> bool {
        match_state.menus.is_open()
            || match_state.network_wait.dialog_open()
            || crate::app::match_runtime::network_failure::pending(
                frontend.chrome.screen(),
                match_state.control.frame_stopped(),
                &match_state.sim_runtime,
            )
            || Self::house_outcome_wait_pending(&match_state.sim_runtime)
            || frontend.main_menu.keyboard_dialog().is_some()
    }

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
            Ok(super::initialize::InitializationStep::Ready(state, events, deferred)) => {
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
                let rules_source = state.frontend.chrome.rules_source();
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
                    use crate::app::frontend::launch::WatchedFile;
                    use crate::app::loading::pump::LoadingRequest;

                    let diagnostics = &mut state.match_state.match_diagnostics;
                    let loading = match request.watched {
                        WatchedFile::Replay {
                            replay,
                            capture_output,
                            replay_sha256,
                            map_beside,
                        } => (replay.standalone_startup())
                            .and_then(|startup| {
                                LoadingRequest::replay(startup, map_beside.as_deref())
                            })
                            .inspect(|_| {
                                diagnostics.begin_playback(
                                    std::sync::Arc::clone(&replay),
                                    capture_output,
                                    replay_sha256,
                                );
                            }),
                        WatchedFile::Recording {
                            recorded,
                            from_list,
                        } => {
                            if from_list {
                                state.frontend.replays.begin_watch_in_own_copy();
                            }
                            diagnostics.begin_recording(recorded.recording().clone());
                            LoadingRequest::recording(recorded)
                        }
                    };
                    match loading {
                        Ok(loading) => {
                            crate::app::loading::pump::begin_loading(&mut state, loading);
                        }
                        Err(error) => {
                            log::error!("The diagnostic replay cannot start: {error:#}");
                            if state.frontend.replays.watches_in_own_copy() {
                                crate::app::loading::pump::show_recording_failure(
                                    &mut state.frontend.chrome,
                                    &mut state.match_state.match_diagnostics,
                                    &error,
                                );
                            }
                        }
                    }
                }
                // A card about the game's own files belongs to the ordinary
                // launch, which finds the same.
                if let Some(error) = state.frontend.main_menu.shell_error().map(str::to_owned) {
                    super::shell_driver::leave_own_copy(
                        &state.frontend.replays,
                        &mut state.exit,
                        Some(error),
                    );
                } else if let Some(page) = self.open_replays.take() {
                    super::shell_driver::open_replays_first(
                        &state.platform,
                        &state.renderer,
                        &mut state.shell_art,
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.process_assets,
                        &state.strings,
                        &state.settings,
                        &state.config,
                        page,
                    );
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
                        // The player's own start made the check already, and
                        // the copy that plays a recording has no main menu.
                        state.external_launch.is_external()
                            || self.startup_options.replays_first
                            || state.frontend.replays.watches_in_own_copy(),
                    );
                }
                // Clip the cursor to the window on first launch (
                // default). A focus regain re-applies it if the OS dropped it.
                let window_id = state.platform.window.id();
                self.state = Some(state);
                self.startup_preparation = deferred;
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
                crate::app::startup_timing::mark("initialization complete");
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
                if (self.replay_request.as_ref()).is_some_and(|request| request.from_list()) {
                    // The Replays page says it.
                    self.startup_failure = Some(format!("{err:#}"));
                } else if self.spawn_request.is_some() || self.replay_request.is_some() {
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
        crate::util::observability::main_turn();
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
        crate::util::observability::main_turn();
        // Also while the game still starts: it can have been away by then.
        crate::util::match_exit::came_back();
        if self.pending_initialization.is_some() {
            return;
        }
        if self.state.is_some() {
            #[cfg(target_os = "android")]
            {
                let state = self.state.as_mut().expect("checked initialized app");
                if let Err(error) = state.renderer.gpu.restore_surface() {
                    log::error!("Could not rebuild the surface: {error:#}");
                    crate::util::match_exit::leaving(crate::util::match_exit::Ended::GraphicsLost);
                    event_loop.exit();
                    return;
                }
                // This owner resizes depth and offscreen targets as well, even
                // when Android changed dimensions without a resize event.
                let rules_source = state.frontend.chrome.rules_source();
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
            matches!(
                self.hidden_run.as_ref(),
                Some(super::hidden_run::HiddenRun::Picture(_))
            ),
            self.startup_options,
            self.spawn_request.is_some() || self.replay_request.is_some(),
            self.replay_request
                .as_ref()
                .map(|request| request.retail_dir.as_path()),
            self.replay_request
                .as_ref()
                .and_then(|request| request.recorded().cloned()),
            (self.spawn_request.is_some() || self.replay_request.is_some())
                && Self::spawn_hidden_window_requested(),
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
        crate::util::match_exit::leaving(crate::util::match_exit::Ended::Background);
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
            crate::util::observability::set_background_phase(
                crate::util::observability::Phase::Sleeping,
            );
            _event_loop.set_control_flow(ControlFlow::Wait);
        }
        log::info!("Application suspended");
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        crate::util::observability::main_turn();
        self.dispatch_window_event(event_loop, _id, event);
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
        crate::util::observability::main_turn();
        let background_loading = self.pending_initialization.is_some()
            || self.startup_preparation.is_some()
            || self
                .state
                .as_ref()
                .is_some_and(|state| state.loading.is_loading());
        crate::util::observability::set_background_phase(if background_loading {
            crate::util::observability::Phase::Loading
        } else {
            crate::util::observability::Phase::Idle
        });
        self.run_about_to_wait(event_loop);
    }

    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        crate::util::observability::set_background_phase(
            crate::util::observability::Phase::ShuttingDown,
        );
        crate::util::match_exit::leaving(crate::util::match_exit::Ended::Closed);
        // macOS ends the process without a window close when the player quits
        // the game from the menu bar or the Dock, or with Cmd+Q outside a
        // match, and waits for nobody. An online match that has not begun is
        // left as a closed window leaves it, before this returns.
        #[cfg(target_os = "macos")]
        if let Some(state) = self.state.as_mut()
            && !event_loop.exiting()
            && crate::app::lan_service::online_start_pending(
                state.match_state.lan_service.as_ref(),
                state.match_state.live_network.as_ref(),
            )
        {
            Self::close_game(state, event_loop);
            while !event_loop.exiting() {
                Self::poll_network_goodbye(state, event_loop);
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
        }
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
