// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The gattling column: a techno's wind-up stage, accumulated value and
//! transient report latch, kept out of `GameEntity` so an ordinary actor
//! carries no storage for it. The column is private to `Columns`; only
//! the closed API here lends it out.
//!
//! Reads never wake, allocate or touch the logs. A hand-out that may
//! write goes through `prepare_actor_edit`, like every other mutable
//! hand-out. `gattling_stored_mut` and the clears peek first, so a
//! stored-only operation on an absent or unwritten row neither
//! allocates nor wakes. `set_gattling` wakes unconditionally and
//! stores by `Sparse::set_value`: a non-default value stores, the
//! default frees storage, and a default-but-latched value (latch is
//! part of equality) still stores.

use super::{EntitySlot, EntityStore};
use crate::rules::gattling_type::GattlingStages;
use crate::sim::combat::gattling_state::GattlingState;
use crate::util::sparse::{Sparse, SparseDefault};

impl EntityStore {
    /// `stable_id`'s gattling state, the shared default when it is
    /// absent or unwritten. Never wakes, allocates or touches the
    /// logs.
    #[inline]
    pub fn gattling(&self, id: u64) -> &GattlingState {
        match self.slot(id) {
            Some(index) => &*self.cols.gattling[index],
            None => GattlingState::sparse_default(),
        }
    }

    /// The gattling state at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn gattling_at(&self, slot: EntitySlot) -> &GattlingState {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &*self.cols.gattling[slot.index()]
    }

    /// The `Sparse` row at a live `slot`, for the wire. Store-internal:
    /// `GameEntityWireRef::from_parts` takes the column value, not a
    /// dereferenced `GattlingState`.
    #[inline]
    pub(super) fn gattling_sparse_at(&self, slot: EntitySlot) -> &Sparse<GattlingState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.gattling[slot.index()]
    }

    /// Whether `stable_id`'s gattling state has storage of its own.
    /// `false` when the id is absent. Never wakes or allocates.
    #[inline]
    pub fn gattling_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.gattling[index].is_stored())
    }

    /// Hand out `stable_id`'s gattling state for writing, allocating
    /// the row's storage on first write. Wakes and touches through
    /// `prepare_actor_edit`, as every mutable hand-out does. `None`
    /// when the id is absent (no wake).
    #[inline]
    pub fn gattling_mut(&mut self, id: u64) -> Option<&mut GattlingState> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        Some(&mut *self.cols.gattling[slot])
    }

    /// Hand out `stable_id`'s gattling state only when it is already
    /// stored; `None` when the id is absent or the row is unwritten,
    /// with no allocation and no wake. When stored, the hand-out
    /// wakes and touches through `prepare_actor_edit` like
    /// `gattling_mut`.
    #[inline]
    pub fn gattling_stored_mut(&mut self, id: u64) -> Option<&mut GattlingState> {
        let slot = self.slot(id)?;
        if !self.cols.gattling[slot].is_stored() {
            return None;
        }
        self.prepare_actor_edit(id, slot);
        self.cols.gattling[slot].stored_mut()
    }

    /// Store the gattling state for `stable_id`, waking
    /// unconditionally (as the old `get_mut` did) before the
    /// `Sparse::set_value` decision: a default frees any storage, a
    /// non-default stores. Absent ids do nothing.
    pub fn set_gattling(&mut self, id: u64, state: GattlingState) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.gattling[slot].set_value(state);
    }

    /// Clear only the stage of a stored row (abduction), leaving
    /// value and report latch untouched. Peek-gated: an absent id or
    /// an unwritten row wakes nothing and allocates nothing.
    pub fn clear_gattling_stage(&mut self, id: u64) {
        if let Some(state) = self.gattling_stored_mut(id) {
            state.set_stage(0);
        }
    }

    /// Clear the value and stage of a stored row (ares tunnel,
    /// passenger boarding), leaving the report latch untouched.
    /// Peek-gated, like `clear_gattling_stage`.
    pub fn clear_gattling_stage_value(&mut self, id: u64) {
        if let Some(state) = self.gattling_stored_mut(id) {
            state.set_value(0);
            state.set_stage(0);
        }
    }

    /// Re-arm the report latch for replay restore (checkpoint), even
    /// on an unwritten row: the latch makes the value non-default,
    /// so `set_value` stores it. Wakes unconditionally when the id
    /// is present; absent ids do nothing. Stage and value are kept.
    pub fn resume_gattling_report_loop(&mut self, id: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        let mut state = *self.cols.gattling[slot];
        state.resume_report_loop();
        self.cols.gattling[slot].set_value(state);
    }

    /// Apply the building's idle step and report whether its turret should advance.
    /// A negative RateDown can charge a cannon even before its first shot.
    pub fn idle_decay_gattling(&mut self, id: u64, table: &GattlingStages, elite: bool) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        let row = &mut self.cols.gattling[slot];
        if !row.is_stored() && table.rate_down() >= 0 {
            return false;
        }
        row.idle_decay(table, elite);
        row.value() > 0
    }

    /// Apply the building's idle step under the Phobos `DecreaseValue` hook
    /// (`0x70DE40`) and report whether its turret should advance.
    pub fn idle_decay_gattling_phobos(
        &mut self,
        id: u64,
        table: &GattlingStages,
        elite: bool,
        settings: &crate::rules::phobos_rate_down::PhobosRateDown,
        ammo: i32,
    ) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        if !self.cols.gattling[slot].is_stored() && settings.delay < 0 {
            return false;
        }
        self.prepare_actor_edit(id, slot);
        let row = &mut self.cols.gattling[slot];
        row.idle_decay_phobos(table, elite, settings, ammo);
        row.value() > 0
    }
}
