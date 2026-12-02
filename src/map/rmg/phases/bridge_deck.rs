//! Ground checks for a low bridge deck.
//!
//! gamemd: `RandomMapGenerator::PlaceLowBridgeDeck` 0x0058F2C0,
//! `ValidateLowBridgeDeckArea` 0x005902C0 and `PlaceBridgeRepairHut`
//! 0x005904B0, reached from `BridgeAndConnectorPass` 0x0058EF10 for active
//! random-map types 3 and 4.
//!
//! The deck placer tries up to two hundred spots. Each attempt starts by
//! rolling a cell out of [`pick_seed_cell`]. Candidate search is RNG-free; only
//! a committed deck may additionally draw the two conditional end-piece
//! coins. The span goes through [`deck_area_is_clear`] and each end through
//! [`end_area_is_placeable`]. A refusal just moves the placer on.
//!
//! **Those two ground checks look like the same check and are not.** They
//! disagree about the
//! swept extent, the order the reference level is read in, whether overlays
//! matter, and which tiles they will accept — see each one's own note. Sharing
//! a sweep between them would judge the wrong cells in both directions.

use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::phases::carve::{CarveCtx, stamp_iso_block};
use crate::map::rmg::rng::{RANGE_K_BITS, RmgRng};
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::tiles::TileIds;
use crate::map::rmg::x87::TruncF64;
use crate::map::rmg::{RmgConstructionPhase, RmgConstructionTrace};
use crate::util::native_x87::X87Chop53;

use super::area::{area_is_paved_clear, corners_in_diamond, tile_is_placeable};

/// One uniform index over the whole scratch array.
///
/// `rnd * span * K`, in that order, with `K` the original's own
/// `(1 + 2^-32) * 2^-32` rather than a folded-in division — the two round
/// differently at the last bit and are not interchangeable.
///
/// The bound is an **unsigned** compare in the original (`JA`), so this keeps
/// the cast rather than comparing as `i32`.
///
/// Whether the bound is `<=` or `<` cannot be observed, and the reason is worth
/// keeping. Tightening it only changes what happens to the single index
/// `span - 1`, which is the record at `(width-1, width-1)` — the far corner of
/// the square array. That corner is always outside the map diamond: being
/// inside needs `x + y <= diamond_max`, and `2*(width-1)` exceeds `diamond_max`
/// by the diamond's own minimum for every grid the generator builds. So the
/// record is never owned by a region and is always refused a step later. Either
/// spelling therefore spends exactly one draw on that value, and the stream is
/// identical.
fn draw_cell_index(rng: &mut RmgRng, span: i32) -> u32 {
    let scale = TruncF64::from_f64(f64::from_bits(RANGE_K_BITS));
    let span_f = TruncF64::from_f64(f64::from(span));
    loop {
        let value = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(rng.next_u32()))
                .mul(span_f)
                .mul(scale)
                .to_f64(),
        ) as u32;
        if value <= (span - 1) as u32 {
            return value;
        }
    }
}

/// Pick the cell a low-bridge attempt starts from.
///
/// **This is the one place in the whole bridge and connector subtree where a
/// rejected draw is really thrown away.** Everywhere else the redraw loops are
/// arithmetic guards that cannot fire, because the generator truncates towards
/// zero and the largest possible draw lands exactly on the bound. Here two of
/// the three rejections are conditions on the map, they fire constantly, and
/// each one costs a fresh draw. Getting the count wrong by one desynchronises
/// every phase that follows.
///
/// The two real rejections:
///
/// - **The cell must belong to this region.** The draw ranges over the entire
///   scratch array, so on any ordinary map the overwhelming majority of draws
///   land outside the region and are spent.
/// - **The record's stored coordinate must not be (0, 0).** Records outside the
///   map diamond never had a coordinate stamped into them, so they still read
///   (0, 0) — that is how the original tells an unused slot apart from a real
///   one. It is not a test for the corner cell.
///
/// Returns `None` only where the original would spin forever, which is when no
/// cell in the scratch array satisfies both conditions. That impossible case
/// is detected without consuming RNG. Once an eligible record exists, the
/// draw/reject loop is deliberately unbounded just like the original.
pub fn pick_seed_cell(rng: &mut RmgRng, scratch: &RmgScratch, region: i32) -> Option<(i32, i32)> {
    let width = scratch.width() as i32;
    let span = width * width;
    pick_seed_cell_from_draws(scratch, region, || draw_cell_index(rng, span) as usize)
}

