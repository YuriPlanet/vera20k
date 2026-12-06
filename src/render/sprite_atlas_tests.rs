//! Tests for SHP sprite atlas key collection and deduplication.

use super::*;
use crate::assets::asset_manager::MediaArchiveMode;
use crate::util::save_codec;

/// Whether `atlas` covers every live anim's colour remap, asked as the atlas
/// check asks it of the anims whose look changed.
fn atlas_covers_anim_remaps(
    atlas: Option<&SpriteAtlas>,
    sim: &crate::sim::world::Simulation,
    colors: &HouseColorMap,
) -> bool {
    let anims: Vec<_> = sim.anims().map(|(_, anim)| anim).collect();
    atlas_covers_changes(
        atlas,
        &[],
        &anims,
        std::iter::empty(),
        sim.interner(),
        None,
        colors,
    )
}

#[test]
#[ignore = "requires a wgpu adapter; asynchronous loading uploads"]
fn loading_job_publishes_the_same_index_pages_after_gpu_retirement() {
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let bytes: SharedBytes =
        std::sync::Arc::<[u8]>::from(raw_shp(&[([3, 2], 7), ([2, 5], 11)])).into();
    let palette = Palette::from_rgb(|i| [i, i, i]);
    let prepare = || {
        let keys = (0..2)
            .map(|frame| {
                let mut key = make_shp_key("PENDING", 0);
                key.frame = frame;
                ShpRasterKey {
                    key,
                    source: 0,
                    palette: 0,
                    infantry: false,
                    required: false,
                }
            })
            .collect();
        let work = ShpRasterWork {
            keys,
            sources: vec![Some(ShpRasterSource::Found(FoundShp {
                data: bytes.clone(),
                name: "PENDING.SHP".into(),
                draw_offsets: (0, 0),
            }))],
            render_palettes: vec![palette.clone()],
            rows: ShpPalettes::default(),
            harvest_overlay: None,
            decoded: None,
            max_rows: gpu.device.limits().max_texture_dimension_2d,
        };
        PreparedSpriteAtlas::Raster(work, empty_upload(true))
    };
    let expected = prepare()
        .finish(&gpu.device, &gpu.queue, &batch)
        .unwrap()
        .unwrap();
    let mut pending = prepare()
        .start_loading(&gpu.device, &gpu.queue, &batch)
        .unwrap();
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    let actual = loop {
        if let std::task::Poll::Ready(atlas) =
            pending.poll(&gpu.device, &gpu.queue, &batch).unwrap()
        {
            break atlas.unwrap();
        }
        assert!(Instant::now() < deadline, "loading band did not retire");
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    assert_eq!(actual.sprite_count(), expected.sprite_count());
    assert_eq!(actual.page_count(), expected.page_count());
    for (actual, expected) in actual.pages.iter().zip(&expected.pages) {
        let size = [actual.texture.width, actual.texture.height];
        assert_eq!(size, [expected.texture.width, expected.texture.height]);
        assert_eq!(
            gpu.read_uint_texels(&actual.texture.view, [0, 0], size),
            gpu.read_uint_texels(&expected.texture.view, [0, 0], size)
        );
    }
}

/// An upload with no bookkeeping of its own; `initial` for a map-load build.
fn empty_upload(initial: bool) -> ShpAtlasUpload {
    ShpAtlasUpload {
        started: Instant::now(),
        initial,
        registered_effects: EffectRegistry::default(),
        make_frame_counts: HashMap::new(),
        active_anim_frame_counts: HashMap::new(),
        object_shp_frame_counts: HashMap::new(),
        building_type_bounds: HashMap::new(),
        shp_files: HashMap::new(),
        projectile_files: HashMap::new(),
        new_objects: HashSet::new(),
        new_remaps: HashSet::new(),
        load_harvest_overlay: false,
        pictures: Default::default(),
        picture_unrenderable: Vec::new(),
        picture_batches: Default::default(),
    }
}

#[test]
#[ignore = "requires a wgpu adapter; atlas growth publishing"]
fn a_growth_that_changes_no_atlas_is_not_published() {
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    // A live refresh whose required frame has no source is abandoned.
    let work = ShpRasterWork {
        keys: vec![ShpRasterKey {
            key: make_shp_key("MISSING", 0),
            source: 0,
            palette: 0,
            infantry: false,
            required: true,
        }],
        sources: vec![None],
        render_palettes: vec![Palette::from_rgb(|i| [i, i, i])],
        rows: ShpPalettes::default(),
        harvest_overlay: None,
        decoded: None,
        max_rows: gpu.device.limits().max_texture_dimension_2d,
    };
    let mut growth = crate::render::entity_atlas_growth::EntityAtlasGrowth::default();
    growth.grow_sprites_for_test(work, empty_upload(false));
    // Captures publish waiting and restart growths after each publish, so a
    // growth that changed nothing must not count or it restarts for ever.
    assert!(!growth.publish(&gpu.device, &gpu.queue, &batch, &mut None, true));
    assert_eq!(growth.published(), 0);
    assert!(!growth.running());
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

/// A map-load raster whose required cell-drawer frame has no source is the
/// load's error, which names the animation.
#[test]
fn a_map_load_raster_missing_a_required_frame_is_an_error() {
    let work = ShpRasterWork {
        keys: vec![ShpRasterKey {
            key: make_shp_key("MISSING", 0),
            source: 0,
            palette: 0,
            infantry: false,
            required: true,
        }],
        sources: vec![None],
        render_palettes: vec![Palette::from_rgb(|i| [i, i, i])],
        rows: ShpPalettes::default(),
        harvest_overlay: None,
        decoded: None,
        max_rows: 8192,
    };
    let failure = empty_upload(true)
        .drawn(work.render())
        .err()
        .expect("a missing required frame abandons the build");
    assert!(failure.contains("[MISSING]"), "{failure}");
}

/// A map-load build whose map binds a terrain animation with no SHP is
/// abandoned with a message, before any GPU work.
#[test]
fn a_map_load_build_missing_a_cell_drawer_shp_is_abandoned() {
    let ini = crate::rules::ini_parser::IniFile::from_str("[General]\nDamageFireTypes=\n");
    let mut rules = RuleSet::from_ini(&ini).expect("rules");
    let directory = StoredFrameTestDirectory::new();
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let mut art = ArtRegistry::from_ini(&ini);
    art.bind_scheduler_anim_assets(&["NO_SHP_FALLS".into()], &assets, "TEM", "TEMPERATE");
    rules.replace_art_registry_for_test(art);
    let prepared = prepare_sprite_atlas(
        8192,
        &crate::sim::entity_store::EntityStore::new(),
        &assets,
        &Palette::from_rgb(|i| [i, i, i]),
        "tem",
        "TEMPERATE",
        Some(&rules),
        Some(rules.art()),
        &HouseColorMap::new(),
        &[],
        &HashSet::new(),
        &HashSet::from(["NO_SHP_FALLS".to_string()]),
        &HashSet::new(),
        None,
        None,
        None,
    );
    let PreparedSpriteAtlas::Abandoned(failure) = prepared else {
        panic!("a map load with a missing cell-drawer SHP is abandoned");
    };
    assert!(failure.contains("[NO_SHP_FALLS]"), "{failure}");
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
        crate::sim::game_entity::GameEntity::test_default(1, type_id, "Americans", 5, 5);
    entity.set_category_for_test(category);
    entity.set_is_voxel_for_test(false);
    let mut store = crate::sim::entity_store::EntityStore::new();
    store.insert(entity);
    (store, crate::sim::intern::test_interner())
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
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target");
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
        crate::sim::game_entity::GameEntity::test_default(2, "YAMOBILE", "Americans", 6, 5);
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
        for color in [HouseColorIndex(1), HouseColorIndex(2)] {
            register_building_anim(
                &mut needed,
                &mut counts,
                &mut files,
                &assets,
                &art,
                "YATEST",
                2,
                color,
                "tem",
                "TEMPERATE",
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
pub(crate) struct NativePaletteProbe {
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
pub(crate) fn native_probe_rgb(index: u8) -> [u8; 3] {
    [index, index.wrapping_mul(73), 255 - index]
}

/// The probe page in the native fixtures' palette.
pub(crate) fn native_palette_probe_page() -> NativePaletteProbe {
    palette_probe_page(&Palette::from_rgb(native_probe_rgb))
}

/// Real loose SHP decoding and palette registration, laid out on an atlas page.
pub(crate) fn palette_probe_page(palette: &Palette) -> NativePaletteProbe {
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
        &AresCustomPalettes::default(),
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

#[test]
fn deployed_anim_palette_and_atlas_coverage_share_the_frozen_house() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::anim_class::AnimRemap;
    use crate::sim::components::AnimClassSpawnDescriptor;
    use crate::sim::world::Simulation;
    use crate::util::fixed_math::SimFixed;

    let art_ini = IniFile::from_str("[DEPLOY]\nRate=9\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[Animations]\n0=DEPLOY\n"),
        &art_ini,
    )
    .expect("deploy animation rules");
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("DEPLOY", 3);
    rules.install_art_fixture(art);
    let mut sim = Simulation::new();
    let mut atlas = SpriteAtlas::new(Vec::new(), HashMap::new(), ShpPalettes::default());
    let colors = HouseColorMap::from([("Americans".to_string(), HouseColorIndex(3))]);
    assert!(atlas_covers_anim_remaps(Some(&atlas), &sim, &colors));
    let house = sim.intern("Americans");
    let palette = sim.intern("lib");
    let type_id = sim.intern("DEPLOY");
    let spawn = |sim: &mut Simulation| {
        sim.spawn_anim_object(
            &rules,
            AnimClassSpawnDescriptor::new(
                type_id,
                10,
                10,
                SimFixed::from_num(128),
                SimFixed::from_num(128),
                0,
            ),
        )
        .expect("deploy animation constructs")
    };
    let deployed = spawn(&mut sim);
    let cell = spawn(&mut sim);
    let wreck = spawn(&mut sim);
    assert!(atlas_covers_anim_remaps(Some(&atlas), &sim, &colors));
    // The tick's atlas check has seen the anims before their palettes.
    let mut check = crate::render::entity_atlas_growth::EntityAtlasCheck::default();
    check.note(sim.take_looks());
    check.checked(&sim, &colors);
    assert!(
        sim.anims_mut_for_test()
            .set_anim_house_remap(deployed, house)
    );
    assert!(
        sim.anims_mut_for_test()
            .set_anim_remap(cell, AnimRemap::ColorScheme(HouseColorIndex(5)),)
    );
    assert!(
        sim.anims_mut_for_test()
            .set_anim_remap(wreck, AnimRemap::ExtraBuildingScheme { house, palette })
    );
    check.note(sim.take_looks());
    assert!(
        check.finds_miss(&sim, Some(&rules), Some(&atlas), None, &colors),
        "producer palette assignment must request a refresh without an entity change"
    );
    assert!(!atlas_covers_anim_remaps(None, &sim, &colors));
    assert_eq!(
        sim.anim(deployed).unwrap().remap(),
        Some(AnimRemap::House(house))
    );
    assert_eq!(
        anim_remap_color(sim.anim(deployed).unwrap(), sim.interner(), &colors),
        Some(HouseColorIndex(3))
    );
    let remaps = collect_anim_remap_base_keys(&sim, &colors);
    let selected = ShpPaletteContext::AnimScheme;
    assert_eq!(
        remaps,
        HashSet::from([
            ("DEPLOY".to_string(), selected, HouseColorIndex(3)),
            ("DEPLOY".to_string(), selected, HouseColorIndex(5)),
            (
                "DEPLOY".to_string(),
                ShpPaletteContext::ExtraScheme(palette),
                HouseColorIndex(3)
            ),
        ])
    );
    let mut keys = HashSet::new();
    let effects = EffectRegistry {
        frames: HashMap::from([("DEPLOY".to_string(), ("DEPLOY".to_string(), 3))]),
        type_ids: HashSet::from(["DEPLOY".to_string()]),
    };
    insert_anim_remap_frame_keys(&mut keys, &effects, &remaps);
    assert_eq!(keys.len(), 9);
    assert!(keys.iter().all(|key| {
        key.frame < 3
            && match key.palette_context {
                ShpPaletteContext::AnimScheme => {
                    matches!(key.house_color, HouseColorIndex(3 | 5))
                }
                ShpPaletteContext::ExtraScheme(name) => {
                    name == palette && key.house_color == HouseColorIndex(3)
                }
                _ => false,
            }
    }));
    atlas.covered_anim_remaps.extend(remaps.iter().cloned());
    assert!(
        atlas_covers_anim_remaps(Some(&atlas), &sim, &colors),
        "covered live animations do not request another upload"
    );

    let bytes = save_codec::serialize(&sim).expect("save frozen animation remaps");
    let restored: Simulation = save_codec::deserialize(&bytes).expect("restore animation remaps");
    assert_eq!(collect_anim_remap_base_keys(&restored, &colors), remaps);
    assert_eq!(
        restored.anim(deployed).unwrap().remap(),
        Some(AnimRemap::House(house))
    );
    assert_eq!(
        restored.anim(wreck).unwrap().remap(),
        Some(AnimRemap::ExtraBuildingScheme { house, palette })
    );
}

#[test]
fn object_and_remap_coverage_are_separate_and_follow_the_world() {
    let (world, interner) = one_object_world("CRATE_SPARK", EntityCategory::Structure);
    let colors = HouseColorMap::from([("Americans".to_string(), HouseColorIndex(3))]);
    let remap = HashSet::from([(
        "CRATE_SPARK".to_string(),
        ShpPaletteContext::SelectedScheme,
        HouseColorIndex(3),
    )]);
    let none = HashSet::new();
    let covers = |atlas: Option<&SpriteAtlas>, remaps| {
        atlas_covers_world(atlas, &world, &colors, &[], remaps, Some(&interner))
    };
    assert!(
        !covers(None, &none),
        "no atlas yet, and the world draws a sprite"
    );

    let mut atlas = SpriteAtlas::new(Vec::new(), HashMap::new(), ShpPalettes::default());
    assert!(!covers(Some(&atlas), &none));
    atlas
        .covered_objects
        .entry("CRATE_SPARK".to_string())
        .or_default()
        .insert(HouseColorIndex(3));
    assert!(covers(Some(&atlas), &none));
    assert!(
        !covers(Some(&atlas), &remap),
        "a coincident entity must not suppress animation preload"
    );
    atlas.covered_anim_remaps.extend(remap.iter().cloned());
    assert!(
        covers(Some(&atlas), &remap),
        "loaded animation must not force repeated atlas uploads"
    );

    let recoloured = HouseColorMap::from([("Americans".to_string(), HouseColorIndex(4))]);
    assert!(
        !atlas_covers_world(
            Some(&atlas),
            &world,
            &recoloured,
            &[],
            &remap,
            Some(&interner)
        ),
        "a new house colour is a new pair"
    );
    assert!(
        !atlas_covers_world(
            Some(&atlas),
            &world,
            &colors,
            &["GACNST"],
            &remap,
            Some(&interner)
        ),
        "deploy targets are pairs in every house colour"
    );
}

#[test]
fn a_collected_pair_is_covered_even_when_nothing_of_it_is_drawable() {
    // A type whose frame 0 is empty or whose SHP is missing has no atlas entry
    // at all. Coverage by collected pairs keeps it from forcing a refresh on
    // every check, as a frame-0 entry probe would.
    let (world, interner) = one_object_world("NOSHAPE", EntityCategory::Structure);
    let colors = HouseColorMap::from([("Americans".to_string(), HouseColorIndex(1))]);
    let mut atlas = SpriteAtlas::new(Vec::new(), HashMap::new(), ShpPalettes::default());
    let covers = |atlas: &SpriteAtlas| {
        atlas_covers_world(
            Some(atlas),
            &world,
            &colors,
            &[],
            &HashSet::new(),
            Some(&interner),
        )
    };
    atlas.unrenderable.insert(make_shp_key("NOSHAPE", 0));
    assert!(!covers(&atlas));
    atlas
        .covered_objects
        .entry("NOSHAPE".to_string())
        .or_default()
        .insert(HouseColorIndex(1));
    assert!(covers(&atlas));
    assert!(atlas.get(&make_shp_key("NOSHAPE", 0)).is_none());
}

#[test]
fn live_growth_buffers_unique_frames_within_the_byte_budget() {
    let frames = [([3, 2], 7), ([4, 3], 11)];
    let source = ShpSource::decode(
        std::sync::Arc::<[u8]>::from(raw_shp(&frames)).into(),
        "growth fixture".into(),
        (0, 0),
    )
    .unwrap();
    let palette = Palette::from_rgb(|i| [i, i, i]);
    let mut palettes = ShpPalettes::default();
    let mut sprite = |name, frame| {
        let mut key = make_shp_key(name, 0);
        key.frame = frame;
        render_shp_key(&source, &palette, false, &key, None, &mut palettes).unwrap()
    };
    let mut sprites = [sprite("FIRST", 0), sprite("ALIAS", 0), sprite("LARGE", 1)];
    predecode_growth_indices(&mut sprites, 12);
    assert_eq!(sprites[0].decoded_indices.as_deref(), Some(&[7; 6][..]));
    assert!(sprites[1].decoded_indices.is_none());
    assert!(sprites[2].decoded_indices.is_none());
    assert!(matches!(sprites[0].upload_indices(), std::borrow::Cow::Borrowed(_)));
    assert_eq!(sprites[2].upload_indices().as_ref(), &[11; 12]);
}

#[test]
fn chunked_raster_keeps_shared_source_decoded_across_chunk_boundaries() {
    let bytes: SharedBytes = std::sync::Arc::<[u8]>::from(raw_shp(&[
        ([2, 2], 1),
        ([2, 2], 2),
        ([2, 2], 3),
        ([2, 2], 4),
    ]))
    .into();
    let palette = Palette::from_rgb(|i| [i, i, i]);
    let mut keys = Vec::new();
    for house in [HouseColorIndex(0), HouseColorIndex(1)] {
        for frame in 0..4u16 {
            let mut key = make_shp_key("SPLIT", 0);
            key.frame = frame;
            key.house_color = house;
            keys.push(ShpRasterKey {
                key,
                source: 0,
                palette: 0,
                infantry: true,
                required: false,
            });
        }
    }
    let mut work = ShpRasterWork {
        keys,
        sources: vec![Some(ShpRasterSource::Found(FoundShp {
            data: bytes,
            name: "SPLIT.SHP".into(),
            draw_offsets: (0, 0),
        }))],
        render_palettes: vec![palette],
        rows: ShpPalettes::default(),
        harvest_overlay: None,
        decoded: None,
        max_rows: 8192,
    };
    let mut drawn_keys = HashSet::new();
    let mut unrenderable = Vec::new();
    while let Some((rendered, bad, _)) = work.draw_next(3).unwrap() {
        drawn_keys.extend(rendered.into_iter().map(|s| (s.key.house_color, s.key.frame)));
        unrenderable.extend(bad);
    }
    assert!(
        unrenderable.is_empty(),
        "keys split across chunks must stay renderable: {unrenderable:?}"
    );
    for house in [HouseColorIndex(0), HouseColorIndex(1)] {
        for frame in 0..4u16 {
            assert!(
                drawn_keys.contains(&(house, frame)),
                "missing ({house:?}, frame {frame}) after chunked raster"
            );
        }
    }
}

#[test]
#[ignore = "requires a wgpu adapter; actual growth-page uploads"]
fn refreshed_sprites_upload_to_a_growth_page_and_leave_resident_ones_in_place() {
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    // One raw frame a sprite, filled with its palette index.
    let frames = [([3, 2], 7), ([4, 3], 11), ([2, 5], 9)];
    let shp = raw_shp(&frames);
    let source_digest = ShpSource::decode(
        std::sync::Arc::<[u8]>::from(shp.as_slice()).into(),
        "growth fixture".into(),
        (0, 0),
    )
    .unwrap()
    .source_digest;
    let sprite = |type_id: &str, frame: usize, palette| RenderedShpSprite {
        decoded_indices: None,
        key: make_shp_key(type_id, 0),
        palette,
        shp: std::sync::Arc::<[u8]>::from(shp.as_slice()).into(),
        source_digest,
        frame,
        width: frames[frame].0[0],
        height: frames[frame].0[1],
        offset_x: 0.0,
        offset_y: 0.0,
        canvas_rect: [
            0.0,
            0.0,
            frames[frame].0[0] as f32,
            frames[frame].0[1] as f32,
        ],
        extended: false,
    };
    let resident_palette = Palette::from_rgb(|i| [i, 255 - i, 7]);
    let new_palette = Palette::from_rgb(|i| [3, i, i / 2]);
    let mut palettes = ShpPalettes::default();
    let resident_row = palettes.row(&resident_palette).unwrap();
    let mut atlas = pack_sprites(
        &gpu.device,
        &gpu.queue,
        &batch,
        vec![sprite("RESIDENT", 0, resident_row)],
        palettes,
    );
    let resident = *atlas.get(&make_shp_key("RESIDENT", 0)).unwrap();
    let rows_texture = atlas.palettes.texture.clone().unwrap();

    // A refresh renders against a copy of the atlas's palettes, which a new
    // house colour extends by a row.
    let mut palettes = atlas.palettes.clone();
    let new_row = palettes.row(&new_palette).unwrap();
    assert_eq!(palettes.row(&resident_palette), Some(resident_row));
    atlas.append_sprites(
        &gpu.device,
        &gpu.queue,
        &batch,
        vec![sprite("WIDE", 1, new_row), sprite("TALL", 2, resident_row)],
        palettes,
    );

    assert_eq!(
        atlas.page_count(),
        2,
        "one growth page after the packed one"
    );
    let after = *atlas.get(&make_shp_key("RESIDENT", 0)).unwrap();
    assert_eq!(
        (after.page, after.uv_origin, after.uv_size),
        (resident.page, resident.uv_origin, resident.uv_size),
        "resident sprites never move"
    );
    assert_eq!(after.source_palette, resident_row + 1);
    assert!(
        atlas.palettes.texture.as_ref() == Some(&rows_texture),
        "resident pages keep binding the palette rows the refresh wrote"
    );
    let reference = {
        use wgpu::util::DeviceExt;
        let rows = [resident_palette, new_palette].map(|palette| palette.to_rgba_bytes());
        gpu.device
            .create_texture_with_data(
                &gpu.queue,
                &wgpu::TextureDescriptor {
                    label: None,
                    size: crate::render::terrain_draw_gpu_tests::extent([256, 2]),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    #[cfg(not(target_os = "horizon"))]
                    texture_binding_view_dimension: None,
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &rows.concat(),
            )
            .create_view(&Default::default())
    };
    assert_eq!(
        gpu.read_float_texels(&rows_texture.1, [0, 0], [256, 2]),
        gpu.read_float_texels(&reference, [0, 0], [256, 2]),
        "the pack uploaded the resident row and the refresh appended the new one"
    );
    let growth = atlas.growth.as_ref().expect("growth page");
    let page = &atlas.pages[growth.page].texture;
    let indices = atlas.growth_indices[&growth.page].create_view(&Default::default());
    for (type_id, index, size, origin, row) in [
        // Tallest first: TALL opens the shelf, WIDE follows after 1px padding.
        ("TALL", 9u8, [2u32, 5u32], [0u32, 0u32], resident_row),
        ("WIDE", 11, [4, 3], [3, 0], new_row),
    ] {
        let entry = atlas.get(&make_shp_key(type_id, 0)).unwrap();
        assert_eq!(usize::from(entry.page), growth.page);
        assert_eq!(entry.source_palette, row + 1, "{type_id} palette row");
        assert_eq!(
            [
                (entry.uv_origin[0] * page.width as f32).round() as u32,
                (entry.uv_origin[1] * page.height as f32).round() as u32,
            ],
            origin
        );
        assert_eq!(entry.pixel_size, size.map(|v| v as f32));
        assert_eq!(
            gpu.read_uint_texels(&indices, origin, size),
            vec![index; (size[0] * size[1]) as usize],
            "{type_id} indices uploaded to its rectangle"
        );
    }
}

#[test]
#[ignore = "requires a wgpu adapter; actual band uploads"]
fn map_load_pages_upload_in_shelf_bands_decoding_each_sprite_frame() {
    // Shelves at rows 0, 4 and 7 of a 10x8 page, as the pack lays them out.
    // A zero- or one-byte band uploads each shelf on its own, 31 bytes (one
    // past the first shelf's 30) the first two shelves together, and an
    // unbounded band all of them in one write; each must decode every
    // sprite's frame onto its rectangle and leave the rest zero.
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let palette_rows = ShpPalettes::default().upload(&gpu.device, &gpu.queue);
    let size = [10u32, 8];
    let shelves: [(u8, [u32; 2], [u32; 2]); 4] = [
        (1, [4, 3], [0, 0]),
        (2, [3, 2], [5, 0]),
        (3, [6, 2], [0, 4]),
        (4, [2, 1], [0, 7]),
    ];
    let mut expected = vec![0u8; (size[0] * size[1]) as usize];
    for &(index, [width, height], [x, y]) in &shelves {
        for row in y..y + height {
            let start = (row * size[0] + x) as usize;
            expected[start..start + width as usize].fill(index);
        }
    }
    let shp = raw_shp(&shelves.map(|(index, size, _)| (size, index)));
    let source_digest = ShpSource::decode(
        std::sync::Arc::<[u8]>::from(shp.as_slice()).into(),
        "band fixture".into(),
        (0, 0),
    )
    .unwrap()
    .source_digest;
    for band_bytes in [0, 1, 31, u64::MAX] {
        let sprites: Vec<RenderedShpSprite> = shelves
            .iter()
            .enumerate()
            .map(|(frame, &(index, [width, height], _))| RenderedShpSprite {
                decoded_indices: None,
                key: make_shp_key(&format!("SHELF{index}"), 0),
                palette: 0,
                shp: std::sync::Arc::<[u8]>::from(shp.as_slice()).into(),
                source_digest,
                frame,
                width,
                height,
                offset_x: 0.0,
                offset_y: 0.0,
                canvas_rect: [0.0, 0.0, width as f32, height as f32],
                extended: false,
            })
            .collect();
        let placed: Vec<(usize, [u32; 2])> = shelves
            .iter()
            .enumerate()
            .map(|(idx, &(_, _, origin))| (idx, origin))
            .collect();
        let (_, indices) = batch.create_indexed_page(&gpu.device, size[0], size[1], &palette_rows);
        upload_shelves(
            &gpu.device,
            &gpu.queue,
            &indices,
            &sprites,
            &placed,
            band_bytes,
        );
        assert_eq!(
            gpu.read_uint_texels(&indices.create_view(&Default::default()), [0, 0], size),
            expected,
            "band {band_bytes}: sprites on their rectangles, zero elsewhere"
        );
    }
}

#[test]
#[ignore = "requires retail archives; animation registration and drawing must use the same physical file"]
fn retail_animations_render_from_the_file_their_frames_are_counted_in() {
    // Registration and drawing share the reached AnimType image owner,
    // independently of any same-named Techno. Compare real retail sources.
    //
    // Run: RA2_DIR=<retail root> cargo test -p vera20k --lib \
    //     retail_animations_render_from_the_file -- --ignored --nocapture
    let root = std::env::var("RA2_DIR")
        .ok()
        .filter(|path| !path.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            crate::util::config::GameConfig::load()
                .expect("set RA2_DIR or provide config.toml for this ignored test")
                .paths
                .ra2_dir
        });
    let scenario =
        crate::headless_scenario::load(&root, "Dustbowl.mmx", 0x0B21_D6E5).expect("Dustbowl loads");
    let mut assets =
        AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).expect("retail archives");
    let theater_name = scenario.map.header.theater.clone();
    let theater =
        crate::map::theater::load_theater(&mut assets, &theater_name).expect("theater loads");
    let rules = &scenario.runtime.resources.rules;
    let art = rules.art();

    let mut names: std::collections::BTreeSet<String> =
        collect_effect_names(rules).into_iter().collect();
    names.extend(art.building_anim_roots());
    let mut unreachable = Vec::new();
    for name in &names {
        let candidates =
            effect_anim_shp_candidates(name, Some(art), theater.extension, &theater_name);
        let Some((counted, _)) = find_shp(&assets, &candidates) else {
            continue;
        };
        let object = load_shp_source(
            &assets,
            name,
            None,
            theater.extension,
            &theater_name,
            Some(rules),
            Some(art),
            ShpImageKind::Animation,
        )
        .map(|source| source.found_name);
        if object.as_deref() != Some(counted) {
            unreachable.push(format!(
                "{name}: counted in {counted}, object naming {object:?}"
            ));
        }
    }
    eprintln!(
        "{} of {} animation sources on {theater_name} disagree:\n{}",
        unreachable.len(),
        names.len(),
        unreachable.join("\n")
    );
    assert!(
        unreachable.is_empty(),
        "every registered animation must decode the file its frames were counted in"
    );
}

#[test]
fn animation_atlas_candidates_keep_exact_type_image_and_skip_unread_d() {
    let mut art = ArtRegistry::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[ FX]\nImage=REAL\n[FX]\nImage=WRONG\n",
    ));
    art.apply_anim_type_read_states(&[(" FX".to_owned(), true), ("D".to_owned(), false)]);
    assert_eq!(
        effect_anim_shp_candidates(" FX", Some(&art), "TEM", "TEMPERATE"),
        vec!["REAL.SHP", "RGAL.SHP", "REAL.TEM"]
    );
    assert_eq!(
        effect_anim_shp_candidates("FX", Some(&art), "TEM", "TEMPERATE"),
        vec!["WRONG.SHP", "WGONG.SHP", "WRONG.TEM"]
    );
    assert!(effect_anim_shp_candidates("D", Some(&art), "TEM", "TEMPERATE").is_empty());
}

#[test]
#[ignore = "requires a wgpu adapter; separate native Particle, Techno and saved unread Anim images"]
fn cell_anim_keeps_particle_and_object_images_independent_across_load() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

    let directory = StoredFrameTestDirectory::new();
    std::fs::write(
        directory.0.join("FX.SHP"),
        raw_shp(&[([3, 2], 7), ([3, 2], 7)]),
    )
    .unwrap();
    std::fs::write(
        directory.0.join("E1.SHP"),
        raw_shp(&[([2, 2], 8), ([2, 2], 8)]),
    )
    .unwrap();
    std::fs::write(directory.0.join("ANIM.PAL"), [1u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(&directory.0);
    let art = IniFile::from_str("[FX]\nRate=1\n[E1]\nFoundation=1x1\n");
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[BuildingTypes]\n0=FX\n[FX]\nImage=E1\n\
         [Particles]\n0=P\n[P]\nImage=FX\n\
         [OverlayTypes]\n0=OV\n[OV]\nLand=Clear\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[OV]\nCellAnim=FX\n"),
    );
    let mut processed = layers.process_with_fixed_art(&art).unwrap();
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let palette = Palette::from_rgb(|_| [4, 4, 4]);
    let colors = HouseColorMap::from([("Americans".to_owned(), HouseColorIndex(0))]);
    for saved in [false, true] {
        if saved {
            processed
                .restore_object_image_loads_for_test("TEMPERATE")
                .unwrap();
        }
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        rules.bind_anim_class_assets(&["FX".into()], &assets, "TEM", "TEMPERATE");
        let catalog = crate::rules::effect_asset_catalog::EffectAssetCatalog::bind(
            &rules,
            &assets,
            "TEM",
            "TEMPERATE",
        );
        assert_eq!(catalog.raw_frame_count("FX"), Some(2));
        let atlas = build_sprite_atlas(
            &gpu.device,
            &gpu.queue,
            &batch,
            &Default::default(),
            &assets,
            &palette,
            "TEM",
            "TEMPERATE",
            Some(&rules),
            Some(rules.art()),
            &colors,
            &["FX"],
            &Default::default(),
            &Default::default(),
            &Default::default(),
            Some(&palette),
            None,
            None,
        )
        .unwrap();
        let key = |context| ShpSpriteKey {
            palette_context: context,
            type_id: "FX".into(),
            facing: 0,
            frame: 0,
            house_color: HouseColorIndex(0),
        };
        assert_eq!(
            atlas
                .get(&key(ShpPaletteContext::Legacy))
                .unwrap()
                .pixel_size,
            [2.0, 2.0]
        );
        assert_eq!(
            atlas
                .get(&key(ShpPaletteContext::Particle))
                .unwrap()
                .pixel_size,
            [3.0, 2.0]
        );
        let anim = atlas.get(&key(ShpPaletteContext::GlobalAnim));
        if saved {
            assert_eq!(
                anim.unwrap().pixel_size,
                [3.0, 2.0],
                "AnimTypeLoad428855 uses FX.SHP, not Techno Image=E1"
            );
            let config = rules.art().anim_runtime_config("FX").unwrap();
            assert_eq!(
                (config.end, config.loop_end, config.middle_frame),
                (0, 0, Some(0))
            );
        } else {
            assert!(anim.is_none(), "fresh ctor-only Anim has no shape");
        }
    }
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
            "[FIRST]\nPalette=first\nImage=A\nBuildup=AMK\n[EMPTY]\nImage=A\nBuildup=AMK\n\
         [B]\nPalette=second\nBuildup=BMK\n[MISS]\nPalette=absent\n[CELL]\nPalette=second\nTerrainPalette=yes\n[WRECK]\nEnd=2\n",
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
        let old_binding = first.pages[resident.page as usize]
            .texture
            .bind_group
            .clone();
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
        assert_ne!(
            first.pages[resident.page as usize].texture.bind_group,
            old_binding
        );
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
                let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                    &mut encoder,
                    &color,
                    &depth_view,
                );
                batch.draw_with_buffer_no_depth(
                    &mut pass,
                    &atlas.page(entry.page as usize).unwrap().texture,
                    buffer,
                    count,
                );
            }
            let read = gpu.read(&mut encoder, &target);
            gpu.finish(encoder, &[read], size).remove(0)
        };
        let high_pixels = draw(&atlas, &high);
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
        use crate::sim::world::Simulation;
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
