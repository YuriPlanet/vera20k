//! What the world may ask of computer teams, and what it keeps of them.
//!
//! The team scripts (`vera20k-sim-teams`) own every live team, its members
//! and its script. The other areas of the simulation read and tell the teams
//! only through [`TeamRoster`]: which team an object is in, what that team
//! lets its members do, and the member calls an object makes on its team
//! (`Add_Member`, a damage report). The world holds whoever implements it
//! in a box. What leaving a team does to the member itself is the world's
//! (`membership`). The team scripts' own passes over the world (each
//! team's update, the computer's team creation, a trigger's
//! reinforcements) are their driver's ([`crate::sim::drivers::TeamDriver`]).
//!
//! Two things about teams are this module's own, so that starting, saving,
//! describing and upgrading a world name none of the team scripts' types:
//! the definitions teams are built from ([`TeamDefinitions`], read from the
//! AI registry here), and the shape live teams are saved in ([`SavedTeams`]).
//! Reading a save still builds the team scripts over the two
//! (the team scripts' `roster`).
//!
//! ## Dependency rules
//! - Names only world parts and plain values; never the team scripts.

use std::any::Any;
use std::hash::Hasher;

use serde::{Deserialize, Serialize};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::ObjectCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::ares_firestorm::FirestormHouses;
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
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::ObjectPlacementScope;

mod arrival;
mod definitions;
mod dormant;
use vera20k_sim_world::sim::teams::house_creation;
mod membership;
pub mod orders;
mod registry_install;
mod saved;
use vera20k_sim_world::sim::teams::table;

pub use definitions::{
    TASK_FORCE_SLOTS, TeamAiTriggerDefinition, TeamAiTriggerOwner, TeamDefinitions,
    TeamScriptAction, TeamScriptDefinition, TeamTaskForceDefinition, TeamTaskForceEntry,
    TeamTypeHouse, TeamTypeIniMetadata,
};
pub use dormant::DormantTeams;
pub use house_creation::HouseTeamCreation;
pub use membership::member_type_identity;
pub use membership::{
    team_member_set_group, team_member_set_recruitable, team_member_stopped_cannot_fire,
    team_members_wake, team_release_members,
};
pub(crate) use membership::{leave_team, suspend_teams_for_base_defense};
pub use membership::team_remove_member;
pub use saved::SavedTeams;

/// The resolved ScriptType and TaskForce attachments carried by a TeamType.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamTypeDefinition {
    pub id: InternedId,
    pub script_id: InternedId,
    pub task_force_id: InternedId,
    /// Signed TeamType `Priority=` consumed by House base-defence suspension.
    pub priority: i32,
    /// TeamType `IsBaseDefense=` byte used by responder admission/assignment.
    pub is_base_defense: bool,
    /// TeamType `Suicide=` (`+0xAF`, read at `0x006F1271`, constructor 0):
    /// a member of such a team never retaliates (`ShouldRetaliate
    /// 0x00708A2C..0x00708A54`).
    #[serde(default)]
    pub suicide: bool,
    /// TeamType `Aggressive=` (`+0xAD`, read at `0x006F12A9`, constructor 0 at
    /// `0x006F0741`): a computer member on Move with no target passes the
    /// passive-acquire gate without CanAcquireTarget (`0x0070929A..0x007092EC`).
    #[serde(default)]
    pub aggressive: bool,
    /// `TeamTypeClass+0xEC`: post-load fold of resolved TaskForce movement rows.
    pub combined_movement_zone: MovementZone,
    /// `TeamTypeClass+0xF0`: whether AI eligibility compares House base zones.
    pub base_zone_relation_enforced: bool,
    /// `TeamTypeClass+0xF1`: require separation under the combined row and
    /// connectivity under the native Amphibious row.
    pub transport_crossing_required: bool,
}

/// A category-distinct TechnoType identity retained from native pointer
/// resolution. The ID alone is insufficient for custom rules that register
/// the same name in multiple native type families. TaskForce entries and
/// AITrigger token 6 both store this shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TeamMemberTypeIdentity {
    pub category: ObjectCategory,
    pub id: InternedId,
}

