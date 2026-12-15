// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Narrow-component parallel ECS preparation for `team_ai_pass`.
//!
//! Splits per-frame team AI read-only work into two parallel batches before the
//! serial team order loop:
//! 1. **Parallel `team_calc_center` precompute**: for every active, non-altered,
//!    non-suspended team due to run this frame, computes `(zone, closest_member)`
//!    across worker threads inside `SharedCellDummy::detached_stamps`, deferring
//!    any team whose lookup stamped the fallback Dummy.
//! 2. **Parallel per-`(owner, class)` recruit candidate index**: for every house
//!    and entity category that has at least one recruiting team with a short
//!    TaskForce slot this frame, scans `entities.owned_ids(owner, class)` ONCE
//!    in parallel and groups `RecruitCandidate` records by `TeamMemberTypeIdentity`
//!    in ascending `stable_id` order. Subsequent `team_recruit` calls walk only
//!    the matching type slice in L1-friendly contiguous memory without scanning
//!    every unit of the house repeatedly.
//!
//! Both caches carry O(1) monotonic invalidation watermarks (`entities.len()`,
//! `entities.owner_changes()`, `occupancy.generation()`, `raw_occupation.writes()`),
//! plus a tiny `group_overrides` table updated whenever `team_recruit` recruits
//! a member and assigns its `object_group`.
//!
//! Each worker owns a range of team slots, including the centers due in
//! that range; the due patrol leaders' target searches then run as their
//! own work list. The results stay in pass order.
//! An ongoing patrol can consume only its center update while every
//! member still holds its orders. When its scan is due on that update and
//! its focus is the waypoint itself, it consumes the scan as well: a scan
//! that finds nothing leaves the team and every order as they were.
//!
//! ## Dependency rules
//! - Part of `sim/team_script_vm/`; takes only narrow component/map borrows and
//!   never names `Simulation`.
//! - Every parallel cell query runs inside `SharedCellDummy::detached_stamps`.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::{ExtModules, module_claims};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::movement::ground_pose::position_world_xy;
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::membership::{RecruitCandidate, entry_short};
use crate::sim::team_script_vm::team_ai::{
    can_wait_definition_writes, compute_team_center_readonly, team_own_turn, team_recruits,
    team_update_can_wait,
};
use crate::sim::team_script_vm::{
    TeamMemberTypeIdentity, TeamScriptVm, TeamTarget, TeamTaskForceEntry, member_type_identity,
};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::DebugTools;
use crate::sim::world::FirestormHouses;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::techno_ai::{PatrolReads, PatrolScans};
use crate::util::lookup_hash::LookupMap;

mod pages;
use pages::Orders;

/// Read-only narrow-component view consumed by [`prepare_live_teams`].
pub(crate) struct TeamPrepView<'a> {
    pub(super) playfield_bounds: Option<PlayfieldBounds>,
    pub(super) object_placement_scope_depth: u32,
    pub(super) occupancy: &'a OccupancyGrid,
    pub(super) raw_occupation: &'a RawCellOccupationGrid,
    pub(super) entities: &'a EntityStore,
    pub(super) slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    pub(super) voxel_anims: &'a VoxelAnimStore,
    pub(super) interner: &'a StringInterner,
    pub(super) type_tech_levels: &'a TypeTechLevels,
    pub(super) terrain_objects: &'a TerrainObjectStore,
    pub(super) session: &'a ScenarioSession,
    pub(super) debug_tools: &'a DebugTools,
    pub(super) fog: &'a FogState,
    pub(super) alliances: &'a HouseAlliances,
    pub(super) teams: &'a TeamScriptVm,
    pub(super) houses: &'a Houses,
    pub(super) ext_modules: &'a ExtModules,
    pub(super) scans_batched: bool,
    pub(super) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) overlays: Option<&'a OverlayGrid>,
    pub(super) ares_firestorm: &'a FirestormHouses,
    pub(super) rules: &'a RuleSet,
    pub(super) dummy: &'a SharedCellDummy,
}

type RecruitBucket = LookupMap<TeamMemberTypeIdentity, Vec<RecruitCandidate>>;

/// A center and, for an ongoing patrol, the proof that no member
/// needs an order. The proof expires on a team or member write.
#[derive(Clone, Copy, Debug)]
pub(super) struct CenterPlan {
    pub(super) zone: Option<TeamTarget>,
    pub(super) closest: Option<u64>,
    pub(super) patrol_continues: bool,
    /// The leader whose due patrol scan a continuing patrol still runs
    /// after its center: only a threat it finds gives the members new
    /// orders. `None` when no scan is due.
    pub(super) patrol_scan: Option<u64>,
}

/// Precomputed per-pass team centers and per-`(owner, class)` recruit index.
#[derive(Default)]
pub(crate) struct TeamPassPrep {
    #[cfg(all(test, tests_sim_teams))]
    pub(super) patrol_leaders: Vec<u64>,
    recruit_buckets: LookupMap<(InternedId, EntityCategory), RecruitBucket>,
    group_overrides: LookupMap<u64, i32>,
    entity_len: usize,
    owner_changes: u64,
    occupancy_gen: u64,
    raw_occ_writes: u64,
    any_recruited: bool,
    valid: bool,
    turns: TeamTurns,
}

/// Whether each team of the pass updates this frame: on its own turn
/// ([`team_own_turn`]), or when its update cannot wait
/// ([`team_update_can_wait`]), as it stood when the pass began. Neither the
/// frame nor a house's human control changes within the pass, so an answer
/// holds while the team's write stamp ([`super::TeamArray::write_stamp`]) and
/// the definitions it reads ([`can_wait_definition_writes`]) are as they were.
#[derive(Default)]
struct TeamTurns {
    orders: Orders,
    definition_writes: (u64, u64),
}

struct TeamOrder {
    id: u64,
    stamp: u64,
    runs: bool,
    recruits: bool,
    patrol_leader: Option<u64>,
    center: Option<CenterPlan>,
}

impl TeamPassPrep {
    /// A team that was waiting when planned needs a visit only after a
    /// write to it or to the definitions used to make that decision.
    pub(super) fn next(&self, from: usize, teams: &TeamScriptVm) -> Option<usize> {
        let check_all = crate::sim::live_read_check_enabled()
            || self.turns.definition_writes != can_wait_definition_writes(teams);
        self.turns.orders.next(from, |page| {
            if check_all { u32::MAX } else { teams.teams.woken_turns(page) }
        })
    }

    #[cfg(all(test, tests_sim_teams))]
    /// This frozen slot range survives removals and array compaction.
    pub(super) fn turn_count(&self) -> usize {
        self.turns.orders.len()
    }

    pub(super) fn team_at(&self, at: usize) -> Option<u64> {
        self.turns.orders.ticket(at).map(|ticket| ticket.id)
    }

    /// Whether the team at `at` in the pass updates this frame, as it
    /// answered at the pass's start, if it is still as it was then.
    pub(super) fn turn(&self, at: usize, teams: &TeamScriptVm) -> Option<bool> {
        let turns = &self.turns;
        let order = turns.orders.ticket(at)?;
        let unchanged = teams.teams.write_stamp(&order.id) == Some(order.stamp)
            && can_wait_definition_writes(teams) == turns.definition_writes;
        unchanged.then(|| turns.orders.runs(at))
    }

    #[inline]
    fn world_unchanged(
        &self,
        entities: &EntityStore,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
    ) -> bool {
        self.valid
            && entities.len() == self.entity_len
            && entities.owner_changes() == self.owner_changes
            && occupancy.generation() == self.occupancy_gen
            && raw_occupation.writes() == self.raw_occ_writes
    }

    /// A formed patrol with stable orders needs only its center commit.
    /// A member write, a changed script or a world edit sends the team back
    /// through the ordinary update, where the center alone may still hold.
    pub(super) fn continuing_patrol(
        &self,
        at: usize,
        id: u64,
        teams: &TeamScriptVm,
        entities: &EntityStore,
        occupancy: &OccupancyGrid,
        raw: &RawCellOccupationGrid,
    ) -> Option<CenterPlan> {
        let order = self.turns.orders.ticket(at)?;
        let plan = self.turns.orders.center(at)?;
        if !plan.patrol_continues
            || order.id != id
            || !self.world_unchanged(entities, occupancy, raw)
            || self.turns.definition_writes != can_wait_definition_writes(teams)
        {
            return None;
        }
        let (team, stamp) = teams.teams.stamped(id)?;
        (stamp == order.stamp
            && team
                .members()
                .all(|member| entities.unchanged_in_pass(member)))
        .then_some(plan)
    }

