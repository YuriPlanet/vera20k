//! Offscreen regression coverage for the actual tactical depth shaders.
//!
//! These tests upload production `SpriteInstance`/`CameraUniform` data and
//! execute the checked-in WGSL. They do not replace shader math with a CPU
//! implementation. Synthetic texels isolate depth admission, transparent holes,
//! BUILDNGZ seed handling, indexed VXL palettes, and tint preservation. A stock
//! cliff case also exercises the production asset decoder and terrain instance
//! builder. These are Rust regressions, not gamemd pixel-parity goldens.
//! Pipeline setup is a minimal offscreen harness, so production draw-list
//! routing still needs its own tests/comparison.
//!
//! Run explicitly on a machine with a wgpu adapter:
//! `cargo test -p vera20k-render --lib render::depth_gpu_tests:: -- --ignored`

use std::mem::size_of;
use std::time::Duration;

use wgpu::util::DeviceExt;

use super::batch::{CameraUniform, SpriteInstance};
use super::draw_state::DrawState;
use super::frame_readback::PendingTextureReadback;
use super::gpu::block_on;
use super::native_z::{Z_GRADIENT_ZSHAPE_FLAG, ZGradient};

pub const SIDE: u32 = 8;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
pub const RED: [u8; 4] = [255, 0, 0, 255];
pub const GREEN: [u8; 4] = [0, 255, 0, 255];
pub const BLUE: [u8; 4] = [0, 0, 255, 255];

#[derive(Clone, Copy, Debug)]
pub enum Shader {
    Batch,
    Terrain,
    SpriteRead,
    SpriteWrite,
    Voxel,
}

impl Shader {
    fn source(self) -> String {
        use super::tactical_shader::{sprite_source, world_source};
        match self {
            Self::Batch => sprite_source(include_str!("batch_shader.wgsl")),
            Self::Terrain => world_source(super::batch::ZDEPTH_SHADER),
            Self::SpriteRead | Self::SpriteWrite => {
                sprite_source(include_str!("zsprite_shader.wgsl"))
            }
            Self::Voxel => world_source(include_str!("sprite_voxel_shader.wgsl")),
        }
    }

    fn writes_depth(self) -> bool {
        matches!(self, Self::Terrain | Self::SpriteWrite)
    }
}

#[derive(Clone)]
pub struct Layer {
    shader: Shader,
    pub instance: SpriteInstance,
    rgba: Vec<u8>,
    z_bytes: Vec<u8>,
    source_size: [u32; 2],
    indices: Vec<u8>,
    /// The skip table's one slot for this layer (`render::zshape_skips`): a
    /// byte per frame row, read when `fx_params.w` is 1. Empty binds no rows.
    skip_rows: Vec<u8>,
    palette_override: Option<Vec<u8>>,
    /// A palette-indexed SHP page: these palette rows take the colour binding
    /// in place of `rgba`, and the instance's `source_palette` picks the row.
    palette_rows: Option<Vec<u8>>,
    /// `rgba` is a tile page's HD twin: twice `source_size`, premultiplied,
    /// and sampled linearly.
    twin: bool,
}

impl Layer {
    pub fn solid(shader: Shader, rgba: [u8; 4], z_adjust: f32) -> Self {
        Self {
            shader,
            instance: SpriteInstance {
                position: [0.0, 0.0],
                size: [SIDE as f32; 2],
                uv_size: [1.0; 2],
                tint: [1.0; 3],
                alpha: 1.0,
                depth: 0.5,
                z_adjust,
                z_gradient: ZGradient::Flat as u32,
                ..Default::default()
            },
            rgba: rgba.repeat((SIDE * SIDE) as usize),
            z_bytes: vec![0; (SIDE * SIDE) as usize],
            source_size: [SIDE; 2],
            indices: vec![33; (SIDE * SIDE) as usize],
            skip_rows: Vec::new(),
            palette_override: None,
            palette_rows: None,
            twin: false,
        }
    }

    pub fn hole(&mut self, x: u32, y: u32) {
        let pixel = (y * self.source_size[0] + x) as usize;
        self.rgba[pixel * 4 + 3] = 0;
        self.indices[pixel] = 0;
    }
}

pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Gpu {
    pub fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: None,
            ..Default::default()
        }))
        .expect("explicit GPU regression test requires a wgpu adapter");
        eprintln!("Depth shader test adapter: {:?}", adapter.get_info());
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("Depth shader regression device"),
            ..Default::default()
        }))
        .expect("request offscreen test device");
        Self { device, queue }
    }

    fn texture(
        &self,
        format: wgpu::TextureFormat,
        bytes: &[u8],
        size: [u32; 2],
    ) -> wgpu::TextureView {
        self.device
            .create_texture_with_data(
                &self.queue,
                &wgpu::TextureDescriptor {
                    texture_binding_view_dimension: None,
                    label: Some("Depth test source"),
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

    pub fn render(&self, layers: &[Layer]) -> Vec<[u8; 4]> {
        self.render_sized(layers, [SIDE; 2])
    }

    fn render_sized(&self, layers: &[Layer], size: [u32; 2]) -> Vec<[u8; 4]> {
        self.render_sized_zoom(layers, size, 1.0)
    }

    fn render_sized_zoom(&self, layers: &[Layer], size: [u32; 2], zoom: f32) -> Vec<[u8; 4]> {
        let camera = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Depth test camera"),
                contents: bytemuck::bytes_of(&CameraUniform {
                    screen_size: [size[0] as f32, size[1] as f32],
                    camera_pos: [0.0; 2],
                    zoom,
                    world_origin_y: -100.0,
                    world_height: 256.0,
                    _pad: 0.0,

                    native_z_origin_y: 0.0,
                    native_z_pan: 0.0,
                    subpixel_offset: [0.0; 2],
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let depth_pages = self.texture(wgpu::TextureFormat::R32Uint, &[0; 4], [1, 1]);
        let (neutral_a, neutral_a_uniform) =
            super::shroud_buffer::neutral_gpu_source(&self.device, &self.queue);
        let neutral_smooth =
            super::smooth_lightmap::neutral_gpu_source(&self.device, &self.queue);
        let sampler = self
            .device
            .create_sampler(&wgpu::SamplerDescriptor::default());
        let linear = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Depth test output"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Depth test shared Z"),
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            ..color_descriptor(size)
        });
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());

        for (index, layer) in layers.iter().enumerate() {
            let module = self
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Production tactical shader under test"),
                    source: wgpu::ShaderSource::Wgsl(layer.shader.source().into()),
                });
            let pipeline = self
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Offscreen tactical shader harness"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some(if matches!(layer.shader, Shader::Batch) {
                            "vs_depth"
                        } else {
                            "vs_main"
                        }),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: size_of::<SpriteInstance>() as u64,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &crate::render::batch::SPRITE_INSTANCE_ATTRIBUTES,
                        })],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some(if matches!(layer.shader, Shader::SpriteWrite) {
                            "fs_write"
                        } else {
                            "fs_main"
                        }),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: FORMAT,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: Default::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(layer.shader.writes_depth()),
                        // TMP leaf 0x547CF0 admits equality. Ordinary SHP leaves
                        // 0x494B60/0x497FD0 and building leaves 0x4958D0/0x4990E0
                        // use strict less-than. This exercises those contracts,
                        // not production BatchRenderer's pipeline selection.
                        depth_compare: Some(if matches!(layer.shader, Shader::Terrain) {
                            wgpu::CompareFunction::LessEqual
                        } else {
                            wgpu::CompareFunction::Less
                        }),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                });
            let voxel = matches!(layer.shader, Shader::Voxel);
            let mut camera_entries = vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&neutral_a),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: neutral_a_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&neutral_smooth.view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&neutral_smooth.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: neutral_smooth.uniform.as_entire_binding(),
                },
            ];
            if voxel {
                camera_entries.push(wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&depth_pages),
                });
            }
            let camera_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Depth test camera group"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &camera_entries,
            });
            let color_source = if voxel {
                self.texture(
                    wgpu::TextureFormat::R8Uint,
                    &layer.indices,
                    layer.source_size,
                )
            } else if let Some(rows) = &layer.palette_rows {
                self.texture(
                    wgpu::TextureFormat::Rgba8Unorm,
                    rows,
                    [256, (rows.len() / 1024) as u32],
                )
            } else {
                // Tile pages are encoded, like production's; RGBA pages are sRGB.
                self.texture(
                    if matches!(layer.shader, Shader::Terrain) {
                        wgpu::TextureFormat::Rgba8Unorm
                    } else {
                        wgpu::TextureFormat::Rgba8UnormSrgb
                    },
                    &layer.rgba,
                    layer.source_size.map(|side| side << u32::from(layer.twin)),
                )
            };
            let z_source = self.texture(
                wgpu::TextureFormat::R8Unorm,
                &layer.z_bytes,
                layer.source_size,
            );
            // A voxel page's HD indices (`sprite_voxel_shader.wgsl`): none,
            // the 1x1 placeholder production binds where a page has no HD.
            let voxel_hd = self.texture(wgpu::TextureFormat::R8Uint, &[0], [1, 1]);
            let mut texture_entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&color_source),
            }];
            texture_entries.push(if voxel {
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&voxel_hd),
                }
            } else {
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(if layer.twin {
                        &linear
                    } else {
                        &sampler
                    }),
                }
            });
            let terrain_mip_placeholder = matches!(layer.shader, Shader::Terrain).then(|| {
                (
                    self.texture(wgpu::TextureFormat::Rgba8Unorm, &[0; 4], [1, 1]),
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Depth test zdepth mip uniform"),
                            contents: bytemuck::cast_slice(&[0.0f32; 4]),
                            usage: wgpu::BufferUsages::UNIFORM,
                        }),
                )
            });
            if let Some((mip_view, mip_uniform)) = &terrain_mip_placeholder {
                texture_entries.push(wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&z_source),
                });
                texture_entries.push(wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(mip_view),
                });
                texture_entries.push(wgpu::BindGroupEntry {
                    binding: 4,
                    resource: mip_uniform.as_entire_binding(),
                });
            }
            // The actual indexed shader takes non-remap byte 33 from the
            // palette and byte 16 from house row 1. Row 0 is deliberately red.
            // Its declared sampler is unused by textureLoad, so the automatic
            // pipeline layout contains only the two live texture bindings.
            let mut palette_bytes = vec![0; 256 * 4];
            palette_bytes[33 * 4..34 * 4].copy_from_slice(&layer.rgba[..4]);
            if let Some(bytes) = &layer.palette_override {
                palette_bytes.clone_from(bytes);
            }
            let palette = self.texture(wgpu::TextureFormat::Rgba8Unorm, &palette_bytes, [256, 1]);
            let ramp_bytes = if layer.palette_override.is_some() {
                palette_bytes[16 * 4..32 * 4].repeat(2)
            } else {
                [RED.repeat(16), GREEN.repeat(16)].concat()
            };
            let house_ramp = self.texture(wgpu::TextureFormat::Rgba8Unorm, &ramp_bytes, [16, 2]);
            let voxel_palette_group = voxel.then(|| {
                self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Depth test indexed VXL palette and house ramp"),
                    layout: &pipeline.get_bind_group_layout(2),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&palette),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&house_ramp),
                        },
                    ],
                })
            });
            // TMP uses its packed depth plane; VXL already uploaded the indexed
            // source at binding 0. Do not manufacture an unused SHP plane from
            // Layer::solid's default dimensions for resized TMP fixtures.
            let index_source = matches!(
                layer.shader,
                Shader::Batch | Shader::SpriteRead | Shader::SpriteWrite
            )
            .then(|| {
                self.texture(
                    wgpu::TextureFormat::R8Uint,
                    &layer.indices,
                    layer.source_size,
                )
            });
            if let Some(index_source) = &index_source {
                texture_entries.push(wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(index_source),
                });
            }
            // The SHP blitters' page also binds a picture HD binding's house
            // layer and house ramps (`sprite_source.wgsl`): the placeholders an
            // ordinary page binds.
            let hd_placeholders = index_source.is_some().then(|| {
                (
                    self.texture(wgpu::TextureFormat::Rg8Unorm, &[0; 2], [1, 1]),
                    self.texture(wgpu::TextureFormat::Rgba8Unorm, &[0; 4], [1, 1]),
                )
            });
            if let Some((house, low_page)) = &hd_placeholders {
                texture_entries.push(wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(house),
                });
                texture_entries.push(wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(low_page),
                });
            }
            let texture_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Depth test source group"),
                layout: &pipeline.get_bind_group_layout(1),
                entries: &texture_entries,
            });
            let skip_table = self.texture(
                wgpu::TextureFormat::R8Uint,
                if layer.skip_rows.is_empty() {
                    &[0]
                } else {
                    &layer.skip_rows
                },
                [layer.skip_rows.len().max(1) as u32, 1],
            );
            let zshape_group = matches!(layer.shader, Shader::SpriteRead | Shader::SpriteWrite)
                .then(|| {
                    self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Depth test zshape group"),
                        layout: &pipeline.get_bind_group_layout(2),
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&z_source),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&skip_table),
                            },
                        ],
                    })
                });
            let instances = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Production SpriteInstance bytes"),
                    contents: bytemuck::bytes_of(&layer.instance),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Depth shader regression draw"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: if index == 0 {
                            wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: if index == 0 {
                            wgpu::LoadOp::Clear(super::native_z::STORED_DEPTH_CLEAR)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &camera_group, &[]);
            pass.set_bind_group(1, &texture_group, &[]);
            if let Some(group) = &zshape_group {
                pass.set_bind_group(2, group, &[]);
            }
            if let Some(group) = &voxel_palette_group {
                pass.set_bind_group(2, group, &[]);
            }
            pass.set_vertex_buffer(0, instances.slice(..));
            pass.draw(0..6, 0..1);
        }

        let readback = PendingTextureReadback::encode(
            &self.device,
            &mut encoder,
            &color,
            FORMAT,
            size[0],
            size[1],
        )
        .expect("encode offscreen readback");
        let submission = self.queue.submit([encoder.finish()]);
        readback
            .finish(&self.device, submission, Duration::from_secs(10))
            .expect("read actual GPU pixels")
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bgra| [bgra[2], bgra[1], bgra[0], bgra[3]])
            .collect()
    }
}

