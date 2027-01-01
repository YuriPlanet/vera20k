//! State that `movement` owns.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;

/// Read-only grid/terrain environment for pathfinding and movement decisions.
#[derive(Clone, Copy)]
pub struct PathfindingContext<'a> {
    pub path_grid: Option<&'a PathGrid>,
    pub zone_grid: Option<&'a ZoneGrid>,
    pub resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub playfield_bounds: Option<PlayfieldBounds>,
    pub blocker_neighbor_counts: Option<crate::sim::pathfinding::BlockerView<'a>>,
}
