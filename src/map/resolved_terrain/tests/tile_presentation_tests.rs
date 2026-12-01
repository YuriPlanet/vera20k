//! TMP tile catalog and presentation: the native TMP catalog, projectile
//! levels, Clear fallback and selector calls, no-tile and repair tiles,
//! final-LAT tiberium, height in pixels and sparse or out-of-range subtiles.

use super::*;

#[test]
fn gsi_02_11_positive_registry_oor_uses_clear_and_invokes_selector() {
    let map = make_map(
        vec![MapCell {
            legacy_ice_byte: 0,
            rx: 1,
            ry: 4,
            tile_index: 1,
            sub_tile: 7,
            z: 2,
        }],
        Vec::new(),
        Vec::new(),
    );
    let theater = synthetic_theater_from_ini(
        b"[General]\nClearTile=0\n[TileSet0000]\nTilesInSet=1\nFileName=clear\nSetName=Clear\n",
    );
    assert_eq!(theater.lookup.len(), 1);
    assert_eq!(theater.lookup.total_file_count(0), 1);

    let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let mut draws = 0u32;
    let mut raw_draw = || {
        let value = draws;
        draws = draws.wrapping_add(1);
        value
    };
    let mut scenario_fill_ranged = |_low, _high| 0;
    {
        let mut selector = cache.begin_load(&mut raw_draw);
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
        let cell = grid.cell(1, 4).expect("positive out-of-range cell");
        assert_eq!(cell.final_tile_index, 1);
        assert_eq!(cell.final_sub_tile, 7);
        assert_eq!(grid.presentation_tile(cell), (0, 0));
        assert_eq!(cell.variant, 0);
        assert!(selector.generated_table());
        assert!(selector.raw_draw_count() > 0);
    }
    assert!(draws > 0);
}

#[test]
fn no_tile_presentation_uses_theater_clear_tile_without_rewriting_semantics() {
    let ini = b"[TileSet0000]\n\
                TilesInSet=37\n\
                FileName=plain\n\
                SetName=Plain\n\
                \n\
                [TileSet0001]\n\
                TilesInSet=1\n\
                FileName=clear\n\
                SetName=Clear\n";
    let mut theater_data = synthetic_theater_from_ini(ini);
    theater_data.rmg_tiles.clear_tile = Some(37);
    let map = make_map(
        vec![MapCell {
            legacy_ice_byte: 0,
            rx: 1,
            ry: 0,
            tile_index: theater::NO_TILE,
            sub_tile: 7,
            z: 3,
        }],
        Vec::new(),
        Vec::new(),
    );

    let grid = ResolvedTerrainGrid::build(&map, Some(&theater_data), None, None, None, false, 0);
    let sentinel = grid.cell(1, 0).expect("sentinel cell");

    assert_eq!(sentinel.final_tile_index, theater::NO_TILE);
    assert_eq!(sentinel.final_sub_tile, 7);
    assert_eq!(sentinel.level, 3);
    assert_eq!(grid.presentation_tile(sentinel), (37, 0));

    let presentation = crate::map::terrain::build_terrain_grid_from_resolved(&grid, None);
    let rendered = presentation
        .cells
        .iter()
        .find(|cell| (cell.rx, cell.ry) == (1, 0))
        .expect("sentinel reaches presentation grid");
    assert_eq!(rendered.tile_id, 37);
    assert_eq!(rendered.sub_tile, 0);
    assert_eq!(rendered.z, 3);

    let used = crate::map::theater::collect_used_tiles(
        &presentation
            .cells
            .iter()
            .map(|cell| (cell.tile_id as i32, cell.sub_tile))
            .collect::<Vec<_>>(),
    );
    assert!(used.contains(&TileKey {
        tile_id: 37,
        sub_tile: 0,
        variant: 0,
    }));
}

