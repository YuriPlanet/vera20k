//! VXL palette-index sprite rendering and separate voxel-shadow geometry.
//!
//! Parsed ordinary VXLs use vxl_native.rs: original x87 box/crop preparation,
//! encoded span traversal and literal 256x256 visibility writes. CPU and GPU
//! share that owner. Native executable fixtures live in tools/voxel_oracle.
//! Magnified previews and constructed diagnostics retain the legacy general
//! projection below; its 16.16 splats are not the native 8.8 packed raster.
//!
//! ## Dependency rules
//! - Part of render/ — depends on assets/ (VxlFile, HvaFile, VplFile).
//! - Uses glam for vector/matrix math.

use glam::{Mat3, Mat4, Vec3, Vec4};

use crate::assets::hva_file::HvaFile;
use crate::assets::vpl_file::VplFile;
use crate::assets::vxl_file::{VxlFile, VxlLimb};
use crate::render::vxl_normals;
use crate::util::native_affine as affine;
use crate::util::native_x87::NativeF64Bits;
use crate::util::voxel_pose::{
    VxlSlopeBlend, compute_slope_blend_rotation, compute_slope_rotation,
    crash_fly_locomotor_matrix as voxel_crash_locomotor_matrix, fly_aircraft_attitude_matrix,
    ground_locomotor_matrix, normal_fly_locomotor_matrix, voxel_body_facing,
    voxel_table_rotation, voxel_tilt_frame,
};
use crate::util::voxel_slope::SLOPE_ROWS;

#[path = "vxl_native.rs"]
mod native;

#[path = "vxl_shadow.rs"]
pub mod shadow;

pub use native::{
    BufferedVoxelRaster, NativeRaster, PreparedDraw, RasterParams, crop_fits, section_voxels,
};

/// Shared ordinary VXL preparation for CPU and GPU visibility writes, on the
/// shared `depth` map when depth-tested (None draws on a clear one). Preview
/// magnification and constructed models without encoded spans keep their
/// explicitly separate legacy renderer.
pub fn prepare_native_draw(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    depth: Option<&mut DepthMap>,
) -> Option<PreparedDraw> {
    native::prepare_draw(vxl, hva, params, vpl, depth)
}

/// The renderer's 256-square depth map (`0xB1D5E0`), one byte a pixel.
pub type DepthMap = [u8; 65536];

/// Number of distinct orientations a voxel body/turret/barrel can render at.
///
/// The original quantizes facing to 5 bits before building the rotation matrix and
/// reuses those same 5 bits as its draw-cache key, so there is no finer sub-facing
/// anywhere in the voxel pipeline: a rendered voxel is always exactly 1 of 32.
pub const VOXEL_FACING_STEPS: u32 = 32;
pub const UNIT_FACING_STEP: u8 = (256 / VOXEL_FACING_STEPS) as u8;

/// Round an eight-bit facing with the same rule as a full direction word.
pub fn voxel_facing_step(facing: u8) -> u8 {
    voxel_facing_step_u16(u16::from(facing) << 8)
}

/// A model's cache key stores the rounded facing as a byte.
pub fn canonical_unit_facing(facing: u8) -> u8 {
    voxel_facing_step(facing) * UNIT_FACING_STEP
}

/// Keep the entire direction word until rounding the gun's facing.
pub fn canonical_turret_facing(facing: u16) -> u8 {
    voxel_facing_step_u16(facing) * UNIT_FACING_STEP
}

/// Quantize a 16-bit facing to the voxel renderer's 5-bit facing step (0–31).
///
/// This is the form the original uses directly; prefer it wherever the full 16-bit
/// facing is still in hand, since it rounds off the true value rather than off an
/// already-truncated byte.
pub fn voxel_facing_step_u16(facing16: u16) -> u8 {
    crate::util::direction_tables::step32_from_facing16(facing16)
}

/// The camera/view basis every voxel draw shares.
///
/// Built the way the original does: identity, rotate-X(-pitch), rotate-Z(-yaw).
/// Both of its rotate helpers post-multiply a right-handed counter-clockwise
/// rotation — the same convention `glam::Mat4::from_rotation_*` uses — so the two
/// expressions transcribe one-for-one. This is a pure rotation: there is no scale
/// anywhere in the camera.
pub fn voxel_camera_view() -> Mat4 {
    // Original startup setters 0x00754980/0x007549A0 and the camera block
    // 0x007558CE..0x00755904 produce these bits. Its lookup-table trig is
    // asymmetric; evaluating sin/cos at exact -60/-45 degrees is different.
    // Reproduce with tools/voxel_oracle/lighting.py; shared by geometry/light.
    Mat4::from_cols_array(
        &[
            0x3f354bfb, 0xbeb4d24b, 0x3f1c80e9, 0x00000000, 0x3f34bdcf, 0x3eb56087, 0xbf1cfc05,
            0x00000000, 0x00000000, 0x3f5dab76, 0x3f000e82, 0x00000000, 0x00000000, 0x00000000,
            0x00000000, 0x3f800000,
        ]
        .map(f32::from_bits),
    )
}

fn voxel_draw_rotation(slope: Mat4, facing: Mat4) -> Mat4 {
    // DriveLocomotion 0x004B03DA first multiplies slope * facing;
    // UnitClass 0x0073B71C then multiplies camera * that result.
    affine::matrix_product(
        voxel_camera_view(),
        affine::matrix_product(slope, facing).expect("finite voxel rotation"),
    )
    .expect("finite voxel rotation")
}

/// A barrel part's pitch. `UnitClass::DrawVoxelBody` converts the barrel
/// elevation (`TechnoClass+0x370`) to a signed step `d32 - 8` and rotates
/// the part matrix by `-(step * -π/16)` before the camera
/// (`0x0073BB7E..0x0073BBAC`); negating the step instead forms the same
/// float angle, the one the retail table answers for `-step`.
pub fn voxel_barrel_pitch(matrix: Mat4, pitch: i8) -> Mat4 {
    let (sin, cos) = crate::util::native_trig::native_sin_cos_by_step(-i32::from(pitch))
        .expect("a five-bit pitch step fits the native trig table");
    affine::rotate_y(matrix, sin, cos)
}

/// The draw rotation of a pitched barrel: slope * facing, then the pitch,
/// then the camera.
fn voxel_pitched_draw_rotation(
    slope_type: u8,
    blend: Option<VxlSlopeBlend>,
    step: u8,
    pitch: i8,
) -> Mat4 {
    let slope = blend.map_or_else(
        || compute_slope_rotation(slope_type),
        compute_slope_blend_rotation,
    );
    affine::matrix_product(
        voxel_camera_view(),
        voxel_barrel_pitch(
            affine::matrix_product(slope, voxel_body_facing(step)).expect("finite voxel rotation"),
            pitch,
        ),
    )
    .expect("finite voxel rotation")
}

thread_local! {
    // VERA-internal performance cache, not native state. Exact blend fields
    // own its key; each miss builds all 32 facings from the existing matrix.
    // At most 2 MiB of matrices per worker; clearing only causes recomputation.
    static BLENDED_ROTATIONS: std::cell::RefCell<std::collections::HashMap<VxlSlopeBlend, [Mat4; 32]>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// `FlyLocomotionClass` Draw_Matrix's crashing arm (`0x004CF610`, reached at
/// `0x004CF6A3` while the owner's height is positive and its crash latch is
/// set): the facing rotation, then `Matrix_rotate_x_axis @ 0x005AEF60` by the
/// sideways angle and `Matrix_rotate_y_axis @ 0x005AF080` by the forwards
/// angle, each post-multiplied like glam's rotations; the owner's draw then
/// takes camera * that. The crashing arm keys its draw -1 (no cache): the
/// pose is new every frame.
///
/// The PitchSpeed term (`+ type+0x3B0` when the current speed exceeds
/// `type+0x3A8`) is omitted: the Fly speed of a crash never changes and no
/// stock aircraft both exceeds its `PitchSpeed=` and authors a `PitchAngle=`.
/// Native reads table sine/cosine; the same in-place rotation owner serves
/// Fly, Jumpjet, Drive and Ship so callers cannot diverge.
fn voxel_crash_rotation(step: u8, tilt: [f32; 2], aircraft_pitch: f32) -> Mat4 {
    let crash =
        fly_aircraft_attitude_matrix(voxel_crash_locomotor_matrix(step, tilt), aircraft_pitch);
    affine::matrix_product(voxel_camera_view(), crash).expect("finite voxel rotation")
}

/// `DirStruct(rad)` for the body-tilt hook (`Hooks.MatrixOp.cpp:487-508`):
/// `SetRadian<65536>` truncates `rad / (-TwoPi / 65536)` toward zero, adds a
/// quarter turn and keeps the low 16 bits.
fn dir_struct_raw_from_radian(radian: f32) -> u16 {
    let value = f64::from(radian);
    let offset = if value.is_finite() {
        let quotient = value / (-std::f64::consts::TAU / 65536.0);
        // x86 cvttsd2si returns INT_MIN for NaN and out-of-range conversions.
        if quotient >= f64::from(i32::MIN) && quotient < f64::from(i32::MAX) {
            quotient as i32
        } else {
            i32::MIN
        }
    } else {
        i32::MIN
    };
    offset.wrapping_add(16384) as u16
}

/// `DirStruct::GetValue<7>()`: the low 16-bit raw direction rounded to seven
/// bits (`Dir.h:100-132`).
fn dir_struct_value_128(raw: u16) -> u8 {
    (((u32::from(raw >> 8) + 1) >> 1) & 0x7f) as u8
}

/// Phobos `JumpjetLocomotionClass_Draw_Matrix_JumpjetTilt` angle faces:
/// `arsFace = DirStruct(ars).GetFacing<128>(96)` and the same for `arf`
/// (`Hooks.MatrixOp.cpp:487-517`). A zero face means no rotation.
pub fn jumpjet_tilt_faces(angles: [f32; 2], extra: [f32; 2]) -> [u8; 2] {
    [
        dir_struct_value_128(dir_struct_raw_from_radian(angles[0] + extra[0])).wrapping_add(96)
            & 0x7f,
        dir_struct_value_128(dir_struct_raw_from_radian(angles[1] + extra[1])).wrapping_add(96)
            & 0x7f,
    ]
}

/// `DirStruct::GetRadian<128>()` for a nonzero face from
/// [`jumpjet_tilt_faces`], cast to `float` by `Matrix3D::RotateX/Y`.
fn dir_struct_radian_128(face: u8) -> f32 {
    let value = face.wrapping_add(32) & 0x7f;
    let direction = i32::from(value) - 32;
    (f64::from(direction) * (-std::f64::consts::TAU / 128.0)) as f32
}

/// Phobos `JumpjetLocomotionClass_Draw_Matrix_JumpjetTilt`
/// (`Hooks.MatrixOp.cpp:436-510`): the facing matrix, then `RotateX` by the
/// quantized sideways face when nonzero and `RotateY` by the quantized
/// forwards face when nonzero, before the camera.
fn voxel_jumpjet_phobos_rotation(step: u8, angles: [f32; 2], extra: [f32; 2]) -> Mat4 {
    let [sideways, forwards] = jumpjet_tilt_faces(angles, extra);
    let mut body = voxel_body_facing(step);
    if sideways != 0 {
        let (sin, cos) = voxel_table_rotation(dir_struct_radian_128(sideways));
        body = affine::rotate_x(body, sin, cos);
    }
    if forwards != 0 {
        let (sin, cos) = voxel_table_rotation(dir_struct_radian_128(forwards));
        body = affine::rotate_y(body, sin, cos);
    }
    affine::matrix_product(voxel_camera_view(), body).expect("finite voxel rotation")
}

/// Normal-flight `FlyLocomotionClass::Draw_Matrix @ 0x004CF610` uses
/// SecondaryFacing yaw, then optional PitchAngle `RotateY @ 0x005AF080`, then
/// the selected signed RollAngle `RotateX @ 0x005AEF60`. Keep this separate
/// from the crash arm's X-then-Y matrix above; both share the same facing,
/// lookup-table rotations, affine owner and camera.
fn voxel_normal_fly_rotation(step: u8, pitch: f32, roll: f32, aircraft_pitch: f32) -> Mat4 {
    affine::matrix_product(
        voxel_camera_view(),
        normal_fly_locomotor_matrix(step, pitch, roll, aircraft_pitch),
    )
    .expect("finite normal Fly matrix")
}

/// The banked model uses continuous yaw. East is the unrotated body,
/// and increasing facing turns clockwise. Keep the ordinary pitch/roll order.
pub fn flight_body_tilt(facing: u16, [pitch, roll, attitude]: [f32; 3]) -> BodyTilt {
    let yaw = (16384.0 - f32::from(facing)) * (std::f32::consts::TAU / 65536.0);
    let body = Mat4::from_rotation_z(yaw) * normal_fly_locomotor_matrix(8, pitch, roll, attitude);
    BodyTilt::Matrix(voxel_camera_view() * body)
}

/// `RocketLocomotionClass::Draw_Matrix @ 0x00663470`: the facing matrix of
/// `LocomotionClass::Draw_Matrix @ 0x0055A730`, then, while CurrentPitch
/// (`+0x54`) is not zero, `Matrix_rotate_y_axis @ 0x005AF080` by its
/// negation, which raises the nose. RotateY takes the table sine and cosine
/// of that angle widened to double. Executed in
/// `tools/rocket_oracle/draw_matrix.py`.
fn voxel_rocket_locomotor_matrix(step: u8, pitch: f32) -> Mat4 {
    use crate::util::native_x87::{NativeF32Bits, X87Chop53 as Fpu, X87Value};
    let facing = voxel_body_facing(step);
    if pitch == 0.0 {
        return facing;
    }
    let trig = crate::util::retail_trig::TrigTable::embedded();
    let angle = Fpu::load_f32(NativeF32Bits::from_bits((-pitch).to_bits()))
        .expect("CurrentPitch is finite");
    // The table entries are binary32, so the stores are exact.
    let entry = |value: X87Value| {
        f32::from_bits(
            Fpu::store_f32(value)
                .expect("a table entry fits a float")
                .bits(),
        )
    };
    affine::rotate_y(
        facing,
        entry(trig.sin_from_table(angle)),
        entry(trig.cos_from_table(angle)),
    )
}

/// `JumpjetLocomotionClass` Draw_Matrix's `TiltCrashJumpjet=` arm
/// (`0x0054DD19..0x0054DF06`): the facing matrix of
/// `LocomotionClass::Draw_Matrix @ 0x0055A730` between a lift and a shifted,
/// rolled and pitched frame, `T_z * F * (T_xy * R_x(roll) * R_y(pitch))`, each
/// product `MatrixMultiply @ 0x005AF980` in the native order. The offsets are
/// the whole voxels [`voxel_tilt_frame`] keeps the tilted body's rim on;
/// the in-place rotations share the native table/float-store owners.
fn voxel_jumpjet_tilt_locomotor_matrix(step: u8, angles: [f32; 2], half_sizes: [f32; 2]) -> Mat4 {
    let (lift, frame) = voxel_tilt_frame(angles, half_sizes);
    let product = |left, right| affine::matrix_product(left, right).expect("finite tilt matrix");
    product(product(lift, voxel_body_facing(step)), frame)
}

/// Drive4AFF60 / Ship69F670 (and Hover513F40 rocking) render-only per-part inputs. The locomotor owns slope/blend; the
/// object owns facing and angles; ART owns TurretOffset. The loaded model
/// supplies the main first-section half sizes, including for its gun parts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundPose {
    pub angles: [f32; 2],
    /// A Tunnel's dig tilt in radians, replacing `angles` for the body matrix:
    /// `TunnelLocomotionClass::Draw_Matrix @ 0x00729B40` rotates the facing
    /// matrix by Y alone, with none of the Drive/Ship support offsets. The
    /// body therefore pivots at its own origin and sinks, which is why the
    /// tunnel arm cannot share [`crate::util::voxel_pose::ground_locomotor_matrix`].
    pub tunnel_tilt: Option<f32>,
    pub body_facing: u8,
    pub slope_blend: Option<VxlSlopeBlend>,
    pub turret_offset: [i32; 3],
}

