//! Static decal rendering for the SmudgeGrid.
//!
//! Reads the per-cell SmudgeGrid + SmudgeTypeRegistry and produces SpriteInstance
//! buffers for the active smudges. Each draws inside the terrain pass right
//! after its cell's tile, so the tiles walked after it can cover it, and
//! under everything drawn after the tiles.
//!
//! Smudges are static — no animation, no remap, no facing. Multi-cell
//! SmudgeType SHPs have a single composite frame. Native asks every occupied
//! footprint cell to draw frame 0. When the NW origin cell is still occupied
//! and every surviving footprint cell shares the same ground elevation and
//! cell lighting, repeated opaque draws are pixel-idempotent and collapse onto
//! one draw after the walk-last surviving cell. Partially origin-cleared,
//! non-uniform, wrapped, and nonpositive footprints emit per surviving cell.
//!
//! ## Dependency rules
//! - Part of render/ — depends on map/, rules/, sim/.
//! - Reads sim smudge state through immutable references; never mutates sim state.

use crate::map::lighting::CellLightGrid;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::terrain::{TILE_WIDTH, TilePlacement, iso_to_screen};
use crate::render::batch::SpriteInstance;
use crate::render::cell_window::{AnchorBounds, ArtExtent, CellWindow};
use crate::render::palette_light::PaletteLight;
use crate::render::terrain_instances::walk_key;
use crate::rules::smudge_type::{SmudgeTypeDef, SmudgeTypeRegistry};
use crate::sim::smudge_grid::{SmudgeCell, SmudgeGrid};

/// Type alias for clarity at call sites.
///
/// Smudges share `SpriteInstance` with every other static decal in the engine —
/// carrying the footprint position, atlas rectangle and current Cell material.
pub type SmudgeInstance = SpriteInstance;

/// In-range sprite ABI depth; the ordinary smudge passthrough pipeline reads
/// and writes no Z (native flags E00). Submission after terrain and before
/// entities establishes the layer, independently of this value.
const SMUDGE_DEPTH: f32 = 0.5;

fn can_collapse_footprint(definition: &SmudgeTypeDef) -> bool {
    definition.width > 0
        && definition.height > 0
        && i64::from(definition.width) * i64::from(definition.height) <= 256
}

/// SmudgeType.Draw_It6B5621..5661: data0 bypasses IDIV, while every other
/// byte recenters using the current signed Width. Height never enters the
/// native draw. Keep the original source cell's level and material separate.
fn decoded_pixel_offset(definition: &SmudgeTypeDef, data: u8) -> Option<[i32; 2]> {
    let (x, y) = if data == 0 {
        (0, 0)
    } else {
        definition.encoded_cell_offset(data)?
    };
    Some([30 * (y - x), -15 * (y + x)])
}

fn recentered_art_extent(registry: &SmudgeTypeRegistry, art: ArtExtent) -> ArtExtent {
    let mut offsets = ArtExtent::default();
    for (_, definition) in registry.iter_with_id() {
        let max_data = if can_collapse_footprint(definition) {
            let cells = (definition.width * definition.height) as usize;
            if cells <= 1 {
                continue;
            }
            (cells - 1) as u8
        } else {
            u8::MAX
        };
        // Non-collapsed multi-cell footprints (partial origin clears or cells
        // differing in elevation/lighting) and wrapped footprints emit from
        // their surviving non-origin cells, so the cell window must cover their
        // recentered pixel offsets too.
        for data in 1..=max_data {
            let Some([x, y]) = decoded_pixel_offset(definition, data) else {
                continue;
            };
            offsets.left = offsets.left.min(x as f32);
            offsets.right = offsets.right.max(x as f32);
            offsets.top = offsets.top.min(y as f32);
            offsets.bottom = offsets.bottom.max(y as f32);
        }
    }
    ArtExtent {
        left: art.left + offsets.left,
        top: art.top + offsets.top,
        right: art.right + offsets.right,
        bottom: art.bottom + offsets.bottom,
    }
}

