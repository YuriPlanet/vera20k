//! VERA extension: planned towns, the Town Style Extra's second choice.
//!
//! The classic urban pass grows a ragged patch of pavement, crosses
//! it with roads where its probes happen to pass and drops buildings on
//! random cells of it, so its towns read as scattered rather than built.
//! A planned town is laid out the way authored maps draw theirs:
//!
//! 1. a site: a town grows block by block over flat, free ground at one
//!    level, away from the starts and the other towns, from the seed whose
//!    town grows largest; the first town is the largest and nearest the
//!    middle of the map, later ones are villages;
//! 2. streets: a street round every block, all blocks the same size, each
//!    meeting drawn with the road set's own crossing and T-junction pieces;
//! 3. blocks: each a ring of pavement round a core whose buildings stand
//!    along the block's sides, facing the streets, larger buildings toward
//!    the middle of the town and smaller ones at its edge; a few blocks are
//!    parks with benches, and the middle block of a large town is a square
//!    with a monument;
//! 4. street furniture at an even spacing along the pavement ring: the
//!    town's one or two kinds of kerb props, its street trees, traffic
//!    lights on the downtown corners and its people on the pavement.
//!
//! The pass draws only from the stream it is given; the caller keeps the map's
//! own stream where the urban pass would have left it.

use super::carve::stamp_iso_block;
use super::shore::TileBlocks;
use super::trees::RecalcRock;
use super::urban_areas::{UrbanCatalog, UrbanObject, UrbanStructure};
use crate::map::entities::EntityCategory;
use crate::map::playfield::PlayfieldBounds;
use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;
use crate::map::rmg::{RmgConstructionPhase, RmgConstructionTrace};

/// Road width in cells: every straight and junction piece of the paved road
/// set is three cells across.
const ROAD: i32 = 3;
/// The side of a block between two streets: a ring of pavement round a core
/// of five cells, room for a row of buildings two deep along each side, or
/// one large building.
const BLOCK: i32 = 7;
/// From one street to the next.
const PITCH: i32 = ROAD + BLOCK;
/// Ground beyond the outer streets the site must also have free: room for
/// the edge of the pavement to blend into the land round it.
const MARGIN: i32 = 1;
/// A town keeps this far from every start, in cells.
const START_CLEARANCE: i32 = 12;
/// And this far from another town, past their margins.
const TOWN_GAP: i32 = 4;
/// Building tries per anchor on a block's sides.
const SIDE_TRIES: i32 = 6;
/// Kerb props and street trees stand every this many cells along a
/// pavement ring.
const FURNITURE_STEP: i32 = 4;
/// About one block in this many of a town of four or more is a park.
const PARK_ONE_IN: i32 = 7;

/// The pieces of the paved road set (`PavedRoads`) a town draws, by offset.
/// An x-street runs along x (north-west to south-east on screen), a y-street
/// along y. The classic pass uses the
/// straights, the crossing and the two T-junctions on an x-street; the
/// others are named from their art.
const ROAD_ALONG_X: i32 = 0;
const ROAD_ALONG_Y: i32 = 1;
/// A crossing with zebra crossings, for the middle of a town.
const ROAD_CROSSWALK: i32 = 2;
const ROAD_CROSSING: i32 = 3;
/// An x-street with a y-street leaving it toward +y.
const ROAD_T_TO_PLUS_Y: i32 = 5;
/// A y-street an x-street from -x ends on.
const ROAD_T_FROM_MINUS_X: i32 = 6;
/// An x-street a y-street from -y ends on.
const ROAD_T_FROM_MINUS_Y: i32 = 7;
/// A y-street with an x-street leaving it toward +x.
const ROAD_T_TO_PLUS_X: i32 = 8;
/// Road ends (`PavedRoadEnds`): the ends of an x-street.
const END_PLUS_X: i32 = 0;
const END_MINUS_X: i32 = 2;

/// What the pass reads.
#[derive(Debug, Clone, Copy)]
pub struct PlannedArgs {
    /// The Buildings value, 1..=100: how much of the open land the towns
    /// take.
    pub fill: i32,
    /// The Civilians slider; 0 stands no people in the streets.
    pub civilian_amount: i32,
}

/// Everything the pass borrows.
pub struct PlannedCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a mut RmgScratch,
    pub ids: &'a TileIds,
    pub blocks: &'a dyn TileBlocks,
    pub rng: &'a mut RmgRng,
    pub playfield: &'a PlayfieldBounds,
    pub recalc_rock: &'a RecalcRock,
    pub catalog: &'a UrbanCatalog,
    /// The start cells, `(slot, x, y)`.
    pub starts: &'a [(u8, u16, u16)],
}

/// The objects placed and their constructor events, as the urban pass gives
/// them.
pub struct PlannedOutput<'a> {
    pub objects: &'a mut Vec<UrbanObject>,
    pub trace: &'a mut RmgConstructionTrace,
    pub entity_base: usize,
    pub trees: &'a mut Vec<(String, i16, i16)>,
}

/// One town: the corner of its lattice (the first cell of the streets round
/// its seed block) and its blocks, by lattice index from the seed block.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Town {
    x: i32,
    y: i32,
    /// The ground level of its streets.
    level: i64,
    blocks: Vec<(i32, i32)>,
}

impl Town {
    /// The first cell of y-street `i` (its x) and of x-street `j` (its y).
    fn street_x(&self, i: i32) -> i32 {
        self.x + i * PITCH
    }

    fn street_y(&self, j: i32) -> i32 {
        self.y + j * PITCH
    }

    fn has(&self, i: i32, j: i32) -> bool {
        self.blocks.contains(&(i, j))
    }

    /// Block `(i, j)`'s own cells, `(x0, y0, x1, y1)` exclusive.
    fn block(&self, i: i32, j: i32) -> (i32, i32, i32, i32) {
        let x0 = self.street_x(i) + ROAD;
        let y0 = self.street_y(j) + ROAD;
        (x0, y0, x0 + BLOCK, y0 + BLOCK)
    }

    /// Block `(i, j)` with the streets on all four sides of it.
    fn lot(&self, i: i32, j: i32) -> (i32, i32, i32, i32) {
        let (x0, y0) = (self.street_x(i), self.street_y(j));
        (x0, y0, x0 + PITCH + ROAD, y0 + PITCH + ROAD)
    }

    /// The lattice middle of the town, in block units.
    fn middle(&self) -> (f64, f64) {
        let n = self.blocks.len().max(1) as f64;
        let sx: f64 = self.blocks.iter().map(|&(i, _)| f64::from(i)).sum();
        let sy: f64 = self.blocks.iter().map(|&(_, j)| f64::from(j)).sum();
        (sx / n, sy / n)
    }
}

fn grow_rect((x0, y0, x1, y1): (i32, i32, i32, i32), by: i32) -> (i32, i32, i32, i32) {
    (x0 - by, y0 - by, x1 + by, y1 + by)
}

