//! The touch overlay's transport: the browser page's (`web::mobile_hud`) or
//! Android's activity (`TouchHud.kt`). What it shows and what its buttons do
//! are `app::mobile_hud`'s; only the engine applies its commands.

use std::collections::{HashMap, VecDeque};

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
pub(crate) fn set_enabled(enabled: bool) {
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
pub(crate) fn active() -> bool {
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

pub(crate) fn take_command() -> Option<String> {
    bridge(|bridge| bridge.commands.pop_front())
}

pub(crate) fn publish(state: String) {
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

pub(crate) fn take_wanted_pictures() -> Vec<String> {
    bridge(|bridge| std::mem::take(&mut bridge.wanted))
}

pub(crate) fn keep_picture(id: String, picture: Option<Rgba>) {
    bridge(|bridge| {
        bridge.pictures.insert(id, picture);
    });
}

#[cfg(target_os = "android")]
pub(crate) fn clear_match_pictures() {
    bridge(|bridge| {
        bridge.pictures.clear();
        bridge.wanted.clear();
    });
}

#[cfg(all(test, tests_root))]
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
}
