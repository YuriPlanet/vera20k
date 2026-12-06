//! The OS pointer over the game window: the player's cursor lock, whether
//! the pointer is over the client area, and the system arrow.
//!
//! Presentation-only: never serialized or read by the deterministic
//! simulation.

use super::PlatformState;

/// The OS pointer's state over the game window.
pub(crate) struct OsPointer {
    /// Whether the OS cursor is clipped to the window rectangle
    /// edge-scroll lock), so it cannot leave the game while the player scrolls
    /// the map. Off until startup copies the player's saved `LockCursor`
    /// choice (off by default); the cursor-lock hotkey flips it,
    /// and `apply_cursor_confinement` re-applies it on every focus regain because
    /// the OS drops the clip on alt-tab.
    confined: bool,
    /// Whether the last confinement call actually holds the OS pointer in the
    /// client area: `ClipCursor` on Windows, an accepted Confined grab
    /// elsewhere. winit 0.30.12 refuses Confined on macOS and pure Wayland, so
    /// there the pointer stays free while `confined` is on. Only the
    /// confinement calls below write it.
    held: bool,
    /// Whether the OS pointer is inside the window's client area, from winit's
    /// enter/leave edges. Outside it the system owns the pointer — the title bar
    /// and resize border need the system arrow, which `DefWindowProc` installs
    /// for every non-client `WM_SETCURSOR` hit — so VERA draws no mouse.shp
    /// there and asks for a visible OS cursor. A clipped (`confined`)
    /// pointer cannot leave, so this only moves while the lock is off.
    in_client: bool,
    /// The last visibility handed to `Window::set_cursor_visible`, so a steady
    /// frame does not re-issue it. winit's call is not free on Windows: it runs
    /// `refresh_os_cursor`, which clears any OS cursor clip winit does not itself
    /// own, so repeating it per frame would tear the cursor lock down every
    /// frame. `input::hardware_cursor` issues it and re-asserts the clip after
    /// each transition.
    os_cursor_visible: Option<bool>,
    /// Whether the game holds one app-wide `NSCursor` hide. AppKit counts
    /// hides for the whole app, so the one pointer pairs each hide with
    /// exactly one unhide (`set_arrow_hidden`).
    #[cfg(target_os = "macos")]
    arrow_hidden: bool,
    /// The browser's lock (`web::pointer_lock`) takes the whole pointer: its
    /// position stops where the lock began, and the game's cursor follows the
    /// mouse's motion instead. The last position the pointer reported,
    /// unlocked, in window pixels: where the game's cursor starts under a lock.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    window_position: (f64, f64),
    /// The game's cursor while the page holds the pointer, in window pixels;
    /// `None` while it does not.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    locked_position: Option<(f64, f64)>,
    /// Whether a match is on screen. The browser's lock takes the whole
    /// pointer, which the menus and the page around them need back, so it
    /// holds only during a match.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    in_match: bool,
}

impl Default for OsPointer {
    fn default() -> Self {
        Self {
            confined: false,
            held: false,
            in_client: true,
            os_cursor_visible: None,
            #[cfg(target_os = "macos")]
            arrow_hidden: false,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            window_position: (0.0, 0.0),
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            locked_position: None,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            in_match: false,
        }
    }
}

impl OsPointer {
    /// Whether the player's cursor lock is on.
    pub(crate) fn confined(&self) -> bool {
        self.confined
    }

    /// Whether the last confinement call holds the OS pointer in the client
    /// area.
    pub(crate) fn held(&self) -> bool {
        self.held
    }

    /// Whether the OS pointer is over the window's client area.
    pub(crate) fn in_client(&self) -> bool {
        self.in_client
    }

    /// The last visibility handed to `Window::set_cursor_visible`; `None`
    /// before the first.
    pub(crate) fn os_cursor_visible(&self) -> Option<bool> {
        self.os_cursor_visible
    }

    /// Startup's copy of the player's saved cursor-lock choice; the first
    /// focus applies it.
    pub(crate) fn restore_lock(&mut self, on: bool) {
        self.confined = on;
    }

    /// winit's enter edge: the pointer is over the drawable region again.
    pub(crate) fn enter_client(&mut self) {
        self.in_client = true;
    }

    /// winit's leave edge: the pointer is on the title bar, the resize
    /// border or off the window.
    pub(crate) fn leave_client(&mut self) {
        self.in_client = false;
    }