/// Whether the theater has what a planned town draws: the road set with the
/// shapes [`run`] assumes. Where it does not, the caller keeps the urban
/// pass.
pub fn supported(ids: &TileIds, blocks: &dyn TileBlocks) -> bool {
    let shape = |tile: i32, w: i32, h: i32| {
        tile > 0
            && blocks
                .block(tile)
                .is_some_and(|block| block.width == w && block.height == h)
    };
    ids.pave > 0
        && shape(ids.paved_roads + ROAD_ALONG_X, 1, ROAD)
        && shape(ids.paved_roads + ROAD_ALONG_Y, ROAD, 1)
        && [
            ROAD_CROSSWALK,
            ROAD_CROSSING,
            ROAD_T_TO_PLUS_Y,
            ROAD_T_FROM_MINUS_X,
            ROAD_T_FROM_MINUS_Y,
            ROAD_T_TO_PLUS_X,
        ]
        .into_iter()
        .all(|piece| shape(ids.paved_roads + piece, ROAD, ROAD))
        && shape(ids.paved_road_ends + END_PLUS_X, 1, ROAD)
        && shape(ids.paved_road_ends + END_MINUS_X, 1, ROAD)
}

/// Lay out the towns the Buildings value asks for. Returns how many it built.
pub fn run(ctx: &mut PlannedCtx<'_>, args: &PlannedArgs, out: &mut PlannedOutput<'_>) -> usize {
    let map = SiteMap::new(ctx);
    let mut wanted = wanted_blocks(map.open_cells, args.fill);
    let mut towns: Vec<Town> = Vec::new();
    // The cells the towns built so far keep, with the gap between towns.
    let mut taken: Vec<(i32, i32, i32, i32)> = Vec::new();
    while wanted > 0 {
        // The first town is the largest; later ones are villages of the
        // blocks still wanted.
        let most = if towns.is_empty() {
            wanted.min(MAX_TOWN_BLOCKS)
        } else {
            wanted.min(MAX_VILLAGE_BLOCKS)
        };
        let Some(town) = found_town(ctx, &map, &taken, towns.is_empty(), most) else {
            break;
        };
        wanted -= town.blocks.len() as i32;
        for &(i, j) in &town.blocks {
            taken.push(grow_rect(town.lot(i, j), MARGIN));
        }
        towns.push(town);
    }
    for (index, town) in towns.iter().enumerate() {
        build_town(ctx, &map, args, out, town, index);
    }
    towns.len()
}

/// The share of a block's own cells that must be free; the others keep
/// their ground (a rise, a rock, an ore field) and no building.
const BLOCK_FREE_PERCENT: i64 = 60;
/// A street may cross one cell of ore in this many, which it paves over.
const STRAY_ORE_SHARE: i64 = 12;

/// The most blocks the first town takes, and each later one.
const MAX_TOWN_BLOCKS: i32 = 30;
const MAX_VILLAGE_BLOCKS: i32 = 6;

/// Blocks the towns of a Buildings value take, over all of them: at 100
/// about a third of the open land, one block at 1.
fn wanted_blocks(open_cells: i64, fill: i32) -> i32 {
    let full = (open_cells / 3 / i64::from(PITCH * PITCH)).max(1);
    let fill = i64::from(fill.clamp(1, 100));
    (1 + (fill - 1) * (full - 1) / 99) as i32
}

/// Where a town may stand: free flat ground and its level, as summed tables
/// so a rectangle answers at once.
struct SiteMap {
    width: i32,
    /// Summed count of free cells, of their levels and of their squared
    /// levels: a rectangle whose count is its area and whose levels have no
    /// spread is free ground at one level.
    free: Vec<i64>,
    level: Vec<i64>,
    level_sq: Vec<i64>,
    /// Summed count of the free cells that hold ore: a town paves over a
    /// stray cell of ore, never a field.
    ore: Vec<i64>,
    open_cells: i64,
    centre: (i32, i32),
}

impl SiteMap {
    fn new(ctx: &mut PlannedCtx<'_>) -> Self {
        let width = ctx.grid.width() as i32;
        let stride = (width + 1) as usize;
        let mut free = vec![0i64; stride * stride];
        let mut level = vec![0i64; stride * stride];
        let mut level_sq = vec![0i64; stride * stride];
        let mut ore = vec![0i64; stride * stride];
        let mut open_cells = 0;
        let (mut sum_x, mut sum_y, mut count) = (0i64, 0i64, 0i64);
        let at = |x: i32, y: i32| (y as usize) * stride + x as usize;
        for y in 0..width {
            for x in 0..width {
                let (ok, z, stray) = match free_cell(ctx, x, y) {
                    Some((z, stray)) => (1, i64::from(z), i64::from(stray)),
                    None => (0, 0, 0),
                };
                if ctx.grid.is_valid(x, y) {
                    sum_x += i64::from(x);
                    sum_y += i64::from(y);
                    count += 1;
                }
                open_cells += ok;
                let here = at(x + 1, y + 1);
                let (up, left, diag) = (at(x + 1, y), at(x, y + 1), at(x, y));
                free[here] = ok + free[up] + free[left] - free[diag];
                level[here] = z + level[up] + level[left] - level[diag];
                level_sq[here] = z * z + level_sq[up] + level_sq[left] - level_sq[diag];
                ore[here] = stray + ore[up] + ore[left] - ore[diag];
            }
        }
        let centre = if count > 0 {
            ((sum_x / count) as i32, (sum_y / count) as i32)
        } else {
            (width / 2, width / 2)
        };
        Self {
            width,
            free,
            level,
            level_sq,
            ore,
            open_cells,
            centre,
        }
    }

    fn sum(&self, table: &[i64], (x0, y0, x1, y1): (i32, i32, i32, i32)) -> i64 {
        let stride = (self.width + 1) as usize;
        let at = |x: i32, y: i32| (y as usize) * stride + x as usize;
        table[at(x1, y1)] - table[at(x0, y1)] - table[at(x1, y0)] + table[at(x0, y0)]
    }

    fn inside(&self, (x0, y0, x1, y1): (i32, i32, i32, i32)) -> bool {
        x0 >= 0 && y0 >= 0 && x1 <= self.width && y1 <= self.width && x1 > x0 && y1 > y0
    }

    /// The level of a rectangle that is all free ground at one level.
    fn level_of(&self, rect: (i32, i32, i32, i32)) -> Option<i64> {
        if !self.inside(rect) {
            return None;
        }
        let (x0, y0, x1, y1) = rect;
        let area = i64::from((x1 - x0) * (y1 - y0));
        if self.sum(&self.free, rect) != area || self.sum(&self.ore, rect) * STRAY_ORE_SHARE > area
        {
            return None;
        }
        // No spread: area * sum(z^2) == sum(z)^2 only when every level is
        // the same.
        let sum = self.sum(&self.level, rect);
        if sum * sum != self.sum(&self.level_sq, rect) * area {
            return None;
        }
        Some(sum / area)
    }

