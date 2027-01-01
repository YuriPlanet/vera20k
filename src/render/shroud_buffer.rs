//! Shared tactical ABuffer — native per-pixel palette-row input.
//!
//! The original engine writes SHROUD.SHP/FOG.SHP into a 16-bit circular buffer;
//! each tile/sprite blitter uses A to select a palette row. The GPU composes
//! one texture in place (`shroud_compose.wgsl`). Its first channel stores A.
//! Smooth fog adds a second byte for mist over explored ground.
//!
//! 1. Clear to the neutral 0x7F, then copy/blend the selected frames' raw
//!    bytes from R8Uint atlases, in native cell order;
//!    translucent fog can instead reconstruct a continuous field here.
//! 2. Rescale it under the AlphaShapeClass glows through a scratch copy;
//! 3. Every world blitter, surface line and A-gated surface store reads this
//!    same texture. Play never reads it back to the CPU.
//!
//! Original493DF0/494B60/4990E0 select a palette row with A. Native surface
//! lines store their packed color directly, and shadow497390 halves the existing
//! destination without reading A. There is no later framebuffer curtain.
//!
//! The lattice is FLAT: the native per-cell blit
//! (`Tactical_layer_shroud_edges @ 0x006D3660`) zeroes the cell coord's Z
//! before projecting, so terrain height never shifts a shroud frame and the
//! diamonds tile the screen without gaps at height discontinuities.
//!
//! ## Dependency rules
//! - Part of render/ — reads FogState (no mutation), draws through Device/Queue.

use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::terrain::{iso_to_screen, screen_to_iso};
use crate::rules::alpha_image_assets::AlphaImage;
use crate::sim::intern::InternedId;
use crate::sim::vision::FogState;
use std::ops::Range;
use std::sync::Arc;
use wgpu::util::DeviceExt;

mod smooth;

/// Tactical clear value written by6D3F9F. A selects a palette row; it is not
/// itself a universal RGB brightness multiplier.
const NEUTRAL: u8 = 0x7F;

/// The default retains native A. The optional translucent style uses 500;
/// simulation visibility and shroud knowledge stay unchanged.
/// The lift also halves the AlphaShapeClass glows, which share the plane with
/// the shroud.
const FOG_STRENGTH_MILLI: u32 = 1000;

/// Lift one A value toward [`NEUTRAL`] by `strength_milli` (0 = no shading,
/// 1000 = native). Every A reader's WGSL (`fog_lifted_a`) applies the same
/// integer expression; this one serves readbacks.
pub fn fog_lifted_a(a: u8, strength_milli: u32) -> u8 {
    let delta = i32::from(a) - i32::from(NEUTRAL);
    (i32::from(NEUTRAL) + delta * strength_milli as i32 / 1000).clamp(0, 255) as u8
}

/// SHP transparent pixel marker — skip (don't overwrite buffer).
const TRANSPARENT: u8 = 0xFE;
const SHROUD_CELL_PAD: i32 = 8;

/// Inputs retained by the scenario/House owners, sampled for this draw.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FogDrawOptions {
    pub fog_of_war: bool,
    pub current_house_defeated: bool,
}

/// One visited cell of a rebuild, in native order: where its frames land and
/// which frames it selects, [`NO_FRAME`] for none. The first is copied, the
/// second (FOG.SHP only) blended.
///
/// Once fades settle, equal cells, frame sets, glows and camera give the same
/// plane. Most ticks can keep it even as fog changes outside the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CellBlits {
    origin: [i32; 2],
    frames: [u16; 2],
    /// Extra light over explored ground, applied to the fog channel only.
    unit_light: u8,
}

/// What a composed A plane showed, for [`ShroudBuffer::shows_kept`].
#[derive(Default)]
pub struct KeptPlane {
    /// The plane's world origin, which `blits` are relative to.
    origin: [i32; 2],
    blits: Vec<CellBlits>,
    options: FogDrawOptions,
    fog_strength_milli: u32,
    epoch: u64,
}

impl KeptPlane {
    pub fn origin(&self) -> [i32; 2] {
        self.origin
    }
}

/// The blits of `blits`, whose origins are relative to the world pixel
/// `origin`, that land on the world pixels `area` (left, top, right, bottom),
/// at their world origins. A pixel's A depends on these alone, in this order.
fn blits_over(
    area: [i32; 4],
    canvas: [i32; 2],
    blits: &[CellBlits],
    origin: [i32; 2],
) -> impl Iterator<Item = ([i32; 2], [u16; 2], u8)> + '_ {
    blits
        .iter()
        .map(move |blit| {
            let world = [blit.origin[0] + origin[0], blit.origin[1] + origin[1]];
            (world, blit.frames, blit.unit_light)
        })
        .filter(move |([x, y], _, _)| {
            *x < area[2] && x + canvas[0] > area[0] && *y < area[3] && y + canvas[1] > area[1]
        })
}

const NO_FRAME: u16 = u16::MAX;
/// The frame of a cell nobody has seen (`-2`, [`native_frame_index`]).
const FULL_SHROUD_FRAME: u16 = 15;

/// One AlphaShapeClass glow (`sim::world::alpha_shape`): its origin in
/// absolute world pixels, its type's AlphaImage and the frame it draws
/// (0 in stock; Ares' facing frame for a Techno).
#[derive(Debug, Clone)]
pub struct AlphaShapeDraw {
    pub origin: [i32; 2],
    pub image: Arc<AlphaImage>,
    pub frame: u16,
}

/// Images are immutable rules resources, so the same allocation is the same
/// image and a frame's list compares without reading pixels.
impl PartialEq for AlphaShapeDraw {
    fn eq(&self, other: &Self) -> bool {
        self.origin == other.origin
            && self.frame == other.frame
            && Arc::ptr_eq(&self.image, &other.image)
    }
}

/// What the shroud brightness buffer writes for one cell.
///
/// Split out of the rebuild loop so the decision can be tested without a GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellFill {
    /// Leave the neutral value — nothing to darken here.
    None,
    /// Blit this SHROUD.SHP frame.
    Frame(usize),
}

/// Decide what one cell contributes to the shroud brightness buffer.
///
/// Native6FB170 changes Cell+12C shroud knowledge only without sustained sight;
/// native578100 consumes pending departure conceal at the120-frame Logic boundary.
/// FogState publishes that selected-cell result here. This CPU decision comparison
/// does not certify the complete native edge cache or GPU pixel composition.
pub fn cell_fill(fog: &FogState, owner: InternedId, rx: u16, ry: u16, lut: &[u8; 256]) -> CellFill {
    // Original6D8700 ->4801F0 ->47EFE0 selects the actual SHROUD frame15.
    // Stock frame15 stores A2, not zero: this also decides native rally pass
    // admission. The archive bytes belong to the existing frame-data owner.
    if !fog.is_cell_revealed(owner, rx, ry) || fog.is_cell_gap_covered(owner, rx, ry) {
        return CellFill::Frame(15);
    }
    let bitmask = fog.shroud_edge_mask_8bit(owner, rx, ry);
    if bitmask == 0 {
        return CellFill::None; // Fully revealed — already bright.
    }
    match lut[bitmask as usize] {
        0xFF => CellFill::None,
        0xFE => CellFill::Frame(15),
        idx => CellFill::Frame(idx as usize),
    }
}

pub use crate::sim::vision::SHROUD_EDGE_LUT;

/// One SHROUD.SHP or FOG.SHP frame set: its raw bytes as an R8Uint atlas the
/// compositor reads, frames stacked down columns. Created once with the set;
/// viewport, camera and fog changes reuse it.
struct FrameAtlas {
    canvas: [u32; 2],
    count: usize,
    per_column: u32,
    view: wgpu::TextureView,
    /// No two cells' stores can meet (see [`cells_disjoint`]), so copies and
    /// blends of different cells commute.
    cells_disjoint: bool,
    /// The compositor's binding of this atlas, made with its first use.
    binding: Option<wgpu::BindGroup>,
}

impl FrameAtlas {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frames: Vec<Vec<u8>>,
        canvas: [u32; 2],
    ) -> Self {
        let area = canvas[0] as usize * canvas[1] as usize;
        assert!(frames.iter().all(|frame| frame.len() == area));
        let limit = device.limits().max_texture_dimension_2d;
        let count = u32::try_from(frames.len()).unwrap_or(u32::MAX);
        let Some((size, per_column)) = frame_atlas_size(count, canvas, limit) else {
            // A mod's SHROUD.SHP or FOG.SHP past the device's textures: the
            // shroud draws without its frames rather than not at all.
            log::error!(
                "Shroud frame atlas: {count} frames of {}x{} px do not fit this GPU's {limit} px textures; the frames are left out",
                canvas[0],
                canvas[1]
            );
            return Self::new(device, queue, Vec::new(), canvas);
        };
        let mut texels = vec![TRANSPARENT; size[0] as usize * size[1] as usize];
        if area != 0 {
            for (index, frame) in frames.iter().enumerate() {
                let [x, y] = atlas_origin(index, per_column, canvas);
                for (row, source) in frame.chunks_exact(canvas[0] as usize).enumerate() {
                    let start = (y as usize + row) * size[0] as usize + x as usize;
                    texels[start..start + source.len()].copy_from_slice(source);
                }
            }
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Shroud frame atlas"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        crate::render::atlas_growth::write_texels(queue, &texture, [0, 0], size, 1, &texels);
        Self {
            canvas,
            count: frames.len(),
            per_column,
            view: texture.create_view(&Default::default()),
            cells_disjoint: cells_disjoint(&frames, canvas),
            binding: None,
        }
    }

    fn has(&self, frame: u16) -> bool {
        frame != NO_FRAME && usize::from(frame) < self.count
    }
}

