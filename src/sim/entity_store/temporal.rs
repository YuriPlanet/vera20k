// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The temporal column: a techno's Temporal link and the erase chain
//! aimed at it (`TemporalState`), kept in `Columns.temporal` beside the
//! records, not in `Attachments`. Chain semantics stay in `sim::temporal`;
//! only ownership moves here.
//!
//! Reads never wake, allocate or touch the logs. Writers go through
//! `prepare_actor_edit` first, then peek at the row's storage — wake-then-
//! peek, as the old `get_mut` / `get_mut_with_status` hand-outs did:
//! `temporal_link_mut` wakes (and notes names, paired with the entity
//! borrow) before the `stored_mut` peek, `set_temporal_head` wakes then
//! writes through `DerefMut`, and `clear_temporal_target` wakes once
//! and pairs the peeked clear with `status.exit_warp_out()` in the same
//! hand-out. `temporal_clear_fields` and `temporal_move_link` keep
//! their hand-out counts by composing these writers.

use super::{Columns, EntitySlot, EntityStore};
use crate::sim::temporal_state::{TemporalLink, TemporalState};
use crate::util::sparse::{Sparse, SparseDefault};

impl EntityStore {
    /// `stable_id`'s temporal state, the shared default when it is absent
    /// or unwritten. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn temporal(&self, id: u64) -> &TemporalState {
        match self.slot(id) {
            Some(index) => &*self.cols.temporal[index],
            None => TemporalState::sparse_default(),
        }
    }

    /// The temporal state at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn temporal_at(&self, slot: EntitySlot) -> &TemporalState {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &*self.cols.temporal[slot.index()]
    }

    /// The `Sparse` row at a live `slot`, for the wire. Store-internal:
    /// `GameEntityWireRef::from_parts` takes the column value, not a
    /// dereferenced `TemporalState`.
    #[inline]
    pub(super) fn temporal_sparse_at(&self, slot: EntitySlot) -> &Sparse<TemporalState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.temporal[slot.index()]
    }

    /// Whether `stable_id`'s temporal state has storage of its own.
    /// `false` when the id is absent. Never wakes or allocates.
    #[inline]
    pub fn temporal_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.temporal[index].is_stored())
    }

    /// The link `stable_id` fires, for the chain walk's rewrites. Wakes
    /// (and notes names, paired with the entity borrow) before the
    /// `stored_mut` peek, as the old `get_mut` hand-out did; `None` when
    /// the id is absent or the row is unwritten, with no allocation.
    pub fn temporal_link_mut(&mut self, id: u64) -> Option<&mut TemporalLink> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        let Columns {
            entities, temporal, ..
        } = &mut self.cols;
        let entity = entities[slot].as_mut()?;
        let _ = entity.note_names();
        temporal[slot].stored_mut().and_then(TemporalState::link_mut)
    }

    /// Point `target`'s erase chain at `head`. Wakes unconditionally
    /// (as the old `get_mut` did) before the write, materialising the
    /// row's storage through `DerefMut` when unwritten. Absent ids do
    /// nothing.
    pub fn set_temporal_head(&mut self, target: u64, head: u64) {
        let Some(slot) = self.slot(target) else {
            return;
        };
        self.prepare_actor_edit(target, slot);
        (&mut *self.cols.temporal[slot]).warp_under(head);
    }

    /// Clear `target`'s chain head when stored, and exit warp-out in the
    /// same single hand-out. Wakes unconditionally (as the old
    /// `get_mut_with_status` did); an unwritten row clears nothing but
    /// the warp-out exit still fires. Absent ids do nothing.
    pub fn clear_temporal_target(&mut self, target: u64) {
        let Some(slot) = self.slot(target) else {
            return;
        };
        self.prepare_actor_edit(target, slot);
        let Columns { hot, temporal, .. } = &mut self.cols;
        if let Some(state) = temporal[slot].stored_mut() {
            state.clear_head();
        }
        hot.status_mut(slot).exit_warp_out();
    }

    /// Clear `attacker`'s link fields when stored, through
    /// `temporal_link_mut` so the wake and name note pair as before.
    pub fn temporal_clear_fields(&mut self, attacker: u64) {
        if let Some(link) = self.temporal_link_mut(attacker) {
            link.unlink();
        }
    }

    /// Move a Temporal link from `from` to `to`, re-pointing the chain
    /// and the target's head to the new owner's id. Returns `false`
    /// when `from` holds no link. Hand-out counts match the old
    /// `ObjectSubstrate` walk: one wake on `from` (and a name note),
    /// one on the target when its head is re-pointed, one per
    /// relinked neighbour, and one on `to` when the link installs.
    pub fn temporal_move_link(&mut self, from: u64, to: u64) -> bool {
        if !self.contains(to) {
            return false;
        }
        let Some(link) = self.take_temporal_link(from) else {
            return false;
        };
        if let Some(target) = link.target()
            && self.temporal(target).chain_head() == Some(from)
        {
            self.set_temporal_head(target, to);
        }
        if let Some(prev) = link.prev()
            && let Some(prev_link) = self.temporal_link_mut(prev)
        {
            prev_link.relink_next(Some(to));
        }
        if let Some(next) = link.next()
            && let Some(next_link) = self.temporal_link_mut(next)
        {
            next_link.relink_prev(Some(to));
        }
        if let Some(slot) = self.slot(to) {
            self.prepare_actor_edit(to, slot);
            let Columns {
                entities, temporal, ..
            } = &mut self.cols;
            let Some(entity) = entities[slot].as_mut() else {
                return true;
            };
            let _ = entity.note_names();
            (&mut *temporal[slot]).install_link(link);
        }
        true
    }

    /// Take `id`'s link out of its stored row, waking (and noting
    /// names, paired with the entity borrow) before the `stored_mut`
    /// peek. The take half of [`Self::temporal_link_mut`].
    fn take_temporal_link(&mut self, id: u64) -> Option<Box<TemporalLink>> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        let Columns {
            entities, temporal, ..
        } = &mut self.cols;
        let entity = entities[slot].as_mut()?;
        let _ = entity.note_names();
        temporal[slot].stored_mut().and_then(TemporalState::take_link)
    }

    /// Stamp the coherent normal Temporal fixture through both state
    /// owners: the column value, the warp-out status byte, and the
    /// building-online latch. Wakes once through `prepare_actor_edit`,
    /// then stores by `Sparse::set_value` (a default frees storage).
    /// Test-only; absent ids do nothing.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_temporal_for_test(&mut self, id: u64, state: TemporalState) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        let warped = state.is_warped();
        self.prepare_actor_edit(id, slot);
        let Columns {
            entities,
            hot,
            temporal,
            ..
        } = &mut self.cols;
        let Some(entity) = entities[slot].as_mut() else {
            return;
        };
        let _ = entity.note_names();
        temporal[slot].set_value(state);
        hot.status_mut(slot).set_warped_out_for_test(warped);
        entity.set_building_online_for_test(!warped);
    }

    /// Hand out `id`'s temporal state for a test fixture, waking
    /// through `prepare_actor_edit` and materialising the row through
    /// `DerefMut`. Test-only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn temporal_mut_for_test(&mut self, id: u64) -> Option<&mut TemporalState> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        Some(&mut *self.cols.temporal[slot])
    }
}
