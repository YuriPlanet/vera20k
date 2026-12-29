use super::*;
use crate::map::resolved_terrain::test_flat_cell;
use crate::sim::pathfinding::zone_incremental::repair_zone_hierarchy_around_cell;
use crate::util::save_codec;
use std::hash::Hasher;

// Supplied branch-test bounds, as in zone_map_tests::repair_test_bounds. They
// admit the retained flat cells through the native mode1 query; None rejects.
fn bounds() -> crate::map::playfield::PlayfieldBounds {
    crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -1_000,
        off_100: -1_000,
        off_104: 2_000,
        off_108: 2_000,
    }
}

fn fixture() -> (ResolvedTerrainGrid, ZoneGrid) {
    let terrain = ResolvedTerrainGrid::from_cells(
        16,
        16,
        (0..16)
            .flat_map(|y| (0..16).map(move |x| test_flat_cell(x, y)))
            .collect(),
    );
    let path = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_terrain(&path, &terrain, &[], 16, 16);
    (terrain, zones)
}

fn hash(zones: &ZoneGrid) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    zones.fold_navigation_history(&mut hasher);
    hasher.finish()
}

fn assert_fresh(zones: &ZoneGrid) {
    let cached = zones.navigation_history_hash.get().copied().unwrap();
    assert_eq!(cached, zones.compute_navigation_history_hash());
}

#[test]
fn retained_navigation_fingerprint_invalidates_on_local_patch_and_raw_borrow() {
    let (terrain, mut zones) = fixture();
    let initial = hash(&zones);
    assert_fresh(&zones);
    assert_eq!(initial, hash(&zones));
    let copy = zones.clone();
    assert_eq!(initial, hash(&copy));
    assert_fresh(&copy);
    assert!(zones.refresh_base_cell_attributes_at(&terrain, 4, 4));
    assert!(
        zones.navigation_history_hash.get().is_some(),
        "unchanged Recalc keeps the digest"
    );

    // The production584550 receiver appends new IDs while the source terrain
    // and base rows stay identical, as captured by zone_threat's producer.
    let slots = zones.hierarchy.level(1).unwrap().record_slot_count();
    repair_zone_hierarchy_around_cell(&mut zones, (5, 5), Some(bounds()), &terrain, &[]);
    assert!(zones.hierarchy.level(1).unwrap().record_slot_count() > slots);
    assert!(zones.navigation_history_hash.get().is_none());
    assert_ne!(initial, hash(&zones));
    assert_fresh(&zones);

    let after_patch = hash(&zones);
    zones.base_topology_mut().raw_zone_ids_by_row[0][0] ^= 1;
    assert!(zones.navigation_history_hash.get().is_none());
    assert_ne!(after_patch, hash(&zones));
    assert_fresh(&zones);

    let before_padding = hash(&zones);
    zones.base_and_hierarchy_mut().1.levels_mut()[1].set_native_padding_zone(123, 7);
    assert!(zones.navigation_history_hash.get().is_none());
    assert_ne!(before_padding, hash(&zones));
    assert_fresh(&zones);
}

#[test]
fn fingerprint_tracks_original_edge_order_and_native_threat_seed() {
    use super::super::zone_hierarchy::{ZoneEdgeRecord, ZoneRecord};
    let (_, zones) = fixture();
    let mut variant = zones.clone();
    let mut hierarchy = variant.hierarchy.clone();
    let graph = &mut hierarchy.levels_mut()[1];
    let zone = graph.zone_at(4, 4);
    let record = graph.record(zone).unwrap();
    let seed = if record.native_threat_index() == Some(131) {
        (4, 0)
    } else {
        (0, 0)
    };
    let initial = hash(&variant);
    graph.set_record(ZoneRecord::from_seed(
        zone,
        record.parent,
        record.zone_type,
        seed,
        crate::map::cell_index::CellGrid::Retail,
    ));
    variant.replace_hierarchy(hierarchy);
    assert_ne!(initial, hash(&variant));
    assert_fresh(&variant);

    let mut graph = zones.hierarchy.clone();
    graph.levels_mut()[0].push_edge(1, ZoneEdgeRecord::new(2, 0));
    graph.levels_mut()[0].push_edge(1, ZoneEdgeRecord::new(3, 1));
    let mut reversed = graph.clone();
    reversed.levels_mut()[0].take_edges(1);
    reversed.levels_mut()[0].push_edge(1, ZoneEdgeRecord::new(3, 1));
    reversed.levels_mut()[0].push_edge(1, ZoneEdgeRecord::new(2, 0));
    let mut a = zones.clone();
    let mut b = zones.clone();
    a.replace_hierarchy(graph);
    b.replace_hierarchy(reversed);
    assert_ne!(hash(&a), hash(&b));
    assert_fresh(&a);
    assert_fresh(&b);
}

