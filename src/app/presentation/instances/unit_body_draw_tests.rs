//! Voxel type -> production constructor -> body draw -> the layers the unit
//! atlas seeds for the drawn model.
//!
//! `UnitClass::DrawVoxelBody` (`0x0073B470`) takes its turret arm on the draw
//! type's `Turret=` (`0x0073B7A3`), and `UnitClass::DrawIt` makes a
//! `Harvester=` unit's `UnloadingClass=` the draw type while `Unit+0x6D1` is
//! set (`0x0073D29C..0x0073D2C4`). `AircraftClass::Draw_It` (`0x004144B0`)
//! draws the main voxel alone.
use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::assets::asset_manager::AssetManager;
use crate::map::source::test_support::TestDirectory;
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
use crate::rules::ruleset::RuleSet;
use crate::rules::voxel_frame_catalog::{draws_turret_parts, seed_layers_for, unit_atlas_variants};
use crate::sim::world::Simulation;

/// One body draw of `id`: its model, and whether it asks the atlas for
/// separate hull and turret sprites. A model the atlas does not seed for the
/// object's type, or seeds without the sprite asked for, is an `Err`.
fn body_draw_against_seed(
    sim: &Simulation,
    assets: &AssetManager,
    rules: &RuleSet,
    id: u64,
) -> Result<Option<(String, bool)>, String> {
    let entity = sim.entities().get(id).expect("the object was just built");
    let base_type = sim.interner().resolve(entity.type_ref());
    let record = ObjectRecord::of_test_sim(sim, rules, id);
    let Some((model, body)) = unit_body_draw(
        &record,
        sim.interner(),
        Some(rules),
        EntityDrawBand::Ground,
        sim.session().binary_frame(),
        crate::render::draw_state::ObserverDrawContext::default(),
        None,
    ) else {
        return Ok(None);
    };
    if !unit_atlas_variants(base_type, Some(rules)).contains(&model.to_string()) {
        return Err(format!(
            "{base_type} draws {model}, which the atlas never seeds"
        ));
    }
    let seeded = seed_layers_for(assets, &model, Some(rules));
    let (asked, parts) = match body {
        BodyDraw::Turret { .. } => (VxlLayer::Body, true),
        BodyDraw::Composite => (
            if draws_turret_parts(&model, Some(rules), 0) {
                VxlLayer::Body
            } else {
                VxlLayer::Composite
            },
            false,
        ),
        BodyDraw::Pose(_) => return Err(format!("{base_type} takes a locomotor pose")),
    };
    if !seeded.iter().any(|&(layer, _)| layer == asked) {
        return Err(format!(
            "{base_type} draws {model} from its {asked:?} sprite, but the atlas seeds {seeded:?}"
        ));
    }
    Ok(Some((model.into_owned(), parts)))
}

/// The dock latch's presentation write (`refinery_dock::set_unload_latch`).
fn latch_unloading_image(sim: &mut Simulation, id: u64, image: &str) {
    let image = sim.intern(image);
    sim.entity_mut_for_test(id)
        .expect("the object was just built")
        .seldom
        .display_type_override
        .set_for_test(Some(image));
}

