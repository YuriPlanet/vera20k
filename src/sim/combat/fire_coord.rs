//! The fire coordinate: where a shot leaves its firer.
//!
//! gamemd-derived. `TechnoClass::Fire_At @ 0x006FDD50` resolves one coordinate
//! through the virtual `GetFLH` and hands the same local to the bullet launch,
//! the weapon `Report=` (`0x006FF38F`) and the muzzle animation
//! (`0x006FF3C2`). This module is that one owner for VERA: the projectile
//! origin, the muzzle `AnimClass` and the report sound position all read it.
//! The app used to recompute a second coordinate in `f32`.
//! Buildings use GetFLH's identity-matrix arm and one absolute facing turn;
//! locomotor-backed sources retain their distinct basis and relative turn.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, util/, sim/combat, sim/movement.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::art_data::ArtEntry;
use crate::rules::flh::Flh;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::capture_manager::outermost_transporter;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_targeting::AttackerSnapshot;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(all(test, tests_sim_combat_d_z))]
use crate::sim::world::Simulation;
use crate::sim::world::effective_shared_cell_dummy;
use crate::util::direction_tables::{facing16_between, round_facing16_to_8, step32_from_facing16};
use crate::util::lepton::LEPTONS_PER_LEVEL;
use crate::util::pixel_conversion::PixelConversionBounds;

/// One shot's fire coordinate and the facts derived with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FireCoordinate {
    /// World leptons: the muzzle.
    pub coord: ProjectileCoord,
    /// The firer's own world Z, before any fire offset.
    pub source_z: i32,
    /// The facing the shot leaves along: the turret's when the firer has one,
    /// the body's otherwise; a building's is its fire facing
    /// ([`building_fire_facings`]). Selects the 8-way muzzle animation.
    pub aim_facing16: u16,
    /// `coord.y` minus the Y of the object coordinate (`vtable+0xAC`) the
    /// offset was added to. Every arm, the base `GetFLH` included
    /// (`CALL [vtable+0xAC]` at its tail), adds its offset to that coordinate,
    /// so this is the difference `Fire_At` takes for a building's `ZAdjust`
    /// whichever arm produced the shot.
    pub offset_y: i32,
}

/// The target virtual shared by SpawnLaser6FD210 and CreateElectricBolt6FD460.
/// Object+A4 is GetCoords; Building4500A0 adds TargetCoordOffset to its
/// foundation centre. Cell+58 keeps its separate structural-bridge query.
pub(crate) fn effect_target_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    target: ProjectileTarget,
) -> Option<ProjectileCoord> {
    match target {
        ProjectileTarget::Entity(id) => {
            let target = entities.get(id)?;
            let point = crate::sim::movement::ground_pose::object_target_coords(
                target,
                terrain,
                interner.object_type(target.type_ref(), rules),
            );
            Some(ProjectileCoord::new(point.x, point.y, point.z))
        }
        // Terrain+A4 (41BDD0) delegates to its retained Object+48 (5F65A0).
        ProjectileTarget::Terrain(id) => terrain_objects
            .objects()
            .get(&id)
            .map(crate::sim::terrain_object::TerrainObjectState::world_coord),
        ProjectileTarget::Cell { rx, ry } => {
            Some(crate::sim::projectile::cell_target_coord(terrain, rx, ry))
        }
        ProjectileTarget::DummyCell => Some(crate::sim::projectile::dummy_cell_target_coord(
            &effective_shared_cell_dummy(terrain, shared_cell_dummy),
        )),
        // Native dereferences a null target. Keep an unresolved caller inert;
        // no stock beam creation call supplies a null Abstract pointer.
        ProjectileTarget::None => None,
    }
}

/// Native policies sharing the effect source/anchor projection. RadBeam's
/// raw-Y test and unclamped delta6FD696 differ from laser/bolt6FD210/6FD460.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectDepthProjection {
    ClampedBuilding,
    ChangedY,
}

/// The laser's NullCoord arm and every bolt constructor subtract the projected
/// Building+AC origin from their source and clamp positive deltas to zero
/// (6FD210/6FD460). Explicit-source lasers bypass this calculation.
/// Each projection stays with the existing native world-to-screen owner.
pub(crate) fn effect_z_adjust(
    terrain: Option<&ResolvedTerrainGrid>,
    source: &GameEntity,
    from: ProjectileCoord,
    projection: EffectDepthProjection,
) -> i32 {
    if projection == EffectDepthProjection::ClampedBuilding
        && source.category() != EntityCategory::Structure
    {
        return 0;
    }
    let location = crate::sim::movement::ground_pose::object_location(source, terrain);
    let base = if source.category() == EntityCategory::Structure {
        crate::sim::movement::ground_pose::building_render_order_parts(location, false, false).0
    } else {
        location
    };
    if projection == EffectDepthProjection::ChangedY && from.y == base.y {
        return 0;
    }
    let project_y = |x, y, z| crate::util::lepton::absolute_leptons_to_screen(x, y, z).1 as i32;
    let delta = project_y(from.x, from.y, from.z).wrapping_sub(project_y(base.x, base.y, base.z));
    match projection {
        EffectDepthProjection::ClampedBuilding => delta.min(0),
        EffectDepthProjection::ChangedY => delta,
    }
}

/// The firer facts the fire coordinate reads.
#[derive(Debug, Clone)]
pub(crate) struct FireSource {
    pub stable_id: u64,
    pub category: EntityCategory,
    pub rx: u16,
    pub ry: u16,
    pub sub_x: crate::util::fixed_math::SimFixed,
    pub sub_y: crate::util::fixed_math::SimFixed,
    /// Height level and exact Z, used only when the entity is no longer stored.
    pub level: u8,
    pub exact_z_leptons: Option<i32>,
    /// Body heading (`+0x388`). Infantry's native fire-facing virtual +2A8
    /// (004E0150) reads it; consumers quantize when required.
    pub hull_facing: crate::sim::movement::FacingClass,
    pub barrel_facing: Option<crate::sim::movement::FacingClass>,
    pub veterancy: u16,
    /// The firing occupant's port, when an occupied building fires.
    pub garrison_fire_index: Option<i32>,
    /// TarCom (`+0x2B4`) as the shot reads it; a building's fire facings aim
    /// at it.
    pub tar_com: Option<TargetKind>,
}

impl FireSource {
    /// The fire facts of a stored object, read as the attacker snapshot
    /// reads them (`combat::build_attacker_snapshot`).
    pub(crate) fn of_entity(entity: &crate::sim::game_entity::GameEntity) -> Self {
        Self {
            stable_id: entity.stable_id(),
            category: entity.category(),
            rx: entity.position.rx(),
            ry: entity.position.ry(),
            sub_x: entity.position.sub_x(),
            sub_y: entity.position.sub_y(),
            level: entity.position.z(),
            exact_z_leptons: entity.position.exact_z_leptons(),
            hull_facing: entity.body_facing,
            barrel_facing: entity.barrel_facing,
            veterancy: entity.veterancy.rank(),
            garrison_fire_index: None,
            tar_com: entity.attack_target.target(),
        }
    }

    /// `entity`'s class and weapon state at `origin`'s live position. NPatch
    /// (#2974) uses this for a garrisoned psychic whose own stored position
    /// froze at boarding: the port still resolves through the infantry arm,
    /// but from the outermost hull.
    pub(crate) fn of_entity_at(
        entity: &crate::sim::game_entity::GameEntity,
        origin: &crate::sim::game_entity::GameEntity,
    ) -> Self {
        let mut source = Self::of_entity(entity);
        source.rx = origin.position.rx();
        source.ry = origin.position.ry();
        source.sub_x = origin.position.sub_x();
        source.sub_y = origin.position.sub_y();
        source.level = origin.position.z();
        source.exact_z_leptons = origin.position.exact_z_leptons();
        source
    }
}

impl From<&AttackerSnapshot> for FireSource {
    fn from(snap: &AttackerSnapshot) -> Self {
        Self {
            stable_id: snap.stable_id,
            category: snap.category,
            rx: snap.pos_rx,
            ry: snap.pos_ry,
            sub_x: snap.sub_x,
            sub_y: snap.sub_y,
            level: snap.pos_z,
            exact_z_leptons: snap.pos_exact_z_leptons,
            hull_facing: snap.hull_facing,
            barrel_facing: snap.barrel_facing,
            veterancy: snap.veterancy,
            garrison_fire_index: snap.garrison.as_ref().map(|garrison| garrison.fire_index),
            // A building's FireAt runs inside the visit whose TarCom its shot
            // carries (`world_fire::fireat_tarcom`).
            tar_com: snap.building_shot.map(|shot| shot.target()),
        }
    }
}

