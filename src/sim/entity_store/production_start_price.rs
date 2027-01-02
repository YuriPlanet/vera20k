// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The production start price column: the retained Techno+300 quote
//! (`production_start_price`), kept in `Columns.production_start_price`
//! beside the records, not in `Seldom`.
//!
//! It is a dense value column. `0` is a real value (the
//! constructor/non-production sentinel), distinct from the reserved
//! `i32::MIN` free-clone marker, so `insert` installs `0` and a load
//! transfers the wire's value by move through `put`, exactly like
//! `berserk`. The column stores the raw `i32` verbatim: no clamping,
//! normalization or sentinel coercion anywhere. The only
//! `i32::MIN` -> `0` normalization stays at the
//! `factory_lifecycle` call site, before the writer.
//!
//! Reads never wake, allocate or touch the logs. An absent id reads
//! as `0`, the construction default.
//!
//! Both writers wake unconditionally through `prepare_actor_edit`,
//! like the old `get_mut` hand-outs: a write of the value already
//! stored still wakes, and there is no value-equality peek or
//! "already `MIN`" skip. Absent ids are no-ops with no wake.

use super::{EntitySlot, EntityStore};

impl EntityStore {
    /// `stable_id`'s production start price, `0` when the id is
    /// absent. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn production_start_price(&self, id: u64) -> i32 {
        match self.slot(id) {
            Some(index) => self.cols.production_start_price[index],
            None => 0,
        }
    }

    /// The production start price at a live `slot`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn production_start_price_at(&self, slot: EntitySlot) -> i32 {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.production_start_price[slot.index()]
    }

    /// Whether `stable_id` is a match free clone: its production
    /// start price is exactly the reserved `i32::MIN` marker. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn is_match_free_clone(&self, id: u64) -> bool {
        self.production_start_price(id) == i32::MIN
    }

    /// Whether the actor at a live `slot` is a match free clone.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn is_match_free_clone_at(&self, slot: EntitySlot) -> bool {
        self.production_start_price_at(slot) == i32::MIN
    }

    /// Replace `stable_id`'s production start price. Wakes
    /// unconditionally through `prepare_actor_edit`, even when the
    /// new value equals the stored one. Absent ids do nothing.
    pub fn set_production_start_price(&mut self, id: u64, price: i32) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.production_start_price[slot] = price;
    }

    /// Mark `stable_id` as a match free clone: exactly `i32::MIN`,
    /// through the same single-wake path as
    /// [`Self::set_production_start_price`]. Absent ids do nothing.
    pub fn record_match_free_clone(&mut self, id: u64) {
        self.set_production_start_price(id, i32::MIN);
    }
}
