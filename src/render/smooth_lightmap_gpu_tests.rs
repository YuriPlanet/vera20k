//! Headless GPU verification of the smooth sub-cell lepton lightmap across
//! all four point-light classes, classic retail parity, elevation wrapping,
//! zoom/pan shimmer invariance, and band-free shadow halving.
//!
//! Run on a machine with a wgpu adapter:
//! `cargo test -p vera20k-render --lib render::smooth_lightmap::gpu_tests:: -- --ignored`

use std::collections::BTreeSet;

use wgpu::util::DeviceExt;

use super::SmoothLightmap;
use crate::map::lighting::PointLight;
use crate::render::batch::{BatchRenderer, DepthAxis, SpriteInstance};
use crate::render::native_z::ZGradient;
use crate::render::palette_light::{PaletteLight, SMOOTH_MODE_LIFT, SMOOTH_MODE_TERRAIN_Z};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::terrain_draw::{DestinationEditCommand, TerrainDrawRenderer, TerrainPiece};
use crate::render::terrain_draw_gpu_tests::{Gpu, clear, encoded, extent};
use crate::util::lepton::{LEPTONS_PER_CELL_I32, absolute_leptons_to_screen};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const DEPTH_AXIS: DepthAxis = DepthAxis {
    origin_y: -1024.0,
    world_height: 4096.0,
};

fn upload_instances(device: &wgpu::Device, instances: &[SpriteInstance]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Smooth lightmap test instances"),
        contents: bytemuck::cast_slice(instances),
        usage: wgpu::BufferUsages::VERTEX,
    })
}

fn create_solid_zdepth_bind_group(
    gpu: &Gpu,
    batch: &BatchRenderer,
    width: u32,
    height: u32,
    rgba: [u8; 4],
    z_bytes: &[u8],
) -> wgpu::BindGroup {
    assert_eq!(z_bytes.len(), (width * height) as usize);
    let mut color_pixels = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..(width * height) {
        color_pixels.extend_from_slice(&rgba);
    }
    let color_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("Smooth test terrain color"),
        size: extent([width, height]),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &color_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &color_pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        extent([width, height]),
    );
    let depth_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("Smooth test terrain zdepth"),
        size: extent([width, height]),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &depth_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        z_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width),
            rows_per_image: Some(height),
        },
        extent([width, height]),
    );
    batch.create_zdepth_bind_group_on_device(
        &gpu.device,
        &color_tex.create_view(&Default::default()),
        &depth_tex.create_view(&Default::default()),
    )
}

fn create_voxel_palette_bind_group(
    gpu: &Gpu,
    batch: &BatchRenderer,
    entry_rgba: [u8; 4],
) -> wgpu::BindGroup {
    let mut base_palette = vec![0u8; 256 * 4];
    for i in 1..256 {
        let base = i * 4;
        base_palette[base..base + 4].copy_from_slice(&entry_rgba);
    }
    let pal_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("Smooth test voxel palette"),
        size: extent([256, 1]),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &pal_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &base_palette,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(256 * 4),
            rows_per_image: Some(1),
        },
        extent([256, 1]),
    );
    let remap_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("Smooth test voxel remap"),
        size: extent([16, 1]),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut remap = vec![0u8; 16 * 4];
    for i in 0..16 {
        remap[i * 4..i * 4 + 4].copy_from_slice(&entry_rgba);
    }
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &remap_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &remap,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(16 * 4),
            rows_per_image: Some(1),
        },
        extent([16, 1]),
    );
    let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Smooth test voxel palette sampler"),
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        ..Default::default()
    });
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Smooth test voxel palette BG"),
        layout: batch.voxel_palette_bind_group_layout(),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &pal_tex.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(
                    &remap_tex.create_view(&Default::default()),
                ),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
        ],
    })
}

fn render_smooth_quad(
    gpu: &Gpu,
    batch: &mut BatchRenderer,
    lightmap: &mut SmoothLightmap,
    revision: u64,
    size: [u32; 2],
    camera_pos: [f32; 2],
    zoom: f32,
    lights: &[PointLight],
    scenario_rgb: [f32; 3],
    base_intensity: i32,
    surface_rgba: [u8; 4],
) -> Vec<u8> {
    lightmap.sync(
        &gpu.device,
        &gpu.queue,
        [64, 64],
        scenario_rgb,
        scenario_rgb,
        false,
        revision,
        || lights.iter(),
    );
    batch.bind_smooth_lightmap(&gpu.device, Some(lightmap));
    batch.update_camera_on_queue(
        &gpu.queue,
        size[0] as f32,
        size[1] as f32,
        camera_pos[0],
        camera_pos[1],
        zoom,
        DEPTH_AXIS,
    );

    let color = gpu.target(size, FORMAT);
    let depth = gpu.target(size, DEPTH_FORMAT);
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());

    let tex_w = 256u32;
    let tex_h = 256u32;
    let z_bytes = vec![15u8; (tex_w * tex_h) as usize];
    let bg = create_solid_zdepth_bind_group(gpu, batch, tex_w, tex_h, surface_rgba, &z_bytes);
    let light = PaletteLight::new([1000; 3], 27, base_intensity, false)
        .with_smooth(0, SMOOTH_MODE_LIFT);
    let world_w = (size[0] as f32 / zoom.min(1.0)).ceil();
    let world_h = (size[1] as f32 / zoom.min(1.0)).ceil();
    let inst = SpriteInstance {
        position: [camera_pos[0].floor() - 64.0, camera_pos[1].floor() - 64.0],
        size: [world_w + 128.0, world_h + 128.0],
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
        tint: [1.0; 3],
        palette_light: light,
        alpha: 1.0,
        depth: 0.5,
        z_adjust: -30.0,
        ..Default::default()
    };
    let buf = upload_instances(&gpu.device, &[inst]);

    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &color_view,
        &depth_view,
        0xFFFF,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Smooth quad pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        batch.draw_with_buffer_zdepth(&mut pass, &bg, &buf, 1);
    }
    let read = gpu.read(&mut encoder, &color);
    gpu.finish(encoder, &[read], size).pop().unwrap()
}

