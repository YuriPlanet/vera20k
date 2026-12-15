//! Virus gas: the shared Scenario system, GasAI62BD50, Move62D2A0 and
//! reverse SystemAI62E6D0. Evidence: tools/spatial_oracle/virus_gas.
//!
//! The system stays in storage during damage: killing an animal can append a
//! particle synchronously. AI visits the original reverse list; the subsequent
//! Move/destruction walk includes those new births, as the original does.

use super::Particle;
use super::spark_world::{SparkCollisionWorld, SparkWorldError, constructor_ground_height};
use super::system_ai::SparkSystemTickError;
use super::wind::{GAS_WIND_DX, GAS_WIND_DY};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::particle_type::{ParticleBehavesLike, ParticleType, ParticleTypeId};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{
    EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, TerrainDamageEvent,
};
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::cell_objects;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::logic_objects::retire_particle;
use crate::sim::world::particle_rng;
use crate::sim::world::{Simulation, UninitContext};
use crate::util::native_x87::{MaskedX87Chop53 as X87, adjust_for_z_standard};
use glam::IVec3;

/// Setup684FF0..68503B constructs the literal GasCloudSys once after
/// ClearScene. Constructor62DC50 and the ordinary store own its ID/Logic.
pub(crate) fn initialize_gas_cloud_system(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
) -> Option<u64> {
    if let Some(id) = substrate.particle_systems.gas_cloud_system {
        return Some(id);
    }
    let kind = rules.ps_type_id_by_name("GasCloudSys")?;
    let id = spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        terrain,
        smudge_grid,
        alpha_shapes,
        kind,
        IVec3::new(0xA80, 0xA80, 0),
        None,
        None,
        IVec3::ZERO,
        None,
        rules,
    )?;
    substrate.particle_systems.gas_cloud_system = Some(id);
    Some(id)
}

/// ParticleSystem62E430: construct the explicit ParticleType and append.
/// +C4 is DynamicVector capacity, not ParticleSystemType.ParticleCap.
///
/// RESIDUAL: gamemd's gas spawners (`0x00425032`, `0x00518416`,
/// `0x005185AD`, `0x0074D0EF`) pass the cloud global `0x00A8ED78` to
/// `0x0062E430` with no null test, so once the cloud has retired the next
/// gas particle crashes gamemd at `0x0062E462`. VERA builds a new cloud
/// instead. The cloud retires only if a mod or map gives `[GasCloudSys]` a
/// `Lifetime=`; retail leaves it at -1, so stock play never gets here.
pub(crate) fn spawn_gas_particle(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    kind: ParticleTypeId,
    coords: IVec3,
    rules: &RuleSet,
) -> Option<u64> {
    let system = initialize_gas_cloud_system(
        &mut *substrate,
        interner,
        &mut *terrain_objects,
        &mut *native_unique_ids_slot,
        &mut *lifecycle_test_events,
        &mut *projectiles,
        &mut *waves,
        terrain,
        smudge_grid,
        &mut *alpha_shapes,
        rules,
    )?;
    let particle = Particle::new(
        kind,
        coords,
        IVec3::ZERO,
        rules,
        substrate,
        rng,
        native_unique_ids_slot,
        terrain,
        alpha_shapes,
    );
    let id = particle.stable_id();
    substrate
        .particle_systems
        .get_mut(system)?
        .particles
        .push(particle);
    Some(id)
}

/// Set the `GasDrift` words of a just-spawned gas particle. The gas AI consumes
/// these instead of the constructor's random Spark-style drift. Native stores
/// them through a `ParticleClass*` returned by `Spawn_Particle`; VERA keeps the
/// same particle in the shared GasCloudSys and finds its id here.
pub(crate) fn set_gas_drift(
    substrate: &mut ObjectSubstrate,
    particle_id: u64,
    drift: [i32; 3],
) -> bool {
    for system in substrate.particle_systems.systems.values_mut() {
        if let Some(particle) = system
            .particles
            .iter_mut()
            .find(|particle| particle.stable_id == particle_id)
        {
            particle.drift_x = drift[0];
            particle.drift_y = drift[1];
            particle.drift_z = drift[2];
            return true;
        }
    }
    false
}

