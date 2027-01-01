//! The team scripts as the rest of the world reaches them (`sim::teams`).
//!
//! ## Dependency rules
//! - The only place the VM answers through [`TeamRoster`]. The world's
//!   handle hands the VM itself back (`vm`, `vm_mut`) to the team scripts'
//!   own code and to tests; an architecture guard holds other code to the
//!   trait.

use std::any::Any;

use serde::{Deserialize, Serialize};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::miner::MinerStore;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::SlaveManagerStore;
use crate::sim::team_script_vm::{TeamScriptState, TeamScriptVm, TeamTarget};
use crate::sim::teams::{
    SavedTeams, TeamDefinitions, TeamMemberTypeIdentity, TeamRoster, TeamTypeDefinition, TeamView,
};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DebugTools;
use crate::sim::world::FirestormHouses;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::util::state_hasher::FrameHasher;

impl TeamView for TeamScriptState {
    fn id(&self) -> u64 {
        Self::id(self)
    }

    fn owner(&self) -> InternedId {
        Self::owner(self)
    }

    fn team_type_id(&self) -> Option<InternedId> {
        Self::team_type_id(self)
    }

    fn script_id(&self) -> InternedId {
        Self::script_id(self)
    }

    fn cursor(&self) -> i32 {
        Self::cursor(self)
    }

    fn members(&self) -> Box<dyn Iterator<Item = u64> + '_> {
        Box::new(Self::members(self))
    }

    fn task_force_id(&self) -> Option<InternedId> {
        Self::task_force_id(self)
    }

    fn formed(&self) -> bool {
        Self::formed(self)
    }

    fn under_strength(&self) -> bool {
        Self::under_strength(self)
    }

    fn is_suspended(&self) -> bool {
        Self::is_suspended(self)
    }
}

fn view(team: &TeamScriptState) -> &dyn TeamView {
    team
}

impl TeamRoster for TeamScriptVm {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn clone_roster(&self) -> Box<dyn TeamRoster> {
        Box::new(self.clone())
    }

    fn team_of(&self, entity_id: u64) -> Option<u64> {
        Self::team_of(self, entity_id)
    }

    fn team_for_member(&self, entity_id: u64) -> Option<(u64, bool)> {
        Self::team_for_member(self, entity_id)
    }

    fn member_avoids_threats(&self, entity_id: u64) -> bool {
        Self::member_avoids_threats(self, entity_id)
    }

    fn member_team_leaving_map(&self, entity_id: u64) -> Option<bool> {
        Self::member_team_leaving_map(self, entity_id)
    }

    fn member_team_loadable(&self, entity_id: u64) -> Option<bool> {
        Self::member_team_loadable(self, entity_id)
    }

    fn member_team_focuses(&self, entity_id: u64, target: TargetKind) -> bool {
        Self::member_team_focuses(self, entity_id, target.into())
    }

    fn member_team_type(&self, entity_id: u64) -> Option<TeamTypeDefinition> {
        Self::member_team_type(self, entity_id).copied()
    }

    fn team_to_rejoin(&self, entity_id: u64) -> Option<u64> {
        Self::team_to_rejoin(self, entity_id)
    }

    fn team_type_waypoint(&self, team_type: InternedId) -> i32 {
        Self::team_type_waypoint(self, team_type)
    }

    fn mind_control_decision(&self, team_id: u64) -> Option<i32> {
        Self::mind_control_decision(self, team_id)
    }

    fn has_empty_leaving_team(&self, team_type: Option<InternedId>) -> bool {
        Self::has_empty_leaving_team(self, team_type)
    }

    fn team(&self, team_id: u64) -> Option<&dyn TeamView> {
        Self::team(self, team_id).map(view)
    }

    fn first_team_of_type(&self, team_type: InternedId) -> Option<&dyn TeamView> {
        Self::first_team_of_type(self, team_type).map(view)
    }

