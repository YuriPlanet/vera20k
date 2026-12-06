//! Passability-zone recomputation for the starts phase.
//!
//! Before selecting start regions the original reclassifies every cell into a
//! passability class, scanline-flood-fills base zones over the linear cell
//! array, collects zone adjacency edges, and derives per-movement-kind zone
//! tables. The starts phase then keeps only cells whose derived zone matches
//! the derived zone of the largest base component. This module reproduces
//! that pipeline over the generator's grid.
//!
//! Cells are classified through the shared `RecalcZoneType @ 0x00483C80`
//! owner from their terrain, the low-bridge deck overlays the connector pass
//! stamps and the bridge-repair huts it places; nothing else is on the map
//! when the starts phase asks. Native comparisons:
//! `tools/rmg_oracle/start_zones.{py,json}`.

use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::{
    is_behind_cliff, overlay_reduced_zone_type, recalc_land_decision,
    recalc_zone_type_for_wheel_block,
};
use crate::map::rmg::grid::{CellRef, RmgGrid};
use crate::map::zone_build::build_base_zone_components;
use crate::rules::overlay_types::{
    OverlayTypeFlags, OverlayTypeRegistry, uses_early_recalc_land_branch,
};

use super::shore::TileBlocks;

/// Number of land types the class tables index.
pub const LAND_TYPES: usize = 16;

/// Passability classes the zone tables index.
const CLASS_CLEAR: u8 = 0;
const CLASS_BEACH: u8 = 3;
const CLASS_WATER: u8 = 4;
const CLASS_OUTSIDE: u8 = 7;

/// The land type the CliffBack reclass writes.
pub const LAND_ROCK: u8 = 3;

/// What `RecalcAttributes @ 0x0047D2B0` and `RecalcZoneType @ 0x00483C80`
/// read from one overlay type: its `Land=` (`+0x298`), whether that land
/// replaces the tile's (the early branch: Wall, Railroad or
/// `NoUseTileLandType=`), and the class its Crushable, Wall, Wheel-0 Land,
/// IsARock and IsRubble keys give.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayZoneFacts {
    pub land: u8,
    pub early_land: bool,
    pub zone_type: Option<u8>,
}

impl OverlayZoneFacts {
    pub fn from_flags(flags: &OverlayTypeFlags) -> Self {
        Self {
            land: flags.land.as_index(),
            early_land: uses_early_recalc_land_branch(flags),
            zone_type: overlay_reduced_zone_type(Some(flags)),
        }
    }

    /// The facts for every overlay id the rules list, in id order.
    pub fn from_registry(registry: &OverlayTypeRegistry) -> Vec<Self> {
        (0..=u8::MAX)
            .map_while(|id| registry.flags(id).map(Self::from_flags))
            .collect()
    }
}

/// The movement kind the starts phase filters by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneKind {
    /// Map types 0..=2.
    Amphibious,
    /// Map types 3..=4.
    Normal,
}

impl ZoneKind {
    pub fn for_map_type(map_type: i32) -> Self {
        if matches!(map_type, 3 | 4) {
            Self::Normal
        } else {
            Self::Amphibious
        }
    }

    /// The classes the binary passability row allows.
    fn passable(self, class: u8) -> bool {
        match self {
            Self::Amphibious => matches!(class, CLASS_CLEAR | CLASS_BEACH | CLASS_WATER),
            Self::Normal => class == CLASS_CLEAR,
        }
    }
}

/// Geometry inputs to the classifier and frame tests.
#[derive(Debug, Clone, Copy)]
pub struct ZoneParams<'a> {
    /// The playfield: the padded `Size` width and the LocalSize, which
    /// generated maps set to `(2, 5, gen_w, gen_h)`.
    pub playfield: PlayfieldBounds,
    /// Per-land-type "Wheel speed <= 1%" flags from the rules terrain data.
    pub wheel_impassable: [bool; LAND_TYPES],
    /// Low byte of `[General] CliffBackImpassability=`.
    pub cliff_back_impassability: u8,
    /// [`OverlayZoneFacts`] by overlay id.
    pub overlays: &'a [OverlayZoneFacts],
}

