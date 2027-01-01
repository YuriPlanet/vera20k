// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The building-entry column: a Foot's [`BuildingEntryLatches`]
//! (`+0x68F..+0x691`), kept in `Columns.building_entry` beside the
//! records, not on `Seldom`. It is a dense value column: all-`false`
//! is a real value, so `insert` installs `Default::default()` and a
//! load transfers the wire's value by move through `put`, exactly
//! like `berserk`.
//!
//! Reads never wake, allocate or touch the logs. An absent id reads
//! as all-`false`, as the old `Seldom` field read through a default
//! record would.
//!
//! Writers wake through `prepare_actor_edit`, once per hand-out,
//! exactly as the old `get_mut` / `get_mut_with_mission` hand-outs
//! did. The single setters wake even when the write changes nothing.
//! `get_mut_with_building_entry` pairs the actor with its latch row
//! for writers that read the actor and write the latch in one
//! hand-out, and `get_mut_with_mission_and_building_entry` triples
//! actor, mission and latch row for writers that also read or write
//! the mission. Splitting any of those into a separate setter would
//! wake twice.

use super::{Columns, EntitySlot, EntityStore, GameEntity};
use crate::sim::building_entry_state::BuildingEntryLatches;
use crate::sim::mission::MissionCom;

impl EntityStore {
    /// `stable_id`'s building-entry latches, by value. All-`false`
    /// when the id is absent. Never wakes, allocates or touches the
    /// logs.
    #[inline]
    pub fn building_entry(&self, id: u64) -> BuildingEntryLatches {
        match self.slot(id) {
            Some(index) => self.cols.building_entry[index],
            None => BuildingEntryLatches::default(),
        }
    }

    /// The building-entry latches at a live `slot`, by value. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn building_entry_at(&self, slot: EntitySlot) -> BuildingEntryLatches {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.building_entry[slot.index()]
    }

    /// Record the absorber seek's answer for `stable_id`. Wakes
    /// unconditionally through `prepare_actor_edit`. Absent ids do
    /// nothing.
    pub fn set_seek_absorber(&mut self, id: u64, found: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.building_entry[slot].seek_absorber(found);
    }

    /// Record the occupiable seek's answer for `stable_id`. Wakes
    /// unconditionally through `prepare_actor_edit`. Absent ids do
    /// nothing.
    pub fn set_seek_occupiable(&mut self, id: u64, found: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.building_entry[slot].seek_occupiable(found);
    }

    /// Record the nearest-occupiable seek's answer for `stable_id`.
    /// Wakes unconditionally through `prepare_actor_edit`. Absent
    /// ids do nothing.
    pub fn set_nearest_occupiable_seek(&mut self, id: u64, value: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.building_entry[slot].set_nearest_occupiable_seek(value);
    }

    /// Clear `stable_id`'s occupiable and nearest-occupiable seeks.
    /// Wakes unconditionally through `prepare_actor_edit`, even when
    /// the row is already all-`false`. Absent ids do nothing.
    pub fn clear_occupy_seeks(&mut self, id: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.building_entry[slot].clear_occupy_seeks();
    }

    /// Clear `stable_id`'s absorber seek. Wakes unconditionally
    /// through `prepare_actor_edit`. Absent ids do nothing.
    pub fn clear_absorber_seek(&mut self, id: u64) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.building_entry[slot].clear_absorber_seek();
    }

    /// One hand-out of `stable_id`'s actor and its building-entry
    /// latch row, for writers that read the actor and write the
    /// latch in one hand-out: a single `prepare_actor_edit` wakes
    /// once. `None` when the id is absent.
    pub fn get_mut_with_building_entry(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut BuildingEntryLatches)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            building_entry,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, &mut building_entry[slot]))
    }

    /// One hand-out of `stable_id`'s actor, its dense [`MissionCom`]
    /// column and its building-entry latch row: a single
    /// `prepare_actor_edit` wakes once. `None` when the id is
    /// absent.
    pub fn get_mut_with_mission_and_building_entry(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, &mut MissionCom, &mut BuildingEntryLatches)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            hot,
            building_entry,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, hot.mission_mut(slot), &mut building_entry[slot]))
    }

    /// Install `stable_id`'s building-entry latches directly
    /// (fixtures only). Does not wake or touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_building_entry_for_test(
        &mut self,
        id: u64,
        latches: BuildingEntryLatches,
    ) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.building_entry[slot] = latches;
        true
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::{BuildingEntryLatches, EntityStore};
    use crate::sim::game_entity_state::GameEntity;

    fn store_of(ids: &[u64]) -> EntityStore {
        let mut store = EntityStore::new();
        for id in ids {
            store.insert(GameEntity::test_default(*id, "MTNK", "Americans", 8, 8));
        }
        store
    }

    fn absorber_seek() -> BuildingEntryLatches {
        let mut latches = BuildingEntryLatches::default();
        latches.seek_absorber(true);
        latches
    }

    #[test]
    fn insert_installs_all_false_and_absent_reads_all_false() {
        let store = store_of(&[7, 9]);
        assert_eq!(store.building_entry(7), BuildingEntryLatches::default());
        assert!(!store.building_entry(7).seeking());
        assert_eq!(store.building_entry(9), BuildingEntryLatches::default());
        assert_eq!(store.building_entry(1234), BuildingEntryLatches::default());
    }

    #[test]
    fn middle_row_remove_and_compact_keep_rows_aligned() {
        let mut store = store_of(&[1, 2, 3, 4]);
        store.set_building_entry_for_test(1, absorber_seek());
        let mut occupiable = BuildingEntryLatches::default();
        occupiable.seek_occupiable(true);
        store.set_building_entry_for_test(3, occupiable);
        let mut nearest = BuildingEntryLatches::default();
        nearest.set_nearest_occupiable_seek(true);
        store.set_building_entry_for_test(4, nearest);
        store.remove(2);
        store.compact();
        assert!(store.building_entry(1).should_enter_absorber());
        assert!(store.building_entry(3).should_enter_occupiable());
        assert!(store.building_entry(4).should_enter_nearest_occupiable());
        assert_eq!(store.building_entry(2), BuildingEntryLatches::default());
    }

    #[test]
    fn wire_round_trip_preserves_latches() {
        let mut store = store_of(&[1, 2]);
        store.set_building_entry_for_test(1, absorber_seek());
        let bytes = crate::util::save_codec::serialize(&store).unwrap();
        let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(restored.building_entry(1).should_enter_absorber());
        assert_eq!(restored.building_entry(2), BuildingEntryLatches::default());
        assert_eq!(
            crate::util::save_codec::serialize(&restored).unwrap(),
            bytes,
            "re-save is byte-identical"
        );
    }
}
