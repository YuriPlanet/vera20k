//! Actual world blitters consume the same A source as native surface admission.
//! Expected colors/Z come from original executed leaves, not Rust palette math.
use super::{
    batch::{BatchRenderer, DepthAxis, SpriteInstance},
    native_z,
    palette_light::PaletteLight,
    shroud_buffer::ShroudBuffer,
    tactical_draw_plan::RenderZPolicy,
    terrain_draw::{DestinationEditCommand, TerrainDrawRenderer, TerrainPiece},
    terrain_draw_gpu_tests::{Gpu, camera, clear, encoded},
};
use serde_json::Value;
use wgpu::util::DeviceExt;

fn fixture() -> &'static Value {
    crate::test_fixture::json("tools/procedural_drawing_oracle/blitter_a.json")
}
fn buffer(gpu: &Gpu, instances: &[SpriteInstance]) -> wgpu::Buffer {
    gpu.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Native A composition inputs"),
            contents: bytemuck::cast_slice(instances),
            usage: wgpu::BufferUsages::VERTEX,
        })
}
fn light(row: &Value) -> PaletteLight {
    let brightness = row["brightness"].as_i64().unwrap() as i32;
    match row["profile"].as_str().unwrap() {
        "plain1" => PaletteLight::plain(1, brightness),
        "plain53" => PaletteLight::plain(53, brightness),
        "light27" => PaletteLight::new([1000; 3], 27, brightness, false),
        "scheme53" => PaletteLight::color_scheme([1000; 3], brightness),
        name => panic!("unrecognized native profile {name}"),
    }
}
fn load_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    color: &'a wgpu::TextureView,
    depth: &'a wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Raw surface then native A blit"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

#[test]
#[ignore = "requires GPU; one camera draws the world and the frame UI at the window's pixels"]
fn match_camera_draws_world_and_frame_ui_at_the_window_pixels() {
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    // A 6x4 frame at the Options zoom's 200% is a 12x8 composition; at
    // wheel zoom 1 the world camera draws each world pixel as a 2x2 block.
    let size = [12, 8];
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    batch.update_match_camera(
        &gpu.queue,
        size.map(|v| v as f32),
        [0.0; 2],
        2.0,
        2.0,
        DepthAxis::NONE,
    );
    assert_eq!(batch.camera_uniform().zoom, 2.0);
    assert_eq!(batch.ui_camera_uniform().zoom, 2.0);
    assert_eq!(batch.ui_camera_uniform().screen_size, [12.0, 8.0]);
    let red =
        batch.create_texture_on_device(&gpu.device, &gpu.queue, &[255, 0, 0, 255], 1, 1, None);
    let green =
        batch.create_texture_on_device(&gpu.device, &gpu.queue, &[0, 255, 0, 255], 1, 1, None);
    let world = buffer(
        &gpu,
        &[SpriteInstance {
            size: [6.0, 4.0],
            uv_size: [1.0; 2],
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        }],
    );
    // A frame-pixel column right of the battlefield.
    let ui = buffer(
        &gpu,
        &[SpriteInstance {
            position: [4.0, 0.0],
            size: [2.0, 4.0],
            uv_size: [1.0; 2],
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        }],
    );
    // The frame's 4x3 battlefield below a one-pixel band, in the
    // composition's pixels.
    let clip = crate::render::upscale_pass::scale_frame_rect(2.0, (12, 8), (0, 1, 4, 3));
    assert_eq!(clip, [0, 2, 8, 6]);
    let color = gpu.target(size, format);
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let cv = color.create_view(&Default::default());
    let dv = depth.create_view(&Default::default());
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &cv,
        &dv,
        65535,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    {
        let mut pass = load_pass(&mut encoder, &cv, &dv);
        pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
        batch.draw_passthrough_range(&mut pass, &red, &world, 0, 1);
        pass.set_scissor_rect(0, 0, size[0], size[1]);
        batch.draw_with_buffer_ui_passthrough(&mut pass, &green, &ui, 1);
    }
    let reads = [gpu.read(&mut encoder, &color)];
    let output = gpu.finish(encoder, &reads, size);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let expected = if x >= 8 {
                [0, 255, 0, 255]
            } else if y >= 2 {
                [0, 0, 255, 255]
            } else {
                [0, 0, 0, 255]
            };
            let offset = ((y * size[0] + x) * 4) as usize;
            assert_eq!(
                &output[0][offset..offset + 4],
                &expected,
                "composition pixel {x},{y}"
            );
        }
    }
}

