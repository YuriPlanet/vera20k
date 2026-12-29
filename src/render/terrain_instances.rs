//! Visible terrain sprite-instance construction for the base terrain pass.
//!
//! Render-owned (F05): culling, UV lookup, lighting, fog, and bridge-aware
//! instance emission over the immutable `map::terrain` grid. Map keeps
//! parsing and static projection; the app render pass is the only caller.

use crate::map::lighting::CellLightGrid;
use crate::map::resolved_terrain::{IceTiles, ResolvedTerrainGrid};
use crate::map::terrain::{
    HEIGHT_STEP, TILE_HEIGHT, TILE_WIDTH, TerrainCell, TerrainGrid, TilePlacement, UvLookupFn,
};
use crate::render::batch::SpriteInstance;
use crate::render::draw_state::DrawState;
use crate::render::native_z;
use crate::render::palette_light::PaletteLight;
use crate::rules::ice_rules::IceStrength;

/// Cull margin in screen pixels beyond the viewport on every side.
const CULL_MARGIN: f32 = 120.0;

/// Visible ordinary terrain instances drawn in the base terrain pass.
#[derive(Default)]
pub struct TerrainInstances {
    /// Normal terrain — drawn in the base terrain pass, in walk order.
    pub normal: Vec<SpriteInstance>,
    /// Each tile's [`walk_key`], ascending.
    pub walk: Vec<u32>,
}

/// A cell's place in the tile walk (`Render_Tiles_In_Rect @ 0x006D7560`):
/// X+Y ascending, then X ascending. Each tile draws with LessEqual and writes
/// Z, so where overlapping tiles store equal Z the later one shows; and
/// `CellOverlay_TileDraw @ 0x00480350` blits each cell's smudge right after
/// its tile (`0x004804F5`), without Z, so only the tiles walked after it
/// can cover it.
pub fn walk_key(rx: u16, ry: u16) -> u32 {
    ((u32::from(rx) + u32::from(ry)) << 16) | u32::from(rx)
}

/// The projected map and its tile traversal. Other users, including radar,
/// still see the grid in its original screen-height order. Installing a new
/// grid replaces the index with it.
pub struct TerrainDrawGrid {
    grid: TerrainGrid,
    order: Vec<usize>,
    rows: Vec<WalkRow>,
}

/// A diagonal of constant X+Y. Elevation changes its vertical extent, so
/// screen height alone cannot determine which row draws first.
struct WalkRow {
    range: std::ops::Range<usize>,
    top: f32,
    bottom: f32,
}

impl TerrainDrawGrid {
    pub fn new(grid: TerrainGrid) -> Self {
        let cells = &grid.cells;
        let key = |slot: usize| walk_key(cells[slot].rx, cells[slot].ry);
        let mut order: Vec<_> = (0..cells.len()).collect();
        order.sort_unstable_by_key(|&slot| key(slot));

        let mut rows = Vec::new();
        let mut start = 0;
        for row in order.chunk_by(|&a, &b| {
            key(a) >> 16 == key(b) >> 16 && cells[a].screen_x <= cells[b].screen_x
        }) {
            let mut top = f32::INFINITY;
            let mut bottom = f32::NEG_INFINITY;
            for &slot in row {
                top = top.min(cells[slot].screen_y);
                bottom = bottom.max(cells[slot].screen_y + TILE_HEIGHT);
            }
            let end = start + row.len();
            rows.push(WalkRow {
                range: start..end,
                top,
                bottom,
            });
            start = end;
        }
        Self { grid, order, rows }
    }

    pub fn grid(&self) -> &TerrainGrid {
        &self.grid
    }

    fn visible_cells(
        &self,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
    ) -> impl Iterator<Item = &TerrainCell> {
        let cells = &self.grid.cells;
        self.rows
            .iter()
            .filter(move |row| row.bottom >= top && row.top <= bottom)
            .flat_map(move |row| {
                // In one diagonal, increasing X also increases screen X.
                // Keep tiles touching either edge, just as on the vertical axis.
                let slots = &self.order[row.range.clone()];
                let start = slots.partition_point(|&i| cells[i].screen_x + TILE_WIDTH < left);
                let rest = &slots[start..];
                let count = rest.partition_point(|&i| cells[i].screen_x <= right);
                &rest[..count]
            })
            .map(move |&i| &cells[i])
            .filter(move |cell| cell.screen_y + TILE_HEIGHT >= top && cell.screen_y <= bottom)
    }
}

/// WaterSet starts with six 2x2 open-water templates. Anchor each group
/// to map coordinates so that consecutive breaks uncover one stable image.
fn sea_tile(tiles: IceTiles, rx: u16, ry: u16) -> Option<(u16, u8)> {
    let first = u16::try_from(tiles.water).ok()?;
    let seed = u32::from(rx / 2).wrapping_mul(1_597_334_677)
        ^ u32::from(ry / 2).wrapping_mul(3_812_015_801);
    let variant = ((seed ^ (seed >> 16)) % 6) as u16;
    Some((
        first.checked_add(variant)?,
        ((rx & 1) | ((ry & 1) << 1)) as u8,
    ))
}

