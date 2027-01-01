//! Cohesive simulation snapshot restoration, continuation, and manager-store owner seams.
//!
//! Keeps `Simulation`, `ObjectSubstrate`, and `WorldMap` fields private inside
//! `vera20k-sim` while allowing `vera20k-sim-snapshot` above it to own the save
//! envelope, layout tracing, migration, and storage layers.

use serde::{Deserialize, Serialize};

#[path = "snapshot/checkpoint.rs"]
mod checkpoint;
pub use checkpoint::{ReplayBoundary, ReplayPoint};
#[path = "snapshot/manager_stores.rs"]
pub mod manager_stores;
#[path = "snapshot/object_references.rs"]
mod object_references;
#[path = "snapshot/simulation_restore.rs"]
pub mod simulation_restore;

pub use self::manager_stores::{ManagerStores, ManagerStoresRef};
use self::simulation_restore::restore_object_timers_after_player_load;
pub use self::simulation_restore::{retains_snapshot_continuation, validate_ares_state_for_load};

use crate::map::resolved_terrain::SavedSharedCellDummy;
use crate::sim::anim_class::refresh_animated_tiberium_after_load;
use crate::sim::light_sources::{
    rebuild_lighting_sources_after_load, reinitialize_lighting_after_user_load,
};
use crate::sim::occupancy::RawCellOccupation;
use crate::sim::pathfinding::zone_hierarchy::{ZONE_PRECHECK_LEVELS, ZoneLevelGraph};
use crate::sim::world::{
    Simulation, bind_shared_cell_dummy, effective_shared_cell_dummy, intern_rule_type_ids,
    reconstruct_cellclass_dummy_for_map_resize, retain_process_state_for_load,
};
pub use vera20k_sim_world::sim::snapshot::saved_ids;
pub use vera20k_sim_world::sim::snapshot::saved_ids::SavedIdError;

/// Move historical records seeded by a fixture into their live stores.
#[cfg(any(test, feature = "test-support"))]
pub fn adopt_manager_caches_for_test(sim: &mut Simulation) {
    let stores = ManagerStores::from_entity_caches(sim);
    stores.install(sim);
}

/// Custom matches resume state outside the native save body. Stock player
/// loads still run hierarchy rebuild and native resets.
#[derive(Serialize, Deserialize)]
pub struct SnapshotContinuation<Hierarchy> {
    zone_levels: Option<Hierarchy>,
    fallback_cell: SavedSharedCellDummy,
    raw_occupation: RawCellOccupation,
    reservation_mask: u128,
    kamikaze_timer: crate::sim::timer::CdTimer,
}

/// Validation failure surfaced when admitting a deserialized [`Simulation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmittedSnapshotCheckError {
    InvalidModuleProjectilePath,
    InvalidContinuation,
    InvalidRandomCursor,
}