mod flight;

/// Callbacks retain the system and can append new particles. The original
/// walk is the only order in which the random stream and damage advance.
pub(super) fn tick_system(
    sim: &mut Simulation,
    rules: &RuleSet,
    system: u64,
    mut context: UninitContext<'_>,
    batch: bool,
) {
    let Some(sys) = sim.particle_systems().get(system) else {
        return;
    };
    let (owner_house, owner_entity) = (sys.owner_house, sys.owner_entity);
    let frame = sim.session.binary_frame();
    let mut flight = if batch {
        flight::Batch::plan(
            &sys.particles,
            &sim.substrate.occupancy,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            frame,
            rules,
        )
    } else {
        None
    };
    let Some(walk) = sim
        .substrate
        .particle_systems
        .take_reverse_walk(system, |_| true)
    else {
        return;
    };
    let mut remaining = walk.as_slice();
    while !remaining.is_empty() {
        // Process a whole uninterrupted run in its own storage. A hit,
        // mixed child or refused query hands control back to the world
        // before any further draws. A callback can change the next slot.
        if batch
            && (frame & 1 != 0 || flight.is_some())
            && let Some((cloud, rng)) = sim
                .substrate
                .particle_systems
                .system_and_rng_mut(system, &mut sim.scenario_rng)
        {
            advance_local(
                &mut cloud.particles,
                &mut remaining,
                flight.as_ref(),
                rng,
                frame,
                rules,
            );
        }
        let Some((&(index, id), rest)) = remaining.split_first() else {
            break;
        };
        remaining = rest;
        let Some(mut p) = sim.particle_systems().particle_for_tick(system, index, id) else {
            continue;
        };
        match rules.particle_type(p.type_id).behaves_like {
            ParticleBehavesLike::Gas => {
                let prepared = flight.as_ref().and_then(|b| b.answer(index, p.coords));
                if let Err(error) = tick_particle(
                    &mut p,
                    sim,
                    rules,
                    owner_house,
                    owner_entity,
                    context.reborrow(),
                    prepared,
                ) {
                    super::system_ai::retire_refused(&mut p, &error);
                }
                super::system_ai::finish_lifetime(&mut p);
            }
            // A web's hits run in this system's frame, as Gas's do.
            ParticleBehavesLike::Web => {
                super::web::tick_particle(
                    &mut p,
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &mut sim.interner,
                    &sim.terrain_objects,
                    rules,
                );
                sim.apply_call_follow_ups(rules, context.effects());
                super::system_ai::finish_lifetime(&mut p);
            }
            _ => super::system_ai::tick_particle(&mut p, sim, rules, owner_house, owner_entity),
        }
        sim.substrate
            .particle_systems
            .commit_particle_tick(system, index, p);
        if flight.as_ref().is_some_and(|precomputed| {
            !precomputed.valid(
                &sim.substrate.occupancy,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
            )
        }) {
            flight = None;
        }
    }
    sim.substrate.particle_systems.return_walk(walk);
    // The Move and destroy walk takes in the births the AI walk appended.
    if batch
        && let Some(cloud) = sim.substrate.particle_systems.get_mut(system)
        && let Some(expired) =
            cloud.advance_cloud_positions(sim.map.resolved_terrain.as_ref(), frame, rules)
    {
        for parent in expired.into_iter().rev() {
            spawn_successor(
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                rules,
                system,
                &parent,
            );
            retire_particle(
                &mut sim.substrate.call_follow_ups,
                &mut sim.substrate.particle_systems,
                parent,
            );
            sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        }
        return;
    }
    let Some(count) = sim
        .particle_systems()
        .get(system)
        .map(|sys| sys.particles.len())
    else {
        return;
    };
    let mut index = count;
    while let Some(p) = super::system_ai::next_marked_child(
        &mut sim.substrate.particle_systems,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        sim.session.binary_frame(),
        rules,
        system,
        &mut index,
    ) {
        spawn_successor(
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            rules,
            system,
            &p,
        );
        let parent = sim
            .substrate
            .particle_systems
            .get_mut(system)
            .and_then(|sys| sys.remove_expired_child(p.stable_id()));
        if let Some(parent) = parent {
            retire_particle(
                &mut sim.substrate.call_follow_ups,
                &mut sim.substrate.particle_systems,
                parent,
            );
            sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        }
    }
}

