//! Encoded-byte RGB565 presentation for stock shell and loading surfaces.
//!
//! The native shell composes into a 16-bit DirectDraw surface. Rust keeps its
//! existing sRGB shell/loading painters, then this boundary samples the
//! stored encoded bytes through a compatible unorm view, applies the guarded
//! presentation codebooks, and copies the resulting bytes into the swapchain.
//!
//! Retail provenance: DirectDraw surface-format derivation — `0x004BA770`, which
//! creates the display's `DSurface` objects (it is not `DSurface`'s constructor).

use std::num::NonZeroU64;

use anyhow::{Result, bail};
use wgpu::util::DeviceExt;

use super::{gpu::GpuContext, native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION};

const SHADER_SOURCE: &str = include_str!("shell_surface_present.wgsl");
const PROFILE_WORD_COUNT: usize = 96;
const PROFILE_BUFFER_SIZE: u64 = (PROFILE_WORD_COUNT * std::mem::size_of::<u32>()) as u64;
/// `u32 fade_rows, height` padded to a 16-byte uniform.
const EFFECTS_WORD_COUNT: usize = 4;
const EFFECTS_BUFFER_SIZE: u64 = (EFFECTS_WORD_COUNT * std::mem::size_of::<u32>()) as u64;

/// Native 16-bit surface operations applied in the RGB565 unit domain, after
/// quantization and before the presentation codebook.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SurfaceEffects {
    /// Output rows at each edge covered by Show_Credits' `0x004C3E30`
    /// native 32-row fade. Output rows map back to logical row `r`, which
    /// keeps `floor(v * f / 256)` per channel with
    /// `f = 255 - min(256 - 8r, 255)`. Zero disables the fade.
    pub fade_rows: u32,
}

impl SurfaceEffects {
    fn words(self, height: u32) -> [u32; EFFECTS_WORD_COUNT] {
        [self.fade_rows, height, 0, 0]
    }
}

/// GPU resources for the active-retail shell presentation boundary.
pub struct ShellSurfacePresenter {
    source_texture: wgpu::Texture,
    source_render_view: wgpu::TextureView,
    _source_encoded_view: wgpu::TextureView,
    presented_texture: wgpu::Texture,
    presented_view: wgpu::TextureView,
    _profile_buffer: Profile,
    /// Always-zero effects: ordinary presentation can never inherit effects.
    no_effects_buffer: wgpu::Buffer,
    /// Rewritten by each [`Self::encode_present_with_effects`] call.
    effects_buffer: wgpu::Buffer,
    bind_group_layout: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    effects_bind_group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    /// The same presentation that reads `effects` (`fs_effects`).
    effects_pipeline: wgpu::RenderPipeline,
    /// The surface as it was drawn (`fs_whole`), for VERA's HD art; None on
    /// the WebGL2 fallback, which has none.
    whole_pipeline: Option<wgpu::RenderPipeline>,
    surface_format: wgpu::TextureFormat,
    encoded_format: wgpu::TextureFormat,
    width: u32,
    height: u32,
}

