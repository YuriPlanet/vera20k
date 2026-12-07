//! A cache hint (VERA-only, sim-scale; results unchanged): ask the processor
//! to start loading memory the caller will read soon.
//!
//! A walk over many large records that live apart, such as the live object
//! pass over 20,000 units of about 2 KB each, finds every record out of the
//! cache: together they are several times the last cache level, so each
//! turn's first reads wait for main memory. Asking for a record a few turns
//! early lets that wait overlap the turns in between.
//!
//! The hint reads no value and cannot fault, so no result depends on it. A
//! target without a prefetch instruction (the browser build) does nothing,
//! and its callers skip the lookups that would aim it ([`ENABLED`]).

/// Whether this target has a prefetch instruction: callers skip the lookups
/// that aim a hint where it has none.
pub const ENABLED: bool = cfg!(any(target_arch = "aarch64", target_arch = "x86_64"));

/// The distance between the addresses asked for: one cache line (Apple's
/// processors use 128-byte lines; the others VERA runs on use 64).
const LINE: usize = if cfg!(all(target_arch = "aarch64", target_vendor = "apple")) {
    128
} else {
    64
};

/// How many entries ahead a commit loop over planned objects asks for what
/// it will write of an object's record. A commit step that writes a counter
/// or a pose takes about a tenth of a microsecond, as long as main memory
/// takes to answer, so the hint needs a few steps to arrive in time.
pub const COMMIT_AHEAD: usize = 8;

/// Ask the processor to start loading the line that holds `address`, which
/// need not point at a value: the hint reads nothing there.
#[inline(always)]
pub fn prefetch_line(address: *const u8) {
    line(address);
}

/// Ask the processor to start loading all of `value`: every line from the
/// one that holds its first byte to the one that holds its last.
#[inline(always)]
pub fn prefetch<T>(value: &T) {
    let size = std::mem::size_of::<T>();
    if size == 0 {
        return;
    }
    let start = std::ptr::from_ref(value).cast::<u8>();
    let skew = start.addr() % LINE;
    let mut address = start.wrapping_sub(skew);
    for _ in 0..(skew + size).div_ceil(LINE) {
        line(address);
        address = address.wrapping_add(LINE);
    }
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
fn line(address: *const u8) {
    // SAFETY: PRFM is a hint. It reads no value the program can see, writes
    // nothing and never faults, whatever the address.
    unsafe {
        std::arch::asm!(
            "prfm pldl1keep, [{address}]",
            address = in(reg) address,
            options(nostack, preserves_flags, readonly)
        );
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn line(address: *const u8) {
    use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
    // SAFETY: PREFETCHT0 is a hint. It reads no value the program can see,
    // writes nothing and never faults, whatever the address.
    #[allow(unused_unsafe, reason = "safe to call from Rust 1.87 on")]
    unsafe {
        _mm_prefetch(address.cast::<i8>(), _MM_HINT_T0);
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
#[inline(always)]
fn line(_address: *const u8) {}
