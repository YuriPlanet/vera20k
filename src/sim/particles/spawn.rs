//! Particle spawn helpers.
//!
//! Two entry points:
//!   - `Simulation::spawn_particle_system` — public API for combat / refinery /
//!     gap-gen / area-damage to create a new system at a world coord.
//!   - `spawn_particle` — ParticleSystem62E380's explicit child constructor.
//!     Producers own their individual cap/cadence gates.
//!
//! Every behavior's system enters the shared live Logic vector, and its owned
//! particles run in that system visit. A presentation system
//! (`Simulation::spawn_effect_particle_system`) runs after that vector instead
//! (`Simulation::advance_presented_particle_systems`).

use super::{Particle, ParticleSystem};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::particle_system_type::{ParticleSystemBehavesLike, ParticleSystemTypeId};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::effect_anims_presented;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::particle_rng;
use crate::sim::world::reveal_particle_system;
use crate::sim::world::unlimbo_alpha_shape;
#[cfg(any(test, feature = "test-support"))]
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, NativeX87Error, X87Chop53, X87Ordering, sqrt_approx_f32,
};
use glam::IVec3;
#[cfg(test)]
pub(crate) use vera20k_sim_world::sim::particles::spawn_state::AttachedParticleSystem;

pub use vera20k_sim_world::sim::particles::spawn_state::DamageSmoke;

/// Whether the Cyborg spark producer ([`Simulation::update_damage_spark_after_ai`])
/// admits `entity`, of type `object`, past its first two tests: the type
/// sparks, and its health ratio is below `[General] ConditionYellow=`. A
/// steady object's visit asks it too (`world::steady_ai`).
pub(crate) fn damage_sparks_admit(
    health: crate::sim::combat::Health,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {
    // Ares TechnoClass_Update_DamageSparks (Ares.dll 1004B760, hook
    // 0x6FACD9): the type's `DamageSparks`, else its own flag.
    let sparks = if rules.ares_form() {
        object
            .techno_combat()
            .damage()
            .damage_sparks(object.emits_damage_spark())
    } else {
        object.emits_damage_spark()
    };
    sparks && health_below(health, object, rules.general.condition_yellow)
}

/// Whether `health`'s ratio is below `threshold` as the spark
/// producer compares them: an unordered answer counts as below.
fn health_below(
    health: crate::sim::combat::Health,
    object: &crate::rules::object_type::ObjectType,
    threshold: f64,
) -> bool {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering};
    matches!(
        X87::compare(
            health.ratio(object.strength),
            X87::load_f64(NativeF64Bits::from_bits(threshold.to_bits()))
        ),
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
    )
}

/// Explicit62E380 birth for AreaDamage's two system producers. The
/// constructor has no world callbacks; the existing store ownership
/// round-trip lets the one child constructor allocate/register its object.
pub(crate) fn spawn_particle_in_system(
    substrate: &mut ObjectSubstrate,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    system_id: u64,
    coords: IVec3,
    target_coords: IVec3,
    rules: &RuleSet,
) -> bool {
    let Some(mut system) = substrate.particle_systems.take_for_tick(system_id) else {
        return false;
    };
    let spawned = spawn_particle(
        &mut system,
        coords,
        target_coords,
        rules,
        substrate,
        rng,
        native_unique_ids_slot,
        terrain,
        alpha_shapes,
    );
    substrate.particle_systems.reinsert_after_tick(system);
    spawned
}

/// Cyborg-only TechnoAI6FACD9..6FAEDA. Stock YR leaves Cyborg unset, so
/// ordinary damaged vehicles never enter this producer. Both it and
/// FireAt use the actual +308 link and the one system constructor.
pub(crate) fn update_damage_spark_after_ai(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, core)) = substrate.entities.get_with_core(id) else {
        return;
    };
    let status = core.status();
    let health = core.health();
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if !damage_sparks_admit(health, object, rules)
        || Simulation::damage_particle_owner_height(resolved_terrain, entity, status.on_bridge())
            <= -10
        || entity.seldom.spark_particle_system.system().is_some()
    {
        return;
    }
    // 6FAD51..6FADA1 retains Spark entries in authored list order. They
    // are counted here and walked again for the one the roll picks: most
    // rolls refuse, so no list is built for them.
    let spark_systems = || {
        object
            .damage_particle_systems
            .iter()
            .filter_map(|name| rules.ps_type_id_by_name(name))
            .filter(|&type_id| {
                rules.particle_system_type(type_id).behaves_like == ParticleSystemBehavesLike::Spark
            })
    };
    let count = spark_systems().count();
    if count == 0 {
        return;
    }
    let threshold = if health_below(health, object, rules.general.condition_red) {
        rules.general.condition_red_spark_threshold
    } else {
        rules.general.condition_yellow_spark_threshold
    };
    let offset = damage_particle_offset(object);
    let origin = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        resolved_terrain.as_ref(),
    );
    let coords = IVec3::new(
        origin.x.wrapping_add(offset.x),
        origin.y.wrapping_add(offset.y),
        origin.z.wrapping_add(offset.z),
    );
    // 6FAE11..6FAE40: Scenario ranged probability, then an admitted
    // list selection. The shared RNG owner handles equal endpoints.
    if rng.next_range_u32_inclusive(0, 0x7fff_fffe) >= threshold {
        return;
    }
    let selected = rng.next_range_u32_inclusive(0, count as u32 - 1);
    // The roll stays below the count of the same list; both draws are made.
    let Some(selected) = spark_systems().nth(selected as usize) else {
        return;
    };
    // 6FAEBC..6FAED1: supplied target NULL, owner=this, zero fifth
    // Coord (B0EA90 initialized by6F2A50), owner House NULL. Native
    // constructor target/owner derivation remains centralized below.
    let system = spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        resolved_terrain.as_ref(),
        alpha_shapes,
        selected,
        coords,
        None,
        Some(id),
        IVec3::ZERO,
        None,
        rules,
    );
    if let Some(entity) = substrate.entities.get_mut(id) {
        let note = entity.note_names();
        entity.bind_spark_particle_system(system, note);
    }
}

