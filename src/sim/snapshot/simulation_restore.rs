//! The `Simulation` side of loading a snapshot: Ares-state admission, the
//! validated post-load restore transaction that re-registers objects and
//! rebuilds skipped indexes, and the map-authority restore for snapshot and
//! player-file loads.

use std::collections::BTreeSet;

use super::object_references::{
    RestoredObjectIndex, restore_object_references, validate_passenger_size_tables,
};
use super::{SnapshotMapRestoreOutput, SnapshotRestoreError, SnapshotTerrainAssetPreparation};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_firestorm::ares_firestorm_restore_zone_classes;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::factory_owners::validate_factory_country_references;
use crate::sim::game_entity::validate_attached_stats_after_restore;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::unit_delivery::UnitDeliveryState;
use crate::sim::superweapon::validate_paid_super_weapon_selections;
use crate::sim::superweapon::validate_paid_super_weapon_selections_for_load;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::validate_restored_trigger_runtime;
use crate::sim::world::Simulation;
use crate::sim::world::map_size_diamond;
use crate::sim::world::validate_restored_spotlights;

/// An ordinary player-file load re-anchors object-owned clocks after the
/// global Frame has been read. Internal checkpoints keep their epochs.
pub(super) fn restore_object_timers_after_player_load(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    binary_frame: u32,
) {
    let frame = binary_frame as i32;
    substrate.entities.for_each_entry_mut(
        |_| true,
        |entry| {
            let actor = entry.into_mut();
            if let Some(cloak) = actor.cloak_mut() {
                cloak.restart_progress_after_player_load(frame);
            }
            actor
                .mission_leaf
                .reconstruct_building_repair_progress_after_player_load(frame);
            if let Some(manager) = actor.capture_manager_mut() {
                manager.restart_timers_after_load(frame);
            }
        },
    );
    substrate.spawn_managers.restart_after_player_load(frame);
    substrate.slave_managers.restart_after_player_load(frame);
}

/// Saved Ares state (a delivery base override, an attached superweapon,
/// a pending unit delivery, a paid superweapon selection) loads only into
/// a game Ares plays in; the player load checks it with the loading
/// game's switch before restoring.
pub fn validate_ares_state_for_load(
    entities: &EntityStore,
    super_weapons: &SuperWeapons,
    unit_deliveries: &UnitDeliveryState,
    ares: bool,
) -> Result<(), SnapshotRestoreError> {
    for (_, entity) in entities.iter_sorted() {
        entity
            .validate_ares_compatibility(ares)
            .map_err(SnapshotRestoreError::InvalidUnitDelivery)?;
    }
    unit_deliveries
        .validate_ares_compatibility(ares)
        .map_err(SnapshotRestoreError::InvalidUnitDelivery)?;
    validate_paid_super_weapon_selections_for_load(super_weapons, ares)
        .map_err(SnapshotRestoreError::InvalidPaidSuperWeaponSelection)?;
    Ok(())
}

