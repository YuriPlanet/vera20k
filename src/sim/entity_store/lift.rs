// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The Magnetron lift column: the swap/end latches and the holder/target
//! links of `LocomotorLift`, kept in `Columns.lift` beside the records, not
//! in `Attachments`. Presence is lazy: an unwritten row reads as the
//! default, and only a write materialises storage.
//!
//! Reads never wake, allocate or touch the logs. Every writer goes
//! through `prepare_actor_edit` first (wake + touch logs), then
//! materialises (`lift_mut`, `allow_end`, `start_swap`, `end_piggyback`)
//! or stored-peeks (`lift_stored_mut`, `drop_holder`, `drop_target`,
//! `end_lift`) — wake-then-peek, exactly as the old `get_mut` hand-out
//! did, so a no-op clear on an unwritten row still wakes. The two
//! link-setting writers (`lift_by`, `hold`) note the entity row for the
//! pointer-expiry index after the wake; the clears do not.

use super::{EntitySlot, EntityStore};
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::locomotor_lift_state::LocomotorLift;
use crate::util::sparse::{Sparse, SparseDefault};

/// What one `End_Piggyback` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PiggybackEnd {
    /// The stash became active again (`S_OK`); without one, `S_FALSE`.
    pub restored: bool,
    /// Jumpjet's END ended a Magnetron lift (`+0x6AD` or `+0x6AE` was up).
    pub lift_ended: bool,
}

