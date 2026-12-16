//! Dense ascending-ID slot map replacing `BTreeMap<u64, V>` on hot sim stores.
//!
//! Stores keys and values in contiguous ascending-ID `Vec` columns paired with
//! a `LookupMap<u64, u32>` index for O(1) lookup. Because simulation stable IDs
//! are monotonic, inserts are O(1) tail appends, iteration is sequential and
//! cache-friendly, and removals leave lightweight tombstones that compact once
//! half-empty. Serializes and deserializes with the exact same map wire format
//! as `BTreeMap<u64, V>`.

use std::{fmt, hash::Hash};

use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::util::lookup_hash::LookupMap;

/// Dense slot-indexed map keyed by `u64` with deterministic ascending iteration.
pub struct DenseIdMap<V> {
    /// Strictly ascending keys, including tombstones until compaction.
    ids: Vec<u64>,
    /// Parallel value slots (`None` for removed tombstones).
    values: Vec<Option<V>>,
    /// Live `id -> slot` index. Never iterated, so hash order cannot leak.
    index_of: LookupMap<u64, u32>,
}

impl<V> Default for DenseIdMap<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> DenseIdMap<V> {
    #[inline]
    pub fn new() -> Self {
        Self {
            ids: Vec::new(),
            values: Vec::new(),
            index_of: LookupMap::default(),
        }
    }

    #[inline]
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            ids: Vec::with_capacity(cap),
            values: Vec::with_capacity(cap),
            index_of: LookupMap::with_capacity_and_hasher(cap, Default::default()),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.index_of.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.index_of.is_empty()
    }

    /// Drop all entries and retain the storage for the next ordered pass.
    pub fn clear(&mut self) {
        self.ids.clear();
        self.values.clear();
        self.index_of.clear();
    }

    #[inline]
    pub fn contains_key(&self, id: &u64) -> bool {
        self.index_of.contains_key(id)
    }

    #[inline]
    pub fn get(&self, id: &u64) -> Option<&V> {
        let &slot = self.index_of.get(id)?;
        self.values[slot as usize].as_ref()
    }

    #[inline]
    pub fn get_mut(&mut self, id: &u64) -> Option<&mut V> {
        let &slot = self.index_of.get(id)?;
        self.values[slot as usize].as_mut()
    }

    /// Insert `value` at `id`, returning the previous value if `id` was live.
    pub fn insert(&mut self, id: u64, value: V) -> Option<V> {
        use std::collections::hash_map::Entry;
        let vacant = match self.index_of.entry(id) {
            Entry::Occupied(entry) => return self.values[*entry.get() as usize].replace(value),
            Entry::Vacant(entry) => entry,
        };
        let end = self.ids.len();
        if self.ids.last().is_none_or(|&last| id > last) {
            vacant.insert(u32::try_from(end).expect("DenseIdMap slot fits u32"));
            self.ids.push(id);
            self.values.push(Some(value));
            return None;
        }
        let pos = self.ids.partition_point(|&existing| existing < id);
        if self.ids[pos] == id {
            debug_assert!(self.values[pos].is_none());
            self.values[pos] = Some(value);
            vacant.insert(pos as u32);
            return None;
        }
        let _ = u32::try_from(end).expect("DenseIdMap slot fits u32");
        self.ids.insert(pos, id);
        self.values.insert(pos, Some(value));
        vacant.insert(pos as u32);
        for slot in pos + 1..self.ids.len() {
            if self.values[slot].is_some() {
                self.index_of.insert(self.ids[slot], slot as u32);
            }
        }
        None
    }

    /// Remove `id`, returning its stored value if live.
    pub fn remove(&mut self, id: &u64) -> Option<V> {
        let slot = self.index_of.remove(id)? as usize;
        let removed = self.values[slot].take();
        debug_assert!(removed.is_some());
        if self.is_empty() {
            self.ids.clear();
            self.values.clear();
        } else if self.ids.len() >= 64 && self.len() * 2 <= self.ids.len() {
            self.compact();
        }
        removed
    }

    /// Compact removed tombstones while preserving ascending ID order.
    pub fn compact(&mut self) {
        if self.len() == self.ids.len() {
            return;
        }
        let mut kept = 0usize;
        for slot in 0..self.ids.len() {
            if self.values[slot].is_some() {
                if kept != slot {
                    self.ids[kept] = self.ids[slot];
                    self.values.swap(kept, slot);
                    self.index_of.insert(self.ids[kept], kept as u32);
                }
                kept += 1;
            }
        }
        self.ids.truncate(kept);
        self.values.truncate(kept);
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

impl<V: Clone> Clone for DenseIdMap<V> {
    fn clone(&self) -> Self {
        if self.len() == self.ids.len() {
            return Self {
                ids: self.ids.clone(),
                values: self.values.clone(),
                index_of: self.index_of.clone(),
            };
        }
        let mut out = Self::with_capacity(self.len());
        for (&id, val) in self.iter() {
            out.insert(id, val.clone());
        }
        out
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
        use serde::ser::SerializeMap;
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

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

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
        let bin_dense = crate::util::save_codec::serialize(&map).unwrap();
        let bin_btree = crate::util::save_codec::serialize(&ref_map).unwrap();
        assert_eq!(bin_dense, bin_btree);
        let bin_decoded: DenseIdMap<u64> = crate::util::save_codec::deserialize(&bin_btree).unwrap();
        assert_eq!(bin_decoded, map);

        fn digest(value: &impl std::hash::Hash) -> u64 {
            use std::hash::Hasher;
            let mut hasher = crate::util::state_hasher::FrameHasher::new();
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
        let err = crate::util::save_codec::deserialize::<DenseIdMap<u64>>(&truncated);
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
