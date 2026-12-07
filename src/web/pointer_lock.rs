//! The browser's Pointer Lock API for the Lock Cursor option
//! (`PlatformState::apply_cursor_confinement`). The page holds the pointer;
//! `OsPointer` moves the game's cursor from the mouse's motion meanwhile.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/web/pointer_lock.js")]
extern "C" {
    #[wasm_bindgen(js_name = pointerLockSupported)]
    fn pointer_lock_supported(canvas: &web_sys::HtmlCanvasElement) -> bool;
    #[wasm_bindgen(js_name = pointerLocked)]
    fn pointer_locked(canvas: &web_sys::HtmlCanvasElement) -> bool;
    #[wasm_bindgen(js_name = requestPointerLock)]
    fn request_pointer_lock(canvas: &web_sys::HtmlCanvasElement);
    #[wasm_bindgen(js_name = exitPointerLock)]
    fn exit_pointer_lock(canvas: &web_sys::HtmlCanvasElement);
}

/// Whether this browser can lock the pointer: not iPhone or iPad, whose
/// WebKit lacks `document.exitPointerLock`.
pub(crate) fn supported() -> bool {
    pointer_lock_supported(&super::canvas())
}

/// Whether the game's canvas holds the pointer now. The browser lets go on
/// its own (Escape, switching tabs), so this is read, never remembered.
pub(crate) fn locked() -> bool {
    pointer_locked(&super::canvas())
}

/// Ask for the lock. It only takes inside a click or key press; the browser
/// refuses it otherwise and the next click in the game asks again.
pub(crate) fn request() {
    request_pointer_lock(&super::canvas());
}

/// Let the pointer go, when the canvas holds it.
pub(crate) fn release() {
    exit_pointer_lock(&super::canvas());
}
