//! Owner-only order-contract hosts for the physical destructor.
//!
//! Each struct borrows exactly the subsystem owners its phase operates on;
//! the teardown operations remain on those owners (or their owner modules).
//! `Simulation::finalize_and_remove_common` only constructs these phases in
//! their native order. Keeping the order in one named phase type prevents a
//! future edit from silently moving, dropping, or duplicating one subsystem's
//! cleanup while preserving the exact per-phase call sequence.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundReference;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::bomb::BombList;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::ext_modules::ExtModules;
use crate::sim::ext_modules::forget_ext_module_object;
use crate::sim::game_entity::destroy_ares_attach_effects;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::wave::{ActiveWaveLinks, WaveStore};
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectKind;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::UninitContext;
use crate::sim::world::WorldMap;
use crate::sim::world::alpha_shape::delete_alpha_shape;
use crate::sim::world::building_working_sound::release_building_working_sound;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::logic_objects::conceal_anim;
use crate::sim::world::lifecycle::pointer_expiry::notify_anim_pointer_expired;
use crate::sim::world::object_sound::drop_object_custom_sound;

/// `FootClass::UnInit` Team leave (`0x004DE604`): leave the object's Team
/// before the represented pre-hook, with no class-destructor Ares recheck.
pub(super) struct UninitTeamLeavePhase<'a> {
    pub(super) object_placement_scope_depth: u32,
    pub(super) entities: &'a mut crate::sim::entity_store::EntityStore,
    pub(super) call_follow_ups: &'a mut crate::sim::world::CallFollowUps,
    pub(super) session: &'a ScenarioSession,
    pub(super) teams: &'a mut dyn TeamRoster,
    pub(super) houses: &'a Houses,
    pub(super) triggers: &'a mut TriggerRuntime,
}

impl UninitTeamLeavePhase<'_> {
    pub(super) fn run(&mut self, stable_id: u64) {
        crate::sim::teams::leave_team(
            self.object_placement_scope_depth,
            self.entities,
            self.call_follow_ups,
            self.session,
            &mut *self.teams,
            self.houses,
            self.triggers,
            stable_id,
            false,
        );
    }
}

/// ObjectClass/Foot destructor runtime handles before the Foot feature
/// destructors: defensive Defuse (`0x005F3BA6`), Team delete, House base
/// tracking release, the cached Foot cell clear (`4D3632..4D366E`) and the
/// Foot `Release406060` sound (`4D3677`, after class Remove_Tracking).
pub(super) struct DestructorRuntimeHandlesPhase<'a> {
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) bombs: &'a mut BombList,
    pub(super) sounds: &'a mut FrameChannel<SimSoundEvent>,
    pub(super) teams: &'a mut dyn TeamRoster,
    pub(super) houses: &'a mut Houses,
}

impl DestructorRuntimeHandlesPhase<'_> {
    pub(super) fn run(&mut self, stable_id: u64) {
        // The ObjectClass destructor's defensive Defuse (`0x005F3BA6`).
        self.bombs.defuse(self.sounds, stable_id);
        self.teams.object_deleted(stable_id);
        self.houses
            .release_base_tracking_for_destructor(&*self.substrate, stable_id);
        // Selected original Foot destructor4D3632..4D366E clears only its
        // cached+564 Cell if+E0 still holds this Foot. UnInit/Limbo retain it;
        // the block sends no notification and leaves the obsolete+564 intact.
        self.substrate.clear_foot_air_slot_at_destruction(stable_id);
        // Foot destructor4D3677 Release406060 follows class Remove_Tracking
        // and Foot's cached-cell cleanup. All Foot classes share it, including
        // constructor-complete limbo disposal. No caller-local hard stop.
        if self
            .substrate
            .entities
            .get(stable_id)
            .is_some_and(|entity| entity.category() != EntityCategory::Structure)
        {
            self.sounds
                .emit(SimSoundEvent::ObjectSoundReleased { owner: stable_id });
        }
    }
}