impl Simulation {
    /// Reached healing tails 45096C,451477: ordered Greater only (the
    /// self-heal tail 6FA75A adds a height arm; see the function below).
    /// This never creates smoke and never clears the retained owner slot.
    pub(crate) fn retire_damage_smoke_after_heal(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        stable_id: u64,
        rules: &RuleSet,
    ) {
        let above = substrate
            .entities
            .get_with_core(stable_id)
            .is_some_and(|(entity, core)| {
                interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| {
                        core.health()
                            .compare_ratio(object.strength, rules.general.condition_yellow)
                            == crate::util::native_x87::MaskedX87Ordering::Greater
                    })
            });
        if above {
            substrate.retire_attached_damage_smoke(stable_id);
        }
    }

    /// Selfheal6FA75A has an additional Object GetHeight5F5F40 arm after a
    /// non-Greater health comparison. Read retained raw Object XYZ (not the
    /// building's foundation-center coordinate), then the live terrain surface.
    /// Returns whether the shared health/height tail applied.
    pub(crate) fn retire_damage_smoke_after_self_heal(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        stable_id: u64,
        rules: &RuleSet,
    ) -> bool {
        let tail =
            Self::self_heal_tail_applies(interner, substrate, resolved_terrain, stable_id, rules);
        if tail {
            substrate.retire_attached_damage_smoke(stable_id);
        }
        tail
    }

    /// The `wasDamaged && (Health% > ConditionYellow || GetHeight() < -10)`
    /// tail shared by the smoke retirement and Phobos' building animation
    /// refresh. Health is sampled after the heal; callers gate it on the
    /// pre-heal damage state.
    pub(crate) fn self_heal_tail_applies(
        interner: &StringInterner,
        substrate: &ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        stable_id: u64,
        rules: &RuleSet,
    ) -> bool {
        substrate
            .entities
            .get_with_core(stable_id)
            .is_some_and(|(entity, core)| {
                let Some(object) = interner.object_type(entity.type_ref(), rules) else {
                    return false;
                };
                core.health()
                    .compare_ratio(object.strength, rules.general.condition_yellow)
                    == crate::util::native_x87::MaskedX87Ordering::Greater
                    || Self::damage_particle_owner_height(
                        resolved_terrain,
                        entity,
                        core.status().on_bridge(),
                    ) < -10
            })
    }
    /// Shared original Object5F5F40 adapter for the Smoke, destroy-smoke and
    /// Cyborg Spark gates.
    fn damage_particle_owner_height(
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        entity: &crate::sim::game_entity::GameEntity,
        on_bridge: bool,
    ) -> i32 {
        crate::sim::movement::air_movement::current_fly_height(
            entity,
            on_bridge,
            resolved_terrain.as_ref(),
        )
    }

    /// Spawn a new particle system and return its stable id.
    ///
    /// gamemd-derived: `ParticleSystemClass::Constructor @ 0x0062DC50`, which
    /// has no per-behavior branch. `particles/spark_spawn.rs` owns
    /// `ParticleSystemClass::AI_Spark @ 0x0062E840`'s burst half and
    /// `particles/spark.rs` the per-particle kernel; `particles/railgun.rs`
    /// owns the Railgun system and particle bodies, whose producer is FireAt's
    /// `IsRailgun` arm (`combat::railgun`).
    ///
    /// The shared `combat::electric_bolt::create` owner creates one
    /// `[CombatDamage] DefaultSparkSystem` at the bolt's target endpoint,
    /// matching `EBolt::Init @ 0x004C2A60`'s construction at `0x004C2B30`:
    /// no owner house, no attachment, handle discarded, no constructor RNG.
    /// Both system and particle constructors retain their AbstractClass IDs.
    /// It asks through [`Self::spawn_effect_particle_system`], so in a match
    /// a picture-only system is a presentation one.
    /// Ordinary FireAt and SpawnShrapnel call this same owner. The latter
    /// reaches it once per child whose weapon has `IsElectricBolt`, including
    /// retail Electricbounce -> TeslaFragment on elite Tesla discharges.
    ///
    /// FireAt6FF1EC uses this constructor for UseSparkParticles and retains
    /// its result in the same Techno+308 owner as the Cyborg AI producer.
    /// Other Spark producers are wired through combat/parasite.rs
    /// (62A103), capture_manager.rs (471C15), and powered_unit.rs (7361A4).
    ///
    /// Stock-dormant, and recorded so it is not enabled for vehicles: the
    /// `DamageParticleSystems=` Spark producer in
    /// `TechnoClass::AI_Update @ 0x006FADB3` is Tiberian Sun legacy and never
    /// runs in stock YR, despite 126 of the 141 stock `DamageParticleSystems=`
    /// entries naming a Spark system. Its top gate at `0x006FACD9` reads
    /// `TechnoType+0xC8F`, which only `InfantryTypeClass::ReadINI` writes:
    /// cleared on every Rules pass (`0x005240BD`, not under Ares) and set at
    /// `0x005243E7` on a pass that reads the type's section while `Cyborg=`
    /// holds — and no stock
    /// INI authors `Cyborg=` (`rulesmd.ini:3581` mentions it only in a
    /// TS-inherited comment). Enabling it for vehicles would add
    /// sparks retail does not show and consume `ScenarioClass::Random` draws
    /// gamemd does not take, which desyncs. The `Smoke` producer below is a
    /// different function (`TechnoClass::ReceiveDamage @ 0x00701900`) and is
    /// not affected.
    pub fn spawn_particle_system(
        &mut self,
        type_id: ParticleSystemTypeId,
        coords: IVec3,
        target: Option<crate::sim::combat::TargetKind>,
        owner_entity: Option<u64>,
        target_coords: IVec3,
        owner_house: Option<InternedId>,
        rules: &RuleSet,
    ) -> Option<u64> {
        spawn_particle_system(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            self.map.resolved_terrain.as_ref(),
            &mut self.alpha_shapes,
            type_id,
            coords,
            target,
            owner_entity,
            target_coords,
            owner_house,
            rules,
        )
    }
}

/// Spawn a new particle system and return its stable id.
///
/// gamemd-derived: `ParticleSystemClass::Constructor @ 0x0062DC50`, which
/// has no per-behavior branch. `particles/spark_spawn.rs` owns
/// `ParticleSystemClass::AI_Spark @ 0x0062E840`'s burst half and
/// `particles/spark.rs` the per-particle kernel; `particles/railgun.rs`
/// owns the Railgun system and particle bodies, whose producer is FireAt's
/// `IsRailgun` arm (`combat::railgun`).
///
/// The shared `combat::electric_bolt::create` owner creates one
/// `[CombatDamage] DefaultSparkSystem` at the bolt's target endpoint,
/// matching `EBolt::Init @ 0x004C2A60`'s construction at `0x004C2B30`:
/// no owner house, no attachment, handle discarded, no constructor RNG.
/// Both system and particle constructors retain their AbstractClass IDs.
/// It asks through [`Self::spawn_effect_particle_system`], so in a match
/// a picture-only system is a presentation one.
/// Ordinary FireAt and SpawnShrapnel call this same owner. The latter
/// reaches it once per child whose weapon has `IsElectricBolt`, including
/// retail Electricbounce -> TeslaFragment on elite Tesla discharges.
///
/// FireAt6FF1EC uses this constructor for UseSparkParticles and retains
/// its result in the same Techno+308 owner as the Cyborg AI producer.
/// Other Spark producers are wired through combat/parasite.rs
/// (62A103), capture_manager.rs (471C15), and powered_unit.rs (7361A4).
///
/// Stock-dormant, and recorded so it is not enabled for vehicles: the
/// `DamageParticleSystems=` Spark producer in
/// `TechnoClass::AI_Update @ 0x006FADB3` is Tiberian Sun legacy and never
/// runs in stock YR, despite 126 of the 141 stock `DamageParticleSystems=`
/// entries naming a Spark system. Its top gate at `0x006FACD9` reads
/// `TechnoType+0xC8F`, which only `InfantryTypeClass::ReadINI` writes:
/// cleared on every Rules pass (`0x005240BD`, not under Ares) and set at
/// `0x005243E7` on a pass that reads the type's section while `Cyborg=`
/// holds — and no stock
/// INI authors `Cyborg=` (`rulesmd.ini:3581` mentions it only in a
/// TS-inherited comment). Enabling it for vehicles would add
/// sparks retail does not show and consume `ScenarioClass::Random` draws
/// gamemd does not take, which desyncs. The `Smoke` producer below is a
/// different function (`TechnoClass::ReceiveDamage @ 0x00701900`) and is
/// not affected.
pub(crate) fn spawn_particle_system(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    type_id: ParticleSystemTypeId,
    coords: IVec3,
    target: Option<crate::sim::combat::TargetKind>,
    owner_entity: Option<u64>,
    target_coords: IVec3,
    owner_house: Option<InternedId>,
    rules: &RuleSet,
) -> Option<u64> {
    let pst = rules.particle_system_type(type_id);
    // Original62DC50 calls Abstract410230 -> Scenario68BCB0 before
    // registration. The native numeric identity is not the Rust handle.
    // Executed constructor/CRC: procedural_drawing_oracle/electric_bolt.
    // A presentation system takes its own ([`begin_presenting_particles`]).
    let (native_unique_id, stable_id) =
        next_particle_identity(&mut *substrate, &mut *native_unique_ids_slot);
    // 62DD90..62DE14: a supplied target provides GetCoords; a Cell on
    // a structural bridge additionally receives the native bridge height.
    // The existing target-coordinate owner supplies that same Cell result.
    // Only a NULL target copies the fifth constructor Coord argument.
    let target_coords = target.map_or(Some(target_coords), |target| {
        crate::sim::movement::ground_pose::target_get_target_coords(
            target,
            &substrate.entities,
            &substrate.voxel_anims,
            &*terrain_objects,
            terrain,
        )
        .map(|coord| IVec3::new(coord.x, coord.y, coord.z))
    })?;
    // 62DE35..62DE5A: the target pointer and its frozen coordinate are
    // distinct. An owner Techno contributes its current TarCom; without
    // an owner the constructor retains the supplied target itself.
    let target_ref = owner_entity.map_or(target, |owner| substrate.entities.attack_target_of(owner));
    // Constructor62DE6D..62DEAF: retain Location - owner GetCoords,
    // not the current type's DamageSmokeOffset. Smoke62ED49 consumes
    // this stored world-lepton displacement; other behaviors retain it.
    // Source/control: tools/spatial_oracle/damage_smoke.md (--following).
    let offset = owner_entity
        .and_then(|id| {
            crate::sim::movement::ground_pose::target_get_coords(
                crate::sim::combat::TargetKind::Entity(id),
                &substrate.entities,
                &substrate.voxel_anims,
                &*terrain_objects,
                terrain
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            )
        })
        .map_or(IVec3::ZERO, |origin| {
            IVec3::new(
                coords.x.wrapping_sub(origin.x),
                coords.y.wrapping_sub(origin.y),
                coords.z.wrapping_sub(origin.z),
            )
        });
    let sys = ParticleSystem {
        stable_id,
        native_unique_id,
        type_id,
        coords,
        offset,
        particles: Vec::new(),
        spawn_timer: X87Chop53::store_f32(X87Chop53::load_i32(pst.spawn_frames))
            .expect("signed SpawnFrames fits stored binary32"),
        lifetime: pst.lifetime,
        spark_spawn_frames: pst.spark_spawn_frames as i32,
        facing: 0x1D,
        target_ref,
        owner_entity,
        target_coords,
        owner_house,
        done_spawning: false,
        owner_fire_link: false,
        alive: true,
        in_limbo: false,
        // Ares 3.0 ParticleSystemClass_CTOR (Ares.dll 10028D10, hook
        // 0x62DF05 at the constructor's end) allocates the extension,
        // whose constructor (100267E0) picks Ares' own simulation.
        ares: rules
            .ares()
            .then(|| super::ares_system::AresParticleSystemExt::for_system(pst, rules))
            .flatten()
            .map(Box::new),
        presentation_order: presentation_order_of(&substrate.display, stable_id),
    };
    debug_assert!(
        !substrate.entities.contains(stable_id)
            && !substrate.anims.contains_key(stable_id)
            && substrate.particle_systems.get(stable_id).is_none(),
        "shared object id {stable_id} collided before particle-system insertion"
    );
    substrate.particle_systems.insert(sys);
    // A presentation system, which no shared store holds, joins neither
    // Logic nor Display here.
    reveal_particle_system(substrate, lifecycle_test_events, stable_id);
    // A system at 0,0,0 gets no glow even where VERA reveals it
    // (`unlimbo_alpha_shape`).
    unlimbo_alpha_shape(
        &substrate.entities,
        &substrate.anims,
        &substrate.voxel_anims,
        &substrate.particle_systems,
        interner,
        &*terrain_objects,
        &*projectiles,
        terrain,
        &mut *alpha_shapes,
        stable_id,
        crate::sim::world::ObjectKind::ParticleSystem,
        rules,
    );
    Some(stable_id)
}

