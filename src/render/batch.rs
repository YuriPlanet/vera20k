//! Sprite batch renderer — draws many textured quads per frame using GPU instancing.
//!
//! One draw call renders hundreds of sprites, each with its own screen position,
//! size, and UV coordinates. Essential for terrain tiles (hundreds per viewport).
//! Bind group 0 = camera plus shared tactical A source, bind group 1 = texture.
//! Instance buffer provides per-sprite data as vertex attributes (step_mode = Instance).
//!
//! ## Dependency rules
//! - Part of render/ — depends on render/gpu for GpuContext.

use std::collections::HashMap;

use wgpu::util::DeviceExt;

use crate::render::draw_state::DrawState;
use crate::render::gpu::GpuContext;
use crate::render::surface_line::SurfaceStroke;

/// WGSL shader for instanced sprite rendering (loaded from batch_shader.wgsl).
///
/// Vertex shader: generates quad from vertex_index, applies per-instance position/size,
/// and transforms screen-space pixel coordinates to clip space using the camera uniform.
/// Fragment shader: samples the sprite texture with per-instance UV coordinates.
pub const BATCH_SHADER: &str = include_str!("batch_shader.wgsl");

/// WGSL shader with per-pixel Z-depth output via @builtin(frag_depth).
/// Samples a parallel R8 depth atlas to compute per-pixel terrain depth.
pub const ZDEPTH_SHADER: &str = concat!(
    include_str!("zdepth_shader.wgsl"),
    "\n",
    include_str!("ice.wgsl"),
);

/// WGSL of the ground draw with HD art's materials over the tile's own colour
/// (`render::hd_ground`): the Z-depth shader with `ground_over` called where
/// it marks the place, on the fragment's continuous texel and world pixel.
pub fn ground_shader() -> String {
    let over = "color = ground_over(color, tile_origin_px + select(input.uv * depth_dims - tile_origin_px, \
         local_world, is_one_to_one), tile_origin_px, tile_size_px, shared_world + camera.camera_pos);";
    format!(
        "{}\n{}",
        ZDEPTH_SHADER.replacen("// GROUND_OVER", over, 1),
        include_str!("hd_ground.wgsl")
    )
}

/// What a [`GroundPipeline`] is made of, for a thread to make it on.
pub struct GroundPipelineMaker {
    camera: wgpu::BindGroupLayout,
    tiles: wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
}

/// The ground draw's pipeline with HD art's materials bound at group 2.
pub struct GroundPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
}

impl GroundPipelineMaker {
    pub fn make(&self, device: &wgpu::Device) -> GroundPipeline {
        let picture = |binding, sample_type, view_dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let sampler = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let colour = wgpu::TextureSampleType::Float { filterable: true };
        let flat = wgpu::TextureViewDimension::D2;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("HD Ground BGL"),
            entries: &[
                picture(0, colour, flat),
                picture(1, wgpu::TextureSampleType::Uint, flat),
                picture(2, colour, wgpu::TextureViewDimension::D2Array),
                picture(3, colour, flat),
                sampler(4),
                sampler(5),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline = zdepth_pipeline(
            device,
            "HD Ground",
            &crate::render::tactical_shader::world_source(&ground_shader()),
            &[Some(&self.camera), Some(&self.tiles), Some(&layout)],
            self.format,
            None,
        );
        GroundPipeline { pipeline, layout }
    }
}

impl GroundPipeline {
    pub fn pipeline(&self) -> &wgpu::RenderPipeline {
        &self.pipeline
    }

    /// The group-2 binding of the plan, ids, materials and waves, their
    /// clamped and repeating samplers, and the uniform (`hd_ground.wgsl`).
    pub fn bind(
        &self,
        device: &wgpu::Device,
        pictures: [&wgpu::TextureView; 4],
        samplers: [&wgpu::Sampler; 2],
        uniform: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let resources = pictures
            .map(wgpu::BindingResource::TextureView)
            .into_iter()
            .chain(samplers.map(wgpu::BindingResource::Sampler))
            .chain([uniform.as_entire_binding()]);
        let entries: Vec<_> = (0u32..)
            .zip(resources)
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("HD Ground Bind Group"),
            layout: &self.layout,
            entries: &entries,
        })
    }
}

/// WGSL per-pixel Z-tested SHP shader: native row Z from the gradient table,
/// optional BUILDNGZ z-shape subtraction, `frag_depth` on the shared axis.
pub const ZSPRITE_SHADER: &str = include_str!("zsprite_shader.wgsl");
/// The per-pixel shadow counts of a depth-tested edit interval.
pub const SHADOW_COUNT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// WGSL voxel-sprite shader: byte → (palette | house_ramp) → fx pipeline.
/// Atlas is R8Uint (palette indices); palette + per-house RGB ramp are
/// sampled via PaletteSet (bind group 2).
pub const VOXEL_SPRITE_SHADER: &str = include_str!("sprite_voxel_shader.wgsl");

/// Per-sprite instance data uploaded to the GPU each frame.
///
/// Each instance defines one textured quad: position on screen, pixel size,
/// UV rectangle within the texture, and depth for the depth buffer.
/// The vertex shader uses these along with the camera uniform to produce
/// clip-space positions with correct depth ordering.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpriteInstance {
    /// Top-left corner position in world/screen pixels.
    pub position: [f32; 2],
    /// Width and height of the sprite in pixels.
    pub size: [f32; 2],
    /// Top-left UV coordinate in the texture (0.0 to 1.0).
    pub uv_origin: [f32; 2],
    /// UV width and height (0.0 to 1.0).
    pub uv_size: [f32; 2],
    /// Depth value for the depth buffer (0.0 = near/front, 1.0 = far/back).
    /// Lower screen_y objects get larger depth (drawn behind).
    pub depth: f32,
    /// RGB color tint from map lighting. [1.0, 1.0, 1.0] = no tint (full brightness).
    /// Values < 1.0 darken, > 1.0 brighten (up to 2.0 cap from the lighting formula).
    pub tint: [f32; 3],
    /// Alpha multiplier for translucency. 1.0 = fully opaque, 0.5 = 50% translucent.
    /// Used for chrono warp "being warped" visual (50% during chrono delay).
    pub alpha: f32,
    /// Representation-neutral visual state resolved from the authoritative
    /// entity before either SHP or voxel instance construction.
    pub draw_state: DrawState,
    /// Native Z term of this draw in screen rows (`native_z`): the
    /// CC_Draw_Shape slot-7 value for sprites, the tile/bridge seed offset for
    /// the zdepth pipeline. Integer-valued; consumed only by the Z-tested
    /// pipelines.
    pub z_adjust: f32,
    /// Gradient entry (bits 0-7, `native_z::ZGradient`) plus
    /// `native_z::Z_GRADIENT_ZSHAPE_FLAG` when the fragment shader must
    /// subtract an optional depth shape at `zshape_origin`. Linear overlay
    /// shapes also pack their channel/stride; see `pack_overlay_z_gradient`.
    pub z_gradient: u32,
    /// World-pixel origin of the z-shape canvas (`native_z::zshape_origin`),
    /// or raw overlay origin adjusted for the frame's encoded file offset.
    pub zshape_origin: [f32; 2],
    /// Selected native palette conversion; default preserves precomposed RGBA.
    pub palette_light: crate::render::palette_light::PaletteLight,
    /// For a palette-indexed SHP atlas page, the palette row its indices
    /// resolve through, plus one (`ShpSpriteEntry::source_palette`); 0 samples
    /// an RGBA page. Voxel pages use 0 for the theater/house palette and
    /// 1 for the native global UNITSNO palette, bypassing house substitution.
    pub source_palette: u32,
    /// VERA-only: the quad's 2x2 shape about its top left, as its offset
    /// from identity `[a, b, c, d]`: a quad point `(x, y)` from the top left
    /// lands at `(x + a*x + b*y, y + c*x + d*y)`. Zero draws the plain
    /// rectangle; HD art's level pictures use it to lean with a slope.
    pub affine: [f32; 4],
}

impl SpriteInstance {
    /// World-space bounds of the same quad the sprite vertex shaders draw.
    /// The affine offset is relative to the top left, as in sprite_affine.
    #[inline]
    pub fn world_bounds(&self) -> [f32; 4] {
        let [x, y] = self.position;
        let [w, h] = self.size;
        if self.affine == [0.0; 4] {
            return [x, y, x + w, y + h];
        }
        let [a, b, c, d] = self.affine;
        let mut bounds = [x, y, x, y];
        for [u, v] in [[w, 0.0], [0.0, h], [w, h]] {
            let px = x + (u + a * u + b * v);
            let py = y + (v + c * u + d * v);
            bounds[0] = bounds[0].min(px);
            bounds[1] = bounds[1].min(py);
            bounds[2] = bounds[2].max(px);
            bounds[3] = bounds[3].max(py);
        }
        bounds
    }
}

/// Number of vertex attributes in SpriteInstance: 7 base (tint and alpha read
/// as one, the affine in alpha's old slot), 4 DrawState fields,
/// 3 native-Z fields (z_adjust, z_gradient, zshape_origin / voxel z_rect), the
/// PaletteLight and the source palette row: the WebGPU default limit of 16.
/// A shader that also takes `vertex_index` declares at most 15 of them, or the
/// WebGL2 fallback cannot link it.
const INSTANCE_ATTRIBUTE_COUNT: usize = 16;

macro_rules! instance_attribute {
    ($location:expr, $format:ident, $($field:tt)+) => {
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::$format,
            offset: std::mem::offset_of!(SpriteInstance, $($field)+) as u64,
            shader_location: $location,
        }
    };
}

pub const SPRITE_INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; INSTANCE_ATTRIBUTE_COUNT] = [
    instance_attribute!(0, Float32x2, position),
    instance_attribute!(1, Float32x2, size),
    instance_attribute!(2, Float32x2, uv_origin),
    instance_attribute!(3, Float32x2, uv_size),
    instance_attribute!(4, Float32, depth),
    // `tint` and the `alpha` after it, read as one vec4.
    instance_attribute!(5, Float32x4, tint),
    instance_attribute!(6, Float32x4, affine),
    instance_attribute!(7, Uint32, draw_state.remap_row),
    instance_attribute!(8, Uint32, draw_state.fx_flags),
    instance_attribute!(9, Float32x4, draw_state.fx_params),
    instance_attribute!(10, Float32, draw_state.sinking_row),
    instance_attribute!(11, Float32, z_adjust),
    instance_attribute!(12, Uint32, z_gradient),
    instance_attribute!(13, Float32x2, zshape_origin),
    instance_attribute!(14, Uint32x4, palette_light),
    instance_attribute!(15, Uint32, source_palette),
];

/// Size of one SpriteInstance in bytes.
const INSTANCE_STRIDE: u64 = std::mem::size_of::<SpriteInstance>() as u64;

/// WGSL of the stroke draw ([`BatchRenderer::draw_surface_strokes`]).
pub const SURFACE_STROKE_SHADER: &str = include_str!("surface_strokes.wgsl");

/// Pixels of a stroke's walk one instance of the stroke draw covers.
const STROKE_PIECE_PIXELS: u32 = 64;

/// One instance of the stroke draw: [`STROKE_PIECE_PIXELS`] pixels of
/// `stroke`'s walk from pixel `first`.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StrokePiece {
    stroke: SurfaceStroke,
    first: u32,
}

const STROKE_PIECE_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Sint32x2, 1 => Sint32x2, 2 => Uint32, 3 => Uint32, 4 => Uint32
];

/// `strokes` as the stroke draw's instances, in order: a later stroke's
/// pixels store over an earlier one's.
pub fn stroke_pieces(strokes: &[SurfaceStroke], pieces: &mut Vec<StrokePiece>) {
    pieces.clear();
    for &stroke in strokes {
        let count = stroke.pixel_count();
        pieces.extend(
            (0..count)
                .step_by(STROKE_PIECE_PIXELS as usize)
                .map(|first| StrokePiece { stroke, first }),
        );
    }
}

/// Camera uniform data sent to the GPU vertex shader.
///
/// Allows the shader to convert screen-space pixel coordinates into
/// normalized clip space, and to apply camera scrolling.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraUniform {
    /// Viewport width and height in pixels.
    pub screen_size: [f32; 2],
    /// Camera scroll position in world pixels (top-left corner of viewport).
    pub camera_pos: [f32; 2],
    /// Zoom level: 1.0 = native scale, >1.0 = zoomed in, <1.0 = zoomed out.
    pub zoom: f32,
    /// Origin of the legacy CPU world/sort scalar. Compatibility Batch
    /// vertices use this to recover its row before mapping to native Z.
    pub world_origin_y: f32,
    /// Extent of the legacy world/sort scalar, in world rows.
    pub world_height: f32,
    /// Debug and presentation modes, which no native value fills: 1 paints
    /// depth (`RA2_DEBUG_DEPTH_VIEW`), [`HD_EDGES`] draws HD art's soft edges.
    pub _pad: f32,
    /// Tactical viewport origin in unscaled native row units. Dirty-clip
    /// rebasing cancels the dirty origin (005F4CD9..CED /00437C49..5C).
    pub native_z_origin_y: f32,
    /// Rows the Z seed has panned ([`native_z::ZSeed`]): Z rows count from
    /// the view's top row less this, the world row the seed's
    /// `DEFAULT_Z` meets. Clips keep the view's own top.
    ///
    /// [`native_z::ZSeed`]: super::native_z::ZSeed
    pub native_z_pan: f32,
    /// Whole-target-pixel shift applied after world-block scaling when zooming
    /// in (`zoom > 1.0`), so sub-world-pixel camera motion advances 1 target
    /// pixel at a time while keeping `camera_pos` on whole world pixels.
    /// Zero at `zoom <= 1.0` and on UI cameras.
    pub subpixel_offset: [f32; 2],
}

/// [`CameraUniform::_pad`] while HD art draws ([`BatchRenderer::set_hd_edges`];
/// `sprite_source.wgsl` and `sprite_voxel_shader.wgsl` `hd_edges`).
const HD_EDGES: f32 = 0.25;

// 48 bytes: exact 16-byte WebGL2 uniform block alignment across all shaders.
const _: () = assert!(std::mem::size_of::<CameraUniform>() == 48);

/// Whole-target-pixel residual between `rounded` (`camera.round()`) and the
/// exact world `camera` when zooming in (`zoom > 1.0`), or `[0.0, 0.0]` at
/// `zoom <= 1.0`.
///
/// Adding this integer shift after `world_block_corner`'s scale keeps every
/// world pixel a crisp `zoom`-sized block with `ZOOM_BLOCK_SHIFT` intact while
/// advancing the view by one target pixel at a time instead of jumping by
/// `zoom` pixels whenever the rounded world camera steps.
///
/// Clamping to `[lo, hi]` with `hi - lo == floor(zoom)` ensures that crossing a
/// `.5` world-pixel rounding boundary shifts the projected scene by
/// `-zoom.fract() ∈ (-1, 0]` — strictly monotonic with zero backward ping-pong
/// wobble at odd-integer-plus-fraction zooms such as `1.03` or `3.03`.
pub fn camera_subpixel_offset(camera: [f32; 2], rounded: [f32; 2], zoom: f32) -> [f32; 2] {
    if zoom > 1.0 {
        let span = zoom.floor();
        let lo = -((span + 1.0) * 0.5).floor();
        let hi = span + lo;
        [
            ((rounded[0] - camera[0]) * zoom).round().clamp(lo, hi) + 0.0,
            ((rounded[1] - camera[1]) * zoom).round().clamp(lo, hi) + 0.0,
        ]
    } else {
        [0.0, 0.0]
    }
}

impl CameraUniform {
    /// The view's top world row, the Z buffer's row 0, as the shaders round
    /// it (WGSL `round` ties to even).
    pub fn view_top_row(&self) -> i32 {
        (self.camera_pos[1] + self.native_z_origin_y).round_ties_even() as i32
    }

    /// The view's world rows `[top, bottom)` for a tactical view
    /// `view_height` world pixels high (`DrawState::fx_params` w; 0 takes the
    /// whole target), as the shaders round them (native_z.wgsl `view_rows`).
    pub fn view_rows(&self, view_height: f32) -> [i32; 2] {
        let top = self.view_top_row();
        let height = if view_height > 0.0 {
            view_height
        } else {
            self.screen_size[1] / self.zoom
        };
        [top, top.saturating_add(height.round_ties_even() as i32)]
    }

    /// The world row whose Z is the seed's `DEFAULT_Z`: Z rows count from it
    /// (`native_z_origin_row` in native_z.wgsl).
    pub fn native_z_origin_row(&self) -> i32 {
        self.view_top_row().wrapping_sub(self.native_z_pan as i32)
    }
}

/// Legacy normalized world/sort scalar: `1 - (row - origin_y) / world_height`.
/// Compatibility Batch producers retain this CPU representation; their depth
/// vertices convert it to the native storage axis. Native TMP/SHP/VXL fragment
/// values do not depend on these map bounds. Non-tactical frames use [`DepthAxis::NONE`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthAxis {
    pub origin_y: f32,
    pub world_height: f32,
}

impl DepthAxis {
    pub const NONE: Self = Self {
        origin_y: 0.0,
        world_height: 1.0,
    };
}

/// Create an `R8Unorm` texture view from single-channel bytes (z-shape and
/// depth planes read with `textureLoad`).
pub fn create_r8_texture_view(
    gpu: &GpuContext,
    label: &str,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    create_r8_texture_view_on_device(gpu.device(), gpu.queue(), label, bytes, width, height)
}

fn create_r8_texture_view_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    create_unorm_texture_view_on_device(
        device,
        queue,
        label,
        bytes,
        width,
        height,
        wgpu::TextureFormat::R8Unorm,
    )
}