impl ShellSurfacePresenter {
    /// Build the byte-domain presenter for the configured swapchain format.
    pub fn new(gpu: &GpuContext) -> Result<Self> {
        if gpu.config().width == 0 || gpu.config().height == 0 {
            bail!(
                "exact stock-shell presentation requires a non-zero surface, \
                 configured {}x{}",
                gpu.config().width,
                gpu.config().height
            );
        }
        let surface_format = gpu.surface_format();
        encoded_surface_format(surface_format)?;
        // The WebGL2 fallback presents through sRGB views and textures, and
        // reads the codebook from a data texture (see `render::webgl`).
        let encoded_format = super::webgl::encoded_format(gpu.device(), surface_format);
        let bind_group_layout = create_bind_group_layout(gpu.device());
        let profile_words = ACTIVE_RETAIL_RGB565_PRESENTATION.shader_words();
        let profile_buffer = if super::gpu::webgl_fallback(gpu.device()) {
            Profile::Table(super::webgl::table_texture(
                gpu.device(),
                gpu.queue(),
                "Active retail RGB565 presentation profile",
                wgpu::TextureFormat::R32Uint,
                bytemuck::cast_slice(&profile_words),
            ))
        } else {
            Profile::Buffer(
                gpu.device()
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Active retail RGB565 presentation profile"),
                        contents: bytemuck::cast_slice(&profile_words),
                        usage: wgpu::BufferUsages::STORAGE,
                    }),
            )
        };
        let effects_usage = wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST;
        let no_effects_buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shell presentation: no surface effects"),
            size: EFFECTS_BUFFER_SIZE,
            usage: effects_usage,
            mapped_at_creation: false,
        });
        let effects_buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shell presentation: surface effects"),
            size: EFFECTS_BUFFER_SIZE,
            usage: effects_usage,
            mapped_at_creation: false,
        });
        let pipeline = create_pipeline(gpu.device(), &bind_group_layout, encoded_format, "fs_main");
        let effects_pipeline = create_pipeline(
            gpu.device(),
            &bind_group_layout,
            encoded_format,
            "fs_effects",
        );
        let whole_pipeline = (!super::gpu::webgl_fallback(gpu.device()))
            .then(|| create_pipeline(gpu.device(), &bind_group_layout, encoded_format, "fs_whole"));
        let targets = create_targets(
            gpu.device(),
            &bind_group_layout,
            &profile_buffer,
            [&no_effects_buffer, &effects_buffer],
            surface_format,
            encoded_format,
            gpu.config().width,
            gpu.config().height,
        );

        Ok(Self {
            source_texture: targets.source_texture,
            source_render_view: targets.source_render_view,
            _source_encoded_view: targets.source_encoded_view,
            presented_texture: targets.presented_texture,
            presented_view: targets.presented_view,
            _profile_buffer: profile_buffer,
            no_effects_buffer,
            effects_buffer,
            bind_group_layout,
            bind_group: targets.bind_group,
            effects_bind_group: targets.effects_bind_group,
            pipeline,
            effects_pipeline,
            whole_pipeline,
            surface_format,
            encoded_format,
            width: gpu.config().width,
            height: gpu.config().height,
        })
    }

    /// Clone the sRGB offscreen view used by the existing shell painters.
    pub fn source_render_view(&self) -> wgpu::TextureView {
        self.source_render_view.clone()
    }

    /// Retain a completed shell composition at the same pre-cursor boundary as
    /// tactical rendering. The app's ordinary present commit publishes it.
    /// `frame` is the composed top-left corner: a zoomed match frame's source
    /// size, else the whole source.
    pub fn stage_cursor_free_composition(
        &self,
        cache: &super::screenshot::PresentedFrameCache,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: (u32, u32),
    ) {
        cache.stage_pre_cursor_composition(
            device,
            encoder,
            &self.source_texture,
            self.surface_format,
            frame.0,
            frame.1,
            self.width,
            self.height,
        );
    }

    /// Load the shared last-presented backing for an overlay-only modal
    /// painting a `frame`-sized corner. This also projects a tactical source
    /// through its existing upscale owner when the frame is the whole source.
    pub fn restore_cursor_free_composition(
        &self,
        cache: &super::screenshot::PresentedFrameCache,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: (u32, u32),
        upscale: Option<&super::upscale_pass::UpscalePass>,
    ) -> Result<bool> {
        cache.encode_previous_composition(device, encoder, &self.source_texture, frame, upscale)
    }

    /// Recreate only surface-sized resources after a swapchain resize.
    pub fn resize(&mut self, gpu: &GpuContext) {
        if self.width == gpu.config().width && self.height == gpu.config().height {
            return;
        }
        debug_assert_eq!(self.surface_format, gpu.surface_format());
        debug_assert_eq!(
            self.encoded_format,
            super::webgl::encoded_format(gpu.device(), gpu.surface_format())
        );

        let targets = create_targets(
            gpu.device(),
            &self.bind_group_layout,
            &self._profile_buffer,
            [&self.no_effects_buffer, &self.effects_buffer],
            self.surface_format,
            self.encoded_format,
            gpu.config().width,
            gpu.config().height,
        );
        self.source_texture = targets.source_texture;
        self.source_render_view = targets.source_render_view;
        self._source_encoded_view = targets.source_encoded_view;
        self.presented_texture = targets.presented_texture;
        self.presented_view = targets.presented_view;
        self.bind_group = targets.bind_group;
        self.effects_bind_group = targets.effects_bind_group;
        self.width = gpu.config().width;
        self.height = gpu.config().height;
    }

    /// Quantize the completed shell and copy its encoded bytes to the surface,
    /// or to a smaller target (a zoomed match frame) from the top-left corner.
    /// With VERA's HD art drawing the interface it keeps all its colours.
    pub fn encode_present(&self, encoder: &mut wgpu::CommandEncoder, destination: &wgpu::Texture) {
        let whole = self
            .whole_pipeline
            .as_ref()
            .filter(|_| super::hd_switch::interface());
        let pipeline = whole.unwrap_or(&self.pipeline);
        self.encode_present_with_group(encoder, destination, pipeline, &self.bind_group);
    }

    /// Present with native 16-bit surface effects. The effects buffer is
    /// written through the queue, so it applies to the next submission; only
    /// one effects presentation may be encoded per submitted frame.
    pub fn encode_present_with_effects(
        &self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        effects: SurfaceEffects,
    ) {
        queue.write_buffer(
            &self.effects_buffer,
            0,
            bytemuck::cast_slice(&effects.words(self.height)),
        );
        self.encode_present_with_group(
            encoder,
            destination,
            &self.effects_pipeline,
            &self.effects_bind_group,
        );
    }

    fn encode_present_with_group(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
        pipeline: &wgpu::RenderPipeline,
        bind_group: &wgpu::BindGroup,
    ) {
        debug_assert!(destination.width() <= self.width);
        debug_assert!(destination.height() <= self.height);
        debug_assert_eq!(destination.format(), self.surface_format);
        debug_assert!(
            destination.usage().contains(wgpu::TextureUsages::COPY_DST),
            "shell presentation destination lacks COPY_DST"
        );

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Active retail RGB565 shell presentation"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.presented_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.presented_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: destination,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: destination.width(),
                height: destination.height(),
                depth_or_array_layers: 1,
            },
        );
    }
}

