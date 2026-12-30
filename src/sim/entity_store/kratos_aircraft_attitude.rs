// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The Kratos aircraft-attitude column: an aircraft's retained
//! `KratosAircraftAttitude`, kept in `Columns.kratos_aircraft_attitude`
//! beside the records, not in `Attachments`. Presence is lazy: `None`
//! until a producer's first write materialises a `Box`, and `Some`
//! (even level pitch and target) is a real saved state, distinct from
//! `None`. `insert` installs `None` and a load transfers the wire's value
//! by move through `put`.
//!
//! State is `Copy`, so reads return it by value — no reference-returning
//! reads except the wire-only `kratos_aircraft_attitude_slot_at`, which
//! `GameEntityWireRef::from_parts` takes through `as_deref`. Reads never
//! wake, allocate or touch the logs.
//!
//! Both writers wake unconditionally through `prepare_actor_edit`, like
//! the old `get_mut` hand-out: clearing an already-`None` row wakes too.
//! No peek-gated clear exists here; the per-tick `on_update` tail and
//! `clear_attitude` woke on every visit regardless of the outcome.
//! Absent ids are no-ops. No `*_mut` writer exists: every production
//! write is a whole-value replace computed from a `Copy` read.

use super::{Columns, EntitySlot, EntityStore, GameEntity};
use crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude;

impl EntityStore {
    /// `stable_id`'s raw stored Kratos aircraft attitude, by value.
    /// `None` when the id is absent or its row is unwritten. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn kratos_aircraft_attitude(&self, id: u64) -> Option<KratosAircraftAttitude> {
        let index = self.slot(id)?;
        self.cols.kratos_aircraft_attitude[index].as_deref().copied()
    }

    /// The raw Kratos aircraft attitude at a live `slot`, by value.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn kratos_aircraft_attitude_at(&self, slot: EntitySlot) -> Option<KratosAircraftAttitude> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.kratos_aircraft_attitude[slot.index()].as_deref().copied()
    }

    /// `stable_id`'s Kratos aircraft-attitude pitch in radians:
    /// `None` reads as `0.0`, else `pitch_radians()`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn kratos_aircraft_pitch(&self, id: u64) -> f32 {
        self.kratos_aircraft_attitude(id)
            .map_or(0.0, |state| state.pitch_radians())
    }

    /// The Kratos aircraft-attitude pitch at a live `slot` in radians:
    /// `None` reads as `0.0`, else `pitch_radians()`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn kratos_aircraft_pitch_at(&self, slot: EntitySlot) -> f32 {
        self.kratos_aircraft_attitude_at(slot)
            .map_or(0.0, |state| state.pitch_radians())
    }

    /// The attitude row at a live `slot`, for the wire only;
    /// `GameEntityWireRef::from_parts` takes it through `as_deref`.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn kratos_aircraft_attitude_slot_at(
        &self,
        slot: EntitySlot,
    ) -> &Option<Box<KratosAircraftAttitude>> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.kratos_aircraft_attitude[slot.index()]
    }

    /// Replace `stable_id`'s Kratos aircraft attitude. Wakes
    /// unconditionally through `prepare_actor_edit`. A pitched aircraft
    /// writes every tick, so only its first value is boxed. Absent ids
    /// do nothing.
    pub fn set_kratos_aircraft_attitude(&mut self, id: u64, attitude: KratosAircraftAttitude) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        match &mut self.cols.kratos_aircraft_attitude[slot] {
            Some(stored) => **stored = attitude,
            empty => *empty = Some(Box::new(attitude)),
        }
    }

    /// Clear `stable_id`'s Kratos aircraft attitude. Wakes
    /// unconditionally through `prepare_actor_edit`, even when the row
    /// is already `None`, then takes the row. Absent ids do nothing.
    pub fn clear_kratos_aircraft_attitude(&mut self, id: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        let _ = self.cols.kratos_aircraft_attitude[slot].take();
    }

    /// One hand-out of `stable_id`'s actor and its Kratos attitude row,
    /// for the type-change reset: a single `prepare_actor_edit` wakes
    /// once, and the caller clears the column inside the same borrow
    /// as the type write and `refresh_after_type_store`. A separate
    /// `clear_kratos_aircraft_attitude` call would double-wake.
    pub fn get_mut_with_kratos_aircraft_attitude(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut Option<Box<KratosAircraftAttitude>>)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            kratos_aircraft_attitude,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, &mut kratos_aircraft_attitude[slot]))
    }
}