/// The turret pivot, virtual +300 with a weapon index. Foot's selected
/// Attack line (`0x004DC0C6`) and the Unit target laser (`0x006FF983`) read it
/// with index 0.
///
/// InfantryClass's override (`0x00521D30`) is GetFLH(index) with a zero base
/// ([`fire_coordinate`]): an infantryman's line starts at its gun.
///
/// The TechnoClass body (`0x006F3D60`, Unit and Aircraft) ignores the index:
/// before any weapon FLH, native translates the locomotor basis by ART
/// `TurretOffset`, rotates the basis about the turret, then transforms the
/// zero vector; that final rotation cannot move the pivot. Reuse the existing
/// GetFLH transform with zero FLH instead of creating another
/// facing/truncation implementation. A source without a locomotor starts
/// from the identity, so its offset is along world X. The result adds to the
/// same virtual +AC base as GetFLH. Executed source/ART controls:
/// tools/procedural_drawing_oracle/action_lines. Drive/Ship/Hover use the
/// same physical-model and locomotor matrix inputs as GetFLH (the
/// locomotor's vt+0x24 at `0x006F3DB7`), including the translation of a
/// rocking hull.
///
/// BuildingClass's override (`0x00453A70`), which an EMP cannon's Missile
/// mission launches from (`0x0043EC12`, `0x0044D1F9`), returns before that
/// body for an occupied building or a `PrimaryFirePixelOffset=` type (the
/// object coordinate, vt+0xAC, plus the port's or offset's
/// IsometricPixelToWorld at its Z, `0x00453A9D..0x00453AE7`) and for a
/// `BarrelAnimIsVoxel=` type (GetTurretDrawPosition, [`barrel_voxel_coordinate`]);
/// otherwise a `TurretAnimIsVoxel=` type adds the pixel offset of its
/// `TurretAnimX=`/`TurretAnimY=` to the body's result (`0x00453A12..
/// 0x00453A4C` in shape). [`FireSource::of_entity`] has no firing port, so an
/// occupied building takes the unoccupied arms here (no EMP cannon is
/// occupiable in any retail type).
pub fn turret_pivot_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    entity: &GameEntity,
    weapon_index: i32,
) -> Option<ProjectileCoord> {
    let obj = interner.object_type(entity.type_ref(), rules)?;
    let source = FireSource::of_entity(entity);
    if entity.category() == EntityCategory::Infantry {
        return Some(
            fire_coordinate(
                entities,
                interner,
                terrain_objects,
                terrain,
                binary_frame,
                rules,
                &source,
                obj,
                weapon_index,
                entity.seldom.weapon_burst.index() as u8,
                Flh::default(),
            )
            .coord,
        );
    }
    let base = fire_coordinate_base(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &source,
        obj,
    );
    let building = entity.category() == EntityCategory::Structure;
    if building {
        if let Some((px, py)) = building_pixel_offset(base.art, &source) {
            let (dx, dy) = PixelConversionBounds::isometric_pixel_to_leptons(px, py);
            return Some(ProjectileCoord::new(
                base.x.wrapping_add(dx),
                base.y.wrapping_add(dy),
                base.z,
            ));
        }
        if obj.barrel_anim_is_voxel {
            return barrel_voxel_coordinate(entities, binary_frame, &source, obj, &base)
                .map(|fire| fire.coord);
        }
    }
    let (voxel_x, voxel_y) = if building && obj.turret_anim_is_voxel {
        PixelConversionBounds::isometric_pixel_to_leptons(obj.turret_anim_x, obj.turret_anim_y)
    } else {
        (0, 0)
    };
    let offset = base.art.map_or(0, |art| art.turret_offset);
    let delta = if entity.locomotor.is_some() {
        // Authored TurretOffset is not clamped by the ART reader; ftol keeps
        // the low dword of an out-of-range coordinate, as native does.
        crate::util::flh_transform::native_flh_world_delta(
            0,
            0,
            0,
            offset,
            base.facings,
            0,
            base.locomotor_basis,
        )?
    } else {
        (offset, 0, 0)
    };
    Some(ProjectileCoord::new(
        base.x.wrapping_add(delta.0).wrapping_add(voxel_x),
        base.y.wrapping_add(delta.1).wrapping_add(voxel_y),
        base.z.wrapping_add(delta.2),
    ))
}

/// Resolve the fire coordinate of `snap` firing the selected native weapon index.
///
/// Non-buildings: `TechnoClass::GetFLH @ 0x006F3AD0`, the type's `FLH` rotated
/// by the aim facing about the turret offset. Its base argument
/// (`base_coords`) adds to the FLH's forward, lateral and height before the
/// burst mirror and the rotation (`0x006F3B37..0x006F3B58`). Fire_At
/// (`0x006FE24B..0x006FE260`), the aircraft approach and the Prism support
/// pass zero; the spawn launch passes `SecondSpawnOffset=`. The Building
/// (`0x00453840`) and Infantry (`0x00523250`) overrides call it with zero
/// whatever they received, so a building's or an infantryman's `base_coords`
/// is dropped.
///
/// Buildings: the `BuildingClass` override `0x00453840`.
/// - Occupied (`CanBeOccupied` type byte `+0x157B`, the virtual query at
///   vtable `+0x408` returning an occupant count above zero): the building
///   coordinate plus
///   `TacticalClass::IsometricPixelToWorld @ 0x006D2070` of `MuzzleFlashN` for
///   the firing port (`this+0x69C`); Z is the building's.
/// - A `PrimaryFirePixelOffset` (`+0xE44`): the same pixel conversion added to
///   the building coordinate, or added to base GetFLH when
///   `PrimaryFireDualOffset=` is set.
/// - A `BarrelAnimIsVoxel=` (`+0x16C6`) type: the whole coordinate is
///   `GetTurretDrawPosition @ 0x00453BF0`'s voxel-barrel projection
///   ([`barrel_voxel_coordinate`], the chain in
///   [`crate::util::flh_transform::native_building_barrel_world_delta`]);
///   base `GetFLH` never runs, so no weapon FLH joins the result and the
///   tail's own `TurretAnimX`/`TurretAnimY` add (`0x00453D08..0x00453D44`)
///   is the only pixel term.
/// - Otherwise the base `GetFLH`, plus, for a `TurretAnimIsVoxel=` (`+0x16C5`)
///   type, `IsometricPixelToWorld` of its signed `TurretAnimX=`/`TurretAnimY=`
///   (`+0x11E0`/`+0x11E4`) on X and Y (`0x00453A12..0x00453A4C`). Stock GTGCAN
///   (3,28) and YAGGUN (0,15) take it; their projectile, muzzle animation and
///   positioned report sound use the resulting fire coordinate.
///
/// RESIDUALS on the `BarrelAnimIsVoxel` arm, which no retail type arms, so
/// each reaches modded types only:
/// - Nothing initializes the type's `+0x1728` chain scale or its
///   `VoxelBarrelOffsetTo*` triples: the constructor `0x0045DD90` skips
///   `+0x1718..+0x175F`, `FindOrAllocate @ 0x004653C0` does not zero the
///   heap block, and no instruction stores the scale. Native fires with
///   that block's stale content as the scale and as any pivot no rules
///   layer sets (`Read3Int`'s self-default); VERA uses 0.0 and `(0,0,0)`,
///   a never-used page's content. The difference moves the projectile's
///   start coordinate (simulation state), its muzzle animation and report
///   sound.
/// - `VoxelBarrelOffsetToBarrelEnd=` (`+0x1754`, read at `0x00464712`) and
///   the weapon `Burst` that signs it (`0x00453C02..0x00453C67`) feed only
///   the point VERA's zero scale multiplies away (see the projection fn),
///   so VERA reads neither; a nonzero stale scale lets them move the native
///   shot.
/// - `VoxelBarrelFile=` (`+0x1714`, read at `0x0046467E`) names the barrel
///   model; nothing on this fire path consumes it — only the unported voxel
///   loader (`0x0045FCAF`) would — so VERA does not read the key at all.
/// - `BuildingClass`'s two-argument `GetFLH` variant `0x00453A70` (vtable
///   `+0x300`, whose barrel arm calls `0x00453BF0` with the raw
///   `CurrentBurstIndex`) has no port; neither caller reaches a building.
///
/// `+0x1764` is native-established PrimaryFireDualOffset; all callers share
/// the corrected primary-pixel/selected-FLH path. The beam arms
/// (`0x006FF4CC`/`0x006FD210`, [`super::laser`], and `electric_bolt`) call
/// this same coordinate owner.
///
/// Executed stock and asymmetric slot/burst controls:
/// building_prism.json::laser_flh; the voxel-turret arm and its precedence
/// controls, plus the `BarrelAnimIsVoxel` rows: building_voxel_flh.json.
///
/// A building's base GetFLH is TechnoClass::GetFLH's arm without a locomotor
/// (`0x006F3C1A`): identity, world-X TurretOffset, then one turn by vt+0x2A8
/// ([`building_fire_facings`]) less a quarter. The authored body heading does
/// not supply a second matrix rotation.
pub(crate) fn fire_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    snap: &FireSource,
    obj: &ObjectType,
    weapon_index: i32,
    burst_index: u8,
    base_coords: Flh,
) -> FireCoordinate {
    if snap.category == EntityCategory::Infantry
        && let Some(fire) = open_topped_port_coordinate(
            entities,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            snap,
        )
    {
        return fire;
    }
    let base_coords = if matches!(
        snap.category,
        EntityCategory::Structure | EntityCategory::Infantry
    ) {
        Flh::default()
    } else {
        base_coords
    };
    let base = fire_coordinate_base(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        snap,
        obj,
    );
    let (source_x, source_y, source_z) = (base.x, base.y, base.z);
    let aim_facing16 = base.fire_facing;
    let art = base.art;

    // GetFLH6F3B28 reads virtual GetWeapon's complete record, including an
    // installed upgrade's normal FLH (Building4526F0), at this query point.
    let flh = if weapon_index < 0 {
        obj.alternate_fire_flh((-i64::from(weapon_index) - 1) as usize)
    } else {
        let record = if let Some(entity) = entities.get(snap.stable_id) {
            super::combat_weapon::get_weapon_record(
                entity,
                obj,
                weapon_index,
                entities,
                rules,
                interner,
            )
        } else {
            super::combat_weapon::weapon_for_index(obj, snap.veterancy, weapon_index)
        };
        record.map_or_else(Flh::default, |record| record.flh)
    };
    let flh = Flh {
        forward: flh.forward.wrapping_add(base_coords.forward),
        lateral: flh.lateral.wrapping_add(base_coords.lateral),
        height: flh.height.wrapping_add(base_coords.height),
    };
    let flh_delta = flh_world_delta(
        art.map_or(0, |art| art.turret_offset),
        flh,
        base.facings,
        burst_index,
        base.locomotor_basis,
    )
    .unwrap_or((0, 0, 0));
    if snap.category == EntityCategory::Structure
        && let Some((px, py)) = building_pixel_offset(art, snap)
    {
        let (dx, dy) = PixelConversionBounds::isometric_pixel_to_leptons(px, py);
        // Building4538ED..45395A: PrimaryFireDualOffset+1764 adds the
        // unmirrored PRIMARY pixel offset to base TechnoGetFLH for the
        // requested weapon. Only FLH lateral is mirrored by burst parity.
        // An occupied MuzzleFlash port takes the earlier return instead.
        let flh = if snap.garrison_fire_index.is_none()
            && art.is_some_and(|art| art.primary_fire_dual_offset)
        {
            flh_delta
        } else {
            (0, 0, 0)
        };
        return FireCoordinate {
            coord: ProjectileCoord::new(
                source_x.wrapping_add(flh.0).wrapping_add(dx),
                source_y.wrapping_add(flh.1).wrapping_add(dy),
                source_z.wrapping_add(flh.2),
            ),
            source_z,
            aim_facing16,
            offset_y: flh.1.wrapping_add(dy),
        };
    }

    // Building4539A1..4539DE: `BarrelAnimIsVoxel=` (`+0x16C6`) replaces the
    // whole coordinate with GetTurretDrawPosition 0x453BF0 and returns before
    // the voxel-turret term; base GetFLH never runs on this path. Native
    // reaches it only for an unoccupied building with `PrimaryFirePixelOffset=`
    // unset, which is exactly `building_pixel_offset` answering None (an
    // occupied building keeps its muzzle-port arm above). The checked stock
    // Battle layers leave the flag unset.
    if snap.category == EntityCategory::Structure
        && building_pixel_offset(art, snap).is_none()
        && obj.barrel_anim_is_voxel
        && let Some(fire) = barrel_voxel_coordinate(entities, binary_frame, snap, obj, &base)
    {
        return fire;
    }

    // Building453A12..453A4C: `TurretAnimIsVoxel=` (`+0x16C5`) adds
    // `IsometricPixelToWorld` of the type's signed `+0x11E0`/`+0x11E4` to the
    // base `GetFLH` coordinate. The conversion is world-axis, after GetFLH's
    // own rotation. Occupied buildings with ART and primary-pixel types
    // return above, and an armed `BarrelAnimIsVoxel` type returned before
    // this block. Without ART, an occupied building retains its zero-port
    // fallback and must not enter this arm either.
    let (voxel_x, voxel_y) = if snap.category == EntityCategory::Structure
        && snap.garrison_fire_index.is_none()
        && obj.turret_anim_is_voxel
    {
        PixelConversionBounds::isometric_pixel_to_leptons(obj.turret_anim_x, obj.turret_anim_y)
    } else {
        (0, 0)
    };

    FireCoordinate {
        coord: ProjectileCoord::new(
            (source_x + flh_delta.0).wrapping_add(voxel_x),
            (source_y + flh_delta.1).wrapping_add(voxel_y),
            source_z + flh_delta.2,
        ),
        source_z,
        aim_facing16,
        offset_y: flh_delta.1.wrapping_add(voxel_y),
    }
}

