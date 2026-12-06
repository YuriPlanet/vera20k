//! UnInit and pending delete: `uninit_with_context`, particle-system
//! retirement, building cargo deletion, `finalize_and_remove_common` and the
//! pending-delete drain.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::house_tracking::HouseTracking;
use crate::sim::world::substrate::{DeferredDeleteTicket, ObjectKind};
use crate::sim::world::{CallFollowUps, FrameEffects, Simulation};

#[cfg(any(test, feature = "test-support"))]
use super::LifecycleTestEvent;
use super::{LifecycleOutput, UninitContext};
use crate::rules::sound_ini::SoundReference;
use crate::sim::anim_class::AnimStore;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::bomb::BombList;
use crate::sim::building_art::clear_all_building_anim_slots;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::combat::parasite::reset_parasite_grapple;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::ext_modules::forget_ext_module_object;
use crate::sim::game_entity::destroy_ares_attach_effects;
#[cfg(feature = "phobos")]
use crate::sim::house_tracking::phobos_tracking_begin_uninit;
#[cfg(feature = "phobos")]
use crate::sim::house_tracking::phobos_tracking_end_uninit;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::passenger::pop_cargo_head;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::leave_team;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::delete_live_tag;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::DeferredDeleteQueue;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::LoadObjectLifecycle;
use crate::sim::world::LogicVector;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::alpha_shape::delete_alpha_shape;
use crate::sim::world::alpha_shape::delete_anim_alpha_shape;
use crate::sim::world::crash::kill_passengers;
use crate::sim::world::disk_laser::destroy_disk_laser;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::PhobosLimboControl;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::detach::run_represented_uninit_pre_hook;
use crate::sim::world::lifecycle::logic_objects::begin_terrain_limbo;
use crate::sim::world::lifecycle::logic_objects::classify_object;
use crate::sim::world::lifecycle::logic_objects::conceal_anim;
use crate::sim::world::lifecycle::logic_objects::conceal_particle_system;
use crate::sim::world::lifecycle::logic_objects::finish_terrain_limbo;
use crate::sim::world::lifecycle::logic_objects::unregister_logic_object;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::lifecycle::pointer_expiry::notify_anim_pointer_expired;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::object_sound::drop_object_custom_sound;
use crate::sim::world::planning::destroy_planning_token;
use crate::sim::world::spotlight::SpotlightStore;
use crate::sim::world::spotlight::finish_spotlight_destruction;
use crate::sim::world::spotlight::finish_spotlight_retirement;
use crate::sim::world::spotlight::spotlight_alive;
use crate::sim::world::spotlight::spotlight_parent;
use crate::sim::world::world_spawn::entity_object_type;

impl Simulation {
    /// ObjectClass::UnInit represented ordering on the rules an empty INI
    /// reads to.  Physical removal is deferred.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn uninit(&mut self, stable_id: u64) {
        self.uninit_with_context(stable_id, UninitContext::default());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn uninit_with_rules(&mut self, stable_id: u64, rules: &RuleSet) {
        self.uninit_with_context(stable_id, UninitContext::new(rules));
    }

    pub fn uninit_with_context(&mut self, stable_id: u64, mut context: UninitContext<'_>) {
        if classify_object(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        ) == Some(ObjectKind::Terrain)
        {
            self.retire_non_entity_object(stable_id, context);
            return;
        }
        let Some(kind) = classify_uninit_kind(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        ) else {
            return;
        };
        if kind == ObjectKind::Entity {
            self.run_entity_uninit_pre_hook(stable_id, &mut context);
        }
        // ObjectClass::UnInit's first statement (`0x005F65F3`) defuses a
        // carried bomb silently: sold, crushed, erased.
        Self::bomb_defuse(
            &mut self.substrate,
            &mut self.bombs,
            &mut self.sound_events,
            stable_id,
        );
        self.notify_pointer_expired(stable_id, context.reborrow());
        self.finish_uninit_kind(stable_id, kind, context);
        queue_uninit_delete(
            &mut self.substrate.phobos_limbo_control,
            &mut self.substrate.pending_delete,
            &mut self.lifecycle_test_events,
            stable_id,
            kind,
        );
    }
}

fn classify_uninit_kind(
    logic: &LogicVector,
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &crate::sim::world::SpotlightStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> Option<ObjectKind> {
    match classify_object(
        logic,
        entities,
        anims,
        voxel_anims,
        spotlights,
        particle_systems,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    ) {
        Some(
            kind @ (ObjectKind::Entity
            | ObjectKind::Spotlight
            | ObjectKind::Smudge
            | ObjectKind::VoxelAnim),
        ) => Some(kind),
        Some(ObjectKind::Particle) if particle_systems.detached_particle(stable_id).is_some() => {
            Some(ObjectKind::Particle)
        }
        // A particle still in its system retires with it; the other kinds
        // retire through their own owners, never this UnInit.
        Some(
            ObjectKind::Particle
            | ObjectKind::Anim
            | ObjectKind::ParticleSystem
            | ObjectKind::Terrain
            | ObjectKind::Projectile
            | ObjectKind::Wave,
        )
        | None => None,
    }
}

impl Simulation {
    fn run_entity_uninit_pre_hook(&mut self, stable_id: u64, context: &mut UninitContext<'_>) {
        let Some(entity) = self.substrate.entities.get(stable_id) else {
            return;
        };
        // `FootClass::UnInit @ 0x004DE5DD` frees a controller's captives
        // first (a crushed or otherwise removed Yuri or Mastermind).
        let foot = matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        );
        if foot && entity.capture_manager().is_some() {
            self.free_all_captures(
                stable_id,
                context.rules(),
                context.registry(),
                context.effects(),
            );
        }
        // `0x004DE5F0`: a Magnetron lets go of what it holds.
        if foot
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.lift.target().is_some())
        {
            self.release_locomotor(
                stable_id,
                true,
                context.rules(),
                context.registry(),
                context.effects(),
            );
        }
        // `0x004DE604`: then the object leaves its team.
        if foot {
            leave_team(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                stable_id,
                false,
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
        }

        run_represented_uninit_pre_hook(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            stable_id,
        );
        #[cfg(feature = "phobos")]
        phobos_tracking_begin_uninit(
            &self.substrate.entities,
            &mut self.substrate.phobos_limbo_control,
            &mut self.houses,
            stable_id,
        );
        // `ObjectClass::UnInit` kills a Techno's passengers with no attacker
        // (`0x005F660D`).
        kill_passengers(
            &mut self.substrate.call_follow_ups,
            stable_id,
            None,
            context.reborrow(),
        );
        self.apply_call_follow_ups(context.rules(), context.effects());

        #[cfg(any(test, feature = "test-support"))]
        {
            let (object_alive, cell_marked) = self
                .substrate
                .entities
                .get(stable_id)
                .map(|entity| (entity.lifecycle.object_alive, entity.lifecycle.cell_marked))
                .unwrap_or((false, false));
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::UninitRemovalNotifyBoundary {
                    stable_id,
                    object_alive,
                    cell_marked,
                    resolvable: self.substrate.entities.contains(stable_id),
                },
            );
        }
    }

    fn finish_uninit_kind(&mut self, stable_id: u64, kind: ObjectKind, context: UninitContext<'_>) {
        match kind {
            ObjectKind::Spotlight => {
                self.notify_pointer_expired(stable_id, context);
                finish_spotlight_retirement(
                    &mut self.substrate,
                    &mut self.terrain_objects,
                    &mut self.projectiles,
                    &mut self.waves,
                    self.map.smudge_grid.as_ref(),
                    stable_id,
                );
            }
            ObjectKind::Smudge => {
                // Whole Smudge6B4A50 delegates to Object5F65F0. Its Mark(0)
                // writes no cell data; preserve its existing fused Conceal tail.
                self.notify_pointer_expired(stable_id, context);
                self.map
                    .smudge_grid
                    .as_mut()
                    .unwrap()
                    .finish_uninit(stable_id);
            }
            ObjectKind::Particle => {
                let _ = self.object_conceal_with_context(stable_id, context);
                self.substrate
                    .particle_systems
                    .finish_particle_retirement(stable_id);
            }
            ObjectKind::VoxelAnim => {
                // Voxel74A700 inherits ObjectUnInit5F65F0: Limbo while
                // Alive, clear +90, then queue the same retained body.
                let _ = self.object_conceal_with_context(stable_id, context);
                if let Some(piece) = self.substrate.voxel_anims.get_mut(stable_id) {
                    piece.lifecycle_mut().object_alive = false;
                }
            }
            ObjectKind::Entity => {
                let _ = self.techno_limbo_with_context(stable_id, context);
                if let Some(entity) = self.substrate.entities.get_mut(stable_id) {
                    entity.lifecycle.object_alive = false;
                    entity.death.begin();
                }
            }
            ObjectKind::Anim
            | ObjectKind::ParticleSystem
            | ObjectKind::Terrain
            | ObjectKind::Projectile
            | ObjectKind::Wave => unreachable!("{kind:?} {stable_id} never reaches UnInit"),
        }
    }
}

