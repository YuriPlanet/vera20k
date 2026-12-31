// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Cloud particles probe straight down. The random horizontal drift is
//! applied later, so independent probes need no random draws or callbacks.

use super::{
    Particle, ResolvedTerrainGrid, RuleSet, SparkCollisionWorld, SparkSystemTickError, ground,
};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::voxel_slope::{ramp_row, slope_matrix};
use crate::rules::particle_type::ParticleBehavesLike;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spark::{SparkMotionStep, reflect_slope_vector, resolve_collision};
use crate::util::lepton::ground_height_leptons;
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits};
use glam::IVec3;

const MIN_BATCH: usize = 256;
type Velocity = [NativeF32Bits; 3];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::sim::particles) struct Flight {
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

/// The complete collision query for individual and exceptional particles.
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
            // No accepted probe depends on a mobile occupant. A new
            // building can change contact above the ground.
            building_entries: occupancy.building_entries(),
            terrain: (terrain.mutation_epoch(), terrain.cells_writes()),
            overlays: overlays.map(OverlayGrid::cell_writes),
        }
    }
}

/// Every child starts with the same vertical velocity. A collision uses
/// the reflection for its slope, independent of how deep the probe went.
/// Row zero is free flight. The remaining rows use the normal slope math.
struct Velocities {
    delta: i32,
    rows: [Option<Velocity>; 22],
}

const EXACT: u32 = 1 << 24;

impl Velocities {
    fn new(rules: &RuleSet) -> Option<Self> {
        let delta = (-2i32).checked_sub(rules.general.gravity)?;
        if delta.unsigned_abs() > EXACT {
            return None;
        }
        let down = vertical(rules);
        let rows = std::array::from_fn(|row| {
            if row == 0 {
                Some(down)
            } else {
                let row = ramp_row((row - 1) as u8, rules.phobos());
                reflect_slope_vector(down, slope_matrix(row)?).ok()
            }
        });
        Some(Self { delta, rows })
    }
}

/// Coordinate checks protect the walk from appends and other callbacks.
/// Only the vertical adjustment and the velocity row vary per child.
#[derive(Clone, Copy)]
struct Step {
    at: IVec3,
    row: u8,
    high: bool,
}

const _: () = assert!(size_of::<Option<Step>>() <= 16);

/// A vertical probe never changes cells. Only accept coordinates and
/// sums exactly representable in binary32. Bridges, buildings, overlays
/// and off-map queries keep the complete collision path at the live turn.
struct Floor<'a> {
    terrain: &'a ResolvedTerrainGrid,
    occupancy: &'a OccupancyGrid,
    overlays: Option<&'a OverlayGrid>,
    delta: i32,
}

impl Floor<'_> {
    #[inline]
    fn step(&self, at: IVec3) -> Option<Step> {
        if at.x < 0 || at.y < 0 || at.z.unsigned_abs() > EXACT {
            return None;
        }
        let z = at.z.checked_add(self.delta)?;
        if z.unsigned_abs() > EXACT {
            return None;
        }
        // A non-negative cell that fits a signed 16-bit coordinate also
        // puts both horizontal coordinates below 2^24.
        let x = i16::try_from(at.x >> 8).ok()?;
        let y = i16::try_from(at.y >> 8).ok()?;
        let index = self.terrain.regular_cell_index((x, y))?;
        if self.terrain.native_fixed_cell_index(x, y)? != index {
            return None;
        }
        let cell = self.terrain.hot_cell(index);
        if cell.raw_flags & BRIDGE_FLAG_STRUCTURAL != 0 {
            return None;
        }
        let floor = ground_height_leptons(cell.level, cell.slope_type, at.x, at.y).ok()?;
        let row = if z < floor {
            // Ground contact precedes any building or overlay query.
            cell.slope_type + 1
        } else {
            let (x, y) = (x as u16, y as u16);
            let overlays = self.overlays?;
            if x >= overlays.width()
                || y >= overlays.height()
                || overlays.cell(x, y).overlay_id.is_some()
                || self
                    .occupancy
                    .first_building_on_layer(x, y, MovementLayer::Ground)
                    .is_some()
            {
                return None;
            }
            0
        };
        Some(Step {
            at,
            row,
            high: at.z.wrapping_sub(floor) > 5,
        })
    }
}

pub(super) struct Batch {
    geometry: Geometry,
    velocities: Velocities,
    answers: Vec<Option<Step>>,
}

impl Batch {
    pub(super) fn plan(
        particles: &[Particle],
        occupancy: &OccupancyGrid,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        frame: u32,
        rules: &RuleSet,
    ) -> Option<Self> {
        if frame & 1 != 0 || particles.len() < MIN_BATCH {
            return None;
        }
        let grid = terrain.filter(|grid| grid.is_regular())?;
        let velocities = Velocities::new(rules)?;
        let floor = Floor {
            terrain: grid,
            occupancy,
            overlays,
            delta: velocities.delta,
        };
        let answers = crate::sim::parallel::map(particles, |particle| {
            let pt = rules.particle_type(particle.type_id);
            (pt.behaves_like == ParticleBehavesLike::Gas)
                .then(|| floor.step(particle.coords))
                .flatten()
        });
        Some(Self {
            geometry: Geometry::read(occupancy, grid, overlays),
            velocities,
            answers,
        })
    }

