//! Scenario load fill: last-tiles pack materialization, authored fill
//! projection, overlay-pack anchors, level prefill and the fill walk over
//! Size and scenario bounds.

use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::bridge_facts::MODELED_CELLCLASS_BRIDGE_FLAG_MASK;
use crate::map::map_file::MapCell;
use crate::map::overlay::OverlayEntry;
use crate::map::resolved_terrain::build::OverlayLoadSource;
use crate::map::resolved_terrain::build::TerrainBuildProjection;
use crate::map::resolved_terrain::build::materialize_map_load_cells;
use crate::map::resolved_terrain::native_cell::SharedCellDummy;
use crate::map::resolved_terrain::native_cell::SharedCellDummySnapshot;
use crate::map::resolved_terrain::tests::*;
use crate::map::resolved_terrain::*;
use crate::map::theater;
use crate::sim::rng::SimRng;
use crate::util::pixel_conversion::PixelConversionBounds;

#[test]
fn gsi_04_02_last_tiles_does_not_translate_fill_or_dummy_only_pack_misses() {
    let theater = gsi_04_02_last_tiles_theater();
    let mut map = make_map(
        vec![MapCell {
            legacy_ice_byte: 0,
            rx: 99,
            ry: 99,
            tile_index: 5,
            sub_tile: 7,
            z: 9,
        }],
        Vec::new(),
        Vec::new(),
    );
    map.header.width = 3;
    map.header.height = 2;
    map.iso_map_pack_lookups = vec![crate::map::map_file::IsoMapPackLookup {
        raw_x: 99,
        raw_y: 99,
        canonical: None,
    }];
    let dummy = SharedCellDummy::fresh();
    let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let mut forbidden_main = || panic!("Fill and misses do not draw Main");
    let mut selector = cache.begin_load(&mut forbidden_main);
    // Fill's whole tile index is the draw; 5 is the fixture's LastTiles
    // boundary, which only Pack5 cells translate (to 8).
    let mut fill = |_low, _high| 5;

    let cells = materialize_map_load_cells(
        &map,
        Some(&theater.lookup),
        &mut selector,
        &mut fill,
        &dummy,
    );

    assert!(!cells.is_empty());
    assert!(cells.iter().all(|cell| cell.tile_index == 5));
    assert!(cells.iter().all(|cell| cell.tile_index != 8));
    assert_eq!(dummy.snapshot().coord, (99, 99));
}

#[test]
fn gsi_04_01_production_overlaypack_stamps_two_anchors_in_row_major_order() {
    let mut map = make_map(
        Vec::new(),
        vec![
            OverlayEntry {
                rx: 2,
                ry: 1,
                overlay_id: 0x18,
                frame: 0,
            },
            OverlayEntry {
                rx: 1,
                ry: 2,
                overlay_id: 0x18,
                frame: 0,
            },
        ],
        Vec::new(),
    );
    map.header.width = 2;
    map.header.height = 1;
    map.header.local_width = 2;
    map.header.local_height = 1;

    let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let mut scenario_rng = SimRng::new(0x401);
    let mut fill = |low, high| scenario_rng.next_range_u32_inclusive(low, high);
    let mut main_rng = SimRng::new(0x401);
    let mut main_draw = || main_rng.next_u32();
    let dummy = SharedCellDummy::fresh();
    let grid = {
        let mut selector = cache.begin_load(&mut main_draw);
        ResolvedTerrainGrid::build_with_variant_selector_and_shared_dummy(
            &map,
            None,
            None,
            None,
            None,
            None,
            false,
            0,
            &mut fill,
            &mut selector,
            dummy.clone(),
            OverlayLoadSource::Authored,
            PixelConversionBounds::default(),
        )
    };

    assert!(dummy.same_identity(&grid.shared_cell_dummy()));
    assert_eq!(
        dummy.snapshot(),
        SharedCellDummySnapshot {
            coord: (1, 3),
            level: 0,
            slope_type: 0,
            bridge_flags_0x1180: BRIDGE_FLAG_STRUCTURAL,
        },
        "the later row-major anchor owns the final dummy coord and bits"
    );
}

#[test]
fn gsi_04_12_generated_materialized_overlays_never_replay_fixed_map_mark() {
    let map = make_map(
        vec![MapCell {
            legacy_ice_byte: 0,
            rx: 4,
            ry: 4,
            tile_index: 0,
            sub_tile: 0,
            z: 0,
        }],
        vec![
            OverlayEntry {
                rx: 2,
                ry: 2,
                overlay_id: 0x18,
                frame: 0,
            },
            OverlayEntry {
                rx: 1,
                ry: 1,
                overlay_id: 0x5C,
                frame: 0,
            },
        ],
        Vec::new(),
    );

    let authored = crate::map::resolved_terrain::build::build_inner_for_test(
        &map,
        None,
        None,
        None,
        None,
        None,
        false,
        0,
        OverlayLoadSource::Authored,
        TerrainBuildProjection::EagerCompatibility,
        None,
        None,
        None,
        PixelConversionBounds::default(),
    );
    let generated = crate::map::resolved_terrain::build::build_inner_for_test(
        &map,
        None,
        None,
        None,
        None,
        None,
        false,
        0,
        OverlayLoadSource::GeneratedMaterialized,
        TerrainBuildProjection::EagerCompatibility,
        None,
        None,
        None,
        PixelConversionBounds::default(),
    );

    assert!(
        authored
            .cell(2, 2)
            .unwrap()
            .bridge_facts
            .has_structural_bridge(),
        "the ordinary authored-map source still runs fixed OverlayClass::Mark"
    );
    assert_eq!(
        generated.cell(2, 2).unwrap().bridge_facts.raw_flags & MODELED_CELLCLASS_BRIDGE_FLAG_MASK,
        0,
        "generated direct cell writes must not be expanded a second time"
    );
}