/// The frame atlas for `count` frames of `canvas` px within a `limit` px
/// texture, with its frames per column, or `None` when no column layout fits.
fn frame_atlas_size(count: u32, canvas: [u32; 2], limit: u32) -> Option<([u32; 2], u32)> {
    let per_column = (limit / canvas[1].max(1)).max(1);
    let size = [
        (count.div_ceil(per_column).saturating_mul(canvas[0])).max(1),
        (count.min(per_column).saturating_mul(canvas[1])).max(1),
    ];
    (size[0] <= limit && size[1] <= limit).then_some((size, per_column))
}

fn atlas_origin(index: usize, per_column: u32, canvas: [u32; 2]) -> [u32; 2] {
    let index = index as u32;
    [
        index / per_column * canvas[0],
        index % per_column * canvas[1],
    ]
}

/// Whether two different cells' stores can never meet: the union of every
/// frame's stored (non-FE) pixels misses itself at each lattice offset at
/// which two canvases overlap. Stock SHROUD and FOG diamonds tile exactly.
fn cells_disjoint(frames: &[Vec<u8>], canvas: [u32; 2]) -> bool {
    let [width, height] = canvas.map(|v| v as i32);
    if frames.is_empty() || width == 0 || height == 0 {
        return true;
    }
    let stored: Vec<bool> = (0..(width * height) as usize)
        .map(|i| frames.iter().any(|frame| frame[i] != TRANSPARENT))
        .collect();
    // The shared projection's lattice, one cell from a base well inside u16.
    let base = iso_to_screen(1024, 1024, 0);
    let offset = |rx: i32, ry: i32| {
        let (x, y) = iso_to_screen((1024 + rx) as u16, (1024 + ry) as u16, 0);
        [(x - base.0) as i32, (y - base.1) as i32]
    };
    let step = offset(1, 0).map(|v| v.abs().max(1));
    let reach = [(width - 1) / step[0], (height - 1) / step[1]];
    for u in -reach[0]..=reach[0] {
        for v in -reach[1]..=reach[1] {
            // u = rx - ry and v = rx + ry share parity.
            if (u, v) == (0, 0) || (u + v) % 2 != 0 {
                continue;
            }
            let [dx, dy] = offset((u + v) / 2, (v - u) / 2);
            for y in 0.max(-dy)..height.min(height - dy) {
                for x in 0.max(-dx)..width.min(width - dx) {
                    if stored[(y * width + x) as usize]
                        && stored[((y + dy) * width + x + dx) as usize]
                    {
                        return false;
                    }
                }
            }
        }
    }
    true
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CellInstance {
    origin: [i32; 2],
    atlas: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GlowInstance {
    scratch: [i32; 2],
    size: [i32; 2],
    plane: [i32; 2],
    image: [i32; 2],
}

/// Map a world pixel to the plane. At a distance each texel represents
/// exactly the world pixel the camera displays at that target pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PlaneLayout {
    size: [u32; 2],
    scale: f32,
}

impl PlaneLayout {
    fn for_view(screen: [u32; 2], zoom: f32, limit: u32) -> Self {
        let size = virtual_dimensions(screen, zoom);
        // When zoomed in (`zoom > 1.0`) on a target already within `limit`,
        // keep the 1:1 world-pixel plane (`scale == 1.0`) by capping the +1
        // subpixel margin at `limit` instead of falling back to an unshifted
        // `scale > 1.0` plane.
        if zoom > 1.0 && screen.iter().all(|&v| v <= limit) {
            return Self {
                size: size.map(|v| v.min(limit)),
                scale: 1.0,
            };
        }
        if zoom < 0.5 || size.iter().any(|&v| v > limit) {
            Self {
                size: screen.map(|v| v.max(1)),
                scale: zoom,
            }
        } else {
            Self { size, scale: 1.0 }
        }
    }

    /// The first target pixel whose center samples at or past each edge.
    /// The final rounded-up world pixel may project just beyond the target.
    fn project_rect(self, rect: [i32; 4]) -> [i32; 4] {
        if self.scale == 1.0 {
            return rect;
        }
        // Match the subpixel shift of world_block_corner in tactical_a.wgsl.
        std::array::from_fn(|i| {
            let edge = (rect[i] as f32 * self.scale + (1.0 / 64.0 - 0.5)).ceil() as i32;
            edge.clamp(0, self.size[i % 2] as i32)
        })
    }
}

/// Composition target, cell canvas, and projection. Uniforms are padded to
/// a multiple of 16 bytes for WebGL.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ComposeParams {
    target_size: [f32; 2],
    extent: [f32; 2],
    scale: f32,
    dim_range: f32,
    pad: [f32; 2],
}

/// Instance indices of one cell run: its copies, then its blends.
struct CellRun {
    copies: Range<u32>,
    blends: Range<u32>,
}

/// A vertex buffer that grows to the largest upload.
#[derive(Default)]
pub struct InstanceUpload {
    buffer: Option<wgpu::Buffer>,
}

impl InstanceUpload {
    /// The buffer of the last write, if any.
    pub fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.buffer.as_ref()
    }

    pub fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &'static str,
        bytes: &[u8],
    ) -> &wgpu::Buffer {
        let size = (bytes.len() as u64).max(16);
        if self
            .buffer
            .as_ref()
            .is_none_or(|buffer| buffer.size() < size)
        {
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let buffer = self.buffer.as_ref().expect("allocated above");
        queue.write_buffer(buffer, 0, bytes);
        buffer
    }
}

/// The GPU programs and transient state that compose the plane. Made with
/// the first composition, so A fixtures never compile them.
struct Compositor {
    cell_layout: wgpu::BindGroupLayout,
    copy: wgpu::RenderPipeline,
    blend: wgpu::RenderPipeline,
    smooth: wgpu::RenderPipeline,
    glow_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    glow: wgpu::RenderPipeline,
    cell_params: wgpu::Buffer,
    glow_params: wgpu::Buffer,
    cell_upload: InstanceUpload,
    glow_upload: InstanceUpload,
    /// The glow binding of the current plane view.
    glow_binding: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    /// Glow results before their copy back; grows to the largest group.
    scratch: Option<wgpu::Texture>,
    /// One binding per distinct glow image frame, holding its allocation.
    images: Vec<(Arc<AlphaImage>, u16, wgpu::BindGroup)>,
    cells: Vec<CellInstance>,
    runs: Vec<CellRun>,
    glows: Vec<GlowInstance>,
    glow_images: Vec<usize>,
    glow_groups: Vec<Range<usize>>,
}

const CELL_STRIDE: u64 = std::mem::size_of::<CellInstance>() as u64;
const GLOW_STRIDE: u64 = std::mem::size_of::<GlowInstance>() as u64;

pub fn layout_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    }
}

pub fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    layout_entry(
        binding,
        wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
    )
}

pub fn texture_entry(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    layout_entry(
        binding,
        wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
    )
}

