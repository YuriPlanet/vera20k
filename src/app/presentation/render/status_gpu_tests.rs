//! Original ordinary Techno status calls through the actual shared
//! producer, retail resources and production replay. Location, HP, selection,
//! hover and surface planes are consumer inputs, not lifecycle parity claims.
use super::draw_plan_lowering::{
    NativeDisplayOrder, OwnedPlannedObject, lower_ground_object_instances,
};
use crate::app::presentation::frame::ObjectRecord;
use crate::app::presentation::ui_overlays::{StatusViewport, techno_extras_for_parent};
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::map::entities::EntityCategory;
use crate::render::batch::{BatchRenderer, InstanceBufferPool};
use crate::render::selection_overlay::SelectionOverlay;
use crate::render::shroud_buffer::ShroudBuffer;
use crate::render::tactical_draw_plan::SpriteEncoding;
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded};
use crate::sim::{
    combat::Health, components::DriveCoord, game_entity::GameEntity, world::Simulation,
};
use crate::ui::main_menu_dialogs::options::HealthBarMode;
use serde_json::Value;

#[test]
#[ignore = "requires GPU; replay binds the custom Ivan bomb SHP after lowering"]
fn authored_bomb_clocks_replay_the_selected_shp_texture() {
    use crate::map::source::test_support::TestDirectory;
    use crate::sim::command::{Command, CommandEnvelope};

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let dir = TestDirectory::new("custom-bomb-clock");
    // Identical one-frame geometry. The stock strip has red index 1;
    // the authored strip has green index 2, so a mismatched bind is visible.
    for (name, ink) in [("bombcurs.shp", 1), ("testclock.shp", 2)] {
        let mut shp = Vec::new();
        for word in [0u16, 2, 2, 1] {
            shp.extend_from_slice(&word.to_le_bytes());
        }
        let mut frame = [0u8; 24];
        frame[4..6].copy_from_slice(&2u16.to_le_bytes());
        frame[6..8].copy_from_slice(&2u16.to_le_bytes());
        frame[8] = 1;
        frame[20..24].copy_from_slice(&32u32.to_le_bytes());
        shp.extend_from_slice(&frame);
        shp.extend_from_slice(&[ink; 4]);
        dir.write(name, &shp);
    }
    let mut palette = [0; 768];
    palette[3] = 63;
    palette[7] = 63;
    dir.write("mousepal.pal", &palette);
    let assets = AssetManager::from_loose_root_with_ares_for_test(dir.path());
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=TESTIVAN\n\
         [VehicleTypes]\n0=TARGET\n[Warheads]\n0=BOMBWH\n[CombatDamage]\nIvanTimedDelay=450\n\
         [TESTIVAN]\nStrength=125\nSpeed=4\nIvan=yes\nPrimary=TESTBOMB\n\
         Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [TARGET]\nStrength=300\nSpeed=4\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [TESTBOMB]\nDamage=1\nROF=50\nRange=4\nProjectile=INVIS\nWarhead=BOMBWH\n\
         IvanBomb.Image=testclock\n[INVIS]\nInviso=yes\n[BOMBWH]\nIvanBomb=yes\n",
    );
    let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    let ivan = sim
        .spawn_object_at_height("TESTIVAN", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object_at_height("TARGET", "Russians", 12, 10, 0, 0, &rules)
        .unwrap();
    crate::sim::arena_fixture::discover(&mut sim, target);
    let sender = sim.interner().get("Americans").unwrap();
    sim.queue_command(CommandEnvelope::new(
        sender,
        sim.session().tick() + 1,
        Command::Attack {
            attacker_id: ivan,
            target_id: target,
        },
    ));
    for _ in 0..100 {
        if sim.bomb_carriers().contains(&target) {
            break;
        }
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), None, None, 33);
    }
    assert!(sim.bomb_carriers().contains(&target));

    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let size = [64, 64];
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let mut overlay =
        SelectionOverlay::new_on_device(&gpu.device, &gpu.queue, &batch, Some(&assets));
    overlay.load_ares_bomb_images(&gpu.device, &gpu.queue, &batch, &assets, &rules);
    let actor = sim.entities().get(target).unwrap();
    let coord = crate::sim::movement::ground_pose::object_get_coords(actor, sim.resolved_terrain());
    let point = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let mut cam = camera(size);
    cam.camera_pos = [point.0 - 32.0, point.1 - 32.0];
    batch.write_camera(&gpu.queue, cam);
    let a = ShroudBuffer::fixture(&gpu.device, &gpu.queue, size, cam.camera_pos, &[0; 64 * 64]);
    batch.bind_shroud(&gpu.device, Some(&a));
    let status = techno_extras_for_parent(
        &sim,
        &ObjectRecord::of_test_sim(&sim, &rules, target),
        Some(&rules),
        &overlay,
        None,
        None,
        StatusViewport {
            camera: cam.camera_pos,
            size: [64.0, 64.0],
            zoom: 1.0,
            ignore_visibility: true,
        },
        HealthBarMode::Vanilla,
    );
    assert!(status.bomb_clock.is_some());
    let display = NativeDisplayOrder::new(&[target]);
    let mut parent = OwnedPlannedObject::object(
        display.object_draw(target, SpriteEncoding::Plain).unwrap(),
        vec![],
    );
    parent.status = Some(status);
    let layer = lower_ground_object_instances(vec![parent]);
    let mut pool = InstanceBufferPool::new();
    pool.upload_on_device(
        &gpu.device,
        &gpu.queue,
        "object_extras",
        &layer.extras_instances,
    );
    let color = gpu.target(size, format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &cv,
        &dv,
        u16::MAX,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
    terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
    super::object_extras::draw_object_extras(
        &mut encoder,
        &cv,
        &dv,
        &mut terrain,
        [0, 0, 64, 64],
        &batch,
        Some(&overlay),
        pool.get("object_extras").map(|(buffer, _)| buffer),
        None,
        &layer,
    );
    let read = gpu.read(&mut encoder, &color);
    let pixels = gpu.finish(encoder, &[read], size).remove(0);
    assert!(
        pixels
            .chunks_exact(4)
            .any(|pixel| pixel[1] > 100 && pixel[2] == 0)
    );
}

#[test]
#[ignore = "requires retail assets and GPU; screen-pixel health bars across wheel zoom"]
fn wheel_zoom_keeps_mobile_health_pixels_identical() {
    wheel_zoom_health_pixels("MTNK", EntityCategory::Unit);
}

#[test]
#[ignore = "requires retail assets and GPU; issue3097 infantry health across wheel zoom"]
fn wheel_zoom_keeps_infantry_health_pixels_identical() {
    wheel_zoom_health_pixels("E1", EntityCategory::Infantry);
}

fn wheel_zoom_health_pixels(type_name: &str, category: EntityCategory) {
    use crate::render::upscale_pass::WorldZoomPass;
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .expect("physical Battle rules");
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let size = [256, 256];
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let overlay = SelectionOverlay::new_on_device(&gpu.device, &gpu.queue, &batch, Some(&assets));
    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    let object = retail.rules.object(type_name).unwrap();
    let type_ref = sim.intern(type_name);
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        1,
        20,
        20,
        0,
        0,
        owner,
        // Damaged infantry also exercises the filled/empty pip boundary.
        Health::new(if category == EntityCategory::Infantry {
            object.strength / 2
        } else {
            object.strength
        }),
        type_ref,
        category,
        0,
        5,
        false,
    );
    entity.lifecycle.set_in_limbo_for_test(false);
    entity
        .seldom
        .discovery
        .set_owned_by_current_house_for_test(true);
    entity.seldom.selection.set_selected_for_test(true);
    sim.entities_mut_for_test().insert(entity);
    sim.resubmit_entity_display_for_test(1);
    let entity = sim.entities().get(1).unwrap();
    let coord = crate::sim::movement::ground_pose::object_get_coords(entity, None);
    let point = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let mut cam = camera(size);
    cam.camera_pos = [point.0 - 63.0, point.1 - 180.0];
    let anchor = point;
    let pip_count = if category == EntityCategory::Infantry {
        8
    } else {
        17
    };
    let mut reference: Option<(Vec<u8>, [u32; 2], [i32; 2])> = None;
    let mut native_infantry_fills = None;
    for zoom in [1.0, 1.25, 0.8, 1.0 / 1.5] {
        cam.zoom = zoom;
        batch.write_camera(&gpu.queue, cam);
        let resolve =
            (zoom != 1.0).then(|| WorldZoomPass::new(&gpu.device, &gpu.queue, format, size, zoom));
        let source_size = resolve.as_ref().map_or(size, WorldZoomPass::source_size);
        if resolve.is_some() {
            batch.set_native_world_resolution(&gpu.queue, source_size);
        }
        let status = techno_extras_for_parent(
            &sim,
            &ObjectRecord::of_test_sim(&sim, &retail.rules, 1),
            Some(&retail.rules),
            &overlay,
            None,
            Some("Americans"),
            StatusViewport {
                camera: cam.camera_pos,
                size: size.map(|n| n as f32 / zoom),
                zoom,
                ignore_visibility: true,
            },
            HealthBarMode::Vanilla,
        );
        assert!(status.background.is_some());
        let visible_pips = if category == EntityCategory::Infantry {
            // Compare the damaged bar with its native-zoom fill count without
            // duplicating the health-to-pip rounding performed by the producer.
            *native_infantry_fills.get_or_insert_with(|| {
                assert_eq!(zoom, 1.0);
                assert!(status.fills.len() > 0 && status.fills.len() < pip_count);
                status.fills.len()
            })
        } else {
            pip_count
        };
        assert_eq!(status.fills.len(), visible_pips);
        let display = NativeDisplayOrder::new(&[1]);
        let draw = display.object_draw(1, SpriteEncoding::Plain).unwrap();
        let mut parent = OwnedPlannedObject::object(draw, vec![]);
        parent.status = Some(status);
        let mut layer = lower_ground_object_instances(vec![parent]);
        super::object_extras::defer_health_to_frame(&mut layer, cam.camera_pos, zoom);
        let mut pool = InstanceBufferPool::new();
        pool.upload_on_device(
            &gpu.device,
            &gpu.queue,
            "object_extras",
            &layer.extras_instances,
        );
        let a = ShroudBuffer::fixture(
            &gpu.device,
            &gpu.queue,
            source_size,
            cam.camera_pos,
            // The mobile border straddles an A boundary at its parent point.
            // It must still sample live A in frame pixels, while fills bypass A.
            &(0..source_size[0] * source_size[1])
                .map(|index| if index % source_size[0] < 63 { 0 } else { 127 })
                .collect::<Vec<_>>(),
        );
        batch.bind_shroud(&gpu.device, Some(&a));
        let color = gpu.target(source_size, format);
        let depth = gpu.target(source_size, wgpu::TextureFormat::Depth32Float);
        let cv = color.create_view(&Default::default());
        let dv = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            u16::MAX,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        super::object_extras::draw_object_extras(
            &mut encoder,
            &cv,
            &dv,
            &mut terrain,
            [0, 0, source_size[0], source_size[1]],
            &batch,
            Some(&overlay),
            pool.get("object_extras").map(|(buffer, _)| buffer),
            None,
            &layer,
        );
        let output = if let Some(resolve) = &resolve {
            resolve.composite(
                &gpu.device,
                &mut encoder,
                &color,
                [0, 0, size[0], size[1]],
                wgpu::Color::BLACK,
            );
            let cameras = batch.create_frame_world_cameras(&gpu.device, zoom, Some(&a));
            {
                let mut pass = crate::app::presentation::sidebar_render::begin_main_load_pass(
                    &mut encoder,
                    resolve.color_view(),
                    resolve.frame_depth_view(),
                );
                super::object_extras::draw_frame_health(
                    &mut pass,
                    &batch,
                    Some(&overlay),
                    pool.get("object_extras").map(|(buffer, _)| buffer),
                    &layer,
                    [&cameras[0], &cameras[1]],
                );
            }
            resolve.color_texture()
        } else {
            &color
        };
        let read = gpu.read(&mut encoder, output);
        let pixels = gpu.finish(encoder, &[read], size).remove(0);
        let mut bounds = [size[0], size[1], 0, 0];
        for (index, pixel) in pixels.chunks_exact(4).enumerate() {
            if pixel[..3] != [0; 3] {
                let x = index as u32 % size[0];
                let y = index as u32 / size[0];
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x + 1),
                    bounds[3].max(y + 1),
                ];
            }
        }
        assert!(
            bounds[0] < bounds[2] && bounds[1] < bounds[3],
            "visible health pixels"
        );
        let extent = [bounds[2] - bounds[0], bounds[3] - bounds[1]];
        let frame_anchor = [
            ((anchor.0 - cam.camera_pos[0]) * zoom + 0.5).floor() as i32,
            ((anchor.1 - cam.camera_pos[1]) * zoom + 0.5).floor() as i32,
        ];
        let mut strip = Vec::new();
        for y in bounds[1]..bounds[3] {
            let offset = ((y * size[0] + bounds[0]) * 4) as usize;
            strip.extend_from_slice(&pixels[offset..offset + extent[0] as usize * 4]);
        }
        let offset = [
            bounds[0] as i32 - frame_anchor[0],
            bounds[1] as i32 - frame_anchor[1],
        ];
        if let Some((reference, reference_extent, reference_offset)) = &reference {
            assert_eq!(
                extent, *reference_extent,
                "zoom {zoom}: fixed health footprint"
            );
            assert!(
                &strip == reference,
                "zoom {zoom}: health border, pip texels and spacing; first differing byte {:?}",
                strip
                    .iter()
                    .zip(reference)
                    .position(|(actual, expected)| actual != expected)
            );
            // Allow whole-strip rounding by one screen pixel; every internal
            // pixel above must remain identical and the roof/parent attachment
            // must still follow the projected world point.
            assert!(
                (0..2).all(|axis| (offset[axis] - reference_offset[axis]).abs() <= 1),
                "zoom {zoom}: health follows its projected anchor"
            );
        } else {
            reference = Some((strip, extent, offset));
        }
    }
}

