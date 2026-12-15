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
//! A steady team ([`Steady`]) consumes only its center update while every
//! member still holds its orders: a team moving to its target, a patrol, or
//! a team whose members all attack its target. A patrol whose scan is due
//! runs that scan after its center; a scan that finds nothing leaves the
//! team and every order as they were. An attacking team whose leader's
//! legality check is due runs that check, which the worker answers ahead
//! when nothing the pass does before the team's turn can change it.
//!
//! ## Dependency rules
//! - Part of `sim/team_script_vm/`; takes only narrow component/map borrows and
//!   never names `Simulation`.
//! - Every parallel cell query runs inside a detached run of the shared cell
//!   Dummy (`SharedCellDummy::detached_stamps` or `detached_touches`).

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::{ExtModules, module_claims};
use crate::sim::game_entity::GameEntity;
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
    /// What the leader's legality check reads besides the fields above.
    pub(super) bombs: &'a crate::sim::bomb::BombList,
    pub(super) active_wave_links: &'a crate::sim::wave::ActiveWaveLinks,
    pub(super) power_states: &'a crate::sim::power_system::PowerStates,
    pub(super) rules: &'a RuleSet,
    pub(super) dummy: &'a SharedCellDummy,
}

type RecruitBucket = LookupMap<TeamMemberTypeIdentity, Vec<RecruitCandidate>>;

/// A center and, for a steady team, the proof that no member needs an
/// order ([`Steady`]). The proof expires on a team or member write.
#[derive(Clone, Copy, Debug)]
pub(super) struct CenterPlan {
    pub(super) zone: Option<TeamTarget>,
    pub(super) closest: Option<u64>,
    pub(super) steady: Steady,
}

/// What a team's update does when its script step would give no order:
/// every member already carries out the one its action would give, and
/// the action stays open. Found as the pass begins, it holds while the
/// team, its members, the definitions it read and the world stand as they
/// did ([`TeamPassPrep::steady_plan`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Steady {
    /// The full update runs.
    No,
    /// The update publishes the center and nothing else.
    Holds,
    /// After the center, the due patrol scan by this leader. Only a scan
    /// that makes a new mission target gives the members orders, in full.
    Scan { leader: u64 },
    /// After the center, the leader's due legality check of the object
    /// the members attack: a refusal makes the step restart the action.
    Check(FireCheck),
}

/// The leader's legality check of the target a steady attack holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FireCheck {
    pub(super) leader: u64,
    pub(super) target: u64,
    /// The answer as the pass began, when nothing another object does can
    /// change it: whether the fire check with the weapon the leader selects
    /// refuses the target as illegal. `None` asks again at the team's turn.
    pub(super) refuses: Option<bool>,
}

/// The write counts of what a planned legality answer reads beyond the
/// leader and its target: the houses, their alliances, terrain cells and
/// overlays. While they hold, so does the answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FireReads {
    houses: u64,
    alliances: u64,
    terrain: Option<(u64, u64)>,
    overlays: Option<u64>,
}

impl FireReads {
    fn read(
        houses: &Houses,
        alliances: &HouseAlliances,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
    ) -> Self {
        Self {
            houses: houses.writes(),
            alliances: alliances.writes(),
            terrain: terrain.map(|map| (map.mutation_epoch(), map.cells_writes())),
            overlays: overlays.map(OverlayGrid::cell_writes),
        }
    }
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
    /// The entity pass whose write stamps the steady plans' members and
    /// targets are checked against, and the frame they were found on.
    entity_pass: u16,
    binary_frame: u32,
    fire_reads: FireReads,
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

