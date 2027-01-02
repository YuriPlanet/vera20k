//! The desktop startup recovery dialog, in its own modal window.
//!
//! A missing installation, a broken `VERA.INI`, or missing shell artwork
//! leaves the main menu unable to draw. Instead of painting the old red/yellow
//! status card inside the game window, a desktop launcher opens this smaller
//! window, hides the game window, and draws the message through the same GPU
//! device and sprite pipeline into its own swapchain. The dialog keeps the
//! existing recovery actions (Import/Quit, Retry/Change Game Folder/Quit),
//! wraps long error chains and scrolls them, and redraws itself on hover,
//! resize and keyboard input.
//!
//! Android and the browser keep the in-window status card (they have no second
//! native window; Android's import flow owns its own touch UI). If a desktop
//! context cannot present a second swapchain, this module falls back to that
//! same status card instead of hiding the game window.

use std::sync::Arc;
use std::time::{Duration, Instant};

use vera20k_gui::InputEvent;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize, Position};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorIcon, ResizeDirection, Window, WindowAttributes, WindowId};

use crate::app::frontend::status_screen::{
    self, Action, CardUi, TitleControl, render_startup_dialog, startup_dialog_max_scroll,
    sync_startup_dialog_buttons,
};
use crate::app::state::PlatformWindow;
use crate::app::{App, AppState};
use crate::render::batch::BatchTexture;
use crate::render::gpu::ModalSurface;

const DIALOG_TITLE: &str = "VERA20K";
const DIALOG_DEFAULT_SIZE: (f64, f64) = (660.0, 556.0);
const DIALOG_MIN_SIZE: (f64, f64) = (520.0, 420.0);

/// Window-edge resize driven by cursor movement on platforms whose
/// `drag_resize_window` is unavailable (macOS).
#[derive(Clone, Copy)]
struct ResizeDrag {
    direction: ResizeDirection,
    /// Pointer position in screen coordinates (physical pixels) when the drag
    /// began. Winit reports `CursorMoved` relative to the window, so West and
    /// North drags must add the moving window origin back to get this.
    start_cursor: (f32, f32),
    start_origin: (i32, i32),
    start_size: (u32, u32),
}

fn cursor_in_screen(origin: (i32, i32), cursor: (f32, f32)) -> (f32, f32) {
    (origin.0 as f32 + cursor.0, origin.1 as f32 + cursor.1)
}

fn resized_bounds(
    drag: ResizeDrag,
    delta: (i32, i32),
    min_size: (i32, i32),
) -> ((i32, i32), (u32, u32)) {
    let (dx, dy) = delta;
    let (min_width, min_height) = min_size;
    let start_width = drag.start_size.0 as i32;
    let start_height = drag.start_size.1 as i32;
    let mut x = drag.start_origin.0;
    let mut y = drag.start_origin.1;
    let mut width = start_width;
    let mut height = start_height;
    if matches!(
        drag.direction,
        ResizeDirection::East | ResizeDirection::NorthEast | ResizeDirection::SouthEast
    ) {
        width = (width + dx).max(min_width);
    }
    if matches!(
        drag.direction,
        ResizeDirection::West | ResizeDirection::NorthWest | ResizeDirection::SouthWest
    ) {
        width = (width - dx).max(min_width);
        x = drag.start_origin.0 + (start_width - width);
    }
    if matches!(
        drag.direction,
        ResizeDirection::South | ResizeDirection::SouthWest | ResizeDirection::SouthEast
    ) {
        height = (height + dy).max(min_height);
    }
    if matches!(
        drag.direction,
        ResizeDirection::North | ResizeDirection::NorthWest | ResizeDirection::NorthEast
    ) {
        height = (height - dy).max(min_height);
        y = drag.start_origin.1 + (start_height - height);
    }
    ((x, y), (width.max(1) as u32, height.max(1) as u32))
}

fn query_maximized_after_resize(manual_resize: bool, macos: bool) -> bool {
    !(manual_resize && macos)
}

