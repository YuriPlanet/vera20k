// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Shared zone-hierarchy native test fixtures used by both `vera20k-sim`'s
//! bridge zone-publication tests and `vera20k-sim-scenario-tests`'s
//! `pathfinding_sim_tests::bridge_hierarchy_native_tests`.

use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
use crate::rules::terrain_rules::LandType;
use crate::sim::bridge_state::{BridgeEndpointRecord, BridgeRecordKind};
use crate::sim::pathfinding::zone_build::BaseZoneTopology;
use crate::sim::pathfinding::zone_hierarchy::ZoneHierarchy;
use crate::sim::pathfinding::zone_map::ZoneId;

pub fn hierarchy_base(movement_classes: Vec<u8>, zone_ids: Vec<ZoneId>) -> BaseZoneTopology {
    BaseZoneTopology::new_for_test(movement_classes, zone_ids)
}

pub fn redirect_terrain(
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

pub fn hierarchy_native_bounds(input: &serde_json::Value) -> PlayfieldBounds {
    let size = &input["size"];
    let bounds = input
        .get("bounds")
        .cloned()
        .unwrap_or_else(|| serde_json::json!([0, 0, size[0], size[1]]));
    PlayfieldBounds {
        base: size[0].as_i64().unwrap() as i32,
        off_fc: bounds[0].as_i64().unwrap() as i32,
        off_100: bounds[1].as_i64().unwrap() as i32,
        off_104: bounds[2].as_i64().unwrap() as i32,
        off_108: bounds[3].as_i64().unwrap() as i32,
    }
}

pub fn hierarchy_native_fixture(
    input: &serde_json::Value,
) -> (
    BaseZoneTopology,
    ResolvedTerrainGrid,
    Vec<BridgeEndpointRecord>,
) {
    let w = input["size"][0].as_i64().unwrap() as i32;
    let h = input["size"][1].as_i64().unwrap() as i32;
    let width = (w + h) as u16;
    let classes = input["classes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    let ids = input["base_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as ZoneId)
        .collect();
    let mut base = hierarchy_base(classes, ids);
    *base.levels_mut_for_test() = input["levels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u8)
        .collect();
    base.set_native_bridge_source_size_for_test(Some((w, h)));
    let levels=base.levels();
    let classes=base.movement_classes();
    let mut terrain = redirect_terrain(width, width, Some(100), Some(200), |cell| {
        let i = usize::from(cell.ry) * usize::from(width) + usize::from(cell.rx);
        cell.level = levels[i];
        cell.zone_type = classes[i];
        cell.final_tile_index = 2;
        cell.land_type = 3;
    });
    let mut allocated = Vec::new();
    for y in 0..i32::from(width) {
        for x in 0..i32::from(width) {
            if input["allocation"] != "size_diamond"
                || (w < x + y && x + y <= w + 2 * h && (x - y).abs() < w)
            {
                allocated.push((x as u16, y as u16));
            }
        }
    }
    terrain.test_set_native_allocated_cells(&allocated);
    terrain.shared_cell_dummy().stamp_coord(1234, -2345);
    let mut records = Vec::new();
    if let Some(rows) = input["records"].as_array() {
        for row in rows {
            let a = (
                row[0][0].as_u64().unwrap() as u16,
                row[0][1].as_u64().unwrap() as u16,
            );
            let b = (
                row[1][0].as_u64().unwrap() as u16,
                row[1][1].as_u64().unwrap() as u16,
            );
            terrain.cells_mut_for_test()
                [usize::from(a.1) * usize::from(width) + usize::from(a.0)]
            .final_tile_index = row[3].as_i64().unwrap() as i32;
            records.push(BridgeEndpointRecord {
                endpoint_a: a,
                endpoint_b: b,
                active: row[2].as_bool().unwrap(),
                bridge_kind: BridgeRecordKind::High,
            });
        }
    }
    (base, terrain, records)
}

pub fn hierarchy_native_sequence(
    actual: serde_json::Value,
    expected: &serde_json::Value,
    label: &str,
) {
    let actual = actual.as_array().unwrap();
    let expected = expected.as_array().unwrap();
    for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(
            a,
            b,
            "{label} at {i}; lengths {}/{}",
            actual.len(),
            expected.len()
        );
    }
    assert_eq!(actual.len(), expected.len(), "{label} length");
}

pub fn assert_native_hierarchy_graphs(
    hierarchy: &ZoneHierarchy,
    terrain: &ResolvedTerrainGrid,
    expected: &serde_json::Value,
    label: &str,
) {
    let width = usize::from(terrain.width());
    let side = width + 1;
    for level in 0..3 {
        let graph = hierarchy.level(level).unwrap();
        let native = &expected["graphs"][level];
        hierarchy_native_sequence(
            serde_json::json!(graph.cell_zone_ids()),
            &native["ids"],
            &format!("{label} level{level} IDs"),
        );
        for (i, expected) in native["ids"].as_array().unwrap().iter().enumerate() {
            assert_eq!(
                serde_json::json!(
                    graph
                        .native_zone_at(
                            ((i % width) as u16, (i / width) as u16),
                            Some((width as i32, 0))
                        )
                        .unwrap()
                ),
                *expected,
                "{label} level{level} consumer represented {i}"
            );
        }
        let padding: Vec<_> = (0..side * side)
            .filter(|i| i % side >= width || i / side >= width)
            .map(|i| graph.native_padding_zone(i))
            .collect();
        hierarchy_native_sequence(
            serde_json::json!(padding),
            &native["padding_ids"],
            &format!("{label} level{level} padding"),
        );
        for (i, expected) in (0..side * side)
            .filter(|i| i % side >= width || i / side >= width)
            .zip(native["padding_ids"].as_array().unwrap())
        {
            assert_eq!(
                serde_json::json!(
                    graph
                        .native_zone_at(
                            ((i % side) as u16, (i / side) as u16),
                            Some((width as i32, 0))
                        )
                        .unwrap()
                ),
                *expected,
                "{label} level{level} consumer padding {i}"
            );
        }
        let records: Vec<_> = (0..graph.record_slot_count())
            .map(|i| {
                let r = graph.record(i as ZoneId).unwrap();
                let edges: Vec<_> = graph
                    .edges(i as ZoneId)
                    .iter()
                    .map(|e| [u32::from(e.neighbor), u32::from(e.flag)])
                    .collect();
                serde_json::json!({"parent":r.parent, "zone_type":r.zone_type, "edges":edges})
            })
            .collect();
        hierarchy_native_sequence(
            serde_json::json!(records),
            &native["records"],
            &format!("{label} level{level} records"),
        );
    }
}