/// The computed zone field the starts phase consumes.
#[derive(Debug)]
pub struct ZoneField {
    stride: usize,
    /// One passability class per linear cell, as the shared topology reads it.
    classes: Vec<u8>,
    /// Base zone per linear cell; 0 means unzoned.
    zone_ids: Vec<u16>,
    /// Derived zone per base zone id; entry 0 is the 0xFFFF sentinel,
    /// impassable zones hold 1, merged passable groups 2..
    derived: Vec<u16>,
    /// The base zone `RebuildZoneConnectivity @ 0x0056C510` returns: the
    /// strictly largest component, the first (lowest id) on ties. Only the
    /// native comparisons read it.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only the native comparisons read it")
    )]
    largest: u16,
    /// Derived zone of the largest base component (first wins ties).
    pub reference: u16,
}

impl ZoneField {
    fn index(&self, x: i32, y: i32) -> usize {
        // The original's cell->record index clamps into the array instead of
        // rejecting out-of-range coordinates.
        let raw = y as i64 * self.stride as i64 + x as i64;
        raw.clamp(0, self.classes.len() as i64 - 1) as usize
    }

    /// Derived zone id for the active kind at a cell.
    pub fn zone(&self, x: i32, y: i32) -> u16 {
        self.derived[usize::from(self.zone_ids[self.index(x, y)])]
    }

    /// Passability class at a cell.
    pub fn class(&self, x: i32, y: i32) -> u8 {
        self.classes[self.index(x, y)]
    }

    /// Base zone record at a cell, the derived table and the largest base
    /// zone, for native comparisons.
    #[cfg(test)]
    pub(crate) fn native_parts(&self, x: i32, y: i32) -> (u16, &[u16], u16) {
        (self.zone_ids[self.index(x, y)], &self.derived, self.largest)
    }

    /// The start-region cell filter: plain clear ground in the reference
    /// derived zone.
    pub fn is_reference_ground(&self, x: i32, y: i32) -> bool {
        self.class(x, y) == CLASS_CLEAR && self.zone(x, y) == self.reference
    }

    /// A declared field for native comparisons that supply the zones: `typed`
    /// cells take a non-clear class, `ground` cells the reference zone and
    /// every other cell a second zone.
    #[cfg(test)]
    pub(crate) fn declared(
        stride: usize,
        typed: impl Fn(i32, i32) -> bool,
        ground: impl Fn(i32, i32) -> bool,
    ) -> Self {
        let mut classes = vec![CLASS_OUTSIDE; stride * stride];
        let mut zone_ids = vec![0u16; stride * stride];
        for index in 0..stride * stride {
            let (x, y) = ((index % stride) as i32, (index / stride) as i32);
            classes[index] = if typed(x, y) {
                CLASS_BEACH
            } else {
                CLASS_CLEAR
            };
            zone_ids[index] = if ground(x, y) { 1 } else { 2 };
        }
        Self {
            stride,
            classes,
            zone_ids,
            derived: vec![0xFFFF, 2, 3],
            largest: 1,
            reference: 2,
        }
    }
}

/// The land type `CellClass::RecalcAttributes @ 0x0047D2B0` leaves on a
/// generated cell, read through the shared [`recalc_land_decision`] owner.
///
/// The grid supplies the terrain byte and the CliffBack neighbour test; the
/// branch order (early overlay vs TMP terrain, then the CliffBack Rock
/// reclass) lives in `cell_recalc`. This reads the levels current when the
/// zone and tech stages ask, not a stored Recalc result.
pub fn recalc_land(
    grid: &RmgGrid,
    blocks: &dyn TileBlocks,
    cliff_back_impassability: u8,
    early_land: Option<u8>,
    x: i32,
    y: i32,
) -> u8 {
    let Some(cell) = grid.get(x, y) else {
        return 0;
    };
    // Early overlay branch: native replaces the land before reading the tile
    // block, so keep that read out of this path.
    if let Some(land) = early_land {
        return recalc_land_decision(0, Some(land), cliff_back_impassability, || {
            behind_cliff(grid, x, y)
        });
    }
    // Sub-tile terrain byte; unassigned/clear tiles and missing block data
    // read as terrain 0 (clear), matching the retail clear tiles.
    let terrain = blocks
        .block(cell.tile)
        .and_then(|block| {
            block
                .subtiles
                .get(cell.sub_tile as usize)
                .copied()
                .flatten()
        })
        .map_or(0, |sub| sub.terrain);
    recalc_land_decision(terrain, None, cliff_back_impassability, || {
        behind_cliff(grid, x, y)
    })
}

