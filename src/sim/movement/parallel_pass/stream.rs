// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Compact worker-owned pages of movement decisions.
//!
//! A page keeps only the work the caller will publish. Pose edits,
//! reservations and callbacks use candidate offsets in the same order.

use super::{
    Arrival, BlockedRoute, EntitySlot, GroundPoseMut, MovePlan, MovementScratch, PureMove, SIM_ONE,
    SIM_ZERO, SharedCellDummy, TrackStep, TrackStop, WaitingRequest,
};

pub(super) const WIDTH: usize = 192;
const _: () = assert!(WIDTH <= u8::MAX as usize);

#[derive(Default)]
pub(super) struct Page {
    page_idx: usize,
    pub(super) actions: Vec<Action>,
    pub(super) local: Vec<GroundUpdate>,
    pub(super) ordered: Vec<(EntitySlot, PureMove)>,
    arrivals: Vec<(u8, Arrival)>,
    pub(super) rests: u32,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    /// Candidate failed admission.
    NotAdmitted(u8),
    /// Candidate needs exclusive world execution.
    Deferred(u8),
    /// Register a waiting path search without touching `EntityStore`.
    Wait(u8, WaitingRequest),
    /// Stage a pose-only update (`page.local[idx]`) into `GroundSteps`.
    Local(u8, u8),
    /// Clear the reservations on this step before it updates the pose.
    UnmarkLocal(u8, u8),
    /// Commit a cell or route change from `page.ordered`.
    Ordered(u8, u8),
}
const _: () = assert!(size_of::<Action>() <= 4);

/// Active tracks carry their motion by value. Only a crossing, slope or
/// special reservation needs the ordered, boxed representation.
pub(super) enum Decision {
    Active(EntitySlot, TrackStep),
    Ordered(MovePlan),
}

impl Decision {
    pub(super) fn active(slot: EntitySlot, track: TrackStep, ares_form: bool) -> Self {
        if track.slope.is_none()
            && track.crossing.is_none()
            && (!ares_form || (track.unmark_start.is_none() && track.unmark_handoff.is_none()))
        {
            Self::Active(slot, track)
        } else {
            Self::Ordered(MovePlan::Pure {
                slot,
                update: PureMove::Track {
                    step: Box::new(track),
                    start: None,
                },
            })
        }
    }
}

impl TrackStep {
    pub(super) fn apply_motion(&self, pose: GroundPoseMut<'_>, start: Option<&super::TrackStart>) {
        if let Some(loco) = pose.locomotor {
            loco.advance_track(
                self.family,
                self.new_progress,
                self.new_target,
                start.map(|s| (s.accepted_head, s.drive_straight)),
            );
        }
        if let Some(bits) = self.new_applied_bits {
            pose.speed.set_speed_fraction_native_bits(bits);
        }
        *pose.position = self.new_pos;
        *pose.facing = self.new_facing;
    }
}

pub(super) enum GroundUpdate {
    Track(TrackStep),
    Pose(PureMove),
}

impl GroundUpdate {
    #[inline]
    pub(super) fn apply(&self, pose: GroundPoseMut<'_>, binary_frame: u32) {
        match self {
            Self::Track(track) => {
                if track.unmark_start.is_some() {
                    pose.path.clear_blockage();
                }
                track.apply_motion(pose, None);
            }
            Self::Pose(update) => update.apply_pose(pose, binary_frame),
        }
    }
}

