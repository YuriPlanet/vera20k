//! The platform window the game draws to, or a hidden run's stand-in.
//!
//! A normal launch owns a `winit` window. The Android map-picture helper
//! renders offscreen in a service with no activity, and winit cannot make a
//! window there; [`PlatformWindow::headless`] answers every window question
//! from the run's own frame size and makes the presentation calls no-ops. The
//! game's own builds always hold a winit window.

use std::sync::Arc;

use winit::dpi::{PhysicalSize, Position, Size};
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Window, WindowId};

/// The window the game draws to. Its operations are the window calls the
/// game makes; which window it is stays private.
pub struct PlatformWindow {
    surface: Surface,
}

/// What a [`PlatformWindow`] draws to.
enum Surface {
    /// A real winit window.
    Winit(Arc<Window>),
    /// A hidden run's frame: no OS window, no surface, this many pixels.
    Headless(PhysicalSize<u32>),
}

impl Clone for PlatformWindow {
    fn clone(&self) -> Self {
        let surface = match &self.surface {
            Surface::Winit(window) => Surface::Winit(window.clone()),
            Surface::Headless(size) => Surface::Headless(*size),
        };
        Self { surface }
    }
}

impl PlatformWindow {
    /// A real winit window.
    pub fn from_winit(window: Arc<Window>) -> Self {
        Self {
            surface: Surface::Winit(window),
        }
    }

    pub fn headless(size: PhysicalSize<u32>) -> Self {
        Self {
            surface: Surface::Headless(size),
        }
    }

