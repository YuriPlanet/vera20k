// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Paged per-source sight cache indexed by entity stable ID.
//!
//! Replaces a flat `BTreeMap<(u64, InternedId), SightSource>` so per-arrival
//! sight refreshes perform O(1) page indexing with zero per-source heap
//! allocations for single-viewer games while preserving deterministic
//! `(id, viewer)` save order and state hashing.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize};

use super::SightSource;
use crate::sim::intern::InternedId;

const PAGE_BITS: u32 = 6;
const PAGE_LEN: usize = 1 << PAGE_BITS;
/// Cap the page directory at 2 MiB on 64-bit hosts (covers IDs up to 16M).
const PAGE_LIMIT: u64 = 1 << 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SightSourceSlot {
    viewer: InternedId,
    source: SightSource,
    /// Derived runtime flag: whether `(id, viewer)` may currently have an entry
    /// in `FogState::sight_admissions`. Never saved or hashed.
    has_admission: bool,
}

#[derive(Debug, Clone, Default)]
enum SourceSightEntry {
    #[default]
    Empty,
    /// Single-viewer fast path: inline with no heap allocation.
    One(SightSourceSlot),
    /// Multiple viewers, kept sorted ascending by `viewer` (`len() >= 2`).
    Many(Vec<SightSourceSlot>),
}

impl SourceSightEntry {
    #[inline]
    fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    #[inline]
    fn count(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::One(_) => 1,
            Self::Many(slots) => slots.len(),
        }
    }

    #[inline]
    fn get(&self, viewer: InternedId) -> Option<&SightSourceSlot> {
        match self {
            Self::Empty => None,
            Self::One(slot) => (slot.viewer == viewer).then_some(slot),
            Self::Many(slots) => slots
                .binary_search_by_key(&viewer, |slot| slot.viewer)
                .ok()
                .map(|index| &slots[index]),
        }
    }

    #[inline]
    fn get_mut(&mut self, viewer: InternedId) -> Option<&mut SightSourceSlot> {
        match self {
            Self::Empty => None,
            Self::One(slot) => (slot.viewer == viewer).then_some(slot),
            Self::Many(slots) => slots
                .binary_search_by_key(&viewer, |slot| slot.viewer)
                .ok()
                .map(|index| &mut slots[index]),
        }
    }

    /// Retain `source` for `viewer` unless an existing slot is already latched.
    /// Returns `(published, inserted_new_slot)`.
    #[inline]
    fn retain_if_unlatched(&mut self, viewer: InternedId, source: SightSource) -> (bool, bool) {
        match self {
            Self::Empty => {
                *self = Self::One(SightSourceSlot {
                    viewer,
                    source,
                    has_admission: false,
                });
                (true, true)
            }
            Self::One(existing) => {
                if existing.viewer == viewer {
                    if existing.source.latched {
                        return (false, false);
                    }
                    existing.source = source;
                    (true, false)
                } else {
                    let first = *existing;
                    let second = SightSourceSlot {
                        viewer,
                        source,
                        has_admission: false,
                    };
                    let slots = if first.viewer < viewer {
                        vec![first, second]
                    } else {
                        vec![second, first]
                    };
                    *self = Self::Many(slots);
                    (true, true)
                }
            }
            Self::Many(slots) => match slots.binary_search_by_key(&viewer, |slot| slot.viewer) {
                Ok(index) => {
                    if slots[index].source.latched {
                        return (false, false);
                    }
                    slots[index].source = source;
                    (true, false)
                }
                Err(index) => {
                    slots.insert(
                        index,
                        SightSourceSlot {
                            viewer,
                            source,
                            has_admission: false,
                        },
                    );
                    (true, true)
                }
            },
        }
    }

    /// Overwrite or insert `source` for `viewer` (used by the fused non-admitted
    /// refresh path). Returns `true` if a new viewer slot was inserted.
    #[inline]
    fn upsert_source(&mut self, viewer: InternedId, source: SightSource) -> bool {
        match self {
            Self::Empty => {
                *self = Self::One(SightSourceSlot {
                    viewer,
                    source,
                    has_admission: false,
                });
                true
            }
            Self::One(existing) => {
                if existing.viewer == viewer {
                    existing.source = source;
                    false
                } else {
                    let first = *existing;
                    let second = SightSourceSlot {
                        viewer,
                        source,
                        has_admission: false,
                    };
                    let slots = if first.viewer < viewer {
                        vec![first, second]
                    } else {
                        vec![second, first]
                    };
                    *self = Self::Many(slots);
                    true
                }
            }
            Self::Many(slots) => match slots.binary_search_by_key(&viewer, |slot| slot.viewer) {
                Ok(index) => {
                    slots[index].source = source;
                    false
                }
                Err(index) => {
                    slots.insert(
                        index,
                        SightSourceSlot {
                            viewer,
                            source,
                            has_admission: false,
                        },
                    );
                    true
                }
            },
        }
    }

    #[inline]
    fn can_fast_refresh_unadmitted(&self, owner: InternedId) -> bool {
        match self {
            Self::Empty => true,
            Self::One(slot) => {
                !slot.has_admission && (!slot.source.latched || slot.source.owner == owner)
            }
            Self::Many(slots) => slots
                .iter()
                .all(|slot| !slot.has_admission && (!slot.source.latched || slot.source.owner == owner)),
        }
    }

    #[inline]
    fn viewers(&self) -> SourceSightViewers<'_> {
        let inner = match self {
            Self::Empty => SourceSightViewersInner::Empty,
            Self::One(slot) => SourceSightViewersInner::One(Some(slot.viewer)),
            Self::Many(slots) => SourceSightViewersInner::Many(slots.iter()),
        };
        SourceSightViewers(inner)
    }

    #[inline]
    fn for_each_slot(&self, mut f: impl FnMut(&SightSourceSlot)) {
        match self {
            Self::Empty => {}
            Self::One(slot) => f(slot),
            Self::Many(slots) => {
                for slot in slots {
                    f(slot);
                }
            }
        }
    }
}