fn spawn_successor(
    objects: &mut ObjectSubstrate,
    rng: &mut SimRng,
    identities: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&ResolvedTerrainGrid>,
    shapes: &mut AlphaShapes,
    rules: &RuleSet,
    system: u64,
    p: &Particle,
) {
    let pt = rules.particle_type(p.type_id);
    if let Some(next) = pt.next_particle {
        let coords = offset(p.coords, pt.next_particle_offset);
        let mut child = Particle::new(
            next,
            coords,
            IVec3::ZERO,
            rules,
            objects,
            rng,
            identities,
            terrain,
            shapes,
        );
        //62E7EB..62E811 copies E4 and C0/C4/C8, not translucency
        //or CC/D0/D4. The constructor still takes its lifetime draw.
        child.velocity = p.velocity;
        [child.drift_x, child.drift_y, child.drift_z] = [p.drift_x, p.drift_y, p.drift_z];
        objects
            .particle_systems
            .get_mut(system)
            .unwrap()
            .particles
            .push(child);
    }
}

/// Complete Gas body; the dispatcher separately owns its word-EC tail.
/// Shared Spark query/reflection owners implement the identical bridge,
/// ground/contact, building/wall and slope-matrix dependency. An `Err` is a
/// cell VERA's query refuses; the caller retires the particle.
/// A child due to deal damage can still use its prepared collision.
/// Drift, damage and expiry remain in the original reverse order.
pub(super) fn tick_particle(
    p: &mut Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_house: Option<InternedId>,
    owner: Option<u64>,
    context: UninitContext<'_>,
    prepared: Option<flight::Flight>,
) -> Result<(), SparkSystemTickError> {
    let pt = rules.particle_type(p.type_id);
    if sim.session.binary_frame() & 1 == 0 {
        roll_drift(
            p,
            particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng),
            rules.particle_gas_max_drift_speed(p.type_id),
        );
        if let Some(step) = prepared {
            step.apply(p);
        } else {
            let terrain = sim.map.resolved_terrain.as_ref();
            p.motion = flight::vertical(rules);
            let world = if terrain.is_some() {
                Some(SparkCollisionWorld::new(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.interner,
                    terrain,
                    sim.map.overlay_grid.as_ref(),
                    rules,
                )?)
            } else {
                None
            };
            flight::probe(p.coords, p.motion, terrain, world.as_ref())?.apply(p);
        }
    }
    p.damage_counter = p.damage_counter.wrapping_sub(1);
    if p.damage_counter == 0 && pt.damage != 0 {
        p.damage_counter = pt.max_dc as i16;
        apply_damage(p, sim, rules, owner_house, owner, context);
    }
    animate(p, pt);
    Ok(())
}

#[inline]
fn roll_drift(p: &mut Particle, rng: &mut SimRng, max_drift_speed: i32) {
    // 0x0062BD93..0x0062BE05: each draw takes its absolute value before
    // the bit test or the IDIV, so a raw i32::MIN gives a delta of -3.
    let mut draw = |divisor| crate::sim::rng::abs_before_modulo(rng.next_u32(), divisor);
    if draw(8) == 0 {
        let x_axis = draw(2) == 0;
        let delta = draw(3) - 1;
        if x_axis {
            p.drift_x = p.drift_x.wrapping_add(delta);
        } else {
            p.drift_y = p.drift_y.wrapping_add(delta);
        }
        // 0x0062BE30: Phobos replaces the native `-2`/`2` bounds with the
        // particle type's `Gas.MaxDriftSpeed=` and the same ordered tests.
        p.drift_x = clamp_gas_drift(p.drift_x, max_drift_speed);
        p.drift_y = clamp_gas_drift(p.drift_y, max_drift_speed);
    }
}