fn pixel_rgb(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * width + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

fn luma(rgb: [u8; 3]) -> i32 {
    i32::from(rgb[0]) + i32::from(rgb[1]) + i32::from(rgb[2])
}

#[test]
#[ignore = "requires a GPU for fog composition and the smooth terrain shader"]
fn mist_tracks_explored_ground_through_scroll_glow_and_style_changes() {
    use crate::render::shroud_buffer::{
        AlphaShapeDraw, FogDrawOptions, SHROUD_EDGE_LUT, ShroudBuffer,
    };
    use crate::rules::alpha_image_assets::AlphaImage;
    use crate::sim::intern::StringInterner;
    use crate::sim::vision::FogState;

    let gpu = Gpu::new();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let mut batch = BatchRenderer::new_with_device(device, queue, FORMAT);
    let mut lightmap = SmoothLightmap::new(device, queue);
    let mut names = StringInterner::new();
    let known = names.intern("Known");
    let unknown = names.intern("Unknown");
    let clear = names.intern("Clear");
    let mut state = FogState::new(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            state.set_ground_bits_for_test(known, x, y, 0x18);
            state.set_ground_bits_for_test(clear, x, y, 0x18);
            state.begin_fog_reveal(clear, (x, y), None);
        }
    }

    let size = [127, 79]; // Odd width exercises padding on both texture formats.
    let mut plane = ShroudBuffer::new(
        device,
        queue,
        size,
        [64; 2],
        vec![],
        [0; 2],
        SHROUD_EDGE_LUT,
    );
    let frames = crate::render::shroud_buffer::test_fog_diamonds();
    plane.install_fog_frames(device, queue, frames, [60, 30]);
    plane.set_translucent_fog(queue, true);
    let mut draw = |plane: &mut ShroudBuffer, viewer, defeated, x| {
        let options = FogDrawOptions {
            fog_of_war: true,
            current_house_defeated: defeated,
        };
        plane.rebuild_submitted(
            device, queue, &state, viewer, x, 640.0, size[0], size[1], 1.0, None, options,
        );
        batch.bind_shroud(device, Some(plane));
        render_smooth_quad(
            &gpu,
            &mut batch,
            &mut lightmap,
            1,
            size,
            [x, 640.0],
            1.0,
            &[],
            [1.0; 3],
            1000,
            [176, 138, 86, 255],
        )
    };
    let pixel = |plane: &ShroudBuffer| {
        let rgba = gpu.read_float_texels(plane.gpu_source().0, [64, 32], [1, 1])[0];
        [rgba[0], rgba[1]].map(|v| (v * 255.0).round() as u8)
    };
    let raw = |plane: &ShroudBuffer| plane.read_plane(device, queue, [0; 2], size).unwrap();

    let mist = draw(&mut plane, known, false, -64.0);
    assert_eq!(pixel(&plane), [66, 255]);
    assert_eq!(raw(&plane), vec![66; 127 * 79]);
    let pan = draw(&mut plane, known, false, -51.0);
    for (a, b) in mist.chunks_exact(127 * 4).zip(pan.chunks_exact(127 * 4)) {
        assert_eq!(&a[13 * 4..], &b[..114 * 4]);
    }
    // Defeat removes current fog. The same raw shade on unseen ground
    // has neither the lift nor the world-space variation of explored fog.
    let shroud = draw(&mut plane, unknown, true, -64.0);
    assert_eq!(pixel(&plane), [66, 0]);
    assert!(shroud.chunks_exact(4).all(|p| p == &shroud[..4]));
    assert!(mist.chunks_exact(4).any(|p| p != &mist[..4]));
    assert_ne!(mist, shroud);

    plane.set_alpha_shapes([AlphaShapeDraw {
        origin: [0, 672],
        image: std::sync::Arc::new(AlphaImage::for_test([1, 1], [0, 0, 1, 1], vec![66])),
        frame: 0,
    }]);
    let lit = draw(&mut plane, clear, false, -64.0);
    assert_eq!(pixel(&plane), [66, 0]);
    assert_eq!(
        pixel_rgb(&lit, 127, 64, 32),
        pixel_rgb(&shroud, 127, 64, 32)
    );
    draw(&mut plane, known, false, -64.0);
    assert_eq!(pixel(&plane), [34, 255]);
    assert_eq!(raw(&plane)[32 * 127 + 64], 34);
    plane.set_alpha_shapes([]);
    plane.set_translucent_fog(queue, false);
    draw(&mut plane, known, false, -64.0);
    assert_eq!(pixel(&plane)[1], 0);
    plane.set_translucent_fog(queue, true);
    assert_eq!(draw(&mut plane, known, false, -64.0), mist);
}

#[test]
#[ignore = "requires a GPU to compare mist movement with the actual sight mask"]
fn drifting_mist_preserves_the_sight_edge_and_tracks_the_world() {
    use crate::render::shroud_buffer::{
        FogDrawOptions, KeptPlane, SHROUD_EDGE_LUT, ShroudBuffer, test_fog_diamonds,
    };
    use crate::sim::intern::StringInterner;
    use crate::sim::vision::FogState;

    let gpu = Gpu::new();
    let (device, queue) = (&gpu.device, &gpu.queue);
    let mut batch = BatchRenderer::new_with_device(device, queue, FORMAT);
    let mut lightmap = SmoothLightmap::new(device, queue);
    let viewer = StringInterner::new().intern("Viewer");
    let mut fog = FogState::new(64, 64);
    for y in 0..64 {
        for x in 0..64 {
            fog.set_ground_bits_for_test(viewer, x, y, 0x18);
            if x <= y {
                fog.begin_fog_reveal(viewer, (x, y), None);
            }
        }
    }

    let size = [256, 128];
    let mut plane = ShroudBuffer::new(
        device,
        queue,
        size,
        [64; 2],
        vec![],
        [0; 2],
        SHROUD_EDGE_LUT,
    );
    plane.install_fog_frames(device, queue, test_fog_diamonds(), [60, 30]);
    plane.set_translucent_fog(queue, true);
    let options = FogDrawOptions {
        fog_of_war: true,
        current_house_defeated: false,
    };
    let mut draw = |plane: &mut ShroudBuffer, x, ms, animate| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let rebuilt = plane.rebuild_if_needed(
            device,
            queue,
            &mut encoder,
            &fog,
            viewer,
            x,
            640.0,
            size[0],
            size[1],
            1.0,
            None,
            options,
            ms,
        );
        plane.animate_mist(queue, animate);
        let _ = queue.submit([encoder.finish()]);
        batch.bind_shroud(device, Some(plane));
        let image = render_smooth_quad(
            &gpu,
            &mut batch,
            &mut lightmap,
            1,
            size,
            [x, 640.0],
            1.0,
            &[],
            [1.0; 3],
            1000,
            [176, 138, 86, 255],
        );
        (rebuilt, image)
    };

    let (rebuilt, still) = draw(&mut plane, -128.0, 0, true);
    assert!(rebuilt);
    let mask = gpu.read_float_texels(plane.gpu_source().0, [0; 2], size);
    assert!(mask.iter().any(|v| v[1] == 0.0));
    assert!(mask.iter().any(|v| (0.1..0.7).contains(&v[1])));
    let area = [-80, 660, 100, 740];
    let mut kept = KeptPlane::default();
    plane.keep(&mut kept);
    let generation = plane.generation();
    let (rebuilt, same) = draw(&mut plane, -128.0, 100, true);
    assert!(!rebuilt && plane.shows_kept(&kept, area));
    assert_eq!(plane.generation(), generation);
    assert_eq!(same, still);

    // Only the shaded picture expires. The mask and its fade remain at rest.
    let (rebuilt, later) = draw(&mut plane, -128.0, 10_000, true);
    assert!(!rebuilt && !plane.is_fading() && !plane.shows_kept(&kept, area));
    assert_ne!(plane.generation(), generation);
    assert_eq!(
        mask,
        gpu.read_float_texels(plane.gpu_source().0, [0; 2], size)
    );
    let mut moved = 0;
    for ((a, b), v) in still.chunks_exact(4).zip(later.chunks_exact(4)).zip(mask) {
        if v[1] <= 0.76 {
            assert_eq!(a, b, "clear ground and the sight boundary must stay still");
        } else if v[1] == 1.0 && a != b {
            moved += 1;
        }
    }
    assert!(
        moved > 0,
        "settled fog must keep drifting at a fixed camera"
    );

    let (_, pan) = draw(&mut plane, -115.0, 10_000, true);
    for (a, b) in later.chunks_exact(256 * 4).zip(pan.chunks_exact(256 * 4)) {
        assert_eq!(&a[13 * 4..], &b[..243 * 4]);
    }
    let (_, disabled) = draw(&mut plane, -128.0, 10_000, false);
    assert_eq!(still, disabled);
}