/// Structural failures found before a deserialized simulation is admitted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnapshotRestoreError {
    #[error("invalid match cheat in saved world: {0}")]
    InvalidMatchCheat(String),
    #[error("a Wasm extension module in the save cannot run: {0}")]
    ExtModule(String),
    #[error(transparent)]
    Factory(#[from] crate::sim::production::FactoryRestoreError),
    #[error(transparent)]
    Tiberium(#[from] crate::rules::overlay_types::TiberiumImageError),
    #[error("object {object_id} has invalid attached stats: {reason}")]
    InvalidAttachedStatsState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("invalid retained foundation for object {object_id}")]
    InvalidFoundation { object_id: u64 },
    #[error("invalid saved live Cell Land: {0}")]
    InvalidSavedCellLand(String),
    #[error("invalid UnitDelivery snapshot state: {0}")]
    InvalidUnitDelivery(&'static str),
    #[error("invalid paid two-stage selection: {0}")]
    InvalidPaidSuperWeaponSelection(&'static str),
    #[error("invalid superweapon launch history: {0}")]
    InvalidSuperWeaponLaunchHistory(&'static str),
    #[error("invalid detached Particle {object_id}: {reason}")]
    InvalidDetachedParticleState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("invalid saved VoxelAnimType damage identity")]
    InvalidVoxelTypeDamage,
    #[error("invalid saved VoxelAnim {object_id} type identity")]
    InvalidVoxelAnimType { object_id: u64 },
    #[error("invalid saved TechnoType TechLevel state: {reason}")]
    InvalidTypeTechLevels { reason: String },
    #[error("invalid scalable Bullet runtime: {0}")]
    InvalidScalableProjectileRuntime(&'static str),
    #[error("invalid radiation site order: {0}")]
    InvalidRadiationSiteOrder(&'static str),
    #[error("invalid saved Spotlight {object_id}: {reason}")]
    InvalidSpotlightState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("invalid saved DiskLaser {object_id}: {reason}")]
    InvalidDiskLaserState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("entity {object_id} has invalid Tesla charging state: {reason}")]
    InvalidTeslaChargingState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("entity {object_id} has invalid Unit follower state: {reason}")]
    InvalidUnitFollowerState {
        object_id: u64,
        reason: &'static str,
    },
    #[error("invalid saved planning graph: {reason}")]
    InvalidPlanningReferences { reason: &'static str },
    #[error("non-Building entity {owner_id} retains animation slot {slot}")]
    InvalidBuildingAnimSlotOwner { owner_id: u64, slot: u8 },
    #[error("Building {owner_id} slot {slot} references missing AnimStore object {anim_id}")]
    MissingBuildingSlotAnim {
        owner_id: u64,
        slot: u8,
        anim_id: u64,
    },
    #[error(
        "animation {anim_id} belongs to both Building {first_owner} slot {first_slot} and Building {second_owner} slot {second_slot}"
    )]
    DuplicateBuildingSlotAnim {
        anim_id: u64,
        first_owner: u64,
        first_slot: u8,
        second_owner: u64,
        second_slot: u8,
    },
    #[error("invalid saved Cell list: {reason}")]
    InvalidCellMembership { reason: String },
    #[error("saved current house {owner} is absent from the HouseClass registry")]
    InvalidCurrentHouse {
        owner: crate::sim::intern::InternedId,
    },
    #[error("invalid saved frame continuation: {reason}")]
    InvalidFrameContinuation { reason: &'static str },
    #[error("invalid saved multiplayer session: {reason}")]
    InvalidMultiplayerSession { reason: &'static str },
    #[error("saved game speed {speed} is not one a match can run at")]
    InvalidGameSpeed { speed: i32 },
    #[error("invalid saved control authority: {0}")]
    InvalidControlAuthority(#[from] crate::sim::control_authority::ControlGrantError),
    #[error("invalid saved factory-source Country reference: {reason}")]
    InvalidFactoryCountry { reason: &'static str },
    #[error("entity {object_id} is a live infantryman with the dying mark")]
    InvalidInfantryDyingMark { object_id: u64 },
    #[error("house {owner} has invalid serialized outcome state: {reason}")]
    InvalidHouseOutcomeState {
        owner: crate::sim::intern::InternedId,
        reason: &'static str,
    },
    #[error("house {owner} has invalid produced history: {reason}")]
    InvalidHouseProductionHistory {
        owner: crate::sim::intern::InternedId,
        reason: &'static str,
    },
    #[error("house {owner} has invalid native scenario name state: {reason}")]
    InvalidHouseScenarioName {
        owner: crate::sim::intern::InternedId,
        reason: &'static str,
    },
    #[error(
        "house {owner} saved Side index {side} is outside the loaded rules' {side_count} allocated Sides"
    )]
    InvalidHouseSide {
        owner: crate::sim::intern::InternedId,
        side: i32,
        side_count: usize,
    },
    #[error("{registry} contains reserved object id 0")]
    ReservedObjectId { registry: &'static str },
    #[error(
        "{registry} registry key {registry_id} does not match the object's serialized id {object_id}"
    )]
    ObjectIdentityMismatch {
        registry: &'static str,
        registry_id: u64,
        object_id: u64,
    },
    #[error("object id {object_id} is registered by both {first_registry} and {second_registry}")]
    DuplicateObjectIdentity {
        object_id: u64,
        first_registry: &'static str,
        second_registry: &'static str,
    },
    #[error("next object id {next_id} is not after the highest restored object id {highest_id}")]
    ObjectIdCounterBehind { next_id: u64, highest_id: u64 },
    #[error("LogicVector contains duplicate object id {object_id}")]
    DuplicateLogicIdentity { object_id: u64 },
    #[error("LogicVector object id {object_id} has no restored registry identity")]
    MissingLogicIdentity { object_id: u64 },
    #[error("DisplayClass object id {object_id} has no restored registry identity")]
    MissingDisplayIdentity { object_id: u64 },
    #[error("saved Terrain {object_id} references unresolved type {type_name}")]
    MissingTerrainType { object_id: u64, type_name: String },
    #[error(
        "this save is damaged and cannot be loaded: its saved {registry} {object_id} field {field} \
         names interned id {id}, which the save's own name table does not hold"
    )]
    UnknownInternedId {
        registry: &'static str,
        object_id: u64,
        field: &'static str,
        id: u32,
    },
    #[error(transparent)]
    UnknownSavedId(#[from] saved_ids::SavedIdError),
    #[error("live {registry} object id {object_id} is absent from LogicVector")]
    MissingRequiredLogicIdentity {
        registry: &'static str,
        object_id: u64,
    },
    #[error("inactive {registry} object id {object_id} remains in LogicVector")]
    InactiveLogicIdentity {
        registry: &'static str,
        object_id: u64,
    },
    #[error("runtime Smudge {object_id} has not completed constructor UnInit")]
    InvalidSmudgeLifetime { object_id: u64 },
    #[error("terminal {registry} object id {object_id} is absent from PendingDeleteList")]
    MissingDeferredDeleteIdentity {
        registry: &'static str,
        object_id: u64,
    },
    #[error("PendingDeleteList {registry} object id {object_id} remains in LogicVector")]
    DeferredDeleteLogicIdentity {
        registry: &'static str,
        object_id: u64,
    },
    #[error("PendingDeleteList {registry} identity {identity} has no restored owner")]
    UnresolvedDeferredDeleteTicket {
        registry: &'static str,
        identity: u64,
    },
    #[error("this save is damaged and cannot be loaded: {reason}")]
    InvalidTeamState { reason: &'static str },
    #[error("restored trigger runtime is inconsistent: {reason}")]
    InvalidTriggerRuntime { reason: String },
    #[error(
        "{source_registry} object {source_id} field {field} references missing {target_registry} object {target_id}"
    )]
    UnresolvedObjectReference {
        source_registry: &'static str,
        source_id: u64,
        field: &'static str,
        target_registry: &'static str,
        target_id: u64,
    },
    #[error(
        "carrier {carrier_id} has {passenger_count} passengers but {size_count} saved Size entries"
    )]
    PassengerSizeCountMismatch {
        carrier_id: u64,
        passenger_count: usize,
        size_count: usize,
    },
    #[error(
        "carrier {carrier_id} saved CargoTotalSize {saved_total}, but its ordered passenger Sizes produce {computed_total}"
    )]
    PassengerSizeTotalMismatch {
        carrier_id: u64,
        saved_total: i32,
        computed_total: i32,
    },
    #[error("snapshot restore requires the {component}")]
    MissingMapAuthorityComponent { component: &'static str },
    #[error(
        "snapshot overlay grid is {overlay_width}x{overlay_height}, but restored terrain is {terrain_width}x{terrain_height}"
    )]
    MapAuthorityDimensionMismatch {
        overlay_width: u16,
        overlay_height: u16,
        terrain_width: u16,
        terrain_height: u16,
    },
    #[error(
        "snapshot overlay grid storage has {found} cells, but its dimensions require {expected}"
    )]
    MapAuthorityCellStorageMismatch { expected: usize, found: usize },
    #[error(
        "snapshot retained wall-neighbor storage has {found} cells, but its dimensions require {expected}"
    )]
    RetainedWallNeighborStorageMismatch { expected: usize, found: usize },
    #[error("snapshot navigation could not be published from retained map authority")]
    NavigationAuthorityPublicationFailed,
    #[error("snapshot custom map continuation is invalid: {0}")]
    InvalidCustomMapContinuation(&'static str),
    #[error("snapshot terrain assets could not be prepared: {reason}")]
    TerrainAssetPreparationFailed { reason: String },
    #[error("snapshot real-cell bridge flags do not match restored CellClass allocation")]
    RealCellBridgeFlagAuthorityMismatch,
    #[error(
        "snapshot dynamic terrain cell ({rx},{ry}) is absent from restored CellClass allocation"
    )]
    DynamicTerrainCellMissing { rx: u16, ry: u16 },
}

