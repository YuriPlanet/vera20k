//! Android process memory at atlas build time (docs/en/android.md, "Memory at
//! match start"): the resident size read from `/proc/self/status`, and the
//! allocator's free pages handed back to the kernel.
//!
//! Bionic's allocator (scudo) keeps freed pages in its caches, so a stage
//! that built and freed hundreds of MiB leaves them resident until the
//! process is under pressure. The low-memory killer counts them, so the
//! picture atlas build purges between stages instead of letting the next
//! stage's allocations stack on the last one's freed memory.

// Everything but the status parser is used only on Android; the module
// builds everywhere so the parser's test runs on the host.
#![cfg_attr(
    not(target_os = "android"),
    allow(dead_code, reason = "only the status parser runs off Android")
)]

/// `mallopt` options of bionic's `malloc.h`: `M_PURGE` (API 28) releases
/// the allocator's free pages; `M_PURGE_ALL` (API 34) also empties the
/// thread caches. An option a release does not know makes `mallopt` return
/// 0 and change nothing.
#[cfg(target_os = "android")]
const M_PURGE: i32 = -101;
#[cfg(target_os = "android")]
const M_PURGE_ALL: i32 = -102;

#[cfg(target_os = "android")]
unsafe extern "C" {
    fn mallopt(param: i32, value: i32) -> i32;
}

/// Give the allocator's free pages back to the kernel.
#[cfg(target_os = "android")]
pub fn release_free_memory() {
    // SAFETY: `mallopt` takes two integers and keeps no pointer; the options
    // are bionic's documented purge requests.
    unsafe {
        mallopt(M_PURGE_ALL, 0);
        mallopt(M_PURGE, 0);
    }
}

/// `(VmHWM, VmRSS)` in KiB: the process's peak and current resident size.
pub fn resident_kib() -> Option<(u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    parse_status(&status)
}

fn parse_status(status: &str) -> Option<(u64, u64)> {
    let field = |name: &str| -> Option<u64> {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    Some((field("VmHWM")?, field("VmRSS")?))
}

/// Log the peak and current resident size after `stage`.
pub fn log_resident(stage: &str) {
    match resident_kib() {
        Some((peak, now)) => log::info!(
            "Memory after {stage}: peak (VmHWM) {} MiB, resident (VmRSS) {} MiB",
            peak / 1024,
            now / 1024
        ),
        None => log::info!("Memory after {stage}: /proc/self/status unreadable"),
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::parse_status;

    #[test]
    fn reads_the_peak_and_current_resident_size() {
        let status = "Name:\tvera\nVmPeak:\t 4000000 kB\nVmHWM:\t 3440000 kB\nVmRSS:\t  990000 kB\nThreads:\t12\n";
        assert_eq!(parse_status(status), Some((3_440_000, 990_000)));
        assert_eq!(parse_status("Name:\tvera\n"), None);
    }
}
