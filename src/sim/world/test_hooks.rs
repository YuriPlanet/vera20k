//! Hooks for tests above this crate (the team scripts' among them), which
//! reach the world only through its public API: one call each for steps the
//! world's own tests take field by field.

use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::HouseController;
use crate::sim::intern::InternedId;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::UninitContext;

use super::Simulation;

impl Simulation {
    /// Runs this world's VERA AI commanders idle on purpose, as a test above
    /// this crate without the commander driver does: a commander without the
    /// driver is reported and logged, and a debug build does not stop. A world
    /// read from a save starts without it.
    pub fn run_commanders_idle_for_test(&mut self) {
        self.commander_driver.run_idle_for_test();
    }

    /// Runs this world's teams without the scripts on purpose, as a driverless
    /// test scene does: team work is reported and logged, and a debug build
    /// does not stop.
    pub fn run_teams_without_scripts_for_test(&mut self) {
        if let Some(teams) = self
            .team_script_vm
            .as_any_mut()
            .downcast_mut::<crate::sim::teams::DormantTeams>()
        {
            teams.run_without_scripts_for_test();
        }
    }

    /// `owner`'s player hands their House to `controller`, without a frame.
    pub fn hand_house_over_for_test(
        &mut self,
        owner: InternedId,
        controller: HouseController,
        rules: &RuleSet,
    ) -> bool {
        self.hand_house_over(
            owner,
            owner,
            controller,
            rules,
            &mut super::FrameEffects::default(),
        )
    }

    pub fn trigger_runtime_mut_for_test(&mut self) -> &mut TriggerRuntime {
        &mut self.trigger_runtime
    }

    pub fn shared_cell_dummy_for_test(&self) -> &SharedCellDummy {
        &self.map.shared_cell_dummy
    }

    pub fn planning_json_for_test(&self) -> serde_json::Value {
        serde_json::to_value(&self.planning).expect("planning state serializes to JSON")
    }

    pub fn lifecycle_outputs_debug_for_test(&self) -> String {
        format!("{:?}", self.lifecycle_outputs)
    }

    pub fn retain_process_state_for_load_for_test(&mut self, live: &Simulation) {
        super::sim_state_access::retain_process_state_for_load(
            &mut self.substrate.raw_cell_occupation,
            &mut self.session,
            &mut self.main_rng,
            &mut self.mapgen_rng,
            &mut self.map.resolved_terrain,
            &mut self.map.shared_cell_dummy,
            super::SnapshotProcessState::Live(live),
        );
    }

    pub fn capture_manager_update_for_test(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlays: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut super::FrameEffects<'_>,
    ) {
        self.capture_manager_update(id, rules, overlays, effects);
    }

    pub fn mission_ready_to_commence_for_test(&self, id: u64, rules: &RuleSet) -> bool {
        crate::sim::mission::authority::mission_ready_to_commence(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        )
    }

    /// [`crate::sim::aircraft::remove_aircraft_off_map`] for aircraft `id`.
    /// Its follow-up calls wait for the caller.
    pub fn remove_aircraft_off_map_for_test(&mut self, id: u64, rules: &RuleSet) -> bool {
        crate::sim::aircraft::remove_aircraft_off_map(
            self.playfield_bounds,
            self.playfield_size_height,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &*self.team_script_vm,
            self.map.resolved_terrain.as_ref(),
            id,
            rules,
        )
    }

    /// [`crate::sim::aircraft::aircraft_may_leave_map`] for aircraft `id`.
    pub fn aircraft_may_leave_map_for_test(&self, id: u64) -> bool {
        crate::sim::aircraft::aircraft_may_leave_map(
            self.playfield_bounds,
            &self.substrate.entities,
            &self.terrain_objects,
            &self.session,
            &*self.team_script_vm,
            self.map.resolved_terrain.as_ref(),
            id,
        )
    }

    /// The base defense response of building `victim_id` to `attacker_id`
    /// ([`crate::sim::combat::base_defense_response`]), without the
    /// receiver's call site. Its follow-up calls wait for the caller.
    pub fn respond_to_base_attack_for_test(
        &mut self,
        rules: &RuleSet,
        victim_id: u64,
        attacker_id: u64,
    ) {
        crate::sim::combat::base_defense_response::respond_to_base_attack(
            self.playfield_bounds,
            self.playfield_size_height,
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.bombs,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &mut *self.team_script_vm,
            &self.houses,
            &self.map,
            &self.power_states,
            &mut self.trigger_runtime,
            &self.ext_modules,
            rules,
            victim_id,
            attacker_id,
        );
    }