#[test]
fn the_turret_split_follows_the_drawn_model_not_the_objects_turret() {
    // The atlas seeds what the voxel catalog binds (`seed_layers_for`): a type
    // whose Rules section gamemd reads (an empty one never is, 0x00712194)
    // and whose ART says Voxel=yes, from its files. Each has a one-limb body,
    // the turreted ones a turret beside it.
    let art = IniFile::from_str(
        "[MINER]\nVoxel=yes\n[EMPTY]\nVoxel=yes\n[PLAIN]\nVoxel=yes\n\
         [GUNNED]\nVoxel=yes\n[JET]\nVoxel=yes\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "\
[VehicleTypes]
0=MINER
1=EMPTY
2=PLAIN
3=GUNNED
[AircraftTypes]
0=JET
[MINER]
Harvester=yes
Turret=yes
UnloadingClass=EMPTY
[EMPTY]
Turret=no
[PLAIN]
Harvester=yes
UnloadingClass=GUNNED
[GUNNED]
Turret=yes
[JET]
Turret=yes
",
        ),
        &art,
    )
    .expect("the draw-type rules parse");
    rules.install_art_fixture(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let directory = TestDirectory::new("unit-body-draw");
    for model in [
        "MINER",
        "MINERTUR",
        "EMPTY",
        "PLAIN",
        "GUNNED",
        "GUNNEDTUR",
        "JET",
    ] {
        let file = |ext: &str| directory.path().join(format!("{model}.{ext}"));
        std::fs::write(file("VXL"), crate::assets::vxl_file::minimal_test_vxl()).unwrap();
        std::fs::write(file("HVA"), crate::assets::hva_file::minimal_test_hva()).unwrap();
    }
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let mut sim = Simulation::new();
    let spawn = |sim: &mut Simulation, type_id: &str| {
        sim.spawn_object_limbo_at_height(type_id, "Americans", 10, 10, 0x40, 0, &rules)
            .unwrap_or_else(|| panic!("build {type_id}"))
    };
    let draw = |sim: &Simulation, id: u64| body_draw_against_seed(sim, &assets, &rules, id);

    // A turreted miner draws its turret until it unloads as a turretless type.
    let miner = spawn(&mut sim, "MINER");
    assert!(sim.entities().get(miner).unwrap().barrel_facing.is_some());
    assert_eq!(draw(&sim, miner), Ok(Some(("MINER".to_string(), true))));
    latch_unloading_image(&mut sim, miner, "EMPTY");
    assert_eq!(draw(&sim, miner), Ok(Some(("EMPTY".to_string(), false))));

    // An aircraft keeps a Secondary facing and draws one voxel, `Turret=` or not.
    let jet = spawn(&mut sim, "JET");
    assert!(sim.entities().get(jet).unwrap().barrel_facing.is_some());
    assert_eq!(draw(&sim, jet), Ok(Some(("JET".to_string(), false))));

    // RESIDUAL pinned: an object with no turret facing of its own draws a
    // turreted model's turret at its hull's facing.
    let plain = spawn(&mut sim, "PLAIN");
    assert!(sim.entities().get(plain).unwrap().barrel_facing.is_none());
    assert_eq!(draw(&sim, plain), Ok(Some(("PLAIN".to_string(), false))));
    latch_unloading_image(&mut sim, plain, "GUNNED");
    assert_eq!(draw(&sim, plain), Ok(Some(("GUNNED".to_string(), true))));
    let frame = sim.session().binary_frame();
    let ground = EntityDrawBand::Ground;
    let record = ObjectRecord::of_test_sim(&sim, &rules, plain);
    let (_, body) = unit_body_draw(
        &record,
        sim.interner(),
        Some(&rules),
        ground,
        frame,
        crate::render::draw_state::ObserverDrawContext::default(),
        None,
    )
    .expect("the miner is not in a deploy transition");
    let hull = sim.entities().body_facing_current(plain, frame).unwrap();
    assert!(matches!(body, BodyDraw::Turret { turret, .. } if turret == hull));
}

#[test]
fn unit_hva_frames_match_native_selected_model_remainders() {
    let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/unit_simple_deploy.json",
    ))
    .expect("native simple deployment draw controls");
    let frames_by_name = native["retail_art"]["physical_hva"].as_array().unwrap();
    let physical_frames = |name| {
        frames_by_name
            .iter()
            .find(|row| row["name"] == name)
            .unwrap()["frames"]
            .as_u64()
            .unwrap() as u32
    };
    let mut atlas = crate::render::unit_atlas::UnitAtlas::from_test_entries(Default::default());
    for (model, frames) in [
        ("actual", physical_frames("schp.hva")),
        ("unloading", physical_frames("schd.hva")),
        ("disguise", 3), // supplied native control HVA header
    ] {
        atlas.set_test_frame_count(model, VxlLayer::Body, 0, frames);
        atlas.set_test_frame_count(model, VxlLayer::Turret, 0, 4);
    }
    let entity = crate::sim::game_entity::GameEntity::test_default(1, "SCHP", "Americans", 10, 10);
    let rows = native["draw_frames"].as_array().unwrap();
    assert_eq!(rows.len(), 56);
    for row in rows {
        let mut record = ObjectRecord::of_test(&entity);
        record
            .body_frame_counter
            .set_for_test(row["body_counter"].as_i64().unwrap() as u32);
        record
            .turret_anim_frame
            .set_for_test(row["turret_counter"].as_i64().unwrap() as i32);
        let (body, turret) =
            unit_animation_frames(&record, row["selected"].as_str().unwrap(), 0, &atlas);
        assert_eq!(
            body as i32,
            row["body_frame"].as_i64().unwrap() as i32,
            "{row}"
        );
        assert_eq!(
            turret as i32,
            row["turret_frame"].as_i64().unwrap() as i32,
            "{row}"
        );
    }

    // Aircraft4145B0..4145C0 consumes this same retained Foot counter,
    // using the selected model's physical HVA header for signed IDIV.
    atlas.set_test_frame_count("SPYP", VxlLayer::Composite, 0, physical_frames("spyp.hva"));
    let aircraft = crate::sim::game_entity::GameEntity::test_default_of_category(
        2,
        "SPYP",
        "Russians",
        10,
        10,
        EntityCategory::Aircraft,
    );
    let rows = native["aircraft_draw_frames"].as_array().unwrap();
    assert_eq!(rows.len(), 7);
    for row in rows {
        let mut record = ObjectRecord::of_test(&aircraft);
        record
            .body_frame_counter
            .set_for_test(row["body_counter"].as_i64().unwrap() as u32);
        let (body, _) = unit_animation_frames(&record, "SPYP", 0, &atlas);
        assert_eq!(
            body as i32,
            row["body_frame"].as_i64().unwrap() as i32,
            "Aircraft selected SPYP HVA: {row}"
        );
    }
}

