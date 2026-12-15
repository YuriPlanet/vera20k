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
use crate::sim::entity_store::{CLOCK_BUCKET_SHIFT, CLOCK_BUCKET_SIZE, ParallelClockEntry};
use crate::sim::world::techno_ai::{AdmissionScan, ScanAnswer};

const WIDTH: usize = 128;

#[derive(Default)]
pub(in crate::sim::world) struct Batch {
    pages: Vec<WorkPage>,
    active_pages: usize,
    restart: Vec<usize>,
}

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
                watch_target_slot: None,
                passive_scan: None,
                local_ticks: 0,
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

    fn clear(&mut self) {
        self.order.clear();
        self.exceptions.clear();
    }

    #[inline]
    fn push(&mut self, plan: PreMovePlan) {
        let offset = self.order.len() as u8;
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
                watch_target_slot: None,
                passive_scan: None,
                local_ticks: 0,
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
                self.exceptions.push((offset, other));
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
    chunk: usize,
    page: Page,
    answers: Vec<ScanAnswer>,
}

impl WorkPage {
    fn new(chunk: usize) -> Self {
        Self {
            chunk,
            page: Page::new(WIDTH),
            answers: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.page.clear();
        self.answers.clear();
    }

    pub(in crate::sim::world) fn count(len: usize) -> usize {
        len.div_ceil(WIDTH)
    }

    pub(in crate::sim::world) fn compute_in_place(
        &mut self,
        ids: &[u64],
        slots: &[Option<EntitySlot>],
        dummy: &SharedCellDummy,
        scan: impl Fn(usize) -> Option<ScanAnswer>,
        plan: impl Fn(u64, Option<EntitySlot>, AdmissionScan<'_>) -> PreMovePlan,
    ) {
        self.clear();
        let first = self.chunk * WIDTH;
        let end = (first + WIDTH).min(ids.len());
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
            self.page.push(if stamped {
                PreMovePlan::Deferred
            } else {
                decision
            });
            if let Some(answer) = answer {
                self.answers.push(answer);
            }
        }
    }

    pub(in crate::sim::world) fn compute_scans_only(
        &mut self,
        len: usize,
        scan: impl Fn(usize) -> Option<ScanAnswer>,
    ) {
        self.clear();
        let first = self.chunk * WIDTH;
        let end = (first + WIDTH).min(len);
        for index in first..end {
            if let Some(answer) = scan(index) {
                self.answers.push(answer);
            }
        }
    }
}

impl Batch {
    pub(in crate::sim::world) fn clear(&mut self) {
        for work in &mut self.pages[..self.active_pages] {
            work.clear();
        }
        self.active_pages = 0;
        self.restart.clear();
    }

    pub(in crate::sim::world) fn prepare_pages(&mut self, count: usize) -> &mut [WorkPage] {
        if self.pages.len() < count {
            let old_len = self.pages.len();
            self.pages.reserve(count - old_len);
            for chunk in old_len..count {
                self.pages.push(WorkPage::new(chunk));
            }
        }
        self.active_pages = count;
        &mut self.pages[..count]
    }

    pub(in crate::sim::world) fn drain_scan_answers_into(&mut self, out: &mut Vec<ScanAnswer>) {
        let total: usize = self.pages[..self.active_pages]
            .iter()
            .map(|work| work.answers.len())
            .sum();
        out.reserve(total);
        for work in &mut self.pages[..self.active_pages] {
            out.extend(work.answers.drain(..));
        }
    }

    pub(in crate::sim::world) fn take_restart(&mut self) -> Vec<usize> {
        let mut restart = std::mem::take(&mut self.restart);
        restart.clear();
        restart
    }

    pub(in crate::sim::world) fn restore_restart(&mut self, mut restart: Vec<usize>) {
        restart.clear();
        self.restart = restart;
    }

