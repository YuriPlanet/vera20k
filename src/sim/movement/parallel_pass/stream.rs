// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Compact worker-owned pages of movement decisions.
//!
//! No-write outcomes (resting without slope change, idle walks, pure no-ops)
//! are folded into per-page counters on the worker threads so the serial commit
//! never iterates over them. Pose-only mutations go into the per-page `local`
//! stream for parallel `GroundSteps::publish`, leaving only world-touching
//! mutations (occupancy/raw-cell claims, batched route installs, bridge/slope
//! updates) in the small `ordered` stream.

use super::queued::Wait;
use super::{
    Arrival, DriveCoord, EntitySlot, FacingClass, FootPathRuntime, GroundPoseMut, MovePlan,
    MovementLayer, NativeF64Bits, Position, PureMove, SIM_ONE, SIM_ZERO, SharedCellDummy,
    TrackActiveSameCellPlan, TrackFamily, TrackProgress, WaitingRequest,
};

pub(super) const WIDTH: usize = 192;
const _: () = assert!(WIDTH <= u8::MAX as usize);

const TRACK_HAS_TARGET: u8 = 1 << 0;
const TRACK_HAS_APPLIED: u8 = 1 << 1;
const TRACK_CLEAR_BLOCKAGE: u8 = 1 << 2;

#[derive(Default)]
pub(crate) struct MovementBatch {
    pages: Vec<Page>,
    active_pages: usize,
}

pub(super) struct Page {
    page_idx: usize,
    pub(super) actions: Vec<Action>,
    pub(super) local: Vec<GroundUpdate>,
    pub(super) unmarks: Vec<TrackUnmark>,
    pub(super) ordered: Vec<MovePlan>,
    pub(super) waits: Vec<(EntitySlot, Wait, WaitingRequest)>,
    arrivals: Vec<(u8, Arrival)>,
    pub(super) rests: u32,
    pub(super) movers_total: u32,
    pub(super) moved_steps: u32,
    pub(super) wait_count: u16,
    pub(super) deferred_count: u16,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    /// Candidate failed admission (`admitted[idx] = false`).
    NotAdmitted(u8),
    /// Candidate needs exclusive world execution (`admitted[idx] = false`, `deferred.push(idx)`).
    Deferred(u8),
    /// Register a waiting path search without touching `EntityStore`.
    Wait(u8, WaitingRequest),
    /// Enroll a traffic wait (`page.waits[idx]`) and register its path search.
    EnrollWait(u8, u8),
    /// Stage a pose-only update (`page.local[idx]`) into `GroundSteps`.
    Local(u8, u8),
    /// Clear precomputed raw vehicle occupation (`page.unmarks[idx]`) and stage `page.local`.
    UnmarkLocal(u8, u8),
    /// Commit a world-touching `MovePlan::Pure` (`page.ordered[idx]`).
    Ordered(u8, u8),
}
const _: () = assert!(size_of::<Action>() <= 4);

#[derive(Clone, Copy)]
pub(super) struct TrackUnmark {
    pub(super) start: Option<((u16, u16), MovementLayer)>,
    pub(super) handoff: Option<((u16, u16), MovementLayer)>,
    pub(super) local_idx: u8,
}

/// Worker decision for one mover before folding into a [`Page`].
pub(super) enum Decision {
    Local {
        slot: EntitySlot,
        update: GroundUpdate,
        count_mover: bool,
        moved_steps: u32,
    },
    UnmarkLocal {
        slot: EntitySlot,
        start: Option<((u16, u16), MovementLayer)>,
        handoff: Option<((u16, u16), MovementLayer)>,
        update: GroundUpdate,
        moved_steps: u32,
    },
    Enroll(EntitySlot, Wait, WaitingRequest),
    Ordered(MovePlan),
}