fn queue_uninit_delete(
    phobos_limbo_control: &mut PhobosLimboControl,
    pending_delete: &mut DeferredDeleteQueue,
    lifecycle_test_events: &mut LifecycleTestEvents,
    stable_id: u64,
    _kind: ObjectKind,
) {
    #[cfg(not(feature = "phobos"))]
    let _ = phobos_limbo_control;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::UninitAliveCleared { stable_id },
    );

    // Native append has no duplicate suppression.  The drain collapses all
    // occurrences when this dead object becomes the selected ready entry.
    pending_delete.queue_object(stable_id);
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::PendingDeleteQueued { stable_id },
    );
    #[cfg(feature = "phobos")]
    if _kind == ObjectKind::Entity {
        phobos_tracking_end_uninit(&mut *phobos_limbo_control);
    }
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn despawn_entity(&mut self, stable_id: u64) {
        self.uninit(stable_id);
    }

    /// The tests' composite of the production retirement, the
    /// [`Teardown::RetireParticleSystem`](crate::sim::world::Teardown::RetireParticleSystem)
    /// arm of `apply_teardown` (`world/follow_ups.rs`):
    /// [`begin_particle_system_retirement`], the expiry announcement
    /// it asks for, then [`finish_particle_system_retirement`].
    #[cfg(test)]
    pub(crate) fn retire_particle_system(&mut self, stable_id: u64, context: UninitContext<'_>) {
        if let Some(expire) =
            begin_particle_system_retirement(&mut self.substrate.particle_systems, stable_id)
        {
            if expire {
                self.notify_pointer_expired(stable_id, context);
            }
            finish_particle_system_retirement(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &mut self.waves,
                &self.map,
                stable_id,
                expire,
            );
        }
    }
}

/// The start of a done, empty particle system's retirement at the end of
/// its AI (SystemAI62FDC7..62FDE7). Particle systems stay resolvable
/// until the ordinary common late drain; their owned particles have
/// already emptied before this transition. It answers whether the system
/// is not yet in limbo, so the ObjectLimbo5F4D30 the AI calls while Alive
/// is still set runs its body: its literal control1 dispatch, which the
/// caller makes ([`Simulation::notify_pointer_expired`]), clears
/// Techno+308/+310 synchronously, before the late destructor. The caller
/// then finishes ([`finish_particle_system_retirement`]). `None`
/// for a system that is not ready, and for a presentation system, which
/// nothing lists: it leaves its store at once.
#[must_use = "Some(true) owes notify_pointer_expired; then finish_particle_system_retirement"]
pub(crate) fn begin_particle_system_retirement(
    particle_systems: &mut ParticleSystemStore,
    stable_id: u64,
) -> Option<bool> {
    let ready = particle_systems.get(stable_id).is_some_and(|system| {
        system.alive() && system.done_spawning() && system.particles().is_empty()
    });
    if !ready {
        return None;
    }
    if crate::sim::particles::is_presented_particle_id(stable_id) {
        particle_systems.retire_presented(stable_id);
        return None;
    }
    particle_systems
        .get(stable_id)
        .map(|system| !system.in_limbo())
}

/// The rest of SystemAI62FDC7..62FDE7's retirement after
/// [`begin_particle_system_retirement`]: when the caller announced
/// the expiry (`expired`), the rest of ObjectLimbo5F4D30, which leaves
/// Display and Logic; then Alive is cleared and the deletion queued.
pub(crate) fn finish_particle_system_retirement(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    map: &WorldMap,
    stable_id: u64,
    expired: bool,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    if expired {
        conceal_particle_system(
            substrate,
            terrain_objects,
            projectiles,
            waves,
            map.smudge_grid.as_ref(),
            stable_id,
        );
    }
    substrate.particle_systems.enter_limbo(stable_id);
    substrate.pending_delete.queue_object(stable_id);
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        lifecycle_test_events,
        LifecycleTestEvent::PendingDeleteQueued { stable_id },
    );
}

