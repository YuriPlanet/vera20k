// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Narrow-component parallel ECS movement phase and post-movement body-frame /
//! move-sound evaluation.
//!
//! Splits per-frame Foot movement into:
//! 1. [`compute_movement_batch`]: read-only parallel computation over narrow
//!    component/map borrows producing either a direct per-slot [`PureMove`]
//!    update or [`MovePlan::Deferred`] for cell crossings, track ends,
//!    arrivals, `PerCell` callbacks, and fresh-cell occupancy claims.
//! 2. [`apply_pure_movement_batch`]: deterministic direct-slot commit of pure
//!    updates and deferred path-batch registrations, leaving only the deferred
//!    movers for exclusive world commit in deterministic order.
//! 3. [`evaluate_post_move_resolved`]: parallel
//!    evaluation of `foot_body_frame_due` and `MoveSound` transitions followed
//!    by direct-slot SoA counter commits.
//!
//! ## Dependency rules
//! - Part of `sim/movement/`; takes only narrow component/map borrows and never
//!   names `Simulation`.
//! - Every parallel cell query executes inside `SharedCellDummy::detached_stamps`;
//!   any item that stamps the fallback Dummy falls back to `MovePlan::Deferred`
//!   so the simulation thread stamps the canonical Dummy in deterministic order.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{
    DetachedRun, NativeCellQuery, ResolvedTerrainGrid, SharedCellDummy,
};
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::mission_data::MissionType;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel::{
    self, CellQueryPoint, INFANTRY_OCCUPATION_OBJECT_BIT, INFANTRY_OCCUPATION_VEHICLE_BIT,
};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, FootPathRuntime, NavTargetRef, Position, TrackProgress};
use crate::sim::entity_store::{EntitySlot, EntityStore, GroundPoseMut, GroundSteps, HotStatus};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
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
    code2_ladder_destination, deferred_path_request, deferred_path_request_after_claim,
    peek_ready_batched_route, register_deferred_path_search_at,
};
use crate::sim::movement::track_fresh_dispatch::{
    FreshDispatch, FreshStage, coerce_entry_code, dispatch_entry, normalize_second_direction,
};
use crate::sim::movement::track_process::{TrackFamily, TrackPayment, TrackProcess};
use crate::sim::movement::{MovementTickStats, SpeedRules};
use crate::sim::occupancy::{
    CellListInsertion, HiddenOccupationGrid, OccupancyGrid, RawCellKey, RawCellOccupationGrid,
    VEHICLE_OCCUPATION_BIT, infantry_raw_occupation_mask,
};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::EntryFacts;
use crate::sim::world::EntryReadContext;
use crate::sim::world::MoveSoundPlan;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::plan_move_sound_with_facts;
use crate::util::direction::TUBE_STEP_DIRECTION;
use crate::util::fixed_math::{SIM_ONE, SIM_ZERO, SimFixed};
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS;
use crate::util::lookup_hash::LookupSet;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

/// One live, awake, non-tube Foot scheduled for the parallel movement phase.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MoveCandidate {
    pub(crate) id: u64,
    pub(crate) slot: EntitySlot,
    pub(crate) entered_quiet: bool,
    pub(crate) body_frame_before_process: Option<u32>,
}

/// Read-only narrow-component view consumed by [`compute_movement_batch`].
pub(crate) struct ParallelMoveView<'a> {
    pub(crate) entities: &'a EntityStore,
    pub(crate) spawn_managers: &'a crate::sim::spawn_manager::SpawnManagerStore,
    pub(crate) slave_managers: &'a crate::sim::slave_manager::SlaveManagerStore,
    pub(crate) occupancy: &'a OccupancyGrid,
    pub(crate) raw_cell_occupation: &'a RawCellOccupationGrid,
    pub(crate) terrain_objects: &'a TerrainObjectStore,
    pub(crate) interner: &'a StringInterner,
    pub(crate) session: &'a ScenarioSession,
    pub(crate) debug_tools: &'a DebugTools,
    pub(crate) fog: &'a FogState,
    pub(crate) alliances: &'a HouseAlliances,
    pub(crate) teams: &'a dyn TeamRoster,
    pub(crate) houses: &'a Houses,
    pub(crate) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(crate) path_grid: Option<&'a PathGrid>,
    pub(crate) zone_grid: Option<&'a ZoneGrid>,
    pub(crate) overlay_grid: Option<&'a OverlayGrid>,
    pub(crate) ares_firestorm: &'a FirestormHouses,
    pub(crate) path_batch: Option<&'a PathBatch>,
    pub(crate) entry_facts: Option<&'a EntryFacts>,
    pub(crate) terrain_speed_config: TerrainSpeedConfig,
    pub(crate) playfield_bounds: Option<PlayfieldBounds>,
    pub(crate) playfield_size_height: Option<i32>,
    pub(crate) object_placement_scope_depth: u32,
    pub(crate) module_motion_active: bool,
    pub(crate) module_path_found_active: bool,
    pub(crate) structure_navigation_cells: &'a crate::sim::world::StructureNavigationCells,
    pub(crate) rules: &'a RuleSet,
    pub(crate) dummy: &'a SharedCellDummy,
}

impl ParallelMoveView<'_> {
    #[inline]
    fn cell_recalc_clean(&self, cell: (u16, u16)) -> bool {
        let Some(terrain) = self.resolved_terrain else {
            return false;
        };
        let Some(overlays) = self.overlay_grid else {
            return true;
        };
        crate::sim::world::track_cell_recalc_is_clean(
            self.playfield_bounds,
            self.zone_grid,
            self.path_grid,
            self.structure_navigation_cells,
            terrain,
            overlays,
            self.rules.overlay_registry(),
            cell,
        )
    }
}

/// Pure single-cell boundary crossing computed in parallel for an active
/// Drive/Ship track step and committed directly into `OccupancyGrid`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrackCellCrossing {
    pub(crate) old_cell: (u16, u16),
    pub(crate) old_layer: MovementLayer,
    pub(crate) new_cell: (u16, u16),
    pub(crate) new_layer: MovementLayer,
    pub(crate) bridge_update: BridgeStateUpdate,
}

/// Which precomputed `path_batch` route commit semantics to apply before a pure
/// movement update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BatchedPathInstall {
    /// NoQueue / RetryRecursion / StraightReentry route: installs directions,
    /// rebases, sets movement timer to `(frame, 0)`, and reloads retries.
    FreshRoute,
    /// Code2Ladder route: installs directions and rebases; caller writes the
    /// final `new_runtime` (which carries `PathDelay`).
    Code2Route,
}

/// Output of parallel movement computation for one [`MoveCandidate`].
#[derive(Debug, Clone)]
pub(crate) enum MovePlan {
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
    step: TrackActiveSameCellPlan,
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
        GroundUpdate::track(&self.step).apply(pose, 0);
        (self.step.family, self.fresh, self.step.moved_steps)
    }
}

/// Motion and optional reservation changes from a vehicle already on a track.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrackActiveSameCellPlan {
    pub(crate) family: TrackFamily,
    pub(crate) slope: Option<u8>,
    pub(crate) new_pos: Position,
    pub(crate) new_facing: FacingClass,
    pub(crate) new_target: Option<NativeF64Bits>,
    pub(crate) new_applied_bits: Option<u64>,
    pub(crate) new_progress: TrackProgress,
    pub(crate) moved_steps: u32,
    pub(crate) unmark_start: Option<((u16, u16), MovementLayer)>,
    pub(crate) unmark_handoff: Option<((u16, u16), MovementLayer)>,
    pub(crate) crossing: Option<TrackCellCrossing>,
}

/// Motion, route and reservation changes for the first step of a track.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TrackFreshAcceptPlan {
    pub(crate) family: TrackFamily,
    pub(crate) slope: Option<u8>,
    pub(crate) latch: Option<bool>,
    pub(crate) bridge_mismatch: bool,
    pub(crate) drive_straight: bool,
    pub(crate) accepted_head: DriveCoord,
    pub(crate) accepted_cell: (i16, i16),
    pub(crate) claim_plane: ((u16, u16), MovementLayer),
    pub(crate) handoff_plane: Option<((u16, u16), MovementLayer)>,
    pub(crate) corner_cell: Option<((u16, u16), MovementLayer)>,
    pub(crate) consumed: u8,
    pub(crate) final_target: NativeF64Bits,
    pub(crate) new_applied_bits: Option<u64>,
    pub(crate) new_progress: TrackProgress,
    pub(crate) new_pos: Position,
    pub(crate) new_facing: FacingClass,
    pub(crate) moved_steps: u32,
    pub(crate) unmark_start: Option<((u16, u16), MovementLayer)>,
    pub(crate) unmark_handoff: Option<((u16, u16), MovementLayer)>,
    pub(crate) crossing: Option<TrackCellCrossing>,
    pub(crate) install_batched_path: bool,
}

