// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The emp column: a techno's EMP counter, held sparkle animation and
//! saved mission, kept out of `GameEntity` so an ordinary actor carries
//! no storage for it. The column is private to `Columns`; only the
//! closed API here lends it out.
//!
//! Reads never wake, allocate or touch the logs. Writers go through
//! `prepare_actor_edit` with the wake discipline of the hand-out they
//! replace: `set_emp_remaining` and `retire_emp_sparkle` peek first, so a
//! guard-false call neither allocates nor wakes; `save_emp_last_mission`,
//! `emp_anim_pointer_expired` and the `hot_slot_mut_with_emp` tri-borrow
//! wake unconditionally, before their internal guards, exactly as the
//! `get_mut` / `hot_slot_mut` hand-outs they replace did.

use super::{EntitySlot, EntityStore, HotMut};
use crate::sim::game_entity::emp_state::EmpState;
use crate::sim::game_entity_state::GameEntity;
use crate::util::sparse::Sparse;

impl EntityStore {
    /// `stable_id`'s emp state, the shared default when it is absent or
    /// unwritten. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn emp(&self, id: u64) -> EmpState {
        match self.slot(id) {
            Some(index) => (*self.cols.emp[index]).clone(),
            None => EmpState::default(),
        }
    }

    /// The emp state at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn emp_at(&self, slot: EntitySlot) -> &EmpState {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &*self.cols.emp[slot.index()]
    }

    /// The `Sparse` emp row at a live `slot`, for the wire and the hash.
    /// Crate-internal: `GameEntityWireRef::from_parts` takes the column
    /// value, not a dereferenced `EmpState`.
    #[inline]
    pub(crate) fn emp_sparse_at(&self, slot: EntitySlot) -> &Sparse<EmpState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.emp[slot.index()]
    }

    /// Whether `stable_id`'s emp state has storage of its own.
    /// `false` when the id is absent. Never wakes or allocates.
    #[inline]
    pub fn emp_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.emp[index].is_stored())
    }

    /// `stable_id`'s EMP frames left, `0` when it is absent. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn emp_remaining(&self, id: u64) -> i32 {
        self.slot(id)
            .map_or(0, |index| self.cols.emp[index].remaining())
    }

    /// `stable_id`'s saved mission raw, `-1` when it is absent. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn emp_last_mission(&self, id: u64) -> i32 {
        self.slot(id)
            .map_or(-1, |index| self.cols.emp[index].last_mission())
    }

    /// `stable_id`'s held sparkle animation, if any. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn emp_sparkle(&self, id: u64) -> Option<u64> {
        self.slot(id)
            .and_then(|index| self.cols.emp[index].sparkle())
    }

    /// Store the emp counter for `stable_id`, waking only when it
    /// changes: a call with the current value allocates nothing and
    /// wakes nothing. Absent ids do nothing.
    pub fn set_emp_remaining(&mut self, id: u64, remaining: i32) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        if self.cols.emp[slot].remaining() == remaining {
            return;
        }
        self.prepare_actor_edit(id, slot);
        self.cols.emp[slot].run_for(remaining);
    }

    /// Save `raw` as `stable_id`'s last mission, waking
    /// unconditionally (as the `get_mut_with_mission` hand-out did).
    /// Absent ids do nothing.
    pub fn save_emp_last_mission(&mut self, id: u64, raw: i32) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.emp[slot].save_last_mission(raw);
    }

    /// Take `stable_id`'s held sparkle, returning it when it held one.
    /// Peek-gated: an absent id or a row holding no sparkle wakes
    /// nothing and allocates nothing.
    pub fn retire_emp_sparkle(&mut self, id: u64) -> Option<u64> {
        let slot = self.slot(id)?;
        if self.cols.emp[slot].sparkle().is_none() {
            return None;
        }
        self.prepare_actor_edit(id, slot);
        self.cols.emp[slot].take_sparkle()
    }

    /// Clear `stable_id`'s held sparkle when it names `expired`,
    /// waking unconditionally (as the `get_mut` hand-out did, before
    /// its guard). Absent ids do nothing.
    pub fn emp_anim_pointer_expired(&mut self, id: u64, expired: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if self.cols.emp[slot].sparkle() == Some(expired) {
            self.cols.emp[slot].clear_sparkle();
        }
    }

    /// Borrow `stable_id`'s cold `GameEntity`, its packed [`HotMut`]
    /// view and its `Sparse` emp row disjointly in a single lookup,
    /// waking once through `prepare_actor_edit` before any guard the
    /// caller applies, as `hot_slot_mut` did. `None` when the id is
    /// absent (no wake).
    #[inline]
    pub fn hot_slot_mut_with_emp(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, HotMut<'_>, &mut Sparse<EmpState>)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let actor = self.cols.entities[slot].as_mut()?;
        let hot = self.cols.hot.hot_mut(slot);
        let emp = &mut self.cols.emp[slot];
        Some((actor, hot, emp))
    }

    /// Set `stable_id`'s emp counter without waking or touching the
    /// logs, for fixtures. A call with the current value allocates
    /// nothing. Absent ids do nothing.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_emp_remaining_for_test(&mut self, id: u64, remaining: i32) {
        if let Some(slot) = self.slot(id)
            && self.cols.emp[slot].remaining() != remaining
        {
            self.cols.emp[slot].run_for(remaining);
        }
    }
}
