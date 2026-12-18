//! Logical UnInit phase: ObjectClass::UnInit represented ordering,
//! particle-system retirement and the transition to pending delete.
//!
//! The remaining death phases live in child modules: `destructor` owns the
//! physical finalize/remove phase and `pending_delete` owns the deferred queue
//! and its frame-tail drain. Object-pass work here keeps taking the owners it
//! uses instead of handing the whole world to destructors.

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
use crate::sim::house_tracking::{phobos_tracking_begin_uninit, phobos_tracking_end_uninit};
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
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::delete_live_tag;
use crate::sim::vision::FogState;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::DeferredDeleteQueue;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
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
use crate::sim::world::lifecycle::logic_objects::conceal_anim;
use crate::sim::world::lifecycle::logic_objects::finish_terrain_limbo;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::lifecycle::pointer_expiry::notify_anim_pointer_expired;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test;
use crate::sim::world::object_sound::drop_object_custom_sound;
use crate::sim::world::planning::destroy_planning_token;
use crate::sim::world::spotlight::finish_spotlight_destruction;
use crate::sim::world::spotlight::finish_spotlight_retirement;
use crate::sim::world::spotlight::spotlight_parent;
use crate::sim::world::world_spawn::entity_object_type;

impl Simulation {
    /// ObjectClass::UnInit represented ordering on the rules an empty INI
    /// reads to.  Physical removal is deferred.
    #[cfg(any(test, feature = "test-support"))]
    pub fn uninit(&mut self, stable_id: u64) {
        self.uninit_with_context(stable_id, UninitContext::default());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn uninit_with_rules(&mut self, stable_id: u64, rules: &RuleSet) {
        self.uninit_with_context(stable_id, UninitContext::new(rules));
    }

    pub fn uninit_with_context(&mut self, stable_id: u64, mut context: UninitContext<'_>) {
        let class = self
            .substrate
            .object_stores(
                &self.terrain_objects,
                &self.projectiles,
                &self.waves,
                self.map.smudge_grid.as_ref(),
            )
            .kind_of(stable_id);
        if class == Some(ObjectKind::Terrain) {
            self.retire_non_entity_object(stable_id, context);
            return;
        }
        let Some(kind) = uninit_kind(&self.substrate.particle_systems, class, stable_id) else {
            return;
        };
        if kind == ObjectKind::Entity {
            self.run_entity_uninit_pre_hook(stable_id, &mut context);
        }
        // ObjectClass::UnInit's first statement (`0x005F65F3`) defuses a
        // carried bomb silently: sold, crushed, erased.
        Self::bomb_defuse(&mut self.bombs, &mut self.sound_events, stable_id);
        self.notify_pointer_expired(stable_id, context.reborrow());
        self.finish_uninit_kind(stable_id, kind, context);
        pending_delete::queue_uninit_delete(
            &mut self.substrate.phobos_limbo_control,
            &mut self.substrate.pending_delete,
            &mut self.lifecycle_test_events,
            stable_id,
            kind,
        );
    }
}

/// Choose the teardown for the resolved owner and its current lifecycle.
fn uninit_kind(
    particle_systems: &ParticleSystemStore,
    class: Option<ObjectKind>,
    stable_id: u64,
) -> Option<ObjectKind> {
    match class {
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
                .is_some_and(|entity| entity.lift().target().is_some())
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
            let placement_scope_depth = self.object_placement_scope_depth();
            crate::sim::teams::leave_team(
                placement_scope_depth,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut *self.team_script_vm,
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
        phobos_tracking_begin_uninit(
            &self.substrate.entities,
            &mut self.substrate.phobos_limbo_control,
            &mut self.houses,
            stable_id,
        );
        // `TechnoExt::~TechnoExt` removes the object from
        // `ScenarioExt::AutoDeathObjects`; a later stable id must not revive it.
        self.auto_death_objects.remove(stable_id);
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
                .status(stable_id)
                .map(|status| (status.is_object_alive(), status.cell_marked()))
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
                finish_spotlight_retirement(&mut self.substrate, stable_id);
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
                self.substrate.voxel_anims.clear_object_alive(stable_id);
            }
            ObjectKind::Entity => {
                let _ = self.techno_limbo_with_context(stable_id, context);
                self.substrate.entities.begin_uninit(stable_id);
            }
            ObjectKind::Anim
            | ObjectKind::ParticleSystem
            | ObjectKind::Terrain
            | ObjectKind::Projectile
            | ObjectKind::Wave => unreachable!("{kind:?} {stable_id} never reaches UnInit"),
        }
    }
}

mod destructor;
mod pending_delete;

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn despawn_entity_for_test(&mut self, stable_id: u64) {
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
                &mut self.lifecycle_test_events,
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
    lifecycle_test_events: &mut LifecycleTestEvents,
    stable_id: u64,
    expired: bool,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    if expired {
        substrate.withdraw_non_actor(stable_id);
    }
    substrate.particle_systems.enter_limbo(stable_id);
    substrate.pending_delete.queue_object(stable_id);
    #[cfg(any(test, feature = "test-support"))]
    trace_lifecycle_for_test(
        lifecycle_test_events,
        LifecycleTestEvent::PendingDeleteQueued { stable_id },
    );
}
