//! The browser's touch HUD (experiment): the interface a page draws over the
//! game canvas in place of the sidebar and the command bar on a phone or
//! tablet. The page owns the overlay and decides when to use it; the engine
//! only offers four calls (docs/wasm.md "Touch HUD"):
//!
//! - [`set_touch_hud`] before a launch switches the match to the touch
//!   layout and gestures (`app::mobile_hud`);
//! - [`touch_hud_state`] returns what the overlay shows, as JSON;
//! - [`touch_hud_picture`] hands over a cameo for its production cards;
//! - [`touch_hud_command`] queues one press, as JSON, which the app applies
//!   through the same input owners the sidebar, the command bar and the keys
//!   use. The overlay never reaches the simulation itself.

use std::cell::RefCell;
use std::collections::VecDeque;

use wasm_bindgen::prelude::*;

/// The JSON's `v`: raised when a field or a command changes meaning.
pub(crate) const PROTOCOL: u32 = 1;

#[derive(Default)]
struct Bridge {
    active: bool,
    commands: VecDeque<String>,
    state: String,
    /// Cameos drawn for the page, by type or superweapon id: `None` while
    /// one has none.
    pictures: std::collections::HashMap<String, Option<(u32, u32, Vec<u8>)>>,
    /// Ids the page asked for that are not drawn yet.
    wanted: Vec<String>,
}

thread_local! {
    static BRIDGE: RefCell<Bridge> = RefCell::new(Bridge::default());
}

/// Play the next launches with the page's touch HUD: the radar alone over a
/// full-screen battlefield, no command bar, and a lone finger's drag panning
/// the camera. Call it before `start_spawn`/`start_game`.
#[wasm_bindgen]
pub fn set_touch_hud(on: bool) {
    BRIDGE.with(|bridge| {
        let mut bridge = bridge.borrow_mut();
        bridge.active = on;
        bridge.commands.clear();
        bridge.state.clear();
        bridge.pictures.clear();
        bridge.wanted.clear();
    });
}

/// What the overlay shows, as JSON (`{"v":1,"inGame":false}` outside a
/// match). Empty while the touch HUD is off.
#[wasm_bindgen]
pub fn touch_hud_state() -> String {
    BRIDGE.with(|bridge| bridge.borrow().state.clone())
}

/// One overlay press, as JSON (`{"c":"order","order":"guard"}`). Ignored
/// while the touch HUD is off or no match runs.
#[wasm_bindgen]
pub fn touch_hud_command(json: String) {
    let queued = BRIDGE.with(|bridge| {
        let mut bridge = bridge.borrow_mut();
        if bridge.active {
            bridge.commands.push_back(json);
        }
        bridge.active
    });
    if queued {
        super::wake();
    }
}

/// A cameo for the overlay's production cards: `{width, height, data}` (RGBA
/// bytes), or `null` while it is being drawn or when the type has none
/// (`undefined`). Ask again on a later frame; each id is drawn once.
#[wasm_bindgen]
pub fn touch_hud_picture(id: String) -> JsValue {
    BRIDGE.with(|bridge| {
        let mut bridge = bridge.borrow_mut();
        if !bridge.active {
            return JsValue::UNDEFINED;
        }
        match bridge.pictures.get(&id) {
            Some(Some((width, height, rgba))) => {
                let object = js_sys::Object::new();
                let _ = js_sys::Reflect::set(&object, &"width".into(), &(*width).into());
                let _ = js_sys::Reflect::set(&object, &"height".into(), &(*height).into());
                let data = js_sys::Uint8ClampedArray::from(rgba.as_slice());
                let _ = js_sys::Reflect::set(&object, &"data".into(), &data);
                object.into()
            }
            Some(None) => JsValue::UNDEFINED,
            None => {
                if !bridge.wanted.contains(&id) {
                    bridge.wanted.push(id);
                }
                JsValue::NULL
            }
        }
    })
}

/// The cameo ids the page is waiting for.
pub(crate) fn take_wanted_pictures() -> Vec<String> {
    BRIDGE.with(|bridge| std::mem::take(&mut bridge.borrow_mut().wanted))
}

/// Keep a drawn cameo, or that the id has none.
pub(crate) fn keep_picture(id: String, picture: Option<(u32, u32, Vec<u8>)>) {
    BRIDGE.with(|bridge| {
        bridge.borrow_mut().pictures.insert(id, picture);
    });
}

/// Whether the overlay replaces the sidebar and the command bar.
pub(crate) fn active() -> bool {
    BRIDGE.with(|bridge| bridge.borrow().active)
}

/// The overlay's next command, oldest first.
pub(crate) fn take_command() -> Option<String> {
    BRIDGE.with(|bridge| bridge.borrow_mut().commands.pop_front())
}

/// Keep what [`touch_hud_state`] returns.
pub(crate) fn publish(state: String) {
    BRIDGE.with(|bridge| {
        let mut bridge = bridge.borrow_mut();
        if bridge.active {
            bridge.state = state;
        }
    });
}
