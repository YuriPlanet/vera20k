//! Process-wide record that this launch plays original Red Alert 2 mode.
//!
//! VERA-only (docs/en/ra2-mode.md). Two things turn it on for a launch: the
//! `-ra2` switch, which [`configure`] reads from argv before any config load,
//! and the player's saved edition (`[VERA] RA2Mode=yes` in VERA.INI), which
//! startup reads with VERA.INI (`GameConfig::use_ra2_mode`). Like a mod, the
//! choice holds until the next start. It is stored here so every
//! [`crate::util::config::GameConfig`] load — the app's own and the many
//! headless tools' — resolves the same non-md INI roots without threading a
//! parameter through each call site.
//!
//! A game's rules record it once at load (`RuleSet::ra2`), and the simulation
//! reads that answer; app, asset and INI-root code read it here.
//!
//! The default is off: a launch with neither keeps its YR roots.

use std::sync::atomic::{AtomicBool, Ordering};

static RA2_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Whether the Red Alert 2 match this launch plays is a CnCNet client's
/// ([`set_client_match`]).
static CLIENT_MATCH: AtomicBool = AtomicBool::new(false);

/// Record the launch's `-ra2` choice. Later calls replace the earlier value so
/// headless callers that parse several argument sets in one process stay
/// independent.
pub fn set(requested: bool) {
    RA2_REQUESTED.store(requested, Ordering::Relaxed);
    CLIENT_MATCH.store(false, Ordering::Relaxed);
}

/// Record that this launch plays a CnCNet client's match, in its Red Alert 2
/// mode or not. That mode is Yuri's Revenge's program with Red Alert 2's files.
pub fn set_client_match(ra2: bool) {
    set(ra2);
    CLIENT_MATCH.store(ra2, Ordering::Relaxed);
}

/// Whether the match follows game.exe where it differs from gamemd.exe: RA2
/// Mode, but not a CnCNet client's Red Alert 2 match.
pub fn original_program() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if TEST_CLIENT_MATCH.with(std::cell::Cell::get) {
        return false;
    }
    enabled() && !CLIENT_MATCH.load(Ordering::Relaxed)
}

/// Whether this launch plays RA2 Mode.
///
/// In test builds, a thread-local override takes precedence when set. This
/// lets a unit test exercise the RA2 branch without flipping the process-wide
/// flag (which races with unrelated tests running in parallel on other
/// threads). Production code never sets the override.
pub fn enabled() -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(value) = TEST_RA2_OVERRIDE.with(std::cell::Cell::get) {
        return value;
    }
    RA2_REQUESTED.load(Ordering::Relaxed)
}

/// Test-only: make [`enabled`] report `value` on the current thread until
/// [`clear_override`]. Restores nothing on drop — callers clear explicitly.
#[cfg(any(test, feature = "test-support"))]
pub fn set_override(value: bool) {
    TEST_RA2_OVERRIDE.set(Some(value));
    TEST_CLIENT_MATCH.set(false);
}

/// Test-only: [`set_override`] for a CnCNet client's Red Alert 2 match.
#[cfg(any(test, feature = "test-support"))]
pub fn set_client_override() {
    TEST_RA2_OVERRIDE.set(Some(true));
    TEST_CLIENT_MATCH.set(true);
}

#[cfg(any(test, feature = "test-support"))]
pub fn clear_override() {
    TEST_RA2_OVERRIDE.set(None);
    TEST_CLIENT_MATCH.set(false);
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_RA2_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    static TEST_CLIENT_MATCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Parse the process arguments for `-ra2` and record the choice. Called once,
/// before any config load.
pub fn configure(args: &[&std::ffi::OsStr]) {
    let requested = args
        .iter()
        .any(|arg| arg.to_string_lossy().eq_ignore_ascii_case("-ra2"));
    set(requested);
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn ra2_launch_flag_defaults_off_and_tracks_the_last_set() {
        // Other tests in this process may have set it; make the contract about
        // the value we write, not about a pristine process.
        set(true);
        assert!(enabled());
        assert!(original_program());
        set_client_match(true);
        assert!(enabled() && !original_program());
        set_client_match(false);
        assert!(!enabled() && !original_program());
        set(true);
        assert!(original_program());
        set(false);
        assert!(!enabled());
    }
}