    fn winit(&self) -> Option<&Arc<Window>> {
        match &self.surface {
            Surface::Winit(window) => Some(window),
            Surface::Headless(_) => None,
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub fn as_winit(&self) -> Option<&Arc<Window>> {
        self.winit()
    }

    pub fn request_redraw(&self) {
        if let Some(window) = self.winit() {
            window.request_redraw();
        }
    }

    pub fn is_visible(&self) -> Option<bool> {
        self.winit().and_then(|window| window.is_visible())
    }

    pub fn has_focus(&self) -> bool {
        self.winit().is_some_and(|window| window.has_focus())
    }

    /// X11's input focus stays on the window during a global shortcut's
    /// keyboard grab, even though winit reports `Focused(false)`.
    #[cfg(target_os = "linux")]
    pub fn has_x11_input_focus(&self) -> bool {
        use raw_window_handle::{
            HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
        };

        let Some(window) = self.winit() else {
            return false;
        };
        let (Ok(display), Ok(handle)) = (window.display_handle(), window.window_handle()) else {
            return false;
        };
        let (RawDisplayHandle::Xlib(display), RawWindowHandle::Xlib(handle)) =
            (display.as_raw(), handle.as_raw())
        else {
            return false;
        };
        let (Some(display), Ok(xlib)) = (display.display, x11_dl::xlib::Xlib::open()) else {
            return false;
        };
        let (mut focused, mut revert_to) = (0, 0);
        // SAFETY: winit's borrowed display handle is live, and Xlib writes
        // the focus window and revert policy to the two stack slots.
        let ok =
            unsafe { (xlib.XGetInputFocus)(display.as_ptr().cast(), &mut focused, &mut revert_to) };
        ok != 0 && focused == handle.window
    }

    pub fn scale_factor(&self) -> f64 {
        self.winit().map_or(1.0, |window| window.scale_factor())
    }

    pub fn fullscreen(&self) -> Option<Fullscreen> {
        self.winit().and_then(|window| window.fullscreen())
    }

    pub fn inner_size(&self) -> PhysicalSize<u32> {
        match &self.surface {
            Surface::Winit(window) => window.inner_size(),
            Surface::Headless(size) => *size,
        }
    }

    pub fn id(&self) -> WindowId {
        match &self.surface {
            Surface::Winit(window) => window.id(),
            Surface::Headless(_) => WindowId::dummy(),
        }
    }

    pub fn set_cursor_visible(&self, visible: bool) {
        if let Some(window) = self.winit() {
            window.set_cursor_visible(visible);
        }
    }

    pub fn set_ime_cursor_area(&self, position: impl Into<Position>, size: impl Into<Size>) {
        if let Some(window) = self.winit() {
            window.set_ime_cursor_area(position.into(), size.into());
        }
    }

    pub fn set_ime_allowed(&self, allowed: bool) {
        if let Some(window) = self.winit() {
            window.set_ime_allowed(allowed);
        }
    }

    // Horizon window-backend and gamepad calls (winit-horizon). A hidden run
    // has no window, so each answers what its no-op counterpart does.

    #[cfg(target_os = "horizon")]
    pub fn horizon_touch_pan(&self) -> winit::platform::horizon::TouchPan {
        self.winit()
            .map_or(Default::default(), |window| window.horizon_touch_pan())
    }

    #[cfg(target_os = "horizon")]
    pub fn horizon_camera_pan(&self) -> winit::platform::horizon::CameraPan {
        self.winit()
            .map_or(Default::default(), |window| window.horizon_camera_pan())
    }

    #[cfg(target_os = "horizon")]
    pub fn horizon_set_pad_settings(&self, settings: winit::platform::horizon::PadSettings) {
        if let Some(window) = self.winit() {
            window.horizon_set_pad_settings(settings);
        }
    }

    #[cfg(target_os = "horizon")]
    pub fn horizon_take_pad_actions(&self) -> Vec<&'static str> {
        self.winit()
            .map_or_else(Vec::new, |window| window.horizon_take_pad_actions())
    }

    #[cfg(target_os = "horizon")]
    pub fn request_ime_open(&self) {
        if let Some(window) = self.winit() {
            window.request_ime_open();
        }
    }

    #[cfg(target_os = "horizon")]
    pub fn horizon_set_pad_diagnostic(&self, diagnostic: bool) {
        if let Some(window) = self.winit() {
            window.horizon_set_pad_diagnostic(diagnostic);
        }
    }

    #[cfg(target_os = "horizon")]
    pub fn set_ime_initial_text(&self, text: &str) {
        if let Some(window) = self.winit() {
            window.set_ime_initial_text(text);
        }
    }

    #[cfg(target_os = "horizon")]
    pub fn set_ime_purpose(&self, purpose: winit::window::ImePurpose) {
        if let Some(window) = self.winit() {
            window.set_ime_purpose(purpose);
        }
    }

    #[cfg(target_os = "horizon")]
    pub fn horizon_take_pad_sample(&self) -> (winit::platform::horizon::PadSample, u64, u64) {
        match self.winit() {
            Some(window) => window.horizon_take_pad_sample(),
            None => (Default::default(), 0, 0),
        }
    }

    pub fn set_fullscreen(&self, fullscreen: Option<Fullscreen>) {
        if let Some(window) = self.winit() {
            window.set_fullscreen(fullscreen);
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_cursor(&self, cursor: impl Into<winit::window::Cursor>) {
        if let Some(window) = self.winit() {
            window.set_cursor(cursor);
        }
    }

    pub fn request_user_attention(&self, request: Option<winit::window::UserAttentionType>) {
        if let Some(window) = self.winit() {
            window.request_user_attention(request);
        }
    }

    /// Restore a minimised window. Window systems without minimising (Web,
    /// Wayland) ignore it.
    pub fn set_minimized(&self, minimized: bool) {
        if let Some(window) = self.winit() {
            window.set_minimized(minimized);
        }
    }

    /// Ask the window system to bring the window to the front with input
    /// focus. It may refuse (Wayland, X11 window managers that prevent
    /// focus stealing, the browser), and Windows raises only a visible,
    /// restored window.
    pub fn focus_window(&self) {
        if let Some(window) = self.winit() {
            window.focus_window();
        }
    }

    #[cfg(target_os = "macos")]
    pub fn set_cursor_position(
        &self,
        position: impl Into<Position>,
    ) -> Result<(), winit::error::ExternalError> {
        match self.winit() {
            Some(window) => window.set_cursor_position(position),
            // Nowhere to put a pointer without a window.
            None => Ok(()),
        }
    }

    #[cfg(not(any(
        target_os = "windows",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    )))]
    pub fn set_cursor_grab(
        &self,
        mode: winit::window::CursorGrabMode,
    ) -> Result<(), winit::error::ExternalError> {
        match self.winit() {
            Some(window) => window.set_cursor_grab(mode),
            None => Ok(()),
        }
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub fn set_visible(&self, visible: bool) {
        if let Some(window) = self.winit() {
            window.set_visible(visible);
            if visible {
                window.focus_window();
            }
        }
    }

    pub fn is_minimized(&self) -> Option<bool> {
        self.winit().and_then(|window| window.is_minimized())
    }

    pub fn current_monitor(&self) -> Option<MonitorHandle> {
        self.winit().and_then(|window| window.current_monitor())
    }

    pub fn primary_monitor(&self) -> Option<MonitorHandle> {
        self.winit().and_then(|window| window.primary_monitor())
    }

    /// The desktop's screens; a hidden run has none.
    pub fn available_monitors(&self) -> impl Iterator<Item = MonitorHandle> {
        self.winit()
            .into_iter()
            .flat_map(|window| window.available_monitors())
    }

    /// The size with the window's frame; a hidden run has no frame.
    pub fn outer_size(&self) -> PhysicalSize<u32> {
        match &self.surface {
            Surface::Winit(window) => window.outer_size(),
            Surface::Headless(size) => *size,
        }
    }

    /// The client area's corner on the desktop; a hidden run is on no desktop.
    #[cfg(target_os = "macos")]
    pub fn inner_position(&self) -> Option<winit::dpi::PhysicalPosition<i32>> {
        self.winit().and_then(|window| window.inner_position().ok())
    }

    /// Ask for a new client size. A hidden run keeps its frame size and
    /// answers `None`, as a window that resizes later does.
    pub fn request_inner_size(&self, size: impl Into<Size>) -> Option<PhysicalSize<u32>> {
        self.winit()
            .and_then(|window| window.request_inner_size(size))
    }

    pub fn set_maximized(&self, maximized: bool) {
        if let Some(window) = self.winit() {
            window.set_maximized(maximized);
        }
    }

    pub fn set_outer_position(&self, position: impl Into<Position>) {
        if let Some(window) = self.winit() {
            window.set_outer_position(position);
        }
    }

    pub fn set_window_icon(&self, icon: Option<winit::window::Icon>) {
        if let Some(window) = self.winit() {
            window.set_window_icon(icon);
        }
    }

    /// The native window handle, where a real window provides one.
    #[cfg(windows)]
    pub fn window_handle(
        &self,
    ) -> Result<winit::raw_window_handle::WindowHandle<'_>, winit::raw_window_handle::HandleError>
    {
        use winit::raw_window_handle::{HandleError, HasWindowHandle};

        match self.winit() {
            Some(window) => window.window_handle(),
            None => Err(HandleError::NotSupported),
        }
    }

    /// Whether this window is backed by Wayland, whose winit backend ignores
    /// visibility changes and cannot hide the game window behind a modal one.
    #[cfg(target_os = "linux")]
    pub fn is_wayland(&self) -> bool {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

        self.winit().is_some_and(|window| {
            matches!(
                window.window_handle().map(|handle| handle.as_raw()),
                Ok(RawWindowHandle::Wayland(_))
            )
        })
    }
}
