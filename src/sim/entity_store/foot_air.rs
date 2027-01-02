// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The foot-air column: a Foot's retained tracker Cell, slot-notification
//! Cell and airborne-vector membership (`FootAirState`), kept in
//! `Columns.foot_air` beside the records, not in `Attachments`.
//! Presence is lazy: `None` until a producer's first write materialises
//! a `Box`, and an unstored row reads as `FootAirState::new(stable_id)`
//! (bucket `None`, enter order the stable id, both Cells
//! `NATIVE_NULL_CELL`). `insert` installs `None` and a load transfers
//! the wire's value by move through `put`.
//!
//! State is `Copy`, so effective reads return it by value and the
//! field readers fall back exactly as the former `GameEntity`
//! accessors did. Raw reads (`foot_air`, `foot_air_at`) return the
//! stored value only, for callers that must distinguish stored from
//! unstored. Reads never wake, allocate or touch the logs.
//!
//! Writers peek before `prepare_actor_edit`: a write that would leave
//! an unstored row at its default (`set_air_membership_from_store`
//! with no bucket and the stable id as enter order, `retain_air_tracker_cell`
//! with `NATIVE_NULL_CELL`) returns without waking or materialising,
//! preserving the former `foot_air_entity.rs` early returns.
//! `occupy_air_slot` follows the same unstored-default guard.
//! Test-only setters write the column directly, with no wake; the
//! spatial-membership setter also keeps the airborne index in step.

use super::{AirMembershipAuthority, EntitySlot, EntityStore};
use crate::sim::game_entity::foot_air_state::{FootAirState, NATIVE_NULL_CELL};

