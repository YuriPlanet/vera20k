//! Hooks for tests above this crate (the team scripts' among them), which
//! reach the world only through its public API: one call each for steps the
//! world's own tests take field by field.

use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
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

    pub fn trigger_runtime_mut_for_test(&mut self) -> &mut TriggerRuntime {
        &mut self.trigger_runtime
    }

    pub fn shared_cell_dummy_for_test(&self) -> &SharedCellDummy {
        &self.map.shared_cell_dummy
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
            &mut self.terrain_objects,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.map.smudge_grid.as_ref(),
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
}