impl Decision {
    pub(super) fn active(
        slot: EntitySlot,
        track: TrackActiveSameCellPlan,
        ares_form: bool,
    ) -> Self {
        if track.slope.is_none() && track.crossing.is_none() {
            if track.unmark_start.is_none() && track.unmark_handoff.is_none() {
                return Self::Local {
                    slot,
                    moved_steps: track.moved_steps,
                    update: GroundUpdate::track(&track),
                    count_mover: true,
                };
            }
            if !ares_form {
                return Self::UnmarkLocal {
                    slot,
                    start: track.unmark_start,
                    handoff: track.unmark_handoff,
                    moved_steps: track.moved_steps,
                    update: GroundUpdate::track_with_blockage(&track, track.unmark_start.is_some()),
                };
            }
        }
        Self::Ordered(MovePlan::Pure {
            slot,
            update: PureMove::TrackActiveSameCell(Box::new(track)),
        })
    }
}

pub(super) struct TrackStep {
    family: TrackFamily,
    flags: u8,
    target_bits: u64,
    applied_bits: u64,
    progress: TrackProgress,
}

pub(super) enum GroundUpdate {
    WalkSameCell {
        position: Position,
        facing: FacingClass,
    },
    TrackActive {
        position: Position,
        facing: FacingClass,
        step: TrackStep,
    },
    WalkWebbed,
    WalkBlocked {
        new_runtime: FootPathRuntime,
    },
    TrackNotAdmitted {
        family: TrackFamily,
        rest_speed_zero: bool,
    },
    TrackTail {
        family: TrackFamily,
        latch: Option<bool>,
        clear_head: bool,
        clear_residual: bool,
        rest_speed_zero: bool,
    },
    TrackTurn {
        family: TrackFamily,
        latch: Option<bool>,
        target_dir: u16,
        rest_speed_zero: bool,
    },
    TrackBlocked {
        family: TrackFamily,
        latch: Option<bool>,
        new_runtime: FootPathRuntime,
        rest_speed_zero: bool,
        clear_head_and_retire: bool,
    },
    TrackSetDest {
        family: TrackFamily,
        latch: Option<bool>,
        destination: Option<DriveCoord>,
        rest_speed_zero: bool,
    },
}

impl GroundUpdate {
    pub(super) fn track(plan: &TrackActiveSameCellPlan) -> Self {
        Self::track_with_blockage(plan, false)
    }

    pub(super) fn track_with_blockage(plan: &TrackActiveSameCellPlan, clear_blockage: bool) -> Self {
        let mut flags = 0u8;
        let target_bits = match plan.new_target {
            Some(target) => {
                flags |= TRACK_HAS_TARGET;
                target.bits()
            }
            None => 0,
        };
        let applied_bits = match plan.new_applied_bits {
            Some(bits) => {
                flags |= TRACK_HAS_APPLIED;
                bits
            }
            None => 0,
        };
        if clear_blockage {
            flags |= TRACK_CLEAR_BLOCKAGE;
        }
        Self::TrackActive {
            position: plan.new_pos,
            facing: plan.new_facing,
            step: TrackStep {
                family: plan.family,
                flags,
                target_bits,
                applied_bits,
                progress: plan.new_progress,
            },
        }
    }