impl Simulation {
    /// NPatch's extra Side is a dynamically sized registry, so a save made
    /// with it must not be admitted into a smaller one: the native load would
    /// index a House's saved Side past the rebuilt array. Stock three-Side
    /// games keep their old admission path; a save or rules set that reaches
    /// side index 3 checks every saved non-negative Side index before Houses
    /// restore.
    pub(crate) fn validate_side_registry_for_load(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<(), SnapshotRestoreError> {
        let side_count = rules.allocated_sides().count();
        let reaches_fourth =
            side_count > 3 || self.houses.iter().any(|(_, house)| house.side_index() >= 3);
        if !reaches_fourth {
            return Ok(());
        }
        for (&owner, house) in &self.houses {
            let side = house.side_index();
            if side >= 0 && usize::try_from(side).unwrap_or(usize::MAX) >= side_count {
                return Err(SnapshotRestoreError::InvalidHouseSide {
                    owner,
                    side,
                    side_count,
                });
            }
        }
        Ok(())
    }

    /// Every interned id the saved Simulation holds must name an entry of the
    /// saved interner: both come from the file, and `StringInterner::resolve`
    /// panics on an id it never produced. A save that fails this is refused
    /// before any restore step reads one. Objects, Houses and bullets are
    /// checked first, so their refusal names the object; the walk over the
    /// whole saved state ([`super::saved_ids`]) then covers every other
    /// field (teams and scripts, superweapons, production, House state and
    /// the rest) and names the saved struct and field.
    pub(super) fn validate_saved_interned_ids(&self) -> Result<(), SnapshotRestoreError> {
        let check = |registry, object_id, field, id: crate::sim::intern::InternedId| {
            self.interner
                .try_resolve(id)
                .map(drop)
                .ok_or(SnapshotRestoreError::UnknownInternedId {
                    registry,
                    object_id,
                    field,
                    id: id.index(),
                })
        };
        for (object_id, entity) in self.substrate.entities.iter_sorted() {
            check("object", object_id, "type", entity.type_ref())?;
            check("object", object_id, "owner", entity.owner())?;
        }
        for (&key, house) in &self.houses {
            let object_id = u64::from(key.index());
            check("House", object_id, "key", key)?;
            check("House", object_id, "type", house.house_type_id())?;
        }
        for (&bullet_id, bullet) in self.projectiles.iter() {
            let payload = bullet.payload();
            check("bullet", bullet_id, "warhead", payload.warhead)?;
            if let Some(projectile_type) = payload.projectile_type() {
                check("bullet", bullet_id, "projectile type", projectile_type)?;
            }
            if let Some(weapon) = payload.installed_weapon() {
                check("bullet", bullet_id, "weapon", weapon)?;
            }
        }
        super::saved_ids::check_saved_interned_ids(self, self.interner.len())?;
        Ok(())
    }

    /// Custom sessions resume authoritative state instead of running the
    /// resets that mimic a stock player load.
    pub fn retains_snapshot_continuation(&self) -> bool {
        retains_snapshot_continuation(&self.session)
    }
}

/// Custom sessions resume authoritative state instead of running the
/// resets that mimic a stock player load.
pub fn retains_snapshot_continuation(session: &ScenarioSession) -> bool {
    !session.has_stock_rule_policy() || session.has_custom_control_grants()
}

/// A stock load drops temporary targeting lists and the shared formation
/// click. Each mobile unit keeps its own destination and queued route.
pub(super) fn clear_transient_orders_after_load(entity: &mut crate::sim::game_entity::GameEntity) {
    entity.clear_distributed_fire_after_load();
    if entity.category().is_foot() {
        entity.navigation.clear_nav_com_aux();
    }
}

impl Simulation {
    /// Validate and re-register a deserialized simulation before it can resume.
    ///
    /// Native load registers old identities and pointer slots, resolves them,
    /// then restores global active/cell membership. Rust stores stable IDs
    /// directly, so the equivalent transaction builds one global namespace,
    /// rejects any unmatched modeled native pointer, cleans only deliberate
    /// weak/derived identities, and reconstructs skipped indexes in dependency
    /// order.
    pub fn restore_after_snapshot_load(&mut self) -> Result<(), SnapshotRestoreError> {
        self.restore_snapshot_references(retains_snapshot_continuation(&self.session))
    }

