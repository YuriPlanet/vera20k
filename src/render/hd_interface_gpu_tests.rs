//! The HD twins of the interface's pages through the production pipeline
//! (docs/en/hd-art.md "HD interface"). VERA-only: no original pixels to match.

use super::batch::{BatchRenderer, PageArt, SpriteInstance};
use super::terrain_draw_gpu_tests::{Gpu, camera, clear, extent, sprite};
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
const TARGET: [u32; 2] = [96, 80];
/// The page, and its twin at 1.8x as a window 1080 pixels high has it.
const PAGE: [u32; 2] = [40, 30];
const TWIN: [u32; 2] = [72, 54];

/// A twin whose every texel tells its place, a column of it clear.
fn texel(x: u32, y: u32) -> [u8; 4] {
    let alpha = if x == 50 { 0 } else { 255 };
    [
        (x * 3) as u8,
        (y * 4) as u8,
        ((x * 7 + y * 13) % 200) as u8,
        alpha,
    ]
}

fn edge(at: u32) -> u32 {
    (at as f32 * 1.8).round() as u32
}

/// The pixels `instances`, drawn from the twin over black, leave: RGB.
fn drawn(instances: &[SpriteInstance]) -> impl Fn(u32, u32) -> [u8; 3] + use<> {
    let gpu = Gpu::new();
    let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
    batch.write_camera(&gpu.queue, camera(TARGET));
    let page = batch.create_texture_on_device(
        &gpu.device,
        &gpu.queue,
        &[255; (PAGE[0] * PAGE[1] * 4) as usize],
        PAGE[0],
        PAGE[1],
        None,
    );
    let texels: Vec<u8> = (0..TWIN[0] * TWIN[1])
        .flat_map(|at| texel(at % TWIN[0], at / TWIN[0]))
        .collect();
    let twin = gpu
        .device
        .create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("HD interface test twin"),
                size: extent(TWIN),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &texels,
        )
        .create_view(&Default::default());
    let art = PageArt::twin(batch.create_hd_interface_binding(&gpu.device, &twin, &page.view));
    let color = gpu.target(TARGET, FORMAT);
    let depth = gpu.target(TARGET, wgpu::TextureFormat::Depth32Float);
    let views = [&color, &depth].map(|target| target.create_view(&Default::default()));
    let buffer = gpu
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("HD interface test instances"),
            contents: bytemuck::cast_slice(instances),
            usage: wgpu::BufferUsages::VERTEX,
        });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    clear(
        &mut encoder,
        &views[0],
        &views[1],
        65535,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("HD interface test"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &views[0],
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &views[1],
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
        let count = instances.len() as u32;
        let (_, camera) = batch.create_ui_camera(&gpu.device);
        batch.draw_page_art(&mut pass, &art, &buffer, &camera, 0..count);
    }
    let reads = [gpu.read(&mut encoder, &color)];
    let pixels = gpu.finish(encoder, &reads, TARGET).remove(0);
    move |x, y| {
        let at = ((y * TARGET[0] + x) * 4) as usize;
        [pixels[at + 2], pixels[at + 1], pixels[at]]
    }
}

/// The quad at `at` showing the page's `[x, y, width, height]` in `size`.
fn quad(at: [u32; 2], size: [u32; 2], [x, y, width, height]: [u32; 4]) -> SpriteInstance {
    let whole = PAGE.map(|side| side as f32);
    SpriteInstance {
        uv_origin: [x as f32 / whole[0], y as f32 / whole[1]],
        uv_size: [width as f32 / whole[0], height as f32 / whole[1]],
        palette_light: Default::default(),
        ..sprite(at.map(|v| v as f32), size.map(|v| v as f32), 0.0)
    }
}

fn near(pixel: [u8; 3], expected: [f32; 3], told: &str) {
    for (got, want) in pixel.into_iter().zip(expected) {
        assert!(
            (f32::from(got) - want).abs() <= 1.6,
            "{told}: {pixel:?} {expected:?}"
        );
    }
}

/// A picture drawn at the menus' scale shows its twin texel for pixel, and
/// nothing of the picture beside it on the page.
#[test]
#[ignore = "requires a GPU; the HD interface's pipeline"]
fn a_twin_drawn_at_its_scale_is_one_texel_a_pixel() {
    let part = [3u32, 7, 18, 13];
    let low = [edge(part[0]), edge(part[1])];
    let size = [
        edge(part[0] + part[2]) - low[0],
        edge(part[1] + part[3]) - low[1],
    ];
    let pixel = drawn(&[quad([5, 4], size, part)]);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let texel = texel(low[0] + x, low[1] + y);
            let expected = [texel[0], texel[1], texel[2]].map(f32::from);
            near(pixel(5 + x, 4 + y), expected, &format!("{x}, {y}"));
        }
    }
    assert_eq!(pixel(4, 4), [0; 3], "the quad ends where it was put");
}

/// Shrunk to half its texels a picture is their mean, each weighed by its
/// coverage: a clear column gives its neighbours' colour, not black.
#[test]
#[ignore = "requires a GPU; the HD interface's pipeline"]
fn a_shrunk_twin_is_the_mean_of_its_texels() {
    let part = [20u32, 5, 20, 20];
    let pixel = drawn(&[quad([0, 0], [18, 18], part)]);
    for y in 0..18 {
        for x in 0..18 {
            let mut sum = [0.0f32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let texel = texel(36 + 2 * x + dx, 9 + 2 * y + dy).map(f32::from);
                for channel in 0..3 {
                    sum[channel] += texel[channel] * texel[3] / 255.0;
                }
                sum[3] += texel[3] / 255.0;
            }
            if sum[3] < 4.0 {
                // Half covered: over black in linear light, darker than half.
                assert!(pixel(x, y)[1] > 0 || y == 0, "{x}, {y}");
                continue;
            }
            near(
                pixel(x, y),
                [0, 1, 2].map(|c| sum[c] / 4.0),
                &format!("{x}, {y}"),
            );
        }
    }
}