#[test]
fn wood_bridge_repair_tile_uses_first_16_tiles_of_wood_bridge_set() {
    let theater = synthetic_theater_with_wood_bridge_set();
    let map = make_map(
        vec![
            MapCell {
                legacy_ice_byte: 0,
                rx: 0,
                ry: 0,
                tile_index: 9,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 1,
                ry: 0,
                tile_index: 10,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 2,
                ry: 0,
                tile_index: 25,
                sub_tile: 0,
                z: 0,
            },
            MapCell {
                legacy_ice_byte: 0,
                rx: 3,
                ry: 0,
                tile_index: 26,
                sub_tile: 0,
                z: 0,
            },
        ],
        Vec::new(),
        Vec::new(),
    );

    let grid = ResolvedTerrainGrid::build(&map, Some(&theater), None, None, None, false, 0);

    assert!(!grid.cell(0, 0).unwrap().is_wood_bridge_repair_tile);
    assert!(grid.cell(1, 0).unwrap().is_wood_bridge_repair_tile);
    assert!(grid.cell(2, 0).unwrap().is_wood_bridge_repair_tile);
    assert!(!grid.cell(3, 0).unwrap().is_wood_bridge_repair_tile);
}

#[test]
fn gsi_04_03c_height_in_pixels_uses_signed_effective_height_formula() {
    for (relative_extra_y, expected) in [(0, 0), (-1, 0), (-15, 1), (-30, 2), (15, -1)] {
        assert_eq!(
            height_in_pixels_from_tmp(30, relative_extra_y),
            Some(expected),
            "relative extra-Y {relative_extra_y}"
        );
    }
}

#[test]
fn gsi_04_04_sparse_and_positive_oob_subtiles_clear_cell_land_and_slope() {
    let rock = TmpTile {
        height: 7,
        terrain_type: 7,
        ramp_type: 3,
        radar_left: [1, 2, 3],
        radar_right: [4, 5, 6],
        pixels: Vec::new(),
        depth: Vec::new(),
        pixel_width: 60,
        pixel_height: 30,
        relative_extra_y: -30,
        offset_x: -4,
        offset_y: -5,
        has_damaged_data: false,
    };
    let tmp = TmpFile {
        template_width: 2,
        template_height: 1,
        tile_width: 60,
        tile_height: 45,
        tiles: vec![Some(rock), None],
    };

    for sub_tile in [1, 2] {
        let mut metadata = TileMetadata {
            land_type: LandType::Road.as_index(),
            ..TileMetadata::default()
        };
        merge_tmp_file_metadata(&mut metadata, &tmp, sub_tile, None);

        assert_eq!(metadata.subtile_entry_valid, Some(false));
        assert_eq!(metadata.land_type, LandType::Clear.as_index());
        assert_eq!(metadata.slope_type, 0);
        assert!(!metadata.has_ramp);
        assert_eq!(
            metadata.height_in_pixels, 1,
            "header fallback remains Cell-owned for subtile {sub_tile}"
        );
    }
}