    pub(super) fn restore_snapshot_references(
        &mut self,
        retain_continuation: bool,
    ) -> Result<(), SnapshotRestoreError> {
        // Wasm extension modules come back with their memory and globals;
        // no module code runs.
        self.restore_ext_modules_after_load()
            .map_err(SnapshotRestoreError::ExtModule)?;
        self.restore_fuel_speed();
        for (_, entity) in self.substrate.entities.iter_sorted() {
            if !entity.seldom.type_facts.foundation().valid() {
                return Err(SnapshotRestoreError::InvalidFoundation {
                    object_id: entity.stable_id(),
                });
            }
        }
        validate_paid_super_weapon_selections(&self.houses, &self.super_weapons)
            .map_err(SnapshotRestoreError::InvalidPaidSuperWeaponSelection)?;
        self.super_weapons
            .validate_ares_launch_history()
            .map_err(SnapshotRestoreError::InvalidSuperWeaponLaunchHistory)?;
        self.unit_deliveries
            .validate(&self.interner, &self.houses)
            .map_err(SnapshotRestoreError::InvalidUnitDelivery)?;
        validate_restored_spotlights(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.spotlights,
        )
        .map_err(
            |(object_id, reason)| SnapshotRestoreError::InvalidSpotlightState { object_id, reason },
        )?;
        self.projectiles
            .validate_scalable_runtime(&self.interner)
            .map_err(SnapshotRestoreError::InvalidScalableProjectileRuntime)?;
        self.radiation
            .validate_site_order()
            .map_err(SnapshotRestoreError::InvalidRadiationSiteOrder)?;
        self.validate_planning_references()
            .map_err(|reason| SnapshotRestoreError::InvalidPlanningReferences { reason })?;
        self.wake_teams().map_err(|error| {
            log::warn!("the saved teams do not restore: {error}");
            SnapshotRestoreError::InvalidTeamState {
                reason: "the saved teams do not restore",
            }
        })?;
        self.team_script_vm
            .definitions()
            .validate_restored_task_forces()
            .map_err(|reason| SnapshotRestoreError::InvalidTeamState { reason })?;
        if let Some(owner) = self.session.current_house()
            && !self.houses.contains_key(&owner)
        {
            return Err(SnapshotRestoreError::InvalidCurrentHouse { owner });
        }
        if self.session.outcome_request().is_some() && self.session.current_house().is_none() {
            return Err(SnapshotRestoreError::InvalidFrameContinuation {
                reason: "scenario result request has no current House",
            });
        }
        self.validate_frame_continuation_for_restore()
            .map_err(|reason| SnapshotRestoreError::InvalidFrameContinuation { reason })?;
        // The save holds the match's speed. Animation delays, building
        // construction and EVA timing read it as a SpeedNormalize column
        // (`GameOptions::speed_normalize`), which panics on any other value.
        let speed = self.session.game_options().game_speed;
        if !crate::sim::game_options::is_stored_game_speed(speed) {
            return Err(SnapshotRestoreError::InvalidGameSpeed { speed });
        }
        if self
            .session
            .observer_houses()
            .iter()
            .any(|observer| !self.houses.contains_key(observer))
        {
            return Err(SnapshotRestoreError::InvalidMultiplayerSession {
                reason: "observer House is absent",
            });
        }
        if self.session.execution_topology().is_lockstep()
            && self.session.network_max_ahead_frames().is_none()
        {
            return Err(SnapshotRestoreError::InvalidMultiplayerSession {
                reason: "network timing is absent",
            });
        }
        if self.session.execution_topology().is_lockstep()
            && self.session.rule_policy().counts_player_control_as_human()
        {
            return Err(SnapshotRestoreError::InvalidMultiplayerSession {
                reason: "lockstep rules cannot read a local PlayerControl flag",
            });
        }
        self.session
            .validate_restored_control_grants(&self.houses)?;
        let scenario_names_admitted = self
            .houses
            .values()
            .any(|house| house.native_scenario_name().is_some());
        // VERA-internal: the dying mark is the SHP vehicle/aircraft death and
        // UnInit's. A live infantryman with it would take the vehicle death
        // path; his corpse is an ordinary IsAlive object at Health 0.
        for (object_id, entity) in self.substrate.entities.iter_sorted() {
            let status = self
                .substrate
                .entities
                .status(object_id)
                .unwrap_or_default();
            if entity.category().is_infantry()
                && status.is_dying()
                && status.is_object_alive()
            {
                return Err(SnapshotRestoreError::InvalidInfantryDyingMark { object_id });
            }
        }
        for (&owner, house) in &self.houses {
            house.validate_scenario_name().map_err(|reason| {
                SnapshotRestoreError::InvalidHouseScenarioName { owner, reason }
            })?;
            if scenario_names_admitted && house.native_scenario_name().is_none() {
                return Err(SnapshotRestoreError::InvalidHouseScenarioName {
                    owner,
                    reason: "admitted scenario requires a name for every registered House",
                });
            }
            house.validate_production_history().map_err(|reason| {
                SnapshotRestoreError::InvalidHouseProductionHistory { owner, reason }
            })?;
            if house.is_to_die() && (house.has_won() || house.has_lost()) {
                return Err(SnapshotRestoreError::InvalidHouseOutcomeState {
                    owner,
                    reason: "Flag_To_Die conflicts with a terminal result",
                });
            }
            // FlagWin4FC9EE refuses Lost, and FlagLose4FCBDE clears Won.
            // House4F8657 also clears Won after its wait, independently of
            // the sticky process result requests. A later Action2 may change
            // the House flags and restart +298 after victory was admitted.
            if house.has_won() && house.has_lost() {
                return Err(SnapshotRestoreError::InvalidHouseOutcomeState {
                    owner,
                    reason: "Won and Lost flags conflict",
                });
            }
        }

        let (index, identities) = RestoredObjectIndex::build(self)?;
        self.substrate
            .validate_restored_counters_and_logic(index.highest_id, &identities)?;
        let deletions = &self.substrate.pending_delete;
        for (object_id, _, alive, in_limbo) in self.substrate.particle_systems.detached_particles()
        {
            if self.substrate.logic.contains(object_id)
                || (in_limbo && self.display_layers().layer_of(object_id).is_some())
                || (!alive && !in_limbo)
            {
                return Err(SnapshotRestoreError::InvalidDetachedParticleState {
                    object_id,
                    reason: "detached body remains in Logic, limbo body remains in Display, or dead body is not in limbo",
                });
            }
            if !alive && !deletions.contains_object(&object_id) {
                return Err(SnapshotRestoreError::MissingDeferredDeleteIdentity {
                    registry: "ParticleSystemStore.detached",
                    object_id,
                });
            }
        }
        for ticket in deletions.retained_tickets() {
            use crate::sim::world::DeferredDeleteTicket;
            let (registry, identity, resolves) = match ticket {
                DeferredDeleteTicket::Object(id) => ("Object", id, identities.contains_key(&id)),
                DeferredDeleteTicket::Overlay(id) => {
                    ("Overlay", id, self.load_objects.has_overlay(id))
                }
                DeferredDeleteTicket::DiskLaser(id) => ("DiskLaser", id, self.has_disk_laser(id)),
                DeferredDeleteTicket::Tag(id) => {
                    ("Tag", id as u64, self.trigger_runtime.has_live_tag(id))
                }
                DeferredDeleteTicket::Trigger(id) => (
                    "Trigger",
                    id as u64,
                    self.trigger_runtime.has_live_trigger(id),
                ),
            };
            if !resolves {
                return Err(SnapshotRestoreError::UnresolvedDeferredDeleteTicket {
                    registry,
                    identity,
                });
            }
        }
        if let Some(grid) = &self.map.smudge_grid {
            for (object_id, object) in grid.objects() {
                if object.object_alive() || !object.in_limbo() {
                    return Err(SnapshotRestoreError::InvalidSmudgeLifetime { object_id });
                }
                if self.substrate.logic.contains(object_id) {
                    return Err(SnapshotRestoreError::InactiveLogicIdentity {
                        registry: "SmudgeGrid",
                        object_id,
                    });
                }
                if !deletions.contains_object(&object_id) {
                    return Err(SnapshotRestoreError::MissingDeferredDeleteIdentity {
                        registry: "SmudgeGrid",
                        object_id,
                    });
                }
            }
        }
        let cell_grid = crate::sim::world::cell_grid(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.map.resolved_terrain.as_ref(),
        );
        self.terrain_objects.configure_cell_grid(cell_grid);
        self.houses.configure_cell_grid(cell_grid);
        for (&owner, house) in self.houses.iter() {
            self.interner.bind_house_passivity(owner, house.multiplay_passive());
        }
        self.terrain_objects
            .validate_membership()
            .map_err(|reason| SnapshotRestoreError::InvalidCellMembership { reason })?;
        for terrain in self.terrain_objects.objects().values() {
            let in_logic = self.substrate.logic.contains(terrain.stable_id());
            let pending_delete = deletions.contains_object(&terrain.stable_id());
            if !terrain.is_live() && in_logic {
                return Err(SnapshotRestoreError::InactiveLogicIdentity {
                    registry: "TerrainObjectStore",
                    object_id: terrain.stable_id(),
                });
            }
            if terrain.object_alive() && pending_delete {
                return Err(SnapshotRestoreError::DeferredDeleteLogicIdentity {
                    registry: "TerrainObjectStore",
                    object_id: terrain.stable_id(),
                });
            }
            // ObjectCtor5F3930 starts Alive even while InLimbo. A zero-cell
            // TerrainCtor71BC34 skips Unlimbo without scheduling deletion;
            // ObjectUnInit5F6625, rather than Limbo, clears Alive.
            if !terrain.object_alive() && !pending_delete {
                return Err(SnapshotRestoreError::MissingDeferredDeleteIdentity {
                    registry: "TerrainObjectStore",
                    object_id: terrain.stable_id(),
                });
            }
        }
        // A fired projectile or wave is either scheduled or awaiting destruction.
        let shots = self
            .projectiles
            .iter()
            .map(|(&id, _)| (id, "ProjectileStore"));
        let waves = self.waves.iter().map(|(&id, _)| (id, "WaveStore"));
        for (object_id, registry) in shots.chain(waves) {
            match (
                self.substrate.logic.contains(object_id),
                deletions.contains_object(&object_id),
            ) {
                (false, false) => {
                    return Err(SnapshotRestoreError::MissingRequiredLogicIdentity {
                        registry,
                        object_id,
                    });
                }
                (true, true) => {
                    return Err(SnapshotRestoreError::DeferredDeleteLogicIdentity {
                        registry,
                        object_id,
                    });
                }
                _ => {}
            }
        }

        validate_passenger_size_tables(&self.substrate.entities)?;
        // Only the surviving references must resolve in the restored world.
        if !retain_continuation {
            // Each reset writes only its own object, so visit order is free.
            for entity in self.substrate.entities.values_mut() {
                clear_transient_orders_after_load(entity);
            }
        }
        restore_object_references(self)?;
        self.restore_air_tracker_buckets();

        // EntityStore already restored its indexes during Deserialize (Clone
        // retains them too). Reference restoration above changes no indexed identity.
        // Continue with Logic slots (including ParticleSystem). Actual CellClass
        // list heads/order were serialized, like483C10/4839F0: validate references
        // without requerying geometry before map authority is reattached.
        let frame = self.session.binary_frame();
        if !retain_continuation {
            self.projectiles.restart_arm_timers_after_load(frame as i32);
            self.projectiles.restore_scalable_after_load();
            // RadSiteClass::Load65B3D0 restarts its level/light clocks;
            // the saved field and source stay intact until ordinary RadSite AI.
            self.radiation.restart_timers_after_load(frame);
            for id in self.substrate.entities.keys_sorted() {
                // FootClass::Load 0x004DB60D..0x004DB624 clears load-time
                // audio. An exact continuation keeps the logical latch and
                // countdown because they control the next Main RNG draw.
                self.substrate.restore_move_sound_state_after_load(id);
                // ParasiteClass Load6295DB..6295F3 leaves a bite due and
                // drops suppression on a stock player load.
                if let Some(parasite) = self
                    .substrate
                    .entities
                    .get_mut(id)
                    .and_then(|entity| entity.parasite_if_stored_mut())
                {
                    parasite.restart_timers_after_load(frame);
                }
            }
        }
        self.bind_turn_kinds();
        #[cfg(debug_assertions)]
        self.substrate.debug_assert_spawn_managers();
        if !retain_continuation {
            // The kamikaze tracker's Load (`0x0054E7B0`) follows its Clear.
            self.kamikaze.restart_after_load(frame);
        }
        self.substrate
            .occupancy
            .restore_memberships(&self.substrate.entities)
            .map_err(|reason| SnapshotRestoreError::InvalidCellMembership { reason })?;
        Ok(())
    }