/// Encode an atlas origin, reserving zero for a missing sample.
fn packed_terrain_uv(tile: TilePlacement) -> u32 {
    let [u, v] = tile.uv_origin.map(|x| (x * 65535.0).round() as u32);
    (u | (v << 16)).wrapping_add(1)
}

/// Each transition tile has three 3x3 masks, in row order. The same cell
/// contributes to both sides of every join, including adjacent beach and
/// snow art. A hole or refreeze changes the masks with the live tiles.
/// The terrain pass uses the unused house remap attribute for these bits.
fn ice_surface(
    terrain: &ResolvedTerrainGrid,
    tiles: IceTiles,
    cell: &TerrainCell,
    strength: Option<IceStrength>,
    water_uvs: [u32; 3],
) -> DrawState {
    use crate::rules::terrain_rules::LandType;

    let mut sheet = 0u32;
    let mut water = 0u32;
    let mut coast = 0u32;
    let mut cracked = 0u32;
    let mut thin = 0u32;
    let thin_tile = strength
        .filter(|field| field.staged_regrowth)
        .map(|_| tiles.thin_ice_tile());
    let mut water_uv = 0;
    for dy in -1_i16..=1 {
        for dx in -1_i16..=1 {
            let Some(other) = terrain.draw_attributes(
                cell.rx.wrapping_add_signed(dx),
                cell.ry.wrapping_add_signed(dy),
            ) else {
                continue;
            };
            let bit = 1u32 << ((dy + 1) * 3 + dx + 1);
            let id = other.final_tile_index;
            if tiles.is_smoothed_family(id) {
                sheet |= bit;
                if Some(id) == thin_tile {
                    thin |= bit;
                } else if tiles.is_cracked(id) {
                    cracked |= bit;
                }
            } else if tiles.is_edge_piece(id) {
                water |= bit;
                if bit == 16
                    && let Some(i) = tiles
                        .ice
                        .iter()
                        .position(|&base| (0x11..0x3f).contains(&(id - base)))
                {
                    water_uv = water_uvs[i];
                }
            } else if tiles.is_water(id) || other.base_land_type == LandType::Water.as_index() {
                // Only the ice tiles have chips to shade. Normal water
                // keeps the theatre's own colour and lighting.
                if bit == 16 {
                    return DrawState::default();
                }
                water |= bit;
            } else if bit == 16
                && !matches!(
                    LandType::from_index(other.base_land_type),
                    Some(LandType::Clear | LandType::Beach)
                )
                && !(other.base_land_type == LandType::Rough.as_index() && terrain.is_icy_snow(id))
            {
                // Roads and rock still bound the ice on neighbouring
                // diamonds, but the snow must not obscure their own art.
                return DrawState::default();
            }
            // Only the permanent sea gets the wide, broken floes. A ship
            // cut or a hole in a regrowing sheet keeps its narrow rim.
            if water & bit != 0
                && other.legacy_ice_byte == 0
                && tiles.edge_eligible(other.source_tile_index)
            {
                coast |= bit;
            }
        }
    }
    // On a broken tile the rim follows every dry neighbour. Leaving a
    // cliff out of the mask lets the water reach the straight edge of
    // its diamond. Keep the actual snow and cliff art on the dry side.
    if water_uv != 0 {
        // Preserve the artwork of small breaks. A channel turning along
        // land can reach opposite rows or columns via diagonal cells,
        // even when neither pair of opposite sides is open.
        if water.count_ones() <= 4 {
            let through =
                water & 0b000_101_000 == 0b000_101_000 || water & 0b010_000_010 == 0b010_000_010;
            let near_land = (sheet | water) != 0x1ff;
            let spans_x = water & 0b001_001_001 != 0 && water & 0b100_100_100 != 0;
            let spans_y = water & 0b000_000_111 != 0 && water & 0b111_000_000 != 0;
            if !through && !(near_land && (spans_x || spans_y)) {
                water_uv = 0;
            }
        }
        sheet = !water & 0x1ff;
    }
    if sheet == 0 {
        return DrawState::default();
    }
    // Distance to snow at shared vertices, in half-cell steps. Across an
    // edge both diamonds find the same banks, including at inside corners.
    // Openings in the ice never turn into new banks.
    let mut snow = [0.0_f32; 4];
    // The overview averages several map pixels into one. Reach two cells
    // farther inland so the snow transition survives that reduction.
    let picture = terrain.is_picture();
    let radius = if picture { 4_i16 } else { 2 };
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let Some(other) = terrain.draw_attributes(
                cell.rx.wrapping_add_signed(dx),
                cell.ry.wrapping_add_signed(dy),
            ) else {
                continue;
            };
            let id = other.final_tile_index;
            if tiles.is_water(id) || tiles.is_smoothed_family(id) || tiles.is_edge_piece(id) {
                continue;
            }
            for (weight, (x, y)) in snow.iter_mut().zip([(-1, -1), (1, -1), (-1, 1), (1, 1)]) {
                let distance_sq = (dx * 2 - x).pow(2) + (dy * 2 - y).pow(2);
                let amount = match distance_sq {
                    2 => 1.0,
                    10 if picture => 0.63,
                    18 if picture => 0.40,
                    26 if picture => 0.24,
                    34 if picture => 0.13,
                    50 if picture => 0.044,
                    58 if picture => 0.018,
                    10 => 0.51,
                    18 => 0.23,
                    _ => 0.0,
                };
                *weight = weight.max(amount);
            }
        }
    }
    // A diagonal ship cut alternates between two rows of diamonds.
    // The points on its banks belong to solid tiles. Give just those
    // points the same water underlay as the cut, so the shader can
    // chip into the bank as well as leave fragments out on the water.
    if sheet & 16 != 0 && snow == [0.0; 4] {
        let tip = match water {
            0b000_001_011 => Some((-2, -2)),
            0b000_100_110 => Some((2, -2)),
            0b011_001_000 => Some((-2, 2)),
            0b110_100_000 => Some((2, 2)),
            _ => None,
        };
        // Both arms must continue past the corner and there must be
        // ice across the cut. Open coasts can have the same two arms.
        if let Some((dx, dy)) = tip
            && terrain
                .draw_attributes(
                    cell.rx.wrapping_add_signed(dx),
                    cell.ry.wrapping_add_signed(dy),
                )
                .is_some_and(|t| tiles.is_smoothed_family(t.final_tile_index))
            && [(dx, 0), (0, dy)].into_iter().all(|(x, y)| {
                terrain
                    .draw_attributes(
                        cell.rx.wrapping_add_signed(x),
                        cell.ry.wrapping_add_signed(y),
                    )
                    .is_some_and(|t| tiles.is_edge_piece(t.final_tile_index))
            })
            && let Some(here) = terrain.draw_attributes(cell.rx, cell.ry)
            && let Some(i) = tiles
                .ice
                .iter()
                .position(|&base| (0..=0x10).contains(&(here.final_tile_index - base)))
        {
            water_uv = water_uvs[i];
        }
    }
    // The ice remaining on a broken tile shares its neighbours' tint.
    let weak = if (sheet | water) & 16 != 0 {
        strength.map_or(0, |field| u32::from(field.weak_corners(cell.rx, cell.ry)))
    } else {
        0
    };
    // The fracture bit normally implies a sheet bit. Use the remaining
    // combination (fracture alone) for new ice. This keeps all nine
    // samples available for seamless shading without another attribute.
    DrawState {
        remap_row: (sheet & !thin) | (water << 9) | ((cracked | thin) << 18) | (weak << 27),
        fx_flags: water_uv,
        fx_params: snow,
        // Ground never sinks. The nine sea bits fit exactly in this slot.
        sinking_row: coast as f32,
    }
}

