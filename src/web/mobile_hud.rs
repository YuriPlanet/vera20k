//! The browser's touch HUD (experiment): a page overlay that stands in for
//! the sidebar and the command bar on a phone or tablet.
//!
//! `mobile_hud.js` builds the overlay over the canvas when the page has a
//! coarse pointer (or `?hud=1`). The overlay sends each button press here as
//! a JSON line ([`take_command`]); the app applies it through the same input
//! owners the sidebar, the command bar and the hotkeys use
//! (`app::mobile_hud`), and publishes what the overlay shows
//! ([`publish`]). The overlay never reaches the simulation itself.

use std::cell::RefCell;
use std::collections::VecDeque;

use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/web/mobile_hud.js")]
extern "C" {
    #[wasm_bindgen(js_name = mobileHudWanted)]
    fn mobile_hud_wanted() -> bool;
    #[wasm_bindgen(js_name = mountMobileHud)]
    fn mount_mobile_hud(canvas: &web_sys::HtmlCanvasElement, send: &js_sys::Function);
    #[wasm_bindgen(js_name = updateMobileHud)]
    fn update_mobile_hud(state: &str);
    #[wasm_bindgen(js_name = unmountMobileHud)]
    fn unmount_mobile_hud();
}

#[derive(Default)]
struct Bridge {
    active: bool,
    commands: VecDeque<String>,
    /// Keeps the overlay's send callback alive while it is mounted.
    send: Option<Closure<dyn FnMut(String)>>,
}

thread_local! {
    static BRIDGE: RefCell<Bridge> = RefCell::new(Bridge::default());
}

/// Mount the overlay over `canvas` when the page wants it. Runs once per
/// launch, before the first frame, so the match layout already knows.
pub(crate) fn mount(canvas: &web_sys::HtmlCanvasElement) {
    if !mobile_hud_wanted() {
        return;
    }
    let send = Closure::<dyn FnMut(String)>::new(|line: String| {
        BRIDGE.with(|bridge| bridge.borrow_mut().commands.push_back(line));
        super::wake();
    });
    mount_mobile_hud(canvas, send.as_ref().unchecked_ref());
    BRIDGE.with(|bridge| {
        let mut bridge = bridge.borrow_mut();
        bridge.active = true;
        bridge.send = Some(send);
    });
    log::info!("Touch HUD mounted");
}

pub(crate) fn unmount() {
    let was = BRIDGE.with(|bridge| {
        let mut bridge = bridge.borrow_mut();
        let was = bridge.active;
        *bridge = Bridge::default();
        was
    });
    if was {
        unmount_mobile_hud();
    }
}

/// Whether the overlay replaces the sidebar and the command bar.
pub(crate) fn active() -> bool {
    BRIDGE.with(|bridge| bridge.borrow().active)
}

/// The overlay's next command, oldest first.
pub(crate) fn take_command() -> Option<String> {
    BRIDGE.with(|bridge| bridge.borrow_mut().commands.pop_front())
}

/// Hand the overlay what it shows.
pub(crate) fn publish(state: &str) {
    if active() {
        update_mobile_hud(state);
    }
}