/// A Team AI definition that named something the rules lack, as its install
/// reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamAiInstallDiagnostic {
    UnknownTaskForceMember {
        task_force_id: String,
        member_type: String,
        source: TeamAiDefinitionSource,
    },
    MissingTeamTypeScript {
        team_type_id: String,
        script_id: String,
        source: TeamAiDefinitionSource,
    },
    MissingTeamTypeTaskForce {
        team_type_id: String,
        task_force_id: String,
        source: TeamAiDefinitionSource,
    },
    MissingAiTriggerTeamType {
        trigger_id: String,
        team_type_id: String,
        source: TeamAiDefinitionSource,
    },
    UnknownAiTriggerOwner {
        trigger_id: String,
        owner: String,
        source: TeamAiDefinitionSource,
    },
    UnknownAiTriggerObject {
        trigger_id: String,
        object_type: String,
        source: TeamAiDefinitionSource,
    },
}

/// An `AbstractClass*` a team keeps: its centre (`+0x34`), mission target
/// (`+0x3C`) or move target (`+0x40`). A cell is the `CellClass` at those
/// coordinates. Invalid lookup tokens name the shared Dummy allocation;
/// its live coordinate can change after another map miss. Native pointer
/// comparisons use NavTargetRef::same_pointer; GetCoords uses the retained
/// target-coordinate owner rather than coordinate equality or another lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TeamTarget {
    Cell { x: i16, y: i16 },
    Object(u64),
}

impl TeamTarget {
    /// The target as a member's TarCom (`+0x2B4`) holds it.
    pub const fn target_kind(self) -> TargetKind {
        match self {
            Self::Cell { x, y } => TargetKind::Cell(x as u16, y as u16),
            Self::Object(id) => TargetKind::Entity(id),
        }
    }
}

impl From<TargetKind> for TeamTarget {
    /// A TarCom or ArchiveTarget (`+0x218`) as a team target.
    fn from(target: TargetKind) -> Self {
        match target {
            TargetKind::Cell(x, y) => Self::Cell {
                x: x as i16,
                y: y as i16,
            },
            TargetKind::Entity(id) => Self::Object(id),
        }
    }
}

/// One live team, as the world outside the team scripts reads it.
pub trait TeamView {
    /// The team's id; ids rise with construction (`TeamClass::Array` order).
    fn id(&self) -> u64;
    fn owner(&self) -> InternedId;
    fn team_type_id(&self) -> Option<InternedId>;
    fn script_id(&self) -> InternedId;
    /// The script line the team is on.
    fn cursor(&self) -> i32;
    /// The members, in the team's own order.
    fn members(&self) -> Box<dyn Iterator<Item = u64> + '_>;
    /// The TaskForce the team was built from.
    fn task_force_id(&self) -> Option<InternedId>;
    fn formed(&self) -> bool;
    fn under_strength(&self) -> bool;
    fn is_suspended(&self) -> bool;
}

