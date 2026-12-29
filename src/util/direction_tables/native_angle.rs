//! Active-retail delta-to-facing conversion.
//!
//! The finite path stores both inputs as `f32`, indexes a fixed arctangent
//! table, performs quadrant correction, then converts radians with the native
//! 65,534-unit scale. See
//! `docs/research/substrate/tables/FACING_DIRECTION_SUBSTRATE_STUDY.md`.

use crate::util::sync::OnceLock;

use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53, X87Ordering, X87Value};

use super::native_angle_table::{ATAN_HEAD, ATAN_TAIL_DELTAS};

const ATAN_TABLE_LEN: usize = 4_097;
const ATAN_STEP: NativeF32Bits = NativeF32Bits::from_bits(0x3cc7_fe84);
const PI_OVER_TWO_F32: NativeF32Bits = NativeF32Bits::from_bits(0x3fc9_0fdb);
const PI_F64: NativeF64Bits = NativeF64Bits::from_bits(0x4009_21fb_5444_2d18);
const PI_OVER_TWO_F64: NativeF64Bits = NativeF64Bits::from_bits(0x3ff9_21fb_5444_2d18);
const FACING_SCALE_F64: NativeF64Bits = NativeF64Bits::from_bits(0xc0c4_5f07_af68_ecef);
/// `0x007E2810`: -2pi/65534, the radians of one DirStruct unit.
const RADIANS_PER_FACING_UNIT_F64: NativeF64Bits = NativeF64Bits::from_bits(0xbf19_222d_989f_5e57);

static ATAN_BITS: OnceLock<[u32; ATAN_TABLE_LEN]> = OnceLock::new();

fn atan_bits() -> &'static [u32; ATAN_TABLE_LEN] {
    ATAN_BITS.get_or_init(|| {
        let mut bits = [0_u32; ATAN_TABLE_LEN];
        bits[..ATAN_HEAD.len()].copy_from_slice(&ATAN_HEAD);
        for (offset, delta) in ATAN_TAIL_DELTAS.iter().copied().enumerate() {
            let index = ATAN_HEAD.len() + offset;
            bits[index] = bits[index - 1] + u32::from(delta);
        }
        bits
    })
}

fn load_f32(bits: NativeF32Bits) -> X87Value {
    X87Chop53::load_f32(bits).expect("active-retail angle constants are finite normal f32")
}

fn load_f64(bits: NativeF64Bits) -> X87Value {
    X87Chop53::load_f64(bits).expect("active-retail angle constants are finite normal f64")
}

#[cfg(any(debug_assertions, all(test, tests_util)))]
fn stored_i32(value: i32) -> X87Value {
    let bits = X87Chop53::store_f32(X87Chop53::load_i32(value))
        .expect("every i32 is representable in the verified normal f32 domain");
    load_f32(bits)
}

#[cfg(any(debug_assertions, all(test, tests_util)))]
fn native_atan2(y: i32, x: i32) -> X87Value {
    native_atan2_f32(
        X87Chop53::store_f32(stored_i32(y)).unwrap(),
        X87Chop53::store_f32(stored_i32(x)).unwrap(),
    )
}

/// Hardware `f64` fast path for the arctangent table index of finite nonzero `x`.
///
/// The x87 path performs two 53-bit chopped divisions (`(y / x) / ATAN_STEP`),
/// converts with `ftol_i64` narrowed to `i32`, and takes `unsigned_abs`. Relative
/// to IEEE nearest-even `f64`, the two divisions differ by at most a few ULPs
/// (`< 1e-14 * |pos|`). We return `Some(index)` only when `abs_pos < 2e9` (so
/// `i64 as i32` cannot wrap) AND either `abs_pos >= 4097.5` (guaranteed saturated
/// `>= ATAN_TABLE_LEN`) or `abs_pos.fract()` stays more than `1e-8` away from any
/// integer boundary (more than 10^6x wider than worst-case ULP error).
#[inline]
fn fast_atan_table_index(yf: f32, xf: f32) -> Option<usize> {
    if !xf.is_finite() || !yf.is_finite() || xf == 0.0 {
        return None;
    }
    if yf == 0.0 {
        return Some(0);
    }
    let step = f64::from(f32::from_bits(ATAN_STEP.bits()));
    let abs_pos = ((f64::from(yf) / f64::from(xf)) / step).abs();
    if !(abs_pos < 2_000_000_000.0) {
        return None;
    }
    if abs_pos >= (ATAN_TABLE_LEN as f64) + 0.5 {
        return Some(ATAN_TABLE_LEN);
    }
    let frac = abs_pos.fract();
    if frac > 1e-8 && frac < 1.0 - 1e-8 {
        Some(abs_pos as usize)
    } else {
        None
    }
}

