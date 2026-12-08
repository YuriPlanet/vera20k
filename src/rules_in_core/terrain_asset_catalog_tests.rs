//! The tests of `rules::terrain_asset_catalog` that run against the engine (moved from
//! its inline `tests` module, which the rules crate cannot build).

use crate::assets::asset_manager::AssetManager;
use crate::assets::shp_file::ShpFile;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_asset_catalog::*;

#[test]
fn arctic_image_layers_keep_cached_art_latch_and_prior_shape() {
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    let directory = crate::map::source::test_support::TestDirectory::new("arctic-image-layers");
    for (name, color) in [
        ("FIRSTA.SHP", [10, 20, 30]),
        ("MISSA.SHP", [40, 50, 60]),
        ("PLAIN.SHP", [70, 80, 90]),
    ] {
        directory.write(name, &test_shp_with_radar_color(color));
    }
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let root = IniFile::from_str(
        "[InfantryTypes]\n0=SWAP\n1=OVERWRITE\n\
         [SWAP]\nImage=FIRST\nAlternateArcticArt=yes\n\
         [OVERWRITE]\nImage=FIRST\nAlternateArcticArt=yes\n\
         [TerrainTypes]\n0=CACHED\n1=UNCACHED\n2=PRESERVED\n\
         [CACHED]\nImage=FIRST\nAlternateArcticArt=yes\n\
         [UNCACHED]\nImage=MISS\nAlternateArcticArt=yes\n\
         [PRESERVED]\nImage=PLAIN\n",
    );
    let art = IniFile::from_str(
        "[FIRST]\nFoundation=2x2\n[FIRSTA]\nFoundation=3x3\n\
         [MISSA]\nFoundation=2x1\n[SECOND]\nVoxel=yes\n\
         [PLAIN]\nTheater=no\n[VOX]\nVoxel=yes\nTheater=yes\n",
    );
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        art,
        Default::default(),
        Default::default(),
    )
    .unwrap();
    let (mut rules, _, _, _) = owner
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::from_str(
                "[Map]\nTheater=SNOW\n[SWAP]\nImage=SECOND\n\
                           [OVERWRITE]\nImage=PLAIN\n[PRESERVED]\nImage=VOX\n",
            ),
        )
        .unwrap()
        .into_parts();
    rules.bind_terrain_assets(&assets, "SNO", TerrainAssetLoadPhase::Fresh);
    // Terrain71DF79 reuses a successful pre-prefix ART cache, but a
    // miss can find the new Arctic name. Voxel skips the parent's shape
    // clear5F963C, so the third type still reads its prior SHP header.
    let cached = rules
        .terrain_object_type_case_insensitive("CACHED")
        .unwrap();
    assert_eq!(cached.foundation, "2x2");
    assert_eq!(cached.radar_color, [10, 20, 30]);
    assert_eq!(rules.terrain_shape_filename("CACHED"), Some("FIRSTA.SHP"));
    assert_eq!(
        rules
            .terrain_object_type_case_insensitive("UNCACHED")
            .unwrap()
            .foundation,
        "2x1"
    );
    assert_eq!(
        rules
            .terrain_object_type_case_insensitive("PRESERVED")
            .unwrap()
            .radar_color,
        [70, 80, 90]
    );
    let swapped = rules.object("SWAP").unwrap();
    assert_eq!(swapped.image, "SECOND");
    // TechnoRead715820/715825 replaces the parent's shape with one
    // plain Image.SHP attempt even when Voxel skipped the parent load.
    assert_eq!(swapped.shp_image_loads().first().unwrap().image, "SECOND");
    assert_eq!(
        swapped
            .shp_image_loads()
            .first()
            .unwrap()
            .shp_names("SNO", "SNOW"),
        ["SECOND.SHP"]
    );
    // ObjectLoadSHP5F90A0's latch survives a later Image overwrite. The
    // name need not end in A, and a missing PLAIN.SHP would not undo it.
    assert_eq!(rules.object("OVERWRITE").unwrap().image, "PLAIN");
}

