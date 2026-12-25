//! High-frequency diagnostic mode: a temporary, bounded burst of liveness
//! heartbeats for a machine that can reproduce a stall.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::util::observability::monotonic_millis;

/// Temporary heartbeat mode without an explicit TTL lasts ten minutes.
pub const DEFAULT_DIAGNOSTIC_TTL_SECS: u64 = 600;
/// Shortest TTL a user can request.
pub const MIN_DIAGNOSTIC_TTL_SECS: u64 = 30;
/// Longest TTL a user can request.
pub const MAX_DIAGNOSTIC_TTL_SECS: u64 = 3600;
/// Diagnostic mode turns itself off after this many log bytes.
pub const DIAGNOSTIC_LOG_LIMIT_BYTES: u64 = 10 * 1024 * 1024;
const HEARTBEAT_INTERVAL_MS: u64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DisableReason {
    Ttl,
    LogSize,
}

impl DisableReason {
    fn label(self) -> &'static str {
        match self {
            Self::Ttl => "ttl",
            Self::LogSize => "log-size",
        }
    }
}

/// Pure decision for one watchdog tick. Kept separate from the static mode so
/// the TTL, byte budget and heartbeat cadence can be tested without sleeping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModeTick {
    Idle,
    Heartbeat,
    Disable { reason: DisableReason },
}

pub(crate) fn decide_tick(
    active: bool,
    elapsed_ms: u64,
    since_last_emit_ms: u64,
    bytes_delta: u64,
    ttl_ms: u64,
    limit_bytes: u64,
) -> ModeTick {
    if !active {
        return ModeTick::Idle;
    }
    if elapsed_ms >= ttl_ms {
        return ModeTick::Disable {
            reason: DisableReason::Ttl,
        };
    }
    if bytes_delta >= limit_bytes {
        return ModeTick::Disable {
            reason: DisableReason::LogSize,
        };
    }
    if since_last_emit_ms >= HEARTBEAT_INTERVAL_MS {
        return ModeTick::Heartbeat;
    }
    ModeTick::Idle
}

pub(crate) fn parse_flag_value(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

pub(crate) fn normalize_ttl(value: Option<u64>) -> u64 {
    value
        .unwrap_or(DEFAULT_DIAGNOSTIC_TTL_SECS)
        .clamp(MIN_DIAGNOSTIC_TTL_SECS, MAX_DIAGNOSTIC_TTL_SECS)
}

/// The exact line written when diagnostic mode expires; tests and docs refer
/// to the `diagnostic mode auto-disabled after` prefix.
pub(crate) fn format_auto_disable(elapsed_ms: u64, reason: DisableReason) -> String {
    let secs = elapsed_ms as f64 / 1000.0;
    format!(
        "diagnostic mode auto-disabled after {secs:.1}s ({})",
        reason.label()
    )
}

struct ModeState {
    active: AtomicBool,
    started_ms: AtomicUsize,
    last_emit_ms: AtomicUsize,
    ttl: u64,
    baseline_bytes: u64,
}

fn state() -> &'static OnceLock<ModeState> {
    static MODE: OnceLock<ModeState> = OnceLock::new();
    &MODE
}

/// Resolve `--diagnostic` and `VERA_DIAGNOSTIC` once per process, before the
/// logger opens its first file so `session.json` records the initial state.
pub fn configure_from_env_or_cli(cli_flag: bool) {
    let env_enabled = std::env::var("VERA_DIAGNOSTIC")
        .ok()
        .is_some_and(|value| parse_flag_value(&value));
    let ttl = normalize_ttl(
        std::env::var("VERA_DIAGNOSTIC_TTL")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok()),
    );
    let enabled = cli_flag || env_enabled;
    // Monotonic milliseconds fit in 32 bits for almost 50 days; a diagnostic
    // burst lasts at most an hour, so `AtomicUsize` is safe on every ABI
    // (including 32-bit Android) without needing 64-bit atomics.
    let start = if enabled {
        monotonic_millis() as usize
    } else {
        0
    };
    let _ = state().get_or_init(|| ModeState {
        active: AtomicBool::new(enabled),
        started_ms: AtomicUsize::new(start),
        // Emit the first heartbeat at the first watchdog tick, then once a second.
        last_emit_ms: AtomicUsize::new(start.saturating_sub(HEARTBEAT_INTERVAL_MS as usize)),
        ttl: ttl * 1_000,
        baseline_bytes: if enabled {
            crate::util::logging::log_bytes_written()
        } else {
            0
        },
    });
}

