//! Enter5683C0/Exit5687F0 relookup and Recalc(-1) for ordinary track Mark.
//! The resident catalog currently admits ordinary nonanimated/non-Tunnel
//! cells in bridge theaters. Unsupported constructors remain an explicit
//! runtime Recalc gap; the caller retains the preceding list/raw writes.

use super::{Simulation, navigation::NavigationCaches};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;

impl Simulation {
    pub(crate) fn recalculate_track_cell(
        &mut self,
        coord: (u16, u16),
        registry: Option<&OverlayTypeRegistry>,
    ) {
        recalculate_track_cell(
            self.playfield_bounds(),
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            coord,
            registry,
        )
    }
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
    let cell = &terrain.cells()[index];
    let coord = (cell.rx, cell.ry);
    let Some(overlay) = overlay_grid
        .as_ref()
        .and_then(|grid| grid.finalized_map_cell(coord.0, coord.1))
    else {
        return;
    };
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
    }
}
