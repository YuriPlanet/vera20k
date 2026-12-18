//! Packed SHP / whole Unit final composite. Destination and Z remain owned by
//! TerrainDrawRenderer. Original 73B140, 495590 and 4986D0; executed evidence:
//! tools/procedural_drawing_oracle/translucent_blitter_a.{json,md}.
//!
//! A warp leaf (selector bit 8) blends with the destination word 0..3 to its
//! right, which its span has not stored yet, so every resolve reads only the
//! transaction's snapshot ([`warp_param`]).

use super::batching::{TerrainBatches, TerrainCommand};
use super::{
    InstanceChunkBuffer, LiveTail, PackedSurface, Tail, Targets, TerrainBatchStats,
    TerrainDrawRenderer, ndc_rect_layout, piece_scissor, pixel_rect_ndc,
};
use crate::render::batch::{
    BatchRenderer, CameraUniform, SPRITE_INSTANCE_ATTRIBUTES, SpriteInstance,
};
use crate::render::tactical_draw_plan::RenderZPolicy;

/// Tactical packed-composite counters accumulated over one rendered frame.
#[cfg(any(test, feature = "test-support", feature = "perf"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PackedFrameStats {
    pub stages: usize,
    pub waves: usize,
    pub passes: usize,
    pub pieces: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackedSpriteKind {
    Shp,
    Voxel,
    /// Original source-index stencil, with no palette, A or Z source reads.
    IndexMask,
    /// Ordinary N=1 UI source, already converted to native surface colours.
    UiPalette,
}

/// Same-parent VXL layers compose into one indexed source stencil, then one
/// scene destination operation. Missing sources are omitted by the caller.
#[derive(Clone, Copy)]
pub struct PackedCompositePiece<'a> {
    pub index: u32,
    pub instance: &'a SpriteInstance,
    pub source: &'a wgpu::BindGroup,
    pub material: &'a wgpu::BindGroup,
    pub kind: PackedSpriteKind,
}

pub struct PackedComposite<'a> {
    pub pieces: Vec<PackedCompositePiece<'a>>,
    pub render_z: RenderZPolicy,
}

#[derive(Clone, Copy)]
struct Params {
    rect: [u32; 4],
    selector: u32,
    /// [`warp_param`].
    warp: u32,
    reads_depth: u32,
    /// The camera's zoom: a warp's offsets and parities are in world pixels,
    /// `zoom`-sized blocks of the target (`docs/en/zoom-one-pass.md`).
    zoom: f32,
    /// The camera's vertical integer target-pixel offset (`CameraUniform::subpixel_offset[1]`).
    subpixel_offset_y: f32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PackedResolveInstance {
    rect: [f32; 4],
    selector: u32,
    warp: u32,
    reads_depth: u32,
    zoom: f32,
    subpixel_offset_y: f32,
}

const PACKED_RESOLVE_ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x4,
    1 => Uint32,
    2 => Uint32,
    3 => Uint32,
    4 => Float32,
    5 => Float32,
];

pub(super) struct Stencil {
    words: wgpu::TextureView,
    candidates: wgpu::TextureView,
}

/// Native signed candidate and projection have one source shared with the
/// opaque path, rather than another geometry/Z port.
pub(super) fn raster_source(body: &str, fragment: &str) -> String {
    let prefix = &body[..body.find("fn apply_fx(").expect("projection boundary")];
    crate::render::tactical_shader::world_source(&format!("{prefix}\n{fragment}"))
}

/// Packed resolve shader source, the same on every backend.
pub(super) fn packed_source() -> String {
    crate::render::tactical_shader::source(include_str!("terrain_packed.wgsl"))
}

pub(super) struct PackedSpriteGpu {
    device: wgpu::Device,
    shp: wgpu::RenderPipeline,
    mask: wgpu::RenderPipeline,
    ui: wgpu::RenderPipeline,
    voxel: wgpu::RenderPipeline,
    clear: wgpu::RenderPipeline,
    resolve_read: wgpu::RenderPipeline,
    resolve_write: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    stencil: Option<Stencil>,
    transaction_bind_group: Option<wgpu::BindGroup>,
    resolve_instances: InstanceChunkBuffer<PackedResolveInstance>,
    read_scratch: Vec<PackedResolveInstance>,
    write_scratch: Vec<PackedResolveInstance>,
    batches: TerrainBatches<usize>,
}

