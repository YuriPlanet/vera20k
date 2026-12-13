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
    peek_ready_batched_route, register_deferred_path_search,
};
use crate::sim::movement::track_fresh_dispatch::{
    FreshDispatch, FreshStage, coerce_entry_code, dispatch_entry, normalize_second_direction,
};
use crate::sim::movement::track_process::{TrackFamily, TrackPayment, TrackProcess};
use crate::sim::movement::{MovementTickStats, SpeedRules};
use crate::sim::occupancy::{
    CellListInsertion, HiddenOccupationGrid, OccupancyGrid, RawCellKey, RawCellOccupationGrid,
    VEHICLE_OCCUPATION_BIT,
    infantry_raw_occupation_mask,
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
use crate::sim::world::MoveSoundPlan;
use crate::sim::world::entity_object_type;
use crate::sim::world::EntryReadContext;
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
    /// Only a change to this actor's speed bonus affects the prepared step.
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
        GroundUpdate::track(&self.step).apply(pose);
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
    pub(crate) unmark_start: Option<DriveCoord>,
    pub(crate) unmark_handoff: Option<DriveCoord>,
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
    pub(crate) handoff_coord: Option<DriveCoord>,
    pub(crate) corner_cell: Option<((u16, u16), MovementLayer)>,
    pub(crate) consumed: u8,
    pub(crate) final_target: NativeF64Bits,
    pub(crate) new_applied_bits: Option<u64>,
    pub(crate) new_progress: TrackProgress,
    pub(crate) new_pos: Position,
    pub(crate) new_facing: FacingClass,
    pub(crate) moved_steps: u32,
    pub(crate) unmark_start: Option<DriveCoord>,
    pub(crate) unmark_handoff: Option<DriveCoord>,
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
    },
    /// Walk fresh-head admission accepted (code 0, deterministic subcell with no RNG)
    /// pending commit-time raw-subcell conflict validation.
    WalkFreshAccept {
        bridge_mismatch: bool,
        current: DriveCoord,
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
    /// Drive/Ship fresh arm accepted (code 0, straight or 2-node turn) plus its
    /// immediate cursor-0 pure `Process_Track` step, pending commit-time
    /// vehicle/infantry cell claim validation.
    TrackFreshAccept(Box<TrackFreshAcceptPlan>),
}

impl PureMove {
    /// Whether the commit takes the mover's record for writing, on
    /// [`apply_pure_one`]'s conditions; a hint's answer, for the commit's
    /// prefetch, which a wrong one costs only time.
    fn writes_entity(&self) -> bool {
        match self {
            PureMove::NoOp | PureMove::BlockedWait { .. } => false,
            PureMove::RestingSlope { slope } => slope.is_some(),
            PureMove::WalkIdle { write } | PureMove::WalkClearDoing { write } => *write,
            PureMove::WalkNoQueueDeferPath {
                write_clear_doing, ..
            } => *write_clear_doing,
            PureMove::TrackTail {
                slope,
                latch,
                clear_head,
                clear_residual,
                rest_speed_zero,
                ..
            } => {
                slope.is_some()
                    || latch.is_some()
                    || *clear_head
                    || *clear_residual
                    || *rest_speed_zero
            }
            PureMove::TrackDoorWait {
                slope,
                latch,
                bridge_mismatch,
                clear_residual,
                rest_speed_zero,
                install_batched_path,
                ..
            } => {
                slope.is_some()
                    || latch.is_some()
                    || *bridge_mismatch
                    || *clear_residual
                    || *rest_speed_zero
                    || *install_batched_path
            }
            _ => true,
        }
    }
}

pub(super) mod queued;
mod stream;
pub(crate) use stream::MovementBatch;
use stream::{Command, Decision, GroundUpdate};

/// Evaluate movement plans for all `candidates` in parallel over immutable
/// narrow component borrows.
pub(crate) fn compute_movement_batch(
    view: &ParallelMoveView<'_>,
    candidates: &[MoveCandidate],
) -> MovementBatch {
    let admission = EntryReadContext::for_movement(view);
    MovementBatch::build(candidates.len(), view.dummy, |idx| {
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
            && let Some(request) = batch.waits.check(view, &admission, slot, entity)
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
            && let Some(wait) = batch.waits.observe(view, slot)
        {
            return Decision::Enroll(slot, wait, request);
        }
        decision
    })
}