#[test]
#[ignore = "requires a GPU; checks the classic contribution at actual diamond edges"]
fn smooth_lighting_keeps_three_percent_of_the_cell_centre() {
    let gpu = Gpu::new();
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
    let mut lightmap = SmoothLightmap::new(&gpu.device, &gpu.queue);
    let centre = 20 * LEPTONS_PER_CELL_I32 + LEPTONS_PER_CELL_I32 / 2;
    let (x, y) = absolute_leptons_to_screen(centre, centre, 0);
    let size = [96, 64];
    let cam = [x - 48.0, y - 32.0];
    // A tiny light leaves the outer part of its diamond entirely outside
    // even the bilinear footprint. Only the cell-centre term can reach it.
    for (revision, intensity, tint, base, inside) in [
        (1, 1000, [0; 3], 0, [6; 3]),
        (2, -1000, [0; 3], 1000, [194; 3]),
        (3, 0, [-1000, 0, 1000], 1000, [194, 200, 206]),
    ] {
        let lamp = PointLight {
            center_x: centre,
            center_y: centre,
            radius_leptons: LEPTONS_PER_CELL_I32 / 4,
            intensity,
            tint,
            active: true,
            detail: true,
        };
        let image = render_smooth_quad(
            &gpu,
            &mut batch,
            &mut lightmap,
            revision,
            size,
            cam,
            1.0,
            &[lamp],
            [1.0; 3],
            base,
            [200, 200, 200, 255],
        );
        let outside = if base == 0 { [0; 3] } else { [200; 3] };
        // A channel value of 200 changes by six levels at 3%. Check all four
        // sloping edges and both axes, including the first pixel beyond.
        for (dx, dy) in [(28, 0), (18, 5), (0, 14)] {
            for px in [48 + dx, 47 - dx] {
                for py in [32 + dy, 31 - dy] {
                    assert_eq!(pixel_rgb(&image, size[0], px, py), inside);
                    let next = if py >= 32 { py + 1 } else { py - 1 };
                    assert_eq!(pixel_rgb(&image, size[0], px, next), outside);
                }
            }
        }
    }
}

#[test]
#[ignore = "requires a GPU; executes production WGSL smooth lightmap shaders across all four light types"]
fn all_four_point_light_types_produce_smooth_band_free_pools() {
    let gpu = Gpu::new();
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
    let mut lightmap = SmoothLightmap::new(&gpu.device, &gpu.queue);

    let cx = 20 * LEPTONS_PER_CELL_I32 + 128;
    let cy = 20 * LEPTONS_PER_CELL_I32 + 128;
    let (screen_x, screen_y) = absolute_leptons_to_screen(cx, cy, 0);
    let size = [360u32, 160u32];
    let cam = [
        (screen_x - size[0] as f32 / 2.0).round(),
        (screen_y - size[1] as f32 / 2.0).round(),
    ];
    let mid_x = (screen_x - cam[0]).round() as u32;
    let mid_y = (screen_y - cam[1]).round() as u32;

    // 1a. Positive retail lamp (GALITE) at night.
    let positive = PointLight {
        center_x: cx,
        center_y: cy,
        radius_leptons: 1000,
        intensity: 600,
        tint: [50, 50, 10],
        active: true,
        detail: true,
    };
    let img = render_smooth_quad(
        &gpu,
        &mut batch,
        &mut lightmap,
        1,
        size,
        cam,
        1.0,
        &[positive],
        [0.8, 0.85, 1.0],
        350,
        [200, 200, 200, 255],
    );
    let center = pixel_rgb(&img, size[0], mid_x, mid_y);
    let edge = pixel_rgb(&img, size[0], 4, mid_y);
    assert!(
        luma(center) > luma(edge) + 180,
        "positive lamp should brighten center: center={center:?}, edge={edge:?}"
    );
    let mut unique = BTreeSet::new();
    let mut prev = luma(center);
    let mut max_step = 0;
    for dx in 0..140u32 {
        let rgb = pixel_rgb(&img, size[0], mid_x + dx, mid_y);
        unique.insert(rgb);
        let cur = luma(rgb);
        assert!(
            cur <= prev + 2,
            "positive lamp falloff must be monotonic at dx={dx}: prev={prev}, cur={cur}"
        );
        max_step = max_step.max((prev - cur).abs());
        prev = cur;
    }
    assert!(
        unique.len() >= 45,
        "positive lamp must have smooth band-free steps (got {})",
        unique.len()
    );
    assert!(
        max_step <= 8,
        "positive lamp must not show binary or stair-step jumps (max_step={max_step})"
    );

    // 1b. Default white tint sentinel (`[1_000_000; 3]`) produces a smooth gradient, not a binary disc.
    let sentinel_lamp = PointLight {
        center_x: cx,
        center_y: cy,
        radius_leptons: 1000,
        intensity: 300,
        tint: [1_000_000; 3],
        active: true,
        detail: true,
    };
    let img = render_smooth_quad(
        &gpu,
        &mut batch,
        &mut lightmap,
        2,
        size,
        cam,
        1.0,
        &[sentinel_lamp],
        [0.75, 0.80, 1.0],
        350,
        [180, 180, 180, 255],
    );
    let mut sentinel_unique = BTreeSet::new();
    let mut sentinel_max_step = 0;
    let mut prev = luma(pixel_rgb(&img, size[0], mid_x, mid_y));
    for dx in 0..140u32 {
        let rgb = pixel_rgb(&img, size[0], mid_x + dx, mid_y);
        sentinel_unique.insert(rgb);
        let cur = luma(rgb);
        sentinel_max_step = sentinel_max_step.max((prev - cur).abs());
        prev = cur;
    }
    assert!(
        sentinel_unique.len() >= 40 && sentinel_max_step <= 10,
        "default-tint lamp must fade smoothly without a binary disc: unique={}, max_step={sentinel_max_step}",
        sentinel_unique.len()
    );

    // 2. Colored lamps (REDLAMP and BLUELAMP).
    let red_lamp = PointLight {
        center_x: cx,
        center_y: cy,
        radius_leptons: 1000,
        intensity: 10,
        tint: [1500, 10, 10],
        active: true,
        detail: true,
    };
    let img = render_smooth_quad(
        &gpu,
        &mut batch,
        &mut lightmap,
        3,
        size,
        cam,
        1.0,
        &[red_lamp],
        [0.75, 0.80, 1.0],
        400,
        [190, 190, 190, 255],
    );
    let red_center = pixel_rgb(&img, size[0], mid_x, mid_y);
    let red_edge = pixel_rgb(&img, size[0], 4, mid_y);
    assert!(
        red_center[0] > red_edge[0] + 60 && red_center[0] > red_center[1] + 50,
        "red lamp must boost red strongly: center={red_center:?}, edge={red_edge:?}"
    );
    let red_steps: BTreeSet<u8> = (0..130u32)
        .map(|dx| pixel_rgb(&img, size[0], mid_x + dx, mid_y)[0])
        .collect();
    assert!(
        red_steps.len() >= 40,
        "red lamp must have continuous 8-bit red steps (got {})",
        red_steps.len()
    );

    // 3. Negative dark posts (NEGLAMP intensity depression + NEGRED negative red tint).
    let neg_lamp = PointLight {
        center_x: cx,
        center_y: cy,
        radius_leptons: 1000,
        intensity: -550,
        tint: [30, 40, 40],
        active: true,
        detail: true,
    };
    let img = render_smooth_quad(
        &gpu,
        &mut batch,
        &mut lightmap,
        4,
        size,
        cam,
        1.0,
        &[neg_lamp],
        [1.0, 1.0, 1.0],
        1000,
        [200, 200, 200, 255],
    );
    let dark_center = pixel_rgb(&img, size[0], mid_x, mid_y);
    let dark_edge = pixel_rgb(&img, size[0], 4, mid_y);
    assert!(
        luma(dark_center) + 180 < luma(dark_edge),
        "negative lamp must darken center: center={dark_center:?}, edge={dark_edge:?}"
    );
    let mut prev = luma(dark_center);
    let mut dark_steps = BTreeSet::new();
    for dx in 0..130u32 {
        let rgb = pixel_rgb(&img, size[0], mid_x + dx, mid_y);
        dark_steps.insert(rgb);
        let cur = luma(rgb);
        assert!(
            cur + 2 >= prev,
            "negative lamp should smoothly rise back toward ambient at dx={dx}: prev={prev}, cur={cur}"
        );
        prev = cur;
    }
    assert!(
        dark_steps.len() >= 45,
        "negative dark post must have smooth 8-bit steps (got {})",
        dark_steps.len()
    );

    let neg_red = PointLight {
        center_x: cx,
        center_y: cy,
        radius_leptons: 1000,
        intensity: -50,
        tint: [-1500, 10, 10],
        active: true,
        detail: true,
    };
    let img = render_smooth_quad(
        &gpu,
        &mut batch,
        &mut lightmap,
        5,
        size,
        cam,
        1.0,
        &[neg_red],
        [1.0, 1.0, 1.0],
        1000,
        [200, 200, 200, 255],
    );
    let neg_red_center = pixel_rgb(&img, size[0], mid_x, mid_y);
    let neg_red_edge = pixel_rgb(&img, size[0], 4, mid_y);
    assert!(
        neg_red_center[0] < 10 && neg_red_center[1] > 150 && neg_red_edge[0] > 180,
        "NEGRED must drain red to smooth cyan shadow: center={neg_red_center:?}, edge={neg_red_edge:?}"
    );

    // 4. Radiation (Snow RadSite with positive green + negative R/B and positive intensity).
    let rad_site = PointLight {
        center_x: cx,
        center_y: cy,
        radius_leptons: 1000,
        intensity: 100,
        tint: [-500, 1000, -500],
        active: true,
        detail: true,
    };
    let img = render_smooth_quad(
        &gpu,
        &mut batch,
        &mut lightmap,
        6,
        size,
        cam,
        1.0,
        &[rad_site],
        [0.85, 0.9, 1.0],
        600,
        [180, 180, 180, 255],
    );
    let rad_center = pixel_rgb(&img, size[0], mid_x, mid_y);
    let rad_edge = pixel_rgb(&img, size[0], 4, mid_y);
    assert!(
        rad_center[1] > rad_edge[1] + 50
            && rad_center[0] < rad_edge[0] - 20
            && rad_center[2] < rad_edge[2] - 20,
        "radiation must smoothly glow green while depressing R/B: center={rad_center:?}, edge={rad_edge:?}"
    );
    let rad_steps: BTreeSet<[u8; 3]> = (0..130u32)
        .map(|dx| pixel_rgb(&img, size[0], mid_x + dx, mid_y))
        .collect();
    assert!(
        rad_steps.len() >= 45,
        "radiation glow must have smooth band-free steps (got {})",
        rad_steps.len()
    );
}

