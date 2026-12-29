// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Workers plan moves and cell claims from an immutable view.
//! [`MovementScratch::commit`] publishes local poses and orders the
//! remaining movement callbacks. The firing pass samples the final motion.
//!
//! ## Dependency rules
//! - Part of `sim/movement/`; takes only narrow component/map borrows and never
//!   names `Simulation`.
//! - Every parallel cell query executes inside `SharedCellDummy::detached_stamps`;
//!   any item that stamps the fallback Dummy falls back to `MovePlan::Deferred`
//!   so the simulation thread stamps the canonical Dummy in deterministic order.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid, SharedCellDummy};
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_kernel::{
    self, CellQueryPoint, INFANTRY_OCCUPATION_OBJECT_BIT, INFANTRY_OCCUPATION_VEHICLE_BIT,
};
use crate::sim::components::{DriveCoord, FootPathRuntime, NavTargetRef, Position, TrackProgress};
use crate::sim::entity_store::{EntitySlot, EntityStore, GroundPoseMut, GroundSteps, HotStatus};
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::infantry;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::movement::facing_class::FacingClass;
use crate::sim::movement::foot_path::{coord_cell, precheck_for_actor};
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::movement_bridge::BridgeStateUpdate;
use crate::sim::movement::path_batch::{
    PathBatch, WaitingRequest, batched_code2_urgency, claim_and_take_ready_batched_route,
    code2_ladder_destination, deferred_path_request, peek_ready_batched_route,
    register_deferred_path_search_at,
};
use crate::sim::movement::track_fresh_dispatch::{
    FreshDispatch, FreshStage, coerce_entry_code, dispatch_entry, normalize_second_direction,
};
use crate::sim::movement::track_process::{TrackFamily, TrackPayment, TrackProcess};
use crate::sim::occupancy::{
    CellListInsertion, HiddenOccupationGrid, OccupancyGrid, RawCellKey, RawCellOccupationGrid,
    VEHICLE_OCCUPATION_BIT, infantry_raw_occupation_mask,
};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::world::EntryReadContext;
use crate::sim::world::entity_object_type;
#[cfg(all(test, tests_sim_combat_d_z))]
use crate::sim::world::{MoveSoundPlan, PostMovePlan};
use crate::util::direction::TUBE_STEP_DIRECTION;
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO, SimFixed};
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS;
use crate::util::lookup_hash::LookupSet;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use vera20k_sim_world::sim::movement::TrackMotion;

/// One live, awake, non-tube Foot scheduled for the parallel movement phase.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MoveCandidate {
    pub(crate) id: u64,
    pub(crate) slot: EntitySlot,
    pub(crate) entered_quiet: bool,
    outcome: Motion,
}

/// The movement pass hands the result to the body and firing stages in
/// the same row. Only a skipped step can still have a firing turn without
/// having advanced a movement clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    Admitted,
    Skipped,
    Ended,
}

const _: () = assert!(size_of::<MoveCandidate>() <= 24);

impl MoveCandidate {
    pub(crate) fn new(id: u64, slot: EntitySlot, entered_quiet: bool) -> Self {
        Self {
            id,
            slot,
            entered_quiet,
            outcome: Motion::Admitted,
        }
    }

    pub(crate) fn finish(&mut self, admitted: bool, ended: bool) {
        self.outcome = if ended {
            Motion::Ended
        } else if admitted {
            Motion::Admitted
        } else {
            Motion::Skipped
        };
    }

    pub(crate) fn admitted(self) -> bool {
        self.outcome == Motion::Admitted
    }

    pub(crate) fn ended(self) -> bool {
        self.outcome == Motion::Ended
    }
}

/// Read-only narrow-component view consumed by [`MovementScratch::plan`].
pub(crate) struct ParallelMoveView<'a> {
    pub(crate) spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    pub(crate) entry: EntryReadContext<'a>,
    pub(crate) path_grid: Option<&'a PathGrid>,
    pub(crate) zone_grid: Option<&'a ZoneGrid>,
    pub(crate) path_batch: Option<&'a PathBatch>,
    pub(crate) terrain_speed_config: TerrainSpeedConfig,
    pub(crate) playfield_size_height: Option<i32>,
    pub(crate) module_motion_active: bool,
    pub(crate) module_path_found_active: bool,
    pub(crate) structure_navigation_cells: &'a crate::sim::world::StructureNavigationCells,
    pub(crate) dummy: &'a SharedCellDummy,
}

impl ParallelMoveView<'_> {
    fn defer(
        &self,
        slot: EntitySlot,
        entity: &GameEntity,
        request: WaitingRequest,
        installing: bool,
    ) -> Option<WaitingRequest> {
        deferred_path_request(
            self.path_batch,
            self.entry.terrain,
            self.entry.overlays,
            entity,
            Some(slot),
            request,
            installing,
        )
    }

    #[inline]
    fn cell_recalc_clean(&self, cell: (u16, u16)) -> bool {
        let Some(terrain) = self.entry.terrain else {
            return false;
        };
        let Some(overlays) = self.entry.overlays else {
            return true;
        };
        crate::sim::world::track_cell_recalc_is_clean(
            self.entry.playfield_bounds,
            self.zone_grid,
            self.path_grid,
            self.structure_navigation_cells,
            terrain,
            overlays,
            self.entry.rules.overlay_registry(),
            cell,
        )
    }
}

/// Pure single-cell boundary crossing computed in parallel for an active
/// Drive/Ship track step and committed directly into `OccupancyGrid`.
#[derive(Debug, Clone, Copy)]
struct TrackCellCrossing {
    old_cell: (u16, u16),
    old_layer: MovementLayer,
    new_cell: (u16, u16),
    new_layer: MovementLayer,
    bridge_update: BridgeStateUpdate,
}

/// Which precomputed `path_batch` route commit semantics to apply before a pure
/// movement update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatchedPathInstall {
    /// NoQueue / RetryRecursion / StraightReentry route: installs directions,
    /// rebases, sets movement timer to `(frame, 0)`, and reloads retries.
    FreshRoute,
    /// Code2Ladder route: installs directions and rebases; caller writes the
    /// final path clock (which carries `PathDelay`).
    Code2Route,
}

/// One first-step refusal. The actor can wait for the movement timer,
/// join the route queue or take a ready detour. A fresh route can be
/// installed and immediately meet a new blockage on its first step.
#[derive(Clone, Copy, Debug, Default)]
struct BlockedRoute {
    clock: FootPathRuntime,
    install: Option<BatchedPathInstall>,
    wait: Option<WaitingRequest>,
}

impl BlockedRoute {
    fn start(view: &ParallelMoveView<'_>, actor: &GameEntity, fresh: bool) -> (Self, Option<u8>) {
        let frame = view.entry.session.binary_frame();
        let mut clock = *actor.navigation.path_runtime();
        if fresh {
            clock.start_movement(frame, 0);
            clock.reload_retries();
        }
        let urgency =
            clock.blocked_search(frame, view.entry.rules.general.blockage_path_delay_ticks);
        (
            Self {
                clock,
                install: fresh.then_some(BatchedPathInstall::FreshRoute),
                wait: None,
            },
            urgency,
        )
    }

    /// Leave redirects, hooks and empty answers to the ordered visit.
    fn detour(
        &mut self,
        view: &ParallelMoveView<'_>,
        slot: EntitySlot,
        actor: &GameEntity,
        urgency: u8,
    ) -> bool {
        let request = WaitingRequest::Code2Ladder { urgency };
        self.wait = view.defer(slot, actor, request, self.install.is_some());
        if self.wait.is_some() {
            return true;
        }
        let id = actor.stable_id();
        if self.install.is_some()
            || !code2_ladder_destination(actor)
                .and_then(|dest| {
                    peek_unredirected_batched_route(
                        view,
                        id,
                        slot,
                        actor,
                        dest,
                        batched_code2_urgency(view.path_batch, id, urgency),
                    )
                })
                .is_some_and(|(_, directions)| matches!(directions.first(), Some(0..=7)))
        {
            return false;
        }
        self.clock.start_movement(
            view.entry.session.binary_frame(),
            view.entry.rules.general.path_delay_ticks(),
        );
        self.install = Some(BatchedPathInstall::Code2Route);
        true
    }

    fn retire_track(self) -> bool {
        self.install != Some(BatchedPathInstall::Code2Route)
    }

    fn unchanged(self, actor: &GameEntity) -> bool {
        self.install.is_none() && self.clock == *actor.navigation.path_runtime()
    }
}

/// Output of parallel movement computation for one [`MoveCandidate`].
#[derive(Debug, Clone)]
enum MovePlan {
    /// Foot failed locomotor admission (dead, limbo, sinking, falling, no loco).
    NotAdmitted,
    /// Handled purely without exclusive world callbacks.
    Pure { slot: EntitySlot, update: PureMove },
    /// The worker reached a world callback with no prior cell writes.
    Arrival(Arrival),
    /// Needs exclusive world execution (`process_active_locomotor`).
    Deferred,
}

/// The world still visits completions in movement order. An earlier
/// callback can stop an actor, transfer it or change its speed inputs.
/// Until validation, the live actor retains its entire starting state.
#[derive(Debug, Clone)]
pub(crate) enum Arrival {
    Walk(DriveCoord),
    Track(Box<TrackEnd>),
}

#[derive(Debug, Clone)]
pub(crate) struct TrackEnd {
    step: TrackStep,
    fresh: i32,
    bonus: NativeF32Bits,
}

impl TrackEnd {
    /// A house also records threat and discovery during earlier arrivals.
    /// Of this actor's own inputs, only its speed bonus can still change
    /// the prepared step. A column limit in it keeps the pace the vehicles
    /// ahead had when the phase began.
    pub(crate) fn speed_current(
        &self,
        actor: &GameEntity,
        houses: &Houses,
        interner: &StringInterner,
        rules: &RuleSet,
    ) -> bool {
        let object = interner.object_type(actor.type_ref(), rules);
        self.bonus == super::foot_speed::owner_speed_bonus(houses, actor, object)
    }

    /// Apply only the local portion. The arrival itself is still unpaid.
    pub(crate) fn apply(&self, pose: GroundPoseMut<'_>) -> (TrackFamily, i32, u32) {
        self.step.apply_motion(pose, None);
        (self.step.family, self.fresh, self.step.moved_steps)
    }
}

/// Motion and reservation changes for either a first step or a continuing one.
#[derive(Debug, Clone, Copy)]
struct TrackStep {
    family: TrackFamily,
    slope: Option<u8>,
    new_pos: Position,
    new_facing: FacingClass,
    new_target: Option<NativeF64Bits>,
    new_applied_bits: Option<u64>,
    new_progress: TrackProgress,
    moved_steps: u32,
    unmark_start: Option<((u16, u16), MovementLayer)>,
    unmark_handoff: Option<((u16, u16), MovementLayer)>,
    crossing: Option<TrackCellCrossing>,
}

/// Only the first step of a segment claims cells and consumes directions.
#[derive(Debug, Clone, Copy)]
struct TrackStart {
    latch: Option<bool>,
    bridge_mismatch: bool,
    drive_straight: bool,
    accepted_head: DriveCoord,
    accepted_cell: (i16, i16),
    claim_plane: ((u16, u16), MovementLayer),
    handoff_plane: Option<((u16, u16), MovementLayer)>,
    corner_cell: Option<((u16, u16), MovementLayer)>,
    consumed: u8,
    install_batched_path: bool,
}

/// A vehicle that does not take a step keeps its turn latch and speed
/// update together. Only a stop after the movement gates spends residual
/// distance. A newly admitted route can stop at a door or turn the hull.
#[derive(Clone, Copy, Debug)]
enum TrackStop {
    Idle,
    Waiting(Option<WaitingRequest>),
    Fresh {
        bridge_mismatch: bool,
        install_batched_path: bool,
        turn: Option<u16>,
    },
}

impl TrackStop {
    fn pose(
        self,
        family: TrackFamily,
        slope: Option<u8>,
        latch: Option<bool>,
        has_residual: bool,
        rest_speed_zero: bool,
    ) -> PureMove {
        PureMove::TrackTail {
            family,
            slope,
            latch,
            clear_residual: has_residual && !matches!(self, Self::Idle),
            rest_speed_zero,
            stop: self,
        }
    }
}

/// Exact disjoint per-entity state update produced by parallel movement compute.
#[derive(Debug, Clone)]
enum PureMove {
    /// Admitted, no component mutations required.
    NoOp,
    /// Locomotor resting fast path (counts toward `idle_sleep.locomotor`).
    RestingSlope { slope: Option<u8> },
    /// Idle Walk tail (`walk_step::finish_idle`).
    WalkIdle { write: bool },
    /// Walk no-queue timer wait (`clear_walk_doing`).
    WalkClearDoing { write: bool },
    /// Walk no-queue batched path deferral (`clear_walk_doing` + register).
    /// Each deferral carries the request [`deferred_path_request`] answered,
    /// which the commit pushes as it is.
    WalkNoQueueDeferPath {
        write_clear_doing: bool,
        request: WaitingRequest,
    },
    /// Walk webbed stop (`stop_movement_animation` + `clear_scold_latch`).
    WalkWebbed,
    /// Walk same-cell paid step (`walk_step::advance_pure`).
    WalkSameCell {
        new_pos: Position,
        new_facing: FacingClass,
    },
    /// Walk pure cross-cell paid step (`run_walk_boundary` without PerCell).
    WalkCrossCell {
        old_cell: (u16, u16),
        old_layer: MovementLayer,
        new_cell: (u16, u16),
        new_layer: MovementLayer,
        new_pos: Position,
        new_facing: FacingClass,
        bridge_update: BridgeStateUpdate,
        new_sub_cell: u8,
    },
    /// The head remains blocked and every field the rejection would write
    /// already has its final value. A path request still gets its turn.
    BlockedWait { defer_path: Option<WaitingRequest> },
    /// Walk fresh-head admission refused with code 2 (blocked delay / batched repath).
    WalkBlockedCode2 {
        bridge_mismatch: bool,
        route: BlockedRoute,
        write_clear_doing: bool,
    },
    /// Walk fresh-head admission refused with code 4/5/6/7 on an allowable retry:
    /// stops animation, clears doing/path head/step head, expires movement timer,
    /// and registers a batched retry recursion.
    WalkFreshRetry {
        bridge_mismatch: bool,
        install_batched_path: bool,
        defer_path: WaitingRequest,
    },
    /// Walk fresh-head admission accepted (code 0, deterministic subcell with no RNG)
    /// pending commit-time raw-subcell conflict validation.
    WalkFreshAccept {
        bridge_mismatch: bool,
        clear_cell: (u16, u16),
        clear_layer: MovementLayer,
        clear_mask: u8,
        head: DriveCoord,
        head_cell: (u16, u16),
        head_layer: MovementLayer,
        subcell_mask: u8,
        owner: InternedId,
        install_batched_path: bool,
    },
    /// Only steps with world work need to be held for ordered publication.
    Track {
        step: Box<TrackStep>,
        start: Option<TrackStart>,
    },
    TrackTail {
        family: TrackFamily,
        slope: Option<u8>,
        latch: Option<bool>,
        clear_residual: bool,
        rest_speed_zero: bool,
        stop: TrackStop,
    },
    /// Drive/Ship outer Process reissued its locomotor destination from NavCom
    /// while stopped with an empty queue, then returned via the rest tail.
    TrackSetDest {
        family: TrackFamily,
        slope: Option<u8>,
        latch: Option<bool>,
        destination: Option<DriveCoord>,
        rest_speed_zero: bool,
    },
    /// Drive/Ship fresh arm refused with code 2 (blocked delay / batched repath).
    TrackBlockedCode2 {
        family: TrackFamily,
        slope: Option<u8>,
        latch: Option<bool>,
        bridge_mismatch: bool,
        route: BlockedRoute,
    },
    /// Drive/Ship fresh arm refused with a retryable first- or second-stage code
    /// whose recursive no-queue path search defers into `path_batch` or waits on
    /// its movement timer.
    TrackFreshRetry {
        family: TrackFamily,
        slope: Option<u8>,
        latch: Option<bool>,
        bridge_mismatch: bool,
        install_batched_path: bool,
        clear_track_head: bool,
        expire_timer: bool,
        retire_selector: bool,
        select_turn_index: Option<u8>,
        drive_straight: Option<bool>,
        fresh_target: Option<NativeF64Bits>,
        defer_path: Option<WaitingRequest>,
    },
}

mod stream;
use stream::{Action, Decision, WIDTH};

/// The original immediate native pose publication. Both the ordinary
/// movement commit and the regional reference invoke this same kernel.
/// It cannot publish a cell claim, a path request or a world callback.
fn publish_local_pose(
    entities: &mut EntityStore, slot: EntitySlot, id: u64,
    step: &stream::GroundUpdate, binary_frame: u32,
) -> bool {
    let apply=|actor:&mut GameEntity,mut hot:crate::sim::entity_store::MovementHotMut<'_>| {
        step.apply(GroundPoseMut::borrow(actor, hot.body_facing_mut()), binary_frame);
    };
    if entities.regional_storage_enabled() {
        let Some(address)=entities.regional_address(id) else {return false;};
        entities.with_regional_movement(address,address.region(),true,apply).is_some()
    } else {
        entities.edit_movement(slot,id,true,apply).is_some()
    }
}

/// Ordered commits ahead of the current one whose mover record is prefetched.
const COMMIT_AHEAD: usize = 4;

/// Workers fill separate pages. The commit owns all reservations and
/// publishes the movement order. No caller edits either stream.
#[derive(Default)]
pub(crate) struct MovementScratch {
    pages: Vec<stream::Page>,
    deferred: Vec<usize>,
    ground_edits: Vec<u32>,
    claimed_vehicle_cells: LookupSet<(u16, u16)>,
}

/// A real native pose plan bound to its original candidate order and
/// directory. It is single-use; only the coordinator may carry it across
/// a quiescent ownership transition. No source mutation is allowed between
/// prepare and consuming that source into RegionEntityOwners.
pub(crate) struct RegionalPosePlan {
    scratch: MovementScratch,
    candidates: Vec<MoveCandidate>,
    directory: crate::sim::world::spatial_contract::OwnerDirectory,
    binary_frame: u32,
}