pub fn create_unorm_texture_view_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    bytes: &[u8],
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    let texture: wgpu::Texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytes,
    );
    texture.create_view(&Default::default())
}

/// Retires queued Horizon staging uploads so unified-memory staging buffers
/// are reclaimed before the next chunk allocates.
#[cfg(target_os = "horizon")]
pub(crate) fn retire_horizon_upload(device: &wgpu::Device, queue: &wgpu::Queue, label: &str) {
    let submission_index = queue.submit(std::iter::empty());
    if let Err(error) = device.poll(wgpu::PollType::Wait {
        submission_index,
        timeout: Some(std::time::Duration::from_secs(10)),
    }) {
        log::warn!("Horizon {label} upload could not wait for the GPU: {error}");
    }
}

/// Each write covers complete rows. Reject truncated levels before queuing
/// any part of one, including when the last band is shorter than the rest.
#[cfg(any(target_os = "horizon", all(test, tests_render_a_r)))]
fn horizon_upload_bands(
    row_bytes: u32,
    height: u32,
    available: usize,
) -> Option<impl Iterator<Item = std::ops::Range<u32>>> {
    const MAX_BYTES: u32 = 2 * 1024 * 1024;
    let rows = MAX_BYTES.checked_div(row_bytes)?;
    let needed = (height as usize).checked_mul(row_bytes as usize)?;
    if rows == 0 || height == 0 || needed > available {
        return None;
    }
    Some((0..height).step_by(rows as usize).map(move |y| y..y.saturating_add(rows).min(height)))
}

#[cfg(target_os = "horizon")]
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_texture_level_chunked_horizon(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    mip_level: u32,
    width: u32,
    height: u32,
    bytes_per_pixel: u32,
    data: &[u8],
    label: &str,
) {
    const RETIRE_THRESHOLD_BYTES: usize = 256 * 1024;
    let Some(bytes_per_row) = width.checked_mul(bytes_per_pixel) else {
        return;
    };
    let Some(bands) = horizon_upload_bands(bytes_per_row, height, data.len()) else {
        log::warn!("Invalid Horizon texture level for {label}");
        return;
    };
    let retire_each = data.len() >= RETIRE_THRESHOLD_BYTES;
    for band in bands {
        let y = band.start;
        let rows = band.end - y;
        let start = y as usize * bytes_per_row as usize;
        let end = band.end as usize * bytes_per_row as usize;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level,
                origin: wgpu::Origin3d { x: 0, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &data[start..end],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width,
                height: rows,
                depth_or_array_layers: 1,
            },
        );
        if retire_each {
            retire_horizon_upload(device, queue, label);
        }
    }
}

#[cfg(target_os = "horizon")]
#[allow(clippy::too_many_arguments)]
fn create_mip_chain_texture_horizon(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    width: u32,
    height: u32,
    mip_level_count: u32,
    format: wgpu::TextureFormat,
    mip_chain_rgba: &[u8],
) -> wgpu::Texture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut offset = 0usize;
    for level in 0..mip_level_count {
        let mip_w = (width >> level).max(1);
        let mip_h = (height >> level).max(1);
        let len = (mip_w as usize) * (mip_h as usize) * 4;
        let Some(slice) = mip_chain_rgba.get(offset..offset + len) else {
            break;
        };
        write_texture_level_chunked_horizon(
            device, queue, &texture, level, mip_w, mip_h, 4, slice, label,
        );
        offset += len;
    }
    retire_horizon_upload(device, queue, label);
    texture
}

/// The sampled colour texture behind a page.
fn page_texture_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    rgba_data: &[u8],
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    #[cfg(target_os = "horizon")]
    {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Batch Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bytes_per_pixel = format.block_copy_size(None).unwrap_or(4);
        write_texture_level_chunked_horizon(
            device,
            queue,
            &texture,
            0,
            width,
            height,
            bytes_per_pixel,
            rgba_data,
            "Batch Texture",
        );
        texture
    }
    #[cfg(not(target_os = "horizon"))]
    device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Batch Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        rgba_data,
    )
}

pub(crate) fn source_index_texture_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    assert_eq!(bytes.len(), (width * height) as usize);
    #[cfg(target_os = "horizon")]
    {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("SHP source palette indices"),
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
        write_texture_level_chunked_horizon(
            device,
            queue,
            &texture,
            0,
            width,
            height,
            1,
            bytes,
            "SHP source palette indices",
        );
        texture.create_view(&Default::default())
    }
    #[cfg(not(target_os = "horizon"))]
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("SHP source palette indices"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytes,
        )
        .create_view(&Default::default())
}

#[path = "map_texture.rs"]
mod map_texture;
pub use map_texture::MapTexture;

/// A GPU texture prepared for batch rendering.
///
/// Created via `BatchRenderer::create_texture()`. A clone shares the texture.
#[derive(Clone)]
pub struct BatchTexture {
    /// Bind group containing texture view + sampler.
    pub bind_group: wgpu::BindGroup,
    /// Raw texture view — exposed for use by the Z-depth pipeline bind group.
    /// A palette-indexed SHP atlas page (`create_indexed_page`) has no colour
    /// texture: this is its R8Uint index view.
    pub view: wgpu::TextureView,
    /// The palette-index plane bound beside `view` (a 1x1 placeholder for a
    /// page without one). VERA-only, experimental (docs/en/picture-model-art.md):
    /// the zoomed picture draw reads a page's own pixels through it.
    pub source_indices: wgpu::TextureView,
    /// Texture width in pixels.
    pub width: u32,
    /// Texture height in pixels.
    pub height: u32,
    /// VERA's HD art: whether `bind_group` is now a twin's whose pictures
    /// bring their own outline (`hd_terrain::RgbaTwin::own_cover`), so that
    /// `source_indices` no longer says which pixels a sprite covers.
    pub own_cover: bool,
    /// The HD twin of a page of interface art (`render::hd_interface`), with
    /// an HD art pack.
    pub hd: Option<std::sync::Arc<crate::render::hd_interface::HdPage>>,
}

/// A page as a draw binds it ([`BatchRenderer::page_art`]): its own pixels or
/// its HD twin's.
#[derive(Clone)]
pub struct PageArt {
    binding: wgpu::BindGroup,
    hd: bool,
}

#[cfg(test)]
impl PageArt {
    pub fn twin(binding: wgpu::BindGroup) -> Self {
        Self { binding, hd: true }
    }
}

/// A reusable GPU instance buffer entry. Tracks the wgpu buffer and its current
/// capacity in bytes. Grows on demand, never shrinks.
struct PooledBuffer {
    /// The GPU buffer. Has VERTEX | COPY_DST usage so we can write_buffer() into it.
    buffer: wgpu::Buffer,
    /// Bytes the buffer can hold.
    capacity: usize,
    /// The bytes last uploaded, so a repeated stream is not uploaded again.
    contents: Vec<u8>,
    /// The camera those bytes' positions were uploaded for.
    camera: [f32; 2],
    /// Advances when what the stream draws changes.
    generation: u64,
}

/// Keep a single transfer per stream. Skip equal blocks at either end,
/// at their existing GPU offsets. A growing stream must include its new
/// tail, even when it happens to match the previous tail at another offset.
fn upload_span(previous: &[u8], next: &[u8]) -> std::ops::Range<usize> {
    // Compare whole blocks so a moving stream usually fails both probes
    // immediately. The block size preserves wgpu's copy alignment.
    const BLOCK: usize = 128;
    let shared = previous.len().min(next.len());
    let mut start = 0;
    while start + BLOCK <= shared && previous[start..start + BLOCK] == next[start..start + BLOCK] {
        start += BLOCK;
    }
    let mut end = next.len();
    if end <= previous.len() {
        while end >= start + BLOCK && previous[end - BLOCK..end] == next[end - BLOCK..end] {
            end -= BLOCK;
        }
    }
    start..end
}

/// Whether `new`, drawn with `camera`, shows what the instance bytes `old`
/// showed drawn with `old_camera`: nothing but their positions differs, and
/// those by the camera's move. Float arithmetic only ever says no.
fn followed_camera(
    old: &[u8],
    old_camera: [f32; 2],
    new: &[SpriteInstance],
    camera: [f32; 2],
) -> bool {
    old.len() == std::mem::size_of_val(new)
        && old
            .chunks_exact(std::mem::size_of::<SpriteInstance>())
            .zip(new)
            .all(|(old, new)| {
                let old: SpriteInstance = bytemuck::pod_read_unaligned(old);
                let moved = SpriteInstance {
                    position: [
                        old.position[0] - old_camera[0] + camera[0],
                        old.position[1] - old_camera[1] + camera[1],
                    ],
                    ..old
                };
                bytemuck::bytes_of(&moved) == bytemuck::bytes_of(new)
            })
}

/// Pool of named GPU instance buffers that persist across frames.
///
/// Instead of creating and destroying GPU buffers every frame (expensive driver
/// round-trips), this pool keeps buffers alive and overwrites their contents,
/// with `queue.write_buffer()` or, for a frame's uploads, copies recorded from
/// reused staging chunks ([`Self::record_uploads`]). Buffers grow automatically
/// when needed (2x strategy) but never shrink, avoiding repeated reallocations.
///
/// Usage pattern:
/// 1. Call `upload()` for each named buffer (mutably borrows pool).
/// 2. Call `get()` during the render pass to retrieve buffer refs (immutably borrows pool).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum PoolKey {
    Static(&'static str, usize),
    Named(String),
}

impl PoolKey {
    fn label(&self) -> &str {
        match self {
            Self::Static(name, _) => name,
            Self::Named(name) => name,
        }
    }
}

pub struct InstanceBufferPool {
    /// Named buffers keyed by a static string (e.g., "terrain", "units") and,
    /// for streams split per atlas page, the page (0 for unpaged streams).
    buffers: HashMap<PoolKey, PooledBuffer>,
    /// Instance counts for each buffer written this frame.
    /// Stored separately so `get()` can return count without needing the data.
    counts: HashMap<PoolKey, u32>,
    /// The staging chunks [`Self::record_uploads`] copies from, created on its
    /// first use. A chunk is reused once the GPU has copied out of it.
    belt: Option<wgpu::util::StagingBelt>,
    /// The pieces of the last stroke stream uploaded, kept for its allocation.
    stroke_pieces: Vec<StrokePiece>,
}

/// Minimum buffer capacity in bytes, 64 sprite instances' worth (7.5 KiB).
/// Avoids tiny buffers that immediately need reallocation.
const MIN_POOL_BYTES: usize = 64 * std::mem::size_of::<SpriteInstance>();

/// Bytes in one staging chunk of recorded uploads: a frame's streams at
/// 1080p with a few hundred objects fit in one. A larger single upload gets
/// a chunk of its own size.
const UPLOAD_CHUNK_BYTES: u64 = 1 << 20;

/// Where an upload's bytes go.
enum UploadPath<'a> {
    /// `Queue::write_buffer`, which lands before everything in the next
    /// submission, and creates a staging buffer for each call.
    Queue(&'a wgpu::Queue),
    /// A copy recorded into the encoder from the pool's staging chunks.
    Recorded(&'a mut wgpu::CommandEncoder),
}

/// A frame's uploads recorded into one encoder
/// ([`InstanceBufferPool::record_uploads`]). Dropping it closes the staging
/// chunks it wrote, to be reused after `encoder`'s submission completes.
pub struct RecordedUploads<'a> {
    pool: &'a mut InstanceBufferPool,
    device: &'a wgpu::Device,
    encoder: &'a mut wgpu::CommandEncoder,
}

impl RecordedUploads<'_> {
    /// Upload the two short lookup tables before any draw that references
    /// them. Sharing the instance staging belt avoids waiting on the frame
    /// hand-off thread for separate queue writes during the object walk.
    pub fn upload_voxel_tables(
        &mut self,
        batch: &BatchRenderer,
        tables: &super::voxel_groups::VoxelTables,
    ) {
        self.texture_rows(batch.voxel_depth.texture(), tables.depth.rows());
        self.texture_rows(batch.voxel_shapes.texture(), tables.groups.rows());
    }

    pub(crate) fn texture_rows<T: bytemuck::Pod, const N: usize>(
        &mut self,
        texture: &wgpu::Texture,
        rows: &[[T; N]],
    ) {
        if rows.is_empty() {
            return;
        }
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let bytes = size_of::<[T; N]>() as u32;
        let pitch = bytes.next_multiple_of(alignment);
        let height = rows.len() as u32;
        let belt = self.pool.belt.get_or_insert_with(|| {
            wgpu::util::StagingBelt::new(self.device.clone(), UPLOAD_CHUNK_BYTES)
        });
        let size = wgpu::BufferSize::new(u64::from(pitch) * u64::from(height)).unwrap();
        let slice = belt.allocate(size, wgpu::BufferSize::new(u64::from(alignment)).unwrap());
        self.encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: slice.buffer(),
                layout: wgpu::TexelCopyBufferLayout {
                    offset: slice.offset(),
                    bytes_per_row: Some(pitch),
                    rows_per_image: None,
                },
            },
            texture.as_image_copy(),
            wgpu::Extent3d {
                height,
                ..texture.size()
            },
        );
        if let Ok(mut mapping) = slice.get_mapped_range_mut() {
            for (y, source) in rows.iter().enumerate() {
                let offset = y * pitch as usize;
                mapping
                    .slice(offset..offset + bytes as usize)
                    .copy_from_slice(bytemuck::cast_slice(source));
            }
        }
    }

    pub fn upload(&mut self, key: &'static str, instances: &[SpriteInstance]) {
        self.upload_page(key, 0, instances);
    }

    /// Upload a stream whose positions are in the frame of a camera that
    /// scrolls with them: one that only followed `camera` keeps its
    /// generation, since it draws the same picture.
    pub fn upload_following(
        &mut self,
        key: &'static str,
        instances: &[SpriteInstance],
        camera: [f32; 2],
    ) {
        self.pool.upload_keyed(
            self.device,
            UploadPath::Recorded(self.encoder),
            key,
            0,
            instances,
            camera,
        );
    }

    /// One page of a stream split per atlas page, read with
    /// [`InstanceBufferPool::get_page`].
    pub fn upload_page(&mut self, key: &'static str, page: usize, instances: &[SpriteInstance]) {
        self.pool.upload_keyed(
            self.device,
            UploadPath::Recorded(self.encoder),
            key,
            page,
            instances,
            [0.0; 2],
        );
    }

    /// `strokes` as the stroke draw's instances, read with
    /// [`InstanceBufferPool::get`] and drawn with
    /// [`BatchRenderer::draw_surface_strokes`].
    pub fn upload_strokes(&mut self, key: &'static str, strokes: &[SurfaceStroke]) {
        let mut pieces = std::mem::take(&mut self.pool.stroke_pieces);
        stroke_pieces(strokes, &mut pieces);
        self.pool.upload_records(
            self.device,
            UploadPath::Recorded(self.encoder),
            PoolKey::Static(key, 0),
            &pieces,
            [0.0; 2],
            |_, _| false,
        );
        self.pool.stroke_pieces = pieces;
    }

    /// A stream keyed by a runtime string, used when the rules name the
    /// asset (Kratos DamageText SHP files).
    pub fn upload_named(&mut self, key: &str, instances: &[SpriteInstance]) {
        self.pool.upload_records(
            self.device,
            UploadPath::Recorded(self.encoder),
            PoolKey::Named(key.to_owned()),
            instances,
            [0.0; 2],
            |_, _| false,
        );
    }
}

impl Drop for RecordedUploads<'_> {
    fn drop(&mut self) {
        if let Some(belt) = self.pool.belt.as_mut() {
            belt.finish_and_recall_on_submit(self.encoder);
        }
    }
}

impl Default for InstanceBufferPool {
    fn default() -> Self {
        Self::new()
    }
}

impl InstanceBufferPool {
    /// Create an empty pool. Buffers are allocated lazily on first use.
    pub fn new() -> Self {
        Self {
            buffers: HashMap::new(),
            counts: HashMap::new(),
            belt: None,
            stroke_pieces: Vec::new(),
        }
    }

