//! Behavior-3 Spark burst spawning — the front half of
//! `ParticleSystemClass::AI_Spark @ 0x0062E840`.
//!
//! `system_ai.rs` owns the back half (the per-particle dispatch and the
//! backward destroy walk) and `spark.rs` owns the per-particle kernel. This
//! module owns only what happens *before* those: the burst gate, the burst
//! size, the three shared direction draws, per-particle construction and
//! velocity, the spawn countdown, and the facing walk.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on rules/, util/ and the rest of sim/.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use glam::IVec3;
use thiserror::Error;

use super::{Particle, ParticleSystem};
use crate::rules::particle_type::ParticleType;
use crate::rules::ruleset::RuleSet;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::rng::SimRng;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::particle_rng;
use crate::sim::world::unlimbo_particle_alpha_shape;
use crate::util::native_random::RANDOM_RANGED_UNIT_SCALE;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, NativeX87Error, X87Chop53, X87Ordering, X87Value, sqrt_approx_f32,
};

/// `Random__RandomRanged(0, 0x7ffffffe)`'s inclusive top, as used by every
/// unit-interval probability gate in the Spark path.
const MAX_RANDOM_RANGED_SAMPLE: u32 = 0x7fff_fffe;

/// `FCOM double ptr [0x007E5138]` — the lower facing-walk threshold.
const FACING_STEP_DOWN_THRESHOLD: NativeF64Bits = NativeF64Bits::from_bits(0x3fd3_3333_3333_3333);

/// `FCOMP double ptr [0x007E3558]` — the upper facing-walk threshold.
const FACING_STEP_UP_THRESHOLD: NativeF64Bits = NativeF64Bits::from_bits(0x3fe3_3333_3333_3333);

/// `CMP EAX,0x11` at `0x0062ECB5` — the floor the -3 step clamps to.
const FACING_MIN: i32 = 0x11;
/// `CMP EAX,0x29` at `0x0062ECD9` — the ceiling the +3 step clamps to.
const FACING_MAX: i32 = 0x29;
/// `ADD EAX,-0x3` / `ADD EAX,0x3` — the facing walk's step size.
const FACING_STEP: i32 = 3;