impl RegionalPosePlan {
    pub(crate) fn prepare(
        view: &ParallelMoveView<'_>, candidates: &[MoveCandidate],
        directory: &crate::sim::world::spatial_contract::OwnerDirectory,
        binary_frame: u32,
    ) -> Result<Self, crate::sim::world::spatial_contract::ContractError> {
        use crate::sim::world::spatial_contract::ContractError;
        let mut seen = std::collections::BTreeSet::new();
        for candidate in candidates {
            if !seen.insert(candidate.id) { return Err(ContractError::DuplicateActor); }
            if directory.owner(candidate.id).is_none()
                || view.entry.entities.slot_of(candidate.id) != Some(candidate.slot)
            { return Err(ContractError::WrongWorkset); }
        }
        let mut scratch = MovementScratch::default();
        scratch.plan(view, candidates);
        Ok(Self { scratch, candidates: candidates.to_vec(),
            directory: directory.clone(), binary_frame })
    }

    /// Serial mixed local/clean-walk reference. The occupancy grid remains
    /// with the coordinator. No global slot-based reads may run while the
    /// source store is split; preexisting hints are retired, and new crossing
    /// entries carry no unqualified regional slot.
    pub(crate) fn commit_walk_regions(
        self, owners: &mut crate::sim::world::spatial_entity_owners::RegionEntityOwners,
        occupancy: &mut OccupancyGrid,
        hidden: &HiddenOccupationGrid,
    ) -> Result<(usize,usize), crate::sim::world::spatial_contract::ContractError> {
        use crate::sim::world::spatial_contract::ContractError;
        if owners.directory() != &self.directory { return Err(ContractError::WrongStamp); }
        self.scratch.commit_local_and_walk_regions(
            owners, occupancy, hidden, self.binary_frame, &self.candidates)
    }

    pub(crate) fn commit(
        self, owners: &mut crate::sim::world::spatial_entity_owners::RegionEntityOwners,
    ) -> Result<usize, crate::sim::world::spatial_contract::ContractError> {
        use crate::sim::world::spatial_contract::ContractError;
        if owners.directory() != &self.directory { return Err(ContractError::WrongStamp); }
        self.scratch.commit_pose_only_regions(owners, self.directory.epoch(),
            self.binary_frame, &self.candidates, false).map(|r|r.writes)
    }

    pub(crate) fn commit_parallel(
        self, owners: &mut crate::sim::world::spatial_entity_owners::RegionEntityOwners,
    ) -> Result<crate::sim::world::spatial_entity_owners::RegionalLocalReport,
        crate::sim::world::spatial_contract::ContractError> {
        use crate::sim::world::spatial_contract::ContractError;
        if owners.directory() != &self.directory {return Err(ContractError::WrongStamp);}
        self.scratch.commit_pose_only_regions(owners,self.directory.epoch(),
            self.binary_frame,&self.candidates,true)
    }
}