    pub(super) fn answer(&self, index: usize, coords: IVec3) -> Option<Flight> {
        let step = self.answers.get(index).copied().flatten()?;
        if step.at != coords {
            return None;
        }
        Some(Flight {
            velocity: self.velocities.rows[usize::from(step.row)]?,
            high: step.high,
        })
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

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::test_flat_cell;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::Simulation;

    #[test]
    fn cloud_floor_matches_full_collision_on_every_slope_and_contact_edge() {
        let sim = Simulation::with_seed(5);
        let mut cells = Vec::new();
        for y in 0..4 {
            for x in 0..32 {
                let mut cell = test_flat_cell(x, y);
                cell.slope_type = (x % 21) as u8;
                cell.level = [0, 3, 255, 7][usize::from(y)];
                if x == 22 {
                    cell.bridge_facts.raw_flags |= BRIDGE_FLAG_STRUCTURAL;
                }
                cells.push(cell);
            }
        }
        let terrain = ResolvedTerrainGrid::from_cells(32, 4, cells);
        let mut overlays = OverlayGrid::new(32, 4);
        overlays.cell_mut_for_test(21, 0).overlay_id = Some(2);
        for (gravity, phobos) in [0, 1, 6, 12, 151]
            .into_iter()
            .flat_map(|gravity| [(gravity, false), (gravity, true)])
        {
            let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\nGravity={gravity}\n"
            )))
            .unwrap();
            rules.set_phobos_for_test(phobos);
            let world = SparkCollisionWorld::new(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                Some(&terrain),
                Some(&overlays),
                &rules,
            )
            .unwrap();
            let velocities = Velocities::new(&rules).unwrap();
            let floor = Floor {
                terrain: &terrain,
                occupancy: &sim.substrate.occupancy,
                overlays: Some(&overlays),
                delta: velocities.delta,
            };
            for y in 0..4 {
                for x in 0..21 {
                    let wx = x * 256 + 7 * x;
                    let wy = y * 256 + 230 - 3 * x;
                    let ground = ground(Some(&terrain), IVec3::new(wx, wy, 0)).unwrap();
                    for z in [
                        ground - 250,
                        ground + 5,
                        ground + 6,
                        ground - floor.delta - 1,
                        ground - floor.delta,
                        ground - floor.delta + 1,
                        ground + 500,
                    ] {
                        let at = IVec3::new(wx, wy, z);
                        let step = floor.step(at).unwrap();
                        let expected =
                            probe(at, vertical(&rules), Some(&terrain), Some(&world)).unwrap();
                        assert_eq!(
                            velocities.rows[usize::from(step.row)],
                            Some(expected.velocity)
                        );
                        assert_eq!(step.high, expected.high);
                    }
                }
            }
            for at in [
                IVec3::new(-1, 0, 0),
                IVec3::new(21 * 256, 0, 1000),
                IVec3::new(22 * 256, 0, 0),
                IVec3::new(32 * 256, 0, 0),
                IVec3::new(1, 1, i32::MIN),
                IVec3::new(1, 1, -(EXACT as i32)),
                IVec3::new(1, 1, EXACT as i32 + 1),
            ] {
                assert!(floor.step(at).is_none());
            }
        }
    }

    /// Gas falling at the retail speed of 8, off each straight ramp: the
    /// velocities the original leaves, and the ones it leaves with Phobos.
    #[test]
    fn gas_bounces_off_a_straight_ramp_at_the_phobos_angle() {
        let mut rules =
            RuleSet::from_ini(&IniFile::from_str("[AudioVisual]\nGravity=6\n")).unwrap();
        for (phobos, expected) in [
            (
                false,
                [
                    [0xc0da_9007, 0xafc8_8d72, 0x4085_4a60],
                    [0x2fc8_8d63, 0xc0da_9007, 0x4085_4a60],
                    [0x40da_9007, 0x2fc8_8d63, 0x4085_4a60],
                    [0, 0x40da_9008, 0x4085_4a60],
                ],
            ),
            (
                true,
                [
                    [0xc0ad_a857, 0xaf4f_0c07, 0x40bc_17d8],
                    [0x2f4f_0bf0, 0xc0ad_a857, 0x40bc_17d8],
                    [0x40ad_a857, 0x2f4f_0bef, 0x40bc_17d8],
                    [0, 0x40ad_a858, 0x40bc_17d8],
                ],
            ),
        ] {
            rules.set_phobos_for_test(phobos);
            let rows = Velocities::new(&rules).unwrap().rows;
            for (ramp, expected) in (1..).zip(expected) {
                let bounced = rows[ramp + 1].unwrap().map(|v: NativeF32Bits| v.bits());
                assert_eq!(bounced, expected, "phobos={phobos} ramp {ramp}");
            }
        }
    }
}