#[test]
#[ignore = "requires retail assets and GPU; original MTNK health strip A/Z and Display replay"]
fn native_mobile_health_strips_preserve_color_a_and_z() {
    native_status_controls(
        "tools/procedural_drawing_oracle/unit_health.json",
        "MTNK",
        EntityCategory::Unit,
    );
}

/// ShieldClass::DrawShieldBar_Other (0x6F683C) uses PIPBRD/E00 for the
/// background. Compare its production replay with the existing health-border
/// material using the same physical frame, so PIPS UV/material mixing fails.
#[cfg(feature = "phobos")]
#[test]
#[ignore = "requires retail assets and GPU; shield PIPBRD texture and E00 material"]
fn a_selected_mobile_shield_background_keeps_its_pipbrd_binding() {
    use crate::app::presentation::ui_overlays::TechnoExtras;
    use crate::rules::ini_parser::IniFile;
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &IniFile::from_str(
            "[MTNK]\nShieldType=S\n[ShieldTypes]\n0=S\n\
             [S]\nStrength=100\nInitialStrength=0\nRespawn=1\n",
        ),
    )
    .expect("physical Battle rules with an empty respawning shield");
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let size = [128, 96];
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let overlay = SelectionOverlay::new_on_device(&gpu.device, &gpu.queue, &batch, Some(&assets));
    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    sim.houses_mut_for_test()
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let id = sim
        .construct_object_limbo_at_height(
            "MTNK",
            "Americans",
            20,
            20,
            0,
            0,
            &retail.rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    let entity = sim.entity_mut_for_test(id).unwrap();
    entity.lifecycle.set_in_limbo_for_test(false);
    entity
        .seldom
        .discovery
        .set_owned_by_current_house_for_test(true);
    entity.seldom.selection.set_selected_for_test(true);
    // The held constructor binds the shield but deliberately skips Unlimbo's
    // Display submission. Establish that drawing prior for this consumer test.
    sim.resubmit_entity_display_for_test(id);
    assert!(sim.display_layers().layer_of(id).is_some());
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    let entity = sim.entities().get(id).unwrap();
    let coord = crate::sim::movement::ground_pose::object_get_coords(entity, None);
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let mut cam = camera(size);
    cam.camera_pos = [x - 64.0, y - 60.0];
    let record =
        crate::app::presentation::frame::ObjectRecord::of_test_sim(&sim, &retail.rules, id);
    let strip = techno_extras_for_parent(
        &sim,
        &record,
        Some(&retail.rules),
        &overlay,
        None,
        Some("Americans"),
        StatusViewport {
            camera: cam.camera_pos,
            size: size.map(|n| n as f32),
            zoom: 1.0,
            ignore_visibility: true,
        },
        HealthBarMode::Vanilla,
    );
    assert_eq!(strip.fills.len(), 17, "the empty shield adds no PIPS fills");
    let background = strip.shield_background.expect("selected shield border");
    let a = ShroudBuffer::fixture(
        &gpu.device,
        &gpu.queue,
        size,
        cam.camera_pos,
        &vec![127; (size[0] * size[1]) as usize],
    );
    batch.bind_shroud(&gpu.device, Some(&a));
    batch.write_camera(&gpu.queue, cam);
    let display = NativeDisplayOrder::new(&[id]);
    let mut pool = InstanceBufferPool::new();
    let mut outputs = Vec::new();
    for status in [
        TechnoExtras {
            shield_background: Some(background),
            ..Default::default()
        },
        TechnoExtras {
            background: Some(background),
            ..Default::default()
        },
    ] {
        let mut parent = OwnedPlannedObject::object(
            display.object_draw(id, SpriteEncoding::Plain).unwrap(),
            vec![],
        );
        parent.status = Some(status);
        let layer = lower_ground_object_instances(vec![parent]);
        pool.upload_on_device(
            &gpu.device,
            &gpu.queue,
            "object_extras",
            &layer.extras_instances,
        );
        let color = gpu.target(size, format);
        let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
        let cv = color.create_view(&Default::default());
        let dv = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            u16::MAX,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
        terrain.prepare(&gpu.device, &color, &dv, cam);
        super::object_extras::draw_object_extras(
            &mut encoder,
            &cv,
            &dv,
            &mut terrain,
            [0, 0, size[0], size[1]],
            &batch,
            Some(&overlay),
            pool.get("object_extras").map(|(buffer, _)| buffer),
            None,
            &layer,
        );
        let read = gpu.read(&mut encoder, &color);
        outputs.push(gpu.finish(encoder, &[read], size).remove(0));
    }
    assert!(outputs[1].chunks_exact(4).any(|pixel| pixel[..3] != [0; 3]));
    assert_eq!(
        outputs[0], outputs[1],
        "the shield border uses the PIPBRD/E00 draw"
    );
}

/// `0x006F6A8E..0x006F6AB0`: the mobile scale row starts at the draw point
/// (-10,+10) without `PixelSelectionBracketDelta=`, which only moves the
/// health bar.
#[test]
#[ignore = "requires retail assets and GPU; bracket delta leaves the scale pips in place"]
fn bracket_delta_moves_the_health_bar_but_not_the_scale_pips() {
    use crate::rules::ini_parser::IniFile;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let gpu = Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let overlay = SelectionOverlay::new_on_device(&gpu.device, &gpu.queue, &batch, Some(&assets));
    let strip = |delta: i32| {
        let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "XMP03T4.MAP",
            &IniFile::from_str(&format!(
                "[MTNK]\nPipScale=Ammo\nAmmo=3\nPixelSelectionBracketDelta={delta}\n"
            )),
        )
        .expect("physical Battle rules");
        let mut sim = Simulation::new();
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
        let id = sim
            .construct_object_limbo_at_height(
                "MTNK",
                "Americans",
                20,
                20,
                0,
                0,
                &retail.rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let entity = sim.entity_mut_for_test(id).unwrap();
        entity.lifecycle.set_in_limbo_for_test(false);
        entity
            .seldom
            .discovery
            .set_owned_by_current_house_for_test(true);
        entity.seldom.selection.set_selected_for_test(true);
        entity.install_ammo_for_test(Some(crate::sim::ammo::TechnoAmmo::new(3)));
        sim.resubmit_entity_display_for_test(id);
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
        sim.fog_mut_for_test().reveal_all_for_owner(owner);
        let entity = sim.entities().get(id).unwrap();
        let coord = crate::sim::movement::ground_pose::object_get_coords(entity, None);
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        let extras = techno_extras_for_parent(
            &sim,
            &ObjectRecord::of_test_sim(&sim, &retail.rules, id),
            Some(&retail.rules),
            &overlay,
            None,
            Some("Americans"),
            StatusViewport {
                camera: [x - 64.0, y - 60.0],
                size: [128.0, 96.0],
                zoom: 1.0,
                ignore_visibility: true,
            },
            HealthBarMode::Vanilla,
        );
        let y = |list: &[crate::render::batch::SpriteInstance]| {
            list.iter().map(|pip| pip.position).collect::<Vec<_>>()
        };
        (y(&extras.fills), y(&extras.scale))
    };
    let (flat_fills, flat_scale) = strip(0);
    let (raised_fills, raised_scale) = strip(-12);
    assert_eq!(flat_scale.len(), 3, "three Ammo pips");
    assert_eq!(raised_scale, flat_scale, "the scale row ignores the delta");
    assert_eq!(raised_fills[0][1], flat_fills[0][1] - 12.0, "the bar moves");
}

/// The disguised hover arm (`0x006F5E37..0x006F5E87`) through the strip
/// production draws: an enemy Mirage worn as terrain (Unit `+0xD0(1)`
/// `0x007465F0` NULL) draws no health while hovered until it is selected; a
/// Spy (Infantry `0x005226C0` falls back to the player's house) draws it.
#[test]
#[ignore = "requires retail assets and GPU; Mirage and Spy hover health through the production strip"]
fn a_hovered_enemy_mirage_worn_as_terrain_draws_no_health_strip() {
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .expect("physical Battle rules");
    let rules = &retail.rules;
    let assets = AssetManager::new(
        &std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap()),
        MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let gpu = Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let overlay = SelectionOverlay::new_on_device(&gpu.device, &gpu.queue, &batch, Some(&assets));
    let center = crate::util::lepton::absolute_leptons_to_screen(20 * 256 + 128, 20 * 256 + 128, 0);
    let health_fills = |name: &str, selected: bool| {
        let mut sim = Simulation::new();
        let player = sim.intern("Player");
        let owner = sim.intern("Enemy");
        // The frame's records capture what the local player sees.
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        let object = rules.object(name).unwrap();
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            1,
            20,
            20,
            0,
            0,
            owner,
            Health::new(object.strength),
            sim.intern(name),
            EntityCategory::from(object.category),
            0,
            5,
            false,
        );
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.seldom.selection.set_selected_for_test(selected);
        let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
        disguise.acquire(0, None, None);
        entity.seldom.disguise = Some(disguise);
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
        sim.fog_mut_for_test().reveal_all_for_owner(player);
        sim.entities_mut_for_test().insert(entity);
        sim.resubmit_entity_display_for_test(1);
        techno_extras_for_parent(
            &sim,
            &ObjectRecord::of_test_sim(&sim, rules, 1),
            Some(rules),
            &overlay,
            Some(1),
            Some("Player"),
            StatusViewport {
                camera: [center.0 - 400.0, center.1 - 300.0],
                size: [800.0, 600.0],
                zoom: 1.0,
                ignore_visibility: false,
            },
            HealthBarMode::Vanilla,
        )
        .fills
        .len()
    };
    assert_eq!(health_fills("MGTK", false), 0);
    assert!(health_fills("MGTK", true) > 0);
    assert!(health_fills("SPY", false) > 0);
}

#[test]
#[ignore = "requires retail assets and GPU; original GAPOWR health colors, phases and unchanged A/Z"]
fn native_building_health_strips_preserve_color_a_and_z() {
    native_status_controls(
        "tools/procedural_drawing_oracle/building_health.json",
        "GAPOWR",
        EntityCategory::Structure,
    );
}