impl Simulation {
    /// A particle system deleted at once rather than retired: its vt+0x20
    /// with 1 (`0x00630230`) runs `~ParticleSystemClass @ 0x0062E070` and
    /// frees the body. The destructor announces the expiry (`0x0062E092`),
    /// Limbos the system (`0x0062E099`), deletes each particle
    /// (`0x0062E0AE..0x0062E15D`) and leaves the system lists, all of which
    /// the common destructor below does, so every listener's link clears and
    /// the system and its particles are gone this frame. The destructor reads
    /// no GameState. A queued ticket would name a freed body, so it goes too.
    pub(crate) fn delete_particle_system_now(
        &mut self,
        stable_id: u64,
        context: UninitContext<'_>,
    ) {
        if !self.substrate.particle_systems.contains_key(stable_id) {
            return;
        }
        self.substrate.pending_delete.remove_object(stable_id);
        // Each particle's own destructor announces its expiry
        // (`0x0062D9C8`); the common destructor below gives it to the glows,
        // the only listener that holds a particle id.
        self.finalize_and_remove_common(stable_id, context, 1);
    }
}

/// A queued object's IsReadyToDelete (vt+0x44), by kind. An ID no store
/// holds is ready.
fn pending_object_is_ready(
    logic: &LogicVector,
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    stable_id: u64,
) -> bool {
    let Some(kind) = classify_object(
        logic,
        entities,
        anims,
        voxel_anims,
        spotlights,
        particle_systems,
        terrain_objects,
        projectiles,
        waves,
        smudge_grid,
        stable_id,
    ) else {
        return true;
    };
    match kind {
        ObjectKind::Spotlight => spotlight_alive(spotlights, stable_id) == Some(false),
        ObjectKind::Smudge => smudge_grid
            .and_then(|grid| grid.object(stable_id))
            .is_some_and(|smudge| !smudge.object_alive()),
        ObjectKind::Entity => entities
            .get(stable_id)
            .is_some_and(|entity| !entity.lifecycle.object_alive),
        // Every ordinary Anim retirement Conceals before queueing. Owner
        // expiry425196 only sets19B and leaves Logic live until its own AI;
        // that byte is not ObjectUnInit5F6625's readiness state.
        ObjectKind::Anim => anims
            .get(stable_id)
            .is_some_and(|anim| !anim.in_logic_vector()),
        // SystemVT7EFB9C+44 -> IsReadyToDelete62FE60: done+F8 and
        // count+CC==0, independently of the ObjectAlive byte.
        ObjectKind::ParticleSystem => particle_systems
            .get(stable_id)
            .is_some_and(|system| system.done_spawning() && system.particles().is_empty()),
        // Particle+44 inherits Object5F6690: !ObjectAlive (+0x90). Only a
        // detached particle is queued; one still in its system is alive.
        ObjectKind::Particle => particle_systems
            .detached_particle(stable_id)
            .is_some_and(|(_, alive)| !alive),
        ObjectKind::Terrain => terrain_objects
            .objects()
            .get(&stable_id)
            .is_some_and(|terrain| !terrain.object_alive() && !terrain.in_logic_vector()),
        ObjectKind::Projectile => projectiles
            .get(stable_id)
            .is_some_and(|projectile| !projectile.in_logic_vector()),
        ObjectKind::Wave => waves
            .get(stable_id)
            .is_some_and(|wave| !wave.in_logic_vector()),
        // Voxel inherits Object IsReadyToDelete5F6690: !ObjectAlive.
        ObjectKind::VoxelAnim => voxel_anims
            .get(stable_id)
            .is_some_and(|piece| !piece.lifecycle().object_alive()),
    }
}

impl Simulation {
    /// TemporalClass::Update (0x0071A9AC..0x0071A9DC): true Building Cargo gets
    /// scalar destruction, not RecordKill/UnInit, while ScenarioInit is zero.
    pub(crate) fn scalar_delete_building_cargo(
        &mut self,
        building_id: u64,
        mut context: UninitContext<'_>,
        game_state: i32,
    ) {
        if object_placement_scope_active(self.object_placement_scope.depth()) {
            return;
        }
        // CargoClass::RemoveFirstPassenger (0x00473430) pops one head.
        // Its destructor's callbacks finish before71A9D6 rereads the head.
        while let Some(passenger) = pop_cargo_head(&mut self.substrate.entities, building_id) {
            if self.substrate.entities.contains(passenger) {
                self.finalize_and_remove_common(passenger, context.reborrow(), game_state);
            }
        }
    }

    /// Shared physical destructor owner for deferred retirement, direct Cargo
    /// scalar destruction and constructor-complete limbo disposal. This owner's
    /// loss is not booked here. Rules reach synchronous expiry receivers.
    pub(in crate::sim::world) fn finalize_and_remove_common(
        &mut self,
        stable_id: u64,
        mut context: UninitContext<'_>,
        game_state: i32,
    ) {
        let kind = classify_object(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.map.smudge_grid.as_ref(),
            stable_id,
        );
        if kind == Some(ObjectKind::Spotlight) {
            // The drain deletes a dead queued light (0x00725D7A):
            // BuildingLightClass::ScalarDeletingDestructor @ 0x004370C0.
            if let Some(parent) = spotlight_parent(&self.substrate.spotlights, stable_id) {
                self.notify_pointer_expired(stable_id, context);
                finish_spotlight_destruction(
                    &mut self.substrate,
                    &mut self.terrain_objects,
                    &mut self.projectiles,
                    &mut self.waves,
                    self.map.smudge_grid.as_ref(),
                    stable_id,
                    parent,
                );
            }
            return;
        }
        let (foot, infantry) =
            self.run_common_destructor_pre_tracking(stable_id, &mut context, game_state, kind);
        self.run_building_destructor_hooks(stable_id, &mut context, game_state);
        self.run_common_destructor_tracking_and_class_teardown(
            stable_id,
            &mut context,
            game_state,
            foot,
            infantry,
        );
        self.run_common_destructor_shared_teardown(stable_id, &mut context, kind);
        let removed = remove_finalized_object(
            &mut self.substrate,
            &mut self.production,
            &mut self.terrain_objects,
            &mut self.lifecycle_outputs,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.active_wave_links,
            &mut self.map.smudge_grid,
            &mut self.alpha_shapes,
            stable_id,
            &mut context,
            kind,
        );
        finish_common_object_removal(
            &mut self.lifecycle_test_events,
            &mut self.alpha_shapes,
            stable_id,
            &context,
            kind,
            removed,
        );
    }

    fn run_common_destructor_pre_tracking(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
        kind: Option<ObjectKind>,
    ) -> (bool, bool) {
        self.destroy_spotlight_for_parent(stable_id, context.reborrow());
        let (foot, infantry) = if kind == Some(ObjectKind::Entity) {
            let (foot, infantry, killed_passengers) = entity_destructor_pre_passengers(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.type_tech_levels,
                &self.production,
                &self.session,
                &self.debug_tools,
                &mut self.houses,
                &self.trigger_runtime,
                &self.ext_modules,
                stable_id,
                context.reborrow(),
                game_state,
            );
            if killed_passengers {
                self.apply_call_follow_ups(context.rules(), context.effects());
            }
            if foot && (game_state as u8) != 0 {
                entity_destructor_leave_team(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.session,
                    &self.object_placement_scope,
                    &mut self.team_script_vm,
                    &mut self.houses,
                    &mut self.trigger_runtime,
                    stable_id,
                    context.rules(),
                );
                self.apply_call_follow_ups(context.rules(), context.effects());
            }
            // Infantry destructor517E22 removes its slave node after Team leave
            // and before RemoveTracking517E2E, only under GameState's low byte.
            if infantry && (game_state as u8) != 0 {
                Self::remove_slave(&self.session, &mut self.substrate, stable_id);
            }
            (foot, infantry)
        } else {
            (false, false)
        };
        self.run_non_entity_destructor_expiry(stable_id, context, game_state, kind);
        (foot, infantry)
    }
}