    /// [`crate::sim::teams::suspend_teams_for_base_defense`] for `owner`.
    /// Its follow-up calls wait for the caller.
    pub fn suspend_teams_for_base_defense_for_test(
        &mut self,
        owner: InternedId,
        priority: i32,
        duration: i32,
    ) {
        crate::sim::teams::suspend_teams_for_base_defense(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.session,
            &self.object_placement_scope,
            &mut *self.team_script_vm,
            &self.houses,
            &mut self.trigger_runtime,
            owner,
            priority,
            duration,
        );
    }

    /// The scenario's first sight walk ([`super::initialize_scenario_sight`]).
    pub fn initialize_scenario_sight_for_test(&mut self, context: UninitContext<'_>) {
        super::initialize_scenario_sight(
            self.playfield_bounds,
            self.playfield_size_height,
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.fog,
            &self.house_alliances,
            &mut self.houses,
            &self.reveal_viewers,
            &self.map.path_grid,
            &self.map.resolved_terrain,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            context,
        );
    }

    /// The map's `[CellTags]`
    /// ([`crate::sim::trigger_runtime::install_authored_cell_trigger_tags`]).
    pub fn install_authored_cell_trigger_tags_for_test(
        &mut self,
        map: &crate::map::map_file::MapFile,
    ) {
        crate::sim::trigger_runtime::install_authored_cell_trigger_tags(
            &self.session,
            &mut self.scenario_rng,
            &self.map.resolved_terrain,
            &mut self.trigger_runtime,
            map,
        );
    }

