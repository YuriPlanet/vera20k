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
        let mut threats = Vec::new();
        let mut reaches = Vec::new();
        for object in memory.objects.values() {
            if let Some(profile) = profiles.get(object.type_id)
                && (profile.kind == Kind::Defense || object.garrisoned(profile))
            {
                let threat = Threat {
                    cell: object.cell,
                    type_id: object.type_id,
                    hp: object.hp,
                    defense: true,
                    repulse: false,
                    cargo: object.cargo.clone(),
                };
                reaches.push(threat.range(profiles) + MARGIN);
                threats.push(threat);
            }
        }
        for enemy in &view.seen {
            // An aircraft that reloads at an airfield strikes where it is
            // sent, not where it was seen.
            if let Some(profile) = profiles.get(enemy.type_id)
                && enemy.kind.fights()
                && !profile.airport_bound
            {
                threats.push(Threat {
                    cell: enemy.cell,
                    type_id: enemy.type_id,
                    hp: enemy.hp,
                    defense: false,
                    repulse: false,
                    cargo: Vec::new(),
                });
                reaches.push(profile.range + MARGIN);
            }
        }
        for repulse in repulses {
            for &(type_id, hp) in &repulse.enemy {
                if let Some(profile) = profiles.get(type_id) {
                    threats.push(Threat {
                        cell: repulse.cell,
                        type_id,
                        hp,
                        defense: false,
                        repulse: true,
                        cargo: Vec::new(),
                    });
                    reaches.push(profile.range + MARGIN + REPULSE_SPREAD);
                }
            }
        }
        let cells = (i32::from(view.map_size.0), i32::from(view.map_size.1));
        Self::cover(threats, &reaches, cells)
    }

    /// The tiles of a map of `cells` that each of `threats` reaches, its
    /// fire carrying `reaches` cells.
    fn cover(mut threats: Vec<Threat>, reaches: &[i32], cells: (i32, i32)) -> Self {
        threats.truncate(usize::from(u16::MAX));
        let width = (cells.0 + TILE - 1) / TILE;
        let height = (cells.1 + TILE - 1) / TILE;
        let tiles = (width.max(0) * height.max(0)) as usize;
        let mut pairs: Vec<(u32, u16)> = Vec::new();
        for (index, threat) in threats.iter().enumerate() {
            let reach = reaches[index];
            let (cx, cy) = (i32::from(threat.cell.0), i32::from(threat.cell.1));
            let rows = ((cy - reach).max(0) / TILE)..=((cy + reach) / TILE).min(height - 1);
            for ty in rows {
                for tx in ((cx - reach).max(0) / TILE)..=((cx + reach) / TILE).min(width - 1) {
                    // The tile's cell nearest the threat.
                    let nx = cx.clamp(tx * TILE, tx * TILE + TILE - 1);
                    let ny = cy.clamp(ty * TILE, ty * TILE + TILE - 1);
                    if (nx - cx) * (nx - cx) + (ny - cy) * (ny - cy) <= reach * reach {
                        pairs.push(((ty * width + tx) as u32, index as u16));
                    }
                }
            }
        }
        pairs.sort_unstable();
        let mut start = vec![0u32; tiles + 1];
        for &(tile, _) in &pairs {
            start[tile as usize + 1] += 1;
        }
        for index in 0..tiles {
            start[index + 1] += start[index];
        }
        let list = pairs.into_iter().map(|(_, threat)| threat).collect();
        Self {
            threats,
            width,
            height,
            cells,
            start,
            list,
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

    /// Whether tile `(tx, ty)` has ground to stand on.
    fn open(&self, tx: i32, ty: i32) -> bool {
        (0..TILE * TILE).any(|i| self.stands(tx * TILE + i % TILE, ty * TILE + i / TILE))
    }

    /// Whether a unit steps from tile `a` to its neighbour `step` away: a
    /// cell of `a`'s side facing it stands next to one of it.
    fn linked(&self, a: (i32, i32), step: (i32, i32)) -> bool {
        let (x0, y0) = (a.0 * TILE, a.1 * TILE);
        let (bx, by) = ((a.0 + step.0) * TILE, (a.1 + step.1) * TILE);
        let in_b = |x: i32, y: i32| x >= bx && x < bx + TILE && y >= by && y < by + TILE;
        for i in 0..TILE {
            for j in 0..TILE {
                let facing = (step.0 != 1 || i == TILE - 1)
                    && (step.0 != -1 || i == 0)
                    && (step.1 != 1 || j == TILE - 1)
                    && (step.1 != -1 || j == 0);
                let (x, y) = (x0 + i, y0 + j);
                if !facing || !self.stands(x, y) {
                    continue;
                }
                for ny in -1..=1 {
                    for nx in -1..=1 {
                        if in_b(x + nx, y + ny) && self.stands(x + nx, y + ny) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// The cell of tile `(tx, ty)` to send a unit to: the one it stands on
    /// nearest the tile's middle.
    fn cell_of(&self, tx: i32, ty: i32) -> (u16, u16) {
        let middle = (tx * TILE + TILE / 2, ty * TILE + TILE / 2);
        (0..TILE * TILE)
            .map(|i| (tx * TILE + i % TILE, ty * TILE + i / TILE))
            .filter(|&(x, y)| self.stands(x, y))
            .min_by_key(|&(x, y)| ((x - middle.0).pow(2) + (y - middle.1).pow(2), y, x))
            .map_or(
                (middle.0.max(0) as u16, middle.1.max(0) as u16),
                |(x, y)| (x as u16, y as u16),
            )
    }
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
    let ground = Ground {
        reach,
        map: reach.and_then(|reach| sim.map.zone_grid.as_ref()?.map_for(reach.zone())),
        bounds: sim.playfield_bounds(),
        cells: dangers.cells,
    };
    let (width, height) = (dangers.width, dangers.height);
    let start = dangers.tile_of(from)?;
    let goal = dangers.tile_of(to)?;
    let tiles = (width * height) as usize;
    let hp = hp.max(1);
    // Per mille of the unit's health lost crossing a tile straight.
    let lost_on = |tile: usize| -> i64 {
        let fire: i64 = dangers
            .covering(tile)
            .iter()
            .map(|&threat| fire.get(usize::from(threat)).copied().unwrap_or(0))
            .sum();
        fire * TILE_FRAMES / hp
    };
    let xy = |tile: usize| ((tile as i32) % width, (tile as i32) / width);
    let (gx, gy) = xy(goal);
    let guess = |tile: usize| -> i64 {
        let (x, y) = xy(tile);
        let (dx, dy) = (i64::from((x - gx).abs()), i64::from((y - gy).abs()));
        STRAIGHT * dx.max(dy) + (DIAGONAL - STRAIGHT) * dx.min(dy)
    };
    // 0: not looked at, 1: open, 2: closed.
    let mut open = vec![0u8; tiles];
    let mut is_open = |tile: usize| -> bool {
        if tile == start || tile == goal {
            return true;
        }
        if open[tile] == 0 {
            let (x, y) = xy(tile);
            let middle = (x * TILE + TILE / 2, y * TILE + TILE / 2);
            let shunned = shun.iter().any(|&(cell, radius)| {
                let (dx, dy) = (middle.0 - i32::from(cell.0), middle.1 - i32::from(cell.1));
                dx * dx + dy * dy <= radius * radius
            });
            open[tile] = if !shunned && ground.open(x, y) { 1 } else { 2 };
        }
        open[tile] == 1
    };
    let mut cost = vec![i64::MAX; tiles];
    let mut came = vec![u32::MAX; tiles];
    let mut heap = BinaryHeap::new();
    cost[start] = 0;
    heap.push(Reverse((guess(start), start)));
    let mut visits = 0usize;
    let mut found = false;
    while let Some(Reverse((estimate, tile))) = heap.pop() {
        // A tile reached again more cheaply since it was queued.
        if estimate - guess(tile) > cost[tile] {
            continue;
        }
        if tile == goal {
            found = true;
            break;
        }
        visits += 1;
        if visits > MOST_VISITS {
            break;
        }
        let (x, y) = xy(tile);
        let here = cost[tile];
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
            if !is_open(next) {
                continue;
            }
            let diagonal = dx != 0 && dy != 0;
            let step = if diagonal { DIAGONAL } else { STRAIGHT };
            let total = here + step + lost_on(next) * step / STRAIGHT * DEATH / 1000;
            if total >= cost[next] {
                continue;
            }
            // Ground that does not join (a cliff, a river) is no step.
            let linked =
                next == goal || tile == start || reach.is_none() || ground.linked((x, y), (dx, dy));
            if !linked {
                continue;
            }
            cost[next] = total;
            came[next] = tile as u32;
            heap.push(Reverse((total + guess(next), next)));
        }
    }
    if !found {
        return None;
    }
    let mut path = vec![goal];
    while let Some(&last) = path.last() {
        if last == start {
            break;
        }
        let previous = came[last];
        if previous == u32::MAX {
            return None;
        }
        path.push(previous as usize);
    }
    path.reverse();
    let mut lost = 0;
    let mut passes: Vec<u16> = Vec::new();
    for &tile in &path {
        lost += lost_on(tile);
        for &threat in dangers.covering(tile) {
            if fire.get(usize::from(threat)).is_some_and(|&fire| fire > 0)
                && !passes.contains(&threat)
            {
                passes.push(threat);
            }
        }
    }
    passes.sort_unstable();
    // The turns: from each one, the farthest tile of the path, at most
    // `LONGEST_LEG` on, that a straight line reaches over open tiles no
    // more dangerous than the path's own.
    let mut turns = Vec::new();
    let mut anchor = 0;
    while anchor + 1 < path.len() {
        let mut best = anchor + 1;
        let mut worst = lost_on(path[anchor + 1]);
        for k in anchor + 2..path.len().min(anchor + LONGEST_LEG + 1) {
            worst = worst.max(lost_on(path[k]));
            let (ax, ay) = xy(path[anchor]);
            let (kx, ky) = xy(path[k]);
            let steps = (kx - ax).abs().max((ky - ay).abs());
            let clear = (1..steps).all(|s| {
                let tx = ax + (kx - ax) * s / steps;
                let ty = ay + (ky - ay) * s / steps;
                let tile = (ty * width + tx) as usize;
                is_open(tile) && lost_on(tile) <= worst
            });
            if clear {
                best = k;
            }
        }
        anchor = best;
        let (tx, ty) = xy(path[anchor]);
        turns.push(if path[anchor] == goal {
            to
        } else {
            ground.cell_of(tx, ty)
        });
    }
    if turns.last() != Some(&to) {
        turns.push(to);
    }
    let path = path
        .iter()
        .map(|&tile| {
            let (x, y) = xy(tile);
            ((x * TILE + TILE / 2) as u16, (y * TILE + TILE / 2) as u16)
        })
        .collect();
    Some(Way {
        turns,
        lost,
        passes,
        path,
    })
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "route_tests.rs"]
mod tests;