/// Phobos' ordered bounds checks (`0x0062BE30..0x0062BE60`): first `> max`,
/// then `< -max`. Native `0x0062BE1D..0x0062BE60` checks the lower bound
/// first; the order only differs when `Gas.MaxDriftSpeed=` is negative.
#[inline]
fn clamp_gas_drift(value: i32, max_drift_speed: i32) -> i32 {
    let min_drift_speed = max_drift_speed.wrapping_neg();
    if value > max_drift_speed {
        max_drift_speed
    } else if value < min_drift_speed {
        min_drift_speed
    } else {
        value
    }
}

#[inline]
fn animate(p: &mut Particle, pt: &ParticleType) {
    if super::system_ai::state_advance_due(p, pt.max_ec, pt.state_ai_advance) {
        p.animation_state = p.animation_state.wrapping_add(1);
    }
    if p.animation_state == pt.end_state_ai {
        if pt.delete_on_state_limit {
            p.marked_for_deletion = true;
        } else {
            p.animation_state = 0;
        }
    }
}

/// Only child state and the parent's random stream are writable here.
fn advance_local(
    particles: &mut [Particle],
    remaining: &mut &[(usize, u64)],
    flight: Option<&flight::Batch>,
    rng: &mut SimRng,
    frame: u32,
    rules: &RuleSet,
) {
    while let Some((&(index, id), rest)) = remaining.split_first() {
        let Some(p) = particles.get_mut(index).filter(|p| p.stable_id() == id) else {
            break;
        };
        let pt = rules.particle_type(p.type_id);
        if pt.behaves_like != ParticleBehavesLike::Gas || (p.damage_counter == 1 && pt.damage != 0)
        {
            break;
        }
        if frame & 1 == 0 {
            let Some(answer) = flight.and_then(|batch| batch.answer(index, p.coords)) else {
                break;
            };
            roll_drift(p, rng, rules.particle_gas_max_drift_speed(p.type_id));
            answer.apply(p);
        }
        p.damage_counter = p.damage_counter.wrapping_sub(1);
        animate(p, pt);
        super::system_ai::finish_lifetime(p);
        *remaining = rest;
    }
}

