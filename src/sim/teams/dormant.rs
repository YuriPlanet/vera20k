//! The world's teams while no team scripts are attached.
//!
//! The team scripts are a driver ([`crate::sim::drivers::TeamDriver`]). A
//! world starts and loads with this stand-in for them: it keeps the team
//! definitions and the live teams a save carried, answers every question as
//! a world with no live team does, and saves back what it holds. Attaching
//! the driver ([`Simulation::attach_drivers`]) replaces it with the scripts'
//! own roster over the same definitions and saved teams.
//!
//! [`Simulation::attach_drivers`]: crate::sim::world::Simulation::attach_drivers

use std::hash::Hash;

use super::*;

/// The team definitions and a save's live teams, with no scripts to run them.
#[derive(Debug, Clone, Default)]
pub struct DormantTeams {
    definitions: TeamDefinitions,
    /// What a save carried, kept for the scripts and the next save; none
    /// where that is a new world's ([`SavedTeams::of_new_world`]).
    saved: Option<SavedTeams>,
    /// Team work that needs the scripts was reported for this world.
    reported: bool,
    /// A test runs this world without the scripts on purpose
    /// ([`Self::run_without_scripts_for_test`]): its team work is reported,
    /// and a debug build does not stop.
    #[cfg(any(test, feature = "test-support"))]
    on_purpose: bool,
}

impl DormantTeams {
    /// The stand-in over a save's definitions and teams.
    fn of_save(definitions: TeamDefinitions, saved: SavedTeams) -> Self {
        let saved = (saved != SavedTeams::of_new_world(&definitions)).then_some(saved);
        Self {
            definitions,
            saved,
            reported: false,
            #[cfg(any(test, feature = "test-support"))]
            on_purpose: false,
        }
    }

    /// The stand-in, where `teams` is it: no team scripts hold the world's
    /// teams.
    pub(crate) fn of(teams: &dyn TeamRoster) -> Option<&Self> {
        teams.as_any().downcast_ref()
    }

    /// The definitions and the saved teams, for the scripts to build their
    /// roster from.
    pub(crate) fn into_parts(self) -> (TeamDefinitions, Option<SavedTeams>) {
        (self.definitions, self.saved)
    }

    /// The frame's team pass came up and no scripts run it: work for them
    /// where `teams` is the stand-in with a save's live teams waiting.
    pub(crate) fn team_pass_without_scripts(teams: &mut dyn TeamRoster) {
        if let Some(stand_in) = teams.as_any_mut().downcast_mut::<Self>()
            && stand_in
                .saved
                .as_ref()
                .is_some_and(SavedTeams::has_live_teams)
        {
            stand_in.work_without_scripts("a save's teams are in this world");
        }
    }

    /// A computer house's team creation came due and no scripts run it: work
    /// for them where `teams` is the stand-in with AI triggers to choose from.
    pub(crate) fn team_creation_without_scripts(teams: &mut dyn TeamRoster) {
        if let Some(stand_in) = teams.as_any_mut().downcast_mut::<Self>()
            && !stand_in.definitions.ai_trigger_order().is_empty()
        {
            stand_in.work_without_scripts("a computer house is due to form teams");
        }
    }

    /// A trigger asked for a reinforcement team and no scripts bring it.
    pub(crate) fn reinforcements_without_scripts(teams: &mut dyn TeamRoster) {
        if let Some(stand_in) = teams.as_any_mut().downcast_mut::<Self>() {
            stand_in.work_without_scripts("a trigger brings a reinforcement team");
        }
    }

    /// Team work came up and no team scripts hold this world's teams, so no
    /// team runs, forms or arrives. Every path that starts or loads a match
    /// attaches the same drivers (`vera20k_core::sim_drivers()`, which the
    /// client's `SimHost::new` and the headless scenario loader take), so this
    /// is a bug: a debug build stops, a release build logs it once per world.
    /// Only this crate's own tests, which cannot link a crate above it, and a
    /// test of this stand-in that says so
    /// ([`Self::run_without_scripts_for_test`]) run a world without its teams.
    #[cold]
    fn work_without_scripts(&mut self, what: &str) {
        if std::mem::replace(&mut self.reported, true) {
            return;
        }
        const MISSING: &str = "but no team scripts hold this world's teams \
                               (vera20k_core::sim_drivers): no team runs, forms or arrives";
        #[cfg(any(test, feature = "test-support"))]
        let stop = !self.on_purpose;
        #[cfg(not(any(test, feature = "test-support")))]
        let stop = true;
        if cfg!(all(debug_assertions, not(test))) && stop {
            panic!("{what}, {MISSING}");
        }
        log::error!("{what}, {MISSING}");
    }