#[derive(Debug, Error, PartialEq, Eq)]
pub(crate) enum SparkSpawnError {
    #[error("spark spawn x87 evaluation failed: {0}")]
    X87(#[from] NativeX87Error),
    #[error(transparent)]
    World(#[from] super::spark_world::SparkWorldError),
}

/// Run one tick of `AI_Spark`'s spawn half against `sys`.
///
/// gamemd-derived: `ParticleSystemClass::AI_Spark @ 0x0062E840`. The entire
/// body below sits under `if (*(int *)(sys + 0xF0) > 0)` at `0x0062E84E`; a
/// system that has finished spawning falls straight through to the per-particle
/// dispatch, which is `system_ai.rs`'s half.
///
/// RNG order is the parity point and is fixed by the disassembly:
/// 1. the burst gate draw, skipped entirely when `SparkSpawnFrames == 1`
///    (`CMP EAX,0x1 / JZ 0x0062E89E`);
/// 2. the burst-size draw;
/// 3. three shared direction draws, taken unconditionally and *before* the
///    particle loop, whose values are dead (see the comment at their site);
/// 4. per particle — one constructor lifetime draw, an optional constructor
///    colour draw, then three velocity draws;
/// 5. one facing-walk draw, taken even when the burst gate refused.
pub(super) fn spark_spawn_pass(
    sys: &mut ParticleSystem,
    substrate: &mut ObjectSubstrate,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    combat_light_requests: &mut FrameChannel<crate::sim::combat::CombatLightRequest>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
) -> Result<(), SparkSpawnError> {
    if sys.spark_spawn_frames <= 0 {
        return Ok(());
    }

    let pst = rules.particle_system_type(sys.type_id);
    let particle_cap = pst.particle_cap;
    let holds_what = pst.holds_what;
    let spawn_spark_percentage = pst.spawn_spark_percentage;
    let spawn_direction = pst.spawn_direction;
    let system_coords = sys.coords;

    // (1) Burst gate. `SparkSpawnFrames == 1` bursts unconditionally and
    // consumes no draw; otherwise `scaled <= SpawnSparkPercentage`, taken from
    // `FCOMP double ptr [ECX + 0x2f8]` / `TEST AH,0x41` at
    // `0x0062E88D`..`0x0062E895` — C0|C3, so less-than OR equal.
    let bursts = if sys.spark_spawn_frames == 1 {
        true
    } else {
        let scaled = scaled_unit_draw(particle_rng(&mut substrate.particle_systems, &mut *rng))?;
        matches!(
            X87Chop53::compare(scaled, X87Chop53::load_f64(spawn_spark_percentage)?),
            X87Ordering::Less | X87Ordering::Equal
        )
    };

    if bursts {
        // (2) Burst size: `|Next()| % (cap / 2) + (cap / 2)`, the halving being
        // `CDQ; SUB EAX,EDX; SAR ECX,1` — truncation toward zero. A negative
        // half still takes its draw (`0x0062E8AA`) and gives a count below
        // one, so nothing spawns. RESIDUAL: `half == 0` (a `ParticleCap` of
        // -1..=1, mod data only) skips the draw where native's `IDIV` by zero
        // raises `#DE`. Every stock Spark system authors 6, 7, 15 or 20.
        let half = particle_cap / 2;
        let burst = if half == 0 {
            0
        } else if half < 0 {
            particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32();
            0
        } else {
            // `0x0062E8C2..0x0062E8CC`: a raw i32::MIN keeps its sign through
            // the absolute value, so its remainder is negative.
            crate::sim::rng::abs_before_modulo(
                particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32(),
                half,
            ) + half
        };

        // AI_Spark62E840 dispatches the held particle's own behavior; the
        // system writes its shared +10C velocity regardless of that behavior.
        // Null (<none>) retains the existing safety skip for native's invalid
        // array[-1] route. Missing HoldsWhat binds a real empty-named type.
        if let Some(particle_type_id) = holds_what {
            let particle_type = rules.particle_type(particle_type_id);

            // (3) Three shared draws, taken unconditionally at `0x0062E8EF`,
            // `0x0062E903` and `0x0062E90E`. Native divides them (crossed: the
            // first by `YVelocity` onto Y, the second by `XVelocity` onto X,
            // the third by `ZVelocityRange` onto Z) and stores the results —
            // but the only reader is the `ParticleSystem+0xF9` arm of the fold
            // below, and `+0xF9` has no setter anywhere in the image. Its two
            // writes are both `MOV byte ptr [ESI+0xf9],BL` in the constructors
            // (`0x0062DD0A`, `0x0062DFA0`) with `BL` zeroed at `0x0062DC62`, so
            // the byte is permanently 0 and the divided values are dead. The
            // draws themselves are NOT dead: they advance the shared stream, so
            // they are taken here and their results deliberately discarded.
            for _ in 0..3 {
                particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32();
            }

            for _ in 0..burst {
                // (4a) `ParticleClass::Constructor @ 0x0062B5E0`. Note there is
                // no particle-cap test on this path: native appends through
                // `DynamicVector` growth (`0x00630250`), so a Spark system can
                // exceed `ParticleCap`. `WeldingSys` (cap 15, 20 spawn frames)
                // relies on that.
                let particle = construct_spark_particle(
                    substrate,
                    rng,
                    native_unique_ids_slot,
                    terrain,
                    alpha_shapes,
                    rules,
                    particle_type_id,
                    system_coords,
                )?;
                sys.particles.push(particle);
                let particle = sys
                    .particles
                    .last_mut()
                    .expect("the particle was just pushed");

                // (4b) Three velocity draws. X and Y keep the sign of the raw
                // remainder; Z takes the absolute value first and then adds
                // `MinZVelocity` (`0x0062EA62`..`0x0062EA71`).
                let velocity_x = signed_modulo(
                    particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32() as i32,
                    particle_type.x_velocity,
                );
                let velocity_y = signed_modulo(
                    particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32() as i32,
                    particle_type.y_velocity,
                );
                // `0x0062EA62..0x0062EA6B`: absolute value first, then IDIV.
                let velocity_z = crate::sim::rng::abs_before_modulo(
                    particle_rng(&mut substrate.particle_systems, &mut *rng).next_u32(),
                    particle_type.z_velocity_range,
                )
                .wrapping_add(particle_type.min_z_velocity);

                let mut vx = X87Chop53::store_f32(X87Chop53::load_i32(velocity_x))?;
                let mut vy = X87Chop53::store_f32(X87Chop53::load_i32(velocity_y))?;
                let mut vz = X87Chop53::store_f32(X87Chop53::load_i32(velocity_z))?;

                // The original magnitude, taken BEFORE the direction offset is
                // folded in. `Sqrt_Approx @ 0x004CAC40` ends `FLD float ptr`,
                // so the result really is f32-precision.
                let original_magnitude = magnitude(vx, vy, vz)?;

                // (4c) Fold in the direction offset. This is always the
                // type's `SpawnDirection` (`psType+0x2BC`/`+0x2C0`/`+0x2C4`,
                // written by `ParticleSystemTypeClass::ReadINI @ 0x006442D0`),
                // because the `ParticleSystem+0xF9` arm that would take the
                // shared draws instead is unreachable — see (3). Each float is
                // `FLD`ed and `FADD`ed to the velocity (`0x0062EAFD..0x0062EB37`).
                // No stock Spark system authors `SpawnDirection`, so in practice
                // this folds zero and each particle keeps its own draws.
                vx = add_f32(vx, spawn_direction[0])?;
                vy = add_f32(vy, spawn_direction[1])?;
                vz = add_f32(vz, spawn_direction[2])?;

                // (4d) Renormalise, then rescale by the ORIGINAL magnitude, so
                // the offset changes direction without changing speed. The
                // second magnitude stays on the x87 stack as the divisor —
                // native never spills it (`0x0062EB63` onward).
                let renormalise_by = magnitude(vx, vy, vz)?;
                if X87Chop53::compare(
                    X87Chop53::load_f32(renormalise_by)?,
                    X87Chop53::load_f64(NativeF64Bits::POSITIVE_ZERO)?,
                ) != X87Ordering::Equal
                {
                    let divisor = X87Chop53::load_f32(renormalise_by)?;
                    vx = X87Chop53::store_f32(X87Chop53::div(X87Chop53::load_f32(vx)?, divisor)?)?;
                    vy = X87Chop53::store_f32(X87Chop53::div(X87Chop53::load_f32(vy)?, divisor)?)?;
                    vz = X87Chop53::store_f32(X87Chop53::div(X87Chop53::load_f32(vz)?, divisor)?)?;
                }
                let scale = X87Chop53::load_f32(original_magnitude)?;
                vx = X87Chop53::store_f32(X87Chop53::mul(scale, X87Chop53::load_f32(vx)?))?;
                vy = X87Chop53::store_f32(X87Chop53::mul(scale, X87Chop53::load_f32(vy)?))?;
                vz = X87Chop53::store_f32(X87Chop53::mul(scale, X87Chop53::load_f32(vz)?))?;

                particle.direction = [vx, vy, vz];
            }
        }
        // Original62EBF2..62EC60, inside the admitted burst and before the
        // countdown/facing draw. Detail==2 is the client presentation gate;
        // the shared CombatLight owner receives the full signed LightSize.
        // SpotLight5FF250 neither allocates an Abstract ID nor consumes RNG.
        // Executed boundary: procedural_drawing_oracle/electric_bolt spark_cases.
        if sys.spark_spawn_frames == pst.spark_spawn_frames as i32
            && pst.light_size > 0
            && !pst.one_frame_light
        {
            combat_light_requests.emit(crate::sim::combat::CombatLightRequest::Spark {
                coord: crate::sim::projectile::ProjectileCoord::new(
                    sys.coords.x,
                    sys.coords.y,
                    sys.coords.z,
                ),
                base_size: pst.light_size,
            });
        }
    }

    // OneFrameLight excludes this persistent SpotLight admission. Its separate
    // draw route remains outside this ordinary SparkSys chain; do not create a
    // persistent light for WeldingSys/LGSparkSys, which author that flag.

    // (5) The spawn countdown and the facing walk run even when the burst gate
    // refused — the gate's `JZ` at `0x0062E898` lands on `0x0062EC60`, which is
    // the decrement, not the function tail.
    sys.spark_spawn_frames = sys.spark_spawn_frames.wrapping_sub(1);
    if sys.spark_spawn_frames <= 0 {
        sys.done_spawning = true;
    }

    let facing_sample = scaled_unit_draw(particle_rng(&mut substrate.particle_systems, &mut *rng))?;
    let facing = i32::from(sys.facing);
    let stepped = if X87Chop53::compare(
        facing_sample,
        X87Chop53::load_f64(FACING_STEP_DOWN_THRESHOLD)?,
    ) == X87Ordering::Less
    {
        Some((facing - FACING_STEP).max(FACING_MIN))
    } else if X87Chop53::compare(
        facing_sample,
        X87Chop53::load_f64(FACING_STEP_UP_THRESHOLD)?,
    ) == X87Ordering::Less
    {
        Some((facing + FACING_STEP).min(FACING_MAX))
    } else {
        // `JZ 0x0062ECE9` skips the store entirely — the facing holds.
        None
    };
    if let Some(next) = stepped {
        sys.facing = next as u8;
    }

    Ok(())
}

/// AI_Spark62E840 calls the shared Particle constructor with identical
/// source and target, then replaces its direction. The held particle's own
/// type controls the constructor's Smoke draw and colour/lifetime draws.
fn construct_spark_particle(
    substrate: &mut ObjectSubstrate,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    particle_type_id: crate::rules::particle_type::ParticleTypeId,
    system_coords: IVec3,
) -> Result<Particle, SparkSpawnError> {
    construct_spark_particle_with_ground(
        substrate,
        rng,
        native_unique_ids_slot,
        resolved_terrain,
        alpha_shapes,
        rules,
        particle_type_id,
        system_coords,
        |terrain, x, y| {
            Ok(super::spark_world::constructor_ground_height(
                terrain, x, y,
            )?)
        },
    )
}

fn construct_spark_particle_with_ground<F>(
    substrate: &mut ObjectSubstrate,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    particle_type_id: crate::rules::particle_type::ParticleTypeId,
    system_coords: IVec3,
    mut ground_height: F,
) -> Result<Particle, SparkSpawnError>
where
    F: FnMut(
        Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        i32,
        i32,
    ) -> Result<Option<i32>, SparkSpawnError>,
{
    // The shared constructor allocates AbstractClass+10 before its lifetime
    // draw, as original62B5E0 does for every particle behavior.
    let particle = Particle::new_with_ground(
        particle_type_id,
        system_coords,
        system_coords,
        rules.particle_type(particle_type_id),
        substrate,
        rng,
        native_unique_ids_slot,
        terrain,
        &mut ground_height,
    )?;

    Simulation::reveal_particle(&mut *substrate, particle.stable_id());
    unlimbo_particle_alpha_shape(&mut *alpha_shapes, &particle, rules);
    Ok(particle)
}

/// The constructor's colour seed (`ParticleClass::Constructor @ 0x0062BA51`),
/// for every behavior ([`Particle::new_with_ground`] calls it): native reads
/// the list only when it has entries, and
/// takes the interpolated arm only when at least one of the six
/// `StartColor1`/`StartColor2` bytes is non-zero. The stock damage-spark types
/// `[Spark]` and `[LargeSpark]` and both stock Railgun particles author
/// neither, so they take the no-draw arm; `[WeldingSpark]` authors both and
/// draws.
pub(super) fn constructor_start_color(
    particle_systems: &mut ParticleSystemStore,
    rng: &mut SimRng,
    particle_type: &ParticleType,
) -> Result<[u8; 3], NativeX87Error> {
    if particle_type.color_list.is_empty() {
        return Ok([0, 0, 0]);
    }
    if particle_type.start_color_1 == [0, 0, 0] && particle_type.start_color_2 == [0, 0, 0] {
        return Ok(particle_type.color_list[0]);
    }
    let sample =
        particle_rng(particle_systems, rng).next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
    // Original Particle62BADF..62BAEE narrows the scaled draw to float
    // before661020. The helper owns weighted RGB arithmetic, not RNG.
    let fraction = X87Chop53::store_f32(X87Chop53::mul(
        X87Chop53::load_i32(sample as i32),
        X87Chop53::load_f64(RANDOM_RANGED_UNIT_SCALE)?,
    ))?;
    crate::util::native_color::interpolate_rgb8(
        particle_type.start_color_1,
        particle_type.start_color_2,
        fraction,
    )
}

/// `Sqrt_Approx((x*x + y*y) + z*z)`.
///
/// The grouping is read off the disassembly at `0x0062EA85`, not the
/// decompiler: `FMUL`/`FADDP` pairs form `x*x`, then `y*y` added into it, and
/// only then `z*z`. x87 addition is not associative at this precision, so the
/// order is load-bearing and the decompiler's commutative reordering
/// (`z*z + y*y + x*x`) is wrong.
pub(super) fn magnitude(
    x: NativeF32Bits,
    y: NativeF32Bits,
    z: NativeF32Bits,
) -> Result<NativeF32Bits, NativeX87Error> {
    let x = X87Chop53::load_f32(x)?;
    let y = X87Chop53::load_f32(y)?;
    let z = X87Chop53::load_f32(z)?;
    let sum = X87Chop53::add(
        X87Chop53::add(X87Chop53::mul(x, x), X87Chop53::mul(y, y)),
        X87Chop53::mul(z, z),
    );
    sqrt_approx_f32(sum)
}

/// RESIDUAL: an infinite `SpawnDirection=` (mod data such as `1e400`) fails
/// this load and ends the system's spawning; native's masked `FADD` keeps
/// spawning sparks with non-finite velocities.
fn add_f32(value: NativeF32Bits, addend: NativeF32Bits) -> Result<NativeF32Bits, SparkSpawnError> {
    Ok(X87Chop53::store_f32(X87Chop53::add(
        X87Chop53::load_f32(addend)?,
        X87Chop53::load_f32(value)?,
    ))?)
}

fn scaled_unit_draw(rng: &mut SimRng) -> Result<X87Value, SparkSpawnError> {
    let sample = rng.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
    Ok(X87Chop53::mul(
        X87Chop53::load_i32(sample as i32),
        X87Chop53::load_f64(RANDOM_RANGED_UNIT_SCALE)?,
    ))
}

/// `CDQ; IDIV` — the signed remainder, sign of the dividend preserved.
///
/// VERA-internal, gamemd equivalent UNCHECKED: a zero divisor returns 0 where
/// native raises `#DE`. Unreachable for the stock Spark particle types, which
/// all author non-zero `XVelocity`/`YVelocity`/`ZVelocityRange`.
fn signed_modulo(raw: i32, divisor: i32) -> i32 {
    if divisor == 0 { 0 } else { raw % divisor }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::super::floor_constructor_coords_with;
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::particle_system_type::ParticleSystemTypeId;
    use crate::sim::rng::SimRng;

    /// A stock-shaped Spark system: `[SparkSys]` holding `[Spark]`.
    fn spark_rules(spawn_frames: u32, cap: i32, percentage: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\nFixtureOnly=1\n\
             [ParticleSystems]\n1=SparkSys\n\
             [SparkSys]\nBehavesLike=Spark\nHoldsWhat=Spark\n\
             ParticleCap={cap}\nSparkSpawnFrames={spawn_frames}\n\
             SpawnSparkPercentage={percentage}\nLifetime=200\n\
             [Particles]\n1=Spark\n\
             [Spark]\nBehavesLike=Spark\nMaxEC=500\n\
             XVelocity=10\nYVelocity=10\nMinZVelocity=40\nZVelocityRange=15\n\
             ColorList=(255,255,255),(200,200,80),(200,10,10),(0,0,0)\nColorSpeed=.13\n"
        ));
        RuleSet::from_ini(&ini).expect("Spark rules parse")
    }