    /// The route scheduler can wake a handful of actors at the cutoff.
    /// Replace only those entries. Keep the exception stream ordered so a
    /// newly deferred actor still submits its approach in registration order.
    pub(in crate::sim::world) fn replace(&mut self, index: usize, plan: PreMovePlan) {
        let page = &mut self.pages[..self.active_pages][index / WIDTH].page;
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
        let mut batch = Self::default();
        let pages = batch.prepare_pages(len.div_ceil(WIDTH));
        crate::sim::parallel::for_each_mut(pages, |work| {
            work.clear();
            let first = work.chunk * WIDTH;
            let end = (first + WIDTH).min(len);
            let mut detached = dummy.detach();
            for index in first..end {
                let (plan, stamped) = detached.scope_stamps(|| compute(index));
                work.page
                    .push(if stamped { PreMovePlan::Deferred } else { plan });
            }
        });
        batch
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
        for (page, work) in self.pages[..self.active_pages].iter().enumerate() {
            for &(offset, ref plan) in &work.page.exceptions {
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

    #[cfg(test)]
    pub(in crate::sim::world) fn ordered(&self) -> impl Iterator<Item = PreMovePlan> + '_ {
        self.pages[..self.active_pages].iter().flat_map(|work| {
            work.page.order.iter().map(|entry| match *entry {
                Entry::Clock(clock) => Visit::Clock(clock).expand(),
                Entry::Exception(i) => work.page.exceptions[usize::from(i)].1,
            })
        })
    }

    /// Partition all counter-only `Entry::Clock` entries into fixed-width slot
    /// buckets for parallel column updates and record their `MoveCandidate`s in
    /// ascending `initial_logic` order. Clocks carrying a bomb, pending voice, or
    /// out-of-range slot are routed to `serial_fallbacks` instead.
    pub(in crate::sim::world) fn collect_parallel_clocks(
        &self,
        ids: &[u64],
        slot_len: usize,
        bombs: &BombList,
        voices: &BTreeSet<u64>,
        buckets: &mut Vec<Vec<ParallelClockEntry>>,
        clock_candidates: &mut Vec<(u32, MoveCandidate)>,
        serial_fallbacks: &mut Vec<usize>,
    ) {
        let num_buckets = slot_len.div_ceil(CLOCK_BUCKET_SIZE);
        if buckets.len() < num_buckets {
            buckets.resize_with(num_buckets, Vec::new);
        }
        for bucket in buckets.iter_mut() {
            bucket.clear();
        }
        let has_bombs = !bombs.records().is_empty();
        let has_voices = !voices.is_empty();
        for (page_idx, work) in self.pages[..self.active_pages].iter().enumerate() {
            let base = page_idx * WIDTH;
            for (offset, entry) in work.page.order.iter().enumerate() {
                let Entry::Clock(clock) = *entry else {
                    continue;
                };
                let idx = base + offset;
                let id = ids[idx];
                let slot_idx = clock.slot.index();
                if slot_idx >= slot_len
                    || (has_bombs && bombs.has_bomb(id))
                    || (has_voices && voices.contains(&id))
                {
                    serial_fallbacks.push(idx);
                    continue;
                }
                let mut flags = 0u8;
                if clock.advance_stage {
                    flags |= ParallelClockEntry::FLAG_ADVANCE_STAGE;
                }
                if clock.target_check_counted {
                    flags |= ParallelClockEntry::FLAG_TARGET_CHECK_COUNTED;
                }
                buckets[slot_idx >> CLOCK_BUCKET_SHIFT].push(ParallelClockEntry {
                    slot: clock.slot,
                    logic_idx: idx as u32,
                    flags,
                });
                clock_candidates.push((
                    idx as u32,
                    MoveCandidate {
                        id,
                        slot: clock.slot,
                        entered_quiet: clock.entered_quiet,
                        body_frame_before_process: clock.body_frame_before_process,
                    },
                ));
            }
        }
    }

    /// Route every `Entry::Clock` into `serial_fallbacks` (used when an active
    /// Ares firestorm requires per-entity environmental validation in order).
    pub(in crate::sim::world) fn collect_all_clocks_as_fallbacks(
        &self,
        serial_fallbacks: &mut Vec<usize>,
    ) {
        for (page_idx, work) in self.pages[..self.active_pages].iter().enumerate() {
            let base = page_idx * WIDTH;
            for (offset, entry) in work.page.order.iter().enumerate() {
                if matches!(*entry, Entry::Clock(_)) {
                    serial_fallbacks.push(base + offset);
                }
            }
        }
    }

    #[inline]
    pub(in crate::sim::world) fn clock_at(&self, index: usize) -> Option<Clock> {
        let work = self.pages[..self.active_pages].get(index / WIDTH)?;
        match *work.page.order.get(index % WIDTH)? {
            Entry::Clock(clock) => Some(clock),
            Entry::Exception(_) => None,
        }
    }

    /// Iterate only non-`NonEntity` exceptions merged with any sorted
    /// `extra_clocks` (fallback/rejected clock indices) in ascending
    /// `initial_logic` index order.
    pub(in crate::sim::world) fn serial_visits<'a>(
        &'a self,
        extra_clocks: &'a [usize],
    ) -> SerialVisits<'a> {
        SerialVisits {
            batch: self,
            page_idx: 0,
            exc_idx: 0,
            extra_clocks,
            extra_pos: 0,
        }
    }
}

pub(in crate::sim::world) struct SerialVisits<'a> {
    batch: &'a Batch,
    page_idx: usize,
    exc_idx: usize,
    extra_clocks: &'a [usize],
    extra_pos: usize,
}

