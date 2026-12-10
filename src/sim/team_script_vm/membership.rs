//! Who joins a team and who leaves it: `TeamClass::Can_Add @ 0x006EA610`,
//! `Add_Member @ 0x006EA500`, `Remove_Member @ 0x006EA870` and `Recruit @
//! 0x006EAA90`, with the two callers that empty a team: its destructor
//! (`0x006E8DE0`) and the base-defense suspension (`0x006EC250`).
//!
//! The VM owns the member lists; these functions keep each member's own
//! state in step with them.
//!
//! Native evidence: the instruction-level specs in
//! `vera20k-dev/research/chain5/chain5_recruit_native.md`, and the
//! disassembly saved beside it (`asm/canadd.asm`, `addmember.asm`,
//! `removemember.asm`, `recruit.asm`, `team_dtor.asm`). Native execution:
//! `tools/team_recruit_oracle.py`'s `recruit` rows (the group filter and
//! penalty, the wrapping key, ties, the Unit search's own test, the entry
//! gate) replay in `recruit_oracle_tests`.
//!
//! RESIDUALS (none has a retail producer or reader that changes a skirmish):
//! - `Remove_Member` sets `+0x6B8` on every object it is called for; only a
//!   `Weeder=` unit's Mission_Guard reads it (`0x00740A60`), and VERA's
//!   Weeder takes its own guard arm.
//! - Of `Can_Add`'s building-entry flags (`0x004E0080`) only the Bio Reactor
//!   and Battle Bunker seeks' `+0x68F` and `+0x690` are written
//!   (`sim::building_entry`).
//! - `Recruit` adds a recruited unit's passengers (`0x006EADE8..0x006EAE17`);
//!   a passenger is in limbo, which `Can_Add` refuses while `ScenarioInit`
//!   is 0, so the loop adds nothing in play and is not ported.
//! - The team's Risk (`+0x4C`, the members' `ThreatPosed=` sum) is not kept:
//!   no ported reader.
//! - `Remove_Member`'s callers in unported owners do not remove: the team
//!   change and merge (`0x006E96FD`, `0x006ECFF8`). The occupant release
//!   with Hunt (`0x0045812B`, `garrison_eject.rs`) and script actions 60 and
//!   64 (`0x006E9E24`, `0x006E9F38`, `actions.rs`) are ported and remove.
//! - The removal loops of the five per-seek member loops from `0x006ECB50`
//!   (`0x006ECB7C..0x006ECCBC`) and of `0x0070F890` (`0x0070F8C7`) are not
//!   ported: none of these functions has a call or a pointer anywhere in the
//!   executable (`tools.native_inspect calls` and `find-bytes`).

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::ground_pose::position_world_xy;
use crate::sim::world::Simulation;

use super::{
    AiTriggerFeedbackRules, TeamMember, TeamMemberTypeIdentity, member_type_identity,
    script_action_at,
};
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::orders::team_member_clear_target;
use crate::sim::team_script_vm::team_ai::team_calc_center;
use crate::sim::team_script_vm::team_ai::team_target_xy;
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
use crate::sim::world::lifecycle::object_placement_scope_active;

/// `Recruit`'s penalty on a candidate outside the team's group, added to
/// the squared distance (`0x006EABFA`).
const OTHER_GROUP_PENALTY: i32 = 0x3200;

/// Whether a TaskForce entry of `amount` with `recruited` members counted
/// against it wants more (signed), as `TeamClass::AI`'s recruit loop
/// (`0x006E927A`) and `Recruit` (`0x006EAB43`) test it.
pub(super) const fn entry_short(amount: i32, recruited: i32) -> bool {
    amount > recruited
}

/// An object `Recruit` weighs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RecruitCandidate {
    pub(super) id: u64,
    /// Its location's XY (`vt+0x48`).
    pub(super) xy: [i32; 2],
    /// Its team group (`+0x214`).
    pub(super) group: i32,
    /// It passes the search's own tests: for a unit, the team's house's and
    /// of the entry's type.
    pub(super) matches: bool,
}

/// The walks of a house's objects one team's recruit loop shares between its
/// short TaskForce entries of a class in one update (`TeamClass::AI`'s loop,
/// `0x006E927A`); see [`team_recruit`].
#[derive(Debug, Default)]
pub(super) struct RecruitWalks(Vec<RecruitWalk>);

