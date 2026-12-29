//! The BulletType facts a shot carries ([`ProjectileDelivery`]) and the
//! admission of a fired Bullet into the world ([`admit_fired_bullet`]).

use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::ares_firestorm::ares_fire_at_firestorm;
use crate::sim::ares_firestorm::ares_inviso_firestorm;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::effective_shared_cell_dummy;

/// Fire 468A49 dispatches target WhatAmI (+2C); Aircraft's 41C180
/// returns 2 and selects zero Arm independently of current altitude/layer.
pub(super) fn projectile_arm_delay(
    arm: i32,
    target: ProjectileTarget,
    entities: &EntityStore,
) -> i32 {
    if matches!(target, ProjectileTarget::Entity(id)
        if entities.get(id).is_some_and(|entity| entity.category().is_aircraft()))
    {
        0
    } else {
        arm
    }
}

/// The BulletType facts FireAt and `BulletClass::Fire` read for one shot.
/// Every shot is a bullet; `Inviso=` places it at its target. Detonation
/// still follows the common AI admission, including its Arm-gated proximity
/// fuse (SQDJUMP has Arm=2); `fire_inviso` does not bypass that timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ProjectileDelivery {
    arm_frames: i32,
    tracks_target: bool,
    pub(super) collision: ProjectileCollisionPolicy,
    pub(super) ballistic: bool,
    /// `Vertical=` (`BulletTypeClass+0x2C0`) selects the third
    /// `BulletClass::AI` arm. Carries `DetonationAltitude=` (`+0x2BC`).
    pub(super) vertical: Option<i32>,
    /// `BulletTypeClass::Acceleration` (`+0x2D0`), constructor default 3.
    acceleration: i32,
    /// `Inaccurate= && Arcing=` — the launch-time scatter gate at
    /// `TechnoClass::FireAt 0x006FE67D`/`0x006FE68B`. `Some(true)` takes
    /// the range-scaled flak arm, `Some(false)` the plain arm.
    pub(super) launch_scatter_is_flak: Option<bool>,
    pub(super) guidance: Option<ProjectileGuidance>,
    /// `Inviso=` (`+0x29E`): `BulletClass::Fire` places the bullet on its
    /// target with no speed (`0x004688B7..0x00468A39`).
    pub(super) inviso: bool,
}

/// VERA-internal: a weapon naming no BulletType, or one that does not
/// resolve, never occurs in retail rules (native would dereference NULL at
/// `0x006FE55D`). Such a shot is fired as a default BulletType with
/// `Inviso=yes`, so fixtures land in the firing frame like the small-arms shots
/// they stand for; its detonation takes no scatter or cluster draws.
fn missing_projectile_fallback() -> &'static crate::rules::projectile_type::ProjectileType {
    static FALLBACK: std::sync::OnceLock<crate::rules::projectile_type::ProjectileType> =
        std::sync::OnceLock::new();
    FALLBACK.get_or_init(|| {
        let ini = crate::rules::ini_parser::IniFile::from_str("[MissingBulletType]\nInviso=yes\n");
        crate::rules::projectile_type::ProjectileType::from_ini_section(
            "MissingBulletType",
            ini.section("MissingBulletType").expect("fallback section"),
            None,
        )
    })
}

/// The BulletType a shot of `weapon` carries: its `Projectile=`, or
/// [`missing_projectile_fallback`] for one naming none.
pub(super) fn bullet_type<'r>(
    weapon: &crate::rules::weapon_type::WeaponType,
    rules: &'r RuleSet,
) -> &'r crate::rules::projectile_type::ProjectileType {
    rules
        .weapon_projectile(weapon)
        .unwrap_or_else(|| missing_projectile_fallback())
}