#[test]
#[ignore = "requires GPU; native A body/shadow colors, raw stores, source holes and depth rejects"]
fn production_a_blitters_preserve_raw_surface_pixels_through_holes_and_depth_rejects() {
    let native = fixture();
    let cases = native["cases"].as_array().unwrap();
    let gpu = Gpu::new();
    let size = [3, cases.len() as u32];
    let rgb: [u8; 3] = std::array::from_fn(|i| native["rgb"][i].as_u64().unwrap() as u8);
    let candidate = native["candidate"].as_i64().unwrap() as i32;
    let raw = native["raw"].as_u64().unwrap() as u16;
    let a = cases
        .iter()
        .flat_map(|row| [row["a"].as_u64().unwrap() as u8; 3])
        .collect::<Vec<_>>();
    let indices = cases
        .iter()
        .flat_map(|row| {
            let index = row["index"].as_u64().unwrap() as u8;
            [index, 0, index]
        })
        .collect::<Vec<_>>();
    let rgba = indices
        .iter()
        .flat_map(|&index| [rgb[0], rgb[1], rgb[2], if index == 0 { 0 } else { 255 }])
        .collect::<Vec<_>>();
    let bodies = cases
        .iter()
        .enumerate()
        .map(|(y, row)| SpriteInstance {
            position: [0.0, y as f32],
            size: [3.0, 1.0],
            uv_origin: [0.0, y as f32 / size[1] as f32],
            uv_size: [1.0, 1.0 / size[1] as f32],
            tint: [1.0; 3],
            alpha: 1.0,
            z_adjust: (candidate - (32768 - y as i32)) as f32,
            z_gradient: native_z::Z_GRADIENT_ZSHAPE_FLAG,
            palette_light: light(row),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let seeds = (0..size[1])
        .map(|y| SpriteInstance {
            position: [2.0, y as f32],
            size: [1.0; 2],
            uv_size: [1.0; 2],
            tint: [1.0; 3],
            alpha: 1.0,
            z_adjust: -(32768 - y as i32) as f32,
            z_gradient: native_z::Z_GRADIENT_ZSHAPE_FLAG,
            palette_light: PaletteLight::plain(1, 1000),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let bodies_buffer = buffer(&gpu, &bodies);
    let seeds_buffer = buffer(&gpu, &seeds);
    for format in [
        wgpu::TextureFormat::Bgra8UnormSrgb,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    ] {
        let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
        let mut terrain = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, format, &batch);
        batch.write_camera(&gpu.queue, camera(size));
        let source = ShroudBuffer::fixture(&gpu.device, &gpu.queue, size, [0.0; 2], &a);
        batch.bind_shroud(&gpu.device, Some(&source));
        // Reusing an unchanged source must retain the derived binding.
        let bound = batch.camera_bind_group().clone();
        batch.bind_shroud(&gpu.device, Some(&source));
        assert_eq!(&bound, batch.camera_bind_group());
        let white =
            batch.create_texture_on_device(&gpu.device, &gpu.queue, &[255; 4], 1, 1, Some(&[1]));
        let atlas = batch.create_texture_on_device(
            &gpu.device,
            &gpu.queue,
            &rgba,
            size[0],
            size[1],
            Some(&indices),
        );
        let shape = gpu.device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("Native zero signed BUILDNGZ source"),
                size: super::terrain_draw_gpu_tests::extent(size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &vec![128; (size[0] * size[1]) as usize],
        );
        let zshape = batch.create_zshape_bind_group_on_device(
            &gpu.device,
            &shape.create_view(&Default::default()),
        );
        let raw_rgb = encoded(raw, wgpu::TextureFormat::Rgba8UnormSrgb);
        let raw_buffer = buffer(
            &gpu,
            &[SpriteInstance {
                size: size.map(|v| v as f32),
                uv_size: [1.0; 2],
                tint: std::array::from_fn(|i| f32::from(raw_rgb[i]) / 255.0),
                alpha: 1.0,
                ..Default::default()
            }],
        );
        let color = gpu.target(size, format);
        let cv = color.create_view(&Default::default());
        let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
        let dv = depth.create_view(&Default::default());
        terrain.prepare(&gpu.device, &color, &dv, batch.camera_uniform());
        for route in ["building", "terrain", "shadow"] {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            clear(
                &mut encoder,
                &cv,
                &dv,
                65535,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            );
            {
                let mut pass = load_pass(&mut encoder, &cv, &dv);
                batch.draw_zsprite_range(
                    &mut pass,
                    &white,
                    &zshape,
                    &seeds_buffer,
                    0,
                    size[1],
                    true,
                );
                // Actual production raw surface path: A is intentionally not a
                // brightness multiplier. The partial-A rows model rally pass0.
                batch.draw_with_buffer_passthrough(&mut pass, &white, &raw_buffer, 1);
                if route == "building" {
                    batch.draw_zsprite_range(
                        &mut pass,
                        &atlas,
                        &zshape,
                        &bodies_buffer,
                        0,
                        size[1],
                        true,
                    );
                }
            }
            if route != "building" {
                terrain.draw_span(
                    &mut encoder,
                    &cv,
                    &dv,
                    &batch,
                    |_| Some(&atlas),
                    &bodies_buffer,
                    &bodies,
                    (0..size[1]).map(|index| DestinationEditCommand {
                        index,
                        piece: if route == "shadow" {
                            TerrainPiece::Shadow
                        } else {
                            TerrainPiece::Body
                        },
                        render_z: RenderZPolicy::ReadWrite,
                        atlas_slot: 0,
                    }),
                    [0, 0, size[0], size[1]],
                );
            }
            let reads = [
                gpu.read(&mut encoder, &color),
                gpu.read(&mut encoder, &depth),
            ];
            let output = gpu.finish(encoder, &reads, size);
            for (y, row) in cases.iter().enumerate() {
                let expected = &row[if route == "shadow" { "shadow" } else { "body" }];
                for x in 0..3 {
                    let offset = (y * 3 + x) * 4;
                    assert_eq!(
                        &output[0][offset..offset + 4],
                        &encoded(expected["colors"][x].as_u64().unwrap() as u16, format),
                        "{route} {format:?} case{y} pixel{x} {row}"
                    );
                    let z = f32::from_le_bytes(output[1][offset..offset + 4].try_into().unwrap());
                    assert_eq!(
                        native_z::stored_z(z),
                        expected["depths"][x].as_u64().unwrap() as u16,
                        "{route} case{y} pixel{x} depth"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "requires GPU; shared A origin, fractional camera, zoom, cache replacement and sandbox"]
fn production_world_a_sampling_matches_cpu_source_at_fractional_scroll_and_zoom() {
    let gpu = Gpu::new();
    let native = fixture();
    let native_rows = native["cases"].as_array().unwrap();
    let mut expected_colors = [0u16; 256];
    let mut alphas = Vec::new();
    for row in native_rows.iter().filter(|row| {
        row["profile"] == "scheme53" && row["index"] == 1 && row["brightness"] == 1000
    }) {
        let a = row["a"].as_u64().unwrap() as usize;
        expected_colors[a] = row["body"]["colors"][0].as_u64().unwrap() as u16;
        alphas.push(a as u8);
    }
    let size = [19, 11];
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let texture = batch.create_texture_on_device(
        &gpu.device,
        &gpu.queue,
        &[200, 100, 50, 255],
        1,
        1,
        Some(&[1]),
    );
    let zero = gpu.device.create_texture_with_data(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Native zero Z source"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &[0],
    );
    // Tile pages are encoded, like the production tile atlas's.
    let tile_page =
        batch.create_encoded_texture_on_device(&gpu.device, &gpu.queue, &[200, 100, 50, 255], 1, 1);
    let tmp = batch.create_zdepth_bind_group_on_device(
        &gpu.device,
        &tile_page.view,
        &zero.create_view(&Default::default()),
    );
    let voxel = batch.create_unit_atlas_texture_on_device(&gpu.device, &gpu.queue, 1, 1, &[1]);
    let palette = super::palette_textures::PaletteSet::new_on_device(
        &gpu.device,
        &gpu.queue,
        &crate::assets::pal_file::Palette::from_rgb(|_| [200, 100, 50]),
        &crate::assets::pal_file::Palette::from_rgb(|_| [200, 100, 50]),
        &crate::rules::house_colors::HouseColorRamps::from_schemes(&[]),
        &[],
    );
    let color = gpu.target(size, format);
    let cv = color.create_view(&Default::default());
    let depth = gpu.target(size, wgpu::TextureFormat::Depth32Float);
    let dv = depth.create_view(&Default::default());
    for zoom in [0.5, 0.75, 1.0, 1.25, 1.5, 2.0] {
        for scroll in [[13.25_f32, -7.25_f32], [13.75, -7.75]] {
            batch.update_camera_on_queue(
                &gpu.queue,
                size[0] as f32,
                size[1] as f32,
                scroll[0],
                scroll[1],
                zoom,
                DepthAxis::NONE,
            );
            let cam = batch.camera_uniform();
            let virtual_size = size.map(|v| (v as f32 / zoom).ceil() as u32);
            let a = (0..virtual_size[0] * virtual_size[1])
                .map(|i| {
                    alphas[((i % virtual_size[0] + 3 * (i / virtual_size[0])) as usize)
                        % alphas.len()]
                })
                .collect::<Vec<_>>();
            let mut source =
                ShroudBuffer::fixture(&gpu.device, &gpu.queue, virtual_size, scroll, &a);
            assert_eq!(
                source.read_world(
                    &gpu.device,
                    &gpu.queue,
                    scroll[0],
                    scroll[1],
                    scroll[0],
                    scroll[1]
                ),
                Some(a[0]),
                "the production source defaults to native A"
            );
            // One fractional view exercises the opt-in style; the remaining
            // views retain the production default and native color goldens.
            let translucent = zoom == 0.75 && scroll == [13.25, -7.25];
            source.set_translucent_fog(&gpu.queue, translucent);
            if translucent {
                assert_ne!(
                    source.read_world(
                        &gpu.device,
                        &gpu.queue,
                        scroll[0],
                        scroll[1],
                        scroll[0],
                        scroll[1]
                    ),
                    Some(a[0])
                );
            }
            // The plane's lattice starts at the floored scroll; off it reads
            // the neutral 127. The lift is the one readbacks apply.
            let cpu_a = |world: [f32; 2]| {
                let [x, y] = [0, 1].map(|axis| (world[axis] - scroll[axis].floor()).floor() as i64);
                if x < 0
                    || y < 0
                    || x >= i64::from(virtual_size[0])
                    || y >= i64::from(virtual_size[1])
                {
                    return 127;
                }
                crate::render::shroud_buffer::fog_lifted_a(
                    a[(y * i64::from(virtual_size[0]) + x) as usize],
                    if translucent { 500 } else { 1000 },
                )
            };
            // Every iteration replaces the source view, even at identical size.
            batch.bind_shroud(&gpu.device, Some(&source));
            // Cover the entire target even when the zoomed camera shifts
            // the first world pixel past a sample centre. Keep one texel
            // per world pixel for the filtered health strip.
            let [w, h] = virtual_size.map(|v| v + 4);
            let pixels = (w * h) as usize;
            let strip = batch.create_texture_on_device(
                &gpu.device,
                &gpu.queue,
                &[200, 100, 50, 255].repeat(pixels),
                w,
                h,
                Some(&vec![1; pixels]),
            );
            let instance = SpriteInstance {
                position: cam.camera_pos.map(|v| v - 2.0),
                size: [w as f32, h as f32],
                uv_size: [1.0; 2],
                tint: [1.0; 3],
                alpha: 1.0,
                palette_light: PaletteLight::color_scheme([1000; 3], 1000),
                ..Default::default()
            };
            let data = buffer(&gpu, &[instance]);
            // Repeat a two-texel pip across the row. Every interior pixel
            // must match the opaque reference, even across tile seams.
            let row = buffer(
                &gpu,
                &[SpriteInstance {
                    uv_size: [2.0 / w as f32, 1.0],
                    ..instance
                }],
            );
            let cpu_a_texel = |ix: i64, iy: i64| -> f32 {
                if ix < 0
                    || iy < 0
                    || ix >= i64::from(virtual_size[0])
                    || iy >= i64::from(virtual_size[1])
                {
                    return 127.0;
                }
                f32::from(a[(iy * i64::from(virtual_size[0]) + ix) as usize])
            };
            let cpu_a_smooth = |world: [f32; 2]| -> f32 {
                let sx = world[0] - scroll[0].floor();
                let sy = world[1] - scroll[1].floor();
                let cx = sx.floor() as i64;
                let cy = sy.floor() as i64;
                let max_x = i64::from(virtual_size[0]) - 1;
                let max_y = i64::from(virtual_size[1]) - 1;
                if cx < 0 || cy < 0 || cx > max_x || cy > max_y {
                    return 127.0;
                }
                let wx = sx - 0.5;
                let wy = sy - 0.5;
                let px = wx.floor() as i64;
                let py = wy.floor() as i64;
                let fx = wx - px as f32;
                let fy = wy - py as f32;
                let c0x = px.clamp(0, max_x);
                let c0y = py.clamp(0, max_y);
                let c1x = (px + 1).clamp(0, max_x);
                let c1y = (py + 1).clamp(0, max_y);
                let a00 = cpu_a_texel(c0x, c0y);
                let a10 = cpu_a_texel(c1x, c0y);
                let a01 = cpu_a_texel(c0x, c1y);
                let a11 = cpu_a_texel(c1x, c1y);
                let top = a00 + (a10 - a00) * fx;
                let bot = a01 + (a11 - a01) * fx;
                let raw = top + (bot - top) * fy;
                if translucent {
                    (127.0 + (raw - 127.0) * 0.5).clamp(0.0, 255.0)
                } else {
                    raw
                }
            };
            for disabled in [false, true] {
                let shroud = (!disabled).then_some(&source);
                batch.bind_shroud(&gpu.device, shroud);
                let cameras = batch.create_frame_world_cameras(&gpu.device, zoom, shroud);
                for route in ["batch", "health", "tmp", "voxel"] {
                    let mut encoder = gpu.device.create_command_encoder(&Default::default());
                    clear(
                        &mut encoder,
                        &cv,
                        &dv,
                        65535,
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    );
                    {
                        let mut pass = load_pass(&mut encoder, &cv, &dv);
                        match route {
                            "batch" => {
                                batch.draw_passthrough_range(&mut pass, &texture, &data, 0, 1)
                            }
                            "health" => batch.draw_frame_passthrough_range(
                                &mut pass,
                                &strip,
                                &row,
                                &cameras[0],
                                0..1,
                            ),
                            "tmp" => batch.draw_with_buffer_zdepth(&mut pass, &tmp, &data, 1),
                            "voxel" => batch.draw_voxel_sprites_range(
                                &mut pass,
                                &voxel,
                                &palette.bind_group,
                                &data,
                                0,
                                1,
                                crate::render::tactical_draw_plan::RenderZPolicy::ReadOnly,
                            ),
                            _ => unreachable!(),
                        }
                    }
                    let reads = [gpu.read(&mut encoder, &color)];
                    let output = gpu.finish(encoder, &reads, size);
                    for y in 0..size[1] {
                        for x in 0..size[0] {
                            // Invert the production world-block transform:
                            // tactical_a.wgsl shifts non-1x blocks by 1/64 of
                            // a target pixel plus `subpixel_offset` at zoom > 1.
                            let block_shift = if zoom == 1.0 { 0.0 } else { 1.0 / 64.0 };
                            let world = std::array::from_fn(|axis| {
                                let sample = [x, y][axis] as f32 + 0.5;
                                (sample - cam.subpixel_offset[axis] - block_shift) / zoom
                                    + cam.camera_pos[axis]
                            });
                            let offset = ((y * size[0] + x) * 4) as usize;
                            if zoom < 1.0 - 1e-4 && route != "health" {
                                // Below 100% zoom, world blitters use bilinear
                                // tactical A and continuous float lighting.
                                let a_f = if disabled { 127.0 } else { cpu_a_smooth(world) };
                                let a_eff = if a_f < 127.0 {
                                    (a_f - 2.0).max(0.0) * (127.0 / 125.0)
                                } else {
                                    a_f
                                };
                                let row_f = (a_eff * 127.0 * 52.0 / 32258.0).min(52.0);
                                let scale = 2.0 * row_f / 52.0;
                                let expect_rgb = [200.0_f32, 100.0, 50.0].map(|c| {
                                    ((c / 255.0 * scale).clamp(0.0, 1.0) * 255.0).round() as u8
                                });
                                let got = &output[0][offset..offset + 4];
                                let got_rgb = [got[2], got[1], got[0]];
                                assert!(
                                    got_rgb[0].abs_diff(expect_rgb[0]) <= 1
                                        && got_rgb[1].abs_diff(expect_rgb[1]) <= 1
                                        && got_rgb[2].abs_diff(expect_rgb[2]) <= 1
                                        && got[3] == 255,
                                    "{route} zoom{zoom} scroll{scroll:?} disabled{disabled} pixel{x},{y} A={a_f:.2}: got {got_rgb:?} expected {expect_rgb:?}"
                                );
                            } else {
                                let a = if disabled { 127 } else { cpu_a(world) };
                                // The elective style has no native color golden.
                                // Compare its real GPU output with the CPU palette
                                // owner using the same sampled A; opaque views
                                // continue to assert executed native colors.
                                let expected = if translucent {
                                    PaletteLight::color_scheme([1000; 3], 1000).rgb565(
                                        [200, 100, 50],
                                        1,
                                        a,
                                    )
                                } else {
                                    expected_colors[a as usize]
                                };
                                assert_eq!(
                                    &output[0][offset..offset + 4],
                                    &encoded(expected, format),
                                    "{route} zoom{zoom} scroll{scroll:?} disabled{disabled} pixel{x},{y} A{a}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "requires GPU; zoomed-out shroud edge smoothness and full-shroud black floor"]
fn zoomed_out_shroud_edge_is_smooth_band_free_and_keeps_full_shroud_black() {
    let gpu = Gpu::new();
    let format = wgpu::TextureFormat::Bgra8UnormSrgb;
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, format);
    let tile_page = batch.create_encoded_texture_on_device(
        &gpu.device,
        &gpu.queue,
        &[200, 180, 140, 255],
        1,
        1,
    );
    let zero = gpu.device.create_texture_with_data(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Shroud smoothness zero Z"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &[0],
    );
    let tmp = batch.create_zdepth_bind_group_on_device(
        &gpu.device,
        &tile_page.view,
        &zero.create_view(&Default::default()),
    );

    // 140-world-pixel shroud transition: A=2 (full shroud) on left, ramp 2..127
    // in middle, A=127 (fully revealed) on right.
    const W: u32 = 140;
    const H: u32 = 4;
    let mut a_bytes = vec![127u8; (W * H) as usize];
    for y in 0..H {
        for x in 0..W {
            let v = if x < 8 {
                2
            } else if x < 133 {
                (2 + (x - 8)) as u8
            } else {
                127
            };
            a_bytes[(y * W + x) as usize] = v;
        }
    }
    let source = ShroudBuffer::fixture(&gpu.device, &gpu.queue, [W, H], [0.0, 0.0], &a_bytes);
    batch.bind_shroud(&gpu.device, Some(&source));

    let instance = SpriteInstance {
        position: [0.0, 0.0],
        size: [W as f32, H as f32],
        uv_size: [1.0; 2],
        tint: [1.0; 3],
        alpha: 1.0,
        palette_light: PaletteLight::new([1000; 3], 27, 1000, false),
        ..Default::default()
    };
    let data = buffer(&gpu, &[instance]);

    let render_at = |batch: &mut BatchRenderer, out_size: [u32; 2], zoom: f32| -> Vec<[u8; 4]> {
        batch.update_camera_on_queue(
            &gpu.queue,
            out_size[0] as f32,
            out_size[1] as f32,
            0.0,
            0.0,
            zoom,
            DepthAxis::NONE,
        );
        let color = gpu.target(out_size, format);
        let cv = color.create_view(&Default::default());
        let depth = gpu.target(out_size, wgpu::TextureFormat::Depth32Float);
        let dv = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            65535,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        {
            let mut pass = load_pass(&mut encoder, &cv, &dv);
            batch.draw_with_buffer_zdepth(&mut pass, &tmp, &data, 1);
        }
        let reads = [gpu.read(&mut encoder, &color)];
        let raw = gpu.finish(encoder, &reads, out_size);
        raw[0]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bgra| [bgra[2], bgra[1], bgra[0], bgra[3]])
            .collect()
    };

    let row_100 = render_at(&mut batch, [W, H], 1.0);
    let row_50 = render_at(&mut batch, [W / 2, H / 2], 0.5);

    // Full shroud (A=2) must remain pitch black at both 100% and 50% zoom.
    assert_eq!(row_100[0], [0, 0, 0, 255]);
    assert_eq!(row_50[0], [0, 0, 0, 255]);
    assert_eq!(row_50[1], [0, 0, 0, 255]);

    // Fully revealed (A=127) at 50% zoom matches the source colour [200, 180, 140].
    let lit_50 = row_50[(W / 2 - 1) as usize];
    assert!(
        lit_50[0].abs_diff(200) <= 1
            && lit_50[1].abs_diff(180) <= 1
            && lit_50[2].abs_diff(140) <= 1,
        "50% revealed terrain expected ~[200,180,140], got {lit_50:?}"
    );

    // Count distinct red steps along the 27-row shroud ramp:
    // 100% zoom is quantized to <= 14 integer rows (0..13), whereas 50% zoom
    // produces a smooth band-free ramp (> 50 distinct red values across 62 px).
    let distinct_100: std::collections::HashSet<u8> =
        row_100[0..W as usize].iter().map(|p| p[0]).collect();
    let distinct_50: std::collections::HashSet<u8> =
        row_50[0..(W / 2) as usize].iter().map(|p| p[0]).collect();
    assert!(
        distinct_100.len() <= 16,
        "100% 27-row shroud should stay quantized, got {} red levels",
        distinct_100.len()
    );
    assert!(
        distinct_50.len() >= 50,
        "50% smooth shroud should be band-free, got only {} red levels",
        distinct_50.len()
    );

    // Full-shroud (A=2) viewport border check: no bright 127 leak along ANY
    // edge at zoom 0.99 (top/left border) or zoom 0.5 with fractional scroll
    // (cam.fract() >= 0.5, right/bottom border).
    for (zoom, scroll, out_size) in [
        (0.99_f32, [0.0_f32, 0.0_f32], [32u32, 16]),
        (0.5_f32, [13.75_f32, -7.75_f32], [32u32, 16]),
    ] {
        batch.update_camera_on_queue(
            &gpu.queue,
            out_size[0] as f32,
            out_size[1] as f32,
            scroll[0],
            scroll[1],
            zoom,
            DepthAxis::NONE,
        );
        let cam = batch.camera_uniform();
        let v_size = out_size.map(|v| (v as f32 / zoom).ceil() as u32);
        let full_shroud = ShroudBuffer::fixture(
            &gpu.device,
            &gpu.queue,
            v_size,
            scroll,
            &vec![2u8; (v_size[0] * v_size[1]) as usize],
        );
        batch.bind_shroud(&gpu.device, Some(&full_shroud));
        let quad = SpriteInstance {
            position: [cam.camera_pos[0] - 2.0, cam.camera_pos[1] - 2.0],
            size: v_size.map(|v| v as f32 + 4.0),
            uv_size: [1.0; 2],
            tint: [1.0; 3],
            alpha: 1.0,
            palette_light: PaletteLight::color_scheme([1000; 3], 1000),
            ..Default::default()
        };
        let qbuf = buffer(&gpu, &[quad]);
        let color = gpu.target(out_size, format);
        let cv = color.create_view(&Default::default());
        let depth = gpu.target(out_size, wgpu::TextureFormat::Depth32Float);
        let dv = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            65535,
            wgpu::LoadOp::Clear(wgpu::Color::BLUE),
        );
        {
            let mut pass = load_pass(&mut encoder, &cv, &dv);
            batch.draw_with_buffer_zdepth(&mut pass, &tmp, &qbuf, 1);
        }
        let reads = [gpu.read(&mut encoder, &color)];
        let raw = gpu.finish(encoder, &reads, out_size);
        for (idx, bgra) in raw[0].as_chunks::<4>().0.iter().enumerate() {
            let px = [bgra[2], bgra[1], bgra[0], bgra[3]];
            assert_eq!(
                px,
                [0, 0, 0, 255],
                "full-shroud border leak at zoom {zoom} scroll {scroll:?} pixel {idx}: {px:?}"
            );
        }

        // Emissive window (index 244, color_scheme = true) must also go pitch
        // black under full shroud (A=2) below 100% zoom.
        let emissive_tex = batch.create_texture_on_device(
            &gpu.device,
            &gpu.queue,
            &[255, 255, 0, 255],
            1,
            1,
            Some(&[244]),
        );
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &cv,
            &dv,
            65535,
            wgpu::LoadOp::Clear(wgpu::Color::BLUE),
        );
        {
            let mut pass = load_pass(&mut encoder, &cv, &dv);
            batch.draw_passthrough_range(&mut pass, &emissive_tex, &qbuf, 0, 1);
        }
        let reads = [gpu.read(&mut encoder, &color)];
        let raw = gpu.finish(encoder, &reads, out_size);
        for (idx, bgra) in raw[0].as_chunks::<4>().0.iter().enumerate() {
            let px = [bgra[2], bgra[1], bgra[0], bgra[3]];
            assert_eq!(
                px,
                [0, 0, 0, 255],
                "emissive index 244 leaked under full shroud at zoom {zoom} pixel {idx}: {px:?}"
            );
        }
    }
}
