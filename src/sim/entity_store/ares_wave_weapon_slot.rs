// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The Ares wave weapon slot column: Ares3.0 TechnoExt+8 `idxSlot_Wave`,
//! the BYTE weapon index of the last wave this object fired, kept in
//! `Columns.ares_wave_weapon_slot` beside the records, not in `AresPart`.
//! CreateWave writes it before the WaveClass constructor; the wave update
//! reads it for the owner's range test and GetFLH. It is never cleared:
//! the last-wave value persists.
//!
//! It is a dense value column. `0` is a real, always-present default
//! (stock games and never-fired objects), so `insert` installs `0` and a
//! load transfers the wire's value by move through `put`, exactly like
//! `berserk`. Reads never wake, allocate or touch the logs; an absent id
//! reads as `0`.
//!
//! The sole writer wakes unconditionally, like the old `get_mut`
//! hand-out in `commit_fired_wave`: `record_ares_wave_weapon_slot` makes
//! exactly one `prepare_actor_edit` before writing, even when the stored
//! value already equals the new one. An absent id is a no-op with no
//! wake. The `rules.ares()` gate and the fired-wave admission stay at
//! the caller.

use super::{EntitySlot, EntityStore};

impl EntityStore {
    /// `stable_id`'s Ares wave weapon slot, `0` when the id is absent.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn ares_wave_weapon_slot(&self, id: u64) -> u8 {
        let Some(index) = self.slot(id) else {
            return 0;
        };
        self.cols.ares_wave_weapon_slot[index]
    }

    /// The Ares wave weapon slot at a live `slot`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn ares_wave_weapon_slot_at(&self, slot: EntitySlot) -> u8 {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.ares_wave_weapon_slot[slot.index()]
    }

    /// Record `slot` as `stable_id`'s last fired wave weapon, waking
    /// unconditionally through `prepare_actor_edit` (absent id: no-op,
    /// no wake). Wakes even when the stored value already equals `slot`.
    pub fn record_ares_wave_weapon_slot(&mut self, id: u64, slot: u8) {
        let Some(index) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, index);
        self.cols.ares_wave_weapon_slot[index] = slot;
    }
}