/// Reference x87 implementation of [`native_atan2_f32`], used on boundary inputs
/// and checked against the fast path in debug builds.
fn native_atan2_f32_x87(y: NativeF32Bits, x: NativeF32Bits) -> X87Value {
    let zero = load_f32(NativeF32Bits::POSITIVE_ZERO);
    let y = load_f32(y);
    let x = load_f32(x);

    if X87Chop53::compare(x, zero) == X87Ordering::Equal {
        return match X87Chop53::compare(y, zero) {
            X87Ordering::Equal => zero,
            X87Ordering::Greater => load_f32(PI_OVER_TWO_F32),
            X87Ordering::Less => load_f32(NativeF32Bits::from_bits(0xbfc9_0fdb)),
        };
    }

    let ratio = X87Chop53::div(y, x).expect("the nonzero divisor was checked");
    let table_position =
        X87Chop53::div(ratio, load_f32(ATAN_STEP)).expect("the table step is nonzero");
    let index = (X87Chop53::ftol_i64(table_position)
        .expect("finite i32 ratios fit the native integer-conversion domain")
        as i32)
        .unsigned_abs() as usize;
    let mut angle = if index < ATAN_TABLE_LEN {
        load_f32(NativeF32Bits::from_bits(atan_bits()[index]))
    } else {
        load_f32(PI_OVER_TWO_F32)
    };

    if X87Chop53::compare(x, zero) == X87Ordering::Less {
        angle = X87Chop53::sub(load_f64(PI_F64), angle);
    }
    if X87Chop53::compare(y, zero) == X87Ordering::Less {
        angle = X87Chop53::neg(angle);
    }
    angle
}

/// Original 4CB3D0 finite f32-input kernel. The 4CAE30 double wrapper first
/// stores each argument as f32, then executes the same table and quadrants.
#[inline]
pub fn native_atan2_f32(y: NativeF32Bits, x: NativeF32Bits) -> X87Value {
    let yf = f32::from_bits(y.bits());
    let xf = f32::from_bits(x.bits());
    if xf == 0.0 && yf.is_finite() {
        let result = if yf == 0.0 {
            load_f32(NativeF32Bits::POSITIVE_ZERO)
        } else if yf > 0.0 {
            load_f32(PI_OVER_TWO_F32)
        } else {
            load_f32(NativeF32Bits::from_bits(0xbfc9_0fdb))
        };
        debug_assert_eq!(result, native_atan2_f32_x87(y, x));
        return result;
    }
    if let Some(index) = fast_atan_table_index(yf, xf) {
        let mut angle = if index < ATAN_TABLE_LEN {
            load_f32(NativeF32Bits::from_bits(atan_bits()[index]))
        } else {
            load_f32(PI_OVER_TWO_F32)
        };
        if xf < 0.0 {
            angle = X87Chop53::sub(load_f64(PI_F64), angle);
        }
        if yf < 0.0 {
            angle = X87Chop53::neg(angle);
        }
        debug_assert_eq!(angle, native_atan2_f32_x87(y, x));
        return angle;
    }
    native_atan2_f32_x87(y, x)
}

/// `Math::AtanFromTable @ 0x004CADE0`: the arctangent of one double.
///
/// gamemd-derived (disassembly read 2026-10-07): the argument is stored as
/// binary32 (`FST float`), but the index divides the full double, still on the
/// stack, by the binary32 step (`FDIV float [0x008650B8]`). The index is
/// `|ftol(...)|`; 0x1001 or more reads binary32 pi/2 (`0x007E897C`). The entry
/// is negated when the binary32 copy is below zero (`FCOMP float [0x007E1748]`).
pub fn native_atan_from_table(value: X87Value) -> X87Value {
    let zero = load_f32(NativeF32Bits::POSITIVE_ZERO);
    let value32 = X87Chop53::store_f32(value)
        .and_then(X87Chop53::load_f32)
        .unwrap_or(zero);
    let index = X87Chop53::div(value, load_f32(ATAN_STEP)).map_or(0, |ratio| {
        X87Chop53::ftol_i32_low_masked(ratio).unsigned_abs() as usize
    });
    let entry = if index < ATAN_TABLE_LEN {
        load_f32(NativeF32Bits::from_bits(atan_bits()[index]))
    } else {
        load_f32(PI_OVER_TWO_F32)
    };
    if X87Chop53::compare(value32, zero) == X87Ordering::Less {
        X87Chop53::neg(entry)
    } else {
        entry
    }
}

