//! Asking the system for a folder or a ZIP, when the platform has pickers.
//!
//! The asset-import dialog needs the installation the player chooses, as a
//! folder or as one ZIP of it; only the platform can show that UI. A build with
//! pickers installs hooks at start-up (Android reaches `ACTION_OPEN_DOCUMENT_TREE`
//! and `ACTION_OPEN_DOCUMENT` through JNI), and a build without them leaves them
//! unset, where the request reports `false` and the dialog says so.
//!
//! The result is asynchronous: the hook reports whether the picker opened, and
//! the platform delivers the choice separately to
//! [`crate::util::folder_picker::deliver`]'s consumer. Keeping the request and
//! its answer apart is what lets the engine stay single-threaded and the UI stay
//! in the event loop.
//!
//! ## Dependency rules
//! - Part of util/: no dependencies on game modules.

use std::sync::{Mutex, OnceLock};

/// What the player picks the installation as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The installation's folder tree.
    Folder,
    /// One ZIP of that folder: a file picker reaches every provider, cloud
    /// storage too, where a folder tree cannot be picked.
    Zip,
}

/// What the platform installs: its two pickers and the copy's cancel.
pub struct Hooks {
    /// Show the folder picker; false when it did not open.
    pub folder: fn() -> bool,
    /// Show the ZIP picker; false when it did not open.
    pub zip: fn() -> bool,
    /// Ask the active copy to stop.
    pub cancel: fn() -> bool,
}

static HOOK: OnceLock<Hooks> = OnceLock::new();
/// Outer `Some` means an answer has arrived; the inner one is the choice
/// (`None` = the player cancelled). Process-wide behind a lock because the
/// platform delivers it from its own callback ([`deliver`]), which holds no
/// game state, to the dialog in the event loop.
static PICKED: Mutex<Option<Option<String>>> = Mutex::new(None);

/// Install the platform hooks. The first install wins.
pub fn install(hooks: Hooks) -> bool {
    HOOK.set(hooks).is_ok()
}

/// Ask the platform to show the picker for `pick`.
///
/// `true` means the picker opened and its answer will arrive later; `false`
/// means this build has no picker (or the platform refused to start one).
pub fn request(pick: Pick) -> bool {
    HOOK.get().is_some_and(|hooks| match pick {
        Pick::Folder => (hooks.folder)(),
        Pick::Zip => (hooks.zip)(),
    })
}

/// Ask the active copy to stop. A true result still needs its completion event:
/// the worker retains ownership until its partial files have been removed.
pub fn cancel_import() -> bool {
    HOOK.get().is_some_and(|hooks| (hooks.cancel)())
}

/// Record the platform's answer: the picked tree's or ZIP's identifier, or
/// `None` when the player cancelled.
pub fn deliver(picked: Option<String>) {
    if let Ok(mut slot) = PICKED.lock() {
        *slot = Some(picked);
    }
}

/// Take the platform's answer if one has arrived since the last call.
///
/// The outer `Option` says whether an answer arrived; the inner one is the
/// player's choice (`None` = cancelled).
pub fn take() -> Option<Option<String>> {
    PICKED.lock().ok().and_then(|mut slot| slot.take())
}