/// Build a `SpriteInstance` buffer for visible smudges.
///
/// Cell4804B4→Smudge6B55F0 passes the Cell center X, unchanged tile Y, and
/// signed common intensity (+10C) with its CellConvert (+34). Original
/// full-view/type/SHP execution: `tools/spatial_oracle/smudge_render`.
///
/// `atlas_lookup` resolves a (smudge_type_id, SHP frame) to a TilePlacement
/// (atlas UVs + pixel size + draw offset). The closure is borrowed because the
/// smudge atlas lives on the renderer side and uses interior types we don't
/// want to expose here. `art` bounds every placement it returns; only the
/// cells whose recentered art can then reach the view are visited. They come
/// out in the tile walk's order (no Z orders smudges), each to be drawn after
/// the tiles [`VisibleSmudges::cuts`] counts. The SHP frame is always zero;
/// the stored cell-data byte controls only position.
#[allow(clippy::too_many_arguments)]
pub fn build_visible_instances(
    grid: &SmudgeGrid,
    registry: &SmudgeTypeRegistry,
    resolved_terrain: &ResolvedTerrainGrid,
    cell_lights: &CellLightGrid,
    atlas_lookup: &dyn Fn(u16, u8) -> Option<TilePlacement>,
    art: ArtExtent,
    camera_x: f32,
    camera_y: f32,
    screen_w: f32,
    screen_h: f32,
) -> VisibleSmudges {
    build_visible_instances_with_smooth(
        grid,
        registry,
        resolved_terrain,
        cell_lights,
        atlas_lookup,
        art,
        camera_x,
        camera_y,
        screen_w,
        screen_h,
        false,
    )
}

/// [`build_visible_instances`] with optional smooth sub-cell lepton lightmap
/// tagging.
#[allow(clippy::too_many_arguments)]
pub fn build_visible_instances_with_smooth(
    grid: &SmudgeGrid,
    registry: &SmudgeTypeRegistry,
    resolved_terrain: &ResolvedTerrainGrid,
    cell_lights: &CellLightGrid,
    atlas_lookup: &dyn Fn(u16, u8) -> Option<TilePlacement>,
    art: ArtExtent,
    camera_x: f32,
    camera_y: f32,
    screen_w: f32,
    screen_h: f32,
    smooth_lighting: bool,
) -> VisibleSmudges {
    let build = |window: CellWindow| {
        visible_instances_in(
            window,
            grid,
            registry,
            resolved_terrain,
            cell_lights,
            atlas_lookup,
            [camera_x, camera_y, screen_w, screen_h],
            smooth_lighting,
        )
    };
    // The cull below admits art drawn half a tile right of the source anchor,
    // including every byte-decoded shift that can bring it into the view.
    let art = recentered_art_extent(registry, art);
    let window = CellWindow::covering(
        AnchorBounds {
            left: camera_x - TILE_WIDTH / 2.0 - art.right,
            top: camera_y - art.bottom,
            right: camera_x + screen_w - TILE_WIDTH / 2.0 - art.left,
            bottom: camera_y + screen_h - art.top,
        },
        resolved_terrain.level_span(),
    );
    let smudges = build(window);
    if cfg!(debug_assertions) && window != CellWindow::Whole {
        let whole = build(CellWindow::Whole);
        assert!(
            bytemuck::cast_slice::<_, u8>(&smudges.instances)
                == bytemuck::cast_slice::<_, u8>(&whole.instances)
                && smudges.walk == whole.walk,
            "the smudge window changed the smudge instances"
        );
    }
    smudges
}

/// The visible smudges in the tile walk's order, each with the
/// [`walk_key`] of the cell whose tile it draws after.
#[derive(Default)]
pub struct VisibleSmudges {
    pub instances: Vec<SmudgeInstance>,
    /// Ascending.
    pub walk: Vec<u32>,
    /// Smudge type id for each emitted instance (parallel to `instances`).
    pub type_ids: Vec<u16>,
}

impl VisibleSmudges {
    /// For each smudge, how many of the walk-ordered tiles `tile_walk`
    /// draw before it: those of its cell and the cells walked earlier.
    pub fn cuts(&self, tile_walk: &[u32]) -> Vec<u32> {
        self.walk
            .iter()
            .map(|&key| tile_walk.partition_point(|&tile| tile <= key) as u32)
            .collect()
    }
}