    /// Reproject serialized overlay and bridge authority onto the fresh
    /// map-derived terrain cache, then publish canonical navigation before the
    /// restored simulation can run another frame.
    ///
    /// The full row-major sweep is required because OverlayGrid's dirty queues
    /// are transient: a saved cell may have been cleared since map load, so an
    /// occupied-only replay would leave the original map overlay's passability
    /// behind. Bridge cell state needs no separate pass: its flags return
    /// through the dynamic terrain cells above, and its overlay identity and
    /// state byte through OverlayGrid.
    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_map_authority_after_snapshot_load(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        prepare_terrain_assets: Option<&mut SnapshotTerrainAssetPreparation<'_>>,
    ) -> Result<SnapshotMapRestoreOutput, SnapshotRestoreError> {
        self.restore_map_authority_after_load(
            rules,
            overlay_registry,
            prepare_terrain_assets,
            None,
            retains_snapshot_continuation(&self.session),
        )
    }

    /// Player-file load: the saved Cell Land values replace the map's, and the
    /// saved crates stay (CellLoad4839F0 / Map no-init565190 cleared them
    /// natively; every VERA game keeps them, as Ares does).
    pub(crate) fn restore_map_authority_after_user_load(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        prepare_terrain_assets: Option<&mut SnapshotTerrainAssetPreparation<'_>>,
        saved_land: crate::map::resolved_terrain::SavedCellLandValues,
    ) -> Result<SnapshotMapRestoreOutput, SnapshotRestoreError> {
        self.restore_map_authority_after_load(
            rules,
            overlay_registry,
            prepare_terrain_assets,
            Some(saved_land),
            retains_snapshot_continuation(&self.session),
        )
    }

