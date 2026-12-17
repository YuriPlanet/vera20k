// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Per-turn wakeups, resting marks, and the pass that last wrote a row.
//! A copied store keeps its sleep decisions but begins outside any pass.

use super::{EntitySlot, EntityStore};
use std::collections::BTreeSet;
use vera20k_sim_storage::sim::slots::Placement;

#[derive(Debug, Default)]
pub(super) struct Rest {
    cells: Vec<SleepCell>,
    pass: u16,
}

impl Clone for Rest {
    fn clone(&self) -> Self {
        Self {
            cells: self
                .cells
                .iter()
                .map(|&cell| SleepCell { written: 0, ..cell })
                .collect(),
            pass: 0,
        }
    }
}

impl Rest {
    pub(super) fn reserve(&mut self, additional: usize) {
        self.cells.reserve(additional);
    }

    pub(super) fn write(&mut self, edit: Placement) {
        edit.write(
            &mut self.cells,
            SleepCell {
                written: self.pass,
                ..SleepCell::default()
            },
        );
    }

    pub(super) fn move_row(&mut self, src: usize, dest: usize) {
        self.cells[dest] = self.cells[src];
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.cells.truncate(len);
    }

    fn begin_pass(&mut self) {
        self.pass = self.pass.wrapping_add(1);
        if self.pass == 0 {
            // Pass zero means unstamped. Clear old stamps before reusing one.
            for cell in &mut self.cells {
                cell.written = 0;
            }
            self.pass = 1;
        }
    }

    #[inline]
    pub(super) fn wake(&mut self, slot: usize) {
        self.cells[slot].wake(self.pass);
    }

    #[inline]
    pub(super) fn wake_without_stamp(&mut self, slot: usize) {
        let cell = &mut self.cells[slot];
        cell.wake(cell.written);
    }

    #[inline]
    pub(super) fn wake_preserving_steady(&mut self, slot: usize) {
        self.cells[slot].wake_quiet_only(self.pass);
    }

