// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Each worker owns a short run of movement decisions. A waiting mover
//! emits just its registration, and a local step only the fields needed to
//! publish the pose. Only the ordered stream carries reservation and route
//! details. Each stream has at most WIDTH entries, visited in insertion order.
//! No operation retains a pointer into a worker's scratch space.

use super::queued::Wait;
use super::{
    EntitySlot, FacingClass, GroundPoseMut, MovePlan, NativeF64Bits, Position, PureMove, SIM_ONE,
    SharedCellDummy, TrackActiveSameCellPlan, TrackFamily, TrackProgress, WaitingRequest,
};

const WIDTH: usize = 96;
const _: () = assert!(WIDTH <= u8::MAX as usize + 1);

pub(crate) struct MovementBatch(Vec<Page>);

struct Page {
    order: Vec<Entry>,
    local: Vec<GroundUpdate>,
    ordered: Vec<MovePlan>,
    waits: Vec<(EntitySlot, Wait)>,
}

enum Entry {
    Wait(Option<WaitingRequest>, Option<u8>),
    Local(EntitySlot, u8),
    Ordered(u8),
}

/// A worker returns a local track position directly, before allocating the
/// route and occupation record needed only at handoffs. This value lives
/// for one actor. The retained order column carries only a slot and index.
pub(super) enum Decision {
    Local(EntitySlot, GroundUpdate),
    Enroll(EntitySlot, Wait, WaitingRequest),
    Ordered(MovePlan),
}

impl Decision {
    pub(super) fn active(slot: EntitySlot, track: TrackActiveSameCellPlan) -> Self {
        if track.slope.is_none()
            && track.unmark_start.is_none()
            && track.unmark_handoff.is_none()
            && track.crossing.is_none()
        {
            Self::Local(slot, GroundUpdate::track(&track))
        } else {
            Self::Ordered(MovePlan::Pure {
                slot,
                update: PureMove::TrackActiveSameCell(Box::new(track)),
            })
        }
    }
}

pub(super) enum Command<'a> {
    Wait(Option<WaitingRequest>, Option<(EntitySlot, Wait)>),
    Local(EntitySlot, &'a GroundUpdate),
    Ordered(&'a MovePlan, Option<EntitySlot>),
}

pub(super) struct GroundUpdate {
    position: Position,
    facing: FacingClass,
    track: Option<TrackStep>,
}

struct TrackStep {
    family: TrackFamily,
    target: Option<NativeF64Bits>,
    applied: Option<u64>,
    progress: TrackProgress,
    moved_steps: u32,
}

impl GroundUpdate {
    pub(super) fn track(plan: &TrackActiveSameCellPlan) -> Self {
        Self {
            position: plan.new_pos,
            facing: plan.new_facing,
            track: Some(TrackStep {
                family: plan.family,
                target: plan.new_target,
                applied: plan.new_applied_bits,
                progress: plan.new_progress,
                moved_steps: plan.moved_steps,
            }),
        }
    }

    pub(super) fn moved_steps(&self) -> u32 {
        self.track.as_ref().map_or(0, |track| track.moved_steps)
    }

    #[inline]
    pub(super) fn apply(&self, pose: GroundPoseMut<'_>) {
        if let Some(step) = &self.track {
            if let Some(loco) = pose.locomotor {
                if let Some(target) = step.target {
                    loco.store_track_target_fraction_native(step.family, target);
                }
                loco.store_track_progress(step.family, step.progress);
            }
            if let Some(bits) = step.applied {
                pose.speed.set_speed_fraction_native_bits(bits);
            }
        } else {
            if let Some(loco) = pose.locomotor {
                loco.begin_walk_motion();
            }
            pose.speed.set_speed_fraction(SIM_ONE);
            pose.path.clear_blockage();
            pose.path.clear_scold_latch();
        }
        *pose.position = self.position;
        *pose.facing = self.facing;
    }
}

impl Page {
    fn new(count: usize) -> Self {
        Self {
            order: Vec::with_capacity(count),
            local: Vec::with_capacity(count / 2),
            ordered: Vec::with_capacity(count / 2),
            waits: Vec::new(),
        }
    }

    #[inline]
    fn push(&mut self, decision: Decision) {
        let plan = match decision {
            Decision::Local(slot, update) => {
                let entry = self.step(slot, update);
                self.order.push(entry);
                return;
            }
            Decision::Enroll(slot, wait, request) => {
                let index = self.waits.len() as u8;
                self.waits.push((slot, wait));
                self.order.push(Entry::Wait(Some(request), Some(index)));
                return;
            }
            Decision::Ordered(plan) => plan,
        };
        let entry = match &plan {
            MovePlan::Pure {
                update: PureMove::BlockedWait { defer_path },
                ..
            } => Entry::Wait(*defer_path, None),
            MovePlan::Pure {
                slot,
                update:
                    PureMove::WalkSameCell {
                        new_pos,
                        new_facing,
                    },
            } => self.step(
                *slot,
                GroundUpdate {
                    position: *new_pos,
                    facing: *new_facing,
                    track: None,
                },
            ),
            _ => {
                let index = self.ordered.len() as u8;
                self.ordered.push(plan);
                Entry::Ordered(index)
            }
        };
        self.order.push(entry);
    }

    fn step(&mut self, slot: EntitySlot, step: GroundUpdate) -> Entry {
        let index = self.local.len() as u8;
        self.local.push(step);
        Entry::Local(slot, index)
    }

    fn command(&self, entry: &Entry) -> Command<'_> {
        match *entry {
            Entry::Wait(request, index) => {
                Command::Wait(request, index.map(|i| self.waits[usize::from(i)]))
            }
            Entry::Local(slot, i) => Command::Local(slot, &self.local[usize::from(i)]),
            Entry::Ordered(i) => {
                let index = usize::from(i);
                let ahead = match self
                    .ordered
                    .get(index + crate::util::prefetch::COMMIT_AHEAD)
                {
                    Some(MovePlan::Pure { slot, update }) if update.writes_entity() => Some(*slot),
                    _ => None,
                };
                Command::Ordered(&self.ordered[index], ahead)
            }
        }
    }
}