    #[inline]
    pub(super) fn apply(&self, pose: GroundPoseMut<'_>, binary_frame: u32) {
        match self {
            Self::WalkSameCell { position, facing } => {
                if let Some(loco) = pose.locomotor {
                    loco.begin_walk_motion();
                }
                pose.speed.set_speed_fraction(SIM_ONE);
                pose.path.clear_blockage();
                pose.path.clear_scold_latch();
                *pose.position = *position;
                *pose.facing = *facing;
            }
            Self::TrackActive {
                position,
                facing,
                step,
            } => {
                if step.flags & TRACK_CLEAR_BLOCKAGE != 0 {
                    pose.path.clear_blockage();
                }
                if let Some(loco) = pose.locomotor {
                    if step.flags & TRACK_HAS_TARGET != 0 {
                        loco.store_track_target_fraction_native(
                            step.family,
                            NativeF64Bits::from_bits(step.target_bits),
                        );
                    }
                    loco.store_track_progress(step.family, step.progress);
                }
                if step.flags & TRACK_HAS_APPLIED != 0 {
                    pose.speed.set_speed_fraction_native_bits(step.applied_bits);
                }
                *pose.position = *position;
                *pose.facing = *facing;
            }
            Self::WalkWebbed => {
                if let Some(loco) = pose.locomotor {
                    loco.stop_movement_animation();
                }
                pose.path.clear_scold_latch();
            }
            Self::WalkBlocked { new_runtime } => {
                if let Some(loco) = pose.locomotor {
                    loco.stop_movement_animation();
                }
                *pose.path = *new_runtime;
            }
            Self::TrackNotAdmitted {
                family,
                rest_speed_zero,
            } => {
                if let Some(loco) = pose.locomotor
                    && let Some(mut track) = loco.track_progress(*family)
                {
                    track.clear_residual();
                    loco.store_track_progress(*family, track);
                }
                if *rest_speed_zero {
                    pose.speed.set_speed_fraction(SIM_ZERO);
                }
            }
            Self::TrackTail {
                family,
                latch,
                clear_head,
                clear_residual,
                rest_speed_zero,
            } => {
                if let Some(loco) = pose.locomotor {
                    if let Some(new_latched) = *latch {
                        loco.store_track_turn_latched(*family, new_latched);
                    }
                    if *clear_head && loco.track_head(*family).is_some() {
                        loco.store_track_head(*family, None);
                        loco.store_track_valid(*family, false);
                    }
                    if *clear_residual
                        && let Some(mut progress) = loco.track_progress(*family)
                    {
                        progress.clear_residual();
                        loco.store_track_progress(*family, progress);
                    }
                }
                if *rest_speed_zero {
                    pose.speed.set_speed_fraction(SIM_ZERO);
                }
            }
            Self::TrackTurn {
                family,
                latch,
                target_dir,
                rest_speed_zero,
            } => {
                if let Some(loco) = pose.locomotor {
                    if let Some(new_latched) = *latch {
                        loco.store_track_turn_latched(*family, new_latched);
                    }
                    if let Some(mut progress) = loco.track_progress(*family)
                        && progress.residual() != 0
                    {
                        progress.clear_residual();
                        loco.store_track_progress(*family, progress);
                    }
                }
                super::super::drive_do_turn(pose.facing, *target_dir, binary_frame);
                if *rest_speed_zero {
                    pose.speed.set_speed_fraction(SIM_ZERO);
                }
            }
            Self::TrackBlocked {
                family,
                latch,
                new_runtime,
                rest_speed_zero,
                clear_head_and_retire,
            } => {
                *pose.path = *new_runtime;
                if *clear_head_and_retire {
                    pose.path.clear_scold_latch();
                }
                if let Some(loco) = pose.locomotor {
                    if let Some(new_latched) = *latch {
                        loco.store_track_turn_latched(*family, new_latched);
                    }
                    if loco.track_head(*family).is_some() {
                        loco.store_track_head(*family, None);
                        loco.store_track_valid(*family, false);
                    }
                    if let Some(mut progress) = loco.track_progress(*family) {
                        if *clear_head_and_retire {
                            progress.retire_selector();
                        }
                        progress.clear_residual();
                        loco.store_track_progress(*family, progress);
                    }
                }
                if *rest_speed_zero {
                    pose.speed.set_speed_fraction(SIM_ZERO);
                }
            }
            Self::TrackSetDest {
                family,
                latch,
                destination,
                rest_speed_zero,
            } => {
                if let Some(loco) = pose.locomotor {
                    if let Some(new_latched) = *latch {
                        loco.store_track_turn_latched(*family, new_latched);
                    }
                    loco.ensure_installed_track_state();
                    loco.store_track_destination(*family, *destination);
                }
                if *rest_speed_zero {
                    pose.speed.set_speed_fraction(SIM_ZERO);
                }
            }
        }
    }
}

impl Page {
    fn new(page_idx: usize) -> Self {
        Self {
            page_idx,
            actions: Vec::new(),
            local: Vec::new(),
            unmarks: Vec::new(),
            ordered: Vec::new(),
            waits: Vec::new(),
            arrivals: Vec::new(),
            rests: 0,
            movers_total: 0,
            moved_steps: 0,
            wait_count: 0,
            deferred_count: 0,
        }
    }