fn params_buffer(device: &wgpu::Device, label: &'static str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: std::mem::size_of::<ComposeParams>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub fn compose_shader_source() -> &'static str {
    include_str!("shroud_compose.wgsl")
}

impl Compositor {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Tactical A composition"),
            source: wgpu::ShaderSource::Wgsl(compose_shader_source().into()),
        });
        let cell_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Shroud frame atlas"),
            entries: &[
                uniform_entry(0),
                texture_entry(1, wgpu::TextureSampleType::Uint),
            ],
        });
        let glow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Glow A source"),
            entries: &[
                uniform_entry(2),
                texture_entry(3, wgpu::TextureSampleType::Float { filterable: false }),
            ],
        });
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Glow AlphaImage"),
            entries: &[texture_entry(0, wgpu::TextureSampleType::Uint)],
        });
        let pipeline = |label,
                        layouts: &[Option<&wgpu::BindGroupLayout>],
                        vertex: &'static str,
                        attributes: &[wgpu::VertexAttribute],
                        stride: u64,
                        fragment: &'static str,
                        blend: Option<wgpu::BlendState>| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: layouts,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::RED | wgpu::ColorWrites::GREEN,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let cell_attributes = wgpu::vertex_attr_array![0 => Sint32x2, 1 => Uint32x2];
        let glow_attributes =
            wgpu::vertex_attr_array![0 => Sint32x2, 1 => Sint32x2, 2 => Sint32x2, 3 => Sint32x2];
        // A - (127 - byte), clamped at zero by the unorm target.
        let subtract = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::ReverseSubtract,
        };
        let copy = pipeline(
            "Shroud frame copy (47EFE0)",
            &[Some(&cell_layout)],
            "vs_cell",
            &cell_attributes,
            CELL_STRIDE,
            "fs_copy",
            None,
        );
        let blend = pipeline(
            "Fog frame blend (47F250)",
            &[Some(&cell_layout)],
            "vs_cell",
            &cell_attributes,
            CELL_STRIDE,
            "fs_blend",
            Some(wgpu::BlendState {
                color: subtract,
                alpha: subtract,
            }),
        );
        let smooth = pipeline(
            "Translucent fog",
            &[Some(&cell_layout)],
            "vs_fog",
            &wgpu::vertex_attr_array![0 => Sint32x2, 1 => Unorm8x4, 2 => Unorm8x4,
                3 => Unorm8x4, 4 => Unorm8x4, 5 => Uint8x4],
            std::mem::size_of::<smooth::Patch>() as u64,
            "fs_fog",
            None,
        );
        let glow = pipeline(
            "AlphaShape glow (421350)",
            &[Some(&glow_layout), Some(&image_layout)],
            "vs_glow",
            &glow_attributes,
            GLOW_STRIDE,
            "fs_glow",
            None,
        );
        Self {
            cell_layout,
            copy,
            blend,
            smooth,
            glow_layout,
            image_layout,
            glow,
            cell_params: params_buffer(device, "Shroud cell parameters"),
            glow_params: params_buffer(device, "Glow scratch parameters"),
            cell_upload: InstanceUpload::default(),
            glow_upload: InstanceUpload::default(),
            glow_binding: None,
            scratch: None,
            images: Vec::new(),
            cells: Vec::new(),
            runs: Vec::new(),
            glows: Vec::new(),
            glow_images: Vec::new(),
            glow_groups: Vec::new(),
        }
    }

    /// Copy each blit's first frame and blend its second onto `target`, in
    /// collection order, after clearing it to [`NEUTRAL`] when `clear`.
    /// Copies alone keep native order through primitive order. A run whose
    /// cells cannot meet draws all its copies, then all its blends; that is
    /// the whole list when the frames tile, else one diagonal's run of
    /// canvases that lie apart.
    fn encode_cells(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        layout: PlaneLayout,
        frames: &mut FrameAtlas,
        blits: &[CellBlits],
        clear: bool,
        fog: Option<&smooth::SmoothFog>,
    ) {
        let patches = fog.map(|fog| fog.patches.as_slice());
        self.cells.clear();
        self.runs.clear();
        let blits = if patches.is_some() { &[] } else { blits };
        let any_blend = blits.iter().any(|blit| frames.has(blit.frames[1]));
        let mut start = 0;
        while start < blits.len() {
            let mut end = blits.len();
            if any_blend && !frames.cells_disjoint {
                // Native6D7312..6D7532: one diagonal shares its Y origin and
                // advances right, so each canvas only meets its neighbors.
                end = start + 1;
                while end < blits.len()
                    && blits[end].origin[1] == blits[start].origin[1]
                    && blits[end].origin[0] - blits[end - 1].origin[0] >= frames.canvas[0] as i32
                {
                    end += 1;
                }
            }
            let mut push = |slot: usize| {
                let first = self.cells.len() as u32;
                for blit in &blits[start..end] {
                    let frame = blit.frames[slot];
                    if frames.has(frame) {
                        self.cells.push(CellInstance {
                            origin: blit.origin,
                            atlas: atlas_origin(
                                usize::from(frame),
                                frames.per_column,
                                frames.canvas,
                            ),
                        });
                    }
                }
                first..self.cells.len() as u32
            };
            let copies = push(0);
            let blends = push(1);
            self.runs.push(CellRun { copies, blends });
            start = end;
        }
        queue.write_buffer(
            &self.cell_params,
            0,
            bytemuck::bytes_of(&ComposeParams {
                target_size: layout.size.map(|v| v as f32),
                extent: frames.canvas.map(|v| v as f32),
                scale: layout.scale,
                dim_range: fog.map_or(1.0, smooth::SmoothFog::dim_range),
                pad: [0.0; 2],
            }),
        );
        let binding = frames.binding.get_or_insert_with(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Shroud frame atlas"),
                layout: &self.cell_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.cell_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&frames.view),
                    },
                ],
            })
        });
        let instances = self.cell_upload.write(
            device,
            queue,
            "Shroud cell blits",
            match patches {
                Some(patches) => bytemuck::cast_slice(patches),
                None => bytemuck::cast_slice(&self.cells),
            },
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Tactical A cells"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if clear {
                        wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(NEUTRAL) / 255.0,
                            g: 0.0,
                            b: 0.0,
                            a: 1.0,
                        })
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &*binding, &[]);
        if let Some(patches) = patches {
            if !patches.is_empty() {
                pass.set_pipeline(&self.smooth);
                pass.set_vertex_buffer(0, instances.slice(..));
                pass.draw(0..4, 0..patches.len() as u32);
            }
            return;
        }
        for run in &self.runs {
            for (pipeline, range) in [(&self.copy, &run.copies), (&self.blend, &run.blends)] {
                if range.is_empty() {
                    continue;
                }
                pass.set_pipeline(pipeline);
                // Slices rather than a first instance: WebGL2 has no base instance.
                pass.set_vertex_buffer(
                    0,
                    instances.slice(
                        u64::from(range.start) * CELL_STRIDE..u64::from(range.end) * CELL_STRIDE,
                    ),
                );
                pass.draw(0..4, 0..range.end - range.start);
            }
        }
    }

    /// `AlphaShapeClass::DrawAll_NoMask @ 0x00421350` over the whole plane,
    /// in vector order. Each glow rescales the A beneath it, so a glow reads
    /// the plane through its own scratch result and copies it back. Glows in
    /// one group never overlap, so they share a pass; an overlap starts the
    /// next group, which reads the earlier group's copies.
    fn encode_glows(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        plane: &wgpu::Texture,
        plane_view: &wgpu::TextureView,
        shapes: &[AlphaShapeDraw],
        camera: [i32; 2],
        layout: PlaneLayout,
    ) {
        self.glows.clear();
        self.glow_images.clear();
        self.glow_groups.clear();
        let limit = device.limits().max_texture_dimension_2d as i32;
        let plane_size = layout.size.map(|v| (v as f32 / layout.scale).ceil() as i32);
        let mut group = 0;
        let mut x = 0;
        let mut extent = [1, 1];
        for shape in shapes {
            let origin = [shape.origin[0] - camera[0], shape.origin[1] - camera[1]];
            let Some(rect) = glow_rect(&shape.image, shape.frame, origin, plane_size) else {
                continue;
            };
            let rect = layout.project_rect(rect);
            let size = [rect[2] - rect[0], rect[3] - rect[1]];
            if size[0] <= 0 || size[1] <= 0 {
                continue;
            }
            let overlaps = self.glows[group..].iter().any(|glow| {
                glow.plane[0] < rect[2]
                    && rect[0] < glow.plane[0] + glow.size[0]
                    && glow.plane[1] < rect[3]
                    && rect[1] < glow.plane[1] + glow.size[1]
            });
            if overlaps || x + size[0] > limit {
                self.glow_groups.push(group..self.glows.len());
                group = self.glows.len();
                x = 0;
            }
            let [frame_x, frame_y, _, _] = shape.image.frame_bounds(shape.frame);
            self.glows.push(GlowInstance {
                scratch: [x, 0],
                size,
                plane: [rect[0], rect[1]],
                image: [origin[0] + frame_x, origin[1] + frame_y],
            });
            let image = self.image_binding(device, queue, &shape.image, shape.frame);
            self.glow_images.push(image);
            x += size[0];
            extent = [extent[0].max(x), extent[1].max(size[1])];
        }
        if group == self.glows.len() {
            return;
        }
        self.glow_groups.push(group..self.glows.len());
        if self.scratch.as_ref().is_none_or(|scratch| {
            (scratch.width() as i32) < extent[0] || (scratch.height() as i32) < extent[1]
        }) {
            let current = self.scratch.as_ref().map_or([0, 0], |scratch| {
                [scratch.width() as i32, scratch.height() as i32]
            });
            self.scratch = Some(create_plane_texture(
                device,
                "Glow scratch",
                [
                    current[0].max(extent[0]) as u32,
                    current[1].max(extent[1]) as u32,
                ],
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                plane.format(),
            ));
        }
        let scratch = self.scratch.as_ref().expect("allocated above");
        queue.write_buffer(
            &self.glow_params,
            0,
            bytemuck::bytes_of(&ComposeParams {
                target_size: [scratch.width() as f32, scratch.height() as f32],
                extent: [0.0; 2],
                scale: layout.scale,
                dim_range: 1.0,
                pad: [0.0; 2],
            }),
        );
        if self
            .glow_binding
            .as_ref()
            .is_none_or(|(view, _)| view != plane_view)
        {
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Glow A source"),
                layout: &self.glow_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.glow_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(plane_view),
                    },
                ],
            });
            self.glow_binding = Some((plane_view.clone(), binding));
        }
        let (_, binding) = self.glow_binding.as_ref().expect("bound above");
        let instances = self.glow_upload.write(
            device,
            queue,
            "Glow rectangles",
            bytemuck::cast_slice(&self.glows),
        );
        let scratch_view = scratch.create_view(&Default::default());
        for group in &self.glow_groups {
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Tactical A glows"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &scratch_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.glow);
                pass.set_bind_group(0, binding, &[]);
                for index in group.clone() {
                    pass.set_bind_group(1, &self.images[self.glow_images[index]].2, &[]);
                    let offset = index as u64 * GLOW_STRIDE;
                    pass.set_vertex_buffer(0, instances.slice(offset..offset + GLOW_STRIDE));
                    pass.draw(0..4, 0..1);
                }
            }
            for glow in &self.glows[group.clone()] {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: scratch,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: glow.scratch[0] as u32,
                            y: glow.scratch[1] as u32,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: plane,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: glow.plane[0] as u32,
                            y: glow.plane[1] as u32,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: glow.size[0] as u32,
                        height: glow.size[1] as u32,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    /// The binding of one glow image frame, uploaded with its first use.
    fn image_binding(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &Arc<AlphaImage>,
        frame: u16,
    ) -> usize {
        if let Some(index) = self
            .images
            .iter()
            .position(|(known, known_frame, _)| *known_frame == frame && Arc::ptr_eq(known, image))
        {
            return index;
        }
        let [_, _, width, height] = image.frame_bounds(frame).map(|v| v.max(1) as u32);
        // A mod's AlphaImage past the device's textures: the glow draws blank
        // (its texels are not written below) rather than failing validation.
        let limit = device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            log::warn!(
                "Glow AlphaImage of {width}x{height} px does not fit this GPU's {limit} px textures; it draws blank"
            );
        }
        let (width, height) = (width.min(limit), height.min(limit));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Glow AlphaImage frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        if image.pixels(frame).len() == (width * height) as usize {
            crate::render::atlas_growth::write_texels(
                queue,
                &texture,
                [0, 0],
                [width, height],
                1,
                image.pixels(frame),
            );
        }
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Glow AlphaImage frame"),
            layout: &self.image_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &texture.create_view(&Default::default()),
                ),
            }],
        });
        self.images.push((image.clone(), frame, binding));
        self.images.len() - 1
    }
}

