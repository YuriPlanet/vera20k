//! Ways around the danger VERA AI's commander knows of (docs/en/vera-ai.md).
//!
//! The path finder takes a unit the shortest way and knows nothing of the
//! enemy's defenses; a player sends a unit around the ones it knows. The
//! commander lays a grid of [`TILE`]-cell tiles over the map and marks each
//! tile with the enemy fire it knows reaches it: the defenses it remembers
//! and the enemy units it sees. A way weighs the health a unit would lose on
//! each tile against the distance ([`find`]), and the unit goes from turn to
//! turn of it, as a player sets waypoints. Only what the commander has seen
//! counts, and the orders are the ones a player gives.

use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::army::{Reach, Repulse};
use super::model::{Force, Kind, Part, Profile, Profiles};
use super::view::{Memory, View};
use crate::sim::intern::InternedId;
use crate::sim::pathfinding::zone_map::ZoneMap;
use crate::sim::world::Simulation;

/// Cells per side of a tile.
pub(crate) const TILE: i32 = 4;
/// Cells past its range that a threat's fire is counted to reach: a unit
/// passing that close is seen and fired on, or turns on it.
const MARGIN: i32 = 2;
/// The frames a unit takes to cross a tile, about.
const TILE_FRAMES: i64 = 40;
/// A step's cost in tenths of a tile walked, straight and diagonal, and what
/// losing all of a unit's health on the way costs on top: a way up to
/// `DEATH / STRAIGHT` tiles longer is worth taking to keep the unit alive.
const STRAIGHT: i64 = 10;
const DIAGONAL: i64 = 14;
const DEATH: i64 = 400;
/// The most tiles one search takes up.
const MOST_VISITS: usize = 8000;
/// The farthest, in tiles, one leg of a way runs straight.
const LONGEST_LEG: usize = 8;

/// An enemy whose fire the commander knows of.
pub(crate) struct Threat {
    pub cell: (u16, u16),
    pub type_id: InternedId,
    pub hp: i32,
    /// A defense the commander remembers, not a unit it sees.
    pub defense: bool,
    /// Of the enemy that beat an attack back there lately (`Repulses=`):
    /// an army's way shuns it as it does the defenses.
    pub repulse: bool,
    /// Who fires out of it, by type: a building infantry occupies
    /// (`RateGarrisons=`).
    pub cargo: Vec<InternedId>,
}

impl Threat {
    /// Its fire at one unit of `own`, per 1000 frames: an occupied
    /// building's is its occupants'.
    pub(crate) fn rate_vs(&self, profiles: &Profiles, own: &Profile) -> i64 {
        if self.cargo.is_empty() {
            return profiles
                .get(self.type_id)
                .map_or(0, |their| their.rate_vs(own));
        }
        self.cargo
            .iter()
            .filter_map(|&rider| profiles.part(Part::Rider(self.type_id, rider)))
            .map(|rider| rider.rate_vs(own))
            .sum()
    }

    /// How far its fire carries, in cells.
    fn range(&self, profiles: &Profiles) -> i32 {
        let own = profiles
            .get(self.type_id)
            .map_or(0, |profile| profile.range);
        self.cargo
            .iter()
            .filter_map(|&rider| profiles.part(Part::Rider(self.type_id, rider)))
            .map(|rider| rider.range)
            .fold(own, i32::max)
    }
}

/// Cells past its reach that the fire of an enemy that beat an attack back
/// is counted to carry: that enemy stands about the place, not on it.
const REPULSE_SPREAD: i32 = 4;

/// The enemy fire the commander knows of, tile by tile.
#[derive(Default)]
pub(crate) struct Dangers {
    pub threats: Vec<Threat>,
    /// The map's size in tiles and in cells.
    width: i32,
    height: i32,
    cells: (i32, i32),
    /// For each tile, the threats whose fire reaches it: indices into
    /// `threats`, `list[start[tile]..start[tile + 1]]`.
    start: Vec<u32>,
    list: Vec<u16>,
    /// Reusable per-threat reach buffer for [`Self::rebuild`].
    reaches: Vec<i32>,
}

impl Dangers {
    /// The defenses `memory` holds, the enemy units `view` sees, and the
    /// enemy that beat its attacks back at `repulses`.
    pub(crate) fn new(
        view: &View,
        memory: &Memory,
        profiles: &Profiles,
        repulses: &[Repulse],
    ) -> Self {
        let mut dangers = Self::default();
        dangers.rebuild(view, memory, profiles, repulses);
        dangers
    }