/// The computer's ordinary NARADR charge and launch supply the stored
/// counters; point, facing, light, camera and A/Z are frozen render inputs.
/// This checks the production atlas, body-frame consumer, Display lowering and
/// Batch backend, not the full AppState builder/merge replay or original
/// voxel/final-frame pixels. Aircraft's positive ground-shadow mechanism
/// remains separate (#1102).
#[test]
#[ignore = "requires GPU and retail assets; ordinary SpyPlane flight counters reach both physical HVA atlas frames and the production voxel backend"]
fn retail_spy_plane_flight_counter_reaches_both_physical_hva_frames_on_gpu() {
    use crate::app::presentation::render::draw_plan_lowering::{
        OwnedPlannedObject, lower_object_instances,
    };
    use crate::assets::{hva_file::HvaFile, pal_file::Palette, vxl_file::VxlFile};
    use crate::render::batch::{BatchRenderer, InstanceBufferPool};
    use crate::render::palette_light::PaletteLight;
    use crate::render::palette_textures::PaletteSet;
    use crate::render::shroud_buffer::ShroudBuffer;
    use crate::render::tactical_draw_plan::SpriteEncoding;
    use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};
    use crate::render::unit_atlas::admit_world_models;
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::{FrameEffects, TickLane};
    use crate::util::sha256::sha256_hex;

    let Some((root, assets)) = retail_assets() else {
        return;
    };
    let native = crate::test_fixture::json("tools/spatial_oracle/unit_simple_deploy.json");
    let source = native["retail_art"]["physical_hva"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "spyp.hva")
        .unwrap();
    let hva_bytes = assets.get_ref("SPYP.HVA").unwrap();
    assert_eq!(hva_bytes.len() as u64, source["bytes"]);
    assert_eq!(sha256_hex(hva_bytes), source["sha256"]);
    let hva = HvaFile::from_bytes(hva_bytes).unwrap();
    assert_eq!(u64::from(hva.frame_count), source["frames"]);
    assert_eq!(u64::from(hva.section_count), source["sections"]);
    let vxl_bytes = assets.get_ref("SPYP.VXL").unwrap();
    assert_eq!(vxl_bytes.len(), 125_084);
    assert_eq!(
        sha256_hex(vxl_bytes),
        "f20bd6b2eda9633921a18f75c241d8894f22da8a825b58b6d249b8f7f63d7d9a"
    );
    let vxl = VxlFile::from_bytes(vxl_bytes).unwrap();
    assert_eq!(
        vxl.limbs.iter().map(|limb| &limb.name).collect::<Vec<_>>(),
        hva.section_names.iter().collect::<Vec<_>>()
    );
    assert!(vxl.limbs.iter().all(|limb| !limb.voxels.is_empty()));

    let profile = crate::test_fixture::json("tools/map_observation.ai-spy-plane.example.json");
    let mut launch: crate::skirmish_launch::SkirmishLaunchSession =
        serde_json::from_value(profile["launch"].clone()).unwrap();
    let map_name = crate::test_fixture::checkout_root()
        .join(launch.selected_map_file.as_deref().unwrap())
        .to_string_lossy()
        .into_owned();
    launch.selected_map_file = Some(map_name.clone());
    let mut scene = crate::headless_scenario::load_session(
        &root,
        &map_name,
        profile["seed"].as_u64().unwrap() as u32,
        launch,
    )
    .unwrap();
    scene.runtime.simulation.batch_path_searches();
    scene.runtime.simulation.batch_target_scans();
    // A skirmish never admits the human's authored radar (`0x0044F8CB`); the
    // computer's stock NARADR charges this Super.
    let owner = scene.sim().interner().get("Computer1").unwrap();
    let sw_type_id = scene.sim().interner().get("SpyPlaneSpecial").unwrap();
    let ready = |sim: &Simulation| {
        sim.super_weapons()
            .get(&owner)
            .and_then(|supers| supers.get(&sw_type_id))
            .is_some_and(|instance| instance.is_ready())
    };
    for _ in 0..4000 {
        if ready(scene.sim()) {
            break;
        }
        scene
            .runtime
            .advance_frame(&[], 22, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
    }
    assert!(
        ready(scene.sim()),
        "stock NARADR must naturally charge its Super"
    );
    let launch_tick = scene.sim().session().tick() + 1;
    scene.runtime.simulation.queue_command(CommandEnvelope::new(
        owner,
        launch_tick,
        Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx: 59,
            target_ry: 33,
        },
    ));
    let mut samples = Vec::new();
    for _ in 0..200 {
        let commands = scene.runtime.simulation.take_due_commands();
        scene
            .runtime
            .advance_frame(
                &commands,
                22,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        let sim = scene.sim();
        let Some(plane) = sim
            .entities()
            .values()
            .find(|entity| sim.interner().resolve(entity.type_ref()) == "SPYP")
        else {
            continue;
        };
        assert_eq!(plane.category(), EntityCategory::Aircraft);
        if sim
            .entities()
            .body_frame_counter(plane.stable_id())
            .is_none_or(|c| c.get() == 0)
            || !crate::sim::movement::motion_query::is_moving_now(
                plane,
                sim.entities()
                    .body_facing(plane.stable_id())
                    .unwrap_or_default(),
                crate::sim::movement::SpeedRules::new(
                    &scene.runtime.resources.rules,
                    sim.interner(),
                    sim.houses(),
                ),
                sim.session().binary_frame(),
            )
        {
            continue;
        }
        let band = sim
            .display_layers()
            .layer_of(plane.stable_id())
            .and_then(super::super::helpers::layer_draw_band)
            .unwrap();
        let parent = NativeDisplayOrder::from_world(&sim, None)
            .object_draw(plane.stable_id(), SpriteEncoding::Voxel)
            .unwrap();
        let record = crate::app::presentation::frame::PresentationFrame::capture(
            &scene.runtime,
            &Default::default(),
            false,
        )
        .object(plane.stable_id())
        .cloned()
        .unwrap();
        samples.push((
            plane.clone(),
            band,
            parent,
            sim.session().binary_frame(),
            record,
        ));
        if samples.len() == 2 {
            break;
        }
    }
    assert_eq!(
        samples.len(),
        2,
        "ordinary flight must advance the Foot counter"
    );
    assert_eq!(samples[0].4.body_frame_counter.get(), 1);
    assert_eq!(samples[1].4.body_frame_counter.get(), 2);
    assert_eq!(samples[1].3, samples[0].3.wrapping_add(1));
    let sim = scene.sim();
    let before = sim.state_hash();
    let rules = &scene.runtime.resources.rules;
    let mut entities = crate::sim::entity_store::EntityStore::new();
    entities.insert(samples[0].0.clone());
    let gpu = Gpu::new();
    let atlas_batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let mut atlas = None;
    admit_world_models(
        &mut atlas,
        &entities,
        &assets,
        Some(rules),
        Some(sim.interner()),
        gpu.device.limits().max_texture_dimension_2d,
    );
    let mut atlas = atlas.expect("physical SPYP atlas");
    assert_eq!(
        atlas.frame_count("SPYP", VxlLayer::Composite, 0).unwrap(),
        hva.frame_count
    );
    let palette = Palette::from_bytes(assets.get_ref("UNITTEM.PAL").unwrap()).unwrap();
    let global_palette = Palette::from_bytes(assets.get_ref("UNITSNO.PAL").unwrap()).unwrap();
    let palettes = PaletteSet::new_on_device(
        &gpu.device,
        &gpu.queue,
        &palette,
        &global_palette,
        &rules.house_color_ramps,
        &[],
    );
    let size = [320, 240];
    let mut source_frames = Vec::new();
    for format in [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        batch.write_camera(&gpu.queue, camera(size));
        let fog = ShroudBuffer::fixture(
            &gpu.device,
            &gpu.queue,
            size,
            [0.; 2],
            &vec![127; (size[0] * size[1]) as usize],
        );
        batch.bind_shroud(&gpu.device, Some(&fog));
        let mut outputs = Vec::new();
        for (plane, band, parent, binary_frame, record) in &samples {
            let (model, body) = unit_body_draw(
                record,
                sim.interner(),
                Some(rules),
                *band,
                *binary_frame,
                crate::render::draw_state::ObserverDrawContext::default(),
                None,
            )
            .unwrap();
            assert_eq!(model, "SPYP");
            assert_eq!(body, BodyDraw::Composite);
            let (frame, _) = unit_animation_frames(record, &model, 0, &atlas);
            let original = native["aircraft_draw_frames"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| {
                    row["body_counter"].as_i64().unwrap()
                        == i64::from(record.body_frame_counter.get())
                })
                .unwrap();
            assert_eq!(i64::from(frame), original["body_frame"].as_i64().unwrap());
            let entry = atlas
                .get(&UnitSpriteKey {
                    type_id: model.into(),
                    turret_index: 0,
                    facing: 0,
                    layer: VxlLayer::Composite,
                    frame,
                    slope_type: 0,
                    barrel_pitch: 0,
                })
                .unwrap();
            atlas.upload(&gpu.device, &gpu.queue, &atlas_batch);
            let texture = atlas.pages().get(entry.page).unwrap();
            if source_frames.len() < 2 {
                let indices = gpu.read_uint_texels(
                    &texture.view,
                    [
                        (entry.uv_origin[0] * texture.width as f32).round() as u32,
                        (entry.uv_origin[1] * texture.height as f32).round() as u32,
                    ],
                    entry.pixel_size.map(|value| value as u32),
                );
                assert!(indices.iter().any(|&index| index != 0));
                source_frames.push((entry.pixel_size, [entry.offset_x, entry.offset_y], indices));
            }
            let mut pieces = Vec::new();
            push_unit_sprite(
                UnitTextureSource::Stable(entry.page),
                SpriteInstance {
                    position: [160. + entry.offset_x, 120. + entry.offset_y],
                    size: entry.pixel_size,
                    uv_origin: entry.uv_origin,
                    uv_size: entry.uv_size,
                    tint: [1.; 3],
                    alpha: 1.,
                    palette_light: PaletteLight::color_scheme([1000; 3], 1000),
                    z_gradient: pack_voxel_z_gradient(ZGradient::Vertical, false),
                    ..Default::default()
                },
                &mut pieces,
            );
            let layers =
                lower_object_instances(vec![OwnedPlannedObject::object(*parent, pieces)].into());
            let layer = &layers[parent.layer.0 as usize];
            assert_eq!(layer.owners, [plane.stable_id()]);
            assert_eq!(layer.runs.len(), 1);
            let run = &layer.runs[0];
            assert_eq!(run.target, ObjectTexture::UnitAtlasPage(entry.page));
            let mut pool = InstanceBufferPool::new();
            pool.upload_on_device(&gpu.device, &gpu.queue, "spy_plane_hva", &layer.instances);
            let color = gpu.target(size, format);
            let cv = color.create_view(&Default::default());
            let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
            let dv = depth.create_view(&Default::default());
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            clear(
                &mut encoder,
                &cv,
                &dv,
                u16::MAX,
                wgpu::LoadOp::Clear(wgpu::Color::WHITE),
            );
            {
                let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                    &mut encoder,
                    &cv,
                    &dv,
                );
                batch.draw_voxel_sprites_range(
                    &mut pass,
                    texture,
                    &palettes.bind_group,
                    pool.get("spy_plane_hva").unwrap().0,
                    run.start,
                    run.count,
                    run.render_z,
                );
            }
            let reads = [
                gpu.read(&mut encoder, &color),
                gpu.read(&mut encoder, &depth),
            ];
            let output = gpu.finish(encoder, &reads, size);
            assert!(
                output[0]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| *pixel != encoded(u16::MAX, format))
            );
            for pixel in output[1].as_chunks::<4>().0 {
                assert_eq!(
                    crate::render::native_z::stored_z(f32::from_le_bytes(*pixel)),
                    u16::MAX
                );
            }
            for pixel in gpu.read_float_texels(fog.gpu_source().0, [0, 0], size) {
                assert_eq!((pixel[0] * 255.).round() as u8, 127, "A unchanged");
            }
            assert_eq!(
                sim.state_hash(),
                before,
                "presentation must preserve the live simulation"
            );
            outputs.push(output[0].clone());
        }
        assert_ne!(
            outputs[0], outputs[1],
            "the retained Foot counter must change the physical SPYP body pixels: {format:?}"
        );
    }
    assert_ne!(
        source_frames[0], source_frames[1],
        "the two physical HVA frames must upload different body sprites"
    );
}

