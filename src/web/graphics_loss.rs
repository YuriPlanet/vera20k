//! The browser losing the canvas's WebGL context. A phone does it when the
//! page goes to the background, when memory runs short or when its GPU process
//! is reclaimed; every texture, buffer and program dies with it. wgpu is not
//! told: the next call that touches the dead context fails ("Out of Memory"),
//! which wgpu's default handler makes a panic, and before that each upload
//! keeps its staging copy until a fence that never signals, so the page's
//! memory climbs by tens of MiB a second until the browser kills it.
//!
//! The loss is seen twice over: the canvas's `webglcontextlost` event, and
//! any wgpu error met while the context reports itself lost (the event comes
//! a task later than the first failing call). From then on the device is
//! destroyed, so every later upload, creation or submission fails at once
//! without memory, those errors are ignored, and the frame loop draws nothing
//! (`GpuContext::device_lost`). The event is cancelled so that the browser
//! restores the context; `App::recover_graphics` then builds the graphics
//! again on a new device, or hands the match to the launcher to reload.

use std::cell::{Cell, RefCell};

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// What the player is told, and the log, when the context goes.
pub(crate) const LOST_MESSAGE: &str = "the browser lost the WebGL context";

thread_local! {
    /// The device drawing on the canvas now; destroyed when the context goes.
    static DEVICE: RefCell<Option<wgpu::Device>> = const { RefCell::new(None) };
    /// When the context went (ms since the epoch); `None` while it works.
    static LOST_AT: Cell<Option<f64>> = const { Cell::new(None) };
    /// The browser gave the context back since it went.
    static RESTORED: Cell<bool> = const { Cell::new(false) };
    /// The canvas's listeners, added once for the page's life.
    static LISTENING: Cell<bool> = const { Cell::new(false) };
}

/// Watch `device`, the one the canvas draws through from now on.
pub(crate) fn watch(device: &wgpu::Device) {
    DEVICE.with_borrow_mut(|current| *current = Some(device.clone()));
    LOST_AT.set(None);
    RESTORED.set(false);
    listen_once();
    device.set_device_lost_callback(|reason, message| {
        // A destroy of ours reports itself too; only another cause is news.
        if reason != wgpu::DeviceLostReason::Destroyed {
            mark_lost(&format!("{reason:?}: {message}"));
        }
    });
    let logged = std::sync::atomic::AtomicBool::new(false);
    device.on_uncaptured_error(std::sync::Arc::new(move |error: wgpu::Error| {
        if lost().is_none() && context_lost() {
            mark_lost(&format!("{error}"));
        }
        if lost().is_none() {
            // As wgpu's default handler does before a loss.
            log::error!("Handling wgpu errors as fatal by default");
            panic!("wgpu error: {error}\n");
        }
        if !logged.swap(true, std::sync::atomic::Ordering::Relaxed) {
            log::warn!("Ignoring wgpu errors after the WebGL context was lost, the first: {error}");
        }
    }));
}

/// The message once the context is lost; `None` while it works.
pub(crate) fn lost() -> Option<&'static str> {
    LOST_AT.get().map(|_| LOST_MESSAGE)
}

/// How long the context has been gone, in milliseconds.
pub(crate) fn lost_for_ms() -> Option<f64> {
    LOST_AT.get().map(|at| js_sys::Date::now() - at)
}

/// Whether the browser has given the context back since it went.
pub(crate) fn restored() -> bool {
    RESTORED.get()
}

fn mark_lost(cause: &str) {
    if LOST_AT.get().is_some() {
        return;
    }
    LOST_AT.set(Some(js_sys::Date::now()));
    log::error!("Graphics lost ({LOST_MESSAGE}): {cause}");
    // Fail every later upload at once rather than queue it on the dead context.
    if let Some(device) = DEVICE.with_borrow(Clone::clone) {
        device.destroy();
    }
}

/// The canvas's WebGL context reports itself lost (`isContextLost`).
fn context_lost() -> bool {
    let canvas = crate::web::canvas();
    let Ok(Some(context)) = canvas.get_context("webgl2") else {
        return false;
    };
    js_sys::Reflect::get(&context, &"isContextLost".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .and_then(|f| f.call0(&context).ok())
        .and_then(|lost| lost.as_bool())
        .unwrap_or(false)
}

fn listen_once() {
    if LISTENING.replace(true) {
        return;
    }
    let canvas = crate::web::canvas();
    let lost = Closure::<dyn FnMut(web_sys::Event)>::new(|event: web_sys::Event| {
        // Without this the browser never gives the context back.
        event.prevent_default();
        mark_lost("webglcontextlost");
    });
    let restored = Closure::<dyn FnMut(web_sys::Event)>::new(|_event: web_sys::Event| {
        log::info!("The browser restored the WebGL context");
        RESTORED.set(true);
    });
    let _ = canvas.add_event_listener_with_callback("webglcontextlost", lost.as_ref().unchecked_ref());
    let _ =
        canvas.add_event_listener_with_callback("webglcontextrestored", restored.as_ref().unchecked_ref());
    // The canvas lives as long as the page.
    lost.forget();
    restored.forget();
}
