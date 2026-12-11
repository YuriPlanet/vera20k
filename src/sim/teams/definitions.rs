//! The TeamTypes, TaskForces, ScriptTypes and AITriggerTypes of a scenario.
//!
//! Type data: read once at the scenario's start (`registry_install`), saved
//! with the world, and read by the team scripts to build and run teams. Two
//! writes come after that: the team creation's `Autocreate=` mark on a
//! TeamType it picked, and a reinforcement's Guard on an empty ScriptType.
//!
//! ## Dependency rules
//! - Names rules and plain values; never live teams or the team scripts.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::rules::ruleset::CountryIdx;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::intern::InternedId;
use crate::util::native_x87::NativeF64Bits;

use super::table::Definitions;
use super::{TeamMemberTypeIdentity, TeamTypeDefinition};

/// The TaskForce entries a team counts (`TeamClass+0x88`, six dwords); the
/// TaskForce reader (`rules::team_ai_ini`) reads keys 0 to 5 only.
pub const TASK_FORCE_SLOTS: usize = 6;

/// One resolved ScriptType action record.
///
/// This matches the `(action, argument)` pair read by `ScriptClass` instead of
/// promoting descriptive opcode names into a complete, guessed enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScriptAction {
    pub action_id: i32,
    pub argument: i32,
}

/// One resolved ScriptType program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScriptDefinition {
    pub id: InternedId,
    pub actions: Vec<TeamScriptAction>,
    pub source: TeamAiDefinitionSource,
}

/// One TaskForce requirement. `member_type` is the resolved native identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamTaskForceEntry {
    pub member_type: TeamMemberTypeIdentity,
    pub count: i32,
}

/// The TeamType-attached TaskForce definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamTaskForceDefinition {
    pub id: InternedId,
    /// Signed TaskForce `Group=` fallback consumed by Team recruitment.
    pub group: i32,
    pub entries: Vec<TeamTaskForceEntry>,
    pub source: TeamAiDefinitionSource,
}

