//! Kratos `AircraftAttitude` runtime (`Ext/TechnoType/AircraftAttitude.cpp`).
//!
//! Hooks: `TechnoClass::AI_Update @ 0x006F9E50` (`OnUpdate`) and
//! `0x006FAF7A`/`0x006FAFFD` (`OnUpdateEnd`). The component only runs on a
//! Voxel Aircraft using the Fly locomotor. Its pitch joins
//! `FlyLocomotionClass::Draw_Matrix @ 0x004CF80D` (also consumed by GetFLH).
//!
//! Not ported (no Kratos key in this task): airport docking pose from
//! `AircraftDockingOffsetData`, airborne Sleep -> ForceMission, and the
//! `_smooth`/`_lockAngle` controls used only by `AircraftDive` (`UnLock`).
//!
//! Safety deviation: `Math::asin(hh / dist)` has no clamp in Kratos and
//! receives NaN when `dist` is zero; this port clamps `hh / dist` to
//! `-1..=1` and uses zero when distance is zero or non-finite.

use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::kratos_aircraft_attitude::KratosAircraftAttitudeData;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::air_movement::{current_fly_height, current_fly_speed, is_high_flying};
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::movement::motion_query;
use crate::util::direction_tables::native_atan2_f32;
use crate::util::fixed_math::ra2_speed_to_leptons_per_frame;
use crate::util::native_affine as affine;
use crate::util::native_x87::{
    MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF32Bits, NativeF64Bits, X87Chop53 as Fpu,
};
use crate::util::retail_trig::AcosTable;
use glam::{Mat4, Vec3};

fn zero_angle_bits() -> NativeF32Bits {
    NativeF32Bits::POSITIVE_ZERO
}

/// Keep the saved wire layout byte- and schema-compatible with the previous
/// raw `f32` fields while the runtime holds exact native bit patterns.
mod native_f32_serde {
    use super::NativeF32Bits;

    pub fn serialize<S>(bits: &NativeF32Bits, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_f32(f32::from_bits(bits.bits()))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<NativeF32Bits, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        <f32 as serde::Deserialize>::deserialize(deserializer)
            .map(|value| NativeF32Bits::from_bits(value.to_bits()))
    }
}

/// Kratos `AircraftAttitude` per-object runtime state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename = "KratosAircraftAttitude")]
pub(crate) struct KratosAircraftAttitude {
    /// `PitchAngle` (Kratos component member), retained as native binary32 bits.
    #[serde(with = "native_f32_serde", default = "zero_angle_bits")]
    pitch: NativeF32Bits,
    /// `_targetAngle`.
    #[serde(with = "native_f32_serde", default = "zero_angle_bits")]
    target: NativeF32Bits,
    /// Retained `_location` snapshot, `[X, Y, Z]` leptons.
    #[serde(default)]
    pub location: [i32; 3],
    /// Interned id index the state was set up for; a type change resets it
    /// like Kratos `ExtChanged -> Setup`.
    #[serde(default)]
    pub type_ref: u32,
}

impl Default for KratosAircraftAttitude {
    fn default() -> Self {
        Self {
            pitch: NativeF32Bits::POSITIVE_ZERO,
            target: NativeF32Bits::POSITIVE_ZERO,
            location: [0; 3],
            type_ref: 0,
        }
    }
}

impl KratosAircraftAttitude {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_radians(pitch: f32, target: f32, location: [i32; 3], type_ref: u32) -> Self {
        Self {
            pitch: NativeF32Bits::from_bits(pitch.to_bits()),
            target: NativeF32Bits::from_bits(target.to_bits()),
            location,
            type_ref,
        }
    }