/// Exact disjoint per-entity state update produced by parallel movement compute.
#[derive(Debug, Clone)]
pub(crate) enum PureMove {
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
        new_runtime: FootPathRuntime,
        defer_path: Option<WaitingRequest>,
        install_batched_path: Option<BatchedPathInstall>,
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
    /// Drive/Ship active track refused admission (`admit_track_entry` cleared residual).
    TrackNotAdmitted {
        family: TrackFamily,
        slope: Option<u8>,
        rest_speed_zero: bool,
    },
    /// Drive/Ship active track completed purely (within the same cell or with
    /// one clean cell crossing, including cursor-0 / midpoint raw unmarks).
    TrackActiveSameCell(Box<TrackActiveSameCellPlan>),
    /// Drive/Ship outer Process returned via the common rest tail (rotating,
    /// Guard/Unload/idle, timer wait, warping, paralyzed, or deferred no-queue).
    TrackTail {
        family: TrackFamily,
        slope: Option<u8>,
        latch: Option<bool>,
        clear_head: bool,
        clear_residual: bool,
        rest_speed_zero: bool,
        defer_path: Option<WaitingRequest>,
        count_mover: bool,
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
    /// Drive/Ship fresh arm held by an unclosed Techno door.
    TrackDoorWait {
        family: TrackFamily,
        slope: Option<u8>,
        latch: Option<bool>,
        bridge_mismatch: bool,
        clear_residual: bool,
        rest_speed_zero: bool,
        install_batched_path: bool,
    },
    /// Drive/Ship fresh arm turned body facing toward the next cell direction.
    TrackFreshDoTurn {
        family: TrackFamily,
        slope: Option<u8>,
        latch: Option<bool>,
        bridge_mismatch: bool,
        target_dir: u16,
        rest_speed_zero: bool,
        install_batched_path: bool,
    },
    /// Drive/Ship fresh arm refused with code 2 (blocked delay / batched repath).
    TrackBlockedCode2 {
        family: TrackFamily,
        slope: Option<u8>,
        latch: Option<bool>,
        bridge_mismatch: bool,
        new_runtime: FootPathRuntime,
        defer_path: Option<WaitingRequest>,
        rest_speed_zero: bool,
        install_batched_path: Option<BatchedPathInstall>,
        clear_head_and_retire: bool,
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
    /// Drive/Ship fresh arm accepted (code 0, straight or 2-node turn) plus its
    /// immediate cursor-0 pure `Process_Track` step, pending commit-time
    /// vehicle/infantry cell claim validation.
    TrackFreshAccept(Box<TrackFreshAcceptPlan>),
}

pub(super) mod queued;
mod stream;
pub(crate) use stream::MovementBatch;
use stream::{Action, Decision, GroundUpdate, WIDTH};

/// Ordered commits ahead of the current one whose mover record is prefetched.
const COMMIT_AHEAD: usize = 4;

/// Reusable scratch buffers for the parallel movement phase so worker pages,
/// ground-edit tables, and candidate status vectors retain heap capacity
/// across ticks. Never serialized or hashed.
#[derive(Default)]
pub(crate) struct MovementScratch {
    pub(crate) batch: MovementBatch,
    pub(crate) admitted: Vec<bool>,
    pub(crate) ended: Vec<bool>,
    pub(crate) deferred: Vec<usize>,
    pub(crate) ground_edits: Vec<u32>,
    pub(crate) claimed_vehicle_cells: LookupSet<(u16, u16)>,
}

impl MovementScratch {
    pub(crate) fn clear(&mut self) {
        self.batch.clear();
        self.admitted.clear();
        self.ended.clear();
        self.deferred.clear();
        self.claimed_vehicle_cells.clear();
    }
}

/// Evaluate movement plans for all `candidates` in parallel over immutable
/// narrow component borrows, reusing `batch`'s pre-allocated pages.
pub(crate) fn compute_movement_batch_into(
    view: &ParallelMoveView<'_>,
    candidates: &[MoveCandidate],
    batch: &mut MovementBatch,
) {
    let admission = EntryReadContext::for_movement(view);
    batch.build_into(candidates, view.dummy, |idx| {
        if let Some(ahead) = candidates.get(idx + 4) {
            view.entities.warm_at_slot(ahead.slot);
        }
        let candidate = candidates[idx];
        // These vehicles need to see the cell just released by the
        // vehicle in front of them during the ordered movement commit.
        if view
            .path_batch
            .is_some_and(|batch| batch.in_file(candidate.id))
        {
            return Decision::Ordered(MovePlan::Deferred);
        }
        let Some(batch) = view.path_batch else {
            return compute_one_mover(view, &admission, candidate);
        };
        if let Some((slot, entity)) = view.entities.get_at_slot(candidate.slot, candidate.id)
            && let Some(request) = batch.traffic_waits().check(view, &admission, slot, entity)
        {
            debug_assert!(matches!(
                compute_one_mover(view, &admission, candidate),
                Decision::Ordered(MovePlan::Pure {
                    update: PureMove::BlockedWait { defer_path: Some(actual) }, ..
                }) if actual == request
            ));
            return Decision::Ordered(MovePlan::Pure {
                slot,
                update: PureMove::BlockedWait {
                    defer_path: Some(request),
                },
            });
        }
        let decision = compute_one_mover(view, &admission, candidate);
        if let Decision::Ordered(MovePlan::Pure {
            slot,
            update: PureMove::BlockedWait {
                defer_path: Some(request),
            },
        }) = decision
            && let Some(wait) = batch.traffic_waits().observe(view, slot)
        {
            return Decision::Enroll(slot, wait, request);
        }
        decision
    });
}

/// Evaluate movement plans for all `candidates` in parallel over immutable
/// narrow component borrows.
#[cfg(test)]
pub(crate) fn compute_movement_batch(
    view: &ParallelMoveView<'_>,
    candidates: &[MoveCandidate],
) -> MovementBatch {
    let mut batch = MovementBatch::default();
    compute_movement_batch_into(view, candidates, &mut batch);
    batch
}

/// Commit all [`MovePlan::Pure`] updates directly into `entities`,
/// `raw_cell_occupation`, and `path_batch` in deterministic candidate order,
/// populating `scratch.admitted` and `scratch.deferred` in place while reusing
/// `scratch.ground_edits` and `scratch.claimed_vehicle_cells`.
pub(crate) fn apply_pure_movement_batch_into(
    entities: &mut EntityStore,
    occupancy: &mut OccupancyGrid,
    hidden_occupation: &HiddenOccupationGrid,
    raw_cell_occupation: &mut RawCellOccupationGrid,
    path_batch: &mut Option<PathBatch>,
    locomotor_rests: &mut u64,
    stats: &mut MovementTickStats,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    ares_form: bool,
    binary_frame: u32,
    candidates: &[MoveCandidate],
    scratch: &mut MovementScratch,
) {
    apply_pure_movement_batch_core(
        entities,
        occupancy,
        hidden_occupation,
        raw_cell_occupation,
        path_batch,
        locomotor_rests,
        stats,
        path_grid,
        resolved_terrain,
        overlay_grid,
        ares_form,
        binary_frame,
        candidates,
        &scratch.batch,
        &mut scratch.admitted,
        &mut scratch.deferred,
        &mut scratch.ground_edits,
        &mut scratch.claimed_vehicle_cells,
    );
}

/// Commit all [`MovePlan::Pure`] updates directly into `entities`,
/// `raw_cell_occupation`, and `path_batch` in deterministic candidate order,
/// returning the indices of candidates that still need exclusive world
/// execution (including fresh-claim conflicts) and whether each candidate was
/// admitted.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_pure_movement_batch(
    entities: &mut EntityStore,
    occupancy: &mut OccupancyGrid,
    hidden_occupation: &HiddenOccupationGrid,
    raw_cell_occupation: &mut RawCellOccupationGrid,
    path_batch: &mut Option<PathBatch>,
    locomotor_rests: &mut u64,
    stats: &mut MovementTickStats,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    ares_form: bool,
    binary_frame: u32,
    candidates: &[MoveCandidate],
    plans: &MovementBatch,
) -> (Vec<bool>, Vec<usize>) {
    let mut admitted = Vec::new();
    let mut deferred = Vec::new();
    let mut ground_edits = Vec::new();
    let mut claimed_vehicle_cells = LookupSet::default();
    apply_pure_movement_batch_core(
        entities,
        occupancy,
        hidden_occupation,
        raw_cell_occupation,
        path_batch,
        locomotor_rests,
        stats,
        path_grid,
        resolved_terrain,
        overlay_grid,
        ares_form,
        binary_frame,
        candidates,
        plans,
        &mut admitted,
        &mut deferred,
        &mut ground_edits,
        &mut claimed_vehicle_cells,
    );
    (admitted, deferred)
}

fn apply_pure_movement_batch_core(
    entities: &mut EntityStore,
    occupancy: &mut OccupancyGrid,
    hidden_occupation: &HiddenOccupationGrid,
    raw_cell_occupation: &mut RawCellOccupationGrid,
    path_batch: &mut Option<PathBatch>,
    locomotor_rests: &mut u64,
    stats: &mut MovementTickStats,
    _path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    ares_form: bool,
    binary_frame: u32,
    candidates: &[MoveCandidate],
    plans: &MovementBatch,
    admitted: &mut Vec<bool>,
    deferred: &mut Vec<usize>,
    ground_edits: &mut Vec<u32>,
    claimed_vehicle_cells: &mut LookupSet<(u16, u16)>,
) {
    let mut local = GroundSteps::for_batch(entities, candidates.len(), ground_edits);
    admitted.clear();
    admitted.resize(candidates.len(), true);
    let mut total_deferred = 0usize;
    let mut total_waits = 0usize;
    for page in plans.pages() {
        total_deferred += usize::from(page.deferred_count);
        total_waits += usize::from(page.wait_count);
    }
    deferred.clear();
    deferred.reserve(total_deferred);
    if total_waits > 0
        && let Some(batch) = path_batch.as_mut()
    {
        batch.reserve_pending(total_waits);
    }
    claimed_vehicle_cells.clear();
    for (page_idx, page) in plans.pages().iter().enumerate() {
        *locomotor_rests += u64::from(page.rests);
        stats.movers_total = stats.movers_total.saturating_add(page.movers_total);
        stats.moved_steps = stats.moved_steps.saturating_add(page.moved_steps);
        let base = page_idx * WIDTH;
        for &action in &page.actions {
            match action {
                Action::NotAdmitted(offset) => {
                    admitted[base + usize::from(offset)] = false;
                }
                Action::Deferred(offset) => {
                    let idx = base + usize::from(offset);
                    admitted[idx] = false;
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
                Action::EnrollWait(offset, wait_idx) => {
                    let candidate = candidates[base + usize::from(offset)];
                    let (slot, wait, request) = page.waits[usize::from(wait_idx)];
                    if let Some(paths) = path_batch {
                        paths.traffic_waits_mut().insert(entities, slot, wait);
                    }
                    register_deferred(
                        path_batch,
                        resolved_terrain,
                        overlay_grid,
                        entities,
                        slot,
                        candidate.id,
                        request,
                        request,
                    );
                }
                Action::Local(offset, local_idx) => {
                    let candidate = candidates[base + usize::from(offset)];
                    if let Some(writes) = local.as_mut() {
                        writes.stage(
                            entities,
                            candidate.slot,
                            candidate.id,
                            MovementBatch::pack_local(page_idx, local_idx),
                        );
                    } else {
                        let step = &page.local[usize::from(local_idx)];
                        entities.with_steady_preserving_mut_and_facing_at_slot(
                            candidate.slot,
                            candidate.id,
                            true,
                            resolved_terrain,
                            |actor, facing| {
                                step.apply(GroundPoseMut::borrow(actor, facing), binary_frame);
                            },
                        );
                    }
                }
                Action::UnmarkLocal(offset, unmark_idx) => {
                    let candidate = candidates[base + usize::from(offset)];
                    let unmark = page.unmarks[usize::from(unmark_idx)];
                    if let Some((at, layer)) = unmark.start {
                        if layer == MovementLayer::Bridge {
                            raw_cell_occupation.clear_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT);
                        } else {
                            raw_cell_occupation.clear_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT);
                        }
                        entities.suspend_foot_occupation_at_slot(candidate.slot, candidate.id);
                    }
                    if let Some((at, layer)) = unmark.handoff {
                        if layer == MovementLayer::Bridge {
                            raw_cell_occupation.clear_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT);
                        } else {
                            raw_cell_occupation.clear_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT);
                        }
                    }
                    if let Some(writes) = local.as_mut() {
                        writes.stage(
                            entities,
                            candidate.slot,
                            candidate.id,
                            MovementBatch::pack_local(page_idx, unmark.local_idx),
                        );
                    } else {
                        let step = &page.local[usize::from(unmark.local_idx)];
                        entities.with_steady_preserving_mut_and_facing_at_slot(
                            candidate.slot,
                            candidate.id,
                            true,
                            resolved_terrain,
                            |actor, facing| {
                                step.apply(GroundPoseMut::borrow(actor, facing), binary_frame);
                            },
                        );
                    }
                }
                Action::Ordered(offset, ordered_idx) => {
                    let ordered_pos = usize::from(ordered_idx);
                    if let Some(MovePlan::Pure { slot, .. }) =
                        page.ordered.get(ordered_pos + COMMIT_AHEAD)
                    {
                        entities.warm_movement_at(*slot);
                    }
                    let idx = base + usize::from(offset);
                    let candidate = candidates[idx];
                    match &page.ordered[ordered_pos] {
                        MovePlan::Pure { slot, update } => {
                            if !apply_pure_one(
                                entities,
                                occupancy,
                                hidden_occupation,
                                raw_cell_occupation,
                                path_batch,
                                locomotor_rests,
                                stats,
                                claimed_vehicle_cells,
                                resolved_terrain,
                                overlay_grid,
                                ares_form,
                                binary_frame,
                                candidate.id,
                                *slot,
                                update,
                            ) {
                                admitted[idx] = false;
                                deferred.push(idx);
                            }
                        }
                        MovePlan::NotAdmitted => {
                            admitted[idx] = false;
                        }
                        MovePlan::Deferred | MovePlan::Arrival(_) => {
                            admitted[idx] = false;
                            deferred.push(idx);
                        }
                    }
                }
            }
        }
    }
    if let Some(writes) = local {
        writes.publish(entities, resolved_terrain, |pose, packed| {
            plans.local_at(packed).apply(pose, binary_frame);
        });
    }
}

/// Parallel post-movement evaluation output for one surviving Foot.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PostMovePlan {
    pub(crate) slot: Option<EntitySlot>,
    pub(crate) body_frame_due: bool,
    pub(crate) move_sound: MoveSoundPlan,
}