impl Simulation {
    /// [`Self::spawn_particle_system`] for a producer that keeps no hold on
    /// the system: a presentation system when the match presents its effects
    /// ([`Self::present_effect_anims`]) and the type changes nothing but its
    /// own picture ([`RuleSet::particle_system_presentation_only`]), else a
    /// shared one. Only such producers ask.
    ///
    /// VERA-only sim-scale deviation: gamemd keeps every system in Logic and
    /// Display and gives it and each of its particles a unique id, announces
    /// each particle's end to the pointer-expiry listeners and draws their
    /// AI from the Scenario stream. A presentation system does none of it
    /// ([`begin_presenting_particles`]), which changes the unique ids later
    /// objects take, the Scenario draws and the state hash and sync checksum
    /// with them. It runs in each frame but outside the lockstep state: no
    /// save keeps it. A damaged object's presentation smoke is rebuilt on a
    /// player load from the loaded health by
    /// `Simulation::restore_presented_damage_smoke_after_load`.
    pub fn spawn_effect_particle_system(
        &mut self,
        type_id: ParticleSystemTypeId,
        coords: IVec3,
        target: Option<crate::sim::combat::TargetKind>,
        owner_entity: Option<u64>,
        target_coords: IVec3,
        owner_house: Option<InternedId>,
        rules: &RuleSet,
    ) {
        spawn_effect_particle_system(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &self.effect_anims,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            &mut self.alpha_shapes,
            type_id,
            coords,
            target,
            owner_entity,
            target_coords,
            owner_house,
            rules,
        )
    }
}

/// [`Self::spawn_particle_system`] for a producer that keeps no hold on
/// the system: a presentation system when the match presents its effects
/// ([`Self::present_effect_anims`]) and the type changes nothing but its
/// own picture ([`RuleSet::particle_system_presentation_only`]), else a
/// shared one. Only such producers ask.
///
/// VERA-only sim-scale deviation: gamemd keeps every system in Logic and
/// Display and gives it and each of its particles a unique id, announces
/// each particle's end to the pointer-expiry listeners and draws their
/// AI from the Scenario stream. A presentation system does none of it
/// ([`begin_presenting_particles`]), which changes the unique ids later
/// objects take, the Scenario draws and the state hash and sync checksum
/// with them. It runs in each frame but outside the lockstep state: no
/// save keeps it. A damaged object's presentation smoke is rebuilt on a
/// player load from the loaded health by
/// `Simulation::restore_presented_damage_smoke_after_load`.
pub(crate) fn spawn_effect_particle_system(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    effect_anims: &EffectAnims,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    alpha_shapes: &mut AlphaShapes,
    type_id: ParticleSystemTypeId,
    coords: IVec3,
    target: Option<crate::sim::combat::TargetKind>,
    owner_entity: Option<u64>,
    target_coords: IVec3,
    owner_house: Option<InternedId>,
    rules: &RuleSet,
) {
    if effect_anims_presented(effect_anims) && rules.particle_system_presentation_only(type_id) {
        let presentation =
            begin_presenting_particles(&mut substrate.particle_systems, terrain, shared_cell_dummy);
        spawn_particle_system(
            &mut *substrate,
            interner,
            &mut *terrain_objects,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *projectiles,
            terrain,
            &mut *alpha_shapes,
            type_id,
            coords,
            target,
            owner_entity,
            target_coords,
            owner_house,
            rules,
        );
        end_presenting_particles(&mut substrate.particle_systems, presentation);
    } else {
        spawn_particle_system(
            &mut *substrate,
            interner,
            &mut *terrain_objects,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *projectiles,
            terrain,
            &mut *alpha_shapes,
            type_id,
            coords,
            target,
            owner_entity,
            target_coords,
            owner_house,
            rules,
        );
    }
}

/// Begin making presentation particles, until
/// [`end_presenting_particles`]: the systems and particles made
/// meanwhile take presentation ids, unique ids and no Logic or Display
/// slot ([`next_particle_identity`]), their draws take their own stream
/// ([`particle_rng`]), and their cell lookups stamp a copy of the shared
/// dummy cell only they see (`SharedCellDummy::detach`). Nothing they do
/// reaches the simulation; they only read it.
pub(crate) fn begin_presenting_particles(
    particle_systems: &mut ParticleSystemStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
) -> ParticlePresentation {
    let dummy = effective_shared_cell_dummy(terrain, shared_cell_dummy);
    let outer = particle_systems.set_presenting(true);
    ParticlePresentation {
        outer,
        dummy: dummy.detach(),
    }
}

/// End [`begin_presenting_particles`]: the dummy cell's shared
/// word and the store's presenting state are as they were before.
pub(crate) fn end_presenting_particles(
    particle_systems: &mut ParticleSystemStore,
    presentation: ParticlePresentation,
) {
    let ParticlePresentation { outer, dummy } = presentation;
    drop(dummy);
    particle_systems.set_presenting(outer);
}

/// An open [`begin_presenting_particles`].
#[must_use = "end it with end_presenting_particles"]
pub(crate) struct ParticlePresentation {
    /// The store's presenting state before it began.
    outer: bool,
    dummy: crate::map::resolved_terrain::DetachedRun,
}

/// A new particle's or system's unique id (Abstract410230 ->
/// Scenario68BCB0) and stable id, or while presentation particles are
/// made ([`begin_presenting_particles`]) a presentation pair, which leaves the
/// shared counters as they were.
pub(crate) fn next_particle_identity(
    substrate: &mut ObjectSubstrate,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
) -> (i32, u64) {
    if substrate.particle_systems.presenting() {
        return substrate.particle_systems.next_presented_identity();
    }
    (
        next_native_runtime_id(native_unique_ids_slot),
        substrate.allocate_stable_id(),
    )
}

/// Where presentation object `id`, made now, draws in submission order
/// (`DisplayLayers::unshared_order`), as an ordinary member submitted now
/// would; zero for a shared object, which Display places.
pub(crate) fn presentation_order_of(display: &DisplayLayers, id: u64) -> u64 {
    if super::is_presented_particle_id(id) {
        display.unshared_order()
    } else {
        0
    }
}

impl Simulation {
    /// The presentation systems' AI, run after the Logic vector, as a
    /// shared system's is in it: the same `ParticleSystemClass::AI @
    /// 0x0062FD60` ([`super::system_ai::tick_particle_system`]). The expiry
    /// of an object one names has already reached it, as it reaches a shared
    /// one (`ParticleSystemStore::presented_pointer_expired`). They are
    /// walked in the order they were made; one made during the walk waits
    /// for the next frame.
    pub(crate) fn advance_presented_particle_systems(&mut self, rules: &RuleSet) {
        self.visit_presented_systems(rules, true);
    }