    /// Rebuilds the threat grid in place, reusing allocated backing buffers
    /// across thinks so large maps avoid repeated allocator page clears.
    pub(crate) fn rebuild(
        &mut self,
        view: &View,
        memory: &Memory,
        profiles: &Profiles,
        repulses: &[Repulse],
    ) {
        self.threats.clear();
        self.reaches.clear();
        for object in memory.objects.values() {
            if let Some(profile) = profiles.get(object.type_id)
                && (profile.kind == Kind::Defense || super::view::is_garrisoned(object, profile))
            {
                let threat = Threat {
                    cell: object.cell,
                    type_id: object.type_id,
                    hp: object.hp,
                    defense: true,
                    repulse: false,
                    cargo: object.cargo.clone(),
                };
                self.reaches.push(threat.range(profiles) + MARGIN);
                self.threats.push(threat);
            }
        }
        for enemy in &view.seen {
            // An aircraft that reloads at an airfield strikes where it is
            // sent, not where it was seen.
            if let Some(profile) = profiles.get(enemy.type_id)
                && enemy.kind.fights()
                && !profile.airport_bound
            {
                self.threats.push(Threat {
                    cell: enemy.cell,
                    type_id: enemy.type_id,
                    hp: enemy.hp,
                    defense: false,
                    repulse: false,
                    cargo: Vec::new(),
                });
                self.reaches.push(profile.range + MARGIN);
            }
        }
        for repulse in repulses {
            for &(type_id, hp) in &repulse.enemy {
                if let Some(profile) = profiles.get(type_id) {
                    self.threats.push(Threat {
                        cell: repulse.cell,
                        type_id,
                        hp,
                        defense: false,
                        repulse: true,
                        cargo: Vec::new(),
                    });
                    self.reaches.push(profile.range + MARGIN + REPULSE_SPREAD);
                }
            }
        }
        let cells = (i32::from(view.map_size.0), i32::from(view.map_size.1));
        self.cover_in_place(cells);
    }

    /// Builds a fresh `Dangers` from explicit threats and reaches (used by tests).
    #[cfg(test)]
    fn cover(threats: Vec<Threat>, reaches: &[i32], cells: (i32, i32)) -> Self {
        let mut dangers = Self {
            threats,
            reaches: reaches.to_vec(),
            ..Self::default()
        };
        dangers.cover_in_place(cells);
        dangers
    }

    /// Populates `self.start` and `self.list` in place using a zero-extra-buffer
    /// two-pass reverse counting scatter, preserving ascending threat-ID order.
    fn cover_in_place(&mut self, cells: (i32, i32)) {
        self.threats.truncate(usize::from(u16::MAX));
        self.reaches.truncate(self.threats.len());
        let width = (cells.0 + TILE - 1) / TILE;
        let height = (cells.1 + TILE - 1) / TILE;
        let tiles = (width.max(0) * height.max(0)) as usize;
        self.width = width;
        self.height = height;
        self.cells = cells;
        self.start.clear();
        self.start.resize(tiles + 1, 0);
        self.list.clear();
        if self.threats.is_empty() || tiles == 0 {
            return;
        }
        // Pass 1: count threats covering each tile into `start[tile]`.
        for (index, threat) in self.threats.iter().enumerate() {
            let reach = self.reaches[index];
            let reach_sq = reach * reach;
            let (cx, cy) = (i32::from(threat.cell.0), i32::from(threat.cell.1));
            let y0 = (cy - reach).max(0) / TILE;
            let y1 = ((cy + reach) / TILE).min(height - 1);
            let x0 = (cx - reach).max(0) / TILE;
            let x1 = ((cx + reach) / TILE).min(width - 1);
            for ty in y0..=y1 {
                let ny = cy.clamp(ty * TILE, ty * TILE + TILE - 1);
                let dy_sq = (ny - cy) * (ny - cy);
                let row = (ty * width) as usize;
                for tx in x0..=x1 {
                    let nx = cx.clamp(tx * TILE, tx * TILE + TILE - 1);
                    if (nx - cx) * (nx - cx) + dy_sq <= reach_sq {
                        self.start[row + tx as usize] += 1;
                    }
                }
            }
        }
        // Inclusive prefix sum: `start[tile]` becomes the exclusive end of tile's slice.
        let mut acc = 0u32;
        for slot in &mut self.start[..tiles] {
            acc += *slot;
            *slot = acc;
        }
        self.start[tiles] = acc;
        let total = acc as usize;
        self.list.resize(total, 0);
        // Pass 2: scatter in reverse threat order while decrementing `start[tile]`,
        // leaving `start[tile]` at the exact slice start and every tile's threat
        // list sorted in ascending threat-ID order with zero extra allocation.
        for index in (0..self.threats.len()).rev() {
            let threat = &self.threats[index];
            let reach = self.reaches[index];
            let reach_sq = reach * reach;
            let (cx, cy) = (i32::from(threat.cell.0), i32::from(threat.cell.1));
            let y0 = (cy - reach).max(0) / TILE;
            let y1 = ((cy + reach) / TILE).min(height - 1);
            let x0 = (cx - reach).max(0) / TILE;
            let x1 = ((cx + reach) / TILE).min(width - 1);
            let threat_id = index as u16;
            for ty in y0..=y1 {
                let ny = cy.clamp(ty * TILE, ty * TILE + TILE - 1);
                let dy_sq = (ny - cy) * (ny - cy);
                let row = (ty * width) as usize;
                for tx in x0..=x1 {
                    let nx = cx.clamp(tx * TILE, tx * TILE + TILE - 1);
                    if (nx - cx) * (nx - cx) + dy_sq <= reach_sq {
                        let tile = row + tx as usize;
                        let pos = self.start[tile] - 1;
                        self.start[tile] = pos;
                        self.list[pos as usize] = threat_id;
                    }
                }
            }
        }
    }

    /// Each threat's fire at one unit of `own`, per 1000 frames.
    pub(crate) fn fire_at(&self, profiles: &Profiles, own: &Profile) -> Vec<i64> {
        self.threats
            .iter()
            .map(|threat| threat.rate_vs(profiles, own))
            .collect()
    }