/// The presentation codebook: a storage buffer, or the WebGL2 fallback's
/// data texture with the same words.
enum Profile {
    Buffer(wgpu::Buffer),
    Table(wgpu::TextureView),
}

impl Profile {
    fn binding(&self) -> wgpu::BindingResource<'_> {
        match self {
            Self::Buffer(buffer) => buffer.as_entire_binding(),
            Self::Table(view) => wgpu::BindingResource::TextureView(view),
        }
    }
}

struct PresentationTargets {
    source_texture: wgpu::Texture,
    source_render_view: wgpu::TextureView,
    source_encoded_view: wgpu::TextureView,
    presented_texture: wgpu::Texture,
    presented_view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    effects_bind_group: wgpu::BindGroup,
}

fn encoded_surface_format(surface_format: wgpu::TextureFormat) -> Result<wgpu::TextureFormat> {
    match surface_format {
        wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb => {
            Ok(surface_format.remove_srgb_suffix())
        }
        _ => bail!(
            "exact stock-shell presentation requires an sRGB BGRA8/RGBA8 \
             swapchain, selected {surface_format:?}"
        ),
    }
}

fn create_targets(
    device: &wgpu::Device,
    bind_group_layout: &wgpu::BindGroupLayout,
    profile_buffer: &Profile,
    [no_effects_buffer, effects_buffer]: [&wgpu::Buffer; 2],
    surface_format: wgpu::TextureFormat,
    encoded_format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> PresentationTargets {
    let extent = wgpu::Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    };
    let source_texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("Stock shell sRGB composition surface"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: surface_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: super::webgl::view_formats(device, &[encoded_format]),
    });
    let source_render_view = source_texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("Stock shell sRGB render view"),
        format: Some(surface_format),
        usage: Some(wgpu::TextureUsages::RENDER_ATTACHMENT),
        ..Default::default()
    });
    let source_encoded_view = source_texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("Stock shell encoded-byte sampling view"),
        format: Some(encoded_format),
        usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
        ..Default::default()
    });
    let presented_texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("Stock shell quantized presentation surface"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: encoded_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let presented_view = presented_texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("Stock shell quantized presentation view"),
        format: Some(encoded_format),
        usage: Some(wgpu::TextureUsages::RENDER_ATTACHMENT),
        ..Default::default()
    });
    let group = |effects: &wgpu::Buffer, label| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source_encoded_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: profile_buffer.binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: effects.as_entire_binding(),
                },
            ],
        })
    };
    let bind_group = group(
        no_effects_buffer,
        "Stock shell RGB565 presentation bind group",
    );
    let effects_bind_group = group(effects_buffer, "Stock shell RGB565 effects bind group");

    PresentationTargets {
        source_texture,
        source_render_view,
        source_encoded_view,
        presented_texture,
        presented_view,
        bind_group,
        effects_bind_group,
    }
}

