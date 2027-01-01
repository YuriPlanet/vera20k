// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The mission-only column: Techno `+0x3D4` (`MissionOnly`), kept in
//! `Columns.mission_only` beside the records, not in `Seldom`.
//!
//! It is a dense value column. `false` is a real, always-present value:
//! `insert` installs `MissionOnly::default()` and a load transfers the
//! wire's value by move through `put`. Reads never wake, allocate or
//! touch the logs.
//!
//! `set_mission_only` goes through `prepare_actor_edit`
//! unconditionally, like the old `get_mut` hand-out, then writes the
//! row — a write that leaves the stored value still wakes. The
//! reveal writer pairs its actor and hot hand-out with the column row
//! in [`EntityStore::get_mut_with_hot_and_mission_only`], one
//! `prepare_actor_edit`, so the UnLimbo flag suffix and the tail
//! stay in the same hand-out.

use super::{Columns, EntitySlot, EntityStore, GameEntity, HotMut};
use crate::sim::aircraft::aircraft_state::MissionOnly;

impl EntityStore {
    /// `stable_id`'s mission-only state, `MissionOnly::default()`
    /// (`false`) when the id is absent. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn mission_only(&self, id: u64) -> MissionOnly {
        let Some(index) = self.slot(id) else {
            return MissionOnly::default();
        };
        self.cols.mission_only[index]
    }

    /// The mission-only state at a live `slot`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn mission_only_at(&self, slot: EntitySlot) -> MissionOnly {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.mission_only[slot.index()]
    }

    /// Replace `stable_id`'s mission-only state. `prepare_actor_edit`
    /// unconditionally (absent id: no wake, no-op), then the row
    /// write. Wakes even when the write leaves the stored value.
    pub fn set_mission_only(&mut self, id: u64, value: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.mission_only[slot].apply_is_a_loaner(value);
    }

    /// One hand-out of `stable_id`'s actor, its [`HotMut`] view and
    /// its mission-only row, for the reveal writer that touches all
    /// three: a single `prepare_actor_edit` wakes once. `None` when
    /// the id is absent (no wake).
    pub fn get_mut_with_hot_and_mission_only(
        &mut self,
        stable_id: u64,
    ) -> Option<(&mut GameEntity, HotMut<'_>, &mut MissionOnly)> {
        let slot = self.slot(stable_id)?;
        self.prepare_actor_edit(stable_id, slot);
        let Columns {
            entities,
            hot,
            mission_only,
            ..
        } = &mut self.cols;
        let actor = entities[slot].as_mut()?;
        Some((actor, hot.hot_mut(slot), &mut mission_only[slot]))
    }

    /// Replace `id`'s mission-only row (fixtures only; no production
    /// analogue). `false` when the id is absent. Does not wake or
    /// touch the logs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_mission_only_for_test(&mut self, id: u64, value: bool) -> bool {
        let Some(slot) = self.slot(id) else {
            return false;
        };
        self.cols.mission_only[slot].apply_is_a_loaner(value);
        true
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::EntityStore;
    use crate::sim::game_entity_state::GameEntity;

    fn store_of(ids: &[u64]) -> EntityStore {
        let mut store = EntityStore::new();
        for id in ids {
            store.insert(GameEntity::test_default(*id, "MTNK", "Americans", 8, 8));
        }
        store
    }

    #[test]
    fn insert_installs_default_and_reads_never_wake() {
        let mut store = store_of(&[7, 9]);
        assert!(!store.mission_only(7).get());
        assert!(!store.mission_only(9).get());
        assert!(!store.mission_only(42).get(), "absent ids read as default");
        let slot = store.slot_of(7).unwrap();
        assert!(!store.mission_only_at(slot).get());
        store.sleep_until(7, 50, 0);
        let hand_outs = store.hand_outs();
        assert!(!store.mission_only(7).get());
        assert!(!store.mission_only_at(slot).get());
        assert_eq!(store.hand_outs(), hand_outs, "reads hand nothing out");
        assert_eq!(store.sleeps_until(7), Some((50, 0)), "reads never wake");
    }

    #[test]
    fn set_wakes_ungated_clears_and_absent_is_noop() {
        let mut store = store_of(&[1, 2]);
        store.sleep_until(1, 50, 0);
        store.sleep_until(2, 50, 0);
        let hand_outs = store.hand_outs();
        // Writing the stored value still wakes.
        store.set_mission_only(1, false);
        assert_eq!(store.hand_outs(), hand_outs + 1, "write wakes");
        assert!(store.sleeps_until(1).is_none());
        store.set_mission_only(1, true);
        assert!(store.mission_only(1).get());
        // `apply_is_a_loaner` semantics: an explicit `no` clears.
        store.set_mission_only(1, false);
        assert!(!store.mission_only(1).get());
        // Absent ids wake nothing.
        let hand_outs = store.hand_outs();
        store.set_mission_only(42, true);
        assert_eq!(store.hand_outs(), hand_outs, "absent write wakes nothing");
        assert!(!store.contains(42));
    }

    #[test]
    fn paired_hand_out_wakes_once_and_can_clear() {
        let mut store = store_of(&[1]);
        store.sleep_until(1, 50, 0);
        let hand_outs = store.hand_outs();
        let Some((_entity, _hot, row)) = store.get_mut_with_hot_and_mission_only(1) else {
            panic!("live id hands out");
        };
        row.apply_is_a_loaner(true);
        assert_eq!(store.hand_outs(), hand_outs + 1, "paired hand-out wakes once");
        assert!(store.mission_only(1).get());
        assert!(store.sleeps_until(1).is_none());
        let hand_outs = store.hand_outs();
        let Some((_entity, _hot, row)) = store.get_mut_with_hot_and_mission_only(1) else {
            panic!("live id hands out");
        };
        row.apply_is_a_loaner(false);
        assert_eq!(store.hand_outs(), hand_outs + 1);
        assert!(!store.mission_only(1).get());
        let hand_outs = store.hand_outs();
        assert!(store.get_mut_with_hot_and_mission_only(42).is_none());
        assert_eq!(store.hand_outs(), hand_outs, "absent hand-out wakes nothing");
    }

    #[test]
    fn middle_row_remove_and_compact_keep_rows_aligned() {
        let mut store = store_of(&[1, 2, 3, 4]);
        assert!(store.set_mission_only_for_test(1, true));
        assert!(store.set_mission_only_for_test(3, true));
        store.set_defer_compaction(true);
        store.remove(2);
        store.set_defer_compaction(false);
        store.compact();
        assert!(store.mission_only(1).get());
        assert!(!store.mission_only(2).get(), "removed id reads as default");
        assert!(store.mission_only(3).get());
        assert!(!store.mission_only(4).get());
    }

    #[test]
    fn wire_round_trip_preserves_rows() {
        let mut store = store_of(&[1, 2]);
        assert!(store.set_mission_only_for_test(1, true));
        let bytes = crate::util::save_codec::serialize(&store).unwrap();
        let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(restored.mission_only(1).get());
        assert!(!restored.mission_only(2).get());
        assert_eq!(
            crate::util::save_codec::serialize(&restored).unwrap(),
            bytes,
            "re-save is byte-identical"
        );
    }
}