/// Whether high-frequency diagnostic mode is still active.
pub fn is_active() -> bool {
    state()
        .get()
        .is_some_and(|mode| mode.active.load(Ordering::Acquire))
}

/// Configured diagnostic-mode TTL in seconds, for session records and exports.
pub fn ttl_secs() -> u64 {
    state().get().map_or(0, |mode| mode.ttl / 1_000)
}

/// Called by the watchdog thread. Logs one heartbeat per second in diagnostic
/// mode and disables the mode at its TTL or log-byte budget.
pub fn tick_watchdog(now_ms: u64) {
    let Some(mode) = state().get() else {
        return;
    };
    if !mode.active.load(Ordering::Acquire) {
        return;
    }
    let now = now_ms as usize;
    let started = mode.started_ms.load(Ordering::Relaxed);
    let elapsed_ms = now.wrapping_sub(started) as u64;
    let bytes_delta = crate::util::logging::log_bytes_written().saturating_sub(mode.baseline_bytes);
    let last_emit = mode.last_emit_ms.load(Ordering::Relaxed);
    match decide_tick(
        true,
        elapsed_ms,
        now.wrapping_sub(last_emit) as u64,
        bytes_delta,
        mode.ttl,
        DIAGNOSTIC_LOG_LIMIT_BYTES,
    ) {
        ModeTick::Idle => {}
        ModeTick::Heartbeat => {
            mode.last_emit_ms.store(now, Ordering::Relaxed);
            log::info!(
                target: "diagnostic",
                "heartbeat {}",
                crate::util::observability::heartbeat_json()
            );
        }
        ModeTick::Disable { reason } => {
            if mode
                .active
                .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                log::info!(target: "diagnostic", "{}", format_auto_disable(elapsed_ms, reason));
                crate::util::crash::refresh_diagnostic_state();
            }
        }
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_flag_and_ttl_parsing_are_bounded() {
        assert!(parse_flag_value("1"));
        assert!(parse_flag_value(" TRUE "));
        assert!(parse_flag_value("yes"));
        assert!(parse_flag_value("On"));
        assert!(!parse_flag_value("0"));
        assert!(!parse_flag_value("off"));
        assert_eq!(normalize_ttl(None), DEFAULT_DIAGNOSTIC_TTL_SECS);
        assert_eq!(normalize_ttl(Some(1)), MIN_DIAGNOSTIC_TTL_SECS);
        assert_eq!(normalize_ttl(Some(120)), 120);
        assert_eq!(normalize_ttl(Some(99_999)), MAX_DIAGNOSTIC_TTL_SECS);
    }

    #[test]
    fn diagnostic_ticks_heartbeat_then_disable_on_ttl_or_log_budget() {
        assert_eq!(
            decide_tick(false, 5_000, 5_000, 0, 600_000, 10),
            ModeTick::Idle
        );
        assert_eq!(
            decide_tick(true, 0, 1_000, 0, 600_000, 10),
            ModeTick::Heartbeat
        );
        assert_eq!(decide_tick(true, 900, 900, 0, 600_000, 10), ModeTick::Idle);
        assert_eq!(
            decide_tick(true, 600_000, 0, 0, 600_000, 10),
            ModeTick::Disable {
                reason: DisableReason::Ttl
            }
        );
        assert_eq!(
            decide_tick(true, 1_000, 1_000, 10, 600_000, 10),
            ModeTick::Disable {
                reason: DisableReason::LogSize
            }
        );
    }

    #[test]
    fn auto_disable_line_names_the_duration_and_reason() {
        let ttl = format_auto_disable(12_300, DisableReason::Ttl);
        assert!(ttl.starts_with("diagnostic mode auto-disabled after 12.3s"));
        assert!(ttl.contains("ttl"));
        let limit = format_auto_disable(2_000, DisableReason::LogSize);
        assert!(limit.starts_with("diagnostic mode auto-disabled after 2.0s"));
        assert!(limit.contains("log-size"));
    }
}