/// Generate SpriteInstance data for all tiles visible in the current viewport.
///
/// Single-layer rendering: each cell draws exactly one tile. LAT transition
/// tiles are fully opaque inside the diamond shape (confirmed via diagnostics),
/// so no base clear-ground layer is needed. Missing tiles are skipped —
/// the caller's UV lookup should provide fallbacks if desired.
///
/// Reuse the previous frame's sprite and walk buffers. Only static geometry
/// determines traversal. Tile choice, elevation and light stay live.
pub fn build_visible_instances(
    terrain: &TerrainDrawGrid,
    lighting_grid: Option<&CellLightGrid>,
    camera_x: f32,
    camera_y: f32,
    screen_width: f32,
    screen_height: f32,
    uv_fn: UvLookupFn<'_>,
    live_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    instances: TerrainInstances,
) -> TerrainInstances {
    build_visible_instances_with_smooth(
        terrain,
        lighting_grid,
        camera_x,
        camera_y,
        screen_width,
        screen_height,
        uv_fn,
        live_terrain,
        instances,
        false,
        None,
        None,
    )
}

/// [`build_visible_instances`] with optional smooth sub-cell lepton lightmap
/// tagging. When `smooth_lighting` is `false`, output is bit-for-bit identical
/// to classic retail lighting.
#[allow(clippy::too_many_arguments)]
pub fn build_visible_instances_with_smooth(
    terrain: &TerrainDrawGrid,
    lighting_grid: Option<&CellLightGrid>,
    camera_x: f32,
    camera_y: f32,
    screen_width: f32,
    screen_height: f32,
    uv_fn: UvLookupFn<'_>,
    live_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    mut instances: TerrainInstances,
    smooth_lighting: bool,
    has_z_data: Option<&dyn Fn(u16, u8, u8) -> bool>,
    strength: Option<IceStrength>,
) -> TerrainInstances {
    let view_left: f32 = camera_x - CULL_MARGIN;
    let view_right: f32 = camera_x + screen_width + CULL_MARGIN;
    let view_top: f32 = camera_y - CULL_MARGIN;
    let view_bottom: f32 = camera_y + screen_height + CULL_MARGIN;

    instances.normal.clear();
    instances.walk.clear();
    let grid = terrain.grid();
    let ice = live_terrain
        .filter(|t| t.uses_bundled_ice())
        .and_then(|t| t.ice_tiles().map(|tiles| (t, tiles)));
    // Plain snow for the banks and drifts, icy snow for the sheet and floes.
    // Only use normal diamonds already present in the tile atlas.
    let mut snow_uvs = [[0.0; 2]; 27]; // base and lettered variants
    let mut snow_count = 0;
    let mut icy_uvs = [0; 27];
    let mut icy_count = 0;
    let mut water_uvs = [0; 3];
    if let (Some((live, tiles)), Some(lookup)) = (ice, uv_fn) {
        // Keep the ice set's own water as a fallback for missing art.
        for (uv, base) in water_uvs.iter_mut().zip(tiles.ice) {
            if let Ok(id) = u16::try_from(base + 0x3f)
                && let Some(tile) = lookup(id, 0, 0)
                && tile.pixel_size == [TILE_WIDTH, TILE_HEIGHT]
                && tile.draw_offset == [0.0, 0.0]
            {
                *uv = packed_terrain_uv(tile);
            }
        }
        let diamond = |id, variant| {
            lookup(id, 0, variant).filter(|tile| {
                tile.pixel_size == [TILE_WIDTH, TILE_HEIGHT] && tile.draw_offset == [0.0; 2]
            })
        };
        let icy_snow = live.icy_snow_tile();
        for variant in 0..snow_uvs.len() as u8 {
            if let Some(tile) = diamond(0, variant) {
                snow_uvs[snow_count] = tile.uv_origin;
                snow_count += 1;
            }
            if let Some(tile) = icy_snow.and_then(|id| diamond(id, variant)) {
                icy_uvs[icy_count] = packed_terrain_uv(tile);
                icy_count += 1;
            }
        }
    }
    for cell in terrain.visible_cells(view_left, view_top, view_right, view_bottom) {
        // No shroud gate: the native tile walk draws every in-bounds cell
        // regardless of explored state (`CellOverlay_TileDraw @ 0x00480350`
        // has no shroud test), and the flat ABuffer curtain blacks out
        // unexplored ground. Culling here left undrawn holes the curtain's
        // feather could not darken — hard south-facing shroud edges wherever
        // the feather extended past the last drawn tile.

        // Bridges and collapsing cliffs can change both tile and elevation.
        // If live art is missing, keep the original pair. Culling still uses
        // the grid position, with a margin of eight levels.
        let place = |tile_id: u16, sub_tile: u8, variant: u8| match &uv_fn {
            Some(f) => f(tile_id, sub_tile, variant),
            None => Some(TilePlacement {
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                pixel_size: [TILE_WIDTH, TILE_HEIGHT],
                draw_offset: [0.0, 0.0],
            }),
        };
        let live = live_terrain.and_then(|terrain| {
            let (key, level) = terrain.tactical_draw_tile(cell.rx, cell.ry)?;
            Some((
                place(key.tile_id, key.sub_tile, key.variant)?,
                level,
                (key.tile_id, key.sub_tile, key.variant),
            ))
        });
        let Some((mut p, level, mut tile_key)) = live.or_else(|| {
            Some((
                place(cell.tile_id, cell.sub_tile, cell.variant)?,
                cell.z,
                (cell.tile_id, cell.sub_tile, cell.variant),
            ))
        }) else {
            continue;
        };
        let level = i32::from(level as i8);

        // Leave projecting cliffs and raised scenery entirely to their own art.
        if let Some((terrain, tiles)) = ice
            && tiles.is_shore(i32::from(tile_key.0))
            && p.pixel_size == [TILE_WIDTH, TILE_HEIGHT]
            && p.draw_offset == [0.0; 2]
            && let Some(id) = terrain.frozen_shore_art(cell.rx, cell.ry)
            && let Some(snow) = place(id, 0, 0)
            && snow.pixel_size == [TILE_WIDTH, TILE_HEIGHT]
            && snow.draw_offset == [0.0; 2]
        {
            p = snow;
            tile_key = (id, 0, 0);
        }
        let mut draw_state = ice
            .filter(|_| p.pixel_size == [TILE_WIDTH, TILE_HEIGHT])
            .map_or_else(DrawState::default, |(terrain, tiles)| {
                ice_surface(terrain, tiles, cell, strength, water_uvs)
            });
        if let Some((_, tiles)) = ice
            && (tiles.is_edge_piece(i32::from(tile_key.0))
                || draw_state.fx_flags != 0
                || (draw_state.sinking_row != 0.0
                    && tiles.is_smoothed_family(i32::from(tile_key.0))))
            && let Some((id, sub)) = sea_tile(tiles, cell.rx, cell.ry)
            && let Some(sea) = place(id, sub, 0)
            && sea.pixel_size == [TILE_WIDTH, TILE_HEIGHT]
            && sea.draw_offset == [0.0; 2]
        {
            if !tiles.has_ice_cover(i32::from(tile_key.0)) || draw_state.remap_row == 0 {
                // A fully open diamond follows the normal terrain sampler,
                // including its zoom filtering and lighting.
                p = sea;
                tile_key = (id, sub, 0);
            } else {
                // Keep the original chip mask on small breaks. Bit 31 tells
                // the shader that this new water UV is not a ship channel.
                if draw_state.fx_flags == 0 {
                    draw_state.remap_row |= 1 << 31;
                }
                draw_state.fx_flags = packed_terrain_uv(sea);
            }
        }

        // Sort depth: the elevation-free iso row of the diamond top. The
        // zdepth pipeline ignores it and derives each pixel's depth from the
        // native tile Z (`TMP_TileBlitter @ 0x00547CF0`):
        //   base = DefaultZ + YOrigin - diamond_top - tileH - tileH*level/2,
        //   pixel = base + zdata, drawn and stored when `pixel <= zbuf`.
        // `z_adjust` is that base relative to the instance's canvas top
        // (extra-data tiles start above the diamond by `draw_offset.y`).
        let iso_row: f32 = cell.screen_y + f32::from(cell.z as i8) * HEIGHT_STEP;
        let screen_y = iso_row - level as f32 * HEIGHT_STEP;
        let depth: f32 = native_z::depth_for_row(iso_row, grid.origin_y, grid.world_height);
        let z_adjust = p.draw_offset[1]
            - (native_z::TILE_HEIGHT_ROWS as f32)
            - ((native_z::TILE_HEIGHT_ROWS * level) / 2) as f32;

        let (tint, palette_light) = if let Some(lights) = lighting_grid {
            if smooth_lighting {
                let lift_px = level * (native_z::TILE_HEIGHT_ROWS / 2);
                let mode = if has_z_data.is_some_and(|f| f(tile_key.0, tile_key.1, tile_key.2)) {
                    crate::render::palette_light::SMOOTH_MODE_TERRAIN_Z
                } else {
                    crate::render::palette_light::SMOOTH_MODE_LIFT
                };
                PaletteLight::cell_smooth_with_tint(
                    lights,
                    (cell.rx, cell.ry),
                    crate::map::lighting::CellLight::base_top_no_lights,
                    lift_px,
                    mode,
                )
            } else {
                PaletteLight::cell_with_tint(lights, (cell.rx, cell.ry), |light| {
                    light.common_scalar
                })
            }
        } else {
            (cell.tint, PaletteLight::default())
        };
        // Ground has its own depth plane. Its spare depth-shape slots hold
        // both snow origins. Pick their variants independently by map cell.
        let mut snow_uv = [0.0; 2];
        let mut icy_uv = 0;
        if draw_state.remap_row != 0 {
            // Bit nine follows the 3x3 coastline mask in frozen_lake.
            if ice.is_some_and(|(terrain, _)| terrain.is_picture()) {
                draw_state.sinking_row += 512.0;
            }
            let seed = u32::from(cell.rx).wrapping_mul(1_597_334_677)
                ^ u32::from(cell.ry).wrapping_mul(3_812_015_801);
            let seed = seed ^ (seed >> 16);
            snow_uv = if snow_count == 0 {
                [-1.0; 2]
            } else {
                snow_uvs[seed as usize % snow_count]
            };
            if icy_count != 0 {
                icy_uv = icy_uvs[seed.rotate_right(11) as usize % icy_count];
            }
        }
        let inst = SpriteInstance {
            position: [
                cell.screen_x + p.draw_offset[0],
                screen_y + p.draw_offset[1],
            ],
            size: p.pixel_size,
            uv_origin: p.uv_origin,
            uv_size: p.uv_size,
            depth,
            tint,
            palette_light,
            alpha: 1.0,
            draw_state,
            z_adjust,
            z_gradient: icy_uv,
            zshape_origin: snow_uv,
            ..Default::default()
        };
        instances.normal.push(inst);
        instances.walk.push(walk_key(cell.rx, cell.ry));
    }
    instances
}

