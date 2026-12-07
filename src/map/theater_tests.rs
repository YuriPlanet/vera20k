//! Tests for theater INI parsing and tileset lookups.
//!
//! Extracted from theater.rs to stay under the 400-line limit.

use super::*;
use crate::util::ini_roots::IniRoots;

/// The retail (YR profile) theater INI name, e.g. `snowmd.ini`.
fn stock_theater_ini(theater_name: &str) -> String {
    IniRoots::default().theater_ini(theater_def(theater_name).unwrap().control_name)
}

#[test]
fn gsi_02_11_positive_subtile_wrap_preserves_requested_identity_boundary() {
    assert_eq!(wrapped_subtile_index(0, 2, 3), Some(0));
    assert_eq!(wrapped_subtile_index(9, 2, 3), Some(3));
    assert_eq!(wrapped_subtile_index(u8::MAX, 2, 3), Some(3));
    assert_eq!(wrapped_subtile_index(7, 0, 3), None);
}

fn native_general_corpus() -> &'static serde_json::Value {
    crate::test_fixture::json("tools/rules_oracle/theater_general_reader.json")
}

#[test]
fn active_retail_tile_shadow_route_is_dormant() {
    // CellClass::DrawTileShadow4802A0 tests tile+2E1 at4802E4. Constructor
    // 544880 clears it; ReadTheater545150 writes it at5464A6/546AF8 only
    // when the TileSet section reads ShadowCaster=true and ShadowTiles!=0.
    // These are theater-only inputs, not layered map/rules keys. Check the
    // physical files through the production reader, including every set.
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let corpus = native_general_corpus();
    let mut checked_sets = 0;
    for (name, _) in THEATER_DEFS {
        let theater = load_theater(&mut assets, name).expect("load stock theater");
        let expected = corpus["physical"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["file"].as_str() == Some(stock_theater_ini(name).as_str()))
            .expect("physical theater provenance");
        assert_eq!(
            crate::util::sha256::sha256_hex(&theater.ini_data),
            expected["sha256"].as_str().unwrap(),
            "{name}: active retail theater bytes"
        );
        for (ordinal, bounds) in theater.lookup.bounds().iter().enumerate() {
            assert!(
                (bounds.start..bounds.start + bounds.count)
                    .all(|tile| !theater.lookup.casts_tile_shadow(tile)),
                "{name}/TileSet{ordinal:04}: requires native tile-shadow support"
            );
            checked_sets += 1;
        }

        // 545214..54524D binds this literal resource, not RAILBRDG.ext.
        // 547230 selects frames0..13. CC_Draw_Shape4AEE60..4AEE88 forwards
        // that index unchanged to69E7E0/69E740, even with flags4601.
        let raw = assets
            .get_ref("C_SHADOW.SHP")
            .expect("stock tile-shadow SHP");
        assert_eq!(
            crate::util::sha256::sha256_hex(raw),
            "58014f556049705ce2a45454e8bc01f15b8988188d660fcccd30a0d02e04717b",
            "{name}: original tile-shadow artwork"
        );
        let shape = crate::assets::shp_file::ShpFile::from_bytes(raw).unwrap();
        assert_eq!(
            (shape.width, shape.height, shape.frames.len()),
            (180, 150, 28)
        );
        assert!(
            shape.frames[..14]
                .iter()
                .all(|frame| { frame.frame_width == 0 && frame.frame_height == 0 })
        );
        assert!(
            shape.frames[14..]
                .iter()
                .any(|frame| { frame.frame_width != 0 && frame.frame_height != 0 })
        );
    }
    assert_eq!(checked_sets, 565, "all six active theater registries");
}

#[test]
fn selected_retail_temperate_rmg_roles_reach_tile_ids() {
    use crate::map::rmg::tiles::TileIds;
    use crate::util::sha256::sha256_hex;

    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let theater = load_theater(&mut assets, "TEMPERATE").expect("load retail temperate theater");
    let corpus = native_general_corpus();
    let physical = corpus["physical"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["file"] == "temperatmd.ini")
        .expect("checked native physical temperate input");
    assert_eq!(
        sha256_hex(&theater.ini_data),
        physical["sha256"].as_str().unwrap()
    );

    // Reader/default/ordinal correctness is independently compared with native
    // execution by general_helpers_match_original_reader_and_signed_repair_keys
    // and general_roles_match_original_ordinal_publication below. This assertion
    // covers production loading/publication, without another key parser.
    let ini = IniFile::from_bytes(&theater.ini_data).expect("selected theater INI");
    let expected = resolve_rmg_tile_keys(
        &theater.lookup,
        ini.section("General"),
        theater.slope_set_pieces,
    );
    assert_eq!(
        theater.rmg_tiles, expected,
        "loader publishes every RMG role"
    );
    let mut loaded_ids = TileIds::resolve(&theater);
    // Canonical cliff ranges come from the theater, not these RMG keys. The
    // predicates have separate tests; this is only the RMG projection boundary.
    loaded_ids.cliffs = TheaterCliffRanges::default();
    assert_eq!(loaded_ids, TileIds::from_keys(&expected));
}