    /// Each defense's fire at `force`, per 1000 frames, spread over its
    /// types by their health, and the fire of the enemy that beat its
    /// attacks back where that happened. The enemy units it sees count
    /// nothing: the force fights those wherever it meets them.
    pub(crate) fn defense_fire_at(&self, profiles: &Profiles, force: &Force) -> Vec<i64> {
        let parts: Vec<(&Profile, i64)> = force
            .parts()
            .filter_map(|(part, _, hp)| Some((profiles.part(part)?, hp)))
            .collect();
        let total: i64 = parts.iter().map(|(_, hp)| *hp).sum::<i64>().max(1);
        self.threats
            .iter()
            .map(|threat| {
                if !(threat.defense || threat.repulse) {
                    return 0;
                }
                parts
                    .iter()
                    .map(|(own, hp)| threat.rate_vs(profiles, own) * hp)
                    .sum::<i64>()
                    / total
            })
            .collect()
    }

    /// The share of its health, per mille, a unit of `hp` health that
    /// takes `tile_frames` frames to cross a tile loses to the fire `fire`
    /// gives each threat on the straight line from `from` to `to`, the
    /// tile it starts on left out, as [`find`] counts a way.
    pub(crate) fn lost_along(
        &self,
        fire: &[i64],
        hp: i64,
        tile_frames: i64,
        from: (u16, u16),
        to: (u16, u16),
    ) -> Option<i64> {
        let (start, goal) = (self.tile_of(from)?, self.tile_of(to)?);
        let width = self.width.max(1);
        let xy = |tile: usize| ((tile as i32) % width, (tile as i32) / width);
        let ((ax, ay), (bx, by)) = (xy(start), xy(goal));
        let steps = (bx - ax).abs().max((by - ay).abs());
        let mut lost = 0;
        for step in 1..=steps {
            let (tx, ty) = (ax + (bx - ax) * step / steps, ay + (by - ay) * step / steps);
            let tile_fire: i64 = self
                .covering((ty * width + tx) as usize)
                .iter()
                .map(|&threat| fire.get(usize::from(threat)).copied().unwrap_or(0))
                .sum();
            lost += tile_fire * tile_frames.max(1) / hp.max(1);
        }
        Some(lost)
    }

    /// Whether the fire of a defense it knows of reaches `cell`'s tile.
    pub(crate) fn defended(&self, cell: (u16, u16)) -> bool {
        self.tile_of(cell).is_some_and(|tile| {
            self.covering(tile)
                .iter()
                .any(|&index| self.threats[usize::from(index)].defense)
        })
    }

    fn tile_of(&self, cell: (u16, u16)) -> Option<usize> {
        let (tx, ty) = (i32::from(cell.0) / TILE, i32::from(cell.1) / TILE);
        (tx < self.width && ty < self.height).then(|| (ty * self.width + tx) as usize)
    }

    /// The threats whose fire reaches `tile`.
    fn covering(&self, tile: usize) -> &[u16] {
        match (self.start.get(tile), self.start.get(tile + 1)) {
            (Some(&from), Some(&to)) => &self.list[from as usize..to as usize],
            _ => &[],
        }
    }
}

/// A way through the known danger.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Way {
    /// Where it turns, in order; the last is where it ends.
    pub turns: Vec<(u16, u16)>,
    /// The share of its health, per mille, a unit would lose to the fire it
    /// passes.
    pub lost: i64,
    /// The threats whose fire reaches it.
    pub passes: Vec<u16>,
    /// The middles of its tiles, from where it starts to where it ends.
    pub path: Vec<(u16, u16)>,
}

impl Way {
    /// The turn a unit at `cell` goes to next: the first more than `near`
    /// cells away, else the end.
    pub(crate) fn next_from(&self, cell: (u16, u16), near: i32) -> Option<(u16, u16)> {
        self.turns
            .iter()
            .copied()
            .find(|&turn| super::model::distance_sq(turn, cell) > near * near)
            .or(self.turns.last().copied())
    }
}

/// The ground a unit of `reach` stands on (`None`: a flier, anywhere on the
/// playable map).
struct Ground<'a> {
    reach: Option<Reach>,
    map: Option<&'a ZoneMap>,
    bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    cells: (i32, i32),
}