    pub(crate) fn pitch_radians(&self) -> f32 {
        f32::from_bits(self.pitch.bits())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn target_radians(&self) -> f32 {
        f32::from_bits(self.target.bits())
    }

    pub(crate) fn pitch_bits(&self) -> u32 {
        self.pitch.bits()
    }

    pub(crate) fn target_bits(&self) -> u32 {
        self.target.bits()
    }

    pub(crate) fn is_active(&self) -> bool {
        !self.pitch.is_zero() || !self.target.is_zero()
    }
}

/// `angelStep = Math::atan2(20, 256)` converted to binary32. The value is
/// constant for the process, so compute it once instead of per simulation tick.
fn angel_step() -> NativeF32Bits {
    static STEP: std::sync::OnceLock<NativeF32Bits> = std::sync::OnceLock::new();
    *STEP.get_or_init(|| {
        let value = native_atan2_f32(
            NativeF32Bits::from_bits(20.0f32.to_bits()),
            NativeF32Bits::from_bits(256.0f32.to_bits()),
        );
        Fpu::store_f32(value).unwrap_or(NativeF32Bits::POSITIVE_ZERO)
    })
}

/// `AircraftAttitude::OnUpdate`'s binary32 pitch approach:
/// `if (PitchAngle != target && abs(target - PitchAngle) > angelStep)
///  PitchAngle +=/-= angelStep else PitchAngle = target`.
///
/// Each load, subtraction, comparison, add/sub and store uses the repository's
/// deterministic x87 PC53/chop owner instead of host float rounding.
pub(super) fn smooth_pitch(
    pitch: NativeF32Bits,
    target: NativeF32Bits,
    step: NativeF32Bits,
) -> NativeF32Bits {
    let pitch_x87 = X87::load_f32(pitch);
    let target_x87 = X87::load_f32(target);
    let step_x87 = X87::load_f32(step);
    if X87::compare(pitch_x87, target_x87) != MaskedX87Ordering::Equal {
        let difference = X87::sub(target_x87, pitch_x87);
        let magnitude = if X87::compare(difference, X87::load_i32(0)) == MaskedX87Ordering::Less {
            X87::neg(difference)
        } else {
            difference
        };
        if X87::compare(magnitude, step_x87) == MaskedX87Ordering::Greater {
            let moved = if X87::compare(target_x87, pitch_x87) == MaskedX87Ordering::Greater {
                X87::add(pitch_x87, step_x87)
            } else {
                X87::sub(pitch_x87, step_x87)
            };
            return X87::store_f32_masked_chop(moved);
        }
    }
    target
}

const LEVEL_HEIGHT: i32 = 104;
/// Kratos `FLH.h` `BINARY_ANGLE_MAGIC`.
const BINARY_ANGLE_MAGIC: f64 = -(360.0 / (65535.0 - 1.0)) * (std::f64::consts::PI / 180.0);

pub(crate) fn eligible(entity: &GameEntity, rules: &RuleSet, interner: &StringInterner) -> bool {
    entity.category() == EntityCategory::Aircraft
        && entity.is_voxel()
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object_type| object_type.locomotor == LocomotorKind::Fly)
        && entity.locomotor.as_ref().is_some_and(|loco| {
            loco.active_kind() == LocomotorKind::Fly && loco.fly_runtime().is_some()
        })
}

fn clear_attitude(entities: &mut EntityStore, id: u64) {
    if let Some(entity) = entities.get_mut(id) {
        entity.clear_kratos_aircraft_attitude();
    }
}

/// Kratos `Status.cpp` `IsDeadOrInvisible(TechnoClass*)`: absent object,
/// zero/absent health, cleared ObjectClass Alive flag, crashing, sinking,
/// missing type or limbo.
fn alive(entities: &EntityStore, interner: &StringInterner, rules: &RuleSet, id: u64) -> bool {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return false;
    };
    let Some(health) = entities.health(id) else {
        return false;
    };
    health.is_alive()
        && status.is_object_alive()
        && !entity.crash.is_crashing()
        && !entity.sinking().is_active()
        && !status.in_limbo()
        && interner.object_type(entity.type_ref(), rules).is_some()
}

fn is_cloaked(entity: &GameEntity) -> bool {
    entity
        .cloak()
        .is_some_and(|cloak| matches!(cloak.state(), 1 | 2))
}