#[derive(Clone,Copy)]
enum ClosedWalkWrite<'a> {
    Local(&'a stream::GroundUpdate),
    Crossing(&'a PureMove),
}

/// A deliberately narrow executable closure, computed from the current
/// native admitted actions and actual source/destination cells, not from
/// the observational dependency graph. No write before whole-set
/// validation. Refusal falls back to the original ordered path.
fn try_commit_closed_walk_phase(
    pages:&[stream::Page],entities:&mut EntityStore,occupancy:&mut OccupancyGrid,
    hidden:&HiddenOccupationGrid,binary_frame:u32,candidates:&mut [MoveCandidate],
    rests:&mut u64,
)->Option<()> {
    let parallel=entities.regional_movement_parallel()?;
    if occupancy.regional_summary().is_none()
        || !pages.iter().any(|p|p.ordered.iter().any(|(_,update)|
            matches!(update,PureMove::WalkCrossCell{..}))) {return None;}
    let mut seen=std::collections::BTreeSet::new();
    let mut all_ids=std::collections::BTreeSet::new();
    if !candidates.iter().all(|c|all_ids.insert(c.id)){return None;}
    let mut writes=Vec::new();
    let mut actor_edits=Vec::new();
    let mut claims=Vec::new();
    let mut local_cells=Vec::new();
    let mut skipped=Vec::new();
    let mut cross_region=0usize;
    for (page_idx,page) in pages.iter().enumerate() {
        for &action in &page.actions {
            let offset=match action {
                Action::NotAdmitted(offset)|Action::Local(offset,_)|Action::Ordered(offset,_)=>offset,
                _=>return None,
            };
            let idx=page_idx*WIDTH+usize::from(offset);
            let candidate=*candidates.get(idx)?;
            if !seen.insert(idx){return None;}
            if matches!(action,Action::NotAdmitted(_)){
                skipped.push(idx);continue;
            }
            if entities.slot_of(candidate.id)!=Some(candidate.slot){return None;}
            let address=entities.regional_address(candidate.id)?;
            let actor=entities.get(candidate.id)?;
            let pos=(actor.position.rx(),actor.position.ry());
            let (write,preserve)=match action {
                Action::Local(_,i)=>{
                    // Use only the already classified native pose kernel.
                    // UnmarkLocal and separate Wait entries were refused.
                    let step=page.local.get(usize::from(i))?;
                    local_cells.push(pos);
                    (ClosedWalkWrite::Local(step),true)
                }
                Action::Ordered(_,i)=>{
                    let (slot,update)=page.ordered.get(usize::from(i))?;
                    if *slot!=candidate.slot{return None;}
                    let &PureMove::WalkCrossCell{old_cell,old_layer,new_cell,new_layer,
                        new_pos,new_sub_cell,..}=update else {return None;};
                    if old_cell!=pos || (new_pos.rx(),new_pos.ry())!=new_cell {return None;}
                    let source=occupancy.regional_cell_owner(old_cell)?;
                    let destination=occupancy.regional_cell_owner(new_cell)?;
                    cross_region+=usize::from(source!=destination);
                    claims.push(crate::sim::occupancy::ClosedWalkCell{
                        actor:candidate.id,slot:candidate.slot,old_cell,old_layer,new_cell,new_layer,
                        sub_cell:Some(new_sub_cell),
                    });
                    (ClosedWalkWrite::Crossing(update),
                        hidden.entry_count()==0 || hidden.count(new_cell.0,new_cell.1)==0)
                }
                _=>unreachable!(),
            };
            actor_edits.push((address,preserve,writes.len()));
            writes.push(write);
        }
    }
    // No authorization from an empty observed dependency graph. The
    // actual cell set must be complete, unique and still match occupancy.
    if !occupancy.closed_walk_cells_valid(&claims){return None;}
    let mut crossing_cells=std::collections::BTreeSet::new();
    for claim in &claims {crossing_cells.insert(claim.old_cell);crossing_cells.insert(claim.new_cell);}
    if local_cells.iter().any(|cell|crossing_cells.contains(cell)){return None;}
    let actor=entities.publish_regional_movement_batch(&actor_edits,|entity,mut hot,payload|{
        match writes[payload] {
            ClosedWalkWrite::Local(step)=>step.apply(GroundPoseMut::borrow(entity,hot.body_facing_mut()),binary_frame),
            ClosedWalkWrite::Crossing(update)=>apply_walk_crossing_actor(entity,hot,update),
        }
    })?;
    // The actor-only kernels cannot alter the actual CellMap. No native
    // observer, callback, RNG or other phase runs before the cell barrier.
    // A failed invariant here is fail-stop, never a partial fallback.
    let cell=occupancy.publish_closed_walk_cells_with_cohorts(&claims,parallel,entities.regional_cohort_schedule_mut())
        .expect("preflighted closed walk cell workset");
    for idx in skipped {candidates[idx].outcome=Motion::Skipped;}
    for page in pages {*rests+=u64::from(page.rests);}
    entities.record_closed_walk_publication(claims.len(),cross_region,actor,cell);
    Some(())
}


#[derive(Clone,Copy)]
enum ClosedTrackWrite<'a> {
    Local(&'a stream::GroundUpdate),
    Track(&'a TrackStep,Option<&'a TrackStart>),
    Walk(&'a PureMove),
    ReadyTail(&'a PureMove),
}

/// Current native unified movement admission and publication, not a future path
/// lease. No arbitrary world callback can run in the three barriers.
#[cfg(test)]
fn try_commit_closed_track_phase(
    pages:&[stream::Page],entities:&mut EntityStore,occupancy:&mut OccupancyGrid,
    hidden:&HiddenOccupationGrid,raw:&mut RawCellOccupationGrid,
    ares_form:bool,binary_frame:u32,candidates:&mut [MoveCandidate],rests:&mut u64,
)->Option<()> {
    try_commit_closed_route_phase(pages,entities,occupancy,hidden,raw,&mut None,
        ares_form,binary_frame,candidates,rests)
}

fn try_commit_closed_route_phase(
    pages:&[stream::Page],entities:&mut EntityStore,occupancy:&mut OccupancyGrid,
    hidden:&HiddenOccupationGrid,raw:&mut RawCellOccupationGrid,
    path_batch:&mut Option<PathBatch>,ares_form:bool,binary_frame:u32,candidates:&mut [MoveCandidate],rests:&mut u64,
)->Option<()> {
    use crate::sim::occupancy::{ClosedMovementCellEdit,ClosedTrackRawEdit,ClosedWalkCell};
    let parallel=entities.regional_movement_parallel()?;
    if occupancy.regional_summary().is_none() || raw.regional_summary().is_none()
        || !pages.iter().any(|p|p.ordered.iter().any(|(_,u)|matches!(u,
            PureMove::Track{..} | PureMove::TrackTail {
                stop: TrackStop::Fresh { install_batched_path: true, .. }, ..
            }))
            || p.actions.iter().any(|a|matches!(a,Action::UnmarkLocal(..)))) {
        return None;
    }
    let mut all_ids=std::collections::BTreeSet::new();
    if !candidates.iter().all(|c|all_ids.insert(c.id)){return None;}
    let mut seen=std::collections::BTreeSet::new();
    let mut cell_actors=std::collections::BTreeMap::new();
    let mut claim_cell=|cell,id| {
        if let Some(old)=cell_actors.insert(cell,id) {old==id} else {true}
    };
    let mut writes=Vec::new();
    let mut actor_edits=Vec::new();
    let mut suspends=Vec::new();
    let mut before=Vec::new();
    let mut walks=0usize;
    let mut unmarks=0usize;
    let mut crossings=0usize;
    let mut cell_edits=Vec::new();
    let mut raw_edits=Vec::new();
    let mut skipped=Vec::new();
    let mut starts=0usize;
    let mut route_ids=Vec::new();
    let mut route_payloads=Vec::new();
    let mut route_tails=0usize;
    let mut seam=0usize;
    let mut tracks=0usize;
    for (page_idx,page) in pages.iter().enumerate() {
        for &action in &page.actions {
            let offset=match action {
                Action::NotAdmitted(offset)|Action::Local(offset,_)|Action::UnmarkLocal(offset,_)|Action::Ordered(offset,_)=>offset,
                _=>return None,
            };
            let idx=page_idx*WIDTH+usize::from(offset);
            let c=*candidates.get(idx)?;
            if !seen.insert(idx){return None;}
            if matches!(action,Action::NotAdmitted(_)){skipped.push(idx);continue;}
            if entities.slot_of(c.id)!=Some(c.slot){return None;}
            let address=entities.regional_address(c.id)?;
            let actor=entities.get(c.id)?;
            let pos=(actor.position.rx(),actor.position.ry());
            if !claim_cell(pos,c.id){return None;}
            let (write,preserve,suspend)=match action {
                Action::Local(_,i)=>{
                    let step=page.local.get(usize::from(i))?;
                    (ClosedTrackWrite::Local(step),true,false)
                }
                Action::UnmarkLocal(_,i)=>{
                    let update=page.local.get(usize::from(i))?;
                    let stream::GroundUpdate::Track(step)=update else {return None;};
                    if step.crossing.is_some() || step.slope.is_some()
                        || (step.new_pos.rx(),step.new_pos.ry())!=pos
                        || (step.unmark_start.is_none() && step.unmark_handoff.is_none()) {
                        return None;
                    }
                    // Native UnmarkLocal clears only the explicitly
                    // named plane, even when the caller is Ares. It
                    // does not consume the retained alternate plane.
                    for (cell,layer) in step.unmark_start.into_iter().chain(step.unmark_handoff) {
                        if !claim_cell(cell,c.id){return None;}
                        raw_edits.push(ClosedTrackRawEdit{actor:c.id,cell,layer,put:false});
                    }
                    unmarks+=1;
                    (ClosedTrackWrite::Local(update),true,step.unmark_start.is_some())
                }
                Action::Ordered(_,i)=>{
                    let (slot,update)=page.ordered.get(usize::from(i))?;
                    if *slot!=c.slot{return None;}
                    if let &PureMove::WalkCrossCell{old_cell,old_layer,new_cell,new_layer,
                        new_pos,new_sub_cell,..}=update {
                        if old_cell!=pos || (new_pos.rx(),new_pos.ry())!=new_cell
                            || !claim_cell(new_cell,c.id){return None;}
                        let from=occupancy.regional_cell_owner(old_cell)?;
                        let to=occupancy.regional_cell_owner(new_cell)?;
                        seam+=usize::from(from!=to);
                        crossings+=1;
                        cell_edits.push(ClosedMovementCellEdit::Cross(ClosedWalkCell{actor:c.id,slot:c.slot,old_cell,old_layer,
                            new_cell,new_layer,sub_cell:Some(new_sub_cell)}));
                        walks+=1;
                        let preserve=hidden.entry_count()==0 || hidden.count(new_cell.0,new_cell.1)==0;
                        actor_edits.push((address,preserve,writes.len()));
                        writes.push(ClosedTrackWrite::Walk(update));
                        suspends.push(false);
                        before.push(false);
                        continue;
                    }
                    if let PureMove::TrackTail {
                        latch, stop: TrackStop::Fresh { install_batched_path: true, .. }, ..
                    } = update {
                        if !verify_turn_complete_empty(occupancy,entities,c.slot,c.id,*latch) {
                            return None;
                        }
                        if let Some(reorder)=closed_ready_route_source(entities,occupancy,path_batch.as_ref(),c.slot,c.id,pos)? {
                            cell_edits.push(ClosedMovementCellEdit::Reorder(reorder));
                        }
                        route_ids.push(c.id);
                        route_payloads.push(writes.len());
                        route_tails+=1;
                        actor_edits.push((address,true,writes.len()));
                        writes.push(ClosedTrackWrite::ReadyTail(update));
                        suspends.push(false);
                        before.push(false);
                        continue;
                    }
                    let PureMove::Track{step,start}=update else {return None;};
                    // Retain exact native raw receiver ordering, including
                    // the Ares retained plane.
                    let mut alt=actor.ares_alt_occupation();
                    if let Some(start)=start {
                        if !verify_turn_complete_empty(occupancy,entities,c.slot,c.id,start.latch) {
                            return None;
                        }
                        if start.install_batched_path {
                            if let Some(reorder)=closed_ready_route_source(entities,occupancy,
                                path_batch.as_ref(),c.slot,c.id,pos)? {
                                cell_edits.push(ClosedMovementCellEdit::Reorder(reorder));
                            }
                            route_ids.push(c.id);
                            route_payloads.push(writes.len());
                        }
                        for (at,layer) in [Some(start.claim_plane),start.handoff_plane,start.corner_cell]
                            .into_iter().flatten() {
                            if !claim_cell(at,c.id)
                                || raw.bits_at(RawCellKey::Real(at.0,at.1),layer)
                                    & (VEHICLE_OCCUPATION_BIT|0x1f)!=0 {return None;}
                        }
                        // Preserve native mark order: handoff before head.
                        for (cell,layer) in start.handoff_plane.into_iter().chain([start.claim_plane]){
                            raw_edits.push(ClosedTrackRawEdit{actor:c.id,cell,layer,put:true});
                            if ares_form {alt=Some(layer==MovementLayer::Bridge);}
                        }
                        starts+=1;
                    }
                    for (cell,layer) in step.unmark_start.into_iter().chain(step.unmark_handoff) {
                        if !claim_cell(cell,c.id) {return None;}
                        let on_deck=layer==MovementLayer::Bridge;
                        let (mut deck,mut ground)=(on_deck,!on_deck);
                        if ares_form && let Some(last)=alt.take() {
                            deck|=last;ground|=!last;
                        }
                        if deck {raw_edits.push(ClosedTrackRawEdit{actor:c.id,cell,layer:MovementLayer::Bridge,put:false});}
                        if ground {raw_edits.push(ClosedTrackRawEdit{actor:c.id,cell,layer:MovementLayer::Ground,put:false});}
                    }
                    let preserve=if let Some(cross)=step.crossing {
                        if cross.old_cell!=pos || (step.new_pos.rx(),step.new_pos.ry())!=cross.new_cell
                            || !claim_cell(cross.new_cell,c.id){return None;}
                        let from=occupancy.regional_cell_owner(cross.old_cell)?;
                        let to=occupancy.regional_cell_owner(cross.new_cell)?;
                        seam+=usize::from(from!=to);
                        crossings+=1;
                        cell_edits.push(ClosedMovementCellEdit::Cross(ClosedWalkCell{actor:c.id,slot:c.slot,old_cell:cross.old_cell,
                            old_layer:cross.old_layer,new_cell:cross.new_cell,new_layer:cross.new_layer,
                            sub_cell:actor.sub_cell()}));
                        hidden.entry_count()==0 || hidden.count(cross.new_cell.0,cross.new_cell.1)==0
                    } else {
                        if (step.new_pos.rx(),step.new_pos.ry())!=pos {return None;}
                        true
                    };
                    tracks+=1;
                    (ClosedTrackWrite::Track(step,start.as_ref()),preserve,step.unmark_start.is_some())
                }
                _=>unreachable!(),
            };
            actor_edits.push((address,preserve,writes.len()));
            writes.push(write);
            suspends.push(suspend);
            before.push(matches!(action,Action::UnmarkLocal(..)));
        }
    }
    if tracks+unmarks+route_tails==0 || (crossings==0 && raw_edits.is_empty() && route_tails==0)
        || !occupancy.closed_movement_cells_valid(&cell_edits)
        || !raw.closed_track_raw_valid(&raw_edits) {return None;}
    if !entities.regional_movement_batch_valid(&actor_edits){return None;}
    // All store grants and claims have now been validated. Take actual
    // ready answers canonically; no fallible admission after consumption.
    let taken=super::path_batch::claim_closed_ready_routes(path_batch,&route_ids)?;
    let routes:std::collections::BTreeMap<usize,Vec<i32>>=
        route_payloads.into_iter().zip(taken).collect();
    let marks=raw_edits.iter().filter(|e|e.put).count();
    let clears=raw_edits.len()-marks;
    let actor=entities.publish_regional_movement_batch_with_suspend_order(&actor_edits,&suspends,&before,|entity,mut hot,payload|{
        match writes[payload] {
            ClosedTrackWrite::Local(step)=>step.apply(GroundPoseMut::borrow(entity,hot.body_facing_mut()),binary_frame),
            ClosedTrackWrite::Walk(update)=>apply_walk_crossing_actor(entity,hot,update),
            ClosedTrackWrite::ReadyTail(update)=>{
                let PureMove::TrackTail {
                    slope, stop: TrackStop::Fresh { bridge_mismatch, .. }, ..
                } = update else { unreachable!("validated ready-route tail") };
                apply_ordered_track_pose(entity,hot,update,*slope,*bridge_mismatch,binary_frame,
                    |entity,_| apply_batched_route_actor(entity,routes.get(&payload)
                        .expect("claimed ready route"),binary_frame,BatchedPathInstall::FreshRoute));
            }
            ClosedTrackWrite::Track(step,start)=>{
                if let Some(sampled)=step.slope {
                    super::slope_transition::sample_process_entry(entity,hot.status().on_bridge(),sampled,binary_frame);
                }
                if let Some(start)=start {
                    if let Some(latch)=start.latch && let Some(loco)=entity.locomotor.as_mut() {
                        loco.store_track_turn_latched(step.family,latch);
                    }
                    if start.install_batched_path {
                        apply_batched_route_actor(entity,routes.get(&payload)
                            .expect("claimed ready route"),binary_frame,BatchedPathInstall::FreshRoute);
                    }
                    if start.bridge_mismatch {entity.seldom.runtime_bridge_transition.latch();}
                    entity.navigation.path_runtime_mut().clear_scold_latch();
                    entity.navigation.path_replay_mut().accept(start.accepted_cell,usize::from(start.consumed));
                    if ares_form {
                        for (_,layer) in start.handoff_plane.into_iter().chain([start.claim_plane]) {
                            entity.mark_ares_alt_occupation(layer==MovementLayer::Bridge);
                        }
                    }
                }
                if step.unmark_start.is_some() {
                    if ares_form {entity.take_ares_alt_occupation();}
                    entity.navigation.path_runtime_mut().clear_blockage();
                }
                step.apply_motion(GroundPoseMut::borrow(entity,hot.body_facing_mut()),start);
                if let Some(cross)=step.crossing {
                    super::movement_bridge::apply_bridge_layer_state(&mut entity.locomotor,
                        hot.on_bridge_mut(),cross.bridge_update);
                }
                if ares_form && step.unmark_handoff.is_some() {entity.take_ares_alt_occupation();}
            }
        }
    }).expect("preflighted movement grants");
    // All actor and raw/cell recipients were checked before the first
    // native dirty write. No observer sees intermediate state.
    let raw_report=if raw_edits.is_empty(){Default::default()}else{
        raw.publish_closed_track_raw_with_cohorts(&raw_edits,parallel,entities.regional_cohort_schedule_mut())
            .expect("preflighted track raw workset")
    };
    let (cell,reorder_report)=occupancy.publish_closed_movement_cells_with_cohorts(&cell_edits,parallel,entities.regional_cohort_schedule_mut())
        .expect("preflighted track and ready-route cell workset");
    for idx in skipped {candidates[idx].outcome=Motion::Skipped;}
    for page in pages {*rests+=u64::from(page.rests);}
    // Receipts describe completed publications, not merely admission.
    if !routes.is_empty() {
        entities.record_closed_ready_route_publication(routes.len(),route_tails,actor,cell,reorder_report);
    }
    if walks>0 || unmarks>0 {
        entities.record_unified_movement_publication(walks,tracks,unmarks,marks,clears,
            crossings,seam,actor,raw_report,cell);
    } else if tracks>0 {
        // Keep historical Track-only counters and their interpretation.
        entities.record_closed_track_publication(tracks,starts,marks,clears,crossings,seam,actor,raw_report,cell);
    }
    Some(())
}

impl MovementScratch {
    pub(crate) fn plan(&mut self, view: &ParallelMoveView<'_>, candidates: &[MoveCandidate]) {
        self.plan_configured(view, candidates, None);
    }

    pub(crate) fn plan_configured(
        &mut self, view: &ParallelMoveView<'_>, candidates: &[MoveCandidate],
        config: Option<crate::sim::world::spatial_compute::ComputeConfig>,
    ) -> Option<crate::sim::world::spatial_compute::PlanReport> {
        let compute = |idx: usize| {
            if let Some(ahead) = candidates.get(idx + 4) {
                view.entry.entities.warm_at_slot(ahead.slot);
            }
            let candidate = candidates[idx];
            // These vehicles need to see the cell just released by the
            // vehicle in front of them during the ordered movement commit.
            let in_file = view
                .path_batch
                .is_some_and(|batch| batch.in_file(candidate.id));
            compute_one_mover(view, candidate, in_file)
        };
        if let Some(config) = config {
            Some(self.build_spatial_into(candidates, view.dummy, config, view.entry.entities.regional_cohort_schedule(), |idx| {
                let c = candidates[idx];
                view.entry.entities.get_at_slot(c.slot, c.id).map(|(slot, actor)|
                    view.entry.entities.regional_owner_at(slot)
                        .unwrap_or_else(|| config.region(actor.position.rx(), actor.position.ry())))
            }, compute))
        } else {
            self.build_into(candidates, view.dummy, compute);
            None
        }
    }

    /// Publish poses, then order world callbacks and any conflicts found
    /// while claiming cells. The caller visits them through [`Self::deferred`].
    pub(crate) fn commit(
        &mut self,
        entities: &mut EntityStore,
        occupancy: &mut OccupancyGrid,
        hidden_occupation: &HiddenOccupationGrid,
        raw_cell_occupation: &mut RawCellOccupationGrid,
        path_batch: &mut Option<PathBatch>,
        locomotor_rests: &mut u64,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        overlay_grid: Option<&OverlayGrid>,
        ares_form: bool,
        binary_frame: u32,
        candidates: &mut [MoveCandidate],
    ) {
        if try_commit_closed_walk_phase(&self.pages,entities,occupancy,hidden_occupation,
            binary_frame,candidates,locomotor_rests).is_some()
            || try_commit_closed_route_phase(&self.pages,entities,occupancy,hidden_occupation,
                raw_cell_occupation,path_batch,ares_form,binary_frame,candidates,locomotor_rests).is_some() {
            self.deferred.clear();
            self.claimed_vehicle_cells.clear();
            if let Some(batch)=path_batch {
                batch.order_files(&mut self.deferred,|index|candidates[index].id);
            }
            return;
        }
        let Self {
            pages,
            deferred,
            ground_edits,
            claimed_vehicle_cells,
        } = self;
        let pure_local_phase=entities.regional_storage_enabled() && pages.iter().all(|page|
            page.actions.iter().all(|action| matches!(action,Action::Local(..)|Action::NotAdmitted(..))));
        let mut local = GroundSteps::for_batch(entities, candidates.len(), ground_edits,pure_local_phase);
        deferred.clear();
        claimed_vehicle_cells.clear();
        for (page_idx, page) in pages.iter().enumerate() {
            *locomotor_rests += u64::from(page.rests);
            let base = page_idx * WIDTH;
            for &action in &page.actions {
                match action {
                    Action::NotAdmitted(offset) => {
                        candidates[base + usize::from(offset)].outcome = Motion::Skipped;
                    }
                    Action::Deferred(offset) => {
                        let idx = base + usize::from(offset);
                        candidates[idx].outcome = Motion::Skipped;
                        deferred.push(idx);
                    }
                    Action::Wait(offset, request) => {
                        let candidate = candidates[base + usize::from(offset)];
                        register_deferred(
                            path_batch,
                            resolved_terrain,
                            overlay_grid,
                            entities,
                            candidate.slot,
                            candidate.id,
                            request,
                            request,
                        );
                    }
                    Action::Local(offset, local_idx) | Action::UnmarkLocal(offset, local_idx) => {
                        let candidate = candidates[base + usize::from(offset)];
                        if let Action::UnmarkLocal(..) = action {
                            let stream::GroundUpdate::Track(step) =
                                &page.local[usize::from(local_idx)]
                            else {
                                unreachable!("only tracks reserve these cells")
                            };
                            for (at, layer) in
                                step.unmark_start.into_iter().chain(step.unmark_handoff)
                            {
                                if layer == MovementLayer::Bridge {
                                    raw_cell_occupation.clear_deck(
                                        at.0,
                                        at.1,
                                        VEHICLE_OCCUPATION_BIT,
                                    );
                                } else {
                                    raw_cell_occupation.clear_ground(
                                        at.0,
                                        at.1,
                                        VEHICLE_OCCUPATION_BIT,
                                    );
                                }
                            }
                            if step.unmark_start.is_some() {
                                entities
                                    .suspend_foot_occupation_at_slot(candidate.slot, candidate.id);
                            }
                        }
                        if let Some(writes) = local.as_mut() {
                            writes.stage(
                                entities,
                                candidate.slot,
                                candidate.id,
                                Self::pack_local(page_idx, local_idx),
                            );
                        } else {
                            let step = &page.local[usize::from(local_idx)];
                            publish_local_pose(entities, candidate.slot, candidate.id, step, binary_frame);
                        }
                    }
                    Action::Ordered(offset, ordered_idx) => {
                        let ordered_pos = usize::from(ordered_idx);
                        if let Some(&(slot, _)) = page.ordered.get(ordered_pos + COMMIT_AHEAD) {
                            entities.warm_movement_at(slot);
                        }
                        let idx = base + usize::from(offset);
                        let candidate = &mut candidates[idx];
                        let (slot, update) = &page.ordered[ordered_pos];
                        if !apply_pure_one(
                            entities,
                            occupancy,
                            hidden_occupation,
                            raw_cell_occupation,
                            path_batch,
                            locomotor_rests,
                            claimed_vehicle_cells,
                            resolved_terrain,
                            overlay_grid,
                            ares_form,
                            binary_frame,
                            candidate.id,
                            *slot,
                            update,
                        ) {
                            candidate.outcome = Motion::Skipped;
                            deferred.push(idx);
                        }
                    }
                }
            }
        }
        if let Some(writes) = local {
            writes.publish(entities, |pose, packed| {
                Self::local_at(pages, packed).apply(pose, binary_frame);
            });
        }
        if let Some(batch) = path_batch {
            batch.order_files(deferred, |index| candidates[index].id);
        }
    }

    /// Execute the pose-only portion of a freshly planned native movement
    /// phase against physical owners, at the same quiescent planning boundary.
    ///
    /// This first extraction accepts ONLY a complete plan with no cell,
    /// occupancy, wait, deferred or ordered actions. Reject the whole plan
    /// before any write otherwise. The supplied candidates must be the exact
    /// ordered input to `plan`, and the stores must have just consumed the
    /// unchanged planning source. No interleaved world mutation is supported.
    /// Old source EntitySlots are never used for a regional write.
    ///
    /// This is a serial regional phase reference, not the full movement
    /// phase: planning still read the ordinary world before ownership split,
    /// and no running Simulation is re-entered with unrebound world caches.
    fn commit_pose_only_regions(
        self,
        owners: &mut crate::sim::world::spatial_entity_owners::RegionEntityOwners,
        epoch: crate::sim::world::spatial_contract::OwnershipEpoch,
        binary_frame: u32,
        candidates: &[MoveCandidate],
        parallel: bool,
    ) -> Result<crate::sim::world::spatial_entity_owners::RegionalLocalReport,
        crate::sim::world::spatial_contract::ContractError> {
        use crate::sim::world::spatial_contract::ContractError;
        use crate::sim::world::spatial_entity_owners::RegionalLocalReport;
        if owners.directory().epoch() != epoch { return Err(ContractError::WrongStamp); }
        if self.pages.len() != candidates.len().div_ceil(WIDTH) {
            return Err(ContractError::WrongWorkset);
        }
        let mut unique = std::collections::BTreeSet::new();
        for candidate in candidates {
            let region = owners.directory().owner(candidate.id).ok_or(ContractError::UnknownActor)?;
            if !unique.insert(candidate.id) { return Err(ContractError::DuplicateActor); }
            if !owners.region(region).is_some_and(|store| store.get(candidate.id).is_some()) {
                return Err(ContractError::UnknownActor);
            }
        }
        let mut planned = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        for (page_idx, page) in self.pages.iter().enumerate() {
            if !page.ordered.is_empty() || page.rests != 0 {
                return Err(ContractError::UnsupportedNativeState);
            }
            for &action in &page.actions {
                let Action::Local(offset, local_idx) = action else {
                    return Err(ContractError::UnsupportedNativeState);
                };
                let idx = page_idx * WIDTH + usize::from(offset);
                if let Some(candidate) = candidates.get(idx)
                    && let Some(step) = page.local.get(usize::from(local_idx))
                    && visited.insert(idx)
                {
                    let owner = owners.directory().owner(candidate.id).expect("validated owner");
                    planned.push((owner, candidate.id, step));
                } else {
                    return Err(ContractError::WrongWorkset);
                }
            }
        }
        // Every action below is an independent write to its own actor.
        // Preserve order within each actual store; the ordinary ordered
        // action path never enters this branch.
        if parallel {
            let mut jobs=std::collections::BTreeMap::<_,Vec<_>>::new();
            for (region,id,step) in planned {jobs.entry(region).or_default().push((id,step));}
            return owners.execute_disjoint_local_jobs(epoch,jobs,|store,id,step| {
                let slot=store.slot_of(id).expect("validated owned actor");
                assert!(publish_local_pose(store,slot,id,step,binary_frame));
            });
        }
        let count = planned.len();
        let mut regions=std::collections::BTreeMap::<_,usize>::new();
        for (region, id, step) in planned {
            let store = owners.local_pose_store(region, id).expect("validated local owner");
            let slot = store.slot_of(id).expect("validated owned actor");
            assert!(publish_local_pose(store, slot, id, step, binary_frame));
            *regions.entry(region).or_default()+=1;
        }
        Ok(RegionalLocalReport {regions:regions.into_iter().collect(),writes:count,
            threads:(count!=0) as usize,cross_region_overlap:false})
    }

    /// Accept only native Local and disjoint, clean WalkCrossCell actions.
    /// Validate the entire workset and stable-ID occupancy before mutation.
    /// This is deliberately not an admission algorithm for contested cells,
    /// tracks, reservations, arrivals, Per_Cell_Process, or ownership migration.
    fn commit_local_and_walk_regions(
        self,
        owners: &mut crate::sim::world::spatial_entity_owners::RegionEntityOwners,
        occupancy: &mut OccupancyGrid,
        hidden: &HiddenOccupationGrid,
        binary_frame: u32,
        candidates: &[MoveCandidate],
    ) -> Result<(usize,usize), crate::sim::world::spatial_contract::ContractError> {
        use crate::sim::world::spatial_contract::ContractError;
        enum Write<'a> { Local(&'a stream::GroundUpdate), Walk(&'a PureMove) }
        if self.pages.len() != candidates.len().div_ceil(WIDTH) {
            return Err(ContractError::WrongWorkset);
        }
        let mut unique = std::collections::BTreeSet::new();
        for candidate in candidates {
            let owner=owners.directory().owner(candidate.id).ok_or(ContractError::UnknownActor)?;
            if !unique.insert(candidate.id) { return Err(ContractError::DuplicateActor); }
            if !owners.region(owner).is_some_and(|store| store.contains(candidate.id)) {
                return Err(ContractError::UnknownActor);
            }
        }
        let mut planned = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        let mut crossing_cells = std::collections::BTreeSet::new();
        for (page_idx,page) in self.pages.iter().enumerate() {
            if page.rests != 0 { return Err(ContractError::UnsupportedNativeState); }
            for &action in &page.actions {
                let (offset,write) = match action {
                    Action::Local(offset,i) => (offset,Write::Local(
                        page.local.get(usize::from(i)).ok_or(ContractError::WrongWorkset)?)),
                    Action::Ordered(offset,i) => {
                        let (source_slot,update) = page.ordered.get(usize::from(i))
                            .ok_or(ContractError::WrongWorkset)?;
                        let candidate = candidates.get(page_idx*WIDTH+usize::from(offset))
                            .ok_or(ContractError::WrongWorkset)?;
                        if *source_slot != candidate.slot { return Err(ContractError::WrongWorkset); }
                        (offset,Write::Walk(update))
                    }
                    _ => return Err(ContractError::UnsupportedNativeState),
                };
                let idx=page_idx*WIDTH+usize::from(offset);
                let candidate=candidates.get(idx).ok_or(ContractError::WrongWorkset)?;
                if !visited.insert(idx) { return Err(ContractError::WrongWorkset); }
                let id=candidate.id;
                let owner=owners.directory().owner(id).expect("validated owner");
                if let Write::Walk(update) = &write {
                    let PureMove::WalkCrossCell { old_cell,old_layer,new_cell,.. } = *update
                        else { return Err(ContractError::UnsupportedNativeState); };
                    // The phase has no occupancy conflict resolver yet.
                    // Accept only disjoint source/destination cells and a
                    // currently empty destination, with the exact source actor.
                    let actor=owners.region(owner).and_then(|store|store.get(id))
                        .ok_or(ContractError::UnknownActor)?;
                    if (actor.position.rx(),actor.position.ry()) != *old_cell
                        || !occupancy.get(old_cell.0,old_cell.1).is_some_and(|cell|
                            cell.iter_layer(*old_layer).any(|occ|occ.entity_id==id))
                        || occupancy.get(new_cell.0,new_cell.1).is_some_and(|cell|
                            cell.iter().next().is_some())
                        || !crossing_cells.insert(*old_cell)
                        || !crossing_cells.insert(*new_cell)
                    { return Err(ContractError::UnsupportedNativeState); }
                }
                planned.push((owner,id,write));
            }
        }
        let (mut local,mut walks)=(0,0);
        for (owner,id,write) in planned {
            let store=owners.local_pose_store(owner,id).expect("validated local owner");
            let slot=store.slot_of(id).expect("validated owned actor");
            match write {
                Write::Local(step) => {
                    assert!(publish_local_pose(store,slot,id,step,binary_frame));
                    local+=1;
                }
                Write::Walk(update) => {
                    publish_walk_crossing(store,occupancy,hidden,id,slot,None,update);
                    walks+=1;
                }
            }
        }
        Ok((local,walks))
    }

    pub(crate) fn deferred(&self) -> &[usize] {
        &self.deferred
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
pub(crate) fn apply_post_move_batch(
    entities: &mut EntityStore,
    candidates: &[MoveCandidate],
    plans: impl IntoIterator<Item = impl std::borrow::Borrow<Option<PostMovePlan>>>,
) -> Vec<(usize, MoveSoundPlan)> {
    let mut full_sound = Vec::new();
    for (idx, (candidate, plan)) in candidates.iter().zip(plans).enumerate() {
        let Some(plan) = *plan.borrow() else {
            continue;
        };
        let slot = candidate.slot;
        if plan.body_frame_due {
            entities.advance_body_frame_at(slot, candidate.id);
        }
        match plan.move_sound {
            MoveSoundPlan::NoOp => {}
            MoveSoundPlan::UpdateCountdown(countdown) => {
                entities.update_move_sound_countdown_at(slot, candidate.id, countdown);
            }
            edge @ (MoveSoundPlan::Start | MoveSoundPlan::Release) => {
                full_sound.push((idx, edge));
            }
        }
    }
    full_sound
}

// ---------------------------------------------------------------------------
// Per-entity pure movement classification
// ---------------------------------------------------------------------------

fn compute_one_mover(view: &ParallelMoveView<'_>, candidate: MoveCandidate, in_file: bool) -> Decision {
    let non_pure = |plan| {
        if in_file {
            MovePlan::Deferred
        } else {
            plan
        }
    };
    let id = candidate.id;
    let Some((slot, entity)) = view.entry.entities.get_at_slot(candidate.slot, id) else {
        return Decision::Ordered(non_pure(MovePlan::NotAdmitted));
    };
    let status = view.entry.entities.status_at(slot);
    let quiet = candidate.entered_quiet && view.entry.entities.is_quiet_at(slot);
    if status.is_dying()
        || !status.is_object_alive()
        || (!quiet
            && (entity.ai_frozen(status)
                || (matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry
                ) && entity.active_tube().is_some())))
    {
        return Decision::Ordered(non_pure(MovePlan::NotAdmitted));
    }
    let Some(loco) = entity.locomotor.as_ref() else {
        return Decision::Ordered(non_pure(MovePlan::NotAdmitted));
    };
    if entity.sinking().is_active() || (!quiet && entity.is_falling_down()) || status.in_limbo() {
        return Decision::Ordered(non_pure(MovePlan::NotAdmitted));
    }
    if view.entry.rules.ares() && entity.ares_drop_pod().is_some() {
        return Decision::Ordered(MovePlan::Deferred);
    }
    if view.module_motion_active {
        return Decision::Ordered(MovePlan::Deferred);
    }
    let kind = loco.active_kind();
    if !matches!(
        kind,
        LocomotorKind::Drive | LocomotorKind::Ship | LocomotorKind::Walk | LocomotorKind::Mech
    ) {
        return Decision::Ordered(MovePlan::Deferred);
    }
    // Both extensions freeze the same movement budget, including hull turns.
    if (view.entry.rules.kratos() || view.entry.rules.phobos())
        && entity_object_type(view.entry.interner, entity, view.entry.rules).is_some_and(|object| {
            (view.entry.rules.kratos() && object.kratos_freeze().frozen())
                || view.entry.rules.fixed_vehicle_for(object)
        })
    {
        return Decision::Ordered(MovePlan::Pure {
            slot,
            update: PureMove::NoOp,
        });
    }
    if view.entry.entities.is_locomotor_resting_at(slot) {
        let slope = sampled_slope_change(entity, status.on_bridge(), view.entry.terrain);
        return Decision::Ordered(MovePlan::Pure {
            slot,
            update: PureMove::RestingSlope { slope },
        });
    }
    if in_file {
        return Decision::Ordered(MovePlan::Deferred);
    }
    if !quiet && entity.navigation.destination_setter_owed() {
        return Decision::Ordered(MovePlan::Deferred);
    }
    let plan = match kind {
        LocomotorKind::Mech => MovePlan::Deferred,
        LocomotorKind::Walk => {
            if loco.piggyback().is_some() {
                return Decision::Ordered(MovePlan::Deferred);
            }
            compute_walk(view, id, slot, entity, status)
        }
        LocomotorKind::Drive | LocomotorKind::Ship => {
            let family = TrackFamily::from_kind(kind).expect("Drive/Ship family");
            let Some(motion) = loco.track_motion(family) else {
                return Decision::Ordered(MovePlan::Deferred);
            };
            if motion.active() {
                let slope = sampled_slope_change(entity, status.on_bridge(), view.entry.terrain);
                return compute_active_track(view, id, slot, entity, status, family, motion, slope);
            }
            compute_track(view, id, slot, entity, status, quiet, family, motion)
        }
        _ => MovePlan::Deferred,
    };
    Decision::Ordered(plan)
}

fn sampled_slope_change(
    entity: &GameEntity,
    on_bridge: bool,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
) -> Option<u8> {
    let state = super::slope_transition::state_for_entity(entity)?;
    let (_, slope) = resolved_terrain
        .and_then(|terrain| terrain.ground_fields_at(entity.position.rx(), entity.position.ry()))?;
    let changed = if on_bridge {
        state.current_slope() != 0 || state.previous_slope() != 0
    } else {
        state.current_slope() != slope
    };
    changed.then_some(slope)
}

fn can_pure_cross_cell(
    view: &ParallelMoveView<'_>,
    id: u64,
    entity: &GameEntity,
    status: HotStatus,
    old_cell: (u16, u16),
    new_cell: (u16, u16),
) -> bool {
    status.cell_marked()
        && !status.in_limbo()
        && entity.seldom.tether.partner().is_none()
        && !(view.entry.rules.ares_form() && entity.parasite().eater().is_some())
        && !entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty())
        && crate::sim::occupancy::cell_list_layer_for_entity(entity, status, view.entry.terrain)
            .is_some()
        && view.entry.terrain.is_some_and(|terrain| {
            terrain
                .native_fixed_cell_index(old_cell.0 as i16, old_cell.1 as i16)
                .is_some()
                && terrain
                    .native_fixed_cell_index(new_cell.0 as i16, new_cell.1 as i16)
                    .is_some()
        })
        && view.cell_recalc_clean(old_cell)
        && view.cell_recalc_clean(new_cell)
        && crate::sim::world::lifecycle::player_discovery_is_noop(
            view.entry.entities,
            view.entry.session,
            view.entry.fog,
            view.entry.houses,
            view.entry.terrain,
            id,
            new_cell,
        )
}

/// Read-only check matching `unit_per_cell_process(id, PerCellReason::TurnComplete)`:
/// returns `true` when MCV deploy, overlay crush, and own-cell crush are all no-ops
/// (every `Arrival` block and `foot_per_cell_process` skip `TurnComplete`).
fn unit_turn_complete_per_cell_is_noop(
    view: &ParallelMoveView<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    status: HotStatus,
) -> bool {
    if !entity.category().is_unit() || entity.seldom.mcv_deploy_pending.is_pending() {
        return false;
    }
    let Some(object) = view
        .entry
        .interner
        .object_type(entity.type_ref(), view.entry.rules)
    else {
        return false;
    };
    if crate::sim::combat::veterancy::is_crusher(entity.veterancy.rank_kind(), object)
        && let Some(terrain) = view.entry.terrain
    {
        let entry_cell = coord_cell(super::ground_pose::position_world_coord(&entity.position));
        let native = terrain.native_cell_identity(entry_cell);
        if let Some(flags) =
            crate::sim::world::cell_overlay(view.entry.terrain, view.entry.overlays, native)
                .overlay_id
                .and_then(|ov| view.entry.rules.overlay_registry().flags(ov))
            && (flags.crushable || (flags.wall && object.movement_zone == MovementZone::CrusherAll))
        {
            return false;
        }
    }
    let at = (entity.position.rx(), entity.position.ry());
    let layer = if status.on_bridge() {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let Some(list) = view.entry.occupancy.get(at.0, at.1) else {
        return true;
    };
    let mut others = list
        .iter_layer(layer)
        .filter(|occ| occ.entity_id != id);
    let Some(first) = others.next() else {
        return true;
    };
    let facts = view.entry.entities.mover_facts_at(slot);
    let capability = super::bump_crush::CrushCapability::new(
        facts.regular_crusher(),
        facts.omni_crusher(),
    );
    if !capability.can_crush_units() {
        return true;
    }
    let coord = super::ground_pose::position_world_coord(&entity.position);
    let frame = view.entry.session.binary_frame();
    for occ in std::iter::once(first).chain(others) {
        if super::bump_crush::crushes(
            occ.entity_id,
            view.entry.entities,
            id,
            view.entry.alliances,
            view.entry.interner,
            (coord.x, coord.y),
            capability,
            frame,
        ) {
            return false;
        }
    }
    true
}

/// Read-only check for parallel consumption of an unclaimed `path_batch` route
/// (`Ok(directions)`, non-empty, no target redirect, no follower chain, no Wasm
/// `PathFound` hook, and no side effects from the own-cell Mark0/Mark1 bracket).
fn peek_unredirected_batched_route<'a>(
    view: &ParallelMoveView<'a>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    destination: DriveCoord,
    urgency: u8,
) -> Option<(WaitingRequest, &'a [i32])> {
    let status = view.entry.entities.status_at(slot);
    if view.module_path_found_active
        || view.path_grid.is_none()
        || !status.cell_marked()
        || status.in_limbo()
        || entity.seldom.tether.partner().is_some()
        || entity.is_unit_follower()
        || entity.unit_follower().is_some()
        || crate::sim::occupancy::cell_list_layer_for_entity(entity, status, view.entry.terrain)
            .is_none()
    {
        return None;
    }
    if entity.category().is_unit()
        && view.entry.entities.foot_occupation_enabled_at(slot)
    {
        // Under Ares, `foot_mark_put` updates `ares_alt_occupation` on active
        // Units; defer just those Units so their raw-unmark history stays exact.
        if view.entry.rules.ares_form() {
            return None;
        }
        // On a non-structural deck cell, Mark(UP) (`needs_structural = false`)
        // and Mark(DOWN) (`needs_structural = true`) address different planes.
        let coord = super::ground_pose::position_world_coord(&entity.position);
        if super::foot_mark::raw_occupation_plane(coord, false, view.entry.terrain, view.path_grid)
            != super::foot_mark::raw_occupation_plane(
                coord,
                true,
                view.entry.terrain,
                view.path_grid,
            )
        {
            return None;
        }
    }
    let current_cell = (entity.position.rx(), entity.position.ry());
    if !view.cell_recalc_clean(current_cell)
        || !crate::sim::world::lifecycle::player_discovery_is_noop(
            view.entry.entities,
            view.entry.session,
            view.entry.fog,
            view.entry.houses,
            view.entry.terrain,
            id,
            current_cell,
        )
    {
        return None;
    }
    let request = super::movement_tick::FootPathRequest::track(
        view.entry.entities,
        id,
        destination,
        urgency,
        view.entry.playfield_bounds,
    )?;
    let (waiting_req, directions) = peek_ready_batched_route(
        view.entry.playfield_bounds,
        view.entry.entities,
        view.entry.interner,
        view.entry.session,
        view.entry.teams,
        view.path_batch,
        view.entry.terrain,
        &request,
        destination,
        view.entry.rules,
    )?;
    let answer = super::foot_path::find_path_target_answer(
        &view.entry,
        view.playfield_size_height,
        view.zone_grid,
        id,
        destination,
    )
    .ok()??;
    let redirect = super::foot_path::find_path_redirect(
        view.entry.playfield_bounds,
        view.playfield_size_height,
        view.entry.occupancy,
        view.entry.raw_occupation,
        view.entry.entities,
        view.entry.interner,
        view.entry.terrain_objects,
        view.entry.teams,
        view.entry.houses,
        view.zone_grid,
        view.path_grid,
        view.entry.terrain,
        view.entry.overlays,
        view.entry.session.binary_frame(),
        id,
        destination,
        answer,
        view.entry.rules,
    )
    .ok()?;
    if redirect.is_some() {
        return None;
    }
    Some((waiting_req, directions))
}

/// Read-only check matching `Simulation::answer_track_ahead_cell`: returns `true`
/// when the first cell of a newly found Drive/Ship route triggers neither gate
/// opening (code 3) nor ally stop/scatter (code 6).
fn track_ahead_cell_is_noop(
    view: &ParallelMoveView<'_>,
    slot: EntitySlot,
    entity: &GameEntity,
    on_bridge: bool,
    direction: u8,
) -> bool {
    let location = super::ground_pose::position_world_coord(&entity.position);
    let current = coord_cell(location);
    let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[usize::from(direction & 7)];
    let next = (i32::from(current.0) + dx, i32::from(current.1) + dy);
    if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        next,
        view.entry.playfield_bounds,
        view.entry.terrain,
    ) {
        return true;
    }
    let Some(terrain) = view.entry.terrain else {
        return false;
    };
    let cells = NativeCellQuery::canonical(terrain);
    let height = super::ground_pose::query_object_cell_height(&cells, location, on_bridge);
    let native_cell = terrain.native_cell_identity((next.0 as i16, next.1 as i16));
    let Ok(code) = view.entry.admit_step(
        slot,
        entity,
        native_cell,
        InfantryEntryArgs {
            direction: i32::from(direction),
            height,
            previous_cell: None,
        },
    ) else {
        return false;
    };
    code != 3 && code != 6
}

fn compute_walk(
    view: &ParallelMoveView<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    status: HotStatus,
) -> MovePlan {
    let frame = view.entry.session.binary_frame();
    let loco = entity.locomotor.as_ref().expect("Walk locomotor");
    let step_head = loco.step_head();
    let walk_dest = loco.walk_destination();

    // Idle Walk (`step_head == None && walk_destination == None`).
    if step_head.is_none() && walk_dest.is_none() {
        let write = status.is_active() && super::walk_step::finish_idle_writes(entity);
        return MovePlan::Pure {
            slot,
            update: PureMove::WalkIdle { write },
        };
    }

    // No-queue Walk path request (`step_head == None && remaining_directions.is_empty()`).
    if step_head.is_none() && entity.navigation.path_replay().first_direction().is_none() {
        if !entity
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(frame as i32)
        {
            return MovePlan::Pure {
                slot,
                update: PureMove::WalkClearDoing {
                    write: super::walk_admission::walk_doing_to_clear(entity),
                },
            };
        }
        if let Some(request) = view.defer(slot, entity, WaitingRequest::NoQueue, false) {
            return MovePlan::Pure {
                slot,
                update: PureMove::WalkNoQueueDeferPath {
                    write_clear_doing: super::walk_admission::walk_doing_to_clear(entity),
                    request,
                },
            };
        }
        if let Some(dest) = walk_dest
            && let Some((waiting_req, directions)) =
                peek_unredirected_batched_route(view, id, slot, entity, dest, 0)
            && let Some(&first_dir) = directions.first()
            && (0..8).contains(&first_dir)
        {
            let allow_retry = waiting_req != WaitingRequest::RetryRecursion;
            return compute_walk_admission(view, slot, entity, first_dir, true, allow_retry);
        }
        return MovePlan::Deferred;
    }

    // Walk admission (`step_head == None && !remaining_directions.is_empty()`).
    if step_head.is_none() {
        let direction = entity
            .navigation
            .path_replay()
            .first_direction()
            .map(i32::from)
            .unwrap_or(-1);
        return compute_walk_admission(view, slot, entity, direction, false, true);
    }

    // Active Walk step (`step_head.is_some()`).
    let body_facing = view.entry.entities.body_facing_at(slot);
    if !entity.category().is_infantry() && body_facing.is_rotating(frame) {
        return MovePlan::Pure {
            slot,
            update: PureMove::NoOp,
        };
    }
    if let Some(head) =
        super::movement_step::completed_walk_head(&entity.position, &entity.locomotor)
    {
        return if entity.category().is_infantry() {
            MovePlan::Arrival(Arrival::Walk(head))
        } else {
            MovePlan::Deferred
        };
    }
    if entity.is_webbed(frame as i32) {
        return MovePlan::Pure {
            slot,
            update: PureMove::WalkWebbed,
        };
    }
    let object = view
        .entry
        .interner
        .object_type(entity.type_ref(), view.entry.rules);
    let prone_type = object.filter(|_| infantry::is_prone_for_damage(entity));
    let prone_crawls = prone_type.map(|obj| obj.crawls);
    let prone_multiplier = prone_type.and_then(|obj| view.entry.rules.prone_speed_for(obj));
    let adjusted_speed = super::foot_speed::adjusted_speed(
        entity,
        object,
        view.entry.rules.general.veteran_speed,
        view.entry.houses,
    );
    let step = super::walk_step::advance_pure(
        entity,
        status.on_bridge(),
        body_facing,
        adjusted_speed,
        super::path_batch::group_pace::walk_limit(view.path_batch, id),
        prone_crawls,
        prone_multiplier,
        frame,
        view.entry.terrain,
        view.path_grid,
    );
    if !step.same_cell {
        if !entity.category().is_infantry() {
            return MovePlan::Deferred;
        }
        let coord = super::ground_pose::position_world_coord(&step.new_pos);
        if coord.x < 0 || coord.y < 0 {
            return MovePlan::Deferred;
        }
        let old_cell = (entity.position.rx(), entity.position.ry());
        let new_cell = ((coord.x / 256) as u16, (coord.y / 256) as u16);
        if !can_pure_cross_cell(view, id, entity, status, old_cell, new_cell) {
            return MovePlan::Deferred;
        }
        let mut new_pos = entity.position;
        new_pos.put_location(coord);
        let old_on_bridge = status.on_bridge();
        let bridge_update = super::movement_bridge::resolve_cell_transition_bridge_state(
            &mut new_pos,
            view.path_grid,
            view.entry.terrain,
            old_cell,
            new_cell,
            old_on_bridge,
        );
        let new_on_bridge =
            super::movement_bridge::projected_on_bridge(old_on_bridge, bridge_update);
        new_pos.set_height(new_on_bridge, 0, view.entry.terrain, view.path_grid);
        let new_sub_cell = cell_kernel::infantry_preferred_spot(CellQueryPoint {
            x: coord.x,
            y: coord.y,
        });
        let old_layer = if old_on_bridge {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        let new_layer = if new_on_bridge {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        };
        return MovePlan::Pure {
            slot,
            update: PureMove::WalkCrossCell {
                old_cell,
                old_layer,
                new_cell,
                new_layer,
                new_pos,
                new_facing: step.new_facing,
                bridge_update,
                new_sub_cell,
            },
        };
    }
    MovePlan::Pure {
        slot,
        update: PureMove::WalkSameCell {
            new_pos: step.new_pos,
            new_facing: step.new_facing,
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_walk_admission(
    view: &ParallelMoveView<'_>,
    slot: EntitySlot,
    entity: &GameEntity,
    direction: i32,
    install_batched_path: bool,
    allow_retry: bool,
) -> MovePlan {
    if direction == i32::from(TUBE_STEP_DIRECTION) {
        return MovePlan::Deferred;
    }
    let Some(terrain) = view.entry.terrain else {
        return MovePlan::Deferred;
    };
    let physical = super::ground_pose::position_world_coord(&entity.position);
    let on_bridge = view.entry.entities.status_at(slot).on_bridge();
    let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[(direction & 7) as usize];
    let candidate = DriveCoord {
        x: physical.x.wrapping_add(dx * 256),
        y: physical.y.wrapping_add(dy * 256),
        z: physical.z,
    };
    let packed = coord_cell(candidate);
    let cells = NativeCellQuery::canonical(terrain);
    let candidate_cell = cells.lookup_world(candidate.x, candidate.y);
    let bridge_mismatch = (cells.flags(candidate_cell) & 0x100 != 0) != on_bridge;
    let height = super::ground_pose::query_object_cell_height(&cells, physical, on_bridge);
    let cell = cells.lookup(packed);
    let Ok(code) = view.entry.admit_step(
        slot,
        entity,
        cell,
        InfantryEntryArgs {
            direction,
            height,
            previous_cell: None,
        },
    ) else {
        return MovePlan::Deferred;
    };
    match code {
        0 => compute_walk_fresh_accept(
            view,
            slot,
            entity,
            terrain,
            cell,
            physical,
            candidate,
            packed,
            bridge_mismatch,
            install_batched_path,
        ),
        2 => {
            let (mut route, urgency) = BlockedRoute::start(view, entity, install_batched_path);
            if let Some(urgency) = urgency
                && !route.detour(view, slot, entity, urgency)
            {
                return MovePlan::Deferred;
            }
            // If the previous turn stopped the animation and latched the
            // delay, a repeated refusal can leave the actor entirely alone.
            let write_clear_doing = super::walk_admission::walk_doing_to_clear(entity);
            if route.unchanged(entity)
                && !bridge_mismatch
                && !write_clear_doing
                && entity
                    .locomotor
                    .as_ref()
                    .and_then(|loco| loco.walk_animation_moving())
                    == Some(false)
            {
                return MovePlan::Pure {
                    slot,
                    update: PureMove::BlockedWait {
                        defer_path: route.wait,
                    },
                };
            }
            MovePlan::Pure {
                slot,
                update: PureMove::WalkBlockedCode2 {
                    bridge_mismatch,
                    route,
                    write_clear_doing,
                },
            }
        }
        // Codes 4-7 with retry allowed: register the batched retry recursion directly
        // without falling back to serial `run_walk_admission_request`.
        4 | 5 | 6 | 7
            if allow_retry
                && terrain
                    .native_fixed_cell_index(packed.0, packed.1)
                    .is_some() =>
        {
            let defer_path = view.defer(
                slot,
                entity,
                WaitingRequest::RetryRecursion,
                install_batched_path,
            );
            let Some(defer_path) = defer_path else {
                return MovePlan::Deferred;
            };
            MovePlan::Pure {
                slot,
                update: PureMove::WalkFreshRetry {
                    bridge_mismatch,
                    install_batched_path,
                    defer_path,
                },
            }
        }
        _ => MovePlan::Deferred,
    }
}

fn compute_track(
    view: &ParallelMoveView<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    status: HotStatus,
    quiet: bool,
    family: TrackFamily,
    motion: &TrackMotion,
) -> MovePlan {
    let frame = view.entry.session.binary_frame();
    let slope = sampled_slope_change(entity, status.on_bridge(), view.entry.terrain);

    // Outer `process_track_turn`: same-cell Cell NavCom stops via world callbacks.
    if !quiet
        && matches!(
            entity.navigation.nav_com(),
            Some(NavTargetRef::Cell { rx, ry })
                if (rx, ry) == (entity.position.rx(), entity.position.ry())
        )
    {
        return MovePlan::Deferred;
    }
    let was_latched = motion.turn_latched();
    let valid = motion.track_valid();
    let destination = motion.destination();
    let current = super::ground_pose::position_world_coord(&entity.position);
    let entity_mission = view.entry.entities.mission_at(slot);
    if entity_mission.current().known() == Some(MissionType::Guard)
        && !valid
        && destination.is_some_and(|dest| dest == current)
    {
        return MovePlan::Deferred;
    }
    let rotating = view.entry.entities.body_facing_at(slot).is_rotating(frame);
    let mut latched = was_latched;
    let completed = super::track_turn::sample(&mut latched, rotating);
    let latch = (latched != was_latched).then_some(latched);
    let rest_speed_zero = track_rest_speed_writes(entity, status, motion);
    let has_residual = motion.track().residual() != 0;
    let tail = |stop: TrackStop| MovePlan::Pure {
        slot,
        update: stop.pose(family, slope, latch, has_residual, rest_speed_zero),
    };
    if rotating {
        return tail(TrackStop::Idle);
    }
    if completed && !unit_turn_complete_per_cell_is_noop(view, id, slot, entity, status) {
        return MovePlan::Deferred;
    }

    // `track_movement_gates`.
    let moving = motion.motion_at([current.x, current.y]).0;
    let mission = entity_mission.effective().known();
    if (mission == Some(MissionType::Guard) && !moving) || mission == Some(MissionType::Unload) {
        return tail(TrackStop::Idle);
    }
    let head = entity.navigation.path_replay().first_direction();
    if !moving && head.is_none() {
        if let Some(target) = entity.navigation.nav_com() {
            if entity.parasite().is_paralyzed(frame)
                || super::locomotor_owner::owner_is_warping(entity, status)
            {
                return tail(TrackStop::Idle);
            }
            let coord = match target {
                NavTargetRef::Cell { rx, ry } => {
                    let Some(terrain) = view.entry.terrain else {
                        return MovePlan::Deferred;
                    };
                    if terrain.native_fixed_cell_index(rx as i16, ry as i16).is_none() {
                        return MovePlan::Deferred;
                    }
                    let cells = NativeCellQuery::canonical(terrain);
                    super::navcom::retained_cell_coord(rx, ry, Some(&cells))
                }
                NavTargetRef::Object { id: target_id } => {
                    let Some(target_entity) = view.entry.entities.get(target_id) else {
                        return MovePlan::Deferred;
                    };
                    // Only stationary Structures keep a fixed coordinate across earlier
                    // pure movers in the same frame; mobile targets defer to serial order.
                    if !target_entity.category().is_structure() {
                        return MovePlan::Deferred;
                    }
                    let Ok(coord) = super::navcom::object_navigation_coordinate(
                        target_entity,
                        Some(id),
                        view.entry.terrain,
                        Some((view.entry.rules, view.entry.interner)),
                        || {
                            Ok(super::ground_pose::object_get_coords(
                                entity,
                                status.on_bridge(),
                                view.entry.terrain,
                            ))
                        },
                    ) else {
                        return MovePlan::Deferred;
                    };
                    coord
                }
            };
            let dest = super::navcom::adjusted_destination(coord, view.entry.terrain);
            return MovePlan::Pure {
                slot,
                update: PureMove::TrackSetDest {
                    family,
                    slope,
                    latch,
                    destination: dest,
                    rest_speed_zero: dest.is_none() && rest_speed_zero,
                },
            };
        }
        return tail(TrackStop::Idle);
    }
    if status.in_playfield() && mission != Some(MissionType::Enter) && moving {
        let dest = destination.unwrap_or(super::foot_coordinate::NULL_COORD);
        if let Ok(false) = precheck_for_actor(
            view.entry.playfield_bounds,
            view.playfield_size_height,
            view.entry.interner,
            view.entry.session,
            view.entry.teams,
            view.zone_grid,
            view.entry.terrain,
            id,
            entity,
            status,
            entity_mission,
            dest,
            view.entry.rules,
        ) {
            return MovePlan::Deferred;
        }
    }

    // A stationary vehicle with no step has already handled its order.
    if head == Some(TUBE_STEP_DIRECTION) {
        return MovePlan::Deferred;
    }
    let Some(dest) = destination else {
        return tail(TrackStop::Waiting(None));
    };
    if super::locomotor_owner::owner_is_warping(entity, status)
        || entity.parasite().is_paralyzed(frame)
        || view.spawn_managers.get(id).is_some_and(|manager| {
            crate::sim::spawn_manager::count_launched_missiles(
                manager,
                view.entry.entities,
                view.entry.rules,
                view.entry.interner,
            ) > 0
        })
    {
        return tail(TrackStop::Waiting(None));
    }

    let (direction, ready_directions, allow_retry, force_single) = if let Some(direction) = head {
        (direction, None, true, false)
    } else {
        if !entity
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(frame as i32)
        {
            return tail(TrackStop::Waiting(None));
        }
        if let Some(request) = view.defer(slot, entity, WaitingRequest::NoQueue, false) {
            return tail(TrackStop::Waiting(Some(request)));
        }
        let Some((waiting_req, directions)) =
            peek_unredirected_batched_route(view, id, slot, entity, dest, 0)
        else {
            return MovePlan::Deferred;
        };
        let Some(&first_word) = directions.first() else {
            return MovePlan::Deferred;
        };
        let Ok(first_dir) = u8::try_from(first_word) else {
            return MovePlan::Deferred;
        };
        if first_dir >= 8
            || !track_ahead_cell_is_noop(view, slot, entity, status.on_bridge(), first_dir)
        {
            return MovePlan::Deferred;
        }
        let (allow_retry, force_single) = match waiting_req {
            WaitingRequest::RetryRecursion => (false, false),
            WaitingRequest::StraightReentry { allow_retry } => (allow_retry, true),
            WaitingRequest::NoQueue | WaitingRequest::Code2Ladder { .. } => (true, false),
        };
        (first_dir, Some(directions), allow_retry, force_single)
    };
    let install_batched_path = ready_directions.is_some();

    // Fresh arm (`head == Some(direction)` or newly consumed batched route).
    if !install_batched_path
        && crate::sim::world::ObjectSubstrate::trim_path_for_object_navcom_needed(
            view.entry.entities,
            entity,
            dest,
        )
    {
        return MovePlan::Deferred;
    }
    let Some(terrain) = view.entry.terrain else {
        return MovePlan::Deferred;
    };
    let candidate = super::track_head::offset_head(current, direction);
    let cell = coord_cell(candidate);
    let cells = NativeCellQuery::canonical(terrain);
    let height = super::ground_pose::query_object_cell_height(&cells, current, status.on_bridge());
    let bridge_mismatch = (cells.flags(cells.lookup(cell)) & 0x100 != 0) != status.on_bridge();
    let stop = |turn| {
        tail(TrackStop::Fresh {
            bridge_mismatch,
            install_batched_path,
            turn,
        })
    };
    if entity.door_phase() != crate::sim::door::DoorPhase::ClosedStable {
        return stop(None);
    }
    // Check if an allied gate stands in the candidate cell; rare, defer if present.
    if cell_has_gate(view, cell, id) {
        return MovePlan::Deferred;
    }
    if !super::track_fresh::fresh_heading_ready(
        view.entry.entities.body_facing_current_at(slot, frame),
        direction,
    ) {
        return stop(Some(u16::from(direction) << 13));
    }
    if coord_cell(current) == cell {
        return MovePlan::Deferred;
    }
    let Ok(code) = view.entry.admit_step(
        slot,
        entity,
        terrain.native_cell_identity(cell),
        InfantryEntryArgs {
            direction: i32::from(direction),
            height,
            previous_cell: None,
        },
    ) else {
        return MovePlan::Deferred;
    };
    let raw_code = super::track_fresh::crossing_priority(
        view.entry.occupancy,
        view.entry.entities,
        id,
        view.entry.rules,
        cell,
        direction,
        code,
    );
    let Some(object) = view
        .entry
        .interner
        .object_type(entity.type_ref(), view.entry.rules)
    else {
        return MovePlan::Deferred;
    };
    let overlay = super::track_fresh::track_overlay(view.entry.terrain, view.entry.overlays, cell);
    let Some(code) = coerce_entry_code(
        raw_code,
        object.is_train,
        object.crusher,
        overlay.map_or(-1, i32::from),
    ) else {
        return MovePlan::Deferred;
    };
    let Some(dispatch) = dispatch_entry(FreshStage::First, code, allow_retry, true) else {
        return MovePlan::Deferred;
    };
    match dispatch {
        FreshDispatch::Accept => compute_track_fresh_accept(
            view,
            id,
            slot,
            entity,
            family,
            motion,
            slope,
            latch,
            bridge_mismatch,
            direction,
            current,
            candidate,
            cell,
            height,
            object,
            overlay,
            terrain,
            &cells,
            ready_directions,
            allow_retry,
            force_single,
        ),
        FreshDispatch::BlockedDelay => {
            let (mut route, urgency) = BlockedRoute::start(view, entity, install_batched_path);
            if let Some(urgency) = urgency {
                // A moving file can open up during the blockage grace period.
                let following = urgency == 1
                    && view.entry.rules.general.astar_corridor
                    && family == TrackFamily::Drive
                    && !object.is_train
                    && super::track_fresh::clearing_lane(
                        view.path_grid,
                        view.entry.occupancy,
                        view.entry.entities,
                        entity,
                        cell,
                        direction,
                        frame,
                    );
                if !following
                    && (motion.head_to().is_some() || !route.detour(view, slot, entity, urgency))
                {
                    return MovePlan::Deferred;
                }
            }
            // The route still has a destination, so this is not a speed reset.
            // Claims, turns and the first rejection still commit normally.
            // No other mover writes this actor during the pure commit.
            if route.unchanged(entity)
                && slope.is_none()
                && latch.is_none()
                && !bridge_mismatch
                && motion.head_to().is_none()
                && route.clock.scold_latch_raw() == 0
                && !has_residual
                && motion.track().turn_index() == -1
            {
                return MovePlan::Pure {
                    slot,
                    update: PureMove::BlockedWait {
                        defer_path: route.wait,
                    },
                };
            }
            MovePlan::Pure {
                slot,
                update: PureMove::TrackBlockedCode2 {
                    family,
                    slope,
                    latch,
                    bridge_mismatch,
                    route,
                },
            }
        }
        // Retryable first-stage refusals (codes 4, 5, 6, 7 when `allow_retry` is true):
        // drop the path head, expire the movement timer, and register a batched
        // `RetryRecursion` without falling back to serial `track_process_movement`.
        FreshDispatch::WallOrObject { retry: Some(_) }
        | FreshDispatch::ScatterOrStop { retry: Some(_), .. }
        | FreshDispatch::FirstOtherBlocked { retry: Some(_) } => {
            if matches!(dispatch, FreshDispatch::FirstOtherBlocked { .. })
                && entity.navigation.path_runtime().scold_latch_raw() != 0
                && view.entry.rules.general.scold_sound.is_some()
            {
                return MovePlan::Deferred;
            }
            let defer_path = view.defer(
                slot,
                entity,
                WaitingRequest::RetryRecursion,
                install_batched_path,
            );
            let Some(defer_path) = defer_path else {
                return MovePlan::Deferred;
            };
            let clear_track_head = !matches!(dispatch, FreshDispatch::ScatterOrStop { .. });
            MovePlan::Pure {
                slot,
                update: PureMove::TrackFreshRetry {
                    family,
                    slope,
                    latch,
                    bridge_mismatch,
                    install_batched_path,
                    clear_track_head,
                    expire_timer: true,
                    retire_selector: false,
                    select_turn_index: None,
                    drive_straight: None,
                    fresh_target: None,
                    defer_path: Some(defer_path),
                },
            }
        }
        _ => MovePlan::Deferred,
    }
}

fn compute_walk_fresh_accept(
    view: &ParallelMoveView<'_>,
    slot: EntitySlot,
    entity: &GameEntity,
    terrain: &ResolvedTerrainGrid,
    cell: crate::map::cell_index::NativeCellIdentity,
    physical: DriveCoord,
    candidate: DriveCoord,
    packed: (i16, i16),
    bridge_mismatch: bool,
    install_batched_path: bool,
) -> MovePlan {
    if !entity.category().is_infantry()
        || packed.0 < 0
        || packed.1 < 0
        || [7, 8, 9, 11, 25].contains(&view.entry.entities.mission_at(slot).current().raw())
        || entity.seldom.slave.owner().is_some()
    {
        return MovePlan::Deferred;
    }
    let preferred = cell_kernel::infantry_preferred_spot(CellQueryPoint {
        x: candidate.x,
        y: candidate.y,
    });
    // Subcell 0 draws from ScenarioRng; defer so the entity's RNG stream runs serially.
    if preferred == 0 {
        return MovePlan::Deferred;
    }
    let raw_key = RawCellKey::from_native(terrain, cell);
    let RawCellKey::Real(..) = raw_key else {
        return MovePlan::Deferred;
    };
    let structural = terrain.native_cell_flags(cell) & 0x100 != 0;
    let corrected_deck = super::ground_pose::corrected_deck_z(terrain, cell);
    let sample_ground = || {
        super::ground_pose::ground_surface_z_at(
            [candidate.x, candidate.y],
            false,
            Some(terrain),
            view.path_grid,
        )
        .unwrap_or(physical.z)
    };
    let bridge = structural && {
        let ground = sample_ground();
        if let Some(deck) = corrected_deck {
            match physical.z.abs_diff(deck).cmp(&physical.z.abs_diff(ground)) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Equal => view.entry.entities.status_at(slot).on_bridge(),
                std::cmp::Ordering::Greater => false,
            }
        } else {
            physical.z > ground.wrapping_add(312)
        }
    };
    let layer = if bridge {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let ground_bits = view
        .entry
        .raw_occupation
        .bits_at(raw_key, MovementLayer::Ground);
    let mask = if bridge {
        view.entry
            .raw_occupation
            .bits_at(raw_key, MovementLayer::Bridge)
    } else {
        ground_bits
    };
    let refusal_bits =
        (mask & INFANTRY_OCCUPATION_VEHICLE_BIT) | (ground_bits & INFANTRY_OCCUPATION_OBJECT_BIT);
    if refusal_bits != 0 {
        return MovePlan::Deferred;
    }
    let Some(subcell_slot) = cell_kernel::select_infantry_subcell(preferred, mask, false, None)
    else {
        return MovePlan::Deferred;
    };
    let head = if let Some(deck) = corrected_deck.filter(|_| bridge) {
        super::walk_head::head_at_surface(candidate, subcell_slot, deck)
    } else {
        super::walk_head::selected_head(candidate, subcell_slot, sample_ground(), bridge)
    };
    let head_packed = coord_cell(head);
    if head_packed.0 < 0 || head_packed.1 < 0 {
        return MovePlan::Deferred;
    }
    if crate::sim::crates::crate_pickup_due(
        view.entry.playfield_bounds,
        view.playfield_size_height,
        view.entry.terrain,
        view.dummy,
        view.entry.overlays,
        view.entry.rules.overlay_registry(),
        head_packed,
    ) {
        return MovePlan::Deferred;
    }
    let subcell_mask = infantry_raw_occupation_mask(
        SimFixed::from_num(head.x % 256),
        SimFixed::from_num(head.y % 256),
    );
    let head_cell = (head_packed.0 as u16, head_packed.1 as u16);
    let (RawCellKey::Real(clear_x, clear_y), clear_layer, clear_mask) =
        super::walk_head::raw_receiver(physical, false, Some(terrain), view.path_grid)
    else {
        return MovePlan::Deferred;
    };
    let (put_key, put_layer, put_mask) =
        super::walk_head::raw_receiver(head, true, Some(terrain), view.path_grid);
    if put_key != RawCellKey::Real(head_cell.0, head_cell.1)
        || put_layer != layer
        || put_mask != subcell_mask
    {
        return MovePlan::Deferred;
    }
    MovePlan::Pure {
        slot,
        update: PureMove::WalkFreshAccept {
            bridge_mismatch,
            clear_cell: (clear_x, clear_y),
            clear_layer,
            clear_mask,
            head,
            head_cell,
            head_layer: layer,
            subcell_mask,
            owner: entity.owner(),
            install_batched_path,
        },
    }
}

impl TrackStep {
    /// A paid point and the fractional remainder use the same cell
    /// transition. A second crossing needs the ordered movement visit.
    fn place(
        &mut self,
        view: &ParallelMoveView<'_>,
        entity: &GameEntity,
        status: HotStatus,
        target: DriveCoord,
        previous: (u16, u16),
        on_bridge: &mut bool,
        may_cross: bool,
    ) -> Option<()> {
        if target.x < 0 || target.y < 0 {
            return None;
        }
        let old_cell = (self.new_pos.rx(), self.new_pos.ry());
        let new_cell = ((target.x / 256) as u16, (target.y / 256) as u16);
        self.new_pos.put_location(target);
        if new_cell != old_cell {
            if !may_cross
                || self.crossing.is_some()
                || !can_pure_cross_cell(
                    view,
                    entity.stable_id(),
                    entity,
                    status,
                    old_cell,
                    new_cell,
                )
            {
                return None;
            }
            let layer = |on| {
                if on {
                    MovementLayer::Bridge
                } else {
                    MovementLayer::Ground
                }
            };
            let old_layer = layer(*on_bridge);
            let bridge_update = super::movement_bridge::resolve_cell_transition_bridge_state(
                &mut self.new_pos,
                view.path_grid,
                view.entry.terrain,
                previous,
                new_cell,
                *on_bridge,
            );
            *on_bridge = super::movement_bridge::projected_on_bridge(*on_bridge, bridge_update);
            self.crossing = Some(TrackCellCrossing {
                old_cell,
                old_layer,
                new_cell,
                new_layer: layer(*on_bridge),
                bridge_update,
            });
        }
        Some(())
    }
}

#[allow(clippy::too_many_arguments)]
fn plan_track_step(
    view: &ParallelMoveView<'_>,
    id: u64,
    entity: &GameEntity,
    status: HotStatus,
    body_facing: FacingClass,
    mut occ_enabled: bool,
    speed: super::track_speed::PureTrackSpeed,
    progress: TrackProgress,
    head: DriveCoord,
    slope: Option<u8>,
    first_dir: Option<u8>,
    allow_cross_cell: bool,
) -> Option<(TrackStep, Option<i32>)> {
    let family = speed.family;
    let budget = super::path_batch::group_pace::limit(view.path_batch, id, speed.budget);
    let budget = if family == TrackFamily::Drive
        && view.entry.rules.general.astar_corridor
        && !status.on_bridge()
        && let Some(batch) = view.path_batch
    {
        batch.column_budget(
            entity,
            &progress,
            head,
            first_dir,
            false,
            budget,
            view.entry.entities,
            view.entry.occupancy,
            super::SpeedRules::new(view.entry.rules, view.entry.interner, view.entry.houses),
        )
    } else {
        budget
    };
    let mut call = TrackProcess::begin(family, &progress, budget, false);
    let chain_allowed =
        first_dir
            .zip(call.chain_target_facing())
            .is_some_and(|(direction, facing)| {
                direction < 8 && crate::util::direction::direction_from_facing(facing) != direction
            });

    let mut on_bridge = status.on_bridge();
    let frame = view.entry.session.binary_frame();
    let mut step = TrackStep {
        family,
        slope,
        new_pos: entity.position,
        new_facing: body_facing,
        new_progress: progress,
        new_target: speed.new_target,
        new_applied_bits: speed.new_applied_bits,
        moved_steps: 0,
        unmark_start: None,
        unmark_handoff: None,
        crossing: None,
    };

    loop {
        let before = call.budget();
        let payment = call.pay_current(&step.new_progress)?;
        let TrackPayment::Sample(sample) = payment else {
            break;
        };
        if sample.terminal {
            if step.unmark_start.is_some()
                || step.unmark_handoff.is_some()
                || step.crossing.is_some()
            {
                return None;
            }
            // No selector change, cell transition, or reservation write has
            // occurred. The host adds the original residual on entry, so
            // supply only the balance after the already evaluated points.
            // Keep the residual itself intact until callbacks have returned.
            return Some((
                step,
                Some(before.wrapping_sub(step.new_progress.residual())),
            ));
        }
        let actual = super::ground_pose::position_world_coord(&step.new_pos);
        if occ_enabled {
            step.unmark_start = Some(super::foot_mark::raw_occupation_plane(
                actual,
                false,
                view.entry.terrain,
                view.path_grid,
            ));
            occ_enabled = false;
        }
        let old_cell = (step.new_pos.rx(), step.new_pos.ry());
        let previous_track_cell = if step.new_progress.cursor() == 0 {
            old_cell
        } else {
            call.previous_sample(step.new_progress.cursor())
                .and_then(|point| point.transform(family, &step.new_progress, head))
                .map(|(xy, _)| ((xy[0] / 256) as u16, (xy[1] / 256) as u16))
                .unwrap_or(old_cell)
        };
        let (xy, _) = sample.transform(family, &step.new_progress, head)?;
        let paid_facing = call
            .live_facing_sample(step.new_progress.cursor())
            .and_then(|point| point.transform(family, &step.new_progress, head))
            .map(|(_, f)| f);
        let target_coord = DriveCoord {
            x: xy[0],
            y: xy[1],
            z: if family == TrackFamily::Ship {
                0
            } else {
                actual.z
            },
        };
        step.place(
            view,
            entity,
            status,
            target_coord,
            previous_track_cell,
            &mut on_bridge,
            allow_cross_cell,
        )?;
        step.new_pos
            .set_height(on_bridge, 0, view.entry.terrain, view.path_grid);
        if let Some(f) = paid_facing {
            step.new_facing.snap(u16::from(f) << 8, frame);
        }
        step.moved_steps = step.moved_steps.saturating_add(1);
        if call.is_at_occupation_handoff(&step.new_progress) {
            if step.unmark_handoff.is_some() {
                return None;
            }
            let coord = super::ground_pose::position_world_coord(&step.new_pos);
            step.unmark_handoff = Some(super::foot_mark::raw_occupation_plane(
                coord,
                false,
                view.entry.terrain,
                view.path_grid,
            ));
        }
        // The ordered pass owns the live cell checks at both forks.
        if chain_allowed
            && (call.is_at_chain_cursor(&step.new_progress)
                || (family == TrackFamily::Drive
                    && view.entry.rules.general.astar_corridor
                    && super::track_host::at_merge_fork(sample.raw_index, sample.cursor)))
        {
            return None;
        }
        call.finish_surviving_point(&mut step.new_progress);
    }

    call.store_residual(&mut step.new_progress);
    let current = super::ground_pose::position_world_coord(&step.new_pos);
    if let Some(tail) =
        super::track_process::residual_step(&step.new_progress, family, current, head)
    {
        let matches = |left: DriveCoord, right: DriveCoord| {
            if let Some(terrain) = view.entry.terrain {
                terrain.native_cell_identity(((left.x / 256) as i16, (left.y / 256) as i16))
                    == terrain
                        .native_cell_identity(((right.x / 256) as i16, (right.y / 256) as i16))
            } else {
                ((left.x / 256) as u16, (left.y / 256) as u16)
                    == ((right.x / 256) as u16, (right.y / 256) as u16)
            }
        };
        let chosen = tail.choose(
            matches(tail.interpolated, tail.current),
            matches(tail.interpolated, tail.full),
            step.new_progress.residual(),
        );
        let old = (step.new_pos.rx(), step.new_pos.ry());
        step.place(
            view,
            entity,
            status,
            chosen,
            old,
            &mut on_bridge,
            allow_cross_cell && !occ_enabled,
        )?;
    }
    Some((step, None))
}

#[allow(clippy::too_many_arguments)]
fn compute_track_fresh_accept(
    view: &ParallelMoveView<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    family: TrackFamily,
    motion: &TrackMotion,
    slope: Option<u8>,
    latch: Option<bool>,
    bridge_mismatch: bool,
    direction: u8,
    current: DriveCoord,
    candidate: DriveCoord,
    cell: (i16, i16),
    height: i32,
    object: &crate::rules::object_type::ObjectType,
    overlay: Option<crate::rules::overlay_types::OverlayId>,
    terrain: &ResolvedTerrainGrid,
    cells: &NativeCellQuery<'_>,
    ready_directions: Option<&[i32]>,
    allow_retry: bool,
    force_single: bool,
) -> MovePlan {
    // OpenTopped riders and parasites (Ares form or Fix Original Gameplay
    // Bugs, `parasite_follows_set_location`) move with `foot_set_location`.
    if cell.0 < 0
        || cell.1 < 0
        || (view.entry.rules.parasite_follows_set_location() && entity.parasite().eater().is_some())
        || entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty())
    {
        return MovePlan::Deferred;
    }
    let mut progress = motion.track();
    if progress.turn_index() >= 64 {
        return MovePlan::Deferred;
    }
    let crush_overlay = overlay.is_some_and(|ov| {
        super::track_fresh::overlay_flags(Some(view.entry.rules.overlay_registry()), ov)
            .is_some_and(|(crushable, wall)| {
                crushable || (wall && object.movement_zone == MovementZone::CrusherAll)
            })
    });
    let native_cell = cells.lookup(cell);
    let level = i32::from(cells.ground_fields(native_cell).0 as i8);
    let fixed_deck = terrain
        .corrected_high_bridge_deck_at(native_cell)
        .map(i32::from);
    let road = fixed_deck == Some(height) || (height - level).abs() >= 2;
    let height2 = if road { height } else { level };
    let damaged_speed = view.entry.rules.damaged_speed_for(object);
    let status = view.entry.entities.status_at(slot);
    let Some(fresh_target) = super::track_speed::fresh_track_target_pure(
        entity,
        view.entry.entities.health_at(slot),
        status.on_bridge(),
        object.strength,
        view.entry.rules,
        terrain,
        view.path_grid,
        &view.terrain_speed_config,
        (cell.0 as u16, cell.1 as u16),
        road,
        damaged_speed,
    ) else {
        return MovePlan::Deferred;
    };
    // Match `track_crusher_pre_scatter`: defer whenever a crusher enters a cell holding infantry.
    let first_deck = cells.flags(native_cell) & 0x100 != 0 && {
        let here = cells.lookup_world(current.x, current.y);
        let deck_level = fixed_deck.unwrap_or(level + BRIDGE_DECK_HEIGHT_LEVELS);
        status.on_bridge() || i32::from(cells.ground_fields(here).0 as i8) == deck_level
    };
    let first_layer = if first_deck {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let first_key = RawCellKey::from_native(terrain, native_cell);
    let RawCellKey::Real(..) = first_key else {
        return MovePlan::Deferred;
    };
    if view.entry.raw_occupation.bits_at(first_key, first_layer) & 0x1F != 0 {
        return MovePlan::Deferred;
    }
    let remaining = entity.navigation.path_replay().remaining_directions();
    let dir_at = |idx: usize| -> Option<u8> {
        if let Some(dirs) = ready_directions {
            // `install_directions` caps at 24 words.
            (idx < 24)
                .then(|| dirs.get(idx).copied().and_then(|w| u8::try_from(w).ok()))
                .flatten()
        } else {
            remaining.get(idx).copied()
        }
    };
    let mut second = dir_at(1).map_or(-1, i32::from);
    if second == -1 {
        let destination = super::track_path::track_destination_or_null(entity);
        let distance = cell_kernel::native_xyz_distance(
            current.x.wrapping_sub(destination.x),
            current.y.wrapping_sub(destination.y),
            current.z.wrapping_sub(destination.z),
        );
        if distance > 0x200
            && !view
                .path_batch
                .is_some_and(|batch| batch.finish_segment(entity, object.is_train))
        {
            return MovePlan::Deferred;
        }
        second = i32::from(direction);
    }
    let mut second = normalize_second_direction(i32::from(direction), second, force_single);
    let is_straight_for = |target_cell: (i16, i16)| -> bool {
        crush_overlay
            || match super::track_fresh::track_overlay(
                view.entry.terrain,
                view.entry.overlays,
                target_cell,
            ) {
                Some(ov) => {
                    let (crushable, wall) = super::track_fresh::overlay_flags(
                        Some(view.entry.rules.overlay_registry()),
                        ov,
                    )
                    .unwrap_or((false, false));
                    crushable
                        || (object.movement_zone == MovementZone::CrusherAll
                            && (wall
                                || (family == TrackFamily::Drive
                                    && target_cell.0 >= 0
                                    && target_cell.1 >= 0
                                    && view
                                        .entry
                                        .occupancy
                                        .first_category_on_layer(
                                            target_cell.0 as u16,
                                            target_cell.1 as u16,
                                            MovementLayer::Ground,
                                            EntityCategory::Unit,
                                            view.entry.entities,
                                        )
                                        .is_some())))
                }
                None => false,
            }
    };
    let (dx2, dy2) = crate::util::direction::DIRECTION_DELTAS[(second & 7) as usize];
    let next_cell = (cell.0 + dx2 as i16, cell.1 + dy2 as i16);
    let mut straight = is_straight_for(next_cell);
    if straight {
        second = i32::from(direction);
    }
    let mut turn_index = super::drive_track::fresh_turn_index(direction, second as u8);
    let two_node = super::drive_track::turn_track_at(turn_index)
        .is_some_and(|turn| turn.flags & super::drive_track::TURN_TRACK_TURNS_FLAG != 0);
    if crate::sim::crates::crate_pickup_due(
        view.entry.playfield_bounds,
        view.playfield_size_height,
        view.entry.terrain,
        view.dummy,
        view.entry.overlays,
        view.entry.rules.overlay_registry(),
        cell,
    ) {
        return MovePlan::Deferred;
    }
    let install_batched_path = ready_directions.is_some();
    let defer_for_retry = |asked| view.defer(slot, entity, asked, install_batched_path);
    let (accepted_head, accepted_cell, claim_plane, corner_cell, consumed, extra_bridge_latch) =
        if !two_node {
            let claim_plane = super::foot_mark::raw_occupation_plane(
                candidate,
                true,
                view.entry.terrain,
                view.path_grid,
            );
            (candidate, cell, claim_plane, None, 1u8, false)
        } else {
            let second_candidate = super::track_head::offset_head(candidate, second as u8);
            let second_cell = coord_cell(second_candidate);
            if second_cell.0 < 0
                || second_cell.1 < 0
                || second_cell == cell
                || !matches!(
                    RawCellKey::from_native(terrain, cells.lookup(second_cell)),
                    RawCellKey::Real(..)
                )
            {
                return MovePlan::Deferred;
            }
            let Ok(code) = view.entry.admit_step(
                slot,
                entity,
                terrain.native_cell_identity(second_cell),
                InfantryEntryArgs {
                    direction: i32::from(second as u8),
                    height: height2,
                    previous_cell: None,
                },
            ) else {
                return MovePlan::Deferred;
            };
            let raw_code2 = super::track_fresh::crossing_priority(
                view.entry.occupancy,
                view.entry.entities,
                id,
                view.entry.rules,
                second_cell,
                second as u8,
                code,
            );
            let overlay2 = super::track_fresh::track_overlay(
                view.entry.terrain,
                view.entry.overlays,
                second_cell,
            );
            let Some(code2) = coerce_entry_code(
                raw_code2,
                object.is_train,
                object.crusher,
                overlay2.map_or(-1, i32::from),
            ) else {
                return MovePlan::Deferred;
            };
            let Some(dispatch2) = dispatch_entry(FreshStage::Second, code2, allow_retry, true)
            else {
                return MovePlan::Deferred;
            };
            match dispatch2 {
                FreshDispatch::Accept => {
                    if crate::sim::crates::crate_pickup_due(
                        view.entry.playfield_bounds,
                        view.playfield_size_height,
                        view.entry.terrain,
                        view.dummy,
                        view.entry.overlays,
                        view.entry.rules.overlay_registry(),
                        second_cell,
                    ) {
                        return MovePlan::Deferred;
                    }
                    let (claim_at, claim_layer) = super::foot_mark::raw_occupation_plane(
                        second_candidate,
                        true,
                        view.entry.terrain,
                        view.path_grid,
                    );
                    if view
                        .entry
                        .raw_occupation
                        .bits_at(RawCellKey::Real(claim_at.0, claim_at.1), claim_layer)
                        & (VEHICLE_OCCUPATION_BIT | 0x1F)
                        != 0
                    {
                        return MovePlan::Deferred;
                    }
                    (
                        second_candidate,
                        second_cell,
                        (claim_at, claim_layer),
                        Some(((cell.0 as u16, cell.1 as u16), first_layer)),
                        2u8,
                        true,
                    )
                }
                FreshDispatch::Retry(_) => {
                    // Second-stage code 2 retries the exact same first cell with
                    // `force_single = true`, taking the 1-cell straight track.
                    if install_batched_path
                        && matches!(entity.navigation.nav_com(), Some(NavTargetRef::Object { .. }))
                    {
                        return MovePlan::Deferred;
                    }
                    let (dx1, dy1) =
                        crate::util::direction::DIRECTION_DELTAS[usize::from(direction & 7)];
                    straight = is_straight_for((cell.0 + dx1 as i16, cell.1 + dy1 as i16));
                    turn_index = super::drive_track::fresh_turn_index(direction, direction);
                    let claim_plane = super::foot_mark::raw_occupation_plane(
                        candidate,
                        true,
                        view.entry.terrain,
                        view.path_grid,
                    );
                    (candidate, cell, claim_plane, None, 1u8, false)
                }
                FreshDispatch::ClearSecondThenRetry(single) => {
                    let frame = view.entry.session.binary_frame();
                    let timer_expired = install_batched_path
                        || entity
                            .navigation
                            .path_runtime()
                            .movement_timer()
                            .expired(frame as i32);
                    let defer_path = if timer_expired {
                        let Some(req) = defer_for_retry(WaitingRequest::StraightReentry {
                            allow_retry: single.allow_retry,
                        }) else {
                            return MovePlan::Deferred;
                        };
                        Some(req)
                    } else {
                        None
                    };
                    return MovePlan::Pure {
                        slot,
                        update: PureMove::TrackFreshRetry {
                            family,
                            slope,
                            latch,
                            bridge_mismatch,
                            install_batched_path,
                            clear_track_head: false,
                            expire_timer: false,
                            retire_selector: true,
                            select_turn_index: Some(turn_index as u8),
                            drive_straight: (family == TrackFamily::Drive).then_some(straight),
                            fresh_target: Some(fresh_target),
                            defer_path,
                        },
                    };
                }
                FreshDispatch::ScatterOrStop { retry: Some(_), .. }
                | FreshDispatch::SecondRetryOrStop { retry: Some(_) }
                    if !motion.track_valid() =>
                {
                    let Some(req) = defer_for_retry(WaitingRequest::RetryRecursion) else {
                        return MovePlan::Deferred;
                    };
                    return MovePlan::Pure {
                        slot,
                        update: PureMove::TrackFreshRetry {
                            family,
                            slope,
                            latch,
                            bridge_mismatch,
                            install_batched_path,
                            clear_track_head: false,
                            expire_timer: true,
                            retire_selector: false,
                            select_turn_index: Some(turn_index as u8),
                            drive_straight: (family == TrackFamily::Drive).then_some(straight),
                            fresh_target: Some(fresh_target),
                            defer_path: Some(req),
                        },
                    };
                }
                _ => return MovePlan::Deferred,
            }
        };
    if accepted_cell == (entity.position.rx() as i16, entity.position.ry() as i16) {
        return MovePlan::Deferred;
    }

    // Immediate post-fresh `Process_Track` (cursor 0) evaluated purely.
    progress.select_fresh(turn_index);
    progress.accept_fresh();
    let handoff_coord =
        super::track_process::track_handoff_coord(family, &progress, accepted_head, current.z);
    let handoff_plane = if let Some(handoff) = handoff_coord {
        if handoff.x < 0 || handoff.y < 0 {
            return MovePlan::Deferred;
        }
        let (h_at, h_layer) = super::foot_mark::raw_occupation_plane(
            handoff,
            true,
            view.entry.terrain,
            view.path_grid,
        );
        if !matches!(
            RawCellKey::from_native(terrain, cells.lookup((h_at.0 as i16, h_at.1 as i16))),
            RawCellKey::Real(..)
        ) || view
            .entry
            .raw_occupation
            .bits_at(RawCellKey::Real(h_at.0, h_at.1), h_layer)
            & (VEHICLE_OCCUPATION_BIT | 0x1F)
            != 0
        {
            return MovePlan::Deferred;
        }
        Some((h_at, h_layer))
    } else {
        None
    };
    let mover_facts = view.entry.entities.mover_facts_at(slot);
    let Some(speed) = super::track_speed::advance_pure_with_track(
        entity,
        status.on_bridge(),
        mover_facts,
        Some(object),
        view.entry.rules,
        view.entry.houses,
        view.entry.terrain,
        view.path_grid,
        family,
        progress.turn_index(),
        Some(fresh_target),
    ) else {
        return MovePlan::Deferred;
    };
    if speed.first_car.is_some() {
        return MovePlan::Deferred;
    }
    let first_dir_after = dir_at(usize::from(consumed));
    let allow_cross_cell = !object.is_train && !(family == TrackFamily::Drive && straight);
    let Some((mut step, None)) = plan_track_step(
        view,
        id,
        entity,
        status,
        view.entry.entities.body_facing_at(slot),
        view.entry.entities.foot_occupation_enabled_at(slot),
        speed,
        progress,
        accepted_head,
        slope,
        first_dir_after,
        allow_cross_cell,
    ) else {
        return MovePlan::Deferred;
    };
    // A terminal first step needs the ordered destination callbacks.
    step.new_target = Some(step.new_target.unwrap_or(fresh_target));
    MovePlan::Pure {
        slot,
        update: PureMove::Track {
            step: Box::new(step),
            start: Some(TrackStart {
                latch,
                bridge_mismatch: bridge_mismatch || extra_bridge_latch,
                drive_straight: straight,
                accepted_head,
                accepted_cell,
                claim_plane,
                handoff_plane,
                corner_cell,
                consumed,
                install_batched_path,
            }),
        },
    }
}

fn compute_active_track(
    view: &ParallelMoveView<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    status: HotStatus,
    family: TrackFamily,
    motion: &TrackMotion,
    slope: Option<u8>,
) -> Decision {
    // OpenTopped riders and parasites (Ares form or Fix Original Gameplay
    // Bugs, `parasite_follows_set_location`) move with `foot_set_location`.
    if (view.entry.rules.parasite_follows_set_location() && entity.parasite().eater().is_some())
        || entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty())
    {
        return Decision::Ordered(MovePlan::Deferred);
    }
    debug_assert!(motion.active());
    let progress = motion.track();
    let object = view
        .entry
        .interner
        .object_type(entity.type_ref(), view.entry.rules);
    if motion.turn_latched() && !object.is_some_and(|o| o.has_turret) {
        let rest_speed_zero = track_rest_speed_writes(entity, status, motion);
        return Decision::Ordered(MovePlan::Pure {
            slot,
            update: TrackStop::Waiting(None).pose(family, slope, None, true, rest_speed_zero),
        });
    }
    let mover_facts = view.entry.entities.mover_facts_at(slot);
    let Some(speed) = super::track_speed::advance_pure(
        entity,
        status.on_bridge(),
        mover_facts,
        object,
        view.entry.rules,
        view.entry.houses,
        view.entry.terrain,
        view.path_grid,
    ) else {
        return Decision::Ordered(MovePlan::Deferred);
    };
    if speed.first_car.is_some() {
        return Decision::Ordered(MovePlan::Deferred);
    }

    let head = motion.head_to().unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    let allow_cross_cell = object.is_some_and(|obj| !obj.is_train)
        && !(family == TrackFamily::Drive && motion.straight());
    let Some((step, terminal)) = plan_track_step(
        view,
        id,
        entity,
        status,
        view.entry.entities.body_facing_at(slot),
        view.entry.entities.foot_occupation_enabled_at(slot),
        speed,
        progress,
        head,
        slope,
        entity.navigation.path_replay().first_direction(),
        allow_cross_cell,
    ) else {
        return Decision::Ordered(MovePlan::Deferred);
    };

    if let Some(fresh) = terminal {
        if slope.is_some() || !allow_cross_cell || entity.navigation.destination_setter_owed() {
            return Decision::Ordered(MovePlan::Deferred);
        }
        return Decision::Ordered(MovePlan::Arrival(Arrival::Track(Box::new(TrackEnd {
            step,
            fresh,
            bonus: super::foot_speed::owner_speed_bonus(view.entry.houses, entity, object),
        }))));
    }
    Decision::active(slot, step, view.entry.rules.ares_form())
}

fn track_rest_speed_writes(entity: &GameEntity, status: HotStatus, motion: &TrackMotion) -> bool {
    motion.destination().is_none()
        && motion.head_to().is_none()
        && entity.foot_speed.speed_fraction_is_positive()
        && status.is_object_alive()
        && entity.navigation.path_replay().first_direction().is_none()
}

fn cell_has_gate(view: &ParallelMoveView<'_>, cell: (i16, i16), mover_id: u64) -> bool {
    if cell.0 < 0 || cell.1 < 0 {
        return false;
    }
    let Some(occ) = view.entry.occupancy.get(cell.0 as u16, cell.1 as u16) else {
        return false;
    };
    occ.iter_layer(MovementLayer::Ground).any(|occupant| {
        occupant.is_building
            && occupant.entity_id != mover_id
            && view
                .entry
                .entities
                .get(occupant.entity_id)
                .filter(|other| other.category().is_structure())
                .and_then(|other| {
                    view.entry
                        .interner
                        .object_type(other.type_ref(), view.entry.rules)
                })
                .is_some_and(|obj| obj.gate)
    })
}

// ---------------------------------------------------------------------------
// Direct-slot commit of pure movement updates
// ---------------------------------------------------------------------------

/// Push the deferral `request` the worker answered for `id`'s `asked`, with
/// `slot`, the slot of `id`'s Foot ([`register_deferred_path_search_at`]);
/// asked again here, the check answers the same. A code-2 re-path may pass
/// its answer as `asked`: that asks the same.
fn register_deferred(
    path_batch: &mut Option<PathBatch>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    entities: &EntityStore,
    slot: EntitySlot,
    id: u64,
    asked: WaitingRequest,
    request: WaitingRequest,
) {
    debug_assert!(
        entities.get(id).is_some_and(|foot| deferred_path_request(
            path_batch.as_ref(),
            resolved_terrain,
            overlay_grid,
            foot,
            Some(slot),
            asked,
            false,
        ) == Some(request)),
        "a pure deferral of {id} registers as its worker answered"
    );
    register_deferred_path_search_at(path_batch, slot, id, request);
}

#[inline]
fn raw_mark_track_on_entity(
    raw_cell_occupation: &mut RawCellOccupationGrid,
    entity: &mut GameEntity,
    at: (u16, u16),
    layer: MovementLayer,
    put: bool,
    ares_form: bool,
) {
    let on_deck = layer == MovementLayer::Bridge;
    if put {
        if ares_form {
            entity.mark_ares_alt_occupation(on_deck);
        }
        if on_deck {
            raw_cell_occupation.mark_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT);
        } else {
            raw_cell_occupation.mark_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT);
        }
        return;
    }
    let (mut deck, mut ground) = (on_deck, !on_deck);
    if ares_form && let Some(last) = entity.take_ares_alt_occupation() {
        deck |= last;
        ground |= !last;
    }
    if deck {
        raw_cell_occupation.clear_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT);
    }
    if ground {
        raw_cell_occupation.clear_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT);
    }
}

fn verify_turn_complete_empty(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    slot: EntitySlot,
    id: u64,
    latch: Option<bool>,
) -> bool {
    if latch != Some(false) {
        return true;
    }
    let Some((slot, entity)) = entities.get_at_slot(slot, id) else {
        return true;
    };
    let layer = if entities.status_at(slot).on_bridge() {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    occupancy
        .get(entity.position.rx(), entity.position.ry())
        .is_none_or(|list| list.iter_layer(layer).all(|occ| occ.entity_id == id))
}

/// The same native route installation source-list predicate. No file
/// member bypasses its original ordered visit. A shared source embeds a
/// real list edit; lack of a valid own member refuses the entire workset.
fn closed_ready_route_source(
    entities:&EntityStore,occupancy:&OccupancyGrid,path_batch:Option<&PathBatch>,
    slot:EntitySlot,id:u64,pos:(u16,u16),
)->Option<Option<crate::sim::occupancy::ClosedRouteReorder>> {
    let batch=path_batch?;
    if batch.in_file(id) || !super::path_batch::ready_route_available(Some(batch), id) {
        return None;
    }
    let layer=if entities.status_at(slot).on_bridge(){MovementLayer::Bridge}else{MovementLayer::Ground};
    if occupancy.get(pos.0,pos.1).is_some_and(|list|list.iter_layer(layer).nth(1).is_some()) {
        let edit=crate::sim::occupancy::ClosedRouteReorder {
            actor:id,slot,cell:pos,layer,sub_cell:entities.get(id)?.sub_cell(),
        };
        if !occupancy.closed_route_reorders_valid(&[edit]) {return None;}
        Some(Some(edit))
    }else{Some(None)}
}

fn install_batched_route(
    path_batch: &mut Option<PathBatch>,
    occupancy: &mut OccupancyGrid,
    entity: &mut GameEntity,
    on_bridge: bool,
    slot: EntitySlot,
    id: u64,
    binary_frame: u32,
    mode: BatchedPathInstall,
) {
    let Some(directions) = claim_and_take_ready_batched_route(path_batch, id) else {
        debug_assert!(
            false,
            "pure batched-route commit for {id} must find its peeked ready route"
        );
        return;
    };
    let rx = entity.position.rx();
    let ry = entity.position.ry();
    let layer = if on_bridge {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    // Replicate `Mark(UP)` + `Mark(DOWN)` prepend order on multi-occupant cells.
    if occupancy
        .get(rx, ry)
        .is_some_and(|list| list.iter_layer(layer).nth(1).is_some())
    {
        occupancy.remove_on_layer(rx, ry, id, layer);
        occupancy.add_with_slot(
            rx,
            ry,
            id,
            Some(slot),
            layer,
            entity.sub_cell(),
            CellListInsertion::PrependNonBuilding,
        );
    }
    apply_batched_route_actor(entity,&directions,binary_frame,mode);
}

/// Shared native route installation kernel. The ordered receiver above
/// handles Mark UP/DOWN inline; the closed lane separately publishes
/// preflighted same-cell reorders and consumes the actual answer once.
fn apply_batched_route_actor(entity:&mut GameEntity,directions:&[i32],
    binary_frame:u32,mode:BatchedPathInstall) {
    let (rx,ry)=(entity.position.rx(),entity.position.ry());
    entity.navigation.path_replay_mut().install_directions(directions,false);
    entity.navigation.path_replay_mut().rebase((rx as i16,ry as i16));
    if mode==BatchedPathInstall::FreshRoute {
        let runtime=entity.navigation.path_runtime_mut();
        runtime.start_movement(binary_frame,0);
        runtime.reload_retries();
    }
}

#[allow(clippy::too_many_arguments)]
/// Original native clean walking cell crossing. The coordinator owns the
/// ordered Cell list edit; the actor store owns the pose. A regional slot
/// must never be inserted into the ordinary global occupancy hint field.
fn apply_walk_crossing_actor(
    entity:&mut GameEntity,mut hot:crate::sim::entity_store::MovementHotMut<'_>,
    update:&PureMove,
) {
    let &PureMove::WalkCrossCell{new_pos,new_facing,bridge_update,new_sub_cell,..}=update
        else {unreachable!("walk crossing actor kernel");};
    if let Some(loco) = entity.locomotor.as_mut() {
        loco.begin_walk_motion();
    }
    entity.foot_speed.set_speed_fraction(SIM_ONE);
    *hot.body_facing_mut() = new_facing;
    entity.position = new_pos;
    super::movement_bridge::apply_bridge_layer_state(
        &mut entity.locomotor,
        hot.on_bridge_mut(),
        bridge_update,
    );
    entity.seldom.sub_cell.hold(new_sub_cell);
    let runtime = entity.navigation.path_runtime_mut();
    runtime.clear_blockage();
    runtime.clear_scold_latch();
}

fn publish_walk_crossing(
    entities: &mut EntityStore,
    occupancy: &mut OccupancyGrid,
    hidden_occupation: &HiddenOccupationGrid,
    id: u64,
    slot: EntitySlot,
    occupancy_hint: Option<EntitySlot>,
    update: &PureMove,
) {
    let &PureMove::WalkCrossCell {
        old_cell, old_layer, new_cell, new_layer, new_sub_cell,..
    } = update else { unreachable!("walk crossing receiver requires WalkCrossCell"); };
    let cell_unhidden = hidden_occupation.entry_count() == 0
        || hidden_occupation.count(new_cell.0, new_cell.1) == 0;
    // This ordered native receiver has one actor and two real cell
    // recipients. Resolve all three before the first authoritative write.
    // No arbitrary callback or foreign worker runs between the grants.
    let address=if entities.regional_storage_enabled() {
        let address=entities.regional_address(id).expect("walk receiver actor owner");
        assert!(entities.regional_address_current(address));
        Some(address)
    } else {None};
    let owners=occupancy.regional_cell_owner(old_cell).map(|old_owner|
        (old_owner,occupancy.regional_cell_owner(new_cell).expect("regional new cell")));
    if let Some((old_owner,_))=owners {
        assert!(occupancy.remove_on_layer_owned(old_owner,old_cell,id,old_layer));
    } else {
        occupancy.remove_on_layer(old_cell.0,old_cell.1,id,old_layer);
    }
    let apply=|entity:&mut GameEntity,hot:crate::sim::entity_store::MovementHotMut<'_>|
        apply_walk_crossing_actor(entity,hot,update);
    if let Some(address)=address {
        entities.with_regional_movement(address,address.region(),cell_unhidden,apply)
            .expect("current walk receiver actor");
    } else {
        entities.edit_movement(slot,id,cell_unhidden,apply);
    }
    if let Some((old_owner,new_owner))=owners {
        assert!(occupancy.add_with_slot_owned(new_owner,new_cell,id,occupancy_hint,new_layer,
            Some(new_sub_cell),CellListInsertion::PrependNonBuilding));
        if old_owner!=new_owner {
            log::debug!("spatial_ordered_walk_receiver actor={id} old_owner={old_owner:?} new_owner={new_owner:?} actual_rows=true");
        }
    } else {
        occupancy.add_with_slot(new_cell.0,new_cell.1,id,occupancy_hint,new_layer,
            Some(new_sub_cell),CellListInsertion::PrependNonBuilding);
    }
}

/// The original ordered track pose kernel. The route receiver is the
/// only difference between the ordinary and closed ready-route lanes.
fn apply_ordered_track_pose(
    entity: &mut GameEntity,
    mut hot: crate::sim::entity_store::MovementHotMut<'_>,
    update: &PureMove,
    slope: Option<u8>,
    bridge: bool,
    binary_frame: u32,
    install: impl FnOnce(&mut GameEntity, bool),
) {
    let on_bridge = hot.status().on_bridge();
    if let Some(sampled) = slope {
        super::slope_transition::sample_process_entry(entity,on_bridge,sampled,binary_frame);
    }
    install(entity,on_bridge);
    if bridge {
        entity.seldom.runtime_bridge_transition.latch();
    }
    update.apply_pose(GroundPoseMut::borrow(entity,hot.body_facing_mut()),binary_frame);
}

/// Every ordered variant that expects to consume a planner-verified answer.
/// A refused closed phase must not let the ordered fallback publish a
/// movement head against a now absent/claimed route.
fn requires_ready_route(update: &PureMove) -> bool {
    match update {
        PureMove::WalkBlockedCode2 { route, .. }
        | PureMove::TrackBlockedCode2 { route, .. } => route.install.is_some(),
        PureMove::WalkFreshRetry { install_batched_path, .. }
        | PureMove::WalkFreshAccept { install_batched_path, .. }
        | PureMove::TrackFreshRetry { install_batched_path, .. }
        | PureMove::TrackTail {
            stop: TrackStop::Fresh { install_batched_path, .. }, ..
        } => *install_batched_path,
        PureMove::Track { start: Some(start), .. } => start.install_batched_path,
        _ => false,
    }
}

fn apply_pure_one(
    entities: &mut EntityStore,
    occupancy: &mut OccupancyGrid,
    hidden_occupation: &HiddenOccupationGrid,
    raw_cell_occupation: &mut RawCellOccupationGrid,
    path_batch: &mut Option<PathBatch>,
    locomotor_rests: &mut u64,
    claimed_vehicle_cells: &mut LookupSet<(u16, u16)>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    ares_form: bool,
    binary_frame: u32,
    id: u64,
    slot: EntitySlot,
    update: &PureMove,
) -> bool {
    if requires_ready_route(update)
        && !super::path_batch::ready_route_available(path_batch.as_ref(), id)
    {
        return false;
    }
    let cell_unhidden = |cell: (u16, u16)| {
        hidden_occupation.entry_count() == 0 || hidden_occupation.count(cell.0, cell.1) == 0
    };
    match update {
        PureMove::NoOp => {}
        &PureMove::RestingSlope { slope } => {
            *locomotor_rests += 1;
            if let Some(sampled) = slope {
                entities.edit_movement(slot, id, true, |entity, hot| {
                    super::slope_transition::sample_process_entry(
                        entity,
                        hot.status().on_bridge(),
                        sampled,
                        binary_frame,
                    );
                });
            }
        }
        &PureMove::WalkIdle { write } => {
            if write {
                entities.edit_movement(slot, id, true, |entity, _| {
                    super::walk_step::finish_idle(entity);
                });
            }
        }
        &PureMove::WalkClearDoing { write } => {
            if write {
                entities.edit_movement(slot, id, true, |entity, _| {
                    super::walk_admission::clear_walk_doing(entity);
                });
            }
        }
        &PureMove::WalkNoQueueDeferPath {
            write_clear_doing,
            request,
        } => {
            register_deferred(
                path_batch,
                resolved_terrain,
                overlay_grid,
                entities,
                slot,
                id,
                WaitingRequest::NoQueue,
                request,
            );
            if write_clear_doing {
                entities.edit_movement(slot, id, true, |entity, _| {
                    super::walk_admission::clear_walk_doing(entity);
                });
            }
        }
        PureMove::WalkWebbed => {
            entities.edit_movement(slot, id, true, |entity, _| {
                if let Some(loco) = entity.locomotor.as_mut() {
                    loco.stop_movement_animation();
                }
                entity.navigation.path_runtime_mut().clear_scold_latch();
            });
        }
        PureMove::WalkSameCell { .. } | PureMove::BlockedWait { .. } => {
            unreachable!("local steps and waits have their own movement streams")
        }
        PureMove::WalkCrossCell { .. } => {
            publish_walk_crossing(entities, occupancy, hidden_occupation,
                id, slot, Some(slot), update);
        }
        &PureMove::WalkBlockedCode2 {
            bridge_mismatch,
            route:
                BlockedRoute {
                    clock: new_runtime,
                    wait: defer_path,
                    install: install_batched_path,
                },
            write_clear_doing,
        } => {
            entities.edit_movement(slot, id, true, |entity, hot| {
                if let Some(mode) = install_batched_path {
                    install_batched_route(
                        path_batch,
                        occupancy,
                        entity,
                        hot.status().on_bridge(),
                        slot,
                        id,
                        binary_frame,
                        mode,
                    );
                }
                if bridge_mismatch {
                    entity.seldom.runtime_bridge_transition.latch();
                }
                if let Some(loco) = entity.locomotor.as_mut() {
                    loco.stop_movement_animation();
                }
                if write_clear_doing {
                    super::walk_admission::clear_walk_doing(entity);
                }
                *entity.navigation.path_runtime_mut() = new_runtime;
            });
            if let Some(request) = defer_path {
                register_deferred(
                    path_batch,
                    resolved_terrain,
                    overlay_grid,
                    entities,
                    slot,
                    id,
                    request,
                    request,
                );
            }
        }
        &PureMove::WalkFreshRetry {
            bridge_mismatch,
            install_batched_path,
            defer_path,
        } => {
            entities.edit_movement(slot, id, true, |entity, hot| {
                if install_batched_path {
                    install_batched_route(
                        path_batch,
                        occupancy,
                        entity,
                        hot.status().on_bridge(),
                        slot,
                        id,
                        binary_frame,
                        BatchedPathInstall::FreshRoute,
                    );
                }
                if bridge_mismatch {
                    entity.seldom.runtime_bridge_transition.latch();
                }
                if let Some(loco) = entity.locomotor.as_mut() {
                    loco.stop_movement_animation();
                    loco.set_step_head(None);
                }
                super::walk_admission::clear_walk_doing(entity);
                entity.clear_live_path_head();
                entity
                    .navigation
                    .path_runtime_mut()
                    .start_movement(binary_frame, 0);
            });
            register_deferred(
                path_batch,
                resolved_terrain,
                overlay_grid,
                entities,
                slot,
                id,
                defer_path,
                defer_path,
            );
        }
        &PureMove::WalkFreshAccept {
            bridge_mismatch,
            clear_cell,
            clear_layer,
            clear_mask,
            head,
            head_cell,
            head_layer,
            subcell_mask,
            owner,
            install_batched_path,
        } => {
            let head_key = RawCellKey::Real(head_cell.0, head_cell.1);
            let (live_bits, live_owner) = raw_cell_occupation.occupant_at(head_key, head_layer);
            let live_ground = if head_layer == MovementLayer::Bridge {
                raw_cell_occupation.bits_at(head_key, MovementLayer::Ground)
            } else {
                live_bits
            };
            if live_bits & (subcell_mask | VEHICLE_OCCUPATION_BIT) != 0
                || live_ground & INFANTRY_OCCUPATION_OBJECT_BIT != 0
                || live_owner.is_some_and(|existing| existing != owner)
                || claimed_vehicle_cells.contains(&head_cell)
            {
                return false;
            }
            raw_cell_occupation.write_occupant(
                RawCellKey::Real(clear_cell.0, clear_cell.1),
                clear_layer,
                clear_mask,
                Some(owner),
                false,
            );
            raw_cell_occupation.write_occupant(
                head_key,
                head_layer,
                subcell_mask,
                Some(owner),
                true,
            );
            entities.edit_movement(slot, id, true, |entity, mut hot| {
                let status = hot.status();
                if install_batched_path {
                    install_batched_route(
                        path_batch,
                        occupancy,
                        entity,
                        status.on_bridge(),
                        slot,
                        id,
                        binary_frame,
                        BatchedPathInstall::FreshRoute,
                    );
                }
                if bridge_mismatch {
                    entity.seldom.runtime_bridge_transition.latch();
                }
                if let Some(loco) = entity.locomotor.as_mut() {
                    loco.set_step_head(Some(head));
                }
                super::walk_head::finish_fresh_head(
                    entity,
                    status.is_object_alive(),
                    hot.body_facing_mut(),
                    binary_frame,
                );
            });
        }
        &PureMove::TrackTail { slope, .. }
        | &PureMove::TrackSetDest { slope, .. }
        | &PureMove::TrackBlockedCode2 { slope, .. } => {
            // Ordered steps first settle the reservation and the route.
            // Their pose is the same one a disjoint worker can publish.
            let (latch, install, bridge, wait) = match *update {
                PureMove::TrackSetDest { latch, .. }
                | PureMove::TrackTail {
                    latch,
                    stop: TrackStop::Idle,
                    ..
                } => (latch, None, false, None),
                PureMove::TrackTail {
                    latch,
                    stop:
                        TrackStop::Fresh {
                            install_batched_path,
                            bridge_mismatch,
                            ..
                        },
                    ..
                } => (
                    latch,
                    install_batched_path.then_some(BatchedPathInstall::FreshRoute),
                    bridge_mismatch,
                    None,
                ),
                PureMove::TrackTail {
                    latch,
                    stop: TrackStop::Waiting(request),
                    ..
                } => (
                    latch,
                    None,
                    false,
                    request.map(|request| (WaitingRequest::NoQueue, request)),
                ),
                PureMove::TrackBlockedCode2 {
                    latch,
                    route,
                    bridge_mismatch,
                    ..
                } => (
                    latch,
                    route.install,
                    bridge_mismatch,
                    route.wait.map(|request| (request, request)),
                ),
                _ => unreachable!(),
            };
            if !verify_turn_complete_empty(occupancy, entities, slot, id, latch) {
                return false;
            }
            entities.edit_movement(slot, id, true, |entity, hot| {
                apply_ordered_track_pose(entity,hot,update,slope,bridge,binary_frame,
                    |entity,on_bridge| {
                        if let Some(mode) = install {
                            install_batched_route(
                                path_batch,occupancy,entity,on_bridge,slot,id,binary_frame,mode,
                            );
                        }
                    });
            });
            if let Some((asked, request)) = wait {
                register_deferred(
                    path_batch,
                    resolved_terrain,
                    overlay_grid,
                    entities,
                    slot,
                    id,
                    asked,
                    request,
                );
            }
        }
        &PureMove::TrackFreshRetry {
            family,
            slope,
            latch,
            bridge_mismatch,
            install_batched_path,
            clear_track_head,
            expire_timer,
            retire_selector,
            select_turn_index,
            drive_straight,
            fresh_target,
            defer_path,
        } => {
            if !verify_turn_complete_empty(occupancy, entities, slot, id, latch) {
                return false;
            }
            entities.edit_movement(slot, id, true, |entity, hot| {
                let on_bridge = hot.status().on_bridge();
                if let Some(sampled) = slope {
                    super::slope_transition::sample_process_entry(
                        entity,
                        on_bridge,
                        sampled,
                        binary_frame,
                    );
                }
                if let Some(new_latched) = latch
                    && let Some(loco) = entity.locomotor.as_mut()
                {
                    loco.store_track_turn_latched(family, new_latched);
                }
                if install_batched_path {
                    install_batched_route(
                        path_batch,
                        occupancy,
                        entity,
                        on_bridge,
                        slot,
                        id,
                        binary_frame,
                        BatchedPathInstall::FreshRoute,
                    );
                }
                if bridge_mismatch {
                    entity.seldom.runtime_bridge_transition.latch();
                }
                if clear_track_head {
                    super::track_path::clear_track_head(entity);
                }
                if let Some(loco) = entity.locomotor.as_mut() {
                    if let Some(target) = fresh_target {
                        loco.ensure_installed_track_state();
                        loco.store_track_target_fraction_native(family, target);
                    }
                    if let Some(straight) = drive_straight {
                        loco.ensure_installed_track_state();
                        loco.store_drive_straight(straight);
                    }
                    if let Some(turn_index) = select_turn_index {
                        super::track_head::select_fresh_progress(loco, usize::from(turn_index));
                    }
                }
                entity.clear_live_path_head();
                if expire_timer {
                    entity
                        .navigation
                        .path_runtime_mut()
                        .start_movement(binary_frame, 0);
                }
                if let Some(loco) = entity.locomotor.as_mut()
                    && let Some(mut progress) = loco.track_progress(family)
                {
                    if retire_selector {
                        progress.retire_selector();
                    }
                    progress.clear_residual();
                    loco.store_track_progress(family, progress);
                }
            });
            if let Some(request) = defer_path {
                register_deferred(
                    path_batch,
                    resolved_terrain,
                    overlay_grid,
                    entities,
                    slot,
                    id,
                    request,
                    request,
                );
            }
        }
        PureMove::Track { step, start } => {
            if let Some(start) = start {
                if !verify_turn_complete_empty(occupancy, entities, slot, id, start.latch) {
                    return false;
                }
                let cells = [
                    Some(start.claim_plane),
                    start.handoff_plane,
                    start.corner_cell,
                ];
                if cells.into_iter().flatten().any(|(at, layer)| {
                    claimed_vehicle_cells.contains(&at)
                        || raw_cell_occupation.bits_at(RawCellKey::Real(at.0, at.1), layer)
                            & (VEHICLE_OCCUPATION_BIT | 0x1f)
                            != 0
                }) {
                    return false;
                }
                claimed_vehicle_cells.extend(cells.into_iter().flatten().map(|(at, _)| at));
            }
            let TrackStep {
                family,
                slope,
                unmark_start,
                unmark_handoff,
                crossing,
                ..
            } = **step;
            let preserve_steady = crossing.is_none_or(|c| cell_unhidden(c.new_cell));
            let crossing_sub_cell = entities
                .edit_movement(slot, id, preserve_steady, |entity, mut hot| {
                    let on_bridge = hot.status().on_bridge();
                    if let Some(sampled) = slope {
                        super::slope_transition::sample_process_entry(
                            entity,
                            on_bridge,
                            sampled,
                            binary_frame,
                        );
                    }
                    if let Some(TrackStart {
                        latch,
                        bridge_mismatch,
                        accepted_cell,
                        consumed,
                        claim_plane,
                        handoff_plane,
                        install_batched_path,
                        ..
                    }) = *start
                    {
                        if let Some(new_latched) = latch
                            && let Some(loco) = entity.locomotor.as_mut()
                        {
                            loco.store_track_turn_latched(family, new_latched);
                        }
                        if install_batched_path {
                            install_batched_route(
                                path_batch,
                                occupancy,
                                entity,
                                on_bridge,
                                slot,
                                id,
                                binary_frame,
                                BatchedPathInstall::FreshRoute,
                            );
                        }
                        if bridge_mismatch {
                            entity.seldom.runtime_bridge_transition.latch();
                        }
                        entity.navigation.path_runtime_mut().clear_scold_latch();
                        entity
                            .navigation
                            .path_replay_mut()
                            .accept(accepted_cell, usize::from(consumed));
                        // Ares keeps the last plane marked. A two-point
                        // turn reserves the handoff before its final cell.
                        for (at, layer) in handoff_plane.into_iter().chain([claim_plane]) {
                            raw_mark_track_on_entity(
                                raw_cell_occupation,
                                entity,
                                at,
                                layer,
                                true,
                                ares_form,
                            );
                        }
                    }
                    if let Some((at, layer)) = unmark_start {
                        raw_mark_track_on_entity(
                            raw_cell_occupation,
                            entity,
                            at,
                            layer,
                            false,
                            ares_form,
                        );
                        entity.navigation.path_runtime_mut().clear_blockage();
                    }
                    step.apply_motion(
                        GroundPoseMut::borrow(entity, hot.body_facing_mut()),
                        start.as_ref(),
                    );
                    let sub_cell = if let Some(c) = crossing {
                        super::movement_bridge::apply_bridge_layer_state(
                            &mut entity.locomotor,
                            hot.on_bridge_mut(),
                            c.bridge_update,
                        );
                        entity.sub_cell()
                    } else {
                        None
                    };
                    if let Some((at, layer)) = unmark_handoff {
                        raw_mark_track_on_entity(
                            raw_cell_occupation,
                            entity,
                            at,
                            layer,
                            false,
                            ares_form,
                        );
                    }
                    sub_cell
                })
                .flatten();
            if unmark_start.is_some() {
                entities.suspend_foot_occupation_at_slot(slot, id);
            }
            if let Some(c) = crossing {
                occupancy.remove_on_layer(c.old_cell.0, c.old_cell.1, id, c.old_layer);
                occupancy.add_with_slot(
                    c.new_cell.0,
                    c.new_cell.1,
                    id,
                    Some(slot),
                    c.new_layer,
                    crossing_sub_cell,
                    CellListInsertion::PrependNonBuilding,
                );
            }
        }
    }
    true
}

#[cfg(all(test, tests_sim_movement))]
mod tests;