/// The plane rectangle one glow rescales, `origin` in plane pixels. Nothing
/// is drawn unless the canvas meets the plane (`Rect_Intersect` at
/// `0x004213FA`, tested at `0x00421411..0x0042141E`). The frame (0, or the
/// one Ares' `0x0042146E` hook passes) then starts at its own offset: the
/// left and top edges clip to the canvas and plane, the right and bottom to
/// the plane alone (`0x00421480..0x004214F4`). Every frame byte, 0 included,
/// rescales the A beneath it.
fn glow_rect(
    image: &AlphaImage,
    frame: u16,
    [x, y]: [i32; 2],
    [plane_w, plane_h]: [i32; 2],
) -> Option<[i32; 4]> {
    let [canvas_w, canvas_h] = image.canvas();
    let (left, top) = (x.max(0), y.max(0));
    if (x + canvas_w).min(plane_w) <= left || (y + canvas_h).min(plane_h) <= top {
        return None;
    }
    let [frame_x, frame_y, frame_w, frame_h] = image.frame_bounds(frame);
    let left = left.max(x + frame_x);
    let top = top.max(y + frame_y);
    let right = (x + frame_x + frame_w).min(plane_w);
    let bottom = (y + frame_y + frame_h).min(plane_h);
    (right > left && bottom > top).then_some([left, top, right, bottom])
}

const PLANE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
// Smooth fog shares the original light byte with a second channel for
// explored fog. All other views keep the single-channel allocation.
const FOG_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg8Unorm;

