// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The pending-entry column: the `Unit+0x500` entry a Foot waits to enter,
//! kept in `Columns.pending_entry` beside the records, not in
//! `Attachments`.
//!
//! It is a dense value column. `PendingEntry::EMPTY` (no entry) is a real
//! value, installed on insert and restored on load; a stored entry is
//! distinct from it. Reads never wake, allocate or touch the logs.
//!
//! Every production writer goes through `prepare_actor_edit` first, then
//! writes the row: the old `get_mut` hand-out woke unconditionally before
//! any caller guard, so a `clear` or `expire` that peeks first would
//! silently stop waking on unstored rows. Composites that also write the
//! cold record use [`EntityStore::get_mut_with_pending_entry`], one
//! hand-out and one wake for both writes.

use super::{EntitySlot, EntityStore, GameEntity};
use crate::sim::docking::building_dock_state::PendingEntry;

impl EntityStore {
    /// `stable_id`'s pending entry, `EMPTY` when the id is absent. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn pending_entry(&self, id: u64) -> PendingEntry {
        let Some(index) = self.slot(id) else {
            return PendingEntry::EMPTY;
        };
        self.cols.pending_entry[index]
    }

    /// The pending entry at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn pending_entry_at(&self, slot: EntitySlot) -> PendingEntry {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.pending_entry[slot.index()]
    }

    /// Whether `stable_id` waits to enter something. `false` when absent.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn pending_entry_is_some(&self, id: u64) -> bool {
        self.pending_entry(id).get().is_some()
    }

    /// Whether the actor at a live `slot` waits to enter something. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn pending_entry_is_some_at(&self, slot: EntitySlot) -> bool {
        self.pending_entry_at(slot).get().is_some()
    }

    /// Install `building` as `stable_id`'s pending entry. Wakes
    /// unconditionally through `prepare_actor_edit` (absent id: no wake),
    /// then notes the entity's names, like the old `get_mut` install did.
    pub fn install_pending_entry(&mut self, id: u64, building: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if let Some(entity) = self.cols.entities[slot].as_mut() {
            let note = entity.note_names();
            self.cols.pending_entry[slot].install(building, note);
        }
    }

    /// Drop `stable_id`'s pending entry. Wakes unconditionally through
    /// `prepare_actor_edit` (absent id: no wake), even when the row is
    /// already `EMPTY`: the old hand-out woke before the stored-only
    /// clear peeked.
    pub fn clear_pending_entry(&mut self, id: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.pending_entry[slot].clear();
    }

    /// Drop `stable_id`'s pending entry only when it is `expired`. Wakes
    /// unconditionally through `prepare_actor_edit` (absent id: no wake),
    /// even when the entry names another object or none.
    pub fn expire_pending_entry(&mut self, id: u64, expired: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.pending_entry[slot].expire(expired);
    }

    /// Borrow `stable_id`'s cold `GameEntity` alongside its pending-entry
    /// row disjointly in a single lookup, one `prepare_actor_edit` wake for
    /// both writes. `None` when the id is absent (no wake).
    #[inline]
    pub fn get_mut_with_pending_entry(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut PendingEntry)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let actor = self.cols.entities[slot].as_mut()?;
        Some((actor, &mut self.cols.pending_entry[slot]))
    }

    /// Replace `stable_id`'s pending entry (fixtures only; no production
    /// analogue). `false` when the id is absent. Does not wake or touch
    /// the logs; a `Some` install still notes the entity's names, like the
    /// old `GameEntity::set_pending_entry` fixture did.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_pending_entry_for_test(&mut self, id: u64, target: Option<u64>) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        match target {
            Some(building) => {
                if let Some(entity) = self.cols.entities[slot].as_mut() {
                    let note = entity.note_names();
                    self.cols.pending_entry[slot].install(building, note);
                }
            }
            None => self.cols.pending_entry[slot].clear(),
        }
        true
    }
}
