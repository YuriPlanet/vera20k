//! Shared native terrain-slope matrices and interpolation.
//!
//! `7559B0` copies the startup matrix at `B45188 + slope*48`; the exact
//! original initialization is executed by `tools/native_slope.py` and
//! consumed in `tools/projectile_oracle/ordinary_collision_vectors.json`.
//! Slopes17..20 are explicitly identity (original755852..755875).
//!
//! Rows 21..24 are not in the original: they are ramps 1..4 as Phobos builds
//! them. The initializer gives those ramps the steep angle of the corner ramps
//! 13..16 (`push ebx` at 755484, 7554A1, 7554BE and 75546D); Phobos patches the
//! four pushes, and the quaternions' at 755656, 755677, 755698 and 7556B9, to
//! the shallow angle of ramps 5..12. [`ramp_row`] picks the row.

use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, NativeX87Error, X87Chop53, X87Ordering,
};

macro_rules! matrix {
    ($($bits:expr),+ $(,)?) => {
        [$(NativeF32Bits::from_bits($bits)),+]
    };
}

/// Rows of the two slope tables, the Phobos ramps included.
pub const SLOPE_ROWS: usize = 25;

/// The first row of the Phobos ramps, for slope 1.
const PHOBOS_RAMPS: u8 = 21;

const SLOPE_MATRICES: [[NativeF32Bits; 12]; SLOPE_ROWS] = [
    matrix![
        0x3f800000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000,
        0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000
    ],
    matrix![
        0x3f5f3968, 0xbaaf51ee, 0xbefaa753, 0x00000000, 0x3ac90fd4, 0x3f7fffec, 0x250a3d28,
        0x00000000, 0x3efaa73f, 0xba44dce0, 0x3f5f397a, 0x00000000
    ],
    matrix![
        0x3f7fffec, 0xbac90fd4, 0x248a3d28, 0x00000000, 0x3aaf51ee, 0x3f5f3968, 0x3efaa753,
        0x00000000, 0xba44dce0, 0xbefaa73f, 0x3f5f397a, 0x00000000
    ],
    matrix![
        0x3f5f3968, 0xbaaf51ee, 0x3efaa753, 0x00000000, 0x3ac90fd4, 0x3f7fffec, 0xa48a3d28,
        0x00000000, 0xbefaa73f, 0x3a44dce0, 0x3f5f397a, 0x00000000
    ],
    matrix![
        0x3f800000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x3f5f397a, 0xbefaa753,
        0x00000000, 0x00000000, 0x3efaa753, 0x3f5f397a, 0x00000000
    ],
    matrix![
        0x3f773916, 0x3d06934a, 0xbe83d955, 0x00000000, 0x3d12b5d0, 0x3f77322f, 0x3e83d955,
        0x00000000, 0x3e83a584, 0xbe840d12, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f77322f, 0xbd12b5d0, 0x3e83d955, 0x00000000, 0xbd06934a, 0x3f773916, 0x3e83d955,
        0x00000000, 0xbe840d12, 0xbe83a584, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f773916, 0x3d06934a, 0x3e83d955, 0x00000000, 0x3d12b5d0, 0x3f77322f, 0xbe83d955,
        0x00000000, 0xbe83a584, 0x3e840d12, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f77322f, 0xbd12b5d0, 0xbe83d955, 0x00000000, 0xbd06934a, 0x3f773916, 0xbe83d955,
        0x00000000, 0x3e840d12, 0x3e83a584, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f773916, 0x3d06934a, 0xbe83d955, 0x00000000, 0x3d12b5d0, 0x3f77322f, 0x3e83d955,
        0x00000000, 0x3e83a584, 0xbe840d12, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f77322f, 0xbd12b5d0, 0x3e83d955, 0x00000000, 0xbd06934a, 0x3f773916, 0x3e83d955,
        0x00000000, 0xbe840d12, 0xbe83a584, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f773916, 0x3d06934a, 0x3e83d955, 0x00000000, 0x3d12b5d0, 0x3f77322f, 0xbe83d955,
        0x00000000, 0xbe83a584, 0x3e840d12, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f77322f, 0xbd12b5d0, 0xbe83d955, 0x00000000, 0xbd06934a, 0x3f773916, 0xbe83d955,
        0x00000000, 0x3e840d12, 0x3e83a584, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f6fa319, 0x3d80294a, 0xbeb13d26, 0x00000000, 0x3d860ad0, 0x3f6f963a, 0x3eb13d26,
        0x00000000, 0x3eb0f77e, 0xbeb182b2, 0x3f5f397a, 0x00000000
    ],
    matrix![
        0x3f6f963a, 0xbd860ad0, 0x3eb13d26, 0x00000000, 0xbd80294a, 0x3f6fa319, 0x3eb13d26,
        0x00000000, 0xbeb182b2, 0xbeb0f77e, 0x3f5f397a, 0x00000000
    ],
    matrix![
        0x3f6fa319, 0x3d80294a, 0x3eb13d26, 0x00000000, 0x3d860ad0, 0x3f6f963a, 0xbeb13d26,
        0x00000000, 0xbeb0f77e, 0x3eb182b2, 0x3f5f397a, 0x00000000
    ],
    matrix![
        0x3f6f963a, 0xbd860ad0, 0xbeb13d26, 0x00000000, 0xbd80294a, 0x3f6fa319, 0xbeb13d26,
        0x00000000, 0x3eb182b2, 0x3eb0f77e, 0x3f5f397a, 0x00000000
    ],
    matrix![
        0x3f800000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000,
        0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000
    ],
    matrix![
        0x3f800000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000,
        0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000
    ],
    matrix![
        0x3f800000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000,
        0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000
    ],
    matrix![
        0x3f800000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000,
        0x00000000, 0x00000000, 0x00000000, 0x3f800000, 0x00000000
    ],
    matrix![
        0x3f6e6b5a, 0xbabb4117, 0xbeba766d, 0x00000000, 0x3ac90fd4, 0x3f7fffec, 0x24cdac60,
        0x00000000, 0x3eba765e, 0xba127283, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f7fffec, 0xbac90fd4, 0x244dac60, 0x00000000, 0x3abb4117, 0x3f6e6b5a, 0x3eba766d,
        0x00000000, 0xba127283, 0xbeba765e, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f6e6b5a, 0xbabb4117, 0x3eba766d, 0x00000000, 0x3ac90fd4, 0x3f7fffec, 0xa44dac60,
        0x00000000, 0xbeba765e, 0x3a127283, 0x3f6e6b6d, 0x00000000
    ],
    matrix![
        0x3f800000, 0x00000000, 0x00000000, 0x00000000, 0x00000000, 0x3f6e6b6d, 0xbeba766d,
        0x00000000, 0x00000000, 0x3eba766d, 0x3f6e6b6d, 0x00000000
    ],
];

