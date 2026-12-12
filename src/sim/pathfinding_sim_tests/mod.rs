// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Simulation-coupled pathfinding and zone-hierarchy integration tests owned
//! by `vera20k-sim` so `vera20k-sim-pathfinding` stays cleanly below `Simulation`.

#[cfg(all(test, tests_sim_pathfinding_sim))]
pub(crate) mod bridge_hierarchy_native_tests {
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::bridge_hierarchy_fixture::{
        assert_native_hierarchy_graphs, hierarchy_base, hierarchy_native_bounds,
        hierarchy_native_fixture, hierarchy_native_sequence, redirect_terrain,
    };
    use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind};
    use crate::sim::pathfinding::PathGrid;
    use crate::sim::pathfinding::zone_build::hierarchy::*;
    use crate::sim::pathfinding::zone_build::*;
    use crate::sim::pathfinding::zone_hierarchy::{ZoneHierarchy, ZoneLevelGraph};
    use crate::sim::pathfinding::zone_map::ZoneId;

    include!("bridge_hierarchy_native_tests.rs");
}

#[cfg(all(test, tests_sim_pathfinding_sim))]
mod zone_cost_native_tests;

#[cfg(all(test, tests_sim_pathfinding_sim))]
mod zone_map_tests;

#[cfg(all(test, tests_sim_pathfinding_sim))]
mod zone_search_tests;