fn create_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Stock shell RGB565 presentation layout"),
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
                ty: if super::gpu::webgl_fallback(device) {
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    }
                } else {
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(PROFILE_BUFFER_SIZE),
                    }
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(EFFECTS_BUFFER_SIZE),
                },
                count: None,
            },
        ],
    })
}

/// The WebGL2 fallback reads the codebook from a data texture and the
/// composition through its sRGB view (see `render::webgl`).
pub fn shader_source(webgl: bool) -> String {
    if webgl {
        let source = super::webgl::encoded_shader(
            SHADER_SOURCE,
            &[
                (
                    "var<storage, read> codebook: array<u32>;",
                    "var codebook_table: texture_2d<u32>;",
                ),
                (
                    "let encoded = textureLoad(source, pixel, 0);",
                    "let encoded = fallback_load_encoded(textureLoad(source, pixel, 0));",
                ),
                (
                    "return vec4f(presented) / 255.0;",
                    "return fallback_store_encoded(vec4f(presented) / 255.0);",
                ),
            ],
        );
        format!(
            "{}\nfn codebook_at(index: u32) -> u32 {{ return textureLoad(codebook_table, fallback_table_texel(index), 0).r; }}\n{}",
            super::webgl::TABLE_WGSL,
            super::webgl::index_calls(&source, "codebook", "codebook_at")
        )
    } else {
        SHADER_SOURCE.to_owned()
    }
}

