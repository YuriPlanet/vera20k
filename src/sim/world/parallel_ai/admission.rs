// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! A worker owns a contiguous slice of the turn order. Keep the active
//! plans in that order, with their original offsets. A blocked mover
//! only needs its route registration and local counters.

use super::{EntitySlot, EntityStore, PreMovePlan, SharedCellDummy};
use crate::sim::movement::path_batch::{PathBatch, WaitingRequest};
use crate::sim::world::techno_ai::ScanAnswer;

const WIDTH: usize = 128;

#[derive(Default)]
pub(in crate::sim::world) struct Batch {
    pages: Vec<WorkPage>,
}

const _: () = assert!(WIDTH <= u8::MAX as usize + 1);

struct Waiting {
    offset: u8,
    slot: EntitySlot,
    request: WaitingRequest,
}

/// Each job produces its own AI decisions and only the scans it
/// actually answered. Scan results are still consumed exactly once by
/// the authority responsible for mission and RNG commits.
pub(in crate::sim::world) struct WorkPage {
    chunk: usize,
    plans: Vec<(u8, PreMovePlan)>,
    waiting: Vec<Waiting>,
    answers: Vec<ScanAnswer>,
}

impl WorkPage {
    fn new(chunk: usize) -> Self {
        Self {
            chunk,
            plans: Vec::with_capacity(WIDTH),
            waiting: Vec::new(),
            answers: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.plans.clear();
        self.waiting.clear();
        self.answers.clear();
    }

    pub(in crate::sim::world) fn count(len: usize) -> usize {
        len.div_ceil(WIDTH)
    }

    /// The route poll, target scan and mission share one resolved slot.
    /// A serial object pass only asks for the scan.
    pub(in crate::sim::world) fn compute_in_place(
        &mut self,
        len: usize,
        actor: impl Fn(usize) -> (u64, Option<EntitySlot>),
        wait: impl Fn(EntitySlot, u64) -> Option<WaitingRequest>,
        scan: impl Fn(EntitySlot) -> Option<ScanAnswer>,
        plan: Option<&(
            &SharedCellDummy,
            impl Fn(u64, EntitySlot, Option<&ScanAnswer>) -> PreMovePlan,
        )>,
    ) {
        self.clear();
        let first = self.chunk * WIDTH;
        let mut mission = plan.map(|(dummy, act)| (dummy.detach(), act));
        for index in first..(first + WIDTH).min(len) {
            let offset = (index - first) as u8;
            let (id, slot) = actor(index);
            let Some(slot) = slot else {
                if mission.is_some() {
                    self.plans.push((offset, PreMovePlan::NonEntity));
                }
                continue;
            };
            if let Some(request) = wait(slot, id) {
                self.waiting.push(Waiting {
                    offset,
                    slot,
                    request,
                });
                continue;
            }
            // Stamps during a scan and during the mission are independent.
            let answer = scan(slot);
            if let Some((detached, act)) = &mut mission {
                let (decision, stamped) = detached.scope_stamps(|| act(id, slot, answer.as_ref()));
                self.plans.push((
                    offset,
                    if stamped {
                        PreMovePlan::Deferred
                    } else {
                        decision
                    },
                ));
            }
            if let Some(answer) = answer {
                self.answers.push(answer);
            }
        }
    }
}

impl Batch {
    pub(in crate::sim::world) fn prepare_pages(&mut self, count: usize) -> &mut [WorkPage] {
        self.pages.truncate(count);
        self.pages
            .extend((self.pages.len()..count).map(WorkPage::new));
        &mut self.pages
    }

    pub(in crate::sim::world) fn drain_scan_answers_into(&mut self, out: &mut Vec<ScanAnswer>) {
        let total: usize = self.pages.iter().map(|work| work.answers.len()).sum();
        out.reserve(total);
        for work in &mut self.pages {
            out.extend(work.answers.drain(..));
        }
    }

    /// Keep a restarted mover in place, but discard its stale decision.
    pub(in crate::sim::world) fn defer(&mut self, index: usize) {
        let plans = &mut self.pages[index / WIDTH].plans;
        let at = plans
            .binary_search_by_key(&((index % WIDTH) as u8), |&(offset, _)| offset)
            .expect("a restarted actor participated in the route search");
        plans[at].1 = PreMovePlan::Deferred;
    }

    #[cfg(test)]
    pub(super) fn plan(
        len: usize,
        dummy: &SharedCellDummy,
        compute: impl Fn(usize) -> PreMovePlan + Sync,
    ) -> Self {
        let mut batch = Self::default();
        let pages = batch.prepare_pages(len.div_ceil(WIDTH));
        crate::sim::parallel::for_each_mut(pages, |work| {
            work.clear();
            let first = work.chunk * WIDTH;
            let end = (first + WIDTH).min(len);
            let mut detached = dummy.detach();
            for index in first..end {
                let (plan, stamped) = detached.scope_stamps(|| compute(index));
                work.plans.push((
                    (index - first) as u8,
                    if stamped { PreMovePlan::Deferred } else { plan },
                ));
            }
        });
        batch
    }