fn entity_destructor_pre_passengers(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    stable_id: u64,
    mut context: UninitContext<'_>,
    game_state: i32,
) -> (bool, bool, bool) {
    let foot = entities
        .get(stable_id)
        .is_some_and(|entity| entity.category() != EntityCategory::Structure);
    let infantry = entities
        .get(stable_id)
        .is_some_and(|entity| entity.category() == EntityCategory::Infantry);
    // Unit7357D6..7357EF, Infantry517DDB..517DEB and Aircraft
    // 4140C3..4140DC ask the existing House CanBuild4F7870 before
    // Team/Slave/Tracking removal. AtLimit(-1) requests the child's
    // current owner's House+1FC tech-tree refresh. The direct scalar
    // paths can arrive without an earlier UnInit.
    let rules = context.rules();
    if (game_state as u8) != 0
        && let Some(owner) = entities.get(stable_id).and_then(|entity| {
            matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            )
            .then(|| entity_object_type(interner, entity, rules))
            .flatten()
            .filter(|object| {
                crate::sim::production::can_build(
                    entities,
                    interner,
                    type_tech_levels,
                    production,
                    session,
                    debug_tools,
                    houses,
                    triggers,
                    ext_modules,
                    rules,
                    entity.owner(),
                    object,
                    false,
                    false,
                ) == crate::sim::production::CanBuild::AtLimit
            })
            .map(|_| entity.owner())
        })
    {
        houses.request_house_tech_tree_recheck(owner);
    }
    // Constructor-complete Unit7357F6..735809, Infantry517DF2..517E05
    // and Aircraft4140EB..4140FE leave their Team before Remove_Tracking.
    // Their gate is the low byte of GameState[A8E9A0], independently of
    // ScenarioStarted[A8ED5C]. Foot4D3597..4D35C8 repeats the same shared
    // RemoveMember6EA870 when a class destructor retained the reference.
    // Source: original gamemd;
    // executed composed action7 cleanup: spatial_oracle/team_creation.
    // `AircraftClass::~AircraftClass @ 0x00414080` kills its passengers
    // with no attacker (`KillPassengers(NULL)`, `0x004140E3..0x004140E6`)
    // after the CanBuild test and before its Team leave. Ordinary UnInit
    // already emptied the cargo; a carrier destroyed without one has not.
    let killed_passengers = (game_state as u8) != 0
        && entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Aircraft);
    if killed_passengers {
        kill_passengers(call_follow_ups, stable_id, None, context.reborrow());
    }
    (foot, infantry, killed_passengers)
}

fn entity_destructor_leave_team(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    teams: &mut TeamScriptVm,
    houses: &mut Houses,
    triggers: &mut TriggerRuntime,
    stable_id: u64,
    rules: &RuleSet,
) {
    // Ares3.0's Unit7357F6/Infantry517DF2/Aircraft4140EB hooks
    // run after the existing GameState/type/build-limit gates and
    // before LeaveTeam/RemoveTracking. Every declared alternate
    // requests a pass, even while another copy remains tracked.
    if rules.ares()
        && let Some(owner) = entities.get(stable_id).and_then(|entity| {
            rules
                .is_ares_prerequisite_alternate(
                    entity.category().into(),
                    interner.resolve(entity.type_ref()),
                )
                .then_some(entity.owner())
        })
    {
        houses.request_house_tech_tree_recheck(owner);
    }
    leave_team(
        object_placement_scope.depth(),
        entities,
        call_follow_ups,
        session,
        teams,
        houses,
        triggers,
        stable_id,
        false,
    );
}

impl Simulation {
    fn run_non_entity_destructor_expiry(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
        kind: Option<ObjectKind>,
    ) {
        if kind == Some(ObjectKind::ParticleSystem) {
            // SystemDtor62E075/62E092 broadcasts control1 before its
            // delegated Limbo62E099 and before leaving object storage.
            // The ordinary done-empty AI already announced its earlier
            // live Limbo; both callbacks use the same retained-reference
            // owner instead of clearing only its producer after removal.
            self.notify_pointer_expired(stable_id, context.reborrow());
            conceal_particle_system(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.projectiles,
                &mut self.waves,
                self.map.smudge_grid.as_ref(),
                stable_id,
            );
        }
        if kind == Some(ObjectKind::Particle) {
            // ParticleDtor62D9A0: its already-limbo check does no work,
            // then62D9C8 announces again before ObjectDtor5F3B80 unregisters
            // and frees the body. No Particle-specific RNG/timer writes.
            self.notify_pointer_expired(stable_id, context.reborrow());
        }
        if kind == Some(ObjectKind::VoxelAnim) {
            // Voxel destructor749A11 announces expiry before its GameActive
            // Limbo749A86 and before ObjectDtor749B0C releases the body.
            self.notify_pointer_expired(stable_id, context.reborrow());
            if (game_state as u8) != 0 {
                self.object_conceal_with_context(stable_id, context.reborrow());
            }
        }
        if kind == Some(ObjectKind::Smudge) {
            // Scalar Smudge6B4FA0 sends its third removed=true expiry at
            //6B4FC6 before leaving Smudge/Object registries. Place's cells
            // survive this destructor and Building Mark(0).
            self.notify_pointer_expired(stable_id, context.reborrow());
        }
        if kind == Some(ObjectKind::Terrain) {
            // Terrain destructor71B7D6 repeats expiry before leaving its
            // registry. This is later than the live lethal/UnInit callbacks.
            self.notify_pointer_expired(stable_id, context.reborrow());
            // TerrainDtor71B7B0 at71B824..71B840 repeats Limbo while GameActive,
            // even for a never-placed or previously UnInit'd object. Its
            // suffix still queries/recalculates the retained cell; the
            // already-InLimbo prefix performs no unmark or extra expiry.
            if (game_state as u8) != 0
                && let Some(limbo) = begin_terrain_limbo(
                    &self.terrain_objects,
                    &mut self.substrate.raw_cell_occupation,
                    self.map.resolved_terrain.as_ref(),
                    stable_id,
                )
            {
                if limbo.was_live {
                    self.notify_pointer_expired(stable_id, context.reborrow());
                }
                finish_terrain_limbo(
                    self.playfield_bounds(),
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.session,
                    &self.object_placement_scope,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &self.object_custom_sounds,
                    &self.houses,
                    &mut self.map,
                    &mut self.dirty_cells,
                    &self.super_weapons,
                    stable_id,
                    limbo,
                    context.reborrow(),
                );
            }
        }
        if kind == Some(ObjectKind::Projectile) {
            // BulletDtor466581 announces expiry before clearing construction
            // fields or leaving its registry, including never-Fired bullets.
            self.notify_pointer_expired(stable_id, context.reborrow());
        }
    }