/// `DirNormalized(index, 16)`: integer division `-360 / 16` truncates to -22.
pub(crate) fn dir_normalized_16(index: i32) -> u16 {
    let deg = (-22i32).wrapping_mul(index);
    let r = (deg as f64) * std::f64::consts::PI / 180.0;
    ((r / BINARY_ANGLE_MAGIC) as i32 as i16) as u16
}

/// Kratos `DirStruct::GetRadian()` (non-template, `Bits = 16`).
pub(crate) fn dir_raw_radian(raw: u16) -> f64 {
    let max = 65535i32;
    let value = max / 4 - i32::from(raw as i16);
    let two_pi = std::f64::consts::PI * 2.0;
    (-(value as f64)) * -(two_pi / max as f64)
}

pub(crate) fn radians_to_dir16(angle: f32) -> u16 {
    let radians = angle as f64;
    ((radians / BINARY_ANGLE_MAGIC) as i32 as i16) as u16
}

/// Kratos `GetRelativeDir(master, index, false)`; `is_on_turret` is always
/// false for the spawn child call.
pub(crate) fn relative_dir(
    master: &GameEntity,
    master_body_facing: u16,
    index: i32,
    frame: u32,
    rules: &RuleSet,
    interner: &StringInterner,
) -> u16 {
    let target_raw = dir_normalized_16(index);
    if master.category() == EntityCategory::Structure {
        return target_raw;
    }
    let mut source_raw = master_body_facing;
    if master.category() == EntityCategory::Aircraft {
        if let Some(barrel) = master.barrel_facing.as_ref() {
            source_raw = barrel.current(frame);
        }
    } else if interner
        .object_type(master.type_ref(), rules)
        .is_some_and(|object_type| object_type.locomotor == LocomotorKind::Jumpjet)
    {
        if let Some(jj) = master
            .locomotor
            .as_ref()
            .and_then(|loco| loco.jumpjet_runtime())
        {
            source_raw = jj.flight().facing().current(frame);
        }
    }
    let target_rad = dir_raw_radian(target_raw);
    let source_rad = dir_raw_radian(source_raw);
    let angle = (source_rad - target_rad) as f32;
    radians_to_dir16(angle)
}

fn coord2cell(coord: [i32; 3]) -> [i16; 2] {
    [
        crate::util::lepton::lepton_to_cell_packed(coord[0]),
        crate::util::lepton::lepton_to_cell_packed(coord[1]),
    ]
}

fn lround(value: f32) -> i32 {
    (value as f64).round() as i64 as i32
}

/// Kratos `GetFLHAbsoluteCoords(source, flh, dir)` without a turret offset.
pub(crate) fn flh_absolute(source: [i32; 3], flh: [i32; 3], dir: u16) -> [i32; 3] {
    if flh == [0, 0, 0] {
        return source;
    }
    let theta = dir_raw_radian(dir) as f32;
    let (sin, cos) = crate::map::voxel_pose::voxel_table_rotation(theta);
    let rotated = affine::rotate_z(Mat4::IDENTITY, sin, cos);
    let matrix = affine::translate(rotated, [flh[0] as f32, flh[1] as f32, flh[2] as f32]);
    let Some(point) = affine::transform_point(matrix, Vec3::ZERO) else {
        return source;
    };
    let offset = [point.x, -(point.y), point.z];
    [
        source[0].wrapping_add(lround(offset[0])),
        source[1].wrapping_add(lround(offset[1])),
        source[2].wrapping_add(lround(offset[2])),
    ]
}

fn cell_with_bridge_z(cells: &NativeCellQuery<'_>, identity: NativeCellIdentity) -> i32 {
    let ground = crate::sim::cell_rect::native_cell_ref(cells, identity)
        .get_coords()
        .z;
    if cells.flags(identity) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {
        crate::sim::movement::ground_pose::deck_surface_z(cells, identity, ground)
    } else {
        ground
    }
}

struct HeadContext {
    dead_or_cloaked: bool,
    in_air: bool,
    taking_off: bool,
    landing: bool,
    has_move_order: bool,
    height: i32,
    flight_level: i32,
    current_speed: NativeF64Bits,
    location: [i32; 3],
}