    /// The owners a trigger event's test reads, with the triggers to write.
    #[allow(
        clippy::type_complexity,
        reason = "the owners a trigger event reads, as its production caller passes them"
    )]
    pub(crate) fn trigger_event_owners_for_test(
        &mut self,
    ) -> (
        &crate::sim::entity_store::EntityStore,
        &crate::sim::intern::StringInterner,
        &crate::sim::scenario_session::ScenarioSession,
        &dyn crate::sim::teams::TeamRoster,
        &crate::sim::houses::Houses,
        Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        &crate::sim::power_system::PowerStates,
        &mut TriggerRuntime,
    ) {
        (
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &*self.team_script_vm,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.power_states,
            &mut self.trigger_runtime,
        )
    }

    /// [`crate::sim::world::lifecycle::register_open_topped_passenger`]: an
    /// open-topped transport's passenger joins the object pass.
    pub fn register_open_topped_passenger_for_test(&mut self, id: u64) -> bool {
        super::lifecycle::register_open_topped_passenger(
            &mut self.substrate,
            &mut self.lifecycle_test_events,
            id,
        )
    }

    /// Answers the batched target scans took so far.
    pub fn batched_scans_used_for_test(&self) -> usize {
        crate::sim::world::techno_ai::batched_scans_used(self.scan_batch.as_ref())
    }

    pub fn raw_cell_occupation_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::occupancy::RawCellOccupationGrid {
        &mut self.substrate.raw_cell_occupation
    }

    /// Recalculate one overlay cell into the terrain, as gamemd's
    /// `CellClass::RecalcAttributes` does after an overlay changes.
    pub fn recalculate_overlay_cell_for_test(
        &mut self,
        cell: (u16, u16),
        registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) {
        let grid = self.map.overlay_grid.as_mut().expect("an overlay grid");
        let terrain = self
            .map
            .resolved_terrain
            .as_mut()
            .expect("a resolved terrain");
        grid.recalculate_runtime_cell(terrain, registry, cell);
    }

    /// [`crate::sim::tesla_charging::acquire_adjacent_tesla_coil`] over this
    /// world; follow-ups are left to the caller.
    pub fn acquire_adjacent_tesla_coil_for_test(&mut self, id: u64, rules: &RuleSet) -> bool {
        crate::sim::tesla_charging::acquire_adjacent_tesla_coil(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            self.map.overlay_grid.as_ref(),
            id,
            rules,
        )
    }

    /// The refinery-dock oracles' map: 33x33 clear cells with native zones,
    /// bounds and a passable path grid, with `edit` applied to the cells
    /// before the path grid, zones and bridge state are derived from them.
    pub fn dock_oracle_world_for_test(
        rules: &RuleSet,
        ini: &crate::rules::ini_parser::IniFile,
        edit: impl FnOnce(&mut crate::map::resolved_terrain::ResolvedTerrainGrid),
    ) -> Self {
        let mut terrain = crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
            33,
            33,
            (0..33)
                .flat_map(|y| {
                    (0..33).map(move |x| {
                        super::lifecycle_tests::common_raw_terrain_cell(x, y, 0, false)
                    })
                })
                .collect(),
        );
        // The scenes' native map is Clear: the Recalc(-1) a Mark runs keeps it.
        crate::map::resolved_terrain::install_clear_test_catalog(&mut terrain, 0);
        let terrain_rules = crate::rules::terrain_rules::TerrainRules::from_ini(ini);
        let costs = terrain_rules
            .semantics_for_land_type(0)
            .unwrap()
            .speed_costs;
        for y in 0..33 {
            for x in 0..33 {
                let c = terrain.cell_mut_for_test(x, y).unwrap();
                c.speed_costs = costs;
                c.base_speed_costs = costs;
            }
        }
        edit(&mut terrain);
        // Map width 12: every cell the rows use (x + y > 12, y - x < 12) is
        // inside the playfield diamond.
        let bounds =
            crate::map::playfield::PlayfieldBounds::from_normalized_local_size(12, 0, 0, 32, 32);
        let bridges =
            crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain_with_map_size(
                &terrain,
                true,
                300,
                (32, 32),
            );
        let path = crate::sim::pathfinding::PathGrid::from_resolved_terrain(&terrain);
        let zones = crate::sim::pathfinding::zone_map::ZoneGrid::build_with_native_map_context(
            &path,
            &terrain,
            bridges.endpoint_records(),
            Some((32, 32)),
            Some(bounds),
        );
        assert!(
            zones
                .hierarchy_for(crate::rules::locomotor_type::MovementZone::Normal)
                .is_some()
        );
        let mut sim = Self::with_seed(31);
        super::sim_construction::intern_rule_type_ids(&mut sim.interner, rules);
        super::sim_construction::resolve_type_handles(
            &mut sim.interner,
            &mut sim.rule_handles,
            rules,
        );
        sim.playfield_bounds = Some(bounds);
        sim.playfield_size_height = Some(32);
        sim.session.set_map_width_for_test(33);
        sim.session.set_map_height_for_test(33);
        sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(33, 33));
        sim.map.bridge_state = Some(bridges);
        sim.map.zone_grid = Some(zones.into());
        sim.map.path_grid = Some(std::sync::Arc::new(path));
        super::sim_state_access::install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.map.resolved_terrain,
            &mut sim.map.shared_cell_dummy,
            &mut sim.map.real_cell_bridge_flags_0x1180,
            &mut sim.map.dynamic_terrain_cells,
            &mut sim.map.ice_cracks,
            terrain,
        );
        sim
    }

    /// Whether `id` is a civilian a Fly evacuation or an Aircraft DOCK_NOW
    /// takes (`FUN_00413CD0`).
    pub fn is_evacuation_civilian_for_test(&self, id: u64, rules: &RuleSet) -> bool {
        super::world_spawn::is_evacuation_civilian(
            &self.substrate.entities,
            &self.interner,
            id,
            rules,
        )
    }

    pub fn sound_events_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent> {
        &mut self.sound_events
    }

    /// Whether object `stable_id` stands inside the playfield the way
    /// MapClass mode 1 asks it; `None` without map bounds or the object.
    pub fn playfield_membership_mode_one_for_test(&self, stable_id: u64) -> Option<bool> {
        super::playfield_membership::entity_playfield_membership_mode_one(
            self.playfield_bounds,
            &self.substrate.entities,
            stable_id,
            self.map.resolved_terrain.as_ref(),
        )
    }

    /// Attach the TagType named `name` to object `object`, as a map's
    /// object entry does.
    pub fn attach_object_trigger_tag_for_test(&mut self, object: u64, name: Option<&str>) {
        crate::sim::trigger_runtime::attach_object_trigger_tag(
            &self.session,
            &mut self.scenario_rng,
            &mut self.trigger_runtime,
            object,
            name,
        );
    }

    /// Drop the queued deferred deletions.
    pub fn clear_pending_delete_for_test(&mut self) {
        self.substrate.pending_delete.clear_for_test();
    }

    /// Borrow disjoint read views of the world's owners for external test suites
    /// (`vera20k-sim-scenario-tests`, etc.) without opening `Simulation`'s fields.
    pub fn test_parts(&self) -> SimTestParts<'_> {
        SimTestParts {
            active_wave_links: &self.active_wave_links,
            alpha_shapes: &self.alpha_shapes,
            ares_firestorm: &self.ares_firestorm,
            ares_tunnels: &self.ares_tunnels,
            bombs: &self.bombs,
            building_upgrade_art_names: &self.building_upgrade_art_names,
            debug_tools: &self.debug_tools,
            dirty_cells: &self.dirty_cells,
            effect_anims: &self.effect_anims,
            expiry_listeners: &self.expiry_listeners,
            fire_events: &self.fire_events,
            fog: &self.fog,
            house_alliances: &self.house_alliances,
            houses: &self.houses,
            interner: &self.interner,
            lifecycle_test_events: &self.lifecycle_test_events,
            lighting_sources: &self.lighting_sources,
            lightning_storm: &self.lightning_storm,
            load_objects: &self.load_objects,
            main_rng: &self.main_rng,
            map: self.map.test_parts(),
            world_map: &self.map,
            mapgen_rng: &self.mapgen_rng,
            native_unique_ids: &self.native_unique_ids,
            object_placement_scope: &self.object_placement_scope,
            ore_growth_config: &self.ore_growth_config,
            ore_growth_state: &self.ore_growth_state,
            path_batch: &self.path_batch,
            power_states: &self.power_states,
            production: &self.production,
            projectiles: &self.projectiles,
            radiation: &self.radiation,
            receiver_fixture: &self.receiver_fixture,
            reveal_viewers: &self.reveal_viewers,
            scan_batch: &self.scan_batch,
            scenario_rng: &self.scenario_rng,
            session: &self.session,
            sound_events: &self.sound_events,
            substrate: self.substrate.test_parts(),
            object_substrate: &self.substrate,
            super_weapons: &self.super_weapons,
            team_script_vm: &*self.team_script_vm,
            terrain_objects: &self.terrain_objects,
            trigger_runtime: &self.trigger_runtime,
            waves: &self.waves,
        }
    }

    /// Whether the Phobos limbo hooks count a Limbo or Unlimbo now.
    pub fn phobos_limbo_hooks_on_for_test(&self) -> bool {
        self.substrate.phobos_limbo_control.counts_limbo_for_test()
    }

    /// Borrow disjoint mutable views of the world's owners for external test suites
    /// (`vera20k-sim-scenario-tests`, etc.) without opening `Simulation`'s fields.
    pub fn test_parts_mut(&mut self) -> SimTestPartsMut<'_> {
        SimTestPartsMut {
            active_wave_links: &mut self.active_wave_links,
            alpha_shapes: &mut self.alpha_shapes,
            ares_firestorm: &mut self.ares_firestorm,
            ares_tunnels: &mut self.ares_tunnels,
            bombs: &mut self.bombs,
            building_upgrade_art_names: &mut self.building_upgrade_art_names,
            debug_tools: &mut self.debug_tools,
            dirty_cells: &mut self.dirty_cells,
            effect_anims: &mut self.effect_anims,
            expiry_listeners: &mut self.expiry_listeners,
            fire_events: &mut self.fire_events,
            fog: &mut self.fog,
            house_alliances: &mut self.house_alliances,
            houses: &mut self.houses,
            interner: &mut self.interner,
            lifecycle_test_events: &mut self.lifecycle_test_events,
            lighting_sources: &mut self.lighting_sources,
            lightning_storm: &mut self.lightning_storm,
            load_objects: &mut self.load_objects,
            main_rng: &mut self.main_rng,
            map: self.map.test_parts_mut(),
            mapgen_rng: &mut self.mapgen_rng,
            native_unique_ids: &mut self.native_unique_ids,
            object_placement_scope: &mut self.object_placement_scope,
            ore_growth_config: &mut self.ore_growth_config,
            ore_growth_state: &mut self.ore_growth_state,
            path_batch: &mut self.path_batch,
            power_states: &mut self.power_states,
            production: &mut self.production,
            projectiles: &mut self.projectiles,
            radiation: &mut self.radiation,
            receiver_fixture: &mut self.receiver_fixture,
            reveal_viewers: &mut self.reveal_viewers,
            scan_batch: &mut self.scan_batch,
            scenario_rng: &mut self.scenario_rng,
            session: &mut self.session,
            sound_events: &mut self.sound_events,
            substrate: self.substrate.test_parts_mut(),
            super_weapons: &mut self.super_weapons,
            team_script_vm: &mut *self.team_script_vm,
            terrain_objects: &mut self.terrain_objects,
            trigger_runtime: &mut self.trigger_runtime,
            waves: &mut self.waves,
        }
    }

    pub fn test_parts_owners_mut(&mut self) -> SimTestPartsOwnersMut<'_> {
        SimTestPartsOwnersMut {
            active_wave_links: &mut self.active_wave_links,
            alpha_shapes: &mut self.alpha_shapes,
            ares_firestorm: &mut self.ares_firestorm,
            ares_tunnels: &mut self.ares_tunnels,
            bombs: &mut self.bombs,
            building_upgrade_art_names: &mut self.building_upgrade_art_names,
            debug_tools: &mut self.debug_tools,
            dirty_cells: &mut self.dirty_cells,
            effect_anims: &mut self.effect_anims,
            expiry_listeners: &mut self.expiry_listeners,
            fire_events: &mut self.fire_events,
            fog: &mut self.fog,
            house_alliances: &mut self.house_alliances,
            houses: &mut self.houses,
            interner: &mut self.interner,
            lifecycle_test_events: &mut self.lifecycle_test_events,
            lighting_sources: &mut self.lighting_sources,
            lightning_storm: &mut self.lightning_storm,
            load_objects: &mut self.load_objects,
            main_rng: &mut self.main_rng,
            map: &mut self.map,
            mapgen_rng: &mut self.mapgen_rng,
            native_unique_ids: &mut self.native_unique_ids,
            object_placement_scope: &mut self.object_placement_scope,
            ore_growth_config: &mut self.ore_growth_config,
            ore_growth_state: &mut self.ore_growth_state,
            path_batch: &mut self.path_batch,
            power_states: &mut self.power_states,
            production: &mut self.production,
            projectiles: &mut self.projectiles,
            radiation: &mut self.radiation,
            receiver_fixture: &mut self.receiver_fixture,
            reveal_viewers: &mut self.reveal_viewers,
            scan_batch: &mut self.scan_batch,
            scenario_rng: &mut self.scenario_rng,
            session: &mut self.session,
            sound_events: &mut self.sound_events,
            substrate: &mut self.substrate,
            super_weapons: &mut self.super_weapons,
            team_script_vm: &mut *self.team_script_vm,
            terrain_objects: &mut self.terrain_objects,
            trigger_runtime: &mut self.trigger_runtime,
            waves: &mut self.waves,
        }
    }

    pub fn substrate_for_test(&self) -> &super::ObjectSubstrate {
        &self.substrate
    }

    pub fn map_for_test(&self) -> &super::WorldMap {
        &self.map
    }

    pub fn map_mut_for_test(&mut self) -> &mut super::WorldMap {
        &mut self.map
    }
}

