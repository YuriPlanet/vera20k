// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Target acquisition reads both axes of a square ring. Maintain row and
//! column strips with 8-cell house-occupancy bitmasks and 1-byte per-cell
//! owner tags so workers skip empty and all-allied runs across up to 63
//! distinct houses (including team allies) without cell-list or entity-store
//! lookups. The cell lists remain authoritative for all other questions.

use super::{CellOccupancy, EntryCellTouchLog, InternedId, OccupancyGrid};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;

/// Per-cell owner tag value for a cell with occupants from two or more
/// distinct houses, a house beyond the 63-house bitmask budget, or an
/// unresolved occupant. Bit 63 is always set in `non_ally_mask`, so cells with
/// this tag are never skipped and fall back to the exact cell-list walk.
const CELL_MIXED_OR_OVERFLOW: u8 = 63;

/// Per-cell owner tag value for an unoccupied cell.
const CELL_EMPTY: u8 = 0xFF;

/// Upper bound on `InternedId::index()` stored in the flat O(1) lookup table.
/// Indices at or above this bound fall back to linear lookup over the <= 63
/// assigned houses so arbitrary synthetic indices never allocate large tables.
const DIRECT_OWNER_LIMIT: usize = 16_384;

/// Compact per-batch mapping from owner `InternedId` to bit index `0..63`
/// (with `63` reserved as the conservative mixed/overflow bit).
#[derive(Default)]
struct HouseBits {
    /// Indexed by `InternedId::index()` for `< DIRECT_OWNER_LIMIT`; `CELL_EMPTY`
    /// means unassigned.
    id_to_bit: Vec<u8>,
    /// Assigned house ids for bits `0..bit_to_id.len()` (at most 63 entries).
    bit_to_id: Vec<InternedId>,
}

impl HouseBits {
    fn clear(&mut self) {
        self.id_to_bit.fill(CELL_EMPTY);
        self.bit_to_id.clear();
    }

    #[inline]
    fn get_or_assign(&mut self, owner: InternedId) -> u8 {
        let idx = owner.index() as usize;
        if idx < DIRECT_OWNER_LIMIT {
            if idx < self.id_to_bit.len() {
                let bit = self.id_to_bit[idx];
                if bit != CELL_EMPTY {
                    return bit;
                }
            } else {
                self.id_to_bit.resize(idx + 1, CELL_EMPTY);
            }
            let bit = if self.bit_to_id.len() < usize::from(CELL_MIXED_OR_OVERFLOW) {
                let b = self.bit_to_id.len() as u8;
                self.bit_to_id.push(owner);
                b
            } else {
                CELL_MIXED_OR_OVERFLOW
            };
            self.id_to_bit[idx] = bit;
            bit
        } else {
            if let Some(pos) = self.bit_to_id.iter().position(|&h| h == owner) {
                return pos as u8;
            }
            if self.bit_to_id.len() < usize::from(CELL_MIXED_OR_OVERFLOW) {
                let b = self.bit_to_id.len() as u8;
                self.bit_to_id.push(owner);
                b
            } else {
                CELL_MIXED_OR_OVERFLOW
            }
        }
    }

    #[inline]
    fn bit_of(&self, owner: InternedId) -> Option<u8> {
        let idx = owner.index() as usize;
        if idx < DIRECT_OWNER_LIMIT {
            self.id_to_bit
                .get(idx)
                .copied()
                .filter(|&b| b != CELL_EMPTY)
        } else {
            self.bit_to_id
                .iter()
                .position(|&h| h == owner)
                .map(|pos| pos as u8)
        }
    }
}

#[derive(Default)]
struct Axis {
    /// One occupancy bit per cell along this axis: `(line << shift) | at`.
    filled: Vec<u64>,
    /// One 64-bit house mask per 8-cell segment: `((line << shift) | at) >> 3`.
    /// Equals `0` iff all 8 cells in the segment are empty.
    seg_houses: Vec<u64>,
    /// One byte per cell along this axis: `0..=62` single house bit,
    /// `63` (`CELL_MIXED_OR_OVERFLOW`), or `0xFF` (`CELL_EMPTY`).
    tags: Vec<u8>,
}

impl Axis {
    fn reset(&mut self, words: usize) {
        self.filled.clear();
        self.filled.resize(words, 0);
        self.seg_houses.clear();
        self.seg_houses.resize(words * 8, 0);
        self.tags.clear();
        self.tags.resize(words * 64, CELL_EMPTY);
    }