/// What every GetFLH arm starts from: the object coordinate (`vtable+0xAC`),
/// the facings its transform reads, FireAt's fire facing and the object's art.
struct FireBase<'r> {
    x: i32,
    y: i32,
    z: i32,
    facings: crate::util::flh_transform::FlhFacings,
    locomotor_basis: crate::util::flh_transform::FlhBasis,
    /// The aim facing, or a building's vt+0x308 ([`building_fire_facings`]).
    fire_facing: u16,
    art: Option<&'r ArtEntry>,
}

/// Installed Fly Draw_Matrix4CF610 at the GetFLH6F3B9B call frame. Height
/// comes from the live canonical Cell query, independent of display bands,
/// voxel assets and camera projection. A null native cache key omits no tilt.
fn fly_locomotor_basis(
    terrain: Option<&ResolvedTerrainGrid>,
    entity: &GameEntity,
    obj: &ObjectType,
    secondary: &crate::sim::movement::FacingClass,
    frame: u32,
) -> glam::Mat4 {
    use crate::map::voxel_pose::{
        crash_fly_locomotor_matrix, normal_fly_locomotor_matrix, voxel_body_facing,
    };
    use crate::sim::movement::facing_class::RotationDirection;
    let step = step32_from_facing16(secondary.current(frame));
    if crate::sim::movement::air_movement::current_fly_height(entity, terrain) <= 0 {
        return voxel_body_facing(step);
    }
    let pitching = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.current_fly_speed())
        .is_some_and(|speed| f64::from_bits(speed.bits()) > obj.fly_pitch_speed());
    if entity.crash.is_crashing() {
        let mut angles = entity
            .rocking
            .as_ref()
            .map_or([0.; 2], |r| r.angles_native());
        if pitching {
            use crate::util::native_x87::{NativeF32Bits, X87Chop53 as X};
            let single =
                |value: f32| X::load_f32(NativeF32Bits::from_bits(value.to_bits())).unwrap();
            angles[1] = f32::from_bits(
                X::store_f32(X::add(
                    single(angles[1]),
                    single(obj.fly_pitch_angle_radians()),
                ))
                .expect("finite Fly crash pitch")
                .bits(),
            );
        }
        return crash_fly_locomotor_matrix(step, angles);
    }
    let pitch = if pitching {
        obj.fly_pitch_angle_radians()
    } else {
        0.0
    };
    let roll = if pitching {
        match secondary.rotation_direction_at(frame) {
            Some(RotationDirection::Positive) => obj.fly_roll_angle_f32(),
            Some(RotationDirection::Negative) => -obj.fly_roll_angle_f32(),
            None => 0.0,
        }
    } else {
        0.0
    };
    normal_fly_locomotor_matrix(step, pitch, roll)
}