#[test]
#[ignore = "requires a GPU; verifies unbound draws retain their exact palette colours"]
fn draws_without_a_world_lightmap_keep_the_original_palette() {
    let gpu = Gpu::new();
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
    let mut lightmap = SmoothLightmap::new(&gpu.device, &gpu.queue);

    // An empty battlefield still uses smooth ambient lighting. A surface
    // camera without a lightmap must keep its neutral binding.
    assert!(!lightmap.is_enabled());
    lightmap.sync(
        &gpu.device,
        &gpu.queue,
        [1, 1],
        [1.0; 3],
        [1.0; 3],
        false,
        1,
        || std::iter::empty::<&PointLight>(),
    );
    assert!(lightmap.is_enabled());
    batch.bind_smooth_lightmap(&gpu.device, Some(&lightmap));
    batch.bind_smooth_lightmap(&gpu.device, None);

    let size = [64u32, 64u32];
    batch.update_camera_on_queue(&gpu.queue, 64.0, 64.0, 0.0, 0.0, 1.0, DEPTH_AXIS);

    let color = gpu.target(size, FORMAT);
    let depth = gpu.target(size, DEPTH_FORMAT);
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());

    let terrain_rgba = [173u8, 129, 91, 255];
    let sprite_rgba = [211u8, 84, 147, 255];
    let voxel_rgba = [92u8, 198, 224, 255];

    let terrain_light = PaletteLight::new([912, 768, 1000], 27, 620, false);
    let sprite_light = PaletteLight::color_scheme([800, 950, 1000], 1180);
    let voxel_light = PaletteLight::color_scheme([1000, 720, 640], 845);

    let terrain_bg = create_solid_zdepth_bind_group(
        &gpu,
        &batch,
        16,
        16,
        terrain_rgba,
        &vec![15u8; 16 * 16],
    );
    let mut sprite_bytes = Vec::with_capacity(16 * 16 * 4);
    for _ in 0..(16 * 16) {
        sprite_bytes.extend_from_slice(&sprite_rgba);
    }
    let sprite_tex = batch.create_texture_on_device(
        &gpu.device,
        &gpu.queue,
        &sprite_bytes,
        16,
        16,
        Some(&vec![7u8; 16 * 16]),
    );
    let voxel_atlas = batch.create_unit_atlas_texture_on_device(
        &gpu.device,
        &gpu.queue,
        16,
        16,
        &vec![9u8; 16 * 16],
    );
    let voxel_pal_bg = create_voxel_palette_bind_group(&gpu, &batch, voxel_rgba);

    let terrain_inst = SpriteInstance {
        position: [0.0, 0.0],
        size: [16.0, 16.0],
        uv_size: [1.0, 1.0],
        tint: [1.0; 3],
        palette_light: terrain_light,
        alpha: 1.0,
        depth: 0.5,
        z_adjust: -30.0,
        ..Default::default()
    };
    let sprite_inst = SpriteInstance {
        position: [20.0, 0.0],
        size: [16.0, 16.0],
        uv_size: [1.0, 1.0],
        tint: [1.0; 3],
        palette_light: sprite_light,
        alpha: 1.0,
        depth: 0.5,
        z_adjust: 0.0,
        z_gradient: ZGradient::Flat as u32,
        ..Default::default()
    };
    let voxel_inst = SpriteInstance {
        position: [40.0, 0.0],
        size: [16.0, 16.0],
        uv_size: [1.0, 1.0],
        tint: [1.0; 3],
        palette_light: voxel_light,
        alpha: 1.0,
        depth: 0.5,
        z_adjust: 0.0,
        z_gradient: ZGradient::Flat as u32,
        ..Default::default()
    };

    let t_buf = upload_instances(&gpu.device, &[terrain_inst]);
    let s_buf = upload_instances(&gpu.device, &[sprite_inst]);
    let v_buf = upload_instances(&gpu.device, &[voxel_inst]);

    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &color_view,
        &depth_view,
        0xFFFF,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Classic parity pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        batch.draw_with_buffer_zdepth(&mut pass, &terrain_bg, &t_buf, 1);
        batch.draw_zsprite_range(
            &mut pass,
            &sprite_tex,
            batch.default_zshape_bind_group(),
            &s_buf,
            0,
            1,
            false,
        );
        batch.draw_voxel_sprites_range(
            &mut pass,
            &voxel_atlas,
            &voxel_pal_bg,
            &v_buf,
            0,
            1,
            RenderZPolicy::ReadOnly,
        );
    }
    let read = gpu.read(&mut encoder, &color);
    let out = gpu.finish(encoder, &[read], size).pop().unwrap();

    let expected_rgb = |light: PaletteLight, rgb: [u8; 4], idx: u8| -> [u8; 3] {
        let word = light.rgb565([rgb[0], rgb[1], rgb[2]], idx, 127);
        let rgba = encoded(word, FORMAT);
        [rgba[0], rgba[1], rgba[2]]
    };

    assert_eq!(
        pixel_rgb(&out, 64, 8, 8),
        expected_rgb(terrain_light, terrain_rgba, 1),
        "classic terrain must match retail RGB565 bit-for-bit"
    );
    assert_eq!(
        pixel_rgb(&out, 64, 28, 8),
        expected_rgb(sprite_light, sprite_rgba, 7),
        "classic SHP sprite must match retail RGB565 bit-for-bit"
    );
    assert_eq!(
        pixel_rgb(&out, 64, 48, 8),
        expected_rgb(voxel_light, voxel_rgba, 9),
        "classic voxel sprite must match retail RGB565 bit-for-bit"
    );
}

