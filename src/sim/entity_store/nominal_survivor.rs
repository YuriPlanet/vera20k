// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The nominal-survivor column: the building-crew survivor identity
//! (Infantry+6D9) of a Foot, kept in `Columns.nominal_survivor` beside
//! the records, not in `Seldom`.
//!
//! It is a dense value column: `false` is a real, always-present value,
//! so `insert` installs it and a load transfers the wire's value by move
//! through `put`, exactly like `berserk`. The flag is set-only in
//! production — placement, ownership transfer and removal never clear
//! it — and both building-crew producers only ever set `true`.
//!
//! Reads never wake, allocate or touch the logs. The writer goes through
//! `prepare_actor_edit` unconditionally, like the old ungated `get_mut`
//! hand-outs: marking an already-`true` row still wakes, and an absent
//! id is a no-op with no wake.

use super::{EntityCategory, EntitySlot, EntityStore};

impl EntityStore {
    /// Whether `stable_id` is a nominal survivor. `false` when the id is
    /// absent. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn nominal_survivor(&self, id: u64) -> bool {
        let Some(index) = self.slot(id) else {
            return false;
        };
        self.cols.nominal_survivor[index]
    }

    /// Whether the entity at a live `slot` is a nominal survivor. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn nominal_survivor_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.nominal_survivor[slot.index()]
    }

    /// Mark `stable_id` as a nominal survivor. `prepare_actor_edit`
    /// unconditionally (absent id: no wake, returns `false`), then the
    /// row is set to `true`. Wakes even when the row is already `true`,
    /// as the old ungated `get_mut` hand-out did.
    pub fn mark_nominal_survivor(&mut self, id: u64) -> bool {
        let Some(slot) = self.slot_of(id) else {
            return false;
        };
        debug_assert_eq!(self.category_at(slot), EntityCategory::Infantry);
        self.prepare_actor_edit(id, slot.index());
        self.cols.nominal_survivor[slot.index()] = true;
        true
    }

    /// Replace `id`'s nominal-survivor row (fixtures only; no production
    /// analogue clears the flag). `false` when the id is absent. Does
    /// not wake or touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nominal_survivor_for_test(&mut self, id: u64, nominal_survivor: bool) -> bool {
        let Some(index) = self.slot(id) else {
            return false;
        };
        self.cols.nominal_survivor[index] = nominal_survivor;
        true
    }
}