#[test]
#[ignore = "requires retail assets and GPU; original MTNK rank prefix A/Z and parent order"]
fn native_mobile_rank_pips_preserve_color_a_and_z() {
    native_status_controls(
        "tools/procedural_drawing_oracle/unit_rank.json",
        "MTNK",
        EntityCategory::Unit,
    );
}

#[test]
#[ignore = "requires retail assets and GPU; original FV passenger PIPS2 and affected scale consumers"]
fn native_passenger_pips_preserve_color_a_z_and_parent_order() {
    native_status_controls(
        "tools/procedural_drawing_oracle/passenger_pips.json",
        "FV",
        EntityCategory::Unit,
    );
}

#[test]
#[ignore = "requires retail assets and GPU; original Carrier docked/empty PIPS2, independent rows and parent order"]
fn native_carrier_spawn_pips_preserve_color_a_z_and_parent_order() {
    native_status_controls(
        "tools/procedural_drawing_oracle/spawn_pips.json",
        "CARRIER",
        EntityCategory::Unit,
    );
}

// Ares GetPassengerPips (10044C90, hook 0x709D38) starts at the cargo tail.
#[test]
#[ignore = "requires retail assets and GPU; original Bio Reactor PIPS cargo-head order and Building pip rows"]
fn native_bio_reactor_pips_preserve_color_a_z_and_parent_order() {
    native_status_controls(
        "tools/procedural_drawing_oracle/absorber_pips.json",
        "YAPOWR",
        EntityCategory::Structure,
    );
}

#[test]
#[ignore = "requires retail assets and GPU; original ORCA ammo pips and native Aircraft projection"]
fn native_aircraft_ammo_pips_preserve_color_a_z_and_parent_order() {
    native_status_controls(
        "tools/procedural_drawing_oracle/ammo_pips.json",
        "ORCA",
        EntityCategory::Aircraft,
    );
}

#[test]
#[ignore = "requires retail assets and GPU; original MTNK group font pixels and parent composition"]
fn native_control_group_labels_preserve_color_a_z_and_parent_order() {
    native_status_controls(
        "tools/procedural_drawing_oracle/control_group_status.json",
        "MTNK",
        EntityCategory::Unit,
    );
}

#[test]
#[ignore = "requires retail assets and GPU; original damaged self-heal phase, A/Z and overlapping destination edits"]
fn native_damaged_self_heal_markers_preserve_color_a_z_and_parent_order() {
    native_status_controls(
        "tools/procedural_drawing_oracle/self_heal_status.json",
        "MTNK",
        EntityCategory::Unit,
    );
    native_self_heal_draw_fault_order();
}

fn native_self_heal_draw_fault_order() {
    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/self_heal_status.json");
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .expect("physical Battle rules");
    let assets = AssetManager::new(
        &std::path::PathBuf::from(std::env::var_os("RA2_DIR").unwrap()),
        MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let gpu = Gpu::new();
    let batch = BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Bgra8UnormSrgb,
    );
    let overlay = SelectionOverlay::new_on_device(&gpu.device, &gpu.queue, &batch, Some(&assets));
    let mut checked = 0;
    for row in native["divide_controls"].as_array().unwrap() {
        if row["path"] != "draw" {
            continue;
        }
        let mut rules = retail.rules.clone();
        let name = row["type_name"].as_str().unwrap();
        let infantry = name == "E1";
        let period = row["period"].as_i64().unwrap() as i32;
        if infantry {
            rules.general.self_heal_infantry_frames = period;
        } else {
            rules.general.self_heal_unit_frames = period;
        }
        let mut sim = Simulation::new();
        let owner = sim.intern("Owner");
        let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, true, 0, 10);
        let count = row["house_count"].as_i64().unwrap() as i32;
        crate::sim::arena_fixture::install_status_self_heal(
            &mut house,
            if infantry { count } else { 0 },
            if infantry { 0 } else { count },
        );
        sim.houses_mut_for_test().register(house);
        sim.session_mut_for_test()
            .set_binary_frame_for_test(row["binary_frame"].as_i64().unwrap() as u32);
        let object = rules.object(name).unwrap();
        let type_ref = sim.intern(name);
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            20,
            0,
            0,
            owner,
            Health::new(object.strength),
            type_ref,
            EntityCategory::from(object.category),
            0,
            5,
            false,
        );
        entity.lifecycle.set_in_limbo_for_test(false);
        entity.seldom.selection.set_selected_for_test(true);
        entity
            .seldom
            .discovery
            .set_owned_by_current_house_for_test(true);
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
        sim.fog_mut_for_test().reveal_all_for_owner(owner);
        sim.entities_mut_for_test().insert(entity);
        sim.resubmit_entity_display_for_test(1);
        let strip = techno_extras_for_parent(
            &sim,
            &ObjectRecord::of_test_sim(&sim, &rules, 1),
            Some(&rules),
            &overlay,
            None,
            Some("Owner"),
            StatusViewport {
                camera: [-380.0, 400.0],
                size: [160.0, 120.0],
                zoom: 1.0,
                ignore_visibility: true,
            },
            HealthBarMode::Vanilla,
        );
        // The original HasSelfHeal query precedes the divide. Drawing does
        // not skip the admitted divide for full health, unlike the AI arm.
        // gamemd traps there (IDIV at 0x0070A549 / 0x0070A5B5); VERA keeps
        // the marker on its steady frame instead, so the marker shows
        // exactly where gamemd faulted.
        assert_eq!(strip.self_heal.is_some(), !row["fault"].is_null(), "{row}");
        checked += 1;
    }
    assert_eq!(checked, 8);
}

// Ares TechnoClass_DrawExtras_PowerOff (10049FE0, hook 0x6F526C) replaces
// the wrench frame.
#[test]
#[ignore = "requires retail assets and GPU; original GAPOWR wrench prefix, MOUSEPAL N1 and both Extras visits"]
fn native_repair_wrenches_preserve_color_a_z_and_parent_order() {
    native_status_controls(
        "tools/procedural_drawing_oracle/repair_wrench.json",
        "GAPOWR",
        EntityCategory::Structure,
    );
}

#[test]
#[ignore = "requires retail assets and GPU; original Ivan clock prefix, MOUSEPAL N1 and retained parent order"]
fn native_bomb_clocks_preserve_color_a_z_and_parent_order() {
    native_status_controls(
        "tools/procedural_drawing_oracle/bomb_clock.json",
        "MTNK",
        EntityCategory::Unit,
    );
}

#[test]
#[ignore = "requires retail assets and GPU; original Ground2 PRIMARY loop, physical text and unchanged A/Z"]
fn native_primary_factory_labels_preserve_color_a_z_and_constructor_order() {
    native_building_status_labels("tools/procedural_drawing_oracle/primary_factory_status.json");
}

#[test]
#[ignore = "requires retail assets and GPU; original GAPOWR power text, retained House totals and unchanged A/Z"]
fn native_power_status_labels_preserve_color_a_z_and_constructor_order() {
    native_building_status_labels("tools/procedural_drawing_oracle/building_power_status.json");
}

#[test]
#[ignore = "requires GPU; revealed factory production cameo draw"]
fn factory_status_draw_samples_the_production_cameo_atlas() {
    use crate::app::presentation::ui_overlays::BuildingStatusRun;
    use crate::render::batch::SpriteInstance;

    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let size = [8, 8];
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    batch.write_camera(&gpu.queue, camera(size));
    let atlas =
        batch.create_texture_on_device(&gpu.device, &gpu.queue, &[255, 0, 0, 255], 1, 1, None);
    let mut pool = InstanceBufferPool::new();
    pool.upload_on_device(
        &gpu.device,
        &gpu.queue,
        "building_status",
        &[SpriteInstance {
            position: [2.0; 2],
            size: [4.0; 2],
            uv_size: [1.0; 2],
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        }],
    );
    let color = gpu.target(size, format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &cv,
        &dv,
        0,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
    terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
    super::object_extras::draw_building_status(
        &mut encoder,
        &cv,
        &dv,
        &mut terrain,
        [0, 0, size[0], size[1]],
        &batch,
        None,
        pool.get("building_status").map(|(buffer, _)| buffer),
        None,
        Some(&atlas),
        &[BuildingStatusRun::ProductionCameo(0)],
        batch.surface_camera_bind_group(),
    );
    let reads = [gpu.read(&mut encoder, &color)];
    let output = gpu.finish(encoder, &reads, size);
    let inside = (3 * size[0] as usize + 3) * 4;
    assert_eq!(output[0][inside..inside + 4], [0, 0, 255, 255]);
    assert_eq!(output[0][0..4], [0, 0, 0, 255]);
}

#[test]
fn native_power_status_reader_history_reaches_the_immutable_type() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;
    use crate::test_fixture::ini_sections;

    let native =
        crate::test_fixture::json("tools/procedural_drawing_oracle/building_power_status.json");
    let controls = &native["reader_controls"];
    let mut expected = controls["constructor"]["power_output"].as_i64().unwrap() as i32;
    let mut layers = RulesLayerStack::new(crate::rules::ini_parser::IniFile::from_str(
        "[BuildingTypes]\n0=GAPOWR\n[GAPOWR]\n",
    ));
    assert_eq!(
        RuleSet::from_rules_layers(&layers)
            .unwrap()
            .object("GAPOWR")
            .unwrap()
            .power,
        expected
    );
    for row in controls["history"].as_array().unwrap() {
        let reads = row["power_reads"].as_array().unwrap();
        if let Some(read) = reads.last() {
            expected = read["value"].as_i64().unwrap() as i32;
        }
        layers.push(RulesLayerKind::Scenario, ini_sections(&row["sections"]));
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_eq!(
            rules.object("GAPOWR").unwrap().power,
            expected,
            "{} original admitted Power reader",
            row["name"]
        );
    }
    if let Some(retail) =
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    {
        let last = native["type_layer_fields"]
            .as_array()
            .unwrap()
            .last()
            .unwrap();
        assert_eq!(
            retail.rules.object("GAPOWR").unwrap().power,
            last["after"]["power_output"].as_i64().unwrap() as i32,
            "physical RULESMD/LANGRULE/Battle/XMP03T4 GAPOWR Power"
        );
    }
}

