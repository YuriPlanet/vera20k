//! Shared paint helpers for the front-end shell renderers: CSF caption
//! lookup, the owner-draw button label clip, the software cursor sprite and
//! one RGB565-presented composition pass.

use crate::app::renderer_state::RendererState;
use crate::render::batch::{BatchTexture, SpriteInstance};
use crate::render::shell_surface_present::SurfaceEffects;
use crate::render::shell_text::ShellTextDraw;
use crate::ui::shell::geom::RectPx;

/// Native owner-draw button label clip: unpressed `(x, y+1, w-2, h-1)`,
/// pressed `(x+2, y+5, w-4, h-5)`.
pub fn owner_draw_button_label_rect(rect: RectPx, pressed: bool) -> RectPx {
    let (dx, dy) = if pressed { (2, 5) } else { (0, 1) };
    RectPx::new(
        rect.x + dx,
        rect.y + dy,
        (rect.w - 2 - dx).max(0),
        (rect.h - dy).max(0),
    )
}

/// Sprites that share one texture.
pub struct TexturedDraw<'a> {
    pub texture: &'a BatchTexture,
    pub instances: Vec<SpriteInstance>,
}

/// One shell composition: textured sprite batches in order, then clipped
/// text, then the optional cursor, presented through the RGB565 presenter
/// with the optional 16-bit surface effects.
#[derive(Default)]
pub struct ShellComposition<'a> {
    pub draws: &'a [TexturedDraw<'a>],
    pub text: &'a [ShellTextDraw],
    pub cursor: Option<(&'a BatchTexture, SpriteInstance)>,
    pub effects: Option<SurfaceEffects>,
    /// `draws` go through VERA's online client's smoothing
    /// ([`crate::render::batch::BatchRenderer::draw_chrome`]).
    pub smooth_art: bool,
}

/// Encode `composition` into the shell source surface and present it to
/// `destination`.
pub fn encode_shell_pass(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    label: &str,
    composition: ShellComposition<'_>,
) {
    encode_composition(
        renderer,
        encoder,
        destination,
        label,
        composition,
        wgpu::LoadOp::Clear(crate::app::types::CLEAR_COLOR),
        None,
    );
}

/// Draw an open combo above the page's text in the same pass. The chrome
/// and font pipelines paint in submission order, including under the cursor.
pub fn encode_shell_pass_with_popup(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    label: &str,
    composition: ShellComposition<'_>,
    popup: TexturedDraw<'_>,
    popup_text: &[ShellTextDraw],
) {
    encode_composition(
        renderer,
        encoder,
        destination,
        label,
        composition,
        wgpu::LoadOp::Clear(crate::app::types::CLEAR_COLOR),
        Some((popup, popup_text)),
    );
}

/// Encode `composition` over what the shell source surface already holds and
/// present the result to `destination`.
pub fn encode_shell_pass_over_page(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    label: &str,
    composition: ShellComposition<'_>,
) {
    encode_composition(
        renderer,
        encoder,
        destination,
        label,
        composition,
        wgpu::LoadOp::Load,
        None,
    );
}

