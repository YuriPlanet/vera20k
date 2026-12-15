// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Chunked sorted `u64` registry list.
//!
//! Preserves exact sorted-index semantics (`get(index)`, `len()`, `iter()`)
//! without O(N) whole-vector shifts when removing entities at 40k+ scale.

const CHUNK_TARGET: usize = 256;
const CHUNK_SPLIT: usize = CHUNK_TARGET * 2;

#[derive(Debug, Clone, Default)]
pub(super) struct ChunkedIdVec {
    chunks: Vec<Vec<u64>>,
    len: usize,
}

impl ChunkedIdVec {
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn from_sorted_iter(iter: impl IntoIterator<Item = u64>) -> Self {
        let mut chunks = Vec::new();
        let mut current = Vec::with_capacity(CHUNK_TARGET);
        let mut len = 0usize;
        for id in iter {
            if current.len() == CHUNK_TARGET {
                chunks.push(current);
                current = Vec::with_capacity(CHUNK_TARGET);
            }
            current.push(id);
            len += 1;
        }
        if !current.is_empty() {
            chunks.push(current);
        }
        Self { chunks, len }
    }

    pub(super) fn insert_sorted(&mut self, id: u64) {
        if let Some(last_chunk) = self.chunks.last_mut()
            && last_chunk.last().is_some_and(|&last| last < id)
        {
            if last_chunk.len() >= CHUNK_TARGET {
                let mut next = Vec::with_capacity(CHUNK_TARGET);
                next.push(id);
                self.chunks.push(next);
            } else {
                last_chunk.push(id);
            }
            self.len += 1;
            return;
        }
        if self.chunks.is_empty() {
            let mut first = Vec::with_capacity(CHUNK_TARGET);
            first.push(id);
            self.chunks.push(first);
            self.len = 1;
            return;
        }
        let chunk_idx = self
            .chunks
            .partition_point(|chunk| chunk.last().is_some_and(|&last| last < id))
            .min(self.chunks.len() - 1);
        let chunk = &mut self.chunks[chunk_idx];
        let Err(pos) = chunk.binary_search(&id) else {
            return;
        };
        chunk.insert(pos, id);
        self.len += 1;
        if chunk.len() >= CHUNK_SPLIT {
            let right = chunk.split_off(CHUNK_TARGET);
            self.chunks.insert(chunk_idx + 1, right);
        }
    }

    pub(super) fn remove(&mut self, id: u64) -> bool {
        let chunk_idx = self
            .chunks
            .partition_point(|chunk| chunk.last().is_some_and(|&last| last < id));
        let Some(chunk) = self.chunks.get_mut(chunk_idx) else {
            return false;
        };
        let Ok(pos) = chunk.binary_search(&id) else {
            return false;
        };
        chunk.remove(pos);
        self.len -= 1;
        if chunk.is_empty() {
            self.chunks.remove(chunk_idx);
        }
        true
    }

    #[inline]
    pub(super) fn get(&self, mut index: usize) -> Option<u64> {
        if index >= self.len {
            return None;
        }
        for chunk in &self.chunks {
            if index < chunk.len() {
                return Some(chunk[index]);
            }
            index -= chunk.len();
        }
        None
    }

    #[inline]
    pub(super) fn iter(&self) -> impl Iterator<Item = u64> + '_ {
        self.chunks.iter().flat_map(|chunk| chunk.iter().copied())
    }
}

impl PartialEq for ChunkedIdVec {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl Eq for ChunkedIdVec {}

impl PartialEq<[u64]> for ChunkedIdVec {
    fn eq(&self, other: &[u64]) -> bool {
        self.len == other.len() && self.iter().eq(other.iter().copied())
    }
}

impl<const N: usize> PartialEq<[u64; N]> for ChunkedIdVec {
    fn eq(&self, other: &[u64; N]) -> bool {
        self.eq(other.as_slice())
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn chunked_id_vec_matches_sorted_vec_across_splits_and_removals() {
        let mut chunked = ChunkedIdVec::default();
        let mut expected = Vec::new();
        for i in (0u64..1500).step_by(2) {
            chunked.insert_sorted(i);
            expected.push(i);
        }
        for i in (1u64..1500).step_by(2) {
            chunked.insert_sorted(i);
            let pos = expected.binary_search(&i).unwrap_err();
            expected.insert(pos, i);
        }
        assert_eq!(chunked.len(), expected.len());
        for (idx, &val) in expected.iter().enumerate() {
            assert_eq!(chunked.get(idx), Some(val));
        }
        assert_eq!(chunked.get(expected.len()), None);

        for i in (0u64..1500).step_by(3) {
            assert!(chunked.remove(i));
            let pos = expected.binary_search(&i).unwrap();
            expected.remove(pos);
        }
        assert!(!chunked.remove(999_999));
        assert_eq!(chunked.len(), expected.len());
        let collected: Vec<u64> = chunked.iter().collect();
        assert_eq!(collected, expected);
        for (idx, &val) in expected.iter().enumerate() {
            assert_eq!(chunked.get(idx), Some(val));
        }
    }
}