impl super::ObjectSubstrate {
    pub fn test_parts(&self) -> SubstrateTestParts<'_> {
        SubstrateTestParts {
            next_stable_object_id: &self.next_stable_object_id,
            logic: &self.logic,
            display: &self.display,
            occupancy: &self.occupancy,
            raw_cell_occupation: &self.raw_cell_occupation,
            base_reservations: &self.base_reservations,
            entities: &self.entities,
            spawn_managers: &self.spawn_managers,
            slave_managers: &self.slave_managers,
            miners: &self.miners,
            anims: &self.anims,
            discovery_follow_ups: &self.discovery_follow_ups,
            call_follow_ups: &self.call_follow_ups,
            voxel_anims: &self.voxel_anims,
            pending_delete: &self.pending_delete,
        }
    }

    pub fn test_parts_mut(&mut self) -> SubstrateTestPartsMut<'_> {
        SubstrateTestPartsMut {
            next_stable_object_id: &mut self.next_stable_object_id,
            logic: &mut self.logic,
            display: &mut self.display,
            occupancy: &mut self.occupancy,
            raw_cell_occupation: &mut self.raw_cell_occupation,
            base_reservations: &mut self.base_reservations,
            entities: &mut self.entities,
            spawn_managers: &mut self.spawn_managers,
            slave_managers: &mut self.slave_managers,
            miners: &mut self.miners,
            anims: &mut self.anims,
            discovery_follow_ups: &mut self.discovery_follow_ups,
            call_follow_ups: &mut self.call_follow_ups,
            voxel_anims: &mut self.voxel_anims,
            pending_delete: &mut self.pending_delete,
        }
    }
}