    fn run_building_destructor_hooks(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
    ) {
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        {
            // Building destructor43BD27 releases the construction SoundClass
            //(+6A0) before the delegated Techno destructor removes tracking.
            self.sound_events
                .emit(super::SimSoundEvent::ObjectSoundReleased { owner: stable_id });
            // The delegated Techno destructor also tears down the turret
            // rotation loop's `+0x488` handle; this object's own UnInit Limbo
            // released it already, and a structure that never limbos never
            // started a loop, so no second event is published here.
            // Building43BD67 broadcasts removed=true after sound release,
            // even when a limbo object never reached UnInit. The original
            // constructed-cancel controls execute this under Factory's
            // A8E7AC bracket; the ordinary late drain repeats it after UnInit.
            self.notify_pointer_expired(stable_id, context.reborrow());
            // Building43BD6C..43BD6E then Limbos the building, whatever
            // GameState holds. The repeat under it at 43BF3B takes the
            // in-limbo branch and only reruns the factory-queue update
            // (`0x00445E14` -> `0x00509140`), which the first call already
            // settled; it is not ported. After UnInit this call is itself
            // that repeat; a building destroyed while placed leaves its
            // cells here.
            let mut limbo = context.reborrow();
            limbo.limbo_game_active = game_state as u8 != 0;
            self.techno_limbo_with_context(stable_id, limbo);
            // Building43BDC5 -> ClearAnimSlot451E40(-2) synchronously deletes
            // ordinary21slots, then43BDE0 destroys the distinct eight fire
            // Anims, before Techno tracking removal43BF34. Whole original
            // UnInit/drain control: building_death_anims joined evidence,
            // gamemd.
            clear_all_building_anim_slots(
                &mut self.substrate,
                &mut self.terrain_objects,
                &mut self.fog,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                self.map.smudge_grid.as_ref(),
                &mut self.alpha_shapes,
                stable_id,
            );
            self.clear_building_damage_fire_slots(stable_id, context.rules());
            // Building43BE47..43BEF0 rechecks existing grants when one of its
            // actual457630/457690 providers departs. This is a destructor
            // hold/revoke callback, not an event-time grant pass.
            crate::sim::superweapon::recheck_owned_supers_on_building_destruction(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.houses,
                &self.super_weapons,
                context.rules(),
                stable_id,
                (game_state as u8) != 0,
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
            // Active-frame Building43BEF5..43BF11 compares Health+6C with
            // the retained AI sample+544 after its slot/fire destructors.
            // A mismatch dirties power only, without publishing a sample or
            // touching radar, before Remove_Tracking43BF34. Original joined
            // building_death_anims: normal fatal0/38 versus direct0/0.
            Self::invalidate_unsampled_building_power(
                &self.substrate,
                &self.houses,
                &mut self.power_states,
                stable_id,
                (game_state as u8) != 0,
            );
        }
    }

    fn run_common_destructor_tracking_and_class_teardown(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
        foot: bool,
        infantry: bool,
    ) {
        unregister_techno_tracking(&mut self.substrate, &mut self.houses, stable_id, game_state);
        // Infantry517E33..517E6C resets movement animation/water/prone/Doing,
        // then calls FootLimbo4DB260 even when already hidden in Cargo. The
        // canonical class+Foot owner preserves that repeated-Limbo suffix.
        // Aircraft414110..414112 calls FootLimbo4DB260 at the same point.
        if infantry_aircraft_destructor_limbo_due(
            &self.substrate.entities,
            stable_id,
            game_state,
            infantry,
        ) {
            self.techno_limbo_with_context(stable_id, context.reborrow());
        }
        Self::delete_building_factory_at_destruction(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.production,
            stable_id,
            game_state,
        );
        self.apply_call_follow_ups(context.rules(), context.effects());
        self.run_unit_destructor_class_teardown(stable_id, context, game_state);
        if foot {
            // Class scalar destructors dispatch removed=true independently of
            // the active-state gate, after class tracking/Limbo and before the
            // delegated Foot cached-cell/sound tail: Unit735892,
            // Infantry517E75 and Aircraft414125 -> original7258D0. This also
            // repairs observers of a rejected constructor that never UnInits.
            self.notify_pointer_expired(stable_id, context.reborrow());
        }
        finish_foot_destructor_expiry(&mut self.substrate.entities, stable_id, infantry);
    }
}

fn unregister_techno_tracking(
    substrate: &mut ObjectSubstrate,
    houses: &mut Houses,
    stable_id: u64,
    game_state: i32,
) {
    // The Techno destructors (`0x0041410B`, `0x0043BF34`, `0x00517E2E`,
    // `0x00735816`) call Remove_Tracking under GameState's low-byte gate.
    // The admitted entity store contains constructor-complete concrete
    // types; the native null-Type branch is outside that representation.
    if (game_state as u8) != 0 {
        HouseTracking::unregister_object(&mut *substrate, &mut *houses, stable_id);
    }
}

/// Whether the Infantry (Infantry517E33..517E6C) or Aircraft
/// (Aircraft414110..414112) destructor Limbos `stable_id` at this point: an
/// infantry (`infantry`) or aircraft object, under GameState's low byte. Its
/// caller makes that FootLimbo4DB260 ([`Simulation::techno_limbo_with_context`]).
#[must_use = "true owes techno_limbo_with_context"]
fn infantry_aircraft_destructor_limbo_due(
    entities: &EntityStore,
    stable_id: u64,
    game_state: i32,
    infantry: bool,
) -> bool {
    let aircraft = entities
        .get(stable_id)
        .is_some_and(|entity| entity.category() == EntityCategory::Aircraft);
    (infantry || aircraft) && (game_state as u8) != 0
}

impl Simulation {
    fn delete_building_factory_at_destruction(
        entities: &EntityStore,
        call_follow_ups: &mut CallFollowUps,
        production: &ProductionState,
        stable_id: u64,
        game_state: i32,
    ) {
        // Building43BF40..43BF51 scalar-deletes its Factory (`+0x524`) after
        // Remove_Tracking, outside the GameState gate. Limbo's Detach_All
        // abandoned it for a placed building; one already in limbo kept it.
        if entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        {
            crate::sim::production::delete_building_factory(
                call_follow_ups,
                production,
                stable_id,
                (game_state as u8) != 0,
            );
        }
    }