    /// The workers read a frozen queue. Re-enrol waiting actors in logic
    /// order, and run their local visit and animation clocks exactly once.
    pub(in crate::sim::world) fn continue_waits(
        &self,
        ids: &[u64],
        entities: &mut EntityStore,
        paths: &mut PathBatch,
        frame: u32,
        voice_interest: bool,
        mut voice: impl FnMut(u64),
    ) {
        let waiting: usize = self.pages.iter().map(|work| work.waiting.len()).sum();
        paths.reserve_pending(waiting);
        for work in &self.pages {
            for &Waiting {
                offset,
                slot,
                request,
            } in &work.waiting
            {
                let id = ids[work.chunk * WIDTH + usize::from(offset)];
                paths.register_at_slot(slot, id, request);
                if voice_interest {
                    voice(id);
                }
                entities.count_held_move_at(
                    slot,
                    frame,
                    matches!(request, WaitingRequest::Code2Ladder { .. }),
                );
            }
        }
    }

    pub(in crate::sim::world) fn visits(&self) -> impl Iterator<Item = (usize, &PreMovePlan)> {
        self.pages.iter().flat_map(|work| {
            let base = work.chunk * WIDTH;
            work.plans
                .iter()
                .map(move |(offset, plan)| (base + usize::from(*offset), plan))
        })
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
        for (index, plan) in self.visits() {
            match *plan {
                PreMovePlan::NonEntity => non_entities.push(index),
                PreMovePlan::Deferred | PreMovePlan::DeferredFullAi => deferred.push(index),
                PreMovePlan::SteadyFoot(visit) => {
                    if visit.newly_steady {
                        entities.publish_resting_marks_at_slot(
                            visit.slot,
                            ids[index],
                            crate::sim::entity_store::RestDecision::STEADY,
                        );
                    }
                }
                PreMovePlan::SleepCounted { .. } => {}
            }
        }
    }

    #[cfg(test)]
    pub(in crate::sim::world) fn ordered(&self) -> impl Iterator<Item = PreMovePlan> + '_ {
        self.visits().map(|(_, plan)| *plan)
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::super::{FootVisit, SteadyHandler};
    use super::*;

    #[test]
    fn mixed_pages_preserve_flags_slots_and_turn_positions() {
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
                    PreMovePlan::SteadyFoot(FootVisit {
                        slot,
                        entered_quiet: pos % 2 == 0,
                        advance_stage: pos % 3 == 0,
                        target_check_counted: pos % 5 == 0,
                        plan_deps: (pos % 16) as u8,
                        newly_steady: false,
                        recover_health: false,
                        gattling: false,
                        due_handler: SteadyHandler::None,
                        watch_target_slot: None,
                        passive_scan: None,
                        local_ticks: 0,
                    })
                }
            })
            .collect();
        let mut batch = Batch::default();
        let work_pages = batch.prepare_pages(plans.len().div_ceil(WIDTH));
        for (work, chunk) in work_pages.iter_mut().zip(plans.chunks(WIDTH)) {
            work.clear();
            work.plans.extend(
                chunk
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(i, plan)| (i as u8, plan)),
            );
        }
        assert_eq!(batch.ordered().collect::<Vec<_>>(), plans);
        let mut deferred = Vec::new();
        let mut other = Vec::new();
        batch.publish(&vec![1; plans.len()], &mut store, &mut other, &mut deferred);
        assert_eq!(deferred, [WIDTH - 1, 2 * WIDTH]);
        assert_eq!(other, (WIDTH..2 * WIDTH).collect::<Vec<_>>());
        let mut changed = batch;
        for i in [3 * WIDTH, 6, 1, WIDTH + 1, 6] {
            changed.defer(i);
        }
        other.clear();
        deferred.clear();
        changed.publish(&vec![1; plans.len()], &mut store, &mut other, &mut deferred);
        assert_eq!(deferred, [1, 6, WIDTH - 1, WIDTH + 1, 2 * WIDTH, 3 * WIDTH]);
        assert!(!other.contains(&(WIDTH + 1)));
        for (i, plan) in changed.ordered().enumerate() {
            if [1, 6, WIDTH + 1, 3 * WIDTH].contains(&i) {
                assert_eq!(plan, PreMovePlan::Deferred);
            } else {
                assert_eq!(plan, plans[i]);
            }
        }
        // Reusing `changed` for a smaller batch keeps page capacity and hides old pages.
        let prev_cap = changed.pages.capacity();
        let small = changed.prepare_pages(1);
        small[0].clear();
        small[0].plans.push((0, PreMovePlan::NonEntity));
        small[0].waiting.push(Waiting {
            offset: 1,
            slot,
            request: WaitingRequest::NoQueue,
        });
        small[0].plans.push((2, PreMovePlan::DeferredFullAi));
        changed.defer(2);
        assert!(changed.pages.capacity() >= prev_cap);
        assert_eq!(
            changed.ordered().collect::<Vec<_>>(),
            vec![PreMovePlan::NonEntity, PreMovePlan::Deferred]
        );
        assert!(changed.visits().map(|(i, _)| i).eq([0, 2]));
        changed.prepare_pages(0);
        assert!(changed.visits().next().is_none());
    }
}
