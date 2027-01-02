//! Tests for SHP sprite atlas key collection and deduplication.

use super::*;
use crate::assets::asset_manager::MediaArchiveMode;
use crate::util::save_codec;

#[test]
fn separate_turret_source_inherits_the_drawn_type_art_offsets() {
    let ini = crate::rules::ini_parser::IniFile::from_str(
        "[MTNK]\nXDrawOffset=12\nYDrawOffset=-7\n",
    );
    let art = crate::rules::art_data::ArtRegistry::from_ini(&ini);
    assert_eq!(
        art_draw_offsets(Some(&art), "MTNKtur", ShpImageKind::Object),
        (0, 0),
        "the synthetic turret type has no ART section of its own"
    );
    assert_eq!(
        separate_turret_draw_offsets(Some(&art), "MTNK"),
        (12, -7),
        "the separate turret source draws at the unit image's ART offsets"
    );
}

#[test]
fn occupied_house_keeps_its_civilian_colours_on_a_fresh_atlas() {
    use crate::sim::game_entity_state::GameEntity;
    use crate::sim::intern::{test_intern, test_interner};

    let mut world = crate::sim::entity_store::EntityStore::new();
    let mut house = GameEntity::test_default(1, "HOUSE", "Neutral", 5, 5);
    house.set_category_for_test(EntityCategory::Structure);
    house.set_is_voxel_for_test(false);
    house
        .passenger_role_mut()
        .set_occupants_for_test(vec![2], 0);
    world.insert(house);
    world.change_owner(1, test_intern("Russians"));
    let colors = HouseColorMap::from([
        ("Neutral".into(), HouseColorIndex(1)),
        ("Russians".into(), HouseColorIndex(2)),
    ]);
    let interner = test_interner();
    let pairs = object_pairs(&world, &colors, &[], Some(&interner)).collect::<Vec<_>>();
    assert_eq!(
        pairs,
        [("HOUSE", HouseColorIndex(2)), ("HOUSE", HouseColorIndex(1))]
    );
}

#[test]
fn static_preview_keeps_animation_timing_and_live_shadow_frames() {
    let mut needed = HashSet::new();
    let mut counts = HashMap::new();
    for (name, live) in [("unused", false), ("live", true)] {
        register_effect_anim_frames(
            live.then_some(&mut needed),
            &mut counts,
            name,
            8,
            false,
            true,
            ShpPaletteContext::GlobalAnim,
        );
        assert_eq!(counts[&name.to_ascii_uppercase()], 4);
    }
    assert_eq!(needed.len(), 8);
    for frame in 0..8 {
        assert!(needed.contains(&ShpSpriteKey {
            type_id: "live".into(),
            frame,
            facing: 0,
            palette_context: ShpPaletteContext::GlobalAnim,
            house_color: HouseColorIndex(0),
        }));
    }
}

/// Whether `atlas` covers every live anim's colour remap, asked as the atlas
/// check asks it of the anims whose look changed.
fn atlas_covers_anim_remaps(
    atlas: Option<&SpriteAtlas>,
    sim: &crate::sim_runtime::world::Simulation,
    colors: &HouseColorMap,
) -> bool {
    let anims: Vec<_> = sim.anims().map(|(_, anim)| anim).collect();
    atlas_covers_changes(
        atlas,
        &[],
        sim.has_any_miner(),
        &anims,
        std::iter::empty(),
        sim.interner(),
        sim.session().current_house(),
        None,
        colors,
    )
}

struct StoredFrameTestDirectory(std::path::PathBuf);

impl StoredFrameTestDirectory {
    fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "vera20k-shp-stored-frame-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed),
        ));
        std::fs::create_dir(&path).expect("create SHP loader fixture directory");
        Self(path)
    }
}

impl Drop for StoredFrameTestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_shp_key(type_id: &str, facing: u8) -> ShpSpriteKey {
    ShpSpriteKey {
        palette_context: crate::render::sprite_atlas::ShpPaletteContext::Legacy,
        type_id: type_id.into(),
        facing,
        frame: 0,
        house_color: HouseColorIndex::default(),
    }
}

/// One placed object of `type_id` owned by "Americans", and the interner
/// that resolves it.
fn one_object_world(
    type_id: &str,
    category: EntityCategory,
) -> (
    crate::sim::entity_store::EntityStore,
    crate::sim::intern::StringInterner,
) {
    let mut entity =
        crate::sim::game_entity_state::GameEntity::test_default(1, type_id, "Americans", 5, 5);
    entity.set_category_for_test(category);
    entity.set_is_voxel_for_test(false);
    let mut store = crate::sim::entity_store::EntityStore::new();
    store.insert(entity);
    (store, crate::sim::intern::test_interner())
}

#[test]
fn shp_vehicle_keys_keep_partial_facing_blocks_without_wrapping() {
    use crate::rules::ini_parser::IniFile;

    // Walk slot 0 fits, slot 1 starts at 65534, and all later slots start
    // beyond the key range. The other sequences still have all eight slots.
    let art = IniFile::from_str(
        "[SHPUNIT]\nFacings=8\nWalkFrames=3\nStartWalkFrame=65531\n\
         StandingFrames=1\nStartStandFrame=7\nFiringFrames=2\nStartFiringFrame=20\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[VehicleTypes]\n0=SHPUNIT\n[SHPUNIT]\nImage=SHPUNIT\nStrength=100\n"),
        &art,
    )
    .unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));

    let mut needed = HashSet::new();
    let _ = insert_object_keys(
        &mut needed,
        "SHPUNIT",
        EntityCategory::Unit,
        HouseColorIndex(2),
        Some(&rules),
        None,
    );
    let frames: HashSet<_> = needed.iter().map(|key| key.frame).collect();
    let expected = (7..15).chain(20..36).chain(65531..=u16::MAX).collect();
    assert_eq!(frames, expected);

    // A short image still resolves the original logical key to a standing pose.
    let last = needed.iter().find(|key| key.frame == u16::MAX).unwrap();
    assert_eq!(shp_frame_index(last, 8, false), Some(0));
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_shp_vehicle_keys_include_the_native_embedded_shadow_half() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("C3Y03MD.MAP")
    else {
        return;
    };
    let rules = &battle.rules;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("Battle rules came from the explicit retail install");
    for (type_id, count, no_shadow) in [
        ("DRON", 176, false),
        ("SQD", 296, true),
        ("DLPH", 232, false),
    ] {
        let (world, interner) = one_object_world(type_id, EntityCategory::Unit);
        let colors = [HouseColorIndex(2), HouseColorIndex(5)];
        let pairs = colors
            .map(|color| (type_id.to_owned(), color))
            .into_iter()
            .collect();
        let mut needed = HashSet::new();
        let sources = insert_new_object_keys(
            &mut needed,
            &pairs,
            &HashSet::new(),
            &world,
            Some(&interner),
            &assets,
            "tem",
            "TEMPERATE",
            Some(&rules),
            Some(rules.art()),
            None,
        );
        let source = sources
            .get(&(ShpImageKind::Object, type_id.to_owned()))
            .and_then(Option::as_ref)
            .expect("Unit keys retain the actual physical SHP for shadow frame selection");
        assert_eq!(source.shp.frames.len(), count);
        assert_eq!(
            rules.object(type_id).unwrap().no_shadow,
            no_shadow,
            "{type_id}"
        );
        // Techno7064C2..7064CD adds the signed SHP header count / 2
        // to the caller's body frame. Frame zero is an admitted stand frame
        // for each of these retail Unit images, independently of its colour.
        for color in colors {
            for frame in [0, (count / 2) as u16] {
                assert!(
                    needed.contains(&ShpSpriteKey {
                        palette_context: ShpPaletteContext::Legacy,
                        type_id: type_id.into(),
                        facing: 0,
                        frame,
                        house_color: color,
                    }),
                    "{type_id} colour {color:?} is missing native frame {frame}"
                );
            }
        }
        if type_id == "DRON" {
            let native =
                crate::test_fixture::json("tools/spatial_oracle/unit_shp_fire_frames.json");
            let firing_frames = native["first_by_facing"].as_array().unwrap().iter().chain(
                native["countdown"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|row| row["frames"].as_array().unwrap()),
            );
            for frame in firing_frames {
                let frame = frame.as_u64().unwrap() as u16;
                for house_color in colors {
                    for selected in [frame, frame + 88] {
                        assert!(
                            needed.contains(&ShpSpriteKey {
                                palette_context: ShpPaletteContext::Legacy,
                                type_id: type_id.into(),
                                facing: 0,
                                frame: selected,
                                house_color,
                            }),
                            "native DRON firing pose {frame} lacks body/shadow frame {selected}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn ordinary_building_atlas_retains_native_completed_health_frames() {
    // The production draw path uses GetCurrentFrame43EF90 for completed
    // buildings. Retain every ordinary idle frame reached by original native
    // execution, including the damaged body needed before fatal damage.
    let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/building_body_transition.json",
    ))
    .unwrap();
    let mut needed = HashSet::new();
    let color = HouseColorIndex(2);
    let _ = insert_object_keys(
        &mut needed,
        "GAPOWR",
        EntityCategory::Structure,
        color,
        None,
        None,
    );
    let mut compared = 0;
    for row in fixture["rows"].as_array().unwrap() {
        let input = &row["input"];
        if input["state"] != 1
            || input["base_frame"] != 0
            || ["gate", "laser_fence", "firestorm_wall", "can_be_occupied"]
                .into_iter()
                .any(|flag| input[flag] != false)
        {
            continue;
        }
        for field in ["before_frame", "after_frame"] {
            let frame = u16::try_from(row["output"][field].as_u64().unwrap()).unwrap();
            assert!(
                needed.contains(&ShpSpriteKey {
                    palette_context: ShpPaletteContext::Legacy,
                    type_id: "GAPOWR".into(),
                    facing: 0,
                    frame,
                    house_color: color,
                }),
                "native completed body frame {frame} is missing: {row}"
            );
            compared += 1;
        }
    }
    assert!(
        compared > 0,
        "ordinary native frame controls must be compared"
    );
}

#[test]
#[ignore = "requires the retail archives and a headless wgpu adapter"]
fn retail_gapowr_atlas_registers_native_embedded_shadow_frames() {
    let root = std::path::PathBuf::from(
        std::env::var("RA2_DIR").expect("set RA2_DIR to the retail game directory"),
    );
    let scenario = crate::headless_scenario::load(&root, "Dustbowl.mmx", 0x0B21_D6E5)
        .expect("retail TEMPERATE scenario loads");
    let mut assets =
        AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).expect("retail archives load");
    let theater_name = scenario.map.header.theater.clone();
    let theater = crate::map::theater::load_theater(&mut assets, &theater_name)
        .expect("retail theater loads");
    let rules = &scenario.runtime.resources.rules;
    let art = rules.art();
    let source = load_shp_source(
        &assets,
        "GAPOWR",
        None,
        theater.extension,
        &theater_name,
        Some(rules),
        Some(art),
        ShpImageKind::Object,
    )
    .expect("retail GAPOWR SHP resolves through its rules and theater image");
    assert_eq!(source.found_name, "GGPOWR.SHP");
    assert_eq!(source.shp.frames.len(), 6);

    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let house_colors = HouseColorMap::from([("Americans".to_string(), HouseColorIndex(2))]);
    let remaps = HashSet::new();
    let cell_drawers = HashSet::new();
    let extra_building_types = ["GAPOWR"];
    let frozen_body = ShpSpriteKey {
        palette_context: ShpPaletteContext::SelectedScheme,
        type_id: "GAPOWR".into(),
        facing: 0,
        frame: 1,
        house_color: HouseColorIndex(2),
    };
    let frozen_keys = HashSet::from([frozen_body.clone()]);
    let sprites = build_sprite_atlas(
        &gpu.device,
        &gpu.queue,
        &batch,
        scenario.runtime.simulation.entities(),
        false,
        &assets,
        &theater.unit_palette,
        theater.extension,
        &theater_name,
        Some(rules),
        Some(art),
        &house_colors,
        &extra_building_types,
        &remaps,
        &cell_drawers,
        &frozen_keys,
        Some(&theater.iso_palette),
        None,
        Some(scenario.runtime.simulation.interner()),
    )
    .expect("the production object atlas builds from retail rules, ART, theater and SHPs");
    assert_eq!(sprites.object_shp_frame_count("GAPOWR"), Some(6));

    let key = |frame| ShpSpriteKey {
        palette_context: ShpPaletteContext::Legacy,
        type_id: "GAPOWR".into(),
        facing: 0,
        frame,
        house_color: HouseColorIndex(2),
    };
    assert!(
        sprites.get(&key(0)).is_some(),
        "retail body frame 0 is resident"
    );
    assert!(
        sprites.get(&key(1)).is_some(),
        "retail body frame 1 is resident"
    );
    for (body_frame, shadow_frame) in [(0, 3), (1, 4)] {
        assert!(
            sprites.get(&key(shadow_frame)).is_some(),
            "native body frame {body_frame} requires retail GGPOWR shadow frame {shadow_frame}"
        );
    }
    assert!(sprites.get(&frozen_body).is_some());
    assert!(
        sprites
            .get(&ShpSpriteKey {
                frame: 4,
                ..frozen_body
            })
            .is_some()
    );
    assert!(atlas_covers_sprite_keys(
        Some(&sprites),
        &frozen_keys,
        Some(rules)
    ));
}

#[test]
fn registered_underscore_building_requests_make_frames_from_buildup_asset() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::object_type::ObjectCategory;

    let art_ini = IniFile::from_str(
        "[GAGATE_A]\nImage=GAGATE_A\nBuildup=GAGATE_A\nGateStages=9\n\
         [YAMOBILE]\nImage=YAMOBILE\nBuildup=GAGATE_A\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[BuildingTypes]\n0=GAGATE_A\n[VehicleTypes]\n0=YAMOBILE\n\
             [GAGATE_A]\nStrength=1000\n[YAMOBILE]\nStrength=100\n",
        ),
        &art_ini,
    )
    .expect("make-atlas rules");
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    assert_eq!(
        rules.object("GAGATE_A").unwrap().category,
        ObjectCategory::Building
    );
    assert_eq!(
        rules.object("YAMOBILE").unwrap().category,
        ObjectCategory::Vehicle
    );

    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let root = crate::test_fixture::checkout_root().join("target");
    std::fs::create_dir_all(&root).expect("create workspace SHP fixture root");
    let directory = StoredFrameTestDirectory(root.join(format!(
        "gagate-make-{}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed),
    )));
    std::fs::create_dir(&directory.0).expect("create workspace SHP fixture directory");
    let frames: Vec<_> = (0..20).map(|frame| ([2, 2], (frame + 1) as u8)).collect();
    std::fs::write(directory.0.join("GTGATE_A.SHP"), raw_shp(&frames))
        .expect("write make SHP fixture");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let colors = HouseColorMap::from([("Americans".to_string(), HouseColorIndex(2))]);
    let (mut world, _) = one_object_world("GAGATE_A", EntityCategory::Structure);
    let mut vehicle =
        crate::sim::game_entity_state::GameEntity::test_default(2, "YAMOBILE", "Americans", 6, 5);
    vehicle.set_category_for_test(EntityCategory::Unit);
    vehicle.set_is_voxel_for_test(false);
    world.insert(vehicle);
    let interner = crate::sim::intern::test_interner();
    let new_objects: HashSet<_> = object_pairs(&world, &colors, &[], Some(&interner))
        .map(|(type_id, color)| (type_id.to_owned(), color))
        .collect();

    let mut needed = HashSet::new();
    let mut make_frame_counts = HashMap::new();
    let mut object_shp_frame_counts = HashMap::new();
    let mut shp_files = HashMap::new();
    collect_building_make_asset_requests(
        &mut needed,
        &mut make_frame_counts,
        &mut object_shp_frame_counts,
        &mut shp_files,
        &new_objects,
        &assets,
        Some(&rules),
        rules.art(),
        "TEMPERATE",
        None,
    );

    assert_eq!(make_frame_counts.get("GAGATE_A_MAKE"), Some(&10));
    assert_eq!(object_shp_frame_counts.get("GAGATE_A_MAKE"), Some(&20));
    assert_eq!(
        shp_files
            .get(&(ShpImageKind::Object, "GAGATE_A_MAKE".to_owned()))
            .map(String::as_str),
        Some("GTGATE_A.SHP")
    );
    for frame in 0..20 {
        assert!(needed.contains(&ShpSpriteKey {
            palette_context: ShpPaletteContext::Legacy,
            type_id: "GAGATE_A_MAKE".into(),
            facing: 0,
            frame,
            house_color: HouseColorIndex(2),
        }));
    }
    assert!(!make_frame_counts.contains_key("YAMOBILE_MAKE"));
}