/// The BulletType facts a weapon's shot is fired with, and its flight arm.
///
/// gamemd-derived: `BulletClass::AI @ 0x004666E0` has exactly two branches,
/// keyed on `ROT < 1`; the non-homing arm then splits on `Vertical` (`+0x2C0`).
/// `Arcing`, `SubjectToCliffs`, `SubjectToElevation`, `SubjectToWalls`,
/// `Proximity`, `FlakScatter`, `Inviso` and `Cluster` never select an arm —
/// they are launch-time, collision-probe or detonation-time keys — so only
/// `ROT` and `Vertical` pick a flight model.
///
/// Evidence-backed exclusions (verified 2026-09-03, exhaustive over the direct
/// `[base + displacement]` operand forms via `search_instructions`) — these keys
/// must NOT divert a shot off authoritative flight, because native never reads
/// them in the flight loop at all:
/// - `Bouncy=` (`+0x2A7`) is read by `BulletTypeClass::ComputeCRC @
///   0x0046C560` (`0x0046C632`), but the bounded direct-displacement scan found
///   no runtime gameplay read. The apparent hits at `0x0070D2D2`/`0x0070D2EE`
///   are `TechnoTypeClass+0x2A7` behind `VeterancyClass::IsVeteran/IsElite`.
///   Stock `[Lobbed]` (the dog discus) is therefore an ordinary `Arcing` shell.
/// - `Proximity=` (`+0x29F`) is likewise read by `BulletTypeClass::ComputeCRC
///   @ 0x0046C560` (`0x0046C5C2`); the bounded direct-displacement scan found no
///   runtime gameplay read. The apparent `0x00702BC0` hits are
///   `TechnoTypeClass+0x29F` behind the same veterancy pattern.
/// - `SubjectToCliffs=` (`+0x296`) is consumed only by the AI collision probe
///   `FUN_00468BB0 @ 0x00468BEC`, and `SubjectToElevation=` (`+0x297`) only by
///   `TechnoClass::InRange @ 0x006F72EF`/`0x006F7459` — a targeting key, not a
///   flight key.
/// - `VeryHigh=` (`+0x299`) is read only as a `HomingTrack` argument on the
///   `ROT >= 1` arm, so `VeryHigh` with `ROT <= 0` is unreachable; the one
///   stock user `[ChemMissile]` has `ROT=4`.
/// - `Degenerates=` (`+0x2A6`) IS live code — `BulletClass::AI 0x00467C86`
///   decrements the bullet's damage on every non-detonating frame while it
///   exceeds 5. The live Bullet AI reads this flag from its retained type;
///   unchanged stock `rulesmd.ini` has zero users, but map overrides can enable it.
/// - `Elasticity=` (`+0x2C8`) is live in the ARM B reflection block but has
///   zero stock projectile users (the `[PIECE]`/`[TIRE]` hits are VoxelAnims).
///
/// `BulletClass::Fire` takes the second scatter site, for an `Inviso` and
/// `FlakScatter` bullet ([`inviso_fire_placement`]).
///
/// Ordinary `ROT < 1, Vertical = no` AI subtracts gravity every visit
/// (467402..467429), independently of `Arcing`. Production gives all such
/// persistent shots the ordinary gravity/collision arm. Scalar FireAt math
/// retains binary64 velocity; upstream FLH/pivot and homing producers remain
/// explicitly bounded in their owners.
pub(super) fn classify_projectile_delivery(
    weapon: &crate::rules::weapon_type::WeaponType,
    rules: &RuleSet,
) -> ProjectileDelivery {
    classify_projectile_type(bullet_type(weapon, rules), weapon.speed, rules)
}

