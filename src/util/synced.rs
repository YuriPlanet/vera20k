//! Large state the presentation copy of the world keeps in step with the live
//! world by copying only what changed (docs/en/sim-thread.md).
//!
//! Drawing reads its own copy of the world, never the live one: the live
//! world and the copy share only immutable chunks. Copying all the terrain
//! each tick would cost too much, so these containers record changes and
//! [`Synced::sync_into`] / [`ChunkedVec::sync_into`] bring the one copy last
//! synced from them up to date by copying only that:
//!
//! - [`Synced<T>`] for a value that rarely changes as a whole: the copy takes
//!   it again only after a write.
//! - [`ChunkedVec<T>`] for large per-cell state written in small parts: the
//!   copy takes only the chunks of [`CHUNK`] elements a write touched.
//!
//! A source knows the copy it last synced (by the copy's id); syncing into
//! any other copy copies everything. Reads go through `Deref`/`Index` and
//! writes through `DerefMut`/`IndexMut`, so owners keep their code. Neither
//! type changes a value: equality, hashing and serialization are those of the
//! content, and a clone is a full, independent value.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::{FlatMap, Flatten};
use std::ops::{Deref, DerefMut, Index, IndexMut, Range};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// A process-unique id for a synced container, so a source can tell the copy
/// it last synced from any other.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Which copy a source last synced. A container that keeps its own change
/// marks holds one (`sim::cell_map::CellMap`).
#[derive(Debug)]
pub struct SyncMark {
    /// This container's own id.
    id: u64,
    /// The id of the copy this source last synced into; 0 for none.
    synced_to: u64,
}

impl SyncMark {
    pub fn new() -> Self {
        Self {
            id: next_id(),
            synced_to: 0,
        }
    }

    /// Whether `mirror` is the copy this source last synced.
    pub fn knows(&self, mirror: &Self) -> bool {
        self.synced_to != 0 && self.synced_to == mirror.id
    }

    /// Note `mirror` as the copy this source last synced.
    pub fn synced(&mut self, mirror: &Self) {
        self.synced_to = mirror.id;
    }
}

impl Default for SyncMark {
    fn default() -> Self {
        Self::new()
    }
}

/// A clone is a new value: it has its own id and has synced nothing.
impl Clone for SyncMark {
    fn clone(&self) -> Self {
        Self::new()
    }
}

/// A value the presentation copy takes again only after a write.
#[derive(Default)]
pub struct Synced<T> {
    value: T,
    changed: bool,
    mark: SyncMark,
}

impl<T> Synced<T> {
    pub fn new(value: T) -> Self {
        Self {
            value,
            changed: true,
            mark: SyncMark::new(),
        }
    }
}

impl<T: Clone> Synced<T> {
    /// Bring `mirror`, a presentation copy, up to this value.
    pub fn sync_into(&mut self, mirror: &mut Self) {
        if self.changed || !self.mark.knows(&mirror.mark) {
            mirror.value.clone_from(&self.value);
        }
        self.changed = false;
        self.mark.synced_to = mirror.mark.id;
    }
}

impl<T: Clone> Clone for Synced<T> {
    fn clone(&self) -> Self {
        Self::new(self.value.clone())
    }
}

impl<T> Deref for Synced<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Synced<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.changed = true;
        &mut self.value
    }
}

impl<T> From<T> for Synced<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: PartialEq> PartialEq for Synced<T> {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl<T: Eq> Eq for Synced<T> {}

impl<T: std::hash::Hash> std::hash::Hash for Synced<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.value.hash(state);
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Synced<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.value.fmt(f)
    }
}

impl<T: serde::Serialize> serde::Serialize for Synced<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value.serialize(serializer)
    }
}

impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Synced<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::new)
    }
}

/// A live byte plane which retains the contiguous Classic representation,
/// but can transfer its only authoritative copy into rectangular chunks.
/// The serialized representation and hash are always the canonical Vec.
#[derive(Debug, Clone)]
pub enum SyncedBytePlane {
    Dense(Synced<Vec<u8>>),
    Regional(ChunkedVec<u8>),
}

impl From<Vec<u8>> for SyncedBytePlane {
    fn from(rows: Vec<u8>) -> Self { Self::Dense(rows.into()) }
}