    /// A steady team's plan ([`Steady`]), while everything it was found
    /// from holds: the world's watermarks, the entity pass and the frame,
    /// the definitions the team's turn reads, the team's write stamp and
    /// each member, unwritten in the pass. A member write, a changed script
    /// or a world edit sends the team back through the ordinary update,
    /// where the center alone may still hold.
    pub(super) fn steady_plan(
        &self,
        at: usize,
        id: u64,
        teams: &TeamScriptVm,
        entities: &EntityStore,
        occupancy: &OccupancyGrid,
        raw: &RawCellOccupationGrid,
        binary_frame: u32,
    ) -> Option<CenterPlan> {
        let order = self.turns.orders.ticket(at)?;
        let plan = self.turns.orders.center(at)?;
        if plan.steady == Steady::No
            || order.id != id
            || !self.world_unchanged(entities, occupancy, raw)
            || entities.current_pass() != self.entity_pass
            || binary_frame != self.binary_frame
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

    /// The legality answer `check` carries, after its plan held
    /// ([`Self::steady_plan`]), if it still does: no wave links, the
    /// houses, alliances, terrain and overlays unwritten, and the leader and
    /// its target unwritten in the pass. `None` asks again.
    pub(super) fn planned_refusal(
        &self,
        check: FireCheck,
        entities: &EntityStore,
        houses: &Houses,
        alliances: &HouseAlliances,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        active_wave_links: &crate::sim::wave::ActiveWaveLinks,
    ) -> Option<bool> {
        let refuses = check.refuses?;
        (active_wave_links.is_empty()
            && FireReads::read(houses, alliances, terrain, overlays) == self.fire_reads
            && entities.unchanged_in_pass(check.leader)
            && entities.unchanged_in_pass(check.target))
        .then_some(refuses)
    }

    /// Consume a precomputed `(zone, closest_member)` for `team_id` if no
    /// world/cell/ownership/membership mutation has invalidated it and the
    /// team's own write stamp still matches the pass start. A steady plan
    /// is decided once, at the start of the team's update
    /// ([`Self::steady_plan`]): nothing on the way here writes a team that
    /// passed it, so here the plan gives its center alone.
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
        let plan = self.turns.orders.take_center(at)?;
        if teams.teams.write_stamp(&team_id) != Some(order.stamp) {
            return None;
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
                // A run of its own, so that a stamp drops the plan alone.
                // The plan reads only cells on the map, so none does; any
                // write to the shared cell at all, changing it or not,
                // leaves the team to the full update.
                let steady = if view.scans_batched {
                    let (steady, _, touched) = view
                        .dummy
                        .detached_touches(|| steady_order(view, team_id, patrol_period, leader));
                    if touched { Steady::No } else { steady }
                } else {
                    Steady::No
                };
                CenterPlan {
                    zone,
                    closest,
                    steady,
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
        entity_pass: view.entities.current_pass(),
        binary_frame,
        fire_reads: FireReads::read(
            view.houses,
            view.alliances,
            view.resolved_terrain,
            view.overlays,
        ),
        any_recruited: false,
        valid: true,
        turns: TeamTurns {
            orders: planned.orders,
            definition_writes: can_wait_definition_writes(view.teams),
        },
    };
    (prepared, planned.scans)
}

/// What the update of a formed team on its own turn does when its script
/// step gives no order ([`Steady`]). A regroup, a step to the next action,
/// a fresh target, a member in need of an order, or any other action keeps
/// the full script at its turn:
/// - actions 3, 4, 47, 53 and 54 moving to a cell on the map, and patrol 16
///   with such a focus, while every member is on its way
///   ([`move_orders_hold`]);
/// - actions 0, 1, 46 and 59 attacking an object, and patrol 16 engaged
///   with one, while every member attacks ([`attack_orders_hold`]), with
///   the leader's legality check when it is due ([`attack_check`]).
///
/// A patrol's due scan holds only with its `leader` planned. An object
/// focus is never the waypoint, so the scan always makes a new mission
/// target and the orders after it run in full, as in the script. With the
/// waypoint itself as the focus, a scan that finds nothing leaves the
/// focus, so the members' move orders stand, and a threat gives the orders
/// again then (`team_ai::continue_steady`).
fn steady_order(view: &TeamPrepView<'_>, id: u64, period: i32, leader: Option<u64>) -> Steady {
    use super::actions::{canonical_team_cell, patrol_scan_due, team_out_of_ammo};
    use crate::sim::components::NavTargetRef;

    let Some(team) = view.teams.teams.get(&id) else {
        return Steady::No;
    };
    let (Some(focus), Some(terrain)) = (team.focus, view.resolved_terrain) else {
        return Steady::No;
    };
    // The update can wait, so it neither steps nor restarts its action and
    // writes nothing on the way to its script step.
    if team.members.is_empty()
        || team.suspended
        || team.under_strength
        || !team_update_can_wait(view.session, view.teams, view.houses, team)
    {
        return Steady::No;
    }
    let Some(action) =
        super::script_action_at(view.teams.definitions.script(team.script_id), team.cursor)
    else {
        return Steady::No;
    };
    match (action.action_id, focus) {
        (16, _) => {
            let Some((wx, wy)) = view.session.waypoint_cell(action.argument) else {
                return Steady::No;
            };
            // Invalid cell references can write the shared off-map cell.
            if terrain.native_fixed_cell_index(wx, wy).is_none() {
                return Steady::No;
            }
            let scan = match patrol_scan_due(period, true, view.session.binary_frame(), id) {
                Some(false) => None,
                Some(true) if leader.is_some() => leader,
                _ => return Steady::No,
            };
            match (focus, scan) {
                (TeamTarget::Object(_), Some(leader)) => {
                    // Up to the scan the update writes nothing, unless its
                    // head is warping in, when the team regroups instead.
                    let head = team
                        .members
                        .first()
                        .and_then(|head| view.entities.get(head.id));
                    if head.is_some_and(|head| !head.is_warping_in()) {
                        Steady::Scan { leader }
                    } else {
                        Steady::No
                    }
                }
                (TeamTarget::Object(target), None) => {
                    if attack_orders_hold(view, team) {
                        attack_check(view, id, target)
                    } else {
                        Steady::No
                    }
                }
                (TeamTarget::Cell { x, y }, scan) => {
                    // The scan compares the focus with the waypoint as
                    // retained pointers and makes any other focus the
                    // mission target again, which orders the members anew.
                    if terrain.native_fixed_cell_index(x, y).is_none()
                        || (scan.is_some()
                            && !NavTargetRef::from(focus.target_kind()).same_pointer(
                                canonical_team_cell(Some(terrain), (wx, wy))
                                    .target_kind()
                                    .into(),
                                Some(terrain),
                            ))
                        || !move_orders_hold(view, team, terrain)
                    {
                        return Steady::No;
                    }
                    scan.map_or(Steady::Holds, |leader| Steady::Scan { leader })
                }
            }
        }
        (0 | 1 | 46 | 59, TeamTarget::Object(target)) => {
            // After its first frame each of these attacks its mission
            // target until the team runs out of ammunition; without one,
            // or out of ammunition, it finishes or looks for a target.
            if team.mission_target.is_none()
                || team_out_of_ammo(view.entities, view.interner, view.teams, id, view.rules)
                || !attack_orders_hold(view, team)
            {
                return Steady::No;
            }
            attack_check(view, id, target)
        }
        (3 | 4 | 47 | 53 | 54, TeamTarget::Cell { x, y }) => {
            // After its first frame each of these only moves; action 47
            // looks for a building whenever it has no mission target.
            if (action.action_id == 47 && team.mission_target.is_none())
                || terrain.native_fixed_cell_index(x, y).is_none()
                || !move_orders_hold(view, team, terrain)
            {
                return Steady::No;
            }
            Steady::Holds
        }
        _ => Steady::No,
    }
}

/// An attacking team's update after its center: the attack routine's
/// leader check when it is due, with the leader's answer found ahead where
/// nothing else can change it ([`leader_refusal`]).
fn attack_check(view: &TeamPrepView<'_>, id: u64, target: u64) -> Steady {
    if view.rules.ra2()
        || !super::actions::team_attack_check_due(true, view.session.binary_frame(), id)
    {
        return Steady::Holds;
    }
    super::actions::team_leader(
        view.object_placement_scope_depth,
        view.entities,
        view.interner,
        view.teams,
        id,
        view.rules,
    )
    .map_or(Steady::No, |leader| {
        Steady::Check(FireCheck {
            leader,
            target,
            refuses: leader_refusal(view, leader, target),
        })
    })
}

/// Every member already attacks, so the team's attack routine
/// (`SimTeamAttack::team_coordinate_attack`) gives none an order and the
/// action stays open: each is a live, joined-up ground unit or infantryman
/// that is not warping in, holds a target and is on a mission the routine
/// keeps (Attack, Enter, Capture or Sabotage).
fn attack_orders_hold(view: &TeamPrepView<'_>, team: &super::TeamScriptState) -> bool {
    use super::team_ai::member_is_live_joined;
    use crate::rules::mission_data::MissionType;

    const KEPT: [MissionType; 4] = [
        MissionType::Attack,
        MissionType::Enter,
        MissionType::Capture,
        MissionType::Sabotage,
    ];
    team.members.iter().all(|member| {
        let Some((actor, core, mission)) = view.entities.get_with_core_and_mission(member.id)
        else {
            return false;
        };
        let current = mission.effective().raw();
        matches!(
            actor.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        ) && member_is_live_joined(actor, core.status(), core.health(), member.initiated, false)
            && !actor.is_warping_in()
            && core.attack_target().target().is_some()
            && KEPT.iter().any(|&kept| current == kept as i32)
    })
}

/// The leader's answer to its legality check of `target`, found ahead when
/// only the two objects and the world's write-counted parts decide it
/// ([`TeamPassPrep::planned_refusal`]): stock rules, no wave links, a
/// ground unit or infantryman on the map with no transport, occupant,
/// spawn or tether partner, aiming at another on the map with a weapon
/// whose answer reads no third object (`PairReads::covers`), and a check
/// that writes no cell. Otherwise the team's turn asks again.
fn leader_refusal(view: &TeamPrepView<'_>, leader: u64, target: u64) -> Option<bool> {
    use crate::sim::combat::TargetKind;
    use crate::sim::combat::combat_weapon;
    use crate::sim::combat::fire_error::FireError;
    use crate::sim::combat::parallel_fire::PairReads;

    let rules = view.rules;
    if rules.ares()
        || rules.ares_form()
        || rules.phobos()
        || rules.kratos()
        || !view.active_wave_links.is_empty()
    {
        return None;
    }
    let terrain = view.resolved_terrain?;
    let (shooter, shooter_core, shooter_mission) = view.entities.get_with_core_and_mission(leader)?;
    let pick = view.entities.get(target)?;
    let grounded = |entity: &GameEntity| {
        matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        ) && stands_on_map(terrain, entity)
    };
    if !grounded(shooter) || !grounded(pick) || !stands_alone(shooter) {
        return None;
    }
    let kind = TargetKind::Entity(target);
    let (refuses, _, touched) = view.dummy.detached_touches(|| {
        // The weapon the check selects, which decides what its answer reads.
        let object = view.interner.object_type(shooter.type_ref(), rules)?;
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let weapon = combat_weapon::select_weapon_index_against_in_query(
            rules,
            shooter,
            object,
            &combat_weapon::attacker_facts(shooter, *shooter_mission, object),
            Some(&kind),
            view.entities,
            view.terrain_objects,
            view.overlays,
            view.session.binary_frame(),
            view.interner,
            Some(&cells),
            Some(view.alliances),
        )
        .unwrap_or(0);
        let reads = PairReads {
            entities: view.entities,
            interner: view.interner,
            session: view.session,
            rules,
        };
        reads
            .covers(shooter, shooter_core.status().on_bridge(), kind, weapon)
            .then(|| {
                crate::sim::world::selected_weapon_fire_error(
                    view.occupancy,
                    view.entities,
                    view.bombs,
                    view.voxel_anims,
                    view.interner,
                    view.terrain_objects,
                    view.session,
                    view.fog,
                    view.alliances,
                    view.active_wave_links,
                    view.houses,
                    view.resolved_terrain,
                    view.overlays,
                    view.power_states,
                    rules,
                    leader,
                    kind,
                    true,
                ) == FireError::Illegal
            })
    });
    refuses.filter(|_| !touched)
}

/// No other object's change reaches `entity`'s legality answers: it
/// neither carries nor rides in a transport and has no occupants, spawns
/// or tether partner, as the batched target scans' worker check requires.
fn stands_alone(entity: &GameEntity) -> bool {
    let role = entity.passenger_role();
    role.transporter().is_none()
        && role.inside_transport().is_none()
        && role.passenger_count() == 0
        && role.occupants().count() == 0
        && entity.spawn_manager().is_none()
        && entity.seldom.tether.partner().is_none()
}

/// Whether `entity` stands on a cell of the map: lookups there never write
/// the shared off-map cell.
fn stands_on_map(terrain: &ResolvedTerrainGrid, entity: &GameEntity) -> bool {
    let [x, y] = position_world_xy(&entity.position);
    x >= 0
        && y >= 0
        && terrain
            .native_fixed_cell_index((x / 256) as i16, (y / 256) as i16)
            .is_some()
}

/// Every member is on its way to a cell or unloading, so the team's move
/// routine (`SimTeamCoordinateMove::team_coordinate_move`) to `team`'s
/// focus gives none an order, near the focus or far from it, and at least
/// one of them keeps the action open. Each member is a live, joined-up
/// ground unit or infantryman on the map that is not warping in, and every
/// cell the routine looks up for it is on the map.
fn move_orders_hold(
    view: &TeamPrepView<'_>,
    team: &super::TeamScriptState,
    terrain: &ResolvedTerrainGrid,
) -> bool {
    use super::team_ai::{member_is_live_joined, team_member_distance};
    use crate::rules::mission_data::MissionType;
    use crate::sim::components::NavTargetRef;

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
        if !stands_on_map(terrain, actor) {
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
        let mut prep = prepare_team_pass(&sim.team_prep_view(&rules, &dummy), &[]);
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
        let mut prep = prepare_team_pass(&sim.team_prep_view(&rules, &dummy), &[team_id]);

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
        assert_eq!(got_center.steady, Steady::No);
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
        let mut prep =
            prepare_team_pass(&sim.team_prep_view(&rules, &dummy), &[high_team, low_team]);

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
        formed_teams_of(rules, seed, "E1", count, actions)
    }

    /// [`formed_teams`] of `kind` infantrymen.
    fn formed_teams_of(
        rules: &RuleSet,
        seed: u64,
        kind: &str,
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
                sim.spawn_object(kind, "Russians", x, y, 0, rules).unwrap()
            })
            .collect();
        sim.resolve_type_handles(rules);
        let owner = sim.interner_mut_for_test().intern("Russians");
        let script = sim.interner_mut_for_test().intern("S_FORMED");
        let task_force = sim.interner_mut_for_test().intern("TF_FORMED");
        let team_type = sim.interner_mut_for_test().intern("TT_FORMED");
        let e1_type = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: sim.interner_mut_for_test().intern(kind),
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
            prep.steady_plan(
                0,
                id,
                s.team_script_vm().vm(),
                s.entities(),
                s.occupancy(),
                s.raw_cell_occupation(),
                s.session().binary_frame(),
            )
            .map(|plan| plan.steady)
        };
        assert_eq!(
            ongoing(&prepare(&sim), &sim),
            Some(Steady::Holds),
            "no scan is due"
        );
        assert_eq!(take(prepare(&sim), &sim).steady, Steady::Holds);
        let before = prepare(&sim);
        sim.entities_mut_for_test()
            .get_mut(member)
            .unwrap()
            .navigation
            .set_nav_com_for_test(None);
        assert_eq!(ongoing(&before, &sim), None, "a member written since");
        assert_eq!(ongoing(&prepare(&sim), &sim), None);
        assert_eq!(take(prepare(&sim), &sim).steady, Steady::No);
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
        let scan = Some(Steady::Scan { leader: member });
        assert_eq!(ongoing(&prepare(&sim), &sim), scan);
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
        assert_eq!(ongoing(&prepare(&sim), &sim), None);
        assert_eq!(take(prepare(&sim), &sim).steady, Steady::No);
        focus(&mut sim, TeamTarget::Cell { x: 24, y: 22 });
        assert_eq!(ongoing(&prepare(&sim), &sim), scan);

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
        assert_eq!(ongoing(&decision, &sim), Some(Steady::Holds));
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(member)
            .unwrap()
            .set_for_test(None);
        assert_eq!(ongoing(&decision, &sim), None);
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(member)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(enemy)));
        sim.session_mut_for_test()
            .set_binary_frame_for_test(attack_frame(true));
        sim.answer_team_patrol_scans(&[], &rules, None);
        // On a frame of the leader's legality check the plan names that
        // check, which the update still runs.
        let checked = ongoing(&prepare(&sim), &sim);
        if rules.ra2() {
            assert_eq!(checked, Some(Steady::Holds));
        } else {
            assert!(
                matches!(
                    checked,
                    Some(Steady::Check(check)) if check.leader == member && check.target == enemy
                ),
                "{checked:?}"
            );
        }
        // An engaged patrol takes its due scan after its center too: an
        // object focus is never the waypoint, so the scan always makes a
        // new mission target, and the orders after it run in full.
        sim.session_mut_for_test()
            .set_binary_frame_for_test(frame(true));
        sim.answer_team_patrol_scans(&[], &rules, None);
        assert_eq!(ongoing(&prepare(&sim), &sim), scan);
    }

    /// A patrol whose scan falls due while every member holds its orders
    /// takes its update through the precomputed center and that scan alone,
    /// and ends as the full update leaves it. On its way to the waypoint,
    /// after an empty scan the team and its member stand as they were.
    /// Engaged with an object, which is never the waypoint, any scan makes
    /// a new mission target, none without a threat, and the orders after it
    /// follow. A threat the scan finds becomes the mission target the
    /// members are sent to attack.
    #[test]
    fn a_continuing_patrol_runs_its_due_scan_as_the_full_update_does() {
        use crate::rules::mission_data::MissionType;
        use crate::sim::components::NavTargetRef;
        use crate::sim::mission::MissionId;
        use crate::sim::team_script_vm::{TeamScriptAction, actions::patrol_scan_due};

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
        // One E1 on a frame its scan is due, patrolling to waypoint 2 and
        // still far from it or, `engaged`, attacking an enemy far off; with
        // `threat`, an enemy stands within its range.
        let patrol = |engaged: bool, threat: bool| {
            let (mut sim, teams, ..) = formed_teams(&rules, 0x9A, 1, vec![action]);
            sim.session_mut_for_test()
                .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
            install_waypoint(&mut sim);
            let id = teams[0];
            let far = engaged.then(|| {
                sim.spawn_object("E1", "Americans", 26, 24, 0, &rules)
                    .unwrap()
            });
            let enemy = threat.then(|| {
                sim.spawn_object("E1", "Americans", 11, 10, 0, &rules)
                    .unwrap()
            });
            sim.resolve_type_handles(&rules);
            let focus = far.map_or(waypoint, TeamTarget::Object);
            let member = {
                let team = sim
                    .team_script_vm_mut()
                    .vm_mut()
                    .teams
                    .get_mut(&id)
                    .unwrap();
                team.focus = Some(focus);
                team.mission_target = Some(focus);
                team.reforming = false;
                for member in &mut team.members {
                    member.initiated = true;
                }
                team.members[0].id
            };
            let orders = sim.entities_mut_for_test();
            match far {
                Some(far) => {
                    orders
                        .mission_mut_for_test(member)
                        .unwrap()
                        .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
                    orders
                        .attack_target_mut_for_test(member)
                        .unwrap()
                        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(far)));
                }
                None => {
                    orders
                        .mission_mut_for_test(member)
                        .unwrap()
                        .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
                    orders
                        .get_mut(member)
                        .unwrap()
                        .navigation
                        .set_nav_com_for_test(Some(NavTargetRef::cell(24, 22)));
                }
            }
            sim.batch_target_scans();
            set_own_turn(&mut sim, id, |frame| {
                patrol_scan_due(period, true, frame, id) == Some(true)
            });
            (sim, id, member, enemy)
        };
        for engaged in [false, true] {
            for threat in [false, true] {
                let case = format!("engaged {engaged}, threat {threat}");
                let (mut fast, id, member, enemy) = patrol(engaged, threat);
                let (mut full, ..) = patrol(engaged, threat);
                let before = fast.team_script_vm().vm().teams[&id].clone();
                let plan = update_team(&mut fast, &rules, id, |_, _| {});
                assert_eq!(
                    plan.map(|plan| plan.steady),
                    Some(Steady::Scan { leader: member }),
                    "{case}"
                );
                full_update(&mut full, &rules, id);
                assert_same_update(&fast, &full, id, &[member], &case);
                let after = &fast.team_script_vm().vm().teams[&id];
                match enemy {
                    Some(enemy) => assert_eq!(
                        after.mission_target,
                        Some(TeamTarget::Object(enemy)),
                        "{case}"
                    ),
                    None if engaged => assert_eq!(after.mission_target, None, "{case}"),
                    None => {
                        assert_eq!(after.focus, Some(waypoint), "{case}");
                        assert_eq!(after.mission_target, before.mission_target, "{case}");
                    }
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
            p.steady_plan(
                0,
                id,
                s.team_script_vm().vm(),
                s.entities(),
                s.occupancy(),
                s.raw_cell_occupation(),
                s.session().binary_frame(),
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

    /// Waypoint 2, at (24, 22), which the tests' scripts name.
    fn install_waypoint(sim: &mut Simulation) {
        sim.session_mut_for_test()
            .install_waypoints(&std::collections::HashMap::from([(
                2,
                crate::map::waypoints::Waypoint {
                    index: 2,
                    rx: 24,
                    ry: 22,
                },
            )]));
    }

    /// Set `sim` on the first frame of team `id`'s own turn on which `due`
    /// holds.
    fn set_own_turn(sim: &mut Simulation, id: u64, due: impl Fn(u32) -> bool) {
        let frame = (1..=4096)
            .find(|&frame| team_own_turn(true, frame, id) && due(frame))
            .expect("an own turn of the asked kind");
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
    }

    /// Team `id`'s update in a pass of its own, as the team pass runs it:
    /// the precompute, then `between`, standing for what the pass's earlier
    /// updates change, then the update. Answers the steady plan the update
    /// went by, if any.
    fn update_team(
        sim: &mut Simulation,
        rules: &RuleSet,
        id: u64,
        between: impl FnOnce(&mut Simulation, &mut TeamPassPrep),
    ) -> Option<CenterPlan> {
        use crate::sim::world::FrameEffects;

        let dummy = sim.effective_shared_cell_dummy();
        let mut prep = sim.plan_team_patrols(rules, None, |world, reads| {
            prepare_live_teams(&world.team_prep_view(rules, &dummy), reads)
        });
        let at = (0..prep.turn_count())
            .find(|&at| prep.team_at(at) == Some(id))
            .expect("the team is in the pass");
        between(sim, &mut prep);
        let plan = prep.steady_plan(
            at,
            id,
            sim.team_script_vm().vm(),
            sim.entities(),
            sim.occupancy(),
            sim.raw_cell_occupation(),
            sim.session().binary_frame(),
        );
        sim.team_ai(
            at,
            id,
            rules,
            None,
            &mut FrameEffects::default(),
            None,
            rules.general.patrol_scan_frames(),
            &mut prep,
        );
        plan
    }

    /// [`update_team`] through the whole script: the precompute is thrown
    /// away first.
    fn full_update(sim: &mut Simulation, rules: &RuleSet, id: u64) {
        let plan = update_team(sim, rules, id, |_, prep| prep.invalidate());
        assert!(plan.is_none(), "the full update goes by no plan");
    }

    /// The two updates left team `id`, the orders of `objects` and the
    /// world alike.
    fn assert_same_update(
        fast: &Simulation,
        full: &Simulation,
        id: u64,
        objects: &[u64],
        case: &str,
    ) {
        let team = |sim: &Simulation| sim.team_script_vm().vm().teams[&id].clone();
        assert_eq!(team(fast), team(full), "{case}: the team");
        for &object in objects {
            let orders = |sim: &Simulation| {
                (
                    sim.entities()
                        .mission(object)
                        .map(|mission| (mission.effective().raw(), mission.queued().raw())),
                    sim.entities().attack_target_of(object),
                    sim.entities()
                        .get(object)
                        .map(|entity| entity.navigation.nav_com()),
                )
            };
            assert_eq!(orders(fast), orders(full), "{case}: {object}'s orders");
        }
        assert_eq!(fast.state_hash(), full.state_hash(), "{case}: the world");
    }

    /// Infantry for the steady attacks: a `SOLDIER`'s only weapon fires at
    /// aircraft alone, so its fire check refuses a ground target as
    /// illegal, and a `GI`'s fires at the ground. Played as Yuri's Revenge,
    /// whose attack routine asks the leader's legality check.
    fn armed_rules() -> RuleSet {
        let mut rules = RuleSet::from_ini(&clear_ground_ini(
            "[InfantryTypes]\n0=SOLDIER\n1=GI\n\
             [SOLDIER]\nStrength=125\nArmor=none\nSpeed=4\nSight=6\nGuardRange=6\nCost=200\n\
             ThreatPosed=10\nPrimary=FLAK\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [GI]\nStrength=125\nArmor=none\nSpeed=4\nSight=6\nGuardRange=6\nCost=200\n\
             ThreatPosed=10\nPrimary=GUN\n\
             Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
             [Weapons]\n0=FLAK\n1=GUN\n\
             [FLAK]\nDamage=10\nROF=20\nRange=6\nAreaFire=yes\nProjectile=FLAKP\nSpeed=100\nWarhead=SA\n\
             [GUN]\nDamage=10\nROF=20\nRange=6\nProjectile=SHOT\nSpeed=100\nWarhead=SA\n\
             [Projectiles]\n0=FLAKP\n1=SHOT\n\
             [FLAKP]\nAA=yes\nAG=no\n\
             [SHOT]\nInviso=yes\nAG=yes\n\
             [Warheads]\n0=SA\n\
             [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .expect("parse armed team rules");
        rules.set_ra2_for_test(false);
        rules
    }

    /// One Russian `kind` infantryman, the member of a formed team on
    /// `action` with waypoint 2, attacking an American GI two cells off,
    /// the team's focus and mission target. With the team, the member and
    /// the GI.
    fn attacking_team(rules: &RuleSet, kind: &str, action: i32) -> (Simulation, u64, u64, u64) {
        use crate::rules::mission_data::MissionType;
        use crate::sim::mission::MissionId;
        use crate::sim::team_script_vm::TeamScriptAction;

        let action = TeamScriptAction {
            action_id: action,
            argument: 2,
        };
        let (mut sim, teams, ..) = formed_teams_of(rules, 0x9C, kind, 1, vec![action]);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        install_waypoint(&mut sim);
        let id = teams[0];
        let enemy = sim
            .spawn_object("GI", "Americans", 10, 8, 0, rules)
            .unwrap();
        sim.resolve_type_handles(rules);
        let target = TeamTarget::Object(enemy);
        let member = {
            let team = sim
                .team_script_vm_mut()
                .vm_mut()
                .teams
                .get_mut(&id)
                .unwrap();
            team.focus = Some(target);
            team.mission_target = Some(target);
            team.reforming = false;
            team.members[0].id
        };
        sim.entities_mut_for_test()
            .mission_mut_for_test(member)
            .unwrap()
            .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
        sim.entities_mut_for_test()
            .attack_target_mut_for_test(member)
            .unwrap()
            .set_for_test(Some(crate::sim::combat::TargetKind::Entity(enemy)));
        sim.batch_target_scans();
        (sim, id, member, enemy)
    }

    /// A team whose members all attack its target updates through its
    /// steady plan, and ends as the full update leaves it. On a frame of
    /// the leader's legality check the worker answers that check ahead: a
    /// leader whose only weapon cannot fire at the ground has the action
    /// restart, one that can has it go on. So for an attack action and for
    /// a patrol engaged between its scans.
    #[test]
    fn a_steady_attack_runs_its_due_leader_check_as_the_full_update_does() {
        use crate::sim::team_script_vm::actions::{patrol_scan_due, team_attack_check_due};

        let rules = armed_rules();
        let period = rules.general.patrol_scan_frames();
        for action in [1, 16] {
            for (kind, illegal) in [("SOLDIER", true), ("GI", false)] {
                for check_due in [false, true] {
                    let case = format!("{kind} on action {action}, check due {check_due}");
                    let scene = || {
                        let (mut sim, id, member, enemy) = attacking_team(&rules, kind, action);
                        set_own_turn(&mut sim, id, |frame| {
                            patrol_scan_due(period, true, frame, id) == Some(false)
                                && team_attack_check_due(true, frame, id) == check_due
                        });
                        (sim, id, member, enemy)
                    };
                    let (mut fast, id, member, enemy) = scene();
                    let (mut full, ..) = scene();
                    let expected = if check_due {
                        Steady::Check(FireCheck {
                            leader: member,
                            target: enemy,
                            refuses: Some(illegal),
                        })
                    } else {
                        Steady::Holds
                    };
                    let plan = update_team(&mut fast, &rules, id, |_, _| {});
                    assert_eq!(plan.map(|plan| plan.steady), Some(expected), "{case}");
                    full_update(&mut full, &rules, id);
                    assert_same_update(&fast, &full, id, &[member, enemy], &case);
                    assert_eq!(
                        fast.team_script_vm().vm().teams[&id].retarget,
                        check_due && illegal,
                        "{case}"
                    );
                }
            }
        }
    }

    /// A team moving to its target updates through its steady plan while
    /// every member is still on its way, and ends as the full update leaves
    /// it. Once a member has arrived the update runs the whole script, which
    /// ends the member's move and finishes the action.
    #[test]
    fn a_steady_move_holds_until_its_member_arrives() {
        use crate::rules::mission_data::MissionType;
        use crate::sim::components::NavTargetRef;
        use crate::sim::mission::MissionId;
        use crate::sim::team_script_vm::TeamScriptAction;

        let rules = team_rules();
        let action = TeamScriptAction {
            action_id: 3,
            argument: 2,
        };
        // One E1 at (8, 8) on its way to `goal`.
        let marching = |goal: (u16, u16)| {
            let (mut sim, teams, ..) = formed_teams(&rules, 0x9D, 1, vec![action]);
            install_waypoint(&mut sim);
            let id = teams[0];
            let target = TeamTarget::Cell {
                x: goal.0 as i16,
                y: goal.1 as i16,
            };
            let member = {
                let team = sim
                    .team_script_vm_mut()
                    .vm_mut()
                    .teams
                    .get_mut(&id)
                    .unwrap();
                team.focus = Some(target);
                team.mission_target = Some(target);
                team.reforming = false;
                team.members[0].id
            };
            sim.entities_mut_for_test()
                .mission_mut_for_test(member)
                .unwrap()
                .set_current_for_test(MissionId::from_known(MissionType::Move), 0);
            sim.entities_mut_for_test()
                .get_mut(member)
                .unwrap()
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(goal.0, goal.1)));
            sim.batch_target_scans();
            set_own_turn(&mut sim, id, |_| true);
            (sim, id, member)
        };
        for (goal, underway) in [((24, 22), true), ((8, 8), false)] {
            let case = format!("goal {goal:?}");
            let (mut fast, id, member) = marching(goal);
            let (mut full, ..) = marching(goal);
            let plan = update_team(&mut fast, &rules, id, |_, _| {});
            assert_eq!(
                plan.map(|plan| plan.steady),
                underway.then_some(Steady::Holds),
                "{case}"
            );
            full_update(&mut full, &rules, id);
            assert_same_update(&fast, &full, id, &[member], &case);
            assert_eq!(
                fast.team_script_vm().vm().teams[&id].advance_pending,
                !underway,
                "{case}"
            );
        }
    }

    /// A steady plan holds only while what it was found from does. A member
    /// written after the pass began, or an update the pass cannot follow,
    /// sends the team through the full update; a write to the target or to
    /// the houses keeps the plan but has the leader's legality check asked
    /// again. Either way the update ends as the full one does.
    #[test]
    fn a_steady_plan_falls_back_once_an_earlier_update_changes_what_it_read() {
        use crate::sim::team_script_vm::actions::team_attack_check_due;

        // What an earlier update in the pass changes.
        #[derive(Clone, Copy, Debug)]
        enum Change {
            Member,
            Target,
            Houses,
            Unfollowed,
        }
        let rules = armed_rules();
        let scene = || {
            let (mut sim, id, member, enemy) = attacking_team(&rules, "SOLDIER", 1);
            set_own_turn(&mut sim, id, |frame| team_attack_check_due(true, frame, id));
            (sim, id, member, enemy)
        };
        for change in [
            Change::Member,
            Change::Target,
            Change::Houses,
            Change::Unfollowed,
        ] {
            let case = format!("{change:?}");
            let holds = matches!(change, Change::Target | Change::Houses);
            let (mut sim, id, member, enemy) = scene();
            let owner = sim.team_script_vm().vm().teams[&id].owner;
            let make = move |sim: &mut Simulation, prep: &mut TeamPassPrep| match change {
                Change::Member => assert!(sim.entities_mut_for_test().get_mut(member).is_some()),
                Change::Target => assert!(sim.entities_mut_for_test().get_mut(enemy).is_some()),
                Change::Houses => assert!(sim.houses_mut_for_test().get_mut(&owner).is_some()),
                Change::Unfollowed => prep.invalidate(),
            };
            // The plan and its answer before the change and after it.
            let dummy = sim.effective_shared_cell_dummy();
            let mut prep = sim.plan_team_patrols(&rules, None, |world, reads| {
                prepare_live_teams(&world.team_prep_view(&rules, &dummy), reads)
            });
            let at = (0..prep.turn_count())
                .find(|&at| prep.team_at(at) == Some(id))
                .expect("the team is in the pass");
            let plan_now = |prep: &TeamPassPrep, sim: &Simulation| {
                prep.steady_plan(
                    at,
                    id,
                    sim.team_script_vm().vm(),
                    sim.entities(),
                    sim.occupancy(),
                    sim.raw_cell_occupation(),
                    sim.session().binary_frame(),
                )
            };
            let Some(Steady::Check(check)) = plan_now(&prep, &sim).map(|plan| plan.steady) else {
                panic!("{case}: the attack holds with its check due");
            };
            let answer_now = |prep: &TeamPassPrep, sim: &Simulation| {
                prep.planned_refusal(
                    check,
                    sim.entities(),
                    sim.houses(),
                    sim.house_alliances(),
                    sim.resolved_terrain(),
                    sim.overlay_grid(),
                    sim.active_wave_links(),
                )
            };
            assert_eq!(answer_now(&prep, &sim), Some(true), "{case}");
            make(&mut sim, &mut prep);
            assert_eq!(plan_now(&prep, &sim).is_some(), holds, "{case}");
            if holds {
                assert_eq!(answer_now(&prep, &sim), None, "{case}: asked again");
            }
            // The update after the change.
            let (mut fast, ..) = scene();
            let (mut full, ..) = scene();
            let plan = update_team(&mut fast, &rules, id, make);
            assert_eq!(plan.is_some(), holds, "{case}");
            update_team(&mut full, &rules, id, |sim, prep| {
                make(sim, prep);
                prep.invalidate();
            });
            assert_same_update(&fast, &full, id, &[member, enemy], &case);
            assert!(fast.team_script_vm().vm().teams[&id].retarget, "{case}");
        }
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