pub(super) fn classify_projectile_type(
    projectile: &crate::rules::projectile_type::ProjectileType,
    max_speed: i32,
    rules: &RuleSet,
) -> ProjectileDelivery {
    // `BulletClass::AI @ 0x004666E0` selects an arm exactly twice: `ROT < 1` at
    // `0x004668D1`, then `Vertical` (`+0x2C0`) at `0x004671D0`. Nothing else
    // participates.
    let ballistic = projectile.arcing;
    ProjectileDelivery {
        inviso: projectile.inviso,
        arm_frames: projectile.arm,
        tracks_target: projectile.rot > 0,
        collision: ProjectileCollisionPolicy {
            level: projectile.level,
            subject_to_walls: projectile.subject_to_walls,
            native_cell_collision: projectile.rot <= 0 && !projectile.vertical,
            dropping: projectile.dropping,
            subject_to_cliffs: projectile.subject_to_cliffs,
            flak_scatter: projectile.flak_scatter,
            anti_air: projectile.aa,
            airburst: projectile.airburst,
            explodes_airburst: Some(projectile.airburst_arm(rules.phobos())),
            inaccurate: projectile.inaccurate,
            floater: projectile.floater,
            gravity: projectile.gravity(rules.phobos()),
            elasticity_bits: projectile.elasticity.to_bits(),
            arcing: projectile.arcing,
            subject_to_solid: rules.ares() && projectile.bullet_type_ext.subject_to_solid,
        },
        ballistic,
        vertical: projectile
            .vertical
            .then_some(projectile.detonation_altitude),
        acceleration: projectile.acceleration,
        // `0x006FE67D`/`0x006FE68B`: the outer gate is `Inaccurate && Arcing`.
        // Inside, `FlakScatter && !Inviso` takes the range-scaled arm at
        // `0x006FE6AD` and everything else the plain arm at `0x006FE7FE`.
        launch_scatter_is_flak: (projectile.inaccurate && projectile.arcing)
            .then_some(projectile.flak_scatter && !projectile.inviso),
        guidance: (projectile.rot > 0).then_some(ProjectileGuidance {
            rot: projectile.rot,
            missile_rot_var: crate::util::native_x87::NativeF64Bits::from_bits(
                rules.general.missile_rot_var.to_bits(),
            ),
            course_lock_duration: projectile.course_lock_duration,
            course_frames: 0,
            course_locked: true,
            very_high: projectile.very_high,
            max_speed,
            acceleration: projectile.acceleration,
            closing_frames: 0,
            closing_accumulator_bits: 0,
        }),
    }
}

/// One bullet as `BulletClass::Construct @ 0x004664C0` builds it and its
/// launch, `BulletClass::Fire @ 0x00468670` (vt+0x1F0), places it, whoever
/// fires it: FireAt, a silo's nuclear missile (`0x0044CAED`), the warhead
/// `NukeMaker=` drops (`0x0046B408`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FiredBullet {
    /// The AbstractClass identity the constructor took.
    pub(super) native_unique_id: i32,
    /// Construct's owner (`+0xB0`).
    pub(super) source_id: u64,
    /// Construct's target (`+0x10C`).
    pub(super) target: ProjectileTarget,
    /// The target coordinate Fire keeps (`+0x140`), also a guided bullet's
    /// fuse reference.
    pub(super) target_position: ProjectileCoord,
    pub(super) payload: ProjectilePayload,
    /// Construct's speed (`+0x110`): the ceiling of a Vertical or guided
    /// flight.
    pub(super) max_speed: i32,
    /// Fire's coordinate and velocity.
    pub(super) origin: ProjectileCoord,
    pub(super) velocity: crate::sim::projectile::ProjectileVelocity,
    /// The current speed.
    pub(super) speed: u16,
    /// The OnBridge byte an `Inviso=` bullet takes: FireAt copies it from the
    /// Object its caller targeted (`0x006FF08B..0x006FF0B0`, the entry local
    /// `[ESP+0x84]`), which AreaFire's own-cell retarget does not replace.
    /// Other launchers take their target's.
    pub(super) target_on_bridge: bool,
    /// Ares's superweapon type on the bullet (BulletExt NukeSW), which the
    /// silo's missile and NukeMaker's warhead carry: NukeMaker's hook
    /// `0x46B423` (`10036930`) writes it after CreateBullet and before the
    /// bullet's Fire. Admission stores it with the bullet; nothing Fire runs
    /// reads it.
    pub(super) ares_nuke_sw: Option<crate::sim::intern::InternedId>,
}

/// An Object target's OnBridge (`+0x8C`); `false` for anything else.
pub(super) fn target_on_bridge(
    entities: &crate::sim::entity_store::EntityStore,
    target: ProjectileTarget,
) -> bool {
    match target {
        ProjectileTarget::Entity(id) => entities.on_bridge(id),
        _ => false,
    }
}