/// One walk of a house's objects of one class.
#[derive(Debug)]
struct RecruitWalk {
    class: EntityCategory,
    /// The ids the store listed for the house and class: the walk holds
    /// while it lists exactly these.
    owned: Vec<u64>,
    /// Those of a TaskForce type, in the same order.
    typed: Vec<u64>,
}

impl RecruitWalks {
    /// The ids of a TaskForce type the walk of `class` found, while the
    /// store still lists `owned` for it.
    fn typed(&self, class: EntityCategory, owned: &[u64]) -> Option<&[u64]> {
        self.0
            .iter()
            .find(|walk| walk.class == class && walk.owned == owned)
            .map(|walk| walk.typed.as_slice())
    }

    fn keep(&mut self, class: EntityCategory, owned: &[u64], typed: Vec<u64>) {
        self.0.retain(|walk| walk.class != class);
        self.0.push(RecruitWalk {
            class,
            owned: owned.to_vec(),
            typed,
        });
    }
}

/// `Recruit`'s search (`0x006EAB86..0x006EAE19`) over one class array in
/// order: a candidate in the team's `group` (any with -2), or any for a
/// `Recruiter=` TeamType, is keyed by its squared XY distance to `origin`
/// (`0x005F6560`, `native_coord::squared_xy_distance_for_map`) plus `0x3200`
/// outside the group (wrapping); it
/// wins when it passes its own tests, its key is below the best (signed) or
/// the best is still -1, and `can_add` admits it. A VERA-only map compares the
/// true 64-bit square, so the wrap cannot make a far candidate win.
pub(super) fn recruit_pick(
    candidates: impl IntoIterator<Item = RecruitCandidate>,
    origin: [i32; 2],
    group: i32,
    recruiter: bool,
    mut can_add: impl FnMut(u64) -> bool,
    ares: bool,
    vera_only_map: bool,
) -> Option<u64> {
    let mut best = -1i64;
    let mut winner = None;
    for candidate in candidates {
        if !(group == -2 || candidate.group == group || recruiter) {
            continue;
        }
        let distance = crate::util::native_coord::squared_xy_distance_for_map(
            candidate.xy,
            origin,
            ares,
            vera_only_map,
        );
        let key = if candidate.group != group {
            other_group_key(distance, vera_only_map)
        } else {
            distance
        };
        if candidate.matches && (key < best || best == -1) && can_add(candidate.id) {
            winner = Some(candidate.id);
            best = key;
        }
    }
    winner
}

/// `OTHER_GROUP_PENALTY` added to a candidate outside the team's group. The
/// original adds it in 32-bit wrapping arithmetic; a VERA-only map adds it to
/// the true 64-bit square.
fn other_group_key(distance: i64, vera_only_map: bool) -> i64 {
    if vera_only_map {
        distance + i64::from(OTHER_GROUP_PENALTY)
    } else {
        i64::from((distance as i32).wrapping_add(OTHER_GROUP_PENALTY))
    }
}

/// gamemd.exe, `TeamTypeClass::Can_Recruit @ 0x006F1E20`, called by
/// HouseClass::Has_Factories_For_TeamType509610 before a Team exists.
/// Reads the existing membership, life, mission, radio and recruitment
/// owners. Unlike TeamClass::Can_Add, this has no TaskForce-slot test,
/// placement-scope, airport-contact or unloading exceptions, or entry,
/// bunker, drain and Magnetron gates. It performs no writes or RNG draws.
pub(crate) fn team_type_can_recruit(
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_type_id: crate::sim::intern::InternedId,
    entity_id: u64,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
) -> bool {
    let vm = teams;
    let Some(team_type) = vm.team_type_definition(team_type_id) else {
        return false;
    };
    let current_type = vm.member_team_type(entity_id);
    if current_type.is_some_and(|current| current.id == team_type_id) {
        return false;
    }
    let Some(entity) = entities.get(entity_id) else {
        return false;
    };
    if entity.health.current() <= 0
        || !entity.lifecycle.object_alive()
        || entity.lifecycle.in_limbo()
        || !entity.seldom.radio_contacts.is_empty()
        || entity.owner() != owner
        || !crate::sim::mission::control::mission_recruitable(rules, entity.mission.effective())
    {
        return false;
    }
    let autocreate = vm
        .definitions
        .team_type_ini(team_type_id)
        .is_some_and(|metadata| metadata.autocreate);
    if (!entity.seldom.base_defense_response.recruitable_a() && !autocreate)
        || (!entity.seldom.base_defense_response.recruitable_b() && autocreate)
        || current_type.is_some_and(|current| current.priority >= team_type.priority)
    {
        return false;
    }
    if entity.category() == EntityCategory::Aircraft
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                crate::sim::combat::combat_weapon::weapon_for_index(
                    object,
                    entity.veterancy.rank(),
                    0,
                )
                .and_then(|record| record.weapon_id)
                .is_some()
            })
        && entity.ammo().is_some_and(|ammo| ammo.current() == 0)
    {
        return false;
    }
    true
}