enum SourceSightViewersInner<'a> {
    Empty,
    One(Option<InternedId>),
    Many(std::slice::Iter<'a, SightSourceSlot>),
}

pub(super) struct SourceSightViewers<'a>(SourceSightViewersInner<'a>);

impl Iterator for SourceSightViewers<'_> {
    type Item = InternedId;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            SourceSightViewersInner::Empty => None,
            SourceSightViewersInner::One(viewer) => viewer.take(),
            SourceSightViewersInner::Many(iter) => iter.next().map(|slot| slot.viewer),
        }
    }
}

#[derive(Debug, Clone)]
struct SightPage {
    entries: [SourceSightEntry; PAGE_LEN],
    live: u8,
}

impl SightPage {
    fn new() -> Box<Self> {
        Box::new(Self {
            entries: std::array::from_fn(|_| SourceSightEntry::Empty),
            live: 0,
        })
    }
}

/// Paged store of per-client cached sight sources keyed by `(source_id, viewer)`.
#[derive(Debug, Clone, Default)]
pub(super) struct SightSourceTable {
    pages: Vec<Option<Box<SightPage>>>,
    /// Ordered fallback for very large stable IDs (`id >= PAGE_LIMIT << PAGE_BITS`).
    sparse: BTreeMap<u64, SourceSightEntry>,
    /// Total number of `(source_id, viewer)` pairs stored.
    len: usize,
}

impl SightSourceTable {
    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn clear(&mut self) {
        self.pages.clear();
        self.sparse.clear();
        self.len = 0;
    }

    #[inline]
    fn entry(&self, id: u64) -> Option<&SourceSightEntry> {
        let page = id >> PAGE_BITS;
        if page >= PAGE_LIMIT {
            return self.sparse.get(&id);
        }
        let block = self.pages.get(page as usize)?.as_ref()?;
        let entry = &block.entries[id as usize & (PAGE_LEN - 1)];
        (!entry.is_empty()).then_some(entry)
    }

    #[inline]
    fn entry_mut(&mut self, id: u64) -> Option<&mut SourceSightEntry> {
        let page = id >> PAGE_BITS;
        if page >= PAGE_LIMIT {
            return self.sparse.get_mut(&id);
        }
        let block = self.pages.get_mut(page as usize)?.as_mut()?;
        let entry = &mut block.entries[id as usize & (PAGE_LEN - 1)];
        (!entry.is_empty()).then_some(entry)
    }

    #[inline]
    fn entry_or_create(&mut self, id: u64) -> (&mut SourceSightEntry, Option<&mut u8>) {
        let page = id >> PAGE_BITS;
        if page >= PAGE_LIMIT {
            return (self.sparse.entry(id).or_default(), None);
        }
        let page = page as usize;
        if self.pages.len() <= page {
            self.pages.resize_with(page + 1, || None);
        }
        let block = self.pages[page].get_or_insert_with(SightPage::new);
        let entry = &mut block.entries[id as usize & (PAGE_LEN - 1)];
        (entry, Some(&mut block.live))
    }

    #[inline]
    pub(super) fn get(&self, id: u64, viewer: InternedId) -> Option<SightSource> {
        self.entry(id)?.get(viewer).map(|slot| slot.source)
    }

    #[inline]
    pub(super) fn has_admission(&self, id: u64, viewer: InternedId) -> bool {
        self.entry(id)
            .and_then(|entry| entry.get(viewer))
            .is_some_and(|slot| slot.has_admission)
    }