#[test]
#[ignore = "requires a GPU; verifies elevation wrapping across terrain Z, cliffs, bridges, buildings, and units"]
fn elevation_wrapping_aligns_terrain_z_ramps_cliffs_bridges_buildings_and_units() {
    let gpu = Gpu::new();
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
    let mut lightmap = SmoothLightmap::new(&gpu.device, &gpu.queue);

    // Place a strong directional gradient light offset from cell (12, 12).
    let light_x = 13 * LEPTONS_PER_CELL_I32 + 128;
    let light_y = 11 * LEPTONS_PER_CELL_I32 + 128;
    let lamp = PointLight {
        center_x: light_x,
        center_y: light_y,
        radius_leptons: 2200,
        intensity: 400,
        tint: [1200, 300, 100],
        active: true,
        detail: true,
    };
    lightmap.sync(
        &gpu.device,
        &gpu.queue,
        [32, 32],
        [0.8, 0.8, 0.9],
        [0.8, 0.8, 0.9],
        false,
        1,
        || [&lamp],
    );
    batch.bind_smooth_lightmap(&gpu.device, Some(&lightmap));

    // Cell (12, 12) at elevation level = 4 -> lift_px = 60.
    let level = 4i32;
    let lift_px = level * 15;
    let (ground_x, ground_y) =
        absolute_leptons_to_screen(12 * LEPTONS_PER_CELL_I32, 12 * LEPTONS_PER_CELL_I32, 0);
    // Diamond top at level = 0 is `ground_y - 15`, at level = 4 is `iso_row - 60`.
    let iso_row = (ground_y - 15.0).round();
    let screen_top = iso_row - lift_px as f32;
    let tile_left = (ground_x - 30.0).round();

    let size = [256u32, 128u32];
    let cam = [tile_left - 16.0, screen_top - 16.0];
    batch.update_camera_on_queue(
        &gpu.queue,
        size[0] as f32,
        size[1] as f32,
        cam[0],
        cam[1],
        1.0,
        DEPTH_AXIS,
    );

    let surface_rgba = [180u8, 180, 180, 255];
    let base_intensity = 400;

    // Flat elevated tile with retail TMP z_byte = 29 - local_y.
    let mut flat_z = vec![0u8; 60 * 30];
    for y in 0..30u32 {
        for x in 0..60u32 {
            flat_z[(y * 60 + x) as usize] = (29 - y) as u8;
        }
    }
    let flat_terrain_bg = create_solid_zdepth_bind_group(&gpu, &batch, 60, 30, surface_rgba, &flat_z);

    // Vertical cliff wall: constant z_byte = 15 down all 30 rows, so every pixel
    // along the cliff face maps to the same cliff ground row.
    let cliff_z = vec![15u8; 60 * 30];
    let cliff_terrain_bg =
        create_solid_zdepth_bind_group(&gpu, &batch, 60, 30, surface_rgba, &cliff_z);

    let mut sprite_bytes = Vec::with_capacity(60 * 30 * 4);
    for _ in 0..(60 * 30) {
        sprite_bytes.extend_from_slice(&surface_rgba);
    }
    let sprite_tex = batch.create_texture_on_device(
        &gpu.device,
        &gpu.queue,
        &sprite_bytes,
        60,
        30,
        Some(&vec![10u8; 60 * 30]),
    );
    let voxel_atlas = batch.create_unit_atlas_texture_on_device(
        &gpu.device,
        &gpu.queue,
        60,
        30,
        &vec![10u8; 60 * 30],
    );
    let voxel_pal_bg = create_voxel_palette_bind_group(&gpu, &batch, surface_rgba);

    let render_one = |draw_kind: u8| -> Vec<u8> {
        let color = gpu.target(size, FORMAT);
        let depth = gpu.target(size, DEPTH_FORMAT);
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &color_view,
            &depth_view,
            0xFFFF,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        let z_adjust_terrain = -30.0 - lift_px as f32;
        let terrain_light = PaletteLight::new([1000; 3], 27, base_intensity, false)
            .with_smooth(lift_px, SMOOTH_MODE_TERRAIN_Z);
        let cell_lift_light = PaletteLight::new([1000; 3], 27, base_intensity, false)
            .with_smooth(lift_px, SMOOTH_MODE_LIFT);
        let scheme_lift_light = PaletteLight::color_scheme([800, 800, 900], base_intensity)
            .with_smooth(lift_px, SMOOTH_MODE_LIFT);
        let inst = SpriteInstance {
            position: [tile_left, screen_top],
            size: [60.0, 30.0],
            uv_size: [1.0, 1.0],
            tint: [1.0; 3],
            palette_light: match draw_kind {
                0 | 1 => terrain_light,
                2 => cell_lift_light,
                _ => scheme_lift_light,
            },
            alpha: 1.0,
            depth: 0.5,
            z_adjust: if draw_kind <= 1 { z_adjust_terrain } else { 0.0 },
            z_gradient: ZGradient::Flat as u32,
            ..Default::default()
        };
        let buf = upload_instances(&gpu.device, &[inst]);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Elevation wrapping pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            match draw_kind {
                0 => batch.draw_with_buffer_zdepth(&mut pass, &flat_terrain_bg, &buf, 1),
                1 => batch.draw_with_buffer_zdepth(&mut pass, &cliff_terrain_bg, &buf, 1),
                2 | 3 => batch.draw_zsprite_range(
                    &mut pass,
                    &sprite_tex,
                    batch.default_zshape_bind_group(),
                    &buf,
                    0,
                    1,
                    false,
                ),
                _ => batch.draw_voxel_sprites_range(
                    &mut pass,
                    &voxel_atlas,
                    &voxel_pal_bg,
                    &buf,
                    0,
                    1,
                    RenderZPolicy::ReadOnly,
                ),
            }
        }
        let read = gpu.read(&mut encoder, &color);
        gpu.finish(encoder, &[read], size).pop().unwrap()
    };

    let terrain_img = render_one(0);
    let cliff_img = render_one(1);
    let bridge_img = render_one(2);
    let building_img = render_one(3);
    let voxel_img = render_one(4);

    // Every pixel on the elevated tile must match between terrain Z-mode and lifted
    // bridge/overlay/TerrainPalette sprites, and elevated SHP buildings must match
    // elevated voxel units while preserving ColorScheme exposure without tint blow-out.
    let mut max_cell_diff = 0i32;
    let mut max_scheme_diff = 0i32;
    for y in 16..46u32 {
        for x in 16..76u32 {
            let t = pixel_rgb(&terrain_img, size[0], x, y);
            let br = pixel_rgb(&bridge_img, size[0], x, y);
            let b = pixel_rgb(&building_img, size[0], x, y);
            let v = pixel_rgb(&voxel_img, size[0], x, y);
            for c in 0..3 {
                max_cell_diff = max_cell_diff.max((i32::from(t[c]) - i32::from(br[c])).abs());
                max_scheme_diff = max_scheme_diff.max((i32::from(b[c]) - i32::from(v[c])).abs());
            }
        }
    }
    assert!(
        max_cell_diff <= 1,
        "elevated terrain Z and lifted bridge/overlay must match across elevation (max_cell_diff={max_cell_diff})"
    );
    assert!(
        max_scheme_diff <= 1,
        "elevated SHP building and voxel unit must match across elevation (max_scheme_diff={max_scheme_diff})"
    );
    // ColorScheme objects vary smoothly with light intensity across the elevated tile
    // while keeping scenario RGB proportions (no colored-lamp overexposure).
    let b_top = pixel_rgb(&building_img, size[0], 46, 18);
    let b_bot = pixel_rgb(&building_img, size[0], 46, 42);
    assert_ne!(
        b_top, b_bot,
        "elevated building must smoothly follow the intensity gradient across elevation"
    );
    assert!(
        b_top[2] >= b_top[0],
        "ColorScheme building must preserve scenario RGB ratio [0.8, 0.8, 0.9] without colored-lamp blow-out: {b_top:?}"
    );

    // On the vertical cliff face (constant z_byte = 15), lighting stays pinned to the
    // cliff ground row vertically instead of drifting downward with screen Y.
    let cliff_top = pixel_rgb(&cliff_img, size[0], 46, 18);
    let cliff_bottom = pixel_rgb(&cliff_img, size[0], 46, 42);
    let flat_top = pixel_rgb(&terrain_img, size[0], 46, 18);
    let flat_bottom = pixel_rgb(&terrain_img, size[0], 46, 42);
    assert_eq!(
        cliff_top, cliff_bottom,
        "vertical cliff pixels with constant z_byte must stay pinned to the cliff's ground row"
    );
    assert_ne!(
        flat_top, flat_bottom,
        "sanity: flat surface must vary vertically across the light gradient"
    );
}

