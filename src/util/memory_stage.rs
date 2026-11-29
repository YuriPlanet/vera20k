//! The browser build's memory at named loading stages, for the log.
//!
//! A browser tab has a hard memory limit (2 GiB on iOS) and wasm memory only
//! grows, so the stage that raised it most is the one to look at. Browser
//! builds only: native builds map their archives.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The heap the browser build's allocations hold now, and the most they held
/// since the last stage log: wasm memory only says how far the heap once
/// reached, not whether a stage keeps its bytes or only peaked.
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

/// The system allocator, counting the bytes it hands out.
struct Counting;

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn grew(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Ordering::Relaxed) + bytes;
    PEAK.fetch_max(live, Ordering::Relaxed);
}

// SAFETY: every call is passed straight to `System`; the counters only
// observe the sizes of the blocks that succeed.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let block = unsafe { System.alloc(layout) };
        if !block.is_null() {
            grew(layout.size());
        }
        block
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let block = unsafe { System.alloc_zeroed(layout) };
        if !block.is_null() {
            grew(layout.size());
        }
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        unsafe { System.dealloc(block, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let moved = unsafe { System.realloc(block, layout, size) };
        if !moved.is_null() {
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
            grew(size);
        }
        moved
    }
}

/// Log the wasm memory size after `stage`.
pub fn log(stage: &str) {
    let bytes = core::arch::wasm32::memory_size::<0>() as u64 * 65_536;
    let live = LIVE.load(Ordering::Relaxed);
    let peak = PEAK.swap(live, Ordering::Relaxed);
    log::info!(
        "Memory after {stage}: wasm {} MiB; heap {} MiB live, {} MiB at its peak since the last stage",
        bytes >> 20,
        live >> 20,
        peak >> 20
    );
    // How much of it the archives read on demand hold: entries kept for
    // borrowed lookups, and entries read for one caller alone (gone with
    // it, but they raised memory while they lived).
    let read = crate::assets::mix_archive::read_stats();
    log::info!(
        "Archive entries after {stage}: {} kept ({} MiB), {} read for a share ({} MiB in all)",
        read.kept_entries,
        read.kept_bytes >> 20,
        read.shared_reads,
        read.shared_bytes >> 20
    );
    // Which entries this stage kept: what a borrowed lookup (`get_ref`,
    // `get_with_source_ref`, ...) keeps for the page's life, where a
    // one-shot reader could take a share instead.
    let since = crate::assets::mix_archive::take_kept_since(10);
    if since.entries == 0 {
        return;
    }
    let mib = |bytes: usize| bytes as f64 / f64::from(1 << 20);
    let join = |parts: Vec<String>| parts.join(", ");
    log::info!(
        "Archive entries kept during {stage}: {} ({:.1} MiB); by kind: {}",
        since.entries,
        mib(since.bytes),
        join(
            since
                .by_extension
                .iter()
                .map(|(extension, entries, bytes)| {
                    format!("{extension} {entries} ({:.1} MiB)", mib(*bytes))
                })
                .collect()
        )
    );
    log::info!(
        "Largest entries kept during {stage}: {}",
        join(
            since
                .largest
                .iter()
                .map(|(name, bytes)| format!("{name} {:.2} MiB", mib(*bytes)))
                .collect()
        )
    );
}