impl Ground<'_> {
    fn stands(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x >= self.cells.0 || y >= self.cells.1 {
            return false;
        }
        match (self.reach, self.map) {
            (Some(reach), Some(map)) => reach.stands(map, x as u16, y as u16),
            (Some(_), None) => true,
            (None, _) => self
                .bounds
                .is_none_or(|bounds| bounds.contains_geometry_packed(x, y)),
        }
    }

    /// Bitmask of standing cells in tile `(tx, ty)` (bit `ly * TILE + lx`).
    #[inline]
    fn stands_mask(&self, tx: i32, ty: i32) -> u16 {
        if let (Some(reach), Some(map)) = (self.reach, self.map) {
            return map.stands_mask_4x4(tx, ty, reach.component(), self.cells.0, self.cells.1);
        }
        let mut mask = 0u16;
        for ly in 0..TILE {
            for lx in 0..TILE {
                if self.stands(tx * TILE + lx, ty * TILE + ly) {
                    mask |= 1u16 << (ly * TILE + lx);
                }
            }
        }
        mask
    }

    /// The cell of tile `(tx, ty)` to send a unit to: the one in `mask`
    /// nearest the tile's middle (or any standing cell if `mask == 0`).
    fn cell_of_mask(&self, tx: i32, ty: i32, mask: u16) -> (u16, u16) {
        let middle = (tx * TILE + TILE / 2, ty * TILE + TILE / 2);
        let pick_mask = |m: u16| {
            let mut rem = m;
            let mut best: Option<((i32, i32, i32), (i32, i32))> = None;
            while rem != 0 {
                let i = rem.trailing_zeros() as i32;
                rem &= rem - 1;
                let (x, y) = (tx * TILE + i % TILE, ty * TILE + i / TILE);
                if self.stands(x, y) {
                    let key = ((x - middle.0).pow(2) + (y - middle.1).pow(2), y, x);
                    if best.is_none_or(|(b, _)| key < b) {
                        best = Some((key, (x, y)));
                    }
                }
            }
            best.map(|(_, cell)| cell)
        };
        let picked = if mask != 0 {
            pick_mask(mask).or_else(|| pick_mask(u16::MAX))
        } else {
            pick_mask(u16::MAX)
        };
        picked.map_or(
            (middle.0.max(0) as u16, middle.1.max(0) as u16),
            |(x, y)| (x as u16, y as u16),
        )
    }
}

/// 8-connected flood-fill inside a `TILE x TILE` (4x4) cell bitmask.
fn flood_4x4(open: u16, seeds: u16) -> u16 {
    const NOT_LEFT: u16 = 0b1110_1110_1110_1110;
    const NOT_RIGHT: u16 = 0b0111_0111_0111_0111;
    let mut reached = seeds & open;
    loop {
        let e = (reached & NOT_RIGHT) << 1;
        let w = (reached & NOT_LEFT) >> 1;
        let horiz = reached | e | w;
        let next = (horiz | (horiz << 4) | (horiz >> 4)) & open;
        if next == reached {
            return reached;
        }
        reached = next;
    }
}

/// Individual 8-connected components of `open` touched by `seeds` (at most 4 in
/// a 4x4 grid, since every 2x2 block holds at most one 8-separated cell).
fn split_components(open: u16, seeds: u16) -> ([u16; 4], usize) {
    let mut rem = seeds & open;
    let mut comps = [0u16; 4];
    let mut len = 0usize;
    while rem != 0 && len < comps.len() {
        let seed = rem & rem.wrapping_neg();
        let comp = flood_4x4(open, seed);
        comps[len] = comp;
        len += 1;
        rem &= !comp;
    }
    (comps, len)
}

/// Cells of neighbor tile `a + step` that are 8-adjacent to a cell in `a_mask`.
#[inline]
fn step_seeds(a_mask: u16, step: (i32, i32)) -> u16 {
    if a_mask == 0 {
        return 0;
    }
    match step {
        (1, 0) => {
            let c = (a_mask & 0x8888) >> 3;
            c | (c << 4) | (c >> 4)
        }
        (-1, 0) => {
            let c = (a_mask & 0x1111) << 3;
            c | (c << 4) | (c >> 4)
        }
        (0, 1) => {
            let r = a_mask >> 12;
            r | ((r << 1) & 0x000F) | (r >> 1)
        }
        (0, -1) => {
            let r = a_mask & 0x000F;
            (r | ((r << 1) & 0x000F) | (r >> 1)) << 12
        }
        (1, 1) => a_mask >> 15,
        (-1, 1) => {
            if (a_mask & 0x1000) != 0 {
                0x0008
            } else {
                0
            }
        }
        (1, -1) => {
            if (a_mask & 0x0008) != 0 {
                0x1000
            } else {
                0
            }
        }
        (-1, -1) => {
            if (a_mask & 0x0001) != 0 {
                0x8000
            } else {
                0
            }
        }
        _ => {
            const NOT_LEFT: u16 = 0b1110_1110_1110_1110;
            const NOT_RIGHT: u16 = 0b0111_0111_0111_0111;
            let e = (a_mask & NOT_RIGHT) << 1;
            let w = (a_mask & NOT_LEFT) >> 1;
            let horiz = a_mask | e | w;
            horiz | (horiz << 4) | (horiz >> 4)
        }
    }
}

/// Generation-stamped per-tile state in [`RouteScratch`] so repeated A* calls
/// reuse one tile table with zero heap allocations and zero full-grid clears.
#[derive(Clone, Copy)]
struct TileSlot {
    generation: u32,
    head: u32,
    mask: u16,
    mask_ready: bool,
    /// 0: not looked at, 1: open, 2: closed.
    open: u8,
    lost_ready: bool,
    lost: i64,
}

impl Default for TileSlot {
    fn default() -> Self {
        Self {
            generation: 0,
            head: u32::MAX,
            mask: 0,
            mask_ready: false,
            open: 0,
            lost_ready: false,
            lost: 0,
        }
    }
}