impl SyncedBytePlane {
    pub fn len(&self) -> usize {
        match self { Self::Dense(rows) => rows.len(), Self::Regional(rows) => rows.len() }
    }
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    #[inline]
    pub fn get(&self, index: usize) -> Option<&u8> {
        match self { Self::Dense(rows) => rows.get(index), Self::Regional(rows) => rows.get(index) }
    }
    pub fn dense(&self) -> Option<&[u8]> {
        match self { Self::Dense(rows) => Some(rows.as_slice()), Self::Regional(_) => None }
    }
    pub fn iter(&self) -> impl Iterator<Item = &u8> {
        (0..self.len()).map(|i| &self[i])
    }
    pub fn to_vec(&self) -> Vec<u8> {
        match self { Self::Dense(rows) => rows.to_vec(), Self::Regional(rows) => rows.to_vec() }
    }
    pub fn fill(&mut self, value: u8) {
        match self { Self::Dense(rows) => rows.fill(value), Self::Regional(rows) => rows.fill(value) }
    }
    pub fn enable_regional_storage(&mut self, width: u16, height: u16, tile: u16) -> bool {
        let Some(rect) = RectChunks::new(width, height, tile) else { return false; };
        if rect.cells() != Some(self.len()) { return false; }
        match self {
            Self::Dense(rows) => {
                let mut regional = ChunkedVec::from(rows.to_vec());
                if !regional.enable_regional_storage(width, height, tile) { return false; }
                *self = Self::Regional(regional);
                true
            }
            Self::Regional(rows) => rows.has_regional_layout(width, height, tile),
        }
    }
    pub fn regional_summary(&self) -> Option<(u16, usize, usize)> {
        match self { Self::Dense(_) => None, Self::Regional(rows) => rows.regional_summary() }
    }
    pub fn sync_into(&mut self, mirror: &mut Self) {
        if std::mem::discriminant(self) != std::mem::discriminant(mirror) {
            *mirror = match self {
                Self::Dense(_) => Self::Dense(Synced::new(Vec::new())),
                Self::Regional(_) => Self::Regional(ChunkedVec::new()),
            };
        }
        match (self, mirror) {
            (Self::Dense(src), Self::Dense(dst)) => src.sync_into(dst),
            (Self::Regional(src), Self::Regional(dst)) => src.sync_into(dst),
            _ => unreachable!("matching mirror layout variant"),
        }
    }
}
impl Index<usize> for SyncedBytePlane {
    type Output = u8;
    #[inline]
    fn index(&self, index: usize) -> &u8 { self.get(index).expect("byte plane index in range") }
}
impl IndexMut<usize> for SyncedBytePlane {
    #[inline]
    fn index_mut(&mut self, index: usize) -> &mut u8 {
        match self { Self::Dense(rows) => &mut rows[index], Self::Regional(rows) => &mut rows[index] }
    }
}
impl PartialEq for SyncedBytePlane {
    fn eq(&self, other: &Self) -> bool { self.len() == other.len() && self.iter().eq(other.iter()) }
}
impl Eq for SyncedBytePlane {}
impl PartialEq<Vec<u8>> for &SyncedBytePlane {
    fn eq(&self, other: &Vec<u8>) -> bool { self.iter().eq(other.iter()) }
}
impl PartialEq<[u8]> for SyncedBytePlane {
    fn eq(&self, other: &[u8]) -> bool { self.iter().eq(other.iter()) }
}
impl std::hash::Hash for SyncedBytePlane {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            Self::Dense(rows) => std::hash::Hash::hash(rows, state),
            Self::Regional(rows) => std::hash::Hash::hash(rows, state),
        }
    }
}
impl serde::Serialize for SyncedBytePlane {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Dense(rows) => serde::Serialize::serialize(rows, serializer),
            Self::Regional(rows) => serde::Serialize::serialize(rows, serializer),
        }
    }
}
impl<'de> serde::Deserialize<'de> for SyncedBytePlane {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        <Vec<u8> as serde::Deserialize>::deserialize(deserializer).map(Self::from)
    }
}

/// A derived cache a copy leaves empty: it is rebuilt from its sources on
/// the first read, so the presentation copy never copies it.
#[derive(Debug, Default)]
pub struct DerivedCache<T>(pub crate::util::sync::OnceLock<T>);

impl<T> Clone for DerivedCache<T> {
    fn clone(&self) -> Self {
        Self(crate::util::sync::OnceLock::new())
    }
}

impl<T> Deref for DerivedCache<T> {
    type Target = crate::util::sync::OnceLock<T>;

    fn deref(&self) -> &crate::util::sync::OnceLock<T> {
        &self.0
    }
}

impl<T> DerefMut for DerivedCache<T> {
    fn deref_mut(&mut self) -> &mut crate::util::sync::OnceLock<T> {
        &mut self.0
    }
}

/// Elements per chunk of a [`ChunkedVec`]: small enough that a scattered
/// write costs the copy little, large enough that the change marks stay few.
pub const CHUNK: usize = 256;

pub type ChunkedVec<T> = CellBlocks<T, Vec<T>>;

/// Large, mostly static cells share each block until a writer touches it.
pub type SharedChunks<T> = CellBlocks<T, Arc<Vec<T>>>;

/// Storage policy for a single block. Keep reads and writes monomorphized
/// so updating visibility does not pay for terrain's reference counting.
pub trait CellBlock<T>: Clone + From<Vec<T>> {
    fn cells(&self) -> &[T];
    fn writable(&mut self) -> &mut Vec<T>;
}

impl<T: Clone> CellBlock<T> for Vec<T> {
    #[inline]
    fn cells(&self) -> &[T] { self }
    #[inline]
    fn writable(&mut self) -> &mut Vec<T> { self }
}

impl<T: Clone> CellBlock<T> for Arc<Vec<T>> {
    #[inline]
    fn cells(&self) -> &[T] { self }
    #[inline]
    fn writable(&mut self) -> &mut Vec<T> { Arc::make_mut(self) }
}