    fn spark_system(spawn_frames: i32) -> ParticleSystem {
        let mut system =
            ParticleSystem::test_fixture(1, ParticleSystemTypeId(0), IVec3::new(2048, 2048, 0));
        system.lifetime = 200;
        system.spark_spawn_frames = spawn_frames;
        system
    }

    #[test]
    fn gsi_04_03_particle_constructor_clamps_at_or_below_level_two_104_floor() {
        let rules = spark_rules(1, 2, "1");
        let particle_type_id = crate::rules::particle_type::ParticleTypeId(0);
        let mut cell = super::super::spark_world::tests::terrain_cell(0, 0);
        cell.level = 2;
        let mut sim = super::super::spark_world::tests::one_cell_sim(cell);

        for (input_z, expected_z) in [(207, 208), (208, 208), (209, 209)] {
            let particle = construct_spark_particle(
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                &rules,
                particle_type_id,
                IVec3::new(128, 128, input_z),
            )
            .expect("finite stock-shaped Spark construction");
            assert_eq!(particle.coords.z, expected_z, "input Z {input_z}");
        }
    }

    #[test]
    fn gsi_04_03_constructor_ground_query_is_conditional_and_repeated() {
        let mut calls = Vec::new();
        let mut samples = [Some(104), Some(208)].into_iter();
        let floored = floor_constructor_coords_with(IVec3::new(7, 9, 100), |x, y| {
            calls.push((x, y));
            Ok::<_, ()>(samples.next().unwrap())
        })
        .unwrap();
        assert_eq!(calls, vec![(7, 9), (7, 9)]);
        assert_eq!(
            floored.z, 208,
            "the conditional second lookup owns the assigned floor"
        );

        calls.clear();
        let untouched = floor_constructor_coords_with(IVec3::new(7, 9, 105), |x, y| {
            calls.push((x, y));
            Ok::<_, ()>(Some(104))
        })
        .unwrap();
        assert_eq!(calls, vec![(7, 9)]);
        assert_eq!(untouched.z, 105);
    }