#[derive(Default)]
struct RouteScratch {
    generation: u32,
    tiles: Vec<TileSlot>,
    node_tile: Vec<u32>,
    node_xy: Vec<(u16, u16)>,
    node_mask: Vec<u16>,
    node_cost: Vec<i64>,
    node_came: Vec<u32>,
    node_next: Vec<u32>,
    /// Compact 16-byte heap entries `(estimate, packed_tie)` where `packed_tie`
    /// preserves exact `(tile, mask, node)` tie-breaking:
    /// `((tile as u64) << 40) | ((mask as u64) << 24) | (node as u64)`.
    heap: BinaryHeap<Reverse<(i64, u64)>>,
}

impl RouteScratch {
    fn prepare(&mut self, tile_count: usize) -> u32 {
        if self.tiles.len() < tile_count {
            self.tiles.resize(tile_count, TileSlot::default());
        }
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.generation = 1;
            for slot in &mut self.tiles {
                slot.generation = 0;
            }
        }
        self.node_tile.clear();
        self.node_xy.clear();
        self.node_mask.clear();
        self.node_cost.clear();
        self.node_came.clear();
        self.node_next.clear();
        self.heap.clear();
        self.generation
    }

    #[inline]
    fn slot(&mut self, tile: usize, generation: u32) -> &mut TileSlot {
        let slot = &mut self.tiles[tile];
        if slot.generation != generation {
            *slot = TileSlot {
                generation,
                ..TileSlot::default()
            };
        }
        slot
    }

    #[inline]
    fn tile_mask_xy(
        &mut self,
        tile: usize,
        x: i32,
        y: i32,
        generation: u32,
        ground: &Ground<'_>,
    ) -> u16 {
        let slot = self.slot(tile, generation);
        if slot.mask_ready {
            return slot.mask;
        }
        let mask = ground.stands_mask(x, y);
        slot.mask = mask;
        slot.mask_ready = true;
        mask
    }

    #[inline]
    fn lost_on(
        &mut self,
        tile: usize,
        generation: u32,
        dangers: &Dangers,
        fire: &[i64],
        tile_frames: i64,
        hp: i64,
    ) -> i64 {
        let covering = dangers.covering(tile);
        if covering.is_empty() {
            return 0;
        }
        let slot = self.slot(tile, generation);
        if slot.lost_ready {
            return slot.lost;
        }
        let tile_fire: i64 = covering
            .iter()
            .map(|&threat| fire.get(usize::from(threat)).copied().unwrap_or(0))
            .sum();
        let lost = tile_fire * tile_frames / hp;
        slot.lost = lost;
        slot.lost_ready = true;
        lost
    }

    #[inline]
    fn is_open_xy(
        &mut self,
        tile: usize,
        x: i32,
        y: i32,
        generation: u32,
        ground: &Ground<'_>,
        start: usize,
        goal: usize,
        shun: &[((u16, u16), i32)],
    ) -> bool {
        if tile == start || tile == goal {
            return true;
        }
        let slot = self.slot(tile, generation);
        if slot.open == 0 {
            let shunned = !shun.is_empty() && {
                let middle = (x * TILE + TILE / 2, y * TILE + TILE / 2);
                shun.iter().any(|&(cell, radius)| {
                    let (sx, sy) = (middle.0 - i32::from(cell.0), middle.1 - i32::from(cell.1));
                    sx * sx + sy * sy <= radius * radius
                })
            };
            let has_ground = if shunned {
                false
            } else {
                if !slot.mask_ready {
                    slot.mask = ground.stands_mask(x, y);
                    slot.mask_ready = true;
                }
                slot.mask != 0
            };
            slot.open = if has_ground { 1 } else { 2 };
        }
        slot.open == 1
    }

    #[inline]
    fn get_node(&mut self, tile: usize, x: i32, y: i32, mask: u16, generation: u32) -> u32 {
        let head = self.slot(tile, generation).head;
        let mut cur = head;
        while cur != u32::MAX {
            if self.node_mask[cur as usize] == mask {
                return cur;
            }
            cur = self.node_next[cur as usize];
        }
        let id = self.node_tile.len() as u32;
        self.node_tile.push(tile as u32);
        self.node_xy.push((x as u16, y as u16));
        self.node_mask.push(mask);
        self.node_cost.push(i64::MAX);
        self.node_came.push(u32::MAX);
        self.node_next.push(head);
        self.tiles[tile].head = id;
        id
    }
}

#[inline]
fn pack_heap_tie(tile: usize, mask: u16, node: u32) -> u64 {
    debug_assert!(tile < (1 << 24) && node < (1 << 24));
    ((tile as u64) << 40) | (u64::from(mask) << 24) | u64::from(node & 0x00FF_FFFF)
}

thread_local! {
    static ROUTE_SCRATCH: RefCell<RouteScratch> = RefCell::new(RouteScratch::default());
}

/// The way from `from` to `to` for a unit of `reach` (`None`: a flier) and
/// `hp` health that weighs the fire `fire` gives each threat (per 1000
/// frames) against the distance, and keeps out of the circles `shun`
/// (middle, radius in cells). None when no way leads there.
#[allow(
    clippy::too_many_arguments,
    reason = "the search's inputs, kept explicit"
)]
pub(crate) fn find(
    sim: &Simulation,
    dangers: &Dangers,
    fire: &[i64],
    hp: i64,
    reach: Option<Reach>,
    from: (u16, u16),
    to: (u16, u16),
    shun: &[((u16, u16), i32)],
) -> Option<Way> {
    find_paced(sim, dangers, fire, hp, reach, TILE_FRAMES, from, to, shun)
}