fn native_building_status_labels(fixture: &'static str) {
    use crate::app::presentation::ui_overlays::build_building_status_render_instances;
    use crate::sim::{command::Command, house_state::HouseState};
    use std::collections::BTreeSet;

    let native = crate::test_fixture::json(fixture);
    if native.get("producer_priors").is_some() {
        let producer =
            crate::test_fixture::json("tools/spatial_oracle/building_manual_primary.json");
        for (key, phase) in [("primary_on", 3), ("primary_off", 5)] {
            assert_eq!(
                native["producer_priors"][key]["value"],
                producer["cases"][0]["phases"][phase]["state"]["primary"][1],
                "the renderer's primary-byte priors come from original Event17 output"
            );
        }
    }
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .expect("physical Battle INIs");
    let root = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("retail root"));
    let mut assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    crate::map::theater::load_theater(
        &mut assets,
        native["raw_file_inputs"]["theater"].as_str().unwrap(),
    )
    .expect("normal active theater assets");
    for name in native["raw_file_inputs"]["absent"].as_array().unwrap() {
        let name = name.as_str().unwrap();
        assert!(
            assets.get_ref(name).is_none(),
            "normal AssetManager confirms absent native filename probe {name}"
        );
    }
    for source in native["physical_inputs"].as_array().unwrap() {
        let name = source["name"].as_str().unwrap();
        assert_eq!(
            crate::util::sha256::sha256_hex(assets.get_ref(name).expect("physical input")),
            source["sha256"].as_str().unwrap(),
            "normal AssetManager winner for {name}"
        );
    }
    let csf_bytes = assets.get_ref("ra2md.csf").expect("active-YR CSF");
    assert_eq!(
        crate::util::sha256::sha256_hex(csf_bytes),
        native["retail_csf"]["sha256"].as_str().unwrap()
    );
    let csf = crate::assets::csf_file::CsfFile::from_bytes(csf_bytes).unwrap();
    for (key, value) in native["retail_csf"]["labels"].as_object().unwrap() {
        assert_eq!(csf.text(key).as_ref(), value.as_str().unwrap());
    }
    let short_rules = primary_label_rules_with_fixed_art_override(&assets, &root);
    let gpu = Gpu::new();
    for format in [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let overlay =
            SelectionOverlay::new_on_device(&gpu.device, &gpu.queue, &batch, Some(&assets));
        let fnt = crate::assets::fnt_file::FntFile::from_bytes(
            assets.get_ref("GAME.FNT").expect("physical GAME.FNT"),
        )
        .unwrap();
        let font =
            crate::render::bit_font::BitFont::from_fnt(&gpu.device, &gpu.queue, &batch, &fnt);
        let mut pool = InstanceBufferPool::new();
        for row in native["raster_controls"].as_array().unwrap() {
            let input = &row["input"];
            let rules = if input["foundation_override"].is_null() {
                &retail.rules
            } else {
                assert_eq!(input["foundation_override"], "1x1");
                &short_rules
            };
            let size = pair(&input["size"]);
            let clip: [u32; 4] =
                std::array::from_fn(|index| input["clip"][index].as_u64().unwrap() as u32);
            let mut cam = camera(size);
            cam.camera_pos = [
                input["camera"][0].as_i64().unwrap() as f32,
                input["camera"][1].as_i64().unwrap() as f32
                    + crate::util::lepton::absolute_leptons_to_screen(0, 0, 0).1,
            ];
            let mut sim = Simulation::new();
            sim.intern_rule_type_ids(rules);
            sim.resolve_type_handles(rules);
            let owner = sim.intern("Owner");
            let ally = sim.intern("Ally");
            sim.session_mut_for_test().set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
            );
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(owner));
            for house in [owner, ally] {
                sim.houses_mut_for_test()
                    .register(HouseState::new(house, 0, None, true, 0, 10));
            }
            if let Some(totals) = input["retained_house_power"].as_object() {
                for (name, values) in totals {
                    // Native IHouse4F6A00/4F6A10 query these supplied retained
                    // slots. Drawing must not recompute them from the actors.
                    let house = sim.interner().get(name).unwrap();
                    let mut power = crate::sim::power_system::PowerState::default();
                    power.set_total_output_for_test(values["output"].as_i64().unwrap() as i32);
                    power.set_total_drain_for_test(values["drain"].as_i64().unwrap() as i32);
                    sim.power_states_mut_for_test().insert(house, power);
                }
            }
            for (admitted, asker, other) in [
                (
                    input["owner_allied_to_current"].as_bool().unwrap(),
                    "ALLY",
                    "OWNER",
                ),
                (
                    input["current_allied_to_owner"].as_bool().unwrap(),
                    "OWNER",
                    "ALLY",
                ),
            ] {
                if admitted {
                    sim.house_alliances_mut_for_test()
                        .entry(asker.to_owned())
                        .or_default()
                        .insert(other.to_owned());
                }
            }
            let mut colors = crate::map::houses::HouseColorMap::new();
            let mut opportunities = BTreeSet::new();
            for (index, actor) in input["actors"].as_array().unwrap().iter().enumerate() {
                assert_eq!(
                    actor["display_bits"], 0,
                    "non-allied discovery producer is outside this control"
                );
                let id = index as u64 + 1;
                let name = actor["type_name"].as_str().unwrap();
                let object = rules.object(name).unwrap();
                assert_eq!(
                    object.foundation.dimensions().0,
                    row["native_foundation_width"].as_u64().unwrap() as u16
                );
                let type_ref = sim.intern(name);
                let actor_owner = if actor["owner"] == "Owner" {
                    owner
                } else {
                    ally
                };
                let xyz: [i32; 3] =
                    std::array::from_fn(|axis| actor["location"][axis].as_i64().unwrap() as i32);
                let mut entity = GameEntity::new_at_frame_zero_for_test(
                    id,
                    (xyz[0] / 256) as u16,
                    (xyz[1] / 256) as u16,
                    0,
                    0,
                    actor_owner,
                    Health::new(object.strength),
                    type_ref,
                    EntityCategory::Structure,
                    0,
                    5,
                    false,
                );
                entity
                    .seldom
                    .type_facts
                    .set_foundation_for_test(object.foundation.clone().into());
                entity.position.put_location(DriveCoord {
                    x: xyz[0],
                    y: xyz[1],
                    z: xyz[2],
                });
                entity.lifecycle.set_in_limbo_for_test(false);
                entity
                    .lifecycle
                    .set_cell_marked_for_test(actor["marked"].as_bool().unwrap());
                entity
                    .seldom
                    .selection
                    .set_selected_for_test(actor["selected"].as_bool().unwrap());
                sim.entities_mut_for_test().insert(entity);
                sim.append_house_base_building_for_test(id);
                if actor["primary"].as_bool().unwrap() {
                    assert!(sim.apply_command(
                        "Owner",
                        &Command::TogglePrimaryFactory { entity_id: id },
                        Some(rules),
                    ));
                }
                assert_eq!(
                    sim.production().is_primary_factory(id),
                    actor["primary"].as_bool().unwrap()
                );
                if actor["body_opportunity"].as_bool().unwrap() {
                    opportunities.insert(id);
                }
                let color = crate::rules::house_colors::HouseColorIndex(
                    rules
                        .color_schemes
                        .iter()
                        .position(|scheme| scheme.name == actor["color"].as_str().unwrap())
                        .unwrap() as u8,
                );
                colors.insert(actor["owner"].as_str().unwrap().to_owned(), color);
            }
            let labels = build_building_status_render_instances(
                &sim,
                &crate::app::presentation::frame::PresentationFrame::of_test(&sim, rules),
                &opportunities,
                owner,
                &colors,
                &rules.house_color_ramps,
                &font,
                &csf,
                cam.camera_pos,
                1.0,
                clip.map(|value| value as i32),
                rules,
                // The native comparison draws gamemd's labels only.
                false,
                false, // VERA convenience help off for the native comparison
                |_, _| None,
            );
            assert_eq!(
                labels.runs.len(),
                row["text_draws"].as_array().unwrap().len(),
                "{} label admission",
                row["name"]
            );
            for (run, draw) in labels
                .runs
                .iter()
                .zip(row["text_draws"].as_array().unwrap())
            {
                let crate::app::presentation::ui_overlays::BuildingStatusRun::Text {
                    rectangles,
                    text,
                } = run
                else {
                    panic!("{} expected native status text", row["name"]);
                };
                let at = |field: &str, index: usize| draw[field][index].as_i64().unwrap() as f32;
                // The backing gamemd fills, clipped to the view.
                let backing = &labels.instances[rectangles.start as usize];
                assert_eq!(
                    (backing.position, backing.size),
                    (
                        [
                            at("rect", 0) + cam.camera_pos[0],
                            at("rect", 1) + cam.camera_pos[1]
                        ],
                        [at("rect", 2), at("rect", 3)],
                    ),
                    "{} original clipped text rect",
                    row["name"]
                );
                // A glyph's instance sits at its ink, not at the pen, so the
                // origin is checked as where the font puts the first glyph
                // of gamemd's text drawn from gamemd's origin.
                let native_text = font.build_text(
                    draw["text"].as_str().unwrap(),
                    at("result_position", 0) + cam.camera_pos[0],
                    at("result_position", 1) + cam.camera_pos[1],
                    1.0,
                    0.0,
                    [1.0; 3],
                    [0.0, 0.0],
                );
                assert_eq!(
                    labels.instances[text.start as usize].position, native_text[0].position,
                    "{} original centered text origin",
                    row["name"]
                );
                assert!(draw["stages"].as_array().unwrap().iter().all(|stage| {
                    ["a_reads", "a_writes", "z_reads", "z_writes"]
                        .iter()
                        .all(|key| stage[*key].as_u64() == Some(0))
                }));
            }
            pool.upload_on_device(
                &gpu.device,
                &gpu.queue,
                "building_status",
                &labels.instances,
            );
            let a_input =
                vec![input["a_value"].as_u64().unwrap() as u8; (size[0] * size[1]) as usize];
            let a = ShroudBuffer::fixture(&gpu.device, &gpu.queue, size, cam.camera_pos, &a_input);
            batch.bind_shroud(&gpu.device, Some(&a));
            batch.write_camera(&gpu.queue, cam);
            let color = gpu.target(size, format);
            let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
            let cv = color.create_view(&Default::default());
            let dv = depth.create_view(&Default::default());
            let initial = encoded(input["background"].as_u64().unwrap() as u16, format)
                .repeat((size[0] * size[1]) as usize);
            write_color(&gpu, &color, size, &initial);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let old_z = input["old_z"].as_u64().unwrap() as u16;
            clear(&mut encoder, &cv, &dv, old_z, wgpu::LoadOp::Load);
            let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
            terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
            super::object_extras::draw_building_status(
                &mut encoder,
                &cv,
                &dv,
                &mut terrain,
                clip,
                &batch,
                Some(&overlay),
                pool.get("building_status").map(|(buffer, _)| buffer),
                Some(font.atlas()),
                None,
                &labels.runs,
                batch.surface_camera_bind_group(),
            );
            let reads = [
                gpu.read(&mut encoder, &color),
                gpu.read(&mut encoder, &depth),
            ];
            let output = gpu.finish(encoder, &reads, size);
            assert_pixels(
                &output[0],
                &initial,
                &row["pixels"],
                size,
                format,
                false,
                row,
            );
            assert_z(&output[1], &vec![old_z; (size[0] * size[1]) as usize], row);
            for (actual, expected) in gpu
                .read_float_texels(a.gpu_source().0, [0, 0], size)
                .iter()
                .zip(&a_input)
            {
                assert_eq!(
                    (actual[0] * 255.0).round() as u8,
                    *expected,
                    "{} A unchanged",
                    row["name"]
                );
            }
        }
    }
}