/// Physical rectangular chunk layout. All public indices remain row-major.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RectChunks {
    width: usize,
    height: usize,
    side: usize,
    columns: usize,
}

impl RectChunks {
    fn new(width: u16, height: u16, side: u16) -> Option<Self> {
        if width == 0 || height == 0 || side == 0 {
            return None;
        }
        let (width, height, side) = (usize::from(width), usize::from(height), usize::from(side));
        width.checked_mul(height)?;
        Some(Self { width, height, side, columns: width.div_ceil(side) })
    }

    fn cells(self) -> Option<usize> {
        self.width.checked_mul(self.height)
    }

    fn count(self) -> usize {
        self.columns * self.height.div_ceil(self.side)
    }

    fn location(self, index: usize) -> (usize, usize) {
        let (x, y) = (index % self.width, index / self.width);
        let (bx, by) = (x / self.side, y / self.side);
        let row_width = (self.width - bx * self.side).min(self.side);
        (by * self.columns + bx, (y % self.side) * row_width + x % self.side)
    }

    /// The canonical ranges of a physical tile, one range per local row.
    fn ranges(self, chunk: usize) -> impl Iterator<Item = Range<usize>> {
        let (x, y) = ((chunk % self.columns) * self.side, (chunk / self.columns) * self.side);
        let row_width = (self.width - x).min(self.side);
        let height = (self.height - y).min(self.side);
        (0..height).map(move |row| {
            let start = (y + row) * self.width + x;
            start..start + row_width
        })
    }

    fn key(self, chunk: usize) -> (u16, u16) {
        ((chunk % self.columns) as u16, (chunk / self.columns) as u16)
    }
}

fn cells_of<'a, T, B: CellBlock<T>>(block: &'a B) -> &'a [T] {
    block.cells()
}

fn writable_slice<'a, T, B: CellBlock<T>>(block: &'a mut B) -> &'a mut [T] {
    block.writable().as_mut_slice()
}

/// Canonical read iterator: linear storage keeps its original fast traversal.
pub enum CellIter<'a, T, B> {
    Linear(FlatMap<std::slice::Iter<'a, B>, &'a [T], fn(&'a B) -> &'a [T]>),
    Rect { vector: &'a CellBlocks<T, B>, indices: Range<usize> },
}

impl<'a, T: Clone, B: CellBlock<T>> Iterator for CellIter<'a, T, B> {
    type Item = &'a T;
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Linear(iter) => iter.next(),
            Self::Rect { vector, indices } => {
                let vector = *vector;
                indices.next().map(|i| &vector[i])
            }
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Linear(iter) => iter.size_hint(),
            Self::Rect { indices, .. } => indices.size_hint(),
        }
    }
}

impl<T: Clone, B: CellBlock<T>> DoubleEndedIterator for CellIter<'_, T, B> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Self::Linear(iter) => iter.next_back(),
            Self::Rect { vector, indices } => {
                let vector = *vector;
                indices.next_back().map(|i| &vector[i])
            }
        }
    }
}

/// Disjoint mutable row slices are sorted into logical order without unsafe
/// pointers. The temporary row list exists only for full mutable traversal.
pub enum CellIterMut<'a, T, B> {
    Linear(FlatMap<std::slice::IterMut<'a, B>, &'a mut [T], fn(&'a mut B) -> &'a mut [T]>),
    Rect(Flatten<std::vec::IntoIter<&'a mut [T]>>),
}

impl<'a, T: Clone, B: CellBlock<T>> Iterator for CellIterMut<'a, T, B> {
    type Item = &'a mut T;
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Linear(iter) => iter.next(),
            Self::Rect(iter) => iter.next(),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Linear(iter) => iter.size_hint(),
            Self::Rect(iter) => iter.size_hint(),
        }
    }
}

impl<T: Clone, B: CellBlock<T>> DoubleEndedIterator for CellIterMut<'_, T, B> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Self::Linear(iter) => iter.next_back(),
            Self::Rect(iter) => iter.next_back(),
        }
    }
}

/// A closed edit batch for one physical tile. The coordinator grants disjoint
/// mutable tile slices; workers receive no other rows or sync metadata.
pub struct RegionalChunkEdit<'a, T> {
    key: (u16, u16),
    rows: &'a mut [T],
    edits: Vec<(usize, T)>,
}

impl<T> RegionalChunkEdit<'_, T> {
    pub fn key(&self) -> (u16, u16) { self.key }
    pub fn apply(&mut self) -> usize {
        let count = self.edits.len();
        for (offset, value) in self.edits.drain(..) {
            self.rows[offset] = value;
        }
        count
    }
}

/// A vector whose presentation copy takes only the chunks of [`CHUNK`]
/// elements a write touched.
#[derive(Default)]
pub struct CellBlocks<T, B> {
    chunks: Vec<B>,
    element: std::marker::PhantomData<T>,
    len: usize,
    /// One bit per chunk written since the last sync.
    changed: Vec<u64>,
    /// The chunk layout changed since the last sync (a push, a resize).
    reshaped: bool,
    /// Monotonic write counter bumped on every mutable cell/layout access.
    writes: u64,
    mark: SyncMark,
    rect: Option<RectChunks>,
}