    pub(super) fn restore_map_authority_after_load(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        prepare_terrain_assets: Option<&mut SnapshotTerrainAssetPreparation<'_>>,
        saved_land: Option<crate::map::resolved_terrain::SavedCellLandValues>,
        retain_continuation: bool,
    ) -> Result<SnapshotMapRestoreOutput, SnapshotRestoreError> {
        self.validate_type_tech_levels(rules)?;
        for (id, name, _) in self.voxel_type_damage_identity_entries() {
            if rules.voxel_anim_type_id_by_name(name) != Some(id)
                || rules.voxel_anim_type(id).name != name
            {
                return Err(SnapshotRestoreError::InvalidVoxelTypeDamage);
            }
        }
        for (&object_id, debris) in self.substrate.voxel_anims.iter() {
            if debris.type_id().0 as usize >= rules.voxel_anim_type_count() {
                return Err(SnapshotRestoreError::InvalidVoxelAnimType { object_id });
            }
        }
        // TerrainLoad71CDA0 preserves the separately saved Display/Logic
        // vectors. Only ObjectUnlimbo5F4FEF..5F5040's eligible spawners need
        // Logic; validate with restored type state without rebuilding order.
        if let Some(grid) = self.map.resolved_terrain.as_ref() {
            for &(x, y) in self.terrain_objects.cell_index().keys() {
                if grid.native_fixed_cell_index(x as i16, y as i16).is_none() {
                    return Err(SnapshotRestoreError::InvalidCellMembership {
                        reason: format!("Terrain Cell ({x}, {y}) has no native allocation"),
                    });
                }
            }
        }
        for terrain in self.terrain_objects.objects().values() {
            if !terrain.is_live() {
                continue;
            }
            // The type id and the interner both come from the save, so an id
            // past the interner is a missing type like an unknown name.
            let type_name = self.interner.try_resolve(terrain.type_ref());
            let terrain_type = type_name
                .and_then(|name| rules.terrain_object_type_case_insensitive(name))
                .ok_or_else(|| SnapshotRestoreError::MissingTerrainType {
                    object_id: terrain.stable_id(),
                    type_name: type_name
                        .map_or_else(|| format!("#{}", terrain.type_ref().index()), str::to_owned),
                })?;
            // TypeLoad71E22D rebinds its retained selector, but only actual
            // live instance admission needs an executable terminated list.
            // Preserve saved Cell heads; never infer them from this check.
            terrain_type.occupied_cell_offsets().map_err(|error| {
                SnapshotRestoreError::InvalidCellMembership {
                    reason: error.to_string(),
                }
            })?;
            if !self.in_logic_vector(terrain.stable_id())
                && terrain.joins_logic_on_unlimbo(
                    terrain_type,
                    self.session.rule_policy(),
                    rules.ares_form(),
                    rules.phobos(),
                )
            {
                return Err(SnapshotRestoreError::MissingRequiredLogicIdentity {
                    registry: "TerrainObjectStore",
                    object_id: terrain.stable_id(),
                });
            }
        }
        let ares = rules.ares_form();
        if ares {
            validate_attached_stats_after_restore(
                &self.substrate.entities,
                &self.substrate.pending_delete,
                &self.interner,
                rules,
            )
            .map_err(|(object_id, reason)| {
                SnapshotRestoreError::InvalidAttachedStatsState { object_id, reason }
            })?;
            validate_factory_country_references(&self.substrate.entities, &self.houses, rules)
                .map_err(|reason| SnapshotRestoreError::InvalidFactoryCountry { reason })?;
        }
        if rules.phobos() {
            self.rebuild_phobos_stat_multipliers(rules);
        }
        self.restore_phobos_anim_state_after_load(rules);
        self.validate_disk_lasers_after_restore(rules)
            .map_err(
                |(object_id, reason)| SnapshotRestoreError::InvalidDiskLaserState {
                    object_id,
                    reason,
                },
            )?;
        let (overlay_width, overlay_height, overlay_cell_count, retained_wall_count) = self
            .map
            .overlay_grid
            .as_ref()
            .map(|grid| {
                (
                    grid.width(),
                    grid.height(),
                    grid.cell_storage_len(),
                    grid.retained_neighbor_counts().len(),
                )
            })
            .ok_or(SnapshotRestoreError::MissingMapAuthorityComponent {
                component: "OverlayGrid",
            })?;
        let expected_overlay_cell_count = overlay_width as usize * overlay_height as usize;
        if overlay_cell_count != expected_overlay_cell_count {
            return Err(SnapshotRestoreError::MapAuthorityCellStorageMismatch {
                expected: expected_overlay_cell_count,
                found: overlay_cell_count,
            });
        }
        // `CellClass+0x122`'s wall contribution is written only by
        // `OverlayClass::Mark` and decremented only by an explicit removal;
        // nothing in gamemd rebuilds it from final wall identities, so the
        // saved plane must cover every cell.
        if retained_wall_count != expected_overlay_cell_count {
            return Err(SnapshotRestoreError::RetainedWallNeighborStorageMismatch {
                expected: expected_overlay_cell_count,
                found: retained_wall_count,
            });
        }
        let (terrain_width, terrain_height) = self
            .map
            .resolved_terrain
            .as_ref()
            .map(|terrain| (terrain.width(), terrain.height()))
            .ok_or(SnapshotRestoreError::MissingMapAuthorityComponent {
                component: "ResolvedTerrainGrid",
            })?;
        if (overlay_width, overlay_height) != (terrain_width, terrain_height) {
            return Err(SnapshotRestoreError::MapAuthorityDimensionMismatch {
                overlay_width,
                overlay_height,
                terrain_width,
                terrain_height,
            });
        }

        if saved_land.is_some() {
            // MouseLoad restores Map+68/raw rows before LoadContent67E8CD's
            // hierarchy pass. A user file cannot invent that saved topology
            // from the Cell+4C values which CellLoad has just reset to zero.
            let zones = self.map.zone_grid.as_ref().ok_or(
                SnapshotRestoreError::MissingMapAuthorityComponent {
                    component: "ZoneGrid",
                },
            )?;
            if !zones.is_native_load_pending() {
                return Err(SnapshotRestoreError::NavigationAuthorityPublicationFailed);
            }
            // Every game keeps its saved crates. Natively CellClass::Load
            // clears a CRATE or WCRATE overlay (179, 242) and Map's no-init
            // constructor empties all 256 crate slots, so a loaded game loses
            // its crates and their emptied slots never regenerate (only a
            // trigger's or a CrateBeneath= building's crate can take one).
            // Ares skips both (CellClass_Load_Crates 0x00483BF1 -> 0x00483BFE,
            // Ares.dll 1006ADE0; MapClass_CTOR_NoInit_Crates 0x00565215 ->
            // 0x0056522D, 1006AEC0); VERA does so in every game, as a save
            // bug fixed without a switch.
        }

        // Reproject runtime isometric replacements onto the pristine
        // app-supplied map before overlay, bridge, and zone reconstruction.
        self.map
            .dynamic_terrain_cells
            .apply_to(
                self.map
                    .resolved_terrain
                    .as_mut()
                    .expect("validated terrain cache"),
            )
            .map_err(|(rx, ry)| SnapshotRestoreError::DynamicTerrainCellMissing { rx, ry })?;

        // MouseClass::Load @ 0x005BE657 calls the restored-cell TMP admission
        // pass @ 0x00546DA0 before publishing the loaded map. Admission must
        // see saved live replacements, not the baseline terrain. The optional
        // app callback binds retail assets and can consume only this candidate's
        // Main draws; legacy/headless callers already carry their catalogs.
        if let Some(prepare_terrain_assets) = prepare_terrain_assets {
            let (size_width, _) =
                map_size_diamond(self.playfield_bounds(), self.playfield_size_height()).ok_or(
                    SnapshotRestoreError::MissingMapAuthorityComponent {
                        component: "Map Size",
                    },
                )?;
            prepare_terrain_assets(
                self.map
                    .resolved_terrain
                    .as_mut()
                    .expect("validated terrain cache"),
                &mut self.main_rng,
                size_width,
            )
            .map_err(|reason| SnapshotRestoreError::TerrainAssetPreparationFailed { reason })?;
        }

        // Native CellClass::Load restores allocated real-cell flag words as
        // values. Do this before derived overlay/bridge reconstruction and do
        // not route through GetCell or SetBridgeDirection: those would stamp
        // the process-global dummy that Resize reconstructs at commit.
        if !self
            .map
            .resolved_terrain
            .as_mut()
            .expect("validated terrain cache")
            .restore_real_cell_bridge_flags_0x1180(&self.map.real_cell_bridge_flags_0x1180)
        {
            return Err(SnapshotRestoreError::RealCellBridgeFlagAuthorityMismatch);
        }

        // The app-supplied terrain template is the immutable load-time map.
        // Action 40's mutable LocalSize is serialized on Simulation, so replay
        // its CellClass-derived cache before overlay and zone reconstruction.
        if let Some(bounds) = self.playfield_bounds() {
            let _ = self
                .map
                .resolved_terrain
                .as_mut()
                .expect("validated terrain cache")
                .recalc_playfield_attributes(bounds);
        }

        {
            let overlay_grid = self
                .map
                .overlay_grid
                .as_mut()
                .expect("validated overlay cache");
            let resolved_terrain = self
                .map
                .resolved_terrain
                .as_mut()
                .expect("validated terrain cache");
            for ry in 0..overlay_height {
                for rx in 0..overlay_width {
                    let _ = crate::sim::overlay_grid::recalc_overlay_passability(
                        overlay_grid,
                        resolved_terrain,
                        overlay_registry,
                        rx,
                        ry,
                    );
                }
            }
        }

        if let Some(bridges) = &self.map.bridge_state
            && !bridges.restore_spans(
                self.map
                    .resolved_terrain
                    .as_mut()
                    .expect("validated terrain cache"),
            )
        {
            return Err(SnapshotRestoreError::RealCellBridgeFlagAuthorityMismatch);
        }

        if let Some(saved_land) = saved_land {
            self.map
                .resolved_terrain
                .as_mut()
                .expect("validated terrain cache")
                .restore_user_loaded_land(&saved_land)
                .map_err(|error| SnapshotRestoreError::InvalidSavedCellLand(error.to_string()))?;
        }

        // A save written before the veinhole runtime existed carries the
        // `VEINHOLE` overlay but no monster instance. Rebuild one from the
        // restored overlay exactly as a fresh map does; an already-saved
        // runtime is retained through its centre index (or the linear scan).
        crate::sim::veinhole::construct_monsters(self, rules, overlay_registry, false);

        // Ares 3.0 10014B70 (hook 0x483D94): a powered firestorm section's
        // Impassable class is a Recalc product the template lacks.
        if ares {
            ares_firestorm_restore_zone_classes(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &mut self.map.resolved_terrain,
                &self.ares_firestorm,
                rules,
            );
        }
        if !self.rebuild_dynamic_navigation(rules) {
            return Err(SnapshotRestoreError::NavigationAuthorityPublicationFailed);
        }

        let occupied_overlays = self
            .map
            .overlay_grid
            .as_ref()
            .expect("validated overlay cache")
            .occupied_entries();
        let native_tiberium_stats = if retain_continuation {
            crate::sim::ore_growth::NativeTiberiumRebuildStats::default()
        } else {
            rebuild_native_tiberium_queues_after_snapshot_load(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                self.map.resolved_terrain.as_ref(),
                self.map.overlay_grid.as_ref(),
                self.session.binary_frame(),
                rules,
                overlay_registry,
            )?
        };
        // CellTag identities are meaningful only after the canonical Cell
        // allocation is restored. Keep their final owner validation in this
        // shared admission seam, before an app can publish the candidate.
        validate_restored_trigger_runtime(
            &self.substrate.object_stores(
                &self.terrain_objects,
                &self.projectiles,
                &self.waves,
                self.map.smudge_grid.as_ref(),
            ),
            &self.substrate.pending_delete,
            &*self.team_script_vm,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.trigger_runtime,
            rules.ares_form(),
        )
        .map_err(|reason| SnapshotRestoreError::InvalidTriggerRuntime { reason })?;
        Ok(SnapshotMapRestoreOutput {
            occupied_overlays,
            native_tiberium_stats,
        })
    }
}

/// Replace serialized Tiberium queue stores with their native post-load
/// cell-derived result. This consumes no RNG and leaves both class timers
/// due at the restored binary frame.
///
/// gamemd-derived: `TiberiumClass::Load @ 0x00721E80` discards both
/// dynamic queue stores and calls `InitGrowthQueues_All @ 0x00722D00` then
/// `InitSpreadQueues_All @ 0x00722240`. Spread admission reads the ground
/// CellClass object list, never the bridge/AltObject list.
pub(super) fn rebuild_native_tiberium_queues_after_snapshot_load(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> Result<crate::sim::ore_growth::NativeTiberiumRebuildStats, SnapshotRestoreError> {
    let overlay_grid = overlays.ok_or(SnapshotRestoreError::MissingMapAuthorityComponent {
        component: "OverlayGrid",
    })?;
    let resolved_terrain = terrain.ok_or(SnapshotRestoreError::MissingMapAuthorityComponent {
        component: "ResolvedTerrainGrid",
    })?;
    let mut source_object_cells: BTreeSet<(u16, u16)> =
        terrain_objects.cell_index().keys().copied().collect();
    source_object_cells.extend(
        occupancy.occupied_cells_on_layer(crate::sim::movement::locomotor::MovementLayer::Ground),
    );

    let grows = ore_growth_config.grows();
    let spreads = ore_growth_config.spreads();
    let current_frame = binary_frame;
    // The stores are sized and walked from the native `MapRect` (`[Map]
    // Size`), never the cell-array extent in `session.map_*`. The rect the
    // fresh load rebuilt with is serialized; a zero rect (no rebuild ever
    // ran) falls back to the retained MapClass Size dimensions.
    let mut native_rect = ore_growth_state.native_rect();
    if native_rect == (0, 0)
        && let (Some(bounds), Some(height)) = (playfield_bounds, playfield_size_height)
    {
        native_rect = (
            u16::try_from(bounds.base).unwrap_or(0),
            u16::try_from(height).unwrap_or(0),
        );
    }
    Ok(
        ore_growth_state.rebuild_native_tiberium_queues_from_overlays(
            overlay_grid,
            overlay_registry,
            &rules.tiberium_types,
            Some(resolved_terrain),
            &source_object_cells,
            grows,
            spreads,
            current_frame,
            native_rect,
        )?,
    )
}
