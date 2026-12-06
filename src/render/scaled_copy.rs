//! A surface drawn at its own size and shown scaled: the active-game shells'
//! frame and the retained composition (`upscale_pass`) and the sidebar's size
//! (`sidebar_surface`).
//!
//! The surface has its own colour and depth targets, so the batch pipelines
//! draw into it as they draw into the frame. Its copy (`scaled_copy.wgsl`)
//! puts source pixel (0, 0) at an origin in the target, each source pixel
//! covering `scale` target pixels: a whole scale copies blocks and stays
//! sharp, and a step between blends the two source pixels a target pixel
//! straddles by how much of it each covers, so only the seams soften.
//! Shrinking integrates all covered source texels after scene composition,
//! retaining thin details without filtering palette indices or depth values.

const SHADER_SRC: &str = include_str!("scaled_copy.wgsl");

// wgpu 30.0.1, which the Switch build pins for its NVK patch, spells
// `has_srgb_suffix` as `is_srgb`; this brings the compat shim into scope.
#[cfg(target_os = "horizon")]
use crate::render::gpu::HasSrgbSuffix as _;

/// The copy's source; the WebGL2 fallback takes it as it is.
pub(crate) fn shader_source() -> String {
    SHADER_SRC.to_owned()
}

/// A copy's placement: source pixel (0, 0) at target pixel `origin`, each
/// source pixel covering `scale` target pixels; `sharp` for a whole scale.
fn create_placement_buffer(device: &wgpu::Device, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: 16, // vec2f origin + f32 scale + f32 sharp flag
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn write_placement(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    origin: (f32, f32),
    scale: f32,
    sharp: bool,
) {
    queue.write_buffer(
        buffer,
        0,
        bytemuck::cast_slice(&[origin.0, origin.1, scale, if sharp { 1.0f32 } else { 0.0 }]),
    );
}

/// Rounded-rectangle clip and anti-aliased inner border applied over a target
/// rect by [`ScaledSurface::draw_framed`].
#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RoundedFrame {
    /// Corner radius in target physical pixels.
    pub(crate) corner_radius: f32,
    /// Inner border thickness in target physical pixels.
    pub(crate) border_width: f32,
    /// Border sRGB colour `[r, g, b, a]` in `0..=255`.
    pub(crate) border_rgba: [u8; 4],
}

#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
struct FramedCopy {
    params_buffer: wgpu::Buffer,
    bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
}

/// A source surface and the draw that shows it scaled.
pub(crate) struct ScaledSurface {
    label: &'static str,
    format: wgpu::TextureFormat,
    size: (u32, u32),
    color_texture: wgpu::Texture,
    color_view: wgpu::TextureView,
    // Kept with its view for GPU resource ownership.
    _depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    params_buffer: wgpu::Buffer,
    bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    framed: Option<FramedCopy>,
}