/// `owner` is the system's owner (`+0xE0`); only Ares reads it here.
fn apply_damage(
    p: &Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_house: Option<InternedId>,
    owner: Option<u64>,
    mut context: UninitContext<'_>,
) {
    let pt = rules.particle_type(p.type_id);
    // RESIDUAL: a Damage particle with no Warhead= passes a null warhead
    // (0x0062C2ED); this skips the call. Every retail Gas type names one.
    let Some(warhead) = pt.warhead.as_deref() else {
        return;
    };
    let warhead = sim.interner.intern(warhead);
    // GetCellAt (0x00565738..0x00565754) truncates toward zero; the shift
    // differs only at a negative coordinate, which no gas particle reaches.
    let cell = ((p.coords.x >> 8) as u16, (p.coords.y >> 8) as u16);
    let ares = rules.ares_form();
    if ares {
        let range = f64::from_bits(pt.ares_damage_range.bits());
        if range > 0.0 {
            let mut items = [(CellObjectMember::Entity(0), (0u16, 0u16)); 256];
            let count = gather_in_range(
                p,
                range,
                sim.entities(),
                &sim.substrate.occupancy,
                &sim.terrain_objects,
                sim.map.resolved_terrain.as_ref(),
                &mut items,
            );
            for &(member, cell) in &items[..count] {
                let alive = match member {
                    CellObjectMember::Entity(id) => sim
                        .entities()
                        .core_of(id)
                        .is_some_and(|core| core.status().is_object_alive() && core.is_alive()),
                    CellObjectMember::Terrain(id) => sim
                        .terrain_objects
                        .objects()
                        .get(&id)
                        .is_some_and(|e| e.is_live() && e.health() > 0),
                };
                let Some(at) =
                    member_position(sim.entities(), &sim.terrain_objects, member).filter(|_| alive)
                else {
                    continue;
                };
                let distance = adjust_for_z_standard(
                    p.coords
                        .y
                        .wrapping_sub(at.y)
                        .wrapping_abs()
                        .wrapping_add(p.coords.x.wrapping_sub(at.x).wrapping_abs()),
                );
                match member {
                    CellObjectMember::Entity(id) => {
                        sim.commit_direct_damage_receiver(
                            rules,
                            context.registry(),
                            EntityDamageEvent::direct_receiver(
                                id,
                                pt.damage,
                                distance,
                                RAD_NO_ATTACKER,
                                owner_house,
                                warhead,
                                ReceiverCallFlags {
                                    ignore_defenses: false,
                                    arg6: false,
                                },
                            ),
                            context.effects(),
                        );
                    }
                    CellObjectMember::Terrain(id) => {
                        sim.commit_direct_terrain_damage_receiver(
                            rules,
                            context.registry(),
                            TerrainDamageEvent {
                                damage_writeback: None,
                                stable_id: id,
                                rx: cell.0,
                                ry: cell.1,
                                damage: pt.damage,
                                distance_leptons: distance,
                                warhead_ref: warhead,
                                near_center_ic_isolation_eligible: false,
                            },
                            false,
                            context.effects(),
                        );
                    }
                }
            }

            return;
        }
    }
    let mut current = cell_objects(
        &sim.substrate.occupancy,
        &sim.terrain_objects,
        cell,
        MovementLayer::Ground,
    )
    .next();
    while let Some(member) = current {
        //62C293 captures NextObject before its synchronous damage callback.
        let next = {
            let mut members = cell_objects(
                &sim.substrate.occupancy,
                &sim.terrain_objects,
                cell,
                MovementLayer::Ground,
            );
            members.find(|candidate| *candidate == member);
            members.next()
        };
        let coords = match member {
            CellObjectMember::Entity(id) => sim
                .entities()
                .get_with_core(id)
                .filter(|(_, core)| core.status().is_object_alive() && core.is_alive())
                .map(|(e, _)| crate::sim::movement::ground_pose::position_world_coord(&e.position)),
            CellObjectMember::Terrain(id) => sim
                .terrain_objects
                .objects()
                .get(&id)
                .filter(|e| e.is_live() && e.health() > 0)
                .map(|e| {
                    let c = e.world_coord();
                    crate::sim::components::DriveCoord {
                        x: c.x,
                        y: c.y,
                        z: c.z,
                    }
                }),
        };
        if let Some(coords) = coords {
            let distance = adjust_for_z_standard(
                p.coords
                    .x
                    .wrapping_sub(coords.x)
                    .wrapping_abs()
                    .wrapping_add(p.coords.y.wrapping_sub(coords.y).wrapping_abs()),
            );
            // Ares 3.0 ParticleClass_Update_Gas (1005CFE0, hook 0x62C2ED):
            // a Techno system owner is the attacker and its house the source.
            let (attacker, owner_house) = match owner
                .filter(|_| rules.particles_name_techno_attacker())
                .and_then(|id| sim.entities().get(id).map(|techno| (id, techno.owner())))
            {
                Some((id, house)) => (id, Some(house)),
                None => (RAD_NO_ATTACKER, owner_house),
            };
            match member {
                CellObjectMember::Entity(id) => {
                    sim.commit_direct_damage_receiver(
                        rules,
                        context.registry(),
                        EntityDamageEvent::direct_receiver(
                            id,
                            pt.damage,
                            distance,
                            attacker,
                            owner_house,
                            warhead,
                            ReceiverCallFlags {
                                ignore_defenses: false,
                                arg6: false,
                            },
                        ),
                        context.effects(),
                    );
                }
                CellObjectMember::Terrain(id) => {
                    // RESIDUAL: under Ares, hook 0x62C2ED (1005CFE0) also
                    // passes the attacker to a tree, which Ares Culling (hook
                    // 0x5F5456) reads; the terrain receiver takes none, so a
                    // Culling= Wood= gas warhead never culls one. Mod data only.
                    sim.commit_direct_terrain_damage_receiver(
                        rules,
                        context.registry(),
                        TerrainDamageEvent {
                            damage_writeback: None,
                            stable_id: id,
                            rx: cell.0,
                            ry: cell.1,
                            damage: pt.damage,
                            distance_leptons: distance,
                            warhead_ref: warhead,
                            near_center_ic_isolation_eligible: false,
                        },
                        // 0x0062C2DC..0x0062C300 push IgnoreDefenses = 0.
                        false,
                        context.effects(),
                    );
                }
            }
        }
        current = next;
    }
}