impl MovementBatch {
    pub(super) fn build(
        count: usize,
        dummy: &SharedCellDummy,
        compute: impl Fn(usize) -> Decision + Sync,
    ) -> Self {
        Self(crate::sim::parallel::map_indices_with_worker_init(
            count.div_ceil(WIDTH),
            || dummy.detach(),
            |detached, page| {
                let start = page * WIDTH;
                let end = (start + WIDTH).min(count);
                let mut out = Page::new(end - start);
                for index in start..end {
                    let (plan, stamped) = detached.scope_stamps(|| compute(index));
                    out.push(if stamped {
                        Decision::Ordered(MovePlan::Deferred)
                    } else {
                        plan
                    });
                }
                out
            },
        ))
    }

    /// File ordering permutes the deferred indices, not the pages.
    pub(crate) fn arrival(&self, index: usize) -> Option<&super::Arrival> {
        let page = &self.0[index / WIDTH];
        let Entry::Ordered(offset) = page.order[index % WIDTH] else {
            return None;
        };
        match &page.ordered[usize::from(offset)] {
            MovePlan::Arrival(arrival) => Some(arrival),
            _ => None,
        }
    }

    pub(super) fn commands(&self) -> impl Iterator<Item = Command<'_>> {
        self.0
            .iter()
            .flat_map(|page| page.order.iter().map(|entry| page.command(entry)))
    }

    #[cfg(test)]
    pub(super) fn pack(plans: &[MovePlan]) -> Self {
        Self(
            plans
                .chunks(WIDTH)
                .map(|slice| {
                    let mut page = Page::new(slice.len());
                    for plan in slice.iter().cloned() {
                        page.push(match plan {
                            MovePlan::Pure {
                                slot,
                                update: PureMove::TrackActiveSameCell(track),
                            } => Decision::active(slot, *track),
                            other => Decision::Ordered(other),
                        });
                    }
                    page
                })
                .collect(),
        )
    }

    #[cfg(test)]
    pub(super) fn ordered_for_test(&self, index: usize) -> &MovePlan {
        let page = &self.0[index / WIDTH];
        let Entry::Ordered(pos) = page.order[index % WIDTH] else {
            panic!("expected an ordered plan at {index}");
        };
        &page.ordered[usize::from(pos)]
    }
}