/// The TeamType's other INI fields, beside the definition, and where it was
/// defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamTypeIniMetadata {
    /// ReadHouseType475540 called by6F1090; GetHouse6F2070 resolves it.
    #[serde(default)]
    pub(super) house: Option<TeamTypeHouse>,
    /// VeteranLevel(+A0), constructor default1; native reader6F1090.
    #[serde(default = "one")]
    pub(super) veteran_level: i32,
    /// Waypoint(+D4), constructor -1; ReadString64/FromLetters763690.
    #[serde(default = "minus_one")]
    pub(super) waypoint: i32,
    /// TeamType+B1, exact-case `UseTransportOrigin`: ctor6F0759 clears it;
    /// ReadBool5295F0 at6F122F retains its current value, store6F1234.
    /// Reinforcement65DBF9 selects TransportWaypoint instead of House edge.
    #[serde(default)]
    pub(super) use_transport_origin: bool,
    /// TeamType+D8, exact-case `TransportWaypoint`: ctor6F07A5 writes-1.
    /// ReadString64 at6F1461 uses ToLetters763610(current) as default,
    /// FromLetters763690 stores at6F1473 when the returned length is positive.
    /// Fixed AIMD and map rereads share this same definition input owner.
    #[serde(default = "minus_one")]
    pub(super) transport_waypoint: i32,
    #[serde(default)]
    pub(super) full: bool,
    #[serde(default)]
    pub(super) whiner: bool,
    /// `Max=` (`+0xB8`, constructor -1): a house's team limit of this type;
    /// negative is none.
    pub max_teams: i32,
    /// `Autocreate=` (`+0xA9`). The computer's team creation also sets it on
    /// every TeamType it picks (`0x006F0E51`); only recruitment reads it.
    pub autocreate: bool,
    pub are_team_members_recruitable: bool,
    /// `Reinforce=` (`+0xAB`, ReadBool at `0x006F11FB`, constructor 0): a
    /// formed team of the type recruits while it is not full (`0x006E9235`),
    /// and the unit choosers count it as needing members until it fills
    /// (`0x004FEC26`).
    #[serde(default)]
    pub(super) reinforce: bool,
    /// `Group=` (`+0x9C`, ReadInteger at `0x006F136C`, constructor -1): the
    /// team's group, else its TaskForce's (`TeamTypeClass::Get_Group @
    /// 0x006F1870`).
    #[serde(default = "minus_one")]
    pub(super) group: i32,
    /// TeamType+F2: `AvoidThreats=`; ctor6F07D9 clears it. ReadBool5295F0
    /// at6F1386 retains the prior byte by default and stores6F138B. Foot
    /// getter4DC760 returns1.0 for members of a type whose byte is set.
    #[serde(default)]
    pub(super) avoid_threats: bool,
    /// TeamType+B3: exact-case `OnTransOnly`; ctor6F0765 clears it.
    /// ReadBool5295F0 at6F12CB retains the prior byte, stored6F12D0.
    /// AddMember6EA58C..6EA5B0 restricts Tag inheritance to members whose
    /// type has signed Passengers>0 only while this byte is set.
    /// Executed reader/member controls: tools/spatial_oracle/team_creation.
    #[serde(default)]
    pub(super) on_trans_only: bool,
    /// `Recruiter=` (`+0xA8`, ReadBool at `0x006F1249`): recruitment passes
    /// over the group filter.
    #[serde(default)]
    pub(super) recruiter: bool,
    /// `Annoyance=` (`+0xA6`, ReadBool at `0x006F1193`): a formed team
    /// regroups when a member is hit (`0x006EB416`).
    #[serde(default)]
    pub(super) annoyance: bool,
    /// `GuardSlower=` (`+0xA7`, ReadBool at `0x006F11AD`): the centre counts
    /// slow members twice (`0x006EB24F`).
    #[serde(default)]
    pub(super) guard_slower: bool,
    /// `TransportsReturnOnUnload=` (`+0xF4`, ReadBool at `0x006F13EE`): a
    /// transport member keeps its ArchiveTarget as the script advances
    /// (`0x006E9393`); action 14 archives the loading cell there and action
    /// 8 sends the unloaded transport out of the team to it. A transport its
    /// riders fill ends action 14 on the no-transport arm unarchived, so
    /// action 8 gives it no destination, as in every retail TeamType with the
    /// key but the two Ivan teams.
    #[serde(default)]
    pub(super) transports_return_on_unload: bool,
    /// `MindControlDecision=` (`+0xC0`, ReadInt at `0x006F1139`, constructor
    /// 0 at `0x006F0781`): when not 0, the fate a member's mind control
    /// gives its captives (`CaptureManagerClass::DecideUnitFate @
    /// 0x00472586`), in place of the roll.
    #[serde(default)]
    pub(super) mind_control_decision: i32,
    /// `Droppod=` (`+0xB0`, ReadBool at `0x006F1215`, constructor 0 at
    /// `0x006F0753`): a member still in limbo keeps `Coordinate_Attack`
    /// busy (`0x006EB830..0x006EB847`).
    #[serde(default)]
    pub(super) droppod: bool,
    /// `OnlyTargetHouseEnemy=` (`+0xF7`, ReadBool at `0x006F13D4`,
    /// constructor 0 at `0x006F07F7`): action 0's scan, and the building
    /// actions 46 and 47 look for, take only the house's current enemy's.
    #[serde(default)]
    pub only_target_house_enemy: bool,
    /// `Loadable=` (`+0xA4`, ReadBool at `0x006F115F`, constructor 0 at
    /// `0x006F070B`): a member is a carrier the player's infantry may board
    /// (`0x0051EDD8..0x0051EDED`). No retail TeamType sets it.
    #[serde(default)]
    pub(super) loadable: bool,
    pub source: TeamAiDefinitionSource,
}

/// The fields above as the team scripts read them.
impl TeamTypeIniMetadata {
    pub fn house(&self) -> Option<TeamTypeHouse> {
        self.house
    }

    pub fn veteran_level(&self) -> i32 {
        self.veteran_level
    }

    pub fn waypoint(&self) -> i32 {
        self.waypoint
    }

    pub fn use_transport_origin(&self) -> bool {
        self.use_transport_origin
    }

    pub fn transport_waypoint(&self) -> i32 {
        self.transport_waypoint
    }

    pub fn full(&self) -> bool {
        self.full
    }

    pub fn reinforce(&self) -> bool {
        self.reinforce
    }

    pub fn group(&self) -> i32 {
        self.group
    }

    pub fn avoid_threats(&self) -> bool {
        self.avoid_threats
    }

