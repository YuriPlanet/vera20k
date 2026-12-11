//! The live teams as a save holds them.
//!
//! The team scripts own the live teams and their shape. A save is still
//! read, described and brought up from an older release where the team
//! scripts are not at hand, so this module holds the saved shape itself: a
//! record with the same names, order and field types as the team scripts'
//! own state, and nothing but serde to it. The team scripts turn their state
//! into the record and back through the save encoding
//! ([`SavedTeams::record`], [`SavedTeams::restore`]); a test beside them
//! compares the two layouts, so a field added to one and not the other fails
//! there instead of in a player's save.
//!
//! ## Dependency rules
//! - Names plain values and the team definitions; never the team scripts.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::util::native_x87::NativeF64Bits;
use crate::util::save_codec;

use super::TeamTypeDefinition;
use super::definitions::{
    TASK_FORCE_SLOTS, TeamAiTriggerDefinition, TeamDefinitions, TeamScriptDefinition,
    TeamTaskForceDefinition, TeamTypeIniMetadata,
};
use super::table::Definitions;

/// Every live team, the next team's id, the AI triggers' track records and
/// which team each object is in or goes back to, as saved. Only the team
/// scripts know what the fields mean.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTeams {
    teams: BTreeMap<u64, SavedTeam>,
    next_team_id: u64,
    #[serde(default)]
    ai_trigger_records: BTreeMap<InternedId, SavedTrackRecord>,
    #[serde(default)]
    member_team: BTreeMap<u64, u64>,
    #[serde(default)]
    rejoin_team: BTreeMap<u64, u64>,
}

impl SavedTeams {
    /// The record of `live`, the team scripts' own state, whose saved shape
    /// is this record's. Fails when the two shapes have drifted apart.
    pub fn record<T: Serialize>(live: &T) -> Result<Self, save_codec::Error> {
        whole(&save_codec::serialize(live)?)
    }

    /// A new world's: no team, and each AI trigger at its initial weight
    /// with no team counted.
    pub(super) fn of_new_world(definitions: &TeamDefinitions) -> Self {
        Self {
            ai_trigger_records: definitions
                .ai_trigger_order()
                .iter()
                .filter_map(|&id| {
                    let weight = definitions.ai_trigger(id)?.weights[0];
                    Some((
                        id,
                        SavedTrackRecord {
                            weight,
                            successes: 0,
                            attempts: 0,
                        },
                    ))
                })
                .collect(),
            ..Self::default()
        }
    }

    /// Whether the record holds a live team.
    pub(super) fn has_live_teams(&self) -> bool {
        !self.teams.is_empty()
    }

    /// The team scripts' own state out of the record. Fails when that state
    /// refuses the saved values, as a damaged save's.
    pub fn restore<T: DeserializeOwned>(&self) -> Result<T, save_codec::Error> {
        whole(&save_codec::serialize(self)?)
    }
}

/// Decode a `T` that is all of `bytes`: bytes left over mean the writer
/// saved a field the reader lacks.
fn whole<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, save_codec::Error> {
    let (value, rest) = save_codec::deserialize_with_remainder(bytes)?;
    if rest.is_empty() {
        Ok(value)
    } else {
        Err(<save_codec::Error as serde::de::Error>::custom(
            "the saved teams hold more than their record reads",
        ))
    }
}

/// `TeamScriptState` as saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "TeamScriptState")]
struct SavedTeam {
    id: u64,
    owner: InternedId,
    #[serde(default)]
    scout_house: Option<InternedId>,
    team_type_id: Option<InternedId>,
    task_force_id: Option<InternedId>,
    script_id: InternedId,
    cursor: i32,
    advance_pending: bool,
    has_been_full: bool,
    altered: bool,
    just_altered: bool,
    suspended: bool,
    suspend_timer: CdTimer,
    members: Vec<SavedMember>,
    slot_counts: [i32; TASK_FORCE_SLOTS],
    succeeded: bool,
    refusal: Option<SavedRefusal>,
    created_frame: i32,
    formed: bool,
    #[serde(default)]
    forced_active: bool,
    full_strength: bool,
    under_strength: bool,
    reforming: bool,
    leaving_map: bool,
    zone: Option<SavedTarget>,
    closest_member: Option<u64>,
    mission_target: Option<SavedTarget>,
    focus: Option<SavedTarget>,
    guard_timer: CdTimer,
    #[serde(default)]
    retarget: bool,
    #[serde(default)]
    phobos_wait_no_target_attempts: i32,
    #[serde(default)]
    phobos_wait_no_target_counter: i32,
    #[serde(default)]
    phobos_wait_no_target_timer: CdTimer,
    #[serde(default)]
    phobos_attack_item: Option<usize>,
    #[serde(default)]
    phobos_last_kill_was_team_target: bool,
    #[serde(default)]
    phobos_move_close_enough: Option<NativeF64Bits>,
    #[serde(default)]
    phobos_move_mission_end_mode: i32,
}