    /// Record uploads into `encoder` as copies out of the pool's reused
    /// staging chunks: `Queue::write_buffer` creates a staging buffer for
    /// each call, about half of what a frame's uploads cost. A copy takes
    /// effect where it sits among `encoder`'s commands, while a queue write
    /// lands before everything in the next submission, so record the uploads
    /// before any pass that draws them. `encoder` must then be submitted.
    pub fn record_uploads<'a>(
        &'a mut self,
        device: &'a wgpu::Device,
        encoder: &'a mut wgpu::CommandEncoder,
    ) -> RecordedUploads<'a> {
        // Runtime-named streams are present only while uploaded this frame.
        for (key, count) in &mut self.counts {
            if matches!(key, PoolKey::Named(_)) {
                *count = 0;
            }
        }
        RecordedUploads {
            pool: self,
            device,
            encoder,
        }
    }

    /// Upload instance data into a named buffer, reusing/growing as needed.
    ///
    /// On first call for a given key, allocates a new GPU buffer. On subsequent
    /// frames, reuses the existing buffer if it fits, or replaces it with a larger
    /// one (2x growth). Data is uploaded via `queue.write_buffer()` — a simple
    /// memcpy, much cheaper than `create_buffer_init()` which allocates new VRAM.
    ///
    /// If `instances` is empty, the count is set to 0 and no GPU upload occurs.
    pub fn upload(&mut self, gpu: &GpuContext, key: &'static str, instances: &[SpriteInstance]) {
        self.upload_on_device(gpu.device(), gpu.queue(), key, instances);
    }

    /// Upload one page of a stream split per atlas page. Atlases grow pages
    /// mid-match, so the page index is unbounded.
    pub fn upload_page(
        &mut self,
        gpu: &GpuContext,
        key: &'static str,
        page: usize,
        instances: &[SpriteInstance],
    ) {
        self.upload_keyed(
            gpu.device(),
            UploadPath::Queue(gpu.queue()),
            key,
            page,
            instances,
            [0.0; 2],
        );
    }

    pub fn upload_on_device(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &'static str,
        instances: &[SpriteInstance],
    ) {
        self.upload_keyed(
            device,
            UploadPath::Queue(queue),
            key,
            0,
            instances,
            [0.0; 2],
        );
    }

    fn upload_keyed(
        &mut self,
        device: &wgpu::Device,
        path: UploadPath<'_>,
        key: &'static str,
        page: usize,
        instances: &[SpriteInstance],
        camera: [f32; 2],
    ) {
        self.upload_records(
            device,
            path,
            PoolKey::Static(key, page),
            instances,
            camera,
            |old, old_camera| followed_camera(old, old_camera, instances, camera),
        );
    }

    /// Upload `records` into a named buffer. `followed` says whether the
    /// bytes last uploaded, drawn with the camera they were uploaded for,
    /// show what `records` show with `camera`; it is asked only when the
    /// camera differs.
    fn upload_records<T: bytemuck::Pod>(
        &mut self,
        device: &wgpu::Device,
        path: UploadPath<'_>,
        key: PoolKey,
        records: &[T],
        camera: [f32; 2],
        followed: impl FnOnce(&[u8], [f32; 2]) -> bool,
    ) {
        let needed: usize = records.len();
        let previous_count = self.counts.insert(key.clone(), needed as u32);
        if needed == 0 {
            if let Some(entry) = self.buffers.get_mut(&key)
                && previous_count != Some(0)
            {
                entry.generation += 1;
            }
            return;
        }

        let label = key.label().to_owned();
        let byte_data: &[u8] = bytemuck::cast_slice(records);
        let entry: &mut PooledBuffer = self.buffers.entry(key).or_insert_with(|| {
            let cap: usize = byte_data.len().max(MIN_POOL_BYTES);
            PooledBuffer {
                buffer: Self::alloc_buffer(device, &label, cap),
                capacity: cap,
                contents: Vec::new(),
                camera,
                generation: 0,
            }
        });
        let unchanged = entry.contents == byte_data;
        let same_picture = previous_count == Some(needed as u32)
            && if camera == entry.camera {
                unchanged
            } else {
                followed(&entry.contents, entry.camera)
            };
        if !same_picture {
            entry.generation += 1;
        }
        entry.camera = camera;
        if unchanged {
            return;
        }
        // A new buffer has no retained prefix or suffix.
        if byte_data.len() > entry.capacity {
            let new_cap: usize = (entry.capacity * 2).max(byte_data.len());
            entry.buffer = Self::alloc_buffer(device, &label, new_cap);
            entry.capacity = new_cap;
            entry.contents.clear();
        }

        let span = upload_span(&entry.contents, byte_data);
        let offset = span.start as u64;
        let bytes = &byte_data[span.clone()];
        if span.end == byte_data.len() {
            entry.contents.truncate(span.start);
            entry.contents.extend_from_slice(bytes);
        } else {
            entry.contents.truncate(byte_data.len());
            entry.contents[span].copy_from_slice(bytes);
        }
        if bytes.is_empty() {
            return;
        }

        match path {
            UploadPath::Queue(queue) => queue.write_buffer(&entry.buffer, offset, bytes),
            UploadPath::Recorded(encoder) => {
                let belt = self.belt.get_or_insert_with(|| {
                    wgpu::util::StagingBelt::new(device.clone(), UPLOAD_CHUNK_BYTES)
                });
                let size = wgpu::BufferSize::new(bytes.len() as u64).expect("instances");
                // `StagingBelt::write_buffer` without its panic: a chunk made
                // on a lost device can't be mapped, and the frame it belongs
                // to never shows (`GpuContext::device_lost`).
                let alignment = wgpu::BufferSize::new(wgpu::COPY_BUFFER_ALIGNMENT).expect("4");
                let slice = belt.allocate(size, alignment);
                encoder.copy_buffer_to_buffer(
                    slice.buffer(),
                    slice.offset(),
                    &entry.buffer,
                    offset,
                    size.get(),
                );
                if let Ok(mut view) = slice.get_mapped_range_mut() {
                    view.copy_from_slice(bytes);
                }
            }
        }
    }

    /// A number that changes whenever what `key`'s stream draws changes.
    pub fn generation(&self, key: &'static str) -> u64 {
        self.buffers
            .get(&PoolKey::Static(key, 0))
            .map_or(0, |entry| entry.generation)
    }

    /// Get a previously uploaded buffer and its instance count.
    ///
    /// Returns None if the key was never uploaded or had 0 instances.
    /// Safe to call from the render pass — only borrows &self.
    pub fn get(&self, key: &'static str) -> Option<(&wgpu::Buffer, u32)> {
        self.get_page(key, 0)
    }

    /// Get one page of a stream uploaded with [`Self::upload_page`].
    pub fn get_page(&self, key: &'static str, page: usize) -> Option<(&wgpu::Buffer, u32)> {
        let count: u32 = *self.counts.get(&PoolKey::Static(key, page))?;
        if count == 0 {
            return None;
        }
        let entry: &PooledBuffer = self.buffers.get(&PoolKey::Static(key, page))?;
        Some((&entry.buffer, count))
    }

    /// Every non-empty runtime-named stream and its buffer/count, sorted by
    /// name for deterministic draw order.
    pub fn named_buffers(&self) -> Vec<(&str, &wgpu::Buffer, u32)> {
        let mut out = Vec::new();
        for (key, &count) in &self.counts {
            if count == 0 {
                continue;
            }
            let PoolKey::Named(name) = key else {
                continue;
            };
            if let Some(entry) = self.buffers.get(key) {
                out.push((name.as_str(), &entry.buffer, count));
            }
        }
        out.sort_by(|a, b| a.0.cmp(b.0));
        out
    }

    /// Allocate a GPU buffer with VERTEX + COPY_DST usage of `capacity` bytes.
    fn alloc_buffer(device: &wgpu::Device, label: &str, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: capacity as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
}

/// Exact world and UI uniforms uploaded this frame, owned together.
#[derive(Clone, Copy)]
struct UploadedCameras {
    world: CameraUniform,
    ui: CameraUniform,
}

/// Tracks the currently bound pipeline, bind groups 0..=2, and vertex buffer 0
/// within one `wgpu::RenderPass` so consecutive ordinary sprite draws skip
/// redundant state-binding commands. Call [`Self::reset`] after any draw that
/// binds another pipeline, bind group, or vertex buffer on the same pass.
#[derive(Default)]
pub struct SpritePassState {
    family: u8,
    pipeline: usize,
    group0: usize,
    group1: usize,
    group2: usize,
    vertex0: usize,
}

impl SpritePassState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    #[allow(clippy::too_many_arguments)]
    fn bind<'a>(
        &mut self,
        render_pass: &mut wgpu::RenderPass<'a>,
        family: u8,
        pipeline: &'a wgpu::RenderPipeline,
        group0: &'a wgpu::BindGroup,
        group1: &'a wgpu::BindGroup,
        group2: Option<&'a wgpu::BindGroup>,
        vertex0: &'a wgpu::Buffer,
    ) {
        let p = pipeline as *const wgpu::RenderPipeline as usize;
        if self.pipeline != p {
            render_pass.set_pipeline(pipeline);
            self.pipeline = p;
            if self.family != family {
                // All ordinary sprite pipelines share `camera_bind_group_layout`
                // at group 0 and `SPRITE_INSTANCE_ATTRIBUTES` at vertex slot 0,
                // while groups 1..=2 differ across families.
                self.family = family;
                self.group1 = 0;
                self.group2 = 0;
            }
        }
        let g0 = group0 as *const wgpu::BindGroup as usize;
        if self.group0 != g0 {
            render_pass.set_bind_group(0, group0, &[]);
            self.group0 = g0;
        }
        let g1 = group1 as *const wgpu::BindGroup as usize;
        if self.group1 != g1 {
            render_pass.set_bind_group(1, group1, &[]);
            self.group1 = g1;
        }
        if let Some(bg2) = group2 {
            let g2 = bg2 as *const wgpu::BindGroup as usize;
            if self.group2 != g2 {
                render_pass.set_bind_group(2, bg2, &[]);
                self.group2 = g2;
            }
        }
        let v0 = vertex0 as *const wgpu::Buffer as usize;
        if self.vertex0 != v0 {
            render_pass.set_vertex_buffer(0, vertex0.slice(..));
            self.vertex0 = v0;
        }
    }
}

/// Instanced sprite batch renderer.
///
/// Draws many textured quads in a single draw call using GPU instancing.
/// Call `update_camera()` each frame before drawing.
///
/// Pipelines:
/// - `zdepth_pipeline` (terrain): depth write ON — terrain writes Z-data.
/// - `overlay_pipeline` (UI/debug): depth write ON, LessEqual — for passes that
///   intentionally update the shared depth buffer.
pub struct BatchRenderer {
    /// World atlases normally support every zoom level. A still picture
    /// stays at native scale and downsamples the completed frame instead.
    static_preview_atlases: bool,
    /// Render pipeline with depth write ON, LessEqual compare.
    /// Used for UI/debug passes that intentionally write depth.
    overlay_pipeline: wgpu::RenderPipeline,
    /// Per-pixel Z-tested SHP pipeline, depth compare Less, no write: the
    /// native read-only leaves (`0x00494b60` / `0x00497fd0`) for units,
    /// infantry, anims and building overlays.
    zsprite_read_pipeline: wgpu::RenderPipeline,
    /// Per-pixel Z-tested SHP pipeline, depth compare Less, write on: the
    /// building-body leaves (`0x004958d0` / `0x004990e0`) with the BUILDNGZ
    /// z-shape bound at group 2.
    zsprite_write_pipeline: wgpu::RenderPipeline,
    /// The same two inside a depth-tested edit interval, read then write:
    /// each also restarts its pixels' shadow count (`fs_counted`). Absent on
    /// WebGL2, which has no such interval.
    zsprite_counted_pipelines: Option<[wgpu::RenderPipeline; 2]>,
    /// Bind group layout for the z-shape texture (group 2 of the zsprite
    /// pipelines): one `R8Unorm` texture read with `textureLoad`, and the
    /// skip table beside it.
    zshape_bind_group_layout: wgpu::BindGroupLayout,
    /// 1x1 neutral z-shape used when no BUILDNGZ z-shape is loaded.
    default_zshape_bind_group: wgpu::BindGroup,
    /// The skip table (`render::zshape_skips`), written once per picture and
    /// bound at binding 1 of every z-shape group.
    zshape_skips: wgpu::Texture,
    zshape_skips_view: wgpu::TextureView,
    /// Render pipeline with per-pixel Z-depth (frag_depth output, LessEqual
    /// compare like `TMP_TileBlitter`'s `base + zdata <= zbuf`).
    /// Used for terrain tiles with TMP Z-data.
    zdepth_pipeline: wgpu::RenderPipeline,
    /// Render pipeline for non-wall overlays (ore, trees): depth compare Always,
    /// depth write OFF. Overlays draw unconditionally over terrain because
    /// tiles without Z-data skip Z-testing entirely.
    overlay_passthrough_pipeline: wgpu::RenderPipeline,
    /// Deferred health strips. Preserve fractional geometry and filter
    /// the original artwork between whole pixel scales.
    frame_passthrough_pipeline: wgpu::RenderPipeline,
    /// The same direct store through VERA's smooth client (`fs_shell_smooth`).
    smooth_chrome_pipeline: wgpu::RenderPipeline,
    /// The same direct store from a page's HD twin (`fs_shell_hd`).
    hd_chrome_pipeline: wgpu::RenderPipeline,
    /// The pages that may have one ([`Self::follow_hd_interface`]).
    hd_pages: std::cell::RefCell<Vec<std::sync::Weak<crate::render::hd_interface::HdPage>>>,
    /// VERA (`render::ui_pictures`): the client modules' layers through the
    /// composition's encoded view, `[fs_ui_encoded, fs_ui_picture]`; `None`
    /// on the WebGL fallback, which cannot reinterpret an sRGB target, and
    /// for a target that is not sRGB.
    ui_encoded_pipelines: Option<[wgpu::RenderPipeline; 2]>,
    surface_store_pipeline: wgpu::RenderPipeline,
    /// [`SurfaceStroke`] points (`surface_strokes.wgsl`): depth compare
    /// Always, no write, the live A for gated strokes.
    stroke_pipeline: wgpu::RenderPipeline,
    /// The same strokes as `zoom`-sized quads, one per walked pixel, for a
    /// world camera whose zoom is not 1 (`docs/en/zoom-one-pass.md`).
    stroke_block_pipeline: wgpu::RenderPipeline,
    /// Depth-only pipeline: colour target fully masked, depth write ON, Less
    /// compare. Stamps a sprite's opaque silhouette so a later depth-testing
    /// pass can be clipped by it, without disturbing colour compositing order.
    /// Production no longer stamps (sprite bodies write Z themselves); only the
    /// GPU test of `depth_test_pipeline` lays depth down with it.
    #[cfg(test)]
    depth_stamp_pipeline: wgpu::RenderPipeline,
    /// Depth-testing pipeline: colour ON, depth write OFF, Less compare. The
    /// read-only counterpart of `depth_stamp_pipeline`.
    depth_test_pipeline: wgpu::RenderPipeline,
    /// Layout for texture bind groups (group 1).
    texture_bind_group_layout: wgpu::BindGroupLayout,
    default_source_indices: wgpu::TextureView,
    /// VERA-only, experimental (`docs/en/zoom-one-pass.md`): what a page's
    /// bind group holds at bindings 4 and 5 unless it is an RGBA HD page's
    /// binding (`sprite_source.wgsl`): no house layer, and a 1x1 placeholder
    /// for the house ramps, which tells the shader the page is not one.
    default_source_house: wgpu::TextureView,
    /// [`Self::create_twin_binding`]'s mark of pictures with their own
    /// outline: a clear house layer of 2x1 texels.
    own_cover_house: wgpu::TextureView,
    default_source_ramps: wgpu::TextureView,
    /// 1x1 marker (`r = 4/255`) bound at binding 5 for 4x SHP HD pages so
    /// `sprite_source.wgsl` knows the page's texel scale without extra uniforms.
    shp_hd_4x_ramps: wgpu::TextureView,
    /// VERA-only, experimental (`docs/en/picture-model-art.md`): the house ramps
    /// every RGBA HD page binds at binding 5 (`picture_atlas::RAMP_STRIP`),
    /// written by the sprite atlas when it adds pictures
    /// ([`Self::write_picture_ramps`]); zero until then.
    picture_ramps: wgpu::Texture,
    picture_ramps_view: wgpu::TextureView,
    /// Layout for zdepth texture bind groups (group 1): color + sampler + R8
    /// depth + sRGB mip view + mip parameters uniform.
    zdepth_texture_bind_group_layout: wgpu::BindGroupLayout,
    /// Zeroed 16-byte mip parameters uniform (`max_lod = 0.0`) bound by
    /// single-level and HD zdepth bind groups.
    default_zdepth_mip_uniform: wgpu::Buffer,
    /// Layout for the unit-atlas R8Uint texture (binding 0). Used by the voxel
    /// sprite pipeline; tiles store palette indices, not RGB.
    unit_atlas_bind_group_layout: wgpu::BindGroupLayout,
    /// Layout for the PaletteSet bind group (palette + house_ramp + sampler).
    /// Stored here so the voxel sprite pipeline can be created at BatchRenderer
    /// init time, before the actual PaletteSet exists. PaletteSet creates a
    /// structurally-identical layout for its own bind group at theater load.
    voxel_palette_bind_group_layout: wgpu::BindGroupLayout,
    /// Voxel sprite pipeline: byte → (palette | house_ramp) → FX. Reads from
    /// `unit_atlas_bind_group_layout` (group 1) + `voxel_palette_bind_group_layout`
    /// (group 2). Same vertex layout as the other batch pipelines.
    voxel_sprite_pipeline: wgpu::RenderPipeline,
    voxel_group_pipeline: wgpu::RenderPipeline,
    voxel_coverage_pipeline: wgpu::RenderPipeline,
    voxel_visible_pipeline: wgpu::RenderPipeline,
    /// The terrain snapshot scratch also holds transient unit coverage.
    snapshot_layout: wgpu::BindGroupLayout,
    voxel_passthrough_pipeline: wgpu::RenderPipeline,
    /// Layout for camera uniform bind group (group 0).
    /// Stored so other pipelines (e.g., fog shader) can reuse the same layout.
    camera_bind_group_layout: wgpu::BindGroupLayout,
    /// Camera uniform buffer (group 0) — world camera with zoom.
    // Exact bytes last written by the camera owner; scissor consumers read
    // this record instead of independently reconstructing scroll/zoom/origin.
    // It is what the two buffers hold, from their creation on, so a write of
    // the same bytes is skipped. A `Cell`: every shell, loading and match
    // pass writes the camera through the `&BatchRenderer` it draws with,
    // beside textures it borrows from the same state, and a map load's
    // progress repaints write it while the load holds the same renderer for
    // its uploads (`FreshMapLoadServices`); one thread only.
    uploaded_camera: std::cell::Cell<UploadedCameras>,
    /// [`Self::set_hd_edges`]'s mode, 0 or [`HD_EDGES`].
    hd_edges: std::cell::Cell<f32>,
    camera_buffer: wgpu::Buffer,
    /// World blitters use the shared A texture for source palette selection.
    camera_bind_group: wgpu::BindGroup,
    /// Surface stores (lines/brackets) share the camera but do not read A.
    surface_camera_bind_group: wgpu::BindGroup,
    /// Derived bind-group cache key. The ShroudBuffer view changes on resize
    /// or replacement; camera movement updates its existing source uniform.
    bound_shroud: Option<(wgpu::TextureView, wgpu::Buffer)>,
    /// Shared by all camera groups. Only tagged voxel vertices sample the pages.
    voxel_depth: wgpu::TextureView,
    voxel_shapes: wgpu::TextureView,
    /// Derived bind-group cache for the smooth sub-cell lepton lightmap.
    bound_smooth_light: Option<(wgpu::TextureView, wgpu::Sampler, wgpu::Buffer, u64)>,
    /// UI camera uniform buffer — always zoom=1.0 for screen-fixed elements.
    ui_camera_buffer: wgpu::Buffer,
    /// UI camera bind group — always zoom=1.0.
    ui_camera_bind_group: wgpu::BindGroup,
    /// Neutral A, for the camera groups that sample no shroud.
    neutral_a: (wgpu::TextureView, wgpu::Buffer),
    /// Neutral 1×1 smooth lightmap (`enabled = 0.0`) for UI/surface cameras and
    /// classic lighting mode.
    neutral_smooth_light: crate::render::smooth_lightmap::NeutralSmoothLight,
    /// The colour format every pipeline here draws into.
    surface_format: wgpu::TextureFormat,
}