/// The width1 control changes fixed ART before the production Rules process
/// starts; reparsing a merged scenario would lose native reader chronology.
fn primary_label_rules_with_fixed_art_override(
    assets: &AssetManager,
    root: &std::path::Path,
) -> crate::rules::ruleset::RuleSet {
    use crate::rules::{ini_parser::IniFile, retail_sources::RetailRulesSources};
    let mut sources = RetailRulesSources::select(assets).unwrap();
    sources
        .artmd
        .ini
        .merge(&IniFile::from_str("[GAWEAP]\nFoundation=1x1\n"));
    let audio = crate::rules::audio_sources::AudioDefinitions::select(assets);
    let mut owner = sources
        .into_owner(
            std::sync::Arc::clone(audio.sounds()),
            std::sync::Arc::clone(audio.eva()),
        )
        .unwrap();
    let mut scenario_assets = assets.clone();
    scenario_assets.register_neutral_archives().unwrap();
    crate::map::scenario_sources::list_skirmish_scenario_records_with_assets(
        root,
        &mut scenario_assets,
        None,
    )
    .unwrap();
    let map = crate::map::source::load_map_by_name_or_path_with_assets(
        root,
        "XMP03T4.MAP",
        &scenario_assets,
    )
    .unwrap();
    let mode =
        crate::rules::retail_sources::select_ini(&scenario_assets, "MPBattleMD.ini").unwrap();
    let (mut rules, _, art, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(&mode.ini)),
            &map.map.ini,
        )
        .unwrap()
        .into_parts();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn native_status_controls(fixture: &'static str, type_name: &str, category: EntityCategory) {
    let native = crate::test_fixture::json(fixture);
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .expect("physical Battle INIs");
    let rules = &retail.rules;
    let root = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("retail root"));
    let assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL).unwrap();
    for source in native["physical_inputs"].as_array().unwrap() {
        let name = source["name"].as_str().unwrap();
        let (bytes, archive) = assets
            .get_with_source_ref(name)
            .expect("normal retail lookup");
        assert_eq!(
            crate::util::sha256::sha256_hex(bytes),
            source["sha256"].as_str().unwrap(),
            "physical input {name}"
        );
        if matches!(
            name.to_ascii_uppercase().as_str(),
            "BOMBCURS.SHP" | "WRENCH.SHP" | "MOUSEPAL.PAL"
        ) {
            eprintln!(
                "normal STOCK_DIGITAL {name}: {archive}, {} bytes, {}",
                bytes.len(),
                source["sha256"]
            );
        }
    }
    let gpu = Gpu::new();
    for format in [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let overlay =
            SelectionOverlay::new_on_device(&gpu.device, &gpu.queue, &batch, Some(&assets));
        let mut pool = InstanceBufferPool::new();
        let font = native.get("native_font").map(|_| {
            let fnt = crate::assets::fnt_file::FntFile::from_bytes(
                assets.get_ref("GAME.FNT").expect("physical GAME.FNT"),
            )
            .expect("production font parser");
            crate::render::bit_font::BitFont::from_fnt(&gpu.device, &gpu.queue, &batch, &fnt)
        });
        for row in [
            "raster_controls",
            "composition_controls",
            "garrison_controls",
        ]
        .into_iter()
        .flat_map(|key| native[key].as_array().into_iter().flatten())
        {
            let composed = row.get("before_body_pixels").is_some();
            let wrench_composed = row.get("body_overwritten_wrench_pixels").is_some();
            let input = &row["input"];
            let missing_e1_pass = input["actors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|actor| actor["unrelated_e1_pass"].as_bool().unwrap_or(false));
            let patched = input["scenario_patch"]
                .as_str()
                .or(missing_e1_pass.then_some("[E1]\nStrength=125\n"))
                .map(|source| {
                    crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
                        "XMP03T4.MAP",
                        &crate::rules::ini_parser::IniFile::from_str(source),
                    )
                    .expect("native admitted scenario section")
                });
            let base_rules = patched.as_ref().map_or(rules, |retail| &retail.rules);
            let size_overridden_rules = input
                .get("current_type_size_override_after_read")
                .filter(|override_input| !override_input.is_null())
                .map(|override_input| {
                    let mut rules = (*base_rules).clone();
                    super::super::passenger_pip_tests::apply_native_size_override_for_test(
                        &mut rules,
                        override_input,
                    );
                    rules
                });
            let rules = size_overridden_rules.as_ref().unwrap_or(base_rules);
            let size = pair(&input["size"]);
            let tactical_clip: [u32; 4] = input
                .get("tactical_clip")
                .or_else(|| input.get("clip"))
                .map_or([0, 0, size[0], size[1]], |clip| {
                    std::array::from_fn(|index| clip[index].as_u64().unwrap() as u32)
                });
            let mut cam = camera(size);
            // The shared projection's world-row origin is +15. Native camera
            // and original Location are supplied independently in the corpus.
            cam.camera_pos = [
                input["camera"][0].as_i64().unwrap() as f32,
                input["camera"][1].as_i64().unwrap() as f32
                    + crate::util::lepton::absolute_leptons_to_screen(0, 0, 0).1,
            ];
            let mut sim = Simulation::new();
            sim.session_mut_for_test().set_binary_frame_for_test(
                input["binary_frame"]
                    .as_i64()
                    .or(input["frame"].as_i64())
                    .or(row["frame"].as_i64())
                    .unwrap_or(0) as u32,
            );
            sim.session_mut_for_test()
                .game_options_mut_for_test()
                .game_speed = input["speed"]
                .as_i64()
                .or(row["speed"].as_i64())
                .unwrap_or(1) as i32;
            if native.get("health_palette").is_some() {
                crate::sim::arena_fixture::flat_ground(&mut sim, rules);
            }
            let owner = sim.intern("Owner");
            let enemy = sim.intern("Enemy");
            // The frame's records capture what the local player sees.
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(owner));
            if input.get("self_heal_infantry").is_some() || input.get("self_heal_units").is_some() {
                let mut house =
                    crate::sim::house_state::HouseState::new(owner, 0, None, true, 0, 10);
                crate::sim::arena_fixture::install_status_self_heal(
                    &mut house,
                    input["self_heal_infantry"].as_i64().unwrap_or(0) as i32,
                    input["self_heal_units"].as_i64().unwrap_or(0) as i32,
                );
                sim.houses_mut_for_test().register(house);
            }
            *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(64, 64);
            sim.fog_mut_for_test().reveal_all_for_owner(owner);
            if let Some(overrides) = input["cell_overrides"].as_array() {
                // These controls declare the default for the whole native
                // cell plane, then override raw and height-projected cells.
                if let Some(bits) = input["cell_bits"].as_u64() {
                    for y in 0..64 {
                        for x in 0..64 {
                            sim.fog_mut_for_test()
                                .set_ground_bits_for_test(owner, x, y, bits as u8);
                        }
                    }
                }
                for cell in overrides {
                    if let Some(level) = cell["level"].as_u64() {
                        sim.resolved_terrain_mut_for_test()
                            .as_mut()
                            .unwrap()
                            .cell_mut_for_test(
                                cell["cell"][0].as_u64().unwrap() as u16,
                                cell["cell"][1].as_u64().unwrap() as u16,
                            )
                            .unwrap()
                            .level = level as u8;
                    }
                }
            }
            let mut parents = Vec::new();
            let mut groups = vec![Vec::new(); 10];
            let mut house_colors = crate::map::houses::HouseColorMap::new();
            if font.is_some() {
                let gold = crate::rules::house_colors::HouseColorIndex(
                    rules
                        .color_schemes
                        .iter()
                        .position(|scheme| scheme.name == "Gold")
                        .expect("physical Gold scheme") as u8,
                );
                house_colors.insert("Owner".to_owned(), gold);
                house_colors.insert("Enemy".to_owned(), gold);
            }
            let mut row_has_building = false;
            let ids = if composed {
                row["body_admissions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|body| if body["actor"] == 0 { 901 } else { 2 })
                    .collect()
            } else if input["actors"].as_array().unwrap().len() == 1 {
                vec![901]
            } else {
                vec![901, 2]
            };
            let display = NativeDisplayOrder::new(&ids);
            for (index, actor) in input["actors"].as_array().unwrap().iter().enumerate() {
                let id = if index == 0 { 901 } else { 2 };
                let name = actor["type_name"].as_str().unwrap_or(type_name);
                let object = rules.object(name).expect("native actor type");
                let type_ref = sim.intern(name);
                let actor_category = EntityCategory::from(object.category);
                row_has_building |= actor_category == EntityCategory::Structure;
                let xyz: [i32; 3] =
                    std::array::from_fn(|i| actor["location"][i].as_i64().unwrap() as i32);
                let mut entity = GameEntity::new_at_frame_zero_for_test(
                    id,
                    (xyz[0] / 256) as u16,
                    (xyz[1] / 256) as u16,
                    0,
                    0,
                    if actor["owner_is_current"].as_bool().unwrap_or(true) {
                        owner
                    } else {
                        enemy
                    },
                    Health::new(
                        actor["health"]
                            .as_i64()
                            .unwrap_or(i64::from(object.strength)) as i32,
                    ),
                    type_ref,
                    actor_category,
                    0,
                    5,
                    false,
                );
                entity
                    .seldom
                    .type_facts
                    .set_foundation_for_test(object.foundation.clone().into());
                entity.position.put_location(DriveCoord {
                    x: xyz[0],
                    y: xyz[1],
                    z: xyz[2],
                });
                entity.lifecycle.set_in_limbo_for_test(false);
                if let Some(repairing) = actor["repairing"].as_bool() {
                    crate::sim::arena_fixture::install_status_repair(&mut entity, repairing);
                }
                entity
                    .seldom
                    .selection
                    .set_selected_for_test(actor["selected"].as_bool().unwrap());
                entity.seldom.discovery.set_owned_by_current_house_for_test(
                    actor["owned_by_current_house"].as_bool().unwrap_or(true),
                );
                if let Some(state) = actor["cloak_state"].as_i64() {
                    assert_eq!(
                        actor["cloak_progress"].as_i64().unwrap_or(0),
                        0,
                        "bounded cloak prior"
                    );
                    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
                    cloak.set_state_for_test(state as i32);
                    entity.cloak = Some(Box::new(cloak));
                }
                if actor["disguised"].as_bool().unwrap_or(false) {
                    let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
                    disguise.acquire(
                        0,
                        None,
                        actor["disguised_as_current_house"]
                            .as_bool()
                            .unwrap_or(false)
                            .then_some(owner),
                    );
                    entity.seldom.disguise = Some(disguise);
                }
                let cell = ((xyz[0] / 256) as u16, (xyz[1] / 256) as u16);
                if let Some(bits) = input["cell_bits"].as_u64() {
                    sim.fog_mut_for_test()
                        .set_ground_bits_for_test(owner, cell.0, cell.1, bits as u8);
                }
                if let Some(overrides) = input["cell_overrides"].as_array() {
                    for cell in overrides {
                        if let Some(bits) = cell["bits"].as_u64() {
                            sim.fog_mut_for_test().set_ground_bits_for_test(
                                owner,
                                cell["cell"][0].as_u64().unwrap() as u16,
                                cell["cell"][1].as_u64().unwrap() as u16,
                                bits as u8,
                            );
                        }
                    }
                }
                for _ in 0..actor["sensor_count"].as_u64().unwrap_or(0) {
                    sim.fog_mut_for_test()
                        .increment_sensor_at(owner, cell.0, cell.1);
                }
                for _ in 0..actor["disguise_detect_count"].as_u64().unwrap_or(0) {
                    sim.fog_mut_for_test()
                        .disguise_detect_add_at(owner, cell, 1);
                }
                entity.veterancy.set_raw_for_test(
                    crate::util::native_x87::NativeF32Bits::from_bits(
                        actor["veterancy_raw_bits"].as_u64().unwrap_or(0) as u32,
                    ),
                );
                if let Some(states) = actor["node_states"].as_array() {
                    use crate::sim::spawn_manager::{SpawnManagerState, SpawnSlot, SpawnSlotState};
                    let spawn_type = sim.intern(object.spawns.as_deref().unwrap());
                    let slots = states
                        .iter()
                        .enumerate()
                        .map(|(slot, state)| {
                            let state = match state.as_i64().expect("native node state") {
                                0 => SpawnSlotState::ReadyDocked,
                                1 => SpawnSlotState::KamikazeWait,
                                2 => SpawnSlotState::InFlight,
                                3 => SpawnSlotState::Attacking,
                                4 => SpawnSlotState::ComingHome,
                                6 => SpawnSlotState::Reloading,
                                7 => SpawnSlotState::Regenerating,
                                other => panic!("unsupported native node prior {other}"),
                            };
                            SpawnSlot::for_test(
                                (state != SpawnSlotState::Regenerating)
                                    .then_some(10_000 + index as u64 * 100 + slot as u64),
                                state,
                                crate::sim::timer::CdTimer::default(),
                                false,
                            )
                        })
                        .collect();
                    // Explicit consumer node priors; real constructor/flight/
                    // recall/reload run in presentation::spawn_pip_tests.
                    let manager = SpawnManagerState::for_test(spawn_type, slots);
                    assert_eq!(
                        manager.count_docked_spawns() as u64,
                        row["actor_results"][index]["spawn_count_docked"]
                            .as_u64()
                            .unwrap(),
                        "{} original CountDockedSpawns6B7D50",
                        row["name"]
                    );
                    entity.spawn_manager = Some(Box::new(manager));
                }
                if object.passengers > 0 || object.max_number_occupants > 0 {
                    use crate::sim::passenger::{PassengerCargo, PassengerRole};
                    let is_garrison = actor_category == EntityCategory::Structure
                        && object.can_be_occupied
                        && !object.absorbs_passengers();
                    let capacity = if is_garrison {
                        object.max_number_occupants
                    } else {
                        object.passengers as u32
                    };
                    let mut cargo = PassengerCargo::new(capacity, object.size_limit);
                    let names: Vec<_> = actor["passengers"].as_array().map_or_else(
                        || actor["passenger"].as_str().into_iter().collect(),
                        |names| names.iter().map(|name| name.as_str().unwrap()).collect(),
                    );
                    for (passenger_index, name) in names.into_iter().enumerate() {
                        let passenger_type = rules.object(name).unwrap();
                        if let Some(native) = actor["occupy_pip_override"].as_u64() {
                            assert_eq!(
                                passenger_type.occupy_pip(),
                                native as u32,
                                "admitted native reader state reaches the garrison consumer",
                            );
                        }
                        let passenger_ref = sim.intern(name);
                        let passenger_id = 1_000 + index as u64 * 100 + passenger_index as u64;
                        let passenger = GameEntity::new_at_frame_zero_for_test(
                            passenger_id,
                            0,
                            0,
                            0,
                            0,
                            owner,
                            Health::new(passenger_type.strength),
                            passenger_ref,
                            EntityCategory::from(passenger_type.category),
                            0,
                            5,
                            false,
                        );
                        sim.entities_mut_for_test().insert(passenger);
                        // Garrison rows supply a post-admission drawing hold;
                        // CanBeOccupiedBy uses MaxNumberOccupants rather than
                        // the transport SizeLimit gate. Transport and absorber
                        // rows retain this SizeLimit prior check.
                        if !is_garrison {
                            assert!(
                                cargo.can_accept(passenger_type.size),
                                "{} cargo prior for {name}",
                                row["name"]
                            );
                        }
                        cargo.board_forced_chain(&[(passenger_id, passenger_type.size)]);
                    }
                    if actor["unload"].as_bool().unwrap_or(false)
                        && let Some(head) = cargo.passengers().first().copied()
                    {
                        // Realize the oracle's after-removal hold through the
                        // public cargo owner. The production unload mission
                        // exercises its private RemoveFirst path separately.
                        assert!(cargo.disembark(head));
                    }
                    if let Some(native_types) =
                        row["actor_results"][index]["cargo_types"].as_array()
                    {
                        let cargo_types: Vec<_> = cargo
                            .passengers()
                            .iter()
                            .map(|id| {
                                sim.interner()
                                    .resolve(sim.entities().get(*id).unwrap().type_ref())
                            })
                            .collect();
                        assert_eq!(
                            cargo_types,
                            native_types
                                .iter()
                                .map(|name| name.as_str().unwrap())
                                .collect::<Vec<_>>(),
                            "{} original cargo-head order",
                            row["name"]
                        );
                    }
                    // Explicit drawing-consumer hold prior. Actual command,
                    // Limbo and departure lifecycle has separate production tests.
                    if is_garrison {
                        // Retain the same supplied drawing order in its
                        // canonical store; transport rows still own Cargo.
                        entity
                            .passenger_role_mut_for_test()
                            .set_occupants_for_test(cargo.passengers().to_vec(), 0);
                    } else {
                        entity.set_passenger_role_for_test(PassengerRole::transport(cargo));
                    }
                }
                if let Some(count) = actor["capture_count"].as_u64() {
                    let weapon = object
                        .weapon_at(0)
                        .and_then(|name| rules.weapon(name))
                        .unwrap();
                    crate::sim::arena_fixture::install_status_capture_count(
                        &mut entity,
                        weapon.damage,
                        weapon.infinite_mind_control,
                        count as u32,
                    );
                }
                if actor.get("ore_bales").is_some() || actor.get("gem_bales").is_some() {
                    crate::sim::arena_fixture::install_status_miner_cargo(
                        &mut entity,
                        object,
                        rules,
                        actor["ore_bales"].as_u64().unwrap_or(0) as usize,
                        actor["gem_bales"].as_u64().unwrap_or(0) as usize,
                    );
                }
                if let Some(stage) = actor["ammo_initialization"].as_str() {
                    let (initialized, current, pending) =
                        crate::sim::arena_fixture::install_status_ammo_state(
                            &mut entity,
                            object,
                            stage,
                            actor["current_ammo"].as_i64().map(|value| {
                                i32::try_from(value).expect("native signed Ammo prior")
                            }),
                        );
                    let result = &row["actor_results"][index];
                    assert_eq!(
                        i64::from(entity.techno_pip_fill_level(object, rules, None)),
                        result["fill_count"].as_i64().unwrap(),
                    );
                    assert_eq!(
                        i64::from(object.pip_max(rules)),
                        result["pip_max"].as_i64().unwrap()
                    );
                    assert_eq!(
                        i64::from(initialized),
                        result["initialized_ammo"].as_i64().unwrap()
                    );
                    assert_eq!(i64::from(current), result["current_ammo"].as_i64().unwrap());
                    assert_eq!(pending, result["pending_release"].as_bool().unwrap());
                }
                if font.is_some() {
                    let native_actor = &row["actor_results"][index];
                    let slot = native_actor["group_slot"].as_i64().unwrap();
                    if (0..10).contains(&slot) {
                        // Native TeamCreate1..10 stores0..9; the existing
                        // input owner indexes displayed digits1..9,0.
                        groups[((slot + 1) % 10) as usize].push(id);
                    }
                    let rgb = crate::render::palette_light::house_color_rgb(
                        &rules.house_color_ramps,
                        house_colors["Owner"],
                    );
                    assert_eq!(serde_json::json!(rgb), native_actor["house_rgb"]);
                }
                sim.entities_mut_for_test().insert(entity);
                sim.resubmit_entity_display_for_test(id);
                if let Some(start) = actor["bomb_start_frame"].as_i64() {
                    // Drawing-consumer prior established by native Attach.
                    // Use the existing Bomb owner for the retained record and
                    // its real second-UpdateAll visibility cadence; the planter
                    // is outside the supplied Display parents.
                    let planter = 90_000 + index as u64;
                    let ivan = rules.object("IVAN").expect("physical Crazy Ivan");
                    let ivan_type = sim.intern("IVAN");
                    let mut entity = GameEntity::new_at_frame_zero_for_test(
                        planter,
                        50,
                        50,
                        0,
                        0,
                        owner,
                        Health::new(ivan.strength),
                        ivan_type,
                        EntityCategory::Infantry,
                        0,
                        5,
                        false,
                    );
                    entity.lifecycle.set_in_limbo_for_test(false);
                    sim.entities_mut_for_test().insert(entity);
                    if !sim.houses().contains_key(&owner) {
                        sim.houses_mut_for_test().register(
                            crate::sim::house_state::HouseState::new(owner, 0, None, false, 0, 10),
                        );
                    }
                    let frame = sim.session().binary_frame();
                    sim.session_mut_for_test()
                        .set_binary_frame_for_test(start as u32);
                    sim.bomb_attach_for_test(planter, Some(id), rules);
                    sim.bomb_list_update_for_test(rules);
                    if actor["bomb_visible"].as_bool().unwrap_or(true) {
                        sim.bomb_list_update_for_test(rules);
                    }
                    sim.session_mut_for_test().set_binary_frame_for_test(frame);
                    let record = sim
                        .bomb_observation(usize::MAX)
                        .records
                        .into_iter()
                        .find(|record| record.carrier_id == id)
                        .unwrap();
                    let native_bomb = if composed {
                        &row["bomb"]
                    } else {
                        &row["actor_results"][index]["bomb"]
                    };
                    let native_frame = if composed {
                        row["draws"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|draw| {
                                draw["asset"] == "BOMBCURS.SHP"
                                    && draw["actor"].as_u64() == Some(index as u64)
                            })
                            .and_then(|draw| draw["frame"].as_i64())
                    } else {
                        row["actor_results"][index]["clock_frame"].as_i64()
                    };
                    assert_eq!(
                        i64::from(record.start_frame),
                        native_bomb["start_frame"].as_i64().unwrap()
                    );
                    assert_eq!(
                        i64::from(record.end_frame),
                        native_bomb["end_frame"].as_i64().unwrap(),
                    );
                    assert_eq!(
                        sim.bomb_seen_by(id, owner),
                        actor["bomb_visible"].as_bool().unwrap_or(true),
                        "{} retained BombVisible",
                        row["name"],
                    );
                    assert_eq!(
                        sim.entities()
                            .get(id)
                            .unwrap()
                            .bomb
                            .as_ref()
                            .unwrap()
                            .clock_frame(
                                frame as i32,
                                rules.combat_damage.ivan_timed_delay,
                                rules.combat_damage.ivan_icon_flicker_rate
                            )
                            .map(i64::from),
                        native_frame,
                        "{} native GetClockFrame",
                        row["name"],
                    );
                }
                if actor["native_ai_before_draw"] == true {
                    // Original component AI6FA793 heals299->300 at75 before
                    // its Extras call. Use the real Rust tick owner and check
                    // the consumed native post-health. Its post-tick clock is
                    //76; healthy600 is phase-independent, so this does not
                    //claim identical whole-game frame scheduling.
                    sim.set_logic_order_for_test(vec![id]);
                    sim.advance_tick(&[], Some(rules), None, None, 33);
                    assert_eq!(
                        i64::from(sim.entities().get(id).unwrap().health.current()),
                        row["actor_results"][index]["health_after_native_ai"]
                            .as_i64()
                            .unwrap(),
                        "{} actual AI before Extras",
                        row["name"],
                    );
                }
                if actor["sinking"].as_bool().unwrap_or(false) {
                    sim.begin_ship_sinking(
                        id,
                        rules,
                        &mut crate::sim::world::FrameEffects::default(),
                    );
                }
                let mut strip = techno_extras_for_parent(
                    &sim,
                    &ObjectRecord::of_test_sim(&sim, rules, id),
                    Some(rules),
                    &overlay,
                    actor["hovered"].as_bool().unwrap_or(false).then_some(id),
                    Some("Owner"),
                    StatusViewport {
                        camera: cam.camera_pos,
                        size: size.map(|x| x as f32),
                        zoom: 1.0,
                        ignore_visibility: false,
                    },
                    HealthBarMode::Vanilla,
                );
                if input["entry_boundary"] == "extras_prefix" {
                    // The original component stops6F534E before rank/health.
                    // Consume only that produced prefix, keeping complete
                    // Extras replay for the separate native body compositions.
                    strip = crate::app::presentation::ui_overlays::TechnoExtras {
                        bomb_clock: strip.bomb_clock,
                        wrench: strip.wrench,
                        ..Default::default()
                    };
                }
                let clocks: Vec<_> = row["draws"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|draw| {
                        draw["asset"] == "BOMBCURS.SHP"
                            && draw["actor"].as_u64() == Some(index as u64)
                            && (!composed
                                || draw["phase"]
                                    .as_str()
                                    .is_some_and(|phase| phase.ends_with("first_extras")))
                    })
                    .collect();
                assert_eq!(
                    usize::from(strip.bomb_clock.is_some()),
                    clocks.len(),
                    "{} actor{index} clock admission",
                    row["name"]
                );
                if let (Some(instance), Some(draw)) = (&strip.bomb_clock, clocks.first()) {
                    assert_eq!(draw["flags"], 0xE00);
                    let expected = overlay
                        .bomb_clock()
                        .unwrap()
                        .instance(
                            draw["frame"].as_u64().unwrap() as usize,
                            (
                                draw["point"][0].as_i64().unwrap() as f32 + cam.camera_pos[0],
                                draw["point"][1].as_i64().unwrap() as f32 + cam.camera_pos[1],
                            ),
                            instance.depth,
                        )
                        .unwrap();
                    assert_eq!(
                        instance.position, expected.position,
                        "{} native clock render point",
                        row["name"]
                    );
                    assert_eq!(
                        instance.uv_origin, expected.uv_origin,
                        "{} native clock frame",
                        row["name"]
                    );
                    assert_eq!(instance.z_adjust, draw["z_adjust"].as_i64().unwrap() as f32);
                    assert_eq!(instance.alpha, 1.0);
                }
                let wrenches: Vec<_> = row["draws"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|draw| {
                        draw["asset"] == "WRENCH.SHP"
                            && draw["actor"].as_u64() == Some(index as u64)
                            && (!composed
                                || draw["phase"]
                                    .as_str()
                                    .is_some_and(|phase| phase.ends_with("first_extras")))
                    })
                    .collect();
                assert_eq!(
                    usize::from(strip.wrench.is_some()),
                    wrenches.len(),
                    "{} actor{index} wrench admission",
                    row["name"]
                );
                if let (Some(instance), Some(draw)) = (&strip.wrench, wrenches.first()) {
                    assert_eq!(draw["flags"], 0xE00);
                    let expected = overlay
                        .repair_wrench()
                        .unwrap()
                        .instance(
                            draw["frame"].as_u64().unwrap() as usize,
                            (
                                draw["point"][0].as_i64().unwrap() as f32 + cam.camera_pos[0],
                                draw["point"][1].as_i64().unwrap() as f32 + cam.camera_pos[1],
                            ),
                            instance.depth,
                        )
                        .unwrap();
                    assert_eq!(
                        instance.position, expected.position,
                        "{} native wrench render point",
                        row["name"]
                    );
                    assert_eq!(
                        instance.uv_origin, expected.uv_origin,
                        "{} native wrench frame",
                        row["name"]
                    );
                    assert_eq!(instance.z_adjust, draw["z_adjust"].as_i64().unwrap() as f32);
                    assert_eq!(instance.alpha, 1.0);
                }
                let native_pips: Vec<_> = row["draws"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|draw| {
                        draw["asset"] == "PIPS.SHP"
                            && !matches!(draw["frame"].as_i64(), Some(14 | 15 | 19))
                            && draw["actor"].as_u64() == Some(index as u64)
                            && (!composed
                                || draw["phase"]
                                    .as_str()
                                    .is_some_and(|phase| phase.ends_with("first_extras")))
                    })
                    .collect();
                assert_eq!(
                    strip.fills.len() + usize::from(strip.self_heal.is_some()),
                    native_pips.len(),
                    "{} actor{index} pip commands",
                    row["name"]
                );
                for (instance, draw) in strip
                    .fills
                    .iter()
                    .chain(strip.self_heal.iter())
                    .zip(native_pips)
                {
                    assert_eq!(
                        draw["flags"],
                        0x600 + instance.draw_state.native_selector_bits(),
                        "{}: native plain/half-destination material",
                        row["name"]
                    );
                    let expected = overlay
                        .pips()
                        .unwrap()
                        .instance(
                            draw["frame"].as_u64().unwrap() as usize,
                            (
                                draw["point"][0].as_i64().unwrap() as f32 + cam.camera_pos[0],
                                draw["point"][1].as_i64().unwrap() as f32 + cam.camera_pos[1],
                            ),
                            instance.depth,
                        )
                        .unwrap();
                    assert_eq!(
                        instance.position, expected.position,
                        "{} native point",
                        row["name"]
                    );
                    assert_eq!(
                        instance.uv_origin, expected.uv_origin,
                        "{} native frame",
                        row["name"]
                    );
                }
                let scales: Vec<_> = row["draws"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|draw| {
                        draw["asset"] == "PIPS2.SHP" && draw["actor"].as_u64() == Some(index as u64)
                    })
                    .collect();
                assert_eq!(
                    strip.scale.len(),
                    scales.len(),
                    "{} PIPS2 commands",
                    row["name"]
                );
                for (instance, draw) in strip.scale.iter().zip(scales) {
                    assert_eq!(draw["flags"], 0x600);
                    let expected = overlay
                        .scale_pips()
                        .unwrap()
                        .instance(
                            draw["frame"].as_u64().unwrap() as usize,
                            (
                                draw["point"][0].as_i64().unwrap() as f32 + cam.camera_pos[0],
                                draw["point"][1].as_i64().unwrap() as f32 + cam.camera_pos[1],
                            ),
                            instance.depth,
                        )
                        .unwrap();
                    assert_eq!(
                        instance.position, expected.position,
                        "{} scale point",
                        row["name"]
                    );
                    assert_eq!(
                        instance.uv_origin, expected.uv_origin,
                        "{} scale frame",
                        row["name"]
                    );
                }
                let ranks: Vec<_> = row["draws"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|draw| {
                        draw["asset"] == "PIPS.SHP"
                            && draw["actor"].as_u64() == Some(index as u64)
                            && matches!(draw["frame"].as_i64(), Some(14 | 15 | 19))
                    })
                    .collect();
                assert_eq!(
                    usize::from(strip.rank.is_some()),
                    ranks.len(),
                    "{} actor{index} rank admission",
                    row["name"]
                );
                if let (Some(instance), Some(draw)) = (&strip.rank, ranks.first()) {
                    assert_eq!(draw["flags"], 0xE00);
                    let expected = overlay
                        .pips()
                        .unwrap()
                        .instance(
                            draw["frame"].as_u64().unwrap() as usize,
                            (
                                draw["point"][0].as_i64().unwrap() as f32 + cam.camera_pos[0],
                                draw["point"][1].as_i64().unwrap() as f32 + cam.camera_pos[1],
                            ),
                            instance.depth,
                        )
                        .unwrap();
                    assert_eq!(
                        instance.position, expected.position,
                        "{} rank native point",
                        row["name"]
                    );
                    assert_eq!(
                        instance.uv_origin, expected.uv_origin,
                        "{} rank native frame",
                        row["name"]
                    );
                    assert_eq!(instance.z_adjust, draw["z_adjust"].as_i64().unwrap() as f32);
                    assert_eq!(
                        instance.alpha, 1.0,
                        "rank does not inherit body cloak opacity"
                    );
                }
                let draw = display.object_draw(id, SpriteEncoding::Plain).unwrap();
                let mut parent = if actor_category == EntityCategory::Structure {
                    OwnedPlannedObject::building(draw, vec![])
                } else {
                    OwnedPlannedObject::object(draw, vec![])
                };
                parent.status = Some(strip);
                if wrench_composed && actor["selected"] == true {
                    let center = crate::sim::movement::ground_pose::object_get_coords(
                        sim.entities().get(id).unwrap(),
                        sim.resolved_terrain(),
                    );
                    // Native6F53F5..542B uses87F6C4/index15 on these
                    // non-submerged parents. The existing bracket corpus pins
                    // that independent PALETTE N53 input; MOUSEPAL is N1.
                    let bracket = crate::test_fixture::json(
                        "tools/procedural_drawing_oracle/building_brackets.json",
                    );
                    parent.brackets = Some(
                        crate::app::presentation::selection_brackets::building_bracket_lines(
                            [center.x, center.y, center.z],
                            rules.building_dimensions(object),
                            cam.camera_pos.map(|value| value as i32),
                            bracket["palette"]["native_convert"]["selected_word"]
                                .as_u64()
                                .unwrap() as u16,
                        ),
                    );
                }
                parents.push(parent);
            }
            if let Some(font) = &font {
                let labels = crate::app::presentation::ui_overlays::build_control_group_status_render_instances(
                    &sim, &crate::app::presentation::frame::PresentationFrame::of_test(&sim, rules), &groups,
                    input["actors"].as_array().unwrap().iter().enumerate()
                        .find(|(_, actor)| actor["hovered"].as_bool().unwrap_or(false))
                        .map(|(index, _)| if index == 0 { 901 } else { 2 }),
                    Some(owner), false, &house_colors, &rules.house_color_ramps,
                    font, cam.camera_pos, size[0] as f32, size[1] as f32,
                    tactical_clip.map(|value| value as i32), Some(rules),
                );
                let mut labels = labels;
                for parent in &mut parents {
                    parent.status.as_mut().unwrap().group =
                        labels.remove(&parent.parent.id).unwrap_or_default();
                }
            }
            let a_input =
                vec![input["a_value"].as_u64().unwrap() as u8; (size[0] * size[1]) as usize];
            let a = ShroudBuffer::fixture(&gpu.device, &gpu.queue, size, cam.camera_pos, &a_input);
            batch.bind_shroud(&gpu.device, Some(&a));
            batch.write_camera(&gpu.queue, cam);
            // Builders can discover these in ID/atlas order. The exact same
            // lowering used by the app restores retained Display order.
            parents.reverse();
            let mut layer = lower_ground_object_instances(parents);
            pool.upload_on_device(
                &gpu.device,
                &gpu.queue,
                "object_extras",
                &layer.extras_instances,
            );
            let color = gpu.target(size, format);
            let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
            let cv = color.create_view(&Default::default());
            let dv = depth.create_view(&Default::default());
            let background = input["background"].as_u64().unwrap_or(0) as u16;
            let mut initial = encoded(background, format).repeat((size[0] * size[1]) as usize);
            if composed {
                install_pixels(&mut initial, &row["ground_pixels"], size, format);
            }
            write_color(&gpu, &color, size, &initial);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let old_z = input["old_z"].as_u64().unwrap_or(u64::from(u16::MAX)) as u16;
            let mut z = vec![old_z; (size[0] * size[1]) as usize];
            if composed {
                install_z(&mut z, &row["ground_z"], size);
                crate::render::terrain_draw_gpu_tests::seed_depth_grid(
                    &gpu,
                    &mut encoder,
                    &dv,
                    &z,
                    size[0],
                );
            } else {
                clear(&mut encoder, &cv, &dv, old_z, wgpu::LoadOp::Load);
            }
            let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
            terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
            if wrench_composed {
                terrain.bind_surface_line_a(&gpu.device, Some(&a));
                terrain.begin_surface_lines();
                let viewport = crate::render::surface_line::SurfaceLineViewport {
                    camera: cam.camera_pos.map(|value| value as i32),
                    clip: tactical_clip.map(|value| value as i32),
                    z_origin_y: 0,
                    zoom: 1.0,
                };
                layer.line_batches = layer
                    .surface_draws
                    .iter()
                    .map(|lines| {
                        terrain.prepare_surface_lines(
                            &gpu.device,
                            &gpu.queue,
                            std::iter::empty(),
                            lines.iter().copied(),
                            &[],
                            &[],
                            &[],
                            viewport,
                            |_| false,
                        )
                    })
                    .collect();
                for run in &mut layer.extras_runs {
                    if let super::draw_plan_lowering::ObjectExtrasRun::Lines {
                        lines, batch, ..
                    } = run
                    {
                        *batch = terrain.prepare_surface_lines(
                            &gpu.device,
                            &gpu.queue,
                            std::iter::empty(),
                            layer.extras_lines[lines.clone()]
                                .iter()
                                .copied()
                                .map(crate::render::surface_line::SurfaceDraw::Line),
                            &[],
                            &[],
                            &[],
                            viewport,
                            |_| false,
                        );
                    }
                }
            }
            if row_has_building {
                // This native snapshot is immediately before actor0's body.
                // A later selected neighbor has not reached its initial visit
                // yet. Retain the actual production ranges through that
                // parent, then restore the full layer for the late sweep.
                let deferred_initial = if wrench_composed {
                    let end = layer
                        .runs
                        .iter()
                        .rposition(|run| {
                            if let super::draw_plan_lowering::ObjectTexture::Status(index) =
                                run.target
                            {
                                matches!(
                                    layer.extras_runs[index],
                                    super::draw_plan_lowering::ObjectExtrasRun::Status {
                                        parent: 901,
                                        ..
                                    }
                                )
                            } else {
                                false
                            }
                        })
                        .expect("first parent retains its initial status")
                        + 1;
                    layer.runs.split_off(end)
                } else {
                    Vec::new()
                };
                // Replay the actual initial Building Extras marker with the
                // same instance range used by the app's later Extras sweep.
                super::merge_passes::draw_native_object_pass(
                    &mut encoder,
                    crate::app::render::merge_passes::ObjectDrawPhase::Display,
                    &cv,
                    &dv,
                    &mut terrain,
                    tactical_clip,
                    &batch,
                    None,
                    &layer,
                    None,
                    None,
                    None,
                    None,
                    None,
                    batch.default_zshape_bind_group(),
                    overlay_resource(&overlay, &pool).map(|(overlay, buffer)| {
                        (overlay, buffer, font.as_ref().map(|font| font.atlas()))
                    }),
                    None,
                );
                let reads = [
                    gpu.read(&mut encoder, &color),
                    gpu.read(&mut encoder, &depth),
                ];
                let output = gpu.finish(encoder, &reads, size);
                layer.runs.extend(deferred_initial);
                assert_pixels(
                    &output[0],
                    &initial,
                    if composed {
                        &row["before_body_pixels"]
                    } else {
                        &row["pixels"]
                    },
                    size,
                    format,
                    composed,
                    row,
                );
                assert_z(&output[1], &z, row);
                encoder = gpu.device.create_command_encoder(&Default::default());
                if composed {
                    // Original body admission, shape and BUILDNGZ execution
                    // supplied these sampled color/Z values. This seam checks
                    // the health consumer across a real body interval; it
                    // makes no GPU-body or whole-frame parity claim.
                    install_pixels(&mut initial, &row["before_late_pixels"], size, format);
                    write_color(&gpu, &color, size, &initial);
                    install_z(&mut z, &row["before_late_z"], size);
                    crate::render::terrain_draw_gpu_tests::seed_depth_grid(
                        &gpu,
                        &mut encoder,
                        &dv,
                        &z,
                        size[0],
                    );
                    assert!(row["body_admissions"].as_array().unwrap().len() > 0);
                }
            }
            super::object_extras::draw_object_extras(
                &mut encoder,
                &cv,
                &dv,
                &mut terrain,
                tactical_clip,
                &batch,
                Some(&overlay),
                pool.get("object_extras").map(|(buffer, _)| buffer),
                font.as_ref().map(|font| font.atlas()),
                &layer,
            );
            if category == EntityCategory::Unit {
                if row["name"] == "healthy_a127" {
                    use super::draw_plan_lowering::{ObjectExtrasRun, ObjectLayerPass};
                    let mut fenced = ObjectLayerPass::default();
                    let ObjectExtrasRun::Status {
                        rank,
                        background,
                        fills,
                        scale,
                        ..
                    } = &layer.extras_runs[0]
                    else {
                        panic!("native healthy strip must retain its parent run");
                    };
                    // A clipped building's empty line batch still separates
                    // adjacent health groups. Keep this below Metal's pool limit
                    // so the missing-accounting regression fails without hanging.
                    // These opaque native stores are idempotent; final color/A/Z
                    // must still match the same original healthy control.
                    for parent in 0..129 {
                        fenced.extras_runs.push(ObjectExtrasRun::Status {
                            parent,
                            bomb_clock: None,
                            wrench: None,
                            power_off: None,
                            rank: *rank,
                            rank_insignia: None,
                            background: *background,
                            shield_background: None,
                            fills: fills.clone(),
                            scale: scale.clone(),
                            group_rectangles: 0..0,
                            group_text: 0..0,
                            digital_text: Vec::new(),
                            digital_shapes: Vec::new(),
                            talk_bubble: None,
                            self_heal: None,
                        });
                        fenced.extras_runs.push(ObjectExtrasRun::Lines {
                            parent: parent + 1000,
                            lines: 0..0,
                            batch: Default::default(),
                        });
                    }
                    super::object_extras::draw_object_extras(
                        &mut encoder,
                        &cv,
                        &dv,
                        &mut terrain,
                        tactical_clip,
                        &batch,
                        Some(&overlay),
                        pool.get("object_extras").map(|(buffer, _)| buffer),
                        font.as_ref().map(|font| font.atlas()),
                        &fenced,
                    );
                    assert!(
                        terrain.submissions() > 0,
                        "closed health passes must reach the shared submission owner before encoder finish"
                    );
                }
            }
            let reads = [
                gpu.read(&mut encoder, &color),
                gpu.read(&mut encoder, &depth),
            ];
            let output = gpu.finish(encoder, &reads, size);
            assert_pixels(
                &output[0],
                &initial,
                &row["pixels"],
                size,
                format,
                composed,
                row,
            );
            assert_z(&output[1], &z, row);
            let a_actual = gpu.read_float_texels(a.gpu_source().0, [0, 0], size);
            for (actual, expected) in a_actual.iter().zip(&a_input) {
                assert_eq!(
                    (actual[0] * 255.0).round() as u8,
                    *expected,
                    "{} A unchanged",
                    row["name"]
                );
            }
        }
    }
}