    pub(super) fn visit_presented_systems(&mut self, rules: &RuleSet, batch: bool) {
        let _particles = crate::sim::frame_profile::particle_area();
        let frame = super::smoke::SmokeFrame {
            terrain: self.map.resolved_terrain.as_ref(),
            entities: &self.substrate.entities,
            voxels: &self.substrate.voxel_anims,
            terrain_objects: &self.terrain_objects,
            rules,
            frame: self.session.binary_frame(),
        };
        let walk = self
            .substrate
            .particle_systems
            .prepare_presented(&frame, batch);
        if !walk.is_empty() {
            let presentation = begin_presenting_particles(
                &mut self.substrate.particle_systems,
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
            );
            for &visit in &walk {
                let id = match visit {
                    super::smoke::PresentedVisit::Drift(id) => {
                        self.substrate.particle_systems.finish_smoke_drift(id);
                        continue;
                    }
                    super::smoke::PresentedVisit::DriftPrune(id) => {
                        self.substrate
                            .particle_systems
                            .finish_smoke_drift_and_prune(id);
                        continue;
                    }
                    super::smoke::PresentedVisit::Emit(id) => {
                        super::smoke::finish_smoke_emit(
                            &mut self.substrate,
                            &mut self.scenario_rng,
                            &mut self.native_unique_ids,
                            self.map.resolved_terrain.as_ref(),
                            &mut self.alpha_shapes,
                            rules,
                            id,
                            false,
                            false,
                        );
                        continue;
                    }
                    super::smoke::PresentedVisit::DriftEmit { id, prune } => {
                        super::smoke::finish_smoke_emit(
                            &mut self.substrate,
                            &mut self.scenario_rng,
                            &mut self.native_unique_ids,
                            self.map.resolved_terrain.as_ref(),
                            &mut self.alpha_shapes,
                            rules,
                            id,
                            true,
                            prune,
                        );
                        continue;
                    }
                    super::smoke::PresentedVisit::Retire(id) => {
                        self.substrate.particle_systems.retire_presented(id);
                        continue;
                    }
                    super::smoke::PresentedVisit::Full(id) => id,
                };
                super::system_ai::tick_particle_system(
                    self,
                    rules,
                    id,
                    crate::sim::world::UninitContext::new(rules),
                );
            }
            end_presenting_particles(&mut self.substrate.particle_systems, presentation);
        }
        self.substrate.particle_systems.return_presented_walk(walk);
    }
}

/// Execute88 at6DF3F7..6DF49B: signed waypoint center642740, then
/// Ground578080 (no bridge lookup), then the existing62DC50 constructor.
/// Target/owner/House are NULL; target Coord B0E6A0 is zero from6DCF20.
/// Original Execute ignores constructor return and returns AL1.
pub(crate) fn trigger_create_particle_system_at_waypoint(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    index: i32,
    waypoint: i32,
    rules: &RuleSet,
) -> bool {
    let Some(type_id) = rules.particle_system_type_id_by_index(index) else {
        // Native indexes unchecked; malformed Rust inputs fail safely.
        return false;
    };
    let Some(cell) = session.waypoint_cell(waypoint) else {
        return false;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let center = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(cell.0),
            y: i32::from(cell.1),
        },
        0,
    );
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let Ok(z) = crate::sim::movement::ground_pose::query_ground_height(
        &cells,
        crate::sim::components::DriveCoord {
            x: center.x,
            y: center.y,
            z: 0,
        },
    ) else {
        return false;
    };
    spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        resolved_terrain,
        alpha_shapes,
        type_id,
        IVec3::new(center.x, center.y, z),
        None,
        None,
        IVec3::ZERO,
        None,
        rules,
    );
    true
}

impl ParticleSystemStore {
    /// This changes the completion byte only. Owner and target links remain valid.
    fn finish_spawning_in_cell(&mut self, cell: (i16, i16)) {
        for system in self
            .systems
            .values_mut()
            .chain(self.presented.systems.values_mut())
        {
            let at = (
                crate::util::lepton::lepton_to_cell_packed(system.coords.x),
                crate::util::lepton::lepton_to_cell_packed(system.coords.y),
            );
            if system.alive() && at == cell {
                system.mark_done_spawning();
            }
        }
    }
}

impl Simulation {
    /// Execute89 at6DF49E..6DF518: all Alive systems whose GetCell41BEA0
    /// equals the waypoint receive virtual F8/6301E0. No type/House filter,
    /// RNG, timer, detach or physical deletion; even an empty list returns1.
    /// A presentation system there ends the same way.
    pub(crate) fn trigger_mark_particle_systems_done_at_waypoint(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        waypoint: i32,
    ) -> bool {
        let Some(cell) = session.waypoint_cell(waypoint) else {
            return false;
        };
        substrate.particle_systems.finish_spawning_in_cell(cell);
        true
    }

    /// Maintain TechnoClass's attached damage-Smoke slot from the surviving
    /// ReceiveDamage postlude (`TechnoClass +0x310`). This runs synchronously
    /// before the receiver may retaliate or return to Infantry scatter.
    #[cfg(test)]
    pub(crate) fn maintain_damage_smoke_after_receive(
        &mut self,
        stable_id: u64,
        state: crate::sim::combat::damage::DamageState,
        rules: &RuleSet,
    ) {
        maintain_damage_smoke_after_receive(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &self.effect_anims,
            &self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.alpha_shapes,
            stable_id,
            state,
            rules,
        )
    }
}

