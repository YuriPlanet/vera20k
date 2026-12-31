use super::*;
use crate::render::unit_atlas::UnitAtlas;
use crate::render::unit_pose_cache::VxlPoseFrameCache;
use crate::render::voxel_image_cache::{VoxelCache, VoxelImageCache, VoxelImageKey};

#[test]
fn repeated_parts_respect_both_keys_cache_bypass_and_pool_resets() {
    // A barrel can use the turret's cache key while requesting its own art.
    let key = UnitSpriteKey {
        type_id: "TANK".into(),
        turret_index: 0,
        facing: 248,
        layer: VxlLayer::Barrel,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let raised = UnitSpriteKey {
        barrel_pitch: 1,
        ..key.clone()
    };
    let atlas = UnitAtlas::from_test_pixel_sprites(vec![
        (key.clone(), vec![1; 16], 4, 4),
        (raised.clone(), vec![2; 32], 4, 8),
    ]);
    let image = VoxelImageKey::new(
        VoxelCache::Barrel,
        UnitSpriteKey {
            layer: VxlLayer::Turret,
            ..key.clone()
        },
    );
    let mut parts = FrameParts::default();
    let mut poses = VxlPoseFrameCache::default();
    let mut images = VoxelImageCache::default();
    let mut draw = |images: &mut VoxelImageCache, key: &UnitSpriteKey, extra, disabled| {
        let drawer = VoxelDrawer {
            disable_voxel_cache: disabled,
            ..Default::default()
        };
        let record = VoxelImageKey {
            extra,
            ..image.clone()
        };
        parts
            .stable(&mut poses, images, &atlas, None, drawer, Some(record), key)
            .unwrap()
    };
    let first = draw(&mut images, &key, 0, false);
    assert!(first.bit_blit);
    let hit = VoxelPartDraw {
        bit_blit: false,
        ..first
    };
    assert_eq!(draw(&mut images, &key, 0, false), hit);
    assert_eq!(draw(&mut images, &key, 0, true), first);
    assert_eq!(draw(&mut images, &key, 0, false), hit);
    assert_ne!(draw(&mut images, &raised, 0, false).entry, hit.entry);
    assert!(draw(&mut images, &raised, 1, false).bit_blit);
    assert_eq!(draw(&mut images, &key, 0, false), hit);
    // A shadow can flush all four caches between two otherwise identical draws.
    let shadow = VoxelImageKey::new(VoxelCache::Shadow, key.clone());
    images.render_shadow(
        Some(shadow),
        false,
        crate::render::voxel_image_cache::POOL_BYTES + 1,
        [4, 4],
    );
    assert_eq!(draw(&mut images, &key, 0, false), first);
    assert_eq!(draw(&mut images, &key, 0, false), hit);
    images.load_game();
    assert_eq!(draw(&mut images, &key, 0, false), first);
}

fn alternate_voxel_style_rules() -> crate::rules::ruleset::RuleSet {
    use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet};
    let art =
        IniFile::from_str("[SCHP]\nVoxel=yes\n[PLAIN]\nUseBuffer=no\n[BUFFERED]\nUseBuffer=yes\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[VehicleTypes]\n0=PLAIN\n1=BUFFERED\n2=MINER\n\
             [PLAIN]\nImage=SCHP\nStrength=100\nIsSimpleDeployer=yes\nUnloadingClass=BUFFERED\n\
             [BUFFERED]\nImage=SCHP\nStrength=100\nIsSimpleDeployer=yes\nUnloadingClass=PLAIN\n\
             [MINER]\nImage=SCHP\nStrength=100\nHarvester=yes\nUnloadingClass=BUFFERED\n",
        ),
        &art,
    )
    .unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules
}

#[test]
fn turret_offset_reads_the_drawn_image_art_section() {
    use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet};
    let art = IniFile::from_str("[SHIPART]\nVoxel=yes\nTurretOffset=265\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[VehicleTypes]\n0=VESSEL\n\
             [VESSEL]\nImage=SHIPART\nStrength=100\nTurret=yes\n",
        ),
        &art,
    )
    .unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let object = rules.object("VESSEL").unwrap();
    let entry = drawn_model_art_entry(rules.art(), "VESSEL", Some(object)).unwrap();
    assert_eq!(entry.effective_turret_offset(false), [265, 0, 0]);
}

