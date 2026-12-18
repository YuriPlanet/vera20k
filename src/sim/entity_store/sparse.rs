//! Slot-aligned optional component storage for [`super::EntityStore`].
//!
//! A sparse column keeps one row per entity slot, including vacant slots until
//! compaction, so construction, loading, removal and compaction move it with
//! the same placement as the dense columns.

use vera20k_sim_storage::sim::slots::Placement;

#[derive(Debug, Clone)]
pub(super) struct SparseColumn<T> {
    rows: Vec<Option<T>>,
}

impl<T> Default for SparseColumn<T> {
    fn default() -> Self {
        Self { rows: Vec::new() }
    }
}

impl<T> SparseColumn<T> {
    pub(super) fn reserve(&mut self, additional: usize) {
        self.rows.reserve(additional);
    }

    pub(super) fn write(&mut self, edit: Placement, value: Option<T>) {
        edit.write(&mut self.rows, value);
    }

    #[inline]
    pub(super) fn get(&self, slot: usize) -> Option<&T> {
        self.rows.get(slot)?.as_ref()
    }

    #[inline]
    pub(super) fn set(&mut self, slot: usize, value: Option<T>) {
        self.rows[slot] = value;
    }

    #[inline]
    pub(super) fn take(&mut self, slot: usize) -> Option<T> {
        self.rows.get_mut(slot)?.take()
    }

    #[inline]
    pub(super) fn clear(&mut self, slot: usize) {
        if let Some(row) = self.rows.get_mut(slot) {
            *row = None;
        }
    }

    pub(super) fn move_row(&mut self, src: usize, dest: usize) {
        if src == dest {
            return;
        }
        self.rows[dest] = self.rows[src].take();
    }

    pub(super) fn truncate(&mut self, len: usize) {
        self.rows.truncate(len);
    }
}