    fn clear(&mut self) {
        self.actions.clear();
        self.local.clear();
        self.unmarks.clear();
        self.ordered.clear();
        self.waits.clear();
        self.arrivals.clear();
        self.rests = 0;
        self.movers_total = 0;
        self.moved_steps = 0;
        self.wait_count = 0;
        self.deferred_count = 0;
    }

    #[inline]
    fn push_local(
        &mut self,
        offset: u8,
        update: GroundUpdate,
        count_mover: bool,
        moved_steps: u32,
    ) {
        if count_mover {
            self.movers_total = self.movers_total.saturating_add(1);
        }
        self.moved_steps = self.moved_steps.saturating_add(moved_steps);
        let index = self.local.len() as u8;
        self.local.push(update);
        self.actions.push(Action::Local(offset, index));
    }

    #[inline]
    fn push_wait(&mut self, offset: u8, request: WaitingRequest) {
        self.wait_count = self.wait_count.saturating_add(1);
        self.actions.push(Action::Wait(offset, request));
    }

    #[inline]
    fn push_ordered(&mut self, offset: u8, plan: MovePlan) {
        let index = self.ordered.len() as u8;
        self.ordered.push(plan);
        self.actions.push(Action::Ordered(offset, index));
    }

    #[inline]
    fn push(&mut self, offset: u8, expected_slot: Option<EntitySlot>, decision: Decision) {
        let plan = match decision {
            Decision::Local {
                slot,
                update,
                count_mover,
                moved_steps,
            } => {
                debug_assert!(expected_slot.is_none_or(|s| s == slot));
                self.push_local(offset, update, count_mover, moved_steps);
                return;
            }
            Decision::UnmarkLocal {
                slot,
                start,
                handoff,
                update,
                moved_steps,
            } => {
                debug_assert!(expected_slot.is_none_or(|s| s == slot));
                self.movers_total = self.movers_total.saturating_add(1);
                self.moved_steps = self.moved_steps.saturating_add(moved_steps);
                let local_idx = self.local.len() as u8;
                self.local.push(update);
                let unmark_idx = self.unmarks.len() as u8;
                self.unmarks.push(TrackUnmark {
                    start,
                    handoff,
                    local_idx,
                });
                self.actions.push(Action::UnmarkLocal(offset, unmark_idx));
                return;
            }
            Decision::Enroll(slot, wait, request) => {
                self.movers_total = self.movers_total.saturating_add(1);
                self.wait_count = self.wait_count.saturating_add(1);
                let index = self.waits.len() as u8;
                self.waits.push((slot, wait, request));
                self.actions.push(Action::EnrollWait(offset, index));
                return;
            }
            Decision::Ordered(plan) => plan,
        };
        match plan {
            MovePlan::NotAdmitted => {
                self.actions.push(Action::NotAdmitted(offset));
            }
            MovePlan::Deferred => {
                self.deferred_count = self.deferred_count.saturating_add(1);
                self.actions.push(Action::Deferred(offset));
            }
            MovePlan::Arrival(arrival) => {
                self.deferred_count = self.deferred_count.saturating_add(1);
                self.arrivals.push((offset, arrival));
                self.actions.push(Action::Deferred(offset));
            }
            MovePlan::Pure { slot, update } => {
                let slot_matches = expected_slot.is_none_or(|s| s == slot);
                match update {
                    PureMove::NoOp | PureMove::WalkIdle { write: false } => {}
                    PureMove::RestingSlope { slope: None } => {
                        self.rests = self.rests.saturating_add(1);
                    }
                    PureMove::WalkClearDoing { write: false } => {
                        self.movers_total = self.movers_total.saturating_add(1);
                    }
                    PureMove::WalkNoQueueDeferPath {
                        write_clear_doing: false,
                        request,
                    } if slot_matches => {
                        self.movers_total = self.movers_total.saturating_add(1);
                        self.push_wait(offset, request);
                    }
                    PureMove::BlockedWait { defer_path } if slot_matches => {
                        self.movers_total = self.movers_total.saturating_add(1);
                        if let Some(request) = defer_path {
                            self.push_wait(offset, request);
                        }
                    }
                    PureMove::WalkSameCell {
                        new_pos,
                        new_facing,
                    } if slot_matches => {
                        self.push_local(
                            offset,
                            GroundUpdate::WalkSameCell {
                                position: new_pos,
                                facing: new_facing,
                            },
                            true,
                            0,
                        );
                    }
                    PureMove::WalkWebbed if slot_matches => {
                        self.push_local(offset, GroundUpdate::WalkWebbed, true, 0);
                    }
                    PureMove::WalkBlockedCode2 {
                        bridge_mismatch: false,
                        new_runtime,
                        defer_path,
                        install_batched_path: None,
                        write_clear_doing: false,
                    } if slot_matches => {
                        self.push_local(
                            offset,
                            GroundUpdate::WalkBlocked { new_runtime },
                            true,
                            0,
                        );
                        if let Some(request) = defer_path {
                            self.push_wait(offset, request);
                        }
                    }
                    PureMove::TrackNotAdmitted {
                        family,
                        slope: None,
                        rest_speed_zero,
                    } if slot_matches => {
                        self.push_local(
                            offset,
                            GroundUpdate::TrackNotAdmitted {
                                family,
                                rest_speed_zero,
                            },
                            true,
                            0,
                        );
                    }
                    PureMove::TrackTail {
                        family,
                        slope: None,
                        latch,
                        clear_head,
                        clear_residual,
                        rest_speed_zero,
                        defer_path,
                        count_mover,
                    } if slot_matches && latch != Some(false) => {
                        if latch.is_some() || clear_head || clear_residual || rest_speed_zero {
                            self.push_local(
                                offset,
                                GroundUpdate::TrackTail {
                                    family,
                                    latch,
                                    clear_head,
                                    clear_residual,
                                    rest_speed_zero,
                                },
                                count_mover,
                                0,
                            );
                        } else if count_mover {
                            self.movers_total = self.movers_total.saturating_add(1);
                        }
                        if let Some(request) = defer_path {
                            self.push_wait(offset, request);
                        }
                    }
                    PureMove::TrackDoorWait {
                        family,
                        slope: None,
                        latch,
                        bridge_mismatch: false,
                        clear_residual,
                        rest_speed_zero,
                        install_batched_path: false,
                    } if slot_matches && latch != Some(false) => {
                        if latch.is_some() || clear_residual || rest_speed_zero {
                            self.push_local(
                                offset,
                                GroundUpdate::TrackTail {
                                    family,
                                    latch,
                                    clear_head: false,
                                    clear_residual,
                                    rest_speed_zero,
                                },
                                true,
                                0,
                            );
                        } else {
                            self.movers_total = self.movers_total.saturating_add(1);
                        }
                    }
                    PureMove::TrackFreshDoTurn {
                        family,
                        slope: None,
                        latch,
                        bridge_mismatch: false,
                        target_dir,
                        rest_speed_zero,
                        install_batched_path: false,
                    } if slot_matches && latch != Some(false) => {
                        self.push_local(
                            offset,
                            GroundUpdate::TrackTurn {
                                family,
                                latch,
                                target_dir,
                                rest_speed_zero,
                            },
                            true,
                            0,
                        );
                    }
                    PureMove::TrackBlockedCode2 {
                        family,
                        slope: None,
                        latch,
                        bridge_mismatch: false,
                        new_runtime,
                        defer_path,
                        rest_speed_zero,
                        install_batched_path: None,
                        clear_head_and_retire,
                    } if slot_matches && latch != Some(false) => {
                        self.push_local(
                            offset,
                            GroundUpdate::TrackBlocked {
                                family,
                                latch,
                                new_runtime,
                                rest_speed_zero,
                                clear_head_and_retire,
                            },
                            true,
                            0,
                        );
                        if let Some(request) = defer_path {
                            self.push_wait(offset, request);
                        }
                    }
                    PureMove::TrackSetDest {
                        family,
                        slope: None,
                        latch,
                        destination,
                        rest_speed_zero,
                    } if slot_matches && latch != Some(false) => {
                        self.push_local(
                            offset,
                            GroundUpdate::TrackSetDest {
                                family,
                                latch,
                                destination,
                                rest_speed_zero,
                            },
                            false,
                            0,
                        );
                    }
                    other => {
                        self.push_ordered(offset, MovePlan::Pure { slot, update: other });
                    }
                }
            }
        }
    }
}