#[test]
fn retail_mirage_unit_route_matches_original_observer_dispatch() {
    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/mirage_disguise.json",
    ))
    .unwrap();
    let actual_name = corpus["drawing"][0]["actual_type"]["name"]
        .as_str()
        .unwrap();
    let disguise_name = corpus["initialization"]["tree_images"][0]["name"]
        .as_str()
        .unwrap();
    let rules = &retail.rules;
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object_limbo_at_height(actual_name, "Americans", 10, 10, 0, 0, rules)
        .unwrap();
    let disguise_type = sim.intern(disguise_name);
    let mut compared = 0;
    for row in corpus["observer"].as_array().unwrap() {
        let input = &row["input"];
        let frame = input["frame"].as_i64().unwrap() as u32;
        let blink = crate::sim::timer::CdTimer::from_raw(
            input["blink_start"].as_i64().unwrap() as i32,
            input["blink_duration"].as_i64().unwrap() as i32,
        );
        if !blink.expired(frame as i32) {
            // The separate blink producer is not retained in GameEntity yet.
            // DrawState's original-byte test covers that supplied input leaf.
            continue;
        }
        let actor = sim.entity_mut_for_test(id).unwrap();
        let disguise = actor.existing_disguise_for_test();
        if input["raw_disguised"].as_bool().unwrap() {
            disguise.acquire(
                input["creation"].as_i64().unwrap() as u32,
                Some(disguise_type),
                None,
            );
        } else {
            disguise.clear_unit();
        }
        let observer = crate::render::draw_state::ObserverDrawContext {
            owner_is_current_player: input["owner"].as_bool().unwrap(),
            disguise_owner_visible: input["owner"].as_bool().unwrap(),
            disguise_cell_present: input["cell_present"].as_bool().unwrap(),
            detects_disguise: input["sensor_count"].as_i64().unwrap() > 0,
            ..Default::default()
        };
        let actor = ObjectRecord::of_test_sim(&sim, rules, id);
        let model = drawn_model_id(&actor, sim.interner(), Some(rules), frame, observer);
        let pointer = |field: &str| {
            u64::from_str_radix(row[field].as_str().unwrap().strip_prefix("0x").unwrap(), 16)
                .unwrap()
        };
        let native_selected = row["outputs"]["draw_route_type"].as_u64().unwrap();
        let expected = if native_selected == pointer("actual_type") {
            actual_name
        } else {
            assert_eq!(native_selected, pointer("disguise_type"));
            disguise_name
        };
        assert_eq!(model, expected, "{}", row["name"]);
        let voxel = super::super::helpers::drawn_type_uses_voxel(
            &actor,
            &model,
            sim.interner(),
            Some(rules),
        );
        assert_eq!(
            u64::from(voxel),
            row["outputs"]["draw_route_voxel"].as_u64().unwrap(),
            "{}",
            row["name"]
        );
        assert_eq!(
            unit_body_draw(
                &actor,
                sim.interner(),
                Some(rules),
                EntityDrawBand::Ground,
                frame,
                observer,
                None,
            )
            .is_some(),
            voxel,
            "voxel builder emits only its selected encoding"
        );
        compared += 1;
    }
    assert!(
        compared >= 30,
        "only the explicit active-blink producer is excluded"
    );
}