/// [`find`] for a unit that takes `tile_frames` frames to cross a tile: a
/// jet crosses the fire it passes faster than a tank.
#[allow(
    clippy::too_many_arguments,
    reason = "the search's inputs, kept explicit"
)]
pub(crate) fn find_paced(
    sim: &Simulation,
    dangers: &Dangers,
    fire: &[i64],
    hp: i64,
    reach: Option<Reach>,
    tile_frames: i64,
    from: (u16, u16),
    to: (u16, u16),
    shun: &[((u16, u16), i32)],
) -> Option<Way> {
    let ground = Ground {
        reach,
        map: reach.and_then(|reach| sim.zone_grid()?.map_for(reach.zone())),
        bounds: sim.playfield_bounds(),
        cells: dangers.cells,
    };
    let track_cells = reach.is_some() && ground.map.is_some();
    let (width, height) = (dangers.width, dangers.height);
    let start = dangers.tile_of(from)?;
    let goal = dangers.tile_of(to)?;
    let tiles = (width * height) as usize;
    let hp = hp.max(1);
    let tile_frames = tile_frames.max(1);
    let (sx, sy) = ((start as i32) % width, (start as i32) / width);
    let (gx, gy) = ((goal as i32) % width, (goal as i32) / width);
    let guess_xy = |x: i32, y: i32| -> i64 {
        let (dx, dy) = (i64::from((x - gx).abs()), i64::from((y - gy).abs()));
        STRAIGHT * dx.max(dy) + (DIAGONAL - STRAIGHT) * dx.min(dy)
    };
    let has_threats = !dangers.threats.is_empty();
    ROUTE_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        let gen_id = scratch.prepare(tiles);

        // Determine exact connected cell masks for `start` and `goal` when
        // tracking ground connectivity, so a thin cliff splitting a 4x4 tile
        // cannot be tunneled across.
        let start_mask = if track_cells {
            let m = scratch.tile_mask_xy(start, sx, sy, gen_id, &ground);
            if m == 0 {
                0
            } else {
                let lx = i32::from(from.0) - sx * TILE;
                let ly = i32::from(from.1) - sy * TILE;
                let exact = 1u16 << (ly * TILE + lx);
                if (m & exact) != 0 {
                    flood_4x4(m, exact)
                } else {
                    let nearest = (0..TILE * TILE)
                        .filter(|&i| (m & (1u16 << i)) != 0)
                        .min_by_key(|&i| {
                            let dx = (i % TILE) - lx;
                            let dy = (i / TILE) - ly;
                            (dx * dx + dy * dy, i)
                        });
                    nearest.map_or(0, |i| flood_4x4(m, 1u16 << i))
                }
            }
        } else {
            u16::MAX
        };
        let goal_target_mask = if track_cells {
            let m = scratch.tile_mask_xy(goal, gx, gy, gen_id, &ground);
            if m == 0 {
                0
            } else {
                let lx = i32::from(to.0) - gx * TILE;
                let ly = i32::from(to.1) - gy * TILE;
                let exact = 1u16 << (ly * TILE + lx);
                if (m & exact) != 0 {
                    flood_4x4(m, exact)
                } else {
                    let near_radius = |r: i32| {
                        let mut near = 0u16;
                        for ny in (ly - r).max(0)..=(ly + r).min(TILE - 1) {
                            for nx in (lx - r).max(0)..=(lx + r).min(TILE - 1) {
                                near |= 1u16 << (ny * TILE + nx);
                            }
                        }
                        flood_4x4(m, near)
                    };
                    let r1 = near_radius(1);
                    if r1 != 0 {
                        r1
                    } else {
                        let r2 = near_radius(2);
                        if r2 != 0 { r2 } else { m }
                    }
                }
            }
        } else {
            u16::MAX
        };

        let start_node = scratch.get_node(start, sx, sy, start_mask, gen_id);
        scratch.node_cost[start_node as usize] = 0;
        scratch.heap.push(Reverse((
            guess_xy(sx, sy),
            pack_heap_tie(start, start_mask, start_node),
        )));
        let mut visits = 0usize;
        let mut goal_node: Option<u32> = None;
        while let Some(Reverse((estimate, tie))) = scratch.heap.pop() {
            let node = (tie & 0x00FF_FFFF) as u32;
            let (ux, uy) = scratch.node_xy[node as usize];
            let (x, y) = (i32::from(ux), i32::from(uy));
            let here = scratch.node_cost[node as usize];
            // A state reached again more cheaply since it was queued.
            if estimate - guess_xy(x, y) > here {
                continue;
            }
            let tile = scratch.node_tile[node as usize] as usize;
            let cur_mask = scratch.node_mask[node as usize];
            if tile == goal
                && (!track_cells || goal_target_mask == 0 || (cur_mask & goal_target_mask) != 0)
            {
                goal_node = Some(node);
                break;
            }
            visits += 1;
            if visits > MOST_VISITS {
                break;
            }
            for (dx, dy) in [
                (1, 0),
                (-1, 0),
                (0, 1),
                (0, -1),
                (1, 1),
                (1, -1),
                (-1, 1),
                (-1, -1),
            ] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= width || ny >= height {
                    continue;
                }
                let next = (ny * width + nx) as usize;
                // Combined single-slot openness and 4x4 mask lookup.
                let slot = scratch.slot(next, gen_id);
                let b_open = if next == start || next == goal {
                    if track_cells {
                        if !slot.mask_ready {
                            slot.mask = ground.stands_mask(nx, ny);
                            slot.mask_ready = true;
                        }
                        slot.mask
                    } else {
                        u16::MAX
                    }
                } else {
                    if slot.open == 0 {
                        let shunned = !shun.is_empty() && {
                            let middle = (nx * TILE + TILE / 2, ny * TILE + TILE / 2);
                            shun.iter().any(|&(cell, radius)| {
                                let (sx, sy) =
                                    (middle.0 - i32::from(cell.0), middle.1 - i32::from(cell.1));
                                sx * sx + sy * sy <= radius * radius
                            })
                        };
                        let has_ground = if shunned {
                            false
                        } else {
                            if !slot.mask_ready {
                                slot.mask = ground.stands_mask(nx, ny);
                                slot.mask_ready = true;
                            }
                            slot.mask != 0
                        };
                        slot.open = if has_ground { 1 } else { 2 };
                    }
                    if slot.open != 1 {
                        continue;
                    }
                    if track_cells {
                        if !slot.mask_ready {
                            slot.mask = ground.stands_mask(nx, ny);
                            slot.mask_ready = true;
                        }
                        slot.mask
                    } else {
                        u16::MAX
                    }
                };
                let (next_masks, next_count) = if track_cells {
                    if b_open == u16::MAX {
                        if cur_mask == u16::MAX
                            || (tile == start && cur_mask == 0)
                            || step_seeds(cur_mask, (dx, dy)) != 0
                        {
                            ([u16::MAX, 0, 0, 0], 1)
                        } else {
                            ([0u16; 4], 0)
                        }
                    } else if next == goal && b_open == 0 {
                        // Building footprint covers the entire goal tile: allow
                        // stepping in from any adjacent open tile.
                        ([0u16; 4], 1)
                    } else if tile == start && cur_mask == 0 {
                        // Unit stands on an impassable start tile: allow stepping
                        // out into each connected component of adjacent open tiles.
                        split_components(b_open, b_open)
                    } else {
                        split_components(b_open, step_seeds(cur_mask, (dx, dy)))
                    }
                } else {
                    ([u16::MAX, 0, 0, 0], 1)
                };
                if next_count == 0 {
                    continue;
                }
                let diagonal = dx != 0 && dy != 0;
                let step = if diagonal { DIAGONAL } else { STRAIGHT };
                let lost_next = if has_threats {
                    scratch.lost_on(next, gen_id, dangers, fire, tile_frames, hp)
                } else {
                    0
                };
                let total = here + step + lost_next * step / STRAIGHT * DEATH / 1000;
                let h_next = guess_xy(nx, ny);
                for &next_mask in &next_masks[..next_count] {
                    let next_node = scratch.get_node(next, nx, ny, next_mask, gen_id);
                    if total >= scratch.node_cost[next_node as usize] {
                        continue;
                    }
                    scratch.node_cost[next_node as usize] = total;
                    scratch.node_came[next_node as usize] = node;
                    scratch.heap.push(Reverse((
                        total + h_next,
                        pack_heap_tie(next, next_mask, next_node),
                    )));
                }
            }
        }
        let end_node = goal_node?;
        let mut nodes = vec![end_node];
        while let Some(&last) = nodes.last() {
            if last == start_node {
                break;
            }
            let previous = scratch.node_came[last as usize];
            if previous == u32::MAX {
                return None;
            }
            nodes.push(previous);
        }
        nodes.reverse();
        let path: Vec<usize> = nodes
            .iter()
            .map(|&n| scratch.node_tile[n as usize] as usize)
            .collect();
        let path_masks: Vec<u16> = nodes
            .iter()
            .map(|&n| scratch.node_mask[n as usize])
            .collect();
        let mut lost = 0;
        let mut passes: Vec<u16> = Vec::new();
        for &tile in &path {
            lost += scratch.lost_on(tile, gen_id, dangers, fire, tile_frames, hp);
            for &threat in dangers.covering(tile) {
                if fire.get(usize::from(threat)).is_some_and(|&f| f > 0) {
                    passes.push(threat);
                }
            }
        }
        passes.sort_unstable();
        passes.dedup();
        // The turns: from each one, the farthest tile of the path, at most
        // `LONGEST_LEG` on, that a straight line reaches over open, connected
        // tiles no more dangerous than the path's own.
        let path_xy: Vec<(i32, i32)> = nodes
            .iter()
            .map(|&n| {
                let (ux, uy) = scratch.node_xy[n as usize];
                (i32::from(ux), i32::from(uy))
            })
            .collect();
        let mut turns = Vec::new();
        let mut anchor = 0;
        while anchor + 1 < path.len() {
            let mut best = anchor + 1;
            let mut worst = scratch.lost_on(path[anchor + 1], gen_id, dangers, fire, tile_frames, hp);
            for k in anchor + 2..path.len().min(anchor + LONGEST_LEG + 1) {
                worst = worst.max(scratch.lost_on(path[k], gen_id, dangers, fire, tile_frames, hp));
                let (ax, ay) = path_xy[anchor];
                let (kx, ky) = path_xy[k];
                let steps = (kx - ax).abs().max((ky - ay).abs());
                let mut clear = true;
                let mut px = ax;
                let mut py = ay;
                let mut cur_mask = path_masks[anchor];
                for s in 1..=steps {
                    let tx = ax + (kx - ax) * s / steps;
                    let ty = ay + (ky - ay) * s / steps;
                    let tile = (ty * width + tx) as usize;
                    if s < steps
                        && (!scratch.is_open_xy(tile, tx, ty, gen_id, &ground, start, goal, shun)
                            || scratch.lost_on(tile, gen_id, dangers, fire, tile_frames, hp) > worst)
                    {
                        clear = false;
                        break;
                    }
                    if track_cells {
                        let b_open = scratch.tile_mask_xy(tile, tx, ty, gen_id, &ground);
                        if tile == goal && b_open == 0 {
                            cur_mask = 0;
                        } else if s == 1 && path[anchor] == start && cur_mask == 0 {
                            cur_mask = b_open;
                        } else {
                            let reached =
                                flood_4x4(b_open, step_seeds(cur_mask, (tx - px, ty - py)));
                            if reached == 0 {
                                clear = false;
                                break;
                            }
                            cur_mask = reached;
                        }
                    }
                    px = tx;
                    py = ty;
                }
                if clear && track_cells && path_masks[k] != 0 && (cur_mask & path_masks[k]) == 0 {
                    clear = false;
                }
                if clear {
                    best = k;
                }
            }
            anchor = best;
            let (tx, ty) = path_xy[anchor];
            turns.push(if path[anchor] == goal {
                to
            } else {
                ground.cell_of_mask(tx, ty, path_masks[anchor])
            });
        }
        if turns.last() != Some(&to) {
            turns.push(to);
        }
        let path = path_xy
            .iter()
            .map(|&(x, y)| ((x * TILE + TILE / 2) as u16, (y * TILE + TILE / 2) as u16))
            .collect();
        Some(Way {
            turns,
            lost,
            passes,
            path,
        })
    })
}