    /// Whether one cell is free ground at `level`; with `ore`, a cell of
    /// ore counts as free.
    fn free_at(&self, x: i32, y: i32, level: i64, ore: bool) -> bool {
        let cell = (x, y, x + 1, y + 1);
        self.inside(cell)
            && self.sum(&self.free, cell) == 1
            && self.sum(&self.level, cell) == level
            && (ore || self.sum(&self.ore, cell) == 0)
    }

    /// Free cells in a rectangle, clipped to the map.
    fn free_in(&self, (x0, y0, x1, y1): (i32, i32, i32, i32)) -> i64 {
        let rect = (
            x0.clamp(0, self.width),
            y0.clamp(0, self.width),
            x1.clamp(0, self.width),
            y1.clamp(0, self.width),
        );
        if rect.2 <= rect.0 || rect.3 <= rect.1 {
            return 0;
        }
        self.sum(&self.free, rect)
    }
}

/// The level of a cell a town may cover and whether it holds ore, `None`
/// where it may not: in the playfield, open ground (clear or a ground
/// patch), flat and free, not locked by an earlier stage (the start bases,
/// the water and the tech buildings) and not rock.
fn free_cell(ctx: &mut PlannedCtx<'_>, x: i32, y: i32) -> Option<(u8, bool)> {
    if !ctx.grid.is_valid(x, y) || !ctx.scratch.in_diamond(x, y) {
        return None;
    }
    let cell = *ctx.grid.cell_native(x, y);
    let ok = ctx.ids.is_open_ground(cell.tile)
        && cell.slope == 0
        && !cell.occupied
        && !ctx.scratch.get(x, y).water_lock
        && !ctx.recalc_rock.get(x, y)
        && ctx
            .playfield
            .contains_height_aware_packed(x, y, cell.level as i8, cell.slope);
    ok.then_some((cell.level, cell.overlay != -1))
}

fn overlaps(a: (i32, i32, i32, i32), b: (i32, i32, i32, i32), gap: i32) -> bool {
    a.0 < b.2 + gap && b.0 < a.2 + gap && a.1 < b.3 + gap && b.1 < a.3 + gap
}

fn near_start(ctx: &PlannedCtx<'_>, rect: (i32, i32, i32, i32)) -> bool {
    ctx.starts.iter().any(|&(_, sx, sy)| {
        let (sx, sy) = (i32::from(sx), i32::from(sy));
        let dx = (rect.0 - sx).max(sx - rect.2 + 1).max(0);
        let dy = (rect.1 - sy).max(sy - rect.3 + 1).max(0);
        dx.max(dy) < START_CLEARANCE
    })
}

fn dist_sq(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    dx * dx + dy * dy
}

/// Whether block `(i, j)` of a lattice at `origin` may join a town at
/// `level`: its lot and margin free at that level, clear of the starts and
/// the other towns.
fn lot_fits(
    ctx: &PlannedCtx<'_>,
    map: &SiteMap,
    taken: &[(i32, i32, i32, i32)],
    town: &Town,
    (i, j): (i32, i32),
    level: Option<i64>,
) -> Option<i64> {
    let lot = town.lot(i, j);
    let (x0, y0, x1, y1) = lot;
    // The four streets round the block: free ground at one level.
    let streets = [
        (x0, y0, x1, y0 + ROAD),
        (x0, y1 - ROAD, x1, y1),
        (x0, y0 + ROAD, x0 + ROAD, y1 - ROAD),
        (x1 - ROAD, y0 + ROAD, x1, y1 - ROAD),
    ];
    let here = map.level_of(streets[0])?;
    if level.is_some_and(|level| level != here)
        || streets[1..]
            .iter()
            .any(|&street| map.level_of(street) != Some(here))
    {
        return None;
    }
    // The block inside: mostly free; what is not keeps its ground.
    let block = town.block(i, j);
    let open = map.free_in(block) - map.sum(&map.ore, block);
    if open * 100 < i64::from(BLOCK * BLOCK) * BLOCK_FREE_PERCENT {
        return None;
    }
    let site = grow_rect(lot, MARGIN);
    if near_start(ctx, site) || taken.iter().any(|&other| overlaps(site, other, TOWN_GAP)) {
        return None;
    }
    Some(here)
}

/// A town of up to `most` blocks. Every lot that fits seeds a trial town,
/// grown block by block over the free land at its level, nearest blocks
/// first; the seed whose town grows largest wins, then the one with the most
/// free land round it, then (for the first town) the one nearest the middle
/// of the map or (for later ones) the one farthest from the towns built.
fn found_town(
    ctx: &mut PlannedCtx<'_>,
    map: &SiteMap,
    taken: &[(i32, i32, i32, i32)],
    first: bool,
    most: i32,
) -> Option<Town> {
    let (ox, oy) = (ctx.rng.uniform(0, 1), ctx.rng.uniform(0, 1));
    let mut best: Option<((usize, i64), Town)> = None;
    let reach = PITCH * 2;
    for y in (MARGIN + oy..map.width - PITCH - ROAD - MARGIN).step_by(2) {
        for x in (MARGIN + ox..map.width - PITCH - ROAD - MARGIN).step_by(2) {
            let mut seed = Town {
                x,
                y,
                level: 0,
                blocks: Vec::new(),
            };
            let Some(level) = lot_fits(ctx, map, taken, &seed, (0, 0), None) else {
                continue;
            };
            seed.level = level;
            let (cx, cy) = (x + PITCH / 2, y + PITCH / 2);
            let room = map.free_in((cx - reach, cy - reach, cx + reach, cy + reach));
            let place = if first {
                -dist_sq((cx, cy), map.centre) / 4
            } else {
                taken
                    .iter()
                    .map(|&(x0, y0, x1, y1)| dist_sq((cx, cy), ((x0 + x1) / 2, (y0 + y1) / 2)))
                    .min()
                    .unwrap_or(0)
                    .min(i64::from(PITCH * PITCH * 16))
            };
            let location = room * 4 + place;
            // Growth makes no random draws. Skip it if even a full town
            // here could not beat the current choice.
            if best
                .as_ref()
                .is_some_and(|(held, _)| *held >= (most as usize, location))
            {
                continue;
            }
            let town = grow(ctx, map, taken, seed, level, most);
            let score = (town.blocks.len(), location);
            if best.as_ref().is_none_or(|(held, _)| score > *held) {
                best = Some((score, town));
            }
        }
    }
    best.map(|(_, town)| town)
}

/// Grow a town from its seed block: the free neighbour nearest the seed
/// joins next (the lattice ring, then the order the blocks joined), up to
/// `most` blocks.
fn grow(
    ctx: &PlannedCtx<'_>,
    map: &SiteMap,
    taken: &[(i32, i32, i32, i32)],
    mut town: Town,
    level: i64,
    most: i32,
) -> Town {
    town.blocks.push((0, 0));
    let mut refused: Vec<(i32, i32)> = Vec::new();
    while (town.blocks.len() as i32) < most {
        let mut next_block: Option<((i32, i32), i32)> = None;
        for &(i, j) in &town.blocks {
            for next in [(i + 1, j), (i, j + 1), (i - 1, j), (i, j - 1)] {
                let ring = next.0.abs().max(next.1.abs());
                if town.has(next.0, next.1)
                    || refused.contains(&next)
                    || next_block.is_some_and(|(_, held)| held <= ring)
                {
                    continue;
                }
                if lot_fits(ctx, map, taken, &town, next, Some(level)).is_some() {
                    next_block = Some((next, ring));
                } else {
                    refused.push(next);
                }
            }
        }
        let Some((next, _)) = next_block else {
            break;
        };
        town.blocks.push(next);
    }
    town
}