    fn teams_in_order(&self) -> Box<dyn Iterator<Item = &dyn TeamView> + '_> {
        Box::new(Self::teams_in_order(self).map(view))
    }

    fn retains_dummy_cell(&self, terrain: &ResolvedTerrainGrid) -> bool {
        Self::retains_dummy_cell(self, terrain)
    }

    fn hash_state(&self, current_frame: i32, hasher: &mut FrameHasher) {
        Self::hash_state(self, current_frame, hasher);
    }

    fn mark_member_team_leaving_map(&mut self, entity_id: u64) {
        Self::mark_member_team_leaving_map(self, entity_id);
    }

    fn remember_team_to_rejoin(&mut self, entity_id: u64) {
        Self::remember_team_to_rejoin(self, entity_id);
    }

    fn record_phobos_team_target_kill(&mut self, killer: u64, victim: u64) {
        Self::record_phobos_team_target_kill(self, killer, victim);
    }

    fn object_deleted(&mut self, entity_id: u64) {
        Self::object_deleted(self, entity_id);
    }

    fn pointer_expired(&mut self, expired: u64, all: bool) -> bool {
        Self::pointer_expired(self, expired, all)
    }

    fn detach_target(&mut self, target: TargetKind, terrain: Option<&ResolvedTerrainGrid>) {
        Self::detach_target(self, target.into(), terrain);
    }

    fn definitions(&self) -> &TeamDefinitions {
        &self.definitions
    }

    fn install_definitions(&mut self, definitions: TeamDefinitions) {
        *self = Self::attach(definitions, None).expect("a new world's teams need no decoding");
    }

    fn saved(&self) -> Result<SavedTeams, crate::util::save_codec::Error> {
        Self::saved(self)
    }

    fn needs_of_house(
        &self,
        owner: InternedId,
        entities: &EntityStore,
    ) -> Vec<(i32, Vec<TeamMemberTypeIdentity>)> {
        Self::teams_in_order(self)
            .filter(|team| {
                team.owner() == owner
                    && team
                        .team_type_id()
                        .is_some_and(|team_type| team.wants_members(self.reinforce(team_type)))
            })
            .map(|team| {
                let needed = self.needed_types(team, |id| {
                    entities
                        .get(id)
                        .map(crate::sim::team_script_vm::member_type_identity)
                });
                (team.created_frame(), needed)
            })
            .collect()
    }

    fn member_team_is_moving_outside_playfield(
        &self,
        playfield_bounds: Option<PlayfieldBounds>,
        session: &ScenarioSession,
        terrain: Option<&ResolvedTerrainGrid>,
        member: u64,
    ) -> bool {
        crate::sim::team_script_vm::actions::member_team_is_moving_outside_playfield(
            playfield_bounds,
            session,
            self,
            terrain,
            member,
        )
    }

    fn team_leader(
        &self,
        object_placement_scope_depth: u32,
        entities: &EntityStore,
        interner: &StringInterner,
        team_id: u64,
        rules: &RuleSet,
    ) -> Option<u64> {
        crate::sim::team_script_vm::actions::team_leader(
            object_placement_scope_depth,
            entities,
            interner,
            self,
            team_id,
            rules,
        )
    }

    fn team_add_member(
        &mut self,
        playfield_bounds: Option<PlayfieldBounds>,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
        entities: &mut EntityStore,
        slave_managers: &SlaveManagerStore,
        call_follow_ups: &mut CallFollowUps,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        type_tech_levels: &TypeTechLevels,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        debug_tools: &DebugTools,
        object_placement_scope: &ObjectPlacementScope,
        fog: &FogState,
        alliances: &HouseAlliances,
        houses: &Houses,
        map: &WorldMap,
        ares_firestorm: &FirestormHouses,
        triggers: &mut TriggerRuntime,
        team_id: u64,
        entity_id: u64,
        constrained: bool,
        rules: &RuleSet,
    ) -> bool {
        crate::sim::team_script_vm::membership::team_add_member(
            playfield_bounds,
            occupancy,
            raw_occupation,
            entities,
            slave_managers,
            call_follow_ups,
            voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            fog,
            alliances,
            self,
            houses,
            map,
            ares_firestorm,
            triggers,
            team_id,
            entity_id,
            constrained,
            rules,
        )
    }

    fn drop_member(
        &mut self,
        team_id: u64,
        entity_id: u64,
        member_type: Option<TeamMemberTypeIdentity>,
    ) -> bool {
        let Some(team) = self.teams.get(&team_id) else {
            return false;
        };
        let slot = member_type.and_then(|member_type| {
            self.definitions
                .entry_slot(self.task_force_entries(team), member_type)
        });
        let other_initiated = team
            .members
            .iter()
            .any(|member| member.id != entity_id && member.initiated);
        if let Some(team) = self.teams.get_mut(&team_id)
            && let Some(slot) = slot
        {
            team.slot_counts[slot] = team.slot_counts[slot].wrapping_sub(1);
        }
        self.teams.unlink_member(team_id, entity_id);
        self.finish_member_removal(team_id, other_initiated);
        true
    }

    fn suspend_team(&mut self, team_id: u64, now: i32, duration: i32) {
        if let Some(team) = self.teams.get_mut(&team_id) {
            team.just_altered = true;
            team.altered = true;
            team.suspend_timer = crate::sim::timer::CdTimer::started(now, duration);
            team.suspended = true;
        }
    }

    fn team_has_entered_map(&self, entities: &EntityStore, team_id: u64) -> bool {
        crate::sim::team_script_vm::membership::team_has_entered_map(entities, self, team_id)
    }

    fn team_assign_mission_target(
        &mut self,
        playfield_bounds_owner: Option<PlayfieldBounds>,
        occupancy: &OccupancyGrid,
        entities: &mut EntityStore,
        miners: &MinerStore,
        call_follow_ups: &mut CallFollowUps,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        alliances: &HouseAlliances,
        houses: &Houses,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        team_id: u64,
        target: Option<TargetKind>,
        rules: &RuleSet,
    ) {
        crate::sim::team_script_vm::team_assign_mission_target(
            playfield_bounds_owner,
            occupancy,
            entities,
            miners,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            self,
            houses,
            resolved_terrain,
            overlays,
            team_id,
            target.map(TeamTarget::from),
            rules,
        )
    }

    fn team_fire_once_complete(
        &mut self,
        playfield_bounds: Option<PlayfieldBounds>,
        occupancy: &OccupancyGrid,
        entities: &mut EntityStore,
        miners: &MinerStore,
        call_follow_ups: &mut CallFollowUps,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        alliances: &HouseAlliances,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        firer: u64,
        rules: &RuleSet,
    ) {
        crate::sim::team_script_vm::team_fire_once_complete(
            playfield_bounds,
            occupancy,
            entities,
            miners,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            self,
            houses,
            terrain,
            overlays,
            firer,
            rules,
        )
    }

    fn team_scan_limit(
        &mut self,
        playfield_bounds: Option<PlayfieldBounds>,
        occupancy: &OccupancyGrid,
        entities: &mut EntityStore,
        miners: &MinerStore,
        call_follow_ups: &mut CallFollowUps,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        alliances: &HouseAlliances,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        team_id: u64,
        rules: &RuleSet,
    ) {
        crate::sim::team_script_vm::team_scan_limit(
            playfield_bounds,
            occupancy,
            entities,
            miners,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            self,
            houses,
            terrain,
            overlays,
            team_id,
            rules,
        )
    }

    fn trigger_create_team(
        &mut self,
        interner: &StringInterner,
        session: &ScenarioSession,
        object_placement_scope: &mut crate::sim::world::ObjectPlacementScope,
        rng: &mut SimRng,
        houses: &Houses,
        map: &WorldMap,
        triggers: &mut TriggerRuntime,
        team_type: InternedId,
        rules: &RuleSet,
    ) -> Option<u64> {
        crate::sim::team_script_vm::reinforcements::trigger_create_team(
            interner,
            session,
            object_placement_scope,
            rng,
            self,
            houses,
            map,
            triggers,
            team_type,
            rules,
        )
    }

    fn team_took_damage(
        &mut self,
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        alliances: &HouseAlliances,
        houses: &crate::sim::houses::Houses,
        bombs: &crate::sim::bomb::BombList,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        binary_frame: u32,
        member: u64,
        source: Option<u64>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) {
        crate::sim::team_script_vm::team_ai::team_took_damage(
            occupancy,
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            alliances,
            self,
            houses,
            bombs,
            terrain,
            overlays,
            binary_frame,
            member,
            source,
            rules,
            registry,
        )
    }

    fn team_stray(&self, team_id: u64, rules: &RuleSet) -> i32 {
        crate::sim::team_script_vm::team_ai::team_stray(self, team_id, rules)
    }

    fn team_join_member(
        &mut self,
        playfield_bounds: Option<PlayfieldBounds>,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
        entities: &mut EntityStore,
        slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        type_tech_levels: &TypeTechLevels,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        debug_tools: &DebugTools,
        object_placement_scope: &ObjectPlacementScope,
        fog: &FogState,
        alliances: &HouseAlliances,
        houses: &Houses,
        map: &WorldMap,
        ares_firestorm: &FirestormHouses,
        triggers: &mut TriggerRuntime,
        team_id: u64,
        entity_id: u64,
        constrained: bool,
        slot: usize,
        rules: &RuleSet,
    ) -> bool {
        crate::sim::team_script_vm::membership::team_join_member(
            playfield_bounds,
            occupancy,
            raw_occupation,
            entities,
            slave_managers,
            voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            fog,
            alliances,
            self,
            houses,
            map,
            ares_firestorm,
            triggers,
            team_id,
            entity_id,
            constrained,
            slot,
            rules,
        )
    }

    fn destroy_team(
        &mut self,
        substrate: &mut ObjectSubstrate,
        session: &ScenarioSession,
        object_placement_scope: &ObjectPlacementScope,
        houses: &Houses,
        triggers: &mut TriggerRuntime,
        team_id: u64,
        rules: &RuleSet,
    ) {
        crate::sim::team_script_vm::membership::destroy_team(
            substrate,
            session,
            object_placement_scope,
            self,
            houses,
            triggers,
            team_id,
            rules,
        )
    }

    fn destroy_teams_of_type(
        &mut self,
        substrate: &mut ObjectSubstrate,
        session: &ScenarioSession,
        object_placement_scope: &ObjectPlacementScope,
        houses: &Houses,
        triggers: &mut TriggerRuntime,
        team_type: crate::sim::intern::InternedId,
        rules: &RuleSet,
    ) {
        crate::sim::team_script_vm::membership::destroy_teams_of_type(
            substrate,
            session,
            object_placement_scope,
            self,
            houses,
            triggers,
            team_type,
            rules,
        )
    }

    fn create_team(
        &mut self,
        object_placement_scope_depth: u32,
        interner: &StringInterner,
        session: &ScenarioSession,
        rng: &mut SimRng,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        triggers: &mut TriggerRuntime,
        team_type: InternedId,
        explicit_owner: Option<InternedId>,
        rules: &RuleSet,
    ) -> Option<u64> {
        crate::sim::team_script_vm::reinforcements::create_team(
            object_placement_scope_depth,
            interner,
            session,
            rng,
            self,
            houses,
            terrain,
            triggers,
            team_type,
            explicit_owner,
            rules,
        )
    }

    fn construct_team_unlimited(
        &mut self,
        interner: &StringInterner,
        session: &ScenarioSession,
        rng: &mut SimRng,
        terrain: Option<&ResolvedTerrainGrid>,
        triggers: &mut TriggerRuntime,
        team_type: InternedId,
        owner: InternedId,
    ) -> Option<u64> {
        crate::sim::team_script_vm::reinforcements::construct_team_unlimited(
            interner, session, rng, self, terrain, triggers, team_type, owner,
        )
    }

    fn team_calc_center(
        &mut self,
        playfield_bounds: Option<PlayfieldBounds>,
        object_placement_scope_depth: u32,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
        entities: &EntityStore,
        slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        type_tech_levels: &TypeTechLevels,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        debug_tools: &DebugTools,
        fog: &crate::sim::vision::FogState,
        alliances: &HouseAlliances,
        houses: &Houses,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        ares_firestorm: &FirestormHouses,
        team_id: u64,
        rules: &RuleSet,
    ) {
        crate::sim::team_script_vm::team_ai::team_calc_center(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            slave_managers,
            voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            self,
            houses,
            resolved_terrain,
            overlays,
            ares_firestorm,
            team_id,
            rules,
        )
    }
}