impl PureMove {
    #[inline]
    pub(super) fn apply_pose(&self, pose: GroundPoseMut<'_>, binary_frame: u32) {
        match self {
            Self::WalkSameCell {
                new_pos: position,
                new_facing: facing,
            } => {
                if let Some(loco) = pose.locomotor {
                    loco.begin_walk_motion();
                }
                pose.speed.set_speed_fraction(SIM_ONE);
                pose.path.clear_blockage();
                pose.path.clear_scold_latch();
                *pose.position = *position;
                *pose.facing = *facing;
            }
            Self::WalkWebbed => {
                if let Some(loco) = pose.locomotor {
                    loco.stop_movement_animation();
                }
                pose.path.clear_scold_latch();
            }
            Self::WalkBlockedCode2 { route, .. } => {
                if let Some(loco) = pose.locomotor {
                    loco.stop_movement_animation();
                }
                *pose.path = route.clock;
            }
            Self::TrackTail {
                family,
                latch,
                clear_residual,
                rest_speed_zero,
                stop,
                ..
            } => {
                if let Some(loco) = pose.locomotor {
                    if let Some(new_latched) = *latch {
                        loco.store_track_turn_latched(*family, new_latched);
                    }
                    if *clear_residual && let Some(mut progress) = loco.track_progress(*family) {
                        progress.clear_residual();
                        loco.store_track_progress(*family, progress);
                    }
                }
                if let TrackStop::Fresh {
                    turn: Some(direction),
                    ..
                } = *stop
                {
                    super::super::drive_do_turn(pose.facing, direction, binary_frame);
                }
                if *rest_speed_zero {
                    pose.speed.set_speed_fraction(SIM_ZERO);
                }
            }
            Self::TrackBlockedCode2 {
                family,
                latch,
                route,
                ..
            } => {
                *pose.path = route.clock;
                if route.retire_track() {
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
                        if route.retire_track() {
                            progress.retire_selector();
                        }
                        progress.clear_residual();
                        loco.store_track_progress(*family, progress);
                    }
                }
            }
            Self::TrackSetDest {
                family,
                latch,
                destination,
                rest_speed_zero,
                ..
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
            _ => unreachable!("only pose edits are staged"),
        }
    }
}

impl Page {
    fn new(page_idx: usize) -> Self {
        Self {
            page_idx,
            ..Self::default()
        }
    }

    fn clear(&mut self) {
        self.actions.clear();
        self.local.clear();
        self.ordered.clear();
        self.arrivals.clear();
        self.rests = 0;
    }

    #[inline]
    fn push_local(&mut self, offset: u8, update: GroundUpdate) {
        let index = self.local.len() as u8;
        let clear = matches!(&update, GroundUpdate::Track(t) if t.unmark_start.is_some() || t.unmark_handoff.is_some());
        self.local.push(update);
        self.actions.push(if clear {
            Action::UnmarkLocal(offset, index)
        } else {
            Action::Local(offset, index)
        });
    }

    #[inline]
    fn push_ordered(&mut self, offset: u8, slot: EntitySlot, update: PureMove) {
        let index = self.ordered.len() as u8;
        self.ordered.push((slot, update));
        self.actions.push(Action::Ordered(offset, index));
    }

    #[inline]
    fn push(&mut self, offset: u8, expected_slot: Option<EntitySlot>, decision: Decision) {
        let plan = match decision {
            Decision::Active(slot, track) => {
                debug_assert!(expected_slot.is_none_or(|s| s == slot));
                self.push_local(offset, GroundUpdate::Track(track));
                return;
            }
            Decision::Ordered(plan) => plan,
        };
        match plan {
            MovePlan::NotAdmitted => {
                self.actions.push(Action::NotAdmitted(offset));
            }
            MovePlan::Deferred => {
                self.actions.push(Action::Deferred(offset));
            }
            MovePlan::Arrival(arrival) => {
                self.arrivals.push((offset, arrival));
                self.actions.push(Action::Deferred(offset));
            }
            MovePlan::Pure { slot, update } => {
                if expected_slot.is_some_and(|s| s != slot) {
                    self.push_ordered(offset, slot, update);
                    return;
                }
                // A pose edit can also leave a request in the path queue.
                // Keep the worker's original payload for both commit modes.
                let (write, wait) = match update {
                    PureMove::NoOp | PureMove::WalkIdle { write: false } => return,
                    PureMove::RestingSlope { slope: None } => {
                        self.rests = self.rests.saturating_add(1);
                        return;
                    }
                    PureMove::WalkClearDoing { write: false } => (false, None),
                    PureMove::WalkNoQueueDeferPath {
                        write_clear_doing: false,
                        request,
                    } => (false, Some(request)),
                    PureMove::BlockedWait { defer_path } => (false, defer_path),
                    PureMove::WalkSameCell { .. } | PureMove::WalkWebbed => (true, None),
                    PureMove::WalkBlockedCode2 {
                        bridge_mismatch: false,
                        route:
                            BlockedRoute {
                                wait: defer_path,
                                install: None,
                                ..
                            },
                        write_clear_doing: false,
                        ..
                    }
                    | PureMove::TrackBlockedCode2 {
                        slope: None,
                        latch: None | Some(true),
                        bridge_mismatch: false,
                        route:
                            BlockedRoute {
                                wait: defer_path,
                                install: None,
                                ..
                            },
                        ..
                    } => (true, defer_path),
                    PureMove::TrackTail {
                        slope: None,
                        latch,
                        clear_residual,
                        rest_speed_zero,
                        stop,
                        ..
                    } if latch != Some(false) => {
                        let write = latch.is_some() || clear_residual || rest_speed_zero;
                        match stop {
                            TrackStop::Idle => (write, None),
                            TrackStop::Waiting(request) => (write, request),
                            TrackStop::Fresh {
                                bridge_mismatch: false,
                                install_batched_path: false,
                                turn,
                            } => (write || turn.is_some(), None),
                            TrackStop::Fresh { .. } => {
                                self.push_ordered(offset, slot, update);
                                return;
                            }
                        }
                    }
                    PureMove::TrackSetDest {
                        slope: None,
                        latch: None | Some(true),
                        ..
                    } => (true, None),
                    _ => {
                        self.push_ordered(offset, slot, update);
                        return;
                    }
                };
                if write {
                    self.push_local(offset, GroundUpdate::Pose(update));
                }
                if let Some(request) = wait {
                    self.actions.push(Action::Wait(offset, request));
                }
            }
        }
    }
}