/// What a block is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockKind {
    Buildings,
    Park,
    Square,
}

fn build_town(
    ctx: &mut PlannedCtx<'_>,
    map: &SiteMap,
    args: &PlannedArgs,
    out: &mut PlannedOutput<'_>,
    town: &Town,
    index: usize,
) {
    // The town's lots are its own: later stages keep off them and their
    // margin, as they keep off the urban pass's districts.
    for &(i, j) in &town.blocks {
        let (x0, y0, x1, y1) = grow_rect(town.lot(i, j), MARGIN);
        for y in y0..y1 {
            for x in x0..x1 {
                if ctx.grid.is_valid(x, y) {
                    ctx.scratch.get_mut(x, y).water_lock = true;
                }
            }
        }
        // The streets and the block's free cells at the town's level take
        // pavement; a stray ore cell under them goes.
        let (x0, y0, x1, y1) = town.lot(i, j);
        let (bx0, by0, bx1, by1) = town.block(i, j);
        for y in y0..y1 {
            for x in x0..x1 {
                let street = x < bx0 || x >= bx1 || y < by0 || y >= by1;
                if !map.free_at(x, y, town.level, street) {
                    continue;
                }
                let cell = ctx.grid.cell_native_mut(x, y);
                cell.tile = ctx.ids.pave;
                cell.sub_tile = 0;
                cell.overlay = -1;
                cell.density = 0;
            }
        }
    }
    lay_streets(ctx, map, town);

    let blocks = town.blocks.len();
    let (mx, my) = town.middle();
    // The block nearest the middle is the square of a large town.
    let square = (blocks >= 9).then(|| {
        *town
            .blocks
            .iter()
            .min_by(|a, b| {
                let d = |&(i, j): &(i32, i32)| {
                    let (dx, dy) = (f64::from(i) - mx, f64::from(j) - my);
                    dx * dx + dy * dy
                };
                d(a).total_cmp(&d(b))
            })
            .unwrap()
    });
    let reach = town
        .blocks
        .iter()
        .map(|&(i, j)| (f64::from(i) - mx).abs().max((f64::from(j) - my).abs()))
        .fold(1.0f64, f64::max);
    // The street furniture: one or two kinds a town, so its streets match.
    let kerb: Vec<UrbanStructure> = {
        let list = &ctx.catalog.kerb;
        let mut kinds = Vec::new();
        for _ in 0..2.min(list.len()) {
            let pick = list[ctx.rng.uniform(0, list.len() as i32 - 1) as usize].clone();
            if !kinds.contains(&pick) {
                kinds.push(pick);
            }
        }
        kinds
    };
    let light = (!ctx.catalog.traffic_lights.is_empty()).then(|| {
        let list = &ctx.catalog.traffic_lights;
        list[ctx.rng.uniform(0, list.len() as i32 - 1) as usize].clone()
    });
    let tree = (!ctx.catalog.trees.is_empty()).then(|| {
        let pick = ctx.rng.uniform(0, ctx.catalog.trees.len() as i32 - 1) as usize;
        ctx.catalog.trees[pick].clone()
    });
    for &(i, j) in &town.blocks {
        let kind = if square == Some((i, j)) {
            BlockKind::Square
        } else if blocks >= 4 && ctx.rng.uniform(1, PARK_ONE_IN) == 1 {
            BlockKind::Park
        } else {
            BlockKind::Buildings
        };
        // 0 at the middle of the town, 1 at its edge.
        let away = (f64::from(i) - mx).abs().max((f64::from(j) - my).abs()) / reach;
        let rect = town.block(i, j);
        // Downtown corners have traffic lights.
        let corner_light = light.as_ref().filter(|_| blocks >= 4 && away <= 0.5);
        furnish_ring(ctx, out, rect, &kerb, corner_light, tree.as_deref(), index);
        match kind {
            BlockKind::Buildings => fill_block(ctx, out, rect, away),
            BlockKind::Park => park(ctx, out, rect, tree.as_deref()),
            BlockKind::Square => square_block(ctx, out, rect, town.level),
        }
        if args.civilian_amount > 0 {
            people(ctx, out, rect, args.civilian_amount);
        }
    }
}

fn stamp(ctx: &mut PlannedCtx<'_>, tile: i32, origin: (i32, i32)) {
    stamp_iso_block(ctx.grid, ctx.scratch, ctx.blocks, tile, origin, -1, None);
}