/// The team scripts in the world's box, for the team scripts' own code
/// (the `team_script_vm_handle_stays_with_the_team_scripts` guard).
pub(crate) trait TeamRosterVm {
    fn vm(&self) -> &TeamScriptVm;

    /// See [`Self::vm`].
    fn vm_mut(&mut self) -> &mut TeamScriptVm;
}

impl TeamRosterVm for dyn TeamRoster {
    fn vm(&self) -> &TeamScriptVm {
        self.as_any()
            .downcast_ref()
            .expect("the team scripts are this world's teams")
    }

    fn vm_mut(&mut self) -> &mut TeamScriptVm {
        self.as_any_mut()
            .downcast_mut()
            .expect("the team scripts are this world's teams")
    }
}

/// [`TeamRosterVm`] for another crate's tests.
#[cfg(any(test, feature = "test-support"))]
pub trait TeamRosterVmForTest {
    fn vm_for_test(&self) -> &TeamScriptVm;

    fn vm_mut_for_test(&mut self) -> &mut TeamScriptVm;
}

#[cfg(any(test, feature = "test-support"))]
impl TeamRosterVmForTest for dyn TeamRoster {
    fn vm_for_test(&self) -> &TeamScriptVm {
        self.vm()
    }

    fn vm_mut_for_test(&mut self) -> &mut TeamScriptVm {
        self.vm_mut()
    }
}