#[test]
fn gsi_04_03a_level_prefill_wraps_before_absolute_last_isomap_overwrite() {
    let mut map = make_map(
        vec![
            MapCell {
                legacy_ice_byte: 0,
                rx: 2,
                ry: 2,
                tile_index: 98,
                sub_tile: 6,
                z: 5,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 2,
                ry: 2,
                tile_index: 99,
                sub_tile: 7,
                z: 9,
            },
        ],
        Vec::new(),
        Vec::new(),
    );
    map.header.width = 3;
    map.header.height = 2;
    map.header.fill = " \twAtEr\r\n".to_string();
    map.header.level = 260;

    let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let seed = 0xA55A_1234;
    let mut expected_scenario = SimRng::new(seed);
    let expected_tiles: Vec<_> = (0..10)
        .map(|_| expected_scenario.next_range_u32_inclusive(0, 3) as i32)
        .collect();
    let mut scenario_rng = SimRng::new(seed);
    let mut scenario_calls = 0usize;
    let mut scenario_fill_ranged = |low, high| {
        scenario_calls += 1;
        scenario_rng.next_range_u32_inclusive(low, high)
    };
    let mut main_rng = SimRng::new(seed);
    let main_before = main_rng.logical_state();
    let mut main_draw = || main_rng.next_u32();
    {
        let mut selector = cache.begin_load(&mut main_draw);
        let cells = materialize_map_load_cells(
            &map,
            None,
            &mut selector,
            &mut scenario_fill_ranged,
            &SharedCellDummy::fresh(),
        );
        let coords: Vec<_> = cells.iter().map(|cell| (cell.rx, cell.ry)).collect();
        assert_eq!(
            coords,
            vec![
                (1, 3),
                (2, 2),
                (3, 1),
                (2, 3),
                (3, 2),
                (2, 4),
                (3, 3),
                (4, 2),
                (3, 4),
                (4, 3),
            ]
        );
        assert_eq!(selector.map_fill_scenario_advance_count(), 10);
        for (index, cell) in cells.iter().enumerate() {
            if index == 1 {
                assert_eq!((cell.tile_index, cell.sub_tile, cell.z), (99, 7, 9));
            } else {
                assert_eq!(
                    (cell.tile_index, cell.sub_tile, cell.z),
                    (expected_tiles[index], 0, 4)
                );
            }
        }
        assert!(!coords.contains(&(0, 0)));
        assert!(!coords.contains(&(1, 4)));
        assert!(!selector.generated_table());
        assert_eq!(selector.raw_draw_count(), 0);
    }
    assert_eq!(scenario_calls, 10);
    assert_eq!(
        scenario_rng.logical_state(),
        expected_scenario.logical_state()
    );
    assert_eq!(main_rng.logical_state(), main_before);
}

#[test]
fn gsi_04_02_clear_and_unknown_fill_zero_with_equal_scenario_bounds() {
    for fill in ["Clear", "unknown"] {
        let mut map = make_map(Vec::new(), Vec::new(), Vec::new());
        map.header.width = 3;
        map.header.height = 2;
        map.header.fill = fill.to_string();

        let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
        let mut forbidden_main = || panic!("Fill must not draw Main");
        let mut selector = cache.begin_load(&mut forbidden_main);
        let mut scenario_rng = SimRng::new(0x1234_5678);
        let scenario_before = scenario_rng.logical_state();
        let mut scenario_calls = 0usize;
        let mut scenario_fill_ranged = |low, high| {
            scenario_calls += 1;
            assert_eq!((low, high), (0, 0));
            scenario_rng.next_range_u32_inclusive(low, high)
        };
        let cells = materialize_map_load_cells(
            &map,
            None,
            &mut selector,
            &mut scenario_fill_ranged,
            &SharedCellDummy::fresh(),
        );

        assert_eq!(cells.len(), 10);
        assert!(
            cells
                .iter()
                .all(|cell| { cell.tile_index == 0 && cell.sub_tile == 0 && cell.z == 0 })
        );
        assert_eq!(scenario_calls, 10);
        assert_eq!(scenario_rng.logical_state(), scenario_before);
        assert_eq!(selector.map_fill_scenario_advance_count(), 0);
        assert_eq!(selector.raw_draw_count(), 0);
    }
}