    #[inline]
    fn set_occupied(&mut self, shift: u8, line: u16, at: u16, tag: u8, mask: u64) {
        debug_assert!(tag <= CELL_MIXED_OR_OVERFLOW);
        let index = (usize::from(line) << shift) | usize::from(at);
        self.filled[index >> 6] |= 1u64 << (index & 63);
        self.seg_houses[index >> 3] |= mask;
        self.tags[index] = tag;
    }

    #[inline]
    fn replace_cell(&mut self, shift: u8, line: u16, at: u16, tag: u8) {
        let index = (usize::from(line) << shift) | usize::from(at);
        let old_tag = self.tags[index];
        if old_tag == tag {
            return;
        }
        self.tags[index] = tag;
        let bit = 1u64 << (index & 63);
        if tag == CELL_EMPTY {
            self.filled[index >> 6] &= !bit;
        } else {
            self.filled[index >> 6] |= bit;
        }
        let seg = index >> 3;
        if old_tag == CELL_EMPTY {
            debug_assert!(tag <= CELL_MIXED_OR_OVERFLOW);
            self.seg_houses[seg] |= 1u64 << tag;
        } else {
            let base = seg << 3;
            let mut mask = 0u64;
            for &t in &self.tags[base..base + 8] {
                if t != CELL_EMPTY {
                    mask |= 1u64 << t;
                }
            }
            self.seg_houses[seg] = mask;
        }
    }
}

#[derive(PartialEq, Eq)]
struct Epoch {
    side: usize,
    layout: u64,
    owners: u64,
}

#[derive(Default)]
pub(super) struct TargetGrid {
    epoch: Option<Epoch>,
    dirty: EntryCellTouchLog,
    house_bits: HouseBits,
    rows: Axis,
    columns: Axis,
    /// `(occupancy_generation, entity_removals)` at publication time.
    published: Option<(u64, u64)>,
}

impl Clone for TargetGrid {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl TargetGrid {
    #[inline]
    pub(super) fn note(&mut self, x: u16, y: u16) {
        self.dirty.note(x, y);
    }
}

#[inline]
fn cell_owner_tag(
    cell: &CellOccupancy,
    entities: &EntityStore,
    house_bits: &mut HouseBits,
) -> u8 {
    let slice = cell.as_slice();
    let Some((first, rest)) = slice.split_first() else {
        return CELL_EMPTY;
    };
    let Some(first_owner) = entities.owner_with_slot_hint(first.slot, first.entity_id) else {
        return CELL_MIXED_OR_OVERFLOW;
    };
    for occ in rest {
        if entities.owner_with_slot_hint(occ.slot, occ.entity_id) != Some(first_owner) {
            return CELL_MIXED_OR_OVERFLOW;
        }
    }
    house_bits.get_or_assign(first_owner)
}

impl OccupancyGrid {
    /// Publish for the frozen reads of a single scan batch. Mutable
    /// membership invalidates publication even before the batch ends.
    pub(crate) fn prepare_target_grid(
        &mut self,
        entities: &EntityStore,
        terrain: Option<&ResolvedTerrainGrid>,
    ) {
        let grid = &mut self.targets;
        grid.published = None;
        if !terrain.is_some_and(ResolvedTerrainGrid::is_regular) {
            return;
        }
        let Some((side, shift, filled)) = self.cells.dense_filled() else {
            return;
        };
        if self.cells.len() < 512 || shift < 6 {
            return;
        }
        let epoch = Epoch {
            side,
            layout: entities.slot_layout_version(),
            owners: entities.owner_changes(),
        };
        let reset = grid.epoch.as_ref() != Some(&epoch) || grid.dirty.all;
        if reset {
            grid.house_bits.clear();
            grid.rows.reset(filled.len());
            grid.columns.reset(filled.len());
            grid.epoch = Some(epoch);
            grid.dirty.drain(|_| {});
            for ((x, y), cell) in self.cells.iter() {
                if usize::from(x | y) >= side {
                    continue;
                }
                let tag = cell_owner_tag(cell, entities, &mut grid.house_bits);
                if tag != CELL_EMPTY {
                    let mask = 1u64 << tag;
                    grid.rows.set_occupied(shift, y, x, tag, mask);
                    grid.columns.set_occupied(shift, x, y, tag, mask);
                }
            }
        } else {
            let cells = &self.cells;
            let house_bits = &mut grid.house_bits;
            let rows = &mut grid.rows;
            let columns = &mut grid.columns;
            grid.dirty.drain(|(x, y)| {
                if usize::from(x | y) >= side {
                    return;
                }
                let tag = cells
                    .get(&(x, y))
                    .map_or(CELL_EMPTY, |cell| cell_owner_tag(cell, entities, house_bits));
                rows.replace_cell(shift, y, x, tag);
                columns.replace_cell(shift, x, y, tag);
            });
        }
        grid.published = Some((self.generation, entities.removals()));
    }

