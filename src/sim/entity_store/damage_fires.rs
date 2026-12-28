// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The damage-fire column: a building's transition cache and eight
//! animation slots, kept out of `GameEntity` so an ordinary actor carries
//! no storage for it. The column is private to `Columns`; only the closed
//! API here lends it out.
//!
//! Reads never wake, allocate or touch the logs. A hand-out that may
//! write goes through `prepare_actor_edit`, like every other mutable
//! hand-out. An expiring Anim clears its own slot
//! (`clear_damage_fire_anim_reference`); the pointer-expiry index does not
//! read this column. `damage_fires_stored_mut` peeks first, so a clear on
//! an absent row neither allocates nor wakes.

use super::{EntitySlot, EntityStore};
use crate::sim::anim_class::AnimId;
use crate::sim::anim_class::damage_fire_state::DamageFires;
use crate::util::sparse::{Sparse, SparseDefault};

impl EntityStore {
    /// `stable_id`'s damage fires, the shared default when it is absent or
    /// unwritten. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn damage_fires(&self, id: u64) -> &DamageFires {
        match self.slot(id) {
            Some(index) => &*self.cols.damage_fires[index],
            None => DamageFires::sparse_default(),
        }
    }

    /// The damage fires at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn damage_fires_at(&self, slot: EntitySlot) -> &DamageFires {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &*self.cols.damage_fires[slot.index()]
    }

    /// The `Sparse` row at a live `slot`, for the wire. Store-internal:
    /// `GameEntityWireRef::from_parts` takes the column value, not a
    /// dereferenced `DamageFires`.
    #[inline]
    pub(super) fn damage_fires_sparse_at(&self, slot: EntitySlot) -> &Sparse<DamageFires> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.damage_fires[slot.index()]
    }

    /// Whether `stable_id`'s damage fires have storage of their own.
    /// `false` when the id is absent. Never wakes or allocates.
    #[inline]
    pub fn damage_fires_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.damage_fires[index].is_stored())
    }

    /// Whether the damage fires at a live `slot` have storage of their
    /// own. Never wakes or allocates.
    #[inline]
    pub fn damage_fires_at_slot_is_stored(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.damage_fires[slot.index()].is_stored()
    }

    /// The AnimId in `stable_id`'s damage-fire `slot`, if any. `None`
    /// when the id is absent, the slot is empty, or `slot` is out of
    /// range. Never wakes or allocates.
    #[inline]
    pub fn damage_fire_slot_id(&self, id: u64, slot: usize) -> Option<AnimId> {
        self.damage_fires(id)
            .anim_ids()
            .get(slot)
            .copied()
            .flatten()
    }

    /// Hand out `stable_id`'s damage fires for writing, allocating the
    /// row's storage on first write. Wakes and touches through
    /// `prepare_actor_edit`, as every mutable hand-out does.
    #[inline]
    pub fn damage_fires_mut(&mut self, id: u64) -> Option<&mut DamageFires> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        Some(&mut *self.cols.damage_fires[slot])
    }

    /// Hand out `stable_id`'s damage fires only when they are already
    /// stored; `None` when the id is absent or the row is unwritten, with
    /// no allocation and no wake. When stored, the hand-out wakes and
    /// touches through `prepare_actor_edit` like `damage_fires_mut`.
    #[inline]
    pub fn damage_fires_stored_mut(&mut self, id: u64) -> Option<&mut DamageFires> {
        let slot = self.slot(id)?;
        if !self.cols.damage_fires[slot].is_stored() {
            return None;
        }
        self.prepare_actor_edit(id, slot);
        self.cols.damage_fires[slot].stored_mut()
    }

    /// Fill `slot` of `stable_id`'s damage fires with `anim`. An
    /// out-of-range `slot` or an absent id does nothing.
    pub fn fill_damage_fire_slot(&mut self, id: u64, slot: usize, anim: AnimId) {
        if slot >= self.damage_fires(id).anim_ids().len() {
            return;
        }
        if let Some(fires) = self.damage_fires_mut(id) {
            fires.fill_slot(slot, anim);
        }
    }

    /// Clear `slot` of `stable_id`'s damage fires when it holds an Anim.
    /// An absent id, an unwritten row, or an already-empty slot does
    /// nothing and neither wakes nor allocates.
    pub fn clear_damage_fire_slot_if_stored(&mut self, id: u64, slot: usize) {
        if self.damage_fire_slot_id(id, slot).is_none() {
            return;
        }
        if let Some(fires) = self.damage_fires_stored_mut(id) {
            fires.clear_slot(slot);
        }
    }

    /// Store the damage-fire transition cache for `stable_id`. The caller
    /// gates this on `active || damage_fires_is_stored(id)`, as the
    /// producer does: a repair that never lit a fire stores nothing. The
    /// gate is re-checked here, so an inactive store on an unwritten row
    /// still allocates nothing.
    pub fn store_damage_fire_transition(&mut self, id: u64, active: bool) {
        if !active && !self.damage_fires_is_stored(id) {
            return;
        }
        if let Some(fires) = self.damage_fires_mut(id) {
            fires.store_transition(active);
        }
    }
}