/// Foot feature destructors that destroy owned anims through the Anim owner:
/// the Parasite destructor (`6293E0`), the Building `+0x6B4` working-sound
/// Release (`43BD1A`), and Ares' attach-effect destruction
/// (`TechnoDTOR6F4500 -> 10046FA0 -> 10042C30`), in that exact order.
pub(super) struct DestructorFootFeaturesPhase<'a> {
    pub(super) object_placement_scope_depth: u32,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a mut StringInterner,
    pub(super) building_upgrade_art_names: &'a BuildingUpgradeArtNames,
    pub(super) terrain_objects: &'a mut TerrainObjectStore,
    pub(super) ore_growth_config: &'a OreGrowthConfig,
    pub(super) ore_growth_state: &'a mut OreGrowthState,
    pub(super) session: &'a ScenarioSession,
    pub(super) rng: &'a mut SimRng,
    pub(super) native_unique_ids_slot: &'a mut Option<NativeUniqueIdCursor>,
    pub(super) fog: &'a mut FogState,
    pub(super) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(super) sounds: &'a mut FrameChannel<SimSoundEvent>,
    pub(super) projectiles: &'a mut ProjectileStore,
    pub(super) waves: &'a mut WaveStore,
    pub(super) expiry_listeners: &'a mut ExpiryListeners,
    pub(super) map: &'a mut WorldMap,
    pub(super) dirty_cells: &'a mut DirtyCells,
    pub(super) power_states: &'a PowerStates,
    pub(super) alpha_shapes: &'a mut AlphaShapes,
}

impl DestructorFootFeaturesPhase<'_> {
    pub(super) fn run(&mut self, stable_id: u64, context: &UninitContext<'_>) {
        let rules = context.rules();
        // Foot's Parasite destructor6293E0 destroys its held Anim and clears
        // progress; it neither invents a release nor rewrites the host's HP.
        crate::sim::combat::parasite::reset_parasite_grapple(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            self.building_upgrade_art_names,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.fog,
            &mut *self.lifecycle_test_events,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.waves,
            &mut *self.expiry_listeners,
            &mut self.map.resolved_terrain,
            &self.map.shared_cell_dummy,
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut *self.dirty_cells,
            self.power_states,
            &mut *self.alpha_shapes,
            stable_id,
            rules,
        );
        // The Building destructor's Release406060 on its +0x6B4 working-sound
        // handle (43BD1A), the same most-derived destructor slot.
        release_building_working_sound(
            &*self.interner,
            &*self.substrate,
            &mut *self.sounds,
            stable_id,
            rules,
        );
        if rules.ares() {
            destroy_ares_attach_effects(
                self.object_placement_scope_depth,
                &mut *self.substrate,
                &mut *self.interner,
                self.building_upgrade_art_names,
                &mut *self.terrain_objects,
                self.ore_growth_config,
                &mut *self.ore_growth_state,
                self.session,
                &mut *self.rng,
                &mut *self.native_unique_ids_slot,
                &mut *self.fog,
                &mut *self.lifecycle_test_events,
                &mut *self.sounds,
                &mut *self.projectiles,
                &mut *self.waves,
                &mut *self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut *self.dirty_cells,
                self.power_states,
                &mut *self.alpha_shapes,
                stable_id,
                rules,
            );
        }
    }
}

/// Cross-owner registration teardown after the runtime/asset release phases:
/// light, Anim pointer/reference refs, Trigger Tag, extension object, display,
/// fog, custom sound, Ares tunnel and LogicVector membership, in that order.
pub(super) struct ObjectRegistrationsPhase<'a> {
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) terrain_objects: &'a mut TerrainObjectStore,
    pub(super) fog: &'a mut FogState,
    pub(super) lighting_sources: &'a mut LightingSources,
    pub(super) projectiles: &'a mut ProjectileStore,
    pub(super) object_custom_sounds: &'a mut std::collections::BTreeMap<u64, SoundReference>,
    pub(super) expiry_listeners: &'a mut ExpiryListeners,
    pub(super) ares_tunnels: &'a mut AresTunnels,
    pub(super) alpha_shapes: &'a mut AlphaShapes,
    pub(super) triggers: &'a mut TriggerRuntime,
    pub(super) ext_modules: &'a mut ExtModules,
}

