//! Death and impact debris share the constructor sequence. Each pick must
//! finish its callbacks before the next piece reads the world.

use super::{DeathAnimFollowUp, DeathAnimations, ExplosionEffect};
use crate::rules::{
    object_type::ObjectType, voxel_anim_type::VoxelAnimTypeId, warhead_type::WarheadType,
};
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::combat::world_receiver::{
    bullet_location, callbacks_enabled, kratos_bullet_anim_identity,
};
use crate::sim::combat::{DeathEffects, detonation_anim};
use crate::sim::intern::InternedId;
use crate::sim::projectile::ProjectileDetonation;
use crate::sim::rng::SimRng;
use crate::sim::voxel_anim::{
    DebrisTypeData, ShpDebrisHost, ShpDebrisSource, VoxelDebrisHost, VoxelDebrisSpawn,
    debris_budget, debris_budget_phobos, kratos_play_expand_debris, throw_death_debris,
    throw_older_phobos_death_debris, throw_shp_debris, throw_typed_debris,
    throw_typed_debris_phobos, typed_debris_count,
};
use crate::sim::world::emit_debris_voxel;
use crate::util::native_x87::NativeX87Error;
use glam::IVec3;

impl DeathAnimations<'_> {
    /// The caller has already checked the dropped-bomb water exception.
    /// Phobos also skips the draws for a passenger still in its transport.
    pub(in crate::sim::combat) fn throw_debris_for_death(
        &mut self,
        object_type: &ObjectType,
        owner: InternedId,
        origin: IVec3,
        voxels: &mut Vec<VoxelDebrisSpawn>,
        anims: &mut Vec<ExplosionEffect>,
        transported: bool,
    ) {
        let rules = self.rules;
        if object_type.max_debris <= 0 {
            return;
        }
        let debris_types = rules.object_debris_types(object_type);
        let data = DebrisTypeData {
            max_debris: object_type.max_debris,
            min_debris: object_type.min_debris,
            debris_types: &debris_types,
            debris_maximums: &object_type.debris_maximums,
            debris_minimums: &object_type.debris_minimums,
            debris_types_limit: object_type.debris_types_limit,
            phobos: rules.phobos(),
            transported,
            debris_anim_count: object_type.debris_anims.len(),
            metallic_debris_count: rules.general.metallic_debris.len(),
            kratos: rules.kratos_debris.voxel_debris_enabled(rules.kratos()),
        };

        let mut host = Debris {
            world: self,
            anims,
            voxels,
            source: Source::Death {
                origin,
                names: &object_type.debris_anims,
            },
        };
        let thrown = if rules.throws_debris_as_older_phobos() {
            throw_older_phobos_death_debris(&data, Some(owner), &mut host)
        } else {
            throw_death_debris(&data, Some(owner), &mut host)
        };
        if let Err(error) = thrown {
            log::debug!("death debris stopped outside verified numeric domain: {error}");
        }
    }

    /// One budget per impact. Phobos replaces the stock selector, including
    /// the expansion that Kratos otherwise applies to typed debris.
    pub(in crate::sim::combat) fn warhead_debris(
        &mut self,
        detonation: &ProjectileDetonation,
        warhead: &WarheadType,
        source_house: Option<InternedId>,
        effects: &mut DeathEffects,
    ) {
        let rules = self.rules;
        let phobos = rules.phobos();
        let budget = if phobos {
            if warhead.max_debris <= 0 {
                return;
            }
            if rules.debris_conventional_for(warhead) {
                let location = bullet_location(self.projectiles, detonation).0;
                if detonation_anim::land_at(
                    self.resolved_terrain.as_ref(),
                    self.shared_cell_dummy,
                    location,
                ) == i32::from(crate::rules::terrain_rules::LandType::Water.as_index())
                {
                    return;
                }
            }
            debris_budget_phobos(warhead.min_debris, warhead.max_debris, self.rng)
        } else {
            debris_budget(warhead.min_debris, warhead.max_debris, self.rng)
        };
        if budget <= 0 {
            return;
        }

        let count = typed_debris_count(warhead.debris_types.len(), warhead.debris_maximums.len());
        let typed = if phobos {
            count > 0
        } else {
            !warhead.debris_types.is_empty()
        };
        let metallic_count = rules.general.metallic_debris.len();
        let mut names = Vec::new();
        let mut list = ShpDebrisSource::RulesMetallicDebris;
        let mut length = metallic_count;
        let mut follow_up = None;
        if phobos && !typed {
            if let Some(raw) = warhead.debris_anims() {
                names.extend(
                    raw.iter()
                        .filter(|name| rules.has_anim_type(name))
                        .map(String::as_str),
                );
                list = ShpDebrisSource::WarheadDebrisAnims;
                length = names.len();
            }
            if length == 0 {
                return;
            }
            follow_up = Some(DeathAnimFollowUp::SetAnimOwnerHouseKind(source_house));
        }

        let mut host = Debris {
            world: self,
            anims: &mut effects.explosion_effects,
            voxels: &mut effects.voxel_debris,
            source: Source::Impact {
                detonation,
                names,
                follow_up,
            },
        };
        let result = if !typed {
            throw_shp_debris(budget, list, length, &mut host)
        } else {
            let types = rules.warhead_debris_types(warhead);
            let maximums = &warhead.debris_maximums;
            if phobos {
                let limit = warhead.debris_types_limit().unwrap_or(count > 1);
                throw_typed_debris_phobos(
                    budget,
                    &types,
                    maximums,
                    warhead.debris_minimums(),
                    limit,
                    source_house,
                    &mut host,
                )
                .map(|_| ())
            } else if rules.kratos_debris.voxel_debris_enabled(rules.kratos()) {
                kratos_play_expand_debris(
                    budget,
                    &types,
                    maximums,
                    metallic_count,
                    source_house,
                    &mut host,
                )
            } else {
                throw_typed_debris(budget, &types, maximums, None, &mut host).map(|_| ())
            }
        };
        if let Err(error) = result {
            log::debug!("warhead debris stopped outside verified numeric domain: {error}");
        }
    }
}

