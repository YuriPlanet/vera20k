//! Cell geometry compiles in `vera20k-sim-world`; this module re-exports it at
//! its old path with the start bounds read from the live scenario session.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
pub use vera20k_sim_world::sim::cell_rect::*;

/// Construct [`NativeStartBounds`] from the live [`crate::sim::scenario_session::ScenarioSession`]
/// extents, falling back to `terrain` dimensions in mapless fixtures.
pub fn native_start_bounds_from_session(
    session: &crate::sim::scenario_session::ScenarioSession,
    terrain: &ResolvedTerrainGrid,
) -> NativeStartBounds {
    let (extent_x, extent_y) = if session.map_width() != 0 && session.map_height() != 0 {
        (session.map_width(), session.map_height())
    } else {
        (terrain.width(), terrain.height())
    };
    NativeStartBounds::from_extents(extent_x, extent_y)
}
