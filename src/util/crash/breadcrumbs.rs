//! Fixed-size, allocation-free breadcrumb ring for crash and hang reports.
//!
//! Callers record low-frequency lifecycle milestones (startup phases, screen
//! changes, loading/save/load boundaries, watchdog events). The ring uses
//! per-slot seqlocks plus a short best-effort writer lock, so panic, hang and
//! native signal/exception handlers can snapshot it without taking a blocking
//! lock or allocating. Labels are sanitized ASCII copied inline into the slot;
//! `fill_async` formats up to the newest [`ASYNC_LIMIT`] entries into a
//! caller-provided stack buffer for signal/exception handlers.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering, fence};

pub const MAX_BREADCRUMBS: usize = 32;
pub const MAX_LABEL_BYTES: usize = 32;
const ASYNC_LIMIT: usize = 16;
const MAX_LINE_BYTES: usize = 128;

struct Slot {
    seq: AtomicU32,
    record_seq: AtomicU32,
    at_ms: AtomicU32,
    label: [AtomicU8; MAX_LABEL_BYTES],
    len: AtomicU8,
    detail: AtomicU32,
}

impl Slot {
    const fn new() -> Self {
        Self {
            seq: AtomicU32::new(0),
            record_seq: AtomicU32::new(0),
            at_ms: AtomicU32::new(0),
            label: [const { AtomicU8::new(0) }; MAX_LABEL_BYTES],
            len: AtomicU8::new(0),
            detail: AtomicU32::new(0),
        }
    }
}

static SLOTS: [Slot; MAX_BREADCRUMBS] = [const { Slot::new() }; MAX_BREADCRUMBS];
static NEXT_SEQ: AtomicU32 = AtomicU32::new(0);
static WRITE_LOCK: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
struct RawBreadcrumb {
    seq: u32,
    at_ms: u32,
    len: u8,
    detail: u32,
    label: [u8; MAX_LABEL_BYTES],
}

impl RawBreadcrumb {
    const fn empty() -> Self {
        Self {
            seq: 0,
            at_ms: 0,
            len: 0,
            detail: 0,
            label: [0; MAX_LABEL_BYTES],
        }
    }

    fn label(&self) -> &str {
        let len = usize::from(self.len).min(MAX_LABEL_BYTES);
        std::str::from_utf8(&self.label[..len]).unwrap_or("?")
    }
}

/// One decoded breadcrumb, ordered oldest to newest by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breadcrumb {
    pub age_ms: u64,
    pub label: String,
    pub detail: u32,
}

/// Millisecond clock that stays safe inside signal and exception handlers.
/// It must not touch a lazily initialized global (such as observability's
/// monotonic origin): a crash can interrupt that initialization and leave the
/// `OnceLock` locked forever. Only the low 32 bits are compared, so ages are
/// exact for runs younger than ~24 days and clamp to zero across clock jumps.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn age_ms(now_ms: u64, then_ms: u32) -> u64 {
    let delta = (now_ms as u32).wrapping_sub(then_ms) as i32;
    if delta > 0 { delta as u64 } else { 0 }
}

fn sanitize_byte(byte: u8) -> u8 {
    if byte.is_ascii_graphic() && byte != b'"' && byte != b'\\' {
        byte
    } else if byte == b' ' {
        b'_'
    } else {
        b'?'
    }
}

fn copy_label(parts: &[&str], out: &mut [u8; MAX_LABEL_BYTES]) -> usize {
    let mut len = 0usize;
    for part in parts {
        for &byte in part.as_bytes() {
            if len == MAX_LABEL_BYTES {
                break;
            }
            out[len] = sanitize_byte(byte);
            len += 1;
        }
    }
    if len == 0 {
        out[0] = b'?';
        len = 1;
    }
    len
}

fn record_parts(parts: &[&str], detail: u32) {
    record_parts_at(parts, detail, None);
}