/// Derived facts produced by the transactional map-authority restore seam.
#[derive(Debug)]
pub struct SnapshotMapRestoreOutput {
    pub occupied_overlays: Vec<crate::map::overlay::OverlayEntry>,
    pub native_tiberium_stats: crate::sim::ore_growth::NativeTiberiumRebuildStats,
}

/// Retail asset admission on restored live cells, before derived map publication.
/// The callback draws the candidate's Main and nothing else of it.
pub type SnapshotTerrainAssetPreparation<'a> = dyn FnMut(
        &mut crate::map::resolved_terrain::ResolvedTerrainGrid,
        &mut crate::sim::rng::SimRng,
        i32,
    ) -> Result<(), String>
    + 'a;

/// Incoming Cell values and their theater assets at the player-file boundary.
pub enum PlayerSaveCells<'borrow, 'assets> {
    Saved {
        land: crate::map::resolved_terrain::SavedCellLandValues,
        prepare_assets: &'borrow mut SnapshotTerrainAssetPreparation<'assets>,
    },
    /// A synthetic fixture with no saved resource record or live Cell values.
    #[cfg(any(test, feature = "test-support"))]
    FixtureBaseline,
}

impl Simulation {
    /// Capture optional custom-session continuation state for the snapshot wire envelope.
    pub fn capture_snapshot_continuation(
        &self,
    ) -> Option<SnapshotContinuation<&[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>> {
        retains_snapshot_continuation(&self.session).then(|| self.checkpoint_continuation())
    }

    fn checkpoint_continuation(
        &self,
    ) -> SnapshotContinuation<&[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]> {
        SnapshotContinuation {
            zone_levels: self
                .map
                .zone_grid
                .as_ref()
                .map(|zones| zones.saved_hierarchy()),
            fallback_cell: effective_shared_cell_dummy(
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
            )
            .saved_continuation(),
            raw_occupation: self.substrate.raw_cell_occupation.saved_fallback_cell(),
            reservation_mask: self.substrate.base_reservations.dummy_mask(),
            kamikaze_timer: self.kamikaze.saved_continuation_timer(),
        }
    }

    /// Apply stock post-deserialize RNG resets when this session does not retain
    /// a custom snapshot continuation.
    pub fn reseed_rngs_for_stock_load(&mut self) {
        if !retains_snapshot_continuation(&self.session) {
            // Retail reads the saved scenario RNG, then immediately reseeds it;
            // mapgen starts at seed 0 until the live process cursor is bound
            // during player-load admission.
            self.scenario_rng = crate::sim::rng::SimRng::new(0);
            self.mapgen_rng = crate::sim::rng::SimRng::new(0);
        }
    }

    /// Validate extension projectile paths, continuation presence, and RNG
    /// checkpoints on a freshly decoded snapshot, and reset stock planning state.
    pub fn check_admitted_snapshot(
        &mut self,
        has_continuation: bool,
    ) -> Result<(), AdmittedSnapshotCheckError> {
        if !self.ext_modules.valid_saved_projectile_paths() {
            return Err(AdmittedSnapshotCheckError::InvalidModuleProjectilePath);
        }
        let retain_continuation = retains_snapshot_continuation(&self.session);
        if retain_continuation != has_continuation {
            return Err(AdmittedSnapshotCheckError::InvalidContinuation);
        }
        if retain_continuation {
            if !self.scenario_rng.valid_checkpoint() || !self.mapgen_rng.valid_checkpoint() {
                return Err(AdmittedSnapshotCheckError::InvalidRandomCursor);
            }
        } else {
            self.reset_planning_after_player_load();
        }
        Ok(())
    }

    /// Whether any restored factory currently holds a commander-ordered product.
    pub fn has_commander_ordered_factory(&self) -> bool {
        self.production
            .factories()
            .holders_insertion_ordered()
            .any(|(_, factory)| {
                factory
                    .object()
                    .is_some_and(|object| object.commander_order)
            })
    }

    /// Whether any restored building currently holds a derelict power latch.
    pub fn has_derelict_building(&self) -> bool {
        self.substrate
            .entities
            .iter_sorted()
            .any(|(_, entity)| entity.building.building_online.is_derelict())
    }

    /// Mark the first structure in this simulation offline and derelict for migration tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_first_structure_derelict_for_test(&mut self) {
        let id = self
            .substrate
            .entities
            .iter_sorted()
            .find(|(_, entity)| {
                entity.category().is_structure()
            })
            .map(|(id, _)| id)
            .expect("simulation has a structure");
        let factory = self.substrate.entities.get_mut_for_test(id).unwrap();
        factory.set_building_online_for_test(false);
        factory.building.building_online.mark_derelict_if_offline();
    }

