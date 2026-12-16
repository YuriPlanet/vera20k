// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Stable IDs determine row order. Handles are transient, including across
//! save and load. A store applies the same placement to all its columns.

use std::num::NonZeroU32;

use super::paged_index::PagedIndex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EntitySlot {
    index: u32,
    generation: NonZeroU32,
}

const _: () = assert!(size_of::<Option<EntitySlot>>() == 8);

impl EntitySlot {
    #[inline]
    pub const fn index(self) -> usize {
        self.index as usize
    }

    #[cfg(any(test, feature = "test-support"))]
    pub const fn generation(self) -> NonZeroU32 {
        self.generation
    }
}

/// A single change in row layout. Overwriting a tombstone uses its original row.
#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct Placement {
    index: usize,
    insert: bool,
}

impl Placement {
    pub fn index(self) -> usize {
        self.index
    }

    /// True for a live replacement or reuse of a removed row.
    pub fn reuses_row(self) -> bool {
        !self.insert
    }

    #[inline]
    pub fn write<T>(self, column: &mut Vec<T>, value: T) {
        if self.insert {
            column.insert(self.index, value);
        } else {
            column[self.index] = value;
        }
    }
}

/// Sorted row identities, including holes until compaction. Only live rows
/// have generations and an entry in the stable-ID index.
#[derive(Debug, Clone)]
pub struct Slots {
    ids: Vec<u64>,
    generations: Vec<Option<NonZeroU32>>,
    next: NonZeroU32,
    index: PagedIndex<EntitySlot>,
    focus: (u64, Option<EntitySlot>),
    version: u64,
}

impl Default for Slots {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            generations: Vec::new(),
            next: NonZeroU32::MIN,
            index: PagedIndex::default(),
            focus: (0, None),
            version: 0,
        }
    }
}

/// Only the slot directory knows which positions are occupied. An exact
/// length lets collectors reserve once even with holes at both ends.
struct LiveIndices<'a> {
    rows: std::iter::Enumerate<std::slice::Iter<'a, Option<NonZeroU32>>>,
    remaining: usize,
}

impl Iterator for LiveIndices<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        let (index, _) = self.rows.find(|(_, generation)| generation.is_some())?;
        self.remaining -= 1;
        Some(index)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl DoubleEndedIterator for LiveIndices<'_> {
    fn next_back(&mut self) -> Option<usize> {
        let (index, _) = self.rows.rfind(|(_, generation)| generation.is_some())?;
        self.remaining -= 1;
        Some(index)
    }
}

impl ExactSizeIterator for LiveIndices<'_> {}

impl Slots {
    pub fn reserve(&mut self, additional: usize) {
        self.ids.reserve(additional);
        self.generations.reserve(additional);
    }

    #[inline]
    pub fn ids(&self) -> &[u64] {
        &self.ids
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// A change can invalidate caches indexed by *position* across rows.
    /// Appending a new row and leaving a hole preserve existing positions.
    #[inline]
    pub fn version(&self) -> u64 {
        self.version
    }

    #[inline]
    pub fn matches(&self, slot: EntitySlot) -> bool {
        self.generations.get(slot.index()) == Some(&Some(slot.generation))
    }

    #[inline]
    pub fn at(&self, index: usize) -> Option<EntitySlot> {
        let generation = (*self.generations.get(index)?)?;
        Some(EntitySlot {
            index: index as u32,
            generation,
        })
    }

    pub fn live_indices(&self) -> impl ExactSizeIterator<Item = usize> + DoubleEndedIterator + '_ {
        LiveIndices {
            rows: self.generations.iter().enumerate(),
            remaining: self.len(),
        }
    }