#[test]
fn retail_mirage_body_frame_matches_original_unit_shp() {
    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/mirage_disguise.json",
    ))
    .unwrap();
    let rules = &retail.rules;
    let mut compared = 0;
    for row in corpus["drawing"].as_array().unwrap() {
        let body = row["draws"]
            .as_array()
            .unwrap()
            .first()
            .expect("the selected original UnitSHP call reaches its body blit");
        let name = row["actual_type"]["name"].as_str().unwrap();
        let actual = rules.object(name).unwrap();
        let art = rules
            .art()
            .resolve_metadata_entry(name, &actual.image)
            .unwrap();
        assert!(art.voxel, "the ordinary image enters the voxel builder");
        // Unit73C5F0 reads the actual UnitType layout and Foot+538 even
        // though GetImage4DED70 selects the physical TerrainType SHP.
        let set = rules.animation_sequence(name).unwrap();
        assert_eq!(
            i64::from(
                set.get(&crate::sim::animation::SequenceKind::Stand)
                    .unwrap()
                    .facings
            ),
            row["actual_type"]["facings"].as_i64().unwrap(),
            "{name}: retained original UnitType ART reader feeds the final layout"
        );
        let input = &row["input"];
        let body_frame = crate::sim::animation::resolve_shp_vehicle_body_frame(
            set,
            crate::sim::animation::shp_vehicle_facing_slot(
                8,
                input["facing_u16"].as_u64().unwrap() as u16,
                true,
                false,
            ),
            input["body_counter"].as_u64().unwrap() as u32,
            -1,
            -1,
            input["is_moving"].as_bool().unwrap(),
            true,
        )
        .unwrap();
        assert_eq!(
            u64::from(body_frame),
            body["frame"].as_u64().unwrap(),
            "{}",
            row["name"]
        );
        assert_eq!(row["rng_before"], row["rng_after"], "{}", row["name"]);
        compared += 1;
    }
    assert_eq!(compared, 6, "all admitted stock Unit SHP rows");
}

