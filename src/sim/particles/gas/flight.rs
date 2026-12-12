// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Cloud particles probe straight down. The random horizontal drift is
//! applied later, so independent probes need no random draws or callbacks.

use super::{
    Particle, ResolvedTerrainGrid, RuleSet, SparkCollisionWorld, SparkSystemTickError, ground,
};
use crate::rules::particle_type::ParticleBehavesLike;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spark::{SparkMotionStep, resolve_collision};
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits};
use glam::IVec3;

const MIN_BATCH: usize = 256;
type Velocity = [NativeF32Bits; 3];

#[derive(Clone, Copy)]
pub(super) struct Flight {
    velocity: Velocity,
    high: bool,
}

impl Flight {
    pub(super) fn apply(self, p: &mut Particle) {
        p.motion = self.velocity;
        p.drift_z = if self.high {
            p.drift_z.wrapping_sub(1).max(-5)
        } else {
            p.drift_z.max(0)
        };
    }
}

pub(super) fn vertical(rules: &RuleSet) -> Velocity {
    [
        NativeF32Bits::POSITIVE_ZERO,
        NativeF32Bits::POSITIVE_ZERO,
        X87::store_f32_masked_chop(X87::sub(
            X87::load_i32(-2),
            X87::load_i32(rules.general.gravity),
        )),
    ]
}

/// The scalar path and the worker share the same rounding and collision query.
pub(super) fn probe(
    coords: IVec3,
    mut velocity: Velocity,
    terrain: Option<&ResolvedTerrainGrid>,
    world: Option<&SparkCollisionWorld<'_>>,
) -> Result<Flight, SparkSystemTickError> {
    if let Some(world) = world {
        let old = coords
            .to_array()
            .map(|n| X87::store_f32_masked_chop(X87::load_i32(n)));
        let candidate_f32 = std::array::from_fn(|i| {
            X87::store_f32_masked_chop(X87::add(X87::load_f32(old[i]), X87::load_f32(velocity[i])))
        });
        let to_i32 = |bits| X87::ftol_i32_low_masked(X87::load_f32(bits));
        let motion = SparkMotionStep {
            old_coords: IVec3::from_array(old.map(to_i32)),
            candidate_coords: IVec3::from_array(candidate_f32.map(to_i32)),
            candidate_f32,
            persistent_velocity: velocity,
            probe_velocity: velocity,
        };
        let facts = world.query(motion)?;
        if let Some(vector) = resolve_collision(motion, facts)?.transient_reflection {
            velocity = vector;
        }
    }
    Ok(Flight {
        velocity,
        high: coords.z.wrapping_sub(ground(terrain, coords)?) > 5,
    })
}

#[derive(PartialEq)]
struct Geometry {
    building_entries: u64,
    terrain: (u64, u64),
    overlays: Option<u64>,
}

impl Geometry {
    fn read(
        occupancy: &OccupancyGrid,
        terrain: &ResolvedTerrainGrid,
        overlays: Option<&OverlayGrid>,
    ) -> Self {
        Self {
            // Only ground buildings participate in this query. The planner
            // rejected every occupied building cell, so a mobile casualty
            // cannot invalidate the remaining answers.
            building_entries: occupancy.building_entries(),
            terrain: (terrain.mutation_epoch(), terrain.cells_writes()),
            overlays: overlays.map(OverlayGrid::cell_writes),
        }
    }
}

pub(super) struct Batch {
    geometry: Geometry,
    answers: Vec<Option<(IVec3, Flight)>>,
}