/// Maintain TechnoClass's attached damage-Smoke slot from the surviving
/// ReceiveDamage postlude (`TechnoClass +0x310`). This runs synchronously
/// before the receiver may retaliate or return to Infantry scatter.
pub(crate) fn maintain_damage_smoke_after_receive(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    effect_anims: &EffectAnims,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    alpha_shapes: &mut AlphaShapes,
    stable_id: u64,
    state: crate::sim::combat::damage::DamageState,
    rules: &RuleSet,
) {
    let Some((entity, core)) = substrate.entities.get_with_core(stable_id) else {
        return;
    };
    let shared = entity.seldom.damage_smoke_system_id.system().is_some();
    let visual = substrate.particle_systems.presented_damage_smoke(stable_id);
    let smoking = shared || visual.is_some();
    let yellow_or_red = matches!(
        state,
        crate::sim::combat::damage::DamageState::Yellow
            | crate::sim::combat::damage::DamageState::Red
    );
    if !smoking && !yellow_or_red {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let above_yellow = core
        .health()
        .compare_ratio(object.strength, rules.general.condition_yellow)
        == crate::util::native_x87::MaskedX87Ordering::Greater;

    if above_yellow {
        if smoking {
            substrate.retire_attached_damage_smoke(stable_id);
        }
        return;
    }

    if shared || !yellow_or_red {
        return;
    }

    let offset = damage_particle_offset(object);
    let raw = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let coords = IVec3::new(
        raw.x.wrapping_add(offset.x),
        raw.y.wrapping_add(offset.y),
        raw.z.wrapping_add(offset.z),
    );
    let owner_entity = stable_id;
    let mut system_types = smoke_types_last_first(&object.damage_particle_systems, rules);
    if system_types.is_empty() {
        return;
    }
    if entity.category() == crate::map::entities::EntityCategory::Structure
        && rules.buildings_list_damage_smoke_first_to_last()
    {
        system_types.reverse();
    }
    // Conversion preserves the owner id. A visual from its former type can
    // prevent a second visual, but must never suppress gameplay smoke.
    let presentation_only = effect_anims_presented(effect_anims)
        && system_types
            .iter()
            .all(|&kind| rules.particle_system_presentation_only(kind));
    if presentation_only && visual.is_some() {
        return;
    }
    let _dummy = presentation_only.then(|| {
        effective_shared_cell_dummy(resolved_terrain.as_ref(), shared_cell_dummy).detach()
    });

    // Original702952..70295F queries height only after the existing-slot,
    // damage-result and nonempty-type-list gates. Strictly greater than-10;
    // a rejected height must consume no selection RNG or constructor ID.
    if substrate
        .entities
        .get_with_status(stable_id)
        .is_none_or(|(entity, status)| {
            Simulation::damage_particle_owner_height(resolved_terrain, entity, status.on_bridge())
                <= -10
        })
    {
        return;
    }
    // VERA-only sim-scale deviation ([`Simulation::spawn_effect_particle_system`]):
    // when every candidate changes nothing but its picture, the smoke is a
    // presentation system and `+0x310` stays empty, so nothing the
    // simulation reads or hashes names it. The presentation keeps the
    // link instead: it makes no second smoke while the first lasts, takes
    // the pick from its own stream, ends the smoke's emission on a heal as
    // `retire_attached_damage_smoke` does a shared one's, and is rebuilt
    // after a player load by `Simulation::restore_presented_damage_smoke_after_load`.
    if presentation_only {
        spawn_presented_damage_smoke(
            substrate,
            interner,
            terrain_objects,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            resolved_terrain,
            shared_cell_dummy,
            alpha_shapes,
            owner_entity,
            coords,
            &system_types,
            rules,
        );
        return;
    }
    let selected =
        rng.next_range_u32_inclusive(0, system_types.len().saturating_sub(1) as u32) as usize;
    let Some(system_id) = spawn_particle_system(
        &mut *substrate,
        interner,
        &mut *terrain_objects,
        &mut *native_unique_ids_slot,
        &mut *lifecycle_test_events,
        &mut *projectiles,
        resolved_terrain.as_ref(),
        &mut *alpha_shapes,
        system_types[selected],
        coords,
        None,
        Some(owner_entity),
        IVec3::ZERO,
        None,
        rules,
    ) else {
        return;
    };
    if let Some(old) = visual {
        substrate.particle_systems.retire_presented(old);
    }
    if let Some(entity) = substrate.entities.get_mut(stable_id) {
        // A name the pointer-expiry index reads.
        let _ = entity.note_names();
        entity.seldom.damage_smoke_system_id.attach(system_id);
    }
}

/// Create one presentation damage smoke for `owner_entity` and link it in
/// the presentation store. The caller owns the gates shared with
/// [`maintain_damage_smoke_after_receive`]. The creation runs on the
/// presentation id and RNG stream and writes no simulation state.
fn spawn_presented_damage_smoke(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    alpha_shapes: &mut AlphaShapes,
    owner_entity: u64,
    coords: IVec3,
    system_types: &[ParticleSystemTypeId],
    rules: &RuleSet,
) {
    let presentation = begin_presenting_particles(
        &mut substrate.particle_systems,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
    );
    let selected = particle_rng(&mut substrate.particle_systems, &mut *rng)
        .next_range_u32_inclusive(0, system_types.len().saturating_sub(1) as u32)
        as usize;
    if let Some(system) = spawn_particle_system(
        &mut *substrate,
        interner,
        &mut *terrain_objects,
        &mut *native_unique_ids_slot,
        &mut *lifecycle_test_events,
        &mut *projectiles,
        resolved_terrain.as_ref(),
        &mut *alpha_shapes,
        system_types[selected],
        coords,
        None,
        Some(owner_entity),
        IVec3::ZERO,
        None,
        rules,
    ) {
        substrate
            .particle_systems
            .link_presented_damage_smoke(owner_entity, system);
    }
    end_presenting_particles(&mut substrate.particle_systems, presentation);
}

impl Simulation {
    /// Rebuild the presentation-only damage smoke that a save cannot keep.
    ///
    /// Picture-only smoke runs as a presentation system (`PresentedSystems`),
    /// which is not saved and starts empty after a load. A loaded object at or
    /// below `ConditionYellow` with a smoke type and no saved shared smoke gets
    /// its presentation smoke again here, using the same gates as
    /// [`maintain_damage_smoke_after_receive`]. Only the presentation store,
    /// its id/RNG stream and alpha shapes change; the simulation state, the
    /// Scenario RNG and the state hash stay those of the save.
    pub(crate) fn restore_presented_damage_smoke_after_load(&mut self, rules: &RuleSet) {
        if !effect_anims_presented(&self.effect_anims) {
            return;
        }
        // Height queries can stamp the fallback cell before the smoke
        // constructor starts. Keep those lookups local to presentation too.
        let _dummy = self.effective_shared_cell_dummy().detach();
        let mut candidates = Vec::new();
        for stable_id in self.substrate.entities.keys_sorted() {
            let Some((entity, core)) = self.substrate.entities.get_with_core(stable_id) else {
                continue;
            };
            if entity.seldom.damage_smoke_system_id.system().is_some()
                || self
                    .substrate
                    .particle_systems
                    .presented_damage_smoke(stable_id)
                    .is_some()
            {
                continue;
            }
            let status = core.status();
            // A hit can start uncloaking (state 3) before it creates smoke.
            // Only cloaking and fully hidden owners still suppress it.
            if !status.is_active()
                || !status.is_live_on_map(core.is_alive())
                || status.is_warped_out()
                || entity.crash.is_crashing()
                || entity.sinking().is_active()
                || entity
                    .cloak()
                    .is_some_and(|cloak| matches!(cloak.state(), 1 | 2))
            {
                continue;
            }
            let Some(object) = self.interner.object_type(entity.type_ref(), rules) else {
                continue;
            };
            let above_yellow = core
                .health()
                .compare_ratio(object.strength, rules.general.condition_yellow)
                == crate::util::native_x87::MaskedX87Ordering::Greater;
            if above_yellow {
                continue;
            }
            let system_types = smoke_types_last_first(&object.damage_particle_systems, rules);
            if system_types.is_empty()
                || !system_types
                    .iter()
                    .all(|&kind| rules.particle_system_presentation_only(kind))
            {
                continue;
            }
            if Simulation::damage_particle_owner_height(
                &self.map.resolved_terrain,
                entity,
                status.on_bridge(),
            ) <= -10
            {
                continue;
            }
            let offset = damage_particle_offset(object);
            let raw = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let coords = IVec3::new(
                raw.x.wrapping_add(offset.x),
                raw.y.wrapping_add(offset.y),
                raw.z.wrapping_add(offset.z),
            );
            candidates.push((stable_id, coords, system_types));
        }
        for (stable_id, coords, system_types) in candidates {
            spawn_presented_damage_smoke(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.alpha_shapes,
                stable_id,
                coords,
                &system_types,
                rules,
            );
        }
    }
}

/// BuildingClass's `NaturalParticleSystem=` constructor, as Unlimbo
/// (`0x00440EBB..0x00440F5B`) and UpdateCloak's fade-in
/// (`0x00454F72..0x0045500C`) both run it: a `ParticleSystemClass`
/// (`0x0062DC50`) of Type+0x764 at Location (`+0x9C`) plus
/// `NaturalParticleLocation=` (Type+0x768), aimed at the cell holding
/// Location (`MapClass::GetCellAt @ 0x00565730`), with no owner, the zero
/// target coordinate (`0x0089C848`, zeroed by `0x0043B0F0`) and no House.
/// `+0x30C` takes the result, NULL too. The callers own their gates; a
/// type without a system builds nothing.
pub(crate) fn construct_natural_particle_system(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    building_id: u64,
    rules: &RuleSet,
) {
    let Some((type_id, coords, cell)) = substrate.entities.get(building_id).and_then(|entity| {
        let object = interner.object_type(entity.type_ref(), rules)?;
        let type_id = rules.ps_type_id_by_name(object.natural_particle_system.as_deref()?)?;
        let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let offset = object.natural_particle_location;
        let coords = IVec3::new(
            location.x.wrapping_add(offset.x),
            location.y.wrapping_add(offset.y),
            location.z.wrapping_add(offset.z),
        );
        // RESIDUAL: off the map, Map565730 gives the shared dummy
        // cell to aim at; VERA passes no target there.
        let cell = Simulation::map_coord_cell(resolved_terrain, location.x, location.y)
            .map(|(x, y)| crate::sim::combat::TargetKind::Cell(x, y));
        Some((type_id, coords, cell))
    }) else {
        return;
    };
    let system = spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        resolved_terrain.as_ref(),
        alpha_shapes,
        type_id,
        coords,
        cell,
        None,
        IVec3::ZERO,
        None,
        rules,
    );
    if let Some(entity) = substrate.entities.get_mut(building_id) {
        let note = entity.note_names();
        entity.building.natural_particle_system.bind(system, note);
    }
}

/// UpdateCloak's fade-out end (`0x00454E7F..0x00454E9E`): a set `+0x30C`
/// system is deleted at once through its vt+0x20 with 1, and the link is
/// cleared. The delete is left for the world caller
/// ([`Teardown::DeleteParticleSystem`](crate::sim::world::Teardown::DeleteParticleSystem)),
/// which applies it when the cloak step returns; nothing in between reads
/// the system.
pub(crate) fn delete_natural_particle_system(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    building_id: u64,
) {
    let Some(system) = entities
        .get(building_id)
        .and_then(|entity| entity.building.natural_particle_system.system())
    else {
        return;
    };
    call_follow_ups.push(crate::sim::world::CallFollowUp::Teardown(
        crate::sim::world::Teardown::DeleteParticleSystem { id: system },
    ));
    if let Some(entity) = entities.get_mut(building_id) {
        entity.building.natural_particle_system.forget();
    }
}