#[derive(Default)]
pub(crate) struct StartupPopup {
    /// The recovery dialog's own winit window, while it is open.
    window: Option<Arc<Window>>,
    /// Cached maximised state: querying `Window::is_maximized` on every mouse
    /// move is costly on macOS, where it temporarily rewrites the style mask.
    maximized: bool,
    /// Active manual edge resize, when the platform cannot start a native one.
    resize_drag: Option<ResizeDrag>,
    /// Its swapchain on the game's GPU device.
    surface: Option<ModalSurface>,
    /// Depth target matching `depth_size`; the passthrough pipeline still
    /// declares a depth attachment.
    depth: Option<wgpu::TextureView>,
    depth_size: (u32, u32),
    /// Baked opaque backdrop (base, radial washes and faint grid) for
    /// `background_size`; rebuilt when the dialog resizes.
    background: Option<BatchTexture>,
    background_size: (u32, u32),
    /// Buttons and hover/press state at the dialog's own dimensions.
    card: CardUi,
    cursor: (f32, f32),
    pointer_down: bool,
    pressed_control: Option<TitleControl>,
    last_title_press: Option<(Instant, f32, f32)>,
    scroll: f32,
    max_scroll: f32,
    needs_redraw: bool,
    /// A second swapchain could not be created/used: keep the in-window card.
    fallback: bool,
    /// Keeps the watchdog in `Phase::UserModal` while this dialog owns
    /// presentation, and restores the previous phase when it closes.
    modal_guard: Option<crate::util::observability::ModalGuard>,
}

impl StartupPopup {
    pub(crate) fn owns(&self, id: WindowId) -> bool {
        self.window.as_ref().is_some_and(|window| window.id() == id)
    }

    pub(crate) fn active(&self) -> bool {
        self.window.is_some()
    }

    pub(crate) fn is_fallback(&self) -> bool {
        self.fallback
    }

    fn dialog_scale(&self) -> f32 {
        self.window
            .as_ref()
            .map(|window| (window.inner_size().height as f32 / 556.0).clamp(0.72, 2.5))
            .unwrap_or(1.0)
    }

    fn scroll_by(&mut self, delta: f32) {
        let next = (self.scroll + delta).clamp(0.0, self.max_scroll);
        if next != self.scroll {
            self.scroll = next;
            self.needs_redraw = true;
        }
    }

    pub(crate) fn close(&mut self) {
        self.modal_guard = None;
        self.window = None;
        self.maximized = false;
        self.resize_drag = None;
        self.surface = None;
        self.depth = None;
        self.depth_size = (0, 0);
        self.background = None;
        self.background_size = (0, 0);
        self.card = CardUi::default();
        self.cursor = (-1.0, -1.0);
        self.pointer_down = false;
        self.pressed_control = None;
        self.last_title_press = None;
        self.scroll = 0.0;
        self.max_scroll = 0.0;
        self.needs_redraw = false;
    }
}

/// A queued restart needs the normal frame loop to finish quitting. Other
/// than the updater, only user input or a resize can wake the recovery window.
fn recovery_flow(
    has_error: bool,
    quitting: bool,
    next_update: Option<Instant>,
) -> Option<ControlFlow> {
    (has_error && !quitting)
        .then_some(next_update.map_or(ControlFlow::Wait, ControlFlow::WaitUntil))
}

/// Open, draw or close the recovery window for the current startup error.
/// Returns true while the dialog owns the event loop's presentation, so the
/// hidden game window is not rendered underneath it.
pub(crate) fn drive(state: &mut AppState, event_loop: &ActiveEventLoop) -> bool {
    if state.startup_popup.fallback {
        return false;
    }
    // The modal returns before the normal updater poll. Its worker sends
    // results over a channel, which cannot wake a sleeping window by itself.
    let has_error = state.frontend.main_menu.shell_error().is_some();
    let next_update = if has_error {
        App::poll_updater(state)
    } else {
        None
    };
    let Some(flow) = recovery_flow(
        has_error,
        state.frontend.quit_cascade.is_some(),
        next_update,
    ) else {
        if state.startup_popup.active() {
            state.startup_popup.close();
            state.platform.window.set_visible(true);
            state.platform.window.request_redraw();
        }
        return false;
    };
    if !state.startup_popup.active() && !open(state, event_loop) {
        mark_fallback(&mut state.startup_popup, &state.platform.window);
        return false;
    }
    if state.startup_popup.needs_redraw
        && let Err(error) = render(state)
    {
        log::warn!("Startup recovery dialog could not draw: {error:#}");
        mark_fallback(&mut state.startup_popup, &state.platform.window);
        return false;
    }
    event_loop.set_control_flow(flow);
    true
}