    /// Sets the derived `has_admission` flag for `(id, viewer)`. Returns `true`
    /// when `(id, viewer)` exists in this table.
    #[inline]
    pub(super) fn set_has_admission(&mut self, id: u64, viewer: InternedId, has: bool) -> bool {
        let Some(slot) = self.entry_mut(id).and_then(|entry| entry.get_mut(viewer)) else {
            return false;
        };
        slot.has_admission = has;
        true
    }

    /// Retain `source` for `(id, viewer)` unless already latched.
    /// Returns `(published, inserted_new_slot)`.
    #[inline]
    pub(super) fn retain_if_unlatched(
        &mut self,
        id: u64,
        viewer: InternedId,
        source: SightSource,
    ) -> (bool, bool) {
        let (entry, live) = self.entry_or_create(id);
        let was_empty = entry.is_empty();
        let (published, inserted) = entry.retain_if_unlatched(viewer, source);
        if inserted {
            if was_empty && let Some(live) = live {
                *live += 1;
            }
            self.len += 1;
        }
        (published, inserted)
    }

    /// Overwrite or insert `source` for `(id, viewer)` on the fused non-admitted
    /// refresh path. Returns `true` if a new viewer slot was inserted.
    #[inline]
    pub(super) fn upsert_source(
        &mut self,
        id: u64,
        viewer: InternedId,
        source: SightSource,
    ) -> bool {
        let (entry, live) = self.entry_or_create(id);
        let was_empty = entry.is_empty();
        let inserted = entry.upsert_source(viewer, source);
        if inserted {
            if was_empty && let Some(live) = live {
                *live += 1;
            }
            self.len += 1;
        }
        inserted
    }

    #[inline]
    pub(super) fn clear_latch(&mut self, id: u64, viewer: InternedId) -> Option<SightSource> {
        let slot = self.entry_mut(id)?.get_mut(viewer)?;
        if !slot.source.latched {
            return None;
        }
        slot.source.latched = false;
        Some(slot.source)
    }

    /// Whether every cached entry for `id` has no derived admission and (if
    /// latched) matches `owner`, so a non-admitted refresh can skip release.
    #[inline]
    pub(super) fn can_fast_refresh_unadmitted(&self, id: u64, owner: InternedId) -> bool {
        self.entry(id)
            .is_none_or(|entry| entry.can_fast_refresh_unadmitted(owner))
    }

    #[inline]
    pub(super) fn viewers(&self, id: u64) -> SourceSightViewers<'_> {
        self.entry(id)
            .map_or(SourceSightViewers(SourceSightViewersInner::Empty), SourceSightEntry::viewers)
    }

    pub(super) fn remove_source(&mut self, id: u64) -> bool {
        let page = id >> PAGE_BITS;
        if page >= PAGE_LIMIT {
            if let Some(removed) = self.sparse.remove(&id) {
                let mut had_admission = false;
                removed.for_each_slot(|slot| had_admission |= slot.has_admission);
                self.len -= removed.count();
                return had_admission;
            }
            return false;
        }
        let Some(page_slot) = self.pages.get_mut(page as usize) else {
            return false;
        };
        let Some(block) = page_slot.as_mut() else {
            return false;
        };
        let slot = &mut block.entries[id as usize & (PAGE_LEN - 1)];
        if slot.is_empty() {
            return false;
        }
        let removed = std::mem::take(slot);
        let mut had_admission = false;
        removed.for_each_slot(|slot| had_admission |= slot.has_admission);
        self.len -= removed.count();
        block.live -= 1;
        if block.live == 0 {
            *page_slot = None;
        }
        had_admission
    }

    pub(super) fn for_each_viewer(&self, mut f: impl FnMut(InternedId)) {
        for block in self.pages.iter().flatten() {
            for entry in &block.entries {
                entry.for_each_slot(|slot| f(slot.viewer));
            }
        }
        for entry in self.sparse.values() {
            entry.for_each_slot(|slot| f(slot.viewer));
        }
    }

    /// Visits every `((id, viewer), source)` pair in ascending `(id, viewer)` order.
    fn for_each_ordered(&self, mut f: impl FnMut((u64, InternedId), SightSource)) {
        for (page, block) in self.pages.iter().enumerate() {
            let Some(block) = block else { continue };
            let base = (page * PAGE_LEN) as u64;
            for (offset, entry) in block.entries.iter().enumerate() {
                if !entry.is_empty() {
                    let id = base + offset as u64;
                    entry.for_each_slot(|slot| f((id, slot.viewer), slot.source));
                }
            }
        }
        for (&id, entry) in &self.sparse {
            entry.for_each_slot(|slot| f((id, slot.viewer), slot.source));
        }
    }
}

impl Hash for SightSourceTable {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.len.hash(state);
        self.for_each_ordered(|key, source| {
            key.hash(state);
            source.hash(state);
        });
    }
}

