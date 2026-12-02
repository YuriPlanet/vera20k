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

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What the monitor reads and writes.
#[derive(Default)]
struct Flags {
    /// Set by the monitor, taken once by the event loop.
    quit_requested: AtomicBool,
    /// Whether a match is running, so the monitor leaves the menus to AppKit.
    in_match: AtomicBool,
}

/// The Cmd+Q monitor (`PlatformState::quit_guard`). AppKit calls the
/// monitor's block from its own event dispatch, where no owner can be
/// reached, so the block holds its own handle to the flags it reads and
/// writes: a callback on the OS's side, shared with this owner.
pub(crate) struct QuitGuard {
    flags: Arc<Flags>,
}

/// Is this the Cmd+Q shortcut?
///
/// `text` is the event's characters without modifiers, so the check follows
/// the keyboard layout: on AZERTY the key that types Q matches, and Cmd+A
/// (which sits where Q is on QWERTY) does not.
fn is_quit_shortcut(text: Option<&str>, command: bool, control: bool, option: bool) -> bool {
    command && !control && !option && text.is_some_and(|text| text.eq_ignore_ascii_case("q"))
}

impl QuitGuard {
    /// Install the monitor. It lives for the process.
    pub(crate) fn install() -> Self {
        use block2::RcBlock;
        use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
        use std::ptr::NonNull;

        let flags = Arc::new(Flags::default());
        let monitor = Arc::clone(&flags);
        let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit hands the monitor a live NSEvent.
            let event = unsafe { event.as_ref() };
            let modifiers = event.modifierFlags();
            let text = event
                .charactersIgnoringModifiers()
                .map(|text| text.to_string());
            let quit = monitor.in_match.load(Ordering::Acquire)
                && is_quit_shortcut(
                    text.as_deref(),
                    modifiers.contains(NSEventModifierFlags::Command),
                    modifiers.contains(NSEventModifierFlags::Control),
                    modifiers.contains(NSEventModifierFlags::Option),
                );
            if quit {
                monitor.quit_requested.store(true, Ordering::Release);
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
        Self { flags }
    }

    /// Lets the monitor know whether a match is running.
    pub(crate) fn set_in_match(&mut self, in_match: bool) {
        self.flags.in_match.store(in_match, Ordering::Release);
    }

    /// Takes the pending request, if any.
    pub(crate) fn take_quit_request(&mut self) -> bool {
        self.flags.quit_requested.swap(false, Ordering::AcqRel)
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
