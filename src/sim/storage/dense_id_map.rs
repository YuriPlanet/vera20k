// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! One sorted ID column beside an optional value column. Maps can compact
//! automatically. The entity store uses generations as the value column
//! and explicitly schedules compaction for all its other components.

use super::paged_index::PagedIndex;
use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::num::NonZeroU32;
use std::{fmt, hash::Hash};

/// A single change in row layout. Overwriting a tombstone uses its original row.
#[derive(Clone, Copy, Debug)]
#[must_use]
pub struct Placement {
    index: usize,
    insert: bool,
}

impl Placement {
    fn for_id(ids: &[u64], id: u64) -> Self {
        if ids.last().is_none_or(|&last| last < id) {
            return Self {
                index: ids.len(),
                insert: true,
            };
        }
        match ids.binary_search(&id) {
            Ok(index) => Self {
                index,
                insert: false,
            },
            Err(index) => Self {
                index,
                insert: true,
            },
        }
    }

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

/// Keys include vacant positions until compaction. The lookup contains
/// only live IDs. One-based row numbers leave zero available for a hole.
#[derive(Clone)]
pub struct DenseIdMap<V> {
    ids: Vec<u64>,
    values: Vec<Option<V>>,
    index: PagedIndex<NonZeroU32>,
}

fn row_number(row: usize) -> NonZeroU32 {
    u32::try_from(row + 1)
        .ok()
        .and_then(NonZeroU32::new)
        .expect("row number fits u32")
}

impl<V> Default for DenseIdMap<V> {
    fn default() -> Self {
        Self::with_capacity(0)
    }
}

impl<V> DenseIdMap<V> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(cap: usize) -> Self {
        Self {
            ids: Vec::with_capacity(cap),
            values: Vec::with_capacity(cap),
            index: PagedIndex::default(),
        }
    }

    pub(super) fn reserve(&mut self, additional: usize) {
        self.ids.reserve(additional);
        self.values.reserve(additional);
    }

    pub(super) fn row_ids(&self) -> &[u64] {
        &self.ids
    }

    pub(super) fn rows(&self) -> &[Option<V>] {
        &self.values
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.values.clear();
        self.index.clear();
    }

    #[inline]
    pub fn contains_key(&self, id: &u64) -> bool {
        self.index.contains_key(id)
    }

    #[inline]
    pub(super) fn position(&self, id: &u64) -> Option<usize> {
        Some(self.index.get(id)?.get() as usize - 1)
    }

    #[inline]
    pub fn get(&self, id: &u64) -> Option<&V> {
        self.values[self.position(id)?].as_ref()
    }

    #[inline]
    pub fn get_mut(&mut self, id: &u64) -> Option<&mut V> {
        let row = self.position(id)?;
        self.values[row].as_mut()
    }

    /// The caller can inspect the previous occupant of the physical row.
    /// This includes the occupant about to shift on an out-of-order insert.
    pub(super) fn insert_with(
        &mut self,
        id: u64,
        make: impl FnOnce(Option<&V>) -> V,
    ) -> (Placement, Option<V>) {
        let edit = Placement::for_id(&self.ids, id);
        let row = edit.index();
        let value = make(self.values.get(row).and_then(Option::as_ref));
        let old = if edit.insert {
            self.ids.insert(row, id);
            self.values.insert(row, Some(value));
            for i in row + 1..self.ids.len() {
                if self.values[i].is_some() {
                    self.index.insert(self.ids[i], row_number(i));
                }
            }
            None
        } else {
            self.values[row].replace(value)
        };
        self.index.insert(id, row_number(row));
        (edit, old)
    }

    pub fn insert(&mut self, id: u64, value: V) -> Option<V> {
        self.insert_with(id, |_| value).1
    }

    /// Leave the hole in place until the owner can move every component.
    pub(super) fn take(&mut self, id: &u64) -> Option<(usize, V)> {
        let row = self.index.remove(id)?.get() as usize - 1;
        Some((
            row,
            self.values[row]
                .take()
                .expect("only live rows have an index"),
        ))
    }

    pub fn remove(&mut self, id: &u64) -> Option<V> {
        let (_, value) = self.take(id)?;
        if self.is_empty() {
            self.ids.clear();
            self.values.clear();
        } else if self.ids.len() >= 64 && self.len() * 2 <= self.ids.len() {
            self.compact();
        }
        Some(value)
    }