fn extent(size: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size[0],
        height: size[1],
        depth_or_array_layers: 1,
    }
}

fn color_descriptor(size: [u32; 2]) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: None,
        size: extent(size),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    }
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn building_depth_mask_trims_the_extent_without_moving_the_draw_point() {
    let gpu = Gpu::new();
    for extended in [true, false] {
        for (dx, dy) in [(2_i32, 1_i32), (-2, -1), (0, 0), (0, 8), (9, 0)] {
            let mut body = Layer::solid(Shader::SpriteWrite, BLUE, -1.0);
            body.instance.z_gradient = super::native_z::pack_building_z_gradient(true, extended)
                | super::native_z::shp_frame_flag(extended);
            body.instance.zshape_origin = [dx as f32, dy as f32];
            body.z_bytes.fill(128);
            body.hole(2, 1);
            let pixels = gpu.render(&[body]);
            for y in 0..SIDE {
                for x in 0..SIDE {
                    // Compressed rows keep the original sprite origin. Raw
                    // frames start with the intersected source rectangle.
                    let source = if extended {
                        (x, y)
                    } else {
                        (x + dx.max(0) as u32, y + dy.max(0) as u32)
                    };
                    let draws = x + dx.unsigned_abs() < SIDE
                        && y + dy.unsigned_abs() < SIDE
                        && source != (2, 1);
                    assert_eq!(
                        pixels[(y * SIDE + x) as usize],
                        if draws { BLUE } else { [0, 0, 0, 255] },
                        "extended={extended}, mask offset ({dx},{dy}), pixel ({x},{y})"
                    );
                }
            }
        }
    }
}