impl<T: Clone, B: CellBlock<T>> CellBlocks<T, B> {
    pub fn new() -> Self {
        Self {
            chunks: Vec::new(),
            element: std::marker::PhantomData,
            len: 0,
            changed: Vec::new(),
            reshaped: true,
            writes: 0,
            mark: SyncMark::new(),
            rect: None,
        }
    }

    pub fn writes(&self) -> u64 { self.writes }
    #[inline]
    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }

    #[inline]
    fn location(&self, index: usize) -> (usize, usize) {
        match self.rect {
            Some(rect) => rect.location(index),
            None => (index / CHUNK, index % CHUNK),
        }
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<&T> {
        if index >= self.len { return None; }
        let (chunk, offset) = self.location(index);
        self.chunks.get(chunk)?.cells().get(offset)
    }

    pub fn regional_summary(&self) -> Option<(u16, usize, usize)> {
        self.rect.map(|rect| (rect.side as u16, self.chunks.len(), self.len))
    }

    pub fn has_regional_layout(&self, width: u16, height: u16, side: u16) -> bool {
        self.rect.is_some() && self.rect == RectChunks::new(width, height, side)
    }

    /// Install a physical tile layout once at a safe ownership boundary.
    /// Refuse a wrong shape or a different existing layout without mutation.
    pub fn enable_regional_storage(&mut self, width: u16, height: u16, side: u16) -> bool {
        let Some(rect) = RectChunks::new(width, height, side) else { return false; };
        if rect.cells() != Some(self.len) { return false; }
        if let Some(old) = self.rect { return old == rect; }
        let existing: usize = self.chunks.iter().map(|block| block.cells().len()).sum();
        if existing != self.len { return false; }
        let mut chunks: Vec<Vec<T>> = (0..rect.count()).map(|chunk| {
            let capacity = rect.ranges(chunk).map(|range| range.len()).sum();
            Vec::with_capacity(capacity)
        }).collect();
        let mut index = 0usize;
        for block in &self.chunks {
            for value in block.cells() {
                let (chunk, offset) = rect.location(index);
                if chunks.get(chunk).map_or(true, |rows| rows.len() != offset) {
                    return false;
                }
                chunks[chunk].push(value.clone());
                index += 1;
            }
        }
        if index != self.len { return false; }
        self.chunks = chunks.into_iter().map(Into::into).collect();
        self.rect = Some(rect);
        self.changed.clear();
        self.reshaped = true;
        true
    }

    /// All addresses must be unique and valid before any dirty bit, write
    /// counter or physical row changes. The trusted dispatcher must execute
    /// every job exactly once and join before returning; jobs cannot escape
    /// the borrowed owner. Scheduling policy belongs to the caller.
    pub fn publish_regional_unique<R>(
        &mut self,
        edits: Vec<(usize, T)>,
        dispatch: impl FnOnce(Vec<RegionalChunkEdit<'_, T>>) -> R,
    ) -> Option<R> {
        let rect = self.rect?;
        let mut seen = BTreeSet::new();
        let mut by_chunk = BTreeMap::<usize, Vec<(usize, T)>>::new();
        for (index, value) in edits {
            if index >= self.len || !seen.insert(index) {
                return None;
            }
            let (chunk, offset) = rect.location(index);
            if self.chunks.get(chunk).and_then(|block| block.cells().get(offset)).is_none() {
                return None;
            }
            by_chunk.entry(chunk).or_default().push((offset, value));
        }
        for (&chunk, edits) in &by_chunk {
            self.note(chunk);
            self.writes = self.writes.wrapping_add((edits.len() - 1) as u64);
        }
        let mut jobs = Vec::with_capacity(by_chunk.len());
        for (chunk, block) in self.chunks.iter_mut().enumerate() {
            if let Some(edits) = by_chunk.remove(&chunk) {
                jobs.push(RegionalChunkEdit {
                    key: rect.key(chunk),
                    rows: block.writable().as_mut_slice(),
                    edits,
                });
            }
        }
        debug_assert!(by_chunk.is_empty());
        Some(dispatch(jobs))
    }

    #[inline]
    fn note(&mut self, chunk: usize) {
        self.writes = self.writes.wrapping_add(1);
        let word = chunk / 64;
        if word >= self.changed.len() {
            self.changed.resize(word + 1, 0);
        }
        self.changed[word] |= 1 << (chunk % 64);
    }

    fn note_all(&mut self) {
        self.writes = self.writes.wrapping_add(1);
        self.reshaped = true;
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        if index >= self.len { return None; }
        let (chunk, offset) = self.location(index);
        if self.chunks.get(chunk).and_then(|block| block.cells().get(offset)).is_none() {
            return None;
        }
        self.note(chunk);
        Some(&mut self.chunks[chunk].writable()[offset])
    }

    pub fn push(&mut self, value: T) {
        if self.rect.is_some() {
            let dense = Self::from(self.to_vec());
            self.chunks = dense.chunks;
            self.rect = None;
            self.len = dense.len;
            self.changed.clear();
            self.reshaped = true;
        }
        if self.len % CHUNK == 0 {
            self.chunks.push(Vec::with_capacity(CHUNK).into());
        }
        self.chunks
            .last_mut()
            .expect("a chunk for the push")
            .writable()
            .push(value);
        self.len += 1;
        self.note_all();
    }

    pub fn iter(&self) -> CellIter<'_, T, B> {
        match self.rect {
            None => CellIter::Linear(self.chunks.iter().flat_map(cells_of)),
            Some(_) => CellIter::Rect { vector: self, indices: 0..self.len },
        }
    }

    /// Every element mutably; the copy takes every chunk again.
    pub fn iter_mut(&mut self) -> CellIterMut<'_, T, B> {
        self.note_all();
        let Some(rect) = self.rect else {
            return CellIterMut::Linear(self.chunks.iter_mut().flat_map(writable_slice));
        };
        let mut rows: Vec<(usize, &mut [T])> = Vec::new();
        for (chunk, block) in self.chunks.iter_mut().enumerate() {
            let width = rect.ranges(chunk).next().expect("nonempty tile").len();
            for (range, row) in rect.ranges(chunk).zip(block.writable().as_mut_slice().chunks_mut(width)) {
                rows.push((range.start, row));
            }
        }
        rows.sort_unstable_by_key(|(start, _)| *start);
        CellIterMut::Rect(rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>().into_iter().flatten())
    }

    /// Set every element to `value`.
    pub fn fill(&mut self, value: T) {
        for chunk in &mut self.chunks {
            chunk.writable().fill(value.clone());
        }
        self.note_all();
    }

    pub fn to_vec(&self) -> Vec<T> {
        if self.rect.is_some() {
            return self.iter().cloned().collect();
        }
        let mut out = Vec::with_capacity(self.len);
        for chunk in &self.chunks {
            out.extend_from_slice(chunk.cells());
        }
        out
    }

    /// A vector of `len` copies of `value`.
    pub fn filled(value: T, len: usize) -> Self {
        let mut chunks = Vec::with_capacity(len.div_ceil(CHUNK));
        let mut left = len;
        while left > 0 {
            let take = left.min(CHUNK);
            chunks.push(vec![value.clone(); take].into());
            left -= take;
        }
        Self { chunks, len, ..Self::new() }
    }

    /// Bring `mirror`, a presentation copy, up to this vector: only the
    /// chunks written since the last sync into it, or all of it when it is
    /// another copy or the layout changed.
    pub fn sync_into(&mut self, mirror: &mut Self) {
        self.sync_into_ranges(mirror, |_| {});
    }

    /// Like [`Self::sync_into`], invoking `on_range` for each element range
    /// copied into `mirror` (`0..len` on full sync, each dirty chunk's range on
    /// incremental sync, and never when nothing changed).
    pub fn sync_into_ranges(
        &mut self,
        mirror: &mut Self,
        mut on_range: impl FnMut(Range<usize>),
    ) {
        if self.reshaped || !self.mark.knows(&mirror.mark)
            || self.rect != mirror.rect || self.len != mirror.len {
            mirror.chunks.clone_from(&self.chunks);
            mirror.rect = self.rect;
            mirror.len = self.len;
            mirror.changed.clear();
            mirror.reshaped = true;
            on_range(0..self.len);
        } else {
            for (word, bits) in self.changed.iter().enumerate() {
                let mut bits = *bits;
                while bits != 0 {
                    let chunk = word * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    mirror.chunks[chunk].clone_from(&self.chunks[chunk]);
                    if let Some(rect) = self.rect {
                        for range in rect.ranges(chunk) { on_range(range); }
                    } else {
                        let start = chunk * CHUNK;
                        let end = (start + mirror.chunks[chunk].cells().len()).min(self.len);
                        on_range(start..end);
                    }
                }
            }
        }
        self.changed.iter_mut().for_each(|word| *word = 0);
        self.reshaped = false;
        self.mark.synced_to = mirror.mark.id;
    }
}