impl BatchRenderer {
    /// Select native-size-only textures before building the first world.
    /// Only for a renderer dedicated to pictures at fixed 1:1 zoom.
    pub fn use_static_preview_atlases(&mut self) {
        self.static_preview_atlases = true;
    }

    /// The world is fixed for this renderer's entire lifetime.
    pub fn static_preview_atlases(&self) -> bool {
        self.static_preview_atlases
    }

    pub(crate) fn world_mip_levels(&self) -> u32 {
        if self.static_preview_atlases {
            1
        } else {
            crate::render::atlas_mips::MAX_MIP_LEVELS
        }
    }

    /// Create a new BatchRenderer. Compiles shader, creates pipeline and camera uniform.
    pub fn new(gpu: &GpuContext) -> Self {
        Self::new_with_device_and_cache(
            gpu.device(),
            gpu.queue(),
            gpu.surface_format(),
            gpu.pipeline_cache(),
        )
    }

    pub fn new_with_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
    ) -> Self {
        Self::new_with_device_and_cache(device, queue, surface_format, None)
    }

    pub fn new_with_device_and_cache(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        pipeline_cache: Option<&wgpu::PipelineCache>,
    ) -> Self {
        let shader: wgpu::ShaderModule =
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Batch Shader"),
                source: wgpu::ShaderSource::Wgsl(
                    crate::render::tactical_shader::sprite_source(BATCH_SHADER).into(),
                ),
            });

        // Bind group 0: Camera uniform.
        let camera_bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Batch Camera BGL"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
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
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Uint,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });

        // Bind group 1: Texture + sampler.
        let texture_bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Batch Texture BGL"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Uint,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    // VERA-only, experimental (`docs/en/zoom-one-pass.md`): an
                    // RGBA HD page's binding adds its house layer and the
                    // house ramps; every other page binds 1x1 placeholders
                    // (`sprite_source.wgsl`).
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });

        let default_source_indices = source_index_texture_on_device(device, queue, &[1], 1, 1);
        let clear_house = |width: u32| {
            page_texture_on_device(
                device,
                queue,
                &vec![0; width as usize * 2],
                [width, 1],
                wgpu::TextureFormat::Rg8Unorm,
            )
            .create_view(&Default::default())
        };
        let default_source_house = clear_house(1);
        let own_cover_house = clear_house(2);
        let default_source_ramps = page_texture_on_device(
            device,
            queue,
            &[0; 4],
            [1, 1],
            wgpu::TextureFormat::Rgba8Unorm,
        )
        .create_view(&Default::default());
        let shp_hd_4x_ramps = page_texture_on_device(
            device,
            queue,
            &[4, 0, 0, 255],
            [1, 1],
            wgpu::TextureFormat::Rgba8Unorm,
        )
        .create_view(&Default::default());
        let [ramps_width, ramps_height] = crate::render::picture_atlas::RAMP_STRIP;
        // sRGB, so the shader reads the ramp colours in light and encodes
        // them as it does every RGBA page's colour.
        let picture_ramps = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("Picture house ramps"),
                size: wgpu::Extent3d {
                    width: ramps_width,
                    height: ramps_height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &vec![0; (ramps_width * ramps_height * 4) as usize],
        );
        let picture_ramps_view = picture_ramps.create_view(&Default::default());

        // Camera uniform buffer (initialized with default values).
        let camera_uniform: CameraUniform = CameraUniform {
            screen_size: [1024.0, 768.0],
            camera_pos: [0.0, 0.0],
            zoom: 1.0,
            world_origin_y: 0.0,
            world_height: 1.0,
            _pad: 0.0,

            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
            subpixel_offset: [0.0, 0.0],
        };
        let camera_buffer: wgpu::Buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Camera Uniform"),
                contents: &crate::render::webgl::uniform_bytes(
                    device,
                    bytemuck::cast_slice(&[camera_uniform]),
                ),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });

        let (neutral_a, neutral_a_uniform) =
            crate::render::shroud_buffer::neutral_gpu_source(device, queue);
        let neutral_smooth_light =
            crate::render::smooth_lightmap::neutral_gpu_source(device, queue);
        let voxel_depth = super::foot_depth::gpu::texture(device).create_view(&Default::default());
        let voxel_shapes = super::voxel_groups::texture(device).create_view(&Default::default());
        let surface_camera_bind_group = camera_group(
            device,
            &camera_bind_group_layout,
            &camera_buffer,
            &neutral_a,
            &neutral_a_uniform,
            &neutral_smooth_light.view,
            &neutral_smooth_light.sampler,
            &neutral_smooth_light.uniform,
            &voxel_depth,
            &voxel_shapes,
        );
        let camera_bind_group = surface_camera_bind_group.clone();

        // UI camera — identical layout but always zoom=1.0 for screen-fixed elements.
        let ui_camera_buffer: wgpu::Buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("UI Camera Uniform"),
                contents: &crate::render::webgl::uniform_bytes(
                    device,
                    bytemuck::cast_slice(&[camera_uniform]),
                ),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let ui_camera_bind_group = camera_group(
            device,
            &camera_bind_group_layout,
            &ui_camera_buffer,
            &neutral_a,
            &neutral_a_uniform,
            &neutral_smooth_light.view,
            &neutral_smooth_light.sampler,
            &neutral_smooth_light.uniform,
            &voxel_depth,
            &voxel_shapes,
        );

        // Instance buffer vertex layout: SPRITE_INSTANCE_ATTRIBUTES, one
        // attribute per SpriteInstance field at its offset_of.
        let instance_attrs = SPRITE_INSTANCE_ATTRIBUTES;

        let pipeline_layout: wgpu::PipelineLayout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Batch Pipeline Layout"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&texture_bind_group_layout),
                ],
                immediate_size: 0,
            });

        // Z-depth bind group layout: color texture + sampler + R8 depth + sRGB
        // mip view + 16-byte mip parameters uniform (`x = max_lod`).
        let zdepth_texture_bind_group_layout: wgpu::BindGroupLayout = device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ZDepth Texture BGL"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(16),
                        },
                        count: None,
                    },
                ],
            });
        let default_zdepth_mip_uniform: wgpu::Buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ZDepth Default Mip Uniform"),
                contents: bytemuck::cast_slice(&[0.0f32; 4]),
                usage: wgpu::BufferUsages::UNIFORM,
            });

        // Z-shape bind group layout (group 2 of the zsprite pipelines): the
        // z-shape and the skip table.
        let zshape_bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ZShape BGL"),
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
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Uint,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let zshape_skips: wgpu::Texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("ZShape skip table"),
            size: wgpu::Extent3d {
                width: super::zshape_skips::SKIP_TABLE_ROWS,
                height: super::zshape_skips::SKIP_TABLE_SLOTS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let zshape_skips_view: wgpu::TextureView = zshape_skips.create_view(&Default::default());
        let default_zshape_view: wgpu::TextureView = create_r8_texture_view_on_device(
            device,
            queue,
            "Default ZShape (neutral)",
            &[crate::render::native_z::ZSHAPE_TEXEL_BIAS as u8],
            1,
            1,
        );
        let default_zshape_bind_group: wgpu::BindGroup =
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Default ZShape BG"),
                layout: &zshape_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&default_zshape_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&zshape_skips_view),
                    },
                ],
            });

        // Bind group layout for the unit-atlas R8Uint texture (voxel sprite path).
        // No sampler — read via textureLoad with integer coords. Binding 1 is
        // VERA's HD page beside it (`sprite_voxel_shader.wgsl` `voxel_byte_at`),
        // a 1x1 placeholder on a page without one.
        let unit_atlas_page_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let unit_atlas_bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("unit_atlas_bgl"),
                entries: &[unit_atlas_page_entry(0), unit_atlas_page_entry(1)],
            });

        // Bind group layout for the PaletteSet (palette texture + house_ramp
        // texture + non-filtering sampler). Must structurally match
        // PaletteSet::new()'s layout (wgpu compares layouts structurally, not
        // by reference, so two distinct BindGroupLayouts with identical
        // entries are interchangeable).
        let voxel_palette_bind_group_layout: wgpu::BindGroupLayout = device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("voxel_palette_bgl_for_pipeline"),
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
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                        count: None,
                    },
                ],
            });

        struct BatchGroupPipelines {
            overlay_pipeline: wgpu::RenderPipeline,
            overlay_passthrough_pipeline: wgpu::RenderPipeline,
            frame_passthrough_pipeline: wgpu::RenderPipeline,
            smooth_chrome_pipeline: wgpu::RenderPipeline,
            hd_chrome_pipeline: wgpu::RenderPipeline,
            ui_encoded_pipelines: Option<[wgpu::RenderPipeline; 2]>,
            surface_store_pipeline: wgpu::RenderPipeline,
            stroke_block_pipeline: wgpu::RenderPipeline,
            stroke_pipeline: wgpu::RenderPipeline,
            #[cfg(test)]
            depth_stamp_pipeline: wgpu::RenderPipeline,
            depth_test_pipeline: wgpu::RenderPipeline,
        }

        let build_batch_group = || {
            // Overlay pipeline: depth write ON, LessEqual compare.
            // Used for UI/debug passes that intentionally update depth.
            let overlay_pipeline: wgpu::RenderPipeline =
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Batch Pipeline (Overlay Write)"),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_depth"),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: INSTANCE_STRIDE,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &instance_attrs,
                        })],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: surface_format,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: pipeline_cache,
                });

            // Passthrough pipeline for non-wall overlays: depth compare Always, no write.
            // Tiles without embedded Z-data (flag 0x02 at cell header byte 36) skip
            // Z-testing entirely. Ore, gems, and terrain objects have no Z-data, so
            // they paint unconditionally over terrain.
            let passthrough = |label, vertex, fragment| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(vertex),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: INSTANCE_STRIDE,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &instance_attrs,
                        })],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fragment),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: surface_format,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::Always),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: pipeline_cache,
                })
            };
            let overlay_passthrough_pipeline =
                passthrough("Batch Pipeline (Overlay Passthrough)", "vs_main", "fs_main");
            let frame_passthrough_pipeline =
                passthrough("Batch Pipeline (Frame Passthrough)", "vs_frame", "fs_frame");
            let smooth_chrome_pipeline = passthrough(
                "Batch Pipeline (Smooth Chrome)",
                "vs_main",
                "fs_shell_smooth",
            );
            let hd_chrome_pipeline =
                passthrough("Batch Pipeline (HD Chrome)", "vs_main", "fs_shell_hd");
            // A pass on the composition's encoded (unorm) view: no depth, its
            // own target format, the stored bytes blended as they are.
            let ui_encoded_pipelines =
                (surface_format.has_srgb_suffix() && !super::gpu::webgl_fallback(device)).then(|| {
                    let encoded = |label, fragment| {
                        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                            label: Some(label),
                            layout: Some(&pipeline_layout),
                            vertex: wgpu::VertexState {
                                module: &shader,
                                entry_point: Some("vs_main"),
                                buffers: &[Some(wgpu::VertexBufferLayout {
                                    array_stride: INSTANCE_STRIDE,
                                    step_mode: wgpu::VertexStepMode::Instance,
                                    attributes: &instance_attrs,
                                })],
                                compilation_options: Default::default(),
                            },
                            fragment: Some(wgpu::FragmentState {
                                module: &shader,
                                entry_point: Some(fragment),
                                targets: &[Some(wgpu::ColorTargetState {
                                    format: surface_format.remove_srgb_suffix(),
                                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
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
                            cache: pipeline_cache,
                        })
                    };
                    [
                        encoded("Batch Pipeline (UI Encoded)", "fs_ui_encoded"),
                        encoded("Batch Pipeline (UI Picture)", "fs_ui_picture"),
                    ]
                });
            // Surface stores at neutral A (the ground marks).
            let surface_store_pipeline = passthrough(
                "Batch Pipeline (Surface Stores)",
                "vs_main",
                "fs_surface_store",
            );
            // The block pipeline first: the point one's binding shadows the fn.
            let stroke_block_pipeline = stroke_pipeline(
                device,
                &camera_bind_group_layout,
                surface_format,
                true,
                pipeline_cache,
            );
            let stroke_pipeline = stroke_pipeline(
                device,
                &camera_bind_group_layout,
                surface_format,
                false,
                pipeline_cache,
            );

            // Building bodies stamp their silhouette here so the post-shroud
            // selection-bracket redraw can be clipped by the art it stands behind.
            // Colour is masked off entirely, so this pass cannot perturb the
            // painter's-order compositing the Ground band depends on — only the
            // depth attachment changes.
            #[cfg(test)]
            let depth_stamp_pipeline: wgpu::RenderPipeline =
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Batch Pipeline (Depth Stamp)"),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_depth"),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: INSTANCE_STRIDE,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &instance_attrs,
                        })],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: surface_format,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            // The whole point: contribute depth, never colour.
                            write_mask: wgpu::ColorWrites::empty(),
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: pipeline_cache,
                });

            // Read-only counterpart: bracket pixels compare against whatever the
            // stamp left and drop the ones that lose, but never write depth
            // themselves — gamemd gates its own line Z-store behind a caller flag
            // that this path leaves clear.
            let depth_test_pipeline: wgpu::RenderPipeline =
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Batch Pipeline (Depth Test)"),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_depth"),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: INSTANCE_STRIDE,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &instance_attrs,
                        })],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_main"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: surface_format,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: pipeline_cache,
                });

            BatchGroupPipelines {
                overlay_pipeline,
                overlay_passthrough_pipeline,
                frame_passthrough_pipeline,
                smooth_chrome_pipeline,
                hd_chrome_pipeline,
                ui_encoded_pipelines,
                surface_store_pipeline,
                stroke_block_pipeline,
                stroke_pipeline,
                #[cfg(test)]
                depth_stamp_pipeline,
                depth_test_pipeline,
            }
        };

        let build_zsprite_group = || {
            // Z-depth pipeline: per-pixel depth via frag_depth, Less compare.
            let zdepth_pipeline = zdepth_pipeline(
                device,
                "ZDepth",
                &crate::render::tactical_shader::world_source(ZDEPTH_SHADER),
                &[
                    Some(&camera_bind_group_layout),
                    Some(&zdepth_texture_bind_group_layout),
                ],
                surface_format,
                pipeline_cache,
            );

            // Per-pixel Z-tested SHP pipelines: native row Z + optional z-shape.
            let zsprite_shader: wgpu::ShaderModule =
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("ZSprite Shader"),
                    source: wgpu::ShaderSource::Wgsl(
                        crate::render::tactical_shader::sprite_source(ZSPRITE_SHADER).into(),
                    ),
                });
            let zsprite_pipeline_layout: wgpu::PipelineLayout =
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("ZSprite Pipeline Layout"),
                    bind_group_layouts: &[
                        Some(&camera_bind_group_layout),
                        Some(&texture_bind_group_layout),
                        Some(&zshape_bind_group_layout),
                    ],
                    immediate_size: 0,
                });
            let zsprite_color = wgpu::ColorTargetState {
                format: surface_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            };
            let make_zsprite_pipeline =
                |label: &str,
                 fragment: &str,
                 targets: &[Option<wgpu::ColorTargetState>],
                 depth_write_enabled: bool| {
                    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some(label),
                        layout: Some(&zsprite_pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: &zsprite_shader,
                            entry_point: Some("vs_main"),
                            buffers: &[Some(wgpu::VertexBufferLayout {
                                array_stride: INSTANCE_STRIDE,
                                step_mode: wgpu::VertexStepMode::Instance,
                                attributes: &instance_attrs,
                            })],
                            compilation_options: Default::default(),
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &zsprite_shader,
                            entry_point: Some(fragment),
                            targets,
                            compilation_options: Default::default(),
                        }),
                        primitive: wgpu::PrimitiveState {
                            topology: wgpu::PrimitiveTopology::TriangleList,
                            ..Default::default()
                        },
                        depth_stencil: Some(wgpu::DepthStencilState {
                            format: wgpu::TextureFormat::Depth32Float,
                            depth_write_enabled: Some(depth_write_enabled),
                            // Sprite leaves test `z < zbuf` (strict).
                            depth_compare: Some(wgpu::CompareFunction::Less),
                            stencil: wgpu::StencilState::default(),
                            bias: wgpu::DepthBiasState::default(),
                        }),
                        multisample: wgpu::MultisampleState::default(),
                        multiview_mask: None,
                        cache: pipeline_cache,
                    })
                };
            let plain_target = [Some(zsprite_color.clone())];
            let zsprite_read_pipeline: wgpu::RenderPipeline = make_zsprite_pipeline(
                "ZSprite Pipeline (read-only)",
                "fs_main",
                &plain_target,
                false,
            );
            let zsprite_write_pipeline: wgpu::RenderPipeline = make_zsprite_pipeline(
                "ZSprite Pipeline (read + write)",
                "fs_write",
                &plain_target,
                true,
            );
            let zsprite_counted_pipelines = (!crate::render::gpu::webgl_fallback(device)).then(|| {
                let unless_covered = wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                };
                let targets = [
                    Some(zsprite_color.clone()),
                    // A body clears the count of a pixel it covers, or most of.
                    Some(wgpu::ColorTargetState {
                        format: SHADOW_COUNT_FORMAT,
                        blend: Some(wgpu::BlendState {
                            color: unless_covered,
                            alpha: unless_covered,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ];
                [("fs_counted", false), ("fs_counted_write", true)].map(|(fragment, write)| {
                    make_zsprite_pipeline("ZSprite Pipeline (counted)", fragment, &targets, write)
                })
            });

            (
                zdepth_pipeline,
                zsprite_read_pipeline,
                zsprite_write_pipeline,
                zsprite_counted_pipelines,
            )
        };

        let build_voxel_group = || {
            // Voxel sprite pipeline: 3 bind groups (camera, atlas R8Uint, PaletteSet).
            // Same vertex layout as the existing batch pipelines.
            // Depth: write OFF, compare Less — the native VXL cache blit reaches
            // the read-only leaf `0x00497fd0` (`z < zbuf`, no store), so voxel
            // bodies test against terrain and building Z but never write.
            let voxel_shader: wgpu::ShaderModule =
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("Voxel Sprite Shader"),
                    source: wgpu::ShaderSource::Wgsl(
                        crate::render::tactical_shader::world_source(VOXEL_SPRITE_SHADER).into(),
                    ),
                });
            let voxel_sprite_pipeline_layout: wgpu::PipelineLayout =
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("Voxel Sprite Pipeline Layout"),
                    bind_group_layouts: &[
                        Some(&camera_bind_group_layout),
                        Some(&unit_atlas_bind_group_layout),
                        Some(&voxel_palette_bind_group_layout),
                    ],
                    immediate_size: 0,
                });
            let snapshot_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Terrain snapshot and unit coverage"),
                entries: &[0, 1].map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }),
            });
            let visible_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Visible unit palette lookup"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&unit_atlas_bind_group_layout),
                    Some(&voxel_palette_bind_group_layout),
                    Some(&snapshot_layout),
                ],
                immediate_size: 0,
            });
            let voxel_pipeline = |label, layout, vertex, fragment, depth_compare, coverage: bool| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module: &voxel_shader,
                        entry_point: Some(vertex),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: INSTANCE_STRIDE,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &instance_attrs,
                        })],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &voxel_shader,
                        entry_point: Some(fragment),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: if coverage {
                                wgpu::TextureFormat::R32Uint
                            } else {
                                surface_format
                            },
                            blend: (!coverage).then_some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(depth_compare),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: pipeline_cache,
                })
            };

            let sprite = |label, vertex, fragment, depth| {
                voxel_pipeline(
                    label,
                    &voxel_sprite_pipeline_layout,
                    vertex,
                    fragment,
                    depth,
                    false,
                )
            };
            let less = wgpu::CompareFunction::Less;
            let voxel_sprite_pipeline = sprite("Voxel Sprite Pipeline", "vs_main", "fs_main", less);
            let voxel_group_pipeline = sprite("Voxel unit parts", "vs_group", "fs_main", less);
            let voxel_passthrough_pipeline = sprite(
                "Voxel Color/A Only Pipeline",
                "vs_main",
                "fs_unread",
                wgpu::CompareFunction::Always,
            );
            let voxel_coverage_pipeline = voxel_pipeline(
                "Voxel body coverage",
                &voxel_sprite_pipeline_layout,
                "vs_ordered_group",
                "fs_coverage",
                less,
                true,
            );
            let voxel_visible_pipeline = voxel_pipeline(
                "Visible voxel parts",
                &visible_layout,
                "vs_ordered_group",
                "fs_visible_group",
                less,
                false,
            );

            (
                snapshot_layout,
                voxel_sprite_pipeline,
                voxel_group_pipeline,
                voxel_passthrough_pipeline,
                voxel_coverage_pipeline,
                voxel_visible_pipeline,
            )
        };

        #[cfg(target_os = "horizon")]
        let (batch_group, zsprite_group, voxel_group) = std::thread::scope(|scope| {
            let zsprite_handle = std::thread::Builder::new()
                .name("horizon-zsprite-pipe".to_owned())
                .stack_size(4 * 1024 * 1024)
                .spawn_scoped(scope, build_zsprite_group);
            let voxel_handle = std::thread::Builder::new()
                .name("horizon-voxel-pipe".to_owned())
                .stack_size(4 * 1024 * 1024)
                .spawn_scoped(scope, build_voxel_group);
            let batch_group = build_batch_group();
            let zsprite_group = match zsprite_handle {
                Ok(h) => h.join().expect("horizon zsprite pipeline worker panicked"),
                Err(_) => build_zsprite_group(),
            };
            let voxel_group = match voxel_handle {
                Ok(h) => h.join().expect("horizon voxel pipeline worker panicked"),
                Err(_) => build_voxel_group(),
            };
            (batch_group, zsprite_group, voxel_group)
        });
        #[cfg(not(target_os = "horizon"))]
        let (batch_group, zsprite_group, voxel_group) = (
            build_batch_group(),
            build_zsprite_group(),
            build_voxel_group(),
        );

        let BatchGroupPipelines {
            overlay_pipeline,
            overlay_passthrough_pipeline,
            frame_passthrough_pipeline,
            smooth_chrome_pipeline,
            hd_chrome_pipeline,
            ui_encoded_pipelines,
            surface_store_pipeline,
            stroke_block_pipeline,
            stroke_pipeline,
            #[cfg(test)]
            depth_stamp_pipeline,
            depth_test_pipeline,
        } = batch_group;
        let (
            zdepth_pipeline,
            zsprite_read_pipeline,
            zsprite_write_pipeline,
            zsprite_counted_pipelines,
        ) = zsprite_group;
        let (
            snapshot_layout,
            voxel_sprite_pipeline,
            voxel_group_pipeline,
            voxel_passthrough_pipeline,
            voxel_coverage_pipeline,
            voxel_visible_pipeline,
        ) = voxel_group;

        Self {
            static_preview_atlases: false,
            overlay_pipeline,
            zsprite_read_pipeline,
            zsprite_write_pipeline,
            zsprite_counted_pipelines,
            zshape_bind_group_layout,
            default_zshape_bind_group,
            zshape_skips,
            zshape_skips_view,
            zdepth_pipeline,
            overlay_passthrough_pipeline,
            frame_passthrough_pipeline,
            smooth_chrome_pipeline,
            hd_chrome_pipeline,
            hd_pages: Default::default(),
            ui_encoded_pipelines,
            surface_store_pipeline,
            stroke_pipeline,
            stroke_block_pipeline,
            #[cfg(test)]
            depth_stamp_pipeline,
            depth_test_pipeline,
            texture_bind_group_layout,
            default_source_indices,
            default_source_house,
            own_cover_house,
            default_source_ramps,
            shp_hd_4x_ramps,
            picture_ramps,
            picture_ramps_view,
            zdepth_texture_bind_group_layout,
            default_zdepth_mip_uniform,
            unit_atlas_bind_group_layout,
            voxel_palette_bind_group_layout,
            voxel_sprite_pipeline,
            voxel_group_pipeline,
            voxel_coverage_pipeline,
            voxel_visible_pipeline,
            snapshot_layout,
            voxel_passthrough_pipeline,
            camera_bind_group_layout,
            camera_buffer,
            hd_edges: std::cell::Cell::new(0.0),
            uploaded_camera: std::cell::Cell::new(UploadedCameras {
                world: camera_uniform,
                ui: ui_camera(camera_uniform, 1.0),
            }),
            camera_bind_group,
            surface_camera_bind_group,
            bound_shroud: None,
            voxel_depth,
            voxel_shapes,
            bound_smooth_light: None,
            ui_camera_buffer,
            ui_camera_bind_group,
            neutral_a: (neutral_a, neutral_a_uniform),
            neutral_smooth_light,
            surface_format,
        }
    }

    /// The colour format every pipeline here draws into.
    pub const fn target_format(&self) -> wgpu::TextureFormat {
        self.surface_format
    }

    /// A blank `format` texture that GPU passes draw into and the batch
    /// pipelines sample with nearest filtering.
    pub fn create_render_target_texture(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> BatchTexture {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Batch Render Target"),
            size: wgpu::Extent3d {
                width,
                height,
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
            view_formats: &[],
        });
        self.batch_texture(
            device,
            &texture,
            &self.default_source_indices,
            width,
            height,
        )
    }

    /// Create a single-channel R8Uint atlas texture from byte data.
    ///
    /// Tests fill unit atlas pages with it: each byte is a palette index
    /// (post-VPL, pre-house-remap), sampled in the shader via `textureLoad`
    /// (no filtering, integer coords). The game's pages start blank
    /// ([`Self::create_blank_unit_atlas_texture`]) and take each picture when
    /// it is first drawn.
    #[cfg(any(test, feature = "test-support"))]
    pub fn create_unit_atlas_texture_on_device(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> BatchTexture {
        debug_assert_eq!(
            pixels.len(),
            (width * height) as usize,
            "pixel buffer size must equal width * height"
        );
        let texture = self.create_blank_unit_atlas_texture(device, width, height);
        crate::render::atlas_growth::write_texels(
            queue,
            texture.view.texture(),
            [0, 0],
            [width, height],
            1,
            pixels,
        );
        texture
    }

    /// A zeroed palette-index texture in the unit atlas layout, writable with
    /// `Queue::write_texture`, for pages that receive sprites after creation.
    pub fn create_blank_unit_atlas_texture(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> BatchTexture {
        self.unit_atlas_texture(device, width, height, wgpu::TextureUsages::empty())
    }

    /// A blank palette-index page the GPU voxel raster draws into
    /// ([`crate::render::voxel_gpu`]).
    pub fn create_unit_page_texture(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> BatchTexture {
        self.unit_atlas_texture(
            device,
            width,
            height,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
    }

    fn unit_atlas_texture(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        usage: wgpu::TextureUsages,
    ) -> BatchTexture {
        let texture: wgpu::Texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("unit_atlas_r8uint"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint,
            usage: usage | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let view: wgpu::TextureView = texture.create_view(&Default::default());
        let bind_group = self.unit_atlas_bind_group(device, &view, &self.default_source_indices);

        BatchTexture {
            bind_group,
            view,
            source_indices: self.default_source_indices.clone(),
            width,
            height,
            own_cover: false,
            hd: None,
        }
    }

    fn unit_atlas_bind_group(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        hd: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("unit_atlas_bg"),
            layout: &self.unit_atlas_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(hd),
                },
            ],
        })
    }

    /// VERA-only, experimental (`docs/en/zoom-one-pass.md`): bind `hd`, a unit
    /// page's pictures at twice the resolution (`vxl_raster::VxlHd`), beside
    /// `page`, so the voxel blitters read it while the camera zooms in
    /// (`sprite_voxel_shader.wgsl` `voxel_byte_at`).
    pub fn bind_unit_atlas_hd(
        &self,
        device: &wgpu::Device,
        page: &mut BatchTexture,
        hd: &wgpu::TextureView,
    ) {
        page.bind_group = self.unit_atlas_bind_group(device, &page.view, hd);
    }

    /// Upload RGBA pixel data to the GPU as a batch-renderable texture.
    ///
    /// Uses nearest-neighbor sampling (pixel art). The returned BatchTexture
    /// can be shared across multiple draw calls.
    pub fn create_texture(
        &self,
        gpu: &GpuContext,
        rgba_data: &[u8],
        width: u32,
        height: u32,
    ) -> BatchTexture {
        self.create_texture_with_indices(gpu, rgba_data, width, height, None)
    }

    pub fn create_texture_with_indices(
        &self,
        gpu: &GpuContext,
        rgba_data: &[u8],
        width: u32,
        height: u32,
        indices: Option<&[u8]>,
    ) -> BatchTexture {
        self.create_texture_on_device(gpu.device(), gpu.queue(), rgba_data, width, height, indices)
    }

    pub fn create_texture_on_device(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba_data: &[u8],
        width: u32,
        height: u32,
        indices: Option<&[u8]>,
    ) -> BatchTexture {
        let source_indices = indices
            .map(|bytes| source_index_texture_on_device(device, queue, bytes, width, height));
        let source_indices = source_indices
            .as_ref()
            .unwrap_or(&self.default_source_indices);
        let texture = page_texture_on_device(
            device,
            queue,
            rgba_data,
            [width, height],
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        self.batch_texture(device, &texture, source_indices, width, height)
    }

    /// Upload an RGBA sprite atlas page paired with a prebuilt multi-level
    /// dilated sRGB mip chain (`OverlayAtlas`, `BridgeAtlas`).
    ///
    /// Keeps unmodified level-0 RGBA on binding 0 (`t_sprite`) for pixel-exact
    /// 100%/zoomed-in reads and crisp cutouts, binds the multi-level
    /// `Rgba8UnormSrgb` mip chain on binding 4 (`source_house`), and encodes
    /// `max_lod` in a 1x1 `Rgba8Unorm` texture on binding 5 (`source_ramps`,
    /// preserving `textureDimensions(source_ramps).x == 1` so `source_hd()`
    /// stays false).
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors create_texture_on_device plus contiguous mip chain and level count"
    )]
    pub fn create_mip_texture_on_device(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        base_rgba: &[u8],
        mip_chain_rgba: &[u8],
        [width, height]: [u32; 2],
        mip_level_count: u32,
        indices: Option<&[u8]>,
    ) -> BatchTexture {
        if mip_level_count <= 1 || mip_chain_rgba.is_empty() || (width <= 1 && height <= 1) {
            return self.create_texture_on_device(device, queue, base_rgba, width, height, indices);
        }
        let source_indices = indices
            .map(|bytes| source_index_texture_on_device(device, queue, bytes, width, height));
        let source_indices = source_indices
            .as_ref()
            .unwrap_or(&self.default_source_indices);
        Self::upload_mip_texture(
            device,
            queue,
            &self.texture_bind_group_layout,
            base_rgba,
            mip_chain_rgba,
            [width, height],
            mip_level_count,
            source_indices,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the upload takes the three exact planes and the batch layout"
    )]
    fn upload_mip_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        base_rgba: &[u8],
        mip_chain_rgba: &[u8],
        [width, height]: [u32; 2],
        mip_level_count: u32,
        source_indices: &wgpu::TextureView,
    ) -> BatchTexture {
        let base_texture = page_texture_on_device(
            device,
            queue,
            base_rgba,
            [width, height],
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        #[cfg(target_os = "horizon")]
        let mip_texture = create_mip_chain_texture_horizon(
            device,
            queue,
            "RGBA Atlas sRGB Mips",
            width,
            height,
            mip_level_count,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            mip_chain_rgba,
        );
        #[cfg(not(target_os = "horizon"))]
        let mip_texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("RGBA Atlas sRGB Mips"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            mip_chain_rgba,
        );
        let max_lod_byte = mip_level_count.saturating_sub(1).min(255) as u8;
        let mip_params_view = page_texture_on_device(
            device,
            queue,
            &[max_lod_byte, 0, 0, 0],
            [1, 1],
            wgpu::TextureFormat::Rgba8Unorm,
        )
        .create_view(&Default::default());
        let mip_view = mip_texture.create_view(&Default::default());
        let base_view = base_texture.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("RGBA Mip Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Batch Mip Texture BG"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&base_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(source_indices),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&mip_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&mip_params_view),
                },
            ],
        });
        BatchTexture {
            bind_group,
            view: base_view,
            source_indices: source_indices.clone(),
            width,
            height,
            own_cover: false,
            hd: None,
        }
    }

    /// VERA-only, experimental (`docs/en/picture-model-art.md`): an RGBA source
    /// page with its palette-index plane, both of which a render pass can draw
    /// into (`render::model_draw`), for the SHP blitters' RGBA source mode.
    /// Returns the page and its colour and index textures.
    pub fn create_render_target_page(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> (BatchTexture, wgpu::Texture, wgpu::Texture) {
        let target = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        };
        let color = target("Model page colour", wgpu::TextureFormat::Rgba8UnormSrgb);
        let indices = target("Model page indices", wgpu::TextureFormat::R8Uint);
        let index_view = indices.create_view(&Default::default());
        let page = self.batch_texture(device, &color, &index_view, width, height);
        (page, color, indices)
    }

    /// A page shaders read as encoded colour, the palette bytes as they are,
    /// so no pixel pays to decode them and encode them back. Only for pages
    /// their blitters know to be encoded: the tile atlas's terrain draw.
    pub fn create_encoded_texture_on_device(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba_data: &[u8],
        width: u32,
        height: u32,
    ) -> BatchTexture {
        let texture = page_texture_on_device(
            device,
            queue,
            rgba_data,
            [width, height],
            wgpu::TextureFormat::Rgba8Unorm,
        );
        self.batch_texture(
            device,
            &texture,
            &self.default_source_indices,
            width,
            height,
        )
    }

    /// A mipmapped terrain tile page: an unmodified encoded `Rgba8Unorm` level-0
    /// texture (for pixel-exact 100%/zoomed-in reads and crisp cutouts) paired
    /// with a multi-level `Rgba8UnormSrgb` mipmap texture (for linear-light
    /// zoom-out filtering with edge-dilated corners and slope filler excluded).
    pub fn create_encoded_mip_texture_on_device(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        base_rgba: &[u8],
        mip_chain_rgba: &[u8],
        [width, height]: [u32; 2],
        mip_level_count: u32,
    ) -> (BatchTexture, wgpu::TextureView) {
        let base_texture = page_texture_on_device(
            device,
            queue,
            base_rgba,
            [width, height],
            wgpu::TextureFormat::Rgba8Unorm,
        );
        #[cfg(target_os = "horizon")]
        let mip_texture = create_mip_chain_texture_horizon(
            device,
            queue,
            "Tile Atlas sRGB Mips",
            width,
            height,
            mip_level_count,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            mip_chain_rgba,
        );
        #[cfg(not(target_os = "horizon"))]
        let mip_texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("Tile Atlas sRGB Mips"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            mip_chain_rgba,
        );
        let page = self.batch_texture(
            device,
            &base_texture,
            &self.default_source_indices,
            width,
            height,
        );
        (page, mip_texture.create_view(&Default::default()))
    }

    /// A zeroed palette-index page for the SHP atlas, writable with
    /// `Queue::write_texture`. Its pixels are only the R8 indices: `palette`,
    /// the atlas's palette rows, takes the colour binding, and each instance's
    /// `source_palette` selects the row its indices resolve through. The index
    /// texture is returned so the owner can write it; the page's `view` is its
    /// view.
    pub fn create_indexed_page(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        palette: &wgpu::TextureView,
    ) -> (BatchTexture, wgpu::Texture) {
        let indices = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("SHP atlas palette indices"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = indices.create_view(&Default::default());
        let bind_group = self.source_bind_group(device, palette, &view);
        (
            BatchTexture {
                bind_group,
                source_indices: view.clone(),
                view,
                width,
                height,
                own_cover: false,
                hd: None,
            },
            indices,
        )
    }

    /// Keep an indexed page's existing index plane when its shared palette
    /// row texture grows. The source bind-group constructor remains shared.
    pub fn rebind_indexed_palette(
        &self,
        device: &wgpu::Device,
        page: &mut BatchTexture,
        palette: &wgpu::TextureView,
    ) {
        page.bind_group = self.source_bind_group(device, palette, &page.view);
    }

    fn batch_texture(
        &self,
        device: &wgpu::Device,
        texture: &wgpu::Texture,
        source_indices: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) -> BatchTexture {
        let view: wgpu::TextureView = texture.create_view(&Default::default());
        let bind_group = self.source_bind_group(device, &view, source_indices);
        BatchTexture {
            bind_group,
            view,
            source_indices: source_indices.clone(),
            width,
            height,
            own_cover: false,
            hd: None,
        }
    }

    /// A source page's bind group: `color` (an RGBA page, or the SHP atlas's
    /// palette rows) with a nearest sampler, and the palette-index plane.
    fn source_bind_group(
        &self,
        device: &wgpu::Device,
        color: &wgpu::TextureView,
        source_indices: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let sampler: wgpu::Sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Batch Sampler (Nearest)"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Batch Texture BG"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(source_indices),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_house),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_ramps),
                },
            ],
        })
    }

    /// VERA-only, experimental (`docs/en/zoom-one-pass.md`): an RGBA HD page's
    /// binding: a picture page's (`picture_zoom::PictureHdPage`), its only
    /// one, or the overlay atlas's HD art twin (`hd_terrain::RgbaTwin`). Its
    /// premultiplied encoded `color` with its mipmaps, sampled linearly
    /// between levels; its level-0 `indices`; its house layer `house` (none:
    /// no house colour); and the house ramps ([`Self::write_picture_ramps`],
    /// `picture_house.wgsl`), whose presence at binding 5 tells
    /// `sprite_source.wgsl` it reads such a page.
    pub fn create_picture_hd_binding(
        &self,
        device: &wgpu::Device,
        color: &wgpu::TextureView,
        indices: &wgpu::TextureView,
        house: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        self.hd_binding(
            device,
            "Picture HD binding",
            color,
            indices,
            house.unwrap_or(&self.default_source_house),
            &self.picture_ramps_view,
        )
    }

    /// [`Self::create_picture_hd_binding`] of an overlay or bridge page's HD
    /// art twin (`hd_terrain::RgbaTwin`). `own_cover`: its pictures bring their
    /// own outline, which `sprite_source.wgsl` (`source_cover`) learns from the
    /// house layer, as these pages have no house colour.
    pub fn create_twin_binding(
        &self,
        device: &wgpu::Device,
        color: &wgpu::TextureView,
        indices: &wgpu::TextureView,
        own_cover: bool,
    ) -> wgpu::BindGroup {
        let house = own_cover.then_some(&self.own_cover_house);
        self.create_picture_hd_binding(device, color, indices, house)
    }

    /// VERA-only, experimental (`docs/en/picture-model-art.md`): store `strip`,
    /// every house colour's ramp ([`crate::render::picture_atlas::ramp_strip`]),
    /// as the house ramps every picture page's binding reads.
    pub fn write_picture_ramps(&self, queue: &wgpu::Queue, strip: &[u8]) {
        let [width, height] = crate::render::picture_atlas::RAMP_STRIP;
        queue.write_texture(
            self.picture_ramps.as_image_copy(),
            strip,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }

    /// The index plane of a page without one of its own: a single texel, 1.
    pub fn lone_index(&self) -> &wgpu::TextureView {
        &self.default_source_indices
    }

    /// VERA-only, experimental (`docs/en/zoom-one-pass.md`): an indexed SHP HD
    /// page's binding (`hd_art::ShpHd`): the atlas's `palette_rows` and the
    /// page's `indices` as an ordinary indexed page binds them, and its colours
    /// (`twin`, the same size) in the house layer's place; the house ramps stay
    /// the 1x1 placeholder, which tells `sprite_source.wgsl`
    /// (`source_shp_hd_for`) the page is an SHP HD one. A page of shadows has
    /// no indices, which binds [`Self::lone_index`] and tells it that `twin`
    /// holds covers alone.
    pub fn create_shp_hd_binding(
        &self,
        device: &wgpu::Device,
        palette_rows: &wgpu::TextureView,
        indices: Option<&wgpu::TextureView>,
        twin: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.create_shp_hd_binding_scaled(device, palette_rows, indices, twin, 2)
    }

    /// [`Self::create_shp_hd_binding`] for an SHP HD page of `scale` (2 or 4).
    pub fn create_shp_hd_binding_scaled(
        &self,
        device: &wgpu::Device,
        palette_rows: &wgpu::TextureView,
        indices: Option<&wgpu::TextureView>,
        twin: &wgpu::TextureView,
        scale: u32,
    ) -> wgpu::BindGroup {
        let ramps = if scale >= 4 {
            &self.shp_hd_4x_ramps
        } else {
            &self.default_source_ramps
        };
        self.hd_binding(
            device,
            "SHP HD binding",
            palette_rows,
            indices.unwrap_or(self.lone_index()),
            twin,
            ramps,
        )
    }

    /// VERA's HD art: what the draws of a page of interface art bind to read
    /// its HD `twin` (`fs_shell_hd`), beside the 1x `page`, whose size tells
    /// the twin's scale.
    pub fn create_hd_interface_binding(
        &self,
        device: &wgpu::Device,
        twin: &wgpu::TextureView,
        page: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.hd_binding(
            device,
            "HD interface binding",
            twin,
            &self.default_source_indices,
            page,
            &self.default_source_ramps,
        )
    }

    /// Give `texture`, a page of interface art, its HD twin.
    pub fn keep_hd_page(
        &self,
        texture: &mut BatchTexture,
        page: Option<std::sync::Arc<crate::render::hd_interface::HdPage>>,
    ) {
        if let Some(page) = &page {
            self.hd_pages
                .borrow_mut()
                .push(std::sync::Arc::downgrade(page));
        }
        texture.hd = page;
    }

    /// Called once a frame, before anything draws: while HD art is on
    /// (`hd_switch::interface`), keep the HD twins of the interface's pages at
    /// the window's size. With `wait` a page's first one is ready when this
    /// returns.
    pub fn follow_hd_interface(&self, gpu: &GpuContext, wait: bool) {
        let mut pages = self.hd_pages.borrow_mut();
        pages.retain(|page| page.strong_count() > 0);
        if !crate::render::hd_switch::interface() {
            return;
        }
        for page in pages.iter().filter_map(std::sync::Weak::upgrade) {
            let height = gpu.config().height;
            page.follow(gpu.device(), gpu.queue(), self, height, wait);
        }
    }

    /// The binding of `texture`'s HD twin while HD art draws the interface.
    fn hd_interface(&self, texture: &BatchTexture) -> Option<wgpu::BindGroup> {
        let page = texture.hd.as_ref()?;
        crate::render::hd_switch::interface()
            .then(|| page.binding())
            .flatten()
    }

    /// What a draw from `texture` binds now, to keep past this frame's draw.
    pub fn page_art(&self, texture: &BatchTexture) -> PageArt {
        let twin = self.hd_interface(texture);
        PageArt {
            hd: twin.is_some(),
            binding: twin.unwrap_or_else(|| texture.bind_group.clone()),
        }
    }

    /// Draw `instances` of `buffer` from `art` in submission order, straight
    /// to the frame, with `camera`.
    pub fn draw_page_art(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        art: &PageArt,
        buffer: &wgpu::Buffer,
        camera: &wgpu::BindGroup,
        instances: std::ops::Range<u32>,
    ) {
        if instances.is_empty() {
            return;
        }
        render_pass.set_pipeline(if art.hd {
            &self.hd_chrome_pipeline
        } else {
            &self.overlay_passthrough_pipeline
        });
        render_pass.set_bind_group(0, camera, &[]);
        render_pass.set_bind_group(1, &art.binding, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, instances);
    }

    fn hd_binding(
        &self,
        device: &wgpu::Device,
        label: &str,
        color: &wgpu::TextureView,
        indices: &wgpu::TextureView,
        house: &wgpu::TextureView,
        ramps: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let sampler = hd_sampler(device);
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(indices),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(house),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(ramps),
                },
            ],
        })
    }

    /// Select the authoritative A source once after its frame rebuild. A
    /// cached binding is reused until the source view changes (resize/new map)
    /// or visibility switches to/from sandbox. Its origin/pixels update in place.
    pub fn bind_shroud(
        &mut self,
        device: &wgpu::Device,
        source: Option<&crate::render::shroud_buffer::ShroudBuffer>,
    ) {
        let source = source.map(|source| source.gpu_source());
        if self.bound_shroud.as_ref().map(|(v, _)| v) == source.map(|(view, _)| view) {
            return;
        }
        self.bound_shroud = source.map(|(view, uniform)| (view.clone(), uniform.clone()));
        self.rebuild_camera_bind_group(device);
    }

    /// Select the smooth sub-cell lepton lightmap on the world camera bind
    /// group, independently of shroud binding so full-visibility/sandbox views
    /// still sample live smooth lighting.
    pub fn bind_smooth_lightmap(
        &mut self,
        device: &wgpu::Device,
        source: Option<&crate::render::smooth_lightmap::SmoothLightmap>,
    ) {
        let next_id = source
            .filter(|lm| lm.is_enabled())
            .map(|lm| lm.view_id());
        if self.bound_smooth_light.as_ref().map(|(_, _, _, id)| *id) == next_id {
            return;
        }
        self.bound_smooth_light = source.filter(|lm| lm.is_enabled()).map(|lm| {
            let (view, sampler, uniform, id) = lm.gpu_source();
            (view.clone(), sampler.clone(), uniform.clone(), id)
        });
        self.rebuild_camera_bind_group(device);
    }

    fn rebuild_camera_bind_group(&mut self, device: &wgpu::Device) {
        if self.bound_shroud.is_none() && self.bound_smooth_light.is_none() {
            self.camera_bind_group = self.surface_camera_bind_group.clone();
            return;
        }
        let (a_view, a_uniform) = self
            .bound_shroud
            .as_ref()
            .map_or((&self.neutral_a.0, &self.neutral_a.1), |(v, u)| (v, u));
        let (lm_view, lm_sampler, lm_uniform) = self.bound_smooth_light.as_ref().map_or(
            (
                &self.neutral_smooth_light.view,
                &self.neutral_smooth_light.sampler,
                &self.neutral_smooth_light.uniform,
            ),
            |(v, s, u, _)| (v, s, u),
        );
        self.camera_bind_group = camera_group(
            device,
            &self.camera_bind_group_layout,
            &self.camera_buffer,
            a_view,
            a_uniform,
            lm_view,
            lm_sampler,
            lm_uniform,
            &self.voxel_depth,
            &self.voxel_shapes,
        );
    }

    /// Update the camera uniform with current viewport size and scroll position.
    ///
    /// Call once per frame before drawing. screen_width/height are in pixels.
    /// camera_x/y define the top-left corner of the visible area in world coordinates.
    pub fn update_camera(
        &self,
        gpu: &GpuContext,
        screen_width: f32,
        screen_height: f32,
        camera_x: f32,
        camera_y: f32,
        zoom: f32,
        depth_axis: DepthAxis,
    ) {
        self.update_camera_on_queue(
            gpu.queue(),
            screen_width,
            screen_height,
            camera_x,
            camera_y,
            zoom,
            depth_axis,
        );
    }

    pub fn update_camera_on_queue(
        &self,
        queue: &wgpu::Queue,
        screen_width: f32,
        screen_height: f32,
        camera_x: f32,
        camera_y: f32,
        zoom: f32,
        depth_axis: DepthAxis,
    ) {
        self.update_cameras(
            queue,
            [screen_width, screen_height],
            [camera_x, camera_y],
            zoom,
            1.0,
            depth_axis,
        );
    }

    /// [`Self::update_camera`] for a match frame drawn at the window's pixels
    /// (`docs/en/zoom-one-pass.md`): `screen` is the composition, the frame's
    /// rect in the window; `zoom` is the wheel zoom times the Options scale
    /// `frame_scale`, and the UI camera scales frame pixels by `frame_scale`
    /// (whole frame pixels, as the world camera snaps world pixels). With no
    /// Options zoom (`frame_scale` 1) this is `update_camera`.
    pub fn update_match_camera(
        &self,
        queue: &wgpu::Queue,
        screen: [f32; 2],
        camera: [f32; 2],
        zoom: f32,
        frame_scale: f32,
        depth_axis: DepthAxis,
    ) {
        self.update_cameras(queue, screen, camera, zoom, frame_scale, depth_axis);
    }

    /// Upload the world camera, and its UI camera at `ui_zoom` target pixels
    /// per UI pixel.
    fn update_cameras(
        &self,
        queue: &wgpu::Queue,
        [screen_width, screen_height]: [f32; 2],
        [camera_x, camera_y]: [f32; 2],
        zoom: f32,
        ui_zoom: f32,
        depth_axis: DepthAxis,
    ) {
        // Round camera to integer world pixels so adjacent terrain tiles,
        // native Z rows and the A plane stay on one exact world lattice. When
        // zoomed in (`zoom > 1.0`), carry the residual as an exact integer
        // target-pixel shift so zooming and panning move one target pixel at a
        // time without stepping by whole `zoom`-sized blocks.
        let cam = [camera_x.round() + 0.0, camera_y.round() + 0.0];
        let subpixel_offset = camera_subpixel_offset([camera_x, camera_y], cam, zoom);
        // `RA2_DEBUG_DEPTH_VIEW=1`: the Z-tested shaders paint their fragment
        // depth as grey (wrapping every 128 world rows) instead of colour.
        static DEBUG_DEPTH_VIEW: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
        let debug_depth_view = *DEBUG_DEPTH_VIEW.get_or_init(|| {
            if std::env::var_os("RA2_DEBUG_DEPTH_VIEW").is_some() {
                1.0
            } else {
                0.0
            }
        });
        let uniform: CameraUniform = CameraUniform {
            screen_size: [screen_width, screen_height],
            camera_pos: cam,
            zoom,
            world_origin_y: depth_axis.origin_y,
            world_height: depth_axis.world_height.max(1.0),
            _pad: self.hd_edges.get().max(debug_depth_view),
            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
            subpixel_offset,
        };
        self.write_cameras(queue, uniform, ui_zoom);
    }

    /// Preserve the full tactical viewport origin separately from camera
    /// scrolling, with the rows the Z seed has panned. The origin uses
    /// unscaled native rows, not target pixels.
    pub fn update_native_z_origin(&self, queue: &wgpu::Queue, origin_y: f32, pan: i32) {
        let mut uploaded = self.uploaded_camera.get();
        let fields = [origin_y, pan as f32];
        // Each queue write costs a staging buffer, and a frame's origin is
        // usually the one `write_camera` already uploaded.
        if [uploaded.world, uploaded.ui].iter().all(|camera| {
            bytemuck::bytes_of(&[camera.native_z_origin_y, camera.native_z_pan])
                == bytemuck::bytes_of(&fields)
        }) {
            return;
        }
        for camera in [&mut uploaded.world, &mut uploaded.ui] {
            [camera.native_z_origin_y, camera.native_z_pan] = fields;
        }
        self.uploaded_camera.set(uploaded);
        let offset = std::mem::offset_of!(CameraUniform, native_z_origin_y) as u64;
        queue.write_buffer(&self.camera_buffer, offset, bytemuck::bytes_of(&fields));
        queue.write_buffer(&self.ui_camera_buffer, offset, bytemuck::bytes_of(&fields));
    }

    pub fn camera_uniform(&self) -> CameraUniform {
        self.uploaded_camera.get().world
    }

    /// VERA-only (docs/en/hd-art.md): whether the world draws the soft edges
    /// HD art has: on its vehicles' pictures, and on vehicle shadows, which
    /// are stencils. The world camera carries it from now on.
    pub fn set_hd_edges(&self, queue: &wgpu::Queue, on: bool) {
        let mode = if on { HD_EDGES } else { 0.0 };
        if self.hd_edges.replace(mode) == mode {
            return;
        }
        let mut uploaded = self.uploaded_camera.get();
        if uploaded.world._pad > 0.5 {
            return;
        }
        uploaded.world._pad = mode;
        self.uploaded_camera.set(uploaded);
        let offset = std::mem::offset_of!(CameraUniform, _pad) as u64;
        queue.write_buffer(&self.camera_buffer, offset, bytemuck::bytes_of(&mode));
    }

    /// [`Self::set_hd_edges`]'s mode.
    pub fn hd_edges(&self) -> bool {
        self.hd_edges.get() != 0.0
    }

    /// The UI camera's exact uploaded viewport, independent of world resolution.
    pub fn ui_camera_uniform(&self) -> CameraUniform {
        self.uploaded_camera.get().ui
    }

    /// A UI camera of its own, for drawing the UI into a surface of its own
    /// (`presentation::sidebar_surface`): its uniform buffer, and its group-0
    /// bind group, which samples neutral A.
    pub fn create_ui_camera(&self, device: &wgpu::Device) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Surface UI Camera Uniform"),
            contents: &crate::render::webgl::uniform_bytes(
                device,
                bytemuck::bytes_of(&self.ui_camera_uniform()),
            ),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let group = camera_group(
            device,
            &self.camera_bind_group_layout,
            &buffer,
            &self.neutral_a.0,
            &self.neutral_a.1,
            &self.neutral_smooth_light.view,
            &self.neutral_smooth_light.sampler,
            &self.neutral_smooth_light.uniform,
            &self.voxel_depth,
            &self.voxel_shapes,
        );
        (buffer, group)
    }

    /// A world projection at `zoom` (the world camera's) for the zoomed
    /// frame's health strips (`docs/en/zoom-one-pass.md`). Their common
    /// origin is already aligned, so `vs_frame` preserves local offsets.
    /// Separate bindings keep E00's live A lookup and 600's neutral A; queue
    /// writes must not change the camera used by already encoded passes. Bind
    /// groups retain their uniform buffer.
    pub fn create_frame_world_cameras(
        &self,
        device: &wgpu::Device,
        zoom: f32,
        shroud: Option<&crate::render::shroud_buffer::ShroudBuffer>,
    ) -> [wgpu::BindGroup; 2] {
        let uniform = CameraUniform {
            zoom,
            subpixel_offset: self.camera_uniform().subpixel_offset,
            ..self.ui_camera_uniform()
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Frame world projection"),
            contents: &crate::render::webgl::uniform_bytes(device, bytemuck::bytes_of(&uniform)),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let neutral = camera_group(
            device,
            &self.camera_bind_group_layout,
            &buffer,
            &self.neutral_a.0,
            &self.neutral_a.1,
            &self.neutral_smooth_light.view,
            &self.neutral_smooth_light.sampler,
            &self.neutral_smooth_light.uniform,
            &self.voxel_depth,
            &self.voxel_shapes,
        );
        let world = if let Some(shroud) = shroud {
            let (view, source) = shroud.gpu_source();
            camera_group(
                device,
                &self.camera_bind_group_layout,
                &buffer,
                view,
                source,
                &self.neutral_smooth_light.view,
                &self.neutral_smooth_light.sampler,
                &self.neutral_smooth_light.uniform,
                &self.voxel_depth,
                &self.voxel_shapes,
            )
        } else {
            neutral.clone()
        };
        [world, neutral]
    }

    /// Upload `uniform` as the world camera with a UI camera at zoom 1, for GPU
    /// tests that draw one camera.
    #[cfg(any(test, feature = "test-support"))]
    pub fn write_camera(&self, queue: &wgpu::Queue, uniform: CameraUniform) {
        self.write_cameras(queue, uniform, 1.0);
    }

    /// Upload `uniform` as the world camera, and its UI camera at `ui_zoom`
    /// target pixels per UI pixel.
    fn write_cameras(&self, queue: &wgpu::Queue, uniform: CameraUniform, ui_zoom: f32) {
        let mut uploaded = self.uploaded_camera.get();
        let ui = ui_camera(uniform, ui_zoom);
        // Each queue write costs a staging buffer; a camera that has not
        // moved is already in its buffer.
        for (buffer, held, camera) in [
            (&self.camera_buffer, &mut uploaded.world, uniform),
            (&self.ui_camera_buffer, &mut uploaded.ui, ui),
        ] {
            if bytemuck::bytes_of(held) != bytemuck::bytes_of(&camera) {
                queue.write_buffer(buffer, 0, bytemuck::bytes_of(&camera));
                *held = camera;
            }
        }
        self.uploaded_camera.set(uploaded);
    }

    /// Create a standalone instance buffer (not stored in the renderer).
    ///
    /// Use this when drawing multiple batches per render pass — each batch
    /// gets its own buffer that stays alive until the render pass ends.
    /// Returns None if instances is empty.
    pub fn create_instance_buffer(
        &self,
        gpu: &GpuContext,
        instances: &[SpriteInstance],
    ) -> Option<(wgpu::Buffer, u32)> {
        if instances.is_empty() {
            return None;
        }
        let buffer: wgpu::Buffer =
            gpu.device()
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("External Batch Instances"),
                    contents: bytemuck::cast_slice(instances),
                    usage: wgpu::BufferUsages::VERTEX,
                });
        Some((buffer, instances.len() as u32))
    }

    /// Draw a sub-range of voxel sprite instances using the voxel sprite pipeline.
    /// Used by the multi-way Y-sort merge passes that interleave voxel and SHP
    /// draw calls, from a start index.
    pub fn draw_voxel_sprites_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        atlas: &'a BatchTexture,
        palette_bind_group: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
        render_z: crate::render::tactical_draw_plan::RenderZPolicy,
    ) {
        let mut state = SpritePassState::default();
        self.draw_voxel_sprites_range_cached(
            render_pass,
            &mut state,
            atlas,
            palette_bind_group,
            buffer,
            start,
            count,
            render_z,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_voxel_sprites_range_cached<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        state: &mut SpritePassState,
        atlas: &'a BatchTexture,
        palette_bind_group: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
        render_z: crate::render::tactical_draw_plan::RenderZPolicy,
    ) {
        if count == 0 {
            return;
        }
        let pipeline = if render_z == crate::render::tactical_draw_plan::RenderZPolicy::None {
            &self.voxel_passthrough_pipeline
        } else {
            &self.voxel_sprite_pipeline
        };
        state.bind(
            render_pass,
            1,
            pipeline,
            &self.camera_bind_group,
            &atlas.bind_group,
            Some(palette_bind_group),
            buffer,
        );
        render_pass.draw(0..6, start..start + count);
    }

    /// Write the last visible body at each pixel of a read-only layer.
    /// These two passes use the same atlas, camera, scissor and live Z.
    #[allow(clippy::too_many_arguments)]
    pub fn mark_voxel_bodies<'a>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        coverage: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        [x, y, width, height]: [u32; 4],
        palette: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        groups: impl IntoIterator<Item = (&'a BatchTexture, std::ops::Range<u32>)>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Visible unit bodies"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: coverage,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                stencil_ops: None,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
            }),
            ..Default::default()
        });
        pass.set_scissor_rect(x, y, width, height);
        pass.set_pipeline(&self.voxel_coverage_pipeline);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_bind_group(2, palette, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        for (page, units) in groups {
            pass.set_bind_group(1, &page.bind_group, &[]);
            pass.draw(0..3 * 6, units);
        }
    }

    pub fn draw_visible_voxels(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        atlas: &BatchTexture,
        palette: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        units: std::ops::Range<u32>,
        snapshot: &wgpu::BindGroup,
    ) {
        pass.set_pipeline(&self.voxel_visible_pipeline);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_bind_group(1, &atlas.bind_group, &[]);
        pass.set_bind_group(2, palette, &[]);
        pass.set_bind_group(3, snapshot, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..4 * 6, units);
    }

    /// One contiguous instance expands to up to four quads in the original
    /// order, without changing depth writes or the palette bindings.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_voxel_groups<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        state: &mut SpritePassState,
        atlas: &'a BatchTexture,
        palette: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
    ) {
        state.bind(
            pass,
            1,
            &self.voxel_group_pipeline,
            &self.camera_bind_group,
            &atlas.bind_group,
            Some(palette),
            buffer,
        );
        pass.draw(0..4 * 6, start..start + count);
    }

    /// Access the camera bind group for use by external pipelines (e.g., fog shader).
    pub fn camera_bind_group(&self) -> &wgpu::BindGroup {
        &self.camera_bind_group
    }

    pub fn surface_camera_bind_group(&self) -> &wgpu::BindGroup {
        &self.surface_camera_bind_group
    }

    /// Share the production RGBA/source-index binding layout.
    pub fn texture_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.texture_bind_group_layout
    }

    pub fn zshape_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.zshape_bind_group_layout
    }

    /// The unit atlas's R8Uint page layout, which the voxel sprite pipeline
    /// reads at group 1.
    pub fn unit_atlas_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.unit_atlas_bind_group_layout
    }

    /// The palette set's layout (palette, house ramp, sampler), which the
    /// voxel sprite pipeline reads at group 2.
    pub fn voxel_palette_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.voxel_palette_bind_group_layout
    }

    pub(super) fn snapshot_layout(&self) -> &wgpu::BindGroupLayout {
        &self.snapshot_layout
    }

    /// Access the camera bind group layout so external pipelines can share it.
    pub fn camera_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.camera_bind_group_layout
    }

    /// Access the UI camera bind group for screen-fixed elements: frame
    /// pixels, scaled by the Options zoom in a match (`update_match_camera`).
    pub fn ui_camera_bind_group(&self) -> &wgpu::BindGroup {
        &self.ui_camera_bind_group
    }

    /// Access the overlay (no-depth) pipeline for manual draw calls.
    pub fn overlay_pipeline(&self) -> &wgpu::RenderPipeline {
        &self.overlay_pipeline
    }

    /// Create a reusable texture that supports `queue.write_texture()` updates.
    ///
    /// Returns both the raw `wgpu::Texture` (needed for write_texture) and the
    /// `BatchTexture` (needed for draw calls). The texture is created with
    /// `TEXTURE_BINDING | COPY_DST` usage so it can be updated each frame
    /// without recreating the bind group. `filter` samples it when a draw
    /// scales it: `Nearest` for pixel art, `Linear` for scaled video.
    pub fn create_updatable_texture(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba_data: &[u8],
        width: u32,
        height: u32,
        filter: wgpu::FilterMode,
    ) -> (wgpu::Texture, BatchTexture) {
        let descriptor = wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Updatable Batch Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        };
        #[cfg(not(target_os = "horizon"))]
        let texture: wgpu::Texture = device.create_texture_with_data(
            queue,
            &descriptor,
            wgpu::util::TextureDataOrder::LayerMajor,
            rgba_data,
        );
        #[cfg(target_os = "horizon")]
        let texture: wgpu::Texture = {
            let texture = device.create_texture(&descriptor);
            write_texture_level_chunked_horizon(
                device,
                queue,
                &texture,
                0,
                width,
                height,
                4,
                rgba_data,
                "Updatable Batch Texture",
            );
            texture
        };
        let batch_tex = self.updatable_batch_texture(device, &texture, width, height, filter);
        (texture, batch_tex)
    }

    /// [`Self::create_updatable_texture`] with every texel transparent black
    /// (wgpu clears a new texture), for a host that writes its parts as they
    /// come (`render::ui_pictures`) and would otherwise allocate the whole
    /// picture only to upload zeros.
    pub fn create_blank_updatable_texture(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        filter: wgpu::FilterMode,
    ) -> (wgpu::Texture, BatchTexture) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Updatable Batch Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let batch_tex = self.updatable_batch_texture(device, &texture, width, height, filter);
        (texture, batch_tex)
    }

    /// The draw binding of an updatable RGBA `texture`, sampled by `filter`.
    fn updatable_batch_texture(
        &self,
        device: &wgpu::Device,
        texture: &wgpu::Texture,
        width: u32,
        height: u32,
        filter: wgpu::FilterMode,
    ) -> BatchTexture {
        let view: wgpu::TextureView = texture.create_view(&Default::default());
        let sampler: wgpu::Sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Updatable Batch Sampler"),
            mag_filter: filter,
            min_filter: filter,
            ..Default::default()
        });

        let bind_group: wgpu::BindGroup = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Updatable Batch Texture BG"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_indices),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_house),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_ramps),
                },
            ],
        });

        BatchTexture {
            bind_group,
            view,
            source_indices: self.default_source_indices.clone(),
            width,
            height,
            own_cover: false,
            hd: None,
        }
    }

    /// Draw instances using the overlay pipeline (LessEqual, depth write ON).
    ///
    /// Used for UI/debug passes that intentionally write depth.
    pub fn draw_with_buffer_no_depth<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.overlay_pipeline);
        render_pass.set_bind_group(0, &self.surface_camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    /// Create a bind group for the Z-depth pipeline (color + sampler + R8 depth).
    ///
    /// The color texture view and depth texture view must have identical UV layout
    /// (same atlas dimensions and tile placements) so the shader can sample both
    /// at the same UV coordinates.
    pub fn create_zdepth_bind_group_on_device(
        &self,
        device: &wgpu::Device,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let sampler: wgpu::Sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ZDepth Sampler (Nearest)"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ZDepth Bind Group"),
            layout: &self.zdepth_texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_ramps),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.default_zdepth_mip_uniform.as_entire_binding(),
                },
            ],
        })
    }

    /// Create a mipmapped bind group for the Z-depth terrain pipeline:
    /// encoded `color_view` for exact 100%/zoomed-in reads and crisp cutouts,
    /// `mip_view` (`Rgba8UnormSrgb`) sampled linearly below 100% zoom, and the
    /// parallel R8 `depth_view`.
    pub fn create_zdepth_mip_bind_group_on_device(
        &self,
        device: &wgpu::Device,
        color_view: &wgpu::TextureView,
        mip_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        // The shader selects integer mip levels and performs its own per-level
        // clamped trilinear blend, so mipmap_filter stays Nearest to prevent any
        // cross-level hardware blend across tile slot bounds.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ZDepth Mip Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let max_lod = mip_view.texture().mip_level_count().saturating_sub(1) as f32;
        let mip_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ZDepth Mip Uniform"),
            contents: bytemuck::cast_slice(&[max_lod, 0.0, 0.0, 0.0]),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ZDepth Mip Bind Group"),
            layout: &self.zdepth_texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(mip_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: mip_uniform.as_entire_binding(),
                },
            ],
        })
    }

    /// VERA-only, experimental (`docs/en/zoom-one-pass.md`): the tile atlas's
    /// HD binding (`hd_terrain::RgbaTwin`): its premultiplied mipmapped 2x
    /// `twin`, sampled linearly between levels, beside the 1x `depth_view`,
    /// which `zdepth_shader.wgsl` reads by texel and tells the twin by.
    pub fn create_zdepth_hd_bind_group(
        &self,
        device: &wgpu::Device,
        twin: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let sampler = hd_sampler(device);
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ZDepth HD Bind Group"),
            layout: &self.zdepth_texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(twin),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_ramps),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.default_zdepth_mip_uniform.as_entire_binding(),
                },
            ],
        })
    }

    /// Draw instances with the TMP Z-depth pipeline (per-pixel depth, LessEqual).
    ///
    /// Used for terrain tiles with TMP Z-data. The bind_group must be created via
    /// `create_zdepth_bind_group_on_device()` with matching color + depth atlas textures.
    pub fn draw_with_buffer_zdepth<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        bind_group: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        self.draw_zdepth_range(render_pass, bind_group, buffer, 0..count);
    }

    /// What makes the ground draw's pipeline with HD art's materials.
    pub fn ground_pipeline_maker(&self) -> GroundPipelineMaker {
        GroundPipelineMaker {
            camera: self.camera_bind_group_layout.clone(),
            tiles: self.zdepth_texture_bind_group_layout.clone(),
            format: self.surface_format,
        }
    }

    /// [`Self::draw_zdepth_range`] through HD art's `ground` pipeline, with
    /// its materials bound (`hd_ground::HdGround::draw`).
    pub fn draw_ground_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        (pipeline, materials): (&'a wgpu::RenderPipeline, &'a wgpu::BindGroup),
        bind_group: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        range: std::ops::Range<u32>,
    ) {
        if range.is_empty() {
            return;
        }
        render_pass.set_pipeline(pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, bind_group, &[]);
        render_pass.set_bind_group(2, materials, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, range);
    }

    /// [`Self::draw_with_buffer_zdepth`] for the instances in `range`.
    pub fn draw_zdepth_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        bind_group: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        range: std::ops::Range<u32>,
    ) {
        if range.is_empty() {
            return;
        }
        render_pass.set_pipeline(&self.zdepth_pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, range);
    }

    /// Direct surface/UI stores with neither A nor Z interaction. Native
    /// DSurface4C0750/4C0110 lines already resolve their A admission on the CPU;
    /// their stored color must not be shaded again. World SHP/FX sources use
    /// `draw_passthrough_range`, whose shared palette resolver reads A.
    pub fn draw_with_buffer_passthrough<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        self.draw_with_buffer_passthrough_range(render_pass, texture, buffer, 0, count);
    }

    /// A chrome page's direct store. With `smooth`, an enlarged quad draws
    /// box-filtered with a little of xBR's rounding (`fs_shell_smooth`), for
    /// VERA's online client; a quad at its own size draws as it would without
    /// it. Only for RGBA pages.
    pub fn draw_chrome<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
        smooth: bool,
    ) {
        if !smooth || self.hd_interface(texture).is_some() {
            self.draw_with_buffer_passthrough(render_pass, texture, buffer, count);
            return;
        }
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.smooth_chrome_pipeline);
        render_pass.set_bind_group(0, &self.surface_camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    /// A contiguous direct-store range, bypassing both A and Z. Health pips
    /// (native flags600 ->4912B0) share this owner with other surface stores.
    pub fn draw_with_buffer_passthrough_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
    ) {
        self.draw_passthrough_range_bound(
            render_pass,
            texture,
            buffer,
            &self.surface_camera_bind_group,
            start,
            count,
        );
    }

    /// Direct stores at neutral A, bypassing Z and reading no palette row.
    pub fn draw_surface_stores<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.surface_store_pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    /// Draw `pieces` [`StrokePiece`]s ([`stroke_pieces`]) in order, a later
    /// store over an earlier one, with the world camera and its live A.
    pub fn draw_surface_strokes<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        buffer: &'a wgpu::Buffer,
        pieces: u32,
    ) {
        if pieces == 0 {
            return;
        }
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        // A zoomed world camera (`docs/en/zoom-one-pass.md`) draws each walked
        // pixel as its `zoom`-sized block; zoom 1 keeps the point draw.
        if self.camera_uniform().zoom == 1.0 {
            render_pass.set_pipeline(&self.stroke_pipeline);
            render_pass.draw(0..STROKE_PIECE_PIXELS, 0..pieces);
        } else {
            render_pass.set_pipeline(&self.stroke_block_pipeline);
            render_pass.draw(0..STROKE_PIECE_PIXELS * 6, 0..pieces);
        }
    }

    /// Draw with depth bypassed AND the UI camera (zoom=1.0, screen-fixed).
    /// Same as `draw_with_buffer_passthrough` but binds the UI camera so the
    /// instances stay at fixed screen positions regardless of game zoom — used by
    /// the in-game Options overlay, whose instance positions are pre-offset by the
    /// camera scroll (so the UI camera nets the intended screen pixels) and which
    /// must NOT re-upload the world camera mid-frame.
    pub fn draw_with_buffer_ui_passthrough<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.overlay_passthrough_pipeline);
        render_pass.set_bind_group(0, &self.ui_camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    /// Stamp a sprite's opaque silhouette into the depth buffer, writing no
    /// colour at all.
    ///
    /// This is how a building body gets to occlude the selection-bracket
    /// redraw. gamemd's building blit tests and writes the Z-buffer as it
    /// paints, so the shape's own transparent pixels leave Z untouched; here
    /// the fragment shader's existing alpha discard does that job and the
    /// colour target is masked off, so the pass contributes depth and nothing
    /// else. Compare is `Less` for the same reason gamemd's blitter tests
    /// before it stores — a body behind nearer terrain must not stamp through
    /// it.
    #[cfg(test)]
    pub fn draw_with_buffer_depth_stamp<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.depth_stamp_pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    /// Draw sprites that test the depth buffer but never write it.
    ///
    /// gamemd's line rasteriser does exactly this: it compares every pixel
    /// against the Z-buffer and skips the ones that lose, while the store back
    /// into Z is gated behind a separate caller flag that the bracket path
    /// leaves clear. Used for the post-shroud bracket redraw.
    pub fn draw_with_buffer_depth_test<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.depth_test_pipeline);
        render_pass.set_bind_group(0, &self.surface_camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    /// Bind group for a loaded z-shape texture view (BUILDNGZ.SHA, biased R8).
    pub fn create_zshape_bind_group(
        &self,
        gpu: &GpuContext,
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.create_zshape_bind_group_on_device(gpu.device(), view)
    }

    pub fn create_zshape_bind_group_on_device(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ZShape BG"),
            layout: &self.zshape_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.zshape_skips_view),
                },
            ],
        })
    }

    /// Write this picture's skip table: `rows` holds whole slots of
    /// `SKIP_TABLE_ROWS` bytes (`ZShapeSkips::upload`). Slots past the ones
    /// written keep stale rows, which no body of this picture names.
    pub fn write_zshape_skips(&self, queue: &wgpu::Queue, rows: &[u8]) {
        let per_slot = super::zshape_skips::SKIP_TABLE_ROWS;
        let slots = (rows.len() / per_slot as usize) as u32;
        if slots == 0 {
            return;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.zshape_skips,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rows[..(slots * per_slot) as usize],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(per_slot),
                rows_per_image: Some(slots),
            },
            wgpu::Extent3d {
                width: per_slot,
                height: slots,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Neutral 1x1 z-shape for draws that carry no BUILDNGZ.
    pub fn default_zshape_bind_group(&self) -> &wgpu::BindGroup {
        &self.default_zshape_bind_group
    }

    /// Draw a sub-range of SHP sprites with the native per-pixel Z test.
    ///
    /// `write` selects the building-body leaf behaviour (store the nearer Z)
    /// over the read-only one; both compare `Less`. `zshape` is the z-shape
    /// bind group the instances' `zshape_origin` refers to.
    pub fn draw_zsprite_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        zshape: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
        write: bool,
    ) {
        let mut state = SpritePassState::default();
        self.draw_zsprite_range_cached(
            render_pass,
            &mut state,
            texture,
            zshape,
            buffer,
            start,
            count,
            write,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_zsprite_range_cached<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        state: &mut SpritePassState,
        texture: &'a BatchTexture,
        zshape: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
        write: bool,
    ) {
        if count == 0 {
            return;
        }
        let pipeline = if write {
            &self.zsprite_write_pipeline
        } else {
            &self.zsprite_read_pipeline
        };
        state.bind(
            render_pass,
            2,
            pipeline,
            &self.camera_bind_group,
            &texture.bind_group,
            Some(zshape),
            buffer,
        );
        render_pass.draw(0..6, start..start + count);
    }

    /// [`Self::draw_zsprite_range`] of opaque bodies inside a depth-tested
    /// edit interval, whose pass also has the shadow counts attached.
    pub fn draw_zsprite_counted_range(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        texture: &BatchTexture,
        zshape: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        start: u32,
        count: u32,
        write: bool,
    ) {
        let pipelines = self
            .zsprite_counted_pipelines
            .as_ref()
            .expect("depth-tested intervals have counted pipelines");
        let pipeline = &pipelines[usize::from(write)];
        self.draw_zsprites(render_pass, pipeline, texture, zshape, buffer, start, count);
    }

    fn draw_zsprites(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
        texture: &BatchTexture,
        zshape: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        start: u32,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_bind_group(2, zshape, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, start..start + count);
    }

    /// World SHP/compatibility sources with A lookup and Z bypassed (Always).
    /// Used by ordinary no-Z sprites, smudges and particle/FX sources. Indexed
    /// opaque pixels use the native palette LUT; unresolved precomposed/alpha
    /// branches shade their source only, never an earlier surface store.
    pub fn draw_passthrough_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
    ) {
        self.draw_passthrough_range_bound(
            render_pass,
            texture,
            buffer,
            &self.camera_bind_group,
            start,
            count,
        );
    }

    pub fn draw_passthrough_range_cached<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        state: &mut SpritePassState,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        state.bind(
            render_pass,
            3,
            &self.overlay_passthrough_pipeline,
            &self.camera_bind_group,
            &texture.bind_group,
            None,
            buffer,
        );
        render_pass.draw(0..6, start..start + count);
    }

    /// [`Self::draw_passthrough_range_bound`] for instances already placed
    /// on the frame's pixel lattice: their quads go where `camera` projects
    /// them, not snapped to whole world pixels first.
    pub fn draw_frame_passthrough_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        camera: &'a wgpu::BindGroup,
        instances: std::ops::Range<u32>,
    ) {
        if instances.is_empty() {
            return;
        }
        render_pass.set_pipeline(&self.frame_passthrough_pipeline);
        render_pass.set_bind_group(0, camera, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, instances);
    }

    pub fn draw_passthrough_range_bound<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        camera: &'a wgpu::BindGroup,
        start: u32,
        count: u32,
    ) {
        let art = self.page_art(texture);
        self.draw_page_art(render_pass, &art, buffer, camera, start..start + count);
    }

    /// Whether a client module layer can be drawn through the composition's
    /// encoded view ([`Self::draw_ui_encoded`]): not on the WebGL fallback.
    pub fn draws_ui_encoded(&self) -> bool {
        self.ui_encoded_pipelines.is_some()
    }

    /// Draws `count` of `buffer`'s instances from `start`, with the UI
    /// camera, into a pass on the composition's encoded view, where they
    /// blend on the stored bytes as an image editor's layers do
    /// (`render::ui_pictures`): a picture file's (`picture`) area-weighted
    /// between whole scales (`fs_ui_picture`), anything else nearest
    /// (`fs_ui_encoded`). Nothing without [`Self::draws_ui_encoded`].
    pub fn draw_ui_encoded(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        texture: &BatchTexture,
        buffer: &wgpu::Buffer,
        instances: std::ops::Range<u32>,
        picture: bool,
    ) {
        let Some(pipelines) = &self.ui_encoded_pipelines else {
            return;
        };
        if instances.is_empty() {
            return;
        }
        render_pass.set_pipeline(&pipelines[usize::from(picture)]);
        render_pass.set_bind_group(0, &self.ui_camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, instances);
    }
}

