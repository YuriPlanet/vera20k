//! Diagnostics support shared by the crash reporter, watchdog and CLI:
//! bounded diagnostic mode, background OS event collection and the local
//! `--export-diagnostics` package writer.

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
mod events;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
mod export;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
mod mode;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub use events::{request_system_events_for_current_run, spawn_system_event_collection};
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub use export::{
    ExportOptions, ExportReport, export_diagnostics, export_runtime_diagnostics,
    export_runtime_diagnostics_for_dialog, try_export_cli,
};
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub use mode::{
    DEFAULT_DIAGNOSTIC_TTL_SECS, DIAGNOSTIC_LOG_LIMIT_BYTES, MAX_DIAGNOSTIC_TTL_SECS,
    MIN_DIAGNOSTIC_TTL_SECS, configure_from_env_or_cli, is_active, tick_watchdog, ttl_secs,
};

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn configure_from_env_or_cli(_cli_flag: bool) {}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn is_active() -> bool {
    false
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn ttl_secs() -> u64 {
    0
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn tick_watchdog(_now_ms: u64) {}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn spawn_system_event_collection(_request: SystemEventRequest) {}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub fn request_system_events_for_current_run(_trigger: &str) {}

/// Parameters for one background `system.txt` collection.
#[derive(Debug, Clone)]
#[cfg_attr(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    allow(dead_code)
)]
pub struct SystemEventRequest {
    pub(crate) run_id: String,
    pub(crate) crash_dir: std::path::PathBuf,
    pub(crate) trigger: String,
    pub(crate) window_start: u64,
    pub(crate) window_end: u64,
}