/// Unit73BA4C..73BC11's uncached body/turret/barrel matrices, each before
/// HVA and after the shared camera. Secondary facing is relative to the
/// already tilted hull, and barrel pitch retains the translated pivot.
pub fn ground_unit_pose_matrices(
    slope_type: u8,
    pose: GroundPose,
    half_sizes: [f32; 2],
    turret_facing: u8,
    barrel_pitch: i8,
) -> [Mat4; 3] {
    let relative = i32::from(voxel_facing_step(turret_facing))
        - i32::from(voxel_facing_step(pose.body_facing));
    let (sin, cos) = crate::util::native_trig::native_sin_cos_by_step(relative)
        .expect("relative five-bit facing fits table");
    ground_part_matrices(slope_type, pose, half_sizes, (sin, cos), barrel_pitch)
}

/// A mesh radar follows the same world axis as its beam. Resolve it relative
/// to the rendered hull before adding the slope, rocking and camera transforms.
pub fn ground_array_pose_matrices(
    slope_type: u8,
    pose: GroundPose,
    half_sizes: [f32; 2],
    axis: [f32; 2],
    barrel_pitch: i8,
) -> [Mat4; 3] {
    let forward = voxel_body_facing(voxel_facing_step(pose.body_facing)).x_axis;
    // Map Y points south, while the model's lateral axis points north.
    let target = glam::Vec2::new(axis[0], -axis[1]).normalize_or(glam::Vec2::X);
    let hull = glam::Vec2::new(forward.x, forward.y).normalize();
    let yaw = (hull.perp_dot(target), hull.dot(target));
    ground_part_matrices(slope_type, pose, half_sizes, yaw, barrel_pitch)
}

fn ground_part_matrices(
    slope_type: u8,
    pose: GroundPose,
    half_sizes: [f32; 2],
    (sin, cos): (f32, f32),
    barrel_pitch: i8,
) -> [Mat4; 3] {
    let body = match pose.tunnel_tilt {
        Some(angle) => crate::util::voxel_pose::tunnel_locomotor_matrix(
            voxel_facing_step(pose.body_facing),
            angle,
        ),
        None => ground_locomotor_matrix(
            slope_type,
            pose.slope_blend,
            voxel_facing_step(pose.body_facing),
            pose.angles,
            half_sizes,
        ),
    };
    let translated = affine::translate(
        body,
        [
            turret_offset_units(pose.turret_offset[0]),
            turret_offset_units(pose.turret_offset[1]),
            turret_offset_units(pose.turret_offset[2]),
        ],
    );
    let turret = affine::rotate_z(translated, sin, cos);
    let pivot = turret.w_axis.truncate();
    let barrel = affine::translate(turret, (-pivot).to_array());
    let barrel = voxel_barrel_pitch(barrel, barrel_pitch);
    let barrel = affine::translate(barrel, pivot.to_array());
    [body, turret, barrel].map(|matrix| {
        affine::matrix_product(voxel_camera_view(), matrix).expect("finite ground draw matrix")
    })
}

/// The locomotor Draw_Matrix arm a tilted body draws through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BodyTilt {
    /// `FlyLocomotionClass` Draw_Matrix's crashing arm (`0x004CF610`): roll and
    /// pitch in radians. `aircraft_pitch` is the Kratos `AircraftAttitude`
    /// rotation applied afterwards at hook `0x004CF80D`.
    Fly {
        angles: [f32; 2],
        aircraft_pitch: f32,
    },
    /// Normal-flight `FlyLocomotionClass::Draw_Matrix @ 0x004CF610`: after
    /// the strict current-speed/PitchSpeed gate, RotateY(PitchAngle) followed
    /// by signed RotateX(RollAngle), both in radians.
    FlyNormal {
        pitch: f32,
        roll: f32,
        /// Kratos `AircraftAttitude.PitchAngle` appended at `0x004CF80D`.
        aircraft_pitch: f32,
    },
    /// `JumpjetLocomotionClass` Draw_Matrix's `TiltCrashJumpjet=` arm
    /// (`0x0054DCC0`): roll and pitch in radians, and the main voxel's half
    /// sizes in model coordinates.
    Jumpjet {
        angles: [f32; 2],
        half_sizes: [f32; 2],
    },
    /// Phobos `JumpjetTilt=`: the native Jumpjet tilt angles with the
    /// locomotion speed/acceleration/turn tilt added as roll and pitch.
    JumpjetPhobos { angles: [f32; 2], extra: [f32; 2] },
    /// `RocketLocomotionClass::Draw_Matrix` (`0x00663470`): CurrentPitch in
    /// radians above the horizon.
    Rocket(f32),
    /// A complete caller-supplied draw matrix. Lighting and HVA admission
    /// remain independent: Bullet468090 uses a camera/velocity matrix and
    /// HVA frame0, while VoxelAnim749B70 uses its bounce matrix without HVA.
    Matrix(Mat4),
}

/// Native light setup selected by the caller, independently of its matrix.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum VxlLighting {
    #[default]
    BlinnPhong,
    Diffuse,
}

impl VxlLighting {
    fn pages(self, mode: u8, rotation: Mat3, light: vxl_normals::VxlLight) -> [u8; 256] {
        match self {
            Self::BlinnPhong => vxl_normals::blinn_phong_pages(mode, rotation, light),
            Self::Diffuse => vxl_normals::diffuse_pages(mode, rotation, light),
        }
    }
}

/// Bullet468090's velocity-derived body matrix, before its HVA frame0.
/// Original468132..46820A uses atan2(-vy,vx), Sqrt_Approx(vx²+vy²), then
/// atan2(vz,horizontal), direction-word quantization, RotateZ/RotateY and the
/// standard voxel camera. Preserve represented velocity, including tiny XY
/// components: a nominally vertical Kirov launch can face the opposite way.
/// Numeric witnesses: tools/voxel_oracle/bullet_fixtures.json.
fn projectile_voxel_angles(velocity: [NativeF64Bits; 3]) -> Option<[u16; 2]> {
    use crate::util::native_x87::X87Chop53 as Fpu;
    let [x, y, z] = velocity.map(Fpu::load_f64);
    let (x, y, z) = (x.ok()?, y.ok()?, z.ok()?);
    let atan = |y, x| {
        Some(crate::util::direction_tables::native_atan2_f32(
            Fpu::store_f32(y).ok()?,
            Fpu::store_f32(x).ok()?,
        ))
    };
    let heading = crate::util::direction_tables::facing16_from_angle(atan(Fpu::neg(y), x)?);
    // 468198 stores the sum as binary64 before Sqrt_Approx's f32 store.
    let sum = Fpu::add(Fpu::mul(x, x), Fpu::mul(y, y));
    let sum = Fpu::load_f64(Fpu::store_f64(sum).ok()?).ok()?;
    let horizontal = Fpu::load_f32(crate::util::native_x87::sqrt_approx_f32(sum).ok()?).ok()?;
    let horizontal = Fpu::load_f64(Fpu::store_f64(horizontal).ok()?).ok()?;
    let pitch = crate::util::direction_tables::facing16_from_angle(atan(z, horizontal)?);
    Some([heading, pitch])
}

pub fn projectile_voxel_matrix(velocity: [NativeF64Bits; 3]) -> Option<Mat4> {
    let [heading, pitch] = projectile_voxel_angles(velocity)?;
    let heading = voxel_facing_step_u16(heading);
    let pitch = voxel_facing_step_u16(pitch) as i8 - 8;
    let orientation = voxel_barrel_pitch(voxel_body_facing(heading), pitch);
    // The same original5AF980 affine product used by ordinary voxel bodies.
    affine::matrix_product(voxel_camera_view(), orientation)
}

/// The draw matrix of one body draw: a tilt arm when one is present, else the
/// slope/facing products, pitched for a barrel. `UnitClass 0x0073B71C` takes
/// camera * the locomotor's matrix.
fn voxel_params_draw_rotation(params: &VxlRenderParams, step: u8) -> Mat4 {
    match params.body_tilt {
        Some(BodyTilt::Fly {
            angles,
            aircraft_pitch,
        }) => voxel_crash_rotation(step, angles, aircraft_pitch),
        Some(BodyTilt::FlyNormal {
            pitch,
            roll,
            aircraft_pitch,
        }) => voxel_normal_fly_rotation(step, pitch, roll, aircraft_pitch),
        Some(BodyTilt::Jumpjet { angles, half_sizes }) => affine::matrix_product(
            voxel_camera_view(),
            voxel_jumpjet_tilt_locomotor_matrix(step, angles, half_sizes),
        )
        .expect("finite tilt matrix"),
        Some(BodyTilt::JumpjetPhobos { angles, extra }) => {
            voxel_jumpjet_phobos_rotation(step, angles, extra)
        }
        Some(BodyTilt::Rocket(pitch)) => affine::matrix_product(
            voxel_camera_view(),
            voxel_rocket_locomotor_matrix(step, pitch),
        )
        .expect("finite voxel rotation"),
        // The section transform applies the identity viewer itself.
        Some(BodyTilt::Matrix(matrix)) => matrix,
        None if params.barrel_pitch != 0 => voxel_pitched_draw_rotation(
            params.slope_type,
            params.slope_blend,
            step,
            params.barrel_pitch,
        ),
        None => voxel_draw_rotation_for_state(params.slope_type, params.slope_blend, step),
    }
}