// Original initialized quaternions atB43188; native_slope.py --blend.
const SLOPE_QUATERNIONS: [[NativeF32Bits; 4]; SLOPE_ROWS] = [
    matrix![0x00000000, 0x00000000, 0x00000000, 0x3f800000],
    matrix![0x00000000, 0xbe81bb4a, 0x00000000, 0x3f77a551],
    matrix![0xbe81bb4a, 0x00000000, 0x00000000, 0x3f77a551],
    matrix![0x00000000, 0x3e81bb4a, 0x00000000, 0x3f77a551],
    matrix![0x3e81bb4a, 0x00000000, 0x00000000, 0x3f77a551],
    matrix![0xbe062d3c, 0xbe062d3c, 0x00000000, 0x3f7b9107],
    matrix![0xbe062d3c, 0x3e062d3c, 0x00000000, 0x3f7b9107],
    matrix![0x3e062d3c, 0x3e062d3c, 0x00000000, 0x3f7b9107],
    matrix![0x3e062d3c, 0xbe062d3c, 0x00000000, 0x3f7b9107],
    matrix![0xbe062d3c, 0xbe062d3c, 0x00000000, 0x3f7b9107],
    matrix![0xbe062d3c, 0x3e062d3c, 0x00000000, 0x3f7b9107],
    matrix![0x3e062d3c, 0x3e062d3c, 0x00000000, 0x3f7b9107],
    matrix![0x3e062d3c, 0xbe062d3c, 0x00000000, 0x3f7b9107],
    matrix![0xbe377949, 0xbe377949, 0x00000000, 0x3f77a551],
    matrix![0xbe377949, 0x3e377949, 0x00000000, 0x3f77a551],
    matrix![0x3e377949, 0x3e377949, 0x00000000, 0x3f77a551],
    matrix![0x3e377949, 0xbe377949, 0x00000000, 0x3f77a551],
    matrix![0x00000000, 0x00000000, 0x00000000, 0x3f800000],
    matrix![0x00000000, 0x00000000, 0x00000000, 0x3f800000],
    matrix![0x00000000, 0x00000000, 0x00000000, 0x3f800000],
    matrix![0x00000000, 0x00000000, 0x00000000, 0x3f800000],
    matrix![0x00000000, 0xbe3dbfad, 0x00000000, 0x3f7b9107],
    matrix![0xbe3dbfad, 0x00000000, 0x00000000, 0x3f7b9107],
    matrix![0x00000000, 0x3e3dbfad, 0x00000000, 0x3f7b9107],
    matrix![0x3e3dbfad, 0x00000000, 0x00000000, 0x3f7b9107],
];

