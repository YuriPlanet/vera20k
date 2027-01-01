//! GPU memory diagnostics for crash reports and the HD picture cache.
//!
//! `fatal_gpu_error` calls [`fatal_report`] before panicking on an uncaptured
//! wgpu error. The report is copied into the log and into the panic record
//! (`util::crash`), so it reaches the crash dialog, `panic-*.txt` and the
//! diagnostics ZIP. It deliberately carries only bounded summaries: adapter
//! and device limits, the wgpu allocator report when the backend provides one,
//! and the per-stream HD picture-cache counters.
//!
//! The picture streams publish into fixed registration slots rather than
//! allocating or taking a lock on every upload. Panic hooks may read the
//! snapshot from any thread, so poisoned locks recover their inner value.

use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

/// The most HD picture streams reported at once. The game has one sprite
/// atlas stream and one HD-voxel stream; tests may create more.
const MAX_PICTURE_STREAMS: usize = 8;
/// The largest allocation rows listed from the wgpu allocator report.
const TOP_ALLOCATIONS: usize = 8;

/// Memory counters of one HD picture stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PictureHdStats {
    pub pages: u64,
    pub bytes: u64,
    pub budget: u64,
    pub frames_hd: u64,
    pub pending: u64,
    pub wanted: u64,
    /// The stream's hook clock when the pool counters above were published.
    pub frame: u64,
    /// The stream's hook clock of the last periodic frame/decoding summary.
    pub counts_frame: u64,
    pub stopped: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct StreamSlot {
    active: bool,
    stats: PictureHdStats,
}

#[derive(Default)]
struct PictureHdRegistry {
    streams: Vec<StreamSlot>,
    oom_notice: bool,
}

/// Process-wide because the fatal GPU error callback reads the snapshot from
/// whichever thread failed, with no renderer to reach; pinned as `PANIC_HOOK`
/// in `architecture_guards::client_owners`.
static PICTURE_HD: Mutex<PictureHdRegistry> = Mutex::new(PictureHdRegistry {
    streams: Vec::new(),
    oom_notice: false,
});

/// The HD page budget without `VERA_PICTURE_HD_BUDGET_MB`: desktop keeps
/// 512 MiB for all HD picture streams together, shared-memory desktop GPUs
/// 256 MiB. Android keeps its two 256 MiB stream caps sharing 512 MiB;
/// Horizon keeps its two 192 MiB stream caps sharing 384 MiB.
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
const DEFAULT_STREAM_BUDGET_MB: u64 = 512;
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
const SHARED_STREAM_BUDGET_MB: u64 = 256;
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
const DEFAULT_TOTAL_BUDGET_MB: u64 = 512;
#[cfg(not(any(target_os = "android", target_os = "horizon")))]
const SHARED_TOTAL_BUDGET_MB: u64 = 256;
#[cfg(target_os = "android")]
const DEFAULT_STREAM_BUDGET_MB: u64 = 256;
#[cfg(target_os = "android")]
const DEFAULT_TOTAL_BUDGET_MB: u64 = 512;
#[cfg(target_os = "horizon")]
const DEFAULT_STREAM_BUDGET_MB: u64 = 192;
#[cfg(target_os = "horizon")]
const DEFAULT_TOTAL_BUDGET_MB: u64 = 384;

fn stream_budget_mb(shared_memory: bool) -> u64 {
    #[cfg(not(any(target_os = "android", target_os = "horizon")))]
    {
        if shared_memory {
            SHARED_STREAM_BUDGET_MB
        } else {
            DEFAULT_STREAM_BUDGET_MB
        }
    }
    #[cfg(any(target_os = "android", target_os = "horizon"))]
    {
        let _ = shared_memory;
        DEFAULT_STREAM_BUDGET_MB
    }
}

fn total_budget_mb(shared_memory: bool) -> u64 {
    #[cfg(not(any(target_os = "android", target_os = "horizon")))]
    {
        if shared_memory {
            SHARED_TOTAL_BUDGET_MB
        } else {
            DEFAULT_TOTAL_BUDGET_MB
        }
    }
    #[cfg(any(target_os = "android", target_os = "horizon"))]
    {
        let _ = shared_memory;
        DEFAULT_TOTAL_BUDGET_MB
    }
}

