//! Per-tick particle-system AI dispatch.
//!
//! Drives each active system at its shared LogicVector slot. Gas, Smoke and
//! Fire remain in storage because synchronous damage can append children to
//! that same system; Spark and Railgun temporarily take/reinsert their owned
//! body.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::particle_system_type::ParticleSystemBehavesLike;
use crate::rules::particle_type::{ParticleBehavesLike, ParticleType};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::particles::ParticleSystem;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;
use thiserror::Error;

use super::spark::{
    SparkCollisionFacts, SparkKernelError, SparkMotionStep, begin_particle_tick,
    finish_particle_tick, gravity_as_stored_f32,
};
use super::spark_world::{SparkCollisionWorld, SparkWorldError};
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::combat::CombatLightRequest;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::particles::ParticleSystemStore;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::smudge_grid::SmudgeGrid;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::logic_objects::retire_particle;
use crate::sim::world::particle_rng;
use crate::sim::world::particle_stream;

// Errors retained at the production Spark begin/query/finish boundary and
// the Railgun particle body.
#[derive(Debug, Error)]
pub(crate) enum SparkSystemTickError {
    #[error(transparent)]
    Kernel(#[from] SparkKernelError),
    #[error(transparent)]
    World(#[from] SparkWorldError),
    #[error(transparent)]
    Railgun(#[from] super::railgun::RailgunParticleError),
}

/// The shared signed UID/EC cadence in Smoke62C540, Gas62C313 and
/// Fire62CBD6. EC is zero-extended; additions wrap before signed IDIV.
/// Smoke/Gas pass the type byte; Fire passes its constructor-adjusted byte.
/// Source: original gamemd, tools/spatial_oracle/damage_smoke.md.
///
/// gamemd traps on a zero divisor (`StateAIAdvance=0` with an even ID, `=255`
/// with an odd one) and on `INT_MIN / -1`; VERA calls the advance never due,
/// and the particle still ages out through its EC.
pub(super) fn state_advance_due(p: &super::Particle, max_ec: i32, advance: u8) -> bool {
    let numerator = p
        .native_unique_id()
        .wrapping_add(max_ec)
        .wrapping_sub(i32::from(p.lifetime_remaining as u16));
    let divisor = (p.native_unique_id() & 1) + i32::from(advance as i8);
    numerator.checked_rem(divisor) == Some(0)
}

/// Native particle AI and movement have no failure exit: every particle ages
/// and its system's destroy walk always runs. A particle VERA refuses (a
/// collision or ground input it does not model, e.g. a `LaserFence=` building
/// or a slope type above 20 in the cell) is marked here, so that walk retires
/// it instead of the system holding it for ever.
pub(super) fn retire_refused(p: &mut super::Particle, error: &dyn std::fmt::Display) {
    log::warn!(
        "particles: particle {} retired, its tick was refused: {error}",
        p.native_unique_id()
    );
    p.marked_for_deletion = true;
}

/// ParticleClass::AI_Dispatch62CE40 tail. Even a class body that returns
/// early or marks deletion still decrements EC once, with word wrap.
pub(super) fn finish_lifetime(p: &mut super::Particle) {
    p.lifetime_remaining = p.lifetime_remaining.wrapping_sub(1);
    if p.lifetime_remaining == 0 {
        p.marked_for_deletion = true;
    }
}

/// One AI_Dispatch62CE40 owner, selected by the PARTICLE's behavior rather
/// than its containing system. Spark retains its begin/query/finish boundary.
/// `source_house` and `owner` are the parent system's `+0xFC` and `+0xE0`.
pub(super) fn tick_particle(
    p: &mut super::Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    source_house: Option<InternedId>,
    owner: Option<u64>,
) {
    if let Err(error) =
        tick_particle_with_query(p, sim, rules, source_house, owner, |sim, rules, motion| {
            SparkCollisionWorld::new(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                rules,
            )?
            .query(motion)
        })
    {
        retire_refused(p, &error);
    }
}

fn tick_particle_with_query<F>(
    p: &mut super::Particle,
    sim: &mut Simulation,
    rules: &RuleSet,
    source_house: Option<InternedId>,
    owner: Option<u64>,
    mut query: F,
) -> Result<(), SparkSystemTickError>
where
    F: FnMut(
        &Simulation,
        &RuleSet,
        SparkMotionStep,
    ) -> Result<SparkCollisionFacts, SparkWorldError>,
{
    let pt = rules.particle_type(p.type_id);
    match pt.behaves_like {
        // ParticleClass::AI_Dispatch62CE40: unsigned >4 skips subtype AI
        // but still reaches the shared RemainingEC decrement at62CE86.
        ParticleBehavesLike::Unknown => {}
        ParticleBehavesLike::Smoke => {
            // Scenario's stream, or a presentation particle's own.
            let frame = sim.session.binary_frame();
            tick_smoke_particle(
                p,
                pt,
                frame,
                particle_stream(&mut sim.substrate.particle_systems, &mut sim.scenario_rng),
            );
            return Ok(()); // The Smoke arm's owner runs the lifetime tail.
        }
        // gamemd.exe ParticleClass::AI_Gas (0x0062BD50), 62C2C2..62C2DC:
        // read the parent system's +FC source House regardless of its own
        // BehavesLike. Smoke, Fire and Spark retain that same reference.
        // RESIDUAL: a Gas, Fire or Web child of a host of another behaviour
        // (mod data only) damages with the rules-only context below, not the
        // frame's: its kills' sounds wait for the next flush, and the overlay
        // table and extension callbacks (bounty text) are absent.
        ParticleBehavesLike::Gas => super::gas::tick_particle(
            p,
            sim,
            rules,
            source_house,
            owner,
            crate::sim::world::UninitContext::new(rules),
        )?,
        ParticleBehavesLike::Fire => super::fire::tick_particle(
            p,
            sim,
            rules,
            owner,
            &mut super::fire::LiveFire(crate::sim::world::UninitContext::new(rules)),
        ),
        ParticleBehavesLike::Spark => {
            let motion = begin_particle_tick(p, gravity_as_stored_f32(rules.general.gravity)?)?;
            let collision = query(sim, rules, motion)?;
            finish_particle_tick(
                p,
                motion,
                collision,
                pt.color_speed,
                pt.color_list.len(),
                particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng),
            )?;
            return Ok(()); // Spark finish calls the same lifetime owner.
        }
        ParticleBehavesLike::Railgun => {
            // Dispatch62CE81 -> AI_Railgun62C3A0, then the shared tail.
            super::railgun::tick_particle(
                p,
                pt,
                particle_rng(&mut sim.substrate.particle_systems, &mut sim.scenario_rng),
            )?;
        }
        // Firestorm 2.0 0x005A4400 (case 5) -> AI_Web 0x005A4310, then the
        // same tail (0x005A444C). A Gas or Web system runs its own Web
        // particles with its frame's context ([`super::gas::tick_system`]).
        ParticleBehavesLike::Web => {
            super::web::tick_particle(
                p,
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &mut sim.interner,
                &sim.terrain_objects,
                rules,
            );
            sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::empty());
        }
    }
    finish_lifetime(p);
    Ok(())
}

/// The Smoke arm of `ParticleClass::AI_Dispatch @ 0x0062CE40` with the shared
/// lifetime tail (`0x0062CE86`). AI_Smoke (`0x0062C540`) reads only the
/// particle, its type, the frame and the Scenario stream, so a system runs it
/// on the child where it is stored (VERA-only, same writes and draws). It
/// draws only on odd frames and takes the stream for writing only then.
pub(super) fn tick_smoke_particle(
    p: &mut super::Particle,
    pt: &ParticleType,
    frame: u32,
    rng: &mut SimRng,
) {
    super::smoke::tick_particle(p, pt, frame, rng);
    finish_lifetime(p);
}

/// `ParticleClass::Move_Dispatch @ 0x0062D5E0`, which AI_Gas, AI_Smoke and
/// AI_Fire call for each particle, by the particle's own behavior: Gas
/// (`0x0062D2A0`), Smoke (`0x0062D3F0`) or Fire (`0x0062D609`). Spark and
/// Railgun particles do not move here. A refused move leaves the particle
/// where it is and marks it; like a move's own bridge-deck mark, the next
/// destroy walk removes it.
pub(super) fn move_dispatch(
    p: &mut super::Particle,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &RuleSet,
) {
    let frame = binary_frame;
    if !move_in_place(p, rules, frame, terrain) {
        super::fire::move_fire(p, terrain, shared_cell_dummy);
    }
}

/// [`move_dispatch`] for every behavior but Fire: those moves read only the
/// frame and the terrain, so a system moves the child where it is stored
/// (VERA-only, same writes). Answers false, with nothing done, for a Fire
/// particle, whose move the caller gives the whole world.
pub(super) fn move_in_place(
    p: &mut super::Particle,
    rules: &RuleSet,
    frame: u32,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    let pt = rules.particle_type(p.type_id);
    let wind = rules.general.wind_direction();
    let moved = match pt.behaves_like {
        ParticleBehavesLike::Gas => super::gas::move_gas(p, pt, wind, frame, terrain),
        ParticleBehavesLike::Smoke => super::smoke::move_smoke(p, pt, wind, terrain),
        ParticleBehavesLike::Fire => return false,
        // Firestorm 2.0's move dispatch (0x005A4B30) leaves a Web particle
        // where it is, as it does Spark and Railgun.
        ParticleBehavesLike::Spark
        | ParticleBehavesLike::Railgun
        | ParticleBehavesLike::Web
        | ParticleBehavesLike::Unknown => Ok(()),
    };
    if let Err(error) = moved {
        retire_refused(p, &error);
    }
    true
}

/// One step of the Move and destroy walk AI_Smoke (`0x0062EDE0`) and AI_Gas
/// (`0x0062E6D0`) end with: over the first `count` children, last first
/// (`index` starts at `count`), an unmarked child takes [`move_dispatch`],
/// and the step answers the next marked one for its caller to destroy: add
/// its successors, take it out of the system and retire it. `None` ends the
/// walk. Children added during the walk wait for the next visit.
///
/// VERA-only, results unchanged: the system is found once for each run of
/// unmarked children, which move where they are stored. A marked child, and
/// an unmarked Fire one, takes a copy, and the system is found again after
/// it.
pub(super) fn next_marked_child(
    particle_systems: &mut ParticleSystemStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &RuleSet,
    system: u64,
    index: &mut usize,
) -> Option<super::Particle> {
    let frame = binary_frame;
    while *index > 0 {
        let sys = particle_systems.get_mut(system)?;
        let terrain = resolved_terrain;
        while *index > 0
            && let Some(p) = sys.particles.get_mut(*index - 1)
        {
            if p.marked_for_deletion || !move_in_place(p, rules, frame, terrain) {
                break;
            }
            *index -= 1;
        }
        if *index == 0 {
            return None;
        }
        *index -= 1;
        let Some(mut p) = sys.particles.get(*index).cloned() else {
            continue;
        };
        if p.marked_for_deletion {
            return Some(p);
        }
        move_dispatch(
            &mut p,
            resolved_terrain,
            shared_cell_dummy,
            binary_frame,
            rules,
        );
        particle_systems.commit_particle_tick(system, *index, p);
    }
    None
}

/// Dispatch one particle-system object at its current LogicVector slot.
///
/// The caller owns live-vector traversal. Keeping the per-object body here
/// preserves same-pass append and compacting-removal behavior instead of
/// snapshotting particle systems into a later global phase.
pub(crate) fn tick_particle_system(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    mut context: crate::sim::world::UninitContext<'_>,
) -> bool {
    let Some(sys) = sim.particle_systems().get(id) else {
        return false;
    };
    let behavior = rules.particle_system_type(sys.type_id).behaves_like;
    let ares = sys.ares.is_some();
    // AI_Railgun reads the done byte first (`0x0062F242`). Only a system
    // FireAt linked has a slot to lose; the others are not handed out.
    if sys.owner_fire_link {
        apply_fire_link_release(&mut sim.substrate, id);
    }
    // Ares 3.0 ParticleSystemClass_Update (Ares.dll 100290D0, hook 0x62FD60
    // at the AI's entry, returning to its `ret` at 0x62FE43): ExtData::Update
    // (10026C70) runs Ares' own Spark, Railgun or Smoke update, then the same
    // lifetime count and retirement as the stock tail, its records counted.
    if ares {
        let mut sys = sim.substrate.particle_systems.take_for_tick(id).unwrap();
        super::ares_system::update(
            &mut sys,
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.voxel_anims,
            &mut sim.substrate.particle_systems,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.lifecycle_outputs,
            &mut sim.combat_light_requests,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
        );
        sim.substrate.particle_systems.reinsert_after_tick(sys);
        finish_system_visit(&mut sim.substrate, id);
        sim.apply_call_follow_ups(rules, context.effects());
        return true;
    }
    // Firestorm 2.0 `ParticleSystemClass::AI_Web` 0x005A7170 walks its
    // particles as the Gas system does (see `super::web`).
    if matches!(
        behavior,
        ParticleSystemBehavesLike::Gas | ParticleSystemBehavesLike::Web
    ) {
        // Gas damage may synchronously kill another animal and append to this
        // same system. Retain its body in storage through those callbacks.
        super::gas::tick_system(sim, rules, id, context.reborrow());
    } else if behavior == ParticleSystemBehavesLike::Smoke {
        super::smoke::tick_system(sim, rules, id);
    } else if behavior == ParticleSystemBehavesLike::Fire {
        super::fire::tick_system(sim, rules, id, context.reborrow());
    } else {
        let mut sys = sim.substrate.particle_systems.take_for_tick(id).unwrap();
        // AI_Spark and AI_Railgun end with their per-particle half, which
        // reaches the world.
        if tick_one_system(
            &mut sys,
            &mut sim.substrate,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_outputs,
            &mut sim.combat_light_requests,
            &sim.map,
            &mut sim.alpha_shapes,
            rules,
        ) && let Err(error) = tick_spark_system_compat(&mut sys, sim, rules)
        {
            log::warn!(
                "particles: {behavior:?} system {} particle pass failed: {error}",
                sys.stable_id
            );
        }
        sim.substrate.particle_systems.reinsert_after_tick(sys);
    }
    finish_system_visit(&mut sim.substrate, id);
    sim.apply_call_follow_ups(rules, context.effects());
    true
}

/// An owner's `+0x304` release, applied before a read of the system's done
/// byte ([`super::ParticleSystem::apply_fire_link_release`]).
pub(super) fn apply_fire_link_release(object_substrate: &mut ObjectSubstrate, id: u64) {
    let substrate = &mut *object_substrate;
    if let Some(sys) = substrate.particle_systems.get_mut(id) {
        sys.apply_fire_link_release(&substrate.entities);
    }
}

/// The tail of `ParticleSystemClass::AI @ 0x0062FD60` after the subtype AI:
/// the lifetime count and the done-and-empty retirement.
pub(super) fn finish_system_visit(object_substrate: &mut ObjectSubstrate, id: u64) {
    let substrate = &mut *object_substrate;
    let Some(sys) = substrate.particle_systems.get_mut(id) else {
        return;
    };
    sys.apply_fire_link_release(&substrate.entities);

    // `ParticleSystemClass::AI @ 0x0062FD60`: decrement `+0xEC`, and when the
    // decremented value is exactly zero call vtable `+0xF8` — an entry
    // (`0x006301E0`) whose whole body is `*(byte*)(this+0xF8) = 1`. A negative
    // lifetime (`Lifetime=` absent, which is every stock Spark system) walks
    // past zero and never triggers it, exactly as here.
    sys.lifetime = sys.lifetime.wrapping_sub(1);
    if sys.lifetime == 0 {
        sys.mark_done_spawning();
    }

    // `alive && this[+0xF8] && particle_count == 0`, from the same function
    // (with Ares' records empty too, 10026C70).
    // The retirement is left for the world caller, which applies it when
    // this returns.
    let retires = sys.done_spawning && sys.holds_no_particles();
    if retires {
        object_substrate
            .call_follow_ups
            .push(crate::sim::world::CallFollowUp::Teardown(
                crate::sim::world::Teardown::RetireParticleSystem { id },
            ));
    }
}

/// Compatibility batch entry for focused particle tests. Production
/// dispatch uses `tick_particle_system` from the shared live-object walk.
#[cfg(test)]
pub fn tick_particle_systems(sim: &mut Simulation, rules: &RuleSet) {
    for id in sim.live_object_order_snapshot() {
        tick_particle_system(sim, rules, id, crate::sim::world::UninitContext::new(rules));
    }
}

/// The subtype AI of a system whose body leaves the store for it. Answers
/// whether its per-particle half ([`tick_spark_system_compat`]), which
/// AI_Spark and AI_Railgun end with, is due: the caller runs it next.
fn tick_one_system(
    sys: &mut ParticleSystem,
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    combat_light_requests: &mut FrameChannel<CombatLightRequest>,
    map: &WorldMap,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
) -> bool {
    let behaves_like = rules.particle_system_type(sys.type_id).behaves_like;
    match behaves_like {
        // SystemAI62FD60 skips subtype work (including child visits) for -1,
        // then still reaches its lifetime and retirement tail.
        ParticleSystemBehavesLike::Unknown => false,
        ParticleSystemBehavesLike::Smoke => unreachable!("Smoke retains its body during callbacks"),
        ParticleSystemBehavesLike::Gas | ParticleSystemBehavesLike::Web => {
            unreachable!("Gas and Web retain their body during callbacks")
        }
        ParticleSystemBehavesLike::Fire => unreachable!("Fire retains its body during callbacks"),
        ParticleSystemBehavesLike::Spark => {
            tick_spark(
                sys,
                substrate,
                rng,
                native_unique_ids_slot,
                combat_light_requests,
                map,
                alpha_shapes,
                rules,
            );
            true
        }
        ParticleSystemBehavesLike::Railgun => {
            super::railgun::tick_railgun_system(
                sys,
                substrate,
                session,
                rng,
                native_unique_ids_slot,
                lifecycle_outputs,
                map,
                alpha_shapes,
                rules,
            );
            true
        }
    }
}

/// gamemd-derived: `ParticleSystemClass::AI_Spark @ 0x0062E840` in its native
/// order — the burst/countdown/facing half here (`spark_spawn.rs`), then the
/// per-particle dispatch and the backward destroy walk at `0x0062ECE9`, which
/// reach the world: the caller runs them next ([`tick_one_system`]).
fn tick_spark(
    sys: &mut ParticleSystem,
    substrate: &mut ObjectSubstrate,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    combat_light_requests: &mut FrameChannel<CombatLightRequest>,
    map: &WorldMap,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
) {
    if let Err(error) = super::spark_spawn::spark_spawn_pass(
        sys,
        &mut *substrate,
        &mut *rng,
        &mut *native_unique_ids_slot,
        &mut *combat_light_requests,
        map.resolved_terrain.as_ref(),
        &mut *alpha_shapes,
        rules,
    ) {
        // Native has no failure exit, and the countdown at the end of the
        // spawn half runs every frame. A refused burst left it untouched, so
        // the system never finished spawning. It stops spawning here; the
        // particles it holds still age and retire below.
        log::warn!(
            "particles: Spark system {} stops spawning, its burst was refused: {error}",
            sys.stable_id
        );
        sys.spark_spawn_frames = 0;
        sys.mark_done_spawning();
    }
}

/// The per-particle half of `AI_Spark`: `ParticleClass::AI_Dispatch` forward
/// over every particle, then the backward destroy walk at `0x0062ED0E`.
///
/// Production dispatch reaches this through [`tick_particle_system`] after
/// [`tick_spark`] or AI_Railgun's spawn half; parity tests call the kernel
/// directly so both use the same begin/query/finish ownership boundary.
pub(crate) fn tick_spark_system_compat(
    sys: &mut ParticleSystem,
    sim: &mut Simulation,
    rules: &RuleSet,
) -> Result<(), SparkSystemTickError> {
    tick_spark_system_with_query(sys, sim, rules, |sim, rules, motion| {
        SparkCollisionWorld::new(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
        )?
        .query(motion)
    })
}

// Shared kernel behind both the production dispatch and the parity tests.
fn tick_spark_system_with_query<F>(
    sys: &mut ParticleSystem,
    sim: &mut Simulation,
    rules: &RuleSet,
    mut query: F,
) -> Result<(), SparkSystemTickError>
where
    F: FnMut(
        &Simulation,
        &RuleSet,
        SparkMotionStep,
    ) -> Result<SparkCollisionFacts, SparkWorldError>,
{
    for particle in &mut sys.particles {
        // Native `AI_Spark` has no failure exit: every particle ages and the
        // destroy walk below always runs. A VERA-only refusal (a collision
        // input it does not model, e.g. a `LaserFence=` building in the cell)
        // used to leave the loop here, so nothing in the system aged and it
        // never emptied. The refused particle is retired instead.
        if let Err(error) = tick_particle_with_query(
            particle,
            sim,
            rules,
            sys.owner_house,
            sys.owner_entity,
            &mut query,
        ) {
            log::warn!(
                "particles: Spark particle {} retired, its tick was refused: {error}",
                particle.stable_id()
            );
            particle.marked_for_deletion = true;
        }
    }

    // Native container cleanup walks backward so removals cannot perturb the
    // forward tick/RNG order of surviving particles.
    for index in (0..sys.particles.len()).rev() {
        if sys.particles[index].marked_for_deletion {
            let particle = sys
                .remove_expired_child(sys.particles[index].stable_id())
                .expect("the current child is present");
            retire_particle(
                &mut sim.substrate.call_follow_ups,
                &mut sim.substrate.particle_systems,
                particle,
            );
            sim.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        }
    }
    Ok(())
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    use crate::rules::ini_parser::IniFile;
    use crate::rules::particle_system_type::ParticleSystemTypeId;
    use crate::rules::particle_type::ParticleTypeId;
    use crate::sim::particles::{Particle, ParticleSystem};
    use glam::IVec3;

    #[test]
    fn mixed_hosts_preserve_gas_source_house_for_allied_and_enemy_receivers() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            // Ares runs Smoke and Spark hosts itself (hooks 0x62DF05, 0x62FD60)
            // and never visits their ParticleClass children.
            let behaviors: &[&str] = if ares_way {
                &["Fire"]
            } else {
                &["Smoke", "Fire", "Spark"]
            };
            for &behavior in behaviors {
                let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
                    "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
                 [TARGET]\nStrength=100\nArmor=light\n\
                 [ParticleSystems]\n0=HOST\n[HOST]\nBehavesLike={behavior}\n\
                 [Particles]\n0=CLOUD\n[CLOUD]\nBehavesLike=Gas\nMaxEC=100\n\
                 MaxDC=1\nDamage=5\nWarhead=PSYCH\nStateAIAdvance=3\n\
                 EndStateAI=10\nDeleteOnStateLimit=no\n[Warheads]\n0=PSYCH\n\
                 [PSYCH]\nPsychedelic=yes\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
                ));
                let rules = RuleSet::from_ini(&ini).unwrap();
                let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
                sim.session.set_binary_frame_for_test(1);
                let owner = sim.interner.intern("Americans");
                let host = crate::sim::particles::spawn::spawn_particle_system(
                    &mut sim.substrate,
                    &sim.interner,
                    &mut sim.terrain_objects,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.smudge_grid.as_ref(),
                    &mut sim.alpha_shapes,
                    rules.ps_type_id_by_name("HOST").unwrap(),
                    IVec3::ZERO,
                    None,
                    None,
                    IVec3::ZERO,
                    Some(owner),
                    &rules,
                )
                .unwrap();
                sim.substrate
                    .particle_systems
                    .get_mut(host)
                    .unwrap()
                    .done_spawning = true;
                let mut targets = Vec::new();
                for (country, x) in [("Americans", 20), ("Russians", 24)] {
                    let target = sim
                        .spawn_object("TARGET", country, x, 20, 0, &rules)
                        .unwrap();
                    let kind = rules.p_type_id_by_name("CLOUD").unwrap();
                    let cloud = Particle::new(
                        kind,
                        IVec3::new(i32::from(x) * 256 + 128, 5248, 0),
                        IVec3::ZERO,
                        &rules,
                        &mut sim.substrate,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        sim.map.resolved_terrain.as_ref(),
                        &mut sim.alpha_shapes,
                    );
                    sim.substrate
                        .particle_systems
                        .get_mut(host)
                        .unwrap()
                        .particles
                        .push(cloud);
                    targets.push(target);
                }
                assert!(tick_particle_system(
                    &mut sim,
                    &rules,
                    host,
                    crate::sim::world::UninitContext::new(&rules),
                ));
                assert!(
                    !sim.entities().get(targets[0]).unwrap().berserk.is_active(),
                    "{behavior}: the source house protects its ally from Psychedelic"
                );
                assert!(
                    sim.entities().get(targets[1]).unwrap().berserk.is_active(),
                    "{behavior}: the enemy control must reach the same real damage receiver"
                );
            }
        }
    }

    fn build_rules(behaves_like: &str, lifetime: i32) -> RuleSet {
        let ini_text = format!(
            "[General]\nWindDirection=1\n[ParticleSystems]\n\
             1=Sys\n\
             [Sys]\n\
             BehavesLike={behaves_like}\nHoldsWhat=<none>\n\
             SpawnCutoff=13\n\
             Lifetime={lifetime}\n",
        );
        RuleSet::from_ini(&IniFile::from_str(&ini_text)).expect("rules parse")
    }

    fn fake_system(type_id: ParticleSystemTypeId, lifetime: i32) -> ParticleSystem {
        let mut system = ParticleSystem::test_fixture(0, type_id, IVec3::ZERO);
        system.lifetime = lifetime;
        system
    }

    fn insert_live_system(
        substrate: &mut ObjectSubstrate,
        terrain_objects: &mut TerrainObjectStore,
        lifecycle_test_events: &mut LifecycleTestEvents,
        projectiles: &mut ProjectileStore,
        waves: &mut WaveStore,
        smudge_grid: Option<&SmudgeGrid>,
        mut system: ParticleSystem,
    ) -> u64 {
        let stable_id = substrate.allocate_stable_id();
        system.stable_id = stable_id;
        substrate.particle_systems.insert(system);
        assert!(crate::sim::world::reveal_particle_system(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *lifecycle_test_events,
            &mut *projectiles,
            &mut *waves,
            smudge_grid,
            stable_id
        ));
        stable_id
    }

    fn spark_rules(gravity: i32) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\nFixtureOnly=1\n[AudioVisual]\nGravity={gravity}\n\
             [Particles]\n1=SparkP\n\
             [SparkP]\nBehavesLike=Spark\nColorList=255,255,255,128,128,64\nColorSpeed=.13\n"
        ));
        RuleSet::from_ini(&ini).expect("Spark rules parse")
    }

    fn spark_particle(x: i32, lifetime: i16) -> Particle {
        let mut particle = Particle::test_fixture(ParticleTypeId(0), IVec3::new(x, 0, 100));
        particle.origin = IVec3::ZERO;
        particle.lifetime_remaining = lifetime;
        particle.start_rgb = [255; 3];
        particle
    }

    #[test]
    fn finite_lifetime_uses_common_deferred_finalizer() {
        let rules = build_rules("Smoke", 3);
        let mut sim = Simulation::new();
        let id = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), 1),
        );

        tick_particle_systems(&mut sim, &rules);

        assert!(sim.particle_systems().get(id).is_some());
        assert!(!sim.live_object_order_snapshot().contains(&id));
        assert_eq!(sim.substrate.pending_delete.object_ids(), vec![id]);

        sim.process_pending_delete();
        assert!(sim.particle_systems().get(id).is_none());
        assert!(sim.substrate.pending_delete.is_empty());
    }

    #[test]
    fn live_object_dispatch_ticks_particle_system_at_slot_and_preserves_compaction_skip() {
        let rules = build_rules("Smoke", 100);
        let mut sim = Simulation::new();
        let retiring = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), 1),
        );
        let successor = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), 3),
        );

        sim.object_ai_stage(Some(&rules));

        assert!(!sim.live_object_order_snapshot().contains(&retiring));
        assert_eq!(
            sim.particle_systems().get(successor).unwrap().lifetime,
            3,
            "removing the current live-vector slot shifts and skips its successor"
        );

        sim.object_ai_stage(Some(&rules));
        assert_eq!(
            sim.particle_systems().get(successor).unwrap().lifetime,
            2,
            "the surviving system runs on the next live-vector pass"
        );
    }

    #[test]
    fn infinite_lifetime_survives_when_empty() {
        let rules = build_rules("Smoke", -1);
        let mut sim = Simulation::new();
        insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), -1),
        );
        // -1 → -2, never == 0; marked stays false; survives.
        tick_particle_systems(&mut sim, &rules);
        assert_eq!(sim.particle_systems().len(), 1);
        assert_eq!(sim.live_object_order_snapshot().len(), 1);
    }

    #[test]
    fn spark_system_survives_a_tick_with_nothing_to_do() {
        // Spark may not retire a system early: the fixture system has
        // exhausted its spawn frames and holds no particles, so `AI_Spark`'s
        // guard at `0x0062E855` falls straight through and the lifetime alone
        // governs.
        let rules = build_rules("Spark", 100);
        let mut sim = Simulation::new();
        insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            fake_system(ParticleSystemTypeId(0), 100),
        );
        tick_particle_systems(&mut sim, &rules);
        assert_eq!(sim.particle_systems().len(), 1, "Spark should survive");
    }

    /// A refused collision query (a `LaserFence=` building under the spark,
    /// which only a mod sets) must not hold the system open: native
    /// `AI_Spark` has no failure exit and always reaches its destroy walk
    /// (`0x0062ECE9`). The particle is retired with no draw.
    #[test]
    fn refused_spark_query_retires_the_particle_without_a_draw() {
        let rules = spark_rules(6);
        let mut sim = Simulation::with_seed(456);
        let rng_before =
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario;
        let mut sys = fake_system(ParticleSystemTypeId(0), 100);
        sys.particles.push(spark_particle(11, 9));

        tick_spark_system_with_query(&mut sys, &mut sim, &rules, |_, _, _| {
            Err(SparkWorldError::MissingTerrain)
        })
        .unwrap();

        assert!(sys.particles.is_empty());
        assert_eq!(
            crate::sim::world::rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            rng_before
        );
    }

    fn smoke_host_rules(particle: &str) -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nFixtureOnly=1\n[AudioVisual]\nGravity=6\n\
             [ParticleSystems]\n1=Host\n[Host]\nBehavesLike=Smoke\n\
             [Particles]\n1=P\n[P]\n{particle}\n"
        )))
        .expect("host rules parse")
    }

    /// Ticks a finished Smoke system holding `particle` once and reports
    /// whether the system emptied and retired.
    fn smoke_host_retires_with(rules: &RuleSet, particle: Particle) -> bool {
        let mut sim = Simulation::with_seed(456);
        let mut system = fake_system(ParticleSystemTypeId(0), -1);
        system.done_spawning = true;
        system.particles.push(particle);
        let id = insert_live_system(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            &mut sim.waves,
            sim.map.smudge_grid.as_ref(),
            system,
        );
        tick_particle_systems(&mut sim, rules);
        sim.substrate.pending_delete.contains_object(&id)
    }

    /// `StateAIAdvance=0` with an even particle ID is a zero IDIV divisor in
    /// gamemd. VERA never advances the state; the particle still ages out.
    #[test]
    fn zero_state_advance_cadence_does_not_stop_a_particle_ageing() {
        let rules = smoke_host_rules("BehavesLike=Smoke\nStateAIAdvance=0\nEndStateAI=10");
        let mut particle = Particle::test_fixture(ParticleTypeId(0), IVec3::new(0, 0, 100));
        particle.lifetime_remaining = 1;
        assert!(smoke_host_retires_with(&rules, particle));
    }
}
