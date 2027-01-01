// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The Ares secret-lab placed column: the BuildingExt `+0x50`
//! `SecretLab_Placed` flag, kept in `Columns.ares_secret_lab_placed`
//! beside the records, not in `AresPart`. It is a dense value column:
//! `false` is a real, always-present value, so `insert` installs it and
//! a load transfers the wire's value by move through `put`, exactly
//! like `berserk`.
//!
//! The flag is set-only: [`EntityStore::with_entity_and_ares_secret_lab_placed`]
//! is the one production hand-out, pairing the flag write with the
//! `secret_lab_fallback` write in a single `prepare_actor_edit`, so the
//! roll wakes exactly once. Reads never wake, allocate or touch the
//! logs. Writing the flag never touches `Seldom.ares`, so it never
//! materialises the `AresPart` box.

use super::{Columns, EntitySlot, EntityStore, GameEntity};

impl EntityStore {
    /// `stable_id`'s secret-lab placed flag. `false` when the id is
    /// absent. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn ares_secret_lab_placed(&self, id: u64) -> bool {
        match self.slot(id) {
            Some(index) => self.cols.ares_secret_lab_placed[index],
            None => false,
        }
    }

    /// The secret-lab placed flag at a live `slot`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn ares_secret_lab_placed_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.ares_secret_lab_placed[slot.index()]
    }

    /// One hand-out of `stable_id`'s actor and its secret-lab placed
    /// row, for the paired `secret_lab_fallback` and flag writes: a
    /// single `prepare_actor_edit` wakes once. `None` when the id is
    /// absent (no wake).
    pub fn with_entity_and_ares_secret_lab_placed(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut bool)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            ares_secret_lab_placed,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, &mut ares_secret_lab_placed[slot]))
    }
}