/// On a Size one cell wide the load's fill walk (0x004ACF81..0x004ACFD6)
/// ends at (2, 1), where `Next @ 0x00578290` finds no cell: one Scenario draw
/// fills (1, 1), and the rest of the allocated diagonal keeps the CellClass
/// constructor's tile 0xFFFF and level 0.
#[test]
fn a_one_cell_wide_load_draws_once_and_fills_only_its_first_cell() {
    let mut map = make_map(Vec::new(), Vec::new(), Vec::new());
    map.header.width = 1;
    map.header.height = 3;
    map.header.level = 2;
    let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let mut forbidden_main = || panic!("Fill must not draw Main");
    let mut selector = cache.begin_load(&mut forbidden_main);
    let mut draws = 0;
    let mut fill = |_low, _high| {
        draws += 1;
        7
    };

    let cells = materialize_map_load_cells(
        &map,
        None,
        &mut selector,
        &mut fill,
        &SharedCellDummy::fresh(),
    );

    let cells: Vec<_> = cells
        .iter()
        .map(|cell| ((cell.rx, cell.ry), cell.tile_index, cell.z))
        .collect();
    assert_eq!(
        cells,
        vec![((1, 1), 7, 2), ((2, 2), 0xFFFF, 0), ((3, 3), 0xFFFF, 0)]
    );
    assert_eq!(draws, 1);
}

#[test]
fn gsi_04_02_production_build_prefills_before_selector_and_skips_outside_slots() {
    let mut map = make_map(
        vec![MapCell {
            legacy_ice_byte: 0,
            rx: 2,
            ry: 2,
            tile_index: theater::NO_TILE,
            sub_tile: 9,
            z: 4,
        }],
        Vec::new(),
        Vec::new(),
    );
    map.header.width = 3;
    map.header.height = 2;
    map.header.fill = "Water".to_string();
    let mut theater = synthetic_theater_from_ini(
        b"[TileSet0000]\nTilesInSet=64\nFileName=ground\nSetName=Ground\n",
    );
    theater.rmg_tiles.clear_tile = Some(0);
    // This theater resolves WaterSet 1; Fill reads no theater base.
    theater.rmg_tiles.water_set = Some(1);

    let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let seed = 0xCAFE_BABE;
    let mut scenario_rng = SimRng::new(seed);
    let mut expected_scenario = scenario_rng.clone();
    let expected_first = expected_scenario.next_range_u32_inclusive(0, 3) as i32;
    for _ in 1..10 {
        let _ = expected_scenario.next_range_u32_inclusive(0, 3);
    }
    let mut scenario_fill_ranged = |low, high| scenario_rng.next_range_u32_inclusive(low, high);
    let mut main_rng = SimRng::new(seed);
    let main_before = main_rng.logical_state();
    let mut main_draw = || main_rng.next_u32();
    let main_draw_count;
    {
        let mut selector = cache.begin_load(&mut main_draw);
        let grid = ResolvedTerrainGrid::build_with_variant_selector(
            &map,
            Some(&theater),
            None,
            None,
            None,
            None,
            false,
            0,
            &mut scenario_fill_ranged,
            &mut selector,
        );

        let first = grid.cell(1, 3).expect("allocated first diamond cell");
        assert_eq!(first.source_tile_index, expected_first);
        assert_eq!(first.final_tile_index, expected_first);
        assert!(!first.filled_clear);

        let explicit = grid.cell(2, 2).expect("explicit overwrite cell");
        assert_eq!(explicit.source_tile_index, theater::NO_TILE);
        assert_eq!(explicit.final_sub_tile, 9);
        assert_eq!(explicit.level, 4);
        assert_eq!(grid.presentation_tile(explicit), (0, 0));

        assert_eq!(grid.iter().count(), 10);
        assert!(grid.cell(0, 0).is_none());
        assert_eq!(
            crate::sim::cell_rect::get_cellclass_fallback(Some(&grid), 0, 0).dummy_snapshot(),
            Some(SharedCellDummySnapshot {
                coord: (0, 0),
                level: 0,
                slope_type: 0,
                bridge_flags_0x1180: 0,
            })
        );
        let path_grid = crate::sim::pathfinding::PathGrid::from_resolved_terrain(&grid);
        assert!(!path_grid.is_walkable(0, 0));
        assert_eq!(selector.map_fill_scenario_advance_count(), 10);
        assert!(selector.generated_table());
        assert!(selector.raw_draw_count() > 0);
        main_draw_count = selector.raw_draw_count();
    }
    assert_eq!(
        scenario_rng.logical_state(),
        expected_scenario.logical_state()
    );
    let mut expected_main = SimRng::new(seed);
    for _ in 0..main_draw_count {
        let _ = expected_main.next_u32();
    }
    assert_eq!(main_rng.logical_state(), expected_main.logical_state());
    assert_ne!(main_rng.logical_state(), main_before);
}