fn overlay_resource<'a>(
    overlay: &'a SelectionOverlay,
    pool: &'a InstanceBufferPool,
) -> Option<(&'a SelectionOverlay, &'a wgpu::Buffer)> {
    pool.get("object_extras")
        .map(|(buffer, _)| (overlay, buffer))
}

fn write_color(gpu: &Gpu, color: &wgpu::Texture, size: [u32; 2], bytes: &[u8]) {
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: color,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 4),
            rows_per_image: Some(size[1]),
        },
        color.size(),
    );
}

fn install_pixels(bytes: &mut [u8], pixels: &Value, size: [u32; 2], format: wgpu::TextureFormat) {
    for pixel in pixels.as_array().unwrap() {
        let offset = (pixel[1].as_u64().unwrap() as usize * size[0] as usize
            + pixel[0].as_u64().unwrap() as usize)
            * 4;
        bytes[offset..offset + 4]
            .copy_from_slice(&encoded(pixel[2].as_u64().unwrap() as u16, format));
    }
}

fn install_z(z: &mut [u16], pixels: &Value, size: [u32; 2]) {
    for pixel in pixels.as_array().unwrap() {
        z[pixel[1].as_u64().unwrap() as usize * size[0] as usize
            + pixel[0].as_u64().unwrap() as usize] = pixel[2].as_u64().unwrap() as u16;
    }
}

