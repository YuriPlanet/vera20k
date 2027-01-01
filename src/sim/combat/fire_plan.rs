//! The decidable `Fire` (RFC 0001 section 9 "Decidable `Fire`", appendix
//! 4.3, tier preview): a module answers a shot plan, a list of
//! `ProjectileSpec`s, and FireAt launches those bullets in place of its own.
//!
//! Decision point: `TechnoClass::FireAt @ 0x006FDD50` once its launch math
//! has a solution (`fireat_launch`, `0x006FE663..0x006FEA52`) and its bullet
//! payload is built, just before `BulletClass::Fire @ 0x006FF014`
//! (`emit_admitted_fire`). Every Scenario draw of the shot (scatter, the
//! radial index, the bullet id) has happened by then, so a plan moves no
//! random stream. Not asked: a shot without a launch solution (it fails, and
//! the tail runs as for any failed launch), the arms that make no bullet
//! (`Suicide=`, Sonic, Spawner, Drain, DiskLaser) and `LimboLaunch=`
//! weapons, whose bullet carries the firer (Parasite).
//!
//! The first link gets the native shot as one entry: its projectile type,
//! weapon −1, target 0, data 0, offset 0. An unanswered chain fires
//! natively. An answered plan launches each valid entry, in order:
//! - `projectile_type`: a BulletType ID; its own flight arm, guidance and
//!   collision apply ([`super::projectile_delivery`]).
//! - `weapon`: −1 is the shot's own weapon and payload (damage after every
//!   firing multiplier, a Prism support bonus, Ares range); another ID fires
//!   that weapon's `Damage=`, warhead and `Bright=`.
//! - `target`: 0 is the shot's target; an object or cell reference retargets.
//! - `origin`: an offset from the native launch position, or absolute with
//!   flag bit 0.
//! - `data`: the bullet's `Data0`/`Data1` from launch.
//!
//! An entry equal to the native one (same type, target 0, no offset) flies
//! exactly as the native bullet: same velocity and speed (with another weapon
//! only the payload differs). Any other entry takes FireAt's scalar launch
//! (`fireat_launch`) from its origin to its target's coordinate at its
//! weapon's `GetSpeed` (`weapon_launch_speed`), without the radial fan, the
//! lead, the launch scatter, the Lobber high root or the building pitch; an
//! entry without a ballistic solution is skipped. The first entry that makes
//! a bullet takes the shot's bullet id, later entries new ones, also when
//! Fire refused that first bullet. Entries naming no BulletType, no weapon
//! with a warhead, or a gone object are skipped.
//!
//! The rest of the shot is unchanged, a plan or none (RFC 9): the occupant
//! advance, recoil, particle systems, railgun line damage and laser, bolt,
//! beam and wave effects (still toward the native target), burst, ROF and
//! rearm, report, muzzle anim, ammo, RevealOnFire and the FireAt tail. The
//! shot's bullet for the rest of FireAt (the Unit Scalable enrolment, an
//! aircraft's drop velocity) is the plan's first launched bullet, or none.
//! The delivered `Fire` has `projectile` 0; `AttackedBy` is raised once per
//! launched bullet whose target is an object.

use vera20k_wasm_ext_abi::decide::ProjectileSpec;
use vera20k_wasm_ext_abi::triggers::EVENT_FIRE;

use super::projectile_delivery::classify_projectile_type;
use super::{FiredBullet, TargetKind};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::projectiles::forget_module_projectile;
use crate::sim::ext_modules::projectiles::module_projectile_data;
use crate::sim::ext_modules::projectiles::{SpecTarget, spec_target};
use crate::sim::ext_modules::{DecideAsk, Decided, ModuleEvent};
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::projectile::launch::{
    FireAtLaunch, LaunchSpeedProjectile, fireat_launch, fireat_launch_distance, weapon_launch_speed,
};
use crate::sim::projectile::{ProjectileCoord, ProjectileTarget, ProjectileVelocity};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::Simulation;

/// The native shot a `Fire` decision is about.
#[derive(Clone, Copy)]
pub(super) struct NativeShot<'a> {
    pub(super) shooter: u64,
    pub(super) target: TargetKind,
    pub(super) target_cell: (u16, u16),
    /// The weapon slot.
    pub(super) slot: i64,
    pub(super) weapon: &'a WeaponType,
    pub(super) weapon_name: &'a str,
    /// The id `CreateBullet` took for the native bullet.
    pub(super) bullet_id: u64,
    pub(super) bullet: FiredBullet,
}