    /// Whether team work that needs the scripts was reported for this world.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reported_for_test(&self) -> bool {
        self.reported
    }

    /// Whether this world runs without the scripts on purpose.
    #[cfg(any(test, feature = "test-support"))]
    pub fn runs_without_scripts_for_test(&self) -> bool {
        self.on_purpose
    }

    /// Runs this world without the scripts on purpose, as a test of this
    /// stand-in above this crate does: its team work is reported and logged,
    /// and a debug build does not stop.
    #[cfg(any(test, feature = "test-support"))]
    pub fn run_without_scripts_for_test(&mut self) {
        self.on_purpose = true;
    }
}

impl TeamRoster for DormantTeams {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn clone_roster(&self) -> Box<dyn TeamRoster> {
        Box::new(self.clone())
    }

    fn team_of(&self, _entity_id: u64) -> Option<u64> {
        None
    }

    fn team_for_member(&self, _entity_id: u64) -> Option<(u64, bool)> {
        None
    }

    fn member_avoids_threats(&self, _entity_id: u64) -> bool {
        false
    }

    fn member_team_leaving_map(&self, _entity_id: u64) -> Option<bool> {
        None
    }

    fn member_team_loadable(&self, _entity_id: u64) -> Option<bool> {
        None
    }

    fn member_team_focuses(&self, _entity_id: u64, _target: TargetKind) -> bool {
        false
    }

    fn member_team_type(&self, _entity_id: u64) -> Option<TeamTypeDefinition> {
        None
    }

    fn team_to_rejoin(&self, _entity_id: u64) -> Option<u64> {
        None
    }

    fn team_type_waypoint(&self, team_type: InternedId) -> i32 {
        self.definitions
            .team_type_ini(team_type)
            .map_or(-1, |metadata| metadata.waypoint())
    }

    fn mind_control_decision(&self, _team_id: u64) -> Option<i32> {
        None
    }

    fn has_empty_leaving_team(&self, _team_type: Option<InternedId>) -> bool {
        false
    }

    fn team(&self, _team_id: u64) -> Option<&dyn TeamView> {
        None
    }

    fn first_team_of_type(&self, _team_type: InternedId) -> Option<&dyn TeamView> {
        None
    }

