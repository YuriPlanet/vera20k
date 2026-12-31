// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The passenger-role column: an entity's carrier relation, cargo hold and
//! building occupants, kept in `Columns.passenger_role` beside the records,
//! not in `Attachments`. The column is private to `Columns`; only the closed
//! API here lends it out.
//!
//! Reads never wake, allocate or touch the logs. Every paired hand-out pays
//! exactly one `prepare_actor_edit` plus one `note_names`, as the old
//! `get_mut` + `passenger_role_mut()` hand-out did. Hand-outs return
//! `&mut Sparse<PassengerRole>`, so a guard read through shared `Deref`
//! materialises nothing, while a `DerefMut` write allocates the row on
//! first use — including a no-op clear on an unstored row, which then
//! stores until `set_value(default)` releases it, as before. There is no
//! peek-gated clear.

use super::{Columns, EntitySlot, EntityStore, GameEntity, HotRow, HotStatus};
use crate::sim::passenger_state::PassengerRole;
use crate::util::sparse::{Sparse, SparseDefault};

impl EntityStore {
    /// `stable_id`'s passenger role, the shared default when the id is
    /// absent or its row is unwritten. Never wakes, allocates or touches
    /// the logs.
    #[inline]
    pub fn passenger_role(&self, id: u64) -> &PassengerRole {
        match self.slot(id) {
            Some(index) => &*self.cols.passenger_role[index],
            None => PassengerRole::sparse_default(),
        }
    }

    /// The passenger role at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn passenger_role_at(&self, slot: EntitySlot) -> &PassengerRole {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &*self.cols.passenger_role[slot.index()]
    }

    /// The `Sparse` row at a live `slot`, for the wire. Store-internal:
    /// `GameEntityWireRef::from_parts` takes the column value, not a
    /// dereferenced `PassengerRole`.
    #[inline]
    pub(super) fn passenger_role_sparse_at(&self, slot: EntitySlot) -> &Sparse<PassengerRole> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.passenger_role[slot.index()]
    }

    /// Whether `stable_id`'s passenger role has storage of its own.
    /// `false` when the id is absent. Never wakes or allocates.
    #[inline]
    pub fn passenger_role_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.passenger_role[index].is_stored())
    }

    /// One hand-out of `stable_id`'s actor and its passenger-role row, for
    /// the passenger owner: a single `prepare_actor_edit` wakes once and
    /// the actor is noted once. The caller dereferences the `Sparse` only
    /// when it writes, so a guard read materialises nothing. `None` when
    /// the id is absent (no wake).
    pub fn get_mut_with_passenger_role(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut Sparse<PassengerRole>)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            passenger_role,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        let _ = actor.note_names();
        Some((actor, &mut passenger_role[slot]))
    }

    /// One hand-out of `stable_id`'s actor, its packed [`HotStatus`] and
    /// its passenger-role row, for the two writers that also read the
    /// status through the same borrow: a single `prepare_actor_edit`
    /// wakes once and the actor is noted once.
    pub fn get_mut_with_passenger_role_and_status(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut HotStatus, &mut Sparse<PassengerRole>)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            passenger_role,
            hot,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        let _ = actor.note_names();
        Some((actor, hot.status_mut(slot), &mut passenger_role[slot]))
    }

    /// One hand-out of `stable_id`'s actor and its passenger-role row,
    /// only while its object-alive status still holds. The alive gate
    /// runs before `prepare_actor_edit`, as `get_mut_if_object_alive` did.
    pub fn get_mut_if_object_alive_with_passenger_role(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut Sparse<PassengerRole>)> {
        if !self.is_object_alive(stable_id) {
            return None;
        }
        self.get_mut_with_passenger_role(stable_id)
    }

    /// Install `stable_id`'s passenger role from a fixture. One
    /// `prepare_actor_edit` plus one `note_names`, then a `DerefMut`
    /// assign into the `Sparse` row, preserving stored-default exactly
    /// as the old `GameEntity::set_passenger_role_for_test` did.
    /// `false` when the id is absent.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_passenger_role_for_test(&mut self, id: u64, role: PassengerRole) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        let Some(actor) = self.cols.entities[slot].as_mut() else {
            return false;
        };
        let _ = actor.note_names();
        self.cols.passenger_role[slot] = Sparse::from_value(role);
        true
    }

    /// Hand out `stable_id`'s passenger role for a fixture, through the
    /// paired hand-out (one `prepare_actor_edit` plus one `note_names`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn passenger_role_mut_for_test(&mut self, id: u64) -> Option<&mut Sparse<PassengerRole>> {
        let (_, role) = self.get_mut_with_passenger_role(id)?;
        Some(role)
    }

    /// Puts `entity` inside transport `transport_id` for a fixture,
    /// through the paired hand-out.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_inside_transport_for_test(
        &mut self,
        id: u64,
        transport_id: u64,
        open_topped: bool,
    ) -> bool {
        self.passenger_role_mut_for_test(id)
            .map(|role| role.set_inside_transport(transport_id, open_topped))
            .is_some()
    }

    /// Insert a fixture entity with its staged passenger role, with the
    /// default hot row `insert` uses. The role enters through `put` with
    /// a single `note_names()` at insert, never a second hand-out.
    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_with_passenger_role_for_test(
        &mut self,
        entity: GameEntity,
        role: PassengerRole,
    ) -> u64 {
        let hot = HotRow::constructed(entity.construction_frame_hint(), 100);
        self.insert_with_hot_and_passenger_role_for_test(entity, hot, role)
    }

    /// Insert a fixture entity with its staged passenger role and its
    /// supplied hot row, as `insert_with_hot_for_test` does. The role
    /// enters through `put` with a single `note_names()` at insert.
    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_with_hot_and_passenger_role_for_test(
        &mut self,
        entity: GameEntity,
        hot: HotRow,
        role: PassengerRole,
    ) -> u64 {
        self.insert_with_hot_and_voxel_recoil(entity, hot, None, Sparse::from_value(role))
    }
}
