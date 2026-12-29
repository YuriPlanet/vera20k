//! RF-02d / REV-05 focused tests: lazy maps, bridge redirect, rebuild layout and
//! two-plane attribute transactions.

use super::*;
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
use crate::rules::locomotor_type::MovementZone;
use crate::sim::pathfinding::PathGrid;
use crate::sim::sim_geo::{BridgeEndpointRecord, BridgeRecordKind};
use crate::util::save_codec;
use std::collections::hash_map::DefaultHasher;
use std::hash::Hasher;
use vera20k_sim_base::sim::regional_cohorts::RegionalCohortSchedule;

fn bridge_scene() -> (
    ResolvedTerrainGrid,
    PathGrid,
    Vec<BridgeEndpointRecord>,
    ZoneGrid,
) {
    let (width, height) = (16u16, 10u16);
    let mut terrain = ResolvedTerrainGrid::from_cells(
        width,
        height,
        (0..height)
            .flat_map(|y| (0..width).map(move |x| test_flat_cell(x, y)))
            .collect(),
    );
    let record = BridgeEndpointRecord {
        endpoint_a: (1, 4),
        endpoint_b: (8, 4),
        active: true,
        bridge_kind: BridgeRecordKind::High,
    };
    for x in 2..8 {
        terrain
            .cell_mut_for_test(x, 4)
            .unwrap()
            .bridge_facts
            .raw_flags = BRIDGE_FLAG_STRUCTURAL;
    }
    let path = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_terrain(&path, &terrain, &[record], width, height);
    (terrain, path, vec![record], zones)
}

#[test]
fn spatial_upgrade_zone_lazy_map_bridge_redirect_and_rebuild_layout() {
    let (mut terrain, path, records, mut zones) = bridge_scene();
    assert!(zones.maps.values().all(|row| row.get().is_none()));
    assert!(zones.bridge_redirect_for_test().is_some());
    assert!(zones.enable_regional_storage(8));
    assert_eq!(zones.base_topology.movement_classes.summary(), Some((4, 160)));
    assert_eq!(zones.base_topology.levels.summary(), Some((4, 160)));
    assert!(zones.maps.values().all(|row| row.get().is_none()));
    let normal = zones.map_for(MovementZone::Normal).expect("normal zone map");
    assert!(normal.bridge_redirect.is_some());
    assert!(zones.maps[&MovementZone::Normal].get().is_some());
    assert!(zones.maps[&MovementZone::Infantry].get().is_none());
    terrain
        .cell_mut_for_test(3, 4)
        .unwrap()
        .bridge_facts
        .raw_flags = 0;
    zones.rebuild_base_connectivity_preserving_hierarchy(&path, &terrain, &records);
    assert_eq!(zones.regional_storage_tile(), Some(8));
    assert_eq!(zones.base_topology.movement_classes.summary(), Some((4, 160)));
    assert_eq!(zones.base_topology.levels.summary(), Some((4, 160)));
    assert!(
        zones.maps.values().all(|row| row.get().is_none()),
        "rebuild must drop lazy maps while retaining their regional plane layout"
    );
    let rebuilt = zones.map_for(MovementZone::Normal).expect("rebuilt normal map");
    let redirect = rebuilt
        .bridge_redirect
        .as_ref()
        .expect("rebuilt bridge redirect");
    assert_eq!(redirect[4 * usize::from(zones.width) + 3], Some((3, 4)));
    assert!(zones.maps[&MovementZone::Infantry].get().is_none());
}

fn attribute_scene() -> (ZoneGrid, ResolvedZoneAttribute) {
    let (width, height) = (9u16, 10u16);
    let terrain = ResolvedTerrainGrid::from_cells(
        width,
        height,
        (0..height)
            .flat_map(|y| (0..width).map(move |x| test_flat_cell(x, y)))
            .collect(),
    );
    let path = PathGrid::from_resolved_terrain(&terrain);
    let mut zones = ZoneGrid::build_with_terrain(&path, &terrain, &[], width, height);
    assert!(zones.enable_regional_storage(8));
    let attr = ZoneGrid::project_base_attributes(&terrain, (width - 1, height - 1)).unwrap();
    (zones, attr)
}

#[test]
fn spatial_upgrade_zone_combined_preflight_keeps_both_planes_and_history() {
    let schedule = RegionalCohortSchedule::default();
    for sabotage_levels in [false, true] {
        let (mut zones, attr) = attribute_scene();
        let index = usize::from(zones.height - 1) * usize::from(zones.width)
            + usize::from(zones.width - 1);
        zones.base_topology.movement_classes[index] = 0xFF;
        zones.base_topology.levels[index] = 0xFE;
        assert_ne!(
            (zones.base_topology.movement_classes[index], zones.base_topology.levels[index]),
            (attr.class, attr.level),
            "fixture requires both planes to differ from the projected attribute"
        );
        if sabotage_levels {
            zones.base_topology.levels.dense_mut_for_test();
        } else {
            zones.base_topology.movement_classes.dense_mut_for_test();
        }
        let classes_before = zones.base_topology.movement_classes.to_vec();
        let levels_before = zones.base_topology.levels.to_vec();
        let classes_tile_before = zones.base_topology.movement_classes.tile();
        let levels_tile_before = zones.base_topology.levels.tile();
        assert!(
            classes_tile_before.is_none() ^ levels_tile_before.is_none(),
            "exactly one plane is prevented from publishing"
        );
        let base_before = save_codec::serialize(&zones.base_topology).unwrap();
        let mut hasher = DefaultHasher::new();
        zones.fold_navigation_history(&mut hasher);
        let history_before = hasher.finish();
        assert!(zones.navigation_history_hash.get().is_some());
        zones.rebuilt_unchanged = Some(true);
        let revision_before = zones.map_revision;
        assert!(
            zones
                .publish_regional_attributes(&[attr], false, &schedule)
                .is_none()
        );
        assert_eq!(zones.base_topology.movement_classes.to_vec(), classes_before);
        assert_eq!(zones.base_topology.levels.to_vec(), levels_before);
        assert_eq!(zones.base_topology.movement_classes.tile(), classes_tile_before);
        assert_eq!(zones.base_topology.levels.tile(), levels_tile_before);
        assert_eq!(save_codec::serialize(&zones.base_topology).unwrap(), base_before);
        assert_eq!(zones.map_revision, revision_before);
        assert_eq!(zones.rebuilt_unchanged, Some(true));
        assert!(
            zones.navigation_history_hash.get().is_some(),
            "pre-write refusal must not invalidate the navigation history cache"
        );
        let mut hasher = DefaultHasher::new();
        zones.fold_navigation_history(&mut hasher);
        assert_eq!(hasher.finish(), history_before);
    }
}
