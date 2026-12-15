//! Computer teams (`TeamClass`) and their scripts (`ScriptClass`), made from
//! the TeamType, TaskForce, ScriptType and AI trigger definitions the core
//! resolves at the scenario boundary (`sim::teams::TeamDefinitions`).
//!
//! The VM owns every live team, from its construction (`TeamTypeClass::
//! Create_Team @ 0x006F09C0`, called by the computer's team creation in
//! `sim::ai_team_creation`) to its destruction (`TeamClass::~TeamClass @
//! 0x006E8DE0`), which feeds the team's outcome back into the weight of every
//! AI trigger whose first TeamType it is; it also owns those AI triggers'
//! running weights. It owns each team's member list (`+0x54`) and, derived
//! from those, each member's team (`FootClass+0x5D4`).
//!
//! - `membership`: `Can_Add`, `Add_Member` and `Recruit`, with the
//!   destructor; the roster's side of `Remove_Member` is in `roster`.
//! - `team_ai`: each team's update (`TeamClass::AI @ 0x006E9140`) up to its
//!   script step, with `Recalc`, `Calc_Center`, `Regroup`, the
//!   under-strength retreat and a member's damage report.
//! - `actions`: the script step and the ported script actions.
//! - `super_actions`: the superweapon script actions 55 and 57.
//! - `orders`: the member virtuals team code calls.
//! - `team_array`: the live teams, with the index of the objects they name.
//! - `roster`: the team scripts as `sim::teams::TeamRoster`, the trait the
//!   other areas of the simulation reach them through.
//!
//! Each submodule lists its residuals. The TeamType's Tag (`+0xD0`, created
//! by the constructor `0x006E4DE0`) is not ported; no retail TeamType names
//! one.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

#[cfg(any(test, feature = "test-support"))]
use crate::rules::locomotor_type::MovementZone;
#[cfg(test)]
use crate::rules::object_type::ObjectCategory;
use crate::rules::rule_policy::TeamLimitScope;
use crate::rules::ruleset::GeneralRules;
#[cfg(any(test, feature = "test-support"))]
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::sim::paged_index::PagedIndex;
use crate::util::native_x87::{MaskedX87Chop53, MaskedX87Ordering, NativeF64Bits};

pub mod actions;
mod follow_friendlies;
#[cfg(all(test, tests_sim_teams))]
mod follow_friendlies_tests;
mod membership;
mod parallel_team;
mod reinforcements;
mod roster;
mod super_actions;
pub mod team_ai;
mod team_array;

#[cfg(any(test, feature = "test-support"))]
pub use roster::TeamRosterVmForTest;
#[cfg(any(test, feature = "test-support"))]
pub use roster::attach;
pub use roster::driver;

/// The methods the team scripts add to the world: each team's update, the
/// script actions, recruiting and reinforcements.
pub(crate) mod passes {
    pub(crate) use super::actions::{SimTeamActions, SimTeamAttack, SimTeamCoordinateMove};
    #[cfg(test)]
    pub(crate) use super::actions::{SimTeamPhobosAttack, SimTeamPhobosMove, SimTeamTransport};
    pub(crate) use super::follow_friendlies::SimTeamFollowFriendlies;
    pub(crate) use super::membership::SimTeamMembership;
    pub(crate) use super::reinforcements::SimTeamReinforcements;
    pub(crate) use super::roster::TeamRosterVm;
    pub(crate) use super::super_actions::SimTeamSuperActions;
    pub(crate) use super::team_ai::SimTeamAi;
}

pub use crate::sim::teams::TeamTarget;
pub use crate::sim::teams::member_type_identity;
pub(crate) use crate::sim::teams::{
    SavedTeams, TASK_FORCE_SLOTS, TeamAiTriggerDefinition, TeamAiTriggerOwner, TeamDefinitions,
    TeamMemberTypeIdentity, TeamScriptAction, TeamScriptDefinition, TeamTaskForceDefinition,
    TeamTaskForceEntry, TeamTypeDefinition, TeamTypeHouse,
};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use crate::sim::teams::{TeamAiInstallDiagnostic, TeamTypeIniMetadata};
pub(crate) use actions::team_assign_mission_target;
pub(crate) use actions::team_fire_once_complete;
pub(crate) use actions::team_scan_limit;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use actions::{member_team_is_moving_outside_playfield, team_leader};
#[cfg(test)]
pub(crate) use membership::team_can_add;
pub(crate) use membership::team_type_can_recruit;
pub use reinforcements::create_team;
use team_array::TeamArray;

/// An AI trigger's running track record: its weight (`+0xB8`, which the
/// raw reader writes and team destruction adjusts), and how many of its teams
/// succeeded (`+0x104`) and ended (`+0x108`); both counts start at 0 in the
/// constructor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct AiTriggerTrackRecord {
    weight: NativeF64Bits,
    successes: i32,
    attempts: i32,
}

impl AiTriggerTrackRecord {
    const fn new(weight: NativeF64Bits) -> Self {
        Self {
            weight,
            successes: 0,
            attempts: 0,
        }
    }

    pub(crate) const fn weight(&self) -> NativeF64Bits {
        self.weight
    }

    /// `AITriggerTypeClass::RegisterSuccess @ 0x0041FD60` (`succeeded`) or
    /// `RegisterFailure @ 0x0041FE20`, both in PC53/chop:
    /// - success: `w' = (SuccessWeightDelta + w) + max(0, n * (s/n - 0.5))`,
    ///   then `s` and `n` grow by one;
    /// - failure: `w' = (FailureWeightDelta + w) + min(0, n * ((s/n - 0.5) *
    ///   TrackRecordCoefficient))`, then `n` grows by one;
    ///
    /// where `n` is the attempts and `s` the successes (the adjustment is 0
    /// while `n <= 0`), and `w'` is stored as a double (`FST`) and clamped:
    /// `w'` below `min` or unordered with it (`FCOMP`, `TEST AH,0x1`) becomes
    /// `min`; the stored weight above `max` (`TEST AH,0x41`, so an unordered
    /// compare keeps it) becomes `max`.
    ///
    /// Exceptions are masked: an infinite Rules double (the three keys are
    /// ReadDouble into binary64, so about `1.8e308` and up, e.g. `1e309`, in
    /// the INI), the infinite weight it gives and the NaN an infinity times
    /// zero gives flow through the same instructions instead of trapping.
    fn record(
        &mut self,
        succeeded: bool,
        bounds: [NativeF64Bits; 2],
        rules: &AiTriggerFeedbackRules,
    ) {
        type X = MaskedX87Chop53;
        let zero = X::load_i32(0);
        let mut adjustment = zero;
        if self.attempts > 0 {
            let attempts = X::load_i32(self.attempts);
            let ratio = X::div(X::load_i32(self.successes), attempts);
            let mut record = X::sub(ratio, X::load_f64(NativeF64Bits::HALF));
            if !succeeded {
                record = X::mul(record, X::load_f64(rules.track_record_coefficient));
            }
            let product = X::mul(attempts, record);
            // `FCOM 0.0`: success keeps a product that is above or equal to
            // zero (`TEST AH,0x1`), failure one that is below, equal or
            // unordered (`TEST AH,0x41`).
            let keep = match X::compare(product, zero) {
                MaskedX87Ordering::Equal => true,
                MaskedX87Ordering::Greater => succeeded,
                MaskedX87Ordering::Less | MaskedX87Ordering::Unordered => !succeeded,
            };
            if keep {
                adjustment = product;
            }
        }
        let delta = if succeeded {
            rules.success_weight_delta
        } else {
            rules.failure_weight_delta
        };
        let weight = X::add(
            X::add(X::load_f64(delta), X::load_f64(self.weight)),
            adjustment,
        );
        self.weight = X::store_f64_masked_chop(weight);
        let [minimum, maximum] = bounds;
        if matches!(
            X::compare(weight, X::load_f64(minimum)),
            MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
        ) {
            self.weight = minimum;
        }
        if X::compare(X::load_f64(self.weight), X::load_f64(maximum)) == MaskedX87Ordering::Greater
        {
            self.weight = maximum;
        }
        if succeeded {
            self.successes = self.successes.wrapping_add(1);
        }
        self.attempts = self.attempts.wrapping_add(1);
    }
}

/// The Rules keys the team destructor reads for AI trigger feedback.
#[derive(Debug, Clone, Copy)]
struct AiTriggerFeedbackRules {
    /// `[General] AITriggerSuccessWeightDelta=` (`Rules+0xC0`).
    success_weight_delta: NativeF64Bits,
    /// `[General] AITriggerFailureWeightDelta=` (`Rules+0xC8`).
    failure_weight_delta: NativeF64Bits,
    /// `[General] AITriggerTrackRecordCoefficient=` (`Rules+0xD0`).
    track_record_coefficient: NativeF64Bits,
}

impl AiTriggerFeedbackRules {
    fn new(general: &GeneralRules) -> Self {
        Self {
            success_weight_delta: general.ai_trigger_success_weight_delta,
            failure_weight_delta: general.ai_trigger_failure_weight_delta,
            track_record_coefficient: general.ai_trigger_track_record_coefficient,
        }
    }
}

/// A candidate member passed to a test seam's TaskForce admission.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScriptMember {
    pub entity_id: u64,
    pub member_type: TeamMemberTypeIdentity,
}

/// The first action a team's script reached that VERA cannot run, kept for
/// diagnostics. The team stays on it, running everything else
/// `TeamClass::AI` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TeamScriptRefusal {
    UnsupportedAction {
        action_id: i32,
    },
    /// An argument naming no type VERA can use, past the end of the native
    /// array or without a definition.
    InvalidArgument {
        action_id: i32,
        argument: i32,
    },
}

/// One entry of a team's member list (`TeamClass+0x54`, linked through
/// `FootClass+0x5D8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TeamMember {
    id: u64,
    /// `FootClass+0x689`: the member has joined up. `Add_Member` sets it only
    /// on a team's first member (`0x006EA554..0x006EA55C`); the forming step,
    /// `Regroup` and the move routines set it once the member is within
    /// `Stray=` of the team's centre. Only team code reads it, and the Foot
    /// CRC; the byte outlives a removal natively, which nothing reads.
    initiated: bool,
}

/// Persistent `TeamClass` state (constructor `0x006E8A90`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScriptState {
    id: u64,
    owner: InternedId,
    /// Team+30, Script_Scout6EE800's selected House. Constructor6E8AB0
    /// clears it; Load6EC51E..527 fixes its pointer. It persists across
    /// action visits. Houses never retire during a Rust scenario; a new
    /// scenario replaces both registries, so entity-u64 expiry cannot alias it.
    #[serde(default)]
    scout_house: Option<InternedId>,
    team_type_id: Option<InternedId>,
    task_force_id: Option<InternedId>,
    script_id: InternedId,
    /// `ScriptClass+0x2C`, the current action; -1 before the first.
    cursor: i32,
    /// `+0x80`, StepCompleted: the next update moves to the next action and
    /// runs it (`0x006E9364..0x006E9440`).
    advance_pending: bool,
    /// `+0x78`, IsHasBeen: the team has been at full strength.
    has_been_full: bool,
    /// `+0x7D`, IsAltered: its members changed, so the next update runs
    /// `Recalc` (`0x006E917B`). Constructor set.
    altered: bool,
    /// `+0x7E`, set and cleared with `+0x7D`.
    just_altered: bool,
    /// `+0x83`, suspended by the base-defense response (`0x006EC250`) until
    /// its timer (`+0x64`/`+0x6C`) runs out.
    suspended: bool,
    suspend_timer: CdTimer,
    /// `+0x54`, head first: `Add_Member` prepends.
    members: Vec<TeamMember>,
    /// `+0x88`: the members counted against each TaskForce entry, which
    /// `Add_Member` raises for the first entry of the member's type.
    slot_counts: [i32; TASK_FORCE_SLOTS],
    /// `+0x84`: the team succeeded (script action 49). Its destruction then
    /// counts as its AI triggers' success.
    succeeded: bool,
    refusal: Option<TeamScriptRefusal>,
    /// `+0x50`, the construction frame: the unfilled-team dissolve clock and
    /// the unit choosers' earliest team.
    created_frame: i32,
    /// `+0x7F`, IsMoving: the team has formed and runs its script.
    formed: bool,
    /// +77, set by reinforcement creation65DD64. It permits a partial Team
    /// to start and initiates every member at the formation slot6E91B5.
    #[serde(default)]
    forced_active: bool,
    /// `+0x79`, IsFullStrength: it has as many members as its TaskForce.
    full_strength: bool,
    /// `+0x7A`, IsUnderStrength. Constructor set.
    under_strength: bool,
    /// `+0x7B`, IsReforming: it regroups before its script goes on.
    reforming: bool,
    /// `+0x82`, IsLeavingMap: its mission target is a cell off the playfield.
    leaving_map: bool,
    /// `+0x34`, Zone: the team's centre.
    zone: Option<TeamTarget>,
    /// `+0x38`, ClosestMember.
    closest_member: Option<u64>,
    /// `+0x3C`, the mission target; only `Assign_Mission_Target` writes it.
    mission_target: Option<TeamTarget>,
    /// `+0x40`, the target: `Coordinate_Move` moves the members to it,
    /// `Coordinate_Attack` has them attack it.
    focus: Option<TeamTarget>,
    /// `+0x58`, script action 5's guard timer.
    guard_timer: CdTimer,
    /// `+0x81`: `Coordinate_Attack` found the leader unable to fire at the
    /// target (`0x006EB5D2`); the next step runs the action afresh without
    /// one (`0x006E940F..0x006E942F`).
    #[serde(default)]
    retarget: bool,
    /// Phobos `TeamExt::WaitNoTargetAttempts`: the retries action 12000
    /// leaves for the next attack action (negative is unlimited).
    #[serde(default)]
    phobos_wait_no_target_attempts: i32,
    /// Phobos `TeamExt::WaitNoTargetCounter`: non-zero while a no-target
    /// action is parked for the timer below.
    #[serde(default)]
    phobos_wait_no_target_counter: i32,
    /// Phobos `TeamExt::WaitNoTargetTimer`: the 30-frame pause after an
    /// attack found no target.
    #[serde(default)]
    phobos_wait_no_target_timer: CdTimer,
    /// Phobos `TeamExt::IdxSelectedObjectFromAIList`: the `[AITargetTypes]`
    /// entry a `RandomAttackType…` action drew, kept until a no-target scan
    /// or a plain list action clears it.
    #[serde(default)]
    phobos_attack_item: Option<usize>,
    /// Phobos `TeamExt::LastKillWasTeamTarget`: set by a member's kill when
    /// the victim was the team focus, consumed by the next attack action.
    #[serde(default)]
    phobos_last_kill_was_team_target: bool,
    /// Phobos `TeamExt::CloseEnough`, in cells. `None` is the native
    /// constructor's -1 and asks for `[General] CloseEnough=`; a set value
    /// keeps the native double's exact bits so the save round-trip preserves it.
    #[serde(default)]
    phobos_move_close_enough: Option<NativeF64Bits>,
    /// Phobos `TeamExt::MoveMissionEndMode`: 0 leader, 1 any member, 2 all
    /// members. Native starts at 0; 12002 only accepts 0..=2.
    #[serde(default)]
    phobos_move_mission_end_mode: i32,
}