fn open(state: &mut AppState, event_loop: &ActiveEventLoop) -> bool {
    // Wayland's winit backend ignores Window::set_visible and
    // with_visible(false), so the game window cannot be hidden behind this
    // modal and the first frame cannot be prepared before the window maps.
    // Keep the in-window startup card there instead of opening a second window
    // that would flash beside the still-visible game window.
    #[cfg(target_os = "linux")]
    if state.platform.window.is_wayland() {
        log::info!(
            "Wayland cannot hide the game window for a modal startup dialog; keeping the in-window startup card"
        );
        return false;
    }
    // The dialog uses its own command bar instead of a desktop frame, so the
    // red/gold Red Alert identity reads as one complete window. Dragging,
    // edge resizing, double-click maximise and the three window controls are
    // handled in this module; the game window is hidden underneath.
    let attrs = WindowAttributes::default()
        .with_title(DIALOG_TITLE)
        .with_inner_size(LogicalSize::new(
            DIALOG_DEFAULT_SIZE.0,
            DIALOG_DEFAULT_SIZE.1,
        ))
        .with_min_inner_size(LogicalSize::new(DIALOG_MIN_SIZE.0, DIALOG_MIN_SIZE.1))
        .with_resizable(true)
        .with_decorations(false)
        .with_theme(Some(winit::window::Theme::Dark))
        .with_visible(false)
        .with_active(false);
    let window = match event_loop.create_window(attrs) {
        Ok(window) => Arc::new(window),
        Err(error) => {
            log::warn!("Could not open the startup recovery window: {error}");
            return false;
        }
    };
    if let Some(monitor) = window
        .current_monitor()
        .or_else(|| event_loop.primary_monitor())
    {
        let monitor_size = monitor.size();
        let monitor_pos = monitor.position();
        let size = window.inner_size();
        let x = monitor_pos.x + (monitor_size.width.saturating_sub(size.width) / 2) as i32;
        let y = monitor_pos.y + (monitor_size.height.saturating_sub(size.height) / 2) as i32;
        window.set_outer_position(Position::Physical(PhysicalPosition::new(x, y)));
    }
    let size = window.inner_size();
    // Recovery can open before the splash or the first game frame publishes
    // the player's colour correction. Options stay closed while it is modal.
    let color_vision = state.settings.color_vision_matrix();
    let surface = match state.renderer.gpu.create_modal_surface(
        window.clone(),
        size.width,
        size.height,
        color_vision.is_some(),
    ) {
        Ok(Some(surface)) => surface,
        Ok(None) => {
            log::info!(
                "The graphics context cannot present a second window; keeping the in-window startup card"
            );
            return false;
        }
        Err(error) => {
            log::warn!("Could not create the startup recovery swapchain: {error:#}");
            return false;
        }
    };
    state.renderer.gpu.set_color_vision_matrix(color_vision);
    let depth = state
        .renderer
        .gpu
        .create_depth_texture_of((size.width.max(1), size.height.max(1)));
    state.startup_popup.close();
    state.startup_popup.window = Some(window.clone());
    state.startup_popup.surface = Some(surface);
    state.startup_popup.depth = Some(depth);
    state.startup_popup.depth_size = (size.width.max(1), size.height.max(1));
    state.startup_popup.maximized = false;
    state.startup_popup.resize_drag = None;
    state.startup_popup.cursor = (-1.0, -1.0);
    state.startup_popup.needs_redraw = true;
    // Draw one frame off-screen before the dialog shows: the backdrop build,
    // depth target and text shaping are ready, and the first visible frame
    // does not flash an unpainted surface. On platforms that refuse frames
    // for a hidden window the render simply schedules another redraw.
    if let Err(error) = render(state) {
        log::warn!("Startup recovery dialog could not prepare its first frame: {error:#}");
        return false;
    }
    window.set_cursor_visible(true);
    // The main window stops drawing while this dialog is open; keep the
    // watchdog from reporting that wait as a stalled main loop.
    state.startup_popup.modal_guard = Some(crate::util::observability::ModalGuard::enter());
    // Hide the game window only after the dialog has a ready frame, so a
    // creation or presentation failure never leaves the player with no window.
    state.platform.window.set_visible(false);
    window.set_visible(true);
    window.focus_window();
    // The window may have received its first frame while hidden; ask the drive
    // loop for one visible frame as well.
    state.startup_popup.needs_redraw = true;
    window.request_redraw();
    true
}

fn mark_fallback(popup: &mut StartupPopup, main_window: &PlatformWindow) {
    popup.close();
    popup.fallback = true;
    main_window.set_visible(true);
    main_window.request_redraw();
}