/// `TeamMember` as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "TeamMember")]
struct SavedMember {
    id: u64,
    initiated: bool,
}

/// `TeamTarget` as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "TeamTarget")]
enum SavedTarget {
    Cell { x: i16, y: i16 },
    Object(u64),
}

/// `TeamScriptRefusal` as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "TeamScriptRefusal")]
enum SavedRefusal {
    UnsupportedAction { action_id: i32 },
    InvalidArgument { action_id: i32, argument: i32 },
}

/// `AiTriggerTrackRecord` as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename = "AiTriggerTrackRecord")]
struct SavedTrackRecord {
    weight: NativeF64Bits,
    successes: i32,
    attempts: i32,
}

/// A world's teams as its save lists them: the definitions' fields, then the
/// live teams', in one struct under the name the saves have always used.
#[derive(Serialize)]
#[serde(rename = "TeamScriptVm")]
struct RosterOut<'a> {
    scripts: &'a Definitions<TeamScriptDefinition>,
    script_order: &'a [InternedId],
    task_forces: &'a Definitions<TeamTaskForceDefinition>,
    task_force_order: &'a [InternedId],
    team_types: &'a Definitions<TeamTypeDefinition>,
    team_type_ini: &'a Definitions<TeamTypeIniMetadata>,
    ai_triggers: &'a BTreeMap<InternedId, TeamAiTriggerDefinition>,
    ai_trigger_order: &'a [InternedId],
    member_considered_as:
        &'a BTreeMap<super::TeamMemberTypeIdentity, Vec<super::TeamMemberTypeIdentity>>,
    teams: &'a BTreeMap<u64, SavedTeam>,
    next_team_id: u64,
    ai_trigger_records: &'a BTreeMap<InternedId, SavedTrackRecord>,
    member_team: &'a BTreeMap<u64, u64>,
    rejoin_team: &'a BTreeMap<u64, u64>,
}

/// [`RosterOut`] as it is read back.
#[derive(Deserialize)]
#[serde(rename = "TeamScriptVm")]
struct RosterIn {
    scripts: Definitions<TeamScriptDefinition>,
    #[serde(default)]
    script_order: Vec<InternedId>,
    task_forces: Definitions<TeamTaskForceDefinition>,
    #[serde(default)]
    task_force_order: Vec<InternedId>,
    team_types: Definitions<TeamTypeDefinition>,
    #[serde(default)]
    team_type_ini: Definitions<TeamTypeIniMetadata>,
    #[serde(default)]
    ai_triggers: BTreeMap<InternedId, TeamAiTriggerDefinition>,
    #[serde(default)]
    ai_trigger_order: Vec<InternedId>,
    #[serde(default)]
    member_considered_as:
        BTreeMap<super::TeamMemberTypeIdentity, Vec<super::TeamMemberTypeIdentity>>,
    teams: BTreeMap<u64, SavedTeam>,
    next_team_id: u64,
    #[serde(default)]
    ai_trigger_records: BTreeMap<InternedId, SavedTrackRecord>,
    #[serde(default)]
    member_team: BTreeMap<u64, u64>,
    #[serde(default)]
    rejoin_team: BTreeMap<u64, u64>,
}

/// Write a world's teams into its save.
pub(super) fn write<S: serde::Serializer>(
    definitions: &TeamDefinitions,
    live: &SavedTeams,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    RosterOut {
        scripts: &definitions.scripts,
        script_order: &definitions.script_order,
        task_forces: &definitions.task_forces,
        task_force_order: &definitions.task_force_order,
        team_types: &definitions.team_types,
        team_type_ini: &definitions.team_type_ini,
        ai_triggers: &definitions.ai_triggers,
        ai_trigger_order: &definitions.ai_trigger_order,
        member_considered_as: &definitions.member_considered_as,
        teams: &live.teams,
        next_team_id: live.next_team_id,
        ai_trigger_records: &live.ai_trigger_records,
        member_team: &live.member_team,
        rejoin_team: &live.rejoin_team,
    }
    .serialize(serializer)
}

/// Read a world's teams out of its save.
pub(super) fn read<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<(TeamDefinitions, SavedTeams), D::Error> {
    let saved = RosterIn::deserialize(deserializer)?;
    let definitions = TeamDefinitions {
        scripts: saved.scripts,
        script_order: saved.script_order,
        task_forces: saved.task_forces,
        task_force_order: saved.task_force_order,
        team_types: saved.team_types,
        team_type_ini: saved.team_type_ini,
        ai_triggers: saved.ai_triggers,
        ai_trigger_order: saved.ai_trigger_order,
        member_considered_as: saved.member_considered_as,
    };
    let live = SavedTeams {
        teams: saved.teams,
        next_team_id: saved.next_team_id,
        ai_trigger_records: saved.ai_trigger_records,
        member_team: saved.member_team,
        rejoin_team: saved.rejoin_team,
    };
    Ok((definitions, live))
}