    /// Hide or show the system arrow for the whole app (macOS).
    #[cfg(target_os = "macos")]
    pub(crate) fn set_arrow_hidden(&mut self, hidden: bool) {
        crate::app::input::mac_pointer::set_arrow_hidden(&mut self.arrow_hidden, hidden);
    }
}

impl PlatformState {
    /// Whether the game owns the pointer and draws mouse.shp for it: the
    /// pointer is over the client area of the active window. Over an inactive
    /// window the system draws its own arrow there (macOS applies a window's
    /// cursor only while it is key), so mouse.shp beside it would be a second
    /// cursor. Presentation-only.
    pub(crate) fn owns_pointer(&self) -> bool {
        self.pointer.in_client && self.focus.window_active()
    }

    /// Whether the OS pointer is held in the client area of the active
    /// window, so a zoomed match clamps each movement to the frame
    /// (`MatchInputState::set_cursor_from_window`).
    pub(crate) fn confines_pointer(&self) -> bool {
        self.pointer.held && self.focus.window_active()
    }

    /// The Options page's Lock Cursor box: take the player's choice and
    /// apply it now.
    pub(crate) fn choose_cursor_lock(&mut self, on: bool) {
        self.pointer.confined = on;
        self.apply_cursor_confinement();
    }

    /// The cursor lock (`OsPointer::confined`) clips the OS pointer to the window rectangle ('s
    /// edge-scroll lock), so it cannot leave the game while the player scrolls the
    /// map. The clip needs the game in front: a window that starts behind the
    /// launching terminal never receives a focus edge, so an unconditional
    /// `ClipCursor` would trap the pointer inside a window the player cannot see.
    /// The OS drops the clip on focus loss (alt-tab), so callers re-apply this on
    /// every focus regain. A platform that cannot confine (some Wayland setups)
    /// logs and leaves the cursor free rather than failing the frame.
    pub(crate) fn apply_cursor_confinement(&mut self) {
        self.apply_cursor_confinement_impl(true);
    }

    /// Keep the player's cursor-lock choice alive every frame clips
    /// continuously). `ClipCursor` is a *system-wide* setting the OS drops on
    /// focus loss or the Windows key, so a one-shot apply silently stops working
    /// mid-session. While the lock is on and the window is focused we re-assert the
    /// clip each frame; while it is in the background we leave the pointer alone so
    /// we never trap it inside another application. A cleared lock always releases.
    /// Silent (no per-frame log spam), and a no-op once the OS clip already matches
    /// what the player chose, so re-asserting per frame issues no `ClipCursor` call.
    pub(crate) fn reassert_cursor_confinement(&mut self) {
        if !self.focus.window_active() && self.pointer.confined {
            // Backgrounded: don't fight other apps; Focused(false) already released.
            return;
        }
        self.apply_cursor_confinement_impl(false);
    }

