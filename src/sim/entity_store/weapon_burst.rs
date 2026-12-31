// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The weapon-burst column: the Techno+3B8 burst and +43C radial
//! launch indices of `combat::burst::WeaponBurst`, kept in
//! `Columns.weapon_burst` beside the records.
//!
//! A dense `Copy` value column: `Default::default()` is a real value.
//! `insert` installs it and a load transfers the wire's value by move
//! through `put`. Reads never wake, allocate or touch the logs; the
//! mutable hand-outs go through `prepare_actor_edit`, one wake each.
//! The radial writer gates on `is_object_alive` before handing out,
//! as `get_mut_if_object_alive` did.

use super::{EntitySlot, EntityStore};
use crate::sim::combat::burst::WeaponBurst;

impl EntityStore {
    /// `stable_id`'s weapon burst, `Default::default()` when the id is
    /// absent. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn weapon_burst(&self, id: u64) -> WeaponBurst {
        let Some(index) = self.slot(id) else {
            return WeaponBurst::default();
        };
        self.cols.weapon_burst[index]
    }

    /// The weapon burst at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn weapon_burst_at(&self, slot: EntitySlot) -> WeaponBurst {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.weapon_burst[slot.index()]
    }

    /// Lend `stable_id`'s weapon-burst row for writing, waking once
    /// through `prepare_actor_edit`. Absent ids return `None`.
    pub fn weapon_burst_mut(&mut self, stable_id: u64) -> Option<&mut WeaponBurst> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        Some(&mut self.cols.weapon_burst[slot])
    }

    /// Lend `stable_id`'s weapon-burst row only while its object is
    /// alive, gating on `is_object_alive` before `prepare_actor_edit`
    /// so a logically dead row wakes nothing.
    pub fn weapon_burst_mut_if_object_alive(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut WeaponBurst> {
        if !self.is_object_alive(stable_id) {
            return None;
        }
        self.weapon_burst_mut(stable_id)
    }

    /// Replace `id`'s weapon-burst row with `burst` (fixtures only).
    /// `false` when the id is absent. Does not wake or touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_weapon_burst_for_test(&mut self, id: u64, burst: WeaponBurst) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.weapon_burst[slot] = burst;
        true
    }
}