/// `TeamClass::Can_Add @ 0x006EA610`: whether `entity_id` may join team
/// `team_id`, and the TaskForce entry it counts against, the first of
/// its type. A `constrained` add (mind control's `0x006EA4F0`) skips the
/// type and count tests; with no entry of its type the answer is the
/// entry count.
///
/// In order, it refuses: a member of this team; an object not active
/// (`+0x90`), at zero Health or in limbo (`+0x81`; `ScenarioInit` is 0
/// in play); another house's; one in radio contact, unless an
/// `AirportBound=` aircraft (`0x0065AE30`); one of no entry's type; one
/// on a mission MissionControl does not let recruit (`0x005B36E0`); one
/// whose map recruit byte (`+0x421`) is clear, for a TeamType that is
/// not `Autocreate=`; one whose team recruit byte (`+0x422`) is clear,
/// for an `Autocreate=` TeamType, unless an aircraft or the team's
/// current action is 8 (Unload); one seeking a building's entry
/// (`0x004E0080`, [`crate::sim::building_entry`]); one draining
/// (`+0x1CC`) or in a tank bunker (`+0x2E4`); a member of a team whose
/// TeamType's `Priority=` is not lower (signed); an armed aircraft out
/// of ammo (`+0x2FC`); one whose entry is full (signed); and one a
/// Magnetron holds (`+0x2B0`, `0x006EA841`). Original RA2's (game.exe
/// `0x006B8DC0`) refuses neither a seeker of a building's entry, nor one
/// draining, in a tank bunker or held by a Magnetron.
pub(crate) fn team_can_add(
    object_placement_scope_depth: u32,
    entities: &EntityStore,
    interner: &StringInterner,
    teams: &TeamScriptVm,
    team_id: u64,
    entity_id: u64,
    constrained: bool,
    rules: &RuleSet,
) -> Option<usize> {
    let vm = teams;
    let team = vm.teams.get(&team_id)?;
    let current_team = vm.member_team.get(&entity_id).copied();
    if current_team == Some(team_id) {
        return None;
    }
    let entity = entities.get(entity_id)?;
    if !entity.lifecycle.object_alive()
        || entity.health.current() == 0
        || (entity.lifecycle.in_limbo()
            && !object_placement_scope_active(object_placement_scope_depth))
        || entity.owner() != team.owner
    {
        return None;
    }
    let aircraft = entity.category() == EntityCategory::Aircraft;
    let object = interner.object_type(entity.type_ref(), rules)?;
    if !entity.seldom.radio_contacts.is_empty() && !(aircraft && object.airport_bound) {
        return None;
    }
    let entries = vm.task_force_entries(team);
    let member_type = member_type_identity(entity);
    let slot = entries
        .iter()
        .position(|entry| entry.member_type == member_type)
        .unwrap_or(entries.len());
    if slot == entries.len() && !constrained {
        return None;
    }
    if !crate::sim::mission::control::mission_recruitable(rules, entity.mission.effective()) {
        return None;
    }
    let metadata = team
        .team_type_id
        .and_then(|id| vm.definitions.team_type_ini(id));
    let autocreate = metadata.is_some_and(|metadata| metadata.autocreate);
    if !entity.seldom.base_defense_response.recruitable_a() && !autocreate {
        return None;
    }
    let unloading = script_action_at(vm.definitions.script(team.script_id), team.cursor)
        .is_some_and(|action| action.action_id == 8);
    if !entity.seldom.base_defense_response.recruitable_b()
        && autocreate
        && !(unloading || aircraft)
    {
        return None;
    }
    let ra2 = rules.ra2();
    // `0x006EA79B..0x006EA7A4`: one seeking a building's entry.
    if !ra2 && entity.seldom.building_entry.seeking() {
        return None;
    }
    if !ra2 && (entity.drain.target().is_some() || entity.bunker.link().installed_in().is_some()) {
        return None;
    }
    if let Some(current) = current_team.and_then(|id| vm.teams.get(&id))
        && vm.priority(current) >= vm.priority(team)
    {
        return None;
    }
    if aircraft
        && crate::sim::combat::combat_weapon::weapon_for_index(object, entity.veterancy.rank(), 0)
            .and_then(|record| record.weapon_id)
            .is_some()
        && entity.ammo().is_some_and(|ammo| ammo.current() == 0)
    {
        return None;
    }
    if !constrained && team.slot_counts[slot] >= entries[slot].count {
        return None;
    }
    if !ra2 && entity.lift.source().is_some() {
        return None;
    }
    Some(slot)
}