/// Exact hardware `f64` fast path for `facing16_from_angle(native_atan2_f32(y, x))`.
/// Falls back to [`X87Chop53`] near integer truncation boundaries or extreme ratios.
#[inline]
fn facing16_from_f32_pair(y: NativeF32Bits, x: NativeF32Bits) -> u16 {
    let yf = f32::from_bits(y.bits());
    let xf = f32::from_bits(x.bits());
    if xf == 0.0 && yf.is_finite() {
        let word = if yf == 0.0 {
            0x3fff
        } else if yf > 0.0 {
            0x0000
        } else {
            0x7fff
        };
        debug_assert_eq!(word, facing16_from_angle(native_atan2_f32_x87(y, x)));
        return word;
    }
    if yf == 0.0 && xf.is_finite() {
        let word = if xf < 0.0 { 0xc001 } else { 0x3fff };
        debug_assert_eq!(word, facing16_from_angle(native_atan2_f32_x87(y, x)));
        return word;
    }
    if let Some(index) = fast_atan_table_index(yf, xf) {
        let entry_bits = if index < ATAN_TABLE_LEN {
            atan_bits()[index]
        } else {
            PI_OVER_TWO_F32.bits()
        };
        let mut angle = f64::from(f32::from_bits(entry_bits));
        if xf < 0.0 {
            angle = f64::from_bits(PI_F64.bits()) - angle;
        }
        if yf < 0.0 {
            angle = -angle;
        }
        let scaled =
            (angle - f64::from_bits(PI_OVER_TWO_F64.bits())) * f64::from_bits(FACING_SCALE_F64.bits());
        let frac = scaled.abs().fract();
        if frac > 1e-8 && frac < 1.0 - 1e-8 {
            let word = (scaled as i64) as u16;
            debug_assert_eq!(word, facing16_from_angle(native_atan2_f32_x87(y, x)));
            return word;
        }
    }
    facing16_from_angle(native_atan2_f32_x87(y, x))
}

/// Returns the full native facing word for a screen-relative coordinate delta.
#[inline]
pub fn facing16_from_delta(dx: i32, dy: i32) -> u16 {
    let neg_dy = dy.wrapping_neg();
    let (y_bits, x_bits) = if dx.unsigned_abs() < (1u32 << 24) && neg_dy.unsigned_abs() < (1u32 << 24)
    {
        (
            NativeF32Bits::from_bits((neg_dy as f32).to_bits()),
            NativeF32Bits::from_bits((dx as f32).to_bits()),
        )
    } else {
        (
            X87Chop53::store_f32(X87Chop53::load_i32(neg_dy))
                .expect("every i32 fits finite f32"),
            X87Chop53::store_f32(X87Chop53::load_i32(dx))
                .expect("every i32 fits finite f32"),
        )
    };
    let word = facing16_from_f32_pair(y_bits, x_bits);
    #[cfg(debug_assertions)]
    debug_assert_eq!(word, facing16_from_angle(native_atan2(neg_dy, dx)));
    word
}

/// [`facing16_from_delta`] as Phobos writes a direction for the turn of a
/// refused shot (0.4.0.2, `0x10058F84..0x10058FA1`): the whole angle in
/// 65536ths of a turn, cut off, and only then taken from a quarter turn.
pub fn phobos_facing16_from_delta(dx: i32, dy: i32) -> u16 {
    let unit = NativeF64Bits::from_bits((std::f64::consts::TAU / 65536.0).to_bits());
    let narrow = |delta: i32| {
        X87Chop53::store_f32(X87Chop53::load_i32(delta)).expect("every i32 fits finite f32")
    };
    let angle = native_atan2_f32(narrow(dy.wrapping_neg()), narrow(dx));
    let units = X87Chop53::div(angle, load_f64(unit))
        .and_then(X87Chop53::ftol_i64)
        .expect("a bounded angle over a nonzero unit fits the integer domain");
    0x4000_u16.wrapping_sub(units as u16)
}

