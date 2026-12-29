// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The low-bridge tube column: a moving unit's retained tunnel transit
//! (`LowBridgeTubeMovementState`), kept in `Columns.low_bridge_tube_state`
//! beside the records, not in `Attachments`. Presence is lazy: `None`
//! until a producer's first write materialises a `Box`, and `Some`
//! (even `cursor: 0`) is a real saved/hash state, distinct from `None`.
//! `insert` installs `None` and a load transfers the wire's value by
//! move through `put`.
//!
//! State is `Copy`, so reads return it by value — no reference-returning
//! reads except the wire-only `low_bridge_tube_slot_at`, which
//! `GameEntityWireRef::from_parts` takes through `as_deref`. Reads never
//! wake, allocate or touch the logs.
//!
//! `active_tube` is the gated fact: the signed-byte gate
//! (`tube_id().0 <= i8::MAX`) is a movement/admission gate only. Raw
//! reads (`low_bridge_tube_state`) see rows with `tube_id > 127`, which
//! the hash, radio, presentation and migration readers rely on.
//!
//! `set_low_bridge_tube_state` installs `Some` through
//! `prepare_actor_edit`, like the old `get_mut` hand-out, so it wakes
//! unconditionally. Clearing `None` peeks first: on an already-`None`
//! row it returns without waking, touching or allocating, preserving
//! the old no-alloc-on-exit guard in column terms. Absent ids are
//! no-ops. No `*_mut` / stored-only writer exists: every production
//! write is a whole-value replace computed from a `Copy` read.

use super::{EntitySlot, EntityStore};
use crate::sim::movement::state::LowBridgeTubeMovementState;

impl EntityStore {
    /// `stable_id`'s raw stored low-bridge tube state, by value. `None`
    /// when the id is absent or its row is unwritten. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn low_bridge_tube_state(&self, id: u64) -> Option<LowBridgeTubeMovementState> {
        let index = self.slot(id)?;
        self.cols.low_bridge_tube_state[index].as_deref().copied()
    }

    /// The raw low-bridge tube state at a live `slot`, by value.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn low_bridge_tube_state_at(&self, slot: EntitySlot) -> Option<LowBridgeTubeMovementState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.low_bridge_tube_state[slot.index()].as_deref().copied()
    }

    /// `stable_id`'s gated low-bridge tube state, by value: the raw
    /// state when its `tube_id` fits the signed-byte gate
    /// (`tube_id().0 <= i8::MAX`), else `None`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn active_tube(&self, id: u64) -> Option<LowBridgeTubeMovementState> {
        self.low_bridge_tube_state(id)
            .filter(|state| state.tube_id().0 <= i8::MAX as u16)
    }

    /// The gated low-bridge tube state at a live `slot`, by value.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn active_tube_at(&self, slot: EntitySlot) -> Option<LowBridgeTubeMovementState> {
        self.low_bridge_tube_state_at(slot)
            .filter(|state| state.tube_id().0 <= i8::MAX as u16)
    }

    /// The tube row at a live `slot`, for the wire only;
    /// `GameEntityWireRef::from_parts` takes it through `as_deref`.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn low_bridge_tube_slot_at(&self, slot: EntitySlot) -> &Option<Box<LowBridgeTubeMovementState>> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.low_bridge_tube_state[slot.index()]
    }

    /// Replace `stable_id`'s low-bridge tube state. `Some` wakes
    /// unconditionally through `prepare_actor_edit`, then boxes the
    /// value. `None` peeks first: on an already-`None` row it returns
    /// without waking, touching or allocating; on a `Some` row it wakes
    /// and takes the row. Absent ids do nothing.
    pub fn set_low_bridge_tube_state(&mut self, id: u64, state: Option<LowBridgeTubeMovementState>) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        match state {
            Some(state) => {
                self.prepare_actor_edit(id, slot);
                self.cols.low_bridge_tube_state[slot] = Some(Box::new(state));
            }
            None => {
                if self.cols.low_bridge_tube_state[slot].is_none() {
                    return;
                }
                self.prepare_actor_edit(id, slot);
                let _ = self.cols.low_bridge_tube_state[slot].take();
            }
        }
    }
}