/// VERA-only, experimental (`docs/en/picture-model-art.md`): the camera-space
/// draw matrix a body drawn through `params` takes, every locomotor arm
/// included, for a declared model's parts.
pub fn body_draw_matrix(params: &VxlRenderParams) -> Mat4 {
    voxel_params_draw_rotation(params, voxel_facing_step(params.facing))
}

/// Ordinary stationary slope/facing combinations are finite. Build their
/// native products once: turret pivots consume this every displayed frame,
/// unlike the atlas which only prepares geometry on a cache miss. Blended
/// results are memoized by the complete input state, including signed phase
/// and denominator; invalid/fallback states still use the existing computation.
fn voxel_draw_rotation_for_state(slope_type: u8, blend: Option<VxlSlopeBlend>, step: u8) -> Mat4 {
    if let Some(blend) = blend {
        return BLENDED_ROTATIONS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(rotations) = cache.get(&blend) {
                return rotations[usize::from(step)];
            }
            if cache.len() >= 1024 {
                cache.clear();
            }
            let slope = compute_slope_blend_rotation(blend);
            let rotations = std::array::from_fn(|facing| {
                voxel_draw_rotation(slope, voxel_body_facing(facing as u8))
            });
            let result = rotations[usize::from(step)];
            cache.insert(blend, rotations);
            result
        });
    }
    static ROTATIONS: std::sync::OnceLock<[[Mat4; 32]; SLOPE_ROWS]> = std::sync::OnceLock::new();
    let rotations = ROTATIONS.get_or_init(|| {
        std::array::from_fn(|slope| {
            std::array::from_fn(|facing| {
                voxel_draw_rotation(
                    compute_slope_rotation(slope as u8),
                    voxel_body_facing(facing as u8),
                )
            })
        })
    });
    rotations
        .get(usize::from(slope_type))
        .unwrap_or(&rotations[0])[usize::from(step)]
}

/// The double at `0x00B1D008`: model units per lepton
/// ([`crate::util::lepton::MODEL_UNITS_PER_LEPTON_BITS`]).
use crate::util::lepton::MODEL_UNITS_PER_LEPTON_BITS as TURRET_OFFSET_UNITS_PER_LEPTON;

/// `TurretOffset=` (`Type+0x720`) in model units, as `UnitClass::DrawVoxelBody`
/// forms it before translating the turret along the hull's X column: `FILD`
/// the leptons, `FMUL` the double at `0x00B1D008`, store a float
/// (`0x0073BA4C..0x0073BA60`).
fn turret_offset_units(turret_offset_leptons: i32) -> f32 {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53 as Fpu};
    let product = Fpu::mul(
        Fpu::load_i32(turret_offset_leptons),
        Fpu::load_f64(NativeF64Bits::from_bits(TURRET_OFFSET_UNITS_PER_LEPTON))
            .expect("the offset scale is finite"),
    );
    f32::from_bits(
        Fpu::store_f32(product)
            .expect("a turret offset fits a float")
            .bits(),
    )
}

/// Screen displacement of a turret's pivot from the hull centre, in pixels.
///
/// Native translates the body matrix along its own X column before rotating
/// the turret, so the pivot inherits the hull's terrain tilt. The separately
/// cached turret sprite still uses its own absolute facing; equivalence to
/// native relative turret/body composition remains unchecked.
///
/// Returns pixels in the rasterizer's screen convention (+X right, +Y down), matching
/// how `render_vxl` projects a voxel: `x * scale` and `-y * scale`.
#[cfg(test)]
pub fn turret_pivot_screen_offset(
    turret_offset_leptons: [i32; 3],
    body_facing: u8,
    slope_type: u8,
    scale: f32,
) -> (f32, f32) {
    turret_pivot_screen_offset_for_slope_state(
        turret_offset_leptons,
        body_facing,
        slope_type,
        None,
        scale,
    )
}

/// Apply the Phobos per-part recoil and lateral `BarrelOffset` translations
/// to voxel-space camera matrices `[body, turret, barrel]` (draw matrices
/// already carry the camera, whose left multiplication preserves each local
/// basis column). `turret_travel` translates the turret and its barrel along
/// local `-X`; `barrel_travel` adds the barrel's own local `-X` recoil;
/// `barrel_lateral_leptons` translates the barrel along local `Y` by the
/// native lepton scale (`Hooks.MatrixOp.cpp:145-182`).
pub fn apply_phobos_unit_part_recoil(
    matrices: &mut [Mat4; 3],
    turret_travel: f32,
    barrel_travel: f32,
    barrel_lateral_leptons: i32,
) {
    if turret_travel != 0.0 {
        matrices[1] = affine::translate_axis(matrices[1], 0, -turret_travel);
        matrices[2] = affine::translate_axis(matrices[2], 0, -turret_travel);
    }
    if barrel_lateral_leptons != 0 {
        let lateral = turret_offset_units(barrel_lateral_leptons);
        matrices[2] = affine::translate_axis(matrices[2], 1, lateral);
    }
    if barrel_travel != 0.0 {
        matrices[2] = affine::translate_axis(matrices[2], 0, -barrel_travel);
    }
}

/// Blend-aware form of [`turret_pivot_screen_offset`]. The optional blend is
/// consumed by the same quaternion-SLERP matrix helper as VXL limb rastering,
/// so a separated turret/barrel pivot cannot lead the hull to its destination
/// slope during an in-progress transition.
pub fn turret_pivot_screen_offset_for_slope_state(
    turret_offset_leptons: [i32; 3],
    body_facing: u8,
    slope_type: u8,
    slope_blend: Option<VxlSlopeBlend>,
    scale: f32,
) -> (f32, f32) {
    if turret_offset_leptons == [0; 3] {
        return (0.0, 0.0);
    }
    let chain =
        voxel_draw_rotation_for_state(slope_type, slope_blend, voxel_facing_step(body_facing));
    let offset = Vec3::new(
        turret_offset_units(turret_offset_leptons[0]),
        turret_offset_units(turret_offset_leptons[1]),
        turret_offset_units(turret_offset_leptons[2]),
    );
    let disp: Vec3 = chain.transform_vector3(offset);
    (disp.x * scale, -disp.y * scale)
}

/// Screen displacement of a pitched barrel from its turret, in pixels.
///
/// `UnitClass::DrawVoxelBody` pitches the barrel in the turret's own frame
/// about the point `-t`, where `t` is the turret matrix's translation column:
/// the TurretOffset carried through the hull's slope and facing
/// (`0x0073BAD8..0x0073BBC2`: translate by `-t`, rotate about Y, translate by
/// `t`). So a barrel on an offset turret also moves by the turret rotation of
/// `Ry * t - t`; without an offset it pitches in place.
pub fn barrel_pivot_screen_offset(
    turret_offset_leptons: [i32; 3],
    body_facing: u8,
    turret_facing: u8,
    slope_type: u8,
    slope_blend: Option<VxlSlopeBlend>,
    barrel_pitch: i8,
) -> (f32, f32) {
    if turret_offset_leptons == [0; 3] || barrel_pitch == 0 {
        return (0.0, 0.0);
    }
    let slope = slope_blend.map_or_else(
        || compute_slope_rotation(slope_type),
        compute_slope_blend_rotation,
    );
    let hull = affine::matrix_product(slope, voxel_body_facing(voxel_facing_step(body_facing)))
        .expect("finite voxel rotation");
    let t = hull.transform_vector3(Vec3::new(
        turret_offset_units(turret_offset_leptons[0]),
        turret_offset_units(turret_offset_leptons[1]),
        turret_offset_units(turret_offset_leptons[2]),
    ));
    let pitched = voxel_barrel_pitch(Mat4::IDENTITY, barrel_pitch).transform_vector3(t);
    let turret =
        voxel_draw_rotation_for_state(slope_type, slope_blend, voxel_facing_step(turret_facing));
    let disp = turret.transform_vector3(pitched - t);
    (disp.x, -disp.y)
}

/// Screen displacement of a barrel translated sideways in the turret's own
/// frame by Phobos `BarrelOffset=` / `ExtraBarrelOffsetN=` voxel pixels.
/// Positive offsets move left in the model, which the camera projects onto
/// screen.
pub fn barrel_lateral_screen_offset(
    offset_px: i32,
    turret_facing: u8,
    slope_type: u8,
    slope_blend: Option<VxlSlopeBlend>,
    scale: f32,
) -> (f32, f32) {
    if offset_px == 0 {
        return (0.0, 0.0);
    }
    let chain =
        voxel_draw_rotation_for_state(slope_type, slope_blend, voxel_facing_step(turret_facing));
    let disp = chain.transform_vector3(Vec3::new(0.0, turret_offset_units(offset_px), 0.0));
    (disp.x * scale, -disp.y * scale)
}

/// Screen displacement of one recoiling gun part along its local forward
/// axis (`-TravelSoFar` in Phobos `UnitClass_DrawAsVXL`), in pixels.
pub fn recoil_screen_offset(
    travel: f32,
    facing: u8,
    slope_type: u8,
    slope_blend: Option<VxlSlopeBlend>,
) -> (f32, f32) {
    if travel == 0.0 {
        return (0.0, 0.0);
    }
    let chain = voxel_draw_rotation_for_state(slope_type, slope_blend, voxel_facing_step(facing));
    let disp = chain.transform_vector3(Vec3::new(-travel, 0.0, 0.0));
    (disp.x, -disp.y)
}

/// Building draw43DA80's B8/C0 offsets, in pixels (+Y down), before their
/// shared TurretAnimX/Y anchor. Buildings truncate TurretOffset / 8 instead
/// of using the unit's lepton scale. Each recoil translates its own part
/// along local -X; the barrel then pitches about the turret translation.
/// A C0-only building does none of these translations and must not call it.
///
/// The rotation/pitch owners are shared with the voxel rasterizer. Executed
/// native matrices in tools/voxel_oracle/building_barrel.json bound the
/// separate float projection to less than 0.0001 pixel roundoff.
pub fn building_gun_screen_offsets(
    turret_offset: [i32; 3],
    facing: u8,
    barrel_pitch: i8,
    recoil: [f32; 2],
) -> [[f32; 2]; 2] {
    let yaw = voxel_body_facing(voxel_facing_step(facing));
    building_gun_translations(turret_offset, yaw, barrel_pitch, recoil).map(|translation| {
        let screen = voxel_camera_view().transform_vector3(translation);
        [screen.x, -screen.y]
    })
}

/// [`building_gun_screen_offsets`] before the camera: the B8 turret's and C0
/// barrel's translations in voxel space, `yaw` being the facing's matrix.
fn building_gun_translations(
    turret_offset: [i32; 3],
    yaw: Mat4,
    barrel_pitch: i8,
    recoil: [f32; 2],
) -> [Vec3; 2] {
    let translation = yaw.transform_vector3(Vec3::new(
        (turret_offset[0] / 8) as f32,
        (turret_offset[1] / 8) as f32,
        (turret_offset[2] / 8) as f32,
    ));
    let turret = translation - yaw.x_axis.truncate() * recoil[0];
    let pitched = voxel_barrel_pitch(Mat4::IDENTITY, barrel_pitch).transform_vector3(translation);
    let barrel = translation + yaw.transform_vector3(pitched - translation)
        - yaw.x_axis.truncate() * recoil[1];
    [turret, barrel]
}

/// VERA-only, experimental (`docs/en/picture-model-art.md`): the camera-space
/// draw matrices of a building's B8 turret and C0 barrel (Building draw
/// `43DA80`) for a declared model, each part's translation included: the
/// turret turns by the facing, the barrel turns and pitches as its VXL draws
/// ([`voxel_pitched_draw_rotation`] on level ground), each moved by
/// [`building_gun_translations`]. A C0-only building (`has_turret` false)
/// translates nothing, as its VXL draw does.
pub fn building_gun_draw_matrices(
    turret_offset: [i32; 3],
    facing: u8,
    barrel_pitch: i8,
    recoil: [f32; 2],
    has_turret: bool,
) -> [Mat4; 2] {
    let yaw = voxel_body_facing(voxel_facing_step(facing));
    let [turret, barrel] = if has_turret {
        building_gun_translations(turret_offset, yaw, barrel_pitch, recoil)
    } else {
        [Vec3::ZERO; 2]
    };
    let camera = voxel_camera_view();
    [
        camera * Mat4::from_translation(turret) * yaw,
        camera * Mat4::from_translation(barrel) * voxel_barrel_pitch(yaw, barrel_pitch),
    ]
}

