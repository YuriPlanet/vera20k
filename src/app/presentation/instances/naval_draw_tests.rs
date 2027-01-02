//! Physical AEGIS type -> production model/raster -> parent waterline input.
use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::render::sinking::SinkingWaterlines;
use crate::util::sha256::sha256_hex;

fn admission_corpus() -> serde_json::Value {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/naval_sinking_clip.json",
    ))
    .unwrap();
    corpus["admission"].clone()
}

fn native_draw_entity(input: &serde_json::Value) -> crate::sim::game_entity::GameEntity {
    let xyz: [i32; 3] = std::array::from_fn(|i| input["xyz"][i].as_i64().unwrap() as i32);
    let mut entity = crate::sim::game_entity::GameEntity::test_default(
        1,
        "AEGIS",
        "Americans",
        (xyz[0] / 256) as u16,
        (xyz[1] / 256) as u16,
    );
    entity.set_category_for_test(EntityCategory::Unit);
    entity
        .position
        .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(xyz[0] % 256));
    entity
        .position
        .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(xyz[1] % 256));
    entity.position.set_exact_z_leptons_for_test(Some(xyz[2]));
    entity
}

fn native_camera(input: &serde_json::Value) -> [f32; 2] {
    // VERA's common world-pixel frame adds15 to both object and camera Y.
    [
        input["camera"][0].as_i64().unwrap() as f32,
        input["camera"][1].as_i64().unwrap() as f32 + TILE_HEIGHT / 2.0,
    ]
}

/// `unit_draw_anchor` with the battlefield at the frame's corner, `viewport`
/// across, and the render view the battlefield.
fn anchor_in(
    entity: &crate::sim::game_entity::GameEntity,
    camera: [f32; 2],
    viewport: [f32; 2],
    shadow_anchor: Option<[f32; 2]>,
) -> Option<[f32; 2]> {
    let record = ObjectRecord::of_test(entity);
    unit_draw_anchor(
        &record,
        record.pose.screen,
        crate::app::presentation::instances::LocalTacticalView::from_corner_size(camera, viewport),
        [camera[0], camera[1], viewport[0], viewport[1]],
        shadow_anchor,
    )
}

#[test]
fn sinking_unit_draw_admission_matches_original_projection_boundaries() {
    let corpus = admission_corpus();
    let rows = corpus["cases"].as_array().unwrap();
    assert_eq!(rows.len(), 15);
    for row in rows {
        let input = &row["input"];
        let entity = native_draw_entity(input);
        let viewport = std::array::from_fn(|i| input["viewport"][i].as_i64().unwrap() as f32);
        let camera = native_camera(input);
        let anchor = anchor_in(&entity, camera, viewport, None);
        assert_eq!(
            anchor.is_some(),
            row["output"]["admitted"].as_bool().unwrap(),
            "{row}"
        );
        if let Some(anchor) = anchor {
            assert_eq!(
                [anchor[0] - camera[0], anchor[1] - camera[1]],
                std::array::from_fn(|i| row["output"]["body_anchor"][i].as_i64().unwrap() as f32)
            );
        }
    }
}

#[test]
fn visible_ground_shadow_keeps_high_aircraft_in_the_draw_plan() {
    let mut entity = crate::sim::game_entity::GameEntity::test_default_of_category(
        1,
        "ORCA",
        "Americans",
        10,
        10,
        EntityCategory::Aircraft,
    );
    entity.position.set_exact_z_leptons_for_test(Some(10000));
    let camera = [-320.0, 215.0];
    let viewport = [640.0, 480.0];
    assert!(anchor_in(&entity, camera, viewport, None).is_none());
    assert!(anchor_in(&entity, camera, viewport, Some([0.0, 330.0])).is_some());
    assert!(anchor_in(&entity, [5000.0, 5000.0], viewport, Some([0.0, 330.0])).is_none());
}