/// A completed `Gate=yes` body is frame 0 above ConditionYellow and
/// `GateStages + 1` at or below it (`GetCurrentFrame @ 0x0043EF90`,
/// `0x0043F0BD..0x0043F0F5`); DrawBody's Mission Open arm
/// (`0x0043D546..0x0043D68F`) draws stages `0..GateStages - 1`, plus
/// `GateStages + 1` when damaged. Every one of those frames, and its embedded
/// shadow, must be admitted with the type: a key the atlas lacks draws
/// nothing, which hid the whole retail GAGATE_A once its health dropped
/// (#3592). Before this coverage only frames 0/1 and their shadows were.
#[test]
fn gate_structure_keys_cover_every_stage_and_damaged_stage_frame() {
    use crate::rules::ini_parser::IniFile;

    let art_ini = IniFile::from_str("[GAGATE_A]\nImage=GAGATE_A\nGateStages=9\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[BuildingTypes]\n0=GAGATE_A\n[GAGATE_A]\nStrength=100\nGate=yes\n"),
        &art_ini,
    )
    .expect("gate atlas rules");
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    assert!(rules.object("GAGATE_A").unwrap().gate);
    assert_eq!(
        rules
            .art()
            .resolve_metadata_entry("GAGATE_A", "GAGATE_A")
            .unwrap()
            .building_gate_stages,
        9
    );

    // Retail G?GATE_A: 42 physical frames, 21 bodies then their 21 shadows.
    let directory = StoredFrameTestDirectory::new();
    let frames: Vec<_> = (0..42).map(|frame| ([2, 2], (frame + 1) as u8)).collect();
    std::fs::write(directory.0.join("GTGATE_A.SHP"), raw_shp(&frames))
        .expect("write gate body SHP fixture");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let (world, interner) = one_object_world("GAGATE_A", EntityCategory::Structure);
    let color = HouseColorIndex(2);
    let pairs = HashSet::from([("GAGATE_A".to_string(), color)]);
    let mut needed = HashSet::new();
    let sources = insert_new_object_keys(
        &mut needed,
        &pairs,
        &HashSet::new(),
        &world,
        Some(&interner),
        &assets,
        "tem",
        "TEMPERATE",
        Some(&rules),
        Some(rules.art()),
        None,
    );
    assert_eq!(
        sources[&(ShpImageKind::Object, "GAGATE_A".to_owned())]
            .as_ref()
            .expect("gate body SHP is the shadow half's owner")
            .shp
            .frames
            .len(),
        42
    );

    let frames: HashSet<u16> = needed
        .iter()
        .filter(|key| key.type_id == "GAGATE_A" && key.house_color == color)
        .map(|key| key.frame)
        .collect();
    // Bodies: stages 0..=8 and their damaged counterparts 10..=18; frame 9
    // is never selected. Shadows: each body plus half the physical count.
    let expected: HashSet<u16> = (0..=8)
        .chain(10..=18)
        .flat_map(|frame| [frame, frame + 21])
        .collect();
    assert_eq!(frames, expected);
}

/// Ares BuildingClass_GetStaticImageFrame (100149E0, hook 0x43EFB3): a
/// `Firestorm.Wall` body draws its connection frame (UpdateFirewall
/// 10013280), so the atlas holds each one its SHP has, with its shadow. With
/// only frames 0/1 a section joined to its neighbours drew nothing.
#[test]
fn an_ares_firestorm_wall_body_holds_every_connection_frame_its_shp_has() {
    use crate::rules::ini_parser::IniFile;

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let art_ini = IniFile::from_str("[FSWALL]\nFoundation=1x1\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[BuildingTypes]\n0=FSWALL\n[FSWALL]\nStrength=300\nFirestorm.Wall=yes\n",
        ),
        &art_ini,
    )
    .expect("firestorm wall rules");
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));

    // 32 physical frames: the 16 unpowered bodies, then their shadows.
    let directory = StoredFrameTestDirectory::new();
    let frames: Vec<_> = (0..32).map(|frame| ([2, 2], (frame + 1) as u8)).collect();
    std::fs::write(directory.0.join("FSWALL.SHP"), raw_shp(&frames)).expect("write FSWALL.SHP");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let (world, interner) = one_object_world("FSWALL", EntityCategory::Structure);
    let color = HouseColorIndex(2);
    let mut needed = HashSet::new();
    insert_new_object_keys(
        &mut needed,
        &HashSet::from([("FSWALL".to_string(), color)]),
        &HashSet::new(),
        &world,
        Some(&interner),
        &assets,
        "tem",
        "TEMPERATE",
        Some(&rules),
        Some(rules.art()),
        None,
    );
    let frames: HashSet<u16> = needed
        .iter()
        .filter(|key| key.type_id == "FSWALL" && key.house_color == color)
        .map(|key| key.frame)
        .collect();
    // A section joined north and south draws frame 5, east and west 10; the
    // powered frames 32..=47 lie past this SHP.
    let expected: HashSet<u16> = (0..=15).flat_map(|frame| [frame, frame + 16]).collect();
    assert_eq!(frames, expected);
}

#[test]
fn raw_infantry_atlas_covers_saved_native_signed_remainders() {
    // The existing80-row receipt executes only signed native modulo, not
    // facing/composition or drawing. With supplied start/stride0, these saved
    // in-asset remainders must be included by cache membership; a narrow marker
    // asset never grows to the declared sequence count. This is not a complete
    // native frame-selection comparison.
    let receipt =
        crate::test_fixture::json("tools/spatial_oracle/anytown_damage/foot_missions.json");
    let rows = receipt["draw_stage_modulo_receipt"]["rows"]
        .as_array()
        .unwrap();
    for row in rows {
        let input = &row["input"];
        let count = input["count"].as_i64().unwrap() as i32;
        let remainder = row["result_registers"]["edx"].as_i64().unwrap();
        let action = crate::rules::infantry_sequence::InfantrySequenceEntry {
            start_frame: 0,
            frames_per_facing: count,
            facings: 0,
            facing_hint: None,
        };
        let frames = infantry_asset_frames(&[action], 2);
        assert!(frames.iter().all(|&frame| frame < 2));
        if (0..2).contains(&remainder) {
            assert!(
                frames.contains(&(remainder as u16)),
                "native count={count}, stage={}",
                input["stage"],
            );
        }
    }
    assert_eq!(rows.len(), 80);
}

