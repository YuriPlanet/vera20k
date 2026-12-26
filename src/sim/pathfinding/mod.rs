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
pub mod path_smooth;

// Terrain and movement costs
pub mod drive_distance;
pub mod passability;
pub mod terrain_speed;

// Zone connectivity (flood-fill zones, hierarchy, zone-aware search).
// These modules are pathfinding internals; consumers use `zone`.
mod zone_build;
mod zone_hierarchy;
mod zone_incremental;
mod zone_map;
mod zone_search;

/// The declared zone connectivity surface for the rest of the simulation.
pub mod zone;

// Re-export core types so external code uses crate::sim::pathfinding::PathGrid etc.
pub use self::core::*;