fn create_plane_texture(
    device: &wgpu::Device,
    label: &'static str,
    [width, height]: [u32; 2],
    usage: wgpu::TextureUsages,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// The live plane: sampled by every A reader, composed in place, glows copied
/// back into it, and read back by diagnostics.
fn create_a_plane(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    create_plane_texture(
        device,
        "Shroud ABuffer Texture",
        size,
        wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        format,
    )
}

/// A texture can be sampled before the first draw using its new format
/// is submitted. Both layouts start at neutral light with no mist.
fn initialize_a_plane(queue: &wgpu::Queue, texture: &wgpu::Texture) {
    let size = [texture.width(), texture.height()];
    let count = size[0] as usize * size[1] as usize;
    let write = |stride, bytes: &[u8]| {
        crate::render::atlas_growth::write_texels(queue, texture, [0, 0], size, stride, bytes);
    };
    if texture.format() == FOG_FORMAT {
        write(2, bytemuck::cast_slice(&vec![[NEUTRAL, 0]; count]));
    } else {
        write(1, &vec![NEUTRAL; count]);
    }
}

/// The authoritative A plane on the GPU and its source origin. Derived
/// bindings cache the retained view identity; a resize replaces it and
/// invalidates them.
pub struct ShroudBuffer {
    /// GPU extent and texels per world pixel. Cell queries always use the
    /// entire visible world, even when the texture is screen-sized.
    layout: PlaneLayout,
    /// The red channel holds A. Native clear is 0x7F; stock unrevealed SHROUD stores
    /// 0x02. These are palette-row inputs.
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// The camera and mist occupy independent blocks in the same uniform.
    source_uniform: wgpu::Buffer,
    /// SHROUD.SHP bytes, recreated only with the source frame set.
    frames: FrameAtlas,
    /// FOG.SHP is a second source for the same A plane, not an RGB overlay.
    fog_frames: FrameAtlas,
    smooth: Option<smooth::SmoothFog>,
    presentation_ms: u64,
    mist_step: u64,
    compositor: Option<Compositor>,
    /// Region left visible by the opaque map border, in world pixels.
    world_clip: Option<[i32; 4]>,
    /// Cached camera X for change detection.
    last_cam_x: f32,
    /// Cached camera Y for change detection.
    last_cam_y: f32,
    /// Cached fog generation for change detection.
    last_fog_gen: u64,
    /// Advances when the plane or its shading changes.
    generation: u64,
    /// The same fog generation can be sampled for a different local viewer.
    last_owner: Option<InternedId>,
    last_fog_options: FogDrawOptions,
    /// Cached screen width for resize detection.
    last_screen_w: u32,
    /// Cached screen height for resize detection.
    last_screen_h: u32,
    /// Cached zoom level for change detection.
    last_zoom: f32,
    /// Map dimensions in cells.
    map_width: u16,
    map_height: u16,
    /// 256-byte LUT mapping neighbor bitmask to SHROUD.SHP frame index.
    lut: [u8; 256],
    /// Translucent-fog policy, expressed as the fraction of native A darkening
    /// that survives; this source's own value keeps native fixtures intact.
    fog_strength_milli: u32,
    /// What the plane holds: the blits of the last composition.
    drawn_blits: Vec<CellBlits>,
    /// The next rebuild's blits, allocated once.
    next_blits: Vec<CellBlits>,
    /// The glows every composition applies after the cells.
    alpha_shapes: Vec<AlphaShapeDraw>,
    /// The next frame's glows, allocated once.
    next_alpha_shapes: Vec<AlphaShapeDraw>,
    /// A resize, new frames or a load leaves the plane unproven by
    /// `drawn_blits`; the next rebuild redraws whatever it collects.
    redraw_required: bool,
    /// Counts changes to retained shading that `drawn_blits` alone cannot describe.
    epoch: u64,
}

/// Complete visible world extent, independent of the GPU storage size.
///
/// When zoomed in (`zoom > 1.0`), the world camera's rounded origin and integer
/// target-pixel `subpixel_offset` can expose one partial world pixel beyond
/// `ceil(screen / zoom)` relative to the floored A-plane origin, so reserve
/// one extra world pixel on each axis to keep right/bottom edge samples inside
/// the plane.
fn virtual_dimensions(screen: [u32; 2], zoom: f32) -> [u32; 2] {
    assert!(zoom.is_finite() && zoom > 0.0);
    let extra = u32::from(zoom > 1.0);
    screen.map(|value| ((value as f32 / zoom).ceil() as u32 + extra).max(1))
}

/// [`iso_to_screen`] at Z 0 for any cell, on the map or past its edge.
fn cell_screen_origin(rx: i32, ry: i32) -> (i32, i32) {
    use crate::map::terrain::{TILE_HEIGHT, TILE_WIDTH};
    const HALF_W: i64 = TILE_WIDTH as i64 / 2;
    const HALF_H: i64 = TILE_HEIGHT as i64 / 2;
    let sx = (i64::from(rx) - i64::from(ry)) * HALF_W - HALF_W;
    let sy = (i64::from(rx) + i64::from(ry)) * HALF_H + HALF_H;
    (sx as i32, sy as i32)
}

/// Largest cell coordinate magnitude accepted for shroud bounds so diagonal
/// sums and pixel offsets stay well inside `i32` without overflow.
const MAX_SHROUD_CELL_COORD: f32 = 1_000_000.0;

/// The cells `min_v..=max_v` may name, map or not: `None` for an empty range
/// or a map without cells.
fn cell_range(min_v: i32, max_v: i32, limit: u16) -> Option<(i32, i32)> {
    (limit != 0 && min_v <= max_v).then_some((min_v, max_v))
}

fn visible_cell_bounds_for(
    cam_x: f32,
    cam_y: f32,
    vp_w: i32,
    vp_h: i32,
    pad: [u32; 2],
    map_size: [u16; 2],
) -> Option<((i32, i32), (i32, i32))> {
    if !cam_x.is_finite() || !cam_y.is_finite() {
        return None;
    }
    let pad_x = pad[0] as f32;
    let pad_y = pad[1] as f32;
    let left = cam_x - pad_x;
    let right = cam_x + vp_w as f32 + pad_x;
    let top = cam_y - pad_y;
    let bottom = cam_y + vp_h as f32 + pad_y;
    let corners = [
        screen_to_iso(left, top),
        screen_to_iso(right, top),
        screen_to_iso(left, bottom),
        screen_to_iso(right, bottom),
    ];

    let mut min_rx = f32::INFINITY;
    let mut max_rx = f32::NEG_INFINITY;
    let mut min_ry = f32::INFINITY;
    let mut max_ry = f32::NEG_INFINITY;
    for (rx, ry) in corners {
        if !rx.is_finite()
            || !ry.is_finite()
            || rx.abs() > MAX_SHROUD_CELL_COORD
            || ry.abs() > MAX_SHROUD_CELL_COORD
        {
            return None;
        }
        min_rx = min_rx.min(rx);
        max_rx = max_rx.max(rx);
        min_ry = min_ry.min(ry);
        max_ry = max_ry.max(ry);
    }

    let rx_range = cell_range(
        min_rx.floor() as i32 - SHROUD_CELL_PAD,
        max_rx.ceil() as i32 + SHROUD_CELL_PAD,
        map_size[0],
    )?;
    let ry_range = cell_range(
        min_ry.floor() as i32 - SHROUD_CELL_PAD,
        max_ry.ceil() as i32 + SHROUD_CELL_PAD,
        map_size[1],
    )?;
    Some((rx_range, ry_range))
}

impl ShroudBuffer {
    fn visible_cell_bounds(
        &self,
        cam_x: f32,
        cam_y: f32,
        vp_w: i32,
        vp_h: i32,
    ) -> Option<((i32, i32), (i32, i32))> {
        let pad = [
            self.frames.canvas[0].max(self.fog_frames.canvas[0]),
            self.frames.canvas[1].max(self.fog_frames.canvas[1]),
        ];
        visible_cell_bounds_for(
            cam_x,
            cam_y,
            vp_w,
            vp_h,
            pad,
            [self.map_width, self.map_height],
        )
    }

    /// Create a new shroud buffer for the given screen and map dimensions.
    ///
    /// `frame_pixels` is the raw SHROUD.SHP brightness data per frame,
    /// extracted by the caller from the SHP file.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen_size: [u32; 2],
        map_size: [u16; 2],
        frame_pixels: Vec<Vec<u8>>,
        canvas_size: [u32; 2],
        lut: [u8; 256],
    ) -> Self {
        let [screen_w, screen_h] = screen_size;
        let [map_width, map_height] = map_size;
        let size = screen_size.map(|v| v.max(1));
        let texture = create_a_plane(device, size, PLANE_FORMAT);
        initialize_a_plane(queue, &texture);
        let view = texture.create_view(&Default::default());
        let source_uniform = source_uniform(device, [0.0; 2], 1.0, FOG_STRENGTH_MILLI);
        Self {
            layout: PlaneLayout { size, scale: 1.0 },
            texture,
            view,
            source_uniform,
            frames: FrameAtlas::new(device, queue, frame_pixels, canvas_size),
            fog_frames: FrameAtlas::new(device, queue, Vec::new(), [0, 0]),
            smooth: None,
            presentation_ms: 0,
            mist_step: 0,
            compositor: None,
            world_clip: None,
            last_cam_x: f32::NAN,
            last_cam_y: f32::NAN,
            last_fog_gen: u64::MAX,
            generation: 0,
            last_owner: None,
            last_fog_options: FogDrawOptions::default(),
            last_screen_w: screen_w,
            last_screen_h: screen_h,
            last_zoom: 1.0,
            map_width,
            map_height,
            lut,
            fog_strength_milli: FOG_STRENGTH_MILLI,
            drawn_blits: Vec::new(),
            next_blits: Vec::new(),
            alpha_shapes: Vec::new(),
            next_alpha_shapes: Vec::new(),
            epoch: 0,
            redraw_required: true,
        }
    }

    /// Every reader lifts the stored bytes with the same strength. The
    /// translucent style also enables smooth discovery under FogOfWar.
    pub fn set_translucent_fog(&mut self, queue: &wgpu::Queue, enabled: bool) {
        let strength = if enabled { 500 } else { FOG_STRENGTH_MILLI };
        if self.fog_strength_milli != strength {
            self.fog_strength_milli = strength;
            self.mark_stale();
            self.generation += 1;
            self.write_source_uniform(queue);
        }
    }

    /// Cell47EFE0/47F250 load the literal FOG.SHP at81CE10. Keep its raw
    /// brightness bytes with the existing A-buffer source owner.
    pub fn install_fog_frames(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pixels: Vec<Vec<u8>>,
        canvas: [u32; 2],
    ) {
        self.smooth = smooth::SmoothFog::new(&pixels, canvas);
        self.fog_frames = FrameAtlas::new(device, queue, pixels, canvas);
        if !self.fog_frames.cells_disjoint || self.fog_frames.count < 16 {
            self.smooth = None;
        }
        self.mark_stale();
    }

    fn smooth_enabled(&self, options: FogDrawOptions) -> bool {
        options.fog_of_war && self.fog_strength_milli != FOG_STRENGTH_MILLI && self.smooth.is_some()
    }

    pub fn is_fading(&self) -> bool {
        self.smooth.as_ref().is_some_and(|fog| fog.moving)
    }

    /// The map can expand or contract even while the camera stands still.
    /// A frame without an opaque border must keep its full shroud.
    pub fn set_world_clip(&mut self, area: Option<[i32; 4]>) {
        if self.world_clip != area {
            self.world_clip = area;
            self.invalidate_plane();
        }
    }

    /// Take this frame's AlphaShapeClass glows, in vector order. A list that
    /// differs from the drawn one makes the next rebuild redraw the plane.
    pub fn set_alpha_shapes(&mut self, shapes: impl IntoIterator<Item = AlphaShapeDraw>) {
        self.next_alpha_shapes.clear();
        self.next_alpha_shapes.extend(shapes);
        if self.next_alpha_shapes != self.alpha_shapes {
            std::mem::swap(&mut self.next_alpha_shapes, &mut self.alpha_shapes);
            self.invalidate_plane();
        }
    }

    /// Invalidate the fog dirty-gate so the next frame rebuilds regardless of
    /// generation (F10): the view-cache generation restarts from zero after a
    /// load, so an equal counter value no longer proves an unchanged view.
    pub fn mark_stale(&mut self) {
        if let Some(fog) = &mut self.smooth {
            fog.reset();
        }
        self.invalidate_plane();
    }

    fn invalidate_plane(&mut self) {
        self.last_fog_gen = u64::MAX;
        self.redraw_required = true;
    }

    /// Recompose the plane if the camera moved, fog changed, or the screen
    /// resized, recording the GPU work into `encoder` ahead of its readers.
    ///
    /// Native per-cell ordering is retained. A new fog generation that
    /// selects the same frames for every cell in view keeps the plane as
    /// drawn. Returns whether the plane was recomposed.
    pub fn rebuild_if_needed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        fog: &FogState,
        owner: crate::sim::intern::InternedId,
        cam_x: f32,
        cam_y: f32,
        screen_w: u32,
        screen_h: u32,
        zoom: f32,
        native_cells: Option<&NativeCellQuery<'_>>,
        fog_options: FogDrawOptions,
        presentation_ms: u64,
    ) -> bool {
        // Keep native samples at ordinary distances. At overview distances
        // draw the same cell list directly onto the camera's pixel grid.
        // Clipping the world to the texture limit would reveal its far edge.
        let screen = [screen_w, screen_h];
        let layout = PlaneLayout::for_view(screen, zoom, device.limits().max_texture_dimension_2d);
        let format = if self.smooth_enabled(fog_options) {
            FOG_FORMAT
        } else {
            PLANE_FORMAT
        };
        let format_changed = self.texture.format() != format;
        if format_changed {
            self.compositor = None;
            self.frames.binding = None;
            self.fog_frames.binding = None;
            self.invalidate_plane();
        }
        if layout.size != self.layout.size || format_changed {
            self.texture = create_a_plane(device, layout.size, format);
            if format_changed {
                initialize_a_plane(queue, &self.texture);
            }
            self.view = self.texture.create_view(&Default::default());
        }
        if layout != self.layout || screen != [self.last_screen_w, self.last_screen_h] {
            self.layout = layout;
            self.last_screen_w = screen_w;
            self.last_screen_h = screen_h;
            self.invalidate_plane();
        }

        // At screen resolution use the rounded camera uploaded to world
        // blitters. A full-size plane retains its original floored origin.
        let [cam_x_r, cam_y_r] = [cam_x, cam_y].map(|v| {
            if layout.scale == 1.0 {
                v.floor()
            } else {
                v.round()
            }
        });
        if self.last_owner != Some(owner)
            || self.last_fog_options != fog_options
            || presentation_ms < self.presentation_ms
        {
            self.mark_stale();
        }
        // Count time since the last draw, including draws that reused a
        // settled plane. Idle time must not consume the next transition.
        let elapsed = presentation_ms.saturating_sub(self.presentation_ms);
        self.presentation_ms = presentation_ms;
        let advancing = self.is_fading() && elapsed != 0;
        let same_view = !self.redraw_required
            && cam_x_r == self.last_cam_x
            && cam_y_r == self.last_cam_y
            && (zoom - self.last_zoom).abs() < 1e-6;
        let reuse_blits = same_view && fog.view_generation() == self.last_fog_gen;
        if reuse_blits && !advancing {
            return false;
        }
        self.last_fog_gen = fog.view_generation();
        self.last_owner = Some(owner);
        self.last_fog_options = fog_options;
        self.last_cam_x = cam_x_r;
        self.last_cam_y = cam_y_r;
        self.last_zoom = zoom;

        if !reuse_blits {
            let mut blits = std::mem::take(&mut self.next_blits);
            self.collect_blits(fog, owner, native_cells, fog_options, &mut blits);
            if same_view && !advancing && blits == self.drawn_blits {
                self.next_blits = blits;
                return false;
            }
            self.next_blits = std::mem::replace(&mut self.drawn_blits, blits);
        }
        let camera = self.world_origin();
        let mut changed = self.redraw_required;
        if self.smooth_enabled(fog_options)
            && let Some(smooth) = self.smooth.as_mut()
        {
            // Invalidate retained terrain through the final moving frame.
            changed |= smooth.moving;
            smooth.update(&self.drawn_blits, camera, elapsed);
            changed |= smooth.moving;
        }
        self.epoch += u64::from(changed);
        self.redraw_required = false;

        // Debug: compose on an own submission and save the plane as a
        // grayscale PNG when RA2_DUMP_SHROUD names a path. Diagnostic only —
        // no gamemd counterpart.
        if let Some(path) = std::env::var_os("RA2_DUMP_SHROUD") {
            let mut own = device.create_command_encoder(&Default::default());
            self.compose(device, queue, &mut own, fog_options);
            let _ = queue.submit([own.finish()]);
            match self.read_plane(device, queue, [0, 0], self.layout.size) {
                Ok(plane) => {
                    if let Err(e) = image::save_buffer(
                        &path,
                        &plane,
                        self.layout.size[0],
                        self.layout.size[1],
                        image::ColorType::L8,
                    ) {
                        log::warn!("shroud dump failed: {e}");
                    }
                }
                Err(e) => log::warn!("shroud dump readback failed: {e}"),
            }
        } else {
            self.compose(device, queue, encoder, fog_options);
        }
        self.write_source_uniform(queue);
        true
    }

    /// Call after composing the current view. Only the fine folds drift.
    /// Refresh retained terrain without rebuilding sight or restarting a fade.
    pub fn animate_mist(&mut self, queue: &wgpu::Queue, enabled: bool) {
        let step = if enabled
            && self.smooth_enabled(self.last_fog_options)
            && self.smooth.as_ref().is_some_and(|fog| fog.has_dense_mist)
        {
            self.presentation_ms / MIST_STEP_MS
        } else {
            0
        };
        if step != self.mist_step {
            self.mist_step = step;
            self.generation += 1;
            self.epoch += 1;
            queue.write_buffer(
                &self.source_uniform,
                std::mem::offset_of!(SourceUniform, mist_drift) as u64,
                bytemuck::bytes_of(&mist_drift(step)),
            );
        }
    }

    fn write_source_uniform(&self, queue: &wgpu::Queue) {
        let origin =
            [self.last_cam_x, self.last_cam_y].map(|v| if v.is_finite() { v } else { 0.0 });
        queue.write_buffer(
            &self.source_uniform,
            0,
            bytemuck::bytes_of(&PlaneUniform {
                origin,
                scale: self.layout.scale,
                fog_strength_milli: self.fog_strength_milli,
            }),
        );
    }

    /// The cells a rebuild blits, in native order, with the frames each
    /// selects at the current camera. Reads the fog state only;
    /// [`Self::compose`] draws the plane from them. Cells that select no
    /// frame leave the neutral fill and are left out.
    fn collect_blits(
        &self,
        fog: &FogState,
        owner: InternedId,
        native_cells: Option<&NativeCellQuery<'_>>,
        fog_options: FogDrawOptions,
        blits: &mut Vec<CellBlits>,
    ) {
        blits.clear();
        if !self.last_cam_x.is_finite() || !self.last_cam_y.is_finite() {
            return;
        }
        let [vp_w, vp_h] =
            virtual_dimensions([self.last_screen_w, self.last_screen_h], self.last_zoom)
                .map(|v| v as i32);
        let [cam_xi, cam_yi] = self.world_origin();
        let view = [cam_xi, cam_yi, vp_w, vp_h];
        // Tall overviews can contain millions of off-map cells behind the
        // border. Query only the visible rectangle, still including every
        // frame that overlaps its edges. Origins stay relative to the camera.
        let [left, top, width, height] = match self.world_clip {
            Some(clip) if self.layout.scale < 1.0 => crate::util::rect::clip_rect(view, clip),
            _ => view,
        };
        if width <= 0 || height <= 0 {
            return;
        }
        let Some(((rx_start, rx_end), (ry_start, ry_end))) =
            self.visible_cell_bounds(left as f32, top as f32, width, height)
        else {
            return;
        };
        let smooth = self.smooth_enabled(fog_options);
        let [mx, my] = if smooth { smooth::MARGIN } else { [0, 0] };
        let right = left.saturating_add(width).saturating_add(mx);
        let bottom = top.saturating_add(height).saturating_add(my);
        let left = left.saturating_sub(mx);
        let top = top.saturating_sub(my);
        // A frame index past the set selects nothing, as a missing frame does.
        let frame = |index: usize| u16::try_from(index).unwrap_or(NO_FRAME);
        let canvas = [
            self.frames.canvas[0].max(self.fog_frames.canvas[0]) as i32,
            self.frames.canvas[1].max(self.fog_frames.canvas[1]) as i32,
        ];

        // Native6D7312..6D7532 visits increasing screen diagonals, then
        // increasing X/decreasing Y within each diagonal. Each cell copies
        // its ground source before blending fog (4801F0); preserve that order.
        //
        // VERA: the view can reach past the map's cells (for example a small map
        // zoomed out or a touch inset). Those cells take the full shroud frame
        // like gamemd's Dummy cell: left out, they would keep the neutral A, and
        // smoke drifting there would draw fully lit.
        let in_map = |rx: i32, ry: i32| {
            (0..i32::from(self.map_width)).contains(&rx)
                && (0..i32::from(self.map_height)).contains(&ry)
        };
        for diagonal in rx_start + ry_start..=rx_end + ry_end {
            let start = rx_start.max(diagonal - ry_end);
            let end = rx_end.min(diagonal - ry_start);
            for x in start..=end {
                let y = diagonal - x;
                // The shroud lattice is FLAT: gamemd's per-cell edge blit
                // (`Tactical_layer_shroud_edges @ 0x006D3660`) takes
                // `CellClass::Get_Center_Coords`, forces the coord's Z to 0,
                // projects, then centers the 60x30 frame there. Terrain height
                // never shifts a shroud blit, so the diamonds tile the screen
                // with no gaps at cliffs, ramps, or bridge ends. Blitting at
                // cell height instead left an undarkened tear at every height
                // discontinuity.
                let (sx, sy) = cell_screen_origin(x, y);
                if sx + canvas[0] <= left || sx >= right || sy + canvas[1] <= top || sy >= bottom {
                    continue;
                }
                let vx = sx - cam_xi;
                let vy = sy - cam_yi;
                if !in_map(x, y) {
                    // As an unseen cell's: -2 on both channels under fog.
                    let fog_edge = fog_options.fog_of_war && !fog_options.current_house_defeated;
                    let edge = if fog_edge {
                        FULL_SHROUD_FRAME
                    } else {
                        NO_FRAME
                    };
                    blits.push(CellBlits {
                        origin: [vx, vy],
                        frames: [FULL_SHROUD_FRAME, edge],
                        unit_light: 0,
                    });
                    continue;
                }
                let (rx, ry) = (x as u16, y as u16);

                let frames = if fog_options.fog_of_war {
                    //47F018..47F038 selects FOG.SHP for the ground copy too.
                    //480210/480266 map -2 to15 and -1 to0 for both channels.
                    let ground = fog.map_cell_edge_frame(owner, (rx, ry), false, native_cells);
                    //480249..480290 skips only this blend for a defeated
                    //current House (+1F5); the ground copy still used FOG.
                    let edge = if fog_options.current_house_defeated {
                        NO_FRAME
                    } else {
                        let edge = fog.map_cell_edge_frame(owner, (rx, ry), true, native_cells);
                        frame(native_frame_index(edge))
                    };
                    [frame(native_frame_index(ground)), edge]
                } else {
                    match cell_fill(fog, owner, rx, ry, &self.lut) {
                        CellFill::Frame(idx) => [frame(idx), NO_FRAME],
                        CellFill::None => [NO_FRAME; 2],
                    }
                };
                if frames != [NO_FRAME; 2] {
                    blits.push(CellBlits {
                        origin: [vx, vy],
                        frames,
                        // No lift on an edge of unexplored ground or a gap.
                        unit_light: if smooth
                            && frames[0] == 0
                            && !fog_options.current_house_defeated
                        {
                            fog.unit_fog_light(owner, rx, ry)
                        } else {
                            0
                        },
                    });
                }
            }
        }
    }

    /// Recompose the plane from `drawn_blits`: fill neutral, copy each cell's
    /// first frame and blend its second in collection order, then apply the
    /// glows. The cell and glow passes sample the same world pixels.
    fn compose(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        fog_options: FogDrawOptions,
    ) {
        self.generation += 1;
        let fog = self
            .smooth
            .as_ref()
            .filter(|_| self.smooth_enabled(fog_options));
        let frames = if fog_options.fog_of_war {
            &mut self.fog_frames
        } else {
            &mut self.frames
        };
        let compositor = self
            .compositor
            .get_or_insert_with(|| Compositor::new(device, self.texture.format()));
        compositor.encode_cells(
            device,
            queue,
            encoder,
            &self.view,
            self.layout,
            frames,
            &self.drawn_blits,
            true,
            fog,
        );
        // `AlphaShapeClass::DrawAll_NoMask @ 0x00421350` follows the cell
        // loop (`0x006D754C`), over the same pass rectangle.
        let camera = [self.last_cam_x as i32, self.last_cam_y as i32];
        compositor.encode_glows(
            device,
            queue,
            encoder,
            &self.texture,
            &self.view,
            &self.alpha_shapes,
            camera,
            self.layout,
        );
    }

    /// Key for the terrain cache, including the current mist shading.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The light and mist mask plus the current projection and drift.
    pub fn gpu_source(&self) -> (&wgpu::TextureView, &wgpu::Buffer) {
        (&self.view, &self.source_uniform)
    }

    /// The plane's world origin at the last rebuild.
    pub fn world_origin(&self) -> [i32; 2] {
        [self.last_cam_x as i32, self.last_cam_y as i32]
    }

    /// Record what the plane shows, for [`Self::shows_kept`].
    pub fn keep(&self, kept: &mut KeptPlane) {
        kept.origin = self.world_origin();
        kept.blits.clone_from(&self.drawn_blits);
        kept.options = self.last_fog_options;
        kept.fog_strength_milli = self.fog_strength_milli;
        kept.epoch = self.epoch;
    }

    /// Whether every pixel in the world rect `area` (left, top, right,
    /// bottom) still has the light and mist it had when `kept` was recorded.
    pub fn shows_kept(&self, kept: &KeptPlane, area: [i32; 4]) -> bool {
        let frames = if self.last_fog_options.fog_of_war {
            &self.fog_frames
        } else {
            &self.frames
        };
        let canvas = frames.canvas.map(|side| side as i32);
        let area = if self.smooth_enabled(self.last_fog_options) {
            let [mx, my] = smooth::MARGIN;
            [
                area[0].saturating_sub(mx),
                area[1].saturating_sub(my),
                area[2].saturating_add(mx),
                area[3].saturating_add(my),
            ]
        } else {
            area
        };
        // A change of camera can move the sampling grid within a cell.
        self.layout.scale == 1.0
            && !self.redraw_required
            && kept.epoch == self.epoch
            && kept.options == self.last_fog_options
            && kept.fog_strength_milli == self.fog_strength_milli
            && blits_over(area, canvas, &kept.blits, kept.origin).eq(blits_over(
                area,
                canvas,
                &self.drawn_blits,
                self.world_origin(),
            ))
    }

    /// Synthetic native A input for GPU leaf tests, through the production
    /// source allocation and uniform owner. Pixels are row-major, without padding.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        origin: [f32; 2],
        pixels: &[u8],
    ) -> Self {
        let mut result = Self::new(
            device,
            queue,
            size,
            [0, 0],
            Vec::new(),
            [60, 30],
            SHROUD_EDGE_LUT,
        );
        result.last_cam_x = origin[0].floor();
        result.last_cam_y = origin[1].floor();
        result.write_plane(queue, pixels);
        result.write_source_uniform(queue);
        result
    }

    /// Replace the plane's bytes (row-major, unpadded) ahead of later work.
    #[cfg(any(test, feature = "test-support"))]
    fn write_plane(&self, queue: &wgpu::Queue, pixels: &[u8]) {
        assert_eq!(
            pixels.len(),
            self.layout.size[0] as usize * self.layout.size[1] as usize
        );
        crate::render::atlas_growth::write_texels(
            queue,
            &self.texture,
            [0, 0],
            self.layout.size,
            1,
            pixels,
        );
    }

    /// Rebuild through a submission of its own, as a frame would.
    #[cfg(any(test, feature = "test-support"))]
    pub fn rebuild_submitted(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        fog: &FogState,
        owner: InternedId,
        cam_x: f32,
        cam_y: f32,
        screen_w: u32,
        screen_h: u32,
        zoom: f32,
        native_cells: Option<&NativeCellQuery<'_>>,
        fog_options: FogDrawOptions,
    ) -> bool {
        let mut encoder = device.create_command_encoder(&Default::default());
        let rebuilt = self.rebuild_if_needed(
            device,
            queue,
            &mut encoder,
            fog,
            owner,
            cam_x,
            cam_y,
            screen_w,
            screen_h,
            zoom,
            native_cells,
            fog_options,
            0,
        );
        let _ = queue.submit([encoder.finish()]);
        rebuilt
    }

    /// Read only the raw light bytes, including when the GPU also stores
    /// a mist mask. Synchronous, for diagnostics and tests.
    pub fn read_plane(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        origin: [u32; 2],
        size: [u32; 2],
    ) -> Result<Vec<u8>, crate::render::frame_readback::FrameReadbackError> {
        use crate::render::frame_readback::PendingTextureReadback;
        let mut encoder = device.create_command_encoder(&Default::default());
        let interleaved = self.texture.format() == FOG_FORMAT;
        let encode = if interleaved {
            PendingTextureReadback::encode_rg8
        } else {
            PendingTextureReadback::encode_r8
        };
        let pending = encode(device, &mut encoder, &self.texture, origin, size)?;
        let submission = queue.submit([encoder.finish()]);
        let mut bytes = pending.finish(device, submission, std::time::Duration::from_secs(30))?;
        if interleaved {
            for i in 0..bytes.len() / 2 {
                bytes[i] = bytes[2 * i];
            }
            bytes.truncate(bytes.len() / 2);
        }
        Ok(bytes)
    }

    /// The A a world pixel holds as the world blitters read it, after every
    /// submitted composition; `None` outside the plane. A synchronous
    /// readback for diagnostics and tests.
    pub fn read_world(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world_x: f32,
        world_y: f32,
        cam_x: f32,
        cam_y: f32,
    ) -> Option<u8> {
        let pixel = |world: f32, cam: f32| {
            if self.layout.scale == 1.0 {
                (world - cam.floor()).floor() as i32
            } else {
                ((world - cam.round()) * self.layout.scale).floor() as i32
            }
        };
        let (vx, vy) = (pixel(world_x, cam_x), pixel(world_y, cam_y));
        if vx < 0 || vy < 0 || vx >= self.layout.size[0] as i32 || vy >= self.layout.size[1] as i32
        {
            return None;
        }
        match self.read_plane(device, queue, [vx as u32, vy as u32], [1, 1]) {
            Ok(bytes) => Some(fog_lifted_a(bytes[0], self.fog_strength_milli)),
            Err(error) => {
                log::warn!("tactical A readback failed: {error}");
                None
            }
        }
    }
}