#[cfg(all(test, tests_render_voxel))]
#[path = "vxl_building_tests.rs"]
mod building_tests;

/// Margin in pixels added around the sprite to avoid clipping.
const SPRITE_MARGIN: u32 = 2;

/// Retained 16.16 projection for magnified previews and shadow preparation.
/// Ordinary encoded VXL pixels instead use the native packed 8.8 owner.
const FP_SHIFT: i32 = 16;
const FP_SCALE: f32 = (1 << FP_SHIFT) as f32; // 65536.0

/// Configuration for rendering a single VXL model frame.
#[derive(Debug, Clone)]
pub struct VxlRenderParams {
    /// HVA animation frame index (0-based). Use 0 for idle pose.
    pub frame: u32,
    /// Keep a stationary section on frame zero's raster grid when
    /// animated parts change the cropped image's center.
    pub anchor_section: Option<usize>,
    /// One physical VXL section, or every section. VoxelAnim DrawIt749DCE
    /// submits its signed VoxelIndex to7540F0; ordinary Techno draws submit
    /// all sections. This does not change the first-section lighting owner.
    pub section: Option<usize>,
    /// Facing angle: 0–255 maps to 0–360° (RA2 convention).
    pub facing: u8,
    /// Terrain slope type (0–16). 0 = flat, 1-4 = edge ramps (full-edge tilt),
    /// 5-8 = corner ramps (corner tilt at NW/NE/SE/SW), 9-12 = corner tilt at
    /// NW/NE/SE/SW (byte-identical aliases of 5-8 in gamemd.exe), 13-16 = edge
    /// tilt at NW/NE/SE/SW. Original startup initializes slopes17-20 to identity.
    pub slope_type: u8,
    /// Optional 3-frame slope transition. When present, this replaces
    /// `slope_type` with an interpolated slope orientation.
    pub slope_blend: Option<VxlSlopeBlend>,
    /// A posed body's locomotor Draw_Matrix arm: a crash tilt's roll and
    /// pitch (`TechnoClass+0x328`, `+0x32C`) or a rocket's CurrentPitch
    /// (`RocketLocomotionClass+0x54`). When present the body draws through
    /// that arm instead of the slope matrices.
    pub body_tilt: Option<BodyTilt>,
    /// Original753D00 for ordinary bodies; Bullet46B0C0 and VoxelAnim749B70
    /// choose diffuse753C80 regardless of their matrix/HVA policy.
    pub lighting: VxlLighting,
    /// The light those pages shade with (Phobos `VoxelLightSource=`,
    /// `UseFixedVoxelLighting=`). Native 0x00887470 by default.
    pub light: vxl_normals::VxlLight,
    /// A barrel part's pitch step, `d32 - 8` of the barrel elevation
    /// (`TechnoClass+0x370`); 0 draws it level. Applies to the slope arm
    /// only: no tilting body carries a barrel in retail data.
    pub barrel_pitch: i8,
    /// Model-space-unit to pixel scale. Default: 1.0 — one unit is one pixel.
    ///
    /// The original applies no magnification anywhere between the section
    /// transform and the pixel write: the camera matrix is a pure rotation, and
    /// the only constants on the path are a ×256 (an 8.8 fixed-point shift, since
    /// the rasterizer indexes its 256×256 visibility map with the *high byte* of
    /// each 16-bit coordinate) and a +128 that centres the model in that buffer.
    /// So the VXL bounding-box units are already screen pixels.
    ///
    /// Kept as a field rather than a constant because the asset contact-sheet
    /// tool magnifies deliberately; production always leaves it at 1.0.
    pub scale: f32,
    /// The drawn TechnoType's `UseBuffer=` (0xB43180 during `0x00706ED0`):
    /// rasterize through the depth-tested leaves (`vxl_native`). False for
    /// every draw outside TechnoClass's voxel body, turret and barrel.
    pub use_buffer: bool,
    /// Ambient light intensity for fallback N·L shading. Default: 0.6.
    pub ambient: f32,
    /// Diffuse light intensity for fallback N·L shading. Default: 0.4.
    pub diffuse: f32,
    /// Light direction for fallback shading (when no VPL).
    pub light_dir: Vec3,
}

impl Default for VxlRenderParams {
    fn default() -> Self {
        let pitch: f32 = 50.0_f32.to_radians();
        let yaw: f32 = 240.0_f32.to_radians();
        let light_dir: Vec3 = Vec3::new(
            yaw.cos() * pitch.cos(),
            yaw.sin() * pitch.cos(),
            pitch.sin(),
        );
        Self {
            frame: 0,
            anchor_section: None,
            section: None,
            facing: 0,
            slope_type: 0,
            slope_blend: None,
            body_tilt: None,
            lighting: VxlLighting::BlinnPhong,
            light: vxl_normals::VxlLight::default(),
            barrel_pitch: 0,
            scale: 1.0,
            use_buffer: false,
            ambient: 0.6,
            diffuse: 0.4,
            light_dir,
        }
    }
}

/// Shared selection for geometry, native paint and preview fallback. Keep
/// original indices: HVA transforms and GPU limb identities index the source
/// file, even when a draw submits only one section.
fn section_indices(vxl: &VxlFile, section: Option<usize>) -> Option<std::ops::Range<usize>> {
    match section {
        Some(index) => {
            vxl.limbs.get(index)?;
            Some(index..index + 1)
        }
        None => Some(0..vxl.limbs.len()),
    }
}

/// A rendered 2D sprite produced by the software voxel rasterizer.
#[derive(Debug, Clone)]
pub struct VxlSprite {
    /// Palette-index pixel data (row-major, width × height bytes).
    /// Each byte is the post-VPL-shaded, pre-house-remap palette index.
    /// Byte 0 = transparent, including a zero VPL result that erased a prior
    /// voxel. This matches the original visibility-map convention. House remap
    /// and theater palette lookup happen at fragment-shader time.
    pub palette_indices: Vec<u8>,
    /// Per-pixel depth buffer (width × height floats). Used for depth-correct
    /// compositing of body/turret/barrel layers. NEG_INFINITY = no voxel.
    pub depth: Vec<f32>,
    /// Sprite width in pixels.
    pub width: u32,
    /// Sprite height in pixels.
    pub height: u32,
    /// X offset from model center to sprite top-left.
    pub offset_x: f32,
    /// Y offset from model center to sprite top-left.
    pub offset_y: f32,
    /// VERA's HD voxels, made when the draw's `hd` asks for them
    /// ([`render_vxl`]): the same draw at twice the resolution, `2 * width`
    /// by `2 * height`, aligned with this one.
    pub hd: Option<std::sync::Arc<VxlHd>>,
}

/// VERA's HD voxels, VERA-only, experimental (`docs/en/zoom-one-pass.md`): no
/// gamemd counterpart. A draw's stores placed at twice the resolution, each
/// covering two by two pixels at the half pixel its cursor reached
/// ([`native::PaintWrite::half`]), so a model with more voxels than its
/// native picture has pixels shows them while the camera zooms in: the unit
/// atlas and the pose cache bind these pictures beside their pages, and the
/// voxel blitters read them at a camera zoom above 1
/// (`sprite_voxel_shader.wgsl` `voxel_byte_at`). The native picture is
/// unchanged.
#[derive(Debug, Clone)]
pub struct VxlHd {
    /// Post-VPL palette indices, row-major, 0 transparent.
    pub palette_indices: Vec<u8>,
    /// The auxiliary depth of each pixel, as [`VxlSprite::depth`].
    pub depth: Vec<f32>,
}

// ---------------------------------------------------------------------------
// Packed voxel grid — 3D lookup built from the sparse Vec<VxlVoxel>.
// High byte = color_index, low byte = normal_index. Zero = empty cell.
// ---------------------------------------------------------------------------

/// Packed voxel data: `(color_index << 8) | normal_index`. Zero = empty.
type PackedVoxel = u16;

fn pack_voxel(color_index: u8, normal_index: u8) -> PackedVoxel {
    (color_index as u16) << 8 | normal_index as u16
}

fn unpack_color(v: PackedVoxel) -> u8 {
    (v >> 8) as u8
}

fn unpack_normal(v: PackedVoxel) -> u8 {
    (v & 0xFF) as u8
}

/// Build a dense 3D grid from a limb's sparse voxel list.
/// Indexed as `grid[x * sy * sz + y * sz + z]`.
fn build_voxel_grid(limb: &VxlLimb) -> Vec<PackedVoxel> {
    let sy: usize = limb.size_y as usize;
    let sz: usize = limb.size_z as usize;
    let total: usize = limb.size_x as usize * sy * sz;
    let mut grid: Vec<PackedVoxel> = vec![0u16; total];
    for v in &limb.voxels {
        let idx: usize = v.x as usize * sy * sz + v.y as usize * sz + v.z as usize;
        grid[idx] = pack_voxel(v.color_index, v.normal_index);
    }
    grid
}

// ---------------------------------------------------------------------------
// Back-to-front axis iteration — determines which direction to walk each
// axis so that farther voxels are processed first (painter's algorithm).
// ---------------------------------------------------------------------------

/// Iterator parameters for one axis: start, exclusive end, step direction.
struct AxisIter {
    start: i32,
    end: i32,
    step: i32,
}

impl AxisIter {
    /// Produce an iterator yielding values from start toward end by step.
    fn iter(&self) -> AxisRange {
        AxisRange {
            current: self.start,
            end: self.end,
            step: self.step,
        }
    }
}

struct AxisRange {
    current: i32,
    end: i32,
    step: i32,
}

impl Iterator for AxisRange {
    type Item = i32;
    fn next(&mut self) -> Option<i32> {
        if self.step > 0 && self.current >= self.end {
            return None;
        }
        if self.step < 0 && self.current <= self.end {
            return None;
        }
        let val: i32 = self.current;
        self.current += self.step;
        Some(val)
    }
}

/// Choose iteration direction for one axis based on the camera transform.
/// If moving along +axis increases depth (closer to camera), iterate
/// low→high so far voxels are drawn first and near voxels overwrite.
fn axis_order(size: u8, depth_contribution: f32) -> AxisIter {
    if depth_contribution >= 0.0 {
        // +axis = closer to camera → iterate low (far) to high (near).
        AxisIter {
            start: 0,
            end: size as i32,
            step: 1,
        }
    } else {
        // +axis = farther from camera → iterate high (far) to low (near).
        AxisIter {
            start: size as i32 - 1,
            end: -1,
            step: -1,
        }
    }
}

// ---------------------------------------------------------------------------
// Precomputed per-limb data gathered before rendering begins.
// ---------------------------------------------------------------------------

/// Per-limb data for retained previews and separate shadow preparation.
/// Ordinary CPU/GPU VXL paint uses the encoded native owner instead.
pub struct LimbRenderData {
    pub grid: Vec<PackedVoxel>,
    pub combined: Mat4,
    /// `slope × body facing × section` — the draw matrix before the camera,
    /// kept so the shadow bake can flatten in world space.
    pub model_to_world: Mat4,
    pub vpl_pages: [u8; 256],
    pub normals_mode: u8,
    pub size_x: u8,
    pub size_y: u8,
    pub size_z: u8,
}

/// Bounding box and layout info for a rendered VXL sprite.
/// Produced by `compute_sprite_bounds` for retained previews and shadow bakes.
pub struct SpriteBounds {
    pub width: u32,
    pub height: u32,
    pub fill_size: i32,
    pub half_fill: i32,
    pub buf_off_x_fp: i32,
    pub buf_off_y_fp: i32,
    pub offset_x: f32,
    pub offset_y: f32,
}