/// The town's streets: one round every block. Each lattice node takes the
/// junction piece of the streets that meet there: a crossing (with zebra
/// crossings round the middle of a town), a T-junction, or a straight. A
/// corner, where the set has no piece, is the T-junction whose third arm
/// ends at once in a road end: the town's ways in.
fn lay_streets(ctx: &mut PlannedCtx<'_>, map: &SiteMap, town: &Town) {
    let roads = ctx.ids.paved_roads;
    let ends = ctx.ids.paved_road_ends;
    // A road end past the town stands only on flat open ground at its level.
    let end_fits = |ctx: &mut PlannedCtx<'_>, x: i32, y: i32| {
        (y..y + ROAD).all(|y| {
            map.free_at(x, y, town.level, false) && {
                let cell = *ctx.grid.cell_native(x, y);
                (ctx.ids.is_open_ground(cell.tile) || ctx.ids.is_pave(cell.tile))
                    && cell.slope == 0
                    && cell.overlay == -1
                    && !cell.occupied
                    && i64::from(cell.level) == town.level
            }
        })
    };
    let end = |ctx: &mut PlannedCtx<'_>, piece: i32, x: i32, y: i32| {
        if end_fits(ctx, x, y) {
            stamp(ctx, ends + piece, (x, y));
        }
    };
    let (mx, my) = town.middle();
    let big = town.blocks.len() >= 4;
    // The street segments: an x-segment from node (i, j) to (i + 1, j)
    // borders block (i, j - 1) or (i, j); a y-segment from (i, j) to
    // (i, j + 1) borders (i - 1, j) or (i, j).
    let x_seg = |i: i32, j: i32| town.has(i, j - 1) || town.has(i, j);
    let y_seg = |i: i32, j: i32| town.has(i - 1, j) || town.has(i, j);
    let mut nodes: Vec<(i32, i32)> = Vec::new();
    for &(i, j) in &town.blocks {
        for node in [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)] {
            if !nodes.contains(&node) {
                nodes.push(node);
            }
        }
    }
    // The straights between the nodes.
    for &(i, j) in &nodes {
        let (x, y) = (town.street_x(i), town.street_y(j));
        if x_seg(i, j) {
            for x in x + ROAD..town.street_x(i + 1) {
                stamp(ctx, roads + ROAD_ALONG_X, (x, y));
            }
        }
        if y_seg(i, j) {
            for y in y + ROAD..town.street_y(j + 1) {
                stamp(ctx, roads + ROAD_ALONG_Y, (x, y));
            }
        }
    }
    for &(i, j) in &nodes {
        let (x, y) = (town.street_x(i), town.street_y(j));
        let west = x_seg(i - 1, j);
        let east = x_seg(i, j);
        let north = y_seg(i, j - 1);
        let south = y_seg(i, j);
        let central =
            big && (f64::from(i) - 0.5 - mx).abs() <= 1.0 && (f64::from(j) - 0.5 - my).abs() <= 1.0;
        let piece = match (west, east, north, south) {
            (true, true, true, true) if central => ROAD_CROSSWALK,
            (true, true, true, true) => ROAD_CROSSING,
            (true, true, false, true) => ROAD_T_TO_PLUS_Y,
            (true, true, true, false) => ROAD_T_FROM_MINUS_Y,
            (false, true, true, true) => ROAD_T_TO_PLUS_X,
            (true, false, true, true) => ROAD_T_FROM_MINUS_X,
            (true, true, false, false) => {
                for x in x..x + ROAD {
                    stamp(ctx, roads + ROAD_ALONG_X, (x, y));
                }
                continue;
            }
            (false, false, true, true) => {
                for y in y..y + ROAD {
                    stamp(ctx, roads + ROAD_ALONG_Y, (x, y));
                }
                continue;
            }
            // Corners: the T along the x-street, its open x-arm ended.
            (false, true, false, true) => {
                end(ctx, END_MINUS_X, x - 1, y);
                ROAD_T_TO_PLUS_Y
            }
            (false, true, true, false) => {
                end(ctx, END_MINUS_X, x - 1, y);
                ROAD_T_FROM_MINUS_Y
            }
            (true, false, false, true) => {
                end(ctx, END_PLUS_X, x + ROAD, y);
                ROAD_T_TO_PLUS_Y
            }
            (true, false, true, false) => {
                end(ctx, END_PLUS_X, x + ROAD, y);
                ROAD_T_FROM_MINUS_Y
            }
            _ => ROAD_CROSSING,
        };
        stamp(ctx, roads + piece, (x, y));
    }
}

/// A building's foundation as a rectangle `(w, h)` with its cells, when the
/// footprint is one.
fn extent(footprint: &[(i16, i16)]) -> (i32, i32) {
    let w = footprint
        .iter()
        .map(|&(dx, _)| i32::from(dx))
        .max()
        .unwrap_or(0)
        + 1;
    let h = footprint
        .iter()
        .map(|&(_, dy)| i32::from(dy))
        .max()
        .unwrap_or(0)
        + 1;
    (w, h)
}

/// The free pavement a footprint at `anchor` would stand on.
fn fits(ctx: &mut PlannedCtx<'_>, anchor: (i32, i32), footprint: &[(i16, i16)]) -> bool {
    footprint.iter().all(|&(dx, dy)| {
        let (x, y) = (anchor.0 + i32::from(dx), anchor.1 + i32::from(dy));
        if !ctx.grid.is_valid(x, y) {
            return false;
        }
        let cell = *ctx.grid.cell_native(x, y);
        (ctx.ids.is_pave(cell.tile) || ctx.ids.is_misc_pave(cell.tile))
            && !cell.occupied
            && ctx
                .playfield
                .contains_height_aware_packed(x, y, cell.level as i8, cell.slope)
    })
}

fn place(
    ctx: &mut PlannedCtx<'_>,
    out: &mut PlannedOutput<'_>,
    entry: &UrbanStructure,
    footprint: &[(i16, i16)],
    anchor: (i32, i32),
) {
    for &(dx, dy) in footprint {
        ctx.grid
            .cell_native_mut(anchor.0 + i32::from(dx), anchor.1 + i32::from(dy))
            .occupied = true;
    }
    let event = out
        .trace
        .push_discarded(RmgConstructionPhase::UrbanAreas, entry.name.clone());
    out.trace.mark_emitted(
        event,
        out.entity_base + out.objects.len(),
        (anchor.0 as u16, anchor.1 as u16),
    );
    out.objects.push(UrbanObject {
        name: entry.name.clone(),
        category: EntityCategory::Structure,
        cell: (anchor.0 as i16, anchor.1 as i16),
        facing: 0,
        derelict: false,
    });
}

/// How well a building of `area` cells suits a block `away` from the middle
/// of its town (0 middle, 1 edge): large ones downtown, small ones at the
/// edge, weights 1..=6.
fn suits(area: i32, away: f64) -> i32 {
    let size = f64::from(area.clamp(4, 16) - 4) / 12.0; // 0 small .. 1 large
    let want = 1.0 - away.clamp(0.0, 1.0);
    let miss = (size - want).abs();
    (6.0 - miss * 6.0).round().max(1.0) as i32
}

/// The buildings of a block: along its four sides, each flush with the
/// pavement ring so it faces the street, then whatever still fits inside.
fn fill_block(
    ctx: &mut PlannedCtx<'_>,
    out: &mut PlannedOutput<'_>,
    (x0, y0, x1, y1): (i32, i32, i32, i32),
    away: f64,
) {
    let catalog = ctx.catalog;
    let core = (x0 + 1, y0 + 1, x1 - 1, y1 - 1);
    let candidates: Vec<(&UrbanStructure, Vec<(i16, i16)>, (i32, i32), i32)> = catalog
        .structures
        .iter()
        .filter_map(|entry| {
            let footprint = entry.footprint.clone()?;
            let (w, h) = extent(&footprint);
            (w <= core.2 - core.0 && h <= core.3 - core.1).then(|| {
                let weight = suits(w * h, away);
                (entry, footprint, (w, h), weight)
            })
        })
        .collect();
    if candidates.is_empty() {
        return;
    }
    let total: i32 = candidates.iter().map(|c| c.3).sum();
    let pick = |ctx: &mut PlannedCtx<'_>| {
        let mut draw = ctx.rng.uniform(0, total - 1);
        for (index, candidate) in candidates.iter().enumerate() {
            draw -= candidate.3;
            if draw < 0 {
                return index;
            }
        }
        candidates.len() - 1
    };
    // Anchors round the core: the side cells in order, each a building's
    // corner on that side.
    let (cx0, cy0, cx1, cy1) = core;
    let mut sides: Vec<(i32, i32, u8)> = Vec::new();
    for x in cx0..cx1 {
        sides.push((x, cy0, 0));
    }
    for y in cy0..cy1 {
        sides.push((cx1 - 1, y, 1));
    }
    for x in (cx0..cx1).rev() {
        sides.push((x, cy1 - 1, 2));
    }
    for y in (cy0..cy1).rev() {
        sides.push((cx0, y, 3));
    }
    for (x, y, side) in sides {
        for _ in 0..SIDE_TRIES {
            let (entry, footprint, (w, h), _) = &candidates[pick(ctx)];
            // Flush with the side: the anchor is the building's corner on it.
            let anchor = match side {
                0 => (x, cy0),
                1 => (cx1 - w, y),
                2 => (x - w + 1, cy1 - h),
                _ => (cx0, y - h + 1),
            };
            let inside =
                anchor.0 >= cx0 && anchor.1 >= cy0 && anchor.0 + w <= cx1 && anchor.1 + h <= cy1;
            if inside && fits(ctx, anchor, footprint) {
                place(ctx, out, entry, footprint, anchor);
                break;
            }
        }
    }
    // The yard left in the middle: one more building where one fits, else a
    // paved yard.
    for y in cy0..cy1 {
        for x in cx0..cx1 {
            let (entry, footprint, _, _) = &candidates[pick(ctx)];
            if fits(ctx, (x, y), footprint) && open_side(ctx, (x, y), footprint) {
                place(ctx, out, entry, footprint, (x, y));
            }
        }
    }
}

