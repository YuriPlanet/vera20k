// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The admission workers produce two streams per range. Local clock writes
//! stay compact. Only exceptions carry the full plan or need indexing before
//! the ordered commit. Neither the range boundaries nor the pool size affect
//! the order of writes, the approach requests or the published steady marks.

use super::{
    BTreeSet, BombList, EntitySlot, EntityStore, IdleSleep, MoveCandidate, Phase1WorldInvalidation,
    PreMovePlan, SharedCellDummy, SteadyHandler,
};
use crate::sim::world::techno_ai::{AdmissionScan, ScanAnswer};

const WIDTH: usize = 128;

pub(in crate::sim::world) struct Batch(Vec<Page>);

struct Page {
    order: Vec<Entry>,
    exceptions: Vec<(u8, PreMovePlan)>,
}

enum Entry {
    Clock(Clock),
    Exception(u8),
}

const _: () = assert!(WIDTH <= u8::MAX as usize + 1 && size_of::<Entry>() <= 24);

#[derive(Clone, Copy)]
pub(in crate::sim::world) struct Clock {
    slot: EntitySlot,
    entered_quiet: bool,
    advance_stage: bool,
    target_check_counted: bool,
    plan_deps: u8,
    body_frame_before_process: Option<u32>,
}

pub(in crate::sim::world) enum Visit<'a> {
    Clock(Clock),
    Full(&'a PreMovePlan),
}

impl Visit<'_> {
    #[inline]
    pub(in crate::sim::world) fn expand(self) -> PreMovePlan {
        match self {
            Self::Full(plan) => *plan,
            Self::Clock(clock) => PreMovePlan::SteadyFoot {
                slot: clock.slot,
                entered_quiet: clock.entered_quiet,
                advance_stage: clock.advance_stage,
                target_check_counted: clock.target_check_counted,
                plan_deps: clock.plan_deps,
                body_frame_before_process: clock.body_frame_before_process,
                newly_steady: false,
                newly_steady_summary: None,
                recover_health: None,
                gattling: false,
                due_handler: SteadyHandler::None,
                watch_target_id: None,
                passive_scan: false,
            },
        }
    }
}

impl Page {
    fn new(len: usize) -> Self {
        Self {
            order: Vec::with_capacity(len),
            exceptions: Vec::with_capacity(len / 4),
        }
    }

    #[inline]
    fn push(&mut self, plan: PreMovePlan) {
        let entry = match plan {
            PreMovePlan::SteadyFoot {
                slot,
                entered_quiet,
                advance_stage,
                target_check_counted,
                plan_deps,
                body_frame_before_process,
                newly_steady: false,
                newly_steady_summary: None,
                recover_health: None,
                gattling: false,
                due_handler: SteadyHandler::None,
                watch_target_id: None,
                passive_scan: false,
            } => Entry::Clock(Clock {
                slot,
                entered_quiet,
                advance_stage,
                target_check_counted,
                plan_deps,
                body_frame_before_process,
            }),
            other => {
                let position = self.exceptions.len() as u8;
                self.exceptions.push((self.order.len() as u8, other));
                Entry::Exception(position)
            }
        };
        self.order.push(entry);
    }
}

