// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Movement keeps one set of blocker facts per entity slot. A write dirties
//! that slot once, even when the actor moved, turned and fired. No pointers
//! or stable IDs escape this journal. EntryFacts checks the layout generation
//! separately and never reads cached facts through a slot reassignment.

#[derive(Debug)]
pub(super) struct BlockerChanges {
    words: Vec<u64>,
    all: bool,
}

impl Default for BlockerChanges {
    fn default() -> Self {
        Self {
            words: Vec::new(),
            all: true,
        }
    }
}

impl BlockerChanges {
    #[inline]
    pub(super) fn mark(&mut self, index: usize) {
        if self.all {
            return;
        }
        let word = index / 64;
        if self.words.len() <= word {
            self.words.resize(word + 1, 0);
        }
        self.words[word] |= 1 << (index % 64);
    }

    pub(super) fn invalidate_all(&mut self) {
        self.words.clear();
        self.all = true;
    }

    pub(super) fn drain(&mut self, mut invalidate: impl FnMut(usize)) -> bool {
        if std::mem::take(&mut self.all) {
            return true;
        }
        for (word, mask) in self.words.iter_mut().enumerate() {
            let mut bits = std::mem::take(mask);
            while bits != 0 {
                invalidate(word * 64 + bits.trailing_zeros() as usize);
                bits &= bits - 1;
            }
        }
        false
    }
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use crate::sim::{
        entity_store::EntityStore, game_entity_state::GameEntity, intern::InternedId,
    };

    #[test]
    fn sparse_edits_are_consumed_once_or_superseded_by_rebuild() {
        let mut changes = BlockerChanges::default();
        assert!(changes.drain(|_| unreachable!()));
        for index in [125, 0, 27, 63, 64, 0, 125, 513] {
            changes.mark(index);
        }
        let mut seen = Vec::new();
        assert!(!changes.drain(|index| seen.push(index)));
        assert_eq!(seen, [0, 27, 63, 64, 125, 513]);
        assert!(!changes.drain(|_| unreachable!()));
        changes.mark(77);
        changes.invalidate_all();
        changes.mark(2);
        assert!(changes.drain(|_| unreachable!()));
        assert!(!changes.drain(|_| unreachable!()));
    }

    #[test]
    fn owner_replacement_removal_and_clone_invalidate_entry_facts() {
        let mut store = EntityStore::new();
        let actor = || GameEntity::test_default(22, "MTNK", "Americans", 5, 5);
        store.insert(actor());
        assert!(store.drain_blocker_changes(|_| unreachable!()));
        store.change_owner(22, InternedId::from_index(7));
        let mut slots = Vec::new();
        assert!(!store.drain_blocker_changes(|slot| slots.push(slot)));
        store.insert(actor());
        assert!(!store.drain_blocker_changes(|slot| slots.push(slot)));
        assert!(store.clone().drain_blocker_changes(|_| unreachable!()));
        store.remove(22);
        assert!(!store.drain_blocker_changes(|slot| slots.push(slot)));
        assert_eq!(slots, [0, 0, 0]);
        drop(store.values_mut());
        assert!(store.drain_blocker_changes(|_| unreachable!()));
    }
}