fn create_pipeline(
    device: &wgpu::Device,
    bind_group_layout: &wgpu::BindGroupLayout,
    encoded_format: wgpu::TextureFormat,
    fragment_entry: &str,
) -> wgpu::RenderPipeline {
    let source = shader_source(super::gpu::webgl_fallback(device));
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Stock shell RGB565 presentation shader"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Stock shell RGB565 presentation pipeline layout"),
        bind_group_layouts: &[Some(bind_group_layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Stock shell RGB565 presentation pipeline"),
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
                format: encoded_format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    #[test]
    fn only_copy_compatible_color_srgb_surface_formats_are_accepted() {
        assert_eq!(
            encoded_surface_format(wgpu::TextureFormat::Bgra8UnormSrgb).unwrap(),
            wgpu::TextureFormat::Bgra8Unorm
        );
        assert_eq!(
            encoded_surface_format(wgpu::TextureFormat::Rgba8UnormSrgb).unwrap(),
            wgpu::TextureFormat::Rgba8Unorm
        );
        assert!(encoded_surface_format(wgpu::TextureFormat::Bgra8Unorm).is_err());
        assert!(encoded_surface_format(wgpu::TextureFormat::Rgba16Float).is_err());
    }

    /// Ordinary presentation never reads the effects uniform: on an Adreno
    /// 540 that read returned a nonzero fade and every shell page went black.
    #[test]
    fn only_the_effects_entry_point_reads_the_effects_uniform() {
        let module = naga::front::wgsl::parse_str(SHADER_SOURCE).expect("the shader parses");
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("the shader validates");
        let (effects, _) = module
            .global_variables
            .iter()
            .find(|(_, global)| global.name.as_deref() == Some("effects"))
            .expect("the effects uniform");
        let reads = |name: &str| {
            let index = module
                .entry_points
                .iter()
                .position(|entry| entry.name == name)
                .expect("entry point");
            !info.get_entry_point(index)[effects].is_empty()
        };
        assert!(!reads("fs_main"));
        assert!(reads("fs_effects"));
    }

    #[test]
    fn surface_effect_words_match_the_shader_uniform() {
        assert_eq!(EFFECTS_BUFFER_SIZE, 16);
        assert_eq!(SurfaceEffects { fade_rows: 32 }.words(600), [32, 600, 0, 0]);
        assert_eq!(SurfaceEffects::default().words(480), [0, 480, 0, 0]);
    }

    #[test]
    #[ignore = "requires a wgpu adapter for production GPU readback"]
    fn credits_fade_scales_both_edges_without_dark_bands() {
        use crate::render::{frame_readback::PendingTextureReadback, gpu::block_on};
        use std::time::Duration;

        // No display handle, surface, window, input or audio device is created.
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: None,
            ..Default::default()
        }))
        .expect("credits fade regression requires a wgpu adapter");
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("request credits fade test device");
        let profile = Profile::Buffer(device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&ACTIVE_RETAIL_RGB565_PRESENTATION.shader_words()),
                usage: wgpu::BufferUsages::STORAGE,
            },
        ));
        let effects = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: EFFECTS_BUFFER_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = create_bind_group_layout(&device);
        let format = wgpu::TextureFormat::Bgra8Unorm;
        const HEIGHT: u32 = 200;
        let targets = create_targets(
            &device,
            &layout,
            &profile,
            [&effects; 2],
            format.add_srgb_suffix(),
            format,
            1,
            HEIGHT,
        );
        let pipeline = create_pipeline(&device, &layout, format, "fs_effects");
        queue.write_texture(
            targets.source_texture.as_image_copy(),
            &[255; HEIGHT as usize * 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 1,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
        );
        let render = |fade_rows| {
            queue.write_buffer(
                &effects,
                0,
                bytemuck::cast_slice(&SurfaceEffects { fade_rows }.words(HEIGHT)),
            );
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &targets.presented_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &targets.effects_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            let readback = PendingTextureReadback::encode(
                &device,
                &mut encoder,
                &targets.presented_texture,
                format,
                1,
                HEIGHT,
            )
            .unwrap();
            let submission = queue.submit([encoder.finish()]);
            readback
                .finish(&device, submission, Duration::from_secs(5))
                .unwrap()
        };
        let pixel = |bytes: &[u8], row: u32| -> [u8; 4] {
            bytes[row as usize * 4..row as usize * 4 + 4]
                .try_into()
                .unwrap()
        };
        let plain = render(0);
        let retail = render(32);
        assert_eq!(pixel(&retail, 0), [0, 0, 0, 255]);
        assert_ne!(pixel(&retail, 24), [0, 0, 0, 255]);
        for fade_rows in [48, 64] {
            let scaled = render(fade_rows);
            for row in [0, 8, 16, 24, 31] {
                let scaled_row = (row * fade_rows).div_ceil(32);
                for (base_y, scaled_y) in [
                    (row, scaled_row),
                    (HEIGHT - 1 - row, HEIGHT - 1 - scaled_row),
                ] {
                    assert_eq!(
                        pixel(&scaled, scaled_y),
                        pixel(&retail, base_y),
                        "fade_rows={fade_rows}, logical row={row}"
                    );
                }
            }
            assert_eq!(pixel(&scaled, fade_rows), pixel(&plain, fade_rows));
            assert_eq!(
                pixel(&scaled, HEIGHT - 1 - fade_rows),
                pixel(&plain, HEIGHT - 1 - fade_rows)
            );
        }
    }

    #[test]
    fn profile_buffer_size_matches_shader_contract() {
        assert_eq!(
            ACTIVE_RETAIL_RGB565_PRESENTATION.shader_words().len(),
            PROFILE_WORD_COUNT
        );
        assert_eq!(PROFILE_BUFFER_SIZE, 384);
    }
}
