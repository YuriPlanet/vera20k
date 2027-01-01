// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The patrol-post column: a Foot's retained patrol post
//! (`PatrolPost`, Foot+5DC), kept in `Columns.patrol_post` beside the
//! records, not in `Seldom`. It is a dense value column: the default
//! (`None` cell) is a real value, `insert` installs it and a load
//! transfers the wire's value by move through `put`.
//!
//! Reads never wake, allocate or touch the logs. The state-0 writers
//! wake unconditionally through `prepare_actor_edit`, like the old
//! `get_mut` hand-outs. The state-1/2 return writers pair the actor's
//! archive clear and the mission's handler-state reset with the post
//! leave in one triple hand-out, one wake for all three writes.

use super::{Columns, EntitySlot, EntityStore, GameEntity};
use crate::map::cell_index::NativeCellIdentity;
use crate::sim::mission::MissionCom;
use crate::sim::world::foot_patrol_state::PatrolPost;

impl EntityStore {
    /// `stable_id`'s patrol post, `PatrolPost::default()` (no post)
    /// when the id is absent. Never wakes, allocates or touches the
    /// logs.
    #[inline]
    pub fn patrol_post(&self, id: u64) -> PatrolPost {
        let Some(index) = self.slot(id) else {
            return PatrolPost::default();
        };
        self.cols.patrol_post[index]
    }

    /// The patrol post at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn patrol_post_at(&self, slot: EntitySlot) -> PatrolPost {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.patrol_post[slot.index()]
    }

    /// Take post at `cell` for `stable_id`. Wakes unconditionally
    /// through `prepare_actor_edit` (absent id: no wake, no write),
    /// then takes the post, even when the stored value is unchanged.
    pub fn take_patrol_post(&mut self, id: u64, cell: NativeCellIdentity) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.patrol_post[slot].take_post(cell);
    }

    /// Leave the patrol post for `stable_id`. Wakes unconditionally
    /// through `prepare_actor_edit` (absent id: no wake, no write),
    /// then clears the post, even when no post was stored.
    pub fn leave_patrol_post(&mut self, id: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.patrol_post[slot].leave_post();
    }

    /// One hand-out of `stable_id`'s actor, its dense [`MissionCom`]
    /// column and its patrol-post row, for the patrol return writes
    /// (archive clear, post leave, handler-state reset): a single
    /// `prepare_actor_edit` wakes once for all three. `None` when
    /// the id is absent (no wake).
    pub fn get_mut_with_mission_and_patrol_post(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut MissionCom, &mut PatrolPost)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            hot,
            patrol_post,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, hot.mission_mut(slot), &mut patrol_post[slot]))
    }

    /// Replace `id`'s patrol post (fixtures only; no production
    /// analogue). `false` when the id is absent. Does not wake or
    /// touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_patrol_post_for_test(
        &mut self,
        id: u64,
        cell: Option<NativeCellIdentity>,
    ) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.patrol_post[slot].set_for_test(cell);
        true
    }
}
