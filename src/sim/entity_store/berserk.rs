// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The berserk column: the Psychedelic/chaos status and countdown of
//! `BerserkState`, kept in `Columns.berserk` beside the records, not in
//! `Attachments`.
//!
//! It is a dense value column. `CALM` (inactive, timer 0) is a real
//! value, and an inactive state with a nonzero timer is distinct from
//! `CALM`: a Phobos write of a nonpositive duration installs the timer
//! and leaves `active` untouched, and storage never gates on
//! `is_active()`. Reads never wake, allocate or touch the logs.
//!
//! `apply_psychedelic` goes through `prepare_actor_edit`
//! unconditionally, like the old `get_mut` hand-out, then lends the row
//! to the pure function — a write that leaves `CALM` still wakes.
//! `count_down_berserk` evaluates the `is_active` predicate on reads
//! first, before any hand-out, exactly as `get_mut_if` did today: an
//! inactive or absent actor wakes nothing.

use super::{EntitySlot, EntityStore};
use crate::sim::combat::BerserkState;

impl EntityStore {
    /// `stable_id`'s berserk state, `CALM` when the id is absent. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn berserk(&self, id: u64) -> BerserkState {
        let Some(index) = self.slot(id) else {
            return BerserkState::CALM;
        };
        self.cols.berserk[index]
    }

    /// The berserk state at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn berserk_at(&self, slot: EntitySlot) -> BerserkState {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.berserk[slot.index()]
    }

    /// Whether `stable_id` is berserk. `CALM` when absent. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn berserk_is_active(&self, id: u64) -> bool {
        self.berserk(id).is_active()
    }

    /// Whether the actor at a live `slot` is berserk. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn berserk_is_active_at(&self, slot: EntitySlot) -> bool {
        self.berserk_at(slot).is_active()
    }

    /// The berserk row at a live `slot`, for the wire.
    /// `GameEntityWireRef::from_parts` takes the column value by move.
    #[inline]
    pub(super) fn berserk_slot_at(&self, slot: EntitySlot) -> BerserkState {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.berserk[slot.index()]
    }

    /// Psychedelic commit. `prepare_actor_edit` unconditionally (absent
    /// id: no wake, returns `false`), then the pure `apply_psychedelic`
    /// on the row. Wakes even when the write leaves `CALM`.
    pub fn apply_psychedelic(&mut self, id: u64, duration: i32, activates: bool) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.berserk[slot].apply_psychedelic(duration, activates);
        true
    }

    /// One berserk countdown. The `is_active` predicate runs on reads
    /// first: an inactive or absent actor returns `false` and wakes
    /// nothing. An active actor is woken, then `count_down` runs on the
    /// row; returns `true` only on expiry, which resets the row to
    /// `CALM`.
    pub fn count_down_berserk(&mut self, id: u64) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        if !self.cols.berserk[slot].is_active() {
            return false;
        }
        self.prepare_actor_edit(id, slot);
        self.cols.berserk[slot].count_down()
    }

    /// Replace `id`'s berserk row with `state` (fixtures only; no
    /// production analogue). `false` when the id is absent. Does not
    /// wake or touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_berserk_for_test(&mut self, id: u64, state: BerserkState) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.berserk[slot] = state;
        true
    }
}