/// The selected gun's HVA count belongs to its index, rather than the base
/// gun's count. Arithmetic/control vectors remain in the native frame test
/// above; this regression checks its catalogue binding at presentation.
#[test]
fn indexed_turret_animation_uses_its_selected_hva_count() {
    let entity = crate::sim::game_entity::GameEntity::test_default(1, "FV", "Americans", 10, 10);
    let mut record = ObjectRecord::of_test(&entity);
    record.turret_anim_frame.set_for_test(1);
    let mut frames = crate::render::unit_atlas::UnitAtlas::from_test_entries(Default::default());
    frames.set_test_frame_count("FV", VxlLayer::Body, 0, 1);
    frames.set_test_frame_count("FV", VxlLayer::Turret, 0, 1);
    frames.set_test_frame_count("FV", VxlLayer::Turret, 1, 2);
    assert_eq!(unit_animation_frames(&record, "FV", 0, &frames), (0, 0));
    assert_eq!(unit_animation_frames(&record, "FV", 1, &frames), (0, 1));
}

/// Phobos `IsControlledByCurrentPlayer_Wrapper` (`0x70EE5D`/`0x70EE70`,
/// `0x7062FB`): `DisguiseBlinkingVisibility` decides whether the viewer sees
/// through a disguise. The campaign arm of a human owner reads Owner and
/// Allies; an AI owner takes the `CanTargetHouse` arm.
#[cfg(feature = "phobos")]
#[test]
fn disguise_viewer_sees_through_per_disguise_blinking_visibility() {
    use crate::rules::ini_parser::IniFile;
    let rules_for = |flags: &str| {
        crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\n{flags}\
         [VehicleTypes]\n0=E1\n[E1]\nStrength=100\n"
        )))
        .expect("disguise visibility rules")
    };
    let visible = |rules: &crate::rules::ruleset::RuleSet, owner: &str| {
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 7);
        let americans = sim.intern("Americans");
        let id = sim.spawn_object("E1", owner, 5, 5, 0, rules).unwrap();
        let entity = sim.entities().get(id).unwrap();
        super::super::helpers::observer_draw_context(
            sim.client_world(),
            entity,
            Some(americans),
            rules,
        )
        .disguise_owner_visible
    };

    let default = rules_for("");
    assert!(
        visible(&default, "Americans"),
        "Owner sees its own disguise"
    );
    assert!(!visible(&default, "Russians"), "an enemy does not");

    let enemies = rules_for("DisguiseBlinkingVisibility=enemies\n");
    assert!(
        !visible(&enemies, "Americans"),
        "a human owner's campaign arm ignores Enemies"
    );
    assert!(visible(&enemies, "Russians"), "an AI enemy is visible");

    let all = rules_for("DisguiseBlinkingVisibility=all\n");
    assert!(visible(&all, "Americans"));
    assert!(visible(&all, "Russians"));

    let none = rules_for("DisguiseBlinkingVisibility=none\n");
    assert!(!visible(&none, "Americans"));
    assert!(!visible(&none, "Russians"));
}