/// The live teams, as the world outside the team scripts reads and tells
/// them. The team scripts (`vera20k-sim-teams`) implement it.
pub trait TeamRoster: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
    /// A copy of the whole roster, for the world's `Clone`.
    fn clone_roster(&self) -> Box<dyn TeamRoster>;

    /// The member's team (`FootClass+0x5D4`).
    fn team_of(&self, entity_id: u64) -> Option<u64>;
    /// The member's team and whether its TeamType is `IsBaseDefense=`.
    fn team_for_member(&self, entity_id: u64) -> Option<(u64, bool)>;
    /// Whether the member's team avoids threats on its paths.
    fn member_avoids_threats(&self, entity_id: u64) -> bool;
    /// The member's team's leaving-map byte; `None` outside a team.
    fn member_team_leaving_map(&self, entity_id: u64) -> Option<bool>;
    /// Whether any live team's leaving-map byte is clear. With none, no
    /// member's turn has a latch to set. This default cannot see the byte,
    /// so it answers whether there is any live team at all.
    fn has_any_unlatched_leaving_map(&self) -> bool {
        self.teams_in_order().next().is_some()
    }
    /// Whether the member is in a team whose leaving-map byte is clear: the
    /// one case in which an infantryman's turn in the playfield writes it
    /// ([`Self::mark_member_team_leaving_map`]).
    fn member_team_unlatched(&self, entity_id: u64) -> bool {
        self.member_team_leaving_map(entity_id) == Some(false)
    }
    /// Whether any live team holding an infantry member currently has its
    /// leaving-map byte clear. Defaults to [`Self::has_any_unlatched_leaving_map`].
    fn has_any_unlatched_infantry_team(&self) -> bool {
        self.has_any_unlatched_leaving_map()
    }
    /// Whether `entity_id` (an infantryman) belongs to a team whose
    /// leaving-map byte is clear. Defaults to [`Self::member_team_unlatched`].
    fn infantry_team_unlatched(&self, entity_id: u64) -> bool {
        self.member_team_unlatched(entity_id)
    }
    /// Whether the member's team is loadable; `None` outside a team.
    fn member_team_loadable(&self, entity_id: u64) -> Option<bool>;
    /// The member's team's TeamType.
    fn member_team_type(&self, entity_id: u64) -> Option<TeamTypeDefinition>;
    /// The team an object rejoins after its parasite lets go (`+0x434`).
    fn team_to_rejoin(&self, entity_id: u64) -> Option<u64>;
    fn team_type_waypoint(&self, team_type: InternedId) -> i32;
    /// The team's mind-control decision, for the controller it holds.
    fn mind_control_decision(&self, team_id: u64) -> Option<i32>;
    fn has_empty_leaving_team(&self, team_type: Option<InternedId>) -> bool;
    fn team(&self, team_id: u64) -> Option<&dyn TeamView>;
    /// TeamType6F1F70: the first live team of this exact type.
    fn first_team_of_type(&self, team_type: InternedId) -> Option<&dyn TeamView>;
    /// The live teams in `TeamClass::Array` order.
    fn teams_in_order(&self) -> Box<dyn Iterator<Item = &dyn TeamView> + '_>;
    /// Whether a live team still names the shared Dummy cell.
    fn retains_dummy_cell(&self, terrain: &ResolvedTerrainGrid) -> bool;
    fn hash_state(&self, current_frame: i32, hasher: &mut dyn Hasher);

    /// Latch the member's team's leaving-map byte.
    fn mark_member_team_leaving_map(&mut self, entity_id: u64);
    /// `TechnoClass::Fire @ 0x006FF7A3..0x006FF7E9`: the object remembers its
    /// team to rejoin.
    fn remember_team_to_rejoin(&mut self, entity_id: u64);
    /// Phobos `TechnoExt::ObjectKilledBy`: a member killed its team's focus.
    fn record_phobos_team_target_kill(&mut self, killer: u64, victim: u64);
    /// The object's destructor: its team to rejoin goes with it.
    fn object_deleted(&mut self, entity_id: u64);
    /// A pointer expired; answers whether any team named it.
    fn pointer_expired(&mut self, expired: u64, all: bool) -> bool;
    /// Detach70D554..70D57B: clear the teams' matching targets.
    fn detach_target(&mut self, target: TargetKind, terrain: Option<&ResolvedTerrainGrid>);
    /// Bring the teams' derived tables (the teams on script action 3 and
    /// those whose leaving-map byte is clear) up to the teams' writes.
    fn sync_action3_cache(&mut self);
    /// Bring the teams' derived tables plus the infantry-filtered unlatched
    /// table up to the teams' writes using live entity categories.
    fn sync_unlatched_infantry(&mut self, _entities: &EntityStore) {
        self.sync_action3_cache();
    }

    /// The TeamTypes, TaskForces, ScriptTypes and AITriggerTypes the teams
    /// are built from and run by.
    fn definitions(&self) -> &TeamDefinitions;
    /// Start over with `definitions` and no teams, as a scenario's start
    /// does: each AI trigger at its initial weight with no teams counted.
    fn install_definitions(&mut self, definitions: TeamDefinitions);
    /// The live teams as a save holds them. Fails only when the roster's
    /// state does not save in the record's shape.
    fn saved(&self) -> Result<SavedTeams, crate::util::save_codec::Error>;

    /// The member types each of `owner`'s teams that wants members still
    /// lacks, with the team's creation frame (`TeamClass+0x50`), in
    /// `TeamClass::Array` order.
    fn needs_of_house(
        &self,
        owner: InternedId,
        entities: &EntityStore,
    ) -> Vec<(i32, Vec<TeamMemberTypeIdentity>)>;

    /// `0x006EC300` for the member's team: whether the waypoint its script
    /// line moves at lies outside the playfield; false outside a team.
    fn member_team_is_moving_outside_playfield(
        &self,
        playfield_bounds: Option<PlayfieldBounds>,
        session: &ScenarioSession,
        terrain: Option<&ResolvedTerrainGrid>,
        member: u64,
    ) -> bool;

    /// The member with the highest `LeadershipRating=` (signed, the first in
    /// list order on a tie) among the live joined members, else the head
    /// (`0x006EE621..0x006EE683`, `0x006EFA2B..0x006EFA81`), also the
    /// shared GetLeader6EC3D0 called by House50D170.
    fn team_leader(
        &self,
        object_placement_scope_depth: u32,
        entities: &EntityStore,
        interner: &StringInterner,
        team_id: u64,
        rules: &RuleSet,
    ) -> Option<u64>;

    /// `TeamClass::Add_Member @ 0x006EA500`: after `Can_Add`,
    /// the object leaves its old team, counts against its entry (not when
    /// `constrained`), joins the head of the list, initiated only as the
    /// first member (`+0x689`), gives the team a centre if it has none
    /// (`Calc_Center`), marks the team altered (`+0x7D`/`+0x7E`) and takes
    /// the TeamType's `AreTeamMembersRecruitable=` as its team recruit byte
    /// (`+0x422`, which leaving does not restore).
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
    ) -> bool;

    /// The roster's side of `TeamClass::Remove_Member @ 0x006EA870`, which
    /// [`team_remove_member`] wraps with the member's own: `entity_id`
    /// stops counting against the first TaskForce entry of `member_type`
    /// and leaves `team_id`'s list; with no other member initiated the head
    /// is and the team loses its centre; the team is marked altered. False
    /// without the team.
    ///
    /// The caller has checked that `entity_id` is in `team_id`
    /// ([`Self::team_of`]): this does not, and counts the entry down
    /// either way. Only `team_remove_member` and its loop call it.
    fn drop_member(
        &mut self,
        team_id: u64,
        entity_id: u64,
        member_type: Option<TeamMemberTypeIdentity>,
    ) -> bool;

    /// Suspend team `team_id` (`+0x83`) for `duration` frames from `now`
    /// (`+0x64`/`+0x6C`), marked altered.
    fn suspend_team(&mut self, team_id: u64, now: i32, duration: i32);

    /// `TeamClass::Has_Entered_Map @ 0x006EC370`: no member of team `team_id`
    /// is outside the playfield (`+0x3D5`); an empty team answers true.
    fn team_has_entered_map(&self, entities: &EntityStore, team_id: u64) -> bool;

    /// `Assign_Mission_Target @ 0x006E9050`: a changed mission target
    /// releases the members that aimed or moved at the old one (Guard, then
    /// their destination and target cleared); the move target follows the
    /// mission target unless it had moved off it; a cell target off the
    /// playfield (`0x00578540`) sets leaving-map and clears every member's
    /// destination, one on it clears leaving-map.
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
    );

    /// FireAt's FireOnce team branch (`0x006FF905..0x006FF91C`): release
    /// the team's mission target through `Assign_Mission_Target @ 0x006E9050`,
    /// then mark its script action complete (`+0x80`). The cursor advances
    /// at the next ordinary Team AI visit, not during the shot. Membership,
    /// focus, member orders and the pending flag retain their existing owners.
    /// Native execution: `tools/projectile_oracle/fire_once.py`.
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
    );

    /// `TeamClass::Scan_Limit @ 0x006EC3A0`, from a Drive or Ship member's
    /// path tail (`0x004B2EB6`) when it stopped holding a target it cannot
    /// fire at: the team drops its mission target, and each member, in list
    /// order, its target (`vt+0x3C8`), then sets that member's Foot scan-limit
    /// byte (`+0x688`, `0x006EC3BD`). A refused class target assignment does
    /// not suppress the following latch write.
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
    );

    /// Trigger4 original6DEB6B brackets CreateTeam with A8E7AC. Recruiting
    /// remains in TeamAI's normal same-frame visit, using real class arrays.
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
    ) -> Option<u64>;

    /// `TeamClass::Took_Damage @ 0x006EB380`, from `FootClass::ReceiveDamage
    /// @ 0x004D7453` when member `member` took damage from `source` with a
    /// result other than none (0) and gone (5): unless the TeamType is
    /// `Suicide=`, a forming team loses its centre and reforms; a formed one
    /// does too for an `Annoyance=` TeamType, unless `source` is a member,
    /// the head is an aircraft or unarmed (`GetWeapon(0)`), or `source` is
    /// the team's move target. Nothing after those writes has an effect in
    /// stock gamemd (`0x006EB432..0x006EB477` ends in a discarded `WhatAmI`);
    /// Ares replaces that tail.
    fn team_took_damage(
        &mut self,
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        alliances: &HouseAlliances,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        binary_frame: u32,
        member: u64,
        source: Option<u64>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    );

    /// Team `team_id`'s stray distance; `Stray=` for a missing team.
    fn team_stray(&self, team_id: u64, rules: &RuleSet) -> i32;

    /// The rest of `TeamClass::Add_Member @ 0x006EA500` after the old team's
    /// Remove_Member (`0x006EA53D..0x006EA603`), for TaskForce entry `slot`,
    /// which Can_Add chose: the object counts against it (not when
    /// `constrained`), joins the head of the list and takes the team's
    /// group, Tag, centre and recruit byte. False only when the team is gone.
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
    ) -> bool;

    /// `TeamClass::~TeamClass @ 0x006E8DE0`, reached through the scalar
    /// deleting destructor (`vt+0x20`): the team's AI triggers record its
    /// outcome, then every member leaves, head first, and the team is gone.
    /// The house's and TeamType's live-team counts (`+0x566C`, `+0xDC`) are
    /// counted from the team list. The members' idle entries are left for
    /// the world caller, which applies them when its call returns.
    ///
    /// Sim-scale deviation (notes wait for the world caller): they apply
    /// after the team's Tag is cleared and the team is gone, not inside
    /// `0x006E8DE0`; an idle entry reads only its own object's team, already
    /// cleared.
    fn destroy_team(
        &mut self,
        substrate: &mut ObjectSubstrate,
        session: &ScenarioSession,
        object_placement_scope: &ObjectPlacementScope,
        houses: &Houses,
        triggers: &mut TriggerRuntime,
        team_id: u64,
        rules: &RuleSet,
    );

    /// TeamTypeClass::DestroyAll6F0A70, called by TAction5 at6DEB9A.
    /// The original walks the live array forward and revisits the index
    /// after deletion. Member release and AI feedback stay with destroy_team.
    /// This caller adds no RNG draws, timer writes or object-detach calls.
    fn destroy_teams_of_type(
        &mut self,
        substrate: &mut ObjectSubstrate,
        session: &ScenarioSession,
        object_placement_scope: &ObjectPlacementScope,
        houses: &Houses,
        triggers: &mut TriggerRuntime,
        team_type: crate::sim::intern::InternedId,
        rules: &RuleSet,
    );

    /// Original CreateTeam6F09C0 owner. The VM performs its shared Max gate
    /// and sole6E8A90 constructor; the Simulation resolves House and the
    /// Scenario-owned initial waypoint. Trigger4 calls with no explicit House,
    /// while House AI supplies itself, as4F8AAD does.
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
    ) -> Option<u64>;

    /// `TeamClass::TeamClass @ 0x006E8A90` called directly, with no `Max=`
    /// gate: Reinforcement65DD30 and team script action 18 (`0x006E96E4`).
    /// The constructor takes the TeamType's initial waypoint and its own Tag.
    fn construct_team_unlimited(
        &mut self,
        interner: &StringInterner,
        session: &ScenarioSession,
        rng: &mut SimRng,
        terrain: Option<&ResolvedTerrainGrid>,
        triggers: &mut TriggerRuntime,
        team_type: InternedId,
        owner: InternedId,
    ) -> Option<u64>;

    /// `TeamClass::Calc_Center @ 0x006EAEE0` for team `team_id`: stores the
    /// centre its live joined members give it.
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
    );
}

/// Read a world's teams out of its save: the definitions, and the live teams
/// for the team scripts to build theirs from.
pub fn read_saved<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<(TeamDefinitions, SavedTeams), D::Error> {
    saved::read(deserializer)
}

impl Clone for Box<dyn TeamRoster> {
    fn clone(&self) -> Self {
        self.clone_roster()
    }
}

// A save lists a world's teams as its definitions and then the roster's
// saved record, whoever the roster is.
impl Serialize for dyn TeamRoster {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let live = self
            .saved()
            .map_err(<S::Error as serde::ser::Error>::custom)?;
        saved::write(self.definitions(), &live, serializer)
    }
}
