//! The search reads fixed and live neighbor counts without copying them.
//! A source contributes the same cells on placement and removal.

use crate::util::synced::SyncedBytePlane;

/// A single cell contributes its eight neighbors. A building also
/// contributes every cell of its foundation, including the origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockerSource {
    Cell(u16, u16),
    Building {
        origin: (u16, u16),
        size: (u16, u16),
    },
}

impl BlockerSource {
    pub fn add_to(self, counts: &mut BlockerNeighborCounts) {
        self.apply(counts, 1);
    }

    pub fn remove_from(self, counts: &mut BlockerNeighborCounts) {
        self.apply(counts, u8::MAX);
    }

    fn apply(self, counts: &mut BlockerNeighborCounts, delta: u8) {
        let ((x, y), (w, h)) = match self {
            Self::Cell(x, y) => ((x, y), (1, 1)),
            Self::Building { origin, size } => (origin, size),
        };
        // Clip the expanded rectangle before walking it. An origin one cell
        // outside the grid can still contribute its near edge.
        let stride = usize::from(counts.width);
        let x = usize::from(x);
        let y = usize::from(y);
        let x_end = (x + usize::from(w) + 1).min(stride);
        let y_end = (y + usize::from(h) + 1).min(usize::from(counts.height));
        for row in y.saturating_sub(1)..y_end {
            for column in x.saturating_sub(1)..x_end {
                if matches!(self, Self::Cell(..)) && (column, row) == (x, y) {
                    continue;
                }
                counts.apply_retained_delta(row * stride + column, delta);
            }
        }
    }
}

/// Per-cell count of adjacent dynamic blockers used by the hierarchy marker gate.
///
/// This is deliberately supplied by callers instead of inferred inside A*: a
/// missing count surface must not be interpreted as "all counts are zero".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockerNeighborCounts {
    width: u16,
    height: u16,
    counts: Vec<u8>,
}

impl BlockerNeighborCounts {
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            width,
            height,
            counts: vec![0; width as usize * height as usize],
        }
    }

    pub fn from_retained_wall_plane(width: u16, height: u16, counts: &[u8]) -> Self {
        assert_eq!(
            counts.len(),
            usize::from(width) * usize::from(height),
            "retained wall-neighbor plane must match pathfinding dimensions"
        );
        Self {
            width,
            height,
            counts: counts.to_vec(),
        }
    }

    #[inline]
    pub fn apply_retained_delta(&mut self, index: usize, delta: u8) {
        self.counts[index] = self.counts[index].wrapping_add(delta);
    }

    /// Movement and walls have their own counters in the overlay grid.
    /// Terrain and foundations remain here. Read the two bytes together only where
    /// the search tries to leave its zone corridor.
    pub fn view<'a>(&'a self, retained: Option<&'a [u8]>) -> BlockerView<'a> {
        assert!(retained.is_none_or(|plane| plane.len() == self.counts.len()));
        BlockerView {
            fixed: self,
            retained: RetainedCounts::Slice(retained.unwrap_or_default()),
        }
    }

    /// Borrow the actual live byte owner; do not flatten regional rows for a search.
    pub fn view_rows<'a>(&'a self, retained: Option<&'a SyncedBytePlane>) -> BlockerView<'a> {
        assert!(retained.is_none_or(|plane| plane.len() == self.counts.len()));
        BlockerView { fixed: self, retained: match retained {
            Some(rows) => rows.dense().map_or(RetainedCounts::Rows(rows), RetainedCounts::Slice),
            None => RetainedCounts::Slice(&[]),
        } }
    }

    pub fn from_retained_rows(width: u16, height: u16, rows: &SyncedBytePlane) -> Self {
        assert_eq!(rows.len(), usize::from(width) * usize::from(height));
        Self { width, height, counts: rows.to_vec() }
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn set_count(&mut self, x: u16, y: u16, count: u8) {
        if x < self.width && y < self.height {
            let idx = y as usize * self.width as usize + x as usize;
            self.counts[idx] = count;
        }
    }

    #[inline]
    pub fn count_at(&self, x: u16, y: u16) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        self.counts[y as usize * self.width as usize + x as usize]
    }
}

/// A frozen search sees the retained counters in place. Counts wrap at
/// 256, so a nonzero byte in either plane alone is not sufficient.
#[derive(Clone, Copy, Debug)]
pub struct BlockerView<'a> {
    fixed: &'a BlockerNeighborCounts,
    retained: RetainedCounts<'a>,
}

#[derive(Clone, Copy, Debug)]
enum RetainedCounts<'a> { Slice(&'a [u8]), Rows(&'a SyncedBytePlane) }

impl RetainedCounts<'_> {
    #[inline]
    fn at(self, index: usize) -> u8 {
        match self { Self::Slice(rows) => rows.get(index), Self::Rows(rows) => rows.get(index) }
            .copied().unwrap_or(0)
    }
}

impl BlockerView<'_> {
    #[inline]
    pub(super) fn at_index(self, index: usize) -> u8 {
        self.fixed.counts[index].wrapping_add(self.retained.at(index))
    }

    #[inline]
    pub(super) fn dimensions(self) -> (u16, u16) {
        (self.fixed.width, self.fixed.height)
    }

    #[inline]
    pub fn count_at(self, x: u16, y: u16) -> u8 {
        let (w, h) = self.dimensions();
        if x >= w || y >= h {
            return 0;
        }
        self.at_index(usize::from(y) * usize::from(w) + usize::from(x))
    }

    /// Independent copy for checks against a full rebuild.
    pub fn snapshot(self) -> BlockerNeighborCounts {
        let mut out = self.fixed.clone();
        for (index, total) in out.counts.iter_mut().enumerate() {
            *total = total.wrapping_add(self.retained.at(index));
        }
        out
    }
}

#[cfg(all(test, tests_sim_pathfinding))]
mod tests {
    use super::*;

    #[test]
    fn source_cells_are_clipped_and_reversible_across_byte_wrap() {
        for (width, height) in [(0, 3), (3, 0), (1, 1), (6, 4)] {
            let mut plane = BlockerNeighborCounts::new(width, height);
            plane.counts.fill(u8::MAX);
            for x in [0, 1, 5, 6, 7, u16::MAX] {
                for y in [0, 1, 3, 4, u16::MAX] {
                    for size in [
                        None,
                        Some((0, 0)),
                        Some((1, 1)),
                        Some((2, 3)),
                        Some((u16::MAX, u16::MAX)),
                    ] {
                        let source = match size {
                            None => BlockerSource::Cell(x, y),
                            Some(size) => BlockerSource::Building {
                                origin: (x, y),
                                size,
                            },
                        };
                        source.add_to(&mut plane);
                        for row in 0..height {
                            for column in 0..width {
                                let dx = i32::from(column) - i32::from(x);
                                let dy = i32::from(row) - i32::from(y);
                                let included = match size {
                                    Some((w, h)) => {
                                        (-1..=i32::from(w)).contains(&dx)
                                            && (-1..=i32::from(h)).contains(&dy)
                                    }
                                    None => dx.abs().max(dy.abs()) == 1,
                                };
                                assert_eq!(
                                    plane.count_at(column, row),
                                    if included { 0 } else { u8::MAX },
                                    "{source:?} at {column},{row}"
                                );
                            }
                        }
                        source.remove_from(&mut plane);
                        assert!(plane.counts.iter().all(|&count| count == u8::MAX));
                    }
                }
            }
        }
    }
}
