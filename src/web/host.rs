//! Leaf browser host callback slots shared by lower client layers
//! (`external_launch`, `options_profile`, `match_diagnostics`) without
//! depending on `web.rs`'s top-level `App` entry points.

use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;

thread_local! {
    static STATUS: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    static REPLAY: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
    static WAKE: RefCell<Option<winit::event_loop::EventLoopProxy<()>>> = const { RefCell::new(None) };
    /// The Lock Cursor option the page sets (`set_lock_cursor_override`).
    static LOCK_CURSOR_OVERRIDE: Cell<Option<bool>> = const { Cell::new(None) };
}

pub(crate) fn set_wake_proxy(proxy: winit::event_loop::EventLoopProxy<()>) {
    WAKE.with(|slot| *slot.borrow_mut() = Some(proxy));
}

pub(crate) fn clear_wake_proxy() {
    WAKE.with(|slot| slot.borrow_mut().take());
}

/// Run the event loop's next pass now, even while it waits.
pub(crate) fn wake() {
    WAKE.with(|slot| {
        if let Some(proxy) = slot.borrow().as_ref() {
            let _ = proxy.send_event(());
        }
    });
}

pub(crate) fn set_status_callback(callback: js_sys::Function) {
    STATUS.with(|slot| *slot.borrow_mut() = Some(callback));
}

pub(crate) fn status(message: &str) {
    let callback = STATUS.with(|slot| slot.borrow().clone());
    if let Some(callback) = callback {
        let _ = callback.call1(&JsValue::NULL, &message.into());
    }
}

pub(crate) fn set_lock_cursor_override(on: Option<bool>) {
    LOCK_CURSOR_OVERRIDE.with(|slot| slot.set(on));
}

pub(crate) fn lock_cursor_override() -> Option<bool> {
    LOCK_CURSOR_OVERRIDE.with(Cell::get)
}

pub(crate) fn set_replay_callback(callback: js_sys::Function) {
    REPLAY.with(|slot| *slot.borrow_mut() = Some(callback));
}

pub(crate) fn has_replay_callback() -> bool {
    REPLAY.with(|slot| slot.borrow().is_some())
}

pub(crate) fn hand_over_replay(name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    // Release the slot before calling user JS, which may register a callback.
    let Some(callback) = REPLAY.with(|slot| slot.borrow().clone()) else {
        return Ok(());
    };
    callback
        .call2(
            &JsValue::NULL,
            &name.into(),
            &js_sys::Uint8Array::from(bytes),
        )
        .map_err(|error| anyhow::anyhow!("Host replay callback failed: {error:?}"))?;
    Ok(())
}
