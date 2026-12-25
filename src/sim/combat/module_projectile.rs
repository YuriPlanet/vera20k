// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! What a Wasm module does to a projectile (RFC 0001 appendix 5.3, 7.4):
//! `CreateProjectile`, `DetonateProjectile`, `RemoveProjectile` and the
//! write to `Target`.
//!
//! A created bullet takes the launch a `Fire` plan's entry takes
//! ([`super::fire_plan::planned_bullet`]) and the admission every bullet
//! takes ([`super::admit_fired_bullet`]), so its `Launch` decision, its
//! flight and its impact are a fired bullet's. It is no shot: nothing of
//! FireAt (ROF, ammo, report, muzzle effects, `Fire`) runs.
//!
//! The other three take a bullet in flight only: one in the turn order
//! whose detonation is not being committed. A bullet that has detonated or
//! was removed stays stored until the frame's late delete, and one that is
//! detonating belongs to its own impact.
//!
//! Nothing here takes the world: the module host commits a [`detonation`] and
//! retires a bullet, `Simulation::admit_module_projectile` admits a launch.

use vera20k_wasm_ext_abi::decide::ProjectileSpec;

use super::fire_plan::planned_bullet;
use super::projectile_delivery::{FiredBullet, aim_position};
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{RAD_NO_ATTACKER, TargetKind};
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::projectiles::{SpecTarget, spec_target};
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::{NativeUniqueIdCursor, next_native_runtime_id};
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileStore, ProjectileTarget,
};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::LogicVector;

/// Where `CreateProjectile` starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectileAnchor {
    Object(u64),
    Cell(u16, u16),
}

/// Whether a module may act on bullet `id` (module docs).
pub fn in_flight(projectiles: &ProjectileStore, logic: &LogicVector, id: u64) -> bool {
    projectiles.get(id).is_some() && logic.contains(id) && !projectiles.is_detonating(id)
}

/// `spec_target`'s reference as a live bullet target.
fn live_target(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    reference: i64,
) -> Option<ProjectileTarget> {
    match spec_target(reference)? {
        SpecTarget::Object(id) => entities
            .get_with_status(id)
            .is_some_and(|(_, status)| status.is_object_alive())
            .then_some(ProjectileTarget::Entity(id)),
        SpecTarget::Cell(x, y) => Some(ProjectileTarget::looked_up_cell(terrain, x, y)),
    }
}

/// `CreateProjectile`: the bullet of `spec` from `anchor`, credited to
/// `source`, at `speed` leptons per frame (0 for the weapon's own), and its
/// range, for the world caller to admit
/// (`Simulation::admit_module_projectile`). `None` without a BulletType, a
/// target, a speed or a ballistic solution.
pub(crate) fn launch(
    entities: &EntityStore,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    rules: &RuleSet,
    anchor: ProjectileAnchor,
    spec: &ProjectileSpec,
    source: Option<u64>,
    speed: i32,
) -> Option<(FiredBullet, i32)> {
    let kind = rules.projectile_at(u32::try_from(spec.projectile_type).ok()?)?;
    let weapon = match spec.weapon {
        -1 => None,
        id => Some(rules.weapon_at(u32::try_from(id).ok()?)?),
    };
    let speed = match speed {
        0 => weapon?.speed,
        speed => speed,
    };
    if speed <= 0 {
        return None;
    }
    let target = match (spec.target, anchor) {
        (0, ProjectileAnchor::Object(id)) => match entities.attack_target_of(id)? {
            TargetKind::Entity(id) => live_target(entities, terrain, id as i64)?,
            TargetKind::Cell(x, y) => ProjectileTarget::looked_up_cell(terrain, x, y),
        },
        (0, ProjectileAnchor::Cell(..)) => return None,
        (reference, _) => live_target(entities, terrain, reference)?,
    };
    let [x, y, z] = spec.origin;
    let origin = if spec.flags & ProjectileSpec::ABSOLUTE_ORIGIN != 0 {
        ProjectileCoord::new(x, y, z)
    } else {
        let from = match anchor {
            ProjectileAnchor::Object(id) => ProjectileTarget::Entity(id),
            ProjectileAnchor::Cell(x, y) => ProjectileTarget::Cell { rx: x, ry: y },
        };
        let at = aim_position(entities, terrain_objects, terrain, shared_cell_dummy, from)?;
        ProjectileCoord::new(
            at.x.wrapping_add(x),
            at.y.wrapping_add(y),
            at.z.wrapping_add(z),
        )
    };
    let type_id = Some(interner.intern(&kind.id));
    let payload = match weapon {
        Some(weapon) => ProjectilePayload::new(
            weapon.damage,
            interner.intern(&rules.weapon_warhead(weapon)?.id),
            type_id,
            weapon.bright,
        )
        .with_installed_weapon(Some(interner.intern(&weapon.id))),
        // Carries no damage: its impact only raises `Detonated`.
        None => ProjectilePayload::new(0, interner.intern(""), type_id, false),
    };
    let mut bullet = planned_bullet(
        entities,
        interner,
        terrain_objects,
        session,
        terrain,
        shared_cell_dummy,
        rules,
        source.unwrap_or(RAD_NO_ATTACKER),
        speed,
        kind,
        target,
        payload,
        origin,
    )?;
    bullet.native_unique_id = next_native_runtime_id(native_unique_ids);
    let range = weapon.map_or(speed, |weapon| weapon.range_leptons);
    Some((bullet, range))
}

/// `DetonateProjectile`: the detonation of bullet `id` where it is, as its
/// fuse would, for the world caller to commit before it retires the bullet.
/// `None` when it is not in flight.
pub fn detonation(
    projectiles: &ProjectileStore,
    logic: &LogicVector,
    id: u64,
) -> Option<ProjectileDetonation> {
    if !in_flight(projectiles, logic, id) {
        return None;
    }
    let bullet = projectiles.get(id)?;
    Some(ProjectileDetonation {
        projectile_id: id,
        source_id: bullet.source_id(),
        target: bullet.target(),
        impact: bullet.position(),
        payload: bullet.payload(),
        reason: ProjectileDetonationReason::Fuse,
    })
}

/// `set` of a bullet's `Target` to an object or cell reference. False for
/// any other reference, a dead object, or a bullet not in flight.
pub(crate) fn retarget(
    projectiles: &mut ProjectileStore,
    logic: &LogicVector,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    id: u64,
    reference: i64,
) -> bool {
    if !in_flight(projectiles, logic, id) {
        return false;
    }
    let Some(target) = live_target(entities, terrain, reference) else {
        return false;
    };
    let Some(aim) = aim_position(
        entities,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        target,
    ) else {
        return false;
    };
    projectiles.retarget(id, target, aim);
    true
}