fn render(state: &mut AppState) -> anyhow::Result<()> {
    let Some(window) = state.startup_popup.window.clone() else {
        return Ok(());
    };
    let size = window.inner_size();
    if size.width == 0 || size.height == 0 {
        return Ok(());
    }
    let size = (size.width, size.height);
    if state.startup_popup.depth_size != size {
        if let Some(surface) = state.startup_popup.surface.as_mut() {
            state
                .renderer
                .gpu
                .resize_modal_surface(surface, size.0, size.1);
        }
        state.startup_popup.depth = Some(state.renderer.gpu.create_depth_texture_of(size));
        state.startup_popup.depth_size = size;
    }
    if state.startup_popup.background_size != size {
        let rgba = status_screen::startup_dialog_background(size.0, size.1);
        let texture = state.renderer.batch_renderer.create_texture(
            &state.renderer.gpu,
            &rgba,
            size.0,
            size.1,
        );
        state.startup_popup.background = Some(texture);
        state.startup_popup.background_size = size;
    }
    let (title, detail) = App::shell_error_content(
        state.config.game_config(),
        &mut state.frontend,
        &mut state.startup,
        &state.process_assets,
    );
    let buttons = status_screen::shell_error_buttons(&state.startup, &state.process_assets);
    let Some(surface) = state.startup_popup.surface.as_mut() else {
        return Ok(());
    };
    let Some(frame) = state.renderer.gpu.acquire_modal_frame(surface)? else {
        // Occluded/timeout on the first present: ask for another redraw rather
        // than waiting with the dialog still blank.
        log::debug!("Startup recovery dialog frame unavailable; retrying");
        window.request_redraw();
        return Ok(());
    };
    let Some(depth) = state.startup_popup.depth.as_ref() else {
        return Ok(());
    };
    // The recovery window belongs to the desktop rather than the game's
    // pixel-art shell: draw its type with the smooth vector faces, then put
    // the configured font mode back before the game window renders again.
    let previous_noto = state.renderer.bit_font.uses_noto();
    state.renderer.bit_font.set_noto(true);
    let max_scroll =
        startup_dialog_max_scroll(&state.renderer.bit_font, size.0, size.1, &title, &detail);
    state.startup_popup.max_scroll = max_scroll;
    state.startup_popup.scroll = state.startup_popup.scroll.clamp(0.0, max_scroll);
    let cursor = (
        state.startup_popup.cursor.0 as i32,
        state.startup_popup.cursor.1 as i32,
    );
    // Hit rectangles are measured with the same smooth face the dialog draws
    // with; measuring them while the game's default font mode was active
    // would drift from the painted button widths.
    sync_startup_dialog_buttons(
        &mut state.startup_popup.card,
        &state.renderer.bit_font,
        &state.strings,
        buttons,
        size.0,
        size.1,
        cursor,
    );
    let view = frame.texture.create_view(&Default::default());
    let mut encoder = state
        .renderer
        .gpu
        .device()
        .create_command_encoder(&Default::default());
    render_startup_dialog(
        &state.renderer,
        size.0,
        size.1,
        &state.strings,
        &state.startup_popup.card,
        crate::app::BUILD_STAMP,
        &mut encoder,
        &view,
        depth,
        state.startup_popup.background.as_ref(),
        &title,
        &detail,
        buttons,
        state.startup_popup.scroll,
        state.startup_popup.cursor,
        state.startup_popup.pressed_control,
    );
    state.renderer.bit_font.set_noto(previous_noto);
    state
        .renderer
        .gpu
        .encode_color_vision(&mut encoder, &frame.texture);
    state.renderer.gpu.hand_off_frame(encoder, frame);
    log::debug!(
        "Startup recovery dialog drawn at {}x{} (scroll={:.0}/{:.0})",
        size.0,
        size.1,
        state.startup_popup.scroll,
        max_scroll
    );
    state.startup_popup.needs_redraw = false;
    Ok(())
}

fn commit_actions(actions: Vec<Action>, state: &mut AppState, event_loop: &ActiveEventLoop) {
    if actions.is_empty() {
        return;
    }
    for action in actions {
        App::commit_status_card_action(action, state, event_loop);
    }
    state.startup_popup.needs_redraw = true;
    if let Some(window) = state.startup_popup.window.as_ref() {
        window.request_redraw();
    }
}