    pub fn on_trans_only(&self) -> bool {
        self.on_trans_only
    }

    pub fn recruiter(&self) -> bool {
        self.recruiter
    }

    pub fn annoyance(&self) -> bool {
        self.annoyance
    }

    pub fn guard_slower(&self) -> bool {
        self.guard_slower
    }

    pub fn transports_return_on_unload(&self) -> bool {
        self.transports_return_on_unload
    }

    pub fn mind_control_decision(&self) -> i32 {
        self.mind_control_decision
    }

    pub fn droppod(&self) -> bool {
        self.droppod
    }

    pub fn loadable(&self) -> bool {
        self.loadable
    }

    /// Set `Reinforce=` in a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_reinforce_for_test(&mut self, reinforce: bool) {
        self.reinforce = reinforce;
    }

    /// Set `OnTransOnly=` in a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_on_trans_only_for_test(&mut self, on_trans_only: bool) {
        self.on_trans_only = on_trans_only;
    }

    /// Set `UseTransportOrigin=` in a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_use_transport_origin_for_test(&mut self, use_transport_origin: bool) {
        self.use_transport_origin = use_transport_origin;
    }

    /// Set `Droppod=` in a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_droppod_for_test(&mut self, droppod: bool) {
        self.droppod = droppod;
    }
}

/// A TeamType's `House=`: a country, or a multiplayer start position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TeamTypeHouse {
    Country(CountryIdx),
    PlayerAt(u8),
}

const fn one() -> i32 {
    1
}

const fn minus_one() -> i32 {
    -1
}

impl Default for TeamTypeIniMetadata {
    fn default() -> Self {
        Self {
            house: None,
            veteran_level: 1,
            waypoint: -1,
            use_transport_origin: false,
            transport_waypoint: -1,
            full: false,
            whiner: false,
            max_teams: -1,
            autocreate: false,
            are_team_members_recruitable: true,
            reinforce: false,
            group: -1,
            avoid_threats: false,
            on_trans_only: false,
            recruiter: false,
            annoyance: false,
            guard_slower: false,
            transports_return_on_unload: false,
            mind_control_decision: 0,
            droppod: false,
            only_target_house_enemy: false,
            loadable: false,
            source: TeamAiDefinitionSource::FixedAimd,
        }
    }
}

/// Native AITrigger owner mode retained by the Stage-A registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TeamAiTriggerOwner {
    All,
    Country(CountryIdx),
}

/// One resolved AITriggerType record: every field the raw reader at
/// `0x0041F580` stores, plus the lossless 18-token source. The computer's
/// team creation reads it; its running weight and counts are live state,
/// kept beside the teams.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamAiTriggerDefinition {
    pub id: InternedId,
    pub tokens: [String; 18],
    pub display_name: String,
    /// `+0xA4`.
    pub enabled: bool,
    /// `+0xDC`, the first TeamType.
    pub primary_team_type: Option<InternedId>,
    /// `+0xA0`/`+0xA8`; `None` is mode 0, which never qualifies.
    pub owner: Option<TeamAiTriggerOwner>,
    /// `+0xB0`, the house TechLevel it needs.
    pub threshold: i32,
    /// `+0x98`.
    pub condition: i32,
    /// `+0xD8`, the type the condition counts.
    pub object_type: Option<TeamMemberTypeIdentity>,
    /// `+0xE4..`: the condition's amount (`+0xE4`) and comparator (`+0xE8`)
    /// lead the 32 bytes.
    pub comparison_mask: [u8; 32],
    /// The initial weight (`+0xB8`), its minimum (`+0xC0`) and maximum
    /// (`+0xC8`).
    pub weights: [NativeF64Bits; 3],
    /// `+0xD0`.
    pub multiplayer: bool,
    /// `+0xAC`.
    pub side: i32,
    pub storage_flag_d1: bool,
    /// `+0xE0`, the second TeamType.
    pub secondary_team_type: Option<InternedId>,
    /// `+0xD2`, `+0xD3`, `+0xD4`.
    pub difficulty_enabled: [bool; 3],
    pub source: TeamAiDefinitionSource,
}