/// A `NoSpawnAlt=yes` type that reuses another type's art through `Image=`
/// must ask for that art's `%sWO` — the pair the loaders format from
/// ImageFile — and the atlas must seed the same name. Otherwise the empty rack
/// asks for a section-named model that no loader resolves and the unit draws
/// nothing until a spawn docks again.
#[test]
fn no_spawn_alt_wo_model_is_named_after_the_image() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "\
[VehicleTypes]
0=CLONE
1=DONOR
2=PLAIN
[CLONE]
Image=DONOR
NoSpawnAlt=yes
Turret=no
[DONOR]
NoSpawnAlt=yes
Turret=no
[PLAIN]
NoSpawnAlt=no
Turret=no
",
    ))
    .expect("rules for an Image= NoSpawnAlt clone");
    let clone = rules.object("CLONE").expect("clone type");
    assert_eq!(
        super::no_spawn_alt_type_id(Some(clone), Some(&rules), Some(0)).as_deref(),
        Some("DONORWO"),
        "the empty rack asks for the donor's WO art"
    );
    assert_eq!(
        super::no_spawn_alt_type_id(Some(clone), Some(&rules), Some(1)),
        None,
        "a docked spawn keeps the base body"
    );
    let variants = unit_atlas_variants("CLONE", Some(&rules));
    assert!(variants.contains(&"DONORWO".to_string()), "{variants:?}");
    assert!(!variants.contains(&"CLONEWO".to_string()), "{variants:?}");
    let plain = rules.object("PLAIN").expect("plain type");
    assert_eq!(
        super::no_spawn_alt_type_id(Some(plain), Some(&rules), Some(0)),
        None,
        "a section without the key never swaps"
    );
}

