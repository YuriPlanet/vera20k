//! Enter5683C0/Exit5687F0 relookup and Recalc(-1) for ordinary track Mark.
//! The resident catalog currently admits ordinary nonanimated/non-Tunnel
//! cells in bridge theaters. Unsupported constructors remain an explicit
//! runtime Recalc gap; the caller retains the preceding list/raw writes.

use super::navigation::NavigationCaches;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, TrackRecalcStamp};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;

/// Compute the global input-version stamp for [`recalculate_track_cell`].
#[inline]
pub(crate) fn track_recalc_stamp(
    playfield_bounds: Option<PlayfieldBounds>,
    terrain: &ResolvedTerrainGrid,
) -> TrackRecalcStamp {
    TrackRecalcStamp {
        playfield_bounds,
        terrain_writes: terrain.cells_writes(),
    }
}

/// Pure read-only check returning `true` when `recalculate_track_cell` at
/// `coord` is guaranteed to be a complete no-op (leaves terrain, overlay,
/// `shared_cell_dummy`, zone grid, and path grid unchanged).
///
/// This reads only live state (never the transient `TrackRecalcClean` memo),
/// so pure-vs-deferred phase routing is strictly history-independent across
/// continuous runs, clones, and save/load restores.
#[allow(clippy::too_many_arguments)]
pub(crate) fn track_cell_recalc_is_clean(
    playfield_bounds: Option<PlayfieldBounds>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    structure_navigation_cells: &crate::sim::world::StructureNavigationCells,
    terrain: &ResolvedTerrainGrid,
    overlays: &OverlayGrid,
    registry: &OverlayTypeRegistry,
    coord: (u16, u16),
) -> bool {
    if !terrain.has_bridge_recalc_catalog() {
        return true;
    }
    let Some(index) = terrain.native_fixed_cell_index(coord.0 as i16, coord.1 as i16) else {
        return true;
    };
    let cell = &terrain.cells()[index];
    let real_coord = (cell.rx, cell.ry);
    let Some(overlay) = overlays.finalized_map_cell(real_coord.0, real_coord.1) else {
        return true;
    };
    if !terrain.recalc_resident_bridge_cell_is_noop(index, overlay, registry, playfield_bounds) {
        return false;
    }
    nav_caches_current_for_cell(
        zone_grid,
        path_grid,
        structure_navigation_cells,
        terrain,
        overlays,
        cell,
        real_coord,
    )
}

#[inline]
fn nav_caches_current_for_cell(
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    structure_navigation_cells: &crate::sim::world::StructureNavigationCells,
    terrain: &ResolvedTerrainGrid,
    overlays: &OverlayGrid,
    cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
    real_coord: (u16, u16),
) -> bool {
    if zone_grid.is_some_and(|zones| {
        !zones.base_cell_attributes_current(terrain, real_coord.0, real_coord.1)
    }) {
        return false;
    }
    if let Some(path) = path_grid {
        if path.width() != terrain.width() || path.height() != terrain.height() {
            return false;
        }
        let structure_blocked = structure_navigation_cells.contains(real_coord);
        if !path.resolved_cell_is_current(cell, Some(overlays), structure_blocked) {
            return false;
        }
    }
    true
}

pub(crate) fn recalculate_track_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &crate::sim::world::StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    coord: (u16, u16),
    registry: Option<&OverlayTypeRegistry>,
) {
    let Some(registry) = registry else {
        return;
    };
    let Some(terrain) = resolved_terrain.as_ref() else {
        return;
    };
    let Some(index) = terrain.native_fixed_cell_index(coord.0 as i16, coord.1 as i16) else {
        return;
    };
    let Some(overlays) = overlay_grid.as_ref() else {
        return;
    };
    let cell = &terrain.cells()[index];
    let coord = (cell.rx, cell.ry);
    let Some(overlay) = overlays.finalized_map_cell(coord.0, coord.1) else {
        return;
    };
    let stamp_before = track_recalc_stamp(playfield_bounds, terrain);
    // Unobservable serial memo hit: only cells whose cardinal and cliff-back
    // neighbors are all real (never touching `shared_cell_dummy`) and whose
    // live zone/path caches are already current may skip the recalc.
    if terrain.has_bridge_recalc_catalog()
        && terrain.is_track_recalc_clean(stamp_before, index, overlay)
        && nav_caches_current_for_cell(
            zone_grid_slot.as_ref(),
            path_grid_slot.as_deref(),
            structure_navigation_cells,
            terrain,
            overlays,
            cell,
            coord,
        )
    {
        return;
    }
    // Building Mark publishes its movement blockers synchronously. A Foot's
    // Recalc keeps that presence at the real receiver, including foundation aliases.
    let structure_blocked = structure_navigation_cells.contains(coord);
    let neighbors_real = terrain.recalc_neighbors_are_real(index);
    let terrain = resolved_terrain.as_mut().unwrap();
    let outcome =
        match terrain.recalc_resident_bridge_cell(index, overlay, -1, registry, playfield_bounds) {
            Ok(outcome) => outcome,
            Err(error) => {
                log::warn!("ordinary movement Recalc at {coord:?} is not admitted: {error}");
                return;
            }
        };
    // A Recalc that leaves the cell's pair as it is takes neither the
    // overlay grid nor, for a current cell, the navigation caches for
    // writing (`util::forked`).
    if !overlay_grid
        .as_ref()
        .unwrap()
        .holds_finalized_map_cell(coord.0, coord.1, outcome.finalized)
    {
        overlay_grid.as_mut().unwrap().write_finalized_map_cell(
            coord.0,
            coord.1,
            outcome.finalized,
        );
    }
    if let Err(error) = (NavigationCaches {
        zones: &mut *zone_grid_slot,
        path: &mut *path_grid_slot,
        overlays: overlay_grid.as_ref(),
        playfield_bounds,
    })
    .publish_recalculated_cell_with_presence(terrain, coord, structure_blocked)
    {
        log::warn!("ordinary movement Recalc publication at {coord:?} failed: {error}");
        return;
    }
    // Only memoize interior cells that observed a fixed point (left terrain,
    // overlay, and shared_cell_dummy untouched).
    let stamp_after = track_recalc_stamp(playfield_bounds, terrain);
    if neighbors_real && stamp_after == stamp_before && outcome.finalized == overlay {
        terrain.mark_track_recalc_clean(stamp_after, index, overlay);
    }
}