#[test]
fn terrain_image_reads_retain_flags_foundation_and_color_before_saved_shape_rebuild() {
    let directory = crate::map::source::test_support::TestDirectory::new("terrain-image-reads");
    for (name, color) in [
        ("ROOT.SHP", [10, 20, 30]),
        ("NOART.SHP", [90, 91, 92]),
        ("PLAIN.SHP", [40, 50, 60]),
        ("TARGET.TEM", [70, 80, 90]),
    ] {
        directory.write(name, &test_shp_with_radar_color(color));
    }
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let art = IniFile::from_str(
        "[ROOT]\nTheater=yes\nNewTheater=yes\nFoundation=2x2\n[PLAIN]\nTheater=no\nFoundation=3x2\n[TARGET]\nTheater=yes\nFoundation=1x1\n",
    );
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[TerrainTypes]\n0=TARGET\n[TARGET]\nImage=ROOT\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[TARGET]\nImage=NOART\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.bind_terrain_assets(&assets, "TEM", TerrainAssetLoadPhase::Fresh);
    let target = rules
        .terrain_object_type_case_insensitive("TARGET")
        .unwrap();
    assert_eq!(
        target.foundation, "2x2",
        "absent Image ART keeps the prior Foundation"
    );
    assert_eq!(
        target.radar_color, [0; 3],
        "Theater=true skips both available Image.SHP header colors"
    );
    assert_eq!(
        rules.terrain_shape_filename("TARGET"),
        Some("TARGET.TEM"),
        "missing Image ART preserves the prior Theater byte"
    );

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[TARGET]\nImage=PLAIN\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules.bind_terrain_assets(&assets, "TEM", TerrainAssetLoadPhase::Fresh);
    let target = rules
        .terrain_object_type_case_insensitive("TARGET")
        .unwrap();
    assert_eq!(
        target.foundation, "3x2",
        "type-ID art installation cannot overwrite the Image-selected read"
    );
    assert_eq!(target.radar_color, [40, 50, 60]);
    assert_eq!(
        rules.terrain_shape_filename("TARGET"),
        Some("PLAIN.SHP"),
        "explicit false clears Theater despite type-ID ART"
    );
    let fresh_hash = rules.simulation_config_hash();
    rules.bind_terrain_assets(&assets, "TEM", TerrainAssetLoadPhase::Saved);
    assert_eq!(
        rules.terrain_shape_filename("TARGET"),
        None,
        "native TypeLoad clears non-theater art without replaying ReadINI"
    );
    assert_eq!(
        rules
            .terrain_object_type_case_insensitive("TARGET")
            .unwrap()
            .radar_color,
        [40, 50, 60]
    );
    assert_eq!(
        rules.simulation_config_hash(),
        fresh_hash,
        "presentation residency does not change saved gameplay rules"
    );

    let mut saved = serde_json::to_value(&processed).unwrap();
    saved["native_type_construction_trace"]["registry_state"]["families"]["Terrain"][0]["terrain_type_read_state"]
        ["foundation"] = serde_json::json!(crate::rules::foundation::FOUNDATION_TABLE.len());
    let restored = serde_json::from_value(saved).unwrap();
    assert!(matches!(
        RuleSet::from_processed_rules(&restored),
        Err(crate::rules::error::RulesError::InvalidSavedState(_))
    ));
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_theater_spawner_keeps_own_shape_when_rules_image_changes() {
    // TerrainType InitTheater71DCD8..71DD3B replaces shape+A4 with
    // <stored type ID>.<theater>, independently of retained ImageFile.
    let Some(mut battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &IniFile::from_str("[TIBTRE01]\nImage=TREE01\n"),
    ) else {
        return;
    };
    let (_, mut assets) = crate::rules::retail_ini_fixture::retail_scenario_assets().unwrap();
    let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
    assert_eq!(
        ShpFile::frame_count_from_bytes(assets.get_ref("TREE01.TEM").unwrap()).unwrap(),
        2
    );
    let own_count =
        ShpFile::frame_count_from_bytes(assets.get_ref("TIBTRE01.TEM").unwrap()).unwrap();
    assert_eq!(own_count, 22);
    battle.rules.bind_terrain_assets(
        &assets,
        theater.extension,
        crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
    );
    assert_eq!(
        battle.rules.terrain_spawner_frame_count("TIBTRE01"),
        Some(own_count)
    );
}

#[test]
fn terrain_radar_color_matches_stock_tree_after_asset_bind() {
    let Some(mut battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_scenario_assets() else {
        return;
    };
    let theater =
        crate::map::theater::load_theater(&mut assets, "TEMPERATE").expect("stock Battle theater");

    battle.rules.bind_terrain_assets(
        &assets,
        theater.extension,
        crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
    );
    let tree = battle
        .rules
        .terrain_object_type_case_insensitive("TREE01")
        .expect("stock Battle registers TREE01");
    assert_eq!(tree.radar_color, [0, 192, 0]);
}

#[test]
fn terrain_radar_color_reloads_current_image_each_rules_pass() {
    let directory = crate::map::source::test_support::TestDirectory::new("terrain-radar-color");
    directory.write("ROOT.SHP", &test_shp_with_radar_color([10, 20, 30]));
    directory.write("MODE.SHP", &test_shp_with_radar_color([40, 50, 60]));
    let assets = AssetManager::from_loose_root_for_test(directory.path());

    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[TerrainTypes]\n0=RADAR_TEST\n[RADAR_TEST]\nImage=ROOT\n",
    ));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[RADAR_TEST]\nImage=MODE\nRadarColor=90,91,92\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[RADAR_TEST]\nRadarColor=invalid\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[RADAR_TEST]\nStrength=1\n"),
    );
    let processed = layers.process().expect("production rules passes");
    let mut rules = RuleSet::from_processed_rules(&processed).expect("typed Rules projection");
    rules.bind_terrain_assets(&assets, "tem", TerrainAssetLoadPhase::Fresh);
    assert_eq!(
        rules
            .terrain_object_type_case_insensitive("RADAR_TEST")
            .expect("registered terrain type")
            .radar_color,
        [40, 50, 60],
        "the later absent/invalid RadarColor reads use the successfully loaded current Image frame"
    );

    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[RADAR_TEST]\nRadarColor=70,80,90\n"),
    );
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[RADAR_TEST]\nImage=MISSING\n"),
    );
    let processed = layers.process().expect("extended production rules passes");
    let mut rules = RuleSet::from_processed_rules(&processed).expect("typed Rules projection");
    rules.bind_terrain_assets(&assets, "tem", TerrainAssetLoadPhase::Fresh);
    assert_eq!(
        rules
            .terrain_object_type_case_insensitive("RADAR_TEST")
            .expect("registered terrain type")
            .radar_color,
        [70, 80, 90],
        "a missing Image SHP skips GetColor and preserves the current RadarColor"
    );
}