#[test]
fn building_anim_shadow_frames_follow_each_attached_palette_context() {
    let directory = StoredFrameTestDirectory::new();
    std::fs::write(directory.0.join("YGTEST.SHP"), raw_shp(&[([2, 2], 1); 4]))
        .expect("write four physical animation frames");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    for (cell_drawer, context) in [
        ("yes", ShpPaletteContext::AnimScheme),
        ("no", ShpPaletteContext::GlobalAnim),
    ] {
        let art = ArtRegistry::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
            "[YATEST]\nShadow=yes\nLoopEnd=2\nShouldUseCellDrawer={cell_drawer}\n"
        )));
        let mut needed = HashSet::new();
        let mut counts = HashMap::new();
        let mut files = HashMap::new();
        let house_colors = HouseColorMap::new();
        for color in [HouseColorIndex(1), HouseColorIndex(2)] {
            register_building_anim(
                &mut needed,
                &mut counts,
                &mut files,
                &assets,
                &art,
                None,
                "YATEST",
                2,
                color,
                &house_colors,
                "tem",
                "TEMPERATE",
                false,
                None,
            );
            for frame in 0..4 {
                assert!(needed.contains(&ShpSpriteKey {
                    palette_context: context,
                    type_id: "YATEST".into(),
                    facing: 0,
                    frame,
                    house_color: if context == ShpPaletteContext::GlobalAnim {
                        HouseColorIndex(0)
                    } else {
                        color
                    },
                }));
            }
        }
        assert_eq!(counts["YATEST"], (2, 4));
        assert_eq!(
            files[&(ShpImageKind::Animation, "YATEST".to_owned())],
            "YGTEST.SHP"
        );
        assert_eq!(needed.len(), if cell_drawer == "yes" { 8 } else { 4 });
    }
}

/// An animation can hold on the frame its empty loop names. That frame is past
/// the `LoopEnd` frames that time the animation, and the slot still draws it.
#[test]
fn a_building_anim_that_holds_on_its_loop_end_has_that_frame() {
    let directory = StoredFrameTestDirectory::new();
    std::fs::write(
        directory.0.join("HOLDTEST.SHP"),
        raw_shp(&[([2, 2], 1); 24]),
    )
    .expect("write 24 physical animation frames");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let art = ArtRegistry::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[HOLDTEST]\nShadow=no\nLoopStart=21\nLoopEnd=21\nLoopCount=-1\n\
         ShouldUseCellDrawer=no\n",
    ));
    let mut needed = HashSet::new();
    let mut counts = HashMap::new();
    let mut files = HashMap::new();
    register_building_anim(
        &mut needed,
        &mut counts,
        &mut files,
        &assets,
        &art,
        None,
        "HOLDTEST",
        21,
        HouseColorIndex(1),
        &HouseColorMap::new(),
        "tem",
        "TEMPERATE",
        false,
        None,
    );
    assert_eq!(counts["HOLDTEST"], (21, 24));
    assert!(needed.contains(&ShpSpriteKey {
        palette_context: ShpPaletteContext::GlobalAnim,
        type_id: "HOLDTEST".into(),
        facing: 0,
        frame: 21,
        house_color: HouseColorIndex(0),
    }));
}

#[test]
fn phobos_active_anim_keeps_all_frames_and_follows_next_in_the_building_scheme() {
    use crate::rules::ini_parser::IniFile;

    let directory = StoredFrameTestDirectory::new();
    for name in ["GLOW", "TAIL"] {
        std::fs::write(
            directory.0.join(format!("{name}.SHP")),
            raw_shp(&[([2, 2], 1); 4]),
        )
        .expect("write four body frames");
    }
    std::fs::write(directory.0.join("PLANT.SHP"), raw_shp(&[([2, 2], 2)]))
        .expect("write building body");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[BuildingTypes]\n0=PLANT\n[PLANT]\nStrength=100\n\
         [Animations]\n0=GLOW\n1=TAIL\n",
    );
    // Neither animation has a shadow or LoopEnd. Only Glow is named by
    // the building. Next reaches the other animation and then cycles back.
    let art_ini = IniFile::from_str(
        "[PLANT]\nHeight=2\nActiveAnim=Glow\n[GLOW]\nLayer=ground\nNext=TAIL\n\
         [TAIL]\nLayer=ground\nNext=GLOW\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini).expect("rules");
    let mut art = ArtRegistry::from_ini(&art_ini);
    for name in ["GLOW", "TAIL"] {
        art.bind_anim_frame_count_for_test(name, 4);
    }
    rules.install_art_data(art);
    assert!(rules.phobos());
    let owner = HouseColorIndex(2);
    let prepared = prepare_sprite_atlas(
        8192,
        &crate::sim::entity_store::EntityStore::new(),
        false,
        &assets,
        &Palette::from_rgb(|i| [i, i, i]),
        "tem",
        "TEMPERATE",
        Some(&rules),
        Some(rules.art()),
        &HouseColorMap::from([("Americans".to_owned(), owner)]),
        &["PLANT"],
        &Default::default(),
        &Default::default(),
        &Default::default(),
        None,
        None,
        None,
        None,
    );
    let PreparedSpriteAtlas::Raster(work, upload) = prepared else {
        panic!("the building must produce an atlas raster");
    };
    let (rendered, _, _) = upload.drawn(work.render()).expect("a drawn refresh");
    for name in ["GLOW", "TAIL"] {
        for frame in 0..4 {
            let key = ShpSpriteKey {
                palette_context: ShpPaletteContext::AnimScheme,
                type_id: name.into(),
                facing: 0,
                frame,
                house_color: owner,
            };
            assert!(
                rendered.iter().any(|sprite| sprite.key == key),
                "missing {key:?}"
            );
        }
    }
}

#[test]
fn phobos_theater_palette_building_anim_keys_match_runtime_override() {
    let directory = StoredFrameTestDirectory::new();
    std::fs::write(directory.0.join("YGTEST.SHP"), raw_shp(&[([2, 2], 1); 4]))
        .expect("write four physical animation frames");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    // The local player uses colour 1 and the building owner uses colour 2.
    // The cases below distinguish both schemes from terrain and tiled art.
    let house_colors = HouseColorMap::from([("Player".to_owned(), HouseColorIndex(1))]);
    for (keys, phobos, expected_context, expected_house) in [
        (
            "ShouldUseCellDrawer=no\nTheaterPalette=yes\n",
            true,
            ShpPaletteContext::AnimCell,
            HouseColorIndex(0),
        ),
        (
            "ShouldUseCellDrawer=yes\nTheaterPalette=yes\n",
            true,
            ShpPaletteContext::AnimCell,
            HouseColorIndex(0),
        ),
        (
            "TheaterPalette=yes\n",
            true,
            ShpPaletteContext::AnimCell,
            HouseColorIndex(0),
        ),
        (
            "ShouldUseCellDrawer=no\nTheaterPalette=yes\n",
            false,
            ShpPaletteContext::GlobalAnim,
            HouseColorIndex(0),
        ),
        (
            "ShouldUseCellDrawer=yes\nTheaterPalette=no\n",
            true,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(2),
        ),
        (
            "TheaterPalette=no\n",
            true,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(2),
        ),
        (
            "ShouldUseCellDrawer=yes\nTheaterPalette=no\n",
            false,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(2),
        ),
        (
            "ShouldUseCellDrawer=yes\nIsVeins=yes\nTheaterPalette=no\n",
            true,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(1),
        ),
        (
            "IsVeins=yes\nTheaterPalette=yes\n",
            true,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(1),
        ),
        (
            "IsVeins=yes\nTheaterPalette=yes\n",
            false,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(1),
        ),
        (
            "IsVeins=yes\n",
            true,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(1),
        ),
        (
            "ShouldUseCellDrawer=no\nAltPalette=yes\nIsVeins=yes\nTheaterPalette=yes\n",
            true,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(1),
        ),
        (
            "ShouldUseCellDrawer=no\nTiled=yes\nTheaterPalette=yes\n",
            true,
            ShpPaletteContext::AnimPalette,
            HouseColorIndex(0),
        ),
        (
            "ShouldUseCellDrawer=no\nTiled=yes\nTheaterPalette=yes\nIsVeins=yes\n",
            true,
            ShpPaletteContext::AnimPalette,
            HouseColorIndex(0),
        ),
        (
            "ShouldUseCellDrawer=no\nTiled=yes\nAltPalette=yes\nIsVeins=yes\n",
            false,
            ShpPaletteContext::AnimPalette,
            HouseColorIndex(0),
        ),
        (
            "ShouldUseCellDrawer=no\nTiled=yes\n",
            true,
            ShpPaletteContext::AnimPalette,
            HouseColorIndex(0),
        ),
        (
            "ShouldUseCellDrawer=no\n",
            true,
            ShpPaletteContext::GlobalAnim,
            HouseColorIndex(0),
        ),
        (
            // Omitting `TheaterPalette` preserves the building's scheme.
            "ShouldUseCellDrawer=yes\n",
            true,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(2),
        ),
        (
            "ShouldUseCellDrawer=yes\n",
            false,
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(2),
        ),
    ] {
        let art = ArtRegistry::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
            "[YATEST]\nShadow=yes\nLoopEnd=2\n{keys}"
        )));
        let mut needed = HashSet::new();
        let mut counts = HashMap::new();
        let mut files = HashMap::new();
        let house_color = HouseColorIndex(2);
        register_building_anim(
            &mut needed,
            &mut counts,
            &mut files,
            &assets,
            &art,
            None,
            "YATEST",
            2,
            house_color,
            &house_colors,
            "tem",
            "TEMPERATE",
            phobos,
            None,
        );
        assert!(needed.contains(&ShpSpriteKey {
            palette_context: expected_context,
            type_id: "YATEST".into(),
            facing: 0,
            frame: 0,
            house_color: expected_house,
        }));
        assert!(
            needed
                .iter()
                .all(|key| key.palette_context == expected_context),
            "building anim keys must use the single effective palette context: {keys}"
        );
        if keys.contains("IsVeins=yes") {
            assert!(
                !needed.iter().any(|key| key.house_color == house_color),
                "IsVeins=yes must not key the building owner colour: {keys}"
            );
        }
    }
}

#[test]
fn is_veins_building_slot_registers_every_house_color_for_player_scheme() {
    let directory = StoredFrameTestDirectory::new();
    std::fs::write(directory.0.join("YVEIN.SHP"), raw_shp(&[([2, 2], 1); 4]))
        .expect("write four physical animation frames");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let art = ArtRegistry::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[YVEIN]\nShadow=yes\nLoopEnd=2\nIsVeins=yes\nShouldUseCellDrawer=yes\n",
    ));
    let house_colors = HouseColorMap::from([
        ("Player".to_owned(), HouseColorIndex(1)),
        ("Ally".to_owned(), HouseColorIndex(3)),
        ("Neutral".to_owned(), crate::rules::house_colors::NO_REMAP),
    ]);
    let building_house = HouseColorIndex(2);
    let mut needed = HashSet::new();
    let mut counts = HashMap::new();
    let mut files = HashMap::new();
    register_building_anim(
        &mut needed,
        &mut counts,
        &mut files,
        &assets,
        &art,
        None,
        "YVEIN",
        2,
        building_house,
        &house_colors,
        "tem",
        "TEMPERATE",
        false,
        None,
    );
    for player_color in [HouseColorIndex(0), HouseColorIndex(1), HouseColorIndex(3)] {
        assert!(
            needed.contains(&ShpSpriteKey {
                palette_context: ShpPaletteContext::AnimScheme,
                type_id: "YVEIN".into(),
                facing: 0,
                frame: 0,
                house_color: player_color,
            }),
            "IsVeins=yes must pre-register the player's scheme {player_color:?}"
        );
    }
    assert!(
        needed
            .iter()
            .all(|key| key.palette_context == ShpPaletteContext::AnimScheme
                && key.house_color != building_house
                && key.house_color != crate::rules::house_colors::NO_REMAP),
        "IsVeins=yes uses only AnimScheme player colours, never the building or NO_REMAP: {needed:?}"
    );
    assert_eq!(
        needed.len(),
        3 * 4,
        "three schemes across four resident frames"
    );
}

