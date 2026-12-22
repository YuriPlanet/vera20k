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

use vera20k_wasm_ext_abi::decide::ProjectileSpec;

use super::fire_plan::planned_bullet;
use super::projectile_delivery::aim_position;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{RAD_NO_ATTACKER, TargetKind};
use crate::sim::ext_modules::projectiles::{
    SpecTarget, forget_module_projectile, module_projectile_data, spec_target,
};
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

/// Where `CreateProjectile` starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectileAnchor {
    Object(u64),
    Cell(u16, u16),
}

impl Simulation {
    /// Whether a module may act on bullet `id` (module docs).
    pub fn projectile_in_flight(&self, id: u64) -> bool {
        self.projectiles.get(id).is_some()
            && self.in_logic_vector(id)
            && !self.projectiles.is_detonating(id)
    }

    /// `spec_target`'s reference as a live bullet target.
    fn module_projectile_target(&self, reference: i64) -> Option<ProjectileTarget> {
        match spec_target(reference)? {
            SpecTarget::Object(id) => self
                .substrate
                .entities
                .get_with_status(id)
                .is_some_and(|(_, status)| status.is_object_alive())
                .then_some(ProjectileTarget::Entity(id)),
            SpecTarget::Cell(x, y) => Some(ProjectileTarget::looked_up_cell(
                self.map.resolved_terrain.as_ref(),
                x,
                y,
            )),
        }
    }

    /// `CreateProjectile`: launches `spec` from `anchor`, credited to
    /// `source`, at `speed` leptons per frame (0 for the weapon's own).
    /// `None` without a BulletType, a target, a speed or a ballistic
    /// solution, or when Ares's firestorm burnt the bullet.
    pub fn create_module_projectile(
        &mut self,
        rules: &RuleSet,
        anchor: ProjectileAnchor,
        spec: &ProjectileSpec,
        source: Option<u64>,
        speed: i32,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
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
            (0, ProjectileAnchor::Object(id)) => {
                match self.substrate.entities.attack_target_of(id)? {
                    TargetKind::Entity(id) => self.module_projectile_target(id as i64)?,
                    TargetKind::Cell(x, y) => {
                        ProjectileTarget::looked_up_cell(self.map.resolved_terrain.as_ref(), x, y)
                    }
                }
            }
            (0, ProjectileAnchor::Cell(..)) => return None,
            (reference, _) => self.module_projectile_target(reference)?,
        };
        let [x, y, z] = spec.origin;
        let origin = if spec.flags & ProjectileSpec::ABSOLUTE_ORIGIN != 0 {
            ProjectileCoord::new(x, y, z)
        } else {
            let from = match anchor {
                ProjectileAnchor::Object(id) => ProjectileTarget::Entity(id),
                ProjectileAnchor::Cell(x, y) => ProjectileTarget::Cell { rx: x, ry: y },
            };
            let at = aim_position(
                &self.substrate.entities,
                &self.terrain_objects,
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
                from,
            )?;
            ProjectileCoord::new(
                at.x.wrapping_add(x),
                at.y.wrapping_add(y),
                at.z.wrapping_add(z),
            )
        };
        let type_id = Some(self.interner.intern(&kind.id));
        let payload = match weapon {
            Some(weapon) => ProjectilePayload::new(
                weapon.damage,
                self.interner.intern(&rules.weapon_warhead(weapon)?.id),
                type_id,
                weapon.bright,
            )
            .with_installed_weapon(Some(self.interner.intern(&weapon.id))),
            // Carries no damage: its impact only raises `Detonated`.
            None => ProjectilePayload::new(0, self.interner.intern(""), type_id, false),
        };
        let mut bullet = planned_bullet(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            rules,
            source.unwrap_or(RAD_NO_ATTACKER),
            speed,
            kind,
            target,
            payload,
            origin,
        )?;
        bullet.native_unique_id = next_native_runtime_id(&mut self.native_unique_ids);
        let id = self.substrate.allocate_stable_id();
        module_projectile_data(
            &mut self.ext_modules,
            self.session.binary_frame(),
            id,
            spec.data,
        );
        let range = weapon.map_or(speed, |weapon| weapon.range_leptons);
        let admitted = super::admit_fired_bullet(self, rules, range, id, bullet, false);
        self.apply_call_follow_ups(rules, frame_effects);
        if admitted && self.projectiles.get(id).is_some() {
            Some(id)
        } else {
            forget_module_projectile(&mut self.ext_modules, id);
            None
        }
    }

    /// `DetonateProjectile`: bullet `id` detonates where it is, as its fuse
    /// would, and leaves the game. False when it is not in flight.
    pub fn detonate_module_projectile(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        id: u64,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self.projectile_in_flight(id) {
            return false;
        }
        let Some(bullet) = self.projectiles.get(id) else {
            return false;
        };
        let detonation = ProjectileDetonation {
            projectile_id: id,
            source_id: bullet.source_id(),
            target: bullet.target(),
            impact: bullet.position(),
            payload: bullet.payload(),
            reason: ProjectileDetonationReason::Fuse,
        };
        if self.commit_projectile_detonations(rules, overlay_registry, &[detonation], frame_effects)
        {
            self.publish_trigger_effects([
                crate::sim::trigger_runtime::TriggerEffect::BridgeStateChanged,
            ]);
        }
        self.retire_non_entity_object(id, UninitContext::new(rules).with_effects(frame_effects));
        true
    }

    /// `RemoveProjectile`: bullet `id` leaves the game without detonating.
    /// False when it is not in flight.
    pub fn remove_module_projectile(
        &mut self,
        rules: &RuleSet,
        id: u64,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.projectile_in_flight(id)
            && self
                .retire_non_entity_object(id, UninitContext::new(rules).with_effects(frame_effects))
    }

    /// `set` of a bullet's `Target` to an object or cell reference. False
    /// for any other reference, a dead object, or a bullet not in flight.
    pub fn retarget_module_projectile(&mut self, id: u64, reference: i64) -> bool {
        if !self.projectile_in_flight(id) {
            return false;
        }
        let Some(target) = self.module_projectile_target(reference) else {
            return false;
        };
        let Some(aim) = aim_position(
            &self.substrate.entities,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            target,
        ) else {
            return false;
        };
        self.projectiles.retarget(id, target, aim);
        true
    }
}
