// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Resolve an identity once, then inspect the object in its owning store.
//! This borrowed view never retains registrations or changes the world.

use super::spotlight::{Spotlight, SpotlightStore};
use super::{LogicVector, ObjectKind, ObjectSubstrate};
use crate::sim::anim_class::{AnimObject, AnimStore};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::particles::{Particle, ParticleSystem, ParticleSystemStore};
use crate::sim::projectile::{Projectile, ProjectileStore};
use crate::sim::smudge_grid::{SmudgeGrid, SmudgeObject};
use crate::sim::terrain_object::{TerrainObjectState, TerrainObjectStore};
use crate::sim::voxel_anim::{VoxelAnimObject, VoxelAnimStore};
use crate::sim::wave::{Wave, WaveStore};

pub(crate) struct ObjectStores<'a> {
    logic: &'a LogicVector,
    entities: &'a EntityStore,
    anims: &'a AnimStore,
    voxel_anims: &'a VoxelAnimStore,
    spotlights: &'a SpotlightStore,
    particle_systems: &'a ParticleSystemStore,
    terrain: &'a TerrainObjectStore,
    projectiles: &'a ProjectileStore,
    waves: &'a WaveStore,
    smudges: Option<&'a SmudgeGrid>,
}

#[derive(Clone, Copy)]
pub(crate) enum StoredObject<'a> {
    Entity(&'a GameEntity),
    Anim(&'a AnimObject),
    VoxelAnim(&'a VoxelAnimObject),
    Spotlight(&'a Spotlight),
    ParticleSystem(&'a ParticleSystem),
    Terrain(&'a TerrainObjectState),
    Projectile(&'a Projectile),
    Wave(&'a Wave),
    Smudge(&'a SmudgeObject),
    Particle(&'a Particle),
}

impl StoredObject<'_> {
    #[inline]
    pub(crate) fn kind(self) -> ObjectKind {
        match self {
            Self::Entity(_) => ObjectKind::Entity,
            Self::Anim(_) => ObjectKind::Anim,
            Self::VoxelAnim(_) => ObjectKind::VoxelAnim,
            Self::Spotlight(_) => ObjectKind::Spotlight,
            Self::ParticleSystem(_) => ObjectKind::ParticleSystem,
            Self::Terrain(_) => ObjectKind::Terrain,
            Self::Projectile(_) => ObjectKind::Projectile,
            Self::Wave(_) => ObjectKind::Wave,
            Self::Smudge(_) => ObjectKind::Smudge,
            Self::Particle(_) => ObjectKind::Particle,
        }
    }

    pub(super) fn in_logic(self) -> bool {
        match self {
            Self::Entity(actor) => actor.seldom.in_logic_vector.is_member(),
            Self::Anim(anim) => anim.in_logic_vector(),
            Self::VoxelAnim(piece) => piece.in_logic_vector(),
            Self::Spotlight(light) => light.in_logic_vector(),
            Self::ParticleSystem(system) => system.in_logic_vector(),
            Self::Terrain(tree) => tree.in_logic_vector(),
            Self::Projectile(projectile) => projectile.in_logic_vector(),
            Self::Wave(wave) => wave.in_logic_vector(),
            Self::Smudge(_) | Self::Particle(_) => false,
        }
    }
}

#[cfg(test)]
impl super::Simulation {
    pub(crate) fn object_stores_for_test(&self) -> ObjectStores<'_> {
        self.substrate.object_stores(
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.map.smudge_grid.as_ref(),
        )
    }
}

impl ObjectSubstrate {
    #[inline]
    pub(crate) fn object_stores<'a>(
        &'a self,
        terrain: &'a TerrainObjectStore,
        projectiles: &'a ProjectileStore,
        waves: &'a WaveStore,
        smudges: Option<&'a SmudgeGrid>,
    ) -> ObjectStores<'a> {
        ObjectStores {
            logic: &self.logic,
            entities: &self.entities,
            anims: &self.anims,
            voxel_anims: &self.voxel_anims,
            spotlights: &self.spotlights,
            particle_systems: &self.particle_systems,
            terrain,
            projectiles,
            waves,
            smudges,
        }
    }
}

impl<'a> ObjectStores<'a> {
    #[inline]
    fn probe(&self, kind: ObjectKind, id: u64) -> Option<StoredObject<'a>> {
        Some(match kind {
            ObjectKind::Entity => StoredObject::Entity(self.entities.get(id)?),
            ObjectKind::Anim => StoredObject::Anim(self.anims.get(id)?),
            ObjectKind::VoxelAnim => StoredObject::VoxelAnim(self.voxel_anims.get(id)?),
            ObjectKind::Spotlight => StoredObject::Spotlight(self.spotlights.get(id)?),
            ObjectKind::ParticleSystem => {
                StoredObject::ParticleSystem(self.particle_systems.get(id)?)
            }
            ObjectKind::Terrain => StoredObject::Terrain(self.terrain.get(id)?),
            ObjectKind::Projectile => StoredObject::Projectile(self.projectiles.get(id)?),
            ObjectKind::Wave => StoredObject::Wave(self.waves.get(id)?),
            ObjectKind::Smudge => StoredObject::Smudge(self.smudges?.object(id)?),
            ObjectKind::Particle => StoredObject::Particle(self.particle_systems.particle(id)?),
        })
    }

    /// The common kinds have direct lookups. A turn hint must be confirmed
    /// with its store. Unregistered objects still resolve during teardown.
    #[inline]
    pub(crate) fn get(&self, id: u64) -> Option<StoredObject<'a>> {
        const COMMON: [ObjectKind; 3] =
            [ObjectKind::Entity, ObjectKind::Anim, ObjectKind::Projectile];
        if let Some(found) = COMMON.into_iter().find_map(|k| self.probe(k, id)) {
            return Some(found);
        }
        let hint = self.logic.kind_of(id);
        if let Some(kind) = hint
            && !COMMON.contains(&kind)
            && let Some(found) = self.probe(kind, id)
        {
            return Some(found);
        }
        ObjectKind::ALL
            .into_iter()
            .filter(|kind| !COMMON.contains(kind) && Some(*kind) != hint)
            .find_map(|kind| self.probe(kind, id))
    }

    #[inline]
    pub(crate) fn kind_of(&self, id: u64) -> Option<ObjectKind> {
        self.get(id).map(StoredObject::kind)
    }

    pub(crate) fn checksum_columns(&self) -> crate::sim::entity_store::ChecksumColumns<'a> {
        self.entities.checksum_columns()
    }

    pub(crate) fn turn_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.logic.iter()
    }

    pub(crate) fn particles(&self) -> impl Iterator<Item = &'a Particle> {
        self.particle_systems.all_particles()
    }

    /// A missing ticket owner is already finished. Animations, projectiles
    /// and waves finish after leaving turn order. A particle stays alive
    /// while attached to its system.
    pub(super) fn ready_to_delete(&self, id: u64) -> bool {
        match self.get(id) {
            None => true,
            Some(StoredObject::Spotlight(light)) => !light.alive(),
            Some(StoredObject::Smudge(smudge)) => !smudge.object_alive(),
            Some(StoredObject::Entity(_)) => self
                .entities
                .status(id)
                .is_some_and(|s| !s.is_object_alive()),
            Some(StoredObject::ParticleSystem(system)) => {
                system.done_spawning() && system.particles().is_empty()
            }
            Some(StoredObject::Particle(_)) => self
                .particle_systems
                .detached_particle(id)
                .is_some_and(|(_, alive)| !alive),
            Some(StoredObject::Terrain(tree)) => !tree.object_alive() && !tree.in_logic_vector(),
            Some(StoredObject::VoxelAnim(piece)) => !piece.lifecycle().object_alive(),
            Some(
                object @ (StoredObject::Anim(_)
                | StoredObject::Projectile(_)
                | StoredObject::Wave(_)),
            ) => !object.in_logic(),
        }
    }

    /// The order and object-local flags must describe the same set. A
    /// registered kind must also agree with the object we found.
    #[cfg(any(debug_assertions, test, feature = "test-support"))]
    pub(super) fn debug_assert_membership(&self) {
        #[cfg(debug_assertions)]
        {
            let order = self.logic.as_slice();
            let mut seen = std::collections::BTreeSet::new();
            for &id in order {
                let first = seen.insert(id);
                debug_assert!(first, "logic order has duplicate id {id}");
                let object = self.get(id);
                debug_assert!(
                    object.is_some_and(StoredObject::in_logic),
                    "logic order id {id} is missing or not membership-flagged"
                );
                debug_assert!(
                    self.logic
                        .kind_of(id)
                        .is_none_or(|kind| object.map(StoredObject::kind) == Some(kind)),
                    "logic order id {id} notes a kind whose store does not hold it"
                );
            }
            let mut flagged = 0;
            for kind in ObjectKind::ALL {
                flagged += match kind {
                    ObjectKind::Entity => self
                        .entities
                        .values()
                        .filter(|entity| entity.seldom.in_logic_vector.is_member())
                        .count(),
                    ObjectKind::Anim => self
                        .anims
                        .iter()
                        .filter(|(_, anim)| anim.in_logic_vector())
                        .count(),
                    ObjectKind::VoxelAnim => self
                        .voxel_anims
                        .iter()
                        .filter(|(_, debris)| debris.in_logic_vector())
                        .count(),
                    ObjectKind::Spotlight => self
                        .spotlights
                        .iter()
                        .filter(|(_, light)| light.in_logic_vector())
                        .count(),
                    ObjectKind::ParticleSystem => self
                        .particle_systems
                        .iter()
                        .filter(|(_, system)| system.in_logic_vector())
                        .count(),
                    ObjectKind::Terrain => self
                        .terrain
                        .objects()
                        .values()
                        .filter(|terrain| terrain.in_logic_vector())
                        .count(),
                    ObjectKind::Projectile => self
                        .projectiles
                        .iter()
                        .filter(|(_, projectile)| projectile.in_logic_vector())
                        .count(),
                    ObjectKind::Wave => self
                        .waves
                        .iter()
                        .filter(|(_, wave)| wave.in_logic_vector())
                        .count(),
                    ObjectKind::Smudge | ObjectKind::Particle => 0,
                };
            }
            debug_assert_eq!(
                order.len(),
                flagged,
                "logic order length ({}) != objects flagged in_logic_vector ({})",
                order.len(),
                flagged
            );
        }
    }
}
