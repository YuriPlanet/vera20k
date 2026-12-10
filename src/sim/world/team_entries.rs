//! The world's handles for the team entries: each calls the roster with
//! the owners the entry takes, so whole-world code names no owner.
//!
//! ## Dependency rules
//! - Names the roster trait and world parts. The one team-script name is the
//!   team pass ([`Simulation::run_team_ai_pass`]), which calls the scripts'
//!   own whole-world update.
//! - Lives beside the world so a delegate can read a value field while it
//!   lends the roster.

use crate::sim::team_script_vm::passes::SimTeamAi;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::intern::InternedId;
use crate::sim::teams::TeamRoster;
use crate::sim::world::Simulation;

impl Simulation {
    /// [`TeamRoster::team_join_member`] over this world.
    /// Out of line: its owners would widen the follow-up applier's frame,
    /// which the 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub fn team_join_member(
        &mut self,
        team_id: u64,
        entity_id: u64,
        constrained: bool,
        slot: usize,
        rules: &RuleSet,
    ) -> bool {
        TeamRoster::team_join_member(
            &mut *self.team_script_vm,
            self.playfield_bounds,
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &self.substrate.slave_managers,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &self.fog,
            &self.house_alliances,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &mut self.trigger_runtime,
            team_id,
            entity_id,
            constrained,
            slot,
            rules,
        )
    }

    /// [`TeamRoster::destroy_team`] over this world.
    /// Out of line: its owners would widen the follow-up applier's frame,
    /// which the 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub fn destroy_team(&mut self, team_id: u64, rules: &RuleSet) {
        TeamRoster::destroy_team(
            &mut *self.team_script_vm,
            &mut self.substrate,
            &self.session,
            &self.object_placement_scope,
            &self.houses,
            &mut self.trigger_runtime,
            team_id,
            rules,
        )
    }

    /// [`TeamRoster::destroy_teams_of_type`] over this world.
    /// Out of line: its owners would widen the follow-up applier's frame,
    /// which the 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub fn destroy_teams_of_type(
        &mut self,
        team_type: crate::sim::intern::InternedId,
        rules: &RuleSet,
    ) {
        TeamRoster::destroy_teams_of_type(
            &mut *self.team_script_vm,
            &mut self.substrate,
            &self.session,
            &self.object_placement_scope,
            &self.houses,
            &mut self.trigger_runtime,
            team_type,
            rules,
        )
    }

    /// [`TeamRoster::create_team`] over this world.
    pub fn create_team(
        &mut self,
        team_type: InternedId,
        explicit_owner: Option<InternedId>,
        rules: &RuleSet,
    ) -> Option<u64> {
        TeamRoster::create_team(
            &mut *self.team_script_vm,
            self.object_placement_scope.depth(),
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            &mut self.trigger_runtime,
            team_type,
            explicit_owner,
            rules,
        )
    }

    /// [`TeamRoster::construct_team_unlimited`] over this world.
    pub fn construct_team_unlimited(
        &mut self,
        team_type: InternedId,
        owner: InternedId,
    ) -> Option<u64> {
        TeamRoster::construct_team_unlimited(
            &mut *self.team_script_vm,
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            self.map.resolved_terrain.as_ref(),
            &mut self.trigger_runtime,
            team_type,
            owner,
        )
    }

    /// [`TeamRoster::trigger_create_team`] over this world.
    pub fn trigger_create_team(&mut self, team_type: InternedId, rules: &RuleSet) -> Option<u64> {
        TeamRoster::trigger_create_team(
            &mut *self.team_script_vm,
            &self.interner,
            &self.session,
            &mut self.object_placement_scope,
            &mut self.scenario_rng,
            &self.houses,
            &self.map,
            &mut self.trigger_runtime,
            team_type,
            rules,
        )
    }

    /// [`TeamRoster::team_took_damage`] over this world.
    pub fn team_took_damage(
        &mut self,
        member: u64,
        source: Option<u64>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        TeamRoster::team_took_damage(
            &mut *self.team_script_vm,
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            member,
            source,
            rules,
            registry,
        )
    }

    /// [`TeamRoster::team_calc_center`] over this world.
    pub fn team_calc_center(&mut self, team_id: u64, rules: &RuleSet) {
        TeamRoster::team_calc_center(
            &mut *self.team_script_vm,
            self.playfield_bounds,
            self.object_placement_scope.depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.slave_managers,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.ares_firestorm,
            team_id,
            rules,
        )
    }

    /// [`TeamRoster::team_add_member`] over this world.
    /// Out of line: its owners would widen the follow-up applier's frame,
    /// which the 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub fn team_add_member(
        &mut self,
        team_id: u64,
        entity_id: u64,
        constrained: bool,
        rules: &RuleSet,
    ) -> bool {
        TeamRoster::team_add_member(
            &mut *self.team_script_vm,
            self.playfield_bounds,
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &self.substrate.slave_managers,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &self.fog,
            &self.house_alliances,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &mut self.trigger_runtime,
            team_id,
            entity_id,
            constrained,
            rules,
        )
    }

    /// [`TeamRoster::team_assign_mission_target`] over this world.
    pub fn team_assign_mission_target(
        &mut self,
        team_id: u64,
        target: Option<TargetKind>,
        rules: &RuleSet,
    ) {
        TeamRoster::team_assign_mission_target(
            &mut *self.team_script_vm,
            self.playfield_bounds,
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            team_id,
            target,
            rules,
        )
    }

    /// The frame's team step: every live team's update
    /// ([`Simulation::team_ai_pass`]), once the cell grid's object slots are
    /// current; then the batched scan answers no scan took are dropped.
    pub fn run_team_ai_pass(
        &mut self,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        self.substrate
            .occupancy
            .sync_entity_slots(&self.substrate.entities);
        self.team_ai_pass(rules, registry, frame_effects);
        crate::sim::world::finish_batched_scans(&mut self.scan_batch);
    }
}