#[allow(clippy::too_many_arguments)]
fn update_head_to_coord(
    pitch: &mut NativeF32Bits,
    target: &mut NativeF32Bits,
    head_to: [i32; 3],
    ctx: &HeadContext,
    terrain: Option<&ResolvedTerrainGrid>,
) {
    if ctx.dead_or_cloaked || !ctx.in_air {
        *pitch = NativeF32Bits::POSITIVE_ZERO;
        return;
    }
    if head_to == [0, 0, 0] {
        return;
    }
    if ctx.taking_off || ctx.landing || !ctx.has_move_order {
        *pitch = NativeF32Bits::POSITIVE_ZERO;
        return;
    }
    let Some(grid) = terrain else {
        return;
    };
    let cells = NativeCellQuery::canonical(grid);
    let p_cell = cells.find_world(ctx.location[0], ctx.location[1]);
    let mut height = ctx.height;
    if let Some(index) = p_cell {
        let identity = NativeCellIdentity::Real(index);
        if cells.flags(identity) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {
            let cell_z = crate::sim::cell_rect::native_cell_ref(&cells, identity)
                .get_coords()
                .z;
            height = height.wrapping_sub(cell_z);
        }
    }
    let z = height.wrapping_sub(ctx.flight_level);
    if z.wrapping_abs() <= LEVEL_HEIGHT {
        let p_next = cells.find_world(head_to[0], head_to[1]);
        if let (Some(current), Some(next)) = (p_cell, p_next) {
            if next != current {
                let z1 = cell_with_bridge_z(&cells, NativeCellIdentity::Real(current));
                let z2 = cell_with_bridge_z(&cells, NativeCellIdentity::Real(next));
                let z_cell = z1.wrapping_sub(z2).wrapping_abs();
                let bridge_flags = cells.flags(NativeCellIdentity::Real(current))
                    | cells.flags(NativeCellIdentity::Real(next));
                if z_cell == 0
                    || z_cell <= LEVEL_HEIGHT
                    || bridge_flags
                        & (crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                            | crate::map::bridge_facts::BRIDGE_FLAG_DESTROYED_OR_RAMP)
                        != 0
                {
                    *target = NativeF32Bits::POSITIVE_ZERO;
                    return;
                }
            }
        }
    }

    let delta_z = ctx.location[2].wrapping_sub(head_to[2]);
    let hh = delta_z.wrapping_abs();
    if z == 0 && hh < 20 {
        *target = NativeF32Bits::POSITIVE_ZERO;
        return;
    }
    // CoordStruct::DistanceFrom squares the wrapped integer deltas in x87,
    // adds in X, Y, Z order, then takes the square root.
    let dx = X87::load_i32(ctx.location[0].wrapping_sub(head_to[0]));
    let dy = X87::load_i32(ctx.location[1].wrapping_sub(head_to[1]));
    let dz = X87::load_i32(delta_z);
    let squared = X87::add(
        X87::add(X87::mul(dx, dx), X87::mul(dy, dy)),
        X87::mul(dz, dz),
    );
    let mut dist = f64::from_bits(X87::store_f64_masked_chop(squared).bits()).sqrt();
    if !dist.is_finite() {
        dist = f64::from_bits(ctx.current_speed.bits());
    }
    // Safety deviation: Kratos has no clamp and divides by zero when dist is 0.
    let ratio = if dist != 0.0 && dist.is_finite() {
        let dist_x87 = X87::load_f64(NativeF64Bits::from_bits(dist.to_bits()));
        let raw = X87::div(X87::load_i32(hh), dist_x87);
        let neg_one = X87::load_i32(-1);
        let one = X87::load_i32(1);
        let clamped = if X87::compare(raw, neg_one) == MaskedX87Ordering::Less {
            neg_one
        } else if X87::compare(raw, one) == MaskedX87Ordering::Greater {
            one
        } else {
            raw
        };
        X87::store_f64_masked_chop(clamped)
    } else {
        NativeF64Bits::POSITIVE_ZERO
    };
    let Ok(argument) = Fpu::load_f64(ratio) else {
        return;
    };
    let angle = AcosTable::retail().asin_lookup(argument).1;
    let Ok(angle_f32) = Fpu::store_f32(angle) else {
        return;
    };
    if delta_z > 0 || z > 0 {
        *target = angle_f32;
    } else if delta_z < 0 || z < 0 {
        *target = NativeF32Bits::from_bits(angle_f32.bits() ^ 0x8000_0000);
    }
}

