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
use std::sync::atomic::{AtomicBool, Ordering};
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
    pub stopped: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct StreamSlot {
    active: bool,
    stats: PictureHdStats,
}

static STREAMS: Mutex<Vec<StreamSlot>> = Mutex::new(Vec::new());
static ADAPTER: Mutex<Option<wgpu::AdapterInfo>> = Mutex::new(None);
static SHARED_MEMORY_ADAPTER: AtomicBool = AtomicBool::new(false);

/// Remember whether the active adapter shares system memory. Called when a
/// device is created, before the sprite atlas picks its HD picture budget.
pub fn note_adapter(info: &wgpu::AdapterInfo) {
    let shared = crate::render::gpu::shared_memory_graphics(info.backend, info.device_type);
    SHARED_MEMORY_ADAPTER.store(shared, Ordering::Relaxed);
    *ADAPTER.lock().unwrap_or_else(PoisonError::into_inner) = Some(info.clone());
}

fn adapter_snapshot() -> Option<wgpu::AdapterInfo> {
    ADAPTER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Whether the adapter chosen by `GpuContext` draws from shared system memory.
pub fn shared_memory_adapter() -> bool {
    SHARED_MEMORY_ADAPTER.load(Ordering::Relaxed)
}

/// Reserve a diagnostic slot for one `PictureStream`, or `None` when all
/// slots are in use (diagnostics only; the stream itself keeps working).
pub fn register_stream(budget: u64) -> Option<usize> {
    let mut streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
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
    let mut streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = streams.get_mut(slot) {
        *entry = StreamSlot::default();
    }
}

/// Publish the pool's byte/page counters after an upload or an OOM fallback.
/// The resident/pending counts keep their last summary values until the next
/// periodic summary refreshes them.
pub fn update_stream_pool(slot: Option<usize>, pages: u64, bytes: u64, budget: u64, stopped: bool) {
    let Some(slot) = slot else { return };
    let mut streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = streams.get_mut(slot)
        && entry.active
    {
        entry.stats.pages = pages;
        entry.stats.bytes = bytes;
        entry.stats.budget = budget;
        entry.stats.stopped = stopped;
    }
}

/// Publish the full counters computed by `PictureStream::summary`.
pub fn update_stream(slot: Option<usize>, stats: PictureHdStats) {
    let Some(slot) = slot else { return };
    let mut streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = streams.get_mut(slot)
        && entry.active
    {
        entry.stats = stats;
    }
}

/// Snapshot the active stream counters, oldest slot first.
fn stream_snapshots() -> Vec<PictureHdStats> {
    STREAMS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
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
pub fn fatal_report(device: &wgpu::Device, error: &wgpu::Error) -> String {
    let allocator = device.generate_allocator_report();
    let streams = stream_snapshots();
    let adapter = adapter_snapshot();
    crate::util::crash::breadcrumb("gpu/memory_report", streams.len() as u32);
    format_report(
        adapter.as_ref(),
        &device.limits(),
        error,
        allocator.as_ref(),
        &streams,
    )
}

fn format_report(
    adapter: Option<&wgpu::AdapterInfo>,
    limits: &wgpu::Limits,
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
    let _ = writeln!(
        out,
        "  limits: max_texture_dimension_2d={} max_buffer_size={}",
        limits.max_texture_dimension_2d, limits.max_buffer_size
    );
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
            "  picture_hd[{index}]: pages={} bytes={} bytes_mib={} budget_bytes={} budget_mib={} frames_hd={} pending={} wanted={} stopped={}",
            stats.pages,
            stats.bytes,
            stats.bytes >> 20,
            stats.budget,
            stats.budget >> 20,
            stats.frames_hd,
            stats.pending,
            stats.wanted,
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
                stopped: true,
            },
            PictureHdStats {
                pages: 1,
                bytes: 36 << 20,
                budget: 64 << 20,
                frames_hd: 12,
                pending: 1,
                wanted: 0,
                stopped: false,
            },
        ];
        let text = format_report(Some(&adapter), &limits, &error, Some(&allocator), &streams);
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
        assert!(text.contains("picture_hd[1]: pages=1"), "{text}");
        assert!(text.contains("stopped=true"), "{text}");
    }

    #[test]
    fn fatal_report_without_allocator_says_unavailable() {
        let adapter = wgpu::AdapterInfo::new(wgpu::DeviceType::IntegratedGpu, wgpu::Backend::Gl);
        let error = wgpu::Error::OutOfMemory {
            source: Box::new(TestSource("out of memory")),
        };
        let text = format_report(Some(&adapter), &wgpu::Limits::default(), &error, None, &[]);
        assert!(text.contains("allocator_report: unavailable"), "{text}");
        assert!(text.contains("picture_hd_streams: none"), "{text}");
        assert!(text.contains("source=\"out of memory\""), "{text}");
    }

    #[test]
    fn stream_slots_register_update_and_release() {
        let first = register_stream(512 << 20).expect("slot");
        let second = register_stream(64 << 20).expect("slot");
        assert_ne!(first, second);
        update_stream_pool(Some(first), 3, 100 << 20, 512 << 20, false);
        update_stream(
            Some(second),
            PictureHdStats {
                pages: 1,
                bytes: 36 << 20,
                budget: 64 << 20,
                frames_hd: 7,
                pending: 1,
                wanted: 2,
                stopped: false,
            },
        );
        {
            let streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
            let first_stats = streams[first].stats;
            assert_eq!(first_stats.pages, 3);
            assert_eq!(first_stats.bytes, 100 << 20);
            assert_eq!(first_stats.budget, 512 << 20);
            assert!(!first_stats.stopped);
            let second_stats = streams[second].stats;
            assert_eq!(second_stats.frames_hd, 7);
            assert_eq!(second_stats.pending, 1);
            assert_eq!(second_stats.wanted, 2);
        }
        release_stream(Some(first));
        release_stream(Some(second));
        let streams = STREAMS.lock().unwrap_or_else(PoisonError::into_inner);
        assert!(!streams[first].active);
        assert!(!streams[second].active);
    }
}