/// VERA-only (docs/en/picture-model-art.md): a TerrainType whose image's
/// art declares `Picture=` takes the picture's frame count for the
/// spawner timer and its frame 0 mean colour for its radar colour; its
/// SHP is never opened.
#[test]
fn a_declared_terrain_picture_gives_frames_and_radar_color() {
    let directory = crate::map::source::test_support::TestDirectory::new("terrain-picture");
    directory.write("TREE.SHP", &test_shp_with_radar_color([10, 20, 30]));
    let frames = [[40u8, 50, 60, 255], [0, 0, 0, 255], [0, 0, 0, 255]].map(|pixel| pixel.repeat(4));
    directory.write(
        "tree.png",
        &crate::assets::picture_file::encode_frames(2, 2, &frames).unwrap(),
    );
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let processed = RulesLayerStack::new(IniFile::from_str(
        "[TerrainTypes]\n0=TREE\n[TREE]\nImage=TREE\nSpawnsTiberium=yes\nIsAnimated=yes\n",
    ))
    .process()
    .expect("production rules pass");
    let mut rules = RuleSet::from_processed_rules(&processed).expect("typed Rules projection");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str("[TREE]\nPicture=tree.png\n"),
    ));
    rules.bind_terrain_assets(&assets, "tem", TerrainAssetLoadPhase::Fresh);

    assert_eq!(rules.terrain_spawner_frame_count("TREE"), Some(3));
    assert_eq!(
        rules
            .terrain_object_type_case_insensitive("TREE")
            .unwrap()
            .radar_color,
        [40, 50, 60]
    );
}

fn test_shp_with_radar_color(color: [u8; 3]) -> Vec<u8> {
    let mut data = vec![0; 8 + 24 + 1];
    data[2..4].copy_from_slice(&1u16.to_le_bytes());
    data[4..6].copy_from_slice(&1u16.to_le_bytes());
    data[6..8].copy_from_slice(&1u16.to_le_bytes());
    data[8 + 4..8 + 6].copy_from_slice(&1u16.to_le_bytes());
    data[8 + 6..8 + 8].copy_from_slice(&1u16.to_le_bytes());
    data[8 + 12..8 + 15].copy_from_slice(&color);
    data[8 + 20..8 + 24].copy_from_slice(&32u32.to_le_bytes());
    data[32] = 1;
    data
}