impl FiredBullet {
    /// A bullet `BulletClass::Fire` launches from `origin` at `velocity` and
    /// that moves at the velocity's magnitude, as the silo's missile and
    /// NukeMaker's warhead do (FireAt keeps its own launch speed and its own
    /// read of the aim). Fire keeps the target's vt+0x58 (`0x00468707`, into
    /// `+0x140`): a cell's aim, raised over a structural bridge deck
    /// ([`cell_target_coord`]), the shared dummy cell's, or an object's
    /// GetCoords (Object vt+0x58 forwards vt+0x48). `None` for a missing
    /// target, which native dereferences.
    ///
    /// [`cell_target_coord`]: crate::sim::projectile::cell_target_coord
    pub(crate) fn launched(
        entities: &crate::sim::entity_store::EntityStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        rules: &RuleSet,
        native_unique_id: i32,
        source_id: u64,
        target: ProjectileTarget,
        payload: ProjectilePayload,
        max_speed: i32,
        origin: ProjectileCoord,
        velocity: crate::sim::projectile::ProjectileVelocity,
    ) -> Option<Self> {
        let target_position = aim_position(
            entities,
            terrain_objects,
            resolved_terrain,
            shared_cell_dummy,
            target,
        )?;
        // Direct callers hand Fire a pre-Fire vector; FireAt's own launch
        // path already passes through the same numeric owner. Nuclear stock
        // types have ROT=0; Execute96's ChemMissile has ROT=4 and requires it.
        let velocity = if payload
            .projectile_type()
            .and_then(|id| interner.projectile_type(id, rules))
            .is_some_and(|projectile| projectile.rot > 0)
        {
            crate::sim::projectile::launch::bullet_fire_homing_velocity(velocity)
        } else {
            velocity
        };
        Some(Self {
            native_unique_id,
            source_id,
            target,
            target_position,
            payload,
            max_speed,
            origin,
            velocity,
            speed: crate::sim::projectile::projectile_velocity_magnitude(velocity)
                .clamp(0.0, f64::from(u16::MAX)) as u16,
            target_on_bridge: target_on_bridge(entities, target),
            ares_nuke_sw: None,
        })
    }

    /// The bullet carrying Ares's superweapon type (BulletExt NukeSW).
    pub(crate) fn with_ares_nuke_sw(
        self,
        ares_nuke_sw: Option<crate::sim::intern::InternedId>,
    ) -> Self {
        Self {
            ares_nuke_sw,
            ..self
        }
    }
}

impl ProjectileDelivery {
    /// The spawn of `bullet`, a bullet of this delivery's BulletType
    /// (`projectile_type`, absent for a weapon naming none).
    fn spawn(
        &self,
        entities: &EntityStore,
        rules: &RuleSet,
        projectile_type: Option<&crate::rules::projectile_type::ProjectileType>,
        bullet: FiredBullet,
    ) -> ProjectileSpawn {
        let guidance = self.guidance.map(|guidance| ProjectileGuidance {
            max_speed: bullet.max_speed,
            ..guidance
        });
        ProjectileSpawn {
            native_unique_id: bullet.native_unique_id,
            line_trail: projectile_type.and_then(|kind| {
                crate::sim::projectile::ProjectileLineTrail::from_type(
                    kind,
                    rules.general.line_trail_color_override,
                )
            }),
            flat: projectile_type.is_some_and(|projectile| projectile.flat),
            source_id: bullet.source_id,
            origin: bullet.origin,
            target: bullet.target,
            initial_target_position: bullet.target_position,
            payload: bullet.payload,
            speed_leptons_per_frame: bullet.speed,
            velocity: bullet.velocity,
            trajectory: match self.vertical {
                Some(detonation_altitude) => ProjectileTrajectory::Vertical {
                    detonation_altitude,
                    acceleration: self.acceleration,
                    max_speed: bullet.max_speed,
                },
                None if self.ballistic || guidance.is_none() => ProjectileTrajectory::Ballistic,
                None => ProjectileTrajectory::Straight,
            },
            guidance,
            visual: projectile_type.map_or(ProjectileVisualState::new(0, 0, 0), |projectile| {
                ProjectileVisualState::new(
                    projectile.anim_low as u8,
                    projectile.anim_high as u8,
                    projectile.anim_rate as u8,
                )
            }),
            arm_frames: projectile_arm_delay(self.arm_frames, bullet.target, entities),
            fuse_frames: None,
            // AI 467C0C calls Check for ROT>0 or Ranged even when
            // Dropping later suppresses detector-only admission.
            ranged_fuse: self.tracks_target
                || projectile_type.is_some_and(|projectile| projectile.ranged),
            tracks_target: self.tracks_target,
            target_expiry: TargetExpiryPolicy::DetonateAtLastKnown,
            collision: self.collision,
        }
    }
}