/// Evaluate post-movement `foot_body_frame_due` and `MoveSound` for an already
/// resolved live, non-dying `entity` at `slot`, returning `(plan, quiet_after,
/// move_sound_active_after)` so the fused Phase 2+3 pass evaluates Phase 3 on
/// the same L1-resident entity without a second 20 MB sweep.
#[allow(clippy::too_many_arguments)]
pub(crate) fn evaluate_post_move_resolved(
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    detached: &mut DetachedRun,
    binary_frame: u32,
    rules: &RuleSet,
    speed_rules: SpeedRules<'_>,
    air_enabled: bool,
    candidate: MoveCandidate,
    slot: EntitySlot,
    entity: &GameEntity,
    admitted: bool,
) -> (PostMovePlan, bool, bool) {
    let quiet_now = candidate.entered_quiet && entities.is_quiet_at(slot);
    let movement = entities.movement_columns();
    let before = match candidate.body_frame_before_process {
        Some(c) => Some(c),
        None if !quiet_now => Some(movement.body_frame_counter(slot).get()),
        None => None,
    };
    let move_sound_before = movement.move_sound(slot);
    let Some(before_counter) = before else {
        return (
            PostMovePlan {
                slot: Some(slot),
                body_frame_due: false,
                move_sound: MoveSoundPlan::NoOp,
            },
            quiet_now,
            move_sound_before.is_active(),
        );
    };
    let (body_frame_due, move_sound, move_sound_active_after) = detached.scope_detached(|| {
        let object = interner.object_type(entity.type_ref(), rules);
        let status = movement.status(slot);
        let body_facing = movement.body_facing(slot);
        let has_attack_target = movement.has_attack_target(slot);
        let (body_frame_due, cached_moving) = if admitted && entity.category().is_foot() {
            object.map_or((false, None), |object| {
                let air_rate = if air_enabled {
                    object.techno_combat().movement().air_rate()
                } else {
                    0
                };
                crate::sim::animation::foot_body_frame_due_cached(
                    entity,
                    status,
                    body_facing,
                    has_attack_target,
                    speed_rules,
                    crate::sim::animation::FootBodyCadence {
                        walk_rate: object.walk_rate,
                        idle_rate: object.idle_rate,
                    },
                    object.hover_attack,
                    object.deploy_to_land,
                    air_rate,
                    resolved_terrain,
                    binary_frame,
                )
            })
        } else {
            (false, None)
        };
        let after_counter = before_counter.wrapping_add(u32::from(body_frame_due));
        let (move_sound, active_after) = plan_move_sound_with_facts(
            entity,
            body_facing,
            move_sound_before,
            before_counter,
            after_counter,
            cached_moving,
            object,
            speed_rules,
            binary_frame,
            rules,
        );
        (body_frame_due, move_sound, active_after)
    });
    let quiet_after = quiet_now && !body_frame_due && matches!(move_sound, MoveSoundPlan::NoOp);
    (
        PostMovePlan {
            slot: Some(slot),
            body_frame_due,
            move_sound,
        },
        quiet_after,
        move_sound_active_after,
    )
}

/// Apply direct-slot `BodyFrameCounter` and pure `MoveSound` countdown updates
/// in deterministic candidate order, returning `(index, before_counter)` pairs
/// that need full `tick_move_sound_after_process` (RNG draw / sound emit).
#[cfg(all(test, tests_sim_combat_d_z))]
pub(crate) fn apply_post_move_batch(
    entities: &mut EntityStore,
    candidates: &[MoveCandidate],
    plans: impl IntoIterator<Item = impl std::borrow::Borrow<PostMovePlan>>,
) -> Vec<(usize, u32)> {
    let mut full_sound = Vec::new();
    for (idx, (candidate, plan)) in candidates.iter().zip(plans).enumerate() {
        let plan = *plan.borrow();
        let Some(slot) = plan.slot else {
            continue;
        };
        let before = if plan.body_frame_due {
            if let Some(counter) = entities.body_frame_counter_mut_at_slot(slot, candidate.id) {
                let prev = counter.get();
                crate::sim::animation::tick_foot_body_frame_counter(counter, true);
                candidate.body_frame_before_process.unwrap_or(prev)
            } else {
                continue;
            }
        } else {
            candidate
                .body_frame_before_process
                .unwrap_or_else(|| entities.body_frame_counter_at(slot).get())
        };
        match plan.move_sound {
            MoveSoundPlan::NoOp => {}
            MoveSoundPlan::UpdateCountdown(countdown) => {
                if let Some(ms) = entities.move_sound_mut_at_slot(slot, candidate.id) {
                    ms.update_countdown(countdown);
                }
            }
            MoveSoundPlan::RunFull => {
                full_sound.push((idx, before));
            }
        }
    }
    full_sound
}

// ---------------------------------------------------------------------------
// Per-entity pure movement classification
// ---------------------------------------------------------------------------