#[test]
fn public_dimensions_are_folded_outside_the_cached_navigation_fingerprint() {
    let (_, mut zones) = fixture();
    let initial = hash(&zones);
    let cached = zones.navigation_history_hash.get().copied();
    zones.width += 1;
    assert_ne!(initial, hash(&zones));
    assert_eq!(cached, zones.navigation_history_hash.get().copied());
    assert_fresh(&zones);
}

#[test]
fn ordinary_load_retains_saved_base_rows_and_heights_instead_of_recomputing_them() {
    let (terrain, mut live) = fixture();
    // Native Mouse Save copies these retained bytes, even when a current
    // Cell/PathGrid projection differs. It does not call RebuildConnectivity.
    let base = live.base_topology_mut();
    base.levels[5 * 16 + 5] = 3;
    base.raw_zone_ids_by_row[0][0] = 17;
    base.raw_zone_ids_by_row[12][0] = 0xffff;
    let bytes = save_codec::serialize(&live).unwrap();
    let mut restored: ZoneGrid = save_codec::deserialize(&bytes).unwrap();
    assert!(restored.is_native_load_pending());
    assert!(restored.navigation_history_hash.get().is_none());
    assert_eq!(save_codec::serialize(&restored).unwrap(), bytes);
    let path = PathGrid::from_resolved_terrain(&terrain);
    restored
        .finish_native_load(&path, &terrain, &[], None)
        .unwrap();
    assert!(!restored.is_native_load_pending());
    assert_eq!(save_codec::serialize(&restored).unwrap(), bytes);
    assert_eq!(restored.base_topology.levels[5 * 16 + 5], 3);
    assert_eq!(restored.base_topology.raw_zone_ids_by_row[0][0], 17);
    assert_eq!(restored.base_topology.raw_zone_ids_by_row[12][0], 0xffff);
    assert_ne!(bytes, save_codec::serialize(&fixture().1).unwrap());
}

#[test]
fn malformed_saved_navigation_planes_and_rows_are_rejected_before_publication() {
    let (_, mut live) = fixture();
    live.base_topology_mut().levels_mut_for_test().pop();
    let bytes = save_codec::serialize(&live).unwrap();
    assert!(save_codec::deserialize::<ZoneGrid>(&bytes).is_err());
    let (_, mut live) = fixture();
    live.base_topology_mut().raw_zone_ids_by_row[12].pop();
    let bytes = save_codec::serialize(&live).unwrap();
    assert!(save_codec::deserialize::<ZoneGrid>(&bytes).is_err());
    let (_, live) = fixture();
    let mut restored: ZoneGrid =
        save_codec::deserialize(&save_codec::serialize(&live).unwrap()).unwrap();
    let small = ResolvedTerrainGrid::from_cells(1, 1, vec![test_flat_cell(0, 0)]);
    assert!(
        restored
            .finish_native_load(&PathGrid::from_resolved_terrain(&small), &small, &[], None)
            .is_err()
    );
    assert!(restored.is_native_load_pending());
}