    fn run_unit_destructor_class_teardown(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        game_state: i32,
    ) {
        // Unit73581B..73584D follows its own RemoveTracking735816 with
        // CargoRemoveFirst473430 -> child's scalar+20, before Unit expiry
        //735892 and the delegated Foot destructor. A8E7AC!=0 skips this
        // loop: PlaceMembers65E5A4's final refusal still holds that scope,
        // whereas its initial NullCell65E12B disposal does not. Ordinary
        // UnInit already drained cargo; constructor-complete Full carriers
        // can reach this scalar owner directly. Do not book a kill/UnInit or
        // use FootRemoveFirst4DE710's gunner reset on this raw Cargo pop.
        // Source: Steam gamemd, Unit destructor735780 body.
        if (game_state as u8) != 0
            && !object_placement_scope_active(self.object_placement_scope.depth())
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit)
        {
            while let Some(passenger) = pop_cargo_head(&mut self.substrate.entities, stable_id) {
                if self.substrate.entities.contains(passenger) {
                    self.finalize_and_remove_common(passenger, context.reborrow(), game_state);
                }
            }
        }
        // Unit73584D..73584F then calls FootLimbo4DB260, inside the GameState
        // gate and whatever A8E7AC holds. Residual: the flag it carries
        // (`+0x6CC`, 735858..735884) is not modeled, so no drop follows.
        if (game_state as u8) != 0
            && self
                .substrate
                .entities
                .get(stable_id)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit)
        {
            self.techno_limbo_with_context(stable_id, context.reborrow());
        }
    }
}

/// The class destructors' tail after a Foot's expiry announcement, which the
/// caller makes first ([`Simulation::notify_pointer_expired`]): an infantry
/// object (`infantry`) stops being Alive.
fn finish_foot_destructor_expiry(entities: &mut EntityStore, stable_id: u64, infantry: bool) {
    // Infantry517E75 announces expiry while still Alive;517F83 clears it
    // only afterward, before delegated Foot517F89. HP/kill state survive.
    if infantry && let Some(entity) = entities.get_mut(stable_id) {
        entity.lifecycle.object_alive = false;
    }
}

impl Simulation {
    fn run_common_destructor_shared_teardown(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        kind: Option<ObjectKind>,
    ) {
        release_common_destructor_runtime_state(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.team_script_vm,
            &mut self.houses,
            &mut self.expiry_listeners,
            &mut self.map,
            &mut self.bombs,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            stable_id,
            context,
        );
        if kind == Some(ObjectKind::Entity) {
            self.release_entity_destructor_assets(stable_id, context);
        }
        release_object_registrations(
            &mut self.substrate,
            &mut self.terrain_objects,
            &mut self.fog,
            &mut self.lighting_sources,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.object_custom_sounds,
            &mut self.expiry_listeners,
            self.map.smudge_grid.as_ref(),
            &mut self.ares_tunnels,
            &mut self.alpha_shapes,
            &mut self.trigger_runtime,
            &mut self.ext_modules,
            stable_id,
            context,
            kind,
        );
    }
}

fn release_common_destructor_runtime_state(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    teams: &mut TeamScriptVm,
    houses: &mut Houses,
    expiry_listeners: &mut ExpiryListeners,
    map: &mut WorldMap,
    bombs: &mut BombList,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    stable_id: u64,
    context: &mut UninitContext<'_>,
) {
    // The ObjectClass destructor's defensive Defuse (`0x005F3BA6`).
    Simulation::bomb_defuse(&mut *substrate, &mut *bombs, &mut *sounds, stable_id);
    teams.object_deleted(stable_id);
    Simulation::release_house_base_tracking(&*substrate, &mut *houses, stable_id);
    // Selected original Foot destructor4D3632..4D366E clears only its
    // cached+564 Cell if+E0 still holds this Foot. UnInit/Limbo retain it;
    // the block sends no notification and leaves the obsolete+564 intact.
    substrate.clear_foot_air_slot_at_destruction(stable_id);
    // Foot destructor4D3677 Release406060 follows class Remove_Tracking
    // and Foot's cached-cell cleanup. All Foot classes share it, including
    // constructor-complete limbo disposal. No caller-local hard stop.
    if substrate
        .entities
        .get(stable_id)
        .is_some_and(|entity| entity.category() != EntityCategory::Structure)
    {
        sounds.emit(super::SimSoundEvent::ObjectSoundReleased { owner: stable_id });
    }
    // Foot's Parasite destructor6293E0 destroys its held Anim and clears
    // progress; it neither invents a release nor rewrites the host's HP.
    reset_parasite_grapple(
        object_placement_scope_depth,
        &mut *substrate,
        &mut *interner,
        building_upgrade_art_names,
        &mut *terrain_objects,
        ore_growth_config,
        &mut *ore_growth_state,
        session,
        &mut *rng,
        &mut *native_unique_ids_slot,
        &mut *fog,
        &mut *lifecycle_test_events,
        &mut *sounds,
        &mut *projectiles,
        &mut *waves,
        &mut *expiry_listeners,
        &mut map.resolved_terrain,
        &map.shared_cell_dummy,
        &mut map.overlay_grid,
        &mut map.smudge_grid,
        &mut *dirty_cells,
        power_states,
        &mut *alpha_shapes,
        stable_id,
        context.rules(),
    );
    // The Building destructor's Release406060 on its +0x6B4 working-sound
    // handle (43BD1A), the same most-derived destructor slot.
    Simulation::release_building_working_sound(
        &*interner,
        &*substrate,
        &mut *sounds,
        stable_id,
        context.rules(),
    );
    if context.rules.ares() {
        destroy_ares_attach_effects(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            building_upgrade_art_names,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *fog,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *expiry_listeners,
            &mut map.resolved_terrain,
            &map.shared_cell_dummy,
            &mut map.overlay_grid,
            &mut map.smudge_grid,
            &mut *dirty_cells,
            power_states,
            &mut *alpha_shapes,
            stable_id,
            context.rules(),
        );
    }
}