/// Stock73B4D8 selects UnloadingClass art, while706F02 reads the actual
/// drawer's UseBuffer. A hit retains the first draw's style in either case.
#[test]
fn alternate_voxel_models_keep_the_first_drawers_raster_style() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let rules = alternate_voxel_style_rules();
    let mut sim = crate::sim::world::Simulation::new();
    let mut actors = Vec::new();
    for (name, x) in [("PLAIN", 10), ("BUFFERED", 12)] {
        let id = sim
            .spawn_object(name, "Americans", x, 10, 0, &rules)
            .unwrap();
        sim.entity_mut_for_test(id)
            .unwrap()
            .set_unit_simple_deploy_for_test(true, false, false);
        actors.push((name, id));
    }
    let mut atlas = None;
    crate::render::unit_atlas::admit_world_models(
        &mut atlas,
        sim.entities(),
        &assets,
        Some(&rules),
        Some(sim.interner()),
        8192,
    );
    let atlas = atlas.unwrap();
    let reference =
        crate::render::unit_atlas::UnitModel::load(&assets, "PLAIN", Some(&rules)).unwrap();
    let vpl = assets
        .get_ref("VOXELS.VPL")
        .and_then(|data| crate::assets::vpl_file::VplFile::from_bytes(data).ok());
    for ((actual, id), (selected, depth_tested)) in actors
        .into_iter()
        .zip([("BUFFERED", false), ("PLAIN", true)])
    {
        let record = crate::app::presentation::frame::ObjectRecord::of_test_sim(&sim, &rules, id);
        let (model, _) = unit_body_draw(
            &record,
            sim.interner(),
            Some(&rules),
            EntityDrawBand::Ground,
            sim.session().binary_frame(),
            crate::render::draw_state::ObserverDrawContext::default(),
            None,
        )
        .unwrap();
        assert_eq!(model, selected);
        let key = UnitSpriteKey {
            type_id: model.as_ref().into(),
            turret_index: 0,
            facing: 8,
            layer: VxlLayer::Composite,
            frame: 1,
            slope_type: 0,
            barrel_pitch: 0,
        };
        let expected = if depth_tested {
            reference.render_depth_tested(&key, vpl.as_ref(), None, false)
        } else {
            reference.render(&key, vpl.as_ref(), None, &mut None, false)
        }
        .unwrap()
        .0;
        let mut pose_cache = VxlPoseFrameCache::default();
        let live = atlas.images(&assets, Some(&rules));
        let image = VoxelImageKey::new(VoxelCache::Body, key.clone());
        let mut images = VoxelImageCache::default();
        let mut parts = FrameParts::default();
        let mut draw = |poses: &mut VxlPoseFrameCache, images: &mut VoxelImageCache, drawer| {
            parts
                .stable(
                    poses,
                    images,
                    &atlas,
                    Some(live),
                    drawer,
                    Some(image.clone()),
                    &key,
                )
                .unwrap()
        };
        let first = draw(
            &mut pose_cache,
            &mut images,
            VoxelDrawer::of(Some(&rules), actual),
        );
        assert!(first.bit_blit, "{actual}: first draw is a cache miss");
        assert!(
            !matches!(first.source, UnitTextureSource::Stable(_)),
            "{actual}"
        );
        assert_eq!(pose_cache.texels(first.entry), expected.palette_indices);
        assert_eq!(images.hit(&image).unwrap().depth_tested, depth_tested);
        let second = draw(
            &mut pose_cache,
            &mut images,
            VoxelDrawer::of(Some(&rules), actual),
        );
        assert!(!second.bit_blit, "{actual}: repeat draw is a cache hit");
        assert_eq!((second.entry, second.source), (first.entry, first.source));
        // The selected model's native cache is shared by actual types: the
        // other drawer hits the image the first miss stored and blits it in
        // that miss's style (`0x00707480`). A hit renders nothing, so only the
        // entry and its source carry over: `bit_blit` stays clear while the
        // style the first drawer rendered survives.
        let third = draw(
            &mut pose_cache,
            &mut images,
            VoxelDrawer::of(Some(&rules), selected),
        );
        assert!(
            !third.bit_blit,
            "{actual}: {selected} hits the image the first miss stored"
        );
        assert_eq!((third.entry, third.source), (first.entry, first.source));
    }
}