#[test]
fn a_ships_rolled_hull_and_turret_turn_together_and_grapple_snaps() {
    use crate::sim::components::DriveCoord;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::LocomotorState;
    let mut ship = GameEntity::test_default(8, "DEST", "Americans", 10, 10);
    ship.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Ship));
    let mut status = crate::sim::entity_store::HotStatus::default();
    status
        .lifecycle_mut_for_test()
        .set_object_alive_for_test(true);
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    let from = DriveCoord::cell(10, 10, 0);
    ship.position.put_location(from);
    let mut body_facing = crate::sim::movement::FacingClass::default();
    body_facing.snap(0xe000, 0);
    ship.barrel_facing = Some(crate::sim::movement::FacingClass::new(0xf000, 0));
    let mut motion = UnitMotion::default();
    let band = EntityDrawBand::Ground;
    motion.begin_draw(12, Some(1.), 1.5);
    let previous = ObjectRecord::of_test_in_with_hot(
        &ship,
        body_facing,
        status,
        None,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    let start = VehicleGeometry::read(&previous, band, 12, None, None, Some(&motion), || true);
    motion.drawn(ship.stable_id(), start.sample.unwrap());
    motion.commit_presented();
    ship.position.put_location(DriveCoord {
        x: from.x + 128,
        ..from
    });
    body_facing.snap(0x2000, 0);
    ship.barrel_facing.as_mut().unwrap().snap(0x1000, 0);
    let mut rocking = crate::sim::rocking::RockingState::default();
    rocking.set_angle_sideways(crate::util::fixed_math::SimFixed::from_num(-0.5));
    let current = ObjectRecord::of_test_in_with_hot_and_rocking(
        &ship,
        body_facing,
        status,
        None,
        crate::rules::ruleset::RuleSet::empty_for_test(),
        rocking,
    );
    motion.begin_draw(13, Some(0.5), 1.5);
    let mid = VehicleGeometry::read(&current, band, 13, None, None, Some(&motion), || true);
    assert_eq!(mid.xyz, [from.x + 64, from.y, 0]);
    assert_eq!((mid.pose.body, mid.pose.turret), (0, 0));
    assert_eq!(mid.pose.angles, [-0.25, 0.]);
    motion.drawn(ship.stable_id(), mid.sample.unwrap());
    motion.commit_presented();
    assert!(motion.intermediate_kinds().ship);

    ship.position.put_location(DriveCoord {
        x: from.x + 160,
        ..from
    });
    let mut grabbed = ObjectRecord::of_test_in_with_hot(
        &ship,
        body_facing,
        status,
        None,
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    grabbed.parasite_infested = true;
    motion.begin_draw(14, Some(0.), 1.5);
    let grapple = VehicleGeometry::read(&grabbed, band, 14, None, None, Some(&motion), || true);
    motion.begin_draw(14, Some(1.), 1.5);
    let settled = VehicleGeometry::read(&grabbed, band, 14, None, None, Some(&motion), || true);
    assert_eq!(grapple.pose, settled.pose);
    assert_eq!(
        crate::app::presentation::render_pose::RenderPose {
            screen: grabbed.pose.screen,
            ..grapple.pose
        },
        grabbed.pose
    );
}

#[test]
fn offscreen_first_sinking_draw_survives_descent_camera_pan_and_save_load() {
    use crate::sim::snapshot::GameSnapshot;
    let corpus = admission_corpus();
    let raster: [i32; 4] =
        std::array::from_fn(|i| corpus["aegis_cached_dirty"][i].as_i64().unwrap() as i32);
    let entry = UnitSpriteEntry {
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        pixel_size: [raster[2] as f32, raster[3] as f32],
        offset_x: (raster[0] - 128) as f32,
        offset_y: (raster[1] - 128) as f32,
        page: 0,
        native_draw_bounds: Some([raster[0] - 128, raster[1] - 128, raster[2], raster[3]]),
    };
    let mut cache = SinkingWaterlines::default();
    let mut sim = crate::sim::world::Simulation::new();
    sim.session_mut_for_test()
        .set_map_name_for_test("DRAW-ADMISSION.MAP".into());
    *sim.scenario_rng_mut_for_test() = crate::sim::rng::SimRng::new(0);
    let hash = sim.state_hash();
    for step in corpus["sequence"].as_array().unwrap() {
        let input = &step["input"];
        let entity = native_draw_entity(input);
        let viewport = std::array::from_fn(|i| input["viewport"][i].as_i64().unwrap() as f32);
        let anchor = anchor_in(&entity, native_camera(input), viewport, None)
            .expect("original Unit DrawIt admits this offscreen or camera-panned anchor");
        let bounds = composite_draw_bounds([(entry, anchor)]);
        let clip = cache.unit_draw(entity.stable_id(), true, bounds.raster_bottom());
        let expected = step["output"]["waterline_after"].as_i64().unwrap() as i16 + 15;
        assert_eq!(cache.saved(), [(entity.stable_id(), expected)]);
        let native_clips = !step["output"]["calls"].as_array().unwrap().is_empty();
        assert_eq!(clip, native_clips.then_some(expected));
        let mut draw = DrawState::default();
        crate::render::sinking::apply_waterline_clip(&mut draw, clip);
        assert_eq!(
            draw.fx_flags & crate::render::draw_state::FX_SINKING_CLIP != 0,
            native_clips
        );
        if native_clips {
            assert_eq!(
                draw.sinking_row - native_camera(input)[1],
                step["output"]["clip"][3].as_i64().unwrap() as f32
            );
        }
        // Use the app's actual neutral snapshot supplement between draws.
        let bytes = GameSnapshot::save_validated_with_presentation(
            &sim,
            1,
            2,
            "offscreen sinking",
            3,
            &cache.saved(),
            &[],
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let mut loaded = GameSnapshot::load_validated(&bytes, 1, 2, "DRAW-ADMISSION.MAP").unwrap();
        let waterlines = std::mem::take(&mut loaded.sinking_waterlines);
        assert_eq!(loaded.into_simulation_for_test().state_hash(), hash);
        cache.clear();
        cache.restore(waterlines);
    }
}

#[test]
#[ignore = "requires physical Shrapnel map, retail AEGIS/HVA/VPL and original draw observations"]
fn retail_aegis_raster_and_parent_waterline_match_original_ship_draw() {
    let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap());
    let map = std::env::var("VERA20K_SHRAPNEL_MAP").unwrap_or_else(|_| "XShrapnel.MAP".into());
    let scene = crate::headless_scenario::load(&retail, &map, 0x0B21_D6E5).unwrap();
    let rules = &scene.runtime.resources.rules;
    let assets = crate::assets::asset_manager::AssetManager::new(
        &retail,
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/naval_draw_bounds.json",
    ))
    .unwrap();
    for (name, provenance) in corpus["files"].as_object().unwrap() {
        let bytes = assets.get_ref(name).unwrap();
        assert_eq!(
            bytes.len() as u64,
            provenance["bytes"].as_u64().unwrap(),
            "{name}"
        );
        assert_eq!(
            sha256_hex(bytes),
            provenance["sha256"].as_str().unwrap(),
            "{name}"
        );
    }
    let object = rules.object("AEGIS").unwrap();
    assert_eq!(
        object.image,
        corpus["reader"]["layers"][2]["after"].as_str().unwrap()
    );
    assert!(rules.art().get(&object.image).unwrap().voxel);
    assert!(!object.has_turret);
    let model = crate::render::unit_atlas::UnitModel::load(&assets, "AEGIS", Some(rules)).unwrap();
    let vpl = crate::assets::vpl_file::VplFile::from_bytes(assets.get_ref("VOXELS.VPL").unwrap())
        .unwrap();
    for row in corpus["cases"].as_array().unwrap() {
        let facing = row["input"]["facing_step32"].as_u64().unwrap() as u8 * 8;
        let key = UnitSpriteKey {
            type_id: "AEGIS".into(),
            turret_index: 0,
            facing,
            layer: VxlLayer::Composite,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        let (sprite, native_draw_bounds) = model
            .render(&key, Some(&vpl), None, &mut None, false)
            .unwrap();
        let rect: [i32; 6] =
            std::array::from_fn(|i| row["native_rect"][i].as_i64().unwrap() as i32);
        assert_eq!(
            native_draw_bounds,
            Some([rect[0], rect[1], rect[4], rect[5]]),
            "facing{facing}"
        );
        let mut canonical = vec![0; 65536];
        let left = sprite.offset_x as i32 + rect[2] - rect[0];
        let top = sprite.offset_y as i32 + rect[3] - rect[1];
        for y in 0..sprite.height as i32 {
            for x in 0..sprite.width as i32 {
                let byte = sprite.palette_indices[(y as u32 * sprite.width + x as u32) as usize];
                if byte != 0 {
                    canonical[((top + y) * 256 + left + x) as usize] = byte;
                }
            }
        }
        assert_eq!(
            sha256_hex(&canonical),
            row["pixels_sha256"].as_str().unwrap(),
            "facing{facing} physical raster"
        );
        let entry = UnitSpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [sprite.width as f32, sprite.height as f32],
            offset_x: sprite.offset_x,
            offset_y: sprite.offset_y,
            page: 0,
            native_draw_bounds,
        };
        // Original packet supplies camera1000 and draw anchor200. The app
        // composes their world row first; no source-crop Y participates.
        let bounds = composite_draw_bounds([(entry, [0.0, 1200.0])]);
        let [_, y, _, height] = bounds.native.unwrap();
        let mut cache = SinkingWaterlines::default();
        assert_eq!(cache.unit_draw(1, true, Some(y + height)), None);
        let expected = row["first_clip"]["waterline_after"].as_i64().unwrap() as i16;
        assert_eq!(cache.saved(), [(1, expected)]);
        assert_eq!(
            cache.unit_draw(1, true, Some(y + height + 50)),
            Some(expected)
        );
        eprintln!(
            "AEGIS facing{facing} native rectangle {rect:?}, raster bytes match, retained waterline{expected}"
        );
    }
}