/// Native VXL destination rectangle relative to the part's draw anchor.
/// `VXL_Submit_BoundingBox 0x7540F0` transforms the full tailer min/max
/// extents (grid 0..size), unions the submitted limbs, and `0x754510` pads that one
/// union. This is intentionally independent of atlas voxel-center storage
/// bounds, SPRITE_MARGIN, splat footprint and zero/nonzero palette pixels.
///
/// Parsed production VXLs use the same exact corner/crop owner as their
/// raster. Magnified previews and manually constructed diagnostics retain
/// the old bounds calculation below. Caller slope/turret matrices retain
/// their separately documented parity boundaries.
pub fn native_vxl_draw_bounds(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
) -> Option<[i32; 4]> {
    let draw_matrix = voxel_params_draw_rotation(params, voxel_facing_step(params.facing));
    let indices = section_indices(vxl, params.section)?;
    if params.scale == 1.0
        && indices
            .clone()
            .all(|index| vxl.limbs[index].native_spans.is_some())
    {
        let geometry = native::prepare_geometry(
            vxl,
            hva,
            params.frame,
            draw_matrix,
            params.use_buffer,
            params.section,
        )?;
        let [x, y, _, _, width, height] = geometry.rect;
        return Some([x, y, width, height]);
    }
    let mut minimum = [f32::INFINITY; 2];
    let mut maximum = [f32::NEG_INFINITY; 2];
    for limb_index in indices {
        let limb = &vxl.limbs[limb_index];
        if limb.size_x == 0 || limb.size_y == 0 || limb.size_z == 0 {
            return None;
        }
        let sizes = Vec3::new(limb.size_x as f32, limb.size_y as f32, limb.size_z as f32);
        let minimum_model = Vec3::new(limb.bounds[0], limb.bounds[1], limb.bounds[2]);
        let maximum_model = Vec3::new(limb.bounds[3], limb.bounds[4], limb.bounds[5]);
        let section_scale = Mat4::from_scale((maximum_model - minimum_model) / sizes);
        let raw = hva
            .and_then(|h| h.get_transform(params.frame, limb_index as u32))
            .unwrap_or(&limb.transform);
        let section =
            Mat4::from_translation(minimum_model) * hva_to_mat4(raw, limb.scale) * section_scale;
        let combined = draw_matrix * section;
        for corner in 0..8 {
            let point = Vec3::new(
                if corner & 1 != 0 { sizes.x } else { 0.0 },
                if corner & 2 != 0 { sizes.y } else { 0.0 },
                if corner & 4 != 0 { sizes.z } else { 0.0 },
            );
            let projected = combined.transform_point3(point);
            let xy = [projected.x * params.scale, -projected.y * params.scale];
            for axis in 0..2 {
                if !xy[axis].is_finite() {
                    return None;
                }
                minimum[axis] = minimum[axis].min(xy[axis]);
                maximum[axis] = maximum[axis].max(xy[axis]);
            }
        }
    }
    native_draw_bounds_from_extents(minimum, maximum)
}

/// `0x754513..0x75470F`: extrema are stored f32, center is computed in x87
/// and stored f32 once, whereas span reaches truncating ftol without an
/// intermediate f32 store. Use the shared x87 owner for the chopped f32
/// center store; a Rust f64-to-f32 cast rounds to nearest instead.
/// Returns destination x/y/width/height; native's additional source x/y
/// output is for its 256x256 temporary surface, not this atlas allocation.
pub fn native_draw_bounds_from_extents(minimum: [f32; 2], maximum: [f32; 2]) -> Option<[i32; 4]> {
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53};

    let mut result = [0; 4];
    for axis in 0..2 {
        if maximum[axis] < minimum[axis] {
            return None;
        }
        let min = X87Chop53::load_f32(NativeF32Bits::from_bits(minimum[axis].to_bits())).ok()?;
        let max = X87Chop53::load_f32(NativeF32Bits::from_bits(maximum[axis].to_bits())).ok()?;
        let half = X87Chop53::load_f64(NativeF64Bits::HALF).ok()?;
        let center = X87Chop53::store_f32(X87Chop53::mul(X87Chop53::add(min, max), half)).ok()?;
        let center =
            i32::try_from(X87Chop53::ftol_i64(X87Chop53::load_f32(center).ok()?).ok()?).ok()?;
        let span = i32::try_from(X87Chop53::ftol_i64(X87Chop53::sub(max, min)).ok()?).ok()?;
        // Invalid or unrepresentable assets yield explicit missing metadata.
        let extent = span.checked_add(8)?;
        result[axis] = center.checked_sub(extent / 2)?;
        result[axis + 2] = extent;
    }
    Some(result)
}

/// Section `index` of a model at animation frame `frame`: from its voxel grid
/// to model space.
pub fn section_transform(limb: &VxlLimb, hva: Option<&HvaFile>, frame: u32, index: usize) -> Mat4 {
    // Section scale: maps grid coordinates to model-space units.
    let side = |low: usize, size: u8| {
        if size > 0 {
            (limb.bounds[low + 3] - limb.bounds[low]) / f32::from(size)
        } else {
            1.0
        }
    };
    let scale = Mat4::from_scale(Vec3::new(
        side(0, limb.size_x),
        side(1, limb.size_y),
        side(2, limb.size_z),
    ));
    let translate =
        Mat4::from_translation(Vec3::new(limb.bounds[0], limb.bounds[1], limb.bounds[2]));
    let bone = hva
        .and_then(|hva| hva.get_transform(frame, index as u32))
        .unwrap_or(&limb.transform);
    translate * hva_to_mat4(bone, limb.scale) * scale
}

/// Precompute per-limb transforms, voxel grids, lighting pages, and footprints.
///
/// This is Phase 1 of the VXL render pipeline. It builds the combined
/// world+section transform for each non-empty limb, computes VPL brightness
/// pages, and returns the maximum voxel footprint for retained previews and
/// the separate shadow owner. Ordinary CPU/GPU paint uses native preparation.
pub fn prepare_limb_data(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
) -> (Vec<LimbRenderData>, f32) {
    let Some(indices) = section_indices(vxl, params.section) else {
        return (Vec::new(), 1.0);
    };
    // Facing is quantized to 32 steps before the rotation matrix is built, so
    // every voxel body, turret and barrel renders at exactly 1 of 32 orientations.
    let facing_step: u8 = voxel_facing_step(params.facing);
    let scale: f32 = params.scale;

    // The simple (no-rock) draw path builds `slope_matrix * facing_rotation`, then
    // the render step applies the camera/view matrix outside that result. Keep
    // facing separate so terrain slope stays world/cell-oriented instead of
    // rotating with the unit body.
    //
    // Both camera rotations are negative. The signs are load-bearing: the body term
    // carries a compensating +90°, and although the two cancel on flat ground they
    // sit on opposite sides of `slope_mat`, which does not commute with a Z rotation.
    // Flipping either sign tilts ramped units about an axis 90° away from the
    // original's while leaving flat ground looking correct.
    let body_facing: Mat4 = voxel_body_facing(facing_step);

    // Terrain slope is a property of the cell, not the limb: one matrix per draw.
    let slope_mat: Mat4 = params
        .slope_blend
        .map(compute_slope_blend_rotation)
        .unwrap_or_else(|| compute_slope_rotation(params.slope_type));

    let draw_matrix = voxel_params_draw_rotation(params, facing_step);
    let draw_rotation = Mat3::from_mat4(draw_matrix);
    let model_rotation =
        affine::matrix_product(slope_mat, body_facing).expect("finite voxel rotation");
    let mut limb_data: Vec<LimbRenderData> = Vec::new();
    let mut max_footprint: f32 = 1.0;

    for limb_idx in indices {
        let limb = &vxl.limbs[limb_idx];
        if limb.voxels.is_empty() {
            continue;
        }

        // Ordinary UnitClass body draw at 0x0073B70E..0x0073B742 passes
        // camera * locomotor to TechnoClass::Render, so lighting includes
        // the camera but precedes the HVA transform. See the executable
        // vectors in tools/voxel_oracle/lighting.py and vxl_normals.rs.
        let vpl_pages: [u8; 256] =
            params
                .lighting
                .pages(limb.normals_mode, draw_rotation, params.light);

        let section_transform = section_transform(limb, hva, params.frame, limb_idx);
        let combined: Mat4 = draw_matrix * section_transform;

        let footprint: f32 = compute_voxel_footprint(&combined, scale);
        if footprint > max_footprint {
            max_footprint = footprint;
        }

        let grid: Vec<PackedVoxel> = build_voxel_grid(limb);

        limb_data.push(LimbRenderData {
            grid,
            combined,
            model_to_world: model_rotation * section_transform,
            vpl_pages,
            normals_mode: limb.normals_mode,
            size_x: limb.size_x,
            size_y: limb.size_y,
            size_z: limb.size_z,
        });
    }

    (limb_data, max_footprint)
}

/// Stencil value written for shadow pixels; the voxel sprite shader only tests
/// non-zero when `FX_SHADOW` is set, so the value itself is not a palette index.
pub const SHADOW_STENCIL_INDEX: u8 = 1;

/// Screen-space shift of the shadow footprint, in pixels.
///
/// `VXL_LightDirection_Setup` (0x00754C00) stores, next to the light vector,
/// `(-6 × light.x, 0, 0)` at 0x00887420 (constant -6.0 at 0x007F6950): the
/// voxel shadow light vector. With the binary's light.x = -0.5 that is
/// (3, 0, 0), added to every flattened corner after the camera transform and
/// before the Y flip in `VXL_Submit_Billboard` (0x00753F90), i.e. three pixels
/// to the right. Kept as the binary's constant rather than derived from this
/// renderer's model-space lighting vector (see `vxl_normals`).
const SHADOW_LIGHT_OFFSET_PX: f32 = 3.0;

