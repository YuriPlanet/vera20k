//! Ordinary Smoke, from ParticleSystemAI62ED40, ParticleAI62C540
//! and MoveSmoke62D3F0. Original evidence/control corpus:
//! tools/spatial_oracle/damage_smoke.{md,json}.
//!
//! The Particle owner retains raw float stores: the spawn accumulator changes
//! future emission/RNG frames, and speed stores change integer rise. Native
//! 53-bit/chop operations use the existing numeric owner, never host FP state.
//! Moving Techno owners retain the constructor's world offset; buildings stay
//! stationary. Foot owners in tubes suppress births, not existing particles.

use super::Particle;
use super::wind::{SMOKE_WIND_DX, SMOKE_WIND_DY};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::particle_system_type::ParticleSystemType;
use crate::rules::particle_type::{ParticleBehavesLike, ParticleType};
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;
use crate::sim::world::lifecycle::logic_objects::retire_particle;
use crate::sim::world::particle_rng;
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF32Bits};
use glam::IVec3;

pub(super) fn tick_system(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let Some(sys) = sim.particle_systems().get(id) else {
        return;
    };
    let pst = rules.particle_system_type(sys.type_id);
    let (owner_house, owner_entity) = (sys.owner_house, sys.owner_entity);
    // ParticleSystemAI62ED40 / ParticleAIDispatch62CE40: child Gas damage
    // calls ReceiveDamage synchronously. Keep this registered system resident
    // while that callback inserts another Ground system and reads GetYSort.
    //62ED49..62EDB5: follow an Object owner that is not a Building (a Foot, or
    // the VoxelAnim an AttachedSystem rides, 0x007498A5) before any child AI,
    // including when done spawning. Publish the new coordinates to the same
    // store first.
    let mut followed = SmokeFrame {
        terrain: sim.map.resolved_terrain.as_ref(),
        entities: &sim.substrate.entities,
        anims: &sim.substrate.anims,
        voxels: &sim.substrate.voxel_anims,
        terrain_objects: &sim.terrain_objects,
        rules,
        frame: sim.session.binary_frame(),
    }
    .follow(sys);
    let frame = sim.session.binary_frame();
    //62EDC7..62EDDE re-reads Count after each synchronous child AI.
    // VERA-only, results unchanged: the system is found once for each run of
    // Smoke children, whose AI reads nothing of the world and runs on the
    // child where it is stored. Any other child's AI may reach the whole
    // world (Gas damage can append to this system), so it runs on a copy
    // that the store takes back, and the system is found again after it.
    let mut index = 0;
    let count = loop {
        let Some((sys, rng)) = sim
            .substrate
            .particle_systems
            .system_and_rng_mut(id, &mut sim.scenario_rng)
        else {
            return;
        };
        if let Some(coords) = followed.take() {
            sys.coords = coords;
        }
        while let Some(p) = sys.particles.get_mut(index) {
            let pt = rules.particle_type(p.type_id);
            if pt.behaves_like != ParticleBehavesLike::Smoke {
                break;
            }
            super::system_ai::tick_smoke_particle(p, pt, frame, rng);
            index += 1;
        }
        let Some(mut p) = sys.particles.get(index).cloned() else {
            break sys.particles.len();
        };
        super::system_ai::tick_particle(&mut p, sim, rules, owner_house, owner_entity);
        sim.substrate
            .particle_systems
            .commit_particle_tick(id, index, p);
        index += 1;
    };
    //62EDE0 freezes the reverse walk's initial index: newly appended children
    //wait for their next AI visit; parent removal follows both births/fades.
    let mut index = count;
    while let Some(p) = super::system_ai::next_marked_child(
        &mut sim.substrate.particle_systems,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        rules,
        id,
        &mut index,
    ) {
        let pt = rules.particle_type(p.type_id);
        if let Some(next) = pt.next_particle {
            let radius = pt.radius >> 3;
            let dx = symmetric_offset(
                radius,
                particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng),
            );
            let dy = symmetric_offset(
                radius,
                particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng),
            );
            for sign in [1i32, -1] {
                let coords =
                    offset_coords(p.coords, dx.wrapping_mul(sign), dy.wrapping_mul(sign), 0);
                let mut child = Particle::new(
                    next,
                    coords,
                    IVec3::ZERO,
                    rules,
                    &mut sim.substrate,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    sim.map.resolved_terrain.as_ref(),
                    &mut sim.alpha_shapes,
                );
                //62EF3B/62EFA0..62F003: constructor draw then one fade draw.
                child.velocity = p.velocity;
                child.translucency =
                    if particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng)
                        .next_raw_modulo_signed(6)
                        != 0
                    {
                        p.translucency.wrapping_add(25)
                    } else {
                        p.translucency
                    };
                if let Some(sys) = sim.substrate.particle_systems.get_mut(id) {
                    sys.particles.push(child);
                }
            }
        }
        if let Some(particle) = sim
            .substrate
            .particle_systems
            .get_mut(id)
            .and_then(|sys| sys.remove_expired_child(p.stable_id()))
        {
            if !super::is_presented_particle_id(particle.stable_id()) {
                retire_particle(
                    &mut sim.substrate.call_follow_ups,
                    &mut sim.substrate.particle_systems,
                    particle,
                );
                if !sim.substrate.call_follow_ups.is_empty() {
                    sim.apply_call_follow_ups(
                        rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    );
                }
            }
        }
    }

    // Smoke ignores Spawns and ParticleCap. Offset draws precede the HoldsWhat
    // lookup, even when the type index is absent.
    let substrate = &mut sim.substrate;
    let Some(sys) = substrate.particle_systems.get_mut(id) else {
        return;
    };
    sys.apply_fire_link_release(&substrate.entities);
    let (done, alive, timer, owner, coords, target_coords) = (
        sys.done_spawning,
        sys.alive(),
        sys.spawn_timer,
        sys.owner_entity,
        sys.coords,
        sys.target_coords,
    );
    if !emission_due(done, alive, timer, frame) {
        advance_spawn_timer(sys, pst, timer);
        return;
    }
    // The tube test skips emission before its offset/constructor RNG draws.
    // Existing particles, spawn accumulator and system lifetime still advance.
    if !owner_in_tube(&sim.substrate.entities, owner) {
        emit_smoke_particle(
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            rules,
            pst,
            id,
            timer,
            coords,
            target_coords,
        );
    }
    if let Some(sys) = sim.substrate.particle_systems.get_mut(id) {
        advance_spawn_timer(sys, pst, timer);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_smoke_particle(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    scenario_rng: &mut SimRng,
    native_unique_ids: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut crate::sim::world::AlphaShapes,
    rules: &RuleSet,
    pst: &ParticleSystemType,
    id: u64,
    timer: NativeF32Bits,
    coords: IVec3,
    target_coords: IVec3,
) {
    let radius = pst.spawn_radius.wrapping_add(1);
    let dx = particle_rng(&mut substrate.particle_systems, scenario_rng)
        .next_raw_modulo_signed(radius as u32);
    let dy = particle_rng(&mut substrate.particle_systems, scenario_rng)
        .next_raw_modulo_signed(radius as u32);
    if let Some(holds) = pst.holds_what {
        let coords = offset_coords(coords, dx, dy, 10);
        let mut p = Particle::new(
            holds,
            coords,
            target_coords,
            rules,
            substrate,
            scenario_rng,
            native_unique_ids,
            resolved_terrain,
            alpha_shapes,
        );
        if X87::compare(
            X87::load_f32(timer),
            X87::load_f32(pst.spawn_translucency_cutoff),
        ) == MaskedX87Ordering::Greater
        {
            p.translucency = p.translucency.wrapping_add(25);
        }
        let speed = X87::sub(
            X87::load_f32(p.velocity),
            X87::mul(
                X87::sub(X87::load_f32(timer), X87::load_i32(pst.spawn_frames)),
                X87::load_f32(NativeF32Bits::from_bits(0x3EB3_3333)),
            ),
        );
        p.velocity = X87::store_f32_masked_chop(speed);
        if X87::compare(speed, X87::load_i32(2)) == MaskedX87Ordering::Less {
            p.velocity = NativeF32Bits::from_bits(0x4000_0000);
        }
        if let Some(sys) = substrate.particle_systems.get_mut(id) {
            sys.particles.push(p);
        }
    }
}

/// Complete the main-thread RNG tail for a presented smoke system whose
/// existing particles and owner follow already ran on workers, and whose
/// emission is due this frame.
#[allow(clippy::too_many_arguments)]
pub(super) fn finish_smoke_emit(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    scenario_rng: &mut SimRng,
    native_unique_ids: &mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut crate::sim::world::AlphaShapes,
    rules: &RuleSet,
    id: u64,
    drift: bool,
    prune: bool,
) {
    let Some((type_id, timer, coords, target_coords)) = (|| {
        let presented = &mut substrate.particle_systems.presented;
        let sys = presented.systems.get_mut(&id)?;
        if drift {
            for p in &mut sys.particles {
                roll_drift(p, &mut presented.rng);
                if !p.marked_for_deletion {
                    p.coords = offset_coords(p.coords, p.drift_x, p.drift_y, 0);
                }
            }
            if prune {
                sys.particles.retain(|p| !p.marked_for_deletion);
            }
        }
        Some((sys.type_id, sys.spawn_timer, sys.coords, sys.target_coords))
    })() else {
        return;
    };
    let pst = rules.particle_system_type(type_id);
    emit_smoke_particle(
        substrate,
        scenario_rng,
        native_unique_ids,
        resolved_terrain,
        alpha_shapes,
        rules,
        pst,
        id,
        timer,
        coords,
        target_coords,
    );
    let retires = if let Some(sys) = substrate.particle_systems.presented.systems.get_mut(&id) {
        advance_spawn_timer(sys, pst, timer);
        sys.advance_lifetime();
        sys.done_spawning && sys.holds_no_particles()
    } else {
        false
    };
    if retires {
        substrate.particle_systems.retire_presented(id);
    }
}

fn emission_due(done: bool, alive: bool, timer: NativeF32Bits, frame: u32) -> bool {
    // gamemd traps on a zero period (`SpawnFrames=0`, or a negative
    // `Slowdown=` walking the timer through zero); VERA spawns nothing
    // that frame and the timer still moves on.
    !done
        && alive
        && (frame as i32).checked_rem(X87::ftol_i32_low_masked(X87::load_f32(timer))) == Some(0)
}

/// 62F1F3..62F218: the spawn accumulator (`+0xE8`) read as `timer` gains
/// Slowdown. The cutoff compares the UNSTORED sum: it can exceed the cutoff
/// although the chopped binary32 result equals the cutoff exactly.
fn advance_spawn_timer(
    sys: &mut super::ParticleSystem,
    pst: &ParticleSystemType,
    timer: NativeF32Bits,
) {
    let sum = X87::add(X87::load_f32(timer), X87::load_f32(pst.slowdown));
    sys.spawn_timer = X87::store_f32_masked_chop(sum);
    if X87::compare(sum, X87::load_f32(pst.spawn_cutoff)) == MaskedX87Ordering::Greater {
        sys.done_spawning = true;
    }
}

/// The smoke spawn's tube test (`0x0062F080..0x0062F098`, and Ares' UpdateSmoke
/// `10027DAA..10027E02`): the owner is a Foot (flag 4) whose signed tube byte
/// `+0x684` is not negative.
pub(super) fn owner_in_tube(entities: &EntityStore, owner: Option<u64>) -> bool {
    let Some(id) = owner else {
        return false;
    };
    let in_tube = entities.active_tube(id).is_some();
    entities
        .get(id)
        .is_some_and(|owner| owner.category().is_foot() && in_tube)
}

/// SmokeAI62C540 body; the shared dispatcher owns the subsequent EC tail.
pub(super) fn tick_particle(p: &mut Particle, pt: &ParticleType, frame: u32, rng: &mut SimRng) {
    if frame & 1 != 0 {
        roll_drift(p, rng);
    }
    tick_clock(p, pt);
}

fn roll_drift(p: &mut Particle, rng: &mut SimRng) {
    if (rng.next_u32() as i32).wrapping_abs() & 3 == 0 {
        let axis = (rng.next_u32() as i32).wrapping_abs() & 1;
        // Native wraps ABS BEFORE signed %3. INT_MIN therefore yields-3.
        let step = (rng.next_u32() as i32).wrapping_abs() % 3 - 1;
        let drift = if axis == 0 {
            &mut p.drift_x
        } else {
            &mut p.drift_y
        };
        *drift = drift.wrapping_add(step).clamp(-5, 5);
    }
    p.drift_z = 0;
}

fn tick_clock(p: &mut Particle, pt: &ParticleType) {
    if (p.animation_state as i8) < (pt.end_state_ai as i8)
        && super::system_ai::state_advance_due(p, pt.max_ec, pt.state_ai_advance)
    {
        p.animation_state = p.animation_state.wrapping_add(1);
        if p.animation_state == pt.end_state_ai && pt.delete_on_state_limit {
            p.marked_for_deletion = true;
        }
    }
    if X87::compare(X87::load_f32(p.velocity), X87::load_i32(3)) == MaskedX87Ordering::Greater {
        p.velocity = X87::store_f32_masked_chop(X87::sub(
            X87::load_f32(p.velocity),
            X87::load_f32(pt.deacc),
        ));
    }
}

/// MoveSmoke62D3F0: old-cell bridge admission precedes raw-coordinate commit.
/// The terrain is all it reads of the world.
pub(super) fn move_smoke(
    p: &mut Particle,
    pt: &ParticleType,
    wind: i32,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Result<(), super::spark_world::SparkWorldError> {
    let next = smoke_position(p, pt, wind, IVec3::new(p.drift_x, p.drift_y, p.drift_z));
    let deck = super::spark_world::smoke_bridge_deck(terrain, p.coords)?;
    if deck.is_some_and(|deck| {
        p.coords.z < deck
            && next.z >= deck.wrapping_sub(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS * 5 / 2)
    }) {
        p.marked_for_deletion = true;
    } else {
        p.coords = next;
    }
    Ok(())
}

fn smoke_position(p: &Particle, pt: &ParticleType, wind: i32, drift: IVec3) -> IVec3 {
    // MoveSmoke62D3F0 indexes its eight-entry tables with `[General]
    // WindDirection` unchecked, so a missing key (-1) or a value past 7 reads
    // whatever lies beside them. VERA gives such a value no wind.
    let (wind_dx, wind_dy) = usize::try_from(wind)
        .ok()
        .filter(|&i| i < SMOKE_WIND_DX.len())
        .map_or((0, 0), |i| (SMOKE_WIND_DX[i], SMOKE_WIND_DY[i]));
    let rise = X87::ftol_i32_low_masked(X87::load_f32(p.velocity)).wrapping_add(drift.z);
    offset_coords(
        p.coords,
        wind_dx.wrapping_mul(pt.wind_effect).wrapping_add(drift.x),
        wind_dy.wrapping_mul(pt.wind_effect).wrapping_add(drift.y),
        rise,
    )
}

fn offset_coords(p: IVec3, x: i32, y: i32, z: i32) -> IVec3 {
    IVec3::new(
        p.x.wrapping_add(x),
        p.y.wrapping_add(y),
        p.z.wrapping_add(z),
    )
}

/// gamemd traps on a zero radius (`Radius=` 0..7); the helper's zero modulus
/// makes VERA split both children at the parent's X and Y, with no draw.
fn symmetric_offset(radius: i32, rng: &mut SimRng) -> i32 {
    let offset = rng.next_raw_modulo_signed(radius as u32);
    if offset <= 0 {
        offset.wrapping_sub(radius)
    } else {
        offset.wrapping_add(radius)
    }
}

/// Inputs for presentation smoke. The only writes on a worker are to its
/// own systems. An emitter due to spawn, retire or interact with a bridge
/// runs in the ordered pass, as do Ares and mixed-particle systems.
pub(super) struct SmokeFrame<'a> {
    pub(super) terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) entities: &'a EntityStore,
    pub(super) anims: &'a crate::sim::anim_class::AnimStore,
    pub(super) voxels: &'a crate::sim::voxel_anim::VoxelAnimStore,
    pub(super) terrain_objects: &'a crate::sim::terrain_object::TerrainObjectStore,
    pub(super) rules: &'a RuleSet,
    pub(super) frame: u32,
}