/// Kratos `AircraftAttitude::OnUpdate` (hook `TechnoClass::AI_Update @ 0x6F9E50`).
pub(crate) fn on_update(
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    frame: u32,
    id: u64,
) {
    if !rules.kratos() {
        clear_attitude(entities, id);
        return;
    }
    if !entities
        .get(id)
        .is_some_and(|entity| eligible(entity, rules, interner))
    {
        clear_attitude(entities, id);
        return;
    }
    let Some((entity, status)) = entities.get_with_status(id) else {
        return;
    };
    let type_ref = entity.type_ref();
    let Some(object) = interner.object_type(type_ref, rules) else {
        clear_attitude(entities, id);
        return;
    };
    let data: KratosAircraftAttitudeData = *object.kratos_aircraft_attitude();
    let carryall = object.carryall;
    let type_speed = ra2_speed_to_leptons_per_frame(object.speed);
    let location_coord = position_world_coord(&entity.position);
    let location = [location_coord.x, location_coord.y, location_coord.z];
    let body = entities.body_facing_current(id, frame).unwrap_or(0);
    let secondary = entity
        .barrel_facing
        .as_ref()
        .map(|facing| facing.current(frame))
        .unwrap_or(body);
    let height = current_fly_height(entity, status.on_bridge(), terrain);
    let in_air = is_high_flying(entity, status, terrain, Some((rules, interner)));
    let dead = !alive(entities, interner, rules, id);
    let cloaked = is_cloaked(entity);
    let Some(fly) = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.fly_runtime())
    else {
        clear_attitude(entities, id);
        return;
    };
    let dest = motion_query::destination(entity).unwrap_or(crate::sim::components::DriveCoord {
        x: 0,
        y: 0,
        z: 0,
    });
    let moving_order = fly.moving();
    let taking_off = fly.taking_off();
    let landing = fly.landing();
    let flight_level = fly.flight_level();
    let current_speed = fly.current_speed();
    let apparent_speed = current_fly_speed(type_speed, current_speed);
    let is_moving = motion_query::is_moving(entity) == Some(true);

    let mut att = entities
        .get(id)
        .and_then(|entity| entity.kratos_aircraft_attitude())
        .copied()
        .unwrap_or(KratosAircraftAttitude {
            pitch: NativeF32Bits::POSITIVE_ZERO,
            target: NativeF32Bits::POSITIVE_ZERO,
            location,
            type_ref: type_ref.index(),
        });
    if att.type_ref != type_ref.index() {
        att.pitch = NativeF32Bits::POSITIVE_ZERO;
        att.target = NativeF32Bits::POSITIVE_ZERO;
        att.location = location;
        att.type_ref = type_ref.index();
    }

    if !dead {
        if carryall {
            att.pitch = NativeF32Bits::POSITIVE_ZERO;
        } else {
            att.pitch = smooth_pitch(att.pitch, att.target, angel_step());
        }
        att.location = location;
        if data.auto_pitch_enabled() {
            let dest_empty = dest.x == 0 && dest.y == 0 && dest.z == 0;
            if dest_empty {
                att.pitch = NativeF32Bits::POSITIVE_ZERO;
            } else {
                let mut dest_pos = [dest.x, dest.y, dest.z];
                if coord2cell(dest_pos) != coord2cell(location) {
                    let forward = if is_moving { 256 } else { 0 };
                    dest_pos = flh_absolute(location, [forward, 0, 0], secondary);
                }
                let mut state = 0i32;
                if let Some(grid) = terrain {
                    let cells = NativeCellQuery::canonical(grid);
                    if let Some(cell) = cells.find_world(dest_pos[0], dest_pos[1]) {
                        let identity = NativeCellIdentity::Real(cell);
                        dest_pos[2] =
                            cell_with_bridge_z(&cells, identity).wrapping_add(flight_level);
                        if dest_pos[2] > location[2] {
                            state = 1;
                        } else if dest_pos[2] < location[2] {
                            state = -1;
                        }
                    }
                }
                let mut next_pos = flh_absolute(location, [apparent_speed, 0, 0], secondary);
                match state {
                    1 => next_pos[2] = next_pos[2].wrapping_add(20),
                    -1 => next_pos[2] = next_pos[2].wrapping_sub(20),
                    _ => {}
                }
                let ctx = HeadContext {
                    dead_or_cloaked: dead || cloaked,
                    in_air,
                    taking_off,
                    landing,
                    has_move_order: moving_order,
                    height,
                    flight_level,
                    current_speed,
                    location,
                };
                update_head_to_coord(&mut att.pitch, &mut att.target, next_pos, &ctx, terrain);
            }
        }
    }

    if let Some(entity) = entities.get_mut(id) {
        if att.is_active() {
            entity.set_kratos_aircraft_attitude(att);
        } else {
            entity.clear_kratos_aircraft_attitude();
        }
    }
}