/// A live free animation in a synthetic world for palette-key tests.
fn spawn_free_anim_fixture(
    name: &str,
    art_keys: &str,
    general: &str,
) -> (crate::sim_runtime::world::Simulation, RuleSet, u64) {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::AnimClassSpawnDescriptor;
    use crate::sim_runtime::world::Simulation;
    use crate::util::fixed_math::SimFixed;

    let art_ini = IniFile::from_str(&format!("[{name}]\nEnd=20\n{art_keys}"));
    let rules_ini = IniFile::from_str(&format!(
        "[General]\n{general}[Animations]\n0={name}\n\
         [AudioVisual]\nAnimRemapDefaultColorScheme=Blue\n\
         [Colors]\nGold=0,0,0\nBlue=10,200,255\n"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test(name, 20);
    rules.install_art_data(art);
    let mut sim = Simulation::new();
    let type_id = sim.intern(name);
    let id = sim
        .spawn_anim_object(
            &rules,
            AnimClassSpawnDescriptor::new(
                type_id,
                10,
                10,
                SimFixed::from_num(0),
                SimFixed::from_num(0),
                0,
            ),
        )
        .unwrap();
    (sim, rules, id)
}

#[test]
fn static_preview_keeps_the_ore_effect_added_at_scenario_start() {
    // The post-map pass adds a free animation. No unit, building or
    // cell-drawer key would otherwise make this effect resident.
    let (mut sim, rules, _) =
        spawn_free_anim_fixture("OREGLOW", "Shadow=no\n", "OreTwinkle=OREGLOW\n");
    sim.freeze_picture_terrain();
    let live = static_animation_types(&sim);
    let name = rules.general.ore_twinkle.as_deref().unwrap();
    assert!(live.contains(name));

    let dir = StoredFrameTestDirectory::new();
    std::fs::write(dir.0.join("OREGLOW.SHP"), raw_shp(&[([2, 2], 16); 20])).unwrap();
    let prepared = prepare_sprite_atlas(
        8192,
        sim.entities(),
        false,
        &AssetManager::from_loose_root_for_test(&dir.0),
        &Palette::from_rgb(|i| [i, i, i]),
        "tem",
        "TEMPERATE",
        Some(&rules),
        Some(rules.art()),
        &HouseColorMap::new(),
        &[],
        &Default::default(),
        &Default::default(),
        &Default::default(),
        None,
        None,
        Some(sim.interner()),
        Some(&live),
    );
    let PreparedSpriteAtlas::Raster(work, upload) = prepared else {
        panic!("expected the ore effect in the preview atlas");
    };
    let (sprites, _, _) = upload.drawn(work.render()).unwrap();
    for frame in 0..20 {
        assert!(sprites.iter().any(|sprite| {
            sprite.key.type_id == name
                && sprite.key.palette_context == ShpPaletteContext::GlobalAnim
                && sprite.key.frame == frame
        }));
    }
}

/// A free `IsVeins` animation uses the same player scheme as a building
/// slot, except that a tiled draw never needs a scheme variant.
#[test]
fn free_anim_is_veins_key_precedes_remap_alt_palette_theater_and_tiled() {
    use crate::sim::anim_class::AnimRemap;

    let (mut sim, rules, id) = spawn_free_anim_fixture(
        "YVEINA",
        "IsVeins=yes\nTheaterPalette=yes\nShouldUseCellDrawer=no\nAltPalette=yes\n",
        "Phobos=yes\n",
    );
    assert!(rules.phobos());
    let a = sim.intern("A");
    let player = sim.intern("Player");
    let neutral = sim.intern("Neutral");
    let colors = HouseColorMap::from([
        ("A".to_owned(), HouseColorIndex(2)),
        ("Player".to_owned(), HouseColorIndex(1)),
        ("Neutral".to_owned(), crate::rules::house_colors::NO_REMAP),
    ]);
    assert!(
        sim.anims_mut_for_test()
            .set_anim_remap(id, AnimRemap::House(a))
    );
    let config = rules
        .art()
        .anim_runtime_config("YVEINA")
        .expect("art config");
    assert!(config.is_veins);
    assert!(
        !anim_cell_drawer(Some(config), true, true),
        "IsVeins skips the cell drawer even with runtime true and TheaterPalette=yes"
    );
    assert!(
        !anim_cell_drawer(Some(config), false, false),
        "IsVeins precedes the cell arm with Phobos off too"
    );
    let player_color = local_player_scheme(Some(player), sim.interner(), Some(&colors));
    assert_eq!(player_color, HouseColorIndex(1));
    assert_eq!(
        anim_palette_key(
            sim.anim(id).unwrap(),
            Some(config),
            sim.interner(),
            &colors,
            Some(&rules),
            player_color,
        ),
        Some((ShpPaletteContext::AnimScheme, HouseColorIndex(1))),
        "IsVeins overrides explicit AnimRemap, AltPalette and TheaterPalette"
    );
    assert_eq!(
        local_player_scheme(Some(neutral), sim.interner(), Some(&colors)),
        HouseColorIndex(0),
        "NO_REMAP player falls back to scheme 0"
    );
    assert_eq!(
        local_player_scheme(None, sim.interner(), Some(&colors)),
        HouseColorIndex(0),
        "no local player falls back to scheme 0"
    );

    let (sim_tiled, rules_tiled, id_tiled) = spawn_free_anim_fixture(
        "YVEINT",
        "Tiled=yes\nIsVeins=yes\nTheaterPalette=yes\nAltPalette=yes\n",
        "Phobos=yes\n",
    );
    let config_tiled = rules_tiled
        .art()
        .anim_runtime_config("YVEINT")
        .expect("tiled art config");
    assert!(config_tiled.tiled && config_tiled.is_veins);
    assert_eq!(
        anim_palette_key(
            sim_tiled.anim(id_tiled).unwrap(),
            Some(config_tiled),
            sim_tiled.interner(),
            &colors,
            Some(&rules_tiled),
            HouseColorIndex(1),
        ),
        None,
        "Tiled uses AnimPalette with house colour 0"
    );
    assert!(
        !collect_anim_palette_keys(&sim_tiled, &rules_tiled, &colors)
            .iter()
            .any(|(type_id, _, _)| type_id == "YVEINT"),
        "Tiled IsVeins registers no AnimScheme variant"
    );
}

/// The atlas tracks the local player's colour for free `IsVeins` animations.
#[test]
fn free_anim_is_veins_coverage_follows_house_class_player() {
    let (mut sim, rules, _) = spawn_free_anim_fixture(
        "YVEINB",
        "IsVeins=yes\nTheaterPalette=yes\nAltPalette=yes\n",
        "Phobos=yes\n",
    );
    let player = sim.intern("Player");
    let ally = sim.intern("Ally");
    let neutral = sim.intern("Neutral");
    let colors = HouseColorMap::from([
        ("Player".to_owned(), HouseColorIndex(2)),
        ("Ally".to_owned(), HouseColorIndex(3)),
        ("Neutral".to_owned(), crate::rules::house_colors::NO_REMAP),
    ]);
    let expected = |color: HouseColorIndex| {
        HashSet::from([("YVEINB".to_owned(), ShpPaletteContext::AnimScheme, color)])
    };
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    let keys = collect_anim_palette_keys(&sim, &rules, &colors);
    assert_eq!(keys, expected(HouseColorIndex(2)));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(ally));
    assert_eq!(
        collect_anim_palette_keys(&sim, &rules, &colors),
        expected(HouseColorIndex(3))
    );
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(neutral));
    assert_eq!(
        collect_anim_palette_keys(&sim, &rules, &colors),
        expected(HouseColorIndex(0))
    );

    let anims: Vec<_> = sim.anims().map(|(_, anim)| anim).collect();
    let mut atlas = SpriteAtlas::from_test_entries(HashMap::new());
    atlas.covered_anim_remaps.insert((
        "YVEINB".to_owned(),
        ShpPaletteContext::AnimScheme,
        HouseColorIndex(2),
    ));
    let covers = |sim: &crate::sim_runtime::world::Simulation, player| {
        atlas_covers_changes(
            Some(&atlas),
            &[],
            false,
            &anims,
            std::iter::empty(),
            sim.interner(),
            Some(player),
            Some(&rules),
            &colors,
        )
    };
    assert!(covers(&sim, player));
    assert!(
        !covers(&sim, ally),
        "a changed local player scheme needs a new IsVeins atlas key"
    );

    let (mut sim_tiled, rules_tiled, _) =
        spawn_free_anim_fixture("YVEINBT", "Tiled=yes\nIsVeins=yes\n", "Phobos=yes\n");
    let tiled_player = sim_tiled.intern("Player");
    sim_tiled
        .session_mut_for_test()
        .set_current_house_for_test(Some(tiled_player));
    assert!(
        collect_anim_palette_keys(&sim_tiled, &rules_tiled, &colors).is_empty(),
        "a Tiled IsVeins anim needs only its AnimPalette/0 key"
    );
}

/// A change of local player requires one full atlas check even when no
/// object changed. The next check can use the cached player again.
#[test]
fn local_player_change_triggers_full_entity_atlas_check() {
    use crate::render::entity_atlas_growth::EntityAtlasCheck;

    let (mut sim, rules, _) = spawn_free_anim_fixture(
        "YVEINCHK",
        "IsVeins=yes\nTheaterPalette=yes\n",
        "Phobos=yes\n",
    );
    let player = sim.intern("Player");
    let ally = sim.intern("Ally");
    let colors = HouseColorMap::from([
        ("Player".to_owned(), HouseColorIndex(2)),
        ("Ally".to_owned(), HouseColorIndex(3)),
    ]);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    let mut atlas = SpriteAtlas::from_test_entries(HashMap::new());
    atlas.covered_anim_remaps.insert((
        "YVEINCHK".to_owned(),
        ShpPaletteContext::AnimScheme,
        HouseColorIndex(2),
    ));
    let mut check = EntityAtlasCheck::default();
    check.checked(&sim, &colors);
    assert!(
        !check.finds_miss(&sim, Some(&rules), Some(&atlas), None, &colors),
        "covered local player scheme with no touched look"
    );

    sim.session_mut_for_test()
        .set_current_house_for_test(Some(ally));
    assert!(
        check.finds_miss(&sim, Some(&rules), Some(&atlas), None, &colors),
        "a local player change must request the full atlas check without touched looks"
    );
    check.checked(&sim, &colors);
    assert!(
        !check.finds_miss(&sim, Some(&rules), Some(&atlas), None, &colors),
        "checked records the new local player"
    );
}

#[test]
fn custom_effects_sharing_an_image_keep_their_own_palette_on_every_frame() {
    use crate::rules::ini_parser::IniFile;

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let dir = StoredFrameTestDirectory::new();
    std::fs::write(dir.0.join("FLARE.SHP"), raw_shp(&[([2, 2], 16); 2])).unwrap();
    // Index 16 belongs to the custom palette, even in the house colour band.
    for (file, rgb) in [
        ("HOT.PAL", [60u8, 5, 0]),
        ("ICESNO.PAL", [0, 8, 55]),
        ("ANIM.PAL", [5, 20, 7]),
    ] {
        let mut palette = [0; 768];
        palette[48..51].copy_from_slice(&rgb);
        std::fs::write(dir.0.join(file), palette).unwrap();
    }
    let ini =
        IniFile::from_str("[General]\nWarpIn=Spark\n[Animations]\n0=SPARK\n1=FROST\n2=SMOKE\n");
    let art_ini = IniFile::from_str(
        "[SPARK]\nImage=FLARE\nCustomPalette=hot.pal\n\
         [FROST]\nImage=FLARE\nCustomPalette=ice~~~.pal\n\
         [SMOKE]\nImage=FLARE\nCustomPalette=missing.pal\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    for name in ["SPARK", "FROST", "SMOKE"] {
        art.bind_anim_frame_count_for_test(name, 2);
    }
    rules.install_art_data(art);
    let assets = AssetManager::from_loose_root_for_test(&dir.0);
    let prepared = prepare_sprite_atlas(
        8192,
        &crate::sim::entity_store::EntityStore::new(),
        false,
        &assets,
        &Palette::from_rgb(|_| [0; 3]),
        "sno",
        "SNOW",
        Some(&rules),
        Some(rules.art()),
        &HouseColorMap::new(),
        &[],
        &Default::default(),
        &Default::default(),
        &Default::default(),
        None,
        None,
        None,
        None,
    );
    let PreparedSpriteAtlas::Raster(work, upload) = prepared else {
        panic!("expected a raster job for the three effects");
    };
    let (rendered, _, rows) = upload.drawn(work.render()).unwrap();
    for (name, custom, rgb) in [
        ("SPARK", true, [240u8, 20, 0]),
        ("FROST", true, [0, 32, 220]),
        ("SMOKE", false, [20, 80, 28]),
    ] {
        for frame in 0..2 {
            let sprite = rendered
                .iter()
                .find(|sprite| {
                    sprite.key.palette_context == ShpPaletteContext::GlobalAnim
                        && sprite.key.type_id == name
                        && sprite.key.frame == frame
                })
                .unwrap_or_else(|| panic!("missing {name} frame {frame}"));
            assert_eq!(sprite.custom_palette, custom, "{name}");
            assert_eq!(rows.colors[sprite.palette as usize][64..67], rgb, "{name}");
        }
    }
}