impl super::WorldMap {
    pub fn test_parts(&self) -> WorldMapTestParts<'_> {
        WorldMapTestParts {
            zone_grid: &self.zone_grid,
            path_grid: &self.path_grid,
            structure_navigation_cells: &self.structure_navigation_cells,
            resolved_terrain: &self.resolved_terrain,
            shared_cell_dummy: &self.shared_cell_dummy,
            real_cell_bridge_flags_0x1180: &self.real_cell_bridge_flags_0x1180,
            dynamic_terrain_cells: &self.dynamic_terrain_cells,
            bridge_state: &self.bridge_state,
            pending_bridge_collapses: &self.pending_bridge_collapses,
            overlay_grid: &self.overlay_grid,
            smudge_grid: &self.smudge_grid,
        }
    }

    pub fn test_parts_mut(&mut self) -> WorldMapTestPartsMut<'_> {
        WorldMapTestPartsMut {
            zone_grid: &mut self.zone_grid,
            path_grid: &mut self.path_grid,
            structure_navigation_cells: &mut self.structure_navigation_cells,
            resolved_terrain: &mut self.resolved_terrain,
            shared_cell_dummy: &mut self.shared_cell_dummy,
            real_cell_bridge_flags_0x1180: &mut self.real_cell_bridge_flags_0x1180,
            dynamic_terrain_cells: &mut self.dynamic_terrain_cells,
            bridge_state: &mut self.bridge_state,
            pending_bridge_collapses: &mut self.pending_bridge_collapses,
            overlay_grid: &mut self.overlay_grid,
            smudge_grid: &mut self.smudge_grid,
        }
    }
}