fn fire_coordinate_base<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    u32: u32,
    rules: &'r RuleSet,
    snap: &FireSource,
    obj: &ObjectType,
) -> FireBase<'r> {
    let binary_frame = u32;
    let source_z = entities
        .get(snap.stable_id)
        .map(|entity| crate::sim::movement::ground_pose::object_world_z_leptons(entity, terrain))
        .or(snap.exact_z_leptons)
        .unwrap_or_else(|| i32::from(snap.level).wrapping_mul(LEPTONS_PER_LEVEL as i32));
    // The object coordinate every arm starts from, `vtable+0xAC`. For a
    // building that slot is `0x00459EF0`, the stored location minus 128 on X
    // and Y (the anchor cell's corner); for everything else it is the
    // location. The building FLH arm used to start from the un-shifted
    // location, which put every stock defence's shot 128 leptons off on both
    // axes.
    let location = crate::sim::components::DriveCoord {
        x: i32::from(snap.rx) * 256 + snap.sub_x.to_num::<i32>(),
        y: i32::from(snap.ry) * 256 + snap.sub_y.to_num::<i32>(),
        z: source_z,
    };
    let base = if snap.category == EntityCategory::Structure {
        crate::sim::movement::ground_pose::building_render_order_parts(location, false, false).0
    } else {
        location
    };
    let source_x = base.x;
    let source_y = base.y;

    let body_facing16 = snap.hull_facing.current(binary_frame);
    let aim_facing16 = snap
        .barrel_facing
        .as_ref()
        .map_or(body_facing16, |barrel| barrel.current(binary_frame));
    let matrix_facing16 = if entities
        .get(snap.stable_id)
        .and_then(|e| e.locomotor.as_ref())
        .is_some_and(|l| l.active_kind() == crate::rules::locomotor_type::LocomotorKind::Fly)
    {
        // Fly DrawMatrix4CF651 reads SecondaryFacing even when GetFLH's
        // separate relative-aim rotation still subtracts PrimaryFacing.
        aim_facing16
    } else {
        body_facing16
    };

    let art = firer_art(rules, obj);
    // GetFLH6F3B6C..6F3BA3 consumes the actual locomotor Draw_Matrix.
    // The physical half sizes come from the immutable rules binding, never
    // the renderer's model cache. Fly's raw pose has no half-size requirement.
    // Ground pose math has one shared owner;
    // Hover's Draw_Matrix (`0x00513F40`) is that owner at the slope
    // [`hover_draw_slope`](crate::sim::movement::hover::hover_draw_slope)
    // picks. Its cell reads go through an isolated query because the turret
    // pivot also serves the presentation's target lines: a miss, which needs a
    // Location outside every allocated cell, stamps that query's Dummy, not
    // the simulation's as GetFLH's lookups would natively.
    let locomotor_basis = entities.get(snap.stable_id).and_then(|entity| {
        use crate::rules::locomotor_type::LocomotorKind;
        let kind = entity.locomotor.as_ref()?.active_kind();
        if kind == LocomotorKind::Fly {
            return Some(fly_locomotor_basis(
                terrain,
                entity,
                obj,
                snap.barrel_facing.as_ref().unwrap_or(&snap.hull_facing),
                binary_frame,
            ));
        }
        use crate::map::voxel_pose::{VxlSlopeBlend, ground_locomotor_matrix};
        use crate::sim::movement::slope_transition::{SlopeRenderPhase, phase_for_entity};
        if !matches!(
            kind,
            LocomotorKind::Drive | LocomotorKind::Ship | LocomotorKind::Hover
        ) {
            return None;
        }
        let half_sizes = rules.object_voxel_half_sizes(&obj.id)?;
        let angles = entity
            .rocking
            .as_ref()
            .map_or([0.; 2], |state| state.angles_native());
        let (slope, blend) = if kind == LocomotorKind::Hover {
            let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
            (
                crate::sim::movement::hover::hover_draw_slope(entity, cells.as_ref(), angles),
                None,
            )
        } else {
            match phase_for_entity(entity, binary_frame) {
                Some(SlopeRenderPhase::Stable(slope)) => (slope, None),
                Some(SlopeRenderPhase::Transition {
                    from_slope,
                    to_slope,
                    phase_num,
                    phase_den,
                }) => (
                    to_slope,
                    Some(VxlSlopeBlend {
                        from_slope,
                        to_slope,
                        phase_num,
                        phase_den,
                    }),
                ),
                None => (0, None),
            }
        };
        Some(ground_locomotor_matrix(
            slope,
            blend,
            crate::util::direction_tables::step32_from_facing16(body_facing16),
            angles,
            half_sizes,
        ))
    });
    let (flh_facing16, fire_facing) = if snap.category == EntityCategory::Structure {
        building_fire_facings(
            entities,
            interner,
            terrain_objects,
            terrain,
            rules,
            snap,
            obj,
            art,
            aim_facing16,
        )
    } else {
        (aim_facing16, aim_facing16)
    };

    FireBase {
        x: source_x,
        y: source_y,
        z: source_z,
        facings: crate::util::flh_transform::FlhFacings {
            aim: flh_facing16,
            body: body_facing16,
            matrix: matrix_facing16,
        },
        locomotor_basis: if snap.category == EntityCategory::Structure {
            crate::util::flh_transform::FlhBasis::NoLocomotor
        } else {
            crate::util::flh_transform::FlhBasis::Locomotor(locomotor_basis)
        },
        fire_facing,
        art,
    }
}

/// The art section GetFLH reads a type's FLH from: its `Image=`, else its ID.
pub fn firer_art<'r>(rules: &'r RuleSet, obj: &ObjectType) -> Option<&'r ArtEntry> {
    rules
        .art()
        .get(&obj.image)
        .or_else(|| rules.art().get(&obj.id))
}

/// A building's two fire facings, from `+0x388`'s current facing `current`:
/// the one GetFLH turns its FLH by (vt+0x2A8, `0x00445E50`) and FireAt's
/// (vt+0x308, `0x0044D7D0`), which picks the 8-way muzzle anim
/// (`0x006FF2E5`) and heads a `ROT=` or dropping bullet (`0x006FE950`).
/// - vt+0x2A8: `current` for a building with a turret (HasTurret, vt+0x3FC
///   `0x004527D0`: host or installed upgrade) or without a TarCom; otherwise
///   the direction
///   between the two GetCoords.
/// - vt+0x308: without a TarCom, `current` rounded to 1/256 turn; with a
///   turret that is not `TurretAnimIsVoxel=` (`+0x16C5`), rounded to 1/32;
///   otherwise [`building_direction_to`] the TarCom.
///
/// A TarCom no longer stored reads as none: native detaches it.
fn building_fire_facings(
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    snap: &FireSource,
    obj: &ObjectType,
    art: Option<&ArtEntry>,
    current: u16,
) -> (u16, u16) {
    let entities = entity_store;
    let building = entities.get(snap.stable_id);
    let origin = building.map(|entity| coords_xy(super::target_coords(entity)));
    let target = snap.tar_com.and_then(|target| {
        super::resolve_target_coords(&target, entity_store, terrain_objects, terrain)
    });
    let (Some(origin), Some(target)) = (origin, target.map(coords_xy)) else {
        // `0x0044D7F4..0x0044D7FF`: `((current >> 7) + 1) >> 1` as the high byte.
        return (current, u16::from(round_facing16_to_8(current)) << 8);
    };
    if building.is_some_and(|entity| entity.building_upgrades().has_turret(obj, rules, interner)) {
        // `0x0044D83A..0x0044D844`.
        let fire = if obj.turret_anim_is_voxel {
            facing16_between(aim_origin(origin, obj, art), target)
        } else {
            u16::from(step32_from_facing16(current)) << 11
        };
        return (current, fire);
    }
    (
        facing16_between(origin, target),
        facing16_between(aim_origin(origin, obj, art), target),
    )
}

/// BuildingClass vt+0x4E8 (`0x0043ED40`): the direction from the building's
/// GetCoords (vt+0x48, `0x00447AC0`), moved by its aim pixel offset
/// ([`aim_origin`]), to `target`'s GetCoords. Mission_Attack's Set_Desired
/// (`0x0044B162`, `0x0044B19B`, `0x0044B1F2`), its voxel-turret retry
/// (`0x0044B056`), GetFireError's FACING test (`0x00447FF8`) and the fire
/// facing aim through it. `None` for a target no longer stored.
pub fn building_direction_to(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    building: &GameEntity,
    target: TargetKind,
) -> Option<u16> {
    let obj = interner.object_type(building.type_ref(), rules)?;
    let target = super::resolve_target_coords(&target, entities, terrain_objects, terrain)?;
    let origin = coords_xy(super::target_coords(building));
    Some(facing16_between(
        aim_origin(origin, obj, firer_art(rules, obj)),
        coords_xy(target),
    ))
}

/// `0x0043ED56..0x0043EDDB`: GetCoords plus IsometricPixelToWorld
/// (`0x006D2070`) of `PrimaryFirePixelOffset=`, or, unset, of
/// `TurretAnimX=`/`TurretAnimY=` (`+0x11E0`/`+0x11E4`) unless both are 0.
fn aim_origin(origin: [i32; 2], obj: &ObjectType, art: Option<&ArtEntry>) -> [i32; 2] {
    let pixel = primary_fire_pixel_offset(art).or_else(|| {
        (obj.turret_anim_x != 0 || obj.turret_anim_y != 0)
            .then_some((obj.turret_anim_x, obj.turret_anim_y))
    });
    let (dx, dy) = pixel.map_or((0, 0), |(x, y)| {
        PixelConversionBounds::isometric_pixel_to_leptons(x, y)
    });
    [origin[0].wrapping_add(dx), origin[1].wrapping_add(dy)]
}

/// `PrimaryFirePixelOffset=` (BuildingType `+0xE44`). The constructor's
/// (0xFFFF, 0xFFFF) (`0x0045DE39..0x0045DE46`), which the art reader keeps
/// when the key is absent, reads as unset (`0x004538D7`, `0x0043ED6F`).
fn primary_fire_pixel_offset(art: Option<&ArtEntry>) -> Option<(i32, i32)> {
    art?.primary_fire_pixel_offset
        .filter(|&offset| offset != (0xFFFF, 0xFFFF))
}

fn coords_xy(
    (rx, ry, sub_x, sub_y): (
        u16,
        u16,
        crate::util::fixed_math::SimFixed,
        crate::util::fixed_math::SimFixed,
    ),
) -> [i32; 2] {
    [
        i32::from(rx) * 256 + sub_x.to_num::<i32>(),
        i32::from(ry) * 256 + sub_y.to_num::<i32>(),
    ]
}

/// `TechnoClass::GetFLH @ 0x006F3AD0`'s transform of one FLH triple about
/// the object's turret offset.
fn flh_world_delta(
    turret_offset: i32,
    flh: crate::rules::flh::Flh,
    facings: crate::util::flh_transform::FlhFacings,
    burst_index: u8,
    locomotor_basis: crate::util::flh_transform::FlhBasis,
) -> Option<(i32, i32, i32)> {
    crate::util::flh_transform::native_flh_world_delta(
        flh.forward,
        flh.lateral,
        flh.height,
        turret_offset,
        facings,
        burst_index,
        locomotor_basis,
    )
}