/// Let the player choose the retail game folder again. The native chooser
/// stays open until a folder with both master archives is picked or the
/// player cancels; a valid folder is saved to VERA.INI and the game restarts.
/// Returns true when a restart was requested and the event loop should end.
pub(crate) fn change_game_folder(state: &mut AppState) -> bool {
    state.startup.clear_game_folder_error();
    let mut retry = false;
    let picked = loop {
        let title = crate::i18n::tr(if retry {
            "VERA:ChooseGameFolderAgain"
        } else {
            "VERA:ChooseGameFolder"
        });
        let picked = match state.startup_popup.window.as_ref() {
            Some(window) => {
                crate::app::mod_import_picker::pick_single_folder_for_window(window, &title)
            }
            None => {
                crate::app::mod_import_picker::pick_single_folder_in(&state.platform.window, &title)
            }
        };
        match picked {
            Ok(Some(folder)) => {
                if crate::assets::asset_manager::holds_master_archives(&folder) {
                    break Some(folder);
                }
                retry = true;
            }
            Ok(None) => break None,
            Err(error) => {
                log::warn!("Could not show the game folder chooser: {error}");
                let detail = error.to_string();
                state.startup.set_game_folder_error(crate::i18n::tr_fill(
                    "VERA:GameFolderChangeFailed",
                    &[("error", &detail)],
                ));
                break None;
            }
        }
    };
    let Some(folder) = picked else {
        refocus_dialog(&mut state.startup_popup, &state.platform.window);
        return false;
    };
    let settings_dir = state
        .config
        .game_config()
        .map(|config| config.paths.settings_dir().to_path_buf())
        .or_else(|| {
            state
                .startup
                .files()
                .config_file
                .as_ref()
                .and_then(|path| path.parent())
                .map(std::path::Path::to_path_buf)
        });
    let result = match settings_dir {
        Some(settings_dir) => crate::app::startup::save_chosen_game_folder(&settings_dir, &folder),
        None => Err(anyhow::anyhow!("the settings folder is unknown")),
    };
    match result {
        Ok(()) => {
            log::info!("Game folder selected: {}", folder.display());
            state
                .exit
                .ask_restart(crate::app::restart::Restart::GameFolder);
            true
        }
        Err(error) => {
            log::warn!(
                "Could not save the chosen game folder {}: {error:#}",
                folder.display()
            );
            let detail = format!("{error:#}");
            state.startup.set_game_folder_error(crate::i18n::tr_fill(
                "VERA:GameFolderChangeFailed",
                &[("error", &detail)],
            ));
            refocus_dialog(&mut state.startup_popup, &state.platform.window);
            false
        }
    }
}

fn refocus_dialog(popup: &mut StartupPopup, main_window: &PlatformWindow) {
    popup.needs_redraw = true;
    if let Some(window) = popup.window.as_ref() {
        window.focus_window();
        window.request_redraw();
    }
    main_window.request_redraw();
}

fn control_at(size: (u32, u32), cursor: (f32, f32)) -> Option<TitleControl> {
    let x = cursor.0.round() as i32;
    let y = cursor.1.round() as i32;
    status_screen::startup_dialog_title_controls(size.0, size.1)
        .into_iter()
        .find_map(|(control, rect)| {
            (x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h)
                .then_some(control)
        })
}

fn resize_direction(size: (u32, u32), cursor: (f32, f32)) -> Option<ResizeDirection> {
    let width = size.0 as f32;
    let height = size.1 as f32;
    let (x, y) = cursor;
    if x < 0.0 || y < 0.0 || x > width || y > height {
        return None;
    }
    let margin = (6.0 * (height / 556.0)).clamp(4.0, 12.0);
    let left = x <= margin;
    let right = x >= width - margin;
    let top = y <= margin;
    let bottom = y >= height - margin;
    match (top, bottom, left, right) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (true, _, _, true) => Some(ResizeDirection::NorthEast),
        (_, true, true, _) => Some(ResizeDirection::SouthWest),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, _, _, _) => Some(ResizeDirection::North),
        (_, true, _, _) => Some(ResizeDirection::South),
        (_, _, true, _) => Some(ResizeDirection::West),
        (_, _, _, true) => Some(ResizeDirection::East),
        _ => None,
    }
}

fn refresh_cursor(window: &Window, cursor: (f32, f32), maximized: bool) {
    let icon = if !maximized {
        match resize_direction(window.inner_size().into(), cursor) {
            Some(ResizeDirection::East | ResizeDirection::West) => CursorIcon::EwResize,
            Some(ResizeDirection::North | ResizeDirection::South) => CursorIcon::NsResize,
            Some(ResizeDirection::NorthWest | ResizeDirection::SouthEast) => CursorIcon::NwseResize,
            Some(ResizeDirection::NorthEast | ResizeDirection::SouthWest) => CursorIcon::NeswResize,
            None => CursorIcon::Default,
        }
    } else {
        CursorIcon::Default
    };
    window.set_cursor(icon);
}

fn toggle_maximize(window: &Window, popup: &mut StartupPopup) {
    let maximized = !popup.maximized;
    popup.maximized = maximized;
    popup.resize_drag = None;
    window.set_maximized(maximized);
    popup.needs_redraw = true;
    if maximized {
        window.set_cursor(CursorIcon::Default);
    } else {
        refresh_cursor(window, popup.cursor, false);
    }
    window.request_redraw();
}

fn begin_window_drag(window: &Window) {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    {
        let _ = window.drag_window();
    }
    #[cfg(any(target_arch = "wasm32", target_os = "android"))]
    let _ = window;
}

/// Start a native edge resize. Returns false when the platform cannot do one
/// (macOS ignores `drag_resize_window`), so the caller drives it manually.
fn begin_window_resize(window: &Window, direction: ResizeDirection) -> bool {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "macos")))]
    {
        window.drag_resize_window(direction).is_ok()
    }
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "macos"))]
    {
        let _ = (window, direction);
        false
    }
}

