// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The voxel recoil column: a type's turret/barrel recoil, kept in
//! `Columns.voxel_recoil` beside the records, not in `Attachments`.
//! Presence is construction-only (`Some` from an enabled type, `None`
//! otherwise) and is installed with the row by `put`; nothing here
//! creates or clears it.
//!
//! Reads never wake, allocate or touch the logs. Fire/Phobos arms go
//! through `prepare_actor_edit` unconditionally (the caller admitted the
//! row, as the old `get_mut` hand-out did), then gate on `has_turret` and
//! `Some`. The per-frame update evaluates `is_moving` before any hand-out,
//! so an absent, `None` or at-rest row is neither woken nor touched.
//!
//! Techno's turret/barrel recoil (+3D8/+3F8) is copied from type controls by
//! InitManagers6F4277..6F42E3, armed after successful FireAt6FF0B7, and
//! advanced before ChargeTurret by Techno AI6FA4D1..6FA4FB.
//!
//! Recoil changes drawing only: no RNG, clock timer, detach, targeting or shot
//! coordinate consumer. It is saved for visual continuity and excluded from
//! simulation hashes, as is the neighboring turret animation frame. Use f32
//! presentation arithmetic; stock 8/3 travel differs from native x87 chop by
//! at most 0.00002 model units in the pinned histories (recoil.json). State and
//! countdown transitions match exactly. No gameplay math reads these values.

use super::{EntitySlot, EntityStore};
use crate::sim::game_entity::voxel_recoil_state::{Recoil, VoxelRecoil};

impl EntityStore {
    /// `stable_id`'s recoil fact: turret/barrel travel and whether either
    /// part is moving. `([0.0; 2], false)` when the id is absent or its
    /// row is `None`. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn voxel_recoil(&self, id: u64) -> ([f32; 2], bool) {
        match self.slot(id) {
            Some(index) => Self::fact_at_index(&self.cols.voxel_recoil[index]),
            None => ([0.0; 2], false),
        }
    }

    /// The recoil fact at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn voxel_recoil_at(&self, slot: EntitySlot) -> ([f32; 2], bool) {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        Self::fact_at_index(&self.cols.voxel_recoil[slot.index()])
    }

    /// Whether `stable_id` has a recoil row (`Some`). `false` when the id
    /// is absent. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn voxel_recoil_is_present(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| self.cols.voxel_recoil[index].is_some())
    }

    /// Whether either part of `stable_id`'s recoil is moving. `false`
    /// when the id is absent or its row is `None`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn voxel_recoil_moves(&self, id: u64) -> bool {
        self.slot(id)
            .is_some_and(|index| Self::moves_at_index(&self.cols.voxel_recoil[index]))
    }

    /// Whether either part of the recoil at a live `slot` is moving.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn voxel_recoil_moves_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        Self::moves_at_index(&self.cols.voxel_recoil[slot.index()])
    }

    /// The recoil row at a live `slot`, for the wire and sleep checks;
    /// `GameEntityWireRef::from_parts` takes it through `as_deref`.
    #[inline]
    pub fn voxel_recoil_slot_at(&self, slot: EntitySlot) -> &Option<Box<VoxelRecoil>> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.voxel_recoil[slot.index()]
    }

    fn fact_at_index(row: &Option<Box<VoxelRecoil>>) -> ([f32; 2], bool) {
        row.as_ref().map_or(([0.0; 2], false), |recoil| {
            (
                recoil.parts().each_ref().map(Recoil::travel),
                recoil.parts().iter().any(Recoil::is_moving),
            )
        })
    }

    fn moves_at_index(row: &Option<Box<VoxelRecoil>>) -> bool {
        row.as_ref()
            .is_some_and(|recoil| recoil.parts().iter().any(Recoil::is_moving))
    }

    /// Fire arm. `prepare_actor_edit` unconditionally (the caller
    /// admitted the row), then gate on `has_turret` and `Some`. No
    /// allocation, no presence creation. Absent ids do nothing.
    pub fn fire_voxel_recoil(&mut self, id: u64, has_turret: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if has_turret && let Some(recoil) = self.cols.voxel_recoil[slot].as_mut() {
            recoil.fire();
        }
    }

    /// Phobos arm: same unconditional wake, then `Recoil::record_phobos`
    /// (zero travel, then arm) when `has_turret` and `Some`.
    pub fn record_phobos_voxel_recoil(&mut self, id: u64, has_turret: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        if has_turret && let Some(recoil) = self.cols.voxel_recoil[slot].as_mut() {
            recoil.record_phobos();
        }
    }

    /// Wake an admitted row without arming recoil. The old `get_mut`
    /// hand-out in `arm_recoil`/`emp_shot_report` woke before evaluating
    /// `TurretRecoil.Suppress`, so a suppressed shot still touches/rest-wakes
    /// the firer; this preserves that while arming nothing.
    pub fn wake_voxel_recoil(&mut self, id: u64) {
        if let Some(slot) = self.slot(id) {
            self.prepare_actor_edit(id, slot);
        }
    }

    /// Advance a moving recoil by one frame and return `true`. Returns
    /// `false` (no wake, no touch) when the id is absent, its row is
    /// `None`, or both parts are at rest. Mirrors the old
    /// `get_mut_if(id, voxel_recoil_moves)` gate.
    pub fn update_voxel_recoil_if_moving(&mut self, id: u64) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        if !Self::moves_at_index(&self.cols.voxel_recoil[slot]) {
            return false;
        }
        self.prepare_actor_edit(id, slot);
        if let Some(recoil) = self.cols.voxel_recoil[slot].as_mut() {
            recoil.update();
        }
        true
    }
}

#[cfg(all(test, tests_sim_world))]
#[path = "voxel_recoil_tests.rs"]
mod tests;