/// The table row that tilts a cell of slope type `slope`. Phobos
/// lays bodies flatter on the four straight ramps. A type past the
/// original's 21 has no row, whatever number its tile file holds.
#[inline]
pub fn ramp_row(slope: u8, phobos: bool) -> u8 {
    match slope {
        1..=4 if phobos => slope + (PHOBOS_RAMPS - 1),
        0..=20 => slope,
        _ => u8::MAX,
    }
}

/// The slope type a table row tilts for: [`ramp_row`] undone.
#[inline]
pub fn row_slope(row: u8) -> u8 {
    match row {
        21..=24 => row - (PHOBOS_RAMPS - 1),
        _ => row,
    }
}

/// `7559B0`: select one of the initialized terrain matrices.
pub fn slope_matrix(slope: u8) -> Option<[NativeF32Bits; 12]> {
    SLOPE_MATRICES.get(slope as usize).copied()
}

/// Original `755A40`, including the double-to-float phase store and its
/// `Quaternion_Slerp646590` → shared `Quaternion_ToMatrix646980` call chain.
/// Unlike a normalized/shortest-path SLERP, this uses the initialized original
/// quaternions unchanged and does not normalize the result. Native controls:
/// `tools/native_slope.py --blend` / `tools/native_slope_blend.json`.
pub(super) fn blend_matrix(
    from: u8,
    to: u8,
    phase: NativeF64Bits,
) -> Result<[NativeF32Bits; 12], NativeX87Error> {
    if from == to {
        return Ok(slope_matrix(from).expect("initialized terrain slope"));
    }
    let phase = X87Chop53::store_f32(X87Chop53::load_f64(phase)?)?;
    let quaternion = quaternion_slerp(
        SLOPE_QUATERNIONS[usize::from(from)],
        SLOPE_QUATERNIONS[usize::from(to)],
        phase,
    )?;
    crate::util::native_quaternion::quaternion_to_matrix(quaternion)
}

