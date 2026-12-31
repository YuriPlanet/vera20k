// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The shield columns: an object's active Phobos shield and its parked
//! counterpart, kept in `Columns.shield` / `Columns.saved_shield` beside
//! the records, not in `Seldom`. Presence is lazy: `None` until a
//! producer's first write materialises a `Box`, and `Some` is a real
//! saved/hash state, distinct from `None`. `insert` installs
//! `None`/`None` and a load transfers the wire's values by move
//! through `put`.
//!
//! Reads never wake, allocate or touch the logs. Whole-value writers
//! go through `prepare_actor_edit`, preserving the wake census of the
//! hand-outs they replace: a commit wakes unconditionally, even when
//! the value did not change, and a break-path take wakes again. The
//! pair is moved together through `get_mut_with_shields`, one wake for
//! both rows. `enter_temporal` peeks the row before waking, so a
//! temporal or absent shield never wakes. No `*_mut` writer exists:
//! every production write is a whole-value replace computed from a
//! shared read.

use super::{Columns, EntitySlot, EntityStore};
use crate::sim::shield_state::ShieldState;

impl EntityStore {
    /// `stable_id`'s active shield. `None` when the id is absent or
    /// its row is unwritten. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn shield(&self, id: u64) -> Option<&ShieldState> {
        let index = self.slot(id)?;
        self.cols.shield[index].as_deref()
    }

    /// The active shield at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn shield_at(&self, slot: EntitySlot) -> Option<&ShieldState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.shield[slot.index()].as_deref()
    }

    /// `stable_id`'s parked shield. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn saved_shield(&self, id: u64) -> Option<&ShieldState> {
        let index = self.slot(id)?;
        self.cols.saved_shield[index].as_deref()
    }

    /// The parked shield at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn saved_shield_at(&self, slot: EntitySlot) -> Option<&ShieldState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.saved_shield[slot.index()].as_deref()
    }

    /// The active shield row at a live `slot`, for the wire only;
    /// `GameEntityWireRef::from_parts` takes it through `as_deref`.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn shield_slot_at(&self, slot: EntitySlot) -> &Option<Box<ShieldState>> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.shield[slot.index()]
    }

    /// The parked shield row at a live `slot`, for the wire only.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn saved_shield_slot_at(&self, slot: EntitySlot) -> &Option<Box<ShieldState>> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.saved_shield[slot.index()]
    }

    /// Replace `stable_id`'s active shield. Wakes unconditionally
    /// through `prepare_actor_edit`, even when the new value equals
    /// the old one. Absent ids do nothing.
    pub fn set_shield(&mut self, id: u64, shield: Option<Box<ShieldState>>) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.shield[slot] = shield;
    }

    /// Replace `stable_id`'s parked shield. Wakes unconditionally
    /// through `prepare_actor_edit`. Absent ids do nothing.
    pub fn set_saved_shield(&mut self, id: u64, saved_shield: Option<Box<ShieldState>>) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.saved_shield[slot] = saved_shield;
    }

    /// Take `stable_id`'s active shield row, leaving `None`. Wakes
    /// unconditionally through `prepare_actor_edit`, as the
    /// `get_mut` hand-out that took the old field did. Absent ids
    /// return `None` without waking.
    pub fn take_shield(&mut self, id: u64) -> Option<Box<ShieldState>> {
        let Some(slot) = self.slot(id) else {
            return None;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.shield[slot].take()
    }

    /// One hand-out of `stable_id`'s active and parked shield rows,
    /// for type conversion and shield sync: a single
    /// `prepare_actor_edit` wakes once, and the caller moves the pair
    /// inside the same borrow. Absent ids return `None`.
    pub fn get_mut_with_shields(
        &mut self,
        stable_id: u64,
    ) -> Option<(
        &mut Option<Box<ShieldState>>,
        &mut Option<Box<ShieldState>>,
    )> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        if self.cols.entities[slot].is_none() {
            return None;
        }
        let Columns {
            shield,
            saved_shield,
            ..
        } = &mut self.cols;
        Some((&mut shield[slot], &mut saved_shield[slot]))
    }

    /// Pause `stable_id`'s active shield for temporal entry, waking
    /// only when a non-temporal shield is present: the row is peeked
    /// before `prepare_actor_edit`, preserving the `get_mut_if`
    /// admission of the old hand-out. Returns whether the shield was
    /// entered. Absent ids and temporal/absent shields do not wake.
    pub fn enter_temporal_shield(&mut self, id: u64, frame: i32) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        if !self.cols.shield[slot]
            .as_ref()
            .is_some_and(|shield| !shield.temporal())
        {
            return false;
        }
        self.prepare_actor_edit(id, slot);
        let Some(state) = self.cols.shield[slot].as_deref_mut() else {
            return false;
        };
        state.enter_temporal();
        if state.hp() <= 0 {
            state.pause_track(crate::sim::shield_state::ShieldTrack::Respawn, frame);
        } else {
            state.pause_track(crate::sim::shield_state::ShieldTrack::SelfHealing, frame);
        }
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_shield_for_test(&mut self, id: u64, shield: Option<Box<ShieldState>>) {
        if let Some(slot) = self.slot(id) {
            self.cols.shield[slot] = shield;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_saved_shield_for_test(&mut self, id: u64, saved_shield: Option<Box<ShieldState>>) {
        if let Some(slot) = self.slot(id) {
            self.cols.saved_shield[slot] = saved_shield;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn shield_mut_for_test(&mut self, id: u64) -> Option<&mut ShieldState> {
        let slot = self.slot(id)?;
        self.cols.shield[slot].as_deref_mut()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_with_shield_for_test(
        &mut self,
        entity: super::GameEntity,
        hot: super::HotRow,
        shield: Option<Box<ShieldState>>,
        saved_shield: Option<Box<ShieldState>>,
    ) -> u64 {
        self.insert_with_hot_and_voxel_recoil(entity, hot, None, shield, saved_shield, None)
    }
}
