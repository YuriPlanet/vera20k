// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The drain column: the Floating Disc drain link pair
//! (`TechnoClass+0x1CC`/`+0x1D0`) and its drain anim (`+0x1D4`), kept
//! out of `GameEntity` so an ordinary actor carries no storage for it.
//! The column is private to `Columns`; only the closed API here lends
//! it out.
//!
//! Reads never wake, allocate or touch the logs. A hand-out that may
//! write goes through `prepare_actor_edit`, like every other mutable
//! hand-out, and never calls `note_names`. `drain_mut` lends the
//! `Sparse` row itself, so the existing `DerefMut` materialisation is
//! preserved bit-for-bit: a no-op clear or a mismatched `expire_anim`
//! on an unwritten row still stores. `clear_drain` wakes
//! unconditionally when the id is present and resets the row to
//! `Sparse::EMPTY`, freeing its storage.

use super::{Columns, EntitySlot, EntityStore, GameEntity};
use crate::sim::credit_income_state::Drain;
use crate::util::sparse::{Sparse, SparseDefault};

impl EntityStore {
    /// `stable_id`'s drain state, the shared default when it is
    /// absent or unwritten. Never wakes, allocates or touches the
    /// logs.
    #[inline]
    pub fn drain(&self, id: u64) -> &Drain {
        match self.slot(id) {
            Some(index) => &*self.cols.drain[index],
            None => Drain::sparse_default(),
        }
    }

    /// The drain state at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn drain_at(&self, slot: EntitySlot) -> &Drain {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &*self.cols.drain[slot.index()]
    }

    /// The `Sparse` row at a live `slot`, for the wire. Store-internal:
    /// `GameEntityWireRef::from_parts` takes the column value, not a
    /// dereferenced `Drain`.
    #[inline]
    pub(super) fn drain_sparse_at(&self, slot: EntitySlot) -> &Sparse<Drain> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.drain[slot.index()]
    }

    /// Whether `stable_id`'s drain state has storage of its own.
    /// `false` when the id is absent. Never wakes or allocates.
    #[inline]
    pub fn drain_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.drain[index].is_stored())
    }

    /// Hand out `stable_id`'s drain row for writing, allocating the
    /// row's storage on first write through `DerefMut`. Wakes and
    /// touches through `prepare_actor_edit`, as every mutable
    /// hand-out does, and never calls `note_names`. `None` when the
    /// id is absent (no wake).
    #[inline]
    pub fn drain_mut(&mut self, id: u64) -> Option<&mut Sparse<Drain>> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        Some(&mut self.cols.drain[slot])
    }

    /// Clear `stable_id`'s drain row, waking unconditionally through
    /// `prepare_actor_edit` when the id is present and resetting the
    /// row to `Sparse::EMPTY`, which frees its storage. Absent ids
    /// do nothing.
    pub fn clear_drain(&mut self, id: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.drain[slot] = Sparse::EMPTY;
    }

    /// One hand-out of `stable_id`'s actor and its drain row, for the
    /// anim-expiry callback: a single `prepare_actor_edit` wakes
    /// once, and the caller expires both the actor's other anim
    /// fields and the drain anim inside the same borrow. A separate
    /// `drain_mut` call would double-wake.
    pub fn get_mut_with_drain(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut Sparse<Drain>)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns { entities, drain, .. } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, &mut drain[slot]))
    }

    /// Set `stable_id`'s drain target for a fixture. One
    /// `prepare_actor_edit` plus `note_names`, like
    /// `get_mut_for_test`, then `Drain::set_target_for_test` through
    /// `DerefMut` on the row. Absent ids do nothing.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_drain_target_for_test(&mut self, stable_id: u64, target: Option<u64>) {
        if let Some((entity, drain)) = self.get_mut_with_drain(stable_id) {
            let _ = entity.note_names();
            drain.set_target_for_test(target);
        }
    }

    /// Set `stable_id`'s `draining_me` for a fixture. One
    /// `prepare_actor_edit` plus `note_names`, like
    /// `get_mut_for_test`, then `Drain::set_draining_me_for_test`
    /// through `DerefMut` on the row. Absent ids do nothing.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_drain_draining_me_for_test(&mut self, stable_id: u64, draining_me: Option<u64>) {
        if let Some((entity, drain)) = self.get_mut_with_drain(stable_id) {
            let _ = entity.note_names();
            drain.set_draining_me_for_test(draining_me);
        }
    }
}