fn manual_resize(window: &Window, drag: ResizeDrag, cursor: (f32, f32)) {
    let origin = window
        .outer_position()
        .map(|position| (position.x, position.y))
        .unwrap_or(drag.start_origin);
    let cursor = cursor_in_screen(origin, cursor);
    let dx = (cursor.0 - drag.start_cursor.0).round() as i32;
    let dy = (cursor.1 - drag.start_cursor.1).round() as i32;
    let scale = window.scale_factor();
    let min_width = (DIALOG_MIN_SIZE.0 * scale).round() as i32;
    let min_height = (DIALOG_MIN_SIZE.1 * scale).round() as i32;
    let (origin, size) = resized_bounds(drag, (dx, dy), (min_width, min_height));
    window.set_outer_position(Position::Physical(PhysicalPosition::new(
        origin.0, origin.1,
    )));
    let _ = window.request_inner_size(PhysicalSize::new(size.0, size.1));
}

fn activate_control(control: TitleControl, state: &mut AppState, event_loop: &ActiveEventLoop) {
    match control {
        TitleControl::Close => {
            let buttons = status_screen::shell_error_buttons(&state.startup, &state.process_assets);
            commit_actions(buttons.actions_for_close(), state, event_loop);
        }
        TitleControl::Minimize => {
            if let Some(window) = state.startup_popup.window.as_ref() {
                window.set_minimized(true);
            }
        }
        TitleControl::Maximize => {
            let Some(window) = state.startup_popup.window.clone() else {
                return;
            };
            toggle_maximize(&window, &mut state.startup_popup);
        }
    }
}

