//! The world's handles for the team entries: each calls the roster with
//! the owners the entry takes, so whole-world code names no owner.
//!
//! ## Dependency rules
//! - Names the roster trait and world parts. The one team-script name is the
//!   team pass ([`Simulation::run_team_ai_pass`]), which calls the scripts'
//!   own whole-world update.
//! - Lives beside the world so a delegate can read a value field while it
//!   lends the roster.

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::intern::InternedId;
use crate::sim::teams::{DormantTeams, TeamRoster};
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
            &self.houses,
            &self.bombs,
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
        match team_scripts(self.team_driver, &*self.team_script_vm) {
            Some(teams) => (teams.team_pass)(self, rules, registry, frame_effects),
            None => DormantTeams::team_pass_without_scripts(&mut *self.team_script_vm),
        }
        crate::sim::world::finish_batched_scans(&mut self.scan_batch);
    }

    /// House `owner`'s team creation for the frame.
    pub(crate) fn run_team_creation(
        &mut self,
        owner: InternedId,
        rules: &RuleSet,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) {
        match team_scripts(self.team_driver, &*self.team_script_vm) {
            Some(teams) => (teams.team_creation)(self, rules, owner, frame_effects),
            None => {
                if forms_teams(&self.houses, &self.ext_modules, &self.session, owner) {
                    DormantTeams::team_creation_without_scripts(&mut *self.team_script_vm);
                }
            }
        }
    }

    /// A trigger's reinforcement team of `team_type` at `waypoint`, by
    /// chronoshift when `chrono`: whether the action succeeded, and the cell
    /// its recent event names. Without the team scripts no team arrives and
    /// the action fails.
    pub(crate) fn team_reinforcements(
        &mut self,
        chrono: bool,
        team_type: InternedId,
        waypoint: i32,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> (bool, Option<(i16, i16)>) {
        let Some(teams) = team_scripts(self.team_driver, &*self.team_script_vm) else {
            DormantTeams::reinforcements_without_scripts(&mut *self.team_script_vm);
            return (false, None);
        };
        let bring = if chrono {
            teams.chrono_reinforcements
        } else {
            teams.reinforcements
        };
        bring(self, team_type, waypoint, rules, registry, frame_effects)
    }

    /// Phobos action 901 ([`crate::sim::drivers::TeamDriver::dropship_transport`]):
    /// whether the dropship's team arrived. Without the team scripts it fails.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dropship_transport(
        &mut self,
        team_type: InternedId,
        ship: i32,
        persistent: bool,
        owner_override: Option<i32>,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> bool {
        let Some(teams) = team_scripts(self.team_driver, &*self.team_script_vm) else {
            DormantTeams::reinforcements_without_scripts(&mut *self.team_script_vm);
            return false;
        };
        (teams.dropship_transport)(
            self,
            team_type,
            ship,
            persistent,
            owner_override,
            rules,
            registry,
            frame_effects,
        )
    }
}

impl Simulation {
    /// VERA `DropshipDelivery=Chrono` ([`crate::sim::drivers::TeamDriver::chrono_arrival`]):
    /// whether any unit arrived. Without the team scripts none does.
    pub(crate) fn chrono_loadout_arrival(
        &mut self,
        owner: InternedId,
        units: &[crate::sim::dropship_loadout::LoadoutType],
        cell: (i16, i16),
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> bool {
        team_scripts(self.team_driver, &*self.team_script_vm).is_some_and(|teams| {
            (teams.chrono_arrival)(self, owner, units, cell, rules, registry, frame_effects)
        })
    }
}

/// The attached team scripts, once they hold the world's teams.
#[inline]
fn team_scripts(
    driver: Option<&'static crate::sim::drivers::TeamDriver>,
    teams: &dyn TeamRoster,
) -> Option<&'static crate::sim::drivers::TeamDriver> {
    let stands_in = DormantTeams::of(teams).is_some();
    // Only the attached scripts put their roster in a world.
    debug_assert!(
        driver.is_some() || stands_in,
        "the team scripts' roster is in a world they are not attached to: none of their passes runs"
    );
    driver.filter(|_| !stands_in)
}

/// Whether house `owner` is a computer house whose team creation is due: the
/// gates of the team scripts' own entry, with its AI triggers switched on.
fn forms_teams(
    houses: &crate::sim::houses::Houses,
    ext_modules: &crate::sim::ext_modules::ExtModules,
    session: &crate::sim::scenario_session::ScenarioSession,
    owner: InternedId,
) -> bool {
    let frame = session.binary_frame() as i32;
    houses.get(&owner).is_some_and(|house| {
        house.team_creation().timer().expired(frame)
            && !house.is_controlled_by_human(session.rule_policy())
            && !house.multiplay_passive()
            && house.ai_activation().ai_triggers_active
    }) && !crate::sim::ext_modules::module_claims(
        houses,
        ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_FORCES,
    )
}
