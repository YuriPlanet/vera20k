//! The platform window the game draws to, or a hidden run's stand-in.
//!
//! A normal launch owns a `winit` window. The Android map-picture helper
//! renders offscreen in a service with no activity, and winit cannot make a
//! window there; [`PlatformWindow::Headless`] answers every window question
//! from the run's own frame size and makes the presentation calls no-ops. The
//! game's own builds always hold `Winit`.

use std::sync::Arc;

use winit::dpi::{PhysicalPosition, PhysicalSize, Position, Size};
use winit::monitor::MonitorHandle;
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

/// The window the game draws to.
pub(crate) enum PlatformWindow {
    /// A real winit window.
    Winit(Arc<Window>),
    /// A hidden run's frame: no OS window, no surface, this many pixels.
    Headless(PhysicalSize<u32>),
}

impl Clone for PlatformWindow {
    fn clone(&self) -> Self {
        match self {
            Self::Winit(window) => Self::Winit(window.clone()),
            Self::Headless(size) => Self::Headless(*size),
        }
    }
}

impl std::ops::Deref for PlatformWindow {
    type Target = Window;

    #[track_caller]
    fn deref(&self) -> &Window {
        self.expect_winit()
    }
}

impl PlatformWindow {
    pub(crate) fn headless(size: PhysicalSize<u32>) -> Self {
        Self::Headless(size)
    }

    fn winit(&self) -> Option<&Arc<Window>> {
        match self {
            Self::Winit(window) => Some(window),
            Self::Headless(_) => None,
        }
    }

    /// The real winit window. Only a path that cannot run headless asks for it.
    #[track_caller]
    pub(crate) fn expect_winit(&self) -> &Arc<Window> {
        match self.winit() {
            Some(window) => window,
            None => {
                log::error!(
                    "headless window dereferenced at {}",
                    std::panic::Location::caller()
                );
                panic!("a headless run has no platform window")
            }
        }
    }

    pub(crate) fn as_winit(&self) -> Option<&Arc<Window>> {
        self.winit()
    }

    pub(crate) fn request_redraw(&self) {
        if let Some(window) = self.winit() {
            window.request_redraw();
        }
    }

    pub(crate) fn is_visible(&self) -> Option<bool> {
        self.winit().and_then(|window| window.is_visible())
    }

    pub(crate) fn has_focus(&self) -> bool {
        self.winit().is_some_and(|window| window.has_focus())
    }

    pub(crate) fn scale_factor(&self) -> f64 {
        self.winit().map_or(1.0, |window| window.scale_factor())
    }

    pub(crate) fn fullscreen(&self) -> Option<Fullscreen> {
        self.winit().and_then(|window| window.fullscreen())
    }

    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        match self {
            Self::Winit(window) => window.inner_size(),
            Self::Headless(size) => *size,
        }
    }

    pub(crate) fn id(&self) -> WindowId {
        match self {
            Self::Winit(window) => window.id(),
            Self::Headless(_) => WindowId::dummy(),
        }
    }

    pub(crate) fn set_cursor_visible(&self, visible: bool) {
        if let Some(window) = self.winit() {
            window.set_cursor_visible(visible);
        }
    }

    pub(crate) fn set_ime_cursor_area(
        &self,
        position: impl Into<Position>,
        size: impl Into<Size>,
    ) {
        if let Some(window) = self.winit() {
            window.set_ime_cursor_area(position.into(), size.into());
        }
    }

    pub(crate) fn set_ime_allowed(&self, allowed: bool) {
        if let Some(window) = self.winit() {
            window.set_ime_allowed(allowed);
        }
    }

    pub(crate) fn set_fullscreen(&self, fullscreen: Option<Fullscreen>) {
        if let Some(window) = self.winit() {
            window.set_fullscreen(fullscreen);
        }
    }

    pub(crate) fn set_cursor(&self, cursor: impl Into<winit::window::Cursor>) {
        if let Some(window) = self.winit() {
            window.set_cursor(cursor);
        }
    }

    pub(crate) fn outer_size(&self) -> PhysicalSize<u32> {
        match self {
            Self::Winit(window) => window.outer_size(),
            Self::Headless(size) => *size,
        }
    }

    pub(crate) fn set_outer_position(&self, position: impl Into<Position>) {
        if let Some(window) = self.winit() {
            window.set_outer_position(position);
        }
    }

    pub(crate) fn set_maximized(&self, maximized: bool) {
        if let Some(window) = self.winit() {
            window.set_maximized(maximized);
        }
    }

    pub(crate) fn request_user_attention(&self, request: Option<winit::window::UserAttentionType>) {
        if let Some(window) = self.winit() {
            window.request_user_attention(request);
        }
    }

    pub(crate) fn set_cursor_position(
        &self,
        position: PhysicalPosition<f64>,
    ) -> Result<(), winit::error::ExternalError> {
        match self.winit() {
            Some(window) => window.set_cursor_position(position),
            // Nowhere to put a pointer without a window.
            None => Ok(()),
        }
    }

    pub(crate) fn set_cursor_grab(
        &self,
        mode: CursorGrabMode,
    ) -> Result<(), winit::error::ExternalError> {
        match self.winit() {
            Some(window) => window.set_cursor_grab(mode),
            None => Ok(()),
        }
    }

    pub(crate) fn set_visible(&self, visible: bool) {
        if let Some(window) = self.winit() {
            window.set_visible(visible);
        }
    }

    pub(crate) fn is_minimized(&self) -> Option<bool> {
        self.winit().and_then(|window| window.is_minimized())
    }

    pub(crate) fn current_monitor(&self) -> Option<MonitorHandle> {
        self.winit().and_then(|window| window.current_monitor())
    }

    /// The native window handle, where a real window provides one.
    pub(crate) fn window_handle(
        &self,
    ) -> Result<
        winit::raw_window_handle::WindowHandle<'_>,
        winit::raw_window_handle::HandleError,
    > {
        use winit::raw_window_handle::{HandleError, HasWindowHandle};

        match self.winit() {
            Some(window) => window.window_handle(),
            None => Err(HandleError::NotSupported),
        }
    }
}