impl PackedSpriteGpu {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        batch: &BatchRenderer,
    ) -> Self {
        let target = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let webgl = crate::render::gpu::webgl_fallback(device);
        // The source pass's stencil words and candidates. Attachments 2 and 3
        // take the destination snapshot (`packed_snapshot_pipeline`), which
        // the stencil draws leave as it is. WebGL2 has no per-attachment
        // write masks (wgpu's INDEPENDENT_BLEND), so there the snapshot keeps
        // a pass of its own. Candidates are R32Uint holding the candidate
        // float's bits: OpenGL compatibility mode has no float colour target.

        let kept = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::empty(),
            })
        };
        let source_targets = [
            target(wgpu::TextureFormat::R32Uint),
            target(wgpu::TextureFormat::R32Uint),
            kept(wgpu::TextureFormat::R16Uint),
            kept(wgpu::TextureFormat::R32Uint),
        ];
        let source_targets = &source_targets[..if webgl { 2 } else { 4 }];
        let raster = |body: &str,
                      fragment: &str,
                      source_layout: &wgpu::BindGroupLayout,
                      material_layout: &wgpu::BindGroupLayout| {
            let source = raster_source(body, fragment);
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Packed source stencil"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Packed source layout"),
                bind_group_layouts: &[
                    Some(batch.camera_bind_group_layout()),
                    Some(source_layout),
                    Some(material_layout),
                ],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Packed source raster"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<SpriteInstance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &SPRITE_INSTANCE_ATTRIBUTES,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_packed"),
                    targets: source_targets,
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Packed destination transaction"),
            entries: &[
                texture(0, wgpu::TextureSampleType::Uint),
                texture(1, wgpu::TextureSampleType::Uint),
                texture(2, wgpu::TextureSampleType::Uint),
                texture(3, wgpu::TextureSampleType::Uint),
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Packed whole composite resolve"),
            source: wgpu::ShaderSource::Wgsl(packed_source().into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Packed resolve layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let clear_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Packed stencil reset layout"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let clear_buffers = [Some(ndc_rect_layout())];
        let resolve_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<PackedResolveInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &PACKED_RESOLVE_ATTRIBUTES,
        })];
        let rect_pass = |vertex_entry,
                         fragment_entry,
                         layout: &wgpu::PipelineLayout,
                         buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                         targets: &[Option<wgpu::ColorTargetState>],
                         depth_stencil| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Packed stencil reset / resolve"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex_entry),
                    buffers,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment_entry),
                    targets,
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let depth = |write| {
            Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(write),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            })
        };
        Self {
            device: device.clone(),
            shp: raster(
                &format!(
                    "{}\n{}",
                    crate::render::tactical_shader::SPRITE_SOURCE,
                    include_str!("zsprite_shader.wgsl")
                ),
                include_str!("terrain_packed_shp.wgsl"),
                batch.texture_bind_group_layout(),
                batch.zshape_bind_group_layout(),
            ),
            mask: raster(
                &format!(
                    "{}\n{}",
                    crate::render::tactical_shader::SPRITE_SOURCE,
                    include_str!("zsprite_shader.wgsl")
                ),
                include_str!("terrain_packed_mask.wgsl"),
                batch.texture_bind_group_layout(),
                batch.zshape_bind_group_layout(),
            ),
            ui: raster(
                &format!(
                    "{}\n{}",
                    crate::render::tactical_shader::SPRITE_SOURCE,
                    include_str!("zsprite_shader.wgsl")
                ),
                include_str!("terrain_packed_ui.wgsl"),
                batch.texture_bind_group_layout(),
                batch.zshape_bind_group_layout(),
            ),
            voxel: raster(
                include_str!("sprite_voxel_shader.wgsl"),
                include_str!("terrain_packed_voxel.wgsl"),
                batch.unit_atlas_bind_group_layout(),
                batch.voxel_palette_bind_group_layout(),
            ),
            clear: rect_pass(
                "vs_clear",
                "fs_clear",
                &clear_layout,
                &clear_buffers,
                source_targets,
                None,
            ),
            resolve_read: rect_pass(
                "vs_resolve",
                "fs_resolve",
                &pipeline_layout,
                &resolve_buffers,
                &[target(format)],
                depth(false),
            ),
            resolve_write: rect_pass(
                "vs_resolve",
                "fs_resolve",
                &pipeline_layout,
                &resolve_buffers,
                &[target(format)],
                depth(true),
            ),
            layout,
            stencil: None,
            transaction_bind_group: None,
            resolve_instances: InstanceChunkBuffer::new(
                device,
                queue,
                "Packed resolve instances",
                1024,
            ),
            read_scratch: Vec::new(),
            write_scratch: Vec::new(),
            batches: TerrainBatches::default(),
        }
    }

    pub(super) fn prepare(&mut self, size: wgpu::Extent3d, targets: &Targets) {
        let stencil = self.create_stencil(size);
        let bind_group = self.create_transaction_bind_group(targets, &stencil);
        self.stencil = Some(stencil);
        self.transaction_bind_group = Some(bind_group);
    }

    pub(super) fn create_transaction_bind_group(
        &self,
        targets: &Targets,
        stencil: &Stencil,
    ) -> wgpu::BindGroup {
        let view = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Packed transaction"),
            layout: &self.layout,
            entries: &[
                view(0, &targets.words),
                view(1, &targets.depth),
                view(2, &stencil.words),
                view(3, &stencil.candidates),
            ],
        })
    }

    pub(super) fn create_stencil(&self, size: wgpu::Extent3d) -> Stencil {
        let create = |format| {
            self.device
                .create_texture(&wgpu::TextureDescriptor {
                    texture_binding_view_dimension: None,
                    label: Some("Packed composite source stencil"),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Stencil {
            words: create(wgpu::TextureFormat::R32Uint),
            candidates: create(wgpu::TextureFormat::R32Uint),
        }
    }

    pub(super) fn begin_frame(&mut self) {
        self.resolve_instances.begin_frame();
    }
}

impl TerrainDrawRenderer {
    /// Conservative clip of one sprite group, `[x, y, width, height]`, as
    /// ordinary sprite draws reach it; `None` when no instance is visible.
    pub fn sprites_footprint(
        &self,
        group: &[SpriteInstance],
        tactical: [u32; 4],
    ) -> Option<[u32; 4]> {
        group
            .iter()
            .filter_map(|instance| piece_scissor(instance, self.camera, tactical))
            .reduce(union)
    }

    /// Longest adjacent prefix whose complete sprite groups have disjoint
    /// conservative clips. The accumulated union deliberately over-fences;
    /// overlap retains source order, including stores outside a packed marker.
    pub fn disjoint_sprite_prefix<'a>(
        &self,
        groups: impl IntoIterator<Item = &'a [SpriteInstance]>,
        tactical: [u32; 4],
    ) -> usize {
        let mut bounds: Option<[u32; 4]> = None;
        let mut count = 0;
        for group in groups {
            if let Some(rect) = self.sprites_footprint(group, tactical) {
                if let Some(prior) = bounds {
                    if rect[0] < prior[0] + prior[2]
                        && prior[0] < rect[0] + rect[2]
                        && rect[1] < prior[1] + prior[3]
                        && prior[1] < rect[1] + rect[3]
                    {
                        break;
                    }
                    bounds = Some(union(prior, rect));
                } else {
                    bounds = Some(rect);
                }
            }
            count += 1;
        }
        count
    }

    /// Every pixel one composite reads or writes, colour and Z: its clipped
    /// rect plus a warp's read halo. `None` when it draws nothing.
    pub fn packed_footprint(
        &self,
        composite: &PackedComposite<'_>,
        tactical: [u32; 4],
    ) -> Option<[u32; 4]> {
        let rect = composite_rect(&composite.pieces, self.camera, tactical)?;
        if !warps(composite.pieces.first()?.instance, composite.render_z) {
            return Some(rect);
        }
        let size = self
            .targets
            .as_ref()
            .expect("packed footprint after prepare")
            .source_color
            .size();
        Some(read_halo(rect, size.width, self.camera.zoom))
    }

    /// Composites commute whenever their full read/write rectangles (including a
    /// warp's right-hand read halo, [`Self::packed_footprint`]) are disjoint,
    /// whatever their selectors and Z policies: each resolves its own pixels
    /// with its own parameters. Reuse the destination-edit tile scheduler; the
    /// last transaction's resolve is left as the tail.
    pub fn draw_packed_span(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        batch: &BatchRenderer,
        buffer: &wgpu::Buffer,
        composites: &[PackedComposite<'_>],
        tactical: [u32; 4],
    ) -> (TerrainBatchStats, Option<LiveTail>) {
        let mut batches = std::mem::take(&mut self.packed.batches);
        let mut stats = TerrainBatchStats::default();
        let mut tail = None;
        let mut members = Vec::new();
        let grid_size = self.target_size();
        batches.begin_span(grid_size);
        for (index, composite) in composites.iter().enumerate() {
            let Some(rect) = self.packed_footprint(composite, tactical) else {
                continue;
            };
            if !batches.push(TerrainCommand::new(index, rect)) {
                self.flush_packed_waves(
                    encoder,
                    color,
                    depth,
                    batch,
                    buffer,
                    composites,
                    tactical,
                    &batches,
                    &mut members,
                    &mut stats,
                    &mut tail,
                );
                stats.accumulate(self.packed_transaction(
                    encoder,
                    color,
                    depth,
                    buffer,
                    &[Member {
                        pieces: &composite.pieces,
                        render_z: composite.render_z,
                    }],
                    Some(tactical),
                    self.camera,
                    batch.camera_bind_group(),
                    None,
                    &mut tail,
                ));
                batches.begin_span(grid_size);
            }
        }
        self.flush_packed_waves(
            encoder,
            color,
            depth,
            batch,
            buffer,
            composites,
            tactical,
            &batches,
            &mut members,
            &mut stats,
            &mut tail,
        );
        self.packed.batches = batches;
        #[cfg(any(test, feature = "test-support", feature = "perf"))]
        if stats.waves > 0 {
            self.packed_stats.stages += 1;
        }
        (stats, tail.map(|resolve| LiveTail(Tail::Packed(resolve))))
    }

    #[allow(clippy::too_many_arguments)]
    fn flush_packed_waves<'p, 'a>(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        batch: &BatchRenderer,
        buffer: &wgpu::Buffer,
        composites: &'p [PackedComposite<'a>],
        tactical: [u32; 4],
        batches: &TerrainBatches<usize>,
        members: &mut Vec<Member<'p, 'a>>,
        stats: &mut TerrainBatchStats,
        tail: &mut Option<PackedResolve>,
    ) {
        for wave in batches.waves() {
            members.clear();
            members.extend(wave.map(|command| {
                let composite = &composites[command.draw];
                Member {
                    pieces: &composite.pieces,
                    render_z: composite.render_z,
                }
            }));
            stats.accumulate(self.packed_transaction(
                encoder,
                color,
                depth,
                buffer,
                members,
                Some(tactical),
                self.camera,
                batch.camera_bind_group(),
                None,
                tail,
            ));
        }
        stats.tile_dependencies += batches.stats().tile_dependencies;
    }

    pub fn draw_packed_composite(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        batch: &BatchRenderer,
        buffer: &wgpu::Buffer,
        pieces: &[PackedCompositePiece<'_>],
        render_z: RenderZPolicy,
        tactical: Option<[u32; 4]>,
    ) -> TerrainBatchStats {
        self.draw_packed_target(
            encoder,
            color,
            depth,
            buffer,
            &[Member { pieces, render_z }],
            tactical,
            self.camera,
            batch.camera_bind_group(),
            None,
        )
    }

    /// The same packed transaction on an output-owned surface/camera. Sidebar
    /// StripDraw6A9B46 is a no-Z source-index stencil, rather than a tactical
    /// sprite or another brightness implementation.
    pub fn draw_packed_surface(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        surface: &PackedSurface,
        camera: CameraUniform,
        camera_group: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        pieces: &[PackedCompositePiece<'_>],
    ) -> TerrainBatchStats {
        assert!(pieces.iter().all(|piece| {
            matches!(
                (piece.kind, piece.instance.draw_state.native_selector_bits()),
                (PackedSpriteKind::IndexMask, 1) | (PackedSpriteKind::UiPalette, 4)
            )
        }));
        self.draw_packed_target(
            encoder,
            color,
            depth,
            buffer,
            &[Member {
                pieces,
                render_z: RenderZPolicy::None,
            }],
            None,
            camera,
            camera_group,
            Some(surface),
        )
    }

    /// [`Self::packed_transaction`] with its resolve in a pass of its own.
    fn draw_packed_target(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        buffer: &wgpu::Buffer,
        members: &[Member<'_, '_>],
        tactical: Option<[u32; 4]>,
        camera: CameraUniform,
        camera_group: &wgpu::BindGroup,
        surface: Option<&PackedSurface>,
    ) -> TerrainBatchStats {
        let mut tail = None;
        let mut stats = self.packed_transaction(
            encoder,
            color,
            depth,
            buffer,
            members,
            tactical,
            camera,
            camera_group,
            surface,
            &mut tail,
        );
        if let Some(resolve) = tail {
            stats.passes += self.resolve_packed(encoder, color, depth, &resolve);
        }
        stats
    }

    /// Record `members`, pairwise-disjoint composites (a lone one when it
    /// warps), as one transaction: its scratch passes
    /// here, its resolve left in `tail`. A previous resolve in `tail` lands
    /// first: this snapshot reads its pixels and reuses its scratch. Every
    /// piece is scissored inside its own composite's rectangle, so outside
    /// them nothing is admitted and the union's other pixels would only
    /// discard; the passes cover just them, and each member's pixels resolve
    /// with only its own snapshot, stencil, selector and Z policy.
    fn packed_transaction(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        buffer: &wgpu::Buffer,
        members: &[Member<'_, '_>],
        tactical: Option<[u32; 4]>,
        camera: CameraUniform,
        camera_group: &wgpu::BindGroup,
        surface: Option<&PackedSurface>,
        tail: &mut Option<PackedResolve>,
    ) -> TerrainBatchStats {
        let tactical = tactical.unwrap_or([
            0,
            0,
            camera.screen_size[0] as u32,
            camera.screen_size[1] as u32,
        ]);
        // A surface's pieces clip in camera pixels, then scale into its own
        // pixels. A whole scale covers whole blocks; the sidebar's Large size
        // (1.5) lays a camera pixel across a fractional span, so its
        // rectangles round outward to keep every covered pixel inside.
        let scale = surface.map_or(1.0, |surface| surface.scale);
        let size = surface
            .map(|surface| &surface.targets)
            .unwrap_or_else(|| self.targets.as_ref().expect("packed draw after prepare"))
            .source_color
            .size();
        let scaled = |rect: [u32; 4]| {
            if scale == 1.0 {
                return rect;
            }
            let left = (rect[0] as f32 * scale).floor() as u32;
            let top = (rect[1] as f32 * scale).floor() as u32;
            let right = (((rect[0] + rect[2]) as f32 * scale).ceil() as u32).min(size.width);
            let bottom = (((rect[1] + rect[3]) as f32 * scale).ceil() as u32).min(size.height);
            [
                left.min(right),
                top.min(bottom),
                right.saturating_sub(left),
                bottom.saturating_sub(top),
            ]
        };
        let mut transactions = Vec::with_capacity(members.len());
        let mut pieces = 0;
        for member in members {
            let Some(first) = member.pieces.first() else {
                continue;
            };
            let Some(rect) = composite_rect(member.pieces, camera, tactical).map(scaled) else {
                continue;
            };
            pieces += member.pieces.len();
            // A warp's parities are in world pixels, which the camera's zoom
            // maps to target pixels (`warp_param`). Only world draws warp, at
            // surface scale 1, whatever the camera zoom: the sidebar's packed
            // layers (mask and gclock selectors, `draw_packed_surface`) never
            // do.
            debug_assert!(
                scale == 1.0 || !warps(first.instance, member.render_z),
                "a packed warp blit draws through the camera, at surface scale 1"
            );
            let params = Params {
                rect,
                selector: first.instance.draw_state.native_selector_bits(),
                warp: warp_param(
                    first.instance,
                    member.render_z,
                    rect,
                    tactical,
                    camera,
                    member.pieces,
                ),
                reads_depth: u32::from(member.render_z != RenderZPolicy::None),
                zoom: camera.zoom,
                subpixel_offset_y: camera.subpixel_offset[1],
            };
            // Selector0 is the original opaque copy (494B60), also used when
            // a signed candidate cannot be compared as a wrapped hardware depth.
            let writes = matches!(
                member.render_z,
                RenderZPolicy::ReadWrite | RenderZPolicy::AlphaReadWrite
            );
            transactions.push((member.pieces, params, writes));
        }
        if transactions.is_empty() {
            return TerrainBatchStats::default();
        }
        let mut passes = 0;
        if let Some(previous) = tail.take() {
            passes += self.resolve_packed(encoder, color, depth, &previous);
        }
        let surface_size = [size.width, size.height];
        let any_warp = transactions.iter().any(|&(_, params, _)| params.warp != 0);
        let (snap_chunk, snap_range) = self.push_ndc_rects(
            surface_size,
            transactions.iter().map(|&(_, params, _)| {
                if params.warp == 0 {
                    params.rect
                } else {
                    read_halo(params.rect, size.width, params.zoom)
                }
            }),
        );
        let (clear_chunk, clear_range) = if any_warp {
            self.push_ndc_rects(
                surface_size,
                transactions.iter().map(|&(_, params, _)| params.rect),
            )
        } else {
            (snap_chunk, snap_range.clone())
        };
        self.packed.read_scratch.clear();
        self.packed.write_scratch.clear();
        for &(_, params, writes) in &transactions {
            let instance = PackedResolveInstance {
                rect: pixel_rect_ndc(params.rect, surface_size).bounds,
                selector: params.selector,
                warp: params.warp,
                reads_depth: params.reads_depth,
                zoom: params.zoom,
                subpixel_offset_y: params.subpixel_offset_y,
            };
            if writes {
                self.packed.write_scratch.push(instance);
            } else {
                self.packed.read_scratch.push(instance);
            }
        }
        let resolve_read = (!self.packed.read_scratch.is_empty())
            .then(|| self.packed.resolve_instances.push(&self.packed.read_scratch));
        let resolve_write = (!self.packed.write_scratch.is_empty())
            .then(|| self.packed.resolve_instances.push(&self.packed.write_scratch));
        let packed = &self.packed;
        let targets = surface
            .map(|surface| &surface.targets)
            .unwrap_or_else(|| self.targets.as_ref().expect("packed draw after prepare"));
        let stencil = surface.map(|surface| &surface.stencil).unwrap_or_else(|| {
            packed
                .stencil
                .as_ref()
                .expect("packed source after prepare")
        });
        let binding = surface
            .map(|surface| surface.packed_bind_group.clone())
            .unwrap_or_else(|| {
                packed
                    .transaction_bind_group
                    .as_ref()
                    .expect("packed bind group after prepare")
                    .clone()
            });
        let attachment = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let source_clip = scaled(tactical);
        let source_clip = [
            source_clip[0].min(size.width),
            source_clip[1].min(size.height),
            source_clip[2].min(size.width.saturating_sub(source_clip[0])),
            source_clip[3].min(size.height.saturating_sub(source_clip[1])),
        ];
        // Snapshot read halo as well as stores. No other family or parent can
        // run between this snapshot and its packed resolve.
        let snapshot = |pass: &mut wgpu::RenderPass<'_>, pipeline: &wgpu::RenderPipeline| {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &targets.source, &[]);
            pass.set_vertex_buffer(0, self.rects.buffer(snap_chunk).slice(..));
            pass.draw(0..6, snap_range.clone());
        };
        let source = |pass: &mut wgpu::RenderPass<'_>| {
            pass.set_pipeline(&packed.clear);
            pass.set_vertex_buffer(0, self.rects.buffer(clear_chunk).slice(..));
            pass.draw(0..6, clear_range.clone());
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.set_bind_group(0, camera_group, &[]);
            pass.set_scissor_rect(
                source_clip[0],
                source_clip[1],
                source_clip[2],
                source_clip[3],
            );
            let mut bound_kind: Option<PackedSpriteKind> = None;
            let mut bound_source: Option<*const wgpu::BindGroup> = None;
            let mut bound_material: Option<*const wgpu::BindGroup> = None;
            for &(pieces, params, _) in &transactions {
                let mut i = 0;
                while i < pieces.len() {
                    let piece = &pieces[i];
                    if piece_scissor(piece.instance, camera, tactical).is_none() {
                        i += 1;
                        continue;
                    }
                    assert_eq!(
                        piece.instance.draw_state.native_selector_bits(),
                        params.selector,
                        "one parent has one native selector"
                    );
                    let src_ptr = piece.source as *const wgpu::BindGroup;
                    let mat_ptr = piece.material as *const wgpu::BindGroup;
                    let start = piece.index;
                    let mut count = 1u32;
                    while let Some(next) = pieces.get(i + count as usize) {
                        if next.kind == piece.kind
                            && std::ptr::eq(next.source, piece.source)
                            && std::ptr::eq(next.material, piece.material)
                            && next.index == start + count
                            && piece_scissor(next.instance, camera, tactical).is_some()
                        {
                            assert_eq!(
                                next.instance.draw_state.native_selector_bits(),
                                params.selector,
                                "one parent has one native selector"
                            );
                            count += 1;
                        } else {
                            break;
                        }
                    }
                    if bound_kind != Some(piece.kind) {
                        pass.set_pipeline(match piece.kind {
                            PackedSpriteKind::Shp => &packed.shp,
                            PackedSpriteKind::Voxel => &packed.voxel,
                            PackedSpriteKind::IndexMask => &packed.mask,
                            PackedSpriteKind::UiPalette => &packed.ui,
                        });
                        bound_kind = Some(piece.kind);
                    }
                    if bound_source != Some(src_ptr) {
                        pass.set_bind_group(1, piece.source, &[]);
                        bound_source = Some(src_ptr);
                    }
                    if bound_material != Some(mat_ptr) {
                        pass.set_bind_group(2, piece.material, &[]);
                        bound_material = Some(mat_ptr);
                    }
                    pass.draw(0..6, start..start + count);
                    i += count as usize;
                }
            }
        };
        let scratch = [
            attachment(&stencil.words),
            attachment(&stencil.candidates),
            attachment(&targets.words),
            attachment(&targets.depth),
        ];
        match &self.packed_snapshot_pipeline {
            // The snapshot writes only the destination scratch (attachments 2
            // and 3) from the live attachments, the stencil draws only the
            // stencil (0 and 1), so they share one pass.
            Some(pipeline) => {
                let label = "Packed destination snapshot and admitted source";
                let mut pass = scratch_pass(encoder, label, &scratch);
                snapshot(&mut pass, pipeline);
                source(&mut pass);
            }
            None => {
                let label = "Packed destination snapshot";
                snapshot(
                    &mut scratch_pass(encoder, label, &scratch[2..]),
                    &self.snapshot_pipeline,
                );
                let label = "Whole composite admitted source";
                source(&mut scratch_pass(encoder, label, &scratch[..2]));
            }
        }
        *tail = Some(PackedResolve {
            surface_size,
            binding,
            resolve_read,
            resolve_write,
            #[cfg(any(test, feature = "test-support", feature = "perf"))]
            tactical: surface.is_none(),
        });
        let scratch = 1 + usize::from(self.packed_snapshot_pipeline.is_none());
        #[cfg(any(test, feature = "test-support", feature = "perf"))]
        if surface.is_none() {
            self.packed_stats.waves += 1;
            self.packed_stats.passes += scratch;
            self.packed_stats.pieces += pieces;
        }
        self.submission.note_closed_passes(encoder, scratch);
        TerrainBatchStats {
            pieces,
            waves: 1,
            passes: passes + scratch,
            tile_dependencies: 0,
        }
    }

    /// Draw `resolve` in a pass of its own. Returns the passes closed (one).
    pub(super) fn resolve_packed(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        resolve: &PackedResolve,
    ) -> usize {
        #[cfg(any(test, feature = "test-support", feature = "perf"))]
        if resolve.tactical {
            self.packed_stats.passes += 1;
        }
        let label = "Packed whole composite resolve";
        self.live_pass(encoder, color, depth, label, |renderer, pass| {
            renderer.record_packed_resolve(pass, resolve);
        })
    }

    /// Record `resolve` into a pass over the live colour and depth.
    pub(super) fn record_packed_resolve(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        resolve: &PackedResolve,
    ) {
        let packed = &self.packed;
        pass.set_scissor_rect(0, 0, resolve.surface_size[0], resolve.surface_size[1]);
        pass.set_bind_group(0, &resolve.binding, &[]);
        if let Some((chunk, ref range)) = resolve.resolve_read {
            pass.set_pipeline(&packed.resolve_read);
            pass.set_vertex_buffer(0, packed.resolve_instances.buffer(chunk).slice(..));
            pass.draw(0..6, range.clone());
        }
        if let Some((chunk, ref range)) = resolve.resolve_write {
            pass.set_pipeline(&packed.resolve_write);
            pass.set_vertex_buffer(0, packed.resolve_instances.buffer(chunk).slice(..));
            pass.draw(0..6, range.clone());
        }
    }
}

/// A packed transaction's resolve into the live colour and depth, after its
/// scratch passes: in a pass of its own or first in the next pass over them
/// (`LiveTail`). Nothing else may draw the scratch before it.
pub(super) struct PackedResolve {
    surface_size: [u32; 2],
    binding: wgpu::BindGroup,
    resolve_read: Option<(usize, std::ops::Range<u32>)>,
    resolve_write: Option<(usize, std::ops::Range<u32>)>,
    /// True for tactical world draws (excluded for sidebar packed layers).
    #[cfg(any(test, feature = "test-support", feature = "perf"))]
    tactical: bool,
}

/// One composite of a packed transaction: its pieces and Z policy.
#[derive(Clone, Copy)]
struct Member<'p, 'a> {
    pieces: &'p [PackedCompositePiece<'a>],
    render_z: RenderZPolicy,
}