impl From<TeamScriptVm> for Box<dyn TeamRoster> {
    fn from(vm: TeamScriptVm) -> Self {
        Box::new(vm)
    }
}

// The team scripts save as any roster does, from their definitions and
// saved record (`sim::teams`), and are read back over what a save holds.
impl Serialize for TeamScriptVm {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (self as &dyn TeamRoster).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for TeamScriptVm {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (definitions, saved) = crate::sim::teams::read_saved(deserializer)?;
        // A layout description decodes made-up values; they need no teams.
        if crate::util::save_codec::layout::describing() {
            return Ok(Self::default());
        }
        Self::attach(definitions, Some(&saved)).map_err(<D::Error as serde::de::Error>::custom)
    }
}

/// Plug the team scripts into `sim`, as `vera20k_core::sim_drivers()` does
/// with every driver, for a test that needs live teams.
#[cfg(any(test, feature = "test-support"))]
pub fn attach(sim: &mut crate::sim::world::Simulation) {
    sim.attach_drivers(crate::sim::drivers::SimDrivers {
        commander: None,
        ext: None,
        teams: Some(driver()),
    });
}

/// The team scripts' driver.
pub fn driver() -> &'static crate::sim::drivers::TeamDriver {
    static DRIVER: crate::sim::drivers::TeamDriver = crate::sim::drivers::TeamDriver {
        roster: |definitions, saved| {
            TeamScriptVm::attach(definitions, saved).map(|vm| Box::new(vm) as Box<dyn TeamRoster>)
        },
        team_pass: |sim, rules, registry, effects| {
            super::passes::SimTeamAi::team_ai_pass(sim, rules, registry, effects)
        },
        team_creation: crate::sim::ai_team_creation::update_team_creation,
        reinforcements: |sim, team_type, waypoint, rules, registry, effects| {
            super::passes::SimTeamReinforcements::spawn_team_reinforcements(
                sim, team_type, waypoint, rules, registry, effects,
            )
        },
        chrono_reinforcements: |sim, team_type, waypoint, rules, registry, effects| {
            super::passes::SimTeamReinforcements::spawn_chrono_team_reinforcements(
                sim, team_type, waypoint, rules, registry, effects,
            )
        },
        dropship_transport: |sim, team_type, ship, persistent, owner, rules, registry, effects| {
            super::passes::SimTeamReinforcements::spawn_dropship_loadout_transport(
                sim, team_type, ship, persistent, owner, rules, registry, effects,
            )
        },
        chrono_arrival: |sim, owner, units, cell, rules, registry, effects| {
            super::passes::SimTeamReinforcements::warp_in_loadout(
                sim, owner, units, cell, rules, registry, effects,
            )
        },
    };
    &DRIVER
}