impl MovementBatch {
    pub(crate) fn clear(&mut self) {
        for page in &mut self.pages[..self.active_pages] {
            page.clear();
        }
        self.active_pages = 0;
    }

    pub(super) fn build_into(
        &mut self,
        candidates: &[super::MoveCandidate],
        dummy: &SharedCellDummy,
        compute: impl Fn(usize) -> Decision + Sync,
    ) {
        let count = candidates.len();
        let needed = count.div_ceil(WIDTH);
        if self.pages.len() < needed {
            let old_len = self.pages.len();
            self.pages.reserve(needed - old_len);
            for page_idx in old_len..needed {
                self.pages.push(Page::new(page_idx));
            }
        }
        self.active_pages = needed;
        crate::sim::parallel::for_each_mut(&mut self.pages[..needed], |out| {
            out.clear();
            let start = out.page_idx * WIDTH;
            let end = (start + WIDTH).min(count);
            let mut detached = dummy.detach();
            for index in start..end {
                let (plan, stamped) = detached.scope_stamps(|| compute(index));
                out.push(
                    (index - start) as u8,
                    Some(candidates[index].slot),
                    if stamped {
                        Decision::Ordered(MovePlan::Deferred)
                    } else {
                        plan
                    },
                );
            }
        });
    }

    #[inline]
    pub(super) fn pack_local(page_idx: usize, local_idx: u8) -> u32 {
        debug_assert!(usize::from(local_idx) < WIDTH);
        ((page_idx as u32) << 8) | u32::from(local_idx)
    }