/// Each job produces its own AI decisions and only the scans it
/// actually answered. Scan results are still consumed exactly once by
/// the authority responsible for mission and RNG commits.
pub(in crate::sim::world) struct WorkPage {
    page: Page,
    answers: Vec<ScanAnswer>,
}
impl WorkPage {
    pub(in crate::sim::world) fn count(len: usize) -> usize {
        len.div_ceil(WIDTH)
    }
    pub(in crate::sim::world) fn compute(
        chunk: usize,
        ids: &[u64],
        slots: &[Option<EntitySlot>],
        dummy: &SharedCellDummy,
        scan: impl Fn(usize) -> Option<ScanAnswer>,
        plan: impl Fn(u64, Option<EntitySlot>, AdmissionScan<'_>) -> PreMovePlan,
    ) -> Self {
        let first = chunk * WIDTH;
        let end = (first + WIDTH).min(ids.len());
        let mut page = Page::new(end - first);
        let mut answers = Vec::new();
        let mut detached = dummy.detach();
        for index in first..end {
            // The scan runs in its own detached scope. A stamp there
            // discards the scan, independently of the AI decision.
            let answer = scan(index);
            let (decision, stamped) = detached.scope_stamps(|| {
                plan(
                    ids[index],
                    slots[index],
                    AdmissionScan::Fresh(answer.as_ref()),
                )
            });
            page.push(if stamped {
                PreMovePlan::Deferred
            } else {
                decision
            });
            if let Some(answer) = answer {
                answers.push(answer);
            }
        }
        Self { page, answers }
    }
}
impl Batch {
    pub(in crate::sim::world) fn collect(work: Vec<WorkPage>) -> (Self, Vec<ScanAnswer>) {
        let mut answers = Vec::with_capacity(work.iter().map(|w| w.answers.len()).sum());
        let mut pages = Vec::with_capacity(work.len());
        for actor in work {
            pages.push(actor.page);
            answers.extend(actor.answers);
        }
        (Self(pages), answers)
    }