    /// Complete the player-load restoration sequence on a decoded simulation,
    /// its manager tables, and optional continuation state.
    pub fn restore_player_world_state(
        self,
        manager_stores: ManagerStores,
        continuation: Option<SnapshotContinuation<[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>>,
        process: crate::sim::world::SnapshotProcessState<'_>,
        rules: &crate::rules::ruleset::RuleSet,
        terrain_template: crate::map::resolved_terrain::ResolvedTerrainGrid,
        terrain_speed_config: crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
        cells: PlayerSaveCells<'_, '_>,
    ) -> Result<(Simulation, SnapshotMapRestoreOutput), SnapshotRestoreError> {
        self.restore_world(
            manager_stores,
            continuation,
            Some((process, cells)),
            rules,
            terrain_template,
            terrain_speed_config,
        )
    }

    fn restore_world(
        mut self,
        manager_stores: ManagerStores,
        continuation: Option<SnapshotContinuation<[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>>,
        player: Option<(
            crate::sim::world::SnapshotProcessState<'_>,
            PlayerSaveCells<'_, '_>,
        )>,
        rules: &crate::rules::ruleset::RuleSet,
        terrain_template: crate::map::resolved_terrain::ResolvedTerrainGrid,
        terrain_speed_config: crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
    ) -> Result<(Simulation, SnapshotMapRestoreOutput), SnapshotRestoreError> {
        let overlay_registry = rules.overlay_registry();
        self.validate_saved_interned_ids()?;
        let interned = self.interner.len();
        saved_ids::check_saved_interned_ids(&continuation, interned)?;
        saved_ids::check_saved_interned_ids(&manager_stores, interned)?;
        manager_stores.install(&mut self);
        let cells = player.map(|(process, cells)| {
            retain_process_state_for_load(
                &mut self.substrate.raw_cell_occupation,
                &mut self.session,
                &mut self.main_rng,
                &mut self.mapgen_rng,
                &mut self.map.resolved_terrain,
                &mut self.map.shared_cell_dummy,
                process,
            );
            cells
        });
        let retain_continuation = cells.is_none() || retains_snapshot_continuation(&self.session);
        if retain_continuation != continuation.is_some() {
            return Err(SnapshotRestoreError::InvalidCustomMapContinuation(
                "presence differs from the saved scenario rules and authority",
            ));
        }
        bind_shared_cell_dummy(
            &mut self.map.resolved_terrain,
            &mut self.map.shared_cell_dummy,
            crate::map::resolved_terrain::SharedCellDummy::fresh(),
        );
        if !retain_continuation {
            reconstruct_cellclass_dummy_for_map_resize(
                &mut self.substrate.raw_cell_occupation,
                &mut self.substrate.base_reservations,
                self.map.resolved_terrain.as_ref(),
                &self.map.shared_cell_dummy,
                &mut self.trigger_runtime,
            );
            restore_object_timers_after_player_load(
                &mut self.substrate,
                self.session.binary_frame(),
            );
        }
        validate_ares_state_for_load(
            &self.substrate.entities,
            &self.super_weapons,
            &self.unit_deliveries,
            rules.ares(),
        )?;
        self.validate_side_registry_for_load(rules)?;
        self.restore_snapshot_references(retain_continuation)?;
        self.validate_restored_factory_state(rules)?;
        self.rebuild_caches_after_load(terrain_template, terrain_speed_config, rules);

        let map_restore = match cells {
            None => {
                self.restore_map_authority_after_load(rules, overlay_registry, None, None, true)?
            }
            Some(PlayerSaveCells::Saved {
                land,
                prepare_assets,
            }) => self.restore_map_authority_after_user_load(
                rules,
                overlay_registry,
                Some(prepare_assets),
                land,
            )?,
            #[cfg(any(test, feature = "test-support"))]
            Some(PlayerSaveCells::FixtureBaseline) => {
                self.restore_map_authority_after_snapshot_load(rules, overlay_registry, None)?
            }
        };
        self.radiation
            .adopt_stock_fields_for_phobos(rules, self.map.resolved_terrain.as_ref());
        intern_rule_type_ids(&mut self.interner, rules);
        self.resolve_type_handles(rules);
        rebuild_lighting_sources_after_load(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.lighting_sources,
            rules,
        );
        if !retain_continuation {
            reinitialize_lighting_after_user_load(
                &mut self.session,
                &mut self.lighting_sources,
                &self.lightning_storm,
                &self.psychic_dominator,
            );
            refresh_animated_tiberium_after_load(
                &mut self.substrate.anims,
                &self.interner,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                rules,
                overlay_registry,
            )?;
        }
        self.admit_unmapped_module_seats(rules);
        if let Some(continuation) = continuation {
            continuation.restore(&mut self)?;
        }
        self.rebuild_raw_infantry_counts();
        self.restore_presented_damage_smoke_after_load(rules);

        Ok((self, map_restore))
    }

    /// Internal test/fixture roundtrip through `save_codec` + manager stores
    /// without depending on the outer `GameSnapshot` envelope crate.
    #[cfg(any(test, feature = "test-support"))]
    pub fn roundtrip_simulation_for_test(&self) -> Simulation {
        #[derive(Serialize)]
        struct WireRef<'a> {
            sim: &'a Simulation,
            manager_stores: ManagerStoresRef<'a>,
        }
        #[derive(Deserialize)]
        struct WireOwned {
            sim: Simulation,
            manager_stores: ManagerStores,
        }
        let bytes = crate::util::save_codec::serialize(&WireRef {
            sim: self,
            manager_stores: ManagerStoresRef::capture(self),
        })
        .expect("serialize simulation fixture");
        let mut owned: WireOwned =
            crate::util::save_codec::deserialize(&bytes).expect("deserialize simulation fixture");
        owned.sim.reseed_rngs_for_stock_load();
        owned.manager_stores.install_decoded(&mut owned.sim);
        owned.sim
    }

    /// Restore a decoded bridge-evidence snapshot against a live scenario's
    /// process state and pristine terrain grid.
    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_bridge_evidence_snapshot_for_test(
        &mut self,
        live: &Simulation,
        pristine: crate::map::resolved_terrain::ResolvedTerrainGrid,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        retain_process_state_for_load(
            &mut self.substrate.raw_cell_occupation,
            &mut self.session,
            &mut self.main_rng,
            &mut self.mapgen_rng,
            &mut self.map.resolved_terrain,
            &mut self.map.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(live),
        );
        self.bind_shared_cell_dummy(crate::map::resolved_terrain::SharedCellDummy::fresh());
        reconstruct_cellclass_dummy_for_map_resize(
            &mut self.substrate.raw_cell_occupation,
            &mut self.substrate.base_reservations,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            &mut self.trigger_runtime,
        );
        self.restore_after_snapshot_load().unwrap();
        self.rebuild_caches_after_load(pristine, *live.terrain_speed_config(), rules);
        self.restore_map_authority_after_snapshot_load(rules, rules.overlay_registry(), None)
            .unwrap();
        self.resolve_type_handles(rules);
        rebuild_lighting_sources_after_load(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.lighting_sources,
            rules,
        );
    }

    /// Align an unsaved reference [`Simulation`] with the stock player-load
    /// boundary resets (Scenario RNG to seed 0, active planning cleared,
    /// per-entity load-time audio/timer resets, kamikaze timer, and tiberium
    /// growth queues rebuilt) without mutating the untouched restored
    /// simulation under test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn align_reference_for_stock_player_load_for_test(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        assert!(
            !retains_snapshot_continuation(&self.session),
            "stock player-load reference alignment applies only to stock sessions"
        );
        let frame = self.session.binary_frame();
        self.scenario_rng = crate::sim::rng::SimRng::new(0);
        self.reset_planning_after_player_load();
        restore_object_timers_after_player_load(&mut self.substrate, frame);
        for id in self.substrate.entities.keys_sorted() {
            self.substrate.restore_move_sound_state_after_load(id);
            if let Some((entity, parasite)) =
                self.substrate.entities.with_entity_and_parasite(id)
            {
                simulation_restore::clear_transient_orders_after_load(entity);
                if !parasite.is_unlinked() {
                    parasite.restart_timers_after_load(frame);
                }
            }
        }
        self.kamikaze.restart_after_load(frame);
        simulation_restore::rebuild_native_tiberium_queues_after_snapshot_load(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            frame,
            rules,
            rules.overlay_registry(),
        )
        .expect("rebuild tiberium queues for stock load reference alignment");
    }

    /// Capture the six manager stores for external snapshot-crate tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn manager_stores_for_test(&self) -> ManagerStores {
        ManagerStores::capture(self)
    }
}