#[test]
fn general_helpers_match_original_reader_and_signed_repair_keys() {
    use crate::map::bridge_rim_tiles::HighBridgeRimTiles;
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let corpus = native_general_corpus();
        for case in corpus["cases"]
            .as_array()
            .unwrap()
            .iter()
            .chain(corpus["physical"].as_array().unwrap())
        {
            let name = case["name"]
                .as_str()
                .or_else(|| case["file"].as_str())
                .unwrap();
            // Ares's `INIClass_Parse_Override` (`0x5260D9`) keeps only the later
            // of two equal keys; this control records the vanilla reader.
            if ares_way && matches!(name, "duplicate_key" | "duplicate_key_reversed") {
                continue;
            }
            let text = case["input_text"]
                .as_str()
                .or_else(|| case["general_text"].as_str())
                .unwrap();
            let ini = IniFile::from_bytes(text.as_bytes()).unwrap();
            let general = ini.section("General");
            for read in corpus["read_contract"].as_array().unwrap() {
                let key = read["key"].as_str().unwrap();
                let default = i32::try_from(read["default"].as_i64().unwrap()).unwrap();
                assert_eq!(
                    i64::from(general.map_or(default, |section| section.read_int(key, default))),
                    case["values"][key].as_i64().unwrap(),
                    "{name}: original General/{key} at {}",
                    read["call"]
                );
            }
            for key in [
                "BridgeSet",
                "WoodBridgeSet",
                "SlopeSetPieces",
                "SlopeSetPieces2",
                "Tunnels",
                "TrackTunnels",
                "DirtTunnels",
                "DirtTrackTunnels",
                "BridgeMiddle1",
                "BridgeMiddle2",
            ] {
                assert_eq!(
                    read_general_u16(general, key),
                    u16::try_from(case["values"][key].as_i64().unwrap()).ok(),
                    "{name}: bounded {key} ordinal"
                );
            }
            let rim = HighBridgeRimTiles::from_ini(0, text.as_bytes());
            let signed_pieces = [
                rim.top_left,
                rim.bottom_right,
                rim.top_right,
                rim.bottom_left,
                rim.middle,
            ]
            .concat();
            // Oversized/negative repair identities must survive the signed read.
            for (index, key) in [
                "BridgeTopLeft1",
                "BridgeTopLeft2",
                "BridgeBottomRight1",
                "BridgeBottomRight2",
                "BridgeTopRight1",
                "BridgeTopRight2",
                "BridgeBottomLeft1",
                "BridgeBottomLeft2",
                "BridgeMiddle1",
                "BridgeMiddle2",
            ]
            .iter()
            .enumerate()
            {
                let native = case["values"][key].as_i64().unwrap();
                assert_eq!(
                    i64::from(signed_pieces[index]),
                    native,
                    "{name}: signed {key}"
                );
            }
        }
    }
}

