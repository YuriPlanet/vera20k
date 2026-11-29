//! Starting the Android map-picture helper process.
//!
//! The menus cannot re-execute this game on Android (`app_process64` cannot
//! load it) and the helper must not run in the game's process, so the activity
//! starts a second process (`:mappic`) that loads a library built without the
//! app's shell. This module carries the one call that does it; the Android
//! crate installs the hook and every other platform leaves it absent.

use std::sync::OnceLock;

/// What the Android crate provides.
pub struct Hooks {
    /// Start the helper with the request file at `path`; false when it cannot.
    pub start: fn(&str) -> bool,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

/// Install the activity hook. The Android crate calls this once, before the
/// event loop.
pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

/// Start the helper with `path`'s request: false without a hook (every
/// platform but Android) or when the activity could not start it.
pub fn start(path: &str) -> bool {
    HOOKS.get().is_some_and(|hooks| (hooks.start)(path))
}