impl Simulation {
    fn release_entity_destructor_assets(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
    ) {
        // Techno destructor6F452C destroys its planning token after the Foot
        // tail, then6F4571 frees any slave manager without a GameState gate.
        // Direct scalar entry has no earlier UnInit to supply either phase.
        destroy_planning_token(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.planning,
            stable_id,
        );
        self.free_slaves(
            stable_id,
            None,
            None,
            context.rules(),
            context.registry(),
            context.effects(),
        );
        // Foot4D3701 delegates to Techno6F4500 only after its own sound
        // tail. Techno6F4607 destroys the distinct voice handle via405C00,
        // before its attached/deploy Anims6F468B. Keep the disposal marker in
        // the same stream as AI visits and those Anim sound callbacks.
        self.sound_events
            .emit(super::SimSoundEvent::UnitVoiceDestroyed { owner: stable_id });
        // Techno destructor6F4667..6F4679 UnInits its Behind Anim, then
        //6F467F..6F4691 its retained deploy Anim. Pointer-expiry may already
        // have cleared either through the Anim owner.
        if let Some(anim) = self
            .substrate
            .entities
            .get_mut(stable_id)
            .and_then(|entity| entity.take_behind_anim())
        {
            self.destroy_anim_with_context(anim, context.rules());
        }
        if let Some(anim) = self
            .substrate
            .entities
            .get_mut(stable_id)
            .and_then(|entity| entity.take_deploy_anim())
        {
            self.destroy_anim_with_context(anim, context.rules());
        }
    }
}

fn release_object_registrations(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    fog: &mut FogState,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    object_custom_sounds: &mut std::collections::BTreeMap<u64, SoundReference>,
    expiry_listeners: &mut ExpiryListeners,
    smudge_grid: Option<&SmudgeGrid>,
    ares_tunnels: &mut AresTunnels,
    alpha_shapes: &mut AlphaShapes,
    triggers: &mut TriggerRuntime,
    ext_modules: &mut ExtModules,
    stable_id: u64,
    context: &mut UninitContext<'_>,
    kind: Option<ObjectKind>,
) {
    lighting_sources.destroy_building_light(stable_id);
    if kind == Some(ObjectKind::Anim) {
        notify_anim_pointer_expired(
            &mut *substrate,
            &mut *projectiles,
            &mut *expiry_listeners,
            &mut *alpha_shapes,
            stable_id,
        );
        substrate.clear_damage_fire_anim_reference(stable_id);
        substrate.release_last_anim_owner_flag(stable_id);
        substrate.release_anim_owner_reference(stable_id);
        substrate.clear_building_anim_reference(stable_id);
        conceal_anim(
            &mut *substrate,
            &mut *terrain_objects,
            &mut *projectiles,
            &mut *waves,
            smudge_grid,
            stable_id,
        );
    }
    // The native Object field+34 disappears with storage. This is not
    // SetTag(nullptr): the shared Tag owner preserves its native counter.
    triggers.finalize_object_trigger_tag_attachment(stable_id);
    // Wasm module modifiers and object variables go with the object.
    forget_ext_module_object(&mut *ext_modules, stable_id);
    // Display registration never outlives the object. Fly's phase tail
    // (4CD4DE) resubmits even an owner concealed earlier in the frame.
    substrate.display.remove(stable_id);
    fog.forget_sight_source(stable_id);
    // FoggedObject4D0EF0 has no source-object pointer: its image survives
    // this destruction until CellClass::CleanFog486BF0 reveals it.
    fog.forget_fogged_live_object(stable_id);
    drop_object_custom_sound(&mut *object_custom_sounds, stable_id);
    // Ares TunnelData::InvalidatePointer (100091E0): a Foot leaving play
    // inside a tunnel drops out of its network.
    if context.rules.ares() && kind == Some(ObjectKind::Entity) {
        ares_tunnels.forget(stable_id);
    }
    // `ObjectClass::~ObjectClass @ 0x005F3B80` ends by testing the Logic
    // membership byte (`+0x98`, `0x005F3D65`) and calling
    // `LogicClass::UnregisterObject` (`0x005F3D75`). Limbo has usually
    // cleared it; a rider killed inside an open-topped transport was
    // already in limbo, so Limbo returned at its entry guard
    // (`0x005F4D45`) and this is the only removal.
    unregister_logic_object(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *projectiles,
        &mut *waves,
        smudge_grid,
        stable_id,
    );
}

fn remove_finalized_object(
    substrate: &mut ObjectSubstrate,
    production: &mut ProductionState,
    terrain_objects: &mut TerrainObjectStore,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    active_wave_links: &mut ActiveWaveLinks,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    stable_id: u64,
    context: &mut UninitContext<'_>,
    kind: Option<ObjectKind>,
) -> bool {
    match kind {
        Some(ObjectKind::Entity) => {
            substrate.remove_capture_manager(stable_id);
            substrate.remove_spawn_manager(stable_id);
            substrate.remove_slave_manager(stable_id);
            substrate.remove_cloak(stable_id);
            substrate.remove_miner(stable_id);
            let entity = substrate.entities.remove(stable_id);
            if entity
                .as_ref()
                .is_some_and(|entity| entity.category() == EntityCategory::Structure)
            {
                // Techno+3D3 (ctor6F2F4F) dies with the Building's storage. Limbo retains it;
                // physical disposal removes this identity without electing a
                // replacement or altering the House's Factory queue slots.
                production.clear_primary_factory(stable_id);
            }
            entity.is_some()
        }
        Some(ObjectKind::Anim) => substrate.anims.remove(stable_id).is_some(),
        Some(ObjectKind::ParticleSystem) => {
            let system = substrate.particle_systems.finalize_remove(stable_id);
            if let Some(system) = system.as_ref() {
                // SystemDtor62E0AE..62E15D disposes retained children before its
                // vector is freed. Ordinary AI retirement has no children left;
                // direct disposal must still remove each individual AIR entry.
                for particle in system.particles() {
                    let id = particle.stable_id();
                    substrate.conceal_particle(id);
                    // ParticleDtor62D9C8 announces the expiry: a glow
                    // waits for PurgeDisabled, or under Ares goes now.
                    alpha_shapes.pointer_expired(id);
                    delete_alpha_shape(&mut *alpha_shapes, id, context.rules());
                }
            }
            system.is_some()
        }
        Some(ObjectKind::Particle) => substrate
            .particle_systems
            .finalize_particle(stable_id)
            .is_some(),
        Some(ObjectKind::Terrain) => terrain_objects.remove(stable_id).is_some(),
        Some(ObjectKind::Projectile) => {
            let removed = projectiles.remove(stable_id).is_some();
            if removed {
                lifecycle_outputs.emit(LifecycleOutput::LineTrailDetached { stable_id });
            }
            removed
        }
        Some(ObjectKind::Wave) => {
            let wave = waves.remove(stable_id);
            if let Some(wave) = wave.as_ref()
                && let Some(owner_id) = wave.owner_id()
            {
                active_wave_links.unlink(owner_id, stable_id);
            }
            wave.is_some()
        }
        Some(ObjectKind::Smudge) => smudge_grid_slot
            .as_mut()
            .and_then(|grid| grid.finalize_remove(stable_id))
            .is_some(),
        Some(ObjectKind::VoxelAnim) => substrate.voxel_anims.remove(stable_id).is_some(),
        // A spotlight returned above.
        Some(ObjectKind::Spotlight) => false,
        // A stale deferred-delete ticket: a direct destructor already
        // removed its object (`discard_constructed_limbo` keeps a queued
        // constructor-owned child's ticket).
        None => false,
    }
}

