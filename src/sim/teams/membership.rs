//! Leaving a team, from the member's side.
//!
//! `TeamClass::Remove_Member` writes the team's list, which the roster keeps
//! ([`TeamRoster::drop_member`]), and two things of the world's: the leaving
//! object and, for a computer house's object, the team's Tag on it in the
//! trigger runtime. The world's part lives here, so every area that makes an
//! object leave its team (its death, a capture, a new order) calls one place
//! with the owners it holds.
//!
//! ## Dependency rules
//! - Names the roster trait and world parts; never the team scripts.

use super::{TeamMemberTypeIdentity, TeamRoster};
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::CallFollowUps;
use crate::sim::world::Simulation;
use crate::sim::world::lifecycle::{ObjectPlacementScope, object_placement_scope_active};

/// An object's TechnoType identity (`vt+0x88`), as TaskForce entries name
/// types.
pub fn member_type_identity(entity: &GameEntity) -> TeamMemberTypeIdentity {
    let category = match entity.category() {
        EntityCategory::Infantry => ObjectCategory::Infantry,
        EntityCategory::Unit => ObjectCategory::Vehicle,
        EntityCategory::Aircraft => ObjectCategory::Aircraft,
        EntityCategory::Structure => ObjectCategory::Building,
    };
    TeamMemberTypeIdentity {
        category,
        id: entity.type_ref(),
    }
}

/// `TeamClass::Remove_Member @ 0x006EA870` of `entity_id` from team
/// `team_id` (a no-op for an object not in it): an object of a house no
/// human controls loses the team's Tag (`0x006EA892..0x006EA8B5`); it
/// stops counting against the first entry of its type, leaves the list, drops its
/// suspended mission, destination and target (`+0xB0`, `+0x5A8`,
/// `+0x2B8`) and, active, not falling (`+0x425`), out of limbo and
/// unless `no_idle`, enters its idle mode (`vt+0x484(0, 1)`), which an
/// object-placement scope skips: `0x006EAA1E` tests `[0x00A8E7AC]` first.
/// If no member left is initiated, the head is, and the team loses its
/// centre. The team is marked altered. The idle entry is left for the
/// caller ([`crate::sim::world::CallFollowUp::Idle`]), which makes it when
/// its call returns.
///
/// Sim-scale deviation: the team's own rest after the idle entry
/// (`0x006EAA5A..0x006EAA7B`) applies at once, before it and before the
/// member's own clears. It writes only the team (its head's initiated
/// byte, its centre and the altered bytes), and the idle entry reads
/// only the member's own team (`+0x5D4`), which the unlink cleared.
pub fn team_remove_member(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    teams: &mut dyn TeamRoster,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    team_id: u64,
    entity_id: u64,
    no_idle: bool,
) {
    if teams.team_of(entity_id) != Some(team_id) {
        return;
    }
    //6EA892..6EA8B5 clears only this Team's Tag and only when the
    //member has a House that IsControlledByHuman50B730 refuses.
    if entities
        .get(entity_id)
        .and_then(|entity| houses.get(&entity.owner()))
        .is_some_and(|house| !house.is_controlled_by_human(session.rule_policy()))
    {
        triggers.clear_team_member_trigger_tag(team_id, entity_id);
    }
    let member_type = entities.get(entity_id).map(member_type_identity);
    if !teams.drop_member(team_id, entity_id, member_type) {
        return;
    }
    let idles = entities
        .hot_slot_mut(entity_id)
        .is_some_and(|(entity, mut hot)| {
            hot.mission_mut().clear_suspended();
            entity.navigation.clear_suspended_nav_com();
            entity.seldom.suspended_attack_target.clear();
            let status = hot.status();
            status.is_object_alive() && !entity.crash.is_crashing() && !status.in_limbo()
        });
    let scoped = object_placement_scope_active(object_placement_scope_depth);
    if idles && !no_idle && !scoped {
        call_follow_ups.idle(entity_id);
    }
}

/// Remove `entity_id` from whatever team it is in; the object side's
/// `if (Team) Team->Remove_Member(this, -1, no_idle)`.
pub(crate) fn leave_team(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    teams: &mut dyn TeamRoster,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    entity_id: u64,
    no_idle: bool,
) {
    if let Some(team_id) = teams.team_of(entity_id) {
        team_remove_member(
            object_placement_scope_depth,
            entities,
            call_follow_ups,
            session,
            teams,
            houses,
            triggers,
            team_id,
            entity_id,
            no_idle,
        );
    }
}

/// Remove every member of team `team_id`, head first, as the destructor
/// and the base-defense suspension do (`while (Member)
/// Remove_Member(Member, -1, 0)`). The members' idle entries are left
/// for the world caller, which applies them when its call returns.
///
/// Sim-scale deviation (notes wait for the world caller): every member
/// leaves before the first one's idle entry (`0x006EAA1E`) applies, not
/// between the removals. An idle entry reads its own object and whether
/// it is in a team, which the unlinks have already cleared, and a removal
/// reads only the team's list.
pub(crate) fn team_remove_all_members(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    teams: &mut dyn TeamRoster,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    team_id: u64,
) {
    while let Some(head) = head_member(teams, team_id) {
        team_remove_member(
            object_placement_scope.depth(),
            entities,
            call_follow_ups,
            session,
            teams,
            houses,
            triggers,
            team_id,
            head,
            false,
        );
        // The roster's member index and its lists change together, so the
        // head left; a stale head would otherwise stop this loop. Dropping
        // it also gives the team a removal's rest (the next head initiated,
        // no centre, altered), which the plain unlink before did not.
        if head_member(teams, team_id) == Some(head) {
            debug_assert!(false, "team {team_id} kept member {head}");
            teams.drop_member(team_id, head, None);
        }
    }
}

