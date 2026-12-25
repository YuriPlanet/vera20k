//! Sparse per-object records kept in stable-id order.
//!
//! The three per-object side tables (`MinerStore`, `SpawnManagerStore`,
//! `SlaveManagerStore`) are read through views that do not carry the
//! `EntityStore` (presentation copies detach it), so their records stay keyed
//! by stable ID. The keys sit in a sorted vector of their own, so a lookup
//! searches ids alone and never steps over the records between them.

/// A stable-id-keyed map backed by two parallel vectors.
#[derive(Debug, Clone)]
pub(crate) struct SideRecords<T> {
    /// Ascending and unique; `values[i]` is the record of `ids[i]`.
    ids: Vec<u64>,
    values: Vec<T>,
}

impl<T> Default for SideRecords<T> {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            values: Vec::new(),
        }
    }
}

impl<T> SideRecords<T> {
    /// The records with their stable IDs, in ascending ID order.
    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = (u64, &T)> {
        self.ids.iter().copied().zip(&self.values)
    }

    #[inline]
    pub(crate) fn get(&self, id: u64) -> Option<&T> {
        let index = self.ids.binary_search(&id).ok()?;
        Some(&self.values[index])
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut T> {
        let index = self.ids.binary_search(&id).ok()?;
        Some(&mut self.values[index])
    }

    #[inline]
    pub(crate) fn contains_key(&self, id: u64) -> bool {
        self.ids.binary_search(&id).is_ok()
    }

    pub(crate) fn insert(&mut self, id: u64, value: T) -> Option<T> {
        match self.ids.binary_search(&id) {
            Ok(index) => Some(std::mem::replace(&mut self.values[index], value)),
            Err(index) => {
                self.ids.insert(index, id);
                self.values.insert(index, value);
                None
            }
        }
    }

    pub(crate) fn remove(&mut self, id: u64) -> Option<T> {
        let index = self.ids.binary_search(&id).ok()?;
        self.ids.remove(index);
        Some(self.values.remove(index))
    }

    pub(crate) fn replace_from_btree(&mut self, records: std::collections::BTreeMap<u64, T>) {
        (self.ids, self.values) = records.into_iter().unzip();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.ids.iter().copied()
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.values.iter_mut()
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::SideRecords;
    use std::collections::BTreeMap;

    /// The same edits leave the same rows, and give the same answers, as the
    /// ordered map this replaces, a second insert of a stored ID included.
    #[test]
    fn edits_match_an_ordered_map() {
        let mut records = SideRecords::default();
        let mut map = BTreeMap::new();
        for (step, id) in [9_u64, 2, 7, 2, 4, 9, 1].into_iter().enumerate() {
            assert_eq!(records.insert(id, step), map.insert(id, step));
        }
        for id in [7, 3, 1] {
            assert_eq!(records.remove(id), map.remove(&id));
        }
        for id in 0..10 {
            assert_eq!(records.get(id), map.get(&id));
            assert_eq!(records.contains_key(id), map.contains_key(&id));
        }
        *records.get_mut(4).unwrap() += 10;
        *map.get_mut(&4).unwrap() += 10;
        assert!(
            records
                .iter()
                .eq(map.iter().map(|(&id, value)| (id, value)))
        );
        let mut restored = SideRecords::default();
        restored.replace_from_btree(map);
        assert!(restored.iter().eq(records.iter()));
    }
}