impl<T: Clone, B: CellBlock<T>> From<Vec<T>> for CellBlocks<T, B> {
    fn from(values: Vec<T>) -> Self {
        let len = values.len();
        let mut chunks = Vec::with_capacity(len.div_ceil(CHUNK));
        let mut values = values.into_iter();
        loop {
            let chunk: Vec<T> = values.by_ref().take(CHUNK).collect();
            if chunk.is_empty() {
                break;
            }
            chunks.push(chunk.into());
        }
        Self {
            chunks,
            len,
            ..Self::new()
        }
    }
}

impl<T: Clone, B: CellBlock<T>> FromIterator<T> for CellBlocks<T, B> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        iter.into_iter().collect::<Vec<T>>().into()
    }
}

/// A clone is a full, independent vector that has synced nothing.
impl<T: Clone, B: CellBlock<T>> Clone for CellBlocks<T, B> {
    fn clone(&self) -> Self {
        Self {
            chunks: self.chunks.clone(),
            rect: self.rect,
            len: self.len,
            ..Self::new()
        }
    }
}

impl<T: Clone, B: CellBlock<T>> Index<usize> for CellBlocks<T, B> {
    type Output = T;

    #[inline]
    fn index(&self, index: usize) -> &T {
        self.get(index).expect("chunked index in range")
    }
}