/// `TeamClass::Add_Member @ 0x006EA500`: after [`Self::team_can_add`],
/// the object leaves its old team, counts against its entry (not when
/// `constrained`), joins the head of the list, initiated only as the
/// first member (`+0x689`), gives the team a centre if it has none
/// (`Calc_Center`), marks the team altered (`+0x7D`/`+0x7E`) and takes
/// the TeamType's `AreTeamMembersRecruitable=` as its team recruit byte
/// (`+0x422`, which leaving does not restore).
///
/// The old team's Remove_Member leaves the object's idle entry for the
/// world caller; the join, which gamemd makes after it, is then left
/// after it too ([`crate::sim::world::CallFollowUp::TeamJoin`]): the idle
/// pick reads whether the object is in a team (`+0x5D4`, Infantry
/// `0x0051CBA0`, Unit `0x00738970`). Its world caller applies both when
/// its call returns. The answer is Can_Add's.
pub(crate) fn team_add_member(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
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
    teams: &mut TeamScriptVm,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    triggers: &mut TriggerRuntime,
    team_id: u64,
    entity_id: u64,
    constrained: bool,
    rules: &RuleSet,
) -> bool {
    let Some(slot) = team_can_add(
        object_placement_scope.depth(),
        &*entities,
        interner,
        &*teams,
        team_id,
        entity_id,
        constrained,
        rules,
    ) else {
        return false;
    };
    if let Some(old_team) = teams.member_team.get(&entity_id).copied() {
        let left = call_follow_ups.len();
        team_remove_member(
            object_placement_scope.depth(),
            &mut *entities,
            &mut *call_follow_ups,
            session,
            &mut *teams,
            houses,
            &mut *triggers,
            old_team,
            entity_id,
            false,
        );
        if call_follow_ups.len() > left {
            call_follow_ups.push(crate::sim::world::CallFollowUp::TeamJoin {
                team: team_id,
                id: entity_id,
                constrained,
                slot,
            });
            return true;
        }
    }
    team_join_member(
        playfield_bounds,
        occupancy,
        raw_occupation,
        entities, slave_managers,
        voxel_anims,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        fog,
        alliances,
        teams,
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

/// The rest of `TeamClass::Add_Member @ 0x006EA500` after the old team's
/// Remove_Member (`0x006EA53D..0x006EA603`), for TaskForce entry `slot`,
/// which Can_Add chose: the object counts against it (not when
/// `constrained`), joins the head of the list and takes the team's
/// group, Tag, centre and recruit byte. False only when the team is gone.
pub(crate) fn team_join_member(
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
    teams: &mut TeamScriptVm,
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
    let vm = &mut *teams;
    let (recruitable, on_trans_only) = vm
        .teams
        .get(&team_id)
        .and_then(|team| team.team_type_id)
        .and_then(|id| vm.definitions.team_type_ini(id))
        .map_or((true, false), |metadata| {
            (
                metadata.are_team_members_recruitable,
                metadata.on_trans_only(),
            )
        });
    let Some(team) = vm.teams.get_mut(&team_id) else {
        return false;
    };
    if !constrained {
        team.slot_counts[slot] = team.slot_counts[slot].wrapping_add(1);
    }
    let initiated = team.members.is_empty();
    let centreless = team.zone.is_none();
    vm.link_member(
        team_id,
        TeamMember {
            id: entity_id,
            initiated,
        },
    );
    // gamemd.exe Add_Member6EA500 stores Get_Group6F1870 at6EA57C,
    // after linking and before Tag inheritance. Remove_Member retains it.
    let group = vm.team_group(
        vm.teams
            .get(&team_id)
            .expect("the member was linked to this Team just above"),
    );
    if let Some(entity) = entities.get_mut(entity_id) {
        entity.assign_object_group(group);
    }
    //6EA58C..6EA5B0: B3=0 inherits a nonNULL Team Tag on every member;
    //B3=1 requires signed Type+5E0 Passengers>0. The Tag owner preserves
    //the Object attachment when Team+70 is NULL (6EA582..6EA587).
    //Executed eight-way controls: tools/spatial_oracle/team_creation.
    if !on_trans_only
        || entities
            .get(entity_id)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.passengers > 0)
    {
        triggers.attach_team_member_trigger_tag(team_id, entity_id);
    }
    if centreless {
        team_calc_center(
            playfield_bounds,
            object_placement_scope.depth(),
            occupancy,
            raw_occupation,
            &*entities,
            slave_managers,
            voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            debug_tools,
            fog,
            alliances,
            &mut *teams,
            houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            ares_firestorm,
            team_id,
            rules,
        );
    }
    if let Some(team) = teams.teams.get_mut(&team_id) {
        team.altered = true;
        team.just_altered = true;
    }
    if let Some(entity) = entities.get_mut(entity_id) {
        // `+0x422` (`0x006EA5F5`).
        entity
            .seldom
            .base_defense_response
            .set_team_recruitable(recruitable);
    }
    true
}

/// `TeamClass::Remove_Member @ 0x006EA870` of `entity_id` from team
/// `team_id` (a no-op for an object not in it): it stops counting
/// against the first entry of its type, leaves the list, drops its
/// suspended mission, destination and target (`+0xB0`, `+0x5A8`,
/// `+0x2B8`) and, active, not falling (`+0x425`), out of limbo and
/// unless `no_idle`, enters its idle mode (`vt+0x484(0, 1)`), which an
/// object-placement scope skips: `0x006EAA1E` tests `[0x00A8E7AC]` first.
/// If no member left is initiated, the head is, and the team loses its
/// centre. The team is marked altered. The idle entry is left for the
/// caller ([`crate::sim::world::CallFollowUp::Idle`]), which makes it when
/// its call returns.
///
/// Sim-scale deviation: the rest after the idle entry
/// (`0x006EAA5A..0x006EAA7B`, [`TeamScriptVm::finish_member_removal`])
/// applies at once, before it. It writes only the team (its head's
/// initiated byte, its centre and the altered bytes), and the idle entry
/// reads only the member's own team (`+0x5D4`), which the unlink cleared.
pub(crate) fn team_remove_member(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    team_id: u64,
    entity_id: u64,
    no_idle: bool,
) {
    if teams.member_team.get(&entity_id) != Some(&team_id) {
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
    let Some(team) = teams.teams.get(&team_id) else {
        return;
    };
    let slot = teams
        .task_force_entries(team)
        .iter()
        .position(|entry| Some(entry.member_type) == member_type);
    let other_initiated = team
        .members
        .iter()
        .any(|member| member.id != entity_id && member.initiated);
    if let Some(team) = teams.teams.get_mut(&team_id)
        && let Some(slot) = slot
    {
        team.slot_counts[slot] = team.slot_counts[slot].wrapping_sub(1);
    }
    teams.unlink_member(team_id, entity_id);
    let idles = entities.get_mut(entity_id).is_some_and(|entity| {
        entity.mission.clear_suspended();
        entity.navigation.clear_suspended_nav_com();
        entity.seldom.suspended_attack_target.clear();
        entity.lifecycle.object_alive()
            && !entity.crash.is_crashing()
            && !entity.lifecycle.in_limbo()
    });
    let scoped = object_placement_scope_active(object_placement_scope_depth);
    if idles && !no_idle && !scoped {
        call_follow_ups.idle(entity_id);
    }
    teams.finish_member_removal(team_id, other_initiated);
}

impl Simulation {
    /// [`team_remove_member`] with what it leaves applied, as its world
    /// callers do.
    #[cfg(any(test, feature = "test-support"))]
    pub fn team_remove_member_for_test(
        &mut self,
        team_id: u64,
        entity_id: u64,
        no_idle: bool,
        rules: &RuleSet,
    ) {
        team_remove_member(
            self.object_placement_scope_depth(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.session,
            self.team_script_vm.vm_mut(),
            &self.houses,
            &mut self.trigger_runtime,
            team_id,
            entity_id,
            no_idle,
        );
        self.apply_call_follow_ups_for_test(rules);
    }
}

/// `TeamClass::Has_Entered_Map @ 0x006EC370`: no member of team `team_id`
/// is outside the playfield (`+0x3D5`); an empty team answers true.
pub(crate) fn team_has_entered_map(
    entities: &EntityStore,
    teams: &TeamScriptVm,
    team_id: u64,
) -> bool {
    teams.team(team_id).is_none_or(|team| {
        team.members().all(|member| {
            entities
                .get(member)
                .is_some_and(|entity| entity.in_playfield())
        })
    })
}

/// Remove `entity_id` from whatever team it is in; the object side's
/// `if (Team) Team->Remove_Member(this, -1, no_idle)`.
pub(crate) fn leave_team(
    object_placement_scope_depth: u32,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    entity_id: u64,
    no_idle: bool,
) {
    if let Some(team_id) = teams.member_team.get(&entity_id).copied() {
        team_remove_member(
            object_placement_scope_depth,
            &mut *entities,
            &mut *call_follow_ups,
            session,
            &mut *teams,
            houses,
            &mut *triggers,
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
fn team_remove_all_members(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    team_id: u64,
) {
    while let Some(head) = teams
        .teams
        .get(&team_id)
        .and_then(|team| team.members.first())
        .map(|member| member.id)
    {
        team_remove_member(
            object_placement_scope.depth(),
            &mut *entities,
            &mut *call_follow_ups,
            session,
            &mut *teams,
            houses,
            &mut *triggers,
            team_id,
            head,
            false,
        );
        // The member index and the lists change together, so the head
        // left; a stale head would otherwise stop this loop.
        let vm = &mut *teams;
        if vm
            .teams
            .get(&team_id)
            .and_then(|team| team.members.first())
            .is_some_and(|member| member.id == head)
        {
            debug_assert!(false, "team {team_id} kept member {head}");
            vm.unlink_member(team_id, head);
        }
    }
}

/// `TeamClass::Recruit @ 0x006EAA90` for TaskForce entry `slot`: while
/// the entry is short (signed), the class array of the entry's type is
/// searched in construction order for the object nearest the team's
/// centre (`+0x34`, or the origin without one) that `Can_Add` admits,
/// by the wrapping i32 squared XY distance (`0x005F6560`), plus
/// `0x3200` outside the team's group; a candidate replaces the best only
/// when strictly nearer, or the best is still -1. A unit must also be
/// the team's house's and of the entry's own type; an infantryman or an
/// aircraft may be of any entry's type. The winner loses its target
/// (`vt+0x3C8`) and joins ([`team_add_member`]). `walks` carries
/// the walk of the house's objects to the team's later short entries in
/// the same update.
/// The target note and the join's notes (an old team's idle entry and
/// [`CallFollowUp::TeamJoin`](crate::sim::world::CallFollowUp)) wait for
/// the caller, which applies them right after the call: the next short
/// entry's search reads slot counts, `Can_Add` and membership again.
pub(super) fn team_recruit(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entity_store: &mut EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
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
    teams: &mut TeamScriptVm,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    triggers: &mut TriggerRuntime,
    team_id: u64,
    slot: usize,
    walks: &mut RecruitWalks,
    mut prep: Option<&mut super::parallel_team::TeamPassPrep>,
    rules: &RuleSet,
) -> Option<u64> {
    let vm = &*teams;
    let team = vm.teams.get(&team_id)?;
    let waypoint = team
        .team_type_id
        .and_then(|id| vm.definitions.team_type_ini(id))
        .map_or(-1, |metadata| metadata.waypoint());
    // Recruit6EAAAD first queries the retained zone. A nonempty packed
    // waypoint then overrides it with literal XY/Z0 (6EAAFE..6EAB20),
    // without Map lookup or terrain height; Empty keeps the zone.
    let mut origin = team.zone.map_or([0, 0], |zone| {
        team_target_xy(
            &*entity_store,
            voxel_anims,
            terrain_objects,
            map.resolved_terrain.as_ref(),
            zone,
        )
    });
    if let Some(cell) = (waypoint >= 0)
        .then(|| session.waypoint_cell(waypoint))
        .flatten()
        && cell != (0, 0)
    {
        let center = crate::sim::cell_kernel::cell_center(cell.into(), 0);
        origin = [center.x, center.y];
    }
    let entries = vm.task_force_entries(team);
    let &entry = entries.get(slot)?;
    if !entry_short(entry.count, team.slot_counts[slot]) {
        return None;
    }
    let group = vm.team_group(team);
    let recruiter = team
        .team_type_id
        .and_then(|id| vm.definitions.team_type_ini(id))
        .is_some_and(|metadata| metadata.recruiter());
    let class = EntityCategory::from(entry.member_type.category);
    if class == EntityCategory::Structure {
        return None;
    }
    // VERA walks only the team's house's objects of the class, in the
    // same order. Another house's object can neither win nor move the
    // best key: the unit search's own house test fails it, and for an
    // infantryman or aircraft `Can_Add` refuses it, before any write.
    // Nor can an object of a type the search cannot take: a unit not of
    // the entry's type fails the search's own type test, and `Can_Add`
    // (`0x006EA610`) refuses an infantryman or aircraft of no entry's
    // type, also before any write. VERA reads such an object's type and
    // nothing more.
    //
    // A later short entry of the class in the same update weighs only
    // the objects of a TaskForce type this walk found (`walks`), each
    // read afresh, while the store lists the same objects for the house.
    // Only `convert_techno_type` and `store_techno_type` write an object's
    // type, and nothing a recruit reaches (`Add_Member`, the old team's
    // `Remove_Member` and its idle mode) calls them, so no other object
    // can have become one of a TaskForce type in between.
    let entities = &*entity_store;
    let owned = entities.owned_ids(team.owner, class);
    let of_task_force_type = |member_type: TeamMemberTypeIdentity| {
        entries.iter().any(|entry| entry.member_type == member_type)
    };
    let weigh = |id: u64, entity: &GameEntity| {
        let member_type = member_type_identity(entity);
        let weighed = if class == EntityCategory::Unit {
            member_type == entry.member_type
        } else {
            of_task_force_type(member_type)
        };
        weighed.then(|| RecruitCandidate {
            id,
            xy: position_world_xy(&entity.position),
            // gamemd.exe Recruit6EAA90 reads Techno+214, including
            // authored campaign groups (6EAC7A for Infantry).
            group: entity.object_group(),
            // The unit search's own house and type test: every object
            // weighed is the team's house's, and a unit of the entry's
            // type.
            matches: true,
        })
    };
    let can_add = |id| {
        team_can_add(
            object_placement_scope.depth(),
            &*entity_store,
            interner,
            &*teams,
            team_id,
            id,
            false,
            rules,
        )
        .is_some()
    };
    let winner = if let Some(preindexed) = prep.as_deref_mut().and_then(|prep| {
        prep.recruit_candidates(
            team.owner,
            class,
            entries,
            entry.member_type,
            entities,
            occupancy,
            raw_occupation,
        )
    }) {
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || preindexed
                    .iter()
                    .copied()
                    .eq(owned.iter().filter_map(|&id| weigh(id, entities.get(id)?))),
            "parallel recruit index disagrees with live owned_ids walk"
        );
        recruit_pick(
            preindexed,
            origin,
            group,
            recruiter,
            can_add,
            rules.ares(),
            session.map_exceeds_original_size(),
        )
    } else if let Some(typed) = walks.typed(class, owned) {
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || typed.iter().copied().eq(entities
                    .values()
                    .filter(|entity| {
                        entity.owner() == team.owner
                            && entity.category() == class
                            && of_task_force_type(member_type_identity(entity))
                    })
                    .map(GameEntity::stable_id)),
            "a recruit walk outlived a change of its objects' types"
        );
        recruit_pick(
            typed.iter().filter_map(|&id| weigh(id, entities.get(id)?)),
            origin,
            group,
            recruiter,
            can_add,
            rules.ares(),
            session.map_exceeds_original_size(),
        )
    } else {
        // Kept only when a later entry of the class may search again.
        let later = entries[slot + 1..]
            .iter()
            .any(|later| EntityCategory::from(later.member_type.category) == class);
        let mut typed = Vec::new();
        let winner = recruit_pick(
            owned.iter().filter_map(|&id| {
                let entity = entities.get(id)?;
                if later && of_task_force_type(member_type_identity(entity)) {
                    typed.push(id);
                }
                weigh(id, entity)
            }),
            origin,
            group,
            recruiter,
            can_add,
            rules.ares(),
            session.map_exceeds_original_size(),
        );
        if later {
            walks.keep(class, owned, typed);
        }
        winner
    };
    let winner = winner?;
    team_member_clear_target(
        &*entity_store,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        winner,
        rules,
    );
    let added = team_add_member(
        playfield_bounds,
        occupancy,
        raw_occupation,
        &mut *entity_store,
        slave_managers,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        fog,
        alliances,
        &mut *teams,
        houses,
        map,
        ares_firestorm,
        &mut *triggers,
        team_id,
        winner,
        false,
        rules,
    );
    added.then_some(winner)
}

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
pub(crate) fn destroy_team(
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    team_id: u64,
    rules: &RuleSet,
) {
    let feedback_rules = AiTriggerFeedbackRules::new(&rules.general);
    teams.record_trigger_outcome(team_id, &feedback_rules);
    team_remove_all_members(
        &mut substrate.entities,
        &mut substrate.call_follow_ups,
        session,
        object_placement_scope,
        teams,
        houses,
        triggers,
        team_id,
    );
    Simulation::clear_team_trigger_tag(&mut *substrate, &mut *triggers, team_id);
    teams.teams.remove(&team_id);
    teams.forget_team_to_rejoin(team_id);
}

/// TeamTypeClass::DestroyAll6F0A70, called by TAction5 at6DEB9A.
/// The original walks the live array forward and revisits the index
/// after deletion. Member release and AI feedback stay with destroy_team.
/// This caller adds no RNG draws, timer writes or object-detach calls.
pub(crate) fn destroy_teams_of_type(
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    team_type: crate::sim::intern::InternedId,
    rules: &RuleSet,
) {
    let mut index = 0;
    loop {
        let Some((id, type_id)) = teams
            .teams_in_order()
            .nth(index)
            .map(|team| (team.id, team.team_type_id()))
        else {
            break;
        };
        if type_id == Some(team_type) {
            destroy_team(
                substrate,
                session,
                object_placement_scope,
                teams,
                houses,
                triggers,
                id,
                rules,
            );
        } else {
            index += 1;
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
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    teams: &mut TeamScriptVm,
    houses: &Houses,
    triggers: &mut TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    priority: i32,
    duration: i32,
) {
    let current_frame = session.binary_frame() as i32;
    let vm = &*teams;
    let suspended: Vec<u64> = vm
        .teams
        .values()
        .filter(|team| {
            team.owner == owner
                && team
                    .team_type_id
                    .and_then(|id| vm.definitions.team_type(id))
                    .is_some_and(|definition| definition.priority < priority)
        })
        .map(|team| team.id)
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
        if let Some(team) = teams.teams.get_mut(&team_id) {
            team.just_altered = true;
            team.altered = true;
            team.suspend_timer = crate::sim::timer::CdTimer::started(current_frame, duration);
            team.suspended = true;
        }
    }
}

impl Simulation {
    /// The applier's call of [`team_add_member`]
    /// ([`CallFollowUp::TeamAdd`](crate::sim::world::CallFollowUp::TeamAdd)),
    /// out of line: its owners would widen the applier's frame, which the
    /// 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn team_add_member(
        &mut self,
        team_id: u64,
        entity_id: u64,
        constrained: bool,
        rules: &RuleSet,
    ) -> bool {
        team_add_member(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities, &mut self.substrate.slave_managers,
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
            self.team_script_vm.vm_mut(),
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

    /// The applier's call of [`team_join_member`]
    /// ([`CallFollowUp::TeamJoin`](crate::sim::world::CallFollowUp::TeamJoin)),
    /// out of line, as [`Self::team_add_member`].
    #[inline(never)]
    pub(crate) fn team_join_member(
        &mut self,
        team_id: u64,
        entity_id: u64,
        constrained: bool,
        slot: usize,
        rules: &RuleSet,
    ) -> bool {
        team_join_member(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities, &mut self.substrate.slave_managers,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &self.fog,
            &self.house_alliances,
            self.team_script_vm.vm_mut(),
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

    /// The applier's call of [`destroy_team`]
    /// ([`CallFollowUp::DestroyTeam`](crate::sim::world::CallFollowUp::DestroyTeam)),
    /// out of line: its owners would widen the applier's frame, which the
    /// 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn destroy_team(&mut self, team_id: u64, rules: &RuleSet) {
        destroy_team(
            &mut self.substrate,
            &self.session,
            &self.object_placement_scope,
            self.team_script_vm.vm_mut(),
            &self.houses,
            &mut self.trigger_runtime,
            team_id,
            rules,
        );
    }

    /// TAction 5's call of [`destroy_teams_of_type`] (`0x006DEB9A`), out of
    /// line: its owners would widen the trigger executor's frame, which the
    /// 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn destroy_teams_of_type(
        &mut self,
        team_type: crate::sim::intern::InternedId,
        rules: &RuleSet,
    ) {
        destroy_teams_of_type(
            &mut self.substrate,
            &self.session,
            &self.object_placement_scope,
            self.team_script_vm.vm_mut(),
            &self.houses,
            &mut self.trigger_runtime,
            team_type,
            rules,
        );
    }
}
