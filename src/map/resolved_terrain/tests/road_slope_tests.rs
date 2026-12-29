use super::*;
use crate::map::retail_asset_fixes::parse_terrain_tmp;
use crate::map::rmg::phases::shore::TileBlocks;
use crate::map::rmg::theater_blocks::TheaterTileBlocks;
use crate::util::lepton::ground_height_leptons;

#[test]
fn replacement_roads_keep_their_authored_slope() {
    for (name, slope) in [("Prslpe02.ubn", 1), ("Prslpe04.ubn", 3)] {
        let mut bytes = gsi_04_02_last_tiles_tmp_bytes(11, [0; 3], [0; 3]);
        bytes[20 + 42] = slope;
        let tmp = parse_terrain_tmp(name, &bytes, false).unwrap();
        assert_eq!(tmp.tiles[0].as_ref().unwrap().ramp_type, slope);
        assert!(parse_terrain_tmp(name, &bytes[..16], false).is_err());
    }
}

#[test]
#[ignore = "requires RA2_DIR and VERA20K_DOWNTOWN_MAP"]
fn downtown_roads_follow_the_pavement_across_cell_boundaries() {
    let root = PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let path = PathBuf::from(std::env::var_os("VERA20K_DOWNTOWN_MAP").unwrap());
    let map = crate::map::map_file::load_from_path(&path).unwrap();
    let mut assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    let td = theater::load_theater(&mut assets, &map.header.theater).unwrap();
    let rules = TerrainRules::default();
    let grid =
        ResolvedTerrainGrid::build(&map, Some(&td), Some(&assets), Some(&rules), None, true, 0);
    let catalog = BridgeRecalcCatalog::for_tiles(&td, &assets, &rules, true, 0, 535..=538);
    let blocks = TheaterTileBlocks::build(&td.lookup, |name| {
        if name.to_ascii_lowercase().starts_with("prslpe") {
            assets.get_ref(name)
        } else {
            None
        }
    });

    // Initial load, later cell recalculation and generated maps must agree.
    for (id, slope) in [(535, 1), (536, 2), (537, 3), (538, 4)] {
        for sub in 0..3 {
            let resident = catalog.metadata(id, sub).unwrap().unwrap();
            assert_eq!(resident.slope_type, slope);
            assert_eq!(
                blocks.block(id).unwrap().subtiles[sub as usize]
                    .unwrap()
                    .slope,
                slope
            );
        }
        let mut count = 0;
        for cell in map.cells.iter().filter(|cell| cell.tile_index == id) {
            assert_eq!(grid.cell(cell.rx, cell.ry).unwrap().slope_type, slope);
            count += 1;
        }
        assert_eq!(count, 84);
    }
    let height = |x, y, local_y| {
        let cell = grid.cell(x, y).unwrap();
        ground_height_leptons(cell.level, cell.slope_type, 128, local_y).unwrap()
    };
    for x in 88..=95 {
        assert_eq!(height(x, 102, 0), 728);
        assert_eq!(height(x, 102, 128), 676);
        assert_eq!(height(x, 102, 255), 624);
        assert_eq!(height(x, 103, 0), 624);
    }
}

/// Original ground (`TerrainRules::original_ground`) keeps the slopes the two
/// New Urban roads have in their files, at load and in later recalculations.
#[test]
fn original_ground_keeps_the_new_urban_road_slopes() {
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let td = theater::load_theater(&mut assets, "NEWURBAN").unwrap();
    for original in [false, true] {
        let mut rules = TerrainRules::default();
        rules.set_original_ground_for_test(original);
        let catalog = BridgeRecalcCatalog::for_tiles(&td, &assets, &rules, true, 0, 535..=538);
        let slopes = if original { [1, 1, 3, 3] } else { [1, 2, 3, 4] };
        for (id, slope) in (535..).zip(slopes) {
            for sub_tile in 0..3 {
                let key = TileKey {
                    tile_id: id,
                    sub_tile,
                    variant: 0,
                };
                let loaded = super::super::build::load_tile_metadata(
                    Some(&td),
                    Some(&assets),
                    Some(&rules),
                    key,
                );
                assert_eq!(loaded.slope_type, slope, "{id}");
                let resident = catalog.metadata(id.into(), sub_tile).unwrap().unwrap();
                assert_eq!(resident.slope_type, slope, "{id}");
            }
        }
    }
}