///480210/480266 normalize the signed selector before the native blitters.
fn native_frame_index(frame: i8) -> usize {
    match frame {
        -2 => 15,
        -1 => 0,
        value => value as usize,
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::sim::intern;
    use crate::sim::vision::{GapGeneratorSource, publish_gap_generator_event};

    #[test]
    fn mist_drift_is_continuous_across_both_periods_and_long_sessions() {
        let cycle = 76 * 49 * 1000 / MIST_STEP_MS;
        assert_eq!(mist_drift(0), [0.0; 4]);
        assert_eq!(mist_drift(cycle), mist_drift(0));
        assert_eq!(mist_drift(u64::MAX), mist_drift(u64::MAX % cycle));
        let mut previous = mist_drift(0);
        for step in 1..=cycle {
            let next = mist_drift(step);
            for (a, b) in previous.into_iter().zip(next) {
                assert!((b - a).abs() < 0.004, "jump at step {step}");
            }
            previous = next;
        }
    }

    #[test]
    fn tactical_source_has_independently_writable_plane_and_mist_blocks() {
        let module =
            naga::front::wgsl::parse_str(crate::render::tactical_shader::A_SOURCE).unwrap();
        let (_, source) = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some("TacticalASource"))
            .unwrap();
        let naga::TypeInner::Struct { members, span } = &source.inner else {
            panic!("expected a uniform struct");
        };
        assert_eq!(*span as usize, std::mem::size_of::<SourceUniform>());
        assert_eq!(span % 16, 0);
        let offset = std::mem::offset_of!(SourceUniform, mist_drift);
        assert_eq!(members[3].offset as usize, offset);
        assert_eq!(std::mem::size_of::<PlaneUniform>(), offset);
    }

    #[test]
    fn shroud_composition_uniform_matches_rust_and_webgl() {
        let module = naga::front::wgsl::parse_str(compose_shader_source()).expect("shroud shader");
        let (_, params) = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some("ComposeParams"))
            .expect("composition uniform");
        let naga::TypeInner::Struct { members, span } = &params.inner else {
            panic!("expected a uniform struct");
        };
        assert_eq!(*span as usize, std::mem::size_of::<ComposeParams>());
        assert_eq!(span % 16, 0, "WebGL2 requires whole 16-byte blocks");
        assert_eq!(
            members[2].offset as usize,
            std::mem::offset_of!(ComposeParams, scale)
        );
        assert_eq!(
            members[3].offset as usize,
            std::mem::offset_of!(ComposeParams, dim_range)
        );
    }

    /// Frames stack in columns of as many as the limit holds; a canvas or a
    /// column count past the limit is refused rather than asserted.
    #[test]
    fn a_frame_atlas_past_the_device_limit_is_refused_not_asserted() {
        assert_eq!(frame_atlas_size(10, [64, 64], 256), Some(([192, 256], 4)));
        assert_eq!(frame_atlas_size(0, [64, 64], 256), Some(([1, 1], 4)));
        assert_eq!(frame_atlas_size(1, [9000, 1], 8192), None);
        assert_eq!(frame_atlas_size(200, [64, 64], 256), None);
    }

    /// A scrolled plane holds the same cells at other lattice origins, and
    /// only the cells over the compared world pixels matter.
    #[test]
    fn blits_compare_in_world_pixels_over_the_area_alone() {
        let blit = |x, y, frame| CellBlits {
            origin: [x, y],
            frames: [frame, NO_FRAME],
            unit_light: 0,
        };
        // Cells 60x30; the area ends at world (130, 110).
        let area = [0, 0, 130, 110];
        let canvas = [60, 30];
        let same = |kept: &[CellBlits], now: &[CellBlits]| {
            blits_over(area, canvas, kept, [100, 50]).eq(blits_over(area, canvas, now, [90, 40]))
        };
        // World (110, 60) in both, plus a cell only one list has beyond the area.
        assert!(same(
            &[blit(10, 10, 1), blit(30, 10, 9)],
            &[blit(20, 20, 1), blit(40, 80, 2)],
        ));
        assert!(!same(&[blit(10, 10, 1)], &[blit(20, 20, 2)]));
        assert!(!same(&[blit(10, 10, 1)], &[blit(21, 20, 1)]));
        // A cell whose last pixel column is the area's first one counts; one
        // that stops just short of it does not.
        assert!(!same(&[blit(-159, 0, 1)], &[]));
        assert!(same(&[blit(-160, 0, 1)], &[]));
    }

    #[test]
    fn virtual_source_covers_the_supported_zoomed_out_view() {
        let native = PlaneLayout::for_view([3840, 2160], 0.5, 8192);
        assert_eq!(native.size, [7680, 4320]);
        assert_eq!(native.scale, 1.0);
        for (size, zoom, limit) in [
            ([3840, 2160], 0.5, 4096),
            ([1920, 1080], 0.05, 8192),
            ([100, 100], 0.49995, 8192),
        ] {
            let frame = PlaneLayout::for_view(size, zoom, limit);
            assert_eq!(frame.size, size);
            assert_eq!(frame.scale, zoom);
            let [w, h] = virtual_dimensions(size, zoom).map(|v| v as i32);
            assert_eq!(
                frame.project_rect([0, 0, w, h]),
                [0, 0, size[0] as i32, size[1] as i32]
            );
        }
        assert_eq!(virtual_dimensions([1280, 720], 0.5), [2560, 1440]);
        assert_eq!(virtual_dimensions([3840, 2160], 0.5), [7680, 4320]);
        assert_eq!(virtual_dimensions([1920, 1080], 0.840_896_4), [2284, 1285]);
        assert_eq!(virtual_dimensions([19, 11], 0.75), [26, 15]);

        // Zoomed-in views reserve one extra world pixel so `tactical_a_at`
        // (`floor(block_world(p + 0.5) + cam_round - cam_floor)`) stays strictly
        // inside the A plane across every fractional camera position and edge pixel.
        const ZOOM_BLOCK_SHIFT: f32 = 1.0 / 64.0;
        let screen = [800, 600];
        for zoom in [1.03_f32, 1.25, 1.5, 2.0, 2.37, 3.0, 4.0] {
            let dims = virtual_dimensions(screen, zoom);
            for step in 0..=100 {
                let cam = 300.0 + step as f32 * 0.01;
                let cam_floor = cam.floor();
                let cam_round = cam.round() + 0.0;
                let [sub, _] =
                    crate::render::batch::camera_subpixel_offset([cam, 0.0], [cam_round, 0.0], zoom);
                for axis in 0..2 {
                    for p in [0, screen[axis] - 1] {
                        let world_rel = (p as f32 + 0.5 - sub - ZOOM_BLOCK_SHIFT) / zoom;
                        let texel = (world_rel + cam_round - cam_floor).floor() as i32;
                        assert!(
                            texel >= 0 && texel < dims[axis] as i32,
                            "zoom={zoom} cam={cam} axis={axis} p={p}: texel={texel} outside 0..{}",
                            dims[axis]
                        );
                    }
                }
            }
        }
        // A render target at the GPU's exact texture limit slightly above zoom
        // 1.0 stays on the 1:1 world plane instead of switching to scale > 1.0.
        let at_limit = PlaneLayout::for_view([2048, 1080], 1.0001, 2048);
        assert_eq!(at_limit.scale, 1.0);
        assert_eq!(at_limit.size, [2048, 1081]);
    }

    /// Translucent fog only lifts the A selector; the same integer expression
    /// runs in `tactical_a.wgsl`, and 1000 keeps native A exactly.
    #[test]
    fn translucent_fog_lifts_a_toward_the_neutral_selector() {
        assert_eq!(fog_lifted_a(127, 1000), 127);
        assert_eq!(fog_lifted_a(0, 1000), 0);
        assert_eq!(fog_lifted_a(255, 1000), 255);
        assert_eq!(fog_lifted_a(2, 0), 127);
        assert_eq!(fog_lifted_a(127, 0), 127);
        assert_eq!(fog_lifted_a(2, 500), 65);
        assert_eq!(fog_lifted_a(200, 500), 163);
        assert_eq!(fog_lifted_a(255, 500), 191);
    }

    #[test]
    fn gap_operational_native_order_reaches_shroud_fill_after_restore() {
        for (fog, viewer, shrouded) in
            crate::sim_runtime::world::gap_generator_tests::gap_operational_power_loss_views()
        {
            assert_eq!(
                matches!(
                    cell_fill(&fog, viewer, 12, 12, &SHROUD_EDGE_LUT),
                    CellFill::Frame(15)
                ),
                shrouded,
                "native gap/source update order must reach the visible shroud consumer"
            );
        }
    }

    /// A 5x5 explored block so the centre cell has all eight neighbours
    /// explored and therefore needs no edge frame of its own.
    fn explored_block(fog: &mut FogState, owner: InternedId) {
        for ry in 4..=8u16 {
            for rx in 4..=8u16 {
                fog.mark_visible_for_owner(owner, rx, ry);
            }
        }
    }

    fn fog_16() -> FogState {
        FogState::new(16, 16)
    }

    /// Past mapping without a sustained sight contribution is concealed.
    #[test]
    fn a_hostile_gap_generator_still_blacks_the_cell_out() {
        let victim = intern::test_intern("Soviet");
        let gapper = intern::test_intern("Americans");
        let interner = intern::test_interner();
        let mut fog = fog_16();
        explored_block(&mut fog, victim);
        publish_gap_generator_event(
            &mut fog,
            &Default::default(),
            victim,
            GapGeneratorSource {
                stable_id: 0,
                owner: gapper,
                rx: 6,
                ry: 6,
                radius: 2,
            },
            true,
            false,
            &interner,
            &Default::default(),
        );

        assert_eq!(
            cell_fill(&fog, victim, 6, 6, &SHROUD_EDGE_LUT),
            CellFill::Frame(15)
        );
    }

    /// RevealEntireMap (a local defeat or Shroud=no) lifts the full shroud from
    /// unseen ground for the current house alone.
    #[test]
    fn a_whole_map_reveal_lifts_the_full_shroud_for_the_current_house() {
        let mut sim = crate::sim_runtime::world::Simulation::with_seed(0x577F30);
        sim.fog_mut_for_test().set_width_for_test(8);
        sim.fog_mut_for_test().set_height_for_test(6);
        let local = sim.intern("Player");
        let other = sim.intern("Computer");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        assert_eq!(
            cell_fill(sim.fog(), local, 3, 2, &SHROUD_EDGE_LUT),
            CellFill::Frame(15)
        );

        sim.reveal_entire_map(
            Some(local),
            crate::sim_runtime::world::UninitContext::new(
                crate::rules::ruleset::RuleSet::empty_for_test(),
            ),
        );

        assert_eq!(
            cell_fill(sim.fog(), local, 3, 2, &SHROUD_EDGE_LUT),
            CellFill::None
        );
        assert_eq!(
            cell_fill(sim.fog(), other, 3, 2, &SHROUD_EDGE_LUT),
            CellFill::Frame(15)
        );
    }

    #[test]
    fn unexplored_ground_is_dark_and_a_shroud_boundary_picks_a_frame() {
        let owner = intern::test_intern("Americans");
        let mut fog = fog_16();
        explored_block(&mut fog, owner);

        assert_eq!(
            cell_fill(&fog, owner, 12, 12, &SHROUD_EDGE_LUT),
            CellFill::Frame(15),
            "never-explored ground is fully shrouded"
        );
        // A corner of the explored block borders shroud on five sides, so it
        // takes an edge frame rather than the full diamond.
        match cell_fill(&fog, owner, 4, 4, &SHROUD_EDGE_LUT) {
            CellFill::Frame(idx) => assert!(idx < 48, "frame {idx} is outside SHROUD.SHP"),
            other => panic!("a shroud boundary cell must take a frame, got {other:?}"),
        }
    }
}