/// Occupied-column shadow for models without encoded spans.
pub fn render_legacy_vxl_shadow(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
) -> VxlSprite {
    let (limbs, _) = prepare_limb_data(vxl, hva, params);
    if limbs.is_empty() {
        return VxlSprite {
            palette_indices: vec![0u8; 4],
            depth: Vec::new(),
            width: 2,
            height: 2,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
    }
    let scale: f32 = params.scale;
    let shift: Mat4 = Mat4::from_translation(Vec3::new(SHADOW_LIGHT_OFFSET_PX, 0.0, 0.0));
    let camera: Mat4 = voxel_camera_view();

    // Bottom-face limbs: same grids, the full draw matrix, one voxel of height
    // so the shared bounds routine measures the z-min face's parallelogram.
    let flat: Vec<LimbRenderData> = limbs
        .iter()
        .map(|ld| LimbRenderData {
            grid: Vec::new(),
            combined: shift * camera * ld.model_to_world,
            model_to_world: ld.model_to_world,
            vpl_pages: ld.vpl_pages,
            normals_mode: ld.normals_mode,
            size_x: ld.size_x,
            size_y: ld.size_y,
            size_z: 1,
        })
        .collect();
    let mut max_footprint: f32 = 1.0;
    for ld in &flat {
        max_footprint = max_footprint.max(compute_voxel_footprint(&ld.combined, scale));
    }
    let bounds: SpriteBounds = compute_sprite_bounds(&flat, scale, max_footprint);
    let width: u32 = bounds.width;
    let height: u32 = bounds.height;
    let mut stencil: Vec<u8> = vec![0u8; (width * height) as usize];
    let fill_size: i32 = bounds.fill_size;
    let half_fill: i32 = bounds.half_fill;

    for (src, ld) in limbs.iter().zip(flat.iter()) {
        let sy: usize = src.size_y as usize;
        let sz: usize = src.size_z as usize;
        for ix in 0..src.size_x {
            for iy in 0..src.size_y {
                let base: usize = ix as usize * sy * sz + iy as usize * sz;
                if !src.grid[base..base + sz].iter().any(|&v| v != 0) {
                    continue;
                }
                let world: Vec3 = ld
                    .combined
                    .transform_point3(Vec3::new(ix as f32, iy as f32, 0.0));
                let sx_fp: i32 = (world.x * scale * FP_SCALE) as i32;
                let sy_fp: i32 = (-world.y * scale * FP_SCALE) as i32;
                let px: i32 = (sx_fp + bounds.buf_off_x_fp) >> FP_SHIFT;
                let py: i32 = (sy_fp + bounds.buf_off_y_fp) >> FP_SHIFT;
                for dy in -half_fill..=(fill_size - 1 - half_fill) {
                    for dx in -half_fill..=(fill_size - 1 - half_fill) {
                        let fx: i32 = px + dx;
                        let fy: i32 = py + dy;
                        if fx < 0 || fy < 0 || fx >= width as i32 || fy >= height as i32 {
                            continue;
                        }
                        stencil[fy as usize * width as usize + fx as usize] = SHADOW_STENCIL_INDEX;
                    }
                }
            }
        }
    }

    VxlSprite {
        palette_indices: stencil,
        depth: Vec::new(),
        width,
        height,
        offset_x: bounds.offset_x,
        offset_y: bounds.offset_y,
        hd: None,
    }
}

/// Compute the sprite bounding box from precomputed limb transforms.
///
/// This is Phase 2 of the VXL render pipeline. It projects the 8 corners of
/// each limb's voxel grid through the combined transform to find the screen-
/// space bounding box, then computes pixel dimensions and buffer offsets.
/// Used by retained previews and shadow bakes, not ordinary encoded paint.
pub fn compute_sprite_bounds(
    limb_data: &[LimbRenderData],
    scale: f32,
    max_footprint: f32,
) -> SpriteBounds {
    let fill_size: i32 = max_footprint.ceil().max(1.0) as i32;
    let half_fill: i32 = fill_size / 2;

    let mut min_x_fp: i32 = i32::MAX;
    let mut max_x_fp: i32 = i32::MIN;
    let mut min_y_fp: i32 = i32::MAX;
    let mut max_y_fp: i32 = i32::MIN;

    for ld in limb_data {
        let gx: f32 = (ld.size_x as i32 - 1).max(0) as f32;
        let gy: f32 = (ld.size_y as i32 - 1).max(0) as f32;
        let gz: f32 = (ld.size_z as i32 - 1).max(0) as f32;
        let corners: [Vec3; 8] = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(gx, 0.0, 0.0),
            Vec3::new(0.0, gy, 0.0),
            Vec3::new(gx, gy, 0.0),
            Vec3::new(0.0, 0.0, gz),
            Vec3::new(gx, 0.0, gz),
            Vec3::new(0.0, gy, gz),
            Vec3::new(gx, gy, gz),
        ];
        for corner in &corners {
            let world_pos: Vec3 = ld.combined.transform_point3(*corner);
            let sx_fp: i32 = (world_pos.x * scale * FP_SCALE) as i32;
            let sy_fp: i32 = (-world_pos.y * scale * FP_SCALE) as i32;
            if sx_fp < min_x_fp {
                min_x_fp = sx_fp;
            }
            if sx_fp > max_x_fp {
                max_x_fp = sx_fp;
            }
            if sy_fp < min_y_fp {
                min_y_fp = sy_fp;
            }
            if sy_fp > max_y_fp {
                max_y_fp = sy_fp;
            }
        }
    }

    let width: u32 =
        ((max_x_fp - min_x_fp) >> FP_SHIFT) as u32 + 1 + SPRITE_MARGIN * 2 + fill_size as u32;
    let height: u32 =
        ((max_y_fp - min_y_fp) >> FP_SHIFT) as u32 + 1 + SPRITE_MARGIN * 2 + fill_size as u32;

    let margin_fp: i32 = (SPRITE_MARGIN as i32 + half_fill) << FP_SHIFT;
    let buf_off_x_fp: i32 = -min_x_fp + margin_fp;
    let buf_off_y_fp: i32 = -min_y_fp + margin_fp;

    let offset_x: f32 = (min_x_fp >> FP_SHIFT) as f32 - SPRITE_MARGIN as f32 - half_fill as f32;
    let offset_y: f32 = (min_y_fp >> FP_SHIFT) as f32 - SPRITE_MARGIN as f32 - half_fill as f32;

    SpriteBounds {
        width,
        height,
        fill_size,
        half_fill,
        buf_off_x_fp,
        buf_off_y_fp,
        offset_x,
        offset_y,
    }
}

/// Render a VXL model to a 2D RGBA sprite using back-to-front spatial iteration.
///
/// Voxels are iterated in spatial order determined by the camera transform so
/// that closer voxels naturally overwrite farther ones (painter's algorithm).
/// Each voxel is projected and drawn as a small filled rectangle. Z-buffer is
/// maintained for inter-limb occlusion and downstream body/turret compositing.
///
/// `hd` also makes the encoded draw's [`VxlHd`] picture: the unit atlas and
/// the pose cache pass the frame's switch they keep; tools and tests pass
/// false.
pub fn render_vxl(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    hd: bool,
) -> VxlSprite {
    render_vxl_on(vxl, hva, params, vpl, None, hd)
}

/// A voxel image rasterized on the CPU, or one for the GPU raster
/// to draw where it lands.
pub enum VoxelImage<'a> {
    Cpu(VxlSprite),
    /// An ordinary draw: the VXL, what a CPU raster of it needs, and the
    /// native raster the GPU executes.
    Paint {
        vxl: &'a VxlFile,
        hva: Option<&'a HvaFile>,
        params: VxlRenderParams,
        raster: NativeRaster,
    },
    /// A ground shadow stencil (756860).
    Stencil {
        vxl: &'a VxlFile,
        raster: shadow::StencilRaster,
    },
}

impl VoxelImage<'_> {
    /// The image rasterized on the CPU, `hd` as [`render_vxl`]'s; None where
    /// that raster fails.
    pub fn render_cpu(self, vpl: Option<&VplFile>, hd: bool) -> Option<VxlSprite> {
        match self {
            Self::Cpu(sprite) => Some(sprite),
            Self::Paint {
                vxl, hva, params, ..
            } => Some(render_vxl(vxl, hva, &params, vpl, hd)),
            Self::Stencil { vxl, raster } => shadow::render_raster(vxl, &raster),
        }
    }

    /// The image's size, and its offset from the draw point.
    pub fn frame(&self) -> ([u32; 2], [f32; 2]) {
        let rect_frame = |[x, y, _, _, width, height]: [i32; 6]| {
            ([width as u32, height as u32], [x as f32, y as f32])
        };
        match self {
            Self::Cpu(sprite) => (
                [sprite.width, sprite.height],
                [sprite.offset_x, sprite.offset_y],
            ),
            Self::Paint { raster, .. } => rect_frame(raster.rect),
            Self::Stencil { raster, .. } => rect_frame(raster.rect),
        }
    }
}

/// [`render_vxl`] as an image for the GPU raster wherever the native raster
/// draws it; `hd` is the CPU raster's elsewhere.
pub fn voxel_image<'a>(
    vxl: &'a VxlFile,
    hva: Option<&'a HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    hd: bool,
) -> VoxelImage<'a> {
    match native::prepare_raster(vxl, hva, params) {
        Some(raster) => VoxelImage::Paint {
            vxl,
            hva,
            params: params.clone(),
            raster,
        },
        None => VoxelImage::Cpu(render_vxl(vxl, hva, params, vpl, hd)),
    }
}

/// [`render_vxl`] on the shared `depth` map when depth-tested; None draws on
/// a clear one. The legacy fallback ignores it, and makes no HD picture.
pub fn render_vxl_on(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    depth: Option<&mut DepthMap>,
    hd: bool,
) -> VxlSprite {
    if let Some(draw) = prepare_native_draw(vxl, hva, params, vpl, depth)
        && let Some(sprite) = draw.render_cpu(hd)
    {
        return sprite;
    }
    // Magnified previews, constructed diagnostic models, or invalid native
    // streams/crops use the prior general projection. Production stock VXLs
    // use the encoded native path above; this fallback is not a parity claim.
    render_vxl_legacy(vxl, hva, params, vpl)
}

fn render_vxl_legacy(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
) -> VxlSprite {
    let scale: f32 = params.scale;

    // Phase 1: Precompute per-limb transforms, grids, and footprints.
    let (limb_data, max_footprint) = prepare_limb_data(vxl, hva, params);

    // Handle empty models.
    if limb_data.is_empty() {
        return VxlSprite {
            palette_indices: vec![0],
            depth: vec![f32::NEG_INFINITY],
            width: 1,
            height: 1,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
    }

    // Phase 2: Compute bounding box from grid corners (fixed-point).
    let bounds: SpriteBounds = compute_sprite_bounds(&limb_data, scale, max_footprint);
    let width: u32 = bounds.width;
    let height: u32 = bounds.height;
    let pixel_count: usize = width as usize * height as usize;

    // Atlas pixels = post-VPL palette indices. Byte 0 = transparent (matches
    // the engine's visibility-map convention; the fragment shader discards 0).
    let mut palette_indices: Vec<u8> = vec![0u8; pixel_count];
    let mut depth_buf: Vec<f32> = vec![f32::NEG_INFINITY; pixel_count];

    let fill_size: i32 = bounds.fill_size;
    let half_fill: i32 = bounds.half_fill;
    let buf_off_x_fp: i32 = bounds.buf_off_x_fp;
    let buf_off_y_fp: i32 = bounds.buf_off_y_fp;

    // --- Phase 3: Back-to-front spatial iteration per limb ---

    for ld in &limb_data {
        // Determine iteration direction per axis from the camera transform.
        // The Z component of the transformed axis vector tells us which
        // direction along that axis is "toward the camera" (higher depth).
        let depth_x: f32 = ld.combined.transform_vector3(Vec3::X).z;
        let depth_y: f32 = ld.combined.transform_vector3(Vec3::Y).z;
        let depth_z: f32 = ld.combined.transform_vector3(Vec3::Z).z;

        let iter_x: AxisIter = axis_order(ld.size_x, depth_x);
        let iter_y: AxisIter = axis_order(ld.size_y, depth_y);
        let iter_z: AxisIter = axis_order(ld.size_z, depth_z);

        let sy: usize = ld.size_y as usize;
        let sz: usize = ld.size_z as usize;

        for ix in iter_x.iter() {
            for iy in iter_y.iter() {
                for iz in iter_z.iter() {
                    let grid_idx: usize = ix as usize * sy * sz + iy as usize * sz + iz as usize;
                    let packed: PackedVoxel = ld.grid[grid_idx];
                    if packed == 0 {
                        continue;
                    }

                    let color_index: u8 = unpack_color(packed);
                    let normal_index: u8 = unpack_normal(packed);

                    // Post-VPL palette index — the byte the engine writes to
                    // its visibility map. House remap + RGB lookup happen at
                    // fragment-shader time. No-VPL path falls back to raw
                    // color_index (no per-pixel diffuse shading on this path;
                    // production always has VPL loaded).
                    let final_color_index: u8 = match vpl {
                        Some(vpl_file) => {
                            let page: u8 = ld.vpl_pages[normal_index as usize];
                            vpl_file.get_palette_index(page, color_index)
                        }
                        None => color_index,
                    };
                    // Retained preview behavior, not a native invariant. The
                    // ordinary encoded raster always stores zero VPL results.
                    let final_color_index: u8 = if final_color_index == 0 {
                        color_index
                    } else {
                        final_color_index
                    };

                    // Project voxel center to screen space (fixed-point truncation).
                    let center: Vec3 = Vec3::new(ix as f32, iy as f32, iz as f32);
                    let world_pos: Vec3 = ld.combined.transform_point3(center);
                    let depth: f32 = world_pos.z;

                    // 16.16 fixed-point projection with truncation (>> 16).
                    // The `as i32` cast truncates toward zero, matching the
                    // original RA2/TS integer math pixel-snapping behavior.
                    let sx_fp: i32 = (world_pos.x * scale * FP_SCALE) as i32;
                    let sy_fp: i32 = (-world_pos.y * scale * FP_SCALE) as i32;
                    let px: i32 = (sx_fp + buf_off_x_fp) >> FP_SHIFT;
                    let py: i32 = (sy_fp + buf_off_y_fp) >> FP_SHIFT;

                    // Plot a filled rectangle centered on the projected point.
                    // Z-buffer check needed for inter-limb occlusion.
                    for dy in -half_fill..=(fill_size - 1 - half_fill) {
                        for dx in -half_fill..=(fill_size - 1 - half_fill) {
                            let fx: i32 = px + dx;
                            let fy: i32 = py + dy;
                            if fx < 0 || fy < 0 || fx >= width as i32 || fy >= height as i32 {
                                continue;
                            }
                            let buf_idx: usize = fy as usize * width as usize + fx as usize;
                            if depth < depth_buf[buf_idx] {
                                continue;
                            }
                            depth_buf[buf_idx] = depth;
                            palette_indices[buf_idx] = final_color_index;
                        }
                    }
                }
            }
        }
    }

    VxlSprite {
        palette_indices,
        depth: depth_buf,
        width,
        height,
        offset_x: bounds.offset_x,
        offset_y: bounds.offset_y,
        hd: None,
    }
}

/// Compute the screen-space pixel footprint for one voxel unit.
///
/// Projects the 3 unit axis vectors (1,0,0), (0,1,0), (0,0,1) through the
/// combined section+world transform and returns the maximum screen-space
/// distance. This determines how large a rectangle to draw for each voxel.
pub fn compute_voxel_footprint(combined: &Mat4, scale: f32) -> f32 {
    let origin: Vec3 = combined.transform_point3(Vec3::ZERO);
    let mut max_dist: f32 = 0.0;
    for axis in &[Vec3::X, Vec3::Y, Vec3::Z] {
        let projected: Vec3 = combined.transform_point3(*axis);
        let dx: f32 = (projected.x - origin.x) * scale;
        let dy: f32 = (projected.y - origin.y) * scale;
        let dist: f32 = (dx * dx + dy * dy).sqrt();
        if dist > max_dist {
            max_dist = dist;
        }
    }
    max_dist
}

/// Convert HVA 3×4 row-major transform to glam Mat4.
/// Translation (indices 3, 7, 11) scaled by limb_scale.
pub fn hva_to_mat4(raw: &[f32; 12], limb_scale: f32) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(raw[0], raw[4], raw[8], 0.0),
        Vec4::new(raw[1], raw[5], raw[9], 0.0),
        Vec4::new(raw[2], raw[6], raw[10], 0.0),
        Vec4::new(
            raw[3] * limb_scale,
            raw[7] * limb_scale,
            raw[11] * limb_scale,
            1.0,
        ),
    )
}

