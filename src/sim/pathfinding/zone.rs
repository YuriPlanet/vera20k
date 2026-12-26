//! Declared zone connectivity surface for simulation modules outside `pathfinding`.
//!
//! The `zone_build`, `zone_hierarchy`, `zone_incremental`, `zone_map` and
//! `zone_search` modules (and their nested modules) are pathfinding internals.
//! Movement, world, persistence and other consumers reach zone state only
//! through the types and operations re-exported here. Add an export only when
//! another module needs that operation, so the zone layout can change inside
//! pathfinding without rewriting movement call sites.

// Zone map storage and cell queries.
pub use super::zone_map::{BridgeRedirect, ZONE_INVALID, ZoneGrid, ZoneId, ZoneMap, ZoneQueryCell};

// Zone construction and bridge helpers.
pub use super::zone_build::{
    find_high_bridge_record, find_high_bridge_record_index, movement_class_for_cell,
    native_packed_cell_distance,
};

// Hierarchy records, threat prechecks and their memo.
pub use super::zone_hierarchy::{
    ThreatPrecheckMemo, ZONE_PRECHECK_LEVELS, ZoneEdgeRecord, ZoneHierarchy, ZoneLevelGraph,
    ZonePrecheckExclusions, ZonePrecheckOutcome, ZonePrecheckThreat, ZoneRecord,
    is_active_threat_coefficient, zone_precheck_flat, zone_precheck_flat_memoized,
};

// Incremental zone repair.
pub use super::zone_incremental::{
    PackedZoneCoord, ZoneBatchHost, ZoneRepairKind, recalculate_zone_batch,
    recalculate_zone_rectangle, repair_zone_cell, repair_zone_hierarchy_around_cell,
};

// Zone-aware search entry points and bridge projection.
pub use super::zone_search::native_path_entry::{
    live_hierarchy_projection, resolve_bridge_endpoint,
};
pub use super::zone_search::{PathSearchFailure, find_layered_path_zoned_marker_detailed_with};

// Test fixtures build arbitrary maps, hierarchies and searches. Keep the
// broader internals available only when `test-support` (or pathfinding's own
// tests) is on, so production builds still see the narrow surface above.
#[cfg(any(test, feature = "test-support"))]
pub use super::zone_build::hierarchy::*;
#[cfg(any(test, feature = "test-support"))]
pub use super::zone_build::*;
#[cfg(any(test, feature = "test-support"))]
pub use super::zone_hierarchy::*;
#[cfg(any(test, feature = "test-support"))]
pub use super::zone_incremental::*;
#[cfg(any(test, feature = "test-support"))]
pub use super::zone_map::*;
#[cfg(any(test, feature = "test-support"))]
pub use super::zone_search::native_path_entry::*;
#[cfg(any(test, feature = "test-support"))]
pub use super::zone_search::*;