    #[test]
    fn gsi_04_03_constructor_takes_the_second_ground_lookup_and_draws_lifetime_and_color() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nFixtureOnly=1\n\
             [Particles]\n1=Spark\n\
             [Spark]\nBehavesLike=Spark\nMaxEC=500\n\
             ColorList=255,255,255,0,0,0\n\
             StartColor1=255,128,0\nStartColor2=128,64,32\n",
        ))
        .unwrap();
        let particle_type_id = crate::rules::particle_type::ParticleTypeId(0);
        let particle_type = rules.particle_type(particle_type_id).clone();
        assert_eq!(particle_type.color_list.len(), 2);
        assert_ne!(particle_type.start_color_1, [0, 0, 0]);
        let mut sim = Simulation::with_seed(900);
        let mut expected = SimRng::new(900);
        expected.next_raw_abs_modulo(particle_type.max_ec as u32);
        let mut ground_calls = 0;

        let particle = construct_spark_particle_with_ground(
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
            particle_type_id,
            IVec3::new(7, 9, 100),
            |_, x, y| {
                ground_calls += 1;
                assert_eq!((x, y), (7, 9));
                Ok(Some(if ground_calls == 1 { 104 } else { 208 }))
            },
        )
        .unwrap();

        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        assert_eq!(ground_calls, 2);
        assert_eq!(particle.coords.z, 208);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected.logical_view()
        );
    }

    #[test]
    fn gsi_04_03_constructor_miss_uses_dummy_nonzero_slope_off_center() {
        let rules = spark_rules(1, 2, "1");
        let particle_type_id = crate::rules::particle_type::ParticleTypeId(0);
        let mut sim = super::super::spark_world::tests::one_cell_sim(
            super::super::spark_world::tests::terrain_cell(0, 0),
        );
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        terrain.test_set_dummy_cell_level_slope(2, 1);

        let particle = construct_spark_particle(
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
            particle_type_id,
            IVec3::new(320, 192, 0),
        )
        .unwrap();

        assert_eq!(
            particle.coords.z, 234,
            "level 2 plus slope 1 at local (64,192) uses the exact 104-lepton Cell domain"
        );
        assert_ne!(particle.coords.z, 208, "the nonzero slope must be observed");
        assert_eq!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .shared_cell_dummy()
                .snapshot()
                .coord,
            (1, 0)
        );
    }

    #[test]
    fn gsi_05_13_spawn_frames_one_bursts_and_takes_no_gate_draw() {
        // `CMP EAX,0x1 / JZ 0x0062E89E` skips the probability roll entirely.
        // Stock `[SparkSys]` and `[FirestormSparkSys]` both set
        // `SparkSpawnFrames=1`, so this is the ordinary path.
        let rules = spark_rules(1, 6, "1");
        let mut sim = Simulation::with_seed(4242);
        let mut sys = spark_system(1);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        // Burst is `|Next()| % (cap/2) + cap/2` = `|n| % 3 + 3`, so 3..=5.
        let spawned = sys.particles.len();
        assert!(
            (3..=5).contains(&spawned),
            "cap 6 gives a burst of 3..=5, got {spawned}"
        );

        // The draw ledger, and why it is asserted: RNG order is the whole
        // parity contract of this loop. One burst-size draw, three shared
        // direction draws, then four per particle (constructor lifetime, then
        // X/Y/Z velocity), then one facing draw. NO gate draw.
        let mut expected = SimRng::new(4242);
        expected.next_u32();
        for _ in 0..3 {
            expected.next_u32();
        }
        for _ in 0..spawned {
            for _ in 0..4 {
                expected.next_u32();
            }
        }
        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected.logical_view()
        );

        // The countdown reached zero, so the system is done spawning.
        assert_eq!(sys.spark_spawn_frames, 0);
        assert!(sys.done_spawning);
    }

    #[test]
    fn gsi_05_13_refused_burst_still_counts_down_and_walks_the_facing() {
        // `SpawnSparkPercentage=0` refuses every draw except an exact zero
        // sample, so this pins the gate's own draw plus the tail that runs
        // regardless — the `JZ 0x0062E898` lands on `0x0062EC60`, the
        // decrement, not the function tail.
        let rules = spark_rules(20, 15, "0");
        let mut sim = Simulation::with_seed(99);
        let mut sys = spark_system(20);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        assert!(sys.particles.is_empty(), "the gate refused the burst");
        assert_eq!(sys.spark_spawn_frames, 19, "the countdown still ran");
        assert!(!sys.done_spawning);

        let mut expected = SimRng::new(99);
        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected.logical_view(),
            "one gate draw and one facing draw, and nothing else"
        );
    }

    #[test]
    fn gsi_05_13_facing_walk_clamps_at_both_ends() {
        // `ADD EAX,-0x3 / CMP EAX,0x11` and `ADD EAX,0x3 / CMP EAX,0x29`.
        // Driving the system from each end proves the clamp rather than the
        // step, which is the half a hand-rolled wrapping add would get wrong.
        let rules = spark_rules(1, 2, "1");
        for seed in 0..40u64 {
            let mut sim = Simulation::with_seed(seed);
            let mut sys = spark_system(1);
            sys.facing = FACING_MIN as u8;
            spark_spawn_pass(
                &mut sys,
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.combat_light_requests,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                &rules,
            )
            .expect("spark spawn");
            assert!(
                (FACING_MIN..=FACING_MAX).contains(&i32::from(sys.facing)),
                "facing left its range from the floor at seed {seed}"
            );

            let mut sim = Simulation::with_seed(seed);
            let mut sys = spark_system(1);
            sys.facing = FACING_MAX as u8;
            spark_spawn_pass(
                &mut sys,
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.combat_light_requests,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                &rules,
            )
            .expect("spark spawn");
            assert!(
                (FACING_MIN..=FACING_MAX).contains(&i32::from(sys.facing)),
                "facing left its range from the ceiling at seed {seed}"
            );
        }
    }

    #[test]
    fn gsi_05_13_finished_system_spawns_nothing_and_consumes_no_draw() {
        // The whole body sits under `TEST EAX,EAX / JLE 0x0062ECE9` at
        // `0x0062E855`: a system past its spawn frames falls straight through
        // to the per-particle dispatch.
        let rules = spark_rules(1, 6, "1");
        let mut sim = Simulation::with_seed(5);
        let mut sys = spark_system(0);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        assert!(sys.particles.is_empty());
        assert_eq!(sys.facing, 0x1D, "no facing draw is taken");
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            SimRng::new(5).logical_view(),
            "a finished system consumes no RNG at all"
        );
    }

    /// A negative `ParticleCap` halves to a negative divisor: native still
    /// draws the burst size (`0x0062E8AA`), which comes out below one, so no
    /// spark spawns but the shared draws and the facing draw follow.
    #[test]
    fn a_negative_particle_cap_takes_the_burst_draw_and_spawns_nothing() {
        let rules = spark_rules(1, -4, "1");
        let mut sim = Simulation::with_seed(4242);
        let mut sys = spark_system(1);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        assert!(sys.particles.is_empty());
        let mut expected = SimRng::new(4242);
        for _ in 0..4 {
            expected.next_u32();
        }
        expected.next_range_u32_inclusive(0, MAX_RANDOM_RANGED_SAMPLE);
        assert_eq!(
            crate::sim::world::rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
                .scenario,
            expected.logical_view()
        );
    }

    /// `0x0062E8C2..0x0062E8CC` takes the absolute value before the IDIV: a
    /// raw i32::MIN stays negative, so ParticleCap=6 bursts -2 + 3 = 1 spark.
    #[test]
    fn an_int_min_burst_draw_keeps_its_sign() {
        let rules = spark_rules(1, 6, "1");
        let mut sim = Simulation::with_seed(1);
        *sim.scenario_rng = SimRng::with_next_draws_for_test(&[0x8000_0000]);
        let mut sys = spark_system(1);

        spark_spawn_pass(
            &mut sys,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.combat_light_requests,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            &rules,
        )
        .expect("spark spawn");

        assert_eq!(sys.particles.len(), 1);
    }

    #[test]
    fn gsi_05_13_burst_can_exceed_the_particle_cap_across_ticks() {
        // Native appends through `DynamicVector` growth (`0x00630250`) with no
        // cap test on this path, unlike `spawn::spawn_particle`. `WeldingSys`
        // (cap 15, 20 spawn frames) depends on that: it would otherwise stop
        // emitting after its first two bursts.
        let rules = spark_rules(20, 15, "1");
        let mut sim = Simulation::with_seed(31);
        let mut sys = spark_system(20);

        for _ in 0..5 {
            spark_spawn_pass(
                &mut sys,
                &mut sim.substrate,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.combat_light_requests,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                &rules,
            )
            .expect("spark spawn");
        }

        assert!(
            sys.particles.len() > 15,
            "five bursts of 7..=13 must pass ParticleCap=15, got {}",
            sys.particles.len()
        );
    }
}