/// `0x006EC250`, called by `TechnoClass::RespondToBaseAttack @
/// 0x007081A9`: every team of `owner`, in team order, whose TeamType's
/// `Priority=` is below `priority` (signed) loses all its members, is
/// marked altered and is suspended (`+0x83`) for `duration` frames from
/// now (`+0x64`/`+0x6C`). The members' idle entries are left for the
/// world caller, which applies them before its responder scan.
pub(crate) fn suspend_teams_for_base_defense(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    teams: &mut dyn TeamRoster,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    owner: InternedId,
    priority: i32,
    duration: i32,
) {
    let now = session.binary_frame() as i32;
    let definitions = teams.definitions();
    let suspended: Vec<u64> = teams
        .teams_in_order()
        .filter(|team| {
            // A team without a TeamType is never below a priority.
            team.owner() == owner
                && team
                    .team_type_id()
                    .and_then(|id| definitions.team_type(id))
                    .is_some_and(|definition| definition.priority < priority)
        })
        .map(|team| team.id())
        .collect();
    for team_id in suspended {
        team_remove_all_members(
            entities,
            call_follow_ups,
            session,
            object_placement_scope,
            teams,
            houses,
            triggers,
            team_id,
        );
        teams.suspend_team(team_id, now, duration);
    }
}

/// The first member of team `team_id`'s list.
fn head_member(teams: &dyn TeamRoster, team_id: u64) -> Option<u64> {
    teams.team(team_id)?.members().next()
}

/// TeamFlash6EF5F0 for one member: the signed store to Techno+F0, as the
/// team's walk of +54/+5D8 and Script50's inline loop (6E9CFF..6E9D18) make
/// it. Neither asks TechnoFlash6F9DD0 or filters dead, limbo, disguised or
/// foreign members. Original Steam gamemd; trigger_flash_team's native
/// dispatch/member controls and team_creation's signed countdown rows.
pub(crate) fn team_flash_member(entities: &mut EntityStore, member: u64, frames: i32) {
    if let Some(flashing) = entities.flashing_mut(member) {
        flashing.start(frames);
    }
}

/// TeamTypeFlash6F1F30, called by TAction104 at6DF574. Matching teams
/// in live registration order flash all their linked members, including
/// teams owned by another House. Member writes have no callback and do
/// not change the registry, so the existing order can be read directly.
pub(crate) fn flash_teams_of_type(
    entities: &mut EntityStore,
    teams: &dyn TeamRoster,
    team_type: InternedId,
    frames: i32,
) {
    for team in teams.teams_in_order() {
        if team.team_type_id() == Some(team_type) {
            for member in team.members() {
                team_flash_member(entities, member, frames);
            }
        }
    }
}

impl Simulation {
    /// [`flash_teams_of_type`] over this world.
    pub fn flash_teams_of_type(&mut self, team_type: InternedId, frames: i32) {
        flash_teams_of_type(
            &mut self.substrate.entities,
            &*self.team_script_vm,
            team_type,
            frames,
        )
    }
}

/// `TeamClass::Add_Member @ 0x006EA500`'s store of the team's group on the
/// member it linked (`0x006EA57C`).
pub fn team_member_set_group(entities: &mut EntityStore, member: u64, group: i32) {
    if let Some(entity) = entities.get_mut(member) {
        entity.assign_object_group(group);
    }
}

/// `Add_Member`'s store of the team type's `AreTeamMembersRecruitable` into
/// the member's `+0x422` (`0x006EA5F5`).
pub fn team_member_set_recruitable(entities: &mut EntityStore, member: u64, recruitable: bool) {
    if let Some(entity) = entities.get_mut(member) {
        entity
            .seldom
            .base_defense_response
            .set_team_recruitable(recruitable);
    }
}

/// A member a team stopped while it held a target it cannot fire at: its
/// next scans narrow.
pub fn team_member_stopped_cannot_fire(entities: &mut EntityStore, member: u64) {
    if let Some(entity) = entities.get_mut(member) {
        entity
            .seldom
            .foot_retarget_after_stop
            .mark_stopped_cannot_fire();
    }
}

/// Every one of `members` takes its next visit, asleep or not
/// (`world::idle_sleep`).
pub fn team_members_wake(entities: &mut EntityStore, members: &[u64]) {
    for &member in members {
        entities.wake(member);
    }
}

/// [`team_remove_all_members`] over the object substrate.
pub fn team_release_members(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    teams: &mut dyn TeamRoster,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    team_id: u64,
) {
    team_remove_all_members(
        &mut substrate.entities,
        &mut substrate.call_follow_ups,
        session,
        object_placement_scope,
        teams,
        houses,
        triggers,
        team_id,
    )
}

impl Simulation {
    /// [`team_remove_member`] over this world.
    pub fn team_remove_member(&mut self, team_id: u64, entity_id: u64, no_idle: bool) {
        team_remove_member(
            self.object_placement_scope_depth(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.session,
            &mut *self.team_script_vm,
            &self.houses,
            &mut self.trigger_runtime,
            team_id,
            entity_id,
            no_idle,
        )
    }

    /// [`team_flash_member`] over this world.
    pub fn team_flash_member(&mut self, member: u64, frames: i32) {
        team_flash_member(&mut self.substrate.entities, member, frames);
    }
}
