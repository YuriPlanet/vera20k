//! The browser build's memory at named loading stages, for the log.
//!
//! A browser tab has a hard memory limit (2 GiB on iOS) and wasm memory only
//! grows, so the stage that raised it most is the one to look at. Browser
//! builds only: native builds map their archives.

/// Log the wasm memory size after `stage`.
pub fn log(stage: &str) {
    let bytes = core::arch::wasm32::memory_size::<0>() as u64 * 65_536;
    log::info!("Memory after {stage}: wasm {} MiB", bytes >> 20);
}