/// Whether a building at `anchor` would keep a free paved cell beside it: a
/// building in a block's yard needs a way out to the pavement.
fn open_side(ctx: &mut PlannedCtx<'_>, anchor: (i32, i32), footprint: &[(i16, i16)]) -> bool {
    let cells: Vec<(i32, i32)> = footprint
        .iter()
        .map(|&(dx, dy)| (anchor.0 + i32::from(dx), anchor.1 + i32::from(dy)))
        .collect();
    cells.iter().any(|&(x, y)| {
        [0usize, 2, 4, 6].into_iter().any(|dir| {
            let next = RmgGrid::step(x, y, dir);
            !cells.contains(&next) && ctx.grid.is_valid(next.0, next.1) && {
                let cell = *ctx.grid.cell_native(next.0, next.1);
                (ctx.ids.is_pave(cell.tile) || ctx.ids.is_misc_pave(cell.tile)) && !cell.occupied
            }
        })
    })
}

/// A park: grass with trees, its edge kept paved, and benches facing in
/// from the middle of each side.
fn park(
    ctx: &mut PlannedCtx<'_>,
    out: &mut PlannedOutput<'_>,
    (x0, y0, x1, y1): (i32, i32, i32, i32),
    tree: Option<&str>,
) {
    let mut grass = Vec::new();
    for y in y0 + 1..y1 - 1 {
        for x in x0 + 1..x1 - 1 {
            let cell = ctx.grid.cell_native_mut(x, y);
            if cell.tile == ctx.ids.pave && !cell.occupied && cell.overlay == -1 && cell.slope == 0
            {
                grass.push((x, y));
                cell.tile = ctx.ids.clear;
                cell.sub_tile = 0;
            }
        }
    }
    let benches = &ctx.catalog.benches;
    if !benches.is_empty() {
        let (mx, my) = ((x0 + x1) / 2, (y0 + y1) / 2);
        for cell in [(mx, y0), (mx, y1 - 1), (x0, my), (x1 - 1, my)] {
            let bench = &benches[ctx.rng.uniform(0, benches.len() as i32 - 1) as usize];
            if let Some(footprint) = &bench.footprint
                && fits(ctx, cell, footprint)
            {
                place(ctx, out, bench, footprint, cell);
            }
        }
    }
    let Some(tree) = tree else {
        return;
    };
    let names = &ctx.catalog.trees;
    for (x, y) in grass {
        let cell = *ctx.grid.cell_native(x, y);
        if cell.tile != ctx.ids.clear || cell.occupied || ctx.rng.uniform(0, 2) != 0 {
            continue;
        }
        let name = if names.is_empty() {
            tree.to_string()
        } else {
            names[ctx.rng.uniform(0, names.len() as i32 - 1) as usize].clone()
        };
        ctx.grid.cell_native_mut(x, y).occupied = true;
        out.trees.push((name, x as i16, y as i16));
    }
}

/// A plaza may replace only flat, unoccupied pavement laid at the town level.
fn plaza_cell(cell: &crate::map::rmg::grid::GridCell, pave: i32, level: i64) -> bool {
    cell.tile == pave
        && i64::from(cell.level) == level
        && cell.overlay == -1
        && cell.slope == 0
        && !cell.occupied
}