/// BuildingClass::DestructionEffects' destroy smoke
/// (`0x00441D69..0x00441EF6`): the `DestroyParticleSystems=` Smoke types
/// from the last to the first; then, only while `+0x320` is NULL, the list
/// holds one and GetHeight (vt+0x1C8, `ObjectClass::GetHeight @
/// 0x005F5F40`) is above -10, one system at Location plus
/// `DestroySmokeOffset=` (Type+0x7C0), picked by Scenario
/// `RandomRanged(0, count - 1)` (`0x0065C7E0`) and owned by the building,
/// with no target, a zero target coordinate and no House. `+0x320` takes
/// the result.
pub(crate) fn construct_destroy_smoke(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    building_id: u64,
    rules: &RuleSet,
) {
    let Some((coords, system_types)) =
        substrate
            .entities
            .get_with_status(building_id)
            .and_then(|(entity, status)| {
                let object = interner.object_type(entity.type_ref(), rules)?;
                let smoke = smoke_types_last_first(&object.destroy_particle_systems, rules);
                if entity
                    .building
                    .destroy_smoke_particle_system
                    .system()
                    .is_some()
                    || smoke.is_empty()
                    || Simulation::damage_particle_owner_height(
                        resolved_terrain,
                        entity,
                        status.on_bridge(),
                    ) <= -10
                {
                    return None;
                }
        let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let offset = object.destroy_smoke_offset;
        let coords = IVec3::new(
            location.x.wrapping_add(offset.x),
            location.y.wrapping_add(offset.y),
            location.z.wrapping_add(offset.z),
        );
        Some((coords, smoke))
    }) else {
        return;
    };
    let pick = rng.next_range_u32_inclusive(0, system_types.len() as u32 - 1) as usize;
    let system = spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        resolved_terrain.as_ref(),
        alpha_shapes,
        system_types[pick],
        coords,
        None,
        Some(building_id),
        IVec3::ZERO,
        None,
        rules,
    );
    if let Some(entity) = substrate.entities.get_mut(building_id) {
        let note = entity.note_names();
        entity
            .building
            .destroy_smoke_particle_system
            .bind(system, note);
    }
}

/// A `DamageParticleSystems=` or `DestroyParticleSystems=` list's Smoke types
/// (ParticleSystemType+0x2B4 is 0), walked from the last entry to the first,
/// as TechnoClass::ReceiveDamage (`0x00701900`) and
/// BuildingClass::DestructionEffects (`0x00441D69..0x00441E2D`) both gather
/// them.
fn smoke_types_last_first(names: &[String], rules: &RuleSet) -> Vec<ParticleSystemTypeId> {
    names
        .iter()
        .rev()
        .filter_map(|name| rules.ps_type_id_by_name(name))
        .filter(|&id| {
            rules.particle_system_type(id).behaves_like == ParticleSystemBehavesLike::Smoke
        })
        .collect()
}

impl crate::sim::world::ObjectSubstrate {
    /// Mark the attached Techno+310 smoke system for retirement while retaining
    /// its owner pointer. Native ParticleSystem virtual F8 (6301E0) only sets
    /// its done-spawning byte; the done-empty Limbo broadcast owns pointer expiry.
    /// A presentation smoke, which the presentation links, ends the same way.
    pub(crate) fn retire_attached_damage_smoke(&mut self, stable_id: u64) {
        let system_id = self
            .entities
            .get(stable_id)
            .and_then(|entity| entity.seldom.damage_smoke_system_id.system())
            .or_else(|| self.particle_systems.presented_damage_smoke(stable_id));
        if let Some(system_id) = system_id
            && let Some(system) = self.particle_systems.get_mut(system_id)
        {
            system.mark_done_spawning();
        }
    }
}

/// TechnoTypeClass::GetDamageParticleOffset @0x007178C0. The screen-relative
/// arm (`DamSmkOffScrnRel=`, +0x7BC) converts X/Y through
/// IsometricPixelToWorld (`0x006D2070`, called at `0x007178FB`), subtracts ten
/// times Z from both, and makes Z a height from `Sqrt_Approx(2 * (10Z)²)`
/// scaled by 0.58 (`0x0071793B`) through ftol (`0x00717944`).
fn damage_particle_offset(object: &crate::rules::object_type::ObjectType) -> IVec3 {
    let offset = object.damage_smoke_offset;
    if !object.dam_smk_off_scrn_rel {
        return offset;
    }

    let (iso_x, iso_y) =
        crate::util::pixel_conversion::PixelConversionBounds::isometric_pixel_to_leptons(
            offset.x, offset.y,
        );
    let z_times_ten = offset.z.wrapping_mul(10);
    // Every i32 Z gives a finite root, so the fallback never runs.
    let magnitude = damage_particle_height(z_times_ten).unwrap_or(0);
    let vertical = if offset.z >= 0 { -magnitude } else { magnitude };

    IVec3::new(
        iso_x.wrapping_sub(z_times_ten),
        iso_y.wrapping_sub(z_times_ten),
        vertical,
    )
}

/// `0x00717921..0x00717944`: FILD, square, double, Sqrt_Approx, FMUL by the
/// binary64 0.58 at `0x007F4FC0`, then ftol's low 32 bits.
fn damage_particle_height(z_times_ten: i32) -> Result<i32, NativeX87Error> {
    let z = X87Chop53::load_i32(z_times_ten);
    let squared_twice = X87Chop53::add(X87Chop53::mul(z, z), X87Chop53::mul(z, z));
    let root = X87Chop53::load_f32(sqrt_approx_f32(squared_twice)?)?;
    let scale = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3FE2_8F5C_28F5_C28F))?;
    Ok(X87Chop53::ftol_i64(X87Chop53::mul(root, scale))? as i32)
}

/// ParticleSystemClass::CreateParticle62E380 (original gamemd.exe): the
/// explicit source and target feed the common Particle constructor. There is
/// no ParticleCap gate here; Fire/Smoke AI own their admission checks.
pub(super) fn spawn_particle(
    sys: &mut ParticleSystem,
    coords: IVec3,
    target_coords: IVec3,
    rules: &RuleSet,
    substrate: &mut ObjectSubstrate,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
) -> bool {
    // Ares 3.0 ParticleSystemClass_SpawnParticle (Ares.dll 100290B0, hook
    // 0x62E380 at the entry, returning to its `ret 8` at 0x62E428): a system
    // Ares simulates constructs no ParticleClass.
    if sys.ares.is_some() {
        return false;
    }
    let pst = rules.particle_system_type(sys.type_id);
    let Some(pt_id) = pst.holds_what else {
        return false;
    };
    let particle = Particle::new(
        pt_id,
        coords,
        target_coords,
        rules,
        substrate,
        rng,
        native_unique_ids_slot,
        terrain,
        alpha_shapes,
    );
    sys.particles.push(particle);
    true
}

/// ParticleClass's constructor velocity: target less source, each component
/// stored as binary32 (`0x0062B6C6..0x0062B707`), then normalized in place
/// (`0x0062B8D7..0x0062B956`): `(x² + y²) + z²` through `Sqrt_Approx`, each
/// component divided by that length and stored as binary32. A zero length
/// leaves the vector as it is.
pub(super) fn native_velocity(source: IVec3, target: IVec3) -> [NativeF32Bits; 3] {
    let velocity = [
        target.x.wrapping_sub(source.x),
        target.y.wrapping_sub(source.y),
        target.z.wrapping_sub(source.z),
    ]
    .map(|delta| {
        X87Chop53::store_f32(X87Chop53::load_i32(delta))
            .expect("a coordinate difference is a finite binary32")
    });
    let [x, y, z] = velocity
        .map(|component| X87Chop53::load_f32(component).expect("a stored binary32 is finite"));
    let squared = X87Chop53::add(
        X87Chop53::add(X87Chop53::mul(x, x), X87Chop53::mul(y, y)),
        X87Chop53::mul(z, z),
    );
    let length = sqrt_approx_f32(squared).expect("a sum of binary32 squares is finite");
    if length.bits() == 0 {
        return velocity;
    }
    let length = X87Chop53::load_f32(length).expect("Sqrt_Approx returns a finite binary32");
    [x, y, z].map(|component| {
        X87Chop53::div(component, length)
            .and_then(X87Chop53::store_f32)
            .expect("a component over a nonzero length is a finite binary32")
    })
}