fn member_position(
    entities: &crate::sim::entity_store::EntityStore,
    terrain_objects: &TerrainObjectStore,
    member: CellObjectMember,
) -> Option<IVec3> {
    match member {
        CellObjectMember::Entity(id) => entities.get(id).map(|e| {
            let c = crate::sim::movement::ground_pose::position_world_coord(&e.position);
            IVec3::new(c.x, c.y, c.z)
        }),
        CellObjectMember::Terrain(id) => terrain_objects.objects().get(&id).map(|e| {
            let c = e.world_coord();
            IVec3::new(c.x, c.y, c.z)
        }),
    }
}

/// Ares DamageRange gathers at most 256 distinct recipients on the ground
/// layer in cell spread order. Later callbacks can invalidate this list.
fn gather_in_range(
    p: &Particle,
    range: f64,
    entities: &crate::sim::entity_store::EntityStore,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    items: &mut [(CellObjectMember, (u16, u16))],
) -> usize {
    let leptons = range * 256.0;
    let range_sq = leptons * leptons;
    let spread = libm::ceil(range) as i32;
    let center = (p.coords.x >> 8, p.coords.y >> 8);
    // The vector lives in a 0x100-entry stack buffer it cannot grow.
    let mut count = 0;
    for (dx, dy) in crate::sim::cell_rect::cell_spread_offsets(spread.max(0) as usize) {
        let (Ok(rx), Ok(ry)) = (
            u16::try_from(center.0 + i32::from(dx)),
            u16::try_from(center.1 + i32::from(dy)),
        ) else {
            continue;
        };
        if terrain.is_none_or(|terrain| terrain.cell(rx, ry).is_none()) {
            continue;
        }
        // The gathering only reads the world; the damage below runs on `items`.
        for member in cell_objects(occupancy, terrain_objects, (rx, ry), MovementLayer::Ground) {
            let Some(at) = member_position(entities, terrain_objects, member) else {
                continue;
            };
            let delta = |a: i32, b: i32| f64::from(a.wrapping_sub(b));
            let (dx, dy, dz) = (
                delta(at.x, p.coords.x),
                delta(at.y, p.coords.y),
                delta(at.z, p.coords.z),
            );
            if dz * dz + dx * dx + dy * dy <= range_sq
                && count < items.len()
                && !items[..count].iter().any(|(item, _)| *item == member)
            {
                items[count] = (member, (rx, ry));
                count += 1;
            }
        }
    }
    count
}

fn ground(terrain: Option<&ResolvedTerrainGrid>, coords: IVec3) -> Result<i32, SparkWorldError> {
    Ok(constructor_ground_height(terrain, coords.x, coords.y)?.unwrap_or(0))
}