/// The TeamTypes, TaskForces, ScriptTypes and AITriggerTypes by name, and the
/// order each list was read in.
#[derive(Debug, Clone, Default)]
pub struct TeamDefinitions {
    pub(super) scripts: Definitions<TeamScriptDefinition>,
    pub(super) script_order: Vec<InternedId>,
    pub(super) task_forces: Definitions<TeamTaskForceDefinition>,
    pub(super) task_force_order: Vec<InternedId>,
    pub(super) team_types: Definitions<TeamTypeDefinition>,
    pub(super) team_type_ini: Definitions<TeamTypeIniMetadata>,
    pub(super) ai_triggers: BTreeMap<InternedId, TeamAiTriggerDefinition>,
    pub(super) ai_trigger_order: Vec<InternedId>,
    /// Phobos `TeamMember.ConsideredAs=`, by the candidate's own identity.
    /// Each vector keeps the INI order. `Can_Add_Member`/`Liberate_Member`
    /// scan TaskForce entries in order and accept the exact type or a listed
    /// one; missing-member removal tries the exact type first, then the list
    /// (`0x006EA6BE`, `0x006EA8E7`, `0x006EAD73`, `0x006EF57F`).
    pub(super) member_considered_as: BTreeMap<TeamMemberTypeIdentity, Vec<TeamMemberTypeIdentity>>,
}

impl TeamDefinitions {
    pub fn register_script(&mut self, definition: TeamScriptDefinition) {
        if !self.scripts.contains_key(&definition.id) {
            self.script_order.push(definition.id);
        }
        self.scripts.insert(definition.id, definition);
    }

    pub fn register_task_force(&mut self, definition: TeamTaskForceDefinition) {
        if !self.task_forces.contains_key(&definition.id) {
            self.task_force_order.push(definition.id);
        }
        self.task_forces.insert(definition.id, definition);
    }

    pub fn register_team_type(&mut self, definition: TeamTypeDefinition) {
        self.team_type_ini
            .get_or_insert_with(definition.id, TeamTypeIniMetadata::default);
        self.team_types.insert(definition.id, definition);
    }

    /// The TechnoTypes `actual` may be counted as, in `TeamMember.ConsideredAs=`
    /// order. Empty for a type without the key or with Phobos off.
    pub fn considered_as(&self, actual: TeamMemberTypeIdentity) -> &[TeamMemberTypeIdentity] {
        self.member_considered_as
            .get(&actual)
            .map_or(&[], Vec::as_slice)
    }

    /// Whether a candidate of type `actual` satisfies TaskForce entry type
    /// `target`: the native exact test, then the Phobos list.
    pub fn accepts(&self, actual: TeamMemberTypeIdentity, target: TeamMemberTypeIdentity) -> bool {
        actual == target || self.considered_as(actual).contains(&target)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_considered_as_for_test(
        &mut self,
        actual: TeamMemberTypeIdentity,
        targets: Vec<TeamMemberTypeIdentity>,
    ) {
        if targets.is_empty() {
            self.member_considered_as.remove(&actual);
        } else {
            self.member_considered_as.insert(actual, targets);
        }
    }

    /// The first TaskForce entry `TeamClass::Can_Add_Member @ 0x006EA6BE`
    /// and `Liberate_Member @ 0x006EA8E7` take candidate `actual` for: an
    /// entry whose type is the exact type or is in `actual`'s list, in entry
    /// order.
    pub fn entry_slot(
        &self,
        entries: &[TeamTaskForceEntry],
        actual: TeamMemberTypeIdentity,
    ) -> Option<usize> {
        entries
            .iter()
            .position(|entry| self.accepts(actual, entry.member_type))
    }

    /// Removes candidate `actual`'s first matching type from `needed`, as
    /// `TeamClass::GetTaskForceMissingMemberTypes @ 0x006EF57F`: the exact
    /// type wins wherever it appears; otherwise the considered list is tried
    /// in order and the first one still present is removed.
    pub fn remove_needed(
        &self,
        needed: &mut Vec<TeamMemberTypeIdentity>,
        actual: TeamMemberTypeIdentity,
    ) {
        if let Some(position) = needed.iter().position(|&needed| needed == actual) {
            needed.remove(position);
            return;
        }
        for target in self.considered_as(actual) {
            if let Some(position) = needed.iter().position(|needed| needed == target) {
                needed.remove(position);
                return;
            }
        }
    }

    /// Adds or replaces the AITriggerType. Its running weight and counts are
    /// the team scripts' to keep.
    pub fn register_ai_trigger(&mut self, definition: TeamAiTriggerDefinition) {
        if !self.ai_triggers.contains_key(&definition.id) {
            self.ai_trigger_order.push(definition.id);
        }
        self.ai_triggers.insert(definition.id, definition);
    }

    /// The team creation's write of `Autocreate=` (`+0xA9`, `0x006F0E51`) on
    /// a TeamType it picked.
    pub fn mark_autocreate(&mut self, team_type_id: InternedId) {
        if let Some(metadata) = self.team_type_ini.get_mut(&team_type_id) {
            metadata.autocreate = true;
        }
    }

    /// A reinforcement's write on its TeamType's ScriptType
    /// (`0x0065D90F..0x0065D970`): an empty program gains Guard(0). False
    /// for a ScriptType that is not defined.
    pub fn guard_empty_script(&mut self, id: InternedId) -> bool {
        let Some(script) = self.scripts.get_mut(&id) else {
            return false;
        };
        if script.actions.is_empty() {
            script.actions.push(TeamScriptAction {
                action_id: 5,
                argument: 0,
            });
        }
        true
    }

    /// A restored save's TaskForces: a team indexes its slot counts by entry
    /// position, so a saved TaskForce with more entries than
    /// [`TASK_FORCE_SLOTS`] can only come from a damaged save.
    pub fn validate_restored_task_forces(&self) -> Result<(), &'static str> {
        if self
            .task_forces
            .values()
            .any(|task_force| task_force.entries.len() > TASK_FORCE_SLOTS)
        {
            return Err("a TaskForce has more entries than a team has slots");
        }
        Ok(())
    }