    pub fn compact(&mut self) {
        self.compact_with(|_, _| {});
    }

    /// Move each retained row after the first gap exactly once.
    pub(super) fn compact_with(&mut self, mut moved: impl FnMut(usize, usize)) -> bool {
        if self.ids.len() == self.len() {
            return false;
        }
        let mut dest = self
            .values
            .iter()
            .position(Option::is_none)
            .expect("a hole");
        for src in dest + 1..self.ids.len() {
            if self.values[src].is_some() {
                let id = self.ids[src];
                self.ids[dest] = id;
                self.values[dest] = self.values[src].take();
                self.index.insert(id, row_number(dest));
                moved(src, dest);
                dest += 1;
            }
        }
        debug_assert_eq!(dest, self.len());
        self.ids.truncate(dest);
        self.values.truncate(dest);
        true
    }

    /// Live `(id, &value)` pairs in ascending ID order.
    #[inline]
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&u64, &V)> {
        self.ids
            .iter()
            .zip(self.values.iter())
            .filter_map(|(id, val)| val.as_ref().map(|v| (id, v)))
    }

    /// Live `(id, &mut value)` pairs in ascending ID order.
    #[inline]
    pub fn iter_mut(&mut self) -> impl DoubleEndedIterator<Item = (&u64, &mut V)> {
        self.ids
            .iter()
            .zip(self.values.iter_mut())
            .filter_map(|(id, val)| val.as_mut().map(|v| (id, v)))
    }

    /// Disjoint runs for in-place updates. Workers see only live rows and
    /// cannot change keys, resurrect tombstones or invalidate the index.
    /// Each run covers at most `size` slots, including any tombstones.
    pub fn live_chunks_mut(
        &mut self,
        size: usize,
    ) -> impl ExactSizeIterator<Item = impl Iterator<Item = (u64, &mut V)>> {
        self.ids
            .chunks(size)
            .zip(self.values.chunks_mut(size))
            .map(|(ids, values)| {
                ids.iter()
                    .zip(values)
                    .filter_map(|(&id, value)| Some((id, value.as_mut()?)))
            })
    }

    /// Live `&value` references in ascending ID order.
    #[inline]
    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> {
        self.values.iter().filter_map(Option::as_ref)
    }

    /// Live `&mut value` references in ascending ID order.
    #[inline]
    pub fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = &mut V> {
        self.values.iter_mut().filter_map(Option::as_mut)
    }

    /// Live keys in ascending ID order.
    #[inline]
    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &u64> {
        self.ids
            .iter()
            .zip(self.values.iter())
            .filter_map(|(id, val)| val.is_some().then_some(id))
    }

    /// The `index`-th live key in ascending order. O(1) when dense.
    #[inline]
    pub fn nth_key(&self, index: usize) -> Option<u64> {
        if index >= self.len() {
            return None;
        }
        if self.len() == self.ids.len() {
            return Some(self.ids[index]);
        }
        self.keys().nth(index).copied()
    }

    /// Live keys strictly after `after` (or from start if `None`) and strictly
    /// below `end`, in ascending order.
    #[inline]
    pub fn range_keys_after(
        &self,
        after: Option<u64>,
        end: u64,
    ) -> impl Iterator<Item = u64> + '_ {
        let start = after.map_or(0, |a| self.ids.partition_point(|&id| id <= a));
        let stop = self.ids.partition_point(|&id| id < end);
        let slice_start = start.min(stop);
        self.ids[slice_start..stop]
            .iter()
            .zip(&self.values[slice_start..stop])
            .filter_map(|(&id, val)| val.is_some().then_some(id))
    }
}

impl<V> std::ops::Index<&u64> for DenseIdMap<V> {
    type Output = V;

    fn index(&self, id: &u64) -> &V {
        self.get(id).expect("id absent from the map")
    }
}

/// Keep the same ordered live entries and length as the saved map.
impl<V: Hash> Hash for DenseIdMap<V> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.len().hash(state);
        for (id, value) in self.iter() {
            id.hash(state);
            value.hash(state);
        }
    }
}