#[test]
fn gsi_04_03c_pristine_owns_height_in_pixels_across_selected_presentation() {
    let pristine = TmpFile {
        template_width: 1,
        template_height: 1,
        tile_width: 60,
        tile_height: 30,
        tiles: vec![Some(TmpTile {
            height: 2,
            terrain_type: 1,
            ramp_type: 1,
            radar_left: [1, 2, 3],
            radar_right: [4, 5, 6],
            pixels: Vec::new(),
            depth: Vec::new(),
            pixel_width: 60,
            pixel_height: 30,
            relative_extra_y: 0,
            offset_x: -3,
            offset_y: -4,
            has_damaged_data: false,
        })],
    };
    let divergent_selected = TmpFile {
        template_width: 2,
        template_height: 1,
        tile_width: 60,
        tile_height: 30,
        tiles: vec![
            Some(TmpTile {
                height: 7,
                terrain_type: 7,
                ramp_type: 3,
                radar_left: [101, 102, 103],
                radar_right: [104, 105, 106],
                pixels: Vec::new(),
                depth: Vec::new(),
                pixel_width: 64,
                pixel_height: 35,
                relative_extra_y: -30,
                offset_x: -8,
                offset_y: -9,
                has_damaged_data: true,
            }),
            None,
        ],
    };
    let mut metadata = TileMetadata::default();
    merge_tmp_file_metadata(&mut metadata, &pristine, 0, None);
    let pristine_metadata = metadata.clone();
    let mut selected_metadata = TileMetadata::default();
    merge_tmp_file_metadata(&mut selected_metadata, &divergent_selected, 0, None);
    assert_ne!(
        selected_metadata.raw_land_type,
        pristine_metadata.raw_land_type
    );
    assert_ne!(selected_metadata.slope_type, pristine_metadata.slope_type);
    assert_ne!(
        selected_metadata.template_height,
        pristine_metadata.template_height
    );
    assert_ne!(
        selected_metadata.has_damaged_data,
        pristine_metadata.has_damaged_data
    );
    assert_eq!(pristine_metadata.height_in_pixels, 0);
    assert_eq!(selected_metadata.height_in_pixels, 2);

    apply_selected_presentation_metadata(&mut metadata, &selected_metadata);

    assert_eq!(metadata.raw_land_type, pristine_metadata.raw_land_type);
    assert_eq!(metadata.land_type, pristine_metadata.land_type);
    assert_eq!(metadata.slope_type, pristine_metadata.slope_type);
    assert_eq!(metadata.template_height, pristine_metadata.template_height);
    assert_eq!(
        metadata.height_in_pixels,
        pristine_metadata.height_in_pixels
    );
    assert_eq!(
        metadata.template_width_cells,
        pristine_metadata.template_width_cells
    );
    assert_eq!(
        metadata.has_damaged_data,
        pristine_metadata.has_damaged_data
    );
    assert_eq!(metadata.radar_left, [101, 102, 103]);
    assert_eq!(metadata.radar_right, [104, 105, 106]);
    assert_eq!(metadata.render_offset_x, -8);
    assert_eq!(metadata.render_offset_y, -9);

    let sparse_suffix = TmpFile {
        template_width: 2,
        template_height: 1,
        tile_width: 60,
        tile_height: 30,
        tiles: vec![None, None],
    };
    let mut sparse_selected_metadata = TileMetadata::default();
    merge_tmp_file_metadata(&mut sparse_selected_metadata, &sparse_suffix, 0, None);
    let mut sparse_result = pristine_metadata.clone();
    apply_selected_presentation_metadata(&mut sparse_result, &sparse_selected_metadata);
    assert_eq!(sparse_result.raw_land_type, pristine_metadata.raw_land_type);
    assert_eq!(sparse_result.slope_type, pristine_metadata.slope_type);
    assert_eq!(
        sparse_result.template_height,
        pristine_metadata.template_height
    );
    assert_eq!(
        sparse_result.height_in_pixels,
        pristine_metadata.height_in_pixels
    );
    assert_eq!(
        sparse_result.has_damaged_data,
        pristine_metadata.has_damaged_data
    );
    assert_eq!(sparse_result.radar_left, [0, 0, 0]);
    assert_eq!(sparse_result.radar_right, [0, 0, 0]);
    assert_eq!(sparse_result.render_offset_x, 0);
    assert_eq!(sparse_result.render_offset_y, 0);
}

#[test]
fn gsi_02_11_damaged_tmp_cell_bypasses_selector_without_table_generation() {
    let mut metadata = TileMetadata::default();
    let damaged_tile = TmpTile {
        height: 0,
        terrain_type: 0,
        ramp_type: 0,
        radar_left: [0, 0, 0],
        radar_right: [0, 0, 0],
        pixels: Vec::new(),
        depth: Vec::new(),
        pixel_width: 60,
        pixel_height: 30,
        relative_extra_y: 0,
        offset_x: 0,
        offset_y: 0,
        has_damaged_data: true,
    };
    merge_tmp_metadata(&mut metadata, &damaged_tile);
    assert!(metadata.has_damaged_data);

    let mut cache = crate::map::tile_variant_selector::TileVariantSelectorCache::default();
    let mut draws = 0usize;
    let mut raw_draw = || {
        draws += 1;
        0
    };
    let mut variant = 0u8;
    {
        let mut selector = cache.begin_load(&mut raw_draw);
        if ordinary_variant_selection_enabled(8, false, metadata.has_damaged_data) {
            variant = selector.select_variant(4, 4, 0, 1, 1, 8);
        }
        assert!(!selector.generated_table());
        assert_eq!(selector.raw_draw_count(), 0);
    }
    assert_eq!(variant, 0);
    assert_eq!(draws, 0);
    assert!(!cache.is_initialized());
}