pub struct SubstrateTestParts<'a> {
    pub next_stable_object_id: &'a super::StableIdCursor,
    pub logic: &'a super::LogicVector,
    pub display: &'a super::display_layers::DisplayLayers,
    pub occupancy: &'a crate::sim::occupancy::OccupancyGrid,
    pub raw_cell_occupation: &'a crate::sim::occupancy::RawCellOccupationGrid,
    pub base_reservations: &'a crate::sim::cell_rect::CellReservationGrid,
    pub entities: &'a crate::sim::entity_store::EntityStore,
    pub spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    pub slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    pub miners: &'a crate::sim::miner::MinerStore,
    pub anims: &'a crate::sim::anim_class::AnimStore,
    pub discovery_follow_ups: &'a super::DiscoveryFollowUps,
    pub call_follow_ups: &'a super::CallFollowUps,
    pub voxel_anims: &'a crate::sim::voxel_anim::VoxelAnimStore,
    pub pending_delete: &'a super::DeferredDeleteQueue,
}

pub struct SubstrateTestPartsMut<'a> {
    pub next_stable_object_id: &'a mut super::StableIdCursor,
    pub logic: &'a mut super::LogicVector,
    pub display: &'a mut super::display_layers::DisplayLayers,
    pub occupancy: &'a mut crate::sim::occupancy::OccupancyGrid,
    pub raw_cell_occupation: &'a mut crate::sim::occupancy::RawCellOccupationGrid,
    pub base_reservations: &'a mut crate::sim::cell_rect::CellReservationGrid,
    pub entities: &'a mut crate::sim::entity_store::EntityStore,
    pub spawn_managers: &'a mut crate::sim::spawn_manager::SpawnManagerStore,
    pub slave_managers: &'a mut crate::sim::slave_manager::SlaveManagerStore,
    pub miners: &'a mut crate::sim::miner::MinerStore,
    pub anims: &'a mut crate::sim::anim_class::AnimStore,
    pub discovery_follow_ups: &'a mut super::DiscoveryFollowUps,
    pub call_follow_ups: &'a mut super::CallFollowUps,
    pub voxel_anims: &'a mut crate::sim::voxel_anim::VoxelAnimStore,
    pub pending_delete: &'a mut super::DeferredDeleteQueue,
}

pub struct WorldMapTestParts<'a> {
    pub zone_grid: &'a Option<crate::sim::pathfinding::zone_map::ZoneGrid>,
    pub path_grid: &'a Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    pub structure_navigation_cells: &'a super::StructureNavigationCells,
    pub resolved_terrain: &'a Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    pub shared_cell_dummy: &'a crate::map::resolved_terrain::SharedCellDummy,
    pub real_cell_bridge_flags_0x1180:
        &'a crate::map::resolved_terrain::RealCellBridgeFlags0x1180,
    pub dynamic_terrain_cells: &'a crate::map::resolved_terrain::DynamicTerrainCells,
    pub bridge_state: &'a Option<crate::sim::bridge_state::BridgeRuntimeState>,
    pub pending_bridge_collapses: &'a super::bridge_orchestrator::PendingBridgeCells,
    pub overlay_grid: &'a Option<crate::sim::overlay_grid::OverlayGrid>,
    pub smudge_grid: &'a Option<crate::sim::smudge_grid::SmudgeGrid>,
}

pub struct WorldMapTestPartsMut<'a> {
    pub zone_grid: &'a mut Option<crate::sim::pathfinding::zone_map::ZoneGrid>,
    pub path_grid: &'a mut Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    pub structure_navigation_cells: &'a mut super::StructureNavigationCells,
    pub resolved_terrain: &'a mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    pub shared_cell_dummy: &'a mut crate::map::resolved_terrain::SharedCellDummy,
    pub real_cell_bridge_flags_0x1180:
        &'a mut crate::map::resolved_terrain::RealCellBridgeFlags0x1180,
    pub dynamic_terrain_cells: &'a mut crate::map::resolved_terrain::DynamicTerrainCells,
    pub bridge_state: &'a mut Option<crate::sim::bridge_state::BridgeRuntimeState>,
    pub pending_bridge_collapses: &'a mut super::bridge_orchestrator::PendingBridgeCells,
    pub overlay_grid: &'a mut Option<crate::sim::overlay_grid::OverlayGrid>,
    pub smudge_grid: &'a mut Option<crate::sim::smudge_grid::SmudgeGrid>,
}