    pub(crate) fn finish_target_grid(&mut self) {
        self.targets.published = None;
    }

    /// Borrow a ring-edge scanner for `owner` that skips empty cells and cells
    /// containing only allies (`is_ally`), when `TargetGrid` is published for
    /// the exact current occupancy and entity state.
    #[inline]
    pub(crate) fn target_edges(
        &self,
        entities: &EntityStore,
        owner: InternedId,
        no_other_allies: bool,
        mut is_ally: impl FnMut(InternedId) -> bool,
    ) -> Option<Edges<'_>> {
        let grid = &self.targets;
        if grid.published != Some((self.generation, entities.removals())) {
            return None;
        }
        let epoch = grid.epoch.as_ref()?;
        if epoch.owners != entities.owner_changes()
            || epoch.layout != entities.slot_layout_version()
        {
            return None;
        }
        let non_ally_mask = if no_other_allies {
            match grid.house_bits.bit_of(owner) {
                Some(bit) if bit < CELL_MIXED_OR_OVERFLOW => !(1u64 << bit),
                _ => u64::MAX,
            }
        } else {
            let mut mask = u64::MAX;
            for (bit, &house) in grid.house_bits.bit_to_id.iter().enumerate() {
                if house == owner || is_ally(house) {
                    mask &= !(1u64 << bit);
                }
            }
            mask
        };
        Some(Edges {
            grid,
            non_ally_mask,
        })
    }
}

/// Adjacent cells in an axis follow one edge of a square ring.
/// A candidate cell on each of a pair of edges visits the first edge first.
#[derive(Clone, Copy)]
pub(crate) struct Edges<'a> {
    grid: &'a TargetGrid,
    /// Bit `b` (`0..63`) is set iff house `b` is NOT allied to the scanner.
    /// Bit 63 (`CELL_MIXED_OR_OVERFLOW`) is always set.
    non_ally_mask: u64,
}