/// Free-animation atlas preparation registers the `IsVeins=yes` player
/// scheme key and does not add the unused `AnimCell` key even with
/// `TheaterPalette=yes` and `ShouldUseCellDrawer=yes`.
#[test]
fn prepare_sprite_atlas_registers_free_anim_is_veins_player_scheme() {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::components::AnimClassSpawnDescriptor;
    use crate::sim_runtime::world::Simulation;
    use crate::util::fixed_math::SimFixed;

    let directory = StoredFrameTestDirectory::new();
    std::fs::write(directory.0.join("YVEINF.SHP"), raw_shp(&[([2, 2], 1); 2]))
        .expect("write two free animation frames");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let art_ini = IniFile::from_str(
        "[YVEINF]\nEnd=2\nIsVeins=yes\nTheaterPalette=yes\n\
         ShouldUseCellDrawer=yes\nAltPalette=yes\n",
    );
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("YVEINF", 2);
    let rules_ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[Animations]\n0=YVEINF\n\
         [AudioVisual]\nAnimRemapDefaultColorScheme=Blue\n\
         [Colors]\nGold=0,0,0\nBlue=10,200,255\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    rules.install_art_data(art);
    assert!(rules.phobos());
    let colors = HouseColorMap::from([
        ("Player".to_owned(), HouseColorIndex(3)),
        ("Ally".to_owned(), HouseColorIndex(2)),
        ("Neutral".to_owned(), crate::rules::house_colors::NO_REMAP),
    ]);
    let mut sim = Simulation::new();
    let player = sim.intern("Player");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    let type_id = sim.intern("YVEINF");
    sim.spawn_anim_object(
        &rules,
        AnimClassSpawnDescriptor::new(
            type_id,
            10,
            10,
            SimFixed::from_num(0),
            SimFixed::from_num(0),
            0,
        ),
    )
    .unwrap();
    let remaps = collect_anim_palette_keys(&sim, &rules, &colors);
    assert_eq!(
        remaps,
        HashSet::from([(
            "YVEINF".to_owned(),
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(3)
        )]),
        "only the local player's scheme is requested, not building/Alt/AnimCell keys"
    );
    let entities = crate::sim::entity_store::EntityStore::new();
    let prepared = prepare_sprite_atlas(
        8192,
        &entities,
        false,
        &assets,
        &Palette::from_rgb(|i| [i, i, i]),
        "tem",
        "TEMPERATE",
        Some(&rules),
        Some(rules.art()),
        &colors,
        &[],
        &remaps,
        &Default::default(),
        &Default::default(),
        None,
        None,
        Some(sim.interner()),
        None,
    );
    let PreparedSpriteAtlas::Raster(work, upload) = prepared else {
        panic!("synthetic free IsVeins animation must produce an atlas raster");
    };
    let (rendered, unrenderable, _) = upload.drawn(work.render()).expect("a drawn refresh");
    let player_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::AnimScheme,
        type_id: "YVEINF".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(3),
    };
    assert!(
        rendered.iter().any(|sprite| sprite.key == player_key),
        "prepare must render the local player's AnimScheme key; rendered={:?} unrenderable={:?}",
        rendered
            .iter()
            .map(|sprite| &sprite.key)
            .collect::<Vec<_>>(),
        unrenderable
    );
    assert!(
        !rendered.iter().any(|sprite| {
            sprite.key.type_id == "YVEINF"
                && sprite.key.palette_context == ShpPaletteContext::AnimCell
        }),
        "IsVeins must not register an AnimCell variant"
    );
    assert!(
        !rendered.iter().any(|sprite| {
            sprite.key.type_id == "YVEINF" && sprite.key.house_color == HouseColorIndex(2)
        }),
        "a non-player house colour must not own an IsVeins key"
    );
}

/// A Phobos `AltPalette=yes` building slot has no `AnimClass::Owner` house
/// (native ctor `0x421EA0` clears `+0x180`; `0x451890` never calls
/// `SetOwnerHouse 0x424CA0`), so hook `0x4232E2` selects
/// `AnimRemapDefaultColorScheme=`. Pre-registration must therefore request the
/// same `AnimScheme` key the slot draw looks up, not the building owner's
/// colour.
#[test]
fn phobos_building_slot_alt_palette_registers_default_scheme_for_runtime_key() {
    let directory = StoredFrameTestDirectory::new();
    std::fs::write(directory.0.join("YGTEST.SHP"), raw_shp(&[([2, 2], 1); 4]))
        .expect("write four physical animation frames");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let art = ArtRegistry::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[YATEST]\nShadow=yes\nLoopEnd=2\nShouldUseCellDrawer=no\nAltPalette=yes\n",
    ));
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [Colors]\nGold=0,0,0\nBlue=10,200,255\n\
         [AudioVisual]\nAnimRemapDefaultColorScheme=Blue\n",
    ))
    .expect("Phobos rules");
    assert!(rules.ares() == false);
    let house_color = HouseColorIndex(2);
    let config = art.anim_runtime_config("YATEST").expect("art config");
    assert_eq!(
        building_anim_palette_key(
            Some(config),
            true,
            Some(&rules),
            house_color,
            HouseColorIndex(0)
        ),
        (ShpPaletteContext::AnimScheme, HouseColorIndex(1)),
        "AltPalette slot key uses AnimRemapDefaultColorScheme, not the building house"
    );
    let mut needed = HashSet::new();
    let mut counts = HashMap::new();
    let mut files = HashMap::new();
    let house_colors = HouseColorMap::new();
    register_building_anim(
        &mut needed,
        &mut counts,
        &mut files,
        &assets,
        &art,
        Some(&rules),
        "YATEST",
        2,
        house_color,
        &house_colors,
        "tem",
        "TEMPERATE",
        true,
        None,
    );
    assert!(needed.contains(&ShpSpriteKey {
        palette_context: ShpPaletteContext::AnimScheme,
        type_id: "YATEST".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(1),
    }));
    assert!(needed.iter().all(|key| {
        key.palette_context == ShpPaletteContext::AnimScheme
            && key.house_color == HouseColorIndex(1)
    }));
}