pub struct SimTestParts<'a> {
    pub active_wave_links: &'a crate::sim::wave::ActiveWaveLinks,
    pub alpha_shapes: &'a super::AlphaShapes,
    pub ares_firestorm: &'a crate::sim::ares_firestorm::FirestormHouses,
    pub ares_tunnels: &'a crate::sim::ares_tunnel::AresTunnels,
    pub bombs: &'a crate::sim::bomb::BombList,
    pub building_upgrade_art_names: &'a crate::sim::building_upgrades::BuildingUpgradeArtNames,
    pub debug_tools: &'a super::gated::DebugTools,
    pub dirty_cells: &'a crate::sim::dirty_cells::DirtyCells,
    pub effect_anims: &'a crate::sim::anim_class::EffectAnims,
    pub expiry_listeners: &'a super::ExpiryListeners,
    pub fire_events: &'a super::FrameChannel<super::SimFireEvent>,
    pub fog: &'a crate::sim::vision::FogState,
    pub house_alliances: &'a crate::sim::house_diplomacy::HouseAlliances,
    pub houses: &'a crate::sim::houses::Houses,
    pub interner: &'a crate::sim::intern::StringInterner,
    pub lifecycle_test_events: &'a Vec<super::LifecycleTestEvent>,
    pub lighting_sources: &'a crate::sim::light_sources::LightingSources,
    pub lightning_storm: &'a crate::sim::superweapon::lightning_storm::LightningStorm,
    pub load_objects: &'a super::LoadObjectLifecycle,
    pub main_rng: &'a crate::sim::rng::SimRng,
    pub map: WorldMapTestParts<'a>,
    pub world_map: &'a super::WorldMap,
    pub mapgen_rng: &'a crate::sim::rng::SimRng,
    pub native_unique_ids: &'a Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    pub object_placement_scope: &'a super::ObjectPlacementScope,
    pub ore_growth_config: &'a crate::sim::ore_growth::OreGrowthConfig,
    pub ore_growth_state: &'a crate::sim::ore_growth::OreGrowthState,
    pub path_batch: &'a Option<crate::sim::movement::path_batch::PathBatch>,
    pub power_states: &'a crate::sim::power_system::PowerStates,
    pub production: &'a crate::sim::production::ProductionState,
    pub projectiles: &'a crate::sim::projectile::ProjectileStore,
    pub radiation: &'a crate::sim::radiation::RadiationState,
    pub receiver_fixture: &'a Option<crate::sim::combat::receiver_fixture::FixturePolicy>,
    pub reveal_viewers: &'a crate::sim::vision::RevealViewers,
    pub scan_batch: &'a Option<super::ScanBatch>,
    pub scenario_rng: &'a crate::sim::rng::SimRng,
    pub session: &'a crate::sim::scenario_session::ScenarioSession,
    pub sound_events: &'a super::FrameChannel<super::SimSoundEvent>,
    pub substrate: SubstrateTestParts<'a>,
    pub object_substrate: &'a super::ObjectSubstrate,
    pub super_weapons: &'a crate::sim::superweapon::SuperWeapons,
    pub team_script_vm: &'a dyn crate::sim::teams::TeamRoster,
    pub terrain_objects: &'a crate::sim::terrain_object::TerrainObjectStore,
    pub trigger_runtime: &'a TriggerRuntime,
    pub waves: &'a crate::sim::wave::WaveStore,
}

pub struct SimTestPartsMut<'a> {
    pub active_wave_links: &'a mut crate::sim::wave::ActiveWaveLinks,
    pub alpha_shapes: &'a mut super::AlphaShapes,
    pub ares_firestorm: &'a mut crate::sim::ares_firestorm::FirestormHouses,
    pub ares_tunnels: &'a mut crate::sim::ares_tunnel::AresTunnels,
    pub bombs: &'a mut crate::sim::bomb::BombList,
    pub building_upgrade_art_names: &'a mut crate::sim::building_upgrades::BuildingUpgradeArtNames,
    pub debug_tools: &'a mut super::gated::DebugTools,
    pub dirty_cells: &'a mut crate::sim::dirty_cells::DirtyCells,
    pub effect_anims: &'a mut crate::sim::anim_class::EffectAnims,
    pub expiry_listeners: &'a mut super::ExpiryListeners,
    pub fire_events: &'a mut super::FrameChannel<super::SimFireEvent>,
    pub fog: &'a mut crate::sim::vision::FogState,
    pub house_alliances: &'a mut crate::sim::house_diplomacy::HouseAlliances,
    pub houses: &'a mut crate::sim::houses::Houses,
    pub interner: &'a mut crate::sim::intern::StringInterner,
    pub lifecycle_test_events: &'a mut Vec<super::LifecycleTestEvent>,
    pub lighting_sources: &'a mut crate::sim::light_sources::LightingSources,
    pub lightning_storm: &'a mut crate::sim::superweapon::lightning_storm::LightningStorm,
    pub load_objects: &'a mut super::LoadObjectLifecycle,
    pub main_rng: &'a mut crate::sim::rng::SimRng,
    pub map: WorldMapTestPartsMut<'a>,
    pub mapgen_rng: &'a mut crate::sim::rng::SimRng,
    pub native_unique_ids: &'a mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    pub object_placement_scope: &'a mut super::ObjectPlacementScope,
    pub ore_growth_config: &'a mut crate::sim::ore_growth::OreGrowthConfig,
    pub ore_growth_state: &'a mut crate::sim::ore_growth::OreGrowthState,
    pub path_batch: &'a mut Option<crate::sim::movement::path_batch::PathBatch>,
    pub power_states: &'a mut crate::sim::power_system::PowerStates,
    pub production: &'a mut crate::sim::production::ProductionState,
    pub projectiles: &'a mut crate::sim::projectile::ProjectileStore,
    pub radiation: &'a mut crate::sim::radiation::RadiationState,
    pub receiver_fixture: &'a mut Option<crate::sim::combat::receiver_fixture::FixturePolicy>,
    pub reveal_viewers: &'a mut crate::sim::vision::RevealViewers,
    pub scan_batch: &'a mut Option<super::ScanBatch>,
    pub scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub session: &'a mut crate::sim::scenario_session::ScenarioSession,
    pub sound_events: &'a mut super::FrameChannel<super::SimSoundEvent>,
    pub substrate: SubstrateTestPartsMut<'a>,
    pub super_weapons: &'a mut crate::sim::superweapon::SuperWeapons,
    pub team_script_vm: &'a mut dyn crate::sim::teams::TeamRoster,
    pub terrain_objects: &'a mut crate::sim::terrain_object::TerrainObjectStore,
    pub trigger_runtime: &'a mut TriggerRuntime,
    pub waves: &'a mut crate::sim::wave::WaveStore,
}