impl Edges<'_> {
    /// False proves there are no enemy or ambiguous cells inside the square.
    /// Include the partial segments at each side. Occupants outside the
    /// square can only send us through the ordinary ring walk.
    #[inline]
    pub(crate) fn may_offer(self, shift: u8, xs: [u16; 2], ys: [u16; 2]) -> bool {
        let first = usize::from(xs[0]) >> 3;
        let last = usize::from(xs[1]) >> 3;
        (ys[0]..=ys[1]).any(|y| {
            let base = usize::from(y) << (shift - 3);
            self.grid.rows.seg_houses[base + first..=base + last]
                .iter()
                .any(|mask| mask & self.non_ally_mask != 0)
        })
    }

    /// The two horizontal edges include the corners. The vertical edges
    /// skip them. At radius zero the rows coincide and offer the centre twice.
    #[inline]
    pub(crate) fn ring(
        self,
        shift: u8,
        xs: [u16; 2],
        ys: [u16; 2],
        mut visit: impl FnMut(u16, u16, bool),
    ) {
        self.paired::<true>(shift, ys, xs, &mut visit);
        if ys[0] < ys[1] {
            self.paired::<false>(shift, xs, [ys[0] + 1, ys[1] - 1], |y, x, single| {
                visit(x, y, single)
            });
        }
    }

    /// Walk candidate cells along a paired edge (`lines[0]` then `lines[1]`
    /// for each `at` in `span[0]..=span[1]`), invoking `visit(at, line,
    /// single_non_ally)`. When `single_non_ally` is `true`, every occupant in
    /// that cell belongs to the same non-allied house and is live in
    /// `EntityStore`, so the first occupant on the cell's active layer is the
    /// exact target offered by the ordinary cell walk.
    #[inline]
    fn paired<const ROW: bool>(
        self,
        shift: u8,
        lines: [u16; 2],
        span: [u16; 2],
        mut visit: impl FnMut(u16, u16, bool),
    ) {
        let span_lo = usize::from(span[0]);
        let span_hi = usize::from(span[1]);
        if span_lo > span_hi {
            return;
        }
        let axis = if ROW {
            &self.grid.rows
        } else {
            &self.grid.columns
        };
        let non_ally = self.non_ally_mask;
        let seg_lo = span_lo >> 3;
        let seg_hi = span_hi >> 3;
        let seg_base_a = usize::from(lines[0]) << (shift - 3);
        let seg_base_b = usize::from(lines[1]) << (shift - 3);
        let fill_base_a = usize::from(lines[0]) << (shift - 6);
        let fill_base_b = usize::from(lines[1]) << (shift - 6);
        let tag_base_a = usize::from(lines[0]) << shift;
        let tag_base_b = usize::from(lines[1]) << shift;
        for seg in seg_lo..=seg_hi {
            let has_a = (axis.seg_houses[seg_base_a + seg] & non_ally) != 0;
            let has_b = (axis.seg_houses[seg_base_b + seg] & non_ally) != 0;
            if !(has_a || has_b) {
                continue;
            }
            let seg_start = seg << 3;
            let at_start = seg_start.max(span_lo);
            let at_end = (seg_start + 7).min(span_hi);
            let lo_in_seg = at_start & 7;
            let hi_in_seg = at_end & 7;
            let span_byte = (((1u16 << (hi_in_seg - lo_in_seg + 1)) - 1) as u8) << lo_in_seg;
            let word = seg >> 3;
            let bit_shift = (seg & 7) << 3;
            let byte_a = if has_a {
                ((axis.filled[fill_base_a + word] >> bit_shift) as u8) & span_byte
            } else {
                0
            };
            let byte_b = if has_b {
                ((axis.filled[fill_base_b + word] >> bit_shift) as u8) & span_byte
            } else {
                0
            };
            let mut either = byte_a | byte_b;
            while either != 0 {
                let sub = either.trailing_zeros() as usize;
                either &= either - 1;
                let at = seg_start | sub;
                let bit = 1u8 << sub;
                if (byte_a & bit) != 0 {
                    let tag = axis.tags[tag_base_a + at];
                    debug_assert!(tag <= CELL_MIXED_OR_OVERFLOW);
                    if ((non_ally >> tag) & 1) != 0 {
                        visit(at as u16, lines[0], tag < CELL_MIXED_OR_OVERFLOW);
                    }
                }
                if (byte_b & bit) != 0 {
                    let tag = axis.tags[tag_base_b + at];
                    debug_assert!(tag <= CELL_MIXED_OR_OVERFLOW);
                    if ((non_ally >> tag) & 1) != 0 {
                        visit(at as u16, lines[1], tag < CELL_MIXED_OR_OVERFLOW);
                    }
                }
            }
        }
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::game_entity::GameEntity;
    use crate::sim::occupancy::{CellListInsertion, MovementLayer};

    #[test]
    fn edges_cross_word_boundaries_in_original_pair_order() {
        let mut grid = TargetGrid::default();
        for axis in [&mut grid.columns, &mut grid.rows] {
            axis.reset(128 * 128 / 64);
            for (at, line, owner) in [
                (0, 42, 1u8),
                (61, 42, 2),
                (63, 42, 0),
                (63, 54, 1),
                (64, 54, 0),
                (66, 42, 1),
                (115, 54, 1),
            ] {
                axis.replace_cell(7, line, at, owner);
            }
        }
        let edges = Edges {
            grid: &grid,
            non_ally_mask: !(1u64 << 0),
        };
        let mut result = Vec::new();
        edges.paired::<true>(7, [42, 54], [1, 115], |x, y, single| {
            assert!(single);
            result.push((x, y));
        });
        // House 0 cells (63, 42) and (64, 54) are skipped exactly even with 3+ houses in the strip.
        assert_eq!(result, [(61, 42), (63, 54), (66, 42), (115, 54)]);
        result.clear();
        Edges {
            grid: &grid,
            non_ally_mask: !(1u64 << 4),
        }
        .paired::<false>(7, [42, 54], [61, 64], |y, x, single| {
            assert!(single);
            result.push((x, y));
        });
        assert_eq!(result, [(42, 61), (42, 63), (54, 63), (54, 64)]);
    }

    #[test]
    fn only_a_proven_allied_square_can_skip_the_walk() {
        let mut grid = TargetGrid::default();
        grid.rows.reset(128 * 128 / 64);
        for x in 58..=74 {
            grid.rows.replace_cell(7, 63, x, (x % 2) as u8);
        }
        let check = |grid: &TargetGrid| {
            Edges {
                grid,
                non_ally_mask: !3,
            }
            .may_offer(7, [58, 74], [50, 70])
        };
        assert!(!check(&grid));
        for (x, y) in [(58, 50), (74, 70), (64, 63)] {
            for tag in [2, CELL_MIXED_OR_OVERFLOW, CELL_EMPTY] {
                grid.rows.replace_cell(7, y, x, tag);
                assert_eq!(check(&grid), tag != CELL_EMPTY);
            }
        }
        grid.rows.replace_cell(7, 62, 57, 2);
        assert!(
            check(&grid),
            "a partial segment may short-circuit only when all eight agree"
        );
    }

    #[test]
    fn published_rings_offer_exactly_the_non_allied_cells_including_center_ties() {
        let mut grid = TargetGrid::default();
        for axis in [&mut grid.rows, &mut grid.columns] {
            axis.reset(128 * 128 / 64);
        }
        let tag = |x: u16, y: u16| match (x * 17 + y * 31) % 37 {
            0 => CELL_MIXED_OR_OVERFLOW,
            1..=4 => 2,
            5 => 1,
            _ => CELL_EMPTY,
        };
        for x in 0..128 {
            for y in 0..128 {
                grid.rows.replace_cell(7, y, x, tag(x, y));
                grid.columns.replace_cell(7, x, y, tag(x, y));
            }
        }
        let scan = Edges {
            grid: &grid,
            non_ally_mask: !3,
        };
        for (x, y) in [
            (0u16, 0u16),
            (7, 9),
            (34, 32),
            (63, 64),
            (64, 64),
            (103, 111),
        ] {
            for r in 0..=x.min(y).min(127 - x).min(127 - y) {
                let xs = [x - r, x + r];
                let ys = [y - r, y + r];
                let mut hits = vec![];
                if scan.may_offer(7, xs, ys) {
                    scan.ring(7, xs, ys, |x, y, single| hits.push((x, y, single)));
                }
                let expected = crate::map::cell_index::square_ring_cells(
                    (i32::from(x), i32::from(y)),
                    i32::from(r),
                )
                .filter_map(|(x, y)| {
                    let (x, y) = (x as u16, y as u16);
                    match tag(x, y) {
                        CELL_EMPTY | 1 => None,
                        other => Some((x, y, other != CELL_MIXED_OR_OVERFLOW)),
                    }
                });
                assert!(
                    hits.into_iter().eq(expected),
                    "centre ({x}, {y}), radius {r}"
                );
            }
        }
    }

    #[test]
    fn target_rows_follow_mixed_houses_transfer_removal_and_restore() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
        ))
        .unwrap();
        let sim = rival_arena_with_size(&rules, 7, 128);
        let terrain = sim.map.resolved_terrain.as_ref();
        let mut actors = EntityStore::new();
        actors.insert(GameEntity::test_default(1, "MTNK", "Americans", 65, 64));
        actors.insert(GameEntity::test_default(2, "MTNK", "Russians", 65, 64));
        let own = actors.get(1).unwrap().owner();
        let other = actors.get(2).unwrap().owner();
        assert_ne!(own, other);
        let mut grid = OccupancyGrid::new();
        let add = |g: &mut OccupancyGrid, x, y, id| {
            g.add(
                x,
                y,
                id,
                MovementLayer::Ground,
                None,
                CellListInsertion::PrependNonBuilding,
            )
        };
        for x in 1..=32 {
            for y in 1..=16 {
                add(&mut grid, x, y, 1);
            }
        }
        add(&mut grid, 65, 64, 1);
        let visible = |g: &OccupancyGrid, store: &EntityStore| {
            let mut result = Vec::new();
            g.target_edges(store, own, true, |_| false)
                .unwrap()
                .paired::<true>(7, [64, 68], [61, 71], |x, y, single| {
                    result.push((x, y, single));
                });
            result
        };
        grid.prepare_target_grid(&actors, terrain);
        assert!(visible(&grid, &actors).is_empty());
        assert!(grid.clone().target_edges(&actors, own, true, |_| false).is_none());
        add(&mut grid, 65, 64, 2);
        assert!(grid.target_edges(&actors, own, true, |_| false).is_none());
        grid.prepare_target_grid(&actors, terrain);
        // Mixed cell (both own + other) is visited with single_non_ally == false.
        assert_eq!(visible(&grid, &actors), [(65, 64, false)]);
        grid.remove(65, 64, 1);
        grid.prepare_target_grid(&actors, terrain);
        // Pure enemy cell is visited with single_non_ally == true.
        assert_eq!(visible(&grid, &actors), [(65, 64, true)]);
        grid.finish_target_grid();
        actors.change_owner(2, own);
        grid.prepare_target_grid(&actors, terrain);
        assert!(visible(&grid, &actors).is_empty());
        grid.remove(65, 64, 2);
        grid.prepare_target_grid(&actors, terrain);
        assert!(visible(&grid, &actors).is_empty());
        // Removing an entity from EntityStore invalidates publication immediately.
        actors.remove(2);
        assert!(grid.target_edges(&actors, own, true, |_| false).is_none());
        grid.prepare_target_grid(&actors, terrain);
        assert!(grid.target_edges(&actors, own, true, |_| false).is_some());
        grid.finish_target_grid();
        assert!(grid.target_edges(&actors, own, true, |_| false).is_none());
    }

    #[test]
    fn target_grid_skips_many_houses_and_allies_and_handles_64_house_overflow() {
        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nSpeed=6\n",
        ))
        .unwrap();
        let sim = rival_arena_with_size(&rules, 11, 128);
        let terrain = sim.map.resolved_terrain.as_ref();
        let mut actors = EntityStore::new();
        let mut grid = OccupancyGrid::new();
        let mut houses = Vec::new();
        // 65 distinct houses (> 63 bit budget) across the same row strip!
        for i in 0..65u32 {
            let name = format!("House{i:02}");
            let id = u64::from(i + 1);
            let x = (i + 10) as u16;
            actors.insert(GameEntity::test_default(id, "MTNK", &name, x, 64));
            houses.push(actors.get(id).unwrap().owner());
            grid.add(
                x,
                64,
                id,
                MovementLayer::Ground,
                None,
                CellListInsertion::PrependNonBuilding,
            );
        }
        // Populate >= 512 occupied cells so TargetGrid activates.
        for x in 1..=32 {
            for y in 1..=16 {
                grid.add(
                    x,
                    y,
                    1,
                    MovementLayer::Ground,
                    None,
                    CellListInsertion::PrependNonBuilding,
                );
            }
        }
        grid.prepare_target_grid(&actors, terrain);

        // House 30 (well past the old 2-lane limit) skips its own cell (40, 64)
        // AND its ally house 31 at (41, 64), while still seeing all other houses
        // including overflow houses 63 and 64 (single_non_ally == false for overflow).
        let h30 = houses[30];
        let h31 = houses[31];
        let mut seen = Vec::new();
        grid.target_edges(&actors, h30, false, |h| h == h30 || h == h31)
            .unwrap()
            .paired::<true>(7, [64, 65], [10, 74], |x, y, single| {
                seen.push((x, y, single));
            });
        assert!(!seen.iter().any(|&(x, y, _)| (x, y) == (40, 64)));
        assert!(!seen.iter().any(|&(x, y, _)| (x, y) == (41, 64)));
        // Non-allied houses within 0..63 are visited with single == true.
        assert!(seen.contains(&(42, 64, true)));
        // Overflow houses (63, 64) are never skipped and report single == false.
        assert!(seen.contains(&(73, 64, false)));
        assert!(seen.contains(&(74, 64, false)));
        assert_eq!(seen.len(), 63);

        // Overflow house 64 never falsely skips its own or any other cell.
        let h64 = houses[64];
        let mut seen_overflow = Vec::new();
        grid.target_edges(&actors, h64, true, |_| false)
            .unwrap()
            .paired::<true>(7, [64, 65], [10, 74], |x, y, _| {
                seen_overflow.push((x, y));
            });
        assert_eq!(seen_overflow.len(), 65);
    }
}