impl EntityStore {
    /// `stable_id`'s lift, by value (the state is `Copy`): the shared
    /// default when the id is absent or its row is unwritten. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn lift(&self, id: u64) -> LocomotorLift {
        match self.slot(id) {
            Some(index) => *self.cols.lift[index],
            None => *LocomotorLift::sparse_default(),
        }
    }

    /// The lift at a live `slot`, by value. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn lift_at(&self, slot: EntitySlot) -> LocomotorLift {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        *self.cols.lift[slot.index()]
    }

    /// The `Sparse` row at a live `slot`, for the wire. Store-internal:
    /// `GameEntityWireRef::from_parts` takes the column value, not a
    /// dereferenced `LocomotorLift`.
    #[inline]
    pub(super) fn lift_sparse_at(&self, slot: EntitySlot) -> &Sparse<LocomotorLift> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.lift[slot.index()]
    }

    /// Whether `stable_id`'s lift has storage of its own. `false` when
    /// the id is absent. Never wakes or allocates.
    #[inline]
    pub fn lift_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.lift[index].is_stored())
    }

    /// Hand out `stable_id`'s lift for writing, materialising the row's
    /// storage on first write. Wakes and touches through
    /// `prepare_actor_edit`, as every mutable hand-out does. `None` when
    /// the id is absent (no wake).
    #[inline]
    pub fn lift_mut(&mut self, id: u64) -> Option<&mut LocomotorLift> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        Some(&mut *self.cols.lift[slot])
    }

    /// Hand out `stable_id`'s lift only when it is already stored,
    /// waking first and peeking second: a clear on an unwritten row
    /// wakes but allocates nothing. `None` when the id is absent (no
    /// wake) or the row is unwritten.
    #[inline]
    pub fn lift_stored_mut(&mut self, id: u64) -> Option<&mut LocomotorLift> {
        let slot = self.slot(id)?;
        self.prepare_actor_edit(id, slot);
        self.cols.lift[slot].stored_mut()
    }

    /// A Magnetron's beam lifts `id` (`+0x2B0`): wake, note the name,
    /// then materialise and set the holder. Absent ids do nothing.
    pub fn lift_by(&mut self, id: u64, holder: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if let Some(entity) = self.cols.entities[slot].as_mut() {
            let _ = entity.note_names();
        }
        (&mut *self.cols.lift[slot]).lift_by(holder);
    }

    /// The Magnetron holds `target` aloft (`+0x2AC`): wake, note the
    /// name, then materialise and set the target. Absent ids do
    /// nothing.
    pub fn hold(&mut self, id: u64, target: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if let Some(entity) = self.cols.entities[slot].as_mut() {
            let _ = entity.note_names();
        }
        (&mut *self.cols.lift[slot]).hold(target);
    }

    /// The holder lets go of `id` (`+0x2B0`): wake, then stored-peek
    /// only, so an unwritten row stays unwritten. Absent ids do
    /// nothing.
    pub fn drop_holder(&mut self, id: u64) {
        if let Some(lift) = self.lift_stored_mut(id) {
            lift.drop_holder();
        }
    }

    /// The Magnetron lets go of its target (`+0x2AC`): wake, then
    /// stored-peek only. Absent ids do nothing.
    pub fn drop_target(&mut self, id: u64) {
        if let Some(lift) = self.lift_stored_mut(id) {
            lift.drop_target();
        }
    }

    /// A Jumpjet touchdown's write (`+0x6AE`): wake, then materialise
    /// and raise the end latch. Absent ids do nothing.
    pub fn allow_end(&mut self, id: u64) {
        if let Some(lift) = self.lift_mut(id) {
            lift.allow_end();
        }
    }

    /// The lift swaps the object's locomotor (`+0x6AD`): wake, then
    /// materialise and raise the swap latch. Absent ids do nothing.
    pub fn start_swap(&mut self, id: u64) {
        if let Some(lift) = self.lift_mut(id) {
            lift.start_swap();
        }
    }

    /// End `id`'s lift alone: wake, then stored-peek and clear both
    /// latches, answering whether either was set. The caller gates on the
    /// active locomotor being a Jumpjet, as `End_Piggyback` does.
    /// Absent ids answer `false`.
    pub fn end_lift(&mut self, id: u64) -> bool {
        self.lift_stored_mut(id).is_some_and(|lift| lift.end())
    }

    /// `End_Piggyback` of the active class for `id`, its owner writes
    /// then the transfer of the object it suspended: one link of the
    /// chain. Drive's only transfers. Teleport's first clears the drop
    /// and warp credits (`+0x428`, `+0x42C`). Jumpjet's first ends a
    /// Magnetron lift (`+0x6AD`, `+0x6AE`) and then clears the credits.
    /// The caller has already evaluated its END gate, at its own
    /// required point in the callback sequence.
    ///
    /// One `prepare_actor_edit`, then `cols.entities[slot]` and
    /// `cols.lift[slot]` are borrowed disjointly as fields of
    /// `Columns`. The lift end is a stored-peek: an object whose lift
    /// has no storage of its own holds neither latch, so there is
    /// nothing to end and the answer is `false`. Absent ids answer
    /// `{ restored: false, lift_ended: false }` without waking.
    pub fn end_piggyback(&mut self, id: u64) -> PiggybackEnd {
        let Some(slot) = self.slot(id) else {
            return PiggybackEnd {
                restored: false,
                lift_ended: false,
            };
        };
        self.prepare_actor_edit(id, slot);
        let cols = &mut self.cols;
        let Some(entity) = cols.entities[slot].as_mut() else {
            return PiggybackEnd {
                restored: false,
                lift_ended: false,
            };
        };
        let lift_row = &mut cols.lift[slot];
        // `foot_coordinate_core::current_coordinate` projected the same
        // world Z; `ecs_world`'s movement subset has no `foot_coordinate`,
        // so read the Z projection directly.
        let physical_z =
            super::super::movement::ground_pose_state::object_world_z_leptons(entity, false, None);
        let Some(kind) = entity
            .locomotor
            .as_ref()
            .map(|locomotor| locomotor.active_kind())
        else {
            return PiggybackEnd {
                restored: false,
                lift_ended: false,
            };
        };
        let lift_ended = kind == LocomotorKind::Jumpjet
            && lift_row
                .stored_mut()
                .is_some_and(|lift| lift.end());
        if matches!(kind, LocomotorKind::Jumpjet | LocomotorKind::Teleport) {
            entity.seldom.drop_credit.forget();
        }
        let restored = entity
            .locomotor
            .as_mut()
            .is_some_and(|locomotor| locomotor.end_piggyback().is_some());
        if restored {
            // END transfers the controller without moving Object+9C.
            entity.position.put_z(physical_z);
        }
        PiggybackEnd {
            restored,
            lift_ended,
        }
    }

    /// Replace `id`'s lift row with `lift` (fixtures only; no
    /// production analogue). `false` when the id is absent. Does not
    /// wake or touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_lift_for_test(&mut self, id: u64, lift: LocomotorLift) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.lift[slot] = Sparse::from_value(lift);
        true
    }
}
