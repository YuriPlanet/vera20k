//! Sparse per-object records kept in stable-id order.
//!
//! The three per-object side tables (`MinerStore`, `SpawnManagerStore`,
//! `SlaveManagerStore`) are read through views that do not carry the
//! `EntityStore` (presentation copies detach it), so their rows stay keyed by
//! stable ID. Keeping those keys in a contiguous sorted vector removes the
//! `BTreeMap` allocation and node chase from per-object probes while
//! preserving ordered snapshot output.

/// A stable-id-keyed map backed by a sorted contiguous vector.
#[derive(Debug, Clone)]
pub(crate) struct SideRecords<T> {
    rows: Vec<(u64, T)>,
}

impl<T> Default for SideRecords<T> {
    fn default() -> Self {
        Self { rows: Vec::new() }
    }
}

impl<T> SideRecords<T> {
    /// The stored `(stable_id, record)` pairs in ascending stable-id order.
    pub(crate) fn rows(&self) -> &[(u64, T)] {
        &self.rows
    }

    #[inline]
    pub(crate) fn get(&self, id: u64) -> Option<&T> {
        let index = self.rows.binary_search_by_key(&id, |(key, _)| *key).ok()?;
        Some(&self.rows[index].1)
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut T> {
        let index = self.rows.binary_search_by_key(&id, |(key, _)| *key).ok()?;
        Some(&mut self.rows[index].1)
    }

    #[inline]
    pub(crate) fn contains_key(&self, id: u64) -> bool {
        self.rows.binary_search_by_key(&id, |(key, _)| *key).is_ok()
    }

    pub(crate) fn insert(&mut self, id: u64, value: T) -> Option<T> {
        match self.rows.binary_search_by_key(&id, |(key, _)| *key) {
            Ok(index) => Some(std::mem::replace(&mut self.rows[index].1, value)),
            Err(index) => {
                self.rows.insert(index, (id, value));
                None
            }
        }
    }

    pub(crate) fn remove(&mut self, id: u64) -> Option<T> {
        let index = self.rows.binary_search_by_key(&id, |(key, _)| *key).ok()?;
        Some(self.rows.remove(index).1)
    }

    pub(crate) fn replace_from_btree(&mut self, records: std::collections::BTreeMap<u64, T>) {
        self.rows = records.into_iter().collect();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.rows.iter().map(|(id, _)| *id)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.rows.iter_mut().map(|(_, value)| value)
    }
}