fn env_picture_hd_budget_mb() -> Option<u64> {
    std::env::var("VERA_PICTURE_HD_BUDGET_MB")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
}

/// The per-stream HD page cap. `VERA_PICTURE_HD_BUDGET_MB` overrides both
/// this cap and the combined budget across streams.
pub fn picture_hd_stream_budget_bytes() -> u64 {
    env_picture_hd_budget_mb()
        .unwrap_or_else(|| stream_budget_mb(shared_memory_adapter()))
        .saturating_mul(1 << 20)
}

/// The combined HD page budget shared by every `PictureStream` (the sprite
/// atlas's streamed pictures and the HD voxel pictures).
pub fn picture_hd_total_budget_bytes() -> u64 {
    env_picture_hd_budget_mb()
        .unwrap_or_else(|| total_budget_mb(shared_memory_adapter()))
        .saturating_mul(1 << 20)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn shared_memory_adapter() -> bool {
    crate::render::gpu::device_shared_memory()
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn shared_memory_adapter() -> bool {
    false
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn adapter_snapshot() -> Option<wgpu::AdapterInfo> {
    crate::render::gpu::device_identity().map(|identity| identity.adapter_info())
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn adapter_snapshot() -> Option<wgpu::AdapterInfo> {
    None
}

/// Remember that an HD picture stream fell back to game-pixel pictures after
/// GPU out-of-memory, for a one-time in-match notice to the player.
pub fn note_picture_hd_oom() {
    PICTURE_HD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .oom_notice = true;
}

/// Take the pending HD picture OOM notice, at most once per run.
pub fn take_picture_hd_oom_notice() -> bool {
    let mut registry = PICTURE_HD.lock().unwrap_or_else(PoisonError::into_inner);
    let pending = registry.oom_notice;
    registry.oom_notice = false;
    pending
}

/// Reserve a diagnostic slot for one `PictureStream`, or `None` when all
/// slots are in use (diagnostics only; the stream itself keeps working).
pub fn register_stream(budget: u64) -> Option<usize> {
    let mut registry = PICTURE_HD.lock().unwrap_or_else(PoisonError::into_inner);
    let streams = &mut registry.streams;
    if let Some(index) = streams.iter().position(|slot| !slot.active) {
        streams[index] = StreamSlot {
            active: true,
            stats: PictureHdStats {
                budget,
                ..Default::default()
            },
        };
        return Some(index);
    }
    if streams.len() >= MAX_PICTURE_STREAMS {
        return None;
    }
    streams.push(StreamSlot {
        active: true,
        stats: PictureHdStats {
            budget,
            ..Default::default()
        },
    });
    Some(streams.len() - 1)
}

/// Release a stream's diagnostic slot when the stream is dropped.
pub fn release_stream(slot: Option<usize>) {
    let Some(slot) = slot else { return };
    let mut registry = PICTURE_HD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = registry.streams.get_mut(slot) {
        *entry = StreamSlot::default();
    }
}

/// Publish the pool's byte/page counters after an upload or an OOM fallback.
/// The resident/pending counts keep their last summary values and
/// `counts_frame` says which hook clock they came from.
pub fn update_stream_pool(
    slot: Option<usize>,
    pages: u64,
    bytes: u64,
    budget: u64,
    frame: u64,
    stopped: bool,
) {
    let Some(slot) = slot else { return };
    let mut registry = PICTURE_HD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = registry.streams.get_mut(slot)
        && entry.active
    {
        entry.stats.pages = pages;
        entry.stats.bytes = bytes;
        entry.stats.budget = budget;
        entry.stats.frame = frame;
        entry.stats.stopped = stopped;
    }
}

/// Whether adding a new page of `new_page_bytes` to stream `slot` (whose pool
/// currently uses `current_bytes`) stays inside the combined HD page budget.
pub fn picture_hd_pool_has_room(
    slot: Option<usize>,
    current_bytes: u64,
    new_page_bytes: u64,
) -> bool {
    let cap = picture_hd_total_budget_bytes();
    let registry = PICTURE_HD.lock().unwrap_or_else(PoisonError::into_inner);
    let others = registry
        .streams
        .iter()
        .enumerate()
        .filter(|&(index, entry)| entry.active && Some(index) != slot)
        .map(|(_, entry)| entry.stats.bytes)
        .sum::<u64>();
    pool_has_room_within(cap, others, current_bytes, new_page_bytes)
}

fn pool_has_room_within(
    cap: u64,
    other_streams_bytes: u64,
    current_bytes: u64,
    new_page_bytes: u64,
) -> bool {
    other_streams_bytes
        .saturating_add(current_bytes)
        .saturating_add(new_page_bytes)
        <= cap
}

/// Publish the full counters computed by `PictureStream::summary`.
pub fn update_stream(slot: Option<usize>, stats: PictureHdStats) {
    let Some(slot) = slot else { return };
    let mut registry = PICTURE_HD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = registry.streams.get_mut(slot)
        && entry.active
    {
        entry.stats = stats;
    }
}

/// Snapshot the active stream counters, oldest slot first.
fn stream_snapshots() -> Vec<PictureHdStats> {
    PICTURE_HD
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .streams
        .iter()
        .filter(|slot| slot.active)
        .map(|slot| slot.stats)
        .collect()
}

/// Build the bounded GPU memory snapshot appended to a fatal wgpu error.
///
/// The wgpu allocator report exists on backends that track sub-allocations
/// (Vulkan and DX12 today) and is reported as unavailable elsewhere. Calling
/// `generate_allocator_report` only happens on this terminal error path.
pub fn fatal_report(device: Option<&wgpu::Device>, error: &wgpu::Error) -> String {
    let allocator = device.and_then(|device| device.generate_allocator_report());
    let limits = device.map(|device| device.limits());
    let streams = stream_snapshots();
    let adapter = adapter_snapshot();
    crate::util::crash::breadcrumb("gpu/memory_report", streams.len() as u32);
    format_report(
        adapter.as_ref(),
        limits.as_ref(),
        error,
        allocator.as_ref(),
        &streams,
    )
}

fn format_report(
    adapter: Option<&wgpu::AdapterInfo>,
    limits: Option<&wgpu::Limits>,
    error: &wgpu::Error,
    allocator: Option<&wgpu::AllocatorReport>,
    streams: &[PictureHdStats],
) -> String {
    let mut out = String::new();
    let error_display = one_line(&error.to_string(), 256);
    let error_debug = one_line(&format!("{error:?}"), 512);
    let source = std::error::Error::source(error)
        .map(|source| one_line(&source.to_string(), 512))
        .unwrap_or_else(|| "none".to_owned());
    let _ = writeln!(out, "gpu_memory_snapshot:");
    let _ = writeln!(out, "  wgpu_error={error_display:?}");
    let _ = writeln!(out, "  wgpu_error_debug={error_debug:?}");
    let _ = writeln!(out, "  wgpu_error_source={source:?}");
    match adapter {
        Some(adapter) => {
            let _ = writeln!(
                out,
                "  adapter: name={:?} vendor=0x{:04x} device=0x{:04x} type={:?} backend={:?} driver={:?} driver_info={:?}",
                adapter.name,
                adapter.vendor,
                adapter.device,
                adapter.device_type,
                adapter.backend,
                adapter.driver,
                adapter.driver_info
            );
        }
        None => {
            let _ = writeln!(out, "  adapter: unavailable");
        }
    }
    match limits {
        Some(limits) => {
            let _ = writeln!(
                out,
                "  limits: max_texture_dimension_2d={} max_buffer_size={}",
                limits.max_texture_dimension_2d, limits.max_buffer_size
            );
        }
        None => {
            let _ = writeln!(out, "  limits: unavailable");
        }
    }
    match allocator {
        Some(report) => {
            let _ = writeln!(
                out,
                "  allocator_report: total_allocated_bytes={} total_reserved_bytes={} allocations={} blocks={}",
                report.total_allocated_bytes,
                report.total_reserved_bytes,
                report.allocations.len(),
                report.blocks.len()
            );
            let mut top: Vec<&wgpu::wgt::AllocationReport> = report.allocations.iter().collect();
            top.sort_by_key(|allocation| std::cmp::Reverse(allocation.size));
            for (index, allocation) in top.into_iter().take(TOP_ALLOCATIONS).enumerate() {
                let label = sanitize_label(&allocation.name, 64);
                let _ = writeln!(
                    out,
                    "  allocator_top[{index}]: bytes={} label={label:?}",
                    allocation.size
                );
            }
        }
        None => {
            let _ = writeln!(out, "  allocator_report: unavailable");
        }
    }
    if streams.is_empty() {
        let _ = writeln!(out, "  picture_hd_streams: none");
    }
    for (index, stats) in streams.iter().enumerate() {
        let _ = writeln!(
            out,
            "  picture_hd[{index}]: pages={} bytes={} bytes_mib={} budget_bytes={} budget_mib={} frames_hd={} pending={} wanted={} frame={} counts_frame={} stopped={}",
            stats.pages,
            stats.bytes,
            stats.bytes >> 20,
            stats.budget,
            stats.budget >> 20,
            stats.frames_hd,
            stats.pending,
            stats.wanted,
            stats.frame,
            stats.counts_frame,
            stats.stopped
        );
    }
    out
}

/// Keep a report value on one line and cap its length.
fn one_line(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if out.len() >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(if ch.is_control() { ' ' } else { ch });
    }
    out
}

/// Allocation labels come from resource labels and may contain control
/// characters or long names; keep them short and printable ASCII.
fn sanitize_label(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if out.len() >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(if ch.is_ascii_graphic() || ch == ' ' {
            ch
        } else {
            '?'
        });
    }
    out
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct TestSource(&'static str);

    impl std::fmt::Display for TestSource {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.0)
        }
    }

    impl std::error::Error for TestSource {}

    #[test]
    fn fatal_report_summarizes_allocator_streams_and_error() {
        let adapter = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
        let limits = wgpu::Limits::default();
        let error = wgpu::Error::OutOfMemory {
            source: Box::new(TestSource("driver allocation failed")),
        };
        let allocator = wgpu::AllocatorReport {
            allocations: vec![
                wgpu::wgt::AllocationReport {
                    name: "Picture HD page\nline".into(),
                    offset: 0,
                    size: 36 * 1024 * 1024,
                },
                wgpu::wgt::AllocationReport {
                    name: "small".into(),
                    offset: 1,
                    size: 1024,
                },
            ],
            blocks: vec![wgpu::wgt::MemoryBlockReport {
                size: 64 * 1024 * 1024,
                allocations: 0..2,
            }],
            total_allocated_bytes: 36 * 1024 * 1024 + 1024,
            total_reserved_bytes: 64 * 1024 * 1024,
        };
        let streams = [
            PictureHdStats {
                pages: 22,
                bytes: 781 << 20,
                budget: 512 << 20,
                frames_hd: 3711,
                pending: 0,
                wanted: 2,
                frame: 610,
                counts_frame: 600,
                stopped: true,
            },
            PictureHdStats {
                pages: 1,
                bytes: 36 << 20,
                budget: 64 << 20,
                frames_hd: 12,
                pending: 1,
                wanted: 0,
                frame: 611,
                counts_frame: 600,
                stopped: false,
            },
        ];
        let text = format_report(
            Some(&adapter),
            Some(&limits),
            &error,
            Some(&allocator),
            &streams,
        );
        assert!(text.starts_with("gpu_memory_snapshot:\n"), "{text}");
        assert!(text.contains("wgpu_error=\"Out of Memory\""), "{text}");
        assert!(text.contains("driver allocation failed"), "{text}");
        assert!(text.contains("backend=Vulkan"), "{text}");
        assert!(
            text.contains("allocator_report: total_allocated_bytes="),
            "{text}"
        );
        assert!(
            text.contains("allocator_top[0]: bytes=37748736 label=\"Picture HD page?line\""),
            "{text}"
        );
        assert!(text.contains("picture_hd[0]: pages=22"), "{text}");
        assert!(
            text.contains("bytes_mib=781 budget_bytes=536870912 budget_mib=512"),
            "{text}"
        );
        assert!(
            text.contains("frame=610 counts_frame=600 stopped=true"),
            "{text}"
        );
        assert!(text.contains("picture_hd[1]: pages=1"), "{text}");
        assert!(text.contains("stopped=false"), "{text}");
    }

    #[test]
    fn fatal_report_without_allocator_says_unavailable() {
        let adapter = wgpu::AdapterInfo::new(wgpu::DeviceType::IntegratedGpu, wgpu::Backend::Gl);
        let error = wgpu::Error::OutOfMemory {
            source: Box::new(TestSource("out of memory")),
        };
        let text = format_report(
            Some(&adapter),
            Some(&wgpu::Limits::default()),
            &error,
            None,
            &[],
        );
        assert!(text.contains("allocator_report: unavailable"), "{text}");
        assert!(text.contains("picture_hd_streams: none"), "{text}");
        assert!(text.contains("source=\"out of memory\""), "{text}");
        let text = format_report(None, None, &error, None, &[]);
        assert!(text.contains("adapter: unavailable"), "{text}");
        assert!(text.contains("limits: unavailable"), "{text}");
    }

    #[test]
    fn stream_slots_register_update_and_release() {
        let first = register_stream(512 << 20).expect("slot");
        let second = register_stream(64 << 20).expect("slot");
        assert_ne!(first, second);
        update_stream_pool(Some(first), 3, 100 << 20, 512 << 20, 610, false);
        update_stream(
            Some(second),
            PictureHdStats {
                pages: 1,
                bytes: 36 << 20,
                budget: 64 << 20,
                frames_hd: 7,
                pending: 1,
                wanted: 2,
                frame: 611,
                counts_frame: 600,
                stopped: false,
            },
        );
        {
            let registry = PICTURE_HD.lock().unwrap_or_else(PoisonError::into_inner);
            let first_stats = registry.streams[first].stats;
            assert_eq!(first_stats.pages, 3);
            assert_eq!(first_stats.bytes, 100 << 20);
            assert_eq!(first_stats.budget, 512 << 20);
            assert_eq!(first_stats.frame, 610);
            assert!(!first_stats.stopped);
            let second_stats = registry.streams[second].stats;
            assert_eq!(second_stats.frames_hd, 7);
            assert_eq!(second_stats.pending, 1);
            assert_eq!(second_stats.wanted, 2);
        }
        release_stream(Some(first));
        release_stream(Some(second));
        let registry = PICTURE_HD.lock().unwrap_or_else(PoisonError::into_inner);
        assert!(!registry.streams[first].active);
        assert!(!registry.streams[second].active);
    }

    #[test]
    fn picture_hd_oom_notice_is_taken_once() {
        note_picture_hd_oom();
        assert!(take_picture_hd_oom_notice());
        assert!(!take_picture_hd_oom_notice());
    }

    #[cfg(not(any(target_os = "android", target_os = "horizon")))]
    #[test]
    fn desktop_hd_budgets_drop_for_shared_memory_graphics() {
        assert_eq!(stream_budget_mb(false), 512);
        assert_eq!(stream_budget_mb(true), 256);
        assert_eq!(total_budget_mb(false), 512);
        assert_eq!(total_budget_mb(true), 256);
    }

    #[test]
    fn combined_hd_budget_counts_other_streams_and_saturates() {
        let cap = 512 << 20;
        assert!(pool_has_room_within(cap, 400 << 20, 0, 112 << 20));
        assert!(!pool_has_room_within(cap, 400 << 20, 0, 113 << 20));
        assert!(!pool_has_room_within(cap, 0, u64::MAX, 1));
    }
}