/// `at_ms` overrides the wall clock only in tests; production passes `None`
/// so the timestamp is taken while holding the writer lock.
fn record_parts_at(parts: &[&str], detail: u32, at_ms: Option<u32>) {
    let mut label = [0u8; MAX_LABEL_BYTES];
    let len = copy_label(parts, &mut label);
    if len == 0 {
        return;
    }
    // Short best-effort writer spin: a contended call skips the breadcrumb
    // rather than blocking a game thread or a signal handler.
    let mut spins = 0usize;
    loop {
        if WRITE_LOCK
            .compare_exchange(0, 1, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            break;
        }
        spins += 1;
        if spins >= 128 {
            return;
        }
        std::hint::spin_loop();
    }
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let slot = &SLOTS[(seq as usize) % MAX_BREADCRUMBS];
    let previous = slot.seq.load(Ordering::Relaxed);
    // Seqlock: odd means this slot is being rewritten.
    slot.seq
        .store(previous.wrapping_add(1) | 1, Ordering::Relaxed);
    let at_ms = at_ms.unwrap_or_else(|| now_ms() as u32);
    slot.record_seq.store(seq, Ordering::Relaxed);
    slot.at_ms.store(at_ms, Ordering::Relaxed);
    for (index, value) in label.iter().enumerate() {
        slot.label[index].store(*value, Ordering::Relaxed);
    }
    slot.len.store(len as u8, Ordering::Relaxed);
    slot.detail.store(detail, Ordering::Relaxed);
    slot.seq.store(previous.wrapping_add(2), Ordering::Release);
    WRITE_LOCK.store(0, Ordering::Release);
}

/// Record one milestone. `label` is sanitized to ASCII and truncated to
/// [`MAX_LABEL_BYTES`]; `detail` carries a small integer such as a screen code.
pub fn record(label: &str, detail: u32) {
    record_parts(&[label], detail);
}

/// Record a `stage/phase` milestone without allocating.
pub fn record_stage(stage: &str, phase: &str, detail: u32) {
    record_parts(&[stage, "/", phase], detail);
}

fn read_slot(slot: &Slot) -> Option<RawBreadcrumb> {
    let before = slot.seq.load(Ordering::Acquire);
    if before == 0 || before & 1 != 0 {
        return None;
    }
    let record_seq = slot.record_seq.load(Ordering::Relaxed);
    let at_ms = slot.at_ms.load(Ordering::Relaxed);
    let len = slot.len.load(Ordering::Relaxed);
    let detail = slot.detail.load(Ordering::Relaxed);
    let mut label = [0u8; MAX_LABEL_BYTES];
    for (index, value) in label.iter_mut().enumerate() {
        *value = slot.label[index].load(Ordering::Relaxed);
    }
    fence(Ordering::Acquire);
    let after = slot.seq.load(Ordering::Acquire);
    if before != after {
        return None;
    }
    Some(RawBreadcrumb {
        seq: record_seq,
        at_ms,
        len,
        detail,
        label,
    })
}

fn collect_raw() -> ([RawBreadcrumb; MAX_BREADCRUMBS], usize) {
    let mut raw = [RawBreadcrumb::empty(); MAX_BREADCRUMBS];
    let mut count = 0usize;
    for slot in &SLOTS {
        if let Some(entry) = read_slot(slot) {
            raw[count] = entry;
            count += 1;
        }
    }
    // Insertion sort by record sequence; at most 32 entries. Timestamps can
    // repeat within one millisecond or jump backwards, while sequence numbers
    // keep the true write order across those cases.
    for index in 1..count {
        let current = raw[index];
        let mut hole = index;
        while hole > 0 && (current.seq.wrapping_sub(raw[hole - 1].seq) as i32) < 0 {
            raw[hole] = raw[hole - 1];
            hole -= 1;
        }
        raw[hole] = current;
    }
    (raw, count)
}

/// Snapshot all retained breadcrumbs, oldest first. Allocates, so never call
/// from a signal or exception handler (`fill_async` is the handler-safe path).
pub fn snapshot() -> Vec<Breadcrumb> {
    let now = now_ms();
    let (raw, count) = collect_raw();
    raw[..count]
        .iter()
        .map(|entry| Breadcrumb {
            age_ms: age_ms(now, entry.at_ms),
            label: entry.label().to_owned(),
            detail: entry.detail,
        })
        .collect()
}

/// Report-file lines (`breadcrumb={...}`) for the newest retained entries.
pub fn format_lines() -> String {
    let mut out = String::new();
    for entry in snapshot() {
        out.push_str(&format!(
            "breadcrumb={{\"age_ms\":{},\"label\":\"{}\",\"detail\":{}}}\n",
            entry.age_ms, entry.label, entry.detail
        ));
    }
    out
}