/// Extract raw brightness pixel data from a loaded SHROUD.SHP file.
///
/// Returns `(frame_pixels, canvas_w, canvas_h)` where each entry in
/// `frame_pixels` is a `canvas_w × canvas_h` buffer of raw SHP pixel values.
pub fn extract_shp_brightness(shp: &crate::assets::shp_file::ShpFile) -> (Vec<Vec<u8>>, u32, u32) {
    let canvas_w = shp.width as u32;
    let canvas_h = shp.height as u32;
    let canvas_size = (canvas_w * canvas_h) as usize;
    let mut all_frames: Vec<Vec<u8>> = Vec::with_capacity(shp.frames.len());

    for frame in &shp.frames {
        // Start with TRANSPARENT so pixels outside the actual SHP subframe
        // are skipped by the copy and blend. Only real SHP pixels affect A.
        let mut buf = vec![TRANSPARENT; canvas_size];
        let fw = frame.frame_width as u32;
        let fh = frame.frame_height as u32;
        let fx = frame.frame_x as u32;
        let fy = frame.frame_y as u32;

        for row in 0..fh {
            for col in 0..fw {
                let src = (row * fw + col) as usize;
                let pixel = frame.pixels[src];
                let dx = fx + col;
                let dy = fy + row;
                if dx < canvas_w && dy < canvas_h {
                    buf[(dy * canvas_w + dx) as usize] = pixel;
                }
            }
        }
        all_frames.push(buf);
    }

    (all_frames, canvas_w, canvas_h)
}