    #[inline]
    pub(super) fn invalidate_clock(&mut self, slot: usize) {
        self.cells[slot].wake_quiet_keep_written();
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct SleepCell {
    /// The first frame whose turn must run; 0 while awake.
    wake_at: u32,
    /// What the sleeper's owner looked like when it fell asleep, for the
    /// pass to compare (`world::idle_sleep`).
    note: u8,
    /// The frame after the last turn that left the object fit to sleep,
    /// while awake; 0 for none.
    fit_until: u32,
    /// What the object's last turn left it as ([`QUIET`], [`STEADY`]), with
    /// nothing handed it for writing since. Every mutable hand-out clears
    /// them, asleep or awake.
    marks: u8,
    /// The last pass ([`EntityStore::begin_pass`]) that wrote the slot's
    /// entity or this cell, except for pure counter/estimate/stage/wake writes
    /// ([`EntityStore::debit_estimated_health`],
    /// [`EntityStore::apply_estimated_health_recover_at_slot`],
    /// [`EntityStore::count_mission_ai_visit`],
    /// [`EntityStore::count_visit_and_tick_stage_at_slot`],
    /// [`EntityStore::tick_non_building_stage_if_due`],
    /// [`EntityStore::wake_for_counted_infantry_at_slot`]). Not part of the
    /// mark: waking keeps it.
    written: u16,
}

const _: () = assert!(std::mem::size_of::<SleepCell>() <= 12);

impl SleepCell {
    /// A general write invalidates every mark. Keep the previous
    /// fitness sample when the actor was already awake.
    #[inline]
    fn wake(&mut self, pass: u16) {
        self.wake_quiet_only(pass);
        self.marks = 0;
    }

    /// A change to animation or movement preserves the steady AI decision.
    #[inline]
    fn wake_quiet_only(&mut self, pass: u16) {
        self.written = pass;
        self.wake_quiet_keep_written();
    }

    /// A local clock can invalidate quiet without changing another
    /// actor's target or navigation checks.
    #[inline]
    fn wake_quiet_keep_written(&mut self) {
        self.marks &= !(QUIET | LOCOMOTOR_RESTS | WAIT_EMPTY | WAIT_BLOCKED | CLOCKS_AT_REST);
        if self.wake_at != 0 {
            self.wake_at = 0;
            self.note = 0;
            self.fit_until = 0;
        }
    }

    /// Record a pure post-movement turn's sleep decision and stamp `pass`:
    /// `None` leaves the object unfit to sleep; `Some((wake_at, note))` makes
    /// it fit, and puts it to sleep when the turn before already had.
    #[inline]
    fn record_turn(&mut self, pass: u16, frame: u32, sleep: Option<(u32, u8)>) {
        self.written = pass;
        match sleep {
            None => self.fit_until = 0,
            Some((wake_at, note)) => {
                debug_assert!(wake_at != 0, "wake frame 0 means awake");
                let rested = self.fit_until == frame;
                self.fit_until = frame.wrapping_add(1);
                if rested {
                    self.wake_at = wake_at;
                    self.note = note;
                }
            }
        }
    }
}

/// A [`SleepCell`] mark: the object is quiet (`world::quiet_units`), its
/// last turn having left every state its quiet turn skips off.
const QUIET: u8 = 1;
/// A [`SleepCell`] mark: the object is steady (`world::steady_ai`), its last
/// turn having left every step of its AI visit off but its counter, its
/// timers and its stage clock.
const STEADY: u8 = 2;
/// A [`SleepCell`] mark: the ground locomotor's next Process only samples slope.
const LOCOMOTOR_RESTS: u8 = 4;
/// A [`SleepCell`] mark: a steady Unit holds a condition (type flag, active
/// NavCom/target, or non-full health) that prevents going quiet until a
/// mutable write clears the marks, so `mark_resting_after_pass` skips loading
/// its cold `GameEntity`.
const QUIET_IMPOSSIBLE: u8 = 8;
/// A [`SleepCell`] mark: a Unit or Infantryman holds an entity-local or type
/// condition that prevents going steady until a mutable write clears the marks,
/// so `mark_resting_after_pass` and Phase 1 `parallel_ai` skip loading its
/// cold `GameEntity` and re-evaluating `steady_candidate`.
const STEADY_IMPOSSIBLE: u8 = 16;
/// Until a write, a healthy stationary mover can keep waiting behind
/// the same blockage or for its first step. Neither mark survives a load.
const WAIT_EMPTY: u8 = 32;
const WAIT_BLOCKED: u8 = 64;
/// Neither the stage clock nor estimated health changes with time.
const CLOCKS_AT_REST: u8 = 128;

/// A negative decision can be retained only if its writer wakes the actor.
/// Timers and outside dependencies must be reconsidered on the next pass.
#[derive(Clone, Copy, Default)]
pub(crate) enum RestState<T> {
    #[default]
    Pending,
    Blocked,
    Ready(T),
}

#[derive(Clone, Copy, Default)]
pub(crate) struct RestDecision {
    /// A quiet result also records whether the locomotor rests.
    pub(crate) quiet: RestState<bool>,
    pub(crate) steady: RestState<()>,
}

impl RestDecision {
    pub(crate) const STEADY: Self = Self {
        quiet: RestState::Pending,
        steady: RestState::Ready(()),
    };

    #[inline]
    fn bits(self) -> u8 {
        let quiet = match self.quiet {
            RestState::Pending => 0,
            RestState::Blocked => QUIET_IMPOSSIBLE,
            RestState::Ready(true) => QUIET | LOCOMOTOR_RESTS,
            RestState::Ready(false) => QUIET,
        };
        let steady = match self.steady {
            RestState::Pending => 0,
            RestState::Blocked => STEADY_IMPOSSIBLE,
            RestState::Ready(()) => STEADY,
        };
        quiet | steady
    }
}

impl EntityStore {
    /// Mark `stable_id` asleep until frame `wake_at` (above 0): the pass may
    /// count visits before that frame without running the turn. Any mutable hand-out wakes
    /// it first.
    #[cfg(test)]
    pub(crate) fn sleep_until(&mut self, stable_id: u64, wake_at: u32, note: u8) {
        debug_assert!(wake_at != 0, "wake frame 0 means awake");
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.wake_at = wake_at;
            cell.note = note;
        }
    }

    /// A checked turn represents an already resting actor. Try to
    /// return it to sleep if it is still fit at the end of this frame.
    pub(crate) fn resume_sleep_check(&mut self, stable_id: u64, frame: u32) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.fit_until = frame;
        }
    }

    /// The frame `stable_id` sleeps until and its note, if it is asleep.
    #[inline]
    pub fn sleeps_until(&self, stable_id: u64) -> Option<(u32, u8)> {
        self.slot_of(stable_id)
            .and_then(|slot| self.sleeps_until_at(slot))
    }

    /// Direct-slot check for sleep state without hashing `stable_id`.
    #[inline]
    pub(crate) fn sleeps_until_at(&self, slot: EntitySlot) -> Option<(u32, u8)> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        let cell = self.cols.rest.cells[slot.index()];
        (cell.wake_at != 0).then_some((cell.wake_at, cell.note))
    }

    /// Wake a counted infantryman for movement and firing without
    /// invalidating other actors' target checks.
    #[inline]
    pub(crate) fn wake_for_counted_infantry_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        frame: u32,
    ) -> Option<EntitySlot> {
        let actual = self.resolve_slot(Some(slot), stable_id)?;
        let idx = actual.index();
        self.cols.rest.wake_without_stamp(idx);
        self.cols.rest.cells[idx].fit_until = frame;
        Some(actual)
    }

    /// Record the same decision for a planned turn and a live one.
    #[inline]
    pub(crate) fn record_sleep_after_turn_at_slot(
        &mut self,
        slot: EntitySlot,
        stable_id: u64,
        frame: u32,
        sleep: Option<(u32, u8)>,
    ) {
        if let Some(slot) = self.resolve_slot(Some(slot), stable_id) {
            self.cols.rest.cells[slot.index()].record_turn(self.cols.rest.pass, frame, sleep);
        }
    }

    pub(crate) fn wake(&mut self, stable_id: u64) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        self.cols.rest.wake(slot);
    }

    /// Wake every object: for a change that sleeping objects read without
    /// being written, such as a change in terrain height.
    pub(crate) fn wake_all(&mut self) {
        let rest = &mut self.cols.rest;
        for cell in &mut rest.cells {
            cell.wake(rest.pass);
        }
    }

    /// Sleeping and steady actors depend on the hidden count at their
    /// centre. The occupancy list can omit an actor in transit or place a
    /// building in several cells, so use the same coordinates as the
    /// behind indicator. A change must also wake an actor newly in view.
    pub(crate) fn wake_hidden_cells(&mut self, cells: &BTreeSet<(u16, u16)>) {
        let (Some(&(first, _)), Some(&(last, _))) = (cells.first(), cells.last()) else {
            return;
        };
        for slot in 0..self.cols.rest.cells.len() {
            let sleep = self.cols.rest.cells[slot];
            if sleep.marks == 0 && sleep.wake_at == 0 && sleep.fit_until == 0 {
                continue;
            }
            let Some(entity) = self.cols.entities[slot].as_ref() else {
                continue;
            };
            let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
            let x = x / 256;
            if (i32::from(first)..=i32::from(last)).contains(&x)
                && let Ok(y) = u16::try_from(y / 256)
                && cells.contains(&(x as u16, y))
            {
                self.cols.rest.wake(slot);
            }
        }
    }

    /// Whether `stable_id` is quiet: its last turn left it so, and nothing
    /// has been handed it for writing since (`world::quiet_units`).
    #[inline]
    pub(crate) fn is_quiet(&self, stable_id: u64) -> bool {
        self.slot_of(stable_id)
            .is_some_and(|slot| self.is_quiet_at(slot))
    }

    /// Mark `stable_id` quiet until its next mutable hand-out.
    #[cfg(test)]
    pub(crate) fn set_quiet(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.marks |= QUIET;
        }
    }

    /// A plan retained across actor visits must revalidate its original slot.
    #[inline]
    pub(crate) fn publish_resting_marks_at_slot(
        &mut self,
        slot: EntitySlot,
        id: u64,
        decision: RestDecision,
    ) {
        if let Some(slot) = self.resolve_slot(Some(slot), id) {
            self.cols.rest.cells[slot.index()].marks |= decision.bits();
        }
    }

    /// The parallel read and its publication hold one exclusive store borrow.
    /// Slots cannot move between them. Carry only the row number and new flags.
    pub(crate) fn refresh_resting_marks(
        &mut self,
        allow_steady: bool,
        decide: impl Fn(&Self, EntitySlot, bool, bool) -> Option<RestDecision> + Sync,
    ) {
        use crate::map::entities::EntityCategory::{Infantry, Unit};
        let changes = crate::sim::parallel::filter_map_indices(self.slot_count(), |index| {
            let category = self.cols.classes.tags()[index]?;
            let flags = self.cols.rest.cells[index].marks;
            let quiet = category == Unit && flags & (QUIET | QUIET_IMPOSSIBLE) == 0;
            let steady = allow_steady
                && matches!(category, Infantry | Unit)
                && flags & (STEADY | STEADY_IMPOSSIBLE) == 0;
            if !quiet && !steady {
                return None;
            }
            let slot = self.cols.slots.at(index)?;
            let bits = decide(self, slot, quiet, steady)?.bits();
            (bits != 0).then_some((slot.index() as u32, bits))
        });
        for (index, bits) in changes {
            self.cols.rest.cells[index as usize].marks |= bits;
        }
    }

    /// Direct-slot check for `STEADY_IMPOSSIBLE` without hashing `stable_id`.
    #[inline]
    pub(crate) fn is_steady_impossible_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.rest.cells[slot.index()].marks & STEADY_IMPOSSIBLE != 0
    }

    /// Whether `stable_id`'s ground Process may take the resting fast path.
    #[inline]
    pub(crate) fn is_locomotor_resting(&self, stable_id: u64) -> bool {
        self.slot_of(stable_id)
            .is_some_and(|slot| self.is_locomotor_resting_at(slot))
    }

    /// Direct-slot check for `LOCOMOTOR_RESTS` without hashing `stable_id`.
    #[inline]
    pub(crate) fn is_locomotor_resting_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.rest.cells[slot.index()].marks & LOCOMOTOR_RESTS != 0
    }

    /// Direct-slot check for `QUIET` without hashing `stable_id`.
    #[inline]
    pub(crate) fn is_quiet_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.rest.cells[slot.index()].marks & QUIET != 0
    }

    /// Whether `stable_id` is steady: its last turn left it so, and nothing
    /// has been handed it for writing since (`world::steady_ai`).
    #[inline]
    pub(crate) fn is_steady(&self, stable_id: u64) -> bool {
        self.slot_of(stable_id)
            .is_some_and(|slot| self.is_steady_at(slot))
    }

    /// Direct-slot check for `STEADY` without hashing `stable_id`.
    #[inline]
    pub(crate) fn is_steady_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.rest.cells[slot.index()].marks & STEADY != 0
    }

    /// Mark `stable_id` steady until its next mutable hand-out.
    #[cfg(test)]
    pub(crate) fn set_steady(&mut self, stable_id: u64) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.marks |= STEADY;
        }
    }

    /// Mark `stable_id` quiet for a test, optionally with the locomotor-rests
    /// proof that a full quiet turn records.
    #[cfg(test)]
    pub(crate) fn set_quiet_for_test(&mut self, stable_id: u64, locomotor_rests: bool) {
        if let Some(cell) = self.cell_mut(stable_id) {
            cell.marks |= QUIET;
            if locomotor_rests {
                cell.marks |= LOCOMOTOR_RESTS;
            }
        }
    }

    /// How many objects are asleep.
    pub(crate) fn sleeping_count(&self) -> usize {
        self.cols
            .rest
            .cells
            .iter()
            .filter(|cell| cell.wake_at != 0)
            .count()
    }

    #[cfg(test)]
    pub(super) fn fit_until_for_test(&self, id: u64) -> u32 {
        self.cols.rest.cells[self.slot(id).unwrap()].fit_until
    }

    #[cfg(test)]
    pub(super) fn sleep_marks_for_test(&self, id: u64) -> Option<[u32; 4]> {
        let c = self.cols.rest.cells[self.slot(id)?];
        Some([c.wake_at, c.note.into(), c.fit_until, c.marks.into()])
    }

    /// A sleep write counts for the current pass.
    #[inline]
    fn cell_mut(&mut self, stable_id: u64) -> Option<&mut SleepCell> {
        let slot = self.slot(stable_id)?;
        let cell = &mut self.cols.rest.cells[slot];
        cell.written = self.cols.rest.pass;
        Some(cell)
    }

    #[inline]
    pub(crate) fn held_move_at(&self, slot: EntitySlot, blocked: bool) -> bool {
        debug_assert!(self.slot_matches(slot));
        let flag = if blocked { WAIT_BLOCKED } else { WAIT_EMPTY };
        self.cols.rest.cells[slot.index()].marks & flag != 0
    }

    /// The route stays with the scheduler. Only the local visit clocks
    /// advance, so no movement or target stamps need to change.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub(crate) fn count_held_move(&mut self, slot: EntitySlot, id: u64, frame: u32, blocked: bool) {
        let Some(slot) = self.resolve_slot(Some(slot), id) else {
            return;
        };
        self.count_held_move_at(slot, frame, blocked);
    }

    /// Count a held mover at a slot already validated in this pass. Callers
    /// must keep the store layout unchanged (no insert, remove or compaction)
    /// between resolving `slot` and this call; `continue_waits` meets that
    /// because committing the path turn leaves the layout alone.
    #[inline]
    pub(crate) fn count_held_move_at(&mut self, slot: EntitySlot, frame: u32, blocked: bool) {
        debug_assert!(self.slot_matches(slot));
        let idx = slot.index();
        let hot = &mut self.cols.hot;
        let sleep = &mut self.cols.rest.cells[idx];
        hot.mission_mut(idx).count_ai_visit();
        if sleep.marks & CLOCKS_AT_REST == 0 {
            let hp = hot.health(idx).current();
            let estimate = hot.estimated_health(idx);
            let stage = hot.stage(idx);
            if stage.rests() && estimate.get() == hp {
                sleep.marks |= CLOCKS_AT_REST;
            } else {
                if stage.advances(frame as i32) {
                    sleep.wake_quiet_keep_written();
                    hot.stage_mut(idx).advance(frame as i32);
                }
                if estimate.recovers(hp, frame) {
                    sleep.wake_quiet_keep_written();
                    hot.estimated_health_mut(idx).recover(hp, frame);
                }
            }
        }
        debug_assert!(
            sleep.marks & CLOCKS_AT_REST == 0
                || (hot.stage(idx).rests()
                    && hot.estimated_health(idx).get() == hot.health(idx).current())
        );
        sleep.marks |= if blocked { WAIT_BLOCKED } else { WAIT_EMPTY };
    }

    /// Begin a pass for [`Self::written_this_pass_at`]: from here every mutable
    /// hand-out and sleep-cell write stamps its slot.
    pub(crate) fn begin_pass(&mut self) {
        self.cols.rest.begin_pass();
    }

    #[cfg(test)]
    pub(crate) fn written_this_pass(&self, stable_id: u64) -> bool {
        self.slot(stable_id).is_some_and(|slot| self.stamped(slot))
    }

    /// Revalidate a group decision made at the start of the current
    /// object pass. Missing, replaced and newly written members all
    /// require the caller to use live orders.
    #[inline]
    pub fn unchanged_in_pass(&self, id: u64) -> bool {
        self.current_pass() != 0 && self.slot(id).is_some_and(|slot| !self.stamped(slot))
    }

    /// Current pass number from [`Self::begin_pass`] (`0` before the first pass).
    #[inline]
    pub fn current_pass(&self) -> u16 {
        self.cols.rest.pass
    }

    /// A mutation since the last pass invalidates plans that read this slot.
    /// Pure changes to stage, estimated health or visit counts leave the
    /// stamp alone because no other actor depends on them.
    #[inline]
    pub(crate) fn written_this_pass_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.stamped(slot.index())
    }

    /// Whether `slot` was written since [`Self::begin_pass`].
    #[inline]
    fn stamped(&self, slot: usize) -> bool {
        self.cols.rest.pass != 0 && self.cols.rest.cells[slot].written == self.cols.rest.pass
    }
}