#[test]
fn posed_voxel_models_honor_the_explicit_draw_style() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let rules = alternate_voxel_style_rules();
    let plain = crate::render::unit_atlas::UnitModel::load(&assets, "PLAIN", Some(&rules)).unwrap();
    let vpl = assets
        .get_ref("VOXELS.VPL")
        .and_then(|data| crate::assets::vpl_file::VplFile::from_bytes(data).ok());
    let key = UnitSpriteKey {
        type_id: "BUFFERED".into(),
        turret_index: 0,
        facing: 8,
        layer: VxlLayer::Body,
        frame: 1,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let tilt = crate::render::unit_atlas::PoseTilt::Ground(crate::render::vxl_raster::GroundPose {
        angles: [0.08, -0.04],
        tunnel_tilt: None,
        body_facing: 8,
        slope_blend: None,
        turret_offset: [0; 3],
    });
    let pixels = |style| {
        plain
            .render_pose(&key, vpl.as_ref(), tilt, style, None, false)
            .unwrap()
            .0
            .palette_indices
    };
    assert_ne!(pixels(false), pixels(true));
    let poses_atlas = crate::render::unit_atlas::UnitAtlas::from_test_entries(Default::default());
    let source = poses_atlas.images(&assets, Some(&rules));
    let mut cache = VxlPoseFrameCache::default();
    for style in [false, true] {
        let entry = cache.render(source, &key, tilt, style).unwrap();
        assert_eq!(cache.texels(entry), pixels(style));
        assert_eq!(cache.render(source, &key, tilt, style), Some(entry));
    }
}

