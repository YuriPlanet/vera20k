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
}

impl super::Simulation {
    /// Membership comes from the order itself. Only the dispatch hints
    /// need binding after a load. Life, limbo and placement stay independent.
    pub(crate) fn bind_turn_kinds(&mut self) {
        for index in 0..self.substrate.logic.len() {
            let id = self.substrate.logic.as_slice()[index];
            if let Some(kind) = self
                .substrate
                .object_stores(
                    &self.terrain_objects,
                    &self.projectiles,
                    &self.waves,
                    self.map.smudge_grid.as_ref(),
                )
                .kind_of(id)
            {
                self.substrate.logic.bind_kind_at(index, kind);
            }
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
    ///
    /// This is deliberately the raw resolver, not a liveness predicate: a row
    /// whose logical UnInit cleared `object_alive` stays here until the
    /// pending-delete drain removes it, so destructor cleanup, retained
    /// coordinate reads and native array walks can resolve their source.
    /// Native `ObjectClass::UnInit @ 0x005F65F0` clears alive at `0x005F6625`
    /// after `DispatchPointerExpiredCleanup @ 0x007258D0`; the global Techno
    /// array (`0xA8EC78`) erases the object only in the Techno destructor
    /// (`0x006F461C..0x006F463B`). Action36 (`0x006E0B60`) therefore still
    /// walks a half-dead Techno from `0xA8EC7C`/`0xA8EC88` without an IsAlive
    /// filter. Live system paths use [`Self::get_if_object_alive`] instead.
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

    /// Whether the store holds `id` in a non-terminal state for its kind.
    /// This is the executable counterpart of [`Self::get`]: a row left by
    /// logical UnInit before the pending-delete drain is not alive.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    #[inline]
    pub(crate) fn is_object_alive(&self, id: u64) -> bool {
        !self.ready_to_delete(id)
    }

    /// Live lookup for update, targeting, damage, trigger-event and other
    /// live system paths. Native-array scans and destructor/coordinate readers
    /// keep [`Self::get`] and its documented native evidence.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    #[inline]
    pub(crate) fn get_if_object_alive(&self, id: u64) -> Option<StoredObject<'a>> {
        if !self.is_object_alive(id) {
            return None;
        }
        self.get(id)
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
            Some(StoredObject::Terrain(tree)) => !tree.object_alive() && !self.logic.contains(id),
            Some(StoredObject::VoxelAnim(piece)) => !piece.lifecycle().object_alive(),
            Some(StoredObject::Anim(_) | StoredObject::Projectile(_) | StoredObject::Wave(_)) => {
                !self.logic.contains(id)
            }
        }
    }

    /// A scheduled object has exactly one entry and its registered kind agrees with its store.
    #[cfg(any(debug_assertions, test, feature = "test-support"))]
    pub(super) fn debug_assert_membership(&self) {
        #[cfg(debug_assertions)]
        {
            debug_assert_eq!(self.logic.first_duplicate_index(), None);
            for (index, &id) in self.logic.as_slice().iter().enumerate() {
                let kind = self.kind_of(id);
                debug_assert!(self.logic.contains(id), "turn index missing {id}");
                debug_assert!(
                    kind.is_some_and(ObjectKind::joins_logic),
                    "missing or ineligible object {id}"
                );
                debug_assert!(
                    self.logic
                        .kind_at(index, id)
                        .is_none_or(|hint| kind == Some(hint)),
                    "registered kind disagrees with store for {id}"
                );
            }
        }
    }
}