/// `InfantryClass::GetFLH @ 0x00523250`: an infantryman riding an
/// open-topped transport (`+0x82`, Transporter `+0x11C`) fires from the
/// transport's port, whatever its weapon. With `k` its 1-based cargo index
/// from the head (`CargoClass::IndexOf @ 0x00473500`), it asks the
/// transport's GetFLH (vtable `+0xB0`, `TechnoClass::GetFLH` for a Unit) for
/// weapon `-k` with a zero offset: `AlternateFLH[k-1]` of the transport's
/// type for `k <= 5`, else a zero FLH (`0x006F3AF5..0x006F3B21`), through
/// the transport's matrix, facings and burst parity (`+0x3B8`) from the
/// transport's coordinate. The shot keeps the rider's aim facing for its
/// muzzle animation (`Fire_At` picks it from the firer).
fn open_topped_port_coordinate(
    entity_store: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    snap: &FireSource,
) -> Option<FireCoordinate> {
    let entities = entity_store;
    let rider = entities.get(snap.stable_id)?;
    let transport_id = rider.passenger_role().open_transport_id()?;
    let transport = entities.get(transport_id)?;
    let port = transport
        .passenger_role()
        .cargo()?
        .passengers()
        .iter()
        .position(|&id| id == snap.stable_id)?;
    let transport_obj = interner.object_type(transport.type_ref(), rules)?;
    // NPatch (#2974): a fortress riding inside another hull keeps the port
    // offset but takes the outermost hull's live position.
    let outer = rules
        .npatch_fixes()
        .then(|| outermost_transporter(entity_store, transport_id))
        .flatten()
        .and_then(|id| entities.get(id));
    let source = outer.map_or_else(
        || FireSource::of_entity(transport),
        |outer| FireSource::of_entity_at(transport, outer),
    );
    let base = fire_coordinate_base(
        entity_store,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &source,
        transport_obj,
    );
    let flh = transport_obj.alternate_fire_flh(port);
    let burst_index = (transport.seldom.weapon_burst.index() & 1) as u8;
    let delta = flh_world_delta(
        base.art.map_or(0, |art| art.turret_offset),
        flh,
        base.facings,
        burst_index,
        base.locomotor_basis,
    )
    .unwrap_or((0, 0, 0));
    let rider_aim = fire_coordinate_base(
        entity_store,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        snap,
        interner.object_type(rider.type_ref(), rules)?,
    )
    .facings
    .aim;
    Some(FireCoordinate {
        coord: ProjectileCoord::new(base.x + delta.0, base.y + delta.1, base.z + delta.2),
        source_z: base.z,
        aim_facing16: rider_aim,
        offset_y: delta.1,
    })
}

/// The art pixel offset a building's shot leaves from, if it has one.
fn building_pixel_offset(art: Option<&ArtEntry>, snap: &FireSource) -> Option<(i32, i32)> {
    if let Some(fire_index) = snap.garrison_fire_index {
        // BuildingClass::GetFLH453849..4538C2 returns the stored muzzle
        // port before TechnoClass's weapon coordinate. Missing metadata
        // supplies the existing zero-port fallback, never a weapon FLH.
        return Some(
            usize::try_from(fire_index)
                .ok()
                .and_then(|index| art?.muzzle_flash_positions.get(index).copied())
                .unwrap_or((0, 0)),
        );
    }
    // Original4538D1 tests only +E44 even for weapon1; the prior secondary
    // offset and pixel-X mirror here had no native counterpart.
    primary_fire_pixel_offset(art)
}

/// `BuildingClass::GetFLH @ 0x00453840`'s `BarrelAnimIsVoxel=` arm
/// (`0x004539A1..0x004539DE`): the whole coordinate is
/// `GetTurretDrawPosition @ 0x00453BF0`, reached only for an unoccupied
/// building with both `PrimaryFirePixelOffset=` words unset (the caller
/// gates on [`building_pixel_offset`] answering `None`).
///
/// The projection adds, to the object coordinate (`vtable+0xAC`), the type's
/// `VoxelBarrelOffsetTo*` pivot translation
/// ([`crate::util::flh_transform::native_building_barrel_world_delta`]) plus
/// `IsometricPixelToWorld` of the type's `TurretAnimX=`/`TurretAnimY=`
/// (`0x00453D08..0x00453D44`) — the tail's own add, unconditional on this
/// path. Native also fetches the weapon (`0x00453C02`) and signs a
/// burst-selected barrel end (`0x00453C1A..0x00453C67`), but VERA's zero
/// chain scale (a [`fire_coordinate`] residual) multiplies that point away,
/// so neither moves the shot. No weapon FLH joins the result; the
/// coordinate and its `ZAdjust` input `offset_y` follow the other arms'
/// shape.
fn barrel_voxel_coordinate(
    entities: &EntityStore,
    binary_frame: u32,
    snap: &FireSource,
    obj: &ObjectType,
    base: &FireBase,
) -> Option<FireCoordinate> {
    // Native reads a live building's `+0x370` barrel elevation; the
    // synthetic unstored sources of the shared fixtures keep the base arms.
    let entity = entities.get(snap.stable_id)?;
    let frame = binary_frame;
    // 0x00453C98..0x00453CDD: the chain and its truncations. The steps stay
    // inside the trig table for every facing, so `None` is unreachable.
    let (delta_x, delta_y, delta_z) =
        crate::util::flh_transform::native_building_barrel_world_delta(
            obj.barrel_voxel.building_pivot,
            obj.barrel_voxel.rotate_pivot,
            obj.barrel_voxel.pitch_pivot,
            snap.hull_facing.current(frame),
            entity.barrel_elevation().current(frame),
        )?;
    let (voxel_x, voxel_y) =
        PixelConversionBounds::isometric_pixel_to_leptons(obj.turret_anim_x, obj.turret_anim_y);
    Some(FireCoordinate {
        coord: ProjectileCoord::new(
            base.x.wrapping_add(delta_x).wrapping_add(voxel_x),
            base.y.wrapping_add(delta_y).wrapping_add(voxel_y),
            base.z.wrapping_add(delta_z),
        ),
        source_z: base.z,
        aim_facing16: base.fire_facing,
        offset_y: delta_y.wrapping_add(voxel_y),
    })
}

/// The muzzle animation type a shot constructs.
///
/// gamemd-derived, `TechnoClass::Fire_At` `0x006FF2D1..0x006FF349`: a weapon
/// with exactly eight `Anim=` entries picks one by the fire facing,
/// `(dir8(facing) + 1) & 7`; any other non-empty list picks its first entry.
/// When the firer's occupied virtual (`+0x400`, for a building `0x00458DD0`,
/// [`super::combat_weapon::is_occupied`]) answers true the pick is replaced by
/// the weapon's `OccupantAnim=` (`+0x110`), null included. That is the
/// building's state, not a record of which weapon was chosen, so VERA keys it
/// on the building being occupied.
///
/// RA2 has no `OccupantAnim=` field at all (it is a YR addition): the retail
/// garrison weapons carry their flash in `Anim=`, e.g. `AlliedOccupyW` and
/// `SovietOccupyW` both use `Anim=UCFLASH`. Under `-ra2` an occupied building
/// therefore keeps the ordinary `Anim=` ladder instead of being told to play
/// a null override.
///
/// When nothing is picked and the firer rides an open-topped transport
/// (`+0x82`), the weapon's `OpenToppedAnim=` (`+0x118`) plays instead
/// (`0x006FF32F..0x006FF347`); stock gives it to PsychicJab and Virusgun.
///
/// Under Ares, 3.0 `TechnoClass_Fire_Facings` (hook `0x006FF2D1`, Ares.dll
/// `0x10047CF0`, resuming at `0x006FF31B`) replaces the facing pick: a list of
/// eight or more anims picks entry [`ares_facing_bucket`] of the fire facing
/// (nothing when that is past the end, which only a list of 65,536 can
/// reach); a shorter non-empty list picks its first entry. The occupant and open-topped steps still follow.
///
/// [`ares_facing_bucket`]: crate::util::direction_tables::ares_facing_bucket
///
/// RESIDUAL: the facing pick takes its facing from vt+0x308
/// (`0x006FF2E5`), which for an aircraft is its SecondaryFacing (`+0x3A0`,
/// `0x0041A570`); `aim_facing16` carries an aircraft's body facing. No retail
/// aircraft weapon has `Anim=`.
pub(crate) fn muzzle_anim_name(
    weapon: &crate::rules::weapon_type::WeaponType,
    aim_facing16: u16,
    occupied_fire: bool,
    in_open_transport: bool,
    ares: bool,
    ra2: bool,
) -> Option<&str> {
    use crate::util::direction_tables::{ares_facing_bucket, muzzle_anim_index_8way};
    let picked = if occupied_fire && !ra2 {
        weapon.occupant_anim.as_deref()
    } else {
        let count = weapon.anim.len();
        let index = if ares {
            usize::try_from(ares_facing_bucket(
                u32::try_from(count).unwrap_or(u32::MAX),
                aim_facing16,
            ))
            .unwrap_or(usize::MAX)
        } else if count == 8 {
            usize::from(muzzle_anim_index_8way(aim_facing16))
        } else {
            0
        };
        weapon.anim.get(index).map(String::as_str)
    };
    picked.or_else(|| {
        in_open_transport
            .then_some(weapon.open_topped_anim.as_deref())
            .flatten()
    })
}

/// `ZAdjust` of a building's muzzle animation.
///
/// gamemd-derived, `0x006FF3D9..0x006FF427`: `-((fire.Y - coords.Y) / 4)` with
/// the signed divide rounding toward zero, clamped to at most zero; an occupied
/// building then overwrites it with `-200`.
pub fn building_muzzle_z_adjust(offset_y: i32, occupied: bool) -> i32 {
    if occupied {
        return OCCUPIED_MUZZLE_Z_ADJUST;
    }
    (offset_y / 4).wrapping_neg().min(0)
}

