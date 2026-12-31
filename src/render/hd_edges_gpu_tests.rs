//! HD art's soft edges through the production blitters (docs/en/hd-art.md
//! "Outlines and shadows"). VERA-only: no original pixels to match.

use super::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use super::draw_state::{FX_EDGE, FX_SHADOW};
use super::hd_outline::{HdFrame, compose};
use super::tactical_draw_plan::RenderZPolicy;
use super::terrain_draw::{DestinationEditCommand, TerrainDrawRenderer, TerrainPiece};
use super::terrain_draw_gpu_tests::{Gpu, camera, clear, encoded, extent, sprite};
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
/// 1x pixels per side of the frame, which is its whole HD page.
const SIDE: u32 = 24;
const SIZE: [u32; 2] = [40, 32];

/// A plane of twice a page's sides.
fn plane(gpu: &Gpu, format: wgpu::TextureFormat, bytes: &[u8]) -> wgpu::TextureView {
    texture(gpu, [SIDE * 2; 2], format, bytes)
}

fn texture(
    gpu: &Gpu,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    bytes: &[u8],
) -> wgpu::TextureView {
    gpu.device
        .create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("HD edge test plane"),
                size: extent(size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytes,
        )
        .create_view(&Default::default())
}

/// A page holding `frame` alone, whose index 1 is `colour`; without a colour,
/// a page of shadows.
fn hd_page(
    gpu: &Gpu,
    batch: &BatchRenderer,
    frame: &HdFrame,
    colour: Option<[u8; 4]>,
) -> BatchTexture {
    let mut row = [0u8; 1024];
    row[4..8].copy_from_slice(&colour.unwrap_or_default());
    let palette = texture(gpu, [256, 1], wgpu::TextureFormat::Rgba8Unorm, &row);
    let indices = colour.map(|_| plane(gpu, wgpu::TextureFormat::R8Uint, &frame.indices));
    let twin = if colour.is_some() {
        plane(gpu, wgpu::TextureFormat::Rgba8Unorm, &frame.texels)
    } else {
        let covers: Vec<u8> = frame.texels.chunks_exact(4).map(|texel| texel[3]).collect();
        plane(gpu, wgpu::TextureFormat::R8Unorm, &covers)
    };
    let source_indices = indices.as_ref().unwrap_or(batch.lone_index()).clone();
    BatchTexture {
        bind_group: batch.create_shp_hd_binding(&gpu.device, &palette, indices.as_ref(), &twin),
        view: source_indices.clone(),
        source_indices,
        width: SIDE,
        height: SIDE,
        own_cover: false,
        hd: None,
    }
}

/// A frame of index 1 with a slope, a hole and a line one pixel wide.
fn frame() -> HdFrame {
    let inside = |x: u32, y: u32| {
        let slope = 3 * x + 2 * y < 60 && x > 1 && y > 1;
        let hole = (6..9).contains(&x) && (6..10).contains(&y);
        (slope && !hole) || (x == 20 && y > 2)
    };
    let indices: Vec<u8> = (0..SIDE * SIDE)
        .map(|at| u8::from(inside(at % SIDE, at / SIDE)))
        .collect();
    compose(&indices, [SIDE; 2], None, &[128; 1024])
}

/// How much of the target pixel `x`, `y` at 100% the frame drawn at `at` covers.
fn cover(frame: &HdFrame, at: [i32; 2], x: i32, y: i32) -> f32 {
    let (x, y) = (x - at[0], y - at[1]);
    let side = SIDE as i32;
    if !(0..side).contains(&x) || !(0..side).contains(&y) {
        return 0.0;
    }
    let corner = (y * 4 * side + 2 * x) as usize;
    [0, 1, 2 * SIDE as usize, 2 * SIDE as usize + 1]
        .iter()
        .map(|texel| f32::from(frame.texels[(corner + texel) * 4 + 3]) / 255.0)
        .sum::<f32>()
        / 4.0
}

struct Scene {
    gpu: Gpu,
    batch: BatchRenderer,
    color: wgpu::Texture,
    depth: wgpu::Texture,
}

impl Scene {
    fn new() -> Self {
        let gpu = Gpu::new();
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
        batch.write_camera(&gpu.queue, camera(SIZE));
        batch.set_hd_edges(&gpu.queue, true);
        let color = gpu.target(SIZE, FORMAT);
        let depth = gpu.target(SIZE, wgpu::TextureFormat::Depth32Float);
        Self {
            gpu,
            batch,
            color,
            depth,
        }
    }