#[test]
fn yard_pad_shift_matches_the_production_sprite_shader() {
    use super::native_z::Z_GRADIENT_YARD_PAD_SHIFT;

    // Check the instance/shader contract even on machines without an adapter.
    let source = Shader::SpriteWrite.source();
    let source =
        format!("{source}\nconst_assert Z_GRADIENT_YARD_PAD_SHIFT == {Z_GRADIENT_YARD_PAD_SHIFT}u;");
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(&source)));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .expect("validate the assembled SHP shader");
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn yard_pad_beats_the_cliff_without_covering_its_animation_or_nearer_units() {
    let gpu = Gpu::new();
    for fixed in [false, true] {
        let mut yard = Layer::solid(Shader::SpriteWrite, BLUE, -2.0);
        yard.instance.z_gradient = super::native_z::pack_building_z_gradient(true, true);
        // The eight-row body starts at -9 relative to the default depth.
        // Recessed corners lose to a cliff at -6. A raised detail at -13
        // must keep its depth against an animation at -14.
        yard.z_bytes.fill(128 - 14);
        yard.z_bytes[1] = 128 + 4;
        yard.z_bytes[2] = 128 + 4;
        let cliff = Layer::solid(Shader::Terrain, RED, -6.0);
        let mut layers = vec![cliff, yard.clone()];
        if fixed {
            // Only the left half of this eight-pixel mask meets the cliff.
            yard.shader = Shader::SpriteRead;
            yard.instance.z_gradient |= 1 << (super::native_z::Z_GRADIENT_YARD_PAD_SHIFT + 4);
            layers.push(yard);
        }
        let mut front = Layer::solid(Shader::SpriteRead, GREEN, -14.0);
        front.hole(0, 0);
        front.hole(2, 0);
        front.hole(3, 0);
        front.hole(4, 0);
        let mut behind_detail = Layer::solid(Shader::SpriteRead, RED, -11.0);
        behind_detail.hole(0, 0);
        behind_detail.hole(4, 0);
        behind_detail.hole(3, 0);
        // This unit beats the cliff but would lose to the corrected corner
        // if the overlay wrote its own depth.
        let mut unit = Layer::solid(Shader::SpriteRead, GREEN, -8.0);
        for x in [0, 1, 2, 4] {
            unit.hole(x, 0);
        }
        layers.extend([behind_detail, front, unit]);
        let pixels = gpu.render(&layers);
        assert_eq!(pixels[0], if fixed { BLUE } else { RED }, "pad corner");
        assert_eq!(pixels[1], GREEN, "animation over the body");
        assert_eq!(pixels[2], BLUE, "raised detail");
        assert_eq!(pixels[3], GREEN, "unit in front of the corner");
        assert_eq!(pixels[4], RED, "unaffected side");
    }
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn a_clipped_roof_uses_the_shorter_depth_seed_and_original_mask_address() {
    let gpu = Gpu::new();
    let mut body = Layer::solid(Shader::SpriteWrite, BLUE, -1.0);
    body.instance.z_gradient = super::native_z::pack_building_z_gradient(true, true);
    body.instance.zshape_origin = [2.0, 1.0];
    body.z_bytes.fill(128);
    body.z_bytes[0] = 129;
    body.z_bytes[SIDE as usize - 1] = 129;
    // The overlap is seven rows high. At adjustment -1 the seed is
    // DEFAULT_Z - 7. Only a positive depth byte beats terrain at that depth.
    let pixels = gpu.render(&[Layer::solid(Shader::Terrain, RED, -7.0), body]);
    for y in 0..SIDE {
        for x in 0..SIDE {
            // Column one on row two reads the last byte of the first
            // mask row. Pixels before the start of the mask stay neutral.
            let closer = matches!((x, y), (2, 1) | (1, 2));
            assert_eq!(
                pixels[(y * SIDE + x) as usize],
                if closer { BLUE } else { RED },
                "depth at ({x},{y})"
            );
        }
    }
}

#[test]
#[ignore = "requires a wgpu adapter; run explicitly"]
fn shaped_sprites_use_original_gradient_seed() {
    let native = crate::test_fixture::json("tools/spatial_oracle/ore_shape_clip.json");
    let gpu = Gpu::new();
    for gradient in 0..=2 {
        let row = native["shape_seeds"]
            .as_array()
            .expect("original seed controls")
            .iter()
            .find(|row| {
                row["gradient"].as_u64() == Some(gradient)
                    && row["screen_top"].as_i64() == Some(0)
                    && row["height"].as_u64() == Some(u64::from(SIDE))
                    && row["z_adjust"].as_i64() == Some(-1)
            })
            .expect("original 8-row shape seed");
        let seed = row["seed"].as_i64().expect("native seed") as i32;
        let mut shape = Layer::solid(Shader::SpriteWrite, BLUE, -1.0);
        shape.instance.z_gradient = gradient as u32 | Z_GRADIENT_ZSHAPE_FLAG;
        shape.z_bytes.fill(128);
        for y in 0..SIDE {
            shape.z_bytes[(y * SIDE + 1) as usize] = 129;
            shape.z_bytes[(y * SIDE + 6) as usize] = 127;
        }
        let pixels = gpu.render(&[
            Layer::solid(
                Shader::Terrain,
                RED,
                (seed - super::native_z::DEFAULT_Z) as f32,
            ),
            shape,
        ]);
        for y in 0..SIDE {
            for x in 0..SIDE {
                assert_eq!(
                    pixels[(y * SIDE + x) as usize],
                    if x == 1 { BLUE } else { RED },
                    "native gradient{gradient} seed{seed}, shape admission at ({x},{y})"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a wgpu adapter; run explicitly"]
fn depth_sprite_preserves_batch_tint_and_opacity() {
    let gpu = Gpu::new();
    let mut ordinary = Layer::solid(Shader::Batch, [120, 160, 200, 255], -8.0);
    ordinary.instance.tint = [0.5, 1.3, 0.75];
    ordinary.instance.alpha = 0.75;
    ordinary.instance.draw_state = DrawState {
        fx_params: [0.6, 0.0, 1.0, 0.0],
        ..Default::default()
    };
    let baseline = gpu.render(std::slice::from_ref(&ordinary));
    ordinary.shader = Shader::SpriteRead;
    let depth_read = gpu.render(std::slice::from_ref(&ordinary));
    ordinary.shader = Shader::SpriteWrite;
    let depth_write = gpu.render(std::slice::from_ref(&ordinary));
    for (index, expected) in baseline.iter().enumerate() {
        for actual in [depth_read[index], depth_write[index]] {
            for channel in 0..4 {
                assert!(
                    actual[channel].abs_diff(expected[channel]) <= 1,
                    "depth pipeline changed batch color/opacity at pixel {index}: {actual:?} != {expected:?}"
                );
            }
        }
    }
    // Ensure the test isn't vacuously comparing empty images.
    assert!(
        baseline
            .iter()
            .all(|pixel| pixel[0] > 10 && pixel[1] > 10 && pixel[2] > 10)
    );
}

#[test]
#[ignore = "requires a wgpu adapter; run explicitly"]
fn composite_rect_flag_uses_zshape_origin_without_view_clip() {
    use super::native_z::{
        DEFAULT_Z, Z_GRADIENT_COMPOSITE_RECT_FLAG, pack_voxel_z_gradient, pack_z_gradient,
        sprite_row_z,
    };

    let gpu = Gpu::new();
    let probe_y = 6u32;
    let probe_index = (probe_y * SIDE + 4) as usize;
    let z_composite = sprite_row_z(ZGradient::Vertical, 2, 20, 0, probe_y as i32 - 2);
    let z_padded = sprite_row_z(ZGradient::Vertical, 0, SIDE as i32, 0, probe_y as i32);
    assert!(z_composite + 1 < z_padded);
    let background = Layer::solid(Shader::Terrain, RED, (z_composite + 1 - DEFAULT_Z) as f32);

    let render_with_gradient = |z_gradient: u32| {
        let mut sprite = Layer::solid(Shader::SpriteRead, BLUE, 0.0);
        sprite.instance.z_gradient = z_gradient;
        sprite.instance.zshape_origin = [2.0, 20.0];
        sprite.instance.draw_state = DrawState {
            fx_params: [1.0, 0.0, 1.0, 5.0],
            ..Default::default()
        };
        gpu.render(&[background.clone(), sprite])[probe_index]
    };

    // Unclipped composite rect seeds from zshape_origin and ignores view height 5.
    assert_eq!(
        render_with_gradient(
            pack_z_gradient(ZGradient::Vertical, false) | Z_GRADIENT_COMPOSITE_RECT_FLAG
        ),
        BLUE
    );
    // Without the composite rect flag, zsprite_shader falls back to the padded quad.
    assert_eq!(
        render_with_gradient(pack_z_gradient(ZGradient::Vertical, false)),
        RED
    );
    // With the view-clip flag, fragments at y = 6 are clipped by view height 5.
    assert_eq!(
        render_with_gradient(pack_voxel_z_gradient(ZGradient::Vertical, false)),
        RED
    );
}

/// Native goldens contain no retail art: original gamemd palette/scanline
/// instructions were executed over a synthetic palette covering every channel
/// byte. Every N27/N53 row and 240..254 mask lane reaches the production WGSL
/// entrypoint with production vertex ABI, sRGB textures and framebuffer writes.
#[test]
#[ignore = "requires a wgpu adapter; run explicitly"]
fn native_palette_tables_match_all_ordinary_shader_pixels() {
    use super::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION;
    use super::palette_light::{PaletteLight, native_fixtures, native_row};
    let gpu = Gpu::new();
    let rgba: Vec<u8> = (0..=255u8)
        .flat_map(|i| [i, i.wrapping_mul(73), 255 - i, if i == 0 { 0 } else { 255 }])
        .collect();
    for fixture in native_fixtures() {
        for shader in [
            Shader::Batch,
            Shader::Terrain,
            Shader::SpriteRead,
            Shader::SpriteWrite,
            Shader::Voxel,
        ] {
            // TMP owns the ordinary mask; house exemption belongs to SHP/VXL.
            if fixture.house && matches!(shader, Shader::Terrain) {
                continue;
            }
            let layers: Vec<_> = (0..fixture.rows)
                .map(|row| {
                    let brightness = (0..=2000)
                        .find(|b| native_row(*b, 127, fixture.rows) == row)
                        .unwrap();
                    let mut layer = Layer::solid(shader, RED, 0.0);
                    layer.source_size = [256, 1];
                    layer.rgba.clone_from(&rgba);
                    layer.z_bytes = vec![0; 256];
                    layer.indices = (0..=255u8).collect();
                    layer.palette_override = Some(rgba.clone());
                    layer.instance.position = [0.0, row as f32];
                    layer.instance.size = [256.0, 1.0];
                    layer.instance.palette_light = if fixture.plain {
                        PaletteLight::plain(fixture.rows, brightness)
                    } else {
                        PaletteLight::new(fixture.rgb, fixture.rows, brightness, fixture.house)
                    };
                    layer
                })
                .collect();
            let actual = gpu.render_sized(&layers, [256, fixture.rows]);
            for (pixel, (got, bytes)) in actual
                .iter()
                .zip(fixture.bytes.as_chunks::<2>().0)
                .enumerate()
            {
                let word = if pixel % 256 == 0 {
                    0
                } else {
                    u16::from_le_bytes(*bytes)
                };
                let stored = [
                    ((word >> 11) as u8) << 3,
                    (((word >> 5) & 63) as u8) << 2,
                    ((word & 31) as u8) << 3,
                    255,
                ];
                let wanted = ACTIVE_RETAIL_RGB565_PRESENTATION.quantize_rgba8(stored);
                assert_eq!(
                    *got,
                    wanted,
                    "{shader:?}, rgb={:?}, N={}, mask={}, row={}, index={}",
                    fixture.rgb,
                    fixture.rows,
                    fixture.house,
                    pixel / 256,
                    pixel % 256
                );
            }
        }
    }
}

/// The colour word a draw's [`super::palette_light::PaletteLight`] carries
/// reaches every ordinary shader's pixels ORed into the native RGB565 word
/// after the conversion, as the tinted blitters OR it (`0x00494CD9`,
/// `0x00498293`, `0x004993C2`; `tools/superweapon_oracle.py` `blitters`),
/// and never reaches a source hole.
#[test]
#[ignore = "requires a wgpu adapter; run explicitly"]
fn colour_word_ors_into_every_ordinary_shader_pixel() {
    use super::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION;
    use super::palette_light::{PaletteLight, native_fixtures, native_row};
    let gpu = Gpu::new();
    let rgba: Vec<u8> = (0..=255u8)
        .flat_map(|i| [i, i.wrapping_mul(73), 255 - i, if i == 0 { 0 } else { 255 }])
        .collect();
    let fixture = native_fixtures()
        .into_iter()
        .find(|f| f.house && f.rows == 53)
        .unwrap();
    let row = 26;
    let brightness = (0..=2000)
        .find(|b| native_row(*b, 127, fixture.rows) == row)
        .unwrap();
    for colour in [0x0018u16, 0xE000, 0xE798] {
        for shader in [
            Shader::Batch,
            Shader::SpriteRead,
            Shader::SpriteWrite,
            Shader::Voxel,
        ] {
            let mut layer = Layer::solid(shader, RED, 0.0);
            layer.source_size = [256, 1];
            layer.rgba.clone_from(&rgba);
            layer.z_bytes = vec![0; 256];
            layer.indices = (0..=255u8).collect();
            layer.palette_override = Some(rgba.clone());
            layer.instance.size = [256.0, 1.0];
            layer.instance.palette_light =
                PaletteLight::new(fixture.rgb, fixture.rows, brightness, fixture.house)
                    .with_colour_word(colour);
            let actual = gpu.render_sized(&[layer], [256, 1]);
            for (index, got) in actual.iter().enumerate() {
                let offset = (row as usize * 256 + index) * 2;
                let word = if index == 0 {
                    0
                } else {
                    u16::from_le_bytes(fixture.bytes[offset..offset + 2].try_into().unwrap())
                        | colour
                };
                let stored = [
                    ((word >> 11) as u8) << 3,
                    (((word >> 5) & 63) as u8) << 2,
                    ((word & 31) as u8) << 3,
                    255,
                ];
                assert_eq!(
                    *got,
                    ACTIVE_RETAIL_RGB565_PRESENTATION.quantize_rgba8(stored),
                    "{shader:?}, colour {colour:#06x}, index {index}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter"]
fn native_shp_loader_atlas_palette_indices_reach_production_pixels() {
    let gpu = Gpu::new();
    let probe = super::sprite_atlas::native_palette_probe_page();
    let fixture = super::palette_light::native_fixtures()
        .into_iter()
        .find(|f| f.house && f.rows == 53 && f.rgb == [992, 768, 512])
        .unwrap();
    let profile = super::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION;
    for shader in [Shader::Batch, Shader::SpriteRead, Shader::SpriteWrite] {
        let mut layer = Layer::solid(shader, RED, 0.0);
        layer.palette_rows = Some(probe.palette_row.clone());
        layer.instance.source_palette = 1;
        layer.indices = probe.indices.clone();
        layer.source_size = probe.size;
        layer.z_bytes = vec![0; (probe.size[0] * probe.size[1]) as usize];
        layer.instance.size = [256.0, 1.0];
        layer.instance.uv_origin = [3.0 / 262.0, 1.0 / 3.0];
        layer.instance.uv_size = [256.0 / 262.0, 1.0 / 3.0];
        layer.instance.palette_light =
            super::palette_light::PaletteLight::new(fixture.rgb, 53, 1000, true);
        let actual = gpu.render_sized(&[layer], [256, 1]);
        for (i, got) in actual.iter().enumerate() {
            let offset = (26 * 256 + i) * 2;
            let word = if i == 0 {
                0
            } else {
                u16::from_le_bytes(fixture.bytes[offset..offset + 2].try_into().unwrap())
            };
            let expected = [
                profile.five_bit[((word >> 11) & 31) as usize],
                profile.six_bit[((word >> 5) & 63) as usize],
                profile.five_bit[(word & 31) as usize],
                255,
            ];
            assert_eq!(*got, expected, "{shader:?}, source index {i}");
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter"]
fn indexed_shp_pages_draw_the_pixels_their_rgba_pages_drew() {
    // The probe page through each SHP shader: once from the RGBA that
    // `ShpFile::frame_to_rgba` converts its frame to, once from its indices
    // and palette row. The row sits behind a decoy row, so the row selection
    // is exercised. The precomposed path and a native palette conversion must
    // both agree pixel for pixel, holes included. Index 204 holds raw 63,0,63
    // (252,0,252), as retail UNITTEM.PAL does; no converter keys it
    // (ConvertClass 0x0048E740 -> 0x004BBB00), so both paths draw it.
    const MAGENTA: u8 = 204;
    let gpu = Gpu::new();
    let probe = super::sprite_atlas::palette_probe_page(
        &crate::assets::pal_file::Palette::from_rgb(|index| {
            if index == MAGENTA {
                [252, 0, 252]
            } else {
                super::sprite_atlas::native_probe_rgb(index)
            }
        }),
    );
    let magenta_pixel = (probe.size[0] + 3 + u32::from(MAGENTA)) as usize;
    assert_eq!(probe.indices[magenta_pixel], MAGENTA);
    let rows = [vec![255; 1024], probe.palette_row.clone()].concat();
    let fixture = super::palette_light::native_fixtures()
        .into_iter()
        .find(|f| f.house && f.rows == 53 && f.rgb == [992, 768, 512])
        .unwrap();
    for shader in [Shader::Batch, Shader::SpriteRead, Shader::SpriteWrite] {
        for palette_light in [
            super::palette_light::PaletteLight::default(),
            super::palette_light::PaletteLight::new(fixture.rgb, 53, 1000, true),
        ] {
            let mut rgba = Layer::solid(shader, RED, 0.0);
            rgba.rgba = probe.rgba.clone();
            rgba.indices = probe.indices.clone();
            rgba.source_size = probe.size;
            rgba.z_bytes = vec![0; (probe.size[0] * probe.size[1]) as usize];
            rgba.instance.size = probe.size.map(|v| v as f32);
            rgba.instance.palette_light = palette_light;
            let mut indexed = rgba.clone();
            indexed.palette_rows = Some(rows.clone());
            indexed.instance.source_palette = 2;
            let drawn = gpu.render_sized(&[indexed], probe.size);
            assert_eq!(
                drawn,
                gpu.render_sized(&[rgba], probe.size),
                "{shader:?}, {palette_light:?}"
            );
            let magenta = drawn[magenta_pixel];
            assert!(
                magenta[0] > 0 && magenta[2] > 0,
                "{shader:?}, {palette_light:?}: index {MAGENTA} drew {magenta:?}"
            );
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter"]
fn indexed_shp_zoom_out_filters_in_linear_light_without_bleed() {
    // Indexed SHP sprites (buildings, animations, infantry) must stay pixel-exact
    // at 100% zoom, average in linear light below 100% (50%, 25%, and 12.5% with
    // the rotated 4x4 grid avoiding stripe/checkerboard parity lock), preserve
    // crisp index-0 cutouts, and never bleed across a 0-padding slot boundary.
    let gpu = Gpu::new();
    const ATLAS_W: u32 = 64;
    const ATLAS_H: u32 = 32;
    const SLOT_W: u32 = 32;
    const SLOT_H: u32 = 32;
    const CUTOUT_ROWS: u32 = 4;

    // Row 1 (decoy): solid green; Row 2 (active): index 1 = black, 2 = white, 3 = magenta.
    let mut rows = vec![0u8; 2 * 256 * 4];
    for i in 0..256 {
        let base = i * 4;
        rows[base..base + 4].copy_from_slice(&[0, 255, 0, 255]);
    }
    let row2 = 256 * 4;
    rows[row2 + 4..row2 + 8].copy_from_slice(&[0, 0, 0, 255]);
    rows[row2 + 8..row2 + 12].copy_from_slice(&[255, 255, 255, 255]);
    rows[row2 + 12..row2 + 16].copy_from_slice(&[255, 0, 255, 255]);

    for (pattern_name, is_stripes) in [("checkerboard", false), ("vertical_stripes", true)] {
        let mut indices = vec![0u8; (ATLAS_W * ATLAS_H) as usize];
        for y in 0..ATLAS_H {
            for x in 0..ATLAS_W {
                let idx = (y * ATLAS_W + x) as usize;
                if x < SLOT_W {
                    if y < CUTOUT_ROWS {
                        indices[idx] = 0;
                    } else if is_stripes {
                        indices[idx] = if x % 2 == 0 { 1 } else { 2 };
                    } else {
                        indices[idx] = if (x + y) % 2 == 0 { 1 } else { 2 };
                    }
                } else {
                    // Adjacent sprite packed with 0-pixel padding: bright magenta.
                    indices[idx] = 3;
                }
            }
        }

        let make_layer = |shader: Shader| {
            let mut layer = Layer::solid(shader, RED, 0.0);
            layer.indices = indices.clone();
            layer.source_size = [ATLAS_W, ATLAS_H];
            layer.z_bytes = vec![0; (ATLAS_W * ATLAS_H) as usize];
            layer.palette_rows = Some(rows.clone());
            layer.instance.source_palette = 2;
            layer.instance.uv_origin = [0.0, 0.0];
            layer.instance.uv_size = [SLOT_W as f32 / ATLAS_W as f32, 1.0];
            layer.instance.size = [SLOT_W as f32, SLOT_H as f32];
            layer
        };

        let mut backdrop = Layer::solid(Shader::Batch, BLUE, 0.0);
        backdrop.instance.size = [SLOT_W as f32, SLOT_H as f32];

        for shader in [Shader::Batch, Shader::SpriteRead, Shader::SpriteWrite] {
            // 100% zoom: exact cutout (revealing blue backdrop) and exact 0/255 pattern.
            let exact = gpu.render_sized_zoom(
                &[backdrop.clone(), make_layer(shader)],
                [SLOT_W, SLOT_H],
                1.0,
            );
            for y in 0..SLOT_H {
                for x in 0..SLOT_W {
                    let px = exact[(y * SLOT_W + x) as usize];
                    if y < CUTOUT_ROWS {
                        assert_eq!(px, BLUE, "{pattern_name} {shader:?} 100% cutout ({x},{y})");
                    } else {
                        let expect = if is_stripes {
                            if x % 2 == 0 { 0 } else { 255 }
                        } else if (x + y) % 2 == 0 {
                            0
                        } else {
                            255
                        };
                        assert_eq!(
                            px,
                            [expect, expect, expect, 255],
                            "{pattern_name} {shader:?} 100% pixel ({x},{y})"
                        );
                    }
                }
            }

            // 50%, 25%, and 12.5% zoom: smooth linear-light average (~188),
            // crisp cutout at y=0 (at 50%/25%), and zero magenta bleed on the right edge.
            for (zoom, out_size, check_cutout_y0) in [
                (0.5_f32, [SLOT_W / 2, SLOT_H / 2], true),
                (0.25_f32, [SLOT_W / 4, SLOT_H / 4], true),
                (0.125_f32, [SLOT_W / 8, SLOT_H / 8], false),
            ] {
                let drawn = gpu.render_sized_zoom(
                    &[backdrop.clone(), make_layer(shader)],
                    out_size,
                    zoom,
                );
                if check_cutout_y0 {
                    for x in 0..out_size[0] {
                        assert_eq!(
                            drawn[x as usize], BLUE,
                            "{pattern_name} {shader:?} zoom {zoom} cutout row ({x},0)"
                        );
                    }
                }
                let start_y = ((CUTOUT_ROWS as f32 * zoom).ceil() as u32).max(1);
                for y in start_y..out_size[1] {
                    for x in 0..out_size[0] {
                        let px = drawn[(y * out_size[0] + x) as usize];
                        assert_eq!(
                            px[3], 255,
                            "{pattern_name} {shader:?} zoom {zoom} solid ({x},{y})"
                        );
                        // Linear-light 50/50 mix of 0 and 255 is srgb_encode(0.5) ≈ 188.
                        assert!(
                            (183..=193).contains(&px[0])
                                && (183..=193).contains(&px[1])
                                && (183..=193).contains(&px[2]),
                            "{pattern_name} {shader:?} zoom {zoom} expected linear-light ~188 at ({x},{y}), got {px:?}"
                        );
                        // Neutral grey proves zero magenta bleed from adjacent slot
                        // and zero green bleed from decoy palette row 1.
                        assert!(
                            px[0].abs_diff(px[1]) <= 1 && px[1].abs_diff(px[2]) <= 1,
                            "{pattern_name} {shader:?} zoom {zoom} bleed detected at ({x},{y}): {px:?}"
                        );
                    }
                }
            }
        }
    }

    // Non-dyadic odd dimensions (37x29), horizontally flipped uv_size (< 0),
    // and fractional zooms (0.75, 1/2.3) stay smooth, neutral, and bleed-free.
    const ODD_W: u32 = 37;
    const ODD_H: u32 = 29;
    let mut odd_indices = vec![3u8; (ATLAS_W * ATLAS_H) as usize];
    for y in 0..ODD_H {
        for x in 0..ODD_W {
            odd_indices[(y * ATLAS_W + x) as usize] = if (x + y) % 2 == 0 { 1 } else { 2 };
        }
    }
    let mut odd_layer = Layer::solid(Shader::SpriteWrite, RED, 0.0);
    odd_layer.indices = odd_indices;
    odd_layer.source_size = [ATLAS_W, ATLAS_H];
    odd_layer.z_bytes = vec![0; (ATLAS_W * ATLAS_H) as usize];
    odd_layer.palette_rows = Some(rows);
    odd_layer.instance.source_palette = 2;
    odd_layer.instance.uv_origin = [ODD_W as f32 / ATLAS_W as f32, 0.0];
    odd_layer.instance.uv_size = [-(ODD_W as f32) / ATLAS_W as f32, ODD_H as f32 / ATLAS_H as f32];
    odd_layer.instance.size = [ODD_W as f32, ODD_H as f32];

    for (zoom, out_size) in [
        (0.75_f32, [28u32, 22]),
        (0.5_f32, [19u32, 15]),
        (1.0_f32 / 2.3, [16u32, 13]),
    ] {
        let drawn = gpu.render_sized_zoom(&[odd_layer.clone()], out_size, zoom);
        // Check interior pixels away from clipped outer half-pixel edges.
        for y in 1..out_size[1] - 1 {
            for x in 1..out_size[0] - 1 {
                let px = drawn[(y * out_size[0] + x) as usize];
                assert!(
                    px[0].abs_diff(px[1]) <= 1 && px[1].abs_diff(px[2]) <= 1,
                    "odd flipped zoom {zoom} bleed at ({x},{y}): {px:?}"
                );
                // Smoothly filtered away from pure 0/255 aliasing.
                assert!(
                    (120..=230).contains(&px[0]),
                    "odd flipped zoom {zoom} expected filtered grey at ({x},{y}), got {px:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a GPU adapter"]
fn voxel_zoom_out_filters_in_linear_light_with_house_ramps_and_no_bleed() {
    // Voxel units (`sprite_voxel_shader.wgsl`) must stay pixel-exact at >=100%
    // zoom (and inside zoom slack), filter smoothly in linear light below 100%
    // (50%, 25%, 12.5%) for both palette indices and house-color ramps without
    // bleeding across 0-padding slot boundaries, and keep shadows and sinking
    // waterline clips intact.
    let gpu = Gpu::new();
    const ATLAS_W: u32 = 64;
    const ATLAS_H: u32 = 32;
    const SLOT_X: u32 = 16;
    const SLOT_W: u32 = 32;
    const SLOT_H: u32 = 32;
    const CUTOUT_ROWS: u32 = 4;
    const BLACK_IDX: u8 = 33;
    const WHITE_IDX: u8 = 34;
    const MAGENTA_IDX: u8 = 35;
    const HOUSE_IDX: u8 = 16;

    let mut palette = vec![0u8; 256 * 4];
    palette[usize::from(BLACK_IDX) * 4..usize::from(BLACK_IDX) * 4 + 4]
        .copy_from_slice(&[0, 0, 0, 255]);
    palette[usize::from(WHITE_IDX) * 4..usize::from(WHITE_IDX) * 4 + 4]
        .copy_from_slice(&[255, 255, 255, 255]);
    palette[usize::from(MAGENTA_IDX) * 4..usize::from(MAGENTA_IDX) * 4 + 4]
        .copy_from_slice(&[255, 0, 255, 255]);

    let mut backdrop = Layer::solid(Shader::Batch, BLUE, 0.0);
    backdrop.instance.size = [SLOT_W as f32, SLOT_H as f32];

    for (pattern_name, is_stripes) in [("checkerboard", false), ("vertical_stripes", true)] {
        let mut indices = vec![0u8; (ATLAS_W * ATLAS_H) as usize];
        for y in 0..ATLAS_H {
            for x in 0..ATLAS_W {
                let idx = (y * ATLAS_W + x) as usize;
                if (SLOT_X..SLOT_X + SLOT_W).contains(&x) {
                    let lx = x - SLOT_X;
                    if y < CUTOUT_ROWS {
                        indices[idx] = 0;
                    } else if is_stripes {
                        indices[idx] = if lx % 2 == 0 { BLACK_IDX } else { WHITE_IDX };
                    } else {
                        indices[idx] = if (lx + y) % 2 == 0 {
                            BLACK_IDX
                        } else {
                            WHITE_IDX
                        };
                    }
                } else {
                    // Adjacent voxel poses packed with 0-pixel padding on BOTH sides: bright magenta.
                    indices[idx] = MAGENTA_IDX;
                }
            }
        }

        let mut voxel = Layer::solid(Shader::Voxel, RED, 0.0);
        voxel.indices = indices;
        voxel.z_bytes = vec![0; (ATLAS_W * ATLAS_H) as usize];
        voxel.source_size = [ATLAS_W, ATLAS_H];
        voxel.palette_override = Some(palette.clone());
        voxel.instance.uv_origin = [SLOT_X as f32 / ATLAS_W as f32, 0.0];
        voxel.instance.uv_size = [SLOT_W as f32 / ATLAS_W as f32, 1.0];
        voxel.instance.size = [SLOT_W as f32, SLOT_H as f32];

        // 1. 100% zoom and slack stay pixel-exact with crisp cutout.
        for zoom in [1.0_f32, 1.0 - 5e-5] {
            let exact = gpu.render_sized_zoom(
                &[backdrop.clone(), voxel.clone()],
                [SLOT_W, SLOT_H],
                zoom,
            );
            for y in 0..SLOT_H {
                for x in 0..SLOT_W {
                    let px = exact[(y * SLOT_W + x) as usize];
                    if y < CUTOUT_ROWS {
                        assert_eq!(px, BLUE, "{pattern_name} zoom {zoom} cutout ({x},{y})");
                    } else {
                        let expect = if is_stripes {
                            if x % 2 == 0 { 0 } else { 255 }
                        } else if (x + y) % 2 == 0 {
                            0
                        } else {
                            255
                        };
                        assert_eq!(
                            px,
                            [expect, expect, expect, 255],
                            "{pattern_name} zoom {zoom} pixel ({x},{y})"
                        );
                    }
                }
            }
        }

        // 2. 200% zoom stays pixel-exact 2x2 blocks.
        let zoom2 = gpu.render_sized_zoom(
            &[backdrop.clone(), voxel.clone()],
            [SLOT_W * 2, SLOT_H * 2],
            2.0,
        );
        let row = (CUTOUT_ROWS * 2) as usize;
        let p0 = zoom2[row * (SLOT_W * 2) as usize];
        let p1 = zoom2[row * (SLOT_W * 2) as usize + 1];
        let p2 = zoom2[row * (SLOT_W * 2) as usize + 2];
        assert_eq!(p0, [0, 0, 0, 255]);
        assert_eq!(p1, [0, 0, 0, 255]);
        assert_eq!(p2, [255, 255, 255, 255]);

        // 3. 50%, 25%, and 12.5% zoom: smooth linear-light average (~188),
        // crisp cutout, and zero magenta bleed across BOTH left and right slot
        // boundaries (including a shifted quad whose right edge crosses SLOT_X + SLOT_W).
        let mut shifted_voxel = voxel.clone();
        shifted_voxel.instance.position = [1.0, 0.0];
        for (zoom, out_size, check_cutout_y0) in [
            (0.5_f32, [SLOT_W / 2, SLOT_H / 2], true),
            (0.25_f32, [SLOT_W / 4, SLOT_H / 4], true),
            (0.125_f32, [SLOT_W / 8, SLOT_H / 8], false),
        ] {
            let drawn =
                gpu.render_sized_zoom(&[backdrop.clone(), voxel.clone()], out_size, zoom);
            if check_cutout_y0 {
                for x in 0..out_size[0] {
                    assert_eq!(
                        drawn[x as usize], BLUE,
                        "{pattern_name} zoom {zoom} cutout ({x},0)"
                    );
                }
            }
            let start_y = ((CUTOUT_ROWS as f32 * zoom).ceil() as u32).max(1);
            for y in start_y..out_size[1] {
                for x in 0..out_size[0] {
                    let px = drawn[(y * out_size[0] + x) as usize];
                    assert!(
                        (183..=193).contains(&px[0])
                            && (183..=193).contains(&px[1])
                            && (183..=193).contains(&px[2]),
                        "{pattern_name} zoom {zoom} expected linear-light ~188 at ({x},{y}), got {px:?}"
                    );
                    assert!(
                        px[0].abs_diff(px[1]) <= 1 && px[1].abs_diff(px[2]) <= 1,
                        "{pattern_name} zoom {zoom} bleed at ({x},{y}): {px:?}"
                    );
                }
            }

            // Shifted right-boundary straddle check: every drawn pixel stays neutral.
            let shifted_out =
                gpu.render_sized_zoom(&[shifted_voxel.clone()], [out_size[0] + 1, out_size[1]], zoom);
            for y in start_y..out_size[1] {
                for x in 0..=out_size[0] {
                    let px = shifted_out[(y * (out_size[0] + 1) + x) as usize];
                    if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                        assert!(
                            px[0].abs_diff(px[1]) <= 1 && px[1].abs_diff(px[2]) <= 1,
                            "{pattern_name} shifted zoom {zoom} right-edge bleed at ({x},{y}): {px:?}"
                        );
                    }
                }
            }
        }
    }

    // 4. House-color ramp mixing (index 16 on remap_row 1 = GREEN, decoy row 0 = RED)
    // alternating with black hull (index 33): blends in linear light to [0, ~188, 0]
    // across 3x3 (50%), 5x5 (25%), and 4x4 rotated grid (12.5%) branches.
    let mut house_indices = vec![0u8; (SLOT_W * SLOT_H) as usize];
    for y in 0..SLOT_H {
        for x in 0..SLOT_W {
            house_indices[(y * SLOT_W + x) as usize] =
                if (x + y) % 2 == 0 { BLACK_IDX } else { HOUSE_IDX };
        }
    }
    let mut house_voxel = Layer::solid(Shader::Voxel, [0, 0, 0, 255], 0.0);
    house_voxel.indices = house_indices;
    house_voxel.z_bytes = vec![0; (SLOT_W * SLOT_H) as usize];
    house_voxel.source_size = [SLOT_W, SLOT_H];
    house_voxel.instance.size = [SLOT_W as f32, SLOT_H as f32];
    house_voxel.instance.draw_state.remap_row = 1;
    house_voxel.instance.source_palette = 0;

    for (zoom, out_size) in [
        (0.5_f32, [SLOT_W / 2, SLOT_H / 2]),
        (0.25_f32, [SLOT_W / 4, SLOT_H / 4]),
        (0.125_f32, [SLOT_W / 8, SLOT_H / 8]),
    ] {
        let drawn = gpu.render_sized_zoom(&[house_voxel.clone()], out_size, zoom);
        for y in 0..out_size[1] {
            for x in 0..out_size[0] {
                let px = drawn[(y * out_size[0] + x) as usize];
                assert_eq!(px[0], 0, "house zoom {zoom} leaked decoy red row at ({x},{y}): {px:?}");
                assert!(
                    (183..=193).contains(&px[1]),
                    "house zoom {zoom} expected green ~188 at ({x},{y}), got {px:?}"
                );
                assert_eq!(px[2], 0, "house zoom {zoom} blue channel at ({x},{y}): {px:?}");
            }
        }
    }

    // 5. Odd non-dyadic dimensions (37x29), horizontally flipped uv_size (< 0),
    // and fractional zooms (0.75, 0.5, 1/2.3) stay smooth, neutral, and bleed-free
    // across EVERY drawn pixel including x=0 and y=out_size[1]-1 (whose unclamped
    // footprints cross the adjacent magenta border at x=37 and y=29).
    const ODD_W: u32 = 37;
    const ODD_H: u32 = 29;
    let mut odd_indices = vec![MAGENTA_IDX; (ATLAS_W * ATLAS_H) as usize];
    for y in 0..ODD_H {
        for x in 0..ODD_W {
            odd_indices[(y * ATLAS_W + x) as usize] =
                if (x + y) % 2 == 0 { BLACK_IDX } else { WHITE_IDX };
        }
    }
    let mut odd_voxel = Layer::solid(Shader::Voxel, RED, 0.0);
    odd_voxel.indices = odd_indices;
    odd_voxel.z_bytes = vec![0; (ATLAS_W * ATLAS_H) as usize];
    odd_voxel.source_size = [ATLAS_W, ATLAS_H];
    odd_voxel.palette_override = Some(palette.clone());
    odd_voxel.instance.uv_origin = [ODD_W as f32 / ATLAS_W as f32, 0.0];
    odd_voxel.instance.uv_size = [
        -(ODD_W as f32) / ATLAS_W as f32,
        ODD_H as f32 / ATLAS_H as f32,
    ];
    odd_voxel.instance.size = [ODD_W as f32, ODD_H as f32];

    for (zoom, out_size) in [
        (0.75_f32, [28u32, 22]),
        (0.5_f32, [19u32, 15]),
        (1.0_f32 / 2.3, [16u32, 13]),
    ] {
        let drawn = gpu.render_sized_zoom(&[odd_voxel.clone()], out_size, zoom);
        for y in 0..out_size[1] {
            for x in 0..out_size[0] {
                let px = drawn[(y * out_size[0] + x) as usize];
                assert!(
                    px[0].abs_diff(px[1]) <= 1 && px[1].abs_diff(px[2]) <= 1,
                    "odd flipped voxel zoom {zoom} bleed at ({x},{y}): {px:?}"
                );
                if (1..out_size[1] - 1).contains(&y) && (1..out_size[0] - 1).contains(&x) {
                    assert!(
                        (120..=230).contains(&px[0]),
                        "odd flipped voxel zoom {zoom} expected filtered grey at ({x},{y}), got {px:?}"
                    );
                }
            }
        }
    }

    // 6. Ground shadow stencil (fx_flags = 64) stays dark stencil over backdrop
    // and sinking waterline clip (fx_flags = 128) cleanly clips below sinking_row.
    let mut shadow_voxel = house_voxel.clone();
    shadow_voxel.instance.draw_state.fx_flags = 64;
    let shadow_out = gpu.render_sized_zoom(
        &[backdrop.clone(), shadow_voxel],
        [SLOT_W / 2, SLOT_H / 2],
        0.5,
    );
    let mid = shadow_out[(8 * (SLOT_W / 2) + 8) as usize];
    assert_eq!(mid[0], 0);
    assert_eq!(mid[1], 0);
    assert!(
        (115..=140).contains(&mid[2]),
        "expected shadow-halved blue backdrop (~128), got {mid:?}"
    );

    let mut sink_voxel = Layer::solid(Shader::Voxel, RED, 0.0);
    sink_voxel.indices = (0..SLOT_W * SLOT_H)
        .map(|i| {
            let x = i % SLOT_W;
            let y = i / SLOT_W;
            if (x + y) % 2 == 0 {
                BLACK_IDX
            } else {
                WHITE_IDX
            }
        })
        .collect();
    sink_voxel.source_size = [SLOT_W, SLOT_H];
    sink_voxel.z_bytes = vec![0; (SLOT_W * SLOT_H) as usize];
    sink_voxel.palette_override = Some(palette);
    sink_voxel.instance.size = [SLOT_W as f32, SLOT_H as f32];
    sink_voxel.instance.draw_state.fx_flags = 128;
    sink_voxel.instance.draw_state.sinking_row = 16.0;
    let sink_out = gpu.render_sized_zoom(
        &[backdrop, sink_voxel],
        [SLOT_W / 2, SLOT_H / 2],
        0.5,
    );
    let above = sink_out[(4 * (SLOT_W / 2) + 8) as usize];
    let below = sink_out[(12 * (SLOT_W / 2) + 8) as usize];
    assert!(
        (183..=193).contains(&above[0]) && above[0].abs_diff(above[2]) <= 1,
        "above waterline expected filtered grey ~188, got {above:?}"
    );
    assert_eq!(below, BLUE, "below waterline must discard to backdrop");
}

#[test]
#[ignore = "requires a GPU adapter"]
fn zoomed_out_continuous_lighting_removes_rgb565_banding_and_preserves_emissives() {
    use super::palette_light::PaletteLight;

    let gpu = Gpu::new();

    // 1. Smooth 0..255 horizontal ramp through terrain, SHP, and voxel shaders
    // with native PaletteLight:
    // - At 100% zoom, RGB565 quantization limits a 256-pixel red ramp to <= 32
    //   distinct red byte levels.
    // - At 50% zoom, continuous float lighting removes RGB565 banding (> 100
    //   distinct red levels across 128 pixels).
    const RAMP_W: u32 = 256;
    const RAMP_H: u32 = 4;
    let mut ramp_rgba = Vec::with_capacity((RAMP_W * RAMP_H * 4) as usize);
    let mut ramp_indices = Vec::with_capacity((RAMP_W * RAMP_H) as usize);
    let mut ramp_pal = vec![0u8; 256 * 4];
    for i in 0..256usize {
        ramp_pal[i * 4..i * 4 + 4].copy_from_slice(&[i as u8, i as u8, i as u8, 255]);
    }
    for _y in 0..RAMP_H {
        for x in 0..RAMP_W {
            let v = x as u8;
            ramp_rgba.extend_from_slice(&[v, v, v, 255]);
            ramp_indices.push(v.max(1));
        }
    }
    let neutral_light = PaletteLight::new([1000; 3], 53, 1000, false);

    let make_ramp_layer = |shader: Shader| {
        let mut layer = Layer::solid(shader, RED, 0.0);
        layer.rgba = ramp_rgba.clone();
        layer.indices = ramp_indices.clone();
        layer.z_bytes = vec![0; (RAMP_W * RAMP_H) as usize];
        layer.source_size = [RAMP_W, RAMP_H];
        layer.instance.size = [RAMP_W as f32, RAMP_H as f32];
        layer.instance.palette_light = neutral_light;
        if matches!(shader, Shader::SpriteWrite) {
            layer.palette_rows = Some(ramp_pal.clone());
            layer.instance.source_palette = 1;
        } else if matches!(shader, Shader::Voxel) {
            layer.palette_override = Some(ramp_pal.clone());
        }
        layer
    };

    for shader in [Shader::Terrain, Shader::SpriteWrite, Shader::Voxel] {
        let out_100 = gpu.render_sized_zoom(&[make_ramp_layer(shader)], [RAMP_W, RAMP_H], 1.0);
        let distinct_100: std::collections::HashSet<u8> =
            out_100[RAMP_W as usize..2 * RAMP_W as usize]
                .iter()
                .map(|p| p[0])
                .collect();
        assert!(
            distinct_100.len() <= 32,
            "{shader:?} 100% zoom must retain RGB565 quantization (got {} red levels)",
            distinct_100.len()
        );

        let out_50 =
            gpu.render_sized_zoom(&[make_ramp_layer(shader)], [RAMP_W / 2, RAMP_H / 2], 0.5);
        let distinct_50: std::collections::HashSet<u8> =
            out_50[0..(RAMP_W / 2) as usize].iter().map(|p| p[0]).collect();
        assert!(
            distinct_50.len() >= 100,
            "{shader:?} 50% zoom must be band-free (got only {} red levels)",
            distinct_50.len()
        );
    }

    // 2. Footprint-aware full-bright (indices 240..=254) preservation on a
    // night-lit building (SHP) and unit (Voxel): alternating glowing yellow
    // window (index 244, RGB 255,255,0) and dark brick (index 33, RGB 100,100,100)
    // under dark blue-tinted night ambient ([300, 300, 450], color_scheme = true).
    // Without per-tap emissive separation, zoomed-out pixels strobe between
    // all-bright and all-dark depending on whether the center pixel lands on
    // index 244 or 33.
    const SIDE_E: u32 = 32;
    const BRICK_IDX: u8 = 33;
    const WINDOW_IDX: u8 = 244;
    let mut pal = vec![0u8; 256 * 4];
    pal[usize::from(BRICK_IDX) * 4..usize::from(BRICK_IDX) * 4 + 4]
        .copy_from_slice(&[100, 100, 100, 255]);
    pal[usize::from(WINDOW_IDX) * 4..usize::from(WINDOW_IDX) * 4 + 4]
        .copy_from_slice(&[255, 255, 0, 255]);
    let mut checker = vec![0u8; (SIDE_E * SIDE_E) as usize];
    for y in 0..SIDE_E {
        for x in 0..SIDE_E {
            checker[(y * SIDE_E + x) as usize] =
                if (x + y) % 2 == 0 { BRICK_IDX } else { WINDOW_IDX };
        }
    }

    let night_scheme = PaletteLight::new([300, 300, 450], 53, 1000, true);
    let night_plain = PaletteLight::new([300, 300, 450], 53, 1000, false);

    // Expected 50/50 linear mix of full-bright yellow (1,1,0) and night-lit
    // brick (100/255 * [0.3, 0.3, 0.45]):
    //   lin_norm = srgb_decode([0.1176, 0.1176, 0.1765]) ≈ [0.013, 0.013, 0.026]
    //   lin_fb   = [1.0, 1.0, 0.0]
    //   mix 50%  ≈ [0.506, 0.506, 0.013] -> srgb_encode ≈ [189, 189, 30].
    for shader in [Shader::SpriteWrite, Shader::Voxel] {
        let make_emissive = |pl: PaletteLight| {
            let mut layer = Layer::solid(shader, RED, 0.0);
            layer.indices = checker.clone();
            layer.z_bytes = vec![0; (SIDE_E * SIDE_E) as usize];
            layer.source_size = [SIDE_E, SIDE_E];
            layer.instance.size = [SIDE_E as f32, SIDE_E as f32];
            layer.instance.palette_light = pl;
            if matches!(shader, Shader::SpriteWrite) {
                layer.palette_rows = Some(pal.clone());
                layer.instance.source_palette = 1;
            } else {
                layer.palette_override = Some(pal.clone());
            }
            layer
        };

        // At 100% zoom, window stays full-bright yellow and brick stays dark night grey.
        let at_100 = gpu.render_sized_zoom(&[make_emissive(night_scheme)], [SIDE_E, SIDE_E], 1.0);
        let brick_100 = at_100[0];
        let win_100 = at_100[1];
        assert!(brick_100[0] < 45 && brick_100[1] < 45, "{shader:?} 100% brick {brick_100:?}");
        assert!(win_100[0] >= 248 && win_100[1] >= 248 && win_100[2] == 0, "{shader:?} 100% win {win_100:?}");

        // Below 100% zoom (50%, 25%, 12.5%), every pixel converges steadily to
        // the exact 50/50 linear mix (~[189, 189, 30]) with zero strobing.
        for (zoom, out_size) in [
            (0.5_f32, [SIDE_E / 2, SIDE_E / 2]),
            (0.25_f32, [SIDE_E / 4, SIDE_E / 4]),
            (0.125_f32, [SIDE_E / 8, SIDE_E / 8]),
        ] {
            let drawn =
                gpu.render_sized_zoom(&[make_emissive(night_scheme)], out_size, zoom);
            for y in 0..out_size[1] {
                for x in 0..out_size[0] {
                    let px = drawn[(y * out_size[0] + x) as usize];
                    assert!(
                        (182..=196).contains(&px[0])
                            && (182..=196).contains(&px[1])
                            && (22..=40).contains(&px[2]),
                        "{shader:?} color_scheme zoom {zoom} expected steady emissive mix ~[189,189,30] at ({x},{y}), got {px:?}"
                    );
                }
            }
        }

        // Without color_scheme (`false`), index 244 is NOT full-bright: the
        // night tint dims yellow too (R/G drop well below 100 at 50% zoom).
        let plain_50 =
            gpu.render_sized_zoom(&[make_emissive(night_plain)], [SIDE_E / 2, SIDE_E / 2], 0.5);
        let px = plain_50[(4 * (SIDE_E / 2) + 4) as usize];
        assert!(
            px[0] < 75 && px[1] < 75,
            "{shader:?} non-color_scheme zoom 0.5 must darken index 244, got {px:?}"
        );

        // Colour-word OR tint (e.g. Iron Curtain/berserk) stays on exact packed path below 100%.
        let tinted = night_scheme.with_colour_word(0xF800); // full red OR bits
        let tinted_50 =
            gpu.render_sized_zoom(&[make_emissive(tinted)], [SIDE_E / 2, SIDE_E / 2], 0.5);
        let tpx = tinted_50[(4 * (SIDE_E / 2) + 4) as usize];
        assert!(
            tpx[0] >= 248,
            "{shader:?} colour-word OR below 100% must preserve full red, got {tpx:?}"
        );
    }
}

/// Fractional zoom-in (`1.5x`) applies sharp bilinear filtering to indexed SHP
/// and 1x voxel units with crisp texel interiors, smooth linear-light seams,
/// zero atlas-slot bleed, and exact `2.0x` nearest parity. Deep zoom-out
/// (`< 40%`) subtly boosts house-colour indices (`16..=31`) under
/// `color_scheme = true` without shifting `50%`, `color_scheme = false`, or
/// solid house-colour patches.
#[test]
#[ignore = "requires a GPU adapter"]
fn fractional_zoom_in_sharp_bilinear_and_deep_zoom_house_color_readability() {
    use super::atlas_mips::{linear_to_srgb_u8, srgb_decode_channel};
    use super::palette_light::PaletteLight;

    let gpu = Gpu::new();

    // 1. Fractional 1.5x sharp bilinear on SHP and 1x Voxel inside an interior
    // atlas slot surrounded by magenta neighbors.
    const ATLAS_W: u32 = 64;
    const ATLAS_H: u32 = 32;
    const SLOT_X: u32 = 16;
    const SLOT_W: u32 = 32;
    const SLOT_H: u32 = 32;
    const DARK_IDX: u8 = 1;
    const BRIGHT_IDX: u8 = 2;
    const MAGENTA_IDX: u8 = 3;
    const STEEL_IDX: u8 = 33;
    const HOUSE_IDX: u8 = 20;
    const EMISSIVE_IDX: u8 = 240;

    let mut pal = vec![0u8; 256 * 4];
    pal[usize::from(DARK_IDX) * 4..usize::from(DARK_IDX) * 4 + 4]
        .copy_from_slice(&[40, 40, 40, 255]);
    pal[usize::from(BRIGHT_IDX) * 4..usize::from(BRIGHT_IDX) * 4 + 4]
        .copy_from_slice(&[220, 220, 220, 255]);
    pal[usize::from(MAGENTA_IDX) * 4..usize::from(MAGENTA_IDX) * 4 + 4]
        .copy_from_slice(&[255, 0, 255, 255]);
    pal[usize::from(STEEL_IDX) * 4..usize::from(STEEL_IDX) * 4 + 4]
        .copy_from_slice(&[40, 40, 40, 255]);
    pal[usize::from(HOUSE_IDX) * 4..usize::from(HOUSE_IDX) * 4 + 4]
        .copy_from_slice(&[255, 0, 0, 255]);
    pal[usize::from(EMISSIVE_IDX) * 4..usize::from(EMISSIVE_IDX) * 4 + 4]
        .copy_from_slice(&[255, 255, 0, 255]);

    let mut stripe_indices = vec![MAGENTA_IDX; (ATLAS_W * ATLAS_H) as usize];
    for y in 0..SLOT_H {
        for x in 0..SLOT_W {
            stripe_indices[(y * ATLAS_W + SLOT_X + x) as usize] =
                if x % 2 == 0 { BRIGHT_IDX } else { DARK_IDX };
        }
    }
    let expected_mid = linear_to_srgb_u8(
        0.5 * (srgb_decode_channel(220.0 / 255.0) + srgb_decode_channel(40.0 / 255.0)),
    );

    for shader in [Shader::SpriteWrite, Shader::Voxel] {
        let mut layer = Layer::solid(shader, RED, 0.0);
        layer.indices = stripe_indices.clone();
        layer.z_bytes = vec![0; (ATLAS_W * ATLAS_H) as usize];
        layer.source_size = [ATLAS_W, ATLAS_H];
        layer.instance.uv_origin = [SLOT_X as f32 / ATLAS_W as f32, 0.0];
        layer.instance.uv_size = [SLOT_W as f32 / ATLAS_W as f32, 1.0];
        layer.instance.size = [SLOT_W as f32, SLOT_H as f32];
        if matches!(shader, Shader::SpriteWrite) {
            layer.palette_rows = Some(pal.clone());
            layer.instance.source_palette = 1;
        } else {
            layer.palette_override = Some(pal.clone());
        }

        // At 1.5x zoom (48x48): interiors stay exact (220 / 40), 1px seam blends
        // to ~164 in linear light, and zero magenta bleeds across slot edges.
        let out_150 = gpu.render_sized_zoom(&[layer.clone()], [48, 48], 1.5);
        for px in &out_150 {
            assert!(
                px[0].abs_diff(px[1]) <= 2 && px[1].abs_diff(px[2]) <= 2,
                "{shader:?} 1.5x leaked magenta neighbor: {px:?}"
            );
        }
        let row = 24 * 48;
        for k in 1..15usize {
            let p0 = out_150[row + k * 3];
            let p1 = out_150[row + k * 3 + 1];
            let p2 = out_150[row + k * 3 + 2];
            assert!(p0[0].abs_diff(220) <= 2, "{shader:?} 1.5x bright interior {p0:?}");
            assert!(
                p1[0].abs_diff(expected_mid) <= 6,
                "{shader:?} 1.5x seam expected ~{expected_mid}, got {p1:?}"
            );
            assert!(p2[0].abs_diff(40) <= 2, "{shader:?} 1.5x dark interior {p2:?}");
        }

        // At exact integer 2.0x zoom (64x64): bit-exact 2px nearest stripes.
        let out_200 = gpu.render_sized_zoom(&[layer], [64, 64], 2.0);
        let row2 = 32 * 64;
        assert_eq!(out_200[row2 + 4][0], 220);
        assert_eq!(out_200[row2 + 5][0], 220);
        assert_eq!(out_200[row2 + 6][0], 40);
        assert_eq!(out_200[row2 + 7][0], 40);
    }

    // 2. Fractional 1.5x sharp bilinear across an emissive (`240..=254`) vs
    // ambient-lit seam under dark night ambient lighting (`color_scheme = true`)
    // must keep glowing windows full-bright and adjacent walls dark without
    // cross-class lighting jumps.
    let mut night_window = vec![DARK_IDX; (SLOT_W * SLOT_H) as usize];
    for y in 0..SLOT_H {
        for x in (SLOT_W / 2 - 1)..(SLOT_W / 2 + 1) {
            night_window[(y * SLOT_W + x) as usize] = EMISSIVE_IDX;
        }
    }
    let night_light = PaletteLight::color_scheme([250, 250, 350], 1000);
    for shader in [Shader::SpriteWrite, Shader::Voxel] {
        let mut layer = Layer::solid(shader, RED, 0.0);
        layer.indices = night_window.clone();
        layer.z_bytes = vec![0; (SLOT_W * SLOT_H) as usize];
        layer.source_size = [SLOT_W, SLOT_H];
        layer.instance.size = [SLOT_W as f32, SLOT_H as f32];
        layer.instance.palette_light = night_light;
        if matches!(shader, Shader::SpriteWrite) {
            layer.palette_rows = Some(pal.clone());
            layer.instance.source_palette = 1;
        } else {
            layer.palette_override = Some(pal.clone());
            layer.instance.draw_state.remap_row = 1;
            layer.instance.source_palette = 0;
        }
        let out_night = gpu.render_sized_zoom(&[layer], [48, 48], 1.5);
        let row = 24 * 48;
        let mut saw_emissive = 0usize;
        let mut saw_wall = 0usize;
        for x in 12..36usize {
            let px = out_night[row + x];
            let is_pure_emissive = px[0] >= 248 && px[1] >= 248 && px[2] <= 8;
            let is_dark_wall = px[0] <= 24 && px[1] <= 24 && px[2] <= 32;
            assert!(
                is_pure_emissive || is_dark_wall,
                "{shader:?} 1.5x night emissive seam leaked across lighting classes at x={x}: {px:?}"
            );
            if is_pure_emissive {
                saw_emissive += 1;
            } else {
                saw_wall += 1;
            }
        }
        assert!(
            saw_emissive >= 2 && saw_wall >= 10,
            "{shader:?} 1.5x night test missed emissive ({saw_emissive}) or wall ({saw_wall}) pixels"
        );
    }

    // 3. Deep-zoom subtle house-colour readability boost (`< 40%` zoom) on
    // `color_scheme = true` SHP and remapped Voxel (`remap_row != 0`) sprites
    // with alternating steel (33) and house pixels (20); `NO_REMAP` voxels
    // (`remap_row == 0`) stay unbiased.
    let mut house_mix = vec![0u8; (SLOT_W * SLOT_H) as usize];
    for y in 0..SLOT_H {
        for x in 0..SLOT_W {
            house_mix[(y * SLOT_W + x) as usize] =
                if (x + y).is_multiple_of(2) { STEEL_IDX } else { HOUSE_IDX };
        }
    }
    let solid_house = vec![HOUSE_IDX; (SLOT_W * SLOT_H) as usize];
    let scheme_light = PaletteLight::color_scheme([1000; 3], 1000);
    let plain_light = PaletteLight::new([1000; 3], 53, 1000, false);

    for shader in [Shader::SpriteWrite, Shader::Voxel] {
        let make_layer = |indices: Vec<u8>, pl: PaletteLight, remap_row: u32| {
            let mut layer = Layer::solid(shader, RED, 0.0);
            layer.indices = indices;
            layer.z_bytes = vec![0; (SLOT_W * SLOT_H) as usize];
            layer.source_size = [SLOT_W, SLOT_H];
            layer.instance.size = [SLOT_W as f32, SLOT_H as f32];
            layer.instance.palette_light = pl;
            if matches!(shader, Shader::SpriteWrite) {
                layer.palette_rows = Some(pal.clone());
                layer.instance.source_palette = 1;
            } else {
                // `palette_override` mirrors indices 16..32 into house_ramp rows 0 and 1.
                layer.palette_override = Some(pal.clone());
                layer.instance.draw_state.remap_row = remap_row;
                layer.instance.source_palette = 0;
            }
            layer
        };

        let at_50 = gpu.render_sized_zoom(
            &[make_layer(house_mix.clone(), scheme_light, 1)],
            [SLOT_W / 2, SLOT_H / 2],
            0.5,
        )[8 * 16 + 8];
        let at_25 = gpu.render_sized_zoom(
            &[make_layer(house_mix.clone(), scheme_light, 1)],
            [SLOT_W / 4, SLOT_H / 4],
            0.25,
        )[4 * 8 + 4];
        let at_125 = gpu.render_sized_zoom(
            &[make_layer(house_mix.clone(), scheme_light, 1)],
            [SLOT_W / 8, SLOT_H / 8],
            0.125,
        )[2 * 4 + 2];
        let plain_125 = gpu.render_sized_zoom(
            &[make_layer(house_mix.clone(), plain_light, 1)],
            [SLOT_W / 8, SLOT_H / 8],
            0.125,
        )[2 * 4 + 2];
        let solid_125 = gpu.render_sized_zoom(
            &[make_layer(solid_house.clone(), scheme_light, 1)],
            [SLOT_W / 8, SLOT_H / 8],
            0.125,
        )[2 * 4 + 2];

        assert!(
            at_25[0] > at_50[0] + 4 && at_125[0] >= at_25[0],
            "{shader:?} expected deep-zoom house red boost: 50%={at_50:?}, 25%={at_25:?}, 12.5%={at_125:?}"
        );
        assert!(
            at_125[0] > plain_125[0] + 5,
            "{shader:?} non-color_scheme should stay unbiased: scheme={at_125:?}, plain={plain_125:?}"
        );
        assert!(
            solid_125[0] >= 250 && solid_125[1] <= 2 && solid_125[2] <= 2,
            "{shader:?} solid house patch must stay exact pure red: {solid_125:?}"
        );
        if matches!(shader, Shader::Voxel) {
            let no_remap_50 = gpu.render_sized_zoom(
                &[make_layer(house_mix.clone(), scheme_light, 0)],
                [SLOT_W / 2, SLOT_H / 2],
                0.5,
            )[8 * 16 + 8];
            let no_remap_125 = gpu.render_sized_zoom(
                &[make_layer(house_mix.clone(), scheme_light, 0)],
                [SLOT_W / 8, SLOT_H / 8],
                0.125,
            )[2 * 4 + 2];
            assert!(
                no_remap_125[0].abs_diff(no_remap_50[0]) <= 3,
                "NO_REMAP (remap_row=0) voxel should stay unbiased at 12.5%: 50%={no_remap_50:?}, 12.5%={no_remap_125:?}"
            );
        }
    }
}

/// Offscreen consumer seam for app-layer tests of production lighting inputs.
/// Uses the ordinary terrain WGSL and real TMP pixels; no CPU color substitute.
pub fn render_terrain_lighting_probe(
    tile: &crate::map::theater::TileImage,
    instance: SpriteInstance,
) -> Vec<[u8; 4]> {
    let layer = Layer {
        shader: Shader::Terrain,
        instance,
        rgba: tile.rgba.clone(),
        z_bytes: tile.depth.clone(),
        source_size: [tile.width, tile.height],
        indices: Vec::new(),
        skip_rows: Vec::new(),
        palette_override: None,
        palette_rows: None,
        twin: false,
    };
    Gpu::new().render_sized(&[layer], [tile.width, tile.height])
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn broken_ice_shows_the_same_lit_sea_as_an_open_tile() {
    // Left slot is the old dark opening with one bright piece of ice.
    // Right slot has two water colours to catch an offset atlas sample.
    let mut layer = Layer::solid(Shader::Terrain, BLUE, 0.0);
    layer.source_size = [120, 30];
    layer.z_bytes = vec![0; 120 * 30];
    layer.rgba = (0..30)
        .flat_map(|_| {
            (0..120).flat_map(|x| match x {
                44 => [220, 235, 244, 255],
                0..60 => [13, 20, 33, 255],
                60..90 => [22, 57, 108, 255],
                _ => [39, 90, 144, 255],
            })
        })
        .collect();
    layer.instance.size = [60., 30.];
    layer.instance.uv_size = [0.5, 1.];
    layer.instance.tint = [0.8, 0.9, 1.0];
    layer.instance.zshape_origin = [-1.; 2];
    let gpu = Gpu::new();
    let draw = |layer| gpu.render_sized(&[layer], [60, 30]);
    let mut sea = layer.clone();
    sea.instance.uv_origin = [0.5, 0.];
    let reference = draw(sea);
    let at = |x: usize| 15 * 60 + x;
    assert_ne!(reference[at(29)], reference[at(30)]);
    // Nine neighbours, with only the centre wet. The high bit preserves
    // the painted rim of a single break, unlike a through channel.
    layer.instance.draw_state.remap_row = (1 << 31) | (16 << 9) | (511 ^ 16);
    layer.instance.draw_state.fx_flags = 32768 + 1;
    let hole = draw(layer);
    for x in [23, 29, 30, 31] {
        assert_eq!(hole[at(x)], reference[at(x)]);
    }
    assert_ne!(hole[at(44)], reference[at(44)]);
}

/// A tile's HD twin covers exactly the target pixels its 1x page covers at
/// every zoom-in, so the tiles that meet at a corner leave no hole there,
/// and takes no colour from the next slot of the atlas.
#[test]
#[ignore = "requires a wgpu adapter; run explicitly"]
fn a_tiles_hd_twin_keeps_its_1x_cutout_at_every_zoom_in() {
    const ATLAS: [u32; 2] = [72, 40];
    const SLOT: [u32; 2] = [4, 4];
    const TILE: [u32; 2] = [60, 29];
    // The tile diamond: rows of 4, 8 .. 60 .. 8, 4 pixels.
    let inside = |x: u32, y: u32| {
        let half = 2 * (y.min(28 - y) + 1);
        (30 - half..30 + half).contains(&x)
    };
    let page = |scale: u32| -> Vec<u8> {
        (0..ATLAS[1] * scale)
            .flat_map(|y| (0..ATLAS[0] * scale).map(move |x| [x / scale, y / scale]))
            .flat_map(|[x, y]| {
                let local = [x.wrapping_sub(SLOT[0]), y.wrapping_sub(SLOT[1])];
                if local[0] >= TILE[0] || local[1] >= TILE[1] {
                    GREEN
                } else if inside(local[0], local[1]) {
                    RED
                } else {
                    [0; 4]
                }
            })
            .collect()
    };
    let layer = |twin: bool| {
        let mut layer = Layer::solid(Shader::Terrain, RED, 0.0);
        layer.source_size = ATLAS;
        layer.z_bytes = vec![0; (ATLAS[0] * ATLAS[1]) as usize];
        layer.rgba = page(1 << u32::from(twin));
        layer.twin = twin;
        layer.instance.position = [3.0, 2.0];
        layer.instance.size = TILE.map(|side| side as f32);
        layer.instance.uv_origin = [0, 1].map(|i| SLOT[i] as f32 / ATLAS[i] as f32);
        layer.instance.uv_size = [0, 1].map(|i| TILE[i] as f32 / ATLAS[i] as f32);
        layer
    };
    let gpu = Gpu::new();
    for zoom in [1.0, 1.1, 1.25, 1.5, 1.9, 2.0] {
        let [low, high] =
            [false, true].map(|twin| gpu.render_sized_zoom(&[layer(twin)], [140, 72], zoom));
        assert!(low.iter().any(|pixel| pixel[0] > 0), "zoom {zoom}: drawn");
        for (at, (low, high)) in low.iter().zip(&high).enumerate() {
            let place = (at % 140, at / 140);
            assert_eq!(low[0] > 0, high[0] > 0, "zoom {zoom} at {place:?}: cutout");
            assert_eq!(
                high[1], 0,
                "zoom {zoom} at {place:?}: the next slot's colour"
            );
        }
    }
}