/// A ground draw's pipeline: `shader`'s `vs_main` and `fs_main` over sprite
/// instances, writing the fragment's own depth.
fn zdepth_pipeline(
    device: &wgpu::Device,
    label: &str,
    shader: &str,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    format: wgpu::TextureFormat,
    pipeline_cache: Option<&wgpu::PipelineCache>,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_STRIDE,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &SPRITE_INSTANCE_ATTRIBUTES,
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            // `TMP_TileBlitter @ 0x00547CF0`: `base + zdata <= zbuf`.
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: pipeline_cache,
    })
}

/// The UI camera for a world camera: zoom 1, and never the debug depth view.
/// The sampler of an HD twin (`docs/en/zoom-one-pass.md`): linear within and
/// between its levels, clamped at its edges.
fn hd_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("HD twin sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    })
}

/// The UI camera for a world camera: `zoom` target pixels per UI pixel (1
/// unless a match frame is drawn at the window's pixels,
/// `update_match_camera`), and never the debug depth view.
fn ui_camera(world: CameraUniform, zoom: f32) -> CameraUniform {
    CameraUniform {
        zoom,
        _pad: 0.0,
        subpixel_offset: [0.0, 0.0],
        ..world
    }
}

/// The stroke draw: one point per walked pixel (or, `blocks`, one
/// `zoom`-sized quad per walked pixel), stored over what is there without
/// reading or writing Z, as the batch's surface stores are.
fn stroke_pipeline(
    device: &wgpu::Device,
    camera_layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    blocks: bool,
    pipeline_cache: Option<&wgpu::PipelineCache>,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Surface strokes"),
        source: wgpu::ShaderSource::Wgsl(
            crate::render::tactical_shader::world_source(SURFACE_STROKE_SHADER).into(),
        ),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Surface strokes"),
        bind_group_layouts: &[Some(camera_layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Surface strokes (7BA610/4C0750)"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some(if blocks {
                "vs_stroke_block"
            } else {
                "vs_stroke"
            }),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<StrokePiece>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &STROKE_PIECE_ATTRIBUTES,
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_stroke"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: if blocks {
                wgpu::PrimitiveTopology::TriangleList
            } else {
                wgpu::PrimitiveTopology::PointList
            },
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: pipeline_cache,
    })
}