/// Building447BFB..447C36 subtracts the two retained coordinates in x87,
/// before the atan2 wrapper narrows them to f32. An i32 delta would wrap at
/// opposite signed coordinate boundaries. Reuse the existing table/conversion.
#[inline]
pub fn facing16_between(from: [i32; 2], to: [i32; 2]) -> u16 {
    let dy = i64::from(from[1]) - i64::from(to[1]);
    let dx = i64::from(to[0]) - i64::from(from[0]);
    if dy.unsigned_abs() < (1u64 << 24) && dx.unsigned_abs() < (1u64 << 24) {
        let word = facing16_from_f32_pair(
            NativeF32Bits::from_bits((dy as f32).to_bits()),
            NativeF32Bits::from_bits((dx as f32).to_bits()),
        );
        #[cfg(debug_assertions)]
        {
            let difference = |a, b| {
                X87Chop53::store_f32(X87Chop53::sub(
                    X87Chop53::load_i32(a),
                    X87Chop53::load_i32(b),
                ))
                .expect("differences of i32 coordinates fit finite f32")
            };
            debug_assert_eq!(
                word,
                facing16_from_angle(native_atan2_f32_x87(
                    difference(from[1], to[1]),
                    difference(to[0], from[0]),
                ))
            );
        }
        return word;
    }
    let difference = |a, b| {
        X87Chop53::store_f32(X87Chop53::sub(
            X87Chop53::load_i32(a),
            X87Chop53::load_i32(b),
        ))
        .expect("differences of i32 coordinates fit finite f32")
    };
    facing16_from_f32_pair(difference(from[1], to[1]), difference(to[0], from[0]))
}

/// Convert the original atan return to a direction word (shared by Bullet
/// Draw468090 and the coordinate-facing callers).
pub fn facing16_from_angle(angle: X87Value) -> u16 {
    let centered = X87Chop53::sub(angle, load_f64(PI_OVER_TWO_F64));
    let scaled = X87Chop53::mul(centered, load_f64(FACING_SCALE_F64));
    X87Chop53::ftol_i64(scaled)
        .expect("the bounded angle conversion fits the native integer domain") as u16
}

/// A DirStruct word as the radians its readers form before `SinFromTable` /
/// `CosFromTable`: the signed word less 0x3FFF times the double at
/// `0x007E2810`, stored as a double. The inverse of [`facing16_from_angle`].
pub fn radians_from_facing16(word: u16) -> NativeF64Bits {
    X87Chop53::store_f64(X87Chop53::mul(
        X87Chop53::load_i32(i32::from(word as i16) - 0x3fff),
        load_f64(RADIANS_PER_FACING_UNIT_F64),
    ))
    .expect("a facing word's radians are finite")
}

