//! Window-pixel UI pass (`WindowUi`): dedicated screen-space camera and
//! retained draw records for screenshot replay.

use crate::app::renderer_state::RendererState;
use crate::render::batch::{BatchRenderer, BatchTexture, CameraUniform};
use crate::render::shell_text::ScissorRect;

/// The window passes' camera and this frame's draws there.
pub(crate) struct WindowUi {
    camera_buffer: wgpu::Buffer,
    camera: wgpu::BindGroup,
    /// The Surrender box's text, laid out for the window.
    surrender_texts: SurrenderTexts,
    /// This frame's draws but the cursor's, which each window pass hands
    /// back when it ends ([`WindowUi::keep`]).
    drawn: Vec<WindowDraw>,
}

/// The Surrender box's text for the window: each run's clip and buffer.
pub(crate) type SurrenderTexts = Vec<(ScissorRect, Option<(wgpu::Buffer, u32)>)>;

/// A draw in the window, kept for the screenshot key's copy.
struct WindowDraw {
    texture: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    count: u32,
    scissor: [u32; 4],
}

impl WindowUi {
    pub(crate) fn new(device: &wgpu::Device, batch: &BatchRenderer) -> Self {
        let (camera_buffer, camera) = batch.create_ui_camera(device);
        Self {
            camera_buffer,
            camera,
            surrender_texts: Vec::new(),
            drawn: Vec::new(),
        }
    }

    /// Forget the previous frame's draws.
    pub(crate) fn begin_frame(&mut self) {
        self.surrender_texts.clear();
        self.drawn.clear();
    }

    /// The Surrender box's text, laid out for the window, to draw after the
    /// zoom (`presentation::window_ui::draw_battlefield`).
    pub(crate) fn set_surrender_texts(&mut self, texts: SurrenderTexts) {
        self.surrender_texts = texts;
    }

    pub(crate) fn surrender_texts(&self) -> &SurrenderTexts {
        &self.surrender_texts
    }

    /// Whether this frame drew here what a screenshot's copy of the frame
    /// lacks.
    pub(crate) fn drew_text(&self) -> bool {
        !self.drawn.is_empty()
    }

    /// A pass over the window `view`, after everything drawn there, its
    /// camera at the window's pixels.
    pub(crate) fn begin_pass<'a>(
        &'a self,
        renderer: &'a RendererState,
        encoder: &'a mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) -> WindowPass<'a> {
        let gpu = &renderer.gpu;
        let window = (gpu.config().width, gpu.config().height);
        let camera = CameraUniform {
            screen_size: [window.0 as f32, window.1 as f32],
            camera_pos: [0.0; 2],
            zoom: 1.0,
            world_origin_y: 0.0,
            world_height: 1.0,
            _pad: 0.0,
            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
        };
        gpu.queue()
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Window UI"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: renderer.depth_target.surface_view(),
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
        WindowPass {
            pass,
            camera: &self.camera,
            batch: &renderer.batch_renderer,
            window,
            drawn: Vec::new(),
        }
    }

    /// Keep an ended pass's draws for the screenshot key's copy.
    pub(crate) fn keep(&mut self, draws: WindowDraws) {
        self.drawn.extend(draws.0);
    }

    /// This frame's draws but the cursor's, over `target`, a screenshot's
    /// window-sized copy of the previous frame: the frame the player saw,
    /// this frame's text on it.
    pub(crate) fn draw_screenshot_text(
        &self,
        renderer: &RendererState,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
    ) {
        let view = target.create_view(&Default::default());
        let mut pass = self.begin_pass(renderer, encoder, &view);
        for draw in &self.drawn {
            pass.draw_group(&draw.texture, &draw.buffer, draw.count, draw.scissor);
        }
    }
}

/// A render pass over the window ([`WindowUi::begin_pass`]).
pub(crate) struct WindowPass<'a> {
    pass: wgpu::RenderPass<'a>,
    camera: &'a wgpu::BindGroup,
    batch: &'a BatchRenderer,
    window: (u32, u32),
    /// The draws a screenshot takes, handed back by [`WindowPass::end`].
    drawn: Vec<WindowDraw>,
}

/// An ended window pass's draws, for [`WindowUi::keep`].
pub(crate) struct WindowDraws(Vec<WindowDraw>);

impl WindowPass<'_> {
    /// `count` sprites of `buffer`, from `texture`, within `scissor` in
    /// window pixels; a screenshot takes them too.
    pub(crate) fn draw(
        &mut self,
        texture: &BatchTexture,
        buffer: &wgpu::Buffer,
        count: u32,
        scissor: ScissorRect,
    ) {
        let Some(scissor) = self.cut(scissor).filter(|_| count > 0) else {
            return;
        };
        self.draw_group(&texture.bind_group, buffer, count, scissor);
        self.drawn.push(WindowDraw {
            texture: texture.bind_group.clone(),
            buffer: buffer.clone(),
            count,
            scissor,
        });
    }

    /// The software cursor within `scissor`, the frame it points in, which
    /// a screenshot leaves out.
    pub(crate) fn draw_cursor(
        &mut self,
        texture: &BatchTexture,
        buffer: &wgpu::Buffer,
        count: u32,
        scissor: ScissorRect,
    ) {
        if let Some(scissor) = self.cut(scissor) {
            self.draw_group(&texture.bind_group, buffer, count, scissor);
        }
    }

    /// End the pass, handing back the draws a screenshot takes.
    pub(crate) fn end(self) -> WindowDraws {
        WindowDraws(self.drawn)
    }

    /// `rect` cut to the window; `None` when nothing of it is left.
    fn cut(&self, rect: ScissorRect) -> Option<[u32; 4]> {
        let (width, height) = self.window;
        let rect = rect.within(width, height)?;
        Some([rect.x, rect.y, rect.w, rect.h])
    }

    fn draw_group(
        &mut self,
        texture: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        count: u32,
        [x, y, w, h]: [u32; 4],
    ) {
        self.pass.set_scissor_rect(x, y, w, h);
        self.batch
            .draw_passthrough_group(&mut self.pass, texture, buffer, self.camera, 0..count);
    }
}