    /// Consume a precomputed `(zone, closest_member)` for `team_id` if no
    /// world/cell/ownership/membership mutation has invalidated it and the
    /// team's own write stamp still matches the pass start.
    pub(super) fn take_precomputed_center(
        &mut self,
        at: usize,
        team_id: u64,
        is_action_10: bool,
        teams: &TeamScriptVm,
        entities: &EntityStore,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
    ) -> Option<CenterPlan> {
        if !self.world_unchanged(entities, occupancy, raw_occupation) {
            self.valid = false;
            return None;
        }
        if is_action_10 && self.any_recruited {
            return None;
        }
        let order = self.turns.orders.ticket(at)?;
        if order.id != team_id {
            return None;
        }
        let mut plan = self.turns.orders.take_center(at)?;
        if teams.teams.write_stamp(&team_id) != Some(order.stamp) {
            return None;
        }
        if plan.patrol_continues {
            plan.patrol_continues = self.turns.definition_writes
                == can_wait_definition_writes(teams)
                && teams
                    .teams
                    .get(&team_id)?
                    .members()
                    .all(|id| entities.unchanged_in_pass(id));
        }
        if !plan.patrol_continues {
            plan.patrol_scan = None;
        }
        Some(plan)
    }

    /// Record that `team_recruit` added a member and assigned its object group.
    pub(super) fn note_recruited(&mut self, entity_id: u64, group: i32) {
        self.any_recruited = true;
        self.group_overrides.insert(entity_id, group);
    }

    /// Drop all precomputed centers and recruit buckets after any team action,
    /// destruction, retreat, or trigger that may have mutated world/entity/team
    /// fields outside the monotonic watermarks.
    #[inline]
    pub(super) fn invalidate(&mut self) {
        self.valid = false;
    }

    /// Return the pre-indexed matching `RecruitCandidate` list for one short
    /// TaskForce slot in exact ascending `owned_ids` order, or `None` if the
    /// bucket was not prebuilt or world state changed since pass start.
    pub(super) fn recruit_candidates(
        &mut self,
        owner: InternedId,
        class: EntityCategory,
        entries: &[TeamTaskForceEntry],
        slot_type: TeamMemberTypeIdentity,
        entities: &EntityStore,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
    ) -> Option<Vec<RecruitCandidate>> {
        if !self.world_unchanged(entities, occupancy, raw_occupation) {
            self.valid = false;
            return None;
        }
        let bucket = self.recruit_buckets.get(&(owner, class))?;
        let mut out = if class == EntityCategory::Unit {
            bucket.get(&slot_type).cloned().unwrap_or_default()
        } else {
            // Infantry and Aircraft weigh every candidate matching ANY entry
            // type of this TaskForce in ascending `owned_ids` (`stable_id`) order.
            let mut distinct: Vec<TeamMemberTypeIdentity> = Vec::new();
            for entry in entries {
                if EntityCategory::from(entry.member_type.category) == class
                    && !distinct.contains(&entry.member_type)
                {
                    distinct.push(entry.member_type);
                }
            }
            if distinct.len() == 1 {
                bucket.get(&distinct[0]).cloned().unwrap_or_default()
            } else {
                let mut merged = Vec::new();
                for member_type in distinct {
                    if let Some(list) = bucket.get(&member_type) {
                        merged.extend_from_slice(list);
                    }
                }
                merged.sort_unstable_by_key(|candidate| candidate.id);
                // A candidate considered as two of the TaskForce's types is
                // indexed under both; the live walk yields it once.
                merged.dedup_by_key(|candidate| candidate.id);
                merged
            }
        };
        if !self.group_overrides.is_empty() {
            for candidate in &mut out {
                if let Some(&group) = self.group_overrides.get(&candidate.id) {
                    candidate.group = group;
                }
            }
        }
        Some(out)
    }
}

/// Scan the live slots on workers. A team never needs to be looked up by
/// ID just to bind its own turn, and holes require no scheduling record.
pub(super) fn prepare_live_teams(
    view: &TeamPrepView<'_>,
    reads: Option<&PatrolReads<'_>>,
) -> (TeamPassPrep, PatrolScans) {
    let teams = &view.teams.teams;
    prepare_range(view, teams.slot_count(), |at| teams.stamped_at(at), reads)
}

#[cfg(all(test, tests_sim_teams))]
pub(super) fn prepare_team_pass(view: &TeamPrepView<'_>, ids: &[u64]) -> TeamPassPrep {
    prepare_range(
        view,
        ids.len(),
        |at| {
            let id = ids[at];
            let (team, stamp) = view.teams.teams.stamped(id)?;
            Some((id, team, stamp))
        },
        None,
    )
    .0
}

fn prepare_range<'a>(
    view: &TeamPrepView<'_>,
    count: usize,
    lookup: impl Fn(usize) -> Option<(u64, &'a super::TeamScriptState, u64)> + Sync,
    reads: Option<&PatrolReads<'_>>,
) -> (TeamPassPrep, PatrolScans) {
    let binary_frame = view.session.binary_frame();
    let current_frame = binary_frame as i32;
    let patrol_period = view.rules.general.patrol_scan_frames();
    let planned = Orders::compute(count, reads, |at| {
        let (team_id, team, stamp) = lookup(at)?;
        let runs = team_own_turn(view.scans_batched, binary_frame, team_id)
            || !team_update_can_wait(view.session, view.teams, view.houses, team);
        let mut order = TeamOrder {
            id: team_id,
            stamp,
            runs,
            recruits: false,
            patrol_leader: if view.scans_batched
                && super::team_ai::patrol_leader_due(
                    team,
                    view.teams,
                    true,
                    binary_frame,
                    patrol_period,
                    team_id,
                ) {
                super::actions::team_leader(
                    view.object_placement_scope_depth,
                    view.entities,
                    view.interner,
                    view.teams,
                    team_id,
                    view.rules,
                )
            } else {
                None
            },
            center: None,
        };
        if !runs
            || module_claims(
                view.houses,
                view.ext_modules,
                team.owner,
                vera20k_wasm_ext_abi::DOMAIN_FORCES,
            )
            || team.waits_out_suspension(current_frame)
        {
            return Some(order);
        }
        order.recruits = team_recruits(view.session, view.teams, view.houses, team);
        if !team.altered
            && !team.suspended
            && !(team.formed && team.under_strength)
            && !(!team.formed && (team.full_strength || team.forced_active))
            && (team.reforming
                || team.formed
                || team.zone.is_none()
                || team.closest_member.is_none())
        {
            let leader = order.patrol_leader;
            let (result, stamped) = view.dummy.detached_stamps(|| {
                let (zone, closest) = compute_team_center_readonly(
                    view.playfield_bounds,
                    view.object_placement_scope_depth,
                    view.occupancy,
                    view.raw_occupation,
                    view.entities,
                    view.slave_managers,
                    view.voxel_anims,
                    view.interner,
                    view.type_tech_levels,
                    view.terrain_objects,
                    view.session,
                    view.debug_tools,
                    view.fog,
                    view.alliances,
                    view.teams,
                    view.houses,
                    view.resolved_terrain,
                    view.overlays,
                    view.ares_firestorm,
                    team_id,
                    view.rules,
                );
                let patrol_continues = view.scans_batched
                    && patrol_orders_hold(view, team_id, patrol_period, leader);
                CenterPlan {
                    zone,
                    closest,
                    patrol_continues,
                    patrol_scan: leader.filter(|_| patrol_continues),
                }
            });
            order.center = (!stamped).then_some(result);
        }
        Some(order)
    });
    let mut recruit_key_list: Vec<(InternedId, EntityCategory)> = Vec::new();
    for id in planned.recruits {
        if let Some(team) = view.teams.teams.get(&id) {
            let entries = view.teams.task_force_entries(team);
            for (slot, entry) in entries.iter().enumerate() {
                if entry_short(entry.count, team.slot_counts[slot]) {
                    let class = EntityCategory::from(entry.member_type.category);
                    if class != EntityCategory::Structure
                        && !recruit_key_list.contains(&(team.owner, class))
                    {
                        recruit_key_list.push((team.owner, class));
                    }
                }
            }
        }
    }

    let recruit_results = if recruit_key_list.is_empty() {
        Vec::new()
    } else {
        crate::sim::parallel::filter_map_indices(recruit_key_list.len(), |idx| {
            let (owner, class) = recruit_key_list[idx];
            let owned = view.entities.owned_ids(owner, class);
            let mut by_type: RecruitBucket = LookupMap::default();
            for &id in owned {
                let Some(entity) = view.entities.get(id) else {
                    continue;
                };
                let key = member_type_identity(entity);
                let candidate = RecruitCandidate {
                    id,
                    xy: position_world_xy(&entity.position),
                    group: entity.object_group(),
                    matches: true,
                };
                by_type.entry(key).or_default().push(candidate);
                // Phobos `TeamMember.ConsideredAs=`: the same object is
                // indexed under every TaskForce type it may satisfy. Its own
                // type stays first, so a lookup by the exact type still finds
                // it once.
                for considered in view.teams.definitions().considered_as(key) {
                    by_type.entry(*considered).or_default().push(candidate);
                }
            }
            Some(((owner, class), by_type))
        })
    };

    let mut recruit_buckets = LookupMap::default();
    recruit_buckets.reserve(recruit_results.len());
    for (key, bucket) in recruit_results {
        recruit_buckets.insert(key, bucket);
    }

    let prepared = TeamPassPrep {
        #[cfg(all(test, tests_sim_teams))]
        patrol_leaders: planned.leaders,
        recruit_buckets,
        group_overrides: LookupMap::default(),
        entity_len: view.entities.len(),
        owner_changes: view.entities.owner_changes(),
        occupancy_gen: view.occupancy.generation(),
        raw_occ_writes: view.raw_occupation.writes(),
        any_recruited: false,
        valid: true,
        turns: TeamTurns {
            orders: planned.orders,
            definition_writes: can_wait_definition_writes(view.teams),
        },
    };
    (prepared, planned.scans)
}