fn encode_composition(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    label: &str,
    composition: ShellComposition<'_>,
    color_load: wgpu::LoadOp<wgpu::Color>,
    popup: Option<(TexturedDraw<'_>, &[ShellTextDraw])>,
) {
    let ShellComposition {
        draws,
        text,
        cursor,
        effects,
        smooth_art,
    } = composition;
    let gpu = &renderer.gpu;
    let batch = &renderer.batch_renderer;
    batch.update_camera(
        gpu,
        gpu.config().width as f32,
        gpu.config().height as f32,
        0.0,
        0.0,
        1.0,
        crate::render::batch::DepthAxis::NONE,
    );
    let buffers: Vec<_> = draws
        .iter()
        .map(|draw| batch.create_instance_buffer(gpu, &draw.instances))
        .collect();
    let buffer_text = |text: &[ShellTextDraw]| -> Vec<_> {
        text.iter()
            .map(|draw| batch.create_instance_buffer(gpu, &draw.instances))
            .collect()
    };
    let text_buffers = buffer_text(text);
    let popup = popup.map(|(draw, labels)| {
        let sprites = batch.create_instance_buffer(gpu, &draw.instances);
        (draw.texture, sprites, labels, buffer_text(labels))
    });
    let cursor_buffer = cursor.as_ref().and_then(|(_, instance)| {
        batch.create_instance_buffer(gpu, std::slice::from_ref(instance))
    });
    let color = renderer.shell_surface_presenter.source_render_view();
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: color_load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: renderer.depth_target.surface_view(),
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    for (draw, buffer) in draws.iter().zip(&buffers) {
        if let Some((buffer, count)) = buffer.as_ref() {
            batch.draw_chrome(&mut pass, draw.texture, buffer, *count, smooth_art);
        }
    }
    crate::render::shell_text::draw_clipped(
        &mut pass,
        batch,
        renderer.bit_font.atlas(),
        text,
        &text_buffers,
        (gpu.config().width, gpu.config().height),
    );
    if let Some((texture, sprites, labels, buffers)) = &popup {
        // Clipped text leaves the final label's scissor on the render pass.
        let (w, h) = (gpu.config().width, gpu.config().height);
        pass.set_scissor_rect(0, 0, w, h);
        if let Some((buffer, count)) = sprites {
            batch.draw_chrome(&mut pass, texture, buffer, *count, smooth_art);
        }
        crate::render::shell_text::draw_clipped(
            &mut pass,
            batch,
            renderer.bit_font.atlas(),
            labels,
            buffers,
            (w, h),
        );
    }
    drop(pass);
    let presenter = &renderer.shell_surface_presenter;
    presenter.stage_cursor_free_composition(
        &renderer.retail_screenshot_frame_cache,
        gpu.device(),
        encoder,
        (gpu.config().width, gpu.config().height),
    );
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Shell cursor after retained composition"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &color,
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
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    if let (Some((texture, _)), Some((buffer, count))) = (cursor, cursor_buffer.as_ref()) {
        batch.draw_with_buffer_passthrough(&mut pass, texture, buffer, *count);
    }
    drop(pass);
    match effects {
        Some(effects) => {
            presenter.encode_present_with_effects(gpu.queue(), encoder, destination, effects)
        }
        None => presenter.encode_present(encoder, destination),
    }
}

/// Sprite batches drawn in order over a black clear onto `view` through the
/// passthrough pipeline at the window's pixel camera, with no shell surface:
/// the status card and the startup splash, which must draw without the
/// shell's chrome or the app state.
pub fn encode_sprite_pass(
    gpu: &crate::render::gpu::GpuContext,
    batch: &crate::render::batch::BatchRenderer,
    encoder: &mut wgpu::CommandEncoder,
    targets: (&wgpu::TextureView, &wgpu::TextureView),
    label: &str,
    draws: &[TexturedDraw<'_>],
) {
    let size = (gpu.config().width, gpu.config().height);
    encode_sprite_pass_at(gpu, batch, encoder, targets, size, label, draws);
}

/// [`encode_sprite_pass`] for a target that is not the game's main surface
/// (the startup recovery dialog's own window and swapchain).
pub fn encode_sprite_pass_at(
    gpu: &crate::render::gpu::GpuContext,
    batch: &crate::render::batch::BatchRenderer,
    encoder: &mut wgpu::CommandEncoder,
    targets: (&wgpu::TextureView, &wgpu::TextureView),
    size: (u32, u32),
    label: &str,
    draws: &[TexturedDraw<'_>],
) {
    let (width, height) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let flat = crate::render::batch::DepthAxis::NONE;
    batch.update_camera(gpu, width, height, 0.0, 0.0, 1.0, flat);
    let buffers: Vec<_> = draws
        .iter()
        .map(|draw| batch.create_instance_buffer(gpu, &draw.instances))
        .collect();
    let (view, depth) = targets;
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        // The passthrough pipeline declares Depth32Float even though it
        // compares Always and does not write depth.
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    for (draw, buffer) in draws.iter().zip(&buffers) {
        if let Some((buffer, count)) = buffer {
            batch.draw_with_buffer_passthrough(&mut pass, draw.texture, buffer, *count);
        }
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn owner_draw_label_clip_matches_native_up_and_pressed_rects() {
        let button = RectPx::new(644, 199, 156, 42);
        assert_eq!(
            owner_draw_button_label_rect(button, false),
            RectPx::new(644, 200, 154, 41)
        );
        assert_eq!(
            owner_draw_button_label_rect(button, true),
            RectPx::new(646, 204, 152, 37)
        );
    }
}