/// `0x006FF41D`: `MOV [anim+0x100], 0xFFFFFF38`.
const OCCUPIED_MUZZLE_Z_ADJUST: i32 = -200;

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::util::fixed_math::SimFixed;

    fn rules() -> RuleSet {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[InfantryTypes]\n0=E1\n1=INIT\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=BUNK\n1=TOWER\n\
             [Animations]\n0=F0\n1=F1\n2=F2\n3=F3\n4=F4\n5=F5\n6=F6\n7=F7\n8=GUNFIRE\n9=SPARE\n\
             [E1]\nStrength=125\nImage=GI\nPrimary=M60\nSecondary=ONE\n\
             [INIT]\nStrength=125\nPrimary=JAB\n\
             [BUNK]\nStrength=500\nCanBeOccupied=yes\n\
             [TOWER]\nStrength=500\nPrimary=M60\nSecondary=BARE\n\
             [M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\nOccupantAnim=UCFLASH\n\
             Anim=F0,F1,F2,F3,F4,F5,F6,F7\n\
             [ONE]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\nAnim=GUNFIRE,SPARE\n\
             [BARE]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\
             [JAB]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\nOpenToppedAnim=GUNFIRE\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            ),
            &IniFile::from_str(
                "[GI]\nPrimaryFireFLH=0,0,105\nSecondaryFireFLH=0,0,90\n\
             [BUNK]\nMuzzleFlash0=30,15\nMuzzleFlash1=-30,15\n\
             [TOWER]\nPrimaryFirePixelOffset=30,15\nPrimaryFireDualOffset=yes\n",
            ),
        )
        .unwrap();
        rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
            "[GI]\nPrimaryFireFLH=0,0,105\nSecondaryFireFLH=0,0,90\n\
             [BUNK]\nMuzzleFlash0=30,15\nMuzzleFlash1=-30,15\n\
             [TOWER]\nPrimaryFirePixelOffset=30,15\nPrimaryFireDualOffset=yes\n",
        )));
        rules
    }

    fn source(category: EntityCategory) -> FireSource {
        FireSource {
            stable_id: 999,
            category,
            rx: 10,
            ry: 11,
            sub_x: SimFixed::from_num(128),
            sub_y: SimFixed::from_num(128),
            level: 2,
            exact_z_leptons: None,
            hull_facing: crate::sim::movement::FacingClass::new(0, 0),
            barrel_facing: None,
            veterancy: 0,
            garrison_fire_index: None,
            tar_com: None,
        }
    }

    const X: i32 = 10 * 256 + 128;
    const Y: i32 = 11 * 256 + 128;
    const Z: i32 = 2 * 104;

    /// GetFLH6F3AD0 -> Fly4CF610 replayed at the first stock Boris/BPLN
    /// Burst2 release on Death. These are the original outputs at the
    /// captured Logic146 prior; the test supplies that numeric prior, while
    /// the ordinary command/creation/release observation remains separate.
    #[test]
    fn retail_boris_plane_burst_uses_its_banked_locomotor_matrix() {
        use crate::sim::movement::FacingClass;
        use crate::util::native_x87::NativeF64Bits;
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        // Flat ground supplies the same positive-height gate; this compact
        // numeric seam does not recreate Death's captured floor416 cell.
        let mut world = crate::sim::arena_fixture::rival_arena_with_size(&rules, 17, 128);
        let id = world
            .spawn_object("BPLN", "Russians", 90, 71, 0, &rules)
            .unwrap();
        world.session.set_binary_frame_for_test(146);
        let facing: FacingClass = serde_json::from_value(serde_json::json!({
            "current": 11242, "prev": 23140, "start_frame": 146,
            "duration_frames": 23, "rot_per_frame": 512
        }))
        .unwrap();
        let actor = world.substrate.entities.get_mut(id).unwrap();
        actor.position.set_sub_x_for_test(SimFixed::from_num(158));
        actor.position.set_sub_y_for_test(SimFixed::from_num(18));
        actor.position.set_exact_z_leptons_for_test(Some(1916));
        actor.body_facing = facing;
        actor.barrel_facing = Some(facing);
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .fly_runtime_mut()
            .unwrap()
            .set_current_speed_bits_for_test(NativeF64Bits::ONE);
        assert_eq!(facing.current(146), 23133);
        let obj = rules.object("BPLN").unwrap();
        for (speed, z, expected) in [
            (
                NativeF64Bits::ONE,
                1916,
                [[23266, 18136, 1867], [23171, 18279, 1965]],
            ),
            // Equality at PitchSpeed closes BOTH normal tilt arms. The
            // original zero-roll control supplies these flat coordinates.
            (
                NativeF64Bits::from_bits(0x3fd0_0000_0000_0000),
                1916,
                [[23274, 18125, 1916], [23164, 18291, 1916]],
            ),
            // This arena's floor is0: the same active turn at zero height
            // must use yaw alone, irrespective of the retained Air layer.
            (
                NativeF64Bits::ONE,
                0,
                [[23274, 18125, 0], [23164, 18291, 0]],
            ),
        ] {
            let actor = world.substrate.entities.get_mut(id).unwrap();
            actor.position.set_exact_z_leptons_for_test(Some(z));
            actor
                .locomotor
                .as_mut()
                .unwrap()
                .fly_runtime_mut()
                .unwrap()
                .set_current_speed_bits_for_test(speed);
            let source = FireSource::of_entity(world.substrate.entities.get(id).unwrap());
            for (burst, [x, y, z]) in expected.into_iter().enumerate() {
                let fire = fire_coordinate(
                    &world.substrate.entities,
                    &world.interner,
                    &world.terrain_objects,
                    world.map.resolved_terrain.as_ref(),
                    world.session.binary_frame(),
                    &rules,
                    &source,
                    obj,
                    0,
                    burst as u8,
                    Flh::default(),
                );
                assert_eq!(
                    fire.coord,
                    ProjectileCoord::new(x, y, z),
                    "{speed:?} burst{burst}"
                );
            }
        }
    }

    #[test]
    fn numbered_flh_readers_and_slot_bounds_match_original() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/ifv_fire_coord.json",
        ))
        .unwrap();
        for row in native["flh_controls"].as_array().unwrap() {
            // Native already owns the FV Type when all FLH keys are absent.
            // Keep a metadata entry in the lexical loader for that control.
            let mut text = String::from("[FV]\nVoxel=yes\n");
            for (key, value) in row["art"].as_object().unwrap() {
                text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
            }
            let ini = IniFile::from_str(&format!(
                "[VehicleTypes]\n0=FV\n[FV]\nTurretCount={}\nWeaponCount={}\n",
                row["turret_count"].as_i64().unwrap(),
                row["weapon_count"].as_i64().unwrap(),
            ));
            let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
                .process_with_fixed_art(&IniFile::from_str(&text))
                .unwrap();
            let rules = RuleSet::from_processed_rules(&processed).unwrap();
            let object = rules.object("FV").unwrap();
            for (elite, expected) in [(false, "normal"), (true, "elite")] {
                let flh = object.weapon_flh(row["index"].as_i64().unwrap() as i32, elite);
                let xyz = [flh.forward, flh.lateral, flh.height];
                let original =
                    std::array::from_fn::<_, 3, _>(|i| row[expected][i].as_i64().unwrap() as i32);
                assert_eq!(xyz, original, "{} {expected}", row["name"]);
            }
        }
    }

    #[test]
    fn retail_empty_fv_burst_flh_matches_original_flat_drive() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/ifv_fire_coord.json",
        ))
        .unwrap();
        let obj = rules.object("FV").unwrap();
        assert_eq!(obj.weapon_list[0].as_deref(), Some("HoverMissile"));
        let mut world = Simulation::new();
        let mut shooter = source(EntityCategory::Unit);
        shooter.ry = 20;
        shooter.exact_z_leptons = Some(800);
        shooter.hull_facing = crate::sim::movement::FacingClass::new(0, 0);
        shooter.barrel_facing = Some(crate::sim::movement::FacingClass::new(0x3fff, 0));
        for row in native["cases"].as_array().unwrap() {
            world.session.set_binary_frame_for_test(row["supplied"]["binary_frame"].as_u64().unwrap() as u32);
            let shot = fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                &shooter,
                obj,
                0,
                row["launch"]["burst_before"].as_u64().unwrap() as u8,
                Flh::default(),
            );
            let expected = &row["launch"]["position"];
            assert_eq!(
                shot.coord,
                ProjectileCoord::new(
                    expected[0].as_i64().unwrap() as i32,
                    expected[1].as_i64().unwrap() as i32,
                    expected[2].as_i64().unwrap() as i32,
                )
            );
        }
    }

    /// GetFLH with a base argument against the original
    /// (tools/projectile_oracle/ifv_fire_coord.json `spawn_launch.get_flh`), on
    /// retail rules and art through the production readers: BSUB's weapon 1
    /// with its `SecondSpawnOffset=` and with no base on an odd burst, and a
    /// supplied lateral base on DRED for both burst parities, which shows the
    /// base joins the FLH before the odd-burst mirror (`0x006F3B37..0x006F3B58`,
    /// `0x006F3C82`). The original read BSUB's offset with its own ART reader.
    #[test]
    fn retail_flh_base_matches_original_get_flh() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/ifv_fire_coord.json",
        ))
        .unwrap();
        let native = &native["spawn_launch"];
        let int = |value: &serde_json::Value| value.as_i64().unwrap() as i32;
        let triple = |value: &serde_json::Value| [int(&value[0]), int(&value[1]), int(&value[2])];
        assert_eq!(
            rules.art().get("BSUB").unwrap().second_spawn_offset,
            Flh::from(triple(&native["types"]["BSUB"]["second_spawn_offset"]))
        );
        let [x, y, z] = triple(&native["supplied"]["origin"]);
        let heading = native["supplied"]["primary_and_secondary_heading"]
            .as_u64()
            .unwrap() as u16;
        let mut shooter = source(EntityCategory::Unit);
        (shooter.rx, shooter.ry) = ((x / 256) as u16, (y / 256) as u16);
        (shooter.sub_x, shooter.sub_y) = (SimFixed::from_num(x % 256), SimFixed::from_num(y % 256));
        shooter.exact_z_leptons = Some(z);
        shooter.hull_facing = crate::sim::movement::FacingClass::new(heading, 0);
        let world = Simulation::new();
        for row in native["get_flh"].as_array().unwrap() {
            let obj = rules.object(row["owner"].as_str().unwrap()).unwrap();
            let shot = fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                &shooter,
                obj,
                int(&row["weapon_index"]),
                int(&row["burst_index"]) as u8,
                Flh::from(triple(&row["base"])),
            );
            let [x, y, z] = triple(&row["coordinate"]);
            assert_eq!(shot.coord, ProjectileCoord::new(x, y, z), "{row}");
        }
    }

    #[test]
    fn retail_disk_muzzle_and_range_queries_match_actual_unit_jumpjet_dispatch() {
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let rules = &retail.rules;
        let native = crate::test_fixture::json("tools/spatial_oracle/disk_laser.json");
        let rows = native["muzzle"].as_array().unwrap();
        assert_eq!(
            rows.len(),
            7,
            "four headings and three high-flight controls"
        );
        let int = |v: &serde_json::Value| v.as_i64().unwrap() as i32;
        let triple = |v: &serde_json::Value| [int(&v[0]), int(&v[1]), int(&v[2])];
        for row in rows {
            let input = &row["input"];
            let mut world = Simulation::new();
            crate::sim::arena_fixture::flat_arena(&mut world, rules);
            let mut ids = Vec::new();
            for (kind, key) in [("DISK", "source"), ("MTNK", "target")] {
                let [x, y, z] = triple(&input[key]);
                let id = world
                    .spawn_object(
                        kind,
                        "Americans",
                        (x / 256) as u16,
                        (y / 256) as u16,
                        0,
                        rules,
                    )
                    .unwrap();
                let actor = world.substrate.entities.get_mut(id).unwrap();
                actor
                    .position
                    .set_sub_x_for_test(SimFixed::from_num(x % 256));
                actor
                    .position
                    .set_sub_y_for_test(SimFixed::from_num(y % 256));
                actor.position.set_exact_z_leptons_for_test(Some(z));
                ids.push(id);
            }
            let frame = input["frame"].as_u64().unwrap() as u32;
            world.session.set_binary_frame_for_test(frame);
            let source = world.substrate.entities.get_mut(ids[0]).unwrap();
            source.body_facing = crate::sim::movement::FacingClass::new(
                input["primary_facing"].as_u64().unwrap() as u16,
                100,
            );
            source.barrel_facing = Some(crate::sim::movement::FacingClass::new(
                input["secondary_facing"].as_u64().unwrap() as u16,
                100,
            ));
            source
                .lifecycle
                .set_cell_marked_for_test(input["marked"].as_bool().unwrap());
            let obj = rules.object("DISK").unwrap();
            assert_eq!(obj.has_turret, input["has_turret"].as_bool().unwrap());
            assert_eq!(
                rules.object("DISK").unwrap().weapon_flh(0, false),
                Flh::from(triple(&input["primary_flh"]))
            );
            let before = world.state_hash();
            let source = world.substrate.entities.get(ids[0]).unwrap();
            let source_coord = crate::sim::movement::ground_pose::object_get_coords(
                source,
                world.map.resolved_terrain.as_ref(),
            );
            assert_eq!(
                [source_coord.x, source_coord.y, source_coord.z],
                triple(&row["source_coords"])
            );
            let muzzle = fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                rules,
                &FireSource::of_entity(source),
                obj,
                int(&input["weapon_index"]),
                input["burst"].as_u64().unwrap() as u8,
                Flh::from(triple(&input["base"])),
            );
            assert_eq!(
                [muzzle.coord.x, muzzle.coord.y, muzzle.coord.z],
                triple(&row["muzzle"]),
                "{input}"
            );
            let target = effect_target_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                rules,
                crate::sim::projectile::ProjectileTarget::Entity(ids[1]),
            )
            .unwrap();
            assert_eq!(
                [target.x, target.y, target.z],
                triple(&row["target_effect_coords"])
            );
            assert_eq!(
                crate::sim::movement::air_movement::is_high_flying(
                    source,
                    world.map.resolved_terrain.as_ref(),
                    Some((rules, &world.interner))
                ),
                row["high_flying"].as_bool().unwrap(),
                "{input}"
            );
            assert_eq!(world.state_hash(), before, "queries are read-only: {input}");
        }
    }

    #[test]
    fn numbered_weapon_index_and_elite_weapon_binding_reach_fire_coordinate() {
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[VehicleTypes]\n0=FV\n[FV]\nTurretCount=4\nWeaponCount=3\n\
             Weapon1=W\nWeapon3=W\nEliteWeapon3=WE\n[W]\nDamage=1\n[WE]\nDamage=2\n",
            ),
            &IniFile::from_str(
                "[FV]\nWeapon1FLH=0,0,3\nWeapon3FLH=0,0,6\n\
             EliteWeapon1FLH=0,0,99\nEliteWeapon3FLH=0,0,9\n",
            ),
        )
        .unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
            "[FV]\nWeapon1FLH=0,0,3\nWeapon3FLH=0,0,6\n\
             EliteWeapon1FLH=0,0,99\nEliteWeapon3FLH=0,0,9\n",
        )));
        let world = Simulation::new();
        let mut shooter = source(EntityCategory::Unit);
        let obj = rules.object("FV").unwrap();
        assert_eq!(
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                &shooter,
                obj,
                2,
                0,
                Flh::default()
            )
            .coord
            .z,
            Z + 6
        );
        shooter.veterancy = 200;
        assert_eq!(
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                &shooter,
                obj,
                2,
                0,
                Flh::default()
            )
            .coord
            .z,
            Z + 9
        );
        // GetWeapon70E140 falls back to the normal record for a null elite
        // weapon pointer; its otherwise-authored elite FLH is not selected.
        assert_eq!(
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                &shooter,
                obj,
                0,
                0,
                Flh::default()
            )
            .coord
            .z,
            Z + 3
        );
    }

    fn layered_firing_offset_rules(map: &str) -> RuleSet {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=TEST\n[TEST]\nImage=OLD\nTurretCount=2\nWeaponCount=1\nWeapon1=W\n[W]\nDamage=1\n",
        ));
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(map));
        let art = IniFile::from_str("[OLD]\nVoxel=yes\nWeapon1FLH=0,0,73\n[NEW]\nVoxel=yes\n");
        let mut rules =
            RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        rules
    }

    #[test]
    fn image_change_keeps_the_previously_read_weapon_firing_offset() {
        // TechnoType::ReadINI712170:715B76 supplies the stored coordinate as
        // ReadCoord3's default after ObjectType5F92F8 changes Image.
        let retained = layered_firing_offset_rules("[TEST]\nImage=NEW\n");
        let unchanged = layered_firing_offset_rules("[TEST]\n");
        let world = Simulation::new();
        let source = source(EntityCategory::Unit);
        let shot = |rules: &RuleSet| {
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                rules,
                &source,
                rules.object("TEST").unwrap(),
                0,
                0,
                Flh::default(),
            )
        };
        assert_eq!(shot(&retained), shot(&unchanged));
        assert_eq!(shot(&retained).coord.z, Z + 73);
    }

    #[test]
    fn reducing_weapon_count_keeps_the_skipped_firing_offset() {
        //715B27 jumps over numbered coordinate writes at count0; GetFLH
        //6F3B28 still reads the retained WeaponStruct at the supplied index.
        let retained = layered_firing_offset_rules("[TEST]\nWeaponCount=0\n");
        let unchanged = layered_firing_offset_rules("[TEST]\n");
        let world = Simulation::new();
        let source = source(EntityCategory::Unit);
        let shot = |rules: &RuleSet| {
            fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                rules,
                &source,
                rules.object("TEST").unwrap(),
                0,
                0,
                Flh::default(),
            )
        };
        assert_eq!(shot(&retained), shot(&unchanged));
        assert_eq!(shot(&retained).coord.z, Z + 73);
    }

    /// The source Z is the stored firer's actual height, not its level byte.
    #[test]
    fn a_stored_firers_exact_height_carries_into_the_fire_coordinate() {
        let rules = rules();
        let mut world = Simulation::new();
        let id = world.substrate.allocate_stable_id();
        let mut gi =
            crate::sim::game_entity::GameEntity::test_default(id, "E1", "Americans", 10, 11);
        gi.position.set_exact_z_leptons_for_test(Some(333));
        world.substrate.entities.insert(gi);
        let mut shooter = source(EntityCategory::Infantry);
        shooter.stable_id = id;
        let fire = fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            &rules,
            &shooter,
            rules.object("E1").unwrap(),
            0,
            0,
            Flh::default(),
        );
        assert_eq!((fire.source_z, fire.coord.z), (333, 333 + 105));
    }

    #[test]
    fn an_occupied_building_fires_from_the_occupants_muzzle_port() {
        let (rules, world) = (rules(), Simulation::new());
        let obj = rules.object("BUNK").unwrap();
        let mut bunker = source(EntityCategory::Structure);
        // `IsometricPixelToWorld`: 30 px east, 15 px down is one cell along X.
        bunker.garrison_fire_index = Some(0);
        let port0 = fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            &rules,
            &bunker,
            obj,
            0,
            0,
            Flh::default(),
        );
        assert_eq!(port0.coord, ProjectileCoord::new(X - 128 + 256, Y - 128, Z));
        assert_eq!(port0.offset_y, 0);
        // The mirrored port is one cell along Y instead.
        bunker.garrison_fire_index = Some(1);
        let port1 = fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            &rules,
            &bunker,
            obj,
            0,
            0,
            Flh::default(),
        );
        assert_eq!(port1.coord, ProjectileCoord::new(X - 128, Y - 128 + 256, Z));
        assert_eq!(port1.offset_y, 256);
        // A port the art does not author is the building coordinate itself.
        bunker.garrison_fire_index = Some(7);
        let none = fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            &rules,
            &bunker,
            obj,
            0,
            0,
            Flh::default(),
        );
        assert_eq!(none.coord, ProjectileCoord::new(X - 128, Y - 128, Z));
    }

    #[test]
    fn muzzle_anim_pick_follows_the_native_ladder() {
        let rules = rules();
        let eight = rules.weapon("M60").unwrap();
        // `(dir8 + 1) & 7`: facing north picks entry 1, and the last octant
        // wraps to entry 0.
        assert_eq!(
            muzzle_anim_name(eight, 0x0000, false, false, false, false),
            Some("F1")
        );
        assert_eq!(
            muzzle_anim_name(eight, 0x4000, false, false, false, false),
            Some("F3")
        );
        assert_eq!(
            muzzle_anim_name(eight, 0xE000, false, false, false, false),
            Some("F0")
        );
        // An occupied building's shot takes `OccupantAnim=` instead.
        assert_eq!(
            muzzle_anim_name(eight, 0x4000, true, false, false, false),
            Some("UCFLASH")
        );
        // Any other list length: the first entry, whatever the facing.
        let one = rules.weapon("ONE").unwrap();
        assert_eq!(
            muzzle_anim_name(one, 0x4000, false, false, false, false),
            Some("GUNFIRE")
        );
        // `OccupantAnim=` replaces the pick even when it is absent.
        assert_eq!(
            muzzle_anim_name(one, 0x4000, true, false, false, false),
            None
        );
        assert_eq!(
            muzzle_anim_name(rules.weapon("BARE").unwrap(), 0, false, false, false, false),
            None
        );
        // From an open-topped transport, `OpenToppedAnim=` fills only an
        // empty pick.
        let jab = rules.weapon("JAB").unwrap();
        assert_eq!(
            muzzle_anim_name(jab, 0, false, true, false, false),
            Some("GUNFIRE")
        );
        assert_eq!(muzzle_anim_name(jab, 0, false, false, false, false), None);
        assert_eq!(
            muzzle_anim_name(eight, 0x4000, false, true, false, false),
            Some("F3")
        );
        assert_eq!(
            muzzle_anim_name(rules.weapon("BARE").unwrap(), 0, false, true, false, false),
            None
        );
    }

    /// Retail RA2 garrison weapons have `Anim=UCFLASH` but no `OccupantAnim=`.
    /// The YR-only null override used to swallow their flash entirely, which
    /// is why a garrisoned building dealt damage and played its Report sound
    /// but showed no muzzle animation.
    #[test]
    fn ra2_occupied_building_keeps_the_weapons_own_anim() {
        let rules = rules();
        let one = rules.weapon("ONE").unwrap();
        let m60 = rules.weapon("M60").unwrap();

        // Baseline: YR still honours the (possibly null) OccupantAnim override.
        assert_eq!(
            muzzle_anim_name(one, 0x4000, true, false, false, false),
            None
        );
        assert_eq!(
            muzzle_anim_name(m60, 0x4000, true, false, false, false),
            Some("UCFLASH")
        );

        assert_eq!(
            muzzle_anim_name(one, 0x4000, true, false, false, true),
            Some("GUNFIRE"),
            "RA2 has no OccupantAnim, so the weapon's Anim must play"
        );
        assert_eq!(
            muzzle_anim_name(m60, 0x4000, true, false, false, true),
            Some("F3"),
            "RA2 keeps the ordinary facing-picked Anim ladder"
        );
    }

    #[test]
    fn ares_picks_a_muzzle_anim_from_any_list_of_eight_or_more() {
        let mut weapon = rules().weapon("M60").unwrap().clone();
        weapon.anim = (0..16).map(|i| format!("A{i}")).collect();
        // `TechnoClass_Fire_Facings` (Ares.dll `0x10047CF0`): sixteen anims
        // take the sixteen-way bucket of `facing + 0x2000`; stock takes the
        // first entry.
        fn pick(
            weapon: &crate::rules::weapon_type::WeaponType,
            facing: u16,
            ares: bool,
        ) -> Option<&str> {
            muzzle_anim_name(weapon, facing, false, false, ares, false)
        }
        assert_eq!(pick(&weapon, 0x0000, true), Some("A2"));
        assert_eq!(pick(&weapon, 0xF000, true), Some("A1"));
        assert_eq!(pick(&weapon, 0x0000, false), Some("A0"));
        // Nine anims bucket eight ways.
        weapon.anim.truncate(9);
        assert_eq!(pick(&weapon, 0x4000, true), Some("A3"));
        assert_eq!(pick(&weapon, 0x4000, false), Some("A0"));
    }

    #[test]
    fn building_muzzle_z_adjust_follows_the_native_clamp() {
        // South of the building coordinate: drawn in front, negative.
        assert_eq!(building_muzzle_z_adjust(130, false), -32);
        // Truncation toward zero, as `CDQ; AND EDX,3; ADD; SAR 2` does.
        assert_eq!(building_muzzle_z_adjust(3, false), 0);
        assert_eq!(building_muzzle_z_adjust(7, false), -1);
        // North of it would be positive; native clamps to zero.
        assert_eq!(building_muzzle_z_adjust(-130, false), 0);
        assert_eq!(building_muzzle_z_adjust(-130, true), -200);
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "fire_coord_building_tests.rs"]
mod building_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "fire_coord_hover_tests.rs"]
mod hover_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
mod control_link_port_tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::FrameEffects;

    #[test]
    #[ignore = "slow; CI runs it"]
    fn negative_get_flh_indices_match_original_alternate_ports_and_burst_mirroring() {
        let Some((ini, retail_art)) = crate::rules::retail_ini_fixture::retail_rules_and_art()
        else {
            return;
        };
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/procedural_drawing_oracle/control_links.json",
        ))
        .unwrap();
        let data = &native["get_flh"];
        let origin = &data["supplied"]["origin"];
        let heading = data["supplied"]["primary_and_secondary_heading"]
            .as_u64()
            .unwrap() as u16;
        for row in data["cases"].as_array().unwrap() {
            let mut art = retail_art.clone();
            let mut overrides = String::from("[DRED]\n");
            for (port, flh) in row["alternate_flh"].as_array().unwrap().iter().enumerate() {
                overrides.push_str(&format!(
                    "AlternateFLH{port}={},{},{}\n",
                    flh[0], flh[1], flh[2]
                ));
            }
            art.merge(&IniFile::from_str(&overrides));
            let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
            rules.install_art_data(ArtRegistry::from_ini(&art));
            let mut sim = Simulation::with_seed(1);
            let id = sim
                .construct_object_limbo_at_height(
                    "DRED",
                    "Russians",
                    10,
                    10,
                    0,
                    4,
                    &rules,
                    &mut FrameEffects::default(),
                )
                .unwrap();
            let actor = sim.substrate.entities.get_mut(id).unwrap();
            actor.position.put_world_xy([2688, 2688]);
            actor.position.set_exact_z_leptons_for_test(Some(416));
            let pose = crate::sim::movement::ground_pose::position_world_coord(&actor.position);
            assert_eq!(
                [pose.x, pose.y, pose.z],
                std::array::from_fn(|i| origin[i].as_i64().unwrap() as i32)
            );
            actor.body_facing = crate::sim::movement::FacingClass::new(heading, 0);
            actor.barrel_facing = Some(crate::sim::movement::FacingClass::new(heading, 0));
            let source = FireSource::of_entity(actor);
            let result = fire_coordinate(
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &rules,
                &source,
                rules.object("DRED").unwrap(),
                row["weapon_index"].as_i64().unwrap() as i32,
                row["burst_index"].as_u64().unwrap() as u8,
                Flh::default(),
            );
            assert_eq!(
                [result.coord.x, result.coord.y, result.coord.z],
                std::array::from_fn(|i| row["coordinate"][i].as_i64().unwrap() as i32),
                "{row}"
            );
        }
    }
}