/// A formed ground patrol may already be carrying out every order.
/// The center is still updated on its normal turn. A regroup, target
/// change, new waypoint or member in need of an order still takes the
/// full script at its turn.
///
/// A due scan holds only with its `leader` planned and a focus on the
/// waypoint itself. Its commit runs the scan alone: one that finds nothing
/// leaves that focus, so the members' move orders stand, and a threat
/// gives the orders again then (`team_ai::continue_patrol`). An engaged
/// patrol takes its due scan in the full script.
fn patrol_orders_hold(
    view: &TeamPrepView<'_>,
    id: u64,
    period: i32,
    leader: Option<u64>,
) -> bool {
    use super::actions::{canonical_team_cell, patrol_scan_due};
    use super::team_ai::{member_is_live_joined, team_member_distance};
    use crate::rules::mission_data::MissionType;
    use crate::sim::components::NavTargetRef;

    let Some(team) = view.teams.teams.get(&id) else {
        return false;
    };
    let Some(focus) = team.focus else {
        return false;
    };
    let scan_due = match patrol_scan_due(period, true, view.session.binary_frame(), id) {
        Some(false) => false,
        Some(true) if leader.is_some() => true,
        _ => return false,
    };
    if team.members.is_empty()
        || team.suspended
        || team.under_strength
        || !team_update_can_wait(view.session, view.teams, view.houses, team)
    {
        return false;
    }
    let Some(action) =
        super::script_action_at(view.teams.definitions.script(team.script_id), team.cursor)
    else {
        return false;
    };
    if action.action_id != 16 {
        return false;
    }
    let Some(terrain) = view.resolved_terrain else {
        return false;
    };
    let Some((wx, wy)) = view.session.waypoint_cell(action.argument) else {
        return false;
    };
    // Invalid cell references can write the shared off-map cell.
    if terrain.native_fixed_cell_index(wx, wy).is_none() {
        return false;
    }
    let TeamTarget::Cell { x, y } = focus else {
        // An engaged patrol keeps any existing attack order. The leader's
        // periodic legality check, a fresh target and a join all still run
        // in order, as does any aircraft or transport-specific work.
        if scan_due
            || (!view.rules.ra2()
                && super::actions::team_attack_check_due(true, view.session.binary_frame(), id))
        {
            return false;
        }
        return team.members.iter().all(|member| {
            let Some((actor, core, mission)) = view.entities.get_with_core_and_mission(member.id)
            else {
                return false;
            };
            matches!(
                actor.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            ) && member_is_live_joined(actor, core.status(), core.health(), member.initiated, false)
                && !actor.is_warping_in()
                && core.attack_target().target().is_some()
                && mission.effective().known() == Some(MissionType::Attack)
        });
    };
    if terrain.native_fixed_cell_index(x, y).is_none() {
        return false;
    }
    // The scan compares the focus with the waypoint as retained pointers
    // and makes any other focus the mission target again, which orders
    // the members anew.
    if scan_due
        && !NavTargetRef::from(focus.target_kind()).same_pointer(
            canonical_team_cell(Some(terrain), (wx, wy))
                .target_kind()
                .into(),
            Some(terrain),
        )
    {
        return false;
    }
    // A member fighting under Aggressive= can ignore a distant move
    // order. It may still count as finished, so at least one other
    // member must be certain to keep this action open.
    let aggressive = team
        .team_type_id
        .and_then(|id| view.teams.definitions.team_type(id))
        .is_some_and(|definition| definition.aggressive);
    let mut unfinished = false;
    for m in &team.members {
        let Some((actor, core, mission)) = view.entities.get_with_core_and_mission(m.id) else {
            return false;
        };
        if !matches!(
            actor.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        ) || !member_is_live_joined(actor, core.status(), core.health(), m.initiated, false)
            || actor.is_warping_in()
        {
            return false;
        }
        let current = mission.effective().known();
        if current == Some(MissionType::Unload)
            || mission.queued().known() == Some(MissionType::Unload)
        {
            unfinished = true;
            continue;
        }
        let xy = position_world_xy(&actor.position);
        if xy[0] < 0
            || xy[1] < 0
            || terrain
                .native_fixed_cell_index((xy[0] / 256) as i16, (xy[1] / 256) as i16)
                .is_none()
        {
            return false;
        }
        let fighting = core.attack_target().target().is_some();
        let keeps_target = aggressive && fighting && !actor.tesla_charger_active();
        let nav = actor.navigation.nav_com();
        if keeps_target && (current != Some(MissionType::Move) || nav.is_none()) {
            // No destination lookup close to the focus, no recall when far.
            continue;
        }
        let Some(NavTargetRef::Cell { rx, ry }) = nav else {
            return false;
        };
        if current != Some(MissionType::Move)
            || terrain
                .native_fixed_cell_index(rx as i16, ry as i16)
                .is_none()
        {
            return false;
        }
        if keeps_target {
            // A close Move can check the distance but cannot go idle.
            continue;
        }
        if fighting
            || view
                .interner
                .object_type(actor.type_ref(), view.rules)
                .is_none_or(|object| object.balloon_hover)
            || (crate::sim::movement::motion_query::is_moving(actor) != Some(true)
                && team_member_distance(
                    view.entities,
                    view.voxel_anims,
                    view.terrain_objects,
                    Some(terrain),
                    actor,
                    Some(TeamTarget::Cell {
                        x: rx as i16,
                        y: ry as i16,
                    }),
                ) <= view.rules.general.close_enough)
        {
            return false;
        }
        unfinished = true;
    }
    unfinished
}

#[cfg(all(test, tests_sim_teams))]
mod tests {
    use super::*;
    use crate::rules::object_type::ObjectCategory;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::team_script_vm::passes::SimTeamActions;
    use crate::sim::team_script_vm::passes::SimTeamAi;
    use crate::sim::team_script_vm::passes::TeamRosterVm;
    use crate::sim::world::Simulation;