/// One launched plan bullet and its target object (0 for a cell).
pub(super) type PlanBullet = (u64, u64);

/// `Fire` for `shot` (module docs): the request, `None` without a decider
/// ([`fire_plan`]).
pub(super) fn fire_plan_ask(
    trigger_runtime: &TriggerRuntime,
    interner: &StringInterner,
    rules: &RuleSet,
    shot: &NativeShot<'_>,
) -> Option<DecideAsk<'static>> {
    if !trigger_runtime.module_decides(EVENT_FIRE) || shot.weapon.limbo_launch {
        return None;
    }
    let index = |found: Option<u32>| found.map_or(-1, |index| index as i32);
    let weapon = index(rules.weapon_index(shot.weapon_name));
    let warhead = index(rules.warhead_index(interner.resolve(shot.bullet.payload.warhead)));
    let projectile_type = index(
        shot.bullet
            .payload
            .projectile_type()
            .and_then(|id| rules.projectile_index(interner.resolve(id))),
    );
    let native = ProjectileSpec {
        projectile_type,
        weapon: -1,
        ..ProjectileSpec::default()
    };
    let event = ModuleEvent {
        other: match shot.target {
            TargetKind::Entity(id) => id,
            TargetKind::Cell(..) => 0,
        },
        cell: Some(shot.target_cell),
        value: shot.slot,
        id: weapon,
        weapon,
        warhead,
        projectile_type,
        ..ModuleEvent::new(EVENT_FIRE, shot.shooter)
    };
    Some(DecideAsk::new(event, 1, Some).with_area(native.to_bytes().to_vec()))
}

/// The shot plan `Fire`'s answer `decided` gives; `None` fires natively.
pub(super) fn fire_plan(decided: Decided) -> Option<Vec<ProjectileSpec>> {
    let count = decided.answer?;
    let area = decided.area;
    Some(
        (0..usize::try_from(count).ok()?)
            .filter_map(|i| ProjectileSpec::from_bytes(area.get(i * ProjectileSpec::SIZE..)?))
            .collect(),
    )
}

/// Launches `plan` in place of `shot`'s bullet (module docs), in order.
pub(super) fn launch_fire_plan(
    world: &mut Simulation,
    rules: &RuleSet,
    shot: &NativeShot<'_>,
    plan: &[ProjectileSpec],
) -> Vec<PlanBullet> {
    let native_type = shot.bullet.payload.projectile_type();
    let mut launched = Vec::with_capacity(plan.len());
    // The shot's bullet id, until an entry's bullet takes it.
    let mut shot_bullet_id = Some(shot.bullet_id);
    for spec in plan {
        let Some(kind) = u32::try_from(spec.projectile_type)
            .ok()
            .and_then(|id| rules.projectile_at(id))
        else {
            continue;
        };
        let type_id = world.interner.intern(&kind.id);
        let (weapon, payload) = match spec.weapon {
            -1 => (
                shot.weapon,
                shot.bullet.payload.with_projectile_type(Some(type_id)),
            ),
            id => {
                let Some(weapon) = u32::try_from(id).ok().and_then(|id| rules.weapon_at(id)) else {
                    continue;
                };
                let Some(warhead) = rules.weapon_warhead(weapon) else {
                    continue;
                };
                let payload = crate::sim::projectile::ProjectilePayload::new(
                    weapon.damage,
                    world.interner.intern(&warhead.id),
                    Some(type_id),
                    weapon.bright,
                )
                .with_installed_weapon(Some(world.interner.intern(&weapon.id)));
                (weapon, payload)
            }
        };
        let target = match spec_target(spec.target) {
            None if spec.target == 0 => Some(shot.bullet.target),
            None => None,
            Some(SpecTarget::Object(id)) => world
                .substrate
                .entities
                .get(id)
                .is_some()
                .then_some(ProjectileTarget::Entity(id)),
            Some(SpecTarget::Cell(x, y)) => Some(ProjectileTarget::looked_up_cell(
                world.map.resolved_terrain.as_ref(),
                x,
                y,
            )),
        };
        let Some(target) = target else {
            continue;
        };
        let absolute = spec.flags & ProjectileSpec::ABSOLUTE_ORIGIN != 0;
        let origin = if absolute {
            ProjectileCoord::new(spec.origin[0], spec.origin[1], spec.origin[2])
        } else {
            let native = shot.bullet.origin;
            ProjectileCoord::new(
                native.x.wrapping_add(spec.origin[0]),
                native.y.wrapping_add(spec.origin[1]),
                native.z.wrapping_add(spec.origin[2]),
            )
        };
        let as_native =
            Some(type_id) == native_type && spec.target == 0 && !absolute && spec.origin == [0; 3];
        let bullet = if as_native {
            FiredBullet {
                payload,
                ..shot.bullet
            }
        } else {
            match planned_bullet(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                &world.session,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                rules,
                shot.shooter,
                weapon.speed,
                kind,
                target,
                payload,
                origin,
            ) {
                Some(bullet) => FiredBullet {
                    native_unique_id: shot.bullet.native_unique_id,
                    ..bullet
                },
                None => continue,
            }
        };
        // The first entry that makes a bullet takes the shot's bullet id
        // (`CreateBullet` already spent it); later entries take their own,
        // also after Fire refused that first bullet: an Ares firestorm burns
        // it and UnInits it (`1001A940`, hook `0x4688BD`), and it keeps the
        // id until the frame's late delete (`0x00725C70`).
        let (bullet_id, bullet) = match shot_bullet_id.take() {
            Some(id) => (id, bullet),
            None => {
                let id = world.substrate.allocate_stable_id();
                let native_unique_id = next_native_runtime_id(&mut world.native_unique_ids);
                (
                    id,
                    FiredBullet {
                        native_unique_id,
                        ..bullet
                    },
                )
            }
        };
        module_projectile_data(
            &mut world.ext_modules,
            world.session.binary_frame(),
            bullet_id,
            spec.data,
        );
        let admitted =
            super::admit_fired_bullet(world, rules, weapon.range_leptons, bullet_id, bullet, true);
        if !admitted || world.projectiles.get(bullet_id).is_none() {
            forget_module_projectile(&mut world.ext_modules, bullet_id);
            if !admitted {
                continue;
            }
        }
        let target_object = match target {
            ProjectileTarget::Entity(id) => id,
            _ => 0,
        };
        launched.push((bullet_id, target_object));
    }
    launched
}

