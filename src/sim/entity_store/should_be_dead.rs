// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The should-be-dead column: the Phobos `TechnoExt::ShouldBeDead`
//! verdict (`ShouldBeDead`), kept in `Columns.should_be_dead` beside
//! the records, not in `Seldom`. A dense value column: the unset
//! default (`set: false`) is a real value, and `insert` installs it
//! and a load transfers the wire's value by move through `put`.
//!
//! Reads never wake, allocate or touch the logs. The sole writer is
//! `set_should_be_dead`, which wakes exactly once through
//! `prepare_actor_edit` when called; the caller
//! (`check_auto_death_owner_change`) keeps the `value != already`
//! guard, so an unchanged value never hands the entity out and an
//! absent id never wakes.

use super::{EntitySlot, EntityStore};
use crate::sim::auto_death_state::ShouldBeDead;

impl EntityStore {
    /// `stable_id`'s should-be-dead verdict, the unset default when
    /// the id is absent. Never wakes, allocates or touches the logs.
    #[inline]
    pub fn should_be_dead(&self, id: u64) -> ShouldBeDead {
        let Some(index) = self.slot(id) else {
            return ShouldBeDead::default();
        };
        self.cols.should_be_dead[index]
    }

    /// The should-be-dead verdict at a live `slot`. Never wakes,
    /// allocates or touches the logs.
    #[inline]
    pub fn should_be_dead_at(&self, slot: EntitySlot) -> ShouldBeDead {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.should_be_dead[slot.index()]
    }

    /// Record `stable_id`'s owner-change verdict. Wakes through
    /// `prepare_actor_edit` once, unconditionally when called; the
    /// caller's change guard decides whether it is called at all.
    /// Absent ids do nothing and wake nothing.
    pub fn set_should_be_dead(&mut self, id: u64, dies: bool) {
        let Some(slot) = self.slot(id) else {
            return;
        };
        self.prepare_actor_edit(id, slot);
        self.cols.should_be_dead[slot].record_owner_change(dies);
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::{EntityStore, ShouldBeDead};
    use crate::sim::game_entity_state::GameEntity;

    fn store_of(ids: &[u64]) -> EntityStore {
        let mut store = EntityStore::new();
        for id in ids {
            store.insert(GameEntity::test_default(*id, "MTNK", "Americans", 8, 8));
        }
        store
    }

    #[test]
    fn insert_installs_the_unset_default() {
        let store = store_of(&[7, 9]);
        assert_eq!(store.should_be_dead(7), ShouldBeDead::default());
        assert!(!store.should_be_dead(7).is_set());
        assert_eq!(store.should_be_dead(9), ShouldBeDead::default());
        // Absent ids read as the unset default.
        assert_eq!(store.should_be_dead(42), ShouldBeDead::default());
        let slot = store.slot_of(7).expect("a live slot");
        assert_eq!(store.should_be_dead_at(slot), ShouldBeDead::default());
    }

    #[test]
    fn set_should_be_dead_records_the_verdict() {
        let mut store = store_of(&[7]);
        store.set_should_be_dead(7, true);
        assert!(store.should_be_dead(7).is_set());
        store.set_should_be_dead(7, false);
        assert!(!store.should_be_dead(7).is_set());
        // Absent ids are a no-op.
        store.set_should_be_dead(42, true);
        assert_eq!(store.should_be_dead(42), ShouldBeDead::default());
    }

    #[test]
    fn reads_never_wake_and_a_called_write_wakes_exactly_once() {
        let mut store = store_of(&[7]);
        let before = store.hand_outs();
        let _ = store.should_be_dead(7);
        let slot = store.slot_of(7).expect("a live slot");
        let _ = store.should_be_dead_at(slot);
        assert_eq!(store.hand_outs(), before, "reads hand nothing out");
        store.set_should_be_dead(7, true);
        assert_eq!(store.hand_outs(), before + 1, "a called write wakes once");
        store.set_should_be_dead(42, true);
        assert_eq!(store.hand_outs(), before + 1, "absent ids wake nothing");
    }

    #[test]
    fn middle_row_remove_and_compact_keep_rows_aligned() {
        let mut store = store_of(&[1, 2, 3, 4]);
        store.set_should_be_dead(1, true);
        store.set_should_be_dead(3, true);
        store.remove(2);
        store.compact();
        assert!(store.should_be_dead(1).is_set());
        assert!(!store.should_be_dead(2).is_set());
        assert!(store.should_be_dead(3).is_set());
        assert!(!store.should_be_dead(4).is_set());
    }

    #[test]
    fn remove_resets_a_written_row() {
        let mut store = store_of(&[1, 2]);
        store.set_should_be_dead(1, true);
        // A deferred hole must not resurrect a set flag.
        store.set_defer_compaction(true);
        store.remove(1);
        // The deferred hole's row itself is reset, not just unreadable
        // through the absent id.
        assert_eq!(store.cols.should_be_dead[0], ShouldBeDead::default());
        assert_eq!(store.should_be_dead(1), ShouldBeDead::default());
        store.compact();
        assert_eq!(store.should_be_dead(2), ShouldBeDead::default());
    }

    #[test]
    fn wire_round_trip_preserves_the_verdict() {
        let mut store = store_of(&[1, 2]);
        store.set_should_be_dead(1, true);
        let bytes = crate::util::save_codec::serialize(&store).unwrap();
        let restored: EntityStore = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(restored.should_be_dead(1).is_set());
        assert!(!restored.should_be_dead(2).is_set());
        assert_eq!(
            crate::util::save_codec::serialize(&restored).unwrap(),
            bytes,
            "re-save is byte-identical"
        );
    }
}
