//! The browser page the renderer draws on, and what the client's browser host
//! (`web`) hands it: the game canvas, the package's files and the state of the
//! worker pool. They live here, below the host, because the renderer reads
//! them; `web` installs and notes them.

use std::cell::RefCell;
use wasm_bindgen::prelude::*;

// A thread-local because the canvas is a `!Send` JS handle that lives on the
// browser's main thread, the only thread that runs the host's exports and
// `App`. `web::start` installs it and `web::engine_exited` clears it.
thread_local! {
    static CANVAS: RefCell<Option<web_sys::HtmlCanvasElement>> = const { RefCell::new(None) };
}

/// Install or clear the page's game canvas.
pub fn set_canvas(canvas: Option<web_sys::HtmlCanvasElement>) {
    CANVAS.with(|slot| *slot.borrow_mut() = canvas);
}

/// The page's game canvas, installed before the app runs.
pub fn canvas() -> web_sys::HtmlCanvasElement {
    CANVAS.with(|slot| {
        slot.borrow()
            .as_ref()
            .expect("browser canvas installed before App")
            .clone()
    })
}

// The snippet lives in pkg/snippets/<crate>-<hash>/. Resolve beside the
// bindings even when a launcher serves its own page at another URL.
#[wasm_bindgen(
    inline_js = "export async function veraFetchPackageFile(path, revalidate) {
    const url = new URL(`../../${path}`, import.meta.url);
    const response = await fetch(url, revalidate ? {cache: 'no-cache'} : undefined);
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    return new Uint8Array(await response.arrayBuffer());
}"
)]
extern "C" {
    #[wasm_bindgen(js_name = veraFetchPackageFile)]
    pub fn fetch_package_file(path: &str, revalidate: bool) -> js_sys::Promise;
}

/// The worker pool the browser build starts for a tick's parallel work, and
/// a panic on one of its workers or the simulation worker
/// (`web::sim_worker`, docs/en/sim-thread.md, "The browser").
#[cfg(feature = "wasm-threads")]
pub mod pool {
    use wasm_bindgen::prelude::*;

    /// The first panic or trap that ended a worker, for the main thread to
    /// raise. Filling it never waits, as the main thread may fill it too.
    static WORKER_PANIC: crate::util::sync::OnceLock<String> = crate::util::sync::OnceLock::new();

    /// Whether the pool `initThreadPool` starts runs on Web Workers, so this
    /// thread can hand it work and go on. Without that pool rayon runs its work
    /// on the thread that first asked for it, this one, which would wait for it
    /// in vain. Ask only after the host has awaited `initThreadPool`:
    /// `current_num_threads` builds the global pool if the host did not, and
    /// rayon-core then makes this thread its only worker.
    pub fn pool_started() -> bool {
        cross_origin_isolated()
            && rayon::current_num_threads() > 0
            && rayon::current_thread_index().is_none()
    }

    /// Whether the page is cross-origin isolated, which shared memory needs.
    pub fn cross_origin_isolated() -> bool {
        js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("crossOriginIsolated"))
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
    }

    /// The first panic or trap noted on a worker ([`note_worker_panic`]).
    pub fn worker_panic() -> Option<&'static str> {
        WORKER_PANIC.get().map(String::as_str)
    }

    /// From the panic hook on a worker, or the worker's script after a trap.
    /// Wasm panics abort, so a worker that stops never sends its tick back; its
    /// message waits here instead.
    pub fn note_worker_panic(error: &str) {
        let _ = WORKER_PANIC.set(error.to_owned());
    }

    /// Panic on this thread, as the hook reports to the host, if a worker has:
    /// the simulation worker, or a pool worker running part of its tick.
    pub fn raise_worker_panic() {
        if let Some(error) = WORKER_PANIC.get() {
            panic!("The simulation stopped on a worker: {error}");
        }
    }
}
