// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The building loss index column: Building+53C, a signed index kept in
//! `Columns.building_loss_index` beside the records, not in
//! `Sparse<BuildingPart>`. It is a dense value column: `0` is a real
//! value (constructor zero), distinct from `-1` (sale suppression) and
//! from any country/house index, so `insert` installs the staged
//! value and a load transfers the wire's value through `put`, exactly
//! like `parasite`.
//!
//! Reads never wake, allocate or touch the logs. An absent id reads as
//! `0`, the constructor default.
//!
//! Writers wake unconditionally through `prepare_actor_edit`, then
//! write: every production hand-out woke before any `BuildingPart`
//! peek, so there is no peek gate and no value-equality skip.

use super::{EntitySlot, EntityStore, GameEntity, HotRow};

impl EntityStore {
    /// `stable_id`'s building loss index. `0` when the id is absent.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn building_loss_index(&self, id: u64) -> i32 {
        match self.slot(id) {
            Some(index) => self.cols.building_loss_index[index],
            None => 0,
        }
    }

    /// The building loss index at a live `slot`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn building_loss_index_at(&self, slot: EntitySlot) -> i32 {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.building_loss_index[slot.index()]
    }

    /// Building ReceiveDamage's nonnull source House index (44298B).
    /// Exactly one `prepare_actor_edit`; absent id is a no-op with no
    /// wake.
    pub fn record_building_damage_house_index(&mut self, id: u64, house_index: i32) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.building_loss_index[slot] = house_index;
    }

    /// The sale's accounting gate precedes its live destruction
    /// callbacks (44A1EF): write `-1` with exactly one
    /// `prepare_actor_edit`. Absent id is a no-op with no wake.
    pub fn suppress_building_sale_loss(&mut self, id: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.building_loss_index[slot] = -1;
    }

    /// Fixture write of `stable_id`'s loss index, waking exactly once
    /// through `prepare_actor_edit` like a production hand-out.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_loss_index_for_test(&mut self, id: u64, value: i32) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.building_loss_index[slot] = value;
    }

    /// Fixture insert with a staged loss index, delegating to the
    /// staged insert path so the value installs with the row, with no
    /// post-insert hand-out.
    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_with_building_loss_index_for_test(
        &mut self,
        entity: GameEntity,
        building_loss_index: i32,
    ) -> u64 {
        let hot = HotRow::constructed(entity.construction_frame_hint(), 100);
        self.insert_with_hot_and_voxel_recoil(
            entity,
            hot,
            None,
            None,
            crate::sim::combat::parasite_state::FootParasite::UNLINKED,
            building_loss_index,
        )
    }
}