/// A plan entry that is not the native bullet, or a module's
/// `CreateProjectile`: FireAt's scalar launch from `origin` to `target` at
/// weapon speed `max_speed` (module docs). `None` without a target
/// coordinate or a ballistic solution. The caller sets the bullet's
/// `native_unique_id`.
#[allow(clippy::too_many_arguments)]
pub(super) fn planned_bullet(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    source: u64,
    max_speed: i32,
    kind: &crate::rules::projectile_type::ProjectileType,
    target: ProjectileTarget,
    payload: crate::sim::projectile::ProjectilePayload,
    origin: ProjectileCoord,
) -> Option<FiredBullet> {
    // `launched` reads the target coordinate Fire keeps (vt+0x58).
    let aim = FiredBullet::launched(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        0,
        source,
        target,
        payload,
        max_speed,
        origin,
        ProjectileVelocity::new(0, 0, 0),
    )?
    .target_position;
    let delivery = classify_projectile_type(kind, max_speed, rules);
    let speed = weapon_launch_speed(
        max_speed,
        Some(LaunchSpeedProjectile {
            rot: kind.rot,
            floater: kind.floater,
            gravity: kind.gravity(rules.phobos()),
        }),
        rules.general.gravity,
        fireat_launch_distance(origin, aim, session.map_exceeds_original_size()),
    );
    let launch = fireat_launch(FireAtLaunch {
        delta: ProjectileCoord::new(
            aim.x.wrapping_sub(origin.x),
            aim.y.wrapping_sub(origin.y),
            aim.z.wrapping_sub(origin.z),
        ),
        speed,
        vertical: delivery.vertical.is_some(),
        homing: delivery.guidance.is_some(),
        heading: None,
        radial_segments: 0,
        radial_index: 0,
        body_heading: 0,
        arcing: delivery.ballistic,
        gravity: crate::sim::projectile::projectile_gravity(
            rules.general.gravity,
            delivery.collision.gravity(),
            delivery.collision.floater,
        ),
        high_root: false,
        voxel_downward: None,
        building_pitch_height: None,
    })?;
    let mut bullet = FiredBullet::launched(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        0,
        source,
        target,
        payload,
        max_speed,
        origin,
        launch.velocity,
    )?;
    // FireAt keeps its scalar speed for an unguided bullet.
    if delivery.guidance.is_none() {
        bullet.speed = launch.speed.clamp(0, i32::from(u16::MAX)) as u16;
    }
    Some(bullet)
}