    fn apply_cursor_confinement_impl(&mut self, verbose: bool) {
        // Windows: clip to the client rectangle with the Win32 ClipCursor API.
        // winit's own grab path is deliberately not used here: `refresh_os_cursor`
        // clips a hidden cursor to a one-pixel box at the client centre
        // (winit window_state.rs, to keep the pointer off the taskbar), and VERA
        // hides the OS arrow whenever it draws mouse.shp, so `CursorGrabMode::Confined`
        // pins the pointer in place instead. Clipping the client rect directly is the
        // reliable form of the same thing.
        #[cfg(target_os = "windows")]
        {
            use raw_window_handle::RawWindowHandle;
            use std::ffi::c_void;
            use windows_sys::Win32::Foundation::{POINT, RECT};
            use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                ClipCursor, GetClientRect, GetForegroundWindow,
            };
            let handle = match self.window.window_handle() {
                Ok(h) => h,
                Err(err) => {
                    if verbose {
                        log::warn!("cursor confinement: no window handle ({err})");
                    }
                    self.pointer.held = false;
                    return;
                }
            };
            let RawWindowHandle::Win32(w) = handle.as_raw() else {
                self.pointer.held = false;
                return;
            };
            let hwnd = w.hwnd.get() as *mut c_void;
            // The z-order truth: winit need not deliver a focus edge to a window
            // that starts behind its launcher, which would leave
            // `WindowFocus::window_active` at its "starts true" default and trap the pointer
            // inside a window the player cannot see.
            // SAFETY: GetForegroundWindow takes no arguments; only its handle is compared.
            let window_foreground = unsafe { GetForegroundWindow() } == hwnd;
            let mut rect: RECT = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            // SAFETY: `hwnd` is winit's live window, and `rect`, `tl` and `br` are
            // live locals the calls write.
            unsafe {
                // Clip the *client* area, not the whole window: GetWindowRect would
                // include the title bar and the resize border, so the pointer could
                // still wander onto them. GetClientRect gives the drawable region in
                // window-local coords; ClientToScreen maps its corners into screen
                // space for ClipCursor. Both are in the same DPI-aware physical
                // pixels, so the rect matches what ClipCursor expects.
                GetClientRect(hwnd, &mut rect);
                let mut tl = POINT {
                    x: rect.left,
                    y: rect.top,
                };
                let mut br = POINT {
                    x: rect.right,
                    y: rect.bottom,
                };
                ClientToScreen(hwnd, &mut tl);
                ClientToScreen(hwnd, &mut br);
                // Clip to the *exact* client rectangle — do NOT inset. The game's
                // edge-scroll trigger is a one-pixel at-edge band (camera.rs
                // `edge_scroll_intent`: `x<=0 || x>=view_w-1 || y<=0 || y>=view_h-1`),
                // so the pointer must be able to reach the outer pixel
                // (x=0 / x=view_w-1). Insetting even 1px pins the pointer at
                // [1, view_w-2] and silently kills edge scrolling on all four sides.
                // The system arrow the clip edge used to expose is not suppressed
                // here. The OS arrow image has one owner,
                // `show_os_cursor_only_without_game_cursor`, and nothing re-asserts an
                // arrow inside the client area: Winit registers the window class with
                // a null cursor, so `DefWindowProc` has no arrow to restore for a
                // client hit. The validity check below still guards tiny windows from
                // an inverted rect.
                let clip = RECT {
                    left: tl.x,
                    top: tl.y,
                    right: br.x,
                    bottom: br.y,
                };
                // A not-yet-laid-out window reports a zero/empty client; clipping to
                // it would pin the pointer in place ("mouse won't move"), so defer
                // until the window has real geometry. The per-frame reassert picks it
                // up automatically once the window is sized.
                if clip.right <= clip.left || clip.bottom <= clip.top {
                    if verbose {
                        log::info!(
                            "cursor confinement: client rect not ready ({},{},{},{}), deferring",
                            clip.left,
                            clip.top,
                            clip.right,
                            clip.bottom
                        );
                    }
                    self.pointer.held = false;
                    return;
                }
                // Only issue a call when the clip actually changes. Re-issuing
                // `ClipCursor` on a steady frame floods the queue with
                // `WM_MOUSEMOVE` (winit guards the same way in `refresh_os_cursor`),
                // and each spurious move re-runs the enter/leave bookkeeping that
                // decides who owns the pointer image.
                let wanted = if cursor_clip_wanted(self.pointer.confined, window_foreground) {
                    Some((clip.left, clip.top, clip.right, clip.bottom))
                } else {
                    None
                };
                if current_cursor_clip() == wanted {
                    self.pointer.held = wanted.is_some();
                    return;
                }
                if verbose {
                    log::info!(
                        "cursor confinement: clipping to client ({},{},{},{}) confined={} foreground={}",
                        clip.left,
                        clip.top,
                        clip.right,
                        clip.bottom,
                        self.pointer.confined,
                        window_foreground
                    );
                }
                let ok = if wanted.is_some() {
                    ClipCursor(&clip)
                } else {
                    ClipCursor(std::ptr::null())
                };
                if ok == 0 && verbose {
                    log::warn!("cursor confinement: ClipCursor failed");
                }
                self.pointer.held = wanted.is_some() && ok != 0;
            }
        }
        // macOS: winit 0.30 refuses a Confined grab there, so the lock is VERA's
        // own: `hold_pointer_in_window` puts the pointer back each time it
        // leaves the client area of the active window.
        #[cfg(target_os = "macos")]
        {
            let _ = verbose;
            self.pointer.held =
                cursor_clip_wanted(self.pointer.confined, self.focus.window_active());
        }
        // The browser cannot confine the pointer, only take it whole (Pointer
        // Lock); the game then moves its own cursor (`move_locked_cursor`). The
        // lock takes only inside a click or key press, so the per-frame re-assert
        // never asks for it: an explicit choice, a focus regain or a click in the
        // game does (`relock_cursor_on_click`). The browser lets go on its own
        // (Escape, another tab), so `held` is read back from the page each time.
        // Off on iPhone and iPad (`web::pointer_lock::supported`) and under the
        // touch overlay, and outside a match (`follow_browser_match`).
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            use crate::web::pointer_lock;
            let wanted = cursor_clip_wanted(self.pointer.confined, self.focus.window_active())
                && self.pointer.in_match
                && !crate::app::mobile_hud::active()
                && pointer_lock::supported();
            let locked = pointer_lock::locked();
            if !wanted {
                if locked {
                    pointer_lock::release();
                }
            } else if !locked && verbose {
                pointer_lock::request();
            }
            self.pointer.held = wanted && locked;
        }
        // Other platforms: use winit's Confined grab. On X11 this confines the
        // pointer to the window; on pure Wayland cursor confinement is unsupported
        // and set_cursor_grab returns an error, which we log and tolerate so the
        // frame is never blocked.
        #[cfg(not(any(
            target_os = "windows",
            target_os = "macos",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )))]
        {
            use winit::window::CursorGrabMode;
            // Other backends expose focus through winit's activation edges; a
            // backgrounded window must leave the pointer free for other apps.
            let wanted = cursor_clip_wanted(self.pointer.confined, self.focus.window_active());
            let mode = if wanted {
                CursorGrabMode::Confined
            } else {
                CursorGrabMode::None
            };
            let grabbed = self.window.set_cursor_grab(mode);
            if let Err(err) = &grabbed {
                if verbose {
                    log::warn!("cursor confinement unavailable on this platform: {err:#}");
                }
            }
            self.pointer.held = wanted && grabbed.is_ok();
        }
    }

    /// Show or hide the system arrow over the window. On macOS winit hides it
    /// only through the window's cursor rectangle, which AppKit applies while the
    /// window is key and the pointer has moved since, so after a focus change, a
    /// full-screen switch or a visit to the title bar the arrow can stand next to
    /// mouse.shp; the app-wide `NSCursor` hide holds it hidden regardless.
    /// Presentation-only.
    pub(crate) fn set_os_cursor_visible(&mut self, visible: bool) {
        self.pointer.os_cursor_visible = Some(visible);
        self.window.set_cursor_visible(visible);
        #[cfg(target_os = "macos")]
        self.pointer.set_arrow_hidden(!visible);
    }

    /// Re-read whether the pointer is over the client area when the window
    /// becomes active. macOS reports leaving and entering only on movement, so a
    /// window activated with the pointer elsewhere (a Dock click, Cmd-Tab) would
    /// otherwise keep the last answer and hide the arrow away from the game.
    pub(crate) fn refresh_pointer_in_client(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(pointer) = crate::app::input::mac_pointer::pointer_in_view(&self.window) {
            self.pointer.in_client = pointer.inside();
        }
    }

    /// Drop the OS cursor clip entirely. Called on focus loss so alt-tab releases
    /// the pointer instead of leaving it trapped over the game window (
    /// behaviour). Presentation-only.
    pub(crate) fn release_cursor_confinement(&mut self) {
        self.pointer.held = false;
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::UI::WindowsAndMessaging::ClipCursor;
            // SAFETY: a null rectangle is ClipCursor's documented release.
            unsafe {
                ClipCursor(std::ptr::null());
            }
        }
        // The browser lets go of a locked pointer itself when the page loses
        // the focus (`apply_cursor_confinement_impl`).
        #[cfg(not(any(
            target_os = "windows",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )))]
        {
            // Best-effort: releasing an already-free grab can error on some
            // compositors (pure Wayland), which we tolerate so the per-frame
            // re-assert path never spams the log.
            let _ = self
                .window
                .set_cursor_grab(winit::window::CursorGrabMode::None);
        }
    }

    /// Lock the cursor again on a click over the active window's client area,
    /// when the player's Lock Cursor choice is on but the lock key freed it.
    /// Presentation-only.
    pub(crate) fn relock_cursor_on_click(&mut self, lock_cursor: bool) {
        if lock_cursor && !self.pointer.confined && self.owns_pointer() {
            self.pointer.confined = true;
            self.apply_cursor_confinement();
        }
        // The browser lets go of a locked pointer by itself (Escape, another
        // tab) while the lock stays chosen; a click in the game, which the
        // browser accepts a lock from, asks again. No click, no recapture.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if self.pointer.confined && !self.pointer.held && self.owns_pointer() {
            self.apply_cursor_confinement();
        }
    }

    /// Whether a match is on screen, each frame before the re-assert. A match
    /// coming on screen asks for the lock once, which the browser grants only
    /// close after a click or key press; otherwise the first click in the match
    /// does (`relock_cursor_on_click`). Leaving the match lets go.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn follow_browser_match(&mut self, in_match: bool) {
        if self.pointer.in_match == in_match {
            return;
        }
        self.pointer.in_match = in_match;
        self.apply_cursor_confinement();
    }

    /// A pointer position from the browser, in window pixels. While the page
    /// holds the pointer the browser keeps reporting where the lock began, so
    /// the game's cursor stays where the mouse's motion took it
    /// (`move_locked_cursor`); unlocked, the position is the pointer's own.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn browser_cursor_position(
        &mut self,
        position: winit::dpi::PhysicalPosition<f64>,
    ) -> winit::dpi::PhysicalPosition<f64> {
        if crate::web::pointer_lock::locked() {
            let (x, y) = *self
                .pointer
                .locked_position
                .get_or_insert(self.pointer.window_position);
            winit::dpi::PhysicalPosition::new(x, y)
        } else {
            self.pointer.locked_position = None;
            self.pointer.window_position = (position.x, position.y);
            position
        }
    }

    /// The mouse's motion while the page holds the pointer, in physical
    /// pixels: move the game's cursor, kept inside the window as a confined
    /// pointer is. `None` while the page does not hold it.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn move_locked_cursor(
        &mut self,
        (dx, dy): (f64, f64),
    ) -> Option<winit::dpi::PhysicalPosition<f64>> {
        if !crate::web::pointer_lock::locked() {
            return None;
        }
        let size = self.window.inner_size();
        let (x, y) = self
            .pointer
            .locked_position
            .unwrap_or(self.pointer.window_position);
        let moved = (
            (x + dx).clamp(0.0, f64::from(size.width.saturating_sub(1))),
            (y + dy).clamp(0.0, f64::from(size.height.saturating_sub(1))),
        );
        self.pointer.locked_position = Some(moved);
        Some(winit::dpi::PhysicalPosition::new(moved.0, moved.1))
    }

    /// Flip the window cursor lock  and re-apply it immediately.
    /// Bound to the runtime cursor-lock hotkey; never part of the sim or replay.
    pub(crate) fn toggle_cursor_confinement(&mut self) {
        self.pointer.confined = !self.pointer.confined;
        self.apply_cursor_confinement();
        log::info!(
            "cursor confinement {}",
            if self.pointer.confined {
                "enabled"
            } else {
                "disabled"
            }
        );
    }
}

