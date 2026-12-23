//! Process switches that only remove debug assertions. Kept in `util` so
//! every layer's derived caches can read them.

/// Whether debug builds compare cached values with a fresh derivation.
/// Per-read checks cover listeners, path entry facts, sidebar inputs and
/// projected house masks. Movement verifies its full blocker sum once per
/// simulation frame, on rebuild and on reads outside a frame.
/// Never in release. On in debug unless `VERA20K_SKIP_LIVE_READ_CHECK` is set,
/// which scale instruments use to time without the rebuilds the checks cost.
/// It only removes assertions, so it cannot change a result.
pub fn live_read_check_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(debug_assertions)
        && *ENABLED.get_or_init(|| std::env::var_os("VERA20K_SKIP_LIVE_READ_CHECK").is_none())
}