#[test]
#[ignore = "requires a GPU; verifies zero pan shimmer at zoomed-in, 100%, and zoomed-out cameras"]
fn every_zoom_and_pan_offset_eliminates_shimmer() {
    let gpu = Gpu::new();
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
    let mut lightmap = SmoothLightmap::new(&gpu.device, &gpu.queue);

    let cx = 20 * LEPTONS_PER_CELL_I32 + 128;
    let cy = 20 * LEPTONS_PER_CELL_I32 + 128;
    let (screen_x, screen_y) = absolute_leptons_to_screen(cx, cy, 0);
    let lights = [
        PointLight {
            center_x: cx,
            center_y: cy,
            radius_leptons: 2200,
            intensity: 350,
            tint: [1200, 400, 100],
            active: true,
            detail: true,
        },
        PointLight {
            center_x: cx + 768,
            center_y: cy - 384,
            radius_leptons: 1600,
            intensity: -250,
            tint: [-600, 800, -400],
            active: true,
            detail: true,
        },
    ];

    let size = [160u32, 120u32];
    let base_cam = [(screen_x - 80.0).round(), (screen_y - 60.0).round()];
    let zoom_block_shift = 0.015625f32;

    let world_px = |u: &crate::render::batch::CameraUniform, px: u32, py: u32| -> (i32, i32) {
        let fx = px as f32 + 0.5;
        let fy = py as f32 + 0.5;
        let (bx, by) = if u.zoom == 1.0 {
            (fx, fy)
        } else {
            (
                (fx - u.subpixel_offset[0] - zoom_block_shift) / u.zoom,
                (fy - u.subpixel_offset[1] - zoom_block_shift) / u.zoom,
            )
        };
        (
            bx.floor() as i32 + u.camera_pos[0] as i32,
            by.floor() as i32 + u.camera_pos[1] as i32,
        )
    };

    // Build a dense 1.0x reference map covering every integer world pixel in the view.
    let ref_size = [360u32, 260u32];
    let ref_cam = [base_cam[0] - 100.0, base_cam[1] - 70.0];
    let ref_img = render_smooth_quad(
        &gpu,
        &mut batch,
        &mut lightmap,
        1,
        ref_size,
        ref_cam,
        1.0,
        &lights,
        [0.8, 0.85, 1.0],
        450,
        [190, 190, 190, 255],
    );
    let ref_uniform = batch.camera_uniform();
    let mut world_truth = std::collections::HashMap::new();
    for py in 0..ref_size[1] {
        for px in 0..ref_size[0] {
            world_truth.insert(
                world_px(&ref_uniform, px, py),
                pixel_rgb(&ref_img, ref_size[0], px, py),
            );
        }
    }

    for zoom in [0.5f32, 0.7, 1.0, 1.5, 2.0] {
        for delta in [
            [0.0f32, 0.0],
            [1.0, 0.0],
            [0.35, 0.65],
            [3.2, -2.4],
            [-1.75, 4.15],
        ] {
            let cam_b = [base_cam[0] + delta[0], base_cam[1] + delta[1]];
            let img_b = render_smooth_quad(
                &gpu,
                &mut batch,
                &mut lightmap,
                1,
                size,
                cam_b,
                zoom,
                &lights,
                [0.8, 0.85, 1.0],
                450,
                [190, 190, 190, 255],
            );
            let uniform_b = batch.camera_uniform();

            let mut compared = 0usize;
            for py in 8..(size[1] - 8) {
                for px in 8..(size[0] - 8) {
                    let wp = world_px(&uniform_b, px, py);
                    if let Some(&expected) = world_truth.get(&wp) {
                        let actual = pixel_rgb(&img_b, size[0], px, py);
                        assert_eq!(
                            expected, actual,
                            "zoom/pan shimmer detected at zoom={zoom}, delta={delta:?}, world_px={wp:?}: ref={expected:?}, actual={actual:?}"
                        );
                        compared += 1;
                    }
                }
            }
            assert!(
                compared > 500,
                "expected substantial overlapping world pixels at zoom={zoom}, delta={delta:?} (compared={compared})"
            );
        }
    }
}