impl ScaledSurface {
    /// A `size` surface in `format`. The copy is drawn into a `format` target
    /// in a pass whose depth attachment, if any, has `target_depth`; the copy
    /// neither tests nor writes it.
    pub(crate) fn new(
        device: &wgpu::Device,
        label: &'static str,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        target_depth: Option<wgpu::TextureFormat>,
    ) -> Self {
        let (color_texture, color_view) = create_color_target(device, label, format, size);
        let (depth_texture, depth_view) = create_depth_target(device, label, size);
        let params_buffer = create_placement_buffer(device, label);
        let bgl = create_bgl(device, label);
        let bind_group = create_bind_group(device, label, &bgl, &color_texture, &params_buffer);
        let pipeline = create_pipeline(device, label, format, &bgl, target_depth, "fs_main", None);
        Self {
            label,
            format,
            size,
            color_texture,
            color_view,
            _depth_texture: depth_texture,
            depth_view,
            params_buffer,
            bgl,
            bind_group,
            pipeline,
            #[cfg(any(
                test,
                target_os = "android",
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            ))]
            framed: None,
        }
    }

    /// Enable rounded-frame compositing ([`Self::draw_framed`]) for this
    /// surface. Only surfaces that composite a rounded inset (such as the
    /// touch HUD radar column) allocate the extra pipeline and uniform buffer.
    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn with_framed(
        mut self,
        device: &wgpu::Device,
        target_depth: Option<wgpu::TextureFormat>,
    ) -> Self {
        let params_buffer = create_frame_params_buffer(device, self.label);
        let bgl = create_framed_bgl(device, self.label);
        let bind_group = create_framed_bind_group(
            device,
            self.label,
            &bgl,
            &self.color_texture,
            &self.params_buffer,
            &params_buffer,
        );
        let pipeline = create_pipeline(
            device,
            self.label,
            self.format,
            &bgl,
            target_depth,
            "fs_framed",
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );
        self.framed = Some(FramedCopy {
            params_buffer,
            bgl,
            bind_group,
            pipeline,
        });
        self
    }

    /// Follow a new size. Only the size-dependent targets are rebuilt, so a
    /// live resize never recompiles the shader.
    pub(crate) fn resize(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if size == self.size {
            return;
        }
        (self.color_texture, self.color_view) =
            create_color_target(device, self.label, self.format, size);
        (self._depth_texture, self.depth_view) = create_depth_target(device, self.label, size);
        self.bind_group = create_bind_group(
            device,
            self.label,
            &self.bgl,
            &self.color_texture,
            &self.params_buffer,
        );
        #[cfg(any(
            test,
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        if let Some(framed) = self.framed.as_mut() {
            framed.bind_group = create_framed_bind_group(
                device,
                self.label,
                &framed.bgl,
                &self.color_texture,
                &self.params_buffer,
                &framed.params_buffer,
            );
        }
        self.size = size;
    }

    /// Put source pixel (0, 0) at target pixel `origin`, each source pixel
    /// covering `scale` target pixels; `sharp` for a whole scale.
    pub(crate) fn place(&self, queue: &wgpu::Queue, origin: (f32, f32), scale: f32, sharp: bool) {
        write_placement(queue, &self.params_buffer, origin, scale, sharp);
    }

    pub(crate) fn color_view(&self) -> &wgpu::TextureView {
        &self.color_view
    }

    pub(crate) fn color_texture(&self) -> &wgpu::Texture {
        &self.color_texture
    }

    pub(crate) fn depth_view(&self) -> &wgpu::TextureView {
        &self.depth_view
    }

    /// The copy's bind group for another `source` of the same size, at the
    /// same placement.
    pub(crate) fn bind_group_for(
        &self,
        device: &wgpu::Device,
        source: &wgpu::Texture,
    ) -> wgpu::BindGroup {
        create_bind_group(device, self.label, &self.bgl, source, &self.params_buffer)
    }

    /// Draw the copy into `pass` over `scissor` (x, y, width, height) of its
    /// target, from the surface or from `source` (`bind_group_for`). The
    /// scissor stays set.
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        source: Option<&wgpu::BindGroup>,
        scissor: [u32; 4],
    ) {
        let [x, y, width, height] = scissor;
        if width == 0 || height == 0 {
            return;
        }
        pass.set_scissor_rect(x, y, width, height);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, source.unwrap_or(&self.bind_group), &[]);
        pass.draw(0..3, 0..1);
    }

    /// Draw the copy into `pass` clipped to a rounded rectangle over `scissor`
    /// (`[x, y, width, height]` in target pixels) with an anti-aliased inner
    /// border matching `frame`.
    #[cfg(any(
        test,
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn draw_framed(
        &self,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        scissor: [u32; 4],
        frame: RoundedFrame,
    ) {
        let [x, y, width, height] = scissor;
        if width == 0 || height == 0 {
            return;
        }
        let Some(framed) = self.framed.as_ref() else {
            self.draw(pass, None, scissor);
            return;
        };
        write_frame_params(queue, &framed.params_buffer, self.format, scissor, frame);
        pass.set_scissor_rect(x, y, width, height);
        pass.set_pipeline(&framed.pipeline);
        pass.set_bind_group(0, &framed.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

pub(crate) fn create_color_target(
    device: &wgpu::Device,
    label: &str,
    format: wgpu::TextureFormat,
    (width, height): (u32, u32),
) -> (wgpu::Texture, wgpu::TextureView) {
    let encoded_view_formats = [format.remove_srgb_suffix()];
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        #[cfg(not(target_os = "horizon"))]
        texture_binding_view_dimension: None,
        label: Some(&format!("{label} Color RT")),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        // Destination-dependent native drawing snapshots encoded channel
        // bytes through the compatible linear view, before RGB565 packing.
        view_formats: if format.has_srgb_suffix() {
            super::webgl::view_formats(device, &encoded_view_formats)
        } else {
            &[]
        },
    });
    let view = texture.create_view(&Default::default());
    (texture, view)
}

