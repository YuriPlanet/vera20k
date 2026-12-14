//! Window-space panels (the observer's statistics): filled rectangles,
//! cameo images and shadowed text in window pixels, drawn over the finished
//! frame with their own camera and buffers.

use crate::render::batch::{
    BatchRenderer, BatchTexture, CameraUniform, InstanceBufferPool, SpriteInstance,
};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;

/// A window-space panel: filled rectangles under shadowed text, in window
/// pixels.
#[derive(Default)]
pub(crate) struct OverlayPanel {
    pub quads: Vec<PanelQuad>,
    /// Images from the texture the caller passes (the cameo atlas), over
    /// the quads.
    pub images: Vec<PanelImage>,
    /// Rectangles over the images (build clocks), under the text.
    pub over_quads: Vec<PanelQuad>,
    pub texts: Vec<PanelText>,
    /// Text scale (whole pixels per font pixel).
    pub scale: f32,
}

pub(crate) struct PanelQuad {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub rgba: [f32; 4],
}

pub(crate) struct PanelImage {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub uv_origin: [f32; 2],
    pub uv_size: [f32; 2],
    pub alpha: f32,
}

pub(crate) struct PanelText {
    pub x: f32,
    pub y: f32,
    pub text: String,
    pub rgb: [f32; 3],
}

/// The GPU side of the panels: a white texture for the quads, the camera
/// and the instance buffers, made on the first panel. The observer's
/// statistics own one.
#[derive(Default)]
pub(crate) struct PanelPainter {
    inner: Option<Painter>,
}

impl PanelPainter {
    /// Drop GPU resources held on the current device (e.g. WebGL context loss
    /// recovery or leaving observer mode).
    pub(crate) fn drop_device_art(&mut self) {
        self.inner = None;
    }
}

struct Painter {
    white: BatchTexture,
    camera_buffer: wgpu::Buffer,
    camera_group: wgpu::BindGroup,
    pool: InstanceBufferPool,
    size: [u32; 2],
    depth: wgpu::TextureView,
}

pub(crate) fn encode(
    painter: &mut PanelPainter,
    gpu: &GpuContext,
    batch: &BatchRenderer,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    font: &BitFont,
    panels: &[OverlayPanel],
    images: Option<&BatchTexture>,
) {
    if panels.is_empty() {
        return;
    }
    let size = [destination.width(), destination.height()];
    let painter = painter.inner.get_or_insert_with(|| {
        let (camera_buffer, camera_group) = batch.create_ui_camera(&gpu.device());
        Painter {
            white: batch.create_texture_on_device(
                &gpu.device(),
                &gpu.queue(),
                &[255; 16],
                2,
                2,
                None,
            ),
            camera_buffer,
            camera_group,
            pool: InstanceBufferPool::new(),
            size,
            depth: gpu.create_depth_texture_of((size[0], size[1])),
        }
    });
    if painter.size != size {
        painter.depth = gpu.create_depth_texture_of((size[0], size[1]));
        painter.size = size;
    }
    let camera = CameraUniform {
        screen_size: [size[0] as f32, size[1] as f32],
        camera_pos: [0.0; 2],
        zoom: 1.0,
        world_origin_y: 0.0,
        world_height: 1.0,
        _pad: 0.0,
        native_z_origin_y: 0.0,
        native_z_pan: 0.0,
    };
    gpu.queue()
        .write_buffer(&painter.camera_buffer, 0, bytemuck::bytes_of(&camera));

    // One instance list; ranges paint in order (passthrough: depth Always).
    let solid = |q: &PanelQuad| SpriteInstance {
        position: [q.x, q.y],
        size: [q.w, q.h],
        uv_origin: [0.25, 0.25],
        uv_size: [0.5, 0.5],
        tint: [q.rgba[0], q.rgba[1], q.rgba[2]],
        alpha: q.rgba[3],
        ..Default::default()
    };
    #[derive(Clone, Copy)]
    enum Tex {
        White,
        Images,
        Font,
    }
    let mut instances: Vec<SpriteInstance> = Vec::new();
    let mut ranges: Vec<(Tex, u32, u32)> = Vec::new();
    let mut push = |tex: Tex, list: Vec<SpriteInstance>, instances: &mut Vec<SpriteInstance>| {
        if !list.is_empty() {
            ranges.push((tex, instances.len() as u32, list.len() as u32));
            instances.extend(list);
        }
    };
    for panel in panels {
        push(
            Tex::White,
            panel.quads.iter().map(solid).collect(),
            &mut instances,
        );
        if images.is_some() {
            push(
                Tex::Images,
                panel
                    .images
                    .iter()
                    .map(|i| SpriteInstance {
                        position: [i.x, i.y],
                        size: [i.w, i.h],
                        uv_origin: i.uv_origin,
                        uv_size: i.uv_size,
                        tint: [1.0; 3],
                        alpha: i.alpha,
                        ..Default::default()
                    })
                    .collect(),
                &mut instances,
            );
        }
        push(
            Tex::White,
            panel.over_quads.iter().map(solid).collect(),
            &mut instances,
        );
        let shadow = panel.scale.max(1.0);
        let mut glyphs = Vec::new();
        for t in &panel.texts {
            glyphs.extend(font.build_text(
                &t.text,
                t.x + shadow,
                t.y + shadow,
                panel.scale,
                0.0,
                [0.0; 3],
                [0.0; 2],
            ));
            glyphs.extend(font.build_text(&t.text, t.x, t.y, panel.scale, 0.0, t.rgb, [0.0; 2]));
        }
        push(Tex::Font, glyphs, &mut instances);
    }
    if instances.is_empty() {
        return;
    }
    painter.pool.upload(gpu, "observer_panels", &instances);
    let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
    let Painter {
        pool,
        depth,
        white,
        camera_group,
        ..
    } = painter;
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Observer panels"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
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
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    if let Some((buffer, _)) = pool.get("observer_panels") {
        for (tex, start, count) in ranges {
            let texture = match tex {
                Tex::White => &*white,
                Tex::Images => images.expect("images range only with a texture"),
                Tex::Font => font.atlas(),
            };
            batch.draw_passthrough_range_bound(
                &mut pass,
                texture,
                buffer,
                camera_group,
                start,
                count,
            );
        }
    }
}