impl SmokeFrame<'_> {
    fn follow(&self, sys: &super::ParticleSystem) -> Option<IVec3> {
        if let Some(anim_id) = sys.owner_anim {
            let origin = crate::sim::anim_class::anim_absolute_coord(
                self.entities,
                self.anims,
                self.terrain,
                anim_id,
            )?;
            return Some(offset_coords(
                IVec3::new(origin.x, origin.y, origin.z),
                sys.offset.x,
                sys.offset.y,
                sys.offset.z,
            ));
        }
        let owner = sys.owner_entity?;
        let origin = if let Some((entity, status)) = self.entities.get_with_status(owner) {
            if !entity.category().is_foot() {
                return None;
            }
            crate::sim::movement::ground_pose::object_get_coords(
                entity,
                status.on_bridge(),
                self.terrain,
            )
        } else {
            let cells = self
                .terrain
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            crate::sim::movement::ground_pose::target_get_coords(
                crate::sim::combat::TargetKind::Entity(owner),
                self.entities,
                self.voxels,
                self.terrain_objects,
                cells.as_ref(),
            )?
        };
        Some(offset_coords(
            IVec3::new(origin.x, origin.y, origin.z),
            sys.offset.x,
            sys.offset.y,
            sys.offset.z,
        ))
    }

    fn prepare(&self, id: u64, sys: &mut super::ParticleSystem) -> Option<PresentedVisit> {
        use crate::map::resolved_terrain::NativeCellQuery;
        use crate::rules::particle_system_type::ParticleSystemBehavesLike;

        let kind = self.rules.particle_system_type(sys.type_id);
        let timer = sys.spawn_timer;
        if kind.behaves_like != ParticleSystemBehavesLike::Smoke
            || sys.ares.is_some()
            || sys.owner_fire_link
        {
            return Some(PresentedVisit::Full(id));
        }
        let Some(grid) = self.terrain else {
            return Some(PresentedVisit::Full(id));
        };
        let cells = NativeCellQuery::canonical(grid);
        let grid_cells = grid.cells();
        for p in &sys.particles {
            let pt = self.rules.particle_type(p.type_id);
            if pt.behaves_like != ParticleBehavesLike::Smoke || p.marked_for_deletion {
                return Some(PresentedVisit::Full(id));
            }
            if pt.next_particle.is_some()
                && (p.lifetime_remaining == 1
                    || (pt.delete_on_state_limit
                        && p.animation_state.wrapping_add(1) == pt.end_state_ai))
            {
                return Some(PresentedVisit::Full(id));
            }
            let Some(cell_idx) = cells.find_world(p.coords.x, p.coords.y) else {
                return Some(PresentedVisit::Full(id));
            };
            if grid_cells[cell_idx].bridge_facts.has_structural_bridge() {
                return Some(PresentedVisit::Full(id));
            }
        }

        if let Some(coords) = self.follow(sys) {
            sys.coords = coords;
        }
        let odd_frame = self.frame & 1 != 0;
        let wind = self.rules.general.wind_direction();
        let mut any_marked = false;
        for p in &mut sys.particles {
            let pt = self.rules.particle_type(p.type_id);
            tick_clock(p, pt);
            super::system_ai::finish_lifetime(p);
            if p.marked_for_deletion {
                any_marked = true;
                continue;
            }
            // On odd frames the drift roll clears Z. Wind and rise are
            // independent of that draw, and the deck check used the old cell.
            let drift = if odd_frame {
                IVec3::ZERO
            } else {
                IVec3::new(p.drift_x, p.drift_y, p.drift_z)
            };
            p.coords = smoke_position(p, pt, wind, drift);
        }

        let will_emit = emission_due(sys.done_spawning, sys.alive(), timer, self.frame)
            && !owner_in_tube(self.entities, sys.owner_entity);

        if !odd_frame {
            if any_marked {
                sys.particles.retain(|p| !p.marked_for_deletion);
            }
            if will_emit {
                return Some(PresentedVisit::Emit(id));
            }
            advance_spawn_timer(sys, kind, timer);
            sys.advance_lifetime();
            if sys.done_spawning && sys.holds_no_particles() {
                return Some(PresentedVisit::Retire(id));
            }
            return None;
        }

        if will_emit {
            return Some(if sys.particles.is_empty() {
                PresentedVisit::Emit(id)
            } else {
                PresentedVisit::DriftEmit {
                    id,
                    prune: any_marked,
                }
            });
        }
        advance_spawn_timer(sys, kind, timer);
        sys.advance_lifetime();
        if any_marked {
            Some(PresentedVisit::DriftPrune(id))
        } else if sys.particles.is_empty() {
            (sys.done_spawning && sys.holds_no_particles()).then_some(PresentedVisit::Retire(id))
        } else {
            Some(PresentedVisit::Drift(id))
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum PresentedVisit {
    Full(u64),
    Drift(u64),
    DriftPrune(u64),
    Emit(u64),
    DriftEmit { id: u64, prune: bool },
    Retire(u64),
}

impl super::ParticleSystemStore {
    pub(super) fn prepare_presented(
        &mut self,
        frame: &SmokeFrame<'_>,
        batch: bool,
    ) -> Vec<PresentedVisit> {
        use smallvec::SmallVec;

        let presented = &mut self.presented;
        let mut walk = std::mem::take(&mut presented.walk);
        if !batch || presented.systems.len() < 64 {
            walk.extend(presented.systems.keys().copied().map(PresentedVisit::Full));
            return walk;
        }
        let mut runs: Vec<_> = presented
            .systems
            .live_chunks_mut(64)
            .map(|rows| (rows, SmallVec::<[PresentedVisit; 32]>::new()))
            .collect();
        crate::sim::parallel::for_each_mut(&mut runs, |(rows, visits)| {
            for (id, sys) in rows {
                if let Some(visit) = frame.prepare(id, sys) {
                    visits.push(visit);
                }
            }
        });
        let total: usize = runs.iter().map(|(_, visits)| visits.len()).sum();
        walk.reserve(total);
        for (_, visits) in runs {
            walk.extend_from_slice(&visits);
        }
        walk
    }

    /// Retain the single private stream and its exact interleaving with
    /// births, deaths and sparks in earlier systems.
    pub(super) fn finish_smoke_drift(&mut self, id: u64) {
        let presented = &mut self.presented;
        let Some(sys) = presented.systems.get_mut(&id) else {
            return;
        };
        for p in &mut sys.particles {
            roll_drift(p, &mut presented.rng);
            p.coords = offset_coords(p.coords, p.drift_x, p.drift_y, 0);
        }
    }

    /// Roll odd-frame drift across all pre-prune children, apply drift to
    /// survivors, drop expired children, and retire the system if finished.
    pub(super) fn finish_smoke_drift_and_prune(&mut self, id: u64) {
        let retires = {
            let presented = &mut self.presented;
            let Some(sys) = presented.systems.get_mut(&id) else {
                return;
            };
            for p in &mut sys.particles {
                roll_drift(p, &mut presented.rng);
                if !p.marked_for_deletion {
                    p.coords = offset_coords(p.coords, p.drift_x, p.drift_y, 0);
                }
            }
            sys.particles.retain(|p| !p.marked_for_deletion);
            sys.done_spawning && sys.holds_no_particles()
        };
        if retires {
            self.retire_presented(id);
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "smoke_native_tests.rs"]
mod native_tests;