fn finish_common_object_removal(
    lifecycle_test_events: &mut LifecycleTestEvents,
    alpha_shapes: &mut AlphaShapes,
    stable_id: u64,
    context: &UninitContext<'_>,
    kind: Option<ObjectKind>,
    removed: bool,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    // Ares `ObjectClass_DTOR` (hook `0x005F3D65`, `Ares.dll 100476E0`).
    if removed {
        delete_alpha_shape(&mut *alpha_shapes, stable_id, context.rules());
    }
    debug_assert!(
        removed || kind.is_none(),
        "{kind:?} {stable_id} left no store at its destructor"
    );
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        &mut *lifecycle_test_events,
        LifecycleTestEvent::FinalizedCommon { stable_id },
    );
}

impl Simulation {
    /// Read-only membership in the single deferred object-finalization queue.
    pub fn object_is_pending_delete(&self, stable_id: u64) -> bool {
        object_is_pending_delete(&self.substrate.pending_delete, stable_id)
    }
}

/// Read-only membership in the single deferred object-finalization queue.
pub fn object_is_pending_delete(pending_delete: &DeferredDeleteQueue, stable_id: u64) -> bool {
    pending_delete.contains_object(&stable_id)
}

impl Simulation {
    /// The pending-delete drain of test fixtures, on the rules an empty INI
    /// reads to (see [`Self::process_pending_delete_with`]).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn process_pending_delete(&mut self) {
        self.process_pending_delete_with(
            crate::rules::ruleset::RuleSet::empty_for_test(),
            &mut FrameEffects::default(),
            1,
            self.session.started(),
        );
    }

    /// Native-shaped pending-delete drain: preserve alive entries, collapse all
    /// duplicate ready IDs, and finalize each selected object exactly once.
    /// The frame's rules reach the destructors' slave release.
    ///
    /// gamemd-derived: active YR `DrainDeferredFinalizationQueue @ 0x00725C70`
    /// is reached from `Main_Tick` at `0x0055DE9F` after the frame commit; it
    /// preserves non-ready entries, collapses selected duplicates, and finalizes
    /// each selected ready object once.
    pub fn process_pending_delete_with(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_state: i32,
        started: bool,
    ) {
        let next = self.drain_pending_delete_from(rules, effects, game_state, started, None);
        debug_assert!(next.is_none(), "a movie hold belongs to the running frame");
    }

    /// A destructor can raise a movie trigger. Its ticket was removed before
    /// the call, so the frame returns to the same live list index afterwards.
    pub(in crate::sim::world) fn drain_pending_delete_from(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_state: i32,
        started: bool,
        resume: Option<usize>,
    ) -> Option<usize> {
        #[cfg(any(test, feature = "test-support"))]
        if resume.is_none() {
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::PendingDeleteDrainStarted,
            );
        }
        let mut index = resume.unwrap_or(0);
        while let Some(ticket) = self.substrate.pending_delete.ticket(index) {
            if !pending_ticket_is_ready(
                &self.substrate.logic,
                &self.substrate.entities,
                &self.substrate.anims,
                &self.substrate.voxel_anims,
                &self.substrate.spotlights,
                &self.substrate.particle_systems,
                &self.terrain_objects,
                &self.load_objects,
                &self.projectiles,
                &self.waves,
                self.map.smudge_grid.as_ref(),
                ticket,
            ) {
                index += 1;
                continue;
            }
            //725C9A..725CE1 removes every selected duplicate BEFORE virtual
            // destruction, then reexamines the same live logical index.
            self.substrate.pending_delete.remove(ticket);
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut self.lifecycle_test_events,
                LifecycleTestEvent::DeferredDeleteSelected { ticket },
            );
            self.dispatch_pending_delete(ticket, rules, effects, game_state, started);
            if self.trigger_movie_waiting() {
                return Some(index);
            }
        }
        finish_pending_delete_drain(
            &mut self.substrate.anims,
            &mut self.substrate.pending_delete,
            &mut self.alpha_shapes,
        );
        None
    }
}

fn pending_ticket_is_ready(
    logic: &LogicVector,
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &crate::sim::world::SpotlightStore,
    particle_systems: &ParticleSystemStore,
    terrain_objects: &TerrainObjectStore,
    load_objects: &LoadObjectLifecycle,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    smudge_grid: Option<&SmudgeGrid>,
    ticket: DeferredDeleteTicket,
) -> bool {
    match ticket {
        DeferredDeleteTicket::Object(id) => pending_object_is_ready(
            logic,
            entities,
            anims,
            voxel_anims,
            spotlights,
            particle_systems,
            terrain_objects,
            projectiles,
            waves,
            smudge_grid,
            id,
        ),
        DeferredDeleteTicket::Overlay(id) => load_objects.queued_overlay_is_ready(id),
        // Abstract410440's +44 returns true for both live families.
        DeferredDeleteTicket::Tag(_)
        | DeferredDeleteTicket::Trigger(_)
        | DeferredDeleteTicket::DiskLaser(_) => true,
    }
}

impl Simulation {
    fn dispatch_pending_delete(
        &mut self,
        ticket: DeferredDeleteTicket,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
        game_state: i32,
        started: bool,
    ) {
        match ticket {
            DeferredDeleteTicket::Object(id) => {
                self.finalize_and_remove_common(
                    id,
                    UninitContext::new(rules).with_effects(effects),
                    game_state,
                );
            }
            DeferredDeleteTicket::Overlay(id) => self.load_objects.destroy_queued_overlay(id),
            DeferredDeleteTicket::Tag(id) => delete_live_tag(
                &mut self.substrate.pending_delete,
                &self.interner,
                &mut self.houses,
                &mut self.trigger_runtime,
                self.session.binary_frame(),
                id,
                rules,
                game_state,
                started,
            ),
            DeferredDeleteTicket::Trigger(id) => self.trigger_runtime.delete_live_trigger(id),
            DeferredDeleteTicket::DiskLaser(id) => destroy_disk_laser(&mut self.disk_lasers, id),
        }
    }
}

fn finish_pending_delete_drain(
    anims: &mut AnimStore,
    pending_delete: &mut DeferredDeleteQueue,
    alpha_shapes: &mut AlphaShapes,
) {
    pending_delete.finish_drain();
    for anim in anims.drain_local_deletes() {
        delete_anim_alpha_shape(&mut *alpha_shapes, anim);
    }
}

impl Simulation {
    /// Test compatibility only.  Production has one ordinary tail drain.
    #[cfg(any(test, feature = "test-support"))]
    pub fn flush_pending_delete(&mut self) {
        self.process_pending_delete();
    }
}
