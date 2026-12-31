// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The spawn-owner column: a spawned child's `SpawnOwner`
//! (`TechnoClass+0x2D4`), kept in `Columns.spawn_owner_id` beside the
//! records, not in `Seldom`. The value is `Copy` and `#[serde(transparent)]`
//! over an `Option<u64>`, so `insert` installs `Default::default()` (owner
//! `None`) and a load transfers the wire's `save_order` slot value by move
//! through `put`.
//!
//! Reads never wake, allocate or touch the logs. Writers wake through
//! `prepare_actor_edit` before the write, like the `get_mut` hand-outs they
//! replace: `set_spawn_owner` and `forget_spawn_owner` (and its
//! status-paired form) also note the entity's names, as the two
//! `spawn_manager` writers did, so the pointer-expiry index re-reads the
//! child. `get_mut_with_spawn_owner` is the pointer-expiry paired
//! hand-out: one `prepare_actor_edit`, no `note_names`, so the expiry
//! forget happens inside the shared contact/passenger hand-out without
//! double-waking.

use super::{Columns, EntitySlot, EntityStore, GameEntity, HotStatus};
use crate::sim::spawn_manager_state::SpawnOwner;

impl EntityStore {
    /// `stable_id`'s spawn owner, by value. The `Default::default()` (owner
    /// `None`) when the id is absent or its row is unwritten. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn spawn_owner_id(&self, id: u64) -> SpawnOwner {
        match self.slot(id) {
            Some(index) => self.cols.spawn_owner_id[index],
            None => SpawnOwner::default(),
        }
    }

    /// The spawn owner at a live `slot`, by value. Never wakes, allocates
    /// or touches the logs.
    #[inline]
    pub fn spawn_owner_id_at(&self, slot: EntitySlot) -> SpawnOwner {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.spawn_owner_id[slot.index()]
    }

    /// Set `stable_id`'s spawn owner to `owner`, waking unconditionally
    /// through `prepare_actor_edit` and noting the entity's names, as
    /// `adopt_spawn`'s `get_mut` hand-out did. Absent ids do nothing.
    pub fn set_spawn_owner(&mut self, id: u64, owner: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        let Columns {
            entities, spawn_owner_id, ..
        } = &mut self.cols;
        if let Some(entity) = entities[slot].as_mut() {
            let _ = entity.note_names();
        }
        spawn_owner_id[slot].launched_by(owner);
    }

    /// Forget `stable_id`'s spawn owner, waking unconditionally through
    /// `prepare_actor_edit` and noting the entity's names, as
    /// `retire_child`'s hand-out did. Absent ids do nothing.
    pub fn forget_spawn_owner(&mut self, id: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        let Columns {
            entities, spawn_owner_id, ..
        } = &mut self.cols;
        if let Some(entity) = entities[slot].as_mut() {
            let _ = entity.note_names();
        }
        spawn_owner_id[slot].forget();
    }

    /// Forget `stable_id`'s spawn owner and return its packed status, in
    /// one `prepare_actor_edit` hand-out with the entity's names noted,
    /// as `retire_child`'s `get_mut_with_status` hand-out did. The caller
    /// computes what follows from the returned status and runs it after
    /// this borrow ends. `None` when the id is absent.
    pub fn forget_spawn_owner_with_status(&mut self, id: u64) -> Option<HotStatus> {
        let Some(slot) = self.slot(id) else {
            return None;
        };
        self.prepare_actor_edit(id, slot);
        let status = self.cols.hot.status(slot);
        let Columns {
            entities, spawn_owner_id, ..
        } = &mut self.cols;
        if let Some(entity) = entities[slot].as_mut() {
            let _ = entity.note_names();
        }
        spawn_owner_id[slot].forget();
        Some(status)
    }

    /// One hand-out of `stable_id`'s actor and its spawn-owner row, for
    /// the pointer-expiry path: a single `prepare_actor_edit` wakes once,
    /// and the caller forgets the owner inside the same borrow as the
    /// actor's other expiry clears. No `note_names`: the broadcast is
    /// rebuilding the expiry index. `None` when the id is absent.
    pub fn get_mut_with_spawn_owner(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut SpawnOwner)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities, spawn_owner_id, ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, &mut spawn_owner_id[slot]))
    }

    /// Install a fixture's spawn owner for `stable_id`, one hand-out via
    /// `prepare_actor_edit` with the entity's names noted, matching the
    /// `get_mut` + `set_for_test` wake count of the former fixture write.
    /// `false` when the id is absent.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spawn_owner_for_test(&mut self, id: u64, owner: Option<u64>) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.prepare_actor_edit(id, slot);
        let Columns {
            entities, spawn_owner_id, ..
        } = &mut self.cols;
        if let Some(entity) = entities[slot].as_mut() {
            let _ = entity.note_names();
        }
        match owner {
            Some(owner) => spawn_owner_id[slot].launched_by(owner),
            None => spawn_owner_id[slot].forget(),
        }
        true
    }
}