#[test]
fn parallel_regions_cover_the_last_cell_and_distinguish_zero_bridge_coordinates() {
    let (_, mut zones) = fixture();
    let map = zones.map_mut(MovementZone::Normal).unwrap();
    let size = 2 * history::CELLS + 1;
    map.zone_ids.resize(size, 17);
    map.set_bridge_redirect(Some(vec![None; size].into()));
    let compare = |grid: &ZoneGrid| {
        let serial = grid.digest_regions(false);
        assert_eq!(grid.digest_regions(true), serial);
        assert_eq!(grid.history_digest(), serial);
        assert_fresh(grid);
        serial
    };
    let original = compare(&zones);
    let at = size - 1;
    let map = zones.map_mut(MovementZone::Normal).unwrap();
    map.zone_ids[at] ^= 1;
    assert_ne!(original, compare(&zones));
    let map = zones.map_mut(MovementZone::Normal).unwrap();
    map.zone_ids[at] ^= 1;
    let redirects = Arc::make_mut(map.bridge_redirect.as_mut().unwrap());
    redirects[at] = Some((0, 0));
    let with_origin = compare(&zones);
    assert_ne!(original, with_origin);
    let map = zones.map_mut(MovementZone::Normal).unwrap();
    Arc::make_mut(map.bridge_redirect.as_mut().unwrap())[at] = Some((0xffff, 0));
    assert_ne!(with_origin, compare(&zones));
}

#[test]
fn the_first_region_past_the_word_limit_widens_earlier_edges_too() {
    use crate::map::{cell_index::CellGrid, resolved_terrain::zone_class};
    use crate::sim::pathfinding::zone_build::{BaseZoneTopology, hierarchy::build_zone_hierarchy};
    use crate::sim::pathfinding::zone_hierarchy::{ZonePrecheckOutcome, zone_precheck_flat};

    // One region per column in each two-row block. The last row stands
    // alone, so no diagonal edge can hide the signed horizontal check.
    let columns: Vec<_> = (1..=512).cycle().take(512 * 255).collect();
    let classes = columns
        .iter()
        .map(|id| {
            if id % 2 == 0 {
                zone_class::GROUND
            } else {
                zone_class::WATER
            }
        })
        .collect();
    let mut base = BaseZoneTopology::new_for_test(classes, columns);
    // Isolate the last row on every level so a cheaper water route
    // through earlier blocks cannot bypass the two edges under test.
    base.levels_mut_for_test()[512 * 254..].fill(4);
    *base.movement_classes_mut_for_test().last_mut().unwrap() = zone_class::OUTSIDE;
    let compact = build_zone_hierarchy(&base, None, &[], 512, 255);
    let fine = compact.level(0).unwrap();
    assert_eq!(fine.zone_count(), 65_535);
    assert!(!compact.uses_wide_ids());
    assert!(!fine.edges(65_534).iter().any(|e| e.neighbor == 65_535));
    drop(compact);

    *base.movement_classes_mut_for_test().last_mut().unwrap() = zone_class::GROUND;
    let wide = build_zone_hierarchy(&base, None, &[], 512, 255);
    let fine = wide.level(0).unwrap();
    assert_eq!(fine.zone_count(), 65_536);
    assert_eq!(fine.cell_grid(), CellGrid::Retail);
    assert_eq!(fine.zone_at(511, 254), 65_536);
    assert_eq!(fine.record(65_536).unwrap().parent, 33_280);
    assert_eq!(
        fine.record(65_536).unwrap().native_threat_index(),
        Some(crate::sim::sim_geo::spatial_threat_index_for_grid(
            CellGrid::Retail,
            (511, 254)
        ))
    );
    for (a, b) in [(65_534, 65_535), (65_535, 65_536)] {
        assert!(fine.edges(a).iter().any(|e| e.neighbor == b));
        assert!(fine.edges(b).iter().any(|e| e.neighbor == a));
    }
    let outcome = zone_precheck_flat(
        &wide,
        65_534,
        65_536,
        MovementZone::Amphibious,
        &Default::default(),
        None,
    )
    .unwrap();
    let ZonePrecheckOutcome::Passed(route) = outcome else {
        panic!("missing horizontal corridor")
    };
    assert_eq!(route.route(0), [65_534, 65_535, 65_536]);
    assert!(route.marked(0).contains(&65_536));
    assert!(!route.marked(0).contains(&0));
}