pub(crate) fn create_depth_target(
    device: &wgpu::Device,
    label: &str,
    (width, height): (u32, u32),
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        #[cfg(not(target_os = "horizon"))]
        texture_binding_view_dimension: None,
        label: Some(&format!("{label} Depth RT")),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    (texture, view)
}

/// The copy's bindings: the source and its placement.
fn create_bgl(device: &wgpu::Device, label: &str) -> wgpu::BindGroupLayout {
    // Whole texels are loaded, never filtered.
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    })
}

fn create_bind_group(
    device: &wgpu::Device,
    label: &str,
    bgl: &wgpu::BindGroupLayout,
    source: &wgpu::Texture,
    params_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let view = source.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: params_buffer.as_entire_binding(),
            },
        ],
    })
}

#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
fn create_frame_params_buffer(device: &wgpu::Device, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(&format!("{label} Frame Params")),
        size: 48, // 3 x vec4f: rect, border_color, style
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
fn srgb_channel_to_linear(channel: u8) -> f32 {
    let s = f32::from(channel) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
fn write_frame_params(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    format: wgpu::TextureFormat,
    rect: [u32; 4],
    frame: RoundedFrame,
) {
    let channel = if format.has_srgb_suffix() {
        srgb_channel_to_linear
    } else {
        |c: u8| f32::from(c) / 255.0
    };
    let data: [f32; 12] = [
        rect[0] as f32,
        rect[1] as f32,
        rect[2] as f32,
        rect[3] as f32,
        channel(frame.border_rgba[0]),
        channel(frame.border_rgba[1]),
        channel(frame.border_rgba[2]),
        f32::from(frame.border_rgba[3]) / 255.0,
        frame.corner_radius,
        frame.border_width,
        0.0,
        0.0,
    ];
    queue.write_buffer(buffer, 0, bytemuck::cast_slice(&data));
}

#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
fn create_framed_bgl(device: &wgpu::Device, label: &str) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(&format!("{label} Framed")),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    })
}

#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
fn create_framed_bind_group(
    device: &wgpu::Device,
    label: &str,
    bgl: &wgpu::BindGroupLayout,
    source: &wgpu::Texture,
    params_buffer: &wgpu::Buffer,
    frame_params_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let view = source.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(&format!("{label} Framed")),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: params_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: frame_params_buffer.as_entire_binding(),
            },
        ],
    })
}

fn create_pipeline(
    device: &wgpu::Device,
    label: &str,
    format: wgpu::TextureFormat,
    bgl: &wgpu::BindGroupLayout,
    target_depth: Option<wgpu::TextureFormat>,
    fragment_entry: &str,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    // Its box filter covers at most the frame pixels one window pixel spans.
    let shader = super::gpu::bounded_loop_module(
        device,
        wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(shader_source().into()),
        },
    );
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(bgl)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(fragment_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: target_depth.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    /// The shader validates and translates every entry point to WebGL2's
    /// GLSL ES 3.00 as wgpu's GL backend does.
    #[test]
    fn scaled_copy_shader_compiles() {
        {
            let module = naga::front::wgsl::parse_str(&shader_source())
                .expect("the scaled-copy shader parses");
            let info = naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .expect("the scaled-copy shader validates");
            for entry in &module.entry_points {
                let options = naga::back::glsl::Options {
                    version: naga::back::glsl::Version::Embedded {
                        version: 300,
                        is_webgl: true,
                    },
                    ..Default::default()
                };
                let pipeline = naga::back::glsl::PipelineOptions {
                    shader_stage: entry.stage,
                    entry_point: entry.name.clone(),
                    multiview: None,
                };
                let mut glsl = String::new();
                naga::back::glsl::Writer::new(
                    &mut glsl,
                    &module,
                    &info,
                    &options,
                    &pipeline,
                    naga::proc::BoundsCheckPolicies::default(),
                )
                .and_then(|mut writer| writer.write().map(drop))
                .unwrap_or_else(|error| panic!("{}: {error}", entry.name));
            }
        }
    }
}
