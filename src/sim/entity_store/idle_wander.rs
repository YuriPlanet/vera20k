// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The idle-wander column: a visceroid's `IdleWander`, kept in
//! `Columns.idle_wander` beside the records, not in `Seldom`. It is a
//! dense `Copy` value column: `-1` (none) is a real, always-present
//! value, so `insert` installs `IdleWander::default()` and a load
//! transfers the wire's value by move through `put`.
//!
//! Reads never wake, allocate or touch the logs.
//! `set_idle_wander` wakes unconditionally through
//! `prepare_actor_edit`, like the old `get_mut` hand-out: writing the
//! value already stored, including `-1` over `-1`, still wakes.
//! Absent ids are a no-op with no wake.

use super::{EntitySlot, EntityStore};
use crate::sim::visceroid_state::IdleWander;

impl EntityStore {
    /// `stable_id`'s idle-wander direction, by value. The default
    /// (`-1`, none) when the id is absent. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn idle_wander(&self, id: u64) -> IdleWander {
        let Some(index) = self.slot(id) else {
            return IdleWander::default();
        };
        self.cols.idle_wander[index]
    }

    /// The idle-wander state at a live `slot`, by value. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn idle_wander_at(&self, slot: EntitySlot) -> IdleWander {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.idle_wander[slot.index()]
    }

    /// Replace `stable_id`'s idle-wander direction. Wakes
    /// unconditionally through `prepare_actor_edit`, even when the
    /// value is already stored. Absent ids do nothing.
    pub fn set_idle_wander(&mut self, id: u64, direction: i32) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.idle_wander[slot].turn_to(direction);
    }
}