impl ObjectRegistrationsPhase<'_> {
    pub(super) fn run(
        &mut self,
        stable_id: u64,
        context: &UninitContext<'_>,
        kind: Option<ObjectKind>,
    ) {
        self.lighting_sources.destroy_building_light(stable_id);
        if kind == Some(ObjectKind::Anim) {
            notify_anim_pointer_expired(
                &mut *self.substrate,
                &mut *self.projectiles,
                &mut *self.expiry_listeners,
                &mut *self.alpha_shapes,
                stable_id,
            );
            self.substrate.clear_damage_fire_anim_reference(stable_id);
            self.substrate.release_last_anim_owner_flag(stable_id);
            self.substrate.release_anim_owner_reference(stable_id);
            self.substrate.clear_building_anim_reference(stable_id);
            conceal_anim(self.substrate, self.terrain_objects, stable_id);
        }
        // The native Object field+34 disappears with storage. This is not
        // SetTag(nullptr): the shared Tag owner preserves its native counter.
        self.triggers
            .finalize_object_trigger_tag_attachment(stable_id);
        // Wasm module modifiers and object variables go with the object.
        forget_ext_module_object(&mut *self.ext_modules, stable_id);
        // Display registration never outlives the object. Fly's phase tail
        // (4CD4DE) resubmits even an owner concealed earlier in the frame.
        self.substrate.display.remove(stable_id);
        self.fog.forget_sight_source(stable_id);
        // FoggedObject4D0EF0 has no source-object pointer: its image survives
        // this destruction until CellClass::CleanFog486BF0 reveals it.
        self.fog.forget_fogged_live_object(stable_id);
        drop_object_custom_sound(&mut *self.object_custom_sounds, stable_id);
        // Ares TunnelData::InvalidatePointer (100091E0): a Foot leaving play
        // inside a tunnel drops out of its network.
        if context.rules().ares() && kind == Some(ObjectKind::Entity) {
            self.ares_tunnels.forget(stable_id);
        }
        // `ObjectClass::~ObjectClass @ 0x005F3B80` ends by testing the Logic
        // membership byte (`+0x98`, `0x005F3D65`) and calling
        // `LogicClass::UnregisterObject` (`0x005F3D75`). Limbo has usually
        // cleared it; a rider killed inside an open-topped transport was
        // already in limbo, so Limbo returned at its entry guard
        // (`0x005F4D45`) and this is the only removal.
        self.substrate.logic.remove_first(stable_id);
    }
}

/// Per-store physical removal after the shared teardown; returns whether the
/// object left a store (the `ObjectClass_DTOR` alpha-shape gate).
pub(super) struct ObjectRemovalPhase<'a> {
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) production: &'a mut ProductionState,
    pub(super) terrain_objects: &'a mut TerrainObjectStore,
    pub(super) lifecycle_outputs: &'a mut FrameChannel<LifecycleOutput>,
    pub(super) projectiles: &'a mut ProjectileStore,
    pub(super) waves: &'a mut WaveStore,
    pub(super) active_wave_links: &'a mut ActiveWaveLinks,
    pub(super) smudge_grid_slot: &'a mut Option<SmudgeGrid>,
    pub(super) alpha_shapes: &'a mut AlphaShapes,
}