fn pick_seed_cell_from_draws(
    scratch: &RmgScratch,
    region: i32,
    mut draw_index: impl FnMut() -> usize,
) -> Option<(i32, i32)> {
    if !scratch
        .cells()
        .iter()
        .any(|cell| cell.region == region && (cell.x != 0 || cell.y != 0))
    {
        return None;
    }

    loop {
        let cell = scratch.cells()[draw_index()];
        if cell.region != region {
            continue;
        }
        // Reading this as "not on the top row or left column" would be the
        // natural misreading, and it happens to be harmless: no stamped record
        // can sit on either. A record at x = 0 would need `diamond_min < y` and
        // `y < diamond_min` at once, and the same contradiction holds at
        // y = 0 — so the two spellings cannot be told apart. Kept as the
        // original's AND because the intent is "this slot was never filled in",
        // not a statement about the map edge.
        if cell.x == 0 && cell.y == 0 {
            continue;
        }
        return Some((i32::from(cell.x), i32::from(cell.y)));
    }
}

/// Is this area clear enough to lay a bridge deck across?
///
/// Three things have to hold, and two of them are easy to get subtly wrong:
///
/// - **The swept area is one row and one column LARGER than the deck.** The
///   walk runs inclusive on both axes, so a deck of `w x h` is judged on
///   `(w+1) x (h+1)` cells. That margin is why decks never end up flush
///   against something they should not touch, and shrinking the sweep to the
///   deck itself would let them.
/// - **The tile rule is "clear or water", not "clear or bridge".** The
///   original's second term is the shore/water family test; the name it
///   carries in the disassembly says bridge, and that name is wrong. Porting
///   it from the name would accept cells that already hold a bridge and reject
///   the open water a deck is for.
/// - The reference level is read from the deck's own origin **before** the
///   corner checks, and every swept cell must match it exactly.
///
/// The four corners are checked after that read, so the sweep never runs on an
/// area that hangs off the map.
pub fn deck_area_is_clear(
    grid: &mut RmgGrid,
    scratch: &RmgScratch,
    ids: &TileIds,
    rect: (i32, i32, i32, i32),
) -> bool {
    let (rx, ry, w, h) = rect;

    // Read first, exactly as the original does — the origin's level is the bar
    // every other cell is held to, even if the corner checks then reject.
    let Some(origin) = grid.get(rx, ry) else {
        return false;
    };
    let reference_level = origin.level;

    if !corners_in_diamond(scratch, rect) {
        return false;
    }

    // Inclusive on both axes: one row and one column more than the deck.
    for y in ry..=(ry + h) {
        for x in rx..=(rx + w) {
            // The corner probes cover the deck itself, not the inclusive
            // margin. Preserve MapClass's shared fallback semantics for that
            // one-past row/column rather than strengthening the probes.
            let cell = *grid.cell_native(x, y);
            if cell.overlay != -1 {
                return false;
            }
            if cell.level != reference_level {
                return false;
            }
            // Exact tile-only 0x004865D0 family: 14 water, 42 shore, and four
            // four-tile waterfall bands. It intentionally ignores sub-tile.
            if !ids.is_clear(cell.tile) && !ids.is_water_shore_or_waterfall(cell.tile) {
                return false;
            }
        }
    }
    true
}