impl TeamScriptState {
    /// The saved `TeamExt::CloseEnough` bits; `None` means use the rules.
    #[cfg(any(test, feature = "test-support"))]
    pub fn phobos_move_close_enough(&self) -> Option<NativeF64Bits> {
        self.phobos_move_close_enough
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    /// `TeamClass::AI`'s empty-team test after the recruit loop
    /// (`0x006E929B..0x006E92D8`): with no members (`+0x54`), a team that has
    /// been full (`+0x78`) or, in a multiplayer game, one whose age
    /// (`Frame - +0x50`, wrapping) is above `DissolveUnfilledTeamDelay=`
    /// (signed) is destroyed.
    fn dissolves(&self, current_frame: i32, unfilled_team_timeout: Option<i32>) -> bool {
        self.members.is_empty()
            && (self.has_been_full
                || unfilled_team_timeout.is_some_and(|timeout| {
                    current_frame.wrapping_sub(self.created_frame) > timeout
                }))
    }

    pub fn owner(&self) -> InternedId {
        self.owner
    }

    pub fn team_type_id(&self) -> Option<InternedId> {
        self.team_type_id
    }

    pub(crate) fn task_force_id(&self) -> Option<InternedId> {
        self.task_force_id
    }

    pub(crate) fn under_strength(&self) -> bool {
        self.under_strength
    }

    pub(crate) fn is_suspended(&self) -> bool {
        self.suspended
    }

    pub fn script_id(&self) -> InternedId {
        self.script_id
    }

    pub fn cursor(&self) -> i32 {
        self.cursor
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_pending(&self) -> bool {
        self.advance_pending
    }

    /// The member ids in list order, head (the newest) first.
    pub fn members(&self) -> impl Iterator<Item = u64> + '_ {
        self.members.iter().map(|member| member.id)
    }

    /// The native Foot+5D8 successor, derived from this owner's member list.
    /// Callers cache it before callbacks that can unlink the current member.
    /// No second retained link list is stored or restored.
    pub(super) fn next_member_after(&self, current: u64) -> Option<u64> {
        self.members
            .windows(2)
            .find(|pair| pair[0].id == current)
            .map(|pair| pair[1].id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn member_count(&self) -> usize {
        self.members.len()
    }

    /// Read-only observation of the existing TaskForce counting owner for
    /// cross-module native destructor comparisons. It never mutates the Team.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn taskforce_counts_for_test(&self) -> [i32; 6] {
        self.slot_counts
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn response_suspension_state(&self) -> (bool, bool, bool, i32, i32) {
        (
            self.altered,
            self.just_altered,
            self.suspended,
            self.suspend_timer.start_frame(),
            self.suspend_timer.duration(),
        )
    }

    #[cfg(test)]
    pub fn succeeded(&self) -> bool {
        self.succeeded
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn refusal(&self) -> Option<TeamScriptRefusal> {
        self.refusal
    }

    pub fn formed(&self) -> bool {
        self.formed
    }

    /// The team's mission target, for cross-module script tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mission_target_for_test(&self) -> Option<TeamTarget> {
        self.mission_target
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_mission_target_for_test(&mut self, target: Option<TeamTarget>) {
        self.mission_target = target;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn focus_for_test(&self) -> Option<TeamTarget> {
        self.focus
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_focus_for_test(&mut self, focus: Option<TeamTarget>) {
        self.focus = focus;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_advance_pending_for_test(&mut self, value: bool) {
        self.advance_pending = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cursor_for_test(&mut self, cursor: i32) {
        self.cursor = cursor;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_team_type_id_for_test(&mut self, id: Option<InternedId>) {
        self.team_type_id = id;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn guard_timer_for_test(&self) -> crate::sim::timer::CdTimer {
        self.guard_timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn zone_for_test(&self) -> Option<TeamTarget> {
        self.zone
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_zone_for_test(&mut self, zone: Option<TeamTarget>) {
        self.zone = zone;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn scout_house_for_test(&self) -> Option<InternedId> {
        self.scout_house
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_scout_house_for_test(&mut self, house: Option<InternedId>) {
        self.scout_house = house;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn altered_for_test(&self) -> bool {
        self.altered
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn phobos_attack_item_for_test(&self) -> Option<usize> {
        self.phobos_attack_item
    }

    /// The saved `MoveMissionEndMode`: 0 leader, 1 any member, 2 all members.
    #[cfg(any(test, feature = "test-support"))]
    pub fn phobos_move_mission_end_mode_for_test(&self) -> i32 {
        self.phobos_move_mission_end_mode
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_phobos_move_mission_end_mode_for_test(&mut self, mode: i32) {
        self.phobos_move_mission_end_mode = mode;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_phobos_move_close_enough_for_test(&mut self, value: Option<NativeF64Bits>) {
        self.phobos_move_close_enough = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_member_initiated_for_test(&mut self, idx: usize, initiated: bool) {
        self.members[idx].initiated = initiated;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn phobos_wait_no_target_attempts_for_test(&self) -> i32 {
        self.phobos_wait_no_target_attempts
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn phobos_wait_no_target_counter_for_test(&self) -> i32 {
        self.phobos_wait_no_target_counter
    }

    pub(crate) const fn created_frame(&self) -> i32 {
        self.created_frame
    }

    /// The unit choosers' filter (`0x004FEC20..0x004FEC47`): a team still
    /// wants members while its TeamType is `Reinforce=` and it is not full
    /// (`+0x79`), or while it is neither forced (`+0x77`, which only
    /// reinforcements set: `reinforcements.rs`) nor has been full (`+0x78`).
    pub(crate) const fn wants_members(&self, reinforce: bool) -> bool {
        (reinforce && !self.full_strength) || (!self.forced_active && !self.has_been_full)
    }

    /// The selector's cancel test (`0x006F0E05..0x006F0E11`): the team is
    /// still forming (`!+0x7F`) or regrouping (`+0x7B`).
    pub(crate) const fn is_forming(&self) -> bool {
        !self.formed || self.reforming
    }
}

/// One source of truth for live membership. A missing page answers
/// immediately, including for members of a disbanded team. Saves retain
/// the ordered member-to-team map independently of the page layout.
type MemberTeams = PagedIndex<u64>;

/// Derived tables of the live teams (VERA-only), which hot reads ask instead
/// of a member's team and its script: the formed teams on script action 3
/// (`MoveToWaypoint`) with the action's waypoint, for the reachability
/// checks, and the teams whose leaving-map byte is clear, for the
/// post-movement plans of infantry. Both are in id order.
///
/// [`TeamScriptVm::sync_action3_cache`] brings them up to the teams' writes,
/// reading again only the teams written, added or removed since
/// (`TeamArray::take_changed`): every team after a load, a walk of every
/// team for writing or a change of the scripts. They are stamped with
/// `(teams.writes(), scripts.writes())`, and a read while either has moved
/// on asks the teams instead. Never saved or hashed: a load and a clone of
/// the world start from what the teams hold. Debug builds under the
/// live-read check compare every sync and every answer with the teams.
#[derive(Debug, Default)]
struct DerivedTeams {
    stamp: Option<(u64, u64)>,
    action3: Vec<(u64, i32)>,
    action3_index: PagedIndex<i32>,
    unlatched: Vec<u64>,
    unlatched_index: PagedIndex<()>,
    /// Cached `(script_writes, any_script_has_action3)` so worlds with no
    /// MoveToWaypoint (action 3) script skip per-team script lookups.
    any_script_action3: Option<(u64, bool)>,
    /// Team derived-write generation at which `unlatched_infantry_index` was
    /// last synced against live categories.
    infantry_stamp: Option<u64>,
    /// Team IDs changed since the last infantry sync, forwarded across
    /// `sync_action3_cache` so `sync_unlatched_infantry` stays incremental.
    infantry_pending: Vec<u64>,
    /// Whether `sync_unlatched_infantry` must rebuild from `unlatched`.
    infantry_needs_rebuild: bool,
    /// O(1) set of team IDs in `unlatched` that hold at least one infantry
    /// member.
    unlatched_infantry_index: PagedIndex<()>,
    /// Scratch for the ids of the teams changed since the last sync.
    changed: Vec<u64>,
}

/// A copy of the teams reads them afresh at its first sync.
impl Clone for DerivedTeams {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl DerivedTeams {
    /// Threshold beyond which incremental `Vec` updates to `unlatched` fall
    /// back to a single linear pass over the live teams.
    const UNLATCHED_REBUILD_FLIPS: usize = 32;

    /// Whether any registered script contains action 3, cached per
    /// `definitions.script_writes()`.
    fn has_any_action3_script(&mut self, definitions: &TeamDefinitions) -> bool {
        let script_writes = definitions.script_writes();
        if let Some((cached_writes, has_any)) = self.any_script_action3
            && cached_writes == script_writes
        {
            return has_any;
        }
        let has_any = definitions.script_order().iter().any(|&id| {
            definitions
                .script(id)
                .is_some_and(|script| script.actions.iter().any(|action| action.action_id == 3))
        });
        self.any_script_action3 = Some((script_writes, has_any));
        has_any
    }

    /// The waypoint of `team`'s current action while it is formed and on
    /// action 3.
    fn action3_waypoint(definitions: &TeamDefinitions, team: &TeamScriptState) -> Option<i32> {
        if !team.formed {
            return None;
        }
        script_action_at(definitions.script(team.script_id), team.cursor)
            .filter(|action| action.action_id == 3)
            .map(|action| action.argument)
    }

    /// Read every team again.
    fn rebuild(&mut self, teams: &TeamArray, definitions: &TeamDefinitions) {
        let has_action3 = self.has_any_action3_script(definitions);
        self.action3.clear();
        self.action3_index.clear();
        self.unlatched.clear();
        self.unlatched_index.clear();
        for (&id, team) in teams.iter() {
            if has_action3 && let Some(waypoint) = Self::action3_waypoint(definitions, team) {
                self.action3.push((id, waypoint));
                self.action3_index.insert(id, waypoint);
            }
            if !team.leaving_map {
                self.unlatched.push(id);
                self.unlatched_index.insert(id, ());
            }
        }
    }

    /// Incrementally refresh the listed changed team IDs.
    fn refresh_changed(&mut self, teams: &TeamArray, definitions: &TeamDefinitions, changed: &[u64]) {
        let has_action3 = self.has_any_action3_script(definitions);
        if !has_action3 && !self.action3.is_empty() {
            self.action3.clear();
            self.action3_index.clear();
        }
        let mut unlatched_flips = 0usize;
        for &id in changed {
            let team = teams.get(&id);
            if has_action3 {
                let waypoint = team.and_then(|team| Self::action3_waypoint(definitions, team));
                if self.action3_index.get(&id).copied() != waypoint {
                    match (
                        self.action3.binary_search_by_key(&id, |&(team, _)| team),
                        waypoint,
                    ) {
                        (Ok(at), Some(waypoint)) => {
                            self.action3[at].1 = waypoint;
                            self.action3_index.insert(id, waypoint);
                        }
                        (Ok(at), None) => {
                            self.action3.remove(at);
                            self.action3_index.remove(&id);
                        }
                        (Err(at), Some(waypoint)) => {
                            self.action3.insert(at, (id, waypoint));
                            self.action3_index.insert(id, waypoint);
                        }
                        (Err(_), None) => {}
                    }
                }
            }
            let now_unlatched = team.is_some_and(|team| !team.leaving_map);
            let was_unlatched = self.unlatched_index.contains_key(&id);
            if was_unlatched != now_unlatched {
                if now_unlatched {
                    self.unlatched_index.insert(id, ());
                } else {
                    self.unlatched_index.remove(&id);
                }
                unlatched_flips += 1;
                if unlatched_flips <= Self::UNLATCHED_REBUILD_FLIPS {
                    match (self.unlatched.binary_search(&id), now_unlatched) {
                        (Ok(at), false) => {
                            self.unlatched.remove(at);
                        }
                        (Err(at), true) => self.unlatched.insert(at, id),
                        _ => {}
                    }
                }
            }
        }
        if unlatched_flips > Self::UNLATCHED_REBUILD_FLIPS {
            self.unlatched.clear();
            for (&id, team) in teams.iter() {
                if !team.leaving_map {
                    self.unlatched.push(id);
                }
            }
        }
    }

    /// Rebuild the infantry-only unlatched team index from `self.unlatched`.
    fn rebuild_unlatched_infantry(
        &mut self,
        teams: &TeamArray,
        is_infantry: &impl Fn(u64) -> bool,
    ) {
        self.unlatched_infantry_index.clear();
        for &id in &self.unlatched {
            let Some(team) = teams.get(&id) else {
                continue;
            };
            if team.members.iter().any(|member| is_infantry(member.id)) {
                self.unlatched_infantry_index.insert(id, ());
            }
        }
    }

    /// Incrementally refresh team `id` in `unlatched_infantry_index`.
    fn refresh_unlatched_infantry_team(
        &mut self,
        teams: &TeamArray,
        id: u64,
        is_infantry: &impl Fn(u64) -> bool,
    ) {
        let now_has_infantry = teams.get(&id).is_some_and(|team| {
            !team.leaving_map && team.members.iter().any(|member| is_infantry(member.id))
        });
        if now_has_infantry {
            self.unlatched_infantry_index.insert(id, ());
        } else if self.unlatched_infantry_index.contains_key(&id) {
            self.unlatched_infantry_index.remove(&id);
        }
    }

    /// Whether the tables hold what a read of every team finds.
    fn matches(&self, teams: &TeamArray, definitions: &TeamDefinitions) -> bool {
        let mut fresh = Self::default();
        fresh.rebuild(teams, definitions);
        fresh.action3 == self.action3
            && fresh.unlatched == self.unlatched
            && self.action3_index.len() == self.action3.len()
            && self.unlatched_index.len() == self.unlatched.len()
    }
}

/// Owns resolved TeamType/TaskForce/ScriptType definitions and live TeamClass
/// state.
#[derive(Debug, Clone, Default)]
pub struct TeamScriptVm {
    /// The TeamTypes, TaskForces, ScriptTypes and AITriggerTypes the teams
    /// are built from and run by.
    definitions: TeamDefinitions,
    /// Live teams by id, which increases with construction, so key order is
    /// TeamClass::Array order.
    teams: TeamArray,
    next_team_id: u64,
    /// Each AI trigger's running weight and track record, set at its
    /// registration.
    ai_trigger_records: BTreeMap<InternedId, AiTriggerTrackRecord>,
    /// Each member's team (`FootClass+0x5D4`), derived from the teams' member
    /// lists: only [`Self::link_member`] and [`Self::unlink_member`] (and the
    /// head drop in [`Self::pointer_expired`]) change either, and it is saved
    /// with them.
    member_team: MemberTeams,
    /// Each object's team to rejoin (`TechnoClass+0x434`): a
    /// `RejoinTeamIfLimboed=` Foot's team as it LimboLaunches at an Infantry
    /// target (`TechnoClass::Fire @ 0x006FF7A3..0x006FF7E9`), which its
    /// parasite release re-adds it to (`0x0062A3AD..0x0062A3BC`,
    /// `0x0062A74A..0x0062A759`). Like the field it outlives the rejoin, and a
    /// jump outside a team keeps it; it goes with the team
    /// (`TechnoClass::PointerExpired @ 0x00707BB2`) or the object's
    /// destructor, not its Limbo or UnInit.
    rejoin_team: BTreeMap<u64, u64>,
    /// Scratch for a script action's copy of a team's member ids
    /// ([`Self::copy_members`]), kept so the walks allocate once
    /// per match instead of once per team per step. Empty between walks;
    /// saves and the state hash leave it out.
    member_ids: Vec<u64>,
    /// Scratch for team IDs returned by pointer-expiry and detach queries.
    naming_scratch: Vec<u64>,
    derived: DerivedTeams,
    /// Reusable per-pass parallel team planning scratch; never saved or
    /// hashed, and cloned worlds start empty.
    pass_prep: parallel_team::TeamPassPrep,
}

/// The live teams as they are saved: [`TeamScriptVm`]'s saved fields, in
/// the order and under the names of the core's record of them
/// (`sim::teams::SavedTeams`).
#[derive(Serialize)]
#[serde(rename = "SavedTeams")]
struct LiveTeamsRef<'a> {
    teams: &'a TeamArray,
    next_team_id: u64,
    ai_trigger_records: &'a BTreeMap<InternedId, AiTriggerTrackRecord>,
    member_team: &'a MemberTeams,
    rejoin_team: &'a BTreeMap<u64, u64>,
}

/// [`LiveTeamsRef`] as it is read back.
#[derive(Deserialize)]
#[serde(rename = "SavedTeams")]
struct LiveTeams {
    teams: TeamArray,
    next_team_id: u64,
    #[serde(default)]
    ai_trigger_records: BTreeMap<InternedId, AiTriggerTrackRecord>,
    #[serde(default)]
    member_team: MemberTeams,
    #[serde(default)]
    rejoin_team: BTreeMap<u64, u64>,
}

impl TeamScriptVm {
    /// Bring the derived team tables ([`DerivedTeams`]: the teams on script
    /// action 3 and the teams whose leaving-map byte is clear) up to the
    /// teams' writes. A no-op while neither the teams nor the scripts have
    /// been written since the last sync; otherwise it reads again only the
    /// teams written, added or removed since, or every team after a load, a
    /// walk of every team for writing or a change of the scripts.
    pub(crate) fn sync_action3_cache(&mut self) {
        let stamp = (self.teams.derived_writes(), self.definitions.script_writes());
        if self.derived.stamp == Some(stamp) {
            return;
        }
        let mut changed = std::mem::take(&mut self.derived.changed);
        let listed = self.teams.take_changed(&mut changed);
        let scripts_kept = self
            .derived
            .stamp
            .is_some_and(|(_, scripts)| scripts == stamp.1);
        if listed && scripts_kept {
            if changed.len() > 1 {
                changed.sort_unstable();
                changed.dedup();
            }
            self.derived
                .refresh_changed(&self.teams, &self.definitions, &changed);
        } else {
            self.derived.rebuild(&self.teams, &self.definitions);
        }
        if self.derived.infantry_stamp.is_some() && self.derived.infantry_stamp != Some(stamp.0) {
            if listed && !self.derived.infantry_needs_rebuild {
                let cap = self.teams.len() / 2 + 64;
                if self.derived.infantry_pending.len() + changed.len() > cap {
                    self.derived.infantry_needs_rebuild = true;
                    self.derived.infantry_pending.clear();
                } else {
                    self.derived.infantry_pending.extend_from_slice(&changed);
                }
            } else {
                self.derived.infantry_needs_rebuild = true;
                self.derived.infantry_pending.clear();
            }
        }
        changed.clear();
        self.derived.changed = changed;
        self.derived.stamp = Some(stamp);
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || self.derived.matches(&self.teams, &self.definitions),
            "the derived team tables disagree with the teams after a sync"
        );
    }

    /// Bring both the derived team tables and the infantry-filtered unlatched
    /// team index up to the teams' writes using live entity categories.
    pub(crate) fn sync_unlatched_infantry(&mut self, entities: &crate::sim::entity_store::EntityStore) {
        self.sync_unlatched_infantry_with(|id| {
            entities
                .get(id)
                .is_some_and(|entity| entity.category() == crate::map::entities::EntityCategory::Infantry)
        });
    }

    fn sync_unlatched_infantry_with(&mut self, is_infantry: impl Fn(u64) -> bool) {
        let stamp = (self.teams.derived_writes(), self.definitions.script_writes());
        if self.derived.stamp == Some(stamp) && self.derived.infantry_stamp == Some(stamp.0) {
            return;
        }
        let mut changed = std::mem::take(&mut self.derived.changed);
        let base_current = self.derived.stamp == Some(stamp);
        let mut listed = true;
        if !base_current {
            listed = self.teams.take_changed(&mut changed);
            let scripts_kept = self
                .derived
                .stamp
                .is_some_and(|(_, scripts)| scripts == stamp.1);
            if listed && scripts_kept {
                if changed.len() > 1 {
                    changed.sort_unstable();
                    changed.dedup();
                }
                self.derived
                    .refresh_changed(&self.teams, &self.definitions, &changed);
            } else {
                self.derived.rebuild(&self.teams, &self.definitions);
            }
            self.derived.stamp = Some(stamp);
        }
        if self.derived.infantry_stamp != Some(stamp.0) {
            if listed && self.derived.infantry_stamp.is_some() && !self.derived.infantry_needs_rebuild
            {
                let mut pending = std::mem::take(&mut self.derived.infantry_pending);
                for &id in &pending {
                    self.derived
                        .refresh_unlatched_infantry_team(&self.teams, id, &is_infantry);
                }
                if !base_current {
                    for &id in &changed {
                        self.derived
                            .refresh_unlatched_infantry_team(&self.teams, id, &is_infantry);
                    }
                }
                pending.clear();
                self.derived.infantry_pending = pending;
            } else {
                self.derived
                    .rebuild_unlatched_infantry(&self.teams, &is_infantry);
                self.derived.infantry_pending.clear();
                self.derived.infantry_needs_rebuild = false;
            }
            self.derived.infantry_stamp = Some(stamp.0);
        }
        changed.clear();
        self.derived.changed = changed;
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || self.derived.matches(&self.teams, &self.definitions),
            "the derived team tables disagree with the teams after an infantry sync"
        );
    }

    /// Whether the derived team tables are up to the teams' and the scripts'
    /// writes ([`Self::sync_action3_cache`]).
    #[inline]
    fn derived_current(&self) -> bool {
        self.derived.stamp == Some((self.teams.derived_writes(), self.definitions.script_writes()))
    }

    /// Cached [`Self::team_step_waypoint`] for `member`'s team, avoiding map
    /// lookups when no live team is on action 3.
    #[inline]
    pub(super) fn member_action3_waypoint(&self, member: u64) -> Option<i32> {
        let out = if self.derived_current() {
            if self.derived.action3.is_empty() {
                None
            } else {
                let &team_id = self.member_team.get(&member)?;
                self.derived.action3_index.get(&team_id).copied()
            }
        } else {
            self.member_team
                .get(&member)
                .and_then(|&team_id| self.team_step_waypoint(team_id))
        };
        debug_assert_eq!(
            out,
            self.member_team
                .get(&member)
                .and_then(|&team_id| self.team_step_waypoint(team_id)),
            "the derived action-3 table disagreed with team_step_waypoint for member {member}"
        );
        out
    }

    /// Whether any live team's leaving-map byte is clear: from the derived
    /// tables while they are current, else from the teams.
    pub(crate) fn has_any_unlatched_leaving_map(&self) -> bool {
        let any = if self.derived_current() {
            !self.derived.unlatched.is_empty()
        } else {
            self.teams.values().any(|team| !team.leaving_map)
        };
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || any == self.teams.values().any(|team| !team.leaving_map),
            "the derived leaving-map table disagreed with the teams"
        );
        any
    }

    /// Whether `entity_id` is in a team whose leaving-map byte is clear
    /// ([`Self::member_team_leaving_map`] answering `Some(false)`), the one
    /// case in which an infantryman's turn in the playfield writes it. While
    /// the derived tables are current, a world where every team holds the
    /// byte answers without a lookup.
    #[inline]
    pub(crate) fn member_team_unlatched(&self, entity_id: u64) -> bool {
        let unlatched = if self.derived_current() {
            !self.derived.unlatched_index.is_empty()
                && self
                    .member_team
                    .get(&entity_id)
                    .is_some_and(|team_id| self.derived.unlatched_index.contains_key(team_id))
        } else {
            self.member_team_leaving_map(entity_id) == Some(false)
        };
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || unlatched == (self.member_team_leaving_map(entity_id) == Some(false)),
            "the derived leaving-map table disagreed for member {entity_id}"
        );
        unlatched
    }

    /// Whether any live team holding an infantry member currently has its
    /// leaving-map byte clear. Falls back to [`Self::has_any_unlatched_leaving_map`]
    /// when the infantry-filtered table has not been synced to the latest write.
    #[inline]
    pub(crate) fn has_any_unlatched_infantry_team(&self) -> bool {
        if self.derived.infantry_stamp == Some(self.teams.derived_writes()) {
            !self.derived.unlatched_infantry_index.is_empty()
        } else {
            self.has_any_unlatched_leaving_map()
        }
    }

    /// Whether infantryman `entity_id` belongs to a team whose leaving-map
    /// byte is clear, consulting the compact infantry-only table when synced.
    #[inline]
    pub(crate) fn infantry_team_unlatched(&self, entity_id: u64) -> bool {
        let unlatched = if self.derived.infantry_stamp == Some(self.teams.derived_writes()) {
            !self.derived.unlatched_infantry_index.is_empty()
                && self
                    .member_team
                    .get(&entity_id)
                    .is_some_and(|team_id| self.derived.unlatched_infantry_index.contains_key(team_id))
        } else {
            self.member_team_unlatched(entity_id)
        };
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || unlatched == (self.member_team_leaving_map(entity_id) == Some(false)),
            "the derived infantry leaving-map table disagreed for member {entity_id}"
        );
        unlatched
    }

    /// Team `team_id`'s member ids in list order (none for a missing team),
    /// copied for a walk whose callbacks can change the list: a member's
    /// join, move or death. The copy is the VM's scratch buffer, taken out
    /// here; hand it back with [`Self::restore_member_ids`]. A walk reached
    /// from inside another finds the scratch taken and makes its own copy.
    pub(crate) fn copy_members(&mut self, team_id: u64) -> Vec<u64> {
        let mut ids = std::mem::take(&mut self.member_ids);
        if let Some(team) = self.teams.get(&team_id) {
            ids.extend(team.members());
        }
        ids
    }

    /// Take back the buffer [`Self::copy_members`] lent, emptied.
    pub(crate) fn restore_member_ids(&mut self, mut ids: Vec<u64>) {
        ids.clear();
        self.member_ids = ids;
    }

    pub(super) fn take_pass_prep(&mut self) -> parallel_team::TeamPassPrep {
        std::mem::take(&mut self.pass_prep)
    }

    pub(super) fn restore_pass_prep(&mut self, mut prep: parallel_team::TeamPassPrep) {
        prep.clear();
        self.pass_prep = prep;
    }

    /// The team scripts over `registry`'s definitions, with no teams.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_ini_registry(
        registry: &crate::rules::team_ai_ini::TeamAiIniRegistry,
        interner: &mut crate::sim::intern::StringInterner,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> (Self, Vec<TeamAiInstallDiagnostic>) {
        let (definitions, diagnostics) =
            TeamDefinitions::from_ini_registry(registry, interner, rules);
        let vm = Self::attach(definitions, None).expect("a new world's teams need no decoding");
        (vm, diagnostics)
    }

    /// The definitions the teams are built from and run by.
    pub fn definitions(&self) -> &TeamDefinitions {
        &self.definitions
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn definitions_mut_for_test(&mut self) -> &mut TeamDefinitions {
        &mut self.definitions
    }

    /// The live teams as a save holds them.
    pub(crate) fn saved(&self) -> Result<SavedTeams, crate::util::save_codec::Error> {
        SavedTeams::record(&LiveTeamsRef {
            teams: &self.teams,
            next_team_id: self.next_team_id,
            ai_trigger_records: &self.ai_trigger_records,
            member_team: &self.member_team,
            rejoin_team: &self.rejoin_team,
        })
    }

    /// The team scripts over `definitions` with the live teams of `saved`,
    /// or none in a new world, where each AI trigger starts at its initial
    /// weight with no teams counted.
    pub(crate) fn attach(
        definitions: TeamDefinitions,
        saved: Option<&SavedTeams>,
    ) -> Result<Self, crate::util::save_codec::Error> {
        let Some(saved) = saved else {
            let ai_trigger_records = definitions
                .ai_trigger_order()
                .iter()
                .filter_map(|&id| {
                    let initial = definitions.ai_trigger(id)?.weights[0];
                    Some((id, AiTriggerTrackRecord::new(initial)))
                })
                .collect();
            return Ok(Self {
                definitions,
                ai_trigger_records,
                ..Self::default()
            });
        };
        let live: LiveTeams = saved.restore()?;
        Ok(Self {
            definitions,
            teams: live.teams,
            next_team_id: live.next_team_id,
            ai_trigger_records: live.ai_trigger_records,
            member_team: live.member_team,
            rejoin_team: live.rejoin_team,
            member_ids: Vec::new(),
            naming_scratch: Vec::new(),
            derived: DerivedTeams::default(),
            pass_prep: parallel_team::TeamPassPrep::default(),
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn register_script(&mut self, definition: TeamScriptDefinition) {
        self.definitions.register_script(definition);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn register_task_force(&mut self, definition: TeamTaskForceDefinition) {
        self.definitions.register_task_force(definition);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn register_team_type(&mut self, definition: TeamTypeDefinition) {
        self.definitions.register_team_type(definition);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn register_ai_trigger(&mut self, definition: TeamAiTriggerDefinition) {
        // A re-read writes the weight (`0x0041F8AC`) and keeps the counts.
        self.ai_trigger_records
            .entry(definition.id)
            .and_modify(|record| record.weight = definition.weights[0])
            .or_insert_with(|| AiTriggerTrackRecord::new(definition.weights[0]));
        self.definitions.register_ai_trigger(definition);
    }

    /// `TeamTypeClass::Create_Team @ 0x006F09C0` with a house, as the
    /// computer's team creation calls it (`0x004F8AAD`): refused while the
    /// TeamType's `Max=` is not negative and already reached, in a
    /// multiplayer game by `owner`'s teams of the type (`0x005095D0`), in a
    /// campaign by every house's (`+0xDC`, signed). Otherwise a new team
    /// (`TeamClass::TeamClass @ 0x006E8A90`) joins the end of the team list:
    /// empty and forming (`+0x7F` clear; `+0x7A`, `+0x7D` and `+0x80` set,
    /// the other bytes `+0x74..+0x84` clear), created at the current frame
    /// (`+0x50`, and the timers `+0x58`/`+0x64` start there with no time),
    /// its script (`0x006913C0`) before its first action.
    ///
    pub(crate) fn construct_team(
        &mut self,
        team_type_id: InternedId,
        owner: InternedId,
        limit_scope: TeamLimitScope,
        current_frame: i32,
        placement_scope_active: bool,
        initial_zone: Option<TeamTarget>,
    ) -> Option<u64> {
        if !placement_scope_active && self.at_max_teams(team_type_id, owner, limit_scope) {
            return None;
        }
        self.construct_team_instance(team_type_id, owner, current_frame, initial_zone)
    }

    /// Sole Team6E8A90/Script6913C0 constructor. Reinforcement65DD30 calls
    /// it directly; CreateTeam6F09C0 performs its limit gate first. Neither
    /// Abstract-derived instance consumes Scenario's concrete Create_ID.
    fn construct_team_instance(
        &mut self,
        team_type_id: InternedId,
        owner: InternedId,
        current_frame: i32,
        initial_zone: Option<TeamTarget>,
    ) -> Option<u64> {
        let team_type = *self.definitions.team_type(team_type_id)?;
        let id = self.next_team_id;
        self.next_team_id = self.next_team_id.wrapping_add(1);
        let mut team = TeamScriptState::new(
            id,
            owner,
            Some(team_type_id),
            Some(team_type.task_force_id),
            team_type.script_id,
            current_frame,
        );
        team.zone = initial_zone;
        self.teams.insert(id, team);
        Some(id)
    }

    /// The first half of `TeamClass::~TeamClass @ 0x006E8DE0`: every AI
    /// trigger, in registry order, whose first TeamType is the team's records
    /// the team's outcome (`+0x84`: success, else failure; see
    /// [`AiTriggerTrackRecord::record`]). The destructor then removes the
    /// members and the team (`membership::destroy_team`).
    fn record_trigger_outcome(&mut self, team_id: u64, rules: &AiTriggerFeedbackRules) {
        let Some(team) = self.teams.get(&team_id) else {
            return;
        };
        let (Some(team_type_id), succeeded) = (team.team_type_id, team.succeeded) else {
            return;
        };
        for trigger_id in self.definitions.ai_trigger_order() {
            let Some(trigger) = self.definitions.ai_trigger(*trigger_id) else {
                continue;
            };
            if trigger.primary_team_type != Some(team_type_id) {
                continue;
            }
            let bounds = [trigger.weights[1], trigger.weights[2]];
            if let Some(record) = self.ai_trigger_records.get_mut(trigger_id) {
                record.record(succeeded, bounds, rules);
            }
        }
    }

    /// Live teams in TeamClass::Array order (their construction order).
    pub fn teams_in_order(&self) -> impl Iterator<Item = &TeamScriptState> {
        self.teams.values()
    }

    /// TeamType6F1F70: first live registry entry of this exact type, without
    /// owner, member, formed, health or limbo filtering. Steam gamemd.
    pub fn first_team_of_type(&self, id: InternedId) -> Option<&TeamScriptState> {
        self.teams_in_order()
            .find(|team| team.team_type_id() == Some(id))
    }

    pub(crate) fn team_type_definition(&self, id: InternedId) -> Option<&TeamTypeDefinition> {
        self.definitions.team_type(id)
    }

    /// Whether the TeamType's `Max=` (`+0xB8`; -1, none, for a TeamType
    /// without metadata), when not negative, is reached by `owner`'s teams of
    /// the type (`0x005095D0`), or by every house's (the
    /// campaign's `+0xDC`).
    pub(crate) fn at_max_teams(
        &self,
        team_type_id: InternedId,
        owner: InternedId,
        limit_scope: TeamLimitScope,
    ) -> bool {
        let max_teams = self
            .definitions
            .team_type_ini(team_type_id)
            .map_or(-1, |metadata| metadata.max_teams);
        let every_house = limit_scope == TeamLimitScope::AllHouses;
        max_teams >= 0
            && self
                .teams
                .values()
                .filter(|team| {
                    team.team_type_id == Some(team_type_id) && (every_house || team.owner == owner)
                })
                .count() as i32
                >= max_teams
    }

    /// The `MindControlDecision=` of team `team_id`'s TeamType.
    pub(crate) fn mind_control_decision(&self, team_id: u64) -> Option<i32> {
        let team_type_id = self.teams.get(&team_id)?.team_type_id?;
        Some(
            self.definitions
                .team_type_ini(team_type_id)?
                .mind_control_decision(),
        )
    }

    /// The TeamType's `Reinforce=` (`+0xAB`).
    pub(crate) fn reinforce(&self, team_type_id: InternedId) -> bool {
        self.definitions
            .team_type_ini(team_type_id)
            .is_some_and(|metadata| metadata.reinforce())
    }

    /// The team creation's write of `Autocreate=` (`+0xA9`, `0x006F0E51`) on
    /// a TeamType it picked.
    pub(crate) fn mark_autocreate(&mut self, team_type_id: InternedId) {
        self.definitions.mark_autocreate(team_type_id);
    }

    /// `TeamClass::Get_Needed_Types @ 0x006EF4D0`: the team's TaskForce
    /// entries in order, each type `count` times, less the first remaining
    /// one of each member's type (`vt+0x84`, read live by `member_type`), in
    /// member-list order. Phobos `TeamMember.ConsideredAs=` extends each
    /// removal: the exact type wins, then the listed types in INI order.
    pub(crate) fn needed_types(
        &self,
        team: &TeamScriptState,
        mut member_type: impl FnMut(u64) -> Option<TeamMemberTypeIdentity>,
    ) -> Vec<TeamMemberTypeIdentity> {
        let Some(task_force) = team
            .task_force_id
            .and_then(|task_force_id| self.definitions.task_force(task_force_id))
        else {
            return Vec::new();
        };
        let mut needed: Vec<TeamMemberTypeIdentity> = task_force
            .entries
            .iter()
            .flat_map(|entry| {
                std::iter::repeat_n(entry.member_type, usize::try_from(entry.count).unwrap_or(0))
            })
            .collect();
        for member in &team.members {
            let Some(member_type) = member_type(member.id) else {
                continue;
            };
            self.definitions.remove_needed(&mut needed, member_type);
        }
        needed
    }

    /// TaskForce `id`'s entries; none for a TaskForce that did not resolve.
    pub(crate) fn task_force_entries_of(&self, id: InternedId) -> &[TeamTaskForceEntry] {
        self.definitions
            .task_force(id)
            .map_or(&[], |task_force| &task_force.entries)
    }

    /// Entry `index` of TaskForce `id`, for a walk whose body takes the
    /// simulation.
    pub(crate) fn task_force_entry(
        &self,
        id: InternedId,
        index: usize,
    ) -> Option<TeamTaskForceEntry> {
        self.task_force_entries_of(id).get(index).copied()
    }

    /// The TaskForce of TeamType `team_type_id`, if it resolved.
    pub fn task_force_of(&self, team_type_id: InternedId) -> Option<&TeamTaskForceDefinition> {
        let team_type = self.definitions.team_type(team_type_id)?;
        self.definitions.task_force(team_type.task_force_id)
    }

    /// The AI triggers in AITriggerTypeClass::Array order, with their running
    /// weights.
    pub(crate) fn ai_triggers_in_order(
        &self,
    ) -> impl Iterator<Item = (&TeamAiTriggerDefinition, AiTriggerTrackRecord)> {
        self.definitions.ai_trigger_order().iter().filter_map(|id| {
            let definition = self.definitions.ai_trigger(*id)?;
            let record = self
                .ai_trigger_records
                .get(id)
                .copied()
                .unwrap_or_else(|| AiTriggerTrackRecord::new(definition.weights[0]));
            Some((definition, record))
        })
    }

    pub fn team(&self, id: u64) -> Option<&TeamScriptState> {
        self.teams.get(&id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn team_mut_for_test(&mut self, id: u64) -> Option<&mut TeamScriptState> {
        self.teams.get_mut(&id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn script_order_for_test(&self) -> &[InternedId] {
        self.definitions.script_order()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn script_for_test(&self, id: InternedId) -> Option<&TeamScriptDefinition> {
        self.definitions.script(id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn scripts_values_for_test(&self) -> impl Iterator<Item = &TeamScriptDefinition> {
        self.definitions.scripts()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn team_types_values_for_test(&self) -> impl Iterator<Item = &TeamTypeDefinition> {
        self.definitions.team_types()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn team_type_ini_mut_for_test(
        &mut self,
        id: InternedId,
    ) -> Option<&mut TeamTypeIniMetadata> {
        self.definitions.team_type_ini_mut_for_test(id)
    }

    /// Puts team `id` on script line `line` (0-based) as action 6 does
    /// (`0x006E98AE`): its next step runs that line with `first` set.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seek_line_for_test(&mut self, id: u64, line: i32) {
        if let Some(team) = self.teams.get_mut(&id) {
            team.cursor = line.wrapping_sub(1);
            team.advance_pending = true;
        }
    }

    /// `entity_id`'s team (`FootClass+0x5D4`).
    pub(crate) fn team_of(&self, entity_id: u64) -> Option<u64> {
        self.member_team.get(&entity_id).copied()
    }

    /// Phobos `TechnoExt::ObjectKilledBy`: a kill by a team member of the
    /// team's focus sets `LastKillWasTeamTarget` on that team.
    pub(crate) fn record_phobos_team_target_kill(&mut self, killer: u64, victim: u64) {
        let Some(team_id) = self.team_of(killer) else {
            return;
        };
        let should_mark = self.teams.get(&team_id).is_some_and(|team| {
            team.focus == Some(TeamTarget::Object(victim)) && !team.phobos_last_kill_was_team_target
        });
        if should_mark && let Some(team) = self.teams.get_mut(&team_id) {
            team.phobos_last_kill_was_team_target = true;
        }
    }

    /// Consume Phobos' `LastKillWasTeamTarget`; the attack action tests it
    /// before its no-target/leader arms.
    pub(crate) fn take_phobos_last_kill_was_team_target(&mut self, team_id: u64) -> bool {
        if !self
            .teams
            .get(&team_id)
            .is_some_and(|team| team.phobos_last_kill_was_team_target)
        {
            return false;
        }
        self.teams
            .get_mut(&team_id)
            .is_some_and(|team| std::mem::take(&mut team.phobos_last_kill_was_team_target))
    }

    /// `entity_id`'s team (`FootClass+0x5D4`) and whether its TeamType is
    /// `IsBaseDefense=` (`+0xF6`). `Self::team_of` answers the team alone
    /// without reading the TeamType.
    pub fn team_for_member(&self, entity_id: u64) -> Option<(u64, bool)> {
        let team_id = self.team_of(entity_id)?;
        let is_base_defense = self
            .teams
            .get(&team_id)
            .and_then(|team| team.team_type_id)
            .and_then(|id| self.definitions.team_type(id))
            .is_some_and(|definition| definition.is_base_defense);
        Some((team_id, is_base_defense))
    }

    /// Data input to the shared Simulation6EC300 port. Native early exits
    /// precede Scenario's signed packed waypoint read and Map578460(mode1).
    fn team_step_waypoint(&self, team_id: u64) -> Option<i32> {
        let team = self.teams.get(&team_id)?;
        if !team.formed {
            return None;
        }
        script_action_at(self.definitions.script(team.script_id), team.cursor)
            .filter(|action| action.action_id == 3)
            .map(|action| action.argument)
    }

    /// `TechnoClass::Fire @ 0x006FF7A3..0x006FF7E9`: `entity_id` remembers
    /// its team to rejoin (`+0x434`); outside a team it keeps the one it has.
    pub(crate) fn remember_team_to_rejoin(&mut self, entity_id: u64) {
        if let Some(&team_id) = self.member_team.get(&entity_id) {
            self.rejoin_team.insert(entity_id, team_id);
        }
    }

    /// `entity_id`'s team to rejoin (`TechnoClass+0x434`), if any.
    pub(crate) fn team_to_rejoin(&self, entity_id: u64) -> Option<u64> {
        self.rejoin_team.get(&entity_id).copied()
    }

    /// `TechnoClass::PointerExpired @ 0x00707BB2..0x00707BBA` for every
    /// object as team `team_id` goes: none keeps it to rejoin.
    fn forget_team_to_rejoin(&mut self, team_id: u64) {
        self.rejoin_team.retain(|_, team| *team != team_id);
    }

    /// Latch TeamClass+0x82 for `entity_id`'s current team (Foot+0x5D4),
    /// consumed by the empty-team event23 predicate. InfantryAI51BE3E..51BE52
    /// writes it from retained playfield membership; Fly's latch also writes
    /// it for retreating aircraft/passengers (`0x004CD59F`, `0x004CD5CC`).
    ///
    /// Every infantryman in the playfield latches it on every step, so a
    /// team that already has the byte is only read: a team handed out for
    /// writing is one the teams' index of named objects reads again. Such a
    /// caller asks [`Self::member_team_leaving_map`] first, so that the VM
    /// itself is written only for a new latch (`util::forked`).
    pub(crate) fn mark_member_team_leaving_map(&mut self, entity_id: u64) {
        let Some(team_id) = self.member_team.get(&entity_id) else {
            return;
        };
        if self
            .teams
            .get(team_id)
            .is_some_and(|team| !team.leaving_map)
            && let Some(team) = self.teams.get_mut(team_id)
        {
            team.leaving_map = true;
        }
    }

    /// Whether `entity_id`'s team (Foot+0x5D4) has latched TeamClass+0x82,
    /// or `None` outside a team: [`Self::mark_member_team_leaving_map`]
    /// writes only for `Some(false)`.
    pub(crate) fn member_team_leaving_map(&self, entity_id: u64) -> Option<bool> {
        let team_id = self.member_team.get(&entity_id)?;
        Some(self.teams.get(team_id)?.leaving_map)
    }

    /// HasOccurred23 at71EEA9 scans Team+24, head+54 and leaving byte+82.
    /// The Team owner supplies the same live query before Recalc destroys it.
    pub(crate) fn has_empty_leaving_team(&self, team_type: Option<InternedId>) -> bool {
        self.teams_in_order().any(|team| {
            team.team_type_id == team_type && team.members.is_empty() && team.leaving_map
        })
    }

    /// The object's destructor: its team to rejoin goes with it.
    pub(crate) fn object_deleted(&mut self, entity_id: u64) {
        self.rejoin_team.remove(&entity_id);
    }

    /// The TeamType of the team `entity_id` belongs to (Foot `+0x5D4` then
    /// TeamClass `+0x24`), if any.
    pub(crate) fn member_team_type(&self, entity_id: u64) -> Option<&TeamTypeDefinition> {
        let team_id = *self.member_team.get(&entity_id)?;
        self.definitions
            .team_type(self.teams.get(&team_id)?.team_type_id?)
    }

    /// Foot4DC760's Team+24 -> TeamType+F2 gate, using the existing live
    /// membership index. Leaving a team immediately removes this override;
    /// the Foot's retained+530 coefficient remains its navigation owner's.
    pub(crate) fn member_avoids_threats(&self, entity_id: u64) -> bool {
        self.member_team
            .get(&entity_id)
            .and_then(|id| self.teams.get(id))
            .and_then(|team| team.team_type_id)
            .and_then(|id| self.definitions.team_type_ini(id))
            .is_some_and(|metadata| metadata.avoid_threats())
    }

    /// Infantry51EDD8's Team+24 -> TeamType+A4 gate: whether the team
    /// `entity_id` belongs to has a `Loadable=` TeamType, `None` outside a
    /// team.
    pub(crate) fn member_team_loadable(&self, entity_id: u64) -> Option<bool> {
        self.member_team
            .get(&entity_id)
            .and_then(|id| self.teams.get(id))
            .and_then(|team| team.team_type_id)
            .and_then(|id| self.definitions.team_type_ini(id))
            .map(|metadata| metadata.loadable())
    }

    /// The TeamType's `TransportsReturnOnUnload=` (`+0xF4`), false for a
    /// team without one.
    fn transports_return_on_unload(&self, team: &TeamScriptState) -> bool {
        team.team_type_id
            .and_then(|id| self.definitions.team_type_ini(id))
            .is_some_and(|metadata| metadata.transports_return_on_unload())
    }

    /// The team's TaskForce entries, none for a team without a TeamType.
    fn task_force_entries(&self, team: &TeamScriptState) -> &[TeamTaskForceEntry] {
        team.task_force_id
            .and_then(|id| self.definitions.task_force(id))
            .map_or(&[], |task_force| task_force.entries.as_slice())
    }

    /// The TeamType's `Priority=`, 0 for a team without one.
    fn priority(&self, team: &TeamScriptState) -> i32 {
        team.team_type_id
            .and_then(|id| self.definitions.team_type(id))
            .map_or(0, |definition| definition.priority)
    }

    /// `TeamTypeClass::Get_Group @ 0x006F1870`: the TeamType's `Group=`
    /// unless -1, else its TaskForce's; -1 without either.
    fn team_group(&self, team: &TeamScriptState) -> i32 {
        let group = team
            .team_type_id
            .and_then(|id| self.definitions.team_type_ini(id))
            .map_or(-1, |metadata| metadata.group());
        if group != -1 {
            return group;
        }
        team.task_force_id
            .and_then(|id| self.definitions.task_force(id))
            .map_or(-1, |task_force| task_force.group)
    }

    /// Prepend `member` to `team_id`'s list (`0x006EA562..0x006EA56E`).
    fn link_member(&mut self, team_id: u64, member: TeamMember) {
        let Some(team) = self.teams.get_mut(&team_id) else {
            return;
        };
        team.members.insert(0, member);
        self.member_team.insert(member.id, team_id);
    }

    /// The rest of `TeamClass::Remove_Member` after its idle entry
    /// (`0x006EAA5A..0x006EAA7B`): with no other member initiated
    /// (`other_initiated`, `+0x689`) when the removal began, the head is and
    /// the team loses its centre (`+0x34`); the team is marked altered
    /// (`+0x7E`, `+0x7D`).
    pub(crate) fn finish_member_removal(&mut self, team_id: u64, other_initiated: bool) {
        if let Some(team) = self.teams.get_mut(&team_id) {
            if !other_initiated && let Some(head) = team.members.first_mut() {
                head.initiated = true;
                team.zone = None;
            }
            team.just_altered = true;
            team.altered = true;
        }
    }

    /// Unlink `entity_id` from `team_id`'s list, returning its record.
    fn unlink_member(&mut self, team_id: u64, entity_id: u64) -> Option<TeamMember> {
        let team = self.teams.get_mut(&team_id)?;
        let position = team
            .members
            .iter()
            .position(|member| member.id == entity_id)?;
        let member = team.members.remove(position);
        if self.member_team.get(&entity_id) == Some(&team_id) {
            self.member_team.remove(&entity_id);
        }
        Some(member)
    }

    /// Clear matching mission-target and focus references across live teams
    /// without issuing member orders or changing zone/membership.
    pub(crate) fn detach_target(
        &mut self,
        target: TeamTarget,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) {
        let mut scratch = std::mem::take(&mut self.naming_scratch);
        self.teams.detach_target(target, terrain, &mut scratch);
        scratch.clear();
        self.naming_scratch = scratch;
    }

    /// Notify teams that `expired` has left the simulation. Only teams that
    /// reference `expired` are visited. Answers whether any team referenced it.
    pub(crate) fn pointer_expired(&mut self, expired: u64, all: bool) -> bool {
        let mut naming = std::mem::take(&mut self.naming_scratch);
        self.teams.naming_into(expired, all, &mut naming);
        let mut named = false;
        for &team_id in &naming {
            let Some((team_named, left_list)) = self.teams.forget_expired(team_id, expired, all)
            else {
                continue;
            };
            named |= team_named;
            if left_list && self.member_team.get(&expired) == Some(&team_id) {
                self.member_team.remove(&expired);
            }
        }
        naming.clear();
        self.naming_scratch = naming;
        named
    }

    /// The TeamType's authored initial waypoint (`Waypoint=`, `+0xD4`,
    /// constructor -1): the letter index reinforcement action 7 and a
    /// formed team's initial zone resolve through the Scenario's waypoint
    /// table. `-1` when the type carries none.
    pub fn team_type_waypoint(&self, team_type: InternedId) -> i32 {
        self.definitions
            .team_type_ini(team_type)
            .map_or(-1, |metadata| metadata.waypoint())
    }
}

impl TeamScriptState {
    /// `TeamClass::TeamClass @ 0x006E8A90`'s state (see
    /// [`TeamScriptVm::construct_team`]).
    fn new(
        id: u64,
        owner: InternedId,
        team_type_id: Option<InternedId>,
        task_force_id: Option<InternedId>,
        script_id: InternedId,
        current_frame: i32,
    ) -> Self {
        Self {
            id,
            owner,
            scout_house: None,
            team_type_id,
            task_force_id,
            script_id,
            cursor: -1,
            advance_pending: true,
            has_been_full: false,
            altered: true,
            just_altered: false,
            suspended: false,
            suspend_timer: CdTimer::started(current_frame, 0),
            members: Vec::new(),
            slot_counts: [0; 6],
            succeeded: false,
            refusal: None,
            created_frame: current_frame,
            formed: false,
            forced_active: false,
            full_strength: false,
            under_strength: true,
            reforming: false,
            leaving_map: false,
            zone: None,
            closest_member: None,
            mission_target: None,
            focus: None,
            guard_timer: CdTimer::started(current_frame, 0),
            retarget: false,
            phobos_wait_no_target_attempts: 0,
            phobos_wait_no_target_counter: 0,
            phobos_wait_no_target_timer: CdTimer::default(),
            phobos_attack_item: None,
            phobos_last_kill_was_team_target: false,
            phobos_move_close_enough: None,
            phobos_move_mission_end_mode: 0,
        }
    }

    /// `TeamClass::PointerExpired @ 0x006EAE60`: the team forgets `expired`
    /// as its centre, closest member, mission target and move target, and
    /// with `all` drops it from the head of its list (a member leaves
    /// through `Remove_Member` first, so only a list the removal missed has
    /// it there). Answers whether the team named `expired`, and whether it
    /// left the list. [`team_array`]'s index of the objects a team names
    /// reads the same five fields.
    fn forget(&mut self, expired: u64, all: bool) -> (bool, bool) {
        let object = Some(TeamTarget::Object(expired));
        let left_list = all
            && self
                .members
                .first()
                .is_some_and(|member| member.id == expired);
        let mut named = left_list;
        if left_list {
            self.members.remove(0);
        }
        if self.focus == object {
            named = true;
            self.focus = None;
        }
        if self.mission_target == object {
            named = true;
            self.mission_target = None;
        }
        if self.zone == object {
            named = true;
            self.zone = None;
        }
        if self.closest_member == Some(expired) {
            named = true;
            self.closest_member = None;
        }
        (named, left_list)
    }

    /// Whether member `id` has joined up (`+0x689`). A walk over a copy of
    /// the list passes the `position` it met `id` at, which is still its
    /// place unless the list changed since; any other position is searched
    /// for. A list holds an id once (`Can_Add` refuses a member), so the
    /// record at `position` is the one a search finds; debug builds under
    /// the live-read check compare the two.
    fn member_initiated(&self, position: usize, id: u64) -> bool {
        let met = self.members.get(position).filter(|record| record.id == id);
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || met.is_none()
                || self.members.iter().position(|record| record.id == id) == Some(position),
            "member {id} is listed before position {position} too"
        );
        met.or_else(|| self.members.iter().find(|record| record.id == id))
            .is_some_and(|record| record.initiated)
    }

    /// Whether any state the recruitment chain added is off its constructor
    /// value (see [`TeamScriptVm::hash_state`]).
    fn recruitment_state_moved(&self, current_frame: i32) -> bool {
        !self.members.is_empty()
            || self.slot_counts != [0; 6]
            || self.full_strength
            || !self.under_strength
            || self.reforming
            || self.leaving_map
            || self.zone.is_some()
            || self.closest_member.is_some()
            || self.mission_target.is_some()
            || self.focus.is_some()
            || self.guard_timer.remaining(current_frame) != 0
    }
}

impl TeamScriptVm {
    /// World-hash retention query. Team+34/+3C/+40 keep Abstract pointers;
    /// later CalcCenter/CoordinateMove6EAEE0/6EBAD0 reads their live Cell+48.
    /// Dummy bytes remain with their process/map owner, not in Team state.
    pub(crate) fn retains_dummy_cell(
        &self,
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    ) -> bool {
        self.teams.values().any(|team| {
            [team.zone, team.mission_target, team.focus]
                .into_iter()
                .flatten()
                .any(|target| {
                    target.target_kind().cell_identity(terrain)
                        == Some(crate::map::cell_index::NativeCellIdentity::Dummy)
                })
        })
    }

    /// Folds each team's creation frame and forming byte, the AI triggers
    /// whose track record left its registered state (tagged), and each team's
    /// recruitment state once it leaves its constructor values plus the
    /// objects' teams to rejoin (tagged).
    pub(crate) fn hash_state(&self, current_frame: i32, hasher: &mut impl Hasher) {
        // TeamClass::ComputeCRC observes live Team/Script state, not the VM's
        // source registry or allocator. Action-49's +0x84 success flag is not
        // included by the captured YR 1.001 CRC sequence.
        self.teams.len().hash(hasher);
        for (id, team) in self.teams.iter() {
            id.hash(hasher);
            team.team_type_id.hash(hasher);
            // Retained type gates change the Foot getter and future member
            // Tag admission. Definitions remain frozen map input; include
            // active true gates with the surrounding Team identity, preserving
            // the historical false-gate feed. This is VERA state hashing, not
            // a claim that native ComputeCRC feeds these definition bytes.
            if let Some(metadata) = team
                .team_type_id
                .and_then(|id| self.definitions.team_type_ini(id))
            {
                if metadata.avoid_threats() {
                    b"team-avoid-threats-v1".hash(hasher);
                }
                if metadata.on_trans_only() {
                    b"team-on-trans-only-v1".hash(hasher);
                }
                if metadata.use_transport_origin() || metadata.transport_waypoint() != -1 {
                    b"team-transport-origin-v1".hash(hasher);
                    metadata.use_transport_origin().hash(hasher);
                    metadata.transport_waypoint().hash(hasher);
                }
            }
            team.task_force_id.hash(hasher);
            team.script_id.hash(hasher);
            team.owner.hash(hasher);
            if let Some(house) = team.scout_house {
                b"team-scout-house-v1".hash(hasher);
                house.hash(hasher);
            }
            team.cursor.hash(hasher);
            team.advance_pending.hash(hasher);
            // The retired test-only wait counter, always 0.
            0u32.hash(hasher);
            // gamemd-derived: TeamClass CRC callback at vtable +0x34,
            // raw body 0x006EC5A0..0x006EC720, feeds one normalized remaining
            // time for +0x64/+0x6C before the +0x78/+0x7D/+0x7E/+0x83
            // bytes. It skips +0x68 and never feeds raw start.
            team.suspend_timer.remaining(current_frame).hash(hasher);
            team.has_been_full.hash(hasher);
            team.altered.hash(hasher);
            team.just_altered.hash(hasher);
            team.suspended.hash(hasher);
            hash_member_ids(team.members.len(), team.members(), hasher);
            // The retired target and per-type counts, always empty.
            None::<u64>.hash(hasher);
            Vec::<(TeamMemberTypeIdentity, u32)>::new().hash(hasher);
            team.created_frame.hash(hasher);
            team.formed.hash(hasher);
            if team.forced_active {
                b"team-forced-active-v1".hash(hasher);
            }
            if team.recruitment_state_moved(current_frame) {
                b"team-recruitment-v1".hash(hasher);
                team.members.hash(hasher);
                team.slot_counts.hash(hasher);
                team.full_strength.hash(hasher);
                team.under_strength.hash(hasher);
                team.reforming.hash(hasher);
                team.leaving_map.hash(hasher);
                team.zone.hash(hasher);
                team.closest_member.hash(hasher);
                team.mission_target.hash(hasher);
                team.focus.hash(hasher);
                team.guard_timer.remaining(current_frame).hash(hasher);
            }
            if team.phobos_wait_no_target_attempts != 0
                || team.phobos_wait_no_target_counter != 0
                || team.phobos_wait_no_target_timer.remaining(current_frame) != 0
            {
                b"team-phobos-wait-v1".hash(hasher);
                team.phobos_wait_no_target_attempts.hash(hasher);
                team.phobos_wait_no_target_counter.hash(hasher);
                team.phobos_wait_no_target_timer
                    .remaining(current_frame)
                    .hash(hasher);
            }
            if team.phobos_attack_item.is_some() {
                b"team-phobos-attack-item-v1".hash(hasher);
                team.phobos_attack_item.hash(hasher);
            }
            if team.phobos_last_kill_was_team_target {
                b"team-phobos-last-kill-v1".hash(hasher);
            }
            if let Some(close) = team.phobos_move_close_enough {
                b"team-phobos-move-close-v1".hash(hasher);
                close.hash(hasher);
            }
            if team.phobos_move_mission_end_mode != 0 {
                b"team-phobos-move-end-mode-v1".hash(hasher);
                team.phobos_move_mission_end_mode.hash(hasher);
            }
        }
        if self.teams.values().any(|team| team.retarget) {
            b"team-retarget-v1".hash(hasher);
            for (id, team) in self.teams.iter() {
                if team.retarget {
                    id.hash(hasher);
                }
            }
        }
        if !self.rejoin_team.is_empty() {
            b"team-rejoin-v1".hash(hasher);
            self.rejoin_team.hash(hasher);
        }
        let changed: Vec<_> = self
            .definitions
            .ai_trigger_order()
            .iter()
            .filter_map(|id| {
                let record = self.ai_trigger_records.get(id)?;
                let initial = self.definitions.ai_trigger(*id)?.weights[0];
                (*record != AiTriggerTrackRecord::new(initial)).then_some((id, record))
            })
            .collect();
        if !changed.is_empty() {
            b"ai-trigger-records-v1".hash(hasher);
            changed.hash(hasher);
        }
    }

    /// A formed team without a TeamType, running `script_id` from its first
    /// action (cursor 0, already stepped), whose members are `members` in
    /// list order, all joined up.
    #[cfg(any(test, feature = "test-support"))]
    pub fn create_team(
        &mut self,
        owner: InternedId,
        script_id: InternedId,
        members: Vec<u64>,
        current_frame: i32,
    ) -> u64 {
        let id = self.next_team_id;
        self.next_team_id = self.next_team_id.wrapping_add(1);
        let mut team = TeamScriptState::new(id, owner, None, None, script_id, current_frame);
        team.cursor = 0;
        team.advance_pending = false;
        team.altered = false;
        team.formed = true;
        team.has_been_full = true;
        team.full_strength = true;
        team.under_strength = false;
        for &member in &members {
            self.member_team.insert(member, id);
        }
        team.members = members
            .into_iter()
            .map(|id| TeamMember {
                id,
                initiated: true,
            })
            .collect();
        self.teams.insert(id, team);
        id
    }

    /// A formed team of TeamType `team_type_id` whose members are
    /// `candidates` admitted in TaskForce-entry order, preserving input order
    /// within each type, listed in admission order and all initiated: the
    /// state after it formed and ran into its first action (cursor 0).
    #[cfg(any(test, feature = "test-support"))]
    pub fn create_team_from_type(
        &mut self,
        owner: InternedId,
        team_type_id: InternedId,
        candidates: &[TeamScriptMember],
        current_frame: i32,
    ) -> u64 {
        let team_type = *self
            .definitions
            .team_type(team_type_id)
            .expect("the seam's TeamType is registered");
        let task_force = self
            .definitions
            .task_force(team_type.task_force_id)
            .expect("the seam's TaskForce is registered");
        let mut used = vec![false; candidates.len()];
        let mut members = Vec::new();
        let mut slot_counts = [0; 6];
        for (slot, entry) in task_force.entries.iter().enumerate() {
            for _ in 0..entry.count.max(0) {
                let Some((index, candidate)) =
                    candidates.iter().enumerate().find(|(index, candidate)| {
                        !used[*index] && candidate.member_type == entry.member_type
                    })
                else {
                    break;
                };
                used[index] = true;
                members.push(TeamMember {
                    id: candidate.entity_id,
                    initiated: true,
                });
                slot_counts[slot] += 1;
            }
        }
        let full = members.len() as i32
            == task_force
                .entries
                .iter()
                .fold(0i32, |total, entry| total.wrapping_add(entry.count));
        let id = self.next_team_id;
        self.next_team_id = self.next_team_id.wrapping_add(1);
        let mut team = TeamScriptState::new(
            id,
            owner,
            Some(team_type_id),
            Some(team_type.task_force_id),
            team_type.script_id,
            current_frame,
        );
        team.cursor = 0;
        team.advance_pending = false;
        team.altered = false;
        team.formed = true;
        team.full_strength = full;
        team.has_been_full = full;
        team.under_strength = false;
        team.slot_counts = slot_counts;
        for member in &members {
            self.member_team.insert(member.id, id);
        }
        team.members = members;
        self.teams.insert(id, team);
        id
    }
}

fn script_action_at(
    script: Option<&TeamScriptDefinition>,
    cursor: i32,
) -> Option<TeamScriptAction> {
    let index = usize::try_from(cursor).ok()?;
    script?.actions.get(index).copied()
}

/// Puts `members`, all of the first one's type, in a team of that many whose
/// TeamType has `Suicide=suicide` and `Aggressive=aggressive`, and returns it.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn join_team_for_test(
    sim: &mut crate::sim::world::Simulation,
    members: &[u64],
    suicide: bool,
    aggressive: bool,
) -> u64 {
    // A world with a team in it has the team scripts.
    attach(sim);
    let first = sim.entities().get(members[0]).unwrap();
    let owner = first.owner();
    let member_type = member_type_identity(first);
    let interner = sim.interner_mut_for_test();
    let script_id = interner.intern("TEST_SCRIPT");
    let task_force_id = interner.intern("TEST_TASK_FORCE");
    let team_type_id = interner.intern("TEST_TEAM");
    let teams = roster::TeamRosterVm::vm_mut(sim.team_script_vm_mut());
    teams.register_script(TeamScriptDefinition {
        id: script_id,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: Vec::new(),
    });
    teams.register_task_force(TeamTaskForceDefinition {
        id: task_force_id,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: vec![TeamTaskForceEntry {
            member_type,
            count: i32::try_from(members.len()).unwrap(),
        }],
    });
    teams.register_team_type(TeamTypeDefinition {
        id: team_type_id,
        script_id,
        task_force_id,
        priority: 0,
        is_base_defense: false,
        suicide,
        aggressive,
        combined_movement_zone: MovementZone::Normal,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let candidates: Vec<TeamScriptMember> = members
        .iter()
        .map(|&entity_id| TeamScriptMember {
            entity_id,
            member_type,
        })
        .collect();
    teams.create_team_from_type(owner, team_type_id, &candidates, 0)
}

#[cfg(all(test, tests_sim_teams))]
mod dormant_tests;
#[cfg(all(test, tests_sim_teams))]
mod group_recruitment_tests;
#[cfg(all(test, tests_sim_teams))]
mod interplay_tests;
#[cfg(all(test, tests_sim_teams))]
mod oracle_tests;
#[cfg(all(test, tests_sim_teams))]
mod path_threat_input_tests;
#[cfg(all(test, tests_sim_teams))]
mod recruit_candidates_tests;
#[cfg(all(test, tests_sim_teams))]
mod recruit_oracle_tests;
#[cfg(all(test, tests_sim_teams))]
pub(crate) mod reinforcements_tests;
#[cfg(all(test, tests_sim_teams))]
mod type_conversion_tests;
#[cfg(all(test, tests_sim_teams))]
mod vera_only_distance_tests;

/// Hash `count` member ids as the `Vec<u64>` they were once copied into
/// hashes: the count, then every id's bytes in one write. A team of up to
/// [`INLINE_MEMBER_IDS`] members is laid out on the stack; a larger one, which
/// no retail TaskForce makes, is laid out on the heap.
fn hash_member_ids(count: usize, ids: impl Iterator<Item = u64>, hasher: &mut impl Hasher) {
    count.hash(hasher);
    if count <= INLINE_MEMBER_IDS {
        let mut bytes = [0u8; INLINE_MEMBER_IDS * 8];
        for (slot, id) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(ids) {
            *slot = id.to_ne_bytes();
        }
        hasher.write(&bytes[..count * 8]);
    } else {
        let bytes: Vec<u8> = ids.flat_map(u64::to_ne_bytes).collect();
        hasher.write(&bytes);
    }
}

/// VERA's own bound for [`hash_member_ids`]'s stack layout.
const INLINE_MEMBER_IDS: usize = 64;

#[cfg(all(test, tests_sim_teams))]
mod tests {
    /// The member fold feeds the state hasher what hashing a `Vec<u64>` of
    /// the members fed it, on either side of the stack layout's bound.
    #[test]
    fn member_ids_hash_as_their_vec() {
        use std::hash::{Hash, Hasher};
        for count in [0, 3, super::INLINE_MEMBER_IDS, super::INLINE_MEMBER_IDS + 1] {
            let ids: Vec<u64> = (0..count as u64).map(|i| i * 0x0101_0101 + 7).collect();
            let mut folded = crate::util::state_hasher::StateHasher::new();
            super::hash_member_ids(count, ids.iter().copied(), &mut folded);
            let mut copied = crate::util::state_hasher::StateHasher::new();
            ids.hash(&mut copied);
            assert_eq!(folded.finish(), copied.finish(), "{count} members");
        }
    }

    use super::*;
    use std::collections::hash_map::DefaultHasher;

    use crate::rules::rule_policy::RulePolicy;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::team_ai_ini::TeamAiIniRegistry;
    use crate::sim::intern::StringInterner;

    fn action(action_id: i32, argument: i32) -> TeamScriptAction {
        TeamScriptAction {
            action_id,
            argument,
        }
    }

    /// `0x006EC300` reaches its waypoint read only for a formed team
    /// (`+0x7F`) whose cursor names action 3 (`0x006915D0`, unsigned).
    #[test]
    fn team_step_waypoint_follows_the_original_exits() {
        let mut vm = TeamScriptVm::default();
        let script = InternedId::from_index(7);
        vm.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![action(3, 0), action(2, 0)],
        });
        let owner = InternedId::from_index(1);
        let team = vm.create_team(owner, script, vec![50], 0);
        assert_eq!(vm.team_step_waypoint(team), Some(0));
        assert_eq!(vm.team_step_waypoint(team + 1), None, "not a team");
        vm.teams.get_mut(&team).unwrap().formed = false;
        assert_eq!(vm.team_step_waypoint(team), None, "a forming team exits");
        vm.teams.get_mut(&team).unwrap().formed = true;
        vm.teams.get_mut(&team).unwrap().cursor = 1;
        assert_eq!(vm.team_step_waypoint(team), None, "action 2 exits");
        vm.teams.get_mut(&team).unwrap().cursor = -1;
        assert_eq!(
            vm.team_step_waypoint(team),
            None,
            "a negative cursor is a huge unsigned index"
        );
    }

    /// Phobos `LastKillWasTeamTarget` is armed only when the killer's team
    /// focus is the victim, and the attack action consumes it once.
    #[test]
    fn phobos_last_kill_flag_checks_the_team_focus_and_is_consumed() {
        let mut vm = TeamScriptVm::default();
        let script = InternedId::from_index(7);
        vm.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![action(2, 0)],
        });
        let team = vm.create_team(InternedId::from_index(1), script, vec![50], 0);
        vm.teams.get_mut(&team).unwrap().focus = Some(TeamTarget::Object(60));
        vm.record_phobos_team_target_kill(50, 61);
        assert!(!vm.take_phobos_last_kill_was_team_target(team));
        vm.record_phobos_team_target_kill(50, 60);
        assert!(vm.take_phobos_last_kill_was_team_target(team));
        assert!(!vm.take_phobos_last_kill_was_team_target(team));
    }

    fn state_hash_at(vm: &TeamScriptVm, current_frame: i32) -> u64 {
        let mut hasher = DefaultHasher::new();
        vm.hash_state(current_frame, &mut hasher);
        hasher.finish()
    }

    /// A TeamType `team_type` of `entries` whose script is `[2,0]`.
    fn register_team_type(
        vm: &mut TeamScriptVm,
        team_type: InternedId,
        entries: Vec<TeamTaskForceEntry>,
    ) {
        let script = InternedId::from_index(2);
        let task_force = InternedId::from_index(3);
        vm.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![action(2, 0)],
        });
        vm.register_task_force(TeamTaskForceDefinition {
            id: task_force,
            source: TeamAiDefinitionSource::FixedAimd,
            group: -1,
            entries,
        });
        vm.register_team_type(TeamTypeDefinition {
            id: team_type,
            script_id: script,
            task_force_id: task_force,
            priority: 0,
            is_base_defense: false,
            suicide: false,
            aggressive: false,
            combined_movement_zone: MovementZone::Fly,
            base_zone_relation_enforced: true,
            transport_crossing_required: false,
        });
    }

    #[test]
    fn task_force_admission_uses_entry_then_candidate_order() {
        let owner = InternedId::from_index(1);
        let team_type = InternedId::from_index(4);
        let tank_identity = TeamMemberTypeIdentity {
            category: ObjectCategory::Vehicle,
            id: InternedId::from_index(5),
        };
        let infantry_identity = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: InternedId::from_index(6),
        };
        let mut vm = TeamScriptVm::default();
        register_team_type(
            &mut vm,
            team_type,
            vec![
                TeamTaskForceEntry {
                    member_type: infantry_identity,
                    count: 2,
                },
                TeamTaskForceEntry {
                    member_type: tank_identity,
                    count: 1,
                },
            ],
        );
        let candidates = [
            (10, tank_identity),
            (20, infantry_identity),
            (30, infantry_identity),
        ]
        .map(|(entity_id, member_type)| TeamScriptMember {
            entity_id,
            member_type,
        });
        let team = vm.create_team_from_type(owner, team_type, &candidates, 0);

        let state = vm.team(team).expect("team");
        assert_eq!(state.members().collect::<Vec<_>>(), [20, 30, 10]);
        assert_eq!(state.slot_counts[..2], [2, 1]);
        assert!(state.full_strength);
    }

    #[test]
    fn gsi_04_05_team_constructor_uses_native_response_latch_defaults() {
        let owner = InternedId::from_index(1);
        let team_type = InternedId::from_index(4);
        let mut vm = TeamScriptVm::default();
        register_team_type(&mut vm, team_type, Vec::new());

        let team = vm
            .construct_team(team_type, owner, TeamLimitScope::PerHouse, -19, false, None)
            .unwrap();
        let state = vm.team(team).unwrap();
        assert!(!state.has_been_full);
        assert!(state.under_strength && state.advance_pending && !state.formed);
        assert_eq!(state.cursor, -1);
        assert_eq!(
            state.response_suspension_state(),
            (true, false, false, -19, 0)
        );
    }

    #[test]
    fn gsi_04_05_team_hash_normalizes_response_timer_to_remaining_frames() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut first = TeamScriptVm::default();
        first.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![action(2, 0)],
        });
        let team = first.create_team(owner, script, vec![], 0);
        let mut second = first.clone();
        for (vm, timer) in [
            (&mut first, CdTimer::started(90, 20)),
            (&mut second, CdTimer::started(95, 15)),
        ] {
            let state = vm.teams.get_mut(&team).unwrap();
            state.altered = true;
            state.just_altered = true;
            state.suspended = true;
            state.suspend_timer = timer;
        }

        assert_eq!(state_hash_at(&first, 100), state_hash_at(&second, 100));
        second.teams.get_mut(&team).unwrap().suspend_timer = CdTimer::started(95, 16);
        assert_ne!(state_hash_at(&first, 100), state_hash_at(&second, 100));
    }

    /// The core's record of the saved teams (`sim::teams::SavedTeams`) has
    /// the layout the team scripts save: a field added to, renamed in or
    /// moved in one and not the other fails here instead of in a save.
    #[test]
    fn the_cores_saved_record_has_the_team_scripts_layout() {
        use crate::util::save_codec::layout::describe;
        assert_eq!(
            describe::<LiveTeams>().unwrap(),
            describe::<SavedTeams>().unwrap()
        );
    }

    /// The live teams come back from the core's record as they went in: the
    /// teams with their members and targets, the next id, the AI trigger
    /// records and the teams to rejoin.
    #[test]
    fn live_teams_come_back_from_the_saved_record() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut vm = TeamScriptVm::default();
        let first = vm.create_team(owner, script, vec![7, 9], 3);
        let second = vm.create_team(owner, script, vec![11], 5);
        {
            let team = vm.teams.get_mut(&first).unwrap();
            team.mission_target = Some(TeamTarget::Object(40));
            team.zone = Some(TeamTarget::Cell { x: 12, y: -3 });
            team.refusal = Some(TeamScriptRefusal::InvalidArgument {
                action_id: 8,
                argument: -1,
            });
            team.scout_house = Some(owner);
            team.phobos_attack_item = Some(2);
            team.phobos_move_close_enough = Some(NativeF64Bits::from_bits(1.5_f64.to_bits()));
        }
        vm.ai_trigger_records.insert(
            script,
            AiTriggerTrackRecord::new(NativeF64Bits::from_bits(70.0_f64.to_bits())),
        );
        vm.rejoin_team.insert(11, first);

        let saved = vm.saved().unwrap();
        let restored = TeamScriptVm::attach(vm.definitions().clone(), Some(&saved)).unwrap();
        // The same through a whole save of the roster.
        let bytes = crate::util::save_codec::serialize(&vm).unwrap();
        let reread: TeamScriptVm = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(reread.saved().unwrap(), saved);
        assert_eq!(reread.rejoin_team, vm.rejoin_team);

        assert_eq!(restored.teams.get(&first), vm.teams.get(&first));
        assert_eq!(restored.teams.get(&second), vm.teams.get(&second));
        assert_eq!(restored.next_team_id, vm.next_team_id);
        assert_eq!(restored.ai_trigger_records, vm.ai_trigger_records);
        assert_eq!(restored.rejoin_team, vm.rejoin_team);
        assert_eq!(restored.team_for_member(9), Some((first, false)));
        assert_eq!(restored.team_for_member(11), Some((second, false)));
        let hash = |vm: &TeamScriptVm| {
            let mut hasher = DefaultHasher::new();
            vm.hash_state(8, &mut hasher);
            hasher.finish()
        };
        assert_eq!(hash(&restored), hash(&vm));
    }

    #[test]
    fn member_index_follows_the_member_lists_through_a_save() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut vm = TeamScriptVm::default();
        let first = vm.create_team(owner, script, vec![7, 9], 0);
        let second = vm.create_team(owner, script, vec![11], 0);
        assert_eq!(vm.team_for_member(9), Some((first, false)));

        vm.pointer_expired(7, true);
        assert_eq!(vm.team_for_member(7), None);
        assert_eq!(vm.team(first).unwrap().members().collect::<Vec<_>>(), [9]);
        vm.pointer_expired(9, false);
        assert_eq!(vm.team_for_member(9), Some((first, false)));

        let restored: TeamScriptVm =
            serde_json::from_str(&serde_json::to_string(&vm).unwrap()).unwrap();
        assert_eq!(restored.team_for_member(9), Some((first, false)));
        assert_eq!(restored.team_for_member(11), Some((second, false)));
    }

    #[test]
    fn gsi_04_05_ai_trigger_object_retains_first_native_family_across_roundtrip() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=DUP\n\
             [VehicleTypes]\n0=DUP\n\
             [AircraftTypes]\n0=DUP\n\
             [BuildingTypes]\n0=DUP\n\
             [DUP]\nStrength=100\nTechLevel=1\n",
        ))
        .expect("duplicate-family rules");
        let comparison = "00".repeat(32);
        let fixed = IniFile::from_str(&format!(
            "[AITriggerTypes]\n\
             AT=Duplicate,<none>,<all>,0,0,DUP,{comparison},1,1,1,1,0,1,0,<none>,1,1,1\n"
        ));
        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(
            rules.object("DUP").unwrap().category,
            ObjectCategory::Building,
            "the broad RuleSet lookup keeps its later-registry overlay winner"
        );
        assert_eq!(
            rules.ai_trigger_object("DUP").unwrap().category,
            ObjectCategory::Infantry,
            "native AITrigger lookup stops on the first matching family"
        );
        let expected = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: interner.get("DUP").unwrap(),
        };
        let trigger_id = interner.get("AT").unwrap();
        assert_eq!(
            vm.definitions.ai_trigger(trigger_id).unwrap().object_type,
            Some(expected)
        );

        let restored: TeamScriptVm =
            serde_json::from_str(&serde_json::to_string(&vm).unwrap()).unwrap();
        assert_eq!(
            restored
                .definitions()
                .ai_trigger(trigger_id)
                .unwrap()
                .object_type,
            Some(expected),
            "category-distinct AITrigger identity survives registry serialization"
        );
    }

    #[test]
    fn action3_cache_matches_live_team_step_waypoint_across_mutations() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut vm = TeamScriptVm::default();
        vm.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![
                TeamScriptAction {
                    action_id: 3,
                    argument: 42,
                },
                TeamScriptAction {
                    action_id: 0,
                    argument: 0,
                },
            ],
        });
        let team_id = vm.create_team(owner, script, vec![10, 20], 0);
        assert_eq!(vm.member_action3_waypoint(10), Some(42));
        vm.sync_action3_cache();
        assert_eq!(vm.member_action3_waypoint(10), Some(42));
        assert_eq!(vm.member_action3_waypoint(20), Some(42));
        assert_eq!(vm.member_action3_waypoint(99), None);

        // Mutating cursor away from action 3 invalidates the cached waypoint immediately.
        vm.teams.get_mut(&team_id).unwrap().cursor = 1;
        assert_eq!(vm.member_action3_waypoint(10), None);
        vm.sync_action3_cache();
        assert_eq!(vm.member_action3_waypoint(10), None);

        // Returning cursor to action 3 restores the cached waypoint; unforming hides it.
        vm.teams.get_mut(&team_id).unwrap().cursor = 0;
        vm.sync_action3_cache();
        assert_eq!(vm.member_action3_waypoint(20), Some(42));
        vm.teams.get_mut(&team_id).unwrap().formed = false;
        vm.sync_action3_cache();
        assert_eq!(vm.member_action3_waypoint(20), None);

        // Re-forming and editing the script definition updates the cached waypoint.
        vm.teams.get_mut(&team_id).unwrap().formed = true;
        vm.sync_action3_cache();
        assert_eq!(vm.member_action3_waypoint(10), Some(42));
        vm.definitions.script_mut_for_test(script).unwrap().actions[0].argument = 77;
        assert_eq!(vm.member_action3_waypoint(10), Some(77));
        vm.sync_action3_cache();
        assert_eq!(vm.member_action3_waypoint(10), Some(77));

        // Removing the team bumps TeamArray::writes and invalidates the table.
        let writes_before = vm.teams.writes();
        assert!(vm.teams.remove(&team_id).is_some());
        assert_ne!(vm.teams.writes(), writes_before);
        assert_eq!(vm.member_action3_waypoint(10), None);
        vm.sync_action3_cache();
        assert!(vm.derived.action3.is_empty());
        assert_eq!(vm.member_action3_waypoint(10), None);
    }

    /// A sync reads again only the teams written, added or removed since
    /// the last one (`TeamArray::take_changed`), and its tables hold what a
    /// read of every team finds, through every kind of write, a change of
    /// the scripts, a clone and a load.
    #[test]
    fn derived_team_tables_follow_the_teams_written_since_the_last_sync() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut vm = TeamScriptVm::default();
        vm.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![
                TeamScriptAction {
                    action_id: 3,
                    argument: 42,
                },
                TeamScriptAction {
                    action_id: 16,
                    argument: 7,
                },
            ],
        });
        let teams: Vec<u64> = (0..6)
            .map(|index| vm.create_team(owner, script, vec![100 + index, 200 + index], 0))
            .collect();
        let check = |vm: &TeamScriptVm, why: &str| {
            assert!(
                vm.derived.matches(&vm.teams, &vm.definitions),
                "after {why}: {:?}",
                vm.derived
            );
        };
        vm.sync_action3_cache();
        check(&vm, "the first sync");
        assert_eq!(vm.derived.action3.len(), teams.len());
        assert_eq!(vm.derived.unlatched, teams);

        // Writes to a few teams and a removal: those are read again.
        vm.teams.get_mut(&teams[1]).unwrap().cursor = 1;
        vm.teams.get_mut(&teams[3]).unwrap().leaving_map = true;
        vm.teams.get_mut(&teams[4]).unwrap().formed = false;
        let gone = teams[5];
        assert!(vm.teams.remove(&gone).is_some());
        vm.sync_action3_cache();
        check(&vm, "writes to some teams");
        assert_eq!(
            vm.derived.action3.iter().map(|&(id, _)| id).collect::<Vec<_>>(),
            [teams[0], teams[2], teams[3]]
        );
        assert_eq!(vm.derived.unlatched, [teams[0], teams[1], teams[2], teams[4]]);

        // A new team, a walk of every team for writing and a script change.
        let late = vm.create_team(owner, script, vec![300], 0);
        vm.sync_action3_cache();
        check(&vm, "a new team");
        assert!(vm.derived.unlatched.ends_with(&[late]));
        for team in vm.teams.values_mut() {
            team.leaving_map = true;
        }
        vm.sync_action3_cache();
        check(&vm, "a walk of every team");
        assert!(vm.derived.unlatched.is_empty());
        vm.definitions.script_mut_for_test(script).unwrap().actions[0].argument = 77;
        vm.sync_action3_cache();
        check(&vm, "a script change");
        assert!(vm.derived.action3.iter().all(|&(_, waypoint)| waypoint == 77));

        // A clone and a load start from what the teams hold.
        let mut cloned = vm.clone();
        assert!(cloned.derived.stamp.is_none() && !cloned.derived_current());
        assert_eq!(cloned.member_action3_waypoint(100), Some(77));
        cloned.sync_action3_cache();
        check(&cloned, "a clone");
        assert_eq!(cloned.derived.action3, vm.derived.action3);
        let saved = vm.saved().unwrap();
        let mut loaded = TeamScriptVm::attach(vm.definitions.clone(), Some(&saved)).unwrap();
        assert!(loaded.derived.stamp.is_none());
        loaded.sync_action3_cache();
        check(&loaded, "a load");
        assert_eq!(loaded.derived.action3, vm.derived.action3);
        assert_eq!(loaded.derived.unlatched, vm.derived.unlatched);
    }

    /// The leaving-map lookups answer as the teams do: from the derived
    /// tables while they are current, from the teams in between, with no
    /// team unlatched and with some.
    #[test]
    fn unlatched_leaving_map_lookups_answer_as_the_teams_do() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut vm = TeamScriptVm::default();
        vm.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![TeamScriptAction {
                action_id: 16,
                argument: 7,
            }],
        });
        let first = vm.create_team(owner, script, vec![10, 11], 0);
        let second = vm.create_team(owner, script, vec![20], 0);
        let answers = |vm: &TeamScriptVm| {
            [10, 11, 20, 99].map(|member| {
                let unlatched = vm.member_team_unlatched(member);
                assert_eq!(
                    unlatched,
                    vm.member_team_leaving_map(member) == Some(false),
                    "member {member}"
                );
                unlatched
            })
        };
        // New teams have the byte clear.
        assert!(vm.has_any_unlatched_leaving_map());
        assert_eq!(answers(&vm), [true, true, true, false]);
        vm.sync_action3_cache();
        assert!(vm.derived_current());
        assert!(vm.has_any_unlatched_leaving_map());
        assert_eq!(answers(&vm), [true, true, true, false]);

        // A member's latch: stale tables ask the teams until the next sync.
        vm.mark_member_team_leaving_map(11);
        assert!(!vm.derived_current());
        assert_eq!(answers(&vm), [false, false, true, false]);
        vm.sync_action3_cache();
        assert_eq!(vm.derived.unlatched, [second]);
        assert_eq!(answers(&vm), [false, false, true, false]);

        // Every team latched: no lookup has anything to find.
        vm.mark_member_team_leaving_map(20);
        vm.sync_action3_cache();
        assert!(!vm.has_any_unlatched_leaving_map());
        assert_eq!(answers(&vm), [false; 4]);

        // A latch the next mission target clears again.
        vm.teams.get_mut(&first).unwrap().leaving_map = false;
        assert!(vm.has_any_unlatched_leaving_map());
        vm.sync_action3_cache();
        assert!(vm.has_any_unlatched_leaving_map());
        assert_eq!(answers(&vm), [true, true, false, false]);
    }

    /// Vehicle-only unlatched teams do not trigger infantry leaving-map
    /// lookups once synced with live infantry categories.
    #[test]
    fn unlatched_infantry_table_skips_vehicle_only_teams() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut vm = TeamScriptVm::default();
        vm.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![TeamScriptAction {
                action_id: 16,
                argument: 7,
            }],
        });
        let vehicle_team = vm.create_team(owner, script, vec![100, 101], 0);
        let infantry_team = vm.create_team(owner, script, vec![200, 201], 0);
        let is_infantry = |id: u64| matches!(id, 200 | 201 | 202);

        vm.sync_unlatched_infantry_with(is_infantry);
        assert!(vm.has_any_unlatched_leaving_map());
        assert!(vm.has_any_unlatched_infantry_team());
        assert!(vm.infantry_team_unlatched(200));
        assert!(vm.infantry_team_unlatched(201));
        assert!(!vm.infantry_team_unlatched(202));

        // Latching the infantry team leaves only the vehicle team unlatched.
        vm.mark_member_team_leaving_map(200);
        vm.sync_unlatched_infantry_with(is_infantry);
        assert!(vm.has_any_unlatched_leaving_map());
        assert!(!vm.has_any_unlatched_infantry_team());
        assert!(!vm.infantry_team_unlatched(200));
        assert!(!vm.infantry_team_unlatched(201));

        // Unlatching the infantry team again restores both queries.
        vm.teams.get_mut(&infantry_team).unwrap().leaving_map = false;
        assert!(vm.has_any_unlatched_infantry_team());
        assert!(vm.infantry_team_unlatched(201));
        vm.sync_unlatched_infantry_with(is_infantry);
        assert!(vm.has_any_unlatched_infantry_team());
        assert!(vm.infantry_team_unlatched(200));
        assert!(vm.infantry_team_unlatched(201));

        // Mutating the vehicle team leaves the infantry table accurate.
        vm.teams.get_mut(&vehicle_team).unwrap().leaving_map = true;
        vm.sync_unlatched_infantry_with(is_infantry);
        assert!(vm.has_any_unlatched_infantry_team());
        assert!(vm.infantry_team_unlatched(200));

        // Syncing action3 cache between mutations forwards pending team IDs
        // to the infantry sync, and detaching a target preserves both caches.
        vm.teams.get_mut(&infantry_team).unwrap().mission_target =
            Some(TeamTarget::Object(999));
        vm.sync_action3_cache();
        vm.sync_unlatched_infantry_with(is_infantry);
        assert!(vm.derived_current());
        assert!(vm.has_any_unlatched_infantry_team());
        vm.detach_target(TeamTarget::Object(999), None);
        assert!(vm.derived_current());
        assert_eq!(vm.team(infantry_team).unwrap().mission_target, None);
        assert!(vm.has_any_unlatched_infantry_team());
    }
}