impl Batch {
    pub(super) fn plan(
        particles: &[Particle],
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        interner: &StringInterner,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        frame: u32,
        rules: &RuleSet,
    ) -> Option<Self> {
        if frame & 1 != 0 || particles.len() < MIN_BATCH {
            return None;
        }
        let grid = terrain?;
        let world =
            SparkCollisionWorld::new(occupancy, entities, interner, terrain, overlays, rules)
                .ok()?;
        let velocity = vertical(rules);
        let dummy = grid.shared_cell_dummy();
        let answers = crate::sim::parallel::map_indices_with_worker_init(
            particles.len(),
            || dummy.detach(),
            |detached, i| {
                let p = &particles[i];
                let pt = rules.particle_type(p.type_id);
                if pt.behaves_like != ParticleBehavesLike::Gas
                    || (p.damage_counter == 1 && pt.damage != 0)
                {
                    return None;
                }
                // Coordinates outside the regular map and buildings whose
                // type a callback could change take the live ordered path.
                let at = p.coords;
                let x = u16::try_from(at.x / 256).ok()?;
                let y = u16::try_from(at.y / 256).ok()?;
                if at.x < 0
                    || at.y < 0
                    || at.x >= (1 << 24)
                    || at.y >= (1 << 24)
                    || grid.cell(x, y).is_none()
                    || occupancy
                        .first_building_on_layer(x, y, MovementLayer::Ground)
                        .is_some()
                {
                    return None;
                }
                let (answer, _, touched) =
                    detached.scope_touches(|| probe(at, velocity, terrain, Some(&world)));
                if touched {
                    None
                } else {
                    answer.ok().map(|answer| (at, answer))
                }
            },
        );
        Some(Self {
            geometry: Geometry::read(occupancy, grid, overlays),
            answers,
        })
    }

    pub(super) fn answer(&self, index: usize, coords: IVec3) -> Option<Flight> {
        let (at, flight) = self.answers.get(index).copied().flatten()?;
        (at == coords).then_some(flight)
    }

    /// Checked after each callback. Appending a child leaves the remaining
    /// probes valid, but a change to the map invalidates the whole batch.
    pub(super) fn valid(
        &self,
        occupancy: &OccupancyGrid,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
    ) -> bool {
        terrain.is_some_and(|grid| self.geometry == Geometry::read(occupancy, grid, overlays))
    }
}

impl crate::sim::particles::ParticleSystem {
    /// Ordinary cloud motion has no callbacks. Reject a mixed system or a
    /// query of the shared out-of-map cell before changing any particle.
    /// The caller visits replacements and deaths in reverse creation order.
    pub(in crate::sim::particles) fn advance_cloud_positions(
        &mut self,
        terrain: Option<&ResolvedTerrainGrid>,
        frame: u32,
        rules: &RuleSet,
    ) -> Option<Vec<Particle>> {
        let particles = &mut self.particles;
        if particles.len() < MIN_BATCH {
            return None;
        }
        let wind = rules.general.wind_direction();
        let moves = if frame & 1 == 0 {
            // Only wind on these frames. No map query or worker wakeup.
            if particles
                .iter()
                .any(|p| rules.particle_type(p.type_id).behaves_like != ParticleBehavesLike::Gas)
            {
                return None;
            }
            None
        } else {
            let grid = terrain?;
            let dummy = grid.shared_cell_dummy();
            let moves = crate::sim::parallel::map_indices_with_worker_init(
                particles.len(),
                || dummy.detach(),
                |detached, i| {
                    let p = &particles[i];
                    let pt = rules.particle_type(p.type_id);
                    if pt.behaves_like != ParticleBehavesLike::Gas {
                        return None;
                    }
                    if p.marked_for_deletion {
                        return Some(p.coords);
                    }
                    let (coords, _, touched) =
                        detached.scope_touches(|| super::destination(p, pt, wind, frame, terrain));
                    if touched { None } else { coords.ok() }
                },
            );
            if moves.iter().any(Option::is_none) {
                return None;
            }
            Some(moves)
        };

        // Stable compaction moves each survivor at most once. Searching for
        // and erasing individual parents shifts the same tail over and over.
        let mut slot = 0;
        let expired = particles
            .extract_if(.., |p| {
                let index = slot;
                slot += 1;
                if p.marked_for_deletion {
                    return true;
                }
                p.coords = match &moves {
                    Some(moves) => moves[index].expect("all destinations validated"),
                    None => super::wind_step(p.coords, rules.particle_type(p.type_id), wind, frame),
                };
                false
            })
            .collect();
        Some(expired)
    }
}