/// One entity carrying a record in each of the six manager stores, shared by
/// manager-store and snapshot tests.
#[cfg(any(test, feature = "test-support"))]
pub fn manager_state_fixture_for_test() -> (Simulation, u64) {
    use crate::sim::bomb::Bomb;
    use crate::sim::capture_manager::CaptureManagerState;
    use crate::sim::cloak_disguise::CloakRuntime;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::miner::{Miner, MinerConfig, MinerKind};
    use crate::sim::slave_manager::SlaveManager;
    use crate::sim::spawn_manager::SpawnManagerState;

    let mut sim = Simulation::new();
    let house = sim.intern("Americans");
    let slave_type = sim.intern("SLAV");
    let spawn_type = sim.intern("HORNET");
    let id = sim.substrate.allocate_stable_id();
    let mut entity = GameEntity::test_default(id, "SMIN", "Americans", 4, 5);
    let miner = Miner::new(MinerKind::War, &MinerConfig::default(), 40);
    entity.install_cloak(Some(Box::new(CloakRuntime::new(0))));
    sim.substrate.entities.insert(entity);
    sim.substrate.entities.set_capture_manager_for_test(
        id,
        Some(CaptureManagerState::with_victims_for_test(3, false, &[])),
    );
    sim.substrate.install_miner_record(id, miner);
    sim.substrate
        .spawn_managers
        .install(id, SpawnManagerState::for_test(spawn_type, Vec::new()));
    sim.substrate
        .install_slave_manager_record(id, SlaveManager::new(slave_type, [None, None], 500, 25, 7));
    sim.bombs
        .insert_for_test(id, Bomb::for_test(Some(id), house, 5, 50));
    adopt_manager_caches_for_test(&mut sim);
    (sim, id)
}