const MAX_DECK_ATTEMPTS: i32 = 200;
const CABHUT: &str = "CABHUT";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeckAxis {
    EastWest,
    NorthSouth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DeckCandidate {
    axis: DeckAxis,
    rect: (i32, i32, i32, i32),
    span: i32,
}

fn exact_region_pair(a: i32, b: i32, first: i32, second: i32) -> bool {
    (a == first && b == second) || (a == second && b == first)
}

fn outer_cells_are_usable(ctx: &CarveCtx<'_>, a: (i32, i32), b: (i32, i32)) -> bool {
    [a, b].into_iter().all(|(x, y)| {
        // Both 0x0058F4AF-style probes pass checkLevel = 1.
        x >= 0
            && y >= 0
            && super::carve_driver::in_playfield_at_level(ctx, (x, y))
            && ctx.grid.get(x, y).is_some_and(|cell| {
                !ctx.ids
                    .cliffs
                    .is_special_terrain_tile(cell.tile, cell.sub_tile)
            })
    })
}

/// Build the two orthogonal native candidates around one accepted seed.
/// North/south is computed first, but an equal-span tie selects east/west.
fn find_candidate(
    ctx: &CarveCtx<'_>,
    seed: (i32, i32),
    first_region: i32,
    second_region: i32,
) -> Option<DeckCandidate> {
    let (x, y) = seed;

    let mut north = (x - 1, y, 3, 1);
    let mut south = north;
    let mut ns_ok = true;
    while !area_is_paved_clear(ctx.grid, ctx.scratch, ctx.ids, north) {
        north.1 -= 1;
        if !outer_cells_are_usable(ctx, (north.0, north.1), (north.0 + 2, north.1)) {
            ns_ok = false;
            break;
        }
    }
    if ns_ok && !area_is_paved_clear(ctx.grid, ctx.scratch, ctx.ids, (north.0, north.1 - 3, 3, 3)) {
        ns_ok = false;
    }
    if ns_ok {
        while !area_is_paved_clear(ctx.grid, ctx.scratch, ctx.ids, south) {
            south.1 += 1;
            if !outer_cells_are_usable(ctx, (south.0, south.1), (south.0 + 2, south.1)) {
                ns_ok = false;
                break;
            }
        }
        if ns_ok
            && !area_is_paved_clear(ctx.grid, ctx.scratch, ctx.ids, (south.0, south.1 + 1, 3, 3))
        {
            ns_ok = false;
        }
    }

    let mut west = (x, y - 1, 1, 3);
    let mut east = west;
    let mut ew_ok = true;
    while !area_is_paved_clear(ctx.grid, ctx.scratch, ctx.ids, west) {
        west.0 -= 1;
        if !outer_cells_are_usable(ctx, (west.0, west.1), (west.0, west.1 + 2)) {
            ew_ok = false;
            break;
        }
    }
    if ew_ok && !area_is_paved_clear(ctx.grid, ctx.scratch, ctx.ids, (west.0 - 3, west.1, 3, 3)) {
        ew_ok = false;
    }
    if ew_ok {
        while !area_is_paved_clear(ctx.grid, ctx.scratch, ctx.ids, east) {
            east.0 += 1;
            if !outer_cells_are_usable(ctx, (east.0, east.1), (east.0, east.1 + 2)) {
                ew_ok = false;
                break;
            }
        }
        if ew_ok && !area_is_paved_clear(ctx.grid, ctx.scratch, ctx.ids, (east.0 + 1, east.1, 3, 3))
        {
            ew_ok = false;
        }
    }

    let ns_span = (south.1 - north.1).abs();
    if ns_ok {
        let a = ctx.scratch.get(north.0, north.1).region;
        let b = ctx.scratch.get(south.0, south.1).region;
        ns_ok = exact_region_pair(a, b, first_region, second_region);
    }
    let ew_span = (east.0 - west.0).abs();
    if ew_ok {
        let a = ctx.scratch.get(east.0, east.1).region;
        let b = ctx.scratch.get(west.0, west.1).region;
        ew_ok = exact_region_pair(a, b, first_region, second_region);
    }

    if ns_ok && ew_ok {
        if ns_span < ew_span {
            ew_ok = false;
        } else {
            ns_ok = false;
        }
    }

    if ew_ok {
        Some(DeckCandidate {
            axis: DeckAxis::EastWest,
            rect: (west.0, west.1, ew_span + 1, 3),
            span: ew_span,
        })
    } else if ns_ok {
        Some(DeckCandidate {
            axis: DeckAxis::NorthSouth,
            rect: (north.0, north.1, 3, ns_span + 1),
            span: ns_span,
        })
    } else {
        None
    }
}

fn stamp_deck(ctx: &mut CarveCtx<'_>, candidate: DeckCandidate) {
    let (rx, ry, w, h) = candidate.rect;
    for y in ry..ry + h {
        for x in rx..rx + w {
            let cell = ctx.grid.cell_native_mut(x, y);
            match candidate.axis {
                DeckAxis::EastWest => {
                    cell.overlay = if x == rx {
                        0x5E
                    } else if x == rx + w - 1 {
                        0x5C
                    } else {
                        0x4A + x % 4
                    };
                    cell.density = (y - ry) as u8;
                }
                DeckAxis::NorthSouth => {
                    cell.overlay = if y == ry {
                        0x60
                    } else if y == ry + h - 1 {
                        0x62
                    } else {
                        0x53 + y % 4
                    };
                    cell.density = (x - rx) as u8;
                }
            }
        }
    }
}

fn stamp_end(
    ctx: &mut CarveCtx<'_>,
    validator: (i32, i32, i32, i32),
    alternate: (i32, (i32, i32)),
    default: (i32, (i32, i32)),
) {
    // Ares RMG_FixPavedRoadEnd_Bridges_East/West/North/South (Ares.dll
    // 1006AD50/1006AD80/1006AD60/1006AD70, hooks 0x58FBDD/0x58FCC6/0x59000E/
    // 0x5900F7) replace the coin loop with a jump to the default road end
    // when Ares.dll is loaded (the game is read the Ares way): the probe's
    // verdict goes unused and the coin is never drawn.
    let use_alternate = !ctx.ares
        && end_area_is_placeable(ctx.grid, ctx.scratch, ctx.ids, validator)
        && ctx.rng.uniform(0, 1) != 0;
    let (tile, origin) = if use_alternate { alternate } else { default };
    // Native passes scratch id -1 and level base -1 to the unconditional
    // block stamper: every present TMP subcell clears its region owner while
    // preserving the existing cell level.
    stamp_iso_block(ctx.grid, ctx.scratch, ctx.blocks, tile, origin, -1, None);
}

fn place_hut_in_rect(
    ctx: &mut CarveCtx<'_>,
    rect: (i32, i32, i32, i32),
    structures: &mut Vec<(String, i16, i16)>,
    trace: &mut RmgConstructionTrace,
) -> bool {
    let (rx, ry, w, h) = rect;
    for y in ry..=ry + h {
        for x in rx..=rx + w {
            let qualifies = ctx.grid.get(x, y).is_some_and(|cell| {
                cell.overlay == -1 && ctx.ids.is_clear(cell.tile) && !cell.occupied
            });
            if !qualifies {
                continue;
            }
            ctx.grid.cell_native_mut(x, y).occupied = true;
            let entity_index = structures.len();
            structures.push((CABHUT.to_string(), x as i16, y as i16));
            trace.push_emitted(
                RmgConstructionPhase::BridgeRepairHut,
                CABHUT.to_string(),
                entity_index,
                (x as u16, y as u16),
            );
            return true;
        }
    }
    false
}

fn place_hut(
    ctx: &mut CarveCtx<'_>,
    primary: (i32, i32, i32, i32),
    fallback: (i32, i32, i32, i32),
    structures: &mut Vec<(String, i16, i16)>,
    trace: &mut RmgConstructionTrace,
) {
    if !place_hut_in_rect(ctx, primary, structures, trace) {
        let _ = place_hut_in_rect(ctx, fallback, structures, trace);
    }
}

/// Ares' bridge placement fix. RMG_PlaceWEBridge (Ares.dll 1006ADB0, hook
/// 0x58FA51) sends any rect wider than tall straight to the east-west stamp
/// (0x58FA73), past both the axis test and ValidateLowBridgeDeckArea.
/// RMG_PlaceNSBridge (1006AD90, hook 0x58FE7B) sends a north-south rect
/// taller than wide to its stamp (0x58FE91), also unvalidated. Every other
/// rect takes the stock validated path. Only when Ares.dll is loaded (the game
/// is read the Ares way).
fn unvalidated_axis(candidate: DeckCandidate) -> Option<DeckAxis> {
    let (_, _, w, h) = candidate.rect;
    if w > h {
        Some(DeckAxis::EastWest)
    } else if candidate.axis == DeckAxis::NorthSouth && h > w {
        Some(DeckAxis::NorthSouth)
    } else {
        None
    }
}

fn commit_candidate(
    ctx: &mut CarveCtx<'_>,
    mut candidate: DeckCandidate,
    structures: &mut Vec<(String, i16, i16)>,
    trace: &mut RmgConstructionTrace,
) -> bool {
    let unvalidated = if ctx.ares {
        unvalidated_axis(candidate)
    } else {
        None
    };
    match unvalidated {
        Some(axis) => candidate.axis = axis,
        None => {
            if !deck_area_is_clear(ctx.grid, ctx.scratch, ctx.ids, candidate.rect) {
                return false;
            }
        }
    }
    stamp_deck(ctx, candidate);
    let (x, y, w, h) = candidate.rect;
    match candidate.axis {
        DeckAxis::EastWest => {
            stamp_end(
                ctx,
                (x + w, y - 2, 6, 6),
                (ctx.ids.paved_roads + 10, (x + w, y)),
                (ctx.ids.paved_road_ends, (x + w, y)),
            );
            stamp_end(
                ctx,
                (x - 6, y - 2, 6, 6),
                (ctx.ids.paved_roads + 9, (x - 4, y)),
                (ctx.ids.paved_road_ends + 2, (x - 1, y)),
            );
            place_hut(
                ctx,
                (x, y - 1, 2, 5),
                (x - 1, y - 2, 3, 7),
                structures,
                trace,
            );
            place_hut(
                ctx,
                (x + w - 2, y - 1, 2, 5),
                (x + w - 2, y - 2, 3, 7),
                structures,
                trace,
            );
        }
        DeckAxis::NorthSouth => {
            stamp_end(
                ctx,
                (x - 2, y - 6, 7, 6),
                (ctx.ids.paved_roads + 13, (x, y - 4)),
                (ctx.ids.paved_road_ends + 1, (x, y - 1)),
            );
            stamp_end(
                ctx,
                (x - 2, y + h, 7, 6),
                (ctx.ids.paved_roads + 12, (x, y + h)),
                (ctx.ids.paved_road_ends + 3, (x, y + h)),
            );
            place_hut(
                ctx,
                (x - 1, y, 5, 2),
                (x - 2, y - 1, 7, 3),
                structures,
                trace,
            );
            place_hut(
                ctx,
                (x - 1, y + h - 2, 5, 2),
                (x - 2, y + h - 2, 7, 3),
                structures,
                trace,
            );
        }
    }
    true
}

/// Active type-3/type-4 low-deck placement. The only MapGen draws in failed
/// attempts are seed-cell rejection draws; a committed candidate additionally
/// takes one coin per end whose exact ground validator succeeds.
pub(crate) fn place_low_bridge_deck(
    ctx: &mut CarveCtx<'_>,
    flood_region: i32,
    first_region: i32,
    second_region: i32,
    structures: &mut Vec<(String, i16, i16)>,
    trace: &mut RmgConstructionTrace,
) -> bool {
    for attempt in 0..MAX_DECK_ATTEMPTS {
        let Some(seed) = pick_seed_cell(ctx.rng, ctx.scratch, flood_region) else {
            return false;
        };
        let Some(candidate) = find_candidate(ctx, seed, first_region, second_region) else {
            continue;
        };
        if !span_allowed(attempt, candidate.span) {
            continue;
        }
        if commit_candidate(ctx, candidate, structures, trace) {
            return true;
        }
    }
    false
}

const fn span_allowed(attempt: i32, span: i32) -> bool {
    span < attempt / 25 + 8
}

/// Can a bridge's end piece anchor on this ground?
///
/// Read as a twin of [`deck_area_is_clear`] and it will mislead you. Every one
/// of these differences flips verdicts on ordinary ground:
///
/// - **This walks exactly `w x h`** — no inclusive margin. The deck validator
///   walks one row and one column further.
/// - **The corners are probed before the reference level is read**, the
///   opposite order. Here that ordering is load-bearing rather than cosmetic:
///   with the probes first, a rect hanging off the map never reaches a cell
///   read at all.
/// - **Overlays are not looked at.** A cell already carrying one can still
///   anchor an end piece, where it would refuse a deck.
/// - **Water refuses.** The deck spans water; its ends have to stand on land.
///
/// The tile rule is the paving rule the start-placement window uses: a paved
/// road or a road-end refuses outright, and what remains must be clear ground,
/// misc-pave or pave.
///
/// The original carries a byte parameter that would make roads and road-ends
/// acceptable instead of refusing. **All four call sites zero it**, so that
/// branch cannot be reached in play and is folded away here rather than
/// modelled as a flag no caller sets.
pub fn end_area_is_placeable(
    grid: &RmgGrid,
    scratch: &RmgScratch,
    ids: &TileIds,
    rect: (i32, i32, i32, i32),
) -> bool {
    let (rx, ry, w, h) = rect;

    if !corners_in_diamond(scratch, rect) {
        return false;
    }

    let reference_level = grid
        .get(rx, ry)
        .expect("validated end origin is in-band")
        .level;

    // Exclusive on both axes: exactly the rect, nothing around it.
    for y in ry..(ry + h) {
        for x in rx..(rx + w) {
            let cell = *grid.get(x, y).expect("validated end cell is in-band");
            if cell.level != reference_level {
                return false;
            }
            if !tile_is_placeable(ids, cell.tile) {
                return false;
            }
        }
    }
    true
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::playfield::PlayfieldBounds;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock, TileBlocks};
    use crate::map::theater::TheaterCliffRanges;

    /// Tile bases the fixtures address families by. Spaced far enough apart
    /// that no span reaches the next.
    const WATER: i32 = 500;
    const GREEN: i32 = 100;
    const PAVE: i32 = 600;
    const MISC_PAVE: i32 = 620;
    const PAVED_ROAD: i32 = 640;
    const PAVED_ROAD_END: i32 = 660;

    fn ids() -> TileIds {
        TileIds {
            clear: 0,
            ramp_base: 200,
            ramp_smooth: 220,
            slope_set_pieces: -1,
            rough: -1,
            sand: -1,
            green: GREEN,
            rough_lat: -1,
            sand_lat: -1,
            green_lat: 110,
            pave_lat: -1,
            pave: PAVE,
            water_base: WATER,
            shore: 400,
            water_bridge: -1,
            misc_pave: MISC_PAVE,
            paved_roads: PAVED_ROAD,
            paved_road_ends: PAVED_ROAD_END,
            medians: -1,
            cliffs: TheaterCliffRanges::default(),
        }
    }

    fn harness() -> (RmgGrid, RmgScratch) {
        let (dmin, dmax) = (34, 34 + 2 * 42);
        let stride = (34 + 42 + 1) as usize;
        let mut grid = RmgGrid::new(stride, dmin, dmax);
        let scratch = RmgScratch::new(stride, dmin, dmax);
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            let cell = grid.get_mut(x, y).expect("native cell");
            cell.tile = 0;
            cell.level = 4;
            cell.overlay = -1;
        }
        (grid, scratch)
    }

    struct OneByOne(TileBlock);

    impl OneByOne {
        fn new() -> Self {
            Self(TileBlock {
                width: 1,
                height: 1,
                subtiles: vec![Some(SubTile {
                    height: 9,
                    terrain: 0,
                    slope: 7,
                })],
            })
        }
    }

    impl TileBlocks for OneByOne {
        fn block(&self, _tile: i32) -> Option<&TileBlock> {
            Some(&self.0)
        }
    }

    fn playfield() -> PlayfieldBounds {
        PlayfieldBounds::from_normalized_local_size(74, 2, 5, 70, 70)
    }

    /// A rect that sits inside the grid array but outside the map diamond,
    /// painted so that every check except the corner probes would pass.
    fn off_diamond_rect() -> ((i32, i32, i32, i32), RmgGrid, RmgScratch) {
        let rect = (16, 16, 6, 3);
        let (mut grid, scratch) = harness();
        for y in 16..=19 {
            for x in 16..=22 {
                let cell = grid.cell_native_mut(x, y);
                cell.tile = 0;
                cell.level = 4;
                cell.overlay = -1;
            }
        }
        assert!(!scratch.in_diamond(16, 16), "the rect really does hang off");
        (rect, grid, scratch)
    }

    /// A scratch whose records are all unowned except the listed cells, which
    /// must be inside the diamond so that they carry a stamped coordinate.
    fn scratch_owning(cells: &[(i32, i32)], region: i32) -> RmgScratch {
        let (dmin, dmax) = (34, 34 + 2 * 42);
        let width = (34 + 42 + 1) as usize;
        let mut scratch = RmgScratch::new(width, dmin, dmax);
        for cell in scratch.cells_mut() {
            cell.region = -1;
        }
        for &(x, y) in cells {
            assert!(scratch.in_diamond(x, y), "fixture cell ({x},{y}) is inside");
            scratch.get_mut(x, y).region = region;
        }
        scratch
    }

    #[test]
    fn a_record_that_never_got_a_coordinate_is_rejected_not_returned_as_zero_zero() {
        // The out-of-diamond record is given the region id too, so the region
        // test alone cannot refuse it. Only its unstamped (0, 0) coordinate
        // can. Drop that check and this returns (0, 0) about half the time.
        let mut scratch = scratch_owning(&[(40, 48)], 7);
        let unstamped = scratch.get_mut(16, 16);
        assert_eq!((unstamped.x, unstamped.y), (0, 0), "really unstamped");
        unstamped.region = 7;

        let mut rng = RmgRng::new(11);
        for _ in 0..64 {
            assert_eq!(pick_seed_cell(&mut rng, &scratch, 7), Some((40, 48)));
        }
    }

    #[test]
    fn an_empty_region_gives_up_where_the_original_would_spin_forever() {
        let scratch = scratch_owning(&[], 7);
        let mut rng = RmgRng::new(2);
        let mut expected_rng = RmgRng::new(2);
        assert_eq!(pick_seed_cell(&mut rng, &scratch, 7), None);
        assert_eq!(
            rng.next_u32(),
            expected_rng.next_u32(),
            "the impossible-case pre-scan must not spend a draw"
        );
    }

    #[test]
    fn endpoint_regions_must_be_the_exact_requested_unordered_pair() {
        assert!(exact_region_pair(1, 2, 2, 1));
        assert!(!exact_region_pair(1, 3, 1, 2));
        assert!(!exact_region_pair(1, 1, 1, 2));
    }

    #[test]
    fn strict_attempt_length_bands_use_the_zero_based_attempt() {
        for (attempt, refused, accepted) in [
            (24, 8, 7),
            (25, 9, 8),
            (49, 9, 8),
            (50, 10, 9),
            (174, 14, 13),
            (175, 15, 14),
            (199, 15, 14),
        ] {
            assert!(!span_allowed(attempt, refused), "attempt {attempt}");
            assert!(span_allowed(attempt, accepted), "attempt {attempt}");
        }
    }

    /// Ares RMG_PlaceWEBridge / RMG_PlaceNSBridge (Ares.dll 1006ADB0 /
    /// 1006AD90, hooks 0x58FA51 / 0x58FE7B): a deck longer than it is wide
    /// commits past ValidateLowBridgeDeckArea; a square deck is validated.
    #[test]
    fn elongated_decks_skip_the_deck_validator_only_with_ares_loaded() {
        let commits = |axis: DeckAxis, rect: (i32, i32, i32, i32), ares: bool| {
            let (mut grid, mut scratch) = harness();
            // An overlay in the validator's one-past margin refuses the deck.
            let (x, y, w, h) = rect;
            grid.get_mut(x + w, y + h).unwrap().overlay = 1;
            let blocks = OneByOne::new();
            let playfield = playfield();
            let identity = ids();
            let mut rng = RmgRng::new(5);
            let mut structures = Vec::new();
            let mut trace = RmgConstructionTrace::default();
            let mut ctx = CarveCtx {
                grid: &mut grid,
                scratch: &mut scratch,
                ids: &identity,
                blocks: &blocks,
                rng: &mut rng,
                playfield: &playfield,
                ares,
            };
            let span = w.max(h) - 1;
            let candidate = DeckCandidate { axis, rect, span };
            commit_candidate(&mut ctx, candidate, &mut structures, &mut trace)
        };
        for ares in [false, true] {
            assert_eq!(commits(DeckAxis::EastWest, (40, 48, 6, 3), ares), ares);
            assert_eq!(commits(DeckAxis::NorthSouth, (40, 48, 3, 6), ares), ares);
            assert!(!commits(DeckAxis::EastWest, (40, 48, 3, 3), ares));
        }
    }

    #[test]
    fn a_rect_hanging_off_the_map_refuses_at_the_corners() {
        // Every OTHER condition is made to pass over the swept area first, so
        // the corner probes are the only thing left that can refuse. Without
        // that the level check does the work and the probes could be deleted
        // with this test still green.
        let (rect, mut grid, scratch) = off_diamond_rect();
        assert!(!deck_area_is_clear(&mut grid, &scratch, &ids(), rect));
    }

    #[test]
    fn ordinary_terrain_refuses_an_end_piece() {
        let (mut grid, scratch) = harness();
        grid.get_mut(42, 49).expect("native cell").tile = GREEN;
        assert!(!end_area_is_placeable(
            &grid,
            &scratch,
            &ids(),
            (40, 48, 6, 3)
        ));
    }
}