pub struct SimTestPartsOwnersMut<'a> {
    pub active_wave_links: &'a mut crate::sim::wave::ActiveWaveLinks,
    pub alpha_shapes: &'a mut super::AlphaShapes,
    pub ares_firestorm: &'a mut crate::sim::ares_firestorm::FirestormHouses,
    pub ares_tunnels: &'a mut crate::sim::ares_tunnel::AresTunnels,
    pub bombs: &'a mut crate::sim::bomb::BombList,
    pub building_upgrade_art_names: &'a mut crate::sim::building_upgrades::BuildingUpgradeArtNames,
    pub debug_tools: &'a mut super::gated::DebugTools,
    pub dirty_cells: &'a mut crate::sim::dirty_cells::DirtyCells,
    pub effect_anims: &'a mut crate::sim::anim_class::EffectAnims,
    pub expiry_listeners: &'a mut super::ExpiryListeners,
    pub fire_events: &'a mut super::FrameChannel<super::SimFireEvent>,
    pub fog: &'a mut crate::sim::vision::FogState,
    pub house_alliances: &'a mut crate::sim::house_diplomacy::HouseAlliances,
    pub houses: &'a mut crate::sim::houses::Houses,
    pub interner: &'a mut crate::sim::intern::StringInterner,
    pub lifecycle_test_events: &'a mut Vec<super::LifecycleTestEvent>,
    pub lighting_sources: &'a mut crate::sim::light_sources::LightingSources,
    pub lightning_storm: &'a mut crate::sim::superweapon::lightning_storm::LightningStorm,
    pub load_objects: &'a mut super::LoadObjectLifecycle,
    pub main_rng: &'a mut crate::sim::rng::SimRng,
    pub map: &'a mut super::WorldMap,
    pub mapgen_rng: &'a mut crate::sim::rng::SimRng,
    pub native_unique_ids: &'a mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    pub object_placement_scope: &'a mut super::ObjectPlacementScope,
    pub ore_growth_config: &'a mut crate::sim::ore_growth::OreGrowthConfig,
    pub ore_growth_state: &'a mut crate::sim::ore_growth::OreGrowthState,
    pub path_batch: &'a mut Option<crate::sim::movement::path_batch::PathBatch>,
    pub power_states: &'a mut crate::sim::power_system::PowerStates,
    pub production: &'a mut crate::sim::production::ProductionState,
    pub projectiles: &'a mut crate::sim::projectile::ProjectileStore,
    pub radiation: &'a mut crate::sim::radiation::RadiationState,
    pub receiver_fixture: &'a mut Option<crate::sim::combat::receiver_fixture::FixturePolicy>,
    pub reveal_viewers: &'a mut crate::sim::vision::RevealViewers,
    pub scan_batch: &'a mut Option<super::ScanBatch>,
    pub scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub session: &'a mut crate::sim::scenario_session::ScenarioSession,
    pub sound_events: &'a mut super::FrameChannel<super::SimSoundEvent>,
    pub substrate: &'a mut super::ObjectSubstrate,
    pub super_weapons: &'a mut crate::sim::superweapon::SuperWeapons,
    pub team_script_vm: &'a mut dyn crate::sim::teams::TeamRoster,
    pub terrain_objects: &'a mut crate::sim::terrain_object::TerrainObjectStore,
    pub trigger_runtime: &'a mut TriggerRuntime,
    pub waves: &'a mut crate::sim::wave::WaveStore,
}
