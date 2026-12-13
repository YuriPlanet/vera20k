// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Target acquisition reads both axes of a square ring. Maintain strips
//! across and down the map so the workers can skip clear runs on either
//! axis. A strip also records cells containing only one house's units.
//! A normal scanner can skip its own units without a zone or object lookup.
//! The lists remain authoritative for all other questions.

use super::{CellOccupancy, EntryCellTouchLog, InternedId, OccupancyGrid};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;

#[derive(Default, Clone, Copy)]
struct Strip {
    filled: u64,
    mine: [u64; 2],
    house: [u32; 2],
}

const _: () = assert!(size_of::<Strip>() == 32);

impl Strip {
    #[inline]
    fn replace(&mut self, bit: u64, occupied: bool, owner: Option<InternedId>) {
        self.filled = (self.filled & !bit) | if occupied { bit } else { 0 };
        self.mine[0] &= !bit;
        self.mine[1] &= !bit;
        let Some(owner) = owner.map(InternedId::index) else {
            return;
        };
        // Bounded working set even with many houses. Unrepresented
        // owners still have a filled bit and use the exact list walk.
        let lane = if self.house[0] == owner {
            0
        } else if self.house[1] == owner {
            1
        } else if self.mine[0] == 0 {
            0
        } else if self.mine[1] == 0 {
            1
        } else {
            return;
        };
        self.house[lane] = owner;
        self.mine[lane] |= bit;
    }

    #[inline]
    fn candidates(&self, owner: u32) -> u64 {
        let own = if self.house[0] == owner {
            self.mine[0]
        } else if self.house[1] == owner {
            self.mine[1]
        } else {
            0
        };
        self.filled & !own
    }
}

#[derive(Default)]
struct Axis(Vec<Strip>);

impl Axis {
    fn reset(&mut self, words: usize) {
        self.0.clear();
        self.0.resize(words, Strip::default());
    }

    #[inline]
    fn replace(
        &mut self,
        shift: u8,
        line: u16,
        at: u16,
        occupied: bool,
        owner: Option<InternedId>,
    ) {
        let index = (usize::from(line) << shift) | usize::from(at);
        self.0[index >> 6].replace(1u64 << (index & 63), occupied, owner);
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
    rows: Axis,
    columns: Axis,
    published: Option<u64>,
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

fn unambiguous_owner(cell: &CellOccupancy, entities: &EntityStore) -> Option<InternedId> {
    let mut occupants = cell.iter();
    let first = occupants.next()?;
    let owner = entities.owner_with_slot_hint(first.slot, first.entity_id)?;
    occupants
        .all(|occ| entities.owner_with_slot_hint(occ.slot, occ.entity_id) == Some(owner))
        .then_some(owner)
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
            grid.rows.reset(filled.len());
            grid.columns.reset(filled.len());
            grid.epoch = Some(epoch);
        }
        let mut refresh = |(x, y): (u16, u16), cell: Option<&CellOccupancy>| {
            if usize::from(x | y) >= side {
                return;
            }
            let owner = cell.and_then(|cell| unambiguous_owner(cell, entities));
            grid.rows.replace(shift, y, x, cell.is_some(), owner);
            grid.columns.replace(shift, x, y, cell.is_some(), owner);
        };
        if reset {
            grid.dirty.drain(|_| {});
            for (p, cell) in self.cells.iter() {
                refresh(p, Some(cell));
            }
        } else {
            grid.dirty.drain(|p| refresh(p, self.cells.get(&p)));
        }
        grid.published = Some(self.generation);
    }

    pub(crate) fn finish_target_grid(&mut self) {
        self.targets.published = None;
    }

    #[inline]
    pub(crate) fn target_edges(&self, owner: InternedId) -> Option<Edges<'_>> {
        let grid = &self.targets;
        (grid.published == Some(self.generation)).then_some(Edges {
            grid,
            owner: owner.index(),
        })
    }
}

/// Adjacent bits in a strip follow one edge of the ring.
/// A set bit on each of a pair of edges visits the first edge first.
#[derive(Clone, Copy)]
pub(crate) struct Edges<'a> {
    grid: &'a TargetGrid,
    owner: u32,
}

impl Edges<'_> {
    #[inline]
    pub(crate) fn paired<const ROW: bool>(
        self,
        shift: u8,
        lines: [u16; 2],
        span: [u16; 2],
        mut visit: impl FnMut(u16, u16),
    ) {
        let axis = if ROW {
            &self.grid.rows
        } else {
            &self.grid.columns
        };
        let bases = lines.map(|line| usize::from(line) << (shift - 6));
        for (word, mask) in
            crate::util::bit_span::span_words(usize::from(span[0]), usize::from(span[1]))
        {
            let a = axis.0[bases[0] + word].candidates(self.owner) & mask;
            let b = axis.0[bases[1] + word].candidates(self.owner) & mask;
            let mut either = a | b;
            while either != 0 {
                let bit = either.trailing_zeros();
                either &= either - 1;
                let at = ((word << 6) | bit as usize) as u16;
                if a & (1u64 << bit) != 0 {
                    visit(at, lines[0]);
                }
                if b & (1u64 << bit) != 0 {
                    visit(at, lines[1]);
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
                (0, 42, 1),
                (61, 42, 2),
                (63, 42, 0),
                (63, 54, 1),
                (64, 54, 0),
                (66, 42, 1),
                (115, 54, 1),
            ] {
                axis.replace(7, line, at, true, Some(InternedId::from_index(owner)));
            }
        }
        let edges = Edges {
            grid: &grid,
            owner: 0,
        };
        let mut result = Vec::new();
        edges.paired::<true>(7, [42, 54], [1, 115], |x, y| result.push((x, y)));
        // A third owner can overflow the palette. A redundant lookup is safe.
        result.retain(|p| *p != (63, 42));
        assert_eq!(result, [(61, 42), (63, 54), (66, 42), (115, 54)]);
        result.clear();
        Edges {
            grid: &grid,
            owner: 4,
        }
        .paired::<false>(7, [42, 54], [61, 64], |y, x| result.push((x, y)));
        assert_eq!(result, [(42, 61), (42, 63), (54, 63), (54, 64)]);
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
        let visible = |g: &OccupancyGrid| {
            let mut result = Vec::new();
            g.target_edges(own)
                .unwrap()
                .paired::<true>(7, [64, 68], [61, 71], |x, y| result.push((x, y)));
            result
        };
        grid.prepare_target_grid(&actors, terrain);
        assert!(visible(&grid).is_empty());
        assert!(grid.clone().target_edges(own).is_none());
        add(&mut grid, 65, 64, 2);
        assert!(grid.target_edges(own).is_none());
        grid.prepare_target_grid(&actors, terrain);
        assert_eq!(visible(&grid), [(65, 64)]);
        grid.remove(65, 64, 1);
        grid.prepare_target_grid(&actors, terrain);
        assert_eq!(visible(&grid), [(65, 64)]);
        grid.finish_target_grid();
        actors.change_owner(2, own);
        grid.prepare_target_grid(&actors, terrain);
        assert!(visible(&grid).is_empty());
        grid.remove(65, 64, 2);
        grid.prepare_target_grid(&actors, terrain);
        assert!(visible(&grid).is_empty());
        grid.finish_target_grid();
        assert!(grid.target_edges(own).is_none());
    }
}