fn assert_pixels(
    actual: &[u8],
    initial: &[u8],
    pixels: &Value,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    sampled: bool,
    row: &Value,
) {
    let mut expected = initial.to_vec();
    install_pixels(&mut expected, pixels, size, format);
    if sampled {
        for pixel in pixels.as_array().unwrap() {
            let (x, y) = (
                pixel[0].as_u64().unwrap() as usize,
                pixel[1].as_u64().unwrap() as usize,
            );
            let offset = (y * size[0] as usize + x) * 4;
            assert_eq!(
                &actual[offset..offset + 4],
                &expected[offset..offset + 4],
                "{} {format:?} sample({x},{y})",
                row["name"]
            );
        }
    } else {
        for (index, pixel) in actual.chunks_exact(4).enumerate() {
            assert_eq!(
                pixel,
                &expected[index * 4..index * 4 + 4],
                "{} {format:?} color({},{})",
                row["name"],
                index % size[0] as usize,
                index / size[0] as usize
            );
        }
    }
}

fn assert_z(actual: &[u8], expected: &[u16], row: &Value) {
    for (index, pixel) in actual.chunks_exact(4).enumerate() {
        assert_eq!(
            crate::render::native_z::stored_z(f32::from_le_bytes(pixel.try_into().unwrap())),
            expected[index],
            "{} Z{index}",
            row["name"]
        );
    }
}