    fn team_rules() -> RuleSet {
        RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n1=HTNK\n\
             [InfantryTypes]\n0=E1\n1=E2\n\
             [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [HTNK]\nStrength=400\nArmor=heavy\nSpeed=5\nROT=5\n\
             SpeedType=Track\nMovementZone=Normal\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [E2]\nStrength=125\nArmor=none\nSpeed=4\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .expect("parse team rules")
    }

    #[test]
    fn recruit_index_groups_types_respects_group_overrides_and_invalidates() {
        let rules = team_rules();
        let mut sim = rival_arena(&rules, 0x91);
        crate::sim::team_script_vm::attach(&mut sim);
        let m1 = sim
            .spawn_object("MTNK", "Americans", 8, 8, 0, &rules)
            .unwrap();
        let _h1 = sim
            .spawn_object("HTNK", "Americans", 9, 9, 0, &rules)
            .unwrap();
        let m2 = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let e1 = sim
            .spawn_object("E1", "Americans", 11, 11, 0, &rules)
            .unwrap();
        let e2 = sim
            .spawn_object("E2", "Americans", 12, 12, 0, &rules)
            .unwrap();
        let owner = sim.interner_mut_for_test().intern("Americans");
        let mtnk_type = TeamMemberTypeIdentity {
            category: ObjectCategory::Vehicle,
            id: sim.interner_mut_for_test().intern("MTNK"),
        };
        let e1_type = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: sim.interner_mut_for_test().intern("E1"),
        };
        let e2_type = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: sim.interner_mut_for_test().intern("E2"),
        };

        // Build recruit buckets directly for (Americans, Unit) and (Americans, Infantry).
        let mut unit_bucket = RecruitBucket::default();
        for &id in sim.entities().owned_ids(owner, EntityCategory::Unit) {
            let e = sim.entities().get(id).unwrap();
            unit_bucket
                .entry(member_type_identity(e))
                .or_default()
                .push(RecruitCandidate {
                    id,
                    xy: position_world_xy(&e.position),
                    group: e.object_group(),
                    matches: true,
                });
        }
        let mut inf_bucket = RecruitBucket::default();
        for &id in sim.entities().owned_ids(owner, EntityCategory::Infantry) {
            let e = sim.entities().get(id).unwrap();
            inf_bucket
                .entry(member_type_identity(e))
                .or_default()
                .push(RecruitCandidate {
                    id,
                    xy: position_world_xy(&e.position),
                    group: e.object_group(),
                    matches: true,
                });
        }
        let mut recruit_buckets = LookupMap::default();
        recruit_buckets.insert((owner, EntityCategory::Unit), unit_bucket);
        recruit_buckets.insert((owner, EntityCategory::Infantry), inf_bucket);
        let mut prep = TeamPassPrep {
            recruit_buckets,
            group_overrides: LookupMap::default(),
            entity_len: sim.entities().len(),
            owner_changes: sim.entities().owner_changes(),
            occupancy_gen: sim.occupancy().generation(),
            raw_occ_writes: sim.raw_cell_occupation().writes(),
            any_recruited: false,
            valid: true,
            ..TeamPassPrep::default()
        };