#[cfg(all(test, tests_render_voxel))]
mod tests {
    use super::*;
    use crate::assets::vxl_file::{VxlLimb, VxlVoxel};

    #[test]
    fn cache_facings_round_and_wrap_at_all_heading_boundaries() {
        for facing in 0..=u16::MAX {
            let nearest = ((u32::from(facing) + 1024) / 2048) % 32;
            assert_eq!(canonical_turret_facing(facing), (nearest * 8) as u8);
            if facing & 255 == 0 {
                assert_eq!(
                    canonical_unit_facing((facing >> 8) as u8),
                    (nearest * 8) as u8
                );
            }
        }
    }

    #[test]
    fn prepared_lighting_matches_native_all_flat_facings() {
        let vectors: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/voxel_oracle/lighting.json",
        ))
        .unwrap();
        let mut vxl = make_test_vxl();
        for case in vectors["cases"].as_array().unwrap() {
            let step = case["step"].as_u64().unwrap() as u8;
            let mode = case["mode"].as_u64().unwrap() as u8;
            vxl.limbs[0].normals_mode = mode;
            let params = VxlRenderParams {
                facing: step * 8,
                ..Default::default()
            };
            let (limbs, _) = prepare_limb_data(&vxl, None, &params);
            let matrix = voxel_draw_rotation(Mat4::IDENTITY, voxel_body_facing(step));
            for row in 0..3 {
                for col in 0..3 {
                    assert_eq!(
                        matrix.col(col)[row].to_bits(),
                        case["draw_matrix_bits"][row * 4 + col].as_u64().unwrap() as u32,
                        "matrix step {step} row {row} col {col}"
                    );
                }
            }
            let expected = case["pages"].as_str().unwrap();
            for normal in 0..256 {
                let page = u8::from_str_radix(&expected[normal * 2..normal * 2 + 2], 16).unwrap();
                assert_eq!(
                    limbs[0].vpl_pages[normal], page,
                    "prepared step {step} mode {mode} normal {normal}"
                );
            }
        }
    }

    fn make_test_vxl() -> VxlFile {
        let identity: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        VxlFile {
            limb_count: 1,
            body_size: 0,
            palette: vec![[0; 3]; 256],
            limbs: vec![VxlLimb {
                native_spans: None,
                name: "body".to_string(),
                scale: 1.0,
                bounds: [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0],
                transform: identity,
                size_x: 2,
                size_y: 2,
                size_z: 2,
                normals_mode: 4,
                voxels: vec![
                    VxlVoxel {
                        x: 1,
                        y: 1,
                        z: 1,
                        color_index: 10,
                        normal_index: 0,
                    },
                    VxlVoxel {
                        x: 0,
                        y: 0,
                        z: 0,
                        color_index: 20,
                        normal_index: 1,
                    },
                ],
            }],
        }
    }

    #[test]
    fn all_renderer_slope_entries_match_original_startup_bits() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/ordinary_collision_vectors.json",
        ))
        .unwrap();
        for (slope, row) in corpus["slope_matrices"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
        {
            let actual = compute_slope_rotation(slope as u8);
            let bits: [u32; 12] = std::array::from_fn(|i| actual.col(i % 4)[i / 4].to_bits());
            let expected: [u32; 12] = std::array::from_fn(|i| row[i].as_u64().unwrap() as u32);
            assert_eq!(bits, expected, "slope {slope}");
        }
    }

    fn assert_mat4_close(actual: Mat4, expected: Mat4, epsilon: f32) {
        let actual_cols = actual.to_cols_array();
        let expected_cols = expected.to_cols_array();
        for (idx, (a, e)) in actual_cols.iter().zip(expected_cols.iter()).enumerate() {
            assert!(
                (*a - *e).abs() <= epsilon,
                "matrix element {} mismatch: got {}, expected {}",
                idx,
                a,
                e
            );
        }
    }

    #[test]
    fn turret_pivot_uses_all_three_axes() {
        let x = turret_pivot_screen_offset([50, 0, 0], 0, 0, 1.0);
        let y = turret_pivot_screen_offset([0, 50, 0], 0, 0, 1.0);
        let z = turret_pivot_screen_offset([0, 0, 50], 0, 0, 1.0);
        assert_ne!(x, y, "the lateral axis moves the pivot");
        assert_ne!(x, z, "the height axis moves the pivot");
        assert_ne!(y, z);
    }

    #[test]
    fn test_turret_pivot_rides_the_hull_tilt() {
        // The original translates the body matrix along its own X column, so
        // the pivot is a point on the tilted hull. A fixed screen-space nudge
        // cannot reproduce that: on a ramp the pivot has to move with the hull
        // it is bolted to.
        let flat = turret_pivot_screen_offset([50, 0, 0], 0, 0, 1.0);
        let ramp = turret_pivot_screen_offset([50, 0, 0], 0, 4, 1.0);
        assert!(
            (flat.0 - ramp.0).abs() > 0.05 || (flat.1 - ramp.1).abs() > 0.05,
            "turret pivot must shift on a ramp; flat={:?} ramp={:?}",
            flat,
            ramp
        );

        // The offset rides the native body basis.
        let vectors: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/voxel_oracle/lighting.json",
        ))
        .unwrap();
        let raw = &vectors["cases"][0]["draw_matrix_bits"];
        let units = turret_offset_units(50);
        let expected_x = f32::from_bits(raw[0].as_u64().unwrap() as u32) * units;
        let expected_y = -f32::from_bits(raw[4].as_u64().unwrap() as u32) * units;
        assert_eq!(flat, (expected_x, expected_y));

        // Negative offsets (stock artmd.ini ships -100 and -80) mirror the pivot.
        let back = turret_pivot_screen_offset([-40, 0, 0], 0, 0, 1.0);
        let fwd = turret_pivot_screen_offset([40, 0, 0], 0, 0, 1.0);
        assert!((back.0 + fwd.0).abs() < 1e-4 && (back.1 + fwd.1).abs() < 1e-4);

        assert_eq!(turret_pivot_screen_offset([0, 0, 0], 0, 0, 1.0), (0.0, 0.0));
    }

    /// A native row-major 3x4 matrix from its twelve binary32 words, bottom
    /// row `0 0 0 1`.
    fn row_major_matrix(words: impl IntoIterator<Item = u32>) -> Mat4 {
        let words: Vec<u32> = words.into_iter().collect();
        assert_eq!(words.len(), 12, "a 3x4 matrix");
        let mut matrix = Mat4::IDENTITY;
        for row in 0..3 {
            for col in 0..4 {
                matrix.col_mut(col)[row] = f32::from_bits(words[row * 4 + col]);
            }
        }
        matrix
    }

    /// A native row-major 3x4 matrix written as twelve hex binary32 words.
    fn native_words(words: &serde_json::Value) -> Mat4 {
        row_major_matrix(
            words
                .as_str()
                .expect("matrix words")
                .split(' ')
                .map(|word| u32::from_str_radix(word, 16).expect("hex word")),
        )
    }

    /// Parity with `tools/rocket_oracle/draw_matrix.json`: the original
    /// Rocket Draw_Matrix along the native flight corpus and over every
    /// facing step, and the camera product the aircraft draw takes of it.
    #[test]
    fn rocket_draw_matrix_matches_native() {
        let vectors: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/rocket_oracle/draw_matrix.json",
        ))
        .unwrap();
        // Bit for bit, zero signs included.
        let bits = |matrix: Mat4| matrix.to_cols_array().map(f32::to_bits);
        assert_eq!(
            bits(native_words(&vectors["camera"])),
            bits(voxel_camera_view())
        );
        let (mut samples, mut draws) = (0, 0);
        for row in vectors["rows"].as_array().unwrap() {
            let name = row["name"].as_str().unwrap();
            for sample in row["samples"].as_array().unwrap() {
                let facing = sample["facing"].as_u64().unwrap() as u16;
                let pitch = f32::from_bits(sample["current_pitch"].as_u64().unwrap() as u32);
                // Presentation keys the body by the facing's high byte.
                let facing_byte = canonical_unit_facing((facing >> 8) as u8);
                let step = voxel_facing_step(facing_byte);
                assert_eq!(step, voxel_facing_step_u16(facing), "{name}: {facing:#06X}");
                let case = format!(
                    "{name}: facing {facing:#06X} pitch {:#010X}",
                    pitch.to_bits()
                );
                assert_eq!(
                    bits(voxel_rocket_locomotor_matrix(step, pitch)),
                    bits(native_words(&sample["matrix"])),
                    "{case}: Draw_Matrix"
                );
                samples += 1;
                if !sample["draw"].is_null() {
                    let params = VxlRenderParams {
                        facing: facing_byte,
                        body_tilt: Some(BodyTilt::Rocket(pitch)),
                        ..VxlRenderParams::default()
                    };
                    assert_eq!(
                        bits(voxel_params_draw_rotation(&params, step)),
                        bits(native_words(&sample["draw"])),
                        "{case}: camera product"
                    );
                    draws += 1;
                }
            }
        }
        assert_eq!((samples, draws), (2247, 504));
    }

    #[test]
    fn flat_geometry_uses_native_camera_and_facing_basis() {
        let vxl = make_test_vxl();
        let params = VxlRenderParams {
            facing: 64,
            slope_type: 0,
            ..Default::default()
        };

        let (limbs, _) = prepare_limb_data(&vxl, None, &params);
        let combined = limbs[0].combined;

        // The independent native matrix includes table-trig asymmetry. It
        // cannot be collapsed into a mathematically exact single yaw.
        let vectors: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/voxel_oracle/lighting.json",
        ))
        .unwrap();
        let raw: Vec<f32> = vectors["cases"][16]["draw_matrix_bits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| f32::from_bits(value.as_u64().unwrap() as u32))
            .collect();
        let native = Mat4::from_cols(
            Vec4::new(raw[0], raw[4], raw[8], 0.0),
            Vec4::new(raw[1], raw[5], raw[9], 0.0),
            Vec4::new(raw[2], raw[6], raw[10], 0.0),
            Vec4::W,
        );
        let flat_order = native * Mat4::from_translation(Vec3::new(-1.0, -1.0, -1.0));

        assert_mat4_close(combined, flat_order, 1e-6);
    }

    #[test]
    fn original_native_slope_interpolation_reaches_renderer_unchanged() {
        let golden: serde_json::Value =
            serde_json::from_str(crate::test_fixture::text("tools/native_slope_blend.json"))
                .unwrap();
        for row in golden["cases"].as_array().unwrap() {
            let input = &row["input"];
            let phase = f64::from_bits(input["phase_bits"].as_u64().unwrap());
            // The bounded native corpus supplies exact quarters and halves.
            let matrix = compute_slope_blend_rotation(VxlSlopeBlend {
                from_slope: input["from_slope"].as_u64().unwrap() as u8,
                to_slope: input["to_slope"].as_u64().unwrap() as u8,
                phase_num: (phase * 4.0) as i32,
                phase_den: 4,
            });
            let actual: [u32; 12] = std::array::from_fn(|i| matrix.col(i % 4)[i / 4].to_bits());
            let expected: [u32; 12] =
                std::array::from_fn(|i| row["matrix_bits"][i].as_u64().unwrap() as u32);
            assert_eq!(actual, expected, "{input}");
        }
    }

    /// Jumpjet Draw_Matrix against the executable
    /// (`tools/spatial_oracle/jumpjet_crash.json`, `draw_matrix`): the
    /// `TiltCrashJumpjet=` arm at four facings, over and under the 0.005 gate
    /// and out to the balloon clamp, with three half-size pairs; and the base
    /// arm under the gate or without the flag. The offsets are native to the
    /// bit; the rotations within 2e-3 of the table's.
    #[test]
    fn jumpjet_tilt_draw_matrix_matches_native() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/jumpjet_crash.json",
        ))
        .unwrap();
        let rows = corpus["draw_matrix"].as_array().unwrap();
        assert_eq!(rows.len(), 86);
        let mut tilted = 0;
        for row in rows {
            let input = &row["input"];
            let name = row["name"].as_str().unwrap();
            let pair = |key: &str| {
                let values = input[key].as_array().unwrap();
                [0, 1].map(|i| values[i].as_f64().unwrap() as f32)
            };
            let (angles, half_sizes) = (pair("angles"), pair("half_sizes"));
            let native: Vec<f32> = row["output"]["matrix"]
                .as_array()
                .unwrap()
                .iter()
                .map(|hex| f32::from_bits(u32::from_str_radix(hex.as_str().unwrap(), 16).unwrap()))
                .collect();
            let step = voxel_facing_step_u16(input["facing"].as_u64().unwrap() as u16);
            let tilt = input["tilt"] == 1 && crate::util::voxel_pose::voxel_tilt_applies(angles);
            assert_eq!(row["output"]["key"] == u32::MAX, tilt, "{name}: the arm");
            let expected = if tilt {
                tilted += 1;
                voxel_jumpjet_tilt_locomotor_matrix(step, angles, half_sizes)
            } else {
                voxel_body_facing(step)
            };
            for r in 0..3 {
                for c in 0..4 {
                    let actual = expected.col(c)[r];
                    let native = native[r * 4 + c];
                    let tolerance = if c == 3 { 1e-5 } else { 2e-3 };
                    assert!(
                        (actual - native).abs() < tolerance,
                        "{name} m[{r}][{c}]: {actual} vs native {native}"
                    );
                }
            }
        }
        assert_eq!(tilted, 34);
    }

    /// Fly Draw_Matrix's crashing arm against the executable
    /// (`tools/spatial_oracle/aircraft_crash.json`, `draw_matrix`): four
    /// facings by six poses, the grounded and uncrashed bodies keying their
    /// ordinary draw. Native reads table trig; within 2e-3 of glam's.
    #[test]
    fn crash_draw_matrix_matches_native_fly_draw_matrix() {
        let oracle: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/aircraft_crash.json",
        ))
        .unwrap();
        let rows = oracle["draw_matrix"].as_array().unwrap();
        assert_eq!(rows.len(), 26);
        let mut crashing = 0;
        for row in rows {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let native: Vec<f32> = row["matrix"]
                .as_array()
                .unwrap()
                .iter()
                .map(|hex| f32::from_bits(u32::from_str_radix(hex.as_str().unwrap(), 16).unwrap()))
                .collect();
            let step = voxel_facing_step_u16(input["facing"].as_u64().unwrap() as u16);
            let angles = input["angles"].as_array().unwrap();
            let tilt = [
                angles[0].as_f64().unwrap() as f32,
                angles[1].as_f64().unwrap() as f32,
            ];
            let crash = row["key"].as_i64() == Some(-1);
            let expected = if crash {
                crashing += 1;
                voxel_crash_locomotor_matrix(step, tilt)
            } else {
                // The ordinary arm: the facing alone (no stock pitch/roll).
                voxel_body_facing(step)
            };
            for r in 0..3 {
                for c in 0..3 {
                    let actual = expected.col(c)[r];
                    let native = native[r * 4 + c];
                    assert!(
                        (actual - native).abs() < 2e-3,
                        "{name} m[{r}][{c}]: {actual} vs native {native}"
                    );
                }
            }
        }
        assert_eq!(crashing, 24);
    }
}
#[cfg(all(test, tests_render_voxel))]
mod aircraft_attitude_tests {
    use super::*;