#[cfg(all(test, tests_sim_commander))]
mod fast_path_tests {
    use super::*;

    fn reference_step_seeds(a_mask: u16, step: (i32, i32)) -> u16 {
        if a_mask == 0 {
            return 0;
        }
        let lx_range = match step.0 {
            1 => 3..=3,
            -1 => 0..=0,
            _ => 0..=3,
        };
        let ly_range = match step.1 {
            1 => 3..=3,
            -1 => 0..=0,
            _ => 0..=3,
        };
        let mut seeds = 0u16;
        for ly in ly_range {
            for lx in lx_range.clone() {
                if (a_mask & (1u16 << (ly * TILE + lx))) == 0 {
                    continue;
                }
                let bx_range = match step.0 {
                    1 => 0..=0,
                    -1 => 3..=3,
                    _ => (lx - 1).max(0)..=(lx + 1).min(TILE - 1),
                };
                let by_range = match step.1 {
                    1 => 0..=0,
                    -1 => 3..=3,
                    _ => (ly - 1).max(0)..=(ly + 1).min(TILE - 1),
                };
                for by in by_range {
                    for bx in bx_range.clone() {
                        seeds |= 1u16 << (by * TILE + bx);
                    }
                }
            }
        }
        seeds
    }

    #[test]
    fn step_seeds_bitwise_matches_reference_exhaustively() {
        for step in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
            (0, 0),
        ] {
            for mask in 0..=u16::MAX {
                assert_eq!(
                    step_seeds(mask, step),
                    reference_step_seeds(mask, step),
                    "mismatch for mask={mask:#06x} step={step:?}"
                );
            }
        }
    }

    #[test]
    fn stands_mask_4x4_matches_cell_by_cell_with_and_without_bridges() {
        use std::sync::Arc;
        let width = 10u16;
        let height = 10u16;
        let mut zones = vec![0u32; usize::from(width) * usize::from(height)];
        for y in 0..height {
            for x in 0..width {
                zones[usize::from(y) * usize::from(width) + usize::from(x)] =
                    if (x + y * 3) % 3 == 0 { 7 } else { 2 };
            }
        }
        let plain = ZoneMap::new(zones.clone(), None, width, height);
        let mut redirect = vec![None; usize::from(width) * usize::from(height)];
        redirect[5 * usize::from(width) + 5] = Some((0, 0));
        redirect[9 * usize::from(width) + 9] = Some((0, 0));
        let bridged = ZoneMap::new(zones, Some(Arc::from(redirect)), width, height);

        for map in [&plain, &bridged] {
            let reach = Reach::new(crate::rules::locomotor_type::MovementZone::Normal, 7);
            let ground = Ground {
                reach: Some(reach),
                map: Some(map),
                bounds: None,
                cells: (i32::from(width), i32::from(height)),
            };
            for ty in -1..=3 {
                for tx in -1..=3 {
                    let mut expected = 0u16;
                    for ly in 0..TILE {
                        for lx in 0..TILE {
                            if ground.stands(tx * TILE + lx, ty * TILE + ly) {
                                expected |= 1u16 << (ly * TILE + lx);
                            }
                        }
                    }
                    assert_eq!(ground.stands_mask(tx, ty), expected, "tile ({tx}, {ty})");
                }
            }
        }
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "route_tests.rs"]
mod tests;