/// The cell after whose tile a smudge drawn from `(rx, ry)` with data
/// `data` stays on screen. Each footprint cell holding it redraws the whole
/// art at the source anchor right after its own tile (`0x004804F5`), so on
/// the collapsed route the walk-last of them decides what later tiles cover.
fn last_redraw_key(
    grid: &SmudgeGrid,
    definition: &SmudgeTypeDef,
    type_id: u16,
    (rx, ry): (u16, u16),
    collapsed: bool,
) -> u32 {
    if !collapsed {
        return walk_key(rx, ry);
    }
    let mut last = walk_key(rx, ry);
    for y in 0..definition.height {
        for x in 0..definition.width {
            let (Ok(dx), Ok(dy), Ok(data)) = (
                u16::try_from(x),
                u16::try_from(y),
                u8::try_from(y * definition.width + x),
            ) else {
                continue;
            };
            let (Some(cx), Some(cy)) = (rx.checked_add(dx), ry.checked_add(dy)) else {
                continue;
            };
            let cell = grid.cell(cx, cy);
            if cell.type_id == Some(type_id) && cell.frame_offset == data {
                last = last.max(walk_key(cx, cy));
            }
        }
    }
    last
}

/// Whether a multi-cell footprint anchored at `(origin_x, origin_y)` still has
/// its NW origin cell occupied and every surviving footprint cell shares the
/// exact same ground elevation and cell lighting, making a single collapsed
/// redraw after the walk-last cell pixel-identical to per-cell draws.
fn smudge_palette_light(
    cell_lights: &CellLightGrid,
    cell: (u16, u16),
    level: u8,
    smooth_lighting: bool,
) -> PaletteLight {
    if smooth_lighting {
        PaletteLight::cell_smooth(
            cell_lights,
            cell,
            i32::from(level as i8) * 15,
            crate::render::palette_light::SMOOTH_MODE_LIFT,
        )
    } else {
        PaletteLight::cell(cell_lights, cell, false)
    }
}

