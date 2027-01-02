//! The integer primitives every operator is built from (RFC 0003 sections
//! 4.3 to 4.5): rescaling, truncating division and the integer square root.
//! Only unsigned division and shifts below the operand width appear, so no
//! result depends on how a platform treats signed overflow, negative shifts
//! or signed division.

use crate::Dtype;

/// Smallest multiplier of a normalized rescale below the largest shift.
pub const REQUANT_M_MIN_NORMAL: u16 = 32_768;
/// Shift range of a rescale.
pub const REQUANT_N_MIN: u8 = 1;
pub const REQUANT_N_MAX: u8 = 62;

/// One rescale `y = floor((acc · m + 2^(n−1)) / 2^n)`, saturated to the
/// narrow symmetric range of the output type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Requant {
    /// In `[1, 65535]`.
    pub m: u16,
    /// In `[1, 62]`.
    pub n: u8,
}

impl Requant {
    /// Whether `(m, n)` lies in the domain and is the one normalized form
    /// of its scale: `m ≥ 1`, `1 ≤ n ≤ 62`, and `m ≥ 32768` unless `n = 62`.
    pub const fn is_valid(self) -> bool {
        self.m >= 1
            && self.n >= REQUANT_N_MIN
            && self.n <= REQUANT_N_MAX
            && (self.m >= REQUANT_M_MIN_NORMAL || self.n == REQUANT_N_MAX)
    }
}

/// The largest magnitude a rescale or `ResAdd` writes for `out`: 127 for
/// `i8`, 32767 for `i16` (narrow symmetric saturation). `i32` is never
/// saturated.
pub const fn saturation(out: Dtype) -> i32 {
    match out {
        Dtype::I8 => 127,
        Dtype::I16 => 32_767,
        Dtype::I32 => i32::MAX,
    }
}

/// Clamps `value` to `[-saturation(out), saturation(out)]`.
pub const fn saturate(value: i64, out: Dtype) -> i32 {
    let max = saturation(out) as i64;
    if value > max {
        max as i32
    } else if value < -max {
        -max as i32
    } else {
        value as i32
    }
}

/// Rescales `acc` (an `i32` accumulator or a segmented sum) to `out`, which
/// is `i8` or `i16`.
///
/// Sign and magnitude are handled apart so the shift is unsigned: for
/// `a = |acc|`, `mag = (a·m + 2^(n−1) − [acc < 0]) >> n` and the result is
/// `±mag`, which equals `floor((acc·m + 2^(n−1)) / 2^n)` (ties round toward
/// +∞). The magnitude saturates before it narrows, so a wide `acc` whose
/// rescaled value does not fit can never wrap to the other sign. The loader
/// bounds `|acc|` so that `a·m + 2^(n−1) < 2^62`.
pub const fn requant(acc: i64, rq: Requant, out: Dtype) -> i32 {
    if acc == 0 {
        return 0;
    }
    let negative = acc < 0;
    let a = acc.unsigned_abs();
    let round = (1u64 << (rq.n - 1)) - negative as u64;
    let mag = a.wrapping_mul(rq.m as u64).wrapping_add(round) >> rq.n;
    let max = saturation(out) as u64;
    let mag = (if mag > max { max } else { mag }) as i32;
    if negative { -mag } else { mag }
}

/// `sign(a) · (|a| / b)`, truncating toward zero, for a divisor `b ≥ 1`
/// that the loader's bounds guarantee. Only unsigned division is used.
pub const fn div_trunc(a: i32, b: u32) -> i32 {
    let q = a.unsigned_abs() / b;
    if a < 0 {
        (q as i32).wrapping_neg()
    } else {
        q as i32
    }
}

/// `floor(sqrt(v))` by bitwise digit-by-digit (restoring) extraction, a
/// fixed 16 steps for every `u32`.
pub const fn isqrt(v: u32) -> u32 {
    let mut rem = v;
    let mut root = 0u32;
    let mut bit = 1u32 << 30;
    while bit != 0 {
        if rem >= root + bit {
            rem -= root + bit;
            root = (root >> 1) + bit;
        } else {
            root >>= 1;
        }
        bit >>= 2;
    }
    root
}