// At most 0.16 world pixels of horizontal fold travel between updates.
const MIST_STEP_MS: u64 = 125;

// Two smooth, closed paths in the isometric noise lattice. Reduce time
// before conversion so long sessions retain the same subpixel precision.
fn mist_drift(step: u64) -> [f32; 4] {
    let phase = |seconds: u64| {
        let steps = seconds * (1000 / MIST_STEP_MS);
        (std::f32::consts::TAU * (step % steps) as f32 / steps as f32).sin_cos()
    };
    let (x, y) = phase(76);
    let (u, v) = phase(49);
    [0.37 * x, 0.32 * (y - 1.0), 0.13 * (v - 1.0), -0.16 * u]
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PlaneUniform {
    origin: [f32; 2],
    scale: f32,
    fog_strength_milli: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SourceUniform {
    plane: PlaneUniform,
    mist_drift: [f32; 4],
}

fn source_uniform(
    device: &wgpu::Device,
    origin: [f32; 2],
    scale: f32,
    fog_strength_milli: u32,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Tactical A source origin"),
        contents: bytemuck::bytes_of(&SourceUniform {
            plane: PlaneUniform {
                origin,
                scale,
                fog_strength_milli,
            },
            mist_drift: [0.0; 4],
        }),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    })
}

/// A disabled source for operation classes that do not read native A (surface
/// stores and screen UI), and for an absent/sandbox world. This constant is not
/// a second live A plane. Keeping it with the source owner also shares its ABI.
pub fn neutral_gpu_source(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::TextureView, wgpu::Buffer) {
    let texture = create_plane_texture(
        device,
        "Neutral tactical A",
        [1, 1],
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        PLANE_FORMAT,
    );
    crate::render::atlas_growth::write_texels(queue, &texture, [0, 0], [1, 1], 1, &[NEUTRAL]);
    (
        texture.create_view(&Default::default()),
        source_uniform(device, [0.0; 2], 0.0, 1000),
    )
}

/// Solid light and dim diamonds with the same non-overlapping canvas as the game.
#[cfg(all(test, tests_render_s_z))]
pub(super) fn test_fog_diamonds() -> Vec<Vec<u8>> {
    (0..16)
        .map(|frame| {
            (0..1800)
                .map(|i: i32| {
                    if (2 * (i % 60) - 59).abs() + 2 * (2 * (i / 60) - 29).abs() > 59 {
                        TRANSPARENT
                    } else if frame == 0 {
                        NEUTRAL
                    } else {
                        66
                    }
                })
                .collect()
        })
        .collect()
}

#[cfg(all(test, tests_render_s_z))]
#[path = "shroud_native_tests.rs"]
mod native_tests;
