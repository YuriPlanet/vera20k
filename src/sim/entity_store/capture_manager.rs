// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The capture-manager column: a controller's
//! [`CaptureManagerState`], kept in `Columns.capture_manager` beside
//! the records, not in `Attachments`. Presence is lazy: `None` until
//! a producer installs one, and `Some` (even with no nodes) is a real
//! saved/hash state, distinct from `None`. Construction stages it
//! through `put`; nothing else creates it except the install APIs.
//!
//! Reads never wake, allocate or touch the logs. `update_capture_manager`
//! peeks first, as the old `get_mut_if` shim did: an absent id or a
//! `None` row wakes nothing. A `Some` row wakes exactly once and
//! notes the entity's names, as `capture_manager_mut()` did.
//! Install/clear wake exactly once (absent ids do not) and note
//! names. The snapshot walk hands out the row paired with the
//! actor through [`EntryMut::into_mut_with_capture_manager`].

use super::{EntitySlot, EntityStore};
use crate::sim::capture_manager_state::CaptureManagerState;

impl EntityStore {
    /// `stable_id`'s capture manager, once installed. `None` when the
    /// id is absent or its row is unwritten. Never wakes, allocates
    /// or touches the logs.
    #[inline]
    pub fn capture_manager(&self, id: u64) -> Option<&CaptureManagerState> {
        let index = self.slot(id)?;
        self.cols.capture_manager[index].as_deref()
    }

    /// The capture manager at a live `slot`. Never wakes, allocates
    /// or touches the logs.
    #[inline]
    pub fn capture_manager_at(&self, slot: EntitySlot) -> Option<&CaptureManagerState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.capture_manager[slot.index()].as_deref()
    }

    /// The capture-manager row at a live `slot`, for the wire;
    /// `GameEntityWireRef::from_parts` takes it through `as_deref`.
    #[inline]
    pub fn capture_manager_slot_at(
        &self,
        slot: EntitySlot,
    ) -> &Option<Box<CaptureManagerState>> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.capture_manager[slot.index()]
    }

    /// Run `update` on `controller`'s capture manager, when one is
    /// installed. Peeks first: an absent id or a `None` row wakes
    /// nothing and notes nothing. A `Some` row wakes exactly once
    /// and notes the entity's names, as the old shim did.
    pub fn update_capture_manager<T>(
        &mut self,
        controller: u64,
        update: impl FnOnce(&mut CaptureManagerState) -> T,
    ) -> Option<T> {
        let slot = self.slot(controller)?;
        if self.cols.capture_manager[slot].is_none() {
            return None;
        }
        self.prepare_actor_edit(controller, slot);
        if let Some(actor) = self.cols.entities[slot].as_mut() {
            let _ = actor.note_names();
        }
        self.cols.capture_manager[slot].as_deref_mut().map(update)
    }

    /// Install `manager` for `stable_id` (replacing any existing
    /// one), waking exactly once and noting the entity's names.
    /// Absent ids do nothing and wake nothing.
    pub fn install_capture_manager(
        &mut self,
        stable_id: u64,
        manager: Option<Box<CaptureManagerState>>,
    ) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        self.prepare_actor_edit(stable_id, slot);
        if let Some(actor) = self.cols.entities[slot].as_mut() {
            let _ = actor.note_names();
        }
        self.cols.capture_manager[slot] = manager;
    }

    /// Clear `stable_id`'s capture manager, waking exactly once and
    /// noting the entity's names. Absent ids do nothing and wake
    /// nothing.
    pub fn clear_capture_manager(&mut self, stable_id: u64) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        self.prepare_actor_edit(stable_id, slot);
        if let Some(actor) = self.cols.entities[slot].as_mut() {
            let _ = actor.note_names();
        }
        self.cols.capture_manager[slot] = None;
    }

    /// Replace `stable_id`'s capture-manager row with `manager`
    /// (fixtures only; no production analogue). `false` when the id
    /// is absent. Does not wake or touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_capture_manager_for_test(
        &mut self,
        stable_id: u64,
        manager: Option<CaptureManagerState>,
    ) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        self.cols.capture_manager[slot] = manager.map(Box::new);
        true
    }
}