/// The real prepare transaction must register the same AltPalette
/// `AnimScheme + AnimRemapDefaultColorScheme` key that a building-slot draw
/// looks up, not the owning building's house colour. A slot Anim has no
/// `AnimClass::Owner` (`0x421EA0` clears `+0x180`; `0x451890` and
/// `BuildingClass::ChangeOwner 0x448260` never call `SetOwnerHouse 0x424CA0`),
/// so hook `0x4232E2` uses the default scheme.
#[test]
fn prepare_sprite_atlas_registers_building_slot_alt_palette_default_scheme() {
    let directory = StoredFrameTestDirectory::new();
    std::fs::write(directory.0.join("GUN.SHP"), raw_shp(&[([2, 2], 1); 4]))
        .expect("write building animation frames");
    std::fs::write(directory.0.join("PLANT.SHP"), raw_shp(&[([2, 2], 2)]))
        .expect("write building body");
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let rules_ini = crate::rules::ini_parser::IniFile::from_str(
        "[General]\nPhobos=yes\n\
         [BuildingTypes]\n0=PLANT\n\
         [PLANT]\nStrength=100\nImage=PLANT\nTurret=yes\nTurretAnim=GUN\n\
         [Animations]\n0=GUN\n\
         [AudioVisual]\nAnimRemapDefaultColorScheme=Gold\n\
         [Colors]\nGold=0,0,0\nBlue=10,200,255\n",
    );
    let art_ini = crate::rules::ini_parser::IniFile::from_str(
        "[PLANT]\nHeight=2\n\
         [GUN]\nLayer=ground\nEnd=2\nShouldUseCellDrawer=no\nAltPalette=yes\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).expect("rules");
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("GUN", 2);
    rules.install_art_data(art);
    assert!(rules.phobos());
    let object = rules.object("PLANT").expect("PLANT building type");
    assert_eq!(
        object.category,
        crate::rules::object_type::ObjectCategory::Building
    );
    assert_eq!(object.turret_anim.as_deref(), Some("GUN"));
    assert!(
        crate::rules::art_data::shp_turret_anim_config(object).is_some(),
        "rules turn TurretAnim into a building slot config"
    );
    assert_eq!(object.image, "PLANT");
    let turret_config =
        crate::rules::art_data::shp_turret_anim_config(object).expect("turret slot config");
    assert_eq!(turret_config.anim_type, "GUN");
    assert!(
        rules
            .art()
            .resolve_metadata_entry("PLANT", "PLANT")
            .is_some(),
        "PLANT ART metadata resolves"
    );
    let colors = HouseColorMap::from([("Americans".to_owned(), HouseColorIndex(2))]);
    let entities = crate::sim::entity_store::EntityStore::new();
    let pairs: Vec<_> = object_pairs(&entities, &colors, &["PLANT"], None).collect();
    assert_eq!(pairs, vec![("PLANT", HouseColorIndex(2))]);
    let gun_config = rules
        .art()
        .anim_runtime_config("GUN")
        .expect("GUN anim config");
    assert!(gun_config.alt_palette, "GUN ART keeps AltPalette=yes");
    assert_eq!(
        rules.anim_remap_default_color_scheme,
        HouseColorIndex(0),
        "Gold is colour entry 0"
    );
    assert_eq!(
        building_anim_palette_key(
            Some(gun_config),
            true,
            Some(&rules),
            HouseColorIndex(2),
            HouseColorIndex(0)
        ),
        (ShpPaletteContext::AnimScheme, HouseColorIndex(0)),
        "shared key helper selects the default scheme"
    );
    let prepared = prepare_sprite_atlas(
        8192,
        &entities,
        false,
        &assets,
        &Palette::from_rgb(|i| [i, i, i]),
        "tem",
        "TEMPERATE",
        Some(&rules),
        Some(rules.art()),
        &colors,
        &["PLANT"],
        &Default::default(),
        &Default::default(),
        &Default::default(),
        None,
        None,
        None,
        None,
    );
    let PreparedSpriteAtlas::Raster(work, upload) = prepared else {
        panic!("synthetic building slot must produce an atlas raster");
    };
    let (rendered, unrenderable, _) = upload.drawn(work.render()).expect("a drawn refresh");
    let default_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::AnimScheme,
        type_id: "GUN".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    assert!(
        rendered.iter().any(|sprite| sprite.key == default_key),
        "prepare must render AnimScheme with AnimRemapDefaultColorScheme=Gold; rendered={:?} unrenderable={:?}",
        rendered
            .iter()
            .map(|sprite| &sprite.key)
            .collect::<Vec<_>>(),
        unrenderable
    );
    assert!(
        !rendered.iter().any(|sprite| {
            sprite.key.type_id == "GUN" && sprite.key.house_color == HouseColorIndex(2)
        }),
        "the building's house colour must not own a slot Anim key"
    );
}

/// An SHP(TS) of raw frames at the canvas origin, each `size` filled with its
/// palette index; the canvas is the largest frame.
fn raw_shp(frames: &[([u32; 2], u8)]) -> Vec<u8> {
    let canvas = |axis: usize| frames.iter().map(|(size, _)| size[axis]).max().unwrap_or(0);
    let mut data = Vec::new();
    for word in [0, canvas(0), canvas(1), frames.len() as u32] {
        data.extend_from_slice(&(word as u16).to_le_bytes());
    }
    let mut offset = 8 + frames.len() * 24;
    for &([width, height], _) in frames {
        for word in [0, 0, width, height] {
            data.extend_from_slice(&(word as u16).to_le_bytes());
        }
        data.extend_from_slice(&[0u8; 12]);
        data.extend_from_slice(&u32::try_from(offset).unwrap().to_le_bytes());
        offset += (width * height) as usize;
    }
    for &([width, height], index) in frames {
        data.extend(std::iter::repeat_n(index, (width * height) as usize));
    }
    data
}

/// A real loose SHP frame (indices 0..=255) laid out at (3, 1) on a 262x3
/// atlas page.
pub struct NativePaletteProbe {
    /// The palette row its indices resolve through ([`ShpPalettes`]).
    pub palette_row: Vec<u8>,
    /// The page's palette indices.
    pub indices: Vec<u8>,
    /// The same page in RGBA, as `ShpFile::frame_to_rgba` converts the frame.
    pub rgba: Vec<u8>,
    pub size: [u32; 2],
}

/// The synthetic palette `tools/palette_oracle` built its native LightConvert
/// fixtures from: RGB(index, index * 73 mod 256, 255 - index).
pub fn native_probe_rgb(index: u8) -> [u8; 3] {
    [index, index.wrapping_mul(73), 255 - index]
}

/// The probe page in the native fixtures' palette.
pub fn native_palette_probe_page() -> NativePaletteProbe {
    palette_probe_page(&Palette::from_rgb(native_probe_rgb))
}

/// Real loose SHP decoding and palette registration, laid out on an atlas page.
pub fn palette_probe_page(palette: &Palette) -> NativePaletteProbe {
    let directory = StoredFrameTestDirectory::new();
    let mut bytes = Vec::new();
    for value in [0u16, 256, 1, 1] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let mut header = [0u8; 24];
    header[4..6].copy_from_slice(&256u16.to_le_bytes());
    header[6..8].copy_from_slice(&1u16.to_le_bytes());
    header[8] = 1;
    header[20..24].copy_from_slice(&32u32.to_le_bytes());
    bytes.extend_from_slice(&header);
    bytes.extend(0..=255u8);
    std::fs::write(directory.0.join("PALPROBE.SHP"), bytes).unwrap();
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let key = ShpSpriteKey {
        palette_context: ShpPaletteContext::SelectedScheme,
        type_id: "PALPROBE".into(),
        facing: 0,
        frame: 0,
        house_color: crate::rules::house_colors::NO_REMAP,
    };
    let source = load_shp_source(
        &assets,
        "PALPROBE",
        None,
        "tem",
        "TEMPERATE",
        None,
        None,
        ShpImageKind::Object,
    )
    .expect("probe SHP decodes");
    let mut palettes = ShpPalettes::default();
    let sprite = render_shp_key(&source, palette, true, &key, None, &mut palettes).unwrap();
    assert_eq!(sprite.indices(), (0..=255u8).collect::<Vec<_>>());
    let size = [262, 3];
    let mut indices = vec![0; size[0] * size[1]];
    let mut rgba = vec![0; size[0] * size[1] * 4];
    // The 256x1 frame sits at (3, 1).
    let start = size[0] + 3;
    indices[start..start + 256].copy_from_slice(&sprite.indices());
    rgba[start * 4..(start + 256) * 4]
        .copy_from_slice(&source.shp.frame_to_rgba(0, palette).unwrap());
    assert_eq!(&indices[265..521], (0..=255u8).collect::<Vec<_>>());
    NativePaletteProbe {
        palette_row: palettes.colors[sprite.palette as usize].clone(),
        indices,
        rgba,
        size: size.map(|v| v as u32),
    }
}

/// Retail Manhattan: the Statue of Liberty (`[CANEWY04] Palette=lib`) is the
/// one custom-palette type; every theater has its `LIB<suffix>.PAL`
/// (`0x00627590`), and the statue's body bakes against `LIBUBN.PAL` with the
/// house ramp over 16..31 (`0x0068C3B0`), not against the unit palette.
#[test]
#[ignore = "slow; CI runs it"]
fn retail_statue_bakes_against_the_theater_lib_palette() {
    let Some(battle) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("MANHATTA.MAP")
    else {
        return;
    };
    let rules = &battle.rules;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("Battle rules came from the explicit retail install");
    let custom: Vec<&str> = rules
        .all_objects()
        .filter(|o| o.custom_palette_name().is_some())
        .map(|o| o.id.as_str())
        .collect();
    assert_eq!(custom, ["CANEWY04"]);
    for suffix in ["tem", "sno", "urb", "des", "ubn", "lun"] {
        assert!(
            rules
                .load_extra_building_palette(&assets, suffix, None)
                .is_some(),
            "LIB{suffix}.PAL"
        );
    }

    let (name, lib) = rules
        .load_extra_building_palette(&assets, "ubn", None)
        .unwrap();
    assert_eq!(name, "lib");
    assert_eq!(
        lib.to_rgba_bytes(),
        Palette::from_bytes(assets.get_ref("LIBUBN.PAL").unwrap())
            .unwrap()
            .to_rgba_bytes(),
        "<name><theater suffix>.PAL"
    );
    let unit = Palette::from_bytes(assets.get_ref("unitubn.pal").unwrap()).unwrap();
    let key = ShpSpriteKey {
        palette_context: ShpPaletteContext::Legacy,
        type_id: "CANEWY04".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(3),
    };
    let choice = sprite_palette_for_key(
        &key,
        Some(rules.art()),
        &HashSet::new(),
        &HashSet::new(),
        Some(&HashSet::from(["CANEWY04".to_string()])),
        &CustomPalettes::default(),
        false,
    );
    assert_eq!(choice, SpritePaletteChoice::ExtraBuilding);
    let source = load_shp_source(
        &assets,
        "CANEWY04",
        None,
        "ubn",
        "NEWURBAN",
        Some(rules),
        Some(rules.art()),
        ShpImageKind::Object,
    )
    .expect("CGNEWY04.SHP");
    let mut palettes = ShpPalettes::default();
    let sprite = render_shp_key(&source, &lib, true, &key, Some(rules), &mut palettes)
        .expect("statue frame 0");
    let row = &palettes.colors[sprite.palette as usize];
    let ramp = rules.house_color_ramps.ramp(HouseColorIndex(3));
    assert_eq!(row, &lib.with_house_colors(ramp).to_rgba_bytes());
    assert_ne!(row, &unit.with_house_colors(ramp).to_rgba_bytes());
}

/// Production Rules layering, atlas load/refresh, texture growth and a real
/// indexed Batch sprite with a row beyond 255. Synthetic regression, not a
/// rendered retail/native parity claim. Actual mod resources are unnecessary.
#[test]
#[ignore = "requires a wgpu adapter; production indexed draw and palette texture readback"]
fn building_palette_groups_survive_refresh_and_palette_texture_growth() {
    use crate::render::{
        batch::{InstanceBufferPool, SpriteInstance},
        terrain_draw_gpu_tests::{Gpu, camera, clear, sprite},
    };
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let directory = StoredFrameTestDirectory::new();
        let shp = raw_shp(&[([2, 2], 7), ([2, 2], 7)]);
        for name in [
            "A.SHP",
            "B.SHP",
            "MISS.SHP",
            "CELL.SHP",
            "AMK.SHP",
            "BMK.SHP",
            "PAD.SHP",
            "DOOR.SHP",
            "WRECK.SHP",
        ] {
            std::fs::write(directory.0.join(name), &shp).unwrap();
        }
        for (name, rgb) in [
            ("FIRSTTEM.PAL", [63u8, 0, 0]),
            ("SECONDTEM.PAL", [0, 63, 0]),
        ] {
            let mut bytes = [0u8; 768];
            bytes[21..24].copy_from_slice(&rgb);
            std::fs::write(directory.0.join(name), bytes).unwrap();
        }
        let assets = AssetManager::from_loose_root_for_test(&directory.0);
        let art = IniFile::from_str(
            "[FIRST]\nPalette=first\nImage=A\nBuildup=AMK\n\
             [EMPTY]\nImage=A\nBuildup=AMK\nBibShape=PAD\nDeployingAnim=DOOR\n\
             [B]\nPalette=second\nBuildup=BMK\nBibShape=PAD\nUnderDoorAnim=DOOR\n\
             [MISS]\nPalette=absent\nBibShape=PAD\n\
             [CELL]\nPalette=second\nTerrainPalette=yes\nBibShape=PAD\n[WRECK]\nEnd=2\n",
        );
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[BuildingTypes]\n0=A\n1=B\n2=MISS\n3=CELL\n[A]\nImage=FIRST\nStrength=10\nDestroyAnim=WRECK\n[B]\nStrength=10\nDestroyAnim=WRECK\n[MISS]\nStrength=10\n[CELL]\nStrength=10\n[Animations]\n0=WRECK\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[A]\nImage=EMPTY\n"),
        );
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("WRECK", 2);
        rules.install_art_data(registry);
        assert_eq!(
            rules.object("A").unwrap().custom_palette_name(),
            Some("first")
        );
        let unit = Palette::from_rgb(|_| [0, 0, 252]);
        let cell = Palette::from_rgb(|_| [252, 252, 0]);
        let gpu = Gpu::new();
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let entities = crate::sim::entity_store::EntityStore::new();
        let colors =
            HouseColorMap::from([("Americans".to_owned(), crate::rules::house_colors::NO_REMAP)]);
        let no_remaps = HashSet::new();
        let no_cell_drawers = HashSet::new();
        let load = |types: &[&str], existing| {
            build_sprite_atlas(
                &gpu.device,
                &gpu.queue,
                &batch,
                &entities,
                false,
                &assets,
                &unit,
                "tem",
                "TEMPERATE",
                Some(&rules),
                Some(rules.art()),
                &colors,
                types,
                &no_remaps,
                &no_cell_drawers,
                &Default::default(),
                Some(&cell),
                existing,
                None,
            )
            .unwrap()
        };
        let key = |name: &str| ShpSpriteKey {
            house_color: crate::rules::house_colors::NO_REMAP,
            ..make_shp_key(name, 0)
        };
        let mut first = load(&["A"], None);
        let resident = *first.get(&key("A")).unwrap();
        let resident_unit_row = first.palettes.rows.get(&unit.to_rgba_bytes()).copied();
        let old_texture = first.palettes.texture.as_ref().unwrap().0.clone();
        let old_binding = first.pages[resident.page as usize].bind_group.clone();
        // Fill real atlas row storage before the late types arrive. B's distinct
        // Ares palette and CELL's terrain palette get high rows; OFF B correctly
        // reuses the already-resident Unit fallback row.
        let mut palettes = first.palettes.clone();
        for n in 0..300u16 {
            palettes
                .row(&Palette::from_rgb(|i| [i, n as u8, (n >> 8) as u8]))
                .unwrap();
        }
        first.append_sprites(&gpu.device, &gpu.queue, &batch, Vec::new(), palettes);
        assert_ne!(first.palettes.texture.as_ref().unwrap().0, old_texture);
        assert_ne!(first.pages[resident.page as usize].bind_group, old_binding);
        let atlas = load(&["A", "B", "MISS", "CELL"], Some(first));
        assert_eq!(
            atlas.get(&key("A")).unwrap().source_palette,
            resident.source_palette
        );
        let red = Palette::from_rgb(|i| if i == 7 { [252, 0, 0] } else { [0; 3] });
        let green = Palette::from_rgb(|i| if i == 7 { [0, 252, 0] } else { [0; 3] });
        let b = if ares_way { &green } else { &unit };
        for (name, expected) in [
            ("A", &red),
            ("A_MAKE", &red),
            ("B", b),
            ("B_MAKE", b),
            ("MISS", &unit),
            ("CELL", &cell),
        ] {
            let row = atlas.get(&key(name)).unwrap().source_palette - 1;
            assert_eq!(
                atlas.palettes.colors[row as usize],
                expected.to_rgba_bytes(),
                "{name}"
            );
        }
        if !ares_way {
            assert_eq!(
                atlas.get(&key("B")).unwrap().source_palette,
                resident_unit_row.expect("the Unit fallback was already resident") + 1,
                "OFF B reuses the existing Unit palette row"
            );
        }
        let high_type = if ares_way { "B" } else { "CELL" };
        let high = *atlas.get(&key(high_type)).unwrap();
        assert!(
            high.source_palette > 256,
            "real sprite must reference a row beyond 255"
        );
        let reference = load(&[high_type], None);
        let low = *reference.get(&key(high_type)).unwrap();
        assert!(low.source_palette <= 256);
        // Exercise the real SpriteInstance u32 attribute, Batch shader and indexed
        // page binding, not just textureLoad at a manually selected high row.
        let draw = |atlas: &SpriteAtlas, entry: &ShpSpriteEntry| {
            let size = [2, 2];
            batch.write_camera(&gpu.queue, camera(size));
            let instance = SpriteInstance {
                uv_origin: entry.uv_origin,
                uv_size: entry.uv_size,
                source_palette: entry.source_palette,
                ..sprite([0.0; 2], entry.pixel_size, 0.0)
            };
            let mut pool = InstanceBufferPool::new();
            pool.upload_on_device(&gpu.device, &gpu.queue, "high_palette_row", &[instance]);
            let (buffer, count) = pool.get("high_palette_row").unwrap();
            let target = gpu.target(size, format);
            let color = target.create_view(&Default::default());
            let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
            let depth_view = depth.create_view(&Default::default());
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            clear(
                &mut encoder,
                &color,
                &depth_view,
                65535,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
            {
                let mut pass = crate::render::main_pass::begin_main_load_pass(
                    &mut encoder,
                    &color,
                    &depth_view,
                );
                batch.draw_with_buffer_no_depth(
                    &mut pass,
                    atlas.pages().get(entry.page as usize).unwrap(),
                    buffer,
                    count,
                );
            }
            let read = gpu.read(&mut encoder, &target);
            gpu.finish(encoder, &[read], size).remove(0)
        };
        let high_pixels = draw(&atlas, &high);
        // The very same pad and door pixels belong to different buildings.
        // Each part must still match its own body after the second load.
        for owner in ["A", "B", "MISS", "CELL"] {
            let object = rules.object(owner).unwrap();
            let art = rules
                .art()
                .resolve_metadata_entry(owner, &object.image)
                .unwrap();
            let context = building_art_palette_context(art, Some(&rules), owner);
            let body = atlas.get(&key(owner)).unwrap();
            for part in art
                .bib_shape
                .as_deref()
                .into_iter()
                .chain(art.factory_door.names())
            {
                let entry = atlas
                    .get(&ShpSpriteKey {
                        palette_context: context,
                        ..key(part)
                    })
                    .unwrap();
                assert_eq!(entry.source_palette, body.source_palette, "{owner} {part}");
                assert_eq!(draw(&atlas, entry), draw(&atlas, body), "{owner} {part}");
            }
        }
        let b_pixels = draw(&atlas, atlas.get(&key("B")).unwrap());
        assert_eq!(
            high_pixels,
            draw(&reference, &low),
            "high row indexed draw must match the same sprite at a low row"
        );
        assert!(
            high_pixels
                .chunks_exact(4)
                .any(|pixel| pixel[..3] != [0, 0, 0]),
            "the draw must cover a nonblack pixel"
        );
        let resident_pixels = draw(&atlas, atlas.get(&key("A")).unwrap());
        assert!(
            resident_pixels
                .chunks_exact(4)
                .any(|pixel| pixel[..3] != [0, 0, 0])
        );
        let resident_reference = load(&["A"], None);
        assert_eq!(
            resident_pixels,
            draw(
                &resident_reference,
                resident_reference.get(&key("A")).unwrap()
            ),
            "old resident page must still bind its colors after texture replacement"
        );

        // The same destroyed-building animation can need two palette groups for
        // one house. Only the surviving animations drive these refreshes; no donor
        // building or extra-building request remains in the world.
        use crate::sim::anim_class::AnimRemap;
        use crate::sim::components::AnimClassSpawnDescriptor;
        use crate::sim_runtime::world::Simulation;
        use crate::util::fixed_math::SimFixed;
        let mut sim = Simulation::new();
        let house = sim.intern("Americans");
        let first_palette = sim.intern("FIRST");
        let second_palette = sim.intern("second");
        let wreck = sim.intern("WRECK");
        let spawn = |sim: &mut Simulation| {
            sim.spawn_anim_object(
                &rules,
                AnimClassSpawnDescriptor::new(
                    wreck,
                    10,
                    10,
                    SimFixed::from_num(0),
                    SimFixed::from_num(0),
                    0,
                ),
            )
            .unwrap()
        };
        let first_anim = spawn(&mut sim);
        sim.anims_mut_for_test().set_anim_remap(
            first_anim,
            AnimRemap::ExtraBuildingScheme {
                house,
                palette: first_palette,
            },
        );
        let refresh = |sim: &Simulation, previous| {
            let remaps = collect_anim_remap_base_keys(sim, &colors);
            build_sprite_atlas(
                &gpu.device,
                &gpu.queue,
                &batch,
                sim.entities(),
                false,
                &assets,
                &unit,
                "tem",
                "TEMPERATE",
                Some(&rules),
                Some(rules.art()),
                &colors,
                &[],
                &remaps,
                &no_cell_drawers,
                &Default::default(),
                Some(&cell),
                previous,
                Some(sim.interner()),
            )
            .unwrap()
        };
        let first_remapped = refresh(&sim, Some(atlas));
        assert!(atlas_covers_anim_remaps(
            Some(&first_remapped),
            &sim,
            &colors
        ));
        let second_anim = spawn(&mut sim);
        sim.anims_mut_for_test().set_anim_remap(
            second_anim,
            if ares_way {
                AnimRemap::ExtraBuildingScheme {
                    house,
                    palette: second_palette,
                }
            } else {
                AnimRemap::House(house)
            },
        );
        assert!(!atlas_covers_anim_remaps(
            Some(&first_remapped),
            &sim,
            &colors
        ));
        let saved = save_codec::serialize(&sim).unwrap();
        let restored: Simulation = save_codec::deserialize(&saved).unwrap();
        let remapped = refresh(&restored, Some(first_remapped));
        assert!(atlas_covers_anim_remaps(
            Some(&remapped),
            &restored,
            &colors
        ));
        for (id, expected, pixels) in [
            (
                first_anim,
                &red,
                draw(
                    &resident_reference,
                    resident_reference.get(&key("A")).unwrap(),
                ),
            ),
            (second_anim, b, b_pixels),
        ] {
            let anim = restored.anim(id).unwrap();
            let anim_key = ShpSpriteKey {
                palette_context: anim_remap_context(anim),
                type_id: "WRECK".into(),
                facing: 0,
                frame: 0,
                house_color: crate::rules::house_colors::NO_REMAP,
            };
            let entry = remapped.get(&anim_key).unwrap();
            assert_eq!(
                remapped.palettes.colors[(entry.source_palette - 1) as usize],
                expected.to_rgba_bytes()
            );
            assert_eq!(
                draw(&remapped, entry),
                pixels,
                "surviving animation keeps its own palette"
            );
        }
    }
}