impl Serialize for SightSourceTable {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len))?;
        let mut error: Option<S::Error> = None;
        self.for_each_ordered(|key, source| {
            if error.is_none()
                && let Err(err) = map.serialize_entry(&key, &source)
            {
                error = Some(err);
            }
        });
        if let Some(err) = error {
            return Err(err);
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for SightSourceTable {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = BTreeMap::<(u64, InternedId), SightSource>::deserialize(deserializer)?;
        let mut table = Self::default();
        for ((id, viewer), source) in raw {
            table.upsert_source(id, viewer, source);
        }
        Ok(table)
    }
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;

    fn source(owner: u32, rx: u16, ry: u16, radius: i32, latched: bool) -> SightSource {
        SightSource {
            latched,
            owner: InternedId::from_index(owner),
            origin: (rx, ry, 0),
            radius,
        }
    }

    #[test]
    fn roundtrip_and_hash_match_btreemap_across_pages_and_high_ids() {
        let mut table = SightSourceTable::default();
        let mut map = BTreeMap::new();
        let high = PAGE_LIMIT << PAGE_BITS;
        let samples = [
            (high + 9, 2, source(1, 10, 11, 5, true)),
            (1, 3, source(1, 2, 3, 6, true)),
            (1, 1, source(1, 2, 3, 6, false)),
            (64, 1, source(2, 4, 5, 7, true)),
            (63, 4, source(3, 6, 7, 8, true)),
            (u64::MAX, 0, source(4, 8, 9, 4, true)),
        ];
        for (id, viewer_idx, src) in samples {
            let viewer = InternedId::from_index(viewer_idx);
            table.upsert_source(id, viewer, src);
            map.insert((id, viewer), src);
        }
        assert_eq!(table.len(), map.len());
        assert_eq!(
            table.viewers(1).collect::<Vec<_>>(),
            vec![InternedId::from_index(1), InternedId::from_index(3)]
        );
        let map_bytes = crate::util::save_codec::serialize(&map).unwrap();
        let table_bytes = crate::util::save_codec::serialize(&table).unwrap();
        assert_eq!(table_bytes, map_bytes);
        let restored: SightSourceTable = crate::util::save_codec::deserialize(&table_bytes).unwrap();
        assert_eq!(restored.len(), map.len());
        for (&(id, viewer), &src) in &map {
            assert_eq!(restored.get(id, viewer), Some(src));
        }
        let mut h1 = crate::util::state_hasher::StateHasher::new();
        let mut h2 = crate::util::state_hasher::StateHasher::new();
        table.hash(&mut h1);
        map.hash(&mut h2);
        assert_eq!(h1.finish(), h2.finish());

        table.remove_source(1);
        map.retain(|&(id, _), _| id != 1);
        assert_eq!(table.len(), map.len());
        assert!(table.viewers(1).next().is_none());
    }

    #[test]
    fn unadmitted_fast_refresh_matches_clear_and_retain_and_respects_gates() {
        let owner_a = InternedId::from_index(10);
        let owner_b = InternedId::from_index(11);
        let viewers = [InternedId::from_index(1), InternedId::from_index(2)];

        let mut fast = super::super::FogState::new(32, 32);
        let mut slow = super::super::FogState::new(32, 32);

        for (step, (x, y, radius)) in [(5, 6, 4), (6, 6, 4), (7, 7, 6)].into_iter().enumerate() {
            assert!(fast.can_fast_refresh_unadmitted(42, owner_a), "step {step}");
            let geom = super::super::SightGeometry {
                owner: owner_a,
                origin: (x, y, 0),
                radius,
            };
            fast.fast_refresh_unadmitted_source_sight(42, &viewers, owner_a, geom);

            for &viewer in &viewers {
                slow.clear_source_sight_latch(42, viewer);
                assert!(slow.retain_source_sight(42, viewer, owner_a, geom));
            }

            let mut hf = crate::util::state_hasher::StateHasher::new();
            let mut hs = crate::util::state_hasher::StateHasher::new();
            fast.hash_sight(&mut hf);
            slow.hash_sight(&mut hs);
            assert_eq!(hf.finish(), hs.finish(), "step {step}");
        }

        // Changing owner on a latched source must fall back to the full release path.
        assert!(!fast.can_fast_refresh_unadmitted(42, owner_b));

        // Retaining an admission marks `has_admission`, forcing full release.
        let admission = super::super::SightAdmission {
            latched: true,
            owner: owner_a,
            origin: (7, 7, 0),
            radius: 6,
            cells: vec![(7, 7)],
        };
        fast.retain_sight_admission(42, viewers[0], admission, false);
        assert!(!fast.can_fast_refresh_unadmitted(42, owner_a));
        assert!(fast.abandon_sight_admission(42, viewers[0]).is_some());
        assert!(fast.can_fast_refresh_unadmitted(42, owner_a));
    }
}