    /// Draw `instances` over white with `draw` and read the pixels back.
    fn draw(
        &self,
        instances: &[SpriteInstance],
        draw: impl FnOnce(&mut wgpu::CommandEncoder, &[wgpu::TextureView; 2], &wgpu::Buffer),
    ) -> Vec<u8> {
        let views = [&self.color, &self.depth].map(|t| t.create_view(&Default::default()));
        let buffer = self
            .gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("HD edge test instances"),
                contents: bytemuck::cast_slice(instances),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        clear(
            &mut encoder,
            &views[0],
            &views[1],
            65535,
            wgpu::LoadOp::Clear(wgpu::Color::WHITE),
        );
        draw(&mut encoder, &views, &buffer);
        let reads = [self.gpu.read(&mut encoder, &self.color)];
        self.gpu.finish(encoder, &reads, SIZE).remove(0)
    }
}

/// Two shadows run into each other. Whichever draws first, a pixel either
/// covers half of is as dark as a shadow leaves it: the soft edge of the nearer
/// one, drawn first, neither keeps out the other nor darkens it twice.
#[test]
#[ignore = "requires a GPU; soft shadow edges through the depth-tested interval"]
fn a_soft_shadow_edge_leaves_no_line_beside_another_shadow() {
    let scene = Scene::new();
    let mut terrain =
        TerrainDrawRenderer::new(&scene.gpu.device, &scene.gpu.queue, FORMAT, &scene.batch);
    let depth_view = scene.depth.create_view(&Default::default());
    terrain.prepare(
        &scene.gpu.device,
        &scene.color,
        &depth_view,
        scene.batch.camera_uniform(),
    );
    let frame = frame();
    // Shadows have pages of their own; the pack may have a picture of one.
    let pages = [None, Some([90, 90, 90, 255])]
        .map(|colour| hd_page(&scene.gpu, &scene.batch, &frame, colour));
    let places = [[2i32, 3i32], [11, 6]];
    let instances: Vec<SpriteInstance> = [-8.0, -2.0]
        .iter()
        .zip(places)
        .map(|(&z_adjust, [x, y])| SpriteInstance {
            source_palette: 1,
            ..sprite([x as f32, y as f32], [SIDE as f32; 2], z_adjust)
        })
        .collect();
    let half = encoded(0xffff >> 1 & 0x7bef, FORMAT);
    let quarter = encoded(0x7bef >> 1 & 0x7bef, FORMAT);
    for (page, order) in pages
        .iter()
        .flat_map(|page| [(page, [0u32, 1]), (page, [1, 0])])
    {
        let pixels = scene.draw(&instances, |encoder, views, buffer| {
            terrain.draw_span(
                encoder,
                &views[0],
                &views[1],
                &scene.batch,
                |_| Some(page),
                buffer,
                &instances,
                order.map(|index| DestinationEditCommand {
                    index,
                    piece: TerrainPiece::Shadow,
                    render_z: RenderZPolicy::ReadWrite,
                    atlas_slot: 0,
                }),
                [0, 0, SIZE[0], SIZE[1]],
            );
        });
        let mut soft = 0;
        for y in 0..SIZE[1] as i32 {
            for x in 0..SIZE[0] as i32 {
                let at = (y as usize * SIZE[0] as usize + x as usize) * 4;
                let pixel: [u8; 4] = pixels[at..at + 4].try_into().unwrap();
                let covers = places.map(|place| cover(&frame, place, x, y));
                let whole = covers.map(|cover| cover >= 0.5);
                let expected = match whole {
                    // The far one drawn first: the near one darkens it again.
                    [true, true] if order == [1, 0] => Some(quarter),
                    [true, _] | [_, true] => Some(half),
                    _ if covers.iter().all(|&cover| cover < 0.02) => Some([255; 4]),
                    _ => None,
                };
                match expected {
                    Some(expected) => assert_eq!(pixel, expected, "{x},{y} {order:?} {covers:?}"),
                    None => {
                        soft += 1;
                        assert!(
                            pixel[0] >= half[0] && pixel[0] <= 255,
                            "{x},{y} {order:?} {covers:?}: {pixel:?}"
                        );
                    }
                }
            }
        }
        assert!(soft > 20, "the slopes have soft pixels: {soft}");
    }
}