impl<V: PartialEq> PartialEq for DenseIdMap<V> {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        self.iter().eq(other.iter())
    }
}

impl<V: Eq> Eq for DenseIdMap<V> {}

impl<V: fmt::Debug> fmt::Debug for DenseIdMap<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<V: Serialize> Serialize for DenseIdMap<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for (k, v) in self.iter() {
            map.serialize_entry(k, v)?;
        }
        map.end()
    }
}

impl<'de, V: Deserialize<'de>> Deserialize<'de> for DenseIdMap<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DenseIdMapVisitor<V>(std::marker::PhantomData<V>);

        impl<'de, V: Deserialize<'de>> Visitor<'de> for DenseIdMapVisitor<V> {
            type Value = DenseIdMap<V>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a map keyed by u64")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut access: M) -> Result<Self::Value, M::Error> {
                let elem_size = std::mem::size_of::<(u64, Option<V>)>().max(1);
                let cap = access.size_hint().unwrap_or(0).min(4096 / elem_size);
                let mut map = DenseIdMap::with_capacity(cap);
                while let Some((k, v)) = access.next_entry::<u64, V>()? {
                    map.insert(k, v);
                }
                Ok(map)
            }
        }

        deserializer.deserialize_map(DenseIdMapVisitor(std::marker::PhantomData))
    }
}

