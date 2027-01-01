//! Local height checks for the commander's four-cell routing tiles.

use super::{Ground, TILE, flood_4x4, step_seeds};
use crate::sim::movement::locomotor::MovementLayer;

// Bridge access comes from the live zone redirect. Deck and bank cells
// can have unrelated ground heights, including after a repair.
const DECK: i16 = i16::MAX;

fn connected(from: i16, to: i16) -> bool {
    from == DECK || to == DECK || from.abs_diff(to) <= 1
}

#[derive(Clone, Copy, Default)]
pub(super) struct Heights {
    levels: [i16; 16],
    flat: bool,
}

impl Heights {
    pub(super) fn read(ground: &Ground<'_>, x: i32, y: i32, open: u16) -> Self {
        let mut out = Self {
            flat: true,
            ..Self::default()
        };
        let (Some(grid), Some(map), Some(reach)) = (ground.heights, ground.map, ground.reach)
        else {
            return out;
        };
        let mut cells = open;
        while cells != 0 {
            let i = cells.trailing_zeros() as i32;
            let xy = ((x * TILE + i % TILE) as u16, (y * TILE + i / TILE) as u16);
            if let Some(cell) = grid.cell(xy.0, xy.1) {
                let level = if cell.bridge_walkable
                    && map.zone_at(xy.0, xy.1, MovementLayer::Bridge) == reach.component()
                {
                    DECK
                } else {
                    cell.signed_level()
                };
                if cells == open {
                    out.levels[0] = level;
                }
                out.flat &= out.levels[0] == level;
                out.levels[i as usize] = level;
            }
            cells &= cells - 1;
        }
        out
    }

    /// Filter the entry cells by the height of the adjacent source cell.
    pub(super) fn enter(&self, source: u16, step: (i32, i32), to: &Self, open: u16) -> u16 {
        let candidates = step_seeds(source, step) & open;
        if candidates == 0 || (self.flat && to.flat) {
            return if connected(self.levels[0], to.levels[0]) {
                candidates
            } else {
                0
            };
        }
        let mut edges = source & step_seeds(candidates, (-step.0, -step.1));
        let mut allowed = 0;
        while edges != 0 {
            let i = edges.trailing_zeros() as usize;
            edges &= edges - 1;
            let mut neighbors = step_seeds(1 << i, step) & candidates & !allowed;
            while neighbors != 0 {
                let j = neighbors.trailing_zeros() as usize;
                neighbors &= neighbors - 1;
                if connected(self.levels[i], to.levels[j]) {
                    allowed |= 1 << j;
                }
            }
        }
        allowed
    }

    pub(super) fn flood(&self, open: u16, seeds: u16) -> u16 {
        if self.flat {
            return flood_4x4(open, seeds);
        }
        let mut front = seeds & open;
        let mut reached = front;
        while front != 0 {
            front = self.enter(front, (0, 0), self, open & !reached);
            reached |= front;
        }
        reached
    }
}