/// A body that stores its Z draws whole where it covers half a pixel and not at
/// all elsewhere; its edge ([`FX_EDGE`]) then fades into what lies there. An
/// infantryman's body, which stores none, has the soft edge at once.
#[test]
#[ignore = "requires a GPU; soft body edges through the Z-tested sprites"]
fn a_body_that_stores_its_depth_gets_its_soft_edge_from_a_second_draw() {
    let scene = Scene::new();
    let frame = frame();
    let page = hd_page(&scene.gpu, &scene.batch, &frame, Some([0, 0, 0, 255]));
    let place = [5i32, 4i32];
    let body = SpriteInstance {
        source_palette: 1,
        ..sprite(place.map(|v| v as f32), [SIDE as f32; 2], -4.0)
    };
    let mut edge = body;
    edge.draw_state.fx_flags = FX_EDGE;
    let instances = [body, edge];
    let draws = |ranges: &[(u32, bool)]| {
        scene.draw(&instances, |encoder, views, buffer| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("HD edge test bodies"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &views[0],
                    resolve_target: None,
                    depth_slice: None,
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
            for &(start, write) in ranges {
                scene.batch.draw_zsprite_range(
                    &mut pass,
                    &page,
                    scene.batch.default_zshape_bind_group(),
                    buffer,
                    start,
                    1,
                    write,
                );
            }
        })
    };
    let [stored, edged, infantry] =
        [&[(0, true)][..], &[(0, true), (1, false)], &[(0, false)]].map(draws);
    // White under a black body: what is left is what the body leaves clear.
    let clear = |pixels: &[u8], at: usize| {
        let encoded = f32::from(pixels[at * 4]) / 255.0;
        if encoded <= 0.04045 {
            encoded / 12.92
        } else {
            ((encoded + 0.055) / 1.055).powf(2.4)
        }
    };
    for y in 0..SIZE[1] as i32 {
        for x in 0..SIZE[0] as i32 {
            let at = y as usize * SIZE[0] as usize + x as usize;
            let cover = cover(&frame, place, x, y);
            let whole = if cover >= 0.5 { 0.0 } else { 1.0 };
            assert_eq!(clear(&stored, at), whole, "{x},{y}: cover {cover}");
            let past = if cover < 0.03 { 0.0 } else { 2.0 * cover };
            let expected = [
                (&edged, (1.0 - past).max(0.0)),
                (&infantry, if cover < 0.03 { 1.0 } else { 1.0 - cover }),
            ];
            for (pixels, expected) in expected {
                let left = clear(pixels, at);
                assert!(
                    (left - expected).abs() < 0.01,
                    "{x},{y}: cover {cover}, left {left}, expected {expected}"
                );
            }
        }
    }
}

/// Above 100% zoom a vehicle's smooth shadow follows its double-resolution
/// stencil, which here ends half a pixel past the 1x one. A page without one,
/// or too short to hold this one, draws the 1x stencil.
#[test]
#[ignore = "requires a GPU; the voxel blitter's smooth shadows"]
fn a_smooth_voxel_shadow_follows_the_finer_stencil() {
    let scene = Scene::new();
    let mut zoomed = scene.batch.camera_uniform();
    zoomed.zoom = 2.0;
    scene.batch.write_camera(&scene.gpu.queue, zoomed);
    let (gpu, batch) = (&scene.gpu, &scene.batch);
    let stencil = |side: u32, rows: u32, end: u32| -> Vec<u8> {
        (0..side * rows)
            .map(|at| u8::from(at % side < end))
            .collect()
    };
    let page = |hd_rows: Option<u32>| {
        let mut page = batch.create_unit_atlas_texture_on_device(
            &gpu.device,
            &gpu.queue,
            16,
            16,
            &stencil(16, 16, 8),
        );
        if let Some(rows) = hd_rows {
            let pixels = stencil(32, rows, 17);
            let hd = texture(gpu, [32, rows], wgpu::TextureFormat::R8Uint, &pixels);
            batch.bind_unit_atlas_hd(&gpu.device, &mut page, &hd);
        }
        page
    };
    let colours = texture(gpu, [256, 1], wgpu::TextureFormat::Rgba8Unorm, &[0; 1024]);
    let ramps = texture(gpu, [16, 1], wgpu::TextureFormat::Rgba8Unorm, &[0; 64]);
    let palette = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("HD edge test voxel palette"),
        layout: batch.voxel_palette_bind_group_layout(),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&colours),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&ramps),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(
                    &gpu.device.create_sampler(&Default::default()),
                ),
            },
        ],
    });
    let mut shadow = sprite([0.0; 2], [16.0; 2], -4.0);
    shadow.draw_state.fx_flags = FX_SHADOW;
    let [native, fine, short] = [None, Some(32), Some(16)].map(page).map(|page| {
        let pixels = scene.draw(&[shadow], |encoder, views, buffer| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("HD edge test shadow"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &views[0],
                    resolve_target: None,
                    depth_slice: None,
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
            batch.draw_voxel_sprites_range(
                &mut pass,
                &page,
                &palette,
                buffer,
                0,
                1,
                RenderZPolicy::ReadOnly,
            );
        });
        // Clear of the rect's own top and bottom edges.
        let row = 14 * SIZE[0] as usize;
        [8, 16, 20].map(|x| pixels[(row + x) * 4])
    });
    let [dark, edge, clear] = native;
    assert!(dark < edge && edge < clear, "{native:?}");
    assert_eq!(clear, 255);
    assert_eq!(fine, [dark, dark, clear], "the finer stencil ends at 17");
    assert_eq!(short, native);
}
