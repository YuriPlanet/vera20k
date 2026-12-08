//! Shell render-target bundle.
//!
//! A borrowed (color, depth) view pair handed to the shell renderers so they
//! can draw to the swapchain or an offscreen target uniformly.

pub struct ShellRenderTarget<'a> {
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
}