    /// The route scheduler can wake a handful of actors at the cutoff.
    /// Replace only those entries. Keep the exception stream ordered so a
    /// newly deferred actor still submits its approach in registration order.
    pub(in crate::sim::world) fn replace(&mut self, index: usize, plan: PreMovePlan) {
        let page = &mut self.0[index / WIDTH];
        let offset = index % WIDTH;
        match page.order[offset] {
            Entry::Exception(i) => page.exceptions[usize::from(i)].1 = plan,
            Entry::Clock(_) => {
                let at = page
                    .exceptions
                    .partition_point(|(pos, _)| usize::from(*pos) < offset);
                page.exceptions.insert(at, (offset as u8, plan));
                page.order[offset] = Entry::Exception(at as u8);
                for entry in &mut page.order[offset + 1..] {
                    if let Entry::Exception(i) = entry {
                        *i += 1;
                    }
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn plan(
        len: usize,
        dummy: &SharedCellDummy,
        compute: impl Fn(usize) -> PreMovePlan + Sync,
    ) -> Self {
        Self(crate::sim::parallel::map_indices_with_worker_init(
            len.div_ceil(WIDTH),
            || dummy.detach(),
            |detached, page| {
                let first = page * WIDTH;
                let end = (first + WIDTH).min(len);
                let mut out = Page::new(end - first);
                for index in first..end {
                    let (plan, stamped) = detached.scope_stamps(|| compute(index));
                    out.push(if stamped { PreMovePlan::Deferred } else { plan });
                }
                out
            },
        ))
    }

    /// Keep publication before the approach searches. An earlier deferred
    /// turn can then wake a newly steady object and invalidate its plan.
    pub(in crate::sim::world) fn publish(
        &self,
        ids: &[u64],
        entities: &mut EntityStore,
        non_entities: &mut Vec<usize>,
        deferred: &mut Vec<usize>,
    ) {
        for (page, chunk) in self.0.iter().enumerate() {
            for &(offset, ref plan) in &chunk.exceptions {
                let index = page * WIDTH + usize::from(offset);
                match *plan {
                    PreMovePlan::NonEntity => non_entities.push(index),
                    PreMovePlan::Deferred | PreMovePlan::DeferredFullAi => deferred.push(index),
                    PreMovePlan::SteadyFoot {
                        slot,
                        newly_steady: true,
                        newly_steady_summary,
                        ..
                    } => entities.publish_resting_marks_at_slot(
                        slot,
                        ids[index],
                        None,
                        true,
                        false,
                        false,
                        newly_steady_summary,
                    ),
                    PreMovePlan::SteadyFoot { .. } | PreMovePlan::SleepCounted { .. } => {}
                }
            }
        }
    }

    pub(in crate::sim::world) fn ordered(&self) -> impl Iterator<Item = Visit<'_>> {
        self.0.iter().flat_map(|page| {
            page.order.iter().map(|entry| match *entry {
                Entry::Clock(clock) => Visit::Clock(clock),
                Entry::Exception(i) => Visit::Full(&page.exceptions[usize::from(i)].1),
            })
        })
    }
}

impl Clock {
    /// A counter has no target, mission, scan or health work. Unexpected
    /// environmental changes or a lost mark send it to the full validator.
    #[inline]
    pub(in crate::sim::world) fn apply(
        self,
        entities: &mut EntityStore,
        bombs: &BombList,
        voices: &BTreeSet<u64>,
        sleep: &mut IdleSleep,
        frame: u32,
        changed: Phase1WorldInvalidation,
        id: u64,
    ) -> Option<MoveCandidate> {
        if changed.radiation_changed
            || changed.firestorm_active
            || changed.affects(self.plan_deps)
            || bombs.has_bomb(id)
            || (!voices.is_empty() && voices.contains(&id))
        {
            return None;
        }
        let slot = entities.resolve_slot(Some(self.slot), id)?;
        if !entities.is_steady_at(slot) {
            return None;
        }
        entities.count_visit_and_tick_stage_at_slot(
            slot,
            id,
            self.advance_stage.then_some(frame as i32),
        );
        sleep.steady += 1;
        sleep.steady_target_checks += u64::from(self.target_check_counted);
        Some(MoveCandidate {
            id,
            slot,
            entered_quiet: self.entered_quiet,
            body_frame_before_process: self.body_frame_before_process,
        })
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;

    #[test]
    fn mixed_clock_pages_preserve_flags_slots_and_exception_positions() {
        let mut store = EntityStore::new();
        store.insert(crate::sim::game_entity::GameEntity::test_default(
            1,
            "MTNK",
            "Americans",
            5,
            5,
        ));
        let slot = store.slot_of(1).unwrap();
        let plans: Vec<_> = (0..3 * WIDTH + 7)
            .map(|pos| {
                if pos == WIDTH - 1 || pos == 2 * WIDTH {
                    PreMovePlan::DeferredFullAi
                } else if (WIDTH..2 * WIDTH).contains(&pos) {
                    PreMovePlan::NonEntity
                } else {
                    PreMovePlan::SteadyFoot {
                        slot,
                        entered_quiet: pos % 2 == 0,
                        advance_stage: pos % 3 == 0,
                        target_check_counted: pos % 5 == 0,
                        plan_deps: (pos % 16) as u8,
                        body_frame_before_process: (pos % 2 == 1).then_some(pos as u32),
                        newly_steady: false,
                        newly_steady_summary: None,
                        recover_health: None,
                        gattling: false,
                        due_handler: SteadyHandler::None,
                        watch_target_id: None,
                        passive_scan: false,
                    }
                }
            })
            .collect();
        let batch = Batch(
            plans
                .chunks(WIDTH)
                .map(|chunk| {
                    let mut page = Page::new(chunk.len());
                    for &plan in chunk {
                        page.push(plan);
                    }
                    page
                })
                .collect(),
        );
        assert_eq!(
            batch.ordered().map(Visit::expand).collect::<Vec<_>>(),
            plans
        );
        let mut deferred = Vec::new();
        let mut other = Vec::new();
        batch.publish(&vec![1; plans.len()], &mut store, &mut other, &mut deferred);
        assert_eq!(deferred, [WIDTH - 1, 2 * WIDTH]);
        assert_eq!(other, (WIDTH..2 * WIDTH).collect::<Vec<_>>());
        let mut changed = batch;
        for i in [3 * WIDTH, 6, 1, WIDTH + 1, 6] {
            changed.replace(i, PreMovePlan::Deferred);
        }
        other.clear();
        deferred.clear();
        changed.publish(&vec![1; plans.len()], &mut store, &mut other, &mut deferred);
        assert_eq!(deferred, [1, 6, WIDTH - 1, WIDTH + 1, 2 * WIDTH, 3 * WIDTH]);
        assert!(!other.contains(&(WIDTH + 1)));
        for (i, visit) in changed.ordered().enumerate() {
            if [1, 6, WIDTH + 1, 3 * WIDTH].contains(&i) {
                assert_eq!(visit.expand(), PreMovePlan::Deferred);
            } else {
                assert_eq!(visit.expand(), plans[i]);
            }
        }
    }
}