impl EntityStore {
    /// `stable_id`'s raw stored foot-air state. `None` when the id is
    /// absent or its row is unwritten. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn foot_air(&self, id: u64) -> Option<&FootAirState> {
        let index = self.slot(id)?;
        self.cols.foot_air[index].as_deref()
    }

    /// The raw stored foot-air state at a live `slot`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn foot_air_at(&self, slot: EntitySlot) -> Option<&FootAirState> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.foot_air[slot.index()].as_deref()
    }

    /// The foot-air row at a live `slot`, for the wire only;
    /// `GameEntityWireRef::from_parts` takes it through `as_deref`.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn foot_air_slot_at(&self, slot: EntitySlot) -> &Option<Box<FootAirState>> {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        &self.cols.foot_air[slot.index()]
    }

    /// `stable_id`'s effective foot-air state: the stored value, or
    /// `FootAirState::new(stable_id)` when its row is unwritten.
    /// Never wakes, allocates or touches the logs.
    #[inline]
    pub fn foot_air_value(&self, id: u64) -> FootAirState {
        self.foot_air(id)
            .copied()
            .unwrap_or_else(|| FootAirState::new(id))
    }

    /// The effective foot-air state at a live `slot`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn foot_air_value_at(&self, slot: EntitySlot) -> FootAirState {
        self.foot_air_at(slot)
            .copied()
            .unwrap_or_else(|| FootAirState::new(self.cols.slots.ids()[slot.index()]))
    }

    /// `stable_id`'s retained tracker Cell (`Foot+560`), `NATIVE_NULL_CELL`
    /// when unwritten. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn air_tracker_cell(&self, id: u64) -> (i16, i16) {
        self.foot_air_value(id).air_tracker_cell()
    }

    /// The retained tracker Cell at a live `slot`.
    #[inline]
    pub fn air_tracker_cell_at(&self, slot: EntitySlot) -> (i16, i16) {
        self.foot_air_value_at(slot).air_tracker_cell()
    }

    /// `stable_id`'s retained slot-notification Cell (`Foot+564`),
    /// `NATIVE_NULL_CELL` when unwritten. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn air_slot_cell(&self, id: u64) -> (i16, i16) {
        self.foot_air_value(id).air_slot_cell()
    }

    /// The retained slot-notification Cell at a live `slot`.
    #[inline]
    pub fn air_slot_cell_at(&self, slot: EntitySlot) -> (i16, i16) {
        self.foot_air_value_at(slot).air_slot_cell()
    }

    /// `stable_id`'s airborne-vector bucket, `None` when not tracked
    /// or unwritten. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn air_spatial_bucket(&self, id: u64) -> Option<u16> {
        self.foot_air_value(id).air_spatial_bucket()
    }

    /// The airborne-vector bucket at a live `slot`.
    #[inline]
    pub fn air_spatial_bucket_at(&self, slot: EntitySlot) -> Option<u16> {
        self.foot_air_value_at(slot).air_spatial_bucket()
    }

    /// `stable_id`'s airborne-vector enter order, the stable id when
    /// unwritten. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn air_spatial_enter_order(&self, id: u64) -> u64 {
        self.foot_air_value(id).air_spatial_enter_order()
    }

    /// The airborne-vector enter order at a live `slot`.
    #[inline]
    pub fn air_spatial_enter_order_at(&self, slot: EntitySlot) -> u64 {
        self.foot_air_value_at(slot).air_spatial_enter_order()
    }

    /// Write `stable_id`'s bucket and enter order, made only by
    /// [`EntityStore::set_air_membership`]. Peeks first: on an
    /// unwritten row with no bucket and the stable id as enter order
    /// it returns `false` without waking or materialising. Otherwise
    /// wakes through `prepare_actor_edit`, materialises if needed,
    /// and returns `true`.
    pub(crate) fn set_air_membership_from_store(
        &mut self,
        stable_id: u64,
        bucket: Option<u16>,
        enter_order: u64,
        _: AirMembershipAuthority,
    ) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        if self.cols.foot_air[slot].is_none() && bucket.is_none() && enter_order == stable_id {
            return false;
        }
        self.prepare_actor_edit(stable_id, slot);
        let stored = match &mut self.cols.foot_air[slot] {
            Some(stored) => stored,
            empty => {
                *empty = Some(Box::new(FootAirState::new(stable_id)));
                empty.as_mut().expect("just materialised")
            }
        };
        stored.track_airborne(bucket, enter_order);
        true
    }

    /// Retain `stable_id`'s tracker Cell (`Foot+560`). Peeks first:
    /// on an unwritten row with `NATIVE_NULL_CELL` it returns without
    /// waking or materialising. Otherwise wakes through
    /// `prepare_actor_edit`, materialises if needed, and writes.
    pub fn retain_air_tracker_cell(&mut self, stable_id: u64, cell: (i16, i16)) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        if self.cols.foot_air[slot].is_none() && cell == NATIVE_NULL_CELL {
            return;
        }
        self.prepare_actor_edit(stable_id, slot);
        let stored = match &mut self.cols.foot_air[slot] {
            Some(stored) => stored,
            empty => {
                *empty = Some(Box::new(FootAirState::new(stable_id)));
                empty.as_mut().expect("just materialised")
            }
        };
        stored.retain_tracker_cell(cell);
    }

    /// `stable_id`'s FootClass `LastMapCoords`, when recorded. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn last_map_coords(&self, id: u64) -> Option<(i16, i16)> {
        self.foot_air_value(id).last_map_coords()
    }

    /// Record `stable_id`'s FootClass `LastMapCoords`.
    pub fn set_last_map_coords(&mut self, stable_id: u64, cell: (i16, i16)) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        self.prepare_actor_edit(stable_id, slot);
        let stored = match &mut self.cols.foot_air[slot] {
            Some(stored) => stored,
            empty => {
                *empty = Some(Box::new(FootAirState::new(stable_id)));
                empty.as_mut().expect("just materialised")
            }
        };
        stored.set_last_map_coords(cell);
    }

    /// Occupy `stable_id`'s air slot Cell (`Foot+564`). Peeks first:
    /// on an unwritten row with `NATIVE_NULL_CELL` it returns without
    /// waking or materialising. Otherwise wakes through
    /// `prepare_actor_edit`, materialises if needed, and writes.
    pub fn occupy_air_slot(&mut self, stable_id: u64, cell: (i16, i16)) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        if self.cols.foot_air[slot].is_none() && cell == NATIVE_NULL_CELL {
            return;
        }
        self.prepare_actor_edit(stable_id, slot);
        let stored = match &mut self.cols.foot_air[slot] {
            Some(stored) => stored,
            empty => {
                *empty = Some(Box::new(FootAirState::new(stable_id)));
                empty.as_mut().expect("just materialised")
            }
        };
        stored.occupy_air_slot(cell);
    }

    /// Install `stable_id`'s airborne membership directly (fixtures
    /// only). No wake or touch-log note; the airborne index is kept
    /// in step with the column.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_air_spatial_membership_for_test(
        &mut self,
        stable_id: u64,
        bucket: Option<u16>,
        enter_order: u64,
    ) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        self.remove_airborne_entry(stable_id, slot);
        let stored = match &mut self.cols.foot_air[slot] {
            Some(stored) => stored,
            empty => {
                *empty = Some(Box::new(FootAirState::new(stable_id)));
                empty.as_mut().expect("just materialised")
            }
        };
        stored.track_airborne(bucket, enter_order);
        self.insert_airborne_entry(stable_id, bucket, enter_order);
    }

    /// Install `stable_id`'s tracker Cell directly (fixtures only).
    /// No wake or touch-log note.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_air_tracker_cell_for_test(&mut self, stable_id: u64, cell: (i16, i16)) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let stored = match &mut self.cols.foot_air[slot] {
            Some(stored) => stored,
            empty => {
                *empty = Some(Box::new(FootAirState::new(stable_id)));
                empty.as_mut().expect("just materialised")
            }
        };
        stored.retain_tracker_cell(cell);
    }

    /// Install `stable_id`'s slot Cell directly (fixtures only). No
    /// wake or touch-log note.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_air_slot_cell_for_test(&mut self, stable_id: u64, cell: (i16, i16)) {
        let Some(slot) = self.slot(stable_id) else {
            return;
        };
        let stored = match &mut self.cols.foot_air[slot] {
            Some(stored) => stored,
            empty => {
                *empty = Some(Box::new(FootAirState::new(stable_id)));
                empty.as_mut().expect("just materialised")
            }
        };
        stored.occupy_air_slot(cell);
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::{EntityStore, FootAirState, NATIVE_NULL_CELL};
    use crate::sim::game_entity_state::GameEntity;

    fn store_of(ids: &[u64]) -> EntityStore {
        let mut store = EntityStore::new();
        for id in ids {
            store.insert(GameEntity::test_default(*id, "MTNK", "Americans", 8, 8));
        }
        store
    }

    #[test]
    fn insert_installs_unstored_and_effective_reads_use_stable_id() {
        let store = store_of(&[7, 9]);
        assert_eq!(store.foot_air(7), None);
        assert_eq!(store.foot_air_value(7), FootAirState::new(7));
        assert_eq!(store.air_tracker_cell(7), NATIVE_NULL_CELL);
        assert_eq!(store.air_slot_cell(7), NATIVE_NULL_CELL);
        assert_eq!(store.air_spatial_bucket(7), None);
        assert_eq!(store.air_spatial_enter_order(7), 7);
        assert_eq!(store.air_spatial_enter_order(9), 9);
    }

    #[test]
    fn quiet_writes_do_not_materialise_and_non_default_writes_do() {
        let mut store = store_of(&[7]);
        store.set_air_membership(7, None, 7);
        assert_eq!(
            store.foot_air(7),
            None,
            "default membership stays unwritten"
        );
        store.retain_air_tracker_cell(7, NATIVE_NULL_CELL);
        assert_eq!(
            store.foot_air(7),
            None,
            "default tracker cell stays unwritten"
        );
        store.occupy_air_slot(7, NATIVE_NULL_CELL);
        assert_eq!(store.foot_air(7), None, "default slot cell stays unwritten");
        store.retain_air_tracker_cell(7, (3, 4));
        let stored = store
            .foot_air(7)
            .expect("a non-default tracker cell materialises");
        assert_eq!(stored.air_spatial_bucket(), None);
        assert_eq!(stored.air_spatial_enter_order(), 7);
        assert_eq!(stored.air_tracker_cell(), (3, 4));
        assert_eq!(stored.air_slot_cell(), NATIVE_NULL_CELL);
        store.set_air_membership(7, Some(12), 30);
        assert_eq!(store.air_spatial_bucket(7), Some(12));
        assert_eq!(store.air_spatial_enter_order(7), 30);
    }

    #[test]
    fn stored_default_write_stays_stored() {
        let mut store = store_of(&[7]);
        store.with_air_tracker_cell_for_test(7, (3, 4));
        assert!(store.foot_air(7).is_some());
        // A default write on a stored row still writes (the quiet
        // guard only covers unwritten rows).
        store.retain_air_tracker_cell(7, NATIVE_NULL_CELL);
        assert!(store.foot_air(7).is_some());
        assert_eq!(store.air_tracker_cell(7), NATIVE_NULL_CELL);
    }

    #[test]
    fn middle_row_remove_and_compact_keep_rows_aligned() {
        let mut store = store_of(&[1, 2, 3, 4]);
        store.with_air_spatial_membership_for_test(1, Some(11), 11);
        store.with_air_spatial_membership_for_test(3, Some(33), 33);
        store.with_air_tracker_cell_for_test(4, (4, 4));
        store.remove(2);
        store.compact();
        assert_eq!(store.foot_air_value(1).air_spatial_bucket(), Some(11));
        assert_eq!(store.foot_air_value(3).air_spatial_bucket(), Some(33));
        assert_eq!(store.air_tracker_cell(4), (4, 4));
        assert_eq!(store.foot_air(2), None);
    }

    #[test]
    fn wire_round_trip_preserves_stored_and_unstored_rows() {
        let mut store = store_of(&[1, 2]);
        store.set_air_membership(1, Some(5), 9);
        store.retain_air_tracker_cell(1, (6, 7));
        let bytes = crate::util::save_codec::serialize(&store).unwrap();
        let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
        let restored_state = restored.foot_air_value(1);
        assert_eq!(restored_state.air_spatial_bucket(), Some(5));
        assert_eq!(restored_state.air_spatial_enter_order(), 9);
        assert_eq!(restored_state.air_tracker_cell(), (6, 7));
        assert_eq!(restored_state.air_slot_cell(), NATIVE_NULL_CELL);
        assert_eq!(restored.foot_air(2), None);
        assert_eq!(
            crate::util::save_codec::serialize(&restored).unwrap(),
            bytes,
            "re-save is byte-identical"
        );
    }
}