    #[inline]
    pub(super) fn local_at(&self, packed: u32) -> &GroundUpdate {
        let page_idx = (packed >> 8) as usize;
        let local_idx = (packed & 0xFF) as usize;
        &self.pages[page_idx].local[local_idx]
    }

    #[inline]
    pub(super) fn pages(&self) -> &[Page] {
        &self.pages[..self.active_pages]
    }

    /// File ordering permutes the deferred indices, not the pages.
    pub(crate) fn arrival(&self, index: usize) -> Option<&Arrival> {
        let page = &self.pages[..self.active_pages][index / WIDTH];
        let offset = (index % WIDTH) as u8;
        page.arrivals
            .iter()
            .find_map(|(at, arrival)| (*at == offset).then_some(arrival))
    }

    #[cfg(test)]
    pub(super) fn pack(plans: &[MovePlan]) -> Self {
        let pages: Vec<Page> = plans
            .chunks(WIDTH)
            .enumerate()
            .map(|(page_idx, slice)| {
                let mut page = Page::new(page_idx);
                for (offset, plan) in slice.iter().cloned().enumerate() {
                    page.push(
                        offset as u8,
                        None,
                        match plan {
                            MovePlan::Pure {
                                slot,
                                update: PureMove::TrackActiveSameCell(track),
                            } => Decision::active(slot, *track, false),
                            other => Decision::Ordered(other),
                        },
                    );
                }
                page
            })
            .collect();
        let active_pages = pages.len();
        Self {
            pages,
            active_pages,
        }
    }

    #[cfg(test)]
    pub(super) fn ordered_for_test(&self, index: usize) -> &MovePlan {
        static NOT_ADMITTED: MovePlan = MovePlan::NotAdmitted;
        static DEFERRED: MovePlan = MovePlan::Deferred;
        let page = &self.pages[..self.active_pages][index / WIDTH];
        let offset = (index % WIDTH) as u8;
        for &action in &page.actions {
            match action {
                Action::NotAdmitted(at) if at == offset => return &NOT_ADMITTED,
                Action::Deferred(at) if at == offset => return &DEFERRED,
                Action::Ordered(at, pos) if at == offset => return &page.ordered[usize::from(pos)],
                _ => {}
            }
        }
        panic!("expected an ordered/not-admitted/deferred plan at {index}");
    }
}