    fn teams_in_order(&self) -> Box<dyn Iterator<Item = &dyn TeamView> + '_> {
        Box::new(std::iter::empty())
    }

    fn retains_dummy_cell(&self, _terrain: &ResolvedTerrainGrid) -> bool {
        false
    }

    fn hash_state(&self, _current_frame: i32, hasher: &mut FrameHasher) {
        match &self.saved {
            // What the team scripts feed for a new world's teams.
            None => 0usize.hash(hasher),
            // Only the scripts know a save's teams: what they would feed is
            // not known here, and it is not a new world's.
            Some(saved) => {
                b"saved-teams-without-scripts".hash(hasher);
                crate::util::save_codec::serialize(saved)
                    .unwrap_or_default()
                    .hash(hasher);
            }
        }
    }

    fn mark_member_team_leaving_map(&mut self, _entity_id: u64) {}

    fn remember_team_to_rejoin(&mut self, _entity_id: u64) {}

    fn record_phobos_team_target_kill(&mut self, _killer: u64, _victim: u64) {}

    fn object_deleted(&mut self, _entity_id: u64) {}

    fn pointer_expired(&mut self, _expired: u64, _all: bool) -> bool {
        false
    }

    fn detach_target(&mut self, _target: TargetKind, _terrain: Option<&ResolvedTerrainGrid>) {}

    fn definitions(&self) -> &TeamDefinitions {
        &self.definitions
    }

    fn install_definitions(&mut self, definitions: TeamDefinitions) {
        self.definitions = definitions;
        self.saved = None;
    }

    fn saved(&self) -> Result<SavedTeams, crate::util::save_codec::Error> {
        Ok(self
            .saved
            .clone()
            .unwrap_or_else(|| SavedTeams::of_new_world(&self.definitions)))
    }

    fn needs_of_house(
        &self,
        _owner: InternedId,
        _entities: &EntityStore,
    ) -> Vec<(i32, Vec<TeamMemberTypeIdentity>)> {
        Vec::new()
    }

    fn member_team_is_moving_outside_playfield(
        &self,
        _playfield_bounds: Option<PlayfieldBounds>,
        _session: &ScenarioSession,
        _terrain: Option<&ResolvedTerrainGrid>,
        _member: u64,
    ) -> bool {
        false
    }

    fn team_leader(
        &self,
        _object_placement_scope_depth: u32,
        _entities: &EntityStore,
        _interner: &StringInterner,
        _team_id: u64,
        _rules: &RuleSet,
    ) -> Option<u64> {
        None
    }

    fn team_add_member(
        &mut self,
        _playfield_bounds: Option<PlayfieldBounds>,
        _occupancy: &OccupancyGrid,
        _raw_occupation: &RawCellOccupationGrid,
        _entities: &mut EntityStore,
        _slave_managers: &SlaveManagerStore,
        _call_follow_ups: &mut CallFollowUps,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _type_tech_levels: &TypeTechLevels,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _debug_tools: &DebugTools,
        _object_placement_scope: &ObjectPlacementScope,
        _fog: &FogState,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _map: &WorldMap,
        _ares_firestorm: &FirestormHouses,
        _triggers: &mut TriggerRuntime,
        _team_id: u64,
        _entity_id: u64,
        _constrained: bool,
        _rules: &RuleSet,
    ) -> bool {
        false
    }

    fn drop_member(
        &mut self,
        _team_id: u64,
        _entity_id: u64,
        _member_type: Option<TeamMemberTypeIdentity>,
    ) -> bool {
        false
    }

    fn suspend_team(&mut self, _team_id: u64, _now: i32, _duration: i32) {}

    fn team_has_entered_map(&self, _entities: &EntityStore, _team_id: u64) -> bool {
        true
    }

    fn team_assign_mission_target(
        &mut self,
        _playfield_bounds_owner: Option<PlayfieldBounds>,
        _occupancy: &OccupancyGrid,
        _entities: &mut EntityStore,
        _miners: &MinerStore,
        _call_follow_ups: &mut CallFollowUps,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _resolved_terrain: Option<&ResolvedTerrainGrid>,
        _overlays: Option<&OverlayGrid>,
        _team_id: u64,
        _target: Option<TargetKind>,
        _rules: &RuleSet,
    ) {
    }

    fn team_fire_once_complete(
        &mut self,
        _playfield_bounds: Option<PlayfieldBounds>,
        _occupancy: &OccupancyGrid,
        _entities: &mut EntityStore,
        _miners: &MinerStore,
        _call_follow_ups: &mut CallFollowUps,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _terrain: Option<&ResolvedTerrainGrid>,
        _overlays: Option<&OverlayGrid>,
        _firer: u64,
        _rules: &RuleSet,
    ) {
    }

    fn team_scan_limit(
        &mut self,
        _playfield_bounds: Option<PlayfieldBounds>,
        _occupancy: &OccupancyGrid,
        _entities: &mut EntityStore,
        _miners: &MinerStore,
        _call_follow_ups: &mut CallFollowUps,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _terrain: Option<&ResolvedTerrainGrid>,
        _overlays: Option<&OverlayGrid>,
        _team_id: u64,
        _rules: &RuleSet,
    ) {
    }

    fn trigger_create_team(
        &mut self,
        _interner: &StringInterner,
        _session: &ScenarioSession,
        _object_placement_scope: &mut crate::sim::world::ObjectPlacementScope,
        _rng: &mut SimRng,
        _houses: &Houses,
        _map: &WorldMap,
        _triggers: &mut TriggerRuntime,
        _team_type: InternedId,
        _rules: &RuleSet,
    ) -> Option<u64> {
        self.work_without_scripts("a trigger creates a team");
        None
    }

    fn team_took_damage(
        &mut self,
        _occupancy: &OccupancyGrid,
        _entities: &EntityStore,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _terrain_objects: &TerrainObjectStore,
        _alliances: &HouseAlliances,
        _houses: &crate::sim::houses::Houses,
        _bombs: &crate::sim::bomb::BombList,
        _terrain: Option<&ResolvedTerrainGrid>,
        _overlays: Option<&OverlayGrid>,
        _binary_frame: u32,
        _member: u64,
        _source: Option<u64>,
        _rules: &RuleSet,
        _registry: Option<&OverlayTypeRegistry>,
    ) {
    }

    fn team_stray(&self, _team_id: u64, rules: &RuleSet) -> i32 {
        rules.general.stray
    }

    fn team_join_member(
        &mut self,
        _playfield_bounds: Option<PlayfieldBounds>,
        _occupancy: &OccupancyGrid,
        _raw_occupation: &RawCellOccupationGrid,
        _entities: &mut EntityStore,
        _slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _type_tech_levels: &TypeTechLevels,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _debug_tools: &DebugTools,
        _object_placement_scope: &ObjectPlacementScope,
        _fog: &FogState,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _map: &WorldMap,
        _ares_firestorm: &FirestormHouses,
        _triggers: &mut TriggerRuntime,
        _team_id: u64,
        _entity_id: u64,
        _constrained: bool,
        _slot: usize,
        _rules: &RuleSet,
    ) -> bool {
        false
    }

    fn destroy_team(
        &mut self,
        _substrate: &mut ObjectSubstrate,
        _session: &ScenarioSession,
        _object_placement_scope: &ObjectPlacementScope,
        _houses: &Houses,
        _triggers: &mut TriggerRuntime,
        _team_id: u64,
        _rules: &RuleSet,
    ) {
    }

    fn destroy_teams_of_type(
        &mut self,
        _substrate: &mut ObjectSubstrate,
        _session: &ScenarioSession,
        _object_placement_scope: &ObjectPlacementScope,
        _houses: &Houses,
        _triggers: &mut TriggerRuntime,
        _team_type: crate::sim::intern::InternedId,
        _rules: &RuleSet,
    ) {
    }

    fn create_team(
        &mut self,
        _object_placement_scope_depth: u32,
        _interner: &StringInterner,
        _session: &ScenarioSession,
        _rng: &mut SimRng,
        _houses: &Houses,
        _terrain: Option<&ResolvedTerrainGrid>,
        _triggers: &mut TriggerRuntime,
        _team_type: InternedId,
        _explicit_owner: Option<InternedId>,
        _rules: &RuleSet,
    ) -> Option<u64> {
        None
    }

    fn construct_team_unlimited(
        &mut self,
        _interner: &StringInterner,
        _session: &ScenarioSession,
        _rng: &mut SimRng,
        _terrain: Option<&ResolvedTerrainGrid>,
        _triggers: &mut TriggerRuntime,
        _team_type: InternedId,
        _owner: InternedId,
    ) -> Option<u64> {
        None
    }

    fn team_calc_center(
        &mut self,
        _playfield_bounds: Option<PlayfieldBounds>,
        _object_placement_scope_depth: u32,
        _occupancy: &OccupancyGrid,
        _raw_occupation: &RawCellOccupationGrid,
        _entities: &EntityStore,
        _slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _type_tech_levels: &TypeTechLevels,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _debug_tools: &DebugTools,
        _fog: &crate::sim::vision::FogState,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _resolved_terrain: Option<&ResolvedTerrainGrid>,
        _overlays: Option<&OverlayGrid>,
        _ares_firestorm: &FirestormHouses,
        _team_id: u64,
        _rules: &RuleSet,
    ) {
    }
}

impl Default for Box<dyn TeamRoster> {
    fn default() -> Self {
        Box::<DormantTeams>::default()
    }
}

// A save's teams wait in the stand-in until the scripts are attached.
impl<'de> Deserialize<'de> for Box<dyn TeamRoster> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let (definitions, saved) = read_saved(deserializer)?;
        Ok(Box::new(DormantTeams::of_save(definitions, saved)))
    }
}