/// Whether this draw's leaf reads the word `warp` to its right. Selector bit 8
/// picks a Z-read warp blitter (`BlitTransLucent75AlphaZReadWarp` 0x004953F0
/// and its 50/25 siblings); the Z-writing selector ignores it (0x00495D60,
/// 0x00499860). A colour word sends Bit_Blit 0x004373B0 to the tinted slot
/// (TEST CX,CX at 0x00437894), whose warp thunk (0x00495530) calls the plain
/// leaf with warp 0. Unit 0x0073B140, the voxel body these draws come from,
/// passes DrawVoxelBody's colour word there.
pub(super) fn warps(instance: &SpriteInstance, render_z: RenderZPolicy) -> bool {
    instance.draw_state.native_selector_bits() & 8 != 0
        && !matches!(
            render_z,
            RenderZPolicy::ReadWrite | RenderZPolicy::AlphaReadWrite
        )
        && instance.palette_light.colour_word() == 0
}

/// The resolve's `warp` uniform: 0 without a warp, else 4 plus the parities
/// the shader's `warp_words` seeds from. Bit_Blit 0x004373B0 measures its
/// first row from the A-buffer's top, whose rect is the tactical view
/// (Set_View_Dimensions 0x004A8960, 0x004A8AB6..0x004A8AD7), and takes the
/// clipped left x on the screen; Build_Tactical_View_Rect 0x0072AD20 puts
/// the stock tactical view at x 0, so VERA measures it from its tactical
/// left. `rect` is the composite's clipped rect, in native pixels.
///
/// A zoomed camera (`docs/en/zoom-one-pass.md`) draws each world pixel as a
/// `zoom`-sized block, so the parities are of world pixels: the tactical top
/// and left are the world pixels holding their target pixels (target pixel
/// `p` is world pixel `floor((p + 0.5) / zoom)`), and the clipped left is the
/// leftmost snapped world-pixel left edge of `pieces`
/// (`floor(position - camera_pos + 0.5)`, as the blitters snap), clipped to
/// the tactical left. The shader reads with the same world rows.
///
/// RESIDUAL: RLE_Blit 0x00437A10, which VXL_CacheBlit 0x0070750E uses for
/// cached voxels, also XORs the warp by 3 for every source row its clip
/// skips (0x00437D5B), and its tinted slot keeps the warp (0x00498C90).
/// Unit bodies take Bit_Blit, so only a cached voxel clipped an odd number
/// of rows at the tactical top, or a tinted one, ripples in the other phase.
fn warp_param(
    instance: &SpriteInstance,
    render_z: RenderZPolicy,
    rect: [u32; 4],
    tactical: [u32; 4],
    camera: CameraUniform,
    pieces: &[PackedCompositePiece<'_>],
) -> u32 {
    if !warps(instance, render_z) {
        return 0;
    }
    if camera.zoom == 1.0 {
        return 4 | ((tactical[1] & 1) << 1) | ((rect[0] ^ tactical[0]) & 1);
    }
    let world = |target: u32, axis: usize| {
        ((target as f32 + 0.5 - camera.subpixel_offset[axis]) / camera.zoom).floor() as i64
    };
    let tactical_left = world(tactical[0], 0);
    let top = world(tactical[1], 1);
    let left = pieces
        .iter()
        .filter(|piece| piece_scissor(piece.instance, camera, tactical).is_some())
        .map(|piece| {
            ((piece.instance.position[0] - camera.camera_pos[0] + 0.5).floor() as i64)
                .max(tactical_left)
        })
        .min()
        .unwrap_or(tactical_left);
    4 | (((top & 1) as u32) << 1) | (((left ^ tactical_left) & 1) as u32)
}

fn composite_rect(
    pieces: &[PackedCompositePiece<'_>],
    camera: crate::render::batch::CameraUniform,
    tactical: [u32; 4],
) -> Option<[u32; 4]> {
    pieces
        .iter()
        .filter_map(|piece| piece_scissor(piece.instance, camera, tactical))
        .reduce(union)
}

/// Bounding rectangle of two `[x, y, width, height]` rectangles.
pub(super) fn union(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    let x = a[0].min(b[0]);
    let y = a[1].min(b[1]);
    [
        x,
        y,
        (a[0] + a[2]).max(b[0] + b[2]) - x,
        (a[1] + a[3]).max(b[1] + b[3]) - y,
    ]
}

/// A pass over the packed transaction's stencil and destination scratch.
fn scratch_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    color_attachments: &[Option<wgpu::RenderPassColorAttachment<'_>>],
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments,
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// A warp's stores plus the up to three words right of them it reads, within
/// a surface `width` wide. At a zoomed camera a word is a `zoom`-wide world
/// pixel: the shader reads up to `3 * zoom + 0.5` target pixels on
/// (`terrain_packed.wgsl` `snapshot_word`).
fn read_halo(rect: [u32; 4], width: u32, zoom: f32) -> [u32; 4] {
    let reach = if zoom == 1.0 {
        3
    } else {
        (3.0 * zoom + 0.5).ceil() as u32
    };
    [
        rect[0],
        rect[1],
        (rect[2] + reach).min(width - rect[0]),
        rect[3],
    ]
}