/// Seed a legacy-format entity carrying all six manager caches on `sim` for
/// save-migration tests.
#[cfg(any(test, feature = "test-support"))]
pub fn seed_legacy_manager_entity_for_test(sim: &mut Simulation) -> u64 {
    use crate::sim::bomb::Bomb;
    use crate::sim::capture_manager::CaptureManagerState;
    use crate::sim::cloak_disguise::CloakRuntime;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::miner::{Miner, MinerConfig, MinerKind};
    use crate::sim::slave_manager::SlaveManager;
    use crate::sim::spawn_manager::SpawnManagerState;

    let id = sim.substrate.allocate_stable_id();
    let house = sim.interner.intern("Americans");
    let slave_type = sim.interner.intern("SLAV");
    let spawn_type = sim.interner.intern("HORNET");
    let mut entity = GameEntity::test_default(id, "SMIN", "Americans", 4, 5);
    let mut miner = Miner::new(MinerKind::War, &MinerConfig::default(), 40);
    miner.set_unload_active_for_test(true);
    entity.seed_legacy_miner_for_test(miner.clone());
    let bomb = Bomb::for_test(Some(id), house, 5, 50);
    entity.seed_legacy_bomb_for_test(bomb.clone());
    sim.bombs.insert_for_test(id, bomb);
    let spawn = SpawnManagerState::for_test(spawn_type, Vec::new());
    entity.seed_legacy_spawn_for_test(spawn.clone());
    let manager = SlaveManager::new(slave_type, [None, None], 500, 25, 7);
    entity.seed_legacy_slave_for_test(manager.clone());
    entity.install_cloak(Some(Box::new(CloakRuntime::new(0))));
    sim.substrate.entities.insert(entity);
    sim.substrate.entities.set_capture_manager_for_test(
        id,
        Some(CaptureManagerState::with_victims_for_test(3, false, &[])),
    );
    sim.substrate.install_miner_record(id, miner);
    sim.substrate.spawn_managers.install(id, spawn);
    sim.substrate.install_slave_manager_record(id, manager);
    id
}