#[test]
fn a_miners_unloading_type_owns_its_voxel_drawer_flags() {
    let rules = alternate_voxel_style_rules();
    let mut sim = crate::sim::world::Simulation::new();
    let miner = sim
        .spawn_object("MINER", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let deployer = sim
        .spawn_object("PLAIN", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let unloading = sim.intern("BUFFERED");
    for id in [miner, deployer] {
        sim.entity_mut_for_test(id)
            .unwrap()
            .seldom
            .display_type_override
            .set_for_test(Some(unloading));
    }
    let drawer = |sim: &crate::sim::world::Simulation, id| {
        let record = crate::app::presentation::frame::ObjectRecord::of_test_sim(sim, &rules, id);
        let type_ref =
            super::super::helpers::unit_draw_type_ref(&record, sim.interner(), Some(&rules));
        let name = sim.interner().resolve(type_ref);
        (
            name.to_owned(),
            VoxelDrawer::of(Some(&rules), name).use_buffer,
        )
    };
    assert_eq!(drawer(&sim, miner), ("BUFFERED".to_owned(), true));
    assert_eq!(drawer(&sim, deployer), ("PLAIN".to_owned(), false));
    sim.entity_mut_for_test(miner)
        .unwrap()
        .seldom
        .display_type_override
        .set_for_test(None);
    assert_eq!(drawer(&sim, miner), ("MINER".to_owned(), false));
}

/// A Siege Chopper's shadow leaves 0xB43180 set (`0x0070744B`), so the tank
/// image the next miss stores is depth-tested (`0x00706ED0`) and stays so on
/// later hits, after a Siege Chopper part clears the flag (`0x0070724F`).
#[test]
fn a_miss_after_a_use_buffer_shadow_keeps_its_depth_tested_image() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let rules = &battle.rules;
    let key = |facing| UnitSpriteKey {
        type_id: "MTNK".into(),
        turret_index: 0,
        facing,
        layer: VxlLayer::Body,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let entry = UnitSpriteEntry {
        uv_origin: [0.0; 2],
        uv_size: [1.0; 2],
        pixel_size: [1.0; 2],
        offset_x: 0.0,
        offset_y: 0.0,
        native_draw_bounds: None,
        page: 0,
    };
    let atlas = UnitAtlas::from_test_entries([(key(0), entry), (key(8), entry)].into());
    let mut pose_cache = VxlPoseFrameCache::default();
    let depth_tested = atlas.images(&assets, Some(rules));
    let tank = VoxelDrawer::of(Some(rules), "MTNK");
    let chopper = VoxelDrawer::of(Some(rules), "SCHP");
    assert!(chopper.use_buffer && !tank.use_buffer);
    let draw = |poses: &mut VxlPoseFrameCache, images: &mut VoxelImageCache, facing| {
        let image = VoxelImageKey::new(VoxelCache::Body, key(facing));
        cached_part_entry(
            poses,
            images,
            &atlas,
            Some(depth_tested),
            tank,
            Some(image),
            &key(facing),
        )
        .unwrap()
        .source
    };
    let mut images = VoxelImageCache::default();
    images.render_shadow(None, chopper.use_buffer, 0, [40, 40]);
    let leaked = draw(&mut pose_cache, &mut images, 0);
    assert!(matches!(leaked, UnitTextureSource::Styled(_)));
    assert!(
        images
            .render_part(chopper.use_buffer, [40, 40])
            .depth_tested
    );
    assert_eq!(draw(&mut pose_cache, &mut images, 0), leaked);
    assert_eq!(
        draw(&mut pose_cache, &mut images, 8),
        UnitTextureSource::Stable(0)
    );
}

/// A Siege Chopper miss leaves its depth: 706ED0 clears 0xB43180 after the
/// part draws (`0x0070724F`), so a smaller ordinary render's clear spares it
/// (`0x00753EC5`). The next chopper miss clears depth over that rect alone
/// and draws its voxels outside it only where nearer, and stores that image
/// (#3794). After a render spanning the first, it draws clean.
#[test]
fn a_chopper_miss_after_a_smaller_render_draws_over_stale_depth() {
    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let rules = &battle.rules;
    let model = crate::render::unit_atlas::UnitModel::load(&assets, "SCHP", Some(rules))
        .expect("retail SCHP voxel");
    let vpl = assets
        .get_ref("VOXELS.VPL")
        .and_then(|data| crate::assets::vpl_file::VplFile::from_bytes(data).ok());
    let key = |frame, facing| UnitSpriteKey {
        type_id: "SCHP".into(),
        turret_index: 0,
        facing,
        layer: VxlLayer::Composite,
        frame,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let (first, second) = (key(1, 0), key(0, 8));
    let entry = |key: &UnitSpriteKey| {
        let (sprite, bounds) = model
            .render(key, vpl.as_ref(), None, &mut None, false)
            .unwrap();
        UnitSpriteEntry {
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [sprite.width as f32, sprite.height as f32],
            offset_x: sprite.offset_x,
            offset_y: sprite.offset_y,
            native_draw_bounds: bounds,
            page: 0,
        }
    };
    let atlas = UnitAtlas::from_test_entries(
        [
            (first.clone(), entry(&first)),
            (second.clone(), entry(&second)),
        ]
        .into(),
    );
    let mut pose_cache = VxlPoseFrameCache::default();
    let live = atlas.images(&assets, Some(rules));
    let chopper = VoxelDrawer::of(Some(rules), "SCHP");
    let draw =
        |poses: &mut VxlPoseFrameCache, images: &mut VoxelImageCache, key: &UnitSpriteKey| {
            let image = VoxelImageKey::new(VoxelCache::Body, key.clone());
            cached_part_entry(poses, images, &atlas, Some(live), chopper, Some(image), key).unwrap()
        };
    let mut images = VoxelImageCache::default();
    assert_eq!(
        draw(&mut pose_cache, &mut images, &first).source,
        UnitTextureSource::Stable(0)
    );
    images.render_part(false, entry(&first).native_size());
    assert_eq!(
        draw(&mut pose_cache, &mut images, &second).source,
        UnitTextureSource::Stable(0)
    );

    let mut images = VoxelImageCache::default();
    draw(&mut pose_cache, &mut images, &first);
    images.render_part(false, [20, 20]);
    let stale = draw(&mut pose_cache, &mut images, &second);
    assert!(stale.bit_blit);
    assert!(matches!(stale.source, UnitTextureSource::Styled(_)));
    let opaque = |pixels: &[u8]| pixels.iter().filter(|&&pixel| pixel != 0).count();
    let (clean, _) = model
        .render_depth_tested(&second, vpl.as_ref(), None, false)
        .unwrap();
    let (kept, all) = (
        opaque(&pose_cache.texels(stale.entry)),
        opaque(&clean.palette_indices),
    );
    assert!(0 < kept && kept < all, "{kept} of {all} pixels");
    let repeated = draw(&mut pose_cache, &mut images, &second);
    assert!(!repeated.bit_blit);
    assert_eq!(
        (repeated.entry, repeated.source),
        (stale.entry, stale.source)
    );
}
