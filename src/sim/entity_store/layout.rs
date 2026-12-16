// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Row lifecycle. Loading and construction apply one placement to every
//! column, including the indexes readers need before the next tick.

use std::collections::BTreeMap;

use super::{Columns, EntityStore, GameEntity, HotRow, SleepCell};
use crate::sim::game_entity::{GameEntityWire, GameEntityWireRef};

impl Columns {
    fn reserve(&mut self, additional: usize) {
        self.slots.reserve(additional);
        self.entities.reserve(additional);
        self.owners.reserve(additional);
        self.categories.reserve(additional);
        self.has_animation.reserve(additional);
        self.sleep.reserve(additional);
        self.hot.reserve(additional);
    }

    /// The map key is authoritative for ordering even while loading a save
    /// that has yet to pass identity validation.
    fn put(&mut self, id: u64, entity: GameEntity, hot: HotRow, cell: SleepCell) -> (usize, bool) {
        let edit = self.slots.place(id);
        let i = edit.index();
        let mut changed_owner = false;
        if edit.reuses_row()
            && let Some(old) = &self.entities[i]
        {
            changed_owner = old.owner() != entity.owner();
            self.indexes.remove(id, old);
            self.animated_count -= usize::from(self.has_animation[i]);
        }
        self.indexes.add(id, &entity);
        let animated = u8::from(entity.animation.is_some());
        self.animated_count += usize::from(animated);
        edit.write(&mut self.has_animation, animated);
        edit.write(&mut self.owners, entity.owner());
        edit.write(&mut self.categories, entity.category());
        edit.write(&mut self.sleep, cell);
        self.hot.write(edit, hot);
        edit.write(&mut self.entities, Some(entity));
        (i, changed_owner)
    }
}

impl EntityStore {
    /// Insert or replace a constructed actor. The pointer-expiry index reads
    /// all its names, including any written before it entered this store.
    pub(crate) fn insert_with_hot(&mut self, mut entity: GameEntity, hot: HotRow) -> u64 {
        let id = entity.stable_id();
        let _ = entity.note_names();
        let stored = self.len();
        self.touched.note(id, stored);
        self.looks.note(id, stored);
        let (index, changed_owner) = self.cols.put(id, entity, hot, self.fresh_cell());
        if changed_owner {
            self.owner_changes = self.owner_changes.wrapping_add(1);
        }
        self.blocker_changes.mark(index);
        id
    }

    /// Remove one live actor. Leave its row in place until compaction.
    pub fn remove(&mut self, stable_id: u64) -> Option<GameEntity> {
        let slot = self.cols.slots.remove(stable_id)?;
        self.removals = self.removals.wrapping_add(1);
        self.wake_slot(slot);
        self.blocker_changes.mark(slot);
        let cols = &mut self.cols;
        let removed = cols.entities[slot]
            .take()
            .expect("a live slot has an entity");
        cols.indexes.remove(stable_id, &removed);
        cols.animated_count -= usize::from(std::mem::take(&mut cols.has_animation[slot]));
        self.touched.note(stable_id, cols.slots.len());
        if !self.defer_compaction {
            self.compact_if_needed();
        }
        Some(removed)
    }

    pub(crate) fn compact_if_needed(&mut self) {
        let rows = self.cols.slots.ids().len();
        let empty = rows - self.cols.slots.len();
        if empty >= 64 && empty >= rows.div_ceil(4) {
            self.compact();
        }
    }

    /// Copy the small parallel columns together. Retain the large records
    /// in place in the same order, avoiding full actor swaps.
    pub(super) fn compact(&mut self) {
        let cols = &mut self.cols;
        cols.slots.compact(|src, dest| {
            cols.owners[dest] = cols.owners[src];
            cols.categories[dest] = cols.categories[src];
            cols.has_animation[dest] = cols.has_animation[src];
            cols.sleep[dest] = cols.sleep[src];
            cols.hot.move_row(src, dest);
        });
        let kept = cols.slots.len();
        cols.entities.retain(Option::is_some);
        debug_assert_eq!(cols.entities.len(), kept);
        cols.owners.truncate(kept);
        cols.categories.truncate(kept);
        cols.has_animation.truncate(kept);
        cols.sleep.truncate(kept);
        cols.hot.truncate(kept);
    }
}

impl serde::Serialize for EntityStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        self.check_attached();
        let cols = &self.cols;
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for slot in cols.slots.live_indices() {
            let entity = cols.entities[slot]
                .as_ref()
                .expect("a live slot has an entity");
            let wire = GameEntityWireRef::from_parts(entity, cols.hot.row(slot));
            map.serialize_entry(&cols.slots.ids()[slot], &wire)?;
        }
        map.end()
    }
}

impl<'de> serde::Deserialize<'de> for EntityStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entities = BTreeMap::<u64, Box<GameEntityWire>>::deserialize(deserializer)?;
        let mut store = Self::new();
        store.cols.reserve(entities.len());
        for (id, wire) in entities {
            let (entity, hot) = wire.into_parts();
            store.cols.put(id, entity, hot, SleepCell::default());
        }
        Ok(store)
    }
}