    #[test]
    fn kratos_aircraft_pitch_rotates_identity_about_y_with_kratos_sign() {
        let zero = fly_aircraft_attitude_matrix(Mat4::IDENTITY, 0.0);
        assert_eq!(zero, Mat4::IDENTITY);

        let mut translated = Mat4::IDENTITY;
        translated.col_mut(3)[0] = 7.0;
        translated.col_mut(3)[1] = 8.0;
        translated.col_mut(3)[2] = 9.0;
        let rotated = fly_aircraft_attitude_matrix(translated, 0.25);
        let sin = 0.24740396_f32;
        let cos = 0.9689124_f32;
        let c0 = rotated.col(0);
        assert!((c0.x - cos).abs() < 1e-4, "+X -> (cos, 0, -sin): {c0:?}");
        assert!(c0.y.abs() < 1e-4, "+X -> (cos, 0, -sin): {c0:?}");
        assert!((c0.z + sin).abs() < 1e-4, "+X -> (cos, 0, -sin): {c0:?}");
        let c1 = rotated.col(1);
        assert_eq!(c1, glam::Vec4::new(0.0, 1.0, 0.0, 0.0));
        let c2 = rotated.col(2);
        assert!((c2.x - sin).abs() < 1e-4, "+Z -> (sin, 0, cos): {c2:?}");
        assert!(c2.y.abs() < 1e-4, "+Z -> (sin, 0, cos): {c2:?}");
        assert!((c2.z - cos).abs() < 1e-4, "+Z -> (sin, 0, cos): {c2:?}");
        assert_eq!(
            rotated.col(3),
            glam::Vec4::new(7.0, 8.0, 9.0, 1.0),
            "rotation leaves the translation column unchanged"
        );
    }

    #[test]
    fn kratos_aircraft_pitch_appends_rotate_y_after_normal_fly_matrix() {
        let base = normal_fly_locomotor_matrix(10, 0.2, 0.1, 0.0);
        let pitched = normal_fly_locomotor_matrix(10, 0.2, 0.1, 0.3);
        let expected = fly_aircraft_attitude_matrix(base, 0.3);
        assert_ne!(base, pitched);
        for column in 0..4 {
            for row in 0..4 {
                assert!((pitched.col(column)[row] - expected.col(column)[row]).abs() < 1e-6);
            }
        }
        let params = VxlRenderParams {
            body_tilt: Some(BodyTilt::FlyNormal {
                pitch: 0.2,
                roll: 0.1,
                aircraft_pitch: 0.3,
            }),
            ..VxlRenderParams::default()
        };
        let draw = voxel_params_draw_rotation(&params, 10);
        let expected_draw = affine::matrix_product(voxel_camera_view(), expected).unwrap();
        for column in 0..4 {
            for row in 0..4 {
                assert!((draw.col(column)[row] - expected_draw.col(column)[row]).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn phobos_barrel_offset_and_recoil_rotate_with_turret_facing() {
        assert_eq!(barrel_lateral_screen_offset(0, 0, 0, None, 1.0), (0.0, 0.0));
        assert_eq!(recoil_screen_offset(0.0, 0, 0, None), (0.0, 0.0));
        let side = barrel_lateral_screen_offset(16, 0, 0, None, 1.0);
        let side_opposite = barrel_lateral_screen_offset(16, 128, 0, None, 1.0);
        assert!(side.0.hypot(side.1) > 1.0);
        assert!(
            (side.0 + side_opposite.0).abs() < 0.01,
            "side={side:?} opposite={side_opposite:?}"
        );
        assert!((side.1 + side_opposite.1).abs() < 0.01);
        let recoil = recoil_screen_offset(8.0, 0, 0, None);
        let recoil_opposite = recoil_screen_offset(8.0, 128, 0, None);
        assert!(recoil.0.hypot(recoil.1) > 1.0);
        assert!((recoil.0 + recoil_opposite.0).abs() < 0.01);
        assert!((recoil.1 + recoil_opposite.1).abs() < 0.01);
        assert_ne!(side, recoil);
    }

    #[test]
    fn phobos_part_recoil_moves_the_turret_and_barrel_along_their_local_axes() {
        let base = Mat4::from_rotation_z(0.5);
        let mut matrices = [base; 3];
        apply_phobos_unit_part_recoil(&mut matrices, 2.0, 3.0, 16);
        assert_eq!(matrices[0], base);
        let turret_shift = matrices[1].w_axis.truncate() - base.w_axis.truncate();
        assert!((turret_shift + base.x_axis.truncate() * 2.0).length() < 0.01);
        let barrel_shift = matrices[2].w_axis.truncate() - base.w_axis.truncate();
        let expected =
            -base.x_axis.truncate() * 5.0 + base.y_axis.truncate() * turret_offset_units(16);
        assert!(
            (barrel_shift - expected).length() < 0.01,
            "barrel shift {barrel_shift:?} expected {expected:?}"
        );
    }

    #[test]
    fn kratos_aircraft_pitch_appends_rotate_y_after_crash_fly_matrix() {
        let base = voxel_crash_locomotor_matrix(10, [0.2, 0.1]);
        let expected = fly_aircraft_attitude_matrix(base, 0.3);
        let unlevel = voxel_crash_rotation(10, [0.2, 0.1], 0.0);
        assert_ne!(base, expected);
        assert_ne!(unlevel, voxel_crash_rotation(10, [0.2, 0.1], 0.3));
        let params = VxlRenderParams {
            body_tilt: Some(BodyTilt::Fly {
                angles: [0.2, 0.1],
                aircraft_pitch: 0.3,
            }),
            ..VxlRenderParams::default()
        };
        let draw = voxel_params_draw_rotation(&params, 10);
        let expected_draw = affine::matrix_product(voxel_camera_view(), expected).unwrap();
        for column in 0..4 {
            for row in 0..4 {
                assert!((draw.col(column)[row] - expected_draw.col(column)[row]).abs() < 1e-5);
            }
        }
    }

    /// Phobos `JumpjetLocomotionClass_Draw_Matrix_JumpjetTilt`
    /// (`Hooks.MatrixOp.cpp:487-517`): the body matrix turns by the `DirStruct`
    /// seven-bit faces, not the raw angles: zero angle is no rotation, and
    /// each face round-trips through `GetRadian<128>()` to the same `RotateX`
    /// or `RotateY` product the hook builds.
    #[test]
    fn phobos_jumpjet_tilt_quantizes_to_dir_struct_faces() {
        assert_eq!(jumpjet_tilt_faces([0.0, 0.0], [0.0, 0.0]), [0, 0]);
        assert_eq!(jumpjet_tilt_faces([1e-4, -1e-4], [0.0, 0.0]), [0, 0]);
        for face in 0..128u8 {
            let angle = dir_struct_radian_128(face);
            assert_eq!(
                jumpjet_tilt_faces([angle, 0.0], [0.0, 0.0])[0],
                face,
                "sideways face {face}"
            );
            assert_eq!(
                jumpjet_tilt_faces([0.0, angle], [0.0, 0.0])[1],
                face,
                "forwards face {face}"
            );
        }
        let angles = [0.05, 0.03];
        let extra = [0.02, 0.05];
        let faces = jumpjet_tilt_faces(angles, extra);
        let expected_sideways =
            dir_struct_value_128(dir_struct_raw_from_radian(angles[0] + extra[0]))
                .wrapping_add(96)
                & 0x7f;
        let expected_forwards =
            dir_struct_value_128(dir_struct_raw_from_radian(angles[1] + extra[1]))
                .wrapping_add(96)
                & 0x7f;
        assert_eq!(faces, [expected_sideways, expected_forwards]);
        assert_ne!(faces[0], 0);
        assert_ne!(faces[1], 0);

        let mut body = voxel_body_facing(12);
        let (sin, cos) = voxel_table_rotation(dir_struct_radian_128(faces[0]));
        body = affine::rotate_x(body, sin, cos);
        let (sin, cos) = voxel_table_rotation(dir_struct_radian_128(faces[1]));
        body = affine::rotate_y(body, sin, cos);
        let expected = affine::matrix_product(voxel_camera_view(), body).unwrap();
        let actual = voxel_jumpjet_phobos_rotation(12, angles, extra);
        for column in 0..4 {
            for row in 0..4 {
                assert!((actual.col(column)[row] - expected.col(column)[row]).abs() < 1e-6);
            }
        }
    }
}