impl<'a> SerialVisits<'a> {
    #[inline]
    fn peek_exception(&mut self) -> Option<(usize, &'a PreMovePlan)> {
        while let Some(work) = self.batch.pages[..self.batch.active_pages].get(self.page_idx) {
            while let Some(&(offset, ref plan)) = work.page.exceptions.get(self.exc_idx) {
                if matches!(plan, PreMovePlan::NonEntity) {
                    self.exc_idx += 1;
                    continue;
                }
                return Some((self.page_idx * WIDTH + usize::from(offset), plan));
            }
            self.page_idx += 1;
            self.exc_idx = 0;
        }
        None
    }
}

impl<'a> Iterator for SerialVisits<'a> {
    type Item = (usize, Visit<'a>);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let next_exc = self.peek_exception();
        let next_extra = self.extra_clocks.get(self.extra_pos).copied();
        match (next_exc, next_extra) {
            (Some((exc_i, _plan)), Some(clk_i)) if clk_i < exc_i => {
                self.extra_pos += 1;
                let clock = self
                    .batch
                    .clock_at(clk_i)
                    .expect("serial fallback index must refer to a Clock entry");
                Some((clk_i, Visit::Clock(clock)))
            }
            (Some((exc_i, plan)), _) => {
                self.exc_idx += 1;
                Some((exc_i, Visit::Full(plan)))
            }
            (None, Some(clk_i)) => {
                self.extra_pos += 1;
                let clock = self
                    .batch
                    .clock_at(clk_i)
                    .expect("serial fallback index must refer to a Clock entry");
                Some((clk_i, Visit::Clock(clock)))
            }
            (None, None) => None,
        }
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
                        watch_target_slot: None,
                        passive_scan: None,
                        local_ticks: 0,
                    }
                }
            })
            .collect();
        let mut batch = Batch::default();
        let work_pages = batch.prepare_pages(plans.len().div_ceil(WIDTH));
        for (work, chunk) in work_pages.iter_mut().zip(plans.chunks(WIDTH)) {
            work.clear();
            for &plan in chunk {
                work.page.push(plan);
            }
        }
        assert_eq!(batch.ordered().collect::<Vec<_>>(), plans);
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
        small[0].page.push(PreMovePlan::NonEntity);
        small[0].page.push(PreMovePlan::Deferred);
        assert!(changed.pages.capacity() >= prev_cap);
        assert_eq!(
            changed.ordered().collect::<Vec<_>>(),
            vec![PreMovePlan::NonEntity, PreMovePlan::Deferred]
        );
        assert!(changed.clock_at(WIDTH).is_none());
    }
}
