use super::*;
use crate::render::palette_light::PaletteLight;
use crate::render::unit_shadow::{UnitShadowMask, UnitShadowPose};

fn fixture() -> (GroupKey, FrameParts, [ObjectPieceInstance; 3]) {
    let mut parts = FrameParts::default();
    let mut images = VoxelImageCache::default();
    let shadow = UnitShadowPose {
        anchor: [0.; 2],
        facing: 0,
        slope: 0,
        mask: UnitShadowMask::None,
        mask_offset: [0; 2],
        height: 800,
    };
    let key = GroupKey::new(
        images.generation(),
        Default::default(),
        (0, 0),
        0,
        0,
        Some(&shadow),
    );
    let pieces = std::array::from_fn(|i| {
        let (layer, cache) = [
            (VxlLayer::Body, VoxelCache::Body),
            (VxlLayer::Turret, VoxelCache::Turret),
            (VxlLayer::Shadow, VoxelCache::Shadow),
        ][i];
        let key = UnitSpriteKey {
            type_id: "AIRSHIP".into(),
            turret_index: 0,
            facing: 0,
            layer,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        };
        let [x, y] = [[-8, -8], [-4, -12], [-8, -8]][i];
        let slot = UnitSpriteEntry {
            page: 0,
            pixel_size: [16., 16.],
            uv_origin: [i as f32 * 0.25, 0.],
            uv_size: [0.25, 1.],
            offset_x: x as f32,
            offset_y: y as f32,
            native_draw_bounds: Some([x + 1, y + 2, 14, 12]),
        };
        let _ = parts.resolve(
            &mut images,
            false,
            Some(VoxelImageKey::new(cache, key.clone())),
            &key,
            |_, _| {
                Some(VoxelPartDraw {
                    entry: slot,
                    source: UnitTextureSource::Stable(0),
                    bit_blit: false,
                })
            },
        );
        let mut instance = SpriteInstance {
            position: [slot.offset_x, slot.offset_y],
            size: slot.pixel_size,
            uv_origin: slot.uv_origin,
            uv_size: slot.uv_size,
            tint: [1.; 3],
            alpha: 1.,
            palette_light: PaletteLight::color_scheme([1000; 3], 1000),
            z_gradient: pack_voxel_z_gradient(ZGradient::Vertical, false),
            zshape_origin: [-10., 16.],
            ..Default::default()
        };
        if i == 2 {
            instance.draw_state.fx_flags = crate::render::draw_state::FX_SHADOW;
            instance.z_gradient = VOXEL_Z_GRADIENT;
            instance.zshape_origin = [-6., 12.];
            instance.palette_light = Default::default();
        }
        ObjectPieceInstance {
            target: ObjectTexture::UnitAtlasPage(0),
            render_z: RenderZPolicy::ReadOnly,
            instance,
        }
    });
    (key, parts, pieces)
}

#[test]
fn grouping_requires_current_images_and_a_single_unmodified_atlas() {
    let (key, parts, pieces) = fixture();
    let mut table = VoxelGroups::default();
    assert!(GroupShape::learn(&mut table, &parts, key, &pieces, None).is_some());
    assert!(GroupShape::learn(&mut table, &parts, key, &pieces[..2], None).is_none());
    let newer = GroupKey {
        generation: key.generation + 1,
        ..key
    };
    assert!(GroupShape::learn(&mut table, &parts, newer, &pieces, None).is_none());
    for change in 0..9 {
        let mut batch = pieces.clone();
        match change {
            0 => batch[1].target = ObjectTexture::UnitAtlasPage(1),
            1 => batch[2].target = ObjectTexture::UnitPosePage(0),
            2 => batch[0].instance.draw_state.fx_flags = crate::render::draw_state::FX_SINKING_CLIP,
            3 => batch[2].instance.z_gradient = pack_voxel_z_gradient(ZGradient::Vertical, false),
            4 => batch[1].instance.source_palette = 1,
            5 => batch[1].instance.alpha = 0.5,
            6 => batch[1].instance.draw_state.fx_params[0] = 0.75,
            7 => batch[2].instance.z_adjust += 1.,
            _ => batch[0].instance.z_gradient = pack_voxel_z_gradient(ZGradient::Vertical, true),
        }
        assert!(GroupShape::learn(&mut table, &parts, key, &batch, None).is_none());
    }
}

#[test]
fn the_grounded_mask_and_an_unmasked_shadow_cannot_share_a_template() {
    let (air, mut parts, pieces) = fixture();
    let mut table = VoxelGroups::default();
    let grounded = GroupKey {
        mask: Stencil::LiftedMasked,
        ..air
    };
    assert!(GroupShape::learn(&mut table, &parts, grounded, &pieces, None).is_none());
    let shadow = FrameParts::index(VxlLayer::Shadow, 0);
    parts.slots[shadow].as_mut().unwrap().key.frame =
        crate::render::unit_atlas::GROUNDED_SHADOW_FRAME_FLAG;
    assert!(GroupShape::learn(&mut table, &parts, grounded, &pieces, None).is_some());
    assert!(GroupShape::learn(&mut table, &parts, air, &pieces, None).is_none());
}