#[test]
#[ignore = "slow; CI runs it"]
fn fragmented_map_keeps_wide_regions_through_bridge_repair_patching_and_restore() {
    use crate::map::{
        authored_overlay::NativeOverlayMapShape,
        bridge_facts::{BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL},
        map_export::multiplayer_map_text,
        map_file::{MapCell, MapFile},
        playfield::PlayfieldBounds,
        rmg::emit,
        theater::load_theater,
    };
    use crate::rules::retail_ini_fixture::{retail_assets, retail_unlayered_rules};
    use crate::sim::sim_geo::{BridgeEndpointRecord, BridgeRecordKind};

    let Some((_, mut assets)) = retail_assets() else {
        return;
    };
    let Some(retail) = retail_unlayered_rules() else {
        return;
    };
    let theater = load_theater(&mut assets, "TEMPERATE").unwrap();
    let water = i32::from(theater.rmg_tiles.water_set.unwrap());
    let clear = i32::from(theater.rmg_tiles.clear_tile.unwrap());
    let mut map = emit::empty_map_file(&Default::default(), 252, 244);
    map.header.local_top = 2;
    map.header.local_height = 252;
    map.cells = NativeOverlayMapShape::new(256, 256)
        .recalc_cells()
        .into_iter()
        .map(|(x, y)| MapCell {
            legacy_ice_byte: 0,
            rx: x as u16,
            ry: y as u16,
            tile_index: if x % 2 == 0 { clear } else { water },
            sub_tile: 0,
            z: ((y / 9) % 2 * 4) as u8,
        })
        .collect();
    let text = multiplayer_map_text(&map, "Bands", 2, 2, None, None);
    let map = MapFile::from_bytes(text.as_bytes()).unwrap();
    assert_eq!(map.cells.len(), 130_816);
    let bounds = Some(PlayfieldBounds::from_map_header(&map.header));
    // Use the map-load path so the diamond and its height-aware
    // playfield exclude the unused part of the storage square.
    let mut variants = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let mut terrain = ResolvedTerrainGrid::build_with_variant_selector(
        &map,
        Some(&theater),
        Some(&assets),
        Some(&retail.terrain_rules),
        Some(retail.overlay_registry()),
        None,
        false,
        0,
        &mut |low, _| low,
        &mut variants.begin_load(&mut || 0),
    );
    assert_eq!(terrain.iter().count(), map.cells.len());
    assert_eq!(
        terrain.iter().filter(|cell| cell.outside_playfield).count(),
        5_569
    );
    assert!(!terrain.cell_grid().is_extended());
    let path = PathGrid::from_resolved_terrain(&terrain);
    let mut live =
        ZoneGrid::build_with_native_map_context(&path, &terrain, &[], Some((256, 256)), bounds);
    let fine = live.hierarchy.level(0).unwrap();
    let count = fine.zone_count();
    // One region per column and elevation band inside each aligned block.
    assert_eq!(count, 69_804);
    assert_eq!(live.hierarchy.level(1).unwrap().zone_count(), 42_082);
    assert_eq!(live.hierarchy.level(2).unwrap().zone_count(), 28_251);
    let mut restored: ZoneGrid =
        save_codec::deserialize(&save_codec::serialize(&live).unwrap()).unwrap();
    restored
        .finish_native_load(&path, &terrain, &[], bounds)
        .unwrap();
    assert_eq!(hash(&live), hash(&restored));

    // Supply an active span on two clear columns, with all three lanes
    // in the high-ID part of this parsed layout.
    let a = (252, 456);
    let b = (260, 456);
    let bridge = BridgeEndpointRecord {
        endpoint_a: a,
        endpoint_b: b,
        active: true,
        bridge_kind: BridgeRecordKind::High,
    };
    terrain.test_set_high_bridge_set_starts(Some(100), None);
    for x in [a.0, b.0] {
        terrain.cell_mut_for_test(x, a.1).unwrap().final_tile_index = 106;
    }
    for x in a.0 + 1..b.0 {
        terrain
            .cell_mut_for_test(x, a.1)
            .unwrap()
            .bridge_facts
            .raw_flags = BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_DIRECTION_ZERO;
    }
    let (from, to) = (fine.zone_at(a.0, a.1), fine.zone_at(b.0, b.1));
    assert!(from > 65_535 && to > 65_535);
    for (zone, exit) in [(from, a), (to, b)] {
        assert_eq!(
            live.bridge_cell_for_hierarchy_zone(&terrain, (256, 456), 0, zone, bounds),
            Ok(exit)
        );
    }
    assert!(live.hierarchy.level(1).unwrap().zone_at(a.0, a.1) > 32_767);
    let linked = |zones: &ZoneGrid, src, dst| {
        zones
            .hierarchy
            .level(0)
            .unwrap()
            .edges(src)
            .iter()
            .any(|edge| edge.neighbor == dst)
    };
    assert!(!linked(&live, from, to));
    live.activate_repaired_bridge(&terrain, &bridge, bounds)
        .unwrap();
    assert!(linked(&live, from, to) && linked(&live, to, from));
    let records = &[bridge];
    repair_zone_hierarchy_around_cell(
        &mut live,
        (a.0 as i16, a.1 as i16),
        bounds,
        &terrain,
        records,
    );
    let updated = live.hierarchy.level(0).unwrap().zone_at(a.0, a.1);
    assert!(updated > count);
    assert!(linked(&live, updated, to) && linked(&live, to, updated));
    assert!(!linked(&live, to, from));
    let saved = save_codec::serialize(live.saved_hierarchy()).unwrap();
    restored
        .restore_saved_hierarchy(save_codec::deserialize(&saved).unwrap())
        .unwrap();
    assert_eq!(hash(&live), hash(&restored));
    for zones in [&mut live, &mut restored] {
        zones.remove_bridge_zone_edges(&terrain, &records[0]);
        assert!(!linked(zones, updated, to) && !linked(zones, to, updated));
        repair_zone_hierarchy_around_cell(zones, (260, 456), bounds, &terrain, &[]);
        assert!(zones.hierarchy.level(0).unwrap().zone_at(b.0, b.1) > updated);
    }
    assert_eq!(hash(&live), hash(&restored));
    assert_eq!(live.digest_regions(false), live.digest_regions(true));
}

