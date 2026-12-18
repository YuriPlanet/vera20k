//! Physical destruction phase: finalize and remove a logically dead or
//! constructor-complete limbo object after the frame commit or a direct
//! scalar destructor entry. Owns building-cargo disposal and the common
//! destructor sequence; not logical UnInit or queue draining.

use super::*;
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
                    &mut *self.team_script_vm,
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
    teams: &mut dyn TeamRoster,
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
    crate::sim::teams::leave_team(
        object_placement_scope.depth(),
        entities,
        call_follow_ups,
        session,
        &mut *teams,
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
    if infantry {
        entities.clear_object_alive(stable_id);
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
            &mut *self.team_script_vm,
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
            &mut self.object_custom_sounds,
            &mut self.expiry_listeners,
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
    teams: &mut dyn TeamRoster,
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
    Simulation::bomb_defuse(&mut *bombs, &mut *sounds, stable_id);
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
        sounds.emit(SimSoundEvent::ObjectSoundReleased { owner: stable_id });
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

fn release_object_registrations(
    substrate: &mut ObjectSubstrate,
    terrain_objects: &mut TerrainObjectStore,
    fog: &mut FogState,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    object_custom_sounds: &mut std::collections::BTreeMap<u64, SoundReference>,
    expiry_listeners: &mut ExpiryListeners,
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
        conceal_anim(substrate, terrain_objects, stable_id);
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
    substrate.logic.remove_first(stable_id);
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
            substrate.remove_spawn_manager(stable_id);
            substrate.remove_slave_manager(stable_id);
            substrate.remove_miner(stable_id);
            let entity = substrate.entities.remove(stable_id);
            // Phobos TechnoExt destructor calls AnimExt::InvalidateTechnoPointers
            // (Ext/Techno/Body.cpp:45-46, Ext/Anim/Body.cpp:488-503): a removed
            // Techno leaves every anim's Invoker pointer null while its cached
            // InvokerHouse stays. Entity ids are not reused, so no future object
            // can stand in for the stale pointer.
            substrate.anims.invalidate_invoker(stable_id);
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