/// Original646590; the table lookups, sum order, and explicit memory stores
/// determine interpolation on every locomotor that calls755A40.
fn quaternion_slerp(
    from: [NativeF32Bits; 4],
    to: [NativeF32Bits; 4],
    phase: NativeF32Bits,
) -> Result<[NativeF32Bits; 4], NativeX87Error> {
    let mut a = [X87Chop53::load_i32(0); 4];
    let mut b = a;
    for i in 0..4 {
        a[i] = X87Chop53::load_f32(from[i])?;
        b[i] = X87Chop53::load_f32(to[i])?;
    }
    let add = X87Chop53::add;
    let sub = X87Chop53::sub;
    let mul = X87Chop53::mul;
    let double_store = |v| X87Chop53::load_f64(X87Chop53::store_f64(v)?);
    let dot = double_store(add(
        add(add(mul(a[3], b[3]), mul(a[2], b[2])), mul(a[1], b[1])),
        mul(a[0], b[0]),
    ))?;
    let one = X87Chop53::load_i32(1);
    let epsilon = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3ee4_f8b5_88e3_68f1))?; //7E3810
    let t = X87Chop53::load_f32(phase)?;
    let inv_t = sub(one, t);
    let trig = crate::util::retail_trig::TrigTable::embedded();
    let (weight_a, weight_b) = if X87Chop53::compare(add(dot, one), epsilon) == X87Ordering::Greater
    {
        if X87Chop53::compare(sub(one, dot), epsilon) == X87Ordering::Greater {
            let (_, theta) = crate::util::retail_trig::AcosTable::retail().acos_lookup(dot);
            let theta = double_store(theta)?;
            let sin_theta = double_store(trig.sin_from_table(theta))?;
            let weight_a = double_store(X87Chop53::div(
                trig.sin_from_table(double_store(mul(inv_t, theta))?),
                sin_theta,
            )?)?;
            let weight_b =
                X87Chop53::div(trig.sin_from_table(double_store(mul(t, theta))?), sin_theta)?;
            (weight_a, weight_b)
        } else {
            (double_store(inv_t)?, t)
        }
    } else {
        //7F0288 contains this literal, slightly below the usual pi/2 constant.
        let angle = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3ff9_21fb_5444_2d11))?;
        (
            double_store(trig.sin_from_table(double_store(mul(inv_t, angle))?))?,
            trig.sin_from_table(double_store(mul(t, angle))?),
        )
    };
    let mut result = [NativeF32Bits::POSITIVE_ZERO; 4];
    for i in 0..4 {
        result[i] = X87Chop53::store_f32(add(mul(b[i], weight_b), mul(a[i], weight_a)))?;
    }
    Ok(result)
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    /// `Matrix @ 5AE6F0`: identity turned to the ramp's heading, tilted, and
    /// turned back, with every angle read from the retail table.
    fn built_ramp(heading: u32, tilt: f32) -> [u32; 12] {
        use crate::util::native_affine::{rotate_x, rotate_z};
        use crate::util::voxel_pose::voxel_table_rotation;
        let heading = f32::from_bits(heading);
        let (sin, cos) = voxel_table_rotation(heading);
        let matrix = rotate_z(glam::Mat4::IDENTITY, sin, cos);
        let (sin, cos) = voxel_table_rotation(tilt);
        let matrix = rotate_x(matrix, sin, cos);
        let (sin, cos) = voxel_table_rotation(-heading);
        let matrix = rotate_z(matrix, sin, cos);
        std::array::from_fn(|i| (matrix.col(i % 4)[i / 4] + 0.0).to_bits())
    }

    /// The initializer's own steps make all 16 original ramps from two tilts.
    /// The Phobos rows are the same steps with the shallow one.
    #[test]
    fn phobos_ramps_are_the_originals_at_the_shallow_angle() {
        const STRAIGHT: [u32; 4] = [0x4096_cac1, 0x4049_0e56, 0x3fc9_0e56, 0];
        const CORNER: [u32; 4] = [0x407b_51ec, 0x4016_cac1, 0x3f49_0e56, 0x40af_ec8b];
        const STEEP: f32 = 0.5116;
        const SHALLOW: f32 = 0.3728;
        let row = |row: u8| slope_matrix(row).unwrap().map(|v| v.bits());
        for i in 0..4u8 {
            let (straight, corner) = (STRAIGHT[usize::from(i)], CORNER[usize::from(i)]);
            assert_eq!(row(1 + i), built_ramp(straight, STEEP), "ramp {}", 1 + i);
            for first in [5, 9] {
                assert_eq!(row(first + i), built_ramp(corner, SHALLOW));
            }
            assert_eq!(row(13 + i), built_ramp(corner, STEEP));
            let phobos = ramp_row(1 + i, true);
            assert_eq!(row(phobos), built_ramp(straight, SHALLOW), "row {phobos}");

            // 646480: the same axis times the half tilt's sine, then its cosine.
            let stock = SLOPE_QUATERNIONS[usize::from(1 + i)];
            let shallow = SLOPE_QUATERNIONS[usize::from(phobos)];
            let (sin, cos) = crate::util::voxel_pose::voxel_table_rotation(SHALLOW / 2.0);
            assert_eq!(shallow[3].bits(), cos.to_bits());
            for axis in 0..3 {
                let expected = match stock[axis].bits() {
                    0 => 0,
                    bits => sin.to_bits() | bits & 0x8000_0000,
                };
                assert_eq!(shallow[axis].bits(), expected, "row {phobos} axis {axis}");
            }
        }
    }

    #[test]
    fn only_the_straight_ramps_have_phobos_rows() {
        for slope in 0..=20 {
            assert_eq!(ramp_row(slope, false), slope);
            let row = ramp_row(slope, true);
            assert_eq!(row != slope, (1..=4).contains(&slope), "slope {slope}");
            assert_eq!(row_slope(row), slope);
            assert!(slope_matrix(row).is_some());
        }
        for phobos in [false, true] {
            assert!(slope_matrix(ramp_row(21, phobos)).is_none());
        }
    }

    #[test]
    fn original_startup_tables_and_interpolation_match_native_execution() {
        let golden: serde_json::Value =
            serde_json::from_str(crate::test_fixture::text("tools/native_slope_blend.json"))
                .unwrap();
        assert_eq!(golden["matrices"].as_array().unwrap().len(), 21);
        for (slope, row) in golden["matrices"].as_array().unwrap().iter().enumerate() {
            let expected: [u32; 12] = std::array::from_fn(|i| row[i].as_u64().unwrap() as u32);
            assert_eq!(
                slope_matrix(slope as u8).unwrap().map(NativeF32Bits::bits),
                expected,
                "slope {slope}"
            );
        }
        for (slope, row) in golden["quaternions"].as_array().unwrap().iter().enumerate() {
            let expected: [u32; 4] = std::array::from_fn(|i| row[i].as_u64().unwrap() as u32);
            assert_eq!(
                SLOPE_QUATERNIONS[slope].map(NativeF32Bits::bits),
                expected,
                "quaternion {slope}"
            );
        }
        assert_eq!(golden["cases"].as_array().unwrap().len(), 7);
        for row in golden["cases"].as_array().unwrap() {
            let input = &row["input"];
            let actual = blend_matrix(
                input["from_slope"].as_u64().unwrap() as u8,
                input["to_slope"].as_u64().unwrap() as u8,
                NativeF64Bits::from_bits(input["phase_bits"].as_u64().unwrap()),
            )
            .unwrap();
            let expected: [u32; 12] =
                std::array::from_fn(|i| row["matrix_bits"][i].as_u64().unwrap() as u32);
            assert_eq!(actual.map(NativeF32Bits::bits), expected, "{input}");
        }
    }
}
