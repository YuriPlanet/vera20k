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

/// Read-only check returning `true` when `recalculate_track_cell` at `coord` is
/// guaranteed to be a no-op (already reconciled as a fixed point for the live
/// terrain stamp and cell overlay, and live zone/path caches are already
/// current for that cell).
#[allow(clippy::too_many_arguments)]
pub(crate) fn track_cell_recalc_is_clean(
    playfield_bounds: Option<PlayfieldBounds>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    structure_navigation_cells: &crate::sim::world::StructureNavigationCells,
    terrain: &ResolvedTerrainGrid,
    overlays: &OverlayGrid,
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
    let stamp = track_recalc_stamp(playfield_bounds, terrain);
    if !terrain.is_track_recalc_clean(stamp, index, overlay) {
        return false;
    }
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
    if terrain.has_bridge_recalc_catalog()
        && track_cell_recalc_is_clean(
            playfield_bounds,
            zone_grid_slot.as_ref(),
            path_grid_slot.as_deref(),
            structure_navigation_cells,
            terrain,
            overlays,
            coord,
        )
    {
        return;
    }
    let cell = &terrain.cells()[index];
    let coord = (cell.rx, cell.ry);
    let Some(overlay) = overlays.finalized_map_cell(coord.0, coord.1) else {
        return;
    };
    let stamp_before = track_recalc_stamp(playfield_bounds, terrain);
    // Building Mark publishes its movement blockers synchronously. A Foot's
    // Recalc keeps that presence at the real receiver, including foundation aliases.
    let structure_blocked = structure_navigation_cells.contains(coord);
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
    // Only record the cell clean once `recalc_resident_bridge_cell` observed a
    // fixed point (left both `terrain` and `overlay` unchanged).
    let stamp_after = track_recalc_stamp(playfield_bounds, terrain);
    if stamp_after == stamp_before && outcome.finalized == overlay {
        terrain.mark_track_recalc_clean(stamp_after, index, overlay);
    }
}
