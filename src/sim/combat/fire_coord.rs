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
pub struct FireCoordinate {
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

pub use crate::sim::kratos_attach_effect::CustomFireLaunch;

/// Computed custom launch coordinate and its building `ZAdjust` Y delta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CustomLaunchOverride {
    pub coord: ProjectileCoord,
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
            let (target, status) = entities.get_with_status(id)?;
            let point = crate::sim::movement::ground_pose::object_target_coords(
                target,
                status.on_bridge(),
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
    source_on_bridge: bool,
    from: ProjectileCoord,
    projection: EffectDepthProjection,
    clamp_positive: bool,
) -> i32 {
    if projection == EffectDepthProjection::ClampedBuilding
        && !source.category().is_structure()
    {
        return 0;
    }
    let location =
        crate::sim::movement::ground_pose::object_location(source, source_on_bridge, terrain);
    let base = if source.category().is_structure() {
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
        EffectDepthProjection::ClampedBuilding if clamp_positive => delta.min(0),
        EffectDepthProjection::ClampedBuilding => delta,
        EffectDepthProjection::ChangedY => delta,
    }
}

/// The firer facts the fire coordinate reads.
#[derive(Debug, Clone)]
pub struct FireSource {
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
    pub fn of_entity(
        entity: &crate::sim::game_entity::GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        attack_target: Option<TargetKind>,
    ) -> Self {
        Self {
            stable_id: entity.stable_id(),
            category: entity.category(),
            rx: entity.position.rx(),
            ry: entity.position.ry(),
            sub_x: entity.position.sub_x(),
            sub_y: entity.position.sub_y(),
            level: entity.position.z(),
            exact_z_leptons: entity.position.exact_z_leptons(),
            hull_facing: body_facing,
            barrel_facing: entity.barrel_facing,
            veterancy: entity.veterancy.rank(),
            garrison_fire_index: None,
            tar_com: attack_target,
        }
    }