/// The CliffBack neighbour test on the generated grid; a missing neighbour
/// reads the shared Dummy's level.
fn behind_cliff(grid: &RmgGrid, x: i32, y: i32) -> bool {
    let level = grid.get(x, y).map_or(0, |cell| cell.level as i8);
    is_behind_cliff(x as i16, y as i16, level, |nx, ny| {
        let (nx, ny) = (i32::from(nx), i32::from(ny));
        grid.get(nx, ny)
            .unwrap_or_else(|| grid.ref_cell(CellRef::Border))
            .level as i8
    })
}

/// One cell's class: `RecalcZoneType @ 0x00483C80` over the land type
/// `RecalcAttributes @ 0x0047D2B0` leaves.
///
/// The land comes from [`recalc_land`], with an early-branch overlay's own
/// land. The only occupier at starts
/// time is the bridge-repair hut (`PlaceBridgeRepairHut @ 0x005904B0`), a
/// building: the occupier walk's class-6 write needs a `FirestormWall=`
/// type (`+0x16C0`, `0x00483D8E..0x00483DAC`) or is overwritten by the class-0
/// exit at `0x00483DD4`, so the hut leaves its cell class 0.
fn classify(grid: &RmgGrid, blocks: &dyn TileBlocks, params: &ZoneParams, x: i32, y: i32) -> u8 {
    let cell = match grid.get(x, y) {
        Some(cell) => *cell,
        None => return CLASS_OUTSIDE,
    };
    // `MapClass::IsCellInPlayfield @ 0x00578460` with checkLevel (0x00483C90).
    let in_playfield =
        params
            .playfield
            .contains_height_aware_packed(x, y, cell.level as i8, cell.slope);
    let overlay = usize::try_from(cell.overlay)
        .ok()
        .and_then(|id| params.overlays.get(id));
    let early_land = overlay
        .filter(|facts| facts.early_land)
        .map(|facts| facts.land);
    let land = recalc_land(
        grid,
        blocks,
        params.cliff_back_impassability,
        early_land,
        x,
        y,
    );
    let wheel_blocked = params
        .wheel_impassable
        .get(usize::from(land))
        .copied()
        .unwrap_or(false);
    recalc_zone_type_for_wheel_block(
        !in_playfield,
        overlay.and_then(|facts| facts.zone_type),
        land,
        wheel_blocked,
        None,
    )
}