/// The target coordinate `BulletClass::Fire` keeps (vt+0x58) for `target`;
/// `None` for a gone object or no target.
pub(super) fn aim_position(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    target: ProjectileTarget,
) -> Option<ProjectileCoord> {
    Some(match target {
        ProjectileTarget::Cell { rx, ry } => {
            crate::sim::projectile::cell_target_coord(terrain, rx, ry)
        }
        ProjectileTarget::DummyCell => crate::sim::projectile::dummy_cell_target_coord(
            &effective_shared_cell_dummy(terrain, shared_cell_dummy),
        ),
        ProjectileTarget::Entity(id) => {
            let (entity, status) = entities.get_with_status(id)?;
            let coords = crate::sim::movement::ground_pose::object_get_coords(
                entity,
                status.on_bridge(),
                terrain,
            );
            ProjectileCoord::new(coords.x, coords.y, coords.z)
        }
        // Terrain+58 (410540) forwards Object+48 (5F65A0).
        ProjectileTarget::Terrain(id) => terrain_objects.objects().get(&id)?.world_coord(),
        ProjectileTarget::None => return None,
    })
}

/// Admit `bullet`, fired by a weapon of `weapon_range` leptons, as `bullet_id`. Fire
/// Unlimbos it at its coordinate, which appends it to the Logic vector
/// (`0x005F5040`): it takes its first AI later in this frame's pass. An
/// `Inviso=` bullet then stands on its placement ([`inviso_fire_placement`],
/// [`ProjectileStore::fire_inviso`]) with [`FiredBullet::target_on_bridge`].
///
/// [`ProjectileStore::fire_inviso`]: crate::sim::projectile::ProjectileStore::fire_inviso
///
/// `techno_fire` marks TechnoClass::Fire's own shot, whose Ares
/// TechnoClass_Fire_FSW (`10024C00`, hooks `0x6FF008` and `0x6FF860`) runs
/// between the construction and BulletClass::Fire
/// ([`ares_fire_at_firestorm`]). False when BulletClass::Fire refuses: a
/// firestorm wall burnt the `Inviso=` bullet (Ares `1001A940` UnInits it, so
/// Fire answers its cleared IsAlive, `0x00468B5D`), and FireAt's shot resumes as
/// a failed launch (`0x006FF01E`).
pub(crate) fn admit_fired_bullet(
    world: &mut Simulation,
    rules: &RuleSet,
    weapon_range: i32,
    bullet_id: u64,
    bullet: FiredBullet,
    techno_fire: bool,
) -> bool {
    let projectile_type = bullet
        .payload
        .projectile_type()
        .and_then(|id| world.interner.projectile_type(id, rules));
    let delivery = classify_projectile_type(
        projectile_type.unwrap_or_else(|| missing_projectile_fallback()),
        bullet.max_speed,
        rules,
    );
    let spawn = delivery.spawn(&world.substrate.entities, rules, projectile_type, bullet);
    world.admit_projectile(bullet_id, spawn);
    #[cfg(all(test,tests_sim_world_p_s))]
    if let Some(mode)=crate::sim::world::spatial_compute::native_flight_trace_mode_for_test() {
        eprintln!("spatial_flight_native_admit mode={} frame={} bullet={} source={} target={:?} origin={:?} aim={:?} velocity={:?} speed={} inviso={} ranged={} represented={}",
            mode.label(),world.session.binary_frame(),bullet_id,spawn.source_id,spawn.target,
            spawn.origin,spawn.initial_target_position,spawn.velocity,spawn.speed_leptons_per_frame,
            delivery.inviso,spawn.ranged_fuse,world.projectiles.get(bullet_id).is_some());
    }
    if let Some(sw_type) = bullet.ares_nuke_sw {
        world.projectiles.set_ares_nuke_sw(bullet_id, Some(sw_type));
    }
    world.unlimbo_alpha_shape(bullet_id, crate::sim::world::ObjectKind::Projectile, rules);
    Simulation::construct_bullet_scheme(
        &world.interner,
        &world.substrate,
        &world.houses,
        &mut world.projectiles,
        bullet_id,
        rules,
    );
    #[cfg(any(test, feature = "test-support"))]
    if let Some(fixture) = world.receiver_fixture.as_mut() {
        fixture
            .admitted_spawns
            .push((bullet_id, delivery.inviso, spawn));
    }
    if rules.ares() && techno_fire {
        ares_fire_at_firestorm(
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            &mut world.projectiles,
            world.map.resolved_terrain.as_ref(),
            &world.ares_firestorm,
            bullet_id,
            bullet.origin,
            bullet.target_position,
            rules,
        );
    }
    // Wasm module `Launch` (RFC 0001 section 9): a flying bullet, once
    // launched; an `Inviso=` one does not fly.
    if !delivery.inviso && world.projectiles.get(bullet_id).is_some() {
        let now = world.session.binary_frame();
        if let Some(ask) = crate::sim::ext_modules::projectiles::projectile_launch_ask(
            &world.trigger_runtime,
            &mut world.ext_modules,
            &world.projectiles,
            &world.substrate.entities,
            &world.interner,
            now,
            rules,
            bullet_id,
        ) {
            let decided = world.decide(rules, ask);
            crate::sim::ext_modules::projectiles::projectile_launched(
                &mut world.ext_modules,
                &world.projectiles,
                now,
                bullet_id,
                decided,
            );
        }
    }
    if delivery.inviso {
        let on_bridge = bullet.target_on_bridge;
        let placement = inviso_fire_placement(
            &mut world.scenario_rng,
            rules,
            delivery.collision.flak_scatter,
            weapon_range,
            projectile_type.unwrap_or_else(|| missing_projectile_fallback()),
            bullet.origin,
            bullet.target_position,
        );
        // Ares 1001A940 (hook 0x4688BD): a firestorm wall on the way burns
        // the bullet before the obstacle walk.
        let placement = if rules.ares() {
            if ares_inviso_firestorm(
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &world.object_placement_scope,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.map,
                &mut world.dirty_cells,
                &world.ares_firestorm,
                &mut world.alpha_shapes,
                bullet_id,
                placement,
                rules,
            ) {
                world.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
                return false;
            }
            ares_inviso_obstacle(
                &world.substrate.occupancy,
                &world.substrate.entities,
                &world.interner,
                &world.house_alliances,
                &world.projectiles,
                world.map.resolved_terrain.as_ref(),
                world.map.overlay_grid.as_ref(),
                bullet_id,
                placement,
                rules,
            )
        } else {
            placement
        };
        world
            .projectiles
            .fire_inviso(bullet_id, placement, on_bridge);
    }
    // An Ares firestorm wall may have taken the bullet as its target.
    let target = world
        .projectiles
        .get(bullet_id)
        .map_or(bullet.target, |live| live.target());
    crate::sim::world::announce_incoming(
        &mut world.substrate.call_follow_ups,
        &world.trigger_runtime,
        bullet_id,
        target,
        bullet.source_id,
    );
    true
}