    /// Keep a repeated lookup local for the duration of one object's turn.
    #[inline]
    pub fn focus(&mut self, id: u64, hint: Option<EntitySlot>) {
        if id != self.focus.0 {
            self.focus = (
                id,
                hint.filter(|&slot| self.matches(slot) && self.ids[slot.index()] == id)
                    .or_else(|| self.index.get(&id).copied()),
            );
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn focused_id(&self) -> u64 {
        self.focus.0
    }

    #[inline]
    pub fn get(&self, id: u64) -> Option<EntitySlot> {
        if self.focus.0 == id {
            debug_assert_eq!(self.focus.1, self.index.get(&id).copied());
            self.focus.1
        } else {
            self.index.get(&id).copied()
        }
    }

    /// Allocate a new generation even when the ID is already present.
    pub fn place(&mut self, id: u64) -> Placement {
        let end = self.ids.len();
        let placement = if self.ids.last().is_none_or(|&last| last < id) {
            Placement {
                index: end,
                insert: true,
            }
        } else {
            match self.ids.binary_search(&id) {
                Ok(index) => Placement {
                    index,
                    insert: false,
                },
                Err(index) => Placement {
                    index,
                    insert: true,
                },
            }
        };
        let index = placement.index;
        let generation = loop {
            let generation = self.next;
            self.next = generation.checked_add(1).unwrap_or(NonZeroU32::MIN);
            if self.generations.get(index) != Some(&Some(generation)) {
                break generation;
            }
        };
        placement.write(&mut self.ids, id);
        placement.write(&mut self.generations, Some(generation));
        if index != end {
            self.version = self.version.wrapping_add(1);
        }
        let last = if placement.insert {
            self.ids.len()
        } else {
            index + 1
        };
        self.reindex(index..last);
        placement
    }

    pub fn remove(&mut self, id: u64) -> Option<usize> {
        let index = self.index.remove(&id)?.index();
        self.generations[index] = None;
        if id == self.focus.0 {
            self.focus.1 = None;
        }
        Some(index)
    }

    /// Call `move_row(source, destination)` once per surviving row that
    /// moves, in ascending source order. Destinations precede their sources.
    pub fn compact(&mut self, mut move_row: impl FnMut(usize, usize)) {
        let Some(first) = self.generations.iter().position(Option::is_none) else {
            return;
        };
        let mut dest = first;
        for src in first + 1..self.ids.len() {
            if self.generations[src].is_some() {
                self.ids[dest] = self.ids[src];
                self.generations[dest] = self.generations[src];
                move_row(src, dest);
                dest += 1;
            }
        }
        debug_assert_eq!(dest, self.len());
        self.ids.truncate(dest);
        self.generations.truncate(dest);
        self.version = self.version.wrapping_add(1);
        self.reindex(first..dest);
    }

    fn reindex(&mut self, range: std::ops::Range<usize>) {
        for i in range {
            if let Some(slot) = self.at(i) {
                let id = self.ids[i];
                self.index.insert(id, slot);
                if id == self.focus.0 {
                    self.focus.1 = Some(slot);
                }
            }
        }
    }
}

#[cfg(all(test, tests_sim_storage))]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn exact_length_follows_mixed_direction_reads_across_holes() {
        let mut rows = Slots::default();
        for id in 0..10 {
            let _ = rows.place(id);
        }
        for id in [0, 2, 4, 5, 7, 9] {
            rows.remove(id);
        }
        let mut indices = rows.live_indices();
        assert_eq!(indices.len(), 4);
        assert_eq!(indices.next_back(), Some(8));
        assert_eq!(indices.next(), Some(1));
        assert_eq!(indices.len(), 2);
        assert_eq!(indices.next_back(), Some(6));
        assert_eq!(indices.next_back(), Some(3));
        assert_eq!(indices.len(), 0);
        assert_eq!(indices.next(), None);
        assert_eq!(indices.next_back(), None);
    }

    #[test]
    fn holes_moves_and_replacements_keep_all_columns_in_id_order() {
        let mut slots = Slots::default();
        let mut rows = Vec::new();
        let mut live = BTreeMap::new();
        let mut state = 31u32;
        for step in 0..4000 {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let id = match state % 37 {
                0 => u64::MAX,
                1 => 0,
                _ => u64::from(state >> 24),
            };
            let old = slots.get(id);
            if step % 3 == 0 {
                slots.focus(id, old);
            }
            if state & 1 == 0 {
                let index = slots.remove(id);
                assert_eq!(index.is_some(), live.remove(&id).is_some());
            } else {
                let edit = slots.place(id);
                edit.write(&mut rows, step);
                live.insert(id, step);
                assert_eq!(slots.get(id).unwrap().index(), edit.index());
            }
            if let Some(old) = old {
                assert!(!slots.matches(old));
            }
            if step % 53 == 0 {
                slots.compact(|src, dest| rows[dest] = rows[src]);
                rows.truncate(slots.len());
                assert_eq!(rows.len(), slots.ids().len());
            }
            assert_eq!(slots.len(), live.len());
            assert!(
                slots
                    .live_indices()
                    .map(|i| {
                        let id = slots.ids()[i];
                        assert_eq!(slots.get(id), slots.at(i));
                        (id, rows[i])
                    })
                    .eq(live.iter().map(|(&id, &v)| (id, v)))
            );
        }
    }

    #[test]
    fn replacing_after_generation_wrap_does_not_revive_the_old_handle() {
        let mut slots = Slots::default();
        slots.next = NonZeroU32::MAX;
        let _ = slots.place(9);
        let old = slots.get(9).unwrap();
        assert_eq!(slots.next, NonZeroU32::MIN);
        slots.next = old.generation();
        let _ = slots.place(9);
        assert!(!slots.matches(old));
        assert_eq!(slots.get(9).unwrap().generation(), NonZeroU32::MIN);
    }
}