#[test]
fn building_type_bounds_match_native_header_recipe() {
    // Inputs are supplied metadata from the original465570 execution, not
    // a second rectangle calculator. This encoder writes only SHP headers.
    fn header(value: &serde_json::Value) -> Vec<u8> {
        let frames = value["frames"].as_array().unwrap();
        let mut bytes = Vec::new();
        for word in [
            0,
            value["canvas"][0].as_i64().unwrap(),
            value["canvas"][1].as_i64().unwrap(),
            frames.len() as i64,
        ] {
            bytes.extend_from_slice(&(word as i16).to_le_bytes());
        }
        for frame in frames {
            for word in frame.as_array().unwrap() {
                bytes.extend_from_slice(&(word.as_i64().unwrap() as i16).to_le_bytes());
            }
            bytes.resize(bytes.len() + 16, 0);
        }
        bytes
    }
    let native = crate::test_fixture::json("tools/spatial_oracle/building_render_bounds.json");
    for row in native["cases"].as_array().unwrap() {
        let bounds = if let Some(name) = row["physical_shp"].as_str() {
            let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
                continue;
            };
            crate::map::theater::load_theater(&mut assets, "NEWURBAN").unwrap();
            let bytes = assets.get_ref(name).expect("native physical image input");
            assert_eq!(
                crate::util::sha256::sha256_hex(bytes),
                row["source_sha256"].as_str().unwrap()
            );
            building_type_render_bounds(Some(bytes), None, None).unwrap()
        } else {
            let main = header(&row["main"]);
            let buildup = header(&row["buildup"]);
            let bib = header(&row["bib"]);
            if row["main"]["frames"].as_array().unwrap().is_empty() {
                let source = ShpSource::decode(
                    std::sync::Arc::<[u8]>::from(main.clone()).into(),
                    "EMPTY.SHP".into(),
                    (0, 0),
                )
                .unwrap();
                assert!(
                    render_shp_key(
                        &source,
                        &Palette::from_rgb(|i| [i, i, i]),
                        false,
                        &make_shp_key("EMPTY", 0),
                        None,
                        &mut ShpPalettes::default(),
                    )
                    .is_none(),
                    "a loaded empty canvas has bounds but no drawable frame"
                );
            }
            assert_eq!(ShpFile::frame_bounds_from_bytes(&main, 2).unwrap(), [0; 4]);
            building_type_render_bounds(Some(&main), Some(&buildup), Some(&bib)).unwrap()
        };
        let expected: Vec<i32> = row["bounds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_i64().unwrap() as i32)
            .collect();
        assert_eq!(bounds.as_slice(), expected, "{}", row["name"]);
    }
    assert_eq!(
        building_type_render_bounds(None, None, None).unwrap(),
        [0; 4]
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn building_type_bounds_publish_with_color_growth_type_growth_and_abort() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("RushHr.map")
    else {
        return;
    };
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let theater = crate::map::theater::load_theater(&mut assets, "NEWURBAN").unwrap();
    let entities = crate::sim::entity_store::EntityStore::new();
    let prepare = |colors: &HouseColorMap, types: &[&str], old: Option<&SpriteAtlas>, limit| {
        prepare_sprite_atlas(
            limit,
            &entities,
            false,
            &assets,
            &theater.unit_palette,
            "ubn",
            "NEWURBAN",
            Some(&retail.rules),
            Some(retail.rules.art()),
            colors,
            types,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            None,
            old,
            None,
            None,
        )
    };
    // No GPU pages are needed to exercise the metadata publication owner.
    // The physical source decoder and complete prepare transaction run above.
    let publish = |prepared, old: Option<SpriteAtlas>| {
        let PreparedSpriteAtlas::Raster(work, upload) = prepared else {
            panic!("physical sprite metadata required");
        };
        let (_, unrenderable, _) = upload.drawn(work.render()).expect("a drawn refresh");
        let mut atlas = old.unwrap_or_else(|| SpriteAtlas::from_test_entries(Default::default()));
        upload.publish(&mut atlas, 0, unrenderable);
        atlas
    };
    let mut colors =
        HouseColorMap::from([("Neutral".to_owned(), crate::rules::house_colors::NO_REMAP)]);
    let first = publish(prepare(&colors, &["CANEWY06"], None, 8192), None);
    let native = crate::test_fixture::json("tools/spatial_oracle/building_render_bounds.json");
    let control = native["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["physical_shp"] == "CNNEWY06.SHP")
        .unwrap();
    let bounds = first.building_type_bounds("CANEWY06").unwrap();
    assert_eq!(serde_json::json!(bounds), control["bounds"]);
    colors.insert("Americans".into(), HouseColorIndex(0));
    let colored = publish(
        prepare(&colors, &["CANEWY06"], Some(&first), 8192),
        Some(first),
    );
    assert_eq!(colored.building_type_bounds("CANEWY06"), Some(bounds));
    assert_eq!(
        colored.building_type_bounds.len(),
        1,
        "house color does not own geometry"
    );
    let PreparedSpriteAtlas::Raster(work, upload) =
        prepare(&colors, &["CANEWY06", "CANEWY01"], Some(&colored), 0)
    else {
        panic!("a palette overflow is found while drawing");
    };
    assert!(
        upload.drawn(work.render()).is_err(),
        "palette overflow abandons the refresh"
    );
    let old = colored;
    assert_eq!(old.building_type_bounds("CANEWY06"), Some(bounds));
    assert_eq!(
        old.building_type_bounds("CANEWY01"),
        None,
        "failed refresh cannot publish new geometry"
    );
    let extended = publish(
        prepare(&colors, &["CANEWY06", "CANEWY01"], Some(&old), 8192),
        Some(old),
    );
    assert_eq!(extended.building_type_bounds("CANEWY06"), Some(bounds));
    assert!(extended.building_type_bounds("CANEWY01").is_some());
    assert_eq!(extended.building_type_bounds.len(), 2);
}

/// VERA-only, experimental (docs/en/zoom-one-pass.md, "picture streaming"): a
/// 4x picture's frames reach the atlas's pages at game pixels, one texel
/// each, and its file is handed on to stream at 4x while zoomed in.
#[test]
fn a_4x_picture_is_paged_at_game_pixels_and_streams_its_resolution() {
    use crate::rules::ini_parser::IniFile;
    let directory = StoredFrameTestDirectory::new();
    // 8x8 picture pixels on a 2x2 canvas: each game pixel drawn.
    let frames = vec![[200u8, 100, 50, 255].repeat(64); 2];
    let bytes = crate::assets::picture_file::encode_frames(8, 8, &frames).unwrap();
    std::fs::write(directory.0.join("PICBIG.png"), bytes).unwrap();
    let art_ini = IniFile::from_str("[PICBIG]\nPicture=PICBIG.png\nPictureSize=2,2\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[BuildingTypes]\n0=PICBIG\n[PICBIG]\nStrength=100\n"),
        &art_ini,
    )
    .expect("rules");
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let colors = HouseColorMap::from([("Americans".to_string(), HouseColorIndex(2))]);
    let entities = crate::sim::entity_store::EntityStore::new();
    let PreparedSpriteAtlas::Raster(_, upload) = prepare_sprite_atlas(
        8192,
        &entities,
        false,
        &assets,
        &Palette::from_rgb(|i| [i, i, i]),
        "tem",
        "TEMPERATE",
        Some(&rules),
        Some(rules.art()),
        &colors,
        &["PICBIG"],
        &Default::default(),
        &Default::default(),
        &Default::default(),
        None,
        None,
        None,
        None,
    ) else {
        panic!("the picture building's keys are prepared");
    };

    let pictures = &upload.pictures;
    assert!(!pictures.frames.is_empty());
    for (_, frame) in &pictures.frames {
        assert_eq!(frame.canvas, [2, 2]);
        assert_eq!(
            (frame.sprite.scale, frame.sprite.texel_size),
            (1, frame.sprite.size),
            "one texel a game pixel"
        );
    }
    assert_eq!(pictures.hd_sources.len(), 1, "one file streams");
    let (file, source) = &pictures.hd_sources[0];
    assert!(file.0.eq_ignore_ascii_case("PICBIG.png"));
    assert_eq!((source.canvas, source.scale), ([2, 2], 4));
}

#[test]
fn phobos_alt_palette_uses_owner_invoker_then_default_color_scheme() {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::anim_class::{AnimRuntime, AnimWorldCoord};
    use crate::sim::timer::CdTimer;
    use crate::sim_runtime::anim_class::AnimObject;

    let mut interner = crate::sim::intern::test_interner();
    let wreck = interner.intern("WRECK");
    let americans = interner.intern("Americans");
    let russians = interner.intern("Russians");
    let neutral = interner.intern("Neutral");
    let colors = HouseColorMap::from([
        ("Americans".to_owned(), HouseColorIndex(2)),
        ("Russians".to_owned(), HouseColorIndex(3)),
        ("Neutral".to_owned(), crate::rules::house_colors::NO_REMAP),
    ]);
    let make_anim = |owner_house, invoker_house| {
        let mut anim = AnimObject::new_unattached_for_test(
            1,
            1,
            wreck,
            AnimWorldCoord { x: 0, y: 0, z: 0 },
            AnimRuntime {
                current_frame: 0,
                frame_step: 1,
                delay_remaining: 0,
                rate_reload: 1,
                frame_timer: CdTimer::started(0, 1),
                loop_remaining: 0,
                first_ai_guard: false,
                constructor_reverse: false,
                inactive: false,
                paused: false,
                is_veins: false,
                temporal_paused: false,
            },
        );
        anim.set_phobos_palette_houses_for_test(owner_house, invoker_house);
        anim
    };
    let rules_with = |phobos: &str, audio: &str| {
        let text = format!(
            "[General]\nPhobos={phobos}\n\
             [Colors]\nGold=0,0,0\nBlue=10,200,255\nRed=0,230,255\nGreen=60,200,255\n\
             [AudioVisual]\n{audio}"
        );
        RuleSet::from_ini(&IniFile::from_str(&text)).expect("the rules read")
    };
    let rules = rules_with("yes", "AnimRemapDefaultColorScheme=Blue\n");
    let art = ArtRegistry::from_ini(&IniFile::from_str(
        "[INV]\nAltPalette=yes\nAltPalette.UseInvokerFallback=yes\n\
         [PLAIN]\nAltPalette=yes\n\
         [STOCK]\nAltPalette=no\n",
    ));
    let inv = art.anim_runtime_config("INV").unwrap();
    let plain = art.anim_runtime_config("PLAIN").unwrap();
    let stock = art.anim_runtime_config("STOCK").unwrap();

    let owned = make_anim(Some(americans), Some(russians));
    assert_eq!(
        anim_palette_color(&owned, Some(inv), &interner, &colors, Some(&rules)),
        Some(HouseColorIndex(2)),
        "owner house beats invoker"
    );
    let unowned = make_anim(None, Some(russians));
    assert_eq!(
        anim_palette_color(&unowned, Some(inv), &interner, &colors, Some(&rules)),
        Some(HouseColorIndex(3)),
        "AltPalette.UseInvokerFallback uses the invoker house"
    );
    assert_eq!(
        anim_palette_color(&unowned, Some(plain), &interner, &colors, Some(&rules)),
        Some(HouseColorIndex(1)),
        "without a fallback the unowned anim uses AnimRemapDefaultColorScheme"
    );
    let invoker_rules = rules_with(
        "yes",
        "AnimRemapDefaultColorScheme=Blue\nAnimRemapUseInvokerFallback=yes\n",
    );
    assert_eq!(
        anim_palette_color(
            &unowned,
            Some(plain),
            &interner,
            &colors,
            Some(&invoker_rules)
        ),
        Some(HouseColorIndex(3)),
        "[AudioVisual] AnimRemapUseInvokerFallback is the default"
    );
    let neutral_owned = make_anim(Some(neutral), None);
    assert_eq!(
        anim_palette_color(&neutral_owned, Some(inv), &interner, &colors, Some(&rules)),
        Some(crate::rules::house_colors::NO_REMAP),
        "an owned NO_REMAP house keeps its house entry instead of the ownerless default scheme"
    );
    let ownerless = make_anim(None, None);
    assert_eq!(
        anim_palette_color(&ownerless, Some(inv), &interner, &colors, Some(&rules)),
        Some(HouseColorIndex(1)),
        "only an ownerless anim uses AnimRemapDefaultColorScheme"
    );
    assert_eq!(
        anim_palette_color(&owned, Some(stock), &interner, &colors, Some(&rules)),
        None
    );
    let phobos_off = rules_with("no", "AnimRemapDefaultColorScheme=Blue\n");
    assert_eq!(
        anim_palette_color(&owned, Some(inv), &interner, &colors, Some(&phobos_off)),
        None,
        "AltPalette colouring is gated on Phobos"
    );
    let mut keyed_rules = rules_with("yes", "AnimRemapDefaultColorScheme=Blue\n");
    keyed_rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
        "[WRECK]\nAltPalette=yes\n",
    )));
    let keys = super::anim_remap_keys(
        std::iter::once(&owned),
        &interner,
        None,
        &colors,
        Some(&keyed_rules),
    )
    .collect::<Vec<_>>();
    assert_eq!(
        keys,
        vec![(
            "WRECK".to_owned(),
            ShpPaletteContext::AnimScheme,
            HouseColorIndex(2)
        )],
        "atlas coverage asks for the AltPalette scheme variant"
    );
    assert!(
        super::anim_remap_keys(std::iter::once(&owned), &interner, None, &colors, None)
            .next()
            .is_none(),
        "stock/no-rules atlas key collection does not add AltPalette variants"
    );
}

