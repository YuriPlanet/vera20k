// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The useless column: the Techno+3D0 latch `Mission_Harvest` sets and
//! clears on a no-ore miss and the repair depot reads, kept in
//! `Columns.useless` beside the records, not in `Seldom`. It is a dense
//! value column: `false` is a real value, so `insert` installs it and a
//! load transfers the wire's value by move through `put`, exactly like
//! the other dense columns.
//!
//! Reads never wake, allocate or touch the logs. An absent id reads as
//! `false`.
//!
//! The writer wakes first and unconditionally, through
//! `prepare_actor_edit`, exactly as the former `get_mut` hand-out did:
//! writing the value already stored still wakes, and an absent id is a
//! no-op with no wake. There is no peek or value-equality gate.

use super::{EntitySlot, EntityStore};

impl EntityStore {
    /// `stable_id`'s useless latch. `false` when the id is absent. Never
    /// wakes, allocates or touches the logs.
    #[inline]
    pub fn useless(&self, id: u64) -> bool {
        match self.slot(id) {
            Some(index) => self.cols.useless[index],
            None => false,
        }
    }

    /// The useless latch at a live `slot`. Never wakes, allocates or
    /// touches the logs.
    #[inline]
    pub fn useless_at(&self, slot: EntitySlot) -> bool {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.useless[slot.index()]
    }

    /// Write `stable_id`'s useless latch. Wakes unconditionally through
    /// `prepare_actor_edit`, even when the row already holds `useless`;
    /// an absent id is a no-op with no wake.
    pub fn set_useless(&mut self, id: u64, useless: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.useless[slot] = useless;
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
    fn insert_installs_false_and_absent_reads_false() {
        let store = store_of(&[7, 9]);
        assert!(!store.useless(7));
        assert!(!store.useless(9));
        assert!(!store.useless(42), "an absent id reads as false");
        let slot = store.slot_of(7).unwrap();
        assert!(!store.useless_at(slot));
    }

    #[test]
    fn set_useless_wakes_unconditionally_and_absent_id_is_a_noop() {
        let mut store = store_of(&[1, 2]);
        store.sleep_until(1, 50, 0);
        store.sleep_until(2, 50, 0);
        let hand_outs = store.hand_outs();
        // Reads never wake or hand out.
        assert!(!store.useless(1));
        assert!(!store.useless(42));
        assert_eq!(store.hand_outs(), hand_outs, "reads hand nothing out");
        assert_eq!(store.sleeps_until(1), Some((50, 0)), "reads never wake");
        // Writing the value already stored still wakes.
        store.set_useless(1, false);
        assert_eq!(store.hand_outs(), hand_outs + 1, "redundant write wakes");
        assert!(store.sleeps_until(1).is_none());
        store.set_useless(1, true);
        assert!(store.useless(1));
        assert_eq!(store.hand_outs(), hand_outs + 2);
        // Absent ids are no-ops.
        store.set_useless(42, true);
        assert_eq!(store.hand_outs(), hand_outs + 2, "absent id does nothing");
        assert!(!store.useless(42));
        assert_eq!(store.sleeps_until(2), Some((50, 0)), "other rows untouched");
    }

    #[test]
    fn middle_row_remove_and_compact_keep_rows_aligned() {
        let mut store = store_of(&[1, 2, 3, 4]);
        store.set_useless(1, true);
        store.set_useless(3, true);
        store.remove(2);
        store.compact();
        assert!(store.useless(1));
        assert!(store.useless(3));
        assert!(!store.useless(4));
        assert!(!store.useless(2), "the removed row reads as false");
    }

    #[test]
    fn wire_round_trip_preserves_useless() {
        let mut store = store_of(&[1, 2]);
        store.set_useless(1, true);
        let bytes = crate::util::save_codec::serialize(&store).unwrap();
        let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(restored.useless(1));
        assert!(!restored.useless(2));
        assert_eq!(
            crate::util::save_codec::serialize(&restored).unwrap(),
            bytes,
            "re-save is byte-identical"
        );
    }
}
