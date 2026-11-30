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
    /// Start the helper, which reads the request the menus wrote
    /// (`app::map_picture::HELPER_REQUEST`); false when it cannot.
    pub start: fn() -> bool,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

/// Install the activity hook. The Android crate calls this once, before the
/// event loop.
pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

/// Start the helper: false without a hook (every platform but Android) or
/// when the activity could not start it.
pub fn start() -> bool {
    HOOKS.get().is_some_and(|hooks| (hooks.start)())
}