#[test]
fn new_sprite_pages_use_short_bands_until_demand_grows() {
    assert_eq!(growth_page_rows(60, 4096), 256);
    assert_eq!(growth_page_rows(256, 4096), 256);
    assert_eq!(growth_page_rows(257, 4096), 512);
    assert_eq!(growth_page_rows(513, 4096), 1024);
    assert_eq!(growth_page_rows(4015, 4096), 4096);
    assert_eq!(growth_page_rows(10, 3000), 3000);
    assert_eq!(growth_page_rows(6000, 6000), 6000);
}

#[test]
#[ignore = "requires GPU texture readback"]
fn small_sprite_refresh_preserves_pixels_and_aliases_across_sustained_growth() {
    use crate::render::batch::BatchRenderer;
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let mut atlas = SpriteAtlas::from_test_entries(HashMap::new());
    let palette = Palette::from_rgb(|i| [i, i, i]);
    let add = |atlas: &mut SpriteAtlas, name: &str, value| {
        let key = make_shp_key(name, 0);
        let bytes = raw_shp(&[([64, 250], value)]);
        let source = ShpSource::decode(
            std::sync::Arc::<[u8]>::from(bytes).into(),
            format!("{name}.SHP"),
            (0, 0),
        )
        .unwrap();
        let mut palettes = atlas.palettes.clone();
        let sprite = render_shp_key(&source, &palette, false, &key, None, &mut palettes).unwrap();
        atlas.append_sprites(&gpu.device, &gpu.queue, &batch, vec![sprite], palettes);
        key
    };
    let first = add(&mut atlas, "FIRST", 1);
    assert_eq!(atlas.pages[0].height, 256);
    let second = add(&mut atlas, "SECOND", 2);
    assert_eq!(atlas.pages[0].height, 512);
    let alias = add(&mut atlas, "ALIAS", 2);
    for value in 3..=16 {
        add(&mut atlas, &format!("FRAME{value}"), value);
    }
    assert_eq!(atlas.pages.len(), 1);
    assert_eq!(atlas.pages[0].height, GROWTH_PAGE_SIZE);
    let late = add(&mut atlas, "LATE", 2);
    let view = &atlas.pages[0].source_indices;
    for (key, y, value) in [
        (&first, 0, 1),
        (&second, 251, 2),
        (&alias, 251, 2),
        (&late, 251, 2),
    ] {
        let e = atlas.get(key).unwrap();
        assert_eq!(e.page, 0);
        assert_eq!(e.uv_origin[1], y as f32 / 4096.);
        assert_eq!(e.uv_size[1], 250. / 4096.);
        assert_eq!(gpu.read_uint_texels(view, [0, y], [4, 1]), [value; 4]);
    }
    assert_eq!(gpu.read_uint_texels(view, [0, 4014], [4, 1]), [16; 4]);
    let overflow = add(&mut atlas, "NEXT", 17);
    assert_eq!(atlas.get(&overflow).unwrap().page, 1);
    assert_eq!(atlas.pages[1].height, 256);
}