#[test]
fn general_roles_match_original_ordinal_publication() {
    let corpus = native_general_corpus();
    for case in corpus["projection_cases"].as_array().unwrap() {
        let native = &case["ordinal_projection"];
        let ordinal = native["supplied_ordinal"].as_u64().unwrap() as usize;
        let Ok(base) = u16::try_from(native["supplied_cumulative_base"].as_i64().unwrap()) else {
            // The corpus also records native DWORD widths beyond the loader's
            // checked u16 capacity; those are not representable tile fixtures.
            continue;
        };
        let ini = IniFile::from_bytes(case["input_text"].as_str().unwrap().as_bytes()).unwrap();
        let general = ini.section("General");
        let mut lookup = parse_tileset_ini(b"", "tem").unwrap();
        lookup.tileset_bounds = vec![TilesetBounds { start: 0, count: 0 }; ordinal + 1];
        lookup.tileset_bounds[ordinal].start = base;
        let cliffs = resolve_cliff_ranges(
            &lookup,
            general,
            read_general_u16(general, "BridgeSet"),
            read_general_u16(general, "WoodBridgeSet"),
        );
        let rmg = resolve_rmg_tile_keys(
            &lookup,
            general,
            read_general_u16(general, "SlopeSetPieces"),
        );
        for (key, actual) in [
            ("BridgeSet", cliffs.bridge_set),
            ("WoodBridgeSet", cliffs.wood_bridge_set),
            ("CliffSet", cliffs.cliff_set),
            ("CliffRamps", cliffs.cliff_ramps),
            ("WaterCliffs", cliffs.water_cliffs),
            ("DestroyableCliffs", cliffs.destroyable_cliffs),
            ("WaterCaves", cliffs.water_caves),
            ("WaterfallEast", cliffs.waterfall_east),
            ("WaterfallWest", cliffs.waterfall_west),
            ("WaterfallNorth", cliffs.waterfall_north),
            ("WaterfallSouth", cliffs.waterfall_south),
            ("ClearTile", rmg.clear_tile),
            ("RampBase", rmg.ramp_base),
            ("RampSmooth", rmg.ramp_smooth),
            ("SlopeSetPieces", rmg.slope_set_pieces),
            ("RoughTile", rmg.rough_tile),
            ("SandTile", rmg.sand_tile),
            ("GreenTile", rmg.green_tile),
            ("ClearToRoughLat", rmg.clear_to_rough_lat),
            ("ClearToSandLat", rmg.clear_to_sand_lat),
            ("ClearToGreenLat", rmg.clear_to_green_lat),
            ("ClearToPaveLat", rmg.clear_to_pave_lat),
            ("PaveTile", rmg.pave_tile),
            ("WaterSet", rmg.water_set),
            ("ShorePieces", rmg.shore_pieces),
            ("WaterBridge", rmg.water_bridge),
            ("MiscPaveTile", rmg.misc_pave_tile),
            ("PavedRoads", rmg.paved_roads),
            ("PavedRoadEnds", rmg.paved_road_ends),
            ("Medians", rmg.medians),
        ] {
            let read_ordinal = case["values"][key].as_i64().unwrap();
            if read_ordinal >= 0 && read_ordinal < ordinal as i64 {
                // Each native control executes one loop ordinal, not earlier
                // rows. Those other rows have no supplied cumulative bases.
                continue;
            }
            assert_eq!(
                actual,
                u16::try_from(native["values"][key].as_i64().unwrap()).ok(),
                "{}: {key}",
                case["name"]
            );
        }
    }
}

#[test]
fn gsi_04_03a_special_terrain_ranges_match_half_open_boundaries() {
    let ranges = TheaterCliffRanges {
        cliff_set: Some(100),
        cliff_ramps: Some(200),
        water_cliffs: Some(300),
        destroyable_cliffs: Some(400),
        water_caves: Some(500),
        ..TheaterCliffRanges::default()
    };

    assert!(ranges.is_special_terrain_tile(100, 0));
    assert!(ranges.is_special_terrain_tile(139, 0));
    assert!(!ranges.is_special_terrain_tile(140, 0));
    assert!(ranges.is_special_terrain_tile(219, 0));
    assert!(!ranges.is_special_terrain_tile(220, 0));
    assert!(ranges.is_special_terrain_tile(327, 0));
    assert!(!ranges.is_special_terrain_tile(328, 0));
    assert!(ranges.is_special_terrain_tile(401, 0));
    assert!(!ranges.is_special_terrain_tile(402, 0));
    assert!(ranges.is_special_terrain_tile(503, 0));
    assert!(!ranges.is_special_terrain_tile(504, 0));
}

#[test]
fn gsi_04_03a_waterfall_endpoints_use_iso_subtile_not_slope() {
    let ranges = TheaterCliffRanges {
        waterfall_east: Some(10),
        waterfall_west: Some(20),
        waterfall_south: Some(30),
        waterfall_north: Some(40),
        ..TheaterCliffRanges::default()
    };

    assert!(!ranges.is_special_terrain_tile(10, 0));
    assert!(!ranges.is_special_terrain_tile(10, 4));
    assert!(ranges.is_special_terrain_tile(10, 1));
    assert!(ranges.is_special_terrain_tile(11, 0));
    assert!(ranges.is_special_terrain_tile(12, 4));
    assert!(!ranges.is_special_terrain_tile(23, 3));
    assert!(ranges.is_special_terrain_tile(23, 2));
    assert!(!ranges.is_special_terrain_tile(30, 1));
    assert!(ranges.is_special_terrain_tile(30, 2));
    assert!(!ranges.is_special_terrain_tile(43, 2));
    assert!(ranges.is_special_terrain_tile(43, 1));
}