impl<T: Clone, B: CellBlock<T>> IndexMut<usize> for CellBlocks<T, B> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        self.get_mut(index).expect("chunked index in range")
    }
}

impl<T: Clone + PartialEq, B: CellBlock<T>> PartialEq for CellBlocks<T, B> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl<T: Clone + Eq, B: CellBlock<T>> Eq for CellBlocks<T, B> {}

impl<T: Clone + PartialEq, B: CellBlock<T>> PartialEq<[T]> for CellBlocks<T, B> {
    fn eq(&self, other: &[T]) -> bool {
        self.len == other.len() && self.iter().eq(other.iter())
    }
}

impl<T: Clone + PartialEq, B: CellBlock<T>> PartialEq<Vec<T>> for CellBlocks<T, B> {
    fn eq(&self, other: &Vec<T>) -> bool {
        *self == other[..]
    }
}

impl<T: Clone + PartialEq, B: CellBlock<T>, const N: usize> PartialEq<[T; N]> for CellBlocks<T, B> {
    fn eq(&self, other: &[T; N]) -> bool {
        *self == other[..]
    }
}

impl<T: Clone + PartialEq, B: CellBlock<T>> PartialEq<Vec<T>> for &CellBlocks<T, B> {
    fn eq(&self, other: &Vec<T>) -> bool {
        **self == other[..]
    }
}

impl<T: Clone + PartialEq, B: CellBlock<T>> PartialEq<[T]> for &CellBlocks<T, B> {
    fn eq(&self, other: &[T]) -> bool {
        **self == *other
    }
}

/// Hashes exactly as the `Vec<T>` it stands for: the length, then one
/// `hash_slice` of every element in order.
impl<T: Clone + std::hash::Hash, B: CellBlock<T>> std::hash::Hash for CellBlocks<T, B> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.to_vec().hash(state);
    }
}

impl<T: Clone + std::fmt::Debug, B: CellBlock<T>> std::fmt::Debug for CellBlocks<T, B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<T: Clone + serde::Serialize, B: CellBlock<T>> serde::Serialize for CellBlocks<T, B> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // A known length, as a Vec gives: bincode needs it up front.
        use serde::ser::SerializeSeq;
        let mut seq = serializer.serialize_seq(Some(self.len))?;
        for value in self.iter() {
            seq.serialize_element(value)?;
        }
        seq.end()
    }
}

impl<'de, T: Clone + serde::Deserialize<'de>, B: CellBlock<T>> serde::Deserialize<'de>
    for CellBlocks<T, B>
{
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<T>::deserialize(deserializer).map(Self::from)
    }
}