#[cfg(all(test, tests_render_s_z))]
#[path = "bridge_pavement_caller_tests.rs"]
mod pavement_caller_tests;

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    fn cell(rx: u16, ry: u16, z: u8) -> TerrainCell {
        let (screen_x, screen_y) = crate::map::terrain::iso_to_screen(rx, ry, z);
        TerrainCell {
            screen_x,
            screen_y,
            tile_id: rx,
            sub_tile: 0,
            z,
            rx,
            ry,
            variant: 0,
            tint: [1.0; 3],
            radar_left: [0; 3],
            radar_right: [0; 3],
        }
    }

    fn grid(mut cells: Vec<TerrainCell>) -> TerrainDrawGrid {
        cells.sort_by(|a, b| a.screen_y.total_cmp(&b.screen_y));
        TerrainDrawGrid::new(TerrainGrid {
            cells,
            world_width: 600.0,
            world_height: 600.0,
            origin_x: -300.0,
            origin_y: 0.0,
            bridge_middle_tiles: None,
            deformation_tiles: Vec::new(),
            ice_tiles: Vec::new(),
        })
    }

    #[test]
    fn a_handed_back_buffer_holds_only_this_draws_tiles() {
        let grid = grid(vec![cell(1, 1, 0)]);
        let draw = |buffer, x| {
            build_visible_instances(&grid, None, x, 0.0, 800.0, 600.0, None, None, buffer)
        };
        let fresh = draw(TerrainInstances::default(), 0.0);
        let pointers = (fresh.normal.as_ptr(), fresh.walk.as_ptr());
        let empty = draw(fresh, 1000.0);
        assert!(empty.normal.is_empty() && empty.walk.is_empty());
        let again = draw(empty, 0.0);
        assert_eq!(again.walk, [walk_key(1, 1)]);
        assert_eq!(again.normal.len(), 1);
        assert_eq!(pointers, (again.normal.as_ptr(), again.walk.as_ptr()));
        let fresh = draw(TerrainInstances::default(), 0.0);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&again.normal),
            bytemuck::cast_slice::<_, u8>(&fresh.normal)
        );
    }

    #[test]
    fn reused_tiles_read_the_current_light_and_distinguish_a_missing_grid_from_a_missing_cell() {
        let mut tile = cell(1, 1, 0);
        tile.tint = [0.25; 3];
        let terrain = grid(vec![tile]);
        let draw = |lights: Option<&CellLightGrid>, buffer| {
            build_visible_instances(&terrain, lights, 0., 0., 600., 600., None, None, buffer)
        };
        let tiles = draw(None, Default::default());
        assert_eq!(tiles.normal[0].tint, [0.25; 3]);
        assert_eq!(tiles.normal[0].palette_light, PaletteLight::default());

        let mut lights = CellLightGrid::new();
        let tiles = draw(Some(&lights), tiles);
        assert_eq!(tiles.normal[0].tint, [1.; 3]);
        assert_eq!(
            tiles.normal[0].palette_light,
            PaletteLight::new([1000; 3], 53, 1000, false)
        );

        lights.insert_profiled_light((1, 1), [0.5, 0.25, 0.75], 0.5);
        let tiles = draw(Some(&lights), tiles);
        assert_eq!(tiles.normal[0].tint, [0.25, 0.125, 0.375]);
        assert_eq!(
            tiles.normal[0].palette_light,
            PaletteLight::new([500, 250, 750], 27, 500, false)
        );
        lights.retint_normal_rgb([1000; 3]);
        let tiles = draw(Some(&lights), tiles);
        assert_eq!(tiles.normal[0].tint, [0.5; 3]);
        assert_eq!(
            tiles.normal[0].palette_light,
            PaletteLight::new([1000; 3], 27, 500, false)
        );
    }

    #[test]
    fn tiles_draw_in_the_tile_walk_order() {
        let grid = grid(vec![cell(1, 0, 0), cell(5, 4, 6), cell(3, 2, 0)]);
        let tiles = build_visible_instances(
            &grid,
            None,
            -300.0,
            0.0,
            800.0,
            600.0,
            None,
            None,
            Default::default(),
        );
        assert_eq!(tiles.walk, [walk_key(1, 0), walk_key(3, 2), walk_key(5, 4)]);
        let rows: Vec<f32> = tiles.normal.iter().map(|tile| tile.position[1]).collect();
        assert_eq!(rows, [30.0, 90.0, 60.0]);
        assert_eq!(
            grid.grid().cells[1].rx,
            5,
            "radar keeps screen-height order"
        );
    }

    #[test]
    fn indexed_cull_matches_a_full_walk_on_sparse_uneven_ground() {
        let mut cells = Vec::new();
        for y in 0..31 {
            for x in 0..45 {
                if (x + 3 * y) % 7 != 0 {
                    cells.push(cell(x, y, ((x * 5 + y) % 13) as u8));
                }
            }
        }
        cells.push(cell(46, 20, (-4_i8) as u8));
        let terrain = grid(cells);
        for [left, top, right, bottom] in [
            [-90., 30., 90., 120.],
            [-90.25, 30.25, 89.5, 119.5],
            [-400., -150., -30., 0.],
            [750., 1065., 1000., 1200.],
            [-2000., -2000., 2000., 2000.],
            [5000., 5000., 5100., 5100.],
        ] {
            let coords = |c: &TerrainCell| (c.rx, c.ry);
            let mut expected: Vec<_> = terrain
                .grid()
                .cells
                .iter()
                .filter(|c| {
                    c.screen_x + TILE_WIDTH >= left
                        && c.screen_x <= right
                        && c.screen_y + TILE_HEIGHT >= top
                        && c.screen_y <= bottom
                })
                .map(coords)
                .collect();
            expected.sort_unstable_by_key(|&(x, y)| (x + y, x));
            let actual: Vec<_> = terrain
                .visible_cells(left, top, right, bottom)
                .map(coords)
                .collect();
            assert_eq!(actual, expected);
        }
        assert_eq!(
            grid(Vec::new()).visible_cells(0., 0., 100., 100.).count(),
            0
        );
    }

    #[test]
    fn a_frozen_map_reserves_only_plain_sea_and_keeps_each_template_together() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let mut tiles = IceTiles {
            ice: [4096, 4160, 4224],
            water: 314,
            shore: 4288,
        };
        let mut live = test_grid(8, 8, test_flat_cell);
        live.test_install_ice_catalog(tiles);
        assert!(!live.ice_atlas_tiles().contains(&314));
        live.test_install_bundled_ice_catalog(tiles);
        let atlas = live.ice_atlas_tiles();
        let mut seen = std::collections::BTreeSet::new();
        for y in (0..32).step_by(2) {
            for x in (0..32).step_by(2) {
                let (id, sub) = sea_tile(tiles, x, y).unwrap();
                assert!(atlas.contains(&id));
                assert_eq!(sub, 0);
                assert_eq!(sea_tile(tiles, x + 1, y), Some((id, 1)));
                assert_eq!(sea_tile(tiles, x, y + 1), Some((id, 2)));
                assert_eq!(sea_tile(tiles, x + 1, y + 1), Some((id, 3)));
                seen.insert(id);
            }
        }
        assert_eq!(seen, (314..320).collect());
        assert!(!atlas.contains(&320) && !atlas.contains(&321));
        tiles.water = -1;
        assert_eq!(sea_tile(tiles, 4, 4), None);
    }

    #[test]
    fn a_hole_a_channel_and_open_sea_share_one_water_sample() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let tiles = IceTiles {
            ice: [4096, 4160, 4224],
            water: 314,
            shore: 4288,
        };
        let grid = grid(vec![cell(4, 4, 0)]);
        let lookup = |id: u16, sub: u8, _| {
            Some(TilePlacement {
                uv_origin: [f32::from(id) / 8192.0, f32::from(sub) / 8.0],
                uv_size: [0.01; 2],
                pixel_size: [TILE_WIDTH, TILE_HEIGHT],
                draw_offset: [0.0; 2],
            })
        };
        let draw = |centre, through| {
            let mut live = test_grid(9, 9, |x, y| {
                let mut c = test_flat_cell(x, y);
                c.final_tile_index = match (x, y) {
                    (4, 4) => centre,
                    (_, 4) if through => tiles.ice[0] + 18,
                    _ => tiles.ice[0],
                };
                c
            });
            live.test_install_bundled_ice_catalog(tiles);
            build_visible_instances(
                &grid,
                None,
                -300.,
                0.,
                600.,
                600.,
                Some(&lookup),
                Some(&live),
                Default::default(),
            )
            .normal[0]
        };
        let (id, sub) = sea_tile(tiles, 4, 4).unwrap();
        let sea = lookup(id, sub, 0).unwrap();
        let rim = lookup(4114, 0, 0).unwrap();
        let hole = draw(4114, false);
        let lane = draw(4114, true);
        for tile in [hole, lane] {
            assert_eq!(tile.uv_origin, rim.uv_origin);
            assert_eq!(tile.draw_state.fx_flags, packed_terrain_uv(sea));
        }
        assert_ne!(hole.draw_state.remap_row & (1 << 31), 0);
        assert_eq!(lane.draw_state.remap_row & (1 << 31), 0);
        let open = draw(4159, true);
        assert_eq!(open.uv_origin, sea.uv_origin);
        assert_eq!(open.draw_state.fx_flags, 0);
        assert_eq!(draw(4096, false).draw_state.fx_flags, 0);
    }

    #[test]
    fn only_the_permanent_coast_grows_floes_and_picture_banks_reach_farther() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let tiles = IceTiles {
            ice: [4096, 4160, 4224],
            water: 100,
            shore: 200,
        };
        let mut terrain = test_grid(9, 9, |x, y| {
            let mut c = test_flat_cell(x, y);
            if x > 1 {
                c.source_tile_index = tiles.ice[0];
                c.final_tile_index = tiles.ice[0];
            }
            if (x, y) == (4, 3) {
                // The original coast and a fresh break have the same art.
                c.source_tile_index = tiles.ice[0] + 18;
                c.final_tile_index = c.source_tile_index;
            } else if (x, y) == (5, 4) {
                c.final_tile_index = tiles.ice[0] + 18;
            } else if (x, y) == (3, 4) || (x, y) == (4, 5) {
                // Ordinary water can also be flagged to refreeze on custom maps.
                c.source_tile_index = tiles.water;
                c.legacy_ice_byte = u8::from(y == 5);
                c.final_tile_index = tiles.ice[0] + 18;
            }
            c
        });
        terrain.test_install_bundled_ice_catalog(tiles);
        let draw =
            |grid: &ResolvedTerrainGrid| ice_surface(grid, tiles, &cell(4, 4, 0), None, [0; 3]);
        let play = draw(&terrain);
        assert_eq!((play.remap_row >> 9) & 511, 0b010_101_010);
        assert_eq!(play.sinking_row, 10.0); // Only north and west are permanent.
        assert_eq!(play.fx_params, [0.0; 4]);

        terrain.freeze_map_picture();
        let picture = draw(&terrain);
        assert_eq!(picture.sinking_row, play.sinking_row);
        assert!(picture.fx_params[0] > 0.0);
        assert!(picture.fx_params[0] > picture.fx_params[1]);
    }

    #[test]
    fn only_snow_and_shore_receive_dry_side_ice_blending() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        use crate::rules::terrain_rules::LandType;
        let tiles = IceTiles {
            ice: [4096, 4160, 4224],
            water: 100,
            shore: 200,
        };
        for (land, blend) in [
            (LandType::Clear, true),
            (LandType::Beach, true),
            (LandType::Road, false),
            (LandType::Railroad, false),
            (LandType::Rock, false),
        ] {
            let live = test_grid(9, 9, |x, y| {
                let mut c = test_flat_cell(x, y);
                if x == 4 {
                    c.base_land_type = land.as_index();
                    c.land_type = c.base_land_type;
                } else {
                    c.final_tile_index = tiles.ice[0];
                }
                c
            });
            let draws = |x| ice_surface(&live, tiles, &cell(x, 4, 0), None, [0; 3]).remap_row != 0;
            assert_eq!(draws(4), blend, "{land:?}");
            assert!(draws(3) && draws(5));
        }
    }

    #[test]
    fn thin_ice_and_cracks_remain_distinguishable_on_both_sides_of_a_join() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        use crate::rules::ice_rules::IceRules;
        let tiles = IceTiles {
            ice: [4096, 4160, 4224],
            water: 100,
            shore: 200,
        };
        let live = test_grid(9, 9, |x, y| {
            let mut c = test_flat_cell(x, y);
            c.final_tile_index = match (x, y) {
                (4, 4) => tiles.thin_ice_tile(),
                (5, 4) => tiles.ice[0] + 16,
                _ => tiles.ice[0],
            };
            c
        });
        let ice = IceRules {
            variable_strength: true,
            thin_ice_frames: 625,
            ..IceRules::default()
        };
        for (x, thin, crack) in [(4, 16, 32), (5, 8, 16)] {
            let c = cell(x, 4, 0);
            let packed = ice_surface(&live, tiles, &c, ice.strength_pattern(1), [0; 3]).remap_row;
            assert_eq!(packed & 511, 511 ^ thin);
            assert_eq!((packed >> 18) & 511, thin | crack);
            let ordinary = ice_surface(&live, tiles, &c, None, [0; 3]).remap_row;
            assert_eq!(ordinary & 511, 511);
            assert_eq!((ordinary >> 18) & 511, crack);
        }
    }

    #[test]
    fn diagonal_ice_tips_get_a_water_underlay_only_with_an_opposite_bank() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let tiles = IceTiles {
            ice: [4096, 4160, 4224],
            water: 100,
            shore: 200,
        };
        for coast in [false, true] {
            let live = test_grid(9, 9, |x, y| {
                let mut c = test_flat_cell(x, y);
                c.final_tile_index = match (x, y) {
                    (2, 2) if coast => tiles.water,
                    (2, 4) | (3, 3) | (4, 2) | (3, 4) | (4, 3) => tiles.ice[0] + 18,
                    _ => tiles.ice[0],
                };
                c
            });
            let draw = ice_surface(&live, tiles, &cell(4, 4, 0), None, [13, 14, 15]);
            assert_eq!(draw.fx_flags, if coast { 0 } else { 13 });
        }
    }

    #[test]
    fn missing_sprites_and_live_replacements_keep_smudge_cuts_aligned() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let grid = grid(vec![cell(3, 1, 2), cell(1, 3, 1), cell(2, 2, 3)]);
        let live = test_grid(5, 5, |x, y| {
            let mut tile = test_flat_cell(x, y);
            tile.final_tile_index = if x == 3 { 7 } else { 9 };
            tile.level = 4;
            tile
        });
        let lookup = |id, _, _| match id {
            1 | 7 => Some(TilePlacement {
                uv_origin: [f32::from(id), 0.0],
                uv_size: [1.0; 2],
                pixel_size: [TILE_WIDTH, TILE_HEIGHT],
                draw_offset: [0.0; 2],
            }),
            _ => None,
        };
        let draw = |live, buffer| {
            build_visible_instances(
                &grid,
                None,
                -300.,
                0.,
                600.,
                600.,
                Some(&lookup),
                live,
                buffer,
            )
        };
        let before = draw(None, Default::default());
        assert_eq!(before.walk, [walk_key(1, 3)]);
        let tiles = draw(Some(&live), before);
        assert_eq!(tiles.walk, [walk_key(1, 3), walk_key(3, 1)]);
        assert_eq!(tiles.normal.len(), 2);
        // Missing live art falls back to the original tile and elevation.
        assert_eq!(tiles.normal[0].position, [-90., 60.]);
        assert_eq!(tiles.normal[1].position, [30., 15.]);
        assert_eq!(tiles.normal[1].uv_origin[0], 7.);
        let smudges = crate::render::smudge::VisibleSmudges {
            walk: vec![walk_key(1, 3), walk_key(2, 2), walk_key(3, 1)],
            ..Default::default()
        };
        assert_eq!(smudges.cuts(&tiles.walk), [1, 1, 2]);
    }
}
