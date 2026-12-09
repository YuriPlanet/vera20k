// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Simulation-coupled pathfinding and zone-hierarchy integration tests owned
//! by `vera20k-sim` so `vera20k-sim-pathfinding` stays cleanly below `Simulation`.

#[cfg(test)] // shared by test groups (bridge_batch_native_tests)
pub(crate) mod bridge_hierarchy_native_tests {
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
    use crate::rules::locomotor_type::MovementZone;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind};
    use crate::sim::pathfinding::PathGrid;
    use crate::sim::pathfinding::zone_build::hierarchy::*;
    use crate::sim::pathfinding::zone_build::*;
    use crate::sim::pathfinding::zone_hierarchy::{ZoneHierarchy, ZoneLevelGraph};
    use crate::sim::pathfinding::zone_map::ZoneId;

    fn hierarchy_base(movement_classes: Vec<u8>, zone_ids: Vec<ZoneId>) -> BaseZoneTopology {
        BaseZoneTopology::new_for_test(movement_classes, zone_ids)
    }

    fn redirect_terrain(
        width: u16,
        height: u16,
        bridge_set_start: Option<u16>,
        wood_bridge_set_start: Option<u16>,
        mut configure: impl FnMut(&mut ResolvedTerrainCell),
    ) -> ResolvedTerrainGrid {
        let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
        for ry in 0..height {
            for rx in 0..width {
                let mut cell = ResolvedTerrainCell {
                    tileset_index: None,
                    land_type: LandType::Clear.as_index(),
                    zone_type: zone_class::GROUND,
                    base_land_type: LandType::Clear.as_index(),
                    ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
                };
                configure(&mut cell);
                cells.push(cell);
            }
        }
        let mut terrain = ResolvedTerrainGrid::from_cells(width, height, cells);
        terrain.test_set_high_bridge_set_starts(bridge_set_start, wood_bridge_set_start);
        terrain
    }

    include!("bridge_hierarchy_native_tests.rs");
}

#[cfg(all(test, any(tests_sim_p_s, tests_sim_movement)))]
mod zone_cost_native_tests;

#[cfg(all(test, any(tests_sim_p_s, tests_sim_movement)))]
mod zone_map_tests;

#[cfg(all(test, any(tests_sim_p_s, tests_sim_movement)))]
mod zone_search_tests;
