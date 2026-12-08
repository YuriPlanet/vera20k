//! The tests of `rules::building_rubble` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::assets::asset_manager::AssetManager;
use crate::rules::building_rubble::*;
use crate::rules::ruleset::RuleSet;

#[test]
fn rubble_needs_more_than_three_body_frames() {
    assert_eq!(rubble_body_frame(7), None, "7/2 = 3");
    assert_eq!(rubble_body_frame(8), Some(3));
    assert_eq!(rubble_body_frame(9), Some(3), "odd counts halve down");
    assert_eq!(
        rubble_body_frame(-9),
        None,
        "a negative word halves toward zero"
    );
}

/// The production readers on retail `rulesmd.ini`/`artmd.ini`: the
/// building flag, and the overlay AfterDestruction stamps by index.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_leave_rubble_and_rubble_overlay_index() {
    let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    for (id, leave) in [
        ("CAOUTP", true),
        ("CAWASH01", true),
        ("YAPPPT", false), // LeaveRubble=false
        ("GAPOWR", false), // unset: the constructor's false
    ] {
        assert_eq!(rules.object(id).unwrap().leave_rubble, leave, "{id}");
    }
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, Some(&art_ini));
    // AfterDestruction's literal `MOV [ESI+0x44],0xEF` (`0x0044202C`).
    let rubble = 0xEF;
    assert_eq!(registry.name(rubble), Some("RUBBLE_OVERLAY"));
    assert!(registry.flags(rubble).unwrap().is_rubble);
}

/// Bound from the retail archives: a civilian building's own image
/// carries the rubble frame, and a non-LeaveRubble type binds nothing.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_rubble_art_binds_from_the_theater_image() {
    let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    let catalog = RubbleAssetCatalog::bind(&rules, &assets, "tem", "TEMPERATE");
    // The fixture registers no theater archive, so CAWASH01 resolves to
    // its generic-letter image (8 raw frames).
    assert_eq!(
        catalog.art("CAWASH01"),
        Some(&RubbleArt {
            shp: "CGWASH01.SHP".into(),
            body_frame: RUBBLE_BODY_FRAME,
            shadow_frame: 7,
            picture: None,
        })
    );
    assert!(catalog.art("GAPOWR").is_none());
}
/// A `LeaveRubble` building whose art declares `Picture=` leaves rubble
/// by the picture's frame count, not its SHP's, and names the picture
/// (docs/en/picture-model-art.md).
#[test]
fn a_declared_body_picture_decides_rubble_by_its_frames() {
    let root = std::env::temp_dir().join(format!("vera20k-rubble-picture-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut shp = vec![0_u8; 8];
    shp[6..8].copy_from_slice(&8_i16.to_le_bytes());
    for name in ["CAONE.SHP", "CGONE.SHP", "CATWO.SHP", "CGTWO.SHP"] {
        std::fs::write(root.join(name), &shp).unwrap();
    }
    let picture = |frames| crate::assets::picture_file::test_picture(4, 4, Some(frames));
    std::fs::write(root.join("one.png"), picture(8)).unwrap();
    std::fs::write(root.join("two.png"), picture(6)).unwrap();
    let assets = AssetManager::from_loose_root_for_test(&root);
    let ini = |text: &str| crate::rules::ini_parser::IniFile::from_str(text);
    let mut rules = RuleSet::from_ini(&ini("[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=CAONE\n1=CATWO\n\
         [CAONE]\nLeaveRubble=yes\n[CATWO]\nLeaveRubble=yes\n"))
    .unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&ini(
        "[CAONE]\nPicture=one.png\n[CATWO]\nPicture=two.png\n",
    )));
    let catalog = RubbleAssetCatalog::bind(&rules, &assets, "tem", "TEMPERATE");
    let _ = std::fs::remove_dir_all(&root);

    assert_eq!(
        catalog.art("CAONE"),
        Some(&RubbleArt {
            shp: "one.png".into(),
            body_frame: RUBBLE_BODY_FRAME,
            shadow_frame: 7,
            picture: Some(crate::rules::art_data::PictureDecl {
                file: "one.png".into(),
                size: None,
            }),
        })
    );
    assert!(
        catalog.art("CATWO").is_none(),
        "6/2 = 3 frames carry no rubble, though its SHP's 8 would"
    );
}

#[test]
fn shadow_material_does_not_change_the_existing_simulation_config_hash() {
    let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n0=RUIN\n",
    ))
    .unwrap();
    let mut art = RubbleArt {
        shp: "RUIN.SHP".into(),
        body_frame: 3,
        shadow_frame: 7,
        picture: None,
    };
    rules.set_building_rubble_art_for_test("RUIN", art.clone());
    let baseline = rules.simulation_config_hash();
    art.shadow_frame = 4096;
    rules.set_building_rubble_art_for_test("RUIN", art.clone());
    assert_eq!(
        rules.simulation_config_hash(),
        baseline,
        "presentation-only binding"
    );
    art.body_frame = 0;
    rules.set_building_rubble_art_for_test("RUIN", art);
    assert_ne!(
        rules.simulation_config_hash(),
        baseline,
        "existing rubble admission/material identity remains protected"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_cahse05_shadow_binding_matches_original_reader_and_selector() {
    let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let native =
        crate::test_fixture::json("tools/spatial_oracle/building_rubble_shadow_render.json");
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
    let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    rules.bind_building_rubble_assets(&assets, theater.extension, "TEMPERATE");
    let art = rules.building_rubble_art("CAHSE05").unwrap();
    assert_eq!(art.shp, "CTHSE05.SHP");
    let original = &native["rows"][0];
    assert_eq!(
        u64::from(art.shadow_frame),
        original["draws"][0]["frame"].as_u64().unwrap()
    );
    let loaded = native["inputs"]["building"]["layers"][0]["loads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|source| source["name"] == art.shp)
        .unwrap();
    assert_eq!(
        crate::util::sha256::sha256_hex(assets.get_ref(&art.shp).unwrap()),
        loaded["sha256"].as_str().unwrap()
    );
    let shp =
        crate::assets::shp_file::ShpFile::from_bytes(assets.get_ref(&art.shp).unwrap()).unwrap();
    let frame = &shp.frames[usize::from(art.shadow_frame)];
    assert_eq!(
        [
            frame.frame_x,
            frame.frame_y,
            frame.frame_width,
            frame.frame_height
        ],
        std::array::from_fn(|i| original["native_rect"][i].as_u64().unwrap() as u16)
    );
    let native_pixels: usize = native["shapes"][0]["mask_runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run[2].as_u64().unwrap() as usize)
        .sum();
    assert_eq!(
        frame.pixels.iter().filter(|&&pixel| pixel != 0).count(),
        native_pixels
    );
    assert!(
        rules.building_rubble_art("GAPOWR").is_none(),
        "native constructor LeaveRubble=false"
    );
    assert!(
        rules.building_rubble_art("CAOUTP").is_none(),
        "physical temperate image has no rubble frame"
    );
}