fn compute_one_mover(
    view: &ParallelMoveView<'_>,
    admission: &EntryReadContext<'_>,
    candidate: MoveCandidate,
) -> Decision {
    let id = candidate.id;
    let Some((slot, entity)) = view.entities.get_at_slot(candidate.slot, id) else {
        return Decision::Ordered(MovePlan::NotAdmitted);
    };
    let status = view.entities.movement_columns().status(slot);
    let quiet = candidate.entered_quiet && view.entities.is_quiet_at(slot);
    if status.is_dying()
        || !status.is_object_alive()
        || (!quiet
            && (entity.ai_frozen(status)
                || (matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry
                ) && entity.active_tube().is_some())))
    {
        return Decision::Ordered(MovePlan::NotAdmitted);
    }
    let Some(loco) = entity.locomotor.as_ref() else {
        return Decision::Ordered(MovePlan::NotAdmitted);
    };
    if entity.sinking().is_active() || (!quiet && entity.is_falling_down()) || status.in_limbo() {
        return Decision::Ordered(MovePlan::NotAdmitted);
    }
    if view.rules.ares() && entity.ares_drop_pod().is_some() {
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
    if view.rules.kratos()
        && entity_object_type(view.interner, entity, view.rules)
            .is_some_and(|object| object.kratos_freeze().frozen())
    {
        return Decision::Ordered(MovePlan::Pure {
            slot,
            update: PureMove::NoOp,
        });
    }
    // Phobos `FootExt::CannotMove`: a stationary Vehicle does not consume a
    // path, turn its hull or drive, even if one survived an older order.
    if entity_object_type(view.interner, entity, view.rules)
        .is_some_and(|object| view.rules.fixed_vehicle_for(object))
    {
        return Decision::Ordered(MovePlan::Pure {
            slot,
            update: PureMove::NoOp,
        });
    }
    if view.entities.is_locomotor_resting_at(slot) {
        let slope = sampled_slope_change(entity, status.on_bridge(), view.resolved_terrain);
        return Decision::Ordered(MovePlan::Pure {
            slot,
            update: PureMove::RestingSlope { slope },
        });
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
            compute_walk(view, admission, id, slot, entity, status)
        }
        LocomotorKind::Drive | LocomotorKind::Ship => {
            let family = TrackFamily::from_kind(kind).expect("Drive/Ship family");
            if super::track_head::active_track_family(entity).is_some() {
                let slope = sampled_slope_change(entity, status.on_bridge(), view.resolved_terrain);
                return compute_active_track(view, id, slot, entity, status, family, slope);
            }
            compute_track(view, admission, id, slot, entity, status, quiet, family)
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
        && !(view.rules.ares_form() && entity.parasite().eater().is_some())
        && !entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty())
        && crate::sim::occupancy::cell_list_layer_for_entity(entity, status, view.resolved_terrain)
            .is_some()
        && view.resolved_terrain.is_some_and(|terrain| {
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
            view.entities,
            view.session,
            view.fog,
            view.houses,
            view.resolved_terrain,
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
    entity: &GameEntity,
    status: HotStatus,
) -> bool {
    if entity.category() != EntityCategory::Unit || entity.seldom.mcv_deploy_pending.is_pending() {
        return false;
    }
    let Some(object) = view.interner.object_type(entity.type_ref(), view.rules) else {
        return false;
    };
    if crate::sim::combat::veterancy::is_crusher(entity.veterancy.rank_kind(), object)
        && let Some(terrain) = view.resolved_terrain
    {
        let entry_cell = coord_cell(super::ground_pose::position_world_coord(&entity.position));
        let native = terrain.native_cell_identity(entry_cell);
        if let Some(flags) =
            crate::sim::world::cell_overlay(view.resolved_terrain, view.overlay_grid, native)
                .overlay_id
                .and_then(|ov| view.rules.overlay_registry().flags(ov))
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
    view.occupancy
        .get(at.0, at.1)
        .is_none_or(|list| list.iter_layer(layer).all(|occ| occ.entity_id == id))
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
    let status = view.entities.movement_columns().status(slot);
    if view.module_path_found_active
        || view.path_grid.is_none()
        || !status.cell_marked()
        || status.in_limbo()
        || entity.seldom.tether.partner().is_some()
        || entity.is_unit_follower()
        || entity.unit_follower().is_some()
        || crate::sim::occupancy::cell_list_layer_for_entity(entity, status, view.resolved_terrain)
            .is_none()
    {
        return None;
    }
    if entity.category() == EntityCategory::Unit && view.entities.foot_occupation_enabled_at(slot) {
        // Under Ares, `foot_mark_put` updates `ares_alt_occupation` on active
        // Units; defer just those Units so their raw-unmark history stays exact.
        if view.rules.ares_form() {
            return None;
        }
        // On a non-structural deck cell, Mark(UP) (`needs_structural = false`)
        // and Mark(DOWN) (`needs_structural = true`) address different planes.
        let coord = super::ground_pose::position_world_coord(&entity.position);
        if super::foot_mark::raw_occupation_plane(
            coord,
            false,
            view.resolved_terrain,
            view.path_grid,
        ) != super::foot_mark::raw_occupation_plane(
            coord,
            true,
            view.resolved_terrain,
            view.path_grid,
        ) {
            return None;
        }
    }
    let current_cell = (entity.position.rx(), entity.position.ry());
    if !view.cell_recalc_clean(current_cell)
        || !crate::sim::world::lifecycle::player_discovery_is_noop(
            view.entities,
            view.session,
            view.fog,
            view.houses,
            view.resolved_terrain,
            id,
            current_cell,
        )
    {
        return None;
    }
    let request = super::movement_tick::FootPathRequest::track(
        view.entities,
        id,
        destination,
        urgency,
        view.playfield_bounds,
    )?;
    let (waiting_req, directions) = peek_ready_batched_route(
        view.playfield_bounds,
        view.entities,
        view.interner,
        view.session,
        view.teams,
        view.path_batch,
        view.resolved_terrain,
        &request,
        destination,
        view.rules,
    )?;
    let answer = super::foot_path::find_path_target_answer(
        view.playfield_bounds,
        view.playfield_size_height,
        view.object_placement_scope_depth,
        view.occupancy,
        view.raw_cell_occupation,
        view.entities,
        view.slave_managers,
        view.interner,
        view.terrain_objects,
        view.session,
        view.debug_tools,
        view.fog,
        view.alliances,
        view.teams,
        view.houses,
        view.zone_grid,
        view.resolved_terrain,
        view.overlay_grid,
        view.ares_firestorm,
        id,
        destination,
        view.rules,
    )
    .ok()??;
    let redirect = super::foot_path::find_path_redirect(
        view.playfield_bounds,
        view.playfield_size_height,
        view.occupancy,
        view.raw_cell_occupation,
        view.entities,
        view.interner,
        view.terrain_objects,
        view.teams,
        view.houses,
        view.zone_grid,
        view.path_grid,
        view.resolved_terrain,
        view.overlay_grid,
        view.session.binary_frame(),
        id,
        destination,
        answer,
        view.rules,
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
    admission: &EntryReadContext<'_>,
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
        view.playfield_bounds,
        view.resolved_terrain,
    ) {
        return true;
    }
    let Some(terrain) = view.resolved_terrain else {
        return false;
    };
    let cells = NativeCellQuery::canonical(terrain);
    let height = super::ground_pose::query_object_cell_height(&cells, location, on_bridge);
    let native_cell = terrain.native_cell_identity((next.0 as i16, next.1 as i16));
    let Ok(code) = admission.admit_step(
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
    admission: &EntryReadContext<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    status: HotStatus,
) -> MovePlan {
    let frame = view.session.binary_frame();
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
        if let Some(request) = deferred_path_request(
            view.path_batch,
            view.resolved_terrain,
            view.overlay_grid,
            entity,
            Some(slot),
            id,
            WaitingRequest::NoQueue,
        ) {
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
            return compute_walk_admission(
                view,
                admission,
                id,
                slot,
                entity,
                first_dir,
                true,
                allow_retry,
            );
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
        return compute_walk_admission(view, admission, id, slot, entity, direction, false, true);
    }

    // Active Walk step (`step_head.is_some()`).
    let body_facing = view.entities.body_facing_at(slot);
    if entity.category() != EntityCategory::Infantry && body_facing.is_rotating(frame) {
        return MovePlan::Pure {
            slot,
            update: PureMove::NoOp,
        };
    }
    if let Some(head) =
        super::movement_step::completed_walk_head(&entity.position, &entity.locomotor)
    {
        return if entity.category() == EntityCategory::Infantry {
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
    let prone_type = infantry::is_prone_for_damage(entity)
        .then(|| view.interner.object_type(entity.type_ref(), view.rules))
        .flatten();
    let prone_crawls = prone_type.map(|obj| obj.crawls);
    let prone_multiplier = prone_type.and_then(|obj| view.rules.prone_speed_for(obj));
    let object = view.interner.object_type(entity.type_ref(), view.rules);
    let adjusted_speed = super::foot_speed::adjusted_speed(
        entity,
        object,
        view.rules.general.veteran_speed,
        view.houses,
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
        view.resolved_terrain,
        view.path_grid,
    );
    if !step.same_cell {
        if entity.category() != EntityCategory::Infantry {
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
            view.resolved_terrain,
            old_cell,
            new_cell,
            old_on_bridge,
        );
        let new_on_bridge =
            super::movement_bridge::projected_on_bridge(old_on_bridge, bridge_update);
        new_pos.set_height(new_on_bridge, 0, view.resolved_terrain, view.path_grid);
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
    admission: &EntryReadContext<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    direction: i32,
    install_batched_path: bool,
    allow_retry: bool,
) -> MovePlan {
    let frame = view.session.binary_frame();
    if direction == i32::from(TUBE_STEP_DIRECTION) {
        return MovePlan::Deferred;
    }
    let Some(terrain) = view.resolved_terrain else {
        return MovePlan::Deferred;
    };
    let physical = super::ground_pose::position_world_coord(&entity.position);
    let on_bridge = view.entities.movement_columns().status(slot).on_bridge();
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
    let Ok(code) = admission.admit_step(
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
            // Code 2 (`walk_blocked_delay`): pure timer wait, deferred repath,
            // or parallel consumption of a ready Code2Ladder batched route.
            let mut runtime = *entity.navigation.path_runtime();
            if install_batched_path {
                runtime.start_movement(frame, 0);
                runtime.reload_retries();
            }
            let mut path_install = install_batched_path.then_some(BatchedPathInstall::FreshRoute);
            let defer_path = if let Some(urgency) = super::walk_admission::walk_code2_gate(
                &mut runtime,
                frame,
                view.rules.general.blockage_path_delay_ticks,
            ) {
                let asked = WaitingRequest::Code2Ladder { urgency };
                let deferred = if install_batched_path {
                    deferred_path_request_after_claim(
                        view.path_batch,
                        view.resolved_terrain,
                        view.overlay_grid,
                        entity,
                        Some(slot),
                        id,
                        asked,
                    )
                } else {
                    deferred_path_request(
                        view.path_batch,
                        view.resolved_terrain,
                        view.overlay_grid,
                        entity,
                        Some(slot),
                        id,
                        asked,
                    )
                };
                if let Some(request) = deferred {
                    Some(request)
                } else if !install_batched_path
                    && let Some(dest) = code2_ladder_destination(entity)
                    && let Some((_, directions)) = peek_unredirected_batched_route(
                        view,
                        id,
                        slot,
                        entity,
                        dest,
                        batched_code2_urgency(view.path_batch, id, urgency),
                    )
                    && directions.first().is_some_and(|&dir| (0..8).contains(&dir))
                {
                    runtime.start_movement(frame, view.rules.general.path_delay_ticks());
                    path_install = Some(BatchedPathInstall::Code2Route);
                    None
                } else {
                    return MovePlan::Deferred;
                }
            } else {
                None
            };
            // If the previous turn stopped the animation and latched the
            // delay, a repeated refusal can leave the actor entirely alone.
            let write_clear_doing = super::walk_admission::walk_doing_to_clear(entity);
            if path_install.is_none()
                && !bridge_mismatch
                && runtime == *entity.navigation.path_runtime()
                && !write_clear_doing
                && entity
                    .locomotor
                    .as_ref()
                    .and_then(|loco| loco.walk_animation_moving())
                    == Some(false)
            {
                return MovePlan::Pure {
                    slot,
                    update: PureMove::BlockedWait { defer_path },
                };
            }
            MovePlan::Pure {
                slot,
                update: PureMove::WalkBlockedCode2 {
                    bridge_mismatch,
                    new_runtime: runtime,
                    defer_path,
                    install_batched_path: path_install,
                    write_clear_doing,
                },
            }
        }
        // Codes 4-7 with retry allowed: register the batched retry recursion directly
        // without falling back to serial `run_walk_admission_request`.
        4 | 5 | 6 | 7 if allow_retry && terrain.native_fixed_cell_index(packed.0, packed.1).is_some() => {
            let asked = WaitingRequest::RetryRecursion;
            let defer_path = if install_batched_path {
                deferred_path_request_after_claim(
                    view.path_batch,
                    view.resolved_terrain,
                    view.overlay_grid,
                    entity,
                    Some(slot),
                    id,
                    asked,
                )
            } else {
                deferred_path_request(
                    view.path_batch,
                    view.resolved_terrain,
                    view.overlay_grid,
                    entity,
                    Some(slot),
                    id,
                    asked,
                )
            };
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
    admission: &EntryReadContext<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    status: HotStatus,
    quiet: bool,
    family: TrackFamily,
) -> MovePlan {
    let frame = view.session.binary_frame();
    let slope = sampled_slope_change(entity, status.on_bridge(), view.resolved_terrain);
    let loco = entity.locomotor.as_ref().expect("Drive/Ship locomotor");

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
    let Some(was_latched) = loco.track_turn_latched(family) else {
        return MovePlan::Deferred;
    };
    let valid = loco.track_valid(family).unwrap_or(false);
    let destination = loco.track_destination(family);
    let current = super::ground_pose::position_world_coord(&entity.position);
    let movement = view.entities.movement_columns();
    let entity_mission = movement.mission(slot);
    if entity_mission.current().known() == Some(MissionType::Guard)
        && !valid
        && destination.is_some_and(|dest| dest == current)
    {
        return MovePlan::Deferred;
    }
    let rotating = movement.body_facing(slot).is_rotating(frame);
    let mut latched = was_latched;
    let completed = super::track_turn::sample(&mut latched, rotating);
    let latch = (latched != was_latched).then_some(latched);
    let rest_speed_zero = track_rest_speed_writes(entity, status, family, false);
    let has_residual = loco
        .track_progress(family)
        .is_some_and(|p| p.residual() != 0);
    if rotating {
        return MovePlan::Pure {
            slot,
            update: PureMove::TrackTail {
                family,
                slope,
                latch,
                clear_head: false,
                clear_residual: false,
                rest_speed_zero,
                defer_path: None,
                count_mover: false,
            },
        };
    }
    if completed && !unit_turn_complete_per_cell_is_noop(view, id, entity, status) {
        return MovePlan::Deferred;
    }

    // `track_movement_gates`.
    let moving = super::motion_query::is_moving(entity).unwrap_or(false);
    let mission = entity_mission.effective().known();
    if (mission == Some(MissionType::Guard) && !moving) || mission == Some(MissionType::Unload) {
        return MovePlan::Pure {
            slot,
            update: PureMove::TrackTail {
                family,
                slope,
                latch,
                clear_head: false,
                clear_residual: false,
                rest_speed_zero,
                defer_path: None,
                count_mover: false,
            },
        };
    }
    let queue_empty = entity.navigation.path_replay().first_direction().is_none();
    if !moving && queue_empty {
        if let Some(target) = entity.navigation.nav_com() {
            if entity.parasite().is_paralyzed(frame)
                || super::locomotor_owner::owner_is_warping(entity, status)
            {
                return MovePlan::Pure {
                    slot,
                    update: PureMove::TrackTail {
                        family,
                        slope,
                        latch,
                        clear_head: false,
                        clear_residual: false,
                        rest_speed_zero,
                        defer_path: None,
                        count_mover: false,
                    },
                };
            }
            let coord = match target {
                NavTargetRef::Cell { rx, ry } => {
                    let Some(terrain) = view.resolved_terrain else {
                        return MovePlan::Deferred;
                    };
                    if terrain.native_fixed_cell_index(rx as i16, ry as i16).is_none() {
                        return MovePlan::Deferred;
                    }
                    let cells = NativeCellQuery::canonical(terrain);
                    super::navcom::retained_cell_coord(rx, ry, Some(&cells))
                }
                NavTargetRef::Object { id: target_id } => {
                    let Some(target_entity) = view.entities.get(target_id) else {
                        return MovePlan::Deferred;
                    };
                    // Only stationary Structures keep a fixed coordinate across earlier
                    // pure movers in the same frame; mobile targets defer to serial order.
                    if target_entity.category() != EntityCategory::Structure {
                        return MovePlan::Deferred;
                    }
                    let Ok(coord) = super::navcom::object_navigation_coordinate(
                        target_entity,
                        Some(id),
                        view.resolved_terrain,
                        Some((view.rules, view.interner)),
                        || {
                            Ok(super::ground_pose::object_get_coords(
                                entity,
                                status.on_bridge(),
                                view.resolved_terrain,
                            ))
                        },
                    ) else {
                        return MovePlan::Deferred;
                    };
                    coord
                }
            };
            let dest = super::navcom::adjusted_destination(coord, view.resolved_terrain);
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
        return MovePlan::Pure {
            slot,
            update: PureMove::TrackTail {
                family,
                slope,
                latch,
                clear_head: false,
                clear_residual: false,
                rest_speed_zero,
                defer_path: None,
                count_mover: false,
            },
        };
    }
    if status.in_playfield() && mission != Some(MissionType::Enter) && moving {
        let dest = super::track_path::track_destination_or_null(entity);
        if let Ok(false) = precheck_for_actor(
            view.playfield_bounds,
            view.playfield_size_height,
            view.interner,
            view.session,
            view.teams,
            view.zone_grid,
            view.resolved_terrain,
            id,
            entity,
            status,
            entity_mission,
            dest,
            view.rules,
        ) {
            return MovePlan::Deferred;
        }
    }

    // `track_process_movement` (`track_fresh.rs`).
    let head = entity.navigation.path_replay().first_direction();
    let (track_moving, _) = super::track_head::motion_state(entity, family);
    if !track_moving && head.is_none() {
        if mission == Some(MissionType::Move) {
            return MovePlan::Deferred;
        }
        let rest_after_clear = track_rest_speed_writes(entity, status, family, true);
        return MovePlan::Pure {
            slot,
            update: PureMove::TrackTail {
                family,
                slope,
                latch,
                clear_head: true,
                clear_residual: has_residual,
                rest_speed_zero: rest_after_clear,
                defer_path: None,
                count_mover: true,
            },
        };
    }
    if head == Some(TUBE_STEP_DIRECTION) {
        return MovePlan::Deferred;
    }
    if super::track_path::track_destination(entity).is_none()
        || super::locomotor_owner::owner_is_warping(entity, status)
        || entity.parasite().is_paralyzed(frame)
    {
        return MovePlan::Pure {
            slot,
            update: PureMove::TrackTail {
                family,
                slope,
                latch,
                clear_head: false,
                clear_residual: has_residual,
                rest_speed_zero,
                defer_path: None,
                count_mover: true,
            },
        };
    }
    if view.spawn_managers.get(id).is_some_and(|manager| {
        manager.count_launched_missiles(view.entities, view.rules, view.interner) > 0
    }) {
        return MovePlan::Pure {
            slot,
            update: PureMove::TrackTail {
                family,
                slope,
                latch,
                clear_head: false,
                clear_residual: has_residual,
                rest_speed_zero,
                defer_path: None,
                count_mover: true,
            },
        };
    }

    // No-queue arm (`head.is_none()`).
    let (direction, ready_directions, allow_retry, force_single) = if let Some(direction) = head {
        (direction, None, true, false)
    } else {
        if !entity
            .navigation
            .path_runtime()
            .movement_timer()
            .expired(frame as i32)
        {
            return MovePlan::Pure {
                slot,
                update: PureMove::TrackTail {
                    family,
                    slope,
                    latch,
                    clear_head: false,
                    clear_residual: has_residual,
                    rest_speed_zero,
                    defer_path: None,
                    count_mover: true,
                },
            };
        }
        if let Some(request) = deferred_path_request(
            view.path_batch,
            view.resolved_terrain,
            view.overlay_grid,
            entity,
            Some(slot),
            id,
            WaitingRequest::NoQueue,
        ) {
            return MovePlan::Pure {
                slot,
                update: PureMove::TrackTail {
                    family,
                    slope,
                    latch,
                    clear_head: false,
                    clear_residual: has_residual,
                    rest_speed_zero,
                    defer_path: Some(request),
                    count_mover: true,
                },
            };
        }
        let Some(dest) = super::track_path::track_destination(entity) else {
            return MovePlan::Deferred;
        };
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
            || !track_ahead_cell_is_noop(
                view,
                admission,
                slot,
                entity,
                status.on_bridge(),
                first_dir,
            )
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
        && let Some(dest) = super::track_path::track_destination(entity)
        && crate::sim::world::ObjectSubstrate::trim_path_for_object_navcom_needed(
            view.entities,
            entity,
            dest,
        )
    {
        return MovePlan::Deferred;
    }
    let Some(terrain) = view.resolved_terrain else {
        return MovePlan::Deferred;
    };
    let candidate = super::track_head::offset_head(current, direction);
    let cell = coord_cell(candidate);
    let cells = NativeCellQuery::canonical(terrain);
    let height = super::ground_pose::query_object_cell_height(&cells, current, status.on_bridge());
    let bridge_mismatch = (cells.flags(cells.lookup(cell)) & 0x100 != 0) != status.on_bridge();
    let rest_speed_zero_after_route = !install_batched_path && rest_speed_zero;
    if entity.door_phase() != crate::sim::door::DoorPhase::ClosedStable {
        return MovePlan::Pure {
            slot,
            update: PureMove::TrackDoorWait {
                family,
                slope,
                latch,
                bridge_mismatch,
                clear_residual: has_residual,
                rest_speed_zero: rest_speed_zero_after_route,
                install_batched_path,
            },
        };
    }
    // Check if an allied gate stands in the candidate cell; rare, defer if present.
    if cell_has_gate(view, cell, id) {
        return MovePlan::Deferred;
    }
    if !super::track_fresh::fresh_heading_ready(
        view.entities.body_facing_current_at(slot, frame),
        direction,
    ) {
        return MovePlan::Pure {
            slot,
            update: PureMove::TrackFreshDoTurn {
                family,
                slope,
                latch,
                bridge_mismatch,
                target_dir: u16::from(direction) << 13,
                rest_speed_zero: rest_speed_zero_after_route,
                install_batched_path,
            },
        };
    }
    if coord_cell(current) == cell {
        return MovePlan::Deferred;
    }
    let Ok(code) = admission.admit_step(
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
        view.occupancy,
        view.entities,
        id,
        view.rules,
        cell,
        direction,
        code,
    );
    let Some(object) = view.interner.object_type(entity.type_ref(), view.rules) else {
        return MovePlan::Deferred;
    };
    let overlay = super::track_fresh::track_overlay(view.resolved_terrain, view.overlay_grid, cell);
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
            admission,
            id,
            slot,
            entity,
            family,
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
            // Code-2 ladder (`track_blocked_delay`): pure timer wait, batched
            // repath registration, or parallel consumption of a ready Code2 route.
            let mut runtime = *entity.navigation.path_runtime();
            if install_batched_path {
                runtime.start_movement(frame, 0);
                runtime.reload_retries();
            }
            runtime.latch_blockage(frame, view.rules.general.blockage_path_delay_ticks);
            let mut path_install = install_batched_path.then_some(BatchedPathInstall::FreshRoute);
            let mut clear_head_and_retire = true;
            let defer_path = if runtime.movement_timer().expired(frame as i32) {
                let urgency = runtime.code2_urgency(frame);
                // Keep the live queue during a brief delay behind a
                // moving file, as on the serial movement pass.
                if urgency == 1
                    && view.rules.general.astar_corridor
                    && family == TrackFamily::Drive
                    && !object.is_train
                    && super::track_fresh::clearing_lane(
                        view.path_grid,
                        view.occupancy,
                        view.entities,
                        entity,
                        cell,
                        direction,
                        frame,
                    )
                {
                    None
                } else if loco.track_head(family).is_none() {
                    let asked = WaitingRequest::Code2Ladder { urgency };
                    let deferred = if install_batched_path {
                        deferred_path_request_after_claim(
                            view.path_batch,
                            view.resolved_terrain,
                            view.overlay_grid,
                            entity,
                            Some(slot),
                            id,
                            asked,
                        )
                    } else {
                        deferred_path_request(
                            view.path_batch,
                            view.resolved_terrain,
                            view.overlay_grid,
                            entity,
                            Some(slot),
                            id,
                            asked,
                        )
                    };
                    if let Some(request) = deferred {
                        Some(request)
                    } else if !install_batched_path
                        && let Some(dest) = code2_ladder_destination(entity)
                        && let Some((_, directions)) = peek_unredirected_batched_route(
                            view,
                            id,
                            slot,
                            entity,
                            dest,
                            batched_code2_urgency(view.path_batch, id, urgency),
                        )
                        && directions.first().is_some_and(|&dir| (0..8).contains(&dir))
                    {
                        runtime.start_movement(frame, view.rules.general.path_delay_ticks());
                        path_install = Some(BatchedPathInstall::Code2Route);
                        clear_head_and_retire = false;
                        None
                    } else {
                        return MovePlan::Deferred;
                    }
                } else {
                    return MovePlan::Deferred;
                }
            } else {
                None
            };
            let rest_after = path_install.is_none()
                && track_rest_speed_writes(entity, status, family, clear_head_and_retire);
            // Claims, turns and the first rejection still commit normally.
            // No other mover writes this actor during the pure commit.
            if path_install.is_none()
                && slope.is_none()
                && latch.is_none()
                && !bridge_mismatch
                && !rest_after
                && loco.track_head(family).is_none()
                && runtime == *entity.navigation.path_runtime()
                && (!clear_head_and_retire || runtime.scold_latch_raw() == 0)
                && loco.track_progress(family).is_none_or(|progress| {
                    progress.residual() == 0
                        && (!clear_head_and_retire || progress.turn_index() == -1)
                })
            {
                return MovePlan::Pure {
                    slot,
                    update: PureMove::BlockedWait { defer_path },
                };
            }
            MovePlan::Pure {
                slot,
                update: PureMove::TrackBlockedCode2 {
                    family,
                    slope,
                    latch,
                    bridge_mismatch,
                    new_runtime: runtime,
                    defer_path,
                    rest_speed_zero: rest_after,
                    install_batched_path: path_install,
                    clear_head_and_retire,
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
                && view.rules.general.scold_sound.is_some()
            {
                return MovePlan::Deferred;
            }
            let asked = WaitingRequest::RetryRecursion;
            let defer_path = if install_batched_path {
                deferred_path_request_after_claim(
                    view.path_batch,
                    view.resolved_terrain,
                    view.overlay_grid,
                    entity,
                    Some(slot),
                    id,
                    asked,
                )
            } else {
                deferred_path_request(
                    view.path_batch,
                    view.resolved_terrain,
                    view.overlay_grid,
                    entity,
                    Some(slot),
                    id,
                    asked,
                )
            };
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
    if entity.category() != EntityCategory::Infantry
        || packed.0 < 0
        || packed.1 < 0
        || [7, 8, 9, 11, 25].contains(
            &view
                .entities
                .movement_columns()
                .mission(slot)
                .current()
                .raw(),
        )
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
                std::cmp::Ordering::Equal => {
                    view.entities.movement_columns().status(slot).on_bridge()
                }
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
        .raw_cell_occupation
        .bits_at(raw_key, MovementLayer::Ground);
    let mask = if bridge {
        view.raw_cell_occupation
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
        view.playfield_bounds,
        view.playfield_size_height,
        view.resolved_terrain,
        view.dummy,
        view.overlay_grid,
        view.rules.overlay_registry(),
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

struct SameCellTrackStep {
    terminal_budget: Option<i32>,
    new_pos: Position,
    new_facing: FacingClass,
    new_progress: TrackProgress,
    moved_steps: u32,
    unmark_start: Option<((u16, u16), MovementLayer)>,
    unmark_handoff: Option<((u16, u16), MovementLayer)>,
    crossing: Option<TrackCellCrossing>,
}

#[allow(clippy::too_many_arguments)]
fn step_track_same_cell(
    view: &ParallelMoveView<'_>,
    id: u64,
    entity: &GameEntity,
    status: HotStatus,
    body_facing: FacingClass,
    mut occ_enabled: bool,
    family: TrackFamily,
    mut progress: TrackProgress,
    head: DriveCoord,
    budget: i32,
    first_dir: Option<u8>,
    allow_cross_cell: bool,
) -> Option<SameCellTrackStep> {
    let budget = if family == TrackFamily::Drive
        && view.rules.general.astar_corridor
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
            view.entities,
            view.occupancy,
            super::SpeedRules::new(view.rules, view.interner, view.houses),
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

    let mut pos = entity.position;
    let mut facing = body_facing;
    let mut on_bridge = status.on_bridge();
    let frame = view.session.binary_frame();
    let mut moved_steps = 0u32;
    let mut unmark_start: Option<((u16, u16), MovementLayer)> = None;
    let mut unmark_handoff: Option<((u16, u16), MovementLayer)> = None;
    let mut crossing: Option<TrackCellCrossing> = None;

    loop {
        let before = call.budget();
        let payment = call.pay_current(&progress)?;
        let TrackPayment::Sample(sample) = payment else {
            break;
        };
        if sample.terminal {
            if unmark_start.is_some() || unmark_handoff.is_some() || crossing.is_some() {
                return None;
            }
            // No selector change, cell transition, or reservation write has
            // occurred. The host adds the original residual on entry, so
            // supply only the balance after the already evaluated points.
            // Keep the residual itself intact until callbacks have returned.
            return Some(SameCellTrackStep {
                terminal_budget: Some(before.wrapping_sub(progress.residual())),
                new_pos: pos,
                new_facing: facing,
                new_progress: progress,
                moved_steps,
                unmark_start,
                unmark_handoff,
                crossing,
            });
        }
        if occ_enabled {
            let coord = super::ground_pose::position_world_coord(&pos);
            unmark_start = Some(super::foot_mark::raw_occupation_plane(
                coord,
                false,
                view.resolved_terrain,
                view.path_grid,
            ));
            occ_enabled = false;
        }
        let actual = super::ground_pose::position_world_coord(&pos);
        let old_cell = (pos.rx(), pos.ry());
        let previous_track_cell = if progress.cursor() == 0 {
            old_cell
        } else {
            call.previous_sample(progress.cursor())
                .and_then(|point| point.transform(family, &progress, head))
                .map(|(xy, _)| ((xy[0] / 256) as u16, (xy[1] / 256) as u16))
                .unwrap_or(old_cell)
        };
        let (xy, _) = sample.transform(family, &progress, head)?;
        if xy[0] < 0 || xy[1] < 0 {
            return None;
        }
        let selected_cell = ((xy[0] / 256) as u16, (xy[1] / 256) as u16);
        let paid_facing = call
            .live_facing_sample(progress.cursor())
            .and_then(|point| point.transform(family, &progress, head))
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
        if selected_cell != old_cell {
            if !allow_cross_cell
                || crossing.is_some()
                || occ_enabled
                || !can_pure_cross_cell(view, id, entity, status, old_cell, selected_cell)
            {
                return None;
            }
            let old_layer = if on_bridge {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            pos.put_location(target_coord);
            let update = super::movement_bridge::resolve_cell_transition_bridge_state(
                &mut pos,
                view.path_grid,
                view.resolved_terrain,
                previous_track_cell,
                selected_cell,
                on_bridge,
            );
            on_bridge = super::movement_bridge::projected_on_bridge(on_bridge, update);
            let new_layer = if on_bridge {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            crossing = Some(TrackCellCrossing {
                old_cell,
                old_layer,
                new_cell: selected_cell,
                new_layer,
                bridge_update: update,
            });
        } else {
            pos.put_location(target_coord);
        }
        pos.set_height(on_bridge, 0, view.resolved_terrain, view.path_grid);
        if let Some(f) = paid_facing {
            facing.snap(u16::from(f) << 8, frame);
        }
        moved_steps = moved_steps.saturating_add(1);
        if call.is_at_occupation_handoff(&progress) {
            if unmark_handoff.is_some() {
                return None;
            }
            let coord = super::ground_pose::position_world_coord(&pos);
            unmark_handoff = Some(super::foot_mark::raw_occupation_plane(
                coord,
                false,
                view.resolved_terrain,
                view.path_grid,
            ));
        }
        // The ordered pass owns the live cell checks at both forks.
        if chain_allowed
            && (call.is_at_chain_cursor(&progress)
                || (family == TrackFamily::Drive
                    && view.rules.general.astar_corridor
                    && super::track_host::at_merge_fork(sample.raw_index, sample.cursor)))
        {
            return None;
        }
        call.finish_surviving_point(&mut progress);
    }

    call.store_residual(&mut progress);
    let current = super::ground_pose::position_world_coord(&pos);
    if let Some(step) = super::track_process::residual_step(&progress, family, current, head) {
        let matches = |left: DriveCoord, right: DriveCoord| {
            if let Some(terrain) = view.resolved_terrain {
                terrain.native_cell_identity(((left.x / 256) as i16, (left.y / 256) as i16))
                    == terrain
                        .native_cell_identity(((right.x / 256) as i16, (right.y / 256) as i16))
            } else {
                ((left.x / 256) as u16, (left.y / 256) as u16)
                    == ((right.x / 256) as u16, (right.y / 256) as u16)
            }
        };
        let chosen = step.choose(
            matches(step.interpolated, step.current),
            matches(step.interpolated, step.full),
            progress.residual(),
        );
        if chosen.x < 0 || chosen.y < 0 {
            return None;
        }
        let old_cell = (pos.rx(), pos.ry());
        let chosen_cell = ((chosen.x / 256) as u16, (chosen.y / 256) as u16);
        if chosen_cell != old_cell {
            if !allow_cross_cell
                || crossing.is_some()
                || occ_enabled
                || !can_pure_cross_cell(view, id, entity, status, old_cell, chosen_cell)
            {
                return None;
            }
            let old_layer = if on_bridge {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            pos.put_location(chosen);
            let update = super::movement_bridge::resolve_cell_transition_bridge_state(
                &mut pos,
                view.path_grid,
                view.resolved_terrain,
                old_cell,
                chosen_cell,
                on_bridge,
            );
            on_bridge = super::movement_bridge::projected_on_bridge(on_bridge, update);
            let new_layer = if on_bridge {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            crossing = Some(TrackCellCrossing {
                old_cell,
                old_layer,
                new_cell: chosen_cell,
                new_layer,
                bridge_update: update,
            });
        } else {
            pos.put_location(chosen);
        }
    }

    Some(SameCellTrackStep {
        terminal_budget: None,
        new_pos: pos,
        new_facing: facing,
        new_progress: progress,
        moved_steps,
        unmark_start,
        unmark_handoff,
        crossing,
    })
}

#[allow(clippy::too_many_arguments)]
fn compute_track_fresh_accept(
    view: &ParallelMoveView<'_>,
    admission: &EntryReadContext<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    family: TrackFamily,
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
        || (view.rules.parasite_follows_set_location() && entity.parasite().eater().is_some())
        || entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty())
    {
        return MovePlan::Deferred;
    }
    let loco = entity.locomotor.as_ref().expect("Drive/Ship locomotor");
    let Some(mut progress) = loco.track_progress(family) else {
        return MovePlan::Deferred;
    };
    if progress.turn_index() >= 64 {
        return MovePlan::Deferred;
    }
    let crush_overlay = overlay.is_some_and(|ov| {
        super::track_fresh::overlay_flags(Some(view.rules.overlay_registry()), ov).is_some_and(
            |(crushable, wall)| {
                crushable || (wall && object.movement_zone == MovementZone::CrusherAll)
            },
        )
    });
    let native_cell = cells.lookup(cell);
    let level = i32::from(cells.ground_fields(native_cell).0 as i8);
    let fixed_deck = terrain
        .corrected_high_bridge_deck_at(native_cell)
        .map(i32::from);
    let road = fixed_deck == Some(height) || (height - level).abs() >= 2;
    let height2 = if road { height } else { level };
    let damaged_speed = view.rules.damaged_speed_for(object);
    let movement = view.entities.movement_columns();
    let status = movement.status(slot);
    let Some(fresh_target) = super::track_speed::fresh_track_target_pure(
        entity,
        movement.health(slot),
        status.on_bridge(),
        object.strength,
        view.rules,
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
    if view.raw_cell_occupation.bits_at(first_key, first_layer) & 0x1F != 0 {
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
        if distance > 0x200 {
            return MovePlan::Deferred;
        }
        second = i32::from(direction);
    }
    let mut second = normalize_second_direction(i32::from(direction), second, force_single);
    let is_straight_for = |target_cell: (i16, i16)| -> bool {
        crush_overlay
            || match super::track_fresh::track_overlay(
                view.resolved_terrain,
                view.overlay_grid,
                target_cell,
            ) {
                Some(ov) => {
                    let (crushable, wall) =
                        super::track_fresh::overlay_flags(Some(view.rules.overlay_registry()), ov)
                            .unwrap_or((false, false));
                    crushable
                        || (object.movement_zone == MovementZone::CrusherAll
                            && (wall
                                || (family == TrackFamily::Drive
                                    && target_cell.0 >= 0
                                    && target_cell.1 >= 0
                                    && view
                                        .occupancy
                                        .first_category_on_layer(
                                            target_cell.0 as u16,
                                            target_cell.1 as u16,
                                            MovementLayer::Ground,
                                            EntityCategory::Unit,
                                            view.entities,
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
        view.playfield_bounds,
        view.playfield_size_height,
        view.resolved_terrain,
        view.dummy,
        view.overlay_grid,
        view.rules.overlay_registry(),
        cell,
    ) {
        return MovePlan::Deferred;
    }
    let install_batched_path = ready_directions.is_some();
    let defer_for_retry = |asked: WaitingRequest| {
        if install_batched_path {
            deferred_path_request_after_claim(
                view.path_batch,
                view.resolved_terrain,
                view.overlay_grid,
                entity,
                Some(slot),
                id,
                asked,
            )
        } else {
            deferred_path_request(
                view.path_batch,
                view.resolved_terrain,
                view.overlay_grid,
                entity,
                Some(slot),
                id,
                asked,
            )
        }
    };
    let (accepted_head, accepted_cell, claim_plane, corner_cell, consumed, extra_bridge_latch) =
        if !two_node {
            let claim_plane = super::foot_mark::raw_occupation_plane(
                candidate,
                true,
                view.resolved_terrain,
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
            let Ok(code) = admission.admit_step(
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
                view.occupancy,
                view.entities,
                id,
                view.rules,
                second_cell,
                second as u8,
                code,
            );
            let overlay2 = super::track_fresh::track_overlay(
                view.resolved_terrain,
                view.overlay_grid,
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
                        view.playfield_bounds,
                        view.playfield_size_height,
                        view.resolved_terrain,
                        view.dummy,
                        view.overlay_grid,
                        view.rules.overlay_registry(),
                        second_cell,
                    ) {
                        return MovePlan::Deferred;
                    }
                    let (claim_at, claim_layer) = super::foot_mark::raw_occupation_plane(
                        second_candidate,
                        true,
                        view.resolved_terrain,
                        view.path_grid,
                    );
                    if view
                        .raw_cell_occupation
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
                        view.resolved_terrain,
                        view.path_grid,
                    );
                    (candidate, cell, claim_plane, None, 1u8, false)
                }
                FreshDispatch::ClearSecondThenRetry(single) => {
                    let frame = view.session.binary_frame();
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
                    if !loco.track_valid(family).unwrap_or(false) =>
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
        super::track_host::track_handoff_coord(family, &progress, accepted_head, current.z);
    let handoff_plane = if let Some(handoff) = handoff_coord {
        if handoff.x < 0 || handoff.y < 0 {
            return MovePlan::Deferred;
        }
        let (h_at, h_layer) = super::foot_mark::raw_occupation_plane(
            handoff,
            true,
            view.resolved_terrain,
            view.path_grid,
        );
        if !matches!(
            RawCellKey::from_native(terrain, cells.lookup((h_at.0 as i16, h_at.1 as i16))),
            RawCellKey::Real(..)
        ) || view
            .raw_cell_occupation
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
    let mover_facts = view.entities.mover_facts_at(slot);
    let Some(speed) = super::track_speed::advance_pure_with_track(
        entity,
        status.on_bridge(),
        mover_facts,
        Some(object),
        view.rules,
        view.houses,
        view.resolved_terrain,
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
    let Some(step) = step_track_same_cell(
        view,
        id,
        entity,
        status,
        movement.body_facing(slot),
        view.entities.foot_occupation_enabled_at(slot),
        family,
        progress,
        accepted_head,
        super::path_batch::group_pace::limit(view.path_batch, id, speed.budget),
        first_dir_after,
        allow_cross_cell,
    ) else {
        return MovePlan::Deferred;
    };
    if step.terminal_budget.is_some() {
        // Fresh admission still needs the ordered reservation and
        // destination callbacks before any of the new track is played.
        return MovePlan::Deferred;
    }
    MovePlan::Pure {
        slot,
        update: PureMove::TrackFreshAccept(Box::new(TrackFreshAcceptPlan {
            family,
            slope,
            latch,
            bridge_mismatch: bridge_mismatch || extra_bridge_latch,
            drive_straight: straight,
            accepted_head,
            accepted_cell,
            claim_plane,
            handoff_plane,
            corner_cell,
            consumed,
            final_target: speed.new_target.unwrap_or(fresh_target),
            new_applied_bits: speed.new_applied_bits,
            new_progress: step.new_progress,
            new_pos: step.new_pos,
            new_facing: step.new_facing,
            moved_steps: step.moved_steps,
            unmark_start: step.unmark_start,
            unmark_handoff: step.unmark_handoff,
            crossing: step.crossing,
            install_batched_path,
        })),
    }
}

fn compute_active_track(
    view: &ParallelMoveView<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    status: HotStatus,
    family: TrackFamily,
    slope: Option<u8>,
) -> Decision {
    // OpenTopped riders and parasites (Ares form or Fix Original Gameplay
    // Bugs, `parasite_follows_set_location`) move with `foot_set_location`.
    if (view.rules.parasite_follows_set_location() && entity.parasite().eater().is_some())
        || entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| !cargo.passengers().is_empty())
    {
        return Decision::Ordered(MovePlan::Deferred);
    }
    let loco = entity.locomotor.as_ref().expect("active track locomotor");
    let Some(progress) = loco.track_progress(family) else {
        return Decision::Ordered(MovePlan::Deferred);
    };
    let valid = loco.track_valid(family).unwrap_or(false);
    let latched = loco.track_turn_latched(family).unwrap_or(false);
    let object = view.interner.object_type(entity.type_ref(), view.rules);
    let has_turret = object.is_some_and(|o| o.has_turret);
    let first_dir = entity.navigation.path_replay().first_direction();
    let queue_eight = first_dir == Some(TUBE_STEP_DIRECTION);
    let admitted =
        ((valid && progress.turn_index() != -1) || queue_eight) && (!latched || has_turret);
    if !admitted {
        let rest_speed_zero = track_rest_speed_writes(entity, status, family, false);
        return Decision::Ordered(MovePlan::Pure {
            slot,
            update: PureMove::TrackNotAdmitted {
                family,
                slope,
                rest_speed_zero,
            },
        });
    }
    // Tube head with no selected track enters `track_tube_head`.
    if progress.turn_index() == -1 && queue_eight {
        return Decision::Ordered(MovePlan::Deferred);
    }
    let mover_facts = view.entities.mover_facts_at(slot);
    let Some(speed) = super::track_speed::advance_pure(
        entity,
        status.on_bridge(),
        mover_facts,
        object,
        view.rules,
        view.houses,
        view.resolved_terrain,
        view.path_grid,
    ) else {
        return Decision::Ordered(MovePlan::Deferred);
    };
    if speed.first_car.is_some() {
        return Decision::Ordered(MovePlan::Deferred);
    }

    let head = loco
        .track_head(family)
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    let allow_cross_cell = object.is_some_and(|obj| !obj.is_train)
        && !(family == TrackFamily::Drive && loco.drive_straight() == Some(true));
    let Some(step) = step_track_same_cell(
        view,
        id,
        entity,
        status,
        view.entities.movement_columns().body_facing(slot),
        view.entities.foot_occupation_enabled_at(slot),
        family,
        progress,
        head,
        super::path_batch::group_pace::limit(view.path_batch, id, speed.budget),
        first_dir,
        allow_cross_cell,
    ) else {
        return Decision::Ordered(MovePlan::Deferred);
    };

    let local = TrackActiveSameCellPlan {
        family,
        slope,
        new_pos: step.new_pos,
        new_facing: step.new_facing,
        new_target: speed.new_target,
        new_applied_bits: speed.new_applied_bits,
        new_progress: step.new_progress,
        moved_steps: step.moved_steps,
        unmark_start: step.unmark_start,
        unmark_handoff: step.unmark_handoff,
        crossing: step.crossing,
    };
    if let Some(fresh) = step.terminal_budget {
        if slope.is_some() || !allow_cross_cell || entity.navigation.destination_setter_owed() {
            return Decision::Ordered(MovePlan::Deferred);
        }
        return Decision::Ordered(MovePlan::Arrival(Arrival::Track(Box::new(TrackEnd {
            step: local,
            fresh,
            bonus: super::foot_speed::owner_speed_bonus(view.houses, entity, object),
        }))));
    }
    Decision::active(slot, local, view.rules.ares_form())
}

fn track_rest_speed_writes(
    entity: &GameEntity,
    status: HotStatus,
    family: TrackFamily,
    head_cleared: bool,
) -> bool {
    entity.foot_speed.speed_fraction_is_positive()
        && status.is_object_alive()
        && entity.locomotor.as_ref().is_some_and(|loco| {
            loco.track_destination(family).is_none()
                && (head_cleared || loco.track_head(family).is_none())
        })
        && entity.navigation.path_replay().first_direction().is_none()
}

fn cell_has_gate(view: &ParallelMoveView<'_>, cell: (i16, i16), mover_id: u64) -> bool {
    if cell.0 < 0 || cell.1 < 0 {
        return false;
    }
    let Some(occ) = view.occupancy.get(cell.0 as u16, cell.1 as u16) else {
        return false;
    };
    occ.iter_layer(MovementLayer::Ground).any(|occupant| {
        occupant.is_building
            && occupant.entity_id != mover_id
            && view
                .entities
                .get(occupant.entity_id)
                .filter(|other| other.category() == EntityCategory::Structure)
                .and_then(|other| view.interner.object_type(other.type_ref(), view.rules))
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
            id,
            asked,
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
    let layer = if entities.movement_columns().status(slot).on_bridge() {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    occupancy
        .get(entity.position.rx(), entity.position.ry())
        .is_none_or(|list| list.iter_layer(layer).all(|occ| occ.entity_id == id))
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
    entity
        .navigation
        .path_replay_mut()
        .install_directions(&directions, false);
    entity
        .navigation
        .path_replay_mut()
        .rebase((rx as i16, ry as i16));
    if mode == BatchedPathInstall::FreshRoute {
        let runtime = entity.navigation.path_runtime_mut();
        runtime.start_movement(binary_frame, 0);
        runtime.reload_retries();
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_pure_one(
    entities: &mut EntityStore,
    occupancy: &mut OccupancyGrid,
    hidden_occupation: &HiddenOccupationGrid,
    raw_cell_occupation: &mut RawCellOccupationGrid,
    path_batch: &mut Option<PathBatch>,
    locomotor_rests: &mut u64,
    stats: &mut MovementTickStats,
    claimed_vehicle_cells: &mut LookupSet<(u16, u16)>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    ares_form: bool,
    binary_frame: u32,
    id: u64,
    slot: EntitySlot,
    update: &PureMove,
) -> bool {
    let cell_unhidden = |cell: (u16, u16)| {
        hidden_occupation.entry_count() == 0 || hidden_occupation.count(cell.0, cell.1) == 0
    };
    match update {
        PureMove::NoOp => {}
        &PureMove::RestingSlope { slope } => {
            *locomotor_rests += 1;
            if let Some(sampled) = slope {
                entities.with_steady_preserving_mut_hot_at_slot(
                    slot,
                    id,
                    true,
                    resolved_terrain,
                    |entity, hot| {
                        super::slope_transition::sample_process_entry(
                            entity,
                            hot.status().on_bridge(),
                            sampled,
                            binary_frame,
                        );
                    },
                );
            }
        }
        &PureMove::WalkIdle { write } => {
            if write {
                entities.with_steady_preserving_mut_at_slot(
                    slot,
                    id,
                    true,
                    resolved_terrain,
                    |entity| {
                        super::walk_step::finish_idle(entity);
                    },
                );
            }
        }
        &PureMove::WalkClearDoing { write } => {
            stats.movers_total = stats.movers_total.saturating_add(1);
            if write {
                entities.with_steady_preserving_mut_at_slot(
                    slot,
                    id,
                    true,
                    resolved_terrain,
                    |entity| {
                        super::walk_admission::clear_walk_doing(entity);
                    },
                );
            }
        }
        &PureMove::WalkNoQueueDeferPath {
            write_clear_doing,
            request,
        } => {
            stats.movers_total = stats.movers_total.saturating_add(1);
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
                entities.with_steady_preserving_mut_at_slot(
                    slot,
                    id,
                    true,
                    resolved_terrain,
                    |entity| {
                        super::walk_admission::clear_walk_doing(entity);
                    },
                );
            }
        }
        PureMove::WalkWebbed => {
            stats.movers_total = stats.movers_total.saturating_add(1);
            entities.with_steady_preserving_mut_at_slot(
                slot,
                id,
                true,
                resolved_terrain,
                |entity| {
                    if let Some(loco) = entity.locomotor.as_mut() {
                        loco.stop_movement_animation();
                    }
                    entity.navigation.path_runtime_mut().clear_scold_latch();
                },
            );
        }
        PureMove::WalkSameCell { .. } | PureMove::BlockedWait { .. } => {
            unreachable!("local steps and waits have their own movement streams")
        }
        &PureMove::WalkCrossCell {
            old_cell,
            old_layer,
            new_cell,
            new_layer,
            new_pos,
            new_facing,
            bridge_update,
            new_sub_cell,
        } => {
            stats.movers_total = stats.movers_total.saturating_add(1);
            occupancy.remove_on_layer(old_cell.0, old_cell.1, id, old_layer);
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                cell_unhidden(new_cell),
                resolved_terrain,
                |entity, mut hot| {
                    if let Some(loco) = entity.locomotor.as_mut() {
                        loco.begin_walk_motion();
                    }
                    entity.foot_speed.set_speed_fraction(SIM_ONE);
                    *hot.body_facing_mut() = new_facing;
                    entity.position = new_pos;
                    super::movement_bridge::apply_bridge_layer_state(
                        &mut entity.locomotor,
                        hot.status_mut().on_bridge_mut(),
                        bridge_update,
                    );
                    entity.seldom.sub_cell.hold(new_sub_cell);
                    let runtime = entity.navigation.path_runtime_mut();
                    runtime.clear_blockage();
                    runtime.clear_scold_latch();
                },
            );
            occupancy.add_with_slot(
                new_cell.0,
                new_cell.1,
                id,
                Some(slot),
                new_layer,
                Some(new_sub_cell),
                CellListInsertion::PrependNonBuilding,
            );
        }
        &PureMove::WalkBlockedCode2 {
            bridge_mismatch,
            new_runtime,
            defer_path,
            install_batched_path,
            write_clear_doing,
        } => {
            stats.movers_total = stats.movers_total.saturating_add(1);
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                true,
                resolved_terrain,
                |entity, hot| {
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
                },
            );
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
            stats.movers_total = stats.movers_total.saturating_add(1);
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                true,
                resolved_terrain,
                |entity, hot| {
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
                },
            );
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
            stats.movers_total = stats.movers_total.saturating_add(1);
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
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                true,
                resolved_terrain,
                |entity, mut hot| {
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
                },
            );
        }
        &PureMove::TrackNotAdmitted {
            family,
            slope,
            rest_speed_zero,
        } => {
            stats.movers_total = stats.movers_total.saturating_add(1);
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                true,
                resolved_terrain,
                |entity, hot| {
                    if let Some(sampled) = slope {
                        super::slope_transition::sample_process_entry(
                            entity,
                            hot.status().on_bridge(),
                            sampled,
                            binary_frame,
                        );
                    }
                    if let Some(loco) = entity.locomotor.as_mut()
                        && let Some(mut track) = loco.track_progress(family)
                    {
                        track.clear_residual();
                        loco.store_track_progress(family, track);
                    }
                    if rest_speed_zero {
                        entity.foot_speed.set_speed_fraction(SIM_ZERO);
                    }
                },
            );
        }
        PureMove::TrackActiveSameCell(plan) => {
            let TrackActiveSameCellPlan {
                slope,
                moved_steps,
                unmark_start,
                unmark_handoff,
                crossing,
                ..
            } = **plan;
            stats.movers_total = stats.movers_total.saturating_add(1);
            stats.moved_steps = stats.moved_steps.saturating_add(moved_steps);
            if let Some(c) = crossing {
                occupancy.remove_on_layer(c.old_cell.0, c.old_cell.1, id, c.old_layer);
            }
            let preserve_steady = crossing.is_none_or(|c| cell_unhidden(c.new_cell));
            let crossing_sub_cell = entities
                .with_steady_preserving_mut_hot_at_slot(
                    slot,
                    id,
                    preserve_steady,
                    resolved_terrain,
                    |entity, mut hot| {
                        if let Some((at, layer)) = unmark_start {
                            raw_mark_track_on_entity(
                                raw_cell_occupation,
                                entity,
                                at,
                                layer,
                                false,
                                ares_form,
                            );
                        }
                        if let Some(sampled) = slope {
                            super::slope_transition::sample_process_entry(
                                entity,
                                hot.status().on_bridge(),
                                sampled,
                                binary_frame,
                            );
                        }
                        if unmark_start.is_some() {
                            entity.navigation.path_runtime_mut().clear_blockage();
                        }
                        GroundUpdate::track(plan)
                            .apply(GroundPoseMut::borrow(entity, hot.body_facing_mut()), binary_frame);
                        let sub_cell = if let Some(c) = crossing {
                            super::movement_bridge::apply_bridge_layer_state(
                                &mut entity.locomotor,
                                hot.status_mut().on_bridge_mut(),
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
                    },
                )
                .flatten();
            if unmark_start.is_some() {
                entities.suspend_foot_occupation_at_slot(slot, id);
            }
            if let Some(c) = crossing {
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
        &PureMove::TrackTail {
            family,
            slope,
            latch,
            clear_head,
            clear_residual,
            rest_speed_zero,
            defer_path,
            count_mover,
        } => {
            if !verify_turn_complete_empty(occupancy, entities, slot, id, latch) {
                return false;
            }
            if count_mover {
                stats.movers_total = stats.movers_total.saturating_add(1);
            }
            if slope.is_some() || latch.is_some() || clear_head || clear_residual || rest_speed_zero
            {
                entities.with_steady_preserving_mut_hot_at_slot(
                    slot,
                    id,
                    true,
                    resolved_terrain,
                    |entity, hot| {
                        if let Some(sampled) = slope {
                            super::slope_transition::sample_process_entry(
                                entity,
                                hot.status().on_bridge(),
                                sampled,
                                binary_frame,
                            );
                        }
                        if let Some(new_latched) = latch
                            && let Some(loco) = entity.locomotor.as_mut()
                        {
                            loco.store_track_turn_latched(family, new_latched);
                        }
                        if clear_head {
                            super::track_path::clear_track_head(entity);
                        }
                        if clear_residual
                            && let Some(loco) = entity.locomotor.as_mut()
                            && let Some(mut progress) = loco.track_progress(family)
                        {
                            progress.clear_residual();
                            loco.store_track_progress(family, progress);
                        }
                        if rest_speed_zero {
                            entity.foot_speed.set_speed_fraction(SIM_ZERO);
                        }
                    },
                );
            }
            if let Some(request) = defer_path {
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
            }
        }
        &PureMove::TrackSetDest {
            family,
            slope,
            latch,
            destination,
            rest_speed_zero,
        } => {
            if !verify_turn_complete_empty(occupancy, entities, slot, id, latch) {
                return false;
            }
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                true,
                resolved_terrain,
                |entity, hot| {
                    if let Some(sampled) = slope {
                        super::slope_transition::sample_process_entry(
                            entity,
                            hot.status().on_bridge(),
                            sampled,
                            binary_frame,
                        );
                    }
                    if let Some(loco) = entity.locomotor.as_mut() {
                        if let Some(new_latched) = latch {
                            loco.store_track_turn_latched(family, new_latched);
                        }
                        loco.ensure_installed_track_state();
                        loco.store_track_destination(family, destination);
                    }
                    if rest_speed_zero {
                        entity.foot_speed.set_speed_fraction(SIM_ZERO);
                    }
                },
            );
        }
        &PureMove::TrackDoorWait {
            family,
            slope,
            latch,
            bridge_mismatch,
            clear_residual,
            rest_speed_zero,
            install_batched_path,
        } => {
            if !verify_turn_complete_empty(occupancy, entities, slot, id, latch) {
                return false;
            }
            stats.movers_total = stats.movers_total.saturating_add(1);
            if slope.is_some()
                || latch.is_some()
                || bridge_mismatch
                || clear_residual
                || rest_speed_zero
                || install_batched_path
            {
                entities.with_steady_preserving_mut_hot_at_slot(
                    slot,
                    id,
                    true,
                    resolved_terrain,
                    |entity, hot| {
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
                        if clear_residual
                            && let Some(loco) = entity.locomotor.as_mut()
                            && let Some(mut progress) = loco.track_progress(family)
                        {
                            progress.clear_residual();
                            loco.store_track_progress(family, progress);
                        }
                        if rest_speed_zero {
                            entity.foot_speed.set_speed_fraction(SIM_ZERO);
                        }
                    },
                );
            }
        }
        &PureMove::TrackFreshDoTurn {
            family,
            slope,
            latch,
            bridge_mismatch,
            target_dir,
            rest_speed_zero,
            install_batched_path,
        } => {
            if !verify_turn_complete_empty(occupancy, entities, slot, id, latch) {
                return false;
            }
            stats.movers_total = stats.movers_total.saturating_add(1);
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                true,
                resolved_terrain,
                |entity, mut hot| {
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
                    if let Some(loco) = entity.locomotor.as_mut()
                        && let Some(mut progress) = loco.track_progress(family)
                        && progress.residual() != 0
                    {
                        progress.clear_residual();
                        loco.store_track_progress(family, progress);
                    }
                    super::drive_do_turn(hot.body_facing_mut(), target_dir, binary_frame);
                    if rest_speed_zero {
                        entity.foot_speed.set_speed_fraction(SIM_ZERO);
                    }
                },
            );
        }
        &PureMove::TrackBlockedCode2 {
            family,
            slope,
            latch,
            bridge_mismatch,
            new_runtime,
            defer_path,
            rest_speed_zero,
            install_batched_path,
            clear_head_and_retire,
        } => {
            if !verify_turn_complete_empty(occupancy, entities, slot, id, latch) {
                return false;
            }
            stats.movers_total = stats.movers_total.saturating_add(1);
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                true,
                resolved_terrain,
                |entity, hot| {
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
                    if let Some(mode) = install_batched_path {
                        install_batched_route(
                            path_batch,
                            occupancy,
                            entity,
                            on_bridge,
                            slot,
                            id,
                            binary_frame,
                            mode,
                        );
                    }
                    if bridge_mismatch {
                        entity.seldom.runtime_bridge_transition.latch();
                    }
                    super::track_path::clear_track_head(entity);
                    *entity.navigation.path_runtime_mut() = new_runtime;
                    if clear_head_and_retire {
                        entity.navigation.path_runtime_mut().clear_scold_latch();
                    }
                    if let Some(loco) = entity.locomotor.as_mut()
                        && let Some(mut progress) = loco.track_progress(family)
                    {
                        if clear_head_and_retire {
                            progress.retire_selector();
                        }
                        progress.clear_residual();
                        loco.store_track_progress(family, progress);
                    }
                    if rest_speed_zero {
                        entity.foot_speed.set_speed_fraction(SIM_ZERO);
                    }
                },
            );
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
            stats.movers_total = stats.movers_total.saturating_add(1);
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                true,
                resolved_terrain,
                |entity, hot| {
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
                },
            );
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
        PureMove::TrackFreshAccept(plan) => {
            let TrackFreshAcceptPlan {
                family,
                slope,
                latch,
                bridge_mismatch,
                drive_straight,
                accepted_head,
                accepted_cell,
                claim_plane: (claim_at, claim_layer),
                handoff_plane,
                corner_cell,
                consumed,
                final_target,
                new_applied_bits,
                new_progress,
                new_pos,
                new_facing,
                moved_steps,
                unmark_start,
                unmark_handoff,
                crossing,
                install_batched_path,
            } = **plan;
            if !verify_turn_complete_empty(occupancy, entities, slot, id, latch) {
                return false;
            }
            let live_bits =
                raw_cell_occupation.bits_at(RawCellKey::Real(claim_at.0, claim_at.1), claim_layer);
            let handoff_conflict = handoff_plane.is_some_and(|(h_at, h_layer)| {
                claimed_vehicle_cells.contains(&h_at)
                    || raw_cell_occupation.bits_at(RawCellKey::Real(h_at.0, h_at.1), h_layer)
                        & (VEHICLE_OCCUPATION_BIT | 0x1F)
                        != 0
            });
            let corner_conflict = corner_cell.is_some_and(|(corner, layer)| {
                claimed_vehicle_cells.contains(&corner)
                    || raw_cell_occupation.bits_at(RawCellKey::Real(corner.0, corner.1), layer)
                        & (VEHICLE_OCCUPATION_BIT | 0x1F)
                        != 0
            });
            if live_bits & (VEHICLE_OCCUPATION_BIT | 0x1F) != 0
                || claimed_vehicle_cells.contains(&claim_at)
                || handoff_conflict
                || corner_conflict
            {
                return false;
            }
            claimed_vehicle_cells.insert(claim_at);
            if let Some((h_at, _)) = handoff_plane {
                claimed_vehicle_cells.insert(h_at);
            }
            if let Some((corner, _)) = corner_cell {
                claimed_vehicle_cells.insert(corner);
            }
            stats.movers_total = stats.movers_total.saturating_add(1);
            stats.moved_steps = stats.moved_steps.saturating_add(moved_steps);
            let preserve_steady = crossing.is_none_or(|c| cell_unhidden(c.new_cell));
            let crossing_sub_cell = entities
                .with_steady_preserving_mut_hot_at_slot(
                    slot,
                    id,
                    preserve_steady,
                    resolved_terrain,
                    |entity, mut hot| {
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
                        entity.navigation.path_runtime_mut().clear_scold_latch();
                        entity
                            .navigation
                            .path_replay_mut()
                            .accept(accepted_cell, usize::from(consumed));
                        if let Some(loco) = entity.locomotor.as_mut() {
                            if family == TrackFamily::Drive {
                                loco.store_drive_straight(drive_straight);
                            }
                            loco.store_track_head(family, Some(accepted_head));
                            loco.store_track_valid(family, true);
                            loco.store_track_target_fraction_native(family, final_target);
                            loco.store_track_progress(family, new_progress);
                        }
                        // Fresh finalize marks RawTrack handoff FIRST (for 2-node turning
                        // tracks), then accepted_head, matching `track_apply_occupation_at`
                        // (including Ares `alt_occupation` ordering), BEFORE cursor-0 unmarks start.
                        if let Some((h_at, h_layer)) = handoff_plane {
                            raw_mark_track_on_entity(
                                raw_cell_occupation,
                                entity,
                                h_at,
                                h_layer,
                                true,
                                ares_form,
                            );
                        }
                        raw_mark_track_on_entity(
                            raw_cell_occupation,
                            entity,
                            claim_at,
                            claim_layer,
                            true,
                            ares_form,
                        );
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
                        if let Some(bits) = new_applied_bits {
                            entity.foot_speed.set_speed_fraction_native_bits(bits);
                        }
                        entity.position = new_pos;
                        *hot.body_facing_mut() = new_facing;
                        let sub_cell = if let Some(c) = crossing {
                            super::movement_bridge::apply_bridge_layer_state(
                                &mut entity.locomotor,
                                hot.status_mut().on_bridge_mut(),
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
                    },
                )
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