impl MovementScratch {
    pub(super) fn build_into(
        &mut self,
        candidates: &[super::MoveCandidate],
        dummy: &SharedCellDummy,
        compute: impl Fn(usize) -> Decision + Sync,
    ) {
        let count = candidates.len();
        let needed = count.div_ceil(WIDTH);
        self.pages.truncate(needed);
        self.pages.extend((self.pages.len()..needed).map(Page::new));
        crate::sim::parallel::for_each_mut(&mut self.pages, |out| {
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

    pub(super) fn build_spatial_into(
        &mut self,
        candidates: &[super::MoveCandidate],
        dummy: &SharedCellDummy,
        config: crate::sim::world::spatial_compute::ComputeConfig,
        schedule: &crate::sim::entity_store::RegionalCohortSchedule,
        tile_of: impl Fn(usize) -> Option<(u16, u16)>,
        compute: impl Fn(usize) -> Decision + Sync,
    ) -> crate::sim::world::spatial_compute::PlanReport {
        let (decisions, report) = crate::sim::world::spatial_compute::plan_with_cohorts(
            config, schedule, candidates.len(), tile_of, || dummy.detach(),
            |detached, index| {
                let (plan, stamped) = detached.scope_stamps(|| compute(index));
                if stamped { Decision::Ordered(MovePlan::Deferred) } else { plan }
            },
        );
        let needed = candidates.len().div_ceil(WIDTH);
        self.pages.truncate(needed);
        self.pages.extend((self.pages.len()..needed).map(Page::new));
        for page in &mut self.pages { page.clear(); }
        for (index, decision) in decisions.into_iter().enumerate() {
            self.pages[index / WIDTH].push((index % WIDTH) as u8,
                Some(candidates[index].slot), decision);
        }
        report
    }

    #[inline]
    pub(super) fn pack_local(page_idx: usize, local_idx: u8) -> u32 {
        debug_assert!(usize::from(local_idx) < WIDTH);
        ((page_idx as u32) << 8) | u32::from(local_idx)
    }

    #[inline]
    pub(super) fn local_at(pages: &[Page], packed: u32) -> &GroundUpdate {
        let page_idx = (packed >> 8) as usize;
        let local_idx = (packed & 0xFF) as usize;
        &pages[page_idx].local[local_idx]
    }

    #[cfg(test)]
    pub(super) fn pages(&self) -> &[Page] {
        &self.pages
    }

    /// File ordering permutes the deferred indices, not the pages.
    pub(crate) fn arrival(&self, index: usize) -> Option<&Arrival> {
        let page = &self.pages[index / WIDTH];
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
                                update:
                                    PureMove::Track {
                                        step: track,
                                        start: None,
                                    },
                            } => Decision::active(slot, *track, false),
                            other => Decision::Ordered(other),
                        },
                    );
                }
                page
            })
            .collect();
        Self {
            pages,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn ordered_for_test(&self, index: usize) -> MovePlan {
        let page = &self.pages[index / WIDTH];
        let offset = (index % WIDTH) as u8;
        for &action in &page.actions {
            match action {
                Action::NotAdmitted(at) if at == offset => return MovePlan::NotAdmitted,
                Action::Deferred(at) if at == offset => return MovePlan::Deferred,
                Action::Ordered(at, pos) if at == offset => {
                    let (slot, update) = page.ordered[usize::from(pos)].clone();
                    return MovePlan::Pure { slot, update };
                }
                _ => {}
            }
        }
        panic!("expected an ordered/not-admitted/deferred plan at {index}");
    }
}
