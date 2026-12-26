//! Physical destruction phase: finalize and remove a logically dead or
//! constructor-complete limbo object after the frame commit or a direct
//! scalar destructor entry. Owns building-cargo disposal and coordinates the
//! common destructor phases; each phase's subsystem operations live on the
//! owner that holds the state.
//!
//! Phase order (native call order across owners):
//! 1. non-entity expiry (`run_non_entity_destructor_expiry`)
//! 2. `EntityDestructorPassengerPhase` and `EntityDestructorTeamLeavePhase`
//! 3. building destructor hooks
//! 4. class tracking removal and class teardown
//! 5. `DestructorRuntimeHandlesPhase`, `DestructorFootFeaturesPhase`,
//!    entity asset release, then `ObjectRegistrationsPhase`
//! 6. `ObjectRemovalPhase`, then `CommonObjectRemovalFinishPhase`

use super::phases::{
    CommonObjectRemovalFinishPhase, DestructorFootFeaturesPhase, DestructorRuntimeHandlesPhase,
    ObjectRegistrationsPhase, ObjectRemovalPhase,
};
use super::*;
use super::entity_phases::{
    EntityDestructorPassengerPhase, EntityDestructorTeamLeavePhase,
};
use crate::sim::world::SimSoundEvent;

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

    #[cfg(any(test, feature = "test-support"))]
    pub fn finalize_and_remove_common_for_test(
        &mut self,
        stable_id: u64,
        context: UninitContext<'_>,
        game_state: i32,
    ) {
        self.finalize_and_remove_common(stable_id, context, game_state)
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
        let kind = self
            .substrate
            .object_stores(
                &self.terrain_objects,
                &self.projectiles,
                &self.waves,
                self.map.smudge_grid.as_ref(),
            )
            .kind_of(stable_id);
        if kind == Some(ObjectKind::Spotlight) {
            // The drain deletes a dead queued light (0x00725D7A):
            // BuildingLightClass::ScalarDeletingDestructor @ 0x004370C0.
            if let Some(parent) = spotlight_parent(&self.substrate.spotlights, stable_id) {
                self.notify_pointer_expired(stable_id, context);
                finish_spotlight_destruction(&mut self.substrate, stable_id, parent);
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
        if kind == Some(ObjectKind::Entity) {
            let frame = self.session.binary_frame() as i32;
            self.substrate.release_spawned_child(stable_id, frame);
        }
        let removed = ObjectRemovalPhase {
            substrate: &mut self.substrate,
            production: &mut self.production,
            terrain_objects: &mut self.terrain_objects,
            lifecycle_outputs: &mut self.lifecycle_outputs,
            projectiles: &mut self.projectiles,
            waves: &mut self.waves,
            active_wave_links: &mut self.active_wave_links,
            smudge_grid_slot: &mut self.map.smudge_grid,
            alpha_shapes: &mut self.alpha_shapes,
        }
        .run(stable_id, &context, kind);
        CommonObjectRemovalFinishPhase {
            lifecycle_test_events: &mut self.lifecycle_test_events,
            alpha_shapes: &mut self.alpha_shapes,
        }
        .run(stable_id, &context, kind, removed);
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
            let (foot, infantry, killed_passengers) = EntityDestructorPassengerPhase {
                entities: &self.substrate.entities,
                call_follow_ups: &mut self.substrate.call_follow_ups,
                interner: &self.interner,
                type_tech_levels: &self.type_tech_levels,
                production: &self.production,
                session: &self.session,
                debug_tools: &self.debug_tools,
                houses: &mut self.houses,
                triggers: &self.trigger_runtime,
                ext_modules: &self.ext_modules,
            }
            .run(stable_id, context.reborrow(), game_state);
            if killed_passengers {
                self.apply_call_follow_ups(context.rules(), context.effects());
            }
            if foot && (game_state as u8) != 0 {
                EntityDestructorTeamLeavePhase {
                    entities: &mut self.substrate.entities,
                    call_follow_ups: &mut self.substrate.call_follow_ups,
                    interner: &self.interner,
                    session: &self.session,
                    object_placement_scope: &self.object_placement_scope,
                    teams: &mut *self.team_script_vm,
                    houses: &mut self.houses,
                    triggers: &mut self.trigger_runtime,
                }
                .run(stable_id, context.rules());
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
            self.substrate.withdraw_non_actor(stable_id);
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
                .emit(SimSoundEvent::ObjectSoundReleased { owner: stable_id });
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
                &mut self.expiry_listeners,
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
        self.substrate.destructor_unregister_house_tracking(
            &mut self.houses,
            stable_id,
            game_state,
        );
        // Infantry517E33..517E6C resets movement animation/water/prone/Doing,
        // then calls FootLimbo4DB260 even when already hidden in Cargo. The
        // canonical class+Foot owner preserves that repeated-Limbo suffix.
        // Aircraft414110..414112 calls FootLimbo4DB260 at the same point.
        if self
            .substrate
            .entities
            .infantry_aircraft_destructor_limbo_due(stable_id, game_state, infantry)
        {
            self.techno_limbo_with_context(stable_id, context.reborrow());
        }
        crate::sim::production::delete_building_factory_at_destruction(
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
        self.substrate
            .entities
            .finish_foot_destructor_expiry(stable_id, infantry);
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

    fn run_common_destructor_shared_teardown(
        &mut self,
        stable_id: u64,
        context: &mut UninitContext<'_>,
        kind: Option<ObjectKind>,
    ) {
        DestructorRuntimeHandlesPhase {
            substrate: &mut self.substrate,
            bombs: &mut self.bombs,
            sounds: &mut self.sound_events,
            teams: &mut *self.team_script_vm,
            houses: &mut self.houses,
        }
        .run(stable_id);
        DestructorFootFeaturesPhase {
            object_placement_scope_depth: self.object_placement_scope.depth(),
            substrate: &mut self.substrate,
            interner: &mut self.interner,
            building_upgrade_art_names: &self.building_upgrade_art_names,
            terrain_objects: &mut self.terrain_objects,
            ore_growth_config: &self.ore_growth_config,
            ore_growth_state: &mut self.ore_growth_state,
            session: &self.session,
            rng: &mut self.scenario_rng,
            native_unique_ids_slot: &mut self.native_unique_ids,
            fog: &mut self.fog,
            lifecycle_test_events: &mut self.lifecycle_test_events,
            sounds: &mut self.sound_events,
            projectiles: &mut self.projectiles,
            waves: &mut self.waves,
            expiry_listeners: &mut self.expiry_listeners,
            map: &mut self.map,
            dirty_cells: &mut self.dirty_cells,
            power_states: &self.power_states,
            alpha_shapes: &mut self.alpha_shapes,
        }
        .run(stable_id, context);
        if kind == Some(ObjectKind::Entity) {
            self.release_entity_destructor_assets(stable_id, context);
        }
        ObjectRegistrationsPhase {
            substrate: &mut self.substrate,
            terrain_objects: &mut self.terrain_objects,
            fog: &mut self.fog,
            lighting_sources: &mut self.lighting_sources,
            projectiles: &mut self.projectiles,
            object_custom_sounds: &mut self.object_custom_sounds,
            expiry_listeners: &mut self.expiry_listeners,
            ares_tunnels: &mut self.ares_tunnels,
            alpha_shapes: &mut self.alpha_shapes,
            triggers: &mut self.trigger_runtime,
            ext_modules: &mut self.ext_modules,
        }
        .run(stable_id, context, kind);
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
            .emit(SimSoundEvent::UnitVoiceDestroyed { owner: stable_id });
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