fn footprint_collapses_uniformly(
    grid: &SmudgeGrid,
    definition: &SmudgeTypeDef,
    type_id: u16,
    (origin_x, origin_y): (u16, u16),
    resolved_terrain: &ResolvedTerrainGrid,
    cell_lights: &CellLightGrid,
    smooth_lighting: bool,
) -> bool {
    if !can_collapse_footprint(definition) {
        return false;
    }
    let origin_cell = grid.cell(origin_x, origin_y);
    if origin_cell.type_id != Some(type_id) || origin_cell.frame_offset != 0 {
        return false;
    }
    if definition.width == 1 && definition.height == 1 {
        return true;
    }
    let Some(origin_terrain) = resolved_terrain.cell(origin_x, origin_y) else {
        return false;
    };
    let origin_light = smudge_palette_light(
        cell_lights,
        (origin_x, origin_y),
        origin_terrain.level,
        smooth_lighting,
    );
    for y in 0..definition.height {
        for x in 0..definition.width {
            let (Ok(dx), Ok(dy), Ok(data)) = (
                u16::try_from(x),
                u16::try_from(y),
                u8::try_from(y * definition.width + x),
            ) else {
                return false;
            };
            let (Some(cx), Some(cy)) = (origin_x.checked_add(dx), origin_y.checked_add(dy)) else {
                continue;
            };
            let cell = grid.cell(cx, cy);
            if cell.type_id != Some(type_id) || cell.frame_offset != data {
                continue;
            }
            let Some(terrain_cell) = resolved_terrain.cell(cx, cy) else {
                return false;
            };
            if terrain_cell.level != origin_terrain.level
                || smudge_palette_light(cell_lights, (cx, cy), terrain_cell.level, smooth_lighting)
                    != origin_light
            {
                return false;
            }
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn visible_instances_in(
    window: CellWindow,
    grid: &SmudgeGrid,
    registry: &SmudgeTypeRegistry,
    resolved_terrain: &ResolvedTerrainGrid,
    cell_lights: &CellLightGrid,
    atlas_lookup: &dyn Fn(u16, u8) -> Option<TilePlacement>,
    [camera_x, camera_y, screen_w, screen_h]: [f32; 4],
    smooth_lighting: bool,
) -> VisibleSmudges {
    let mut instances: Vec<(u32, u16, SmudgeInstance)> = Vec::with_capacity(64);
    let view_right: f32 = camera_x + screen_w;
    let view_bottom: f32 = camera_y + screen_h;
    // The whole window is exactly `iter_occupied`.
    let whole = (window == CellWindow::Whole).then(|| grid.iter_occupied());
    let banded = (window != CellWindow::Whole).then(|| {
        window
            .cells(grid.width(), grid.height())
            .map(|(rx, ry)| (rx, ry, grid.cell(rx, ry)))
            .filter(|(_, _, cell): &(u16, u16, &SmudgeCell)| cell.type_id.is_some())
    });
    let occupied = whole
        .into_iter()
        .flatten()
        .chain(banded.into_iter().flatten());

    for (rx, ry, cell) in occupied {
        let Some(type_id) = cell.type_id else {
            continue;
        };
        // Confirm the type still exists in the registry — defensive against
        // map/rules mismatches; an unknown id is silently skipped.
        let Some(definition) = registry.get(type_id) else {
            continue;
        };
        // Collapse a multi-cell footprint onto its NW origin only when the NW
        // cell is present and every surviving footprint cell shares the same
        // elevation and cell lighting. Otherwise emit per occupied cell so
        // partial origin clears stay visible and lighting/elevation differences
        // follow the tile-walk order.
        let collapsed = if !can_collapse_footprint(definition) {
            false
        } else if cell.frame_offset == 0 {
            footprint_collapses_uniformly(
                grid,
                definition,
                type_id,
                (rx, ry),
                resolved_terrain,
                cell_lights,
                smooth_lighting,
            )
        } else if i32::from(cell.frame_offset) < definition.width * definition.height {
            let origin = definition
                .encoded_cell_offset(cell.frame_offset)
                .and_then(|(dx, dy)| {
                    Some((
                        rx.checked_sub(u16::try_from(dx).ok()?)?,
                        ry.checked_sub(u16::try_from(dy).ok()?)?,
                    ))
                });
            if origin.is_some_and(|origin| {
                footprint_collapses_uniformly(
                    grid,
                    definition,
                    type_id,
                    origin,
                    resolved_terrain,
                    cell_lights,
                    smooth_lighting,
                )
            }) {
                continue;
            }
            false
        } else {
            false
        };
        let Some(terrain_cell) = resolved_terrain.cell(rx, ry) else {
            continue;
        };
        let (sx, sy): (f32, f32) = iso_to_screen(rx, ry, terrain_cell.level);
        let placement: TilePlacement = match atlas_lookup(type_id, 0) {
            Some(p) => p,
            None => continue,
        };
        // The native art-null test precedes IDIV. Refuse an invalid retained
        // nonzero-data/Width0 mark here, without clamping the type at load.
        let Some([offset_x, offset_y]) = decoded_pixel_offset(definition, cell.frame_offset) else {
            continue;
        };
        // iso_to_screen returns the NW corner of the cell's bounding box;
        // native caller adds half a tile only in X. Adding half-height in Y
        // here places the complete crater 15px too low. The atlas retains
        // the full-canvas centered anchor, as the native shape caller does.
        let draw_x = sx + TILE_WIDTH / 2.0 + offset_x as f32 + placement.draw_offset[0];
        let draw_y = sy + offset_y as f32 + placement.draw_offset[1];
        // Cull against the complete composite SHP bounds. Testing the origin
        // cell's diamond would hide a wide footprint while part of its art is
        // still inside the tactical viewport.
        if draw_x >= view_right || draw_x + placement.pixel_size[0] <= camera_x {
            continue;
        }
        if draw_y >= view_bottom || draw_y + placement.pixel_size[1] <= camera_y {
            continue;
        }
        let walk = last_redraw_key(grid, definition, type_id, (rx, ry), collapsed);
        instances.push((
            walk,
            type_id,
            SmudgeInstance {
                position: [draw_x, draw_y],
                size: placement.pixel_size,
                uv_origin: placement.uv_origin,
                uv_size: placement.uv_size,
                depth: SMUDGE_DEPTH,
                tint: [1.0, 1.0, 1.0],
                alpha: 1.0,
                palette_light: smudge_palette_light(
                    cell_lights,
                    (rx, ry),
                    terrain_cell.level,
                    smooth_lighting,
                ),
                ..Default::default()
            },
        ));
    }
    // Each cell holds one smudge, so the keys are unique.
    instances.sort_unstable_by_key(|&(key, _, _)| key);
    let mut walk = Vec::with_capacity(instances.len());
    let mut type_ids = Vec::with_capacity(instances.len());
    let mut out = Vec::with_capacity(instances.len());
    for (k, tid, inst) in instances {
        walk.push(k);
        type_ids.push(tid);
        out.push(inst);
    }
    VisibleSmudges {
        instances: out,
        walk,
        type_ids,
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    /// Overlapping smudges in adjacent rows draw in the tile walk's order
    /// (X+Y, then X, 0x006D7560), each after its own cell's tile, also when
    /// one reaches the view only through its art's width from columns left
    /// of it.
    #[test]
    fn edge_smudges_in_adjacent_rows_follow_the_tile_walk() {
        let registry =
            SmudgeTypeRegistry::from_rules_ini(&IniFile::from_str("[SmudgeTypes]\n0=CR1\n"));
        let terrain = crate::map::resolved_terrain::test_grid(
            30,
            30,
            crate::map::resolved_terrain::test_smudge_cell,
        );
        let mut grid = SmudgeGrid::new(30, 30);
        for (rx, ry) in [(4, 11), (8, 10)] {
            grid.test_force_set(
                rx,
                ry,
                SmudgeCell {
                    type_id: Some(0),
                    frame_offset: 0,
                },
            );
        }
        let placement = TilePlacement {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [300.0, 60.0],
            draw_offset: [-60.0, -45.0],
        };
        let art = ArtExtent {
            left: -60.0,
            top: -45.0,
            right: 240.0,
            bottom: 15.0,
        };
        let smudges = build_visible_instances(
            &grid,
            &registry,
            &terrain,
            &CellLightGrid::new(),
            &|_, _| Some(placement),
            art,
            0.0,
            0.0,
            600.0,
            400.0,
        );
        assert_eq!(
            smudges
                .instances
                .iter()
                .map(|instance| instance.position)
                .collect::<Vec<_>>(),
            [[-270.0, 195.0], [-120.0, 240.0]]
        );
        assert_eq!(smudges.walk, [walk_key(4, 11), walk_key(8, 10)]);
        // Tiles walked before (4,11), through (4,11), up to (8,10).
        let tiles = [
            walk_key(3, 11),
            walk_key(4, 11),
            walk_key(5, 11),
            walk_key(8, 10),
        ];
        assert_eq!(smudges.cuts(&tiles), [2, 4]);
    }

    /// Every footprint cell redraws the whole art right after its own tile,
    /// so the collapsed draw follows the walk-last cell still holding it.
    #[test]
    fn a_collapsed_footprint_draws_after_its_walk_last_cell() {
        let registry = SmudgeTypeRegistry::from_rules_ini(&IniFile::from_str(
            "[SmudgeTypes]\n0=CR1\n[CR1]\nWidth=2\nHeight=2\n",
        ));
        let terrain = crate::map::resolved_terrain::test_grid(
            30,
            30,
            crate::map::resolved_terrain::test_smudge_cell,
        );
        let mut grid = SmudgeGrid::new(30, 30);
        for (data, (rx, ry)) in [(10, 10), (11, 10), (10, 11), (11, 11)]
            .into_iter()
            .enumerate()
        {
            grid.test_force_set(
                rx,
                ry,
                SmudgeCell {
                    type_id: Some(0),
                    frame_offset: data as u8,
                },
            );
        }
        let placement = TilePlacement {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [120.0, 60.0],
            draw_offset: [-60.0, -30.0],
        };
        let art = ArtExtent {
            left: -60.0,
            top: -30.0,
            right: 60.0,
            bottom: 30.0,
        };
        let build = |grid: &SmudgeGrid| {
            build_visible_instances(
                grid,
                &registry,
                &terrain,
                &CellLightGrid::new(),
                &|_, _| Some(placement),
                art,
                -400.0,
                0.0,
                800.0,
                600.0,
            )
        };
        let smudges = build(&grid);
        assert_eq!(smudges.instances.len(), 1);
        assert_eq!(smudges.walk, [walk_key(11, 11)]);
        // A cleared last cell hands the redraw to the next walk-last one.
        grid.test_force_set(11, 11, SmudgeCell::default());
        assert_eq!(build(&grid).walk, [walk_key(11, 10)]);
    }

    #[test]
    fn partial_origin_clear_and_non_uniform_lighting_emit_per_surviving_cell() {
        let registry = SmudgeTypeRegistry::from_rules_ini(&IniFile::from_str(
            "[SmudgeTypes]\n0=CR1\n[CR1]\nWidth=2\nHeight=2\n",
        ));
        let terrain = crate::map::resolved_terrain::test_grid(
            30,
            30,
            crate::map::resolved_terrain::test_smudge_cell,
        );
        let mut grid = SmudgeGrid::new(30, 30);
        for (data, (rx, ry)) in [(10, 10), (11, 10), (10, 11), (11, 11)]
            .into_iter()
            .enumerate()
        {
            grid.test_force_set(
                rx,
                ry,
                SmudgeCell {
                    type_id: Some(0),
                    frame_offset: data as u8,
                },
            );
        }
        let placement = TilePlacement {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [120.0, 60.0],
            draw_offset: [-60.0, -30.0],
        };
        let art = ArtExtent {
            left: -60.0,
            top: -30.0,
            right: 60.0,
            bottom: 30.0,
        };
        // Non-uniform cell lighting across the footprint must not collapse onto
        // the NW cell; the walk-last SE cell must draw last with its own light.
        let mut lights = CellLightGrid::new();
        lights.insert_profiled_light((11, 11), [1.0, 1.0, 1.0], 2.0);
        let lit = build_visible_instances(
            &grid,
            &registry,
            &terrain,
            &lights,
            &|_, _| Some(placement),
            art,
            -400.0,
            0.0,
            800.0,
            600.0,
        );
        assert_eq!(lit.instances.len(), 4);
        assert_eq!(*lit.walk.last().unwrap(), walk_key(11, 11));
        assert_eq!(
            lit.instances.last().unwrap().palette_light,
            PaletteLight::cell(&lights, (11, 11), false)
        );
        assert_ne!(
            lit.instances.last().unwrap().palette_light,
            PaletteLight::cell(&lights, (10, 10), false)
        );

        // Clearing only the NW origin cell must leave surviving sibling cells visible.
        grid.test_force_set(10, 10, SmudgeCell::default());
        let partial = build_visible_instances(
            &grid,
            &registry,
            &terrain,
            &CellLightGrid::new(),
            &|_, _| Some(placement),
            art,
            -400.0,
            0.0,
            800.0,
            600.0,
        );
        assert_eq!(partial.instances.len(), 3);
        assert_eq!(*partial.walk.last().unwrap(), walk_key(11, 11));

        // Tight viewport around the recentered anchor verifies CellWindow::Bands
        // matches CellWindow::Whole even when surviving non-origin cells sit
        // outside the unexpanded origin window.
        let (ax, ay) = iso_to_screen(10, 10, 0);
        let tight = build_visible_instances(
            &grid,
            &registry,
            &terrain,
            &CellLightGrid::new(),
            &|_, _| Some(placement),
            art,
            ax - 10.0,
            ay - 10.0,
            40.0,
            40.0,
        );
        assert_eq!(tight.instances.len(), 3);

        // An out-of-footprint frame_offset byte (>= width * height) adjacent to
        // a uniform footprint must never be swallowed by that footprint's collapse.
        grid.test_force_set(
            10,
            10,
            SmudgeCell {
                type_id: Some(0),
                frame_offset: 0,
            },
        );
        grid.test_force_set(
            10,
            12,
            SmudgeCell {
                type_id: Some(0),
                frame_offset: 4,
            },
        );
        let with_extra = visible_instances_in(
            CellWindow::Whole,
            &grid,
            &registry,
            &terrain,
            &CellLightGrid::new(),
            &|_, _| Some(placement),
            [-400.0, 0.0, 800.0, 600.0],
            false,
        );
        assert_eq!(with_extra.instances.len(), 2);
        assert_eq!(with_extra.walk, [walk_key(10, 12), walk_key(11, 11)]);
    }
}