/// The town square: the plaza pavement over the core and a monument in the
/// middle where one of the catalogue's landmarks fits.
fn square_block(
    ctx: &mut PlannedCtx<'_>,
    out: &mut PlannedOutput<'_>,
    (x0, y0, x1, y1): (i32, i32, i32, i32),
    level: i64,
) {
    let plaza = ctx
        .ids
        .misc_pave
        .checked_add(8 + ctx.rng.uniform(0, 5))
        .filter(|&tile| {
            ctx.ids.misc_pave > 0
                && ctx
                    .blocks
                    .block(tile)
                    .is_some_and(|block| block.width == 2 && block.height == 2)
        });
    let mut y = y0 + 1;
    while y + 2 <= y1 - 1 {
        let mut x = x0 + 1;
        while x + 2 <= x1 - 1 {
            if let Some(tile) = plaza
                && [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .into_iter()
                    .all(|(dx, dy)| {
                        ctx.grid
                            .get(x + dx, y + dy)
                            .is_some_and(|cell| plaza_cell(cell, ctx.ids.pave, level))
                    })
            {
                stamp(ctx, tile, (x, y));
            }
            x += 2;
        }
        y += 2;
    }
    let landmarks = &ctx.catalog.landmarks;
    if landmarks.is_empty() {
        return;
    }
    let entry = &landmarks[ctx.rng.uniform(0, landmarks.len() as i32 - 1) as usize];
    let Some(footprint) = entry.footprint.clone() else {
        return;
    };
    let (w, h) = extent(&footprint);
    let anchor = ((x0 + x1 - w) / 2, (y0 + y1 - h) / 2);
    if fits(ctx, anchor, &footprint) {
        place(ctx, out, entry, &footprint, anchor);
    }
}

/// The street furniture of a block's pavement ring, every
/// [`FURNITURE_STEP`] cells and never on a corner: the town's kerb props on
/// the sides along the x-streets, its street trees on the sides along the
/// y-streets, so each street has one row of each; and a traffic light on
/// each corner of a downtown block.
fn furnish_ring(
    ctx: &mut PlannedCtx<'_>,
    out: &mut PlannedOutput<'_>,
    (x0, y0, x1, y1): (i32, i32, i32, i32),
    kerb: &[UrbanStructure],
    light: Option<&UrbanStructure>,
    tree: Option<&str>,
    town: usize,
) {
    let put =
        |ctx: &mut PlannedCtx<'_>, out: &mut PlannedOutput<'_>, entry: &UrbanStructure, cell| {
            if let Some(footprint) = &entry.footprint
                && footprint.len() == 1
                && fits(ctx, cell, footprint)
            {
                place(ctx, out, entry, footprint, cell);
            }
        };
    if let Some(light) = light {
        for cell in [(x0, y0), (x1 - 1, y0), (x0, y1 - 1), (x1 - 1, y1 - 1)] {
            put(ctx, out, light, cell);
        }
    }
    let offset = 2 + (town as i32 % 2);
    if !kerb.is_empty() {
        for (n, x) in (x0 + offset..x1 - 1)
            .step_by(FURNITURE_STEP as usize)
            .enumerate()
        {
            put(ctx, out, &kerb[n % kerb.len()], (x, y0));
            put(ctx, out, &kerb[(n + 1) % kerb.len()], (x, y1 - 1));
        }
    }
    if let Some(tree) = tree {
        for y in (y0 + offset..y1 - 1).step_by(FURNITURE_STEP as usize) {
            for cell in [(x0, y), (x1 - 1, y)] {
                if fits(ctx, cell, &[(0, 0)]) {
                    ctx.grid.cell_native_mut(cell.0, cell.1).occupied = true;
                    out.trees
                        .push((tree.to_string(), cell.0 as i16, cell.1 as i16));
                }
            }
        }
    }
}

/// People on a block's pavement ring: up to one in every twelve ring cells,
/// scaled by the Civilians slider.
fn people(
    ctx: &mut PlannedCtx<'_>,
    out: &mut PlannedOutput<'_>,
    (x0, y0, x1, y1): (i32, i32, i32, i32),
    amount: i32,
) {
    let infantry = &ctx.catalog.infantry;
    if infantry.is_empty() {
        return;
    }
    let ring = 2 * (x1 - x0) + 2 * (y1 - y0) - 4;
    let count = ring * amount.clamp(0, 100) / 100 / 12;
    for _ in 0..count {
        let foot = &infantry[ctx.rng.uniform(0, infantry.len() as i32 - 1) as usize];
        if !foot.known {
            continue;
        }
        let along = ctx.rng.uniform(0, ring - 1);
        let cell = ring_cell((x0, y0, x1, y1), along);
        if !fits(ctx, cell, &[(0, 0)]) {
            continue;
        }
        ctx.grid.cell_native_mut(cell.0, cell.1).occupied = true;
        let facing = (ctx.rng.uniform(0, 7) << 5) as u8;
        let event = out
            .trace
            .push_discarded(RmgConstructionPhase::UrbanAreas, foot.name.clone());
        out.trace.mark_emitted(
            event,
            out.entity_base + out.objects.len(),
            (cell.0 as u16, cell.1 as u16),
        );
        out.objects.push(UrbanObject {
            name: foot.name.clone(),
            category: EntityCategory::Infantry,
            cell: (cell.0 as i16, cell.1 as i16),
            facing,
            derelict: false,
        });
    }
}

/// The `along`th cell round a rectangle's edge, clockwise from its first
/// corner.
fn ring_cell((x0, y0, x1, y1): (i32, i32, i32, i32), along: i32) -> (i32, i32) {
    let (w, h) = (x1 - x0, y1 - y0);
    let mut k = along;
    if k < w {
        return (x0 + k, y0);
    }
    k -= w;
    if k < h - 1 {
        return (x1 - 1, y0 + 1 + k);
    }
    k -= h - 1;
    if k < w - 1 {
        return (x1 - 2 - k, y1 - 1);
    }
    k -= w - 1;
    (x0, (y1 - 2 - k).max(y0 + 1))
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock};
    use crate::map::rmg::phases::urban_areas::UrbanFoot;
    use crate::map::theater::TheaterCliffRanges;

    const PAVE: i32 = 300;
    const MISC_PAVE: i32 = 320;
    const ROADS: i32 = 340;
    const ROAD_ENDS: i32 = 360;

    fn ids() -> TileIds {
        TileIds {
            clear: 0,
            ramp_base: -1,
            ramp_smooth: -1,
            slope_set_pieces: -1,
            rough: -1,
            sand: -1,
            green: -1,
            rough_lat: -1,
            sand_lat: -1,
            green_lat: -1,
            pave_lat: -1,
            pave: PAVE,
            water_base: -1,
            shore: -1,
            water_bridge: -1,
            misc_pave: MISC_PAVE,
            paved_roads: ROADS,
            paved_road_ends: ROAD_ENDS,
            medians: 380,
            cliffs: TheaterCliffRanges::default(),
        }
    }

    /// The retail shapes of the pieces a town draws; every other tile one
    /// cell.
    struct Shapes(Vec<(i32, TileBlock)>, TileBlock);

    impl TileBlocks for Shapes {
        fn block(&self, tile: i32) -> Option<&TileBlock> {
            Some(
                self.0
                    .iter()
                    .find(|(id, _)| *id == tile)
                    .map_or(&self.1, |(_, block)| block),
            )
        }
    }

    fn block(width: i32, height: i32) -> TileBlock {
        TileBlock {
            width,
            height,
            subtiles: vec![Some(SubTile::default()); (width * height) as usize],
        }
    }

    fn shapes() -> Shapes {
        let mut list = vec![
            (ROADS + ROAD_ALONG_X, block(1, 3)),
            (ROADS + ROAD_ALONG_Y, block(3, 1)),
            (ROAD_ENDS + END_PLUS_X, block(1, 3)),
            (ROAD_ENDS + END_MINUS_X, block(1, 3)),
        ];
        for piece in [
            ROAD_CROSSWALK,
            ROAD_CROSSING,
            ROAD_T_TO_PLUS_Y,
            ROAD_T_FROM_MINUS_X,
            ROAD_T_FROM_MINUS_Y,
            ROAD_T_TO_PLUS_X,
        ] {
            list.push((ROADS + piece, block(3, 3)));
        }
        for plaza in 8..14 {
            list.push((MISC_PAVE + plaza, block(2, 2)));
        }
        Shapes(list, block(1, 1))
    }

    fn catalog() -> UrbanCatalog {
        let rect = |w: i16, h: i16| {
            (0..h)
                .flat_map(|y| (0..w).map(move |x| (x, y)))
                .collect::<Vec<_>>()
        };
        let building = |name: &str, w, h| UrbanStructure {
            name: name.into(),
            footprint: Some(rect(w, h)),
        };
        UrbanCatalog {
            structures: vec![
                building("CAHOUSE", 2, 2),
                building("CASHOP", 3, 2),
                building("CAFLAT", 2, 3),
                building("CATOWER", 3, 3),
            ],
            infantry: vec![UrbanFoot {
                name: "CIV1".into(),
                known: true,
            }],
            props: vec![building("CAHYDR", 1, 1), building("CALIGHT", 1, 1)],
            kerb: vec![building("CAHYDR", 1, 1)],
            traffic_lights: vec![building("CALIGHT", 1, 1)],
            trees: vec!["TREE01".into()],
            landmarks: vec![building("CAMONU", 3, 3)],
            ..Default::default()
        }
    }

    struct Made {
        towns: usize,
        objects: Vec<UrbanObject>,
        trees: Vec<(String, i16, i16)>,
        grid: RmgGrid,
    }

    fn make(seed: u16, fill: i32, starts: &[(u8, u16, u16)]) -> Made {
        make_on(seed, fill, starts, |_, _| 4)
    }

    fn make_on(
        seed: u16,
        fill: i32,
        starts: &[(u8, u16, u16)],
        level: impl Fn(i32, i32) -> u8,
    ) -> Made {
        let (gen_w, gen_h) = (110, 110);
        let (map_w, map_h) = (gen_w + 4, gen_h + 12);
        let stride = map_w + map_h + 1;
        let (dmin, dmax) = (map_w, map_w + 2 * map_h);
        let mut grid = RmgGrid::new(stride as usize, dmin, dmax);
        let mut scratch = RmgScratch::new(stride as usize, dmin, dmax);
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            let cell = grid.get_mut(x, y).unwrap();
            cell.tile = 0;
            cell.level = level(x, y);
        }
        let playfield = PlayfieldBounds::from_normalized_local_size(map_w, 2, 5, gen_w, gen_h);
        let ids = ids();
        let shapes = shapes();
        let rock = RecalcRock::snapshot(&grid, &shapes, 2);
        let catalog = catalog();
        let mut rng = RmgRng::new(seed);
        let mut objects = Vec::new();
        let mut trees = Vec::new();
        let mut trace = RmgConstructionTrace::default();
        let towns = {
            let mut ctx = PlannedCtx {
                grid: &mut grid,
                scratch: &mut scratch,
                ids: &ids,
                blocks: &shapes,
                rng: &mut rng,
                playfield: &playfield,
                recalc_rock: &rock,
                catalog: &catalog,
                starts,
            };
            let mut out = PlannedOutput {
                objects: &mut objects,
                trace: &mut trace,
                entity_base: 0,
                trees: &mut trees,
            };
            run(
                &mut ctx,
                &PlannedArgs {
                    fill: fill,
                    civilian_amount: 50,
                },
                &mut out,
            )
        };
        Made {
            towns,
            objects,
            trees,
            grid,
        }
    }

    #[test]
    fn a_plaza_preserves_ore_slopes_objects_and_unpaved_gaps() {
        use crate::map::rmg::grid::GridCell;
        let cell = GridCell {
            tile: PAVE,
            ..Default::default()
        };
        let eligible = |c| plaza_cell(&c, PAVE, i64::from(cell.level));
        assert!(eligible(cell));
        assert!(!eligible(GridCell { tile: 0, ..cell }));
        assert!(!eligible(GridCell { overlay: 2, ..cell }));
        assert!(!eligible(GridCell { slope: 1, ..cell }));
        assert!(!eligible(GridCell {
            occupied: true,
            ..cell
        }));
        assert!(!eligible(GridCell {
            level: cell.level + 1,
            ..cell
        }));
    }

    #[test]
    fn a_theater_without_the_road_shapes_keeps_the_urban_pass() {
        let one = Shapes(Vec::new(), block(1, 1));
        assert!(!supported(&ids(), &one));
        assert!(supported(&ids(), &shapes()));
    }

    #[test]
    fn the_same_seed_lays_the_same_towns() {
        let a = make(7, 60, &[]);
        let b = make(7, 60, &[]);
        assert_eq!(a.objects, b.objects);
        assert_eq!(a.trees, b.trees);
        assert!(a.towns >= 1);
    }

    /// Every building stands on pavement inside a block, off the streets,
    /// and the larger ones (two cells or more a side) touch the block's
    /// pavement ring, so they face a street.
    #[test]
    fn buildings_stand_in_blocks_along_the_streets() {
        let mut made = make(11, 80, &[]);
        let catalog = catalog();
        // Cells under the town's buildings; lamps, trees and people may
        // stand on the pavement beside them.
        let building_cells: Vec<(i32, i32)> = made
            .objects
            .iter()
            .filter_map(|object| {
                let entry = catalog.structures.iter().find(|e| e.name == object.name)?;
                Some(
                    entry
                        .footprint
                        .as_ref()?
                        .iter()
                        .map(|&(dx, dy)| {
                            (
                                i32::from(object.cell.0) + i32::from(dx),
                                i32::from(object.cell.1) + i32::from(dy),
                            )
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect();
        let mut buildings = 0;
        for object in made
            .objects
            .iter()
            .filter(|object| object.category == EntityCategory::Structure)
        {
            let Some(entry) = catalog
                .structures
                .iter()
                .find(|entry| entry.name == object.name)
            else {
                continue;
            };
            buildings += 1;
            let footprint = entry.footprint.as_ref().unwrap();
            let mut touches_ring = false;
            for &(dx, dy) in footprint {
                let (x, y) = (
                    i32::from(object.cell.0) + i32::from(dx),
                    i32::from(object.cell.1) + i32::from(dy),
                );
                let tile = made.grid.cell_native(x, y).tile;
                assert!(
                    ids().is_pave(tile) || ids().is_misc_pave(tile),
                    "{} at {:?} stands on tile {tile}",
                    object.name,
                    (x, y)
                );
                for dir in [0, 2, 4, 6] {
                    let (nx, ny) = RmgGrid::step(x, y, dir);
                    let next = *made.grid.cell_native(nx, ny);
                    assert!(
                        !ids().is_paved_road(next.tile) || !next.occupied,
                        "a street cell is taken"
                    );
                    if !footprint.iter().any(|&(fx, fy)| {
                        (
                            i32::from(object.cell.0) + i32::from(fx),
                            i32::from(object.cell.1) + i32::from(fy),
                        ) == (nx, ny)
                    }) && !building_cells.contains(&(nx, ny))
                        && ids().is_pave(next.tile)
                    {
                        touches_ring = true;
                    }
                }
            }
            assert!(
                touches_ring,
                "{} at {:?} has no open side",
                object.name, object.cell
            );
        }
        assert!(buildings > 10, "only {buildings} buildings");
    }

    #[test]
    fn towns_keep_away_from_the_starts() {
        let starts = [(0u8, 60u16, 60u16)];
        let made = make(3, 100, &starts);
        for object in &made.objects {
            let (x, y) = (i32::from(object.cell.0), i32::from(object.cell.1));
            assert!(
                (x - 60).abs().max((y - 60).abs()) >= START_CLEARANCE - MARGIN,
                "{} at {:?} is next to the start",
                object.name,
                object.cell
            );
        }
    }

    /// Ground whose levels average out over a street (4, 3, 5 again and
    /// again) is no ground at one level: no street may cross a step.
    #[test]
    fn a_street_never_spans_two_levels() {
        let made = make_on(9, 100, &[], |x, _| [4, 3, 5][x.rem_euclid(3) as usize]);
        assert_eq!(made.towns, 0);
        assert!(made.objects.is_empty());
    }

    #[test]
    fn more_buildings_ask_for_more_town() {
        let few = make(5, 1, &[]);
        let many = make(5, 100, &[]);
        assert!(many.objects.len() > few.objects.len());
    }
}