#[cfg(all(test, tests_sim_storage))]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn holes_and_sparse_ids_stay_aligned_across_clone_and_compaction() {
        let mut map = DenseIdMap::new();
        let mut expected = BTreeMap::new();
        let mut seed = 421u32;
        for i in 0..4096 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let id = match seed % 7 {
                0 => u64::MAX,
                1 => (1 << 56) + u64::from(seed >> 25),
                2 => 0,
                _ => u64::from(seed >> 23),
            };
            if seed & 4 == 0 {
                assert_eq!(map.remove(&id), expected.remove(&id));
            } else {
                assert_eq!(map.insert(id, i), expected.insert(id, i));
            }
            if i % 83 == 0 {
                let mut copy = map.clone();
                assert_eq!(copy.row_ids(), map.row_ids());
                assert_eq!(copy.rows(), map.rows());
                let mut companion = copy.row_ids().to_vec();
                copy.compact_with(|src, dest| companion[dest] = companion[src]);
                companion.truncate(copy.len());
                assert_eq!(copy.row_ids(), companion);
                assert!(copy.iter().eq(expected.iter()));
                for (&id, value) in &expected {
                    assert_eq!(copy.get(&id), Some(value));
                }
            }
        }
        let mut entries = Vec::new();
        for chunk in map.live_chunks_mut(23) {
            entries.extend(chunk.map(|(id, value)| (id, *value)));
        }
        assert!(entries.into_iter().eq(expected));
    }

    #[test]
    fn dense_id_map_matches_btree_across_inserts_removes_compaction_and_serde() {
        let mut map = DenseIdMap::new();
        let mut ref_map = BTreeMap::new();

        // Monotonic inserts + out-of-order inserts + replacement.
        for id in 1..=100u64 {
            assert_eq!(map.insert(id * 2, id * 10), ref_map.insert(id * 2, id * 10));
        }
        for id in [1u64, 5, 51, 99, 200, 2] {
            assert_eq!(map.insert(id, id * 100), ref_map.insert(id, id * 100));
        }
        assert_eq!(map.len(), ref_map.len());
        assert!(map.iter().eq(ref_map.iter()));

        // Remove enough entries to trigger compaction, then re-insert a removed key.
        for id in (2..=160u64).step_by(2) {
            assert_eq!(map.remove(&id), ref_map.remove(&id));
        }
        assert_eq!(map.len(), ref_map.len());
        assert!(map.iter().eq(ref_map.iter()));
        assert!(map.iter().rev().eq(ref_map.iter().rev()));
        assert_eq!(map.insert(40, 4040), ref_map.insert(40, 4040));
        assert!(map.iter().eq(ref_map.iter()));

        // nth_key and range_keys_after.
        for (i, &k) in ref_map.keys().enumerate() {
            assert_eq!(map.nth_key(i), Some(k));
        }
        assert_eq!(map.nth_key(ref_map.len()), None);
        let ranged: Vec<u64> = map.range_keys_after(Some(40), 170).collect();
        let expected_ranged: Vec<u64> = ref_map
            .range((std::ops::Bound::Excluded(40), std::ops::Bound::Excluded(170)))
            .map(|(&k, _)| k)
            .collect();
        assert_eq!(ranged, expected_ranged);

        // Equality ignores tombstones and clone compacts.
        let cloned = map.clone();
        assert_eq!(map, cloned);

        // Wire compatibility with BTreeMap JSON & save_codec (postcard).
        let json_dense = serde_json::to_string(&map).unwrap();
        let json_btree = serde_json::to_string(&ref_map).unwrap();
        assert_eq!(json_dense, json_btree);
        let decoded: DenseIdMap<u64> = serde_json::from_str(&json_btree).unwrap();
        assert_eq!(decoded, map);
        let bin_dense = vera20k_util::util::save_codec::serialize(&map).unwrap();
        let bin_btree = vera20k_util::util::save_codec::serialize(&ref_map).unwrap();
        assert_eq!(bin_dense, bin_btree);
        let bin_decoded: DenseIdMap<u64> =
            vera20k_util::util::save_codec::deserialize(&bin_btree).unwrap();
        assert_eq!(bin_decoded, map);

        fn digest(value: &impl std::hash::Hash) -> u64 {
            use std::hash::Hasher;
            let mut hasher = vera20k_util::util::state_hasher::FrameHasher::new();
            value.hash(&mut hasher);
            hasher.finish()
        }
        assert_eq!(digest(&map), digest(&ref_map));
        assert_eq!(digest(&map), digest(&cloned));
        map.clear();
        assert!(map.is_empty());
        assert_eq!(map.iter().count(), 0);
        map.insert(1, 99);
        assert_eq!(map[&1], 99);
        assert_eq!(map.get(&40), None);
    }

    #[test]
    fn dense_id_map_deserialize_handles_malformed_length_and_duplicate_keys() {
        // Huge declared map length in a truncated save must return Err, never panic/OOM.
        let truncated = u64::MAX.to_le_bytes();
        let err = vera20k_util::util::save_codec::deserialize::<DenseIdMap<u64>>(&truncated);
        assert!(err.is_err(), "truncated huge-length map must fail gracefully");

        // Duplicate keys on the wire keep the last value, matching BTreeMap.
        let json = r#"{"5":10,"2":20,"5":99}"#;
        let decoded: DenseIdMap<u64> = serde_json::from_str(json).unwrap();
        let ref_decoded: BTreeMap<u64, u64> = serde_json::from_str(json).unwrap();
        assert!(decoded.iter().eq(ref_decoded.iter()));
    }

    #[test]
    fn dense_id_map_tombstone_and_range_edge_cases() {
        let mut map = DenseIdMap::new();
        for k in [10u64, 20, 30, 40, 50] {
            map.insert(k, k * 2);
        }
        // Create tombstones without compacting (only 2 of 5 removed).
        assert_eq!(map.remove(&20), Some(40));
        assert_eq!(map.remove(&40), Some(80));
        assert_eq!(map.nth_key(0), Some(10));
        assert_eq!(map.nth_key(1), Some(30));
        assert_eq!(map.nth_key(2), Some(50));
        assert_eq!(map.nth_key(3), None);

        // Re-insert into a tombstone slot and insert out-of-order between tombstones.
        assert_eq!(map.insert(20, 200), None);
        assert_eq!(map.insert(25, 250), None);
        assert_eq!(
            map.iter().map(|(&k, &v)| (k, v)).collect::<Vec<_>>(),
            vec![(10, 20), (20, 200), (25, 250), (30, 60), (50, 100)]
        );

        // range_keys_after edge cases: None, end == 0, after >= end, Some(u64::MAX).
        assert_eq!(map.range_keys_after(None, 30).collect::<Vec<_>>(), vec![10, 20, 25]);
        assert!(map.range_keys_after(None, 0).next().is_none());
        assert!(map.range_keys_after(Some(30), 30).next().is_none());
        assert!(map.range_keys_after(Some(50), 10).next().is_none());
        assert!(map.range_keys_after(Some(u64::MAX), u64::MAX).next().is_none());
    }
}