#[test]
#[ignore = "requires a GPU; verifies smooth shadow halving preserves 8-bit gradients without RGB565 re-banding"]
fn smooth_shadow_halving_avoids_rgb565_banding() {
    let gpu = Gpu::new();
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
    let mut lightmap = SmoothLightmap::new(&gpu.device, &gpu.queue);
    let mut terrain_draw = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, FORMAT, &batch);

    let cx = 20 * LEPTONS_PER_CELL_I32 + 128;
    let cy = 20 * LEPTONS_PER_CELL_I32 + 128;
    let (screen_x, screen_y) = absolute_leptons_to_screen(cx, cy, 0);
    let size = [256u32, 128u32];
    let cam = [
        (screen_x - size[0] as f32 / 2.0).round(),
        (screen_y - size[1] as f32 / 2.0).round(),
    ];
    let mid_x = (screen_x - cam[0]).round() as u32;
    let mid_y = (screen_y - cam[1]).round() as u32;

    let lamp = PointLight {
        center_x: cx,
        center_y: cy,
        radius_leptons: 2200,
        intensity: 600,
        tint: [300, 300, 300],
        active: true,
        detail: true,
    };
    lightmap.sync(
        &gpu.device,
        &gpu.queue,
        [64, 64],
        [0.8, 0.85, 1.0],
        [0.8, 0.85, 1.0],
        false,
        1,
        || [&lamp],
    );
    batch.bind_smooth_lightmap(&gpu.device, Some(&lightmap));
    batch.update_camera_on_queue(
        &gpu.queue,
        size[0] as f32,
        size[1] as f32,
        cam[0],
        cam[1],
        1.0,
        DEPTH_AXIS,
    );

    let bg = create_solid_zdepth_bind_group(
        &gpu,
        &batch,
        256,
        128,
        [210, 210, 210, 255],
        &vec![15u8; 256 * 128],
    );
    let shadow_tex = batch.create_texture_on_device(
        &gpu.device,
        &gpu.queue,
        &vec![255u8; 256 * 64 * 4],
        256,
        64,
        Some(&vec![1u8; 256 * 64]),
    );

    let mut run_shadow = |smooth_shadows: bool| -> (Vec<u8>, Vec<u8>) {
        let color = gpu.target(size, FORMAT);
        let depth = gpu.target(size, DEPTH_FORMAT);
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        terrain_draw.set_smooth_lighting(smooth_shadows);
        terrain_draw.prepare(&gpu.device, &color, &depth_view, batch.camera_uniform());

        let ground_inst = SpriteInstance {
            position: [cam[0], cam[1]],
            size: [size[0] as f32, size[1] as f32],
            uv_size: [1.0, 1.0],
            tint: [1.0; 3],
            palette_light: PaletteLight::new([1000; 3], 27, 350, false)
                .with_smooth(0, SMOOTH_MODE_LIFT),
            alpha: 1.0,
            depth: 0.5,
            z_adjust: -30.0,
            ..Default::default()
        };
        let shadow_inst = SpriteInstance {
            position: [cam[0], cam[1] + 32.0],
            size: [256.0, 64.0],
            uv_size: [1.0, 1.0],
            tint: [1.0; 3],
            palette_light: PaletteLight::plain(53, 1000),
            alpha: 1.0,
            depth: 0.5,
            z_adjust: -500.0,
            z_gradient: ZGradient::Flat as u32,
            ..Default::default()
        };
        let g_buf = upload_instances(&gpu.device, &[ground_inst]);
        let s_buf = upload_instances(&gpu.device, &[shadow_inst]);

        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &color_view,
            &depth_view,
            0xFFFF,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
        );
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Shadow lit ground pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            batch.draw_with_buffer_zdepth(&mut pass, &bg, &g_buf, 1);
        }
        let read_before = gpu.read(&mut encoder, &color);
        terrain_draw.draw_piece(
            &mut encoder,
            &color_view,
            &depth_view,
            &batch,
            &shadow_tex,
            &s_buf,
            &shadow_inst,
            DestinationEditCommand {
                index: 0,
                piece: TerrainPiece::Shadow,
                render_z: RenderZPolicy::ReadOnly,
                atlas_slot: 0,
            },
            [0, 0, size[0], size[1]],
        );
        let read_after = gpu.read(&mut encoder, &color);
        let mut results = gpu.finish(encoder, &[read_before, read_after], size);
        let after = results.pop().unwrap();
        let before = results.pop().unwrap();
        (before, after)
    };

    let (before_smooth, after_smooth) = run_shadow(true);
    let (_before_classic, after_classic) = run_shadow(false);

    let mut smooth_steps = BTreeSet::new();
    let mut classic_steps = BTreeSet::new();
    for dx in 0..120u32 {
        let x = mid_x + dx;
        let b = pixel_rgb(&before_smooth, size[0], x, mid_y);
        let a_s = pixel_rgb(&after_smooth, size[0], x, mid_y);
        let a_c = pixel_rgb(&after_classic, size[0], x, mid_y);
        smooth_steps.insert(a_s[0]);
        classic_steps.insert(a_c[0]);
        for c in 0..3 {
            let expected = b[c] >> 1;
            assert!(
                (i32::from(a_s[c]) - i32::from(expected)).abs() <= 1,
                "smooth shadow must halve 8-bit color accurately at dx={dx}: before={b:?}, after={a_s:?}"
            );
        }
    }
    assert!(
        smooth_steps.len() > classic_steps.len() * 2,
        "smooth shadows must avoid RGB565 staircase re-banding: smooth_steps={}, classic_steps={}",
        smooth_steps.len(),
        classic_steps.len()
    );
}