#[allow(clippy::too_many_arguments)]
fn camera_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    camera: &wgpu::Buffer,
    a: &wgpu::TextureView,
    source: &wgpu::Buffer,
    smooth_lightmap: &wgpu::TextureView,
    smooth_sampler: &wgpu::Sampler,
    smooth_params: &wgpu::Buffer,
    voxel_depth: &wgpu::TextureView,
    voxel_shapes: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Camera, tactical A, and smooth lightmap"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(a),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: source.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(smooth_lightmap),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(smooth_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: smooth_params.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(voxel_depth),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(voxel_shapes),
            },
        ],
    })
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn horizon_uploads_cover_whole_rows_and_reject_short_levels() {
        let bands = |row, height, len| {
            horizon_upload_bands(row, height, len).map(|ranges| ranges.collect::<Vec<_>>())
        };
        assert_eq!(bands(1, 1, 1), Some(vec![0..1]));
        assert_eq!(bands(4096, 512, 2 << 20), Some(vec![0..512]));
        assert_eq!(
            bands(16_384, 257, 16_384 * 257),
            Some(vec![0..128, 128..256, 256..257])
        );
        assert_eq!(bands(16_384, 257, 16_384 * 257 - 1), None);
        assert_eq!(bands(0, 1, 0), None);
        assert_eq!(bands(4, 0, 0), None);
    }

    #[test]
    fn instance_upload_span_preserves_offsets_through_size_changes() {
        let mut original = vec![0u8; 2048];
        for (i, byte) in original.iter_mut().enumerate() {
            *byte = (i % 241) as u8;
        }
        let mut next = original.clone();
        next[731] ^= 1;
        let span = upload_span(&original, &next);
        assert!(span.start > 0 && span.contains(&731) && span.end < next.len());
        assert_eq!(upload_span(&original, &original[..512]), 512..512);
        assert_eq!(upload_span(&original[..512], &original), 512..2048);
        for size in [4, 124, 128, 132, 384, 900, 2048] {
            for before in [0, 128, 384, 1024, 2048] {
                let previous = &original[..before];
                for index in [0, size / 2, size - 1] {
                    let mut next = original[..size].to_vec();
                    next[index] ^= 1;
                    let mut gpu = previous.to_vec();
                    gpu.resize(size, 0);
                    let span = upload_span(previous, &next);
                    assert_eq!(span.start % 4, 0);
                    assert_eq!(span.end % 4, 0);
                    gpu[span.clone()].copy_from_slice(&next[span]);
                    assert_eq!(gpu, next);
                }
            }
        }
    }

    #[test]
    fn a_stream_only_following_its_camera_shows_the_same_picture() {
        let quad = |x, y, alpha| SpriteInstance {
            position: [x, y],
            alpha,
            ..Default::default()
        };
        let old = [quad(110.0, 20.0, 1.0)];
        let old_bytes = bytemuck::cast_slice(&old);
        let followed =
            |new: &[SpriteInstance]| followed_camera(old_bytes, [100.0, 0.0], new, [125.0, -3.0]);
        assert!(followed(&[quad(135.0, 17.0, 1.0)]));
        // It stayed where it was, so the camera's move shifted it on screen.
        assert!(!followed(&[quad(110.0, 20.0, 1.0)]));
        assert!(!followed(&[quad(135.0, 17.0, 0.5)]));
        assert!(!followed(&[]));
    }

    #[test]
    fn camera_subpixel_offset_glides_one_pixel_across_half_world_crossings() {
        for zoom in [0.25_f32, 0.5, 0.99, 1.0] {
            let off = camera_subpixel_offset([300.49, 200.51], [300.0, 201.0], zoom);
            assert_eq!(off, [0.0, 0.0]);
            assert_eq!(off[0].to_bits(), 0);
            assert_eq!(off[1].to_bits(), 0);
        }
        // Negative tiny residuals normalize -0.0 to +0.0 so byte equality stays stable.
        let near_zero = camera_subpixel_offset([300.001, 200.001], [300.0, 200.0], 2.0);
        assert_eq!(near_zero[0].to_bits(), 0);
        assert_eq!(near_zero[1].to_bits(), 0);

        let world = 350.0_f32;
        for zoom in [
            1.03_f32, 1.15, 1.25, 1.5, 1.99, 2.0, 2.01, 2.37, 2.99, 3.0, 3.03, 3.5, 3.99, 4.0,
        ] {
            for start in [300.0_f32, -302.0] {
                let mut prev_projected: Option<f32> = None;
                for step in 0..=2000 {
                    let cam = start + step as f32 * 0.001;
                    let rounded = cam.round() + 0.0;
                    let [sub, _] = camera_subpixel_offset([cam, 0.0], [rounded, 0.0], zoom);
                    assert_eq!(sub.fract(), 0.0, "offset must stay an exact target integer");
                    let projected = (world - rounded) * zoom + sub;
                    let exact = (world - cam) * zoom;
                    assert!(
                        (projected - exact).abs() <= 1.001,
                        "zoom={zoom} cam={cam}: projected={projected} drifted from exact={exact}"
                    );
                    if let Some(prev) = prev_projected {
                        let drop = prev - projected;
                        assert!(
                            (-1e-4..=1.005).contains(&drop),
                            "zoom={zoom} cam={cam}: non-monotonic or oversized step drop={drop} (prev={prev}, now={projected})"
                        );
                    }
                    prev_projected = Some(projected);
                }
            }
        }

        let world_cam = CameraUniform {
            screen_size: [1280.0, 720.0],
            camera_pos: [301.0, 200.0],
            zoom: 3.0,
            world_origin_y: 0.0,
            world_height: 100.0,
            _pad: 1.0,
            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
            subpixel_offset: [2.0, -1.0],
        };
        let ui = ui_camera(world_cam, 1.5);
        assert_eq!(ui.zoom, 1.5);
        assert_eq!(ui._pad, 0.0);
        assert_eq!(ui.subpixel_offset, [0.0, 0.0]);
    }
}
