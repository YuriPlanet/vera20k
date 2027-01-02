//! Pathfinding system — A* search, zone connectivity, terrain speed, and path smoothing.
//!
//! Combines cell-level A* with zone-aware hierarchical search for fast unreachability
//! detection and hierarchy-marked pruning.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on map/ (terrain, resolved_terrain).
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

mod blockers;
pub use blockers::{BlockerNeighborCounts, BlockerSource, BlockerView};

// Core A* algorithm, PathGrid, PathCell
mod core;
// Search scratch shared by the cell A* and the zone precheck
mod search_table;

// Path post-processing
mod path_smooth;
pub use path_smooth::{
    NodeHeight, PathFinishingContext, finish_path, optimize_straight_segments, smooth_corners,
};

// Terrain and movement costs
mod drive_distance;
mod passability;
mod terrain_speed;
pub use drive_distance::{drive_distances, map_drive_distances};
pub use passability::{LandType, combine_team_movement_zones, is_passable_for_zone};
pub use terrain_speed::{
    TerrainSpeedConfig, fresh_track_speed_fraction, is_at_or_below_condition_yellow,
};

// Zone connectivity (flood-fill zones, hierarchy, zone-aware search).
// These modules are pathfinding internals; consumers use `zone`.
mod zone_build;
mod zone_hierarchy;
mod zone_incremental;
mod zone_map;
mod zone_search;

/// The declared zone connectivity surface for the rest of the simulation.
pub mod zone;

/// Test-only view of pathfinding internals for integration fixtures.
///
/// External tests must not widen the production `zone` surface; they import
/// internal helpers from here instead.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_support {
    pub use super::zone::*;
    pub use super::zone_build::*;
    pub use super::zone_build::hierarchy::*;
    pub use super::zone_hierarchy::*;
    pub use super::zone_incremental::*;
    pub use super::zone_map::*;
    pub use super::zone_search::*;
    pub use super::zone_search::native_path_entry::*;
}

// Re-export core types so external code uses crate::sim::pathfinding::PathGrid etc.
pub use self::core::*;
