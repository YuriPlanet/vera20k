//! The touch overlay's transport: the browser page's (`web::mobile_hud`) or
//! Android's activity (`TouchHud.kt`). What it shows and what its buttons do
//! are `app::mobile_hud`'s; only the engine applies its commands.

use std::collections::{HashMap, VecDeque};

use serde::Deserialize;

/// One overlay button command sent over the touch HUD bridge.
#[derive(Debug, Deserialize)]
#[serde(tag = "c", rename_all = "camelCase")]
pub enum Command {
    Tab {
        tab: usize,
    },
    Cameo {
        id: String,
        #[serde(default)]
        right: bool,
        #[serde(default)]
        batch: bool,
        #[serde(default)]
        endless: bool,
    },
    Super {
        section: String,
    },
    Order {
        order: String,
        /// Attack move and force fire stay armed after each order until the
        /// button is pressed again.
        #[serde(default)]
        lock: bool,
    },
    /// Place the aimed building, or fire the aimed superweapon.
    Confirm,
    /// Stop aiming a building or a superweapon.
    CancelAim,
    /// The category dock's window-fraction rect while it is shown.
    Dock {
        open: bool,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
        #[serde(default)]
        w: f32,
        #[serde(default)]
        h: f32,
    },
    /// The safe area's window-fraction rect (cutout and rounded corners).
    Safe {
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
        #[serde(default)]
        w: f32,
        #[serde(default)]
        h: f32,
    },
    /// The production drawer's window-fraction rect while it is open.
    Drawer {
        open: bool,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
        #[serde(default)]
        w: f32,
        #[serde(default)]
        h: f32,
    },
    CloseInfo,
    /// Every own unit of the info card's type, across the map.
    SelectAllType {
        id: String,
    },
    SelectObject {
        id: u64,
    },
    /// The one selected own building: `repair`, `sell` or `primary`.
    Building {
        action: String,
    },
    /// Every combatant (the key's), or only its infantry, vehicles or
    /// aircraft (`kind`: `infantry`, `vehicle`, `aircraft`).
    Combat {
        #[serde(default)]
        kind: Option<String>,
    },
    Group {
        n: usize,
        #[serde(default)]
        assign: bool,
    },
    SelectType {
        id: String,
    },
    Deselect,
    Base,
    Event,
    Menu,
    /// Send `text` as a chat line, as the chat edit and Enter do.
    Chat {
        text: String,
    },
    Repair,
    Sell,
    /// Move the camera by (`dx`, `dy`) CSS pixels of the screen: the
    /// overlay's stick, sent every frame it is held.
    Pan {
        dx: f32,
        dy: f32,
    },
}

/// Whether touch HUD tactical gestures (long-press selection box, info cards,
/// double-tap type-select, and build/superweapon aim touches) are permitted.
/// Disabled for both replay viewers and live watchers on Android and Wasm.
pub fn tactical_gestures_allowed_for_viewer(replay: bool, watching: bool) -> bool {
    !(replay || watching)
}

/// Whether a touch HUD command is permitted when viewing a replay or watching
/// a live match. Live watchers may also send watcher chat (`Command::Chat`),
/// while replays refuse chat; tactical selection/sidebar/action commands are
/// blocked for both on every platform (Android and Wasm).
pub fn command_allowed_for_viewer(command: &Command, replay: bool, watching: bool) -> bool {
    if !(replay || watching) {
        return true;
    }
    match command {
        Command::Menu
        | Command::CloseInfo
        | Command::Pan { .. }
        | Command::Base
        | Command::Event => true,
        Command::Chat { .. } => watching && !replay,
        _ => false,
    }
}

/// The JSON's `v`: raised when a field or a command changes meaning.
pub const PROTOCOL: u32 = 1;

type Rgba = (u32, u32, Vec<u8>);