/// SpawnShrapnel's Fire of an Ares child, which holds its shrapnel
/// weapon (`1001ABF0`, hooks `0x46A5B2`/`0x46AA27`): a `FlakScatter=`
/// Inviso child takes Fire's flak placement with that weapon's `Range=`
/// ([`inviso_fire_placement`]): stock two Scenario draws, Phobos three.
pub(crate) fn ares_shrapnel_flak_placement(
    interner: &StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    projectiles: &ProjectileStore,
    bullet_id: u64,
    placement: ProjectileCoord,
    rules: &RuleSet,
) -> ProjectileCoord {
    let Some(bullet) = projectiles.get(bullet_id) else {
        return placement;
    };
    let origin = bullet.position();
    let payload = bullet.payload();
    let projectile_type = payload
        .projectile_type()
        .and_then(|id| interner.projectile_type(id, rules));
    let flak_scatter = projectile_type.is_some_and(|kind| kind.flak_scatter);
    let Some(weapon) = payload
        .installed_weapon()
        .and_then(|id| interner.weapon_type(id, rules))
    else {
        return placement;
    };
    inviso_fire_placement(
        &mut *rng,
        rules,
        flak_scatter,
        weapon.range_leptons,
        projectile_type.unwrap_or_else(|| missing_projectile_fallback()),
        origin,
        placement,
    )
}