impl<'a, T: Clone, B: CellBlock<T>> IntoIterator for &'a mut CellBlocks<T, B> {
    type Item = &'a mut T;
    type IntoIter = CellIterMut<'a, T, B>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<'a, T: Clone, B: CellBlock<T>> IntoIterator for &'a CellBlocks<T, B> {
    type Item = &'a T;
    type IntoIter = CellIter<'a, T, B>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn terrain_blocks_detach_on_write_and_resync_without_mutating_older_views() {
        let mut live: SharedChunks<u32> = (0..(CHUNK * 2 + 1) as u32).collect();
        let initial = live.clone();
        let mut mirror = SharedChunks::new();
        live.sync_into(&mut mirror);
        for i in 0..3 {
            assert!(Arc::ptr_eq(&initial.chunks[i], &mirror.chunks[i]));
        }
        live[CHUNK + 1] = 7;
        assert!(!Arc::ptr_eq(&live.chunks[1], &initial.chunks[1]));
        assert!(Arc::ptr_eq(&live.chunks[0], &initial.chunks[0]));
        assert_eq!(mirror[CHUNK + 1], (CHUNK + 1) as u32);
        live.sync_into(&mut mirror);
        assert!(Arc::ptr_eq(&live.chunks[1], &mirror.chunks[1]));
        *mirror.iter_mut().next().unwrap() = 11;
        assert_eq!(live[0], 0);
        assert!(Arc::ptr_eq(&live.chunks[2], &mirror.chunks[2]));
        live.push(42);
        live.sync_into(&mut mirror);
        assert_eq!(live, mirror);
        assert_eq!(initial.len(), CHUNK * 2 + 1);
        mirror.fill(99);
        assert_eq!(live[CHUNK + 1], 7);
        assert_eq!(initial[CHUNK + 1], (CHUNK + 1) as u32);
        assert_eq!(live[CHUNK * 2 + 1], 42);
    }

    #[test]
    fn a_sync_copies_only_the_chunks_written_since_the_last() {
        let mut live: ChunkedVec<u32> = (0..(CHUNK as u32 * 3)).collect();
        let mut copy = ChunkedVec::new();
        live.sync_into(&mut copy);
        assert_eq!(copy, live);
        live[CHUNK + 5] = 99;
        // A write the copy has not taken yet does not reach it.
        copy[5] = 7;
        live.sync_into(&mut copy);
        assert_eq!(copy[CHUNK + 5], 99);
        assert_eq!(copy[5], 7, "an untouched chunk is not copied again");
        // Another copy takes everything.
        let mut other = ChunkedVec::new();
        live.sync_into(&mut other);
        assert_eq!(other, live);
    }

    #[test]
    fn a_synced_value_is_copied_again_only_after_a_write() {
        let mut live = Synced::new(vec![1, 2, 3]);
        let mut copy = Synced::new(Vec::new());
        live.sync_into(&mut copy);
        assert_eq!(*copy, [1, 2, 3]);
        copy.push(9);
        live.sync_into(&mut copy);
        assert_eq!(*copy, [1, 2, 3, 9], "an unwritten value is not copied");
        live.push(4);
        live.sync_into(&mut copy);
        assert_eq!(*copy, [1, 2, 3, 4]);
    }

    #[test]
    fn spatial_rect_byte_plane_keeps_dense_wire_hash_and_dirty_tiles() {
        use std::hash::{Hash, Hasher};
        let values: Vec<u8> = (0..209).map(|i| (i % 251) as u8).collect();
        let mut live = SyncedBytePlane::from(values.clone());
        let mut mirror = live.clone();
        assert_eq!(live.dense(), Some(values.as_slice()));
        assert!(!live.enable_regional_storage(18, 11, 8));
        assert!(live.enable_regional_storage(19, 11, 8));
        assert!(live.enable_regional_storage(19, 11, 8));
        assert!(!live.enable_regional_storage(19, 11, 16));
        assert_eq!(live.regional_summary(), Some((8, 6, 209)));
        let bytes = crate::util::save_codec::serialize(&values).unwrap();
        assert_eq!(crate::util::save_codec::serialize(&live).unwrap(), bytes);
        let hash = |plane: &SyncedBytePlane| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            plane.hash(&mut h);
            h.finish()
        };
        assert_eq!(hash(&live), hash(&mirror));
        live.sync_into(&mut mirror);
        assert_eq!(live, mirror);
        mirror[0] = 222; // a deliberately changed untouched mirror tile
        live[208] = 255;
        live.sync_into(&mut mirror);
        assert_eq!(mirror[0], 222);
        assert_eq!(mirror[208], 255);
        let saved = crate::util::save_codec::serialize(&live).unwrap();
        let restored: SyncedBytePlane = crate::util::save_codec::deserialize(&saved).unwrap();
        assert!(restored.dense().is_some());
        assert_eq!(live, restored);
        assert_eq!(hash(&live), hash(&restored));
    }

    #[test]
    fn spatial_rect_chunks_canonical_wire_hash_and_mirror_ranges() {
        use crate::util::save_codec::{serialize, deserialize};
        use std::hash::{Hash, Hasher};
        let values: Vec<u32> = (0..209).collect();
        let mut live = ChunkedVec::from(values.clone());
        let mut mirror = live.clone();
        live.sync_into(&mut mirror);
        let writes = live.writes();
        assert!(!live.enable_regional_storage(19, 10, 8));
        assert!(live.enable_regional_storage(19, 11, 8));
        assert!(live.enable_regional_storage(19, 11, 8));
        assert_eq!(live.regional_summary(), Some((8, 6, 209)));
        assert_eq!(live.writes(), writes);
        assert_eq!(live.iter().copied().collect::<Vec<_>>(), values);
        assert_eq!(live.iter().rev().copied().collect::<Vec<_>>(),
            values.iter().rev().copied().collect::<Vec<_>>());
        assert_eq!(serialize(&live).unwrap(), serialize(&values).unwrap());
        let restored: ChunkedVec<u32> = deserialize(&serialize(&live).unwrap()).unwrap();
        assert_eq!(restored, live);
        assert_eq!(restored.regional_summary(), None);
        let hash = |v: &ChunkedVec<u32>| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            v.hash(&mut h);
            h.finish()
        };
        assert_eq!(hash(&live), hash(&restored));

        let mut ranges = Vec::new();
        live.sync_into_ranges(&mut mirror, |range| ranges.push(range));
        assert_eq!(ranges, vec![0..209]);
        assert_eq!(mirror.regional_summary(), live.regional_summary());
        mirror[8] = 900; // same global row, different physical owner
        live[19] = 901; // tile (0,0), second row
        ranges.clear();
        live.sync_into_ranges(&mut mirror, |range| ranges.push(range));
        assert_eq!(ranges, (0..8).map(|row| row*19..row*19+8).collect::<Vec<_>>());
        assert_eq!(mirror[19], 901);
        assert_eq!(mirror[8], 900);
        ranges.clear();
        live.sync_into_ranges(&mut mirror, |range| ranges.push(range));
        assert!(ranges.is_empty());

        for (i, cell) in live.iter_mut().enumerate() { *cell = i as u32; }
        assert_eq!(live.to_vec(), values);
        let mut clone = live.clone();
        clone[208] = 999;
        assert_eq!(live[208], 208);
        clone.push(1000);
        assert_eq!(clone.regional_summary(), None);
        assert_eq!(clone[209], 1000);
    }

    #[test]
    fn spatial_rect_chunks_closed_publication_rejects_before_any_write() {
        let mut live: ChunkedVec<u32> = (0..209).collect();
        assert!(live.enable_regional_storage(19, 11, 8));
        assert!(live.enable_regional_storage(19, 11, 8));
        let mut mirror = live.clone();
        live.sync_into(&mut mirror);
        let original = live.clone();
        let writes = live.writes();
        for edits in [vec![(0, 9), (0, 10)], vec![(0, 9), (209, 10)]] {
            assert!(live.publish_regional_unique(edits, |_| -> () { panic!("invalid grant dispatched") }).is_none());
            assert_eq!(live, original);
            assert_eq!(live.writes(), writes);
        }
        let mut ranges = Vec::new();
        live.sync_into_ranges(&mut mirror, |range| ranges.push(range));
        assert!(ranges.is_empty());
        let report = live.publish_regional_unique(vec![(0, 900), (19, 901), (208, 902)], |mut jobs| {
            assert_eq!(jobs.iter().map(|j| j.key()).collect::<Vec<_>>(), vec![(0,0),(2,1)]);
            jobs.iter_mut().map(|j| j.apply()).sum::<usize>()
        }).unwrap();
        assert_eq!(report, 3);
        assert_eq!(live.writes(), writes + 3);
        assert_eq!((live[0], live[19], live[208]), (900, 901, 902));
        assert_eq!(original[208], 208);
        live.sync_into(&mut mirror);
        assert_eq!(mirror, live);
    }

    #[test]
    fn spatial_rect_upgrade_dirty_ranges_follow_logical_rows() {
        let values: Vec<u32> = (0..15).collect();
        let mut live = ChunkedVec::from(values.clone());
        assert!(live.enable_regional_storage(5, 3, 2));
        assert!(live.enable_regional_storage(5, 3, 2));
        assert_eq!(live.regional_summary(), Some((2, 6, 15)));
        let mut mirror = live.clone();
        let mut ranges = Vec::new();
        live.sync_into_ranges(&mut mirror, |range| ranges.push(range));
        assert_eq!(ranges, vec![0..15]);
        mirror[1] = 999;
        live[4] = 100;
        live[14] = 101;
        ranges.clear();
        live.sync_into_ranges(&mut mirror, |range| ranges.push(range));
        assert_eq!(ranges, vec![4..5, 9..10, 14..15]);
        assert_eq!(mirror[1], 999);
        for i in 0..15 {
            let expected = match i { 4 => 100, 14 => 101, 1 => 999, _ => i as u32 };
            assert_eq!(mirror[i], expected, "logical index {i}");
        }
    }

    #[test]
    fn spatial_rect_upgrade_rejects_duplicates_before_marking() {
        let values: Vec<u32> = (0..15).collect();
        let mut live = ChunkedVec::from(values);
        assert!(live.enable_regional_storage(5, 3, 2));
        let mut mirror = live.clone();
        live.sync_into(&mut mirror);
        let original = live.clone();
        let writes = live.writes();
        assert!(live.publish_regional_unique(vec![(4, 1), (14, 2), (4, 3)], |_| -> () {
            panic!("duplicate grant must not dispatch")
        }).is_none());
        assert!(live.publish_regional_unique(vec![(0, 1), (15, 2)], |_| -> () {
            panic!("out of range grant must not dispatch")
        }).is_none());
        assert_eq!(live, original);
        assert_eq!(live.writes(), writes);
        let mut ranges = Vec::new();
        live.sync_into_ranges(&mut mirror, |range| ranges.push(range));
        assert!(ranges.is_empty());
    }

    #[test]
    fn spatial_rect_upgrade_clone_roundtrip() {
        use crate::util::save_codec::{serialize, deserialize};
        let values: Vec<u32> = (0..15).collect();
        let mut live = ChunkedVec::from(values.clone());
        assert!(live.enable_regional_storage(5, 3, 2));
        assert_eq!(serialize(&live).unwrap(), serialize(&values).unwrap());
        let restored: ChunkedVec<u32> = deserialize(&serialize(&live).unwrap()).unwrap();
        assert_eq!(restored.regional_summary(), None);
        assert_eq!(restored, live);
        let mut cloned = live.clone();
        cloned[4] = 777;
        assert_eq!(live[4], 4);
        assert_eq!(cloned[4], 777);
        let mut shared: SharedChunks<u32> = (0..15u32).collect();
        assert!(shared.enable_regional_storage(5, 3, 2));
        let before = shared.clone();
        shared[4] = 88;
        assert_eq!(before[4], 4);
        assert_eq!(shared[4], 88);
    }
}
