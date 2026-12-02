//! macOS Cmd+Q during a match: the Escape key's press, not the process.
//!
//! The game has no autosave, so a stray Cmd+Q in a match loses it. AppKit's
//! default menu owns that shortcut, so the key never reaches winit while the
//! menu exists: a local NSEvent monitor sees it first. The monitor swallows it
//! only while a match is running; on the menus it hands the event back, so
//! Cmd+Q still quits the way the menu says.
//!
//! Where the key is swallowed, the event loop serves the request the way
//! Android serves BACK (`App::escape_press_in_game`): a modal closes, the world
//! opens the pause menu. A request that nobody uses is cleared, so it cannot
//! open a menu by itself later.

use std::sync::atomic::{AtomicBool, Ordering};

/// Set by the monitor, taken once by the event loop.
static QUIT_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Whether a match is running, so the monitor leaves the menus to AppKit.
static IN_MATCH: AtomicBool = AtomicBool::new(false);

/// Is this the Cmd+Q shortcut?
///
/// `text` is the event's characters without modifiers, so the check follows
/// the keyboard layout: on AZERTY the key that types Q matches, and Cmd+A
/// (which sits where Q is on QWERTY) does not.
fn is_quit_shortcut(text: Option<&str>, command: bool, control: bool, option: bool) -> bool {
    command && !control && !option && text.is_some_and(|text| text.eq_ignore_ascii_case("q"))
}

/// Takes the pending request, if any.
pub(crate) fn take_quit_request() -> bool {
    QUIT_REQUESTED.swap(false, Ordering::AcqRel)
}

/// Lets the monitor know whether a match is running.
pub(crate) fn set_in_match(in_match: bool) {
    IN_MATCH.store(in_match, Ordering::Release);
}

pub(crate) fn install() {
    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
    use std::ptr::NonNull;

    let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit hands the monitor a live NSEvent.
        let event = unsafe { event.as_ref() };
        let flags = event.modifierFlags();
        let text = event
            .charactersIgnoringModifiers()
            .map(|text| text.to_string());
        let quit = IN_MATCH.load(Ordering::Acquire)
            && is_quit_shortcut(
                text.as_deref(),
                flags.contains(NSEventModifierFlags::Command),
                flags.contains(NSEventModifierFlags::Control),
                flags.contains(NSEventModifierFlags::Option),
            );
        if quit {
            QUIT_REQUESTED.store(true, Ordering::Release);
            return std::ptr::null_mut();
        }
        // Not a match: let AppKit's menu quit as it always did.
        event as *const NSEvent as *mut NSEvent
    });
    if let Some(token) = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
    } {
        // The monitor lives for the process; leaking the token keeps AppKit
        // from uninstalling it when this function returns.
        std::mem::forget(token);
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::is_quit_shortcut;

    #[test]
    fn the_shortcut_follows_the_typed_letter() {
        assert!(is_quit_shortcut(Some("q"), true, false, false));
        assert!(is_quit_shortcut(Some("Q"), true, false, false));
        // AZERTY: the key that types Q matches even though it is not US-Q.
        assert!(is_quit_shortcut(Some("q"), true, false, false));
        assert!(!is_quit_shortcut(Some("a"), true, false, false));
        assert!(!is_quit_shortcut(Some("q"), false, false, false));
        assert!(!is_quit_shortcut(Some("q"), true, true, false));
        assert!(!is_quit_shortcut(Some("q"), true, false, true));
        assert!(!is_quit_shortcut(None, true, false, false));
    }
}