    /// How many TaskForces, ScriptTypes, TeamTypes and AITriggerTypes there
    /// are, in that order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn registry_counts(&self) -> (usize, usize, usize, usize) {
        (
            self.task_forces.len(),
            self.scripts.len(),
            self.team_types.len(),
            self.ai_triggers.len(),
        )
    }

    /// The ScriptTypes in the order they were read.
    pub fn script_order(&self) -> &[InternedId] {
        &self.script_order
    }

    pub fn script(&self, id: InternedId) -> Option<&TeamScriptDefinition> {
        self.scripts.get(&id)
    }

    /// Every ScriptType, in name order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn scripts(
        &self,
    ) -> impl DoubleEndedIterator<Item = &TeamScriptDefinition> + ExactSizeIterator {
        self.scripts.values()
    }

    /// A stamp that changes whenever a ScriptType may have been written, for
    /// caches of what the scripts say. Neither saved nor hashed.
    pub fn script_writes(&self) -> u64 {
        self.scripts.writes()
    }

    /// The TaskForces in the order they were read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn task_force_order(&self) -> &[InternedId] {
        &self.task_force_order
    }

    pub fn task_force(&self, id: InternedId) -> Option<&TeamTaskForceDefinition> {
        self.task_forces.get(&id)
    }

    /// The AITriggerTypes in the order they were read.
    pub fn ai_trigger_order(&self) -> &[InternedId] {
        &self.ai_trigger_order
    }

    pub fn ai_trigger(&self, id: InternedId) -> Option<&TeamAiTriggerDefinition> {
        self.ai_triggers.get(&id)
    }

    pub fn team_type(&self, id: InternedId) -> Option<&TeamTypeDefinition> {
        self.team_types.get(&id)
    }

    /// Every TeamType, in name order.
    #[cfg(any(test, feature = "test-support"))]
    pub fn team_types(
        &self,
    ) -> impl DoubleEndedIterator<Item = &TeamTypeDefinition> + ExactSizeIterator {
        self.team_types.values()
    }

    pub fn team_type_ini(&self, id: InternedId) -> Option<&TeamTypeIniMetadata> {
        self.team_type_ini.get(&id)
    }

    /// A stamp that changes whenever a TeamType's INI fields may have been
    /// written. Neither saved nor hashed.
    pub fn team_type_ini_writes(&self) -> u64 {
        self.team_type_ini.writes()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn script_mut_for_test(&mut self, id: InternedId) -> Option<&mut TeamScriptDefinition> {
        self.scripts.get_mut(&id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn team_type_ini_mut_for_test(
        &mut self,
        id: InternedId,
    ) -> Option<&mut TeamTypeIniMetadata> {
        self.team_type_ini.get_mut(&id)
    }
}
