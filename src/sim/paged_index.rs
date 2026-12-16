// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Lookup by a stable simulation ID. A store owns its own index and its
//! ordered records. Only IDs in use allocate pages. Very large IDs fall
//! back to a sparse table and never determine an allocation size.

use std::collections::BTreeMap;

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize};

use crate::util::lookup_hash::LookupMap;

const PAGE_BITS: u32 = 6;
const PAGE_LEN: usize = 1 << PAGE_BITS;
/// Bound the directory to 2 MiB on a 64-bit host, even for sparse saves.
/// Larger IDs use the same sparse lookup as the original index.
const PAGE_LIMIT: u64 = 1 << 18;

#[derive(Debug, Clone)]
struct Page<T> {
    entries: [Option<T>; PAGE_LEN],
    live: u8,
}

#[derive(Debug, Clone)]
pub struct PagedIndex<T> {
    pages: Vec<Option<Box<Page<T>>>>,
    sparse: LookupMap<u64, T>,
    len: usize,
}

impl<T> Default for PagedIndex<T> {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            sparse: LookupMap::default(),
            len: 0,
        }
    }
}

impl<T> PagedIndex<T> {
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn contains_key(&self, id: &u64) -> bool {
        self.get(id).is_some()
    }

    #[inline]
    pub fn get(&self, &id: &u64) -> Option<&T> {
        let page = id >> PAGE_BITS;
        if page >= PAGE_LIMIT {
            return self.sparse.get(&id);
        }
        let block = self.pages.get(page as usize)?.as_ref()?;
        block.entries[id as usize & (PAGE_LEN - 1)].as_ref()
    }

    #[inline]
    pub(crate) fn update<R>(&mut self, id: u64, update: impl FnOnce(&mut T) -> R) -> Option<R> {
        let page = id >> PAGE_BITS;
        let item = if page >= PAGE_LIMIT {
            self.sparse.get_mut(&id)?
        } else {
            let block = self.pages.get_mut(page as usize)?.as_mut()?;
            block.entries[id as usize & (PAGE_LEN - 1)].as_mut()?
        };
        Some(update(item))
    }

    pub fn insert(&mut self, id: u64, value: T) -> Option<T> {
        let page = id >> PAGE_BITS;
        if page >= PAGE_LIMIT {
            let replaced = self.sparse.insert(id, value);
            self.len += usize::from(replaced.is_none());
            return replaced;
        }
        let page = page as usize;
        if self.pages.len() <= page {
            self.pages.resize_with(page + 1, || None);
        }
        let block = self.pages[page].get_or_insert_with(|| {
            Box::new(Page {
                entries: [const { None }; PAGE_LEN],
                live: 0,
            })
        });
        let replaced = block.entries[id as usize & (PAGE_LEN - 1)].replace(value);
        if replaced.is_none() {
            block.live += 1;
            self.len += 1;
        }
        replaced
    }

    pub fn remove(&mut self, &id: &u64) -> Option<T> {
        let page = id >> PAGE_BITS;
        let old = if page >= PAGE_LIMIT {
            self.sparse.remove(&id)?
        } else {
            let entry = self.pages.get_mut(page as usize)?;
            let block = entry.as_mut()?;
            let old = block.entries[id as usize & (PAGE_LEN - 1)].take()?;
            block.live -= 1;
            if block.live == 0 {
                *entry = None;
            }
            old
        };
        self.len -= 1;
        Some(old)
    }

    pub fn clear(&mut self) {
        self.pages.clear();
        self.sparse.clear();
        self.len = 0;
    }

    /// Visit live IDs in numeric order. Sparse IDs follow the directory.
    pub(crate) fn ordered(&self) -> impl Iterator<Item = (u64, &T)> {
        let pages = self
            .pages
            .iter()
            .enumerate()
            .filter_map(|(page, block)| Some((page * PAGE_LEN, block.as_deref()?)))
            .flat_map(|(start, block)| {
                block
                    .entries
                    .iter()
                    .enumerate()
                    .filter_map(move |(offset, value)| {
                        Some(((start + offset) as u64, value.as_ref()?))
                    })
            });
        let mut high: Vec<_> = self.sparse.iter().map(|(&id, value)| (id, value)).collect();
        high.sort_unstable_by_key(|&(id, _)| id);
        pages.chain(high)
    }
}

impl<T: Serialize> Serialize for PagedIndex<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len))?;
        for (id, value) in self.ordered() {
            map.serialize_entry(&id, value)?;
        }
        map.end()
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for PagedIndex<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut index = Self::default();
        for (id, value) in BTreeMap::<u64, T>::deserialize(deserializer)? {
            index.insert(id, value);
        }
        Ok(index)
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn mutating_an_owned_value_preserves_order_and_page_lifetimes() {
        let mut rows = PagedIndex::default();
        for id in [u64::MAX, 129, 64, 63, 0] {
            rows.insert(id, vec![id]);
            assert_eq!(rows.update(id, |row| row.push(13)), Some(()));
        }
        assert_eq!(rows.remove(&64), Some(vec![64, 13]));
        assert!(rows.update(64, |_| panic!("missing row")).is_none());
        let keys: Vec<_> = rows
            .ordered()
            .map(|(id, row)| {
                assert_eq!(row, &[id, 13]);
                id
            })
            .collect();
        assert_eq!(keys, [0, 63, 129, u64::MAX]);
        let bytes = serde_json::to_vec(&rows).unwrap();
        let other: PagedIndex<Vec<u64>> = serde_json::from_slice(&bytes).unwrap();
        assert!(rows.ordered().eq(other.ordered()));
    }

    #[test]
    fn holes_replacement_and_high_ids_roundtrip_in_key_order() {
        let mut index = PagedIndex::default();
        let mut ordered = BTreeMap::new();
        let first_high = PAGE_LIMIT << PAGE_BITS;
        for id in [u64::MAX, 63, 64, first_high, 0, 3, 1024, 66, 64, u64::MAX] {
            let value = ordered.len() as u64;
            assert_eq!(index.insert(id, value), ordered.insert(id, value));
        }
        assert_eq!(index.pages.len(), 17);
        for id in [64, 64, 1024, 93, first_high, 66] {
            assert_eq!(index.remove(&id), ordered.remove(&id));
        }
        assert!(index.pages[1].is_none());
        assert_eq!(index.len(), ordered.len());
        let bytes = serde_json::to_vec(&ordered).unwrap();
        assert_eq!(serde_json::to_vec(&index).unwrap(), bytes);
        let mut restored: PagedIndex<u64> = serde_json::from_slice(&bytes).unwrap();
        for (id, value) in &ordered {
            assert_eq!(restored.get(id), Some(value));
        }
        restored.clear();
        assert!(restored.is_empty());
        assert!(ordered.keys().all(|id| !restored.contains_key(id)));
    }
}