/// MoveGas62D2A0. The frame and the terrain are all it reads of the world.
pub(super) fn move_gas(
    p: &mut Particle,
    pt: &ParticleType,
    wind: i32,
    frame: u32,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Result<(), SparkWorldError> {
    p.coords = destination(p, pt, wind, frame, terrain)?;
    Ok(())
}

fn wind_step(mut coords: IVec3, pt: &ParticleType, wind: i32, frame: u32) -> IVec3 {
    let frame = frame as i32;
    // gamemd divides by `10 / WindEffect` (zero above 10) and indexes its
    // eight-entry tables with `[General] WindDirection` unchecked. VERA gives
    // either value no wind, as Smoke does.
    let wind = usize::try_from(wind)
        .ok()
        .filter(|&i| i < GAS_WIND_DX.len());
    if pt.wind_effect > 0
        && frame.checked_rem(10 / pt.wind_effect) == Some(0)
        && let Some(wind) = wind
    {
        coords.x = coords.x.wrapping_add(GAS_WIND_DX[wind]);
        coords.y = coords.y.wrapping_add(GAS_WIND_DY[wind]);
    }
    coords
}

fn destination(
    p: &Particle,
    pt: &ParticleType,
    wind: i32,
    frame: u32,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Result<IVec3, SparkWorldError> {
    let mut coords = wind_step(p.coords, pt, wind, frame);
    if frame & 1 != 0 {
        if !p.motion[0].is_zero() {
            coords.x = X87::ftol_i32_low_masked(X87::add(
                X87::load_i32(coords.x),
                X87::load_f32(p.motion[0]),
            ));
        }
        if !p.motion[1].is_zero() {
            coords.y = X87::ftol_i32_low_masked(X87::add(
                X87::load_i32(coords.y),
                X87::load_f32(p.motion[1]),
            ));
        }
        let floor = ground(terrain, coords)?.wrapping_add(5);
        if coords.z > floor {
            coords.z = coords.z.wrapping_sub(coords.z.wrapping_sub(floor).min(2));
        }
        coords = offset(coords, IVec3::new(p.drift_x, p.drift_y, p.drift_z));
        coords.z = coords.z.max(ground(terrain, coords)?.wrapping_add(5));
    }
    Ok(coords)
}

fn offset(coords: IVec3, delta: IVec3) -> IVec3 {
    IVec3::new(
        coords.x.wrapping_add(delta.x),
        coords.y.wrapping_add(delta.y),
        coords.z.wrapping_add(delta.z),
    )
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    fn rolled_once(mut p: Particle, max_drift_speed: i32) -> Particle {
        let mut rng = SimRng::new(7);
        let before = (p.drift_x, p.drift_y);
        for _ in 0..4096 {
            roll_drift(&mut p, &mut rng, max_drift_speed);
            if (p.drift_x, p.drift_y) != before {
                return p;
            }
        }
        panic!("the seeded stream never produced a drift roll");
    }

    /// `0x0062BE30`: the type's limit replaces the native `-2`/`2` bounds.
    #[test]
    fn gas_drift_clamps_both_axes_to_the_type_limit() {
        let mut p = Particle::test_fixture(ParticleTypeId(0), IVec3::ZERO);
        p.drift_x = 4;
        p.drift_y = -4;
        let p = rolled_once(p, 1);
        assert_eq!((p.drift_x, p.drift_y), (1, -1));
    }

    /// A zero limit freezes both drift words, as `Gas.MaxDriftSpeed=0` should.
    #[test]
    fn zero_gas_drift_limit_freezes_the_drift() {
        let mut p = Particle::test_fixture(ParticleTypeId(0), IVec3::ZERO);
        p.drift_x = 5;
        p.drift_y = -5;
        let p = rolled_once(p, 0);
        assert_eq!((p.drift_x, p.drift_y), (0, 0));
    }

    /// Phobos' order is `> max` first, then `< -max`; a negative limit therefore
    /// inverts the range and must not use `i32::clamp`.
    #[test]
    fn negative_limit_keeps_the_ordered_bounds_checks() {
        assert_eq!(clamp_gas_drift(0, -1), -1);
        assert_eq!(clamp_gas_drift(5, -1), -1);
        assert_eq!(clamp_gas_drift(-5, -1), 1);
    }
}