/// Compute the zone field for a generated map.
pub fn compute(
    grid: &RmgGrid,
    blocks: &dyn TileBlocks,
    params: &ZoneParams,
    kind: ZoneKind,
) -> ZoneField {
    let stride = grid.width();
    // Slots without a cell stay class 7 / level 0.
    let mut classes = vec![CLASS_OUTSIDE; stride * stride];
    let mut levels = vec![0u8; stride * stride];
    for y in 0..stride as i32 {
        for x in 0..stride as i32 {
            if let Some(cell) = grid.get(x, y) {
                let index = y as usize * stride + x as usize;
                classes[index] = classify(grid, blocks, params, x, y);
                levels[index] = cell.level;
            }
        }
    }

    // `RebuildZoneConnectivity @ 0x0056C510` and its flood `0x0056CB90` own
    // the scanline fill, adjacency and derived rows; the starts stage only
    // supplies its classes, levels and MovementZone.
    let components = build_base_zone_components(
        &classes,
        &levels,
        stride as u16,
        stride as u16,
        |class| kind.passable(class),
        0,
    );
    let zone_ids: Vec<u16> = components
        .zone_ids
        .iter()
        .map(|&zone| zone as u16)
        .collect();
    let mut derived: Vec<u16> = components.derived.iter().map(|&zone| zone as u16).collect();
    derived[0] = 0xFFFF;
    let largest = components.largest as u16;

    ZoneField {
        stride,
        classes,
        reference: derived[usize::from(largest)],
        zone_ids,
        derived,
        largest,
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock, TileBlocks};

    /// Terrain bytes per tile id: 0 clear, 9 water, 0xA beach, 7 rock.
    struct TerrainBlocks;

    impl TileBlocks for TerrainBlocks {
        fn block(&self, tile: i32) -> Option<&TileBlock> {
            static CLEAR: std::sync::OnceLock<TileBlock> = std::sync::OnceLock::new();
            static WATER: std::sync::OnceLock<TileBlock> = std::sync::OnceLock::new();
            static BEACH: std::sync::OnceLock<TileBlock> = std::sync::OnceLock::new();
            static ROCK: std::sync::OnceLock<TileBlock> = std::sync::OnceLock::new();
            let block = |terrain: u8| TileBlock {
                width: 1,
                height: 1,
                subtiles: vec![Some(SubTile {
                    height: 0,
                    terrain,
                    slope: 0,
                })],
            };
            Some(match tile {
                500..=599 => WATER.get_or_init(|| block(9)),
                400..=449 => BEACH.get_or_init(|| block(0xA)),
                300 => ROCK.get_or_init(|| block(7)),
                _ => CLEAR.get_or_init(|| block(0)),
            })
        }
    }

    fn wheel() -> [bool; LAND_TYPES] {
        // Stock rules: only Rock (3) has Wheel=0% among the land types the
        // generator can produce.
        let mut flags = [false; LAND_TYPES];
        flags[3] = true;
        flags
    }

    fn world() -> (RmgGrid, ZoneParams<'static>) {
        let (gen_w, gen_h) = (20, 16);
        let (map_w, map_h) = (gen_w + 4, gen_h + 12);
        let stride = (map_w + map_h + 1) as usize;
        let mut grid = RmgGrid::new(stride, map_w, map_w + 2 * map_h);
        let coords: Vec<(i32, i32)> = grid.native_cells().collect();
        for (x, y) in coords {
            grid.get_mut(x, y).unwrap().tile = 0;
        }
        let params = ZoneParams {
            playfield: PlayfieldBounds::from_normalized_local_size(map_w, 2, 5, gen_w, gen_h),
            wheel_impassable: wheel(),
            cliff_back_impassability: 2,
            overlays: &[],
        };
        (grid, params)
    }

    fn playable(grid: &RmgGrid, params: &ZoneParams) -> Vec<(i32, i32)> {
        grid.native_cells()
            .filter(|&(x, y)| {
                let cell = grid.get(x, y).unwrap();
                params
                    .playfield
                    .contains_height_aware_packed(x, y, cell.level as i8, cell.slope)
            })
            .collect()
    }

    #[test]
    fn uniform_land_is_one_reference_zone() {
        let (grid, params) = world();
        let field = compute(&grid, &TerrainBlocks, &params, ZoneKind::Amphibious);
        let cells = playable(&grid, &params);
        assert!(!cells.is_empty());
        for &(x, y) in &cells {
            assert_eq!(field.class(x, y), 0, "({x},{y}) is clear");
            assert!(field.is_reference_ground(x, y), "({x},{y}) in reference");
        }
    }

    #[test]
    fn border_ring_is_class_seven() {
        let (grid, params) = world();
        let field = compute(&grid, &TerrainBlocks, &params, ZoneKind::Amphibious);
        let playable: std::collections::HashSet<(i32, i32)> =
            playable(&grid, &params).into_iter().collect();
        let mut outside = 0;
        for (x, y) in grid.native_cells().collect::<Vec<_>>() {
            if !playable.contains(&(x, y)) {
                assert_eq!(field.class(x, y), 7, "({x},{y}) outside the frame");
                assert!(!field.is_reference_ground(x, y));
                outside += 1;
            }
        }
        assert!(outside > 0, "the local frame is tighter than the diamond");
    }

    /// A small rectangle of playable cells around the playable centroid.
    fn patch(cells: &[(i32, i32)], half_w: i32, half_h: i32) -> Vec<(i32, i32)> {
        let center = cells[cells.len() / 2];
        cells
            .iter()
            .copied()
            .filter(|&(x, y)| (x - center.0).abs() <= half_w && (y - center.1).abs() <= half_h)
            .collect()
    }

    #[test]
    fn amphibious_merges_water_and_land_when_levels_touch() {
        let (mut grid, params) = world();
        // A lake at land level: same level means shoreline edges register.
        let cells = playable(&grid, &params);
        let lake = patch(&cells, 2, 1);
        assert!(!lake.is_empty());
        for &(x, y) in &lake {
            grid.get_mut(x, y).unwrap().tile = 500;
        }
        let field = compute(&grid, &TerrainBlocks, &params, ZoneKind::Amphibious);
        let land = cells
            .iter()
            .copied()
            .find(|coord| !lake.contains(coord))
            .unwrap();
        assert_eq!(field.class(lake[0].0, lake[0].1), 4, "water class");
        assert_eq!(
            field.zone(lake[0].0, lake[0].1),
            field.zone(land.0, land.1),
            "amphibious groups the lake with the shore"
        );
        assert!(
            !field.is_reference_ground(lake[0].0, lake[0].1),
            "water is not start ground"
        );
        assert!(field.is_reference_ground(land.0, land.1));
    }

    #[test]
    fn normal_kind_keeps_water_out_of_the_reference() {
        let (mut grid, params) = world();
        let cells = playable(&grid, &params);
        let lake = patch(&cells, 2, 1);
        for &(x, y) in &lake {
            grid.get_mut(x, y).unwrap().tile = 500;
        }
        let field = compute(&grid, &TerrainBlocks, &params, ZoneKind::Normal);
        assert_ne!(
            field.zone(lake[0].0, lake[0].1),
            field.reference,
            "normal kind never merges water into the land group"
        );
    }

    #[test]
    fn level_gaps_split_zones_and_block_edges() {
        let (mut grid, params) = world();
        let cells = playable(&grid, &params);
        // A raised plateau: same class, level gap of 4 -> separate base
        // zone, no adjacency edge, so Normal derives two groups.
        let plateau = patch(&cells, 2, 1);
        for &(x, y) in &plateau {
            grid.get_mut(x, y).unwrap().level = 8;
        }
        let field = compute(&grid, &TerrainBlocks, &params, ZoneKind::Normal);
        let land = cells
            .iter()
            .copied()
            .find(|coord| !plateau.contains(coord))
            .unwrap();
        assert_ne!(
            field.zone(plateau[0].0, plateau[0].1),
            field.zone(land.0, land.1),
            "a 4-level cliff splits the derived zones"
        );
    }

    #[test]
    fn rock_is_wheel_blocked_and_never_reference_ground() {
        let (mut grid, params) = world();
        let cells = playable(&grid, &params);
        let rock = cells[cells.len() / 2];
        grid.get_mut(rock.0, rock.1).unwrap().tile = 300;
        let field = compute(&grid, &TerrainBlocks, &params, ZoneKind::Amphibious);
        assert_eq!(field.class(rock.0, rock.1), 6);
        assert!(!field.is_reference_ground(rock.0, rock.1));
    }

    #[test]
    fn zone_field_is_deterministic() {
        let build = || {
            let (mut grid, params) = world();
            let cells = playable(&grid, &params);
            for &(x, y) in cells.iter().filter(|&&(x, y)| (x + y) % 7 == 0) {
                grid.get_mut(x, y).unwrap().tile = 500;
            }
            let field = compute(&grid, &TerrainBlocks, &params, ZoneKind::Amphibious);
            let snapshot: Vec<(u8, u16)> = grid
                .native_cells()
                .map(|(x, y)| (field.class(x, y), field.zone(x, y)))
                .collect();
            (field.reference, snapshot)
        };
        assert_eq!(build(), build());
    }
}