/// The OS pointer clip this thread currently holds, as `(left, top, right,
/// bottom)` in screen pixels, or `None` when the pointer is free.
/// `ClipCursor(NULL)` does not clear the clip to nothing: it resets it to the
/// window station's desktop, which is the virtual-screen union, so that value
/// reads back as "free".
#[cfg(target_os = "windows")]
fn current_cursor_clip() -> Option<(i32, i32, i32, i32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClipCursor, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `rect` is a live local RECT for GetClipCursor to write; the
    // metric reads take no pointers.
    unsafe {
        if GetClipCursor(&mut rect) == 0 {
            return None;
        }
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let right = left + GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let bottom = top + GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if (rect.left, rect.top, rect.right, rect.bottom) == (left, top, right, bottom) {
            None
        } else {
            Some((rect.left, rect.top, rect.right, rect.bottom))
        }
    }
}

/// Whether the player's lock should hold the OS pointer right now. The clip is
/// a system-wide setting, so it may only stand while the game window owns the
/// foreground; a window launched behind the caller must leave the pointer free.
/// The browser's lock follows the same rule.
fn cursor_clip_wanted(cursor_confined: bool, window_foreground: bool) -> bool {
    cursor_confined && window_foreground
}

#[cfg(all(test, tests_app))]
mod tests {
    /// A window launched behind its caller never sees a focus edge; the lock
    /// must not hold the system pointer inside that non-foreground window.
    #[test]
    fn cursor_clip_stands_only_while_the_game_is_in_front() {
        assert!(super::cursor_clip_wanted(true, true));
        assert!(!super::cursor_clip_wanted(true, false));
        assert!(!super::cursor_clip_wanted(false, true));
        assert!(!super::cursor_clip_wanted(false, false));
    }
}