/// Ares `BulletClass_SetMovement_Obstacle @ 1001A940` (hook `0x4688BD`),
/// `BulletClass::Fire`'s Inviso arm: the bullet stands on the first
/// obstacle between the coordinate Fire was given (its Unlimbo location)
/// and `placement`, at that cell's GetCoords (vt+0x48), else on
/// `placement` (`FindFirstObstacle 1006E2B0`, with the bullet's Owner
/// and Target as GetObstacle's pSource/pTarget). Fire's original walk
/// result is overwritten (`0x0046897D`), so a game without Ares stands it
/// on `placement` even through a wall.
///
/// Its firestorm arm, which runs first, is
/// [`crate::sim::ares_firestorm::ares_inviso_firestorm`].
pub(crate) fn ares_inviso_obstacle(
    occupancy: &OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    projectiles: &ProjectileStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    bullet_id: u64,
    placement: ProjectileCoord,
    rules: &RuleSet,
) -> ProjectileCoord {
    use crate::sim::combat::line_of_fire::{
        CellBuildings, LineOfFireInputs, LineOfFireParties, LineOfFireShot,
        walk_line_for_blocking_cell,
    };
    let (Some(bullet), Some(terrain)) = (projectiles.get(bullet_id), resolved_terrain) else {
        return placement;
    };
    let projectile_type = bullet
        .payload()
        .projectile_type()
        .and_then(|id| interner.projectile_type(id, rules));
    let owner = entities.get(bullet.source_id());
    let point =
        |coord: ProjectileCoord| (i64::from(coord.x), i64::from(coord.y), i64::from(coord.z));
    walk_line_for_blocking_cell(
        point(bullet.position()),
        point(placement),
        LineOfFireShot::of(
            projectile_type,
            LineOfFireParties {
                firing_house: owner.map(|owner| owner.owner()),
                source_object: owner.map(|owner| owner.stable_id()),
                target_object: match bullet.target() {
                    crate::sim::projectile::ProjectileTarget::Entity(id) => Some(id),
                    _ => None,
                },
            },
            rules.ares(),
        ),
        rules,
        &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
        interner,
        &LineOfFireInputs {
            overlay_grid: overlays,
            overlay_registry: Some(rules.overlay_registry()),
            alliances: Some(alliances),
            buildings: Some(CellBuildings::of(occupancy, entities)),
        },
    )
    .map_or(placement, |cell| {
        let coord = cell.get_coords();
        ProjectileCoord::new(coord.x, coord.y, coord.z)
    })
}

/// `BulletClass::Fire`'s placement for its Inviso arm: the target coordinate
/// it kept (`+0x140`), which a `FlakScatter=` bullet first moves
/// (`0x00468734..0x004688A5`,
/// [`crate::sim::projectile::launch::bullet_fire_flak_placement`]: stock two
/// Scenario draws; Phobos `0x4687F8` adds the hook's float magnitude draw,
/// for three draws total). `weapon` is the bullet's WeaponType (`+0x130`,
/// which FireAt sets to its fired weapon at `0x006FE573`) and `origin` the
/// coordinate Fire was given.
/// SpawnShrapnel's Fire leaves its children on their target
/// (`Simulation::admit_projectile_spawns`), unless Ares gave them their
/// weapon (`Simulation::ares_shrapnel_flak_placement`).
/// The Scenario stream is the world's field (`util::forked`), written only
/// by a flak scatter's draws.
pub(super) fn inviso_fire_placement(
    scenario_rng: &mut crate::sim::rng::SimRng,
    rules: &RuleSet,
    flak_scatter: bool,
    weapon_range: i32,
    projectile_type: &crate::rules::projectile_type::ProjectileType,
    origin: ProjectileCoord,
    target: ProjectileCoord,
) -> ProjectileCoord {
    if !flak_scatter {
        return target;
    }
    let default_max = rules.combat_damage.ballistic_scatter;
    if rules.phobos() {
        let (min, max) = projectile_type.phobos_flak_scatter_bounds(default_max);
        crate::sim::projectile::launch::bullet_fire_flak_placement_phobos(
            origin,
            target,
            min,
            max,
            default_max,
            weapon_range,
            &mut *scenario_rng,
        )
    } else {
        crate::sim::projectile::launch::bullet_fire_flak_placement(
            origin,
            target,
            0,
            default_max,
            weapon_range,
            &mut *scenario_rng,
        )
    }
}