/// Kratos `AircraftAttitude::OnUpdateEnd` (hooks `0x6FAF7A`/`0x6FAFFD`).
pub(crate) fn on_update_end(
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    frame: u32,
    id: u64,
) {
    if !rules.kratos() || !alive(entities, interner, rules, id) {
        return;
    }
    let Some(owner_id) = entities.get(id).and_then(|entity| {
        (eligible(entity, rules, interner))
            .then(|| entity.seldom.spawn_owner_id.owner())
            .flatten()
    }) else {
        return;
    };
    if !alive(entities, interner, rules, owner_id) {
        return;
    }
    let Some(type_ref) = entities.get(id).map(|entity| entity.type_ref()) else {
        return;
    };
    let Some(object) = interner.object_type(type_ref, rules) else {
        return;
    };
    let attitude: KratosAircraftAttitudeData = *object.kratos_aircraft_attitude();
    let Some(fly) = entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref())
        .and_then(|loco| loco.fly_runtime())
    else {
        return;
    };
    let landing = fly.landing();
    let has_move_order = fly.moving();
    let in_air = {
        let Some((entity, status)) = entities.get_with_status(id) else {
            return;
        };
        is_high_flying(entity, status, terrain, Some((rules, interner)))
    };
    let mission = entities.current_mission(id);
    let Some((owner, _owner_status)) = entities.get_with_status(owner_id) else {
        return;
    };
    let owner_object = interner.object_type(owner.type_ref(), rules);
    let radial = owner_object
        .map(|object| object.radial_fire_segments)
        .unwrap_or(0);
    let owner_body = entities.body_facing_current(owner_id, frame).unwrap_or(0);
    let relative = if landing {
        relative_dir(
            owner,
            owner_body,
            attitude.spawn_land_dir,
            frame,
            rules,
            interner,
        )
    } else if has_move_order
        && !in_air
        && radial <= 1
        && matches!(mission, Some(MissionType::Guard | MissionType::AreaGuard))
    {
        relative_dir(
            owner,
            owner_body,
            attitude.spawn_takeoff_dir,
            frame,
            rules,
            interner,
        )
    } else {
        return;
    };
    let Some((entity, body_facing)) = entities.get_mut_with_body_facing(id) else {
        return;
    };
    entity.ensure_fly_secondary_facing(*body_facing);
    if landing {
        body_facing.set(relative, frame);
        if let Some(secondary) = entity.barrel_facing.as_mut() {
            secondary.set(relative, frame);
        }
    } else {
        body_facing.snap(relative, frame);
        if let Some(secondary) = entity.barrel_facing.as_mut() {
            secondary.snap(relative, frame);
        }
    }
}