/// Insert a minimal legacy-migration test entity, optionally seeded with an
/// old-layout bomb cache.
#[cfg(any(test, feature = "test-support"))]
pub fn add_legacy_test_entity_for_test(sim: &mut Simulation, with_bomb: bool) -> u64 {
    use crate::sim::bomb::Bomb;
    use crate::sim::game_entity::GameEntity;

    let owner = sim.intern("Americans");
    let type_ref = sim.intern("SMIN");
    let id = sim.substrate.allocate_stable_id();
    let mut entity = GameEntity::test_default(id, "SMIN", "Americans", 1, 1);
    entity.set_type_ref_for_test(type_ref);
    entity.set_owner_for_test(owner);
    if with_bomb {
        entity.seed_legacy_bomb_for_test(Bomb::for_test(Some(id), owner, 5, 50));
    }
    sim.substrate.entities.insert(entity);
    id
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "snapshot/tests"]
mod tests {
    use crate::map::resolved_terrain::ResolvedTerrainGrid;
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::pathfinding::PathGrid;
    use crate::sim::pathfinding::zone_map::ZoneGrid;
    use crate::sim::snapshot::{
        GameSnapshot, PlayerSaveCells, SnapshotRestoreError, snapshot_layout,
    };
    use crate::sim::world::Simulation;
    use crate::util::save_codec;
    use std::collections::BTreeSet;