#[derive(Default)]
struct Bridge {
    /// An overlay is attached: the page's `set_touch_hud`, or the activity's.
    attached: bool,
    /// The player turned the attached overlay off for this battle (Android's
    /// Touch Controls box): it then shows nothing and takes nothing.
    off: bool,
    commands: VecDeque<String>,
    state: String,
    /// Cameos drawn for the overlay, by type or superweapon id: `None` while
    /// one has none.
    pictures: HashMap<String, Option<Rgba>>,
    /// Ids the overlay asked for that are not drawn yet.
    wanted: Vec<String>,
}

impl Bridge {
    fn on(&self) -> bool {
        self.attached && !self.off
    }
}

#[cfg(target_os = "android")]
fn bridge<T>(f: impl FnOnce(&mut Bridge) -> T) -> T {
    // The activity and game loop are on different threads. No platform calls
    // are made while this lock is held.
    use std::sync::{LazyLock, Mutex};
    static BRIDGE: LazyLock<Mutex<Bridge>> = LazyLock::new(|| Mutex::new(Bridge::default()));
    f(&mut BRIDGE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner))
}

#[cfg(not(target_os = "android"))]
fn bridge<T>(f: impl FnOnce(&mut Bridge) -> T) -> T {
    thread_local! {
        static BRIDGE: std::cell::RefCell<Bridge> = std::cell::RefCell::default();
    }
    BRIDGE.with(|bridge| f(&mut bridge.borrow_mut()))
}

/// Attach or detach the overlay; either way it starts from nothing, and the
/// player's Touch Controls choice stays.
pub fn set_active(active: bool) {
    bridge(|bridge| {
        *bridge = Bridge {
            attached: active,
            off: bridge.off,
            ..Bridge::default()
        }
    });
}

/// Android's Touch Controls box (`[VERA] TouchControls=`) as a battle
/// begins (`loading::transitions::install_world_presentation`): whether the
/// attached overlay plays it. A change drops what the overlay was sent and
/// shown, so it hides.
#[cfg(any(test, target_os = "android"))]
pub fn set_enabled(enabled: bool) {
    bridge(|bridge| {
        if bridge.off == !enabled {
            return;
        }
        *bridge = Bridge {
            attached: bridge.attached,
            off: !enabled,
            ..Bridge::default()
        };
    });
}

/// Whether an overlay plays: attached, and not turned off.
pub fn active() -> bool {
    bridge(|bridge| bridge.on())
}

pub fn state() -> String {
    bridge(|bridge| bridge.state.clone())
}

pub fn queue(command: String) -> bool {
    bridge(|bridge| {
        let on = bridge.on();
        if on {
            bridge.commands.push_back(command);
        }
        on
    })
}

pub fn take_command() -> Option<String> {
    bridge(|bridge| bridge.commands.pop_front())
}

pub fn publish(state: String) {
    bridge(|bridge| {
        if bridge.on() {
            bridge.state = state;
        }
    });
}

pub enum Picture<T> {
    Pending,
    Missing,
    Ready(T),
}

pub fn picture<T>(id: String, read: impl FnOnce(u32, u32, &[u8]) -> T) -> Picture<T> {
    bridge(|bridge| {
        if !bridge.on() {
            return Picture::Missing;
        }
        match bridge.pictures.get(&id) {
            Some(Some((width, height, rgba))) => Picture::Ready(read(*width, *height, rgba)),
            Some(None) => Picture::Missing,
            None => {
                if !bridge.wanted.contains(&id) {
                    bridge.wanted.push(id);
                }
                Picture::Pending
            }
        }
    })
}

pub fn take_wanted_pictures() -> Vec<String> {
    bridge(|bridge| std::mem::take(&mut bridge.wanted))
}

pub fn keep_picture(id: String, picture: Option<Rgba>) {
    bridge(|bridge| {
        bridge.pictures.insert(id, picture);
    });
}

