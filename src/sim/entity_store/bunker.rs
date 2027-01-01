// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The bunker column: both ends of the tank-bunker reciprocal link,
//! kept in `Columns.bunker` beside the records, not on `GameEntity`.
//! `docking::bunker_link` is the only production owner: every write
//! goes through [`EntityStore::get_mut_with_bunker`], so the
//! `install_in` + `assign_object_group(-1)` hand-out and the
//! `break_links_on_despawn` building-side pairing each wake once.
//!
//! Reads never wake, allocate or touch the logs. The paired
//! hand-out wakes unconditionally through `prepare_actor_edit`,
//! like the old `get_mut` hand-out, and returns the `Sparse` row
//! itself: a `DerefMut` write materialises storage even for a
//! no-op `leave_bunker()` / `release_occupant()` on an unwritten
//! row, exactly as it did on `GameEntity.bunker`. No peek-gated
//! clear exists here.
//!
//! `insert` installs `Sparse::EMPTY` and a load transfers the
//! wire's value by move through `put`; construction never
//! installs a `BunkerLinks` value.

use super::{Columns, EntitySlot, EntityStore, GameEntity, HotRow};
use crate::sim::combat::BerserkState;
use crate::sim::docking::bunker_link_state::BunkerLinks;
use crate::util::sparse::{Sparse, SparseDefault};

impl EntityStore {
    /// `stable_id`'s bunker links, the shared default when the id
    /// is absent or its row is unwritten. Never wakes, allocates
    /// or touches the logs.
    #[inline]
    pub fn bunker(&self, id: u64) -> &BunkerLinks {
        match self.slot(id) {
            Some(index) => &*self.cols.bunker[index],
            None => BunkerLinks::sparse_default(),
        }
    }

    /// The bunker links at a live `slot`. Never wakes, allocates
    /// or touches the logs.
    #[inline]
    pub fn bunker_at(&self, slot: EntitySlot) -> &BunkerLinks {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &*self.cols.bunker[slot.index()]
    }

    /// The `Sparse` bunker row at a live `slot`, for the wire.
    /// Store-internal: `GameEntityWireRef::from_parts` takes the
    /// column value, not a dereferenced `BunkerLinks`.
    #[inline]
    pub(super) fn bunker_sparse_at(&self, slot: EntitySlot) -> &Sparse<BunkerLinks> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.bunker[slot.index()]
    }

    /// Whether `stable_id`'s bunker links have storage of their
    /// own. `false` when the id is absent. Never wakes or
    /// allocates.
    #[inline]
    pub fn bunker_is_stored(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.bunker[index].is_stored())
    }

    /// One hand-out of `stable_id`'s actor and its bunker row:
    /// a single `prepare_actor_edit` wakes once, and the caller
    /// writes the link (and, for the unit install and the
    /// despawn building side, the actor field beside it) inside
    /// the same borrow. A separate `get_mut` call would
    /// double-wake and change the touch logs.
    pub fn get_mut_with_bunker(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut Sparse<BunkerLinks>)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            bunker,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, &mut bunker[slot]))
    }

    /// Insert or replace a fixture actor together with a staged
    /// bunker value, installed with the same row placement as
    /// every other column. `Sparse::from_value` stores the
    /// default without storage, so a default fixture row stays
    /// unwritten. Test builds only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_with_bunker_for_test(
        &mut self,
        mut entity: GameEntity,
        bunker: Sparse<BunkerLinks>,
    ) -> u64 {
        let hot = HotRow::constructed(entity.construction_frame_hint(), 100);
        let id = entity.stable_id();
        let _ = entity.note_names();
        let stored = self.len();
        self.touched.note(id, stored);
        self.looks.note(id, stored);
        let (index, changed_owner) = self.cols.put(
            id,
            entity,
            hot,
            Sparse::EMPTY,
            None,
            None,
            BerserkState::CALM,
            None,
            Sparse::EMPTY,
            None,
            Sparse::EMPTY,
            Sparse::from_value(*bunker),
            None,
        );
        if changed_owner {
            self.owner_changes = self.owner_changes.wrapping_add(1);
        }
        self.blocker_changes.mark(index);
        id
    }

    /// Hand out `stable_id`'s bunker links for writing through
    /// the paired hand-out: one `prepare_actor_edit`, and a
    /// `DerefMut` write on the returned value materialises the
    /// row's storage. Test builds only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn bunker_mut_for_test(&mut self, id: u64) -> Option<&mut BunkerLinks> {
        let (_, sparse) = self.get_mut_with_bunker(id)?;
        Some(&mut *sparse)
    }

}