enum Source<'a> {
    Death {
        origin: IVec3,
        names: &'a [String],
    },
    Impact {
        detonation: &'a ProjectileDetonation,
        names: Vec<&'a str>,
        follow_up: Option<DeathAnimFollowUp>,
    },
}

struct Debris<'a, 'world> {
    world: &'a mut DeathAnimations<'world>,
    anims: &'a mut Vec<ExplosionEffect>,
    voxels: &'a mut Vec<VoxelDebrisSpawn>,
    source: Source<'a>,
}

impl Debris<'_, '_> {
    fn coordinate(&self, lift: i32) -> AnimWorldCoord {
        let origin = self.voxel_origin();
        AnimWorldCoord {
            x: origin.x,
            y: origin.y,
            z: origin.z.wrapping_add(lift),
        }
    }
}

impl ShpDebrisHost for Debris<'_, '_> {
    fn rng(&mut self) -> &mut SimRng {
        self.world.rng
    }

    fn construct_anim(
        &mut self,
        list: ShpDebrisSource,
        index: usize,
    ) -> Result<(), NativeX87Error> {
        let rules = self.world.rules;
        let name = match (list, &self.source) {
            (ShpDebrisSource::RulesMetallicDebris, _) => {
                rules.general.metallic_debris.get(index).map(String::as_str)
            }
            (ShpDebrisSource::TypeDebrisAnims, Source::Death { names, .. }) => {
                names.get(index).map(String::as_str)
            }
            (ShpDebrisSource::WarheadDebrisAnims, Source::Impact { names, .. }) => {
                names.get(index).copied()
            }
            _ => None,
        };
        let (lift, follow_up, identity) = match &self.source {
            Source::Death { .. } => (20, None, (None, None)),
            Source::Impact {
                detonation,
                follow_up,
                ..
            } => {
                let identity = if rules.kratos() {
                    kratos_bullet_anim_identity(
                        &self.world.substrate.entities,
                        self.world.projectiles,
                        detonation,
                    )
                } else {
                    (None, None)
                };
                (if rules.phobos() { 0 } else { 20 }, *follow_up, identity)
            }
        };
        let coord = self.coordinate(lift);
        self.world
            .debris_anim(self.anims, name, coord, follow_up, identity.0, identity.1)
    }

    fn construct_kratos_metallic(
        &mut self,
        index: usize,
        owner: Option<InternedId>,
    ) -> Result<(), NativeX87Error> {
        let name = self
            .world
            .rules
            .general
            .metallic_debris
            .get(index)
            .map(String::as_str);
        let coord = self.coordinate(0);
        self.world.debris_anim(
            self.anims,
            name,
            coord,
            owner.map(DeathAnimFollowUp::Owner),
            owner,
            None,
        )
    }
}

impl VoxelDebrisHost for Debris<'_, '_> {
    fn voxel_origin(&self) -> IVec3 {
        match &self.source {
            Source::Death { origin, .. } => *origin,
            Source::Impact { detonation, .. } => {
                // Earlier constructors can retire a projectile, so read it again.
                let coord = bullet_location(self.world.projectiles, detonation).0;
                IVec3::new(coord.x, coord.y, coord.z)
            }
        }
    }

    fn construct_voxel(
        &mut self,
        type_id: VoxelAnimTypeId,
        owner_house: Option<InternedId>,
        origin: IVec3,
    ) -> Result<(), NativeX87Error> {
        let w = &mut *self.world;
        emit_debris_voxel(
            w.substrate,
            w.interner,
            w.terrain_objects,
            w.rng,
            w.native_unique_ids_slot,
            w.lifecycle_test_events,
            w.projectiles,
            w.resolved_terrain,
            w.alpha_shapes,
            type_id,
            w.rules.voxel_anim_type(type_id),
            owner_house,
            origin,
            callbacks_enabled(w.receiver_fixture),
            self.voxels,
            w.rules,
        )
    }
}