        let unit_entries = [TeamTaskForceEntry {
            count: 2,
            member_type: mtnk_type,
        }];
        let cands = prep
            .recruit_candidates(
                owner,
                EntityCategory::Unit,
                &unit_entries,
                mtnk_type,
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .expect("unit candidates present");
        let ids: Vec<u64> = cands.iter().map(|c| c.id).collect();
        assert_eq!(ids, vec![m1, m2]);

        // Multi-type Infantry task force merges both types in ascending stable_id order.
        let inf_entries = [
            TeamTaskForceEntry {
                count: 1,
                member_type: e2_type,
            },
            TeamTaskForceEntry {
                count: 1,
                member_type: e1_type,
            },
        ];
        let inf_cands = prep
            .recruit_candidates(
                owner,
                EntityCategory::Infantry,
                &inf_entries,
                e2_type,
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .expect("infantry candidates present");
        let inf_ids: Vec<u64> = inf_cands.iter().map(|c| c.id).collect();
        assert_eq!(inf_ids, vec![e1, e2]);

        // Recruiting m1 updates its group override cleanly.
        prep.note_recruited(m1, 7);
        let cands_after = prep
            .recruit_candidates(
                owner,
                EntityCategory::Unit,
                &unit_entries,
                mtnk_type,
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .unwrap();
        assert_eq!(cands_after[0].group, 7);

        // Changing owner invalidates the cache immediately.
        let russians = sim.interner_mut_for_test().intern("Russians");
        sim.entities_mut_for_test().change_owner(m2, russians);
        assert!(
            prep.recruit_candidates(
                owner,
                EntityCategory::Unit,
                &unit_entries,
                mtnk_type,
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .is_none()
        );
    }

    #[test]
    fn empty_team_pass_prep_is_valid_and_detached() {
        let rules = team_rules();
        let mut sim = rival_arena(&rules, 0x92);
        crate::sim::team_script_vm::attach(&mut sim);
        let dummy = sim.effective_shared_cell_dummy();
        let view = TeamPrepView {
            playfield_bounds: sim.playfield_bounds(),
            object_placement_scope_depth: sim.object_placement_scope_depth(),
            occupancy: sim.occupancy(),
            raw_occupation: sim.raw_cell_occupation(),
            entities: sim.entities(),
            slave_managers: sim.slave_managers(),
            voxel_anims: sim.voxel_anims(),
            interner: sim.interner(),
            type_tech_levels: sim.type_tech_levels(),
            terrain_objects: sim.terrain_objects(),
            session: sim.session(),
            debug_tools: sim.debug_tools(),
            fog: sim.fog(),
            alliances: sim.house_alliances(),
            teams: sim.team_script_vm().vm(),
            houses: sim.houses(),
            ext_modules: sim.ext_modules(),
            scans_batched: sim.target_scans_batched(),
            resolved_terrain: sim.resolved_terrain(),
            overlays: sim.overlay_grid(),
            ares_firestorm: sim.ares_firestorm(),
            rules: &rules,
            dummy: &dummy,
        };
        let mut prep = prepare_team_pass(&view, &[]);
        assert!(prep.world_unchanged(sim.entities(), sim.occupancy(), sim.raw_cell_occupation(),));
        assert!(
            prep.take_precomputed_center(
                0,
                1,
                false,
                sim.team_script_vm().vm(),
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .is_none()
        );
    }

    #[test]
    fn prepare_team_pass_precomputes_live_team_center_and_recruit_bucket() {
        use crate::rules::locomotor_type::MovementZone;
        use crate::sim::team_script_vm::{
            TeamAiDefinitionSource, TeamLimitScope, TeamScriptDefinition, TeamTaskForceDefinition,
            TeamTypeDefinition,
        };

        let rules = team_rules();
        let mut sim = rival_arena(&rules, 0x93);
        crate::sim::team_script_vm::attach(&mut sim);
        let e1_a = sim
            .spawn_object("E1", "Russians", 16, 16, 0, &rules)
            .unwrap();
        let e1_b = sim
            .spawn_object("E1", "Russians", 18, 16, 0, &rules)
            .unwrap();
        sim.resolve_type_handles(&rules);
        let owner = sim.interner_mut_for_test().intern("Russians");
        let script = sim.interner_mut_for_test().intern("S_LIVE");
        let task_force = sim.interner_mut_for_test().intern("TF_LIVE");
        let team_type = sim.interner_mut_for_test().intern("TT_LIVE");
        let e1_type = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: sim.interner_mut_for_test().intern("E1"),
        };
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::FixedAimd,
                actions: Vec::new(),
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_task_force(TeamTaskForceDefinition {
                id: task_force,
                source: TeamAiDefinitionSource::FixedAimd,
                group: -1,
                entries: vec![TeamTaskForceEntry {
                    member_type: e1_type,
                    count: 2,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_team_type(TeamTypeDefinition {
                id: team_type,
                script_id: script,
                task_force_id: task_force,
                priority: 0,
                is_base_defense: false,
                suicide: false,
                aggressive: false,
                combined_movement_zone: MovementZone::Normal,
                base_zone_relation_enforced: true,
                transport_crossing_required: false,
            });
        let team_id = sim
            .team_script_vm_mut()
            .vm_mut()
            .construct_team(team_type, owner, TeamLimitScope::PerHouse, 0, false, None)
            .unwrap();
        // Add e1_a so the team has a real member and center, while remaining short on slot 0 (1/2).
        assert!(sim.team_add_member(team_id, e1_a, false, &rules));
        if let Some(team) = sim.team_script_vm_mut().vm_mut().teams.get_mut(&team_id) {
            team.altered = false;
            team.reforming = true;
        }

        let dummy = sim.effective_shared_cell_dummy();
        let expected_center = compute_team_center_readonly(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            sim.occupancy(),
            sim.raw_cell_occupation(),
            sim.entities(),
            sim.slave_managers(),
            sim.voxel_anims(),
            sim.interner(),
            sim.type_tech_levels(),
            sim.terrain_objects(),
            sim.session(),
            sim.debug_tools(),
            sim.fog(),
            sim.house_alliances(),
            sim.team_script_vm().vm(),
            sim.houses(),
            sim.resolved_terrain(),
            sim.overlay_grid(),
            sim.ares_firestorm(),
            team_id,
            &rules,
        );
        let mut prep = {
            let view = TeamPrepView {
                playfield_bounds: sim.playfield_bounds(),
                object_placement_scope_depth: sim.object_placement_scope_depth(),
                occupancy: sim.occupancy(),
                raw_occupation: sim.raw_cell_occupation(),
                entities: sim.entities(),
                slave_managers: sim.slave_managers(),
                voxel_anims: sim.voxel_anims(),
                interner: sim.interner(),
                type_tech_levels: sim.type_tech_levels(),
                terrain_objects: sim.terrain_objects(),
                session: sim.session(),
                debug_tools: sim.debug_tools(),
                fog: sim.fog(),
                alliances: sim.house_alliances(),
                teams: sim.team_script_vm().vm(),
                houses: sim.houses(),
                ext_modules: sim.ext_modules(),
                scans_batched: sim.target_scans_batched(),
                resolved_terrain: sim.resolved_terrain(),
                overlays: sim.overlay_grid(),
                ares_firestorm: sim.ares_firestorm(),
                rules: &rules,
                dummy: &dummy,
            };
            prepare_team_pass(&view, &[team_id])
        };

        // 1. Prebuilt recruit bucket contains both E1 units in ascending order.
        let entries = [TeamTaskForceEntry {
            member_type: e1_type,
            count: 2,
        }];
        let cands = prep
            .recruit_candidates(
                owner,
                EntityCategory::Infantry,
                &entries,
                e1_type,
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .expect("live team recruit bucket prebuilt");
        assert_eq!(
            cands.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![e1_a, e1_b]
        );

        // 2. Action-10 rejects precomputed center after any recruitment, while
        // non-action-10 consumes the exact precomputed center once.
        prep.note_recruited(e1_b, 3);
        assert!(
            prep.take_precomputed_center(
                0,
                team_id,
                true,
                sim.team_script_vm().vm(),
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .is_none()
        );
        let got_center = prep
            .take_precomputed_center(
                0,
                team_id,
                false,
                sim.team_script_vm().vm(),
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .expect("precomputed center present");
        assert_eq!((got_center.zone, got_center.closest), expected_center);
        assert_eq!(got_center.closest, Some(e1_a));
        assert!(!got_center.patrol_continues);
    }

    #[test]
    fn stealing_recruit_updates_group_override_after_team_join_and_actions_invalidate() {
        use crate::rules::locomotor_type::MovementZone;
        use crate::sim::team_script_vm::{
            TeamAiDefinitionSource, TeamLimitScope, TeamScriptAction, TeamScriptDefinition,
            TeamTaskForceDefinition, TeamTypeDefinition,
        };
        use crate::sim::world::FrameEffects;

        let rules = team_rules();
        let mut sim = rival_arena(&rules, 0x94);
        crate::sim::team_script_vm::attach(&mut sim);
        let e1_a = sim
            .spawn_object("E1", "Russians", 16, 16, 0, &rules)
            .unwrap();
        let e1_b = sim
            .spawn_object("E1", "Russians", 18, 16, 0, &rules)
            .unwrap();
        sim.resolve_type_handles(&rules);
        let owner = sim.interner_mut_for_test().intern("Russians");
        let script_idle = sim.interner_mut_for_test().intern("S_STEAL_IDLE");
        let script_reveal = sim.interner_mut_for_test().intern("S_STEAL_REVEAL");
        let tf_low = sim.interner_mut_for_test().intern("TF_STEAL_LOW");
        let tf_high = sim.interner_mut_for_test().intern("TF_STEAL_HIGH");
        let tt_low = sim.interner_mut_for_test().intern("TT_STEAL_LOW");
        let tt_high = sim.interner_mut_for_test().intern("TT_STEAL_HIGH");
        let e1_type = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: sim.interner_mut_for_test().intern("E1"),
        };
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script_idle,
                source: TeamAiDefinitionSource::FixedAimd,
                actions: vec![TeamScriptAction {
                    action_id: 2,
                    argument: 0,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script_reveal,
                source: TeamAiDefinitionSource::FixedAimd,
                actions: vec![TeamScriptAction {
                    action_id: 36,
                    argument: 0,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_task_force(TeamTaskForceDefinition {
                id: tf_low,
                source: TeamAiDefinitionSource::FixedAimd,
                group: 2,
                entries: vec![TeamTaskForceEntry {
                    member_type: e1_type,
                    count: 1,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_task_force(TeamTaskForceDefinition {
                id: tf_high,
                source: TeamAiDefinitionSource::FixedAimd,
                group: -2,
                entries: vec![TeamTaskForceEntry {
                    member_type: e1_type,
                    count: 2,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_team_type(TeamTypeDefinition {
                id: tt_low,
                script_id: script_reveal,
                task_force_id: tf_low,
                priority: 1,
                is_base_defense: false,
                suicide: false,
                aggressive: false,
                combined_movement_zone: MovementZone::Normal,
                base_zone_relation_enforced: true,
                transport_crossing_required: false,
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_team_type(TeamTypeDefinition {
                id: tt_high,
                script_id: script_idle,
                task_force_id: tf_high,
                priority: 10,
                is_base_defense: false,
                suicide: false,
                aggressive: false,
                combined_movement_zone: MovementZone::Normal,
                base_zone_relation_enforced: true,
                transport_crossing_required: false,
            });
        let low_team = sim
            .team_script_vm_mut()
            .vm_mut()
            .construct_team(tt_low, owner, TeamLimitScope::PerHouse, 0, false, None)
            .unwrap();
        let high_team = sim
            .team_script_vm_mut()
            .vm_mut()
            .construct_team(tt_high, owner, TeamLimitScope::PerHouse, 0, false, None)
            .unwrap();
        // Place e1_a in low_team (group 2); leave e1_b free (group -1), and give
        // high_team recruiter=false / priority 10, with e1_a matching high_team via
        // recruit_short_entries when low_team is lower priority.
        assert!(sim.team_add_member(low_team, e1_a, false, &rules));
        assert_eq!(sim.entities().get(e1_a).unwrap().object_group(), 2);
        // Mark `e1_a` recruitable so higher-priority `high_team` (`group = -2`,
        // accepts any group) steals `e1_a` from `low_team` via `CallFollowUp::TeamJoin`
        // and rewrites its `object_group` from `2` -> `-2`.
        crate::sim::teams::team_member_set_recruitable(sim.entities_mut_for_test(), e1_a, true);

        let dummy = sim.effective_shared_cell_dummy();
        let mut prep = {
            let view = TeamPrepView {
                playfield_bounds: sim.playfield_bounds(),
                object_placement_scope_depth: sim.object_placement_scope_depth(),
                occupancy: sim.occupancy(),
                raw_occupation: sim.raw_cell_occupation(),
                entities: sim.entities(),
                slave_managers: sim.slave_managers(),
                voxel_anims: sim.voxel_anims(),
                interner: sim.interner(),
                type_tech_levels: sim.type_tech_levels(),
                terrain_objects: sim.terrain_objects(),
                session: sim.session(),
                debug_tools: sim.debug_tools(),
                fog: sim.fog(),
                alliances: sim.house_alliances(),
                teams: sim.team_script_vm().vm(),
                houses: sim.houses(),
                ext_modules: sim.ext_modules(),
                scans_batched: sim.target_scans_batched(),
                resolved_terrain: sim.resolved_terrain(),
                overlays: sim.overlay_grid(),
                ares_firestorm: sim.ares_firestorm(),
                rules: &rules,
                dummy: &dummy,
            };
            prepare_team_pass(&view, &[high_team, low_team])
        };

        // High-priority team steals e1_a (closer to origin than e1_b) from low_team
        // via CallFollowUp::TeamJoin on pass 1, then recruits e1_b on pass 2;
        // post-follow-up group override must reflect group -2, NOT stale 2.
        sim.team_recruit_short_entries(high_team, &rules, &mut FrameEffects::default(), &mut prep);
        assert_eq!(sim.entities().get(e1_a).unwrap().object_group(), -2);
        let entries = [TeamTaskForceEntry {
            member_type: e1_type,
            count: 2,
        }];
        let cands = prep
            .recruit_candidates(
                owner,
                EntityCategory::Infantry,
                &entries,
                e1_type,
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .expect("prep still valid after recruit");
        let a_cand = cands.iter().find(|c| c.id == e1_a).expect("e1_a indexed");
        assert_eq!(
            a_cand.group, -2,
            "stolen member group override must be recorded after CallFollowUp::TeamJoin"
        );
        // Second call recruits `e1_b` using the updated prep cache without panicking.
        sim.team_recruit_short_entries(high_team, &rules, &mut FrameEffects::default(), &mut prep);
        assert_eq!(sim.entities().get(e1_b).unwrap().object_group(), -2);

        // Non-allowlisted script action (36 = RevealEntireMap) invalidates prep cleanly.
        if let Some(team) = sim.team_script_vm_mut().vm_mut().teams.get_mut(&low_team) {
            team.formed = true;
            team.cursor = 0;
            team.advance_pending = false;
        }
        assert!(sim.team_step_script(low_team, &rules, None, &mut FrameEffects::default()));
        prep.invalidate();
        assert!(
            prep.recruit_candidates(
                owner,
                EntityCategory::Infantry,
                &entries,
                e1_type,
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            )
            .is_none()
        );
    }

    /// `count` Russian E1s, each the one member of a formed, full team of one
    /// TeamType at the first action of a script of `actions`. With the
    /// script's and the TeamType's names.
    fn formed_teams(
        rules: &RuleSet,
        seed: u64,
        count: u16,
        actions: Vec<crate::sim::team_script_vm::TeamScriptAction>,
    ) -> (Simulation, Vec<u64>, InternedId, InternedId) {
        use crate::rules::locomotor_type::MovementZone;
        use crate::sim::team_script_vm::{
            TeamAiDefinitionSource, TeamLimitScope, TeamScriptDefinition, TeamTaskForceDefinition,
            TeamTypeDefinition,
        };

        let mut sim = rival_arena(rules, seed);
        crate::sim::team_script_vm::attach(&mut sim);
        let members: Vec<u64> = (0..count)
            .map(|index| {
                let (x, y) = (8 + index % 8 * 2, 8 + index / 8 * 2);
                sim.spawn_object("E1", "Russians", x, y, 0, rules).unwrap()
            })
            .collect();
        sim.resolve_type_handles(rules);
        let owner = sim.interner_mut_for_test().intern("Russians");
        let script = sim.interner_mut_for_test().intern("S_FORMED");
        let task_force = sim.interner_mut_for_test().intern("TF_FORMED");
        let team_type = sim.interner_mut_for_test().intern("TT_FORMED");
        let e1_type = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: sim.interner_mut_for_test().intern("E1"),
        };
        sim.team_script_vm_mut()
            .vm_mut()
            .register_script(TeamScriptDefinition {
                id: script,
                source: TeamAiDefinitionSource::FixedAimd,
                actions,
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_task_force(TeamTaskForceDefinition {
                id: task_force,
                source: TeamAiDefinitionSource::FixedAimd,
                group: -1,
                entries: vec![TeamTaskForceEntry {
                    member_type: e1_type,
                    count: 1,
                }],
            });
        sim.team_script_vm_mut()
            .vm_mut()
            .register_team_type(TeamTypeDefinition {
                id: team_type,
                script_id: script,
                task_force_id: task_force,
                priority: 0,
                is_base_defense: false,
                suicide: false,
                aggressive: false,
                combined_movement_zone: MovementZone::Normal,
                base_zone_relation_enforced: true,
                transport_crossing_required: false,
            });
        let teams = members
            .into_iter()
            .map(|member| {
                let team_id = sim
                    .team_script_vm_mut()
                    .vm_mut()
                    .construct_team(team_type, owner, TeamLimitScope::PerHouse, 0, false, None)
                    .unwrap();
                assert!(sim.team_add_member(team_id, member, false, rules));
                let team = sim
                    .team_script_vm_mut()
                    .vm_mut()
                    .teams
                    .get_mut(&team_id)
                    .unwrap();
                team.formed = true;
                team.full_strength = true;
                team.under_strength = false;
                team.altered = false;
                team.advance_pending = false;
                team.cursor = 0;
                team_id
            })
            .collect();
        (sim, teams, script, team_type)
    }

    #[test]
    fn moving_patrol_updates_its_center_but_rechecks_changed_members_and_due_scans() {
        use crate::rules::mission_data::MissionType;
        use crate::sim::components::NavTargetRef;
        use crate::sim::mission::MissionId;
        use crate::sim::team_script_vm::{TeamScriptAction, actions::patrol_scan_due};

        let rules = team_rules();
        let action = TeamScriptAction {
            action_id: 16,
            argument: 2,
        };
        let (mut sim, teams, ..) = formed_teams(&rules, 0x96, 1, vec![action]);
        let id = teams[0];
        let member = {
            let team = sim
                .team_script_vm_mut()
                .vm_mut()
                .teams
                .get_mut(&id)
                .unwrap();
            team.focus = Some(TeamTarget::Cell { x: 24, y: 22 });
            team.reforming = false;
            team.members[0].id
        };
        sim.session_mut_for_test()
            .install_waypoints(&std::collections::HashMap::from([(
                2,
                crate::map::waypoints::Waypoint {
                    index: 2,
                    rx: 24,
                    ry: 22,
                },
            )]));
        sim.batch_target_scans();
        let period = rules.general.patrol_scan_frames();
        let frame = |due| {
            (1..=1000)
                .find(|&frame| {
                    team_own_turn(true, frame, id)
                        && patrol_scan_due(period, true, frame, id) == Some(due)
                })
                .unwrap()
        };
        sim.session_mut_for_test()
            .set_binary_frame_for_test(frame(false));
        sim.entities_mut_for_test()
            .mission_mut_for_test(member)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
        sim.entities_mut_for_test()
            .get_mut(member)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(24, 22)));
        sim.answer_team_patrol_scans(&[], &rules, None);
        let dummy = sim.effective_shared_cell_dummy();
        let prepare = |s: &Simulation| prepare_team_pass(&s.team_prep_view(&rules, &dummy), &teams);
        let take = |mut prep: TeamPassPrep, s: &Simulation| {
            prep.take_precomputed_center(
                0,
                id,
                false,
                s.team_script_vm().vm(),
                s.entities(),
                s.occupancy(),
                s.raw_cell_occupation(),
            )
            .unwrap()
        };
        let ongoing = |prep: &TeamPassPrep, s: &Simulation| {
            prep.continuing_patrol(
                0,
                id,
                s.team_script_vm().vm(),
                s.entities(),
                s.occupancy(),
                s.raw_cell_occupation(),
            )
            .is_some()
        };
        assert!(ongoing(&prepare(&sim), &sim));
        let plan = take(prepare(&sim), &sim);
        assert!(plan.patrol_continues);
        assert_eq!(plan.patrol_scan, None, "no scan is due");
        let before = prepare(&sim);
        sim.entities_mut_for_test()
            .get_mut(member)
            .unwrap()
            .navigation
            .set_nav_com_for_test(None);
        assert!(!ongoing(&before, &sim));
        assert!(!take(before, &sim).patrol_continues);
        assert!(!ongoing(&prepare(&sim), &sim));
        assert!(!take(prepare(&sim), &sim).patrol_continues);
        sim.entities_mut_for_test()
            .get_mut(member)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(24, 22)));
        sim.session_mut_for_test()
            .set_binary_frame_for_test(frame(true));
        sim.answer_team_patrol_scans(&[], &rules, None);
        // A due scan holds with the focus on the waypoint: the plan names
        // the leader whose scan the update still runs.
        assert!(ongoing(&prepare(&sim), &sim));
        let plan = take(prepare(&sim), &sim);
        assert!(plan.patrol_continues);
        assert_eq!(plan.patrol_scan, Some(member));
        // The scan makes any other focus the mission target again, which
        // orders the members anew: the full script runs.
        let focus = |sim: &mut Simulation, focus: TeamTarget| {
            sim.team_script_vm_mut()
                .vm_mut()
                .teams
                .get_mut(&id)
                .unwrap()
                .focus = Some(focus);
        };
        focus(&mut sim, TeamTarget::Cell { x: 23, y: 22 });
        assert!(!ongoing(&prepare(&sim), &sim));
        let plan = take(prepare(&sim), &sim);
        assert!(!plan.patrol_continues);
        assert_eq!(plan.patrol_scan, None);
        focus(&mut sim, TeamTarget::Cell { x: 24, y: 22 });
        assert!(ongoing(&prepare(&sim), &sim));

        let enemy = sim
            .spawn_object("HTNK", "Russians", 23, 22, 0, &rules)
            .unwrap();
        sim.team_script_vm_mut()
            .vm_mut()
            .teams
            .get_mut(&id)
            .unwrap()
            .focus = Some(TeamTarget::Object(enemy));
        sim.entities_mut_for_test()
            .mission_mut_for_test(member)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(member)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(enemy)));
        let attack_frame = |due| {
            (1..=1000)
                .find(|&at| {
                    team_own_turn(true, at, id)
                        && patrol_scan_due(period, true, at, id) == Some(false)
                        && super::super::actions::team_attack_check_due(true, at, id) == due
                })
                .unwrap()
        };
        sim.session_mut_for_test()
            .set_binary_frame_for_test(attack_frame(false));
        sim.answer_team_patrol_scans(&[], &rules, None);
        let decision = prepare(&sim);
        assert!(ongoing(&decision, &sim));
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(member)
            .unwrap()
            .set_for_test(None);
        assert!(!ongoing(&decision, &sim));
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(member)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(enemy)));
        sim.session_mut_for_test()
            .set_binary_frame_for_test(attack_frame(true));
        sim.answer_team_patrol_scans(&[], &rules, None);
        assert_eq!(ongoing(&prepare(&sim), &sim), rules.ra2());
        // An engaged patrol takes its due scan in the full script.
        sim.session_mut_for_test()
            .set_binary_frame_for_test(frame(true));
        sim.answer_team_patrol_scans(&[], &rules, None);
        assert!(!ongoing(&prepare(&sim), &sim));
    }

    /// A patrol whose scan falls due while every member holds its move
    /// order to the waypoint takes its update through the precomputed
    /// center and that scan alone, and ends as the full update leaves it:
    /// after an empty scan the team and its member stand as they were, and
    /// a threat the scan finds still becomes the mission target the members
    /// are sent to attack.
    #[test]
    fn a_continuing_patrol_runs_its_due_scan_as_the_full_update_does() {
        use crate::rules::mission_data::MissionType;
        use crate::sim::components::NavTargetRef;
        use crate::sim::mission::MissionId;
        use crate::sim::team_script_vm::{TeamScriptAction, actions::patrol_scan_due};
        use crate::sim::world::FrameEffects;

        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[InfantryTypes]\n0=E1\n\
             [E1]\nStrength=125\nArmor=none\nSpeed=4\nSight=6\nGuardRange=6\nCost=200\n\
             ThreatPosed=10\nPrimary=GUN\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [Weapons]\n0=GUN\n\
             [GUN]\nDamage=10\nROF=20\nRange=6\nProjectile=SHOT\nSpeed=100\nWarhead=SA\n\
             [Projectiles]\n0=SHOT\n\
             [SHOT]\nInviso=yes\nAG=yes\n\
             [Warheads]\n0=SA\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .expect("parse armed team rules");
        let period = rules.general.patrol_scan_frames();
        let action = TeamScriptAction {
            action_id: 16,
            argument: 2,
        };
        let waypoint = TeamTarget::Cell { x: 24, y: 22 };
        // One E1 patrolling to waypoint 2 and still far from it, on a frame
        // its scan is due; with `threat`, an enemy stands within its range.
        let patrol = |threat: bool| {
            let (mut sim, teams, ..) = formed_teams(&rules, 0x9A, 1, vec![action]);
            sim.session_mut_for_test()
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            let id = teams[0];
            let member = {
                let team = sim
                    .team_script_vm_mut()
                    .vm_mut()
                    .teams
                    .get_mut(&id)
                    .unwrap();
                team.focus = Some(waypoint);
                team.mission_target = Some(waypoint);
                team.reforming = false;
                for member in &mut team.members {
                    member.initiated = true;
                }
                team.members[0].id
            };
            sim.session_mut_for_test()
                .install_waypoints(&std::collections::HashMap::from([(
                    2,
                    crate::map::waypoints::Waypoint {
                        index: 2,
                        rx: 24,
                        ry: 22,
                    },
                )]));
            let enemy = threat.then(|| {
                sim.spawn_object("E1", "Americans", 11, 10, 0, &rules)
                    .unwrap()
            });
            sim.resolve_type_handles(&rules);
            sim.entities_mut_for_test()
                .mission_mut_for_test(member)
                .unwrap()
                .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
            sim.entities_mut_for_test()
                .get_mut(member)
                .unwrap()
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(24, 22)));
            sim.batch_target_scans();
            let frame = (1..=1000)
                .find(|&frame| {
                    team_own_turn(true, frame, id)
                        && patrol_scan_due(period, true, frame, id) == Some(true)
                })
                .unwrap();
            sim.session_mut_for_test().set_binary_frame_for_test(frame);
            (sim, id, member, enemy)
        };
        // The team's update after the pass's precompute, which `full`
        // throws away first, so that the update runs the whole script.
        let update = |sim: &mut Simulation, id: u64, full: bool| {
            let dummy = sim.effective_shared_cell_dummy();
            let mut prep = sim.plan_team_patrols(&rules, None, |world, reads| {
                prepare_live_teams(&world.team_prep_view(&rules, &dummy), reads)
            });
            let at = (0..prep.turn_count())
                .find(|&at| prep.team_at(at) == Some(id))
                .unwrap();
            let plan = prep.continuing_patrol(
                at,
                id,
                sim.team_script_vm().vm(),
                sim.entities(),
                sim.occupancy(),
                sim.raw_cell_occupation(),
            );
            if full {
                prep.invalidate();
            }
            sim.team_ai(
                at,
                id,
                &rules,
                None,
                &mut FrameEffects::default(),
                None,
                period,
                &mut prep,
            );
            plan
        };
        for threat in [false, true] {
            let (mut fast, id, member, enemy) = patrol(threat);
            let (mut full, ..) = patrol(threat);
            let before = fast.team_script_vm().vm().teams[&id].clone();
            let plan = update(&mut fast, id, false).expect("the patrol continues");
            assert_eq!(plan.patrol_scan, Some(member), "threat {threat}");
            update(&mut full, id, true);
            let team = |sim: &Simulation| sim.team_script_vm().vm().teams[&id].clone();
            assert_eq!(team(&fast), team(&full), "threat {threat}");
            assert_eq!(fast.state_hash(), full.state_hash(), "threat {threat}");
            let after = team(&fast);
            match enemy {
                None => {
                    assert_eq!(after.focus, Some(waypoint));
                    assert_eq!(after.mission_target, before.mission_target);
                }
                Some(enemy) => {
                    assert_eq!(after.mission_target, Some(TeamTarget::Object(enemy)));
                }
            }
        }
    }

    #[test]
    fn workers_collect_due_patrol_leaders_in_team_order() {
        use crate::sim::team_script_vm::{TeamScriptAction, team_ai::due_patrol_leaders};

        let rules = team_rules();
        let action = TeamScriptAction {
            action_id: 16,
            argument: 2,
        };
        let (mut sim, teams, ..) = formed_teams(&rules, 0x97, 75, vec![action]);
        sim.batch_target_scans();
        let dummy = sim.effective_shared_cell_dummy();
        let period = rules.general.patrol_scan_frames();
        let mut scanned = 0;
        for frame in 0..=period.unsigned_abs().min(1024) + 4 {
            sim.session_mut_for_test().set_binary_frame_for_test(frame);
            let prep = sim.plan_team_patrols(&rules, None, |world, reads| {
                prepare_live_teams(&world.team_prep_view(&rules, &dummy), reads)
            });
            assert_eq!(
                (0..prep.turn_count()).filter_map(|at| prep.team_at(at)).collect::<Vec<_>>(),
                teams
            );
            let due = due_patrol_leaders(
                0,
                sim.entities(),
                sim.interner(),
                sim.team_script_vm().vm(),
                true,
                frame,
                period,
                &rules,
            );
            scanned += due.len();
            assert_eq!(prep.patrol_leaders, due);
        }
        assert!(scanned >= teams.len());
    }

    #[test]
    fn fighting_member_needs_another_order_to_hold_a_moving_patrol_open() {
        use crate::rules::mission_data::MissionType;
        use crate::sim::components::NavTargetRef;
        use crate::sim::mission::MissionId;
        use crate::sim::team_script_vm::{TeamScriptAction, actions::patrol_scan_due};

        let rules = team_rules();
        let action = TeamScriptAction {
            action_id: 16,
            argument: 2,
        };
        let (mut sim, teams, _, kind) = formed_teams(&rules, 0x98, 1, vec![action]);
        let id = teams[0];
        let moving = sim.team_script_vm().vm().teams.get(&id).unwrap().members[0].id;
        let fighting = sim
            .spawn_object("E1", "Russians", 10, 10, 0, &rules)
            .unwrap();
        let enemy = sim
            .spawn_object("HTNK", "Americans", 12, 12, 0, &rules)
            .unwrap();
        sim.resolve_type_handles(&rules);
        let vm = sim.team_script_vm_mut().vm_mut();
        let mut force = vm.task_force_of(kind).unwrap().clone();
        force.entries[0].count = 2;
        vm.register_task_force(force);
        let mut def = *vm.team_type_definition(kind).unwrap();
        def.aggressive = true;
        vm.register_team_type(def);
        assert!(sim.team_add_member(id, fighting, false, &rules));
        let team = sim
            .team_script_vm_mut()
            .vm_mut()
            .teams
            .get_mut(&id)
            .unwrap();
        team.focus = Some(TeamTarget::Cell { x: 24, y: 22 });
        team.reforming = false;
        team.altered = false;
        team.under_strength = false;
        for member in &mut team.members {
            member.initiated = true;
        }
        sim.session_mut_for_test()
            .install_waypoints(&std::collections::HashMap::from([(
                2,
                crate::map::waypoints::Waypoint {
                    index: 2,
                    rx: 24,
                    ry: 22,
                },
            )]));
        sim.batch_target_scans();
        let period = rules.general.patrol_scan_frames();
        let frame = (1..=1000)
            .find(|&frame| {
                team_own_turn(true, frame, id)
                    && patrol_scan_due(period, true, frame, id) == Some(false)
            })
            .unwrap();
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
        sim.entities_mut_for_test()
            .mission_mut_for_test(moving)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
        sim.entities_mut_for_test()
            .get_mut(moving)
            .unwrap()
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(24, 22)));
        sim.entities_mut_for_test()
            .mission_mut_for_test(fighting)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(fighting)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(enemy)));
        sim.answer_team_patrol_scans(&[], &rules, None);
        let dummy = sim.effective_shared_cell_dummy();
        let prepare = |s: &Simulation| prepare_team_pass(&s.team_prep_view(&rules, &dummy), &teams);
        let continues = |p: &TeamPassPrep, s: &Simulation| {
            p.continuing_patrol(
                0,
                id,
                s.team_script_vm().vm(),
                s.entities(),
                s.occupancy(),
                s.raw_cell_occupation(),
            )
            .is_some()
        };
        let underway = prepare(&sim);
        assert!(continues(&underway, &sim));
        def.aggressive = false;
        sim.team_script_vm_mut().vm_mut().register_team_type(def);
        assert!(!continues(&underway, &sim));
        assert!(!continues(&prepare(&sim), &sim));
        def.aggressive = true;
        sim.team_script_vm_mut().vm_mut().register_team_type(def);
        assert!(continues(&prepare(&sim), &sim));
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(moving)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(enemy)));
        assert!(!continues(&prepare(&sim), &sim));
    }

    /// The precompute's answer to whether a team updates this frame holds
    /// while neither the team nor a definition the answer reads is taken
    /// for writing.
    #[test]
    fn a_team_turn_holds_while_the_team_and_its_definitions_do() {
        use crate::sim::team_script_vm::TeamScriptAction;

        let rules = team_rules();
        let wait = TeamScriptAction {
            action_id: 11,
            argument: 0,
        };
        let (mut sim, teams, script, team_type) = formed_teams(&rules, 0x95, 1, vec![wait]);
        let team_id = teams[0];
        sim.batch_target_scans();
        let frame = (0..8)
            .find(|&frame| !team_own_turn(sim.target_scans_batched(), frame, team_id))
            .expect("a frame off the team's own turn");
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
        let dummy = sim.effective_shared_cell_dummy();
        let prepare =
            |sim: &Simulation| prepare_team_pass(&sim.team_prep_view(&rules, &dummy), &teams);
        let runs_now = |sim: &Simulation| {
            let team = &sim.team_script_vm().vm().teams[&team_id];
            !team_update_can_wait(sim.session(), sim.team_script_vm().vm(), sim.houses(), team)
        };

        let prep = prepare(&sim);
        assert_eq!(
            prep.turn(0, sim.team_script_vm().vm()),
            Some(false),
            "action 11 waits"
        );
        assert_eq!(
            prep.turn(1, sim.team_script_vm().vm()),
            None,
            "no team there"
        );
        assert!(sim.team_script_vm().vm().teams.get(&team_id).is_some());
        assert_eq!(
            prep.turn(0, sim.team_script_vm().vm()),
            Some(false),
            "after a read"
        );
        sim.team_script_vm_mut()
            .vm_mut()
            .teams
            .get_mut(&team_id)
            .unwrap()
            .altered = true;
        assert_eq!(prep.turn(0, sim.team_script_vm().vm()), None);
        assert!(runs_now(&sim), "an altered team updates at once");

        let prep = prepare(&sim);
        assert_eq!(prep.turn(0, sim.team_script_vm().vm()), Some(true));
        assert!(
            sim.team_script_vm_mut()
                .vm_mut()
                .definitions
                .script_mut_for_test(script)
                .is_some()
        );
        assert_eq!(
            prep.turn(0, sim.team_script_vm().vm()),
            None,
            "a script taken for writing"
        );

        let prep = prepare(&sim);
        sim.team_script_vm_mut().vm_mut().mark_autocreate(script);
        assert_eq!(
            prep.turn(0, sim.team_script_vm().vm()),
            Some(true),
            "no TeamType of the name"
        );
        sim.team_script_vm_mut().vm_mut().mark_autocreate(team_type);
        assert_eq!(
            prep.turn(0, sim.team_script_vm().vm()),
            None,
            "a TeamType taken for writing"
        );
    }

    #[test]
    fn empty_team_recalc_preserves_other_teams_precomputed_center() {
        check_empty_team_recalc(false);
    }

    #[test]
    fn leaving_team_without_trigger_actions_preserves_other_centers() {
        check_empty_team_recalc(true);
    }

    fn check_empty_team_recalc(leaving_map: bool) {
        use crate::sim::team_script_vm::TeamScriptAction;
        use crate::sim::world::FrameEffects;

        let rules = team_rules();
        let wait = TeamScriptAction {
            action_id: 11,
            argument: 0,
        };
        let (mut sim, teams, _script, _team_type) = formed_teams(&rules, 0x96, 2, vec![wait]);
        let (empty_team, live_team) = (teams[0], teams[1]);
        // Empty the first team (already `has_been_full`) and mark it altered so
        // `team_recalc` destroys it cleanly without side effects.
        let t0 = sim
            .team_script_vm_mut()
            .vm_mut()
            .teams
            .get_mut(&empty_team)
            .unwrap();
        t0.members.clear();
        t0.has_been_full = true;
        t0.altered = true;
        t0.leaving_map = leaving_map;

        let dummy = sim.effective_shared_cell_dummy();
        let mut prep = prepare_team_pass(&sim.team_prep_view(&rules, &dummy), &teams);
        let live_at = teams.iter().position(|&id| id == live_team).unwrap();
        assert!(prep.turns.orders.center(live_at).is_some());

        // Running `team_recalc` on the empty team destroys it cleanly and leaves
        // `live_team`'s precomputed center valid and consumable.
        let outcome = sim.team_recalc(empty_team, &rules, None, &mut FrameEffects::default());
        assert_eq!(
            outcome,
            crate::sim::team_script_vm::team_ai::TeamRecalcOutcome::DestroyedCleanEmpty
        );
        assert!(sim.team_script_vm().vm().teams.get(&empty_team).is_none());
        let taken = prep.take_precomputed_center(
            live_at,
            live_team,
            false,
            sim.team_script_vm().vm(),
            sim.entities(),
            sim.occupancy(),
            sim.raw_cell_occupation(),
        );
        assert!(
            taken.is_some(),
            "clean empty-team destruction must not invalidate other teams' precomputed centers"
        );
    }
}