#[test]
#[ignore = "requires a GPU; verifies global override retints preserve colored lamp pools, neutral AltPalette stays untinted, and SE map border has no hard cutoff"]
fn override_retint_neutral_alt_palette_and_se_border() {
    let gpu = Gpu::new();
    let mut batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
    let mut lightmap = SmoothLightmap::new(&gpu.device, &gpu.queue);

    // 1. Colored lamp under a global Ion/Dominator override (`override_mode = true`)
    //    must keep its bright pool tinted in the global override RGB instead of vanishing.
    let cx = 16 * LEPTONS_PER_CELL_I32 + 128;
    let cy = 16 * LEPTONS_PER_CELL_I32 + 128;
    let (screen_x, screen_y) = absolute_leptons_to_screen(cx, cy, 0);
    let size = [256u32, 128u32];
    let cam = [
        (screen_x - size[0] as f32 / 2.0).round(),
        (screen_y - size[1] as f32 / 2.0).round(),
    ];
    let mid_x = (screen_x - cam[0]).round() as u32;
    let mid_y = (screen_y - cam[1]).round() as u32;

    let red_lamp = PointLight {
        center_x: cx,
        center_y: cy,
        radius_leptons: 1000,
        intensity: 10,
        tint: [1500, 10, 10],
        active: true,
        detail: true,
    };
    let ion_rgb = [0.35, 0.45, 1.0];
    lightmap.sync(
        &gpu.device,
        &gpu.queue,
        [32, 32],
        [0.8, 0.8, 0.9],
        ion_rgb,
        true,
        1,
        || [&red_lamp],
    );
    batch.bind_smooth_lightmap(&gpu.device, Some(&lightmap));
    batch.update_camera_on_queue(
        &gpu.queue,
        size[0] as f32,
        size[1] as f32,
        cam[0],
        cam[1],
        1.0,
        DEPTH_AXIS,
    );

    let bg = create_solid_zdepth_bind_group(
        &gpu,
        &batch,
        256,
        128,
        [180, 180, 180, 255],
        &vec![15u8; 256 * 128],
    );
    let mut sprite_bytes = Vec::with_capacity(64 * 64 * 4);
    for _ in 0..(64 * 64) {
        sprite_bytes.extend_from_slice(&[180, 180, 180, 255]);
    }
    let sprite_tex = batch.create_texture_on_device(
        &gpu.device,
        &gpu.queue,
        &sprite_bytes,
        64,
        64,
        Some(&vec![10u8; 64 * 64]),
    );

    let color = gpu.target(size, FORMAT);
    let depth = gpu.target(size, DEPTH_FORMAT);
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());

    let terrain_inst = SpriteInstance {
        position: [cam[0], cam[1]],
        size: [size[0] as f32, size[1] as f32],
        uv_size: [1.0, 1.0],
        tint: [1.0; 3],
        palette_light: PaletteLight::new([1000; 3], 27, 450, false)
            .with_smooth(0, SMOOTH_MODE_LIFT),
        alpha: 1.0,
        depth: 0.5,
        z_adjust: -30.0,
        ..Default::default()
    };
    // 2. Neutral-RGB scheme sprite (e.g. Phobos AltPalette with ApplyLighting=no)
    //    placed in the top-left corner must stay neutral grey instead of turning blue.
    let neutral_alt_inst = SpriteInstance {
        position: [cam[0] + 4.0, cam[1] + 4.0],
        size: [32.0, 32.0],
        uv_size: [1.0, 1.0],
        tint: [1.0; 3],
        palette_light: PaletteLight::new([1000; 3], 53, 700, true)
            .with_smooth(0, SMOOTH_MODE_LIFT),
        alpha: 1.0,
        depth: 0.2,
        z_adjust: -200.0,
        z_gradient: ZGradient::Flat as u32,
        ..Default::default()
    };
    let t_buf = upload_instances(&gpu.device, &[terrain_inst]);
    let s_buf = upload_instances(&gpu.device, &[neutral_alt_inst]);

    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &color_view,
        &depth_view,
        0xFFFF,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Override retint pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        batch.draw_with_buffer_zdepth(&mut pass, &bg, &t_buf, 1);
        batch.draw_zsprite_range(
            &mut pass,
            &sprite_tex,
            batch.default_zshape_bind_group(),
            &s_buf,
            0,
            1,
            false,
        );
    }
    let read = gpu.read(&mut encoder, &color);
    let out = gpu.finish(encoder, &[read], size).pop().unwrap();

    let center = pixel_rgb(&out, size[0], mid_x, mid_y);
    let edge = pixel_rgb(&out, size[0], 4, mid_y);
    assert!(
        luma(center) > luma(edge) + 120 && center[2] > center[0] + 50,
        "global override retint must keep colored lamp brightness pool in override hue: center={center:?}, edge={edge:?}"
    );
    let alt_px = pixel_rgb(&out, size[0], 16, 16);
    assert!(
        (i32::from(alt_px[0]) - i32::from(alt_px[2])).abs() <= 2
            && (i32::from(alt_px[1]) - i32::from(alt_px[2])).abs() <= 2,
        "neutral-RGB AltPalette scheme must stay neutral grey under override retint: {alt_px:?}"
    );

    // 3. SE border cell: a lamp centered on the last cell (31, 31) must remain
    //    smoothly lit all the way to the SE edge without dropping to zero in the last sub-texel.
    let border_lamp = PointLight {
        center_x: 31 * LEPTONS_PER_CELL_I32 + 128,
        center_y: 31 * LEPTONS_PER_CELL_I32 + 128,
        radius_leptons: 1024,
        intensity: 600,
        tint: [200, 200, 200],
        active: true,
        detail: true,
    };
    let (bx, by) = absolute_leptons_to_screen(
        31 * LEPTONS_PER_CELL_I32 + 245,
        31 * LEPTONS_PER_CELL_I32 + 245,
        0,
    );
    let border_size = [64u32, 64u32];
    let border_cam = [(bx - 32.0).round(), (by - 32.0).round()];
    lightmap.sync(
        &gpu.device,
        &gpu.queue,
        [32, 32],
        [1.0; 3],
        [1.0; 3],
        false,
        2,
        || [&border_lamp],
    );
    batch.bind_smooth_lightmap(&gpu.device, Some(&lightmap));
    batch.update_camera_on_queue(
        &gpu.queue,
        border_size[0] as f32,
        border_size[1] as f32,
        border_cam[0],
        border_cam[1],
        1.0,
        DEPTH_AXIS,
    );
    let border_bg = create_solid_zdepth_bind_group(
        &gpu,
        &batch,
        64,
        64,
        [180, 180, 180, 255],
        &vec![15u8; 64 * 64],
    );
    let border_color = gpu.target(border_size, FORMAT);
    let border_depth = gpu.target(border_size, DEPTH_FORMAT);
    let bc_view = border_color.create_view(&Default::default());
    let bd_view = border_depth.create_view(&Default::default());
    let b_inst = SpriteInstance {
        position: [border_cam[0], border_cam[1]],
        size: [64.0, 64.0],
        uv_size: [1.0, 1.0],
        tint: [1.0; 3],
        palette_light: PaletteLight::new([1000; 3], 27, 350, false)
            .with_smooth(0, SMOOTH_MODE_LIFT),
        alpha: 1.0,
        depth: 0.5,
        z_adjust: -30.0,
        ..Default::default()
    };
    let b_buf = upload_instances(&gpu.device, &[b_inst]);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &bc_view,
        &bd_view,
        0xFFFF,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("SE border pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &bc_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &bd_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        batch.draw_with_buffer_zdepth(&mut pass, &border_bg, &b_buf, 1);
    }
    let read = gpu.read(&mut encoder, &border_color);
    let border_out = gpu.finish(encoder, &[read], border_size).pop().unwrap();
    let se_px = pixel_rgb(&border_out, 64, 32, 32);
    // Unlit ambient 350 on 180 = 63; with border lamp at (31.95, 31.95) it must stay brightly lit (> 120).
    assert!(
        se_px[0] > 120,
        "SE map border pixel inside last sub-texel must remain lit without abrupt zero cutoff: {se_px:?}"
    );
}