fn push_bytes(buffer: &mut [u8], len: &mut usize, bytes: &[u8]) {
    let remaining = buffer.len().saturating_sub(*len);
    let count = bytes.len().min(remaining);
    buffer[*len..*len + count].copy_from_slice(&bytes[..count]);
    *len += count;
}

fn push_decimal(buffer: &mut [u8], len: &mut usize, mut value: u64) {
    let mut digits = [0u8; 20];
    let mut count = 0usize;
    loop {
        digits[count] = b'0' + (value % 10) as u8;
        count += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    while count > 0 {
        count -= 1;
        push_bytes(buffer, len, &digits[count..count + 1]);
    }
}

/// Handler-safe formatter: writes up to the newest [`ASYNC_LIMIT`] entries as
/// `breadcrumb={...}\n` lines into `buffer` and returns the bytes written.
/// No allocation, no locks; a torn slot is skipped.
pub fn fill_async(buffer: &mut [u8]) -> usize {
    let now = now_ms();
    let (raw, count) = collect_raw();
    let start = count.saturating_sub(ASYNC_LIMIT);
    let mut out = 0usize;
    for entry in &raw[start..count] {
        let mut line = [0u8; MAX_LINE_BYTES];
        let mut line_len = 0usize;
        push_bytes(&mut line, &mut line_len, b"breadcrumb={\"age_ms\":");
        push_decimal(&mut line, &mut line_len, age_ms(now, entry.at_ms));
        push_bytes(&mut line, &mut line_len, b",\"label\":\"");
        push_bytes(&mut line, &mut line_len, entry.label().as_bytes());
        push_bytes(&mut line, &mut line_len, b"\",\"detail\":");
        push_decimal(&mut line, &mut line_len, u64::from(entry.detail));
        push_bytes(&mut line, &mut line_len, b"}\n");
        if out + line_len > buffer.len() {
            break;
        }
        buffer[out..out + line_len].copy_from_slice(&line[..line_len]);
        out += line_len;
    }
    out
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn records_sanitized_breadcrumbs_and_formats_report_lines() {
        let _guard = TEST_LOCK.lock().unwrap();
        record("screen/main menu", 3);
        record_stage("startup", "app ready", 7);
        let entries = snapshot();
        assert!(
            entries
                .iter()
                .any(|entry| entry.label == "screen/main_menu" && entry.detail == 3),
            "missing sanitized breadcrumb: {entries:?}"
        );
        assert!(
            entries
                .iter()
                .any(|entry| entry.label == "startup/app_ready" && entry.detail == 7),
            "missing stage breadcrumb: {entries:?}"
        );
        let lines = format_lines();
        assert!(lines.contains("breadcrumb={\"age_ms\":"));
        assert!(lines.contains("\"label\":\"screen/main_menu\",\"detail\":3}"));
    }

    #[test]
    fn ordering_uses_sequence_number_for_equal_times_and_clock_rollback() {
        let _guard = TEST_LOCK.lock().unwrap();
        record_parts_at(&["test/order-a"], 1, Some(1_000));
        record_parts_at(&["test/order-b"], 2, Some(1_000));
        record_parts_at(&["test/order-c"], 3, Some(500));
        let entries = snapshot();
        let position = |label: &str| {
            entries
                .iter()
                .position(|entry| entry.label == label)
                .expect(label)
        };
        assert!(position("test/order-a") < position("test/order-b"));
        assert!(position("test/order-b") < position("test/order-c"));
    }

    #[test]
    fn async_formatter_fits_a_fixed_stack_buffer_and_keeps_newest_entries() {
        let _guard = TEST_LOCK.lock().unwrap();
        for index in 0..24u32 {
            let label = format!("test/item-{index}");
            record(&label, index);
        }
        let mut buffer = [0u8; 2048];
        let len = fill_async(&mut buffer);
        let text = std::str::from_utf8(&buffer[..len]).expect("ascii");
        assert!(text.contains("\"label\":\"test/item-23\""));
        assert!(!text.contains("\"label\":\"test/item-0\""));
        assert!(len <= buffer.len());
        // A tiny buffer truncates cleanly on a line boundary instead of panicking.
        let mut tiny = [0u8; 16];
        let _ = fill_async(&mut tiny);
    }
}