#[test]
fn isolated_passable_regions_skip_the_outside_and_unrestricted_label() {
    use crate::map::cell_index::CellGrid;
    use crate::map::resolved_terrain::zone_class;
    use crate::sim::pathfinding::zone_build::{
        BaseZoneTopology, build_zone_map_from_base_topology, rebuild_base_zone_topology,
    };

    // All eight neighbors differ by at least four levels. Thus every
    // clear cell is a separate base node and movement component.
    for (width, height) in [(256u16, 256u16), (513, 128)] {
        let levels: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (4 * (x % 2) + 8 * (y % 2)) as u8))
            .collect();
        let base = rebuild_base_zone_topology(
            vec![zone_class::GROUND; levels.len()],
            levels,
            false,
            &[],
            width,
            height,
            None,
        );
        let invalid = raw_zone_invalid(CellGrid::for_extent(width, height));
        let check = |base: &BaseZoneTopology| {
            let row = &base.raw_zone_ids_by_row[MovementZone::Normal.matrix_row().unwrap()];
            assert_eq!(row[0], invalid);
            assert_eq!(
                &row[65_532..=65_536],
                &[65_533, 65_534, 65_536, 65_537, 65_538]
            );
            assert_eq!(
                base.raw_zone_ids_by_row[MovementZone::Water.matrix_row().unwrap()][65_534],
                1
            );
            let map = build_zone_map_from_base_topology(base, MovementZone::Normal, width, height);
            for (index, expected) in (65_531..=65_535).zip([65_533, 65_534, 65_536, 65_537, 65_538])
            {
                let x = (index % usize::from(width)) as u16;
                let y = (index / usize::from(width)) as u16;
                assert_eq!(map.zone_at(x, y, MovementLayer::Ground), expected);
            }
        };
        check(&base);
        check(&save_codec::deserialize(&save_codec::serialize(&base).unwrap()).unwrap());
    }
}