    /// `entity`'s class and weapon state at `origin`'s live position. NPatch
    /// (#2974) uses this for a garrisoned psychic whose own stored position
    /// froze at boarding: the port still resolves through the infantry arm,
    /// but from the outermost hull.
    pub(crate) fn of_entity_at(
        entity: &crate::sim::game_entity::GameEntity,
        origin: &crate::sim::game_entity::GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        attack_target: Option<TargetKind>,
    ) -> Self {
        let mut source = Self::of_entity(entity, body_facing, attack_target);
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
    let hot = entities.core_of(entity.stable_id());
    let source = FireSource::of_entity(
        entity,
        hot.map_or_default(crate::sim::entity_store::HotCore::body_facing),
        hot.and_then(|hot| hot.attack_target().target()),
    );
    if entity.category().is_infantry() {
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
                entity.seldom.weapon_burst.index(),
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
    let building = entity.category().is_structure();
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
    let delta = if entity.locomotor.is_some() {
        // The target line starts at the same `GetFLH(0)` pivot FireAt uses.
        // Phobos applies the current burst's extra-turret offset there too.
        let turret_offset = if rules.phobos()
            && obj.category == crate::rules::object_type::ObjectCategory::Vehicle
            && obj.extra_turret_count() > 0
        {
            flh_turret_offset(rules, obj, &base, true, entity.seldom.weapon_burst.index())
        } else {
            turret_offset_flh(rules, base.art)
        };
        // Authored TurretOffset is not clamped by the ART reader; ftol keeps
        // the low dword of an out-of-range coordinate, as native does.
        crate::util::flh_transform::native_flh_world_delta_xyz(
            0,
            0,
            0,
            [
                turret_offset.forward as f32,
                turret_offset.lateral as f32,
                turret_offset.height as f32,
            ],
            base.facings,
            0,
            base.locomotor_basis,
        )?
    } else {
        let offset = turret_offset_flh(rules, base.art);
        (offset.forward, offset.lateral, offset.height)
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
/// - The original reads an uninitialized scale and any unset pivots from
///   the heap. VERA uses zero for the scale and for missing pivots. This
///   can move the projectile's start coordinate, muzzle flash and sound.
///   The projection uses the three configured `VoxelBarrelOffsetTo*`
///   pivots from `BarrelVoxelOffsets`.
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
pub fn fire_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    snap: &FireSource,
    obj: &ObjectType,
    weapon_index: i32,
    burst_index: i32,
    base_coords: Flh,
) -> FireCoordinate {
    if matches!(
        snap.category,
        EntityCategory::Infantry | EntityCategory::Unit
    ) && let Some(fire) = open_topped_port_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        snap,
    ) {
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
    let (flh, burst_flh_override, turret_space) = if weapon_index < 0 {
        // Phobos `TechnoClass_GetFLH` (`Ext/Techno/Hooks.Firing.cpp:1062-1071`)
        // reads `AlternateFLH.OnTurret` only for the alternate arm. Its
        // `GetFLHAbsoluteCoords` applies the turret matrix only when
        // `allowOnTurret && (pType->Turret || !isFoot)`
        // (`Ext/Techno/Body.Internal.cpp:48-66`): a mobile type needs
        // `Turret=yes`, while a building passes that condition whenever
        // `OnTurret` allows it. False keeps the alternate FLH hull-relative.
        let on_turret = alternate_flh_on_turret(rules, obj);
        (
            obj.alternate_fire_flh((-i64::from(weapon_index) - 1) as usize, rules.phobos()),
            false,
            flh_turret_space(rules, obj, snap.category, on_turret),
        )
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
        // The regular arm is outside the two keys' value, but Phobos always
        // passes `allowOnTurret = true` there and its `GetFLHAbsoluteCoords`
        // still applies `(pType->Turret || !isFoot)`. A Phobos game therefore
        // keeps turret space for a building or a `Turret=yes` mobile type and
        // uses hull space for a turretless one; stock keeps its old transform.
        let use_elite = snap.veterancy >= crate::sim::combat::veterancy::RANK_ELITE_U16;
        let record_flh = record.map_or_else(Flh::default, |record| record.flh);
        let (flh, burst_flh_override) = if rules.phobos() && snap.category.is_infantry() {
            let (deployed, crawling) = entities
                .get(snap.stable_id)
                .map(|entity| {
                    (
                        entity.is_deployed(),
                        entity
                            .infantry
                            .as_ref()
                            .is_some_and(|infantry| infantry.is_prone()),
                    )
                })
                .unwrap_or((false, false));
            let state_selected = obj.infantry_state_bursts_present() && (deployed || crawling);
            let state_burst = state_selected
                .then(|| {
                    obj.infantry_state_burst_flh(
                        weapon_index,
                        use_elite,
                        burst_index,
                        deployed,
                        crawling,
                    )
                })
                .flatten();
            if state_selected {
                if let Some(flh) = state_burst {
                    (flh, true)
                } else if let Some(flh) = obj.infantry_state_flh(weapon_index, deployed, crawling) {
                    // Phobos' GetSimpleFLH fallback stays inside the outer
                    // `if (!found)` block, so it still receives the burst
                    // parity mirror.
                    (flh, false)
                } else {
                    (record_flh, false)
                }
            } else {
                let burst_override = obj.burst_flh(weapon_index, use_elite, burst_index);
                if let Some(flh) = burst_override {
                    (flh, true)
                } else if let Some(flh) = obj.infantry_state_flh(weapon_index, deployed, crawling) {
                    (flh, false)
                } else {
                    (record_flh, false)
                }
            }
        } else {
            let burst_override = if rules.phobos() {
                obj.burst_flh(weapon_index, use_elite, burst_index)
            } else {
                None
            };
            let flh = burst_override.unwrap_or(record_flh);
            (flh, burst_override.is_some())
        };
        (
            flh,
            burst_flh_override,
            flh_turret_space(rules, obj, snap.category, true),
        )
    };
    // Phobos mirrors the weapon's own offset before adding the launch
    // offset. Alternate ports and explicit `Burst.FLH` overrides never mirror.
    let lateral = if rules.phobos() && weapon_index >= 0 && !burst_flh_override {
        crate::util::flh_transform::flh_lateral_for_burst(flh.lateral, burst_index as u8)
    } else {
        flh.lateral
    };
    let flh = Flh {
        forward: flh.forward.wrapping_add(base_coords.forward),
        lateral: lateral.wrapping_add(base_coords.lateral),
        height: flh.height.wrapping_add(base_coords.height),
    };
    let turret_offset = flh_turret_offset(rules, obj, &base, turret_space, burst_index);
    let (turret_offset, flh_facings) = flh_space_transform(&base, turret_space, turret_offset);
    let burst_parity = transform_burst_parity(rules, burst_index);
    let flh_delta = crate::util::flh_transform::native_flh_world_delta_xyz(
        flh.forward,
        flh.lateral,
        flh.height,
        [
            turret_offset.forward as f32,
            turret_offset.lateral as f32,
            turret_offset.height as f32,
        ],
        flh_facings,
        burst_parity,
        base.locomotor_basis,
    )
    .unwrap_or((0, 0, 0));
    if snap.category.is_structure()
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
    if snap.category.is_structure()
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
    let (voxel_x, voxel_y) = if snap.category.is_structure()
        && snap.garrison_fire_index.is_none()
        && obj.turret_anim_is_voxel
    {
        PixelConversionBounds::isometric_pixel_to_leptons(obj.turret_anim_x, obj.turret_anim_y)
    } else {
        (0, 0)
    };

    FireCoordinate {
        coord: ProjectileCoord::new(
            source_x.wrapping_add(flh_delta.0).wrapping_add(voxel_x),
            source_y.wrapping_add(flh_delta.1).wrapping_add(voxel_y),
            source_z.wrapping_add(flh_delta.2),
        ),
        source_z,
        aim_facing16,
        offset_y: flh_delta.1.wrapping_add(voxel_y),
    }
}

/// Phobos `TechnoExt::GetFLHAbsoluteCoords(pThis, flh, isOnTurret)`
/// (`Ext/Techno/Body.Internal.cpp`): an arbitrary ART FLH point in world
/// leptons for a laser trail. Unlike weapon `GetFLH`, it adds no weapon
/// offset, garrison muzzle port or `PrimaryFirePixelOffset`; it only applies
/// the object's `FireBase`, optional turret-space transform and the native
/// FLH rotation. `flh` is in the ART `X,Y,Z` forward/lateral/height order.
pub fn laser_trail_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    snap: &FireSource,
    obj: &ObjectType,
    flh: [i32; 3],
    on_turret: bool,
) -> ProjectileCoord {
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
    let flh = Flh::from(flh);
    let turret_space = flh_turret_space(rules, obj, snap.category, on_turret);
    let turret_offset = flh_turret_offset(rules, obj, &base, turret_space, 0);
    let (turret_offset, flh_facings) = flh_space_transform(&base, turret_space, turret_offset);
    let (dx, dy, dz) = crate::util::flh_transform::native_flh_world_delta_xyz(
        flh.forward,
        flh.lateral,
        flh.height,
        [
            turret_offset.forward as f32,
            turret_offset.lateral as f32,
            turret_offset.height as f32,
        ],
        flh_facings,
        0,
        base.locomotor_basis,
    )
    .unwrap_or((0, 0, 0));
    ProjectileCoord::new(
        base.x.wrapping_add(dx),
        base.y.wrapping_add(dy),
        base.z.wrapping_add(dz),
    )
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
    on_bridge: bool,
    obj: &ObjectType,
    secondary: &crate::sim::movement::FacingClass,
    frame: u32,
    aircraft_pitch: f32,
    rocking_angles: [f32; 2],
) -> glam::Mat4 {
    use crate::map::voxel_pose::{
        crash_fly_locomotor_matrix, fly_aircraft_attitude_matrix, normal_fly_locomotor_matrix,
        voxel_body_facing,
    };
    use crate::sim::movement::facing_class::RotationDirection;
    let step = step32_from_facing16(secondary.current(frame));
    if crate::sim::movement::air_movement::current_fly_height(entity, on_bridge, terrain) <= 0 {
        return voxel_body_facing(step);
    }
    let pitching = entity
        .locomotor
        .as_ref()
        .and_then(|loco| loco.current_fly_speed())
        .is_some_and(|speed| f64::from_bits(speed.bits()) > obj.fly_pitch_speed());
    if entity.crash.is_crashing() {
        let mut angles = rocking_angles;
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
        return fly_aircraft_attitude_matrix(
            crash_fly_locomotor_matrix(step, angles),
            aircraft_pitch,
        );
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
    normal_fly_locomotor_matrix(step, pitch, roll, aircraft_pitch)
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
    let source_entry = entities.get_with_status(snap.stable_id);
    let source_z = source_entry
        .map(|(entity, status)| {
            crate::sim::movement::ground_pose::object_world_z_leptons(
                entity,
                status.on_bridge(),
                terrain,
            )
        })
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
    let base = if snap.category.is_structure() {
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
    let rocking_angles = entities.rocking_angles_native(snap.stable_id);
    let aircraft_pitch = if rules.kratos() {
        entities.kratos_aircraft_pitch(snap.stable_id)
    } else {
        0.0
    };
    let locomotor_basis = source_entry.and_then(|(entity, status)| {
        use crate::rules::locomotor_type::LocomotorKind;
        let on_bridge = status.on_bridge();
        let kind = entity.locomotor.as_ref()?.active_kind();
        if kind == LocomotorKind::Fly {
            return Some(fly_locomotor_basis(
                terrain,
                entity,
                on_bridge,
                obj,
                snap.barrel_facing.as_ref().unwrap_or(&snap.hull_facing),
                binary_frame,
                aircraft_pitch,
                rocking_angles,
            ));
        }
        use crate::map::voxel_pose::{VxlSlopeBlend, ground_locomotor_matrix};
        use crate::map::voxel_slope::ramp_row;
        use crate::sim::movement::slope_transition::{SlopeRenderPhase, phase_for_entity};
        // The original Jumpjet matrix is the hull's facing alone, which is
        // what no basis stands for.
        if kind == LocomotorKind::Jumpjet && rules.phobos() {
            let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
            return crate::sim::movement::jumpjet_movement::JumpjetStance::of(
                entity,
                cells.as_ref(),
                body_facing16,
                binary_frame,
            )
            .map(|stance| {
                let half_sizes = rules.object_voxel_half_sizes(&obj.id).unwrap_or_default();
                stance.matrix(rocking_angles, half_sizes)
            });
        }
        if !matches!(
            kind,
            LocomotorKind::Drive | LocomotorKind::Ship | LocomotorKind::Hover
        ) {
            return None;
        }
        // GetFLH6F3B6C tests only for a locomotor, not for a voxel, so a sprite
        // vehicle's offset follows the slope too. Its half sizes stay the zeros
        // the type constructor writes (`0x00710C4E..0x00710C60`): only a loaded
        // VXL replaces them (`0x007160BE..0x0071611D`).
        let half_sizes = (rules.object_voxel_half_sizes(&obj.id)).unwrap_or_default();
        let angles = rocking_angles;
        let (slope, blend) = if kind == LocomotorKind::Hover {
            let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
            (
                crate::sim::movement::hover::hover_draw_slope(
                    entity,
                    on_bridge,
                    cells.as_ref(),
                    angles,
                ),
                None,
            )
        } else {
            match phase_for_entity(entity, on_bridge, binary_frame) {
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
        let phobos = rules.phobos();
        Some(ground_locomotor_matrix(
            ramp_row(slope, phobos),
            blend.map(|blend| VxlSlopeBlend {
                from_slope: ramp_row(blend.from_slope, phobos),
                to_slope: ramp_row(blend.to_slope, phobos),
                ..blend
            }),
            crate::util::direction_tables::step32_from_facing16(body_facing16),
            angles,
            half_sizes,
        ))
    });
    let (flh_facing16, fire_facing) = if snap.category.is_structure() {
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
        locomotor_basis: if snap.category.is_structure() {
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

/// Kratos `AttachFire::FireCustomWeapon` (`AttachFire.cpp:15`): resolve its
/// launch coordinate through `GetSourcePos` / `GetSourcePosOnTarget` using
/// Kratos `GetFLHAbsoluteCoords` (`Helper/FLH.cpp:107`). Returns the coordinate
/// and the Y delta `Fire_At` applies for a building's `ZAdjust`.
///
/// - `OnTarget` rotates the FLH around the target coordinate by the source ->
///   target direction (`GetSourcePosOnTarget`, no turret offset or matrix).
/// - A building rotates the FLH by its `PrimaryFacing` with no turret offset.
/// - Every other Techno uses the locomotor matrix (identity without one),
///   moves to ART `TurretOffset`, rotates by `TurretFacing - PrimaryFacing`
///   when `HasTurret`, and applies the FLH. An empty FLH returns the object's
///   own coord unchanged, as `GetFLHAbsoluteCoords` skips the whole block when
///   both the FLH and its caller-supplied turret offset are empty.
pub(crate) fn kratos_custom_fire_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    source: &FireSource,
    obj: &ObjectType,
    launch: CustomFireLaunch,
    target: Option<ProjectileCoord>,
) -> Option<CustomLaunchOverride> {
    let base = fire_coordinate_base(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        source,
        obj,
    );
    if let Some(pos) = launch.source_pos.filter(|pos| *pos != [0, 0, 0]) {
        return Some(CustomLaunchOverride {
            coord: ProjectileCoord::new(pos[0], pos[1], pos[2]),
            offset_y: pos[1].wrapping_sub(base.y),
        });
    }
    if launch.is_on_target {
        let target = target?;
        let facing = facing16_between([base.x, base.y], [target.x, target.y]);
        let (dx, dy, dz) = crate::util::native_trig::kratos_flh_world_delta(launch.flh, facing);
        let coord = ProjectileCoord::new(
            target.x.wrapping_add(dx),
            target.y.wrapping_add(dy),
            target.z.wrapping_add(dz),
        );
        return Some(CustomLaunchOverride {
            offset_y: coord.y.wrapping_sub(base.y),
            coord,
        });
    }
    if launch.flh == [0, 0, 0] {
        return Some(CustomLaunchOverride {
            coord: ProjectileCoord::new(base.x, base.y, base.z),
            offset_y: 0,
        });
    }
    let delta = if source.category == EntityCategory::Structure {
        let facing = base.facings.body;
        crate::util::native_trig::kratos_flh_world_delta(launch.flh, facing)
    } else {
        let has_locomotor = entities
            .get(source.stable_id)
            .and_then(|entity| entity.locomotor.as_ref())
            .is_some();
        let [forward, lateral, height] = if launch.on_body {
            [0, 0, 0]
        } else {
            base.art.map_or([0, 0, 0], |art| art.turret_offset)
        };
        let facings = crate::util::flh_transform::FlhFacings {
            aim: if !launch.on_body && obj.has_turret {
                base.facings.aim
            } else {
                base.facings.body
            },
            body: base.facings.body,
            matrix: base.facings.matrix,
        };
        let basis = if has_locomotor {
            base.locomotor_basis
        } else {
            crate::util::flh_transform::FlhBasis::Locomotor(Some(glam::Mat4::IDENTITY))
        };
        let Some(delta) = crate::util::flh_transform::native_flh_world_delta_xyz(
            launch.flh[0],
            launch.flh[1],
            launch.flh[2],
            [forward as f32, lateral as f32, height as f32],
            facings,
            0,
            basis,
        ) else {
            return None;
        };
        delta
    };
    Some(CustomLaunchOverride {
        coord: ProjectileCoord::new(
            base.x.wrapping_add(delta.0),
            base.y.wrapping_add(delta.1),
            base.z.wrapping_add(delta.2),
        ),
        offset_y: delta.1,
    })
}

/// Kratos `RadialFire::GetBulletVelocity` (`Ext/Helper/Weapon.cpp:150`):
/// a `Burst` fan spread over `RadialAngle` degrees around `facing`, with
/// optional per-shot Z tilt (`RadialZ`). The native helper returns an
/// unnormalised vector that `BulletClass::MoveTo` normalises before scaling
/// by the bullet's speed; VERA's velocity owns both direction and magnitude,
/// so this returns the direction scaled to `speed` leptons per frame.
pub(crate) fn kratos_radial_fire_velocity(
    facing: u16,
    burst: i32,
    split_angle: i32,
    radial_z: bool,
    index: i32,
    speed: i32,
) -> crate::sim::projectile::ProjectileVelocity {
    use crate::sim::projectile::{ProjectileVelocity, projectile_velocity_magnitude};
    use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X};
    let burst = burst.max(1);
    let index = index.clamp(0, burst - 1);
    let delta = split_angle / (burst + 1);
    let angle = delta.wrapping_mul(index + 1);
    let dir_rad = X::load_f64(crate::util::direction_tables::radians_from_facing16(facing))
        .expect("a facing's radians are finite");
    let split_rad = X::load_f64(NativeF64Bits::from_bits(
        (f64::from(split_angle) * 0.5).to_radians().to_bits(),
    ))
    .expect("split angle radians are finite");
    let angle_rad = X::load_f64(NativeF64Bits::from_bits(
        f64::from(angle).to_radians().to_bits(),
    ))
    .expect("fan angle radians are finite");
    let total = X::sub(X::add(dir_rad, split_rad), angle_rad);
    let trig = crate::util::retail_trig::TrigTable::embedded();
    let cos = f64::from_bits(
        X::store_f64(trig.cos_from_table(total))
            .expect("cosine table value is finite")
            .bits(),
    );
    let sin = f64::from_bits(
        X::store_f64(trig.sin_from_table(total))
            .expect("sine table value is finite")
            .bits(),
    );
    // `Math::Matrix3D::Translate(256, 0, 0)` and the float `deltaZ` scale.
    let (mut x, mut y) = (256.0 * cos, -256.0 * sin);
    let z = if radial_z {
        let half = burst as f32 / 2.0;
        if index as f32 - half < 0.0 {
            index
        } else {
            (index - burst + 1).abs()
        }
    } else {
        0
    };
    let delta_z = 1.0f32 / (burst as f32 / 2.0 + 1.0);
    let z = f64::from(delta_z) * f64::from(z);
    let raw = ProjectileVelocity::from_native(
        [x, y, z].map(|value| NativeF64Bits::from_bits(value.to_bits())),
    );
    let magnitude = projectile_velocity_magnitude(raw);
    if magnitude == 0.0 || !magnitude.is_finite() {
        return ProjectileVelocity::new(0, 0, 0);
    }
    let scale = f64::from(speed) / magnitude;
    x = x * scale;
    y = y * scale;
    let z = z * scale;
    ProjectileVelocity::from_native(
        [x, y, z].map(|value| NativeF64Bits::from_bits(value.to_bits())),
    )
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

/// Hull-space facings for `allowOnTurret = false`. A mobile type keeps the
/// locomotor matrix and zero relative turret rotation; a no-locomotor type
/// (a building) skips both the `TurretOffset` and every rotation, so its FLH
/// stays on world X. `0x4000` is the facing whose 32-step angle is zero
/// (`step32_from_facing16(0x4000) == 8`, while the no-locomotor arm subtracts
/// 8), not a heading the model uses.
fn hull_space_facings(
    base_facings: crate::util::flh_transform::FlhFacings,
    locomotor_basis: crate::util::flh_transform::FlhBasis,
) -> crate::util::flh_transform::FlhFacings {
    let aim = match locomotor_basis {
        crate::util::flh_transform::FlhBasis::NoLocomotor => 0x4000,
        crate::util::flh_transform::FlhBasis::Locomotor(_) => base_facings.body,
    };
    crate::util::flh_transform::FlhFacings {
        aim,
        ..base_facings
    }
}

/// Phobos's one turret-space decision, shared by the alternate arm, the
/// regular arm its hook now passes through and an open-topped carrier port.
/// `isFoot` is `AbstractFlags::Foot`, so only a building passes without
/// `Turret=yes`: `pType->Turret || !isFoot`
/// (`Ext/Techno/Body.Internal.cpp:48-66`). Stock always keeps its old turret
/// transform when Phobos is off.
fn flh_turret_space(
    rules: &RuleSet,
    obj: &ObjectType,
    category: EntityCategory,
    on_turret: bool,
) -> bool {
    !rules.phobos() || (on_turret && (category.is_structure() || obj.has_turret))
}

/// `AlternateFLH.OnTurret`: the type's ART override, else `[General]`, default
/// yes. Stock's unkeyed arm has no per-type switch.
fn alternate_flh_on_turret(rules: &RuleSet, obj: &ObjectType) -> bool {
    if rules.phobos() {
        obj.alternate_flh_on_turret()
            .unwrap_or(rules.general.alternate_flh_on_turret)
    } else {
        true
    }
}

/// Stock mirrors the combined offset inside the transform. Phobos
/// has already resolved the selected port and any weapon mirroring.
fn transform_burst_parity(rules: &RuleSet, burst_index: i32) -> u8 {
    if rules.phobos() {
        0
    } else {
        (burst_index & 1) as u8
    }
}

/// `TurretOffset` in the same space the firing transform expects. Phobos
/// reads the ART key as a partial three-axis coordinate; stock gamemd keeps
/// its original X scalar, so Y and Z only participate with Phobos on.
fn turret_offset_flh(rules: &RuleSet, art: Option<&ArtEntry>) -> Flh {
    let [forward, lateral, height] =
        art.map_or([0; 3], |art| art.effective_turret_offset(rules.phobos()));
    Flh {
        forward,
        lateral,
        height,
    }
}

/// The `TurretOffset` and facings a GetFLH transform uses in either space.
/// Hull space drops the pivot and uses [`hull_space_facings`]; turret space
/// keeps the selected ART offset and the FIRER's facings.
fn flh_space_transform(
    base: &FireBase,
    turret_space: bool,
    turret_offset: Flh,
) -> (Flh, crate::util::flh_transform::FlhFacings) {
    if turret_space {
        (turret_offset, base.facings)
    } else {
        (
            Flh::default(),
            hull_space_facings(base.facings, base.locomotor_basis),
        )
    }
}

/// Phobos `UnitTypeExt` multi-turret offset for the current burst. The stock
/// `TurretOffset` is `turIdx -1`; positive indexes use `ExtraTurretOffsetN`.
fn flh_turret_offset(
    rules: &RuleSet,
    obj: &ObjectType,
    base: &FireBase,
    turret_space: bool,
    burst_index: i32,
) -> Flh {
    if !turret_space {
        return Flh::default();
    }
    if rules.phobos()
        && obj.category == crate::rules::object_type::ObjectCategory::Vehicle
        && obj.burst_per_turret() > 0
        && obj.extra_turret_count() > 0
    {
        let cycle = i64::from(obj.extra_turret_count()) + 1;
        let turret_index = (i64::from(burst_index) / i64::from(obj.burst_per_turret())) % cycle - 1;
        if turret_index >= 0
            && let Ok(index) = usize::try_from(turret_index)
        {
            // Phobos sizes `ExtraTurretOffsets` to `ExtraTurretCount` and
            // zero-initializes it; an unauthored slot is zero, not the main
            // turret's `TurretOffset`.
            return obj.extra_turret_offset(index).unwrap_or_default();
        }
    }
    turret_offset_flh(rules, base.art)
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
///
/// Phobos also installs the UnitClass GetFLH override
/// (`Ext/Techno/Hooks.Firing.cpp:1004-1028`, vtable `0x7F5D20`): a Unit
/// passenger takes the same carrier port only while the carrier type's ART
/// `AlternateFLH.ApplyVehicle` (else `[General]`, default no) is on. The
/// carrier's ART `AlternateFLH.OnTurret` (else `[General]`, default yes)
/// decides whether that port is transformed in turret space or hull space.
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
    let mut transport_id = rider.passenger_role().open_transport_id()?;
    let mut transport = entities.get(transport_id)?;
    let mut port = transport
        .passenger_role()
        .cargo()?
        .passengers()
        .iter()
        .position(|&id| id == snap.stable_id)?;
    let mut transport_obj = interner.object_type(transport.type_ref(), rules)?;
    // `UnitClassFake::_GetFLH` tests the carrier's extension, not the
    // passenger's (`Ext/Techno/Hooks.Firing.cpp:1012`). An Infantry rider
    // keeps the carrier port regardless of ApplyVehicle; an Aircraft rider
    // keeps its own FLH because the Phobos override is installed on
    // UnitClass only.
    if rider.category().is_unit()
        && !(rules.phobos()
            && transport_obj
                .alternate_flh_apply_vehicle()
                .unwrap_or(rules.general.alternate_flh_apply_vehicle))
    {
        return None;
    }
    // Phobos' carrier override is recursive: a Unit carrier that is itself a
    // Unit passenger in an open-topped transport calls that outer carrier's
    // `GetFLH(-index)` when the outer carrier's ApplyVehicle gate is on. The
    // outer port and transform then replace the inner carrier's own port.
    if rules.phobos() {
        let mut visited = vec![transport_id];
        loop {
            if !transport.category().is_unit() {
                break;
            }
            let Some(outer_id) = transport.passenger_role().open_transport_id() else {
                break;
            };
            // A save or network peer can carry a broken carrier chain; do not
            // let it spin on a cycle.
            if visited.contains(&outer_id) {
                break;
            }
            let Some(outer) = entities.get(outer_id) else {
                break;
            };
            let Some(outer_obj) = interner.object_type(outer.type_ref(), rules) else {
                break;
            };
            if !outer_obj
                .alternate_flh_apply_vehicle()
                .unwrap_or(rules.general.alternate_flh_apply_vehicle)
            {
                break;
            }
            let Some(outer_port) = outer
                .passenger_role()
                .cargo()
                .and_then(|cargo| cargo.passengers().iter().position(|&id| id == transport_id))
            else {
                break;
            };
            transport_id = outer_id;
            transport = outer;
            transport_obj = outer_obj;
            port = outer_port;
            visited.push(outer_id);
        }
    }
    // NPatch (#2974): a fortress riding inside another hull keeps the port
    // offset but takes the outermost hull's live position.
    let outer = rules
        .npatch_fixes()
        .then(|| outermost_transporter(entity_store, transport_id))
        .flatten()
        .and_then(|id| entities.get(id));
    let transport_hot = entities.core_of(transport_id);
    let transport_facing =
        transport_hot.map_or_default(crate::sim::entity_store::HotCore::body_facing);
    let transport_target = transport_hot.and_then(|hot| hot.attack_target().target());
    let source = outer.map_or_else(
        || FireSource::of_entity(transport, transport_facing, transport_target),
        |outer| FireSource::of_entity_at(transport, outer, transport_facing, transport_target),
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
    let flh = transport_obj.alternate_fire_flh(port, rules.phobos());
    let burst_index = transport.seldom.weapon_burst.index();
    // Phobos's consolidated hook takes `AlternateFLHs[index]` and skips the
    // burst parity entirely (`Ext/Techno/Hooks.Firing.cpp:1062-1071`), so a
    // port offset keeps its lateral on every shot; the unhooked body mirrors
    // it. `allowOnTurret` with false keeps the port hull-relative: no
    // `TurretOffset` and the body facing, not the turret aim
    // (`Ext/Techno/Body.Internal.cpp:48-66`).
    let on_turret = alternate_flh_on_turret(rules, transport_obj);
    let turret_space = flh_turret_space(rules, transport_obj, source.category, on_turret);
    let turret_offset = flh_turret_offset(rules, transport_obj, &base, turret_space, burst_index);
    let (turret_offset, facings) = flh_space_transform(&base, turret_space, turret_offset);
    let delta = crate::util::flh_transform::native_flh_world_delta_xyz(
        flh.forward,
        flh.lateral,
        flh.height,
        [
            turret_offset.forward as f32,
            turret_offset.lateral as f32,
            turret_offset.height as f32,
        ],
        facings,
        transform_burst_parity(rules, burst_index),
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
        coord: ProjectileCoord::new(
            base.x.wrapping_add(delta.0),
            base.y.wrapping_add(delta.1),
            base.z.wrapping_add(delta.2),
        ),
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

    /// Rules and ART for the two `AlternateFLH.*` gates. `general` supplies
    /// the `[General]` block, including its Phobos master switch.
    /// Rules and ART for the Phobos sixth port and multi-turret offsets.
    fn extended_flh_rules(general: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "{general}[InfantryTypes]\n[VehicleTypes]\n0=SHIP_SIX\n1=SHIP_MULTI\n2=SHIP_TWO\n3=SHIP_FORTY\n\
             [AircraftTypes]\n[BuildingTypes]\n\
             [SHIP_SIX]\nStrength=300\nArmor=none\nTurret=yes\nPrimary=CANNON\n\
             [SHIP_MULTI]\nStrength=300\nArmor=none\nTurret=yes\nPrimary=CANNON\n\
             [SHIP_TWO]\nStrength=300\nArmor=none\nTurret=yes\nPrimary=CANNON\n\
             [SHIP_FORTY]\nStrength=300\nArmor=none\nTurret=yes\nPrimary=CANNON\n\
             [CANNON]\nDamage=10\nROF=20\nRange=5\nWarhead=SA\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ));
        let art = IniFile::from_str(
            "[SHIP_SIX]\nAlternateFLH5=100,20,0\nAlternateFLH6=110,0,0\nAlternateFLH8=130,0,0\n\
             AlternateFLH.OnTurret=no\n\
             [SHIP_MULTI]\nAlternateFLH0=100,0,0\nTurretOffset=50\n\
             AlternateFLH.OnTurret=yes\nExtraTurretCount=1\n\
             ExtraTurretOffset0=0,50,0\nBurstPerTurret=1\n\
             [SHIP_TWO]\nAlternateFLH0=100,0,0\nTurretOffset=50\n\
             ExtraTurretCount=2\nExtraTurretOffset0=0,40,0\n\
             ExtraTurretOffset1=0,80,0\nBurstPerTurret=2\n\
             [SHIP_FORTY]\nAlternateFLH0=100,0,0\nTurretOffset=50\n\
             ExtraTurretCount=40\nExtraTurretOffset39=0,390,0\nBurstPerTurret=1\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.replace_art_registry_for_test(ArtRegistry::from_ini(&art));
        rules
    }

    fn alternate_flh_rules(general: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "{general}[InfantryTypes]\n0=GI\n\
             [VehicleTypes]\n0=SHIP_OFF\n1=SHIP_YES\n2=SHIP_NOTURRET\n3=SHIP_BURST\n4=SHIP_TILT\n\
             [AircraftTypes]\n[BuildingTypes]\n\
             [GI]\nStrength=100\nArmor=none\n\
             [SHIP_OFF]\nStrength=300\nArmor=none\nTurret=yes\nPrimary=CANNON\n\
             [SHIP_YES]\nStrength=300\nArmor=none\nTurret=yes\nPrimary=CANNON\n\
             [SHIP_NOTURRET]\nStrength=300\nArmor=none\nTurret=no\nPrimary=CANNON\n\
             [SHIP_BURST]\nStrength=300\nArmor=none\nTurret=yes\nPrimary=CANNON\n\
             [SHIP_TILT]\nStrength=300\nArmor=none\nTurret=yes\nPrimary=CANNON\n\
             [CANNON]\nDamage=10\nROF=20\nRange=5\nWarhead=SA\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ));
        let art = IniFile::from_str(
            "[SHIP_OFF]\nAlternateFLH0=100,0,0\nTurretOffset=50\n\
             [SHIP_YES]\nAlternateFLH0=100,0,0\nTurretOffset=50\nAlternateFLH.OnTurret=yes\n\
             [SHIP_NOTURRET]\nAlternateFLH0=100,0,0\nTurretOffset=50\nAlternateFLH.OnTurret=yes\n\
             [SHIP_BURST]\nPrimaryFireFLH=20,16,2\nAlternateFLH0=100,20,0\nTurretOffset=50\nAlternateFLH.OnTurret=yes\n\
             [SHIP_TILT]\nAlternateFLH0=0\nTurretOffset=100,20,30\nAlternateFLH.OnTurret=yes\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.replace_art_registry_for_test(ArtRegistry::from_ini(&art));
        rules
    }

    fn alternate_shot(
        rules: &RuleSet,
        type_id: &str,
        weapon_index: i32,
        burst_index: i32,
    ) -> ProjectileCoord {
        alternate_shot_at(rules, type_id, weapon_index, burst_index, 0x3FFF, 0xBE00)
    }

    fn alternate_shot_at(
        rules: &RuleSet,
        type_id: &str,
        weapon_index: i32,
        burst_index: i32,
        hull_facing: u16,
        barrel_facing: u16,
    ) -> ProjectileCoord {
        let world = Simulation::new();
        let mut snap = source(EntityCategory::Unit);
        snap.exact_z_leptons = Some(0);
        snap.hull_facing = crate::sim::movement::FacingClass::new(hull_facing, 0);
        snap.barrel_facing = Some(crate::sim::movement::FacingClass::new(barrel_facing, 0));
        fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            rules,
            &snap,
            rules.object(type_id).unwrap(),
            weapon_index,
            burst_index,
            Flh::default(),
        )
        .coord
    }

    /// The target line starts from the same GetFLH pivot, so the selected
    /// extra turret must move that pivot with the current burst.
    #[test]
    fn laser_trail_coordinate_uses_flh_body_space_and_turret_space() {
        let rules = extended_flh_rules("[General]\nPhobos=yes\n");
        let world = Simulation::new();
        let mut snap = source(EntityCategory::Unit);
        snap.exact_z_leptons = Some(0);
        snap.hull_facing = crate::sim::movement::FacingClass::new(0x3FFF, 0);
        snap.barrel_facing = Some(crate::sim::movement::FacingClass::new(0xBE00, 0));
        let obj = rules.object("SHIP_MULTI").unwrap();
        let sample = |flh: [i32; 3], on_turret: bool| {
            laser_trail_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                &snap,
                obj,
                flh,
                on_turret,
            )
        };
        // Hull space keeps the unrotated +100 and never applies TurretOffset;
        // turret space rotates both the port and the +50 TurretOffset to -49.
        assert_eq!(
            sample([100, 0, 0], false),
            ProjectileCoord::new(X + 100, Y, 0)
        );
        assert_eq!(
            sample([100, 0, 0], true),
            ProjectileCoord::new(X - 49, Y, 0)
        );
        // A zero FLH on SHIP_MULTI still leaves its first burst slot's
        // turret pivot at +50 (`alternate_flh5_and_up_are_optional_ports`).
        assert_eq!(sample([0, 0, 0], false), ProjectileCoord::new(X, Y, 0));
        assert_eq!(sample([0, 0, 0], true), ProjectileCoord::new(X + 50, Y, 0));
    }

    #[test]
    fn alternate_flh_burst_moves_the_target_line_pivot() {
        let rules = extended_flh_rules("[General]\n");
        let mut world = Simulation::new();
        let mut entity =
            crate::sim::game_entity::GameEntity::test_default(1, "SHIP_TWO", "Americans", 10, 10);
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Drive,
            ),
        );
        entity.barrel_facing = Some(crate::sim::movement::FacingClass::new(0xBE00, 0));
        world.substrate.entities.insert(entity);
        *world
            .substrate
            .entities
            .body_facing_mut_for_test(1)
            .unwrap() = crate::sim::movement::FacingClass::new(0x3FFF, 0);
        world.interner = crate::sim::intern::test_interner();
        let pivot = |world: &Simulation| {
            turret_pivot_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                &rules,
                world.substrate.entities.get(1).unwrap(),
                0,
            )
            .unwrap()
        };
        let stock = pivot(&world);
        let burst = &mut world
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .weapon_burst;
        burst.complete_shot(8);
        burst.complete_shot(8);
        let extra = pivot(&world);
        assert_ne!(
            stock, extra,
            "burst 2 starts the target line on ExtraTurretOffset0"
        );
    }

    /// `AlternateFLH.OnTurret` (`Ext/Techno/Hooks.Firing.cpp:1066-1070`) is
    /// the type's ART `Nullable<bool>`, else `[General]` (default yes). A
    /// turreted Unit with body 0x3FFF and barrel 0xBE00 rotates the port and
    /// its `TurretOffset=50` to -49 in turret space; hull space keeps the
    /// unrotated +100 and drops the pivot. A type without `Turret=yes` stays
    /// hull-relative even when the key says yes.
    #[test]
    fn alternate_flh_on_turret_gates_hull_and_turret_space() {
        assert!(
            !rules().phobos(),
            "missing AlternateFLH keys must leave Phobos off"
        );
        let global_no = alternate_flh_rules("[General]\nAlternateFLH.OnTurret=no\n");
        assert_eq!(
            alternate_shot(&global_no, "SHIP_OFF", -1, 0),
            ProjectileCoord::new(X + 100, Y, 0),
            "the unset type key takes the global no and stays hull-relative"
        );
        assert_eq!(
            alternate_shot(&global_no, "SHIP_YES", -1, 0),
            ProjectileCoord::new(X - 49, Y, 0),
            "the type yes overrides the global no and uses turret space"
        );
        assert_eq!(
            alternate_shot(&global_no, "SHIP_NOTURRET", -1, 0),
            ProjectileCoord::new(X + 100, Y, 0),
            "GetFLHAbsoluteCoords needs pType->Turret as well as the key"
        );

        let phobos_default = alternate_flh_rules("[General]\nPhobos=yes\n");
        assert_eq!(
            alternate_shot(&phobos_default, "SHIP_OFF", -1, 0),
            ProjectileCoord::new(X - 49, Y, 0),
            "the constructor default yes keeps turret space without a type key"
        );
        assert_eq!(
            alternate_shot(&phobos_default, "SHIP_NOTURRET", -1, 0),
            ProjectileCoord::new(X + 100, Y, 0),
            "the default yes still requires Turret=yes on a mobile type"
        );
        assert_eq!(
            alternate_shot(&phobos_default, "SHIP_NOTURRET", 0, 0),
            ProjectileCoord::new(X, Y, 0),
            "a regular weapon on a turretless type also stays hull-relative under Phobos"
        );

        let phobos_off = alternate_flh_rules("[General]\nPhobos=no\n");
        assert_eq!(
            alternate_shot(&phobos_off, "SHIP_YES", -1, 0),
            ProjectileCoord::new(X - 49, Y, 0),
            "Phobos off keeps stock turret space even with the ART key"
        );
        assert_eq!(
            alternate_shot(&phobos_off, "SHIP_NOTURRET", -1, 0),
            ProjectileCoord::new(X - 49, Y, 0),
            "stock alternate FLH also transforms through the turret pivot without a turret"
        );
        assert_eq!(
            alternate_shot(&phobos_default, "SHIP_BURST", -1, 0),
            alternate_shot(&phobos_default, "SHIP_BURST", -1, 1),
            "Phobos skips the burst-parity mirror for a negative alternate index"
        );
        assert_ne!(
            alternate_shot(&phobos_off, "SHIP_BURST", -1, 0),
            alternate_shot(&phobos_off, "SHIP_BURST", -1, 1),
            "stock keeps the burst-parity mirror on that alternate FLH"
        );
    }

    /// Phobos reads `TurretOffset` as a three-axis coordinate; stock gamemd
    /// keeps only X, so authored Y and Z must not move a stock shot.
    #[test]
    fn alternate_flh_turret_offset_uses_all_three_axes_under_phobos() {
        let phobos = alternate_flh_rules("[General]\nPhobos=yes\n");
        let full = alternate_shot_at(&phobos, "SHIP_TILT", -1, 0, 0x3FFF, 0x3FFF);
        assert_eq!(full.x, X + 100, "X translates the turret pivot");
        assert_eq!(full.z, 30, "Z translates the turret pivot");

        let stock = alternate_flh_rules("[General]\nPhobos=no\n");
        let x_only = alternate_shot_at(&stock, "SHIP_TILT", -1, 0, 0x3FFF, 0x3FFF);
        assert_eq!(
            x_only,
            ProjectileCoord::new(X + 100, Y, 0),
            "stock keeps the original TurretOffset X scalar"
        );
        assert_ne!(
            full.y, x_only.y,
            "the authored Y also translates the pivot under Phobos"
        );
    }

    /// Phobos reads `AlternateFLH5` and up as optional ports after the stock
    /// five, until the first key that sets nothing. Past the last one, and
    /// past the stock five with Phobos off, a negative port is the zero
    /// coordinate.
    #[test]
    fn alternate_flh5_and_up_are_optional_ports() {
        let rules = extended_flh_rules("[General]\n");
        assert!(
            rules.phobos(),
            "the AlternateFLH5 key alone turns the Phobos extension on"
        );
        assert_eq!(
            alternate_shot(&rules, "SHIP_SIX", -6, 0),
            ProjectileCoord::new(X + 100, Y - 20, 0),
            "port six reads AlternateFLH5 in hull space"
        );
        assert_eq!(
            alternate_shot(&rules, "SHIP_SIX", -7, 0),
            ProjectileCoord::new(X + 110, Y, 0),
            "port seven reads AlternateFLH6"
        );
        assert_eq!(
            alternate_shot(&rules, "SHIP_SIX", -8, 0),
            ProjectileCoord::new(X, Y, 0),
            "the missing AlternateFLH7 ends the ports at the zero coordinate"
        );
        assert_eq!(
            alternate_shot(&rules, "SHIP_SIX", -9, 0),
            ProjectileCoord::new(X, Y, 0),
            "AlternateFLH8 after the gap is never read"
        );
        assert_eq!(
            alternate_shot(&rules, "SHIP_MULTI", -6, 0),
            ProjectileCoord::new(X + 50, Y, 0),
            "a type without AlternateFLH5 has no sixth port; its turret pivot still applies"
        );

        let phobos_off = extended_flh_rules("[General]\nPhobos=no\n");
        assert!(!phobos_off.phobos());
        for weapon_index in [-6, -7] {
            assert_eq!(
                alternate_shot(&phobos_off, "SHIP_SIX", weapon_index, 0),
                ProjectileCoord::new(X, Y, 0),
                "Phobos off keeps the stock five ports: {weapon_index}"
            );
        }
    }

    /// Phobos `ExtraTurretCount`/`BurstPerTurret`: burst 0 keeps the first
    /// turret and burst 1 selects `ExtraTurretOffset0`; the selected pivot
    /// replaces the stock `TurretOffset`.
    #[test]
    fn alternate_flh_burst_selects_the_phobos_extra_turret() {
        let rules = extended_flh_rules("[General]\n");
        let obj = rules.object("SHIP_MULTI").unwrap();
        assert_eq!(obj.extra_turret_count(), 1);
        assert_eq!(obj.burst_per_turret(), 1);
        assert_eq!(
            obj.extra_turret_offset(0),
            Some(Flh {
                forward: 0,
                lateral: 50,
                height: 0
            })
        );
        let first = alternate_shot(&rules, "SHIP_MULTI", -1, 0);
        let second = alternate_shot(&rules, "SHIP_MULTI", -1, 1);
        assert_ne!(
            first, second,
            "BurstPerTurret moves the second burst to the extra turret pivot"
        );
        assert_eq!(
            alternate_shot(&rules, "SHIP_MULTI", -1, 2),
            first,
            "the burst/turret cycle wraps after ExtraTurretCount + 1 turrets"
        );
    }

    /// `BurstPerTurret` divides the burst before the extra-turret modulo; a
    /// caller that truncates the burst to parity would stop on the first pair.
    #[test]
    fn alternate_flh_burst_per_turret_divides_and_wraps() {
        let rules = extended_flh_rules("[General]\n");
        let base = alternate_shot(&rules, "SHIP_TWO", -1, 0);
        assert_eq!(
            alternate_shot(&rules, "SHIP_TWO", -1, 1),
            base,
            "two bursts stay on the first turret"
        );
        let first_extra = alternate_shot(&rules, "SHIP_TWO", -1, 2);
        assert_ne!(first_extra, base);
        assert_eq!(
            alternate_shot(&rules, "SHIP_TWO", -1, 3),
            first_extra,
            "the second pair stays on the first extra turret"
        );
        let second_extra = alternate_shot(&rules, "SHIP_TWO", -1, 4);
        assert_ne!(
            second_extra, first_extra,
            "the third pair selects the second extra turret"
        );
        assert_eq!(
            alternate_shot(&rules, "SHIP_TWO", -1, 6),
            base,
            "three pairs wrap back to the stock turret"
        );
        assert_eq!(
            alternate_shot(&rules, "SHIP_TWO", -1, 260),
            first_extra,
            "the cycle keeps the full signed burst instead of truncating at 255"
        );
    }

    /// Phobos does not cap `ExtraTurretCount` at 32; the offset list is
    /// sparse because only present numbered keys are read.
    #[test]
    fn alternate_flh_extra_turret_count_is_not_capped_at_32() {
        let rules = extended_flh_rules("[General]\n");
        let object = rules.object("SHIP_FORTY").unwrap();
        assert_eq!(object.extra_turret_count(), 40);
        assert_eq!(
            object.extra_turret_offset(39),
            Some(Flh {
                forward: 0,
                lateral: 390,
                height: 0,
            })
        );
        assert_ne!(
            alternate_shot(&rules, "SHIP_FORTY", -1, 40),
            alternate_shot(&rules, "SHIP_FORTY", -1, 0),
            "burst 40 selects ExtraTurretOffset39"
        );
        assert_eq!(object.extra_turret_offset(1), None);
        assert_ne!(
            alternate_shot(&rules, "SHIP_FORTY", -1, 2),
            alternate_shot(&rules, "SHIP_FORTY", -1, 0),
            "an unauthored extra-turret slot is zero, not main TurretOffset"
        );
    }

    /// skips both the turret offset and every rotation for a no-locomotor
    /// type, so the alternate FLH stays on world X even when the building's
    /// authored body heading is not zero.
    #[test]
    fn alternate_flh_on_turret_keeps_a_building_on_world_x() {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=BLD\n\
             [BLD]\nStrength=500\nTurret=yes\nPrimary=CANNON\n\
             [CANNON]\nDamage=10\nROF=20\nRange=5\nWarhead=SA\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let art = IniFile::from_str(
            "[BLD]\nAlternateFLH0=100,0,0\nTurretOffset=50\nAlternateFLH.OnTurret=no\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.replace_art_registry_for_test(ArtRegistry::from_ini(&art));
        let world = Simulation::new();
        let mut snap = source(EntityCategory::Structure);
        snap.exact_z_leptons = Some(0);
        snap.hull_facing = crate::sim::movement::FacingClass::new(0x2000, 0);
        let shot = fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            &rules,
            &snap,
            rules.object("BLD").unwrap(),
            -1,
            0,
            Flh::default(),
        )
        .coord;
        assert_eq!(
            shot,
            ProjectileCoord::new(X - 28, Y - 128, 0),
            "a no-locomotor hull-space FLH drops TurretOffset and rotation"
        );
    }

    fn carried_alternate_flh_rules_with_switch(
        global_apply_vehicle: Option<bool>,
        phobos: Option<bool>,
    ) -> RuleSet {
        carried_alternate_flh_rules_with_mode(global_apply_vehicle, phobos, None)
    }

    /// Rules and ART for the open-topped carrier gate. The carrier types
    /// differ only in `AlternateFLH.ApplyVehicle` / `OnTurret`; the rider's
    /// own `AlternateFLH.ApplyVehicle=yes` must never be consulted. `mode`
    /// is a game mode's rules, read after them.
    fn carried_alternate_flh_rules_with_mode(
        global_apply_vehicle: Option<bool>,
        phobos: Option<bool>,
        mode: Option<&str>,
    ) -> RuleSet {
        let mut general = String::from("[General]\n");
        match phobos {
            Some(true) => general.push_str("Phobos=yes\n"),
            Some(false) => general.push_str("Phobos=no\n"),
            None => {}
        }
        if let Some(value) = global_apply_vehicle {
            general.push_str(&format!(
                "AlternateFLH.ApplyVehicle={}\n",
                if value { "yes" } else { "no" }
            ));
        }
        let ini = IniFile::from_str(&format!(
            "{general}[InfantryTypes]\n0=GI\n\
             [VehicleTypes]\n0=CARRY_YES\n1=CARRY_NO\n2=CARRY_DEF\n3=CARRY_HULL\n4=RIDE\n5=CARRY_BURST\n6=CARRY_SIX\n\
             [AircraftTypes]\n0=AIR\n[BuildingTypes]\n\
             [GI]\nStrength=100\nArmor=none\nPrimary=CANNON\n\
             [CARRY_YES]\nStrength=500\nArmor=none\nTurret=yes\nOpenTopped=yes\nPassengers=1\n\
             [CARRY_NO]\nStrength=500\nArmor=none\nTurret=yes\nOpenTopped=yes\nPassengers=1\n\
             [CARRY_DEF]\nStrength=500\nArmor=none\nTurret=yes\nOpenTopped=yes\nPassengers=1\n\
             [CARRY_HULL]\nStrength=500\nArmor=none\nTurret=yes\nOpenTopped=yes\nPassengers=1\n\
             [CARRY_BURST]\nStrength=500\nArmor=none\nTurret=yes\nOpenTopped=yes\nPassengers=1\n\
             [CARRY_SIX]\nStrength=500\nArmor=none\nTurret=yes\nOpenTopped=yes\nPassengers=8\n\
             [RIDE]\nStrength=100\nArmor=none\nPrimary=CANNON\n\
             [AIR]\nStrength=100\nArmor=none\nPrimary=CANNON\n\
             [CANNON]\nDamage=10\nROF=20\nRange=5\nWarhead=SA\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ));
        let art = IniFile::from_str(
            "[CARRY_YES]\nAlternateFLH0=100,0,0\nTurretOffset=50\nAlternateFLH.ApplyVehicle=yes\n\
             [CARRY_NO]\nAlternateFLH0=100,0,0\nTurretOffset=50\nAlternateFLH.ApplyVehicle=no\n\
             [CARRY_DEF]\nAlternateFLH0=100,0,0\nTurretOffset=50\n\
             [CARRY_HULL]\nAlternateFLH0=100,0,0\nTurretOffset=50\n\
             AlternateFLH.ApplyVehicle=yes\nAlternateFLH.OnTurret=no\n\
             [CARRY_BURST]\nAlternateFLH0=100,20,0\nTurretOffset=50\n\
             AlternateFLH.ApplyVehicle=yes\n\
             [CARRY_SIX]\nAlternateFLH0=150,0,0\nAlternateFLH5=200,0,0\nAlternateFLH6=300,0,0\n\
             TurretOffset=50\n\
             AlternateFLH.ApplyVehicle=yes\nAlternateFLH.OnTurret=no\n\
             [RIDE]\nPrimaryFireFLH=0,0,7\nAlternateFLH.ApplyVehicle=yes\n\
             [AIR]\nPrimaryFireFLH=0,0,9\n",
        );
        let mut layers = crate::rules::native_processing::RulesLayerStack::new(ini);
        if let Some(mode) = mode {
            layers.push(
                crate::rules::native_processing::RulesLayerKind::GameMode,
                IniFile::from_str(mode),
            );
        }
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.replace_art_registry_for_test(ArtRegistry::from_ini(&art));
        rules
    }

    fn carried_alternate_flh_rules(global_apply_vehicle: Option<bool>) -> RuleSet {
        carried_alternate_flh_rules_with_switch(global_apply_vehicle, Some(true))
    }

    /// Rules and ART for a Unit rider inside a Unit carrier that is itself
    /// inside another open-topped carrier. Both carrier ports are distinct so
    /// the recursion target is visible.
    fn nested_carried_rules(outer_apply_vehicle: bool) -> RuleSet {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [InfantryTypes]\n0=GI\n[VehicleTypes]\n0=OUTER\n1=INNER\n2=RIDE\n\
             [AircraftTypes]\n[BuildingTypes]\n\
             [GI]\nStrength=100\nArmor=none\nPrimary=CANNON\n\
             [OUTER]\nStrength=500\nArmor=none\nOpenTopped=yes\nPassengers=1\n\
             [INNER]\nStrength=300\nArmor=none\nOpenTopped=yes\nPassengers=1\n\
             [RIDE]\nStrength=100\nArmor=none\nPrimary=CANNON\n\
             [CANNON]\nDamage=10\nROF=20\nRange=5\nWarhead=SA\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let outer_gate = if outer_apply_vehicle { "yes" } else { "no" };
        let art = IniFile::from_str(&format!(
            "[OUTER]\nAlternateFLH0=300,0,0\nAlternateFLH.OnTurret=no\n\
             AlternateFLH.ApplyVehicle={outer_gate}\n\
             [INNER]\nAlternateFLH0=100,0,0\nAlternateFLH.OnTurret=no\n\
             AlternateFLH.ApplyVehicle=yes\n\
             [RIDE]\nPrimaryFireFLH=0,0,7\n"
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.replace_art_registry_for_test(ArtRegistry::from_ini(&art));
        rules
    }

    fn nested_carried_shot(rules: &RuleSet, rider_category: EntityCategory) -> ProjectileCoord {
        use crate::sim::passenger::{PassengerCargo, PassengerRole};
        const OUTER_ID: u64 = 1;
        const INNER_ID: u64 = 2;
        const RIDER_ID: u64 = 3;
        let mut world = Simulation::new();
        for (id, type_id, category) in [
            (OUTER_ID, "OUTER", EntityCategory::Unit),
            (INNER_ID, "INNER", EntityCategory::Unit),
            (
                RIDER_ID,
                if rider_category.is_infantry() {
                    "GI"
                } else {
                    "RIDE"
                },
                rider_category,
            ),
        ] {
            // The outer hull sits in a different cell so a recursive port
            // proves it also takes the outer hull's live position, not just
            // the inner carrier's coordinate.
            let (cell_x, cell_y) = if id == OUTER_ID { (20, 10) } else { (10, 10) };
            world.substrate.entities.insert(
                crate::sim::game_entity::GameEntity::test_default_of_category(
                    id,
                    type_id,
                    "Americans",
                    cell_x,
                    cell_y,
                    category,
                ),
            );
            *world
                .substrate
                .entities
                .body_facing_mut_for_test(id)
                .unwrap() = crate::sim::movement::FacingClass::new(0x4000, 0);
        }
        {
            let mut outer_cargo = PassengerCargo::new(1, 0.0);
            outer_cargo.set_passengers_for_test(vec![INNER_ID]);
            let mut inner_cargo = PassengerCargo::new(1, 0.0);
            inner_cargo.set_passengers_for_test(vec![RIDER_ID]);
            let outer = world.substrate.entities.get_mut(OUTER_ID).unwrap();
            outer.set_passenger_role_for_test(PassengerRole::transport(outer_cargo));
            let inner = world.substrate.entities.get_mut(INNER_ID).unwrap();
            inner.set_passenger_role_for_test(PassengerRole::transport(inner_cargo));
            inner
                .passenger_role_mut_for_test()
                .set_inside_transport(OUTER_ID, true);
        }
        world
            .substrate
            .entities
            .get_mut(RIDER_ID)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::boarded_for_test(INNER_ID, true));
        world.interner = crate::sim::intern::test_interner();
        let rider = world.substrate.entities.get(RIDER_ID).unwrap();
        let obj = world.interner.object_type(rider.type_ref(), rules).unwrap();
        let rider_hot = world.substrate.entities.hot_of(RIDER_ID).unwrap();
        let snap = FireSource::of_entity(
            rider,
            rider_hot.body_facing(),
            rider_hot.attack_target().target(),
        );
        fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            rules,
            &snap,
            obj,
            0,
            0,
            Flh::default(),
        )
        .coord
    }

    /// A carrier and one rider in the same cell, so the port coordinate and
    /// the rider's own +7 Z FLH differ without moving either object.
    fn carried_world(
        carrier_type: &str,
        rider_type: &str,
        rider_category: EntityCategory,
    ) -> (Simulation, u64) {
        carried_world_with_slot(carrier_type, rider_type, rider_category, 1, 0)
    }

    fn carried_world_with_slot(
        carrier_type: &str,
        rider_type: &str,
        rider_category: EntityCategory,
        rider_count: usize,
        rider_slot: usize,
    ) -> (Simulation, u64) {
        use crate::sim::passenger::{PassengerCargo, PassengerRole};
        const CARRIER_ID: u64 = 1;
        const FIRST_RIDER_ID: u64 = 2;
        let mut world = Simulation::new();
        world
            .substrate
            .entities
            .insert(crate::sim::game_entity::GameEntity::test_default(
                CARRIER_ID,
                carrier_type,
                "Americans",
                10,
                10,
            ));
        let rider_ids = (0..rider_count)
            .map(|offset| FIRST_RIDER_ID + offset as u64)
            .collect::<Vec<_>>();
        for &rider_id in &rider_ids {
            world.substrate.entities.insert(
                crate::sim::game_entity::GameEntity::test_default_of_category(
                    rider_id,
                    rider_type,
                    "Americans",
                    10,
                    10,
                    rider_category,
                ),
            );
        }
        let mut cargo = PassengerCargo::new(rider_count as u32, 0.0);
        cargo.set_passengers_for_test(rider_ids.clone());
        {
            let (carrier, carrier_facing) = world
                .substrate
                .entities
                .get_mut_with_body_facing(CARRIER_ID)
                .unwrap();
            carrier.set_passenger_role_for_test(PassengerRole::transport(cargo));
            *carrier_facing = crate::sim::movement::FacingClass::new(0x3FFF, 0);
            carrier.barrel_facing = Some(crate::sim::movement::FacingClass::new(0xBE00, 0));
        }
        for &rider_id in &rider_ids {
            world
                .substrate
                .entities
                .get_mut(rider_id)
                .unwrap()
                .set_passenger_role_for_test(PassengerRole::boarded_for_test(CARRIER_ID, true));
        }
        world.interner = crate::sim::intern::test_interner();
        (world, rider_ids[rider_slot])
    }

    fn carried_shot_with_burst(
        rules: &RuleSet,
        carrier_type: &str,
        rider_type: &str,
        burst_index: i32,
    ) -> ProjectileCoord {
        let rider_category = match rider_type {
            "GI" => EntityCategory::Infantry,
            "AIR" => EntityCategory::Aircraft,
            _ => EntityCategory::Unit,
        };
        let (world, rider_id) = carried_world(carrier_type, rider_type, rider_category);
        let rider = world.substrate.entities.get(rider_id).unwrap();
        let obj = world.interner.object_type(rider.type_ref(), rules).unwrap();
        let rider_hot = world.substrate.entities.hot_of(rider_id).unwrap();
        let snap = FireSource::of_entity(
            rider,
            rider_hot.body_facing(),
            rider_hot.attack_target().target(),
        );
        fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            rules,
            &snap,
            obj,
            0,
            burst_index,
            Flh::default(),
        )
        .coord
    }

    fn carried_shot(rules: &RuleSet, carrier_type: &str, rider_type: &str) -> ProjectileCoord {
        carried_shot_with_burst(rules, carrier_type, rider_type, 0)
    }

    /// The shot of the rider in `rider_slot` of `rider_count` riders aboard
    /// `CARRY_SIX`.
    fn carried_slot_shot(
        rules: &RuleSet,
        rider_type: &str,
        rider_category: EntityCategory,
        rider_count: usize,
        rider_slot: usize,
    ) -> ProjectileCoord {
        let (world, rider_id) = carried_world_with_slot(
            "CARRY_SIX",
            rider_type,
            rider_category,
            rider_count,
            rider_slot,
        );
        let rider = world.substrate.entities.get(rider_id).unwrap();
        let obj = world.interner.object_type(rider.type_ref(), rules).unwrap();
        let rider_hot = world.substrate.entities.hot_of(rider_id).unwrap();
        let snap = FireSource::of_entity(
            rider,
            rider_hot.body_facing(),
            rider_hot.attack_target().target(),
        );
        fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            rules,
            &snap,
            obj,
            0,
            0,
            Flh::default(),
        )
        .coord
    }

    /// `AlternateFLH.ApplyVehicle` (`Ext/Techno/Hooks.Firing.cpp:1012`) is
    /// read from the open-topped carrier's type: yes lets a Unit passenger
    /// fire from the carrier's `AlternateFLH0`, no (the global default) keeps
    /// the Unit's own `PrimaryFireFLH`. An Infantry rider keeps the carrier
    /// port regardless of ApplyVehicle; an Aircraft rider keeps its own FLH.
    #[test]
    fn alternate_flh_apply_vehicle_gates_the_open_topped_port() {
        let rules = carried_alternate_flh_rules(None);
        let port = ProjectileCoord::new(2639, 2688, 0);
        let own = ProjectileCoord::new(2688, 2688, 7);
        assert_eq!(
            carried_shot(&rules, "CARRY_YES", "RIDE"),
            port,
            "the carrier's yes lends AlternateFLH0 in turret space"
        );
        assert_eq!(
            carried_shot(&rules, "CARRY_NO", "RIDE"),
            own,
            "the carrier's no keeps the Unit's own weapon FLH"
        );
        assert_eq!(
            carried_shot(&rules, "CARRY_DEF", "RIDE"),
            own,
            "the unset carrier key takes the global default no"
        );
        assert_eq!(
            carried_shot(&rules, "CARRY_NO", "GI"),
            port,
            "an Infantry rider keeps the carrier port regardless of ApplyVehicle"
        );
        assert_eq!(
            carried_shot(&rules, "CARRY_HULL", "RIDE"),
            ProjectileCoord::new(2788, 2688, 0),
            "the carrier's OnTurret=no keeps the port hull-relative"
        );
        assert_eq!(
            carried_shot(&rules, "CARRY_HULL", "GI"),
            ProjectileCoord::new(2788, 2688, 0),
            "the carrier's OnTurret=no also gates an Infantry rider's port"
        );
        assert_eq!(
            carried_shot(&rules, "CARRY_YES", "AIR"),
            ProjectileCoord::new(2688, 2688, 9),
            "an Aircraft rider keeps its own FLH; UnitClassFake is not installed"
        );
        assert_eq!(
            carried_shot_with_burst(&rules, "CARRY_BURST", "RIDE", 0),
            carried_shot_with_burst(&rules, "CARRY_BURST", "RIDE", 1),
            "the Phobos open-topped port skips burst parity"
        );

        let phobos_off = carried_alternate_flh_rules_with_switch(None, Some(false));
        assert_eq!(
            carried_shot(&phobos_off, "CARRY_YES", "RIDE"),
            own,
            "Phobos off keeps the Unit passenger's own FLH despite the carrier key"
        );

        let key_alone = carried_alternate_flh_rules_with_switch(None, None);
        assert!(
            key_alone.phobos(),
            "the carrier's AlternateFLH.ApplyVehicle key alone turns Phobos on"
        );
        assert_eq!(
            carried_shot(&key_alone, "CARRY_YES", "RIDE"),
            port,
            "the key-alone game takes the carrier port"
        );

        let global_yes = carried_alternate_flh_rules(Some(true));
        assert_eq!(
            carried_shot(&global_yes, "CARRY_DEF", "RIDE"),
            port,
            "the global yes is the fallback for an unset carrier key"
        );
        assert_eq!(
            carried_shot(&global_yes, "CARRY_NO", "RIDE"),
            own,
            "the carrier's no overrides the global yes"
        );
        let global_no = carried_alternate_flh_rules(Some(false));
        assert_eq!(
            carried_shot(&global_no, "CARRY_YES", "RIDE"),
            port,
            "the carrier's type yes overrides the global no"
        );
    }

    /// Phobos' UnitClass GetFLH override recurses through nested open-topped
    /// transports: the outer carrier's port replaces the inner carrier's port
    /// only while the outer `AlternateFLH.ApplyVehicle` gate is on.
    #[test]
    fn alternate_flh_apply_vehicle_recurses_through_nested_carriers() {
        const CARRIED_Y: i32 = 10 * 256 + 128;
        const OUTER_X: i32 = 20 * 256 + 128;
        let nested = nested_carried_rules(true);
        assert_eq!(
            nested_carried_shot(&nested, EntityCategory::Unit),
            ProjectileCoord::new(OUTER_X + 300, CARRIED_Y, 0),
            "a Unit rider inside INNER inside OUTER uses OUTER's port and position"
        );
        assert_eq!(
            nested_carried_shot(&nested, EntityCategory::Infantry),
            ProjectileCoord::new(OUTER_X + 300, CARRIED_Y, 0),
            "an Infantry rider reaches OUTER through INNER's own GetFLH"
        );
        let stopped = nested_carried_rules(false);
        assert_eq!(
            nested_carried_shot(&stopped, EntityCategory::Unit),
            ProjectileCoord::new(X + 100, CARRIED_Y, 0),
            "an outer ApplyVehicle=no stops at the immediate carrier"
        );
        assert_eq!(
            nested_carried_shot(&stopped, EntityCategory::Infantry),
            ProjectileCoord::new(X + 100, CARRIED_Y, 0),
            "the outer gate also stops an Infantry rider's recursion"
        );
    }

    /// The sixth cargo slot maps to Phobos `AlternateFLH5` and the seventh to
    /// `AlternateFLH6`, for an Infantry rider as for a Unit one. With Phobos
    /// off the stock five ports are all there is: a sixth rider fires from
    /// the zero port at the turret pivot.
    #[test]
    fn alternate_flh5_and_up_are_open_topped_ports_after_the_fifth() {
        let rules = carried_alternate_flh_rules(None);
        assert_eq!(
            carried_slot_shot(&rules, "RIDE", EntityCategory::Unit, 6, 5),
            ProjectileCoord::new(X + 200, 10 * 256 + 128, 0),
            "the sixth rider uses the carrier's AlternateFLH5 in hull space"
        );
        assert_eq!(
            carried_slot_shot(&rules, "RIDE", EntityCategory::Unit, 7, 6),
            ProjectileCoord::new(X + 300, 10 * 256 + 128, 0),
            "the seventh rider uses the carrier's AlternateFLH6"
        );
        assert_eq!(
            carried_slot_shot(&rules, "GI", EntityCategory::Infantry, 7, 6),
            ProjectileCoord::new(X + 300, 10 * 256 + 128, 0),
            "an Infantry rider takes the same port"
        );

        let phobos_off = carried_alternate_flh_rules_with_switch(None, Some(false));
        for (riders, slot) in [(6, 5), (7, 6)] {
            assert_eq!(
                carried_slot_shot(&phobos_off, "GI", EntityCategory::Infantry, riders, slot),
                ProjectileCoord::new(X + 50, 10 * 256 + 128, 0),
                "Phobos off gives rider {slot} the stock zero port"
            );
        }
    }

    /// Phobos appends each read's ports to the earlier reads' ones: a game
    /// mode that reads the carrier again gives its eighth rider the second
    /// read's `AlternateFLH0`, where one read has no eighth port.
    #[test]
    fn a_carrier_read_again_gives_later_riders_its_ports_again() {
        let once = carried_alternate_flh_rules(None);
        let again = carried_alternate_flh_rules_with_mode(
            None,
            Some(true),
            Some("[CARRY_SIX]\nStrength=500\n"),
        );
        assert_eq!(
            carried_slot_shot(&once, "RIDE", EntityCategory::Unit, 8, 7),
            ProjectileCoord::new(X, 10 * 256 + 128, 0),
            "one read gives seven ports: the eighth rider fires from the zero port"
        );
        assert_eq!(
            carried_slot_shot(&again, "RIDE", EntityCategory::Unit, 8, 7),
            ProjectileCoord::new(X + 150, 10 * 256 + 128, 0),
            "the second read's AlternateFLH0 is the eighth port"
        );
        assert_eq!(
            carried_slot_shot(&again, "RIDE", EntityCategory::Unit, 8, 5),
            ProjectileCoord::new(X + 200, 10 * 256 + 128, 0),
            "the first read's ports keep their slots"
        );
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
                row["launch"]["burst_before"].as_u64().unwrap() as i32,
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

    #[test]
    fn phobos_mirrors_the_weapon_before_adding_the_launch_offset() {
        assert_eq!(
            crate::util::flh_transform::flh_lateral_for_burst(i32::MIN, 1),
            i32::MIN
        );
        let world = Simulation::new();
        let shooter = source(EntityCategory::Unit);
        for phobos in [false, true] {
            let mut rules = alternate_flh_rules("[General]\n");
            rules.set_phobos_for_test(phobos);
            let shot = |weapon, burst, lateral| {
                fire_coordinate(
                    &world.substrate.entities,
                    &world.interner,
                    &world.terrain_objects,
                    world.map.resolved_terrain.as_ref(),
                    world.session.binary_frame(),
                    &rules,
                    &shooter,
                    rules.object("SHIP_BURST").unwrap(),
                    weapon,
                    burst,
                    Flh::from([5, lateral, 7]),
                )
                .coord
            };
            // Weapon lateral 16 and launch lateral 40. An even shot is
            // the same transform with the already combined lateral.
            assert_eq!(shot(0, 1, 40), shot(0, 0, if phobos { 8 } else { -72 }));
            assert_eq!(shot(0, 1, 0), shot(0, 0, -32));
            assert_ne!(shot(0, 0, 40), shot(0, 1, 40));
            assert_eq!(shot(-1, 1, 40) == shot(-1, 0, 40), phobos);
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
                int(&row["burst_index"]) as i32,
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
            let (source, source_facing) = world
                .substrate
                .entities
                .get_mut_with_body_facing(ids[0])
                .unwrap();
            *source_facing = crate::sim::movement::FacingClass::new(
                input["primary_facing"].as_u64().unwrap() as u16,
                100,
            );
            source.barrel_facing = Some(crate::sim::movement::FacingClass::new(
                input["secondary_facing"].as_u64().unwrap() as u16,
                100,
            ));
            world
                .substrate
                .entities
                .status_mut_for_test(ids[0])
                .unwrap()
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(input["marked"].as_bool().unwrap());
            let obj = rules.object("DISK").unwrap();
            assert_eq!(obj.has_turret, input["has_turret"].as_bool().unwrap());
            assert_eq!(
                rules.object("DISK").unwrap().weapon_flh(0, false),
                Flh::from(triple(&input["primary_flh"]))
            );
            let before = world.state_hash();
            let (source, source_status) = world.substrate.entities.get_with_status(ids[0]).unwrap();
            let source_coord = crate::sim::movement::ground_pose::object_get_coords(
                source,
                source_status.on_bridge(),
                world.map.resolved_terrain.as_ref(),
            );
            assert_eq!(
                [source_coord.x, source_coord.y, source_coord.z],
                triple(&row["source_coords"])
            );
            let source_hot = world.substrate.entities.hot_of(ids[0]).unwrap();
            let muzzle = fire_coordinate(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                world.session.binary_frame(),
                rules,
                &FireSource::of_entity(
                    source,
                    source_hot.body_facing(),
                    source_hot.attack_target().target(),
                ),
                obj,
                int(&input["weapon_index"]),
                input["burst"].as_u64().unwrap() as i32,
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
                    source_status,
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
#[path = "fire_coord_jumpjet_tests.rs"]
mod jumpjet_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "fire_coord_sprite_tests.rs"]
mod sprite_tests;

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
            let actor_target = sim.substrate.entities.attack_target_of(id);
            let (actor, actor_facing) =
                sim.substrate.entities.get_mut_with_body_facing(id).unwrap();
            actor.position.put_world_xy([2688, 2688]);
            actor.position.set_exact_z_leptons_for_test(Some(416));
            let pose = crate::sim::movement::ground_pose::position_world_coord(&actor.position);
            assert_eq!(
                [pose.x, pose.y, pose.z],
                std::array::from_fn(|i| origin[i].as_i64().unwrap() as i32)
            );
            *actor_facing = crate::sim::movement::FacingClass::new(heading, 0);
            actor.barrel_facing = Some(crate::sim::movement::FacingClass::new(heading, 0));
            let source = FireSource::of_entity(actor, *actor_facing, actor_target);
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
                row["burst_index"].as_u64().unwrap() as i32,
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