/// Returns the high facing byte exposed by the simulation's byte-facing fields.
pub fn facing8_from_delta(dx: i32, dy: i32) -> u8 {
    (facing16_from_delta(dx, dy) >> 8) as u8
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    fn stored_f32_bits(value: X87Value) -> u32 {
        X87Chop53::store_f32(value).unwrap().bits()
    }

    /// The embedded table is the retail one: FNV-1a64 over its 0x4004
    /// little-endian bytes is that of the table at `0x008610B4` in the
    /// retail `gamemd.exe`, which `Math::atan2` and `AtanFromTable` index.
    #[test]
    fn embedded_table_hashes_to_the_retail_table() {
        let hash = atan_bits()
            .iter()
            .fold(crate::util::fnv::FNV1A64_OFFSET_BASIS, |hash, bits| {
                crate::util::fnv::fnv1a64_fold_bytes(hash, &bits.to_le_bytes())
            });
        assert_eq!(hash, 0x4056_c36f_7f1e_ab9c);
    }

    /// The branches of `Math::atan2 @ 0x004CAE30` that do not depend on table
    /// contents: the zero-denominator answers, the saturated index, and the
    /// quadrant reflections through binary64 pi.
    #[test]
    fn atan2_branches_follow_the_original_quadrant_rules() {
        let atan2 = |y: f32, x: f32| {
            f64::from_bits(
                X87Chop53::store_f64(native_atan2_f32(
                    NativeF32Bits::from_bits(y.to_bits()),
                    NativeF32Bits::from_bits(x.to_bits()),
                ))
                .unwrap()
                .bits(),
            )
        };
        let half_pi = f64::from(f32::from_bits(PI_OVER_TWO_F32.bits()));
        let pi = f64::from_bits(PI_F64.bits());
        assert_eq!(atan2(0.0, 0.0), 0.0);
        assert_eq!(atan2(5.0, 0.0), half_pi);
        assert_eq!(atan2(-5.0, 0.0), -half_pi);
        // |y/x| / step >= 0x1001 saturates to binary32 pi/2 before reflection.
        assert_eq!(atan2(1000.0, 1.0), half_pi);
        let reflected = f64::from_bits(
            X87Chop53::store_f64(X87Chop53::sub(load_f64(PI_F64), load_f32(PI_OVER_TWO_F32)))
                .unwrap()
                .bits(),
        );
        assert_eq!(atan2(1000.0, -1.0), reflected);
        assert_eq!(atan2(-1000.0, -1.0), -reflected);
        // Index 0 in every quadrant: exact zero, pi, and their negations.
        assert_eq!(atan2(0.0, 7.0), 0.0);
        assert_eq!(atan2(0.0, -7.0), pi);
        // A one-step ratio reads entry 1, truncated toward zero for fractions.
        let step = f32::from_bits(ATAN_STEP.bits());
        let entry1 = f64::from(f32::from_bits(atan_bits()[1]));
        assert_eq!(atan2(step * 1.5, 1.0), entry1);
        assert_eq!(atan2(-step * 1.5, 1.0), -entry1);
    }

    #[test]
    fn active_table_reconstructs_exact_sentinels() {
        let bits = atan_bits();
        assert_eq!(bits[0], 0x0000_0000);
        assert_eq!(bits[1], 0x3cc7_f458);
        assert_eq!(bits[40], 0x3f46_05d2);
        assert_eq!(bits[4_096], 0x3fc7_c820);
        assert!(bits.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn normal_and_cutover_ratios_follow_the_retail_lookup_path() {
        assert_eq!(stored_f32_bits(native_atan2(1, 1)), 0x3f46_05d2);
        assert_eq!(stored_f32_bits(native_atan2(100, 1)), 0x3fc7_c820);
        assert_eq!(stored_f32_bits(native_atan2(101, 1)), 0x3fc9_0fdb);
    }

    #[test]
    fn cardinals_and_zero_use_the_native_65534_scale() {
        assert_eq!(facing16_from_delta(0, -1), 0x0000);
        // Phobos counts whole units from the east and cuts those off.
        assert_eq!(phobos_facing16_from_delta(0, -1), 0x0000);
        assert_eq!(phobos_facing16_from_delta(1, 0), 0x4000);
        assert_eq!(phobos_facing16_from_delta(0, 1), 0x8000);
        assert_eq!(phobos_facing16_from_delta(-1, 0), 0xC000);
        assert_eq!(facing16_from_delta(-256, 1280), 34833);
        assert_eq!(phobos_facing16_from_delta(-256, 1280), 34834);
        assert_eq!(facing16_from_delta(1, 0), 0x3fff);
        assert_eq!(facing16_from_delta(0, 1), 0x7fff);
        assert_eq!(facing16_from_delta(-1, 0), 0xc001);
        assert_eq!(facing16_from_delta(0, 0), 0x3fff);
        assert_eq!(facing8_from_delta(0, -1), 0);
        assert_eq!(facing8_from_delta(1, 0), 63);
        assert_eq!(facing8_from_delta(0, 1), 127);
        assert_eq!(facing8_from_delta(-1, 0), 192);
        assert_eq!(facing8_from_delta(0, 0), 63);
    }

    #[test]
    fn diagonals_and_quadrants_follow_the_native_word() {
        for ((dx, dy), word, byte) in [
            ((1, -1), 8_315, 32),
            ((1, 1), 24_451, 95),
            ((-1, 1), 41_082, 160),
            ((-1, -1), 57_221, 223),
        ] {
            assert_eq!(facing16_from_delta(dx, dy), word, "({dx},{dy})");
            assert_eq!(facing8_from_delta(dx, dy), byte, "({dx},{dy})");
        }
        // +dx is east and -dy north; each quadrant keeps to its quarter turn.
        for dx in 1..=5 {
            for dy in 1..=5 {
                let north_east = facing8_from_delta(dx, -dy);
                assert!(
                    (0..=64).contains(&north_east),
                    "({dx},-{dy}) -> {north_east}"
                );
                let south_east = facing8_from_delta(dx, dy);
                assert!(
                    (64..=128).contains(&south_east),
                    "({dx},{dy}) -> {south_east}"
                );
                let south_west = facing8_from_delta(-dx, dy);
                assert!(
                    (128..=192).contains(&south_west),
                    "(-{dx},{dy}) -> {south_west}"
                );
                let north_west = facing8_from_delta(-dx, -dy);
                assert!(
                    north_west >= 192 || north_west == 0,
                    "(-{dx},-{dy}) -> {north_west}"
                );
            }
        }
    }

    #[test]
    fn the_word_depends_on_the_ratio_not_the_magnitude() {
        assert_eq!(
            facing16_from_delta(3, 4),
            facing16_from_delta(3 * 256, 4 * 256)
        );
    }

    #[test]
    fn fast_facing_and_atan2_match_x87_reference_across_edges_and_samples() {
        let f32_edges: [f32; 13] = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            f32::from_bits(ATAN_STEP.bits()),
            -f32::from_bits(ATAN_STEP.bits()),
            100.0,
            -100.0,
            101.0,
            1e9,
            -1e9,
            1e-6,
            -1e-6,
        ];
        for &y in &f32_edges {
            for &x in &f32_edges {
                let yb = NativeF32Bits::from_bits(y.to_bits());
                let xb = NativeF32Bits::from_bits(x.to_bits());
                assert_eq!(
                    native_atan2_f32(yb, xb),
                    native_atan2_f32_x87(yb, xb),
                    "atan2({y}, {x})"
                );
                assert_eq!(
                    facing16_from_f32_pair(yb, xb),
                    facing16_from_angle(native_atan2_f32_x87(yb, xb)),
                    "facing16({y}, {x})"
                );
            }
        }
        let coord_edges = [
            0,
            1,
            -1,
            256,
            -256,
            (1 << 24) - 1,
            1 << 24,
            -(1 << 24),
            i32::MAX,
            i32::MIN,
        ];
        for &dx in &coord_edges {
            for &dy in &coord_edges {
                assert_eq!(
                    facing16_from_delta(dx, dy),
                    facing16_from_angle(native_atan2(dy.wrapping_neg(), dx)),
                    "delta=({dx},{dy})"
                );
                assert_eq!(
                    facing16_between([0, dy], [dx, 0]),
                    facing16_from_angle(native_atan2_f32_x87(
                        X87Chop53::store_f32(X87Chop53::sub(
                            X87Chop53::load_i32(dy),
                            X87Chop53::load_i32(0),
                        ))
                        .unwrap(),
                        X87Chop53::store_f32(X87Chop53::sub(
                            X87Chop53::load_i32(dx),
                            X87Chop53::load_i32(0),
                        ))
                        .unwrap(),
                    )),
                    "between=({dx},{dy})"
                );
            }
        }
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        for _ in 0..4_000 {
            let mut next = || {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state as i32) >> 12
            };
            let (dx, dy) = (next(), next());
            assert_eq!(
                facing16_from_delta(dx, dy),
                facing16_from_angle(native_atan2(dy.wrapping_neg(), dx)),
                "rand delta=({dx},{dy})"
            );
        }
        // Subnormals and ratios right on the table saturation / 2e9 boundaries.
        let step = f32::from_bits(ATAN_STEP.bits());
        let extreme_pairs: [(f32, f32); 9] = [
            (f32::from_bits(1), 1.0),
            (-f32::from_bits(1), 1.0),
            (f32::from_bits(3), f32::from_bits(1)),
            (f32::MIN_POSITIVE, f32::MIN_POSITIVE),
            (4096.9995 * step, 1.0),
            (4097.0005 * step, 1.0),
            (4096.0 * step, 1.0),
            (2_000_000_000.0 * step, 1.0),
            (3_000_000_000.0 * step, 1.0),
        ];
        for (y, x) in extreme_pairs {
            let yb = NativeF32Bits::from_bits(y.to_bits());
            let xb = NativeF32Bits::from_bits(x.to_bits());
            assert_eq!(
                native_atan2_f32(yb, xb),
                native_atan2_f32_x87(yb, xb),
                "extreme atan2({y:e}, {x:e})"
            );
            assert_eq!(
                facing16_from_f32_pair(yb, xb),
                facing16_from_angle(native_atan2_f32_x87(yb, xb)),
                "extreme facing16({y:e}, {x:e})"
            );
        }
    }

    #[test]
    #[should_panic]
    fn atan2_f32_rejects_non_finite_y_when_x_is_zero() {
        let _ = native_atan2_f32(
            NativeF32Bits::from_bits(f32::NAN.to_bits()),
            NativeF32Bits::POSITIVE_ZERO,
        );
    }

    #[test]
    #[should_panic]
    fn atan2_f32_rejects_infinite_y_when_x_is_zero() {
        let _ = native_atan2_f32(
            NativeF32Bits::from_bits(f32::INFINITY.to_bits()),
            NativeF32Bits::POSITIVE_ZERO,
        );
    }
}