#[test]
fn wall_run_projects_only_queried_rows_and_keeps_each_intermediate_result() {
    use crate::map::resolved_terrain::zone_class;
    use crate::sim::pathfinding::zone_incremental::{
        PackedZoneCoord, ZoneRepairKind, ZoneRepairOutcome, repair_zone_cell,
    };

    let (mut terrain, mut zones) = fixture();
    let mut adopted = false;
    let mut rebuilt = false;
    // First a separate wall, then a run, a gap, and a sale. Compare at every
    // step, before the next segment can mask stale data from the last one.
    for (x, build) in [
        (4, true),
        (5, true),
        (6, true),
        (8, true),
        (7, true),
        (5, false),
    ] {
        let _ = zones.map_for(MovementZone::Normal).unwrap();
        terrain.cell_mut_for_test(x, 4).unwrap().zone_type = if build {
            zone_class::WALL
        } else {
            zone_class::GROUND
        };
        assert!(zones.refresh_base_cell_attributes_at(&terrain, x, 4));
        let path = PathGrid::from_resolved_terrain(&terrain);
        let outcome = repair_zone_cell(
            &mut zones,
            PackedZoneCoord::new(x as i16, 4),
            if build {
                ZoneRepairKind::MergeAdjacent
            } else {
                ZoneRepairKind::AssignOrphaned
            },
            &path,
            Some(bounds()),
            &terrain,
            &[],
        );
        match outcome {
            ZoneRepairOutcome::Adopted { .. } => adopted = true,
            ZoneRepairOutcome::FullRebuild => {
                rebuilt = true;
                assert!(zones.maps.values().all(|row| row.get().is_none()));
            }
            _ => panic!("a real wall cell must be repaired"),
        }
        let snapshot = save_codec::serialize(&zones).unwrap();
        let revision = zones.map_revision();
        let normal = zones.map_for(MovementZone::Normal).unwrap();
        assert_eq!(
            normal.zone_at(x, 4, MovementLayer::Ground) == ZONE_INVALID,
            build
        );
        assert_eq!(zones.maps.values().filter(|m| m.get().is_some()).count(), 1);

        let eager = zones.clone();
        for (movement, map) in eager.maps_for_test() {
            let expected = zone_build::build_zone_map_from_base_topology(
                &eager.base_topology,
                *movement,
                16,
                16,
            );
            assert_eq!(map.zone_ids, expected.zone_ids);
        }
        assert_eq!(
            zones.clone().digest_regions(true),
            eager.digest_regions(false)
        );
        assert_eq!(save_codec::serialize(&eager).unwrap(), snapshot);
        assert_eq!(eager.map_revision(), revision);
    }
    assert!(adopted && rebuilt);
}

#[test]
fn adoption_honors_a_retained_zero_cluster_label_on_an_unread_row() {
    let (_, mut zones) = fixture();
    let base = zones.base_topology_mut();
    base.zone_ids[12] = 0;
    base.raw_zone_ids_by_row[0][0] = 17;
    zones.project_adopted_base_cell(12);
    assert_eq!(
        zones.map_for(MovementZone::Normal).unwrap().zone_ids[12],
        17
    );
}

#[test]
fn wall_rebuild_reuses_only_current_bridge_destinations() {
    use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
    use crate::sim::sim_geo::{BridgeEndpointRecord, BridgeRecordKind};
    let (mut terrain, _) = fixture();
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
    let mut zones = ZoneGrid::build_with_terrain(&path, &terrain, &[record], 16, 16);
    let original = zones.bridge_redirect.clone().unwrap();
    let index = 4 * 16 + 3;
    assert_eq!(original[index], Some((1, 4)));
    zones.rebuild_base_connectivity_preserving_hierarchy(&path, &terrain, &[record]);
    assert!(Arc::ptr_eq(
        &original,
        zones.bridge_redirect.as_ref().unwrap()
    ));
    let _ = zones.map_for(MovementZone::Normal).unwrap();

    // The bridge record stayed intact but the deck cell changed underneath it.
    terrain
        .cell_mut_for_test(3, 4)
        .unwrap()
        .bridge_facts
        .raw_flags = 0;
    zones.rebuild_base_connectivity_preserving_hierarchy(&path, &terrain, &[record]);
    for movement in [MovementZone::Normal, MovementZone::Infantry] {
        let map = zones.map_for(movement).unwrap();
        assert_eq!(map.bridge_redirect.as_ref().unwrap()[index], Some((3, 4)));
    }
    assert!(
        zones
            .map_for(MovementZone::Water)
            .unwrap()
            .bridge_redirect
            .is_none()
    );
    for x in 2..8 {
        terrain
            .cell_mut_for_test(x, 4)
            .unwrap()
            .bridge_facts
            .raw_flags = 0;
    }
    zones.rebuild_base_connectivity_preserving_hierarchy(&path, &terrain, &[record]);
    assert!(zones.bridge_redirect.is_none());
}