impl ObjectRemovalPhase<'_> {
    pub(super) fn run(
        &mut self,
        stable_id: u64,
        context: &UninitContext<'_>,
        kind: Option<ObjectKind>,
    ) -> bool {
        match kind {
            Some(ObjectKind::Entity) => {
                self.substrate.remove_spawn_manager(stable_id);
                self.substrate.remove_slave_manager(stable_id);
                self.substrate.remove_miner(stable_id);
                let entity = self.substrate.entities.remove(stable_id);
                // Phobos TechnoExt destructor calls AnimExt::InvalidateTechnoPointers
                // (Ext/Techno/Body.cpp:45-46, Ext/Anim/Body.cpp:488-503): a removed
                // Techno leaves every anim's Invoker pointer null while its cached
                // InvokerHouse stays. Entity ids are not reused, so no future object
                // can stand in for the stale pointer.
                self.substrate.anims.invalidate_invoker(stable_id);
                if entity
                    .as_ref()
                    .is_some_and(|entity| entity.category() == EntityCategory::Structure)
                {
                    // Techno+3D3 (ctor6F2F4F) dies with the Building's storage. Limbo retains it;
                    // physical disposal removes this identity without electing a
                    // replacement or altering the House's Factory queue slots.
                    self.production.clear_primary_factory(stable_id);
                }
                entity.is_some()
            }
            Some(ObjectKind::Anim) => self.substrate.anims.remove(stable_id).is_some(),
            Some(ObjectKind::ParticleSystem) => {
                let system = self.substrate.particle_systems.finalize_remove(stable_id);
                if let Some(system) = system.as_ref() {
                    // SystemDtor62E0AE..62E15D disposes retained children before its
                    // vector is freed. Ordinary AI retirement has no children left;
                    // direct disposal must still remove each individual AIR entry.
                    for particle in system.particles() {
                        let id = particle.stable_id();
                        self.substrate.conceal_particle(id);
                        // ParticleDtor62D9C8 announces the expiry: a glow
                        // waits for PurgeDisabled, or under Ares goes now.
                        self.alpha_shapes.pointer_expired(id);
                        delete_alpha_shape(&mut *self.alpha_shapes, id, context.rules());
                    }
                }
                system.is_some()
            }
            Some(ObjectKind::Particle) => self
                .substrate
                .particle_systems
                .finalize_particle(stable_id)
                .is_some(),
            Some(ObjectKind::Terrain) => self.terrain_objects.remove(stable_id).is_some(),
            Some(ObjectKind::Projectile) => {
                let removed = self.projectiles.remove(stable_id).is_some();
                if removed {
                    self.lifecycle_outputs
                        .emit(LifecycleOutput::LineTrailDetached { stable_id });
                }
                removed
            }
            Some(ObjectKind::Wave) => {
                let wave = self.waves.remove(stable_id);
                if let Some(wave) = wave.as_ref()
                    && let Some(owner_id) = wave.owner_id()
                {
                    self.active_wave_links.unlink(owner_id, stable_id);
                }
                wave.is_some()
            }
            Some(ObjectKind::Smudge) => self
                .smudge_grid_slot
                .as_mut()
                .and_then(|grid| grid.finalize_remove(stable_id))
                .is_some(),
            Some(ObjectKind::VoxelAnim) => self.substrate.voxel_anims.remove(stable_id).is_some(),
            // A spotlight returned above.
            Some(ObjectKind::Spotlight) => false,
            // A stale deferred-delete ticket: a direct destructor already
            // removed its object (`discard_constructed_limbo` keeps a queued
            // constructor-owned child's ticket).
            None => false,
        }
    }
}

/// Final Ares `ObjectClass_DTOR` alpha-shape deletion and lifecycle trace.
pub(super) struct CommonObjectRemovalFinishPhase<'a> {
    pub(super) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(super) alpha_shapes: &'a mut AlphaShapes,
}

impl CommonObjectRemovalFinishPhase<'_> {
    pub(super) fn run(
        &mut self,
        stable_id: u64,
        context: &UninitContext<'_>,
        kind: Option<ObjectKind>,
        removed: bool,
    ) {
        #[cfg(not(any(test, feature = "test-support")))]
        let _ = self.lifecycle_test_events;
        // Ares `ObjectClass_DTOR` (hook `0x005F3D65`, `Ares.dll 100476E0`).
        if removed {
            delete_alpha_shape(&mut *self.alpha_shapes, stable_id, context.rules());
        }
        debug_assert!(
            removed || kind.is_none(),
            "{kind:?} {stable_id} left no store at its destructor"
        );
        #[cfg(any(test, feature = "test-support"))]
        crate::sim::world::lifecycle::reveal::trace_lifecycle_for_test(
            &mut *self.lifecycle_test_events,
            crate::sim::world::lifecycle::LifecycleTestEvent::FinalizedCommon { stable_id },
        );
    }
}

// Keep the RuleSet import meaningful for the public phase signatures even
// when a branch uses context.rules().
#[allow(dead_code)]
fn _phase_rule_type(_: &RuleSet) {}
