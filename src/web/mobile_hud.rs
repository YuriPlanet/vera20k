//! The browser's touch HUD (experiment): the interface a page draws over the
//! game canvas in place of the sidebar and the command bar on a phone or
//! tablet. The page owns the overlay and decides when to use it; the engine
//! only offers four calls (docs/en/wasm.md "Touch HUD"):
//!
//! - [`set_touch_hud`] before a launch switches the match to the touch
//!   layout and gestures (`app::mobile_hud`);
//! - [`touch_hud_state`] returns what the overlay shows, as JSON;
//! - [`touch_hud_picture`] hands over a cameo for its production cards;
//! - [`touch_hud_command`] queues one press, as JSON, which the app applies
//!   through the same input owners the sidebar, the command bar and the keys
//!   use. The overlay never reaches the simulation itself.

use crate::touch_hud::{self, Picture};
use wasm_bindgen::prelude::*;

/// Play the next launches with the page's touch HUD. Call this before a launch.
#[wasm_bindgen]
pub fn set_touch_hud(on: bool) {
    touch_hud::set_active(on);
}

/// What the overlay shows, as JSON. Empty while the touch HUD is off.
#[wasm_bindgen]
pub fn touch_hud_state() -> String {
    touch_hud::state()
}

/// Queue one overlay press for the game thread.
#[wasm_bindgen]
pub fn touch_hud_command(json: String) {
    if touch_hud::queue(json) {
        super::host::wake();
    }
}

/// A cameo as {width, height, data}; null while pending, undefined if absent.
#[wasm_bindgen]
pub fn touch_hud_picture(id: String) -> JsValue {
    match touch_hud::picture(id, |width, height, rgba| {
        let object = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&object, &"width".into(), &width.into());
        let _ = js_sys::Reflect::set(&object, &"height".into(), &height.into());
        let data = js_sys::Uint8ClampedArray::from(rgba);
        let _ = js_sys::Reflect::set(&object, &"data".into(), &data);
        object
    }) {
        Picture::Pending => JsValue::NULL,
        Picture::Missing => JsValue::UNDEFINED,
        Picture::Ready(object) => object.into(),
    }
}