#[test]
fn motion_tracks_a_visible_shadow_but_not_the_gap_below_the_hull() {
    let (key, parts, pieces) = fixture();
    let mut table = VoxelGroups::default();
    let shape = GroupShape::learn(&mut table, &parts, key, &pieces, None).unwrap();
    let seen = |y| {
        shape
            .piece(
                [0., 0.],
                [0., 60.],
                DrawState::default(),
                [1.; 3],
                pieces[0].instance.palette_light,
                UnitDepth {
                    terrain_bits: 0,
                    z_adjust: 0,
                    split: false,
                },
                |p, s| in_view(p[0], p[1], s[0], s[1], 0., y, 1., 1., 0.),
            )
            .1
    };
    assert!(seen(-11.));
    assert!(!seen(35.));
    assert!(seen(57.));
}

fn tank(table: &mut VoxelGroups, turret_first: bool) -> (GroupShape, Vec<ObjectPieceInstance>) {
    let (key, mut parts, pieces) = fixture();
    let gun = parts.slots[FrameParts::index(VxlLayer::Turret, 0)]
        .as_ref()
        .unwrap();
    let mut part = gun.draw.unwrap();
    part.entry.uv_origin = [0.75, 0.];
    let barrel = ResolvedPart {
        key: UnitSpriteKey {
            layer: VxlLayer::Barrel,
            ..gun.key.clone()
        },
        image: VoxelImageKey::new(VoxelCache::Barrel, gun.key.clone()),
        use_buffer: false,
        generation: key.generation,
        draw: Some(part),
    };
    parts.slots[FrameParts::index(VxlLayer::Barrel, 0)] = Some(barrel);
    let mut barrel = pieces[1].clone();
    barrel.instance.uv_origin = part.entry.uv_origin;
    let mut pieces = pieces.to_vec();
    pieces.insert(if turret_first { 2 } else { 1 }, barrel);
    let stencil = parts.slots[FrameParts::index(VxlLayer::Shadow, 0)]
        .as_ref()
        .unwrap()
        .draw
        .unwrap()
        .entry;
    let key = GroupKey {
        mask: Stencil::Ground,
        turret_first,
        ..key
    };
    assert!(GroupShape::learn(table, &parts, key, &pieces, None).is_none());
    let swapped = GroupKey {
        turret_first: !turret_first,
        ..key
    };
    assert!(GroupShape::learn(table, &parts, swapped, &pieces, Some(stencil)).is_none());
    (
        GroupShape::learn(table, &parts, key, &pieces, Some(stencil)).unwrap(),
        pieces,
    )
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn grouped_hulls_guns_and_shadows_match_the_individual_sprites() {
    use crate::render::batch::{BatchRenderer, InstanceBufferPool, SpritePassState};
    use crate::render::foot_depth::{DepthCell, gpu::DepthPages};
    use crate::render::palette_textures::PaletteSet;
    use crate::render::terrain_draw_gpu_tests::{Gpu, camera, clear};

    let (key, parts, pieces) = fixture();
    let mut table = VoxelGroups::default();
    let shape = GroupShape::learn(&mut table, &parts, key, &pieces, None).unwrap();
    let (front, front_pieces) = tank(&mut table, true);
    let (behind, behind_pieces) = tank(&mut table, false);
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let size = [64, 64];
    let color = gpu.target(size, format);
    let cv = color.create_view(&Default::default());
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    let mut terrain = crate::render::terrain_draw::TerrainDrawRenderer::new(
        &gpu.device,
        &gpu.queue,
        format,
        &batch,
    );
    let indices: Vec<_> = (0..64 * 16)
        .map(|i| {
            let (x, y) = (i % 64, i / 64);
            if (21..28).contains(&x) && (2..14).contains(&y) {
                0 // A hole in the turret exposes the hull.
            } else {
                [33, 34, 35, 36][x / 16]
            }
        })
        .collect();
    let texture =
        batch.create_unit_atlas_texture_on_device(&gpu.device, &gpu.queue, 64, 16, &indices);
    let palette = crate::assets::pal_file::Palette::from_rgb(|i| match i {
        33 => [0, 252, 0],
        34 => [252, 0, 0],
        _ => [0, 0, 252],
    });
    let ramps = crate::rules::house_colors::HouseColorRamps::from_schemes(&[]);
    let palettes =
        PaletteSet::new_on_device(&gpu.device, &gpu.queue, &palette, &palette, &ramps, &[]);
    let mut pages = DepthPages::default();
    let mut address = 0;
    for _ in 0..128 {
        address = pages.gradient([35, 43], 0, |coord| DepthCell {
            coord,
            level: if matches!(coord, [36, 44] | [40, 44]) {
                4
            } else {
                0
            },
            ..Default::default()
        });
    }
    assert_ne!(address, 0);
    assert!(pages.set_light(address, || 1250));
    let dim = pages.gradient([39, 43], 0, |_| unreachable!());
    assert!(pages.set_light(dim, || -250));
    let mut pool = InstanceBufferPool::new();
    let tables = crate::render::voxel_groups::VoxelTables {
        depth: pages,
        groups: table,
        ..Default::default()
    };
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    pool.record_uploads(&gpu.device, &mut encoder)
        .upload_voxel_tables(&batch, &tables);
    let _ = gpu.queue.submit([encoder.finish()]);
    #[derive(Clone, Copy)]
    enum Path {
        Separate,
        Group,
        Covered,
    }
    for zoom in [0.25, 0.5, 0.71, 1.0, 1.5] {
        let mut view = camera(size);
        view.zoom = zoom;
        if zoom == 0.71 {
            view.subpixel_offset = [11., -3.];
        }
        batch.write_camera(&gpu.queue, view);
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        let (coverage, snapshot) = terrain.voxel_coverage(&dv).unwrap();
        let mut ordinary = Vec::new();
        let mut grouped = Vec::new();
        for (shape, pieces, [x, y]) in [
            (&shape, &pieces[..], [20., 17.]),
            (&front, &front_pieces[..], [28., 23.]),
            (&behind, &behind_pieces[..], [35., 25.]),
            (&shape, &pieces[..], [-5., 13.]),
            (&shape, &pieces[..], [-17., 37.]),
            (&shape, &pieces[..], [450., 450.]),
        ] {
            // Both signed cell offsets must reconstruct brightness 1000.
            let (cell, extra) = if x < 0. { (dim, 1250) } else { (address, -250) };
            let snap = zoom == 1.;
            let align = |v: f32| if snap { (v + 0.5).floor() } else { v };
            let center = [align(x + 0.25), align(y + 1.75)];
            let shadow = [x + 2., y + 16.5];
            for (i, piece) in pieces.iter().enumerate() {
                let mut sprite = piece.instance;
                let is_body = i + 1 < pieces.len();
                let anchor = if is_body { center } else { shadow };
                sprite.position[0] += anchor[0];
                sprite.position[1] += anchor[1];
                sprite.zshape_origin[0] += if is_body {
                    (center[1] + 0.5).floor()
                } else {
                    (shadow[1] + 0.5).floor()
                };
                // A four-level rise one cell southeast adds 20, flat terrain subtracts one.
                sprite.z_adjust = 19.;
                ordinary.push(sprite);
            }
            grouped.push(
                shape
                    .piece(
                        center,
                        shadow,
                        DrawState::default(),
                        [1.; 3],
                        PaletteLight::color_scheme([1000; 3], extra),
                        UnitDepth {
                            terrain_bits: cell | crate::render::foot_depth::gpu::CELL_LIGHT,
                            z_adjust: 0,
                            split: false,
                        },
                        |_, _| true,
                    )
                    .0
                    .instance,
            );
        }
        let mut draw = |instances: &[SpriteInstance], path: Path, old| {
            pool.upload_on_device(&gpu.device, &gpu.queue, "sprites", instances);
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            clear(
                &mut encoder,
                &cv,
                &dv,
                old,
                wgpu::LoadOp::Clear(wgpu::Color::WHITE),
            );
            let (buffer, count) = pool.get("sprites").unwrap();
            if matches!(path, Path::Covered) {
                batch.mark_voxel_bodies(
                    &mut encoder,
                    coverage,
                    &dv,
                    [0, 0, size[0], size[1]],
                    &palettes.bind_group,
                    buffer,
                    [(&texture, 0..1), (&texture, 1..count)],
                );
            }
            {
                let mut pass =
                    crate::render::main_pass::begin_main_load_pass(&mut encoder, &cv, &dv);
                if matches!(path, Path::Covered) {
                    for range in [0..1, 1..count] {
                        batch.draw_visible_voxels(
                            &mut pass,
                            &texture,
                            &palettes.bind_group,
                            buffer,
                            range,
                            snapshot,
                        );
                    }
                } else if matches!(path, Path::Group) {
                    batch.draw_voxel_groups(
                        &mut pass,
                        &mut SpritePassState::default(),
                        &texture,
                        &palettes.bind_group,
                        buffer,
                        0,
                        count,
                    );
                } else {
                    batch.draw_voxel_sprites_range(
                        &mut pass,
                        &texture,
                        &palettes.bind_group,
                        buffer,
                        0,
                        count,
                        RenderZPolicy::ReadOnly,
                    );
                }
            }
            let read = gpu.read(&mut encoder, &color);
            gpu.finish(encoder, &[read], size).remove(0)
        };
        for old in [u16::MAX, 32764, 0] {
            let before = draw(&ordinary, Path::Separate, old);
            let after = draw(&grouped, Path::Group, old);
            let covered = draw(&grouped, Path::Covered, old);
            assert_eq!(before.iter().any(|b| *b != 255), old != 0);
            assert!(before == after, "grouped, zoom {zoom}, Z {old}");
            assert!(before == covered, "coverage, zoom {zoom}, Z {old}");
        }
    }
}