fn pair(value: &Value) -> [u32; 2] {
    std::array::from_fn(|i| value[i].as_u64().unwrap() as u32)
}

#[test]
fn retail_carrier_spawn_fields_match_original_layered_readers() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/spawn_pips.json");
    let defaults = crate::rules::ruleset::RuleSet::from_ini(
        &crate::rules::ini_parser::IniFile::from_str("[VehicleTypes]\n0=CARRIER\n[CARRIER]\n"),
    )
    .unwrap();
    for (object, expected) in [
        (
            defaults.object("CARRIER").unwrap(),
            &native["readers"]["constructor"],
        ),
        (
            retail.rules.object("CARRIER").unwrap(),
            &native["readers"]["result"],
        ),
    ] {
        //710AF0 constructor and714E97..714F16 read Spawns, Regen, Number,
        //then Reload, retaining current signed defaults. Stock positive rates
        //do not certify the existing negative-rate configuration projection.
        assert_eq!(
            serde_json::json!({
                "spawns": object.spawns,
                "spawns_number": object.spawns_number,
                "spawn_regen_rate": object.spawn_regen_rate,
                "spawn_reload_rate": object.spawn_reload_rate,
            }),
            serde_json::json!({
                "spawns": expected["spawns"],
                "spawns_number": expected["spawns_number"],
                "spawn_regen_rate": expected["spawn_regen_rate"],
                "spawn_reload_rate": expected["spawn_reload_rate"],
            })
        );
    }
}

#[test]
fn retail_ivan_clock_tuning_matches_original_layered_readers() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/bomb_clock.json");
    let empty = crate::rules::ini_parser::IniFile::from_str("[CombatDamage]\nFixture=1\n");
    let constructor = crate::rules::combat_damage::CombatDamageDefaults::from_ini_section(
        empty.section("CombatDamage").unwrap(),
    );
    for (actual, expected) in [
        (&constructor, &native["readers"]["constructor"]),
        (&retail.rules.combat_damage, &native["readers"]["result"]),
    ] {
        for (value, key) in [
            (actual.ivan_damage, "ivan_damage"),
            (actual.ivan_timed_delay, "ivan_timed_delay"),
            (actual.ivan_icon_flicker_rate, "ivan_icon_flicker_rate"),
        ] {
            assert_eq!(i64::from(value), expected[key].as_i64().unwrap(), "{key}");
        }
    }
}

#[test]
fn retail_gapowr_repair_fields_match_original_layered_readers() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/repair_wrench.json");
    let result = &native["readers"]["result"];
    let object = retail.rules.object("GAPOWR").unwrap();
    assert_eq!(object.repairable, result["repairable"].as_bool().unwrap());
    assert_eq!(
        object.click_repairable,
        result["click_repairable"].as_bool().unwrap()
    );
    assert_eq!(
        i64::from(object.strength),
        result["strength"].as_i64().unwrap()
    );
    assert_eq!(i64::from(object.cost), result["cost"].as_i64().unwrap());
    let default = crate::rules::object_type::ObjectType::from_ini_section(
        "REPAIR_DEFAULT",
        &crate::rules::ini_parser::IniFile::from_str("[REPAIR_DEFAULT]\nFixture=1\n")
            .section("REPAIR_DEFAULT")
            .unwrap(),
        crate::rules::object_type::ObjectCategory::Building,
    );
    assert_eq!(
        default.repairable,
        native["readers"]["constructor"]["repairable"]
            .as_bool()
            .unwrap()
    );
    assert_eq!(
        default.click_repairable,
        native["readers"]["constructor"]["click_repairable"]
            .as_bool()
            .unwrap()
    );
}

#[test]
fn retail_mtnk_health_fields_match_original_layered_readers() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/unit_health.json");
    let result = &native["readers"]["result"];
    let object = retail.rules.object("MTNK").unwrap();
    assert_eq!(object.strength, result["strength"].as_i64().unwrap() as i32);
    assert_eq!(
        object.pixel_selection_bracket_delta,
        result["delta"].as_i64().unwrap() as i32
    );
    assert_eq!(object.pip_scale, crate::rules::object_type::PipScale::None);
    assert_eq!(
        retail.rules.general.condition_red,
        result["condition_red"].as_f64().unwrap()
    );
    assert_eq!(
        retail.rules.general.condition_yellow,
        result["condition_yellow"].as_f64().unwrap()
    );
}

#[test]
fn retail_gapowr_health_fields_match_original_layered_readers() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let native = crate::test_fixture::json("tools/procedural_drawing_oracle/building_health.json");
    let result = &native["readers"]["result"];
    let object = retail.rules.object("GAPOWR").unwrap();
    assert_eq!(object.strength, result["strength"].as_i64().unwrap() as i32);
    assert_eq!(
        object.pixel_selection_bracket_delta,
        result["delta"].as_i64().unwrap() as i32
    );
    assert_eq!(object.pip_scale, crate::rules::object_type::PipScale::None);
    assert_eq!(
        retail.rules.general.condition_red,
        result["condition_red"].as_f64().unwrap()
    );
    assert_eq!(
        retail.rules.general.condition_yellow,
        result["condition_yellow"].as_f64().unwrap()
    );
    let dimensions = retail.rules.building_dimensions(object);
    let expected: [i32; 3] =
        std::array::from_fn(|i| native["readers"]["dimensions"][i].as_i64().unwrap() as i32);
    assert_eq!(dimensions, expected);
}