#[test]
fn phobos_condition_image_targets_are_seeded_in_shp_and_vxl_atlases() {
    let ini = IniFile::from_str(
        "[General]\nPhobos=yes\n[VehicleTypes]\n0=TANK\n1=VXLDMG\n2=SHPDMG\n3=WATERDMG\n4=NOARTDMG\n\
         [TANK]\nStrength=400\nImage.ConditionYellow=VXLDMG\nImage.ConditionRed=SHPDMG\n\
         WaterImage.ConditionYellow=WATERDMG\nWaterImage.ConditionRed=NOARTDMG\n\
         [VXLDMG]\nStrength=100\n[SHPDMG]\nStrength=100\n[WATERDMG]\nStrength=100\n\
         [NOARTDMG]\nStrength=100\n",
    );
    let art = IniFile::from_str(
        "[TANK]\nVoxel=yes\n[VXLDMG]\nVoxel=yes\n[SHPDMG]\nVoxel=no\n[WATERDMG]\nVoxel=no\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));

    let variants = unit_atlas_variants("TANK", Some(&rules));
    assert!(variants.iter().any(|name| name == "VXLDMG"));
    assert!(!variants.iter().any(|name| name == "SHPDMG"));
    assert!(!variants.iter().any(|name| name == "NOARTDMG"));

    let shp_types = crate::render::sprite_atlas::phobos_shp_condition_image_types(Some(&rules));
    assert!(shp_types.iter().any(|name| *name == "SHPDMG"));
    assert!(shp_types.iter().any(|name| *name == "WATERDMG"));
    assert!(shp_types.iter().any(|name| *name == "NOARTDMG"));
    assert!(!shp_types.iter().any(|name| *name == "VXLDMG"));
}

#[test]
fn damaged_image_requires_a_registered_visible_vehicle() {
    let rules_for = |target: &str| {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=TANK\n1=ALT\n[InfantryTypes]\n0=E1\n\
             [TANK]\nStrength=400\nImage.ConditionRed={target}\n\
             [ALT]\nStrength=300\n\
             [E1]\nStrength=125\n"
        )))
        .unwrap();
        rules.set_phobos_for_test(true);
        rules
    };
    let bad_unknown = rules_for("MISSING");
    let bad_infantry = rules_for("E1");
    let valid = rules_for("ALT");
    let mut interner = crate::sim::intern::test_interner();
    let type_ref = interner.intern("TANK");
    let mut entity =
        crate::sim::game_entity::GameEntity::test_default(1, "TANK", "Americans", 0, 0);
    entity.set_type_ref_for_test(type_ref);
    let record = |entity: &crate::sim::game_entity::GameEntity, rules: &RuleSet| {
        let mut record = ObjectRecord::of_test_in(entity, None, rules);
        record.health = crate::sim::combat::Health::new(50);
        record
    };

    let record_bad = record(&entity, &bad_unknown);
    assert_eq!(
        super::condition_image_type(&record_bad, &interner, Some(&bad_unknown), None, 0),
        None,
        "unknown type names are discarded"
    );
    let record_bad = record(&entity, &bad_infantry);
    assert_eq!(
        super::condition_image_type(&record_bad, &interner, Some(&bad_infantry), None, 0),
        None,
        "non-Vehicle targets are discarded"
    );
    let record_valid = record(&entity, &valid);
    assert_eq!(
        super::condition_image_type(&record_valid, &interner, Some(&valid), None, 0),
        Some("ALT")
    );

    let disguise = interner.intern("E1");
    entity
        .disguise_mut_for_test()
        .acquire(0, Some(disguise), None);
    let mut hidden = record(&entity, &valid);
    hidden.seen.observer.disguise_cell_present = true;
    hidden.seen.observer.disguise_owner_visible = false;
    hidden.seen.observer.detects_disguise = false;
    assert_eq!(
        super::condition_image_type(&hidden, &interner, Some(&valid), None, 0),
        None,
        "a disguise that hides the real unit blocks the damaged image"
    );
    hidden.seen.observer.detects_disguise = true;
    assert_eq!(
        super::condition_image_type(&hidden, &interner, Some(&valid), None, 0),
        Some("ALT"),
        "a detected disguise shows the real unit again"
    );
}