/// The state-AI advance ParticleClass's constructor leaves
/// (`0x0062B956..0x0062BA51`). A type without `Normalized=` (`+0x30F`) keeps
/// `StateAIAdvance=`. A normalized one takes the fewer of the ticks its
/// particle needs to cover the source-target distance along x and along y.
/// Each axis step is `|ftol(velocity × speed)|` stored as binary32,
/// and an axis counts only with a step: the `1e-6` test passes any whole step
/// from 1. The x ticks `|dx| / step` stay on the x87 (9999.0 without an x
/// step); the y ticks are stored as binary32 and replace them unless the x
/// ticks are smaller. The advance is the low byte of
/// `ftol(ticks / (FinalDamageState + 1) + 1.0)`, the state sign-extended; a
/// state of -1 divides by zero, which the masked x87 converts to 0. `speed`
/// is the particle's stored binary32 scalar (`+0xE4`).
pub(super) fn spawn_state_ai_advance(
    pt: &crate::rules::particle_type::ParticleType,
    source: IVec3,
    target: IVec3,
    velocity: [NativeF32Bits; 3],
    speed: NativeF32Bits,
) -> u8 {
    // `0x007EF920`.
    const NO_STEP_TICKS: NativeF32Bits = NativeF32Bits::from_bits(0x461C_3C00);
    if !pt.normalized {
        return pt.state_ai_advance;
    }
    use crate::util::native_x87::MaskedX87Chop53 as Masked;
    // `speed` is the type's `Velocity=` (`ParticleClass+0xE4`), which INI
    // text can make infinite: the step product is the masked x87's, whose
    // conversion of an infinity or NaN gives 0, so such an axis has no step.
    // Everything after a step is a whole number or a constant.
    let speed = Masked::load_f32(speed);
    let step =
        |component| Masked::ftol_i32_low_masked(Masked::mul(Masked::load_f32(component), speed));
    let load = |bits| X87Chop53::load_f32(bits).expect("a stored whole-number tick is finite");
    let [step_x, step_y] = [
        step(velocity[0]).wrapping_abs(),
        step(velocity[1]).wrapping_abs(),
    ];
    let ticks = |from: i32, to: i32, step: i32| {
        let step = X87Chop53::store_f32(X87Chop53::load_i32(step))
            .expect("a whole step is a finite binary32");
        X87Chop53::div(
            X87Chop53::load_i32(from.wrapping_sub(to).wrapping_abs()),
            load(step),
        )
        .expect("an axis counts only with a step")
    };

    let mut best = if step_x > 0 {
        ticks(source.x, target.x, step_x)
    } else {
        load(NO_STEP_TICKS)
    };
    if step_y > 0 {
        let y_ticks = X87Chop53::store_f32(ticks(source.y, target.y, step_y))
            .expect("whole-lepton ticks are a finite binary32");
        if X87Chop53::compare(best, load(y_ticks)) != X87Ordering::Less {
            best = load(y_ticks);
        }
    }
    let divisor = X87Chop53::load_i32(i32::from(pt.final_damage_state as i8) + 1);
    let one = X87Chop53::load_f64(NativeF64Bits::ONE).expect("1.0 is finite");
    let advance = X87Chop53::div(best, divisor).map_or(0, |per_state| {
        X87Chop53::ftol_i32_low_masked(X87Chop53::add(per_state, one))
    });
    advance as u8
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::{AttachedParticleSystem, DamageSmoke};
    use crate::sim::rng::SimRng;
    use crate::util::sparse::Sparse;

    #[test]
    fn sparse_particle_links_avoid_default_storage_and_roundtrip() {
        let mut spark = Sparse::<AttachedParticleSystem>::default();
        assert!(!spark.is_stored());
        assert_eq!(
            crate::util::save_codec::serialize(&spark).unwrap(),
            crate::util::save_codec::serialize(&AttachedParticleSystem::default()).unwrap()
        );
        spark.bind(Some(7), crate::sim::game_entity::NameNote::fixture());
        assert!(spark.is_stored());
        let bytes = crate::util::save_codec::serialize(&spark).unwrap();
        let loaded: Sparse<AttachedParticleSystem> =
            crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(*loaded, *spark);
        assert_eq!(loaded.system(), Some(7));
        assert_eq!(
            crate::util::save_codec::layout::describe::<Sparse<AttachedParticleSystem>>().unwrap(),
            crate::util::save_codec::layout::describe::<AttachedParticleSystem>().unwrap()
        );

        let mut smoke = Sparse::<DamageSmoke>::default();
        assert!(!smoke.is_stored());
        assert_eq!(
            crate::util::save_codec::serialize(&smoke).unwrap(),
            crate::util::save_codec::serialize(&DamageSmoke::default()).unwrap()
        );
        smoke.set_for_test(Some(9));
        let bytes = crate::util::save_codec::serialize(&smoke).unwrap();
        let loaded: Sparse<DamageSmoke> = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(*loaded, *smoke);
        assert_eq!(loaded.system(), Some(9));
        assert_eq!(
            crate::util::save_codec::layout::describe::<Sparse<DamageSmoke>>().unwrap(),
            crate::util::save_codec::layout::describe::<DamageSmoke>().unwrap()
        );
    }

    /// Ares TechnoClass_Update_DamageSparks (Ares.dll 1004B760, hook
    /// 0x6FACD9): `DamageSparks=yes` admits a damaged vehicle to the Spark
    /// producer stock keeps to Cyborg infantry (its two Scenario draws).
    #[test]
    fn ares_damage_sparks_admits_a_vehicle_to_the_spark_producer() {
        use crate::sim::game_entity::GameEntity;
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=SPARKY\n1=PLAIN\n\
             [SPARKY]\nStrength=100\nDamageSparks=yes\nDamageParticleSystems=Sys\n\
             [PLAIN]\nStrength=100\nDamageParticleSystems=Sys\n\
             [Particles]\n0=Spk\n[ParticleSystems]\n0=Sys\n\
             [Spk]\nBehavesLike=Spark\nMaxEC=10\n[Sys]\nBehavesLike=Spark\nHoldsWhat=Spk\n",
        ))
        .unwrap();
        let draws = |name: &str| {
            let mut sim = Simulation::new();
            let id = sim.substrate.allocate_stable_id();
            let mut entity = GameEntity::test_default(id, name, "A", 3, 3);
            entity.set_type_ref_for_test(sim.interner.intern(name));
            entity.set_owner_for_test(sim.interner.intern("A"));
            sim.substrate.entities.insert(entity);
            sim.substrate
                .entities
                .health_mut_for_test(id)
                .unwrap()
                .set_for_test(20);
            let before = sim.scenario_rng.logical_state();
            update_damage_spark_after_ai(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                &sim.map.resolved_terrain,
                &mut sim.alpha_shapes,
                id,
                &rules,
            );
            sim.scenario_rng.logical_state() != before
        };
        assert!(draws("SPARKY"));
        assert!(!draws("PLAIN"));
    }

    /// The drawn index counts a building's list from its end, except in a
    /// recording with Ares. A vehicle's is always counted from the end.
    #[test]
    fn a_recorded_building_picks_its_smoke_in_written_order() {
        use crate::map::entities::EntityCategory;
        use crate::rules::cncnet_client::CncnetClient;
        use crate::rules::recording_rules::RecordingRules;
        use crate::sim::game_entity::GameEntity;
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=CAR\n[BuildingTypes]\n0=HUT\n\
             [CAR]\nStrength=100\nDamageParticleSystems=A,B\n\
             [HUT]\nStrength=100\nDamageParticleSystems=A,B\n\
             [Particles]\n0=Smk\n[ParticleSystems]\n0=A\n1=B\n\
             [Smk]\nBehavesLike=Smoke\nMaxEC=10\n[A]\nBehavesLike=Smoke\nHoldsWhat=Smk\n\
             [B]\nBehavesLike=Smoke\nHoldsWhat=Smk\n",
        ))
        .unwrap();
        for ares in [false, true] {
            rules.set_ares_for_test(ares);
            for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
                rules.set_recording_for_test(client.map(RecordingRules::new));
                for (name, category) in [
                    ("CAR", EntityCategory::Unit),
                    ("HUT", EntityCategory::Structure),
                ] {
                    let mut sim = Simulation::new();
                    let id = sim.substrate.allocate_stable_id();
                    let mut entity = GameEntity::test_default(id, name, "A", 3, 3);
                    entity.set_category_for_test(category);
                    entity.set_type_ref_for_test(sim.interner.intern(name));
                    entity.set_owner_for_test(sim.interner.intern("A"));
                    sim.substrate.entities.insert(entity);
                    let health = sim.substrate.entities.health_mut_for_test(id);
                    health.unwrap().set_for_test(40);
                    let mut rng = sim.scenario_rng.clone();
                    let written = ares && client.is_some() && category == EntityCategory::Structure;
                    let order = if written { ["A", "B"] } else { ["B", "A"] };
                    let expected = order[rng.next_range_u32_inclusive(0, 1) as usize];
                    sim.maintain_damage_smoke_after_receive(
                        id,
                        crate::sim::combat::damage::DamageState::Yellow,
                        &rules,
                    );
                    let entity = sim.entities().get(id).unwrap();
                    let smoke = entity.seldom.damage_smoke_system_id.system().unwrap();
                    assert_eq!(
                        sim.particle_systems().get(smoke).unwrap().type_id(),
                        rules.ps_type_id_by_name(expected).unwrap(),
                        "{ares} {client:?} {name}"
                    );
                    assert_eq!(sim.scenario_rng.logical_state(), rng.logical_state());
                }
            }
        }
    }

    #[test]
    fn original_96_receiver_height_rows_gate_constructor_and_rng() {
        use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
        use crate::sim::game_entity::GameEntity;
        let rows: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/receiver_smoke_height.json",
        ))
        .unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 96);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\nDamageParticleSystems=Sys,SysTwo\nDamageSmokeOffset=0,0,0\nDamSmkOffScrnRel=no\n[Particles]\n0=Smk\n[ParticleSystems]\n0=Sys\n1=SysTwo\n[Smk]\nBehavesLike=Smoke\nMaxEC=10\n[Sys]\nBehavesLike=Smoke\nHoldsWhat=Smk\n[SysTwo]\nBehavesLike=Smoke\nHoldsWhat=Smk\n")).unwrap();
        for row in rows.as_array().unwrap() {
            let input = &row["input"];
            let x = input["xy"][0].as_i64().unwrap() as i32;
            let y = input["xy"][1].as_i64().unwrap() as i32;
            let z = input["z"].as_i64().unwrap() as i32;
            let mut sim = Simulation::new();
            let id = sim.substrate.allocate_stable_id();
            let mut entity =
                GameEntity::test_default(id, "TEST", "A", (x >> 8) as u16, (y >> 8) as u16);
            entity.set_type_ref_for_test(sim.interner.intern("TEST"));
            entity.set_owner_for_test(sim.interner.intern("A"));
            entity
                .position
                .set_sub_x_for_test(SimFixed::from_num(x & 255));
            entity
                .position
                .set_sub_y_for_test(SimFixed::from_num(y & 255));
            entity.position.set_exact_z_leptons_for_test(Some(z));
            let on_bridge = input["on_bridge"].as_bool().unwrap();
            let mut cell = test_flat_cell(entity.position.rx(), entity.position.ry());
            cell.level = input["level"].as_u64().unwrap() as u8;
            cell.slope_type = input["slope"].as_u64().unwrap() as u8;
            sim.map.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(8, 8, vec![cell]));
            assert_eq!(
                Simulation::damage_particle_owner_height(
                    &sim.map.resolved_terrain,
                    &entity,
                    on_bridge,
                ),
                row["output"]["height"].as_i64().unwrap() as i32
            );
            sim.substrate.entities.insert(entity);
            sim.substrate
                .entities
                .health_mut_for_test(id)
                .unwrap()
                .set_for_test(40);
            sim.substrate
                .entities
                .status_mut_for_test(id)
                .unwrap()
                .set_on_bridge_for_test(on_bridge);
            let before_rng = sim.scenario_rng.logical_state();
            sim.maintain_damage_smoke_after_receive(
                id,
                crate::sim::combat::damage::DamageState::Yellow,
                &rules,
            );
            let smoke = sim
                .entities()
                .get(id)
                .unwrap()
                .seldom
                .damage_smoke_system_id
                .system();
            assert_eq!(
                smoke.is_some(),
                row["output"]["spawn_admitted"] == true,
                "{row}"
            );
            if let Some(smoke) = smoke {
                assert_eq!(
                    sim.particle_systems().get(smoke).unwrap().coords,
                    IVec3::new(x, y, z)
                );
                assert_ne!(sim.scenario_rng.logical_state(), before_rng);
            } else {
                assert_eq!(sim.scenario_rng.logical_state(), before_rng);
                assert_eq!(sim.substrate.allocate_stable_id(), id + 1);
            }
        }
    }
    use super::*;
    use crate::rules::ini_parser::IniFile;

    /// GetDamageParticleOffset (`0x007178C0`): the screen-relative height is
    /// `Sqrt_Approx(2 * 100²)` (about 141.4) times 0.58 (`0x0071793B`), and X/Y
    /// go through IsometricPixelToWorld (30, 15 pixels is 256, 0 leptons).
    #[test]
    fn screen_relative_damage_offset_scales_its_height() {
        use crate::rules::object_type::{ObjectCategory, ObjectType};
        let ini = IniFile::from_str("[X]\nDamageSmokeOffset=30,15,10\nDamSmkOffScrnRel=yes\n");
        let object =
            ObjectType::from_ini_section("X", ini.section("X").unwrap(), ObjectCategory::Vehicle);
        assert_eq!(damage_particle_offset(&object), IVec3::new(156, -100, -82));
    }

    /// ParticleClass's constructor executed on each row
    /// (`tools/spatial_oracle/sqrt_approx_distances.py`), against
    /// `spawn_particle` for a `Normalized=` Fire type of the row's speed and
    /// `FinalDamageState=`: the binary32 vector bit for bit, the direction
    /// that vector toward zero within one `SimFixed` step, and the state-AI
    /// advance byte.
    #[test]
    fn normalized_spawn_matches_original_rows() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/sqrt_approx_distances.json",
        ))
        .unwrap();
        let rows = corpus["particle"].as_array().unwrap();
        for row in rows {
            let name = &row["name"];
            let [source, target] = [&row["source"], &row["target"]]
                .map(|v| IVec3::from_array(serde_json::from_value(v.clone()).unwrap()));
            let ini_text = format!(
                "[Particles]\n\
                 1=FireStream\n\
                 [FireStream]\n\
                 BehavesLike=Fire\n\
                 MaxEC=10\n\
                 Velocity={}\n\
                 StateAIAdvance=6\n\
                 FinalDamageState={}\n\
                 Normalized=yes\n\
                 [ParticleSystems]\n\
                 1=FireSys\n\
                 [FireSys]\n\
                 BehavesLike=Fire\n\
                 HoldsWhat=FireStream\n\
                 ParticleCap=5\n",
                row["speed"], row["final_damage_state"],
            );
            let rules = RuleSet::from_ini(&IniFile::from_str(&ini_text)).expect("rules parse");
            let mut sim = Simulation::new();
            let sys_id = spawn_particle_system(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                sim.map.resolved_terrain.as_ref(),
                &mut sim.alpha_shapes,
                ParticleSystemTypeId(0),
                source,
                None,
                None,
                target,
                None,
                &rules,
            )
            .unwrap();
            let mut sys = sim
                .substrate
                .particle_systems
                .take_for_tick(sys_id)
                .unwrap();
            let sys_target = sys.target_coords;
            assert!(
                spawn_particle(
                    &mut sys,
                    source,
                    sys_target,
                    &rules,
                    &mut sim.substrate,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    sim.map.resolved_terrain.as_ref(),
                    &mut sim.alpha_shapes
                ),
                "{name}"
            );

            let particle = &sys.particles[0];
            let velocity: [u32; 3] = serde_json::from_value(row["velocity"].clone()).unwrap();
            assert_eq!(
                native_velocity(source, target).map(NativeF32Bits::bits),
                velocity,
                "{name}"
            );
            assert_eq!(
                particle.direction.map(NativeF32Bits::bits),
                velocity,
                "{name}"
            );
            assert_eq!(
                u64::from(particle.state_ai_advance),
                row["advance"].as_u64().unwrap(),
                "{name}"
            );
        }
        assert_eq!(rows.len(), 13);
    }

    /// `Velocity=1e999` reads as an infinity; the masked step conversion
    /// gives neither axis a step, so the advance is from the 9999.0 ticks:
    /// the low byte of `ftol(9999 / 1 + 1)`.
    #[test]
    fn an_infinite_normalized_velocity_has_no_axis_step() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Particles]\n1=FireStream\n\
             [FireStream]\nBehavesLike=Fire\nMaxEC=10\nVelocity=1e999\n\
             StateAIAdvance=6\nFinalDamageState=0\nNormalized=yes\n",
        ))
        .expect("rules parse");
        let pt = rules.particle_type(crate::rules::particle_type::ParticleTypeId(0));
        let source = IVec3::new(0, 0, 0);
        let target = IVec3::new(700, -300, 0);
        let advance = spawn_state_ai_advance(
            pt,
            source,
            target,
            native_velocity(source, target),
            pt.velocity,
        );
        assert_eq!(advance, 10_000u32 as u8);
    }

    // A Smoke system holding a Smoke (or behaviour-less) type is simulated by
    // Ares, whose SpawnParticle hook (0x62E380) builds no ParticleClass.
    #[test]
    fn spawn_particle_constructs_empty_named_type_when_holds_what_unset() {
        // ParticleSystemTypeReadINI64430F binds the empty-named ParticleType.
        let ini_text = "[ParticleSystems]\n\
                        1=NoHold\n\
                        [NoHold]\n\
                        BehavesLike=Smoke\n\
                        ParticleCap=10\n";
        let ini = IniFile::from_str(ini_text);
        let rules = RuleSet::from_ini(&ini).expect("rules parse");
        let mut sim = Simulation::new();
        let sys_id = spawn_particle_system(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.terrain_objects,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.projectiles,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes,
            ParticleSystemTypeId(0),
            IVec3::ZERO,
            None,
            None,
            IVec3::ZERO,
            None,
            &rules,
        )
        .unwrap();
        *crate::sim::world::particle_rng(
            &mut sim.substrate.particle_systems,
            &mut sim.scenario_rng,
        ) = SimRng::new(1);
        let mut sys = sim
            .substrate
            .particle_systems
            .take_for_tick(sys_id)
            .unwrap();
        assert!(spawn_particle(
            &mut sys,
            IVec3::ZERO,
            IVec3::ZERO,
            &rules,
            &mut sim.substrate,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.alpha_shapes
        ));
        assert_eq!(sys.particles.len(), 1);
        let particle = &sys.particles[0];
        assert_eq!(rules.particle_type(particle.type_id()).name, "");
        assert_eq!(particle.lifetime_remaining(), 1);
    }
}