#[cfg(target_os = "android")]
pub fn clear_match_pictures() {
    bridge(|bridge| {
        bridge.pictures.clear();
        bridge.wanted.clear();
    });
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn commands_only_queue_for_the_active_overlay_and_keep_order() {
        set_active(false);
        assert!(!queue("not attached".into()));
        set_active(true);
        assert!(queue("build".into()));
        assert!(queue("confirm".into()));
        assert_eq!(take_command().as_deref(), Some("build"));
        assert_eq!(take_command().as_deref(), Some("confirm"));
        assert!(take_command().is_none());
        publish("latest".into());
        assert_eq!(state(), "latest");
        set_active(false);
        assert!(state().is_empty());
    }

    #[test]
    fn pending_and_missing_cameos_are_distinct_and_requests_are_deduplicated() {
        set_active(true);
        let color = |_, _, rgba: &[u8]| rgba[0];
        assert!(matches!(picture("tank".into(), color), Picture::Pending));
        assert!(matches!(picture("tank".into(), color), Picture::Pending));
        assert_eq!(take_wanted_pictures(), ["tank"]);
        keep_picture("tank".into(), Some((1, 1, vec![17, 0, 0, 255])));
        assert!(matches!(picture("tank".into(), color), Picture::Ready(17)));
        keep_picture("building".into(), None);
        assert!(matches!(
            picture("building".into(), color),
            Picture::Missing
        ));
    }

    /// Touch Controls off: the attached overlay is cleared and refuses what
    /// it is sent, attaching again keeps the choice, and on again it plays.
    #[test]
    fn a_turned_off_overlay_shows_and_takes_nothing() {
        set_active(true);
        publish("shown".into());
        set_enabled(false);
        assert!(!active());
        assert!(state().is_empty());
        assert!(!queue("build".into()));
        publish("hidden".into());
        assert!(state().is_empty());
        set_active(true);
        assert!(!active());
        set_enabled(true);
        assert!(active());
        assert!(queue("build".into()));
        assert_eq!(take_command().as_deref(), Some("build"));
    }

    #[test]
    fn viewer_filter_blocks_tactical_commands_and_admits_chat_only_for_live_watchers() {
        // Live player: everything allowed.
        assert!(command_allowed_for_viewer(&Command::Repair, false, false));
        assert!(command_allowed_for_viewer(&Command::Sell, false, false));
        assert!(command_allowed_for_viewer(
            &Command::Chat { text: "hi".into() },
            false,
            false
        ));

        // Live watcher: camera/menu/chat allowed; tactical commands blocked.
        assert!(command_allowed_for_viewer(&Command::Menu, false, true));
        assert!(command_allowed_for_viewer(
            &Command::Pan { dx: 1.0, dy: 0.0 },
            false,
            true
        ));
        assert!(command_allowed_for_viewer(
            &Command::Chat { text: "gg".into() },
            false,
            true
        ));
        assert!(!command_allowed_for_viewer(&Command::Repair, false, true));
        assert!(!command_allowed_for_viewer(&Command::Sell, false, true));
        assert!(!command_allowed_for_viewer(&Command::Deselect, false, true));
        let select_cmd: Command =
            serde_json::from_str(r#"{"c":"selectObject","id":42}"#).expect("parse command");
        assert!(!command_allowed_for_viewer(&select_cmd, false, true));

        // Replay viewer: camera/menu allowed; chat AND tactical commands blocked.
        assert!(command_allowed_for_viewer(&Command::Menu, true, false));
        assert!(command_allowed_for_viewer(&Command::Base, true, false));
        assert!(!command_allowed_for_viewer(
            &Command::Chat { text: "gg".into() },
            true,
            false
        ));
        assert!(!command_allowed_for_viewer(&Command::Repair, true, false));
        assert!(!command_allowed_for_viewer(&Command::Sell, true, false));
        assert!(!command_allowed_for_viewer(&select_cmd, true, false));

        // Tactical gestures (long-press box / info card / double-tap / aim)
        // are allowed only for live players, never for watchers or replays.
        assert!(tactical_gestures_allowed_for_viewer(false, false));
        assert!(!tactical_gestures_allowed_for_viewer(false, true));
        assert!(!tactical_gestures_allowed_for_viewer(true, false));
        assert!(!tactical_gestures_allowed_for_viewer(true, true));
    }
}