/// Handle an event this dialog's window received. Returns true when the event
/// belonged to the dialog (the caller should not route it to the game).
pub(crate) fn handle_window_event(
    state: &mut AppState,
    event_loop: &ActiveEventLoop,
    event: WindowEvent,
) -> bool {
    let Some(window) = state.startup_popup.window.clone() else {
        return false;
    };
    match event {
        WindowEvent::CloseRequested => {
            let buttons = status_screen::shell_error_buttons(&state.startup, &state.process_assets);
            let actions = buttons.actions_for_close();
            commit_actions(actions, state, event_loop);
        }
        WindowEvent::RedrawRequested => {
            state.startup_popup.needs_redraw = true;
            if let Err(error) = render(state) {
                log::warn!("Startup recovery dialog could not redraw: {error:#}");
                mark_fallback(&mut state.startup_popup, &state.platform.window);
            }
        }
        WindowEvent::Resized(_) => {
            if query_maximized_after_resize(
                state.startup_popup.resize_drag.is_some(),
                cfg!(target_os = "macos"),
            ) {
                state.startup_popup.maximized = window.is_maximized();
            }
            state.startup_popup.needs_redraw = true;
            window.request_redraw();
        }
        WindowEvent::CursorMoved { position, .. } => {
            let cursor = (position.x as f32, position.y as f32);
            state.startup_popup.cursor = cursor;
            if let Some(drag) = state.startup_popup.resize_drag {
                manual_resize(&window, drag, cursor);
            } else {
                refresh_cursor(&window, cursor, state.startup_popup.maximized);
            }
            state.startup_popup.needs_redraw = true;
            window.request_redraw();
        }
        WindowEvent::CursorLeft { .. } => {
            if state.startup_popup.resize_drag.is_some() {
                return true;
            }
            state.startup_popup.cursor = (-1.0, -1.0);
            window.set_cursor(CursorIcon::Default);
            state.startup_popup.needs_redraw = true;
            window.request_redraw();
        }
        WindowEvent::Focused(false) => {
            if state.startup_popup.pointer_down
                || state.startup_popup.pressed_control.is_some()
                || state.startup_popup.resize_drag.is_some()
            {
                state.startup_popup.pointer_down = false;
                state.startup_popup.pressed_control = None;
                state.startup_popup.resize_drag = None;
                state.startup_popup.needs_redraw = true;
                window.request_redraw();
            }
        }
        WindowEvent::MouseWheel { delta, .. } => {
            let step = state.startup_popup.dialog_scale() * 54.0;
            let lines = match delta {
                MouseScrollDelta::LineDelta(_, y) => y,
                MouseScrollDelta::PixelDelta(position) => position.y as f32 / step,
            };
            state.startup_popup.scroll_by(-lines * step);
            if state.startup_popup.needs_redraw {
                window.request_redraw();
            }
        }
        WindowEvent::MouseInput {
            state: button_state,
            button: MouseButton::Left,
            ..
        } => {
            let size = {
                let size = window.inner_size();
                (size.width, size.height)
            };
            let cursor = state.startup_popup.cursor;
            let cursor_i = (cursor.0.round() as i32, cursor.1.round() as i32);
            match button_state {
                ElementState::Pressed => {
                    if state.startup_popup.pointer_down
                        || state.startup_popup.pressed_control.is_some()
                        || state.startup_popup.resize_drag.is_some()
                    {
                        return true;
                    }
                    // Edge resize first: the outer pixels belong to the frame,
                    // not to the title bar or the report.
                    if !state.startup_popup.maximized
                        && let Some(direction) = resize_direction(size, cursor)
                    {
                        if !begin_window_resize(&window, direction) {
                            let origin = window
                                .outer_position()
                                .unwrap_or(PhysicalPosition::new(0, 0));
                            let start_origin = (origin.x, origin.y);
                            let inner = window.inner_size();
                            state.startup_popup.resize_drag = Some(ResizeDrag {
                                direction,
                                start_cursor: cursor_in_screen(start_origin, cursor),
                                start_origin,
                                start_size: (inner.width, inner.height),
                            });
                            state.startup_popup.needs_redraw = true;
                            window.request_redraw();
                        }
                        return true;
                    }
                    if let Some(control) = control_at(size, cursor) {
                        state.startup_popup.pressed_control = Some(control);
                        state.startup_popup.last_title_press = None;
                        state.startup_popup.needs_redraw = true;
                        window.request_redraw();
                        return true;
                    }
                    let titlebar_h = status_screen::startup_dialog_titlebar_height(size.0, size.1);
                    if cursor.0 >= 0.0
                        && cursor.0 < size.0 as f32
                        && cursor.1 >= 0.0
                        && cursor.1 <= titlebar_h as f32
                    {
                        let now = Instant::now();
                        let double_click =
                            state
                                .startup_popup
                                .last_title_press
                                .is_some_and(|(when, x, y)| {
                                    now.duration_since(when) < Duration::from_millis(400)
                                        && (cursor.0 - x).abs() < 6.0
                                        && (cursor.1 - y).abs() < 6.0
                                });
                        state.startup_popup.last_title_press = Some((now, cursor.0, cursor.1));
                        if double_click {
                            toggle_maximize(&window, &mut state.startup_popup);
                            state.startup_popup.last_title_press = None;
                            state.startup_popup.needs_redraw = true;
                            window.request_redraw();
                        } else {
                            begin_window_drag(&window);
                        }
                        return true;
                    }
                    state.startup_popup.pointer_down = true;
                    let input = InputEvent::PointerDown {
                        x: cursor_i.0,
                        y: cursor_i.1,
                        button: vera20k_gui::MouseButton::Left,
                    };
                    let actions = state.startup_popup.card.input(input);
                    if !actions.is_empty() {
                        commit_actions(actions, state, event_loop);
                    } else {
                        state.startup_popup.needs_redraw = true;
                        window.request_redraw();
                    }
                }
                ElementState::Released => {
                    if state.startup_popup.resize_drag.take().is_some() {
                        state.startup_popup.needs_redraw = true;
                        window.request_redraw();
                        return true;
                    }
                    if let Some(pressed) = state.startup_popup.pressed_control.take() {
                        if control_at(size, cursor) == Some(pressed) {
                            activate_control(pressed, state, event_loop);
                        }
                        state.startup_popup.needs_redraw = true;
                        window.request_redraw();
                        return true;
                    }
                    if !state.startup_popup.pointer_down {
                        return true;
                    }
                    state.startup_popup.pointer_down = false;
                    let input = InputEvent::PointerUp {
                        x: cursor_i.0,
                        y: cursor_i.1,
                        button: vera20k_gui::MouseButton::Left,
                    };
                    let actions = state.startup_popup.card.input(input);
                    if !actions.is_empty() {
                        commit_actions(actions, state, event_loop);
                    } else {
                        state.startup_popup.needs_redraw = true;
                        window.request_redraw();
                    }
                }
            }
        }
        WindowEvent::KeyboardInput { event, .. } => {
            if !event.state.is_pressed() || event.repeat {
                return true;
            }
            let code = match event.physical_key {
                PhysicalKey::Code(code) => code,
                _ => return true,
            };
            let scale = state.startup_popup.dialog_scale();
            let page = ((state
                .startup_popup
                .window
                .as_ref()
                .map_or(556, |window| window.inner_size().height) as f32)
                * 0.72)
                .max(72.0);
            match code {
                KeyCode::ArrowUp => state.startup_popup.scroll_by(-scale * 36.0),
                KeyCode::ArrowDown => state.startup_popup.scroll_by(scale * 36.0),
                KeyCode::PageUp => state.startup_popup.scroll_by(-page),
                KeyCode::PageDown => state.startup_popup.scroll_by(page),
                KeyCode::Home => {
                    if state.startup_popup.scroll != 0.0 {
                        state.startup_popup.scroll = 0.0;
                        state.startup_popup.needs_redraw = true;
                    }
                }
                KeyCode::End => {
                    let max = state.startup_popup.max_scroll;
                    if state.startup_popup.scroll != max {
                        state.startup_popup.scroll = max;
                        state.startup_popup.needs_redraw = true;
                    }
                }
                _ => {
                    let Some(input) =
                        crate::ui::shell::controller::gui_key(code, false).map(InputEvent::Key)
                    else {
                        return true;
                    };
                    let actions = state.startup_popup.card.input(input);
                    if !actions.is_empty() {
                        commit_actions(actions, state, event_loop);
                        return true;
                    }
                }
            }
            if state.startup_popup.needs_redraw {
                window.request_redraw();
            }
        }
        _ => {}
    }
    true
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn recovery_keeps_the_updater_deadline_and_yields_to_the_restart() {
        let deadline = Instant::now() + Duration::from_millis(100);
        assert_eq!(recovery_flow(false, false, Some(deadline)), None);
        assert_eq!(recovery_flow(true, false, None), Some(ControlFlow::Wait));
        assert_eq!(
            recovery_flow(true, false, Some(deadline)),
            Some(ControlFlow::WaitUntil(deadline))
        );
        assert_eq!(recovery_flow(true, true, None), None);
        assert_eq!(recovery_flow(true, true, Some(deadline)), None);
    }

    fn drag(direction: ResizeDirection, origin: (i32, i32), size: (u32, u32)) -> ResizeDrag {
        let local = (2.0, 2.0);
        ResizeDrag {
            direction,
            start_cursor: cursor_in_screen(origin, local),
            start_origin: origin,
            start_size: size,
        }
    }

    #[test]
    fn west_and_north_resizes_keep_screen_cursor_after_origin_moves() {
        let west = drag(ResizeDirection::West, (100, 200), (600, 500));
        // The pointer moves 10 px left. Once the window origin follows it, winit
        // reports local x=2 again; screen coordinates must still say 92.
        assert_eq!(
            resized_bounds(west, (-10, 0), (520, 420)),
            ((90, 200), (610, 500))
        );
        let moved_screen = cursor_in_screen((90, 200), (2.0, 2.0));
        let dx = (moved_screen.0 - west.start_cursor.0).round() as i32;
        assert_eq!(
            resized_bounds(west, (dx, 0), (520, 420)),
            ((90, 200), (610, 500))
        );
        // One more left pixel still grows from the original press position.
        let moved_again = cursor_in_screen((90, 200), (1.0, 2.0));
        let dx = (moved_again.0 - west.start_cursor.0).round() as i32;
        assert_eq!(
            resized_bounds(west, (dx, 0), (520, 420)),
            ((89, 200), (611, 500))
        );

        let north = drag(ResizeDirection::North, (100, 200), (600, 500));
        let moved_screen = cursor_in_screen((100, 190), (2.0, 2.0));
        let dy = (moved_screen.1 - north.start_cursor.1).round() as i32;
        assert_eq!(
            resized_bounds(north, (0, dy), (520, 420)),
            ((100, 190), (600, 510))
        );
    }

    #[test]
    fn west_resize_clamps_to_minimum_and_keeps_the_right_edge() {
        let west = drag(ResizeDirection::West, (100, 200), (600, 500));
        assert_eq!(
            resized_bounds(west, (200, 0), (520, 420)),
            ((180, 200), (520, 500))
        );
    }

    #[test]
    fn resized_events_skip_the_costly_maximized_query_during_manual_macos_resize() {
        assert!(query_maximized_after_resize(false, true));
        assert!(!query_maximized_after_resize(true, true));
        assert!(query_maximized_after_resize(true, false));
        assert!(query_maximized_after_resize(false, false));
    }

    #[test]
    fn closing_the_popup_restores_the_background_phase() {
        use crate::util::observability::{ModalGuard, Phase, current_phase, set_background_phase};

        set_background_phase(Phase::Loading);
        let mut popup = StartupPopup::default();
        popup.modal_guard = Some(ModalGuard::enter());
        // Background turns while the dialog owns presentation must not clear
        // its UserModal marker.
        set_background_phase(Phase::Idle);
        assert_eq!(current_phase(), Phase::UserModal);

        popup.close();
        assert_eq!(current_phase(), Phase::Loading);
        set_background_phase(Phase::Idle);
    }
}