    #[test]
    fn borrowed_manager_rows_are_the_ordered_tables_and_install_only_on_admitted_owners() {
        use super::{ManagerStores, ManagerStoresRef};
        use crate::sim::cloak_disguise::CloakRuntime;
        use crate::sim::game_entity::GameEntity;
        crate::test_fixture::on_game_stack(|| {
            let (mut sim, first) = crate::sim::snapshot_restore::manager_state_fixture_for_test();
            let actors = &mut sim.substrate.entities;
            let source = actors.capture_manager(first).unwrap().clone();
            for id in [400, 7, 90] {
                let mut actor = GameEntity::test_default(id, "MTNK", "Americans", 5, 6);
                actor.install_cloak(Some(Box::new(CloakRuntime::new(id as i32))));
                actors.insert(actor);
                actors.set_capture_manager_for_test(id, Some(source.clone()));
            }
            actors.remove(7).unwrap();
            let stored = actors.capture_manager(90).unwrap();
            assert!(std::ptr::eq(stored, actors.capture_manager(90).unwrap()));

            let borrowed = ManagerStoresRef::capture(&sim);
            let records = ManagerStores::capture(&sim);
            assert_eq!(
                records.cloaks().keys().copied().collect::<Vec<_>>(),
                [first, 90, 400]
            );
            assert_eq!(
                save_codec::serialize(&borrowed).unwrap(),
                save_codec::serialize(&records).unwrap()
            );

            sim.substrate.entities.remove(90).unwrap();
            ManagerStores::default().install(&mut sim);
            assert!(sim.substrate.entities.capture_manager(400).is_none());
            assert!(sim.substrate.entities.cloak(first).is_none());
            records.install(&mut sim);
            records.install(&mut sim);
            let restored = ManagerStores::capture(&sim);
            assert_eq!(restored.cloaks().len(), 2);
            assert_eq!(restored.capture_managers().len(), 2);
            for id in [first, 400] {
                assert_eq!(restored.cloaks()[&id], records.cloaks()[&id]);
                assert_eq!(
                    restored.capture_managers()[&id],
                    records.capture_managers()[&id]
                );
            }
        });
    }

    fn flat_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(
            width,
            height,
            crate::map::resolved_terrain::test_clear_cell,
        )
    }

    fn assert_zone_grids_equivalent(a: &ZoneGrid, b: &ZoneGrid) {
        assert_eq!(a.width(), b.width());
        assert_eq!(a.height(), b.height());
        for &mz in MovementZone::all_ground() {
            let map_a = a.map_for(mz).expect("zone map exists for movement zone");
            let map_b = b.map_for(mz).expect("zone map exists for movement zone");
            let hierarchy_a = a.hierarchy_for(mz).expect("native hierarchy");
            let hierarchy_b = b.hierarchy_for(mz).expect("restored native hierarchy");
            for level in 0..3 {
                let graph_a = hierarchy_a.level(level).unwrap();
                let graph_b = hierarchy_b.level(level).unwrap();
                assert_eq!(graph_a.record_slot_count(), graph_b.record_slot_count());
                for slot in 0..graph_a.record_slot_count() {
                    let zone = crate::sim::pathfinding::zone_map::ZoneId::try_from(slot).unwrap();
                    assert_eq!(graph_a.record(zone), graph_b.record(zone));
                    assert_eq!(graph_a.edges(zone), graph_b.edges(zone));
                }
            }
            assert_eq!(map_a.zone_count(), map_b.zone_count());
            for y in 0..a.height() {
                for x in 0..a.width() {
                    assert_eq!(
                        map_a.zone_at(x, y, MovementLayer::Ground),
                        map_b.zone_at(x, y, MovementLayer::Ground),
                        "ground zone mismatch for {mz:?} at ({x},{y})"
                    );
                    assert_eq!(
                        map_a.zone_at(x, y, MovementLayer::Bridge),
                        map_b.zone_at(x, y, MovementLayer::Bridge),
                        "bridge zone mismatch for {mz:?} at ({x},{y})"
                    );
                }
            }
        }
    }

    mod house_state_tests;
    mod lifecycle_and_occupancy_tests;
    mod map_restore_tests;
    mod object_state_tests;
    mod references_tests;
}

impl SnapshotContinuation<[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]> {
    pub fn restore(self, sim: &mut Simulation) -> Result<(), SnapshotRestoreError> {
        use SnapshotRestoreError::InvalidCustomMapContinuation;

        match (sim.map.zone_grid.as_mut(), self.zone_levels) {
            (Some(zones), Some(levels)) => zones
                .restore_saved_hierarchy(levels)
                .map_err(InvalidCustomMapContinuation)?,
            (None, None) => {}
            _ => {
                return Err(InvalidCustomMapContinuation(
                    "zone history is missing or unexpected",
                ));
            }
        }
        let terrain = sim
            .map
            .resolved_terrain
            .as_ref()
            .ok_or(InvalidCustomMapContinuation("bound map terrain is missing"))?;
        effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        )
        .restore_saved_continuation(self.fallback_cell, terrain)
        .map_err(InvalidCustomMapContinuation)?;
        sim.substrate
            .raw_cell_occupation
            .restore_saved_fallback_cell(self.raw_occupation, |house| {
                sim.houses.contains_key(house)
            })
            .map_err(InvalidCustomMapContinuation)?;
        sim.substrate
            .base_reservations
            .restore_saved_dummy_mask(self.reservation_mask);
        sim.kamikaze.restore_continuation_timer(self.kamikaze_timer);
        Ok(())
    }
}