/// Commit all [`MovePlan::Pure`] updates directly into `entities`,
/// `raw_cell_occupation`, and `path_batch` in deterministic candidate order,
/// returning the indices of candidates that still need exclusive world
/// execution (including fresh-claim conflicts) and whether each candidate was
/// admitted.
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
    let mut local = GroundSteps::for_batch(entities, candidates.len());
    let mut admitted = vec![false; candidates.len()];
    let mut deferred = Vec::new();
    let mut claimed_vehicle_cells: LookupSet<(u16, u16)> = LookupSet::default();
    for (idx, command) in plans.commands().enumerate() {
        let candidate = candidates[idx];
        match command {
            Command::Wait(request, record) => {
                if let Some((slot, wait)) = record
                    && let Some(paths) = path_batch
                {
                    paths.waits.insert(entities, slot, wait);
                }
                if let Some(request) = request {
                    register_deferred(
                        path_batch,
                        resolved_terrain,
                        overlay_grid,
                        entities,
                        candidate.id,
                        request,
                        request,
                    );
                }
                stats.movers_total = stats.movers_total.saturating_add(1);
            }
            Command::Local(slot, step) => {
                if let Some(writes) = local.as_mut() {
                    writes.stage(entities, slot, candidate.id, step);
                } else {
                    entities.with_steady_preserving_mut_and_facing_at_slot(
                        slot,
                        candidate.id,
                        true,
                        resolved_terrain,
                        |actor, facing| {
                            step.apply(GroundPoseMut::borrow(actor, facing));
                        },
                    );
                }
                stats.movers_total = stats.movers_total.saturating_add(1);
                stats.moved_steps = stats.moved_steps.saturating_add(step.moved_steps());
            }
            Command::Ordered(plan, ahead) => {
                if let Some(slot) = ahead {
                    entities.warm_movement_at(slot);
                }
                match plan {
                    MovePlan::NotAdmitted => continue,
                    MovePlan::Deferred | MovePlan::Arrival(_) => {
                        deferred.push(idx);
                        continue;
                    }
                    MovePlan::Pure { slot, update } => {
                        if !apply_pure_one(
                            entities,
                            occupancy,
                            hidden_occupation,
                            raw_cell_occupation,
                            path_batch,
                            locomotor_rests,
                            stats,
                            &mut claimed_vehicle_cells,
                            path_grid,
                            resolved_terrain,
                            overlay_grid,
                            ares_form,
                            binary_frame,
                            candidate.id,
                            *slot,
                            update,
                        ) {
                            deferred.push(idx);
                            continue;
                        }
                    }
                }
            }
        }
        admitted[idx] = true;
    }
    if let Some(writes) = local {
        writes.publish(entities, resolved_terrain, |pose, step| step.apply(pose));
    }
    (admitted, deferred)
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
    if entity.sinking.is_active() || (!quiet && entity.is_falling_down()) || status.in_limbo() {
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
    super::slope_transition::state_for_entity(entity)?;
    let slope = resolved_terrain
        .and_then(|terrain| terrain.cell(entity.position.rx(), entity.position.ry()))
        .map(|cell| cell.slope_type)?;
    super::slope_transition::process_entry_changes(entity, on_bridge, slope).then_some(slope)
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
        && !(view.rules.ares_form() && entity.parasite.eater().is_some())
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
        view.entities, view.slave_managers,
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
            && let Some((_, directions)) =
                peek_unredirected_batched_route(view, id, slot, entity, dest, 0)
            && let Some(&first_dir) = directions.first()
            && (0..8).contains(&first_dir)
        {
            return compute_walk_admission(view, admission, id, slot, entity, first_dir, true);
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
        return compute_walk_admission(view, admission, id, slot, entity, direction, false);
    }

    // Active Walk step (`step_head.is_some()`).
    let body_facing = view.entities.body_facing_at(slot);
    if entity.category() != EntityCategory::Infantry && body_facing.is_rotating(frame) {
        return MovePlan::Pure {
            slot,
            update: PureMove::NoOp,
        };
    }
    if let Some(head) = super::movement_step::completed_walk_head(&entity.position, &entity.locomotor) {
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

fn compute_walk_admission(
    view: &ParallelMoveView<'_>,
    admission: &EntryReadContext<'_>,
    id: u64,
    slot: EntitySlot,
    entity: &GameEntity,
    direction: i32,
    install_batched_path: bool,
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
                        id,
                        asked,
                    )
                } else {
                    deferred_path_request(
                        view.path_batch,
                        view.resolved_terrain,
                        view.overlay_grid,
                        entity,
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
            if path_install.is_none()
                && !bridge_mismatch
                && runtime == *entity.navigation.path_runtime()
                && !super::walk_admission::walk_doing_to_clear(entity)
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
                },
            }
        }
        // Codes 4-7 retry: defer to serial walk admission (which registers RetryRecursion).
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
        if entity.navigation.nav_com().is_some() {
            return MovePlan::Deferred;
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
        || entity.parasite.is_paralyzed(frame)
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
    if entity.spawn_manager().is_some() {
        return MovePlan::Deferred;
    }

    // No-queue arm (`head.is_none()`).
    let (direction, ready_directions, force_single) = if let Some(direction) = head {
        (direction, None, false)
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
        let force_single = matches!(waiting_req, WaitingRequest::StraightReentry { .. });
        (first_dir, Some(directions), force_single)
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
    let height =
        super::ground_pose::query_object_cell_height(&cells, current, status.on_bridge());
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
    let Some(dispatch) = dispatch_entry(FreshStage::First, code, true, true) else {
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
                            id,
                            asked,
                        )
                    } else {
                        deferred_path_request(
                            view.path_batch,
                            view.resolved_terrain,
                            view.overlay_grid,
                            entity,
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
        // Retry / refusal arms defer to serial Process_Movement (which batches recursions).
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
        || [7, 8, 9, 11, 25].contains(&view.entities.movement_columns().mission(slot).current().raw())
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
                std::cmp::Ordering::Equal => view.entities.movement_columns().status(slot).on_bridge(),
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
    MovePlan::Pure {
        slot,
        update: PureMove::WalkFreshAccept {
            bridge_mismatch,
            current: physical,
            head,
            head_cell: (head_packed.0 as u16, head_packed.1 as u16),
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
    unmark_start: Option<DriveCoord>,
    unmark_handoff: Option<DriveCoord>,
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
    let mut unmark_start: Option<DriveCoord> = None;
    let mut unmark_handoff: Option<DriveCoord> = None;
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
            unmark_start = Some(super::ground_pose::position_world_coord(&pos));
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
            unmark_handoff = Some(super::ground_pose::position_world_coord(&pos));
        }
        if chain_allowed && call.is_at_chain_cursor(&progress) {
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
    overlay: Option<u8>,
    terrain: &ResolvedTerrainGrid,
    cells: &NativeCellQuery<'_>,
    ready_directions: Option<&[i32]>,
    force_single: bool,
) -> MovePlan {
    // OpenTopped riders and parasites (Ares form or Fix Original Gameplay
    // Bugs, `parasite_follows_set_location`) move with `foot_set_location`.
    if cell.0 < 0
        || cell.1 < 0
        || (view.rules.parasite_follows_set_location() && entity.parasite.eater().is_some())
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
    let (dx2, dy2) = crate::util::direction::DIRECTION_DELTAS[(second & 7) as usize];
    let next_cell = (cell.0 + dx2 as i16, cell.1 + dy2 as i16);
    let straight = crush_overlay
        || match super::track_fresh::track_overlay(
            view.resolved_terrain,
            view.overlay_grid,
            next_cell,
        ) {
            Some(ov) => {
                let (crushable, wall) =
                    super::track_fresh::overlay_flags(Some(view.rules.overlay_registry()), ov)
                        .unwrap_or((false, false));
                crushable
                    || (object.movement_zone == MovementZone::CrusherAll
                        && (wall
                            || (family == TrackFamily::Drive
                                && next_cell.0 >= 0
                                && next_cell.1 >= 0
                                && view
                                    .occupancy
                                    .first_category_on_layer(
                                        next_cell.0 as u16,
                                        next_cell.1 as u16,
                                        MovementLayer::Ground,
                                        EntityCategory::Unit,
                                        view.entities,
                                    )
                                    .is_some())))
            }
            None => false,
        };
    if straight {
        second = i32::from(direction);
    }
    let turn_index = super::drive_track::fresh_turn_index(direction, second as u8);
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
    let (accepted_head, accepted_cell, corner_cell, consumed, extra_bridge_latch) = if !two_node {
        (candidate, cell, None, 1u8, false)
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
        let Some(FreshDispatch::Accept) = dispatch_entry(FreshStage::Second, code2, true, true)
        else {
            return MovePlan::Deferred;
        };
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
            Some(((cell.0 as u16, cell.1 as u16), first_layer)),
            2u8,
            true,
        )
    };
    if accepted_cell == (entity.position.rx() as i16, entity.position.ry() as i16) {
        return MovePlan::Deferred;
    }

    // Immediate post-fresh `Process_Track` (cursor 0) evaluated purely.
    progress.select_fresh(turn_index);
    progress.accept_fresh();
    let handoff_coord =
        super::track_host::track_handoff_coord(family, &progress, accepted_head, current.z);
    if let Some(handoff) = handoff_coord {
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
    }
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
            handoff_coord,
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
            install_batched_path: ready_directions.is_some(),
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
    if (view.rules.parasite_follows_set_location() && entity.parasite.eater().is_some())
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
    Decision::active(slot, local)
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

/// Push the deferral `request` the worker answered for `id`'s `asked`
/// ([`register_deferred_path_search`]); asked again here, the check answers
/// the same. A code-2 re-path may pass its answer as `asked`: that asks the
/// same.
fn register_deferred(
    path_batch: &mut Option<PathBatch>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    entities: &EntityStore,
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
            id,
            asked,
        ) == Some(request)),
        "a pure deferral of {id} registers as its worker answered"
    );
    register_deferred_path_search(path_batch, id, request);
}

fn raw_mark_track_at(
    raw_cell_occupation: &mut RawCellOccupationGrid,
    entities: &mut EntityStore,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    slot: EntitySlot,
    id: u64,
    coord: DriveCoord,
    put: bool,
    ares_form: bool,
) {
    let (at, layer) =
        super::foot_mark::raw_occupation_plane(coord, put, resolved_terrain, path_grid);
    let on_deck = layer == MovementLayer::Bridge;
    if put {
        if ares_form {
            entities.with_non_expiry_mut_at_slot(slot, id, |entity| {
                entity.mark_ares_alt_occupation(on_deck);
            });
        }
        if on_deck {
            raw_cell_occupation.mark_deck(at.0, at.1, VEHICLE_OCCUPATION_BIT);
        } else {
            raw_cell_occupation.mark_ground(at.0, at.1, VEHICLE_OCCUPATION_BIT);
        }
        return;
    }
    let (mut deck, mut ground) = (on_deck, !on_deck);
    if ares_form
        && let Some(last) = entities
            .with_non_expiry_mut_at_slot(slot, id, |entity| entity.take_ares_alt_occupation())
            .flatten()
    {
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
    path_grid: Option<&PathGrid>,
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
                entities.with_steady_preserving_mut_at_slot(slot, id, true, resolved_terrain, |entity| {
                    super::walk_step::finish_idle(entity);
                });
            }
        }
        &PureMove::WalkClearDoing { write } => {
            stats.movers_total = stats.movers_total.saturating_add(1);
            if write {
                entities.with_steady_preserving_mut_at_slot(slot, id, true, resolved_terrain, |entity| {
                    super::walk_admission::clear_walk_doing(entity);
                });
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
                id,
                WaitingRequest::NoQueue,
                request,
            );
            if write_clear_doing {
                entities.with_steady_preserving_mut_at_slot(slot, id, true, resolved_terrain, |entity| {
                    super::walk_admission::clear_walk_doing(entity);
                });
            }
        }
        PureMove::WalkWebbed => {
            stats.movers_total = stats.movers_total.saturating_add(1);
            entities.with_steady_preserving_mut_at_slot(slot, id, true, resolved_terrain, |entity| {
                if let Some(loco) = entity.locomotor.as_mut() {
                    loco.stop_movement_animation();
                }
                entity.navigation.path_runtime_mut().clear_scold_latch();
            });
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
                    super::walk_admission::clear_walk_doing(entity);
                    *entity.navigation.path_runtime_mut() = new_runtime;
                },
            );
            if let Some(request) = defer_path {
                register_deferred(
                    path_batch,
                    resolved_terrain,
                    overlay_grid,
                    entities,
                    id,
                    request,
                    request,
                );
            }
        }
        &PureMove::WalkFreshAccept {
            bridge_mismatch,
            current,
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
            super::walk_head::raw_at(
                raw_cell_occupation,
                owner,
                current,
                false,
                resolved_terrain,
                path_grid,
            );
            super::walk_head::raw_at(
                raw_cell_occupation,
                owner,
                head,
                true,
                resolved_terrain,
                path_grid,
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
            if let Some(coord) = unmark_start {
                raw_mark_track_at(
                    raw_cell_occupation,
                    entities,
                    path_grid,
                    resolved_terrain,
                    slot,
                    id,
                    coord,
                    false,
                    ares_form,
                );
            }
            if unmark_start.is_some() {
                entities.suspend_foot_occupation_at_slot(slot, id);
            }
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
                            .apply(GroundPoseMut::borrow(entity, hot.body_facing_mut()));
                        if let Some(c) = crossing {
                            super::movement_bridge::apply_bridge_layer_state(
                                &mut entity.locomotor,
                                hot.status_mut().on_bridge_mut(),
                                c.bridge_update,
                            );
                            entity.sub_cell()
                        } else {
                            None
                        }
                    },
                )
                .flatten();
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
            if let Some(coord) = unmark_handoff {
                raw_mark_track_at(
                    raw_cell_occupation,
                    entities,
                    path_grid,
                    resolved_terrain,
                    slot,
                    id,
                    coord,
                    false,
                    ares_form,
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
            if slope.is_some()
                || latch.is_some()
                || clear_head
                || clear_residual
                || rest_speed_zero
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
                    id,
                    WaitingRequest::NoQueue,
                    request,
                );
            }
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
                handoff_coord,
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
            let (claim_at, claim_layer) = super::foot_mark::raw_occupation_plane(
                accepted_head,
                true,
                resolved_terrain,
                path_grid,
            );
            let live_bits =
                raw_cell_occupation.bits_at(RawCellKey::Real(claim_at.0, claim_at.1), claim_layer);
            let handoff_plane = handoff_coord.map(|coord| {
                super::foot_mark::raw_occupation_plane(coord, true, resolved_terrain, path_grid)
            });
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
            entities.with_steady_preserving_mut_hot_at_slot(
                slot,
                id,
                preserve_steady,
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
                },
            );
            // Fresh finalize marks RawTrack handoff FIRST (for 2-node turning
            // tracks), then accepted_head, matching `track_apply_occupation_at`
            // (including Ares `alt_occupation` ordering), BEFORE cursor-0 unmarks start.
            if let Some(coord) = handoff_coord {
                raw_mark_track_at(
                    raw_cell_occupation,
                    entities,
                    path_grid,
                    resolved_terrain,
                    slot,
                    id,
                    coord,
                    true,
                    ares_form,
                );
            }
            raw_mark_track_at(
                raw_cell_occupation,
                entities,
                path_grid,
                resolved_terrain,
                slot,
                id,
                accepted_head,
                true,
                ares_form,
            );
            if let Some(coord) = unmark_start {
                raw_mark_track_at(
                    raw_cell_occupation,
                    entities,
                    path_grid,
                    resolved_terrain,
                    slot,
                    id,
                    coord,
                    false,
                    ares_form,
                );
            }
            if unmark_start.is_some() {
                entities.suspend_foot_occupation_at_slot(slot, id);
            }
            if let Some(c) = crossing {
                occupancy.remove_on_layer(c.old_cell.0, c.old_cell.1, id, c.old_layer);
            }
            let crossing_sub_cell = entities
                .with_steady_preserving_mut_hot_at_slot(
                    slot,
                    id,
                    preserve_steady,
                    resolved_terrain,
                    |entity, mut hot| {
                        if unmark_start.is_some() {
                            entity.navigation.path_runtime_mut().clear_blockage();
                        }
                        if let Some(bits) = new_applied_bits {
                            entity.foot_speed.set_speed_fraction_native_bits(bits);
                        }
                        entity.position = new_pos;
                        *hot.body_facing_mut() = new_facing;
                        if let Some(c) = crossing {
                            super::movement_bridge::apply_bridge_layer_state(
                                &mut entity.locomotor,
                                hot.status_mut().on_bridge_mut(),
                                c.bridge_update,
                            );
                            entity.sub_cell()
                        } else {
                            None
                        }
                    },
                )
                .flatten();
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
            if let Some(coord) = unmark_handoff {
                raw_mark_track_at(
                    raw_cell_occupation,
                    entities,
                    path_grid,
                    resolved_terrain,
                    slot,
                    id,
                    coord,
                    false,
                    ares_form,
                );
            }
        }
    }
    true
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
    use crate::sim::movement::drive_locomotion::DriveLocomotionRuntime;
    use crate::sim::movement::locomotor::LocomotorState;
    use crate::sim::movement::track_process::TrackProgress;
    use crate::sim::world::Simulation;

    fn move_view<'a>(
        sim: &'a Simulation,
        rules: &'a RuleSet,
        dummy: &'a SharedCellDummy,
    ) -> ParallelMoveView<'a> {
        ParallelMoveView {
            entities: &sim.substrate.entities,
            slave_managers: &sim.substrate.slave_managers,
            playfield_bounds: sim.playfield_bounds(),
            playfield_size_height: sim.playfield_size_height(),
            object_placement_scope_depth: sim.object_placement_scope_depth(),
            occupancy: &sim.substrate.occupancy,
            raw_cell_occupation: &sim.substrate.raw_cell_occupation,
            interner: &sim.interner,
            terrain_objects: &sim.terrain_objects,
            session: &sim.session,
            debug_tools: &sim.debug_tools,
            fog: &sim.fog,
            alliances: &sim.house_alliances,
            teams: &*sim.team_script_vm,
            houses: &sim.houses,
            zone_grid: sim.map.zone_grid.as_ref(),
            path_grid: sim.map.path_grid.as_deref(),
            resolved_terrain: sim.map.resolved_terrain.as_ref(),
            dummy,
            overlay_grid: sim.map.overlay_grid.as_ref(),
            ares_firestorm: &sim.ares_firestorm,
            path_batch: sim.path_batch.as_ref(),
            entry_facts: None,
            terrain_speed_config: *sim.terrain_speed_config(),
            rules,
            module_motion_active: false,
            module_path_found_active: false,
            structure_navigation_cells: &sim.map.structure_navigation_cells,
        }
    }

    #[test]
    fn disjoint_motion_matches_serial_in_reverse_slot_order_and_with_holes() {
        let mut sim = Simulation::new();
        let mut candidates = Vec::new();
        let mut plans = Vec::new();
        for id in 1_u64..=2401 {
            let mut actor = GameEntity::test_default(id, "MTNK", "Americans", 10, 10);
            let mut new_pos = actor.position;
            new_pos.put_location(DriveCoord {
                x: 10 * 256 + 1 + (id % 240) as i32,
                y: 10 * 256 + 128,
                z: 0,
            });
            let new_facing = FacingClass::new(id as u16, 5);
            let update = match id % 4 {
                0 => PureMove::NoOp,
                1 => {
                    actor.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Walk));
                    PureMove::WalkSameCell {
                        new_pos,
                        new_facing,
                    }
                }
                2 => {
                    let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
                    loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()));
                    actor.locomotor = Some(loco);
                    PureMove::TrackActiveSameCell(Box::new(TrackActiveSameCellPlan {
                        family: TrackFamily::Drive,
                        slope: None,
                        new_pos,
                        new_facing,
                        new_target: None,
                        new_applied_bits: None,
                        new_progress: TrackProgress::for_test(0, 3, false, 0),
                        moved_steps: 1,
                        unmark_start: None,
                        unmark_handoff: None,
                        crossing: None,
                    }))
                }
                _ => PureMove::BlockedWait { defer_path: None },
            };
            sim.substrate.entities.insert(actor);
            let slot = sim.substrate.entities.slot_of(id).unwrap();
            candidates.push(MoveCandidate {
                id,
                slot,
                entered_quiet: false,
                body_frame_before_process: None,
            });
            plans.push(MovePlan::Pure { slot, update });
        }
        candidates.reverse();
        plans.reverse();
        let packed = MovementBatch::pack(&plans);
        assert_eq!(packed.commands().count(), candidates.len());
        for (command, candidate) in packed.commands().zip(&candidates) {
            match (candidate.id % 4, command) {
                (
                    0,
                    Command::Ordered(
                        MovePlan::Pure {
                            slot,
                            update: PureMove::NoOp,
                        },
                        _,
                    ),
                ) => {
                    assert_eq!(*slot, candidate.slot);
                }
                (kind @ (1 | 2), Command::Local(slot, step)) => {
                    assert_eq!(slot, candidate.slot);
                    assert_eq!(u64::from(step.moved_steps()), kind - 1);
                }
                (3, Command::Wait(None, None)) => {}
                _ => panic!("movement plan out of order for {}", candidate.id),
            }
        }
        let run = |sim: &mut Simulation, chunk| {
            sim.substrate.entities.begin_pass();
            let mut stats = MovementTickStats::default();
            let mut rests = 0;
            for (ids, updates) in candidates.chunks(chunk).zip(plans.chunks(chunk)) {
                let (admitted, deferred) = apply_pure_movement_batch(
                    &mut sim.substrate.entities,
                    &mut sim.substrate.occupancy,
                    &sim.substrate.hidden_occupation,
                    &mut sim.substrate.raw_cell_occupation,
                    &mut sim.path_batch,
                    &mut rests,
                    &mut stats,
                    None,
                    None,
                    None,
                    false,
                    0,
                    ids,
                    &MovementBatch::pack(updates),
                );
                assert!(deferred.is_empty() && admitted.iter().all(|&ok| ok));
            }
            assert_eq!(stats.moved_steps, 600);
            assert_eq!(stats.movers_total, 1801);
            for candidate in &candidates {
                assert_eq!(
                    sim.substrate.entities.written_this_pass(candidate.id),
                    matches!(candidate.id % 4, 1 | 2)
                );
            }
            crate::util::save_codec::serialize(&sim.substrate.entities).unwrap()
        };
        let serial = run(&mut sim.clone(), 193);
        let parallel = run(&mut sim, candidates.len());
        assert!(
            parallel == serial,
            "all pose, path and facing fields must agree"
        );
    }

    #[test]
    fn track_fresh_accept_marks_handoff_and_head_on_two_node_turn() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nROT=10\n\
             SpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xA1);
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("tank");
        {
            let (entity, body_facing) = sim
                .substrate
                .entities
                .get_mut_with_body_facing(id)
                .unwrap();
            // Facing East (dir 2 -> 0x4000), queued East (2) then North (0):
            // 2-node turning track passing through corner (11, 10) to head (11, 9).
            body_facing.snap(0x4000, sim.session.binary_frame());
            entity
                .navigation
                .path_replay_mut()
                .set_directions_for_test(vec![2, 0]);
            entity.locomotor = Some({
                let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
                loco.install_drive_state_for_test(Some(
                    DriveLocomotionRuntime::default()
                        .with_destination_for_test(Some(DriveCoord::cell(11, 9, 0))),
                ));
                loco
            });
        }
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate {
            id,
            slot,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        }];
        let plans = {
            let dummy = crate::sim::world::effective_shared_cell_dummy(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
            );
            let view = move_view(&sim, &rules, &dummy);
            compute_movement_batch(&view, &candidates)
        };
        let handoff = match plans.ordered_for_test(0) {
            MovePlan::Pure {
                update: PureMove::TrackFreshAccept(plan),
                ..
            } if plan.handoff_coord.is_some() => {
                assert_eq!(plan.accepted_cell, (11, 9));
                plan.handoff_coord.unwrap()
            }
            other => panic!("expected 2-node TrackFreshAccept with handoff, got {other:?}"),
        };
        let mut rests = 0;
        let mut stats = MovementTickStats::default();
        let (admitted, deferred) = apply_pure_movement_batch(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            &mut stats,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.session.binary_frame(),
            &candidates,
            &plans,
        );
        assert_eq!(admitted, vec![true]);
        assert!(deferred.is_empty());
        let (h_at, h_layer) = super::super::foot_mark::raw_occupation_plane(
            handoff,
            true,
            sim.map.resolved_terrain.as_ref(),
            sim.map.path_grid.as_deref(),
        );
        assert_ne!(
            sim.substrate
                .raw_cell_occupation
                .bits_at(RawCellKey::Real(h_at.0, h_at.1), h_layer)
                & VEHICLE_OCCUPATION_BIT,
            0,
            "2-node TrackFreshAccept must mark RawTrack handoff cell {h_at:?}"
        );
        assert_ne!(
            sim.substrate.raw_cell_occupation.ground_bits(11, 9) & VEHICLE_OCCUPATION_BIT,
            0,
            "2-node TrackFreshAccept must mark accepted head cell (11, 9)"
        );
    }

    #[test]
    fn track_residual_clears_on_post_gate_tails_and_preserves_on_pre_gate_tail() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\nROT=5\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xA2);
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("tank");
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate {
            id,
            slot,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        }];

        let seed_residual = |sim: &mut Simulation, residual: i32| {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
            loco.install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default()
                    .with_track_for_test(TrackProgress::for_test(-1, 0, false, residual)),
            ));
            entity.locomotor = Some(loco);
        };
        let current_residual = |sim: &Simulation| {
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .locomotor
                .as_ref()
                .unwrap()
                .track_progress(TrackFamily::Drive)
                .unwrap()
                .residual()
        };

        // Pre-gate TrackTail (count_mover: false) keeps residual untouched.
        seed_residual(&mut sim, 19);
        let plans = MovementBatch::pack(&[MovePlan::Pure {
            slot,
            update: PureMove::TrackTail {
                family: TrackFamily::Drive,
                slope: None,
                latch: None,
                clear_head: false,
                clear_residual: false,
                rest_speed_zero: false,
                defer_path: None,
                count_mover: false,
            },
        }]);
        let mut rests = 0;
        let mut stats = MovementTickStats::default();
        let _ = apply_pure_movement_batch(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            &mut stats,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.session.binary_frame(),
            &candidates,
            &plans,
        );
        assert_eq!(current_residual(&sim), 19);

        // Post-gate TrackTail, TrackDoorWait, TrackFreshDoTurn, and TrackBlockedCode2 clear residual.
        let post_gate_updates = [
            &PureMove::TrackTail {
                family: TrackFamily::Drive,
                slope: None,
                latch: None,
                clear_head: false,
                clear_residual: true,
                rest_speed_zero: false,
                defer_path: None,
                count_mover: true,
            },
            &PureMove::TrackDoorWait {
                family: TrackFamily::Drive,
                slope: None,
                latch: None,
                bridge_mismatch: false,
                clear_residual: true,
                rest_speed_zero: false,
                install_batched_path: false,
            },
            &PureMove::TrackFreshDoTurn {
                family: TrackFamily::Drive,
                slope: None,
                latch: None,
                bridge_mismatch: false,
                target_dir: 0x4000,
                rest_speed_zero: false,
                install_batched_path: false,
            },
            &PureMove::TrackBlockedCode2 {
                family: TrackFamily::Drive,
                slope: None,
                latch: None,
                bridge_mismatch: false,
                new_runtime: FootPathRuntime::default(),
                defer_path: None,
                rest_speed_zero: false,
                install_batched_path: None,
                clear_head_and_retire: true,
            },
        ];
        for update in post_gate_updates {
            seed_residual(&mut sim, 23);
            let plans = MovementBatch::pack(&[MovePlan::Pure {
                slot,
                update: update.clone(),
            }]);
            let _ = apply_pure_movement_batch(
                &mut sim.substrate.entities,
                &mut sim.substrate.occupancy,
                &sim.substrate.hidden_occupation,
                &mut sim.substrate.raw_cell_occupation,
                &mut sim.path_batch,
                &mut rests,
                &mut stats,
                sim.map.path_grid.as_deref(),
                sim.map.resolved_terrain.as_ref(),
                sim.map.overlay_grid.as_ref(),
                rules.ares_form(),
                sim.session.binary_frame(),
                &candidates,
                &plans,
            );
            assert_eq!(
                current_residual(&sim),
                0,
                "failed to clear residual for {update:?}"
            );
        }
    }

    #[test]
    fn apply_pure_movement_batch_defers_conflicting_fresh_claims() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n\
             [MTNK]\nStrength=300\nSpeed=6\n[E1]\nStrength=125\nSpeed=4\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xA3);
        let t1 = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("t1");
        let t2 = sim
            .spawn_object("MTNK", "Americans", 12, 10, 0, &rules)
            .expect("t2");
        let i1 = sim
            .spawn_object("E1", "Americans", 15, 10, 0, &rules)
            .expect("i1");
        let i2 = sim
            .spawn_object("E1", "Russians", 17, 10, 0, &rules)
            .expect("i2");
        let s1 = sim.substrate.entities.get_in_hot_slot(t1).unwrap().0;
        let s2 = sim.substrate.entities.get_in_hot_slot(t2).unwrap().0;
        let si1 = sim.substrate.entities.get_in_hot_slot(i1).unwrap().0;
        let si2 = sim.substrate.entities.get_in_hot_slot(i2).unwrap().0;
        let owner1 = sim.substrate.entities.get(i1).unwrap().owner();
        let owner2 = sim.substrate.entities.get(i2).unwrap().owner();

        let target_head = DriveCoord::cell(11, 10, 0);
        let base_tank = PureMove::TrackFreshAccept(Box::new(TrackFreshAcceptPlan {
            family: TrackFamily::Drive,
            slope: None,
            latch: None,
            bridge_mismatch: false,
            drive_straight: true,
            accepted_head: target_head,
            accepted_cell: (11, 10),
            handoff_coord: None,
            corner_cell: None,
            consumed: 1,
            final_target: NativeF64Bits::ONE,
            new_applied_bits: None,
            new_progress: TrackProgress::for_test(0, 0, false, 0),
            new_pos: sim.substrate.entities.get(t1).unwrap().position,
            new_facing: sim.substrate.entities.body_facing(t1).unwrap(),
            moved_steps: 0,
            unmark_start: None,
            unmark_handoff: None,
            crossing: None,
            install_batched_path: false,
        }));
        let candidates = [
            MoveCandidate {
                id: t1,
                slot: s1,
                entered_quiet: false,
                body_frame_before_process: Some(0),
            },
            MoveCandidate {
                id: t2,
                slot: s2,
                entered_quiet: false,
                body_frame_before_process: Some(0),
            },
            MoveCandidate {
                id: i1,
                slot: si1,
                entered_quiet: false,
                body_frame_before_process: Some(0),
            },
            MoveCandidate {
                id: i2,
                slot: si2,
                entered_quiet: false,
                body_frame_before_process: Some(0),
            },
        ];
        let plans = MovementBatch::pack(&[
            MovePlan::Pure {
                slot: s1,
                update: base_tank.clone(),
            },
            MovePlan::Pure {
                slot: s2,
                update: base_tank,
            },
            MovePlan::Pure {
                slot: si1,
                update: PureMove::WalkFreshAccept {
                    bridge_mismatch: false,
                    current: DriveCoord::cell(15, 10, 0),
                    head: DriveCoord::cell(16, 10, 0),
                    head_cell: (16, 10),
                    head_layer: MovementLayer::Ground,
                    subcell_mask: 0x02,
                    owner: owner1,
                    install_batched_path: false,
                },
            },
            MovePlan::Pure {
                slot: si2,
                update: PureMove::WalkFreshAccept {
                    bridge_mismatch: false,
                    current: DriveCoord::cell(17, 10, 0),
                    head: DriveCoord::cell(16, 10, 0),
                    head_cell: (16, 10),
                    head_layer: MovementLayer::Ground,
                    subcell_mask: 0x04,
                    owner: owner2,
                    install_batched_path: false,
                },
            },
        ]);
        let mut rests = 0;
        let mut stats = MovementTickStats::default();
        let (admitted, deferred) = apply_pure_movement_batch(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            &mut stats,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.session.binary_frame(),
            &candidates,
            &plans,
        );
        assert_eq!(admitted, vec![true, false, true, false]);
        assert_eq!(deferred, vec![1, 3]);
    }

    #[test]
    fn compute_one_mover_rejects_frozen_and_dying_candidates() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xA4);
        let frozen_id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("frozen");
        let dying_id = sim
            .spawn_object("MTNK", "Americans", 12, 10, 0, &rules)
            .expect("dying");
        sim.substrate
            .entities
            .status_mut_for_test(frozen_id)
            .unwrap()
            .set_warped_out_for_test(true);
        sim.substrate
            .entities
            .status_mut_for_test(dying_id)
            .unwrap()
            .death_mut_for_test()
            .begin();
        let s_frozen = sim.substrate.entities.get_in_hot_slot(frozen_id).unwrap().0;
        let s_dying = sim.substrate.entities.get_in_hot_slot(dying_id).unwrap().0;
        let candidates = [
            MoveCandidate {
                id: frozen_id,
                slot: s_frozen,
                entered_quiet: false,
                body_frame_before_process: Some(0),
            },
            MoveCandidate {
                id: dying_id,
                slot: s_dying,
                entered_quiet: false,
                body_frame_before_process: Some(0),
            },
        ];
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
        );
        let view = move_view(&sim, &rules, &dummy);
        let plans = compute_movement_batch(&view, &candidates);
        assert!(matches!(*plans.ordered_for_test(0), MovePlan::NotAdmitted));
        assert!(matches!(*plans.ordered_for_test(1), MovePlan::NotAdmitted));
    }

    #[test]
    fn track_recalc_clean_cache_hits_and_invalidates_per_cell_and_on_terrain_write() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xA5);
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
        let cell_a = (10u16, 10u16);
        let cell_b = (11u16, 10u16);
        let (idx_a, idx_b) = {
            let terrain = sim.map.resolved_terrain.as_ref().unwrap();
            (
                terrain
                    .native_fixed_cell_index(cell_a.0 as i16, cell_a.1 as i16)
                    .unwrap(),
                terrain
                    .native_fixed_cell_index(cell_b.0 as i16, cell_b.1 as i16)
                    .unwrap(),
            )
        };
        let ov_a = sim
            .map
            .overlay_grid
            .as_ref()
            .unwrap()
            .finalized_map_cell(cell_a.0, cell_a.1)
            .unwrap();
        let ov_b = sim
            .map
            .overlay_grid
            .as_ref()
            .unwrap()
            .finalized_map_cell(cell_b.0, cell_b.1)
            .unwrap();
        let stamp = crate::sim::world::track_recalc_stamp(
            sim.playfield_bounds(),
            sim.map.resolved_terrain.as_ref().unwrap(),
        );
        assert!(
            !sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .is_track_recalc_clean(stamp, idx_a, ov_a)
        );
        {
            let terrain = sim.map.resolved_terrain.as_mut().unwrap();
            terrain.mark_track_recalc_clean(stamp, idx_a, ov_a);
            terrain.mark_track_recalc_clean(stamp, idx_b, ov_b);
        }
        assert!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .is_track_recalc_clean(stamp, idx_a, ov_a)
        );
        assert!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .is_track_recalc_clean(stamp, idx_b, ov_b)
        );
        // Writing overlay on cell_a dirties ONLY cell_a; cell_b stays clean!
        sim.map
            .overlay_grid
            .as_mut()
            .unwrap()
            .write_finalized_map_cell(
                cell_a.0,
                cell_a.1,
                crate::map::authored_overlay::FinalizedOverlayCell::from_parts(0, 1),
            );
        let ov_a_dirty = sim
            .map
            .overlay_grid
            .as_ref()
            .unwrap()
            .finalized_map_cell(cell_a.0, cell_a.1)
            .unwrap();
        assert!(
            !sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .is_track_recalc_clean(stamp, idx_a, ov_a_dirty),
            "overlay write on cell_a must invalidate cell_a"
        );
        assert!(
            sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .is_track_recalc_clean(stamp, idx_b, ov_b),
            "overlay write on cell_a must NOT invalidate untouched cell_b"
        );
        // Mutating terrain bumps terrain_writes and invalidates the global stamp.
        sim.map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .set_terrain_object_occupation((5, 5), Some(1));
        let stamp_after_terrain = crate::sim::world::track_recalc_stamp(
            sim.playfield_bounds(),
            sim.map.resolved_terrain.as_ref().unwrap(),
        );
        assert_ne!(stamp, stamp_after_terrain);
        assert!(
            !sim.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .is_track_recalc_clean(stamp_after_terrain, idx_b, ov_b),
            "terrain write must invalidate global stamp"
        );
    }

    #[test]
    fn track_turn_completed_runs_pure_and_defers_if_cell_becomes_occupied() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Clear]\nFoot=100%\nTrack=100%\n\
             [VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n\
             [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [E1]\nStrength=125\nSpeed=4\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xA6);
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("tank");
        {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
            loco.install_drive_state_for_test(Some(DriveLocomotionRuntime::default()));
            loco.store_track_turn_latched(TrackFamily::Drive, true);
            entity.locomotor = Some(loco);
        }
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate {
            id,
            slot,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        }];
        let plans = {
            let dummy = crate::sim::world::effective_shared_cell_dummy(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
            );
            let view = move_view(&sim, &rules, &dummy);
            compute_movement_batch(&view, &candidates)
        };
        assert!(
            matches!(
                *plans.ordered_for_test(0),
                MovePlan::Pure {
                    update: PureMove::TrackTail {
                        latch: Some(false),
                        ..
                    },
                    ..
                }
            ),
            "turn completion in empty cell must produce Pure TrackTail(latch=Some(false)), got {:?}",
            *plans.ordered_for_test(0)
        );
        // Simulate another mover entering (10, 10) earlier in the same commit batch.
        let intruder = sim
            .spawn_object("E1", "Russians", 11, 10, 0, &rules)
            .expect("intruder");
        sim.substrate.occupancy.add_with_slot(
            10,
            10,
            intruder,
            None,
            MovementLayer::Ground,
            Some(0),
            CellListInsertion::PrependNonBuilding,
        );
        let mut rests = 0;
        let mut stats = MovementTickStats::default();
        let (admitted, deferred) = apply_pure_movement_batch(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            &mut stats,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.session.binary_frame(),
            &candidates,
            &plans,
        );
        assert_eq!(admitted, vec![false]);
        assert_eq!(
            deferred,
            vec![0],
            "turn completion must defer if another occupant entered its cell before commit"
        );
    }

    #[test]
    fn walk_cross_cell_commits_occupancy_pure_when_cells_clean() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Clear]\nFoot=100%\n\
             [InfantryTypes]\n0=E1\n\
             [E1]\nStrength=125\nSpeed=6\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xA7);
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
        let id = sim
            .spawn_object("E1", "Americans", 10, 10, 0, &rules)
            .expect("infantry");
        for cell in [(10, 10), (11, 10)] {
            crate::sim::world::recalculate_track_cell(
                sim.playfield_bounds(),
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                cell,
                Some(rules.overlay_registry()),
            );
        }
        {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            // Place near the east edge of cell (10, 10) heading into (11, 10).
            entity.position.put_location(DriveCoord {
                x: 10 * 256 + 250,
                y: 10 * 256 + 128,
                z: 0,
            });
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Walk);
            loco.set_walk_destination(Some(DriveCoord::cell(12, 10, 0)));
            loco.set_step_head(Some(DriveCoord::cell(11, 10, 0)));
            entity.locomotor = Some(loco);
        }
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate {
            id,
            slot,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        }];
        let plans = {
            let dummy = crate::sim::world::effective_shared_cell_dummy(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
            );
            let view = move_view(&sim, &rules, &dummy);
            compute_movement_batch(&view, &candidates)
        };
        assert!(
            matches!(
                *plans.ordered_for_test(0),
                MovePlan::Pure {
                    update: PureMove::WalkCrossCell {
                        old_cell: (10, 10),
                        new_cell: (11, 10),
                        ..
                    },
                    ..
                }
            ),
            "clean infantry cell crossing must run pure, got {:?}",
            *plans.ordered_for_test(0)
        );
        let mut rests = 0;
        let mut stats = MovementTickStats::default();
        let (admitted, deferred) = apply_pure_movement_batch(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            &mut stats,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.session.binary_frame(),
            &candidates,
            &plans,
        );
        assert_eq!(admitted, vec![true]);
        assert!(deferred.is_empty());
        assert!(
            sim.substrate
                .occupancy
                .get(10, 10)
                .is_none_or(|l| l.iter_layer(MovementLayer::Ground).all(|o| o.entity_id != id)),
            "WalkCrossCell must unlink old cell (10, 10)"
        );
        assert!(
            sim.substrate
                .occupancy
                .get(11, 10)
                .is_some_and(|l| l.iter_layer(MovementLayer::Ground).any(|o| o.entity_id == id)),
            "WalkCrossCell must link new cell (11, 10)"
        );
        let pos = &sim.substrate.entities.get(id).unwrap().position;
        assert_eq!((pos.rx(), pos.ry()), (11, 10));
    }

    #[test]
    fn batched_ready_route_consumed_pure_on_no_queue_track() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Clear]\nFoot=100%\nTrack=100%\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xA8);
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("tank");
        crate::sim::world::recalculate_track_cell(
            sim.playfield_bounds(),
            &mut sim.map.zone_grid,
            &mut sim.map.path_grid,
            &sim.map.structure_navigation_cells,
            &mut sim.map.resolved_terrain,
            &mut sim.map.overlay_grid,
            (10, 10),
            Some(rules.overlay_registry()),
        );
        {
            let (entity, body_facing) = sim
                .substrate
                .entities
                .get_mut_with_body_facing(id)
                .unwrap();
            body_facing.snap(0x4000, sim.session.binary_frame());
            entity
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::Cell { rx: 13, ry: 10 }));
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
            loco.install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default()
                    .with_destination_for_test(Some(DriveCoord::cell(13, 10, 0))),
            ));
            entity.locomotor = Some(loco);
        }
        super::super::path_batch::batch_path_searches(&mut sim.path_batch);
        super::super::path_batch::register_deferred_path_search(
            &mut sim.path_batch,
            id,
            WaitingRequest::NoQueue,
        );
        sim.answer_batched_work(&rules, None);
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let candidates = [MoveCandidate {
            id,
            slot,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        }];
        let plans = {
            let dummy = crate::sim::world::effective_shared_cell_dummy(
                sim.map.resolved_terrain.as_ref(),
                &sim.map.shared_cell_dummy,
            );
            let view = move_view(&sim, &rules, &dummy);
            compute_movement_batch(&view, &candidates)
        };
        assert!(
            matches!(
                plans.ordered_for_test(0),
                MovePlan::Pure {
                    update: PureMove::TrackFreshAccept(plan),
                    ..
                } if plan.install_batched_path && plan.accepted_cell == (11, 10)
            ),
            "ready no-queue batched route must be consumed in parallel, got {:?}",
            *plans.ordered_for_test(0)
        );
        assert!(
            std::mem::size_of::<MovePlan>() <= 96,
            "MovePlan size regressed to {} bytes",
            std::mem::size_of::<MovePlan>()
        );
        let mut rests = 0;
        let mut stats = MovementTickStats::default();
        let (admitted, deferred) = apply_pure_movement_batch(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            &mut stats,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.session.binary_frame(),
            &candidates,
            &plans,
        );
        assert_eq!(admitted, vec![true]);
        assert!(deferred.is_empty());
        assert_ne!(
            sim.substrate.raw_cell_occupation.ground_bits(11, 10) & VEHICLE_OCCUPATION_BIT,
            0,
            "pure batched-route TrackFreshAccept must mark (11, 10)"
        );
        assert!(
            !sim.substrate
                .entities
                .get(id)
                .unwrap()
                .navigation
                .path_replay()
                .first_direction()
                .is_none(),
            "installed batched route must populate remaining directions"
        );
    }

    #[test]
    fn track_blocked_code2_route_clears_residual_and_defers_tube_head() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Clear]\nFoot=100%\nTrack=100%\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xA9);
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("tank");
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        {
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            let mut loco = LocomotorState::for_test_kind(LocomotorKind::Drive);
            loco.install_drive_state_for_test(Some(
                DriveLocomotionRuntime::default()
                    .with_track_for_test(TrackProgress::for_test(5, 0, false, 31))
                    .with_destination_for_test(Some(DriveCoord::cell(14, 10, 0))),
            ));
            entity.locomotor = Some(loco);
        }
        super::super::path_batch::batch_path_searches(&mut sim.path_batch);
        super::super::path_batch::register_deferred_path_search(
            &mut sim.path_batch,
            id,
            WaitingRequest::Code2Ladder { urgency: 1 },
        );
        sim.answer_batched_work(&rules, None);
        let candidates = [MoveCandidate {
            id,
            slot,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        }];
        let plans = MovementBatch::pack(&[MovePlan::Pure {
            slot,
            update: PureMove::TrackBlockedCode2 {
                family: TrackFamily::Drive,
                slope: None,
                latch: None,
                bridge_mismatch: false,
                new_runtime: FootPathRuntime::default(),
                defer_path: None,
                rest_speed_zero: false,
                install_batched_path: Some(BatchedPathInstall::Code2Route),
                clear_head_and_retire: false,
            },
        }]);
        let mut rests = 0;
        let mut stats = MovementTickStats::default();
        let (admitted, deferred) = apply_pure_movement_batch(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            &mut stats,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.session.binary_frame(),
            &candidates,
            &plans,
        );
        assert_eq!(admitted, vec![true]);
        assert!(deferred.is_empty());
        let progress = sim
            .substrate
            .entities
            .get(id)
            .unwrap()
            .locomotor
            .as_ref()
            .unwrap()
            .track_progress(TrackFamily::Drive)
            .unwrap();
        assert_eq!(
            progress.residual(),
            0,
            "Code2Route commit must clear residual (matching admit_track_entry)"
        );
        assert_eq!(
            progress.turn_index(),
            5,
            "Code2Route commit must not retire selector"
        );
    }

    #[test]
    fn offline_human_player_discovery_is_noop_once_discovered() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xAA);
        let id = sim
            .spawn_object("MTNK", "Russians", 10, 10, 0, &rules)
            .expect("enemy tank");
        let americans = sim.interner.intern("Americans");
        sim.session.set_current_house_for_test(Some(americans));
        sim.fog = FogState::new(32, 32);
        sim.fog.reveal_all_for_owner(americans);
        assert!(
            !crate::sim::world::lifecycle::player_discovery_is_noop(
                &sim.substrate.entities,
                &sim.session,
                &sim.fog,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                id,
                (10, 10),
            ),
            "undiscovered unit on unshrouded cell must NOT treat discovery as no-op"
        );
        crate::sim::arena_fixture::discover(&mut sim, id);
        assert!(
            crate::sim::world::lifecycle::player_discovery_is_noop(
                &sim.substrate.entities,
                &sim.session,
                &sim.fog,
                &sim.houses,
                sim.map.resolved_terrain.as_ref(),
                id,
                (10, 10),
            ),
            "already-discovered unit in offline human game must treat discovery as no-op"
        );
    }

    #[test]
    fn recalc_neighbors_are_real_excludes_map_edges_and_is_clone_invariant() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xAB);
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
        let terrain = sim.map.resolved_terrain.as_ref().unwrap();
        let edge_idx = terrain.native_fixed_cell_index(0, 0).unwrap();
        let inner_idx = terrain.native_fixed_cell_index(10, 10).unwrap();
        assert!(
            !terrain.recalc_neighbors_are_real(edge_idx),
            "map-edge cell (0,0) must not claim all recalc neighbors are real"
        );
        assert!(
            terrain.recalc_neighbors_are_real(inner_idx),
            "interior cell (10,10) must report all recalc neighbors real"
        );
        let cloned = terrain.clone();
        let overlays = sim.map.overlay_grid.as_ref().unwrap();
        assert_eq!(
            crate::sim::world::track_cell_recalc_is_clean(
                sim.playfield_bounds(),
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                &sim.map.structure_navigation_cells,
                terrain,
                overlays,
                rules.overlay_registry(),
                (10, 10),
            ),
            crate::sim::world::track_cell_recalc_is_clean(
                sim.playfield_bounds(),
                sim.map.zone_grid.as_ref(),
                sim.map.path_grid.as_deref(),
                &sim.map.structure_navigation_cells,
                &cloned,
                overlays,
                rules.overlay_registry(),
                (10, 10),
            ),
            "track_cell_recalc_is_clean must match across terrain clones"
        );
    }

    #[test]
    fn track_active_cell_crossing_commits_occupancy_pure() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Clear]\nFoot=100%\nTrack=100%\n\
             [VehicleTypes]\n0=MTNK\n\
             [MTNK]\nStrength=300\nSpeed=6\nROT=10\nSpeedType=Track\nMovementZone=Normal\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let mut sim = rival_arena(&rules, 0xAC);
        sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
        let id = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
            .expect("tank");
        let slot = sim.substrate.entities.get_in_hot_slot(id).unwrap().0;
        let mut new_pos = sim.substrate.entities.get(id).unwrap().position;
        new_pos.put_location(DriveCoord::cell(11, 10, 0));
        let facing = sim.substrate.entities.body_facing(id).unwrap();
        let candidates = [MoveCandidate {
            id,
            slot,
            entered_quiet: false,
            body_frame_before_process: Some(0),
        }];
        let plans = MovementBatch::pack(&[MovePlan::Pure {
            slot,
            update: PureMove::TrackActiveSameCell(Box::new(TrackActiveSameCellPlan {
                family: TrackFamily::Drive,
                slope: None,
                new_pos,
                new_facing: facing,
                new_target: None,
                new_applied_bits: None,
                new_progress: TrackProgress::for_test(0, 3, false, 0),
                moved_steps: 1,
                unmark_start: None,
                unmark_handoff: None,
                crossing: Some(TrackCellCrossing {
                    old_cell: (10, 10),
                    old_layer: MovementLayer::Ground,
                    new_cell: (11, 10),
                    new_layer: MovementLayer::Ground,
                    bridge_update: super::super::movement_bridge::BridgeStateUpdate::Unchanged,
                }),
            })),
        }]);
        let mut rests = 0;
        let mut stats = MovementTickStats::default();
        let (admitted, deferred) = apply_pure_movement_batch(
            &mut sim.substrate.entities,
            &mut sim.substrate.occupancy,
            &sim.substrate.hidden_occupation,
            &mut sim.substrate.raw_cell_occupation,
            &mut sim.path_batch,
            &mut rests,
            &mut stats,
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules.ares_form(),
            sim.session.binary_frame(),
            &candidates,
            &plans,
        );
        assert_eq!(admitted, vec![true]);
        assert!(deferred.is_empty());
        assert!(
            sim.substrate
                .occupancy
                .get(10, 10)
                .is_none_or(|l| l.iter_layer(MovementLayer::Ground).all(|o| o.entity_id != id)),
            "TrackCellCrossing must unlink old cell (10, 10)"
        );
        assert!(
            sim.substrate
                .occupancy
                .get(11, 10)
                .is_some_and(|l| l.iter_layer(MovementLayer::Ground).any(|o| o.entity_id == id)),
            "TrackCellCrossing must link new cell (11, 10)"
        );
        let pos = &sim.substrate.entities.get(id).unwrap().position;
        assert_eq!((pos.rx(), pos.ry()), (11, 10));
    }
}
