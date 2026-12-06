//! The client modules' picture files read back from the production
//! pipelines (`BatchRenderer::draw_ui_encoded`, `render::ui_pictures`): a
//! partly covered pixel blends on the stored bytes, as an image editor's
//! normal layer does, and a picture enlarged between whole scales keeps its
//! pixels' widths.

use super::batch::{BatchRenderer, DepthAxis, SpriteInstance};
use super::frame_readback::PendingTextureReadback;
use crate::render::gpu::block_on;
use std::time::Duration;
use wgpu::util::DeviceExt;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
/// The stored grey the target starts as.
const GREY: u8 = 128;

struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    batch: BatchRenderer,
}

impl Renderer {
    fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("this test requires a wgpu adapter");
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        let batch = BatchRenderer::new_with_device(&device, &queue, FORMAT);
        Self {
            device,
            queue,
            batch,
        }
    }

    /// `page`'s straight RGBA drawn by `quad` through the encoded view of a
    /// `window`-sized sRGB target stored as [`GREY`]; the stored RGBA.
    fn draw(
        &self,
        page: &[[u8; 4]],
        page_size: [u32; 2],
        quad: SpriteInstance,
        window: [u32; 2],
        picture: bool,
    ) -> Vec<[u8; 4]> {
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            #[cfg(not(target_os = "horizon"))]
            texture_binding_view_dimension: None,
            label: None,
            size: wgpu::Extent3d {
                width: window[0],
                height: window[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[FORMAT.remove_srgb_suffix()],
        });
        let encoded = color.create_view(&wgpu::TextureViewDescriptor {
            format: Some(FORMAT.remove_srgb_suffix()),
            ..Default::default()
        });
        let texture = self.batch.create_texture_on_device(
            &self.device,
            &self.queue,
            page.as_flattened(),
            page_size[0],
            page_size[1],
            None,
        );
        let buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::bytes_of(&quad),
                usage: wgpu::BufferUsages::VERTEX,
            });
        self.batch.update_camera_on_queue(
            &self.queue,
            window[0] as f32,
            window[1] as f32,
            0.0,
            0.0,
            1.0,
            DepthAxis::NONE,
        );
        let grey = f64::from(GREY) / 255.0;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &encoded,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: grey,
                        g: grey,
                        b: grey,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        assert!(self.batch.draws_ui_encoded());
        self.batch
            .draw_ui_encoded(&mut pass, &texture, &buffer, 0..1, picture);
        drop(pass);
        let readback = PendingTextureReadback::encode(
            &self.device,
            &mut encoder,
            &color,
            FORMAT,
            window[0],
            window[1],
        )
        .unwrap();
        let submission = self.queue.submit([encoder.finish()]);
        readback
            .finish(&self.device, submission, Duration::from_secs(20))
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[2], p[1], p[0], p[3]])
            .collect()
    }
}

fn quad(size: [f32; 2], uv_size: [f32; 2]) -> SpriteInstance {
    SpriteInstance {
        size,
        uv_size,
        tint: [1.0; 3],
        alpha: 1.0,
        ..Default::default()
    }
}

/// `over` drawn on `under` as an editor's normal layer: each stored byte
/// weighed by the alpha, on the bytes themselves.
fn editor_blend(over: [u8; 4], under: u8) -> [u8; 3] {
    let alpha = f32::from(over[3]) / 255.0;
    std::array::from_fn(|channel| {
        (f32::from(over[channel]) * alpha + f32::from(under) * (1.0 - alpha)).round() as u8
    })
}

fn close(actual: [u8; 4], expected: [u8; 3]) -> bool {
    (0..3).all(|channel| actual[channel].abs_diff(expected[channel]) <= 1)
}

/// A picture file at its own size stores its opaque pixels as they are and
/// blends its partly covered ones on the stored bytes; both pipelines
/// agree.
#[test]
#[ignore = "requires a wgpu adapter"]
fn a_picture_file_blends_as_its_editor_shows_it() {
    let renderer = Renderer::new();
    let page = [
        [255, 0, 0, 128],
        [0, 0, 255, 255],
        [40, 200, 90, 64],
        [0, 0, 0, 0],
    ];
    for picture in [true, false] {
        let drawn = renderer.draw(&page, [4, 1], quad([4.0, 1.0], [1.0, 1.0]), [4, 1], picture);
        let expected = [
            editor_blend(page[0], GREY),
            [0, 0, 255],
            editor_blend(page[2], GREY),
            [GREY; 3],
        ];
        for (at, (actual, expected)) in drawn.iter().zip(expected).enumerate() {
            assert!(
                close(*actual, expected),
                "pixel {at} (picture {picture}): {actual:?}, not {expected:?}"
            );
        }
    }
}

/// Two picture pixels enlarged to three target pixels (150%): the outer
/// ones keep their colours and the middle one takes half of each, where
/// nearest sampling would widen one of them.
#[test]
#[ignore = "requires a wgpu adapter"]
fn a_picture_between_whole_scales_keeps_its_pixels_widths() {
    let renderer = Renderer::new();
    let page = [[255, 255, 255, 255], [0, 0, 0, 255]];
    let drawn = renderer.draw(&page, [2, 1], quad([3.0, 1.0], [1.0, 1.0]), [3, 1], true);
    let halves = 255.0_f32 / 2.0;
    let expected = [[255; 3], [halves.round() as u8; 3], [0; 3]];
    for (at, (actual, expected)) in drawn.iter().zip(expected).enumerate() {
        assert!(
            close(*actual, expected),
            "pixel {at}: {actual:?}, not {expected:?}"
        );
    }
    // At twice its size each picture pixel is two target pixels exactly.
    let drawn = renderer.draw(&page, [2, 1], quad([4.0, 1.0], [1.0, 1.0]), [4, 1], true);
    let colours: Vec<u8> = drawn.iter().map(|pixel| pixel[0]).collect();
    assert_eq!(colours, [255, 255, 0, 0]);
}
